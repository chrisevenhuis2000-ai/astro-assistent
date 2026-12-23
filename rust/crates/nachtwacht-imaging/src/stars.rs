//! Sterren vinden: positie (zwaartepunt), helderheid, FWHM en rondheid.
//!
//! Eigen implementatie van de gangbare aanpak uit de literatuur (P. B. Stetson, *DAOPHOT*,
//! PASP 99, 1987; E. Bertin & S. Arnouts, *SExtractor*, A&AS 117, 1996):
//! 1. achtergrond per vak van 64 px (mediaan), bilineair geïnterpoleerd, en ruis via de MAD;
//! 2. licht gladstrijken (3×3) en lokale maxima boven drempel × σ zoeken;
//! 3. per maximum het zwaartepunt en de tweede momenten binnen een straal die met de ster
//!    meegroeit; FWHM = 2,3548 · √((λ₁ + λ₂)/2) en rondheid = √(λ₂/λ₁);
//! 4. wegwerpen wat geen ster is: hete pixels (FWHM < [`DetectOptions::min_fwhm`], standaard
//!    1), langgerekt (rondheid < 0,5), verzadigd, of te dicht bij de rand.

use crate::image::Image;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    pub x: f32,
    pub y: f32,
    /// Som boven de achtergrond.
    pub flux: f32,
    /// Hoogste waarde boven de achtergrond.
    pub peak: f32,
    pub fwhm: f32,
    /// 1 = rond, 0 = streep.
    pub roundness: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct DetectOptions {
    /// Drempel in σ boven de achtergrond (op het gladgestreken beeld).
    pub threshold: f32,
    /// Hoogstens zoveel sterren (helderste eerst).
    pub max_stars: usize,
    /// Scherpere bronnen (FWHM in pixels) gelden als hete pixel. 1 is goed voor beelden waarin
    /// sterren een paar pixels groot zijn; in een onderbemonsterd beeld (sterren van ongeveer
    /// één pixel) valt dan een willekeurig deel van de echte sterren weg, al naar gelang waar
    /// ze binnen een pixel vallen. Wie ook zulke sterren nodig heeft (de plate solver), zet
    /// hem op 0 en kiest zelf.
    pub min_fwhm: f32,
}

impl Default for DetectOptions {
    fn default() -> Self {
        Self {
            threshold: 5.0,
            max_stars: 500,
            min_fwhm: 1.0,
        }
    }
}

/// Helderheid voor de detectie: gemiddelde van de kanalen.
pub fn luminance(img: &Image) -> Vec<f32> {
    if img.channels == 1 {
        return img.data.clone();
    }
    let n = img.plane_len();
    let mut out = vec![0f32; n];
    let nc = img.channels as f32;
    crate::par::chunks_mut(&mut out, crate::par::CHUNK, |i0, part| {
        // per pixel 0 + v₀/n + v₁/n + ... (zelfde volgorde als voorheen), één keer schrijven
        for (k, o) in part.iter_mut().enumerate() {
            let mut s = 0f32;
            for c in 0..img.channels {
                s += img.data[c * n + i0 + k] / nc;
            }
            *o = s;
        }
    });
    out
}

/// Achtergrondmodel: mediaan per vak, bilineair tussen de vakmiddens.
pub fn background(p: &[f32], w: usize, h: usize, cell: usize) -> Vec<f32> {
    let gx = w.div_ceil(cell).max(1);
    let gy = h.div_ceil(cell).max(1);
    let mut grid = vec![0f32; gx * gy];
    crate::par::chunks_mut_work(&mut grid, gx, w * h / 4, |k0, row| {
        let j = k0 / gx;
        let mut buf = Vec::with_capacity(cell * cell);
        for (i, g) in row.iter_mut().enumerate() {
            buf.clear();
            for y in (j * cell..((j + 1) * cell).min(h)).step_by(2) {
                for x in (i * cell..((i + 1) * cell).min(w)).step_by(2) {
                    buf.push(p[y * w + x]);
                }
            }
            *g = crate::stats::median(&buf);
        }
    });
    // vakken met nevels/sterren gladder maken: mediaan over 3×3 vakken
    let g2: Vec<f32> = (0..gx * gy)
        .map(|k| {
            let (i, j) = ((k % gx) as isize, (k / gx) as isize);
            let mut v = vec![];
            for dj in -1..=1 {
                for di in -1..=1 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < gx && (b as usize) < gy {
                        v.push(grid[b as usize * gx + a as usize]);
                    }
                }
            }
            crate::stats::median(&v)
        })
        .collect();
    let mut out = vec![0f32; w * h];
    let c = cell as f32;
    crate::par::rows_mut(&mut out, w, crate::par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            let y = y0 + r;
            let fy = ((y as f32 + 0.5) / c - 0.5).clamp(0.0, (gy - 1) as f32);
            let (j0, ty) = (fy.floor() as usize, fy.fract());
            let j1 = (j0 + 1).min(gy - 1);
            for (x, o) in row.iter_mut().enumerate() {
                let fx = ((x as f32 + 0.5) / c - 0.5).clamp(0.0, (gx - 1) as f32);
                let (i0, tx) = (fx.floor() as usize, fx.fract());
                let i1 = (i0 + 1).min(gx - 1);
                let a = g2[j0 * gx + i0] * (1.0 - tx) + g2[j0 * gx + i1] * tx;
                let b = g2[j1 * gx + i0] * (1.0 - tx) + g2[j1 * gx + i1] * tx;
                *o = a * (1.0 - ty) + b * ty;
            }
        }
    });
    out
}

/// Sterren in een vlak (`w × h`), helderste eerst.
pub fn detect(p: &[f32], w: usize, h: usize, o: &DetectOptions) -> Vec<Star> {
    if w < 16 || h < 16 {
        return vec![];
    }
    let bg = background(p, w, h, 64);
    let res: Vec<f32> = crate::par::fill(w * h, crate::par::CHUNK, |i0, part: &mut [f32]| {
        for ((o, v), b) in part.iter_mut().zip(&p[i0..]).zip(&bg[i0..]) {
            *o = v - b;
        }
    });
    drop(bg);
    let sigma = crate::stats::sigma_mad(&res).max(1e-9);
    // grootste waarde: max is onafhankelijk van de volgorde
    let sat = crate::par::map_ranges(p.len(), crate::par::CHUNK, |r| {
        p[r].iter().copied().fold(f32::MIN, f32::max)
    })
    .into_iter()
    .fold(f32::MIN, f32::max);
    // 3×3 binomiaal gladstrijken; ruis daalt met factor ≈ 0,375
    let mut sm = vec![0f32; w * h];
    crate::par::rows_mut(&mut sm, w, crate::par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            let y = y0 + r;
            if y == 0 || y + 1 >= h {
                continue;
            }
            for (x, o) in row.iter_mut().enumerate().take(w - 1).skip(1) {
                let i = y * w + x;
                let r = |d: isize| res[(i as isize + d) as usize];
                let wi = w as isize;
                *o = (4.0 * r(0)
                    + 2.0 * (r(-1) + r(1) + r(-wi) + r(wi))
                    + r(-wi - 1)
                    + r(-wi + 1)
                    + r(wi - 1)
                    + r(wi + 1))
                    / 16.0;
            }
        }
    });
    let thr = o.threshold * 0.375 * sigma;
    const M: usize = 6;
    // per band van rijen, in vaste volgorde: dezelfde lijst als rij voor rij
    let band = 32;
    let ys = M..h - M;
    let parts: Vec<Vec<Star>> = crate::par::map(ys.len().div_ceil(band), w * h, |k| {
        let mut found = vec![];
        let ya = M + k * band;
        let yb = (ya + band).min(h - M);
        for y in ya..yb {
            for x in M..w - M {
                let v = sm[y * w + x];
                if v < thr {
                    continue;
                }
                // lokaal maximum in 5×5 (bij gelijke waarden telt de eerste)
                let mut is_max = true;
                'win: for dy in -2isize..=2 {
                    for dx in -2isize..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let u = sm[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
                        if u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0))) {
                            is_max = false;
                            break 'win;
                        }
                    }
                }
                if !is_max {
                    continue;
                }
                if p[y * w + x] >= 0.98 * sat && sat > 0.0 {
                    continue; // verzadigd: positie onbetrouwbaar
                }
                if let Some(s) = measure_rough(&res, w, h, x, y, sigma) {
                    found.push(s);
                }
            }
        }
        found
    });
    // Helderste eerst (stabiel: bij gelijke flux de volgorde van het beeld). De flux komt uit
    // de ruwe meting; het verfijnen gebeurt pas hieronder, in porties en alleen tot er
    // `max_stars` zijn. Een beeld met duizenden kandidaten verfijnt er zo maar een paar
    // honderd. De uitkomst is gelijk aan eerst alles verfijnen en dan kiezen.
    let mut rough: Vec<Star> = parts.into_iter().flatten().collect();
    rough.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    // dubbele detecties van één ster weg (binnen 2 px)
    let mut out: Vec<Star> = vec![];
    let batch = REFINE_BATCH.max(o.max_stars.min(rough.len()) / 4);
    'all: for part in rough.chunks(batch) {
        let refined: Vec<Option<Star>> = crate::par::map(part.len(), part.len() * 2000, |i| {
            refine(&res, w, h, part[i], o.min_fwhm)
        });
        for s in refined.into_iter().flatten() {
            if out
                .iter()
                .all(|t| (t.x - s.x).powi(2) + (t.y - s.y).powi(2) > 4.0)
            {
                out.push(s);
                if out.len() >= o.max_stars {
                    break 'all;
                }
            }
        }
    }
    out
}

/// Zoveel kandidaten worden minstens tegelijk verfijnd (parallel).
const REFINE_BATCH: usize = 256;

/// Eerste deel van de meting: zwaartepunt, flux en ruwe vorm met momenten boven 1σ.
fn measure_rough(res: &[f32], w: usize, h: usize, x: usize, y: usize, sigma: f32) -> Option<Star> {
    let peak = res[y * w + x];
    let (mut cx, mut cy) = (x as f32, y as f32);
    let mut r = 3.0f32;
    let mut out = None;
    for _ in 0..3 {
        let ri = r.ceil() as isize;
        let (x0, y0) = (cx.round() as isize, cy.round() as isize);
        if x0 - ri < 0 || y0 - ri < 0 || x0 + ri >= w as isize || y0 + ri >= h as isize {
            return None;
        }
        let (mut s, mut sx, mut sy) = (0f64, 0f64, 0f64);
        let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
        for yy in y0 - ri..=y0 + ri {
            for xx in x0 - ri..=x0 + ri {
                let (dx, dy) = (xx as f32 - cx, yy as f32 - cy);
                if dx * dx + dy * dy > r * r {
                    continue;
                }
                let v = res[yy as usize * w + xx as usize];
                // alleen echt signaal; zwakke staarten sturen de momenten niet
                if v <= sigma {
                    continue;
                }
                let v = v as f64;
                s += v;
                sx += v * xx as f64;
                sy += v * yy as f64;
                sxx += v * (xx as f64) * (xx as f64);
                syy += v * (yy as f64) * (yy as f64);
                sxy += v * (xx as f64) * (yy as f64);
            }
        }
        if s <= 0.0 {
            return None;
        }
        let (mx, my) = (sx / s, sy / s);
        let vxx = (sxx / s - mx * mx).max(0.0);
        let vyy = (syy / s - my * my).max(0.0);
        let vxy = sxy / s - mx * my;
        let tr = vxx + vyy;
        let det = (tr * tr / 4.0 - (vxx * vyy - vxy * vxy)).max(0.0).sqrt();
        let (l1, l2) = (tr / 2.0 + det, (tr / 2.0 - det).max(0.0));
        // tweede momenten van een afgekapte Gauss onderschatten σ²; correctie voor
        // een drempel op 1σ ruis is klein, dus we laten hem weg (relatief gebruik)
        let fwhm = 2.3548 * ((l1 + l2) / 2.0).sqrt();
        cx = mx as f32;
        cy = my as f32;
        out = Some(Star {
            x: cx,
            y: cy,
            flux: s as f32,
            peak,
            fwhm: fwhm as f32,
            roundness: if l1 > 0.0 {
                (l2 / l1).sqrt() as f32
            } else {
                0.0
            },
        });
        r = (1.5 * fwhm as f32).clamp(3.0, 20.0);
    }
    out
}

/// Tweede deel van de meting: positie en vorm met een Gaussisch venster rond de ruwe meting
/// van [`measure_rough`]. Het duurste deel van het zoeken (een `exp` per pixel, tot acht
/// rondes), daarom alleen voor de sterren die er echt toe doen (zie [`detect`]).
fn refine(res: &[f32], w: usize, h: usize, rough: Star, min_fwhm: f32) -> Option<Star> {
    // verfijnen met een Gaussisch venster (zoals "windowed" posities in SExtractor): geen
    // drempel, dus geen vertekening bij zwakke sterren. Bij een Gauss met variantie s² en
    // een venster met variantie v² meet je s²v²/(s² + v²); dat terugrekenen geeft s².
    let mut s2 = ((rough.fwhm / 2.3548).powi(2)).max(0.25) as f64;
    let (mut cx, mut cy) = (rough.x as f64, rough.y as f64);
    let (mut l1c, mut l2c) = (s2, s2);
    let mut gx: Vec<f64> = Vec::new();
    for _ in 0..8 {
        let v2 = s2;
        let ri = (4.0 * v2.sqrt()).ceil().max(3.0) as isize;
        let (x0, y0) = (cx.round() as isize, cy.round() as isize);
        if x0 - ri < 0 || y0 - ri < 0 || x0 + ri >= w as isize || y0 + ri >= h as isize {
            return None;
        }
        // Het Gaussische venster is scheidbaar: exp(−(dx²+dy²)/2v²) = gx(dx)·gy(dy). Eerst per
        // rij de sommen met gx, dan de rijen met gy: 2·(2r+1) keer `exp` in plaats van (2r+1)².
        let n = (2 * ri + 1) as usize;
        gx.clear();
        gx.resize(n, 0.0);
        for (i, g) in gx.iter_mut().enumerate() {
            let dx = (x0 - ri + i as isize) as f64 - cx;
            *g = (-(dx * dx) / (2.0 * v2)).exp();
        }
        let (mut s, mut sx, mut sy) = (0f64, 0f64, 0f64);
        let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
        for yy in y0 - ri..=y0 + ri {
            let dy = yy as f64 - cy;
            let gy = (-(dy * dy) / (2.0 * v2)).exp();
            let row = &res[yy as usize * w + (x0 - ri) as usize..][..n];
            let (mut r0, mut r1, mut r2) = (0f64, 0f64, 0f64);
            for (i, (v, g)) in row.iter().zip(&gx).enumerate() {
                let dx = (x0 - ri + i as isize) as f64 - cx;
                let v = *v as f64 * g;
                r0 += v;
                r1 += v * dx;
                r2 += v * dx * dx;
            }
            s += gy * r0;
            sx += gy * r1;
            sy += gy * dy * r0;
            sxx += gy * r2;
            syy += gy * dy * dy * r0;
            sxy += gy * dy * r1;
        }
        if s <= 0.0 {
            return None;
        }
        // venster-zwaartepunt: verschuiving ×2 convergeert sneller (Gauss op Gauss)
        let (mx, my) = (sx / s, sy / s);
        cx += 2.0 * mx;
        cy += 2.0 * my;
        let vxx = sxx / s - mx * mx;
        let vyy = syy / s - my * my;
        let vxy = sxy / s - mx * my;
        let tr = vxx + vyy;
        let det = (tr * tr / 4.0 - (vxx * vyy - vxy * vxy)).max(0.0).sqrt();
        let (m1, m2) = (tr / 2.0 + det, (tr / 2.0 - det).max(1e-6));
        let back = |m: f64| {
            if m < 0.95 * v2 {
                m * v2 / (v2 - m)
            } else {
                4.0 * v2
            }
        };
        l1c = back(m1);
        l2c = back(m2);
        let next = 0.5 * (l1c + l2c);
        let done = (next - s2).abs() < 1e-3 * s2 && mx.abs() < 1e-3 && my.abs() < 1e-3;
        s2 = next.clamp(0.1, 100.0);
        if done {
            break;
        }
    }
    // Uitgebreide objecten (de kern van een nevel of sterrenstelsel, ruispieken daarop)
    // convergeren niet: het venster blijft groeien tot de bovengrens, of één as "ontploft"
    // (gemeten moment ≥ 95 % van het venster). Dat is geen ster.
    if s2 >= 99.0 || l1c >= 4.0 * s2 || l2c >= 4.0 * s2 || l1c <= 0.0 || l2c <= 0.0 {
        return None;
    }
    let s = Star {
        x: cx as f32,
        y: cy as f32,
        flux: rough.flux,
        peak: rough.peak,
        fwhm: (2.3548 * s2.sqrt()) as f32,
        roundness: (l1c.min(l2c) / l1c.max(l2c)).sqrt() as f32,
    };
    (s.fwhm >= min_fwhm && s.roundness >= 0.5).then_some(s)
}

/// De oude [`refine`] met een `exp` per pixel, als maatstaf voor de tests.
#[cfg(test)]
/// Tweede deel van de meting (oud): positie en vorm met een Gaussisch venster rond de ruwe meting
/// van [`measure_rough`]. Het duurste deel van het zoeken (een `exp` per pixel, tot acht
/// rondes), daarom alleen voor de sterren die er echt toe doen (zie [`detect`]).
fn refine_reference(res: &[f32], w: usize, h: usize, rough: Star, min_fwhm: f32) -> Option<Star> {
    // verfijnen met een Gaussisch venster (zoals "windowed" posities in SExtractor): geen
    // drempel, dus geen vertekening bij zwakke sterren. Bij een Gauss met variantie s² en
    // een venster met variantie v² meet je s²v²/(s² + v²); dat terugrekenen geeft s².
    let mut s2 = ((rough.fwhm / 2.3548).powi(2)).max(0.25) as f64;
    let (mut cx, mut cy) = (rough.x as f64, rough.y as f64);
    let (mut l1c, mut l2c) = (s2, s2);
    for _ in 0..8 {
        let v2 = s2;
        let ri = (4.0 * v2.sqrt()).ceil().max(3.0) as isize;
        let (x0, y0) = (cx.round() as isize, cy.round() as isize);
        if x0 - ri < 0 || y0 - ri < 0 || x0 + ri >= w as isize || y0 + ri >= h as isize {
            return None;
        }
        let (mut s, mut sx, mut sy) = (0f64, 0f64, 0f64);
        let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
        for yy in y0 - ri..=y0 + ri {
            for xx in x0 - ri..=x0 + ri {
                let (dx, dy) = (xx as f64 - cx, yy as f64 - cy);
                let wgt = (-(dx * dx + dy * dy) / (2.0 * v2)).exp();
                let v = res[yy as usize * w + xx as usize] as f64 * wgt;
                s += v;
                sx += v * dx;
                sy += v * dy;
                sxx += v * dx * dx;
                syy += v * dy * dy;
                sxy += v * dx * dy;
            }
        }
        if s <= 0.0 {
            return None;
        }
        // venster-zwaartepunt: verschuiving ×2 convergeert sneller (Gauss op Gauss)
        let (mx, my) = (sx / s, sy / s);
        cx += 2.0 * mx;
        cy += 2.0 * my;
        let vxx = sxx / s - mx * mx;
        let vyy = syy / s - my * my;
        let vxy = sxy / s - mx * my;
        let tr = vxx + vyy;
        let det = (tr * tr / 4.0 - (vxx * vyy - vxy * vxy)).max(0.0).sqrt();
        let (m1, m2) = (tr / 2.0 + det, (tr / 2.0 - det).max(1e-6));
        let back = |m: f64| {
            if m < 0.95 * v2 {
                m * v2 / (v2 - m)
            } else {
                4.0 * v2
            }
        };
        l1c = back(m1);
        l2c = back(m2);
        let next = 0.5 * (l1c + l2c);
        let done = (next - s2).abs() < 1e-3 * s2 && mx.abs() < 1e-3 && my.abs() < 1e-3;
        s2 = next.clamp(0.1, 100.0);
        if done {
            break;
        }
    }
    // Uitgebreide objecten (de kern van een nevel of sterrenstelsel, ruispieken daarop)
    // convergeren niet: het venster blijft groeien tot de bovengrens, of één as "ontploft"
    // (gemeten moment ≥ 95 % van het venster). Dat is geen ster.
    if s2 >= 99.0 || l1c >= 4.0 * s2 || l2c >= 4.0 * s2 || l1c <= 0.0 || l2c <= 0.0 {
        return None;
    }
    let s = Star {
        x: cx as f32,
        y: cy as f32,
        flux: rough.flux,
        peak: rough.peak,
        fwhm: (2.3548 * s2.sqrt()) as f32,
        roundness: (l1c.min(l2c) / l1c.max(l2c)).sqrt() as f32,
    };
    (s.fwhm >= min_fwhm && s.roundness >= 0.5).then_some(s)
}

/// Mediaan-FWHM van de sterren (0 als er geen zijn).
pub fn median_fwhm(stars: &[Star]) -> f32 {
    if stars.is_empty() {
        return 0.0;
    }
    let v: Vec<f32> = stars.iter().map(|s| s.fwhm).collect();
    crate::stats::median(&v)
}

/// Test- en hulpfunctie: Gaussische ster optellen.
pub fn add_gaussian(p: &mut [f32], w: usize, h: usize, x: f32, y: f32, amp: f32, fwhm: f32) {
    let s2 = (fwhm / 2.3548).powi(2) * 2.0;
    let r = (fwhm * 3.0).ceil() as isize;
    for yy in (y as isize - r).max(0)..=(y as isize + r).min(h as isize - 1) {
        for xx in (x as isize - r).max(0)..=(x as isize + r).min(w as isize - 1) {
            let d = (xx as f32 - x).powi(2) + (yy as f32 - y).powi(2);
            p[yy as usize * w + xx as usize] += amp * (-d / s2).exp();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Het scheidbare venster in [`refine`] meet hetzelfde als het oude venster met een `exp`
    /// per pixel: zelfde sterren, posities en vorm tot op afrondingsruis. Op sterren van
    /// verschillende helderheid en breedte en op ruispieken in een nevel (die niet convergeren).
    #[test]
    fn separable_refine_matches_reference() {
        let (w, h) = (400usize, 300usize);
        let mut img: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let neb = 0.3 * (-((x - 280.0).powi(2) + (y - 150.0).powi(2)) / 3000.0).exp();
                neb + 0.01 * gauss(i, 7)
            })
            .collect();
        for k in 0..120 {
            let (x, y) = (
                10.0 + (k as f32 * 37.3) % (w as f32 - 20.0),
                10.0 + (k as f32 * 21.7) % (h as f32 - 20.0),
            );
            let fwhm = 2.0 + (k % 5) as f32;
            add_gaussian(&mut img, w, h, x, y, 0.05 + 0.01 * (k % 11) as f32, fwhm);
        }
        let sigma = 0.01;
        let (mut both, mut none) = (0, 0);
        for y in (8..h - 8).step_by(3) {
            for x in (8..w - 8).step_by(3) {
                let Some(r) = measure_rough(&img, w, h, x, y, sigma) else {
                    continue;
                };
                let a = refine(&img, w, h, r, 1.0);
                let b = refine_reference(&img, w, h, r, 1.0);
                match (a, b) {
                    (Some(a), Some(b)) => {
                        both += 1;
                        assert!(
                            (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5,
                            "{a:?} {b:?}"
                        );
                        assert!((a.fwhm - b.fwhm).abs() < 1e-5 * b.fwhm, "{a:?} {b:?}");
                        assert!((a.roundness - b.roundness).abs() < 1e-5);
                    }
                    (None, None) => none += 1,
                    (a, b) => panic!("verschil bij ({x}, {y}): {a:?} tegen {b:?}"),
                }
            }
        }
        assert!(both > 100 && none > 100, "{both} gemeten, {none} afgewezen");
    }

    /// Deterministische ruis ≈ N(0, 1).
    pub fn gauss(i: usize, seed: u64) -> f32 {
        let mut x =
            (i as u64).wrapping_mul(6364136223846793005) ^ seed.wrapping_mul(1442695040888963407);
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^= x >> 33;
        x = x.wrapping_mul(0xc4ceb9fe1a85ec53);
        x ^= x >> 33;
        let u = |s: u32| ((x >> s) & 0xffff) as f32 / 65535.0;
        (u(0) + u(16) + u(32) + u(48) - 2.0) * 1.732
    }

    #[test]
    fn finds_stars_with_subpixel_positions() {
        let (w, h) = (300, 200);
        let mut p: Vec<f32> = (0..w * h)
            .map(|i| 0.1 + 0.0002 * (i % w) as f32 + 0.002 * gauss(i, 3))
            .collect();
        let truth = [
            (50.3, 40.7, 0.5, 3.0),
            (200.8, 150.2, 0.2, 3.2),
            (120.5, 100.5, 0.05, 2.8),
            (250.1, 30.9, 0.03, 3.0),
        ];
        for (x, y, a, f) in truth {
            add_gaussian(&mut p, w, h, x, y, a, f);
        }
        // hete pixel en een streep (satelliet)
        p[80 * w + 80] += 0.5;
        for x in 150..190 {
            add_gaussian(&mut p, w, h, x as f32, 60.0 + 0.1 * x as f32, 0.05, 2.0);
        }
        let s = detect(&p, w, h, &DetectOptions::default());
        assert!(s.len() >= 4, "{s:?}");
        for (x, y, _, f) in truth {
            let m = s
                .iter()
                .find(|t| (t.x - x).abs() < 1.0 && (t.y - y).abs() < 1.0)
                .unwrap_or_else(|| panic!("ster {x},{y} niet gevonden: {s:?}"));
            assert!((m.x - x).abs() < 0.1 && (m.y - y).abs() < 0.1, "{m:?}");
            assert!((m.fwhm - f).abs() < 0.9, "{m:?}");
        }
        assert!(s[0].flux > s[1].flux);
        assert!(
            s.iter()
                .all(|t| !((t.x - 80.0).abs() < 1.0 && (t.y - 80.0).abs() < 1.0)),
            "hete pixel"
        );
        assert!(s.len() <= 5, "streep gaf sterren: {s:?}");
    }
}
