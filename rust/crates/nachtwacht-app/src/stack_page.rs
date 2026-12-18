//! Scherm "Stapelen": kies de map van een nacht, Nightgazer herkent lights, darks, flats en
//! bias (FITS of Canon .CR2), laat zien wat hij gaat doen en stapelt alles tot één beeld.
//! Master darks en bias komen in een bibliotheek voor volgende nachten.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::session::{self, FrameKind, FrameMeta, Library, Plan, Source};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct StackState {
    pub dir: String,
    pub scanning: bool,
    pub frames: Vec<FrameMeta>,
    pub plan: Option<Plan>,
    pub running: bool,
    pub log: Vec<String>,
    pub result: Option<PathBuf>,
    /// Uitkomst van de laatste keer stapelen, met de kwaliteit per sub.
    pub outcome: Option<session::Outcome>,
    pub error: Option<String>,
    pub show_skipped: bool,
}

pub fn library() -> Library {
    Library::open(nachtwacht_core::settings::data_dir().join("masters"))
}

impl Shared {
    pub fn stack_scan(&mut self, ctx: &egui::Context) {
        let dir = PathBuf::from(crate::files::clean(&self.stack.dir));
        if !dir.is_dir() {
            self.stack.error = Some(tr!("Die map bestaat niet.").into());
            return;
        }
        let st = &mut self.stack;
        st.scanning = true;
        st.error = None;
        st.plan = None;
        st.result = None;
        st.outcome = None;
        self.spawn(ctx, move || {
            let frames = session::scan(&dir);
            if frames.is_empty() {
                return Msg::StackScanned(Err(tr!(
                    "Geen FITS- of CR2-bestanden gevonden in deze map (ook niet in submappen)."
                )
                .into()));
            }
            let plan = session::plan(&dir, &frames, &library());
            Msg::StackScanned(Ok(Box::new((frames, plan))))
        });
    }

    pub fn stack_run(&mut self, ctx: &egui::Context) {
        let Some(plan) = self.stack.plan.clone() else {
            return;
        };
        self.stack.running = true;
        self.stack.log.clear();
        self.stack.result = None;
        self.stack.outcome = None;
        self.stack.error = None;
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.spawn(ctx, move || {
            let mut lib = library();
            let res = session::run(&plan, &mut lib, |m| {
                let _ = tx.send(Msg::StackLine(m.to_string()));
                c.request_repaint();
            });
            Msg::StackDone(res.map(Box::new).map_err(|e| e.to_string()))
        });
    }

    pub fn stack_import(&mut self, ctx: &egui::Context, dir: String) {
        self.stack.running = true;
        self.stack.log = vec![tr!(
            "Darks en bias uit {dir} in de bibliotheek zetten…",
            dir = dir
        )];
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.spawn(ctx, move || {
            let mut lib = library();
            let res = session::import_to_library(Path::new(&dir), &mut lib, |m| {
                let _ = tx.send(Msg::StackLine(m.to_string()));
                c.request_repaint();
            });
            Msg::StackImported(res.map(|v| v.len()).map_err(|e| e.to_string()))
        });
    }
}

fn exposure(e: Option<f64>) -> String {
    session::exposure_label(e)
}

/// Groepen voor de tabel: (soort, belichting, ISO, formaat, aantal, object).
type Row = (
    Option<FrameKind>,
    Option<f64>,
    Option<i64>,
    Option<(usize, usize)>,
    usize,
    Option<String>,
);

fn groups(frames: &[FrameMeta]) -> Vec<Row> {
    let mut rows: Vec<Row> = vec![];
    for f in frames {
        let e10 = f.exposure.map(|e| (e * 10.0).round());
        let obj = if f.kind == Some(FrameKind::Light) {
            f.object.clone()
        } else {
            None
        };
        match rows.iter_mut().find(|r| {
            r.0 == f.kind
                && r.1.map(|e| (e * 10.0).round()) == e10
                && r.2 == f.iso
                && r.3 == f.size
                && r.5 == obj
        }) {
            Some(r) => r.4 += 1,
            None => rows.push((f.kind, f.exposure, f.iso, f.size, 1, obj)),
        }
    }
    let order = |k: &Option<FrameKind>| match k {
        Some(FrameKind::Light) => 0,
        Some(FrameKind::Dark) => 1,
        Some(FrameKind::Flat) => 2,
        Some(FrameKind::Bias) => 3,
        None => 4,
    };
    rows.sort_by_key(|r| order(&r.0));
    rows
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    page_header(
        ui,
        p,
        tr!("Stapelen"),
        tr!("Van de subs van een nacht naar één gestapeld beeld: kalibreren, debayeren, uitlijnen en stapelen"),
    );
    let busy = sh.stack.scanning || sh.stack.running;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut sh.stack.dir)
                .hint_text(tr!(
                    "Map van de nacht (met lights, en liefst darks, flats en bias)"
                ))
                .desired_width(ui.available_width() - 330.0),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut go = enter;
        if ui
            .add_enabled(!busy, egui::Button::new(tr!("Bladeren…")))
            .clicked()
        {
            if let Some(d) = crate::files::pick_folder(&sh.stack.dir) {
                sh.stack.dir = d;
                go = true;
            }
        }
        let recent = crate::files::recent(&sh.settings, "stapelen");
        ui.add_enabled_ui(!busy && !recent.is_empty(), |ui| {
            ui.menu_button(tr!("Recent"), |ui| {
                for d in &recent {
                    if ui.button(d).clicked() {
                        sh.stack.dir = d.clone();
                        go = true;
                        ui.close();
                    }
                }
            });
        });
        if ui
            .add_enabled(
                !busy && !sh.stack.dir.trim().is_empty(),
                egui::Button::new(tr!("Doorzoeken")),
            )
            .clicked()
        {
            go = true;
        }
        if go && !busy {
            crate::files::remember(&mut sh.settings, "stapelen", &sh.stack.dir.clone());
            sh.stack_scan(&ctx);
        }
    });
    if let Some(e) = &sh.stack.error {
        ui.label(RichText::new(e).color(p.critical));
    }
    if sh.stack.scanning {
        ui.label(RichText::new(tr!("Map doorzoeken…")).color(p.muted));
    }
    ui.add_space(6.0);

    ui.columns(2, |cols| {
        let (l, r) = cols.split_at_mut(1);
        let ui = &mut l[0];
        // --- wat er gevonden is en wat er gaat gebeuren
        if sh.stack.plan.is_some() {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("GEVONDEN"));
                egui::Grid::new("stapel-groepen")
                    .num_columns(6)
                    .striped(true)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        for h in [tr!("Soort"), "Object", tr!("Aantal"), tr!("Belichting"), "ISO", tr!("Formaat")] {
                            ui.label(RichText::new(h).color(p.muted).size(12.0));
                        }
                        ui.end_row();
                        for (k, e, iso, size, n, obj) in groups(&sh.stack.frames) {
                            ui.label(k.map(|k| k.name()).unwrap_or(tr!("Onbekend")));
                            ui.label(obj.unwrap_or_else(|| "–".into()));
                            ui.label(format!("{n}"));
                            ui.label(exposure(e));
                            ui.label(iso.map(|i| i.to_string()).unwrap_or_else(|| "–".into()));
                            ui.label(
                                size.map(|(w, h)| format!("{w} × {h}"))
                                    .unwrap_or_else(|| "–".into()),
                            );
                            ui.end_row();
                        }
                    });
            });
            ui.add_space(8.0);
            let plan = sh.stack.plan.clone().unwrap();
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, "PLAN");
                let lights = plan.lights.len();
                let total: f64 = plan
                    .groups()
                    .iter()
                    .flat_map(|g| g.lights.iter())
                    .filter_map(|f| f.exposure)
                    .sum();
                ui.label(
                    RichText::new(tr!("{lights} lights stapelen ({a} uur belichting)", lights = lights, a = format!("{:.1}", total / 3600.0)))
                    .strong(),
                );
                for (k, src) in [
                    (FrameKind::Bias, &plan.bias),
                    (FrameKind::Dark, &plan.dark),
                    (FrameKind::Flat, &plan.flat),
                ] {
                    let col = match src {
                        Source::None => p.warning,
                        _ => p.ink,
                    };
                    ui.horizontal(|ui| {
                        dot(
                            ui,
                            if matches!(src, Source::None) {
                                p.warning
                            } else {
                                p.good
                            },
                        );
                        ui.label(RichText::new(src.describe(k)).color(col));
                    });
                }
                for g in &plan.hdr {
                    ui.horizontal(|ui| {
                        dot(ui, p.accent);
                        ui.label(
                            RichText::new(tr!(
                                "HDR: ook {n} lights van {a}, apart gestapeld en samengevoegd voor een heldere kern",
                                n = g.lights.len(),
                                a = exposure(g.exposure())
                            ))
                            .color(p.ink),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.add_space(14.0);
                        ui.label(
                            RichText::new(g.dark.describe(FrameKind::Dark))
                                .size(12.0)
                                .color(p.muted),
                        );
                    });
                }
                for w in &plan.warnings {
                    ui.label(RichText::new(w).size(12.0).color(p.warning));
                }
                if !plan.skipped.is_empty() {
                    let t = tr!("{a} bestanden overgeslagen", a = plan.skipped.len());
                    if ui
                        .add(egui::Button::new(RichText::new(t).color(p.muted)).frame(false))
                        .clicked()
                    {
                        sh.stack.show_skipped = !sh.stack.show_skipped;
                    }
                    if sh.stack.show_skipped {
                        for (path, why) in plan.skipped.iter().take(50) {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            ui.label(RichText::new(format!("{name}: {why}")).size(11.5).color(p.muted));
                        }
                    }
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!("Uitvoer in {a}", a = plan.dir.join(session::OUT_DIR).display()))
                    .size(11.5)
                    .color(p.muted),
                );
                let can = !busy && lights >= 2;
                let b = egui::Button::new(
                    RichText::new(tr!("Stapelen"))
                        .strong()
                        .color(egui::Color32::from_rgb(11, 11, 20)),
                )
                .fill(if can { p.accent } else { p.surface3 })
                .min_size(egui::vec2(140.0, 32.0));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(can, b)
                        .on_disabled_hover_text(tr!("Minstens twee lights nodig"))
                        .clicked()
                    {
                        sh.stack_run(&ctx);
                    }
                });
            });
        } else if !sh.stack.scanning {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr!("Kies de map van een nacht.")).color(p.ink));
                ui.label(
                    RichText::new(
                        tr!("Nightgazer zoekt tot drie mappen diep naar FITS- en CR2-bestanden en \
                         herkent de soort aan de header van NINA (IMAGETYP) of aan namen als \
                         \"darks\" of \"flat_001\". Hij gebruikt de lights met de meest voorkomende \
                         belichting en ISO. Zijn er geen darks of bias, dan pakt hij een passende \
                         master uit de bibliotheek."),
                    )
                    .color(p.muted),
                );
            });
        }
        // --- logboek en resultaat
        let ui = &mut r[0];
        if !sh.stack.log.is_empty() || sh.stack.running {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("VOORTGANG"));
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for l in &sh.stack.log {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(l).family(egui::FontFamily::Monospace).size(12.0),
                                )
                                .truncate(),
                            );
                        }
                        if sh.stack.running {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(RichText::new(tr!("Bezig… dit kan bij een volle nacht een tijd duren.")).color(p.muted));
                            });
                        }
                    });
            });
            ui.add_space(8.0);
        }
        if let Some(res) = sh.stack.result.clone() {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("RESULTAAT"));
                ui.label(RichText::new(res.display().to_string()).strong());
                ui.horizontal(|ui| {
                    let b = egui::Button::new(
                        RichText::new(tr!("Bewerken"))
                            .strong()
                            .color(egui::Color32::from_rgb(11, 11, 20)),
                    )
                    .fill(p.accent);
                    if ui.add(b).clicked() {
                        sh.edit.path = res.display().to_string();
                        crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
                        sh.edit_open(&ctx);
                        sh.goto = Some(crate::Page::Edit);
                    }
                    if ui.button(tr!("Bekijken")).clicked() {
                        sh.image.path = res.display().to_string();
                        sh.image_open(&ctx);
                        sh.goto = Some(crate::Page::Image);
                    }
                    if ui.button(tr!("Map openen")).clicked() {
                        if let Some(d) = res.parent() {
                            open_folder(d);
                        }
                    }
                });
            });
            ui.add_space(8.0);
        }
        if let Some(o) = &sh.stack.outcome {
            quality_card(ui, p, o);
            ui.add_space(8.0);
        }
        library_card(ui, p, sh, busy);
    });
}

/// Tabel met de kwaliteit van elke sub: sterren, FWHM, ruis, gewicht en of hij meedeed.
pub fn quality_card(ui: &mut Ui, p: &Palette, o: &session::Outcome) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("KWALITEIT PER SUB"));
        let used: Vec<&session::SubQuality> =
            o.subs.iter().filter(|s| s.skipped.is_none()).collect();
        let fw: Vec<f32> = used.iter().map(|s| s.fwhm).collect();
        let med = if fw.is_empty() {
            0.0
        } else {
            let mut v = fw.clone();
            v.sort_by(f32::total_cmp);
            v[v.len() / 2]
        };
        ui.label(
            RichText::new(tr!(
                "{u} van {n} subs gebruikt · {h} belichting · FWHM mediaan {f} px",
                u = o.used,
                n = o.total,
                h = format!("{:.1} h", o.integration / 3600.0),
                f = format!("{med:.2}")
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("kwaliteit")
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("kwaliteit-grid")
                    .num_columns(7)
                    .striped(true)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for h in [
                            tr!("Sub"),
                            tr!("Belichting"),
                            tr!("Sterren"),
                            "FWHM",
                            tr!("Ruis"),
                            tr!("Gewicht"),
                            tr!("Status"),
                        ] {
                            ui.label(RichText::new(h).color(p.muted).size(11.5));
                        }
                        ui.end_row();
                        for s in &o.subs {
                            let skip = s.skipped.is_some();
                            let col = if skip { p.muted } else { p.ink };
                            ui.allocate_ui_with_layout(
                                egui::vec2(170.0, 16.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_width(170.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&s.name).size(12.0).color(col),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&s.name);
                                },
                            );
                            ui.label(RichText::new(exposure(s.exposure)).size(12.0).color(col));
                            ui.label(RichText::new(s.stars.to_string()).size(12.0).color(col));
                            let fcol = if !skip && med > 0.0 && s.fwhm > 1.3 * med {
                                p.warning
                            } else {
                                col
                            };
                            ui.label(
                                RichText::new(format!("{:.2}", s.fwhm))
                                    .size(12.0)
                                    .color(fcol),
                            );
                            ui.label(
                                RichText::new(format!("{:.5}", s.noise))
                                    .size(12.0)
                                    .color(col),
                            );
                            let (r, painter) =
                                ui.allocate_painter(egui::vec2(70.0, 10.0), egui::Sense::hover());
                            let rect = r.rect;
                            painter.rect_filled(rect, 2.0, p.surface3);
                            let mut fill = rect;
                            fill.set_width(rect.width() * s.weight.clamp(0.0, 1.0));
                            painter.rect_filled(fill, 2.0, p.accent);
                            match &s.skipped {
                                Some(why) => {
                                    ui.label(RichText::new(why).size(11.5).color(p.warning))
                                }
                                None => ui
                                    .label(RichText::new(tr!("gebruikt")).size(11.5).color(p.good)),
                            };
                            ui.end_row();
                        }
                    });
            });
    });
}

pub fn open_folder(d: &Path) {
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener).arg(d).spawn();
}

fn library_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, busy: bool) {
    let mut lib = library();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("MASTERBIBLIOTHEEK"));
        ui.label(
            RichText::new(
                tr!("Master darks en bias per ISO, belichting en formaat. Ze worden gebruikt als een \
                 nacht zelf geen darks of bias heeft."),
            )
            .size(11.5)
            .color(p.muted),
        );
        if lib.entries.is_empty() {
            ui.label(RichText::new(tr!("Nog leeg.")).color(p.muted));
        }
        let mut remove: Option<String> = None;
        for e in &lib.entries {
            ui.horizontal(|ui| {
                ui.label(e.describe());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!busy, egui::Button::new(tr!("Verwijderen")).small())
                        .clicked()
                    {
                        remove = Some(e.file.clone());
                    }
                });
            });
        }
        if let Some(f) = remove {
            let _ = lib.remove(&f);
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!busy, egui::Button::new(tr!("Darks en bias importeren…")))
                .on_hover_text(tr!("Kies een map met losse darks en/of bias (FITS of CR2); per ISO en belichting wordt er een master van gemaakt"))
                .clicked()
            {
                if let Some(d) = crate::files::pick_folder("") {
                    sh.stack_import(&ui.ctx().clone(), d);
                }
            }
            if ui.button(tr!("Map openen")).clicked() {
                let _ = std::fs::create_dir_all(&lib.dir);
                open_folder(&lib.dir);
            }
        });
    });
}
