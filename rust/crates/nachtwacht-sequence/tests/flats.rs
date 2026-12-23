//! De flats-assistent tegen de simulator: een paneel (gelijkmatig licht met vignettering en
//! stof), de belichting zoeken op de sluitertabel van een DSLR, flats en bias bewaren in de
//! nachtmap, en kijken of de automatische verwerking ze vindt. Ook: schemerflats die het
//! donker worden volgen, te veel licht, dark-flats en afbreken.
//!
//! Alles loopt op de klok van de simulator (vast beginpunt); er wordt nergens een vaste tijd
//! gewacht.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{TimeZone, Utc};
use nachtwacht_devices::canon::props::SHUTTER_TABLE;
use nachtwacht_devices::capture::{CaptureInfo, SaveFormat};
use nachtwacht_devices::manager::{CancelToken, DeviceHub, HubOptions};
use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimFlat, World};
use nachtwacht_devices::{DeviceKind, Exposure};
use nachtwacht_imaging::session::{self, FrameKind as K, Library, Source};
use nachtwacht_sequence::engine::save_frame;
use nachtwacht_sequence::flats::{
    find_exposure, FindError, FlatCalibration, FlatOptions, FlatPhase, FlatRun, FlatSnapshot,
    FlatSource, USABLE,
};
use nachtwacht_sequence::model::FrameKind;

fn world(clock: SimClock, flat: SimFlat) -> World {
    World::new(SimConfig {
        clock,
        sensor_width: 600,
        sensor_height: 400,
        pixel_um: 15.0,
        time_scale: 60.0,
        seed: 5,
        flat: Some(flat),
        ..SimConfig::default()
    })
}

fn start() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 3, 17, 30, 0).unwrap()
}

fn rig(w: &World) -> Arc<DeviceHub> {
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
    hub.attach_camera(Box::new(SimCamera::new(w.clone())));
    hub.connect_and_wait(DeviceKind::Camera, Duration::from_secs(20))
        .unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while hub.snapshot().camera.and_then(|c| c.caps).is_none() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    Arc::new(hub)
}

fn options(night: &Path) -> FlatOptions {
    FlatOptions {
        source: FlatSource::Panel,
        count: 5,
        calibration_count: 3,
        night_dir: night.to_path_buf(),
        target: "M31".into(),
        ..FlatOptions::default()
    }
}

fn finished(run: &FlatRun) -> FlatSnapshot {
    assert!(run.wait(Duration::from_secs(240)), "{:#?}", run.snapshot());
    run.snapshot()
}

fn wait_for(run: &FlatRun, what: &str, f: impl Fn(&FlatSnapshot) -> bool) -> FlatSnapshot {
    let end = Instant::now() + Duration::from_secs(240);
    loop {
        let s = run.snapshot();
        if f(&s) {
            return s;
        }
        assert!(!s.phase.finished(), "{what}: al klaar: {s:#?}");
        assert!(Instant::now() < end, "{what}: duurt te lang: {s:#?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn fits_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "fits"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn on_table(t: f64) -> bool {
    SHUTTER_TABLE.iter().any(|x| (x.2 / t - 1.0).abs() < 1e-6)
}

#[test]
fn panel_flats_on_the_shutter_table_end_up_where_the_pipeline_finds_them() {
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    let w = world(SimClock::running_from(start()), SimFlat::default());
    let hub = rig(&w);
    let run = FlatRun::start(hub.clone(), options(&night));
    let s = wait_for(&run, "afdekken", |s| s.prompt.is_some());
    assert_eq!(s.phase, FlatPhase::WaitingForUser);
    assert_eq!(s.done, 5);
    run.answer(true);
    let s = finished(&run);
    assert_eq!(s.phase, FlatPhase::Done, "{:#?}", s.log);
    // de zoektocht: een paar pogingen, alle tijden uit de sluitertabel
    assert!(s.tries.len() >= 2 && s.tries.len() <= 6, "{:?}", s.tries);
    assert!(s.tries.iter().all(|t| on_table(t.exposure_s)));
    let t = s.exposure_s.unwrap();
    assert!(on_table(t), "{t}");
    for (te, lvl) in &s.frames {
        assert!(on_table(*te));
        assert!((USABLE.0..=USABLE.1).contains(lvl), "{lvl}");
    }
    let last = s.last.unwrap();
    assert_eq!(last.channels.len(), 3);
    // groen is het helderste kanaal (tint 0,75 / 1 / 0,6) en niets is afgekapt
    assert_eq!(
        last.channels
            .iter()
            .max_by(|a, b| a.level.total_cmp(&b.level))
            .unwrap()
            .name,
        "G"
    );
    assert!(last.clipped < 0.001);
    // de controle: vignettering (30 % in de hoek) en stof gezien
    let q = s.quality.unwrap();
    assert!(q.ok, "{q:?}");
    assert!(
        q.corner_ratio < 0.85 && q.corner_ratio > 0.55,
        "{}",
        q.corner_ratio
    );
    assert!(q.dust_spots >= 1, "{q:?}");
    // bestanden
    let flats = fits_in(&night.join("M31").join("FLAT_auto_ISO800"));
    assert_eq!(flats.len(), 5);
    let bias = fits_in(&night.join("bias").join("BIAS_0s_ISO800"));
    assert_eq!(bias.len(), 3);
    // lights erbij (zonder paneel), zoals de sequencer ze bewaart
    w.set_flat(None);
    let caps = hub.snapshot().camera.unwrap().caps.unwrap();
    let iso800 = nachtwacht_sequence::flats::gain_for(Some(&caps), Some(800), None);
    let ldir = night.join("M31").join("LIGHT_30s_ISO800");
    for _ in 0..3 {
        let f = hub
            .expose_and_wait(
                Exposure {
                    seconds: 30.0,
                    light: true,
                    bin: 1,
                    gain: iso800,
                    offset: None,
                    subframe: None,
                },
                &CancelToken::new(),
            )
            .unwrap();
        let mut info = CaptureInfo::from_snapshot(&hub.snapshot());
        info.object = Some("M31".into());
        save_frame(&f, &info, &ldir, SaveFormat::Fits, FrameKind::Light).unwrap();
    }
    // wat de automatische verwerking ervan maakt
    let frames = session::scan(&night);
    let lib = Library::open(tmp.path().join("bibliotheek"));
    let plan = session::plan(&night, &frames, &lib);
    assert_eq!(plan.lights.len(), 3, "{:?}", plan.skipped);
    match &plan.flat {
        Source::Frames(v) => assert_eq!(v.len(), 5),
        o => panic!("flat: {o:?} {:?}", plan.skipped),
    }
    match &plan.bias {
        Source::Frames(v) => assert_eq!(v.len(), 3),
        o => panic!("bias: {o:?} {:?}", plan.skipped),
    }
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    assert!(frames
        .iter()
        .filter(|f| f.kind == Some(K::Flat))
        .all(|f| f.object.as_deref() == Some("M31") && f.iso == Some(800)));
    // en de ISO van de lights is terug te vinden voor de volgende keer
    let (iso, _) = nachtwacht_sequence::flats::lights_settings(&night, Some("M31")).unwrap();
    assert_eq!(iso, 800);
}

#[test]
fn dark_flats_stay_out_of_the_pipeline() {
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    let w = world(SimClock::running_from(start()), SimFlat::default());
    let hub = rig(&w);
    let mut o = options(&night);
    o.calibration = FlatCalibration::DarkFlats;
    o.ask_cover = false;
    o.count = 3;
    let s = finished(&FlatRun::start(hub.clone(), o.clone()));
    assert_eq!(s.phase, FlatPhase::Done, "{:#?}", s.log);
    let df = fits_in(&o.darkflat_dir());
    assert_eq!(df.len(), 3);
    let h = nachtwacht_imaging::fits::read_header(&df[0]).unwrap();
    let t = h.get_f64("EXPTIME").unwrap();
    assert!((t - s.exposure_s.unwrap()).abs() < 1e-6);
    // de verwerking ziet alleen de flats
    let frames = session::scan(&night);
    assert_eq!(frames.len(), 3);
    assert!(frames.iter().all(|f| f.kind == Some(K::Flat)));
}

#[test]
fn twilight_flats_follow_the_darkening_sky() {
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    // de klok loopt 10× zo snel als de echte; de hemel wordt per seconde op die klok 18 %
    // donkerder (per echte seconde ≈ 7× zo donker, een snelle schemer). Onder zware belasting duurt alles langer en wordt
    // het sneller donker tussen twee opnames: de voorspelling rekent met de klok, dus de
    // flats blijven goed, maar er passen er dan misschien minder in de schemer.
    let sky = SimFlat {
        e_per_s: 20000.0,
        vignetting: 0.2,
        dust: 0,
        change_per_s: -0.2,
        ..SimFlat::default()
    };
    let w = world(SimClock::scaled(start(), 10.0), sky);
    let hub = rig(&w);
    let mut o = options(&night);
    o.source = FlatSource::Sky;
    o.count = 8;
    o.calibration = FlatCalibration::Nothing;
    let s = finished(&FlatRun::start(hub.clone(), o));
    assert_eq!(s.phase, FlatPhase::Done, "{:#?}", s.log);
    println!(
        "schemerflats (tijd, niveau): {:?}, afgekeurd {}",
        s.frames, s.rejected
    );
    assert!(s.done >= 3, "{} flats; {:#?}", s.done, s.log);
    if s.done < 8 {
        assert!(
            s.log.iter().any(|l| l.text.contains("Te donker")),
            "{:#?}",
            s.log
        );
    }
    for (t, lvl) in &s.frames {
        assert!(on_table(*t));
        assert!((USABLE.0..=USABLE.1).contains(lvl), "{t} s: {lvl}");
    }
    // de belichting groeit mee met het donker worden
    let first = s.frames.first().unwrap().0;
    let last = s.frames.last().unwrap().0;
    // minstens één stap op de sluitertijdentabel (0,25 → 0,3 s is precies 1,2×)
    assert!(last > first * 1.15, "{:?}", s.frames);
    assert!(s.rejected <= 3, "{} afgekeurd", s.rejected);
}

#[test]
fn too_much_light_is_explained_and_cancel_works() {
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    let bright = SimFlat {
        e_per_s: 5.0e8,
        ..SimFlat::default()
    };
    let w = world(SimClock::running_from(start()), bright);
    let hub = rig(&w);
    let r = find_exposure(&hub, &options(&night), 0.1, &CancelToken::new(), |_| {});
    match r {
        Err(FindError::TooBright(e)) => assert!(e.contains("Te veel licht"), "{e}"),
        o => panic!("{o:?}"),
    }
    let s = finished(&FlatRun::start(hub.clone(), options(&night)));
    assert!(matches!(s.phase, FlatPhase::Failed(_)), "{:?}", s.phase);
    assert!(fits_in(&night.join("M31").join("FLAT_auto_ISO800")).is_empty());
    // afbreken tijdens de flats
    w.set_flat(Some(SimFlat::default()));
    let mut o = options(&night);
    o.count = 400;
    let run = FlatRun::start(hub.clone(), o);
    wait_for(&run, "eerste flat", |s| s.done >= 1);
    run.cancel();
    let s = finished(&run);
    assert_eq!(s.phase, FlatPhase::Cancelled);
    assert!(s.done < 400);
}

#[test]
fn a_connected_flat_panel_is_driven_by_the_assistant() {
    use nachtwacht_devices::sim::SimFlatPanel;
    use nachtwacht_devices::{CoverState, LightState};
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    // geen licht van zichzelf: alleen het paneel verlicht de sensor
    let w = World::new(SimConfig {
        clock: SimClock::running_from(start()),
        sensor_width: 600,
        sensor_height: 400,
        pixel_um: 15.0,
        time_scale: 60.0,
        seed: 5,
        ..SimConfig::default()
    });
    let hub = rig(&w);
    hub.attach_flat_panel(Box::new(SimFlatPanel::new(w.clone())));
    hub.connect_and_wait(DeviceKind::FlatPanel, Duration::from_secs(20))
        .unwrap();
    let before = hub.snapshot().flat_panel.unwrap().status.unwrap();
    assert_eq!(before.light, LightState::Off);

    // ask_cover staat aan, maar met een klep komt er geen vraag
    let run = FlatRun::start(hub.clone(), options(&night));
    let s = finished(&run);
    assert_eq!(s.phase, FlatPhase::Done, "{:#?}", s.log);
    assert!(s.prompt.is_none());
    assert_eq!(s.done, 5);
    for (_, lvl) in &s.frames {
        assert!((USABLE.0..=USABLE.1).contains(lvl), "{lvl}");
    }
    assert!(
        s.log.iter().any(|l| l.text.contains("Flatpaneel aan")),
        "{:#?}",
        s.log
    );
    // de bias is donker: lamp uit en klep dicht
    let bias = fits_in(&options(&night).bias_dir());
    assert_eq!(bias.len(), 3);
    let (img, _) = nachtwacht_imaging::fits::read(bias[0].to_str().unwrap()).unwrap();
    let flat = fits_in(&options(&night).flat_dir());
    let (fimg, _) = nachtwacht_imaging::fits::read(flat[0].to_str().unwrap()).unwrap();
    let mean = |d: &[f32]| d.iter().sum::<f32>() / d.len() as f32;
    assert!(
        mean(&fimg.data) > 3.0 * mean(&img.data),
        "flat {} bias {}",
        mean(&fimg.data),
        mean(&img.data)
    );
    // na afloop: lamp uit, klep weer zoals hij was
    let after = hub.snapshot().flat_panel.unwrap().status.unwrap();
    assert_eq!(after.light, LightState::Off);
    assert_eq!(after.cover, before.cover);
    assert_ne!(after.cover, CoverState::Moving);
}

#[test]
fn the_panel_is_left_alone_when_asked() {
    use nachtwacht_devices::sim::SimFlatPanel;
    use nachtwacht_devices::LightState;
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-10-03");
    let w = world(SimClock::running_from(start()), SimFlat::default());
    let hub = rig(&w);
    hub.attach_flat_panel(Box::new(SimFlatPanel::new(w.clone())));
    hub.connect_and_wait(DeviceKind::FlatPanel, Duration::from_secs(20))
        .unwrap();
    let mut o = options(&night);
    o.use_panel = false;
    o.calibration = FlatCalibration::Nothing;
    let s = finished(&FlatRun::start(hub.clone(), o));
    assert_eq!(s.phase, FlatPhase::Done, "{:#?}", s.log);
    assert!(!s.log.iter().any(|l| l.text.contains("Flatpaneel aan")));
    assert_eq!(
        hub.snapshot().flat_panel.unwrap().status.unwrap().light,
        LightState::Off
    );
}
