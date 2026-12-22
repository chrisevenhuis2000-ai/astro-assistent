//! Het flatpaneel in de sequencer: met een paneel met klep gaan flats en darks zonder vraag;
//! na de flats gaat de lamp uit en voor lights gaat de klep weer open.

mod common;

use common::*;
use nachtwacht_devices::{CoverState, FlatPanelStatus};
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{Outcome, SimOptions, Step};

fn set(kind: FrameKind, exp: f64, n: u32) -> CaptureSet {
    CaptureSet {
        kind,
        exposure_s: exp,
        count: n,
        ..CaptureSet::default()
    }
    .iso(800)
}

fn block(sets: Vec<CaptureSet>) -> TargetBlock {
    let mut b = TargetBlock::new(Target::new("M31", ra_at(dusk(), 1.0), 40.0));
    for s in sets {
        b = b.set(s);
    }
    b.options(TargetOptions {
        centre: false,
        dither_every: Some(0),
        ..TargetOptions::default()
    })
}

fn with_panel() -> SimOptions {
    SimOptions {
        flat_panel: true,
        ..sim_options(false, false)
    }
}

fn panel(r: &Run) -> FlatPanelStatus {
    r.sim.rig.hub.snapshot().flat_panel.unwrap().status.unwrap()
}

#[test]
fn flats_and_darks_run_without_a_question_when_there_is_a_panel() {
    let r = rig(&with_panel(), dusk());
    let plan = base_plan("paneel")
        .block(block(vec![
            set(FrameKind::Light, 20.0, 2),
            set(FrameKind::Flat, 0.02, 3),
            set(FrameKind::Dark, 20.0, 2),
        ]))
        .build();
    let e = r.start(plan);
    // niemand beantwoordt een vraag: `finish` wacht alleen
    let (o, ev) = finish(&e, 240);
    let log = dump(&ev);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{log}");
    assert!(!log.contains("Leg het flatpaneel"), "{log}");
    assert_eq!(frames(&ev).len(), 7, "{log}");
    assert!(finished_steps(&ev, Step::FlatPanel) >= 2, "{log}");
    // aan het eind: lamp uit, klep dicht gebleven na de darks
    let st = panel(&r);
    assert_eq!(st.brightness, 0, "{st:?}");
    assert_eq!(st.cover, CoverState::Closed, "{st:?}");
    // de flats zijn licht, de darks donker
    let mean = |k: FrameKind| {
        let v: Vec<f64> = frames(&ev)
            .iter()
            .filter(|f| f.kind == k)
            .map(|f| f.background_adu as f64)
            .collect();
        (v.len(), v.iter().sum::<f64>() / v.len().max(1) as f64)
    };
    let ((nf, f), (nd, d)) = (mean(FrameKind::Flat), mean(FrameKind::Dark));
    assert_eq!((nf, nd), (3, 2), "{log}");
    // (de camera heeft een offset van ruim 2000 ADU)
    assert!(f > d + 300.0, "flat {f} dark {d}\n{log}");
}

#[test]
fn the_cover_opens_again_for_lights_after_flats() {
    let r = rig(&with_panel(), dusk());
    let plan = base_plan("paneel-open")
        .block(block(vec![
            set(FrameKind::Flat, 0.02, 2),
            set(FrameKind::Light, 20.0, 2),
        ]))
        .build();
    let e = r.start(plan);
    let (o, ev) = finish(&e, 240);
    let log = dump(&ev);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{log}");
    assert!(log.contains("Flatpaneel uit, klep open"), "{log}");
    let st = panel(&r);
    assert_eq!(st.brightness, 0);
    assert_eq!(st.cover, CoverState::Open, "{st:?}");
    // de lights hebben sterren gezien
    let lights: Vec<_> = frames(&ev)
        .into_iter()
        .filter(|f| f.kind == FrameKind::Light)
        .collect();
    assert_eq!(lights.len(), 2);
    assert!(lights.iter().all(|f| f.stars > 3), "{lights:?}");
}

#[test]
fn darks_at_the_end_close_the_cover_instead_of_asking() {
    let r = rig(&with_panel(), dusk());
    let plan = base_plan("paneel-darks")
        .block(block(vec![set(FrameKind::Light, 20.0, 2)]))
        .end(EndActions {
            darks: Some(DarkSession {
                per_combination: 2,
                ..DarkSession::default()
            }),
            ..EndActions::default()
        })
        .build();
    let e = r.start(plan);
    let (o, ev) = finish(&e, 240);
    let log = dump(&ev);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{log}");
    assert!(!log.contains("Dek de telescoop af"), "{log}");
    assert!(log.contains("Klep dicht, lamp uit"), "{log}");
    assert_eq!(panel(&r).cover, CoverState::Closed);
    let darks = frames(&ev)
        .into_iter()
        .filter(|f| f.kind == FrameKind::Dark)
        .count();
    assert!(darks >= 2, "{log}");
}
