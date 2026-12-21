//! Scherm "Subs keuren": de opnamen van een nacht meten ([`nachtwacht_imaging::subframes`]),
//! ze achter elkaar bekijken (blink), de slechte opzijzetten en de scherpte over het veld
//! (tilt, veldkromming) aflezen.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, Color32, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::session::{self, FrameKind};
use nachtwacht_imaging::stretch::{self, StfParams};
use nachtwacht_imaging::subframes::{self, FieldMap, Quality, Rules, ASIDE, GRID};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Breedte van de kleine weergaven om te vergelijken.
const THUMB: usize = 480;

/// Eén gemeten sub, zoals de werkdraad hem aanlevert.
pub struct Raw {
    pub path: PathBuf,
    pub quality: Quality,
    pub field: Option<FieldMap>,
    pub aside: bool,
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub quality: Quality,
    pub field: Option<FieldMap>,
    /// Staat in de map `afgekeurd`.
    pub aside: bool,
    /// Eigen oordeel: `Some(true)` = afkeuren, `Some(false)` = toch houden.
    pub manual: Option<bool>,
    pub tex: egui::TextureHandle,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    Name,
    Fwhm,
    Stars,
    Background,
}

#[derive(Clone, Copy, PartialEq)]
pub enum FieldOf {
    Night,
    Sub,
}

pub struct SubsState {
    pub dir: String,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub sort: Sort,
    pub field_of: FieldOf,
    pub playing: bool,
    /// Beelden per seconde bij het afspelen.
    pub fps: f32,
    last_step: f64,
    pub running: bool,
    pub cancel: Option<Arc<AtomicBool>>,
    /// Gemeten en totaal.
    pub progress: (usize, usize),
    pub skipped: Vec<String>,
    pub error: Option<String>,
    pub note: Option<String>,
    /// Belichtingsadvies uit de bias en een light van deze nacht (`Err` = waarom niet).
    pub advice: Option<Result<nachtwacht_imaging::exposure::Advice, String>>,
    started: bool,
}

impl Default for SubsState {
    fn default() -> Self {
        Self {
            dir: String::new(),
            rows: vec![],
            selected: 0,
            sort: Sort::Name,
            field_of: FieldOf::Night,
            playing: false,
            fps: 3.0,
            last_step: 0.0,
            running: false,
            cancel: None,
            progress: (0, 0),
            skipped: vec![],
            error: None,
            note: None,
            advice: None,
            started: false,
        }
    }
}

/// De lights van een nacht, met erbij wat al opzij gezet is.
fn list(dir: &Path) -> Vec<(PathBuf, bool)> {
    let lights = |d: &Path| -> Vec<PathBuf> {
        session::scan(d)
            .into_iter()
            .filter(|m| matches!(m.kind, Some(FrameKind::Light) | None))
            .map(|m| m.path)
            .collect()
    };
    let mut out: Vec<(PathBuf, bool)> = lights(dir).into_iter().map(|p| (p, false)).collect();
    // opzij gezette subs staan in `afgekeurd` naast de opnamen (de gewone zoektocht slaat die
    // map over)
    let mut dirs: Vec<PathBuf> = out
        .iter()
        .filter_map(|(p, _)| p.parent().map(Path::to_path_buf))
        .collect();
    dirs.push(dir.to_path_buf());
    dirs.sort();
    dirs.dedup();
    for d in dirs {
        let a = d.join(ASIDE);
        if a.is_dir() {
            out.extend(lights(&a).into_iter().map(|p| (p, true)));
        }
    }
    out.sort_by(|a, b| a.0.file_name().cmp(&b.0.file_name()));
    out
}

/// Belichtingsadvies uit twee bias-opnamen en een light van dezelfde ISO in de map van de
/// nacht. `Err` zegt wat er ontbreekt.
fn advice(
    dir: &Path,
    lights: &[(PathBuf, bool)],
) -> Result<nachtwacht_imaging::exposure::Advice, String> {
    let all = session::scan(dir);
    let meta = |p: &Path| all.iter().find(|m| m.path == p);
    // een light uit het midden van de nacht, niet opzij gezet
    let usable: Vec<&PathBuf> = lights.iter().filter(|l| !l.1).map(|l| &l.0).collect();
    let light = *usable
        .get(usable.len() / 2)
        .ok_or_else(|| tr!("Geen lights om het advies op te baseren.").to_string())?;
    let lm = meta(light);
    let iso = lm.and_then(|m| m.iso);
    let seconds = lm.and_then(|m| m.exposure).unwrap_or(0.0) as f32;
    let bias: Vec<&PathBuf> = all
        .iter()
        .filter(|m| m.kind == Some(FrameKind::Bias) && (iso.is_none() || m.iso == iso))
        .map(|m| &m.path)
        .collect();
    if bias.len() < 2 {
        return Err(tr!(
            "Voor een belichtingsadvies zijn twee bias-opnamen met dezelfde ISO als de lights nodig in de map van de nacht (kortste sluitertijd; afdekken hoeft 's nachts niet)."
        )
        .to_string());
    }
    let read = |p: &Path| nachtwacht_imaging::fits::read(p).map_err(|e| e.to_string());
    let ((a, _), (b, _), (l, _)) = (read(bias[0])?, read(bias[1])?, read(light)?);
    nachtwacht_imaging::exposure::advise(&a, &b, &l, seconds)
}

fn advice_card(ui: &mut Ui, p: &Palette, sh: &Shared) {
    let Some(a) = &sh.subs.advice else { return };
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("BELICHTINGSADVIES"));
        match a {
            Ok(a) => {
                let lines = a.lines();
                ui.label(RichText::new(&lines[0]).color(p.ink));
                for l in &lines[1..] {
                    ui.label(RichText::new(l).size(12.0).color(p.muted));
                }
                ui.add_space(4.0);
                egui::Grid::new("subs-advies")
                    .num_columns(8)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new(tr!("sub")).size(12.0).color(p.muted));
                        for t in [30.0f32, 60.0, 120.0, 180.0, 300.0, 600.0] {
                            ui.label(RichText::new(format!("{t:.0} s")).monospace());
                        }
                        ui.end_row();
                        ui.label(RichText::new(tr!("verlies")).size(12.0).color(p.muted));
                        for t in [30.0f32, 60.0, 120.0, 180.0, 300.0, 600.0] {
                            let loss = a.loss_at(t);
                            let col = if loss <= 0.05 {
                                p.good
                            } else if loss <= 0.10 {
                                p.warning
                            } else {
                                p.critical
                            };
                            ui.label(
                                RichText::new(format!("{:.0}%", loss * 100.0))
                                    .monospace()
                                    .color(col),
                            );
                        }
                        ui.end_row();
                    });
                help_text(
                    ui,
                    p,
                    tr!("Verlies aan signaal/ruis door de uitleesruis, bij dezelfde totale belichtingstijd. Gemeten uit de bias en een light van deze nacht; geldt voor deze ISO en deze hemel."),
                );
            }
            Err(e) => {
                help_text(ui, p, e);
            }
        }
    });
}

/// Kleine weergave als RGBA, met de stretch `stf` (per kanaal).
fn to_rgba(img: &nachtwacht_imaging::Image, stf: &[StfParams]) -> Vec<u8> {
    let n = img.width * img.height;
    let mut out = vec![255u8; n * 4];
    for c in 0..3 {
        let src = img.plane(c.min(img.channels - 1));
        let s = stf[c.min(stf.len() - 1)];
        let range = (s.highlights - s.shadows).max(1e-6);
        for (i, v) in src.iter().enumerate() {
            let x = stretch::mtf(s.midtones, ((v - s.shadows) / range).clamp(0.0, 1.0));
            out[i * 4 + c] = (x * 255.0 + 0.5) as u8;
        }
    }
    out
}

impl Shared {
    pub fn subs_measure(&mut self, ctx: &egui::Context) {
        let dir = PathBuf::from(crate::files::clean(&self.subs.dir));
        let st = &mut self.subs;
        st.error = None;
        st.note = None;
        if !dir.is_dir() {
            st.error = Some(tr!("{a} is geen map.", a = dir.display()));
            return;
        }
        st.rows.clear();
        st.advice = None;
        st.skipped.clear();
        st.selected = 0;
        st.playing = false;
        st.running = true;
        st.progress = (0, 0);
        let cancel = Arc::new(AtomicBool::new(false));
        st.cancel = Some(cancel.clone());
        crate::files::remember(&mut self.settings, "stapelen", &dir.display().to_string());
        let tx = self.tx.clone();
        let c = ctx.clone();
        self.spawn(ctx, move || {
            let files = list(&dir);
            if files.is_empty() {
                return Msg::SubsDone(Err(tr!("Geen lights gevonden in {a}.", a = dir.display())));
            }
            let _ = tx.send(Msg::SubsProgress(0, files.len()));
            // één stretch voor alle subs (die van de eerste): zo vallen wolken, dauw en een
            // lichtere hemel meteen op bij het doorbladeren
            let mut stf: Option<Vec<StfParams>> = None;
            for (k, (path, aside)) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                match subframes::load(path) {
                    Ok(l) => {
                        let m = subframes::measure_loaded(path, &l);
                        let th = subframes::thumbnail(&l, THUMB);
                        let stf = stf.get_or_insert_with(|| {
                            (0..th.channels)
                                .map(|c| stretch::auto_stf(th.plane(c), -2.8, 0.2))
                                .collect()
                        });
                        let _ = tx.send(Msg::SubsRow(Box::new(Raw {
                            path: path.clone(),
                            quality: m.quality,
                            field: m.field,
                            aside: *aside,
                            size: [th.width, th.height],
                            rgba: to_rgba(&th, stf),
                        })));
                    }
                    Err(e) => {
                        let _ = tx.send(Msg::SubsSkipped(format!(
                            "{}: {e}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        )));
                    }
                }
                let _ = tx.send(Msg::SubsProgress(k + 1, files.len()));
                c.request_repaint();
            }
            let _ = tx.send(Msg::SubsAdvice(advice(&dir, &files)));
            Msg::SubsDone(Ok(()))
        });
    }

    pub fn subs_row(&mut self, ctx: &egui::Context, r: Raw) {
        let name = r
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let ci = egui::ColorImage::from_rgba_unmultiplied(r.size, &r.rgba);
        let tex = ctx.load_texture(format!("sub-{name}"), ci, egui::TextureOptions::LINEAR);
        self.subs.rows.push(Row {
            path: r.path,
            name,
            quality: r.quality,
            field: r.field,
            aside: r.aside,
            manual: None,
            tex,
        });
    }

    pub fn subs_done(&mut self, res: Result<(), String>) {
        let st = &mut self.subs;
        st.running = false;
        st.cancel = None;
        if let Err(e) = res {
            st.error = Some(e);
        }
    }
}

/// Oordeel per sub: reden van de regels, en of hij per saldo afvalt.
struct Verdicts {
    reason: Vec<Option<String>>,
    medians: subframes::Medians,
}

impl Verdicts {
    fn rejected(&self, k: usize, row: &Row) -> bool {
        row.manual.unwrap_or(self.reason[k].is_some())
    }
}

fn verdicts(rows: &[Row], rules: &Rules) -> Verdicts {
    let q: Vec<Quality> = rows.iter().map(|r| r.quality).collect();
    Verdicts {
        reason: subframes::judge(&q, rules),
        medians: subframes::medians(&q),
    }
}

fn order(st: &SubsState) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..st.rows.len()).collect();
    let q = |k: usize| &st.rows[k].quality;
    match st.sort {
        Sort::Name => {}
        Sort::Fwhm => idx.sort_by(|a, b| q(*b).fwhm.total_cmp(&q(*a).fwhm)),
        Sort::Stars => idx.sort_by_key(|k| q(*k).stars),
        Sort::Background => idx.sort_by(|a, b| q(*b).background.total_cmp(&q(*a).background)),
    }
    idx
}

/// Regels om subs af te keuren, als instelbare lijst.
pub fn rules_editor(ui: &mut Ui, p: &Palette, r: &mut Rules) {
    #[derive(Clone, Copy, PartialEq)]
    enum Preset {
        Default,
        Strict,
        Off,
        Own,
    }
    let mut preset = if *r == Rules::default() {
        Preset::Default
    } else if *r == Rules::strict() {
        Preset::Strict
    } else if *r == Rules::NONE {
        Preset::Off
    } else {
        Preset::Own
    };
    let was = preset;
    segmented(
        ui,
        p,
        &mut preset,
        &[
            (Preset::Default, tr!("standaard")),
            (Preset::Strict, tr!("streng")),
            (Preset::Off, tr!("uit")),
            (Preset::Own, tr!("eigen")),
        ],
    );
    if preset != was {
        match preset {
            Preset::Default => *r = Rules::default(),
            Preset::Strict => *r = Rules::strict(),
            Preset::Off => *r = Rules::NONE,
            Preset::Own => {}
        }
    }
    ui.add_space(4.0);
    ui.spacing_mut().slider_width = 70.0;
    let line = |ui: &mut Ui,
                v: &mut Option<f32>,
                label: &str,
                def: f32,
                range: std::ops::RangeInclusive<f32>,
                suffix: &str,
                hint: &str| {
        ui.horizontal(|ui| {
            let mut on = v.is_some();
            let mut x = v.unwrap_or(def);
            check(ui, p, &mut on, label).on_hover_text(hint);
            ui.add_enabled(
                on,
                egui::Slider::new(&mut x, range)
                    .step_by(0.05)
                    .fixed_decimals(2)
                    .suffix(suffix),
            );
            *v = on.then_some(x);
        });
    };
    line(
        ui,
        &mut r.max_fwhm_ratio,
        tr!("wazig: FWHM boven"),
        1.6,
        1.1..=3.0,
        tr!(" × mediaan"),
        tr!("Sterren dikker dan zoveel keer de mediaan van de nacht: slechte seeing, een wolk of uit focus."),
    );
    line(
        ui,
        &mut r.max_eccentricity,
        tr!("langwerpig: eccentriciteit boven"),
        0.6,
        0.3..=0.95,
        "",
        tr!("0 is rond. Vanaf ongeveer 0,5 zie je met het oog dat sterren eivormig zijn: wind, een volgfout of een stoot tegen het statief."),
    );
    line(
        ui,
        &mut r.min_stars_ratio,
        tr!("weinig sterren: minder dan"),
        0.6,
        0.1..=0.95,
        tr!(" × mediaan"),
        tr!("Veel minder sterren dan de rest: een wolk of dauw op de lens."),
    );
    line(
        ui,
        &mut r.max_background_ratio,
        tr!("lichte hemel: achtergrond boven"),
        1.5,
        1.1..=5.0,
        tr!(" × mediaan"),
        tr!("De hemel is veel lichter dan in de rest van de nacht: maan, schemering of een lamp."),
    );
    line(
        ui,
        &mut r.max_noise_ratio,
        tr!("ruizig: ruis boven"),
        1.5,
        1.1..=5.0,
        tr!(" × mediaan"),
        tr!("Meer ruis dan de rest, meestal samen met een lichtere hemel."),
    );
}

fn folder_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let busy = sh.subs.running;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut sh.subs.dir)
                    .hint_text(tr!("Map met de opnamen van een nacht"))
                    .desired_width((ui.available_width() - 330.0).max(160.0)),
            );
            let mut go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if btn(ui, p, BtnKind::Normal, !busy, tr!("Bladeren…")).clicked() {
                if let Some(d) = crate::files::pick_folder(&sh.subs.dir) {
                    sh.subs.dir = d;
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
                            sh.subs.dir = d.clone();
                            go = true;
                            ui.close();
                        }
                    }
                });
            });
            if btn(
                ui,
                p,
                BtnKind::Primary,
                !busy && !sh.subs.dir.trim().is_empty(),
                tr!("Meten"),
            )
            .clicked()
            {
                go = true;
            }
            if go && !busy {
                sh.subs_measure(ctx);
            }
        });
        if busy {
            ui.add_space(6.0);
            let (a, b) = sh.subs.progress;
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 110.0).max(120.0);
                ui.allocate_ui(egui::vec2(w, 0.0), |ui| {
                    crate::fx::progress_bar(
                        ui,
                        p,
                        (b > 0).then(|| a as f32 / b as f32),
                        &if b > 0 {
                            tr!("sub {a} van {b} meten", a = (a + 1).min(b), b = b)
                        } else {
                            tr!("opnamen zoeken").to_string()
                        },
                    );
                });
                if let Some(c) = &sh.subs.cancel {
                    let stopping = c.load(Ordering::Relaxed);
                    if btn(ui, p, BtnKind::Danger, !stopping, tr!("Afbreken")).clicked() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
    });
}

fn table_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, v: &Verdicts, idx: &[usize]) {
    let busy = sh.subs.running;
    let mut note = None;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("SUBS"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // van rechts naar links opgebouwd: de lijst staat daarom omgekeerd
                segmented(
                    ui,
                    p,
                    &mut sh.subs.sort,
                    &[
                        (Sort::Background, tr!("hemel")),
                        (Sort::Stars, tr!("sterren")),
                        (Sort::Fwhm, "FWHM"),
                        (Sort::Name, tr!("volgorde")),
                    ],
                );
                ui.label(RichText::new(tr!("Sorteren")).size(12.0).color(p.muted));
            });
        });
        let st = &mut sh.subs;
        let rejected = st
            .rows
            .iter()
            .enumerate()
            .filter(|(k, r)| !r.aside && v.rejected(*k, r))
            .count();
        let aside = st.rows.iter().filter(|r| r.aside).count();
        ui.label(
            RichText::new(tr!(
                "{n} subs · {a} afgekeurd · {b} opzij gezet · mediaan FWHM {f} px, {s} sterren",
                n = st.rows.len(),
                a = rejected,
                b = aside,
                f = format!("{:.2}", v.medians.fwhm),
                s = format!("{:.0}", v.medians.stars)
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.add_space(4.0);
        let table_h = (28.0 * (st.rows.len() + 1) as f32).min(340.0);
        egui::ScrollArea::vertical()
            .id_salt("subs-tabel")
            .max_height(table_h)
            .min_scrolled_height(table_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("subs-rijen")
                    .num_columns(7)
                    .striped(true)
                    .spacing([12.0, 5.0])
                    .show(ui, |ui| {
                        for h in [
                            "",
                            tr!("Opname"),
                            tr!("Sterren"),
                            "FWHM",
                            tr!("Ecc."),
                            tr!("Hemel"),
                            tr!("Oordeel"),
                        ] {
                            ui.label(RichText::new(h).color(p.muted).size(12.0));
                        }
                        ui.end_row();
                        for &k in idx {
                            let r = &st.rows[k];
                            let bad = v.rejected(k, r);
                            let col = if r.aside {
                                p.muted
                            } else if bad {
                                p.critical
                            } else {
                                p.good
                            };
                            dot(ui, col);
                            let name = short_path(&r.name, 26);
                            if ui
                                .selectable_label(st.selected == k, name)
                                .on_hover_text(r.path.display().to_string())
                                .clicked()
                            {
                                st.selected = k;
                                st.playing = false;
                            }
                            let q = &r.quality;
                            let m = &v.medians;
                            let mark = |ui: &mut Ui, text: String, off: bool| {
                                ui.label(RichText::new(text).monospace().color(if off {
                                    p.warning
                                } else {
                                    p.ink
                                }));
                            };
                            mark(ui, format!("{}", q.stars), (q.stars as f32) < 0.6 * m.stars);
                            mark(ui, format!("{:.2}", q.fwhm), q.fwhm > 1.3 * m.fwhm);
                            mark(ui, format!("{:.2}", q.eccentricity), q.eccentricity > 0.6);
                            let rel = if m.background > 0.0 {
                                q.background / m.background
                            } else {
                                1.0
                            };
                            mark(ui, format!("×{rel:.2}"), rel > 1.5);
                            let text = match (r.aside, r.manual, bad) {
                                (true, _, _) => tr!("opzij gezet"),
                                (_, Some(true), _) => tr!("zelf afgekeurd"),
                                (_, Some(false), _) => tr!("zelf goedgekeurd"),
                                (_, None, true) => tr!("afgekeurd"),
                                (_, None, false) => tr!("goed"),
                            };
                            let resp = ui.label(RichText::new(text).color(col));
                            if let Some(why) = &v.reason[k] {
                                resp.on_hover_text(why.as_str());
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if btn(
                ui,
                p,
                BtnKind::Primary,
                !busy && rejected > 0,
                &tr!("Afgekeurde opzijzetten ({n})", n = rejected),
            )
            .on_hover_text(tr!(
                "Verplaatst de afgekeurde subs naar de map `afgekeurd` naast de opnamen. Er wordt niets weggegooid; Stapelen slaat die map over."
            ))
            .clicked()
            {
                let (mut moved, mut failed) = (0, None);
                for k in 0..st.rows.len() {
                    if st.rows[k].aside || !v.rejected(k, &st.rows[k]) {
                        continue;
                    }
                    match subframes::set_aside(&st.rows[k].path, true) {
                        Ok(t) => {
                            st.rows[k].path = t;
                            st.rows[k].aside = true;
                            moved += 1;
                        }
                        Err(e) => failed = Some(format!("{}: {e}", st.rows[k].name)),
                    }
                }
                note = Some(match failed {
                    Some(e) => e,
                    None => tr!("{n} subs opzij gezet in de map `afgekeurd`.", n = moved),
                });
            }
            if btn(
                ui,
                p,
                BtnKind::Normal,
                !busy && aside > 0,
                &tr!("Alles terugzetten ({n})", n = aside),
            )
            .clicked()
            {
                let mut failed = None;
                for r in st.rows.iter_mut().filter(|r| r.aside) {
                    match subframes::set_aside(&r.path, false) {
                        Ok(t) => {
                            r.path = t;
                            r.aside = false;
                        }
                        Err(e) => failed = Some(format!("{}: {e}", r.name)),
                    }
                }
                note = Some(failed.unwrap_or_else(|| tr!("Alle subs staan weer bij de opnamen.").into()));
            }
        });
    });
    if note.is_some() {
        sh.subs.note = note;
    }
}

fn blink_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, v: &Verdicts, idx: &[usize]) {
    let ctx = ui.ctx().clone();
    let st = &mut sh.subs;
    let pos = idx.iter().position(|k| *k == st.selected).unwrap_or(0);
    let step = |st: &mut SubsState, d: isize| {
        let n = idx.len() as isize;
        if n > 0 {
            st.selected = idx[(pos as isize + d).rem_euclid(n) as usize];
        }
    };
    // toetsen: pijltjes bladeren, spatie speelt af, X keurt af
    if !ctx.egui_wants_keyboard_input() {
        let (left, right, space, x) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::X),
            )
        });
        if left {
            st.playing = false;
            step(st, -1);
        }
        if right {
            st.playing = false;
            step(st, 1);
        }
        if space {
            st.playing = !st.playing;
        }
        if x {
            if let Some(r) = st.rows.get_mut(st.selected) {
                let bad = r.manual.unwrap_or(v.reason[st.selected].is_some());
                r.manual = Some(!bad);
            }
        }
    }
    if st.playing && !crate::fx::frozen() {
        let now = ctx.input(|i| i.time);
        let every = 1.0 / st.fps.max(0.5) as f64;
        if now - st.last_step >= every {
            st.last_step = now;
            step(st, 1);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(every / 2.0));
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("BLINK"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} / {}", pos + 1, idx.len()))
                        .monospace()
                        .color(p.muted),
                );
            });
        });
        let Some(r) = st.rows.get(st.selected) else {
            return;
        };
        let size = r.tex.resolution_vec2();
        let w = ui.available_width();
        let h = (w * size.y / size.x).min(360.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        let iw = h * size.x / size.y;
        let img = egui::Rect::from_center_size(rect.center(), egui::vec2(iw.min(w), h));
        ui.painter().rect_filled(rect, 4.0, Color32::BLACK);
        ui.painter().image(
            r.tex.id(),
            img,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        let bad = v.rejected(st.selected, r);
        let (col, text) = if r.aside {
            (p.muted, tr!("opzij gezet").to_string())
        } else if bad {
            (
                p.critical,
                v.reason[st.selected]
                    .clone()
                    .unwrap_or_else(|| tr!("zelf afgekeurd").into()),
            )
        } else {
            (p.good, tr!("goed").to_string())
        };
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            dot(ui, col);
            ui.label(RichText::new(&r.name).strong());
            ui.label(RichText::new(text).color(col).size(12.0));
        });
        let q = r.quality;
        ui.label(
            RichText::new(tr!(
                "{s} sterren · FWHM {f} px · eccentriciteit {e} · hemel {b} · ruis {n}",
                s = q.stars,
                f = format!("{:.2}", q.fwhm),
                e = format!("{:.2}", q.eccentricity),
                b = format!("{:.4}", q.background),
                n = format!("{:.5}", q.noise)
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.add_space(6.0);
        let aside = r.aside;
        let mut go = 0isize;
        let mut toggle = false;
        ui.horizontal(|ui| {
            if compact(ui, "◀").on_hover_text(tr!("Vorige (pijl links)")).clicked() {
                go = -1;
            }
            let label = if st.playing {
                tr!("Pauze")
            } else {
                tr!("Afspelen")
            };
            if btn(ui, p, BtnKind::Normal, idx.len() > 1, label)
                .on_hover_text(tr!("Spatie"))
                .clicked()
            {
                st.playing = !st.playing;
            }
            if compact(ui, "▶").on_hover_text(tr!("Volgende (pijl rechts)")).clicked() {
                go = 1;
            }
            ui.add(
                egui::Slider::new(&mut st.fps, 1.0..=10.0)
                    .step_by(0.5)
                    .suffix(tr!(" per s")),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if bad {
                    tr!("Toch houden")
                } else {
                    tr!("Afkeuren")
                };
                if btn(ui, p, BtnKind::Normal, !aside, label)
                    .on_hover_text(tr!("Je eigen oordeel gaat voor de regels (toets X)"))
                    .clicked()
                {
                    toggle = true;
                }
            });
        });
        if go != 0 {
            st.playing = false;
            step(st, go);
        }
        if toggle {
            if let Some(r) = st.rows.get_mut(st.selected) {
                r.manual = Some(!bad);
            }
        }
        help_text(
            ui,
            p,
            tr!("Alle subs hebben dezelfde stretch, zodat een wolk, dauw of een lichtere hemel opvalt bij het doorbladeren."),
        );
    });
}

fn rules_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let mut o = crate::stack_page::stack_options(&sh.settings);
    let before = o;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("REGELS"));
        rules_editor(ui, p, &mut o.select);
        help_text(
            ui,
            p,
            tr!("Dezelfde regels gelden bij het stapelen (ook in Automatisch en Projecten): wat hier afvalt, doet daar niet mee. Opzijzetten hoeft dus niet, maar houdt de map schoon."),
        );
    });
    if o != before {
        *sh.settings.section_mut("stapelen") = o.to_json();
        let _ = sh.settings.save();
    }
}

/// Kleur van een vak: van goed (scherpste vak) naar fout (30% dikker of meer).
fn cell_colour(p: &Palette, rel: f32) -> Color32 {
    let t = ((rel - 1.0) / 0.3).clamp(0.0, 1.0);
    if t < 0.5 {
        p.good.lerp_to_gamma(p.warning, t * 2.0)
    } else {
        p.warning.lerp_to_gamma(p.critical, (t - 0.5) * 2.0)
    }
}

fn field_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let st = &mut sh.subs;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("SCHERPTE OVER HET VELD"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                segmented(
                    ui,
                    p,
                    &mut st.field_of,
                    &[
                        (FieldOf::Sub, tr!("deze sub")),
                        (FieldOf::Night, tr!("hele nacht")),
                    ],
                );
            });
        });
        let map = match st.field_of {
            FieldOf::Sub => st.rows.get(st.selected).and_then(|r| r.field.clone()),
            FieldOf::Night => {
                let maps: Vec<&FieldMap> = st
                    .rows
                    .iter()
                    .filter(|r| !r.aside)
                    .filter_map(|r| r.field.as_ref())
                    .collect();
                FieldMap::average(&maps)
            }
        };
        let Some(m) = map else {
            help_text(
                ui,
                p,
                tr!("Te weinig sterren voor een kaart (minstens 40 per sub)."),
            );
            return;
        };
        let best = m
            .cells
            .iter()
            .flatten()
            .copied()
            .fold(f32::MAX, f32::min)
            .max(1e-3);
        let w = ui.available_width().min(330.0);
        let h = w * 2.0 / 3.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
        let (cw, ch) = (w / GRID as f32, h / GRID as f32);
        let painter = ui.painter();
        for (i, c) in m.cells.iter().enumerate() {
            let (gx, gy) = ((i % GRID) as f32, (i / GRID) as f32);
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(gx * cw, gy * ch),
                egui::vec2(cw, ch),
            )
            .shrink(1.5);
            match c {
                Some(v) => {
                    painter.rect_filled(r, 3.0, cell_colour(p, v / best).gamma_multiply(0.85));
                    painter.text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        format!("{v:.2}"),
                        egui::FontId::monospace(12.0),
                        Color32::BLACK,
                    );
                }
                None => {
                    painter.rect_filled(r, 3.0, p.surface2);
                }
            }
        }
        // pijl naar de kant waar de sterren dikker worden
        if m.tilt >= 0.05 {
            let a = m.tilt_angle_deg.to_radians();
            let len = 0.5 * h * (m.tilt / 0.3).clamp(0.25, 0.8);
            let d = egui::vec2(a.cos(), a.sin()) * len;
            painter.arrow(rect.center() - d * 0.5, d, egui::Stroke::new(2.5, p.ink));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "FWHM in pixels per vak · midden {a} px · tilt {b}% · hoeken {c}% t.o.v. het midden",
                a = format!("{:.2}", m.centre),
                b = format!("{:.0}", m.tilt * 100.0),
                c = format!("{:+.0}", m.curvature * 100.0)
            ))
            .size(12.0)
            .color(p.muted),
        );
        let kind = if m.tilt >= 0.10 || m.curvature.abs() >= 0.2 {
            NoticeKind::Warning
        } else {
            NoticeKind::Good
        };
        notice(ui, p, kind, &m.verdict(), None);
        help_text(
            ui,
            p,
            tr!("De pijl wijst naar de kant waar de sterren dikker zijn. Tilt verhelp je bij de camera-aansluiting (scheve adapter, doorzakkende focuser); dikkere hoeken horen bij de afstand tussen corrector en sensor of bij de collimatie."),
        );
    });
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    page_header(
        ui,
        p,
        tr!("Subs keuren"),
        tr!("De opnamen van een nacht vergelijken, de slechte opzijzetten en de scherpte over het veld aflezen"),
    );
    if !sh.subs.started {
        sh.subs.started = true;
        // voor schermafdrukken en proeven: meteen een map meten
        if let Some(dir) = std::env::var_os("NACHTWACHT_SUBS_DEMO") {
            sh.subs.dir = dir.to_string_lossy().to_string();
            sh.subs_measure(&ctx);
        } else if sh.subs.dir.is_empty() {
            if let Some(d) = crate::files::recent(&sh.settings, "stapelen").first() {
                sh.subs.dir = d.clone();
            }
        }
    }
    folder_card(ui, p, sh, &ctx);
    if let Some(e) = sh.subs.error.clone() {
        ui.add_space(6.0);
        notice(ui, p, NoticeKind::Error, &e, None);
    }
    if let Some(n) = sh.subs.note.clone() {
        ui.add_space(6.0);
        notice(ui, p, NoticeKind::Info, &n, None);
    }
    if !sh.subs.skipped.is_empty() {
        ui.add_space(6.0);
        let text = tr!(
            "{n} bestanden waren niet te lezen: {a}",
            n = sh.subs.skipped.len(),
            a = sh.subs.skipped.join("; ")
        );
        notice(ui, p, NoticeKind::Warning, &text, None);
    }
    ui.add_space(8.0);
    if sh.subs.rows.is_empty() {
        if !sh.subs.running {
            empty_state(
                ui,
                p,
                Illustration::Frames,
                tr!("Nog niets gemeten"),
                tr!("Kies de map van een nacht en druk op Meten. Nightgazer meet van elke sub de sterren, de scherpte, de rondheid en de hemel, en laat je ze achter elkaar bekijken."),
                None,
            );
        }
        return;
    }
    let rules = crate::stack_page::stack_options(&sh.settings).select;
    let v = verdicts(&sh.subs.rows, &rules);
    let idx = order(&sh.subs);
    if sh.subs.selected >= sh.subs.rows.len() {
        sh.subs.selected = 0;
    }
    let gap = ui.spacing().item_spacing.x;
    let total = ui.available_width();
    let left = ((total - gap) * 0.54).max(300.0);
    let right = (total - left - gap).max(260.0);
    let top = egui::Layout::top_down(egui::Align::Min);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(left, 0.0), top, |ui| {
            ui.set_width(left);
            table_card(ui, p, sh, &v, &idx);
            ui.add_space(8.0);
            field_card(ui, p, sh);
        });
        ui.allocate_ui_with_layout(egui::vec2(right, 0.0), top, |ui| {
            ui.set_width(right);
            blink_card(ui, p, sh, &v, &idx);
            ui.add_space(8.0);
            rules_card(ui, p, sh);
            ui.add_space(8.0);
            advice_card(ui, p, sh);
        });
    });
}
