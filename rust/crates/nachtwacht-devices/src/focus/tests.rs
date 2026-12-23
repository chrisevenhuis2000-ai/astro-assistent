//! Autofocus van begin tot eind op de simulator: beide kanten, speling, temperatuur,
//! wolken, het eind van het bereik, afbreken en een slechte passing.
//!
//! Wacht nooit op een vaste tijd: de runs blokkeren zelf, en waar een test op iets wacht
//! peilt hij de toestand met een ruime grens (ook onder zware CPU-last).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::autofocus::{self, AfEvent, AfOutcome, AutofocusRequest};
use super::bahtinov;
use super::metrics::{self, BayerMode, MetricOptions};
use super::settings::{BacklashMethod, FocusSettings};
use crate::manager::{CancelToken, DeviceHub, HubOptions};
use crate::sim::{
    SimBahtinov, SimCamera, SimClock, SimConfig, SimFilterWheel, SimFocuser, SimMount, World,
};
use crate::{DeviceKind, Exposure};
use chrono::{TimeZone, Utc};

const T: Duration = Duration::from_secs(30);
const FOCAL: f64 = 250.0;
const APERTURE: f64 = 62.5;
const EXPOSURE: f64 = 20.0;

fn fast_opts() -> HubOptions {
    HubOptions {
        poll_idle: Duration::from_millis(30),
        poll_busy: Duration::from_millis(10),
        poll_exposing: Duration::from_millis(5),
        reconnect_min: Duration::from_millis(40),
        reconnect_max: Duration::from_millis(200),
        ..HubOptions::default()
    }
}

/// Een breed beeldveld (genoeg sterren) met een echte defocus: schijfjes met een
/// centrale obstructie.
fn cfg() -> SimConfig {
    SimConfig {
        sensor_width: 1200,
        sensor_height: 900,
        pixel_um: 6.0,
        focal_length_mm: FOCAL,
        aperture_mm: APERTURE,
        color: false,
        seeing_arcsec: 8.0,
        time_scale: 400.0,
        hot_pixels_per_mpx: 0.0,
        realistic_defocus: true,
        obstruction: 0.3,
        best_focus: 20_000,
        focuser_start: 20_000,
        focuser_max_step: 40_000,
        focuser_speed_steps_s: 2_000.0,
        backlash_steps: 60,
        // een vaste begintijd: de montering staat na het ontparkeren op de pool, en hoe het
        // veld daar gedraaid ligt (welke sterren in het deelbeeld vallen) hangt van de
        // sterrentijd af. Met de systeemklok wisselde de uitkomst met het uur van de dag.
        clock: SimClock::running_from(Utc.with_ymd_and_hms(2026, 12, 20, 5, 0, 0).unwrap()),
        ..SimConfig::default()
    }
}

fn hub(w: &World) -> DeviceHub {
    // de hub rekent met de klok van de simulator (hoogtegrens, J2000 ↔ van de dag), niet met
    // de systeemklok: anders hangt af van het uur van de dag of een doel boven de grens staat
    let hub = DeviceHub::with_options(HubOptions {
        clock: {
            let w = w.clone();
            std::sync::Arc::new(move || w.now())
        },
        ..fast_opts()
    });
    hub.attach_mount(Box::new(SimMount::new(w.clone())));
    hub.attach_camera(Box::new(SimCamera::new(w.clone())));
    hub.attach_focuser(Box::new(SimFocuser::new(w.clone())));
    hub.attach_filter_wheel(Box::new(SimFilterWheel::new(w.clone())));
    hub.attach_rotator(Box::new(crate::sim::SimRotator::new(w.clone())));
    hub.attach_flat_panel(Box::new(crate::sim::SimFlatPanel::new(w.clone())));
    for k in DeviceKind::ALL {
        hub.connect_and_wait(k, T).unwrap();
    }
    // volgen, anders lopen de sterren (een klein beetje) uit
    hub.unpark();
    wait_for("ontparkeren", || {
        !hub.snapshot().mount.unwrap().status.unwrap().parked
    });
    hub.set_tracking(true);
    wait_for("volgen", || {
        hub.snapshot().mount.unwrap().status.unwrap().tracking
    });
    hub
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + T;
    while !f() {
        assert!(Instant::now() < end, "wachten op {what} duurde te lang");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settings() -> FocusSettings {
    FocusSettings {
        exposure_s: EXPOSURE,
        points: 9,
        region_pct: 90,
        min_stars: 4,
        ..FocusSettings::default()
    }
}

fn request(s: FocusSettings) -> AutofocusRequest {
    AutofocusRequest {
        settings: s,
        focal_mm: FOCAL,
        aperture_mm: APERTURE,
        source: "test".into(),
    }
}

/// Zet de focuser (werkelijke uittrek) op `real`, altijd naar buiten eindigend.
fn put_focuser(hub: &DeviceHub, w: &World, real: i32) {
    let c = CancelToken::new();
    let b = 60;
    hub.focus_move_and_wait((real + b - 400).max(0), T, &c)
        .unwrap();
    hub.focus_move_and_wait(real + b, T, &c).unwrap();
    assert!((w.focuser_real_position() - real as f64).abs() < 1.0);
}

fn position(hub: &DeviceHub) -> i32 {
    hub.snapshot().focuser.unwrap().status.unwrap().position
}

fn run(hub: &DeviceHub, s: FocusSettings) -> autofocus::AutofocusReport {
    autofocus::run(hub, &request(s), &CancelToken::new(), &|_| {})
}

fn hfr_at(hub: &DeviceHub) -> Option<f64> {
    let f = hub
        .expose_and_wait(
            Exposure {
                seconds: EXPOSURE,
                ..Exposure::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    let p = metrics::plane_from_frame(&f, None, 65535, BayerMode::Equalise);
    metrics::measure_plane(&p, &MetricOptions::default()).hfr
}

/// De stap uit de kritieke focuszone voor deze opstelling (f/4, 6 µm, 1 µm per stap).
fn step() -> i32 {
    super::settings::auto_step(&settings(), FOCAL, APERTURE, 6.0, 1.0)
}

#[test]
fn sim_renders_defocus_as_donuts_and_hfr_follows() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best);
    let sharp = hfr_at(&hub).expect("sterren in focus");
    put_focuser(&hub, &w, best + 6 * step());
    let f = hub
        .expose_and_wait(
            Exposure {
                seconds: EXPOSURE,
                ..Exposure::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    let p = metrics::plane_from_frame(&f, None, 65535, BayerMode::Equalise);
    let m = metrics::measure_plane(&p, &MetricOptions::default());
    let blurred = m.hfr.expect("sterren uit focus");
    assert!(blurred > 2.0 * sharp, "{blurred} tegen {sharp}");
    assert!(m.donut, "uit focus met obstructie: donuts ({m:?})");
    put_focuser(&hub, &w, best - 6 * step());
    let other = hfr_at(&hub).unwrap();
    assert!(
        (other / blurred - 1.0).abs() < 0.35,
        "symmetrisch: {other} tegen {blurred}"
    );
}

fn assert_in_focus(w: &World, rep: &autofocus::AutofocusReport) {
    assert!(rep.success(), "{:?}\n{}", rep.outcome, rep.log.join("\n"));
    let err = w.focuser_real_position() - w.best_focus();
    // binnen een halve stap van de V-curve (de kritieke focuszone is ruimer)
    assert!(
        err.abs() <= 0.5 * step() as f64 + 5.0,
        "uittrek {} beste {} (fout {err:.0}, stap {})\n{}",
        w.focuser_real_position(),
        w.best_focus(),
        step(),
        rep.log.join("\n")
    );
    let b = rep.hfr_after.unwrap();
    if let Some(a) = rep.hfr_before {
        assert!(b <= a * 1.1, "HFR {a} → {b}");
    }
    assert!(rep.r2().unwrap() > 0.8);
}

#[test]
fn autofocus_from_inside_with_backlash() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best - 3 * step());
    let rep = run(&hub, settings());
    assert_in_focus(&w, &rep);
    assert!(rep.hfr_after.unwrap() < rep.hfr_before.unwrap());
    assert!(rep.points.iter().filter(|p| !p.coarse).count() >= 9);
    assert_eq!(rep.final_position, position(&hub));
}

#[test]
fn autofocus_from_outside_far_off_uses_coarse_search() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best + 14 * step());
    let rep = run(&hub, settings());
    assert_in_focus(&w, &rep);
    assert!(rep
        .points
        .iter()
        .any(|p| p.coarse && p.position != rep.start_position));
}

#[test]
fn autofocus_with_fixed_compensation_and_inward_approach() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best + 2 * step());
    let mut s = settings();
    s.backlash.method = BacklashMethod::Compensate;
    s.backlash.steps = 60;
    s.approach = super::settings::Approach::Inward;
    let rep = run(&hub, s);
    assert_in_focus(&w, &rep);
}

#[test]
fn autofocus_follows_temperature_drift() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best);
    let r1 = run(&hub, settings());
    assert_in_focus(&w, &r1);
    // 8 stappen per °C: 12 °C kouder schuift de beste stand flink op
    w.set_temperature(-2.0);
    let moved = w.best_focus() - best as f64;
    assert!(moved.abs() > 1.5 * step() as f64, "verschuiving {moved}");
    let r2 = run(&hub, settings());
    assert_in_focus(&w, &r2);
    let shift = (r2.best_position.unwrap() - r1.best_position.unwrap()) as f64;
    assert!(
        (shift - moved).abs() < 0.6 * step() as f64,
        "{shift} tegen {moved}"
    );
    // de geschiedenis leert de helling
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("historie.json");
    let mut e1 = r1.history_entry();
    e1.temperature_c = Some(10.0);
    let mut e2 = r2.history_entry();
    e2.temperature_c = Some(-2.0);
    let mut e3 = e1.clone();
    e3.temperature_c = Some(4.0);
    e3.reference_position = (e1.reference_position + e2.reference_position) / 2;
    let mut h = super::settings::FocusHistory::default();
    for e in [e1, e2, e3] {
        h = super::settings::FocusHistory::append(&path, e).unwrap();
    }
    let sl = h.slope().expect("helling");
    assert!(
        (sl.steps_per_c - (-moved / 12.0)).abs() < 0.6 * step() as f64 / 12.0 + 1.0,
        "{} tegen {}",
        sl.steps_per_c,
        -moved / 12.0
    );
}

#[test]
fn clouds_fail_and_return_to_start() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best + step());
    let start = position(&hub);
    w.set_clouds(1.0);
    let rep = run(&hub, settings());
    assert!(
        matches!(rep.outcome, AfOutcome::Failed(_)),
        "{:?}",
        rep.outcome
    );
    assert_eq!(rep.final_position, start);
    assert_eq!(position(&hub), start);
}

#[test]
fn minimum_beyond_the_range_fails_safely() {
    // de beste stand ligt onder nul: onbereikbaar
    let mut c = cfg();
    c.best_focus = -300;
    c.focuser_start = 2_000;
    let w = World::new(c);
    let hub = hub(&w);
    put_focuser(&hub, &w, 300);
    let start = position(&hub);
    let mut s = settings();
    s.step = Some(120);
    let rep = run(&hub, s);
    assert!(!rep.success(), "{}", rep.log.join("\n"));
    assert_eq!(position(&hub), start);
    // nooit onder nul
    assert!(rep.points.iter().all(|p| p.position >= 0));
}

#[test]
fn cancel_stops_quickly_and_returns() {
    let w = World::new(cfg());
    let hub = Arc::new(hub(&w));
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best - 2 * step());
    let start = position(&hub);
    let cancel = CancelToken::new();
    let seen = Arc::new(Mutex::new(0usize));
    let (h2, c2, s2) = (hub.clone(), cancel.clone(), seen.clone());
    let th = std::thread::spawn(move || {
        autofocus::run(&h2, &request(settings()), &c2, &move |e| {
            if matches!(e, AfEvent::Point(_)) {
                *s2.lock().unwrap() += 1;
            }
        })
    });
    let end = Instant::now() + T;
    while *seen.lock().unwrap() < 3 {
        assert!(Instant::now() < end, "geen voortgang");
        std::thread::sleep(Duration::from_millis(5));
    }
    cancel.cancel();
    let rep = th.join().unwrap();
    assert_eq!(rep.outcome, AfOutcome::Cancelled);
    assert_eq!(position(&hub), start);
}

#[test]
fn flat_curve_is_rejected_and_start_restored() {
    // een te kleine stap: alle punten liggen binnen de seeing → geen V
    let w = World::new(cfg());
    let hub = hub(&w);
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best + 7);
    let start = position(&hub);
    let mut s = settings();
    s.step = Some(1);
    s.points = 5;
    let rep = run(&hub, s);
    assert!(!rep.success(), "{}", rep.log.join("\n"));
    assert_eq!(position(&hub), start);
}

#[test]
fn filter_offset_is_relative_to_reference() {
    let w = World::new(cfg());
    let hub = hub(&w);
    let c = CancelToken::new();
    // R (+10) met L als referentie
    hub.set_filter_and_wait(1, T, &c).unwrap();
    let best = w.best_focus().round() as i32;
    put_focuser(&hub, &w, best - step());
    let mut s = settings();
    s.reference_filter = Some("L".into());
    let rep = run(&hub, s);
    assert_in_focus(&w, &rep);
    assert_eq!(rep.filter.as_deref(), Some("R"));
    assert_eq!(rep.filter_offset, 10);
    assert_eq!(
        rep.reference_position,
        Some(rep.best_position.unwrap() - 10)
    );
}

#[test]
fn temperature_shift_moves_in_the_approach_direction() {
    let w = World::new(cfg());
    let hub = hub(&w);
    put_focuser(&hub, &w, 20_000);
    let p = position(&hub);
    let s = settings();
    let to = autofocus::apply_temperature_shift(&hub, &s, -25, &CancelToken::new()).unwrap();
    assert_eq!(to, p - 25);
    assert_eq!(position(&hub), p - 25);
    // overschieten: de werkelijke uittrek volgt de motor precies (min de speling)
    assert!((w.focuser_real_position() - (p - 25 - 60) as f64).abs() < 1.0);
}

#[test]
fn sim_bahtinov_spike_flips_sign_across_focus() {
    let mut c = cfg();
    c.bahtinov = Some(SimBahtinov {
        stars: 200,
        ..SimBahtinov::default()
    });
    c.realistic_defocus = false;
    c.max_adu = 65535;
    c.time_scale = 10_000.0;
    c.pointing_error_arcmin = (0.0, 0.0);
    let w = World::new(c);
    let hub = hub(&w);
    // Capella (0,1 mag): veruit de helderste ster in het veld, wat de klok ook zegt
    hub.slew_and_wait(5.278_2, 45.998, T, &CancelToken::new())
        .unwrap();
    let best = w.best_focus().round() as i32;
    let err = |real: i32| {
        put_focuser(&hub, &w, real);
        let f = hub
            .expose_and_wait(
                Exposure {
                    seconds: 900.0,
                    ..Exposure::default()
                },
                &CancelToken::new(),
            )
            .unwrap();
        let p = metrics::plane_from_frame(&f, None, 65535, BayerMode::Equalise);
        // de helderste plek (3×3 opgeteld) ruim binnen het beeld: Capella. Niet via
        // find_stars, die een ster met strepen als "geen ronde ster" kan afwijzen.
        let m = 110;
        let mut star = (0usize, 0usize, f32::MIN);
        for y in m..p.height - m {
            for x in m..p.width - m {
                let mut v = 0.0;
                for dy in 0..3 {
                    for dx in 0..3 {
                        v += p.at(x + dx - 1, y + dy - 1);
                    }
                }
                if v > star.2 {
                    star = (x, y, v);
                }
            }
        }
        let (sx, sy) = (star.0 as f64, star.1 as f64);
        let crop = p.crop_around(sx, sy, 200);
        let (cx, cy) = p.to_camera(sx, sy);
        let centre = crop.from_camera(cx, cy);
        bahtinov::analyse(&crop, centre, &bahtinov::BahtinovOptions::default())
    };
    let a = err(best + 60);
    let b = err(best - 60);
    let z = err(best);
    assert_ne!(
        a.quality,
        bahtinov::BahtinovQuality::NotFound,
        "{}",
        a.message
    );
    assert_ne!(
        b.quality,
        bahtinov::BahtinovQuality::NotFound,
        "{}",
        b.message
    );
    // dezelfde streep als referentie voor het teken
    let (ea, eb, ez) = (
        a.error_px.unwrap(),
        b.error_px.unwrap(),
        z.error_px.unwrap(),
    );
    let na = a.normal.unwrap();
    let nb = b.normal.unwrap();
    let eb = if na.0 * nb.0 + na.1 * nb.1 < 0.0 {
        -eb
    } else {
        eb
    };
    assert!(ea * eb < 0.0, "tekenwissel: {ea} {eb}");
    assert!(ez.abs() < 0.3 * ea.abs().min(eb.abs()), "{ez} {ea} {eb}");
    // grootte volgens de formule: 60 µm (1 µm per stap) → pixels
    let expect_px = 60.0 * (APERTURE / FOCAL) * 2.0 / (3.0 * std::f64::consts::PI)
        * (2.0 + 20f64.to_radians().tan())
        / 6.0;
    for e in [ea, eb] {
        assert!(
            (e.abs() / expect_px - 1.0).abs() < 0.3,
            "{e} px tegen {expect_px:.2} px verwacht"
        );
    }
}
