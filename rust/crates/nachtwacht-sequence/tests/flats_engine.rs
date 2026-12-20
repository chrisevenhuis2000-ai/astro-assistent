//! De sequencer met automatische flats: na het bevestigen van het paneel zoekt hij zelf de
//! belichting (flats-assistent) en bewaart de flats in `FLAT_auto_…`; zonder "automatisch"
//! blijft het zoals vroeger (vaste tijd, alleen de vraag).

mod common;

use std::time::{Duration, Instant};

use common::*;
use nachtwacht_devices::canon::props::SHUTTER_TABLE;
use nachtwacht_devices::sim::SimFlat;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::Outcome;

fn flat_block(auto: bool) -> TargetBlock {
    let mut set = CaptureSet {
        kind: FrameKind::Flat,
        exposure_s: 1.0,
        count: 3,
        auto_exposure: auto,
        ..CaptureSet::default()
    };
    set = set.iso(800);
    TargetBlock::new(Target::new("M31", ra_at(dusk(), 1.0), 40.0))
        .set(set)
        .options(TargetOptions {
            centre: false,
            dither_every: Some(0),
            ..TargetOptions::default()
        })
}

fn run(auto: bool) -> (Run, Vec<nachtwacht_sequence::SeqEvent>, Outcome) {
    let r = rig(&sim_options(false, false), dusk());
    r.sim.world.set_flat(Some(SimFlat::default()));
    let plan = base_plan("flats").block(flat_block(auto)).build();
    let e = r.start(plan);
    // de vraag om het paneel beantwoorden
    let end = Instant::now() + Duration::from_secs(240);
    loop {
        let s = e.snapshot();
        if let Some(p) = s.prompt {
            e.confirm(p.id, true);
            break;
        }
        assert!(Instant::now() < end, "geen vraag: {:?}", s.state);
        assert!(e.wait(Duration::from_millis(20)).is_none(), "al klaar");
    }
    let (o, ev) = finish(&e, 240);
    (r, ev, o)
}

#[test]
fn auto_flats_find_their_exposure_after_the_prompt() {
    let (r, ev, o) = run(true);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{}", dump(&ev));
    let fr = frames(&ev);
    assert_eq!(fr.len(), 3, "{}", dump(&ev));
    let t = fr[0].exposure_s;
    assert!(
        SHUTTER_TABLE.iter().any(|x| (x.2 / t - 1.0).abs() < 1e-6),
        "{t}"
    );
    assert!(fr.iter().all(|f| (f.exposure_s - t).abs() < 1e-9));
    assert!(t < 0.5, "het paneel is fel: {t}");
    assert!(dump(&ev).contains("Belichting gevonden"), "{}", dump(&ev));
    let dir = r.night_dir().join("M31").join("FLAT_auto_ISO800");
    assert_eq!(files_under(&dir, "fits").len(), 3, "{}", dump(&ev));
}

#[test]
fn plain_flats_keep_the_fixed_exposure() {
    let (r, ev, o) = run(false);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{}", dump(&ev));
    let fr = frames(&ev);
    assert_eq!(fr.len(), 3);
    assert!(fr.iter().all(|f| (f.exposure_s - 1.0).abs() < 1e-9));
    assert!(!dump(&ev).contains("Belichting gevonden"));
    let dir = r.night_dir().join("M31").join("FLAT_1s_ISO800");
    assert_eq!(files_under(&dir, "fits").len(), 3);
}

#[test]
fn auto_flag_round_trips_and_is_absent_when_off() {
    let mut s = CaptureSet {
        kind: FrameKind::Flat,
        ..CaptureSet::default()
    };
    let j = serde_json::to_value(&s).unwrap();
    assert!(j.get("automatisch").is_none());
    s.auto_exposure = true;
    let j = serde_json::to_value(&s).unwrap();
    assert_eq!(j["automatisch"], true);
    let back: CaptureSet = serde_json::from_value(j).unwrap();
    assert!(back.auto_flat());
    assert_eq!(back.label(), "FLAT_auto_ISO800");
}
