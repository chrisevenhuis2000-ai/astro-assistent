//! Alpaca-driver: ASCOM-apparaten over het netwerk (HTTP en JSON).
//!
//! Geschreven vanaf de openbare Alpaca-API (<https://ascom-standards.org/api/>): eigenschappen
//! lees je met GET, opdrachten en instellingen stuur je met PUT als formulier. Elk antwoord
//! draagt `ErrorNumber` en `ErrorMessage`; die vertalen we naar [`DeviceError`].
//!
//! Beelden halen we op in het binaire formaat *ImageBytes* (veel sneller dan JSON), met JSON
//! als terugval voor servers die dat niet kennen.

use crate::*;
use chrono::{DateTime, NaiveDateTime, Utc};
use nachtwacht_i18n::tr;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Poort waarop Alpaca-servers naar zoekberichten luisteren.
pub const DISCOVERY_PORT: u16 = 32227;
const DISCOVERY_MESSAGE: &[u8] = b"alpacadiscovery1";

static TRANSACTION: AtomicU32 = AtomicU32::new(1);

/// Eén vast nummer per gestart programma, zodat de server onze verzoeken herkent.
fn client_id() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(1);
        1 + n % 65_000
    })
}

fn next_transaction() -> u32 {
    TRANSACTION.fetch_add(1, Ordering::Relaxed)
}

fn agent(timeout: Duration) -> ureq::Agent {
    // Alpaca-apparaten staan op het eigen netwerk: nooit via een proxy uit de omgeving
    // (HTTPS_PROXY/ALL_PROXY), die zou ze niet bereiken.
    ureq::Agent::config_builder()
        .proxy(None)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into()
}

fn bad_answer(what: &str) -> DeviceError {
    DeviceError::Io(tr!(
        "Onleesbaar antwoord van het Alpaca-apparaat ({what})",
        what = what
    ))
}

/// Vertaal een ASCOM-foutnummer naar onze foutsoorten.
pub fn map_error(code: i64, message: &str) -> DeviceError {
    let m = if message.is_empty() {
        tr!("Alpaca-fout {code}", code = format!("0x{code:X}"))
    } else {
        message.to_string()
    };
    match code {
        0x400 | 0x40C => DeviceError::NotSupported(m),
        0x401 | 0x402 | 0x408 | 0x409 | 0x40B => DeviceError::Invalid(m),
        0x407 => DeviceError::NotConnected(m),
        _ => DeviceError::Driver {
            code: code as i32,
            message: m,
        },
    }
}

/// Ontbrekende of niet-ondersteunde eigenschap wordt `None`; een verbroken verbinding blijft
/// een fout.
fn opt<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e @ (DeviceError::Io(_) | DeviceError::Timeout(_) | DeviceError::NotConnected(_))) => {
            Err(e)
        }
        Err(_) => Ok(None),
    }
}

fn flag(b: bool) -> String {
    if b { "True" } else { "False" }.to_string()
}

#[derive(Clone)]
struct Client {
    /// `http://host:poort`
    root: String,
    /// `http://host:poort/api/v1/<soort>/<nummer>`
    base: String,
    quick: ureq::Agent,
    slow: ureq::Agent,
}

impl Client {
    fn new(host: &str, port: u16, kind: &str, number: u32) -> Self {
        let root = format!("http://{host}:{port}");
        Self {
            base: format!("{root}/api/v1/{kind}/{number}"),
            root,
            quick: agent(Duration::from_secs(5)),
            slow: agent(Duration::from_secs(300)),
        }
    }

    fn io_error(&self, e: ureq::Error) -> DeviceError {
        match e {
            ureq::Error::Timeout(_) => DeviceError::Timeout(tr!(
                "Alpaca-apparaat op {a} antwoordt niet op tijd",
                a = self.root
            )),
            e => DeviceError::Io(tr!(
                "Alpaca-apparaat op {a} niet bereikbaar ({e})",
                a = self.root,
                e = e
            )),
        }
    }

    fn finish(&self, mut resp: ureq::http::Response<ureq::Body>) -> Result<Value> {
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| self.io_error(e))?;
        if status != 200 {
            let t = text.trim();
            let t = if t.is_empty() { "-" } else { t };
            return Err(if status == 400 {
                DeviceError::Invalid(tr!("Alpaca weigert het verzoek: {t}", t = t))
            } else {
                DeviceError::Io(tr!(
                    "Alpaca-server gaf fout {status}: {t}",
                    status = status,
                    t = t
                ))
            });
        }
        let data: Value = serde_json::from_str(&text).map_err(|_| bad_answer("JSON"))?;
        let code = data["ErrorNumber"].as_i64().unwrap_or(0);
        if code != 0 {
            return Err(map_error(
                code,
                data["ErrorMessage"].as_str().unwrap_or_default(),
            ));
        }
        Ok(data["Value"].clone())
    }

    fn get_url(&self, agent: &ureq::Agent, url: &str, params: &[(&str, String)]) -> Result<Value> {
        let mut req = agent
            .get(url)
            .query("ClientID", client_id().to_string())
            .query("ClientTransactionID", next_transaction().to_string());
        for (k, v) in params {
            req = req.query(*k, v);
        }
        let resp = req.call().map_err(|e| self.io_error(e))?;
        self.finish(resp)
    }

    fn get_with(&self, name: &str, params: &[(&str, String)]) -> Result<Value> {
        self.get_url(&self.quick, &format!("{}/{name}", self.base), params)
    }

    fn get<T: DeserializeOwned>(&self, name: &str) -> Result<T> {
        serde_json::from_value(self.get_with(name, &[])?).map_err(|_| bad_answer(name))
    }

    fn put_on(&self, agent: &ureq::Agent, name: &str, params: &[(&str, String)]) -> Result<Value> {
        let mut form: Vec<(&str, String)> = params.to_vec();
        form.push(("ClientID", client_id().to_string()));
        form.push(("ClientTransactionID", next_transaction().to_string()));
        let resp = agent
            .put(format!("{}/{name}", self.base))
            .send_form(form)
            .map_err(|e| self.io_error(e))?;
        self.finish(resp)
    }

    fn put(&self, name: &str, params: &[(&str, String)]) -> Result<()> {
        self.put_on(&self.quick, name, params).map(|_| ())
    }

    /// Opdracht die bij oudere drivers pas terugkeert als de beweging klaar is.
    fn put_slow(&self, name: &str, params: &[(&str, String)]) -> Result<()> {
        self.put_on(&self.slow, name, params).map(|_| ())
    }

    fn info(&self) -> Result<DeviceInfo> {
        Ok(DeviceInfo {
            name: self.get("name")?,
            description: opt(self.get("description"))?.unwrap_or_default(),
            driver_info: opt(self.get("driverinfo"))?.unwrap_or_default(),
            driver_version: opt(self.get("driverversion"))?.unwrap_or_default(),
            interface_version: opt(self.get("interfaceversion"))?,
        })
    }
}

macro_rules! alpaca_device {
    ($name:ident, $kind:expr, $path:literal, { $($field:ident : $ty:ty = $init:expr),* $(,)? }) => {
        impl $name {
            pub fn new(host: &str, port: u16, device_number: u32) -> Self {
                Self { c: Client::new(host, port, $path, device_number), $($field: $init),* }
            }
        }
        impl Device for $name {
            fn kind(&self) -> DeviceKind {
                $kind
            }
            fn connect(&mut self) -> Result<()> {
                self.c.put_slow("connected", &[("Connected", flag(true))])
            }
            fn disconnect(&mut self) -> Result<()> {
                self.c.put("connected", &[("Connected", flag(false))])
            }
            fn is_connected(&mut self) -> Result<bool> {
                self.c.get("connected")
            }
            fn info(&mut self) -> Result<DeviceInfo> {
                self.c.info()
            }
        }
    };
}

// ───────────────────────────── Zoeken en beheer ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AlpacaServer {
    pub host: String,
    pub port: u16,
    pub server_name: String,
    pub manufacturer: String,
    pub version: String,
    pub location: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlpacaDeviceEntry {
    pub name: String,
    pub kind: DeviceKind,
    pub number: u32,
    pub unique_id: String,
}

/// Lees de poort uit een antwoord op het zoekbericht (`{"AlpacaPort": 11111}`).
pub fn parse_discovery_reply(bytes: &[u8]) -> Option<u16> {
    let v: Value = serde_json::from_slice(bytes).ok()?;
    let port = v
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("alpacaport"))?
        .1
        .as_u64()?;
    u16::try_from(port).ok().filter(|p| *p != 0)
}

/// Zoek Alpaca-servers op het lokale netwerk en op deze computer. Geeft (host, poort).
pub fn discover(timeout: Duration) -> Vec<(String, u16)> {
    let mut found: Vec<(String, u16)> = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return found;
    };
    let _ = sock.set_broadcast(true);
    for target in ["255.255.255.255", "127.0.0.1"] {
        let _ = sock.send_to(DISCOVERY_MESSAGE, (target, DISCOVERY_PORT));
    }
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 512];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || sock.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                if let Some(port) = parse_discovery_reply(&buf[..n]) {
                    let entry = (from.ip().to_string(), port);
                    if !found.contains(&entry) {
                        found.push(entry);
                    }
                }
            }
            Err(_) => break,
        }
    }
    // Een server op deze computer antwoordt twee keer: via het netwerkadres (broadcast) en via
    // 127.0.0.1. Houd alleen 127.0.0.1.
    let local_ports: Vec<u16> = found
        .iter()
        .filter(|(h, _)| h == "127.0.0.1")
        .map(|(_, p)| *p)
        .collect();
    found.retain(|(h, p)| h == "127.0.0.1" || !(local_ports.contains(p) && is_own_address(h)));
    found
}

/// Is dit een adres van deze computer zelf.
fn is_own_address(host: &str) -> bool {
    let Ok(ip) = host.parse::<std::net::IpAddr>() else {
        return false;
    };
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect((ip, 9)).and_then(|_| s.local_addr()))
        .is_ok_and(|a| a.ip() == ip)
}

fn management(host: &str, port: u16) -> Client {
    Client::new(host, port, "-", 0)
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

pub fn server_info(host: &str, port: u16) -> Result<AlpacaServer> {
    let c = management(host, port);
    let v = c.get_url(
        &c.quick,
        &format!("{}/management/v1/description", c.root),
        &[],
    )?;
    Ok(AlpacaServer {
        host: host.to_string(),
        port,
        server_name: text(&v, "ServerName"),
        manufacturer: text(&v, "Manufacturer"),
        version: text(&v, "ManufacturerVersion"),
        location: text(&v, "Location"),
    })
}

/// De apparaten die deze server aanbiedt (alleen de soorten die Nightgazer kent).
pub fn configured_devices(host: &str, port: u16) -> Result<Vec<AlpacaDeviceEntry>> {
    let c = management(host, port);
    let v = c.get_url(
        &c.quick,
        &format!("{}/management/v1/configureddevices", c.root),
        &[],
    )?;
    let list = v
        .as_array()
        .ok_or_else(|| bad_answer("configureddevices"))?;
    Ok(list
        .iter()
        .filter_map(|d| {
            let kind = match text(d, "DeviceType").to_ascii_lowercase().as_str() {
                "telescope" => DeviceKind::Mount,
                "camera" => DeviceKind::Camera,
                "focuser" => DeviceKind::Focuser,
                "filterwheel" => DeviceKind::FilterWheel,
                "rotator" => DeviceKind::Rotator,
                "covercalibrator" => DeviceKind::FlatPanel,
                _ => return None,
            };
            Some(AlpacaDeviceEntry {
                name: text(d, "DeviceName"),
                kind,
                number: d["DeviceNumber"].as_u64().unwrap_or(0) as u32,
                unique_id: text(d, "UniqueID"),
            })
        })
        .collect())
}

// ───────────────────────────── Montering ─────────────────────────────

pub struct AlpacaMount {
    c: Client,
    site: Option<(Option<f64>, Option<f64>, Option<f64>)>,
    /// Fout van een parkeer- of thuisopdracht die op de achtergrond liep.
    background: Arc<Mutex<Option<DeviceError>>>,
}

alpaca_device!(AlpacaMount, DeviceKind::Mount, "telescope", {
    site: Option<(Option<f64>, Option<f64>, Option<f64>)> = None,
    background: Arc<Mutex<Option<DeviceError>>> = Arc::new(Mutex::new(None)),
});

fn rate_from(n: i64) -> Option<TrackingRate> {
    Some(match n {
        0 => TrackingRate::Sidereal,
        1 => TrackingRate::Lunar,
        2 => TrackingRate::Solar,
        3 => TrackingRate::King,
        _ => return None,
    })
}

fn pier_from(n: i64) -> PierSide {
    match n {
        0 => PierSide::East,
        1 => PierSide::West,
        _ => PierSide::Unknown,
    }
}

/// Lees een tijd in ISO 8601, met of zonder `Z`.
fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|t| t.and_utc())
}

impl AlpacaMount {
    fn coords(ra_h: f64, dec_deg: f64) -> [(&'static str, String); 2] {
        [
            ("RightAscension", format!("{ra_h:.8}")),
            ("Declination", format!("{dec_deg:.7}")),
        ]
    }

    /// Voer een opdracht uit die lang kan blokkeren, zonder de aanroeper te laten wachten.
    fn in_background(&mut self, name: &'static str) {
        let c = self.c.clone();
        let slot = self.background.clone();
        std::thread::spawn(move || {
            if let Err(e) = c.put_slow(name, &[]) {
                if let Ok(mut s) = slot.lock() {
                    *s = Some(e);
                }
            }
        });
    }
}

impl Mount for AlpacaMount {
    fn caps(&mut self) -> Result<MountCaps> {
        let c = &self.c;
        let can = |name: &str| -> Result<bool> { Ok(opt(c.get(name))?.unwrap_or(false)) };
        let mut axis_rates: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
        for (i, rates) in axis_rates.iter_mut().enumerate() {
            let axis = [("Axis", i.to_string())];
            let ok = opt(c.get_with("canmoveaxis", &axis))?
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !ok {
                continue;
            }
            if let Some(Value::Array(list)) = opt(c.get_with("axisrates", &axis))? {
                for r in list {
                    if let (Some(lo), Some(hi)) = (r["Minimum"].as_f64(), r["Maximum"].as_f64()) {
                        rates.push((lo, hi));
                    }
                }
            }
        }
        let tracking_rates = opt(c.get::<Vec<i64>>("trackingrates"))?
            .unwrap_or_default()
            .into_iter()
            .filter_map(rate_from)
            .collect();
        Ok(MountCaps {
            can_slew: can("canslewasync")?,
            can_sync: can("cansync")?,
            can_park: can("canpark")?,
            can_unpark: can("canunpark")?,
            can_find_home: can("canfindhome")?,
            can_set_tracking: can("cansettracking")?,
            can_pulse_guide: can("canpulseguide")?,
            can_report_pier_side: opt(c.get::<i64>("sideofpier"))?.is_some(),
            axis_rates,
            tracking_rates,
        })
    }

    fn status(&mut self) -> Result<MountStatus> {
        if let Some(e) = self.background.lock().ok().and_then(|mut s| s.take()) {
            return Err(e);
        }
        let c = &self.c;
        let site = match self.site {
            Some(s) => s,
            None => {
                let s = (
                    opt(c.get("sitelatitude"))?,
                    opt(c.get("sitelongitude"))?,
                    opt(c.get("siteelevation"))?,
                );
                self.site = Some(s);
                s
            }
        };
        let equinox = match opt(c.get::<i64>("equatorialsystem"))? {
            Some(1) | None => Equinox::JNow,
            Some(2) => Equinox::J2000,
            Some(_) => Equinox::Other,
        };
        Ok(MountStatus {
            ra_h: c.get("rightascension")?,
            dec_deg: c.get("declination")?,
            equinox,
            alt_deg: opt(c.get("altitude"))?,
            az_deg: opt(c.get("azimuth"))?,
            sidereal_time_h: opt(c.get("siderealtime"))?,
            tracking: opt(c.get("tracking"))?.unwrap_or(false),
            tracking_rate: opt(c.get::<i64>("trackingrate"))?
                .and_then(rate_from)
                .unwrap_or_default(),
            slewing: opt(c.get("slewing"))?.unwrap_or(false),
            parked: opt(c.get("atpark"))?.unwrap_or(false),
            at_home: opt(c.get("athome"))?.unwrap_or(false),
            pier_side: opt(c.get::<i64>("sideofpier"))?
                .map(pier_from)
                .unwrap_or_default(),
            pier_side_estimated: false,
            pulse_guiding: opt(c.get("ispulseguiding"))?.unwrap_or(false),
            utc: opt(c.get::<String>("utcdate"))?.and_then(|s| parse_time(&s)),
            site_lat_deg: site.0,
            site_lon_deg: site.1,
            site_elevation_m: site.2,
        })
    }

    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.c
            .put("slewtocoordinatesasync", &Self::coords(ra_h, dec_deg))
    }

    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.c
            .put("synctocoordinates", &Self::coords(ra_h, dec_deg))
    }

    fn abort_slew(&mut self) -> Result<()> {
        // Eerst de assen: abortslew stopt bij sommige drivers een moveaxis niet. Een driver
        // zonder moveaxis of een geparkeerde montering is hier geen fout.
        for axis in 0..2 {
            let r = self.c.put(
                "moveaxis",
                &[("Axis", axis.to_string()), ("Rate", "0".to_string())],
            );
            opt(r)?;
        }
        match self.c.put("abortslew", &[]) {
            Err(DeviceError::Invalid(_)) => Ok(()),
            r => r,
        }
    }

    fn set_tracking(&mut self, on: bool) -> Result<()> {
        self.c.put("tracking", &[("Tracking", flag(on))])
    }

    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        let n = match rate {
            TrackingRate::Sidereal => 0,
            TrackingRate::Lunar => 1,
            TrackingRate::Solar => 2,
            TrackingRate::King => 3,
        };
        self.c
            .put("trackingrate", &[("TrackingRate", n.to_string())])
    }

    fn park(&mut self) -> Result<()> {
        self.in_background("park");
        Ok(())
    }

    fn unpark(&mut self) -> Result<()> {
        self.c.put_slow("unpark", &[])
    }

    fn find_home(&mut self) -> Result<()> {
        self.in_background("findhome");
        Ok(())
    }

    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        let n = match axis {
            Axis::Ra => 0,
            Axis::Dec => 1,
        };
        self.c.put(
            "moveaxis",
            &[
                ("Axis", n.to_string()),
                ("Rate", format!("{rate_deg_s:.6}")),
            ],
        )
    }

    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        let n = match dir {
            GuideDirection::North => 0,
            GuideDirection::South => 1,
            GuideDirection::East => 2,
            GuideDirection::West => 3,
        };
        self.c.put(
            "pulseguide",
            &[("Direction", n.to_string()), ("Duration", ms.to_string())],
        )
    }

    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide> {
        let v = self
            .c
            .get_with("destinationsideofpier", &Self::coords(ra_h, dec_deg))?;
        Ok(pier_from(v.as_i64().unwrap_or(-1)))
    }

    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()> {
        self.site = None;
        self.c
            .put("sitelatitude", &[("SiteLatitude", format!("{lat_deg:.6}"))])?;
        self.c.put(
            "sitelongitude",
            &[("SiteLongitude", format!("{lon_deg:.6}"))],
        )?;
        // Niet elke montering kent een hoogte.
        opt(self.c.put(
            "siteelevation",
            &[("SiteElevation", format!("{elevation_m:.1}"))],
        ))?;
        Ok(())
    }

    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        let s = t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
        self.c.put("utcdate", &[("UTCDate", s)])
    }
}

// ───────────────────────────── Camera ─────────────────────────────

pub struct AlpacaCamera {
    c: Client,
    caps: Option<CameraCaps>,
    last: Option<(Exposure, DateTime<Utc>)>,
    name: String,
}

alpaca_device!(AlpacaCamera, DeviceKind::Camera, "camera", {
    caps: Option<CameraCaps> = None,
    last: Option<(Exposure, DateTime<Utc>)> = None,
    name: String = String::new(),
});

/// Kop van een ImageBytes-antwoord (44 bytes, little-endian).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ImageBytesHeader {
    error: i32,
    data_start: usize,
    transmission_type: i32,
    rank: i32,
    dims: [usize; 3],
}

fn parse_image_bytes_header(b: &[u8]) -> Result<ImageBytesHeader> {
    if b.len() < 44 {
        return Err(bad_answer("ImageBytes"));
    }
    let int = |at: usize| i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let h = ImageBytesHeader {
        error: int(4),
        data_start: int(16).max(0) as usize,
        transmission_type: int(24),
        rank: int(28),
        dims: [
            int(32).max(0) as usize,
            int(36).max(0) as usize,
            int(40).max(0) as usize,
        ],
    };
    if int(0) != 1 || h.data_start < 44 || h.data_start > b.len() {
        return Err(bad_answer("ImageBytes"));
    }
    Ok(h)
}

/// Pixels uit Alpaca-volgorde (kolom voor kolom, `[x][y]` of `[x][y][vlak]`) naar rij voor rij,
/// vlak na vlak. `at(i)` geeft het i-de element zoals verzonden.
fn reorder(w: usize, h: usize, planes: usize, at: impl Fn(usize) -> u16) -> Vec<u16> {
    let mut out = vec![0u16; w * h * planes];
    for x in 0..w {
        for y in 0..h {
            for p in 0..planes {
                out[p * w * h + y * w + x] = at((x * h + y) * planes + p);
            }
        }
    }
    out
}

fn clamp16(v: i64) -> u16 {
    v.clamp(0, 65_535) as u16
}

/// Lees een ImageBytes-antwoord. Geeft (breedte, hoogte, vlakken, pixels).
fn decode_image_bytes(b: &[u8]) -> Result<(usize, usize, usize, Vec<u16>)> {
    let h = parse_image_bytes_header(b)?;
    let body = &b[h.data_start..];
    if h.error != 0 {
        return Err(map_error(h.error as i64, &String::from_utf8_lossy(body)));
    }
    let (w, ht) = (h.dims[0], h.dims[1]);
    let planes = match h.rank {
        2 => 1,
        3 => h.dims[2],
        _ => return Err(bad_answer("ImageBytes")),
    };
    let size = match h.transmission_type {
        6 => 1,
        1 | 8 => 2,
        2 | 9 | 4 => 4,
        3 | 5 | 7 => 8,
        _ => return Err(bad_answer("ImageBytes")),
    };
    let n = w * ht * planes;
    if w == 0 || ht == 0 || !(1..=4).contains(&planes) || body.len() < n * size {
        return Err(bad_answer("ImageBytes"));
    }
    let t = h.transmission_type;
    let at = |i: usize| -> u16 {
        let s = &body[i * size..(i + 1) * size];
        match t {
            6 => s[0] as u16,
            1 => clamp16(i16::from_le_bytes([s[0], s[1]]) as i64),
            8 => u16::from_le_bytes([s[0], s[1]]),
            2 => clamp16(i32::from_le_bytes([s[0], s[1], s[2], s[3]]) as i64),
            9 => clamp16(u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as i64),
            4 => clamp16(f32::from_le_bytes([s[0], s[1], s[2], s[3]]).round() as i64),
            3 => {
                let mut a = [0u8; 8];
                a.copy_from_slice(s);
                clamp16(f64::from_le_bytes(a).round() as i64)
            }
            _ => {
                let mut a = [0u8; 8];
                a.copy_from_slice(s);
                clamp16(i64::from_le_bytes(a))
            }
        }
    };
    Ok((w, ht, planes, reorder(w, ht, planes, at)))
}

/// Lees de JSON-vorm van `imagearray`: `Value[x][y]` of `Value[x][y][vlak]`.
fn decode_image_json(v: &Value) -> Result<(usize, usize, usize, Vec<u16>)> {
    let bad = || bad_answer("imagearray");
    let cols = v.as_array().ok_or_else(bad)?;
    let w = cols.len();
    let first = cols.first().and_then(|c| c.as_array()).ok_or_else(bad)?;
    let h = first.len();
    let planes = first
        .first()
        .and_then(|p| p.as_array())
        .map(|a| a.len())
        .unwrap_or(1);
    if w == 0 || h == 0 || planes == 0 {
        return Err(bad());
    }
    let num = |v: &Value| clamp16(v.as_f64().unwrap_or(0.0).round() as i64);
    let mut flat = Vec::with_capacity(w * h * planes);
    for col in cols {
        let col = col.as_array().filter(|c| c.len() == h).ok_or_else(bad)?;
        for px in col {
            match px.as_array() {
                Some(p) if p.len() == planes => flat.extend(p.iter().map(num)),
                None if planes == 1 => flat.push(num(px)),
                _ => return Err(bad()),
            }
        }
    }
    Ok((w, h, planes, reorder(w, h, planes, |i| flat[i])))
}

impl AlpacaCamera {
    fn fetch_image(&self) -> Result<(usize, usize, usize, Vec<u16>)> {
        let c = &self.c;
        let mut resp = c
            .slow
            .get(format!("{}/imagearray", c.base))
            .header("Accept", "application/imagebytes, application/json")
            .query("ClientID", client_id().to_string())
            .query("ClientTransactionID", next_transaction().to_string())
            .call()
            .map_err(|e| c.io_error(e))?;
        let binary = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.to_ascii_lowercase().contains("imagebytes"));
        if !binary {
            return decode_image_json(&c.finish(resp)?);
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(1 << 30)
            .read_to_vec()
            .map_err(|e| c.io_error(e))?;
        decode_image_bytes(&bytes)
    }
}

impl Camera for AlpacaCamera {
    fn caps(&mut self) -> Result<CameraCaps> {
        let c = &self.c;
        let sensor = match opt(c.get::<i64>("sensortype"))? {
            Some(0) | None => SensorType::Mono,
            Some(1) => SensorType::Color,
            Some(2) => SensorType::Rggb,
            Some(_) => SensorType::Other,
        };
        let gain = match opt(c.get::<Vec<String>>("gains"))? {
            Some(list) if !list.is_empty() => GainMode::List(list),
            _ => match (opt(c.get("gainmin"))?, opt(c.get("gainmax"))?) {
                (Some(min), Some(max)) => GainMode::Range { min, max },
                _ => GainMode::None,
            },
        };
        let offset_range = match (opt(c.get("offsetmin"))?, opt(c.get("offsetmax"))?) {
            (Some(a), Some(b)) => Some((a, b)),
            _ => None,
        };
        let bayer = |name: &str| -> Result<u8> {
            Ok(opt(c.get::<i64>(name))?.unwrap_or(0).clamp(0, 1) as u8)
        };
        let caps = CameraCaps {
            width: c.get("cameraxsize")?,
            height: c.get("cameraysize")?,
            pixel_um: (
                opt(c.get("pixelsizex"))?.unwrap_or(0.0),
                opt(c.get("pixelsizey"))?.unwrap_or(0.0),
            ),
            sensor,
            bayer_offset: if sensor == SensorType::Rggb {
                (bayer("bayeroffsetx")?, bayer("bayeroffsety")?)
            } else {
                (0, 0)
            },
            max_bin: opt(c.get::<i64>("maxbinx"))?.unwrap_or(1).clamp(1, 255) as u8,
            exposure_min_s: opt(c.get("exposuremin"))?.unwrap_or(0.0),
            exposure_max_s: opt(c.get("exposuremax"))?.unwrap_or(3600.0),
            gain,
            offset_range,
            can_abort: opt(c.get("canabortexposure"))?.unwrap_or(false),
            can_stop: opt(c.get("canstopexposure"))?.unwrap_or(false),
            can_cool: opt(c.get("cansetccdtemperature"))?.unwrap_or(false),
            has_shutter: opt(c.get("hasshutter"))?.unwrap_or(false),
            max_adu: opt(c.get::<i64>("maxadu"))?.unwrap_or(65_535).max(1) as u32,
            sensor_name: opt(c.get("sensorname"))?.unwrap_or_default(),
        };
        self.name = opt(c.get("name"))?.unwrap_or_default();
        self.caps = Some(caps.clone());
        Ok(caps)
    }

    fn status(&mut self) -> Result<CameraStatus> {
        let c = &self.c;
        let state = match c.get::<i64>("camerastate")? {
            0 => CameraState::Idle,
            1 => CameraState::Waiting,
            2 => CameraState::Exposing,
            3 => CameraState::Reading,
            4 => CameraState::Download,
            _ => CameraState::Error,
        };
        Ok(CameraStatus {
            state,
            progress: opt(c.get::<f64>("percentcompleted"))?.map(|p| (p / 100.0).clamp(0.0, 1.0)),
            image_ready: opt(c.get("imageready"))?.unwrap_or(false),
            temperature_c: opt(c.get("ccdtemperature"))?,
            cooler_on: opt(c.get("cooleron"))?,
            cooler_power_pct: opt(c.get("coolerpower"))?,
            gain: opt(c.get("gain"))?,
            offset: opt(c.get("offset"))?,
            battery_pct: None,
        })
    }

    fn start_exposure(&mut self, e: &Exposure) -> Result<()> {
        let caps = match &self.caps {
            Some(c) => c.clone(),
            None => self.caps()?,
        };
        let bin = e.bin.clamp(1, caps.max_bin.max(1)) as u32;
        let c = &self.c;
        // Camera's zonder binning weigeren soms het zetten ervan; bij 1×1 maakt dat niet uit.
        for name in ["binx", "biny"] {
            let r = c.put(
                name,
                &[(
                    if name == "binx" { "BinX" } else { "BinY" },
                    bin.to_string(),
                )],
            );
            if bin > 1 {
                r?;
            } else {
                opt(r)?;
            }
        }
        // Het deelbeeld gaat in gebinde pixels.
        let (x, y, w, h) = e.subframe.unwrap_or((0, 0, caps.width, caps.height));
        let frame = [
            ("startx", "StartX", x / bin),
            ("starty", "StartY", y / bin),
            ("numx", "NumX", (w / bin).max(1)),
            ("numy", "NumY", (h / bin).max(1)),
        ];
        for (name, key, v) in frame {
            c.put(name, &[(key, v.to_string())])?;
        }
        if let Some(g) = e.gain {
            c.put("gain", &[("Gain", g.to_string())])?;
        }
        if let Some(o) = e.offset {
            c.put("offset", &[("Offset", o.to_string())])?;
        }
        let start = Utc::now();
        c.put(
            "startexposure",
            &[
                ("Duration", format!("{:.6}", e.seconds)),
                ("Light", flag(e.light)),
            ],
        )?;
        self.last = Some((
            Exposure {
                bin: bin as u8,
                ..e.clone()
            },
            start,
        ));
        Ok(())
    }

    fn abort_exposure(&mut self) -> Result<()> {
        self.c.put("abortexposure", &[])
    }

    fn stop_exposure(&mut self) -> Result<()> {
        self.c.put("stopexposure", &[])
    }

    fn download(&mut self) -> Result<Frame> {
        let caps = match &self.caps {
            Some(c) => c.clone(),
            None => self.caps()?,
        };
        let (w, h, planes, data) = self.fetch_image()?;
        let c = &self.c;
        let (exp, started) = self
            .last
            .clone()
            .unwrap_or_else(|| (Exposure::default(), Utc::now()));
        let start = opt(c.get::<String>("lastexposurestarttime"))?
            .and_then(|s| parse_time(&s))
            .unwrap_or(started);
        let (sensor, channels) = match planes {
            1 => (
                // Een gebind Bayer-beeld heeft geen bruikbaar patroon meer.
                if caps.sensor == SensorType::Color
                    || (caps.sensor == SensorType::Rggb && exp.bin > 1)
                {
                    SensorType::Mono
                } else {
                    caps.sensor
                },
                1,
            ),
            3 => (SensorType::Color, 3),
            _ => return Err(bad_answer("imagearray")),
        };
        let sub = exp.subframe.unwrap_or((0, 0, 0, 0));
        Ok(Frame {
            width: w as u32,
            height: h as u32,
            channels,
            data,
            sensor,
            bayer_offset: (
                (caps.bayer_offset.0 + (sub.0 % 2) as u8) % 2,
                (caps.bayer_offset.1 + (sub.1 % 2) as u8) % 2,
            ),
            exposure_s: opt(c.get("lastexposureduration"))?.unwrap_or(exp.seconds),
            start,
            light: exp.light,
            bin: exp.bin,
            gain: opt(c.get("gain"))?.or(exp.gain),
            offset: opt(c.get("offset"))?.or(exp.offset),
            temperature_c: opt(c.get("ccdtemperature"))?,
            pixel_um: (
                caps.pixel_um.0 * exp.bin as f64,
                caps.pixel_um.1 * exp.bin as f64,
            ),
            camera_name: self.name.clone(),
            raw_file: None,
        })
    }

    fn set_cooler(&mut self, on: bool, target_c: Option<f64>) -> Result<()> {
        if let Some(t) = target_c {
            self.c.put(
                "setccdtemperature",
                &[("SetCCDTemperature", format!("{t:.1}"))],
            )?;
        }
        self.c.put("cooleron", &[("CoolerOn", flag(on))])
    }
}

// ───────────────────────────── Focuser ─────────────────────────────

pub struct AlpacaFocuser {
    c: Client,
}

alpaca_device!(AlpacaFocuser, DeviceKind::Focuser, "focuser", {});

impl Focuser for AlpacaFocuser {
    fn caps(&mut self) -> Result<FocuserCaps> {
        let c = &self.c;
        let max_step = opt(c.get("maxstep"))?.unwrap_or(0);
        Ok(FocuserCaps {
            absolute: opt(c.get("absolute"))?.unwrap_or(true),
            max_step,
            max_increment: opt(c.get("maxincrement"))?.unwrap_or(max_step),
            step_size_um: opt(c.get("stepsize"))?,
            temp_comp_available: opt(c.get("tempcompavailable"))?.unwrap_or(false),
        })
    }

    fn status(&mut self) -> Result<FocuserStatus> {
        let c = &self.c;
        Ok(FocuserStatus {
            position: opt(c.get("position"))?.unwrap_or(0),
            moving: c.get("ismoving")?,
            temperature_c: opt(c.get("temperature"))?,
            temp_comp: opt(c.get("tempcomp"))?.unwrap_or(false),
        })
    }

    fn move_to(&mut self, position: i32) -> Result<()> {
        self.c.put("move", &[("Position", position.to_string())])
    }

    fn halt(&mut self) -> Result<()> {
        self.c.put("halt", &[])
    }

    fn set_temp_comp(&mut self, on: bool) -> Result<()> {
        self.c.put("tempcomp", &[("TempComp", flag(on))])
    }
}

// ───────────────────────────── Filterwiel ─────────────────────────────

pub struct AlpacaFilterWheel {
    c: Client,
}

alpaca_device!(AlpacaFilterWheel, DeviceKind::FilterWheel, "filterwheel", {
});

impl FilterWheel for AlpacaFilterWheel {
    fn status(&mut self) -> Result<FilterWheelStatus> {
        let c = &self.c;
        let names: Vec<String> = opt(c.get("names"))?.unwrap_or_default();
        let pos: i64 = c.get("position")?;
        Ok(FilterWheelStatus {
            focus_offsets: opt(c.get("focusoffsets"))?.unwrap_or_else(|| vec![0; names.len()]),
            names,
            position: usize::try_from(pos).ok(),
        })
    }

    fn set_position(&mut self, position: usize) -> Result<()> {
        self.c
            .put("position", &[("Position", position.to_string())])
    }
}

// ───────────────────────────── Rotator ─────────────────────────────

pub struct AlpacaRotator {
    c: Client,
}

alpaca_device!(AlpacaRotator, DeviceKind::Rotator, "rotator", {});

impl Rotator for AlpacaRotator {
    fn status(&mut self) -> Result<RotatorStatus> {
        let c = &self.c;
        Ok(RotatorStatus {
            position_deg: c.get("position")?,
            mechanical_deg: opt(c.get("mechanicalposition"))?,
            moving: c.get("ismoving")?,
            reverse: opt(c.get("reverse"))?.unwrap_or(false),
        })
    }

    fn move_to(&mut self, position_deg: f64) -> Result<()> {
        self.c.put(
            "moveabsolute",
            &[("Position", format!("{:.3}", position_deg.rem_euclid(360.0)))],
        )
    }

    fn halt(&mut self) -> Result<()> {
        self.c.put("halt", &[])
    }

    fn sync(&mut self, position_deg: f64) -> Result<()> {
        self.c.put(
            "sync",
            &[("Position", format!("{:.3}", position_deg.rem_euclid(360.0)))],
        )
    }
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

pub struct AlpacaFlatPanel {
    c: Client,
}

alpaca_device!(AlpacaFlatPanel, DeviceKind::FlatPanel, "covercalibrator", {
});

/// ASCOM `CoverStatus`: 0 geen, 1 dicht, 2 beweegt, 3 open, 4 onbekend, 5 fout.
pub(crate) fn cover_state(n: i64) -> CoverState {
    match n {
        0 => CoverState::NotPresent,
        1 => CoverState::Closed,
        2 => CoverState::Moving,
        3 => CoverState::Open,
        5 => CoverState::Error,
        _ => CoverState::Unknown,
    }
}

/// ASCOM `CalibratorStatus`: 0 geen, 1 uit, 2 niet klaar, 3 klaar, 4 onbekend, 5 fout.
pub(crate) fn light_state(n: i64) -> LightState {
    match n {
        0 => LightState::NotPresent,
        1 => LightState::Off,
        2 => LightState::NotReady,
        3 => LightState::Ready,
        5 => LightState::Error,
        _ => LightState::Unknown,
    }
}

impl FlatPanel for AlpacaFlatPanel {
    fn status(&mut self) -> Result<FlatPanelStatus> {
        let c = &self.c;
        let light = light_state(c.get("calibratorstate")?);
        let has_light = light != LightState::NotPresent;
        Ok(FlatPanelStatus {
            cover: cover_state(c.get("coverstate")?),
            light,
            brightness: if has_light {
                opt(c.get("brightness"))?.unwrap_or(0)
            } else {
                0
            },
            max_brightness: if has_light {
                opt(c.get("maxbrightness"))?.unwrap_or(0)
            } else {
                0
            },
        })
    }

    fn set_light(&mut self, brightness: Option<i32>) -> Result<()> {
        match brightness {
            Some(b) => self
                .c
                .put("calibratoron", &[("Brightness", b.max(0).to_string())]),
            None => self.c.put("calibratoroff", &[]),
        }
    }

    fn set_cover(&mut self, open: bool) -> Result<()> {
        self.c
            .put(if open { "opencover" } else { "closecover" }, &[])
    }

    fn halt_cover(&mut self) -> Result<()> {
        self.c.put("haltcover", &[])
    }
}

#[cfg(test)]
mod tests;
