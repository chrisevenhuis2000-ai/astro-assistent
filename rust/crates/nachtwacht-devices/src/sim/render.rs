//! Het tekenen van een simulatorbeeld: sterren als Gaussische vlekjes (per pixel geïntegreerd),
//! hemelachtergrond, donkerstroom, hete pixels, ruis en de omzetting naar ADU.
//!
//! Het beeld wordt in stroken van [`BAND_ROWS`] rijen verdeeld over een paar threads. Elke rij
//! heeft zijn eigen toevalsreeks (afgeleid van het zaad en het rijnummer), dus de uitkomst hangt
//! niet af van het aantal threads.

use std::sync::OnceLock;

use super::scene::GlowJob;
use super::sky::{erf, mix, Rng};

const BAND_ROWS: usize = 32;

/// Eén Gaussisch vlekje (een ster, of een stukje van een sterspoor). Coördinaten in pixels van
/// het uitvoerbeeld; het midden van pixel (0, 0) is (0.0, 0.0).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spot {
    pub x: f64,
    pub y: f64,
    /// Totaal aantal elektronen (vóór de kleurweging).
    pub flux: f64,
    pub sigma: f64,
    /// Weging per kleurkanaal R, G, B (bij mono drie keer dezelfde waarde).
    pub w: [f32; 3],
}

/// Een onscherpe ster: het beeld van de opening (schijf met buitenstraal `r_out` en het gat
/// van de vangspiegel `r_in`), uitgesmeerd met de seeing (`sigma`). Het randverloop is de
/// eendimensionale benadering Φ((R − r)/σ) per rand; de helderheid wordt per ster numeriek
/// genormaliseerd op `flux`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Disk {
    pub x: f64,
    pub y: f64,
    pub flux: f64,
    pub r_out: f64,
    pub r_in: f64,
    pub sigma: f64,
    pub w: [f32; 3],
}

impl Disk {
    fn profile(&self, r: f64) -> f64 {
        let s = self.sigma.max(0.3);
        let edge = |rr: f64| cdf((rr - r) / s);
        edge(self.r_out)
            - if self.r_in > 0.0 {
                edge(self.r_in)
            } else {
                0.0
            }
    }

    /// ∫ 2πr·profiel dr (trapezium), voor de normalisatie.
    fn area(&self) -> f64 {
        let reach = self.r_out + 6.0 * self.sigma.max(0.3);
        let n = 400;
        let h = reach / n as f64;
        let mut a = 0.0;
        for i in 0..=n {
            let r = i as f64 * h;
            let f = 2.0 * std::f64::consts::PI * r * self.profile(r);
            a += if i == 0 || i == n { f / 2.0 } else { f };
        }
        (a * h).max(1e-9)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RenderJob {
    pub width: usize,
    pub height: usize,
    pub spots: Vec<Spot>,
    /// Onscherpe sterren als schijf of donut.
    pub disks: Vec<Disk>,
    /// Hemelachtergrond in elektronen per pixel, per kanaal.
    pub sky_e: [f64; 3],
    /// Donkerstroom in elektronen per pixel.
    pub dark_e: f64,
    /// Hete pixels (x, y, extra elektronen) in uitvoercoördinaten.
    pub hot: Vec<(usize, usize, f64)>,
    pub bias_adu: f64,
    pub gain_e_per_adu: f64,
    pub read_noise_e: f64,
    pub max_adu: u16,
    /// Bayer-patroon RGGB met deze verschuiving (x, y); `None` is mono.
    pub bayer: Option<(u8, u8)>,
    pub seed: u64,
    /// Flat-field in plaats van (naast) de achtergrond.
    pub flat: Option<FlatJob>,
    /// Vignettering en stof over de sterren en de achtergrond (`e` telt niet mee).
    pub shade: Option<FlatJob>,
    /// Nevels en melkwegstelsels.
    pub glow: Option<GlowJob>,
}

/// Een gelijkmatig verlicht vlak met vignettering en stofdonuts (uitvoercoördinaten).
#[derive(Debug, Clone)]
pub(crate) struct FlatJob {
    /// Elektronen per pixel in het midden, per kanaal.
    pub e: [f64; 3],
    pub centre: (f64, f64),
    /// Afstand midden–hoek in pixels.
    pub radius: f64,
    /// Zoveel minder licht in de hoek.
    pub vignetting: f64,
    /// (x, y, buitenstraal, binnenstraal, diepte) van de stofdonuts.
    pub dust: Vec<(f64, f64, f64, f64, f64)>,
}

impl FlatJob {
    /// Doorlaat op een plek (vignettering keer stof).
    fn gain(&self, x: f64, y: f64) -> f64 {
        let r2 = ((x - self.centre.0).powi(2) + (y - self.centre.1).powi(2))
            / (self.radius * self.radius).max(1.0);
        let mut g = 1.0 - self.vignetting * r2.min(1.5);
        for &(dx, dy, ro, ri, depth) in &self.dust {
            let r = (x - dx).hypot(y - dy);
            if r < ro && r > ri {
                g *= 1.0 - depth;
            } else if r <= ri {
                g *= 1.0 - 0.3 * depth;
            }
        }
        g.max(0.0)
    }
}

impl RenderJob {
    #[inline]
    fn channel(&self, x: usize, y: usize) -> usize {
        match self.bayer {
            None => 1,
            Some((ox, oy)) => {
                let (cx, cy) = ((x + ox as usize) & 1, (y + oy as usize) & 1);
                match (cy, cx) {
                    (0, 0) => 0,
                    (1, 1) => 2,
                    _ => 1,
                }
            }
        }
    }
}

/// Tabel met normaal verdeelde getallen; sneller dan Box-Muller per pixel.
fn gauss_table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        let mut r = Rng::new(0x005e_ed0f_9a55);
        (0..65_536).map(|_| r.gauss() as f32).collect()
    })
}

#[derive(Debug, Clone, Copy)]
struct Prepped {
    s: Spot,
    rad: f64,
}

pub(crate) fn render(job: &RenderJob) -> Vec<u16> {
    let (w, h) = (job.width, job.height);
    let mut out = vec![0u16; w * h];
    if w == 0 || h == 0 {
        return out;
    }
    let mut spots: Vec<Prepped> = job
        .spots
        .iter()
        .filter(|s| s.flux > 0.0 && s.x.is_finite() && s.y.is_finite())
        .map(|s| {
            let sigma = s.sigma.max(0.25);
            let peak = s.flux / (2.0 * std::f64::consts::PI * sigma * sigma).max(1.0);
            // tot waar het vlekje nog 0,2 e⁻ bijdraagt
            let rad = sigma * (2.0 * (peak / 0.2).max(1.0001).ln()).sqrt();
            Prepped {
                s: Spot { sigma, ..*s },
                rad: rad.clamp(1.5, 120.0),
            }
        })
        .filter(|p| {
            p.s.x + p.rad >= -0.5
                && p.s.x - p.rad <= w as f64 - 0.5
                && p.s.y + p.rad >= -0.5
                && p.s.y - p.rad <= h as f64 - 0.5
        })
        .collect();
    spots.sort_by(|a, b| a.s.y.total_cmp(&b.s.y));
    let max_rad = spots.iter().map(|p| p.rad).fold(0.0, f64::max);
    let mut hot = job.hot.clone();
    hot.sort_by_key(|p| p.1);
    let disks: Vec<(Disk, f64)> = job
        .disks
        .iter()
        .filter(|d| d.flux > 0.0 && d.x.is_finite() && d.y.is_finite())
        .map(|d| (*d, d.flux / d.area()))
        .collect();

    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8)
        .min(h.div_ceil(BAND_ROWS));
    let mut buckets: Vec<Vec<(usize, &mut [u16])>> = (0..threads).map(|_| Vec::new()).collect();
    for (i, chunk) in out.chunks_mut(BAND_ROWS * w).enumerate() {
        buckets[i % threads].push((i * BAND_ROWS, chunk));
    }
    let (spots, hot, disks) = (&spots[..], &hot[..], &disks[..]);
    std::thread::scope(|scope| {
        for bucket in buckets {
            scope.spawn(move || {
                let mut buf = vec![0f32; BAND_ROWS * w];
                for (y0, chunk) in bucket {
                    render_band(job, spots, max_rad, hot, disks, y0, chunk, &mut buf);
                }
            });
        }
    });
    out
}

#[inline]
fn cdf(u: f64) -> f64 {
    0.5 * (1.0 + erf(u * std::f64::consts::FRAC_1_SQRT_2))
}

#[allow(clippy::too_many_arguments)]
fn render_band(
    job: &RenderJob,
    spots: &[Prepped],
    max_rad: f64,
    hot: &[(usize, usize, f64)],
    disks: &[(Disk, f64)],
    y0: usize,
    chunk: &mut [u16],
    buf: &mut [f32],
) {
    let w = job.width;
    let rows = chunk.len() / w;
    let y1 = y0 + rows;
    let buf = &mut buf[..rows * w];
    buf.fill(0.0);

    // sterren
    let lo_y = y0 as f64 - max_rad - 1.0;
    let start = spots.partition_point(|p| p.s.y < lo_y);
    let mut ex: Vec<f64> = Vec::new();
    let mut ey: Vec<f64> = Vec::new();
    for p in &spots[start..] {
        let s = &p.s;
        if s.y - max_rad - 1.0 > y1 as f64 {
            break;
        }
        if s.y + p.rad < y0 as f64 - 0.5 || s.y - p.rad > y1 as f64 - 0.5 {
            continue;
        }
        let xa = (s.x - p.rad).floor().max(0.0) as usize;
        let xb = ((s.x + p.rad).ceil() as isize).min(w as isize - 1);
        let ya = ((s.y - p.rad).floor().max(y0 as f64)) as usize;
        let yb = ((s.y + p.rad).ceil() as isize).min(y1 as isize - 1);
        if xb < xa as isize || yb < ya as isize {
            continue;
        }
        let (xb, yb) = (xb as usize, yb as usize);
        ex.clear();
        ey.clear();
        let inv = 1.0 / s.sigma;
        let mut prev = cdf((xa as f64 - 0.5 - s.x) * inv);
        for i in xa..=xb {
            let next = cdf((i as f64 + 0.5 - s.x) * inv);
            ex.push(next - prev);
            prev = next;
        }
        let mut prev = cdf((ya as f64 - 0.5 - s.y) * inv);
        for j in ya..=yb {
            let next = cdf((j as f64 + 0.5 - s.y) * inv);
            ey.push((next - prev) * s.flux);
            prev = next;
        }
        for (jj, fy) in ey.iter().enumerate() {
            let j = ya + jj;
            let row = &mut buf[(j - y0) * w..(j - y0 + 1) * w];
            let w_even = s.w[job.channel(xa & !1, j)];
            let w_odd = s.w[job.channel(xa | 1, j)];
            for (ii, fx) in ex.iter().enumerate() {
                let i = xa + ii;
                let wt = if i & 1 == 0 { w_even } else { w_odd };
                row[i] += (fy * fx) as f32 * wt;
            }
        }
    }

    // onscherpe sterren (schijf of donut)
    for (d, k) in disks {
        let reach = d.r_out + 4.0 * d.sigma.max(0.3);
        if d.y + reach < y0 as f64 - 0.5 || d.y - reach > y1 as f64 - 0.5 {
            continue;
        }
        let xa = (d.x - reach).floor().max(0.0) as usize;
        let xb = ((d.x + reach).ceil() as isize).min(w as isize - 1);
        let ya = (d.y - reach).floor().max(y0 as f64) as usize;
        let yb = ((d.y + reach).ceil() as isize).min(y1 as isize - 1);
        if xb < xa as isize || yb < ya as isize {
            continue;
        }
        for j in ya..=yb as usize {
            let row = &mut buf[(j - y0) * w..(j - y0 + 1) * w];
            for (i, o) in row.iter_mut().enumerate().take(xb as usize + 1).skip(xa) {
                let r = (i as f64 - d.x).hypot(j as f64 - d.y);
                if r > reach {
                    continue;
                }
                let v = d.profile(r) * k;
                *o += v as f32 * d.w[job.channel(i, j)];
            }
        }
    }

    // nevels, en daarna de achtergrond met vignettering (die komt hieronder niet nog eens bij)
    if let Some(g) = &job.glow {
        for r in 0..rows {
            let y = y0 + r;
            g.add_row(y, &mut buf[r * w..(r + 1) * w], |x| job.channel(x, y));
        }
    }
    if let Some(f) = &job.shade {
        let sky = job.sky_e.map(|e| e as f32);
        for r in 0..rows {
            let y = y0 + r;
            for (x, o) in buf[r * w..(r + 1) * w].iter_mut().enumerate() {
                let s = sky[job.channel(x, y)];
                *o = (*o + s) * f.gain(x as f64, y as f64) as f32 - s;
            }
        }
    }

    // hete pixels
    let hs = hot.partition_point(|p| p.1 < y0);
    for &(x, y, e) in hot[hs..].iter().take_while(|p| p.1 < y1) {
        if x < w {
            buf[(y - y0) * w + x] += e as f32;
        }
    }

    // achtergrond, ruis en ADU
    let table = gauss_table();
    let rn2 = (job.read_noise_e * job.read_noise_e) as f32;
    let inv_gain = (1.0 / job.gain_e_per_adu) as f32;
    let bias = job.bias_adu as f32;
    let max = job.max_adu as f32;
    for r in 0..rows {
        let y = y0 + r;
        let mut rng = Rng::new(mix(
            job.seed ^ (y as u64 + 1).wrapping_mul(0xA24B_AED4_963E_E407)
        ));
        let base = [
            (job.sky_e[0] + job.dark_e) as f32,
            (job.sky_e[1] + job.dark_e) as f32,
            (job.sky_e[2] + job.dark_e) as f32,
        ];
        let b_even = base[job.channel(0, y)];
        let b_odd = base[job.channel(1, y)];
        let src = &buf[r * w..(r + 1) * w];
        let dst = &mut chunk[r * w..(r + 1) * w];
        let mut bits = 0u64;
        for (i, (d, s)) in dst.iter_mut().zip(src).enumerate() {
            if i & 3 == 0 {
                bits = rng.next_u64();
            }
            let g = table[((bits >> ((i & 3) * 16)) & 0xffff) as usize];
            let mut mean = s + if i & 1 == 0 { b_even } else { b_odd };
            if let Some(f) = &job.flat {
                mean += (f.e[job.channel(i, y)] * f.gain(i as f64, y as f64)) as f32;
            }
            let e = mean + (mean.max(0.0) + rn2).sqrt() * g;
            let adu = bias + e * inv_gain;
            *d = adu.round().clamp(0.0, max) as u16;
        }
    }
}
