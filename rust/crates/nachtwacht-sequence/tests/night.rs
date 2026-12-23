//! Hele nachten tegen de simulator, op een vaste winteravond (15 januari 2026, Amsterdam) met
//! een versnelde klok die bij wachten en belichten vooruit springt, en een nagebootste PHD2.

mod common;

use std::time::Duration;

use chrono::Duration as CDuration;
use common::*;
use nachtwacht_devices::PierSide;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{EventKind, Outcome, Step};

/// Twee doelen; het eerste passeert de meridiaan halverwege (flip), met centreren, geleiden,
/// ditheren, darks aan het eind (bevestigd), parkeren, verwerken en een meldingsmail.
#[test]
fn full_night_with_two_targets_and_a_meridian_flip() {
    let t0 = dusk();
    let o = sim_options(true, true);
    let run = rig(&o, t0 - CDuration::minutes(5));
    // A staat bij het begin 20 minuten voor de meridiaan, B ruim in het oosten
    let a_ra = ra_at(t0, -0.33);
    let b_ra = ra_at(t0, -3.0);
    let plan = base_plan("twee doelen")
        .block(
            TargetBlock::new(Target::new("Doel A", a_ra, 45.0))
                .set(CaptureSet::lights(300.0, 10).iso(800))
                .options(TargetOptions {
                    dither_every: Some(2),
                    ..TargetOptions::default()
                }),
        )
        .block(
            TargetBlock::new(Target::new("Doel B", b_ra, 30.0))
                .set(CaptureSet::lights(240.0, 4).iso(1600))
                .options(TargetOptions {
                    centre: false,
                    dither_every: Some(3),
                    ..TargetOptions::default()
                }),
        )
        .end(EndActions {
            darks: Some(DarkSession {
                per_combination: 2,
                ..DarkSession::default()
            }),
            process: true,
            notify_mail: true,
            ..EndActions::default()
        })
        .build();
    let e = run.start(plan);
    // de vraag om af te dekken beantwoorden zodra hij er is
    let end = std::time::Instant::now() + Duration::from_secs(120);
    while !e.is_finished() && std::time::Instant::now() < end {
        if let Some(p) = e.snapshot().prompt {
            e.confirm(p.id, true);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (out, ev) = finish(&e, 30);
    let log = dump(&ev);
    eprintln!("{log}");
    assert_eq!(out, Outcome::Completed, "{log}");
    let fr = frames(&ev);
    let a: Vec<_> = fr.iter().filter(|f| f.target == "Doel A").collect();
    let b: Vec<_> = fr.iter().filter(|f| f.target == "Doel B").collect();
    assert_eq!(a.iter().filter(|f| !f.retaken).count(), 10, "{log}");
    assert_eq!(b.iter().filter(|f| !f.retaken).count(), 4, "{log}");
    // de flip: één keer, en geen opname over het flipmoment heen
    assert_eq!(finished_steps(&ev, Step::Flip), 1, "{log}");
    let flip = ev
        .iter()
        .find(|x| {
            x.kind == EventKind::StepStarted(Step::Flip) && x.text.starts_with("Meridian flip")
        })
        .unwrap()
        .time;
    let flip_point = site().meridian_near(a_ra, 45.0, flip) + CDuration::minutes(5);
    for f in &a {
        let end = f.start + CDuration::milliseconds((f.exposure_s * 1000.0) as i64);
        assert!(
            end <= flip_point + CDuration::seconds(5) || f.start >= flip_point,
            "opname {} {}–{} over het flipmoment {flip_point}",
            f.index,
            f.start,
            end
        );
    }
    // pierzijde: west (voor de meridiaan) en daarna oost
    assert!(
        a.iter().any(|f| f.pier_side == Some(PierSide::West)),
        "{log}"
    );
    assert!(
        a.iter().any(|f| f.pier_side == Some(PierSide::East)),
        "{log}"
    );
    assert!(
        b.iter().all(|f| f.pier_side == Some(PierSide::West)),
        "{log}"
    );
    // PHD2: kalibratie omgedraaid
    let calls = run.sim.phd2.as_ref().unwrap().calls();
    assert!(calls.iter().any(|c| c == "flip_calibration"), "{calls:?}");
    // centreren: A bij het begin en na de flip, B niet
    assert_eq!(finished_steps(&ev, Step::Centre), 2, "{log}");
    // ditheren: A elke 2 (na 2, 4, 6, 8; na de flip opnieuw geteld), B elke 3 (na 3)
    let dithers = finished_steps(&ev, Step::Dither);
    assert!((4..=5).contains(&dithers), "{dithers} dithers\n{log}");
    // geleid met een RMS per opname
    assert!(a.iter().all(|f| f.guide_rms.is_some()), "{log}");
    // darks: per combinatie (300 s ISO 800, 240 s ISO 1600) twee
    let darks: Vec<_> = fr.iter().filter(|f| f.kind == FrameKind::Dark).collect();
    assert_eq!(darks.len(), 4, "{log}");
    assert_eq!(files_under(&run.night_dir().join("DARK"), "fits").len(), 4);
    assert_eq!(
        files_under(&run.night_dir().join("Doel_A"), "fits").len(),
        10
    );
    // eindacties
    assert!(parked(&run), "{log}");
    assert_eq!(run.sim.hooks.processed.lock().unwrap().len(), 1);
    assert_eq!(run.sim.hooks.mails.lock().unwrap().len(), 1);
    let cp = nachtwacht_sequence::Checkpoint::load(&run.night_dir()).unwrap();
    assert!(cp.complete);
    assert!(run
        .night_dir()
        .join(nachtwacht_sequence::engine::LOG_FILE)
        .is_file());
}

/// Dither na elke derde light; zonder geleiden geen dither.
#[test]
fn dithering_follows_the_cadence_of_the_block() {
    let t0 = dusk();
    let run = rig(&sim_options(false, true), t0 - CDuration::minutes(2));
    let mut b = quick_block("Dither", ra_at(t0, -2.0), 40.0, 60.0, 7);
    b.options.dither_every = Some(3);
    let mut nb = quick_block("Ongeleid", ra_at(t0, -2.5), 35.0, 60.0, 4);
    nb.options.guide = false;
    nb.options.dither_every = Some(1);
    let plan = base_plan("dither").block(b).block(nb).build();
    let e = run.start(plan);
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    // 7 lights, dither na 3 en 6 (niet na de laatste: daarna komt er geen opname meer)
    let starts: Vec<usize> = ev
        .iter()
        .enumerate()
        .filter(|(_, x)| x.kind == EventKind::StepFinished(Step::Dither))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(starts.len(), 2, "{log}");
    // telkens na precies 3 opnames
    let saved_before = |i: usize| {
        ev[..i]
            .iter()
            .filter(|x| matches!(x.kind, EventKind::FrameSaved(_)))
            .count()
    };
    assert_eq!(saved_before(starts[0]), 3, "{log}");
    assert_eq!(saved_before(starts[1]), 6, "{log}");
    let calls = run.sim.phd2.as_ref().unwrap().calls();
    assert_eq!(
        calls.iter().filter(|c| *c == "dither").count(),
        2,
        "{calls:?}"
    );
    // het ongeleide blok: geen RMS, geen dither
    let fr = frames(&ev);
    assert!(fr
        .iter()
        .filter(|f| f.target == "Ongeleid")
        .all(|f| f.guide_rms.is_none()));
    assert_eq!(fr.iter().filter(|f| f.target == "Ongeleid").count(), 4);
}

/// De geleidester raakt kwijt tijdens opname 3: die opname wordt gemarkeerd en overgedaan,
/// het geleiden herstelt zich voor de volgende opname.
#[test]
fn lost_guiding_is_recovered_and_the_frame_retaken() {
    let t0 = dusk();
    let run = rig(&sim_options(false, true), t0 - CDuration::minutes(2));
    let g = run.sim.guider.clone().unwrap();
    let mut s = g.settings();
    s.recovery.wait_s = 5.0;
    g.set_settings(s);
    let plan = base_plan("ster kwijt")
        .block(quick_block("Kwijt", ra_at(t0, -2.0), 40.0, 120.0, 5))
        .build();
    let e = std::sync::Arc::new(run.start(plan));
    let fake = run.sim.phd2.as_ref().unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(60);
    let mut lost = false;
    let mut back = false;
    while !e.is_finished() && std::time::Instant::now() < end {
        let sn = e.snapshot();
        if !lost && sn.state == nachtwacht_sequence::RunState::Exposing && sn.frame == Some((3, 5))
        {
            // kwijt tot de sequencer zelf aan het herstellen begint: zo hangt de test niet af
            // van hoe snel de machine is (anders vindt PHD2 de ster soms vanzelf terug voordat
            // de opname klaar is, en is er geen herstelstap)
            fake.lose_star(u32::MAX);
            lost = true;
        }
        if lost && !back && sn.state == nachtwacht_sequence::RunState::Recovering {
            fake.lose_star(0);
            back = true;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (out, ev) = finish(&e, 30);
    let log = dump(&ev);
    assert!(lost && back, "{log}");
    assert_eq!(out, Outcome::Completed, "{log}");
    let fr = frames(&ev);
    let bad: Vec<_> = fr.iter().filter(|f| f.retaken).collect();
    assert_eq!(bad.len(), 1, "{log}");
    assert!(bad[0].guiding_lost, "{log}");
    assert_eq!(fr.iter().filter(|f| !f.retaken).count(), 5, "{log}");
    // de afgekeurde staat apart, de stapelaar ziet alleen de goede
    let set_dir = run.night_dir().join("Kwijt").join("LIGHT_120s_ISO800");
    assert_eq!(files_under(&set_dir, "fits").len(), 5);
    assert_eq!(
        std::fs::read_dir(set_dir.join(".afgekeurd"))
            .unwrap()
            .count(),
        1
    );
    // geleiden hersteld (PHD2 vond de ster terug of werd opnieuw gestart)
    assert!(finished_steps(&ev, Step::GuideRecovery) >= 1, "{log}");
    let snap = e.snapshot();
    assert_eq!(snap.frames_retaken, 1);
}

/// Een doel dat in het westen achter de balkonmuur zakt: het blok stopt, het volgende begint;
/// geen opname eindigt onder de muur.
#[test]
fn a_target_setting_behind_the_balcony_wall_ends_its_block() {
    let t0 = dusk();
    let mut o = sim_options(false, false);
    // muur van 28° in het westen (az 230–310), elders vrij
    o.site.horizon = vec![
        [0.0, 0.0],
        [220.0, 0.0],
        [230.0, 28.0],
        [310.0, 28.0],
        [320.0, 0.0],
    ];
    let run = rig(&o, t0 - CDuration::minutes(2));
    let ra_w = ra_at(t0, 3.0);
    let mut west = quick_block("West", ra_w, 15.0, 120.0, 1);
    west.options.repeat = true;
    west.options.guide = false;
    west.stop.min_altitude_deg = Some(10.0);
    let mut east = quick_block("Oost", ra_at(t0, -3.0), 40.0, 120.0, 2);
    east.options.guide = false;
    let plan = base_plan("zakken").block(west).block(east).build();
    let e = run.start(plan);
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let fr = frames(&ev);
    let w: Vec<_> = fr.iter().filter(|f| f.target == "West").collect();
    assert!(w.len() >= 2, "{log}");
    for f in &w {
        let end = f.start + CDuration::seconds(f.exposure_s as i64);
        let (alt, az) = o.site.alt_az(ra_w, 15.0, end);
        let wall = o.site.horizon_at(az).max(10.0);
        assert!(
            alt >= wall - 0.2,
            "opname eindigt op {alt:.1}° (muur {wall:.1}°)\n{log}"
        );
    }
    let snap = e.snapshot();
    let reason = snap.blocks[0].reason.clone().unwrap_or_default();
    assert!(reason.contains("stopvoorwaarde"), "{reason}\n{log}");
    assert_eq!(fr.iter().filter(|f| f.target == "Oost").count(), 2, "{log}");
}

/// Herhalen tot de dageraad: de nacht eindigt, de laatste opname is voor het einde klaar en de
/// montering wordt geparkeerd.
#[test]
fn dawn_ends_the_night_and_parks() {
    let dawn = night().astro_dawn.unwrap();
    let run = rig(&sim_options(false, true), dawn - CDuration::minutes(30));
    let mut b = quick_block("Tot de ochtend", ra_at(dawn, -1.0), 50.0, 180.0, 1);
    b.options.repeat = true;
    let plan = base_plan("dageraad")
        .night_end(TimePoint::at(TimeRef::AstronomicalDawn))
        .block(b)
        .build();
    let e = run.start(plan);
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let fr = frames(&ev);
    assert!(fr.len() >= 5, "{log}");
    let last = fr.last().unwrap();
    // De motor begint geen opname die volgens zijn eigen klok na de dageraad zou eindigen. De
    // simulator loopt hier 60× versneld: een hapering van één seconde op de testmachine tussen
    // die controle en het openen van de sluiter is een minuut simulatietijd. Vandaar de speling.
    assert!(
        last.start + CDuration::seconds(180) <= dawn + CDuration::seconds(120),
        "{log}"
    );
    assert!(
        ev.iter().any(|x| x.text.contains("De nacht is om")),
        "{log}"
    );
    assert!(parked(&run), "{log}");
    // geleiden gestopt
    let st = run.sim.guider.as_ref().unwrap().client().state();
    assert!(!st.is_guiding(), "{st:?}");
}

/// Pauzeren na de opname, hervatten, doel overslaan en daarna nu stoppen.
#[test]
fn pause_resume_skip_and_stop() {
    let t0 = dusk();
    let run = rig(&sim_options(false, true), t0 - CDuration::minutes(2));
    let mut a = quick_block("Eerst", ra_at(t0, -2.0), 40.0, 120.0, 1);
    a.options.repeat = true;
    let mut b = quick_block("Daarna", ra_at(t0, -3.0), 35.0, 120.0, 1);
    b.options.repeat = true;
    let plan = base_plan("bediening").block(a).block(b).build();
    let e = run.start(plan);
    let wait_for = |what: &str, f: &dyn Fn(&nachtwacht_sequence::Snapshot) -> bool| {
        let end = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let s = e.snapshot();
            if f(&s) {
                return s;
            }
            assert!(std::time::Instant::now() < end, "{what}: {:?}", s.state);
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    wait_for("twee opnames", &|s| s.frames_saved >= 2);
    e.pause();
    let p = wait_for("gepauzeerd", &|s| s.paused);
    assert_eq!(p.state, nachtwacht_sequence::RunState::Paused);
    let n = p.frames_saved;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        e.snapshot().frames_saved,
        n,
        "tijdens de pauze geen opnames"
    );
    e.resume();
    wait_for("verder", &|s| s.frames_saved >= n + 2);
    // overslaan tijdens een belichting
    wait_for("belichten", &|s| {
        s.state == nachtwacht_sequence::RunState::Exposing
    });
    e.skip_target();
    wait_for("tweede doel", &|s| {
        s.target.as_deref() == Some("Daarna") && s.frames_saved > n + 2
    });
    // nu stoppen, midden in een belichting
    wait_for("belichten", &|s| {
        s.state == nachtwacht_sequence::RunState::Exposing
    });
    e.stop_now();
    let (out, ev) = finish(&e, 30);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Stopped, "{log}");
    let snap = e.snapshot();
    assert!(
        snap.blocks[0]
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("overgeslagen"),
        "{log}"
    );
    assert!(parked(&run), "{log}");
    // de afgebroken belichting is niet bewaard: elke bewaarde opname is een volle
    for f in frames(&ev) {
        assert!((f.exposure_s - 120.0).abs() < 1e-6);
    }
    // gestopt is niet klaar: hervatten kan
    let cp = nachtwacht_sequence::Checkpoint::load(&run.night_dir()).unwrap();
    assert!(!cp.complete);
}

/// Na een "crash" halverwege een set: hervatten zonder dubbele opnames, ook als de stroom
/// precies tussen bewaren en checkpoint uitviel.
#[test]
fn resume_after_a_crash_does_not_repeat_frames() {
    let t0 = dusk();
    let run = rig(&sim_options(false, false), t0 - CDuration::minutes(2));
    let mut b = quick_block("Hervat", ra_at(t0, -2.0), 40.0, 120.0, 8);
    b.options.guide = false;
    let plan = base_plan("hervatten").block(b).build();
    let e = run.start(plan.clone());
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while e.snapshot().frames_saved < 3 {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    e.stop_now();
    let (out, _) = finish(&e, 30);
    assert_eq!(out, Outcome::Stopped);
    drop(e);
    let set_dir = run.night_dir().join("Hervat").join("LIGHT_120s_ISO800");
    let before = files_under(&set_dir, "fits");
    assert!(before.len() >= 3);
    // stroom weg tussen bewaren en checkpoint: een opname op schijf die het checkpoint niet kent
    let extra = set_dir.join("Hervat_2026-01-15_19-59-59_120s_ISO800.fits");
    std::fs::copy(&before[0], &extra).unwrap();
    let e = run.start(plan);
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert!(e.snapshot().resumed);
    assert!(ev.iter().any(|x| x.text.contains("tellen mee")), "{log}");
    let after = files_under(&set_dir, "fits");
    assert_eq!(after.len(), 8, "{after:?}\n{log}");
    // de tweede keer alleen de ontbrekende
    let new = frames(&ev).len();
    assert_eq!(new, 8 - before.len() - 1, "{log}");
    let cp = nachtwacht_sequence::Checkpoint::load(&run.night_dir()).unwrap();
    let files = &cp.blocks[0].fields[0].sets[0].files;
    assert_eq!(files.len(), 8);
    let mut uniq = files.clone();
    uniq.sort();
    uniq.dedup();
    assert_eq!(uniq.len(), 8);
    assert!(cp.complete);
    assert_eq!(cp.starts, 2);
}

/// Accu leeg: de nacht stopt volgens het beleid, met parkeren.
#[test]
fn low_camera_battery_aborts_and_parks() {
    let t0 = dusk();
    let run = rig(&sim_options(false, true), t0 - CDuration::minutes(2));
    run.sim.world.set_battery_pct(Some(25));
    let mut b = quick_block("Accu", ra_at(t0, -2.0), 40.0, 120.0, 1);
    b.options.repeat = true;
    let plan = base_plan("accu").block(b).build();
    let e = run.start(plan);
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while e.snapshot().frames_saved < 2 {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    run.sim.world.set_battery_pct(Some(10));
    let (out, ev) = finish(&e, 30);
    let log = dump(&ev);
    match &out {
        Outcome::Aborted(r) => assert!(r.contains("accu"), "{r}"),
        o => panic!("{o:?}\n{log}"),
    }
    assert!(
        ev.iter()
            .any(|x| x.text.contains("Accu van de camera op 25%")),
        "{log}"
    );
    assert!(parked(&run), "{log}");
    // met een volle accu kan dezelfde nacht verder
    let cp = nachtwacht_sequence::Checkpoint::load(&run.night_dir()).unwrap();
    assert!(!cp.complete && cp.end_done.is_empty(), "{cp:?}");
}

/// Schijf bijna vol met beleid "pauzeren": de engine pauzeert en gaat na hervatten verder.
#[test]
fn low_disk_space_pauses_when_the_policy_says_so() {
    let t0 = dusk();
    let mut run = rig(&sim_options(false, false), t0 - CDuration::minutes(2));
    let free = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(100_000_000_000));
    let f2 = free.clone();
    run.sim.rig.free_bytes =
        std::sync::Arc::new(move |_| Some(f2.load(std::sync::atomic::Ordering::SeqCst)));
    let mut b = quick_block("Schijf", ra_at(t0, -2.0), 40.0, 120.0, 4);
    b.options.guide = false;
    let mut plan = base_plan("schijf").block(b).build();
    plan.options.safety.on_disk_low = SafetyAction::Pause;
    let e = run.start(plan);
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while e.snapshot().frames_saved < 1 {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    free.store(1_000_000_000, std::sync::atomic::Ordering::SeqCst);
    while !e.snapshot().paused {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(e.snapshot().pause_reason.unwrap().contains("GB vrij"));
    free.store(100_000_000_000, std::sync::atomic::Ordering::SeqCst);
    e.resume();
    let (out, ev) = finish(&e, 30);
    assert_eq!(out, Outcome::Completed, "{}", dump(&ev));
    assert_eq!(frames(&ev).len(), 4);
}

/// Halverwege trekt er bewolking over: de bewolkte opnames tellen niet mee, de sequencer
/// wacht met proefopnames en gaat vanzelf verder als het opklaart, met een melding bij beide.
#[test]
fn clouds_pause_the_night_and_it_resumes_when_they_clear() {
    use nachtwacht_core::push::Event;
    let t0 = dusk();
    let o = sim_options(true, false);
    let run = rig(&o, t0 - CDuration::minutes(5));
    let mut plan = base_plan("wolken")
        .block(
            TargetBlock::new(Target::new("Doel W", ra_at(t0, -3.0), 40.0))
                .set(CaptureSet::lights(120.0, 10).iso(800))
                .options(TargetOptions {
                    centre: false,
                    guide: false,
                    dither_every: None,
                    ..TargetOptions::default()
                }),
        )
        .build();
    plan.options.clouds = CloudGuard {
        probe_every_s: 60.0,
        ..CloudGuard::default()
    };
    let e = run.start(plan);
    let end = std::time::Instant::now() + Duration::from_secs(120);
    let (mut clouded, mut cleared) = (false, false);
    while !e.is_finished() && std::time::Instant::now() < end {
        let fr = frames(&e.events_since(0));
        let good = fr.iter().filter(|f| !f.clouded).count();
        let bad = fr.iter().filter(|f| f.clouded).count();
        if !clouded && good >= 4 {
            run.sim.world.set_clouds(0.97);
            clouded = true;
        }
        if clouded && !cleared && bad >= 3 {
            run.sim.world.set_clouds(0.0);
            cleared = true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (out, ev) = finish(&e, 30);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert!(clouded && cleared, "{log}");
    let fr = frames(&ev);
    assert_eq!(fr.iter().filter(|f| !f.clouded).count(), 10, "{log}");
    let bad: Vec<_> = fr.iter().filter(|f| f.clouded).collect();
    assert!(bad.len() >= 3, "{log}");
    // bewolkte opnames staan opzij, niet tussen de lights
    for f in &bad {
        assert!(
            f.paths
                .iter()
                .all(|p| p.to_string_lossy().contains("afgekeurd")),
            "{:?}",
            f.paths
        );
    }
    assert!(
        log.contains("Bewolkt bij Doel W") && log.contains("Opgeklaard na"),
        "{log}"
    );
    assert!(
        ev.iter()
            .any(|x| x.kind == EventKind::State(nachtwacht_sequence::RunState::Clouds)),
        "{log}"
    );
    // meldingen: wolken (wachten en verder) en klaar; de draadjes krijgen even de tijd
    std::thread::sleep(Duration::from_millis(200));
    let pushes = run.sim.hooks.pushes.lock().unwrap().clone();
    let kinds: Vec<Event> = pushes.iter().map(|p| p.0).collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == Event::Clouds).count(),
        2,
        "{pushes:?}"
    );
    assert!(
        kinds.contains(&Event::Finished) && kinds.contains(&Event::Target),
        "{pushes:?}"
    );
}

/// Blijft het bewolkt, dan geeft de sequencer het doel na de ingestelde tijd op.
#[test]
fn lasting_clouds_give_up_on_the_target() {
    let t0 = dusk();
    let o = sim_options(true, false);
    let run = rig(&o, t0 - CDuration::minutes(5));
    let mut plan = base_plan("blijvend bewolkt")
        .block(
            TargetBlock::new(Target::new("Doel X", ra_at(t0, -3.0), 40.0))
                .set(CaptureSet::lights(120.0, 30).iso(800))
                .options(TargetOptions {
                    centre: false,
                    guide: false,
                    dither_every: None,
                    ..TargetOptions::default()
                }),
        )
        .build();
    plan.options.clouds = CloudGuard {
        probe_every_s: 60.0,
        give_up_min: Some(15.0),
        ..CloudGuard::default()
    };
    let e = run.start(plan);
    let end = std::time::Instant::now() + Duration::from_secs(120);
    let mut clouded = false;
    while !e.is_finished() && std::time::Instant::now() < end {
        if !clouded && frames(&e.events_since(0)).len() >= 4 {
            run.sim.world.set_clouds(0.97);
            clouded = true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (_, ev) = finish(&e, 30);
    let log = dump(&ev);
    assert!(log.contains("nog steeds bewolkt"), "{log}");
    let fr = frames(&ev);
    let good = fr.iter().filter(|f| !f.clouded).count();
    assert!((4..30).contains(&good), "{good}\n{log}");
    // ongeveer een kwartier wachten met een proef per drie minuten: een handvol, geen tientallen
    let bad = fr.iter().filter(|f| f.clouded).count();
    assert!((2..=8).contains(&bad), "{bad}\n{log}");
}
