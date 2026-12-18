//! Een opnamenacht verwerken zonder handwerk: een map doorzoeken, lights, darks, flats en bias
//! herkennen, masters maken (of uit de bibliotheek halen), kalibreren, debayeren en stapelen.
//!
//! Herkennen gaat eerst op `IMAGETYP` in de header (zoals NINA hem schrijft), anders op de
//! naam van de map of het bestand ("darks", "flat_001.cr2", ...). Master darks en bias worden
//! in een bibliotheek bewaard, per ISO/gain, belichting en sensorformaat, zodat je ze in een
//! volgende nacht niet opnieuw hoeft te schieten.

use crate::calibrate::{self, Kind as MasterKind, Masters};
use crate::debayer;
use crate::fits::{self, FitsError, Header};
use crate::stack;
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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

/// Wat er gaat gebeuren met een nacht.
#[derive(Debug, Clone)]
pub struct Plan {
    pub dir: PathBuf,
    pub lights: Vec<FrameMeta>,
    pub bias: Source,
    pub dark: Source,
    pub flat: Source,
    /// Frames die niet herkend werden of niet bij de lights passen.
    pub skipped: Vec<(PathBuf, String)>,
    pub warnings: Vec<String>,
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
    let key = most_common(
        of(FrameKind::Light)
            .map(|f| (f.size, f.iso, f.exposure.map(|e| (e * 10.0).round() as i64))),
    );
    let mut lights = vec![];
    for f in of(FrameKind::Light) {
        let k = (f.size, f.iso, f.exposure.map(|e| (e * 10.0).round() as i64));
        if Some(k) == key {
            lights.push(f.clone());
        } else {
            skipped.push((
                f.path.clone(),
                tr!("light met een andere belichting, ISO of formaat dan de meeste").into(),
            ));
        }
    }
    let size = lights.first().and_then(|f| f.size);
    let iso = lights.first().and_then(|f| f.iso);
    let exposure = lights.first().and_then(|f| f.exposure);
    let temp = {
        let t: Vec<f64> = lights.iter().filter_map(|f| f.temp).collect();
        (!t.is_empty()).then(|| t.iter().sum::<f64>() / t.len() as f64)
    };
    let fits_size = |f: &&FrameMeta| size.is_none() || f.size.is_none() || f.size == size;

    let mut pick = |kind: FrameKind, want: &dyn Fn(&FrameMeta) -> bool| -> Source {
        let mut good = vec![];
        for f in of(kind) {
            if fits_size(&f) && want(f) {
                good.push(f.path.clone());
            } else {
                skipped.push((
                    f.path.clone(),
                    tr!(
                        "{a} past niet bij de lights",
                        a = kind.name().to_lowercase()
                    ),
                ));
            }
        }
        if good.len() >= 2 {
            return Source::Frames(good);
        }
        if good.len() == 1 {
            skipped.push((
                good[0].clone(),
                tr!("maar één frame; minstens twee nodig").into(),
            ));
        }
        match (kind, size) {
            (FrameKind::Dark | FrameKind::Bias, Some(sz)) => lib
                .find(kind, iso, exposure, temp, sz)
                .cloned()
                .map(Source::Library)
                .unwrap_or(Source::None),
            _ => Source::None,
        }
    };
    let dark = pick(FrameKind::Dark, &|f| {
        (iso.is_none() || f.iso.is_none() || f.iso == iso)
            && match (exposure, f.exposure) {
                (Some(a), Some(b)) => (a - b).abs() <= 0.02 * a.max(b),
                _ => true,
            }
    });
    let bias = pick(FrameKind::Bias, &|f| {
        iso.is_none() || f.iso.is_none() || f.iso == iso
    });
    let flat = pick(FrameKind::Flat, &|_| true);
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
        skipped,
        warnings,
    }
}

// ---------------------------------------------------------------- uitvoeren

/// Uitkomst van een verwerkte nacht.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub stack: PathBuf,
    pub used: usize,
    pub total: usize,
    pub log: Vec<String>,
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

/// Het plan uitvoeren. Schrijft alles in `<nacht>/nightgazer/`; masters darks en bias komen
/// ook in de bibliotheek. `progress` krijgt korte regels voor het logboek.
pub fn run(
    plan: &Plan,
    lib: &mut Library,
    mut progress: impl FnMut(&str),
) -> Result<Outcome, FitsError> {
    let out = plan.dir.join(OUT_DIR);
    let cal_dir = out.join("gekalibreerd");
    std::fs::create_dir_all(&cal_dir)?;
    let mut log: Vec<String> = vec![];
    let mut say = |s: String, log: &mut Vec<String>| {
        progress(&s);
        log.push(s);
    };
    if plan.lights.len() < 2 {
        return Err(FitsError::Invalid(tr!("minstens twee lights nodig").into()));
    }
    let first = &plan.lights[0];
    let (iso, exposure, size) = (first.iso, first.exposure, first.size.unwrap_or((0, 0)));
    let temp = first.temp;

    // masters maken of ophalen
    let mut master_path = |kind: FrameKind,
                           src: &Source,
                           with: &Masters,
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
                let p = out.join(format!("master_{}.fits", kind.single()));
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
    let bias = master_path(FrameKind::Bias, &plan.bias, &none, &mut log)?;
    let dark = master_path(FrameKind::Dark, &plan.dark, &none, &mut log)?;
    let for_flats = Masters::load(bias.as_deref().and_then(Path::to_str), None, None, false)?;
    let flat = master_path(FrameKind::Flat, &plan.flat, &for_flats, &mut log)?;
    let masters = Masters::load(
        bias.as_deref().and_then(Path::to_str),
        dark.as_deref().and_then(Path::to_str),
        flat.as_deref().and_then(Path::to_str),
        true,
    )?;
    let _ = size;

    // kalibreren en debayeren
    let mut calibrated = vec![];
    let n = plan.lights.len();
    for (i, f) in plan.lights.iter().enumerate() {
        let (mut img, mut hdr) = fits::read(&f.path)?;
        masters
            .calibrate(&mut img)
            .map_err(|e| FitsError::Invalid(format!("{}: {e}", f.path.display())))?;
        if let Some(b) = debayer::Bayer::from_header(&hdr) {
            img = debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc);
            debayer::strip_bayer_keys(&mut hdr);
        }
        let cal = format!(
            "{}{}{}",
            if bias.is_some() { "B" } else { "" },
            if dark.is_some() { "D" } else { "" },
            if flat.is_some() { "F" } else { "" }
        );
        hdr.set("CALSTAT", cal);
        hdr.set("IMAGETYP", "LIGHT");
        let name = f.path.file_stem().unwrap_or_default().to_string_lossy();
        let p = cal_dir.join(format!("{name}_c.fits"));
        fits::write(&p, &img, Some(&hdr))?;
        calibrated.push(p);
        say(tr!("Gekalibreerd {a}/{n}", a = i + 1, n = n), &mut log);
    }

    // stapelen
    say(tr!("Uitlijnen en stapelen…").into(), &mut log);
    let o = stack::StackOptions {
        max_fwhm_ratio: Some(1.6),
        ..Default::default()
    };
    let r = stack::stack(&calibrated, &o, |_| {})?;
    let used = r.frames.iter().filter(|f| f.skipped.is_none()).count();
    for f in &r.frames {
        if let Some(why) = &f.skipped {
            let name = f.path.file_name().unwrap_or_default().to_string_lossy();
            say(
                tr!("Overgeslagen: {name} ({why})", name = name, why = why),
                &mut log,
            );
        }
    }
    let object = plan
        .lights
        .iter()
        .find_map(|f| f.object.clone())
        .unwrap_or_else(|| "stapel".into());
    let safe: String = object
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stack_path = out.join(format!("{safe}_stapel.fits"));
    fits::write(&stack_path, &r.integration.image, Some(&r.header))?;
    say(
        tr!(
            "Klaar: {used} van {n} lights gestapeld in {a}",
            used = used,
            n = n,
            a = stack_path.file_name().unwrap_or_default().to_string_lossy()
        ),
        &mut log,
    );
    Ok(Outcome {
        stack: stack_path,
        used,
        total: n,
        log,
    })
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
mod tests {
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

    #[test]
    fn date_is_sane() {
        let d = today();
        assert_eq!(d.len(), 10);
        assert!(d.as_str() > "2024-01-01");
    }

    fn write_frame(dir: &Path, name: &str, kind: &str, exp: f64, value: f32, stars: bool) {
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
