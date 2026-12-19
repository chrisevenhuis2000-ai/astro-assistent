//! Multiscale median transform (MMT): ruisreductie en verscherpen zonder ringing.
//!
//! Bron: J.-L. Starck, F. Murtagh & J. Fadili, *Sparse Image and Signal Processing* (2010),
//! en de PixInsight-tutorials van Juan Conejero over MMT-ruisreductie en -verscherpen
//! (openbaar). Eigen implementatie:
//! * `c₀ = beeld`, `c_{j+1} = mediaan(c_j)` over een schijf met straal 2^j, `w_j = c_j − c_{j+1}`;
//!   het beeld is precies `Σ w_j + residu`.
//! * Schijfvormig venster (isotroop, geen blokjes). Voor stralen boven 4 wordt de schijf op
//!   een grover rooster bemonsterd (stap 2^(j−2)), zodat elke mediaan hoogstens ~50 punten
//!   heeft; dat houdt een 20 MP-beeld binnen seconden. Dat is een eigen versnelling.
//! * Ruisreductie per laag: de ruis σ van het beeld komt uit de fijnste laag, de ruis per
//!   laag σ_j = σ · (RMS van die laag bij witte ruis, één keer gesimuleerd, zoals Starck &
//!   Murtagh voor wavelets); coëfficiënten onder `k·σ_j` worden met
//!   `(1 − sterkte)` vermenigvuldigd, met een zachte overgang tussen ¾kσ en kσ tegen "zout".
//! * Verscherpen: lagen met `(1 + versterking)` vermenigvuldigen. Omdat een mediaan geen
//!   overshoot heeft bij een stap, geeft dat (bijna) geen donkere/lichte randen.
//! * Kleurbeelden: helderheid (gemiddelde) en kleurverschil apart; kleurruis mag veel
//!   harder weg dan helderheidsruis.

use crate::image::Image;
use crate::par;

/// Punten van de schijf voor laag `j`.
fn footprint(j: usize) -> Vec<(isize, isize)> {
    let r = 1isize << j;
    let step = if j <= 2 { 1 } else { 1isize << (j - 2) };
    let mut out = vec![];
    let mut dy = -r;
    while dy <= r {
        let mut dx = -r;
        while dx <= r {
            if dx * dx + dy * dy <= r * r {
                out.push((dx, dy));
            }
            dx += step;
        }
        dy += step;
    }
    out
}

/// Volgorde-sleutel van een f32 die precies `f32::total_cmp` volgt (en terug te rekenen
/// is): mediaan op gehele getallen geeft dezelfde waarde, maar is sneller.
#[inline]
fn key(v: f32) -> u32 {
    let b = v.to_bits();
    if b >> 31 == 1 {
        !b
    } else {
        b | 0x8000_0000
    }
}

#[inline]
fn unkey(k: u32) -> f32 {
    f32::from_bits(if k >> 31 == 1 { k ^ 0x8000_0000 } else { !k })
}

/// Spiegelen aan de rand (zoals altijd: eerst spiegelen, dan binnen het beeld houden).
#[inline]
fn mirror(v: isize, n: usize) -> usize {
    let mut v = v;
    if v < 0 {
        v = -v;
    }
    if v >= n as isize {
        v = 2 * (n as isize - 1) - v;
    }
    v.clamp(0, n as isize - 1) as usize
}

/// Element met rang `mid` (in `total_cmp`-volgorde) van `buf`, met `pv` als eerste gok (de
/// mediaan van de buurpixel): eerst tellen hoeveel er onder en op `pv` liggen, dan alleen in
/// het deel aan de goede kant verder zoeken. Altijd precies het element met die rang.
#[inline]
fn select_near(buf: &[u32], mid: usize, pv: u32, tmp: &mut [u32]) -> u32 {
    let (mut lt, mut le) = (0usize, 0usize);
    for &v in buf {
        lt += (v < pv) as usize;
        le += (v <= pv) as usize;
    }
    if lt <= mid && mid < le {
        return pv;
    }
    let mut n = 0;
    if mid < lt {
        for &v in buf {
            tmp[n] = v;
            n += (v < pv) as usize;
        }
        *tmp[..n].select_nth_unstable(mid).1
    } else {
        for &v in buf {
            tmp[n] = v;
            n += (v > pv) as usize;
        }
        *tmp[..n].select_nth_unstable(mid - le).1
    }
}

fn median_disk(p: &[f32], w: usize, h: usize, j: usize) -> Vec<f32> {
    let fp = footprint(j);
    let r = 1usize << j;
    let step = if j <= 2 { 1 } else { 1usize << (j - 2) };
    let mid = fp.len() / 2;
    let keys: Vec<u32> = par::map_slice(p, |v| key(*v));
    let offs: Vec<isize> = fp.iter().map(|(dx, dy)| dy * w as isize + dx).collect();
    par::fill(w * h, par::band_rows(w) * w, |i0, part: &mut [f32]| {
        let mut buf = vec![0u32; fp.len()];
        let mut tmp = vec![0u32; fp.len()];
        let y0 = i0 / w;
        for (ry, row) in part.chunks_mut(w).enumerate() {
            let y = y0 + ry;
            let inner_y = y >= r && y + r < h;
            for x in 0..w {
                let i = y * w + x;
                if inner_y && x >= r && x + r < w {
                    for (b, off) in buf.iter_mut().zip(&offs) {
                        *b = keys[(i as isize + off) as usize];
                    }
                } else {
                    for (b, (dx, dy)) in buf.iter_mut().zip(&fp) {
                        let xx = mirror(x as isize + dx, w);
                        let yy = mirror(y as isize + dy, h);
                        *b = keys[yy * w + xx];
                    }
                }
                // gok: de mediaan van de pixel `stap` eerder (zelfde roosterpunten verschoven)
                let m = if x >= step {
                    select_near(&buf, mid, key(row[x - step]), &mut tmp)
                } else {
                    *buf.select_nth_unstable(mid).1
                };
                row[x] = unkey(m);
            }
        }
    })
}

/// Ontbind een vlak in `layers` detaillagen plus residu.
pub fn decompose(p: &[f32], w: usize, h: usize, layers: usize) -> (Vec<Vec<f32>>, Vec<f32>) {
    let mut c = p.to_vec();
    let mut out = Vec::with_capacity(layers);
    for j in 0..layers {
        let next = median_disk(&c, w, h, j);
        out.push(par::fill(c.len(), par::CHUNK, |i0, part: &mut [f32]| {
            for ((o, a), b) in part.iter_mut().zip(&c[i0..]).zip(&next[i0..]) {
                *o = a - b;
            }
        }));
        c = next;
    }
    (out, c)
}

/// Ruis per laag voor witte ruis met σ = 1: (MAD-σ, RMS) per laag, één keer gesimuleerd
/// (zoals Starck & Murtagh voor wavelets doen). De lagen van een mediaantransformatie
/// hebben zware staarten, dus de RMS ligt ruim boven de MAD-σ; de drempel rekent met de RMS.
fn unit_noise(layers: usize) -> Vec<(f32, f32)> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    let all = CACHE.get_or_init(|| {
        let n = 256;
        let mut x = 0x9e3779b97f4a7c15u64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 11) as f64 / (1u64 << 53) as f64
        };
        // Box-Muller
        let p: Vec<f32> = (0..n * n)
            .map(|_| {
                let (u, v) = (next().max(1e-12), next());
                ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32
            })
            .collect();
        let (ws, _) = decompose(&p, n, n, 8);
        ws.iter()
            .map(|l| {
                let rms = (l.iter().map(|v| v * v).sum::<f32>() / l.len() as f32).sqrt();
                (crate::stats::sigma_mad(l), rms)
            })
            .collect()
    });
    (0..layers).map(|j| all[j.min(all.len() - 1)]).collect()
}

/// Ruis (σ) van het beeld, geschat uit de fijnste laag.
pub fn noise_sigma(w0: &[f32]) -> f32 {
    crate::stats::sigma_mad(w0) / unit_noise(1)[0].0
}

/// Instellingen per laag.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layer {
    /// Drempel in σ (0 = geen ruisreductie op deze laag).
    pub threshold: f32,
    /// 1 = ruis helemaal weg, 0,5 = half.
    pub amount: f32,
    /// Versterking: 0 = gelijk, 0,3 = 30 % meer detail.
    pub bias: f32,
}

impl Layer {
    pub const OFF: Self = Self {
        threshold: 0.0,
        amount: 1.0,
        bias: 0.0,
    };
}

/// Ruisreductie en/of verscherpen van één vlak. `mask` (0..1, optioneel): 1 = volle werking,
/// 0 = laat ongemoeid.
pub fn process_plane(
    p: &[f32],
    w: usize,
    h: usize,
    layers: &[Layer],
    mask: Option<&[f32]>,
) -> Vec<f32> {
    let (ws, res) = decompose(p, w, h, layers.len());
    let unit = unit_noise(layers.len());
    let noise = ws.first().map_or(0.0, |w0| noise_sigma(w0));
    let mut out = res;
    // per laag de drempels; daarna per pixel alle lagen in dezelfde volgorde optellen
    let per_layer: Vec<(f32, f32, &Layer)> = layers
        .iter()
        .enumerate()
        .map(|(j, l)| {
            // verwachte ruis in deze laag (RMS), niet de MAD van de laag zelf
            let sigma = noise * unit[j].1;
            (0.75 * l.threshold * sigma, l.threshold * sigma, l)
        })
        .collect();
    par::chunks_mut(&mut out, par::CHUNK, |i0, part| {
        for (wj, &(lo, hi, l)) in ws.iter().zip(&per_layer) {
            for (k, (o, v)) in part.iter_mut().zip(&wj[i0..]).enumerate() {
                let m = mask.map_or(1.0, |m| m[i0 + k]);
                let a = v.abs();
                // weging: 0 = ruis, 1 = signaal (zachte overgang tussen ¾kσ en kσ)
                let keep = if l.threshold <= 0.0 || a >= hi {
                    1.0
                } else if a <= lo {
                    0.0
                } else {
                    (a - lo) / (hi - lo)
                };
                let factor_noise = 1.0 - l.amount;
                let f = keep * (1.0 + l.bias) + (1.0 - keep) * factor_noise;
                // masker mengt tussen ongewijzigd (1) en bewerkt (f)
                *o += v * (1.0 + m * (f - 1.0));
            }
        }
    });
    out
}

/// Standaard ruisreductie voor de helderheid: 5 lagen, drempels 3 / 2,5 / 2 / 1,5 / 1 σ.
pub fn default_luminance() -> Vec<Layer> {
    [3.0, 2.5, 2.0, 1.5, 1.0]
        .iter()
        .map(|t| Layer {
            threshold: *t,
            amount: 0.95,
            bias: 0.0,
        })
        .collect()
}

/// Standaard voor kleurruis: 5 lagen, harder.
pub fn default_chrominance() -> Vec<Layer> {
    [5.0, 4.0, 3.5, 3.0, 2.5]
        .iter()
        .map(|t| Layer {
            threshold: *t,
            amount: 1.0,
            bias: 0.0,
        })
        .collect()
}

/// Masker uit de helderheid: 0 in de achtergrond, 1 vanaf `k` σ erboven (lineair ertussen).
pub fn signal_mask(lum: &[f32], k: f32) -> Vec<f32> {
    let (med, mad) = crate::stats::median_mad(lum);
    let s = (1.4826 * mad).max(1e-9);
    lum.iter()
        .map(|v| ((v - med) / (k * s)).clamp(0.0, 1.0))
        .collect()
}

/// Ruisreductie op een (kleur)beeld: helderheid met `lum`, kleurverschil met `chroma`.
/// `protect_signal`: heldere delen (sterren, nevelkern) minder aanpakken.
pub fn denoise(img: &Image, lum: &[Layer], chroma: &[Layer], protect_signal: bool) -> Image {
    let (w, h) = (img.width, img.height);
    let y = crate::stars::luminance(img);
    let mask = protect_signal.then(|| {
        signal_mask(&y, 10.0)
            .into_iter()
            .map(|m| 1.0 - 0.7 * m)
            .collect::<Vec<f32>>()
    });
    let y2 = process_plane(&y, w, h, lum, mask.as_deref());
    let mut out = img.clone();
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        if img.channels == 1 {
            dst.copy_from_slice(&y2);
            continue;
        }
        let diff: Vec<f32> = src.iter().zip(&y).map(|(v, l)| v - l).collect();
        let diff2 = if chroma.is_empty() {
            diff
        } else {
            process_plane(&diff, w, h, chroma, None)
        };
        for (i, d) in dst.iter_mut().enumerate() {
            *d = y2[i] + diff2[i];
        }
    }
    out
}

/// Verscherpen op de helderheid: `gains[j]` per laag (bv. [0, 0,3, 0,2, 0]); alleen waar
/// signaal is (de achtergrondruis wordt niet versterkt).
pub fn sharpen(img: &Image, gains: &[f32]) -> Image {
    let (w, h) = (img.width, img.height);
    let y = crate::stars::luminance(img);
    let mask = signal_mask(&y, 5.0);
    let layers: Vec<Layer> = gains
        .iter()
        .map(|g| Layer {
            threshold: 0.0,
            amount: 0.0,
            bias: *g,
        })
        .collect();
    let y2 = process_plane(&y, w, h, &layers, Some(&mask));
    let mut out = img.clone();
    for c in 0..img.channels {
        for (d, (a, b)) in out.plane_mut(c).iter_mut().zip(y2.iter().zip(&y)) {
            *d += a - b;
        }
    }
    out
}

/// Testbeeld uit Conejero's vergelijking van ruisreductie: twee vierkanten met
/// tegengestelde gradiënten (scherpe randen naast gladde verlopen).
pub fn double_gradient(n: usize) -> Vec<f32> {
    let mut out = vec![0f32; n * n];
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / (n - 1) as f32, y as f32 / (n - 1) as f32);
            let outer = !(0.25..=0.75).contains(&fx) || !(0.25..=0.75).contains(&fy);
            out[y * n + x] = if outer { fx } else { 1.0 - 2.0 * (fx - 0.25) };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::gauss;

    fn rmse(a: &[f32], b: &[f32]) -> f32 {
        (a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
    }

    /// De oorspronkelijke mediaan (tot 0.21), om de snellere versies tegen te toetsen.
    fn median_disk_old(p: &[f32], w: usize, h: usize, j: usize) -> Vec<f32> {
        let fp = footprint(j);
        let mut out = vec![0f32; w * h];
        let threads = std::thread::available_parallelism()
            .map(|t| t.get())
            .unwrap_or(4);
        let rows_per = h.div_ceil(threads).max(1);
        std::thread::scope(|sc| {
            for (k, part) in out.chunks_mut(rows_per * w).enumerate() {
                let fp = &fp;
                sc.spawn(move || {
                    let mut buf = vec![0f32; fp.len()];
                    for (i, o) in part.iter_mut().enumerate() {
                        let (x, y) = ((i % w) as isize, (k * rows_per + i / w) as isize);
                        for (b, (dx, dy)) in buf.iter_mut().zip(fp) {
                            // spiegelen aan de rand
                            let mut xx = x + dx;
                            let mut yy = y + dy;
                            if xx < 0 {
                                xx = -xx;
                            }
                            if yy < 0 {
                                yy = -yy;
                            }
                            if xx >= w as isize {
                                xx = 2 * (w as isize - 1) - xx;
                            }
                            if yy >= h as isize {
                                yy = 2 * (h as isize - 1) - yy;
                            }
                            let xx = xx.clamp(0, w as isize - 1) as usize;
                            let yy = yy.clamp(0, h as isize - 1) as usize;
                            *b = p[yy * w + xx];
                        }
                        let mid = buf.len() / 2;
                        *o = *buf.select_nth_unstable_by(mid, f32::total_cmp).1;
                    }
                });
            }
        });
        out
    }

    #[test]
    fn fast_median_equals_original_for_any_threads() {
        for (w, h) in [(97usize, 61usize), (300, 40), (7, 5), (40, 300)] {
            let mut p: Vec<f32> = (0..w * h).map(|i| 0.3 + 0.1 * gauss(i, 11)).collect();
            // gelijke waarden, nullen met teken en uitschieters
            for i in (0..p.len()).step_by(13) {
                p[i] = 0.25;
            }
            p[3] = -0.0;
            p[4] = 0.0;
            p[w + 1] = 5.0;
            for j in 0..6 {
                let want = median_disk_old(&p, w, h, j);
                for t in [1, 2, 4] {
                    let got = crate::par::with_threads(t, || median_disk(&p, w, h, j));
                    let same = got
                        .iter()
                        .zip(&want)
                        .all(|(a, b)| a.to_bits() == b.to_bits());
                    assert!(same, "{w}×{h}, laag {j}, {t} threads");
                }
            }
        }
    }

    #[test]
    fn decomposition_is_exact() {
        let (w, h) = (64, 48);
        let p: Vec<f32> = (0..w * h).map(|i| 0.3 + 0.1 * gauss(i, 4)).collect();
        let (ws, res) = decompose(&p, w, h, 5);
        let back = process_plane(&p, w, h, &[Layer::OFF; 5], None);
        for i in 0..w * h {
            let s: f32 = ws.iter().map(|l| l[i]).sum::<f32>() + res[i];
            assert!((s - p[i]).abs() < 1e-5);
            assert!((back[i] - p[i]).abs() < 1e-5);
        }
        assert_eq!(footprint(0).len(), 5);
        assert_eq!(footprint(1).len(), 13);
        assert!(footprint(6).len() <= 60);
    }

    #[test]
    fn denoise_test_images() {
        // dubbele gradiënt met uniforme ruis (spec 07)
        let n = 192;
        let clean = double_gradient(n);
        let noisy: Vec<f32> = clean
            .iter()
            .enumerate()
            .map(|(i, v)| v + 0.05 * gauss(i, 8))
            .collect();
        let den = process_plane(&noisy, n, n, &default_luminance(), None);
        let (before, after) = (rmse(&noisy, &clean), rmse(&den, &clean));
        // MMT is hier bewust niet sterk (gladde verlopen en hoeken, zie Conejero's vergelijking)
        assert!(
            after < 0.75 * before,
            "dubbele gradiënt: {before} -> {after}"
        );
        // nevelachtig signaal met sterren: sterren blijven, ruis gaat omlaag
        let (w, h) = (200, 160);
        let mut sky: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                0.1 + 0.08 * (-((x - 90.0).powi(2) + (y - 70.0).powi(2)) / 1800.0).exp()
                    + 0.03 * (-((x - 150.0).powi(2) + (y - 110.0).powi(2)) / 400.0).exp()
            })
            .collect();
        for (x, y) in [(40.0, 40.0), (120.0, 50.0), (170.0, 140.0)] {
            crate::stars::add_gaussian(&mut sky, w, h, x, y, 0.4, 2.6);
        }
        let noisy: Vec<f32> = sky
            .iter()
            .enumerate()
            .map(|(i, v)| v + 0.01 * gauss(i, 9))
            .collect();
        let img = Image {
            width: w,
            height: h,
            channels: 1,
            data: noisy.clone(),
        };
        let den = denoise(&img, &default_luminance(), &[], true);
        let (before, after) = (rmse(&noisy, &sky), rmse(&den.data, &sky));
        assert!(after < 0.6 * before, "nevel: {before} -> {after}");
        let peak = den.data[40 * w + 40];
        assert!(peak > 0.45, "ster gedempt: {peak}");
        // verschilbeeld zonder structuur: ster en nevel niet in (origineel − resultaat)
        let diff_star: f32 = (-3isize..=3)
            .flat_map(|d| {
                let (wi, c) = (w as isize, 40isize);
                [(c + d) * wi + c, c * wi + c + d]
            })
            .map(|i| (noisy[i as usize] - den.data[i as usize]).abs())
            .sum::<f32>()
            / 14.0;
        assert!(diff_star < 0.03, "ster in verschilbeeld: {diff_star}");
    }

    #[test]
    fn chroma_noise_goes_harder_than_luminance() {
        let (w, h) = (96, 96);
        let mut img = Image::new(w, h, 3);
        for c in 0..3 {
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                *v = 0.2 + 0.02 * gauss(i, 20 + c as u64);
            }
        }
        let den = denoise(&img, &default_luminance(), &default_chrominance(), false);
        let chroma_sd = |im: &Image| {
            let d: Vec<f32> = (0..w * h)
                .map(|i| im.plane(0)[i] - im.plane(2)[i])
                .collect();
            crate::stats::sigma_mad(&d)
        };
        assert!(
            chroma_sd(&den) < 0.25 * chroma_sd(&img),
            "{} {}",
            chroma_sd(&img),
            chroma_sd(&den)
        );
    }

    #[test]
    fn mmt_sharpening_has_less_ringing_than_unsharp_mask() {
        // klein detail (filament/ster) op een vlakke achtergrond: een mediaan houdt een
        // monotone rand intact, dus verscherpen werkt op kleine structuren
        let (w, h) = (80, 80);
        let mut base = vec![0.2f32; w * h];
        crate::stars::add_gaussian(&mut base, w, h, 40.0, 40.0, 0.3, 5.0);
        let layers = [
            Layer {
                threshold: 0.0,
                amount: 0.0,
                bias: 0.0,
            },
            Layer {
                threshold: 0.0,
                amount: 0.0,
                bias: 0.8,
            },
            Layer {
                threshold: 0.0,
                amount: 0.0,
                bias: 0.6,
            },
        ];
        let mmt = process_plane(&base, w, h, &layers, None);
        // unsharp mask met box-blur van vergelijkbare schaal
        let r = 4isize;
        let blur: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let mut s = 0f32;
                for dy in -r..=r {
                    for dx in -r..=r {
                        let xx = (x + dx).clamp(0, w as isize - 1) as usize;
                        let yy = (y + dy).clamp(0, h as isize - 1) as usize;
                        s += base[yy * w + xx];
                    }
                }
                s / ((2 * r + 1) * (2 * r + 1)) as f32
            })
            .collect();
        let usm: Vec<f32> = base
            .iter()
            .zip(&blur)
            .map(|(v, b)| v + 1.0 * (v - b))
            .collect();
        let peak = |v: &[f32]| v[40 * w + 40];
        let under = |v: &[f32]| (0.2 - v.iter().copied().fold(f32::MAX, f32::min)).max(0.0);
        assert!(
            peak(&mmt) > peak(&base) + 0.02,
            "niet scherper: {} -> {}",
            peak(&base),
            peak(&mmt)
        );
        let (gain_mmt, gain_usm) = (peak(&mmt) - peak(&base), peak(&usm) - peak(&base));
        // donkere ring rond het detail, per eenheid winst
        assert!(
            under(&mmt) / gain_mmt < 0.5 * under(&usm) / gain_usm,
            "ringing mmt {} usm {}",
            under(&mmt) / gain_mmt,
            under(&usm) / gain_usm
        );
    }
}
