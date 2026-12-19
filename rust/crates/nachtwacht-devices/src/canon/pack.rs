//! Inpakken en uitpakken van PTP-gegevens: little-endian getallen, PTP-teksten (lengte in
//! tekens plus UCS-2), reeksen (aantal plus elementen) en de DeviceInfo-dataset uit ISO 15740
//! (paragraaf 5.5.1).

use nachtwacht_i18n::tr;

use crate::{DeviceError, Result};

fn short(what: &str) -> DeviceError {
    DeviceError::Io(tr!(
        "Onvolledig antwoord van de camera ({what})",
        what = what
    ))
}

/// Leest little-endian waarden uit een buffer; elke leesfout is een [`DeviceError::Io`].
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(n).ok_or_else(|| short("lengte"))?;
        let s = self.buf.get(self.pos..end).ok_or_else(|| short("bytes"))?;
        self.pos = end;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> Result<u64> {
        let lo = self.u32()? as u64;
        let hi = self.u32()? as u64;
        Ok(lo | hi << 32)
    }

    /// PTP-tekst: één byte met het aantal tekens (inclusief de afsluitende nul), dan UCS-2.
    pub fn string(&mut self) -> Result<String> {
        let n = self.u8()? as usize;
        let mut units = Vec::with_capacity(n);
        for _ in 0..n {
            units.push(self.u16()?);
        }
        while units.last() == Some(&0) {
            units.pop();
        }
        Ok(String::from_utf16_lossy(&units))
    }

    /// Reeks van u16: eerst een u32 met het aantal.
    pub fn u16_array(&mut self) -> Result<Vec<u16>> {
        let n = self.u32()? as usize;
        if n > self.remaining() / 2 {
            return Err(short("reeks"));
        }
        (0..n).map(|_| self.u16()).collect()
    }

    pub fn u32_array(&mut self) -> Result<Vec<u32>> {
        let n = self.u32()? as usize;
        if n > self.remaining() / 4 {
            return Err(short("reeks"));
        }
        (0..n).map(|_| self.u32()).collect()
    }
}

/// Schrijft little-endian waarden.
#[derive(Debug, Clone, Default)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }

    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }

    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(b);
        self
    }

    /// PTP-tekst; een lege tekst is één nulbyte.
    pub fn string(&mut self, s: &str) -> &mut Self {
        if s.is_empty() {
            return self.u8(0);
        }
        let units: Vec<u16> = s.encode_utf16().chain([0]).collect();
        self.u8(units.len().min(255) as u8);
        for u in units.iter().take(255) {
            self.u16(*u);
        }
        self
    }

    pub fn u16_array(&mut self, v: &[u16]) -> &mut Self {
        self.u32(v.len() as u32);
        for x in v {
            self.u16(*x);
        }
        self
    }

    pub fn u32_array(&mut self, v: &[u32]) -> &mut Self {
        self.u32(v.len() as u32);
        for x in v {
            self.u32(*x);
        }
        self
    }

    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }
}

/// Lees een u32 op een vaste plek; `None` als de buffer te kort is.
pub fn le32_at(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn le16_at(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

/// Een ASCII-tekst met afsluitende nul (zoals in Canon-gebeurtenissen), hoogstens tot het eind.
pub fn ascii_z(b: &[u8]) -> String {
    let end = b.iter().position(|&c| c == 0).unwrap_or(b.len());
    String::from_utf8_lossy(&b[..end]).into_owned()
}

/// De DeviceInfo-dataset (ISO 15740, 5.5.1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PtpDeviceInfo {
    pub standard_version: u16,
    pub vendor_extension_id: u32,
    pub vendor_extension_version: u16,
    pub vendor_extension_desc: String,
    pub functional_mode: u16,
    pub operations: Vec<u16>,
    pub events: Vec<u16>,
    pub properties: Vec<u16>,
    pub capture_formats: Vec<u16>,
    pub image_formats: Vec<u16>,
    pub manufacturer: String,
    pub model: String,
    pub device_version: String,
    pub serial_number: String,
}

impl PtpDeviceInfo {
    pub fn parse(b: &[u8]) -> Result<Self> {
        let mut r = Reader::new(b);
        Ok(Self {
            standard_version: r.u16()?,
            vendor_extension_id: r.u32()?,
            vendor_extension_version: r.u16()?,
            vendor_extension_desc: r.string()?,
            functional_mode: r.u16()?,
            operations: r.u16_array()?,
            events: r.u16_array()?,
            properties: r.u16_array()?,
            capture_formats: r.u16_array()?,
            image_formats: r.u16_array()?,
            manufacturer: r.string()?,
            model: r.string()?,
            device_version: r.string()?,
            serial_number: r.string()?,
        })
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u16(self.standard_version)
            .u32(self.vendor_extension_id)
            .u16(self.vendor_extension_version)
            .string(&self.vendor_extension_desc)
            .u16(self.functional_mode)
            .u16_array(&self.operations)
            .u16_array(&self.events)
            .u16_array(&self.properties)
            .u16_array(&self.capture_formats)
            .u16_array(&self.image_formats)
            .string(&self.manufacturer)
            .string(&self.model)
            .string(&self.device_version)
            .string(&self.serial_number);
        w.into_vec()
    }

    pub fn supports(&self, op: u16) -> bool {
        self.operations.contains(&op)
    }

    /// Is dit een Canon (uitbreidingsnummer of fabrikantnaam)?
    pub fn is_canon(&self) -> bool {
        self.vendor_extension_id == super::codes::VENDOR_EXT_CANON
            || self.manufacturer.to_ascii_lowercase().contains("canon")
            || self.vendor_extension_desc.contains("canon.com")
    }
}
