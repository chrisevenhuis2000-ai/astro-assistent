//! Gekalibreerde lights uitlijnen en stapelen, zonder tussenbestanden.
//!
//! 1. Per frame: sterren ([`crate::stars`]), FWHM, ruis en achtergrond per kanaal.
//! 2. Referentie: het frame met de meeste en scherpste sterren (aantal / FWHM²).
//! 3. Elk frame wordt op de referentie gelegd ([`crate::register`]).
//! 4. Integreren per strook: de bijbehorende rijen van elk frame worden direct
//!    geïnterpoleerd (bicubisch, Keys 1981, a = −0,5), de achtergrond wordt gelijkgetrokken
//!    (additieve normalisatie met één getal per kanaal, of met de optie
//!    [`StackOptions::local_norm`] lokaal per gebied: [`crate::localnorm`]) en per pixel
//!    samengevoegd met afwijzing ([`crate::integrate`]). Buiten de rand van een frame telt dat
//!    frame niet mee. Gewicht standaard 1/ruis² (een schonere sub telt zwaarder).
//! 5. Afbreken: [`StackOptions::cancel`] wordt tussen frames en stroken gecontroleerd; dan
//!    komt er een fout met de tekst [`CANCELLED`].
//!
//! Het stapelen zelf volgt de gangbare beschrijving (o.a. Siril- en PixInsight-documentatie);
//! de code is eigen werk.

use crate::fits::{self, FitsError, Header, RowReader};
use crate::integrate::{integrate_with, Integration, Rejection};
use crate::localnorm::{self, FrameNorm, LocalNormOptions};
use crate::register::{register, Affine, Distortion, RegisterOptions, Registration};
use crate::stars::{self, DetectOptions, Star};
use nachtwacht_i18n::tr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Foutmelding bij afbreken.
pub const CANCELLED: &str = "afgebroken";

/// `Err(afgebroken)` als er om afbreken gevraagd is.
pub fn check_cancel(c: &Option<Arc<AtomicBool>>) -> Result<(), FitsError> {
    match c {
        Some(c) if c.load(Ordering::Relaxed) => Err(FitsError::Invalid(CANCELLED.into())),
        _ => Ok(()),
    }
}

/// Is dit de fout van [`check_cancel`] (de gebruiker brak af)?
pub fn is_cancelled(e: &FitsError) -> bool {
    matches!(e, FitsError::Invalid(s) if s == CANCELLED)
}

#[derive(Debug, Clone)]
pub struct FrameInfo {
    pub path: PathBuf,
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub stars: Vec<Star>,
    /// Mediaan-FWHM in pixels.
    pub fwhm: f32,
    /// Ruis op de fijnste schaal (σ) van de helderheid.
    pub noise: f32,
    /// Achtergrond (mediaan) per kanaal.
    pub background: Vec<f32>,
}

/// Ruis op de fijnste schaal: pixel min het gemiddelde van zijn vier buren, gedeeld door
/// √(1 + 1/4) zodat het weer σ van één pixel is.
pub fn fine_noise(p: &[f32], w: usize, h: usize) -> f32 {
    // zelfde volgorde als rij voor rij (de bemonstering in sigma_mad hangt ervan af)
    let ny = (1..h.saturating_sub(1)).step_by(2).len();
    let nx = (1..w.saturating_sub(1)).step_by(2).len();
    let mut d = vec![0f32; nx * ny];
    crate::par::rows_mut(&mut d, nx, crate::par::band_rows(nx), |r0, band| {
        for (r, row) in band.chunks_mut(nx.max(1)).enumerate() {
            let y = 1 + 2 * (r0 + r);
            for (k, o) in row.iter_mut().enumerate() {
                let i = y * w + 1 + 2 * k;
                *o = p[i] - 0.25 * (p[i - 1] + p[i + 1] + p[i - w] + p[i + w]);
            }
        }
    });
    crate::stats::sigma_mad(&d) / 1.25f32.sqrt()
}

pub fn analyse(path: &Path) -> Result<FrameInfo, FitsError> {
    let (img, hdr) = fits::read(path)?;
    if img.channels == 1 && crate::debayer::Bayer::from_header(&hdr).is_some() {
        return Err(FitsError::Invalid(format!(
            "{}: nog een Bayer-mozaïek; eerst debayeren (kalibreer --debayer)",
            path.display()
        )));
    }
    let lum = stars::luminance(&img);
    let s = stars::detect(&lum, img.width, img.height, &DetectOptions::default());
    Ok(FrameInfo {
        path: path.to_path_buf(),
        width: img.width,
        height: img.height,
        channels: img.channels,
        fwhm: stars::median_fwhm(&s),
        noise: fine_noise(&lum, img.width, img.height),
        background: (0..img.channels)
            .map(|c| crate::stats::median(img.plane(c)))
            .collect(),
        stars: s,
    })
}

/// Index van het beste referentieframe: veel en scherpe sterren.
pub fn choose_reference(frames: &[FrameInfo]) -> usize {
    let score = |f: &FrameInfo| f.stars.len() as f32 / f.fwhm.max(0.5).powi(2);
    (0..frames.len())
        .max_by(|a, b| score(&frames[*a]).total_cmp(&score(&frames[*b])))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Weighting {
    None,
    /// 1 / ruis²
    Noise,
    /// 1 / FWHM²
    Fwhm,
}

#[derive(Debug, Clone)]
pub struct StackOptions {
    pub rejection: Rejection,
    pub weighting: Weighting,
    /// Vaste referentie (index), anders automatisch.
    pub reference: Option<usize>,
    /// Frames met FWHM > factor × mediaan overslaan.
    pub max_fwhm_ratio: Option<f32>,
    /// Regels om subs af te keuren (zie [`crate::subframes`]); naast `max_fwhm_ratio`.
    pub rules: crate::subframes::Rules,
    /// Lokale normalisatie in plaats van één verschuiving per kanaal (`None` = uit).
    pub local_norm: Option<LocalNormOptions>,
    /// Afbreken (wordt tussen frames en stroken gecontroleerd).
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for StackOptions {
    fn default() -> Self {
        Self {
            rejection: Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
            weighting: Weighting::Noise,
            reference: None,
            max_fwhm_ratio: None,
            rules: crate::subframes::Rules::NONE,
            local_norm: None,
            cancel: None,
        }
    }
}

/// Wat er met elk frame gebeurde.
#[derive(Debug, Clone)]
pub struct FrameReport {
    pub path: PathBuf,
    pub stars: usize,
    pub fwhm: f32,
    pub noise: f32,
    pub registration: Option<Registration>,
    pub weight: f32,
    /// Waarom het frame niet meedoet.
    pub skipped: Option<String>,
    /// Achtergrond (mediaan) per kanaal.
    pub background: Vec<f32>,
    /// Hoe het frame naar de referentie is gebracht (alleen gebruikte frames).
    pub norm: Option<FrameNorm>,
}

pub struct StackResult {
    pub integration: Integration,
    pub header: Header,
    pub reference: usize,
    pub frames: Vec<FrameReport>,
    /// Hoeveel frames lokaal genormaliseerd zijn (0 = globaal).
    pub local_norm: usize,
    /// Meldingen (bv. terugval naar globale normalisatie voor een frame).
    pub notes: Vec<String>,
    /// De gebruikte frames met hun uitlijning, gewicht en normalisatie (voor drizzle).
    pub aligned: Vec<AlignedFrame>,
}

/// Een uitgelijnd frame voor [`integrate_aligned`].
#[derive(Debug, Clone)]
pub struct AlignedFrame {
    pub path: PathBuf,
    /// Referentie → frame.
    pub to_frame: Affine,
    /// Veldvervorming bovenop `to_frame` (zie [`crate::register::Distortion`]).
    pub distortion: Option<Distortion>,
    pub weight: f32,
    pub norm: FrameNorm,
}

/// Keys-kern (a = −0,5).
#[inline]
fn keys(t: f32) -> f32 {
    let t = t.abs();
    if t < 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

/// Bicubisch bemonsteren in een band rijen (`band` begint bij rij `by0`).
#[inline]
pub(crate) fn sample(band: &[f32], w: usize, by0: usize, bh: usize, sx: f32, sy: f32) -> f32 {
    let (x0, y0) = (sx.floor() as isize, sy.floor() as isize);
    let (fx, fy) = (sx - x0 as f32, sy - y0 as f32);
    let wx = [keys(fx + 1.0), keys(fx), keys(1.0 - fx), keys(2.0 - fx)];
    let wy = [keys(fy + 1.0), keys(fy), keys(1.0 - fy), keys(2.0 - fy)];
    let mut acc = 0f32;
    for (j, wyj) in wy.iter().enumerate() {
        let yy = (y0 + j as isize - 1 - by0 as isize).clamp(0, bh as isize - 1) as usize;
        let row = &band[yy * w..(yy + 1) * w];
        let mut r = 0f32;
        for (i, wxi) in wx.iter().enumerate() {
            let xx = (x0 + i as isize - 1).clamp(0, w as isize - 1) as usize;
            r += wxi * row[xx];
        }
        acc += wyj * r;
    }
    acc
}

/// Rijen `y0..y0+rows` van het referentierooster uit een frame met transformatie `t`
/// (referentie → frame). Buiten het frame: NaN.
fn warp_rows(
    r: &mut RowReader,
    ch: usize,
    (t, d): (&Affine, Option<&Distortion>),
    (w, y0, rows): (usize, usize, usize),
) -> Result<Vec<f32>, FitsError> {
    let (sw, sh) = (r.width(), r.height());
    let mut ymin = f64::MAX;
    let mut ymax = f64::MIN;
    // langs de boven- en onderrand: met vervorming is de bronstrook niet recht
    let steps = if d.is_some() { 16 } else { 1 };
    for k in 0..=steps {
        let x = w as f64 * k as f64 / steps as f64;
        for y in [y0 as f64, (y0 + rows) as f64] {
            let (_, sy) = crate::register::map(t, d, x, y);
            ymin = ymin.min(sy);
            ymax = ymax.max(sy);
        }
    }
    let by0 = (ymin.floor() as i64 - 3).clamp(0, sh as i64) as usize;
    let by1 = (ymax.ceil() as i64 + 4).clamp(0, sh as i64) as usize;
    let mut out = vec![f32::NAN; w * rows];
    if by1 <= by0 {
        return Ok(out);
    }
    let bh = by1 - by0;
    let band = r.rows(ch, by0, bh)?;
    crate::par::rows_mut(&mut out, w, crate::par::band_rows(w), |r0, part| {
        for (j, o) in part.iter_mut().enumerate() {
            let (x, y) = (j % w, y0 + r0 + j / w);
            let (sx, sy) = crate::register::map(t, d, x as f64, y as f64);
            if sx < -0.5 || sy < -0.5 || sx > sw as f64 - 0.5 || sy > sh as f64 - 0.5 {
                continue;
            }
            if sy < by0 as f64 || sy > (by1 - 1) as f64 {
                continue;
            }
            *o = sample(&band, sw, by0, bh, sx as f32, sy as f32);
        }
    });
    Ok(out)
}

/// Lijn de frames uit en stapel ze.
pub fn stack(
    paths: &[PathBuf],
    o: &StackOptions,
    mut progress: impl FnMut(&str),
) -> Result<StackResult, FitsError> {
    if paths.len() < 2 {
        return Err(FitsError::Invalid("minstens twee frames nodig".into()));
    }
    let mut infos = vec![];
    for (i, p) in paths.iter().enumerate() {
        check_cancel(&o.cancel)?;
        infos.push(analyse(p)?);
        progress(&format!("sterren zoeken {}/{}", i + 1, paths.len()));
    }
    let c = infos[0].channels;
    if infos.iter().any(|f| f.channels != c) {
        return Err(FitsError::Invalid(
            "frames hebben niet allemaal evenveel kanalen".into(),
        ));
    }
    let reference = match o.reference {
        Some(r) if r < infos.len() => r,
        Some(r) => return Err(FitsError::Invalid(format!("referentie {r} bestaat niet"))),
        None => choose_reference(&infos),
    };
    let ref_info = infos[reference].clone();
    if ref_info.stars.len() < 6 {
        return Err(FitsError::Invalid(
            "te weinig sterren in het referentieframe".into(),
        ));
    }
    let (rw, rh) = (ref_info.width, ref_info.height);
    let fwhm_med = crate::stats::median(&infos.iter().map(|f| f.fwhm).collect::<Vec<_>>());
    let quality: Vec<crate::subframes::Quality> = infos
        .iter()
        .map(|f| crate::subframes::Quality {
            stars: f.stars.len(),
            fwhm: f.fwhm,
            eccentricity: crate::subframes::median_eccentricity(&f.stars),
            noise: f.noise,
            background: f.background.iter().sum::<f32>() / f.background.len().max(1) as f32,
        })
        .collect();
    let mut verdicts = crate::subframes::judge(&quality, &o.rules);
    // de referentie doet altijd mee
    verdicts[reference] = None;
    let mut reports = vec![];
    let mut used: Vec<(usize, Affine, f32)> = vec![];
    for (i, f) in infos.iter().enumerate() {
        let mut rep = FrameReport {
            path: f.path.clone(),
            stars: f.stars.len(),
            fwhm: f.fwhm,
            noise: f.noise,
            registration: None,
            weight: 0.0,
            skipped: None,
            background: f.background.clone(),
            norm: None,
        };
        if let Some(k) = o.max_fwhm_ratio {
            if f.fwhm > k * fwhm_med {
                rep.skipped = Some(format!("FWHM {:.2} > {k} × mediaan {fwhm_med:.2}", f.fwhm));
            }
        }
        if rep.skipped.is_none() {
            rep.skipped = verdicts[i].take();
        }
        if rep.skipped.is_none() {
            let reg = if i == reference {
                Some(Registration::identity(f.stars.len()))
            } else {
                register(&ref_info.stars, &f.stars, &RegisterOptions::default())
            };
            match reg {
                Some(r) if r.matched >= 8 => {
                    let weight = match o.weighting {
                        Weighting::None => 1.0,
                        Weighting::Noise => (ref_info.noise / f.noise.max(1e-9)).powi(2),
                        Weighting::Fwhm => (ref_info.fwhm / f.fwhm.max(0.1)).powi(2),
                    };
                    rep.weight = weight;
                    used.push((i, r.transform, weight));
                    rep.registration = Some(r);
                }
                Some(r) => {
                    rep.skipped = Some(format!("maar {} sterren gekoppeld", r.matched));
                    rep.registration = Some(r);
                }
                None => rep.skipped = Some("niet uit te lijnen".into()),
            }
        }
        progress(&format!("uitlijnen {}/{}", i + 1, infos.len()));
        reports.push(rep);
    }
    if used.len() < 2 {
        return Err(FitsError::Invalid(
            "minder dan twee frames uit te lijnen".into(),
        ));
    }
    // normalisatie: één verschuiving per kanaal, of lokaal
    let mut norms: Vec<FrameNorm> = used
        .iter()
        .map(|(i, _, _)| {
            FrameNorm::Shift(
                (0..c)
                    .map(|ch| ref_info.background[ch] - infos[*i].background[ch])
                    .collect(),
            )
        })
        .collect();
    let mut notes = vec![];
    let mut local = 0;
    if let Some(ln) = o.local_norm {
        let maps = local_norms(&infos, reference, &used, &ln, &o.cancel, &mut progress)?;
        for (k, m) in maps.into_iter().enumerate() {
            match m {
                Ok(Some(map)) => {
                    if ln.scale && map.stars == 0 {
                        notes.push(tr!(
                            "{a}: te weinig sterren voor de lokale schaal; alleen het niveau",
                            a = name_of(&infos[used[k].0].path)
                        ));
                    }
                    norms[k] = FrameNorm::Local(Arc::new(map));
                    local += 1;
                }
                Ok(None) => local += 1, // de referentie zelf
                Err(e) => notes.push(tr!(
                    "{a}: lokale normalisatie lukte niet ({e}); globale normalisatie gebruikt",
                    a = name_of(&infos[used[k].0].path),
                    e = e
                )),
            }
        }
    }
    for ((i, _, _), n) in used.iter().zip(&norms) {
        reports[*i].norm = Some(n.clone());
    }
    let frames: Vec<AlignedFrame> = used
        .iter()
        .zip(&norms)
        .map(|((i, t, w), n)| AlignedFrame {
            path: infos[*i].path.clone(),
            to_frame: *t,
            distortion: reports[*i].registration.as_ref().and_then(|r| r.distortion),
            weight: *w,
            norm: n.clone(),
        })
        .collect();
    let integration = integrate_aligned(&frames, (rw, rh, c), o.rejection, &o.cancel, |a, b| {
        progress(&format!("stapelen {}%", 100 * a / b.max(1)))
    })?;
    let (_, mut header) = fits::read(&infos[reference].path)?;
    header.set("IMAGETYP", "Master Light");
    header.set("NCOMBINE", used.len().to_string());
    if local > 0 {
        header.set("LOCALNRM", "T");
    }
    Ok(StackResult {
        integration,
        header,
        reference,
        frames: reports,
        local_norm: local,
        notes,
        aligned: frames,
    })
}

fn name_of(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Lokale normalisatie per gebruikt frame (`Ok(None)` voor de referentie zelf).
type NormResults = Vec<Result<Option<localnorm::NormMap>, String>>;

fn local_norms(
    infos: &[FrameInfo],
    reference: usize,
    used: &[(usize, Affine, f32)],
    ln: &LocalNormOptions,
    cancel: &Option<Arc<AtomicBool>>,
    progress: &mut impl FnMut(&str),
) -> Result<NormResults, FitsError> {
    let ref_info = &infos[reference];
    let (ref_img, _) = fits::read(&ref_info.path)?;
    let fwhm_max = used
        .iter()
        .map(|(i, _, _)| infos[*i].fwhm)
        .fold(ref_info.fwhm, f32::max);
    let radius = (2.0 * fwhm_max).max(3.0);
    let mut out = vec![];
    for (k, (i, t, _)) in used.iter().enumerate() {
        check_cancel(cancel)?;
        if *i == reference {
            out.push(Ok(None));
            continue;
        }
        let res = (|| -> Result<Option<localnorm::NormMap>, String> {
            let (img, _) = fits::read(&infos[*i].path).map_err(|e| e.to_string())?;
            localnorm::normalize_frame(
                &ref_img,
                &img,
                &ref_info.stars,
                &infos[*i].stars,
                t,
                ln,
                radius,
            )
            .map(Some)
        })();
        out.push(res);
        progress(&format!("lokale normalisatie {}/{}", k + 1, used.len()));
    }
    Ok(out)
}

/// Integreer frames waarvan de uitlijning en normalisatie al bekend zijn, per strook van het
/// referentierooster `(breedte, hoogte, kanalen)`.
pub fn integrate_aligned(
    frames: &[AlignedFrame],
    (rw, rh, c): (usize, usize, usize),
    rejection: Rejection,
    cancel: &Option<Arc<AtomicBool>>,
    progress: impl FnMut(usize, usize),
) -> Result<Integration, FitsError> {
    let mut readers = frames
        .iter()
        .map(|f| RowReader::open(&f.path))
        .collect::<Result<Vec<_>, _>>()?;
    let weights: Vec<f32> = frames.iter().map(|f| f.weight).collect();
    let mut fetch = |k: usize, ch: usize, y0: usize, rows: usize| {
        check_cancel(cancel)?;
        let f = &frames[k];
        let mut d = warp_rows(
            &mut readers[k],
            ch,
            (&f.to_frame, f.distortion.as_ref()),
            (rw, y0, rows),
        )?;
        f.norm.apply_rows(ch, y0, rw, &mut d);
        Ok(d)
    };
    integrate_with(
        frames.len(),
        (rw, rh, c),
        &mut fetch,
        rejection,
        &weights,
        progress,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;
    use crate::stars::{add_gaussian, tests::gauss};
    use std::path::Path;

    /// Sterrenveld; `t` legt referentiecoördinaten op het frame.
    fn render(w: usize, h: usize, t: &Affine, seed: u64, noise: f32, trail: bool) -> Image {
        let mut img = Image::new(w, h, 3);
        let mut k = 12345u64;
        let mut rnd = || {
            k ^= k << 13;
            k ^= k >> 7;
            k ^= k << 17;
            (k % 1_000_000) as f64 / 1e6
        };
        let stars: Vec<(f64, f64, f32)> = (0..250)
            .map(|_| {
                (
                    rnd() * w as f64,
                    rnd() * h as f64,
                    (0.02 / (0.03 + rnd())) as f32,
                )
            })
            .collect();
        for c in 0..3 {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                *v = 0.1 + 0.01 * c as f32 + noise * gauss(i + c * 1_000_000, seed);
            }
            for (x, y, a) in &stars {
                let (sx, sy) = t.apply(*x, *y);
                add_gaussian(p, w, h, sx as f32, sy as f32, *a, 3.0);
            }
            if trail {
                for x in 0..w {
                    add_gaussian(p, w, h, x as f32, 40.0 + 0.3 * x as f32, 0.2, 2.0);
                }
            }
        }
        img
    }

    /// Veld met nevel, sterren en per frame een eigen gradiënt; frame 4 heeft een spoor.
    /// Geeft (paden, waarheid van de referentie zonder ruis, sterren).
    #[allow(clippy::type_complexity)]
    fn gradient_night(
        dir: &Path,
        n: usize,
    ) -> (Vec<PathBuf>, Image, Vec<(f32, f32, f32)>, Vec<f32>) {
        let (w, h) = (320usize, 240usize);
        let mut k = 99u64;
        let mut rnd = || {
            k ^= k << 13;
            k ^= k >> 7;
            k ^= k << 17;
            (k % 1_000_000) as f32 / 1e6
        };
        let stars: Vec<(f32, f32, f32)> = (0..180)
            .map(|_| (rnd() * w as f32, rnd() * h as f32, 0.01 / (0.03 + rnd())))
            .collect();
        let grads: Vec<[f32; 4]> = (0..n)
            .map(|i| {
                if i == 0 {
                    [0.0, 0.004, -0.003, 0.0]
                } else {
                    [
                        0.03 * rnd(),
                        0.08 * (rnd() - 0.5),
                        0.08 * (rnd() - 0.5),
                        0.04 * (rnd() - 0.5),
                    ]
                }
            })
            .collect();
        let shifts: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                if i == 0 {
                    (0.0, 0.0)
                } else {
                    (8.0 * (rnd() - 0.5), 8.0 * (rnd() - 0.5))
                }
            })
            .collect();
        let grad = |g: &[f32; 4], x: f32, y: f32| {
            let (u, v) = (x / w as f32 - 0.5, y / h as f32 - 0.5);
            g[0] + g[1] * u + g[2] * v + g[3] * 4.0 * (u * u + v * v)
        };
        // nevel: zwak (5σ per frame), breed
        let nebula = |x: f32, y: f32| {
            0.01 * (-((x - 170.0).powi(2) + (y - 110.0).powi(2)) / (2.0 * 28.0f32.powi(2))).exp()
        };
        let render = |k: usize, noise: f32| {
            let (dx, dy) = shifts[k];
            let mut img = Image::from_fn(w, h, 1, |x, y, _| {
                let (xf, yf) = (x as f32, y as f32);
                0.1 + nebula(xf - dx, yf - dy)
                    + grad(&grads[k], xf, yf)
                    + noise * gauss(y * w + x, 1000 + k as u64)
            });
            for (sx, sy, a) in &stars {
                add_gaussian(&mut img.data, w, h, sx + dx, sy + dy, *a, 3.0);
            }
            if k == 4 && noise > 0.0 {
                for x in 0..w {
                    add_gaussian(
                        &mut img.data,
                        w,
                        h,
                        x as f32,
                        30.0 + 0.5 * x as f32,
                        0.015,
                        2.5,
                    );
                }
            }
            img
        };
        let mut paths = vec![];
        for i in 0..n {
            let p = dir.join(format!("g{i}.fits"));
            fits::write(&p, &render(i, 0.002), None).unwrap();
            paths.push(p);
        }
        // nevelflux in de waarheid
        let neb: Vec<f32> = (0..w * h)
            .map(|i| nebula((i % w) as f32, (i / w) as f32))
            .collect();
        (paths, render(0, 0.0), stars, neb)
    }

    #[test]
    fn local_normalization_beats_global_with_varying_gradients() {
        let dir = tempfile::tempdir().unwrap();
        let n = 10;
        let (paths, truth, stars, neb) = gradient_night(dir.path(), n);
        let (w, h) = (truth.width, truth.height);
        let run = |ln: Option<LocalNormOptions>| {
            let o = StackOptions {
                reference: Some(0),
                local_norm: ln,
                ..Default::default()
            };
            stack(&paths, &o, |_| {}).unwrap()
        };
        let global = run(None);
        let local = run(Some(LocalNormOptions {
            grid: 64,
            scale: false,
        }));
        assert_eq!(global.local_norm, 0);
        assert_eq!(local.local_norm, n, "{:?}", local.notes);
        let far_from_stars = |x: usize, y: usize| {
            stars
                .iter()
                .all(|(sx, sy, _)| (x as f32 - sx).powi(2) + (y as f32 - sy).powi(2) > 81.0)
        };
        // achtergrondrest tegenover de referentie, in blokken van 8×8 (ruis uitgemiddeld)
        let residual = |r: &StackResult| {
            let img = &r.integration.image;
            let mut blocks = vec![];
            for by in (8..h - 16).step_by(8) {
                for bx in (8..w - 16).step_by(8) {
                    let (mut s, mut m) = (0f32, 0);
                    for y in by..by + 8 {
                        for x in bx..bx + 8 {
                            if far_from_stars(x, y) {
                                s += img.get(x, y, 0) - truth.get(x, y, 0);
                                m += 1;
                            }
                        }
                    }
                    if m > 32 {
                        blocks.push(s / m as f32);
                    }
                }
            }
            (blocks.iter().map(|b| b * b).sum::<f32>() / blocks.len() as f32).sqrt()
        };
        // vals afwijzen: het hoogste percentage afgewezen waarden in een frame zonder spoor
        let worst_false = |r: &StackResult| {
            r.integration
                .frame_rejected
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != 4)
                .map(|(_, v)| *v)
                .fold(0.0, f64::max)
        };
        let (rg, rl) = (residual(&global), residual(&local));
        let (jg, jl) = (worst_false(&global), worst_false(&local));
        eprintln!(
            "lokale normalisatie: achtergrondrest {rl:.5} (globaal {rg:.5}); \
             vals afgewezen, slechtste frame {:.2}% (globaal {:.2}%); spoorframe {:.2}%",
            100.0 * jl,
            100.0 * jg,
            100.0 * local.integration.frame_rejected[4]
        );

        assert!(rl < 0.25 * rg, "rest lokaal {rl}, globaal {rg}");
        assert!(rl < 0.0003, "rest lokaal {rl}");
        assert!(jl < 0.5 * jg, "vals afgewezen lokaal {jl}, globaal {jg}");
        assert!(jl < 0.02, "vals afgewezen lokaal {jl}");
        // het spoor (≈ 2,5 % van het spoorframe) wordt in dat frame wel afgewezen
        assert!(local.integration.frame_rejected[4] > jl + 0.01);
        // het spoor is weg: langs het spoor geen afwijking boven ±4σ van de stapel
        let img = &local.integration.image;
        let mut worst = 0f32;
        for x in 20..w - 20 {
            let y = (30.0 + 0.5 * x as f32).round() as usize;
            if y + 10 < h && far_from_stars(x, y) {
                worst = worst.max((img.get(x, y, 0) - truth.get(x, y, 0)).abs());
            }
        }
        assert!(
            worst < 4.0 * 0.002 / (n as f32).sqrt() + 0.002,
            "spoor {worst}"
        );
        // nevelflux behouden (binnen 3 %)
        let (mut got, mut want) = (0f64, 0f64);
        for y in 40..180 {
            for x in 100..240 {
                let i = y * w + x;
                if far_from_stars(x, y) {
                    got += (img.data[i] - (truth.data[i] - neb[i])) as f64;
                    want += neb[i] as f64;
                }
            }
        }
        assert!((got - want).abs() < 0.03 * want, "nevel {got} / {want}");
        // sterren onaangetast: flux van de heldere sterren binnen 2 %
        for (sx, sy, a) in stars.iter().filter(|s| s.2 > 0.05) {
            let (x0, y0) = (sx.round() as isize, sy.round() as isize);
            if x0 < 10 || y0 < 10 || x0 >= w as isize - 10 || y0 >= h as isize - 10 {
                continue;
            }
            let (mut f, mut ring) = (0f32, vec![]);
            for dy in -10..=10isize {
                for dx in -10..=10isize {
                    let (x, y) = ((x0 + dx) as usize, (y0 + dy) as usize);
                    let d = img.get(x, y, 0) - truth.get(x, y, 0);
                    if dx.abs() <= 6 && dy.abs() <= 6 {
                        f += d;
                    } else {
                        ring.push(d);
                    }
                }
            }
            // verschil in de ster min het (kleine) achtergrondverschil eromheen
            f -= 169.0 * crate::stats::median(&ring);
            let flux = a * 2.0 * std::f32::consts::PI * (3.0f32 / 2.3548).powi(2);
            assert!(
                f.abs() < 0.02 * flux + 0.012,
                "ster {sx},{sy}: {f} van {flux}"
            );
        }
    }

    #[test]
    fn stacks_shifted_frames_and_removes_trail() {
        let (w, h) = (320, 240);
        let dir = tempfile::tempdir().unwrap();
        let rot = |deg: f64, dx: f64, dy: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
            Affine {
                a: c,
                b: -s,
                c: cx - c * cx + s * cy + dx,
                d: s,
                e: c,
                f: cy - s * cx - c * cy + dy,
            }
        };
        let moves = [
            (0.0, 0.0, 0.0),
            (0.2, 3.4, -2.1),
            (-0.3, -5.2, 4.7),
            (0.1, 7.9, 1.3),
            (0.0, -2.6, -6.4),
            (180.0, 1.5, 2.5),
            (0.25, 4.4, 4.4),
            (-0.15, -6.1, 0.8),
        ];
        let mut paths = vec![];
        for (k, (deg, dx, dy)) in moves.iter().enumerate() {
            let img = render(w, h, &rot(*deg, *dx, *dy), k as u64 + 1, 0.01, k == 3);
            let p = dir.path().join(format!("l{k}.fits"));
            fits::write(&p, &img, None).unwrap();
            paths.push(p);
        }
        let o = StackOptions {
            reference: Some(0),
            ..Default::default()
        };
        let r = stack(&paths, &o, |_| {}).unwrap();
        assert!(
            r.frames.iter().all(|f| f.skipped.is_none()),
            "{:?}",
            r.frames
        );
        for f in &r.frames {
            let reg = f.registration.as_ref().unwrap();
            assert!(reg.rms < 0.4, "{reg:?}");
        }
        let truth = render(w, h, &Affine::IDENTITY, 0, 0.0, false);
        let img = &r.integration.image;
        // midden (overal 8 frames): ruis ≈ 0,01/√8, sterren op hun plek, satellietspoor weg
        let mut diff = vec![];
        for y in 30..h - 30 {
            for x in 30..w - 30 {
                diff.push(img.get(x, y, 1) - truth.get(x, y, 1));
            }
        }
        let (med, mad) = crate::stats::median_mad(&diff);
        let sd = 1.4826 * mad;
        assert!(med.abs() < 0.001, "achtergrond {med}");
        assert!(sd < 0.0055, "ruis {sd} (enkel frame 0,01)");
        let worst = diff.iter().map(|d| d.abs()).fold(0.0f32, f32::max);
        assert!(
            worst < 0.03,
            "grootste afwijking {worst} (spoor of ster verschoven)"
        );
        // sterren even scherp als in één frame
        let s = stars::detect(&stars::luminance(img), w, h, &DetectOptions::default());
        let f = stars::median_fwhm(&s);
        assert!(f < 3.6, "FWHM na stapelen {f}");
    }
}
