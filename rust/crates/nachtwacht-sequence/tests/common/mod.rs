//! Gedeelde hulp voor de sequencertests: een vaste winternacht in Amsterdam, doelen op een
//! gekozen uurhoek bij het begin van de nacht, en een engine tegen de simulator.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use nachtwacht_core::ephem;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{
    Engine, EventKind, NightTimes, Outcome, SeqEvent, SimOptions, SimRig, Site, StartOptions, Step,
};

pub fn date() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
}

pub fn site() -> Site {
    Site {
        lat_deg: 52.37,
        lon_deg: 4.90,
        elevation_m: 0.0,
        horizon: Vec::new(),
        min_altitude_deg: 10.0,
    }
}

pub fn night() -> NightTimes {
    NightTimes::compute(&site(), date(), Some(60))
}

/// Astronomische schemering van de testnacht.
pub fn dusk() -> DateTime<Utc> {
    night().astro_dusk.unwrap()
}

/// RA (uren, J2000 ≈ JNow op deze schaal) van een doel dat op `t` op uurhoek `ha_h` staat.
pub fn ra_at(t: DateTime<Utc>, ha_h: f64) -> f64 {
    let lst = ephem::last_deg(t, site().lon_deg) / 15.0;
    (lst - ha_h).rem_euclid(24.0)
}

pub struct Run {
    pub sim: SimRig,
    pub dir: tempfile::TempDir,
}

pub fn sim_options(solving: bool, guiding: bool) -> SimOptions {
    SimOptions {
        site: site(),
        night: Some(date()),
        solving,
        guiding,
        sensor: if solving { (1368, 912) } else { (228, 152) },
        jump_s: 30.0,
        clock_rate: 60.0,
        ..SimOptions::default()
    }
}

/// Een gesimuleerde opstelling waarvan de klok op `start` begint.
pub fn rig(o: &SimOptions, start: DateTime<Utc>) -> Run {
    Run {
        sim: SimRig::new(o, start).expect("simulator"),
        dir: tempfile::tempdir().unwrap(),
    }
}

impl Run {
    pub fn start(&self, plan: NightPlan) -> Engine {
        let opts = StartOptions {
            night: Some(date()),
            ..StartOptions::new(self.dir.path())
        };
        Engine::start(plan, self.sim.rig.clone(), opts)
    }

    pub fn night_dir(&self) -> PathBuf {
        self.dir.path().join("2026-01-15")
    }
}

/// Wacht tot de engine klaar is (hoogstens `secs` echte seconden) en geef alle gebeurtenissen.
pub fn finish(e: &Engine, secs: u64) -> (Outcome, Vec<SeqEvent>) {
    let o = e.wait(Duration::from_secs(secs)).unwrap_or_else(|| {
        let ev = e.events_since(0);
        let tail: Vec<String> = ev
            .iter()
            .rev()
            .take(40)
            .rev()
            .map(|e| e.text.clone())
            .collect();
        panic!(
            "engine niet klaar binnen {secs} s; laatste:\n{}",
            tail.join("\n")
        );
    });
    (o, e.events_since(0))
}

pub fn dump(ev: &[SeqEvent]) -> String {
    ev.iter()
        .filter(|e| !matches!(e.kind, EventKind::State(_)))
        .map(|e| format!("{} {}", e.time.format("%H:%M:%S"), e.text))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn frames(ev: &[SeqEvent]) -> Vec<nachtwacht_sequence::FrameRecord> {
    ev.iter()
        .filter_map(|e| match &e.kind {
            EventKind::FrameSaved(r) => Some((**r).clone()),
            _ => None,
        })
        .collect()
}

pub fn finished_steps(ev: &[SeqEvent], step: Step) -> usize {
    ev.iter()
        .filter(|e| e.kind == EventKind::StepFinished(step))
        .count()
}

pub fn failed_steps(ev: &[SeqEvent], step: Step) -> Vec<String> {
    ev.iter()
        .filter_map(|e| match &e.kind {
            EventKind::StepFailed { step: s, action } if *s == step => {
                Some(format!("{action}: {}", e.text))
            }
            _ => None,
        })
        .collect()
}

/// Bestanden (geen mappen met een punt) onder een map, recursief.
pub fn files_under(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == ext) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Een blok zonder centreren (snel), met geleiden.
pub fn quick_block(name: &str, ra_h: f64, dec: f64, exp: f64, n: u32) -> TargetBlock {
    TargetBlock::new(Target::new(name, ra_h, dec))
        .set(CaptureSet::lights(exp, n).iso(800))
        .options(TargetOptions {
            centre: false,
            dither_every: Some(0),
            ..TargetOptions::default()
        })
}

pub fn base_plan(name: &str) -> PlanBuilder {
    NightPlan::builder(name)
        .utc_offset_min(60)
        .not_before(TimePoint::at(TimeRef::AstronomicalDusk))
}

pub fn parked(r: &Run) -> bool {
    r.sim
        .hub
        .snapshot()
        .mount
        .and_then(|m| m.status)
        .is_some_and(|s| s.parked)
}
