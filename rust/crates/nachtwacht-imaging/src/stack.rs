//! Gekalibreerde lights uitlijnen en stapelen, zonder tussenbestanden.
//!
//! 1. Per frame: sterren ([`crate::stars`]), FWHM, ruis en achtergrond per kanaal.
//! 2. Referentie: het frame met de meeste en scherpste sterren (aantal / FWHM²).
//! 3. Elk frame wordt op de referentie gelegd ([`crate::register`]).
//! 4. Integreren per strook: de bijbehorende rijen van elk frame worden direct
//!    geïnterpoleerd (bicubisch, Keys 1981, a = −0,5), de achtergrond wordt gelijkgetrokken
//!    (additieve normalisatie) en per pixel samengevoegd met afwijzing
//!    ([`crate::integrate`]). Buiten de rand van een frame telt dat frame niet mee.
//!    Gewicht standaard 1/ruis² (een schonere sub telt zwaarder).
//!
//! Het stapelen zelf volgt de gangbare beschrijving (o.a. Siril- en PixInsight-documentatie);
//! de code is eigen werk.

use crate::fits::{self, FitsError, Header, RowReader};
use crate::integrate::{integrate_with, Integration, Rejection};
use crate::register::{register, Affine, RegisterOptions, Registration};
use crate::stars::{self, DetectOptions, Star};
use std::path::{Path, PathBuf};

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
    let mut d = Vec::with_capacity(w * h / 4);
    for y in (1..h.saturating_sub(1)).step_by(2) {
        for x in (1..w.saturating_sub(1)).step_by(2) {
            let i = y * w + x;
            d.push(p[i] - 0.25 * (p[i - 1] + p[i + 1] + p[i - w] + p[i + w]));
        }
    }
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
}

pub struct StackResult {
    pub integration: Integration,
    pub header: Header,
    pub reference: usize,
    pub frames: Vec<FrameReport>,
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
    t: &Affine,
    (w, y0, rows): (usize, usize, usize),
) -> Result<Vec<f32>, FitsError> {
    let (sw, sh) = (r.width(), r.height());
    let mut ymin = f64::MAX;
    let mut ymax = f64::MIN;
    for (x, y) in [
        (0.0, y0 as f64),
        (w as f64, y0 as f64),
        (0.0, (y0 + rows) as f64),
        (w as f64, (y0 + rows) as f64),
    ] {
        let (_, sy) = t.apply(x, y);
        ymin = ymin.min(sy);
        ymax = ymax.max(sy);
    }
    let by0 = (ymin.floor() as i64 - 3).clamp(0, sh as i64) as usize;
    let by1 = (ymax.ceil() as i64 + 4).clamp(0, sh as i64) as usize;
    let mut out = vec![f32::NAN; w * rows];
    if by1 <= by0 {
        return Ok(out);
    }
    let bh = by1 - by0;
    let band = r.rows(ch, by0, bh)?;
    let threads = std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4);
    let per_rows = rows.div_ceil(threads).max(1);
    std::thread::scope(|sc| {
        for (k, part) in out.chunks_mut(per_rows * w).enumerate() {
            let band = &band;
            sc.spawn(move || {
                for (j, o) in part.iter_mut().enumerate() {
                    let (x, y) = (j % w, y0 + k * per_rows + j / w);
                    let (sx, sy) = t.apply(x as f64, y as f64);
                    if sx < -0.5 || sy < -0.5 || sx > sw as f64 - 0.5 || sy > sh as f64 - 0.5 {
                        continue;
                    }
                    if sy < by0 as f64 || sy > (by1 - 1) as f64 {
                        continue;
                    }
                    *o = sample(band, sw, by0, bh, sx as f32, sy as f32);
                }
            });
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
        };
        if let Some(k) = o.max_fwhm_ratio {
            if f.fwhm > k * fwhm_med {
                rep.skipped = Some(format!("FWHM {:.2} > {k} × mediaan {fwhm_med:.2}", f.fwhm));
            }
        }
        if rep.skipped.is_none() {
            let reg = if i == reference {
                Some(Registration {
                    transform: Affine::IDENTITY,
                    matched: f.stars.len(),
                    rms: 0.0,
                })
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
    let mut readers = used
        .iter()
        .map(|(i, _, _)| RowReader::open(&infos[*i].path))
        .collect::<Result<Vec<_>, _>>()?;
    let weights: Vec<f32> = used.iter().map(|u| u.2).collect();
    let mut fetch = |k: usize, ch: usize, y0: usize, rows: usize| {
        let (i, t, _) = used[k];
        let mut d = warp_rows(&mut readers[k], ch, &t, (rw, y0, rows))?;
        let shift = ref_info.background[ch] - infos[i].background[ch];
        if shift != 0.0 {
            d.iter_mut().for_each(|v| *v += shift);
        }
        Ok(d)
    };
    let integration = integrate_with(
        used.len(),
        (rw, rh, c),
        &mut fetch,
        o.rejection,
        &weights,
        |a, b| progress(&format!("stapelen {}%", 100 * a / b.max(1))),
    )?;
    let (_, mut header) = fits::read(&infos[reference].path)?;
    header.set("IMAGETYP", "Master Light");
    header.set("NCOMBINE", used.len().to_string());
    Ok(StackResult {
        integration,
        header,
        reference,
        frames: reports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;
    use crate::stars::{add_gaussian, tests::gauss};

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
