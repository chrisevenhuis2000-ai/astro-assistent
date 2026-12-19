//! Afwerking na de stretch: bijsnijden, curven en sterren kleiner maken.
//!
//! Bronnen:
//! - Curven: monotone kubische interpolatie volgens F. N. Fritsch & R. E. Carlson,
//!   *Monotone Piecewise Cubic Interpolation*, SIAM J. Numer. Anal. 17 (1980). Monotoon, zodat
//!   een curve nooit omkeert of overschiet.
//! - Sterren kleiner: grijswaarden-erosie (minimumfilter) uit de wiskundige morfologie
//!   (J. Serra, *Image Analysis and Mathematical Morphology*, 1982), alleen toegepast waar een
//!   sterrenmasker zit. Het masker komt uit de fijne lagen van de mediaantransformatie
//!   ([`crate::mmt`]), zodat nevels en sterrenstelsels niet worden aangetast.

use crate::image::Image;
use crate::mmt;

/// Snijd randen weg; `[links, boven, rechts, onder]` als deel van de breedte/hoogte (0..0,45).
pub fn crop(img: &Image, f: [f32; 4]) -> Image {
    let c = |v: f32| v.clamp(0.0, 0.45);
    let x0 = (c(f[0]) * img.width as f32).round() as usize;
    let y0 = (c(f[1]) * img.height as f32).round() as usize;
    let x1 = img.width - (c(f[2]) * img.width as f32).round() as usize;
    let y1 = img.height - (c(f[3]) * img.height as f32).round() as usize;
    let (w, h) = (x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1));
    let mut out = Image::new(w, h, img.channels);
    for ch in 0..img.channels {
        let src = img.plane(ch);
        let dst = out.plane_mut(ch);
        for y in 0..h {
            let s = (y0 + y) * img.width + x0;
            dst[y * w..(y + 1) * w].copy_from_slice(&src[s..s + w]);
        }
    }
    out
}

/// Monotone curve door punten (x, y) in 0..1. De uiteinden (0,0) en (1,1) horen er niet
/// vanzelf bij: geef ze mee als je ze wilt.
#[derive(Debug, Clone)]
pub struct Curve {
    xs: Vec<f32>,
    ys: Vec<f32>,
    ms: Vec<f32>,
}

impl Curve {
    pub fn new(points: &[[f32; 2]]) -> Self {
        let mut pts: Vec<[f32; 2]> = points
            .iter()
            .map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)])
            .collect();
        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
        pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4);
        if pts.len() < 2 {
            pts = vec![[0.0, 0.0], [1.0, 1.0]];
        }
        let n = pts.len();
        let xs: Vec<f32> = pts.iter().map(|p| p[0]).collect();
        let ys: Vec<f32> = pts.iter().map(|p| p[1]).collect();
        let d: Vec<f32> = (0..n - 1)
            .map(|i| (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]))
            .collect();
        let mut ms = vec![0.0f32; n];
        ms[0] = d[0];
        ms[n - 1] = d[n - 2];
        for i in 1..n - 1 {
            ms[i] = if d[i - 1] * d[i] <= 0.0 {
                0.0
            } else {
                (d[i - 1] + d[i]) / 2.0
            };
        }
        // Fritsch–Carlson: hellingen begrenzen zodat elk stuk monotoon blijft
        for i in 0..n - 1 {
            if d[i] == 0.0 {
                ms[i] = 0.0;
                ms[i + 1] = 0.0;
                continue;
            }
            let a = ms[i] / d[i];
            let b = ms[i + 1] / d[i];
            let s = a * a + b * b;
            if s > 9.0 {
                let t = 3.0 / s.sqrt();
                ms[i] = t * a * d[i];
                ms[i + 1] = t * b * d[i];
            }
        }
        Self { xs, ys, ms }
    }

    pub fn eval(&self, x: f32) -> f32 {
        let n = self.xs.len();
        if x <= self.xs[0] {
            return self.ys[0];
        }
        if x >= self.xs[n - 1] {
            return self.ys[n - 1];
        }
        let i = self.xs.partition_point(|v| *v <= x) - 1;
        let h = self.xs[i + 1] - self.xs[i];
        let t = (x - self.xs[i]) / h;
        let (t2, t3) = (t * t, t * t * t);
        let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
        let h10 = t3 - 2.0 * t2 + t;
        let h01 = -2.0 * t3 + 3.0 * t2;
        let h11 = t3 - t2;
        (h00 * self.ys[i] + h10 * h * self.ms[i] + h01 * self.ys[i + 1] + h11 * h * self.ms[i + 1])
            .clamp(0.0, 1.0)
    }

    /// Opzoektabel met `n` waarden, voor snel toepassen.
    pub fn lut(&self, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| self.eval(i as f32 / (n - 1) as f32))
            .collect()
    }
}

/// Pas een curve toe op alle kanalen (`channel` = None) of op één kanaal.
pub fn apply_curve(img: &mut Image, points: &[[f32; 2]], channel: Option<usize>) {
    let lut = Curve::new(points).lut(4096);
    let look = |v: f32| {
        let f = v.clamp(0.0, 1.0) * 4095.0;
        let i = f as usize;
        let j = (i + 1).min(4095);
        lut[i] + (lut[j] - lut[i]) * (f - i as f32)
    };
    for c in 0..img.channels {
        if channel.is_some_and(|k| k != c) {
            continue;
        }
        crate::par::for_each_mut(img.plane_mut(c), |v| *v = look(*v));
    }
}

/// Nieuw vlak, rij voor rij gevuld door `f(y, rij)` (parallel in banden).
fn rows(w: usize, h: usize, f: impl Fn(usize, &mut [f32]) + Sync) -> Vec<f32> {
    let mut out = vec![0.0; w * h];
    crate::par::rows_mut(&mut out, w, crate::par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            f(y0 + r, row);
        }
    });
    out
}

fn erode3(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    rows(w, h, |y, row| {
        let ys = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        for (x, o) in row.iter_mut().enumerate() {
            let xs = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
            let mut m = f32::MAX;
            for yy in ys {
                for xx in xs {
                    m = m.min(p[yy * w + xx]);
                }
            }
            *o = m;
        }
    })
}

fn blur3(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    rows(w, h, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            let mut s = 0.0;
            let mut n = 0.0;
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    s += p[yy * w + xx];
                    n += 1.0;
                }
            }
            *o = s / n;
        }
    })
}

/// Sterrenmasker 0..1: fijne, heldere structuren (sterren), een beetje verbreed.
pub fn star_mask(img: &Image) -> Vec<f32> {
    let (w, h) = (img.width, img.height);
    let lum = crate::stars::luminance(img);
    let (layers, _) = mmt::decompose(&lum, w, h, 3);
    let sigma = mmt::noise_sigma(&layers[0]).max(1e-5);
    let mut m: Vec<f32> = crate::par::fill(lum.len(), crate::par::CHUNK, |i0, part: &mut [f32]| {
        for (k, o) in part.iter_mut().enumerate() {
            let v = layers.iter().map(|l| l[i0 + k]).sum::<f32>();
            *o = ((v - 3.0 * sigma) / (6.0 * sigma)).clamp(0.0, 1.0);
        }
    });
    // verbreden (dilatie = erosie van het omgekeerde) en zachte rand
    for _ in 0..2 {
        let inv: Vec<f32> = crate::par::map_slice(&m, |v| 1.0 - v);
        m = crate::par::map_slice(&erode3(&inv, w, h), |v| 1.0 - v);
    }
    blur3(&m, w, h)
}

/// Maak sterren kleiner: `iterations` keer een 3×3-minimumfilter, gemengd met `amount`
/// (0..1) alleen waar het sterrenmasker zit.
pub fn reduce_stars(img: &Image, amount: f32, iterations: usize) -> Image {
    let (w, h) = (img.width, img.height);
    let mask = star_mask(img);
    let mut out = img.clone();
    for c in 0..img.channels {
        let mut e = img.plane(c).to_vec();
        for _ in 0..iterations.clamp(1, 5) {
            e = erode3(&e, w, h);
        }
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        crate::par::chunks_mut(dst, crate::par::CHUNK, |i0, part| {
            for (j, d) in part.iter_mut().enumerate() {
                let i = i0 + j;
                let k = mask[i] * amount.clamp(0.0, 1.0);
                *d = src[i] * (1.0 - k) + e[i] * k;
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    #[test]
    fn crop_keeps_the_middle() {
        let img = Image::from_fn(10, 8, 2, |x, y, c| (x + 10 * y + 100 * c) as f32);
        let out = crop(&img, [0.2, 0.25, 0.1, 0.0]);
        assert_eq!((out.width, out.height, out.channels), (7, 6, 2));
        assert_eq!(out.get(0, 0, 0), 22.0);
        assert_eq!(out.get(6, 5, 1), 100.0 + 8.0 + 70.0);
        // te veel wegsnijden kan niet
        let small = crop(&img, [0.9, 0.9, 0.9, 0.9]);
        assert!(small.width >= 1 && small.height >= 1);
    }

    #[test]
    fn curve_is_monotone_and_passes_points() {
        let pts = [[0.0, 0.0], [0.25, 0.4], [0.5, 0.55], [1.0, 1.0]];
        let c = Curve::new(&pts);
        for p in pts {
            assert!((c.eval(p[0]) - p[1]).abs() < 1e-5);
        }
        let lut = c.lut(1000);
        assert!(lut.windows(2).all(|w| w[1] >= w[0] - 1e-6));
        // rechte lijn blijft recht
        let id = Curve::new(&[[0.0, 0.0], [1.0, 1.0]]);
        assert!((id.eval(0.37) - 0.37).abs() < 1e-5);
        // stijgende S-curve schiet niet over
        let s = Curve::new(&[[0.0, 0.0], [0.3, 0.1], [0.32, 0.9], [1.0, 1.0]]);
        assert!(s.lut(2000).iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(s.lut(2000).windows(2).all(|w| w[1] >= w[0] - 1e-6));
    }

    #[test]
    fn curve_on_one_channel() {
        let mut img = Image::from_fn(4, 4, 3, |_, _, _| 0.5);
        apply_curve(&mut img, &[[0.0, 0.0], [0.5, 0.7], [1.0, 1.0]], Some(2));
        assert!((img.get(1, 1, 2) - 0.7).abs() < 1e-3);
        assert_eq!(img.get(1, 1, 0), 0.5);
    }

    #[test]
    fn stars_shrink_but_nebula_stays() {
        let n = 96;
        let mut img = Image::new(n, n, 1);
        {
            let p = img.plane_mut(0);
            for (i, v) in p.iter_mut().enumerate() {
                *v = 0.1 + 0.002 * gauss(i, 7);
            }
            add_gaussian(p, n, n, 30.0, 30.0, 0.8, 3.0);
            // brede nevel
            add_gaussian(p, n, n, 70.0, 70.0, 0.2, 30.0);
        }
        let out = reduce_stars(&img, 1.0, 1);
        let flux = |im: &Image, cx: usize, cy: usize, r: usize| {
            let mut s = 0.0;
            for y in cy - r..=cy + r {
                for x in cx - r..=cx + r {
                    s += im.get(x, y, 0) - 0.1;
                }
            }
            s
        };
        let before = flux(&img, 30, 30, 5);
        let after = flux(&out, 30, 30, 5);
        assert!(after < 0.75 * before, "{before} {after}");
        let neb = (out.get(70, 70, 0) - img.get(70, 70, 0)).abs();
        assert!(neb < 0.01, "{neb}");
    }
}
