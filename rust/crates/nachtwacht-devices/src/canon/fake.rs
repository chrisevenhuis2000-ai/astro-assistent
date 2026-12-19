//! [`FakeEos`]: een nagebootste Canon EOS 6D die het PTP-protocol volgt zoals de driver het
//! gebruikt: DeviceInfo, sessies, eigenschappen met keuzelijsten, de gebeurtenissenwachtrij
//! (eerste GetEvent na SetEventMode meldt alles, in porties), belichten met de sluitertijd en
//! bulb (beide mechanismen), spiegelvergrendeling, objecten in werkgeheugen of op kaart (een
//! klein maar echt CR2), live view, en fouten: bezig, kabel eruit, verkeerde modusknop, kaart
//! vol, batterij leeg.
//!
//! Wat hij niet nabootst: autofocus, scherpstelresultaten, ruisonderdrukking bij lange
//! belichting (extra wachttijd), de precieze wachttijden van een echte camera, USB-containers
//! (die test `ptp::usb` los), en alles van de camera wat de driver niet gebruikt.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nachtwacht_i18n::tr;

use super::clock::Clock;
use super::codes::*;
use super::events::*;
use super::liveview::TINY_JPEG;
use super::pack::{le32_at, PtpDeviceInfo, Reader, Writer};
use super::props::*;
use crate::ptp::{PtpData, PtpResponse, PtpTransport};
use crate::{DeviceError, Result};

/// Eén opdracht zoals de nagebootste camera hem zag.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeCall {
    pub code: u16,
    pub params: Vec<u32>,
    /// Meegestuurde data (alleen bij [`PtpData::Out`]).
    pub data: Option<Vec<u8>>,
    /// Gegeven antwoordcode.
    pub response: u16,
}

/// Eén belichting die de camera maakte.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeShot {
    pub start: Duration,
    pub end: Duration,
    pub bulb: bool,
    /// De opdracht die de sluiter opende.
    pub opened_by: u16,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FakeProp {
    pub data: Vec<u8>,
    pub allowed: Vec<u32>,
    pub formats: Vec<ImageQuality>,
    pub read_only: bool,
}

/// De binnenkant van de nagebootste camera; tests mogen erin kijken en hem veranderen.
pub struct FakeState {
    pub clock: Arc<dyn Clock>,
    pub plugged: bool,
    pub open: bool,
    pub session: bool,
    /// Gedrag van het Windows-transport nabootsen (dat opent de sessie zelf).
    pub manages_session: bool,
    pub log: Vec<FakeCall>,
    pub info: PtpDeviceInfo,
    pub props: BTreeMap<u32, FakeProp>,
    pub events: VecDeque<Vec<u8>>,
    /// Hoeveel records één GetEvent hoogstens teruggeeft.
    pub events_per_call: usize,
    pub remote_mode: u32,
    pub event_mode: u32,
    pub ui_locked: bool,
    /// Zoveel volgende opdrachten antwoorden "bezig".
    pub busy_next: u32,
    pub half: bool,
    pub full: bool,
    pub mirror_up: bool,
    /// Sluiter open: sinds, door welke opdracht, bulb?
    pub shutter: Option<(Duration, u16, bool)>,
    /// Belichting met eigen tijd: dicht op dit moment.
    pub timed_end: Option<Duration>,
    /// Beelden die na het uitlezen verschijnen: (klaar op, belichtingstijd).
    pub pending: Vec<(Duration, f64)>,
    pub objects: BTreeMap<u32, Vec<u8>>,
    pub transfers_open: BTreeSet<u32>,
    pub transfers_completed: Vec<u32>,
    pub next_handle: u32,
    pub image_no: u32,
    pub card_full: bool,
    pub pc_space: bool,
    pub readout: Duration,
    pub lv_not_ready: u32,
    pub zoom: u32,
    pub zoom_position: (u32, u32),
    pub keepalives: u32,
    pub shots: Vec<FakeShot>,
    pub max_chunk: u32,
    /// Ruw beeld: breedte, hoogte, actief gebied (links, boven, rechts, onder; inclusief).
    pub raw_size: (usize, usize),
    pub active: [u16; 4],
    /// Wachttijd per opgehaald blok (demostand: de voortgang van het ophalen zichtbaar maken).
    pub chunk_delay: Duration,
    /// Eigen zoekerbeeld (JPEG) in plaats van het piepkleine standaardbeeld (demostand).
    pub lv_jpeg: Option<Vec<u8>>,
}

/// De nagebootste camera. Klonen deelt dezelfde camera.
#[derive(Clone)]
pub struct FakeEos {
    st: Arc<Mutex<FakeState>>,
}

fn ops_6d() -> Vec<u16> {
    vec![
        OC_GET_DEVICE_INFO,
        OC_OPEN_SESSION,
        OC_CLOSE_SESSION,
        OC_GET_STORAGE_IDS,
        OC_GET_OBJECT_INFO,
        OC_GET_OBJECT,
        OC_GET_PARTIAL_OBJECT,
        0x9101,
        OC_EOS_GET_OBJECT,
        OC_EOS_GET_PARTIAL_OBJECT,
        OC_EOS_REMOTE_RELEASE,
        OC_EOS_SET_DEVICE_PROP_VALUE_EX,
        OC_EOS_SET_REMOTE_MODE,
        OC_EOS_SET_EVENT_MODE,
        OC_EOS_GET_EVENT,
        OC_EOS_TRANSFER_COMPLETE,
        OC_EOS_PC_HDD_CAPACITY,
        OC_EOS_SET_UI_LOCK,
        OC_EOS_RESET_UI_LOCK,
        OC_EOS_KEEP_DEVICE_ON,
        OC_EOS_BULB_START,
        OC_EOS_BULB_END,
        OC_EOS_REMOTE_RELEASE_ON,
        OC_EOS_REMOTE_RELEASE_OFF,
        OC_EOS_RESET_MIRROR_LOCKUP,
        OC_EOS_GET_VIEWFINDER_DATA,
        OC_EOS_ZOOM,
        OC_EOS_ZOOM_POSITION,
    ]
}

/// DeviceInfo zoals een 6D hem ongeveer geeft.
pub fn device_info_6d() -> PtpDeviceInfo {
    PtpDeviceInfo {
        standard_version: 100,
        vendor_extension_id: VENDOR_EXT_CANON,
        vendor_extension_version: 100,
        vendor_extension_desc: String::new(),
        functional_mode: 0,
        operations: ops_6d(),
        events: vec![0x4002, 0x4004, 0xC181, 0xC186, 0xC189, 0xC18A],
        properties: vec![0x5001],
        capture_formats: vec![OFC_EXIF_JPEG, OFC_CANON_CR2],
        image_formats: vec![OFC_EXIF_JPEG, OFC_CANON_CR2],
        manufacturer: "Canon Inc.".into(),
        model: "Canon EOS 6D".into(),
        device_version: "3-1.1.9".into(),
        serial_number: "0123456789AB".into(),
    }
}

fn u32p(v: u32) -> FakeProp {
    FakeProp {
        data: v.to_le_bytes().to_vec(),
        ..FakeProp::default()
    }
}

fn u32p_list(v: u32, allowed: Vec<u32>) -> FakeProp {
    FakeProp {
        data: v.to_le_bytes().to_vec(),
        allowed,
        ..FakeProp::default()
    }
}

fn ro(mut p: FakeProp) -> FakeProp {
    p.read_only = true;
    p
}

/// Sluitertijden van een 6D in stand M (30″ … 1/4000).
pub fn shutters_m() -> Vec<u32> {
    SHUTTER_TABLE
        .iter()
        .map(|(c, _, _)| *c)
        .filter(|c| (0x10..=0x98).contains(c))
        .collect()
}

impl FakeEos {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        let mut props = BTreeMap::new();
        props.insert(DP_ISO, u32p_list(0x68, iso_list_6d()));
        props.insert(DP_SHUTTER_SPEED, u32p_list(0x10, shutters_m()));
        props.insert(DP_APERTURE, u32p(0));
        props.insert(DP_AE_MODE_DIAL, ro(u32p(3)));
        props.insert(DP_AUTO_EXPOSURE_MODE, ro(u32p(3)));
        props.insert(DP_DRIVE_MODE, u32p_list(0, vec![0, 1, 0x10, 0x11]));
        props.insert(DP_FOCUS_MODE, ro(u32p(3)));
        props.insert(DP_BATTERY_POWER, ro(u32p(2)));
        props.insert(DP_AVAILABLE_SHOTS, ro(u32p(812)));
        props.insert(
            DP_CAPTURE_DESTINATION,
            u32p_list(DEST_CARD, vec![DEST_CARD, DEST_HOST]),
        );
        props.insert(
            DP_IMAGE_FORMAT,
            FakeProp {
                data: ImageQuality::jpeg_large_fine().encode(),
                formats: vec![
                    ImageQuality::raw(),
                    ImageQuality::raw_jpeg(),
                    ImageQuality::jpeg_large_fine(),
                ],
                ..FakeProp::default()
            },
        );
        props.insert(DP_MIRROR_UP_SETTING, u32p_list(0, vec![0, 1]));
        props.insert(DP_EVF_OUTPUT_DEVICE, u32p_list(1, vec![0, 1, 2, 3]));
        props.insert(DP_EVF_MODE, u32p_list(1, vec![0, 1]));
        props.insert(DP_CAMERA_TIME, u32p(1_797_000_000));
        props.insert(
            DP_LENS_NAME,
            ro(FakeProp {
                data: vec![0],
                ..FakeProp::default()
            }),
        );
        Self {
            st: Arc::new(Mutex::new(FakeState {
                clock,
                plugged: true,
                open: false,
                session: false,
                manages_session: false,
                log: Vec::new(),
                info: device_info_6d(),
                props,
                events: VecDeque::new(),
                events_per_call: 12,
                remote_mode: 0,
                event_mode: 0,
                ui_locked: false,
                busy_next: 0,
                half: false,
                full: false,
                mirror_up: false,
                shutter: None,
                timed_end: None,
                pending: Vec::new(),
                objects: BTreeMap::new(),
                transfers_open: BTreeSet::new(),
                transfers_completed: Vec::new(),
                next_handle: 0x9000_0001,
                image_no: 0,
                card_full: false,
                pc_space: false,
                readout: Duration::from_millis(500),
                lv_not_ready: 0,
                zoom: 1,
                zoom_position: (0, 0),
                keepalives: 0,
                shots: Vec::new(),
                max_chunk: 0,
                raw_size: (48, 36),
                active: [1, 2, 46, 35],
                chunk_delay: Duration::ZERO,
                lv_jpeg: None,
            })),
        }
    }

    pub fn lock(&self) -> MutexGuard<'_, FakeState> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut FakeState) -> R) -> R {
        f(&mut self.lock())
    }

    /// Alle opdrachten tot nu toe.
    pub fn calls(&self) -> Vec<FakeCall> {
        self.lock().log.clone()
    }

    pub fn clear_log(&self) {
        self.lock().log.clear();
    }

    /// Opdrachtcodes tot nu toe (zonder GetEvent en KeepDeviceOn, voor leesbare tests).
    pub fn op_sequence(&self) -> Vec<(u16, Vec<u32>)> {
        self.lock()
            .log
            .iter()
            .filter(|c| c.code != OC_EOS_GET_EVENT && c.code != OC_EOS_KEEP_DEVICE_ON)
            .map(|c| (c.code, c.params.clone()))
            .collect()
    }

    /// Haal een opdracht uit DeviceInfo (oudere camera nabootsen).
    pub fn remove_op(&self, op: u16) {
        self.lock().info.operations.retain(|o| *o != op);
    }

    /// Modusknop: 3 = M, 4 = B, 2 = Av …
    pub fn set_dial(&self, code: u32) {
        let mut s = self.lock();
        s.set_raw(DP_AE_MODE_DIAL, code);
        s.set_raw(DP_AUTO_EXPOSURE_MODE, code);
        if code == 4 {
            s.props.get_mut(&DP_SHUTTER_SPEED).expect("prop").allowed = vec![SHUTTER_BULB];
            s.set_raw(DP_SHUTTER_SPEED, SHUTTER_BULB);
        } else {
            s.props.get_mut(&DP_SHUTTER_SPEED).expect("prop").allowed = shutters_m();
            if s.prop_u32(DP_SHUTTER_SPEED) == SHUTTER_BULB {
                s.set_raw(DP_SHUTTER_SPEED, 0x10);
            }
        }
        s.queue_allowed(DP_SHUTTER_SPEED);
    }

    /// Kabel eruit: alles faalt tot [`FakeEos::plug_in`]; de camera vergeet zijn sessie.
    pub fn pull_cable(&self) {
        let mut s = self.lock();
        s.plugged = false;
        s.open = false;
        s.session = false;
        s.remote_mode = 0;
        s.event_mode = 0;
        s.events.clear();
        s.shutter = None;
        s.half = false;
        s.full = false;
    }

    pub fn plug_in(&self) {
        self.lock().plugged = true;
    }

    pub fn set_busy(&self, n: u32) {
        self.lock().busy_next = n;
    }

    pub fn set_card_full(&self, full: bool) {
        self.lock().card_full = full;
    }

    /// Batterijstand (0 = bijna leeg, 2 = vol).
    pub fn set_battery(&self, code: u32) {
        self.lock().set_raw(DP_BATTERY_POWER, code);
    }

    pub fn set_mirror_lockup(&self, on: bool) {
        self.lock().set_raw(DP_MIRROR_UP_SETTING, on as u32);
    }
}

fn ok() -> PtpResponse {
    PtpResponse {
        code: RC_OK,
        ..PtpResponse::default()
    }
}

fn code(c: u16) -> PtpResponse {
    PtpResponse {
        code: c,
        ..PtpResponse::default()
    }
}

fn data(d: Vec<u8>) -> PtpResponse {
    PtpResponse {
        code: RC_OK,
        params: Vec::new(),
        data: d,
    }
}

impl FakeState {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    pub fn prop_u32(&self, p: u32) -> u32 {
        self.props
            .get(&p)
            .and_then(|x| le32_at(&x.data, 0))
            .unwrap_or(0)
    }

    /// Waarde zetten en de wijziging melden.
    pub fn set_raw(&mut self, p: u32, v: u32) {
        self.set_bytes(p, v.to_le_bytes().to_vec());
    }

    fn set_bytes(&mut self, p: u32, d: Vec<u8>) {
        self.props.entry(p).or_default().data = d.clone();
        if self.event_mode == 1 {
            self.events.push_back(rec_prop_bytes(p, &d));
        }
    }

    fn queue_allowed(&mut self, p: u32) {
        if self.event_mode != 1 {
            return;
        }
        if let Some(fp) = self.props.get(&p) {
            if !fp.formats.is_empty() {
                let r = rec_allowed_formats(p, &fp.formats);
                self.events.push_back(r);
            } else if !fp.allowed.is_empty() {
                let r = rec_allowed(p, &fp.allowed);
                self.events.push_back(r);
            }
        }
    }

    /// Alles melden (na SetEventMode 1, zoals een echte camera).
    fn dump_all(&mut self) {
        let props: Vec<u32> = self.props.keys().copied().collect();
        for p in props {
            let d = self.props[&p].data.clone();
            self.events.push_back(rec_prop_bytes(p, &d));
            self.queue_allowed(p);
        }
    }

    fn is_bulb(&self) -> bool {
        self.prop_u32(DP_AE_MODE_DIAL) == 4 || is_bulb_code(self.prop_u32(DP_SHUTTER_SPEED))
    }

    fn host(&self) -> bool {
        let d = self.prop_u32(DP_CAPTURE_DESTINATION);
        d == DEST_HOST || d == DEST_BOTH
    }

    /// Kan er ontspannen worden? Anders de foutcode.
    fn release_check(&self) -> Option<u16> {
        if self.prop_u32(DP_BATTERY_POWER) == 0 {
            return Some(RC_EOS_LOW_BATTERY);
        }
        if self.host() && !self.pc_space {
            return Some(RC_STORE_FULL);
        }
        if !self.host() && self.card_full {
            return Some(RC_STORE_FULL);
        }
        None
    }

    /// Sluiter opendoen (of spiegel opklappen bij spiegelvergrendeling).
    fn open_shutter(&mut self, by: u16) {
        if self.prop_u32(DP_MIRROR_UP_SETTING) != 0 && !self.mirror_up {
            self.mirror_up = true;
            return;
        }
        self.mirror_up = false;
        let now = self.now();
        if self.is_bulb() {
            self.shutter = Some((now, by, true));
        } else {
            let secs = shutter_seconds(self.prop_u32(DP_SHUTTER_SPEED)).unwrap_or(1.0);
            self.shutter = Some((now, by, false));
            self.timed_end = Some(now + Duration::from_secs_f64(secs));
        }
    }

    fn close_shutter(&mut self) {
        if let Some((start, by, bulb)) = self.shutter.take() {
            let end = self.timed_end.take().unwrap_or_else(|| self.now());
            self.shots.push(FakeShot {
                start,
                end,
                bulb,
                opened_by: by,
            });
            let secs = end.saturating_sub(start).as_secs_f64();
            self.pending.push((end + self.readout, secs));
        }
    }

    /// Tijd laten verlopen: belichtingen met eigen tijd sluiten, beelden verschijnen.
    fn advance(&mut self) {
        let now = self.now();
        if let Some(end) = self.timed_end {
            if now >= end && self.shutter.is_some_and(|s| !s.2) {
                self.close_shutter();
            }
        }
        let (ready, later): (Vec<_>, Vec<_>) = self.pending.drain(..).partition(|(t, _)| now >= *t);
        self.pending = later;
        for (_, secs) in ready {
            self.make_image(secs);
        }
    }

    fn make_image(&mut self, secs: f64) {
        self.image_no += 1;
        let (w, h) = self.raw_size;
        let level = (secs * 400.0).min(12000.0) as u16;
        let raw: Vec<u16> = (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let red = x % 2 == 0 && y % 2 == 0;
                2048 + level + if red { 500 } else { 0 } + (x as u16 % 7)
            })
            .collect();
        let (cr2, _) = nachtwacht_imaging::cr2::synth::make_cr2_from(w, h, self.active, raw);
        let jpeg = self
            .props
            .get(&DP_IMAGE_FORMAT)
            .and_then(|p| ImageQuality::read(&mut Reader::new(&p.data)).ok())
            .is_some_and(|q| q.has_jpeg());
        let mut files = vec![(OFC_CANON_CR2, format!("IMG_{:04}.CR2", self.image_no), cr2)];
        if jpeg {
            files.push((
                OFC_EXIF_JPEG,
                format!("IMG_{:04}.JPG", self.image_no),
                TINY_JPEG.to_vec(),
            ));
        }
        let dest = self.prop_u32(DP_CAPTURE_DESTINATION);
        for (fmt, name, bytes) in files {
            let handle = self.next_handle;
            self.next_handle += 1;
            let o = ObjectRef {
                handle,
                storage: 0x0002_0001,
                format: fmt,
                size: bytes.len() as u64,
                name,
                transfer: false,
            };
            self.objects.insert(handle, bytes);
            if dest != DEST_HOST {
                self.events.push_back(rec_object_added(&o));
            }
            if dest == DEST_HOST || dest == DEST_BOTH {
                self.transfers_open.insert(handle);
                self.events.push_back(rec_object_transfer(&o));
            }
        }
        if dest != DEST_HOST {
            let left = self.prop_u32(DP_AVAILABLE_SHOTS).saturating_sub(1);
            self.set_raw(DP_AVAILABLE_SHOTS, left);
        }
    }

    fn get_event(&mut self) -> PtpResponse {
        let mut w = Writer::new();
        let n = self.events_per_call.max(1);
        for _ in 0..n {
            match self.events.pop_front() {
                Some(r) => {
                    w.bytes(&r);
                }
                None => break,
            }
        }
        w.bytes(&rec_end());
        data(w.into_vec())
    }

    fn set_prop(&mut self, d: &[u8]) -> PtpResponse {
        let (Some(size), Some(p)) = (le32_at(d, 0), le32_at(d, 4)) else {
            return code(RC_INVALID_DEVICE_PROP_FORMAT);
        };
        if size as usize != d.len() {
            return code(RC_INVALID_DEVICE_PROP_FORMAT);
        }
        let Some(fp) = self.props.get(&p).cloned() else {
            return code(RC_DEVICE_PROP_NOT_SUPPORTED);
        };
        if fp.read_only {
            return code(RC_EOS_OPERATION_REFUSED);
        }
        let payload = d[8..].to_vec();
        if !fp.formats.is_empty() {
            let Ok(q) = ImageQuality::read(&mut Reader::new(&payload)) else {
                return code(RC_INVALID_DEVICE_PROP_VALUE);
            };
            if !fp.formats.contains(&q) {
                return code(RC_INVALID_DEVICE_PROP_VALUE);
            }
            self.set_bytes(p, payload);
            return ok();
        }
        if payload.len() != 4 {
            return code(RC_INVALID_DEVICE_PROP_FORMAT);
        }
        let v = le32_at(&payload, 0).unwrap_or(0);
        if !fp.allowed.is_empty() && !fp.allowed.contains(&v) {
            return code(RC_INVALID_DEVICE_PROP_VALUE);
        }
        self.set_raw(p, v);
        if p == DP_CAPTURE_DESTINATION {
            if v == DEST_HOST {
                self.pc_space = false;
                self.set_raw(DP_AVAILABLE_SHOTS, 0);
            } else {
                self.set_raw(DP_AVAILABLE_SHOTS, 812);
            }
        }
        ok()
    }

    fn partial(&mut self, p: &[u32]) -> PtpResponse {
        let (Some(&h), Some(&off), Some(&len)) = (p.first(), p.get(1), p.get(2)) else {
            return code(RC_INVALID_PARAMETER);
        };
        let Some(obj) = self.objects.get(&h) else {
            return code(RC_INVALID_OBJECT_HANDLE);
        };
        self.max_chunk = self.max_chunk.max(len);
        if !self.chunk_delay.is_zero() {
            self.clock.sleep(self.chunk_delay);
        }
        let start = (off as usize).min(obj.len());
        let end = (start + len as usize).min(obj.len());
        let d = obj[start..end].to_vec();
        PtpResponse {
            code: RC_OK,
            params: vec![d.len() as u32],
            data: d,
        }
    }

    fn handle(&mut self, op: u16, p: &[u32], d: PtpData<'_>) -> PtpResponse {
        let wants_in = matches!(d, PtpData::In);
        let out = match d {
            PtpData::Out(b) => Some(b),
            _ => None,
        };
        if op != OC_GET_DEVICE_INFO && op != OC_OPEN_SESSION && !self.session {
            return code(RC_SESSION_NOT_OPEN);
        }
        if !self.info.operations.contains(&op) {
            return code(RC_OPERATION_NOT_SUPPORTED);
        }
        if self.busy_next > 0 && op != OC_CLOSE_SESSION {
            self.busy_next -= 1;
            return code(RC_DEVICE_BUSY);
        }
        self.advance();
        match op {
            OC_GET_DEVICE_INFO if wants_in => data(self.info.encode()),
            OC_OPEN_SESSION => {
                if self.session {
                    code(RC_SESSION_ALREADY_OPEN)
                } else {
                    self.session = true;
                    ok()
                }
            }
            OC_CLOSE_SESSION => {
                self.session = false;
                ok()
            }
            OC_EOS_SET_REMOTE_MODE => {
                self.remote_mode = p.first().copied().unwrap_or(0);
                ok()
            }
            OC_EOS_SET_EVENT_MODE => {
                let m = p.first().copied().unwrap_or(0);
                if m == 1 && self.event_mode != 1 {
                    self.event_mode = 1;
                    self.dump_all();
                }
                self.event_mode = m;
                ok()
            }
            OC_EOS_GET_EVENT if wants_in => self.get_event(),
            OC_EOS_SET_DEVICE_PROP_VALUE_EX => match out {
                Some(b) => self.set_prop(b),
                None => code(RC_GENERAL_ERROR),
            },
            OC_EOS_PC_HDD_CAPACITY => {
                self.pc_space = true;
                if self.host() {
                    self.set_raw(DP_AVAILABLE_SHOTS, 9999);
                }
                ok()
            }
            OC_EOS_KEEP_DEVICE_ON => {
                self.keepalives += 1;
                ok()
            }
            OC_EOS_SET_UI_LOCK => {
                self.ui_locked = true;
                ok()
            }
            OC_EOS_RESET_UI_LOCK => {
                self.ui_locked = false;
                ok()
            }
            OC_EOS_REMOTE_RELEASE_ON => {
                let what = p.first().copied().unwrap_or(0);
                if what == RELEASE_HALF {
                    self.half = true;
                    return ok();
                }
                if let Some(c) = self.release_check() {
                    return code(c);
                }
                self.half = true;
                self.full = true;
                if self.shutter.is_none() {
                    self.open_shutter(op);
                }
                ok()
            }
            OC_EOS_REMOTE_RELEASE_OFF => {
                let what = p.first().copied().unwrap_or(0);
                if what == RELEASE_FULL || what == 3 {
                    self.full = false;
                    if self.shutter.is_some_and(|s| s.2) {
                        self.close_shutter();
                    }
                }
                if what == RELEASE_HALF || what == 3 {
                    self.half = false;
                }
                ok()
            }
            OC_EOS_BULB_START => {
                if !self.is_bulb() {
                    return code(RC_GENERAL_ERROR);
                }
                if let Some(c) = self.release_check() {
                    return code(c);
                }
                self.open_shutter(op);
                ok()
            }
            OC_EOS_BULB_END => {
                if self.shutter.is_some_and(|s| s.2) {
                    self.close_shutter();
                }
                ok()
            }
            OC_EOS_REMOTE_RELEASE => {
                if let Some(c) = self.release_check() {
                    let r = if c == RC_STORE_FULL { 7 } else { c as u32 };
                    return PtpResponse {
                        code: RC_OK,
                        params: vec![r],
                        data: Vec::new(),
                    };
                }
                if self.shutter.is_none() {
                    self.open_shutter(op);
                }
                PtpResponse {
                    code: RC_OK,
                    params: vec![0],
                    data: Vec::new(),
                }
            }
            OC_EOS_RESET_MIRROR_LOCKUP => {
                self.mirror_up = false;
                ok()
            }
            OC_GET_PARTIAL_OBJECT | OC_EOS_GET_PARTIAL_OBJECT if wants_in => self.partial(p),
            OC_GET_OBJECT | OC_EOS_GET_OBJECT if wants_in => {
                match p.first().and_then(|h| self.objects.get(h)) {
                    Some(o) => {
                        let o = o.clone();
                        self.max_chunk = self.max_chunk.max(o.len() as u32);
                        data(o)
                    }
                    None => code(RC_INVALID_OBJECT_HANDLE),
                }
            }
            OC_EOS_TRANSFER_COMPLETE => {
                let h = p.first().copied().unwrap_or(0);
                if self.transfers_open.remove(&h) {
                    self.transfers_completed.push(h);
                    if self.prop_u32(DP_CAPTURE_DESTINATION) == DEST_HOST {
                        self.objects.remove(&h);
                    }
                    ok()
                } else {
                    code(RC_INVALID_OBJECT_HANDLE)
                }
            }
            OC_EOS_GET_VIEWFINDER_DATA if wants_in => {
                if self.prop_u32(DP_EVF_OUTPUT_DEVICE) & EVF_OUT_PC == 0 {
                    return code(RC_EOS_NOT_READY);
                }
                if self.lv_not_ready > 0 {
                    self.lv_not_ready -= 1;
                    return code(RC_EOS_NOT_READY);
                }
                let jpeg = self.lv_jpeg.as_deref().unwrap_or(TINY_JPEG);
                let mut w = Writer::new();
                w.u32(8 + jpeg.len() as u32).u32(1).bytes(jpeg);
                w.u32(16)
                    .u32(5)
                    .u32(self.zoom_position.0)
                    .u32(self.zoom_position.1);
                data(w.into_vec())
            }
            OC_EOS_ZOOM => {
                self.zoom = p.first().copied().unwrap_or(1);
                ok()
            }
            OC_EOS_ZOOM_POSITION => {
                self.zoom_position = (
                    p.first().copied().unwrap_or(0),
                    p.get(1).copied().unwrap_or(0),
                );
                ok()
            }
            _ => code(RC_GENERAL_ERROR),
        }
    }
}

impl PtpTransport for FakeEos {
    fn open(&mut self) -> Result<()> {
        let mut s = self.lock();
        if !s.plugged {
            return Err(DeviceError::Io(
                tr!("Geen camera gevonden (nagebootst: kabel los)").to_string(),
            ));
        }
        s.open = true;
        if s.manages_session {
            s.session = true;
        }
        Ok(())
    }

    fn close(&mut self) {
        let mut s = self.lock();
        s.open = false;
        if s.manages_session {
            s.session = false;
        }
    }

    fn is_open(&self) -> bool {
        let s = self.lock();
        s.open && s.plugged
    }

    fn manages_session(&self) -> bool {
        self.lock().manages_session
    }

    fn transact(
        &mut self,
        op: u16,
        params: &[u32],
        d: PtpData<'_>,
        _timeout: Duration,
    ) -> Result<PtpResponse> {
        let mut s = self.lock();
        if !s.plugged {
            return Err(DeviceError::Io(
                tr!("Verbinding met de camera verbroken").to_string(),
            ));
        }
        if !s.open {
            return Err(DeviceError::NotConnected(
                tr!("De camera is niet verbonden").to_string(),
            ));
        }
        let r = s.handle(op, params, d);
        let logged = FakeCall {
            code: op,
            params: params.to_vec(),
            data: match d {
                PtpData::Out(b) => Some(b.to_vec()),
                _ => None,
            },
            response: r.code,
        };
        s.log.push(logged);
        Ok(r)
    }
}
