//! Proefdraaien: een heel plan tegen de simulator, zoals `nachtwacht sequentie proef`.

mod common;

use common::*;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{dry_run, Outcome, SimOptions};

#[test]
fn dry_run_runs_a_plan_end_to_end() {
    let t0 = dusk();
    let out = tempfile::tempdir().unwrap();
    let o = SimOptions {
        start: Some(t0 - chrono::Duration::minutes(10)),
        output_root: Some(out.path().to_path_buf()),
        ..sim_options(false, true)
    };
    let plan = base_plan("proef")
        .block(quick_block("Proefdoel", ra_at(t0, -2.0), 40.0, 120.0, 3))
        .night_end(TimePoint::at(TimeRef::AstronomicalDusk).offset(60.0))
        .end(EndActions {
            darks: Some(DarkSession {
                per_combination: 1,
                ..DarkSession::default()
            }),
            ..EndActions::default()
        })
        .build();
    let mut live = 0;
    let r = dry_run(&plan, &o, |_| live += 1).unwrap();
    let lines = r.timeline(60);
    assert_eq!(r.outcome, Some(Outcome::Completed), "{}", lines.join("\n"));
    assert_eq!(live, r.events.len());
    assert_eq!(r.snapshot.frames_saved, 4); // 3 lights + 1 dark
    assert!(
        lines.iter().any(|l| l.contains("Opname 3/3")),
        "{}",
        lines.join("\n")
    );
    // tijden in plaatselijke tijd (UTC+1): astronomisch donker 18:59 in Amsterdam
    assert!(lines
        .iter()
        .any(|l| l.starts_with("18:5") || l.starts_with("19:")));
    let dir = r.night_dir.unwrap();
    assert!(dir.starts_with(out.path()));
    // de vraag om af te dekken is meteen beantwoord: 3 lights en 1 dark
    assert!(lines.iter().any(|l| l.contains("Dek de telescoop af")));
    assert_eq!(files_under(&dir, "fits").len(), 4, "{}", lines.join("\n"));
    assert!(dir.join(nachtwacht_sequence::engine::LOG_FILE).is_file());
    assert!(r.wall.as_secs() < 30);
}
