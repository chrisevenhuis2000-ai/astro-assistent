//! Een opnamenacht verwerken zonder handwerk: een map doorzoeken, lights, darks, flats en bias
//! herkennen, masters maken (of uit de bibliotheek halen), kalibreren, debayeren en stapelen.
//!
//! Herkennen gaat eerst op `IMAGETYP` in de header (zoals NINA hem schrijft), anders op de
//! naam van de map of het bestand ("darks", "flat_001.cr2", ...). Master darks en bias worden
//! in een bibliotheek bewaard, per ISO/gain, belichting en sensorformaat, zodat je ze in een
//! volgende nacht niet opnieuw hoeft te schieten.

use crate::calibrate::{self, Kind as MasterKind, Masters};
use crate::cosmetic::{self, CosmeticOptions, DefectMap};
use crate::debayer;
use crate::drizzle::{self, DitherStats, DrizzleOptions, DrizzleReport, Verdict};
use crate::fits::{self, FitsError, Header};
use crate::localnorm::LocalNormOptions;
use crate::stack;
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FrameKind {
    Light,
    Dark,
    Flat,
    Bias,
}

impl FrameKind {
    pub const ALL: [FrameKind; 4] = [
        FrameKind::Light,
        FrameKind::Dark,
        FrameKind::Flat,
        FrameKind::Bias,
    ];

    pub fn name(self) -> &'static str {
        match self {
            FrameKind::Light => tr!("Lights"),
            FrameKind::Dark => tr!("Darks"),
            FrameKind::Flat => tr!("Flats"),
            FrameKind::Bias => tr!("Bias"),
        }
    }

    /// Enkelvoud, kleine letters: "dark", "flat", "bias", "light".
    pub fn single(self) -> &'static str {
        match self {
            FrameKind::Light => "light",
            FrameKind::Dark => "dark",
            FrameKind::Flat => "flat",
            FrameKind::Bias => "bias",
        }
    }

    fn master(self) -> Option<MasterKind> {
        match self {
            FrameKind::Dark => Some(MasterKind::Dark),
            FrameKind::Flat => Some(MasterKind::Flat),
            FrameKind::Bias => Some(MasterKind::Bias),
            FrameKind::Light => None,
        }
    }
}

/// Soort uit `IMAGETYP`, of anders uit de map- en bestandsnaam.
pub fn classify(imagetyp: Option<&str>, path: &Path) -> Option<FrameKind> {
    if let Some(t) = imagetyp {
        let t = t.to_lowercase();
        if t.contains("master") {
            return None;
        }
        if t.contains("light") || t == "object" {
            return Some(FrameKind::Light);
        }
        if t.contains("dark") {
            return Some(FrameKind::Dark);
        }
        if t.contains("flat") {
            return Some(FrameKind::Flat);
        }
        if t.contains("bias") || t.contains("offset") || t.contains("zero") {
            return Some(FrameKind::Bias);
        }
    }
    // van binnen naar buiten: bestandsnaam, dan de mappen erboven
    for part in path.iter().rev().take(4) {
        let p = part.to_string_lossy().to_lowercase();
        let has = |w: &str| {
            p.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|tok| tok == w || tok.trim_end_matches('s') == w)
        };
        if has("darkflat") || has("flatdark") {
            return None;
        }
        if has("dark") {
            return Some(FrameKind::Dark);
        }
        if has("flat") {
            return Some(FrameKind::Flat);
        }
        if has("bias") || has("offset") {
            return Some(FrameKind::Bias);
        }
        if has("light") {
            return Some(FrameKind::Light);
        }
    }
    None
}

/// Wat we van één frame weten zonder het te laden.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameMeta {
    pub path: PathBuf,
    pub kind: Option<FrameKind>,
    pub exposure: Option<f64>,
    /// ISO (DSLR) of gain.
    pub iso: Option<i64>,
    pub temp: Option<f64>,
    pub object: Option<String>,
    pub size: Option<(usize, usize)>,
}

pub fn meta_from_header(path: &Path, h: &Header) -> FrameMeta {
    let num = |k: &str| h.get_f64(k);
    FrameMeta {
        path: path.to_path_buf(),
        kind: classify(h.get("IMAGETYP").or(h.get("FRAME")), path),
        exposure: num("EXPTIME").or(num("EXPOSURE")),
        iso: num("ISOSPEED").or(num("GAIN")).map(|v| v.round() as i64),
        temp: num("CCD-TEMP").or(num("SET-TEMP")),
        object: h
            .get("OBJECT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        size: match (num("NAXIS1"), num("NAXIS2")) {
            (Some(w), Some(h)) => Some((w as usize, h as usize)),
            _ => None,
        },
    }
}

pub fn read_meta(path: &Path) -> Result<FrameMeta, FitsError> {
    Ok(meta_from_header(path, &fits::read_header(path)?))
}

fn is_frame(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "fits" | "fit" | "fts" | "cr2"))
}

/// Alle frames in `dir` (tot drie mappen diep), zonder de uitvoermap van Nightgazer.
pub fn scan(dir: &Path) -> Vec<FrameMeta> {
    fn walk(d: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(d) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                let name = p
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                if depth < 3 && name != OUT_DIR && !name.starts_with('.') {
                    walk(&p, depth + 1, out);
                }
            } else if is_frame(&p) {
                out.push(p);
            }
        }
    }
    let mut paths = vec![];
    walk(dir, 0, &mut paths);
    paths
        .iter()
        .map(|p| {
            read_meta(p).unwrap_or(FrameMeta {
                path: p.clone(),
                kind: None,
                exposure: None,
                iso: None,
                temp: None,
                object: None,
                size: None,
            })
        })
        .collect()
}

/// Naam van de uitvoermap in de nachtmap.
pub const OUT_DIR: &str = "nightgazer";

// ---------------------------------------------------------------- bibliotheek

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub kind: FrameKind,
    pub iso: Option<i64>,
    pub exposure: Option<f64>,
    pub temp: Option<f64>,
    pub width: usize,
    pub height: usize,
    pub frames: usize,
    /// "JJJJ-MM-DD"
    pub created: String,
    /// Bestandsnaam binnen de bibliotheekmap.
    pub file: String,
}

impl LibraryEntry {
    pub fn describe(&self) -> String {
        let mut s = tr!("Master {a}", a = self.kind.single());
        if let Some(i) = self.iso {
            s.push_str(&tr!(" · ISO {i}", i = i));
        }
        if let Some(e) = self.exposure.filter(|_| self.kind == FrameKind::Dark) {
            s.push_str(&format!(" · {e:.0} s"));
        }
        if let Some(t) = self.temp {
            s.push_str(&format!(" · {t:.0} °C"));
        }
        s.push_str(&tr!(
            " · {a} frames · {a2}",
            a = self.frames,
            a2 = self.created
        ));
        s
    }
}

/// Masters die je vaker gebruikt (darks en bias), met een index in `index.json`.
#[derive(Debug, Clone)]
pub struct Library {
    pub dir: PathBuf,
    pub entries: Vec<LibraryEntry>,
}

impl Library {
    pub fn open(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let entries = std::fs::read_to_string(dir.join("index.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self { dir, entries }
    }

    fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(
            self.dir.join("index.json"),
            serde_json::to_string_pretty(&self.entries)?,
        )
    }

    pub fn path(&self, e: &LibraryEntry) -> PathBuf {
        self.dir.join(&e.file)
    }

    /// Beste master voor deze soort, ISO, belichting en formaat (darks: belichting binnen 2%,
    /// bij gelijke keuze de dichtstbijzijnde temperatuur en dan de nieuwste).
    pub fn find(
        &self,
        kind: FrameKind,
        iso: Option<i64>,
        exposure: Option<f64>,
        temp: Option<f64>,
        size: (usize, usize),
    ) -> Option<&LibraryEntry> {
        self.entries
            .iter()
            .filter(|e| e.kind == kind && (e.width, e.height) == size)
            .filter(|e| iso.is_none() || e.iso.is_none() || e.iso == iso)
            .filter(|e| match (kind, exposure, e.exposure) {
                (FrameKind::Dark, Some(a), Some(b)) => (a - b).abs() <= 0.02 * a.max(b),
                (FrameKind::Dark, _, _) => false,
                _ => true,
            })
            .min_by(|a, b| {
                let dt = |e: &LibraryEntry| match (temp, e.temp) {
                    (Some(t), Some(u)) => (t - u).abs(),
                    _ => 0.0,
                };
                dt(a)
                    .total_cmp(&dt(b))
                    .then_with(|| b.created.cmp(&a.created))
            })
    }

    /// Een master toevoegen (een bestaande met dezelfde sleutel wordt vervangen).
    pub fn add(
        &mut self,
        mut entry: LibraryEntry,
        img: &crate::Image,
        header: &Header,
    ) -> Result<LibraryEntry, FitsError> {
        let mut name = entry.kind.single().to_string();
        if let Some(i) = entry.iso {
            name.push_str(&format!("_iso{i}"));
        }
        if let (FrameKind::Dark, Some(e)) = (entry.kind, entry.exposure) {
            name.push_str(&format!("_{e:.0}s"));
        }
        if let Some(t) = entry.temp {
            name.push_str(&format!("_{t:.0}c"));
        }
        name.push_str(&format!("_{}x{}.fits", entry.width, entry.height));
        entry.file = name;
        std::fs::create_dir_all(&self.dir)?;
        fits::write(self.dir.join(&entry.file), img, Some(header))?;
        self.entries.retain(|e| e.file != entry.file);
        self.entries.push(entry.clone());
        self.save()?;
        Ok(entry)
    }

    pub fn remove(&mut self, file: &str) -> std::io::Result<()> {
        let _ = std::fs::remove_file(self.dir.join(file));
        self.entries.retain(|e| e.file != file);
        self.save()
    }
}

// ---------------------------------------------------------------- plan

/// Waar een master vandaan komt.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Maken uit deze frames (en voor darks/bias daarna in de bibliotheek zetten).
    Frames(Vec<PathBuf>),
    Library(LibraryEntry),
    None,
}

impl Source {
    pub fn describe(&self, kind: FrameKind) -> String {
        match self {
            Source::Frames(f) => tr!(
                "{a}: master maken uit {a2} frames",
                a = kind.name(),
                a2 = f.len()
            ),
            Source::Library(e) => tr!(
                "{a}: uit de bibliotheek ({a2})",
                a = kind.name(),
                a2 = e.describe()
            ),
            Source::None => tr!("{a}: geen", a = kind.name()),
        }
    }
}

/// Een groep lights met dezelfde belichting, ISO en formaat, met de darks die erbij horen.
#[derive(Debug, Clone, PartialEq)]
pub struct LightGroup {
    pub lights: Vec<FrameMeta>,
    pub dark: Source,
}

impl LightGroup {
    pub fn exposure(&self) -> Option<f64> {
        self.lights.first().and_then(|f| f.exposure)
    }
}

/// Wat er gaat gebeuren met een nacht.
#[derive(Debug, Clone)]
pub struct Plan {
    pub dir: PathBuf,
    /// De hoofdgroep: de meest voorkomende belichting.
    pub lights: Vec<FrameMeta>,
    pub bias: Source,
    pub dark: Source,
    pub flat: Source,
    /// Andere belichtingen van hetzelfde object (bv. korte subs voor een heldere kern). Die
    /// worden apart gestapeld en daarna met de hoofdstapel samengevoegd (HDR,
    /// [`crate::compose`]).
    pub hdr: Vec<LightGroup>,
    /// Frames die niet herkend werden of niet bij de lights passen.
    pub skipped: Vec<(PathBuf, String)>,
    pub warnings: Vec<String>,
}

impl Plan {
    /// Alle groepen lights, de hoofdgroep eerst.
    pub fn groups(&self) -> Vec<LightGroup> {
        let mut v = vec![LightGroup {
            lights: self.lights.clone(),
            dark: self.dark.clone(),
        }];
        v.extend(self.hdr.iter().cloned());
        v
    }
}

fn most_common<T: PartialEq + Clone>(v: impl Iterator<Item = T>) -> Option<T> {
    let mut counts: Vec<(T, usize)> = vec![];
    for x in v {
        match counts.iter_mut().find(|c| c.0 == x) {
            Some(c) => c.1 += 1,
            None => counts.push((x, 1)),
        }
    }
    counts.into_iter().max_by_key(|c| c.1).map(|c| c.0)
}

type LightKey = (
    Option<(usize, usize)>,
    Option<i64>,
    Option<i64>,
    Option<String>,
);

fn light_key(f: &FrameMeta) -> LightKey {
    (
        f.size,
        f.iso,
        f.exposure.map(|e| (e * 10.0).round() as i64),
        f.object.as_ref().map(|o| o.to_lowercase()),
    )
}

/// De objecten (OBJECT in de header) waarvan lights in de map staan, meeste subs eerst.
/// Lights zonder objectnaam tellen als `None`.
pub fn objects(frames: &[FrameMeta]) -> Vec<(Option<String>, usize)> {
    let mut v: Vec<(Option<String>, usize)> = vec![];
    for f in frames.iter().filter(|f| f.kind == Some(FrameKind::Light)) {
        let key = f.object.clone();
        match v.iter_mut().find(|o| {
            o.0.as_deref().map(str::to_lowercase) == key.as_deref().map(str::to_lowercase)
        }) {
            Some(o) => o.1 += 1,
            None => v.push((key, 1)),
        }
    }
    v.sort_by_key(|b| std::cmp::Reverse(b.1));
    v
}

/// Alleen de lights van één object, met alle kalibratieframes.
pub fn only_object(frames: &[FrameMeta], object: Option<&str>) -> Vec<FrameMeta> {
    frames
        .iter()
        .filter(|f| {
            f.kind != Some(FrameKind::Light)
                || f.object.as_deref().map(str::to_lowercase) == object.map(str::to_lowercase)
        })
        .cloned()
        .collect()
}

/// Twee belichtingen die zo ver uit elkaar liggen dat samenvoegen zin heeft.
fn hdr_apart(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if a > 0.0 && b > 0.0 => a.max(b) / a.min(b) >= 1.5,
        _ => false,
    }
}

/// Een plan maken uit de frames van een map en de bibliotheek.
pub fn plan(dir: &Path, frames: &[FrameMeta], lib: &Library) -> Plan {
    let of = |k| frames.iter().filter(move |f| f.kind == Some(k));
    let mut skipped: Vec<(PathBuf, String)> = frames
        .iter()
        .filter(|f| f.kind.is_none())
        .map(|f| {
            (
                f.path.clone(),
                tr!("soort onbekend (geen IMAGETYP en geen herkenbare naam)").into(),
            )
        })
        .collect();
    let mut warnings = vec![];
    // de lights: de meest voorkomende combinatie van formaat, ISO en belichting
    let key = most_common(of(FrameKind::Light).map(light_key));
    let mut lights = vec![];
    let mut others: Vec<(LightKey, Vec<FrameMeta>)> = vec![];
    for f in of(FrameKind::Light) {
        let k = light_key(f);
        if key.as_ref() == Some(&k) {
            lights.push(f.clone());
        } else {
            match others.iter_mut().find(|o| o.0 == k) {
                Some(o) => o.1.push(f.clone()),
                None => others.push((k, vec![f.clone()])),
            }
        }
    }
    let size = lights.first().and_then(|f| f.size);
    let iso = lights.first().and_then(|f| f.iso);
    let exposure = lights.first().and_then(|f| f.exposure);
    let object = lights.iter().find_map(|f| f.object.clone());
    let temp_of = |v: &[FrameMeta]| {
        let t: Vec<f64> = v.iter().filter_map(|f| f.temp).collect();
        (!t.is_empty()).then(|| t.iter().sum::<f64>() / t.len() as f64)
    };
    let temp = temp_of(&lights);
    let fits_size = |f: &FrameMeta| size.is_none() || f.size.is_none() || f.size == size;

    // andere belichtingen: HDR-groep als ze bij hetzelfde object en dezelfde camera-instelling
    // horen, anders overslaan
    let mut hdr_lights: Vec<Vec<FrameMeta>> = vec![];
    for (k, v) in others {
        let same_object = k.3 == object.as_ref().map(|o| o.to_lowercase());
        let usable = k.0 == size
            && k.1 == iso
            && same_object
            && v.len() >= 2
            && hdr_apart(exposure, v[0].exposure);
        if usable {
            hdr_lights.push(v);
        } else {
            let why = if !same_object {
                tr!(
                    "ander object ({a}); stapel dat apart",
                    a = v[0].object.clone().unwrap_or_else(|| "?".into())
                )
            } else if v.len() < 2 && hdr_apart(exposure, v[0].exposure) {
                tr!("maar één light met deze belichting; minstens twee nodig").to_string()
            } else {
                tr!("light met een andere belichting, ISO of formaat dan de meeste").to_string()
            };
            for f in v {
                skipped.push((f.path, why.clone()));
            }
        }
    }
    hdr_lights.sort_by(|a, b| {
        b[0].exposure
            .unwrap_or(0.0)
            .total_cmp(&a[0].exposure.unwrap_or(0.0))
    });

    let mut used: Vec<PathBuf> = vec![];
    let mut single: Vec<PathBuf> = vec![];
    let mut pick = |kind: FrameKind,
                    want: &dyn Fn(&FrameMeta) -> bool,
                    lib_iso: Option<i64>,
                    lib_exp: Option<f64>,
                    lib_temp: Option<f64>|
     -> Source {
        let good: Vec<PathBuf> = of(kind)
            .filter(|f| fits_size(f) && want(f))
            .map(|f| f.path.clone())
            .collect();
        if good.len() >= 2 {
            used.extend(good.iter().cloned());
            return Source::Frames(good);
        }
        if good.len() == 1 {
            single.push(good[0].clone());
        }
        match (kind, size) {
            (FrameKind::Dark | FrameKind::Bias, Some(sz)) => lib
                .find(kind, lib_iso, lib_exp, lib_temp, sz)
                .cloned()
                .map(Source::Library)
                .unwrap_or(Source::None),
            _ => Source::None,
        }
    };
    let dark_for = |e: Option<f64>| {
        move |f: &FrameMeta| {
            (iso.is_none() || f.iso.is_none() || f.iso == iso)
                && match (e, f.exposure) {
                    (Some(a), Some(b)) => (a - b).abs() <= 0.02 * a.max(b),
                    _ => true,
                }
        }
    };
    let dark = pick(FrameKind::Dark, &dark_for(exposure), iso, exposure, temp);
    let hdr: Vec<LightGroup> = hdr_lights
        .into_iter()
        .map(|v| {
            let e = v[0].exposure;
            let t = temp_of(&v);
            let d = pick(FrameKind::Dark, &dark_for(e), iso, e, t);
            LightGroup { lights: v, dark: d }
        })
        .collect();
    let bias = pick(
        FrameKind::Bias,
        &|f| iso.is_none() || f.iso.is_none() || f.iso == iso,
        iso,
        None,
        None,
    );
    let flat = pick(FrameKind::Flat, &|_| true, None, None, None);
    for kind in [FrameKind::Dark, FrameKind::Bias, FrameKind::Flat] {
        for f in of(kind) {
            if used.contains(&f.path) {
                continue;
            }
            let why = if single.contains(&f.path) {
                tr!("maar één frame; minstens twee nodig").to_string()
            } else {
                tr!(
                    "{a} past niet bij de lights",
                    a = kind.name().to_lowercase()
                )
            };
            skipped.push((f.path.clone(), why));
        }
    }
    if lights.len() < 2 {
        warnings.push(tr!("Minstens twee lights nodig om te stapelen.").into());
    }
    if dark == Source::None {
        warnings.push(
            tr!("Geen darks voor deze belichting en ISO, ook niet in de bibliotheek. Hot pixels blijven \
             dan staan; het stapelen met afwijzing haalt er veel weg.")
                .into(),
        );
    }
    for g in &hdr {
        if g.dark == Source::None {
            warnings.push(tr!(
                "Geen darks voor de subs van {a}; die worden zonder dark gekalibreerd.",
                a = exposure_label(g.exposure())
            ));
        }
    }
    if flat == Source::None {
        warnings.push(tr!("Geen flats: vignettering en stofdonuts blijven zichtbaar.").into());
    }
    if matches!(flat, Source::Frames(_)) && bias == Source::None && dark == Source::None {
        warnings.push(tr!("Flats zonder bias: de flatcorrectie wordt minder nauwkeurig.").into());
    }
    Plan {
        dir: dir.to_path_buf(),
        lights,
        bias,
        dark,
        flat,
        hdr,
        skipped,
        warnings,
    }
}

/// "120 s" of "1/4 s".
pub fn exposure_label(e: Option<f64>) -> String {
    match e {
        Some(e) if e >= 1.0 => format!("{e:.0} s"),
        Some(e) if e > 0.0 => format!("1/{:.0} s", 1.0 / e),
        _ => "–".into(),
    }
}

// ---------------------------------------------------------------- uitvoeren

/// Kwaliteit van één sub, zoals het stapelen hem zag.
#[derive(Debug, Clone, PartialEq)]
pub struct SubQuality {
    /// Bestandsnaam van de originele light.
    pub name: String,
    pub exposure: Option<f64>,
    pub stars: usize,
    pub fwhm: f32,
    pub noise: f32,
    /// Relatief gewicht in de stapel (0 = niet gebruikt).
    pub weight: f32,
    /// Restfout van het uitlijnen in pixels.
    pub rms: Option<f64>,
    pub skipped: Option<String>,
    /// Vervangen pixels door de cosmetische correctie (`None` = niet gedaan).
    pub cosmetic: Option<usize>,
    /// Verschuiving t.o.v. de referentie in het beeldmidden (px), uit het uitlijnen.
    pub shift: Option<(f32, f32)>,
}

/// Instellingen voor het stapelen van een nacht (tabblad Stapelen, Automatisch en de CLI;
/// in de instellingen onder `"stapelen"`). De standaard verandert niets aan een gewone stapel,
/// behalve de cosmetische correctie als er een master dark is.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Cosmetische correctie. De kaart uit de masters (dark, en dode pixels uit de flat)
    /// wordt alleen gebruikt als er een master dark is; de automatische zoektocht per frame
    /// werkt ook zonder.
    pub cosmetic: CosmeticOptions,
    /// Lokale normalisatie (`None` = de gewone, globale normalisatie).
    pub local_norm: Option<LocalNormOptions>,
    /// Drizzle van de hoofdgroep (`None` = uit).
    pub drizzle: Option<DrizzleOptions>,
}

impl Options {
    /// Uit de instellingen (onbekend of kapot = standaard).
    pub fn from_json(v: Option<&serde_json::Value>) -> Self {
        v.and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// Samenvatting van de cosmetische correctie.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CosmeticSummary {
    /// Pixels op de kaart uit de masters: heet (dark) en dood (flat).
    pub map_hot: usize,
    pub map_dead: usize,
    /// Gecorrigeerde frames en vervangen pixels per frame (gemiddeld en hoogst).
    pub frames: usize,
    pub mean: f64,
    pub max: usize,
    /// Automatisch gevonden (heet + koud), opgeteld over de frames.
    pub auto: usize,
}

/// Uitkomst van een verwerkte nacht.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Het eindresultaat: de HDR-samenvoeging als die er is, anders de hoofdstapel.
    pub stack: PathBuf,
    /// Alle stapels per belichting (hoofdgroep eerst).
    pub stacks: Vec<PathBuf>,
    pub hdr: bool,
    pub used: usize,
    pub total: usize,
    pub object: Option<String>,
    /// Totale belichting van de gebruikte subs in seconden.
    pub integration: f64,
    pub subs: Vec<SubQuality>,
    pub log: Vec<String>,
    /// De gebruikte instellingen.
    pub options: Options,
    pub cosmetic: Option<CosmeticSummary>,
    /// Hoeveel frames van de hoofdgroep lokaal genormaliseerd zijn (0 = globaal).
    pub local_norm: usize,
    /// Drizzle van de hoofdgroep, als die gelukt is.
    pub drizzle: Option<DrizzleReport>,
    pub drizzle_stack: Option<PathBuf>,
    /// Dekkingskaart van drizzle (≈ aantal frames per uitvoerpixel).
    pub coverage: Option<PathBuf>,
    /// Gemeten dithering van de hoofdgroep.
    pub dither: Option<DitherStats>,
    /// Opmerkingen voor het verslag (terugval, waarschuwingen).
    pub notes: Vec<String>,
}

impl Outcome {
    /// Korte regels over cosmetische correctie, lokale normalisatie, dithering en drizzle
    /// (voor het verslag en de mail).
    pub fn extras(&self) -> Vec<String> {
        let mut v = vec![];
        if let Some(c) = &self.cosmetic {
            v.push(tr!(
                "Cosmetisch: {a} hete en {b} dode pixels op de kaart; per frame gemiddeld {c} vervangen (hoogst {d})",
                a = c.map_hot,
                b = c.map_dead,
                c = format!("{:.0}", c.mean),
                d = c.max
            ));
        }
        if self.options.local_norm.is_some() {
            v.push(tr!("Lokale normalisatie: {a} frames", a = self.local_norm));
        }
        if let Some(d) = &self.dither {
            v.push(tr!(
                "Dithering: spreiding {a} px, subpixelfasen {b}%",
                a = format!("{:.1}", d.spread),
                b = format!("{:.0}", 100.0 * d.phase_cover)
            ));
        }
        if let Some(r) = &self.drizzle {
            let label = DrizzleOptions {
                scale: r.scale,
                bayer: r.bayer,
                ..Default::default()
            }
            .label();
            v.push(tr!(
                "Drizzle {a} (pixfrac {b}): dekking min {c} / mediaan {d} frames, {e} gaten",
                a = label,
                b = format!("{:.2}", r.pixfrac),
                c = format!("{:.1}", r.coverage_min),
                d = format!("{:.1}", r.coverage_median),
                e = r.holes
            ));
        }
        v.extend(self.notes.iter().map(|n| format!("⚠ {n}")));
        v
    }
}

fn today() -> String {
    // zonder chrono: dagen sinds 1970 naar een datum (proleptisch Gregoriaans)
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Veilige bestandsnaam uit een objectnaam.
pub fn safe_name(object: &str) -> String {
    object
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Het plan uitvoeren met de standaardinstellingen. Zie [`run_with`].
pub fn run(
    plan: &Plan,
    lib: &mut Library,
    progress: impl FnMut(&str),
) -> Result<Outcome, FitsError> {
    run_with(plan, lib, &Options::default(), None, progress)
}

/// Het plan uitvoeren. Schrijft alles in `<nacht>/nightgazer/`; masters darks en bias komen
/// ook in de bibliotheek. `progress` krijgt korte regels voor het logboek. Lukt lokale
/// normalisatie of drizzle niet, dan valt het terug op de gewone stapel met een opmerking;
/// alleen afbreken (`cancel`) en echte lees-/schrijffouten geven een fout.
pub fn run_with(
    plan: &Plan,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    mut progress: impl FnMut(&str),
) -> Result<Outcome, FitsError> {
    let out = plan.dir.join(OUT_DIR);
    let cal_root = out.join("gekalibreerd");
    std::fs::create_dir_all(&cal_root)?;
    let mut log: Vec<String> = vec![];
    let mut say = |s: String, log: &mut Vec<String>| {
        progress(&s);
        log.push(s);
    };
    if plan.lights.len() < 2 {
        return Err(FitsError::Invalid(tr!("minstens twee lights nodig").into()));
    }
    let first = &plan.lights[0];
    let iso = first.iso;

    // masters maken of ophalen
    let mut master_path = |kind: FrameKind,
                           src: &Source,
                           with: &Masters,
                           (exposure, temp): (Option<f64>, Option<f64>),
                           log: &mut Vec<String>|
     -> Result<Option<PathBuf>, FitsError> {
        match src {
            Source::None => Ok(None),
            Source::Library(e) => {
                say(tr!("{a}: uit de bibliotheek", a = kind.name()), log);
                Ok(Some(lib.path(e)))
            }
            Source::Frames(paths) => {
                let mk = kind.master().expect("geen light");
                let rej = calibrate::default_rejection(mk, paths.len());
                say(
                    tr!(
                        "Master {a} uit {a2} frames…",
                        a = kind.name().to_lowercase(),
                        a2 = paths.len()
                    ),
                    log,
                );
                let (res, header, _) = calibrate::make_master(mk, paths, rej, with, |_| {})?;
                let name = match (kind, exposure) {
                    (FrameKind::Dark, Some(e)) => format!("master_dark_{e:.0}s.fits"),
                    _ => format!("master_{}.fits", kind.single()),
                };
                let p = out.join(name);
                fits::write(&p, &res.image, Some(&header))?;
                if matches!(kind, FrameKind::Dark | FrameKind::Bias) {
                    let e = LibraryEntry {
                        kind,
                        iso,
                        exposure: if kind == FrameKind::Dark {
                            exposure
                        } else {
                            None
                        },
                        temp: if kind == FrameKind::Dark { temp } else { None },
                        width: res.image.width,
                        height: res.image.height,
                        frames: paths.len(),
                        created: today(),
                        file: String::new(),
                    };
                    lib.add(e, &res.image, &header)?;
                    say(
                        tr!(
                            "Master {a} bewaard in de bibliotheek",
                            a = kind.name().to_lowercase()
                        ),
                        log,
                    );
                }
                Ok(Some(p))
            }
        }
    };
    let none = Masters::default();
    let bias = master_path(FrameKind::Bias, &plan.bias, &none, (None, None), &mut log)?;
    let groups = plan.groups();
    let mut darks = vec![];
    for g in &groups {
        let t = g.lights.first().and_then(|f| f.temp);
        darks.push(master_path(
            FrameKind::Dark,
            &g.dark,
            &none,
            (g.exposure(), t),
            &mut log,
        )?);
    }
    let for_flats = Masters::load(bias.as_deref().and_then(Path::to_str), None, None, false)?;
    let flat = master_path(
        FrameKind::Flat,
        &plan.flat,
        &for_flats,
        (None, None),
        &mut log,
    )?;

    let object = plan.lights.iter().find_map(|f| f.object.clone());
    let safe = safe_name(object.as_deref().unwrap_or("stapel"));
    let multi = groups.len() > 1;
    let mut stacks: Vec<(PathBuf, f64)> = vec![];
    let mut subs: Vec<SubQuality> = vec![];
    let (mut used, mut total, mut integration) = (0usize, 0usize, 0f64);
    let mut main_header: Option<Header> = None;
    let mut notes: Vec<String> = vec![];
    let mut cos_sum: Option<CosmeticSummary> = None;
    let mut local_norm = 0usize;
    let mut drizzled: Option<(PathBuf, PathBuf, DrizzleReport)> = None;
    let mut dither: Option<DitherStats> = None;

    for (gi, g) in groups.iter().enumerate() {
        let main = gi == 0;
        let dark = &darks[gi];
        let label = exposure_label(g.exposure());
        if multi {
            say(
                tr!(
                    "— Groep {a}: {n} subs van {b}",
                    a = gi + 1,
                    n = g.lights.len(),
                    b = label
                ),
                &mut log,
            );
        }
        let masters = Masters::load(
            bias.as_deref().and_then(Path::to_str),
            dark.as_deref().and_then(Path::to_str),
            flat.as_deref().and_then(Path::to_str),
            true,
        )?;
        let cal_dir = if multi {
            cal_root.join(format!("{:.0}s", g.exposure().unwrap_or(0.0)))
        } else {
            cal_root.clone()
        };
        std::fs::create_dir_all(&cal_dir)?;
        // kalibreren, cosmetisch corrigeren en debayeren
        let mut calibrated = vec![];
        let mut cfa_paths: Vec<PathBuf> = vec![];
        let mut fixed: Vec<Option<usize>> = vec![];
        let want_cfa = main && opts.drizzle.is_some_and(|d| d.bayer);
        let use_map = masters.dark.is_some();
        let cos_on = !opts.cosmetic.is_off() && (use_map || opts.cosmetic.uses_auto());
        let mut defects: Option<DefectMap> = None;
        let mut map_ready = false;
        let n = g.lights.len();
        for (i, f) in g.lights.iter().enumerate() {
            stack::check_cancel(&cancel)?;
            let (mut img, mut hdr) = fits::read(&f.path)?;
            masters
                .calibrate(&mut img)
                .map_err(|e| FitsError::Invalid(format!("{}: {e}", f.path.display())))?;
            let bayer = debayer::Bayer::from_header(&hdr);
            let name = f.path.file_stem().unwrap_or_default().to_string_lossy();
            if cos_on {
                if !map_ready {
                    map_ready = true;
                    if use_map {
                        let m = cosmetic::defects_from_masters(
                            masters.dark.as_ref(),
                            masters.flat.as_ref(),
                            bayer,
                            &opts.cosmetic,
                        );
                        if m.width == img.width && m.height == img.height {
                            say(
                                tr!(
                                    "Cosmetische kaart: {a} hete en {b} dode pixels",
                                    a = m.hot.len(),
                                    b = m.dead.len()
                                ),
                                &mut log,
                            );
                            let cs = cos_sum.get_or_insert_with(CosmeticSummary::default);
                            cs.map_hot += m.hot.len();
                            cs.map_dead += m.dead.len();
                            defects = Some(m);
                        }
                    }
                }
                let rep = cosmetic::correct(&mut img, bayer, defects.as_ref(), &opts.cosmetic);
                let cs = cos_sum.get_or_insert_with(CosmeticSummary::default);
                cs.frames += 1;
                cs.mean += rep.total() as f64;
                cs.max = cs.max.max(rep.total());
                cs.auto += rep.auto_hot + rep.auto_cold;
                fixed.push(Some(rep.total()));
            } else {
                fixed.push(None);
            }
            let cal = format!(
                "{}{}{}",
                if bias.is_some() { "B" } else { "" },
                if dark.is_some() { "D" } else { "" },
                if flat.is_some() { "F" } else { "" }
            );
            hdr.set("CALSTAT", cal);
            hdr.set("IMAGETYP", "LIGHT");
            if cos_on {
                hdr.set(
                    "COSMETIC",
                    fixed.last().copied().flatten().unwrap_or(0).to_string(),
                );
            }
            if let Some(b) = bayer {
                if want_cfa {
                    let p = cal_dir.join(format!("{name}_cfa.fits"));
                    fits::write(&p, &img, Some(&hdr))?;
                    cfa_paths.push(p);
                }
                img = debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc);
                debayer::strip_bayer_keys(&mut hdr);
            }
            let p = cal_dir.join(format!("{name}_c.fits"));
            fits::write(&p, &img, Some(&hdr))?;
            calibrated.push(p);
            say(tr!("Gekalibreerd {a}/{n}", a = i + 1, n = n), &mut log);
        }

        // stapelen
        say(tr!("Uitlijnen en stapelen…").into(), &mut log);
        let o = stack::StackOptions {
            max_fwhm_ratio: Some(1.6),
            local_norm: opts.local_norm,
            cancel: cancel.clone(),
            ..Default::default()
        };
        let r = stack::stack(&calibrated, &o, |_| {})?;
        for nt in &r.notes {
            say(format!("⚠ {nt}"), &mut log);
            notes.push(nt.clone());
        }
        if opts.local_norm.is_some() {
            say(
                tr!(
                    "Lokale normalisatie: {a} van {b} frames",
                    a = r.local_norm,
                    b = r.aligned.len()
                ),
                &mut log,
            );
            if main {
                local_norm = r.local_norm;
            }
        }
        let (rw, rh) = (r.integration.image.width, r.integration.image.height);
        let centre = (rw as f64 / 2.0, rh as f64 / 2.0);
        let g_used = r.frames.iter().filter(|f| f.skipped.is_none()).count();
        let wmax = r
            .frames
            .iter()
            .map(|f| f.weight)
            .fold(0f32, f32::max)
            .max(1e-12);
        for ((f, src), fx) in r.frames.iter().zip(&g.lights).zip(&fixed) {
            let name = src.path.file_name().unwrap_or_default().to_string_lossy();
            if let Some(why) = &f.skipped {
                say(
                    tr!("Overgeslagen: {name} ({why})", name = name, why = why),
                    &mut log,
                );
            } else {
                integration += src.exposure.unwrap_or(0.0);
            }
            subs.push(SubQuality {
                name: name.into_owned(),
                exposure: src.exposure,
                stars: f.stars,
                fwhm: f.fwhm,
                noise: f.noise,
                weight: if f.skipped.is_some() {
                    0.0
                } else {
                    f.weight / wmax
                },
                rms: f.registration.as_ref().map(|r| r.rms),
                skipped: f.skipped.clone(),
                cosmetic: *fx,
                shift: f.registration.as_ref().map(|r| {
                    let (x, y) = r.transform.apply(centre.0, centre.1);
                    ((x - centre.0) as f32, (y - centre.1) as f32)
                }),
            });
        }
        let path = if multi {
            out.join(format!(
                "{safe}_{:.0}s_stapel.fits",
                g.exposure().unwrap_or(0.0)
            ))
        } else {
            out.join(format!("{safe}_stapel.fits"))
        };
        fits::write(&path, &r.integration.image, Some(&r.header))?;
        say(
            tr!(
                "Klaar: {used} van {n} lights gestapeld in {a}",
                used = g_used,
                n = n,
                a = path.file_name().unwrap_or_default().to_string_lossy()
            ),
            &mut log,
        );
        if main_header.is_none() {
            main_header = Some(r.header.clone());
        }
        if main {
            let ts: Vec<_> = r.aligned.iter().map(|a| a.to_frame).collect();
            let ds = drizzle::dither_stats(&ts, (rw, rh));
            dither = Some(ds);
            if let Some(d) = opts.drizzle {
                match drizzle_group(&r, &calibrated, &cfa_paths, d, ds, &cancel, &out, &safe) {
                    Ok((p, cov, rep, msgs)) => {
                        for m in msgs {
                            say(m, &mut log);
                        }
                        for wn in &rep.warnings {
                            say(format!("⚠ {wn}"), &mut log);
                            notes.push(wn.clone());
                        }
                        drizzled = Some((p, cov, rep));
                    }
                    Err(e) if stack::is_cancelled(&e) => return Err(e),
                    Err(e) => {
                        let m = tr!(
                            "Drizzle overgeslagen: {e}; de gewone stapel is het resultaat",
                            e = e.to_string()
                        );
                        say(format!("⚠ {m}"), &mut log);
                        notes.push(m);
                    }
                }
            }
        }
        used += g_used;
        total += n;
        stacks.push((path, g.exposure().unwrap_or(0.0)));
    }

    // HDR: stapels met verschillende belichting samenvoegen (uit de gewone stapels)
    let mut result = stacks[0].0.clone();
    if let Some((p, _, _)) = &drizzled {
        if !multi {
            result = p.clone();
        }
    }
    let mut hdr_done = false;
    if multi {
        say(tr!("Belichtingen samenvoegen (HDR)…").into(), &mut log);
        let mut imgs = vec![];
        for (p, e) in &stacks {
            imgs.push((fits::read(p)?.0, *e));
        }
        match crate::compose::compose(imgs) {
            Ok((img, reps)) => {
                for r in &reps {
                    say(
                        tr!(
                            "Kern uit kortere stapel: {a}% van de pixels, verhouding {b} ({c})",
                            a = format!("{:.2}", r.replaced * 100.0),
                            b = format!("{:.2}", r.ratio),
                            c = if r.measured {
                                tr!("gemeten")
                            } else {
                                tr!("uit de belichtingstijden")
                            }
                        ),
                        &mut log,
                    );
                }
                let mut h = main_header.clone().unwrap_or_default();
                let list: Vec<String> = stacks.iter().map(|s| format!("{:.0}", s.1)).collect();
                h.set("HDRCOMB", format!("{} s", list.join("+")));
                let p = out.join(format!("{safe}_hdr.fits"));
                fits::write(&p, &img, Some(&h))?;
                say(
                    tr!(
                        "HDR-beeld: {a}",
                        a = p.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    &mut log,
                );
                result = p;
                hdr_done = true;
            }
            Err(e) => say(
                tr!(
                    "HDR-samenvoegen mislukt ({e}); de hoofdstapel blijft het resultaat",
                    e = e
                ),
                &mut log,
            ),
        }
    }
    Ok(Outcome {
        stack: result,
        stacks: stacks.into_iter().map(|s| s.0).collect(),
        hdr: hdr_done,
        used,
        total,
        object,
        integration,
        subs,
        log,
        options: *opts,
        cosmetic: cos_sum.map(|mut c| {
            c.mean /= c.frames.max(1) as f64;
            c
        }),
        local_norm,
        drizzle_stack: drizzled.as_ref().map(|d| d.0.clone()),
        coverage: drizzled.as_ref().map(|d| d.1.clone()),
        drizzle: drizzled.map(|d| d.2),
        dither,
        notes,
    })
}

/// Drizzle van een gestapelde groep. Geeft het beeld, de dekkingskaart, het verslag en
/// regels voor het logboek. Fout = terugvallen op de gewone stapel (behalve afbreken).
#[allow(clippy::too_many_arguments)]
fn drizzle_group(
    r: &stack::StackResult,
    calibrated: &[PathBuf],
    cfa: &[PathBuf],
    mut d: DrizzleOptions,
    ds: DitherStats,
    cancel: &Option<Arc<AtomicBool>>,
    out: &Path,
    safe: &str,
) -> Result<(PathBuf, PathBuf, DrizzleReport, Vec<String>), FitsError> {
    let mut msgs = vec![];
    if d.bayer && cfa.len() != calibrated.len() {
        if d.scale > 1 {
            msgs.push(tr!("Geen Bayer-mozaïek: drizzle op de gedebayerde frames").into());
            d.bayer = false;
        } else {
            return Err(FitsError::Invalid(
                tr!("Bayer-drizzle kan alleen met een kleurencamera (mozaïek)").into(),
            ));
        }
    }
    let fwhm = {
        let mut v: Vec<f32> = r
            .frames
            .iter()
            .filter(|f| f.skipped.is_none())
            .map(|f| f.fwhm)
            .collect();
        v.sort_by(f32::total_cmp);
        v.get(v.len() / 2).copied()
    };
    let (verdict, why) = drizzle::advice(r.aligned.len(), Some(&ds), fwhm, &d);
    if verdict == Verdict::Bad {
        return Err(FitsError::Invalid(why));
    }
    if verdict == Verdict::Doubtful {
        msgs.push(format!("⚠ {why}"));
    }
    msgs.push(tr!(
        "Drizzle {a}, pixfrac {b}…",
        a = d.label(),
        b = format!("{:.2}", d.pixfrac)
    ));
    let frames: Vec<drizzle::DrizzleFrame> = r
        .aligned
        .iter()
        .map(|a| {
            let path = if d.bayer {
                calibrated
                    .iter()
                    .position(|p| *p == a.path)
                    .map(|i| cfa[i].clone())
                    .unwrap_or_else(|| a.path.clone())
            } else {
                a.path.clone()
            };
            drizzle::DrizzleFrame {
                path,
                to_frame: a.to_frame,
                weight: a.weight,
                norm: a.norm.clone(),
            }
        })
        .collect();
    let res = drizzle::drizzle(&frames, &r.integration.image, &d, cancel, |_| {})?;
    let mut h = r.header.clone();
    h.set("DRIZZLE", d.label());
    h.set("DRZSCALE", d.scale.to_string());
    h.set("DRZPFRAC", format!("{:.2}", d.pixfrac));
    if d.scale > 1 {
        for k in ["XPIXSZ", "YPIXSZ"] {
            if let Some(v) = h.get_f64(k) {
                h.set(k, format!("{}", v / d.scale as f64));
            }
        }
    }
    let tag = match (d.scale, d.bayer) {
        (1, true) => "bayer".to_string(),
        (s, true) => format!("{s}x_bayer"),
        (s, false) => format!("{s}x"),
    };
    let p = out.join(format!("{safe}_drizzle_{tag}.fits"));
    fits::write(&p, &res.image, Some(&h))?;
    let cov = out.join(format!("{safe}_drizzle_{tag}_dekking.fits"));
    fits::write(&cov, &res.coverage, None)?;
    let rep = res.report;
    msgs.push(tr!(
        "Drizzle klaar: {a} ({b}×{c}), dekking min {d} / mediaan {e} frames",
        a = p.file_name().unwrap_or_default().to_string_lossy(),
        b = res.image.width,
        c = res.image.height,
        d = format!("{:.1}", rep.coverage_min),
        e = format!("{:.1}", rep.coverage_median)
    ));
    Ok((p, cov, rep, msgs))
}

/// Darks of bias uit een map (bijvoorbeeld een oude sessie) als masters in de bibliotheek
/// zetten, per ISO, belichting en formaat. Geeft de nieuwe ingangen.
pub fn import_to_library(
    dir: &Path,
    lib: &mut Library,
    mut progress: impl FnMut(&str),
) -> Result<Vec<LibraryEntry>, FitsError> {
    let frames = scan(dir);
    type Key = (FrameKind, Option<i64>, Option<i64>, Option<(usize, usize)>);
    let mut groups: Vec<(Key, Vec<&FrameMeta>)> = vec![];
    for f in &frames {
        let Some(k @ (FrameKind::Dark | FrameKind::Bias)) = f.kind else {
            continue;
        };
        let exp = (k == FrameKind::Dark)
            .then(|| f.exposure.map(|e| (e * 10.0).round() as i64))
            .flatten();
        let key = (k, f.iso, exp, f.size);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(f),
            None => groups.push((key, vec![f])),
        }
    }
    let mut added = vec![];
    for ((kind, iso, _, _), fs) in groups {
        if fs.len() < 2 {
            continue;
        }
        let paths: Vec<PathBuf> = fs.iter().map(|f| f.path.clone()).collect();
        let mk = kind.master().expect("dark of bias");
        progress(&tr!(
            "Master {a} maken uit {a2} frames…",
            a = kind.single(),
            a2 = paths.len()
        ));
        let rej = calibrate::default_rejection(mk, paths.len());
        let (res, header, _) =
            calibrate::make_master(mk, &paths, rej, &Masters::default(), |_| {})?;
        let temps: Vec<f64> = fs.iter().filter_map(|f| f.temp).collect();
        let e = LibraryEntry {
            kind,
            iso,
            exposure: if kind == FrameKind::Dark {
                fs[0].exposure
            } else {
                None
            },
            temp: (kind == FrameKind::Dark && !temps.is_empty())
                .then(|| temps.iter().sum::<f64>() / temps.len() as f64),
            width: res.image.width,
            height: res.image.height,
            frames: paths.len(),
            created: today(),
            file: String::new(),
        };
        let e = lib.add(e, &res.image, &header)?;
        progress(&tr!("Toegevoegd: {a}", a = e.describe()));
        added.push(e);
    }
    Ok(added)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Image;

    #[test]
    fn classify_by_header_and_name() {
        let p = Path::new("/nacht/M42/LIGHT/M42_0001.fits");
        assert_eq!(classify(Some("LIGHT"), p), Some(FrameKind::Light));
        assert_eq!(classify(Some("Dark Frame"), p), Some(FrameKind::Dark));
        assert_eq!(classify(Some("Master Dark"), p), None);
        assert_eq!(
            classify(None, Path::new("/n/darks/IMG_0001.CR2")),
            Some(FrameKind::Dark)
        );
        assert_eq!(
            classify(None, Path::new("/n/x/flat_003.cr2")),
            Some(FrameKind::Flat)
        );
        assert_eq!(
            classify(None, Path::new("/n/Bias/a.fits")),
            Some(FrameKind::Bias)
        );
        assert_eq!(
            classify(None, Path::new("/n/Lights/a.fits")),
            Some(FrameKind::Light)
        );
        assert_eq!(classify(None, Path::new("/n/DarkFlats/a.fits")), None);
        assert_eq!(classify(None, Path::new("/n/a.fits")), None);
    }

    /// Een synthetische DSLR-nacht (RGGB-mozaïek, 300 s, ISO 800): `n` gedithere lights met
    /// hete pixels, gradiënt en vignettering, 8 darks en 8 flats. Geeft de posities van de
    /// hete pixels.
    pub(crate) fn write_bayer_night(
        dir: &Path,
        n: usize,
        (w, h): (usize, usize),
        dither: f64,
        fwhm: f64,
    ) -> Vec<(usize, usize)> {
        use crate::debayer::Bayer;
        let mut s = 99u64;
        let mut rnd = move || {
            s = s
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((s >> 11) as f64) / (1u64 << 53) as f64
        };
        let bayer = Bayer::parse("RGGB").unwrap();
        let nstars = (w * h) / 900;
        let stars: Vec<(f64, f64, f64, [f64; 3])> = (0..nstars)
            .map(|_| {
                let t = rnd();
                (
                    rnd() * w as f64,
                    rnd() * h as f64,
                    0.02 + 0.6 * rnd().powi(3),
                    [0.7 + 0.6 * t, 1.0, 1.3 - 0.6 * t],
                )
            })
            .collect();
        let hot: Vec<(usize, usize)> = (0..(w * h / 2500).max(8))
            .map(|_| {
                (
                    2 + (rnd() * (w - 4) as f64) as usize,
                    2 + (rnd() * (h - 4) as f64) as usize,
                )
            })
            .collect();
        let hot_amp: Vec<f32> = hot.iter().map(|_| 0.05 + 0.5 * rnd() as f32).collect();
        let vign = |x: usize, y: usize| {
            let (dx, dy) = (x as f64 / w as f64 - 0.5, y as f64 / h as f64 - 0.5);
            (1.0 - 0.6 * (dx * dx + dy * dy)) as f32
        };
        let sig2 = 2.0 * (fwhm / 2.3548).powi(2);
        let write = |sub: &str, name: &str, kind: &str, exp: f64, img: &Image| {
            let mut hd = Header::default();
            hd.set("SIMPLE", "T");
            hd.set("IMAGETYP", kind);
            hd.set("EXPTIME", format!("{exp}"));
            hd.set("ISOSPEED", "800");
            hd.set("BAYERPAT", "RGGB");
            hd.set("XPIXSZ", "6.54");
            hd.set("FOCALLEN", "731");
            if kind == "LIGHT" {
                hd.set("OBJECT", "NGC 7000");
            }
            let d = dir.join(sub);
            std::fs::create_dir_all(&d).unwrap();
            fits::write(d.join(name), img, Some(&hd)).unwrap();
        };
        let noise = |img: &mut Image, seed: u64, amp: f32| {
            for (i, v) in img.data.iter_mut().enumerate() {
                let mut z = (i as u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15))
                    .wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z ^= z >> 31;
                z = z.wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^= z >> 29;
                // Gaussisch (Box–Muller) uit twee helften van de hash
                let u1 = ((z >> 40) as f32 + 0.5) / (1u64 << 24) as f32;
                let u2 = ((z & 0xFF_FFFF) as f32 + 0.5) / (1u64 << 24) as f32;
                *v += amp * (-2.0 * u1.ln()).sqrt() * (std::f32::consts::TAU * u2).cos();
            }
        };
        let bias = 0.03f32;
        for k in 0..n {
            let (dx, dy) = if k == 0 {
                (0.0, 0.0)
            } else {
                (dither * (2.0 * rnd() - 1.0), dither * (2.0 * rnd() - 1.0))
            };
            let grad = 0.01 * rnd() as f32;
            let mut img = Image::from_fn(w, h, 1, |x, y, _| {
                let c = bayer.color(x, y) as usize;
                let (fx, fy) = (x as f64 - dx, y as f64 - dy);
                // nevel: zachte gloed rechtsonder
                let (nx, ny) = (fx / w as f64 - 0.65, fy / h as f64 - 0.6);
                let neb = 0.03 * [1.0, 0.35, 0.25][c] * (-(nx * nx + ny * ny) / 0.02).exp();
                0.06 + grad * x as f32 / w as f32 + neb as f32
            });
            // sterren alleen in hun eigen omgeving optellen
            let rad = (3.0 * fwhm).ceil() as isize;
            for (sx, sy, a, col) in &stars {
                let (cx, cy) = (sx + dx, sy + dy);
                let (x0, y0) = (cx.round() as isize, cy.round() as isize);
                for y in (y0 - rad).max(0)..(y0 + rad + 1).min(h as isize) {
                    for x in (x0 - rad).max(0)..(x0 + rad + 1).min(w as isize) {
                        let d2 = (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2);
                        let c = bayer.color(x as usize, y as usize) as usize;
                        img.data[y as usize * w + x as usize] +=
                            (a * col[c] * (-d2 / sig2).exp()) as f32;
                    }
                }
            }
            for (i, v) in img.data.iter_mut().enumerate() {
                *v = *v * vign(i % w, i / w) + bias;
            }
            // warmer dan bij de darks: hete pixels 0 tot 40 % sterker (zoals bij een
            // ongekoelde DSLR), dus na het aftrekken van de dark blijft er een rest over
            let warm = 1.0 + 0.4 * k as f32 / n.max(1) as f32;
            for (p, a) in hot.iter().zip(&hot_amp) {
                img.data[p.1 * w + p.0] += a * warm;
            }
            noise(&mut img, 1000 + k as u64, 0.004);
            write(
                "lights",
                &format!("IMG_{:04}.fits", k + 1),
                "LIGHT",
                300.0,
                &img,
            );
        }
        for k in 0..8 {
            let mut img = Image::from_fn(w, h, 1, |_, _, _| bias);
            for (p, a) in hot.iter().zip(&hot_amp) {
                img.data[p.1 * w + p.0] += a;
            }
            noise(&mut img, 5000 + k as u64, 0.002);
            write(
                "darks",
                &format!("DARK_{:04}.fits", k + 1),
                "DARK",
                300.0,
                &img,
            );
            let mut fl = Image::from_fn(w, h, 1, |x, y, _| 0.5 * vign(x, y) + bias);
            noise(&mut fl, 7000 + k as u64, 0.002);
            write(
                "flats",
                &format!("FLAT_{:04}.fits", k + 1),
                "FLAT",
                1.0,
                &fl,
            );
        }
        hot
    }

    /// Schrijft een synthetische nacht voor proeven en schermafdrukken:
    /// `NACHTWACHT_SYNTH=<map> NACHTWACHT_SYNTH_SIZE=5472x3648 NACHTWACHT_SYNTH_N=20
    /// cargo test --release -p nachtwacht-imaging write_synthetic_night -- --ignored`
    #[test]
    #[ignore]
    fn write_synthetic_night() {
        let Ok(dir) = std::env::var("NACHTWACHT_SYNTH") else {
            return;
        };
        let size = std::env::var("NACHTWACHT_SYNTH_SIZE").unwrap_or_else(|_| "1200x800".into());
        let (w, h) = size.split_once('x').unwrap();
        let n = std::env::var("NACHTWACHT_SYNTH_N")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20);
        let fwhm = std::env::var("NACHTWACHT_SYNTH_FWHM")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1.6);
        write_bayer_night(
            Path::new(&dir),
            n,
            (w.parse().unwrap(), h.parse().unwrap()),
            4.0,
            fwhm,
        );
    }

    #[test]
    fn cosmetic_local_norm_and_bayer_drizzle_in_a_night() {
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("nacht");
        let hot = write_bayer_night(&night, 16, (160, 120), 3.0, 2.2);
        let frames = scan(&night);
        let mut lib = Library::open(tmp.path().join("bib"));
        let p = plan(&night, &frames, &lib);
        assert_eq!(p.lights.len(), 16);
        // standaard: alleen cosmetisch (er is een master dark)
        let out = run(&p, &mut lib, |_| {}).unwrap();
        let cs = out.cosmetic.expect("cosmetisch");
        assert!(cs.map_hot >= hot.len() * 9 / 10, "{cs:?} / {}", hot.len());
        assert_eq!(cs.frames, 16);
        assert!(out.subs.iter().all(|s| s.cosmetic.is_some()));
        assert!(out.drizzle.is_none() && out.local_norm == 0);
        assert!(out.dither.unwrap().spread > 1.0, "{:?}", out.dither);
        // alles aan: lokale normalisatie en Bayer-drizzle
        let o = Options {
            local_norm: Some(LocalNormOptions::default()),
            drizzle: Some(DrizzleOptions::bayer_1x()),
            ..Options::default()
        };
        let out2 = run_with(&p, &mut lib, &o, None, |_| {}).unwrap();
        let d = out2
            .drizzle
            .as_ref()
            .unwrap_or_else(|| panic!("{:?}", out2.log));
        assert!(d.bayer && d.scale == 1);
        assert_eq!(out2.stack, *out2.drizzle_stack.as_ref().unwrap());
        assert!(out2.coverage.as_ref().unwrap().exists());
        assert_eq!(out2.local_norm, 16, "{:?}", out2.notes);
        let (img, hd) = fits::read(&out2.stack).unwrap();
        assert_eq!((img.width, img.height, img.channels), (160, 120, 3));
        assert_eq!(hd.get("DRIZZLE"), Some("Bayer 1x"));
        // instellingen heen en terug
        assert_eq!(Options::from_json(Some(&o.to_json())), o);
        assert_eq!(Options::from_json(None), Options::default());
        // afbreken
        let stop = Arc::new(AtomicBool::new(true));
        let e = run_with(&p, &mut lib, &o, Some(stop), |_| {}).unwrap_err();
        assert!(stack::is_cancelled(&e));
    }

    #[test]
    fn date_is_sane() {
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.as_str() > "2024-01-01");
    }

    /// Lights van een ander object (M31), 120 s.
    pub(crate) fn write_frame_object(dir: &Path, name: &str, object: &str) {
        write_frame(dir, name, "LIGHT", 120.0, 0.1, true);
        let p = dir.join(name);
        let (img, mut h) = fits::read(&p).unwrap();
        h.set("OBJECT", object);
        fits::write(&p, &img, Some(&h)).unwrap();
    }

    pub(crate) fn write_frame(
        dir: &Path,
        name: &str,
        kind: &str,
        exp: f64,
        value: f32,
        stars: bool,
    ) {
        let (w, h) = (128, 96);
        let mut img = Image::new(w, h, 1);
        let mut seed = name
            .bytes()
            .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
        for v in img.data.iter_mut() {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            *v = value + (seed >> 16) as f32 / 65536.0 * 0.002;
        }
        if stars {
            let shift = (name.as_bytes().get(1).copied().unwrap_or(b'0') % 3) as f32;
            let mut s = 42u32;
            let mut rnd = || {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / 16_777_216.0
            };
            for _ in 0..40 {
                let (sx, sy, a) = (8.0 + rnd() * 110.0, 8.0 + rnd() * 80.0, 0.1 + rnd() * 0.6);
                for y in 0..h {
                    for x in 0..w {
                        let dx = x as f32 - sx - shift;
                        let dy = y as f32 - sy - 0.5 * shift;
                        img.data[y * w + x] += a * (-(dx * dx + dy * dy) / 3.0).exp();
                    }
                }
            }
        }
        let mut hd = Header::default();
        hd.set("SIMPLE", "T");
        hd.set("IMAGETYP", kind);
        hd.set("EXPTIME", format!("{exp}"));
        hd.set("GAIN", "800");
        hd.set("OBJECT", "M42");
        fits::write(dir.join(name), &img, Some(&hd)).unwrap();
    }

    #[test]
    fn plan_and_run_a_night() {
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("nacht");
        std::fs::create_dir_all(night.join("lights")).unwrap();
        std::fs::create_dir_all(night.join("darks")).unwrap();
        for i in 0..4 {
            write_frame(
                &night.join("lights"),
                &format!("l{i}.fits"),
                "LIGHT",
                120.0,
                0.1,
                true,
            );
        }
        // een afwijkende light hoort er niet bij
        write_frame(&night.join("lights"), "kort.fits", "LIGHT", 10.0, 0.1, true);
        for i in 0..3 {
            write_frame(
                &night.join("darks"),
                &format!("d{i}.fits"),
                "DARK",
                120.0,
                0.05,
                false,
            );
        }
        std::fs::write(night.join("notities.txt"), "x").unwrap();
        let frames = scan(&night);
        assert_eq!(frames.len(), 8);
        let mut lib = Library::open(tmp.path().join("bib"));
        let p = plan(&night, &frames, &lib);
        assert_eq!(p.lights.len(), 4);
        assert!(matches!(&p.dark, Source::Frames(v) if v.len() == 3));
        assert_eq!(p.flat, Source::None);
        assert_eq!(p.skipped.len(), 1);
        let out = run(&p, &mut lib, |_| {}).unwrap();
        assert!(out.stack.exists(), "{:?}", out.log);
        assert_eq!(out.total, 4);
        assert_eq!(lib.entries.len(), 1);
        assert_eq!(lib.entries[0].kind, FrameKind::Dark);
        // een volgende nacht zonder darks pakt de master uit de bibliotheek
        let lib2 = Library::open(tmp.path().join("bib"));
        std::fs::remove_dir_all(night.join("darks")).unwrap();
        let frames = scan(&night);
        let p2 = plan(&night, &frames, &lib2);
        assert!(matches!(&p2.dark, Source::Library(e) if e.exposure == Some(120.0)));
        let (img, _) = fits::read(&out.stack).unwrap();
        assert_eq!((img.width, img.height), (128, 96));
    }

    #[test]
    fn short_subs_become_an_hdr_group() {
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("nacht");
        std::fs::create_dir_all(&night).unwrap();
        for i in 0..4 {
            write_frame(&night, &format!("l{i}.fits"), "LIGHT", 120.0, 0.1, true);
        }
        for i in 0..3 {
            write_frame(&night, &format!("k{i}.fits"), "LIGHT", 10.0, 0.1, true);
            write_frame(&night, &format!("dk{i}.fits"), "DARK", 10.0, 0.05, false);
            write_frame(&night, &format!("dl{i}.fits"), "DARK", 120.0, 0.05, false);
        }
        let frames = scan(&night);
        let mut lib = Library::open(tmp.path().join("bib"));
        let p = plan(&night, &frames, &lib);
        assert_eq!(p.lights.len(), 4);
        assert_eq!(p.hdr.len(), 1);
        assert_eq!(p.hdr[0].exposure(), Some(10.0));
        assert!(matches!(&p.hdr[0].dark, Source::Frames(v) if v.len() == 3));
        assert!(matches!(&p.dark, Source::Frames(v) if v.len() == 3));
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        let out = run(&p, &mut lib, |_| {}).unwrap();
        assert!(out.hdr, "{:?}", out.log);
        assert_eq!(out.stacks.len(), 2);
        assert!(out.stack.ends_with("M42_hdr.fits"));
        assert_eq!(out.total, 7);
        assert_eq!(out.subs.len(), 7);
        assert!(out.subs.iter().any(|s| (s.weight - 1.0).abs() < 1e-6));
        assert_eq!(lib.entries.len(), 2);
        let h = fits::read_header(&out.stack).unwrap();
        assert_eq!(h.get("HDRCOMB"), Some("120+10 s"));
    }

    #[test]
    fn import_darks_into_library() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("oude darks");
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..3 {
            write_frame(&d, &format!("d{i}.fits"), "DARK", 180.0, 0.05, false);
            write_frame(&d, &format!("b{i}.fits"), "BIAS", 0.001, 0.04, false);
        }
        let mut lib = Library::open(tmp.path().join("bib"));
        let added = import_to_library(&d, &mut lib, |_| {}).unwrap();
        assert_eq!(added.len(), 2);
        assert!(lib
            .find(FrameKind::Dark, Some(800), Some(180.0), None, (128, 96))
            .is_some());
        assert!(lib
            .find(FrameKind::Dark, Some(800), Some(120.0), None, (128, 96))
            .is_none());
        assert!(lib
            .find(FrameKind::Bias, Some(800), None, None, (128, 96))
            .is_some());
        assert!(lib
            .find(FrameKind::Bias, Some(1600), None, None, (128, 96))
            .is_none());
    }
}
