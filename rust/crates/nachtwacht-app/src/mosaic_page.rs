//! Scherm "Mozaïek": gestapelde velden tot één groot beeld samenvoegen
//! ([`nachtwacht_solve::mosaic`]) en de namen van de objecten erop zetten
//! ([`nachtwacht_solve::annotate`]).

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::fits;
use nachtwacht_solve::annotate::{self, DrawOptions};
use nachtwacht_solve::mosaic::{self, Options, Solver};
use nachtwacht_solve::{download, Hints, ScaleHint, SolveOptions, Wcs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Eén paneel in het resultaat.
pub struct Row {
    pub name: String,
    pub from_header: bool,
    pub matched: usize,
    pub rms: f64,
    pub gain: f64,
    pub offset: f64,
    pub share: f64,
}

/// Een gemaakt mozaïek.
pub struct Done {
    pub out: PathBuf,
    pub jpg: Option<PathBuf>,
    pub size: (usize, usize),
    pub scale_arcsec: f64,
    pub coverage: f64,
    pub seam: f64,
    pub rows: Vec<Row>,
    pub notes: Vec<String>,
    /// Objecten in beeld en hoeveel er een naam kregen (met annotatie).
    pub labels: Option<(usize, usize)>,
}

pub struct MosaicState {
    pub panels: Vec<String>,
    pub out: String,
    /// Grootte ten opzichte van de panelen, in procenten.
    pub scale: u32,
    /// Overgangsbreedte in procenten van een paneel.
    pub feather: f32,
    pub match_brightness: bool,
    pub refine: bool,
    pub resolve: bool,
    pub annotate: bool,
    pub running: bool,
    pub cancel: Option<Arc<AtomicBool>>,
    pub log: Vec<String>,
    pub error: Option<String>,
    pub done: Option<Done>,
    started: bool,
}

impl Default for MosaicState {
    fn default() -> Self {
        Self {
            panels: vec![],
            out: String::new(),
            scale: 100,
            feather: 8.0,
            match_brightness: true,
            refine: true,
            resolve: false,
            annotate: true,
            running: false,
            cancel: None,
            log: vec![],
            error: None,
            done: None,
            started: false,
        }
    }
}

fn annotation_path(src: &Path) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    src.with_file_name(format!("{stem}_annotatie.jpg"))
}

/// Een vrije naam naast het eerste paneel: `mozaiek.fits`, `mozaiek-2.fits`, ...
fn default_out(first: &str) -> String {
    let dir = Path::new(first).parent().unwrap_or(Path::new("."));
    (1..)
        .map(|k| {
            if k == 1 {
                dir.join("mozaiek.fits")
            } else {
                dir.join(format!("mozaiek-{k}.fits"))
            }
        })
        .find(|p| !p.exists())
        .unwrap()
        .display()
        .to_string()
}

impl Shared {
    pub fn mosaic_run(&mut self, ctx: &egui::Context) {
        let st = &mut self.mosaic;
        let paths: Vec<PathBuf> = st
            .panels
            .iter()
            .map(|p| PathBuf::from(crate::files::clean(p)))
            .collect();
        let out = PathBuf::from(crate::files::clean(&st.out));
        if out.exists() {
            st.error = Some(tr!(
                "{a} bestaat al; kies een andere naam.",
                a = out.display()
            ));
            return;
        }
        st.running = true;
        st.error = None;
        st.done = None;
        st.log.clear();
        let cancel = Arc::new(AtomicBool::new(false));
        st.cancel = Some(cancel.clone());
        let mut o = Options {
            scale: st.scale as f64 / 100.0,
            refine: st.refine,
            resolve: st.resolve,
            ..Options::default()
        };
        o.blend.feather = st.feather as f64 / 100.0;
        o.blend.match_background = st.match_brightness;
        o.blend.match_scale = st.match_brightness;
        o.blend.cancel = Some(cancel);
        let with_names = st.annotate;
        let optics = self.settings.optics();
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.spawn(ctx, move || {
            let say = |m: &str| {
                let _ = tx.send(Msg::MosaicLine(m.to_string()));
                c.request_repaint();
            };
            let res = (|| -> Result<Done, String> {
                // de catalogus is alleen nodig als een paneel nog geen WCS heeft
                let needs = o.resolve
                    || paths.iter().any(|p| {
                        fits::read_header(p)
                            .map(|h| Wcs::from_header(&h).is_none())
                            .unwrap_or(true)
                    });
                let cat = if needs {
                    Some(download::open_default().map_err(|e| {
                        tr!(
                            "De panelen hebben nog geen plek aan de hemel en de sterrencatalogus ontbreekt ({e}). Download hem bij Apparatuur > Plate solving.",
                            e = e
                        )
                    })?)
                } else {
                    None
                };
                let scale = (optics.focal_length_mm > 0.0 && optics.pixel_um > 0.0).then(|| {
                    ScaleHint::new(
                        nachtwacht_imaging::pcc::pixel_scale(
                            optics.focal_length_mm,
                            optics.pixel_um,
                        ),
                        0.05,
                    )
                });
                let solver = cat.as_ref().map(|c| Solver {
                    catalog: c,
                    hints: Hints {
                        position: None,
                        scale,
                    },
                    options: SolveOptions {
                        timeout: std::time::Duration::from_secs(90),
                        ..SolveOptions::default()
                    },
                });
                let r = mosaic::run(&paths, solver.as_ref(), &o, say)?;
                say(tr!("bewaren"));
                fits::write(&out, &r.result.image, Some(&r.header))
                    .map_err(|e| format!("{}: {e}", out.display()))?;
                let mut done = Done {
                    out: out.clone(),
                    jpg: None,
                    size: r.layout.size,
                    scale_arcsec: r.layout.wcs.scale_arcsec(),
                    coverage: r.result.coverage,
                    seam: r.result.seam,
                    rows: r
                        .panels
                        .iter()
                        .zip(&r.result.panels)
                        .map(|(p, rep)| Row {
                            name: p.name.clone(),
                            from_header: p.from_header,
                            matched: p.matched,
                            rms: p.rms,
                            gain: rep.gain[0],
                            offset: rep.offset[0],
                            share: rep.share,
                        })
                        .collect(),
                    notes: r.result.notes.clone(),
                    labels: None,
                };
                if with_names {
                    say(tr!("namen van de objecten tekenen"));
                    let jpg = annotation_path(&out);
                    let (ls, placed) = annotate::save_jpg(
                        &r.result.image,
                        &r.layout.wcs,
                        &jpg,
                        40,
                        &DrawOptions::default(),
                    )?;
                    done.jpg = Some(jpg);
                    done.labels = Some((ls.len(), placed));
                }
                Ok(done)
            })();
            Msg::MosaicDone(res.map(Box::new))
        });
    }

    pub fn mosaic_done(&mut self, res: Result<Box<Done>, String>) {
        let st = &mut self.mosaic;
        st.running = false;
        st.cancel = None;
        match res {
            Ok(d) => st.done = Some(*d),
            Err(e) if e == nachtwacht_imaging::stack::CANCELLED => {
                st.log.push(tr!("Afgebroken.").into());
            }
            Err(e) => {
                st.error = Some(crate::files::friendly(tr!("Mozaïek maken"), &e));
            }
        }
    }
}

fn panels_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let busy = sh.mosaic.running;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("PANELEN"));
        if sh.mosaic.panels.is_empty() {
            help_text(
                ui,
                p,
                tr!("Voeg de gestapelde beelden van de velden toe (FITS, nog niet bewerkt). Met Kadreren en de sequencer neem je de panelen van een mozaïek op; stapel elk paneel apart en voeg ze hier samen."),
            );
        }
        let mut remove = None;
        for (k, path) in sh.mosaic.panels.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}", k + 1)).color(p.muted).monospace());
                path_label(ui, p, path, 64);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if compact(ui, "×")
                            .on_hover_text(tr!("Dit paneel uit de lijst halen"))
                            .clicked()
                        {
                            remove = Some(k);
                        }
                    });
                });
            });
        }
        if let Some(k) = remove {
            sh.mosaic.panels.remove(k);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if btn(ui, p, BtnKind::Normal, !busy, tr!("Panelen toevoegen…")).clicked() {
                let start = sh
                    .mosaic
                    .panels
                    .last()
                    .cloned()
                    .unwrap_or_else(|| crate::projects_page::default_root(&sh.settings).display().to_string());
                for f in crate::files::pick_files(&start, tr!("FITS-beelden"), &["fits", "fit", "fts"]) {
                    if !sh.mosaic.panels.contains(&f) {
                        sh.mosaic.panels.push(f);
                    }
                }
                if sh.mosaic.out.trim().is_empty() {
                    if let Some(first) = sh.mosaic.panels.first() {
                        sh.mosaic.out = default_out(first);
                    }
                }
            }
            if !sh.mosaic.panels.is_empty()
                && btn(ui, p, BtnKind::Normal, !busy, tr!("Lijst leegmaken")).clicked()
            {
                sh.mosaic.panels.clear();
            }
        });
    });
}

fn options_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let busy = sh.mosaic.running;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("INSTELLINGEN"));
        ui.add_enabled_ui(!busy, |ui| {
            let st = &mut sh.mosaic;
            ui.horizontal(|ui| {
                ui.label(tr!("Grootte"));
                segmented(
                    ui,
                    p,
                    &mut st.scale,
                    &[(100, "100%"), (50, "50%"), (25, "25%")],
                );
            })
            .response
            .on_hover_text(tr!(
                "100% is even scherp als de panelen. Een mozaïek van 2 × 2 velden van de 6D is dan ongeveer 70 megapixel en vraagt een paar GB geheugen; kies 50% als dat te veel is."
            ));
            ui.horizontal(|ui| {
                ui.label(tr!("Overgang"));
                ui.add(
                    egui::DragValue::new(&mut st.feather)
                        .range(1.0..=30.0)
                        .speed(0.2)
                        .suffix(" %"),
                );
            })
            .response
            .on_hover_text(tr!(
                "Over deze breedte (in procenten van een paneel) loopt het ene paneel over in het andere. Houd hem kleiner dan de overlap waarmee je hebt opgenomen."
            ));
            check(ui, p, &mut st.match_brightness, tr!("Helderheid gelijktrekken"))
                .on_hover_text(tr!(
                    "Vergelijkt de panelen in hun overlap en trekt achtergrond en doorzicht gelijk aan het middelste paneel. Aan laten, tenzij je dat zelf al gedaan hebt."
                ));
            check(ui, p, &mut st.refine, tr!("Fijn uitlijnen op sterren"))
                .on_hover_text(tr!(
                    "Legt de sterren in de overlap precies op elkaar, bovenop de plek die plate solving geeft."
                ));
            check(ui, p, &mut st.resolve, tr!("Altijd opnieuw oplossen"))
                .on_hover_text(tr!(
                    "Negeert een plek aan de hemel die al in het bestand staat en lost elk paneel opnieuw op."
                ));
            check(ui, p, &mut st.annotate, tr!("Ook een versie met de namen van de objecten"))
                .on_hover_text(tr!(
                    "Bewaart naast het mozaïek een JPG met cirkels en namen (Messier, NGC, IC) en een kompas."
                ));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(tr!("Bewaren als"));
                ui.add(
                    egui::TextEdit::singleline(&mut st.out)
                        .hint_text("mozaiek.fits")
                        .desired_width((ui.available_width() - 8.0).max(120.0)),
                );
            });
        });
        ui.add_space(8.0);
        let ready =
            !busy && sh.mosaic.panels.len() >= 2 && !sh.mosaic.out.trim().is_empty();
        ui.horizontal(|ui| {
            if btn(ui, p, BtnKind::Primary, ready, tr!("Mozaïek maken")).clicked() {
                sh.mosaic_run(ctx);
            }
            if sh.mosaic.panels.len() < 2 {
                ui.label(
                    RichText::new(tr!("Voeg minstens twee panelen toe."))
                        .size(12.0)
                        .color(p.muted),
                );
            }
        });
    });
}

fn progress_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("VOORTGANG"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(c) = &sh.mosaic.cancel {
                    let stopping = c.load(Ordering::Relaxed);
                    if btn(ui, p, BtnKind::Danger, !stopping, tr!("Afbreken")).clicked() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
            });
        });
        let line = sh.mosaic.log.last().cloned().unwrap_or_default();
        crate::fx::progress_bar(ui, p, None, &line);
    });
}

fn result_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let Some(d) = &sh.mosaic.done else { return };
    let (out, jpg) = (d.out.clone(), d.jpg.clone());
    let mut open: Option<crate::Page> = None;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("RESULTAAT"));
        ui.label(
            RichText::new(out.file_name().unwrap_or_default().to_string_lossy())
                .size(15.0)
                .strong(),
        );
        ui.label(
            RichText::new(tr!(
                "{w} × {h} pixels ({s}″ per pixel), {c}% gevuld",
                w = d.size.0,
                h = d.size.1,
                s = format!("{:.2}", d.scale_arcsec),
                c = format!("{:.0}", d.coverage * 100.0)
            ))
            .size(12.0)
            .color(p.muted),
        );
        if let Some((n, placed)) = d.labels {
            ui.label(
                RichText::new(tr!(
                    "{a} objecten uit de catalogus in beeld, {b} met naam getekend",
                    a = n,
                    b = placed
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        path_label(ui, p, &out.display().to_string(), 80);
        ui.add_space(6.0);
        egui::Grid::new("mozaiek-panelen")
            .num_columns(5)
            .striped(true)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for h in [
                    tr!("Paneel"),
                    tr!("Plek aan de hemel"),
                    tr!("Fijn uitgelijnd"),
                    tr!("Helderheid"),
                    tr!("Aandeel"),
                ] {
                    ui.label(RichText::new(h).color(p.muted).size(12.0));
                }
                ui.end_row();
                for r in &d.rows {
                    ui.label(&r.name);
                    ui.label(if r.from_header {
                        tr!("uit het bestand")
                    } else {
                        tr!("opgelost")
                    });
                    if r.matched > 0 {
                        ui.label(tr!(
                            "{a} sterren, {b} px",
                            a = r.matched,
                            b = format!("{:.2}", r.rms)
                        ));
                    } else {
                        ui.label(RichText::new("–").color(p.muted));
                    }
                    ui.label(format!("×{:.3} {:+.4}", r.gain, r.offset));
                    ui.label(format!("{:.0}%", r.share * 100.0));
                    ui.end_row();
                }
            });
        for n in &d.notes {
            ui.add_space(4.0);
            notice(ui, p, NoticeKind::Warning, n, None);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let exists = out.is_file();
            if btn(ui, p, BtnKind::Primary, exists, tr!("Bewerken")).clicked() {
                open = Some(crate::Page::Edit);
            }
            if btn(ui, p, BtnKind::Normal, exists, tr!("Bekijken")).clicked() {
                open = Some(crate::Page::Image);
            }
            if let Some(dir) = out.parent() {
                let label = if jpg.is_some() {
                    tr!("Map met de versie met namen openen")
                } else {
                    tr!("Map openen")
                };
                if normal(ui, p, label).clicked() {
                    crate::stack_page::open_folder(dir);
                }
            }
        });
    });
    let path = out.display().to_string();
    match open {
        Some(crate::Page::Edit) => {
            sh.edit.path = path.clone();
            crate::files::remember(&mut sh.settings, "bewerken", &path);
            sh.edit_open(ctx);
            sh.goto = Some(crate::Page::Edit);
        }
        Some(pg) => {
            sh.image.path = path;
            sh.image_open(ctx);
            sh.goto = Some(pg);
        }
        None => {}
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    page_header(
        ui,
        p,
        tr!("Mozaïek"),
        tr!("Gestapelde velden tot één groot beeld samenvoegen, zonder naden"),
    );
    if !sh.mosaic.started {
        sh.mosaic.started = true;
        // voor schermafdrukken en proeven: alle FITS-bestanden uit een map, en meteen maken
        if let Some(dir) = std::env::var_os("NACHTWACHT_MOSAIC_DEMO") {
            let mut files: Vec<String> = std::fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|f| {
                    f.extension().is_some_and(|x| x == "fits")
                        && !f
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("mozaiek"))
                })
                .map(|f| f.display().to_string())
                .collect();
            files.sort();
            if let Some(first) = files.first() {
                sh.mosaic.out = default_out(first);
            }
            sh.mosaic.panels = files;
            if sh.mosaic.panels.len() >= 2 {
                sh.mosaic_run(&ctx);
            }
        }
    }
    if let Some(e) = sh.mosaic.error.clone() {
        notice(ui, p, NoticeKind::Error, &e, None);
        ui.add_space(6.0);
    }
    let gap = ui.spacing().item_spacing.x;
    let total = ui.available_width();
    let left = ((total - gap) * 0.5).max(260.0);
    let right = (total - left - gap).max(240.0);
    let top = egui::Layout::top_down(egui::Align::Min);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(left, 0.0), top, |ui| {
            ui.set_width(left);
            panels_card(ui, p, sh);
        });
        ui.allocate_ui_with_layout(egui::vec2(right, 0.0), top, |ui| {
            ui.set_width(right);
            options_card(ui, p, sh, &ctx);
        });
    });
    if sh.mosaic.running {
        ui.add_space(8.0);
        progress_card(ui, p, sh);
    }
    if sh.mosaic.done.is_some() {
        ui.add_space(8.0);
        result_card(ui, p, sh, &ctx);
    }
}
