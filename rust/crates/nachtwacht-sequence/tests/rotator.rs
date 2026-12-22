//! De rotator in de sequencer: na het centreren draait de camera naar de hoek van de
//! kadrering, en een nieuwe plate solve controleert het.

mod common;

use chrono::Duration as CDuration;
use common::*;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{Outcome, SimOptions, Step};
use nachtwacht_solve::framing::rotation_advice;

fn plan(want: f64) -> NightPlan {
    let mut t = Target::new("Doel R", ra_at(dusk(), -3.0), 40.0);
    t.camera_angle_deg = Some(want);
    base_plan("rotator")
        .block(
            TargetBlock::new(t)
                .set(CaptureSet::lights(60.0, 2).iso(800))
                .options(TargetOptions {
                    guide: false,
                    dither_every: None,
                    ..TargetOptions::default()
                }),
        )
        .build()
}

#[test]
fn the_rotator_turns_the_camera_to_the_framing_angle() {
    let o = SimOptions {
        rotator: true,
        ..sim_options(true, false)
    };
    let r = rig(&o, dusk() - CDuration::minutes(5));
    let e = r.start(plan(40.0));
    let (out, ev) = finish(&e, 240);
    let log = dump(&ev);
    assert!(matches!(out, Outcome::Completed), "{out:?}\n{log}");
    assert_eq!(finished_steps(&ev, Step::Rotator), 1, "{log}");
    assert!(failed_steps(&ev, Step::Rotator).is_empty(), "{log}");
    assert_eq!(frames(&ev).len(), 2, "{log}");
    // de rotator staat (na de sync op de gemeten hoek) op de gevraagde hoek, of 180° verder
    let st = r.sim.rig.hub.snapshot().rotator.unwrap().status.unwrap();
    assert!(
        rotation_advice(40.0, st.position_deg).abs() < 1.0,
        "{st:?}\n{log}"
    );
}

#[test]
fn without_a_rotator_the_angle_is_only_reported() {
    let r = rig(&sim_options(true, false), dusk() - CDuration::minutes(5));
    let e = r.start(plan(40.0));
    let (out, ev) = finish(&e, 240);
    let log = dump(&ev);
    assert!(matches!(out, Outcome::Completed), "{out:?}\n{log}");
    assert_eq!(finished_steps(&ev, Step::Rotator), 0, "{log}");
    assert!(log.contains("zonder rotator blijft hij zo"), "{log}");
}
