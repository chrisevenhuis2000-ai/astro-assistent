//! Scherm "Stapelen": kies de map van een nacht, Nightgazer herkent lights, darks, flats en
//! bias (FITS of Canon .CR2), laat zien wat hij gaat doen en stapelt alles tot één beeld.
//! Master darks en bias komen in een bibliotheek voor volgende nachten.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::cosmetic::CosmeticOptions;
use nachtwacht_imaging::drizzle::{self, DitherStats, DrizzleOptions, Verdict};
use nachtwacht_imaging::localnorm::LocalNormOptions;
use nachtwacht_imaging::session::{self, FrameKind, FrameMeta, Library, Plan, Source};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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
    /// Afbreken van het lopende stapelen.
    pub cancel: Option<Arc<AtomicBool>>,
    /// `NACHTWACHT_STACK_RUN` is al gestart.
    pub auto_started: bool,
}

/// De stapelinstellingen uit de instellingen (`"stapelen"`).
pub fn stack_options(settings: &nachtwacht_core::settings::Settings) -> session::Options {
    session::Options::from_json(settings.data.get("stapelen"))
}

/// Laatst gemeten dithering en FWHM (voor het drizzle-advies vóór het stapelen).
pub fn last_dither(settings: &nachtwacht_core::settings::Settings) -> Option<(DitherStats, f32)> {
    let v = &settings.data["stapelen_meting"];
    let f = |k: &str| v[k].as_f64().map(|x| x as f32);
    Some((
        DitherStats {
            frames: v["frames"].as_u64()? as usize,
            spread: f("spreiding")?,
            phase_cover: f("fasen")?,
            bayer_cover: f("bayerfasen")?,
        },
        f("fwhm").unwrap_or(0.0),
    ))
}

/// Dithering en FWHM van een uitkomst bewaren.
pub fn remember_dither(settings: &mut nachtwacht_core::settings::Settings, o: &session::Outcome) {
    let Some(d) = o.dither else {
        return;
    };
    let mut fw: Vec<f32> = o
        .subs
        .iter()
        .filter(|s| s.skipped.is_none())
        .map(|s| s.fwhm)
        .collect();
    fw.sort_by(f32::total_cmp);
    let fwhm = fw.get(fw.len() / 2).copied().unwrap_or(0.0);
    *settings.section_mut("stapelen_meting") = serde_json::json!({
        "frames": d.frames,
        "spreiding": d.spread,
        "fasen": d.phase_cover,
        "bayerfasen": d.bayer_cover,
        "fwhm": fwhm,
    });
    let _ = settings.save();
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
        let opts = stack_options(&self.settings);
        let cancel = Arc::new(AtomicBool::new(false));
        self.stack.cancel = Some(cancel.clone());
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.spawn(ctx, move || {
            let mut lib = library();
            let res = session::run_with(&plan, &mut lib, &opts, Some(cancel), |m| {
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

/// Groepen voor de tabel: (soort, belichting, ISO, formaat, aantal, object, filter).
type Row = (
    Option<FrameKind>,
    Option<f64>,
    Option<i64>,
    Option<(usize, usize)>,
    usize,
    Option<String>,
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
                && r.6 == f.filter
        }) {
            Some(r) => r.4 += 1,
            None => rows.push((f.kind, f.exposure, f.iso, f.size, 1, obj, f.filter.clone())),
        }
    }
    let order = |k: &Option<FrameKind>| match k {
        Some(FrameKind::Light) => 0,
        Some(FrameKind::Dark) => 1,
        Some(FrameKind::Flat) => 2,
        Some(FrameKind::Bias) => 3,
        None => 4,
    };
    rows.sort_by_key(|r| {
        (
            order(&r.0),
            nachtwacht_imaging::channels::Slot::order(r.6.as_deref()),
        )
    });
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
                        for (k, e, iso, size, n, obj, filter) in groups(&sh.stack.frames) {
                            let kind = k.map(|k| k.name()).unwrap_or(tr!("Onbekend"));
                            match filter {
                                Some(f) => ui.label(format!(
                                    "{kind} · {}",
                                    session::filter_label(Some(&f))
                                )),
                                None => ui.label(kind),
                            };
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
                let lights: usize = if plan.multi_filter() {
                    plan.all().iter().map(|q| q.all_lights()).sum()
                } else {
                    plan.lights.len()
                };
                let total: f64 = plan
                    .all()
                    .iter()
                    .flat_map(|q| q.groups())
                    .flat_map(|g| g.lights)
                    .filter_map(|f| f.exposure)
                    .sum();
                ui.label(
                    RichText::new(tr!("{lights} lights stapelen ({a} uur belichting)", lights = lights, a = format!("{:.1}", total / 3600.0)))
                    .strong(),
                );
                if plan.multi_filter() {
                    filter_plan(ui, p, &plan);
                }
                for (k, src) in [
                    (FrameKind::Bias, &plan.bias),
                    (FrameKind::Dark, &plan.dark),
                    (FrameKind::Flat, &plan.flat),
                ] {
                    if k == FrameKind::Flat && plan.multi_filter() {
                        continue; // per filter in de tabel
                    }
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
                    if sh.stack.running {
                        if let Some(c) = &sh.stack.cancel {
                            let stopping = c.load(Ordering::Relaxed);
                            if ui
                                .add_enabled(!stopping, egui::Button::new(tr!("Afbreken")))
                                .on_hover_text(tr!("Stopt na het frame of de strook waar hij nu mee bezig is"))
                                .clicked()
                            {
                                c.store(true, Ordering::Relaxed);
                            }
                        }
                    }
                });
            });
            ui.add_space(8.0);
            options_card(ui, p, sh, busy, plan.lights.len());
        } else if !sh.stack.scanning {
            // lege toestand: nog geen map gekozen (voorbeeld voor de andere tabbladen)
            let mut pick = false;
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                pick = empty_state(
                    ui,
                    p,
                    Illustration::Frames,
                    tr!("Kies de map van een nacht"),
                    tr!("Nightgazer zoekt de lights, darks, flats en bias zelf bij elkaar en maakt er één beeld van."),
                    Some(tr!("Map kiezen…")),
                );
                more_help(
                    ui,
                    p,
                    "stapelen-map",
                    tr!("Nightgazer zoekt tot drie mappen diep naar FITS- en CR2-bestanden en \
                         herkent de soort aan de header van NINA (IMAGETYP) of aan namen als \
                         \"darks\" of \"flat_001\". Hij gebruikt de lights met de meest voorkomende \
                         belichting en ISO. Zijn er geen darks of bias, dan pakt hij een passende \
                         master uit de bibliotheek."),
                );
            });
            if pick {
                if let Some(d) = crate::files::pick_folder(&sh.stack.dir) {
                    sh.stack.dir = d;
                    crate::files::remember(&mut sh.settings, "stapelen", &sh.stack.dir.clone());
                    sh.stack_scan(&ctx);
                }
            }
        } else {
            // map doorzoeken: laadindicator in plaats van een lege kaart
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    crate::fx::orbit_spinner(ui, p, 22.0);
                    ui.label(RichText::new(tr!("Map doorzoeken…")).color(p.muted));
                });
                ui.add_space(6.0);
                for w in [0.9, 0.7, 0.8] {
                    crate::fx::skeleton(ui, p, egui::vec2(ui.available_width() * w, 12.0));
                }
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
        if let Some(o) = sh.stack.outcome.clone() {
            if !o.filters.is_empty() {
                filter_card(ui, p, sh, &o);
                ui.add_space(8.0);
            }
        }
        if let Some(o) = &sh.stack.outcome {
            quality_card(ui, p, o);
            ui.add_space(8.0);
        }
        library_card(ui, p, sh, busy);
    });
}

/// Het plan per filter (mono of smalband): lights, belichting, flat en darks per filter.
fn filter_plan(ui: &mut Ui, p: &Palette, plan: &Plan) {
    ui.label(
        RichText::new(tr!(
            "Per filter een eigen master, daarna alle masters op één referentie (L, anders Hα) gelegd en bijgesneden. Darks en bias gelden voor alle filters."
        ))
        .size(12.0)
        .color(p.muted),
    );
    ui.add_space(4.0);
    egui::Grid::new("stapel-filters")
        .num_columns(5)
        .striped(true)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            for h in [
                tr!("Filter"),
                tr!("Lights"),
                tr!("Belichting"),
                tr!("Flat"),
                tr!("Darks"),
            ] {
                ui.label(RichText::new(h).color(p.muted).size(12.0));
            }
            ui.end_row();
            for q in plan.all() {
                ui.label(RichText::new(q.filter_label()).strong());
                let secs: f64 = q
                    .groups()
                    .iter()
                    .flat_map(|g| g.lights.iter())
                    .filter_map(|l| l.exposure)
                    .sum();
                let mut exps: Vec<String> =
                    q.groups().iter().map(|g| exposure(g.exposure())).collect();
                exps.dedup();
                ui.label(format!("{}", q.all_lights()));
                ui.label(format!(
                    "{} · {}",
                    exps.join(" + "),
                    session::integration_label(secs)
                ));
                match &q.flat {
                    Source::None => {
                        ui.label(RichText::new(tr!("geen flat")).color(p.warning));
                    }
                    Source::Frames(v) => {
                        ui.label(tr!("{a} frames", a = v.len()));
                    }
                    Source::Library(_) => {
                        ui.label(tr!("bibliotheek"));
                    }
                }
                ui.label(match &q.dark {
                    Source::None => RichText::new(tr!("geen")).color(p.warning),
                    Source::Frames(v) => RichText::new(tr!("{a} frames", a = v.len())),
                    Source::Library(_) => RichText::new(tr!("bibliotheek")),
                });
                ui.end_row();
            }
        });
    ui.add_space(4.0);
}

/// Uitkomst per filter: stapel, uitlijning, uitsnede en het eerste kleurbeeld, met een knop
/// naar Combineren.
fn filter_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, o: &session::Outcome) {
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("PER FILTER"));
        egui::Grid::new("stapel-filteruitkomst")
            .num_columns(5)
            .striped(true)
            .spacing([14.0, 5.0])
            .show(ui, |ui| {
                for h in [tr!("Filter"), tr!("Subs"), tr!("Integratie"), tr!("Flat"), tr!("Uitlijning")] {
                    ui.label(RichText::new(h).color(p.muted).size(12.0));
                }
                ui.end_row();
                for f in &o.filters {
                    ui.label(RichText::new(f.label()).strong());
                    ui.label(format!("{}/{}", f.used, f.total));
                    ui.label(session::integration_label(f.integration));
                    if f.flat {
                        ui.label(RichText::new("✓").color(p.good));
                    } else {
                        ui.label(RichText::new(tr!("geen")).color(p.warning));
                    }
                    let al = if f.reference {
                        RichText::new(tr!("referentie")).color(p.accent)
                    } else if let Some(a) = &f.align {
                        RichText::new(tr!(
                            "{a} sterren · {b} px · {c}°",
                            a = a.matched,
                            b = format!("{:.2}", a.rms),
                            c = format!("{:+.2}", a.rotation)
                        ))
                    } else {
                        RichText::new(tr!("niet gelukt")).color(p.warning)
                    };
                    ui.label(al);
                    ui.end_row();
                }
            });
        if let Some(c) = &o.crop {
            ui.label(
                RichText::new(tr!(
                    "Gemeenschappelijk deel: {w} × {h} px (vanaf {x}, {y})",
                    w = c.width,
                    h = c.height,
                    x = c.x,
                    y = c.y
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        if let Some((path, what)) = &o.colour {
            ui.label(
                RichText::new(tr!(
                    "Kleurbeeld ({a}): {b}",
                    a = what,
                    b = path.file_name().unwrap_or_default().to_string_lossy()
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
        let b = egui::Button::new(
            RichText::new(tr!("Combineren…"))
                .strong()
                .color(egui::Color32::from_rgb(11, 11, 20)),
        )
        .fill(p.accent);
        if ui
            .add(b)
            .on_hover_text(tr!("De masters per filter in het tabblad Combineren zetten (RGB, LRGB of een smalbandpalet)"))
            .clicked()
        {
            sh.combine_from_outcome(&ctx, o);
            sh.goto = Some(crate::Page::Combine);
        }
        });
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
        for x in o.extras().into_iter().skip(o.filter_lines().len()) {
            let warn = x.starts_with('⚠');
            ui.label(
                RichText::new(x)
                    .size(12.0)
                    .color(if warn { p.warning } else { p.ink }),
            );
        }
        if let Some(d) = &o.drizzle_stack {
            ui.label(
                RichText::new(tr!(
                    "Drizzle-beeld: {a}",
                    a = d.file_name().unwrap_or_default().to_string_lossy()
                ))
                .size(11.5)
                .color(p.muted),
            );
        }
        ui.add_space(4.0);
        // vaste hoogte: anders krijgt de tabel alleen wat er op het scherm nog over is
        let table_h = (o.subs.len() as f32 * 24.0 + 30.0).min(260.0);
        egui::ScrollArea::vertical()
            .id_salt("kwaliteit-subs")
            .min_scrolled_height(table_h)
            .max_height(260.0)
            .show(ui, |ui| {
                egui::Grid::new("kwaliteit-grid")
                    .num_columns(7)
                    .striped(true)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        // sterren en ruis staan in de tooltip van de naam, zodat de tabel
                        // in de kolom past
                        for h in [
                            tr!("Sub"),
                            tr!("Belichting"),
                            "FWHM",
                            tr!("Gewicht"),
                            "dx, dy",
                            tr!("Pixels"),
                            tr!("Status"),
                        ] {
                            ui.label(RichText::new(h).color(p.muted).size(11.5));
                        }
                        ui.end_row();
                        for s in &o.subs {
                            let skip = s.skipped.is_some();
                            let col = if skip { p.muted } else { p.ink };
                            ui.allocate_ui_with_layout(
                                egui::vec2(110.0, 16.0),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_width(110.0);
                                    ui.set_max_width(110.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&s.name).size(12.0).color(col),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(tr!(
                                        "{a}: {b} sterren, ruis {c}",
                                        a = s.name.clone(),
                                        b = s.stars,
                                        c = format!("{:.5}", s.noise)
                                    ));
                                },
                            );
                            ui.label(RichText::new(exposure(s.exposure)).size(12.0).color(col));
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
                            let (r, painter) =
                                ui.allocate_painter(egui::vec2(50.0, 10.0), egui::Sense::hover());
                            let rect = r.rect;
                            painter.rect_filled(rect, 2.0, p.surface3);
                            let mut fill = rect;
                            fill.set_width(rect.width() * s.weight.clamp(0.0, 1.0));
                            painter.rect_filled(fill, 2.0, p.accent);
                            ui.label(
                                RichText::new(
                                    s.shift
                                        .map(|(x, y)| format!("{x:+.1}, {y:+.1}"))
                                        .unwrap_or_else(|| "–".into()),
                                )
                                .size(12.0)
                                .color(col),
                            )
                            .on_hover_text(tr!("Verschuiving ten opzichte van de referentie (px): zo zie je of het ditheren werkte"));
                            ui.label(
                                RichText::new(
                                    s.cosmetic
                                        .map(|c| c.to_string())
                                        .unwrap_or_else(|| "–".into()),
                                )
                                .size(12.0)
                                .color(col),
                            )
                            .on_hover_text(tr!("Door de cosmetische correctie vervangen pixels"));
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

/// Eén regel uitleg onder een optie.
fn hint(ui: &mut Ui, p: &Palette, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(24.0);
        ui.add(egui::Label::new(RichText::new(text).size(11.5).color(p.muted)).wrap());
    });
}

/// Keuze voor drizzle in het scherm.
#[derive(Clone, Copy, PartialEq)]
enum DrizzleChoice {
    Off,
    Bayer1,
    Two,
    TwoBayer,
}

/// Stapelopties: cosmetische correctie, lokale normalisatie en drizzle. Wordt meteen in de
/// instellingen bewaard; het tabblad Automatisch gebruikt dezelfde.
pub fn options_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, busy: bool, subs: usize) {
    let mut o = stack_options(&sh.settings);
    let before = o;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("STAPELOPTIES"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !busy && o != session::Options::default(),
                        egui::Button::new(RichText::new(tr!("Standaard")).size(11.5)).small().min_size(egui::vec2(24.0, 24.0)),
                    )
                    .on_hover_text(tr!("Cosmetisch aan (met een dark), lokale normalisatie en drizzle uit"))
                    .clicked()
                {
                    o = session::Options::default();
                }
            });
        });
        ui.add_enabled_ui(!busy, |ui| {
            ui.spacing_mut().slider_width = 90.0;
            // rondjes van de keuzes duidelijk zichtbaar op de kaart (zoals `check`)
            {
                let v = &mut ui.visuals_mut().widgets;
                v.inactive.bg_stroke = egui::Stroke::new(1.5, p.muted);
                v.inactive.bg_fill = p.page;
                v.inactive.weak_bg_fill = p.page;
                v.hovered.bg_stroke = egui::Stroke::new(1.5, p.accent);
            }
            // --- cosmetisch
            let mut cos = !o.cosmetic.is_off();
            if check(ui, p, &mut cos, RichText::new(tr!("Cosmetische correctie")).strong()).changed() {
                o.cosmetic = if cos {
                    CosmeticOptions::default()
                } else {
                    CosmeticOptions::OFF
                };
            }
            hint(ui, p, tr!("Hete pixels uit de master dark en dode uit de flat vervangen, vóór het debayeren. Alleen met een master dark (of met zoeken per frame)."));
            if cos {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    let mut on = o.cosmetic.dark_sigma.is_some();
                    let mut v = o.cosmetic.dark_sigma.unwrap_or(5.0);
                    check(ui, p, &mut on, tr!("uit de dark, drempel"));
                    ui.add_enabled(on, egui::Slider::new(&mut v, 3.0..=10.0).step_by(0.5).suffix(" σ"));
                    o.cosmetic.dark_sigma = on.then_some(v);
                });
                let mut on = o.cosmetic.auto_hot.is_some() || o.cosmetic.auto_cold.is_some();
                let mut hv = o.cosmetic.auto_hot.unwrap_or(6.0);
                let mut cv = o.cosmetic.auto_cold.unwrap_or(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    check(ui, p, &mut on, tr!("ook per frame zoeken"));
                });
                if on {
                    ui.horizontal(|ui| {
                        ui.add_space(48.0);
                        ui.label(tr!("heet"));
                        ui.add(egui::Slider::new(&mut hv, 4.0..=12.0).step_by(0.5).suffix(" σ"));
                        ui.add_space(8.0);
                        ui.label(tr!("koud"));
                        ui.add(egui::Slider::new(&mut cv, 4.0..=12.0).step_by(0.5).suffix(" σ"));
                    });
                }
                o.cosmetic.auto_hot = on.then_some(hv);
                o.cosmetic.auto_cold = on.then_some(cv);
                hint(ui, p, tr!("Per frame zoeken helpt bij een warme nacht of zonder darks; sterkernen worden overgeslagen."));
            }
            ui.add_space(6.0);
            // --- lokale normalisatie
            let mut ln = o.local_norm.is_some();
            if check(ui, p, &mut ln, RichText::new(tr!("Lokale normalisatie")).strong()).changed() {
                o.local_norm = ln.then(LocalNormOptions::default);
            }
            hint(ui, p, tr!("Maakt de achtergrond van elke sub per vak gelijk aan de referentie: beter bij gradiënten die per sub verschillen (maan, lantaarnpaal, schemering)."));
            if let Some(l) = o.local_norm.as_mut() {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.label(tr!("vakgrootte"));
                    ui.add(egui::Slider::new(&mut l.grid, 64..=512).step_by(32.0).suffix(" px"));
                });
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    check(ui, p, &mut l.scale, tr!("ook de schaal (uit sterflux)"));
                });
            }
            ui.add_space(6.0);
            // --- drizzle
            let mut choice = match o.drizzle {
                None => DrizzleChoice::Off,
                Some(d) if d.scale == 1 => DrizzleChoice::Bayer1,
                Some(d) if d.bayer => DrizzleChoice::TwoBayer,
                Some(_) => DrizzleChoice::Two,
            };
            let was = choice;
            ui.horizontal(|ui| {
                ui.label(RichText::new("Drizzle").strong());
                ui.radio_value(&mut choice, DrizzleChoice::Off, tr!("uit"));
                ui.radio_value(&mut choice, DrizzleChoice::Bayer1, tr!("Bayer 1×"))
                    .on_hover_text(tr!("Kleur rechtstreeks uit het mozaïek, zonder debayeren; zelfde formaat"));
                ui.radio_value(&mut choice, DrizzleChoice::Two, "2×")
                    .on_hover_text(tr!("Fijner rooster voor onderbemonsterde sterren; het beeld wordt 4× zo groot"));
                ui.radio_value(&mut choice, DrizzleChoice::TwoBayer, tr!("2× Bayer"));
            });
            if choice != was {
                o.drizzle = match choice {
                    DrizzleChoice::Off => None,
                    DrizzleChoice::Bayer1 => Some(DrizzleOptions::bayer_1x()),
                    DrizzleChoice::Two => Some(DrizzleOptions::default()),
                    DrizzleChoice::TwoBayer => Some(DrizzleOptions {
                        bayer: true,
                        ..Default::default()
                    }),
                };
            }
            hint(ui, p, tr!("Vraagt dithering (PHD2) en tientallen subs; de gewone stapel wordt ook bewaard."));
            if let Some(d) = o.drizzle.as_mut() {
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    ui.label("pixfrac");
                    ui.add(egui::Slider::new(&mut d.pixfrac, 0.3..=1.0).step_by(0.05));
                });
                let last = last_dither(&sh.settings);
                let fwhm = last.map(|l| l.1).filter(|f| *f > 0.0);
                let (v, why) = drizzle::advice(subs, last.as_ref().map(|l| &l.0), fwhm, d);
                ui.horizontal(|ui| {
                    ui.add_space(24.0);
                    dot(
                        ui,
                        match v {
                            Verdict::Good => p.good,
                            Verdict::Doubtful => p.warning,
                            Verdict::Bad => p.critical,
                        },
                    );
                    ui.add(egui::Label::new(RichText::new(why).size(11.5).color(p.ink)).wrap());
                });
                if let Some((ds, _)) = last {
                    let measured = tr!(
                        "{n} subs in deze map · laatst gemeten dithering: {a} px spreiding, {b}% van de subpixelfasen",
                        n = subs,
                        a = format!("{:.1}", ds.spread),
                        b = format!("{:.0}", 100.0 * ds.phase_cover)
                    );
                    hint(ui, p, &measured);
                }
            }
        });
    });
    if o != before {
        *sh.settings.section_mut("stapelen") = o.to_json();
        let _ = sh.settings.save();
    }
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
                        .add_enabled(!busy, egui::Button::new(tr!("Verwijderen")).small().min_size(egui::vec2(24.0, 24.0)))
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
