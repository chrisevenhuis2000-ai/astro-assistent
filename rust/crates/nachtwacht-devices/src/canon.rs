//! Canon EOS-camera's over PTP, zonder de SDK van Canon en zonder ASCOM-driver.
//!
//! Geschreven vanaf de PTP-norm (ISO 15740) en openbaar bekende feiten over Canons
//! EOS-uitbreiding (opdracht-, eigenschap- en gebeurtenisnummers en de indeling van de
//! gebeurtenisrecords, zoals het gPhoto-project ze beschrijft). Geen code overgenomen uit
//! libgphoto2, digiCamControl, NINA of elders. Gemaakt voor de Canon EOS 6D (Mark I); andere
//! EOS-camera's uit dezelfde tijd werken naar verwachting ook.
//!
//! Opbouw:
//! - [`pack`][]: little-endian, PTP-teksten en -reeksen, DeviceInfo.
//! - [`session`][]: sessie op een [`PtpTransport`], "bezig" opnieuw proberen, foutteksten.
//! - [`events`][]: de GetEvent-stroom en de eigenschappentabel.
//! - [`props`][]: ISO, sluitertijd, diafragma, beeldformaat, modusknop, modellen.
//! - [`liveview`][]: zoekerbeeld.
//! - [`testing`][]: [`FakeEos`], een nagebootste 6D voor tests en de demostand.
//!
//! # Verbinden
//! Sessie openen, `SetRemoteMode(1)`, `SetEventMode(1)`, dan GetEvent tot de camera al zijn
//! eigenschappen heeft gemeld. Daarna: beeldformaat naar RAW (of RAW+JPEG als dat gekozen
//! is) en de opslagbestemming zetten. Bij "computer" melden we met `PCHDDCapacity` dat er
//! ruimte is; zonder die melding weigert de camera te ontspannen.
//!
//! # Belichten
//! - **Met de sluitertijd van de camera** (modusknop M, tijd t/m 30 s die in de tabel staat):
//!   de camera regelt de tijd zelf.
//! - **Bulb met eigen timing**: alles daarbuiten, of alles als
//!   [`CanonOptions::always_bulb`]. Modusknop B (6D), of M met sluitertijd "bulb" bij camera's
//!   die dat kennen. Twee mechanismen, gekozen op wat DeviceInfo meldt:
//!   `RemoteReleaseOn/Off` (half en dan helemaal indrukken, zonder autofocus; loslaten in
//!   omgekeerde volgorde) en het oudere `BulbStart/BulbEnd`. Voor de 6D verwachten we het
//!   eerste (zie [`BulbMethod`]). Bij echte klok houdt een eigen draad het einde bij (op ~1 ms
//!   onder Linux, ~16 ms onder Windows); anders gebeurt het bij de volgende `status()`.
//! - **Spiegelvergrendeling**: staat die in de camera aan, dan klapt de eerste druk de
//!   spiegel op; na [`CanonOptions::mirror_settle`] belicht de tweede.
//! - Na het sluiten wachten we op "object toegevoegd" (kaart) of "verzoek om over te dragen"
//!   (werkgeheugen), halen het CR2 in blokken op (met voortgang) en ontcijferen het met
//!   `nachtwacht_imaging::cr2`. Het originele bestand gaat mee in [`Frame::raw_file`].
//!
//! **Darks en bias** (`light == false`): een DSLR kan de sluiter niet dicht houden; we nemen
//! het beeld zoals het komt. De app vraagt de gebruiker de telescoop af te dekken.
//!
//! **Deelbeelden** knippen we na het ophalen uit het volledige beeld, met de juiste
//! Bayer-fase. Binning kent de camera niet (`max_bin` 1).
//!
//! **Instellingen en zoekerbeeld** buiten de [`Camera`]-trait staan op [`CanonControl`]; haal
//! een kloon met [`CanonCamera::control`] vóór je de camera aan de hub geeft. Elke opdracht
//! is ondeelbaar (één slot om de sessie).

pub mod clock;
pub mod codes;
pub mod events;
pub mod liveview;
pub mod pack;
pub mod props;
pub mod session;

#[doc(hidden)]
pub mod fake;
#[cfg(test)]
mod tests;

/// Hulpmiddelen voor tests en de demostand.
pub mod testing {
    pub use super::clock::ManualClock;
    pub use super::fake::{FakeEos, FakeState};
}

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use nachtwacht_i18n::tr;

pub use clock::{Clock, ManualClock, RealClock};
pub use events::ObjectRef;
pub use liveview::LiveViewZoom;
pub use pack::PtpDeviceInfo;
pub use props::{Destination, FormatPolicy, ImageQuality, ModeDial, ModelSpec};
pub use testing::FakeEos;

use codes::*;
use events::{encode_set, encode_set_u32, parse_events, EosEvent, PropTable};
use props::*;
use session::{response_error, Session, TIMEOUT, TIMEOUT_DATA, TIMEOUT_RELEASE};

use crate::ptp::{PtpData, PtpDeviceEntry, PtpTransport};
use crate::{
    Camera, CameraCaps, CameraState, CameraStatus, Device, DeviceError, DeviceInfo, DeviceKind,
    Exposure, Frame, GainMode, RawFile, Result, SensorType,
};

/// Verborgen camera-id's voor de demostand: daar praat de driver met de ingebouwde
/// [`FakeEos`] in plaats van een echte camera.
pub const DEMO_IDS: [&str; 2] = ["nep", "sim"];

pub fn is_demo_id(id: &str) -> bool {
    DEMO_IDS.iter().any(|p| id.trim().eq_ignore_ascii_case(p))
}

/// De nagebootste 6D van de demostand, één per proces, met de echte klok.
pub fn demo_fake() -> FakeEos {
    static FAKE: OnceLock<FakeEos> = OnceLock::new();
    FAKE.get_or_init(|| FakeEos::new(Arc::new(RealClock::default())))
        .clone()
}

/// De nagebootste camera als regel in een cameralijst (id `nep`), voor de demostand van de
/// app en de opdrachtregel (`NACHTWACHT_CANON_DEMO`).
pub fn demo_entry() -> PtpDeviceEntry {
    PtpDeviceEntry {
        id: DEMO_IDS[0].to_string(),
        name: "Canon EOS 6D (demo)".to_string(),
        manufacturer: "Canon Inc.".to_string(),
        vendor_id: Some(CANON_USB_VENDOR),
        product_id: None,
    }
}

/// Alle aangesloten Canon-camera's (USB-fabrikant 0x04A9, of "Canon" in de naam als het
/// transport geen USB-nummers kent).
pub fn list_cameras() -> Vec<PtpDeviceEntry> {
    #[cfg(windows)]
    let all = crate::ptp::wpd::list();
    #[cfg(not(windows))]
    let all = crate::ptp::usb::list();
    all.into_iter().filter(is_canon_entry).collect()
}

fn is_canon_entry(e: &PtpDeviceEntry) -> bool {
    match e.vendor_id {
        Some(v) => v == CANON_USB_VENDOR,
        None => {
            e.name.to_ascii_lowercase().contains("canon")
                || e.manufacturer.to_ascii_lowercase().contains("canon")
        }
    }
}

// ───────────────────────────── Instellingen ─────────────────────────────

/// Hoe een bulbbelichting gestart en gestopt wordt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BulbMethod {
    /// `RemoteReleaseOn/Off` als de camera die kent (6D en nieuwer), anders
    /// `BulbStart/BulbEnd`.
    #[default]
    Auto,
    RemoteRelease,
    BulbStartEnd,
}

/// Het mechanisme dat echt gebruikt wordt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// RemoteReleaseOn/Off (half, helemaal; loslaten omgekeerd).
    Pair,
    /// BulbStart/BulbEnd.
    BulbOps,
    /// Het oude RemoteRelease (alleen met de sluitertijd van de camera).
    Legacy,
}

/// Keuzes voor de driver.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonOptions {
    pub destination: Destination,
    pub format: FormatPolicy,
    pub bulb_method: BulbMethod,
    /// Ook korte belichtingen als bulb met eigen timing (modusknop B).
    pub always_bulb: bool,
    /// Wachttijd na het opklappen van de spiegel (spiegelvergrendeling).
    pub mirror_settle: Duration,
    /// Knoppen van de camera vergrendelen tijdens een belichting.
    pub ui_lock: bool,
    /// Om de zoveel tijd "blijf aan" sturen.
    pub keep_alive: Duration,
    /// Blokgrootte bij het ophalen.
    pub chunk_size: u32,
    /// Hoe lang we na het sluiten op het beeld wachten (bovenop de belichtingstijd, voor
    /// ruisonderdrukking bij lange belichting).
    pub object_timeout: Duration,
}

impl Default for CanonOptions {
    fn default() -> Self {
        Self {
            destination: Destination::Computer,
            format: FormatPolicy::Raw,
            bulb_method: BulbMethod::Auto,
            always_bulb: false,
            mirror_settle: Duration::from_secs(2),
            ui_lock: true,
            keep_alive: Duration::from_secs(20),
            chunk_size: 1024 * 1024,
            object_timeout: Duration::from_secs(60),
        }
    }
}

/// Momentopname voor een instellingenpaneel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CanonState {
    pub connected: bool,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub lens: Option<String>,
    pub iso: Option<u32>,
    pub iso_label: Option<String>,
    /// Toegestane ISO-codes (zie [`props::iso_label`]).
    pub iso_allowed: Vec<u32>,
    pub shutter: Option<u32>,
    pub shutter_label: Option<String>,
    pub shutter_allowed: Vec<u32>,
    /// `None`: geen diafragma (telescoop).
    pub aperture: Option<f64>,
    pub mode_dial: Option<ModeDial>,
    pub drive_mode: Option<u32>,
    pub quality: Option<ImageQuality>,
    pub destination: Option<Destination>,
    pub battery_pct: Option<u8>,
    pub available_shots: Option<u32>,
    pub mirror_lockup: Option<bool>,
    pub live_view: bool,
    pub bulb_release: Option<Release>,
    pub warning: Option<String>,
    /// Lopende download: (gehad, totaal) in bytes.
    pub download: Option<(u64, u64)>,
}

// ───────────────────────────── Belichtingstoestand ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum Phase {
    Idle,
    /// Spiegel opgeklapt; belichten op `at`.
    MirrorUp {
        at: Duration,
    },
    /// Sluiter open (bulb), dicht op `end`.
    Bulb {
        end: Duration,
    },
    /// De camera regelt de tijd; dicht rond `end`.
    Timed {
        end: Duration,
    },
    /// Sluiter dicht; wachten op het beeld tot `deadline`.
    Reading {
        deadline: Duration,
    },
    Ready(ObjectRef),
    Failed(String),
}

#[derive(Debug, Clone)]
struct Job {
    exp: Exposure,
    /// Sluitertijdcode als de camera de tijd regelt; `None` = bulb.
    timed: Option<u32>,
    release: Release,
    start: Option<Duration>,
    start_utc: Option<DateTime<Utc>>,
    end: Option<Duration>,
    /// Afgebroken: beeld weggooien als het komt.
    discard: bool,
    iso_index: Option<i32>,
}

impl Job {
    fn nominal_s(&self) -> f64 {
        self.timed
            .and_then(shutter_seconds)
            .unwrap_or(self.exp.seconds)
    }

    fn measured_s(&self) -> f64 {
        match (self.timed, self.start, self.end) {
            (None, Some(s), Some(e)) => e.saturating_sub(s).as_secs_f64(),
            _ => self.nominal_s(),
        }
    }
}

#[derive(Debug, Default)]
struct Progress {
    active: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
}

struct Shared {
    s: Session,
    props: PropTable,
    opts: CanonOptions,
    connected: bool,
    model: Option<ModelSpec>,
    camera_status: Option<u32>,
    phase: Phase,
    job: Option<Job>,
    /// Gemelde objecten die nog niet verwerkt zijn.
    objects: VecDeque<ObjectRef>,
    last_keepalive: Duration,
    /// Live view aan, met de EVF-uitvoer van daarvoor.
    live_view: Option<u32>,
    ui_locked: bool,
    /// Afmetingen en Bayer-fase van het laatste volledige beeld.
    frame_dims: Option<(u32, u32)>,
    bayer: (u8, u8),
    warning: Option<String>,
    timer_gen: u64,
    last_file: Option<RawFile>,
    downloading: bool,
}

fn invalid(s: impl Into<String>) -> DeviceError {
    DeviceError::Invalid(s.into())
}

fn not_connected() -> DeviceError {
    DeviceError::NotConnected(tr!("De camera is niet verbonden").to_string())
}

impl Shared {
    fn clock(&self) -> Arc<dyn Clock> {
        self.s.clock().clone()
    }

    fn now(&self) -> Duration {
        self.s.clock().now()
    }

    fn ensure_connected(&self) -> Result<()> {
        if self.connected && self.s.is_open() {
            Ok(())
        } else if self.connected {
            // wij dachten verbonden te zijn, maar het transport is weg (kabel eruit)
            Err(DeviceError::Io(
                tr!("Verbinding met de camera verbroken").to_string(),
            ))
        } else {
            Err(not_connected())
        }
    }

    /// Eén keer GetEvent. "Bezig" is geen fout (dan gewoon geen nieuws). Geeft het aantal
    /// gebeurtenissen.
    fn pump(&mut self) -> Result<usize> {
        let r = self
            .s
            .call_any(OC_EOS_GET_EVENT, &[], PtpData::In, TIMEOUT)?;
        if r.code == RC_DEVICE_BUSY {
            return Ok(0);
        }
        if r.code != RC_OK {
            return Err(response_error(r.code, OC_EOS_GET_EVENT));
        }
        let batch = parse_events(&r.data);
        let n = batch.events.len();
        for ev in batch.events {
            self.props.apply(&ev);
            match ev {
                EosEvent::ObjectAdded(o) | EosEvent::ObjectTransfer(o) => {
                    let dup = self
                        .objects
                        .iter()
                        .any(|x| x.handle == o.handle && x.transfer == o.transfer);
                    if !dup {
                        self.objects.push_back(o);
                    }
                }
                EosEvent::CameraStatus(s) => self.camera_status = Some(s),
                EosEvent::WillShutdown if self.s.supports(OC_EOS_KEEP_DEVICE_ON) => {
                    let _ = self.s.simple(OC_EOS_KEEP_DEVICE_ON, &[]);
                    self.last_keepalive = self.now();
                }
                _ => {}
            }
        }
        Ok(n)
    }

    /// GetEvent tot er niets meer komt (hoogstens `max` keer).
    fn drain_events(&mut self, max: usize) -> Result<()> {
        for i in 0..max {
            if self.pump()? == 0 {
                break;
            }
            if i + 1 < max {
                self.clock().sleep(Duration::from_millis(20));
            }
        }
        Ok(())
    }

    fn keepalive(&mut self) {
        let due = self.now().saturating_sub(self.last_keepalive) >= self.opts.keep_alive;
        let quiet = matches!(self.phase, Phase::Idle | Phase::Ready(_) | Phase::Failed(_));
        if due && quiet && self.s.supports(OC_EOS_KEEP_DEVICE_ON) {
            let _ = self.s.simple(OC_EOS_KEEP_DEVICE_ON, &[]);
            self.last_keepalive = self.now();
        }
    }

    // ── eigenschappen ──

    fn set_u32(&mut self, prop: u32, v: u32) -> Result<()> {
        let data = encode_set_u32(prop, v);
        self.s.call(
            OC_EOS_SET_DEVICE_PROP_VALUE_EX,
            &[],
            PtpData::Out(&data),
            TIMEOUT,
        )?;
        self.props.set_data(prop, v.to_le_bytes().to_vec());
        Ok(())
    }

    fn set_u32_if(&mut self, prop: u32, v: u32) -> Result<()> {
        if self.props.u32(prop) == Some(v) {
            return Ok(());
        }
        self.set_u32(prop, v)
    }

    fn format_prop(&self) -> Option<u32> {
        [DP_IMAGE_FORMAT, DP_IMAGE_FORMAT_SD, DP_IMAGE_FORMAT_CF]
            .into_iter()
            .find(|p| self.props.has(*p))
    }

    fn set_quality(&mut self, q: &ImageQuality) -> Result<()> {
        let Some(prop) = self.format_prop() else {
            return Err(DeviceError::NotSupported(
                tr!("De camera meldt geen beeldformaat").to_string(),
            ));
        };
        let payload = q.encode();
        let data = encode_set(prop, &payload);
        self.s.call(
            OC_EOS_SET_DEVICE_PROP_VALUE_EX,
            &[],
            PtpData::Out(&data),
            TIMEOUT,
        )?;
        self.props.set_data(prop, payload);
        Ok(())
    }

    fn quality(&self) -> Option<ImageQuality> {
        self.format_prop().and_then(|p| self.props.quality(p))
    }

    /// Beeldformaat volgens de keuze (RAW voor astro).
    fn ensure_format(&mut self) -> Result<()> {
        let Some(q) = self.quality() else {
            return Ok(());
        };
        let policy = self.opts.format;
        if policy.accepts(&q) {
            return Ok(());
        }
        self.set_quality(&policy.quality())
    }

    fn mode_dial(&self) -> Option<ModeDial> {
        self.props
            .u32(DP_AE_MODE_DIAL)
            .or_else(|| self.props.u32(DP_AUTO_EXPOSURE_MODE))
            .map(ModeDial::from_code)
    }

    fn iso_list(&self) -> Vec<u32> {
        match self.props.allowed_ints(DP_ISO) {
            Some(v) if !v.is_empty() => v.to_vec(),
            _ => iso_list_6d(),
        }
    }

    fn shutter_allowed(&self) -> Vec<u32> {
        self.props
            .allowed_ints(DP_SHUTTER_SPEED)
            .map(|v| v.to_vec())
            .unwrap_or_default()
    }

    fn destination(&self) -> Option<Destination> {
        match self.props.u32(DP_CAPTURE_DESTINATION)? {
            DEST_HOST => Some(Destination::Computer),
            DEST_BOTH => Some(Destination::Both),
            _ => Some(Destination::Card),
        }
    }

    fn card_value(&self) -> u32 {
        self.props
            .allowed_ints(DP_CAPTURE_DESTINATION)
            .and_then(|v| {
                v.iter()
                    .copied()
                    .find(|x| *x != DEST_HOST && *x != DEST_BOTH)
            })
            .unwrap_or(DEST_CARD)
    }

    fn apply_destination(&mut self) -> Result<()> {
        if !self.props.has(DP_CAPTURE_DESTINATION) {
            return Ok(());
        }
        let v = match self.opts.destination {
            Destination::Computer => DEST_HOST,
            Destination::Card => self.card_value(),
            Destination::Both => {
                let offered = self
                    .props
                    .allowed_ints(DP_CAPTURE_DESTINATION)
                    .is_some_and(|v| v.contains(&DEST_BOTH));
                if !offered {
                    return Err(DeviceError::NotSupported(
                        tr!("Deze camera kan niet tegelijk op kaart en computer opslaan")
                            .to_string(),
                    ));
                }
                DEST_BOTH
            }
        };
        self.set_u32_if(DP_CAPTURE_DESTINATION, v)?;
        if v != self.card_value() {
            self.announce_host_space();
        }
        Ok(())
    }

    /// Vertel de camera dat er ruimte op de computer is (anders weigert hij bij "computer").
    fn announce_host_space(&mut self) {
        if !self.s.supports(OC_EOS_PC_HDD_CAPACITY) {
            return;
        }
        let r = self.s.call_any(
            OC_EOS_PC_HDD_CAPACITY,
            &PC_HDD_CAPACITY_ARGS,
            PtpData::None,
            TIMEOUT,
        );
        if let Ok(r) = r {
            if r.code != RC_OK && r.code != RC_DEVICE_BUSY {
                self.warning = Some(response_error(r.code, OC_EOS_PC_HDD_CAPACITY).to_string());
            }
        }
    }

    fn mirror_lockup(&self) -> Option<bool> {
        self.props.u32(DP_MIRROR_UP_SETTING).map(|v| v != 0)
    }

    fn lock_ui(&mut self) {
        if self.opts.ui_lock
            && !self.ui_locked
            && self.s.supports(OC_EOS_SET_UI_LOCK)
            && self.s.simple(OC_EOS_SET_UI_LOCK, &[]).is_ok()
        {
            self.ui_locked = true;
        }
    }

    fn unlock_ui(&mut self) {
        if self.ui_locked {
            let _ = self.s.simple(OC_EOS_RESET_UI_LOCK, &[]);
            self.ui_locked = false;
        }
    }

    // ── verbinden ──

    fn connect(&mut self) -> Result<()> {
        self.connected = false;
        self.s.open()?;
        if !self.s.supports(OC_EOS_GET_EVENT) || !self.s.supports(OC_EOS_SET_REMOTE_MODE) {
            let model = self.s.info.model.clone();
            self.s.close();
            return Err(DeviceError::NotSupported(tr!(
                "{model} kent de Canon EOS-opdrachten niet (geen EOS of te oud)",
                model = if model.is_empty() {
                    "?".to_string()
                } else {
                    model
                }
            )));
        }
        self.props.clear();
        self.objects.clear();
        self.phase = Phase::Idle;
        self.job = None;
        self.live_view = None;
        self.ui_locked = false;
        self.camera_status = None;
        self.timer_gen += 1;
        self.s.simple(OC_EOS_SET_REMOTE_MODE, &[1])?;
        self.s.simple(OC_EOS_SET_EVENT_MODE, &[1])?;
        // de camera meldt eerst al zijn eigenschappen, soms verspreid over een paar keer
        self.drain_events(10)?;
        if !self.props.has(DP_SHUTTER_SPEED) && !self.props.has(DP_ISO) {
            // geen overzicht gekregen (stond de gebeurtenismodus nog aan van een vorige
            // sessie?): modus uit en weer aan
            self.s.simple(OC_EOS_SET_EVENT_MODE, &[0])?;
            self.s.simple(OC_EOS_SET_EVENT_MODE, &[1])?;
            self.drain_events(10)?;
        }
        self.model = model_spec(&self.s.info.model);
        self.connected = true;
        self.warning = None;
        if let Err(e) = self.ensure_format() {
            self.warning = Some(tr!("Beeldformaat niet gezet: {e}", e = e));
        }
        self.apply_destination()?;
        self.drain_events(3)?;
        self.last_keepalive = self.now();
        Ok(())
    }

    fn disconnect(&mut self) {
        self.timer_gen += 1;
        if self.connected && self.s.is_open() {
            if self.live_view.is_some() {
                let _ = self.live_view_stop();
            }
            if matches!(self.phase, Phase::Bulb { .. }) {
                let _ = self.end_bulb();
            }
            self.unlock_ui();
            // camera weer zelfstandig laten opslaan
            if self.props.u32(DP_CAPTURE_DESTINATION) == Some(DEST_HOST) {
                let card = self.card_value();
                let _ = self.set_u32(DP_CAPTURE_DESTINATION, card);
            }
            let _ = self.pump();
            let _ = self.s.simple(OC_EOS_SET_REMOTE_MODE, &[0]);
            let _ = self.s.simple(OC_EOS_SET_EVENT_MODE, &[0]);
        }
        self.s.close();
        self.connected = false;
        self.phase = Phase::Idle;
        self.job = None;
    }

    // ── ontspannen ──

    fn bulb_release(&self) -> Result<Release> {
        let pair =
            self.s.supports(OC_EOS_REMOTE_RELEASE_ON) && self.s.supports(OC_EOS_REMOTE_RELEASE_OFF);
        let ops = self.s.supports(OC_EOS_BULB_START) && self.s.supports(OC_EOS_BULB_END);
        match self.opts.bulb_method {
            BulbMethod::Auto if pair => Ok(Release::Pair),
            BulbMethod::Auto if ops => Ok(Release::BulbOps),
            BulbMethod::RemoteRelease if pair => Ok(Release::Pair),
            BulbMethod::BulbStartEnd if ops => Ok(Release::BulbOps),
            _ => Err(DeviceError::NotSupported(
                tr!("Deze camera kent geen bulbopdracht over USB").to_string(),
            )),
        }
    }

    fn timed_release(&self) -> Result<Release> {
        if self.s.supports(OC_EOS_REMOTE_RELEASE_ON) && self.s.supports(OC_EOS_REMOTE_RELEASE_OFF) {
            Ok(Release::Pair)
        } else if self.s.supports(OC_EOS_REMOTE_RELEASE) {
            Ok(Release::Legacy)
        } else {
            Err(DeviceError::NotSupported(
                tr!("Deze camera kent geen ontspanopdracht over USB").to_string(),
            ))
        }
    }

    /// Opdracht die ook in param 1 een foutcode kan geven (BulbStart/End, RemoteRelease).
    fn release_op(&mut self, op: u16, params: &[u32]) -> Result<()> {
        let r = self.s.call(op, params, PtpData::None, TIMEOUT_RELEASE)?;
        if let Some(&p) = r.params.first() {
            if op == OC_EOS_REMOTE_RELEASE {
                return match p {
                    0 => Ok(()),
                    1 => Err(DeviceError::Driver {
                        code: 1,
                        message: tr!("De camera ontspant niet: geen scherpstelling? Zet de lens of camera op handmatig scherpstellen (MF).").to_string(),
                    }),
                    3 => Err(DeviceError::Driver {
                        code: 3,
                        message: tr!("De camera ontspant niet: spiegel nog omhoog?").to_string(),
                    }),
                    7 | 8 => Err(DeviceError::Driver {
                        code: p as i32,
                        message: tr!("De camera ontspant niet: kaart vol of beveiligd").to_string(),
                    }),
                    p if p & 0x7000 == 0x2000 && p != RC_OK as u32 => {
                        Err(response_error(p as u16, op))
                    }
                    p => Err(DeviceError::Driver {
                        code: p as i32,
                        message: tr!("De camera ontspant niet (code {p})", p = p),
                    }),
                };
            }
            if p & 0x7000 == 0x2000 && p != RC_OK as u32 {
                return Err(response_error(p as u16, op));
            }
        }
        Ok(())
    }

    fn press(&mut self, release: Release) -> Result<()> {
        match release {
            Release::Pair => {
                self.release_op(OC_EOS_REMOTE_RELEASE_ON, &[RELEASE_HALF, RELEASE_NO_AF])?;
                if let Err(e) =
                    self.release_op(OC_EOS_REMOTE_RELEASE_ON, &[RELEASE_FULL, RELEASE_NO_AF])
                {
                    let _ = self.release_op(OC_EOS_REMOTE_RELEASE_OFF, &[RELEASE_HALF]);
                    return Err(e);
                }
                Ok(())
            }
            Release::BulbOps => self.release_op(OC_EOS_BULB_START, &[]),
            Release::Legacy => self.release_op(OC_EOS_REMOTE_RELEASE, &[]),
        }
    }

    fn unpress(&mut self, release: Release) -> Result<()> {
        match release {
            Release::Pair => {
                let a = self.release_op(OC_EOS_REMOTE_RELEASE_OFF, &[RELEASE_FULL]);
                let b = self.release_op(OC_EOS_REMOTE_RELEASE_OFF, &[RELEASE_HALF]);
                a.and(b)
            }
            Release::BulbOps => self.release_op(OC_EOS_BULB_END, &[]),
            Release::Legacy => Ok(()),
        }
    }

    /// Een volledige klik: indrukken en loslaten (met de sluitertijd van de camera, of om
    /// de spiegel op te klappen).
    fn click(&mut self, release: Release) -> Result<()> {
        self.press(release)?;
        self.unpress(release)
    }

    /// Open de sluiter voor de lopende opdracht.
    fn open_shutter(&mut self) -> Result<()> {
        let Some(job) = self.job.clone() else {
            return Ok(());
        };
        match job.timed {
            None => {
                self.press(job.release)?;
                let start = self.now();
                let start_utc = self.clock().utc();
                if let Some(j) = self.job.as_mut() {
                    j.start = Some(start);
                    j.start_utc = Some(start_utc);
                }
                self.phase = Phase::Bulb {
                    end: start + Duration::from_secs_f64(job.exp.seconds.max(0.0)),
                };
            }
            Some(code) => {
                let start = self.now();
                let start_utc = self.clock().utc();
                self.click(job.release)?;
                if let Some(j) = self.job.as_mut() {
                    j.start = Some(start);
                    j.start_utc = Some(start_utc);
                }
                let secs = shutter_seconds(code).unwrap_or(job.exp.seconds);
                self.phase = Phase::Timed {
                    end: start + Duration::from_secs_f64(secs),
                };
            }
        }
        Ok(())
    }

    fn end_bulb(&mut self) -> Result<()> {
        let end = self.now();
        let release = self.job.as_ref().map_or(Release::Pair, |j| j.release);
        if let Some(j) = self.job.as_mut() {
            j.end = Some(end);
        }
        self.enter_reading();
        self.unpress(release)
    }

    fn enter_reading(&mut self) {
        let extra = self.job.as_ref().map_or(0.0, |j| j.exp.seconds.max(0.0));
        self.phase = Phase::Reading {
            deadline: self.now() + self.opts.object_timeout + Duration::from_secs_f64(extra),
        };
    }

    /// Alleen de tijdgebonden stappen (spiegel → belichten, bulb → dicht). Ook voor de
    /// timerdraad.
    fn tick_timing(&mut self) -> Result<()> {
        let now = self.now();
        match self.phase.clone() {
            Phase::MirrorUp { at } if now >= at => {
                if let Err(e) = self.open_shutter() {
                    self.fail(e.to_string());
                    return Err(e);
                }
            }
            Phase::Bulb { end } if now >= end => {
                if let Err(e) = self.end_bulb() {
                    self.fail(e.to_string());
                    return Err(e);
                }
            }
            Phase::Timed { end } if now >= end => {
                self.enter_reading();
            }
            _ => {}
        }
        Ok(())
    }

    fn fail(&mut self, msg: String) {
        self.unlock_ui();
        self.phase = Phase::Failed(msg);
    }

    /// Volgende moment waarop de timerdraad iets moet doen.
    fn next_deadline(&self) -> Option<Duration> {
        match self.phase {
            Phase::MirrorUp { at } => Some(at),
            Phase::Bulb { end } => Some(end),
            _ => None,
        }
    }

    /// Alles na een statusvraag: tijd, binnengekomen beelden, verlopen wachttijd.
    fn tick(&mut self) -> Result<()> {
        self.tick_timing()?;
        let waiting = matches!(
            self.phase,
            Phase::Timed { .. } | Phase::Reading { .. } | Phase::Bulb { .. }
        );
        // het RAW-beeld van de lopende opdracht
        if waiting && self.job.is_some() {
            if let Some(i) = self.pick_raw() {
                let obj = self.objects.remove(i).expect("index");
                if matches!(self.phase, Phase::Bulb { .. }) {
                    // beeld terwijl wij nog open denken: de camera sloot zelf
                    let now = self.now();
                    if let Some(j) = self.job.as_mut() {
                        j.end = Some(now);
                    }
                }
                self.unlock_ui();
                if self.job.as_ref().is_some_and(|j| j.discard) {
                    self.drop_object(&obj);
                    self.job = None;
                    self.phase = Phase::Idle;
                } else {
                    self.phase = Phase::Ready(obj);
                }
            }
        }
        // overige verzoeken om over te dragen (JPEG, een druk op de knop van de camera):
        // ophalen en weggooien, anders blijft de camera erop wachten
        let mut keep = VecDeque::new();
        while let Some(o) = self.objects.pop_front() {
            let ours = waiting && o.is_raw();
            if ours {
                keep.push_back(o);
            } else if o.transfer {
                self.drop_object(&o);
            }
        }
        self.objects = keep;
        if let Phase::Reading { deadline } = self.phase {
            if self.now() > deadline {
                self.fail(tr!("Geen beeld van de camera ontvangen na de belichting").to_string());
            }
        }
        Ok(())
    }

    fn pick_raw(&self) -> Option<usize> {
        // werkgeheugen gaat voor (de camera wacht erop), dan de kaart
        self.objects
            .iter()
            .position(|o| o.is_raw() && o.transfer)
            .or_else(|| self.objects.iter().position(|o| o.is_raw()))
    }

    /// Een object dat we niet willen: bij een overdrachtsverzoek ophalen en afronden.
    fn drop_object(&mut self, o: &ObjectRef) {
        if !o.transfer {
            return;
        }
        let mut off = 0u64;
        let chunk = self.opts.chunk_size.max(512) as u64;
        while off < o.size {
            let n = chunk.min(o.size - off) as u32;
            match self.read_chunk(o.handle, off as u32, n) {
                Ok(d) if !d.is_empty() => off += d.len() as u64,
                _ => break,
            }
        }
        let _ = self.s.simple(OC_EOS_TRANSFER_COMPLETE, &[o.handle]);
    }

    fn read_chunk(&mut self, handle: u32, offset: u32, len: u32) -> Result<Vec<u8>> {
        if self.s.supports(OC_GET_PARTIAL_OBJECT) {
            Ok(self
                .s
                .call(
                    OC_GET_PARTIAL_OBJECT,
                    &[handle, offset, len],
                    PtpData::In,
                    TIMEOUT_DATA,
                )?
                .data)
        } else if self.s.supports(OC_EOS_GET_PARTIAL_OBJECT) {
            Ok(self
                .s
                .call(
                    OC_EOS_GET_PARTIAL_OBJECT,
                    &[handle, offset, len],
                    PtpData::In,
                    TIMEOUT_DATA,
                )?
                .data)
        } else {
            let d = self
                .s
                .call(OC_GET_OBJECT, &[handle], PtpData::In, TIMEOUT_DATA * 4)?
                .data;
            Ok(d.get(offset as usize..)
                .map(|s| s.to_vec())
                .unwrap_or_default())
        }
    }

    // ── live view ──

    fn live_view_start(&mut self) -> Result<()> {
        self.ensure_connected()?;
        if !matches!(self.phase, Phase::Idle | Phase::Ready(_) | Phase::Failed(_)) {
            return Err(invalid(tr!("Geen live view tijdens een belichting")));
        }
        if !self.s.supports(OC_EOS_GET_VIEWFINDER_DATA) {
            return Err(DeviceError::NotSupported(
                tr!("Deze camera kent geen live view over USB").to_string(),
            ));
        }
        if self.props.has(DP_EVF_MODE) {
            let _ = self.set_u32_if(DP_EVF_MODE, 1);
        }
        let before = self.props.u32(DP_EVF_OUTPUT_DEVICE).unwrap_or(0);
        if before & EVF_OUT_PC == 0 {
            self.set_u32(DP_EVF_OUTPUT_DEVICE, EVF_OUT_PC)?;
        }
        self.live_view = Some(before);
        Ok(())
    }

    fn live_view_stop(&mut self) -> Result<()> {
        let Some(before) = self.live_view.take() else {
            return Ok(());
        };
        self.ensure_connected()?;
        let restore = if before & EVF_OUT_PC != 0 { 0 } else { before };
        self.set_u32(DP_EVF_OUTPUT_DEVICE, restore)
    }

    fn live_view_frame(&mut self) -> Result<Vec<u8>> {
        self.ensure_connected()?;
        if self.live_view.is_none() {
            return Err(invalid(tr!("Live view staat uit")));
        }
        for attempt in 0..6 {
            let r = self.s.call_any(
                OC_EOS_GET_VIEWFINDER_DATA,
                &[VIEWFINDER_ARG, 0, 0],
                PtpData::In,
                TIMEOUT,
            )?;
            match r.code {
                RC_OK => {
                    return liveview::parse_viewfinder(&r.data).jpeg.ok_or_else(|| {
                        DeviceError::Io(tr!("Geen beeld in het zoekerantwoord").to_string())
                    })
                }
                RC_EOS_NOT_READY if attempt < 5 => {
                    self.clock()
                        .sleep(Duration::from_millis(50 * (attempt + 1)));
                }
                c => return Err(response_error(c, OC_EOS_GET_VIEWFINDER_DATA)),
            }
        }
        Err(DeviceError::Timeout(
            tr!("De camera is nog niet klaar").to_string(),
        ))
    }

    fn state(&self) -> CanonState {
        let iso = self.props.u32(DP_ISO);
        let shutter = self.props.u32(DP_SHUTTER_SPEED);
        CanonState {
            connected: self.connected && self.s.is_open(),
            model: self.s.info.model.clone(),
            serial: self.s.info.serial_number.clone(),
            firmware: self.s.info.device_version.clone(),
            lens: self.props.string(DP_LENS_NAME).filter(|s| !s.is_empty()),
            iso,
            iso_label: iso.map(iso_label),
            iso_allowed: self.iso_list(),
            shutter,
            shutter_label: shutter.map(shutter_label),
            shutter_allowed: self.shutter_allowed(),
            aperture: self.props.u32(DP_APERTURE).and_then(aperture_value),
            mode_dial: self.mode_dial(),
            drive_mode: self.props.u32(DP_DRIVE_MODE),
            quality: self.quality(),
            destination: self.destination(),
            battery_pct: self.props.u32(DP_BATTERY_POWER).and_then(battery_pct),
            available_shots: self.props.u32(DP_AVAILABLE_SHOTS),
            mirror_lockup: self.mirror_lockup(),
            live_view: self.live_view.is_some(),
            bulb_release: self.bulb_release().ok(),
            warning: self.warning.clone(),
            download: None,
        }
    }
}

// ───────────────────────────── Gedeelde toegang ─────────────────────────────

/// Gedeelde toegang tot één Canon-camera voor instellingen en live view. Klonen deelt
/// dezelfde sessie; elke opdracht is ondeelbaar.
#[derive(Clone)]
pub struct CanonControl {
    shared: Arc<Mutex<Shared>>,
    progress: Arc<Progress>,
}

impl CanonControl {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> CanonState {
        let mut st = self.lock().state();
        st.download = self.download_progress();
        st
    }

    pub fn device_info(&self) -> PtpDeviceInfo {
        self.lock().s.info.clone()
    }

    pub fn options(&self) -> CanonOptions {
        self.lock().opts.clone()
    }

    /// Nieuwe keuzes; opslagbestemming en beeldformaat worden meteen toegepast.
    pub fn set_options(&self, o: CanonOptions) -> Result<()> {
        let mut sh = self.lock();
        let changed_dest = sh.opts.destination != o.destination;
        let changed_fmt = sh.opts.format != o.format;
        sh.opts = o;
        if sh.ensure_connected().is_ok() {
            if changed_dest {
                sh.apply_destination()?;
            }
            if changed_fmt {
                sh.ensure_format()?;
            }
        }
        Ok(())
    }

    /// Haal nieuwe gebeurtenissen op.
    pub fn refresh(&self) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        sh.pump().map(|_| ())
    }

    /// Zet een eigenschap rechtstreeks (geheel getal).
    pub fn set_property(&self, prop: u32, value: u32) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        sh.set_u32(prop, value)
    }

    /// ISO als getal (`None` = automatisch).
    pub fn set_iso(&self, iso: Option<u32>) -> Result<()> {
        let code = match iso {
            None => ISO_AUTO,
            Some(v) => iso_code(v).ok_or_else(|| invalid(tr!("ISO {v} bestaat niet", v = v)))?,
        };
        let mut sh = self.lock();
        sh.ensure_connected()?;
        let allowed = sh.iso_list();
        if !allowed.contains(&code) {
            return Err(invalid(tr!(
                "ISO {v} kan nu niet (staat de uitgebreide ISO aan in het menu?)",
                v = iso_label(code)
            )));
        }
        sh.set_u32_if(DP_ISO, code)
    }

    /// Sluitertijd van de camera (code uit [`props::SHUTTER_TABLE`] of bulb).
    pub fn set_shutter(&self, code: u32) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        let allowed = sh.shutter_allowed();
        if !allowed.is_empty() && !allowed.contains(&code) {
            return Err(invalid(tr!(
                "Sluitertijd {t} kan nu niet in deze stand van de modusknop",
                t = shutter_label(code)
            )));
        }
        sh.set_u32_if(DP_SHUTTER_SPEED, code)
    }

    pub fn set_format(&self, f: FormatPolicy) -> Result<()> {
        let mut o = self.options();
        o.format = f;
        self.set_options(o)
    }

    pub fn set_destination(&self, d: Destination) -> Result<()> {
        let mut o = self.options();
        o.destination = d;
        self.set_options(o)
    }

    /// Transportstand (zie [`props::drive_mode_label`]; 0 = enkel beeld).
    pub fn set_drive_mode(&self, code: u32) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        sh.set_u32_if(DP_DRIVE_MODE, code)
    }

    /// Spiegelvergrendeling aan of uit. Niet elke camera laat dit over USB zetten; dan
    /// moet het in het menu (bij de 6D: C.Fn).
    pub fn set_mirror_lockup(&self, on: bool) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        if !sh.props.has(DP_MIRROR_UP_SETTING) {
            return Err(DeviceError::NotSupported(
                tr!("Spiegelvergrendeling is niet over USB te zetten; gebruik het menu van de camera").to_string(),
            ));
        }
        sh.set_u32_if(DP_MIRROR_UP_SETTING, on as u32).map_err(|e| {
            invalid(tr!(
                "Spiegelvergrendeling niet gezet ({e}); gebruik het menu van de camera",
                e = e
            ))
        })
    }

    /// Klok van de camera zetten. Met UTC-eigenschap UTC, anders de plaatselijke tijd van
    /// deze computer (zoals de camera hem toont).
    pub fn set_datetime(&self, t: DateTime<Utc>) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        if sh.props.has(DP_UTC_TIME) {
            sh.set_u32(DP_UTC_TIME, t.timestamp().max(0) as u32)
        } else {
            let local = t.with_timezone(&chrono::Local).naive_local();
            sh.set_u32(DP_CAMERA_TIME, local.and_utc().timestamp().max(0) as u32)
        }
    }

    /// Stuur nu "blijf aan".
    pub fn keep_alive(&self) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        if sh.s.supports(OC_EOS_KEEP_DEVICE_ON) {
            sh.s.simple(OC_EOS_KEEP_DEVICE_ON, &[])?;
            sh.last_keepalive = sh.now();
        }
        Ok(())
    }

    pub fn live_view_start(&self) -> Result<()> {
        self.lock().live_view_start()
    }

    pub fn live_view_stop(&self) -> Result<()> {
        self.lock().live_view_stop()
    }

    /// Eén zoekerbeeld als JPEG.
    pub fn live_view_frame(&self) -> Result<Vec<u8>> {
        self.lock().live_view_frame()
    }

    pub fn live_view_zoom(&self, z: LiveViewZoom) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        if sh.live_view.is_none() {
            return Err(invalid(tr!("Live view staat uit")));
        }
        sh.s.simple(OC_EOS_ZOOM, &[z.code()])
    }

    /// Positie van het vergrote deel (sensorpixels, linksboven).
    pub fn live_view_zoom_position(&self, x: u32, y: u32) -> Result<()> {
        let mut sh = self.lock();
        sh.ensure_connected()?;
        if sh.live_view.is_none() {
            return Err(invalid(tr!("Live view staat uit")));
        }
        sh.s.simple(OC_EOS_ZOOM_POSITION, &[x, y])
    }

    /// Voortgang van de lopende download: (gehad, totaal) in bytes.
    pub fn download_progress(&self) -> Option<(u64, u64)> {
        self.progress.active.load(Ordering::Relaxed).then(|| {
            (
                self.progress.done.load(Ordering::Relaxed),
                self.progress.total.load(Ordering::Relaxed),
            )
        })
    }

    /// Het laatst opgehaalde originele bestand (ook als ontcijferen mislukte).
    pub fn last_file(&self) -> Option<RawFile> {
        self.lock().last_file.clone()
    }

    /// Haal een object in blokken op; het slot gaat tussen de blokken open.
    fn fetch(&self, o: &ObjectRef) -> Result<Vec<u8>> {
        let chunk = self.lock().opts.chunk_size.max(512);
        self.progress.total.store(o.size, Ordering::Relaxed);
        self.progress.done.store(0, Ordering::Relaxed);
        self.progress.active.store(true, Ordering::Relaxed);
        let mut out = Vec::with_capacity(o.size as usize);
        let r = (|| {
            while (out.len() as u64) < o.size {
                let want = (o.size - out.len() as u64).min(chunk as u64) as u32;
                let d = self.lock().read_chunk(o.handle, out.len() as u32, want)?;
                if d.is_empty() {
                    return Err(DeviceError::Io(
                        tr!("De camera stuurde het beeld niet volledig").to_string(),
                    ));
                }
                out.extend_from_slice(&d);
                self.progress
                    .done
                    .store(out.len() as u64, Ordering::Relaxed);
            }
            Ok(())
        })();
        self.progress.active.store(false, Ordering::Relaxed);
        r?;
        out.truncate(o.size as usize);
        Ok(out)
    }
}

// ───────────────────────────── De camera ─────────────────────────────

/// Driver voor een Canon EOS over PTP.
pub struct CanonCamera {
    ctl: CanonControl,
}

impl std::ops::Deref for CanonCamera {
    type Target = CanonControl;
    fn deref(&self) -> &CanonControl {
        &self.ctl
    }
}

impl CanonCamera {
    /// Camera op een eigen transport, met de echte klok.
    pub fn new(transport: Box<dyn PtpTransport>) -> Self {
        Self::with_clock(transport, Arc::new(RealClock::default()))
    }

    /// Camera op een eigen transport en klok (tests: dezelfde klok als [`FakeEos`]).
    pub fn with_clock(transport: Box<dyn PtpTransport>, clock: Arc<dyn Clock>) -> Self {
        Self {
            ctl: CanonControl {
                shared: Arc::new(Mutex::new(Shared {
                    s: Session::new(transport, clock),
                    props: PropTable::default(),
                    opts: CanonOptions::default(),
                    connected: false,
                    model: None,
                    camera_status: None,
                    phase: Phase::Idle,
                    job: None,
                    objects: VecDeque::new(),
                    last_keepalive: Duration::ZERO,
                    live_view: None,
                    ui_locked: false,
                    frame_dims: None,
                    bayer: (0, 0),
                    warning: None,
                    timer_gen: 0,
                    last_file: None,
                    downloading: false,
                })),
                progress: Arc::new(Progress::default()),
            },
        }
    }

    /// Camera met dit id uit [`list_cameras`], via het transport van dit platform (Windows:
    /// WPD; elders rechtstreeks USB). Een van de [`DEMO_IDS`] geeft de nagebootste camera.
    pub fn open(id: &str) -> Self {
        if is_demo_id(id) {
            return Self::new(Box::new(demo_fake()));
        }
        #[cfg(windows)]
        let t: Box<dyn PtpTransport> = Box::new(crate::ptp::wpd::WpdTransport::new(id));
        #[cfg(not(windows))]
        let t: Box<dyn PtpTransport> = Box::new(crate::ptp::usb::UsbTransport::new(id));
        Self::new(t)
    }

    pub fn with_options(self, o: CanonOptions) -> Self {
        self.ctl.lock().opts = o;
        self
    }

    /// Een kloon van de gedeelde toegang, voor instellingen en live view.
    pub fn control(&self) -> CanonControl {
        self.ctl.clone()
    }

    fn spawn_timer(&self) {
        let (gen, clock) = {
            let sh = self.ctl.lock();
            (sh.timer_gen, sh.clock())
        };
        if !clock.is_real() {
            return;
        }
        let ctl = self.ctl.clone();
        std::thread::Builder::new()
            .name("canon-bulb".into())
            .spawn(move || loop {
                let next = {
                    let sh = ctl.lock();
                    if sh.timer_gen != gen {
                        return;
                    }
                    match sh.next_deadline() {
                        Some(t) => t,
                        None => return,
                    }
                };
                let now = clock.now();
                if next > now {
                    clock.sleep((next - now).min(Duration::from_millis(50)));
                    continue;
                }
                let mut sh = ctl.lock();
                if sh.timer_gen != gen {
                    return;
                }
                let _ = sh.tick_timing();
            })
            .ok();
    }

    fn start(&mut self, e: &Exposure) -> Result<bool> {
        let mut sh = self.ctl.lock();
        sh.ensure_connected()?;
        match &sh.phase {
            Phase::Idle | Phase::Failed(_) => {}
            Phase::Ready(o) => {
                let o = o.clone();
                sh.drop_object(&o);
            }
            _ => return Err(invalid(tr!("De camera is al bezig met een belichting"))),
        }
        sh.phase = Phase::Idle;
        sh.job = None;
        if e.bin > 1 {
            return Err(invalid(tr!("Een DSLR kent geen binning; kies binning 1")));
        }
        if !(e.seconds > 0.0 && e.seconds.is_finite()) {
            return Err(invalid(tr!("Belichtingstijd moet groter dan 0 zijn")));
        }
        if sh.live_view.is_some() {
            sh.live_view_stop()?;
        }
        sh.pump()?;
        // ISO
        let isos = sh.iso_list();
        let iso_index = match e.gain {
            Some(i) => {
                let code = *isos
                    .get(i.max(0) as usize)
                    .ok_or_else(|| invalid(tr!("ISO-keuze {i} bestaat niet", i = i)))?;
                sh.set_u32_if(DP_ISO, code)?;
                Some(i)
            }
            None => sh
                .props
                .u32(DP_ISO)
                .and_then(|c| isos.iter().position(|x| *x == c))
                .map(|p| p as i32),
        };
        // tijd: met de sluitertijd van de camera of bulb
        let dial = sh.mode_dial();
        let allowed = sh.shutter_allowed();
        let timed = match dial {
            Some(ModeDial::Bulb) => None,
            Some(ModeDial::Manual) | None => {
                let exact = shutter_code_for(e.seconds, &allowed);
                if sh.opts.always_bulb && e.seconds >= 1.0 {
                    None
                } else if e.seconds <= 30.5 && exact.is_some() {
                    exact
                } else if e.seconds < 1.0 {
                    let (c, s) = shutter_nearest(e.seconds, &allowed)
                        .ok_or_else(|| invalid(tr!("Geen sluitertijd beschikbaar")))?;
                    sh.warning = Some(tr!(
                        "Sluitertijd {t} gebruikt (dichtstbij {s} s)",
                        t = shutter_label(c),
                        s = format!("{s:.4}")
                    ));
                    Some(c)
                } else {
                    None
                }
            }
            Some(other) => {
                return Err(invalid(tr!(
                    "Zet de modusknop van de camera op M of B (nu {m})",
                    m = other.label()
                )))
            }
        };
        let release = match timed {
            Some(code) => {
                sh.set_u32_if(DP_SHUTTER_SPEED, code)?;
                sh.timed_release()?
            }
            None => {
                if dial != Some(ModeDial::Bulb) {
                    let bulb = [SHUTTER_BULB, SHUTTER_BULB_OLD]
                        .into_iter()
                        .find(|c| allowed.contains(c));
                    match bulb {
                        Some(c) => sh.set_u32_if(DP_SHUTTER_SPEED, c)?,
                        None => {
                            return Err(invalid(tr!(
                                "Voor {s} s is bulb nodig: zet de modusknop van de camera op B",
                                s = e.seconds
                            )))
                        }
                    }
                }
                sh.bulb_release()?
            }
        };
        sh.ensure_format()?;
        if sh.props.u32(DP_CAPTURE_DESTINATION) == Some(DEST_HOST)
            && sh.props.u32(DP_AVAILABLE_SHOTS).unwrap_or(0) < 100
        {
            sh.announce_host_space();
        }
        let mlu = sh.mirror_lockup() == Some(true);
        if mlu && release == Release::BulbOps {
            return Err(DeviceError::NotSupported(tr!(
                "Spiegelvergrendeling werkt niet met BulbStart; zet hem uit in het menu van de camera"
            ).to_string()));
        }
        sh.objects.clear();
        sh.job = Some(Job {
            exp: e.clone(),
            timed,
            release,
            start: None,
            start_utc: None,
            end: None,
            discard: false,
            iso_index,
        });
        sh.lock_ui();
        let r = if mlu {
            sh.click(release).map(|_| {
                let at = sh.now() + sh.opts.mirror_settle;
                sh.phase = Phase::MirrorUp { at };
            })
        } else {
            sh.open_shutter()
        };
        if let Err(err) = r {
            sh.unlock_ui();
            sh.job = None;
            sh.phase = Phase::Idle;
            return Err(err);
        }
        sh.timer_gen += 1;
        Ok(sh.next_deadline().is_some())
    }

    fn to_frame(&self, bytes: Vec<u8>, obj: &ObjectRef, job: &Job) -> Result<Frame> {
        let bytes = Arc::new(bytes);
        let file = RawFile {
            extension: obj.extension(),
            bytes: bytes.clone(),
        };
        self.ctl.lock().last_file = Some(file.clone());
        if obj.format != OFC_CANON_CR2 && obj.extension() != "cr2" {
            return Err(DeviceError::NotSupported(tr!(
                "Alleen CR2 wordt ontcijferd (kreeg {ext})",
                ext = obj.extension()
            )));
        }
        let (img, hdr) = nachtwacht_imaging::cr2::decode(&bytes)
            .map_err(|e| DeviceError::Io(tr!("CR2 van de camera onleesbaar: {e}", e = e)))?;
        let full_w = img.width as u32;
        let full_h = img.height as u32;
        let base = bayer_from_pattern(hdr.get("BAYERPAT").unwrap_or("RGGB"));
        let data: Vec<u16> = img
            .data
            .iter()
            .map(|v| (v * 65535.0).round().clamp(0.0, 65535.0) as u16)
            .collect();
        let (data, w, h, x0, y0) = crop(data, full_w, full_h, job.exp.subframe);
        let (model, pixel) = {
            let mut sh = self.ctl.lock();
            sh.frame_dims = Some((full_w, full_h));
            sh.bayer = base;
            (
                sh.s.info.model.clone(),
                sh.model.map_or(0.0, |m| m.pixel_um),
            )
        };
        Ok(Frame {
            width: w,
            height: h,
            channels: 1,
            data,
            sensor: SensorType::Rggb,
            bayer_offset: ((base.0 + (x0 % 2) as u8) % 2, (base.1 + (y0 % 2) as u8) % 2),
            exposure_s: job.measured_s(),
            start: job.start_utc.unwrap_or_else(Utc::now),
            light: job.exp.light,
            bin: 1,
            gain: job.iso_index,
            offset: None,
            temperature_c: None,
            pixel_um: (pixel, pixel),
            camera_name: model,
            raw_file: Some(file),
        })
    }
}

/// Bayer-patroon (linksboven) naar de verschuiving tot het rode pixel.
pub fn bayer_from_pattern(p: &str) -> (u8, u8) {
    match p.trim().to_ascii_uppercase().as_str() {
        "GRBG" => (1, 0),
        "GBRG" => (0, 1),
        "BGGR" => (1, 1),
        _ => (0, 0),
    }
}

/// Knip een deelbeeld (x, y, b, h) uit, binnen de randen. Geeft data, breedte, hoogte en de
/// gebruikte linkerbovenhoek.
pub fn crop(
    data: Vec<u16>,
    w: u32,
    h: u32,
    sub: Option<(u32, u32, u32, u32)>,
) -> (Vec<u16>, u32, u32, u32, u32) {
    let Some((x, y, sw, shh)) = sub else {
        return (data, w, h, 0, 0);
    };
    let x = x.min(w.saturating_sub(1));
    let y = y.min(h.saturating_sub(1));
    let sw = sw.clamp(1, w - x);
    let shh = shh.clamp(1, h - y);
    if (x, y, sw, shh) == (0, 0, w, h) {
        return (data, w, h, 0, 0);
    }
    let mut out = Vec::with_capacity((sw * shh) as usize);
    for row in y..y + shh {
        let s = (row * w + x) as usize;
        out.extend_from_slice(&data[s..s + sw as usize]);
    }
    (out, sw, shh, x, y)
}

impl Device for CanonCamera {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Camera
    }

    fn connect(&mut self) -> Result<()> {
        let mut sh = self.ctl.lock();
        if let Err(e) = sh.connect() {
            sh.s.close();
            sh.connected = false;
            return Err(e);
        }
        Ok(())
    }

    fn disconnect(&mut self) -> Result<()> {
        self.ctl.lock().disconnect();
        Ok(())
    }

    fn is_connected(&mut self) -> Result<bool> {
        let sh = self.ctl.lock();
        Ok(sh.connected && sh.s.is_open())
    }

    fn info(&mut self) -> Result<DeviceInfo> {
        let sh = self.ctl.lock();
        let i = &sh.s.info;
        Ok(DeviceInfo {
            name: if i.model.is_empty() {
                "Canon EOS".into()
            } else {
                i.model.clone()
            },
            description: tr!(
                "Canon EOS via PTP, serienummer {serial}, firmware {fw}",
                serial = i.serial_number,
                fw = i.device_version
            ),
            driver_info: tr!("Nightgazer Canon EOS-driver (PTP over USB)").to_string(),
            driver_version: env!("CARGO_PKG_VERSION").to_string(),
            interface_version: None,
        })
    }
}

impl Camera for CanonCamera {
    fn caps(&mut self) -> Result<CameraCaps> {
        let sh = self.ctl.lock();
        let spec = sh.model;
        let (w, h) = sh
            .frame_dims
            .or(spec.map(|m| (m.width, m.height)))
            .unwrap_or((0, 0));
        let pixel = spec.map_or(0.0, |m| m.pixel_um);
        let bits = spec.map_or(14, |m| m.bits);
        let shutters = sh.shutter_allowed();
        let min = shutters
            .iter()
            .filter_map(|c| shutter_seconds(*c))
            .fold(f64::INFINITY, f64::min);
        Ok(CameraCaps {
            width: w,
            height: h,
            pixel_um: (pixel, pixel),
            sensor: SensorType::Rggb,
            bayer_offset: sh.bayer,
            max_bin: 1,
            exposure_min_s: if min.is_finite() { min } else { 1.0 / 4000.0 },
            exposure_max_s: 7200.0,
            gain: GainMode::List(sh.iso_list().into_iter().map(iso_label).collect()),
            offset_range: None,
            can_abort: true,
            can_stop: true,
            can_cool: false,
            has_shutter: true,
            max_adu: (1u32 << bits) - 1,
            sensor_name: sh.s.info.model.clone(),
        })
    }

    fn status(&mut self) -> Result<CameraStatus> {
        let mut sh = self.ctl.lock();
        sh.ensure_connected()?;
        sh.pump()?;
        sh.tick()?;
        sh.keepalive();
        let now = sh.now();
        let job = sh.job.clone();
        let progress = |end_s: f64| {
            job.as_ref()
                .and_then(|j| j.start)
                .map(|s| (now.saturating_sub(s).as_secs_f64() / end_s.max(1e-3)).min(1.0))
        };
        let (state, prog) = match &sh.phase {
            _ if sh.downloading => (CameraState::Download, Some(1.0)),
            Phase::Idle | Phase::Ready(_) => (CameraState::Idle, None),
            Phase::MirrorUp { .. } => (CameraState::Waiting, Some(0.0)),
            Phase::Bulb { .. } | Phase::Timed { .. } => (
                CameraState::Exposing,
                progress(job.as_ref().map_or(1.0, |j| j.nominal_s())),
            ),
            Phase::Reading { .. } => (CameraState::Reading, Some(1.0)),
            Phase::Failed(_) => (CameraState::Error, None),
        };
        let isos = sh.iso_list();
        Ok(CameraStatus {
            state,
            progress: prog,
            image_ready: matches!(sh.phase, Phase::Ready(_)),
            temperature_c: None,
            cooler_on: None,
            cooler_power_pct: None,
            gain: sh
                .props
                .u32(DP_ISO)
                .and_then(|c| isos.iter().position(|x| *x == c))
                .map(|p| p as i32),
            offset: None,
            battery_pct: sh.props.u32(DP_BATTERY_POWER).and_then(battery_pct),
        })
    }

    fn start_exposure(&mut self, e: &Exposure) -> Result<()> {
        if self.start(e)? {
            self.spawn_timer();
        }
        Ok(())
    }

    fn abort_exposure(&mut self) -> Result<()> {
        let mut sh = self.ctl.lock();
        let r = match sh.phase.clone() {
            Phase::MirrorUp { .. } => {
                sh.timer_gen += 1;
                sh.job = None;
                sh.phase = Phase::Idle;
                if sh.s.supports(OC_EOS_RESET_MIRROR_LOCKUP) {
                    let _ = sh.s.simple(OC_EOS_RESET_MIRROR_LOCKUP, &[]);
                }
                Ok(())
            }
            Phase::Bulb { .. } => {
                sh.timer_gen += 1;
                if let Some(j) = sh.job.as_mut() {
                    j.discard = true;
                }
                sh.end_bulb()
            }
            Phase::Timed { .. } | Phase::Reading { .. } => {
                if let Some(j) = sh.job.as_mut() {
                    j.discard = true;
                }
                Ok(())
            }
            Phase::Ready(o) => {
                sh.drop_object(&o);
                sh.job = None;
                sh.phase = Phase::Idle;
                Ok(())
            }
            Phase::Idle | Phase::Failed(_) => {
                sh.phase = Phase::Idle;
                Ok(())
            }
        };
        sh.unlock_ui();
        r
    }

    fn stop_exposure(&mut self) -> Result<()> {
        let mut sh = self.ctl.lock();
        match sh.phase {
            Phase::Bulb { .. } => {
                sh.timer_gen += 1;
                sh.end_bulb()
            }
            Phase::MirrorUp { .. } => {
                // nog niet belicht: niets te bewaren
                drop(sh);
                self.abort_exposure()
            }
            // de camera regelt de tijd zelf; hij is zo klaar
            _ => Ok(()),
        }
    }

    fn download(&mut self) -> Result<Frame> {
        let (obj, job) = {
            let mut sh = self.ctl.lock();
            let Phase::Ready(o) = sh.phase.clone() else {
                return Err(invalid(tr!("Er is geen beeld klaar om op te halen")));
            };
            let Some(job) = sh.job.clone() else {
                return Err(invalid(tr!("Er is geen beeld klaar om op te halen")));
            };
            sh.downloading = true;
            (o, job)
        };
        let bytes = self.ctl.fetch(&obj);
        {
            let mut sh = self.ctl.lock();
            sh.downloading = false;
            if bytes.is_ok() && obj.transfer {
                let _ = sh.s.simple(OC_EOS_TRANSFER_COMPLETE, &[obj.handle]);
            }
            if bytes.is_ok() || !sh.s.is_open() {
                sh.phase = Phase::Idle;
                sh.job = None;
            }
        }
        self.to_frame(bytes?, &obj, &job)
    }

    fn set_cooler(&mut self, _on: bool, _target_c: Option<f64>) -> Result<()> {
        Err(DeviceError::NotSupported(
            tr!("Een DSLR heeft geen koeling").to_string(),
        ))
    }
}
