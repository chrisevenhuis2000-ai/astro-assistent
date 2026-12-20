//! Het foutbeleid per stap, met een camera die belichtingen van 61 s laat mislukken.

mod common;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Duration as CDuration;
use common::*;
use nachtwacht_devices::sim::SimCamera;
use nachtwacht_devices::{
    Camera, CameraCaps, CameraStatus, Device, DeviceError, DeviceInfo, DeviceKind, Exposure, Frame,
};
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::{Outcome, Step};

/// Een simulatorcamera die belichtingen van precies 61 s weigert (zolang `fails` > 0; elke
/// weigering telt af, `u32::MAX` = altijd).
struct Flaky {
    inner: SimCamera,
    fails: Arc<AtomicU32>,
}

impl Device for Flaky {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Camera
    }
    fn connect(&mut self) -> nachtwacht_devices::Result<()> {
        self.inner.connect()
    }
    fn disconnect(&mut self) -> nachtwacht_devices::Result<()> {
        self.inner.disconnect()
    }
    fn is_connected(&mut self) -> nachtwacht_devices::Result<bool> {
        self.inner.is_connected()
    }
    fn info(&mut self) -> nachtwacht_devices::Result<DeviceInfo> {
        self.inner.info()
    }
}

impl Camera for Flaky {
    fn caps(&mut self) -> nachtwacht_devices::Result<CameraCaps> {
        self.inner.caps()
    }
    fn status(&mut self) -> nachtwacht_devices::Result<CameraStatus> {
        self.inner.status()
    }
    fn start_exposure(&mut self, e: &Exposure) -> nachtwacht_devices::Result<()> {
        if (e.seconds - 61.0).abs() < 1e-9 {
            let n = self.fails.load(Ordering::SeqCst);
            if n > 0 {
                if n != u32::MAX {
                    self.fails.store(n - 1, Ordering::SeqCst);
                }
                return Err(DeviceError::Io("sluiter klemt (test)".into()));
            }
        }
        self.inner.start_exposure(e)
    }
    fn abort_exposure(&mut self) -> nachtwacht_devices::Result<()> {
        self.inner.abort_exposure()
    }
    fn stop_exposure(&mut self) -> nachtwacht_devices::Result<()> {
        self.inner.stop_exposure()
    }
    fn download(&mut self) -> nachtwacht_devices::Result<Frame> {
        self.inner.download()
    }
    fn set_cooler(&mut self, on: bool, t: Option<f64>) -> nachtwacht_devices::Result<()> {
        self.inner.set_cooler(on, t)
    }
}

fn flaky_run(fails: u32) -> (Run, Arc<AtomicU32>) {
    let t0 = dusk();
    let run = rig(&sim_options(false, false), t0 - CDuration::minutes(2));
    let f = Arc::new(AtomicU32::new(fails));
    let hub = &run.sim.hub;
    hub.detach(DeviceKind::Camera);
    hub.attach_camera(Box::new(Flaky {
        inner: SimCamera::new(run.sim.world.clone()),
        fails: f.clone(),
    }));
    hub.connect_and_wait(DeviceKind::Camera, Duration::from_secs(10))
        .unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while hub.snapshot().camera.and_then(|c| c.caps).is_none() {
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(5));
    }
    (run, f)
}

fn two_blocks(policy: ErrorPolicy) -> NightPlan {
    let t0 = dusk();
    let mut a = quick_block("Klemt", ra_at(t0, -2.0), 40.0, 61.0, 3);
    a.options.guide = false;
    let mut b = quick_block("Goed", ra_at(t0, -2.5), 35.0, 60.0, 2);
    b.options.guide = false;
    let mut plan = base_plan("beleid").block(a).block(b).build();
    plan.options.errors.exposure = policy;
    plan
}

#[test]
fn retries_get_past_a_passing_failure() {
    let (run, fails) = flaky_run(2);
    let e = run.start(two_blocks(ErrorPolicy::new(3, OnFailure::AbortNight)));
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert_eq!(fails.load(Ordering::SeqCst), 0);
    assert_eq!(failed_steps(&ev, Step::Expose).len(), 2, "{log}");
    assert_eq!(frames(&ev).len(), 5, "{log}");
}

#[test]
fn skip_target_moves_on_to_the_next_block() {
    let (run, _) = flaky_run(u32::MAX);
    let e = run.start(two_blocks(ErrorPolicy::new(1, OnFailure::SkipTarget)));
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    let fr = frames(&ev);
    assert!(fr.iter().all(|f| f.target == "Goed"), "{log}");
    assert_eq!(fr.len(), 2);
    let snap = e.snapshot();
    assert!(
        snap.blocks[0]
            .reason
            .as_deref()
            .unwrap_or("")
            .contains("sluiter klemt"),
        "{log}"
    );
    // 1 + 1 poging
    let fails = failed_steps(&ev, Step::Expose);
    assert_eq!(fails.len(), 2, "{fails:?}");
    assert!(fails[1].starts_with("doel overslaan"), "{fails:?}");
}

#[test]
fn abort_night_parks_and_ends() {
    let (run, _) = flaky_run(u32::MAX);
    let e = run.start(two_blocks(ErrorPolicy::new(0, OnFailure::AbortNight)));
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    match &out {
        Outcome::Aborted(r) => assert!(r.contains("sluiter klemt"), "{r}"),
        o => panic!("{o:?}\n{log}"),
    }
    assert!(frames(&ev).is_empty(), "{log}");
    assert!(parked(&run), "{log}");
}

#[test]
fn continue_counts_the_frame_as_missing_and_goes_on() {
    let (run, _) = flaky_run(u32::MAX);
    let e = run.start(two_blocks(ErrorPolicy::new(0, OnFailure::Continue)));
    let (out, ev) = finish(&e, 60);
    let log = dump(&ev);
    assert_eq!(out, Outcome::Completed, "{log}");
    assert_eq!(failed_steps(&ev, Step::Expose).len(), 3, "{log}");
    assert_eq!(frames(&ev).len(), 2, "{log}");
    assert!(e.snapshot().blocks[0].reason.is_none());
}
