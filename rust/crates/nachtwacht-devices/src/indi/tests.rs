//! Tests tegen de nagebootste INDI-server (`fake.rs`), en tegen een echte `indiserver` met
//! de simulators van INDI als die draait (`NACHTWACHT_INDI_LIVE=host:poort`; anders worden
//! de `live_…`-tests overgeslagen).

use std::time::{Duration, Instant};

use super::*;
use crate::{Camera, Device, Exposure, FilterWheel, FlatPanel, Focuser, Mount, Rotator};

fn live() -> Option<(String, u16)> {
    let v = std::env::var("NACHTWACHT_INDI_LIVE").ok()?;
    let (h, p) = v.rsplit_once(':')?;
    Some((h.to_string(), p.parse().ok()?))
}

fn wait(what: &str, secs: u64, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(secs);
    while !f() {
        assert!(Instant::now() < end, "te lang gewacht op {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn live_server_lists_its_devices() {
    let Some((h, p)) = live() else { return };
    let d = list_devices(&h, p).unwrap();
    eprintln!("{d:?}");
    assert!(d.iter().any(|x| x.1.contains(&DeviceKind::Mount)));
    assert!(d.iter().any(|x| x.1.contains(&DeviceKind::Camera)));
}

#[test]
fn live_mount_slews_syncs_parks() {
    let Some((h, p)) = live() else { return };
    let mut m = IndiMount::new(&h, p, "Telescope Simulator");
    m.connect().unwrap();
    assert!(m.is_connected().unwrap());
    eprintln!("{:?}\n{:?}", m.info().unwrap(), m.caps().unwrap());
    let st = m.status().unwrap();
    eprintln!("{st:?}");
    if st.parked {
        m.unpark().unwrap();
        wait("ontparkeren", 20, || !m.status().unwrap().parked);
    }
    m.set_tracking(true).unwrap();
    let st = m.status().unwrap();
    let ra = (st.ra_h + 0.2).rem_euclid(24.0);
    let dec = (st.dec_deg - 3.0).clamp(-80.0, 80.0);
    m.slew_to(ra, dec).unwrap();
    wait("richten begint", 10, || m.status().unwrap().slewing);
    wait("richten klaar", 120, || !m.status().unwrap().slewing);
    let st = m.status().unwrap();
    assert!(
        (st.ra_h - ra).abs() < 0.05 && (st.dec_deg - dec).abs() < 0.6,
        "{st:?}"
    );
    assert!(st.tracking, "{st:?}");
    // (de simulator van INDI houdt na een sync een eigen afwijking aan: ruime marges)
    let now = m.status().unwrap();
    m.sync_to(now.ra_h, now.dec_deg + 0.5).unwrap();
    wait("sync", 10, || {
        (m.status().unwrap().dec_deg - (now.dec_deg + 0.5)).abs() < 0.2
    });
    m.set_site(52.09, 5.12, 10.0).unwrap();
    wait("plaats", 10, || {
        let s = m.status().unwrap();
        (s.site_lat_deg.unwrap_or(0.0) - 52.09).abs() < 0.01
            && (s.site_lon_deg.unwrap_or(0.0) - 5.12).abs() < 0.01
    });
    m.pulse_guide(crate::GuideDirection::North, 200).unwrap();
    m.move_axis(crate::Axis::Dec, 0.5).unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    m.move_axis(crate::Axis::Dec, 0.0).unwrap();
    m.disconnect().unwrap();
}

#[test]
fn live_camera_takes_a_frame() {
    let Some((h, p)) = live() else { return };
    let mut c = IndiCamera::new(&h, p, "CCD Simulator");
    c.connect().unwrap();
    let caps = c.caps().unwrap();
    eprintln!("{caps:?}");
    assert!(caps.width > 100 && caps.height > 100);
    c.start_exposure(&Exposure {
        seconds: 1.0,
        ..Exposure::default()
    })
    .unwrap();
    let mut seen_exposing = false;
    wait("beeld", 60, || {
        let s = c.status().unwrap();
        seen_exposing |= s.state == crate::CameraState::Exposing;
        s.image_ready
    });
    assert!(seen_exposing);
    let f = c.download().unwrap();
    eprintln!(
        "{}x{} ch{} mean {}",
        f.width,
        f.height,
        f.channels,
        f.data.iter().map(|v| *v as f64).sum::<f64>() / f.data.len() as f64
    );
    assert_eq!((f.width, f.height), (caps.width, caps.height));
    assert!(f.data.iter().any(|v| *v > 0));
    // deelbeeld en binning
    c.start_exposure(&Exposure {
        seconds: 0.5,
        bin: 2,
        subframe: Some((100, 100, 400, 200)),
        ..Exposure::default()
    })
    .unwrap();
    wait("deelbeeld", 60, || c.status().unwrap().image_ready);
    let f = c.download().unwrap();
    assert_eq!((f.width, f.height), (200, 100));
}

#[test]
fn live_focuser_wheel_rotator_panel() {
    let Some((h, p)) = live() else { return };
    let mut f = IndiFocuser::new(&h, p, "Focuser Simulator");
    f.connect().unwrap();
    eprintln!("{:?} {:?}", f.caps().unwrap(), f.status().unwrap());
    let start = f.status().unwrap().position;
    f.move_to(start + 500).unwrap();
    wait("focuser", 60, || {
        let s = f.status().unwrap();
        !s.moving && s.position == start + 500
    });

    let mut w = IndiFilterWheel::new(&h, p, "Filter Simulator");
    w.connect().unwrap();
    let st = w.status().unwrap();
    eprintln!("{st:?}");
    assert!(st.names.len() >= 3);
    w.set_position(2).unwrap();
    wait("filterwiel", 60, || w.status().unwrap().position == Some(2));

    let mut r = IndiRotator::new(&h, p, "Rotator Simulator");
    r.connect().unwrap();
    eprintln!("{:?}", r.status().unwrap());
    r.move_to(25.0).unwrap();
    wait("rotator", 120, || {
        let s = r.status().unwrap();
        !s.moving && (s.position_deg - 25.0).abs() < 0.5
    });

    let mut l = IndiFlatPanel::new(&h, p, "Light Panel Simulator");
    l.connect().unwrap();
    eprintln!("{:?}", l.status().unwrap());
    l.set_light(Some(100)).unwrap();
    wait("lamp aan", 20, || {
        let s = l.status().unwrap();
        s.light == crate::LightState::Ready && s.brightness == 100
    });
    l.set_light(None).unwrap();
    wait("lamp uit", 20, || {
        l.status().unwrap().light == crate::LightState::Off
    });
}

// ───────────────────────────── nagebootste server ─────────────────────────────

use super::fake::{self, FakeIndi};

const H: &str = "127.0.0.1";

#[test]
fn a_missing_server_and_a_missing_device_give_clear_errors() {
    let mut m = IndiMount::new(H, 1, "X");
    let e = m.connect().unwrap_err().to_string();
    assert!(e.contains("Geen INDI-server op 127.0.0.1:1"), "{e}");

    let f = FakeIndi::start();
    let mut m = IndiMount::new(H, f.port, "Bestaat Niet");
    let t = Instant::now();
    let e = m.connect().unwrap_err().to_string();
    assert!(e.contains("Bestaat Niet") && e.contains(fake::MOUNT), "{e}");
    assert!(t.elapsed() < Duration::from_secs(25));

    // de driver weigert te verbinden: zijn eigen melding komt in de fout
    let mut b = IndiFocuser::new(H, f.port, fake::BROKEN);
    let e = b.connect().unwrap_err().to_string();
    assert!(e.contains("ttyUSB0"), "{e}");
    assert!(!b.is_connected().unwrap());

    let mut n = IndiFocuser::new(H, f.port, "");
    assert!(n.connect().is_err());
}

#[test]
fn the_server_lists_devices_with_their_kinds() {
    let f = FakeIndi::start();
    let d = list_devices(H, f.port).unwrap();
    let kinds = |n: &str| d.iter().find(|x| x.0 == n).map(|x| x.1.clone()).unwrap();
    assert_eq!(kinds(fake::MOUNT), vec![DeviceKind::Mount]);
    assert_eq!(kinds(fake::CAMERA), vec![DeviceKind::Camera]);
    assert_eq!(kinds(fake::PANEL), vec![DeviceKind::FlatPanel]);
    assert_eq!(kinds(fake::ROTATOR), vec![DeviceKind::Rotator]);
    assert_eq!(d.len(), 7);
}

#[test]
fn mount_unparks_slews_syncs_and_refuses_when_parked() {
    let f = FakeIndi::start();
    let mut m = IndiMount::new(H, f.port, fake::MOUNT);
    m.connect().unwrap();
    assert!(m.is_connected().unwrap());
    let caps = m.caps().unwrap();
    assert!(caps.can_slew && caps.can_sync && caps.can_park && caps.can_pulse_guide);
    assert!(caps.can_report_pier_side && !caps.can_find_home);
    let st = m.status().unwrap();
    assert!(st.parked && !st.tracking, "{st:?}");
    assert_eq!((st.ra_h, st.dec_deg), (5.0, 20.0));
    assert_eq!(st.pier_side, crate::PierSide::West);
    assert_eq!(
        st.utc.map(|t| t.to_rfc3339()).as_deref(),
        Some("2026-01-15T20:00:00+00:00")
    );
    // geparkeerd: de driver weigert, en dat is te zien (geen eeuwige "bezig")
    m.slew_to(6.0, 30.0).unwrap();
    wait("weigering", 5, || !m.status().unwrap().slewing);
    assert_eq!(m.status().unwrap().ra_h, 5.0);
    m.unpark().unwrap();
    assert!(m.status().unwrap().slewing, "ontparkeren telt als bewegen");
    wait("ontparkeren", 5, || !m.status().unwrap().parked);
    m.slew_to(6.0, 30.0).unwrap();
    assert!(m.status().unwrap().slewing);
    wait("richten", 5, || !m.status().unwrap().slewing);
    let st = m.status().unwrap();
    assert_eq!((st.ra_h, st.dec_deg), (6.0, 30.0));
    assert!(st.tracking, "{st:?}");
    m.sync_to(6.1, 30.5).unwrap();
    let st = m.status().unwrap();
    assert_eq!((st.ra_h, st.dec_deg), (6.1, 30.5));
    // na een sync staat de driver weer op richten: de volgende opdracht beweegt echt
    m.slew_to(7.0, 10.0).unwrap();
    wait("richten begint", 5, || m.status().unwrap().slewing);
    // afbreken: de montering blijft waar hij was
    m.abort_slew().unwrap();
    wait("afgebroken", 5, || !m.status().unwrap().slewing);
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(m.status().unwrap().ra_h, 6.1);
    // westerlengte wordt 0..360 voor INDI en komt terug als −…
    m.set_site(52.09, -5.12, 3.0).unwrap();
    wait("plaats", 5, || {
        m.status().unwrap().site_lat_deg == Some(52.09)
    });
    let lon = m.status().unwrap().site_lon_deg.unwrap();
    assert!((lon + 5.12).abs() < 1e-9, "{lon}");
    m.pulse_guide(crate::GuideDirection::West, 50).unwrap();
    assert!(m.status().unwrap().pulse_guiding);
    wait("puls", 5, || !m.status().unwrap().pulse_guiding);
    assert!(matches!(m.find_home(), Err(DeviceError::NotSupported(_))));
    assert!(m.slew_to(25.0, 0.0).is_err());
    m.park().unwrap();
    wait("parkeren", 5, || m.status().unwrap().parked);
    m.disconnect().unwrap();
    assert!(!m.is_connected().unwrap());
    assert!(matches!(m.status(), Err(DeviceError::NotConnected(_))));
}

#[test]
fn camera_switches_compression_off_and_delivers_frames() {
    let f = FakeIndi::start();
    let mut c = IndiCamera::new(H, f.port, fake::CAMERA);
    c.connect().unwrap();
    let caps = c.caps().unwrap();
    assert_eq!((caps.width, caps.height), fake::SENSOR);
    assert_eq!(caps.max_bin, 4);
    assert_eq!(caps.gain, crate::GainMode::Range { min: 0, max: 300 });
    // GRBG is RGGB één pixel naar rechts
    assert_eq!(
        (caps.sensor, caps.bayer_offset),
        (crate::SensorType::Rggb, (1, 0))
    );
    assert!((caps.pixel_um.0 - 4.63).abs() < 1e-9);
    assert_eq!(c.status().unwrap().temperature_c, Some(-5.0));
    assert!(c.download().is_err(), "nog geen opname");

    c.start_exposure(&Exposure {
        seconds: 0.2,
        gain: Some(7),
        ..Exposure::default()
    })
    .unwrap();
    assert_eq!(c.status().unwrap().state, crate::CameraState::Exposing);
    wait("beeld", 10, || c.status().unwrap().image_ready);
    let fr = c.download().unwrap();
    assert_eq!((fr.width, fr.height, fr.channels), (64, 48, 1));
    // het patroon van de nagebootste camera: 1000 + x + 100·y + versterking
    assert_eq!(fr.data[0], 1007);
    assert_eq!(fr.data[5 + 64 * 3], 1000 + 5 + 300 + 7);
    assert_eq!(fr.gain, Some(7));
    assert!(fr.light && (fr.exposure_s - 0.2).abs() < 1e-9);
    assert!(
        !c.status().unwrap().image_ready,
        "na het ophalen is het beeld weg"
    );

    // deelbeeld op een oneven kolom, gebind, als dark
    c.start_exposure(&Exposure {
        seconds: 0.05,
        light: false,
        bin: 2,
        subframe: Some((11, 4, 20, 10)),
        ..Exposure::default()
    })
    .unwrap();
    wait("dark", 10, || c.status().unwrap().image_ready);
    let fr = c.download().unwrap();
    assert_eq!((fr.width, fr.height), (10, 5));
    assert!(fr.data.iter().all(|v| *v == 100));
    assert_eq!(
        fr.bayer_offset,
        (0, 0),
        "patroon schuift mee met het deelbeeld"
    );
    assert!(!fr.light);

    // terug naar het hele beeld
    c.start_exposure(&Exposure {
        seconds: 0.05,
        ..Exposure::default()
    })
    .unwrap();
    wait("heel beeld", 10, || c.status().unwrap().image_ready);
    assert_eq!(c.download().unwrap().width, 64);

    // afbreken: er komt geen beeld
    c.start_exposure(&Exposure {
        seconds: 5.0,
        ..Exposure::default()
    })
    .unwrap();
    c.abort_exposure().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let st = c.status().unwrap();
    assert!(
        !st.image_ready && st.state == crate::CameraState::Idle,
        "{st:?}"
    );
}

#[test]
fn focuser_wheel_rotator_and_panel_follow_their_properties() {
    let f = FakeIndi::start();
    let mut fo = IndiFocuser::new(H, f.port, fake::FOCUSER);
    fo.connect().unwrap();
    let caps = fo.caps().unwrap();
    assert!(caps.absolute && caps.max_step == 50000, "{caps:?}");
    assert_eq!(fo.status().unwrap().temperature_c, Some(7.5));
    fo.move_to(21000).unwrap();
    assert!(fo.status().unwrap().moving);
    wait("focuser", 5, || !fo.status().unwrap().moving);
    assert_eq!(fo.status().unwrap().position, 21000);
    fo.move_to(30000).unwrap();
    fo.halt().unwrap();
    wait("halt", 5, || !fo.status().unwrap().moving);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        fo.status().unwrap().position,
        25500,
        "blijft staan waar hij stopte"
    );

    let mut w = IndiFilterWheel::new(H, f.port, fake::WHEEL);
    w.connect().unwrap();
    let st = w.status().unwrap();
    assert_eq!(st.names, ["L", "R", "G", "B", "Ha"]);
    assert_eq!(st.position, Some(0));
    w.set_position(4).unwrap();
    assert_eq!(w.status().unwrap().position, None, "onderweg");
    wait("wiel", 5, || w.status().unwrap().position == Some(4));

    let mut r = IndiRotator::new(H, f.port, fake::ROTATOR);
    r.connect().unwrap();
    assert_eq!(r.status().unwrap().position_deg, 10.0);
    r.move_to(-30.0).unwrap();
    assert!(r.status().unwrap().moving);
    wait("rotator", 5, || !r.status().unwrap().moving);
    assert_eq!(r.status().unwrap().position_deg, 330.0);
    r.sync(45.0).unwrap();
    wait("sync", 5, || r.status().unwrap().position_deg == 45.0);

    let mut p = IndiFlatPanel::new(H, f.port, fake::PANEL);
    p.connect().unwrap();
    let st = p.status().unwrap();
    assert_eq!(
        (st.light, st.cover, st.max_brightness),
        (crate::LightState::Off, crate::CoverState::Open, 255)
    );
    p.set_cover(false).unwrap();
    assert_eq!(p.status().unwrap().cover, crate::CoverState::Moving);
    wait("klep", 5, || {
        p.status().unwrap().cover == crate::CoverState::Closed
    });
    p.set_light(Some(120)).unwrap();
    wait("lamp", 5, || {
        p.status().unwrap().light == crate::LightState::Ready
    });
    assert_eq!(p.status().unwrap().brightness, 120);
    p.set_light(None).unwrap();
    wait("lamp uit", 5, || {
        p.status().unwrap().light == crate::LightState::Off
    });
    assert_eq!(p.status().unwrap().brightness, 0);
    assert!(matches!(p.halt_cover(), Err(DeviceError::NotSupported(_))));
}

#[test]
fn devices_of_one_server_share_a_connection() {
    let f = FakeIndi::start();
    let a = IndiClient::shared(H, f.port).unwrap();
    let b = IndiClient::shared(H, f.port).unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert!(a.alive());
}

#[test]
fn the_hub_drives_indi_devices_like_any_other() {
    use crate::manager::DeviceHub;
    let f = FakeIndi::start();
    let hub = DeviceHub::new();
    hub.attach_mount(Box::new(IndiMount::new(H, f.port, fake::MOUNT)));
    hub.attach_rotator(Box::new(IndiRotator::new(H, f.port, fake::ROTATOR)));
    hub.attach_flat_panel(Box::new(IndiFlatPanel::new(H, f.port, fake::PANEL)));
    let t = Duration::from_secs(20);
    hub.connect_and_wait(DeviceKind::Mount, t).unwrap();
    hub.connect_and_wait(DeviceKind::Rotator, t).unwrap();
    hub.connect_and_wait(DeviceKind::FlatPanel, t).unwrap();
    let cancel = Default::default();
    hub.rotate_and_wait(80.0, t, &cancel).unwrap();
    hub.panel_cover_and_wait(false, t, &cancel).unwrap();
    hub.panel_light_and_wait(Some(200), t, &cancel).unwrap();
    wait("status in de hub", 10, || {
        let s = hub.snapshot();
        s.rotator
            .as_ref()
            .and_then(|v| v.status)
            .is_some_and(|r| (r.position_deg - 80.0).abs() < 0.5)
            && s.flat_panel
                .as_ref()
                .and_then(|v| v.status)
                .is_some_and(|p| p.brightness == 200 && p.cover == crate::CoverState::Closed)
    });
}
