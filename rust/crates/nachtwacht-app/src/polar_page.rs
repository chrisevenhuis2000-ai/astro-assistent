//! Scherm "Pooluitlijning": de pooluitlijning met plate solving (drie punten meten, de fout
//! met de richting van de knoppen, live bijstellen met een roos tot binnen de tolerantie,
//! controleren, geschiedenis) en daaronder de handmatige hulp: waar Polaris in de poolzoeker
//! van de CEM25P moet staan.
//!
//! Het rekenwerk en de run zelf staan in [`nachtwacht_solve::polar`]; dit scherm start een
//! [`PolarRun`] (eigen thread) en tekent de laatste [`PolarSnapshot`].

use std::sync::Arc;
use std::time::Duration;

use crate::skyview::{self, Entry, Ready};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use chrono::Utc;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, RichText, Sense, Stroke, Ui};
use nachtwacht_core::astro::{clock_str, polaris_position};
use nachtwacht_core::skyimages::{self as sky, POLARIS};
use nachtwacht_devices::manager::EventLevel;
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use nachtwacht_solve::polar::{
    plan_points, Phase, PolarError, PolarHistory, PolarOptions, PolarRun, PolarSite, PolarSnapshot,
    Purpose, RaDirection, StartPoint, DEFAULT_STEP_DEG, DEFAULT_TOLERANCE_ARCMIN,
};
use serde_json::json;
use std::f32::consts::PI;

const STEPS: [(&str, &str, &str); 6] = [
    (
        nachtwacht_i18n::n_("Vooraf"),
        nachtwacht_i18n::n_("Waterpas, poolhoogte op je breedtegraad, ongeveer noord."),
        nachtwacht_i18n::n_("Op een balkon: zet de pootjes op vaste punten (stickers), dan hoef je de volgende keer alleen fijn bij te stellen."),
    ),
    (
        nachtwacht_i18n::n_("Polaris in de poolzoeker"),
        nachtwacht_i18n::n_("Montering in nul-positie, Polaris op de getekende klokstand."),
        nachtwacht_i18n::n_("Contragewicht omlaag, telescoop naar de pool. Zet Polaris met de azimut- en poolhoogteknoppen op de cirkel, op de klokstand hiernaast. Klopt het gespiegeld, zet dan het vinkje \"omkerend beeld\" om."),
    ),
    (
        nachtwacht_i18n::n_("Fijn met plate solving"),
        nachtwacht_i18n::n_("Bovenaan deze pagina: drie punten meten, dan bijstellen."),
        nachtwacht_i18n::n_("Nightgazer meet de werkelijke as van de montering uit drie opgeloste opnames en laat zien welke kant de knoppen op moeten. Werk je met NINA, dan kan TPPA daar ook."),
    ),
    (
        nachtwacht_i18n::n_("Fout wegdraaien"),
        nachtwacht_i18n::n_("Azimut- en hoogteknoppen tot de fout onder 1' zit."),
        nachtwacht_i18n::n_("Op 731 mm met guiding is onder 2' ook prima. Draai de knoppen daarna licht tegen elkaar vast."),
    ),
    (
        nachtwacht_i18n::n_("Controleren in PHD2"),
        nachtwacht_i18n::n_("Dec-correcties vooral één kant op? Dan nog niet goed."),
        nachtwacht_i18n::n_("De Guiding Assistant in PHD2 geeft de restfout in boogminuten."),
    ),
    (
        nachtwacht_i18n::n_("Klaar"),
        nachtwacht_i18n::n_("Vink het af in de checklist."),
        "",
    ),
];

/// De stappen van de meting, voor de stappenbalk.
const WIZARD: [&str; 5] = [
    nachtwacht_i18n::n_("Apparatuur"),
    nachtwacht_i18n::n_("Drie punten"),
    nachtwacht_i18n::n_("Uitkomst"),
    nachtwacht_i18n::n_("Bijstellen"),
    nachtwacht_i18n::n_("Klaar"),
];

/// Toestand van het scherm.
#[derive(Default)]
pub struct PolarUi {
    pub run: Option<Arc<PolarRun>>,
    /// Laatste toestand van de run (blijft staan als hij klaar is).
    pub snap: Option<PolarSnapshot>,
    /// De uitkomst van deze run staat al in de geschiedenis.
    saved: bool,
    pub history: Option<PolarHistory>,
    pub message: Option<(String, bool)>,
    /// Demo voor schermafbeeldingen: niets in de geschiedenis zetten.
    demo: bool,
}

impl PolarUi {
    /// Een nieuwe run tonen.
    pub fn set_run(&mut self, run: Arc<PolarRun>) {
        self.run = Some(run);
        self.snap = None;
        self.saved = false;
    }

    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(|r| !r.is_finished())
    }
}

fn setting_f64(sh: &Shared, key: &str, d: f64) -> f64 {
    sh.settings.data["polar"][key].as_f64().unwrap_or(d)
}

fn setting_bool(sh: &Shared, key: &str, d: bool) -> bool {
    sh.settings.data["polar"][key].as_bool().unwrap_or(d)
}

fn set(sh: &mut Shared, key: &str, v: serde_json::Value) {
    sh.settings.section_mut("polar")[key] = v;
    let _ = sh.settings.save();
}

/// Wizardstap (0..5) bij een fase.
fn wizard_step(s: Option<&PolarSnapshot>) -> usize {
    match s.map(|s| &s.phase) {
        None | Some(Phase::Checking) => 0,
        Some(Phase::Moving(_) | Phase::Exposing(_) | Phase::Solving(_)) => 1,
        Some(Phase::WaitingForUser) => {
            if s.is_some_and(|s| s.measured.is_some()) {
                3
            } else {
                1
            }
        }
        Some(Phase::Measured) => 2,
        Some(Phase::Adjusting) => 3,
        Some(Phase::Done) => 4,
        Some(Phase::Cancelled | Phase::Failed(_)) => {
            if s.is_some_and(|s| s.measured.is_some()) {
                2
            } else {
                1
            }
        }
    }
}

impl Shared {
    /// Elk beeld: de toestand van een lopende meting ophalen en de uitkomst bewaren.
    pub fn polar_tick(&mut self, ctx: &egui::Context) {
        let Some(run) = self.polar.run.clone() else {
            return;
        };
        let s = run.snapshot();
        if s.phase.finished() {
            if !self.polar.saved {
                self.polar.saved = true;
                if let (Some(e), false) = (s.entry.clone(), self.polar.demo) {
                    match PolarHistory::append(&PolarHistory::default_path(), e) {
                        Ok(h) => self.polar.history = Some(h),
                        Err(e) => {
                            self.polar.message = Some((
                                tr!("Geschiedenis niet bewaard: {e}", e = e.to_string()),
                                true,
                            ))
                        }
                    }
                }
            }
        } else {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        self.polar.snap = Some(s);
    }

    /// De opties uit de instellingen en de apparatuur.
    pub fn polar_options(&mut self, purpose: Purpose) -> PolarOptions {
        let loc = self.settings.location();
        let refraction = setting_bool(self, "refractie", true).then(|| {
            let p = self.settings.data["polar"]["druk"]
                .as_f64()
                .unwrap_or_else(|| nachtwacht_core::ephem::pressure_at_elevation(loc.elevation));
            let t = self.settings.data["polar"]["temperatuur"]
                .as_f64()
                .unwrap_or(nachtwacht_core::ephem::REFRACTION_STANDARD.1);
            (p, t)
        });
        let start = if self.settings.data["polar"]["start"].as_str() == Some("kies") {
            StartPoint::HaDec {
                ha_h: setting_f64(self, "start_uur", -1.0),
                dec_deg: setting_f64(self, "start_dec", 20.0),
            }
        } else {
            StartPoint::Current
        };
        let mut site = PolarSite {
            lat_deg: loc.lat,
            lon_deg: loc.lon,
            refraction,
        };
        if self.solve_uses_sim() {
            let c = nachtwacht_devices::sim::World::shared().config();
            site.lat_deg = c.lat_deg;
            site.lon_deg = c.lon_deg;
        }
        PolarOptions {
            site,
            step_deg: setting_f64(self, "stap", DEFAULT_STEP_DEG),
            direction: self.settings.data["polar"]["richting"]
                .as_str()
                .and_then(RaDirection::from_key)
                .unwrap_or(RaDirection::Auto),
            start,
            manual: setting_bool(self, "handmatig", false),
            exposure_s: setting_f64(self, "belichting", 4.0),
            tolerance_arcmin: setting_f64(self, "tolerantie", DEFAULT_TOLERANCE_ARCMIN),
            purpose,
            pause_after_measure: true,
            optics: self.solve_optics(),
            solve: self.devices.solve.settings.clone(),
            ..PolarOptions::default()
        }
    }

    pub fn polar_start(&mut self, purpose: Purpose) {
        self.polar.message = None;
        let svc = match self.solve_service() {
            Ok(s) => s,
            Err(e) => {
                self.polar.message = Some((
                    tr!(
                        "Plate solving kan nog niet: {e}. Haal de sterrencatalogus op bij Apparatuur › Plate solving.",
                        e = e
                    ),
                    true,
                ));
                return;
            }
        };
        let o = self.polar_options(purpose);
        let hub = self.dev_hub();
        self.polar.saved = false;
        self.polar.snap = None;
        self.polar.run = Some(PolarRun::start(hub, svc, o));
    }

    /// Voor de telefoonpagina: de fout om van een afstand te lezen.
    pub fn polar_phone(&self) -> Option<crate::phone::PolarView> {
        let s = self.polar.snap.as_ref()?;
        if !self.polar.running() {
            return None;
        }
        let e = s.shown_error();
        Some(crate::phone::PolarView {
            phase: phase_text(s),
            total: e.map(|e| e.total_arcmin),
            alt: e.map(|e| e.alt_arcmin),
            right: e.map(|e| e.right_arcmin()),
            alt_advice: e.map(alt_advice).unwrap_or_default(),
            az_advice: e.map(az_advice).unwrap_or_default(),
            tolerance: s.tolerance_arcmin,
            trail: s.trail.clone(),
        })
    }

    /// `NACHTWACHT_POLAR_DEMO=meten|resultaat|bijstellen|klaar`: de simulator met een
    /// poolfout van 38′ omhoog en 24′ naar het westen; de meting start meteen. `bijstellen`
    /// en `klaar` draaien daarna langzaam "aan de knoppen" (de fout in de simulator wordt
    /// kleiner); `klaar` rondt af als de fout onder 0,6′ is. Niets komt in de geschiedenis.
    pub fn polar_env_hook(&mut self, ctx: &egui::Context) {
        let Ok(how) = std::env::var("NACHTWACHT_POLAR_DEMO") else {
            return;
        };
        self.polar.demo = true;
        let w = nachtwacht_devices::sim::World::shared();
        w.set_polar_error_arcmin(38.0, -24.0);
        w.set_refraction(true);
        w.set_time_scale(if how == "meten" { 1.0 } else { 20.0 });
        self.dev_try_simulator();
        let hub = self.dev_hub();
        let svc = self.solve_service().ok();
        let mut o = self.polar_options(Purpose::Measure);
        o.start = StartPoint::HaDec {
            ha_h: -1.5,
            dec_deg: 20.0,
        };
        o.direction = RaDirection::East;
        o.settle_s = 0.0;
        o.exposure_s = 4.0;
        o.pause_after_measure = how == "resultaat";
        o.solve.settle_s = 0.0;
        let (tx_run, rx_run) = std::sync::mpsc::channel::<Arc<PolarRun>>();
        let ctx2 = ctx.clone();
        let how2 = how.clone();
        std::thread::spawn(move || {
            let c = nachtwacht_devices::manager::CancelToken::new();
            for k in [DeviceKind::Mount, DeviceKind::Camera] {
                let end = std::time::Instant::now() + Duration::from_secs(30);
                while hub
                    .snapshot()
                    .state(k)
                    .is_none_or(|s| s.conn != nachtwacht_devices::manager::ConnState::Connected)
                    && std::time::Instant::now() < end
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            hub.unpark();
            let _ = hub.wait_idle(DeviceKind::Mount, Duration::from_secs(30), &c);
            hub.set_tracking(true);
            let _ = hub.wait_idle(DeviceKind::Mount, Duration::from_secs(30), &c);
            let Some(svc) = svc else {
                return;
            };
            let run = PolarRun::start(hub.clone(), svc, o);
            let _ = tx_run.send(run.clone());
            ctx2.request_repaint();
            if how2 != "bijstellen" && how2 != "klaar" {
                return;
            }
            // wachten op het bijstellen, dan langzaam de fout wegdraaien
            while run.snapshot().phase != Phase::Adjusting && !run.is_finished() {
                std::thread::sleep(Duration::from_millis(100));
            }
            let w = nachtwacht_devices::sim::World::shared();
            loop {
                if run.is_finished() {
                    return;
                }
                // twee opnames per stand: de eerste na een draai kan tijdens het draaien
                // begonnen zijn (net als aan de echte knoppen)
                let n = run.snapshot().live_frames;
                while run.snapshot().live_frames < n + 2 && !run.is_finished() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let (a, e) = w.polar_error_arcmin();
                let (a2, e2) = (a * 0.75, e * 0.8);
                if a2.hypot(e2) < 0.5 {
                    if how2 == "klaar" {
                        // nog één opname bij de laatste stand, dan klaar
                        let n = run.snapshot().live_frames;
                        while run.snapshot().live_frames < n + 2 && !run.is_finished() {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        run.finish();
                    }
                    return;
                }
                w.set_polar_error_arcmin(a2, e2);
            }
        });
        // de run komt binnen zodra de apparaten klaar zijn
        let ctx3 = ctx.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(run) = rx_run.recv_timeout(Duration::from_secs(120)) {
                let _ = tx.send(crate::Msg::PolarRun(run));
                ctx3.request_repaint();
            }
        });
    }
}

fn phase_text(s: &PolarSnapshot) -> String {
    match &s.phase {
        Phase::Checking => tr!("Apparatuur controleren…").to_string(),
        Phase::Moving(i) => tr!("Naar punt {n}…", n = i + 1),
        Phase::Exposing(i) => tr!("Punt {n}: belichten…", n = i + 1),
        Phase::Solving(i) => tr!("Punt {n}: oplossen…", n = i + 1),
        Phase::WaitingForUser => tr!("Wacht op jou").to_string(),
        Phase::Measured => tr!("Gemeten").to_string(),
        Phase::Adjusting => tr!("Bijstellen").to_string(),
        Phase::Done => tr!("Klaar").to_string(),
        Phase::Cancelled => tr!("Afgebroken").to_string(),
        Phase::Failed(_) => tr!("Mislukt").to_string(),
    }
}

/// "12,3′ te hoog: hoogteknop zo draaien dat de as omlaag gaat".
fn alt_advice(e: &PolarError) -> String {
    let a = e.alt_arcmin.abs();
    if a < 0.05 {
        return tr!("Hoogte goed").to_string();
    }
    if e.alt_arcmin > 0.0 {
        tr!(
            "{a}′ te hoog: hoogteknop zo draaien dat de as omlaag gaat",
            a = fmt1(a)
        )
    } else {
        tr!(
            "{a}′ te laag: hoogteknop zo draaien dat de as omhoog gaat",
            a = fmt1(a)
        )
    }
}

fn az_advice(e: &PolarError) -> String {
    let r = e.right_arcmin();
    if r.abs() < 0.05 {
        return tr!("Azimut goed").to_string();
    }
    if r > 0.0 {
        tr!(
            "{a}′ te ver naar rechts: met de azimutknoppen de kop naar links draaien",
            a = fmt1(r.abs())
        )
    } else {
        tr!(
            "{a}′ te ver naar links: met de azimutknoppen de kop naar rechts draaien",
            a = fmt1(r.abs())
        )
    }
}

fn fmt1(v: f64) -> String {
    let s = format!("{v:.1}");
    if nachtwacht_i18n::lang() == nachtwacht_i18n::Lang::Nl {
        s.replace('.', ",")
    } else {
        s
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    sh.polar_tick(&ctx);
    if sh.polar.history.is_none() {
        sh.polar.history = Some(PolarHistory::load(&PolarHistory::default_path()));
    }
    page_header(
        ui,
        p,
        tr!("Pooluitlijning"),
        &tr!(
            "{a} · meten met plate solving (drie punten), bijstellen tot binnen de tolerantie",
            a = sh.settings.equipment().mount
        ),
    );
    let step = wizard_step(sh.polar.snap.as_ref());
    step_bar(ui, p, step);
    ui.add_space(10.0);
    if let Some((m, err)) = sh.polar.message.clone() {
        ui.label(RichText::new(m).color(if err { p.critical } else { p.muted }));
        ui.add_space(6.0);
    }
    let w = ui.available_width();
    let td = egui::Layout::top_down(egui::Align::Min);
    let left_w = (w * 0.46).max(380.0).min(w - 300.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(left_w, 0.0), td, |ui| {
            ui.set_width(left_w);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                wizard_card(ui, p, sh);
            });
        });
        ui.add_space(12.0);
        let rw = ui.available_width();
        ui.allocate_ui_with_layout(vec2(rw, 0.0), td, |ui| {
            ui.set_width(rw);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                result_card(ui, p, sh);
            });
        });
    });
    ui.add_space(10.0);
    history_card(ui, p, sh);
    ui.add_space(10.0);
    let open = sh.polar_view == 1;
    egui::CollapsingHeader::new(
        RichText::new(tr!("Handmatig: Polaris in de poolzoeker"))
            .strong()
            .color(p.ink),
    )
    .id_salt("pool-handmatig-kop")
    .default_open(open)
    .show(ui, |ui| manual_section(ui, p, sh));
}

/// Stappenbalk: Apparatuur → Drie punten → Uitkomst → Bijstellen → Klaar.
fn step_bar(ui: &mut Ui, p: &Palette, step: usize) {
    let h = 30.0;
    let w = ui.available_width().min(760.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter_at(rect);
    let n = WIZARD.len();
    let seg = w / n as f32;
    for (i, name) in WIZARD.iter().enumerate() {
        let c = pos2(rect.left() + seg * i as f32 + 12.0, rect.center().y);
        if i + 1 < n {
            let x1 = rect.left() + seg * (i + 1) as f32 + 2.0;
            painter.line_segment(
                [pos2(c.x + 13.0 + text_w(name), c.y), pos2(x1, c.y)],
                Stroke::new(1.0, if i < step { p.accent } else { p.border }),
            );
        }
        let (fill, ink) = if i == step {
            (p.accent, Color32::from_rgb(11, 11, 20))
        } else if i < step {
            (p.surface3, p.good_text)
        } else {
            (p.surface, p.muted)
        };
        painter.circle_filled(c, 11.0, fill);
        if i > step {
            painter.circle_stroke(c, 11.0, Stroke::new(1.0, p.border));
        }
        painter.text(
            c,
            Align2::CENTER_CENTER,
            if i < step {
                "✓".to_string()
            } else {
                format!("{}", i + 1)
            },
            FontId::monospace(11.5),
            ink,
        );
        painter.text(
            pos2(c.x + 16.0, c.y),
            Align2::LEFT_CENTER,
            nachtwacht_i18n::t(name),
            FontId::proportional(12.5),
            if i == step { p.ink } else { p.muted },
        );
    }
}

fn text_w(name: &'static str) -> f32 {
    nachtwacht_i18n::t(name).chars().count() as f32 * 6.6 + 6.0
}

fn status_row(ui: &mut Ui, p: &Palette, ok: Option<bool>, text: &str) {
    ui.horizontal(|ui| {
        let col = match ok {
            Some(true) => p.good,
            Some(false) => p.critical,
            None => p.faint,
        };
        dot(ui, col);
        ui.label(RichText::new(text).color(if ok == Some(false) { p.ink } else { p.muted }));
    });
}

fn wizard_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let snap = sh.polar.snap.clone();
    let running = sh.polar.running();
    match (&snap, running) {
        (Some(s), true) => progress_view(ui, p, sh, s),
        (Some(s), false) => finished_view(ui, p, sh, s),
        (None, _) => setup_view(ui, p, sh),
    }
}

/// Stap 1: apparatuur nakijken en de keuzes.
fn setup_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    section(ui, p, tr!("Meten met plate solving"));
    ui.add_space(4.0);
    let manual = setting_bool(sh, "handmatig", false);
    let cam = sh.devices.connected(DeviceKind::Camera);
    let mount = sh.devices.connected(DeviceKind::Mount);
    let status = sh
        .devices
        .snap
        .mount
        .as_ref()
        .and_then(|m| m.status.clone());
    let parked = status.as_ref().is_some_and(|s| s.parked);
    let catalog = sh.solve_uses_sim()
        || sh
            .devices
            .solve
            .catalog
            .as_ref()
            .is_some_and(|c| c.stars.is_some());
    status_row(
        ui,
        p,
        Some(cam),
        &if cam {
            tr!("Camera verbonden").to_string()
        } else {
            tr!("Camera niet verbonden (Apparatuur)").to_string()
        },
    );
    if manual {
        status_row(
            ui,
            p,
            None,
            tr!("Uuras met de hand draaien: de montering hoeft niet verbonden"),
        );
    } else {
        status_row(
            ui,
            p,
            Some(mount && !parked),
            &if !mount {
                tr!("Montering niet verbonden (of kies: met de hand draaien)").to_string()
            } else if parked {
                tr!("Montering geparkeerd: ontparkeer hem eerst").to_string()
            } else {
                tr!("Montering verbonden").to_string()
            },
        );
    }
    status_row(
        ui,
        p,
        Some(catalog),
        &if catalog {
            tr!("Sterrencatalogus voor plate solving aanwezig").to_string()
        } else {
            tr!("Sterrencatalogus ontbreekt (Apparatuur › Plate solving)").to_string()
        },
    );
    ui.add_space(8.0);
    egui::Grid::new("pool-keuzes")
        .num_columns(2)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(tr!("Stap tussen de punten"));
            let mut step = setting_f64(sh, "stap", DEFAULT_STEP_DEG);
            if ui
                .add(egui::Slider::new(&mut step, 5.0..=30.0).step_by(1.0).suffix("°"))
                .on_hover_text(tr!("Groter is nauwkeuriger (bij 20° ongeveer twee keer zo nauwkeurig als bij 15°), maar vraagt meer vrije hemel."))
                .changed()
            {
                set(sh, "stap", json!(step));
            }
            ui.end_row();
            ui.label(tr!("Richting"));
            let mut dir = sh.settings.data["polar"]["richting"]
                .as_str()
                .and_then(RaDirection::from_key)
                .unwrap_or(RaDirection::Auto);
            ui.horizontal(|ui| {
                for d in [RaDirection::Auto, RaDirection::West, RaDirection::East] {
                    if ui.radio_value(&mut dir, d, d.label()).changed() {
                        set(sh, "richting", json!(d.key()));
                    }
                }
            });
            ui.end_row();
            ui.label(tr!("Beginpunt"));
            let mut chosen = sh.settings.data["polar"]["start"].as_str() == Some("kies");
            ui.horizontal(|ui| {
                if ui.radio_value(&mut chosen, false, tr!("waar hij nu staat")).changed() {
                    set(sh, "start", json!("huidig"));
                }
                if ui.radio_value(&mut chosen, true, tr!("kies")).changed() {
                    set(sh, "start", json!("kies"));
                }
            });
            ui.end_row();
            if chosen {
                ui.label("");
                ui.horizontal(|ui| {
                    let mut ha = setting_f64(sh, "start_uur", -1.0);
                    let mut dec = setting_f64(sh, "start_dec", 20.0);
                    ui.label(tr!("uurhoek"));
                    let a = ui.add(egui::DragValue::new(&mut ha).range(-5.5..=5.5).speed(0.05).suffix(" u"));
                    ui.label(tr!("declinatie"));
                    let b = ui.add(egui::DragValue::new(&mut dec).range(-60.0..=60.0).speed(0.5).suffix("°"));
                    if a.changed() {
                        set(sh, "start_uur", json!(ha));
                    }
                    if b.changed() {
                        set(sh, "start_dec", json!(dec));
                    }
                });
                ui.end_row();
            }
            ui.label(tr!("Belichting"));
            let mut exp = setting_f64(sh, "belichting", 4.0);
            if ui
                .add(egui::DragValue::new(&mut exp).range(0.5..=30.0).speed(0.1).suffix(" s"))
                .changed()
            {
                set(sh, "belichting", json!(exp));
            }
            ui.end_row();
            ui.label(tr!("Tolerantie"));
            let mut tol = setting_f64(sh, "tolerantie", DEFAULT_TOLERANCE_ARCMIN);
            if ui
                .add(egui::DragValue::new(&mut tol).range(0.2..=10.0).speed(0.05).suffix("′"))
                .on_hover_text(tr!("1′ is ruim genoeg op 731 mm met guiding: de declinatie loopt dan hooguit een kwart boogseconde per minuut weg en veldrotatie is niet te zien. Onder 2′ is ook prima."))
                .changed()
            {
                set(sh, "tolerantie", json!(tol));
            }
            ui.end_row();
        });
    ui.add_space(4.0);
    let mut refr = setting_bool(sh, "refractie", true);
    if check(ui, p, &mut refr, tr!("Rekening houden met refractie (de pool staat hoger dan hij is)"))
        .on_hover_text(tr!("Door de lucht zie je de pool een fractie hoger dan hij werkelijk staat: op 52° ongeveer 0,75′. De as hoort naar de werkelijke pool te wijzen; met dit vinkje rekent Nightgazer dat verschil mee (luchtdruk uit je hoogte, 10 °C)."))
        .changed()
    {
        set(sh, "refractie", json!(refr));
    }
    let mut man = manual;
    if check(
        ui,
        p,
        &mut man,
        tr!("Uuras met de hand draaien (koppeling los)"),
    )
    .changed()
    {
        set(sh, "handmatig", json!(man));
    }
    // de punten vooraf nagaan
    if let (false, Some(st)) = (man, &status) {
        let o = sh.polar_options(Purpose::Measure);
        let (ha, dec) = match o.start {
            StartPoint::HaDec { ha_h, dec_deg } => (ha_h * 15.0, dec_deg),
            StartPoint::Current => {
                let lst = st.sidereal_time_h.unwrap_or_else(|| {
                    nachtwacht_core::ephem::last_deg(Utc::now(), o.site.lon_deg) / 15.0
                });
                ((lst - st.ra_h) * 15.0, st.dec_deg)
            }
        };
        let lim = sh.devices.limits(&sh.settings);
        ui.add_space(6.0);
        match plan_points(
            &lim,
            o.site.lon_deg,
            ha,
            dec,
            o.step_deg,
            o.direction,
            Utc::now(),
            o.exposure_s + 22.0,
            o.margin_deg,
        ) {
            Ok((pts, d)) => {
                ui.label(
                    RichText::new(tr!(
                        "De drie punten ({d}): {a}",
                        d = d.label(),
                        a = pts
                            .iter()
                            .map(|x| format!("{:.0}°/{:.0}°", x.alt_deg, x.limit_deg))
                            .collect::<Vec<_>>()
                            .join(" · ")
                    ))
                    .size(11.5)
                    .color(p.muted),
                )
                .on_hover_text(tr!(
                    "Hoogte van elk punt / de grens daar (horizon of minimum)."
                ));
            }
            Err(e) => {
                ui.label(RichText::new(e).size(12.0).color(p.warning));
            }
        }
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let can = cam && (man || (mount && !parked));
        if ui
            .add_enabled(can, crate::devices::primary(p, tr!("Meten starten")))
            .clicked()
        {
            sh.polar_start(Purpose::Measure);
        }
        if ui
            .add_enabled(can, egui::Button::new(tr!("Alleen controleren")))
            .on_hover_text(tr!(
                "Drie punten meten zonder bijstellen: hoe goed staat hij nu?"
            ))
            .clicked()
        {
            sh.polar_start(Purpose::Verify);
        }
        if !cam && ui.button(tr!("Naar Apparatuur")).clicked() {
            sh.goto = Some(crate::Page::Devices);
        }
    });
}

fn point_text(s: &PolarSnapshot, i: usize) -> (Option<bool>, String) {
    let pt = &s.points[i];
    let busy = match s.phase {
        Phase::Moving(n) if n == i => Some(tr!("richten…").to_string()),
        Phase::Exposing(n) if n == i => Some(match s.exposure_progress {
            Some(f) => tr!("belichten {p} %", p = format!("{:.0}", f * 100.0)),
            None => tr!("belichten…").to_string(),
        }),
        Phase::Solving(n) if n == i => Some(tr!("oplossen…").to_string()),
        _ => None,
    };
    if let Some(b) = busy {
        let extra = if pt.attempts > 1 {
            tr!(" (poging {n})", n = pt.attempts)
        } else {
            String::new()
        };
        return (None, format!("{b}{extra}"));
    }
    if let Some((ra, dec)) = pt.solved {
        return (
            Some(true),
            tr!(
                "opgelost: {a} {b}",
                a = nachtwacht_devices::manager::fmt_ra(ra / 15.0),
                b = nachtwacht_devices::manager::fmt_dec(dec)
            ),
        );
    }
    if pt.failed {
        return (
            Some(false),
            tr!("overgeslagen (niet op te lossen)").to_string(),
        );
    }
    let plan = pt
        .planned
        .map(|q| tr!(" · {a}° hoog", a = format!("{:.0}", q.alt_deg)))
        .unwrap_or_default();
    (None, format!("{}{plan}", tr!("wacht")))
}

fn log_list(ui: &mut Ui, p: &Palette, s: &PolarSnapshot, rows: usize) {
    egui::ScrollArea::vertical()
        .id_salt("pool-log")
        .max_height(rows as f32 * 18.0)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for l in s.log.iter().rev().take(60).rev() {
                let col = match l.level {
                    EventLevel::Error => p.critical,
                    EventLevel::Warn => p.warning,
                    _ => p.muted,
                };
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        l.time.with_timezone(&chrono::Local).format("%H:%M:%S"),
                        l.text
                    ))
                    .size(11.5)
                    .color(col),
                );
            }
        });
}

/// Stap 2–4 terwijl de run loopt.
fn progress_view(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &PolarSnapshot) {
    let run = sh.polar.run.clone().expect("run");
    section(ui, p, &phase_text(s));
    ui.add_space(4.0);
    for i in 0..s.points.len() {
        let (ok, t) = point_text(s, i);
        status_row(ui, p, ok, &tr!("Punt {n}: {t}", n = i + 1, t = t));
    }
    if let Some(f) = s.exposure_progress {
        ui.add(egui::ProgressBar::new(f as f32).desired_height(6.0));
    }
    if let Some(q) = &s.prompt {
        ui.add_space(6.0);
        egui::Frame::new()
            .fill(p.accent_soft)
            .corner_radius(6)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.label(RichText::new(q).color(p.ink));
                ui.horizontal(|ui| {
                    if ui.add(crate::devices::primary(p, tr!("Verder"))).clicked() {
                        run.answer(true);
                    }
                });
            });
    }
    if s.phase == Phase::Measured {
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr!(
                "Lees rechts de fout en de richting van de knoppen. Klik dan op Bijstellen: Nightgazer blijft opnames maken op het laatste punt en laat de fout live zien terwijl jij draait."
            ))
            .color(p.muted),
        );
        ui.horizontal(|ui| {
            if ui
                .add(crate::devices::primary(p, tr!("Bijstellen")))
                .clicked()
            {
                run.adjust();
            }
            if ui.button(tr!("Klaar zonder bijstellen")).clicked() {
                run.finish();
            }
        });
    }
    if s.phase == Phase::Adjusting {
        ui.add_space(6.0);
        let within = s.current.is_some_and(|e| e.within(s.tolerance_arcmin));
        ui.label(
            RichText::new(if within {
                tr!("Binnen de tolerantie. Zet de knoppen voorzichtig vast (kijk of het getal blijft staan) en klik op Klaar.")
            } else {
                tr!("Draai aan de knoppen in de richting van de pijlen; elke paar seconden komt er een nieuwe meting. Draai rustig: na elke draai één opname afwachten.")
            })
            .color(if within { p.good_text } else { p.muted }),
        );
        if let Some(c) = s.conditioning.filter(|c| *c < 0.2) {
            ui.label(
                RichText::new(tr!(
                    "Hoogte en azimut zijn op dit punt slecht te scheiden ({c}): de getallen springen meer. Een punt dichter bij de meridiaan is beter.",
                    c = format!("{c:.2}")
                ))
                .size(11.5)
                .color(p.warning),
            );
        }
        ui.horizontal(|ui| {
            if ui.add(crate::devices::primary(p, tr!("Klaar"))).clicked() {
                run.finish();
            }
            ui.label(
                RichText::new(tr!(
                    "{n} opnames, {f} niet opgelost",
                    n = s.live_frames,
                    f = s.live_failed
                ))
                .size(11.5)
                .color(p.muted),
            );
        });
    }
    ui.add_space(6.0);
    if ui
        .add(crate::devices::stop_button(p, tr!("Afbreken"), false))
        .on_hover_text(tr!(
            "Belichting en beweging stoppen; het volgen gaat terug zoals het was."
        ))
        .clicked()
    {
        run.cancel();
    }
    ui.add_space(6.0);
    log_list(ui, p, s, 7);
}

/// Stap 5, of een afgebroken of mislukte run.
fn finished_view(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &PolarSnapshot) {
    match &s.phase {
        Phase::Done => {
            section(ui, p, tr!("Klaar"));
            ui.add_space(4.0);
            let before = s.measured;
            let after = s.current;
            match (before, after) {
                (Some(b), Some(a)) => {
                    ui.label(
                        RichText::new(tr!(
                            "Van {b}′ naar {a}′",
                            b = fmt1(b.total_arcmin),
                            a = fmt1(a.total_arcmin)
                        ))
                        .size(20.0)
                        .strong()
                        .color(if a.within(s.tolerance_arcmin) {
                            p.good_text
                        } else {
                            p.ink
                        }),
                    );
                }
                (Some(b), None) => {
                    ui.label(
                        RichText::new(tr!("Gemeten: {b}′", b = fmt1(b.total_arcmin)))
                            .size(20.0)
                            .strong(),
                    );
                }
                _ => {}
            }
            ui.label(
                RichText::new(tr!(
                    "Zet de knoppen vast. Wil je zeker weten dat het zo blijft, meet dan nog een keer (de as opnieuw, zonder bijstellen)."
                ))
                .color(p.muted),
            );
        }
        Phase::Cancelled => {
            section(ui, p, tr!("Afgebroken"));
            ui.label(RichText::new(tr!("Het volgen staat weer zoals het was.")).color(p.muted));
        }
        Phase::Failed(e) => {
            section(ui, p, tr!("Mislukt"));
            ui.label(RichText::new(e).color(p.critical));
        }
        _ => {}
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui
            .add(crate::devices::primary(p, tr!("Controleren")))
            .on_hover_text(tr!("Opnieuw drie punten meten, zonder bijstellen"))
            .clicked()
        {
            sh.polar_start(Purpose::Verify);
        }
        if ui.button(tr!("Opnieuw meten en bijstellen")).clicked() {
            sh.polar_start(Purpose::Measure);
        }
        if ui.button(tr!("Instellingen")).clicked() {
            sh.polar.run = None;
            sh.polar.snap = None;
        }
    });
    ui.add_space(6.0);
    log_list(ui, p, s, 6);
}

/// De fout: roos, grote getallen en de richting van de knoppen.
fn result_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(s) = sh.polar.snap.clone() else {
        section(ui, p, tr!("Hoe het werkt"));
        ui.add_space(4.0);
        ui.label(RichText::new(tr!(
            "Nightgazer maakt drie opnames, telkens na een draai van de uuras, en lost ze op. Uit de drie standen volgt de werkelijke draaias van de montering, en daaruit hoeveel hij te hoog of te laag en te ver naar links of rechts wijst ten opzichte van de pool."
        )).color(p.muted));
        ui.add_space(4.0);
        ui.label(RichText::new(tr!(
            "Daarna blijft hij opnames maken op het laatste punt: terwijl jij aan de knoppen draait, schuift het beeld en ziet de roos hiernaast de stip naar het midden lopen. Links en rechts zijn gezien van achter de montering, kijkend naar de pool."
        )).color(p.muted));
        ui.add_space(8.0);
        let side = ui.available_width().min(300.0);
        ui.vertical_centered(|ui| bullseye(ui, p, None, &[], 1.0, side));
        return;
    };
    let e = s.shown_error().copied();
    let tol = s.tolerance_arcmin;
    let within = e.is_some_and(|e| e.within(tol));
    ui.horizontal(|ui| {
        section(
            ui,
            p,
            if s.current.is_some() {
                tr!("Fout nu")
            } else {
                tr!("Gemeten fout")
            },
        );
        if let Some(f) = &s.fit {
            ui.label(
                RichText::new(tr!(
                    "± {a}′ · {n} punten",
                    a = fmt1(f.sigma_arcmin.max(0.05)),
                    n = f.frames
                ))
                .size(11.0)
                .color(p.faint),
            );
        }
    });
    let w = ui.available_width();
    let side = (w * 0.5).clamp(220.0, 340.0);
    ui.horizontal_top(|ui| {
        bullseye(ui, p, e.as_ref(), &s.trail, tol, side);
        ui.add_space(14.0);
        ui.vertical(|ui| {
            let Some(e) = e else {
                ui.label(RichText::new(tr!("Nog geen meting")).color(p.muted));
                return;
            };
            ui.label(
                RichText::new(format!("{}′", fmt1(e.total_arcmin)))
                    .size(44.0)
                    .family(crate::theme::semibold())
                    .color(if within { p.good_text } else { p.ink }),
            );
            ui.label(
                RichText::new(if within {
                    tr!("binnen de tolerantie van {t}′", t = fmt1(tol))
                } else {
                    tr!("totaal · doel {t}′", t = fmt1(tol))
                })
                .color(if within { p.good_text } else { p.muted }),
            );
            ui.add_space(10.0);
            big_turn(
                ui,
                p,
                tr!("HOOGTE"),
                e.alt_arcmin,
                e.alt_turn().arrow(),
                e.alt_turn().label(),
                e.within(tol) || e.alt_arcmin.abs() < tol / 2.0,
            );
            ui.add_space(6.0);
            big_turn(
                ui,
                p,
                tr!("AZIMUT"),
                e.right_arcmin(),
                e.az_turn().arrow(),
                e.az_turn().label(),
                e.within(tol) || e.right_arcmin().abs() < tol / 2.0,
            );
        });
    });
    if let Some(e) = e {
        ui.add_space(8.0);
        // binnen de tolerantie hoeft er niets meer te draaien
        if !e.within(tol) {
            ui.label(RichText::new(alt_advice(&e)).color(p.ink));
            ui.label(RichText::new(az_advice(&e)).color(p.ink));
        }
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "Gezien van achter de montering, kijkend naar de pool. CEM25P: de hoogte met de grote knop achter onder de kop; het azimut met de twee knoppen tegen het pennetje (de ene losdraaien, de andere aandraaien). Zet eventuele borgschroeven eerst een fractie los en daarna weer vast."
            ))
            .size(11.5)
            .color(p.muted),
        );
    }
}

fn big_turn(ui: &mut Ui, p: &Palette, label: &str, v: f64, arrow: &str, word: &str, ok: bool) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            section(ui, p, label);
            ui.label(
                RichText::new(format!(
                    "{}{}′",
                    if v >= 0.0 { "+" } else { "−" },
                    fmt1(v.abs())
                ))
                .size(22.0)
                .family(crate::theme::semibold())
                .color(p.ink),
            );
        });
        ui.add_space(8.0);
        let (txt, col) = if ok {
            ("✓".to_string(), p.good_text)
        } else {
            (format!("{arrow} {word}"), p.accent)
        };
        ui.label(RichText::new(txt).size(20.0).strong().color(col));
    });
}

/// De roos: het midden is de pool; de stip is waar de as nu wijst (rechts = rechts gezien van
/// achter de montering, boven = te hoog). Ringen: de tolerantie en daarbuiten op een
/// wortelschaal, zodat ook een grote fout erop past.
fn bullseye(
    ui: &mut Ui,
    p: &Palette,
    e: Option<&PolarError>,
    trail: &[(f64, f64)],
    tol: f64,
    side: f32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(10), p.night);
    let c = rect.center();
    let r = side / 2.0 - 22.0;
    // schaal: tot de grootste fout (minstens 4× de tolerantie)
    let max_e = trail
        .iter()
        .map(|(x, y)| x.hypot(*y))
        .chain(e.map(|e| e.total_arcmin))
        .fold(tol * 4.0, f64::max)
        * 1.1;
    let k = |m: f64| (m / max_e).sqrt().min(1.0) as f32 * r;
    let to = |x: f64, y: f64| {
        let m = x.hypot(y);
        if m < 1e-9 {
            return c;
        }
        let rr = k(m);
        c + vec2((x / m) as f32 * rr, -(y / m) as f32 * rr)
    };
    // ringen: tolerantie, 2×, 5×, 10×, …
    let mut rings = vec![tol];
    for f in [2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0] {
        if tol * f < max_e {
            rings.push(tol * f);
        }
    }
    let grid = Stroke::new(1.0, p.grid);
    painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], grid);
    painter.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], grid);
    for (i, m) in rings.iter().enumerate() {
        let rr = k(*m);
        if i == 0 {
            painter.circle_filled(c, rr, p.good.gamma_multiply(0.18));
            painter.circle_stroke(c, rr, Stroke::new(1.5, p.good));
        } else {
            painter.circle_stroke(c, rr, grid);
            painter.text(
                c + vec2(rr * 0.71 + 2.0, -rr * 0.71 - 2.0),
                Align2::LEFT_BOTTOM,
                format!(
                    "{}′",
                    fmt1(*m).trim_end_matches(",0").trim_end_matches(".0")
                ),
                FontId::monospace(10.0),
                p.faint,
            );
        }
    }
    let lbl = |pos: egui::Pos2, a: Align2, t: &str| {
        painter.text(pos, a, t, FontId::proportional(11.0), p.muted);
    };
    lbl(
        c + vec2(0.0, -r - 4.0),
        Align2::CENTER_BOTTOM,
        tr!("te hoog"),
    );
    lbl(c + vec2(0.0, r + 4.0), Align2::CENTER_TOP, tr!("te laag"));
    lbl(c + vec2(-r - 2.0, -10.0), Align2::LEFT_BOTTOM, tr!("links"));
    lbl(
        c + vec2(r + 2.0, -10.0),
        Align2::RIGHT_BOTTOM,
        tr!("rechts"),
    );
    // het spoor
    if !trail.is_empty() {
        let mut pts: Vec<egui::Pos2> = trail.iter().map(|(x, y)| to(*x, *y)).collect();
        if let Some(e) = e {
            pts.push(to(e.right_arcmin(), e.alt_arcmin));
        }
        painter.add(egui::Shape::line(
            pts.clone(),
            Stroke::new(1.5, p.accent.gamma_multiply(0.5)),
        ));
        for q in &pts[..pts.len().saturating_sub(1)] {
            painter.circle_filled(*q, 2.5, p.accent.gamma_multiply(0.6));
        }
    }
    if let Some(e) = e {
        let q = to(e.right_arcmin(), e.alt_arcmin);
        let col = if e.within(tol) { p.good } else { p.accent };
        // pijl van de stip naar het midden
        if (q - c).length() > 14.0 {
            let v = (c - q) * 0.35;
            painter.arrow(q, v, Stroke::new(2.0, col.gamma_multiply(0.8)));
        }
        painter.circle_filled(q, 7.0, col);
        painter.circle_stroke(q, 11.0, Stroke::new(1.5, col));
    }
    painter.circle_filled(c, 2.5, p.ink);
}

fn history_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(h) = sh.polar.history.as_ref() else {
        return;
    };
    if h.runs.is_empty() {
        return;
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Geschiedenis"));
        ui.add_space(4.0);
        egui::Grid::new("pool-historie")
            .num_columns(5)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                for t in [
                    tr!("Datum"),
                    tr!("Soort"),
                    tr!("Voor"),
                    tr!("Na"),
                    tr!("Onzekerheid"),
                ] {
                    ui.label(RichText::new(t).size(11.5).color(p.faint));
                }
                ui.end_row();
                for e in h.runs.iter().rev().take(6) {
                    ui.label(
                        e.time
                            .with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M")
                            .to_string(),
                    );
                    ui.label(if e.purpose == "controle" {
                        tr!("controle")
                    } else {
                        tr!("meting")
                    });
                    ui.label(format!("{}′", fmt1(e.before_total_arcmin)));
                    ui.label(
                        e.after_total_arcmin
                            .map(|a| format!("{}′", fmt1(a)))
                            .unwrap_or_else(|| "–".into()),
                    );
                    ui.label(format!("± {}′", fmt1(e.uncertainty_arcmin)));
                    ui.end_row();
                }
            });
    });
}

/// De handmatige hulp: Polaris in de poolzoeker en het stappenplan.
fn manual_section(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let loc = sh.settings.location();
    let mut inverted = sh.settings.data["polar"]["inverted_view"]
        .as_bool()
        .unwrap_or(true);
    if check(
        ui,
        p,
        &mut inverted,
        tr!("Omgekeerd beeld (zoals door de poolzoeker)"),
    )
    .changed()
    {
        sh.settings.section_mut("polar")["inverted_view"] = json!(inverted);
        let _ = sh.settings.save();
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
    let now = Utc::now();
    let pos = polaris_position(loc.lat, loc.lon, now);
    let pole = sky::pole_of_date_j2000(now);
    let ctx = ui.ctx().clone();
    let (ra, dec) = POLARIS;
    sh.request_sky(
        &ctx,
        "poolzoeker",
        skyview::survey_job("dss", ra, dec, 4.4, 900, 900),
    );
    sh.request_sky(
        &ctx,
        "zoekkaart",
        skyview::survey_job("mellinger", ra, dec, 110.0, 900, 900),
    );
    let clock = if inverted {
        pos.clock_scope
    } else {
        pos.clock_sky
    };
    let h = 560.0;
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(vec2(w * 0.42, h), td, |ui| {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("STAPPEN"));
                ui.add_space(4.0);
                step_list(ui, p, "pool", &STEPS);
            });
        });
        ui.allocate_ui_with_layout(vec2(ui.available_width(), h), td, |ui| {
            ui.columns(3, |c| {
                kpi(&mut c[0], p, tr!("POLARIS IN DE POOLZOEKER"), &tr!("{a} uur", a = clock_str(clock)), if inverted { tr!("omkerend beeld") } else { tr!("zoals met het blote oog") }, None);
                let hh = pos.hour_angle_h.trunc();
                let mm = ((pos.hour_angle_h - hh) * 60.0).trunc();
                kpi(&mut c[1], p, tr!("UURHOEK POLARIS"), &format!("{:02}:{:02}", hh as i64, mm as i64), &tr!("locatie {a}° N {a2}° O", a = format!("{:.2}", loc.lat), a2 = format!("{:.2}", loc.lon)), None);
                kpi(&mut c[2], p, tr!("AFSTAND TOT DE POOL"), &format!("{:.1}'", pos.distance_deg * 60.0), tr!("Polaris staat op deze cirkel om de pool"), None);
            });
            ui.add_space(6.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    for (i, name) in [(0u8, tr!("Poolzoeker")), (1u8, tr!("Zoekkaart (blote oog)"))] {
                        if ui.add(egui::Button::new(name).selected(sh.polar_view == i)).clicked() {
                            sh.polar_view = i;
                        }
                    }
                });
                let hint = if sh.polar_view == 0 {
                    tr!("Zo zie je het door de poolzoeker, met de echte sterren eromheen. Zet Polaris in het rondje.")
                } else {
                    tr!("Kijk naar het noorden. Volg vanaf de Grote Beer de lijn Merak - Dubhe ongeveer vijf keer zo ver door, dan kom je bij Polaris. Cassiopeia staat aan de andere kant.")
                };
                ui.label(RichText::new(hint).color(p.muted));
                let side = ui.available_width().min(h - 230.0).max(260.0);
                let key = if sh.polar_view == 0 { "poolzoeker" } else { "zoekkaart" };
                let img = match sh.sky.images.get(key) {
                    Some(Entry::Ready(r)) => Some(r.as_ref()),
                    _ => None,
                };
                if sh.polar_view == 0 {
                    ui.vertical_centered(|ui| reticle(ui, p, clock, side, img, pole));
                } else {
                    // de zoekkaart is wat je met het blote oog ziet: niet omgekeerd
                    ui.vertical_centered(|ui| skyview::pole_finder(ui, p, img, pole, pos.clock_sky, side));
                }
                match (img, sh.sky.images.get(key)) {
                    (Some(r), _) => skyview::credit(ui, p, r),
                    (None, Some(Entry::Failed(e))) if sh.polar_view == 0 => {
                        ui.label(RichText::new(tr!("Poolzoekerbeeld niet geladen: {e}", e = e)).size(11.5).color(p.muted));
                    }
                    (None, Some(Entry::Failed(_))) => {}
                    _ => {
                        ui.label(RichText::new(tr!("Sterrenbeeld wordt online opgehaald (één keer, daarna bewaard)…")).size(11.5).color(p.muted));
                    }
                }
            });
        });
    });
}

/// Dradenkruis van de poolzoeker met klok en Polaris op de juiste klokstand.
fn reticle(
    ui: &mut Ui,
    p: &Palette,
    clock: f64,
    side: f32,
    sky_img: Option<&Ready>,
    pole: (f64, f64),
) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(12), p.night);
    let c = rect.center();
    let r = side / 2.0 - 10.0;
    let ring = r * 0.62;
    if let Some(img) = sky_img {
        skyview::polar_sky(&painter, p, img, pole, clock, c, ring, r);
    }
    let red = Stroke::new(1.5, p.reticle);
    painter.circle_stroke(c, r, red);
    painter.circle_stroke(c, ring, red);
    painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], red);
    painter.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], red);
    for hr in 1..=12 {
        let a = (90.0 - hr as f32 * 30.0) * PI / 180.0;
        let q = c + vec2(a.cos(), -a.sin()) * (ring - 16.0);
        painter.text(
            q,
            Align2::CENTER_CENTER,
            hr.to_string(),
            FontId::proportional(12.0),
            p.muted,
        );
    }
    let a = (90.0 - clock as f32 * 30.0) * PI / 180.0;
    let star = c + vec2(a.cos(), -a.sin()) * ring;
    painter.circle_filled(star, 6.0, p.accent);
    painter.circle_stroke(star, 12.0, Stroke::new(2.0, p.accent));
    painter.text(
        pos2(star.x + 16.0, star.y),
        Align2::LEFT_CENTER,
        tr!("Polaris"),
        FontId::proportional(13.0),
        p.ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_steps_follow_the_phase() {
        assert_eq!(wizard_step(None), 0);
        let mut s = PolarSnapshot {
            phase: Phase::Exposing(1),
            purpose: Purpose::Measure,
            direction: None,
            points: vec![],
            fit: None,
            measured: None,
            current: None,
            trail: vec![],
            live_frames: 0,
            live_failed: 0,
            conditioning: None,
            prompt: None,
            log: vec![],
            tolerance_arcmin: 1.0,
            exposure_progress: None,
            started: Utc::now(),
            entry: None,
        };
        assert_eq!(wizard_step(Some(&s)), 1);
        s.phase = Phase::Measured;
        assert_eq!(wizard_step(Some(&s)), 2);
        s.phase = Phase::Adjusting;
        assert_eq!(wizard_step(Some(&s)), 3);
        s.phase = Phase::Done;
        assert_eq!(wizard_step(Some(&s)), 4);
    }

    #[test]
    fn advice_texts_name_the_direction() {
        nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
        let e = PolarError {
            alt_arcmin: 12.34,
            east_arcmin: -3.0,
            total_arcmin: 12.7,
            north: true,
            axis_alt_az: (0.0, 0.0),
            pole_alt_az: (0.0, 0.0),
        };
        assert!(alt_advice(&e).contains("12,3′ te hoog") && alt_advice(&e).contains("omlaag"));
        // noord: oost = rechts, dus −3′ = te ver naar links → naar rechts draaien
        assert!(
            az_advice(&e).contains("naar links") && az_advice(&e).contains("naar rechts draaien")
        );
        let south = PolarError { north: false, ..e };
        assert!(az_advice(&south).contains("te ver naar rechts"));
    }
}
