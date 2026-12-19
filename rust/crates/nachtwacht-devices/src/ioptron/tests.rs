//! Tests tegen de nagebootste montering (geen echte poort nodig).

use super::testing::{FakeClock, FakeIoptron, Fault};
use super::*;
use chrono::{NaiveDate, TimeZone};

// ───────────────────────────── Velden ─────────────────────────────

#[test]
fn ra_and_dec_formatting_edges() {
    // Dec −00°00′30″
    assert_eq!(cmd_target_dec(-30.0 / 3600.0), ":Sd-00003000#");
    assert_eq!(cmd_target_dec(0.0), ":Sd+00000000#");
    assert_eq!(cmd_target_dec(90.0), ":Sd+32400000#");
    assert_eq!(cmd_target_dec(-90.0), ":Sd-32400000#");
    // RA 23u59m59,999s
    let ra = 23.0 + 59.0 / 60.0 + 59.999 / 3600.0;
    assert_eq!(cmd_target_ra(ra), ":Sr86399999#");
    assert_eq!(cmd_target_ra(0.0), ":Sr00000000#");
    assert_eq!(cmd_target_ra(24.0), ":Sr00000000#");
    assert_eq!(cmd_target_ra(-1.0), ":Sr82800000#");
    assert_eq!(cmd_target_ra(5.5), ":Sr19800000#");
}

#[test]
fn gec_parses_signs_and_edges() {
    let (ra, dec) = parse_gec(b"-0000300086399999#").unwrap();
    assert!((dec - (-30.0 / 3600.0)).abs() < 1e-9);
    assert!((ra - 86_399_999.0 / 3_600_000.0).abs() < 1e-9);
    let (ra, dec) = parse_gec(b"+3240000000000000#").unwrap();
    assert_eq!((ra, dec), (0.0, 90.0));
    // 86 400 000 ms is 24u = 0u
    assert_eq!(parse_gec(b"+0000000086400000#").unwrap().0, 0.0);
    for bad in [
        &b"+000030008639999#"[..], // te kort
        b"*0000300086399999#",     // geen teken
        b"+00003000863999x9#",     // geen cijfer
        b"+3240000100000000#",     // voorbij de pool
        b"+0000000086400001#",     // RA te groot
        b"",
    ] {
        assert_eq!(parse_gec(bad), None, "{}", String::from_utf8_lossy(bad));
    }
}

#[test]
fn site_formatting_west_and_south() {
    assert_eq!(cmd_longitude(-4.9), ":Sg-017640#");
    assert_eq!(cmd_longitude(4.9), ":Sg+017640#");
    assert_eq!(cmd_longitude(180.0), ":Sg+648000#");
    assert_eq!(cmd_longitude(-180.0), ":Sg+648000#");
    assert_eq!(cmd_longitude(359.0), ":Sg-003600#");
    assert_eq!(cmd_latitude(-33.8688), ":St-121928#");
    assert_eq!(cmd_latitude(52.37), ":St+188532#");
    assert_eq!(cmd_latitude(-90.0), ":St-324000#");
    assert_eq!(cmd_utc_offset(-300), ":SG-300#");
    assert_eq!(cmd_utc_offset(60), ":SG+060#");
    assert_eq!(cmd_utc_offset(0), ":SG+000#");
}

#[test]
fn gls_parses_every_field() {
    // lengte −4,9°, breedte −33,8688° (+90° = 202 072″), GPS geldig, geparkeerd, maan,
    // pijlstand 9, tijdbron GPS, zuidelijk halfrond
    let g = parse_gls(b"-017640202072261930#").unwrap();
    assert_eq!(g.lon_arcsec, -17_640);
    assert!((g.lon_deg + 4.9).abs() < 1e-9);
    assert_eq!(g.lat_arcsec, -121_928);
    assert!((g.lat_deg + 121_928.0 / 3600.0).abs() < 1e-9);
    assert_eq!(g.gps, GpsStatus::Valid);
    assert_eq!(g.system, SystemStatus::Parked);
    assert_eq!(g.tracking_rate, 1);
    assert_eq!(g.arrow_speed, 9);
    assert_eq!(g.time_source, TimeSource::Gps);
    assert!(!g.north);
    for (d, s) in [
        (b'0', SystemStatus::Stopped),
        (b'1', SystemStatus::Tracking),
        (b'2', SystemStatus::Slewing),
        (b'3', SystemStatus::Guiding),
        (b'4', SystemStatus::MeridianFlip),
        (b'5', SystemStatus::TrackingPec),
        (b'6', SystemStatus::Parked),
        (b'7', SystemStatus::Home),
    ] {
        let mut a = *b"+017640512532101211#";
        a[14] = d;
        assert_eq!(parse_gls(&a).unwrap().system, s);
    }
    let g = parse_gls(b"+017640512532101211#").unwrap();
    assert!((g.lat_deg - 52.37).abs() < 1e-3 && g.north);
    assert_eq!(g.gps, GpsStatus::NoFix);
    assert_eq!(g.time_source, TimeSource::Serial);
    assert!(parse_gls(b"+017640512532181211#").is_none()); // status 8
    assert!(parse_gls(b"+017640512532101212#").is_none()); // halfrond 2
    assert!(parse_gls(b"+01764051253210121#").is_none()); // te kort
}

#[test]
fn glt_gives_utc() {
    // UTC−5, zomertijd aan, plaatselijk 2024-12-19 23:59:59
    let c = parse_glt(b"-3001241219235959#").unwrap();
    assert_eq!(c.utc_offset_min, -300);
    assert!(c.dst);
    let want = Utc.with_ymd_and_hms(2024, 12, 20, 3, 59, 59).unwrap();
    assert_eq!(c.utc(), want);
    let c = parse_glt(b"+0600240101000000#").unwrap();
    assert_eq!(
        c.utc(),
        Utc.with_ymd_and_hms(2023, 12, 31, 23, 0, 0).unwrap()
    );
    assert!(parse_glt(b"+0600241301000000#").is_none()); // maand 13
    assert!(parse_glt(b"+0602240101000000#").is_none()); // zomertijd 2
}

#[test]
fn small_answers() {
    let (alt, az) = parse_gac(b"-00360000129599999#").unwrap();
    assert!((alt + 1.0).abs() < 1e-9 && (az - 129_599_999.0 / 360_000.0).abs() < 1e-9);
    assert!(parse_gac(b"+0036000012959999#").is_none());
    assert_eq!(
        parse_fw(b"170106161220#"),
        Some(("170106".into(), "161220".into()))
    );
    assert_eq!(fw_date("170106"), "2017-01-06");
    assert_eq!(parse_mount_info(b"0025"), Some("0025".into()));
    assert_eq!(parse_mount_info(b"025#"), None);
    assert_eq!(parse_gsr(b"8#"), Some(8));
    assert_eq!(parse_gsr(b"6#"), None);
    assert_eq!(parse_gal(b"-05#"), Some(-5));
    assert_eq!(parse_gal(b"+30#"), Some(30));
    assert_eq!(parse_ag(b"5090#"), Some((0.5, 0.9)));
    assert_eq!(
        parse_gmt(b"114#"),
        Some(MeridianBehaviour {
            flip: true,
            degrees: 14
        })
    );
    assert_eq!(cmd_guide_rates(0.5, 0.9), ":RG5090#");
    assert_eq!(cmd_altitude_limit(-5), ":SAL-05#");
    assert_eq!(
        cmd_meridian(MeridianBehaviour {
            flip: false,
            degrees: 7
        }),
        ":SMT007#"
    );
    assert_eq!(cmd_custom_rate(1.0), ":RR10000#");
    assert_eq!(cmd_pulse('n', 500), ":Mn00500#");
    assert_eq!(cmd_pulse('w', 200_000), ":Mw99999#");
    let t = NaiveDate::from_ymd_opt(2026, 1, 2)
        .unwrap()
        .and_hms_opt(3, 4, 5)
        .unwrap();
    assert_eq!(cmd_date(t), ":SC260102#");
    assert_eq!(cmd_time(t), ":SL030405#");
}

#[test]
fn arrow_speeds() {
    let s = SIDEREAL_DEG_S;
    assert!((arrow_speed_deg_s(1, 1440.0) - s).abs() < 1e-12);
    assert!((arrow_speed_deg_s(9, 1440.0) - 1440.0 * s).abs() < 1e-9);
    assert!((arrow_speed_deg_s(9, 840.0) - 840.0 * s).abs() < 1e-9);
    assert_eq!(nearest_arrow_speed(s, 1440.0), 1);
    assert_eq!(nearest_arrow_speed(-16.0 * s, 1440.0), 4);
    assert_eq!(nearest_arrow_speed(0.5, 1440.0), 6); // 0,5°/s ≈ 120× → 128×
    assert_eq!(nearest_arrow_speed(100.0, 1440.0), 9);
    assert_eq!(nearest_arrow_speed(1e-6, 1440.0), 1);
}

// ───────────────────────────── Driver ─────────────────────────────

fn mount(fake: &FakeIoptron) -> IoptronMount {
    let mut m = IoptronMount::with_transport(Box::new(fake.clone()), "TEST", 9600);
    m.clock_refresh = Duration::ZERO;
    m
}

fn connected(fake: &FakeIoptron) -> IoptronMount {
    let mut m = mount(fake);
    m.connect().unwrap();
    m
}

/// RA (uren) die nu op uurhoek `ha_h` staat volgens de nagebootste montering.
fn ra_at(fake: &FakeIoptron, ha_h: f64) -> f64 {
    (fake.state().lst_deg() / 15.0 - ha_h).rem_euclid(24.0)
}

#[test]
fn connect_reads_model_and_firmware() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    assert!(m.is_connected().unwrap());
    let info = m.info().unwrap();
    assert_eq!(info.name, "iOptron CEM25(/P)");
    assert!(
        info.description.contains("2021-01-05"),
        "{}",
        info.description
    );
    assert!(!info.description.contains("ouder dan"));
    let log = fake.log();
    assert_eq!(&log[..3], [":MountInfo#", ":FW1#", ":FW2#"]);
    assert_eq!(m.model().unwrap().code, "0025");
    assert_eq!(m.baud(), 9600);
    let caps = m.caps().unwrap();
    assert_eq!(caps.axis_rates[0].len(), 9);
    assert_eq!(caps.axis_rates[0][0].0, caps.axis_rates[0][0].1);
    assert!((caps.axis_rates[1][8].0 - 1440.0 * SIDEREAL_DEG_S).abs() < 1e-9);
    assert!(caps.can_report_pier_side && caps.can_find_home);
    assert_eq!(caps.tracking_rates.len(), 4);
    // na verbinden: in de nulstand, pierzijde een gok
    let st = m.status().unwrap();
    assert!(st.at_home && !st.tracking && !st.slewing && !st.parked);
    assert!(m.pier_side_is_estimate());
    m.disconnect().unwrap();
    assert!(!m.is_connected().unwrap());
    assert!(matches!(m.status(), Err(DeviceError::NotConnected(_))));
}

#[test]
fn old_firmware_only_warns() {
    let fake = FakeIoptron::new();
    fake.state().fw1 = "160101160101".into();
    let mut m = connected(&fake);
    let d = m.info().unwrap().description;
    assert!(d.contains("ouder dan 2017-01-06"), "{d}");
}

#[test]
fn cem60_has_slower_top_speed() {
    let fake = FakeIoptron::new();
    fake.state().model = "0060".into();
    let mut m = connected(&fake);
    let caps = m.caps().unwrap();
    assert!((caps.axis_rates[0][8].0 - 840.0 * SIDEREAL_DEG_S).abs() < 1e-9);
}

#[test]
fn alt_az_models_are_refused() {
    for code in ["0046", "5010", "5035"] {
        let fake = FakeIoptron::new();
        fake.state().model = code.into();
        let mut m = mount(&fake);
        let e = m.connect().unwrap_err();
        assert!(matches!(e, DeviceError::NotSupported(_)), "{code}: {e:?}");
        assert!(e.to_string().contains("alt-az"));
        assert!(!m.is_connected().unwrap(), "{code}: poort moet dicht");
    }
}

#[test]
fn baud_falls_back_to_115200() {
    let fake = FakeIoptron::new();
    fake.state().bauds = vec![115_200];
    let mut m = IoptronMount::with_transport(Box::new(fake.clone()), "TEST", 0);
    m.connect().unwrap();
    assert_eq!(fake.state().open_log, [9600, 115_200]);
    assert_eq!(m.baud(), 115_200);

    // met een vaste baudrate geen tweede poging
    let fake = FakeIoptron::new();
    fake.state().bauds = vec![115_200];
    let mut m = IoptronMount::with_transport(Box::new(fake.clone()), "TEST", 9600);
    let e = m.connect().unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)), "{e:?}");
    assert_eq!(fake.state().open_log, [9600]);
    assert!(!m.is_connected().unwrap());
}

#[test]
fn slew_is_accepted_and_arrives() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    let ra = ra_at(&fake, 1.0);
    fake.clear_log();
    m.slew_to(ra, 40.0).unwrap();
    let log = fake.log();
    assert_eq!(log[0], ":GLS#");
    assert_eq!(log[1], cmd_target_ra(ra));
    assert_eq!(log[2], ":Sd+14400000#");
    assert_eq!(log[3], ":MS#");
    let st = m.status().unwrap();
    assert!(st.slewing && st.tracking && !st.at_home);
    assert_eq!(st.pier_side, PierSide::East);
    assert!(!m.pier_side_is_estimate());
    fake.advance(Duration::from_secs(60));
    let st = m.status().unwrap();
    assert!(!st.slewing && st.tracking);
    assert!((st.ra_h - ra).abs() < 1e-4 && (st.dec_deg - 40.0).abs() < 1e-4);
    assert_eq!(st.pier_side, PierSide::East);
    assert_eq!(m.pier_side_basis(), PierSideBasis::Slew);
    let lst = st.sidereal_time_h.unwrap();
    assert!((lst - fake.state().lst_deg() / 15.0).abs() < 1e-3);
}

#[test]
fn slew_below_mount_limit_is_refused() {
    let fake = FakeIoptron::new();
    fake.state().altitude_limit = 30;
    let mut m = connected(&fake);
    // Dec −10° op de meridiaan staat in Amsterdam op ~27,6°
    let ra = ra_at(&fake, 0.0);
    let e = m.slew_to(ra, -10.0).unwrap_err();
    assert!(matches!(e, DeviceError::Invalid(_)), "{e:?}");
    assert!(e.to_string().contains("hoogtegrens"), "{e}");
    assert!(!fake.state().slewing());
    // erboven mag wel
    m.slew_to(ra, 20.0).unwrap();
    assert!(fake.state().slewing());
}

#[test]
fn invalid_positions_are_refused_without_io() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.clear_log();
    assert!(matches!(
        m.slew_to(f64::NAN, 0.0),
        Err(DeviceError::Invalid(_))
    ));
    assert!(matches!(m.sync_to(1.0, 91.0), Err(DeviceError::Invalid(_))));
    assert!(fake.log().is_empty());
}

#[test]
fn sync_sets_position() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.place(10.0, 20.0, true);
    m.sync_to(3.25, -12.5).unwrap();
    let log = fake.log();
    assert_eq!(
        &log[log.len() - 3..],
        [":Sr11700000#", ":Sd-04500000#", ":CM#"]
    );
    let st = m.status().unwrap();
    assert!((st.ra_h - 3.25).abs() < 1e-6 && (st.dec_deg + 12.5).abs() < 1e-6);
}

#[test]
fn park_unpark_and_home() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.place(ra_at(&fake, 2.0) * 15.0, 30.0, true);
    m.park().unwrap();
    let st = m.status().unwrap();
    assert!(st.slewing && !st.parked && !st.tracking);
    fake.advance(Duration::from_secs(120));
    let st = m.status().unwrap();
    assert!(st.parked && !st.slewing && !st.tracking);
    // geparkeerd: richten, volgen en bewegen worden geweigerd, niet vanzelf ontparkeerd
    let e = m.slew_to(1.0, 10.0).unwrap_err();
    assert!(e.to_string().contains("geparkeerd"), "{e}");
    assert!(!fake.log().contains(&":MS#".to_string()));
    assert!(m.set_tracking(true).is_err());
    assert!(m.move_axis(Axis::Ra, 1.0).is_err());
    assert!(m.find_home().is_err());
    m.unpark().unwrap();
    assert!(fake.log().ends_with(&[":MP0#".to_string()]));
    let st = m.status().unwrap();
    assert!(!st.parked);
    m.find_home().unwrap();
    assert!(m.status().unwrap().slewing);
    fake.advance(Duration::from_secs(120));
    let st = m.status().unwrap();
    assert!(st.at_home && !st.slewing && !st.tracking);
    // zelf de nulstand vastleggen
    fake.place(10.0, 10.0, false);
    assert!(!m.status().unwrap().at_home);
    m.set_zero_position().unwrap();
    assert!(m.status().unwrap().at_home);
}

#[test]
fn park_refused_while_slewing() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    m.slew_to(ra_at(&fake, 1.0), 50.0).unwrap();
    let e = m.park().unwrap_err();
    assert!(matches!(e, DeviceError::Invalid(_)));
}

#[test]
fn tracking_and_rates() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.place(0.0, 0.0, false);
    fake.clear_log();
    m.set_tracking(true).unwrap();
    assert!(m.status().unwrap().tracking);
    m.set_tracking(false).unwrap();
    assert!(!m.status().unwrap().tracking);
    for (rate, cmd) in [
        (TrackingRate::Lunar, ":RT1#"),
        (TrackingRate::Solar, ":RT2#"),
        (TrackingRate::King, ":RT3#"),
        (TrackingRate::Sidereal, ":RT0#"),
    ] {
        m.set_tracking_rate(rate).unwrap();
        assert!(fake.log().contains(&cmd.to_string()));
        assert_eq!(m.status().unwrap().tracking_rate, rate);
    }
    assert!(fake.log().starts_with(&[":ST1#".to_string()]));
    m.set_custom_tracking_rate(1.0021).unwrap();
    assert!(fake
        .log()
        .ends_with(&[":RT4#".to_string(), ":RR10021#".to_string()]));
    assert_eq!(fake.state().custom_rate, 10_021);
    // eigen snelheid wordt als siderisch gemeld
    assert_eq!(m.status().unwrap().tracking_rate, TrackingRate::Sidereal);
}

#[test]
fn pulse_guide_and_arrow_bytes() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.place(100.0, 10.0, true);
    fake.clear_log();
    m.pulse_guide(GuideDirection::North, 500).unwrap();
    m.pulse_guide(GuideDirection::South, 1).unwrap();
    m.pulse_guide(GuideDirection::East, 120_000).unwrap();
    m.pulse_guide(GuideDirection::West, 99_999).unwrap();
    m.pulse_guide(GuideDirection::West, 0).unwrap();
    assert_eq!(
        fake.log(),
        [":Mn00500#", ":Ms00001#", ":Me99999#", ":Mw99999#"]
    );
    assert_eq!(
        fake.state().pulses,
        [('n', 500), ('s', 1), ('e', 99_999), ('w', 99_999)]
    );

    fake.clear_log();
    m.move_axis(Axis::Ra, 0.5).unwrap();
    m.move_axis(Axis::Dec, -16.0 * SIDEREAL_DEG_S).unwrap();
    assert_eq!(fake.state().arrow, [1, -1]);
    m.move_axis(Axis::Ra, -6.0).unwrap();
    m.move_axis(Axis::Dec, 2.0 * SIDEREAL_DEG_S).unwrap();
    assert_eq!(fake.state().arrow, [-1, 1]);
    m.move_axis(Axis::Ra, 0.0).unwrap();
    assert_eq!(fake.state().arrow, [0, 1]);
    m.move_axis(Axis::Dec, 0.0).unwrap();
    assert_eq!(fake.state().arrow, [0, 0]);
    assert_eq!(
        fake.log(),
        [":SR6#", ":me#", ":SR4#", ":ms#", ":SR9#", ":mw#", ":SR2#", ":mn#", ":qR#", ":qD#"]
    );
    // positieve RA-snelheid laat RA oplopen (zoals de simulator)
    m.move_axis(Axis::Ra, arrow_speed_deg_s(5, 1440.0)).unwrap();
    let before = m.status().unwrap().ra_h;
    fake.advance(Duration::from_secs(10));
    let after = m.status().unwrap().ra_h;
    assert!(after > before, "{before} → {after}");
    fake.clear_log();
    m.abort_slew().unwrap();
    assert_eq!(fake.log(), [":Q#", ":q#"]);
    assert_eq!(fake.state().arrow, [0, 0]);
}

#[test]
fn site_and_time_round_trip() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    m.set_site(-33.8688, 151.2093, 58.0).unwrap();
    {
        let s = fake.state();
        assert_eq!(s.lat_arcsec, -121_928);
        assert_eq!(s.lon_arcsec, 544_353);
        assert!(!s.north);
    }
    m.set_site(52.0, -4.9, 0.0).unwrap();
    assert_eq!(fake.state().lon_arcsec, -17_640);
    assert!(fake.state().north);
    let st = m.status().unwrap();
    assert!((st.site_lat_deg.unwrap() - 52.0).abs() < 1e-9);
    assert!((st.site_lon_deg.unwrap() + 4.9).abs() < 1e-9);
    assert_eq!(st.site_elevation_m, None);

    let t = Utc.with_ymd_and_hms(2026, 3, 29, 23, 59, 58).unwrap();
    fake.clear_log();
    m.set_utc(t).unwrap();
    assert_eq!(
        fake.log(),
        [":SG+000#", ":SDS0#", ":SC260329#", ":SL235958#"]
    );
    {
        let s = fake.state();
        assert_eq!((s.utc_offset_min, s.dst, s.time_source), (0, false, 1));
        assert!((s.utc() - t).num_milliseconds().abs() < 1000);
    }
    let st = m.status().unwrap();
    assert!((st.utc.unwrap() - t).num_milliseconds().abs() < 1500);
    let lst = nachtwacht_core::ephem::last_deg(t, -4.9) / 15.0;
    assert!((st.sidereal_time_h.unwrap() - lst).abs() < 0.001);
}

#[test]
fn mount_clock_with_offset_and_dst() {
    let fake = FakeIoptron::new();
    {
        let mut s = fake.state();
        s.utc_offset_min = 60;
        s.dst = true;
    }
    let mut m = connected(&fake);
    let st = m.status().unwrap();
    let want = fake.state().utc();
    assert!((st.utc.unwrap() - want).num_seconds().abs() <= 1);
}

#[test]
fn silence_gives_timeout() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.inject(Fault::Silence);
    let e = m.status().unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)), "{e:?}");
    // daarna gewoon weer
    m.status().unwrap();
    // een onbekende opdracht krijgt geen antwoord
    let e = m
        .control()
        .with_link(|l| l.query(":XYZ#", |b| (!b.is_empty()).then(|| b.to_vec())))
        .unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)));
    let e = m
        .control()
        .with_link(|l| l.query(":Sr123#", |b| (!b.is_empty()).then(|| b.to_vec())))
        .unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)));
}

#[test]
fn garbage_and_truncation_are_retried_once() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    for f in [Fault::Garbage, Fault::Truncated] {
        fake.clear_log();
        fake.inject(f);
        m.status().unwrap();
        let log = fake.log();
        assert_eq!(&log[..2], [":GLS#", ":GLS#"], "{f:?}");
    }
    // ook bij een `1`-antwoord
    fake.clear_log();
    fake.inject(Fault::Garbage);
    m.set_tracking(true).unwrap();
    assert_eq!(fake.log(), [":ST1#", ":ST1#"]);
    // twee keer onzin: opgeven
    fake.inject(Fault::Garbage);
    fake.inject(Fault::Garbage);
    let e = m.status().unwrap_err();
    assert!(matches!(e, DeviceError::Io(_)), "{e:?}");
    m.status().unwrap();
}

#[test]
fn late_answer_does_not_spoil_the_next() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    fake.place(45.0, 12.0, true);
    fake.inject(Fault::Late);
    assert!(matches!(m.status(), Err(DeviceError::Timeout(_))));
    // het late GLS-antwoord ligt nu klaar; het volgende antwoord moet toch kloppen
    let st = m.status().unwrap();
    assert!((st.dec_deg - 12.0).abs() < 1e-6);
}

#[test]
fn pier_side_across_slew_tracking_and_flip() {
    let fake = FakeIoptron::new();
    let mut m = connected(&fake);
    // doel 1 u ten oosten van de meridiaan: telescoop west van de pier
    let ra = ra_at(&fake, -1.0);
    assert_eq!(m.destination_pier_side(ra, 30.0).unwrap(), PierSide::West);
    assert_eq!(
        m.destination_pier_side(ra_at(&fake, 0.5), 30.0).unwrap(),
        PierSide::East
    );
    m.slew_to(ra, 30.0).unwrap();
    assert_eq!(m.status().unwrap().pier_side, PierSide::West);
    fake.advance(Duration::from_secs(60));
    let st = m.status().unwrap();
    assert!(!st.slewing && st.tracking);
    assert_eq!(st.pier_side, PierSide::West);
    // 2 u volgen: voorbij de meridiaan, maar nog steeds west
    fake.advance(Duration::from_secs(7200));
    let st = m.status().unwrap();
    let ha = st.sidereal_time_h.unwrap() - st.ra_h;
    assert!(nachtwacht_core::ephem::wrap180(ha * 15.0) > 0.0);
    assert_eq!(st.pier_side, PierSide::West);
    // meridiaanwissel: status 4 zet de kant om
    fake.begin_meridian_flip(Duration::from_secs(30));
    let st = m.status().unwrap();
    assert!(st.slewing);
    assert_eq!(st.pier_side, PierSide::East);
    assert_eq!(m.pier_side_basis(), PierSideBasis::Flip);
    fake.advance(Duration::from_secs(31));
    let st = m.status().unwrap();
    assert!(!st.slewing && st.tracking);
    assert_eq!(st.pier_side, PierSide::East);
    assert!(!m.pier_side_is_estimate());
}

#[test]
fn pier_side_guess_after_connect() {
    let fake = FakeIoptron::new();
    let ra = ra_at(&fake, -2.0) * 15.0;
    fake.place(ra, 20.0, true);
    let mut m = connected(&fake);
    assert_eq!(m.status().unwrap().pier_side, PierSide::West);
    assert!(m.pier_side_is_estimate());
    assert_eq!(m.pier_side_basis(), PierSideBasis::Guess);
}

#[test]
fn extras_round_trip() {
    let fake = FakeIoptron::new();
    let m = connected(&fake);
    let ctl = m.control();
    ctl.set_guide_rates(0.3, 0.75).unwrap();
    ctl.set_altitude_limit(-5).unwrap();
    ctl.set_meridian_behaviour(MeridianBehaviour {
        flip: true,
        degrees: 12,
    })
    .unwrap();
    ctl.set_max_slew_speed(8).unwrap();
    let x = ctl.read_extras().unwrap();
    assert_eq!(x.model_code, "0025");
    assert_eq!(x.model_name, "iOptron CEM25(/P)");
    assert_eq!(x.guide_rates, (0.3, 0.75));
    assert_eq!(x.altitude_limit_deg, -5);
    assert_eq!(
        x.meridian,
        MeridianBehaviour {
            flip: true,
            degrees: 12
        }
    );
    assert_eq!(x.max_slew_speed, 8);
    assert_eq!(x.gps, GpsStatus::NoFix);
    assert_eq!(x.time_source, TimeSource::HandController);
    assert!(x.north);
    assert_eq!(x.firmware.mainboard.as_deref(), Some("2021-01-05"));
    assert!(ctl.set_guide_rates(1.2, 0.5).is_err());
    assert!(ctl.set_altitude_limit(95).is_err());
    assert!(ctl.set_max_slew_speed(6).is_err());
    assert_eq!(m.gps_status().unwrap(), GpsStatus::NoFix);
    assert_eq!(m.time_source().unwrap(), TimeSource::HandController);
    let log = fake.log();
    for c in [":RG3075#", ":SAL-05#", ":SMT112#", ":MSR8#"] {
        assert!(log.contains(&c.to_string()), "{c}");
    }
}

#[test]
fn fake_ignores_malformed_commands() {
    let mut fake = FakeIoptron::new();
    fake.open(9600).unwrap();
    // zonder `:`, te kort, onderbroken door een nieuwe `:`
    fake.write_all(b"GLS#:Sr1234#:GL:GLS#").unwrap();
    let a = fake.read_until_hash(64, Duration::ZERO).unwrap();
    assert!(parse_gls(&a).is_some(), "{}", String::from_utf8_lossy(&a));
    assert!(fake.read_until_hash(64, Duration::ZERO).unwrap().is_empty());
    assert_eq!(fake.log(), [":Sr1234#", ":GLS#"]);
}

// ───────────────────────────── Via de hub ─────────────────────────────

#[test]
fn end_to_end_through_the_hub() {
    use crate::manager::{jnow_to_j2000, CancelToken, ConnState, DeviceHub, HubOptions};

    let fake = FakeIoptron::new();
    fake.state().slew_speed_deg_s = 60.0;
    fake.set_clock(FakeClock::Scaled(1.0));
    let hub = DeviceHub::with_options(HubOptions {
        poll_idle: Duration::from_millis(30),
        poll_busy: Duration::from_millis(15),
        ..HubOptions::default()
    });
    let mut dev = IoptronMount::with_transport(Box::new(fake.clone()), "TEST", 0);
    dev.clock_refresh = Duration::ZERO;
    let ctl = dev.control();
    hub.attach_mount(Box::new(dev));
    let t = Duration::from_secs(10);
    hub.connect_and_wait(DeviceKind::Mount, t).unwrap();
    let snap = hub.snapshot();
    let v = snap.mount.unwrap();
    assert_eq!(v.state.conn, ConnState::Connected);
    assert_eq!(v.state.info.unwrap().name, "iOptron CEM25(/P)");
    assert!(v.caps.unwrap().can_slew);
    assert_eq!(ctl.model().unwrap().code, "0025");

    let now = Utc::now();
    let lst = nachtwacht_core::ephem::last_deg(now, 4.90) / 15.0;
    let (ra, dec) = jnow_to_j2000((lst - 1.0).rem_euclid(24.0), 60.0, now);
    let cancel = CancelToken::new();
    hub.slew_and_wait(ra, dec, t, &cancel).unwrap();
    let st = hub.snapshot().mount.unwrap().status.unwrap();
    assert!(!st.slewing && st.tracking);
    assert_eq!(st.pier_side, PierSide::East);
    assert!(fake.log().contains(&":MS#".to_string()));

    // de extra's werken terwijl de hub de montering heeft
    assert_eq!(ctl.max_slew_speed().unwrap(), 9);

    hub.park_and_wait(t, &cancel).unwrap();
    assert!(hub.snapshot().mount.unwrap().status.unwrap().parked);
    assert!(fake.state().parked);
    hub.disconnect(DeviceKind::Mount);
}
