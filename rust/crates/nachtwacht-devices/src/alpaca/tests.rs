//! Tests tegen een nagebootste Alpaca-server op een eigen poort (geen netwerk nodig).

use super::*;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

/// Een ontvangen verzoek.
#[derive(Debug, Clone)]
struct Req {
    method: String,
    /// Pad zonder query, bv. `/api/v1/telescope/0/slewing`.
    path: String,
    /// Query (GET) of formulier (PUT).
    params: HashMap<String, String>,
    accept: String,
}

enum Resp {
    Json(Value),
    Error(i64, &'static str),
    Http(u16, &'static str),
    Bytes(Vec<u8>),
}

struct Fake {
    port: u16,
    log: Arc<Mutex<Vec<Req>>>,
}

fn decode(s: &str) -> HashMap<String, String> {
    let pct = |t: &str| {
        let b = t.replace('+', " ");
        let b = b.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("00");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'?'));
                i += 3;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).to_string()
    };
    s.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (pct(k), pct(v))
        })
        .collect()
}

/// Start een server; `handler` beantwoordt elk verzoek.
fn fake(handler: impl Fn(&Req) -> Resp + Send + 'static) -> Fake {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                continue;
            }
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let target = parts.next().unwrap_or("").to_string();
            let (mut length, mut accept) = (0usize, String::new());
            loop {
                let mut h = String::new();
                if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                    break;
                }
                let (k, v) = h.split_once(':').unwrap_or((&h, ""));
                match k.to_ascii_lowercase().as_str() {
                    "content-length" => length = v.trim().parse().unwrap_or(0),
                    "accept" => accept = v.trim().to_string(),
                    _ => {}
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body).unwrap();
            let (path, query) = target.split_once('?').unwrap_or((&target, ""));
            let params = if method == "PUT" {
                decode(&String::from_utf8_lossy(&body))
            } else {
                decode(query)
            };
            let req = Req {
                method,
                path: path.to_string(),
                params,
                accept,
            };
            let txn: u64 = req
                .params
                .get("ClientTransactionID")
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let wrap = |value: Value, code: i64, msg: &str| {
                serde_json::json!({
                    "Value": value, "ErrorNumber": code, "ErrorMessage": msg,
                    "ClientTransactionID": txn, "ServerTransactionID": 1
                })
                .to_string()
                .into_bytes()
            };
            let (status, ctype, bytes) = match handler(&req) {
                Resp::Json(v) => (200, "application/json", wrap(v, 0, "")),
                Resp::Error(code, msg) => (200, "application/json", wrap(Value::Null, code, msg)),
                Resp::Http(code, msg) => (code, "text/plain", msg.as_bytes().to_vec()),
                Resp::Bytes(b) => (200, "application/imagebytes", b),
            };
            log2.lock().unwrap().push(req);
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
        }
    });
    Fake { port, log }
}

impl Fake {
    fn puts(&self) -> Vec<Req> {
        let log = self.log.lock().unwrap();
        log.iter().filter(|r| r.method == "PUT").cloned().collect()
    }
}

fn prop(req: &Req) -> &str {
    req.path.rsplit('/').next().unwrap_or("")
}

const NOT_IMPLEMENTED: Resp = Resp::Error(0x400, "niet aanwezig");

#[test]
fn error_numbers_become_our_error_kinds() {
    assert!(matches!(
        map_error(0x400, "x"),
        DeviceError::NotSupported(_)
    ));
    assert!(matches!(
        map_error(0x40C, "x"),
        DeviceError::NotSupported(_)
    ));
    assert!(matches!(map_error(0x401, "x"), DeviceError::Invalid(_)));
    assert!(matches!(map_error(0x408, "x"), DeviceError::Invalid(_)));
    assert!(matches!(map_error(0x40B, "x"), DeviceError::Invalid(_)));
    assert!(matches!(
        map_error(0x407, "x"),
        DeviceError::NotConnected(_)
    ));
    assert_eq!(
        map_error(0x500, "kapot"),
        DeviceError::Driver {
            code: 0x500,
            message: "kapot".into()
        }
    );
    // Zonder tekst van de driver staat het nummer in de melding.
    assert!(map_error(0x500, "").to_string().contains("0x500"));
}

#[test]
fn discovery_reply_gives_the_port() {
    assert_eq!(
        parse_discovery_reply(br#"{"AlpacaPort": 11111}"#),
        Some(11111)
    );
    assert_eq!(
        parse_discovery_reply(br#"{"alpacaport":32323}"#),
        Some(32323)
    );
    assert_eq!(parse_discovery_reply(br#"{"AlpacaPort": 0}"#), None);
    assert_eq!(parse_discovery_reply(br#"{"AlpacaPort": 70000}"#), None);
    assert_eq!(parse_discovery_reply(b"hallo"), None);
}

#[test]
fn times_with_and_without_zone() {
    let a = parse_time("2026-12-18T22:40:21.5Z").unwrap();
    let b = parse_time("2026-12-18T22:40:21.5").unwrap();
    assert_eq!(a, b);
    assert_eq!(a.timestamp(), 1797633621);
    assert!(parse_time("gisteren").is_none());
}

#[test]
fn management_lists_only_known_kinds() {
    let f = fake(|r| match r.path.as_str() {
        "/management/v1/description" => Resp::Json(serde_json::json!({
            "ServerName": "Nep", "Manufacturer": "Test", "ManufacturerVersion": "1.2", "Location": "Balkon"
        })),
        "/management/v1/configureddevices" => Resp::Json(serde_json::json!([
            {"DeviceName": "Montering", "DeviceType": "Telescope", "DeviceNumber": 0, "UniqueID": "a"},
            {"DeviceName": "Koepel", "DeviceType": "Dome", "DeviceNumber": 0, "UniqueID": "b"},
            {"DeviceName": "Wiel", "DeviceType": "filterwheel", "DeviceNumber": 2, "UniqueID": "c"}
        ])),
        _ => Resp::Http(404, "nee"),
    });
    let s = server_info("127.0.0.1", f.port).unwrap();
    assert_eq!(
        (s.server_name.as_str(), s.location.as_str()),
        ("Nep", "Balkon")
    );
    let d = configured_devices("127.0.0.1", f.port).unwrap();
    assert_eq!(d.len(), 2);
    assert_eq!((d[0].kind, d[0].number), (DeviceKind::Mount, 0));
    assert_eq!((d[1].kind, d[1].number), (DeviceKind::FilterWheel, 2));
}

#[test]
fn mount_status_survives_missing_properties_and_sends_ids() {
    let f = fake(|r| match prop(r) {
        "rightascension" => Resp::Json(5.5.into()),
        "declination" => Resp::Json((-5.25).into()),
        "equatorialsystem" => Resp::Json(2.into()),
        "tracking" => Resp::Json(true.into()),
        "slewing" => Resp::Json(false.into()),
        "sideofpier" => Resp::Json(1.into()),
        "utcdate" => Resp::Json("2026-12-18T22:40:21Z".into()),
        "sitelatitude" => Resp::Json(52.1.into()),
        "slewtocoordinatesasync" | "connected" => Resp::Json(Value::Null),
        "synctocoordinates" => Resp::Error(0x408, "geparkeerd"),
        "tracking_bad" => Resp::Http(400, "onbekende parameter"),
        _ => NOT_IMPLEMENTED,
    });
    let mut m = AlpacaMount::new("127.0.0.1", f.port, 0);
    m.connect().unwrap();
    let st = m.status().unwrap();
    assert_eq!((st.ra_h, st.dec_deg), (5.5, -5.25));
    assert_eq!(st.equinox, Equinox::J2000);
    assert!(st.tracking && !st.slewing && !st.parked);
    assert_eq!(st.pier_side, PierSide::West);
    assert_eq!(st.alt_deg, None);
    assert_eq!(st.site_lat_deg, Some(52.1));
    assert_eq!(st.site_lon_deg, None);
    assert_eq!(st.utc.unwrap().timestamp(), 1797633621);

    m.slew_to(1.25, 41.5).unwrap();
    assert!(matches!(m.sync_to(1.0, 2.0), Err(DeviceError::Invalid(t)) if t == "geparkeerd"));

    let puts = f.puts();
    let slew = puts
        .iter()
        .find(|r| prop(r) == "slewtocoordinatesasync")
        .unwrap();
    assert_eq!(slew.params["RightAscension"].parse::<f64>().unwrap(), 1.25);
    assert_eq!(slew.params["Declination"].parse::<f64>().unwrap(), 41.5);
    assert_eq!(puts[0].params["Connected"], "True");
    // Elk verzoek draagt hetzelfde ClientID en een oplopend transactienummer.
    let log = f.log.lock().unwrap();
    let ids: Vec<u64> = log
        .iter()
        .map(|r| r.params["ClientTransactionID"].parse().unwrap())
        .collect();
    assert!(ids.windows(2).all(|w| w[1] > w[0]));
    assert!(log
        .iter()
        .all(|r| r.params["ClientID"] == log[0].params["ClientID"]));
}

#[test]
fn http_errors_and_dead_server_are_reported() {
    let f = fake(|r| match prop(r) {
        "position" => Resp::Http(400, "Position ontbreekt"),
        _ => Resp::Http(500, "stuk"),
    });
    let mut w = AlpacaFilterWheel::new("127.0.0.1", f.port, 0);
    assert!(
        matches!(w.set_position(1), Err(DeviceError::Invalid(t)) if t.contains("Position ontbreekt"))
    );
    assert!(matches!(w.is_connected(), Err(DeviceError::Io(t)) if t.contains("500")));
    // Een poort waar niets luistert.
    let free = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut m = AlpacaMount::new("127.0.0.1", free, 0);
    assert!(matches!(
        m.status(),
        Err(DeviceError::Io(_) | DeviceError::Timeout(_))
    ));
}

#[test]
fn abort_also_stops_both_axes_and_tolerates_missing_moveaxis() {
    let f = fake(|r| match prop(r) {
        "moveaxis" => NOT_IMPLEMENTED,
        _ => Resp::Json(Value::Null),
    });
    let mut m = AlpacaMount::new("127.0.0.1", f.port, 0);
    m.abort_slew().unwrap();
    let names: Vec<String> = f.puts().iter().map(|r| prop(r).to_string()).collect();
    assert_eq!(names, ["moveaxis", "moveaxis", "abortslew"]);
}

#[test]
fn park_returns_at_once_and_reports_a_late_error() {
    let f = fake(|r| match prop(r) {
        "park" => {
            std::thread::sleep(Duration::from_millis(300));
            Resp::Error(0x500, "klem")
        }
        "rightascension" | "declination" => Resp::Json(1.0.into()),
        _ => NOT_IMPLEMENTED,
    });
    let mut m = AlpacaMount::new("127.0.0.1", f.port, 0);
    let t = Instant::now();
    m.park().unwrap();
    assert!(t.elapsed() < Duration::from_millis(200));
    std::thread::sleep(Duration::from_millis(900));
    assert!(matches!(
        m.status(),
        Err(DeviceError::Driver { code: 0x500, .. })
    ));
    assert!(m.status().is_ok());
}

/// Testbeeld 3 breed, 2 hoog: waarde = 10·y + x (rij voor rij: 0 1 2 / 10 11 12).
fn pixel(x: usize, y: usize) -> i32 {
    (10 * y + x) as i32
}

fn image_bytes(transmission: i32) -> Vec<u8> {
    let mut b = Vec::new();
    for v in [1, 0, 7, 9, 44, 2, transmission, 2, 3, 2, 0] {
        b.extend_from_slice(&i32::to_le_bytes(v));
    }
    for x in 0..3 {
        for y in 0..2 {
            match transmission {
                8 => b.extend_from_slice(&(pixel(x, y) as u16).to_le_bytes()),
                1 => b.extend_from_slice(&(pixel(x, y) as i16 - 5).to_le_bytes()),
                _ => b.extend_from_slice(&(pixel(x, y) + 70_000 * (x == 2) as i32).to_le_bytes()),
            }
        }
    }
    b
}

#[test]
fn image_bytes_are_turned_into_rows() {
    let (w, h, p, d) = decode_image_bytes(&image_bytes(8)).unwrap();
    assert_eq!((w, h, p), (3, 2, 1));
    assert_eq!(d, [0, 1, 2, 10, 11, 12]);
    // Int16 onder nul wordt 0; Int32 boven 65535 wordt 65535.
    assert_eq!(
        decode_image_bytes(&image_bytes(1)).unwrap().3,
        [0, 0, 0, 5, 6, 7]
    );
    assert_eq!(
        decode_image_bytes(&image_bytes(2)).unwrap().3,
        [0, 1, 65535, 10, 11, 65535]
    );
    // Te kort, verkeerde versie, of een fout in de kop.
    assert!(decode_image_bytes(&image_bytes(8)[..50]).is_err());
    let mut wrong = image_bytes(8);
    wrong[0] = 9;
    assert!(decode_image_bytes(&wrong).is_err());
    let mut failed = image_bytes(8)[..44].to_vec();
    failed[4..8].copy_from_slice(&0x40Bi32.to_le_bytes());
    failed.extend_from_slice(b"geen beeld");
    assert!(
        matches!(decode_image_bytes(&failed), Err(DeviceError::Invalid(t)) if t == "geen beeld")
    );
}

#[test]
fn colour_planes_come_out_plane_by_plane() {
    // [x][y][vlak], 2 breed, 1 hoog, 3 vlakken: waarde = 100·vlak + x.
    let v = serde_json::json!([[[0, 100, 200]], [[1, 101, 201]]]);
    let (w, h, p, d) = decode_image_json(&v).unwrap();
    assert_eq!((w, h, p), (2, 1, 3));
    assert_eq!(d, [0, 1, 100, 101, 200, 201]);
    assert!(decode_image_json(&serde_json::json!([[1, 2], [3]])).is_err());
}

fn camera_fake(binary: bool) -> Fake {
    fake(move |r| match prop(r) {
        "cameraxsize" => Resp::Json(3.into()),
        "cameraysize" => Resp::Json(2.into()),
        "sensortype" => Resp::Json(2.into()),
        "bayeroffsetx" => Resp::Json(1.into()),
        "pixelsizex" | "pixelsizey" => Resp::Json(6.54.into()),
        "gains" => Resp::Json(serde_json::json!(["ISO 400", "ISO 800"])),
        "maxbinx" => Resp::Json(1.into()),
        "name" => Resp::Json("Nepcamera".into()),
        "camerastate" => Resp::Json(0.into()),
        "imageready" => Resp::Json(true.into()),
        "percentcompleted" => Resp::Json(50.into()),
        "lastexposureduration" => Resp::Json(2.5.into()),
        "lastexposurestarttime" => Resp::Json("2026-12-18T22:40:21".into()),
        "gain" if r.method == "GET" => Resp::Json(1.into()),
        "imagearray" if binary && r.accept.contains("imagebytes") => Resp::Bytes(image_bytes(8)),
        "imagearray" => Resp::Json(serde_json::json!([[0, 10], [1, 11], [2, 12]])),
        "binx" | "biny" => NOT_IMPLEMENTED,
        _ if r.method == "PUT" => Resp::Json(Value::Null),
        _ => NOT_IMPLEMENTED,
    })
}

#[test]
fn camera_exposes_and_downloads_in_both_formats() {
    for binary in [true, false] {
        let f = camera_fake(binary);
        let mut c = AlpacaCamera::new("127.0.0.1", f.port, 0);
        let caps = c.caps().unwrap();
        assert_eq!((caps.width, caps.height), (3, 2));
        assert_eq!(caps.sensor, SensorType::Rggb);
        assert_eq!(caps.bayer_offset, (1, 0));
        assert_eq!(
            caps.gain,
            GainMode::List(vec!["ISO 400".into(), "ISO 800".into()])
        );
        assert_eq!(c.status().unwrap().progress, Some(0.5));

        c.start_exposure(&Exposure {
            seconds: 2.5,
            gain: Some(1),
            ..Default::default()
        })
        .unwrap();
        let puts = f.puts();
        let get = |name: &str, key: &str| {
            puts.iter().find(|r| prop(r) == name).unwrap().params[key].clone()
        };
        assert_eq!(
            (get("numx", "NumX"), get("numy", "NumY")),
            ("3".into(), "2".into())
        );
        assert_eq!(get("gain", "Gain"), "1");
        assert_eq!(get("startexposure", "Light"), "True");
        assert_eq!(
            get("startexposure", "Duration").parse::<f64>().unwrap(),
            2.5
        );
        assert_eq!(prop(puts.last().unwrap()), "startexposure");

        let frame = c.download().unwrap();
        assert_eq!((frame.width, frame.height, frame.channels), (3, 2, 1));
        assert_eq!(frame.data, [0, 1, 2, 10, 11, 12]);
        assert_eq!(frame.sensor, SensorType::Rggb);
        assert_eq!(frame.exposure_s, 2.5);
        assert_eq!(frame.start.timestamp(), 1797633621);
        assert_eq!(frame.gain, Some(1));
        assert_eq!(frame.camera_name, "Nepcamera");
    }
}

#[test]
fn focuser_and_filter_wheel() {
    let f = fake(|r| match (r.method.as_str(), prop(r)) {
        ("GET", "position") if r.path.contains("focuser") => Resp::Json(1234.into()),
        ("GET", "position") => Resp::Json((-1).into()),
        ("GET", "ismoving") => Resp::Json(true.into()),
        ("GET", "maxstep") => Resp::Json(50000.into()),
        ("GET", "names") => Resp::Json(serde_json::json!(["L", "Ha"])),
        ("PUT", _) => Resp::Json(Value::Null),
        _ => NOT_IMPLEMENTED,
    });
    let mut foc = AlpacaFocuser::new("127.0.0.1", f.port, 0);
    let caps = foc.caps().unwrap();
    assert_eq!(
        (caps.max_step, caps.max_increment, caps.absolute),
        (50000, 50000, true)
    );
    let st = foc.status().unwrap();
    assert_eq!(
        (st.position, st.moving, st.temperature_c),
        (1234, true, None)
    );
    foc.move_to(2000).unwrap();
    assert_eq!(f.puts()[0].params["Position"], "2000");

    let mut wheel = AlpacaFilterWheel::new("127.0.0.1", f.port, 3);
    let st = wheel.status().unwrap();
    assert_eq!(st.names, ["L", "Ha"]);
    assert_eq!(st.focus_offsets, [0, 0]);
    assert_eq!(st.position, None);
    wheel.set_position(1).unwrap();
    assert!(f.puts()[1].path.ends_with("/filterwheel/3/position"));
}

#[test]
fn discovery_finds_a_server_on_this_computer() {
    // Alleen als de vaste zoekpoort vrij is (een echte Alpaca-server kan hem bezet houden).
    let Ok(sock) = UdpSocket::bind(("127.0.0.1", DISCOVERY_PORT)) else {
        return;
    };
    std::thread::spawn(move || {
        let mut buf = [0u8; 64];
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            if &buf[..n] == DISCOVERY_MESSAGE {
                let _ = sock.send_to(br#"{"AlpacaPort":4567}"#, from);
            }
        }
    });
    let found = discover(Duration::from_millis(800));
    assert!(
        found.contains(&("127.0.0.1".to_string(), 4567)),
        "{found:?}"
    );
}
