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
    Library::open(nachtwacht_core::settings::user_dir().join("masters"))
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

/// Waar een lopende stapel (of automatische nacht) is, afgeleid uit de regels die de
/// verwerking meldt. De stappen horen bij [`RUN_STEPS`] (en bij Automatisch nog afwerken en
/// mailen erachter).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunStage {
    /// 0 masters, 1 kalibreren + debayeren, 2 uitlijnen + stapelen, 3 klaar (stapel bewaard),
    /// 4 afwerken, 5 mailen.
    pub step: usize,
    /// Voortgang binnen de stap, als die bekend is (bv. 12 van 40 frames gekalibreerd).
    pub fraction: Option<f32>,
    /// De laatste regel, voor onder de balk.
    pub line: String,
}

/// De namen van de stappen van het stapelen (vertaald).
pub(crate) fn run_steps() -> [&'static str; 4] {
    [
        tr!("Masters"),
        tr!("Kalibreren en debayeren"),
        tr!("Uitlijnen en stapelen"),
        tr!("Resultaat"),
    ]
}

/// Deel van een vertaald sjabloon vóór de eerste `{…}`.
fn template_head(s: &'static str) -> &'static str {
    let t = nachtwacht_i18n::t(s);
    t.split('{').next().unwrap_or(t)
}

/// Deel van een vertaald sjabloon na de laatste `}`.
fn template_tail(s: &'static str) -> &'static str {
    let t = nachtwacht_i18n::t(s);
    t.rsplit('}').next().unwrap_or(t)
}

/// Leidt de stap af uit het logboek (in de taal van de app: de verwerking meldt vertaalde
/// regels). Regels die niets zeggen over de stap (waarschuwingen, notities) slaan we over.
pub(crate) fn run_stage(log: &[String]) -> RunStage {
    let mut st = RunStage {
        step: 0,
        fraction: None,
        line: String::new(),
    };
    let cal = template_head("Gekalibreerd {a}/{n}");
    let master = template_head("Master {a} uit {a2} frames…");
    let from_lib = template_tail("{a}: uit de bibliotheek");
    let made = template_tail("{a}: master al gemaakt");
    let stacking = nachtwacht_i18n::t("Uitlijnen en stapelen…");
    let hdr = nachtwacht_i18n::t("Belichtingen samenvoegen (HDR)…");
    let done = template_head("Klaar: {used} van {n} lights gestapeld in {a}");
    let finish = template_head("Afwerken {a}/{n}: {s}");
    let mail = template_head("E-mail versturen naar {a}…");
    for l in log {
        let l = l.trim();
        if l.is_empty() {
            continue;
        }
        if let Some(rest) = l.strip_prefix(cal) {
            // "12/40"
            let mut it = rest.split('/');
            let a = it.next().and_then(|x| x.trim().parse::<f32>().ok());
            let n = it.next().and_then(|x| x.trim().parse::<f32>().ok());
            st.step = 1;
            st.fraction = match (a, n) {
                (Some(a), Some(n)) if n > 0.0 => Some((a / n).clamp(0.0, 1.0)),
                _ => None,
            };
        } else if l.starts_with(master) || l.ends_with(from_lib) || l.ends_with(made) {
            st.step = 0;
            st.fraction = None;
        } else if l == stacking || l == hdr {
            st.step = 2;
            st.fraction = None;
        } else if l.starts_with(done) {
            st.step = 3;
            st.fraction = None;
        } else if let Some(rest) = l.strip_prefix(finish) {
            let mut it = rest.split(':').next().unwrap_or("").split('/');
            let a = it.next().and_then(|x| x.trim().parse::<f32>().ok());
            let n = it.next().and_then(|x| x.trim().parse::<f32>().ok());
            st.step = 4;
            st.fraction = match (a, n) {
                (Some(a), Some(n)) if n > 0.0 => Some(((a - 1.0) / n).clamp(0.0, 1.0)),
                _ => None,
            };
        } else if l.starts_with(mail) {
            st.step = 5;
            st.fraction = None;
        } else {
            // andere regels veranderen de stap niet, maar zijn wel de laatste melding
        }
        st.line = l.to_string();
    }
    st
}

/// Voortgang van het stapelen: stappenbalk, balk voor de huidige stap en het logboek
/// ingeklapt eronder.
fn progress_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let running = sh.stack.running;
        ui.horizontal(|ui| {
            section(ui, p, tr!("VOORTGANG"));
            if running {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(c) = &sh.stack.cancel {
                        let stopping = c.load(Ordering::Relaxed);
                        let r = btn(ui, p, BtnKind::Danger, !stopping, tr!("Afbreken"))
                            .on_hover_text(tr!(
                                "Stopt na het frame of de strook waar hij nu mee bezig is"
                            ));
                        if r.clicked() {
                            c.store(true, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let stage = run_stage(&sh.stack.log);
        let importing = running && sh.stack.cancel.is_none();
        if running && !importing {
            ui.add_space(4.0);
            let steps = run_steps();
            stepper(ui, p, &steps, stage.step.min(3), true);
            ui.add_space(8.0);
            let label = match stage.step {
                0 => tr!("Kalibratiemasters maken of uit de bibliotheek halen…"),
                1 => tr!("Elke sub kalibreren (en debayeren bij een kleurencamera)…"),
                2 => tr!("Sterren zoeken, uitlijnen en stapelen… dit duurt het langst."),
                _ => tr!("Afronden…"),
            };
            crate::fx::progress_bar(ui, p, stage.fraction, label);
        } else if importing {
            ui.add_space(4.0);
            crate::fx::progress_bar(ui, p, None, tr!("Masters maken voor de bibliotheek…"));
        }
        if running {
            if let Some(c) = &sh.stack.cancel {
                if c.load(Ordering::Relaxed) {
                    ui.add_space(4.0);
                    help_text(ui, p, tr!("Afbreken gevraagd: stopt na de huidige stap."));
                }
            }
        }
        if !stage.line.is_empty() {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(&stage.line)
                        .family(egui::FontFamily::Monospace)
                        .size(12.0)
                        .color(p.muted),
                )
                .truncate(),
            );
        }
        ui.add_space(4.0);
        egui::CollapsingHeader::new(
            RichText::new(tr!("Logboek ({a} regels)", a = sh.stack.log.len()))
                .size(12.5)
                .color(p.accent),
        )
        .id_salt("stapel-logboek")
        .default_open(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("stapel-log")
                .max_height(220.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for l in &sh.stack.log {
                        ui.add(
                            egui::Label::new(
                                RichText::new(l)
                                    .family(egui::FontFamily::Monospace)
                                    .size(12.0),
                            )
                            .truncate(),
                        );
                    }
                });
        });
    });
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
        // knoppen rechts: Bladeren, Recent, Doorzoeken (samen ongeveer 300 px)
        let r = ui.add(
            egui::TextEdit::singleline(&mut sh.stack.dir)
                .hint_text(tr!(
                    "Map van de nacht (met lights, en liefst darks, flats en bias)"
                ))
                .desired_width((ui.available_width() - 330.0).max(160.0)),
        );
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let mut go = enter;
        if btn(ui, p, BtnKind::Normal, !busy, tr!("Bladeren…")).clicked() {
            if let Some(d) = crate::files::pick_folder(&sh.stack.dir) {
                sh.stack.dir = d;
                go = true;
            }
        }
        let recent = crate::files::recent(&sh.settings, "stapelen");
        ui.add_enabled_ui(!busy && !recent.is_empty(), |ui| {
            ui.menu_button(tr!("Recent"), |ui| {
                for d in &recent {
                    if ui
                        .button(short_path(d, 60))
                        .on_hover_text(d.as_str())
                        .clicked()
                    {
                        sh.stack.dir = d.clone();
                        go = true;
                        ui.close();
                    }
                }
            })
            .response
            .on_disabled_hover_text(tr!("Nog geen recente mappen"));
        });
        if btn(
            ui,
            p,
            BtnKind::Normal,
            !busy && !sh.stack.dir.trim().is_empty(),
            tr!("Doorzoeken"),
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
    if let Some(e) = sh.stack.error.clone() {
        ui.add_space(6.0);
        notice(ui, p, NoticeKind::Error, &e, None);
    }
    ui.add_space(8.0);

    // tijdens het stapelen staat de voortgang over de volle breedte bovenaan (de stappen
    // passen dan naast elkaar); daarna rechts, ingeklapt tot de laatste regel
    if sh.stack.running {
        progress_card(ui, p, sh);
        ui.add_space(8.0);
    }
    let top = egui::Layout::top_down(egui::Align::Min);
    ui.columns(2, |cols| {
        let (l, r) = cols.split_at_mut(1);
        l[0].with_layout(top, |ui| {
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
                    ui.add_space(4.0);
                    notice(ui, p, NoticeKind::Warning, w, None);
                }
                if !plan.skipped.is_empty() {
                    let t = tr!("{a} bestanden overgeslagen", a = plan.skipped.len());
                    let arrow = if sh.stack.show_skipped { "▾" } else { "▸" };
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(format!("{arrow} {t}")).size(12.5).color(p.muted),
                            )
                            .frame(false),
                        )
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
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Uitvoer in")).size(12.0).color(p.muted));
                    path_label(
                        ui,
                        p,
                        &plan.dir.join(session::OUT_DIR).display().to_string(),
                        64,
                    );
                });
                ui.add_space(8.0);
                let can = !busy && lights >= 2;
                ui.horizontal(|ui| {
                    let r = btn(ui, p, BtnKind::Primary, can, tr!("Stapelen"));
                    let r = if busy {
                        r.on_disabled_hover_text(tr!("Er loopt al iets; wacht tot het klaar is"))
                    } else {
                        r.on_disabled_hover_text(tr!("Minstens twee lights nodig"))
                    };
                    if r.clicked() {
                        sh.stack_run(&ctx);
                    }
                    if sh.stack.running {
                        crate::fx::orbit_spinner(ui, p, 20.0);
                        ui.label(RichText::new(tr!("Bezig met stapelen…")).color(p.muted));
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
        });
        // --- voortgang en resultaat
        r[0].with_layout(top, |ui| {
        if !sh.stack.running && !sh.stack.log.is_empty() {
            progress_card(ui, p, sh);
            ui.add_space(8.0);
        }
        if let Some(res) = sh.stack.result.clone() {
            let multi = sh
                .stack
                .outcome
                .as_ref()
                .is_some_and(|o| !o.filters.is_empty());
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                crate::fx::fade_in(ui, egui::Id::unique(("stapel-resultaat", &res)));
                ui.horizontal(|ui| {
                    crate::icons::icon(ui, crate::icons::Icon::Good, 16.0, p.good_text);
                    section(ui, p, tr!("RESULTAAT"));
                });
                let name = res
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                ui.label(RichText::new(name).strong().color(p.ink));
                path_label(ui, p, &res.display().to_string(), 72);
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    // bij meerdere filters is Combineren (kaart hieronder) de volgende stap
                    let kind = if multi {
                        BtnKind::Normal
                    } else {
                        BtnKind::Primary
                    };
                    if btn(ui, p, kind, true, tr!("Bewerken")).clicked() {
                        sh.edit.path = res.display().to_string();
                        crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
                        sh.edit_open(&ctx);
                        sh.goto = Some(crate::Page::Edit);
                    }
                    if normal(ui, p, tr!("Bekijken")).clicked() {
                        sh.image.path = res.display().to_string();
                        sh.image_open(&ctx);
                        sh.goto = Some(crate::Page::Image);
                    }
                    if normal(ui, p, tr!("Map openen")).clicked() {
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
        ui.add_space(4.0);
        ui.horizontal(|ui| {
        if primary(ui, p, tr!("Combineren…"))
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

/// Inspringing van de uitleg en de instellingen onder een optie: gelijk met de tekst naast
/// het vinkje.
const INDENT: f32 = 24.0;

/// Inhoud onder een optie, ingesprongen tot onder de tekst van het vinkje.
fn indented(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.add_space(INDENT);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui)
        });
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
                    .add_enabled_ui(!busy && o != session::Options::default(), |ui| {
                        compact(ui, tr!("Standaard"))
                    })
                    .inner
                    .on_hover_text(tr!("Cosmetisch aan (met een dark), lokale normalisatie en drizzle uit, winsorized sigma, alleen wazige subs afkeuren"))
                    .clicked()
                {
                    o = session::Options::default();
                }
            });
        });
        ui.add_space(4.0);
        ui.add_enabled_ui(!busy, |ui| {
            ui.spacing_mut().slider_width = 120.0;
            // --- cosmetisch
            let mut cos = !o.cosmetic.is_off();
            if check(ui, p, &mut cos, RichText::new(tr!("Cosmetische correctie")).strong()).changed() {
                o.cosmetic = if cos {
                    CosmeticOptions::default()
                } else {
                    CosmeticOptions::OFF
                };
            }
            indented(ui, |ui| {
                help_text(ui, p, tr!("Hete pixels uit de master dark en dode uit de flat vervangen, vóór het debayeren. Alleen met een master dark (of met zoeken per frame)."));
                if !cos {
                    return;
                }
                ui.horizontal(|ui| {
                    let mut on = o.cosmetic.dark_sigma.is_some();
                    let mut v = o.cosmetic.dark_sigma.unwrap_or(5.0);
                    check(ui, p, &mut on, tr!("uit de dark, drempel"));
                    ui.add_enabled(on, egui::Slider::new(&mut v, 3.0..=10.0).step_by(0.5).suffix(" σ"));
                    o.cosmetic.dark_sigma = on.then_some(v);
                });
                let mut on = o.cosmetic.auto_hot.is_some() || o.cosmetic.auto_cold.is_some();
                let mut hv = o.cosmetic.auto_hot.unwrap_or(6.0);
                let mut cv = o.cosmetic.auto_cold.unwrap_or(6.0);
                check(ui, p, &mut on, tr!("ook per frame zoeken"));
                if on {
                    indented(ui, |ui| {
                        egui::Grid::new("stapel-cosmetisch")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(tr!("heet"));
                                ui.add(egui::Slider::new(&mut hv, 4.0..=12.0).step_by(0.5).suffix(" σ"));
                                ui.end_row();
                                ui.label(tr!("koud"));
                                ui.add(egui::Slider::new(&mut cv, 4.0..=12.0).step_by(0.5).suffix(" σ"));
                                ui.end_row();
                            });
                    });
                }
                o.cosmetic.auto_hot = on.then_some(hv);
                o.cosmetic.auto_cold = on.then_some(cv);
                help_text(ui, p, tr!("Per frame zoeken helpt bij een warme nacht of zonder darks; sterkernen worden overgeslagen."));
            });
            ui.add_space(10.0);
            // --- lokale normalisatie
            let mut ln = o.local_norm.is_some();
            if check(ui, p, &mut ln, RichText::new(tr!("Lokale normalisatie")).strong()).changed() {
                o.local_norm = ln.then(LocalNormOptions::default);
            }
            indented(ui, |ui| {
                help_text(ui, p, tr!("Maakt de achtergrond van elke sub per vak gelijk aan de referentie: beter bij gradiënten die per sub verschillen (maan, lantaarnpaal, schemering)."));
                if let Some(l) = o.local_norm.as_mut() {
                    ui.horizontal(|ui| {
                        ui.label(tr!("vakgrootte"));
                        ui.add(egui::Slider::new(&mut l.grid, 64..=512).step_by(32.0).suffix(" px"));
                    });
                    check(ui, p, &mut l.scale, tr!("ook de schaal (uit sterflux)"));
                }
            });
            ui.add_space(10.0);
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
                ui.add_space(8.0);
                segmented(
                    ui,
                    p,
                    &mut choice,
                    &[
                        (DrizzleChoice::Off, tr!("uit")),
                        (DrizzleChoice::Bayer1, tr!("Bayer 1×")),
                        (DrizzleChoice::Two, "2×"),
                        (DrizzleChoice::TwoBayer, tr!("2× Bayer")),
                    ],
                );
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
            indented(ui, |ui| {
                // uitleg bij de gekozen soort (vroeger in de hover van de keuzerondjes)
                match choice {
                    DrizzleChoice::Bayer1 => {
                        help_text(ui, p, tr!("Kleur rechtstreeks uit het mozaïek, zonder debayeren; zelfde formaat"));
                    }
                    DrizzleChoice::Two | DrizzleChoice::TwoBayer => {
                        help_text(ui, p, tr!("Fijner rooster voor onderbemonsterde sterren; het beeld wordt 4× zo groot"));
                    }
                    DrizzleChoice::Off => {}
                }
                help_text(ui, p, tr!("Vraagt dithering (PHD2) en tientallen subs; de gewone stapel wordt ook bewaard."));
                if let Some(d) = o.drizzle.as_mut() {
                    ui.horizontal(|ui| {
                        ui.label("pixfrac");
                        ui.add(egui::Slider::new(&mut d.pixfrac, 0.3..=1.0).step_by(0.05));
                    });
                    let last = last_dither(&sh.settings);
                    let fwhm = last.map(|l| l.1).filter(|f| *f > 0.0);
                    let (v, why) = drizzle::advice(subs, last.as_ref().map(|l| &l.0), fwhm, d);
                    let kind = match v {
                        Verdict::Good => NoticeKind::Good,
                        Verdict::Doubtful => NoticeKind::Warning,
                        Verdict::Bad => NoticeKind::Error,
                    };
                    notice(ui, p, kind, &why, None);
                    if let Some((ds, _)) = last {
                        let measured = tr!(
                            "{n} subs in deze map · laatst gemeten dithering: {a} px spreiding, {b}% van de subpixelfasen",
                            n = subs,
                            a = format!("{:.1}", ds.spread),
                            b = format!("{:.0}", 100.0 * ds.phase_cover)
                        );
                        help_text(ui, p, &measured);
                    }
                }
            });
            ui.add_space(10.0);
            // --- verwerping van uitschieters
            use nachtwacht_imaging::integrate::Rejection;
            let mut rej = o
                .rejection
                .unwrap_or(nachtwacht_imaging::stack::StackOptions::default().rejection);
            let label = |name: &str| -> String {
                match name {
                    "winsor" => tr!("Winsorized sigma (standaard)").into(),
                    "sigma" => tr!("Sigma clipping").into(),
                    "lineair" => tr!("Lineaire fit").into(),
                    "esd" => tr!("ESD-toets").into(),
                    "percentiel" => tr!("Percentiel").into(),
                    "minmax" => tr!("Min/max").into(),
                    _ => tr!("Geen").into(),
                }
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Verwerping")).strong());
                ui.add_space(8.0);
                let mut name = rej.name();
                egui::ComboBox::from_id_salt("stapel-verwerping")
                    .selected_text(label(name))
                    .show_ui(ui, |ui| {
                        for n in Rejection::NAMES {
                            ui.selectable_value(&mut name, n, label(n));
                        }
                    });
                if name != rej.name() {
                    rej = Rejection::from_name(name).unwrap_or(rej);
                }
            });
            indented(ui, |ui| {
                let help = match rej {
                    Rejection::Winsorized { .. } => tr!("Goed voor de meeste nachten vanaf ongeveer 10 subs: haalt vliegtuigen, satellieten en kosmische straling weg."),
                    Rejection::Sigma { .. } => tr!("Eenvoudiger dan winsorized; bij weinig subs iets minder trefzeker."),
                    Rejection::LinearFit { .. } => tr!("Legt per pixel een lijn door de gesorteerde waarden. Het best vanaf 20 subs en als de hemel in de loop van de nacht lichter of donkerder werd."),
                    Rejection::Esd { .. } => tr!("Statistische toets (generalized ESD) die zelf bepaalt hoeveel waarden uitschieters zijn. Het best vanaf 25 subs; trager dan de rest."),
                    Rejection::Percentile { .. } => tr!("Voor heel weinig subs (minder dan 8): verwerpt wat te ver van de mediaan ligt."),
                    Rejection::MinMax { .. } => tr!("Gooit per pixel altijd de laagste en de hoogste waarden weg. Ruw, maar zeker; kost signaal."),
                    Rejection::None => tr!("Niets verwerpen: alleen voor proeven. Satellieten en vliegtuigen blijven zichtbaar."),
                };
                help_text(ui, p, help);
                if let Some((mut lo, mut hi)) = rej.limits() {
                    let (lo_label, hi_label, range, step): (&str, &str, std::ops::RangeInclusive<f32>, f64) = match rej {
                        Rejection::Esd { .. } => (tr!("hoogstens deel uitschieters"), tr!("significantie"), 0.01..=0.5, 0.01),
                        Rejection::Percentile { .. } => (tr!("onder de mediaan"), tr!("boven de mediaan"), 0.01..=0.5, 0.01),
                        Rejection::MinMax { .. } => (tr!("laagste weg"), tr!("hoogste weg"), 0.0..=5.0, 1.0),
                        _ => (tr!("laag"), tr!("hoog"), 1.5..=8.0, 0.1),
                    };
                    let sigma = matches!(
                        rej,
                        Rejection::Winsorized { .. } | Rejection::Sigma { .. } | Rejection::LinearFit { .. }
                    );
                    egui::Grid::new("stapel-verwerping-grenzen")
                        .num_columns(2)
                        .spacing([12.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(lo_label);
                            ui.add(egui::Slider::new(&mut lo, range.clone()).step_by(step).suffix(if sigma { " σ" } else { "" }));
                            ui.end_row();
                            ui.label(hi_label);
                            ui.add(egui::Slider::new(&mut hi, range).step_by(step).suffix(if sigma { " σ" } else { "" }));
                            ui.end_row();
                        });
                    rej = rej.with_limits(Some(lo), Some(hi));
                }
            });
            o.rejection =
                (rej != nachtwacht_imaging::stack::StackOptions::default().rejection).then_some(rej);
            ui.add_space(10.0);
            // --- subs keuren
            ui.label(RichText::new(tr!("Subs keuren vóór het stapelen")).strong());
            indented(ui, |ui| {
                crate::subs_page::rules_editor(ui, p, &mut o.select);
                help_text(ui, p, tr!("Bekijk in het tabblad Subs keuren welke opnamen hierdoor afvallen en waarom."));
            });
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
        help_text(
            ui,
            p,
            tr!("Master darks en bias per ISO, belichting en formaat. Ze worden gebruikt als een \
                 nacht zelf geen darks of bias heeft."),
        );
        ui.add_space(6.0);
        if lib.entries.is_empty() {
            ui.label(RichText::new(tr!("Nog leeg.")).color(p.muted));
        }
        let mut remove: Option<String> = None;
        for e in &lib.entries {
            ui.horizontal(|ui| {
                dot(ui, p.good);
                let w = (ui.available_width() - 110.0).max(80.0);
                ui.scope(|ui| {
                    ui.set_max_width(w);
                    ui.add(egui::Label::new(RichText::new(e.describe()).color(p.ink)).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(
                                RichText::new(tr!("Verwijderen")).size(12.0).color(p.critical),
                            )
                            .small()
                            .min_size(egui::vec2(24.0, 24.0))
                            .corner_radius(egui::CornerRadius::same(RADIUS)),
                        )
                        .on_hover_text(tr!("Deze master uit de bibliotheek verwijderen"))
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
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if btn(ui, p, BtnKind::Normal, !busy, tr!("Darks en bias importeren…"))
                .on_hover_text(tr!("Kies een map met losse darks en/of bias (FITS of CR2); per ISO en belichting wordt er een master van gemaakt"))
                .clicked()
            {
                if let Some(d) = crate::files::pick_folder("") {
                    sh.stack_import(&ui.ctx().clone(), d);
                }
            }
            if normal(ui, p, tr!("Map openen")).clicked() {
                let _ = std::fs::create_dir_all(&lib.dir);
                open_folder(&lib.dir);
            }
        });
    });
}
