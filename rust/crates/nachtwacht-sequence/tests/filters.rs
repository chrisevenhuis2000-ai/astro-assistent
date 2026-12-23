//! Filters wisselen in de sequencer: het wiel draait naar het filter van de set, de focus
//! schuift mee met het verschil in focusoffset, en de naam staat in de header.

mod common;

use common::*;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{analyse, find_filter, Equipment, IssueLevel, Outcome, SimOptions, Step};

fn filter_set(name: &str, n: u32) -> CaptureSet {
    CaptureSet {
        filter: Some(name.into()),
        ..CaptureSet::lights(20.0, n).iso(800)
    }
}

fn block(filters: &[&str]) -> TargetBlock {
    let mut b = TargetBlock::new(Target::new("M31", ra_at(dusk(), 1.0), 40.0));
    for f in filters {
        b = b.set(filter_set(f, 2));
    }
    b.options(TargetOptions {
        centre: false,
        dither_every: Some(0),
        ..TargetOptions::default()
    })
}

fn with_wheel() -> SimOptions {
    SimOptions {
        filter_wheel: true,
        focuser: true,
        ..sim_options(false, false)
    }
}

#[test]
fn the_wheel_follows_the_sets_and_the_focus_follows_the_offsets() {
    let r = rig(&with_wheel(), dusk());
    let start_pos = r
        .sim
        .rig
        .hub
        .snapshot()
        .focuser
        .unwrap()
        .status
        .unwrap()
        .position;
    // "H-alpha" is dezelfde band als "Ha" in het wiel
    let plan = base_plan("filters")
        .block(block(&["R", "H-alpha", "B"]))
        .build();
    let e = r.start(plan);
    let (o, ev) = finish(&e, 240);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{}", dump(&ev));
    assert_eq!(frames(&ev).len(), 6, "{}", dump(&ev));
    // L → R, R → Ha, Ha → B: drie wissels
    assert_eq!(finished_steps(&ev, Step::Filter), 3, "{}", dump(&ev));
    let snap = r.sim.rig.hub.snapshot();
    let wheel = snap.filter_wheel.unwrap().status.unwrap();
    assert_eq!(wheel.position, Some(3), "het wiel staat op B");
    // focusoffsets van de simulator: L 0, R +10, Ha +40, B −15: samen −15 vanaf L
    let pos = snap.focuser.unwrap().status.unwrap().position;
    assert_eq!(pos - start_pos, -15, "{}", dump(&ev));
    // de naam van de set staat in de header en in de mapnaam
    let fits = files_under(&r.night_dir(), "fits");
    let ha: Vec<_> = fits
        .iter()
        .filter(|p| {
            let h = nachtwacht_imaging::fits::read_header(p).unwrap();
            h.get("FILTER").map(str::trim) == Some("H-alpha")
        })
        .collect();
    assert_eq!(ha.len(), 2, "{fits:?}");
}

#[test]
fn a_filter_that_is_not_in_the_wheel_skips_only_that_set() {
    let r = rig(&with_wheel(), dusk());
    let plan = base_plan("filters").block(block(&["G", "UHC"])).build();
    let e = r.start(plan);
    let (o, ev) = finish(&e, 240);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{}", dump(&ev));
    assert_eq!(frames(&ev).len(), 2, "{}", dump(&ev));
    assert!(
        dump(&ev).contains("Filter UHC zit niet in het filterwiel"),
        "{}",
        dump(&ev)
    );
}

#[test]
fn without_a_wheel_the_night_goes_on_and_says_so_once() {
    let r = rig(&sim_options(false, false), dusk());
    let plan = base_plan("filters").block(block(&["R", "G"])).build();
    let e = r.start(plan);
    let (o, ev) = finish(&e, 240);
    assert!(matches!(o, Outcome::Completed), "{o:?}\n{}", dump(&ev));
    assert_eq!(frames(&ev).len(), 4);
    assert_eq!(finished_steps(&ev, Step::Filter), 0);
    assert_eq!(
        dump(&ev).matches("geen filterwiel verbonden").count(),
        1,
        "{}",
        dump(&ev)
    );
}

#[test]
fn the_plan_check_knows_the_wheel() {
    let plan = base_plan("filters").block(block(&["R", "UHC"])).build();
    let none = Equipment::simulator();
    let rep = analyse(&plan, &site(), date(), &none, None, None);
    assert!(
        rep.issues
            .iter()
            .any(|i| i.level == IssueLevel::Warning && i.text.contains("geen filterwiel")),
        "{:?}",
        rep.issues
    );
    let wheel = Equipment {
        filter_wheel: true,
        filter_names: ["L", "R", "G", "B", "Ha"].map(String::from).to_vec(),
        ..Equipment::simulator()
    };
    let rep = analyse(&plan, &site(), date(), &wheel, None, None);
    let errors: Vec<_> = rep
        .issues
        .iter()
        .filter(|i| i.level == IssueLevel::Error)
        .collect();
    assert_eq!(errors.len(), 1, "{:?}", rep.issues);
    assert!(errors[0].text.contains("UHC"));
    // schrijfwijzen
    let names: Vec<String> = ["Lum", "Red", "H-alpha 7nm", "OIII"]
        .map(String::from)
        .to_vec();
    assert_eq!(find_filter(&names, "ha"), Some(2));
    assert_eq!(find_filter(&names, " oiii "), Some(3));
    assert_eq!(find_filter(&names, "L"), Some(0));
    assert_eq!(find_filter(&names, "SII"), None);
}
