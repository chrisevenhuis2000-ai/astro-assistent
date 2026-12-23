//! De zes soorten apparaat op de standaardeigenschappen van INDI
//! (<https://indilib.org/developers/developer-manual/101-standard-properties.html>).

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDateTime, Utc};
use nachtwacht_i18n::tr;

use super::{IndiClient, PropState, Property};
use crate::{
    Axis, Camera, CameraCaps, CameraState, CameraStatus, CoverState, Device, DeviceError,
    DeviceInfo, DeviceKind, Equinox, Exposure, FilterWheel, FilterWheelStatus, FlatPanel,
    FlatPanelStatus, Focuser, FocuserCaps, FocuserStatus, Frame, GainMode, GuideDirection,
    LightState, Mount, MountCaps, MountStatus, PierSide, Result, Rotator, RotatorStatus,
    SensorType, TrackingRate,
};

/// Zo lang mag een driver erover doen om zijn apparaat te verbinden.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Zo lang wachten we tot de server het apparaat noemt (hij meldt alles kort na het verbinden).
const FIND_TIMEOUT: Duration = Duration::from_secs(6);

fn unsupported(what: &str) -> DeviceError {
    DeviceError::NotSupported(tr!("Deze INDI-driver kan dit niet: {w}", w = what).to_string())
}

/// Wat elk INDI-apparaat deelt: de server, de naam en de verbinding.
struct Link {
    host: String,
    port: u16,
    device: String,
    kind: DeviceKind,
    client: Option<Arc<IndiClient>>,
    /// Wanneer we voor het laatst een opdracht aan een eigenschap stuurden.
    sent: std::cell::RefCell<std::collections::HashMap<String, Instant>>,
}

/// Zo lang na een opdracht geldt een beweging als bezig, ook als de server nog iets anders
/// zegt: drivers sturen elke seconde hun stand, en zo'n bericht van vlak vóór de opdracht kan
/// er nog na komen.
const GRACE: Duration = Duration::from_millis(1500);

impl Link {
    fn new(host: &str, port: u16, device: &str, kind: DeviceKind) -> Self {
        Self {
            host: host.trim().to_string(),
            port,
            device: device.to_string(),
            kind,
            client: None,
            sent: Default::default(),
        }
    }

    fn c(&self) -> Result<&Arc<IndiClient>> {
        match &self.client {
            Some(c) if c.alive() => Ok(c),
            Some(c) => Err(DeviceError::Io(
                tr!("De verbinding met de INDI-server {a} is weg", a = c.addr()).to_string(),
            )),
            None => Err(DeviceError::NotConnected(
                tr!("{d}: niet verbonden", d = self.device.clone()).to_string(),
            )),
        }
    }

    fn prop(&self, name: &str) -> Option<Property> {
        self.client
            .as_ref()
            .and_then(|c| c.prop(&self.device, name))
    }

    fn need(&self, name: &str) -> Result<Property> {
        self.c()?;
        self.prop(name).ok_or_else(|| unsupported(name))
    }

    fn number(&self, prop: &str, member: &str) -> Option<f64> {
        self.client
            .as_ref()
            .and_then(|c| c.number(&self.device, prop, member))
    }

    fn on(&self, prop: &str, member: &str) -> Option<bool> {
        self.client
            .as_ref()
            .and_then(|c| c.on(&self.device, prop, member))
    }

    fn state(&self, prop: &str) -> Option<PropState> {
        self.client
            .as_ref()
            .and_then(|c| c.state(&self.device, prop))
    }

    fn busy(&self, prop: &str) -> bool {
        self.state(prop) == Some(PropState::Busy)
    }

    /// Is deze beweging bezig: de driver zegt *Busy*, of de opdracht is net verstuurd.
    fn active(&self, prop: &str) -> bool {
        self.busy(prop)
            || self
                .sent
                .borrow()
                .get(prop)
                .is_some_and(|t| t.elapsed() < GRACE)
    }

    fn note_sent(&self, prop: &str) {
        self.sent
            .borrow_mut()
            .insert(prop.to_string(), Instant::now());
    }

    fn numbers(&self, prop: &str, v: &[(&str, f64)]) -> Result<()> {
        self.need(prop)?;
        self.c()?.send_numbers(&self.device, prop, v)?;
        self.note_sent(prop);
        Ok(())
    }

    fn switch(&self, prop: &str, member: &str) -> Result<()> {
        let p = self.need(prop)?;
        if !p.has(member) {
            return Err(unsupported(&format!("{prop}.{member}")));
        }
        self.c()?
            .send_switches(&self.device, prop, &[(member, true)])?;
        self.note_sent(prop);
        Ok(())
    }

    /// Wacht tot de driver op de laatste opdracht aan deze eigenschap heeft geantwoord.
    fn settle(&self, prop: &str, timeout: Duration) -> Result<()> {
        let key = (self.device.clone(), prop.to_string());
        let c = self.c()?;
        let done = c.wait_until(timeout, |p| {
            p.get(&key).is_none_or(|p| p.state != PropState::Busy)
        })?;
        if !done {
            return Err(DeviceError::Timeout(
                tr!(
                    "{d}: geen antwoord op {p}",
                    d = self.device.clone(),
                    p = prop
                )
                .to_string(),
            ));
        }
        if c.state(&self.device, prop) == Some(PropState::Alert) {
            return Err(self.refused(prop));
        }
        Ok(())
    }

    fn refused(&self, prop: &str) -> DeviceError {
        let msg = self
            .client
            .as_ref()
            .and_then(|c| c.last_message(&self.device))
            .unwrap_or_else(|| prop.to_string());
        DeviceError::Driver {
            code: 0,
            message: tr!("{d}: {m}", d = self.device.clone(), m = msg).to_string(),
        }
    }

    fn connect(&mut self) -> Result<()> {
        if self.device.trim().is_empty() {
            return Err(DeviceError::Invalid(
                tr!("Kies eerst een apparaat van de INDI-server").to_string(),
            ));
        }
        let c = IndiClient::shared(&self.host, self.port)?;
        if !c.wait_prop(&self.device, "CONNECTION", FIND_TIMEOUT)? {
            let names: Vec<String> = c.devices().into_iter().map(|d| d.0).collect();
            return Err(DeviceError::NotConnected(
                tr!(
                    "De INDI-server {a} heeft geen apparaat \"{d}\". Wel: {l}",
                    a = c.addr(),
                    d = self.device.clone(),
                    l = if names.is_empty() {
                        tr!("niets").to_string()
                    } else {
                        names.join(", ")
                    }
                )
                .to_string(),
            ));
        }
        self.client = Some(c.clone());
        if c.on(&self.device, "CONNECTION", "CONNECT") != Some(true) {
            c.send_switches(&self.device, "CONNECTION", &[("CONNECT", true)])?;
            let key = (self.device.clone(), "CONNECTION".to_string());
            let ok = c.wait_until(CONNECT_TIMEOUT, |p| {
                p.get(&key).is_some_and(|p| {
                    p.state != PropState::Busy
                        && (p.on("CONNECT") == Some(true) || p.state == PropState::Alert)
                })
            })?;
            if !ok || c.on(&self.device, "CONNECTION", "CONNECT") != Some(true) {
                let e = self.refused("CONNECTION");
                self.client = None;
                return Err(e);
            }
        }
        // de driver meldt zijn eigenschappen pas na het verbinden: wacht even tot ze er zijn
        let first = match self.kind {
            DeviceKind::Mount => "EQUATORIAL_EOD_COORD",
            DeviceKind::Camera => "CCD_EXPOSURE",
            DeviceKind::Focuser => "ABS_FOCUS_POSITION",
            DeviceKind::FilterWheel => "FILTER_SLOT",
            DeviceKind::Rotator => "ABS_ROTATOR_ANGLE",
            DeviceKind::FlatPanel => "",
        };
        if !first.is_empty() {
            let _ = c.wait_prop(&self.device, first, Duration::from_secs(5))?;
        }
        std::thread::sleep(Duration::from_millis(200));
        Ok(())
    }

    fn disconnect(&mut self) -> Result<()> {
        if let Some(c) = self.client.take() {
            if c.alive() && c.on(&self.device, "CONNECTION", "CONNECT") == Some(true) {
                let _ = c.send_switches(&self.device, "CONNECTION", &[("DISCONNECT", true)]);
            }
        }
        Ok(())
    }

    fn is_connected(&self) -> bool {
        self.client
            .as_ref()
            .is_some_and(|c| c.alive() && c.on(&self.device, "CONNECTION", "CONNECT") == Some(true))
    }

    fn info(&self) -> DeviceInfo {
        let p = self.prop("DRIVER_INFO");
        let t = |m: &str| p.as_ref().and_then(|p| p.text(m)).unwrap_or("").to_string();
        DeviceInfo {
            name: self.device.clone(),
            description: format!("INDI · {}:{}", self.host, self.port),
            driver_info: t("DRIVER_EXEC"),
            driver_version: t("DRIVER_VERSION"),
            interface_version: None,
        }
    }
}

macro_rules! indi_device {
    ($ty:ident, $kind:expr) => {
        impl Device for $ty {
            fn kind(&self) -> DeviceKind {
                $kind
            }
            fn connect(&mut self) -> Result<()> {
                self.l.connect()?;
                self.after_connect()
            }
            fn disconnect(&mut self) -> Result<()> {
                self.l.disconnect()
            }
            fn is_connected(&mut self) -> Result<bool> {
                Ok(self.l.is_connected())
            }
            fn info(&mut self) -> Result<DeviceInfo> {
                Ok(self.l.info())
            }
        }
    };
}

// ───────────────────────────── Montering ─────────────────────────────

pub struct IndiMount {
    l: Link,
    /// Geparkeerd, zoals laatst gemeld terwijl de montering stilstond. Tijdens het parkeren
    /// en ontparkeren zegt de schakelaar al waar hij heen gaat.
    parked: bool,
}

indi_device!(IndiMount, DeviceKind::Mount);

/// De snelheid (°/s) die we bij de n-de van `count` handsnelheden van een INDI-montering
/// noemen: van geleidesnelheid (ongeveer sterrentijd) tot een paar graden per seconde. INDI
/// geeft alleen namen, geen getallen.
pub fn nominal_rate(index: usize, count: usize) -> f64 {
    const LOW: f64 = 0.004;
    const HIGH: f64 = 3.0;
    if count <= 1 {
        return 0.5;
    }
    LOW * (HIGH / LOW).powf(index as f64 / (count - 1) as f64)
}

impl IndiMount {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::Mount),
            parked: false,
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        Ok(())
    }

    fn coords(&self) -> Result<Property> {
        self.l.need("EQUATORIAL_EOD_COORD")
    }

    fn goto(&mut self, mode: &str, ra_h: f64, dec_deg: f64) -> Result<()> {
        if !(0.0..24.0).contains(&ra_h) || !(-90.0..=90.0).contains(&dec_deg) {
            return Err(DeviceError::Invalid(
                tr!("Ongeldige coördinaten").to_string(),
            ));
        }
        self.coords()?;
        self.l.switch("ON_COORD_SET", mode)?;
        self.l.settle("ON_COORD_SET", Duration::from_secs(5))?;
        self.l
            .numbers("EQUATORIAL_EOD_COORD", &[("RA", ra_h), ("DEC", dec_deg)])
    }
}

impl Mount for IndiMount {
    fn caps(&mut self) -> Result<MountCaps> {
        self.l.c()?;
        let set = self.l.prop("ON_COORD_SET");
        let has = |m: &str| set.as_ref().is_some_and(|p| p.has(m));
        let rates = self
            .l
            .prop("TELESCOPE_SLEW_RATE")
            .map_or(0, |p| p.members.len());
        let motion = self.l.prop("TELESCOPE_MOTION_NS").is_some()
            && self.l.prop("TELESCOPE_MOTION_WE").is_some();
        let axis: Vec<(f64, f64)> = if motion {
            (0..rates.max(1))
                .map(|i| {
                    let r = nominal_rate(i, rates.max(1));
                    (r, r)
                })
                .collect()
        } else {
            vec![]
        };
        let mut tracking_rates = Vec::new();
        if let Some(p) = self.l.prop("TELESCOPE_TRACK_MODE") {
            for (m, r) in [
                ("TRACK_SIDEREAL", TrackingRate::Sidereal),
                ("TRACK_LUNAR", TrackingRate::Lunar),
                ("TRACK_SOLAR", TrackingRate::Solar),
            ] {
                if p.has(m) {
                    tracking_rates.push(r);
                }
            }
        }
        if tracking_rates.is_empty() {
            tracking_rates.push(TrackingRate::Sidereal);
        }
        Ok(MountCaps {
            can_slew: has("TRACK") || has("SLEW"),
            can_sync: has("SYNC"),
            can_park: self.l.prop("TELESCOPE_PARK").is_some(),
            can_unpark: self.l.prop("TELESCOPE_PARK").is_some(),
            can_find_home: false,
            can_set_tracking: self.l.prop("TELESCOPE_TRACK_STATE").is_some(),
            can_pulse_guide: self.l.prop("TELESCOPE_TIMED_GUIDE_NS").is_some(),
            can_report_pier_side: self.l.prop("TELESCOPE_PIER_SIDE").is_some(),
            axis_rates: [axis.clone(), axis],
            tracking_rates,
        })
    }

    fn status(&mut self) -> Result<MountStatus> {
        let p = self.coords()?;
        if !self.l.active("TELESCOPE_PARK") {
            self.parked = self.l.on("TELESCOPE_PARK", "PARK") == Some(true);
        }
        let parked = self.parked;
        let slewing = self.l.active("EQUATORIAL_EOD_COORD") || self.l.active("TELESCOPE_PARK");
        // volgen: de schakelaar als die er is, anders "niet geparkeerd en niet aan het richten"
        let tracking = match self.l.on("TELESCOPE_TRACK_STATE", "TRACK_ON") {
            Some(v) => v && !parked,
            None => !parked && !slewing,
        };
        let rate = match self.l.prop("TELESCOPE_TRACK_MODE") {
            Some(p) if p.on("TRACK_LUNAR") == Some(true) => TrackingRate::Lunar,
            Some(p) if p.on("TRACK_SOLAR") == Some(true) => TrackingRate::Solar,
            _ => TrackingRate::Sidereal,
        };
        let pier_side = match self.l.prop("TELESCOPE_PIER_SIDE") {
            Some(p) if p.on("PIER_WEST") == Some(true) => PierSide::West,
            Some(p) if p.on("PIER_EAST") == Some(true) => PierSide::East,
            _ => PierSide::Unknown,
        };
        let utc = self
            .l
            .prop("TIME_UTC")
            .and_then(|p| p.text("UTC").map(str::to_string))
            .and_then(|t| {
                NaiveDateTime::parse_from_str(t.trim(), "%Y-%m-%dT%H:%M:%S")
                    .ok()
                    .map(|n| n.and_utc())
            });
        let lon =
            self.l.number("GEOGRAPHIC_COORD", "LONG").map(
                |l| {
                    if l > 180.0 {
                        l - 360.0
                    } else {
                        l
                    }
                },
            );
        Ok(MountStatus {
            ra_h: p.number("RA").unwrap_or(0.0),
            dec_deg: p.number("DEC").unwrap_or(0.0),
            equinox: Equinox::JNow,
            alt_deg: self.l.number("HORIZONTAL_COORD", "ALT"),
            az_deg: self.l.number("HORIZONTAL_COORD", "AZ"),
            sidereal_time_h: self.l.number("TIME_LST", "LST"),
            tracking,
            tracking_rate: rate,
            slewing,
            parked,
            at_home: false,
            pier_side,
            pier_side_estimated: false,
            pulse_guiding: self.l.busy("TELESCOPE_TIMED_GUIDE_NS")
                || self.l.busy("TELESCOPE_TIMED_GUIDE_WE"),
            utc,
            site_lat_deg: self.l.number("GEOGRAPHIC_COORD", "LAT"),
            site_lon_deg: lon,
            site_elevation_m: self.l.number("GEOGRAPHIC_COORD", "ELEV"),
        })
    }

    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        let set = self.l.need("ON_COORD_SET")?;
        let mode = if set.has("TRACK") { "TRACK" } else { "SLEW" };
        self.goto(mode, ra_h, dec_deg)
    }

    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.goto("SYNC", ra_h, dec_deg)?;
        self.l
            .settle("EQUATORIAL_EOD_COORD", Duration::from_secs(10))?;
        // terug naar richten, zodat een volgende opdracht van een ander programma niet synct
        let set = self.l.need("ON_COORD_SET")?;
        let mode = if set.has("TRACK") { "TRACK" } else { "SLEW" };
        self.l.switch("ON_COORD_SET", mode)
    }

    fn abort_slew(&mut self) -> Result<()> {
        self.l.sent.borrow_mut().clear();
        self.l.switch("TELESCOPE_ABORT_MOTION", "ABORT")
    }

    fn set_tracking(&mut self, on: bool) -> Result<()> {
        self.l.switch(
            "TELESCOPE_TRACK_STATE",
            if on { "TRACK_ON" } else { "TRACK_OFF" },
        )
    }

    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        let m = match rate {
            TrackingRate::Sidereal => "TRACK_SIDEREAL",
            TrackingRate::Lunar => "TRACK_LUNAR",
            TrackingRate::Solar => "TRACK_SOLAR",
            TrackingRate::King => return Err(unsupported("King")),
        };
        self.l.switch("TELESCOPE_TRACK_MODE", m)
    }

    fn park(&mut self) -> Result<()> {
        self.l.switch("TELESCOPE_PARK", "PARK")
    }

    fn unpark(&mut self) -> Result<()> {
        self.l.switch("TELESCOPE_PARK", "UNPARK")
    }

    fn find_home(&mut self) -> Result<()> {
        Err(unsupported(tr!("thuisstand zoeken").as_ref()))
    }

    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        if !rate_deg_s.is_finite() {
            return Err(DeviceError::Invalid(tr!("Ongeldige snelheid").to_string()));
        }
        let (prop, plus, minus) = match axis {
            Axis::Ra => ("TELESCOPE_MOTION_WE", "MOTION_EAST", "MOTION_WEST"),
            Axis::Dec => ("TELESCOPE_MOTION_NS", "MOTION_NORTH", "MOTION_SOUTH"),
        };
        self.l.need(prop)?;
        if rate_deg_s == 0.0 {
            return self.l.c()?.send_switches(
                &self.l.device,
                prop,
                &[(plus, false), (minus, false)],
            );
        }
        if let Some(p) = self.l.prop("TELESCOPE_SLEW_RATE") {
            let n = p.members.len();
            let want = rate_deg_s.abs();
            let best = (0..n)
                .min_by(|a, b| {
                    let da = (nominal_rate(*a, n).ln() - want.ln()).abs();
                    let db = (nominal_rate(*b, n).ln() - want.ln()).abs();
                    da.total_cmp(&db)
                })
                .unwrap_or(0);
            if p.selected() != Some(best) {
                let name = p.members[best].name.clone();
                self.l.switch("TELESCOPE_SLEW_RATE", &name)?;
            }
        }
        let (on, off) = if rate_deg_s > 0.0 {
            (plus, minus)
        } else {
            (minus, plus)
        };
        self.l
            .c()?
            .send_switches(&self.l.device, prop, &[(on, true), (off, false)])
    }

    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        if ms == 0 {
            return Ok(());
        }
        let ms = ms as f64;
        match dir {
            GuideDirection::North => self.l.numbers(
                "TELESCOPE_TIMED_GUIDE_NS",
                &[("TIMED_GUIDE_N", ms), ("TIMED_GUIDE_S", 0.0)],
            ),
            GuideDirection::South => self.l.numbers(
                "TELESCOPE_TIMED_GUIDE_NS",
                &[("TIMED_GUIDE_N", 0.0), ("TIMED_GUIDE_S", ms)],
            ),
            GuideDirection::East => self.l.numbers(
                "TELESCOPE_TIMED_GUIDE_WE",
                &[("TIMED_GUIDE_W", 0.0), ("TIMED_GUIDE_E", ms)],
            ),
            GuideDirection::West => self.l.numbers(
                "TELESCOPE_TIMED_GUIDE_WE",
                &[("TIMED_GUIDE_W", ms), ("TIMED_GUIDE_E", 0.0)],
            ),
        }
    }

    fn destination_pier_side(&mut self, _ra_h: f64, _dec_deg: f64) -> Result<PierSide> {
        Ok(PierSide::Unknown)
    }

    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()> {
        if !lat_deg.is_finite() || !lon_deg.is_finite() || lat_deg.abs() > 90.0 {
            return Err(DeviceError::Invalid(tr!("Ongeldige plaats").to_string()));
        }
        // INDI telt de lengte van 0 tot 360 graden naar het oosten
        self.l.numbers(
            "GEOGRAPHIC_COORD",
            &[
                ("LAT", lat_deg),
                ("LONG", lon_deg.rem_euclid(360.0)),
                ("ELEV", elevation_m),
            ],
        )
    }

    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        let p = self.l.need("TIME_UTC")?;
        let offset = p.text("OFFSET").unwrap_or("0").to_string();
        let utc = t.format("%Y-%m-%dT%H:%M:%S").to_string();
        self.l.c()?.send_texts(
            &self.l.device,
            "TIME_UTC",
            &[("UTC", utc.as_str()), ("OFFSET", offset.as_str())],
        )
    }
}

// ───────────────────────────── Camera ─────────────────────────────

pub struct IndiCamera {
    l: Link,
    /// De lopende (of laatste) belichting.
    shot: Option<Shot>,
}

struct Shot {
    e: Exposure,
    start: DateTime<Utc>,
    started: Instant,
    /// Volgnummer van het laatste beeld vóór deze belichting.
    seq_before: u64,
    aborted: bool,
}

indi_device!(IndiCamera, DeviceKind::Camera);

impl IndiCamera {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::Camera),
            shot: None,
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        // beelden ook naar ons sturen, onverpakt
        self.l.c()?.enable_blob(&self.l.device)?;
        if let Some(p) = self.l.prop("CCD_COMPRESSION") {
            if p.on("INDI_ENABLED") == Some(true) && p.has("INDI_DISABLED") {
                self.l.switch("CCD_COMPRESSION", "INDI_DISABLED")?;
            }
        } else if let Some(p) = self.l.prop("CCD_COMPRESSION_MODE") {
            // oudere drivers
            if p.has("CCD_RAW") && p.on("CCD_RAW") != Some(true) {
                self.l.switch("CCD_COMPRESSION_MODE", "CCD_RAW")?;
            }
        }
        Ok(())
    }

    fn cfa(&self) -> (SensorType, (u8, u8)) {
        let Some(p) = self.l.prop("CCD_CFA") else {
            return (SensorType::Mono, (0, 0));
        };
        let ox = p
            .text("CFA_OFFSET_X")
            .and_then(|t| t.trim().parse::<u8>().ok())
            .unwrap_or(0);
        let oy = p
            .text("CFA_OFFSET_Y")
            .and_then(|t| t.trim().parse::<u8>().ok())
            .unwrap_or(0);
        // elk 2×2-patroon met R, G, G, B is RGGB met een verschuiving
        let (px, py) = match p
            .text("CFA_TYPE")
            .unwrap_or("")
            .trim()
            .to_uppercase()
            .as_str()
        {
            "RGGB" => (0, 0),
            "GRBG" => (1, 0),
            "GBRG" => (0, 1),
            "BGGR" => (1, 1),
            "" => return (SensorType::Mono, (0, 0)),
            _ => return (SensorType::Other, (0, 0)),
        };
        (SensorType::Rggb, ((px + ox) % 2, (py + oy) % 2))
    }
}

impl Camera for IndiCamera {
    fn caps(&mut self) -> Result<CameraCaps> {
        let exp = self.l.need("CCD_EXPOSURE")?;
        let info = self.l.prop("CCD_INFO");
        let n = |m: &str| info.as_ref().and_then(|p| p.number(m)).unwrap_or(0.0);
        let (sensor, bayer_offset) = self.cfa();
        let gain = if let Some(m) = self
            .l
            .prop("CCD_GAIN")
            .and_then(|p| p.member("GAIN").cloned())
        {
            GainMode::Range {
                min: m.min.max(i32::MIN as f64) as i32,
                max: m.max.min(i32::MAX as f64) as i32,
            }
        } else if let Some(p) = self.l.prop("CCD_ISO") {
            GainMode::List(
                p.members
                    .iter()
                    .map(|m| {
                        let l = if m.label.is_empty() {
                            &m.name
                        } else {
                            &m.label
                        };
                        if l.chars().all(|c| c.is_ascii_digit()) {
                            format!("ISO {l}")
                        } else {
                            l.clone()
                        }
                    })
                    .collect(),
            )
        } else {
            GainMode::None
        };
        let px = n("CCD_PIXEL_SIZE_X");
        let py = n("CCD_PIXEL_SIZE_Y");
        let p0 = n("CCD_PIXEL_SIZE");
        let bits = n("CCD_BITSPERPIXEL").clamp(8.0, 16.0) as u32;
        let e = exp.member("CCD_EXPOSURE_VALUE");
        Ok(CameraCaps {
            width: n("CCD_MAX_X") as u32,
            height: n("CCD_MAX_Y") as u32,
            pixel_um: (
                if px > 0.0 { px } else { p0 },
                if py > 0.0 { py } else { p0 },
            ),
            sensor,
            bayer_offset,
            max_bin: self
                .l
                .prop("CCD_BINNING")
                .and_then(|p| p.member("HOR_BIN").map(|m| m.max))
                .filter(|m| m.is_finite())
                .map_or(1, |m| m.clamp(1.0, 8.0) as u8),
            exposure_min_s: e.map_or(0.001, |m| m.min.max(0.0)),
            exposure_max_s: e.map_or(3600.0, |m| if m.max.is_finite() { m.max } else { 3600.0 }),
            gain,
            offset_range: self
                .l
                .prop("CCD_OFFSET")
                .and_then(|p| p.member("OFFSET").map(|m| (m.min as i32, m.max as i32))),
            can_abort: self.l.prop("CCD_ABORT_EXPOSURE").is_some(),
            can_stop: false,
            can_cool: self.l.prop("CCD_COOLER").is_some(),
            has_shutter: true,
            max_adu: (1u32 << bits) - 1,
            sensor_name: self.l.device.clone(),
        })
    }

    fn status(&mut self) -> Result<CameraStatus> {
        let exp = self.l.need("CCD_EXPOSURE")?;
        let seq = self.l.c()?.blob_seq(&self.l.device);
        let (state, progress, ready) = match &self.shot {
            Some(s) if s.aborted => (CameraState::Idle, None, false),
            Some(s) if seq > s.seq_before => (CameraState::Idle, None, true),
            Some(_) if exp.state == PropState::Alert => (CameraState::Error, None, false),
            Some(s) if exp.state == PropState::Busy => {
                let left = exp.number("CCD_EXPOSURE_VALUE").unwrap_or(0.0);
                let p = (1.0 - left / s.e.seconds.max(1e-6)).clamp(0.0, 1.0);
                (CameraState::Exposing, Some(p), false)
            }
            // de driver is klaar met belichten, het beeld is onderweg
            Some(s) if s.started.elapsed().as_secs_f64() > s.e.seconds + 120.0 => {
                (CameraState::Error, None, false)
            }
            Some(_) => (CameraState::Download, None, false),
            None => (CameraState::Idle, None, false),
        };
        Ok(CameraStatus {
            state,
            progress,
            image_ready: ready,
            temperature_c: self.l.number("CCD_TEMPERATURE", "CCD_TEMPERATURE_VALUE"),
            cooler_on: self.l.on("CCD_COOLER", "COOLER_ON"),
            cooler_power_pct: self.l.number("CCD_COOLER_POWER", "CCD_COOLER_VALUE"),
            gain: self
                .l
                .number("CCD_GAIN", "GAIN")
                .map(|g| g as i32)
                .or_else(|| {
                    self.l
                        .prop("CCD_ISO")
                        .and_then(|p| p.selected())
                        .map(|i| i as i32)
                }),
            offset: self.l.number("CCD_OFFSET", "OFFSET").map(|g| g as i32),
            battery_pct: None,
        })
    }

    fn start_exposure(&mut self, e: &Exposure) -> Result<()> {
        let exp = self.l.need("CCD_EXPOSURE")?;
        if exp.state == PropState::Busy && self.shot.as_ref().is_some_and(|s| !s.aborted) {
            return Err(DeviceError::Invalid(
                tr!("De camera is nog bezig met een opname").to_string(),
            ));
        }
        let short = Duration::from_secs(5);
        if let Some(p) = self.l.prop("CCD_BINNING") {
            let b = e.bin.max(1) as f64;
            if p.number("HOR_BIN") != Some(b) || p.number("VER_BIN") != Some(b) {
                self.l
                    .numbers("CCD_BINNING", &[("HOR_BIN", b), ("VER_BIN", b)])?;
                self.l.settle("CCD_BINNING", short)?;
            }
        } else if e.bin > 1 {
            return Err(unsupported("binning"));
        }
        if let Some(p) = self.l.prop("CCD_FRAME") {
            let info = self.l.prop("CCD_INFO");
            let full = (
                0.0,
                0.0,
                info.as_ref()
                    .and_then(|i| i.number("CCD_MAX_X"))
                    .unwrap_or(0.0),
                info.as_ref()
                    .and_then(|i| i.number("CCD_MAX_Y"))
                    .unwrap_or(0.0),
            );
            let want = match e.subframe {
                Some((x, y, w, h)) => (x as f64, y as f64, w as f64, h as f64),
                None => full,
            };
            let have = (
                p.number("X").unwrap_or(-1.0),
                p.number("Y").unwrap_or(-1.0),
                p.number("WIDTH").unwrap_or(-1.0),
                p.number("HEIGHT").unwrap_or(-1.0),
            );
            if want.2 > 0.0 && want.3 > 0.0 && want != have {
                self.l.numbers(
                    "CCD_FRAME",
                    &[
                        ("X", want.0),
                        ("Y", want.1),
                        ("WIDTH", want.2),
                        ("HEIGHT", want.3),
                    ],
                )?;
                self.l.settle("CCD_FRAME", short)?;
            }
        }
        if let Some(p) = self.l.prop("CCD_FRAME_TYPE") {
            let m = if e.light { "FRAME_LIGHT" } else { "FRAME_DARK" };
            if p.has(m) && p.on(m) != Some(true) {
                self.l.switch("CCD_FRAME_TYPE", m)?;
                self.l.settle("CCD_FRAME_TYPE", short)?;
            }
        }
        if let Some(g) = e.gain {
            if self.l.prop("CCD_GAIN").is_some() {
                if self.l.number("CCD_GAIN", "GAIN") != Some(g as f64) {
                    self.l.numbers("CCD_GAIN", &[("GAIN", g as f64)])?;
                    self.l.settle("CCD_GAIN", short)?;
                }
            } else if let Some(p) = self.l.prop("CCD_ISO") {
                let m = p.members.get(g.max(0) as usize).ok_or_else(|| {
                    DeviceError::Invalid(tr!("Deze ISO-stand bestaat niet").to_string())
                })?;
                if p.selected() != Some(g.max(0) as usize) {
                    let name = m.name.clone();
                    self.l.switch("CCD_ISO", &name)?;
                    self.l.settle("CCD_ISO", short)?;
                }
            }
        }
        if let Some(o) = e.offset {
            if self.l.prop("CCD_OFFSET").is_some()
                && self.l.number("CCD_OFFSET", "OFFSET") != Some(o as f64)
            {
                self.l.numbers("CCD_OFFSET", &[("OFFSET", o as f64)])?;
                self.l.settle("CCD_OFFSET", short)?;
            }
        }
        let seq_before = self.l.c()?.blob_seq(&self.l.device);
        self.shot = Some(Shot {
            e: e.clone(),
            start: Utc::now(),
            started: Instant::now(),
            seq_before,
            aborted: false,
        });
        self.l
            .numbers("CCD_EXPOSURE", &[("CCD_EXPOSURE_VALUE", e.seconds)])
    }

    fn abort_exposure(&mut self) -> Result<()> {
        if let Some(s) = &mut self.shot {
            s.aborted = true;
        }
        self.l.switch("CCD_ABORT_EXPOSURE", "ABORT")
    }

    fn stop_exposure(&mut self) -> Result<()> {
        Err(unsupported(tr!("eerder stoppen met beeld").as_ref()))
    }

    fn download(&mut self) -> Result<Frame> {
        let c = self.l.c()?.clone();
        let shot = self.shot.take().ok_or_else(|| {
            DeviceError::Invalid(tr!("Er is geen opname om op te halen").to_string())
        })?;
        let blob = c
            .blob(&self.l.device)
            .filter(|b| b.seq > shot.seq_before)
            .ok_or_else(|| DeviceError::Invalid(tr!("Het beeld is nog niet binnen").to_string()))?;
        let fmt = blob.format.trim().to_lowercase();
        if !(fmt == ".fits" || fmt == ".fit" || fmt == ".fts") {
            c.drop_blob(&self.l.device, blob.seq);
            return Err(DeviceError::NotSupported(
                tr!(
                    "De INDI-driver stuurt \"{f}\" in plaats van FITS. Zet in de driver het formaat op FITS en de compressie uit.",
                    f = blob.format.clone()
                )
                .to_string(),
            ));
        }
        let img = decode_fits(&blob.bytes).map_err(DeviceError::Io);
        c.drop_blob(&self.l.device, blob.seq);
        let img = img?;
        let (sensor, bayer_offset) = if img.channels == 3 {
            (SensorType::Color, (0, 0))
        } else {
            self.cfa()
        };
        let info = self.l.prop("CCD_INFO");
        let n = |m: &str| info.as_ref().and_then(|p| p.number(m)).unwrap_or(0.0);
        let p0 = n("CCD_PIXEL_SIZE");
        let pick = |v: f64| if v > 0.0 { v } else { p0 };
        // het patroon verschuift mee met een deelbeeld op een oneven pixel
        let bayer_offset = match shot.e.subframe {
            Some((x, y, _, _)) if sensor == SensorType::Rggb => (
                (bayer_offset.0 + (x % 2) as u8) % 2,
                (bayer_offset.1 + (y % 2) as u8) % 2,
            ),
            _ => bayer_offset,
        };
        Ok(Frame {
            width: img.width,
            height: img.height,
            channels: img.channels,
            data: img.data,
            sensor,
            bayer_offset,
            exposure_s: shot.e.seconds,
            start: shot.start,
            light: shot.e.light,
            bin: shot.e.bin.max(1),
            gain: shot.e.gain,
            offset: shot.e.offset,
            temperature_c: self.l.number("CCD_TEMPERATURE", "CCD_TEMPERATURE_VALUE"),
            pixel_um: (pick(n("CCD_PIXEL_SIZE_X")), pick(n("CCD_PIXEL_SIZE_Y"))),
            camera_name: self.l.device.clone(),
            raw_file: None,
        })
    }

    fn set_cooler(&mut self, on: bool, target_c: Option<f64>) -> Result<()> {
        if on {
            if let Some(t) = target_c {
                // de temperatuur zetten schakelt bij INDI de koeling in
                return self
                    .l
                    .numbers("CCD_TEMPERATURE", &[("CCD_TEMPERATURE_VALUE", t)]);
            }
        }
        self.l
            .switch("CCD_COOLER", if on { "COOLER_ON" } else { "COOLER_OFF" })
    }
}

/// Een FITS-beeld uit het geheugen, als 16-bit.
pub struct FitsImage {
    pub width: u32,
    pub height: u32,
    pub channels: u8,
    pub data: Vec<u16>,
}

/// Lees het eerste beeld van een FITS-bestand (BITPIX 8, 16, 32 of −32, twee of drie assen).
pub fn decode_fits(bytes: &[u8]) -> std::result::Result<FitsImage, String> {
    let bad = |m: &str| tr!("Onleesbaar FITS-beeld van de INDI-driver: {m}", m = m).to_string();
    let (mut bitpix, mut naxis, mut bzero, mut bscale) = (0i64, 0i64, 0.0f64, 1.0f64);
    let mut dims = [1i64; 3];
    let mut pos = 0;
    let mut end = false;
    while !end {
        let block = bytes.get(pos..pos + 2880).ok_or_else(|| bad("header"))?;
        for card in block.chunks(80) {
            let key = std::str::from_utf8(&card[..8]).unwrap_or("").trim();
            if key == "END" {
                end = true;
                break;
            }
            if card.get(8) != Some(&b'=') {
                continue;
            }
            let val = String::from_utf8_lossy(&card[10..]);
            let val = val.split('/').next().unwrap_or("").trim();
            let num = val.parse::<f64>().ok();
            match (key, num) {
                ("BITPIX", Some(v)) => bitpix = v as i64,
                ("NAXIS", Some(v)) => naxis = v as i64,
                ("NAXIS1", Some(v)) => dims[0] = v as i64,
                ("NAXIS2", Some(v)) => dims[1] = v as i64,
                ("NAXIS3", Some(v)) => dims[2] = v as i64,
                ("BZERO", Some(v)) => bzero = v,
                ("BSCALE", Some(v)) => bscale = v,
                _ => {}
            }
        }
        pos += 2880;
    }
    if !(2..=3).contains(&naxis) || dims.iter().any(|d| *d < 1) {
        return Err(bad("assen"));
    }
    let channels = if naxis == 3 { dims[2] } else { 1 };
    if channels != 1 && channels != 3 {
        return Err(bad("aantal vlakken"));
    }
    let n = (dims[0] * dims[1] * channels) as usize;
    let bps = (bitpix.unsigned_abs() / 8) as usize;
    let raw = bytes
        .get(pos..pos + n * bps)
        .ok_or_else(|| bad("te weinig pixels"))?;
    let conv = |v: f64| (v * bscale + bzero).round().clamp(0.0, 65535.0) as u16;
    let data: Vec<u16> = match bitpix {
        8 => raw.iter().map(|b| conv(*b as f64 * 257.0)).collect(),
        16 if bscale == 1.0 && bzero == 32768.0 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| (i16::from_be_bytes(*c) as i32 + 32768) as u16)
            .collect(),
        16 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| conv(i16::from_be_bytes(*c) as f64))
            .collect(),
        32 => raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| conv(i32::from_be_bytes(*c) as f64))
            .collect(),
        -32 => raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| conv(f32::from_be_bytes(*c) as f64))
            .collect(),
        _ => return Err(bad("BITPIX")),
    };
    Ok(FitsImage {
        width: dims[0] as u32,
        height: dims[1] as u32,
        channels: channels as u8,
        data,
    })
}

// ───────────────────────────── Focuser ─────────────────────────────

pub struct IndiFocuser {
    l: Link,
}

indi_device!(IndiFocuser, DeviceKind::Focuser);

impl IndiFocuser {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::Focuser),
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Focuser for IndiFocuser {
    fn caps(&mut self) -> Result<FocuserCaps> {
        self.l.c()?;
        let abs = self
            .l
            .prop("ABS_FOCUS_POSITION")
            .and_then(|p| p.member("FOCUS_ABSOLUTE_POSITION").cloned());
        let max = self
            .l
            .number("FOCUS_MAX", "FOCUS_MAX_VALUE")
            .or(abs.as_ref().map(|m| m.max))
            .filter(|m| m.is_finite())
            .unwrap_or(0.0) as i32;
        let rel = self
            .l
            .prop("REL_FOCUS_POSITION")
            .and_then(|p| p.member("FOCUS_RELATIVE_POSITION").map(|m| m.max))
            .filter(|m| m.is_finite())
            .map_or(max, |m| m as i32);
        Ok(FocuserCaps {
            absolute: abs.is_some(),
            max_step: max,
            max_increment: rel,
            step_size_um: None,
            temp_comp_available: false,
        })
    }

    fn status(&mut self) -> Result<FocuserStatus> {
        self.l.c()?;
        Ok(FocuserStatus {
            position: self
                .l
                .number("ABS_FOCUS_POSITION", "FOCUS_ABSOLUTE_POSITION")
                .unwrap_or(0.0)
                .round() as i32,
            moving: self.l.active("ABS_FOCUS_POSITION") || self.l.active("REL_FOCUS_POSITION"),
            temperature_c: self.l.number("FOCUS_TEMPERATURE", "TEMPERATURE"),
            temp_comp: false,
        })
    }

    fn move_to(&mut self, position: i32) -> Result<()> {
        if self.l.prop("ABS_FOCUS_POSITION").is_some() {
            return self.l.numbers(
                "ABS_FOCUS_POSITION",
                &[("FOCUS_ABSOLUTE_POSITION", position as f64)],
            );
        }
        // relatieve focuser: richting kiezen en het aantal stappen sturen
        self.l.switch(
            "FOCUS_MOTION",
            if position < 0 {
                "FOCUS_INWARD"
            } else {
                "FOCUS_OUTWARD"
            },
        )?;
        self.l.settle("FOCUS_MOTION", Duration::from_secs(5))?;
        self.l.numbers(
            "REL_FOCUS_POSITION",
            &[("FOCUS_RELATIVE_POSITION", position.unsigned_abs() as f64)],
        )
    }

    fn halt(&mut self) -> Result<()> {
        self.l.sent.borrow_mut().clear();
        self.l.switch("FOCUS_ABORT_MOTION", "ABORT")
    }

    fn set_temp_comp(&mut self, _on: bool) -> Result<()> {
        Err(unsupported(tr!("temperatuurcompensatie").as_ref()))
    }
}

// ───────────────────────────── Filterwiel ─────────────────────────────

pub struct IndiFilterWheel {
    l: Link,
}

indi_device!(IndiFilterWheel, DeviceKind::FilterWheel);

impl IndiFilterWheel {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::FilterWheel),
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        Ok(())
    }
}

impl FilterWheel for IndiFilterWheel {
    fn status(&mut self) -> Result<FilterWheelStatus> {
        let slot = self.l.need("FILTER_SLOT")?;
        let m = slot.member("FILTER_SLOT_VALUE");
        let mut names: Vec<String> = self
            .l
            .prop("FILTER_NAME")
            .map(|p| {
                p.members
                    .iter()
                    .map(|m| match &m.value {
                        super::Value::Text(t) => t.clone(),
                        _ => String::new(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if names.is_empty() {
            let n = m.map(|m| m.max).filter(|x| x.is_finite()).unwrap_or(0.0) as usize;
            names = (1..=n).map(|i| format!("Filter {i}")).collect();
        }
        let pos = slot.number("FILTER_SLOT_VALUE").unwrap_or(1.0).round() as usize;
        Ok(FilterWheelStatus {
            focus_offsets: vec![0; names.len()],
            names,
            position: if self.l.active("FILTER_SLOT") {
                None
            } else {
                Some(pos.saturating_sub(1))
            },
        })
    }

    fn set_position(&mut self, position: usize) -> Result<()> {
        self.l.numbers(
            "FILTER_SLOT",
            &[("FILTER_SLOT_VALUE", (position + 1) as f64)],
        )
    }
}

// ───────────────────────────── Rotator ─────────────────────────────

pub struct IndiRotator {
    l: Link,
}

indi_device!(IndiRotator, DeviceKind::Rotator);

impl IndiRotator {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::Rotator),
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Rotator for IndiRotator {
    fn status(&mut self) -> Result<RotatorStatus> {
        let p = self.l.need("ABS_ROTATOR_ANGLE")?;
        Ok(RotatorStatus {
            position_deg: p.number("ANGLE").unwrap_or(0.0).rem_euclid(360.0),
            mechanical_deg: None,
            moving: self.l.active("ABS_ROTATOR_ANGLE"),
            reverse: self.l.on("ROTATOR_REVERSE", "INDI_ENABLED") == Some(true),
        })
    }

    fn move_to(&mut self, position_deg: f64) -> Result<()> {
        if !position_deg.is_finite() {
            return Err(DeviceError::Invalid(tr!("Ongeldige hoek").to_string()));
        }
        self.l.numbers(
            "ABS_ROTATOR_ANGLE",
            &[("ANGLE", position_deg.rem_euclid(360.0))],
        )
    }

    fn halt(&mut self) -> Result<()> {
        self.l.sent.borrow_mut().clear();
        self.l.switch("ROTATOR_ABORT_MOTION", "ABORT")
    }

    fn sync(&mut self, position_deg: f64) -> Result<()> {
        if !position_deg.is_finite() {
            return Err(DeviceError::Invalid(tr!("Ongeldige hoek").to_string()));
        }
        self.l.numbers(
            "SYNC_ROTATOR_ANGLE",
            &[("ANGLE", position_deg.rem_euclid(360.0))],
        )
    }
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

pub struct IndiFlatPanel {
    l: Link,
}

indi_device!(IndiFlatPanel, DeviceKind::FlatPanel);

impl IndiFlatPanel {
    pub fn new(host: &str, port: u16, device: &str) -> Self {
        Self {
            l: Link::new(host, port, device, DeviceKind::FlatPanel),
        }
    }

    fn after_connect(&mut self) -> Result<()> {
        Ok(())
    }
}

impl FlatPanel for IndiFlatPanel {
    fn status(&mut self) -> Result<FlatPanelStatus> {
        self.l.c()?;
        let light = match self.l.prop("FLAT_LIGHT_CONTROL") {
            None => LightState::NotPresent,
            Some(p) if p.state == PropState::Alert => LightState::Error,
            Some(p) if p.on("FLAT_LIGHT_ON") == Some(true) => {
                if p.state == PropState::Busy {
                    LightState::NotReady
                } else {
                    LightState::Ready
                }
            }
            Some(_) => LightState::Off,
        };
        let level = self
            .l
            .prop("FLAT_LIGHT_INTENSITY")
            .and_then(|p| p.member("FLAT_LIGHT_INTENSITY_VALUE").cloned());
        let cover = match self.l.prop("CAP_PARK") {
            None => CoverState::NotPresent,
            Some(_) if self.l.active("CAP_PARK") => CoverState::Moving,
            Some(p) if p.state == PropState::Alert => CoverState::Error,
            Some(p) if p.on("PARK") == Some(true) => CoverState::Closed,
            Some(p) if p.on("UNPARK") == Some(true) => CoverState::Open,
            Some(_) => CoverState::Unknown,
        };
        let value = level
            .as_ref()
            .and_then(|m| match m.value {
                super::Value::Number(v) => Some(v.round() as i32),
                _ => None,
            })
            .unwrap_or(0);
        Ok(FlatPanelStatus {
            light,
            brightness: if matches!(light, LightState::Ready | LightState::NotReady) {
                value
            } else {
                0
            },
            max_brightness: level
                .map(|m| m.max)
                .filter(|m| m.is_finite())
                .map_or(255, |m| m as i32),
            cover,
        })
    }

    fn set_light(&mut self, brightness: Option<i32>) -> Result<()> {
        match brightness {
            Some(b) => {
                if self.l.prop("FLAT_LIGHT_INTENSITY").is_some() {
                    self.l.numbers(
                        "FLAT_LIGHT_INTENSITY",
                        &[("FLAT_LIGHT_INTENSITY_VALUE", b as f64)],
                    )?;
                    self.l
                        .settle("FLAT_LIGHT_INTENSITY", Duration::from_secs(5))?;
                }
                self.l.switch("FLAT_LIGHT_CONTROL", "FLAT_LIGHT_ON")
            }
            None => self.l.switch("FLAT_LIGHT_CONTROL", "FLAT_LIGHT_OFF"),
        }
    }

    fn set_cover(&mut self, open: bool) -> Result<()> {
        // geparkeerd = de kap zit erop
        self.l
            .switch("CAP_PARK", if open { "UNPARK" } else { "PARK" })
    }

    fn halt_cover(&mut self) -> Result<()> {
        Err(unsupported(tr!("klep stoppen").as_ref()))
    }
}
