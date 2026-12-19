//! Van begin tot eind met de simulator: de montering wijst ernaast (indexfout), centreren
//! brengt het doel binnen de tolerantie; sync-bewaking, afbreken, PHD2 eerst stoppen.
//!
//! De wereld en de hub lopen op een klok die op een vast tijdstip begint
//! ([`SimClock::running_from`]): de doelen staan op een vaste uurhoek, dus zo is het elke keer
//! (bijna) hetzelfde stuk hemel, hoe laat de test ook draait.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeZone, Utc};
use nachtwacht_core::ephem;
use nachtwacht_devices::manager::{CancelToken, DeviceHub, HubOptions};
use nachtwacht_devices::phd2::fake::{FakePhd2, FakeState};
use nachtwacht_devices::phd2::{AppState, Guider, GuidingSettings, Phd2Client, Phd2Options};
use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimMount, World};
use nachtwacht_devices::{DeviceKind, PierSide};
use nachtwacht_solve::centre::offset_aim;
use nachtwacht_solve::coords::{jnow_to_j2000, separation_deg};
use nachtwacht_solve::{
    centre_on_target_and_wait, check_sync, CentreMethod, CentreOptions, CentreOutcome, OpticsHint,
    SimCatalog, SolveService, SolveSettings, StepKind, SyncRefusal,
};

/// Begin van de klok van de simulator: een winteravond in Amsterdam.
fn start_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()
}

/// Kleine 6D-achtige camera: hetzelfde veld (2,8° × 1,87°) met een kwart van de pixels per
/// as, zodat tekenen en oplossen in een debugbouw snel gaan (7,38″/px). De sterren zijn
/// daardoor ongeveer één (superpixel) groot: onderbemonsterd.
fn world(err: (f64, f64)) -> World {
    world_from(start_time(), err)
}

fn world_from(start: DateTime<Utc>, err: (f64, f64)) -> World {
    World::new(SimConfig {
        clock: SimClock::running_from(start),
        sensor_width: 1368,
        sensor_height: 912,
        pixel_um: 26.16,
        pointing_error_arcmin: err,
        time_scale: 60.0,
        seed: 7,
        ..SimConfig::default()
    })
}

fn optics() -> OpticsHint {
    OpticsHint {
        focal_mm: 731.0,
        pixel_um: 26.16,
    }
}

fn rig(w: &World) -> DeviceHub {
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
    let t = Duration::from_secs(10);
    hub.connect_and_wait(DeviceKind::Mount, t).unwrap();
    hub.connect_and_wait(DeviceKind::Camera, t).unwrap();
    hub.unpark();
    hub.wait_idle(DeviceKind::Mount, t, &CancelToken::new())
        .unwrap();
    hub.set_tracking(true);
    hub.wait_idle(DeviceKind::Mount, t, &CancelToken::new())
        .unwrap();
    // eerste status van de camera afwachten
    let end = Instant::now() + t;
    while hub.snapshot().camera.and_then(|c| c.caps).is_none() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    hub
}

/// J2000-positie (graden) die nu (op de klok van de wereld) op uurhoek `ha_h` staat.
fn j2000_at(w: &World, ha_h: f64, dec: f64) -> (f64, f64) {
    let now = w.now();
    let lst = ephem::last_deg(now, w.config().lon_deg);
    jnow_to_j2000((lst - ha_h * 15.0).rem_euclid(360.0), dec, now)
}

fn settings(method: CentreMethod) -> SolveSettings {
    SolveSettings {
        settle_s: 0.0,
        exposure_s: 4.0,
        centre_tolerance_arcsec: 30.0,
        centre_attempts: 5,
        centre_method: method,
        timeout_s: 30.0,
        ..SolveSettings::default()
    }
}

fn true_error_arcsec(w: &World, target: (f64, f64)) -> f64 {
    let tp = w.true_pointing();
    separation_deg(tp.ra2000_deg, tp.dec2000_deg, target.0, target.1) * 3600.0
}

fn centre(method: CentreMethod) -> (World, DeviceHub, nachtwacht_solve::CentreReport) {
    let w = world((25.0, -15.0));
    let hub = rig(&w);
    let service = SolveService::new(Arc::new(SimCatalog));
    let target = j2000_at(&w, 1.0, 40.0);
    let opts = CentreOptions::new(settings(method), optics());
    let r = centre_on_target_and_wait(&hub, &service, target, &opts, &CancelToken::new());
    (w, hub, r)
}

#[test]
fn centring_with_sync_converges_within_tolerance() {
    let (w, hub, r) = centre(CentreMethod::Sync);
    for s in &r.steps {
        eprintln!("{} {:?} {}", s.attempt, s.kind, s.text);
    }
    assert_eq!(r.outcome, CentreOutcome::Centred, "{}", r.summary());
    // eerste poging zat er ≈ 29′ naast, daarna sync en binnen de tolerantie
    assert!(
        r.attempts.len() >= 2 && r.attempts.len() <= 3,
        "{}",
        r.attempts.len()
    );
    assert!(r.attempts[0].offset.separation_arcsec > 600.0);
    assert_eq!(r.attempts[0].corrected, Some(CentreMethod::Sync));
    assert!(r.final_error_arcsec().unwrap() <= 30.0);
    assert!(
        true_error_arcsec(&w, r.target) <= 30.0,
        "{}″",
        true_error_arcsec(&w, r.target)
    );
    assert!(r.steps.iter().any(|s| s.kind == StepKind::Sync));
    assert_eq!(r.steps.last().unwrap().kind, StepKind::Done);
    assert!(!r.guiding_stopped);
    // na de sync denkt de montering te staan waar hij werkelijk staat
    let (mra, mdec) = hub.snapshot().mount_j2000.unwrap();
    let tp = w.true_pointing();
    assert!(separation_deg(mra * 15.0, mdec, tp.ra2000_deg, tp.dec2000_deg) * 3600.0 < 30.0);
    // het logboek van de hub heeft de stappen
    assert!(hub
        .events_since(0)
        .iter()
        .any(|e| e.text.starts_with("Centreren:")));
}

#[test]
fn centring_with_offset_converges_without_syncing() {
    let (w, hub, r) = centre(CentreMethod::Offset);
    assert_eq!(r.outcome, CentreOutcome::Centred, "{}", r.summary());
    assert!(r.attempts.len() <= 3, "{}", r.attempts.len());
    assert!(true_error_arcsec(&w, r.target) <= 30.0);
    assert!(!r.steps.iter().any(|s| s.kind == StepKind::Sync));
    // geen sync: de montering meldt nog steeds een positie ≈ 29′ naast de werkelijke
    let (mra, mdec) = hub.snapshot().mount_j2000.unwrap();
    let tp = w.true_pointing();
    let d = separation_deg(mra * 15.0, mdec, tp.ra2000_deg, tp.dec2000_deg) * 60.0;
    assert!(d > 10.0, "{d}′");
}

#[test]
fn offset_aim_wraps_ra_and_stays_off_the_pole() {
    let a = offset_aim((359.9, 10.0), (359.8, 10.1), (0.1, 10.0));
    assert!(
        (a.0 - 0.2).abs() < 1e-9 && (a.1 - 9.9).abs() < 1e-9,
        "{a:?}"
    );
    let b = offset_aim((10.0, 89.9), (10.0, 89.7), (10.0, 89.95));
    assert!(b.1 < 90.0);
}

#[test]
fn sync_guard_refuses_far_offsets_guiding_and_moved_mount() {
    let w = world((25.0, -15.0));
    let hub = rig(&w);
    let target = j2000_at(&w, 1.5, 35.0);
    hub.slew_and_wait(
        target.0 / 15.0,
        target.1,
        Duration::from_secs(60),
        &CancelToken::new(),
    )
    .unwrap();
    let service = SolveService::new(Arc::new(SimCatalog));
    let f = hub
        .expose_and_wait(
            nachtwacht_devices::Exposure {
                seconds: 4.0,
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    let s = settings(CentreMethod::Sync);
    let rec = service
        .solve_current(
            &hub,
            &f,
            &optics(),
            &s,
            &s.solve_options(&CancelToken::new(), None),
        )
        .unwrap();
    // de oplossing ligt ≈ 29′ van de montering
    let off = rec.mount_offset.unwrap();
    assert!(off.separation_arcsec > 1200.0 && off.separation_arcsec < 2400.0);
    assert!(service.last().is_some() && service.history().len() == 1);
    assert!(rec.matched_overlay() >= 10, "{}", rec.matched_overlay());
    // gemeten brandpuntsafstand ≈ 731 mm
    assert!(rec.focal_mismatch().unwrap().abs() < 0.01);
    let snap = hub.snapshot();
    assert!(check_sync(&snap, &rec, 5.0, false).is_ok());
    assert_eq!(
        check_sync(&snap, &rec, 5.0, true).unwrap_err(),
        SyncRefusal::Guiding
    );
    let e = check_sync(&snap, &rec, 0.2, false).unwrap_err();
    assert!(
        matches!(e, SyncRefusal::TooFar { .. }) && e.confirmable(),
        "{e:?}"
    );
    // te ver: weigeren, met bevestiging toch
    assert!(nachtwacht_solve::sync_to(&hub, &rec, 0.2, false, false).is_err());
    assert!(nachtwacht_solve::sync_to(&hub, &rec, 0.2, false, true).is_ok());
    // tijdens het geleiden nooit, ook niet met bevestiging
    assert!(nachtwacht_solve::sync_to(&hub, &rec, 5.0, true, true).is_err());
    // de montering bewogen sinds de opname: weigeren
    let other = j2000_at(&w, 1.0, 50.0);
    hub.slew_and_wait(
        other.0 / 15.0,
        other.1,
        Duration::from_secs(60),
        &CancelToken::new(),
    )
    .unwrap();
    let e = check_sync(&hub.snapshot(), &rec, 90.0, false).unwrap_err();
    assert!(matches!(e, SyncRefusal::MovedSinceExposure { .. }), "{e:?}");
    // tijdens richten: weigeren
    hub.slew_to_j2000(target.0 / 15.0, target.1);
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let snap = hub.snapshot();
        if snap
            .mount
            .as_ref()
            .unwrap()
            .status
            .as_ref()
            .unwrap()
            .slewing
        {
            assert_eq!(
                check_sync(&snap, &rec, 90.0, false).unwrap_err(),
                SyncRefusal::Slewing
            );
            break;
        }
        assert!(Instant::now() < end, "richten niet gezien");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn cancelling_stops_the_centring() {
    let w = world((25.0, -15.0));
    w.set_time_scale(1.0); // richten duurt nu echt even
    let hub = Arc::new(rig(&w));
    let service = Arc::new(SolveService::new(Arc::new(SimCatalog)));
    let cancel = CancelToken::new();
    let target = j2000_at(&w, -2.0, 20.0);
    let steps = Arc::new(Mutex::new(Vec::new()));
    let mut opts = CentreOptions::new(settings(CentreMethod::Sync), optics());
    let s2 = steps.clone();
    opts.on_step = Some(Arc::new(move |s| s2.lock().unwrap().push(s.kind)));
    let (h2, sv2, c2) = (hub.clone(), service.clone(), cancel.clone());
    let t = std::thread::spawn(move || centre_on_target_and_wait(&h2, &sv2, target, &opts, &c2));
    std::thread::sleep(Duration::from_millis(400));
    cancel.cancel();
    let r = t.join().unwrap();
    assert_eq!(r.outcome, CentreOutcome::Cancelled);
    assert!(r.attempts.is_empty());
    assert_eq!(steps.lock().unwrap().first(), Some(&StepKind::Slew));
    // de montering is gestopt
    hub.wait_idle(
        DeviceKind::Mount,
        Duration::from_secs(5),
        &CancelToken::new(),
    )
    .unwrap();
    assert!(!hub.snapshot().mount.unwrap().status.unwrap().slewing);
}

#[test]
fn refuses_targets_below_the_limit_and_reports_clouds() {
    let w = world((5.0, 5.0));
    let hub = rig(&w);
    let service = SolveService::new(Arc::new(SimCatalog));
    let opts = CentreOptions::new(settings(CentreMethod::Sync), optics());
    // onder de horizon
    let low = j2000_at(&w, 6.0, -60.0);
    let r = centre_on_target_and_wait(&hub, &service, low, &opts, &CancelToken::new());
    match &r.outcome {
        CentreOutcome::Failed(t) => assert!(t.contains("geweigerd"), "{t}"),
        o => panic!("{o:?}"),
    }
    // bewolkt: alleen hete pixels, geen oplossing (zonder blind zoeken: snel)
    w.set_clouds(1.0);
    let mut opts = opts.clone();
    opts.settings.blind_fallback = false;
    let r = centre_on_target_and_wait(
        &hub,
        &service,
        j2000_at(&w, 1.0, 40.0),
        &opts,
        &CancelToken::new(),
    );
    match &r.outcome {
        CentreOutcome::Failed(t) => assert!(t.contains("sterren") || t.contains("solve"), "{t}"),
        o => panic!("{o:?}"),
    }
    assert_eq!(r.attempts.len(), 0);
    assert_eq!(r.steps.last().unwrap().kind, StepKind::Failed);
}

#[test]
fn guiding_is_stopped_first_and_reported() {
    let mut st = FakeState::default();
    st.time_scale = 250.0;
    st.app = AppState::Guiding;
    let fake = FakePhd2::start_on(0, st).unwrap();
    let client = Arc::new(Phd2Client::connect(Phd2Options {
        host: "127.0.0.1".into(),
        port: fake.port(),
        call_timeout: Duration::from_secs(3),
        reconnect_min: Duration::from_millis(20),
        reconnect_max: Duration::from_millis(80),
        poll_interval: Duration::from_millis(100),
        ..Default::default()
    }));
    let guider = Guider::new(client.clone(), GuidingSettings::default());
    let end = Instant::now() + Duration::from_secs(5);
    while !(client.status().connected() && client.status().state == AppState::Guiding) {
        assert!(Instant::now() < end, "PHD2 niet verbonden");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(nachtwacht_solve::centre::guider_active(&guider));
    let w = world((10.0, 5.0));
    let hub = rig(&w);
    let service = SolveService::new(Arc::new(SimCatalog));
    let mut opts = CentreOptions::new(settings(CentreMethod::Sync), optics());
    opts.guider = Some(guider.clone());
    let r = centre_on_target_and_wait(
        &hub,
        &service,
        j2000_at(&w, 1.0, 45.0),
        &opts,
        &CancelToken::new(),
    );
    assert!(r.ok(), "{}", r.summary());
    assert!(r.guiding_stopped);
    assert_eq!(r.steps[0].kind, StepKind::GuidingStopped);
    assert!(fake.calls().iter().any(|c| c == "stop_capture"));
    assert!(!nachtwacht_solve::centre::guider_active(&guider));
    guider.close();
}

/// Regressietest: veel velden, aan beide kanten van de meridiaan (het beeld staat dan 180°
/// gedraaid) en op verschillende declinaties, langs dezelfde weg als de app: hub,
/// simulatorcamera, `SolveService::solve_current` met de positie van de montering (die er
/// ≈ 29′ naast zit) als hint. Elk veld moet snel en goed oplossen. Ooit liep hier ≈ 5 % van de
/// velden vast tot de tijdslimiet: de sterren van deze camera zijn ongeveer één pixel groot en
/// het sterren zoeken gooide twee derde ervan weg als "hete pixel" (zie `prepare.rs`).
#[test]
fn every_simulated_field_solves_quickly() {
    let service = SolveService::new(Arc::new(SimCatalog));
    let s = SolveSettings {
        timeout_s: 10.0,
        ..settings(CentreMethod::Sync)
    };
    let (mut n, mut fails, mut sides) = (0, Vec::new(), Vec::new());
    let mut slowest = Duration::ZERO;
    // een winter- en een zomeravond: rechte klimming ≈ 3–9 h en ≈ 15–21 h
    for start in [
        start_time(),
        Utc.with_ymd_and_hms(2026, 7, 15, 22, 0, 0).unwrap(),
    ] {
        let w = world_from(start, (25.0, -15.0));
        // richten en belichten gaan 600 keer zo snel (de hemel draait gewoon met de klok mee)
        w.set_time_scale(600.0);
        let hub = rig(&w);
        for dec in [-10.0, 20.0, 40.0, 65.0] {
            for ha in [-2.6, -1.4, -0.4, 0.4, 1.4, 2.6] {
                let target = j2000_at(&w, ha, dec);
                hub.slew_and_wait(
                    target.0 / 15.0,
                    target.1,
                    Duration::from_secs(60),
                    &CancelToken::new(),
                )
                .unwrap();
                let f = hub
                    .expose_and_wait(
                        nachtwacht_devices::Exposure {
                            seconds: 4.0,
                            ..Default::default()
                        },
                        &CancelToken::new(),
                    )
                    .unwrap();
                let tp = w.true_pointing();
                if !sides.contains(&tp.pier_side) {
                    sides.push(tp.pier_side);
                }
                n += 1;
                let what = format!("{start} uurhoek {ha} h, dec {dec}°");
                let t0 = Instant::now();
                match service.solve_current(
                    &hub,
                    &f,
                    &optics(),
                    &s,
                    &s.solve_options(&CancelToken::new(), None),
                ) {
                    Ok(rec) => {
                        let dt = t0.elapsed();
                        slowest = slowest.max(dt);
                        let sol = &rec.solution;
                        let err =
                            separation_deg(sol.ra_deg, sol.dec_deg, tp.ra2000_deg, tp.dec2000_deg)
                                * 3600.0;
                        // in het vak rond de hint gevonden, niet na lang zoeken, en met de
                        // meeste sterren (≥ 175 van de ≈ 300; toen twee derde wegviel 25 tot 60)
                        if err > 15.0 || sol.patches > 2 || sol.matched < 100 || dt.as_secs() >= 5 {
                            fails.push(format!(
                                "{what}: fout {err:.1}″, vak {}, {} sterren, {dt:.2?}",
                                sol.patches, sol.matched
                            ));
                        }
                    }
                    Err(e) => fails.push(format!("{what}: {e:?} na {:.2?}", t0.elapsed())),
                }
            }
        }
    }
    eprintln!("{n} velden, langzaamst {slowest:.2?}");
    assert!(
        fails.is_empty(),
        "{} van {n}:\n{}",
        fails.len(),
        fails.join("\n")
    );
    assert!(sides.contains(&PierSide::East) && sides.contains(&PierSide::West));
}
