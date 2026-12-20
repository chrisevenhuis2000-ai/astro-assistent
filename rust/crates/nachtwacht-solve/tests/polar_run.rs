//! Pooluitlijning van begin tot eind met de simulator: een montering met een bekende poolfout,
//! drie punten meten, de fout terugvinden, "aan de knoppen draaien" (de fout in de simulator
//! veranderen) en zien dat het bijstellen dat volgt. Ook: wolken, afbreken, geparkeerd, te laag,
//! met de hand draaien en het plannen van de punten.
//!
//! De wereld en de hub lopen op een klok die op een vast tijdstip begint
//! ([`SimClock::running_from`]), dus het is altijd hetzelfde stuk hemel. Er wordt nergens op
//! een vaste tijd gewacht: de tests kijken naar de toestand van de run (met ruime grenzen).

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone, Utc};
use nachtwacht_core::ephem;
use nachtwacht_devices::manager::{CancelToken, DeviceHub, HubOptions, SafetyLimits};
use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimMount, World};
use nachtwacht_devices::DeviceKind;
use nachtwacht_solve::polar::{
    plan_points, Phase, PolarOptions, PolarRun, PolarSite, PolarSnapshot, Purpose, RaDirection,
    StartPoint,
};
use nachtwacht_solve::{OpticsHint, SimCatalog, SolveService, SolveSettings};

fn start_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()
}

/// Kleine camera met hetzelfde veld als de 6D op 731 mm (zie centre.rs).
fn world(polar: (f64, f64), refraction: bool) -> World {
    World::new(SimConfig {
        clock: SimClock::running_from(start_time()),
        sensor_width: 1368,
        sensor_height: 912,
        pixel_um: 26.16,
        time_scale: 60.0,
        seed: 7,
        polar_error_arcmin: polar,
        refraction,
        ..SimConfig::default()
    })
}

fn rig(w: &World, tracking: bool) -> Arc<DeviceHub> {
    let hub = DeviceHub::with_options(HubOptions {
        poll_idle: Duration::from_millis(30),
        poll_busy: Duration::from_millis(15),
        poll_exposing: Duration::from_millis(10),
        clock: {
            let w = w.clone();
            Arc::new(move || w.now())
        },
        ..HubOptions::default()
    });
    hub.attach_mount(Box::new(SimMount::new(w.clone())));
    hub.attach_camera(Box::new(SimCamera::new(w.clone())));
    let t = Duration::from_secs(20);
    hub.connect_and_wait(DeviceKind::Mount, t).unwrap();
    hub.connect_and_wait(DeviceKind::Camera, t).unwrap();
    hub.unpark();
    hub.wait_idle(DeviceKind::Mount, t, &CancelToken::new())
        .unwrap();
    hub.set_tracking(tracking);
    hub.wait_idle(DeviceKind::Mount, t, &CancelToken::new())
        .unwrap();
    let end = Instant::now() + t;
    while hub.snapshot().camera.and_then(|c| c.caps).is_none()
        || hub.snapshot().mount.and_then(|m| m.status).is_none()
    {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    Arc::new(hub)
}

fn options(w: &World, refraction: bool) -> PolarOptions {
    let c = w.config();
    PolarOptions {
        site: PolarSite {
            lat_deg: c.lat_deg,
            lon_deg: c.lon_deg,
            refraction: refraction.then_some(ephem::REFRACTION_STANDARD),
        },
        start: StartPoint::HaDec {
            ha_h: -1.5,
            dec_deg: 20.0,
        },
        settle_s: 0.0,
        exposure_s: 4.0,
        optics: OpticsHint {
            focal_mm: 731.0,
            pixel_um: 26.16,
        },
        solve: SolveSettings {
            settle_s: 0.0,
            timeout_s: 60.0,
            ..SolveSettings::default()
        },
        ..PolarOptions::default()
    }
}

fn service() -> Arc<SolveService> {
    Arc::new(SolveService::new(Arc::new(SimCatalog)))
}

/// Wacht tot `f` waar is (ruime grens: onder zware belasting gaat alles trager).
fn wait_for(run: &PolarRun, what: &str, f: impl Fn(&PolarSnapshot) -> bool) -> PolarSnapshot {
    let end = Instant::now() + Duration::from_secs(240);
    loop {
        let s = run.snapshot();
        if f(&s) {
            return s;
        }
        assert!(
            !s.phase.finished(),
            "{what}: de run stopte al ({:?}); log: {:#?}",
            s.phase,
            s.log
        );
        assert!(Instant::now() < end, "{what}: duurt te lang; {s:#?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn finished(run: &PolarRun) -> PolarSnapshot {
    assert!(run.wait(Duration::from_secs(240)), "{:#?}", run.snapshot());
    run.snapshot()
}

fn tracking(hub: &DeviceHub) -> bool {
    hub.snapshot()
        .mount
        .and_then(|m| m.status)
        .is_some_and(|s| s.tracking)
}

/// De fout zoals de simulator hem heeft, gezien vanaf de (door refractie verhoogde) pool:
/// (hoogte, oost aan de hemel) in boogminuten.
fn expected(w: &World, refraction: bool) -> (f64, f64) {
    let (alt, east) = w.polar_error_arcmin();
    let lat = w.config().lat_deg;
    let lift = if refraction {
        let site = PolarSite {
            lat_deg: lat,
            lon_deg: 0.0,
            refraction: Some(ephem::REFRACTION_STANDARD),
        };
        let p = site.target_pole();
        (p[2].asin().to_degrees() - lat.abs()) * 60.0
    } else {
        0.0
    };
    (alt - lift, east * (lat.abs().to_radians()).cos())
}

#[test]
fn measures_the_error_and_follows_the_knobs() {
    let w = world((40.0, -30.0), true);
    let hub = rig(&w, true);
    let t = Instant::now();
    let run = PolarRun::start(hub.clone(), service(), options(&w, true));
    let s = wait_for(&run, "eerste opname bijstellen", |s| s.live_frames >= 1);
    println!("meten: {:?}", t.elapsed());
    let m = s.measured.expect("gemeten");
    let (ea, ee) = expected(&w, true);
    println!("gemeten {m:?}, verwacht {ea:.2} {ee:.2}");
    println!("fit {:?}", s.fit);
    assert!(
        (m.alt_arcmin - ea).abs() < 1.0 && (m.east_arcmin - ee).abs() < 1.0,
        "{m:?} vs ({ea}, {ee})"
    );
    assert_eq!(s.direction, Some(RaDirection::East));
    assert!(s.points.iter().all(|p| p.solved.is_some()));
    // de as staat te hoog en (aan de hemel) te ver naar het westen = links: omlaag en naar
    // rechts draaien
    assert_eq!(m.alt_turn(), nachtwacht_solve::polar::Turn::Down);
    assert_eq!(m.az_turn(), nachtwacht_solve::polar::Turn::Right);
    // zonder draaien blijft de fout gelijk
    let c = s.current.expect("nu");
    assert!(
        (c.total_arcmin - m.total_arcmin).abs() < 1.0,
        "{c:?} vs {m:?}"
    );
    // aan de knoppen draaien: eerst een stuk, dan bijna goed
    for (alt, east) in [(15.0, -10.0), (0.4, 0.3)] {
        w.set_polar_error_arcmin(alt, east);
        let n = run.snapshot().live_frames;
        // de opname die liep kan nog van voor het draaien zijn: twee verder kijken
        let t = Instant::now();
        let s = wait_for(&run, "na draaien", |s| s.live_frames >= n + 2);
        println!("twee opnames: {:?}", t.elapsed());
        let c = s.current.unwrap();
        let (ea, ee) = expected(&w, true);
        println!("na draaien naar {alt}/{east}: {c:?}");
        assert!(
            (c.alt_arcmin - ea).abs() < 1.0 && (c.east_arcmin - ee).abs() < 1.0,
            "{c:?} vs ({ea}, {ee})"
        );
        assert!(!s.trail.is_empty());
    }
    let s = run.snapshot();
    assert!(s.current.unwrap().within(1.5), "{:?}", s.current);
    run.finish();
    let s = finished(&run);
    assert_eq!(s.phase, Phase::Done, "{:#?}", s.log);
    let e = s.entry.expect("historie");
    assert!(e.before_total_arcmin > 20.0);
    assert!(e.after_total_arcmin.unwrap() < 1.5);
    assert!(tracking(&hub));
}

#[test]
fn verify_measures_without_adjusting_and_southern_mount_not_needed() {
    // zonder refractie, een kleine fout, alleen controleren
    let w = world((-3.0, 4.0), false);
    let hub = rig(&w, true);
    let mut o = options(&w, false);
    o.purpose = Purpose::Verify;
    o.direction = RaDirection::West;
    o.start = StartPoint::HaDec {
        ha_h: 0.6,
        dec_deg: 35.0,
    };
    let run = PolarRun::start(hub.clone(), service(), o);
    let s = finished(&run);
    assert_eq!(s.phase, Phase::Done, "{:#?}", s.log);
    assert_eq!(s.direction, Some(RaDirection::West));
    assert_eq!(s.live_frames, 0);
    let m = s.measured.unwrap();
    let (ea, ee) = expected(&w, false);
    assert!(
        (m.alt_arcmin - ea).abs() < 1.0 && (m.east_arcmin - ee).abs() < 1.0,
        "{m:?} vs ({ea}, {ee})"
    );
    assert_eq!(s.entry.unwrap().purpose, "controle");
}

#[test]
fn pause_after_measuring_waits_for_the_user() {
    let w = world((10.0, 5.0), false);
    let hub = rig(&w, true);
    let mut o = options(&w, false);
    o.pause_after_measure = true;
    o.max_live_frames = Some(1);
    let run = PolarRun::start(hub.clone(), service(), o);
    let s = wait_for(&run, "gemeten", |s| s.phase == Phase::Measured);
    assert!(s.measured.is_some() && s.live_frames == 0);
    // blijft wachten
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(run.snapshot().phase, Phase::Measured);
    run.adjust();
    let s = finished(&run);
    assert_eq!(s.phase, Phase::Done, "{:#?}", s.log);
    assert_eq!(s.live_frames, 1);
}

#[test]
fn clouds_make_it_fail_cleanly_and_tracking_is_restored() {
    let w = world((20.0, 20.0), false);
    let hub = rig(&w, false);
    w.set_clouds(1.0);
    let mut o = options(&w, false);
    o.attempts = 2;
    let run = PolarRun::start(hub.clone(), service(), o);
    let s = finished(&run);
    match &s.phase {
        Phase::Failed(e) => assert!(e.contains("Te weinig punten"), "{e}"),
        p => panic!("{p:?}"),
    }
    assert!(s.points.iter().all(|p| p.solved.is_none()));
    assert!(s.points.iter().filter(|p| p.failed).count() >= 3);
    // het volgen stond uit en staat weer uit
    assert!(!tracking(&hub));
}

#[test]
fn cancel_stops_everything() {
    let w = world((20.0, 20.0), false);
    let hub = rig(&w, false);
    let run = PolarRun::start(hub.clone(), service(), options(&w, false));
    wait_for(&run, "eerste punt", |s| {
        s.points.first().is_some_and(|p| p.solved.is_some())
    });
    run.cancel();
    let s = finished(&run);
    assert_eq!(s.phase, Phase::Cancelled);
    assert!(s.prompt.is_none());
    hub.wait_idle(
        DeviceKind::Mount,
        Duration::from_secs(20),
        &CancelToken::new(),
    )
    .unwrap();
    let m = hub.snapshot().mount.unwrap().status.unwrap();
    assert!(!m.slewing);
    assert!(!m.tracking, "volgen stond uit en hoort weer uit");
}

#[test]
fn refuses_parked_mount_and_points_below_the_horizon() {
    let w = world((0.0, 0.0), false);
    let hub = rig(&w, true);
    // te laag: declinatie −30° ver in het oosten
    let mut o = options(&w, false);
    o.start = StartPoint::HaDec {
        ha_h: -4.0,
        dec_deg: -30.0,
    };
    o.direction = RaDirection::East;
    let before = hub.snapshot().mount.unwrap().status.unwrap();
    let s = finished(&PolarRun::start(hub.clone(), service(), o));
    match &s.phase {
        Phase::Failed(e) => assert!(e.contains("te laag"), "{e}"),
        p => panic!("{p:?}"),
    }
    // er is niet bewogen
    let after = hub.snapshot().mount.unwrap().status.unwrap();
    assert!((after.dec_deg - before.dec_deg).abs() < 0.01);
    hub.park();
    hub.wait_idle(
        DeviceKind::Mount,
        Duration::from_secs(60),
        &CancelToken::new(),
    )
    .unwrap();
    let s = finished(&PolarRun::start(hub.clone(), service(), options(&w, false)));
    match &s.phase {
        Phase::Failed(e) => assert!(e.contains("geparkeerd"), "{e}"),
        p => panic!("{p:?}"),
    }
}

/// Met de hand draaien: Nightgazer vraagt erom; de test "draait" door de montering te laten
/// richten en antwoordt dan.
#[test]
fn manual_ra_moves_are_asked_for() {
    let w = world((25.0, -15.0), false);
    let hub = rig(&w, true);
    // beginpunt met de hand instellen
    let lst = ephem::last_deg(w.now(), w.config().lon_deg) / 15.0;
    hub.slew_to_native((lst + 1.5).rem_euclid(24.0), 20.0);
    hub.wait_idle(
        DeviceKind::Mount,
        Duration::from_secs(60),
        &CancelToken::new(),
    )
    .unwrap();
    let mut o = options(&w, false);
    o.manual = true;
    o.start = StartPoint::Current;
    o.live = false;
    let run = PolarRun::start(hub.clone(), service(), o);
    for k in 1..3 {
        let s = wait_for(&run, "vraag", |s| s.prompt.is_some());
        assert_eq!(s.phase, Phase::WaitingForUser);
        let st = hub.snapshot().mount.unwrap().status.unwrap();
        // naar het oosten (de uurhoek neemt af, RA neemt toe)
        hub.slew_to_native((st.ra_h + 1.0).rem_euclid(24.0), st.dec_deg);
        hub.wait_idle(
            DeviceKind::Mount,
            Duration::from_secs(60),
            &CancelToken::new(),
        )
        .unwrap();
        run.answer(true);
        wait_for(&run, "volgende punt", |s| {
            s.points.get(k).is_some_and(|p| p.solved.is_some())
        });
    }
    let s = finished(&run);
    assert_eq!(s.phase, Phase::Done, "{:#?}", s.log);
    let m = s.measured.unwrap();
    let (ea, ee) = expected(&w, false);
    assert!(
        (m.alt_arcmin - ea).abs() < 1.0 && (m.east_arcmin - ee).abs() < 1.0,
        "{m:?} vs ({ea}, {ee})"
    );
}

fn limits() -> SafetyLimits {
    SafetyLimits {
        min_altitude_deg: 10.0,
        horizon: vec![],
        lat_deg: 52.37,
        lon_deg: 4.90,
    }
}

#[test]
fn planning_picks_a_safe_direction() {
    let now = start_time();
    // ten oosten van de meridiaan: eerst verder naar het oosten
    let (p, d) = plan_points(
        &limits(),
        4.9,
        -20.0,
        20.0,
        15.0,
        RaDirection::Auto,
        now,
        30.0,
        1.0,
    )
    .unwrap();
    assert_eq!(d, RaDirection::East);
    assert_eq!(p.len(), 3);
    assert!(p[2].ha_deg < p[0].ha_deg - 29.0);
    // ten westen: naar het westen
    let (_, d) = plan_points(
        &limits(),
        4.9,
        20.0,
        20.0,
        15.0,
        RaDirection::Auto,
        now,
        30.0,
        1.0,
    )
    .unwrap();
    assert_eq!(d, RaDirection::West);
    // een hoge muur in het westen (balkon): dan de andere kant op
    let mut wall = limits();
    wall.horizon = vec![[220.0, 0.0], [226.0, 80.0], [350.0, 80.0], [355.0, 0.0]];
    let (p, d) = plan_points(
        &wall,
        4.9,
        35.0,
        0.0,
        10.0,
        RaDirection::Auto,
        now,
        30.0,
        1.0,
    )
    .unwrap();
    assert_eq!(d, RaDirection::East);
    assert!(p.iter().all(|x| x.ha_deg > 0.0));
    // over de meridiaan: geweigerd
    let e = plan_points(
        &limits(),
        4.9,
        10.0,
        20.0,
        15.0,
        RaDirection::East,
        now,
        30.0,
        1.0,
    )
    .unwrap_err();
    assert!(e.contains("meridiaan"), "{e}");
    // bij de pool: geweigerd
    assert!(plan_points(
        &limits(),
        4.9,
        -20.0,
        85.0,
        15.0,
        RaDirection::Auto,
        now,
        30.0,
        1.0
    )
    .is_err());
    // onzinnige stap
    assert!(plan_points(
        &limits(),
        4.9,
        -20.0,
        20.0,
        60.0,
        RaDirection::Auto,
        now,
        30.0,
        1.0
    )
    .is_err());
}
