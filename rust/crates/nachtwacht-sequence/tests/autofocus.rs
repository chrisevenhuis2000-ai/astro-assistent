//! Scherpstellen in de nacht tegen de simulator: elke trigger (begin van het doel, na de
//! flip, elke N opnames, elke N minuten, temperatuur, HFR die oploopt), de vraag bij een
//! handmatige focuser, mislukken met het foutbeleid, de temperatuurcorrectie en het
//! proefdraaien. Alles op de versnelde klok; er wordt nooit op een vaste tijd gewacht.

mod common;

use std::time::{Duration, Instant};

use chrono::Duration as CDuration;
use common::*;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::planner::{analyse, Equipment, IssueLevel};
use nachtwacht_sequence::{dry_run, Engine, EventKind, Outcome, SeqEvent, SimOptions, Step};

fn af_options() -> SimOptions {
    SimOptions {
        focuser: true,
        ..sim_options(false, false)
    }
}

/// Alleen de genoemde triggers aan.
fn only(f: impl FnOnce(&mut AutofocusPlan)) -> AutofocusPlan {
    let mut a = AutofocusPlan {
        enabled: true,
        at_target_start: false,
        after_flip: false,
        every_frames: None,
        every_minutes: None,
        temp_delta_c: None,
        hfr_rise_pct: None,
        ..AutofocusPlan::default()
    };
    f(&mut a);
    a
}

fn block(name: &str, ra: f64, exp: f64, n: u32) -> TargetBlock {
    TargetBlock::new(Target::new(name, ra, 45.0))
        .set(CaptureSet::lights(exp, n).iso(800))
        .options(TargetOptions {
            centre: false,
            guide: false,
            dither_every: Some(0),
            ..TargetOptions::default()
        })
}

/// De redenen van de autofocusruns (tekst van "Autofocus: …").
fn af_starts(ev: &[SeqEvent]) -> Vec<String> {
    ev.iter()
        .filter(|e| e.kind == EventKind::StepStarted(Step::Autofocus))
        .map(|e| e.text.clone())
        .collect()
}

fn af_reports(ev: &[SeqEvent]) -> Vec<nachtwacht_devices::focus::AutofocusReport> {
    ev.iter()
        .filter_map(|e| match &e.kind {
            EventKind::Autofocus(r) => Some((**r).clone()),
            _ => None,
        })
        .collect()
}

/// Draai tot het eind en beantwoord vragen met `yes`.
fn run_answering(e: &Engine, yes: bool) -> (Outcome, Vec<SeqEvent>) {
    let end = Instant::now() + Duration::from_secs(240);
    while !e.is_finished() && Instant::now() < end {
        if let Some(p) = e.snapshot().prompt {
            e.confirm(p.id, yes);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    finish(e, 60)
}

#[test]
fn autofocus_at_target_start_and_after_the_flip() {
    let t0 = dusk();
    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    // 20 minuten voor de meridiaan: flip halverwege
    let ra = ra_at(t0, -0.33);
    let plan = base_plan("af flip")
        .block(block("Doel", ra, 300.0, 8))
        .autofocus(only(|a| {
            a.at_target_start = true;
            a.after_flip = true;
        }))
        .build();
    let e = run.start(plan);
    let (out, ev) = run_answering(&e, true);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let starts = af_starts(&ev);
    assert_eq!(starts.len(), 2, "{log}");
    assert!(starts[0].contains("begin van het doel"), "{log}");
    assert!(starts[1].contains("flip"), "{log}");
    // de run na de flip komt na de flip en voor de eerste opname daarna
    let flip_done = ev
        .iter()
        .position(|x| x.kind == EventKind::StepFinished(Step::Flip))
        .expect("flip");
    let af2 = ev
        .iter()
        .rposition(|x| x.kind == EventKind::StepStarted(Step::Autofocus))
        .unwrap();
    assert!(
        af2 < flip_done,
        "de run hoort binnen de flip (voor het geleiden): {log}"
    );
    let reps = af_reports(&ev);
    assert_eq!(reps.len(), 2);
    assert!(reps.iter().all(|r| r.success()), "{log}");
    assert_eq!(e.snapshot().autofocus_runs.len(), 2);
    assert!(e.snapshot().autofocus.is_none());
    assert_eq!(frames(&ev).len(), 8, "{log}");
}

#[test]
fn every_n_frames_and_every_n_minutes() {
    let t0 = dusk();
    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    let plan = base_plan("af elke")
        .block(block("Doel", ra_at(t0, -3.0), 120.0, 7))
        .autofocus(only(|a| a.every_frames = Some(3)))
        .build();
    let (out, ev) = finish(&run.start(plan), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    // na 3 en na 6 opnames
    let starts = af_starts(&ev);
    assert_eq!(starts.len(), 2, "{log}");
    assert!(starts.iter().all(|s| s.contains("3 opnames")), "{log}");

    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    let plan = base_plan("af minuten")
        .block(block("Doel", ra_at(t0, -3.0), 300.0, 6))
        .autofocus(only(|a| a.every_minutes = Some(12.0)))
        .build();
    let (out, ev) = finish(&run.start(plan), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let starts = af_starts(&ev);
    // 6 × 5 min: na ~12 en ~24 minuten (niet bij het begin)
    assert!((1..=3).contains(&starts.len()), "{log}");
    assert!(starts.iter().all(|s| s.contains("minuten")), "{log}");
}

#[test]
fn temperature_change_triggers_a_run() {
    let t0 = dusk();
    let o = SimOptions {
        temp_drift_c_per_h: -4.0,
        ..af_options()
    };
    let run = rig(&o, t0 - CDuration::minutes(5));
    let plan = base_plan("af temperatuur")
        .block(block("Doel", ra_at(t0, -3.0), 300.0, 8))
        .autofocus(only(|a| a.temp_delta_c = Some(1.0)))
        .build();
    let (out, ev) = finish(&run.start(plan), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let starts = af_starts(&ev);
    assert!(!starts.is_empty(), "{log}");
    assert!(starts.iter().all(|s| s.contains("temperatuur")), "{log}");
    // de runs melden een lagere temperatuur
    let reps = af_reports(&ev);
    let t: Vec<f64> = reps.iter().filter_map(|r| r.temperature_c).collect();
    assert!(t.windows(2).all(|w| w[1] < w[0] + 0.01), "{t:?}");
}

#[test]
fn rising_hfr_triggers_a_run_that_brings_it_back() {
    let t0 = dusk();
    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    let plan = base_plan("af hfr")
        .block(block("Doel", ra_at(t0, -3.0), 120.0, 20))
        .autofocus(only(|a| {
            a.at_target_start = true;
            a.hfr_rise_pct = Some(25.0);
            a.hfr_median_of = 2;
        }))
        .build();
    let e = run.start(plan);
    // na vier opnames: iemand stoot tegen de focuser
    let end = Instant::now() + Duration::from_secs(240);
    let mut bumped = false;
    while !e.is_finished() && Instant::now() < end {
        if !bumped && e.snapshot().frames_saved >= 4 {
            let p = run
                .sim
                .hub
                .snapshot()
                .focuser
                .and_then(|f| f.status)
                .unwrap()
                .position;
            run.sim.hub.focus_move_to(p + 4_000);
            bumped = true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert!(bumped);
    assert_eq!(out, Outcome::Completed, "{log}");
    let starts = af_starts(&ev);
    assert!(starts.len() >= 2, "{log}");
    assert!(starts[0].contains("begin"), "{log}");
    assert!(starts[1].contains("HFR"), "{log}");
    let reps = af_reports(&ev);
    assert!(reps[1].success(), "{log}");
    // de laatste opnames zijn weer scherp
    let fr = frames(&ev);
    let first = fr[1].hfr_px.unwrap();
    let last = fr.last().unwrap().hfr_px.unwrap();
    assert!(last < first * 1.3, "HFR {first} → {last}\n{log}");
}

#[test]
fn manual_focuser_asks_and_unattended_only_reports() {
    let t0 = dusk();
    let run = rig(&sim_options(false, false), t0 - CDuration::minutes(5));
    let plan = base_plan("af handmatig")
        .block(block("Doel", ra_at(t0, -3.0), 120.0, 3))
        .autofocus(only(|a| a.at_target_start = true))
        .build();
    let e = run.start(plan.clone());
    let (out, ev) = run_answering(&e, true);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let asked: Vec<_> = ev
        .iter()
        .filter_map(|x| match &x.kind {
            EventKind::Prompt(p) => Some(p.text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 1, "{log}");
    assert!(asked[0].contains("scherp"), "{log}");
    assert!(log.contains("Handmatig scherpgesteld"), "{log}");
    assert!(af_reports(&ev).is_empty());
    // onbemand: geen vraag, wel een melding, en de nacht gaat door
    let run = rig(&sim_options(false, false), t0 - CDuration::minutes(5));
    let mut p2 = plan;
    p2.options.unattended = true;
    let (out, ev) = finish(&run.start(p2), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert!(!ev.iter().any(|x| matches!(x.kind, EventKind::Prompt(_))));
    assert!(log.contains("Onbemand: overgeslagen"), "{log}");
    assert_eq!(frames(&ev).len(), 3);
}

#[test]
fn failed_run_follows_the_policy() {
    let t0 = dusk();
    // doorgaan: de opnames komen er toch
    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    run.sim.world.set_clouds(1.0);
    let plan = base_plan("af wolken")
        .block(block("Doel", ra_at(t0, -3.0), 60.0, 2))
        .autofocus(only(|a| a.at_target_start = true))
        .build();
    let start_pos = run
        .sim
        .hub
        .snapshot()
        .focuser
        .unwrap()
        .status
        .unwrap()
        .position;
    let (out, ev) = finish(&run.start(plan.clone()), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let reps = af_reports(&ev);
    assert_eq!(reps.len(), 1);
    assert!(!reps[0].success());
    assert_eq!(reps[0].final_position, start_pos);
    assert_eq!(failed_steps(&ev, Step::Autofocus).len(), 1, "{log}");
    assert_eq!(frames(&ev).len(), 2, "{log}");
    // doel overslaan
    let run = rig(&af_options(), t0 - CDuration::minutes(5));
    run.sim.world.set_clouds(1.0);
    let mut p2 = plan;
    p2.options.autofocus.on_failure = OnFailure::SkipTarget;
    let (out, ev) = finish(&run.start(p2), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert!(frames(&ev).is_empty(), "{log}");
}

#[test]
fn temperature_compensation_moves_the_focuser_between_frames() {
    let t0 = dusk();
    let o = SimOptions {
        temp_drift_c_per_h: -6.0,
        ..af_options()
    };
    let mut run = rig(&o, t0 - CDuration::minutes(5));
    run.sim.rig.focus.temp_comp.slope = Some(-20.0);
    run.sim.rig.focus.temp_comp.threshold_c = 0.5;
    let start = run
        .sim
        .hub
        .snapshot()
        .focuser
        .unwrap()
        .status
        .unwrap()
        .position;
    let mut plan = base_plan("af correctie")
        .block(block("Doel", ra_at(t0, -3.0), 300.0, 6))
        .build();
    plan.options.autofocus.temp_compensation = true;
    let (out, ev) = finish(&run.start(plan), 240);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let n = finished_steps(&ev, Step::FocusCompensation);
    assert!(n >= 2, "{log}");
    // kouder en een negatieve helling: de stand gaat omhoog
    let end = run
        .sim
        .hub
        .snapshot()
        .focuser
        .unwrap()
        .status
        .unwrap()
        .position;
    assert!(end > start, "{start} → {end}\n{log}");
}

#[test]
fn plan_check_and_round_trip() {
    let t0 = dusk();
    let mut plan = base_plan("af controle")
        .block(block("Doel", ra_at(t0, -3.0), 300.0, 6))
        .autofocus(AutofocusPlan {
            enabled: true,
            ..AutofocusPlan::default()
        })
        .build();
    // zonder motorfocuser: melding over handmatig scherpstellen
    let manual = Equipment {
        motor_focuser: false,
        ..Equipment::simulator()
    };
    let rep = analyse(&plan, &site(), date(), &manual, None, None);
    assert!(
        rep.issues
            .iter()
            .any(|i| i.text.contains("geen motorfocuser") && i.level == IssueLevel::Info),
        "{:?}",
        rep.issues
    );
    plan.options.unattended = true;
    let rep = analyse(&plan, &site(), date(), &manual, None, None);
    assert!(rep
        .issues
        .iter()
        .any(|i| i.text.contains("geen motorfocuser") && i.level == IssueLevel::Warning));
    // geen trigger
    plan.options.autofocus = AutofocusPlan {
        enabled: true,
        ..only(|_| {})
    };
    let rep = analyse(&plan, &site(), date(), &Equipment::simulator(), None, None);
    assert!(rep
        .issues
        .iter()
        .any(|i| i.text.contains("geen enkele trigger")));
    // bewaren en teruglezen met Nederlandse sleutels
    plan.options.autofocus = only(|a| {
        a.every_frames = Some(10);
        a.hfr_rise_pct = Some(20.0);
        a.pause_guiding = true;
    });
    let json = serde_json::to_value(&plan).unwrap();
    let af = &json["opties"]["scherpstellen"];
    assert_eq!(af["elke_opnames"], 10);
    assert_eq!(af["geleiden_pauzeren"], true);
    let back: NightPlan = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back.options.autofocus, plan.options.autofocus);
    // een ouder plan zonder scherpstellen: uit
    let mut old = json;
    old["opties"]
        .as_object_mut()
        .unwrap()
        .remove("scherpstellen");
    let back: NightPlan = serde_json::from_value(old).unwrap();
    assert!(!back.options.autofocus.enabled);
}

#[test]
fn dry_run_adds_a_focuser_when_the_plan_focuses() {
    let t0 = dusk();
    let plan = base_plan("af proef")
        .block(block("Doel", ra_at(t0, -3.0), 120.0, 2))
        .autofocus(only(|a| a.at_target_start = true))
        .build();
    let o = sim_options(false, false);
    let rep = dry_run(&plan, &o, |_| {}).unwrap();
    assert_eq!(rep.outcome, Some(Outcome::Completed));
    let reps = af_reports(&rep.events);
    assert_eq!(reps.len(), 1, "{}", dump(&rep.events));
    assert!(reps[0].success(), "{}", dump(&rep.events));
    assert!(reps[0].points.len() >= 5);
}
