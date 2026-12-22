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
    /// Filter uit `FILTER`, genormaliseerd ([`crate::channels::normalize_filter`]); `None` =
    /// geen filter (of niet in de header).
    pub filter: Option<String>,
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
        filter: h.get("FILTER").and_then(crate::channels::normalize_filter),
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

/// Alle frames in `dir` (tot drie mappen diep), zonder de uitvoermap van Nightgazer en zonder
/// de map met afgekeurde subs.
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
                if depth < 3
                    && name != OUT_DIR
                    && name != crate::subframes::ASIDE
                    && !name.starts_with('.')
                {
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
                filter: None,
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
    /// Filter van deze lights (genormaliseerd; `None` = geen filter).
    pub filter: Option<String>,
    /// Andere filters van hetzelfde object (mononacht of smalband), elk met een eigen plan
    /// (eigen flat, darks en HDR-groepen). Leeg bij een gewone nacht met één filter. Bij
    /// meerdere filters staan alle overgeslagen frames en alle waarschuwingen (met het filter
    /// ervoor) in dit, het eerste plan.
    pub filters: Vec<Plan>,
}

impl Plan {
    /// Aantal lights in alle belichtingsgroepen van dit filter.
    pub fn all_lights(&self) -> usize {
        self.lights.len() + self.hdr.iter().map(|g| g.lights.len()).sum::<usize>()
    }

    /// Dit plan en de plannen van de andere filters, in de volgorde L, R, G, B, Hα, OIII,
    /// SII, overige.
    pub fn all(&self) -> Vec<&Plan> {
        let mut v = vec![self];
        v.extend(self.filters.iter());
        v
    }

    /// Meerdere filters (elk een eigen master)?
    pub fn multi_filter(&self) -> bool {
        !self.filters.is_empty()
    }

    /// Alleen deze filters (namen worden genormaliseerd, "geen" = zonder filter) houden.
    /// Overgeslagen frames en waarschuwingen blijven staan; de weggelaten filters komen erbij
    /// als overgeslagen. `None` als geen van de filters in het plan voorkomt.
    pub fn keep_filters(&self, wanted: &[&str]) -> Option<Plan> {
        let wanted: Vec<Option<String>> = wanted
            .iter()
            .map(|w| crate::channels::normalize_filter(w))
            .collect();
        let mut kept: Vec<Plan> = vec![];
        let mut dropped: Vec<(PathBuf, String)> = vec![];
        for p in self.all() {
            if wanted.contains(&p.filter) {
                let mut q = p.clone();
                q.filters.clear();
                kept.push(q);
            } else {
                for g in p.groups() {
                    for l in &g.lights {
                        dropped.push((
                            l.path.clone(),
                            tr!("filter {a} niet gekozen", a = p.filter_label()).to_string(),
                        ));
                    }
                }
            }
        }
        if kept.is_empty() {
            return None;
        }
        let mut main = kept.remove(0);
        main.skipped = self.skipped.clone();
        main.skipped.extend(dropped);
        main.warnings = self.warnings.clone();
        main.filters = kept;
        Some(main)
    }

    /// Overzicht per filter voor op het scherm: filter, lights (met HDR-groepen),
    /// integratie en flat. Leeg bij één filter.
    pub fn filter_summary(&self) -> Vec<String> {
        if !self.multi_filter() {
            return vec![];
        }
        self.all()
            .iter()
            .map(|p| {
                let secs: f64 = p
                    .groups()
                    .iter()
                    .flat_map(|g| g.lights.iter())
                    .filter_map(|l| l.exposure)
                    .sum();
                let flat = match &p.flat {
                    Source::None => tr!("geen flat").to_string(),
                    Source::Frames(v) => tr!("flat uit {a} frames", a = v.len()).to_string(),
                    Source::Library(_) => tr!("flat uit de bibliotheek").to_string(),
                };
                tr!(
                    "{a}: {b} lights, {c}, {d}",
                    a = p.filter_label(),
                    b = p.all_lights(),
                    c = integration_label(secs),
                    d = flat
                )
                .to_string()
            })
            .collect()
    }

    /// Naam van het filter voor op het scherm ("geen filter" als er geen is).
    pub fn filter_label(&self) -> String {
        filter_label(self.filter.as_deref())
    }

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
    Option<String>,
);

fn light_key(f: &FrameMeta) -> LightKey {
    (
        f.size,
        f.iso,
        f.exposure.map(|e| (e * 10.0).round() as i64),
        f.object.as_ref().map(|o| o.to_lowercase()),
        f.filter.clone(),
    )
}

/// Filternaam voor op het scherm: Hα voor Ha, "geen filter" voor `None`.
pub fn filter_label(f: Option<&str>) -> String {
    match f {
        None => tr!("geen filter").to_string(),
        Some(x) => crate::channels::Slot::from_filter(x)
            .map(|s| s.label().to_string())
            .unwrap_or_else(|| x.to_string()),
    }
}

/// De filters van de lights van het hoofdobject en de hoofdcamera-instelling (formaat en
/// ISO/gain), in de volgorde L, R, G, B, Hα, OIII, SII, overige.
pub fn light_filters(frames: &[FrameMeta]) -> Vec<Option<String>> {
    let lights: Vec<&FrameMeta> = frames
        .iter()
        .filter(|f| f.kind == Some(FrameKind::Light))
        .collect();
    let key = most_common(
        lights
            .iter()
            .map(|f| (f.size, f.iso, f.object.as_ref().map(|o| o.to_lowercase()))),
    );
    let mut v: Vec<Option<String>> = vec![];
    for f in &lights {
        if Some((f.size, f.iso, f.object.as_ref().map(|o| o.to_lowercase()))) == key
            && !v.contains(&f.filter)
        {
            v.push(f.filter.clone());
        }
    }
    v.sort_by(|a, b| {
        crate::channels::Slot::order(a.as_deref())
            .cmp(&crate::channels::Slot::order(b.as_deref()))
            .then_with(|| a.cmp(b))
    });
    v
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

/// Een plan maken uit de frames van een map en de bibliotheek. Hebben de lights van het
/// hoofdobject meer dan één filter (`FILTER` in de header), dan krijgt elk filter een eigen
/// plan ([`Plan::filters`]): lights en flats per filter, darks en bias gedeeld. Een flat
/// hoort bij een filter als het filter gelijk is; zonder passende flat gaat dat filter zonder
/// flat (met een waarschuwing), nooit met de flat van een ander filter.
pub fn plan(dir: &Path, frames: &[FrameMeta], lib: &Library) -> Plan {
    let filters = light_filters(frames);
    if filters.len() <= 1 {
        let f = filters.into_iter().next().flatten();
        return plan_one(dir, frames, lib, f, false);
    }
    // meerdere filters: elk een plan met zijn eigen lights en flats
    let mut plans: Vec<Plan> = vec![];
    for f in &filters {
        let sub: Vec<FrameMeta> = frames
            .iter()
            .filter(|x| match x.kind {
                Some(FrameKind::Light) | Some(FrameKind::Flat) => x.filter == *f,
                Some(_) => true,
                None => false,
            })
            .cloned()
            .collect();
        plans.push(plan_one(dir, &sub, lib, f.clone(), true));
    }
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
    // lights en flats van filters zonder plan
    for f in frames {
        match f.kind {
            Some(FrameKind::Light) if !filters.contains(&f.filter) => skipped.push((
                f.path.clone(),
                tr!("light van een ander object of een andere camera-instelling").into(),
            )),
            Some(FrameKind::Flat) if !filters.contains(&f.filter) => skipped.push((
                f.path.clone(),
                tr!(
                    "flat met filter {a}: geen lights met dat filter",
                    a = filter_label(f.filter.as_deref())
                ),
            )),
            _ => {}
        }
    }
    // overgeslagen darks en bias: alleen als geen enkel filter ze gebruikt
    for (k, p) in plans.iter().enumerate() {
        for (path, why) in &p.skipped {
            let kind = frames.iter().find(|f| f.path == *path).and_then(|f| f.kind);
            let shared = matches!(kind, Some(FrameKind::Dark | FrameKind::Bias));
            if shared {
                let all = plans
                    .iter()
                    .all(|q| q.skipped.iter().any(|(pp, _)| pp == path));
                if k == 0 && all {
                    skipped.push((path.clone(), why.clone()));
                }
            } else {
                skipped.push((path.clone(), format!("[{}] {why}", p.filter_label())));
            }
        }
        for w in &p.warnings {
            warnings.push(format!("[{}] {w}", p.filter_label()));
        }
    }
    let mut main = plans.remove(0);
    main.skipped = skipped;
    main.warnings = warnings;
    for p in &mut plans {
        p.skipped.clear();
    }
    main.filters = plans;
    main
}

/// Plan voor de lights van één filter. `multi`: er zijn meerdere filters (dan alleen flats
/// met precies dit filter).
fn plan_one(
    dir: &Path,
    frames: &[FrameMeta],
    lib: &Library,
    filter: Option<String>,
    multi: bool,
) -> Plan {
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
    // flats: precies dit filter; bij één filter ook flats zonder FILTER als de lights er wel
    // een hebben (oudere software schrijft het niet altijd), nooit een ander filter
    let mut flat_note: Option<String> = None;
    let mut flat = pick(FrameKind::Flat, &|f| f.filter == filter, None, None, None);
    if flat == Source::None && !multi {
        // één filter: een kant zonder FILTER mag (de software schreef het niet), maar alleen
        // als de flats onderling hetzelfde filter hebben
        let mut ff: Vec<Option<String>> = vec![];
        for f in of(FrameKind::Flat) {
            if !ff.contains(&f.filter) {
                ff.push(f.filter.clone());
            }
        }
        let guess = match (&filter, ff.as_slice()) {
            (Some(_), _) if ff.contains(&None) => Some(None),
            (None, [Some(x)]) => Some(Some(x.clone())),
            _ => None,
        };
        if let Some(g) = guess {
            flat = pick(FrameKind::Flat, &|f| f.filter == g, None, None, None);
            if flat != Source::None {
                flat_note = Some(match &filter {
                    Some(_) => tr!(
                        "De flats hebben geen FILTER in de header; aangenomen dat ze bij {a} horen.",
                        a = filter_label(filter.as_deref())
                    ),
                    None => tr!(
                        "De lights hebben geen FILTER in de header; de flats ({a}) worden gebruikt.",
                        a = filter_label(g.as_deref())
                    ),
                });
            }
        }
    }
    let other_flats = of(FrameKind::Flat).any(|f| f.filter != filter);
    for kind in [FrameKind::Dark, FrameKind::Bias, FrameKind::Flat] {
        for f in of(kind) {
            if used.contains(&f.path) {
                continue;
            }
            let why = if single.contains(&f.path) {
                tr!("maar één frame; minstens twee nodig").to_string()
            } else if kind == FrameKind::Flat && f.filter != filter {
                tr!(
                    "flat met filter {a}; de lights hebben {b}",
                    a = filter_label(f.filter.as_deref()),
                    b = filter_label(filter.as_deref())
                )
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
        if other_flats {
            warnings.push(tr!(
                "Geen flats met filter {a} (wel met een ander filter): dit filter wordt zonder flat gekalibreerd.",
                a = filter_label(filter.as_deref())
            ));
        } else {
            warnings.push(tr!("Geen flats: vignettering en stofdonuts blijven zichtbaar.").into());
        }
    }
    if let Some(n) = flat_note {
        warnings.push(n);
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
        filter,
        filters: vec![],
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
    /// Filter van de sub (genormaliseerd).
    pub filter: Option<String>,
    /// De nacht waar de sub uit komt (naam van de nachtmap); alleen bij een stapel over
    /// meerdere nachten ([`run_nights`]).
    pub night: Option<String>,
}

/// Het aandeel van één nacht in een stapel over meerdere nachten.
#[derive(Debug, Clone, PartialEq)]
pub struct NightShare {
    /// Naam van de nachtmap (meestal de datum).
    pub name: String,
    pub dir: PathBuf,
    pub used: usize,
    pub total: usize,
    /// Belichting van de gebruikte subs in seconden.
    pub integration: f64,
    /// Alle lights van deze nacht zijn met een flat gekalibreerd.
    pub flat: bool,
    /// Mediaan van de FWHM van de gebruikte subs (0 = onbekend).
    pub fwhm: f32,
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
    /// Verwerping van uitschieters bij het stapelen (`None` = winsorized sigma 3/3).
    pub rejection: Option<crate::integrate::Rejection>,
    /// Regels om subs af te keuren vóór het stapelen.
    pub select: crate::subframes::Rules,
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
    /// Filter van een nacht met één filter.
    pub filter: Option<String>,
    /// Per filter de master en de op de referentie gelegde versie (leeg bij één filter).
    pub filters: Vec<FilterStack>,
    /// Gemeenschappelijk deel van de filtermasters in referentiecoördinaten.
    pub crop: Option<crate::channels::Crop>,
    /// Automatisch kleurbeeld uit de filtermasters (RGB, SHO of HOO) en hoe het gemaakt is.
    pub colour: Option<(PathBuf, String)>,
    /// Per nacht wat er in de stapel zit (leeg bij een stapel van één nacht).
    pub nights: Vec<NightShare>,
}

/// De master van één filter in een nacht met meerdere filters.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterStack {
    pub filter: Option<String>,
    /// Het eindresultaat van dit filter (HDR of drizzle als die er zijn), op zijn eigen
    /// referentieframe.
    pub stack: PathBuf,
    /// Op de gemeenschappelijke referentie gelegd en bijgesneden (`None` als dat mislukte).
    pub aligned: Option<PathBuf>,
    pub used: usize,
    pub total: usize,
    pub integration: f64,
    /// Met een master flat gekalibreerd.
    pub flat: bool,
    /// Dit filter is de referentie.
    pub reference: bool,
    /// Uitlijning op de referentie (gekoppelde sterren, restfout, verschuiving, draaiing).
    pub align: Option<crate::channels::AlignReport>,
}

impl FilterStack {
    pub fn label(&self) -> String {
        filter_label(self.filter.as_deref())
    }
}

impl Outcome {
    /// Korte regels over cosmetische correctie, lokale normalisatie, dithering en drizzle
    /// (voor het verslag en de mail).
    pub fn extras(&self) -> Vec<String> {
        let mut v = self.filter_lines();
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

    /// Eén regel per filter (alleen bij meerdere filters), dan de uitsnede en het kleurbeeld.
    pub fn filter_lines(&self) -> Vec<String> {
        let mut v = vec![];
        for f in &self.filters {
            let mut s = tr!(
                "{a}: {b}/{c} subs, {d}, {e}",
                a = f.label(),
                b = f.used,
                c = f.total,
                d = crate::session::integration_label(f.integration),
                e = if f.flat {
                    tr!("met flat")
                } else {
                    tr!("zonder flat")
                }
            );
            if f.reference {
                s.push_str(tr!(", referentie"));
            } else if let Some(a) = &f.align {
                s.push_str(&tr!(
                    ", uitgelijnd: {a} sterren, rest {b} px",
                    a = a.matched,
                    b = format!("{:.2}", a.rms)
                ));
            } else {
                s.push_str(tr!(", niet uitgelijnd"));
            }
            v.push(s);
        }
        if let Some(c) = &self.crop {
            v.push(tr!(
                "Gemeenschappelijk deel: {w} × {h} px (vanaf {x}, {y})",
                w = c.width,
                h = c.height,
                x = c.x,
                y = c.y
            ));
        }
        if let Some((p, what)) = &self.colour {
            v.push(tr!(
                "Kleurbeeld ({a}): {b}",
                a = what,
                b = p.file_name().unwrap_or_default().to_string_lossy()
            ));
        }
        v
    }
}

/// Integratietijd als "1 u 20 min" of "12 min".
pub fn integration_label(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    if m >= 60 {
        tr!("{a} u {b} min", a = m / 60, b = format!("{:02}", m % 60))
    } else if secs >= 60.0 {
        format!("{m} min")
    } else {
        format!("{secs:.0} s")
    }
}

pub(crate) fn today() -> String {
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
///
/// Met meerdere filters ([`Plan::filters`]) wordt elk filter apart gestapeld (met alle
/// opties en eigen HDR-groepen), daarna worden alle filtermasters op één referentie gelegd
/// (L, anders Hα, anders de beste) en bijgesneden tot het gemeenschappelijke deel:
/// `<object>_<filter>_stapel.fits` en `<object>_<filter>_uitgelijnd.fits`. Daarna een
/// automatisch kleurbeeld `<object>_kleur.fits` (RGB, SHO of HOO), dat het resultaat wordt.
pub fn run_with(
    plan: &Plan,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    progress: impl FnMut(&str),
) -> Result<Outcome, FitsError> {
    let out = plan.dir.join(OUT_DIR);
    run_nights(
        std::slice::from_ref(plan),
        &out,
        lib,
        opts,
        cancel,
        progress,
    )
}

/// Meerdere nachten van hetzelfde object samen stapelen. Elke nacht (een [`Plan`] uit
/// [`plan`], met de lights van dat object) wordt met zijn eigen bias, darks en flat
/// gekalibreerd; daarna gaan alle gekalibreerde subs samen door het uitlijnen, wegen en
/// stapelen, zodat het verwerpen van uitschieters over alle nachten tegelijk werkt (beter dan
/// stapels per nacht middelen). Belichtingen die ver uit elkaar liggen blijven aparte groepen
/// (HDR) en filters aparte masters, net als bij één nacht.
///
/// De masters van een nacht komen in `<nacht>/nightgazer/`, al het andere (gekalibreerde subs
/// per nacht, stapels, HDR, kleurbeeld) in `out`. Met één plan is dit hetzelfde als
/// [`run_with`].
pub fn run_nights(
    plans: &[Plan],
    out: &Path,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    mut progress: impl FnMut(&str),
) -> Result<Outcome, FitsError> {
    if plans.is_empty() {
        return Err(FitsError::Invalid(
            tr!("geen nachten om te stapelen").into(),
        ));
    }
    // per filter de plannen van alle nachten
    let mut sets: Vec<FilterSet> = vec![];
    for p in plans {
        for q in p.all() {
            match sets.iter_mut().find(|s| s.0 == q.filter) {
                Some(s) => s.1.push(q),
                None => sets.push((q.filter.clone(), vec![q])),
            }
        }
    }
    let mut cache = vec![];
    if sets.len() == 1 {
        return run_one(
            &sets[0].1,
            out,
            lib,
            opts,
            cancel,
            None,
            &mut cache,
            &mut progress,
        );
    }
    run_filters(&sets, out, lib, opts, cancel, &mut cache, &mut progress)
}

/// Een filter met de plannen (één per nacht) die lights met dat filter hebben.
type FilterSet<'a> = (Option<String>, Vec<&'a Plan>);

/// Alle filters stapelen, op één referentie leggen en een kleurbeeld maken (zie
/// [`run_with`]).
fn run_filters(
    sets: &[FilterSet],
    out_dir: &Path,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    cache: &mut MasterCache,
    progress: &mut dyn FnMut(&str),
) -> Result<Outcome, FitsError> {
    use crate::channels::{self, Slot};
    std::fs::create_dir_all(out_dir)?;
    let mut log: Vec<String> = vec![];
    let mut notes: Vec<String> = vec![];
    fn emit(progress: &mut dyn FnMut(&str), log: &mut Vec<String>, s: String) {
        progress(&s);
        log.push(s);
    }
    macro_rules! say {
        ($s:expr, $log:expr $(,)?) => {
            emit(progress, $log, $s)
        };
    }
    // per filter: het filter, of elke nacht een flat had, en de uitkomst
    let mut done: Vec<(Option<String>, bool, Outcome)> = vec![];
    for (filter, ps) in sets {
        let label = filter_label(filter.as_deref());
        if ps.iter().map(|p| p.lights.len()).sum::<usize>() < 2 {
            let m = tr!(
                "Filter {a}: minder dan twee lights; overgeslagen",
                a = label.clone()
            );
            say!(format!("⚠ {m}"), &mut log);
            notes.push(m);
            continue;
        }
        say!(
            tr!(
                "— Filter {a}: {n} lights",
                a = label.clone(),
                n = ps.iter().map(|p| p.all_lights()).sum::<usize>()
            ),
            &mut log,
        );
        let tag = filter.clone().unwrap_or_else(|| "geen".into());
        let res = run_one(
            ps,
            out_dir,
            lib,
            opts,
            cancel.clone(),
            Some(&tag),
            cache,
            &mut |m| emit(progress, &mut log, m.to_string()),
        );
        let flat = ps.iter().all(|p| p.flat != Source::None);
        match res {
            Ok(o) => done.push((filter.clone(), flat, o)),
            Err(e) if stack::is_cancelled(&e) => return Err(e),
            Err(e) => {
                let m = tr!("Filter {a} mislukt: {e}", a = label, e = e.to_string());
                say!(format!("⚠ {m}"), &mut log);
                notes.push(m);
            }
        }
    }
    if done.is_empty() {
        return Err(FitsError::Invalid(
            tr!("geen enkel filter kon gestapeld worden").into(),
        ));
    }
    // alle filtermasters op één referentie
    say!(tr!("Filters op elkaar leggen…").into(), &mut log);
    let mut imgs = vec![];
    let mut headers = vec![];
    for (_, _, o) in &done {
        let (img, h) = fits::read(&o.stack)?;
        imgs.push(img);
        headers.push(h);
    }
    let slots: Vec<Option<Slot>> = done
        .iter()
        .map(|(f, _, _)| f.as_deref().and_then(Slot::from_filter))
        .collect();
    let scores: Vec<f32> = imgs.iter().map(channels::star_score).collect();
    let reference = channels::pick_reference(&slots, &scores);
    let refs: Vec<&crate::Image> = imgs.iter().collect();
    let object = sets
        .iter()
        .flat_map(|s| s.1.iter())
        .find_map(|p| p.lights.iter().find_map(|f| f.object.clone()));
    let safe = safe_name(object.as_deref().unwrap_or("stapel"));
    let ref_label = filter_label(done[reference].0.as_deref());
    let (aligned, crop, reports): (
        Vec<Option<PathBuf>>,
        Option<channels::Crop>,
        Vec<Option<channels::AlignReport>>,
    ) = match channels::align_images(&refs, reference) {
        Ok((al, c, reps)) => {
            let mut paths = vec![];
            for (k, img) in al.iter().enumerate() {
                let f = &done[k].0;
                let tag = safe_name(f.as_deref().unwrap_or("geen"));
                let path = out_dir.join(format!("{safe}_{tag}_uitgelijnd.fits"));
                let mut h = headers[k].clone();
                h.set("ALIGNREF", ref_label.clone());
                h.set("CROPX", c.x.to_string());
                h.set("CROPY", c.y.to_string());
                if let Some(f) = f {
                    h.set("FILTER", f.clone());
                }
                fits::write(&path, img, Some(&h))?;
                let r = reps[k];
                say!(
                    if r.reference {
                        tr!("{a}: referentie", a = filter_label(f.as_deref()))
                    } else {
                        tr!(
                                "{a}: {m} sterren, restfout {e} px, verschuiving {dx}, {dy} px, draaiing {rot}°",
                                a = filter_label(f.as_deref()),
                                m = r.matched,
                                e = format!("{:.2}", r.rms),
                                dx = format!("{:+.1}", r.shift.0),
                                dy = format!("{:+.1}", r.shift.1),
                                rot = format!("{:+.2}", r.rotation)
                            )
                    },
                    &mut log,
                );
                paths.push(Some(path));
            }
            say!(
                tr!(
                    "Gemeenschappelijk deel: {w} × {h} px (vanaf {x}, {y})",
                    w = c.width,
                    h = c.height,
                    x = c.x,
                    y = c.y
                ),
                &mut log,
            );
            (paths, Some(c), reps.into_iter().map(Some).collect())
        }
        Err(e) => {
            let m = tr!(
                "Filters op elkaar leggen mislukt ({e}); de masters per filter staan er wel",
                e = e
            );
            say!(format!("⚠ {m}"), &mut log);
            notes.push(m);
            (vec![None; done.len()], None, vec![None; done.len()])
        }
    };
    // automatisch kleurbeeld
    let mut colour = None;
    if crop.is_some() {
        let get = |s: Slot| {
            slots
                .iter()
                .position(|x| *x == Some(s))
                .and_then(|k| aligned[k].as_ref())
                .and_then(|p| fits::read(p).ok())
        };
        let made = auto_colour(&get);
        match made {
            Some(Ok((img, how))) => {
                let p = out_dir.join(format!("{safe}_kleur.fits"));
                let mut h = headers[reference].clone();
                h.set("FILTER", how.clone());
                h.set("IMAGETYP", "Master Light");
                fits::write(&p, &img, Some(&h))?;
                say!(
                    tr!(
                        "Kleurbeeld ({a}): {b}",
                        a = how.clone(),
                        b = p.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    &mut log,
                );
                colour = Some((p, how));
            }
            Some(Err(e)) => {
                let m = tr!("Kleurbeeld niet gemaakt: {e}", e = e);
                say!(format!("⚠ {m}"), &mut log);
                notes.push(m);
            }
            None => {}
        }
    }
    // samenvatten
    let mut filters = vec![];
    let mut subs = vec![];
    let (mut used, mut total, mut integration) = (0, 0, 0.0);
    let mut cos: Option<CosmeticSummary> = None;
    let mut local_norm = 0;
    let mut hdr = false;
    let mut stacks = vec![];
    for (k, (f, flat, o)) in done.iter().enumerate() {
        filters.push(FilterStack {
            filter: f.clone(),
            stack: o.stack.clone(),
            aligned: aligned[k].clone(),
            used: o.used,
            total: o.total,
            integration: o.integration,
            flat: *flat,
            reference: k == reference && crop.is_some(),
            align: reports[k],
        });
        subs.extend(o.subs.iter().cloned());
        used += o.used;
        total += o.total;
        integration += o.integration;
        local_norm += o.local_norm;
        hdr |= o.hdr;
        stacks.extend(o.stacks.iter().cloned());
        notes.extend(o.notes.iter().cloned());
        if let Some(c) = o.cosmetic {
            let s = cos.get_or_insert_with(CosmeticSummary::default);
            s.map_hot += c.map_hot;
            s.map_dead += c.map_dead;
            s.mean = (s.mean * s.frames as f64 + c.mean * c.frames as f64)
                / (s.frames + c.frames).max(1) as f64;
            s.frames += c.frames;
            s.max = s.max.max(c.max);
            s.auto += c.auto;
        }
    }
    let r = &done[reference].2;
    let nights = night_shares(&subs, sets.iter().flat_map(|s| s.1.iter().copied()));
    let result = colour
        .as_ref()
        .map(|c| c.0.clone())
        .or_else(|| aligned[reference].clone())
        .unwrap_or_else(|| r.stack.clone());
    Ok(Outcome {
        stack: result,
        stacks,
        hdr,
        used,
        total,
        object,
        integration,
        subs,
        log,
        options: *opts,
        cosmetic: cos,
        local_norm,
        drizzle: r.drizzle.clone(),
        drizzle_stack: r.drizzle_stack.clone(),
        coverage: r.coverage.clone(),
        dither: r.dither,
        notes,
        filter: None,
        filters,
        crop,
        colour,
        nights,
    })
}

/// Eerste kleurbeeld uit de uitgelijnde filtermasters: RGB als R, G en B er zijn (lineair,
/// achtergrond gelijk), anders SHO (Hα, OIII, SII) of HOO (Hα, OIII) met signaalbalans.
/// `None` als er geen combinatie is.
#[allow(clippy::type_complexity)]
fn auto_colour(
    get: &dyn Fn(crate::channels::Slot) -> Option<(crate::Image, Header)>,
) -> Option<Result<(crate::Image, String), String>> {
    use crate::channels::{self, Slot};
    use crate::palette::{self, Palette, PaletteOptions};
    let (r, g, b) = (get(Slot::R), get(Slot::G), get(Slot::B));
    if let (Some(r), Some(g), Some(b)) = (&r, &g, &b) {
        return Some(
            channels::combine_rgb(&r.0, &g.0, &b.0, &channels::RgbOptions::default())
                .map(|x| (x.0, "RGB".to_string())),
        );
    }
    let (ha, oiii, sii) = (get(Slot::Ha), get(Slot::Oiii), get(Slot::Sii));
    let (Some(ha), Some(oiii)) = (ha, oiii) else {
        return None;
    };
    let pal = if sii.is_some() {
        Palette::Sho
    } else {
        Palette::Hoo
    };
    let o = PaletteOptions::with_palette(pal);
    Some(
        palette::combine(
            Some(&ha.0),
            Some(&oiii.0),
            sii.as_ref().map(|s| &s.0),
            None,
            &o,
        )
        .map(|x| (x.image, pal.key().to_uppercase())),
    )
}

/// Gemaakte masters in deze run: (frames, bestand), zodat gedeelde darks en bias niet per
/// filter opnieuw gemaakt worden.
type MasterCache = Vec<(Vec<PathBuf>, PathBuf)>;

/// Eén filter (of een nacht zonder filters) uitvoeren. `tag`: filternaam in de bestandsnamen.
#[allow(clippy::too_many_arguments)]
fn run_one(
    nights: &[&Plan],
    out: &Path,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    tag: Option<&str>,
    cache: &mut MasterCache,
    progress: &mut dyn FnMut(&str),
) -> Result<Outcome, FitsError> {
    let out = out.to_path_buf();
    let many = nights.len() > 1;
    let tag = tag.map(safe_name);
    let cal_root = match &tag {
        Some(t) => out.join("gekalibreerd").join(t),
        None => out.join("gekalibreerd"),
    };
    std::fs::create_dir_all(&cal_root)?;
    let mut log: Vec<String> = vec![];
    let mut say = |s: String, log: &mut Vec<String>| {
        progress(&s);
        log.push(s);
    };
    let names = night_names(nights.iter().copied());

    // masters maken of ophalen; `night_out` is de uitvoermap van de nacht waar ze bij horen
    let mut master_path = |kind: FrameKind,
                           src: &Source,
                           with: &Masters,
                           (exposure, temp): (Option<f64>, Option<f64>),
                           (night_out, iso): (&Path, Option<i64>),
                           say: &mut dyn FnMut(String, &mut Vec<String>),
                           log: &mut Vec<String>|
     -> Result<Option<PathBuf>, FitsError> {
        match src {
            Source::None => Ok(None),
            Source::Library(e) => {
                say(tr!("{a}: uit de bibliotheek", a = kind.name()), log);
                Ok(Some(lib.path(e)))
            }
            Source::Frames(paths) => {
                if let Some((_, p)) = cache.iter().find(|c| c.0 == *paths) {
                    say(tr!("{a}: master al gemaakt", a = kind.name()), log);
                    return Ok(Some(p.clone()));
                }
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
                let name = match (kind, exposure, &tag) {
                    (FrameKind::Dark, Some(e), _) => format!("master_dark_{e:.0}s.fits"),
                    (FrameKind::Flat, _, Some(t)) => format!("master_flat_{t}.fits"),
                    _ => format!("master_{}.fits", kind.single()),
                };
                std::fs::create_dir_all(night_out)?;
                let p = night_out.join(name);
                fits::write(&p, &res.image, Some(&header))?;
                cache.push((paths.clone(), p.clone()));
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

    /// De lights van één nacht in één belichtingsgroep, met de masters van die nacht.
    struct Part {
        night: usize,
        lights: Vec<FrameMeta>,
        bias: Option<PathBuf>,
        dark: Option<PathBuf>,
        flat: Option<PathBuf>,
    }
    let none = Masters::default();
    let mut notes: Vec<String> = vec![];
    // belichtingsgroepen over de nachten heen: (belichting, delen per nacht)
    let mut unions: Vec<(Option<f64>, Vec<Part>)> = vec![];
    for (k, plan) in nights.iter().enumerate() {
        if plan.lights.is_empty() {
            continue;
        }
        let night_out = if many {
            plan.dir.join(OUT_DIR)
        } else {
            out.clone()
        };
        let iso = plan.lights[0].iso;
        if many {
            say(
                tr!(
                    "— Nacht {a}: {n} lights",
                    a = names[k].clone(),
                    n = plan.all_lights()
                ),
                &mut log,
            );
        }
        let at = (night_out.as_path(), iso);
        let bias = master_path(
            FrameKind::Bias,
            &plan.bias,
            &none,
            (None, None),
            at,
            &mut say,
            &mut log,
        )?;
        let groups = plan.groups();
        let mut darks = vec![];
        for g in &groups {
            let t = g.lights.first().and_then(|f| f.temp);
            darks.push(master_path(
                FrameKind::Dark,
                &g.dark,
                &none,
                (g.exposure(), t),
                at,
                &mut say,
                &mut log,
            )?);
        }
        let for_flats = Masters::load(bias.as_deref().and_then(Path::to_str), None, None, false)?;
        let flat = master_path(
            FrameKind::Flat,
            &plan.flat,
            &for_flats,
            (None, None),
            at,
            &mut say,
            &mut log,
        )?;
        if many && flat.is_none() {
            let m = tr!(
                "Nacht {a}: geen flat; de subs van die nacht gaan zonder flat de stapel in",
                a = names[k].clone()
            );
            say(format!("⚠ {m}"), &mut log);
            notes.push(m);
        }
        for (g, dark) in groups.into_iter().zip(darks) {
            let e = g.exposure();
            let part = Part {
                night: k,
                lights: g.lights,
                bias: bias.clone(),
                dark,
                flat: flat.clone(),
            };
            // dezelfde groep als een eerdere nacht: (bijna) dezelfde belichting; twee groepen
            // van één nacht blijven altijd apart
            let fits_in = |u: &(Option<f64>, Vec<Part>)| {
                u.1.iter().all(|p| p.night != k)
                    && match (u.0, e) {
                        (Some(a), Some(b)) => !hdr_apart(Some(a), Some(b)),
                        (None, None) => true,
                        _ => false,
                    }
            };
            let close = |u: &(Option<f64>, Vec<Part>)| match (u.0, e) {
                (Some(a), Some(b)) => (a - b).abs(),
                _ => 0.0,
            };
            let best = unions
                .iter()
                .enumerate()
                .filter(|(_, u)| fits_in(u))
                .min_by(|a, b| close(a.1).total_cmp(&close(b.1)))
                .map(|(i, _)| i);
            match best {
                Some(i) => unions[i].1.push(part),
                None => unions.push((e, vec![part])),
            }
        }
    }
    let count = |u: &(Option<f64>, Vec<Part>)| u.1.iter().map(|p| p.lights.len()).sum::<usize>();
    if many {
        // de groep met de meeste lights is de hoofdgroep
        unions.sort_by_key(|u| std::cmp::Reverse(count(u)));
        // een nacht met een ander beeldformaat (andere camera of uitsnede) kan er niet bij
        let size = unions
            .first()
            .and_then(|u| u.1.first())
            .and_then(|p| p.lights.first())
            .and_then(|f| f.size);
        for u in &mut unions {
            u.1.retain(|p| {
                let s = p.lights.first().and_then(|f| f.size);
                let ok = s == size || s.is_none() || size.is_none();
                if !ok {
                    notes.push(tr!(
                        "Nacht {a}: ander beeldformaat; die subs doen niet mee",
                        a = names[p.night].clone()
                    ));
                }
                ok
            });
        }
        unions.retain(|u| !u.1.is_empty());
        let isos: Vec<Option<i64>> = {
            let mut v: Vec<Option<i64>> = unions
                .first()
                .map(|u| {
                    u.1.iter()
                        .map(|p| p.lights.first().and_then(|f| f.iso))
                        .collect()
                })
                .unwrap_or_default();
            v.sort();
            v.dedup();
            v
        };
        if isos.len() > 1 {
            notes.push(
                tr!("De nachten hebben niet dezelfde ISO of gain; de subs worden op elkaar genormaliseerd en gewogen op ruis")
                    .into(),
            );
        }
        for nt in &notes {
            if !log.iter().any(|l| l.ends_with(nt.as_str())) {
                say(format!("⚠ {nt}"), &mut log);
            }
        }
    }
    if unions.first().map(count).unwrap_or(0) < 2 {
        return Err(FitsError::Invalid(tr!("minstens twee lights nodig").into()));
    }

    let object = nights
        .iter()
        .find_map(|p| p.lights.iter().find_map(|f| f.object.clone()));
    let safe = match &tag {
        Some(t) => format!("{}_{t}", safe_name(object.as_deref().unwrap_or("stapel"))),
        None => safe_name(object.as_deref().unwrap_or("stapel")),
    };
    let multi = unions.len() > 1;
    let mut stacks: Vec<(PathBuf, f64)> = vec![];
    let mut subs: Vec<SubQuality> = vec![];
    let (mut used, mut total, mut integration) = (0usize, 0usize, 0f64);
    let mut main_header: Option<Header> = None;
    let mut cos_sum: Option<CosmeticSummary> = None;
    let mut local_norm = 0usize;
    let mut drizzled: Option<(PathBuf, PathBuf, DrizzleReport)> = None;
    let mut dither: Option<DitherStats> = None;

    for (gi, (exposure, parts)) in unions.iter().enumerate() {
        let main = gi == 0;
        let label = exposure_label(*exposure);
        let n: usize = parts.iter().map(|p| p.lights.len()).sum();
        if multi {
            say(
                tr!(
                    "— Groep {a}: {n} subs van {b}",
                    a = gi + 1,
                    n = n,
                    b = label
                ),
                &mut log,
            );
        }
        let group_dir = if multi {
            cal_root.join(format!("{:.0}s", exposure.unwrap_or(0.0)))
        } else {
            cal_root.clone()
        };
        // kalibreren, cosmetisch corrigeren en debayeren, per nacht met de eigen masters
        let mut calibrated = vec![];
        let mut cfa_paths: Vec<PathBuf> = vec![];
        let mut fixed: Vec<Option<usize>> = vec![];
        let mut srcs: Vec<(&FrameMeta, usize)> = vec![];
        let want_cfa = main && opts.drizzle.is_some_and(|d| d.bayer);
        let mut i = 0usize;
        for part in parts {
            let masters = Masters::load(
                part.bias.as_deref().and_then(Path::to_str),
                part.dark.as_deref().and_then(Path::to_str),
                part.flat.as_deref().and_then(Path::to_str),
                true,
            )?;
            let cal_dir = if many {
                group_dir.join(&names[part.night])
            } else {
                group_dir.clone()
            };
            std::fs::create_dir_all(&cal_dir)?;
            let use_map = masters.dark.is_some();
            let cos_on = !opts.cosmetic.is_off() && (use_map || opts.cosmetic.uses_auto());
            let mut defects: Option<DefectMap> = None;
            let mut map_ready = false;
            for f in &part.lights {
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
                    if part.bias.is_some() { "B" } else { "" },
                    if part.dark.is_some() { "D" } else { "" },
                    if part.flat.is_some() { "F" } else { "" }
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
                    img =
                        debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc);
                    debayer::strip_bayer_keys(&mut hdr);
                }
                let p = cal_dir.join(format!("{name}_c.fits"));
                fits::write(&p, &img, Some(&hdr))?;
                calibrated.push(p);
                srcs.push((f, part.night));
                i += 1;
                say(tr!("Gekalibreerd {a}/{n}", a = i, n = n), &mut log);
            }
        }

        // stapelen
        say(tr!("Uitlijnen en stapelen…").into(), &mut log);
        let mut o = stack::StackOptions {
            rules: opts.select,
            local_norm: opts.local_norm,
            cancel: cancel.clone(),
            ..Default::default()
        };
        if let Some(r) = opts.rejection {
            o.rejection = r;
        }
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
        let bent: Vec<f64> = r
            .aligned
            .iter()
            .filter_map(|a| a.distortion.map(|d| d.max_offset(rw, rh)))
            .collect();
        if !bent.is_empty() {
            say(
                tr!(
                    "Veldvervorming meegenomen bij {a} van {b} frames (tot {c} px in de hoeken)",
                    a = bent.len(),
                    b = r.aligned.len(),
                    c = format!("{:.1}", bent.iter().cloned().fold(0.0, f64::max))
                ),
                &mut log,
            );
            if opts.drizzle.is_some() && main {
                let nt = tr!(
                    "Drizzle houdt nog geen rekening met de veldvervorming; in de hoeken kunnen sterren iets onscherper zijn dan in de gewone stapel"
                );
                say(format!("⚠ {nt}"), &mut log);
                notes.push(nt.to_string());
            }
        }
        let centre = (rw as f64 / 2.0, rh as f64 / 2.0);
        let g_used = r.frames.iter().filter(|f| f.skipped.is_none()).count();
        let wmax = r
            .frames
            .iter()
            .map(|f| f.weight)
            .fold(0f32, f32::max)
            .max(1e-12);
        for ((f, (src, night)), fx) in r.frames.iter().zip(&srcs).zip(&fixed) {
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
                filter: src.filter.clone(),
                night: many.then(|| names[*night].clone()),
            });
        }
        let path = if multi {
            out.join(format!(
                "{safe}_{:.0}s_stapel.fits",
                exposure.unwrap_or(0.0)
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
        stacks.push((path, exposure.unwrap_or(0.0)));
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
    let shares = night_shares(&subs, nights.iter().copied());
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
        filter: nights[0].filter.clone(),
        filters: vec![],
        crop: None,
        colour: None,
        nights: shares,
    })
}

/// Namen voor de nachten: de naam van de nachtmap, met een volgnummer ervoor als twee
/// nachten dezelfde naam hebben (mappen op verschillende plekken).
fn night_names<'a>(nights: impl Iterator<Item = &'a Plan>) -> Vec<String> {
    let raw: Vec<String> = nights
        .map(|p| {
            p.dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "nacht".into())
        })
        .collect();
    raw.iter()
        .enumerate()
        .map(|(i, n)| {
            if raw.iter().filter(|m| *m == n).count() > 1 {
                format!("{:02}_{n}", i + 1)
            } else {
                n.clone()
            }
        })
        .collect()
}

/// Per nacht wat er in de stapel zit, uit de subs (leeg als de subs geen nacht hebben).
fn night_shares<'a>(subs: &[SubQuality], plans: impl Iterator<Item = &'a Plan>) -> Vec<NightShare> {
    let mut v: Vec<NightShare> = vec![];
    let mut dirs: Vec<(String, PathBuf, bool)> = vec![];
    let plans: Vec<&Plan> = plans.collect();
    let mut uniq: Vec<&Plan> = vec![];
    for p in &plans {
        if !uniq.iter().any(|q| q.dir == p.dir) {
            uniq.push(p);
        }
    }
    for (n, p) in night_names(uniq.iter().copied()).into_iter().zip(&uniq) {
        let flat = plans
            .iter()
            .filter(|q| q.dir == p.dir)
            .all(|q| q.flat != Source::None);
        dirs.push((n, p.dir.clone(), flat));
    }
    for s in subs {
        let Some(n) = &s.night else { continue };
        let k = match v.iter().position(|x| x.name == *n) {
            Some(k) => k,
            None => {
                let d = dirs.iter().find(|d| d.0 == *n);
                v.push(NightShare {
                    name: n.clone(),
                    dir: d.map(|d| d.1.clone()).unwrap_or_default(),
                    used: 0,
                    total: 0,
                    integration: 0.0,
                    flat: d.map(|d| d.2).unwrap_or(false),
                    fwhm: 0.0,
                });
                v.len() - 1
            }
        };
        v[k].total += 1;
        if s.skipped.is_none() {
            v[k].used += 1;
            v[k].integration += s.exposure.unwrap_or(0.0);
        }
    }
    for x in &mut v {
        let mut f: Vec<f32> = subs
            .iter()
            .filter(|s| s.night.as_deref() == Some(&x.name) && s.skipped.is_none() && s.fwhm > 0.0)
            .map(|s| s.fwhm)
            .collect();
        f.sort_by(f32::total_cmp);
        x.fwhm = f.get(f.len() / 2).copied().unwrap_or(0.0);
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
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

    /// Een synthetische mononacht (geen BAYERPAT, `FILTER` per frame): per filter `n` lights
    /// van hetzelfde sterrenveld, per filter verschoven en gedraaid (`(filter, dx, dy, draai°,
    /// helderheid)`), kleine dithering per sub, darks, en flats voor de filters in `flats`
    /// (vignettering per filter anders) plus één flatset met een filter zonder lights (SII).
    pub(crate) fn write_mono_night(
        dir: &Path,
        filters: &[(&str, f32, f32, f32, f32)],
        flats: &[&str],
        n: usize,
    ) {
        let (w, h) = (192usize, 144usize);
        // willekeurig maar vast (een rooster is symmetrisch en misleidt het koppelen)
        let u = |k: usize, seed: u64| {
            0.5 + 0.5 * crate::stars::tests::gauss(k, seed).clamp(-1.7, 1.7) / 1.7
        };
        let field: Vec<(f32, f32, f32)> = (0..70usize)
            .map(|k| {
                (
                    8.0 + (w - 16) as f32 * u(k, 21),
                    8.0 + (h - 16) as f32 * u(k, 22),
                    0.12 + 0.8 * u(k, 23),
                )
            })
            .collect();
        let vign = |x: usize, y: usize, k: f32| {
            let (dx, dy) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
            1.0 - k * (dx * dx + dy * dy)
        };
        let write =
            |sub: &str, name: &str, kind: &str, exp: f64, filter: Option<&str>, img: &Image| {
                let mut hd = Header::default();
                hd.set("SIMPLE", "T");
                hd.set("IMAGETYP", kind);
                hd.set("EXPTIME", format!("{exp}"));
                hd.set("GAIN", "100");
                if let Some(f) = filter {
                    hd.set("FILTER", f);
                }
                if kind == "LIGHT" {
                    hd.set("OBJECT", "NGC 6888");
                }
                let d = dir.join(sub);
                std::fs::create_dir_all(&d).unwrap();
                fits::write(d.join(name), img, Some(&hd)).unwrap();
            };
        let noise = |i: usize, seed: u64| crate::stars::tests::gauss(i, seed);
        for (fi, (f, sx, sy, rot, amp)) in filters.iter().enumerate() {
            let vk = 0.3 + 0.1 * fi as f32;
            let (c, s) = (rot.to_radians().cos(), rot.to_radians().sin());
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            for k in 0..n {
                let (dx, dy) = (
                    0.6 * (((k * 7 + fi) % 5) as f32 / 4.0 - 0.5),
                    0.6 * (((k * 3 + 2 * fi) % 5) as f32 / 4.0 - 0.5),
                );
                let mut p = vec![0.04f32; w * h];
                for (x, y, a) in &field {
                    let (ux, uy) = (x - cx, y - cy);
                    let xr = cx + c * ux - s * uy + sx + dx;
                    let yr = cy + s * ux + c * uy + sy + dy;
                    crate::stars::add_gaussian(&mut p, w, h, xr, yr, a * amp, 2.4);
                }
                for (i, v) in p.iter_mut().enumerate() {
                    *v = *v * vign(i % w, i / w, vk)
                        + 0.02
                        + 0.0012 * noise(i, (fi * 100 + k) as u64);
                }
                let img = Image {
                    width: w,
                    height: h,
                    channels: 1,
                    data: p,
                };
                write(
                    "lights",
                    &format!("{f}_{k:03}.fits"),
                    "LIGHT",
                    120.0,
                    Some(f),
                    &img,
                );
            }
            if flats.contains(f) {
                for k in 0..3 {
                    let img = Image::from_fn(w, h, 1, |x, y, _| {
                        0.5 * vign(x, y, vk)
                            + 0.02
                            + 0.001 * noise(y * w + x, 9000 + (fi * 10 + k) as u64)
                    });
                    write(
                        "flats",
                        &format!("flat_{f}_{k}.fits"),
                        "FLAT",
                        1.0,
                        Some(f),
                        &img,
                    );
                }
            }
        }
        for k in 0..3 {
            let img = Image::from_fn(w, h, 1, |x, y, _| {
                0.5 * vign(x, y, 0.2) + 0.02 + 0.001 * noise(y * w + x, 7700 + k)
            });
            write(
                "flats",
                &format!("flat_SII_{k}.fits"),
                "FLAT",
                1.0,
                Some("S2"),
                &img,
            );
            let d = Image::from_fn(w, h, 1, |x, y, _| {
                0.02 + 0.0008 * noise(y * w + x, 8800 + k)
            });
            write("darks", &format!("dark_{k}.fits"), "DARK", 120.0, None, &d);
        }
    }

    #[test]
    fn mono_night_per_filter() {
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("nacht");
        // (filter zoals in de header, verschuiving x, y, draaiing, helderheid)
        let filters = [
            ("Lum", 0.0, 0.0, 0.0, 1.0),
            ("Red", 2.6, -1.4, 0.0, 0.7),
            ("G", -1.8, 2.2, 0.0, 0.8),
            ("Blue", 3.3, 1.1, 0.0, 0.6),
            ("H-alpha", -2.4, -3.1, 0.5, 0.45),
            ("O3", 4.1, 2.7, -0.4, 0.35),
        ];
        write_mono_night(&night, &filters, &["Lum", "Red", "G", "Blue", "H-alpha"], 4);
        let frames = scan(&night);
        assert!(frames.iter().any(|f| f.filter.as_deref() == Some("Ha")));
        let mut lib = Library::open(tmp.path().join("bib"));
        let p = plan(&night, &frames, &lib);
        let names: Vec<String> = p.all().iter().map(|q| q.filter_label()).collect();
        assert_eq!(names, ["L", "R", "G", "B", "Hα", "OIII"]);
        for q in p.all() {
            assert_eq!(q.lights.len(), 4, "{}", q.filter_label());
            assert!(matches!(&q.dark, Source::Frames(v) if v.len() == 3));
            match q.filter.as_deref() {
                Some("OIII") => assert_eq!(q.flat, Source::None),
                Some(f) => {
                    let Source::Frames(v) = &q.flat else {
                        panic!("geen flat voor {f}");
                    };
                    assert_eq!(v.len(), 3);
                    // alleen flats van dit filter
                    for path in v {
                        let m = read_meta(path).unwrap();
                        assert_eq!(m.filter.as_deref(), Some(f));
                    }
                }
                None => panic!("filter verwacht"),
            }
        }
        assert!(
            p.warnings
                .iter()
                .any(|w| w.starts_with("[OIII]") && w.contains("flat")),
            "{:?}",
            p.warnings
        );
        let sii: Vec<_> = p
            .skipped
            .iter()
            .filter(|(path, _)| path.to_string_lossy().contains("flat_SII"))
            .collect();
        assert_eq!(sii.len(), 3, "{:?}", p.skipped);
        assert!(sii[0].1.contains("SII"), "{:?}", sii[0]);
        // alleen een deel van de filters (--filter Ha,OIII)
        let part = p.keep_filters(&["H-alpha", "o3"]).expect("Hα en OIII");
        let names: Vec<String> = part.all().iter().map(|q| q.filter_label()).collect();
        assert_eq!(names, ["Hα", "OIII"]);
        assert_eq!(
            part.skipped.len(),
            p.skipped.len() + 16,
            "16 lights van L, R, G, B overgeslagen"
        );
        assert!(p.keep_filters(&["SII"]).is_none());
        let single = p.keep_filters(&["L"]).unwrap();
        assert!(!single.multi_filter());
        // uitvoeren
        let out = run(&p, &mut lib, |_| {}).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(out.filters.len(), 6, "{:?}", out.log);
        assert_eq!(out.total, 24);
        assert!(out.filters[0].reference, "L is de referentie");
        let crop = out.crop.expect("uitsnede");
        assert!(
            crop.width > 150 && crop.height > 110 && crop.width < 192,
            "{crop:?}"
        );
        assert!(out.filters.iter().all(|f| f.flat == (f.label() != "OIII")));
        assert!(out.subs.iter().all(|s| s.filter.is_some()));
        // namen en mono
        let l = out.filters[0].aligned.clone().unwrap();
        assert!(l.ends_with("NGC_6888_L_uitgelijnd.fits"), "{l:?}");
        assert!(out.filters[4].stack.ends_with("NGC_6888_Ha_stapel.fits"));
        assert!(night.join(OUT_DIR).join("master_flat_Ha.fits").exists());
        let (limg, _) = fits::read(&l).unwrap();
        assert_eq!(limg.channels, 1);
        // verschuiving per filter ≈ de geplante (plus hooguit de dithering)
        for (fs, (_, sx, sy, rot, _)) in out.filters.iter().zip(&filters) {
            let a = fs.align.unwrap();
            assert!(
                (a.shift.0 as f32 - sx).abs() < 1.0 && (a.shift.1 as f32 - sy).abs() < 1.0,
                "{}: {a:?}",
                fs.label()
            );
            assert!(
                (a.rotation as f32 - rot).abs() < 0.1,
                "{}: {a:?}",
                fs.label()
            );
        }
        // subpixel: de sterren van elk uitgelijnd filter vallen op die van L
        let o = crate::stars::DetectOptions::default();
        let det = |img: &Image| crate::stars::detect(&img.data, img.width, img.height, &o);
        let ls = det(&limg);
        for fs in &out.filters[1..] {
            let (img, _) = fits::read(fs.aligned.as_ref().unwrap()).unwrap();
            assert_eq!((img.width, img.height), (limg.width, limg.height));
            let st = det(&img);
            let mut d = vec![];
            for a in ls.iter().take(40) {
                let best = st
                    .iter()
                    .map(|b| ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt())
                    .fold(f32::MAX, f32::min);
                if best < 2.0 {
                    d.push(best);
                }
            }
            let med = crate::stats::median(&d);
            assert!(
                d.len() > 20 && med < 0.15,
                "{}: {med} px over {}",
                fs.label(),
                d.len()
            );
        }
        // automatisch kleurbeeld uit R, G en B
        let (cp, how) = out.colour.clone().expect("kleurbeeld");
        assert_eq!(how, "RGB");
        assert_eq!(out.stack, cp);
        let (cimg, _) = fits::read(&cp).unwrap();
        assert_eq!(cimg.channels, 3);
    }

    #[test]
    fn single_filter_night_with_unlabelled_flats() {
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("nacht");
        write_mono_night(&night, &[("Ha", 0.0, 0.0, 0.0, 0.6)], &[], 3);
        // flats zonder FILTER
        for k in 0..3 {
            let img = Image::from_fn(192, 144, 1, |_, _, _| 0.5);
            let mut hd = Header::default();
            hd.set("IMAGETYP", "FLAT");
            hd.set("EXPTIME", "1");
            hd.set("GAIN", "100");
            fits::write(night.join(format!("vlak{k}.fits")), &img, Some(&hd)).unwrap();
        }
        let frames = scan(&night);
        let lib = Library::open(tmp.path().join("bib"));
        let p = plan(&night, &frames, &lib);
        assert!(!p.multi_filter());
        assert_eq!(p.filter.as_deref(), Some("Ha"));
        assert!(matches!(&p.flat, Source::Frames(v) if v.len() == 3));
        assert!(
            p.warnings.iter().any(|w| w.contains("FILTER")),
            "{:?}",
            p.warnings
        );
        // de flats met een ander filter (SII) worden niet gebruikt
        assert!(p
            .skipped
            .iter()
            .any(|(path, why)| path.to_string_lossy().contains("flat_SII") && why.contains("SII")));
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

    /// Demogegevens voor handmatig proberen en de schermafbeeldingen (niet in de gewone
    /// testrun): `NACHTWACHT_DEMO_DIR=/tmp/demo cargo test -p nachtwacht-imaging --lib
    /// demo_data -- --ignored`. Schrijft `mono/` (een mononacht L, R, G, B, Hα, OIII, SII met
    /// een schilnevel, flats behalve voor SII, darks) en `dualband_osc.fits` (een
    /// kleurenstapel met dualbandfilter, nog als Bayer-mozaïek RGGB).
    #[test]
    #[ignore]
    fn demo_data() {
        let Some(root) = std::env::var_os("NACHTWACHT_DEMO_DIR") else {
            return;
        };
        let root = PathBuf::from(root);
        let (w, h) = (480usize, 360usize);
        let g = crate::stars::tests::gauss;
        let u = |k: usize, seed: u64| 0.5 + 0.5 * g(k, seed).clamp(-1.7, 1.7) / 1.7;
        // sterren: positie, helderheid en kleur (r, g, b)
        let stars: Vec<(f32, f32, f32, [f32; 3])> = (0..260usize)
            .map(|k| {
                let t = u(k, 34); // 0 = blauw, 1 = rood
                let a = 0.03 + 0.9 * u(k, 33).powi(4);
                let col = [0.55 + 0.7 * t, 0.85 + 0.1 * t, 1.25 - 0.8 * t];
                (
                    6.0 + (w - 12) as f32 * u(k, 31),
                    6.0 + (h - 12) as f32 * u(k, 32),
                    a,
                    col,
                )
            })
            .collect();
        // nevel: Hα-schil, OIII buitenrand en kern, SII in vlekken
        let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.52);
        let neb = |x: f32, y: f32| -> [f32; 3] {
            let (dx, dy) = (x - cx, (y - cy) * 1.25);
            let r = (dx * dx + dy * dy).sqrt();
            let ang = dy.atan2(dx);
            let fil = 0.55
                + 0.45
                    * ((0.07 * x + 1.7 * (0.031 * y).sin()).sin() * (0.05 * y - 0.8 * ang).cos());
            let shell = (-((r - 110.0) / 16.0).powi(2)).exp() * fil;
            let glow = 0.25 * (-(r / 95.0).powi(2)).exp();
            let ha = 0.30 * (shell + glow);
            let o3 = 0.07 * (-((r - 126.0) / 7.0).powi(2)).exp() * (0.7 + 0.3 * ang.sin())
                + 0.04 * (-(r / 60.0).powi(2)).exp();
            let s2 = 0.09 * shell * (0.5 + 0.5 * (0.09 * x - 0.06 * y).sin()).powi(2);
            [ha, o3, s2]
        };
        let maps: Vec<[f32; 3]> = (0..w * h)
            .map(|i| neb((i % w) as f32, (i / w) as f32))
            .collect();
        let write =
            |path: &Path, img: &Image, kind: &str, exp: f64, filter: Option<&str>, bayer: bool| {
                let mut hd = Header::default();
                hd.set("SIMPLE", "T");
                hd.set("IMAGETYP", kind);
                hd.set("EXPTIME", format!("{exp}"));
                hd.set("GAIN", "100");
                hd.set("CCD-TEMP", "-10");
                if let Some(f) = filter {
                    hd.set("FILTER", f);
                }
                if bayer {
                    hd.set("BAYERPAT", "RGGB");
                }
                if kind == "LIGHT" {
                    hd.set("OBJECT", "NGC 6888");
                }
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                fits::write(path, img, Some(&hd)).unwrap();
            };
        // (filter, nevel per bron, sterkleurkanaal (None = alle, voor L), sterhelderheid,
        //  continuüm, verschuiving x, y, draaiing)
        type Spec<'a> = (&'a str, [f32; 3], Option<usize>, f32, f32, f32, f32, f32);
        let specs: [Spec; 7] = [
            (
                "Luminance",
                [1.0, 1.0, 0.6],
                None,
                1.0,
                0.012,
                0.0,
                0.0,
                0.0,
            ),
            ("Red", [0.9, 0.0, 0.8], Some(0), 0.7, 0.004, 2.6, -1.4, 0.0),
            (
                "Green",
                [0.0, 0.5, 0.0],
                Some(1),
                0.7,
                0.004,
                -1.8,
                2.2,
                0.0,
            ),
            ("Blue", [0.0, 0.9, 0.0], Some(2), 0.7, 0.004, 3.3, 1.1, 0.0),
            (
                "H-alpha 7nm",
                [1.0, 0.0, 0.0],
                None,
                0.25,
                0.0,
                -2.4,
                -3.1,
                0.4,
            ),
            ("OIII", [0.0, 1.0, 0.0], None, 0.18, 0.0, 4.1, 2.7, -0.3),
            ("SII", [0.0, 0.0, 1.0], None, 0.15, 0.0, -1.2, 3.6, 0.2),
        ];
        let mono = root.join("mono");
        for (fi, (f, mix, ch, sa, cont, sx, sy, rot)) in specs.iter().enumerate() {
            let (c, s) = (rot.to_radians().cos(), rot.to_radians().sin());
            let vk = 0.35;
            for k in 0..5 {
                let (jx, jy) = (0.7 * g(k, 77 + fi as u64), 0.7 * g(k, 88 + fi as u64));
                // ware hemel op deze pixel: omgekeerd transformeren
                let mut p = vec![0f32; w * h];
                for (i, v) in p.iter_mut().enumerate() {
                    let (x, y) = (
                        (i % w) as f32 - w as f32 / 2.0 - sx - jx,
                        (i / w) as f32 - h as f32 / 2.0 - sy - jy,
                    );
                    let (xs, ys) = (
                        c * x + s * y + w as f32 / 2.0,
                        -s * x + c * y + h as f32 / 2.0,
                    );
                    let n = neb(xs, ys);
                    *v = mix[0] * n[0] + mix[1] * n[1] + mix[2] * n[2] + cont;
                }
                for (x, y, a, col) in &stars {
                    let (ux, uy) = (x - w as f32 / 2.0, y - h as f32 / 2.0);
                    let xr = w as f32 / 2.0 + c * ux - s * uy + sx + jx;
                    let yr = h as f32 / 2.0 + s * ux + c * uy + sy + jy;
                    let amp = a * sa * ch.map(|i| col[i]).unwrap_or(1.0);
                    crate::stars::add_gaussian(&mut p, w, h, xr, yr, amp, 2.6);
                }
                for (i, v) in p.iter_mut().enumerate() {
                    let (dx, dy) = (
                        (i % w) as f32 / w as f32 - 0.5,
                        (i / w) as f32 / h as f32 - 0.5,
                    );
                    let vig = 1.0 - vk * (dx * dx + dy * dy);
                    *v = *v * vig + 0.02 + 0.006 * g(i, (fi * 100 + k) as u64 + 5000);
                }
                let img = Image {
                    width: w,
                    height: h,
                    channels: 1,
                    data: p,
                };
                let name = f.split_whitespace().next().unwrap();
                write(
                    &mono.join("lights").join(format!("{name}_{k:03}.fits")),
                    &img,
                    "LIGHT",
                    300.0,
                    Some(f),
                    false,
                );
            }
            if *f != "SII" {
                for k in 0..3 {
                    let img = Image::from_fn(w, h, 1, |x, y, _| {
                        let (dx, dy) = (x as f32 / w as f32 - 0.5, y as f32 / h as f32 - 0.5);
                        0.5 * (1.0 - vk * (dx * dx + dy * dy))
                            + 0.02
                            + 0.002 * g(y * w + x, 9000 + (fi * 10 + k) as u64)
                    });
                    write(
                        &mono.join("flats").join(format!(
                            "flat_{}_{k}.fits",
                            f.split_whitespace().next().unwrap()
                        )),
                        &img,
                        "FLAT",
                        2.0,
                        Some(f),
                        false,
                    );
                }
            }
        }
        for k in 0..3 {
            let img = Image::from_fn(w, h, 1, |x, y, _| {
                0.02 + 0.0008 * g(y * w + x, 7000 + k as u64)
            });
            write(
                &mono.join("darks").join(format!("dark_{k}.fits")),
                &img,
                "DARK",
                300.0,
                None,
                false,
            );
        }
        // dualband op een kleurencamera: één gestapeld mozaïek (RGGB)
        let m = crate::dualband::DEFAULT_MATRIX;
        let mut cfa = vec![0f32; w * h];
        let mut rgb = vec![[0f32; 3]; w * h];
        for (i, px) in rgb.iter_mut().enumerate() {
            let n = maps[i];
            for c in 0..3 {
                px[c] = m[c][0] * n[0] + m[c][1] * n[1] * 2.5 + 0.03;
            }
        }
        for c in 0..3 {
            let mut layer = vec![0f32; w * h];
            for (x, y, a, col) in &stars {
                crate::stars::add_gaussian(&mut layer, w, h, *x, *y, 0.5 * a * col[c], 3.2);
            }
            for (px, l) in rgb.iter_mut().zip(&layer) {
                px[c] += l;
            }
        }
        for (i, v) in cfa.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w);
            let c = match (x % 2, y % 2) {
                (0, 0) => 0,
                (1, 1) => 2,
                _ => 1,
            };
            *v = rgb[i][c] + 0.003 * g(i, 4242);
        }
        let img = Image {
            width: w,
            height: h,
            channels: 1,
            data: cfa,
        };
        write(
            &root.join("dualband_osc.fits"),
            &img,
            "LIGHT",
            300.0,
            Some("L-eXtreme"),
            true,
        );
    }
}
