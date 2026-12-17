//! Multiscale Gradient Correction (MGC).
//!
//! Clean-room naar de openbare beschrijving van Vicent Peris, "Multiscale Gradient
//! Correction" (PTeam/OAUV, 8 april 2020). Idee: gebruik een tweede opname met een veel
//! groter beeldveld (T2, bv. een groothoekobjectief op dezelfde 6D) als referentie. Binnen het
//! kleine beeldveld van de telescoop (T1) is de gradiënt van T2 bijna vlak, dus T2 laat zien
//! hoe de hemel er *zonder* gradiënt uitziet, ook achter grote nevels.
//!
//! Stappen (beide beelden lineair, kleur gekalibreerd naar hetzelfde witpunt en T2 al op T1
//! uitgelijnd):
//!
//! 1. Isoleer van beide beelden alleen de grote schaal (sterren en fijne structuur weg). Hier:
//!    herhaald halveren met de mediaan van elk 2×2-blok (een mediaan-piramide, robuust tegen
//!    sterren) tot de gevraagde schaal `2^lagen` pixels, en daarna glad terugschalen.
//! 2. Gradiëntmodel: `model = groot(T1) − k · (groot(T2) − med(groot(T2)))`. De factor `k`
//!    schaalt T2 zodat de nevel er niet te veel of te weinig uit gaat (in het voorbeeld 0,2).
//! 3. Correctie: `T1 − model + med(model)`, zodat het achtergrondniveau blijft staan.
//!
//! Peris verwijdert typisch 8 à 9 lagen (structuren tot 256–512 pixels).

use crate::image::Image;
use crate::stats;

/// Halveer met de mediaan van elk 2×2-blok.
fn median_downsample(src: &[f32], w: usize, h: usize) -> (Vec<f32>, usize, usize) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0.0f32; nw * nh];
    for y in 0..nh {
        for x in 0..nw {
            let mut v = [0.0f32; 4];
            let mut n = 0;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (sx, sy) = ((2 * x + dx).min(w - 1), (2 * y + dy).min(h - 1));
                    v[n] = src[sy * w + sx];
                    n += 1;
                }
            }
            v.sort_by(|a, b| a.total_cmp(b));
            out[y * nw + x] = (v[1] + v[2]) / 2.0;
        }
    }
    (out, nw, nh)
}

/// Bilineair opschalen van een grof raster naar w×h (pixelmiddens op elkaar). Aan de randen
/// wordt lineair doorgetrokken in plaats van afgevlakt, zodat een gradiënt tot in de hoeken klopt.
fn upsample(src: &[f32], sw: usize, sh: usize, w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; w * h];
    let fx = sw as f32 / w as f32;
    let fy = sh as f32 / h as f32;
    let cell = |g: f32, n: usize| -> (usize, usize, f32) {
        if n < 2 {
            return (0, 0, 0.0);
        }
        let i0 = (g.floor().max(0.0) as usize).min(n - 2);
        (i0, i0 + 1, g - i0 as f32)
    };
    for y in 0..h {
        let (y0, y1, ty) = cell((y as f32 + 0.5) * fy - 0.5, sh);
        for x in 0..w {
            let (x0, x1, tx) = cell((x as f32 + 0.5) * fx - 0.5, sw);
            let a = src[y0 * sw + x0] * (1.0 - tx) + src[y0 * sw + x1] * tx;
            let b = src[y1 * sw + x0] * (1.0 - tx) + src[y1 * sw + x1] * tx;
            out[y * w + x] = a * (1.0 - ty) + b * ty;
        }
    }
    out
}

/// 3×3-gemiddelde om het grove raster iets gladder te maken. Buiten de rand wordt gespiegeld
/// rond de randwaarde (2·rand − binnen), zodat een lineaire gradiënt ongemoeid blijft.
fn box3(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    if w < 3 || h < 3 {
        return src.to_vec();
    }
    let at = |x: i64, y: i64| -> f32 {
        let ext = |i: i64, n: i64| -> (usize, usize, bool) {
            if i < 0 {
                (0, 1, true)
            } else if i >= n {
                ((n - 1) as usize, (n - 2) as usize, true)
            } else {
                (i as usize, i as usize, false)
            }
        };
        let (xe, xi, xo) = ext(x, w as i64);
        let (ye, yi, yo) = ext(y, h as i64);
        let v = |a: usize, b: usize| src[b * w + a];
        match (xo, yo) {
            (false, false) => v(xe, ye),
            (true, false) => 2.0 * v(xe, ye) - v(xi, ye),
            (false, true) => 2.0 * v(xe, ye) - v(xe, yi),
            (true, true) => 2.0 * v(xe, ye) - v(xi, yi),
        }
    };
    let mut out = vec![0.0f32; w * h];
    for y in 0..h as i64 {
        for x in 0..w as i64 {
            let mut s = 0.0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    s += at(x + dx, y + dy);
                }
            }
            out[y as usize * w + x as usize] = s / 9.0;
        }
    }
    out
}

/// Alleen de structuren groter dan ongeveer `2^layers` pixels van één kanaal.
pub fn large_scale(plane: &[f32], w: usize, h: usize, layers: u32) -> Vec<f32> {
    let (mut cur, mut cw, mut ch) = (plane.to_vec(), w, h);
    for _ in 0..layers {
        if cw < 4 || ch < 4 {
            break;
        }
        let (n, nw, nh) = median_downsample(&cur, cw, ch);
        cur = n;
        cw = nw;
        ch = nh;
    }
    let smooth = box3(&cur, cw, ch);
    upsample(&smooth, cw, ch, w, h)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MgcOptions {
    /// Aantal te verwijderen lagen (schaal 2^lagen pixels). Peris: 8 à 9.
    pub layers: u32,
    /// Schaalfactor voor de referentie per kanaal (in het voorbeeld 0,2 voor R, G en B).
    pub k: [f32; 3],
}

impl Default for MgcOptions {
    fn default() -> Self {
        Self {
            layers: 8,
            k: [0.2; 3],
        }
    }
}

/// Het gradiëntmodel per kanaal: `groot(T1) − k · (groot(T2) − med(groot(T2)))`.
pub fn gradient_model(t1: &Image, t2_aligned: &Image, opt: &MgcOptions) -> Result<Image, String> {
    if (t1.width, t1.height, t1.channels)
        != (t2_aligned.width, t2_aligned.height, t2_aligned.channels)
    {
        return Err(format!(
            "T2 moet op T1 uitgelijnd zijn en even groot: T1 is {}×{}×{}, T2 {}×{}×{}",
            t1.width,
            t1.height,
            t1.channels,
            t2_aligned.width,
            t2_aligned.height,
            t2_aligned.channels
        ));
    }
    let (w, h) = (t1.width, t1.height);
    let mut model = Image::new(w, h, t1.channels);
    for c in 0..t1.channels {
        let l1 = large_scale(t1.plane(c), w, h, opt.layers);
        let l2 = large_scale(t2_aligned.plane(c), w, h, opt.layers);
        let m2 = stats::median(&l2);
        let k = opt.k[c.min(2)];
        for (o, (a, b)) in model.plane_mut(c).iter_mut().zip(l1.iter().zip(&l2)) {
            *o = a - k * (b - m2);
        }
    }
    Ok(model)
}

/// Pas de correctie toe: `T1 − model + med(model)`. Geeft (gecorrigeerd beeld, model).
pub fn correct(t1: &Image, t2_aligned: &Image, opt: &MgcOptions) -> Result<(Image, Image), String> {
    let model = gradient_model(t1, t2_aligned, opt)?;
    let mut out = t1.clone();
    for c in 0..t1.channels {
        let med = stats::median(model.plane(c));
        for (o, m) in out.plane_mut(c).iter_mut().zip(model.plane(c)) {
            *o = *o - m + med;
        }
    }
    Ok((out, model))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grote nevel die het hele beeld vult (geen vrije achtergrond, waar een polynoom-model
    /// faalt) plus een gradiënt alleen in T1. T2 ziet dezelfde nevel zonder gradiënt, maar
    /// zwakker (andere optiek); k compenseert dat.
    fn scene(gradient: bool, nebula_gain: f32) -> Image {
        Image::from_fn(256, 192, 1, |x, y, _| {
            let (dx, dy) = (x as f32 - 128.0, y as f32 - 96.0);
            let neb = 0.10 * (-(dx * dx + dy * dy) / (2.0 * 70.0 * 70.0)).exp();
            let grad = if gradient {
                0.08 * x as f32 / 256.0 + 0.03 * y as f32 / 192.0
            } else {
                0.0
            };
            let star = if (x * 7 + y * 13) % 211 == 0 {
                0.6
            } else {
                0.0
            };
            0.05 + nebula_gain * neb + grad + star
        })
    }

    #[test]
    fn large_scale_drops_stars() {
        let img = scene(false, 1.0);
        let l = large_scale(img.plane(0), img.width, img.height, 5);
        let max = l.iter().cloned().fold(0.0, f32::max);
        assert!(max < 0.2, "sterren zitten nog in de grote schaal: {max}");
    }

    #[test]
    fn removes_gradient_keeps_nebula() {
        let t1 = scene(true, 1.0);
        let t2 = scene(false, 5.0); // nevel 5× sterker in T2: k = 0,2 hoort exact te passen
        let (out, model) = correct(
            &t1,
            &t2,
            &MgcOptions {
                layers: 5,
                k: [0.2; 3],
            },
        )
        .unwrap();
        let truth = scene(false, 1.0);
        // vergelijk zonder de sterren, alleen de hoeken en het midden (verschil t.o.v. waarheid,
        // op een constante na)
        let pts = [
            (10, 10),
            (245, 10),
            (10, 180),
            (245, 180),
            (128, 96),
            (64, 140),
        ];
        let d: Vec<f32> = pts
            .iter()
            .map(|&(x, y)| out.get(x, y, 0) - truth.get(x, y, 0))
            .collect();
        let spread =
            d.iter().cloned().fold(f32::MIN, f32::max) - d.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread < 0.002, "restgradiënt {spread}: {d:?}");
        // het model bevat de gradiënt (links-rechts ~0,08) en geen nevel
        let lr = model.get(245, 96, 0) - model.get(10, 96, 0);
        assert!((lr - 0.074).abs() < 0.015, "{lr}");
        // zonder correctie was de spreiding groot
        let before: Vec<f32> = pts
            .iter()
            .map(|&(x, y)| t1.get(x, y, 0) - truth.get(x, y, 0))
            .collect();
        assert!(
            before.iter().cloned().fold(f32::MIN, f32::max)
                - before.iter().cloned().fold(f32::MAX, f32::min)
                > 0.08
        );
    }

    #[test]
    fn size_mismatch_is_explained() {
        let a = Image::new(10, 10, 1);
        let b = Image::new(12, 10, 1);
        assert!(correct(&a, &b, &MgcOptions::default())
            .unwrap_err()
            .contains("uitgelijnd"));
    }
}
