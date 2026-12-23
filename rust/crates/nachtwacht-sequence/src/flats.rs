//! Flats-assistent: de belichting zoeken waarbij het histogram op ongeveer 45 % van het
//! bereik staat, daarna N flats met die belichting maken (bij schemerflats de belichting per
//! opname bijsturen), de bijbehorende bias of dark-flats, alles in de nachtmap waar de
//! automatische verwerking ze vindt, en een controle van de flats (niveau per kleurkanaal,
//! afkappen, vignettering, gelijkmatigheid, stofdonuts).
//!
//! - [`measure_levels`], [`quality`]: rekenwerk op één beeld (geen apparaten).
//! - [`shutter_ladder`], [`next_exposure`]: welke belichting de volgende poging krijgt. Een
//!   DSLR in stand M kan alleen de sluitertijden uit de tabel van de camera (t/m 30 s; korter
//!   dan 1 s kan niet als bulb, omdat de eigen timing van de laptop daar te grof voor is).
//! - [`find_exposure`]: de zoektocht met de camera (ook gebruikt door de sequencer).
//! - [`FlatRun`]: de hele assistent op een eigen thread, af te breken.
//!
//! Mappen (zoals de sequencer ze maakt):
//! - flats: `<nacht>/<doel>/FLAT_auto_ISO800[_filter]/flat_*.fits` (IMAGETYP = FLAT);
//! - bias: `<nacht>/bias/BIAS_0s_ISO800/` (IMAGETYP = BIAS);
//! - dark-flats: `<nacht>/.darkflats/DARKFLAT_auto_ISO800/`. De map begint met een punt: de
//!   automatische verwerking slaat hem over (die kalibreert flats met de master-bias; een
//!   dark-flat zou daar als dark van een niet passende belichting tussen de overgeslagen
//!   bestanden komen). Voor een ander stapelprogramma staan ze klaar.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_devices::canon::props::SHUTTER_TABLE;
use nachtwacht_devices::capture::{CaptureInfo, SaveFormat};
use nachtwacht_devices::manager::{CancelToken, DeviceHub, EventLevel};
use nachtwacht_devices::{CameraCaps, DeviceKind, Exposure, Frame, GainMode, SensorType};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

use crate::model::{safe_name, FrameKind};

/// Doelniveau: het helderste kleurkanaal op dit deel van het bereik boven zwart.
pub const TARGET_LEVEL: f64 = 0.45;
/// Goed genoeg als het niveau binnen ± dit van het doel ligt (40–50 %).
pub const LEVEL_TOLERANCE: f64 = 0.05;
/// Een opname is bruikbaar tussen deze niveaus (schemerflats en de buren op de sluitertabel).
pub const USABLE: (f64, f64) = (0.30, 0.62);
/// Pixels op of boven dit deel van het bereik tellen als afgekapt.
const CLIP: f64 = 0.98;
/// Zo lang mag het flatpaneel over een opdracht doen (een klep is traag).
const PANEL_TIMEOUT: Duration = Duration::from_secs(60);

// ───────────────────────────── keuzes ─────────────────────────────

/// Waar het licht vandaan komt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlatSource {
    /// Lichtpaneel (of tablet) op de tubus.
    Panel,
    /// Wit T-shirt over de opening, tegen de lichte hemel of een lamp.
    Shirt,
    /// De schemerhemel: de helderheid verandert, dus per opname bijsturen.
    Sky,
}

impl FlatSource {
    pub fn key(self) -> &'static str {
        match self {
            FlatSource::Panel => "paneel",
            FlatSource::Shirt => "tshirt",
            FlatSource::Sky => "hemel",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "paneel" | "panel" => Some(FlatSource::Panel),
            "tshirt" | "t-shirt" | "shirt" => Some(FlatSource::Shirt),
            "hemel" | "sky" | "schemer" => Some(FlatSource::Sky),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FlatSource::Panel => tr!("lichtpaneel"),
            FlatSource::Shirt => tr!("T-shirt"),
            FlatSource::Sky => tr!("schemerhemel"),
        }
    }

    /// Eerste belichting van de zoektocht.
    pub fn first_exposure_s(self) -> f64 {
        match self {
            FlatSource::Panel => 0.1,
            FlatSource::Shirt => 0.5,
            FlatSource::Sky => 1.0,
        }
    }
}

/// Wat er na de flats komt om ze te kalibreren.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlatCalibration {
    /// Bias (kortste sluitertijd, telescoop afgedekt). Aanbevolen voor een Canon: de flats
    /// zijn kort, het donkerstroomdeel is dan te verwaarlozen, en de verwerking van Nightgazer
    /// kalibreert flats met de master-bias.
    Bias,
    /// Dark-flats: zelfde belichting en ISO als de flats, afgedekt.
    DarkFlats,
    /// Niets (er staat al een bias in de bibliotheek).
    Nothing,
}

impl FlatCalibration {
    pub fn key(self) -> &'static str {
        match self {
            FlatCalibration::Bias => "bias",
            FlatCalibration::DarkFlats => "darkflats",
            FlatCalibration::Nothing => "geen",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().as_str() {
            "bias" => Some(FlatCalibration::Bias),
            "darkflats" | "dark-flats" | "darkflat" => Some(FlatCalibration::DarkFlats),
            "geen" | "none" | "niets" => Some(FlatCalibration::Nothing),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FlatCalibration::Bias => tr!("bias"),
            FlatCalibration::DarkFlats => tr!("dark-flats"),
            FlatCalibration::Nothing => tr!("geen"),
        }
    }
}

/// Alle keuzes van de assistent.
#[derive(Debug, Clone)]
pub struct FlatOptions {
    pub source: FlatSource,
    pub count: u32,
    /// ISO (DSLR); gaat voor `gain`.
    pub iso: Option<u32>,
    pub gain: Option<i32>,
    pub bin: u8,
    pub filter: Option<String>,
    /// Doel (OBJECT en mapnaam); leeg = "flats".
    pub target: String,
    /// De nachtmap (`<map>/JJJJ-MM-DD`).
    pub night_dir: PathBuf,
    pub save: SaveFormat,
    pub target_level: f64,
    pub tolerance: f64,
    /// Kortste en langste belichting die de zoektocht mag kiezen (seconden). Korter dan
    /// ≈ 1/250 s geeft bij een spleetsluiter kans op een ongelijke belichting.
    pub min_exposure_s: f64,
    pub max_exposure_s: f64,
    /// Zwartniveau in ADU; `None` = uit de camera afleiden (zie [`black_level`]).
    pub black_adu: Option<f64>,
    pub calibration: FlatCalibration,
    pub calibration_count: u32,
    /// Pogingen voor de zoektocht.
    pub max_tries: u32,
    /// Sluitertijden; `None` = uit de camera (DSLR: de tabel, anders vrij).
    pub ladder: Option<Vec<f64>>,
    /// Schemerflats: zo lang (seconden, op de klok van de hub) wachten als het nog te licht is.
    pub sky_wait_s: f64,
    /// Vaste gegevens voor de FITS-header (telescoop, plaats …).
    pub info: CaptureInfo,
    /// Om afdekken vragen (bias, dark-flats). `false` = niet vragen (tests, of al afgedekt).
    pub ask_cover: bool,
    /// Een verbonden flatpaneel zelf bedienen als de bron het lichtpaneel is: lamp aan voor
    /// de flats, lamp uit (en de klep dicht) voor bias en dark-flats.
    pub use_panel: bool,
    /// Helderheid van het paneel in procenten van zijn hoogste stand.
    pub panel_pct: u32,
}

impl Default for FlatOptions {
    fn default() -> Self {
        Self {
            source: FlatSource::Panel,
            count: 25,
            iso: Some(800),
            gain: None,
            bin: 1,
            filter: None,
            target: String::new(),
            night_dir: PathBuf::from("."),
            save: SaveFormat::Fits,
            target_level: TARGET_LEVEL,
            tolerance: LEVEL_TOLERANCE,
            min_exposure_s: 1.0 / 250.0,
            max_exposure_s: 30.0,
            black_adu: None,
            calibration: FlatCalibration::Bias,
            calibration_count: 25,
            max_tries: 10,
            ladder: None,
            sky_wait_s: 1200.0,
            info: CaptureInfo::default(),
            ask_cover: true,
            use_panel: true,
            panel_pct: 50,
        }
    }
}

impl FlatOptions {
    /// Label van de set, ook de mapnaam: `FLAT_auto_ISO800`, `FLAT_auto_gain100_bin2_Ha`.
    pub fn label(&self, kind: &str) -> String {
        let mut s = format!("{kind}_auto");
        if kind == "BIAS" {
            s = "BIAS_0s".into();
        }
        if let Some(i) = self.iso {
            s.push_str(&format!("_ISO{i}"));
        } else if let Some(g) = self.gain {
            s.push_str(&format!("_gain{g}"));
        }
        if self.bin > 1 {
            s.push_str(&format!("_bin{}", self.bin));
        }
        if let Some(f) = self.filter.as_deref().filter(|f| !f.trim().is_empty()) {
            if kind != "BIAS" {
                s.push('_');
                s.push_str(&safe_name(f));
            }
        }
        s
    }

    fn target_name(&self) -> String {
        let t = self.target.trim();
        if t.is_empty() {
            "flats".into()
        } else {
            t.to_string()
        }
    }

    /// Map voor de flats.
    pub fn flat_dir(&self) -> PathBuf {
        self.night_dir
            .join(safe_name(&self.target_name()))
            .join(self.label("FLAT"))
    }

    pub fn bias_dir(&self) -> PathBuf {
        self.night_dir.join("bias").join(self.label("BIAS"))
    }

    pub fn darkflat_dir(&self) -> PathBuf {
        self.night_dir
            .join(".darkflats")
            .join(self.label("DARKFLAT"))
    }
}

// ───────────────────────────── meten ─────────────────────────────

/// Niveau van één kanaal: (mediaan − zwart) / (bereik − zwart).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelLevel {
    /// "R", "G", "B" of "L".
    pub name: &'static str,
    pub level: f64,
    pub median_adu: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatLevels {
    pub channels: Vec<ChannelLevel>,
    /// Het niveau van het helderste kanaal (daar sturen we op).
    pub brightest: f64,
    /// Deel van de pixels dat afgekapt is.
    pub clipped: f64,
}

impl FlatLevels {
    pub fn text(&self) -> String {
        let mut s = self
            .channels
            .iter()
            .map(|c| format!("{} {:.0} %", c.name, c.level * 100.0))
            .collect::<Vec<_>>()
            .join(" · ");
        if self.clipped > 1e-4 {
            s.push_str(&tr!(
                " · {p} % afgekapt",
                p = format!("{:.2}", self.clipped * 100.0)
            ));
        }
        s
    }
}

/// Kanaal van pixel (x, y): 0 = R, 1 = G, 2 = B (matrix R G / G B na de verschuiving).
fn bayer_channel(x: usize, y: usize, off: (u8, u8)) -> usize {
    let (a, b) = ((x + off.0 as usize) & 1, (y + off.1 as usize) & 1);
    match (a, b) {
        (0, 0) => 0,
        (1, 1) => 2,
        _ => 1,
    }
}

/// Mediaan uit een histogram.
fn hist_median(h: &[u32], n: u64) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let half = n.div_ceil(2);
    let mut acc = 0u64;
    for (v, c) in h.iter().enumerate() {
        acc += *c as u64;
        if acc >= half {
            return v as f64;
        }
    }
    0.0
}

/// De kanalen van een beeld als (naam, waarde-op-(x,y)) voor tellen; geeft per kanaal een
/// histogram (16 bit) en het aantal pixels, en het aantal afgekapte pixels.
fn channel_histograms(
    f: &Frame,
    clip_adu: u16,
) -> (Vec<&'static str>, Vec<Vec<u32>>, Vec<u64>, u64) {
    let (w, h) = (f.width as usize, f.height as usize);
    let planes = f.channels.max(1) as usize;
    let names: Vec<&'static str> = if planes == 3 || f.sensor == SensorType::Rggb {
        vec!["R", "G", "B"]
    } else {
        vec!["L"]
    };
    let mut hist = vec![vec![0u32; 65_536]; names.len()];
    let mut count = vec![0u64; names.len()];
    let mut clipped = 0u64;
    // hoogstens ≈ 1 miljoen pixels bekijken (stap in hele 2×2-blokken)
    let total = w * h;
    let step = if total > 1_000_000 {
        (((total as f64 / 1_000_000.0).sqrt().ceil() as usize) + 1) & !1
    } else {
        1
    }
    .max(1);
    for y0 in (0..h).step_by(step) {
        for dy in 0..(if step > 1 { 2 } else { 1 }) {
            let y = y0 + dy;
            if y >= h {
                continue;
            }
            for x0 in (0..w).step_by(step) {
                for dx in 0..(if step > 1 { 2 } else { 1 }) {
                    let x = x0 + dx;
                    if x >= w {
                        continue;
                    }
                    for p in 0..planes {
                        let v = f.data[p * total + y * w + x];
                        let c = if planes == 3 {
                            p
                        } else if names.len() == 3 {
                            bayer_channel(x, y, f.bayer_offset)
                        } else {
                            0
                        };
                        hist[c][v as usize] += 1;
                        count[c] += 1;
                        if v >= clip_adu {
                            clipped += 1;
                        }
                    }
                }
            }
        }
    }
    (names, hist, count, clipped)
}

/// Zwartniveau als het niet is opgegeven: een DSLR met 14 bit (Canon) 2048, met 12 bit 256,
/// een astrocamera 0 (de offset is daar klein ten opzichte van het bereik).
pub fn black_level(caps: Option<&CameraCaps>) -> f64 {
    match caps {
        Some(c)
            if matches!(c.gain, GainMode::List(_)) && c.max_adu > 4095 && c.max_adu <= 16383 =>
        {
            2048.0
        }
        Some(c) if matches!(c.gain, GainMode::List(_)) && c.max_adu <= 4095 => 256.0,
        _ => 0.0,
    }
}

/// Niveaus per kanaal.
pub fn measure_levels(f: &Frame, max_adu: u32, black: f64) -> FlatLevels {
    let max = if max_adu == 0 { 65535 } else { max_adu } as f64;
    let clip = (black + CLIP * (max - black)).min(65535.0) as u16;
    let (names, hist, count, clipped) = channel_histograms(f, clip);
    let range = (max - black).max(1.0);
    let channels: Vec<ChannelLevel> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let m = hist_median(&hist[i], count[i]);
            ChannelLevel {
                name: n,
                level: ((m - black) / range).clamp(0.0, 1.0),
                median_adu: m,
            }
        })
        .collect();
    let all: u64 = count.iter().sum();
    FlatLevels {
        brightest: channels.iter().map(|c| c.level).fold(0.0, f64::max),
        channels,
        clipped: if all > 0 {
            clipped as f64 / all as f64
        } else {
            0.0
        },
    }
}

/// Wat de controle van een flat zegt.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatQuality {
    pub levels: FlatLevels,
    /// Licht in de donkerste hoek ten opzichte van het midden (1 = geen vignettering).
    pub corner_ratio: f64,
    /// Grootste verschil tussen tegenoverliggende randen, ten opzichte van het midden
    /// (scheef licht: paneel niet vlak, schemerhemel met verloop, lek).
    pub asymmetry: f64,
    /// Kleine donkere vlekken (stof op de sensor of het filter).
    pub dust_spots: usize,
    /// Opmerkingen in gewone taal.
    pub notes: Vec<String>,
    /// Bruikbaar (niveau en afkappen goed).
    pub ok: bool,
}

/// Kleine beeldjes van één kanaal (gemiddelde per blok van `cell` × `cell` pixels).
fn cell_grid(f: &Frame, black: f64, cell: usize) -> (Vec<f64>, usize, usize) {
    let (w, h) = (f.width as usize, f.height as usize);
    let total = w * h;
    let planes = f.channels.max(1) as usize;
    let gw = (w / cell).max(1);
    let gh = (h / cell).max(1);
    let mut sum = vec![0.0; gw * gh];
    let mut n = vec![0u32; gw * gh];
    let bayer = planes == 1 && f.sensor == SensorType::Rggb;
    for y in 0..gh * cell {
        for x in 0..gw * cell {
            let (v, use_it) = if planes == 3 {
                (f.data[total + y * w + x], true) // groen vlak
            } else {
                (
                    f.data[y * w + x],
                    !bayer || bayer_channel(x, y, f.bayer_offset) == 1,
                )
            };
            if use_it {
                let i = (y / cell) * gw + x / cell;
                sum[i] += v as f64 - black;
                n[i] += 1;
            }
        }
    }
    let g = sum
        .iter()
        .zip(&n)
        .map(|(s, c)| if *c > 0 { s / *c as f64 } else { 0.0 })
        .collect();
    (g, gw, gh)
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// De controle van één flat.
pub fn quality(f: &Frame, max_adu: u32, black: f64, opts_target: f64, tol: f64) -> FlatQuality {
    let levels = measure_levels(f, max_adu, black);
    let mut notes = Vec::new();
    // blokjes van ≈ 1/64 van de breedte
    let cell = ((f.width as usize) / 64).max(4) & !1;
    let (g, gw, gh) = cell_grid(f, black, cell.max(2));
    let at = |x: usize, y: usize| g[y.min(gh - 1) * gw + x.min(gw - 1)];
    let bx = (gw / 8).max(1);
    let by = (gh / 8).max(1);
    let boxed = |x0: usize, y0: usize| {
        let mut v = vec![];
        for y in y0..(y0 + by).min(gh) {
            for x in x0..(x0 + bx).min(gw) {
                v.push(at(x, y));
            }
        }
        median(v)
    };
    let centre = boxed(gw.saturating_sub(bx) / 2, gh.saturating_sub(by) / 2).max(1e-9);
    let corners = [
        boxed(0, 0),
        boxed(gw - bx, 0),
        boxed(0, gh - by),
        boxed(gw - bx, gh - by),
    ];
    let corner_ratio = corners.iter().cloned().fold(f64::INFINITY, f64::min) / centre;
    let left = boxed(0, (gh - by) / 2);
    let right = boxed(gw - bx, (gh - by) / 2);
    let top = boxed((gw - bx) / 2, 0);
    let bottom = boxed((gw - bx) / 2, gh - by);
    let asymmetry = ((left - right).abs().max((top - bottom).abs())) / centre;
    // stof: blokjes die duidelijk donkerder zijn dan hun omgeving
    let r = 4usize;
    let mut dark = vec![false; gw * gh];
    for y in 0..gh {
        for x in 0..gw {
            let mut v = vec![];
            for yy in y.saturating_sub(r)..(y + r + 1).min(gh) {
                for xx in x.saturating_sub(r)..(x + r + 1).min(gw) {
                    v.push(at(xx, yy));
                }
            }
            let base = median(v);
            if base > 0.0 && at(x, y) < base * 0.985 {
                dark[y * gw + x] = true;
            }
        }
    }
    let mut seen = vec![false; gw * gh];
    let mut dust = 0;
    for i in 0..gw * gh {
        if !dark[i] || seen[i] {
            continue;
        }
        let mut stack = vec![i];
        seen[i] = true;
        let mut size = 0;
        while let Some(j) = stack.pop() {
            size += 1;
            let (x, y) = (j % gw, j / gw);
            let nb = [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ];
            for (nx, ny) in nb {
                if nx < gw && ny < gh {
                    let k = ny * gw + nx;
                    if dark[k] && !seen[k] {
                        seen[k] = true;
                        stack.push(k);
                    }
                }
            }
        }
        if (2..=60).contains(&size) {
            dust += 1;
        }
    }
    let lo = opts_target - tol;
    let hi = opts_target + tol;
    let level_ok = (USABLE.0..=USABLE.1).contains(&levels.brightest);
    if levels.brightest < lo {
        notes.push(tr!(
            "Niveau {p} %: wat laag (doel {a}–{b} %).",
            p = format!("{:.0}", levels.brightest * 100.0),
            a = format!("{:.0}", lo * 100.0),
            b = format!("{:.0}", hi * 100.0)
        ));
    } else if levels.brightest > hi {
        notes.push(tr!(
            "Niveau {p} %: wat hoog (doel {a}–{b} %).",
            p = format!("{:.0}", levels.brightest * 100.0),
            a = format!("{:.0}", lo * 100.0),
            b = format!("{:.0}", hi * 100.0)
        ));
    }
    let clip_ok = levels.clipped < 0.001;
    if !clip_ok {
        notes.push(tr!(
            "{p} % van de pixels is afgekapt: korter belichten of minder licht.",
            p = format!("{:.2}", levels.clipped * 100.0)
        ));
    }
    if let Some(min) = levels
        .channels
        .iter()
        .map(|c| c.level)
        .reduce(f64::min)
        .filter(|_| levels.channels.len() == 3)
    {
        if min < 0.08 {
            notes.push(tr!(
                "Eén kleurkanaal krijgt erg weinig licht ({p} %): een warmer of witter paneel helpt tegen ruis in de flat.",
                p = format!("{:.0}", min * 100.0)
            ));
        }
    }
    if corner_ratio < 0.5 {
        notes.push(tr!(
            "Sterke vignettering: de hoeken krijgen {p} % van het licht in het midden. Dat is wat de flat moet corrigeren, maar controleer de coma-corrector en de afstand tot de sensor.",
            p = format!("{:.0}", corner_ratio * 100.0)
        ));
    }
    if asymmetry > 0.05 {
        notes.push(tr!(
            "Het licht is scheef ({p} % verschil tussen tegenoverliggende randen): leg het paneel vlak, of neem schemerflats hoog aan de hemel, weg van de zon.",
            p = format!("{:.0}", asymmetry * 100.0)
        ));
    }
    if dust > 0 {
        notes.push(tr!(
            "{n} stofvlek(ken) gezien: de flat haalt ze weg, zolang er tussen lights en flats niets verschuift.",
            n = dust
        ));
    }
    FlatQuality {
        ok: level_ok && clip_ok,
        levels,
        corner_ratio,
        asymmetry,
        dust_spots: dust,
        notes,
    }
}

// ───────────────────────────── belichting kiezen ─────────────────────────────

/// Sluitertijden van een DSLR (de tabel van de camera, t/m 30 s), oplopend. `None` voor een
/// camera die elke tijd kan.
pub fn shutter_ladder(caps: Option<&CameraCaps>) -> Option<Vec<f64>> {
    let c = caps?;
    if !matches!(c.gain, GainMode::List(_)) {
        return None;
    }
    let mut v: Vec<f64> = SHUTTER_TABLE
        .iter()
        .map(|(_, _, s)| *s)
        .filter(|s| *s >= c.exposure_min_s.max(0.0) - 1e-9 && *s <= c.exposure_max_s.max(1.0))
        .collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    Some(v)
}

/// De sluitertijd uit de ladder het dichtst bij `t` (in lichtwaarden), binnen [min, max].
pub fn snap(t: f64, ladder: Option<&[f64]>, min: f64, max: f64) -> f64 {
    let t = t.clamp(min, max);
    match ladder {
        Some(l) if !l.is_empty() => {
            let ok: Vec<f64> = l
                .iter()
                .cloned()
                .filter(|s| *s >= min * 0.97 && *s <= max * 1.03)
                .collect();
            let src = if ok.is_empty() { l.to_vec() } else { ok };
            src.into_iter()
                .min_by(|a, b| (a / t).ln().abs().total_cmp(&(b / t).ln().abs()))
                .unwrap_or(t)
        }
        _ => t,
    }
}

/// De volgende belichting: evenredig met hoeveel licht er nog mist (hoogstens ×8 of ÷8 per
/// stap), op de ladder. Afgekapt (of bijna wit) telt als "veel te licht".
pub fn next_exposure(
    t: f64,
    levels: &FlatLevels,
    target: f64,
    ladder: Option<&[f64]>,
    min: f64,
    max: f64,
) -> f64 {
    let lvl = levels.brightest;
    let factor = if lvl >= 0.95 || levels.clipped > 0.05 {
        1.0 / 8.0
    } else {
        (target / lvl.max(1e-3)).clamp(1.0 / 8.0, 8.0)
    };
    snap(t * factor, ladder, min, max)
}

/// Uitkomst van de zoektocht.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FlatTry {
    pub exposure_s: f64,
    pub levels: FlatLevels,
    /// Midden van de belichting; nodig om bij schemerflats het verloop van de helderheid
    /// te volgen.
    #[serde(skip)]
    pub mid: Option<DateTime<Utc>>,
}

/// Waarom de zoektocht stopt.
#[derive(Debug, Clone, PartialEq)]
pub enum FindError {
    Cancelled,
    /// Ook bij de kortste tijd te licht.
    TooBright(String),
    /// Ook bij de langste tijd te donker.
    TooDark(String),
    Camera(String),
    NotFound(String),
}

impl std::fmt::Display for FindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FindError::Cancelled => f.write_str(tr!("afgebroken")),
            FindError::TooBright(s)
            | FindError::TooDark(s)
            | FindError::Camera(s)
            | FindError::NotFound(s) => f.write_str(s),
        }
    }
}

/// ISO-waarde → index in de lijst van de camera (zoals de sequencer).
pub fn gain_for(caps: Option<&CameraCaps>, iso: Option<u32>, gain: Option<i32>) -> Option<i32> {
    let Some(iso) = iso else {
        return gain;
    };
    match caps.map(|c| &c.gain) {
        Some(GainMode::List(names)) => names
            .iter()
            .position(|n| {
                let d: String = n
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                d.parse::<u32>().ok() == Some(iso)
            })
            .map(|i| i as i32)
            .or(gain),
        _ => gain,
    }
}

/// Zoek de belichting met de camera van `hub`. `on_try` hoort elke poging. Geeft de gekozen
/// tijd en de laatste meting.
#[allow(clippy::too_many_arguments)]
pub fn find_exposure(
    hub: &DeviceHub,
    o: &FlatOptions,
    start_s: f64,
    cancel: &CancelToken,
    mut on_try: impl FnMut(&FlatTry),
) -> Result<FlatTry, FindError> {
    let caps = hub.snapshot().camera.and_then(|c| c.caps);
    let ladder = o.ladder.clone().or_else(|| shutter_ladder(caps.as_ref()));
    let max_adu = caps.as_ref().map(|c| c.max_adu).unwrap_or(65535);
    let black = o.black_adu.unwrap_or_else(|| black_level(caps.as_ref()));
    let min = o
        .min_exposure_s
        .max(caps.as_ref().map(|c| c.exposure_min_s).unwrap_or(0.0));
    let max = o.max_exposure_s.min(
        caps.as_ref()
            .map(|c| c.exposure_max_s)
            .unwrap_or(f64::MAX)
            .max(min),
    );
    let gain = gain_for(caps.as_ref(), o.iso, o.gain);
    let mut t = snap(start_s, ladder.as_deref(), min, max);
    let mut tried: Vec<FlatTry> = vec![];
    for _ in 0..o.max_tries.max(1) {
        if cancel.is_cancelled() {
            return Err(FindError::Cancelled);
        }
        let f = hub
            .expose_and_wait(
                Exposure {
                    seconds: t,
                    light: true,
                    bin: o.bin.max(1),
                    gain,
                    offset: None,
                    subframe: None,
                },
                cancel,
            )
            .map_err(|e| {
                if cancel.is_cancelled() {
                    FindError::Cancelled
                } else {
                    FindError::Camera(e.to_string())
                }
            })?;
        let levels = measure_levels(&f, max_adu, black);
        let tr_ = FlatTry {
            exposure_s: t,
            levels,
            mid: Some(f.start + chrono::Duration::milliseconds((t * 500.0) as i64)),
        };
        on_try(&tr_);
        let ok = (tr_.levels.brightest - o.target_level).abs() <= o.tolerance
            && tr_.levels.clipped < 0.001;
        tried.push(tr_.clone());
        if ok {
            return Ok(tr_);
        }
        let next = next_exposure(t, &tr_.levels, o.target_level, ladder.as_deref(), min, max);
        let same = |a: f64, b: f64| (a / b - 1.0).abs() < 0.01;
        if same(next, t) {
            // De sluitertabel heeft geen stap die dichter bij het doel komt (of we zitten aan
            // de grens): een bruikbaar niveau is dan goed genoeg. Dit gebeurt ook als het licht
            // tijdens het zoeken verandert (schemer).
            if (USABLE.0..=USABLE.1).contains(&tr_.levels.brightest) && tr_.levels.clipped < 0.001 {
                return Ok(tr_);
            }
            if tr_.levels.brightest > o.target_level {
                return Err(FindError::TooBright(tr!(
                    "Te veel licht: ook bij {t} is het niveau {p} %. Dim het paneel, leg er een extra laag wit papier of T-shirt over, of wacht (schemer) tot het donkerder is.",
                    t = exposure_text(t),
                    p = format!("{:.0}", tr_.levels.brightest * 100.0)
                )));
            }
            return Err(FindError::TooDark(tr!(
                "Te weinig licht: ook bij {t} is het niveau maar {p} %. Zet het paneel feller, of neem een hogere ISO.",
                t = exposure_text(t),
                p = format!("{:.0}", tr_.levels.brightest * 100.0)
            )));
        }
        if let Some(prev) = tried.iter().find(|x| same(x.exposure_s, next)) {
            // heen en weer tussen twee buren op de ladder: de beste van de twee
            let best = [prev.clone(), tried.last().cloned().expect("poging")]
                .into_iter()
                .filter(|x| x.levels.clipped < 0.001)
                .min_by(|a, b| {
                    (a.levels.brightest / o.target_level)
                        .ln()
                        .abs()
                        .total_cmp(&(b.levels.brightest / o.target_level).ln().abs())
                });
            if let Some(b) = best.filter(|b| (USABLE.0..=USABLE.1).contains(&b.levels.brightest)) {
                return Ok(b);
            }
        }
        t = next;
    }
    Err(FindError::NotFound(tr!(
        "Geen goede belichting gevonden na {n} pogingen (verandert het licht?).",
        n = tried.len()
    )))
}

/// Belichtingstijd als tekst: "1/50 s", "0,4 s", "2 s".
pub fn exposure_text(t: f64) -> String {
    if t < 0.3 && t > 0.0 {
        let n = (1.0 / t).round();
        format!("1/{n:.0} s")
    } else if (t - t.round()).abs() < 1e-6 {
        format!("{t:.0} s")
    } else {
        format!("{t:.2} s").replace('.', ",")
    }
}

/// Mediaan van de ISO van de lights in de nachtmap (en het filter), om de flats op dezelfde
/// ISO te maken. `target`: alleen lights van dit doel.
pub fn lights_settings(night_dir: &Path, target: Option<&str>) -> Option<(i64, Option<String>)> {
    use nachtwacht_imaging::session::{scan, FrameKind as K};
    let frames = scan(night_dir);
    let mut lights: Vec<_> = frames
        .into_iter()
        .filter(|f| f.kind == Some(K::Light))
        .filter(|f| {
            target.is_none_or(|t| {
                f.object
                    .as_deref()
                    .is_some_and(|o| o.trim().eq_ignore_ascii_case(t.trim()))
            })
        })
        .collect();
    if lights.is_empty() {
        return None;
    }
    lights.sort_by_key(|f| f.iso.unwrap_or(0));
    let iso = lights[lights.len() / 2].iso?;
    Some((iso, lights[lights.len() / 2].filter.clone()))
}

// ───────────────────────────── de assistent ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum FlatPhase {
    Starting,
    /// De belichting zoeken.
    Finding,
    /// Flats maken.
    Capturing,
    /// Schemer: wachten tot het donkerder is.
    WaitingForSky,
    /// Wacht op de gebruiker (afdekken).
    WaitingForUser,
    /// Bias of dark-flats maken.
    Calibration,
    Done,
    Cancelled,
    Failed(String),
}

impl FlatPhase {
    pub fn finished(&self) -> bool {
        matches!(
            self,
            FlatPhase::Done | FlatPhase::Cancelled | FlatPhase::Failed(_)
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlatLog {
    pub time: DateTime<Utc>,
    pub level: EventLevel,
    pub text: String,
}

/// Alles wat de interface laat zien.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatSnapshot {
    pub phase: FlatPhase,
    pub source: FlatSource,
    pub tries: Vec<FlatTry>,
    /// De gekozen (of laatste) belichting.
    pub exposure_s: Option<f64>,
    pub done: u32,
    pub total: u32,
    pub calib_done: u32,
    pub calib_total: u32,
    /// Niveaus van de laatste flat.
    pub last: Option<FlatLevels>,
    /// Belichting en niveau per bewaarde flat.
    pub frames: Vec<(f64, f64)>,
    /// Afgekeurde opnames (schemer, buiten het bruikbare bereik).
    pub rejected: u32,
    pub quality: Option<FlatQuality>,
    pub prompt: Option<String>,
    pub log: Vec<FlatLog>,
    pub dir: PathBuf,
    pub calib_dir: Option<PathBuf>,
    pub files: Vec<PathBuf>,
}

struct Shared {
    snap: Mutex<FlatSnapshot>,
    cancel: CancelToken,
    answer: Mutex<Option<bool>>,
    /// De assistent heeft de lamp van het paneel aangezet.
    lit: std::sync::atomic::AtomicBool,
    /// De assistent heeft de klep van het paneel dichtgedaan.
    closed_cover: std::sync::atomic::AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Een lopende flats-assistent.
pub struct FlatRun {
    shared: Arc<Shared>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl FlatRun {
    pub fn start(hub: Arc<DeviceHub>, opts: FlatOptions) -> Arc<Self> {
        let snap = FlatSnapshot {
            phase: FlatPhase::Starting,
            source: opts.source,
            tries: vec![],
            exposure_s: None,
            done: 0,
            total: opts.count,
            calib_done: 0,
            calib_total: if opts.calibration == FlatCalibration::Nothing {
                0
            } else {
                opts.calibration_count
            },
            last: None,
            frames: vec![],
            rejected: 0,
            quality: None,
            prompt: None,
            log: vec![],
            dir: opts.flat_dir(),
            calib_dir: match opts.calibration {
                FlatCalibration::Bias => Some(opts.bias_dir()),
                FlatCalibration::DarkFlats => Some(opts.darkflat_dir()),
                FlatCalibration::Nothing => None,
            },
            files: vec![],
        };
        let shared = Arc::new(Shared {
            snap: Mutex::new(snap),
            cancel: CancelToken::new(),
            answer: Mutex::new(None),
            lit: Default::default(),
            closed_cover: Default::default(),
        });
        let s2 = shared.clone();
        let th = std::thread::Builder::new()
            .name("flats".into())
            .spawn(move || {
                let w = Worker {
                    hub,
                    o: opts,
                    sh: s2,
                };
                w.run();
            })
            .ok();
        Arc::new(Self {
            shared,
            thread: Mutex::new(th),
        })
    }

    pub fn snapshot(&self) -> FlatSnapshot {
        lock(&self.shared.snap).clone()
    }

    pub fn cancel(&self) {
        self.shared.cancel.cancel();
    }

    pub fn answer(&self, yes: bool) {
        *lock(&self.shared.answer) = Some(yes);
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.shared.snap).phase.finished()
    }

    pub fn wait(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if self.is_finished() {
                if let Some(t) = lock(&self.thread).take() {
                    let _ = t.join();
                }
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

impl Drop for FlatRun {
    fn drop(&mut self) {
        self.shared.cancel.cancel();
    }
}

enum Stop {
    Cancelled,
    Failed(String),
}

struct Worker {
    hub: Arc<DeviceHub>,
    o: FlatOptions,
    sh: Arc<Shared>,
}

impl Worker {
    fn snap(&self, f: impl FnOnce(&mut FlatSnapshot)) {
        f(&mut lock(&self.sh.snap));
    }

    fn log(&self, level: EventLevel, text: impl Into<String>) {
        let text = text.into();
        let now = self.hub.now();
        self.snap(|s| {
            s.log.push(FlatLog {
                time: now,
                level,
                text: text.clone(),
            });
            if s.log.len() > 300 {
                s.log.drain(..50);
            }
        });
        self.hub.log(
            Some(DeviceKind::Camera),
            level,
            format!("{} {text}", tr!("Flats:")),
        );
    }

    fn phase(&self, p: FlatPhase) {
        self.snap(|s| s.phase = p);
    }

    /// Het verbonden flatpaneel, als de assistent het mag bedienen.
    fn panel(&self) -> Option<nachtwacht_devices::FlatPanelStatus> {
        if !self.o.use_panel || self.o.source != FlatSource::Panel {
            return None;
        }
        self.hub
            .snapshot()
            .flat_panel
            .filter(|v| v.state.conn == nachtwacht_devices::manager::ConnState::Connected)
            .and_then(|v| v.status)
    }

    fn panel_cmd(&self, what: &str, r: nachtwacht_devices::Result<()>) -> Result<(), Stop> {
        r.map_err(|e| {
            if self.sh.cancel.is_cancelled() {
                Stop::Cancelled
            } else {
                Stop::Failed(tr!("{w} mislukt: {e}", w = what, e = e.to_string()))
            }
        })
    }

    /// Lamp van het paneel aan op `level` (klep eerst dicht als die er is). `false` = er is
    /// geen paneel met een lamp; dan zorgt de gebruiker zelf voor het licht.
    fn panel_on(&self, level: i32) -> Result<bool, Stop> {
        use nachtwacht_devices::{CoverState, LightState};
        let Some(st) = self.panel() else {
            return Ok(false);
        };
        if st.light == LightState::NotPresent {
            return Ok(false);
        }
        if st.cover != CoverState::NotPresent && st.cover != CoverState::Closed {
            self.log(EventLevel::Info, tr!("Klep van het flatpaneel sluiten."));
            self.panel_cmd(
                tr!("Klep sluiten"),
                self.hub
                    .panel_cover_and_wait(false, PANEL_TIMEOUT, &self.sh.cancel),
            )?;
            self.sh
                .closed_cover
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
        self.panel_cmd(
            tr!("Lamp aanzetten"),
            self.hub
                .panel_light_and_wait(Some(level), PANEL_TIMEOUT, &self.sh.cancel),
        )?;
        self.sh.lit.store(true, std::sync::atomic::Ordering::SeqCst);
        self.log(
            EventLevel::Info,
            tr!(
                "Flatpaneel aan op {a} van {b}.",
                a = level,
                b = st.max_brightness.max(1)
            ),
        );
        Ok(true)
    }

    /// Lamp uit voor bias en dark-flats. `true` = het paneel dekt de telescoop ook af (klep
    /// dicht), dus de vraag om af te dekken is niet nodig.
    fn panel_dark(&self) -> Result<bool, Stop> {
        use nachtwacht_devices::{CoverState, LightState};
        let Some(st) = self.panel() else {
            return Ok(false);
        };
        if st.light != LightState::NotPresent && st.light != LightState::Off {
            self.panel_cmd(
                tr!("Lamp uitzetten"),
                self.hub
                    .panel_light_and_wait(None, PANEL_TIMEOUT, &self.sh.cancel),
            )?;
            self.sh
                .lit
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
        match st.cover {
            CoverState::NotPresent => Ok(false),
            CoverState::Closed => Ok(true),
            _ => {
                self.panel_cmd(
                    tr!("Klep sluiten"),
                    self.hub
                        .panel_cover_and_wait(false, PANEL_TIMEOUT, &self.sh.cancel),
                )?;
                self.sh
                    .closed_cover
                    .store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(true)
            }
        }
    }

    /// Na afloop (ook na een fout of afbreken): lamp uit, en de klep weer open als de
    /// assistent hem zelf dicht deed.
    fn panel_release(&self) {
        use std::sync::atomic::Ordering;
        let fresh = CancelToken::new();
        if self.sh.lit.swap(false, Ordering::SeqCst) {
            let _ = self.hub.panel_light_and_wait(None, PANEL_TIMEOUT, &fresh);
        }
        if self.sh.closed_cover.swap(false, Ordering::SeqCst) {
            let _ = self.hub.panel_cover_and_wait(true, PANEL_TIMEOUT, &fresh);
            self.log(EventLevel::Info, tr!("Flatpaneel uit, klep weer open."));
        }
    }

    fn run(&self) {
        let r = self.run_inner();
        self.panel_release();
        match r {
            Ok(()) => self.phase(FlatPhase::Done),
            Err(Stop::Cancelled) => {
                self.hub.abort_exposure();
                self.log(EventLevel::Warn, tr!("Afgebroken."));
                self.phase(FlatPhase::Cancelled);
            }
            Err(Stop::Failed(e)) => {
                self.log(EventLevel::Error, e.clone());
                self.phase(FlatPhase::Failed(e));
            }
        }
        self.snap(|s| s.prompt = None);
    }

    fn check(&self) -> Result<(), Stop> {
        if self.sh.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn ask(&self, q: String) -> Result<bool, Stop> {
        *lock(&self.sh.answer) = None;
        let prev = lock(&self.sh.snap).phase.clone();
        self.snap(|s| {
            s.prompt = Some(q);
            s.phase = FlatPhase::WaitingForUser;
        });
        loop {
            self.check()?;
            if let Some(a) = lock(&self.sh.answer).take() {
                self.snap(|s| {
                    s.prompt = None;
                    s.phase = prev;
                });
                return Ok(a);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn caps(&self) -> Option<CameraCaps> {
        self.hub.snapshot().camera.and_then(|c| c.caps)
    }

    fn expose(&self, t: f64, light: bool) -> Result<Arc<Frame>, Stop> {
        let caps = self.caps();
        let gain = gain_for(caps.as_ref(), self.o.iso, self.o.gain);
        self.hub
            .expose_and_wait(
                Exposure {
                    seconds: t,
                    light,
                    bin: self.o.bin.max(1),
                    gain,
                    offset: None,
                    subframe: None,
                },
                &self.sh.cancel,
            )
            .map_err(|e| {
                if self.sh.cancel.is_cancelled() {
                    Stop::Cancelled
                } else {
                    Stop::Failed(tr!("Opname mislukt: {e}", e = e.to_string()))
                }
            })
    }

    fn info(&self) -> CaptureInfo {
        let snap = CaptureInfo::from_snapshot(&self.hub.snapshot());
        let mut i = self.o.info.clone();
        i.ra_dec_j2000 = snap.ra_dec_j2000;
        i.alt_az = snap.alt_az;
        i.pier_side = snap.pier_side;
        i.focuser_position = snap.focuser_position;
        i.focuser_temp_c = snap.focuser_temp_c;
        i.filter = self.o.filter.clone().or(snap.filter);
        i.gain_names = snap.gain_names;
        i.object = Some(self.o.target_name());
        i
    }

    fn save(&self, f: &Frame, dir: &Path, kind: FrameKind) -> Result<PathBuf, Stop> {
        let paths = crate::engine::save_frame(f, &self.info(), dir, self.o.save, kind)
            .map_err(Stop::Failed)?;
        let p = paths.first().cloned().unwrap_or_default();
        self.snap(|s| s.files.push(p.clone()));
        Ok(p)
    }

    fn run_inner(&self) -> Result<(), Stop> {
        let Some(caps) = self.caps() else {
            return Err(Stop::Failed(tr!("Verbind eerst de camera.").to_string()));
        };
        let max_adu = caps.max_adu;
        let black = self.o.black_adu.unwrap_or_else(|| black_level(Some(&caps)));
        let ladder = self
            .o
            .ladder
            .clone()
            .or_else(|| shutter_ladder(Some(&caps)));
        let min = self.o.min_exposure_s.max(caps.exposure_min_s);
        let max = self.o.max_exposure_s.min(caps.exposure_max_s.max(min));
        self.log(
            EventLevel::Info,
            tr!(
                "{n} flats met {s}, doel {p} % van het bereik in het helderste kanaal.",
                n = self.o.count,
                s = self.o.source.label(),
                p = format!("{:.0}", self.o.target_level * 100.0)
            ),
        );
        // een verbonden flatpaneel gaat vanzelf aan
        let panel_max = self.panel().map(|p| p.max_brightness.max(1));
        let mut panel_level =
            panel_max.map(|m| ((m * self.o.panel_pct.clamp(1, 100) as i32 + 50) / 100).max(1));
        if let Some(level) = panel_level {
            if !self.panel_on(level)? {
                panel_level = None;
            }
        }
        // zoeken (schemer: wachten zolang het te licht is)
        self.phase(FlatPhase::Finding);
        let wait_until =
            self.hub.now() + chrono::Duration::milliseconds((self.o.sky_wait_s * 1000.0) as i64);
        let mut start = self.o.source.first_exposure_s();
        let found = loop {
            self.check()?;
            let r = find_exposure(&self.hub, &self.o, start, &self.sh.cancel, |t| {
                self.snap(|s| {
                    s.tries.push(t.clone());
                    s.exposure_s = Some(t.exposure_s);
                    s.last = Some(t.levels.clone());
                });
                self.log(
                    EventLevel::Info,
                    tr!(
                        "Proef {t}: {l}",
                        t = exposure_text(t.exposure_s),
                        l = t.levels.text()
                    ),
                );
            });
            match r {
                Ok(t) => break t,
                Err(FindError::Cancelled) => return Err(Stop::Cancelled),
                Err(FindError::TooBright(e))
                    if self.o.source == FlatSource::Sky && self.hub.now() < wait_until =>
                {
                    // avondschemer: nog te licht, even wachten
                    self.phase(FlatPhase::WaitingForSky);
                    self.log(
                        EventLevel::Info,
                        tr!("Nog te licht voor schemerflats; even wachten."),
                    );
                    let _ = e;
                    let until = self.hub.now() + chrono::Duration::seconds(20);
                    while self.hub.now() < until {
                        self.check()?;
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    start = min;
                    self.phase(FlatPhase::Finding);
                }
                // het paneel is te fel voor de kortste sluitertijd: dimmen en opnieuw
                Err(FindError::TooBright(_)) if panel_level.is_some_and(|l| l > 1) => {
                    let level = (panel_level.unwrap_or(2) / 2).max(1);
                    panel_level = Some(level);
                    self.log(
                        EventLevel::Info,
                        tr!("Te licht bij de kortste sluitertijd: het paneel gaat zachter."),
                    );
                    self.panel_on(level)?;
                    start = min;
                }
                Err(e) => return Err(Stop::Failed(e.to_string())),
            }
        };
        self.log(
            EventLevel::Info,
            tr!(
                "Belichting gevonden: {t} ({l}).",
                t = exposure_text(found.exposure_s),
                l = found.levels.text()
            ),
        );
        // flats maken
        self.phase(FlatPhase::Capturing);
        let dir = self.o.flat_dir();
        let mut t = found.exposure_s;
        // schemer: helderheid (niveau per seconde belichting) en hoe snel die verandert
        // Het tijdstip is het midden van de gevonden proefopname, niet het moment van nu:
        // anders lijkt de tijd tot de eerste flat veel korter dan hij was en wordt het
        // verloop (en daarmee de volgende belichting) zwaar overschat.
        let mut history: Vec<(DateTime<Utc>, f64)> = vec![(
            found.mid.unwrap_or_else(|| self.hub.now()),
            found.levels.brightest / found.exposure_s,
        )];
        // na een verzadigde opname: eerst korter proberen in plaats van voorspellen
        let mut retry_shorter: Option<f64> = None;
        let mut done = 0u32;
        let mut exposures: Vec<f64> = vec![];
        let mut attempts = 0u32;
        let mut first_quality: Option<FlatQuality> = None;
        while done < self.o.count {
            self.check()?;
            attempts += 1;
            if attempts > self.o.count * 3 + 10 {
                return Err(Stop::Failed(
                    tr!(
                        "Te veel opnames afgekeurd: het licht verandert te snel of is te onrustig."
                    )
                    .to_string(),
                ));
            }
            if let Some(shorter) = retry_shorter.take() {
                t = shorter;
            } else if self.o.source == FlatSource::Sky && history.len() >= 2 {
                // de helderheid doortrekken naar het midden van de volgende opname
                let (t0, r0) = history[history.len() - 2];
                let (t1, r1) = history[history.len() - 1];
                let dt = (t1 - t0).num_milliseconds() as f64 / 1000.0;
                let slope = if dt > 0.0 && r0 > 0.0 && r1 > 0.0 {
                    (r1 / r0).ln() / dt
                } else {
                    0.0
                };
                let ahead = (self.hub.now() - t1).num_milliseconds() as f64 / 1000.0 + t / 2.0;
                let rate = r1 * (slope * ahead).exp();
                let want = self.o.target_level / rate.max(1e-9);
                if want > max * 1.03 {
                    self.log(
                        EventLevel::Warn,
                        tr!(
                            "Te donker geworden voor schemerflats; gestopt na {n} flats.",
                            n = done
                        ),
                    );
                    break;
                }
                if want < min * 0.97 && slope > 0.0 {
                    self.log(
                        EventLevel::Warn,
                        tr!(
                            "Te licht geworden (dageraad); gestopt na {n} flats.",
                            n = done
                        ),
                    );
                    break;
                }
                t = snap(want, ladder.as_deref(), min, max);
            }
            self.snap(|s| s.exposure_s = Some(t));
            let f = self.expose(t, true)?;
            let lv = measure_levels(&f, max_adu, black);
            // Een verzadigde opname zegt alleen dat het te licht was, niet hoe licht: die telt
            // niet mee voor het verloop (anders lijkt het ineens veel donkerder te zijn
            // geworden), en de volgende poging is gewoon een stuk korter.
            let saturated = lv.brightest >= 0.95 || lv.clipped > 0.05;
            if saturated && self.o.source == FlatSource::Sky && t <= min * 1.001 {
                self.snap(|s| {
                    s.rejected += 1;
                    s.last = Some(lv.clone());
                });
                self.log(
                    EventLevel::Warn,
                    tr!(
                        "Te licht geworden (dageraad); gestopt na {n} flats.",
                        n = done
                    ),
                );
                break;
            }
            if saturated && self.o.source == FlatSource::Sky {
                retry_shorter = Some(snap(t / 4.0, ladder.as_deref(), min, max));
            } else {
                history.push((
                    f.start + chrono::Duration::milliseconds((t * 500.0) as i64),
                    lv.brightest / t,
                ));
            }
            let usable = (USABLE.0..=USABLE.1).contains(&lv.brightest) && lv.clipped < 0.001;
            if !usable {
                self.snap(|s| {
                    s.rejected += 1;
                    s.last = Some(lv.clone());
                });
                self.log(
                    EventLevel::Warn,
                    tr!(
                        "Flat bij {t} afgekeurd: {l}",
                        t = exposure_text(t),
                        l = lv.text()
                    ),
                );
                // paneel en T-shirt: opnieuw zoeken vanaf hier
                if self.o.source != FlatSource::Sky {
                    t = next_exposure(t, &lv, self.o.target_level, ladder.as_deref(), min, max);
                }
                continue;
            }
            if self.o.source != FlatSource::Sky
                && (lv.brightest - self.o.target_level).abs() > 2.0 * self.o.tolerance
            {
                // het licht verandert (paneel warmt op, T-shirt tegen de schemer): bijsturen
                t = next_exposure(t, &lv, self.o.target_level, ladder.as_deref(), min, max);
            }
            let p = self.save(&f, &dir, FrameKind::Flat)?;
            done += 1;
            exposures.push(t);
            if first_quality.is_none() {
                first_quality = Some(quality(
                    &f,
                    max_adu,
                    black,
                    self.o.target_level,
                    self.o.tolerance,
                ));
            }
            self.snap(|s| {
                s.done = done;
                s.last = Some(lv.clone());
                s.frames.push((t, lv.brightest));
            });
            self.log(
                EventLevel::Info,
                tr!(
                    "Flat {i}/{n} ({t}): {l} → {f}",
                    i = done,
                    n = self.o.count,
                    t = exposure_text(t),
                    l = lv.text(),
                    f = p
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                ),
            );
        }
        if done == 0 {
            return Err(Stop::Failed(tr!("Geen enkele flat bewaard.").to_string()));
        }
        if let Some(q) = first_quality {
            for n in &q.notes {
                self.log(EventLevel::Info, n.clone());
            }
            self.snap(|s| s.quality = Some(q));
        }
        // kalibratie
        let n = self.o.calibration_count;
        match self.o.calibration {
            FlatCalibration::Nothing => {}
            c => {
                let covered = self.panel_dark()?;
                if covered {
                    self.log(
                        EventLevel::Info,
                        tr!("Flatpaneel uit en klep dicht voor de {w}.", w = c.label()),
                    );
                }
                if self.o.ask_cover && !covered {
                    let q = tr!(
                        "Dek de telescoop af (dop erop, paneel uit) voor de {w}, en bevestig.",
                        w = c.label()
                    );
                    if !self.ask(q)? {
                        self.log(EventLevel::Warn, tr!("Kalibratieopnames overgeslagen."));
                        return Ok(());
                    }
                }
                self.phase(FlatPhase::Calibration);
                let (dir, kind) = match c {
                    FlatCalibration::Bias => (self.o.bias_dir(), FrameKind::Bias),
                    _ => (self.o.darkflat_dir(), FrameKind::Dark),
                };
                // dark-flats: dezelfde tijden als de flats (bij schemerflats de meest gebruikte)
                let tdark = {
                    let mut e = exposures.clone();
                    e.sort_by(f64::total_cmp);
                    e[e.len() / 2]
                };
                let tb = if kind == FrameKind::Bias {
                    caps.exposure_min_s.max(0.0)
                } else {
                    tdark
                };
                for i in 0..n {
                    self.check()?;
                    let f = self.expose(tb, false)?;
                    self.save(&f, &dir, kind)?;
                    self.snap(|s| s.calib_done = i + 1);
                }
                self.log(
                    EventLevel::Info,
                    tr!(
                        "{n} {w} bewaard in {d}.",
                        n = n,
                        w = c.label(),
                        d = dir.display().to_string()
                    ),
                );
            }
        }
        self.log(
            EventLevel::Info,
            tr!(
                "Klaar: {n} flats in {d}.",
                n = done,
                d = dir.display().to_string()
            ),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn frame(w: u32, h: u32, f: impl Fn(usize, usize) -> u16, sensor: SensorType) -> Frame {
        let mut data = vec![0u16; (w * h) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                data[y * w as usize + x] = f(x, y);
            }
        }
        Frame {
            width: w,
            height: h,
            channels: 1,
            data,
            sensor,
            bayer_offset: (0, 0),
            exposure_s: 0.1,
            start: Utc.with_ymd_and_hms(2026, 10, 3, 18, 0, 0).unwrap(),
            light: true,
            bin: 1,
            gain: None,
            offset: None,
            temperature_c: None,
            pixel_um: (6.5, 6.5),
            camera_name: "test".into(),
            raw_file: None,
        }
    }

    #[test]
    fn levels_per_bayer_channel() {
        // R 4000, G 8000, B 3000 boven zwart 2048, bereik 16383
        let f = frame(
            64,
            64,
            |x, y| match (x & 1, y & 1) {
                (0, 0) => 6048,
                (1, 1) => 5048,
                _ => 10048,
            },
            SensorType::Rggb,
        );
        let l = measure_levels(&f, 16383, 2048.0);
        let names: Vec<_> = l.channels.iter().map(|c| c.name).collect();
        assert_eq!(names, ["R", "G", "B"]);
        let range = 16383.0 - 2048.0;
        assert!((l.channels[1].level - 8000.0 / range).abs() < 1e-6);
        assert!((l.channels[0].level - 4000.0 / range).abs() < 1e-6);
        assert!((l.brightest - 8000.0 / range).abs() < 1e-6);
        assert_eq!(l.clipped, 0.0);
        let mono = frame(32, 32, |_, _| 65535, SensorType::Mono);
        let l = measure_levels(&mono, 65535, 0.0);
        assert_eq!(l.channels.len(), 1);
        assert!(l.clipped > 0.99 && l.brightest > 0.99);
    }

    #[test]
    fn ladder_snaps_and_steps_proportionally() {
        let l: Vec<f64> = {
            let mut v: Vec<f64> = SHUTTER_TABLE.iter().map(|x| x.2).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        // 0,021 s → 1/50
        assert!((snap(0.021, Some(&l), 0.004, 30.0) - 0.02).abs() < 1e-9);
        // onder het minimum → het minimum op de ladder
        assert!((snap(0.0001, Some(&l), 0.004, 30.0) - 0.004).abs() < 1e-9);
        // zonder ladder: vrij
        assert_eq!(snap(0.0123, None, 0.001, 30.0), 0.0123);
        let lv = |b: f64, clip: f64| FlatLevels {
            channels: vec![],
            brightest: b,
            clipped: clip,
        };
        // 10 % → 4,5× langer: 0,45 s, op de ladder 0,5 s (dichterbij in lichtwaarden dan 0,4)
        let n = next_exposure(0.1, &lv(0.10, 0.0), 0.45, Some(&l), 0.004, 30.0);
        assert!((n - 0.5).abs() < 1e-9, "{n}");
        // wit: ÷8
        let n = next_exposure(0.1, &lv(1.0, 1.0), 0.45, None, 0.001, 30.0);
        assert!((n - 0.0125).abs() < 1e-9);
        // bijna zwart: hoogstens ×8
        let n = next_exposure(0.1, &lv(0.0, 0.0), 0.45, None, 0.001, 30.0);
        assert!((n - 0.8).abs() < 1e-9);
        assert_eq!(exposure_text(0.02), "1/50 s");
        assert_eq!(exposure_text(2.0), "2 s");
        assert_eq!(exposure_text(0.5), "0,50 s");
    }

    #[test]
    fn quality_sees_vignetting_tilt_and_dust() {
        let (w, h) = (512u32, 340u32);
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let rmax = cx.hypot(cy);
        let f = frame(
            w,
            h,
            |x, y| {
                let r = (x as f64 - cx).hypot(y as f64 - cy) / rmax;
                let mut v =
                    6000.0 * (1.0 - 0.4 * r * r) * (1.0 + 0.10 * (x as f64 / w as f64 - 0.5));
                // stofdonut
                let d = (x as f64 - 120.0).hypot(y as f64 - 100.0);
                if d < 14.0 {
                    v *= 0.94;
                }
                (2048.0 + v) as u16
            },
            SensorType::Mono,
        );
        let q = quality(&f, 16383, 2048.0, 0.45, 0.05);
        assert!((q.corner_ratio - 0.6).abs() < 0.07, "{}", q.corner_ratio);
        assert!(q.asymmetry > 0.05, "{}", q.asymmetry);
        assert!(q.dust_spots >= 1, "{q:?}");
        assert!(q.notes.iter().any(|n| n.contains("scheef")));
        assert!(q.ok);
        let flat = frame(w, h, |_, _| 2048 + 6000, SensorType::Mono);
        let q = quality(&flat, 16383, 2048.0, 0.45, 0.05);
        assert!((q.corner_ratio - 1.0).abs() < 1e-6);
        assert_eq!(q.dust_spots, 0);
        assert!(q.asymmetry < 1e-6);
    }

    #[test]
    fn labels_and_folders() {
        let o = FlatOptions {
            night_dir: PathBuf::from("/n/2026-10-03"),
            target: "M 31".into(),
            filter: Some("L-eXtreme".into()),
            ..FlatOptions::default()
        };
        assert_eq!(o.label("FLAT"), "FLAT_auto_ISO800_L-eXtreme");
        assert_eq!(o.label("BIAS"), "BIAS_0s_ISO800");
        assert!(o.flat_dir().ends_with("FLAT_auto_ISO800_L-eXtreme"));
        assert!(o.bias_dir().ends_with("bias/BIAS_0s_ISO800"));
        assert!(o.darkflat_dir().to_string_lossy().contains(".darkflats"));
        for s in [FlatSource::Panel, FlatSource::Shirt, FlatSource::Sky] {
            assert_eq!(FlatSource::from_key(s.key()), Some(s));
        }
        for c in [
            FlatCalibration::Bias,
            FlatCalibration::DarkFlats,
            FlatCalibration::Nothing,
        ] {
            assert_eq!(FlatCalibration::from_key(c.key()), Some(c));
        }
    }
}
