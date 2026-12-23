//! Een nagebootste INDI-server voor de tests: zes apparaten die zich gedragen zoals de
//! simulators van INDI (eigenschappen pas na het verbinden, *Busy* tijdens een beweging, het
//! beeld als FITS in een `setBLOBVector`). Spreekt alleen het deel van het protocol dat de
//! client gebruikt.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::xml::{self, Element};

pub const MOUNT: &str = "Nep Montering";
pub const CAMERA: &str = "Nep Camera";
pub const FOCUSER: &str = "Nep Focuser";
pub const WHEEL: &str = "Nep Wiel";
pub const ROTATOR: &str = "Nep Rotator";
pub const PANEL: &str = "Nep Paneel";
/// Een apparaat waarvan het verbinden mislukt.
pub const BROKEN: &str = "Nep Kapot";

const DEVICES: [(&str, u32); 7] = [
    (MOUNT, 1),
    (CAMERA, 2),
    (FOCUSER, 8),
    (WHEEL, 16),
    (ROTATOR, 4096),
    (PANEL, 1024 | 512),
    (BROKEN, 8),
];

struct State {
    ra: f64,
    dec: f64,
    coord_mode: String,
    parked: bool,
    tracking: bool,
    lat: f64,
    lon: f64,
    bin: u32,
    frame: (u32, u32, u32, u32),
    dark: bool,
    compressed: bool,
    gain: f64,
    focus: f64,
    slot: f64,
    angle: f64,
    light: bool,
    level: f64,
    cap_closed: bool,
    /// Telt op bij elke afbreekopdracht; een lopende beweging die een ouder getal heeft stopt.
    generation: u64,
}

pub const SENSOR: (u32, u32) = (64, 48);

pub struct FakeIndi {
    pub port: u16,
}

type Out = Arc<Mutex<TcpStream>>;

fn send(out: &Out, s: &str) {
    let mut w = out.lock().unwrap();
    let _ = w.write_all(s.as_bytes());
    let _ = w.flush();
}

fn switches(
    def: bool,
    dev: &str,
    name: &str,
    state: &str,
    rule: &str,
    v: &[(&str, bool)],
) -> String {
    let (vec, one) = if def {
        ("defSwitchVector", "defSwitch")
    } else {
        ("setSwitchVector", "oneSwitch")
    };
    let mut s = format!(
        "<{vec} device=\"{dev}\" name=\"{name}\" state=\"{state}\" perm=\"rw\" rule=\"{rule}\">\n"
    );
    for (m, on) in v {
        s += &format!(
            "<{one} name=\"{m}\" label=\"{m}\">\n{}\n</{one}>\n",
            if *on { "On" } else { "Off" }
        );
    }
    s + &format!("</{vec}>\n")
}

fn numbers(def: bool, dev: &str, name: &str, state: &str, v: &[(&str, f64, f64, f64)]) -> String {
    let (vec, one) = if def {
        ("defNumberVector", "defNumber")
    } else {
        ("setNumberVector", "oneNumber")
    };
    let mut s = format!("<{vec} device=\"{dev}\" name=\"{name}\" state=\"{state}\" perm=\"rw\">\n");
    for (m, val, min, max) in v {
        s += &format!(
            "<{one} name=\"{m}\" min=\"{min}\" max=\"{max}\" step=\"1\">\n{val}\n</{one}>\n"
        );
    }
    s + &format!("</{vec}>\n")
}

fn texts(def: bool, dev: &str, name: &str, v: &[(&str, &str)]) -> String {
    let (vec, one) = if def {
        ("defTextVector", "defText")
    } else {
        ("setTextVector", "oneText")
    };
    let mut s = format!("<{vec} device=\"{dev}\" name=\"{name}\" state=\"Ok\" perm=\"rw\">\n");
    for (m, val) in v {
        s += &format!("<{one} name=\"{m}\">{}</{one}>\n", xml::escape(val));
    }
    s + &format!("</{vec}>\n")
}

/// Een FITS-bestand (16-bit met BZERO 32768) van deze pixels.
pub fn fits_bytes(w: u32, h: u32, data: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut card = |s: String| {
        let mut c = s.into_bytes();
        c.resize(80, b' ');
        out.extend_from_slice(&c);
    };
    card("SIMPLE  =                    T".into());
    card("BITPIX  =                   16".into());
    card("NAXIS   =                    2".into());
    card(format!("NAXIS1  = {w:>20}"));
    card(format!("NAXIS2  = {h:>20}"));
    card("BZERO   =                32768 / offset".into());
    card("BSCALE  =                    1".into());
    card("END".into());
    out.resize(2880, b' ');
    for v in data {
        out.extend_from_slice(&((*v as i32 - 32768) as i16).to_be_bytes());
    }
    let pad = out.len().div_ceil(2880) * 2880;
    out.resize(pad, 0);
    out
}

impl FakeIndi {
    /// Start de server op een vrije poort; elke verbinding krijgt dezelfde apparaten.
    pub fn start() -> FakeIndi {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let st = Arc::new(Mutex::new(State {
            ra: 5.0,
            dec: 20.0,
            coord_mode: "TRACK".into(),
            parked: true,
            tracking: false,
            lat: 0.0,
            lon: 0.0,
            bin: 1,
            frame: (0, 0, SENSOR.0, SENSOR.1),
            dark: false,
            compressed: true,
            gain: 10.0,
            focus: 20000.0,
            slot: 1.0,
            angle: 10.0,
            light: false,
            level: 0.0,
            cap_closed: false,
            generation: 0,
        }));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let st = st.clone();
                std::thread::spawn(move || serve(stream, st));
            }
        });
        FakeIndi { port }
    }
}

fn serve(mut stream: TcpStream, st: Arc<Mutex<State>>) {
    let out: Out = Arc::new(Mutex::new(stream.try_clone().unwrap()));
    let mut reader = xml::Reader::default();
    let mut buf = [0u8; 8192];
    loop {
        let n = match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        reader.feed(&buf[..n]);
        while let Ok(Some(el)) = reader.read() {
            handle(&el, &out, &st);
        }
    }
}

fn later(ms: u64, f: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        f();
    });
}

fn one(el: &Element, member: &str) -> Option<String> {
    el.children
        .iter()
        .find(|c| c.attr("name") == Some(member))
        .map(|c| c.text.trim().to_string())
}

fn num(el: &Element, member: &str) -> Option<f64> {
    one(el, member).and_then(|t| t.parse().ok())
}

fn is_on(el: &Element, member: &str) -> bool {
    one(el, member).as_deref() == Some("On")
}

fn define(dev: &str, out: &Out, st: &Arc<Mutex<State>>) {
    let s = st.lock().unwrap();
    let mut x = String::new();
    match dev {
        MOUNT => {
            x += &numbers(
                true,
                dev,
                "EQUATORIAL_EOD_COORD",
                "Idle",
                &[("RA", s.ra, 0.0, 24.0), ("DEC", s.dec, -90.0, 90.0)],
            );
            x += &switches(
                true,
                dev,
                "ON_COORD_SET",
                "Idle",
                "OneOfMany",
                &[("TRACK", true), ("SLEW", false), ("SYNC", false)],
            );
            x += &switches(
                true,
                dev,
                "TELESCOPE_PARK",
                "Ok",
                "OneOfMany",
                &[("PARK", s.parked), ("UNPARK", !s.parked)],
            );
            x += &switches(
                true,
                dev,
                "TELESCOPE_TRACK_STATE",
                "Idle",
                "OneOfMany",
                &[("TRACK_ON", s.tracking), ("TRACK_OFF", !s.tracking)],
            );
            x += &switches(
                true,
                dev,
                "TELESCOPE_ABORT_MOTION",
                "Idle",
                "AtMostOne",
                &[("ABORT", false)],
            );
            x += &switches(
                true,
                dev,
                "TELESCOPE_PIER_SIDE",
                "Ok",
                "OneOfMany",
                &[("PIER_WEST", true), ("PIER_EAST", false)],
            );
            x += &numbers(
                true,
                dev,
                "GEOGRAPHIC_COORD",
                "Ok",
                &[
                    ("LAT", s.lat, -90.0, 90.0),
                    ("LONG", s.lon, 0.0, 360.0),
                    ("ELEV", 0.0, -200.0, 9000.0),
                ],
            );
            x += &texts(
                true,
                dev,
                "TIME_UTC",
                &[("UTC", "2026-01-15T20:00:00"), ("OFFSET", "1")],
            );
            x += &numbers(
                true,
                dev,
                "TELESCOPE_TIMED_GUIDE_NS",
                "Idle",
                &[
                    ("TIMED_GUIDE_N", 0.0, 0.0, 60000.0),
                    ("TIMED_GUIDE_S", 0.0, 0.0, 60000.0),
                ],
            );
            x += &numbers(
                true,
                dev,
                "TELESCOPE_TIMED_GUIDE_WE",
                "Idle",
                &[
                    ("TIMED_GUIDE_W", 0.0, 0.0, 60000.0),
                    ("TIMED_GUIDE_E", 0.0, 0.0, 60000.0),
                ],
            );
        }
        CAMERA => {
            x += &numbers(
                true,
                dev,
                "CCD_EXPOSURE",
                "Idle",
                &[("CCD_EXPOSURE_VALUE", 1.0, 0.01, 3600.0)],
            );
            x += &switches(
                true,
                dev,
                "CCD_ABORT_EXPOSURE",
                "Idle",
                "AtMostOne",
                &[("ABORT", false)],
            );
            x += &numbers(
                true,
                dev,
                "CCD_INFO",
                "Idle",
                &[
                    ("CCD_MAX_X", SENSOR.0 as f64, 1.0, 16000.0),
                    ("CCD_MAX_Y", SENSOR.1 as f64, 1.0, 16000.0),
                    ("CCD_PIXEL_SIZE", 4.63, 1.0, 40.0),
                    ("CCD_PIXEL_SIZE_X", 4.63, 1.0, 40.0),
                    ("CCD_PIXEL_SIZE_Y", 4.63, 1.0, 40.0),
                    ("CCD_BITSPERPIXEL", 16.0, 8.0, 64.0),
                ],
            );
            x += &numbers(
                true,
                dev,
                "CCD_BINNING",
                "Idle",
                &[("HOR_BIN", 1.0, 1.0, 4.0), ("VER_BIN", 1.0, 1.0, 4.0)],
            );
            x += &numbers(
                true,
                dev,
                "CCD_FRAME",
                "Idle",
                &[
                    ("X", 0.0, 0.0, 16000.0),
                    ("Y", 0.0, 0.0, 16000.0),
                    ("WIDTH", SENSOR.0 as f64, 1.0, 16000.0),
                    ("HEIGHT", SENSOR.1 as f64, 1.0, 16000.0),
                ],
            );
            x += &switches(
                true,
                dev,
                "CCD_FRAME_TYPE",
                "Idle",
                "OneOfMany",
                &[
                    ("FRAME_LIGHT", true),
                    ("FRAME_BIAS", false),
                    ("FRAME_DARK", false),
                    ("FRAME_FLAT", false),
                ],
            );
            x += &switches(
                true,
                dev,
                "CCD_COMPRESSION",
                "Idle",
                "OneOfMany",
                &[
                    ("INDI_ENABLED", s.compressed),
                    ("INDI_DISABLED", !s.compressed),
                ],
            );
            x += &numbers(
                true,
                dev,
                "CCD_GAIN",
                "Idle",
                &[("GAIN", s.gain, 0.0, 300.0)],
            );
            x += &numbers(
                true,
                dev,
                "CCD_TEMPERATURE",
                "Idle",
                &[("CCD_TEMPERATURE_VALUE", -5.0, -50.0, 50.0)],
            );
            x += &texts(
                true,
                dev,
                "CCD_CFA",
                &[
                    ("CFA_OFFSET_X", "0"),
                    ("CFA_OFFSET_Y", "0"),
                    ("CFA_TYPE", "GRBG"),
                ],
            );
            x += &format!("<defBLOBVector device=\"{dev}\" name=\"CCD1\" state=\"Idle\" perm=\"ro\">\n<defBLOB name=\"CCD1\" label=\"Image\"/>\n</defBLOBVector>\n");
        }
        FOCUSER => {
            x += &numbers(
                true,
                dev,
                "ABS_FOCUS_POSITION",
                "Ok",
                &[("FOCUS_ABSOLUTE_POSITION", s.focus, 0.0, 50000.0)],
            );
            x += &switches(
                true,
                dev,
                "FOCUS_ABORT_MOTION",
                "Idle",
                "AtMostOne",
                &[("ABORT", false)],
            );
            x += &numbers(
                true,
                dev,
                "FOCUS_TEMPERATURE",
                "Ok",
                &[("TEMPERATURE", 7.5, -50.0, 70.0)],
            );
        }
        WHEEL => {
            x += &numbers(
                true,
                dev,
                "FILTER_SLOT",
                "Ok",
                &[("FILTER_SLOT_VALUE", s.slot, 1.0, 5.0)],
            );
            x += &texts(
                true,
                dev,
                "FILTER_NAME",
                &[
                    ("FILTER_SLOT_NAME_1", "L"),
                    ("FILTER_SLOT_NAME_2", "R"),
                    ("FILTER_SLOT_NAME_3", "G"),
                    ("FILTER_SLOT_NAME_4", "B"),
                    ("FILTER_SLOT_NAME_5", "Ha"),
                ],
            );
        }
        ROTATOR => {
            x += &numbers(
                true,
                dev,
                "ABS_ROTATOR_ANGLE",
                "Ok",
                &[("ANGLE", s.angle, 0.0, 360.0)],
            );
            x += &numbers(
                true,
                dev,
                "SYNC_ROTATOR_ANGLE",
                "Idle",
                &[("ANGLE", 0.0, 0.0, 360.0)],
            );
            x += &switches(
                true,
                dev,
                "ROTATOR_ABORT_MOTION",
                "Idle",
                "AtMostOne",
                &[("ABORT", false)],
            );
            x += &switches(
                true,
                dev,
                "ROTATOR_REVERSE",
                "Idle",
                "OneOfMany",
                &[("INDI_ENABLED", false), ("INDI_DISABLED", true)],
            );
        }
        PANEL => {
            x += &switches(
                true,
                dev,
                "FLAT_LIGHT_CONTROL",
                "Idle",
                "OneOfMany",
                &[("FLAT_LIGHT_ON", s.light), ("FLAT_LIGHT_OFF", !s.light)],
            );
            x += &numbers(
                true,
                dev,
                "FLAT_LIGHT_INTENSITY",
                "Idle",
                &[("FLAT_LIGHT_INTENSITY_VALUE", s.level, 0.0, 255.0)],
            );
            x += &switches(
                true,
                dev,
                "CAP_PARK",
                "Ok",
                "OneOfMany",
                &[("PARK", s.cap_closed), ("UNPARK", !s.cap_closed)],
            );
        }
        _ => {}
    }
    drop(s);
    send(out, &x);
}

fn handle(el: &Element, out: &Out, st: &Arc<Mutex<State>>) {
    if el.name == "getProperties" {
        let mut x = String::new();
        for (dev, mask) in DEVICES {
            x += &switches(
                true,
                dev,
                "CONNECTION",
                "Idle",
                "OneOfMany",
                &[("CONNECT", false), ("DISCONNECT", true)],
            );
            x += &texts(
                true,
                dev,
                "DRIVER_INFO",
                &[
                    ("DRIVER_NAME", dev),
                    ("DRIVER_EXEC", "nep_indi"),
                    ("DRIVER_VERSION", "1.0"),
                    ("DRIVER_INTERFACE", &mask.to_string()),
                ],
            );
        }
        send(out, &x);
        return;
    }
    let dev = el.attr("device").unwrap_or("").to_string();
    let name = el.attr("name").unwrap_or("").to_string();
    let d = dev.as_str();
    let (out2, st2, dev2) = (out.clone(), st.clone(), dev.clone());
    match (el.name.as_str(), name.as_str()) {
        ("newSwitchVector", "CONNECTION") => {
            if d == BROKEN {
                send(out, &format!(
                    "<setSwitchVector device=\"{d}\" name=\"CONNECTION\" state=\"Alert\" message=\"Poort /dev/ttyUSB0 niet gevonden\">\n<oneSwitch name=\"CONNECT\">Off</oneSwitch>\n<oneSwitch name=\"DISCONNECT\">On</oneSwitch>\n</setSwitchVector>\n"
                ));
                return;
            }
            let on = is_on(el, "CONNECT");
            send(
                out,
                &switches(
                    false,
                    d,
                    "CONNECTION",
                    "Ok",
                    "OneOfMany",
                    &[("CONNECT", on), ("DISCONNECT", !on)],
                ),
            );
            if on {
                // net als echte drivers: de rest komt even later
                later(60, move || define(&dev2, &out2, &st2));
            }
        }
        ("newSwitchVector", "ON_COORD_SET") => {
            let mode = ["TRACK", "SLEW", "SYNC"]
                .into_iter()
                .find(|m| is_on(el, m))
                .unwrap_or("TRACK");
            st.lock().unwrap().coord_mode = mode.to_string();
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Ok",
                    "OneOfMany",
                    &[
                        ("TRACK", mode == "TRACK"),
                        ("SLEW", mode == "SLEW"),
                        ("SYNC", mode == "SYNC"),
                    ],
                ),
            );
        }
        ("newNumberVector", "EQUATORIAL_EOD_COORD") => {
            let (ra, dec) = (num(el, "RA").unwrap_or(0.0), num(el, "DEC").unwrap_or(0.0));
            let mut s = st.lock().unwrap();
            if s.parked {
                send(out, &format!("<setNumberVector device=\"{d}\" name=\"{name}\" state=\"Alert\" message=\"Mount is parked\"/>\n"));
                return;
            }
            if s.coord_mode == "SYNC" {
                (s.ra, s.dec) = (ra, dec);
                send(
                    out,
                    &numbers(
                        false,
                        d,
                        &name,
                        "Ok",
                        &[("RA", ra, 0.0, 24.0), ("DEC", dec, -90.0, 90.0)],
                    ),
                );
                return;
            }
            let gen = s.generation;
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Busy",
                    &[("RA", s.ra, 0.0, 24.0), ("DEC", s.dec, -90.0, 90.0)],
                ),
            );
            drop(s);
            later(300, move || {
                let mut s = st2.lock().unwrap();
                if s.generation != gen {
                    return;
                }
                (s.ra, s.dec) = (ra, dec);
                s.tracking = true;
                let x = numbers(
                    false,
                    &dev2,
                    "EQUATORIAL_EOD_COORD",
                    "Ok",
                    &[("RA", ra, 0.0, 24.0), ("DEC", dec, -90.0, 90.0)],
                ) + &switches(
                    false,
                    &dev2,
                    "TELESCOPE_TRACK_STATE",
                    "Busy",
                    "OneOfMany",
                    &[("TRACK_ON", true), ("TRACK_OFF", false)],
                );
                drop(s);
                send(&out2, &x);
            });
        }
        ("newSwitchVector", "TELESCOPE_ABORT_MOTION")
        | ("newSwitchVector", "ROTATOR_ABORT_MOTION")
        | ("newSwitchVector", "FOCUS_ABORT_MOTION") => {
            let mut s = st.lock().unwrap();
            s.generation += 1;
            let mut x = switches(false, d, &name, "Ok", "AtMostOne", &[("ABORT", false)]);
            if d == MOUNT {
                x += &numbers(
                    false,
                    d,
                    "EQUATORIAL_EOD_COORD",
                    "Idle",
                    &[("RA", s.ra, 0.0, 24.0), ("DEC", s.dec, -90.0, 90.0)],
                );
            } else if d == ROTATOR {
                x += &numbers(
                    false,
                    d,
                    "ABS_ROTATOR_ANGLE",
                    "Ok",
                    &[("ANGLE", s.angle, 0.0, 360.0)],
                );
            } else {
                x += &numbers(
                    false,
                    d,
                    "ABS_FOCUS_POSITION",
                    "Ok",
                    &[("FOCUS_ABSOLUTE_POSITION", s.focus, 0.0, 50000.0)],
                );
            }
            drop(s);
            send(out, &x);
        }
        ("newSwitchVector", "TELESCOPE_PARK") => {
            let park = is_on(el, "PARK");
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Busy",
                    "OneOfMany",
                    &[("PARK", park), ("UNPARK", !park)],
                ),
            );
            later(150, move || {
                let mut s = st2.lock().unwrap();
                s.parked = park;
                if park {
                    s.tracking = false;
                }
                drop(s);
                send(
                    &out2,
                    &switches(
                        false,
                        &dev2,
                        "TELESCOPE_PARK",
                        "Ok",
                        "OneOfMany",
                        &[("PARK", park), ("UNPARK", !park)],
                    ),
                );
            });
        }
        ("newSwitchVector", "TELESCOPE_TRACK_STATE") => {
            let on = is_on(el, "TRACK_ON");
            st.lock().unwrap().tracking = on;
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    if on { "Busy" } else { "Idle" },
                    "OneOfMany",
                    &[("TRACK_ON", on), ("TRACK_OFF", !on)],
                ),
            );
        }
        ("newNumberVector", "GEOGRAPHIC_COORD") => {
            let mut s = st.lock().unwrap();
            s.lat = num(el, "LAT").unwrap_or(0.0);
            s.lon = num(el, "LONG").unwrap_or(0.0);
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Ok",
                    &[
                        ("LAT", s.lat, -90.0, 90.0),
                        ("LONG", s.lon, 0.0, 360.0),
                        ("ELEV", num(el, "ELEV").unwrap_or(0.0), -200.0, 9000.0),
                    ],
                ),
            );
        }
        ("newTextVector", "TIME_UTC") => {
            send(
                out,
                &texts(
                    false,
                    d,
                    &name,
                    &[
                        ("UTC", &one(el, "UTC").unwrap_or_default()),
                        ("OFFSET", &one(el, "OFFSET").unwrap_or_default()),
                    ],
                ),
            );
        }
        ("newNumberVector", "TELESCOPE_TIMED_GUIDE_NS")
        | ("newNumberVector", "TELESCOPE_TIMED_GUIDE_WE") => {
            send(
                out,
                &format!("<setNumberVector device=\"{d}\" name=\"{name}\" state=\"Busy\"/>\n"),
            );
            later(80, move || {
                send(
                    &out2,
                    &format!(
                        "<setNumberVector device=\"{dev2}\" name=\"{name}\" state=\"Idle\"/>\n"
                    ),
                )
            });
        }
        ("newNumberVector", "CCD_BINNING") => {
            let b = num(el, "HOR_BIN").unwrap_or(1.0);
            st.lock().unwrap().bin = b as u32;
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Ok",
                    &[("HOR_BIN", b, 1.0, 4.0), ("VER_BIN", b, 1.0, 4.0)],
                ),
            );
        }
        ("newNumberVector", "CCD_FRAME") => {
            let f = (
                num(el, "X").unwrap_or(0.0),
                num(el, "Y").unwrap_or(0.0),
                num(el, "WIDTH").unwrap_or(1.0),
                num(el, "HEIGHT").unwrap_or(1.0),
            );
            st.lock().unwrap().frame = (f.0 as u32, f.1 as u32, f.2 as u32, f.3 as u32);
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Ok",
                    &[
                        ("X", f.0, 0.0, 16000.0),
                        ("Y", f.1, 0.0, 16000.0),
                        ("WIDTH", f.2, 1.0, 16000.0),
                        ("HEIGHT", f.3, 1.0, 16000.0),
                    ],
                ),
            );
        }
        ("newSwitchVector", "CCD_FRAME_TYPE") => {
            let dark = is_on(el, "FRAME_DARK");
            st.lock().unwrap().dark = dark;
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Ok",
                    "OneOfMany",
                    &[
                        ("FRAME_LIGHT", !dark),
                        ("FRAME_BIAS", false),
                        ("FRAME_DARK", dark),
                        ("FRAME_FLAT", false),
                    ],
                ),
            );
        }
        ("newSwitchVector", "CCD_COMPRESSION") => {
            let on = is_on(el, "INDI_ENABLED");
            st.lock().unwrap().compressed = on;
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Ok",
                    "OneOfMany",
                    &[("INDI_ENABLED", on), ("INDI_DISABLED", !on)],
                ),
            );
        }
        ("newNumberVector", "CCD_GAIN") => {
            let g = num(el, "GAIN").unwrap_or(0.0);
            st.lock().unwrap().gain = g;
            send(
                out,
                &numbers(false, d, &name, "Ok", &[("GAIN", g, 0.0, 300.0)]),
            );
        }
        ("newNumberVector", "CCD_EXPOSURE") => {
            let t = num(el, "CCD_EXPOSURE_VALUE").unwrap_or(1.0);
            let gen = st.lock().unwrap().generation;
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Busy",
                    &[("CCD_EXPOSURE_VALUE", t, 0.01, 3600.0)],
                ),
            );
            later((t * 1000.0).min(250.0) as u64, move || {
                let s = st2.lock().unwrap();
                if s.generation != gen {
                    return;
                }
                let (w, h) = (s.frame.2 / s.bin, s.frame.3 / s.bin);
                let mut data = Vec::with_capacity((w * h) as usize);
                for y in 0..h {
                    for x in 0..w {
                        // herkenbaar patroon: plek op de sensor, plus de versterking
                        let v = if s.dark {
                            100
                        } else {
                            1000 + (s.frame.0 + x * s.bin)
                                + 100 * (s.frame.1 + y * s.bin)
                                + s.gain as u32
                        };
                        data.push(v.min(65535) as u16);
                    }
                }
                let fits = fits_bytes(w, h, &data);
                let fmt = if s.compressed { ".fits.fz" } else { ".fits" };
                drop(s);
                let x = format!(
                    "<setBLOBVector device=\"{dev2}\" name=\"CCD1\" state=\"Ok\">\n<oneBLOB name=\"CCD1\" size=\"{}\" format=\"{fmt}\">\n{}\n</oneBLOB>\n</setBLOBVector>\n",
                    fits.len(),
                    xml::base64_encode(&fits)
                ) + &numbers(false, &dev2, "CCD_EXPOSURE", "Ok", &[("CCD_EXPOSURE_VALUE", 0.0, 0.01, 3600.0)]);
                send(&out2, &x);
            });
        }
        ("newSwitchVector", "CCD_ABORT_EXPOSURE") => {
            st.lock().unwrap().generation += 1;
            send(
                out,
                &(switches(false, d, &name, "Ok", "AtMostOne", &[("ABORT", false)])
                    + &numbers(
                        false,
                        d,
                        "CCD_EXPOSURE",
                        "Idle",
                        &[("CCD_EXPOSURE_VALUE", 0.0, 0.01, 3600.0)],
                    )),
            );
        }
        ("newNumberVector", "ABS_FOCUS_POSITION") => {
            let p = num(el, "FOCUS_ABSOLUTE_POSITION").unwrap_or(0.0);
            let mut s = st.lock().unwrap();
            let gen = s.generation;
            // halverwege, zodat afbreken een andere stand geeft dan het doel
            s.focus = (s.focus + p) / 2.0;
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Busy",
                    &[("FOCUS_ABSOLUTE_POSITION", s.focus, 0.0, 50000.0)],
                ),
            );
            drop(s);
            later(200, move || {
                let mut s = st2.lock().unwrap();
                if s.generation != gen {
                    return;
                }
                s.focus = p;
                drop(s);
                send(
                    &out2,
                    &numbers(
                        false,
                        &dev2,
                        "ABS_FOCUS_POSITION",
                        "Ok",
                        &[("FOCUS_ABSOLUTE_POSITION", p, 0.0, 50000.0)],
                    ),
                );
            });
        }
        ("newNumberVector", "FILTER_SLOT") => {
            let p = num(el, "FILTER_SLOT_VALUE").unwrap_or(1.0);
            if !(1.0..=5.0).contains(&p) {
                send(out, &format!("<setNumberVector device=\"{d}\" name=\"{name}\" state=\"Alert\" message=\"Filter slot out of range\"/>\n"));
                return;
            }
            send(
                out,
                &format!("<setNumberVector device=\"{d}\" name=\"{name}\" state=\"Busy\"/>\n"),
            );
            later(120, move || {
                st2.lock().unwrap().slot = p;
                send(
                    &out2,
                    &numbers(
                        false,
                        &dev2,
                        "FILTER_SLOT",
                        "Ok",
                        &[("FILTER_SLOT_VALUE", p, 1.0, 5.0)],
                    ),
                );
            });
        }
        ("newNumberVector", "ABS_ROTATOR_ANGLE") => {
            let a = num(el, "ANGLE").unwrap_or(0.0);
            let s = st.lock().unwrap();
            let gen = s.generation;
            send(
                out,
                &numbers(false, d, &name, "Busy", &[("ANGLE", s.angle, 0.0, 360.0)]),
            );
            drop(s);
            later(200, move || {
                let mut s = st2.lock().unwrap();
                if s.generation != gen {
                    return;
                }
                s.angle = a;
                drop(s);
                send(
                    &out2,
                    &numbers(
                        false,
                        &dev2,
                        "ABS_ROTATOR_ANGLE",
                        "Ok",
                        &[("ANGLE", a, 0.0, 360.0)],
                    ),
                );
            });
        }
        ("newNumberVector", "SYNC_ROTATOR_ANGLE") => {
            let a = num(el, "ANGLE").unwrap_or(0.0);
            st.lock().unwrap().angle = a;
            send(
                out,
                &(numbers(false, d, &name, "Ok", &[("ANGLE", a, 0.0, 360.0)])
                    + &numbers(
                        false,
                        d,
                        "ABS_ROTATOR_ANGLE",
                        "Ok",
                        &[("ANGLE", a, 0.0, 360.0)],
                    )),
            );
        }
        ("newSwitchVector", "FLAT_LIGHT_CONTROL") => {
            let on = is_on(el, "FLAT_LIGHT_ON");
            st.lock().unwrap().light = on;
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Ok",
                    "OneOfMany",
                    &[("FLAT_LIGHT_ON", on), ("FLAT_LIGHT_OFF", !on)],
                ),
            );
        }
        ("newNumberVector", "FLAT_LIGHT_INTENSITY") => {
            let v = num(el, "FLAT_LIGHT_INTENSITY_VALUE").unwrap_or(0.0);
            st.lock().unwrap().level = v;
            send(
                out,
                &numbers(
                    false,
                    d,
                    &name,
                    "Ok",
                    &[("FLAT_LIGHT_INTENSITY_VALUE", v, 0.0, 255.0)],
                ),
            );
        }
        ("newSwitchVector", "CAP_PARK") => {
            let close = is_on(el, "PARK");
            send(
                out,
                &switches(
                    false,
                    d,
                    &name,
                    "Busy",
                    "OneOfMany",
                    &[("PARK", close), ("UNPARK", !close)],
                ),
            );
            later(150, move || {
                st2.lock().unwrap().cap_closed = close;
                send(
                    &out2,
                    &switches(
                        false,
                        &dev2,
                        "CAP_PARK",
                        "Ok",
                        "OneOfMany",
                        &[("PARK", close), ("UNPARK", !close)],
                    ),
                );
            });
        }
        _ => {}
    }
}
