use std::sync::Arc;
use std::time::Duration;

use super::codes::*;
use super::events::*;
use super::fake::{device_info_6d, FakeEos};
use super::liveview::{parse_viewfinder, TINY_JPEG};
use super::pack::*;
use super::props::*;
use super::*;
use crate::{Camera, CameraState, Device, DeviceError, Exposure, GainMode};

// ───────────────────────────── Hulp ─────────────────────────────

struct Rig {
    fake: FakeEos,
    cam: CanonCamera,
    clock: ManualClock,
}

fn rig() -> Rig {
    let clock = ManualClock::default();
    let arc: Arc<dyn Clock> = Arc::new(clock.clone());
    let fake = FakeEos::new(arc.clone());
    let cam = CanonCamera::with_clock(Box::new(fake.clone()), arc);
    Rig { fake, cam, clock }
}

fn connected() -> Rig {
    let mut r = rig();
    r.cam.connect().unwrap();
    r
}

fn exp(seconds: f64) -> Exposure {
    Exposure {
        seconds,
        ..Exposure::default()
    }
}

/// Laat de tijd lopen en vraag status tot er een beeld klaar is.
fn until_ready(r: &mut Rig, step: Duration) {
    for _ in 0..10_000 {
        let st = r.cam.status().unwrap();
        if st.image_ready {
            return;
        }
        assert_ne!(st.state, CameraState::Error, "camera in fout");
        r.clock.advance(step);
    }
    panic!("beeld kwam niet");
}

fn count(fake: &FakeEos, op: u16) -> usize {
    fake.calls().iter().filter(|c| c.code == op).count()
}

// ───────────────────────────── Inpakken ─────────────────────────────

#[test]
fn pack_and_unpack_numbers_strings_arrays() {
    let mut w = Writer::new();
    w.u8(7)
        .u16(0x1234)
        .u32(0xDEAD_BEEF)
        .string("Canon EOS 6D")
        .string("")
        .string("µ°")
        .u16_array(&[1, 2, 3])
        .u32_array(&[0xD101]);
    let b = w.into_vec();
    // tekst: lengte inclusief nul, UCS-2 little-endian
    assert_eq!(&b[7..10], &[13, b'C', 0]);
    let mut r = Reader::new(&b);
    assert_eq!(r.u8().unwrap(), 7);
    assert_eq!(r.u16().unwrap(), 0x1234);
    assert_eq!(r.u32().unwrap(), 0xDEAD_BEEF);
    assert_eq!(r.string().unwrap(), "Canon EOS 6D");
    assert_eq!(r.string().unwrap(), "");
    assert_eq!(r.string().unwrap(), "µ°");
    assert_eq!(r.u16_array().unwrap(), vec![1, 2, 3]);
    assert_eq!(r.u32_array().unwrap(), vec![0xD101]);
    assert_eq!(r.remaining(), 0);
    assert!(matches!(r.u8(), Err(DeviceError::Io(_))));
    // een reeks die meer belooft dan er is
    let mut r = Reader::new(&[0xFF, 0xFF, 0, 0, 1, 0]);
    assert!(r.u16_array().is_err());
}

#[test]
fn device_info_from_hand_made_bytes() {
    let mut w = Writer::new();
    w.u16(100)
        .u32(0x0B)
        .u16(100)
        .string("")
        .u16(0)
        .u16_array(&[0x1001, 0x9116, 0x9128])
        .u16_array(&[0xC189])
        .u16_array(&[])
        .u16_array(&[0x3801])
        .u16_array(&[0x3801, 0xB103])
        .string("Canon Inc.")
        .string("Canon EOS 6D")
        .string("3-1.1.9")
        .string("123");
    let info = PtpDeviceInfo::parse(&w.buf).unwrap();
    assert_eq!(info.model, "Canon EOS 6D");
    assert_eq!(info.serial_number, "123");
    assert_eq!(info.device_version, "3-1.1.9");
    assert_eq!(info.vendor_extension_id, VENDOR_EXT_CANON);
    assert!(info.supports(0x9128));
    assert!(!info.supports(0x9125));
    assert!(info.is_canon());
    assert_eq!(info.image_formats, vec![0x3801, 0xB103]);
    // heen en terug
    let six = device_info_6d();
    assert_eq!(PtpDeviceInfo::parse(&six.encode()).unwrap(), six);
    // afgekapt
    assert!(PtpDeviceInfo::parse(&w.buf[..20]).is_err());
}

// ───────────────────────────── Gebeurtenissen ─────────────────────────────

#[test]
fn event_stream_with_several_records_and_unknown_ones() {
    let mut b = Vec::new();
    b.extend(rec_prop_u32(DP_ISO, 0x68));
    b.extend(rec_u32(0xC1FF, 42)); // onbekend
    b.extend(rec_allowed(DP_ISO, &[0x48, 0x68]));
    b.extend(rec_u32(EC_CAMERA_STATUS_CHANGED, 1));
    b.extend(rec_end());
    b.extend(rec_prop_u32(DP_APERTURE, 0x20)); // na de afsluiter: niet meer gelezen
    let batch = parse_events(&b);
    assert!(batch.complete);
    assert_eq!(batch.events.len(), 4);
    assert_eq!(
        batch.events[0],
        EosEvent::PropChanged {
            prop: DP_ISO,
            data: vec![0x68, 0, 0, 0]
        }
    );
    assert!(matches!(
        batch.events[1],
        EosEvent::Unknown { code: 0xC1FF, .. }
    ));
    assert_eq!(
        batch.events[2],
        EosEvent::AllowedChanged {
            prop: DP_ISO,
            allowed: Allowed::Ints(vec![0x48, 0x68])
        }
    );
    assert_eq!(batch.events[3], EosEvent::CameraStatus(1));
    let mut t = PropTable::default();
    for e in &batch.events {
        t.apply(e);
    }
    assert_eq!(t.u32(DP_ISO), Some(0x68));
    assert_eq!(t.allowed_ints(DP_ISO), Some(&[0x48u32, 0x68][..]));
}

#[test]
fn truncated_event_buffer_keeps_what_was_whole() {
    let mut b = Vec::new();
    b.extend(rec_prop_u32(DP_ISO, 0x68));
    let second = rec_prop_u32(DP_SHUTTER_SPEED, 0x10);
    b.extend(&second[..second.len() - 3]);
    let batch = parse_events(&b);
    assert!(!batch.complete);
    assert_eq!(batch.events.len(), 1);
    // onzinnige lengte
    let batch = parse_events(&[4, 0, 0, 0, 1, 0, 0, 0]);
    assert!(!batch.complete);
    assert!(batch.events.is_empty());
    // leeg antwoord
    assert!(parse_events(&[]).complete);
}

#[test]
fn object_records_at_their_byte_offsets() {
    // object toegevoegd, met de hand: handle @8, opslag @12, formaat @16, grootte @28,
    // naam @40
    let mut r = vec![0u8; 40];
    r[4..8].copy_from_slice(&EC_OBJECT_ADDED.to_le_bytes());
    r[8..12].copy_from_slice(&0x9000_0007u32.to_le_bytes());
    r[12..16].copy_from_slice(&0x0002_0001u32.to_le_bytes());
    r[16..18].copy_from_slice(&OFC_CANON_CR2.to_le_bytes());
    r[28..32].copy_from_slice(&25_000_000u32.to_le_bytes());
    r.extend(b"IMG_0042.CR2\0");
    let n = r.len() as u32;
    r[0..4].copy_from_slice(&n.to_le_bytes());
    let batch = parse_events(&r);
    let EosEvent::ObjectAdded(o) = &batch.events[0] else {
        panic!("{:?}", batch.events);
    };
    assert_eq!(o.handle, 0x9000_0007);
    assert_eq!(o.storage, 0x0002_0001);
    assert_eq!(o.size, 25_000_000);
    assert_eq!(o.name, "IMG_0042.CR2");
    assert!(o.is_raw() && !o.transfer);
    // verzoek om over te dragen: handle @8, formaat @12, grootte @20, naam @28
    let mut r = vec![0u8; 28];
    r[4..8].copy_from_slice(&EC_REQUEST_OBJECT_TRANSFER.to_le_bytes());
    r[8..12].copy_from_slice(&5u32.to_le_bytes());
    r[12..14].copy_from_slice(&OFC_EXIF_JPEG.to_le_bytes());
    r[20..24].copy_from_slice(&1234u32.to_le_bytes());
    r.extend(b"IMG_0042.JPG\0");
    let n = r.len() as u32;
    r[0..4].copy_from_slice(&n.to_le_bytes());
    let batch = parse_events(&r);
    let EosEvent::ObjectTransfer(o) = &batch.events[0] else {
        panic!();
    };
    assert_eq!((o.handle, o.size, o.format), (5, 1234, OFC_EXIF_JPEG));
    assert!(o.transfer && !o.is_raw());
    assert_eq!(o.extension(), "jpg");
    // en onze eigen records geven hetzelfde terug
    let mut back = parse_events(&rec_object_transfer(o)).events;
    assert_eq!(back.pop(), Some(EosEvent::ObjectTransfer(o.clone())));
}

#[test]
fn image_format_lists_in_events() {
    let b = rec_allowed_formats(
        DP_IMAGE_FORMAT,
        &[ImageQuality::raw(), ImageQuality::raw_jpeg()],
    );
    let ev = parse_events(&b).events;
    assert_eq!(
        ev[0],
        EosEvent::AllowedChanged {
            prop: DP_IMAGE_FORMAT,
            allowed: Allowed::Formats(vec![ImageQuality::raw(), ImageQuality::raw_jpeg()])
        }
    );
}

// ───────────────────────────── Waarden ─────────────────────────────

#[test]
fn property_value_tables() {
    assert_eq!(iso_value(0x48), Some(100));
    assert_eq!(iso_code(25600), Some(0x88));
    assert_eq!(iso_code(102400), Some(0x98));
    let six = iso_list_6d();
    let isos: Vec<_> = six.iter().filter_map(|c| iso_value(*c)).collect();
    assert_eq!(six[0], ISO_AUTO);
    assert_eq!(isos.first(), Some(&50));
    assert!(isos.contains(&100) && isos.contains(&125) && isos.contains(&25600));
    assert!(isos.contains(&51200) && isos.contains(&102400));
    assert!(!isos.contains(&204800));
    assert_eq!(iso_label(0x60), "ISO 800");

    assert_eq!(shutter_seconds(0x10), Some(30.0));
    assert_eq!(shutter_seconds(0x98), Some(1.0 / 4000.0));
    assert_eq!(shutter_label(0x0C), "Bulb");
    assert_eq!(shutter_code_for(30.0, &[]), Some(0x10));
    assert_eq!(shutter_code_for(1.0 / 125.0, &[]), Some(0x70));
    assert_eq!(shutter_code_for(31.0, &[]), None);
    assert_eq!(shutter_code_for(7.0, &[]), None);
    assert_eq!(shutter_nearest(0.7, &[0x3B, 0x3D]).map(|x| x.0), Some(0x3B));

    assert_eq!(aperture_value(0x20), Some(2.8));
    assert_eq!(aperture_value(0), None);
    assert!(aperture_label(None).contains("telescoop") || !aperture_label(None).is_empty());

    assert_eq!(battery_pct(2), Some(100));
    assert_eq!(battery_pct(5), Some(25));
    assert_eq!(battery_pct(9), None);

    assert_eq!(ModeDial::from_code(3), ModeDial::Manual);
    assert_eq!(ModeDial::from_code(4), ModeDial::Bulb);
    assert_eq!(ModeDial::from_code(2), ModeDial::Av);

    // beeldformaat: u32 aantal, dan per bestand 0x10, soort, grootte, compressie
    assert_eq!(
        ImageQuality::raw().encode(),
        [1u32, 0x10, 6, 0, 4]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    );
    let rj = ImageQuality::raw_jpeg().encode();
    assert_eq!(rj.len(), 4 + 2 * 16);
    let back = ImageQuality::read(&mut Reader::new(&rj)).unwrap();
    assert_eq!(back, ImageQuality::raw_jpeg());
    assert_eq!(back.label(), "RAW + JPEG L");
    assert!(FormatPolicy::Raw.accepts(&ImageQuality::raw()));
    assert!(!FormatPolicy::Raw.accepts(&ImageQuality::raw_jpeg()));
    assert!(FormatPolicy::RawPlusJpeg.accepts(&ImageQuality::raw_jpeg()));
    assert!(!FormatPolicy::RawPlusJpeg.accepts(&ImageQuality::jpeg_large_fine()));

    let six = model_spec("Canon EOS 6D").unwrap();
    assert_eq!((six.width, six.height, six.pixel_um), (5472, 3648, 6.54));
    assert_eq!(model_spec("Canon EOS 6D Mark II").unwrap().pixel_um, 5.67);
    assert_eq!(model_spec("Canon EOS 600D").unwrap().pixel_um, 4.30);
    assert!(model_spec("Canon PowerShot G7").is_none());

    // SetDevicePropValueEx: lengte, eigenschap, waarde (12 bytes)
    assert_eq!(
        encode_set_u32(DP_CAPTURE_DESTINATION, 4),
        vec![12, 0, 0, 0, 0x1C, 0xD1, 0, 0, 4, 0, 0, 0]
    );
}

// ───────────────────────────── Verbinden ─────────────────────────────

#[test]
fn connect_sequence_is_byte_exact() {
    let r = connected();
    let calls = r.fake.calls();
    assert_eq!(calls[0].code, OC_GET_DEVICE_INFO);
    assert_eq!(
        (calls[1].code, calls[1].params.clone()),
        (OC_OPEN_SESSION, vec![1])
    );
    assert_eq!(
        (calls[2].code, calls[2].params.clone()),
        (OC_EOS_SET_REMOTE_MODE, vec![1])
    );
    assert_eq!(
        (calls[3].code, calls[3].params.clone()),
        (OC_EOS_SET_EVENT_MODE, vec![1])
    );
    assert_eq!(calls[4].code, OC_EOS_GET_EVENT);
    // de eerste dump kwam in porties: meer dan één GetEvent vóór de eerste instelling
    let first_set = calls
        .iter()
        .position(|c| c.code == OC_EOS_SET_DEVICE_PROP_VALUE_EX)
        .unwrap();
    assert!(first_set > 6, "{first_set}");
    assert!(calls[4..first_set]
        .iter()
        .all(|c| c.code == OC_EOS_GET_EVENT));
    // daarna: RAW, bestemming computer, ruimte melden
    let seq: Vec<_> = r.fake.op_sequence();
    assert_eq!(
        seq[4..],
        [
            (OC_EOS_SET_DEVICE_PROP_VALUE_EX, vec![]),
            (OC_EOS_SET_DEVICE_PROP_VALUE_EX, vec![]),
            (OC_EOS_PC_HDD_CAPACITY, vec![0x0FFF_FFFF, 0x1000, 1]),
        ]
    );
    let sets: Vec<_> = calls
        .iter()
        .filter(|c| c.code == OC_EOS_SET_DEVICE_PROP_VALUE_EX)
        .map(|c| c.data.clone().unwrap())
        .collect();
    assert_eq!(
        sets[0],
        vec![
            28, 0, 0, 0, 0x20, 0xD1, 0, 0, 1, 0, 0, 0, 0x10, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 4, 0,
            0, 0
        ]
    );
    assert_eq!(sets[1], vec![12, 0, 0, 0, 0x1C, 0xD1, 0, 0, 4, 0, 0, 0]);
    assert!(calls.iter().all(|c| c.response == RC_OK));
    let st = r.cam.control().state();
    assert!(st.connected);
    assert_eq!(st.model, "Canon EOS 6D");
    assert_eq!(st.destination, Some(Destination::Computer));
    assert_eq!(st.quality, Some(ImageQuality::raw()));
    assert_eq!(st.mode_dial, Some(ModeDial::Manual));
    assert_eq!(st.aperture, None);
    assert_eq!(st.battery_pct, Some(100));
    assert_eq!(st.bulb_release, Some(Release::Pair));
    assert_eq!(r.fake.lock().remote_mode, 1);
}

#[test]
fn caps_and_status_of_a_6d() {
    let mut r = connected();
    let caps = r.cam.caps().unwrap();
    assert_eq!((caps.width, caps.height), (5472, 3648));
    assert_eq!(caps.pixel_um, (6.54, 6.54));
    assert_eq!(caps.max_adu, 16383);
    assert_eq!(caps.max_bin, 1);
    assert!(caps.can_abort && caps.can_stop && caps.has_shutter && !caps.can_cool);
    assert!((caps.exposure_min_s - 1.0 / 4000.0).abs() < 1e-9);
    assert!(caps.exposure_max_s >= 3600.0);
    let GainMode::List(isos) = &caps.gain else {
        panic!();
    };
    assert!(isos.contains(&"ISO 100".to_string()));
    assert!(isos.contains(&"ISO 102400".to_string()));
    let st = r.cam.status().unwrap();
    assert_eq!(st.state, CameraState::Idle);
    assert_eq!(st.battery_pct, Some(100));
    assert_eq!(st.temperature_c, None);
    // ISO 1600 staat op deze plek in de lijst
    let i = isos.iter().position(|s| s == "ISO 1600").unwrap() as i32;
    assert_eq!(st.gain, Some(i));
    let info = r.cam.info().unwrap();
    assert_eq!(info.name, "Canon EOS 6D");
    assert!(info.description.contains("0123456789AB"));
}

#[test]
fn session_already_open_is_accepted() {
    let mut r = rig();
    r.fake.with(|s| s.session = true);
    r.cam.connect().unwrap();
    assert_eq!(r.fake.calls()[1].response, RC_SESSION_ALREADY_OPEN);
    assert!(r.cam.is_connected().unwrap());
}

#[test]
fn transport_that_manages_the_session_gets_no_open_session() {
    let mut r = rig();
    r.fake.with(|s| s.manages_session = true);
    r.cam.connect().unwrap();
    assert!(r.fake.calls().iter().all(|c| c.code != OC_OPEN_SESSION));
}

#[test]
fn not_a_canon_eos_is_refused() {
    let mut r = rig();
    r.fake.remove_op(OC_EOS_GET_EVENT);
    let e = r.cam.connect().unwrap_err();
    assert!(matches!(e, DeviceError::NotSupported(_)), "{e:?}");
    assert!(!r.cam.is_connected().unwrap());
}

#[test]
fn disconnect_restores_card_and_leaves_remote_mode() {
    let mut r = connected();
    r.cam.disconnect().unwrap();
    let s = r.fake.lock();
    assert_eq!(s.prop_u32(DP_CAPTURE_DESTINATION), DEST_CARD);
    assert_eq!(s.remote_mode, 0);
    assert_eq!(s.event_mode, 0);
    assert!(!s.session);
}

// ───────────────────────────── Belichten ─────────────────────────────

#[test]
fn timed_exposure_with_the_camera_shutter() {
    let mut r = connected();
    r.fake.clear_log();
    r.cam.start_exposure(&exp(2.0)).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_SHUTTER_SPEED), 0x30);
    let seq = r.fake.op_sequence();
    let rel: Vec<_> = seq
        .iter()
        .filter(|(c, _)| *c == OC_EOS_REMOTE_RELEASE_ON || *c == OC_EOS_REMOTE_RELEASE_OFF)
        .cloned()
        .collect();
    assert_eq!(
        rel,
        vec![
            (OC_EOS_REMOTE_RELEASE_ON, vec![1, 1]),
            (OC_EOS_REMOTE_RELEASE_ON, vec![2, 1]),
            (OC_EOS_REMOTE_RELEASE_OFF, vec![2]),
            (OC_EOS_REMOTE_RELEASE_OFF, vec![1]),
        ]
    );
    let st = r.cam.status().unwrap();
    assert_eq!(st.state, CameraState::Exposing);
    r.clock.advance(Duration::from_secs(1));
    let p = r.cam.status().unwrap().progress.unwrap();
    assert!((p - 0.5).abs() < 0.05, "{p}");
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert_eq!(f.exposure_s, 2.0);
    let shots = r.fake.lock().shots.clone();
    assert_eq!(shots.len(), 1);
    assert!(!shots[0].bulb);
    assert_eq!(r.cam.status().unwrap().state, CameraState::Idle);
}

#[test]
fn long_exposure_in_m_without_bulb_asks_for_dial_b() {
    let mut r = connected();
    let e = r.cam.start_exposure(&exp(120.0)).unwrap_err();
    assert!(
        matches!(e, DeviceError::Invalid(ref m) if m.contains('B')),
        "{e}"
    );
}

#[test]
fn bulb_via_remote_release_pair() {
    let mut r = connected();
    r.fake.set_dial(4);
    r.cam.status().unwrap();
    r.fake.clear_log();
    let t0 = r.clock.now();
    r.cam.start_exposure(&exp(120.0)).unwrap();
    {
        let s = r.fake.lock();
        assert!(s.shutter.is_some_and(|x| x.2), "sluiter open in bulb");
        assert!(s.ui_locked);
    }
    r.clock.advance(Duration::from_secs(60));
    assert_eq!(r.cam.status().unwrap().state, CameraState::Exposing);
    r.clock.advance(Duration::from_secs(60));
    let st = r.cam.status().unwrap();
    assert_eq!(st.state, CameraState::Reading);
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert!((f.exposure_s - 120.0).abs() < 1e-6, "{}", f.exposure_s);
    assert_eq!(
        f.start,
        r.clock.utc() - chrono::Duration::from_std(r.clock.now() - t0).unwrap()
    );
    let shot = r.fake.lock().shots[0].clone();
    assert!(shot.bulb);
    assert_eq!(shot.opened_by, OC_EOS_REMOTE_RELEASE_ON);
    assert_eq!(shot.end - shot.start, Duration::from_secs(120));
    assert!(!r.fake.lock().ui_locked);
}

#[test]
fn bulb_via_bulb_start_end_on_older_cameras() {
    let mut r = rig();
    r.fake.remove_op(OC_EOS_REMOTE_RELEASE_ON);
    r.fake.remove_op(OC_EOS_REMOTE_RELEASE_OFF);
    r.cam.connect().unwrap();
    r.fake.set_dial(4);
    r.cam.status().unwrap();
    assert_eq!(r.cam.control().state().bulb_release, Some(Release::BulbOps));
    r.cam.start_exposure(&exp(45.0)).unwrap();
    r.clock.advance(Duration::from_secs(45));
    until_ready(&mut r, Duration::from_millis(100));
    r.cam.download().unwrap();
    let shot = r.fake.lock().shots[0].clone();
    assert_eq!(shot.opened_by, OC_EOS_BULB_START);
    assert_eq!(shot.end - shot.start, Duration::from_secs(45));
    assert_eq!(count(&r.fake, OC_EOS_BULB_END), 1);
}

#[test]
fn bulb_in_m_with_bulb_shutter_code_and_forced_method() {
    let mut r = rig();
    r.cam = CanonCamera::with_clock(Box::new(r.fake.clone()), Arc::new(r.clock.clone()))
        .with_options(CanonOptions {
            bulb_method: BulbMethod::BulbStartEnd,
            always_bulb: true,
            ..CanonOptions::default()
        });
    // een camera die bulb in stand M aanbiedt
    r.fake.with(|s| {
        s.props
            .get_mut(&DP_SHUTTER_SPEED)
            .unwrap()
            .allowed
            .push(SHUTTER_BULB);
    });
    r.cam.connect().unwrap();
    r.cam.start_exposure(&exp(5.0)).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_SHUTTER_SPEED), SHUTTER_BULB);
    r.clock.advance(Duration::from_secs(5));
    until_ready(&mut r, Duration::from_millis(100));
    assert_eq!(r.fake.lock().shots[0].opened_by, OC_EOS_BULB_START);
}

#[test]
fn mirror_lockup_presses_twice_with_settle_delay() {
    let mut r = connected();
    r.fake.set_mirror_lockup(true);
    r.fake.set_dial(4);
    r.cam.status().unwrap();
    r.fake.clear_log();
    r.cam.start_exposure(&exp(30.0)).unwrap();
    assert!(r.fake.lock().mirror_up);
    assert!(r.fake.lock().shutter.is_none());
    assert_eq!(r.cam.status().unwrap().state, CameraState::Waiting);
    r.clock.advance(Duration::from_millis(1900));
    r.cam.status().unwrap();
    assert!(r.fake.lock().shutter.is_none(), "te vroeg belicht");
    r.clock.advance(Duration::from_millis(100));
    assert_eq!(r.cam.status().unwrap().state, CameraState::Exposing);
    assert!(r.fake.lock().shutter.is_some());
    r.clock.advance(Duration::from_secs(30));
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert!((f.exposure_s - 30.0).abs() < 1e-6);
    let fulls = r
        .fake
        .op_sequence()
        .iter()
        .filter(|(c, p)| *c == OC_EOS_REMOTE_RELEASE_ON && p[0] == 2)
        .count();
    assert_eq!(fulls, 2);
    assert_eq!(r.fake.lock().shots.len(), 1);
}

#[test]
fn abort_discards_and_stop_keeps() {
    let mut r = connected();
    r.fake.set_dial(4);
    r.cam.status().unwrap();
    // afbreken: beeld komt wel, maar wordt weggegooid (en overgedragen)
    r.cam.start_exposure(&exp(100.0)).unwrap();
    r.clock.advance(Duration::from_secs(10));
    r.cam.status().unwrap();
    r.cam.abort_exposure().unwrap();
    assert!(r.fake.lock().shutter.is_none());
    for _ in 0..20 {
        r.clock.advance(Duration::from_millis(100));
        let st = r.cam.status().unwrap();
        assert!(!st.image_ready);
    }
    assert_eq!(r.cam.status().unwrap().state, CameraState::Idle);
    assert_eq!(r.fake.lock().transfers_completed.len(), 1);
    assert!(r.cam.download().is_err());
    // stoppen: eerder dicht, beeld bewaard
    r.cam.start_exposure(&exp(100.0)).unwrap();
    r.clock.advance(Duration::from_secs(40));
    r.cam.status().unwrap();
    r.cam.stop_exposure().unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert!((f.exposure_s - 40.0).abs() < 1e-6, "{}", f.exposure_s);
}

#[test]
fn download_in_chunks_with_progress_and_transfer_complete() {
    let mut r = rig();
    r.cam = CanonCamera::with_clock(Box::new(r.fake.clone()), Arc::new(r.clock.clone()))
        .with_options(CanonOptions {
            chunk_size: 1000,
            ..CanonOptions::default()
        });
    r.cam.connect().unwrap();
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let ctl = r.cam.control();
    assert_eq!(ctl.download_progress(), None);
    r.fake.clear_log();
    let f = r.cam.download().unwrap();
    let parts = count(&r.fake, OC_GET_PARTIAL_OBJECT);
    let size = f.raw_file.as_ref().unwrap().bytes.len();
    assert_eq!(parts, size.div_ceil(1000));
    assert!(parts > 1);
    assert_eq!(r.fake.lock().max_chunk, 1000);
    assert_eq!(count(&r.fake, OC_EOS_TRANSFER_COMPLETE), 1);
    // het bestand is precies wat de camera had
    let handle = r.fake.lock().transfers_completed[0];
    assert!(!r.fake.lock().objects.contains_key(&handle));
    assert_eq!(&f.raw_file.unwrap().bytes[..4], b"II*\0");
    assert_eq!(ctl.last_file().unwrap().extension, "cr2");
}

#[test]
fn download_falls_back_to_eos_partial_then_get_object() {
    let mut r = rig();
    r.fake.remove_op(OC_GET_PARTIAL_OBJECT);
    r.cam.connect().unwrap();
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    r.cam.download().unwrap();
    assert!(count(&r.fake, OC_EOS_GET_PARTIAL_OBJECT) >= 1);

    let mut r = rig();
    r.fake.remove_op(OC_GET_PARTIAL_OBJECT);
    r.fake.remove_op(OC_EOS_GET_PARTIAL_OBJECT);
    r.cam.connect().unwrap();
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert_eq!(count(&r.fake, OC_GET_OBJECT), 1);
    assert_eq!(f.width, 46);
}

#[test]
fn frame_from_the_cr2() {
    let mut r = connected();
    r.cam
        .start_exposure(&Exposure {
            seconds: 1.0,
            light: false,
            gain: Some(1),
            ..Exposure::default()
        })
        .unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    // actief gebied [1, 2, 46, 35] van een ruw beeld van 48 × 36
    assert_eq!((f.width, f.height), (46, 34));
    assert_eq!(f.data.len(), 46 * 34);
    assert_eq!(f.sensor, crate::SensorType::Rggb);
    // links oneven: het rode pixel staat een plek naar rechts
    assert_eq!(f.bayer_offset, (1, 0));
    // rood (ruw: even x, even y) = actief (x+1, y+2): x oneven, y even
    let red = f.data[1] as i32;
    let green = f.data[0] as i32;
    assert!(red - green >= 400, "{red} {green}");
    assert!(!f.light);
    assert_eq!(f.gain, Some(1));
    assert_eq!(r.fake.lock().prop_u32(DP_ISO), iso_list_6d()[1]);
    assert_eq!(f.pixel_um, (6.54, 6.54));
    assert_eq!(f.camera_name, "Canon EOS 6D");
    // na het eerste beeld kent caps de echte grootte en fase
    let caps = r.cam.caps().unwrap();
    assert_eq!(
        (caps.width, caps.height, caps.bayer_offset),
        (46, 34, (1, 0))
    );
}

#[test]
fn subframe_is_cropped_with_consistent_bayer_phase() {
    let data: Vec<u16> = (0..6 * 4).collect();
    let (d, w, h, x, y) = crop(data.clone(), 6, 4, Some((1, 1, 3, 2)));
    assert_eq!((w, h, x, y), (3, 2, 1, 1));
    assert_eq!(d, vec![7, 8, 9, 13, 14, 15]);
    // buiten de rand: ingeperkt
    let (_, w, h, _, _) = crop(data.clone(), 6, 4, Some((5, 3, 10, 10)));
    assert_eq!((w, h), (1, 1));
    assert_eq!(crop(data.clone(), 6, 4, None).1, 6);

    let mut r = connected();
    r.cam
        .start_exposure(&Exposure {
            seconds: 1.0,
            subframe: Some((3, 1, 10, 8)),
            ..Exposure::default()
        })
        .unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert_eq!((f.width, f.height), (10, 8));
    // basisfase (1, 0); x 3 oneven → 0; y 1 oneven → 1
    assert_eq!(f.bayer_offset, (0, 1));
    // het pixel op de nieuwe fase is rood
    let red = f.data[(f.width) as usize] as i32;
    let not_red = f.data[0] as i32;
    assert!(red - not_red >= 400);
    // het originele bestand blijft het volledige beeld
    assert!(f.raw_file.unwrap().bytes.len() > 1000);
}

#[test]
fn binning_is_refused() {
    let mut r = connected();
    let e = r
        .cam
        .start_exposure(&Exposure { bin: 2, ..exp(1.0) })
        .unwrap_err();
    assert!(matches!(e, DeviceError::Invalid(_)));
}

// ───────────────────────────── Bestemming ─────────────────────────────

#[test]
fn capture_to_card_uses_object_added_without_transfer_complete() {
    let mut r = rig();
    r.cam = CanonCamera::with_clock(Box::new(r.fake.clone()), Arc::new(r.clock.clone()))
        .with_options(CanonOptions {
            destination: Destination::Card,
            ..CanonOptions::default()
        });
    r.cam.connect().unwrap();
    assert_eq!(count(&r.fake, OC_EOS_PC_HDD_CAPACITY), 0);
    assert_eq!(r.fake.lock().prop_u32(DP_CAPTURE_DESTINATION), DEST_CARD);
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    r.cam.download().unwrap();
    assert_eq!(count(&r.fake, OC_EOS_TRANSFER_COMPLETE), 0);
    // het beeld staat nog op de kaart
    assert_eq!(r.fake.lock().objects.len(), 1);
}

#[test]
fn switching_destination_announces_host_space_and_both_needs_camera_support() {
    let r = rig();
    let ctl = r.cam.control();
    let mut cam = r.cam;
    let o = CanonOptions {
        destination: Destination::Card,
        ..CanonOptions::default()
    };
    cam = cam.with_options(o);
    cam.connect().unwrap();
    assert_eq!(count(&r.fake, OC_EOS_PC_HDD_CAPACITY), 0);
    ctl.set_destination(Destination::Computer).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_CAPTURE_DESTINATION), DEST_HOST);
    assert_eq!(count(&r.fake, OC_EOS_PC_HDD_CAPACITY), 1);
    assert!(r.fake.lock().pc_space);
    let e = ctl.set_destination(Destination::Both).unwrap_err();
    assert!(matches!(e, DeviceError::NotSupported(_)));
    // met een camera die het aanbiedt wel
    r.fake.with(|s| {
        s.props
            .get_mut(&DP_CAPTURE_DESTINATION)
            .unwrap()
            .allowed
            .push(DEST_BOTH)
    });
    cam.connect().unwrap();
    ctl.set_destination(Destination::Both).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_CAPTURE_DESTINATION), DEST_BOTH);
}

#[test]
fn raw_plus_jpeg_takes_the_cr2_and_clears_the_jpeg_transfer() {
    let mut r = rig();
    r.cam = CanonCamera::with_clock(Box::new(r.fake.clone()), Arc::new(r.clock.clone()))
        .with_options(CanonOptions {
            format: FormatPolicy::RawPlusJpeg,
            ..CanonOptions::default()
        });
    r.cam.connect().unwrap();
    assert_eq!(
        r.cam.control().state().quality,
        Some(ImageQuality::raw_jpeg())
    );
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    let f = r.cam.download().unwrap();
    assert_eq!(f.raw_file.unwrap().extension, "cr2");
    r.cam.status().unwrap();
    assert_eq!(r.fake.lock().transfers_completed.len(), 2);
    assert!(r.fake.lock().transfers_open.is_empty());
}

// ───────────────────────────── Fouten ─────────────────────────────

#[test]
fn busy_is_retried_inside_the_driver() {
    let mut r = connected();
    r.fake.set_busy(3);
    r.cam.control().set_drive_mode(1).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_DRIVE_MODE), 1);
    // te lang bezig: fout met de code
    r.fake.set_busy(100);
    let e = r.cam.control().set_drive_mode(0).unwrap_err();
    assert!(
        matches!(e, DeviceError::Driver { code: 0x2019, .. }),
        "{e:?}"
    );
    // GetEvent dat bezig blijft, is geen fout voor status
    r.fake.set_busy(100);
    assert!(r.cam.status().is_ok());
    r.fake.set_busy(0);
}

#[test]
fn pulled_cable_gives_io_error_and_reconnect_recovers() {
    let mut r = connected();
    r.fake.pull_cable();
    let e = r.cam.status().unwrap_err();
    assert!(matches!(e, DeviceError::Io(_)), "{e:?}");
    assert!(!r.cam.is_connected().unwrap());
    assert!(matches!(r.cam.connect(), Err(DeviceError::Io(_))));
    r.fake.plug_in();
    r.cam.connect().unwrap();
    assert!(r.cam.is_connected().unwrap());
    r.cam.start_exposure(&exp(1.0)).unwrap();
    until_ready(&mut r, Duration::from_millis(100));
    r.cam.download().unwrap();
}

#[test]
fn cable_pulled_during_bulb_then_reconnect() {
    let mut r = connected();
    r.fake.set_dial(4);
    r.cam.status().unwrap();
    r.cam.start_exposure(&exp(60.0)).unwrap();
    r.fake.pull_cable();
    r.clock.advance(Duration::from_secs(1));
    assert!(matches!(r.cam.status(), Err(DeviceError::Io(_))));
    r.fake.plug_in();
    r.cam.connect().unwrap();
    assert_eq!(r.cam.status().unwrap().state, CameraState::Idle);
}

#[test]
fn wrong_mode_dial_gives_a_clear_message() {
    let mut r = connected();
    r.fake.set_dial(2);
    r.cam.status().unwrap();
    let e = r.cam.start_exposure(&exp(10.0)).unwrap_err();
    let DeviceError::Invalid(m) = e else {
        panic!();
    };
    assert!(m.contains("M of B") && m.contains("Av"), "{m}");
    assert!(r.fake.lock().shots.is_empty());
}

#[test]
fn card_full_and_battery_low() {
    let mut r = rig();
    r.cam = CanonCamera::with_clock(Box::new(r.fake.clone()), Arc::new(r.clock.clone()))
        .with_options(CanonOptions {
            destination: Destination::Card,
            ..CanonOptions::default()
        });
    r.cam.connect().unwrap();
    r.fake.set_card_full(true);
    let e = r.cam.start_exposure(&exp(1.0)).unwrap_err();
    assert!(
        matches!(e, DeviceError::Driver { code: 0x200C, .. }),
        "{e:?}"
    );
    assert!(e.to_string().contains("vol"));
    // na de fout is de camera weer vrij en de knop losgelaten
    assert!(!r.fake.lock().half && !r.fake.lock().ui_locked);
    r.fake.set_card_full(false);
    r.fake.set_battery(0);
    let st = r.cam.status().unwrap();
    assert_eq!(st.battery_pct, Some(10));
    let e = r.cam.start_exposure(&exp(1.0)).unwrap_err();
    assert!(
        matches!(e, DeviceError::Driver { code: 0xA101, .. }),
        "{e:?}"
    );
}

#[test]
fn computer_destination_without_space_announcement_is_repaired_before_release() {
    let mut r = connected();
    // de camera vergat de melding (bv. na in- en uitschakelen)
    r.fake.with(|s| {
        s.pc_space = false;
        s.set_raw(DP_AVAILABLE_SHOTS, 0);
    });
    r.cam.status().unwrap();
    r.cam.start_exposure(&exp(1.0)).unwrap();
    assert_eq!(count(&r.fake, OC_EOS_PC_HDD_CAPACITY), 2);
}

#[test]
fn image_never_arriving_ends_in_error() {
    let mut r = connected();
    r.fake.with(|s| s.readout = Duration::from_secs(10_000));
    r.cam.start_exposure(&exp(1.0)).unwrap();
    r.clock.advance(Duration::from_secs(2));
    assert_eq!(r.cam.status().unwrap().state, CameraState::Reading);
    r.clock.advance(Duration::from_secs(70));
    assert_eq!(r.cam.status().unwrap().state, CameraState::Error);
    // een nieuwe belichting mag daarna weer
    r.fake.with(|s| s.readout = Duration::from_millis(100));
    r.cam.start_exposure(&exp(1.0)).unwrap();
}

// ───────────────────────────── Overig ─────────────────────────────

#[test]
fn keep_alive_while_idle() {
    let mut r = connected();
    r.clock.advance(Duration::from_secs(10));
    r.cam.status().unwrap();
    assert_eq!(r.fake.lock().keepalives, 0);
    r.clock.advance(Duration::from_secs(15));
    r.cam.status().unwrap();
    assert_eq!(r.fake.lock().keepalives, 1);
    // de camera kondigt uitschakelen aan: meteen "blijf aan"
    r.fake
        .with(|s| s.events.push_back(rec_u32(EC_WILL_SOON_SHUTDOWN, 0)));
    r.cam.status().unwrap();
    assert_eq!(r.fake.lock().keepalives, 2);
}

#[test]
fn settings_through_the_control_handle() {
    let r = connected();
    let ctl = r.cam.control();
    ctl.set_iso(Some(800)).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_ISO), 0x60);
    ctl.set_iso(None).unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_ISO), ISO_AUTO);
    assert!(ctl.set_iso(Some(204800)).is_err());
    ctl.set_shutter(0x70).unwrap();
    assert_eq!(ctl.state().shutter_label.as_deref(), Some("1/125"));
    assert!(ctl.set_shutter(SHUTTER_BULB).is_err());
    ctl.set_mirror_lockup(true).unwrap();
    assert_eq!(ctl.state().mirror_lockup, Some(true));
    let t = chrono::DateTime::parse_from_rfc3339("2026-12-19T20:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    ctl.set_datetime(t).unwrap();
    assert!(r.fake.lock().prop_u32(DP_CAMERA_TIME) > 1_790_000_000);
    ctl.keep_alive().unwrap();
    assert_eq!(r.fake.lock().keepalives, 1);
}

#[test]
fn live_view_start_frame_zoom_stop() {
    let mut r = connected();
    let ctl = r.cam.control();
    assert!(ctl.live_view_frame().is_err());
    ctl.live_view_start().unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_EVF_OUTPUT_DEVICE), EVF_OUT_PC);
    r.fake.with(|s| s.lv_not_ready = 2);
    let j = ctl.live_view_frame().unwrap();
    assert_eq!(j, TINY_JPEG);
    ctl.live_view_zoom(LiveViewZoom::X5).unwrap();
    ctl.live_view_zoom_position(1000, 800).unwrap();
    assert_eq!(r.fake.lock().zoom, 5);
    assert_eq!(r.fake.lock().zoom_position, (1000, 800));
    // belichten zet live view uit
    r.cam.start_exposure(&exp(1.0)).unwrap();
    assert!(!ctl.state().live_view);
    assert_eq!(r.fake.lock().prop_u32(DP_EVF_OUTPUT_DEVICE), 1);
    assert!(
        ctl.live_view_start().is_err(),
        "niet tijdens een belichting"
    );
    until_ready(&mut r, Duration::from_millis(100));
    r.cam.download().unwrap();
    ctl.live_view_start().unwrap();
    ctl.live_view_stop().unwrap();
    assert_eq!(r.fake.lock().prop_u32(DP_EVF_OUTPUT_DEVICE), 1);
}

#[test]
fn viewfinder_records() {
    let mut b = Vec::new();
    b.extend(16u32.to_le_bytes());
    b.extend(5u32.to_le_bytes());
    b.extend(7u32.to_le_bytes());
    b.extend(9u32.to_le_bytes());
    b.extend((8 + TINY_JPEG.len() as u32).to_le_bytes());
    b.extend(9u32.to_le_bytes());
    b.extend(TINY_JPEG);
    b.extend(12u32.to_le_bytes());
    b.extend(17u32.to_le_bytes()); // histogram, overgeslagen
    b.extend([0, 0, 0, 0]);
    let v = parse_viewfinder(&b);
    assert_eq!(v.zoom_position, Some((7, 9)));
    assert_eq!(v.jpeg.as_deref(), Some(TINY_JPEG));
    // afgekapt record: niets kapot
    let v = parse_viewfinder(&b[..30]);
    assert_eq!(v.zoom_position, Some((7, 9)));
    assert!(v.jpeg.is_none());
}

#[test]
fn demo_ids_and_canon_filter() {
    assert!(is_demo_id(" NEP "));
    assert!(!is_demo_id("usb:1:4"));
    let e = |v: Option<u16>, n: &str| crate::ptp::PtpDeviceEntry {
        id: "x".into(),
        name: n.into(),
        manufacturer: String::new(),
        vendor_id: v,
        product_id: None,
    };
    assert!(is_canon_entry(&e(Some(0x04A9), "")));
    assert!(!is_canon_entry(&e(Some(0x04B0), "Canon? nee, Nikon")));
    assert!(is_canon_entry(&e(None, "Canon EOS 6D")));
    assert!(!is_canon_entry(&e(None, "Nikon D750")));
}

// ───────────────────────────── Via de hub ─────────────────────────────

#[test]
fn end_to_end_through_the_device_hub() {
    use crate::manager::{CancelToken, DeviceHub, HubOptions};
    let clock: Arc<dyn Clock> = Arc::new(RealClock::default());
    let fake = FakeEos::new(clock.clone());
    fake.with(|s| s.readout = Duration::from_millis(30));
    let cam = CanonCamera::with_clock(Box::new(fake.clone()), clock);
    let ctl = cam.control();
    let hub = DeviceHub::with_options(HubOptions {
        poll_idle: Duration::from_millis(20),
        poll_busy: Duration::from_millis(10),
        poll_exposing: Duration::from_millis(10),
        ..HubOptions::default()
    });
    hub.attach_camera(Box::new(cam));
    hub.connect_and_wait(crate::DeviceKind::Camera, Duration::from_secs(10))
        .unwrap();
    // met de sluitertijd van de camera
    let f = hub
        .expose_and_wait(
            Exposure {
                seconds: 0.25,
                ..Exposure::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!((f.width, f.height), (46, 34));
    assert_eq!(f.exposure_s, 0.25);
    assert!(f.raw_file.is_some());
    // bulb met de timerdraad
    fake.set_dial(4);
    ctl.refresh().unwrap();
    let f = hub
        .expose_and_wait(
            Exposure {
                seconds: 0.3,
                ..Exposure::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert!((f.exposure_s - 0.3).abs() < 0.05, "{}", f.exposure_s);
    let shot = fake.lock().shots.last().cloned().unwrap();
    assert!(shot.bulb);
    let d = (shot.end - shot.start).as_secs_f64();
    assert!((d - 0.3).abs() < 0.05, "{d}");
}
