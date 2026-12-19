//! De gebeurtenissenstroom van een Canon EOS (antwoord op GetEvent, 0x9116) en de
//! eigenschappentabel die we daaruit bijhouden.
//!
//! Een antwoord is een reeks records: u32 lengte (inclusief deze 8 bytes), u32 soort, dan de
//! inhoud. Een record met lengte 8 en soort 0 sluit de reeks af. Indeling per soort (posities
//! vanaf het begin van het record):
//! - 0xC189 eigenschap gewijzigd: eigenschap @8, waarde @12 (geheel getal in 4 bytes, of
//!   tekst, of beeldformaat).
//! - 0xC18A keuzelijst gewijzigd: eigenschap @8, soort @12 (3 = lijst), aantal @16, waarden
//!   @20 (4 bytes per waarde; bij beeldformaat een formaat per waarde).
//! - 0xC181 object toegevoegd (kaart): handle @8, opslag @12, formaat (u16) @16, grootte @28,
//!   map @32, naam @40.
//! - 0xC186 verzoek om over te dragen (werkgeheugen): handle @8, formaat (u16) @12,
//!   grootte @20, naam @28.
//! - 0xC18B camerastatus @8; 0xC194 bulbtijd @8; 0xC184 opslagstatus @8.

use std::collections::BTreeMap;

use super::codes::*;
use super::pack::{ascii_z, le16_at, le32_at, Reader, Writer};
use super::props::ImageQuality;

/// Een object (beeldbestand) dat de camera meldt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectRef {
    pub handle: u32,
    pub storage: u32,
    pub format: u16,
    pub size: u64,
    pub name: String,
    /// `true`: het staat in het werkgeheugen en de camera wacht tot wij het ophalen
    /// (daarna TransferComplete). `false`: het staat op de kaart.
    pub transfer: bool,
}

impl ObjectRef {
    pub fn is_raw(&self) -> bool {
        self.format == OFC_CANON_CR2
            || self.format == OFC_CANON_CR3
            || self.name.to_ascii_uppercase().ends_with(".CR2")
    }

    pub fn extension(&self) -> String {
        self.name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_else(|| {
                if self.format == OFC_EXIF_JPEG {
                    "jpg".into()
                } else {
                    "cr2".into()
                }
            })
    }
}

/// Toegestane waarden van een eigenschap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Allowed {
    Ints(Vec<u32>),
    Formats(Vec<ImageQuality>),
    /// Een soort lijst die we niet kennen; de ruwe bytes.
    Raw(u32, Vec<u8>),
}

/// Eén gebeurtenis uit de stroom.
#[derive(Debug, Clone, PartialEq)]
pub enum EosEvent {
    PropChanged {
        prop: u32,
        data: Vec<u8>,
    },
    AllowedChanged {
        prop: u32,
        allowed: Allowed,
    },
    ObjectAdded(ObjectRef),
    ObjectTransfer(ObjectRef),
    ObjectRemoved(u32),
    CameraStatus(u32),
    /// De camera gaat zo uit (automatisch uitschakelen).
    WillShutdown,
    ShutdownTimer,
    BulbTime(u32),
    StorageStatus(u32),
    Unknown {
        code: u32,
        data: Vec<u8>,
    },
}

/// Uitkomst van het ontleden van één GetEvent-antwoord.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventBatch {
    pub events: Vec<EosEvent>,
    /// `false` als het antwoord midden in een record ophield (de rest is overgeslagen).
    pub complete: bool,
}

fn is_format_prop(prop: u32) -> bool {
    matches!(
        prop,
        DP_IMAGE_FORMAT | DP_IMAGE_FORMAT_CF | DP_IMAGE_FORMAT_SD
    )
}

/// Ontleed een GetEvent-antwoord. Onbekende records worden als [`EosEvent::Unknown`]
/// doorgegeven; een te kort record beëindigt het ontleden.
pub fn parse_events(buf: &[u8]) -> EventBatch {
    let mut out = EventBatch::default();
    let mut pos = 0usize;
    loop {
        if pos == buf.len() {
            // zonder afsluiter, maar wel netjes op een grens
            out.complete = true;
            break;
        }
        let (Some(size), Some(code)) = (le32_at(buf, pos), le32_at(buf, pos + 4)) else {
            break;
        };
        let size = size as usize;
        if size == 8 && code == 0 {
            out.complete = true;
            break;
        }
        if size < 8 || pos + size > buf.len() {
            break;
        }
        let rec = &buf[pos..pos + size];
        if let Some(ev) = parse_record(code, rec) {
            out.events.push(ev);
        }
        pos += size;
    }
    out
}

fn parse_record(code: u32, r: &[u8]) -> Option<EosEvent> {
    let u32_at = |at| le32_at(r, at);
    Some(match code {
        EC_PROP_VALUE_CHANGED => {
            let prop = u32_at(8)?;
            EosEvent::PropChanged {
                prop,
                data: r.get(12..)?.to_vec(),
            }
        }
        EC_AVAIL_LIST_CHANGED => {
            let prop = u32_at(8)?;
            let kind = u32_at(12)?;
            let count = u32_at(16)? as usize;
            let data = r.get(20..)?;
            let allowed = if kind != 3 {
                Allowed::Raw(kind, data.to_vec())
            } else if is_format_prop(prop) {
                let mut rd = Reader::new(data);
                let mut v = Vec::new();
                for _ in 0..count {
                    match ImageQuality::read(&mut rd) {
                        Ok(q) => v.push(q),
                        Err(_) => break,
                    }
                }
                Allowed::Formats(v)
            } else {
                if count > data.len() / 4 {
                    return Some(EosEvent::Unknown {
                        code,
                        data: r.to_vec(),
                    });
                }
                Allowed::Ints((0..count).filter_map(|i| le32_at(data, i * 4)).collect())
            };
            EosEvent::AllowedChanged { prop, allowed }
        }
        EC_OBJECT_ADDED | EC_OBJECT_ADDED_64 => {
            let (size_at, name_at) = if code == EC_OBJECT_ADDED {
                (0x1C, 0x28)
            } else {
                (0x1C, 0x2C)
            };
            EosEvent::ObjectAdded(ObjectRef {
                handle: u32_at(8)?,
                storage: u32_at(12)?,
                format: le16_at(r, 16)?,
                size: u32_at(size_at)? as u64,
                name: r.get(name_at..).map(ascii_z).unwrap_or_default(),
                transfer: false,
            })
        }
        EC_REQUEST_OBJECT_TRANSFER | EC_REQUEST_OBJECT_TRANSFER_64 => {
            EosEvent::ObjectTransfer(ObjectRef {
                handle: u32_at(8)?,
                storage: 0,
                format: le16_at(r, 12)?,
                size: u32_at(0x14)? as u64,
                name: r.get(0x1C..).map(ascii_z).unwrap_or_default(),
                transfer: true,
            })
        }
        EC_OBJECT_REMOVED => EosEvent::ObjectRemoved(u32_at(8)?),
        EC_CAMERA_STATUS_CHANGED => EosEvent::CameraStatus(u32_at(8)?),
        EC_WILL_SOON_SHUTDOWN => EosEvent::WillShutdown,
        EC_SHUTDOWN_TIMER_UPDATED => EosEvent::ShutdownTimer,
        EC_BULB_EXPOSURE_TIME => EosEvent::BulbTime(u32_at(8)?),
        EC_STORAGE_STATUS_CHANGED => EosEvent::StorageStatus(u32_at(8)?),
        _ => EosEvent::Unknown {
            code,
            data: r.to_vec(),
        },
    })
}

// ───────────────────────────── Records maken (voor de nagebootste camera en tests) ─────────────

fn record(code: u32, body: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(8 + body.len() as u32).u32(code).bytes(body);
    w.into_vec()
}

pub fn rec_end() -> Vec<u8> {
    record(0, &[])
}

pub fn rec_prop_u32(prop: u32, v: u32) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(prop).u32(v);
    record(EC_PROP_VALUE_CHANGED, &w.buf)
}

pub fn rec_prop_bytes(prop: u32, data: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(prop).bytes(data);
    record(EC_PROP_VALUE_CHANGED, &w.buf)
}

pub fn rec_allowed(prop: u32, values: &[u32]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(prop).u32(3).u32(values.len() as u32);
    for v in values {
        w.u32(*v);
    }
    record(EC_AVAIL_LIST_CHANGED, &w.buf)
}

pub fn rec_allowed_formats(prop: u32, values: &[ImageQuality]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(prop).u32(3).u32(values.len() as u32);
    for q in values {
        q.write(&mut w);
    }
    record(EC_AVAIL_LIST_CHANGED, &w.buf)
}

pub fn rec_u32(code: u32, v: u32) -> Vec<u8> {
    record(code, &v.to_le_bytes())
}

/// Record "object toegevoegd" (kaart).
pub fn rec_object_added(o: &ObjectRef) -> Vec<u8> {
    let mut body = vec![0u8; 0x28 - 8];
    body[0..4].copy_from_slice(&o.handle.to_le_bytes());
    body[4..8].copy_from_slice(&o.storage.to_le_bytes());
    body[8..10].copy_from_slice(&o.format.to_le_bytes());
    body[0x14..0x18].copy_from_slice(&(o.size as u32).to_le_bytes());
    body[0x18..0x1C].copy_from_slice(&0x9010_0000u32.to_le_bytes());
    body.extend_from_slice(o.name.as_bytes());
    body.push(0);
    record(EC_OBJECT_ADDED, &body)
}

/// Record "verzoek om over te dragen" (werkgeheugen).
pub fn rec_object_transfer(o: &ObjectRef) -> Vec<u8> {
    let mut body = vec![0u8; 0x1C - 8];
    body[0..4].copy_from_slice(&o.handle.to_le_bytes());
    body[4..6].copy_from_slice(&o.format.to_le_bytes());
    body[0x0C..0x10].copy_from_slice(&(o.size as u32).to_le_bytes());
    body.extend_from_slice(o.name.as_bytes());
    body.push(0);
    record(EC_REQUEST_OBJECT_TRANSFER, &body)
}

// ───────────────────────────── Eigenschappentabel ─────────────────────────────

/// Waarde en keuzelijst van één eigenschap.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Prop {
    pub data: Vec<u8>,
    pub allowed: Option<Allowed>,
}

/// Wat de camera over zijn eigenschappen meldde.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PropTable {
    map: BTreeMap<u32, Prop>,
}

impl PropTable {
    pub fn clear(&mut self) {
        self.map.clear();
    }

    /// Verwerk een gebeurtenis; geeft `true` als de tabel veranderde.
    pub fn apply(&mut self, ev: &EosEvent) -> bool {
        match ev {
            EosEvent::PropChanged { prop, data } => {
                self.map.entry(*prop).or_default().data = data.clone();
                true
            }
            EosEvent::AllowedChanged { prop, allowed } => {
                self.map.entry(*prop).or_default().allowed = Some(allowed.clone());
                true
            }
            _ => false,
        }
    }

    /// Zet een waarde zelf (na een geslaagde SetDevicePropValueEx).
    pub fn set_data(&mut self, prop: u32, data: Vec<u8>) {
        self.map.entry(prop).or_default().data = data;
    }

    pub fn has(&self, prop: u32) -> bool {
        self.map.get(&prop).is_some_and(|p| !p.data.is_empty())
    }

    pub fn raw(&self, prop: u32) -> Option<&[u8]> {
        self.map
            .get(&prop)
            .map(|p| p.data.as_slice())
            .filter(|d| !d.is_empty())
    }

    /// Geheel getal: de eerste (hoogstens) vier bytes, little-endian.
    pub fn u32(&self, prop: u32) -> Option<u32> {
        let d = self.raw(prop)?;
        let mut b = [0u8; 4];
        let n = d.len().min(4);
        b[..n].copy_from_slice(&d[..n]);
        Some(u32::from_le_bytes(b))
    }

    pub fn string(&self, prop: u32) -> Option<String> {
        self.raw(prop).map(ascii_z)
    }

    pub fn quality(&self, prop: u32) -> Option<ImageQuality> {
        let d = self.raw(prop)?;
        ImageQuality::read(&mut Reader::new(d)).ok()
    }

    pub fn allowed_ints(&self, prop: u32) -> Option<&[u32]> {
        match self.map.get(&prop)?.allowed.as_ref()? {
            Allowed::Ints(v) => Some(v),
            _ => None,
        }
    }

    pub fn allowed_formats(&self, prop: u32) -> Option<&[ImageQuality]> {
        match self.map.get(&prop)?.allowed.as_ref()? {
            Allowed::Formats(v) => Some(v),
            _ => None,
        }
    }

    pub fn props(&self) -> impl Iterator<Item = u32> + '_ {
        self.map.keys().copied()
    }
}

/// Gegevens voor SetDevicePropValueEx: u32 totale lengte, u32 eigenschap, dan de waarde.
pub fn encode_set(prop: u32, payload: &[u8]) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(8 + payload.len() as u32).u32(prop).bytes(payload);
    w.into_vec()
}

/// Als [`encode_set`] voor een geheel getal (altijd 4 bytes, totaal 12).
pub fn encode_set_u32(prop: u32, v: u32) -> Vec<u8> {
    encode_set(prop, &v.to_le_bytes())
}
