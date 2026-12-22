//! Apparaatlaag van Nightgazer: één set traits voor camera, montering, focuser en filterwiel,
//! met daaronder een driver per soort verbinding (`sim`, `alpaca`, `ascom` op Windows en
//! `ioptron` serieel; `canon` over PTP), en geleiden met PHD2 via zijn server (`phd2`).
//!
//! De rest van de app praat alleen met deze traits (meestal via [`manager`]) en weet niet welk
//! merk of welke driver eronder hangt. De betekenis van eigenschappen volgt de openbare
//! ASCOM-interfaces (ITelescopeV3/V4, ICameraV3/V4, IFocuserV3/V4, IFilterWheelV2/V3), zodat
//! Alpaca en ASCOM er zonder vertaalslag op passen. Eigen werk: geschreven vanaf de openbare
//! interfacebeschrijving, niet overgenomen uit NINA of een ander programma.
//!
//! Afspraken voor elke driver:
//! - Aanroepen blokkeren kort (een netwerk- of poortverzoek) en nooit voor de duur van een
//!   beweging of belichting. `slew_to`, `park`, `start_exposure`, `move_to` starten alleen; de
//!   voortgang lees je uit `status()`.
//! - Hoeken: rechte klimming in uren (0..24), declinatie, hoogte en azimut in graden.
//! - Coördinaten naar en van de montering staan in het stelsel dat `MountStatus::equinox`
//!   noemt. [`manager`] rekent J2000 om waar dat nodig is.

pub mod alpaca;
pub mod ascom;
pub mod canon;
pub mod capture;
pub mod config;
pub mod focus;
pub mod indi;
pub mod ioptron;
pub mod manager;
pub mod phd2;
pub mod ptp;
pub mod sim;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Fout van een apparaat of driver. De tekst is bedoeld om aan de gebruiker te tonen.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DeviceError {
    /// Het apparaat is niet verbonden.
    #[error("{0}")]
    NotConnected(String),
    /// De driver of het apparaat kan dit niet (ASCOM: NotImplemented / ActionNotImplemented).
    #[error("{0}")]
    NotSupported(String),
    /// Ongeldige waarde of op dit moment niet toegestaan (ASCOM: InvalidValue,
    /// InvalidOperation, geparkeerd, bezig met richten).
    #[error("{0}")]
    Invalid(String),
    /// Verbinding of poort: niet bereikbaar, afgebroken, onleesbaar antwoord.
    #[error("{0}")]
    Io(String),
    /// Fout die de driver zelf meldt, met zijn foutnummer.
    #[error("{message}")]
    Driver { code: i32, message: String },
    /// Te lang geen antwoord of beweging niet op tijd klaar.
    #[error("{0}")]
    Timeout(String),
    /// Door de gebruiker afgebroken.
    #[error("{0}")]
    Cancelled(String),
    /// Tegengehouden door een veiligheidsgrens van Nightgazer (bv. onder de minimale hoogte).
    #[error("{0}")]
    Safety(String),
}

pub type Result<T> = std::result::Result<T, DeviceError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Camera,
    Mount,
    Focuser,
    FilterWheel,
    /// Rotator: draait de camera om de optische as.
    Rotator,
    /// Flatpaneel met of zonder klep (ASCOM: CoverCalibrator).
    #[serde(rename = "flatpaneel")]
    FlatPanel,
}

impl DeviceKind {
    pub const ALL: [DeviceKind; 6] = [
        DeviceKind::Mount,
        DeviceKind::Camera,
        DeviceKind::Focuser,
        DeviceKind::FilterWheel,
        DeviceKind::Rotator,
        DeviceKind::FlatPanel,
    ];

    /// Plaats in [`DeviceKind::ALL`].
    pub fn index(self) -> usize {
        match self {
            DeviceKind::Mount => 0,
            DeviceKind::Camera => 1,
            DeviceKind::Focuser => 2,
            DeviceKind::FilterWheel => 3,
            DeviceKind::Rotator => 4,
            DeviceKind::FlatPanel => 5,
        }
    }
}

/// Wat een driver over zichzelf vertelt.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub description: String,
    pub driver_info: String,
    pub driver_version: String,
    /// Versie van de ASCOM-interface, als de driver die kent.
    pub interface_version: Option<i32>,
}

/// Gemeenschappelijk deel van elk apparaat.
pub trait Device: Send {
    fn kind(&self) -> DeviceKind;
    fn connect(&mut self) -> Result<()>;
    fn disconnect(&mut self) -> Result<()>;
    fn is_connected(&mut self) -> Result<bool>;
    fn info(&mut self) -> Result<DeviceInfo>;
}

// ───────────────────────────── Montering ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PierSide {
    /// Telescoop aan de oostkant van de pier, kijkt naar het westen ("normaal", ASCOM pierEast).
    East,
    /// Telescoop aan de westkant van de pier, kijkt naar het oosten (ASCOM pierWest).
    West,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackingRate {
    #[default]
    Sidereal,
    Lunar,
    Solar,
    King,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideDirection {
    North,
    South,
    East,
    West,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    /// Uuras (rechte klimming), ASCOM axisPrimary.
    Ra,
    /// Declinatie-as, ASCOM axisSecondary.
    Dec,
}

/// Stelsel waarin de montering coördinaten geeft en verwacht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Equinox {
    /// Van de dag zelf (ASCOM equTopocentric); de meeste monteringen.
    #[default]
    JNow,
    J2000,
    /// Ander of onbekend stelsel; behandeld als JNow.
    Other,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MountCaps {
    pub can_slew: bool,
    pub can_sync: bool,
    pub can_park: bool,
    pub can_unpark: bool,
    pub can_find_home: bool,
    pub can_set_tracking: bool,
    pub can_pulse_guide: bool,
    /// Kan de driver de pierzijde melden.
    pub can_report_pier_side: bool,
    /// Toegestane snelheden voor `move_axis` in graden per seconde, als bereiken (min, max),
    /// per as (Ra, Dec). Leeg: `move_axis` wordt niet ondersteund.
    pub axis_rates: [Vec<(f64, f64)>; 2],
    pub tracking_rates: Vec<TrackingRate>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MountStatus {
    /// Rechte klimming in uren, in het stelsel van `equinox`.
    pub ra_h: f64,
    /// Declinatie in graden.
    pub dec_deg: f64,
    pub equinox: Equinox,
    pub alt_deg: Option<f64>,
    pub az_deg: Option<f64>,
    /// Lokale sterrentijd in uren, zoals de montering hem kent.
    pub sidereal_time_h: Option<f64>,
    pub tracking: bool,
    pub tracking_rate: TrackingRate,
    pub slewing: bool,
    pub parked: bool,
    pub at_home: bool,
    pub pier_side: PierSide,
    /// `pier_side` is een schatting van de driver (het protocol meldt hem niet, zoals bij
    /// iOptron), geen melding van de montering.
    pub pier_side_estimated: bool,
    /// Loopt er nu een geleidepuls (ASCOM `IsPulseGuiding`, iOptron systeemstatus 3).
    pub pulse_guiding: bool,
    /// Klok en plaats in de montering (voor de controle tegen de laptop).
    pub utc: Option<DateTime<Utc>>,
    pub site_lat_deg: Option<f64>,
    pub site_lon_deg: Option<f64>,
    pub site_elevation_m: Option<f64>,
}

pub trait Mount: Device {
    fn caps(&mut self) -> Result<MountCaps>;
    fn status(&mut self) -> Result<MountStatus>;
    /// Start het richten naar deze positie (stelsel van de montering) en keer direct terug.
    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()>;
    /// Vertel de montering dat hij nu naar deze positie wijst.
    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()>;
    /// Stop richten en elke asbeweging. Mag altijd, ook als er niets beweegt.
    fn abort_slew(&mut self) -> Result<()>;
    fn set_tracking(&mut self, on: bool) -> Result<()>;
    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()>;
    /// Start parkeren en keer direct terug (`status().parked` wordt waar als hij er is).
    fn park(&mut self) -> Result<()>;
    fn unpark(&mut self) -> Result<()>;
    fn find_home(&mut self) -> Result<()>;
    /// Beweeg een as met deze snelheid in graden per seconde; 0 stopt die as.
    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()>;
    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()>;
    /// Aan welke kant van de pier de telescoop uitkomt als je naar deze positie richt.
    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide>;
    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()>;
    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()>;
}

// ───────────────────────────── Camera ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SensorType {
    #[default]
    Mono,
    /// Kleurenmatrix; het patroon linksboven (na `bayer_offset`) is R G / G B.
    Rggb,
    /// Camera levert al kleur per pixel (drie vlakken).
    Color,
    /// Ander matrixpatroon (CMYG, LRGB …): als mono behandeld.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CameraState {
    #[default]
    Idle,
    Waiting,
    Exposing,
    Reading,
    Download,
    Error,
}

/// Hoe de versterking van deze camera gekozen wordt.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum GainMode {
    #[default]
    None,
    /// Een getal tussen min en max (astrocamera's).
    Range { min: i32, max: i32 },
    /// Een keuzelijst, de waarde is de index (DSLR: "ISO 800").
    List(Vec<String>),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraCaps {
    pub width: u32,
    pub height: u32,
    pub pixel_um: (f64, f64),
    pub sensor: SensorType,
    /// Verschuiving van het Bayer-patroon (0 of 1 per as).
    pub bayer_offset: (u8, u8),
    pub max_bin: u8,
    pub exposure_min_s: f64,
    pub exposure_max_s: f64,
    pub gain: GainMode,
    pub offset_range: Option<(i32, i32)>,
    pub can_abort: bool,
    /// Kan een lopende belichting eerder beëindigen en het beeld toch leveren.
    pub can_stop: bool,
    pub can_cool: bool,
    pub has_shutter: bool,
    pub max_adu: u32,
    pub sensor_name: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CameraStatus {
    pub state: CameraState,
    /// Voortgang van de belichting, 0..1, als de driver die geeft.
    pub progress: Option<f64>,
    pub image_ready: bool,
    pub temperature_c: Option<f64>,
    pub cooler_on: Option<bool>,
    pub cooler_power_pct: Option<f64>,
    pub gain: Option<i32>,
    pub offset: Option<i32>,
    /// Batterij in procent (DSLR), als de camera die meldt.
    pub battery_pct: Option<u8>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exposure {
    pub seconds: f64,
    /// `false` voor een dark of bias (sluiter dicht waar de camera dat kan).
    pub light: bool,
    pub bin: u8,
    pub gain: Option<i32>,
    pub offset: Option<i32>,
    /// Deelbeeld (x, y, breedte, hoogte) in ongebinde pixels; `None` is het hele beeld.
    pub subframe: Option<(u32, u32, u32, u32)>,
}

impl Default for Exposure {
    fn default() -> Self {
        Self {
            seconds: 1.0,
            light: true,
            bin: 1,
            gain: None,
            offset: None,
            subframe: None,
        }
    }
}

/// Een ruwe opname zoals de camera hem levert.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    /// 1 (mono of Bayer) of 3 (kleur per pixel).
    pub channels: u8,
    /// Rij voor rij van boven naar beneden; bij 3 kanalen vlak na vlak (R, G, B).
    pub data: Vec<u16>,
    pub sensor: SensorType,
    pub bayer_offset: (u8, u8),
    pub exposure_s: f64,
    pub start: DateTime<Utc>,
    pub light: bool,
    pub bin: u8,
    pub gain: Option<i32>,
    pub offset: Option<i32>,
    pub temperature_c: Option<f64>,
    pub pixel_um: (f64, f64),
    pub camera_name: String,
    /// Het originele bestand zoals de camera het gaf (DSLR: het CR2), om onaangeroerd te
    /// bewaren. Bij een deelbeeld blijft dit het volledige bestand.
    pub raw_file: Option<RawFile>,
}

/// Een origineel camerabestand.
#[derive(Clone, PartialEq)]
pub struct RawFile {
    /// Extensie zonder punt, kleine letters ("cr2").
    pub extension: String,
    pub bytes: std::sync::Arc<Vec<u8>>,
}

impl std::fmt::Debug for RawFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawFile")
            .field("extension", &self.extension)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

pub trait Camera: Device {
    fn caps(&mut self) -> Result<CameraCaps>;
    fn status(&mut self) -> Result<CameraStatus>;
    /// Start een belichting en keer direct terug.
    fn start_exposure(&mut self, e: &Exposure) -> Result<()>;
    /// Breek af en gooi het beeld weg.
    fn abort_exposure(&mut self) -> Result<()>;
    /// Beëindig de belichting nu en bewaar wat er is.
    fn stop_exposure(&mut self) -> Result<()>;
    /// Haal de laatste opname op (als `status().image_ready`).
    fn download(&mut self) -> Result<Frame>;
    fn set_cooler(&mut self, on: bool, target_c: Option<f64>) -> Result<()>;
}

// ───────────────────────────── Focuser ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocuserCaps {
    /// Kent de focuser zijn absolute positie.
    pub absolute: bool,
    pub max_step: i32,
    pub max_increment: i32,
    pub step_size_um: Option<f64>,
    pub temp_comp_available: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocuserStatus {
    pub position: i32,
    pub moving: bool,
    pub temperature_c: Option<f64>,
    pub temp_comp: bool,
}

pub trait Focuser: Device {
    fn caps(&mut self) -> Result<FocuserCaps>;
    fn status(&mut self) -> Result<FocuserStatus>;
    /// Start de beweging naar een absolute positie (of, bij een relatieve focuser, met dit
    /// aantal stappen) en keer direct terug.
    fn move_to(&mut self, position: i32) -> Result<()>;
    fn halt(&mut self) -> Result<()>;
    fn set_temp_comp(&mut self, on: bool) -> Result<()>;
}

// ───────────────────────────── Filterwiel ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FilterWheelStatus {
    pub names: Vec<String>,
    pub focus_offsets: Vec<i32>,
    /// Huidige positie (vanaf 0); `None` terwijl het wiel draait.
    pub position: Option<usize>,
}

pub trait FilterWheel: Device {
    fn status(&mut self) -> Result<FilterWheelStatus>;
    fn set_position(&mut self, position: usize) -> Result<()>;
}

// ───────────────────────────── Rotator ─────────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RotatorStatus {
    /// Stand in graden (0..360). Na een sync is dit de hoek aan de hemel.
    pub position_deg: f64,
    /// Mechanische stand, als de driver die apart geeft.
    pub mechanical_deg: Option<f64>,
    pub moving: bool,
    /// De draairichting is omgekeerd ingesteld.
    pub reverse: bool,
}

pub trait Rotator: Device {
    fn status(&mut self) -> Result<RotatorStatus>;
    /// Start het draaien naar deze stand (graden, 0..360) en keer direct terug.
    fn move_to(&mut self, position_deg: f64) -> Result<()>;
    fn halt(&mut self) -> Result<()>;
    /// Zeg dat de huidige stand deze hoek aan de hemel is (na plate solving).
    fn sync(&mut self, position_deg: f64) -> Result<()>;
}

/// Kleinste draai van `from` naar `to` in graden (−180..180).
pub fn angle_diff(to: f64, from: f64) -> f64 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

/// De klep voor de telescoop (ASCOM `CoverStatus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CoverState {
    /// Het paneel heeft geen klep.
    #[default]
    NotPresent,
    Closed,
    Moving,
    Open,
    Unknown,
    Error,
}

/// De lamp van het paneel (ASCOM `CalibratorStatus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LightState {
    /// Alleen een klep, geen lamp.
    #[default]
    NotPresent,
    Off,
    /// Aan het opwarmen of stabiliseren.
    NotReady,
    /// Aan en stabiel.
    Ready,
    Unknown,
    Error,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlatPanelStatus {
    pub cover: CoverState,
    pub light: LightState,
    /// Huidige helderheid (0 = uit).
    pub brightness: i32,
    /// Hoogste helderheid die het paneel aanneemt.
    pub max_brightness: i32,
}

pub trait FlatPanel: Device {
    fn status(&mut self) -> Result<FlatPanelStatus>;
    /// Lamp aan op deze helderheid (1..max), of uit met `None`. Keert direct terug.
    fn set_light(&mut self, brightness: Option<i32>) -> Result<()>;
    /// Klep open (`true`) of dicht. Keert direct terug.
    fn set_cover(&mut self, open: bool) -> Result<()>;
    fn halt_cover(&mut self) -> Result<()>;
}
