use super::*;
use crate::sim::{SimCamera, SimConfig, SimFilterWheel, SimFocuser, SimMount, World};
use crate::{CameraState, Device, FocuserCaps, PierSide};
use crate::{CoverState, LightState};

fn fast_opts() -> HubOptions {
    HubOptions {
        poll_idle: Duration::from_millis(30),
        poll_busy: Duration::from_millis(15),
        poll_exposing: Duration::from_millis(10),
        reconnect_min: Duration::from_millis(40),
        reconnect_max: Duration::from_millis(200),
        ..HubOptions::default()
    }
}

fn world(time_scale: f64) -> World {
    World::new(SimConfig {
        sensor_width: 640,
        sensor_height: 480,
        focal_length_mm: 250.0,
        aperture_mm: 50.0,
        color: false,
        time_scale,
        ..SimConfig::default()
    })
}

const T: Duration = Duration::from_secs(10);

/// J2000-positie (uren, graden) die nu op uurhoek `ha_h` staat.
fn j2000_at(ha_h: f64, dec: f64) -> (f64, f64) {
    let now = Utc::now();
    let lst = ephem::last_deg(now, 4.90) / 15.0;
    jnow_to_j2000((lst - ha_h).rem_euclid(24.0), dec, now)
}

/// Meet hoe lang een aanroep duurt.
fn quick<R>(f: impl FnOnce() -> R) -> R {
    let t = Instant::now();
    let r = f();
    let el = t.elapsed();
    assert!(el < Duration::from_millis(50), "aanroep duurde {el:?}");
    r
}

fn wait_for(what: &str, timeout: Duration, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + timeout;
    while !f() {
        assert!(Instant::now() < end, "wachten op {what} duurde te lang");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn has_event(hub: &DeviceHub, part: &str) -> bool {
    hub.events_since(0).iter().any(|e| e.text.contains(part))
}

fn mount_hub(w: &World) -> DeviceHub {
    let hub = DeviceHub::with_options(fast_opts());
    hub.attach_mount(Box::new(SimMount::new(w.clone())));
    hub.connect_and_wait(DeviceKind::Mount, T).unwrap();
    hub
}

#[test]
fn slew_is_non_blocking_and_arrives() {
    let w = world(20.0);
    let hub = mount_hub(&w);
    let snap = hub.snapshot();
    let m = snap.mount.as_ref().unwrap();
    assert_eq!(m.state.conn, ConnState::Connected);
    assert!(m.caps.as_ref().unwrap().can_slew);
    assert!(m.state.info.as_ref().unwrap().name.contains("imulator"));
    assert!(m.status.as_ref().unwrap().parked);

    let cancel = CancelToken::new();
    quick(|| hub.unpark());
    let (ra, dec) = j2000_at(1.0, 60.0);
    quick(|| hub.slew_to_j2000(ra, dec));
    // tijdens het richten: alles blijft snel
    wait_for("richten", T, || {
        matches!(
            quick(|| hub.snapshot()).mount.unwrap().state.activity,
            Activity::Slewing { .. }
        )
    });
    quick(|| hub.set_tracking(true));
    hub.wait_idle(DeviceKind::Mount, T, &cancel).unwrap();
    let snap = hub.snapshot();
    let st = snap.mount.as_ref().unwrap().status.clone().unwrap();
    assert!(!st.slewing && st.tracking && st.pier_side == PierSide::East);
    let (jra, jdec) = snap.mount_j2000.unwrap();
    let sep = ephem::separation(
        Equatorial {
            ra: jra * 15.0,
            dec: jdec,
            dist_km: 0.0,
        },
        Equatorial {
            ra: ra * 15.0,
            dec,
            dist_km: 0.0,
        },
    );
    assert!(sep < 2.0 / 3600.0, "{}″ van het doel", sep * 3600.0);
    assert!(has_event(&hub, "Richten naar RA"));
    assert!(has_event(&hub, "staat op het doel"));
    // blokkerende variant
    let (ra2, dec2) = j2000_at(-1.0, 50.0);
    hub.slew_and_wait(ra2, dec2, T, &cancel).unwrap();
    assert_eq!(
        hub.snapshot().mount.unwrap().status.unwrap().pier_side,
        PierSide::West
    );
    let seq = hub.snapshot().event_seq;
    hub.park_and_wait(T, &cancel).unwrap();
    assert!(hub.snapshot().mount.unwrap().status.unwrap().parked);
    assert!(hub
        .events_since(seq)
        .iter()
        .any(|e| e.text.contains("geparkeerd")));
}

/// Na `slew_and_wait` mag de momentopname niet meer "richten" tonen: het antwoord komt pas
/// als de toestand is bijgewerkt (anders weigert een sync direct na het richten).
#[test]
fn snapshot_is_idle_as_soon_as_slew_and_wait_returns() {
    let w = world(600.0);
    let hub = mount_hub(&w);
    let cancel = CancelToken::new();
    hub.unpark();
    hub.wait_idle(DeviceKind::Mount, T, &cancel).unwrap();
    for i in 0..40 {
        let (ra, dec) = j2000_at(if i % 2 == 0 { 1.0 } else { 1.4 }, 45.0);
        hub.slew_and_wait(ra, dec, T, &cancel).unwrap();
        let m = hub.snapshot().mount.unwrap();
        assert_eq!(m.state.activity, Activity::Idle, "ronde {i}");
    }
}

/// Zodra de montering na een stop vrij is, zegt dezelfde momentopname ook niet meer "richt".
#[test]
fn snapshot_no_longer_slews_as_soon_as_a_stop_is_done() {
    let w = world(1.0);
    let hub = mount_hub(&w);
    hub.unpark();
    hub.wait_idle(DeviceKind::Mount, T, &CancelToken::new())
        .unwrap();
    for i in 0..40 {
        let (ra, dec) = j2000_at(if i % 2 == 0 { 3.0 } else { -3.0 }, 45.0);
        hub.slew_to_j2000(ra, dec);
        wait_for("richten", T, || {
            hub.snapshot().mount.unwrap().status.unwrap().slewing
        });
        hub.stop();
        let end = Instant::now() + T;
        loop {
            let m = hub.snapshot().mount.unwrap();
            if m.state.queued == 0 && m.state.activity == Activity::Idle {
                assert!(!m.status.unwrap().slewing, "ronde {i}");
                break;
            }
            assert!(Instant::now() < end, "stop niet gezien");
        }
    }
}

#[test]
fn slew_refused_when_parked_or_below_limit() {
    let w = world(20.0);
    let hub = mount_hub(&w);
    let cancel = CancelToken::new();
    let (ra, dec) = j2000_at(1.0, 60.0);
    // geparkeerd: duidelijke fout, niet zelf ontparkeren
    let e = hub.slew_and_wait(ra, dec, T, &cancel).unwrap_err();
    assert!(
        matches!(e, DeviceError::Invalid(ref t) if t.contains("geparkeerd")),
        "{e:?}"
    );
    assert!(hub.snapshot().mount.unwrap().status.unwrap().parked);
    hub.unpark();
    // onder de horizon (dec −60 komt in Amsterdam nooit op)
    let (ra, dec) = j2000_at(0.0, -60.0);
    let e = hub.slew_and_wait(ra, dec, T, &cancel).unwrap_err();
    assert!(matches!(e, DeviceError::Safety(_)), "{e:?}");
    assert!(has_event(&hub, "Richten geweigerd"));
    // net boven de horizon maar onder een horizonprofiel van 40°
    hub.set_safety_limits(SafetyLimits {
        horizon: vec![[0.0, 40.0], [180.0, 40.0]],
        ..SafetyLimits::default()
    });
    let (ra, dec) = j2000_at(0.0, 0.0); // ~37,6° hoog in het zuiden
    let e = hub.slew_and_wait(ra, dec, T, &cancel).unwrap_err();
    assert!(matches!(e, DeviceError::Safety(_)), "{e:?}");
    let snap = hub.snapshot();
    assert!(snap.mount.unwrap().state.last_error.unwrap().contains("40"));
    assert_eq!(snap.safety.horizon.len(), 2);
}

#[test]
fn tracking_below_limit_is_stopped() {
    let w = world(20.0);
    let hub = mount_hub(&w);
    let cancel = CancelToken::new();
    hub.unpark();
    let (ra, dec) = j2000_at(2.0, 20.0);
    hub.slew_and_wait(ra, dec, T, &cancel).unwrap();
    assert!(hub.snapshot().mount.unwrap().status.unwrap().tracking);
    let alt = hub
        .snapshot()
        .mount
        .unwrap()
        .status
        .unwrap()
        .alt_deg
        .unwrap();
    // de grens komt boven de montering te liggen: bij de volgende statusvraag stopt de hub hem
    hub.set_safety_limits(SafetyLimits {
        min_altitude_deg: alt + 1.0,
        ..SafetyLimits::default()
    });
    wait_for("veiligheidsstop", T, || has_event(&hub, "Veiligheidsstop"));
    wait_for("volgen uit", T, || {
        !hub.snapshot().mount.unwrap().status.unwrap().tracking
    });
    let ev = hub.events_since(0);
    assert!(ev
        .iter()
        .any(|e| e.level == EventLevel::Error && e.text.contains("Veiligheidsstop")));
    // handmatig bewegen naar beneden onder de grens wordt ook gestopt
    hub.set_safety_limits(SafetyLimits {
        min_altitude_deg: alt - 2.0,
        ..SafetyLimits::default()
    });
    let seq = hub.snapshot().event_seq;
    hub.nudge(Axis::Dec, -0.2);
    wait_for("tweede stop", T, || {
        hub.events_since(seq)
            .iter()
            .any(|e| e.text.contains("Veiligheidsstop"))
    });
    wait_for("assen stil", T, || {
        let s = hub.snapshot().mount.unwrap();
        !s.status.unwrap().slewing && s.state.activity == Activity::Idle
    });
}

/// Montering die elke opdracht traag uitvoert en bijhoudt wat er gebeurde.
struct SlowMount {
    inner: SimMount,
    calls: Arc<Mutex<Vec<&'static str>>>,
}

impl Device for SlowMount {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Mount
    }
    fn connect(&mut self) -> Result<()> {
        self.inner.connect()
    }
    fn disconnect(&mut self) -> Result<()> {
        self.inner.disconnect()
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.inner.is_connected()
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        self.inner.info()
    }
}

impl Mount for SlowMount {
    fn caps(&mut self) -> Result<MountCaps> {
        self.inner.caps()
    }
    fn status(&mut self) -> Result<MountStatus> {
        self.inner.status()
    }
    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        lock(&self.calls).push("slew");
        std::thread::sleep(Duration::from_millis(150));
        self.inner.slew_to(ra_h, dec_deg)
    }
    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.inner.sync_to(ra_h, dec_deg)
    }
    fn abort_slew(&mut self) -> Result<()> {
        lock(&self.calls).push("abort");
        self.inner.abort_slew()
    }
    fn set_tracking(&mut self, on: bool) -> Result<()> {
        lock(&self.calls).push("tracking");
        self.inner.set_tracking(on)
    }
    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        self.inner.set_tracking_rate(rate)
    }
    fn park(&mut self) -> Result<()> {
        self.inner.park()
    }
    fn unpark(&mut self) -> Result<()> {
        self.inner.unpark()
    }
    fn find_home(&mut self) -> Result<()> {
        self.inner.find_home()
    }
    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        self.inner.move_axis(axis, rate_deg_s)
    }
    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        self.inner.pulse_guide(dir, ms)
    }
    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide> {
        self.inner.destination_pier_side(ra_h, dec_deg)
    }
    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()> {
        self.inner.set_site(lat_deg, lon_deg, elevation_m)
    }
    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        self.inner.set_utc(t)
    }
}

#[test]
fn stop_jumps_the_queue_and_cancels_queued_motion() {
    let w = world(1.0);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let hub = DeviceHub::with_options(fast_opts());
    hub.attach_mount(Box::new(SlowMount {
        inner: SimMount::new(w.clone()),
        calls: calls.clone(),
    }));
    hub.connect_and_wait(DeviceKind::Mount, T).unwrap();
    hub.unpark();
    let (ra, dec) = j2000_at(1.0, 60.0);
    let t0 = Instant::now();
    quick(|| {
        hub.slew_to_j2000(ra, dec);
        hub.set_tracking(true);
        hub.slew_to_j2000(ra, dec + 1.0);
        hub.slew_to_j2000(ra, dec + 2.0);
    });
    // de eerste slew is al bezig (150 ms); de stop moet direct daarna komen
    std::thread::sleep(Duration::from_millis(30));
    quick(|| hub.stop());
    wait_for("stop", T, || lock(&calls).contains(&"abort"));
    assert!(
        t0.elapsed() < Duration::from_millis(400),
        "stop pas na {:?}",
        t0.elapsed()
    );
    hub.wait_idle(DeviceKind::Mount, T, &CancelToken::new())
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // geen slews meer na de stop; de niet-bewegende opdracht (volgen) blijft wel staan
    assert_eq!(*lock(&calls), vec!["slew", "abort", "tracking"]);
    assert!(has_event(&hub, "geschrapt"));
    let snap = hub.snapshot();
    assert!(!snap.mount.unwrap().status.unwrap().slewing);
}

#[test]
fn stop_sent_just_before_drop_still_reaches_the_mount() {
    let w = world(1.0);
    let calls = Arc::new(Mutex::new(Vec::new()));
    let hub = DeviceHub::with_options(fast_opts());
    hub.attach_mount(Box::new(SlowMount {
        inner: SimMount::new(w.clone()),
        calls: calls.clone(),
    }));
    hub.connect_and_wait(DeviceKind::Mount, T).unwrap();
    hub.unpark();
    hub.wait_idle(DeviceKind::Mount, T, &CancelToken::new())
        .unwrap();
    let (ra, dec) = j2000_at(1.0, 60.0);
    // de thread zit 150 ms in slew_to; daarachter een volgopdracht, dan de stop
    hub.slew_to_j2000(ra, dec);
    std::thread::sleep(Duration::from_millis(30));
    hub.set_tracking(false);
    hub.stop();
    drop(hub);
    // de stop kwam nog aan, de volgopdracht verviel, en niets bewoog daarna
    assert_eq!(*lock(&calls), vec!["slew", "abort"]);
}

/// Focuser die op bevel onbereikbaar wordt.
struct FlakyFocuser {
    inner: SimFocuser,
    fail: Arc<AtomicBool>,
}

impl FlakyFocuser {
    fn check(&self) -> Result<()> {
        if self.fail.load(Ordering::SeqCst) {
            Err(DeviceError::Io("kabel los".into()))
        } else {
            Ok(())
        }
    }
}

impl Device for FlakyFocuser {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Focuser
    }
    fn connect(&mut self) -> Result<()> {
        self.check()?;
        self.inner.connect()
    }
    fn disconnect(&mut self) -> Result<()> {
        self.inner.disconnect()
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.check()?;
        self.inner.is_connected()
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        self.check()?;
        self.inner.info()
    }
}

impl Focuser for FlakyFocuser {
    fn caps(&mut self) -> Result<FocuserCaps> {
        self.check()?;
        self.inner.caps()
    }
    fn status(&mut self) -> Result<FocuserStatus> {
        self.check()?;
        self.inner.status()
    }
    fn move_to(&mut self, position: i32) -> Result<()> {
        self.check()?;
        self.inner.move_to(position)
    }
    fn halt(&mut self) -> Result<()> {
        self.check()?;
        self.inner.halt()
    }
    fn set_temp_comp(&mut self, on: bool) -> Result<()> {
        self.check()?;
        self.inner.set_temp_comp(on)
    }
}

#[test]
fn connection_loss_goes_to_error_and_reconnects() {
    let w = world(20.0);
    let fail = Arc::new(AtomicBool::new(false));
    let hub = DeviceHub::with_options(fast_opts());
    hub.attach_focuser(Box::new(FlakyFocuser {
        inner: SimFocuser::new(w.clone()),
        fail: fail.clone(),
    }));
    hub.connect_and_wait(DeviceKind::Focuser, T).unwrap();
    hub.focus_move_and_wait(26_000, T, &CancelToken::new())
        .unwrap();
    assert_eq!(
        hub.snapshot().focuser.unwrap().status.unwrap().position,
        26_000
    );

    fail.store(true, Ordering::SeqCst);
    wait_for("fout", T, || {
        matches!(
            hub.snapshot().focuser.unwrap().state.conn,
            ConnState::Error(_)
        )
    });
    let s = hub.snapshot().focuser.unwrap().state;
    assert!(s.next_reconnect.is_some());
    assert!(s.failed_polls >= 3);
    assert!(has_event(&hub, "verbinding verloren"));
    // opdrachten zonder verbinding: nette fout
    let e = hub
        .focus_move_and_wait(25_000, T, &CancelToken::new())
        .unwrap_err();
    assert!(matches!(e, DeviceError::NotConnected(_)), "{e:?}");
    wait_for("pogingen", T, || {
        hub.snapshot().focuser.unwrap().state.reconnect_attempts >= 2
    });
    assert!(has_event(&hub, "opnieuw verbinden mislukt"));

    fail.store(false, Ordering::SeqCst);
    wait_for("hersteld", T, || {
        hub.snapshot().focuser.unwrap().state.conn == ConnState::Connected
    });
    assert!(has_event(&hub, "verbinding hersteld"));
    let s = hub.snapshot().focuser.unwrap().state;
    assert_eq!((s.reconnect_attempts, s.next_reconnect), (0, None));
    // gewoon verbreken: geen automatische pogingen
    hub.disconnect(DeviceKind::Focuser);
    wait_for("verbroken", T, || {
        hub.snapshot().focuser.unwrap().state.conn == ConnState::Disconnected
    });
}

fn camera_hub(w: &World) -> DeviceHub {
    let hub = DeviceHub::with_options(fast_opts());
    hub.attach_mount(Box::new(SimMount::new(w.clone())));
    hub.attach_camera(Box::new(SimCamera::new(w.clone())));
    hub.attach_focuser(Box::new(SimFocuser::new(w.clone())));
    hub.attach_filter_wheel(Box::new(SimFilterWheel::new(w.clone())));
    hub.attach_rotator(Box::new(crate::sim::SimRotator::new(w.clone())));
    hub.attach_flat_panel(Box::new(crate::sim::SimFlatPanel::new(w.clone())));
    for k in DeviceKind::ALL {
        hub.connect_and_wait(k, T).unwrap();
    }
    hub
}

#[test]
fn expose_hands_over_the_frame() {
    let w = world(20.0);
    let hub = camera_hub(&w);
    let cancel = CancelToken::new();
    assert!(hub.snapshot().camera.unwrap().caps.unwrap().width == 640);
    quick(|| {
        hub.expose(Exposure {
            seconds: 4.0,
            ..Exposure::default()
        })
    });
    wait_for("belichten", T, || {
        matches!(
            quick(|| hub.snapshot()).camera.unwrap().state.activity,
            Activity::Exposing { seconds, .. } if seconds == 4.0
        )
    });
    // tijdens de belichting gaan andere apparaten gewoon door
    hub.set_filter_and_wait(2, T, &cancel).unwrap();
    assert_eq!(
        hub.snapshot()
            .filter_wheel
            .unwrap()
            .status
            .unwrap()
            .position,
        Some(2)
    );
    hub.wait_idle(DeviceKind::Camera, T, &cancel).unwrap();
    let snap = hub.snapshot();
    assert_eq!(snap.frame_count, 1);
    let f = hub.take_frame().unwrap();
    assert_eq!((f.width, f.height, f.exposure_s), (640, 480, 4.0));
    assert!(hub.take_frame().is_none());
    assert!(has_event(&hub, "Beeld binnen"));
    // blokkerend
    let f = hub
        .expose_and_wait(
            Exposure {
                seconds: 1.0,
                light: false,
                ..Exposure::default()
            },
            &cancel,
        )
        .unwrap();
    assert!(!f.light);
    assert_eq!(hub.snapshot().frame_count, 2);
    assert!(Arc::ptr_eq(&f, &hub.latest_frame().unwrap()));
    // fout van de driver komt terug
    let e = hub
        .expose_and_wait(
            Exposure {
                bin: 9,
                ..Exposure::default()
            },
            &cancel,
        )
        .unwrap_err();
    assert!(matches!(e, DeviceError::Invalid(_)));
    // afbreken via het token breekt de belichting af
    let c2 = CancelToken::new();
    let c3 = c2.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        c3.cancel();
    });
    let e = hub
        .expose_and_wait(
            Exposure {
                seconds: 60.0,
                ..Exposure::default()
            },
            &c2,
        )
        .unwrap_err();
    t.join().unwrap();
    assert!(matches!(e, DeviceError::Cancelled(_)));
    hub.wait_idle(DeviceKind::Camera, T, &cancel).unwrap();
    assert_eq!(hub.snapshot().frame_count, 2);
    assert!(has_event(&hub, "Belichting afgebroken"));
}

#[test]
fn stop_all_stops_everything() {
    let w = world(1.0);
    let hub = camera_hub(&w);
    hub.unpark();
    let (ra, dec) = j2000_at(-3.0, 10.0);
    quick(|| {
        hub.slew_to_j2000(ra, dec);
        hub.expose(Exposure {
            seconds: 30.0,
            ..Exposure::default()
        });
        hub.focus_move_to(40_000);
    });
    wait_for("alles bezig", T, || {
        let s = hub.snapshot();
        matches!(s.mount.unwrap().state.activity, Activity::Slewing { .. })
            && matches!(s.camera.unwrap().state.activity, Activity::Exposing { .. })
            && matches!(
                s.focuser.unwrap().state.activity,
                Activity::MovingFocuser { .. }
            )
    });
    quick(|| hub.stop_all());
    let cancel = CancelToken::new();
    for k in [DeviceKind::Mount, DeviceKind::Camera, DeviceKind::Focuser] {
        hub.wait_idle(k, Duration::from_secs(1), &cancel).unwrap();
    }
    std::thread::sleep(Duration::from_millis(80));
    let s = hub.snapshot();
    assert!(!s.mount.unwrap().status.unwrap().slewing);
    assert!(!s.focuser.unwrap().status.unwrap().moving);
    assert_eq!(s.camera.unwrap().status.unwrap().state, CameraState::Idle);
    assert_eq!(s.frame_count, 0);
    assert!(has_event(&hub, "Noodstop"));
}

#[test]
fn drop_does_not_hang_and_detach_works() {
    let w = world(1.0);
    let hub = camera_hub(&w);
    hub.expose(Exposure {
        seconds: 60.0,
        ..Exposure::default()
    });
    wait_for("belichten", T, || {
        matches!(
            hub.snapshot().camera.unwrap().state.activity,
            Activity::Exposing { .. }
        )
    });
    hub.detach(DeviceKind::FilterWheel);
    assert!(hub.snapshot().filter_wheel.is_none());
    assert!(!hub.is_attached(DeviceKind::FilterWheel));
    let e = hub
        .set_filter_and_wait(1, T, &CancelToken::new())
        .unwrap_err();
    assert!(matches!(e, DeviceError::NotConnected(_)));
    let t = Instant::now();
    drop(hub);
    assert!(
        t.elapsed() < Duration::from_millis(500),
        "opruimen duurde {:?}",
        t.elapsed()
    );
}

#[test]
fn coordinate_round_trip_and_formatting() {
    let t = Utc::now();
    for (ra, dec) in [(5.5, 22.0), (0.01, -89.5), (12.0, 0.0), (23.99, 89.9)] {
        let (nra, ndec) = j2000_to_jnow(ra, dec, t);
        let (bra, bdec) = jnow_to_j2000(nra, ndec, t);
        let sep = ephem::separation(
            Equatorial {
                ra: bra * 15.0,
                dec: bdec,
                dist_km: 0.0,
            },
            Equatorial {
                ra: ra * 15.0,
                dec,
                dist_km: 0.0,
            },
        );
        assert!(sep * 3600.0 < 0.01, "{ra} {dec}: {}″", sep * 3600.0);
    }
    assert_eq!(fmt_ra(5.5884), "05u35m18s");
    assert_eq!(fmt_dec(-5.39), "-05°23′24″");
    assert_eq!(fmt_ra(23.99999), "00u00m00s");
}

#[test]
fn hub_and_world_are_shareable_between_threads() {
    fn shareable<T: Send + Sync>() {}
    shareable::<DeviceHub>();
    shareable::<HubSnapshot>();
    shareable::<World>();
    shareable::<CancelToken>();
}

#[test]
fn rotator_turns_the_image_and_sync_sets_the_sky_angle() {
    let w = world(20.0);
    let hub = camera_hub(&w);
    let cancel = CancelToken::new();
    let rot0 = w.true_pointing().image_rotation_deg;
    hub.rotate_and_wait(40.0, T, &cancel).unwrap();
    let st = hub.snapshot().rotator.unwrap().status.unwrap();
    assert!((st.position_deg - 40.0).abs() < 0.5, "{st:?}");
    assert!(!st.moving);
    // het beeld draait mee
    let turned = crate::angle_diff(w.true_pointing().image_rotation_deg, rot0);
    assert!((turned - 40.0).abs() < 0.5, "{turned}");
    // de kortste weg: van 40° naar 350° is 50° terug, niet 310° vooruit
    hub.rotate_and_wait(350.0, T, &cancel).unwrap();
    let st = hub.snapshot().rotator.unwrap().status.unwrap();
    assert!(
        crate::angle_diff(st.position_deg, 350.0).abs() < 0.5,
        "{st:?}"
    );
    // sync: de stand heet voortaan 100°, mechanisch verandert er niets
    hub.rotator_sync_and_wait(100.0, T, &cancel).unwrap();
    wait_for("sync", T, || {
        let s = hub.snapshot().rotator.unwrap().status.unwrap();
        (s.position_deg - 100.0).abs() < 0.5
    });
    let st = hub.snapshot().rotator.unwrap().status.unwrap();
    assert!(
        crate::angle_diff(st.mechanical_deg.unwrap(), 350.0).abs() < 0.5,
        "{st:?}"
    );
    // stoppen breekt een lopende draai af
    quick(|| hub.rotate_to(280.0));
    wait_for("draaien", T, || {
        matches!(
            hub.snapshot().rotator.unwrap().state.activity,
            Activity::Rotating { .. }
        )
    });
    hub.rotator_halt();
    wait_for("gestopt", T, || {
        let v = hub.snapshot().rotator.unwrap();
        v.state.activity == Activity::Idle && !v.status.unwrap().moving
    });
    let st = hub.snapshot().rotator.unwrap().status.unwrap();
    assert!(
        crate::angle_diff(st.position_deg, 280.0).abs() > 1.0,
        "{st:?}"
    );
}

#[test]
fn flat_panel_lights_the_frame_and_the_cover_makes_it_dark() {
    let w = world(20.0);
    let hub = camera_hub(&w);
    let cancel = CancelToken::new();
    let median = |hub: &DeviceHub| {
        let f = hub
            .expose_and_wait(
                Exposure {
                    seconds: 0.01,
                    ..Exposure::default()
                },
                &cancel,
            )
            .unwrap();
        let mut v: Vec<u16> = f.data.iter().copied().step_by(7).collect();
        v.sort_unstable();
        v[v.len() / 2] as f64
    };
    let st = hub.snapshot().flat_panel.unwrap().status.unwrap();
    assert_eq!(st.cover, CoverState::Open);
    assert_eq!(st.light, LightState::Off);
    // klep dicht: donker (alleen de bias)
    hub.panel_cover_and_wait(false, T, &cancel).unwrap();
    assert_eq!(
        hub.snapshot().flat_panel.unwrap().status.unwrap().cover,
        CoverState::Closed
    );
    let dark = median(&hub);
    // lamp aan: veel licht, en de helft van de helderheid geeft ongeveer de helft
    hub.panel_light_and_wait(Some(200), T, &cancel).unwrap();
    let st = hub.snapshot().flat_panel.unwrap().status.unwrap();
    assert_eq!((st.light, st.brightness), (LightState::Ready, 200));
    let bright = median(&hub);
    hub.panel_light_and_wait(Some(100), T, &cancel).unwrap();
    let half = median(&hub);
    assert!(bright - dark > 200.0, "{dark} {bright}");
    let ratio = (half - dark) / (bright - dark);
    assert!((ratio - 0.5).abs() < 0.1, "{dark} {half} {bright}");
    // te fel gevraagd: begrensd op het maximum
    hub.panel_light_and_wait(Some(100_000), T, &cancel).unwrap();
    assert_eq!(
        hub.snapshot()
            .flat_panel
            .unwrap()
            .status
            .unwrap()
            .brightness,
        crate::sim::SIM_PANEL_MAX
    );
    // uit en open: de hemel is terug
    hub.panel_light_and_wait(None, T, &cancel).unwrap();
    hub.panel_cover_and_wait(true, T, &cancel).unwrap();
    assert!(w.flat_brightness().is_none());
}
