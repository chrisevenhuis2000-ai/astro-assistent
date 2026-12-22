use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;

use super::fake::{FakePhd2, FakeState};
use super::protocol::*;
use super::status::*;
use super::*;
use crate::manager::CancelToken;
use crate::DeviceError;

// ───────────────────────────── protocol ─────────────────────────────

#[test]
fn guide_step_from_the_wiki_example_is_read() {
    let line = r#"{"Event":"GuideStep","Timestamp":1372082721.341,"Host":"AGALASSO","Inst":1,"Frame":1,"Time":1.0,"Mount":"On Camera","dx":0.123,"dy":-0.456,"RADistanceRaw":0.4,"DECDistanceRaw":-0.25,"RADistanceGuide":0.3,"DECDistanceGuide":0.0,"RADuration":120,"RADirection":"East","StarMass":46512,"SNR":31.27,"HFD":2.31,"AvgDist":0.48}"#;
    let Incoming::Event(m) = parse_line(line) else {
        panic!("geen gebeurtenis")
    };
    assert_eq!(m.host, "AGALASSO");
    assert_eq!(m.inst, 1);
    assert!((m.timestamp - 1372082721.341).abs() < 1e-6);
    let Phd2Event::GuideStep(g) = &m.event else {
        panic!("{:?}", m.event)
    };
    assert_eq!(g.frame, 1);
    assert_eq!(g.ra_raw, 0.4);
    assert_eq!(g.dec_raw, -0.25);
    assert_eq!(g.ra_direction.as_deref(), Some("East"));
    assert_eq!(g.dec_direction, None);
    assert_eq!(g.hfd, 2.31);
    // een puls naar het oosten telt negatief
    let s = GuideSample::from_event(m.timestamp, g, false);
    assert_eq!(s.ra_pulse_ms, -120.0);
    assert_eq!(s.dec_pulse_ms, 0.0);
}

#[test]
fn events_survive_a_round_trip_through_the_wire_format() {
    let evs = vec![
        Phd2Event::Version {
            phd_version: "2.6.13".into(),
            phd_subver: "dev1".into(),
            msg_version: 1,
            overlap_support: true,
        },
        Phd2Event::AppState(AppState::LostLock),
        Phd2Event::SettleBegin,
        Phd2Event::Settling {
            distance: 2.5,
            time: 1.0,
            settle_time: 10.0,
            star_locked: true,
        },
        Phd2Event::SettleDone(SettleDoneEvent {
            status: 1,
            error: Some("timed-out".into()),
            total_frames: 12,
            dropped_frames: 2,
        }),
        Phd2Event::SettleDone(SettleDoneEvent {
            status: 0,
            error: None,
            total_frames: 5,
            dropped_frames: 0,
        }),
        Phd2Event::StarLost(StarLostEvent {
            frame: 9,
            time: 18.0,
            star_mass: 0.0,
            snr: 0.0,
            avg_dist: 0.3,
            error_code: 2,
            status: "No star found".into(),
        }),
        Phd2Event::StarSelected { x: 1.5, y: 2.5 },
        Phd2Event::LockPositionSet { x: 3.0, y: 4.0 },
        Phd2Event::StartGuiding,
        Phd2Event::GuidingStopped,
        Phd2Event::GuidingDithered { dx: 1.0, dy: -2.0 },
        Phd2Event::Paused,
        Phd2Event::Resumed,
        Phd2Event::StartCalibration { mount: "M".into() },
        Phd2Event::Calibrating(CalibratingEvent {
            mount: "M".into(),
            dir: "West".into(),
            dist: 3.0,
            dx: 1.0,
            dy: 2.0,
            step: 4,
            state: Some("West step 4".into()),
        }),
        Phd2Event::CalibrationComplete { mount: "M".into() },
        Phd2Event::CalibrationFailed {
            reason: "too little".into(),
        },
        Phd2Event::CalibrationDataFlipped { mount: "M".into() },
        Phd2Event::LockPositionLost,
        Phd2Event::LockPositionShiftLimitReached,
        Phd2Event::LoopingExposures { frame: 3 },
        Phd2Event::LoopingExposuresStopped,
        Phd2Event::Alert {
            msg: "Dark library mismatch".into(),
            kind: AlertKind::Warning,
        },
        Phd2Event::GuideParamChange {
            name: "Exposure".into(),
            value: json!(2000),
        },
        Phd2Event::ConfigurationChange,
        Phd2Event::Other("SomethingNew".into()),
    ];
    for ev in evs {
        let m = EventMsg {
            timestamp: 1700000000.25,
            host: "PC".into(),
            inst: 2,
            event: ev.clone(),
        };
        let line = m.to_line();
        assert!(!line.contains('\n'));
        assert_eq!(parse_line(&line), Incoming::Event(m), "{line}");
    }
}

#[test]
fn responses_requests_and_settle_objects_have_the_documented_shape() {
    assert_eq!(
        parse_line(r#"{"jsonrpc": "2.0", "result": 1000, "id": 1}"#),
        Incoming::Response {
            id: 1,
            result: Ok(json!(1000))
        }
    );
    assert_eq!(
        parse_line(
            r#"{"jsonrpc": "2.0", "error": {"code": 1, "message": "could not set exposure duration"}, "id": 3}"#
        ),
        Incoming::Response {
            id: 3,
            result: Err(RpcError {
                code: 1,
                message: "could not set exposure duration".into()
            })
        }
    );
    assert!(matches!(parse_line("{nope"), Incoming::Invalid(_)));
    assert!(matches!(parse_line(r#"{"x":1}"#), Incoming::Invalid(_)));
    let r: serde_json::Value = serde_json::from_str(&request_line(
        7,
        "dither",
        &json!({"amount": 5.0, "raOnly": false, "settle": Settle {pixels: 1.5, time_s: 10.9, timeout_s: 60.0}.to_json()}),
    ))
    .unwrap();
    assert_eq!(r["jsonrpc"], "2.0");
    assert_eq!(r["method"], "dither");
    assert_eq!(r["id"], 7);
    assert_eq!(
        r["params"]["settle"],
        json!({"pixels": 1.5, "time": 10, "timeout": 60})
    );
    // zonder parameters: geen params-veld
    let r: serde_json::Value =
        serde_json::from_str(&request_line(1, "get_app_state", &serde_json::Value::Null)).unwrap();
    assert!(r.get("params").is_none());
    assert_eq!(port_for_instance(1), 4400);
    assert_eq!(port_for_instance(3), 4402);
    assert_eq!(port_for_instance(0), 4400);
    assert_eq!(instance_for_port(4401), Some(2));
    assert_eq!(instance_for_port(80), None);
    for data in [&b""[..], b"a", b"ab", b"abc", b"\x00\xff\x10\x20"] {
        assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
    }
    assert_eq!(base64_encode(b"Man"), "TWFu");
    assert_eq!(base64_decode("TWE=").unwrap(), b"Ma");
    assert!(base64_decode("T*").is_none());
}

#[test]
fn app_state_follows_the_events() {
    use AppState::*;
    let seq: Vec<(Phd2Event, AppState)> = vec![
        (Phd2Event::AppState(Stopped), Stopped),
        (Phd2Event::StarSelected { x: 1.0, y: 1.0 }, Selected),
        (Phd2Event::LoopingExposures { frame: 1 }, Looping),
        (
            Phd2Event::StartCalibration {
                mount: String::new(),
            },
            Calibrating,
        ),
        (
            Phd2Event::CalibrationComplete {
                mount: String::new(),
            },
            Calibrating,
        ),
        (Phd2Event::StartGuiding, Guiding),
        (Phd2Event::GuideStep(Default::default()), Guiding),
        (Phd2Event::StarLost(Default::default()), LostLock),
        (Phd2Event::GuideStep(Default::default()), Guiding),
        (Phd2Event::Paused, Paused),
        (Phd2Event::Resumed, Guiding),
        (
            Phd2Event::Alert {
                msg: String::new(),
                kind: AlertKind::Info,
            },
            Guiding,
        ),
        (Phd2Event::GuidingStopped, Stopped),
        (Phd2Event::LoopingExposures { frame: 2 }, Looping),
        (Phd2Event::LoopingExposuresStopped, Stopped),
    ];
    let mut st = AppState::Unknown;
    for (ev, want) in seq {
        st = st.after(&ev);
        assert_eq!(st, want, "na {}", ev.name());
    }
    assert!(AppState::needs_resync(&Phd2Event::GuidingStopped));
    assert!(!AppState::needs_resync(&Phd2Event::GuideStep(
        Default::default()
    )));
    assert_eq!(AppState::parse("Foo"), AppState::Unknown);
    for s in [
        Stopped,
        Selected,
        Calibrating,
        Guiding,
        LostLock,
        Paused,
        Looping,
    ] {
        assert_eq!(AppState::parse(s.wire_name()), s);
    }
}

// ───────────────────────────── status en RMS ─────────────────────────────

fn sample(ra: f64, dec: f64) -> GuideSample {
    GuideSample {
        ra_px: ra,
        dec_px: dec,
        ..Default::default()
    }
}

#[test]
fn rms_is_the_standard_deviation_per_axis_over_the_window() {
    assert!(rms(&[], 10).is_none());
    // RA wisselt ±1 rond 0: sd 1; Dec steeds 2: sd 0
    let s: Vec<_> = (0..10)
        .map(|i| sample(if i % 2 == 0 { 1.0 } else { -1.0 }, 2.0))
        .collect();
    let r = rms(&s, 100).unwrap();
    assert!((r.ra - 1.0).abs() < 1e-12);
    assert!(r.dec.abs() < 1e-12);
    assert!((r.total - 1.0).abs() < 1e-12);
    assert_eq!(r.peak_dec, 2.0);
    assert_eq!(r.n, 10);
    // venster: alleen de laatste 2
    let mut s2 = s.clone();
    s2.push(sample(3.0, 0.0));
    s2.push(sample(5.0, 4.0));
    let r = rms(&s2, 2).unwrap();
    assert_eq!(r.n, 2);
    assert!((r.ra - 1.0).abs() < 1e-12);
    assert!((r.dec - 2.0).abs() < 1e-12);
    assert!((r.total - 5f64.sqrt()).abs() < 1e-12);
    assert_eq!(r.peak_ra, 5.0);
    // in boogseconden
    let a = r.scaled(2.0);
    assert!((a.ra - 2.0).abs() < 1e-12 && (a.total - 2.0 * 5f64.sqrt()).abs() < 1e-12);
    let mut st = GuiderStatus::default();
    st.steps.extend(s2.iter().copied());
    assert!(
        st.rms_arcsec(2).is_none(),
        "zonder pixelschaal geen boogseconden"
    );
    st.pixel_scale = Some(2.0);
    assert!((st.rms_arcsec(2).unwrap().dec - 4.0).abs() < 1e-12);
}

fn msg(t: f64, event: Phd2Event) -> EventMsg {
    EventMsg {
        timestamp: t,
        host: "h".into(),
        inst: 1,
        event,
    }
}

#[test]
fn status_tracks_settling_markers_and_star_loss() {
    let mut st = GuiderStatus::default();
    st.apply(&msg(
        1.0,
        Phd2Event::Version {
            phd_version: "2.6.13".into(),
            phd_subver: "".into(),
            msg_version: 1,
            overlap_support: true,
        },
    ));
    st.apply(&msg(1.0, Phd2Event::AppState(AppState::Guiding)));
    assert_eq!(st.phd2_version.as_deref(), Some("2.6.13"));
    assert!(st.state_known);
    st.apply(&msg(2.0, Phd2Event::GuidingDithered { dx: 3.0, dy: 1.0 }));
    st.apply(&msg(2.0, Phd2Event::SettleBegin));
    assert!(st.settling.is_some());
    st.apply(&msg(
        3.0,
        Phd2Event::Settling {
            distance: 2.0,
            time: 0.0,
            settle_time: 10.0,
            star_locked: true,
        },
    ));
    st.apply(&msg(
        3.0,
        Phd2Event::GuideStep(GuideStepEvent {
            ra_raw: 2.0,
            snr: 20.0,
            ..Default::default()
        }),
    ));
    assert!(st.steps.back().unwrap().settling);
    assert_eq!(st.settling.unwrap().distance, 2.0);
    st.apply(&msg(
        4.0,
        Phd2Event::SettleDone(SettleDoneEvent {
            status: 0,
            ..Default::default()
        }),
    ));
    assert!(st.settling.is_none());
    assert!(st.last_settle.as_ref().unwrap().ok);
    // ster kwijt: één streep, ook bij meerdere opnames
    for t in [5.0, 6.0, 7.0] {
        st.apply(&msg(t, Phd2Event::StarLost(Default::default())));
    }
    assert_eq!(st.state, AppState::LostLock);
    assert_eq!(st.lost_frames, 3);
    st.apply(&msg(8.0, Phd2Event::GuideStep(Default::default())));
    assert_eq!(st.lost_frames, 0);
    let kinds: Vec<MarkerKind> = st.markers.iter().map(|m| m.kind).collect();
    assert_eq!(
        kinds,
        vec![
            MarkerKind::Dither,
            MarkerKind::Settled { ok: true },
            MarkerKind::StarLost
        ]
    );
    // tijdens de lus is een verloren ster geen LostLock
    st.apply(&msg(9.0, Phd2Event::LoopingExposures { frame: 1 }));
    st.apply(&msg(9.5, Phd2Event::StarLost(Default::default())));
    assert_eq!(st.state, AppState::Looping);
    st.apply(&msg(
        10.0,
        Phd2Event::Alert {
            msg: "Hallo".into(),
            kind: AlertKind::Error,
        },
    ));
    assert_eq!(st.last_alert.as_ref().unwrap().kind, AlertKind::Error);
    // geschiedenis begrensd
    for i in 0..(GuiderStatus::HISTORY + 10) {
        st.apply(&msg(
            20.0 + i as f64,
            Phd2Event::GuideStep(Default::default()),
        ));
    }
    assert_eq!(st.steps.len(), GuiderStatus::HISTORY);
}

// ───────────────────────────── instellingen ─────────────────────────────

#[test]
fn settings_round_trip_and_old_files_get_defaults() {
    let mut s = GuidingSettings {
        host: "192.168.1.20".into(),
        auto_start: true,
        phd2_path: r"D:\PHD2\phd2.exe".into(),
        profile: "CEM25P".into(),
        dither_px: 3.5,
        dither_ra_only: true,
        dither_every: 3,
        ..Default::default()
    };
    s.set_instance(2);
    assert_eq!(s.port, 4401);
    assert_eq!(s.instance(), 2);
    s.recovery.max_attempts = 5;
    let j = s.to_json();
    assert_eq!(j["poort"], 4401);
    assert_eq!(j["dither_elke"], 3);
    assert_eq!(j["herstel"]["pogingen"], 5);
    assert_eq!(GuidingSettings::from_json(&j), s);
    // leeg of half: standaard
    let d = GuidingSettings::from_json(&json!({"poort": 4402}));
    assert_eq!(d.port, 4402);
    assert_eq!(d.settle_px, 1.5);
    assert_eq!(d.recovery, RecoverySettings::default());
    assert_eq!(
        GuidingSettings::from_json(&json!(null)),
        GuidingSettings::default()
    );
    let o = GuidingSettings {
        host: " ".into(),
        ..Default::default()
    }
    .options();
    assert_eq!(o.host, "localhost");
    let st = d.settle();
    assert_eq!((st.pixels, st.time_s, st.timeout_s), (1.5, 10.0, 60.0));
}

#[test]
fn dither_every_n_frames() {
    assert!(!should_dither(0, 1));
    assert!(should_dither(1, 1));
    assert!(should_dither(2, 1));
    assert!(!should_dither(1, 2));
    assert!(should_dither(2, 2));
    assert!(should_dither(6, 3));
    assert!(!should_dither(7, 3));
    assert!(!should_dither(5, 0), "0 = nooit");
}

#[test]
fn phd2_launch_finds_only_existing_files_and_never_starts_remote() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("phd2.exe");
    assert!(launch::find_phd2(exe.to_str().unwrap()).is_none());
    std::fs::write(&exe, b"").unwrap();
    assert_eq!(
        launch::find_phd2(&format!("\"{}\"", exe.display())),
        Some(exe.clone())
    );
    assert!(launch::is_local("localhost"));
    assert!(launch::is_local("127.0.0.1"));
    assert!(!launch::is_local("192.168.1.5"));
    assert!(!launch::candidate_paths().is_empty());
    // iets luistert al: niets starten
    let fake = FakePhd2::start().unwrap();
    assert_eq!(
        launch::ensure_running("127.0.0.1", fake.port(), "").unwrap(),
        launch::LaunchOutcome::AlreadyRunning
    );
    // ander adres: weigeren
    let free = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    assert!(matches!(
        launch::ensure_running("10.255.255.1", free, ""),
        Err(DeviceError::Invalid(_))
    ));
    // niet gevonden op het eigen pad
    assert!(matches!(
        launch::ensure_running(
            "127.0.0.1",
            free,
            dir.path().join("nee.exe").to_str().unwrap()
        ),
        Err(DeviceError::NotSupported(_))
    ));
}

// ───────────────────────────── tegen de nagebootste PHD2 ─────────────────────────────

fn fast_fake() -> FakePhd2 {
    let mut s = FakeState::default();
    s.exposure_ms = 1000;
    s.time_scale = 250.0;
    s.calibration_frames = 8;
    FakePhd2::start_on(0, s).unwrap()
}

fn opts(port: u16) -> Phd2Options {
    Phd2Options {
        host: "127.0.0.1".into(),
        port,
        call_timeout: Duration::from_secs(3),
        reconnect_min: Duration::from_millis(20),
        reconnect_max: Duration::from_millis(80),
        poll_interval: Duration::from_millis(100),
        ..Default::default()
    }
}

fn settle() -> Settle {
    Settle {
        pixels: 1.5,
        time_s: 2.0,
        timeout_s: 30.0,
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("niet op tijd: {what}");
}

fn connected(fake: &FakePhd2) -> Arc<Phd2Client> {
    let c = Arc::new(Phd2Client::connect(opts(fake.port())));
    wait_for("verbonden", || {
        let s = c.status();
        // de client vraagt deze gegevens na het verbinden een voor een op: wacht op allemaal
        s.connected()
            && s.state_known
            && s.profile.is_some()
            && s.equipment_connected.is_some()
            && s.pixel_scale.is_some()
            && s.exposure_ms.is_some()
    });
    c
}

#[test]
fn client_reads_version_state_profile_and_scale_after_connecting() {
    let fake = fast_fake();
    let c = connected(&fake);
    let s = c.status();
    assert_eq!(s.phd2_version.as_deref(), Some("2.6.13"));
    assert_eq!(s.instance, Some(1));
    assert_eq!(s.state, AppState::Stopped);
    assert_eq!(s.equipment_connected, Some(true));
    assert_eq!(s.pixel_scale, Some(3.87));
    assert_eq!(s.exposure_ms, Some(1000));
    assert_eq!(s.profile.as_ref().unwrap().name, "CEM25P 731mm");
    wait_for("profielen", || c.status().profiles.len() == 2);
    assert_eq!(c.get_profiles().unwrap()[0].name, "Simulator");
    // wisselen kan alleen zonder verbonden apparatuur
    assert!(matches!(
        c.set_profile(1),
        Err(DeviceError::Driver { code: 1, .. })
    ));
    c.set_connected(false).unwrap();
    c.set_profile(1).unwrap();
    assert_eq!(c.get_profile().unwrap().id, 1);
    assert!(!c.get_connected().unwrap());
    c.set_connected(true).unwrap();
    // belichting
    c.set_exposure(1500).unwrap();
    assert_eq!(c.get_exposure().unwrap(), 1500);
    assert!(c.set_exposure(1234).is_err());
    assert!(c.get_exposure_durations().unwrap().contains(&2000));
    // onbekende methode: duidelijk "kan niet"
    assert!(matches!(
        c.call("bestaat_niet", serde_json::Value::Null),
        Err(DeviceError::NotSupported(_))
    ));
    // geen pixelschaal bekend
    fake.with(|s| s.pixel_scale = None);
    assert_eq!(c.get_pixel_scale().unwrap(), None);
}

#[test]
fn guide_calibrates_then_settles_and_dither_settles_again() {
    let fake = fast_fake();
    let c = connected(&fake);
    let g = Guider::new(c.clone(), GuidingSettings::default());
    let cancel = CancelToken::new();
    assert!(
        g.dither_and_wait(3.0, false, settle(), &cancel).is_err(),
        "ditheren zonder geleiden"
    );
    let r = g.start_guiding_and_wait(settle(), false, &cancel).unwrap();
    assert!(r.total_frames >= 2, "{r:?}");
    let s = c.status();
    assert_eq!(s.state, AppState::Guiding);
    assert_eq!(s.calibrated, Some(true));
    assert!(s.lock_position.is_some());
    assert!(g.intent());
    let kinds: Vec<_> = s.markers.iter().map(|m| m.kind).collect();
    assert!(kinds.contains(&MarkerKind::CalibrationStarted));
    assert!(kinds.contains(&MarkerKind::GuidingStarted));
    assert!(kinds.contains(&MarkerKind::Settled { ok: true }));
    // dither
    let n0 = c.status().steps.len();
    let r = g.dither_and_wait(4.0, true, settle(), &cancel).unwrap();
    assert!(r.total_frames >= 2);
    let s = c.status();
    assert!(s.steps.len() > n0);
    assert!(s.markers.iter().any(|m| m.kind == MarkerKind::Dither));
    assert!(s.steps.iter().any(|x| x.settling));
    assert!(s.rms_arcsec(50).unwrap().total > 0.0);
    // de standaardinstellingen gebruiken (met snelle settle)
    g.set_settings(GuidingSettings {
        settle_time_s: 2.0,
        settle_timeout_s: 30.0,
        ..Default::default()
    });
    g.dither_with_settings(&cancel).unwrap();
    // al geleid: guide geeft alleen een nieuwe settle
    g.start_with_settings(&cancel).unwrap();
    // flip, pauze, hervatten
    g.flip_calibration().unwrap();
    wait_for("omgedraaid", || {
        c.events_since(0)
            .iter()
            .any(|(_, m)| matches!(m.event, Phd2Event::CalibrationDataFlipped { .. }))
    });
    g.pause(false).unwrap();
    wait_for("gepauzeerd", || c.state() == AppState::Paused);
    assert!(c.get_paused().unwrap());
    g.resume().unwrap();
    wait_for("hervat", || c.state() == AppState::Guiding);
    // stoppen
    g.stop_and_wait(Duration::from_secs(5), &cancel).unwrap();
    assert!(!g.intent());
    assert!(!c.state().is_capturing());
    let cal = c.get_calibration_data(Which::Mount).unwrap();
    assert!(cal.calibrated && cal.x_rate > 0.0);
    c.clear_calibration(Which::Both).unwrap();
    assert!(!c.get_calibrated().unwrap());
    assert!(c.flip_calibration().is_err(), "zonder kalibratie");
}

#[test]
fn settle_failure_and_calibration_failure_are_errors() {
    let fake = fast_fake();
    fake.with(|s| {
        s.calibrated = true;
        s.noise_px = 3.0;
    });
    let c = connected(&fake);
    let g = Guider::new(c.clone(), GuidingSettings::default());
    let cancel = CancelToken::new();
    let tight = Settle {
        pixels: 0.05,
        time_s: 3.0,
        timeout_s: 4.0,
    };
    let e = g.start_guiding_and_wait(tight, false, &cancel).unwrap_err();
    assert!(matches!(e, DeviceError::Driver { .. }), "{e:?}");
    assert!(e.to_string().contains("timed-out"), "{e}");
    assert!(!c.status().last_settle.unwrap().ok);
    // het geleiden loopt nog: dat blijft gewild
    assert!(g.intent());
    g.stop_and_wait(Duration::from_secs(5), &cancel).unwrap();
    // kalibratie mislukt
    fake.with(|s| {
        s.calibrated = false;
        s.noise_px = 0.2;
        s.fail_calibration = true;
    });
    let e = g
        .start_guiding_and_wait(settle(), false, &cancel)
        .unwrap_err();
    assert!(e.to_string().contains("Calibration failed"), "{e}");
    assert!(!g.intent());
    wait_for("kalibratiefout", || {
        c.status().last_calibration_error.is_some()
    });
}

#[test]
fn cancelling_a_start_stops_phd2() {
    let fake = fast_fake();
    fake.with(|s| s.time_scale = 0.0); // de klok staat stil: kalibreren eindigt nooit
    let c = connected(&fake);
    let g = Guider::new(c.clone(), GuidingSettings::default());
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        c2.cancel();
    });
    let e = g
        .start_guiding_and_wait(settle(), false, &cancel)
        .unwrap_err();
    t.join().unwrap();
    assert!(matches!(e, DeviceError::Cancelled(_)), "{e:?}");
    assert!(fake.calls().contains(&"stop_capture".to_string()));
    assert!(g.op().is_none());
    assert!(!g.intent());
}

#[test]
fn star_loss_is_recovered_by_waiting_or_by_restarting() {
    let fake = fast_fake();
    let c = connected(&fake);
    let mut set = GuidingSettings::default();
    set.recovery.wait_s = 0.25;
    set.recovery.max_attempts = 2;
    let g = Guider::new(c.clone(), set.clone());
    let cancel = CancelToken::new();
    g.start_guiding_and_wait(settle(), false, &cancel).unwrap();
    // even weg: PHD2 vindt hem zelf terug
    fake.lose_star(3);
    wait_for("ster kwijt", || c.state() == AppState::LostLock);
    assert_eq!(g.recover(&cancel).unwrap(), RecoveryOutcome::Recovered);
    assert!(c
        .status()
        .markers
        .iter()
        .any(|m| m.kind == MarkerKind::StarLost));
    // lang weg: opnieuw starten
    fake.lose_star(100_000);
    wait_for("ster kwijt", || c.state() == AppState::LostLock);
    // na de stop van het herstel is de ster terug
    let f2 = Arc::new(fake);
    let f3 = f2.clone();
    let t = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if f3.calls().iter().any(|m| m == "stop_capture") {
                f3.lose_star(0);
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });
    let r = g.recover(&cancel).unwrap();
    t.join().unwrap();
    assert_eq!(r, RecoveryOutcome::Restarted { attempts: 1 });
    let calls = f2.calls();
    for m in ["stop_capture", "loop", "find_star", "guide"] {
        assert!(calls.iter().any(|c| c == m), "{m} in {calls:?}");
    }
    assert_eq!(c.state(), AppState::Guiding);
    // opnieuw starten uit: na het wachten een fout
    let mut no = set.clone();
    no.recovery.restart = false;
    g.set_settings(no);
    f2.lose_star(100_000);
    wait_for("ster kwijt", || c.state() == AppState::LostLock);
    let e = g.recover(&cancel).unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)), "{e:?}");
    assert!(matches!(g.recovery(), Some(RecoveryPhase::Failed(_))));
    // ster vindt niets: alle pogingen mislukken
    g.set_settings(set);
    f2.with(|s| s.find_star_ok = false);
    let e = g.recover(&cancel).unwrap_err();
    assert!(e.to_string().contains('2'), "{e}");
    // sequencer: ensure_guiding geeft dan ook een fout
    assert!(g.ensure_guiding(&cancel).is_err());
}

#[test]
fn the_monitor_recovers_by_itself_only_while_guiding_is_wanted() {
    let fake = fast_fake();
    let c = connected(&fake);
    let mut set = GuidingSettings::default();
    set.recovery.wait_s = 0.3;
    let g = Guider::new(c.clone(), set);
    g.start_monitor(Duration::from_millis(10));
    let cancel = CancelToken::new();
    g.start_guiding_and_wait(settle(), false, &cancel).unwrap();
    fake.lose_star(3);
    wait_for("hersteld", || {
        matches!(
            g.recovery(),
            Some(RecoveryPhase::Done(RecoveryOutcome::Recovered))
        )
    });
    assert_eq!(c.state(), AppState::Guiding);
    // na de noodstop niet meer herstellen
    g.stop_now().unwrap();
    assert!(!g.intent());
    wait_for("gestopt", || !c.state().is_capturing());
    g.close();
}

/// De sequencer vraagt om herstel terwijl de bewaker daar al mee bezig is: meedoen, geen fout.
#[test]
fn recovery_by_the_monitor_is_joined_not_refused() {
    let fake = fast_fake();
    let c = connected(&fake);
    let mut set = GuidingSettings::default();
    set.recovery.wait_s = 5.0;
    let g = Guider::new(c.clone(), set);
    g.start_monitor(Duration::from_millis(5));
    let cancel = CancelToken::new();
    g.start_guiding_and_wait(settle(), false, &cancel).unwrap();
    fake.lose_star(100_000);
    wait_for("bewaker herstelt", || g.op() == Some(GuiderOp::Recovering));
    let g2 = g.clone();
    let t = std::thread::spawn(move || g2.ensure_guiding(&CancelToken::new()));
    std::thread::sleep(Duration::from_millis(60));
    assert!(!t.is_finished(), "wacht op de bewaker");
    fake.lose_star(0);
    t.join().unwrap().unwrap();
    assert_eq!(c.state(), AppState::Guiding);
    // afbreken tijdens het meewachten blijft kunnen
    fake.lose_star(100_000);
    wait_for("bewaker herstelt weer", || {
        g.op() == Some(GuiderOp::Recovering)
    });
    cancel.cancel();
    assert!(matches!(g.recover(&cancel), Err(DeviceError::Cancelled(_))));
    g.close();
}

#[test]
fn the_client_reconnects_after_phd2_goes_away() {
    let fake = fast_fake();
    let c = connected(&fake);
    let drops = c.drops();
    fake.set_accepting(false);
    fake.drop_clients();
    wait_for("verbinding weg", || {
        matches!(c.status().link, Link::Lost { .. })
    });
    assert!(c.drops() > drops);
    assert!(matches!(
        c.get_app_state(),
        Err(DeviceError::NotConnected(_)) | Err(DeviceError::Io(_))
    ));
    // een wachtende aanroep merkt het ook
    let cancel = CancelToken::new();
    fake.set_accepting(true);
    wait_for("opnieuw verbonden", || {
        let s = c.status();
        s.connected() && s.state_known
    });
    assert!(fake.client_count() >= 1);
    // een wachtende functie ziet het wegvallen
    let seq = c.last_seq();
    let c2 = c.clone();
    let f = Arc::new(fake);
    let f2 = f.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        f2.drop_clients();
    });
    let e = c2
        .wait_event(seq, Duration::from_secs(5), &cancel, |e| {
            matches!(e, Phd2Event::SettleDone(_)).then_some(())
        })
        .unwrap_err();
    t.join().unwrap();
    assert!(matches!(e, DeviceError::Io(_)), "{e:?}");
}

#[test]
fn unanswered_calls_time_out_and_no_server_is_not_connected() {
    let fake = fast_fake();
    let mut o = opts(fake.port());
    o.call_timeout = Duration::from_millis(150);
    let c = Phd2Client::connect(o);
    wait_for("verbonden", || c.is_connected());
    fake.with(|s| s.silent_methods.push("get_exposure".into()));
    let t0 = Instant::now();
    assert!(matches!(c.get_exposure(), Err(DeviceError::Timeout(_))));
    assert!(t0.elapsed() < Duration::from_secs(2));
    // daarna gewoon verder
    assert!(c.get_app_state().is_ok());
    // een wachtende functie loopt af
    let e = c
        .wait_event(
            c.last_seq(),
            Duration::from_millis(50),
            &CancelToken::new(),
            |_| None::<()>,
        )
        .unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)));
    // niemand luistert
    let free = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let c = Phd2Client::connect(opts(free));
    wait_for("fout", || matches!(c.status().link, Link::Lost { .. }));
    let Link::Lost { error, .. } = c.status().link else {
        unreachable!()
    };
    assert!(error.contains(&free.to_string()), "{error}");
    assert!(matches!(
        c.get_app_state(),
        Err(DeviceError::NotConnected(_))
    ));
}

#[test]
fn star_image_alerts_and_loop_find_star() {
    let fake = fast_fake();
    let c = connected(&fake);
    let g = Guider::new(c.clone(), GuidingSettings::default());
    assert!(c.get_star_image(15).is_err(), "nog geen ster");
    let (x, y) = g.find_star(&CancelToken::new()).unwrap();
    assert!(x > 0.0 && y > 0.0);
    wait_for("lus", || c.state() == AppState::Looping);
    let img = c.get_star_image(21).unwrap();
    assert_eq!((img.width, img.height), (21, 21));
    assert_eq!(img.pixels.len(), 21 * 21);
    let peak = *img.pixels.iter().max().unwrap();
    assert!(peak > 20000, "{peak}");
    fake.alert("Camera disconnected", AlertKind::Error);
    wait_for("melding", || {
        c.status()
            .last_alert
            .is_some_and(|a| a.msg == "Camera disconnected" && a.kind == AlertKind::Error)
    });
    assert!(c.get_current_equipment().unwrap()["camera"]["connected"]
        .as_bool()
        .unwrap());
    // shutdown is er, maar alleen op verzoek; daarna is PHD2 weg
    c.shutdown().unwrap();
    wait_for("weg", || !c.is_connected());
}
