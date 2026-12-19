//! Waarden van Canon EOS-eigenschappen en hun betekenis: ISO, sluitertijd, diafragma,
//! beeldformaat, modusknop, transportstand, opslagbestemming en batterij.
//!
//! ISO, sluitertijd en diafragma gebruiken Canons APEX-achtige codering: 8 stappen per
//! lichtwaarde, met +3/+5 voor derde stops (en +4 voor halve). Zie de tabellen hieronder.

use nachtwacht_i18n::tr;

use super::pack::{Reader, Writer};
use crate::Result;

// ───────────────────────────── ISO ─────────────────────────────

/// ISO-codes van Canon (code, ISO). Auto = 0.
pub const ISO_TABLE: &[(u32, u32)] = &[
    (0x28, 6),
    (0x30, 12),
    (0x38, 25),
    (0x40, 50),
    (0x43, 64),
    (0x45, 80),
    (0x48, 100),
    (0x4B, 125),
    (0x4D, 160),
    (0x50, 200),
    (0x53, 250),
    (0x55, 320),
    (0x58, 400),
    (0x5B, 500),
    (0x5D, 640),
    (0x60, 800),
    (0x63, 1000),
    (0x65, 1250),
    (0x68, 1600),
    (0x6B, 2000),
    (0x6D, 2500),
    (0x70, 3200),
    (0x73, 4000),
    (0x75, 5000),
    (0x78, 6400),
    (0x7B, 8000),
    (0x7D, 10000),
    (0x80, 12800),
    (0x83, 16000),
    (0x85, 20000),
    (0x88, 25600),
    (0x8B, 32000),
    (0x8D, 40000),
    (0x90, 51200),
    (0x93, 64000),
    (0x95, 80000),
    (0x98, 102400),
    (0xA0, 204800),
    (0xA8, 409600),
    (0xB0, 819200),
];

pub const ISO_AUTO: u32 = 0;

/// ISO-getal bij een code (`None` voor Auto of onbekend).
pub fn iso_value(code: u32) -> Option<u32> {
    ISO_TABLE.iter().find(|(c, _)| *c == code).map(|(_, v)| *v)
}

pub fn iso_code(iso: u32) -> Option<u32> {
    ISO_TABLE.iter().find(|(_, v)| *v == iso).map(|(c, _)| *c)
}

/// Naam voor de keuzelijst: "ISO 800", of "ISO automatisch".
pub fn iso_label(code: u32) -> String {
    match iso_value(code) {
        Some(v) => format!("ISO {v}"),
        None if code == ISO_AUTO => tr!("ISO automatisch").to_string(),
        None => format!("ISO ({code:#x})"),
    }
}

/// De ISO-codes van een 6D als de camera (nog) geen lijst stuurde: Auto, 100…25600 in
/// derde stops plus de uitgebreide L (50), H1 (51200) en H2 (102400).
pub fn iso_list_6d() -> Vec<u32> {
    let mut v = vec![ISO_AUTO];
    v.extend(
        ISO_TABLE
            .iter()
            .filter(|(_, iso)| (50..=102_400).contains(iso))
            .filter(|(_, iso)| !matches!(iso, 64 | 80 | 32000 | 40000 | 64000 | 80000))
            .map(|(c, _)| *c),
    );
    v
}

// ───────────────────────────── Sluitertijd ─────────────────────────────

/// Sluitertijd "bulb" bij EOS.
pub const SHUTTER_BULB: u32 = 0x0C;
/// Oudere bulb-code (sommige camera's).
pub const SHUTTER_BULB_OLD: u32 = 0x04;
pub const SHUTTER_AUTO: u32 = 0x00;

/// Sluitertijden in derde stops: (code, naam, seconden).
pub const SHUTTER_TABLE: &[(u32, &str, f64)] = &[
    (0x10, "30\"", 30.0),
    (0x13, "25\"", 25.0),
    (0x15, "20\"", 20.0),
    (0x18, "15\"", 15.0),
    (0x1B, "13\"", 13.0),
    (0x1D, "10\"", 10.0),
    (0x20, "8\"", 8.0),
    (0x23, "6\"", 6.0),
    (0x25, "5\"", 5.0),
    (0x28, "4\"", 4.0),
    (0x2B, "3\"2", 3.2),
    (0x2D, "2\"5", 2.5),
    (0x30, "2\"", 2.0),
    (0x33, "1\"6", 1.6),
    (0x35, "1\"3", 1.3),
    (0x38, "1\"", 1.0),
    (0x3B, "0\"8", 0.8),
    (0x3D, "0\"6", 0.6),
    (0x40, "0\"5", 0.5),
    (0x43, "0\"4", 0.4),
    (0x45, "0\"3", 0.3),
    (0x48, "1/4", 0.25),
    (0x4B, "1/5", 0.2),
    (0x4D, "1/6", 1.0 / 6.0),
    (0x50, "1/8", 0.125),
    (0x53, "1/10", 0.1),
    (0x55, "1/13", 1.0 / 13.0),
    (0x58, "1/15", 1.0 / 15.0),
    (0x5B, "1/20", 0.05),
    (0x5D, "1/25", 0.04),
    (0x60, "1/30", 1.0 / 30.0),
    (0x63, "1/40", 0.025),
    (0x65, "1/50", 0.02),
    (0x68, "1/60", 1.0 / 60.0),
    (0x6B, "1/80", 0.0125),
    (0x6D, "1/100", 0.01),
    (0x70, "1/125", 0.008),
    (0x73, "1/160", 1.0 / 160.0),
    (0x75, "1/200", 0.005),
    (0x78, "1/250", 0.004),
    (0x7B, "1/320", 1.0 / 320.0),
    (0x7D, "1/400", 0.0025),
    (0x80, "1/500", 0.002),
    (0x83, "1/640", 1.0 / 640.0),
    (0x85, "1/800", 0.00125),
    (0x88, "1/1000", 0.001),
    (0x8B, "1/1250", 0.0008),
    (0x8D, "1/1600", 1.0 / 1600.0),
    (0x90, "1/2000", 0.0005),
    (0x93, "1/2500", 0.0004),
    (0x95, "1/3200", 1.0 / 3200.0),
    (0x98, "1/4000", 0.00025),
    (0x9B, "1/5000", 0.0002),
    (0x9D, "1/6400", 1.0 / 6400.0),
    (0xA0, "1/8000", 0.000125),
];

pub fn is_bulb_code(code: u32) -> bool {
    code == SHUTTER_BULB || code == SHUTTER_BULB_OLD
}

pub fn shutter_seconds(code: u32) -> Option<f64> {
    SHUTTER_TABLE
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, _, s)| *s)
}

pub fn shutter_label(code: u32) -> String {
    if is_bulb_code(code) {
        return "Bulb".to_string();
    }
    if code == SHUTTER_AUTO {
        return tr!("automatisch").to_string();
    }
    SHUTTER_TABLE
        .iter()
        .find(|(c, _, _)| *c == code)
        .map_or_else(|| format!("({code:#x})"), |(_, n, _)| n.to_string())
}

/// De code waarvan de tijd binnen 3 % van `seconds` ligt, uit de toegestane codes (of de
/// hele tabel als `allowed` leeg is).
pub fn shutter_code_for(seconds: f64, allowed: &[u32]) -> Option<u32> {
    SHUTTER_TABLE
        .iter()
        .filter(|(c, _, _)| allowed.is_empty() || allowed.contains(c))
        .find(|(_, _, s)| ((s - seconds) / seconds).abs() < 0.03)
        .map(|(c, _, _)| *c)
}

/// De dichtstbijzijnde sluitertijd (in lichtwaarden), uit de toegestane codes.
pub fn shutter_nearest(seconds: f64, allowed: &[u32]) -> Option<(u32, f64)> {
    SHUTTER_TABLE
        .iter()
        .filter(|(c, _, _)| allowed.is_empty() || allowed.contains(c))
        .map(|(c, _, s)| (*c, *s))
        .min_by(|a, b| {
            let da = (a.1 / seconds).ln().abs();
            let db = (b.1 / seconds).ln().abs();
            da.total_cmp(&db)
        })
}

// ───────────────────────────── Diafragma ─────────────────────────────

/// Diafragma's: (code, f-getal). Een telescoop heeft geen elektronisch diafragma; de camera
/// meldt dan 0 of laat de eigenschap weg.
pub const APERTURE_TABLE: &[(u32, f64)] = &[
    (0x08, 1.0),
    (0x0B, 1.1),
    (0x0C, 1.2),
    (0x10, 1.4),
    (0x13, 1.6),
    (0x15, 1.8),
    (0x18, 2.0),
    (0x1B, 2.2),
    (0x1D, 2.5),
    (0x20, 2.8),
    (0x23, 3.2),
    (0x25, 3.5),
    (0x28, 4.0),
    (0x2B, 4.5),
    (0x2D, 5.0),
    (0x30, 5.6),
    (0x33, 6.3),
    (0x35, 7.1),
    (0x38, 8.0),
    (0x3B, 9.0),
    (0x3D, 10.0),
    (0x40, 11.0),
    (0x43, 13.0),
    (0x45, 14.0),
    (0x48, 16.0),
    (0x4B, 18.0),
    (0x4D, 20.0),
    (0x50, 22.0),
    (0x53, 25.0),
    (0x55, 29.0),
    (0x58, 32.0),
];

/// f-getal bij een code; `None` = geen diafragma (telescoop, adapter zonder contacten).
pub fn aperture_value(code: u32) -> Option<f64> {
    APERTURE_TABLE
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, f)| *f)
}

pub fn aperture_label(code: Option<u32>) -> String {
    match code.and_then(aperture_value) {
        Some(f) => format!("f/{f}"),
        None => tr!("geen diafragma (telescoop)").to_string(),
    }
}

// ───────────────────────────── Modusknop ─────────────────────────────

/// Stand van de modusknop (AEModeDial / AutoExposureMode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeDial {
    Program,
    Tv,
    Av,
    Manual,
    Bulb,
    /// Gebruikersstand C1/C2/C3.
    Custom,
    /// Automatische en scènestanden.
    Auto,
    Movie,
    Other(u32),
}

impl ModeDial {
    pub fn from_code(c: u32) -> Self {
        match c {
            0 => Self::Program,
            1 => Self::Tv,
            2 => Self::Av,
            3 => Self::Manual,
            4 => Self::Bulb,
            7 | 0x10 | 0x11 => Self::Custom,
            0x14 => Self::Movie,
            5 | 6 | 8..=0x0F | 0x13 | 0x16 => Self::Auto,
            c => Self::Other(c),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Program => "P".into(),
            Self::Tv => "Tv".into(),
            Self::Av => "Av".into(),
            Self::Manual => "M".into(),
            Self::Bulb => "B".into(),
            Self::Custom => "C".into(),
            Self::Auto => tr!("automatisch").to_string(),
            Self::Movie => tr!("film").to_string(),
            Self::Other(c) => format!("({c:#x})"),
        }
    }
}

// ───────────────────────────── Transportstand ─────────────────────────────

pub fn drive_mode_label(code: u32) -> String {
    match code {
        0x00 => tr!("enkel beeld").to_string(),
        0x01 => tr!("continu").to_string(),
        0x04 => tr!("continu snel").to_string(),
        0x05 => tr!("continu langzaam").to_string(),
        0x06 | 0x13 => tr!("enkel beeld, stil").to_string(),
        0x14 => tr!("continu, stil").to_string(),
        0x07 => tr!("zelfontspanner continu").to_string(),
        0x10 => tr!("zelfontspanner 10 s").to_string(),
        0x11 => tr!("zelfontspanner 2 s").to_string(),
        c => format!("({c:#x})"),
    }
}

/// Transportstand "enkel beeld".
pub const DRIVE_SINGLE: u32 = 0;

// ───────────────────────────── Batterij ─────────────────────────────

/// Batterijstand naar procent (0 = bijna leeg, 1 = 50 %, 2 = vol, 4 = 75 %, 5 = 25 %).
pub fn battery_pct(code: u32) -> Option<u8> {
    match code {
        0 => Some(10),
        1 => Some(50),
        2 => Some(100),
        4 => Some(75),
        5 => Some(25),
        _ => None,
    }
}

// ───────────────────────────── Opslagbestemming ─────────────────────────────

/// Waar de camera het beeld bewaart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Destination {
    /// Alleen op de geheugenkaart; wij halen het daar op.
    Card,
    /// Alleen in het werkgeheugen; wij halen het op en de kaart blijft leeg.
    #[default]
    Computer,
    /// Op de kaart én naar de computer (als de camera dat aanbiedt).
    Both,
}

impl Destination {
    pub fn label(self) -> String {
        match self {
            Self::Card => tr!("geheugenkaart").to_string(),
            Self::Computer => tr!("computer").to_string(),
            Self::Both => tr!("kaart en computer").to_string(),
        }
    }
}

// ───────────────────────────── Beeldformaat ─────────────────────────────

/// Eén bestand in een beeldformaat: soort (1 = JPEG, 6 = RAW), grootte (0 = L/volledig) en
/// compressie (2 = normaal, 3 = fijn, 4 = verliesvrij RAW).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSpec {
    pub kind: u32,
    pub size: u32,
    pub compression: u32,
}

pub const KIND_JPEG: u32 = 1;
pub const KIND_RAW: u32 = 6;

/// Het beeldformaat: een of twee bestanden per opname.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageQuality(pub Vec<FileSpec>);

impl ImageQuality {
    /// Volledige RAW (geen mRAW/sRAW).
    pub fn raw() -> Self {
        Self(vec![FileSpec {
            kind: KIND_RAW,
            size: 0,
            compression: 4,
        }])
    }

    /// RAW plus JPEG groot/fijn.
    pub fn raw_jpeg() -> Self {
        Self(vec![
            FileSpec {
                kind: KIND_RAW,
                size: 0,
                compression: 4,
            },
            FileSpec {
                kind: KIND_JPEG,
                size: 0,
                compression: 3,
            },
        ])
    }

    pub fn jpeg_large_fine() -> Self {
        Self(vec![FileSpec {
            kind: KIND_JPEG,
            size: 0,
            compression: 3,
        }])
    }

    pub fn has_full_raw(&self) -> bool {
        self.0.iter().any(|f| f.kind == KIND_RAW && f.size == 0)
    }

    pub fn has_jpeg(&self) -> bool {
        self.0.iter().any(|f| f.kind == KIND_JPEG)
    }

    pub fn has_raw(&self) -> bool {
        self.0.iter().any(|f| f.kind == KIND_RAW)
    }

    pub fn label(&self) -> String {
        let parts: Vec<String> = self
            .0
            .iter()
            .map(|f| match (f.kind, f.size) {
                (KIND_RAW, 0) => "RAW".to_string(),
                (KIND_RAW, 1) => "mRAW".to_string(),
                (KIND_RAW, 2) => "sRAW".to_string(),
                (KIND_RAW, _) => "RAW?".to_string(),
                (KIND_JPEG, s) => {
                    let size = match s {
                        0 => "L",
                        1 => "M",
                        2 => "S",
                        _ => "S?",
                    };
                    if f.compression >= 3 {
                        format!("JPEG {size}")
                    } else {
                        format!("JPEG {size} ({})", tr!("normaal"))
                    }
                }
                _ => "?".to_string(),
            })
            .collect();
        parts.join(" + ")
    }

    /// Lees één formaat (u32 aantal, dan per bestand u32 lengte 0x10, soort, grootte,
    /// compressie).
    pub fn read(r: &mut Reader) -> Result<Self> {
        let n = r.u32()?;
        if !(1..=2).contains(&n) {
            return Err(crate::DeviceError::Io(tr!(
                "Onbekend beeldformaat van de camera ({n} bestanden)",
                n = n
            )));
        }
        let mut v = Vec::new();
        for _ in 0..n {
            let len = r.u32()? as usize;
            if len < 16 {
                return Err(crate::DeviceError::Io(
                    tr!("Onbekend beeldformaat van de camera").to_string(),
                ));
            }
            let kind = r.u32()?;
            let size = r.u32()?;
            let compression = r.u32()?;
            // langere vermeldingen: de rest overslaan
            r.bytes(len - 16)?;
            v.push(FileSpec {
                kind,
                size,
                compression,
            });
        }
        Ok(Self(v))
    }

    pub fn write(&self, w: &mut Writer) {
        w.u32(self.0.len() as u32);
        for f in &self.0 {
            w.u32(0x10).u32(f.kind).u32(f.size).u32(f.compression);
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        self.write(&mut w);
        w.into_vec()
    }
}

/// Wat de gebruiker wil: alleen RAW (aanbevolen voor astro) of RAW + JPEG.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormatPolicy {
    #[default]
    Raw,
    RawPlusJpeg,
}

impl FormatPolicy {
    pub fn quality(self) -> ImageQuality {
        match self {
            Self::Raw => ImageQuality::raw(),
            Self::RawPlusJpeg => ImageQuality::raw_jpeg(),
        }
    }

    /// Voldoet dit formaat al?
    pub fn accepts(self, q: &ImageQuality) -> bool {
        match self {
            Self::Raw => q.has_full_raw() && !q.has_jpeg() && q.0.len() == 1,
            Self::RawPlusJpeg => q.has_full_raw(),
        }
    }
}

// ───────────────────────────── Modellen ─────────────────────────────

/// Gegevens per cameramodel (openbare specificaties): beeldgrootte in pixels en pixelmaat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelSpec {
    pub name: &'static str,
    pub width: u32,
    pub height: u32,
    pub pixel_um: f64,
    /// Bit-diepte van de RAW.
    pub bits: u8,
}

pub const MODELS: &[ModelSpec] = &[
    ModelSpec {
        name: "Canon EOS 6D Mark II",
        width: 6240,
        height: 4160,
        pixel_um: 5.67,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 6D",
        width: 5472,
        height: 3648,
        pixel_um: 6.54,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 5D Mark IV",
        width: 6720,
        height: 4480,
        pixel_um: 5.36,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 5D Mark III",
        width: 5760,
        height: 3840,
        pixel_um: 6.25,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 5D Mark II",
        width: 5616,
        height: 3744,
        pixel_um: 6.41,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 7D Mark II",
        width: 5472,
        height: 3648,
        pixel_um: 4.09,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 7D",
        width: 5184,
        height: 3456,
        pixel_um: 4.30,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 80D",
        width: 6000,
        height: 4000,
        pixel_um: 3.72,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 70D",
        width: 5472,
        height: 3648,
        pixel_um: 4.10,
        bits: 14,
    },
    ModelSpec {
        name: "Canon EOS 60D",
        width: 5184,
        height: 3456,
        pixel_um: 4.30,
        bits: 14,
    },
];

/// Kleine camera's (APS-C, 18 en 24 MP) onder hun vele namen.
const APSC_18MP: &[&str] = &[
    "550D", "600D", "650D", "700D", "100D", "1200D", "1300D", "T2i", "T3i", "T4i", "T5i", "SL1",
];
const APSC_24MP: &[&str] = &[
    "750D", "760D", "77D", "800D", "200D", "250D", "850D", "2000D", "T6i", "T6s", "T7i", "SL2",
    "SL3", "T8i", "T7",
];

/// Model bij de naam uit DeviceInfo (langste overeenkomst wint: "6D Mark II" voor "6D").
pub fn model_spec(model: &str) -> Option<ModelSpec> {
    let m = model.trim();
    if let Some(s) = MODELS.iter().find(|s| s.name.eq_ignore_ascii_case(m)) {
        return Some(*s);
    }
    let tail = |name: &str| m.split_whitespace().any(|w| w.eq_ignore_ascii_case(name));
    if APSC_24MP.iter().any(|n| tail(n)) {
        return Some(ModelSpec {
            name: "Canon EOS (APS-C 24 MP)",
            width: 6000,
            height: 4000,
            pixel_um: 3.72,
            bits: 14,
        });
    }
    if APSC_18MP.iter().any(|n| tail(n)) {
        return Some(ModelSpec {
            name: "Canon EOS (APS-C 18 MP)",
            width: 5184,
            height: 3456,
            pixel_um: 4.30,
            bits: 14,
        });
    }
    None
}
