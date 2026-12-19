//! Opnames bewaren en meten: een [`Frame`] van de camera als 16-bit FITS met een header die de
//! rest van Nightgazer (sorteren, kalibreren, stapelen, kleurkalibratie) begrijpt, plus snelle
//! statistiek (ADU, verzadiging, sterren, FWHM en HFR) voor de interface en de CLI.
//!
//! De header volgt de sleutels die NINA schrijft (IMAGETYP, EXPTIME, DATE-OBS, GAIN of
//! ISOSPEED, OBJECT, RA/DEC, OBJCTRA/OBJCTDEC, FOCALLEN, XPIXSZ, BAYERPAT, PIERSIDE, FOCUSPOS,
//! FILTER, SITELAT/SITELONG …), zodat `session`, `calibrate` en `pcc` zonder aanpassing werken.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local, Utc};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::debayer::{self, Bayer};
use nachtwacht_imaging::fits::{self, Header};
use nachtwacht_imaging::{stars, Image};

use crate::manager::HubSnapshot;
use crate::{Frame, GainMode, PierSide, SensorType};

/// Alles naast het beeld zelf dat in de header komt. Vul het op het moment van de opname
/// ([`CaptureInfo::from_snapshot`] plus [`CaptureInfo::with_settings`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CaptureInfo {
    /// Naam van het doel (OBJECT).
    pub object: Option<String>,
    /// Waar de montering heen wijst, J2000 (uren, graden).
    pub ra_dec_j2000: Option<(f64, f64)>,
    /// Hoogte en azimut van de montering (graden).
    pub alt_az: Option<(f64, f64)>,
    pub pier_side: Option<PierSide>,
    pub focuser_position: Option<i32>,
    pub focuser_temp_c: Option<f64>,
    pub filter: Option<String>,
    /// Namen van de versterkingen als de camera een keuzelijst heeft ("ISO 800").
    pub gain_names: Vec<String>,
    pub telescope: Option<String>,
    pub focal_length_mm: Option<f64>,
    pub aperture_mm: Option<f64>,
    /// Breedte, lengte (graden) en hoogte (m) van de waarnemer.
    pub site: Option<(f64, f64, f64)>,
}

impl CaptureInfo {
    /// Montering, focuser, filter en versterkingsnamen uit de toestand van de hub.
    pub fn from_snapshot(snap: &HubSnapshot) -> Self {
        let mut i = Self {
            ra_dec_j2000: snap.mount_j2000,
            ..Self::default()
        };
        if let Some(st) = snap.mount.as_ref().and_then(|m| m.status.as_ref()) {
            i.alt_az = st.alt_deg.zip(st.az_deg);
            i.pier_side = (st.pier_side != PierSide::Unknown).then_some(st.pier_side);
        }
        if let Some(st) = snap.focuser.as_ref().and_then(|f| f.status.as_ref()) {
            i.focuser_position = Some(st.position);
            i.focuser_temp_c = st.temperature_c;
        }
        if let Some(st) = snap.filter_wheel.as_ref().and_then(|f| f.status.as_ref()) {
            i.filter = st.position.and_then(|p| st.names.get(p).cloned());
        }
        if let Some(GainMode::List(names)) = snap
            .camera
            .as_ref()
            .and_then(|c| c.caps.as_ref())
            .map(|c| &c.gain)
        {
            i.gain_names = names.clone();
        }
        i
    }

    /// Telescoop, brandpuntsafstand en plaats uit de instellingen.
    pub fn with_settings(mut self, s: &nachtwacht_core::settings::Settings) -> Self {
        let o = s.optics();
        let eq = s.equipment();
        let l = s.location();
        self.telescope = Some(eq.telescope).filter(|t| !t.trim().is_empty());
        self.focal_length_mm = Some(o.focal_length_mm).filter(|f| *f > 0.0);
        self.aperture_mm = Some(o.aperture_mm).filter(|a| *a > 0.0);
        self.site = Some((l.lat, l.lon, l.elevation));
        self
    }

    /// Naam van de versterking van dit beeld ("ISO 800"), als de camera een keuzelijst heeft.
    pub fn gain_label(&self, f: &Frame) -> Option<String> {
        f.gain
            .and_then(|g| usize::try_from(g).ok())
            .and_then(|g| self.gain_names.get(g).cloned())
    }
}

/// Het getal in een naam als "ISO 800".
fn number_in(label: &str) -> Option<i64> {
    let digits: String = label
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// "05 35 17.3"
fn sexa(v: f64, sign: bool) -> String {
    let neg = v < 0.0;
    let t = (v.abs() * 36_000.0).round() as i64; // tienden van seconden
    let (a, m, s) = (t / 36_000, t / 600 % 60, t % 600);
    let lead = match (sign, neg) {
        (true, true) => "-",
        (true, false) => "+",
        (false, _) => "",
    };
    format!("{lead}{a:02} {m:02} {:02}.{}", s / 10, s % 10)
}

/// IMAGETYP voor dit beeld.
pub fn image_type(f: &Frame) -> &'static str {
    if f.light {
        "LIGHT"
    } else if f.exposure_s <= 0.001 {
        "BIAS"
    } else {
        "DARK"
    }
}

/// De FITS-header voor dit beeld.
pub fn header(f: &Frame, info: &CaptureInfo) -> Header {
    let mut h = Header::default();
    let mut set = |k: &str, v: String| h.set(k, v);
    let num = |v: f64| {
        let s = format!("{v}");
        if s.contains('.') || s.contains('e') {
            s
        } else {
            format!("{s}.0")
        }
    };
    set("IMAGETYP", image_type(f).into());
    set("EXPTIME", num(f.exposure_s));
    set("EXPOSURE", num(f.exposure_s));
    set(
        "DATE-OBS",
        f.start.format("%Y-%m-%dT%H:%M:%S%.3f").to_string(),
    );
    set(
        "DATE-LOC",
        f.start
            .with_timezone(&Local)
            .format("%Y-%m-%dT%H:%M:%S%.3f")
            .to_string(),
    );
    set("XBINNING", f.bin.to_string());
    set("YBINNING", f.bin.to_string());
    if f.pixel_um.0 > 0.0 {
        set("XPIXSZ", num(f.pixel_um.0 * f.bin as f64));
        set("YPIXSZ", num(f.pixel_um.1 * f.bin as f64));
    }
    if !f.camera_name.is_empty() {
        set("INSTRUME", f.camera_name.clone());
    }
    if f.sensor == SensorType::Rggb && f.channels == 1 {
        set("BAYERPAT", "RGGB".into());
        set("XBAYROFF", f.bayer_offset.0.to_string());
        set("YBAYROFF", f.bayer_offset.1.to_string());
    }
    set("ROWORDER", "TOP-DOWN".into());
    match (info.gain_label(f), f.gain) {
        (Some(label), _) => match number_in(&label) {
            Some(iso) if label.to_ascii_uppercase().contains("ISO") => {
                set("ISOSPEED", iso.to_string())
            }
            Some(g) => set("GAIN", g.to_string()),
            None => set("GAIN", f.gain.unwrap_or_default().to_string()),
        },
        (None, Some(g)) => set("GAIN", g.to_string()),
        (None, None) => {}
    }
    if let Some(o) = f.offset {
        set("OFFSET", o.to_string());
    }
    if let Some(t) = f.temperature_c {
        set("CCD-TEMP", num((t * 10.0).round() / 10.0));
    }
    if let Some(o) = info.object.as_ref().filter(|o| !o.trim().is_empty()) {
        set("OBJECT", o.trim().to_string());
    }
    if let Some((ra_h, dec)) = info.ra_dec_j2000 {
        set("RA", num((ra_h * 15.0 * 1e6).round() / 1e6));
        set("DEC", num((dec * 1e6).round() / 1e6));
        set("OBJCTRA", sexa(ra_h, false));
        set("OBJCTDEC", sexa(dec, true));
        set("EQUINOX", "2000.0".into());
    }
    if let Some((alt, az)) = info.alt_az {
        set("CENTALT", num((alt * 1e4).round() / 1e4));
        set("CENTAZ", num((az * 1e4).round() / 1e4));
    }
    match info.pier_side {
        Some(PierSide::East) => set("PIERSIDE", "EAST".into()),
        Some(PierSide::West) => set("PIERSIDE", "WEST".into()),
        _ => {}
    }
    if let Some(p) = info.focuser_position {
        set("FOCUSPOS", p.to_string());
    }
    if let Some(t) = info.focuser_temp_c {
        set("FOCTEMP", num((t * 10.0).round() / 10.0));
    }
    if let Some(fl) = &info.filter {
        set("FILTER", fl.clone());
    }
    if let Some(t) = &info.telescope {
        set("TELESCOP", t.clone());
    }
    if let Some(fl) = info.focal_length_mm {
        set("FOCALLEN", num(fl));
        if let Some(a) = info.aperture_mm {
            set("APTDIA", num(a));
            set("FOCRATIO", num((fl / a * 100.0).round() / 100.0));
        }
    }
    if let Some((lat, lon, el)) = info.site {
        set("SITELAT", num(lat));
        set("SITELONG", num(lon));
        set("SITEELEV", num(el));
    }
    set(
        "SWCREATE",
        format!("Nightgazer {}", nachtwacht_core::VERSION),
    );
    h
}

/// Alleen letters, cijfers, `-` en `_` (veilig op Windows en Linux).
fn safe_name(s: &str) -> String {
    let out: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "test".into()
    } else {
        out
    }
}

/// `<doel of "test">_<jjjj-mm-dd>_<uu-mm-ss>_<belichting>s_<ISO|gain>.fits` (lokale tijd).
/// Een dark of bias heet `dark_…` / `bias_…`.
pub fn file_name(f: &Frame, info: &CaptureInfo) -> String {
    let obj = match image_type(f) {
        "LIGHT" => safe_name(info.object.as_deref().unwrap_or("test")),
        t => t.to_ascii_lowercase(),
    };
    let when = f.start.with_timezone(&Local).format("%Y-%m-%d_%H-%M-%S");
    let exp = if (f.exposure_s - f.exposure_s.round()).abs() < 1e-9 {
        format!("{:.0}", f.exposure_s)
    } else {
        let s = format!("{:.3}", f.exposure_s);
        s.trim_end_matches('0').to_string()
    };
    let gain = match (info.gain_label(f), f.gain) {
        (Some(l), _) => format!("_{}", l.replace(' ', "")),
        (None, Some(g)) => format!("_gain{g}"),
        (None, None) => String::new(),
    };
    format!("{obj}_{when}_{exp}s{gain}.fits")
}

/// Een pad in `dir` dat nog niet bestaat: `naam.fits`, anders `naam_2.fits`, `naam_3.fits` …
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let stem = name.strip_suffix(".fits").unwrap_or(name);
    (2..)
        .map(|n| dir.join(format!("{stem}_{n}.fits")))
        .find(|p| !p.exists())
        .expect("vrije naam")
}

/// Schrijf het beeld als 16-bit FITS naar precies dit pad.
pub fn write(path: &Path, f: &Frame, info: &CaptureInfo) -> Result<(), String> {
    let n = f.width as usize * f.height as usize * f.channels.max(1) as usize;
    if f.data.len() != n {
        return Err(tr!("Het beeld is onvolledig").to_string());
    }
    fits::write_u16(
        path,
        (
            f.width as usize,
            f.height as usize,
            f.channels.max(1) as usize,
        ),
        &f.data,
        Some(&header(f, info)),
    )
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// Bewaar het beeld in `dir` onder een nieuwe naam (nooit overschrijven). Geeft het pad.
pub fn save(f: &Frame, info: &CaptureInfo, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = unique_path(dir, &file_name(f, info));
    write(&path, f, info)?;
    Ok(path)
}

// ───────────────────────────── Originele camerabestanden ─────────────────────────────

/// Wat er bewaard wordt van een opname die ook het originele camerabestand heeft
/// ([`Frame::raw_file`], bij een Canon het CR2). Een opname zonder origineel wordt altijd als
/// FITS bewaard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaveFormat {
    /// Alleen het originele bestand (de stapelaar leest CR2 rechtstreeks).
    #[default]
    Raw,
    /// Alleen een 16-bit FITS met de volledige header (doel, RA/Dec, focus, filter …).
    Fits,
    /// Allebei, met dezelfde naam.
    Both,
}

impl SaveFormat {
    pub const ALL: [SaveFormat; 3] = [SaveFormat::Raw, SaveFormat::Fits, SaveFormat::Both];

    /// Sleutel in `settings.json` en op de opdrachtregel: `cr2`, `fits` of `beide`.
    pub fn key(self) -> &'static str {
        match self {
            SaveFormat::Raw => "cr2",
            SaveFormat::Fits => "fits",
            SaveFormat::Both => "beide",
        }
    }

    /// Terug uit [`SaveFormat::key`] (ook `raw` en `both`).
    pub fn from_key(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cr2" | "raw" | "origineel" => Some(SaveFormat::Raw),
            "fits" | "fit" => Some(SaveFormat::Fits),
            "beide" | "both" | "cr2+fits" => Some(SaveFormat::Both),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SaveFormat::Raw => tr!("Alleen CR2 (origineel)"),
            SaveFormat::Fits => tr!("Alleen FITS (16-bit)"),
            SaveFormat::Both => tr!("CR2 en FITS"),
        }
    }

    fn raw(self) -> bool {
        self != SaveFormat::Fits
    }

    fn fits(self) -> bool {
        self != SaveFormat::Raw
    }
}

/// Extensie van het originele bestand, klein en zonder punt ("cr2").
fn raw_extension(f: &Frame) -> Option<String> {
    let raw = f.raw_file.as_ref()?;
    let e: String = raw
        .extension
        .trim()
        .trim_start_matches('.')
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    Some(if e.is_empty() { "raw".into() } else { e })
}

/// Naam voor het originele camerabestand: dezelfde als [`file_name`], met de extensie van het
/// origineel (`M42_2026-01-15_23-00-00_120s_ISO800.cr2`). `None` als er geen origineel is.
pub fn raw_file_name(f: &Frame, info: &CaptureInfo) -> Option<String> {
    let ext = raw_extension(f)?;
    let base = file_name(f, info);
    let stem = base.strip_suffix(".fits").unwrap_or(&base);
    Some(format!("{stem}.{ext}"))
}

/// Schrijf het originele camerabestand ongewijzigd naar precies dit pad (nooit overschrijven).
pub fn write_raw(path: &Path, f: &Frame) -> Result<(), String> {
    let raw = f
        .raw_file
        .as_ref()
        .ok_or_else(|| tr!("Deze opname heeft geen origineel camerabestand").to_string())?;
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(&raw.bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Een naam (zonder extensie) in `dir` waarvoor geen van de bestanden `naam.ext` bestaat:
/// `stam`, anders `stam_2`, `stam_3` …
pub fn unique_stem(dir: &Path, stem: &str, exts: &[&str]) -> String {
    let free = |s: &str| exts.iter().all(|e| !dir.join(format!("{s}.{e}")).exists());
    if free(stem) {
        return stem.to_string();
    }
    (2..)
        .map(|n| format!("{stem}_{n}"))
        .find(|s| free(s))
        .expect("vrije naam")
}

/// Bewaar het beeld in `dir` zoals gekozen, onder een nieuwe naam (nooit overschrijven).
/// Zonder origineel camerabestand altijd als FITS. Bij [`SaveFormat::Both`] krijgen origineel
/// en FITS dezelfde naam. Geeft de paden, het origineel eerst.
pub fn save_as(
    f: &Frame,
    info: &CaptureInfo,
    dir: &Path,
    fmt: SaveFormat,
) -> Result<Vec<PathBuf>, String> {
    let Some(ext) = raw_extension(f) else {
        return save(f, info, dir).map(|p| vec![p]);
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let base = file_name(f, info);
    let stem = base.strip_suffix(".fits").unwrap_or(&base);
    let mut exts = Vec::new();
    if fmt.raw() {
        exts.push(ext.as_str());
    }
    if fmt.fits() {
        exts.push("fits");
    }
    let stem = unique_stem(dir, stem, &exts);
    let mut out = Vec::new();
    if fmt.raw() {
        let p = dir.join(format!("{stem}.{ext}"));
        write_raw(&p, f)?;
        out.push(p);
    }
    if fmt.fits() {
        let p = dir.join(format!("{stem}.fits"));
        write(&p, f, info)?;
        out.push(p);
    }
    Ok(out)
}

// ───────────────────────────── Beeld en statistiek ─────────────────────────────

/// Het beeld als [`Image`] (waarden / 65535, zoals [`fits::read`] een 16-bit FITS geeft).
pub fn to_image(f: &Frame) -> Image {
    let c = f.channels.max(1) as usize;
    let mut img = Image::new(f.width as usize, f.height as usize, c);
    for (o, v) in img.data.iter_mut().zip(&f.data) {
        *o = *v as f32 / 65535.0;
    }
    img
}

fn bayer_of(f: &Frame) -> Option<Bayer> {
    (f.sensor == SensorType::Rggb && f.channels == 1).then(|| {
        Bayer::parse("RGGB")
            .expect("RGGB")
            .shifted(f.bayer_offset.0 as usize, f.bayer_offset.1 as usize)
    })
}

/// Verkleinen met gemiddelden over blokken van `k × k`.
fn shrink(img: &Image, k: usize) -> Image {
    if k <= 1 {
        return img.clone();
    }
    let (w, h) = (img.width / k, img.height / k);
    let mut out = Image::new(w.max(1), h.max(1), img.channels);
    let n = (k * k) as f32;
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            for x in 0..w {
                let mut s = 0f32;
                for yy in y * k..(y + 1) * k {
                    s += src[yy * img.width + x * k..yy * img.width + (x + 1) * k]
                        .iter()
                        .sum::<f32>();
                }
                dst[y * w + x] = s / n;
            }
        }
    }
    out
}

/// Kleurbeeld (Bayer: superpixel) of mono, verkleind tot hoogstens `max_side` pixels, voor
/// de weergave. Waarden 0..1 en lineair.
pub fn preview(f: &Frame, max_side: usize) -> Image {
    let img = to_image(f);
    let img = match bayer_of(f) {
        Some(b) => debayer::debayer(
            &img.data,
            img.width,
            img.height,
            b,
            debayer::Method::SuperPixel,
        ),
        None => img,
    };
    let k = img.width.max(img.height).div_ceil(max_side.max(1)).max(1);
    shrink(&img, k)
}

/// Snelle cijfers over één opname.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameStats {
    pub min: u16,
    pub median: u16,
    pub max: u16,
    pub mean: f64,
    /// Deel van de pixels op of boven het verzadigingsniveau, in procent.
    pub saturated_pct: f64,
    /// Gevonden sterren (in het midden van het beeld).
    pub stars: usize,
    /// Mediaan van de FWHM, in (gebinde) camerapixels.
    pub fwhm_px: Option<f64>,
    /// Mediaan van de half-flux-straal (HFR), in (gebinde) camerapixels.
    pub hfr_px: Option<f64>,
}

/// Grootste stuk (zijde, in pixels van het detectiebeeld) waarin sterren gezocht worden.
const STAR_CROP: usize = 1200;

/// ADU-statistiek, verzadiging (`max_adu`; 0 = 65535) en sterren met FWHM en HFR. Duurt bij
/// 20 MP een fractie van een seconde: roep aan vanuit een werkthread.
pub fn stats(f: &Frame, max_adu: u32) -> FrameStats {
    let mut s = FrameStats::default();
    if f.data.is_empty() {
        return s;
    }
    let mut hist = vec![0u64; 65_536];
    let mut sum = 0u64;
    for v in &f.data {
        hist[*v as usize] += 1;
        sum += *v as u64;
    }
    let n = f.data.len() as u64;
    s.min = hist.iter().position(|c| *c > 0).unwrap_or(0) as u16;
    s.max = hist.iter().rposition(|c| *c > 0).unwrap_or(0) as u16;
    let mut acc = 0u64;
    for (v, c) in hist.iter().enumerate() {
        acc += c;
        if acc * 2 >= n {
            s.median = v as u16;
            break;
        }
    }
    s.mean = sum as f64 / n as f64;
    let sat = if max_adu == 0 {
        65_535
    } else {
        max_adu.min(65_535) as usize
    };
    let saturated: u64 = hist[sat..].iter().sum();
    s.saturated_pct = saturated as f64 * 100.0 / n as f64;

    // sterren: helderheid (Bayer per 2×2 samengevoegd), middenstuk
    let img = to_image(f);
    let (lum, w, h, scale) = match bayer_of(f) {
        Some(b) => {
            let rgb = debayer::debayer(
                &img.data,
                img.width,
                img.height,
                b,
                debayer::Method::SuperPixel,
            );
            (stars::luminance(&rgb), rgb.width, rgb.height, 2.0)
        }
        None => (stars::luminance(&img), img.width, img.height, 1.0),
    };
    let cw = STAR_CROP.min(w);
    let ch = STAR_CROP.min(h);
    if cw < 32 || ch < 32 {
        return s;
    }
    let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
    let crop: Vec<f32> = (0..cw * ch)
        .map(|i| lum[(y0 + i / cw) * w + x0 + i % cw])
        .collect();
    let found = stars::detect(&crop, cw, ch, &stars::DetectOptions::default());
    s.stars = found.len();
    if found.is_empty() {
        return s;
    }
    s.fwhm_px = Some(stars::median_fwhm(&found) as f64 * scale);
    let bg = stars::background(&crop, cw, ch, 64);
    let mut hfrs: Vec<f64> = found
        .iter()
        .filter_map(|st| half_flux_radius(&crop, &bg, cw, ch, st))
        .collect();
    if !hfrs.is_empty() {
        hfrs.sort_by(f64::total_cmp);
        s.hfr_px = Some(hfrs[hfrs.len() / 2] * scale);
    }
    s
}

/// Half-flux-straal van één ster: Σ r·I / Σ I binnen 3 × FWHM, achtergrond eraf.
fn half_flux_radius(p: &[f32], bg: &[f32], w: usize, h: usize, st: &stars::Star) -> Option<f64> {
    let r = (3.0 * st.fwhm as f64).clamp(4.0, 40.0);
    let (cx, cy) = (st.x as f64, st.y as f64);
    let (xa, xb) = ((cx - r).floor().max(0.0) as usize, (cx + r).ceil() as usize);
    let (ya, yb) = ((cy - r).floor().max(0.0) as usize, (cy + r).ceil() as usize);
    let (mut sw, mut s) = (0.0, 0.0);
    for y in ya..=yb.min(h - 1) {
        for x in xa..=xb.min(w - 1) {
            let d = ((x as f64 - cx).powi(2) + (y as f64 - cy).powi(2)).sqrt();
            if d > r {
                continue;
            }
            let v = (p[y * w + x] - bg[y * w + x]) as f64;
            if v > 0.0 {
                sw += d * v;
                s += v;
            }
        }
    }
    (s > 0.0).then(|| sw / s)
}

/// Pixelschaal in boogseconden per (gebinde) pixel, als brandpunt en pixelgrootte bekend zijn.
pub fn arcsec_per_px(f: &Frame, focal_length_mm: Option<f64>) -> Option<f64> {
    let fl = focal_length_mm.filter(|v| *v > 0.0)?;
    (f.pixel_um.0 > 0.0).then(|| 206.265 * f.pixel_um.0 * f.bin as f64 / fl)
}

/// Tijdstip voor in teksten (lokale tijd).
pub fn local_time(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M:%S").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{SimCamera, SimClock, SimConfig, World};
    use crate::{Camera, Device, Exposure};
    use chrono::TimeZone;
    use nachtwacht_imaging::session::{self, FrameKind};

    fn shoot(light: bool, seconds: f64, color: bool) -> Frame {
        let world = World::new(SimConfig {
            sensor_width: 320,
            sensor_height: 240,
            focal_length_mm: 250.0,
            color,
            clock: SimClock::manual(Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()),
            ..SimConfig::default()
        });
        let mut cam = SimCamera::new(world.clone());
        cam.connect().unwrap();
        cam.start_exposure(&Exposure {
            seconds,
            light,
            gain: Some(3),
            ..Exposure::default()
        })
        .unwrap();
        world.advance(seconds + 0.01);
        cam.download().unwrap()
    }

    fn info() -> CaptureInfo {
        CaptureInfo {
            object: Some("M42".into()),
            ra_dec_j2000: Some((5.588, -5.391)),
            pier_side: Some(PierSide::West),
            focuser_position: Some(25_000),
            filter: Some("L".into()),
            gain_names: ["ISO 100", "ISO 200", "ISO 400", "ISO 800"]
                .map(String::from)
                .to_vec(),
            focal_length_mm: Some(731.0),
            aperture_mm: Some(152.0),
            telescope: Some("Mak-Newton".into()),
            site: Some((52.1, 5.1, 10.0)),
            ..CaptureInfo::default()
        }
    }

    #[test]
    fn saved_frame_reads_back_with_same_pixels_and_is_recognised() {
        let dir = tempfile::tempdir().unwrap();
        let f = shoot(true, 30.0, true);
        let p = save(&f, &info(), dir.path()).unwrap();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("M42_") && name.ends_with("_30s_ISO800.fits"),
            "{name}"
        );
        let (img, h) = fits::read(&p).unwrap();
        assert_eq!((img.width, img.height, img.channels), (320, 240, 1));
        let back: Vec<u16> = img
            .data
            .iter()
            .map(|v| (v * 65535.0).round() as u16)
            .collect();
        assert_eq!(back, f.data);
        assert_eq!(h.get("BAYERPAT"), Some("RGGB"));
        assert_eq!(h.get_f64("ISOSPEED"), Some(800.0));
        assert_eq!(h.get("PIERSIDE"), Some("WEST"));
        assert_eq!(h.get_f64("FOCUSPOS"), Some(25_000.0));
        assert_eq!(h.get_f64("FOCALLEN"), Some(731.0));
        let ra = h.get_f64("RA").unwrap();
        assert!((ra - 5.588 * 15.0).abs() < 1e-6);
        assert!(Bayer::from_header(&h).is_some());
        let m = session::read_meta(&p).unwrap();
        assert_eq!(m.kind, Some(FrameKind::Light));
        assert_eq!(m.exposure, Some(30.0));
        assert_eq!(m.iso, Some(800));
        assert_eq!(m.object.as_deref(), Some("M42"));
        assert_eq!(m.size, Some((320, 240)));
        // nooit overschrijven
        let p2 = save(&f, &info(), dir.path()).unwrap();
        assert_ne!(p, p2);
        assert!(p2.to_string_lossy().ends_with("_ISO800_2.fits"));
    }

    #[test]
    fn dark_is_recognised_as_dark() {
        let dir = tempfile::tempdir().unwrap();
        let f = shoot(false, 60.0, false);
        let p = save(&f, &info(), dir.path()).unwrap();
        assert!(p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("dark_"));
        let m = session::read_meta(&p).unwrap();
        assert_eq!(m.kind, Some(FrameKind::Dark));
        assert_eq!(m.exposure, Some(60.0));
        let h = fits::read_header(&p).unwrap();
        assert_eq!(h.get("BAYERPAT"), None);
        assert_eq!(h.get("IMAGETYP"), Some("DARK"));
    }

    #[test]
    fn stats_count_saturation_and_find_stars() {
        let f = shoot(true, 20.0, false);
        let s = stats(&f, 16383);
        assert!(s.min <= s.median && s.median <= s.max);
        assert!(s.saturated_pct >= 0.0 && s.saturated_pct < 50.0);
        let mut flat = f.clone();
        flat.data.iter_mut().for_each(|v| *v = 16383);
        let s2 = stats(&flat, 16383);
        assert_eq!(s2.saturated_pct, 100.0);
        assert_eq!((s2.min, s2.median, s2.max), (16383, 16383, 16383));
        assert_eq!(s2.stars, 0);
    }

    #[test]
    fn original_camera_file_is_saved_next_to_or_instead_of_the_fits() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = shoot(true, 120.0, true);
        // zonder origineel: altijd FITS, wat er ook gekozen is
        let p = save_as(&f, &info(), dir.path(), SaveFormat::Raw).unwrap();
        assert_eq!(p.len(), 1);
        assert!(p[0].to_string_lossy().ends_with("_120s_ISO800.fits"));
        assert_eq!(raw_file_name(&f, &info()), None);
        let bytes = b"II*\0CR2-test".to_vec();
        f.raw_file = Some(crate::RawFile {
            extension: "CR2".into(),
            bytes: std::sync::Arc::new(bytes.clone()),
        });
        let name = raw_file_name(&f, &info()).unwrap();
        assert!(
            name.starts_with("M42_") && name.ends_with("_120s_ISO800.cr2"),
            "{name}"
        );
        assert_eq!(
            name.strip_suffix(".cr2"),
            file_name(&f, &info()).strip_suffix(".fits")
        );
        // alleen het origineel, byte voor byte
        let sub = dir.path().join("cr2");
        let p = save_as(&f, &info(), &sub, SaveFormat::Raw).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].file_name().unwrap().to_string_lossy(), name);
        assert_eq!(std::fs::read(&p[0]).unwrap(), bytes);
        // nog een keer: nieuwe naam
        let p2 = save_as(&f, &info(), &sub, SaveFormat::Raw).unwrap();
        assert!(p2[0].to_string_lossy().ends_with("_ISO800_2.cr2"));
        // beide: dezelfde naam, en vrij voor allebei (de _2 van de cr2 is al bezet)
        let p3 = save_as(&f, &info(), &sub, SaveFormat::Both).unwrap();
        assert_eq!(p3.len(), 2);
        assert!(p3[0].to_string_lossy().ends_with("_ISO800_3.cr2"));
        assert!(p3[1].to_string_lossy().ends_with("_ISO800_3.fits"));
        assert_eq!(session::read_meta(&p3[1]).unwrap().iso, Some(800));
        // alleen FITS
        let p4 = save_as(&f, &info(), &sub, SaveFormat::Fits).unwrap();
        assert_eq!(p4.len(), 1);
        assert!(p4[0].to_string_lossy().ends_with(".fits"));
        // nooit overschrijven
        assert!(write_raw(&p[0], &f).is_err());
        assert_eq!(std::fs::read(&p[0]).unwrap(), bytes);
        for k in SaveFormat::ALL {
            assert_eq!(SaveFormat::from_key(k.key()), Some(k));
        }
        assert_eq!(SaveFormat::from_key("both"), Some(SaveFormat::Both));
        assert_eq!(SaveFormat::from_key("jpg"), None);
        assert_eq!(SaveFormat::default(), SaveFormat::Raw);
    }

    #[test]
    fn names_are_safe_and_sexagesimal_is_padded() {
        assert_eq!(
            safe_name("NGC 7000 / Noord-Amerika"),
            "NGC-7000---Noord-Amerika"
        );
        assert_eq!(safe_name("  "), "test");
        assert_eq!(sexa(5.588, false), "05 35 16.8");
        assert_eq!(sexa(-5.391, true), "-05 23 27.6");
        assert_eq!(number_in("ISO 1600"), Some(1600));
    }
}
