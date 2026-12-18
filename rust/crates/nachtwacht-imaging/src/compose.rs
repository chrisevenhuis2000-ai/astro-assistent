//! HDR-samenvoeging van stapels met verschillende belichtingstijd (bijvoorbeeld 120 s en 10 s
//! voor de Orionnevel): de lange stapel geeft de zwakke nevel, de korte vult de kern en de
//! heldere sterren waar de lange verzadigd is.
//!
//! Werkwijze (lineaire data, eigen implementatie van de klassieke aanpak voor
//! belichtingsreeksen, o.a. P. E. Debevec & J. Malik, *Recovering High Dynamic Range Radiance
//! Maps from Photographs*, SIGGRAPH 1997, toegepast op lineaire sensordata zonder
//! responscurve):
//! 1. de korte stapel op de lange leggen (sterren zoeken, [`crate::register`], bicubisch
//!    bemonsteren);
//! 2. de helderheidsverhouding meten in pixels die in beide stapels ruim boven de achtergrond
//!    liggen maar in de lange niet verzadigd zijn: per pixel (L − achtergrond L) /
//!    (K − achtergrond K), daarvan de mediaan. Lukt dat niet, dan de verhouding van de
//!    belichtingstijden;
//! 3. een vloeiend gewicht uit de helderste van de drie kanalen van de lange stapel: 0 onder
//!    60 % van de verzadiging, 1 erboven bij 90 %, daartussen een smoothstep; het gewicht wordt
//!    een paar pixels verbreed en vervaagd zodat er geen naden ontstaan;
//! 4. per pixel L·(1 − w) + (geschaalde K)·w, en alles terug naar 0..1 gedeeld door het
//!    maximum. Het resultaat blijft lineair; een stretch (bv. HDR-stretch) doet de rest.

use crate::image::Image;
use crate::register::{register, Affine, RegisterOptions};
use crate::stars::{self, DetectOptions};
use crate::stats;

/// Uitkomst van één samenvoegstap.
#[derive(Debug, Clone)]
pub struct ComposeReport {
    /// Geschaalde helderheid kort → lang.
    pub ratio: f32,
    /// `true` als de verhouding gemeten is, `false` als hij uit de belichtingstijden komt.
    pub measured: bool,
    /// Deel van de pixels dat (deels) uit de korte stapel komt.
    pub replaced: f32,
    /// Gekoppelde sterren bij het uitlijnen (0 = niet uitgelijnd, al op elkaar aangenomen).
    pub matched: usize,
}

/// Leg `short` op het rooster van `long`. Geeft het verschoven beeld en het aantal gekoppelde
/// sterren; `None` als het uitlijnen mislukt.
pub fn align(long: &Image, short: &Image) -> Option<(Image, usize)> {
    let o = DetectOptions::default();
    let ls = stars::detect(&stars::luminance(long), long.width, long.height, &o);
    let ss = stars::detect(&stars::luminance(short), short.width, short.height, &o);
    let r = register(&ls, &ss, &RegisterOptions::default())?;
    Some((
        warp(short, &r.transform, long.width, long.height),
        r.matched,
    ))
}

/// Bemonster `src` op een rooster van `w`×`h` met transformatie rooster → bron.
pub fn warp(src: &Image, t: &Affine, w: usize, h: usize) -> Image {
    let mut out = Image::new(w, h, src.channels);
    let (sw, sh) = (src.width, src.height);
    for c in 0..src.channels {
        let plane = src.plane(c);
        let dst = out.plane_mut(c);
        let threads = std::thread::available_parallelism()
            .map(|t| t.get())
            .unwrap_or(4);
        let rows = h.div_ceil(threads).max(1);
        std::thread::scope(|sc| {
            for (k, part) in dst.chunks_mut(rows * w).enumerate() {
                sc.spawn(move || {
                    for (j, o) in part.iter_mut().enumerate() {
                        let (x, y) = (j % w, k * rows + j / w);
                        let (sx, sy) = t.apply(x as f64, y as f64);
                        *o = if sx < -0.5
                            || sy < -0.5
                            || sx > sw as f64 - 0.5
                            || sy > sh as f64 - 0.5
                        {
                            f32::NAN
                        } else {
                            crate::stack::sample(plane, sw, 0, sh, sx as f32, sy as f32)
                        };
                    }
                });
            }
        });
    }
    out
}

fn max_channel(img: &Image) -> Vec<f32> {
    let n = img.plane_len();
    (0..n)
        .map(|i| {
            (0..img.channels)
                .map(|c| img.data[c * n + i])
                .filter(|v| v.is_finite())
                .fold(0f32, f32::max)
        })
        .collect()
}

/// Verzadigingsniveau van een stapel: het 99,995e percentiel van het helderste kanaal, maar
/// alleen als daar echt een plateau ligt; anders het maximum.
pub fn saturation_level(img: &Image) -> f32 {
    let mut m = max_channel(img);
    m.retain(|v| v.is_finite());
    if m.is_empty() {
        return 1.0;
    }
    let k = ((m.len() as f64) * 0.99995) as usize;
    let k = k.min(m.len() - 1);
    let (_, hi, _) = m.select_nth_unstable_by(k, f32::total_cmp);
    let hi = *hi;
    let max = m.iter().copied().fold(0f32, f32::max);
    if hi > 0.0 {
        hi.max(0.8 * max)
    } else {
        max.max(1e-6)
    }
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Maximumfilter gevolgd door een boxvervaging, beide met straal `r` (gescheiden).
fn grow_and_soften(m: &mut [f32], w: usize, h: usize, r: usize) {
    let pass = |m: &mut [f32], horizontal: bool, max: bool| {
        let (len, lines) = if horizontal { (w, h) } else { (h, w) };
        let mut line = vec![0f32; len];
        for l in 0..lines {
            let idx = |i: usize| if horizontal { l * w + i } else { i * w + l };
            for (i, v) in line.iter_mut().enumerate() {
                *v = m[idx(i)];
            }
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(len));
                m[idx(i)] = if max {
                    line[a..b].iter().copied().fold(0f32, f32::max)
                } else {
                    line[a..b].iter().sum::<f32>() / (b - a) as f32
                };
            }
        }
    };
    pass(m, true, true);
    pass(m, false, true);
    pass(m, true, false);
    pass(m, false, false);
}

/// Voeg een kortere stapel samen met een langere (beide lineair, zelfde formaat en al
/// uitgelijnd). `exposure_ratio` = belichting lang / kort, als terugval voor de verhouding.
/// Het resultaat is níet terug geschaald naar 0..1, zodat er nog meer stapels bij kunnen;
/// gebruik daarna [`normalize`].
pub fn merge(long: &Image, short: &Image, exposure_ratio: f32) -> (Image, ComposeReport) {
    assert_eq!((long.width, long.height), (short.width, short.height));
    let (w, h) = (long.width, long.height);
    let n = long.plane_len();
    let ch = long.channels.min(short.channels);
    let sat = saturation_level(long);
    let lmax = max_channel(long);
    let bl: Vec<f32> = (0..ch).map(|c| stats::median(long.plane(c))).collect();
    let bs: Vec<f32> = (0..ch)
        .map(|c| {
            let v: Vec<f32> = short
                .plane(c)
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .collect();
            stats::median(&v)
        })
        .collect();
    let ss: Vec<f32> = (0..ch)
        .map(|c| {
            let v: Vec<f32> = short
                .plane(c)
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .collect();
            stats::sigma_mad(&v).max(1e-7)
        })
        .collect();

    // verhouding meten
    let mut ratios = Vec::new();
    for c in 0..ch {
        let (lp, sp) = (long.plane(c), short.plane(c));
        for i in (0..n).step_by(3) {
            let (l, s) = (lp[i], sp[i]);
            if !s.is_finite() || lmax[i] > 0.5 * sat {
                continue;
            }
            let (dl, ds) = (l - bl[c], s - bs[c]);
            if ds > 15.0 * ss[c] && dl > 0.0 {
                ratios.push(dl / ds);
            }
        }
    }
    let fallback = exposure_ratio.max(1.0);
    let (ratio, measured) = if ratios.len() >= 200 {
        let r = stats::median(&ratios);
        // een gemeten verhouding ver van de belichtingsverhouding wijst op een fout
        if r.is_finite() && r > 0.2 * fallback && r < 5.0 * fallback {
            (r, true)
        } else {
            (fallback, false)
        }
    } else {
        (fallback, false)
    };

    // gewicht
    let mut wgt: Vec<f32> = lmax
        .iter()
        .map(|v| smoothstep(0.6 * sat, 0.9 * sat, *v))
        .collect();
    let r = ((w.min(h) as f32) / 400.0).round().clamp(2.0, 6.0) as usize;
    grow_and_soften(&mut wgt, w, h, r);

    let mut out = long.clone();
    let mut replaced = 0usize;
    for c in 0..ch {
        let (sp, op) = (short.plane(c), out.plane_mut(c));
        for i in 0..n {
            let k = wgt[i];
            if k <= 0.0 || !sp[i].is_finite() {
                continue;
            }
            let scaled = (sp[i] - bs[c]) * ratio + bl[c];
            op[i] = op[i] * (1.0 - k) + scaled * k;
        }
    }
    for k in &wgt {
        if *k > 0.0 {
            replaced += 1;
        }
    }
    (
        out,
        ComposeReport {
            ratio,
            measured,
            replaced: replaced as f32 / n as f32,
            matched: 0,
        },
    )
}

/// Terug naar 0..1 (deel door het maximum); NaN wordt 0.
pub fn normalize(img: &mut Image) {
    let max = img
        .data
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(0f32, f32::max);
    let s = if max > 0.0 { 1.0 / max } else { 1.0 };
    for v in &mut img.data {
        *v = if v.is_finite() {
            (*v * s).max(0.0)
        } else {
            0.0
        };
    }
}

/// Een reeks stapels samenvoegen: `(beeld, belichting in s)`, in willekeurige volgorde.
/// De langste is de basis; kortere vullen telkens de verzadigde delen.
pub fn compose(mut stacks: Vec<(Image, f64)>) -> Result<(Image, Vec<ComposeReport>), String> {
    if stacks.is_empty() {
        return Err("geen stapels".into());
    }
    stacks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut it = stacks.into_iter();
    let (mut acc, mut t_prev) = it.next().expect("niet leeg");
    let mut reports = vec![];
    for (img, t) in it {
        let (aligned, matched) = if (img.width, img.height) == (acc.width, acc.height) {
            match align(&acc, &img) {
                Some(a) => a,
                None => (img, 0),
            }
        } else {
            align(&acc, &img).ok_or_else(|| {
                "korte stapel heeft een ander formaat en is niet uit te lijnen".to_string()
            })?
        };
        let ratio = if t > 0.0 { (t_prev / t) as f32 } else { 1.0 };
        let (merged, mut rep) = merge(&acc, &aligned, ratio);
        rep.matched = matched;
        reports.push(rep);
        acc = merged;
        t_prev = t;
    }
    normalize(&mut acc);
    Ok((acc, reports))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Een "scène" met een heldere kern en sterren, belicht met factor `k`, afgekapt op 1.
    fn scene(k: f32, dx: f32) -> Image {
        let (w, h) = (320, 240);
        let mut img = Image::new(w, h, 3);
        for c in 0..3 {
            let p = img.plane_mut(c);
            for y in 0..h {
                for x in 0..w {
                    let (fx, fy) = (x as f32 - dx, y as f32);
                    let r2 = (fx - 160.0).powi(2) + (fy - 120.0).powi(2);
                    let nebula = 0.02 * (-r2 / 3000.0).exp() + 0.5 * (-r2 / 80.0).exp();
                    p[y * w + x] = nebula * (1.0 + 0.1 * c as f32);
                }
            }
            let mut seed = 7u64;
            for _ in 0..40 {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let sx = 20.0 + (seed >> 33) as f32 % 280.0;
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let sy = 20.0 + (seed >> 33) as f32 % 200.0;
                let amp = 0.01 + ((seed >> 20) % 100) as f32 / 4000.0;
                stars::add_gaussian(p, w, h, sx + dx, sy, amp, 2.5);
            }
        }
        for v in &mut img.data {
            *v = (*v * k + 0.01).min(1.0);
        }
        img
    }

    #[test]
    fn fills_saturated_core_from_short_stack() {
        let long = scene(12.0, 0.0);
        let short = scene(1.0, 0.0);
        let core = 120 * 320 + 160;
        assert!(long.data[core] >= 0.999, "kern moet verzadigd zijn");
        let (out, rep) = merge(&long, &short, 12.0);
        assert!(rep.measured, "verhouding moet gemeten zijn");
        assert!((rep.ratio - 12.0).abs() < 0.6, "verhouding {}", rep.ratio);
        // kern komt nu boven het oude plafond uit: (0.5 * 12) + 0.01
        assert!(out.data[core] > 4.0, "kern {}", out.data[core]);
        // zwakke delen ongemoeid
        let faint = 120 * 320 + 40;
        assert!((out.data[faint] - long.data[faint]).abs() < 1e-6);
        assert!(rep.replaced > 0.0 && rep.replaced < 0.2);
    }

    #[test]
    fn compose_aligns_and_normalizes() {
        let long = scene(12.0, 0.0);
        let short = scene(1.0, 3.0);
        let (out, reps) = compose(vec![(short, 10.0), (long, 120.0)]).unwrap();
        assert_eq!(reps.len(), 1);
        assert!(reps[0].matched >= 3, "gekoppeld {}", reps[0].matched);
        let max = out.data.iter().copied().fold(0f32, f32::max);
        assert!((max - 1.0).abs() < 1e-5);
        // de kern is nu helderder dan de rand van de kern (geen afgevlakt plateau)
        let w = 320;
        let c = out.data[120 * w + 160];
        let edge = out.data[120 * w + 168];
        assert!(c > edge * 1.2, "kern {c} rand {edge}");
    }
}
