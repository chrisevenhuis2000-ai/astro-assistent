//! Kaart "Flats" op het tabblad Apparatuur: de flats-assistent
//! ([`nachtwacht_sequence::flats`]). Hier en niet op Sequentie: flats maak je met de camera
//! in de hand (paneel erop, T-shirt erover of in de schemer), net als scherpstellen en plate
//! solving, en je wilt live zien wat het histogram doet. De sequencer gebruikt dezelfde
//! zoektocht voor een flatset met "automatisch".

use std::sync::Arc;
use std::time::Duration;

use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, vec2, Color32, RichText, Sense, Stroke, Ui};
use nachtwacht_devices::capture::CaptureInfo;
use nachtwacht_devices::manager::EventLevel;
use nachtwacht_devices::{DeviceKind, GainMode};
use nachtwacht_i18n::tr;
use nachtwacht_sequence::flats::{
    exposure_text, lights_settings, FlatCalibration, FlatLevels, FlatOptions, FlatPhase, FlatRun,
    FlatSnapshot, FlatSource, LEVEL_TOLERANCE, TARGET_LEVEL,
};
use serde_json::json;

#[derive(Default)]
pub struct FlatsUi {
    pub run: Option<Arc<FlatRun>>,
    pub snap: Option<FlatSnapshot>,
    /// ISO van de lights van vannacht (als die er zijn), eenmalig opgezocht.
    lights: Option<Option<(i64, Option<String>)>>,
    /// Demo (NACHTWACHT_FLATS_DEMO): de kaart bovenaan in beeld houden.
    pub demo_scroll: bool,
}

fn cfg_str(sh: &Shared, k: &str) -> Option<String> {
    sh.settings.data["apparatuur"]["flats"][k]
        .as_str()
        .map(str::to_string)
}

fn cfg_f64(sh: &Shared, k: &str) -> Option<f64> {
    sh.settings.data["apparatuur"]["flats"][k].as_f64()
}

fn set(sh: &mut Shared, k: &str, v: serde_json::Value) {
    let a = sh.settings.section_mut("apparatuur");
    if !a["flats"].is_object() {
        a["flats"] = json!({});
    }
    a["flats"][k] = v;
    let _ = sh.settings.save();
}

impl Shared {
    /// De nachtmap van vannacht (zoals de sequencer hem maakt).
    pub fn flats_night_dir(&self) -> std::path::PathBuf {
        let root = nachtwacht_sequence::StartOptions::from_settings(&self.settings).output_root;
        let date = nachtwacht_sequence::NightTimes::date_for(
            &nachtwacht_sequence::Site::from_settings(&self.settings),
            nachtwacht_core::clock::now(),
        );
        root.join(date.format("%Y-%m-%d").to_string())
    }

    pub fn flats_options(&mut self) -> FlatOptions {
        let night_dir = self.flats_night_dir();
        let target = cfg_str(self, "doel").unwrap_or_default();
        if self.devices.flats.lights.is_none() {
            self.devices.flats.lights = Some(lights_settings(
                &night_dir,
                (!target.trim().is_empty()).then_some(target.trim()),
            ));
        }
        let from_lights = self.devices.flats.lights.clone().flatten();
        let iso = cfg_f64(self, "iso")
            .map(|v| v as u32)
            .or(from_lights.as_ref().map(|l| l.0 as u32))
            .unwrap_or(800);
        let filter = cfg_str(self, "filter")
            .filter(|f| !f.trim().is_empty())
            .or(from_lights.and_then(|l| l.1));
        let d = FlatOptions::default();
        FlatOptions {
            source: cfg_str(self, "bron")
                .and_then(|k| FlatSource::from_key(&k))
                .unwrap_or(FlatSource::Panel),
            count: cfg_f64(self, "aantal").map_or(d.count, |v| v as u32),
            iso: Some(iso),
            filter,
            target,
            night_dir,
            calibration: cfg_str(self, "kalibratie")
                .and_then(|k| FlatCalibration::from_key(&k))
                .unwrap_or(FlatCalibration::Bias),
            calibration_count: cfg_f64(self, "kalibratie_aantal")
                .map_or(d.calibration_count, |v| v as u32),
            info: CaptureInfo::default().with_settings(&self.settings),
            use_panel: self.settings.data["apparatuur"]["flats"]["paneel"]
                .as_bool()
                .unwrap_or(d.use_panel),
            panel_pct: cfg_f64(self, "paneel_pct")
                .map_or(d.panel_pct, |v| v.clamp(1.0, 100.0) as u32),
            ..d
        }
    }

    pub fn flats_start(&mut self, o: FlatOptions) {
        let hub = self.dev_hub();
        self.devices.flats.snap = None;
        self.devices.flats.run = Some(FlatRun::start(hub, o));
    }

    pub fn flats_tick(&mut self, ctx: &egui::Context) {
        if let Some(r) = &self.devices.flats.run {
            let s = r.snapshot();
            if !s.phase.finished() {
                ctx.request_repaint_after(Duration::from_millis(250));
            }
            self.devices.flats.snap = Some(s);
        }
    }

    /// `NACHTWACHT_FLATS_DEMO=zoeken|klaar|schemer`: de simulator met een lichtpaneel (of de
    /// schemerhemel) voor de telescoop. `zoeken`: een zwak paneel en een trage camera, zodat de
    /// zoektocht te zien is; `klaar`: tien flats en vijf bias, daarna de controle; `schemer`:
    /// schemerflats terwijl het donker wordt. De opnames gaan naar een tijdelijke map.
    pub fn dev_flats_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.devices.flats.demo_scroll =
            std::env::var("NACHTWACHT_FLATS_SCROLL").as_deref() != Ok("nee");
        let w = nachtwacht_devices::sim::World::shared();
        let flat = match how {
            "zoeken" => nachtwacht_devices::sim::SimFlat {
                e_per_s: 6000.0,
                ..Default::default()
            },
            "schemer" => nachtwacht_devices::sim::SimFlat {
                e_per_s: 2000.0,
                vignetting: 0.25,
                dust: 2,
                change_per_s: -0.004,
                ..Default::default()
            },
            _ => nachtwacht_devices::sim::SimFlat::default(),
        };
        w.set_flat(Some(flat));
        w.set_time_scale(if how == "zoeken" { 0.05 } else { 20.0 });
        self.devices.choices[super::idx(DeviceKind::Camera)] =
            nachtwacht_devices::config::DriverChoice::Sim;
        self.dev_choice_changed(DeviceKind::Camera);
        self.dev_connect(DeviceKind::Camera);
        let mut o = self.flats_options();
        o.night_dir = std::env::temp_dir()
            .join(format!("nightgazer-flats-demo-{}", std::process::id()))
            .join("2026-10-03");
        o.target = "M31".into();
        o.iso = Some(800);
        o.ask_cover = false;
        o.count = if how == "schemer" { 20 } else { 10 };
        o.calibration_count = 5;
        if how == "schemer" {
            o.source = FlatSource::Sky;
            o.calibration = FlatCalibration::Nothing;
        }
        let hub = self.dev_hub();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let end = std::time::Instant::now() + Duration::from_secs(30);
            while hub.snapshot().camera.and_then(|c| c.caps).is_none()
                && std::time::Instant::now() < end
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = tx.send(super::DevMsg::FlatsDemo(Box::new(o)));
            ctx2.request_repaint();
        });
    }
}

/// Niveaubalk 0..100 % met de doelband (40–50 %).
fn level_bar(ui: &mut Ui, p: &Palette, name: &str, level: f64, col: Color32) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).monospace().color(p.muted));
        let (rect, _) = ui.allocate_exact_size(vec2(170.0, 12.0), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 3, p.surface3);
        let x = |f: f64| rect.left() + rect.width() * f.clamp(0.0, 1.0) as f32;
        let band = egui::Rect::from_min_max(
            egui::pos2(x(TARGET_LEVEL - LEVEL_TOLERANCE), rect.top()),
            egui::pos2(x(TARGET_LEVEL + LEVEL_TOLERANCE), rect.bottom()),
        );
        painter.rect_filled(band, 0, p.good.gamma_multiply(0.25));
        let fill = egui::Rect::from_min_max(rect.min, egui::pos2(x(level), rect.bottom()));
        painter.rect_filled(fill, 3, col);
        painter.rect_stroke(
            rect,
            3,
            Stroke::new(1.0, p.border),
            egui::StrokeKind::Inside,
        );
        ui.label(RichText::new(format!("{:.0} %", level * 100.0)).monospace());
    });
}

fn channel_color(p: &Palette, name: &str) -> Color32 {
    match name {
        "R" => Color32::from_rgb(214, 96, 86),
        "G" => Color32::from_rgb(86, 186, 120),
        "B" => Color32::from_rgb(92, 140, 220),
        _ => p.accent,
    }
}

fn levels_block(ui: &mut Ui, p: &Palette, l: &FlatLevels) {
    for c in &l.channels {
        level_bar(ui, p, c.name, c.level, channel_color(p, c.name));
    }
    if l.clipped > 1e-4 {
        notice(
            ui,
            p,
            NoticeKind::Error,
            &tr!("{p} % afgekapt", p = format!("{:.2}", l.clipped * 100.0)),
            None,
        );
    }
}

pub fn card_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    sh.flats_tick(&ctx);
    if sh.devices.flats.demo_scroll {
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr!("Flats")).size(15.0).strong().color(p.ink));
            ui.label(
                RichText::new(tr!(
                    "met dezelfde focus en camerastand als de lights · histogram op ≈ 45 %"
                ))
                .size(11.5)
                .color(p.muted),
            );
        });
        ui.add_space(6.0);
        let running = sh
            .devices
            .flats
            .run
            .as_ref()
            .is_some_and(|r| !r.is_finished());
        match (sh.devices.flats.snap.clone(), running) {
            (Some(s), true) => running_view(ui, p, sh, &s),
            (Some(s), false) => done_view(ui, p, sh, &s),
            (None, _) => setup_view(ui, p, sh),
        }
    });
}

fn setup_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let o = sh.flats_options();
    egui::Grid::new("flats-keuzes")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr!("Licht"));
            let mut src = o.source;
            ui.horizontal_wrapped(|ui| {
                for s in [FlatSource::Panel, FlatSource::Shirt, FlatSource::Sky] {
                    if ui.radio_value(&mut src, s, s.label()).changed() {
                        set(sh, "bron", json!(s.key()));
                    }
                }
            });
            ui.end_row();
            if sh.devices.connected(DeviceKind::FlatPanel) && o.source == FlatSource::Panel {
                ui.label(tr!("Flatpaneel"));
                ui.horizontal(|ui| {
                    let mut on = o.use_panel;
                    if ui
                        .checkbox(&mut on, tr!("Zelf bedienen"))
                        .on_hover_text(tr!("Nightgazer zet de lamp aan voor de flats, doet hem uit en sluit de klep voor de bias of dark-flats, en zet alles daarna terug."))
                        .changed()
                    {
                        set(sh, "paneel", json!(on));
                    }
                    if on {
                        let mut pct = o.panel_pct as f64;
                        if ui
                            .add(
                                egui::DragValue::new(&mut pct)
                                    .range(1.0..=100.0)
                                    .speed(1.0)
                                    .suffix(" %"),
                            )
                            .on_hover_text(tr!("Helderheid van de lamp. Is het ook op de kortste sluitertijd te licht, dan dimt Nightgazer zelf verder."))
                            .changed()
                        {
                            set(sh, "paneel_pct", json!(pct));
                        }
                    }
                });
                ui.end_row();
            }
            ui.label(tr!("Aantal"));
            let mut n = o.count as f64;
            if ui
                .add(egui::DragValue::new(&mut n).range(3.0..=200.0).speed(1.0))
                .changed()
            {
                set(sh, "aantal", json!(n));
            }
            ui.end_row();
            ui.label(tr!("ISO"));
            let mut iso = o.iso.unwrap_or(800) as f64;
            let isos: Vec<u32> = match sh
                .devices
                .snap
                .camera
                .as_ref()
                .and_then(|c| c.caps.as_ref())
                .map(|c| c.gain.clone())
            {
                Some(GainMode::List(l)) => l
                    .iter()
                    .filter_map(|n| {
                        n.chars()
                            .filter(|c| c.is_ascii_digit())
                            .collect::<String>()
                            .parse()
                            .ok()
                    })
                    .collect(),
                _ => vec![],
            };
            ui.horizontal(|ui| {
                if isos.is_empty() {
                    if ui
                        .add(egui::DragValue::new(&mut iso).range(50.0..=25600.0))
                        .changed()
                    {
                        set(sh, "iso", json!(iso));
                    }
                } else {
                    egui::ComboBox::from_id_salt("flats-iso")
                        .selected_text(format!("{iso:.0}"))
                        .show_ui(ui, |ui| {
                            for v in &isos {
                                if ui
                                    .selectable_label((*v as f64 - iso).abs() < 0.5, v.to_string())
                                    .clicked()
                                {
                                    set(sh, "iso", json!(*v));
                                }
                            }
                        });
                }
                let from_lights = sh.devices.flats.lights.clone().flatten();
                ui.label(
                    RichText::new(match from_lights {
                        Some((i, _)) => tr!("lights van vannacht: ISO {i}", i = i),
                        None => tr!("zelfde ISO als je lights").to_string(),
                    })
                    .size(11.5)
                    .color(p.muted),
                );
            });
            ui.end_row();
            ui.label(tr!("Doel"));
            let mut t = o.target.clone();
            if ui
                .add(egui::TextEdit::singleline(&mut t).hint_text("flats").desired_width(160.0))
                .changed()
            {
                set(sh, "doel", json!(t));
                sh.devices.flats.lights = None;
            }
            ui.end_row();
            ui.label(tr!("Daarna"));
            let mut c = o.calibration;
            ui.vertical(|ui| {
                ui.horizontal_wrapped(|ui| {
                    for k in [
                        FlatCalibration::Bias,
                        FlatCalibration::DarkFlats,
                        FlatCalibration::Nothing,
                    ] {
                        if ui.radio_value(&mut c, k, k.label()).changed() {
                            set(sh, "kalibratie", json!(k.key()));
                        }
                    }
                });
                more_help(
                    ui,
                    p,
                    "flats-kalibratie",
                    tr!(
                        "Bias is aanbevolen bij een Canon: flats duren een fractie van een seconde, dus donkerstroom speelt geen rol, en de verwerking van Nightgazer kalibreert flats met de master-bias. Dark-flats (zelfde tijd, afgedekt) komen in een aparte map voor een ander stapelprogramma."
                    ),
                );
            });
            ui.end_row();
        });
    help_text(
        ui,
        p,
        match o.source {
            FlatSource::Panel => tr!("Paneel recht op de tubus, op een vaste helderheid. Nightgazer zoekt de sluitertijd uit de tabel van de camera (stand M)."),
            FlatSource::Shirt => tr!("Wit T-shirt strak over de opening (twee lagen), tegen een egaal lichte hemel of een lamp. Niet in de zon."),
            FlatSource::Sky => tr!("Schemerflats: telescoop hoog aan de hemel, weg van de zon, volgen uit. De belichting wordt per opname bijgestuurd terwijl het licht verandert; te licht = even wachten, te donker = stoppen."),
        },
    );
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Map")).size(12.0).color(p.muted));
        path_label(ui, p, &o.flat_dir().display().to_string(), 60);
    });
    ui.add_space(6.0);
    let cam = sh.devices.connected(DeviceKind::Camera);
    let busy = sh.devices.cam.looping;
    if btn(ui, p, BtnKind::Primary, cam && !busy, tr!("Flats maken"))
        .on_disabled_hover_text(tr!("Verbind de camera en stop het continu belichten."))
        .clicked()
    {
        let o = sh.flats_options();
        sh.flats_start(o);
    }
}

fn tries_list(ui: &mut Ui, p: &Palette, s: &FlatSnapshot) {
    if s.tries.is_empty() {
        return;
    }
    section(ui, p, tr!("Belichting zoeken"));
    for t in s.tries.iter().rev().take(6).rev() {
        ui.label(
            RichText::new(format!(
                "{:>8}  →  {}",
                exposure_text(t.exposure_s),
                t.levels.text()
            ))
            .monospace()
            .size(11.5)
            .color(p.muted),
        );
    }
}

fn running_view(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &FlatSnapshot) {
    let run = sh.devices.flats.run.clone().expect("run");
    let phase = match &s.phase {
        FlatPhase::Starting | FlatPhase::Finding => tr!("Belichting zoeken…").to_string(),
        FlatPhase::WaitingForSky => tr!("Nog te licht: even wachten…").to_string(),
        FlatPhase::Capturing => tr!(
            "Flats maken: {i} van {n} · {t}",
            i = s.done,
            n = s.total,
            t = s.exposure_s.map(exposure_text).unwrap_or_default()
        ),
        FlatPhase::WaitingForUser => tr!("Wacht op jou").to_string(),
        FlatPhase::Calibration => tr!(
            "Kalibratie: {i} van {n}",
            i = s.calib_done,
            n = s.calib_total
        ),
        _ => String::new(),
    };
    flats_stepper(ui, p, s, true);
    ui.add_space(8.0);
    match s.phase {
        FlatPhase::Capturing => {
            crate::fx::progress_bar(ui, p, Some(s.done as f32 / s.total.max(1) as f32), &phase);
        }
        FlatPhase::Calibration => {
            crate::fx::progress_bar(
                ui,
                p,
                Some(s.calib_done as f32 / s.calib_total.max(1) as f32),
                &phase,
            );
        }
        FlatPhase::WaitingForUser => {
            ui.label(RichText::new(phase).strong().color(p.ink));
        }
        _ => {
            ui.horizontal(|ui| {
                crate::fx::orbit_spinner(ui, p, 18.0);
                ui.label(RichText::new(phase).strong().color(p.ink));
            });
        }
    }
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            if let Some(l) = &s.last {
                section(ui, p, tr!("Laatste opname"));
                levels_block(ui, p, l);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| tries_list(ui, p, s));
    });
    if let Some(q) = &s.prompt {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(p.accent_soft)
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.label(RichText::new(q).color(p.ink));
                ui.horizontal(|ui| {
                    if primary(ui, p, tr!("Afgedekt, verder")).clicked() {
                        run.answer(true);
                    }
                    if normal(ui, p, tr!("Overslaan")).clicked() {
                        run.answer(false);
                    }
                });
            });
    }
    ui.add_space(6.0);
    if danger(ui, p, tr!("Stoppen")).clicked() {
        run.cancel();
    }
}

/// Stappenbalk van de assistent: belichting zoeken, flats, kalibratie (als die gevraagd is) en
/// de controle. De huidige stap pulseert zolang de assistent bezig is.
fn flats_stepper(ui: &mut Ui, p: &Palette, s: &FlatSnapshot, busy: bool) {
    let calib = s.calib_total > 0;
    let mut steps = vec![tr!("Belichting zoeken"), tr!("Flats")];
    if calib {
        steps.push(tr!("Kalibratie"));
    }
    steps.push(tr!("Controle"));
    let active = match s.phase {
        FlatPhase::Starting | FlatPhase::Finding | FlatPhase::WaitingForSky => 0,
        FlatPhase::Capturing => 1,
        FlatPhase::WaitingForUser | FlatPhase::Calibration if calib => 2,
        FlatPhase::WaitingForUser | FlatPhase::Calibration => 1,
        FlatPhase::Done => steps.len(),
        _ => steps.len() - 1,
    };
    stepper(ui, p, &steps, active, busy);
}

fn done_view(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &FlatSnapshot) {
    match &s.phase {
        FlatPhase::Done => {
            flats_stepper(ui, p, s, false);
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr!(
                    "{n} flats bij {t}",
                    n = s.done,
                    t = s.exposure_s.map(exposure_text).unwrap_or_default()
                ))
                .strong()
                .color(p.good_text),
            );
            if s.calib_total > 0 && s.calib_done > 0 {
                ui.label(
                    RichText::new(tr!("en {n} kalibratieopnames", n = s.calib_done)).color(p.muted),
                );
            }
        }
        FlatPhase::Cancelled => {
            notice(
                ui,
                p,
                NoticeKind::Warning,
                &tr!("Gestopt na {n} flats.", n = s.done),
                None,
            );
        }
        FlatPhase::Failed(e) => {
            notice(ui, p, NoticeKind::Error, e, None);
        }
        _ => {}
    }
    if let Some(q) = &s.quality {
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                section(ui, p, tr!("Controle"));
                levels_block(ui, p, &q.levels);
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                let row = |ui: &mut Ui, k: &str, v: String, ok: bool| {
                    ui.horizontal(|ui| {
                        dot(ui, if ok { p.good } else { p.warning });
                        ui.label(RichText::new(k).color(p.muted));
                        ui.label(RichText::new(v).monospace());
                    });
                };
                row(
                    ui,
                    tr!("Hoeken t.o.v. midden"),
                    format!("{:.0} %", q.corner_ratio * 100.0),
                    q.corner_ratio > 0.5,
                );
                row(
                    ui,
                    tr!("Scheef licht"),
                    format!("{:.1} %", q.asymmetry * 100.0),
                    q.asymmetry <= 0.05,
                );
                row(ui, tr!("Stofvlekken"), q.dust_spots.to_string(), true);
                row(
                    ui,
                    tr!("Afgekapt"),
                    format!("{:.2} %", q.levels.clipped * 100.0),
                    q.levels.clipped < 0.001,
                );
            });
        });
        for n in &q.notes {
            ui.label(RichText::new(format!("• {n}")).size(11.5).color(p.muted));
        }
    }
    if s.rejected > 0 {
        ui.label(
            RichText::new(tr!(
                "{n} opnames afgekeurd (buiten 30–62 %)",
                n = s.rejected
            ))
            .size(11.5)
            .color(p.muted),
        );
    }
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Map")).size(12.0).color(p.muted));
        path_label(ui, p, &s.dir.display().to_string(), 60);
    });
    if let Some(l) = s.log.iter().rev().find(|l| l.level == EventLevel::Warn) {
        ui.add_space(4.0);
        notice(ui, p, NoticeKind::Warning, &l.text, None);
    }
    ui.add_space(6.0);
    if normal(ui, p, tr!("Nieuwe reeks")).clicked() {
        sh.devices.flats.run = None;
        sh.devices.flats.snap = None;
        sh.devices.flats.lights = None;
    }
}
