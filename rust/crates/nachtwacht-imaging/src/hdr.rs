//! Dynamisch bereik en lokaal contrast: masked stretch, schaalscheiding met een
//! sterrandmasker, CLAHE en deringing.
//!
//! Werkwijze volgens Vicent Peris, tutorial *NGC 7023: dynamic range and local contrast*
//! (pixinsight.com, openbaar), stappen 2, 3–4, 5 en 7; eigen implementatie. Stap 1
//! (HDR-waveletcompressie) en 8 (gradiëntdomein) zitten er nog niet in: de gewone
//! automatische stretch speelt hier de rol van het "gestretchte" beeld.
//!
//! * **Masked stretch**: herhaalde kleine middentonenstretches, elk keer gemengd met de
//!   helderheid als masker (`x = x·L + MTF(x)·(1−L)`), zodat heldere delen (ook sterren)
//!   bijna niet meer oprekken. De middentonen per ronde worden met bisectie gekozen zodat
//!   de mediaan na alle rondes op het doel ligt (op een verkleinde kopie, voor snelheid).
//! * **Sterrandmasker en schaalscheiding**: `max(0, L(gestretcht) − L(masked))`, zonder
//!   de grootschalige rest, verbreed en gladgestreken. Daaronder: kleine schalen uit de
//!   masked stretch en grote schalen uit de gewone stretch (`MS − MS_gs + ST_gs`), zodat
//!   sterren compact blijven en de nevel zijn verloop houdt. Grote schalen = residu van de
//!   multiscale median transform (sterren lekken er niet in, anders dan bij een Gauss).
//! * **CLAHE** (Zuiderveld 1994, *Graphics Gems IV*): histogramgelijkmaking per tegel met
//!   een plafond per bak (overschot gelijk verdeeld), bilineair tussen de tegelmiddens;
//!   alleen op de helderheid, sterren beschermd met het masker.
//! * **Deringing**: `dr = L(lineair) / (L(bewerkt) + 0,05)`, herschaald en steiler gemaakt,
//!   `bewerkt + 0,15·dr`: vult donkere ringen rond heldere sterren op.

use crate::image::Image;
use crate::stars::luminance;
use crate::stats;
use crate::stretch::{self, mtf, StfParams};

/// Rijen parallel vullen: `f(y, rij)`.
fn par_rows(out: &mut [f32], w: usize, f: impl Fn(usize, &mut [f32]) + Sync) {
    crate::par::rows_mut(out, w, crate::par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            f(y0 + r, row);
        }
    });
}

fn par_map(n: usize, f: impl Fn(usize) -> Vec<f32> + Sync) -> Vec<Vec<f32>> {
    crate::par::map(n, usize::MAX, f)
}

/// Lineair beeld: zwartpunt per kanaal op `mediaan − 2,8·σ̄` (σ̄ = gemiddelde ruis van de
/// kanalen), zodat de achtergrond in alle kanalen even hoog ligt (neutraal), en dan naar
/// 0..1 met de rest van het bereik (geen herschaling op de helderste ster).
pub fn normalize_linear(img: &Image) -> Image {
    let stats: Vec<(f32, f32)> = (0..img.channels)
        .map(|c| {
            let (med, mad) = stats::median_mad(img.plane(c));
            (med, 1.4826 * mad)
        })
        .collect();
    let sigma = stats.iter().map(|s| s.1).sum::<f32>() / stats.len().max(1) as f32;
    let mut out = img.clone();
    for (c, (med, _)) in stats.iter().enumerate() {
        let c0 = (med - 2.8 * sigma).max(0.0);
        let range = (1.0 - c0).max(1e-9);
        for v in out.plane_mut(c) {
            *v = ((*v - c0) / range).clamp(0.0, 1.0);
        }
    }
    out
}

fn percentile(p: &[f32], q: f32) -> f32 {
    let step = (p.len() / 200_000).max(1);
    let mut s: Vec<f32> = p
        .iter()
        .step_by(step)
        .copied()
        .filter(|v| v.is_finite())
        .collect();
    if s.is_empty() {
        return 1.0;
    }
    let k = ((s.len() - 1) as f32 * q) as usize;
    *s.select_nth_unstable_by(k, f32::total_cmp).1
}

fn shrink(img: &Image, f: usize) -> Image {
    if f <= 1 {
        return img.clone();
    }
    let (w, h) = (img.width / f, img.height / f);
    let mut out = Image::new(w.max(1), h.max(1), img.channels);
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0;
                for yy in 0..f {
                    let row = (y * f + yy) * img.width + x * f;
                    s += src[row..row + f].iter().sum::<f32>();
                }
                dst[y * w + x] = s / (f * f) as f32;
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct MaskedStretchOptions {
    pub iterations: usize,
    /// Doelmediaan van de helderheid.
    pub target: f32,
}

impl Default for MaskedStretchOptions {
    fn default() -> Self {
        Self {
            iterations: 40,
            target: 0.25,
        }
    }
}

fn ms_run(img: &mut Image, m: f32, iterations: usize) {
    let n = img.plane_len();
    let ch = img.channels;
    for _ in 0..iterations {
        let l = luminance(img);
        let w = img.width;
        for c in 0..ch {
            par_rows(img.plane_mut(c), w, |y, row| {
                for (x, v) in row.iter_mut().enumerate() {
                    let mask = l[y * w + x].clamp(0.0, 1.0);
                    *v = *v * mask + mtf(m, *v) * (1.0 - mask);
                }
            });
        }
        debug_assert_eq!(img.plane_len(), n);
    }
}

/// Masked stretch van een genormaliseerd lineair beeld (0..1). Geeft het beeld en de
/// gebruikte middentonen per ronde.
pub fn masked_stretch(norm: &Image, o: &MaskedStretchOptions) -> (Image, f32) {
    let f = (norm.width.max(norm.height) / 512).max(1);
    let small = shrink(norm, f);
    let median_after = |m: f32| {
        let mut s = small.clone();
        ms_run(&mut s, m, o.iterations);
        stats::median(&luminance(&s))
    };
    // bisectie op log(m): kleinere m = sterkere stretch
    let (mut lo, mut hi) = (1e-6f32.ln(), 0.5f32.ln());
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if median_after(mid.exp()) < o.target {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let m = (0.5 * (lo + hi)).exp();
    let mut out = norm.clone();
    ms_run(&mut out, m, o.iterations);
    (out, m)
}

/// Grote schalen van één vlak: residu van de multiscale median transform.
fn large_scale(p: &[f32], w: usize, h: usize, layers: usize) -> Vec<f32> {
    crate::mmt::decompose(p, w, h, layers).1
}

fn max3(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0f32; p.len()];
    par_rows(&mut out, w, |y, row| {
        for (x, o) in row.iter_mut().enumerate() {
            let mut m = f32::MIN;
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    m = m.max(p[yy * w + xx]);
                }
            }
            *o = m;
        }
    });
    out
}

fn binomial3(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let k = [0.25f32, 0.5, 0.25];
    let mut tmp = vec![0f32; p.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (d, kk) in k.iter().enumerate() {
                let xx = (x + d).saturating_sub(1).min(w - 1);
                s += kk * p[y * w + xx];
            }
            tmp[y * w + x] = s;
        }
    }
    let mut out = vec![0f32; p.len()];
    for y in 0..h {
        for x in 0..w {
            let mut s = 0.0;
            for (d, kk) in k.iter().enumerate() {
                let yy = (y + d).saturating_sub(1).min(h - 1);
                s += kk * tmp[yy * w + x];
            }
            out[y * w + x] = s;
        }
    }
    out
}

/// Sterrandmasker: waar de gewone stretch sterren meer oprekt dan de masked stretch.
/// `layers` = hoeveel schalen als "klein" tellen (5 in de tutorial).
pub fn star_mask(stretched: &Image, masked: &Image, layers: usize) -> Vec<f32> {
    let (w, h) = (stretched.width, stretched.height);
    let (ls, lm) = (luminance(stretched), luminance(masked));
    let diff: Vec<f32> = ls.iter().zip(&lm).map(|(a, b)| (a - b).max(0.0)).collect();
    let big = large_scale(&diff, w, h, layers);
    let small: Vec<f32> = diff
        .iter()
        .zip(&big)
        .map(|(a, b)| (a - b).max(0.0))
        .collect();
    // verbreden tot over de stervleugels, dan gladstrijken
    let mut dil = small;
    for _ in 0..3 {
        dil = max3(&dil, w, h);
    }
    binomial3(&dil, w, h)
        .into_iter()
        .map(|v| (2.0 * v).clamp(0.0, 1.0))
        .collect()
}

/// Kleine schalen uit `masked`, grote uit `stretched`, onder `mask`; `repeats` keer
/// toegepast (de tutorial herhaalt tot de sterren weer Gauss-achtig zijn).
pub fn combine_scales(
    stretched: &Image,
    masked: &Image,
    mask: &[f32],
    layers: usize,
    repeats: usize,
) -> Image {
    let (w, h) = (stretched.width, stretched.height);
    let mut out = stretched.clone();
    for c in 0..stretched.channels {
        let ms = masked.plane(c);
        let ms_ls = large_scale(ms, w, h, layers);
        let st_ls = large_scale(stretched.plane(c), w, h, layers);
        for (i, o) in out.plane_mut(c).iter_mut().enumerate() {
            // herhaald mengen met hetzelfde masker = één keer met 1 − (1 − m)^n
            let m = 1.0 - (1.0 - mask[i]).powi(repeats as i32);
            let target = (ms[i] - ms_ls[i] + st_ls[i]).clamp(0.0, 1.0);
            *o = *o * (1.0 - m) + target * m;
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct ClaheOptions {
    /// Tegelgrootte is 2 × straal.
    pub radius: usize,
    /// Plafond per bak, als veelvoud van het gemiddelde aantal per bak.
    pub clip: f32,
    /// 0..1: mengen met het origineel.
    pub amount: f32,
}

impl Default for ClaheOptions {
    fn default() -> Self {
        Self {
            radius: 64,
            clip: 1.7,
            amount: 0.5,
        }
    }
}

const BINS: usize = 1024;

/// CLAHE op één vlak (0..1).
pub fn clahe(p: &[f32], w: usize, h: usize, o: &ClaheOptions) -> Vec<f32> {
    clahe_at(p, w, h, o, (0, 0))
}

/// Tegelgrootte van CLAHE met deze instellingen.
pub fn clahe_tile(o: &ClaheOptions) -> usize {
    (2 * o.radius).max(8)
}

/// CLAHE op een uitsnede die in het hele beeld op `origin` begint (een veelvoud van de
/// tegelgrootte): de tegels en de interpolatie liggen dan net als in het hele beeld, zodat
/// pixels minstens één tegel van de rand van de uitsnede (of op de rand van het beeld)
/// bit voor bit dezelfde uitkomst krijgen. Met `origin` (0, 0) is dit gewoon [`clahe`].
pub fn clahe_at(
    p: &[f32],
    w: usize,
    h: usize,
    o: &ClaheOptions,
    origin: (usize, usize),
) -> Vec<f32> {
    let tile = clahe_tile(o);
    debug_assert!(origin.0.is_multiple_of(tile) && origin.1.is_multiple_of(tile));
    let (kx, ky) = (origin.0 / tile, origin.1 / tile);
    let (tx, ty) = (w.div_ceil(tile), h.div_ceil(tile));
    let bin = |v: f32| ((v.clamp(0.0, 1.0) * (BINS - 1) as f32).round()) as usize;
    // afbeeldingstabel per tegel
    let maps: Vec<Vec<f32>> = par_map(tx * ty, |t| {
        let (cx, cy) = (t % tx, t / tx);
        let (x0, y0) = (cx * tile, cy * tile);
        let (x1, y1) = ((x0 + tile).min(w), (y0 + tile).min(h));
        let mut hist = vec![0f32; BINS];
        for y in y0..y1 {
            for &v in &p[y * w + x0..y * w + x1] {
                hist[bin(v)] += 1.0;
            }
        }
        let n = ((x1 - x0) * (y1 - y0)) as f32;
        let limit = (o.clip * n / BINS as f32).max(1.0);
        // overschot herverdelen (een paar rondes, zoals Zuiderveld)
        for _ in 0..4 {
            let excess: f32 = hist.iter().map(|c| (c - limit).max(0.0)).sum();
            if excess < 1.0 {
                break;
            }
            let add = excess / BINS as f32;
            for c in &mut hist {
                *c = c.min(limit) + add;
            }
        }
        let total: f32 = hist.iter().sum();
        let mut acc = 0.0;
        hist.iter()
            .map(|c| {
                acc += c;
                acc / total
            })
            .collect()
    });
    let mut out = vec![0f32; p.len()];
    par_rows(&mut out, w, |y, row| {
        // tegelmiddens: (i + 0,5)·tile, in coördinaten van het hele beeld
        let fy = ((origin.1 + y) as f32 / tile as f32 - 0.5).clamp(ky as f32, (ky + ty - 1) as f32);
        let (j0, wy) = (fy.floor() as usize - ky, fy.fract());
        let j1 = (j0 + 1).min(ty - 1);
        for (x, o2) in row.iter_mut().enumerate() {
            let fx =
                ((origin.0 + x) as f32 / tile as f32 - 0.5).clamp(kx as f32, (kx + tx - 1) as f32);
            let (i0, wx) = (fx.floor() as usize - kx, fx.fract());
            let i1 = (i0 + 1).min(tx - 1);
            let v = p[y * w + x];
            let b = bin(v);
            let g = |i: usize, j: usize| maps[j * tx + i][b];
            let e = (1.0 - wy) * ((1.0 - wx) * g(i0, j0) + wx * g(i1, j0))
                + wy * ((1.0 - wx) * g(i0, j1) + wx * g(i1, j1));
            *o2 = v + o.amount * (e - v);
        }
    });
    out
}

/// CLAHE op de helderheid van een beeld; `protect` (0..1, 1 = niet aanraken) houdt de
/// sterren buiten schot. Kleur blijft: het helderheidsverschil gaat op alle kanalen.
pub fn local_contrast(img: &Image, o: &ClaheOptions, protect: Option<&[f32]>) -> Image {
    local_contrast_at(img, o, protect, (0, 0))
}

/// [`local_contrast`] op een uitsnede die op `origin` begint (zie [`clahe_at`]).
pub fn local_contrast_at(
    img: &Image,
    o: &ClaheOptions,
    protect: Option<&[f32]>,
    origin: (usize, usize),
) -> Image {
    let l = luminance(img);
    let l2 = clahe_at(&l, img.width, img.height, o, origin);
    let mut out = img.clone();
    for c in 0..img.channels {
        for (i, v) in out.plane_mut(c).iter_mut().enumerate() {
            let keep = protect.map_or(0.0, |m| m[i]);
            *v = (*v + (l2[i] - l[i]) * (1.0 - keep)).clamp(0.0, 1.0);
        }
    }
    out
}

/// Deringing tegen het lineaire beeld (genormaliseerd, 0..1). Alleen waar het bewerkte
/// beeld onder zijn eigen grootschalige achtergrond zakt (een donkere ring) wordt er
/// opgevuld, en nooit verder dan die achtergrond: sterren worden er niet dikker van.
pub fn dering(raw: &Image, proc: &mut Image, amount: f32) {
    let (w, h) = (proc.width, proc.height);
    let (lr, lp) = (luminance(raw), luminance(proc));
    let floor = large_scale(&lp, w, h, 4);
    let dr: Vec<f32> = lr.iter().zip(&lp).map(|(r, p)| r / (p + 0.05)).collect();
    let (a, b) = (percentile(&dr, 0.5), percentile(&dr, 0.9999));
    let span = (b - a).max(1e-9);
    let delta: Vec<f32> = (0..lp.len())
        .map(|i| {
            // herschalen (achtergrond → 0) en steiler maken bij lage waarden (wortel)
            let x = ((dr[i] - a) / span).clamp(0.0, 1.0);
            (amount * x.sqrt()).min((floor[i] - lp[i]).max(0.0))
        })
        .collect();
    for c in 0..proc.channels {
        for (v, d) in proc.plane_mut(c).iter_mut().zip(&delta) {
            *v = (*v + d).clamp(0.0, 1.0);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HdrOptions {
    pub stretch: MaskedStretchOptions,
    pub layers: usize,
    pub repeats: usize,
    pub clahe: Option<ClaheOptions>,
    pub dering: f32,
}

impl Default for HdrOptions {
    fn default() -> Self {
        Self {
            stretch: MaskedStretchOptions::default(),
            layers: 5,
            repeats: 5,
            clahe: Some(ClaheOptions::default()),
            dering: 0.15,
        }
    }
}

pub struct HdrResult {
    pub image: Image,
    pub midtones: f32,
    pub mask_mean: f32,
}

/// De hele reeks op een lineair beeld: gestretcht resultaat met compacte sterren, nevel
/// met verloop en meer lokaal contrast.
pub fn hdr(linear: &Image, o: &HdrOptions) -> HdrResult {
    let norm = normalize_linear(linear);
    let mut st = norm.clone();
    let p: Vec<StfParams> = (0..st.channels)
        .map(|c| stretch::auto_stf(st.plane(c), -2.8, o.stretch.target))
        .collect();
    let lp = stretch::linked(&p);
    for c in 0..st.channels {
        stretch::apply_stf(st.plane_mut(c), lp);
    }
    let (ms, m) = masked_stretch(&norm, &o.stretch);
    let mask = star_mask(&st, &ms, o.layers);
    let mut out = combine_scales(&st, &ms, &mask, o.layers, o.repeats);
    if let Some(c) = &o.clahe {
        // sterren en hun randen beschermen: masker flink opgehoogd
        let protect: Vec<f32> = mask.iter().map(|v| (v * 5.0).min(1.0)).collect();
        out = local_contrast(&out, c, Some(&protect));
    }
    if o.dering > 0.0 {
        dering(&norm, &mut out, o.dering);
    }
    HdrResult {
        image: out,
        midtones: m,
        mask_mean: mask.iter().sum::<f32>() / mask.len() as f32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    /// Lineair testveld: achtergrond, een zwakke grote nevel en sterren van zwak tot heel helder.
    fn field(n: usize) -> Image {
        let mut img = Image::new(n, n, 3);
        for c in 0..3 {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                let (x, y) = ((i % n) as f32, (i / n) as f32);
                let r2 = (x - n as f32 * 0.5).powi(2) + (y - n as f32 * 0.5).powi(2);
                let neb = 0.004 * (-r2 / (2.0 * (n as f32 * 0.2).powi(2))).exp();
                *v = 0.01 + neb + 0.0004 * gauss(i, 9 + c as u64);
            }
            for k in 0..30 {
                let x = 20.0 + ((k * 37) % (n - 40)) as f32;
                let y = 20.0 + ((k * 61) % (n - 40)) as f32;
                let amp = 0.002 * 1.35f32.powi(k as i32 % 16);
                add_gaussian(p, n, n, x, y, amp.min(0.9), 3.0);
            }
        }
        img
    }

    #[test]
    fn masked_stretch_hits_target_and_keeps_stars_small() {
        let img = field(256);
        let norm = normalize_linear(&img);
        let o = MaskedStretchOptions {
            iterations: 20,
            target: 0.25,
        };
        let (ms, _) = masked_stretch(&norm, &o);
        let med = stats::median(&luminance(&ms));
        assert!((med - o.target).abs() < 0.03, "mediaan {med}");
        // vergelijk met een gewone stretch naar hetzelfde doel: minder verzadigde pixels
        let mut st = norm.clone();
        let p = stretch::auto_stf(st.plane(1), -2.8, o.target);
        for c in 0..3 {
            stretch::apply_stf(st.plane_mut(c), p);
        }
        // een middelhelder ster (k = 10): gewoon gestretcht verzadigd, masked niet
        let i = 198 * 256 + 174;
        let (pm, ps) = (luminance(&ms)[i], luminance(&st)[i]);
        assert!(ps > 0.8 && pm < ps - 0.15, "piek masked {pm}, gewoon {ps}");
        let sat = |im: &Image| luminance(im).iter().filter(|v| **v > 0.95).count();
        assert!(sat(&ms) < sat(&st), "{} vs {}", sat(&ms), sat(&st));
    }

    #[test]
    fn clahe_raises_local_contrast_without_overshoot() {
        let n = 256;
        // twee vlakken met weinig contrast en een zacht patroon
        let p: Vec<f32> = (0..n * n)
            .map(|i| {
                let (x, y) = (i % n, i / n);
                let base = if x < n / 2 { 0.2 } else { 0.6 };
                base + 0.02 * ((x as f32 * 0.3).sin() * (y as f32 * 0.2).cos())
            })
            .collect();
        let o = ClaheOptions {
            radius: 32,
            clip: 2.0,
            amount: 1.0,
        };
        let q = clahe(&p, n, n, &o);
        assert!(q.iter().all(|v| (0.0..=1.0).contains(v)));
        let spread = |v: &[f32], x0: usize| {
            let s: Vec<f32> = (0..n)
                .flat_map(|y| (x0..x0 + 40).map(move |x| y * n + x))
                .map(|i| v[i])
                .collect();
            stats::sigma_mad(&s)
        };
        assert!(spread(&q, 20) > 1.5 * spread(&p, 20));
        // monotoon binnen een tegel (geen omkering van helderheden)
        let (a, b) = (p[40 * n + 40], p[41 * n + 45]);
        let (qa, qb) = (q[40 * n + 40], q[41 * n + 45]);
        assert_eq!(a < b, qa < qb);
    }

    #[test]
    fn dering_fills_dark_ring() {
        let n = 128;
        let mut raw = Image::new(n, n, 1);
        add_gaussian(raw.plane_mut(0), n, n, 64.0, 64.0, 0.8, 4.0);
        let mut proc = Image::new(n, n, 1);
        for (i, v) in proc.plane_mut(0).iter_mut().enumerate() {
            let (x, y) = ((i % n) as f32 - 64.0, (i / n) as f32 - 64.0);
            let r = (x * x + y * y).sqrt();
            // gestretchte achtergrond 0,2 met een donkere ring op r = 5
            *v = 0.2 + 0.8 * (-r * r / 8.0).exp() - 0.15 * (-(r - 5.0).powi(2) / 2.0).exp();
        }
        let before = proc.plane(0).to_vec();
        dering(&raw, &mut proc, 0.15);
        let after = proc.plane(0);
        let ring = 64 * n + 69;
        let bg = 10 * n + 10;
        assert!(after[ring] - before[ring] > 0.01, "ring niet opgevuld");
        assert!(
            (after[bg] - before[bg]).abs() < 1e-3,
            "achtergrond veranderd"
        );
    }

    #[test]
    fn hdr_runs_and_scales_combine() {
        let img = field(192);
        let o = HdrOptions {
            stretch: MaskedStretchOptions {
                iterations: 10,
                target: 0.25,
            },
            ..Default::default()
        };
        let r = hdr(&img, &o);
        assert!(r
            .image
            .data
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        assert!(r.mask_mean > 0.0 && r.mask_mean < 0.2, "{}", r.mask_mean);
    }
}
