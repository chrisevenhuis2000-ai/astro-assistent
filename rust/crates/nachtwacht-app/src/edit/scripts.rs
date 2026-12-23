//! Scripts: werkstromen (reeksen stappen met masker) bekijken, met de hand bewerken als JSON,
//! importeren en exporteren, en in batch draaien op alle FITS-beelden in een map.

use super::console::Level;
use super::EditMsg;
use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::workflow::Workflow;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

/// Welke bestanden opslaan maakt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Formats {
    pub fits: bool,
    pub png: bool,
    pub jpg: bool,
    /// Ook als XISF (het formaat van PixInsight).
    pub xisf: bool,
}

impl Default for Formats {
    fn default() -> Self {
        Self {
            fits: true,
            png: true,
            jpg: true,
            xisf: false,
        }
    }
}

pub enum BatchEvent {
    Started(usize),
    File(usize, String),
    FileDone(usize, Result<String, String>),
    Done {
        ok: usize,
        failed: usize,
        cancelled: bool,
    },
}

#[derive(Default)]
pub struct ScriptsState {
    pub editor_open: bool,
    pub editor_name: String,
    pub editor_text: String,
    pub editor_err: Option<String>,
    pub batch_open: bool,
    pub batch_dir: String,
    pub batch_out: String,
    pub batch_flow: String,
    pub batch_recursive: bool,
    pub formats: Option<Formats>,
    pub batch_running: bool,
    pub batch_total: usize,
    pub batch_done: usize,
    pub batch_current: String,
}

impl ScriptsState {
    fn formats(&mut self) -> &mut Formats {
        self.formats.get_or_insert_with(Formats::default)
    }
}

/// Alle FITS-bestanden in een map (eventueel ook in submappen), gesorteerd. Eerder
/// bewerkte uitkomsten (`.bewerkt.fits`) tellen niet mee.
pub fn fits_in(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if recursive {
                out.extend(fits_in(&p, true));
            }
            continue;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let is_fits = crate::files::FITS
            .iter()
            .any(|ext| name.ends_with(&format!(".{ext}")));
        if is_fits && !name.contains(".bewerkt.") {
            out.push(p);
        }
    }
    out.sort();
    out
}

impl Shared {
    pub fn edit_batch_start(&mut self, ctx: &egui::Context, wf: Workflow) {
        let st = &mut self.edit.scripts;
        if st.batch_running {
            return;
        }
        let dir = PathBuf::from(crate::files::clean(&st.batch_dir));
        let files = fits_in(&dir, st.batch_recursive);
        if files.is_empty() {
            let msg = tr!("Geen FITS-bestanden in {a}", a = dir.display());
            self.edit.console.log(Level::Warn, msg);
            return;
        }
        let out = {
            let o = crate::files::clean(&st.batch_out);
            (!o.is_empty()).then(|| PathBuf::from(o))
        };
        if let Some(o) = &out {
            if let Err(e) = std::fs::create_dir_all(o) {
                self.edit.console.log(Level::Error, e.to_string());
                return;
            }
        }
        let formats = *st.formats();
        st.batch_running = true;
        st.batch_total = files.len();
        st.batch_done = 0;
        self.edit.cancel.store(false, Ordering::Relaxed);
        let cancel = self.edit.cancel.clone();
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        std::thread::spawn(move || {
            let send = |ev: BatchEvent| {
                let _ = tx.send(Msg::Edit(EditMsg::Batch(ev)));
                c2.request_repaint();
            };
            send(BatchEvent::Started(files.len()));
            let (mut ok, mut failed) = (0, 0);
            let mut cancelled = false;
            for (i, f) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
                let name = f.display().to_string();
                send(BatchEvent::File(i, name.clone()));
                let r =
                    super::save_full(&name, &wf, out.as_deref(), formats, Some(&cancel), |_| {});
                match &r {
                    Ok(_) => ok += 1,
                    Err(_) => failed += 1,
                }
                send(BatchEvent::FileDone(i, r));
            }
            send(BatchEvent::Done {
                ok,
                failed,
                cancelled,
            });
        });
    }

    pub fn edit_batch_event(&mut self, ev: BatchEvent) {
        let st = &mut self.edit.scripts;
        let c = &mut self.edit.console;
        match ev {
            BatchEvent::Started(n) => c.log(Level::Info, tr!("Batch gestart: {a} beelden", a = n)),
            BatchEvent::File(i, name) => {
                st.batch_current = name.clone();
                c.log(
                    Level::Info,
                    tr!("[{a}/{a2}] {a3}", a = i + 1, a2 = st.batch_total, a3 = name),
                );
            }
            BatchEvent::FileDone(_, r) => {
                st.batch_done += 1;
                match r {
                    Ok(p) => c.log(Level::Ok, p),
                    Err(e) => c.log(Level::Error, e),
                }
            }
            BatchEvent::Done {
                ok,
                failed,
                cancelled,
            } => {
                st.batch_running = false;
                st.batch_current.clear();
                let lvl = if failed > 0 || cancelled {
                    Level::Warn
                } else {
                    Level::Ok
                };
                c.log(
                    lvl,
                    if cancelled {
                        tr!(
                            "Batch afgebroken: {a} klaar, {a2} mislukt",
                            a = ok,
                            a2 = failed
                        )
                    } else {
                        tr!("Batch klaar: {a} gelukt, {a2} mislukt", a = ok, a2 = failed)
                    },
                );
            }
        }
    }
}

/// Kaart "SCRIPTS": werkstromen kiezen, bewerken en in batch draaien.
pub fn card_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let flows = sh.edit_workflows();
    section(ui, p, tr!("SCRIPTS"));
    if flows.is_empty() {
        help_text(
            ui,
            p,
            tr!("Bewaar eerst een werkstroom (hierboven) of importeer er een."),
        );
    }
    let mut delete: Option<String> = None;
    for (name, wf) in &flows {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(name).color(p.ink)).truncate())
                .on_hover_text(
                    wf.stappen
                        .iter()
                        .enumerate()
                        .map(|(i, t)| format!("{}. {}", i + 1, t.summary()))
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            ui.label(
                RichText::new(tr!("{a} stappen", a = wf.stappen.len()))
                    .size(11.0)
                    .color(p.faint),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("×").color(p.critical))
                            .small()
                            .min_size(egui::vec2(24.0, 24.0))
                            .corner_radius(egui::CornerRadius::same(RADIUS)),
                    )
                    .on_hover_text(tr!("Verwijderen"))
                    .clicked()
                {
                    delete = Some(name.clone());
                }
                if crate::widgets::compact(ui, tr!("Bewerken")).clicked() {
                    let st = &mut sh.edit.scripts;
                    st.editor_open = true;
                    st.editor_name = name.clone();
                    st.editor_text = wf.to_json();
                    st.editor_err = None;
                }
            });
        });
    }
    if let Some(n) = delete {
        if let Some(m) = sh.edit_settings_mut()["werkstromen"].as_object_mut() {
            m.remove(&n);
        }
        let _ = sh.settings.save();
        sh.edit
            .console
            .log(Level::Info, tr!("Werkstroom verwijderd: {a}", a = n));
    }
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if normal(ui, p, tr!("Nieuw script")).clicked() {
            let text = sh.edit.workflow().to_json();
            let st = &mut sh.edit.scripts;
            st.editor_open = true;
            st.editor_name = tr!("nieuw script").into();
            st.editor_text = text;
            st.editor_err = None;
        }
        if normal(ui, p, tr!("Importeren…")).clicked() {
            if let Some(f) = crate::files::pick_file("", tr!("Werkstroom"), &["json"]) {
                match std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| Workflow::from_json(&t))
                {
                    Ok(wf) => {
                        let name = Path::new(&f)
                            .file_stem()
                            .map(|n| n.to_string_lossy().replace(".werkstroom", ""))
                            .unwrap_or_else(|| "import".into());
                        let v = serde_json::to_value(&wf).unwrap_or_default();
                        sh.save_user("werkstromen", &name, v);
                        sh.edit
                            .console
                            .log(Level::Ok, tr!("Werkstroom geïmporteerd: {a}", a = name));
                    }
                    Err(e) => sh.edit.console.log(Level::Error, e),
                }
            }
        }
        let running = sh.edit.scripts.batch_running;
        if normal(
            ui,
            p,
            if running {
                tr!("Batch bezig…")
            } else {
                tr!("Batch op een map…")
            },
        )
        .clicked()
        {
            sh.edit.scripts.batch_open = true;
        }
    });
    let st = &sh.edit.scripts;
    if st.batch_running {
        ui.add_space(6.0);
        let text = tr!(
            "{a} van {a2}: {a3}",
            a = st.batch_done,
            a2 = st.batch_total,
            a3 = Path::new(&st.batch_current)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default()
        );
        crate::fx::progress_bar(
            ui,
            p,
            Some(st.batch_done as f32 / st.batch_total.max(1) as f32),
            &text,
        );
    }
    editor_window(&ctx, p, sh);
    batch_window(&ctx, p, sh);
}

fn editor_window(ctx: &egui::Context, p: &Palette, sh: &mut Shared) {
    if !sh.edit.scripts.editor_open {
        return;
    }
    let mut open = true;
    let mut save = false;
    let mut export = false;
    let mut run = false;
    egui::Window::new(tr!("Scripteditor"))
        .open(&mut open)
        .default_size([620.0, 520.0])
        .resizable(true)
        .collapsible(false)
        .show(ctx, |ui| {
            let st = &mut sh.edit.scripts;
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Naam")).color(p.muted));
                ui.add(egui::TextEdit::singleline(&mut st.editor_name).desired_width(240.0));
            });
            ui.label(
                RichText::new(tr!("Een werkstroom als JSON: per stap \"stap\" met zijn instellingen en eventueel een \"masker\". Fouten zie je meteen hieronder."))
                    .size(11.5)
                    .color(p.muted),
            );
            let parsed = Workflow::from_json(&st.editor_text);
            ui.columns(2, |cols| {
                egui::ScrollArea::vertical()
                    .id_salt("script-tekst")
                    .max_height(360.0)
                    .show(&mut cols[0], |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut st.editor_text)
                                .code_editor()
                                .desired_rows(22)
                                .desired_width(f32::INFINITY),
                        );
                    });
                let ui = &mut cols[1];
                section(ui, p, tr!("STAPPEN"));
                match &parsed {
                    Ok(wf) => {
                        if wf.stappen.is_empty() {
                            ui.label(RichText::new(tr!("Nog geen stappen")).color(p.muted));
                        }
                        let mut linear = true;
                        for (i, t) in wf.stappen.iter().enumerate() {
                            let warn = t
                                .step
                                .kind()
                                .wants_linear()
                                .is_some_and(|w| w != linear);
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("{}.", i + 1))
                                        .family(egui::FontFamily::Monospace)
                                        .color(p.faint),
                                );
                                ui.label(RichText::new(t.summary()).color(p.ink));
                                if warn {
                                    dot(ui, p.warning);
                                    ui.label(
                                        RichText::new(if linear {
                                            tr!("hoort na de stretch")
                                        } else {
                                            tr!("hoort vóór de stretch")
                                        })
                                        .size(11.0)
                                        .color(p.ink),
                                    );
                                }
                            });
                            linear = t.step.linear_after(linear);
                        }
                    }
                    Err(e) => {
                        ui.horizontal(|ui| {
                            dot(ui, p.critical);
                            ui.label(RichText::new(tr!("Fout")).color(p.ink).strong());
                        });
                        ui.label(RichText::new(e).size(11.5).color(p.ink));
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ok = parsed.is_ok() && !st.editor_name.trim().is_empty();
                if btn(ui, p, BtnKind::Primary, ok, tr!("Bewaren"))
                    .on_disabled_hover_text(tr!("Geef het script een naam en los de fout op"))
                    .clicked()
                {
                    save = true;
                }
                if btn(ui, p, BtnKind::Normal, parsed.is_ok(), tr!("Exporteren…")).clicked() {
                    export = true;
                }
                if btn(ui, p, BtnKind::Normal, parsed.is_ok(), tr!("Op het beeld toepassen")).clicked() {
                    run = true;
                }
                if normal(ui, p, tr!("Netjes zetten")).clicked() {
                    if let Ok(wf) = &parsed {
                        st.editor_text = wf.to_json();
                    }
                }
            });
        });
    let st = &mut sh.edit.scripts;
    if !open {
        st.editor_open = false;
    }
    let parsed = Workflow::from_json(&st.editor_text);
    if let Ok(wf) = parsed {
        if save {
            let name = st.editor_name.trim().to_string();
            let v = serde_json::to_value(&wf).unwrap_or_default();
            sh.save_user("werkstromen", &name, v);
            sh.edit
                .console
                .log(Level::Ok, tr!("Script bewaard: {a}", a = name));
        }
        if export {
            let mut d = rfd::FileDialog::new()
                .add_filter(tr!("Werkstroom"), &["json"])
                .set_file_name(format!(
                    "{}.werkstroom.json",
                    sh.edit.scripts.editor_name.trim()
                ));
            if let Some(src) = &sh.edit.src {
                if let Some(dir) = Path::new(&src.path).parent() {
                    d = d.set_directory(dir);
                }
            }
            if let Some(f) = d.save_file() {
                match std::fs::write(&f, wf.to_json()) {
                    Ok(_) => sh
                        .edit
                        .console
                        .log(Level::Ok, tr!("Geëxporteerd: {a}", a = f.display())),
                    Err(e) => sh.edit.console.log(Level::Error, e.to_string()),
                }
            }
        }
        if run {
            if sh.edit.src.is_some() {
                sh.edit_replay(ctx, wf);
            } else {
                sh.edit
                    .console
                    .log(Level::Warn, tr!("Open eerst een beeld"));
            }
        }
    }
}

fn batch_window(ctx: &egui::Context, p: &Palette, sh: &mut Shared) {
    if !sh.edit.scripts.batch_open {
        return;
    }
    let flows = sh.edit_workflows();
    let mut open = true;
    let mut start: Option<Workflow> = None;
    let mut abort = false;
    egui::Window::new(tr!("Batch: werkstroom op een map"))
        .open(&mut open)
        .default_width(520.0)
        .collapsible(false)
        .show(ctx, |ui| {
            let running = sh.edit.scripts.batch_running;
            let st = &mut sh.edit.scripts;
            egui::Grid::new("batch-grid")
                .num_columns(2)
                .spacing([10.0, 8.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr!("Map")).color(p.muted));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut st.batch_dir)
                                .hint_text(tr!("map met FITS-beelden"))
                                .desired_width(300.0),
                        );
                        if normal(ui, p, tr!("Bladeren…")).clicked() {
                            if let Some(d) = crate::files::pick_folder(&st.batch_dir) {
                                st.batch_dir = d;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label("");
                    check(ui, p, &mut st.batch_recursive, RichText::new(tr!("Ook submappen")).color(p.ink));
                    ui.end_row();
                    ui.label(RichText::new(tr!("Uitvoer")).color(p.muted));
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut st.batch_out)
                                .hint_text(tr!("leeg = naast elk bestand"))
                                .desired_width(300.0),
                        );
                        if normal(ui, p, tr!("Bladeren…")).clicked() {
                            if let Some(d) = crate::files::pick_folder(&st.batch_out) {
                                st.batch_out = d;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(RichText::new(tr!("Werkstroom")).color(p.muted));
                    egui::ComboBox::from_id_salt("batch-werkstroom")
                        .selected_text(if st.batch_flow.is_empty() {
                            tr!("kiezen…").to_string()
                        } else {
                            st.batch_flow.clone()
                        })
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for (n, _) in &flows {
                                ui.selectable_value(&mut st.batch_flow, n.clone(), n);
                            }
                        });
                    ui.end_row();
                    ui.label(RichText::new(tr!("Bestanden")).color(p.muted));
                    ui.horizontal(|ui| {
                        let f = st.formats();
                        check(ui, p, &mut f.fits, RichText::new("FITS").color(p.ink));
                        check(ui, p, &mut f.png, RichText::new("PNG 16-bit").color(p.ink));
                        check(ui, p, &mut f.jpg, RichText::new("JPG").color(p.ink));
                        check(ui, p, &mut f.xisf, RichText::new("XISF").color(p.ink))
                            .on_hover_text(tr!("Het open formaat van PixInsight, met dezelfde 32-bits gegevens als de FITS"));
                    });
                    ui.end_row();
                });
            let n = fits_in(Path::new(&crate::files::clean(&st.batch_dir)), st.batch_recursive).len();
            ui.add_space(4.0);
            help_text(ui, p, &tr!("{a} FITS-beelden gevonden. Elk beeld krijgt dezelfde stappen op volle resolutie; de werkstroom komt als .werkstroom.json mee.", a = n));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let wf = flows.iter().find(|(nm, _)| *nm == st.batch_flow).map(|x| x.1.clone());
                let can = !running && n > 0 && wf.is_some();
                if btn(ui, p, BtnKind::Primary, can, tr!("Start"))
                    .on_disabled_hover_text(if running {
                        tr!("De batch loopt al")
                    } else if n == 0 {
                        tr!("Geen FITS-beelden in deze map")
                    } else {
                        tr!("Kies eerst een werkstroom")
                    })
                    .clicked()
                {
                    start = wf;
                }
                if btn(ui, p, BtnKind::Danger, running, tr!("Afbreken")).clicked() {
                    abort = true;
                }
            });
        });
    if !open {
        sh.edit.scripts.batch_open = false;
    }
    if let Some(wf) = start {
        sh.edit_batch_start(ctx, wf);
    }
    if abort {
        sh.edit_abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_fits_and_skips_results() {
        let d = std::env::temp_dir().join("ng-batch-test");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sub")).unwrap();
        for f in ["a.fits", "b.FIT", "a.bewerkt.fits", "c.png", "sub/d.fts"] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        let flat = fits_in(&d, false);
        assert_eq!(flat.len(), 2, "{flat:?}");
        assert_eq!(fits_in(&d, true).len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }
}
