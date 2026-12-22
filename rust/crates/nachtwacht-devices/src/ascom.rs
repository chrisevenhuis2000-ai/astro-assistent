//! ASCOM-drivers op Windows: de klassieke COM-drivers die het ASCOM Platform registreert.
//!
//! Dit is de tweeling van [`crate::alpaca`]: dezelfde ASCOM-eigenschappen en -methoden, dezelfde
//! verdraagzaamheid voor ontbrekende eigenschappen en dezelfde foutvertaling, maar via COM
//! (late binding over `IDispatch`) in plaats van HTTP. Geschreven vanaf de openbare
//! interfacebeschrijving (ITelescopeV3, ICameraV3, IFocuserV3, IFilterWheelV2) en de
//! Win32-documentatie van COM/OLE Automation.
//!
//! Opbouw:
//! - `com` (alleen Windows) is de enige plek met `unsafe`: COM starten, objecten maken,
//!   `IDispatch::Invoke`, VARIANT/BSTR/SAFEARRAY en het register. Naar buiten geeft het een
//!   veilig `Object` dat `Dispatch` implementeert.
//! - Dit bestand bevat alles wat platformonafhankelijk is: `Value`, de foutvertaling, de
//!   omrekening van OLE-datums, de pixelvolgorde en de eigen COM-thread per apparaat
//!   (`Worker`). De apparaatlogica in `devices` praat alleen met `Dispatch`, zodat hij ook
//!   op Linux gebouwd en (met een nep-driver) getest wordt.
//!
//! **Threads.** Een COM-object hoort bij de thread (het STA-appartement) die hem maakte, maar de
//! apparaatbeheerder verhuist elk apparaat naar een eigen werkthread. Daarom heeft elk
//! `Ascom*`-apparaat een eigen thread die `CoInitializeEx(COINIT_APARTMENTTHREADED)` aanroept,
//! bij `connect()` het driverobject maakt, Windows-berichten verwerkt zolang hij niets te doen
//! heeft (een STA moet dat; drivers die als los programma draaien, zoals iOptron Commander,
//! bellen terug via die berichtenlus) en opdrachten uitvoert die over een kanaal binnenkomen.
//! De openbare structs houden alleen dat kanaal vast en zijn dus `Send`. Bij `disconnect()`
//! wordt het object losgelaten; bij het weggooien van het apparaat stopt de thread en roept hij
//! `CoUninitialize` aan.
//!
//! **Lange opdrachten.** `Park` en `FindHome` keren in COM-drivers vaak pas terug als de
//! montering er is. Ze lopen daarom op de achtergrond: `park()` keert direct terug. Zolang zo'n
//! opdracht loopt, is de COM-thread bezet; `status()` antwoordt dan met de laatst gelezen
//! waarden en `slewing = true` (de montering beweegt immers), zonder de driver te vragen. Een fout
//! van de achtergrondopdracht komt bij de volgende `status()`, net als bij Alpaca. Elke andere
//! aanroep wacht hooguit een vaste tijd en geeft dan [`DeviceError::Timeout`]; een opdracht die
//! pas na die tijd aan de beurt zou komen, wordt overgeslagen (een verouderde `slew_to` mag niet
//! alsnog uitgevoerd worden). Alleen `abort_slew` wordt altijd nog uitgevoerd.

use crate::*;
use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use nachtwacht_i18n::tr;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod com;
mod devices;

pub use devices::{
    AscomCamera, AscomFilterWheel, AscomFlatPanel, AscomFocuser, AscomMount, AscomRotator,
};

/// Gewone aanroep (eigenschap lezen of zetten, korte opdracht).
const QUICK: Duration = Duration::from_secs(15);
/// Verbinden, ontparkeren, filter wisselen: mag even duren.
const SLOW: Duration = Duration::from_secs(120);
/// Beeld ophalen (20 MP door een los driverprogramma heen).
const IMAGE: Duration = Duration::from_secs(300);

// ───────────────────────────── Openbaar ─────────────────────────────

/// Kunnen ASCOM-drivers hier gebruikt worden (alleen op Windows).
pub fn available() -> bool {
    cfg!(windows)
}

/// Een driver zoals het ASCOM Platform hem kent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AscomDriverEntry {
    /// Bv. `ASCOM.Simulator.Telescope`; dit geef je aan `AscomMount::new`.
    pub progid: String,
    /// Naam zoals de driver hem in het ASCOM-profiel zet.
    pub name: String,
}

/// Naam van de soort in het ASCOM-profiel (`<soort> Drivers`).
fn profile_kind(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mount => "Telescope",
        DeviceKind::Camera => "Camera",
        DeviceKind::Focuser => "Focuser",
        DeviceKind::FilterWheel => "FilterWheel",
        DeviceKind::Rotator => "Rotator",
        DeviceKind::FlatPanel => "CoverCalibrator",
    }
}

/// De geregistreerde drivers van deze soort, gesorteerd op naam. Leeg buiten Windows of als het
/// ASCOM Platform niet geïnstalleerd is.
pub fn list_drivers(kind: DeviceKind) -> Vec<AscomDriverEntry> {
    #[cfg(windows)]
    {
        merge_entries(com::registered_drivers(profile_kind(kind)))
    }
    #[cfg(not(windows))]
    {
        let _ = profile_kind(kind);
        Vec::new()
    }
}

/// Versie van het geïnstalleerde ASCOM Platform (bv. "7.0"), of `None` als het er niet is.
pub fn platform_version() -> Option<String> {
    #[cfg(windows)]
    {
        com::platform_version()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Open het instellingenvenster van de driver zelf (`SetupDialog`).
///
/// Blokkeert tot de gebruiker het venster sluit: roep dit aan vanuit een werkthread, nooit
/// vanuit de UI-thread. Het venster draait op een eigen COM-thread met een eigen driverobject.
/// Sommige drivers weigeren dit terwijl ze verbonden zijn.
pub fn setup_dialog(progid: &str) -> Result<()> {
    let progid = progid.to_string();
    let job = std::thread::Builder::new()
        .name("ascom-setup".into())
        .spawn(move || -> Result<()> {
            #[cfg(windows)]
            {
                let _apartment = com::Apartment::enter()?;
                let obj = com::Object::create(&progid)?;
                obj.call("SetupDialog", &[]).map(|_| ())
            }
            #[cfg(not(windows))]
            {
                let _ = progid;
                Err(not_available())
            }
        })
        .map_err(|e| DeviceError::Io(e.to_string()))?;
    job.join().unwrap_or_else(|_| {
        Err(DeviceError::Io(
            tr!("De ASCOM-driver liep vast").to_string(),
        ))
    })
}

#[cfg_attr(windows, allow(dead_code))]
fn not_available() -> DeviceError {
    DeviceError::NotSupported(
        tr!("ASCOM-drivers werken alleen op Windows. Gebruik op dit systeem een Alpaca-apparaat.")
            .to_string(),
    )
}

/// Zet dubbele ProgID's (32- en 64-bitsweergave van het register) samen en sorteer op naam.
#[cfg_attr(not(windows), allow(dead_code))]
fn merge_entries(list: Vec<AscomDriverEntry>) -> Vec<AscomDriverEntry> {
    let mut out: Vec<AscomDriverEntry> = Vec::new();
    for mut e in list {
        if e.progid.trim().is_empty() {
            continue;
        }
        if e.name.trim().is_empty() {
            e.name = e.progid.clone();
        }
        if !out.iter().any(|o| o.progid.eq_ignore_ascii_case(&e.progid)) {
            out.push(e);
        }
    }
    out.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.progid.cmp(&b.progid))
    });
    out
}

// ───────────────────────────── Fouten ─────────────────────────────

/// Vertaal een HRESULT (of de `scode` uit EXCEPINFO) naar onze foutsoorten. ASCOM-fouten zijn
/// `0x80040400 + n` en volgen dezelfde tabel als Alpaca (foutnummer `0x400 + n`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn map_hresult(code: i32, description: &str, member: &str) -> DeviceError {
    let u = code as u32;
    let desc = description.trim();
    let m = if desc.is_empty() {
        tr!(
            "ASCOM-fout {code} bij {member}",
            code = format!("0x{u:08X}"),
            member = member
        )
    } else {
        desc.to_string()
    };
    match u {
        0x8004_0400..=0x8004_0FFF => crate::alpaca::map_error((u - 0x8004_0000) as i64, &m),
        // DISP_E_MEMBERNOTFOUND, DISP_E_UNKNOWNNAME, E_NOTIMPL
        0x8002_0003 | 0x8002_0006 | 0x8000_4001 => DeviceError::NotSupported(if desc.is_empty() {
            tr!("De driver kent {member} niet", member = member)
        } else {
            m
        }),
        // E_INVALIDARG, DISP_E_TYPEMISMATCH, DISP_E_OVERFLOW, DISP_E_BADPARAMCOUNT,
        // .NET ArgumentOutOfRange en InvalidOperation
        0x8007_0057 | 0x8002_0005 | 0x8002_000A | 0x8002_000E | 0x8013_1502 | 0x8013_1509 => {
            DeviceError::Invalid(m)
        }
        // RPC_E_CALL_REJECTED, RPC_E_SERVERCALL_RETRYLATER: het driverprogramma is bezig
        0x8001_0001 | 0x8001_010A => DeviceError::Timeout(tr!(
            "Het driverprogramma is bezig en neemt {member} nu niet aan",
            member = member
        )),
        // RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE, RPC_E_DISCONNECTED,
        // RPC_S_SERVER_UNAVAILABLE, CO_E_SERVER_EXEC_FAILURE
        0x8001_0007 | 0x8001_0012 | 0x8001_0108 | 0x8007_06BA | 0x8008_0005 => {
            DeviceError::Io(tr!(
                "Het driverprogramma reageert niet meer of is afgesloten ({m})",
                m = m
            ))
        }
        _ => DeviceError::Driver { code, message: m },
    }
}

/// Fout bij het aanmaken van het driverobject.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn create_error(progid: &str, code: i32) -> DeviceError {
    match code as u32 {
        // REGDB_E_CLASSNOTREG, CO_E_CLASSSTRING
        0x8004_0154 | 0x8004_01F3 => DeviceError::NotSupported(tr!(
            "De ASCOM-driver {progid} is niet te laden. Waarschijnlijk is hij niet (meer) \
             geïnstalleerd, of het is een 32-bits driver die een 64-bits programma zoals \
             Nightgazer niet kan laden. Installeer de driver opnieuw, of gebruik hem via ASCOM \
             Remote of als Alpaca-apparaat.",
            progid = progid
        )),
        u => DeviceError::Io(tr!(
            "Kan de ASCOM-driver {progid} niet starten (fout {code})",
            progid = progid,
            code = format!("0x{u:08X}")
        )),
    }
}

fn wrong_type(what: &str) -> DeviceError {
    DeviceError::Invalid(tr!(
        "Onverwacht antwoord van de ASCOM-driver ({what})",
        what = what
    ))
}

fn not_connected(progid: &str) -> DeviceError {
    DeviceError::NotConnected(tr!(
        "Niet verbonden met de ASCOM-driver {progid}",
        progid = progid
    ))
}

/// Ontbrekende of niet-ondersteunde eigenschap wordt `None`; een weggevallen driver blijft een
/// fout (zelfde regel als bij Alpaca).
fn opt<T>(r: Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e @ (DeviceError::Io(_) | DeviceError::Timeout(_) | DeviceError::NotConnected(_))) => {
            Err(e)
        }
        Err(_) => Ok(None),
    }
}

// ───────────────────────────── Datums ─────────────────────────────

const MS_PER_DAY: f64 = 86_400_000.0;

/// 1899-12-30 00:00 UTC, dag 0 van een OLE-datum, in ms sinds 1970.
fn ole_epoch_ms() -> i64 {
    Utc.with_ymd_and_hms(1899, 12, 30, 0, 0, 0)
        .single()
        .map(|t| t.timestamp_millis())
        .unwrap_or(-2_209_161_600_000)
}

/// OLE-datum (dagen sinds 1899-12-30; bij negatieve datums telt het deel achter de komma
/// vooruit vanaf middernacht) naar een tijdstip.
pub(crate) fn ole_to_utc(d: f64) -> Option<DateTime<Utc>> {
    if !d.is_finite() || d.abs() > 3_000_000.0 {
        return None;
    }
    let day = d.trunc();
    let frac = (d - day).abs();
    let ms = (day * MS_PER_DAY + frac * MS_PER_DAY).round() as i64;
    DateTime::from_timestamp_millis(ole_epoch_ms() + ms)
}

/// Tijdstip naar OLE-datum (op de milliseconde).
pub(crate) fn utc_to_ole(t: DateTime<Utc>) -> f64 {
    let ms = t.timestamp_millis() - ole_epoch_ms();
    let day = ms.div_euclid(86_400_000);
    let time = ms.rem_euclid(86_400_000) as f64 / MS_PER_DAY;
    if day < 0 {
        day as f64 - time
    } else {
        day as f64 + time
    }
}

/// Tijd als tekst in ISO 8601 (zoals `LastExposureStartTime`), met of zonder `Z`.
fn parse_time(s: &str) -> Option<DateTime<Utc>> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .ok()
        .map(|t| t.and_utc())
}

// ───────────────────────────── Pixels ─────────────────────────────

/// (breedte, hoogte, vlakken, pixels rij voor rij en vlak na vlak)
pub(crate) type Pixels = (usize, usize, usize, Vec<u16>);

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn clamp16(v: i64) -> u16 {
    v.clamp(0, 65_535) as u16
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn clamp16f(v: f64) -> u16 {
    if v.is_nan() {
        0
    } else {
        v.round().clamp(0.0, 65_535.0) as u16
    }
}

/// Plaats van element `[x][y][p]` in het geheugen van een SAFEARRAY met afmetingen
/// `[w][h][planes]`. Een SAFEARRAY is kolomgeoriënteerd (Fortran-volgorde): de eerste index
/// loopt het snelst. Alpaca verstuurt dezelfde `[x][y]`-array juist met de láátste index het
/// snelst (zie `alpaca::reorder`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn safearray_index(w: usize, h: usize, x: usize, y: usize, p: usize) -> usize {
    x + w * (y + h * p)
}

/// Pixels uit SAFEARRAY-volgorde naar rij voor rij, vlak na vlak (`Frame::data`). `at(i)` geeft
/// het i-de element in het geheugen. Omdat x het snelst loopt, is dat in de praktijk dezelfde
/// volgorde; de functie maakt de indexering expliciet en loopt het geheugen in één keer door.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn from_safearray(
    w: usize,
    h: usize,
    planes: usize,
    at: impl Fn(usize) -> u16,
) -> Vec<u16> {
    let mut out = Vec::with_capacity(w * h * planes);
    for p in 0..planes {
        for y in 0..h {
            for x in 0..w {
                out.push(at(safearray_index(w, h, x, y, p)));
            }
        }
    }
    out
}

/// Een driver die het beeld als `[y][x]` teruggeeft in plaats van `[x][y]`: herken dat aan de
/// verwisselde afmetingen en draai het terug.
pub(crate) fn fix_orientation(px: Pixels, expected: (usize, usize)) -> Pixels {
    let (w, h, planes, data) = px;
    if w == expected.0 || w != expected.1 || h != expected.0 {
        return (w, h, planes, data);
    }
    // Wat we als (x, y) lazen, is eigenlijk (y, x).
    let (nw, nh) = (h, w);
    let mut out = vec![0u16; data.len()];
    for p in 0..planes {
        let base = p * w * h;
        for y in 0..nh {
            for x in 0..nw {
                out[base + y * nw + x] = data[base + x * w + y];
            }
        }
    }
    (nw, nh, planes, out)
}

// ───────────────────────────── Waarden ─────────────────────────────

/// Een waarde van of naar de driver: de platformonafhankelijke kant van een VARIANT.
#[derive(Clone)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Value {
    Empty,
    Bool(bool),
    /// Gaat als `VT_I4` naar de driver (of `VT_R8` als het niet in 32 bits past).
    Int(i64),
    /// Gaat als `VT_I2` (Short in de ASCOM-interface: BinX, Gain, filterpositie).
    Short(i16),
    Float(f64),
    Str(String),
    /// OLE-datum (`VT_DATE`).
    Date(f64),
    Array(Vec<Value>),
    /// Een COM-object (verzameling, snelheid …); alleen op de COM-thread.
    Object(Rc<dyn Dispatch>),
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Empty => write!(f, "Empty"),
            Value::Bool(b) => write!(f, "Bool({b})"),
            Value::Int(n) => write!(f, "Int({n})"),
            Value::Short(n) => write!(f, "Short({n})"),
            Value::Float(x) => write!(f, "Float({x:?})"),
            Value::Str(s) => write!(f, "Str({s:?})"),
            Value::Date(d) => write!(f, "Date({d:?})"),
            Value::Array(a) => f.debug_tuple("Array").field(a).finish(),
            Value::Object(_) => write!(f, "Object"),
        }
    }
}

impl Value {
    fn bool(&self, what: &str) -> Result<bool> {
        match self {
            Value::Bool(b) => Ok(*b),
            Value::Int(n) => Ok(*n != 0),
            Value::Short(n) => Ok(*n != 0),
            Value::Str(s) if s.eq_ignore_ascii_case("true") => Ok(true),
            Value::Str(s) if s.eq_ignore_ascii_case("false") => Ok(false),
            _ => Err(wrong_type(what)),
        }
    }

    fn int(&self, what: &str) -> Result<i64> {
        match self {
            Value::Int(n) => Ok(*n),
            Value::Short(n) => Ok(*n as i64),
            Value::Bool(b) => Ok(if *b { -1 } else { 0 }),
            Value::Float(x) if x.is_finite() => Ok(x.round() as i64),
            Value::Str(s) => s.trim().parse().map_err(|_| wrong_type(what)),
            _ => Err(wrong_type(what)),
        }
    }

    fn i32(&self, what: &str) -> Result<i32> {
        i32::try_from(self.int(what)?).map_err(|_| wrong_type(what))
    }

    fn float(&self, what: &str) -> Result<f64> {
        match self {
            Value::Float(x) => Ok(*x),
            Value::Int(n) => Ok(*n as f64),
            Value::Short(n) => Ok(*n as f64),
            Value::Str(s) => s.trim().parse().map_err(|_| wrong_type(what)),
            _ => Err(wrong_type(what)),
        }
    }

    fn string(&self, what: &str) -> Result<String> {
        match self {
            Value::Str(s) => Ok(s.clone()),
            Value::Empty => Ok(String::new()),
            Value::Int(n) => Ok(n.to_string()),
            Value::Short(n) => Ok(n.to_string()),
            Value::Float(x) => Ok(x.to_string()),
            _ => Err(wrong_type(what)),
        }
    }

    fn date(&self, what: &str) -> Result<DateTime<Utc>> {
        match self {
            Value::Date(d) => ole_to_utc(*d),
            Value::Str(s) => parse_time(s),
            _ => None,
        }
        .ok_or_else(|| wrong_type(what))
    }

    /// Een array, of een verzameling (`ArrayList`, `ITrackingRates`, `IAxisRates`) als lijst.
    fn list(&self, what: &str) -> Result<Vec<Value>> {
        match self {
            Value::Array(a) => Ok(a.clone()),
            Value::Object(o) => o.items(),
            Value::Empty => Ok(Vec::new()),
            _ => Err(wrong_type(what)),
        }
    }
}

/// Late binding op een driverobject: lezen, zetten en aanroepen op naam. Op Windows is dit
/// `com::Object`; in de tests een nep-driver.
pub(crate) trait Dispatch {
    /// Eigenschap lezen, eventueel met argumenten (`Item(i)`).
    fn get(&self, name: &str, args: &[Value]) -> Result<Value>;
    /// Eigenschap zetten.
    fn put(&self, name: &str, value: &Value) -> Result<()>;
    /// Methode aanroepen. Argumenten in de volgorde van de ASCOM-documentatie.
    fn call(&self, name: &str, args: &[Value]) -> Result<Value>;
    /// De elementen van een verzameling (via `_NewEnum`, anders `Count`/`Item`).
    fn items(&self) -> Result<Vec<Value>>;
    /// Een beeldeigenschap (`ImageArray`) rechtstreeks als pixels, zonder een `Value` per pixel.
    fn image(&self, name: &str) -> Result<Pixels>;
}

// ───────────────────────────── Sessie (op de COM-thread) ─────────────────────────────

/// Maakt het driverobject; draait op de COM-thread.
pub(crate) type Factory = Box<dyn FnMut(&str) -> Result<Box<dyn Dispatch>> + Send>;

fn platform_factory() -> Factory {
    #[cfg(windows)]
    {
        Box::new(|progid: &str| {
            let obj = com::Object::create(progid)?;
            Ok(Box::new(obj) as Box<dyn Dispatch>)
        })
    }
    #[cfg(not(windows))]
    {
        Box::new(|_: &str| Err(not_available()))
    }
}

/// Toestand op de COM-thread: het driverobject (als dat er is).
pub(crate) struct Session {
    progid: String,
    factory: Factory,
    obj: Option<Box<dyn Dispatch>>,
    /// COM kon op deze thread niet starten.
    broken: Option<DeviceError>,
}

impl Session {
    fn d(&self) -> Result<&dyn Dispatch> {
        self.obj
            .as_deref()
            .ok_or_else(|| not_connected(&self.progid))
    }

    /// Maak het driverobject als dat er nog niet is.
    fn ensure_object(&mut self) -> Result<()> {
        if let Some(e) = &self.broken {
            return Err(e.clone());
        }
        if self.obj.is_none() {
            self.obj = Some((self.factory)(&self.progid)?);
        }
        Ok(())
    }

    fn get(&self, name: &str) -> Result<Value> {
        self.d()?.get(name, &[])
    }
    fn bool(&self, name: &str) -> Result<bool> {
        self.get(name)?.bool(name)
    }
    fn int(&self, name: &str) -> Result<i64> {
        self.get(name)?.int(name)
    }
    fn i32(&self, name: &str) -> Result<i32> {
        self.get(name)?.i32(name)
    }
    fn float(&self, name: &str) -> Result<f64> {
        self.get(name)?.float(name)
    }
    fn string(&self, name: &str) -> Result<String> {
        self.get(name)?.string(name)
    }
    fn put(&self, name: &str, v: Value) -> Result<()> {
        self.d()?.put(name, &v)
    }
    fn call(&self, name: &str, args: &[Value]) -> Result<Value> {
        self.d()?.call(name, args)
    }

    fn connect(&mut self) -> Result<()> {
        self.ensure_object()?;
        let r = self.put("Connected", Value::Bool(true));
        if r.is_err() {
            // Een volgende poging begint met een vers object.
            self.obj = None;
        }
        r
    }

    fn disconnect(&mut self) -> Result<()> {
        if self.obj.is_none() {
            return Ok(());
        }
        let r = self.put("Connected", Value::Bool(false));
        // Loslaten, zodat een driverprogramma kan afsluiten en een poort vrijkomt.
        self.obj = None;
        r
    }

    fn is_connected(&self) -> Result<bool> {
        if self.obj.is_none() {
            return Ok(false);
        }
        self.bool("Connected")
    }

    fn info(&self) -> Result<DeviceInfo> {
        Ok(DeviceInfo {
            name: self.string("Name")?,
            description: opt(self.string("Description"))?.unwrap_or_default(),
            driver_info: opt(self.string("DriverInfo"))?.unwrap_or_default(),
            driver_version: opt(self.string("DriverVersion"))?.unwrap_or_default(),
            interface_version: opt(self.i32("InterfaceVersion"))?,
        })
    }

    /// Bij het stoppen van de thread: netjes loskoppelen als we nog verbonden zijn.
    fn close(&mut self) {
        if self.obj.is_some() {
            let _ = self.put("Connected", Value::Bool(false));
            self.obj = None;
        }
    }
}

// ───────────────────────────── COM-thread ─────────────────────────────

struct Job {
    name: &'static str,
    /// Na dit moment niet meer uitvoeren (de aanroeper wacht niet meer). `None`: altijd.
    deadline: Option<Instant>,
    background: bool,
    run: Box<dyn FnOnce(&mut Session) + Send>,
}

enum Msg {
    Job(Job),
    Quit,
}

/// De eigen thread van één apparaat, met het kanaal ernaartoe.
pub(crate) struct Worker {
    progid: String,
    tx: mpsc::Sender<Msg>,
    /// Thread-id voor het wekbericht (Windows); 0 als de thread niet startte.
    thread_id: u32,
    /// Achtergrondopdrachten die nog wachten of lopen.
    pending_background: Arc<AtomicUsize>,
    /// Naam van de opdracht die nu loopt.
    current: Arc<Mutex<Option<&'static str>>>,
    /// Wordt verbroken als de thread klaar is.
    done: mpsc::Receiver<()>,
}

/// Wacht op de volgende opdracht en verwerk intussen Windows-berichten. `None`: kanaal dicht.
fn next_msg(rx: &mpsc::Receiver<Msg>) -> Option<Msg> {
    loop {
        match rx.try_recv() {
            Ok(m) => return Some(m),
            Err(mpsc::TryRecvError::Disconnected) => return None,
            Err(mpsc::TryRecvError::Empty) => {}
        }
        #[cfg(windows)]
        com::pump_messages(Duration::from_millis(100));
        #[cfg(not(windows))]
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(m) => return Some(m),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn current_thread_id() -> u32 {
    #[cfg(windows)]
    {
        com::current_thread_id()
    }
    #[cfg(not(windows))]
    {
        1
    }
}

impl Worker {
    pub(crate) fn spawn(progid: &str, factory: Factory) -> Worker {
        let (tx, rx) = mpsc::channel::<Msg>();
        let (done_tx, done) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<u32>(1);
        let pending_background = Arc::new(AtomicUsize::new(0));
        let current = Arc::new(Mutex::new(None));
        let (pending, cur) = (pending_background.clone(), current.clone());
        let id = progid.to_string();
        let started = std::thread::Builder::new()
            .name(format!("ascom {progid}"))
            .spawn(move || {
                let _done = done_tx;
                // Het appartement eerst: het wordt als laatste opgeruimd, na de sessie.
                #[cfg(windows)]
                let apartment = com::Apartment::enter();
                #[cfg(windows)]
                let broken = apartment.as_ref().err().cloned();
                #[cfg(not(windows))]
                let broken = None;
                let _ = ready_tx.send(current_thread_id());
                let mut session = Session {
                    progid: id,
                    factory,
                    obj: None,
                    broken,
                };
                while let Some(msg) = next_msg(&rx) {
                    let job = match msg {
                        Msg::Quit => break,
                        Msg::Job(j) => j,
                    };
                    let late = job.deadline.is_some_and(|d| Instant::now() > d);
                    if !late {
                        if let Ok(mut c) = cur.lock() {
                            *c = Some(job.name);
                        }
                        let run = job.run;
                        let s = &mut session;
                        // Een paniek in de apparaatlogica mag de thread (en het COM-object) niet
                        // meenemen; de aanroeper ziet dan een verbroken antwoordkanaal.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(s)));
                        if let Ok(mut c) = cur.lock() {
                            *c = None;
                        }
                    }
                    if job.background {
                        pending.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                session.close();
                drop(session);
                #[cfg(windows)]
                drop(apartment);
            });
        let thread_id = match started {
            Ok(_) => ready_rx.recv().unwrap_or(0),
            Err(_) => 0,
        };
        Worker {
            progid: progid.to_string(),
            tx,
            thread_id,
            pending_background,
            current,
            done,
        }
    }

    fn gone(&self) -> DeviceError {
        DeviceError::Io(tr!(
            "De verbinding met de ASCOM-driver {progid} is weggevallen",
            progid = self.progid
        ))
    }

    fn send(&self, job: Job) -> Result<()> {
        self.tx.send(Msg::Job(job)).map_err(|_| self.gone())?;
        self.wake();
        Ok(())
    }

    fn wake(&self) {
        #[cfg(windows)]
        com::wake_thread(self.thread_id);
        #[cfg(not(windows))]
        let _ = self.thread_id;
    }

    /// Loopt er nog een achtergrondopdracht (parkeren, thuis zoeken).
    pub(crate) fn busy_in_background(&self) -> bool {
        self.pending_background.load(Ordering::SeqCst) > 0
    }

    fn timeout_error(&self, timeout: Duration) -> DeviceError {
        let busy = self.current.lock().ok().and_then(|c| *c);
        let s = timeout.as_secs();
        DeviceError::Timeout(match busy {
            Some(what) => tr!(
                "De ASCOM-driver is nog bezig met {what} en antwoordt niet binnen {s} s",
                what = what,
                s = s
            ),
            None => tr!("De ASCOM-driver antwoordt niet binnen {s} s", s = s),
        })
    }

    fn submit<T: Send + 'static>(
        &self,
        name: &'static str,
        timeout: Duration,
        always: bool,
        f: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (rtx, rrx) = mpsc::sync_channel::<Result<T>>(1);
        self.send(Job {
            name,
            deadline: (!always).then(|| Instant::now() + timeout),
            background: false,
            run: Box::new(move |s| {
                let _ = rtx.send(f(s));
            }),
        })?;
        match rrx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(mpsc::RecvTimeoutError::Timeout) => Err(self.timeout_error(timeout)),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(self.gone()),
        }
    }

    /// Voer `f` uit op de COM-thread en wacht hooguit `timeout` op het antwoord.
    pub(crate) fn run<T: Send + 'static>(
        &self,
        name: &'static str,
        timeout: Duration,
        f: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.submit(name, timeout, false, f)
    }

    /// Als `run`, maar de opdracht wordt ook uitgevoerd als de aanroeper het wachten al opgaf
    /// (afbreken).
    pub(crate) fn run_always<T: Send + 'static>(
        &self,
        name: &'static str,
        timeout: Duration,
        f: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        self.submit(name, timeout, true, f)
    }

    /// Start `f` op de COM-thread zonder te wachten; een fout komt in `slot`.
    pub(crate) fn background(
        &self,
        name: &'static str,
        slot: Arc<Mutex<Option<DeviceError>>>,
        f: impl FnOnce(&mut Session) -> Result<()> + Send + 'static,
    ) {
        self.pending_background.fetch_add(1, Ordering::SeqCst);
        let s2 = slot.clone();
        let r = self.send(Job {
            name,
            deadline: None,
            background: true,
            run: Box::new(move |s| {
                if let Err(e) = f(s) {
                    if let Ok(mut x) = s2.lock() {
                        *x = Some(e);
                    }
                }
            }),
        });
        if let Err(e) = r {
            self.pending_background.fetch_sub(1, Ordering::SeqCst);
            if let Ok(mut x) = slot.lock() {
                *x = Some(e);
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Quit);
        self.wake();
        // Wacht kort tot de thread losgekoppeld en COM afgesloten heeft. Hangt de driver in een
        // lange opdracht, dan laten we de thread los in plaats van de aanroeper te blokkeren.
        let _ = self.done.recv_timeout(Duration::from_secs(3));
    }
}

#[cfg(all(test, windows))]
mod com_tests;
#[cfg(test)]
mod tests;
