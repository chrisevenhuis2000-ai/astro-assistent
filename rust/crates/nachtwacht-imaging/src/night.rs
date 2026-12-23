//! De automatische nacht: van de map met opnames naar een af beeld, zonder handwerk.
//!
//! 1. De nacht kiezen: in de map van NINA de submap met de nieuwste opnames (NINA maakt
//!    standaard een map per datum), of de map zelf als daar de opnames staan.
//! 2. Per object (OBJECT in de header) apart: plannen en stapelen met [`crate::session`]
//!    (masters, kalibreren, debayeren, uitlijnen, stapelen, HDR bij meerdere belichtingen).
//! 3. Afwerken met een werkstroom: de standaard ([`Workflow::standard`]) of een eigen
//!    werkstroom uit *Bewerken*.
//! 4. Opslaan als JPG (om te delen) en 16-bit TIFF (om verder te bewerken), plus een
//!    kleinere JPG voor de mail als het volle beeld te groot is.
//! 5. Een merkbestand `nightgazer/nacht.json`, zodat dezelfde nacht niet twee keer draait.
//!
//! Het mailen zelf zit in `nachtwacht_core::mail`; [`summary`] geeft de tekst.

use crate::image::Image;
use crate::session::{self, Library, Outcome, OUT_DIR};
use crate::workflow::Workflow;
use crate::{fits, stretch};
use nachtwacht_i18n::tr;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Naam van het merkbestand in de uitvoermap.
pub const MARKER: &str = "nacht.json";

/// Grootte waarboven een aparte, kleinere mail-JPG wordt gemaakt.
const MAIL_LIMIT: u64 = 15 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub struct NightOptions {
    /// Eigen werkstroom; `None` = de standaardafwerking.
    pub workflow: Option<Workflow>,
    /// `false` = alleen stapelen, niet afwerken.
    pub finish: bool,
    /// Ook draaien als deze nacht al verwerkt is.
    pub force: bool,
    /// Stapelinstellingen (cosmetisch, lokale normalisatie, drizzle).
    pub stack: session::Options,
    /// Afbreken.
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// De hoofdmap met de nachtmappen. Staat de nacht daar direct onder en is een object ook
    /// in eerdere nachten opgenomen, dan worden na de nacht ook alle nachten samen gestapeld
    /// en afgewerkt ([`crate::project`]). `None` = niet doen.
    pub project_root: Option<PathBuf>,
}

/// De stapel over alle nachten van een object, gemaakt na de nacht.
#[derive(Debug, Clone)]
pub struct ProjectResult {
    pub outcome: Outcome,
    pub jpg: Option<PathBuf>,
    pub tif: Option<PathBuf>,
    pub mail_jpg: Option<PathBuf>,
    /// Het doel in uren, als dat is ingesteld.
    pub goal_hours: Option<f64>,
}

/// Uitkomst voor één object.
#[derive(Debug, Clone)]
pub struct TargetResult {
    pub object: Option<String>,
    pub outcome: Outcome,
    /// Het afgewerkte beeld (volle resolutie).
    pub jpg: Option<PathBuf>,
    /// 16-bit TIFF van het afgewerkte beeld.
    pub tif: Option<PathBuf>,
    /// Kleinere JPG voor de mail (of dezelfde als `jpg`).
    pub mail_jpg: Option<PathBuf>,
    /// Stappen van de afwerking, voor het verslag.
    pub steps: Vec<String>,
    /// Alle nachten van dit object samen (alleen als er eerdere nachten zijn).
    pub project: Option<ProjectResult>,
}

#[derive(Debug, Clone)]
pub struct NightResult {
    pub folder: PathBuf,
    pub targets: Vec<TargetResult>,
    /// Objecten die niet lukten, met de reden.
    pub failed: Vec<(String, String)>,
    pub seconds: f64,
}

impl NightResult {
    /// De beelden voor de mail: per object dat van vannacht en, als het er is, dat van alle
    /// nachten samen.
    pub fn mail_images(&self) -> Vec<PathBuf> {
        let mut v = vec![];
        for t in &self.targets {
            v.extend(t.mail_jpg.clone());
            v.extend(t.project.as_ref().and_then(|p| p.mail_jpg.clone()));
        }
        v
    }
}

/// Wanneer de automatische nacht in de app start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// Zodra NINA de montering parkeert (einde van de sequence).
    Nina,
    /// Op een vaste tijd in de ochtend.
    Time,
    /// Allebei: na NINA, en anders op de vaste tijd als vangnet.
    Both,
}

/// Instellingen van de automatische nacht (sectie `nacht`).
#[derive(Debug, Clone, PartialEq)]
pub struct NightConfig {
    pub enabled: bool,
    /// Map waar NINA de opnames bewaart.
    pub folder: String,
    pub trigger: Trigger,
    /// "HH:MM"
    pub time: String,
    /// Naam van een werkstroom uit *Bewerken*; leeg = standaardafwerking.
    pub workflow: String,
    pub finish: bool,
    pub mail: bool,
    /// Na de nacht ook alle nachten van hetzelfde object samen stapelen (`projecten`).
    pub projects: bool,
}

impl NightConfig {
    pub fn from_settings(v: &serde_json::Value) -> Self {
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let b = |k: &str, d: bool| v[k].as_bool().unwrap_or(d);
        Self {
            enabled: b("aan", false),
            folder: s("map"),
            trigger: match s("start").as_str() {
                "tijd" => Trigger::Time,
                "nina" => Trigger::Nina,
                _ => Trigger::Both,
            },
            time: match s("tijd") {
                t if parse_hm(&t).is_some() => t,
                _ => "08:00".into(),
            },
            workflow: s("werkstroom"),
            finish: b("afwerken", true),
            mail: b("mailen", true),
            projects: b("projecten", true),
        }
    }

    /// De werkstroom die bij deze instellingen hoort; `None` = de standaard.
    /// `bewerken` is de sectie `bewerken` van de instellingen.
    pub fn workflow(&self, bewerken: &serde_json::Value) -> Option<Workflow> {
        if self.workflow.is_empty() {
            return None;
        }
        serde_json::from_value(bewerken["werkstromen"][&self.workflow].clone()).ok()
    }

    /// De hoofdmap voor projecten bij deze instellingen (`None` = uit of geen map).
    pub fn project_root(&self) -> Option<PathBuf> {
        (self.projects && !self.folder.is_empty()).then(|| PathBuf::from(&self.folder))
    }
}

/// "07:30" naar (uur, minuut).
pub fn parse_hm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some((h, m))
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn is_frame(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .is_some_and(|e| matches!(e.as_str(), "fits" | "fit" | "fts" | "cr2"))
}

/// Nieuwste wijzigingstijd van een opname in `dir` (tot drie mappen diep, zonder de
/// uitvoermap) en het aantal opnames.
pub fn newest_frame(dir: &Path) -> (Option<SystemTime>, usize) {
    fn walk(d: &Path, depth: usize, best: &mut Option<SystemTime>, n: &mut usize) {
        let Ok(rd) = std::fs::read_dir(d) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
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
                    walk(&p, depth + 1, best, n);
                }
            } else if is_frame(&p) {
                *n += 1;
                if let Some(t) = mtime(&p) {
                    if best.is_none_or(|b| t > b) {
                        *best = Some(t);
                    }
                }
            }
        }
    }
    let (mut best, mut n) = (None, 0);
    walk(dir, 0, &mut best, &mut n);
    (best, n)
}

/// De map van de laatste nacht onder `root`: de submap met de nieuwste opnames, of `root`
/// zelf als de opnames daar direct (of in mappen als LIGHT/DARK) staan.
pub fn pick_folder(root: &Path) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let kind_dir = |name: &str| {
        let n = name.to_lowercase();
        ["light", "dark", "flat", "bias", "offset", "snapshot"]
            .iter()
            .any(|k| n.starts_with(k))
    };
    let direct = std::fs::read_dir(root)
        .ok()?
        .flatten()
        .any(|e| is_frame(&e.path()));
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let mut subdirs = 0;
    for e in std::fs::read_dir(root).ok()?.flatten() {
        let p = e.path();
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if !p.is_dir() || name.eq_ignore_ascii_case(OUT_DIR) || name.starts_with('.') {
            continue;
        }
        if kind_dir(&name) {
            // LIGHT/DARK/... direct onder de map: dan is de map zelf de nacht
            return Some(root.to_path_buf());
        }
        let (t, n) = newest_frame(&p);
        if n == 0 {
            continue;
        }
        subdirs += 1;
        if let Some(t) = t {
            if best.as_ref().is_none_or(|b| t > b.0) {
                best = Some((t, p));
            }
        }
    }
    if direct || subdirs == 0 {
        return (direct || newest_frame(root).1 > 0).then(|| root.to_path_buf());
    }
    best.map(|b| b.1)
}

/// Is deze nacht al verwerkt (merkbestand nieuwer dan de nieuwste opname)?
pub fn already_done(dir: &Path) -> bool {
    let Some(m) = mtime(&dir.join(OUT_DIR).join(MARKER)) else {
        return false;
    };
    match newest_frame(dir).0 {
        Some(t) => m >= t,
        None => true,
    }
}

/// 8-bit JPG schrijven; `max_side` verkleint eerst.
pub fn write_jpeg(
    img: &Image,
    path: &Path,
    quality: u8,
    max_side: Option<u32>,
) -> Result<(), String> {
    let rgb = image::RgbImage::from_raw(img.width as u32, img.height as u32, img.to_rgb8())
        .ok_or("beeld klopt niet")?;
    let rgb = match max_side {
        Some(m) if rgb.width().max(rgb.height()) > m => image::DynamicImage::ImageRgb8(rgb)
            .resize(m, m, image::imageops::FilterType::Lanczos3)
            .to_rgb8(),
        _ => rgb,
    };
    let f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(f);
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut w, quality);
    // met het sRGB-profiel, zodat telefoon en browser de kleuren goed tonen
    let _ = image::ImageEncoder::set_icc_profile(&mut enc, crate::icc::srgb_profile());
    enc.encode_image(&rgb).map_err(|e| e.to_string())
}

/// 16-bit TIFF (RGB; mono wordt grijs herhaald).
pub fn write_tiff16(img: &Image, path: &Path) -> Result<(), String> {
    let n = img.plane_len();
    let mut buf: Vec<u16> = Vec::with_capacity(n * 3);
    for i in 0..n {
        for c in 0..3 {
            let ch = if img.channels >= 3 { c } else { 0 };
            let v = img.data[ch * n + i];
            let v = if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            };
            buf.push((v * 65535.0 + 0.5) as u16);
        }
    }
    let b = image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(
        img.width as u32,
        img.height as u32,
        buf,
    )
    .ok_or("beeld klopt niet")?;
    b.save_with_format(path, image::ImageFormat::Tiff)
        .map_err(|e| e.to_string())
}

fn date_tag() -> String {
    // datum van het begin van de nacht: 12 uur terug, zoals NINA met $$DATEMINUS12$$
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64
        - 12 * 3600;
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

/// Een gestapeld (lineair) beeld afwerken en opslaan naast de stapel.
pub fn finish(
    stack: &Path,
    wf: &Workflow,
    name: &str,
    mut progress: impl FnMut(&str),
) -> Result<(PathBuf, PathBuf, PathBuf, Vec<String>), String> {
    let (img, _) = fits::read(stack).map_err(|e| e.to_string())?;
    let mut steps = vec![];
    let (mut out, end) = wf.run(&img, |i, n, t| {
        let s = t.summary();
        progress(&tr!(
            "Afwerken {a}/{n}: {s}",
            a = i + 1,
            n = n,
            s = s.clone()
        ));
        steps.push(s);
    })?;
    if end.linear {
        // werkstroom zonder stretch: dan toch een bekijkbaar beeld
        stretch::auto_stretch(&mut out, false, 0.2);
        steps.push(tr!("automatische stretch (de werkstroom had er geen)").into());
    }
    out.clamp01();
    let dir = stack.parent().unwrap_or(Path::new("."));
    let jpg = dir.join(format!("{name}.jpg"));
    let tif = dir.join(format!("{name}.tif"));
    write_jpeg(&out, &jpg, 92, None)?;
    write_tiff16(&out, &tif)?;
    let mail = if std::fs::metadata(&jpg).map(|m| m.len()).unwrap_or(0) > MAIL_LIMIT {
        let p = dir.join(format!("{name}_mail.jpg"));
        write_jpeg(&out, &p, 88, Some(3000))?;
        p
    } else {
        jpg.clone()
    };
    Ok((jpg, tif, mail, steps))
}

/// Slot zodat de app en de Taakplanner niet tegelijk dezelfde nacht verwerken. Een slot ouder
/// dan zes uur telt niet meer (bv. na een stroomstoring).
struct Lock(PathBuf);

impl Lock {
    fn take(dir: &Path) -> Result<Self, String> {
        let out = dir.join(OUT_DIR);
        std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        let p = out.join("bezig.lock");
        if let Some(t) = mtime(&p) {
            let age = SystemTime::now().duration_since(t).unwrap_or_default();
            if age.as_secs() < 6 * 3600 {
                return Err(
                    tr!("Deze nacht wordt al verwerkt (door de app of de Taakplanner).").into(),
                );
            }
            let _ = std::fs::remove_file(&p);
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p)
            .map_err(|_| {
                tr!("Deze nacht wordt al verwerkt (door de app of de Taakplanner).").to_string()
            })?;
        Ok(Self(p))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Verwerk de nacht in `dir`: elk object apart stapelen en afwerken.
pub fn run(
    dir: &Path,
    lib: &mut Library,
    o: &NightOptions,
    mut progress: impl FnMut(&str),
) -> Result<NightResult, String> {
    let t0 = std::time::Instant::now();
    if !o.force && already_done(dir) {
        return Err(tr!("Deze nacht is al verwerkt (zie de map nightgazer). Kies 'Opnieuw' om hem toch te draaien.").into());
    }
    let _lock = Lock::take(dir)?;
    progress(&tr!("Nacht: {a}", a = dir.display().to_string()));
    let frames = session::scan(dir);
    let objects = session::objects(&frames);
    if objects.is_empty() {
        return Err(tr!("Geen lights gevonden in deze map.").into());
    }
    let mut targets = vec![];
    let mut failed = vec![];
    for (object, count) in &objects {
        let label = object.clone().unwrap_or_else(|| tr!("zonder naam").into());
        if *count < 2 {
            failed.push((label, tr!("maar één light").into()));
            continue;
        }
        progress(&tr!("— {a}: {n} lights", a = label.clone(), n = count));
        let fr = session::only_object(&frames, object.as_deref());
        let plan = session::plan(dir, &fr, lib);
        for w in &plan.warnings {
            progress(&format!("⚠ {w}"));
        }
        let outcome = match session::run_with(&plan, lib, &o.stack, o.cancel.clone(), &mut progress)
        {
            Ok(oc) => oc,
            Err(e) if crate::stack::is_cancelled(&e) => {
                failed.push((label, e.to_string()));
                break;
            }
            Err(e) => {
                progress(&tr!("✗ {a}: {e}", a = label.clone(), e = e.to_string()));
                failed.push((label, e.to_string()));
                continue;
            }
        };
        let mut t = TargetResult {
            object: object.clone(),
            outcome,
            jpg: None,
            tif: None,
            mail_jpg: None,
            steps: vec![],
            project: None,
        };
        if o.finish {
            let wf = o
                .workflow
                .clone()
                .unwrap_or_else(|| Workflow::standard(t.outcome.hdr));
            let name = format!(
                "{}_{}",
                session::safe_name(object.as_deref().unwrap_or("nacht")),
                date_tag()
            );
            match finish(&t.outcome.stack, &wf, &name, &mut progress) {
                Ok((jpg, tif, mail, steps)) => {
                    progress(&tr!(
                        "Af: {a}",
                        a = jpg.file_name().unwrap_or_default().to_string_lossy()
                    ));
                    t.jpg = Some(jpg);
                    t.tif = Some(tif);
                    t.mail_jpg = Some(mail);
                    t.steps = steps;
                }
                Err(e) => {
                    progress(&tr!("✗ Afwerken mislukt: {e}", e = e.clone()));
                    failed.push((label, tr!("afwerken: {e}", e = e)));
                }
            }
        }
        if let (Some(root), Some(name)) = (o.project_root.as_deref(), object.as_deref()) {
            t.project = run_project(root, dir, name, lib, o, &mut progress);
        }
        targets.push(t);
    }
    if targets.is_empty() {
        let why: Vec<String> = failed.iter().map(|f| format!("{}: {}", f.0, f.1)).collect();
        return Err(tr!("Niets gestapeld. {a}", a = why.join("; ")));
    }
    let res = NightResult {
        folder: dir.to_path_buf(),
        targets,
        failed,
        seconds: t0.elapsed().as_secs_f64(),
    };
    let marker = serde_json::json!({
        "versie": 1,
        "objecten": res.targets.iter().map(|t| t.object.clone()).collect::<Vec<_>>(),
        "beelden": res.targets.iter().filter_map(|t| t.jpg.as_ref().map(|p| p.display().to_string())).collect::<Vec<_>>(),
        "seconden": res.seconds.round(),
    });
    let _ = std::fs::create_dir_all(dir.join(OUT_DIR));
    let _ = std::fs::write(
        dir.join(OUT_DIR).join(MARKER),
        serde_json::to_string_pretty(&marker).unwrap_or_default(),
    );
    Ok(res)
}

/// Alle nachten van `object` samen stapelen, als deze nacht één van meerdere nachtmappen
/// direct onder de hoofdmap `root` is en het object in minstens twee daarvan staat. Mislukt het, dan
/// blijft het resultaat van de nacht gewoon staan (met een regel in het logboek).
fn run_project(
    root: &Path,
    dir: &Path,
    object: &str,
    lib: &mut Library,
    o: &NightOptions,
    mut progress: impl FnMut(&str),
) -> Option<ProjectResult> {
    use crate::project;
    if dir.parent() != Some(root) || !project::night_dirs(root).iter().any(|d| d == dir) {
        return None;
    }
    let p = project::find(root, object)?;
    let state = project::load_states(root)
        .get(&p.key)
        .cloned()
        .unwrap_or_default();
    if p.active(&state).count() < 2 {
        return None;
    }
    progress(&tr!(
        "— {a}: alle nachten samen ({n} nachten, {h} opgenomen)",
        a = p.object.clone(),
        n = p.active(&state).count(),
        h = hm(p.active(&state).map(|n| n.seconds).sum())
    ));
    let outcome = match project::run(root, &p, lib, &o.stack, o.cancel.clone(), &mut progress) {
        Ok(oc) => oc,
        Err(e) => {
            progress(&tr!(
                "⚠ Alle nachten samen stapelen mislukt: {e}",
                e = e.to_string()
            ));
            return None;
        }
    };
    let mut r = ProjectResult {
        outcome,
        jpg: None,
        tif: None,
        mail_jpg: None,
        goal_hours: state.goal_hours,
    };
    if o.finish {
        let wf = o
            .workflow
            .clone()
            .unwrap_or_else(|| Workflow::standard(r.outcome.hdr));
        let name = format!("{}_project_{}", session::safe_name(object), date_tag());
        match finish(&r.outcome.stack, &wf, &name, &mut progress) {
            Ok((jpg, tif, mail, _)) => {
                progress(&tr!(
                    "Af: {a}",
                    a = jpg.file_name().unwrap_or_default().to_string_lossy()
                ));
                r.jpg = Some(jpg);
                r.tif = Some(tif);
                r.mail_jpg = Some(mail);
            }
            Err(e) => progress(&tr!("✗ Afwerken mislukt: {e}", e = e)),
        }
    }
    Some(r)
}

fn hm(secs: f64) -> String {
    if secs < 60.0 {
        return format!("{:.0} s", secs);
    }
    let m = (secs / 60.0).round() as i64;
    if m >= 60 {
        format!("{}u{:02}", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

/// Onderwerp en tekst voor de mail.
pub fn summary(r: &NightResult) -> (String, String) {
    let names: Vec<String> = r
        .targets
        .iter()
        .map(|t| {
            t.object
                .clone()
                .unwrap_or_else(|| tr!("zonder naam").into())
        })
        .collect();
    let subject = tr!("Nightgazer: {a}", a = names.join(", "));
    let mut b = String::new();
    b.push_str(tr!(
        "Goedemorgen! De opnames van vannacht zijn verwerkt.\n\n"
    ));
    for t in &r.targets {
        let o = &t.outcome;
        b.push_str(&format!(
            "{}\n",
            t.object
                .clone()
                .unwrap_or_else(|| tr!("zonder naam").into())
        ));
        b.push_str(&tr!(
            "  {u} van {n} subs gebruikt, totaal {h} belichting\n",
            u = o.used,
            n = o.total,
            h = hm(o.integration)
        ));
        let fw: Vec<f32> = o
            .subs
            .iter()
            .filter(|s| s.skipped.is_none())
            .map(|s| s.fwhm)
            .collect();
        if !fw.is_empty() {
            b.push_str(&tr!(
                "  FWHM mediaan {a} px\n",
                a = format!("{:.2}", crate::stats::median(&fw))
            ));
        }
        if o.hdr {
            b.push_str(tr!("  HDR: korte en lange belichtingen samengevoegd\n"));
        }
        for x in o.extras() {
            b.push_str(&format!("  {x}\n"));
        }
        let skipped = o.subs.iter().filter(|s| s.skipped.is_some()).count();
        if skipped > 0 {
            b.push_str(&tr!(
                "  {a} subs overgeslagen (onscherp of niet uit te lijnen)\n",
                a = skipped
            ));
        }
        if !t.steps.is_empty() {
            b.push_str(&tr!("  Afwerking: {a}\n", a = t.steps.join(" → ")));
        }
        if let Some(p) = &t.jpg {
            b.push_str(&tr!("  Beeld: {a}\n", a = p.display().to_string()));
        }
        if let Some(p) = &t.tif {
            b.push_str(&tr!(
                "  Voor verder bewerken: {a}\n",
                a = p.display().to_string()
            ));
        }
        if let Some(p) = &t.project {
            let po = &p.outcome;
            b.push_str(&tr!(
                "  Alle nachten samen: {k} nachten, {u} van {n} subs, {h} belichting\n",
                k = po.nights.len(),
                u = po.used,
                n = po.total,
                h = hm(po.integration)
            ));
            if let Some(g) = p.goal_hours.filter(|g| *g > 0.0) {
                b.push_str(&tr!(
                    "  Doel: {a} van {b} uur ({c}%)\n",
                    a = format!("{:.1}", po.integration / 3600.0),
                    b = format!("{g:.1}"),
                    c = format!("{:.0}", (po.integration / 3600.0 / g * 100.0).min(999.0))
                ));
            }
            for nt in &po.nights {
                b.push_str(&tr!(
                    "    {a}: {u} van {n} subs, {h}\n",
                    a = nt.name.clone(),
                    u = nt.used,
                    n = nt.total,
                    h = hm(nt.integration)
                ));
            }
            if let Some(j) = &p.jpg {
                b.push_str(&tr!(
                    "  Beeld van alle nachten: {a}\n",
                    a = j.display().to_string()
                ));
            }
        }
        b.push('\n');
    }
    for (name, why) in &r.failed {
        b.push_str(&tr!(
            "Niet gelukt: {a} ({b})\n",
            a = name.clone(),
            b = why.clone()
        ));
    }
    b.push_str(&tr!("\nVerwerkt in {a}.\n", a = hm(r.seconds)));
    (subject.to_string(), b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_newest_night_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let old = root.join("2026-12-10").join("M31").join("LIGHT");
        let new = root.join("2026-12-17").join("M42").join("LIGHT");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("a.fits"), "x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(new.join("b.fits"), "x").unwrap();
        assert_eq!(pick_folder(root).unwrap(), root.join("2026-12-17"));
        // map met LIGHT/DARK direct eronder is zelf de nacht
        let n = root.join("2026-12-17");
        std::fs::create_dir_all(n.join("DARK")).unwrap();
        assert_eq!(pick_folder(&n).unwrap(), n);
        assert!(pick_folder(&root.join("bestaat-niet")).is_none());
        let empty = tempfile::tempdir().unwrap();
        assert!(pick_folder(empty.path()).is_none());
    }

    #[test]
    fn marker_blocks_second_run() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::write(d.join("a.fits"), "x").unwrap();
        assert!(!already_done(d));
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::create_dir_all(d.join(OUT_DIR)).unwrap();
        std::fs::write(d.join(OUT_DIR).join(MARKER), "{}").unwrap();
        assert!(already_done(d));
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.join("b.fits"), "x").unwrap();
        assert!(!already_done(d), "nieuwe opname na het merk");
    }

    #[test]
    fn whole_night_two_objects() {
        use crate::session::tests::write_frame;
        let tmp = tempfile::tempdir().unwrap();
        let night = tmp.path().join("2026-12-17");
        std::fs::create_dir_all(&night).unwrap();
        for i in 0..3 {
            write_frame(&night, &format!("a{i}.fits"), "LIGHT", 120.0, 0.1, true);
            write_frame(&night, &format!("d{i}.fits"), "DARK", 120.0, 0.05, false);
        }
        // tweede object met dezelfde belichting: apart, niet door elkaar
        for i in 0..3 {
            crate::session::tests::write_frame_object(&night, &format!("b{i}.fits"), "M31");
        }
        let mut lib = Library::open(tmp.path().join("bib"));
        let o = NightOptions {
            finish: true,
            ..Default::default()
        };
        let r = run(&night, &mut lib, &o, |_| {}).unwrap();
        assert_eq!(r.targets.len(), 2, "{:?}", r.failed);
        for t in &r.targets {
            assert!(t.jpg.as_ref().unwrap().exists());
            assert!(t.tif.as_ref().unwrap().exists());
            assert!(!t.steps.is_empty());
        }
        let (subject, body) = summary(&r);
        assert!(subject.contains("M42") && subject.contains("M31"));
        assert!(body.contains("subs gebruikt"));
        assert!(already_done(&night));
        assert!(run(&night, &mut lib, &o, |_| {}).is_err());
        assert!(!night.join(OUT_DIR).join("bezig.lock").exists());
        // een vers slot houdt een tweede verwerking tegen
        std::fs::write(night.join(OUT_DIR).join("bezig.lock"), "").unwrap();
        let force = NightOptions {
            force: true,
            ..o.clone()
        };
        assert!(run(&night, &mut lib, &force, |_| {}).is_err());
    }

    #[test]
    fn second_night_also_stacks_the_project() {
        use crate::session::tests::write_frame;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("opnames");
        let (n1, n2) = (root.join("2026-12-17"), root.join("2026-12-19"));
        for (d, tag) in [(&n1, "a"), (&n2, "b")] {
            std::fs::create_dir_all(d).unwrap();
            for i in 0..3 {
                write_frame(d, &format!("{tag}{i}.fits"), "LIGHT", 120.0, 0.1, true);
            }
        }
        let mut lib = Library::open(tmp.path().join("bib"));
        let o = NightOptions {
            finish: true,
            project_root: Some(root.clone()),
            ..Default::default()
        };
        let mut log = vec![];
        let r = run(&n2, &mut lib, &o, |m| log.push(m.to_string())).unwrap();
        let t = &r.targets[0];
        assert_eq!(t.outcome.total, 3);
        let p = t.project.as_ref().expect("project gestapeld");
        assert_eq!(p.outcome.total, 6, "{log:?}");
        assert_eq!(p.outcome.nights.len(), 2);
        assert!(p.jpg.as_ref().unwrap().exists());
        assert_eq!(r.mail_images().len(), 2);
        let (_, body) = summary(&r);
        assert!(body.contains("Alle nachten samen: 2 nachten"), "{body}");
        // een losse map buiten de hoofdmap doet geen project
        let o2 = NightOptions {
            force: true,
            project_root: Some(tmp.path().join("elders")),
            ..o.clone()
        };
        let r2 = run(&n2, &mut lib, &o2, |_| {}).unwrap();
        assert!(r2.targets[0].project.is_none());
    }

    #[test]
    fn config_from_settings() {
        let v = serde_json::json!({"aan": true, "map": "D:/NINA", "start": "tijd", "tijd": "7:45",
                                   "werkstroom": "mijn", "mailen": false});
        let c = NightConfig::from_settings(&v);
        assert!(c.enabled && c.finish && !c.mail);
        assert_eq!(c.trigger, Trigger::Time);
        assert_eq!(c.time, "7:45");
        let b = serde_json::json!({"werkstromen": {"mijn": Workflow::standard(false)}});
        assert!(c.workflow(&b).is_some());
        let d = NightConfig::from_settings(&serde_json::json!({"tijd": "25:00"}));
        assert_eq!(d.time, "08:00");
        assert_eq!(d.trigger, Trigger::Both);
        assert!(d.workflow(&b).is_none());
        assert_eq!(parse_hm("07:30"), Some((7, 30)));
        assert_eq!(parse_hm("x"), None);
    }

    #[test]
    fn standard_workflow_has_a_stretch() {
        for h in [false, true] {
            let wf = Workflow::standard(h);
            assert!(wf
                .stappen
                .iter()
                .any(|t| matches!(t.step, crate::workflow::Step::Stretch(_))));
        }
    }
}
