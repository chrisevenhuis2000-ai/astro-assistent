//! Achtergrond en gradiënten wegwerken met meetpunten en een gladmakende thin-plate spline.
//!
//! Grotere broer van [`crate::background`]: in plaats van één polynoom over het hele beeld
//! wordt een thin-plate spline door een (automatisch of met de hand gekozen) set meetpunten
//! gelegd. Daarmee volgt het model ook gradiënten die geen polynoom zijn (een gloed buiten
//! het midden, een maan- of stadslicht dat vanaf één rand exponentieel afneemt, vignettering).
//!
//! Bronnen (openbaar):
//! * J. Duchon (1977), "Splines minimizing rotation-invariant semi-norms in Sobolev spaces":
//!   de thin-plate spline met kern `φ(r) = r² log r` en een lineair deel `a₀ + a₁x + a₂y`.
//! * G. Wahba (1990), *Spline Models for Observational Data*, hfst. 2: de gladmakende variant.
//!   Minimaliseer `(1/n) Σ (vᵢ − f(pᵢ))² + λ J(f)`; de oplossing volgt uit
//!   `(K + nλI) w + P a = v`, `Pᵀ w = 0`, met `K_ij = φ(|pᵢ − pⱼ|)` en `P = [1 x y]`.
//!   `λ = 0` interpoleert exact, `λ → ∞` geeft het kleinste-kwadratenvlak.
//! * Algemene praktijk bij achtergrondmodellering: robuuste mediaan per meetvak (sterren
//!   weggeclipt), meetvakken op sterren of nevel weggooien, model aftrekken (additieve
//!   lichtvervuiling) of erdoor delen (vermenigvuldigende vignettering).
//!
//! Eigen keuzes:
//! * Meetpunten in genormaliseerde coördinaten 0..1, zodat dezelfde punten op een verkleinde
//!   preview en op het volle beeld werken. Pixel `i` heeft middelpunt `(i + 0.5) / breedte`.
//! * De spline rekent in coördinaten waarin de lange zijde 1 is (isotroop).
//! * De schuifregelaar `smoothing` (0..1) is logaritmisch: `λ = 10^(7·s − 6)`, met `s = 0`
//!   precies interpolerend en `s = 1` praktisch een vlak.
//! * Meetwaarde per vak: mediaan na asymmetrische sigma-clipping (−3σ / +2σ, drie rondes).
//! * Automatische keuze: regelmatig raster; vakken met te veel pixels boven `mediaan + 3σ_ruis`
//!   (sterren) vallen af; daarna iteratief een stijve gladmakende spline door de rest, en
//!   vakken die meer dan `tolerantie·σ` boven (of `2·tolerantie·σ` onder) dat oppervlak liggen
//!   vallen af (nevel, sterrenstelsels). σ is de MAD-σ van de restanten, met een ondergrens
//!   van 0.6% van het achtergrondniveau. Een vak dat later weer past mag terugkomen.
//! * Daarna "groeien" duidelijke objecten (restant > 3·tolerantie·σ) hoogstens 4 ringen:
//!   de buurvakken worden getoetst tegen een oppervlak dat zonder hen is aangepast, zodat de
//!   flauwe rand van een nevel het model niet optilt.
//! * Er blijft altijd minstens een kwart van de kandidaten over (die met het kleinste
//!   restant), zodat een groot object niet alle punten in de omgeving wegvaagt.
//! * σ_ruis uit de MAD van horizontale pixelverschillen (ongevoelig voor gradiënten).
//! * Het model wordt op een grof rooster (hoogstens ~100 000 knopen, stap 1..16 px) exact
//!   uitgerekend en daartussen bilineair geïnterpoleerd; de spline is zo glad dat het
//!   verschil verwaarloosbaar is. Rooster en correctie draaien over alle kernen.
//! * Aftrekken houdt het mediane achtergrondniveau per kanaal vast; delen normaliseert op de
//!   mediaan van het model. De noemer wordt van onderen begrensd op 0.1% van die mediaan.
//!   Uitkomsten worden op 0 begrensd (naar boven niet, zodat delen geen data afknipt) en
//!   NaN/inf wordt 0.

use crate::image::Image;
use crate::stats;
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

/// Meetpunt in genormaliseerde coördinaten (0..1 van breedte en hoogte).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub x: f32,
    pub y: f32,
}

/// Instellingen voor het automatisch plaatsen van meetpunten.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SampleOptions {
    /// Aantal meetpunten per rij (rasterdichtheid), 6..40.
    pub per_row: usize,
    /// Zijde van een meetvak als fractie van de beeldbreedte.
    pub box_size: f32,
    /// Een vak dat meer dan zoveel sigma boven het gladde oppervlak ligt, valt af.
    pub tolerance: f32,
    /// Hoogste fractie "sterpixels" (boven mediaan + 3σ ruis) die een vak mag hebben.
    pub max_star_fraction: f32,
}

impl Default for SampleOptions {
    fn default() -> Self {
        Self {
            per_row: 16,
            box_size: 0.02,
            tolerance: 2.0,
            max_star_fraction: 0.2,
        }
    }
}

/// Hoe het model wordt toegepast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mode {
    /// Additief (lichtvervuiling, gradiënten): `beeld − model + mediaan(model)`.
    #[default]
    Subtract,
    /// Vermenigvuldigend (vignettering): `beeld · mediaan(model) / model`.
    Divide,
}

/// Instellingen voor het splinemodel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SplineOptions {
    /// 0 = precies door de meetwaarden, 1 = (bijna) een vlak. Logaritmische schaal.
    pub smoothing: f32,
    pub mode: Mode,
    /// Zijde van een meetvak als fractie van de beeldbreedte.
    pub box_size: f32,
}

impl Default for SplineOptions {
    fn default() -> Self {
        Self {
            smoothing: 0.25,
            mode: Mode::Subtract,
            box_size: 0.02,
        }
    }
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4)
}

/// Zijde van een meetvak in pixels (minstens 5).
fn box_px(w: usize, h: usize, frac: f32) -> usize {
    let b = (frac.max(0.0) * w as f32).round() as usize;
    b.max(5).min(w.min(h).max(1))
}

/// Pixelgrenzen `[x0, x1) × [y0, y1)` van het vak rond een meetpunt, binnen het beeld.
fn box_bounds(w: usize, h: usize, s: Sample, b: usize) -> (usize, usize, usize, usize) {
    let cx = s.x * w as f32 - 0.5;
    let cy = s.y * h as f32 - 0.5;
    let x0 = (cx - b as f32 / 2.0 + 0.5)
        .floor()
        .clamp(0.0, (w - b) as f32) as usize;
    let y0 = (cy - b as f32 / 2.0 + 0.5)
        .floor()
        .clamp(0.0, (h - b) as f32) as usize;
    (x0, x0 + b, y0, y0 + b)
}

/// Mediaan na asymmetrische sigma-clipping (sterren weg). `buf` wordt overschreven.
fn clipped_median(buf: &mut Vec<f32>) -> f32 {
    buf.retain(|v| v.is_finite());
    for _ in 0..3 {
        if buf.len() < 5 {
            break;
        }
        let (med, mad) = stats::median_mad(buf);
        let s = 1.4826 * mad;
        if s <= 0.0 {
            break;
        }
        let before = buf.len();
        buf.retain(|v| *v >= med - 3.0 * s && *v <= med + 2.0 * s);
        if buf.len() == before {
            break;
        }
    }
    stats::median(buf)
}

/// Ruis (σ) van een vlak uit de MAD van horizontale buurverschillen.
fn noise_sigma(p: &[f32], w: usize) -> f32 {
    if w < 2 {
        return stats::sigma_mad(p);
    }
    // hoogstens ~2 miljoen verschillen: grote beelden met een rijstap bemonsteren
    let step = p.len().div_ceil(2_000_000).max(1);
    let d: Vec<f32> = p
        .chunks_exact(w)
        .step_by(step)
        .flat_map(|row| row.windows(2).map(|q| q[1] - q[0]))
        .collect();
    stats::sigma_mad(&d) / std::f32::consts::SQRT_2
}

/// Meet per meetpunt per kanaal de robuuste achtergrond, en (als `lum` gegeven is) de
/// fractie pixels in het vak boven `mediaan + 3σ` in de helderheid.
fn measure_inner(
    img: &Image,
    samples: &[Sample],
    box_size: f32,
    lum: Option<(&[f32], f32)>,
) -> Vec<(Vec<f32>, f32)> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || samples.is_empty() {
        return vec![(vec![0.0; img.channels], 1.0); samples.len()];
    }
    let b = box_px(w, h, box_size);
    let mut out = vec![(Vec::new(), 0.0f32); samples.len()];
    let per = samples.len().div_ceil(threads()).max(1);
    std::thread::scope(|sc| {
        for (part, chunk) in out.chunks_mut(per).zip(samples.chunks(per)) {
            sc.spawn(move || {
                let mut buf = Vec::with_capacity(b * b);
                for (o, s) in part.iter_mut().zip(chunk) {
                    let (x0, x1, y0, y1) = box_bounds(w, h, *s, b);
                    let mut vals = Vec::with_capacity(img.channels);
                    for c in 0..img.channels {
                        let p = img.plane(c);
                        buf.clear();
                        for y in y0..y1 {
                            buf.extend_from_slice(&p[y * w + x0..y * w + x1]);
                        }
                        vals.push(clipped_median(&mut buf));
                    }
                    let mut frac = 0.0;
                    if let Some((l, sigma)) = lum {
                        buf.clear();
                        for y in y0..y1 {
                            buf.extend_from_slice(&l[y * w + x0..y * w + x1]);
                        }
                        let n = buf.len().max(1) as f32;
                        let m = clipped_median(&mut buf.clone());
                        let lim = m + 3.0 * sigma;
                        frac = buf.iter().filter(|v| **v > lim).count() as f32 / n;
                    }
                    *o = (vals, frac);
                }
            });
        }
    });
    out
}

/// Robuuste achtergrond per meetpunt per kanaal (`[meetpunt][kanaal]`): mediaan van het vak
/// na sigma-clipping, zodat sterren in het vak niet meetellen. `box_size` als fractie van de
/// beeldbreedte (minstens 5 px). Een vak dat buiten het beeld zou vallen, schuift naar binnen.
pub fn measure(img: &Image, samples: &[Sample], box_size: f32) -> Vec<Vec<f32>> {
    measure_inner(img, samples, box_size, None)
        .into_iter()
        .map(|(v, _)| v)
        .collect()
}

// ---------------------------------------------------------------------------------------
// Thin-plate spline
// ---------------------------------------------------------------------------------------

/// `λ` uit de schuifregelaar 0..1 (0 = interpoleren).
fn lambda_of(smoothing: f32) -> f64 {
    if smoothing <= 0.0 || !smoothing.is_finite() {
        0.0
    } else {
        10f64.powf(7.0 * smoothing.min(2.0) as f64 - 6.0)
    }
}

/// `φ(r) = r² ln r`, geschreven in `r²` om de wortel te sparen.
#[inline]
fn phi(r2: f64) -> f64 {
    if r2 <= 1e-300 {
        0.0
    } else {
        0.5 * r2 * r2.ln()
    }
}

/// Een gepaste spline met gewichten per kanaal.
struct Tps {
    px: Vec<f64>,
    py: Vec<f64>,
    /// `[kanaal][meetpunt]`
    w: Vec<Vec<f64>>,
    /// `[kanaal] = [a₀, a₁, a₂]`
    a: Vec<[f64; 3]>,
}

impl Tps {
    /// Waarde in alle kanalen op (x, y) in splinecoördinaten.
    #[inline]
    fn eval(&self, x: f64, y: f64, out: &mut [f64]) {
        for (o, a) in out.iter_mut().zip(&self.a) {
            *o = a[0] + a[1] * x + a[2] * y;
        }
        for i in 0..self.px.len() {
            let dx = x - self.px[i];
            let dy = y - self.py[i];
            let k = phi(dx * dx + dy * dy);
            for (o, w) in out.iter_mut().zip(&self.w) {
                *o += w[i] * k;
            }
        }
    }
}

/// Los `A X = B` op (A: m×m, B: m×k, rij voor rij) met Gauss-eliminatie en gedeeltelijke
/// pivotering. Geeft `None` bij een (bijna) singuliere matrix.
fn solve(mut a: Vec<f64>, mut b: Vec<f64>, m: usize, k: usize) -> Option<Vec<f64>> {
    let scale = a.iter().fold(0.0f64, |s, v| s.max(v.abs())).max(1e-300);
    for col in 0..m {
        let mut piv = col;
        for r in col + 1..m {
            if a[r * m + col].abs() > a[piv * m + col].abs() {
                piv = r;
            }
        }
        if a[piv * m + col].abs() <= 1e-13 * scale {
            return None;
        }
        if piv != col {
            for j in 0..m {
                a.swap(col * m + j, piv * m + j);
            }
            for j in 0..k {
                b.swap(col * k + j, piv * k + j);
            }
        }
        let d = a[col * m + col];
        for r in col + 1..m {
            let f = a[r * m + col] / d;
            if f == 0.0 {
                continue;
            }
            for j in col..m {
                a[r * m + j] -= f * a[col * m + j];
            }
            for j in 0..k {
                b[r * k + j] -= f * b[col * k + j];
            }
        }
    }
    let mut x = vec![0.0; m * k];
    for r in (0..m).rev() {
        for j in 0..k {
            let mut s = b[r * k + j];
            for c in r + 1..m {
                s -= a[r * m + c] * x[c * k + j];
            }
            x[r * k + j] = s / a[r * m + r];
        }
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// Pas een gladmakende thin-plate spline aan door `pts` met waarden `vals[kanaal][punt]`.
fn fit_tps(pts: &[(f64, f64)], vals: &[Vec<f64>], lambda: f64) -> Option<Tps> {
    let n = pts.len();
    let k = vals.len();
    if n < 3 || k == 0 {
        return None;
    }
    let m = n + 3;
    let mut a = vec![0.0; m * m];
    let nl = n as f64 * lambda;
    for i in 0..n {
        for j in 0..n {
            let dx = pts[i].0 - pts[j].0;
            let dy = pts[i].1 - pts[j].1;
            a[i * m + j] = if i == j { nl } else { phi(dx * dx + dy * dy) };
        }
        let p = [1.0, pts[i].0, pts[i].1];
        for (t, pv) in p.iter().enumerate() {
            a[i * m + n + t] = *pv;
            a[(n + t) * m + i] = *pv;
        }
    }
    let mut b = vec![0.0; m * k];
    for (c, v) in vals.iter().enumerate() {
        for i in 0..n {
            b[i * k + c] = v[i];
        }
    }
    let x = solve(a, b, m, k)?;
    Some(Tps {
        px: pts.iter().map(|p| p.0).collect(),
        py: pts.iter().map(|p| p.1).collect(),
        w: (0..k)
            .map(|c| (0..n).map(|i| x[i * k + c]).collect())
            .collect(),
        a: (0..k)
            .map(|c| [x[n * k + c], x[(n + 1) * k + c], x[(n + 2) * k + c]])
            .collect(),
    })
}

/// Splinecoördinaten (lange zijde = 1) van een meetpunt.
fn spline_xy(s: Sample, w: usize, h: usize) -> (f64, f64) {
    let l = w.max(h) as f64;
    (s.x as f64 * w as f64 / l, s.y as f64 * h as f64 / l)
}

/// Meet de punten, gooi ongeldige en dubbele weg en pas de spline aan.
fn fit_samples(img: &Image, samples: &[Sample], opts: &SplineOptions) -> Result<Tps, String> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || img.channels == 0 {
        return Err(tr!("Leeg beeld.").to_string());
    }
    let usable: Vec<Sample> = samples
        .iter()
        .copied()
        .filter(|s| s.x.is_finite() && s.y.is_finite())
        .map(|s| Sample {
            x: s.x.clamp(0.0, 1.0),
            y: s.y.clamp(0.0, 1.0),
        })
        .collect();
    let values = measure(img, &usable, opts.box_size);
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let mut vals: Vec<Vec<f64>> = vec![Vec::new(); img.channels];
    for (s, v) in usable.iter().zip(&values) {
        if !v.iter().all(|x| x.is_finite()) {
            continue;
        }
        let p = spline_xy(*s, w, h);
        // samenvallende punten maken het stelsel singulier
        if pts
            .iter()
            .any(|q| (q.0 - p.0).abs() < 1e-7 && (q.1 - p.1).abs() < 1e-7)
        {
            continue;
        }
        pts.push(p);
        for (c, x) in v.iter().enumerate() {
            vals[c].push(*x as f64);
        }
    }
    if pts.len() < 3 {
        return Err(tr!("Te weinig bruikbare meetpunten (minstens 3 nodig).").to_string());
    }
    fit_tps(&pts, &vals, lambda_of(opts.smoothing)).ok_or_else(|| {
        tr!("Meetpunten liggen op één lijn; het model is niet te bepalen.").to_string()
    })
}

/// Reken de spline uit op een grof rooster en interpoleer bilineair naar elk pixel.
fn render(tps: &Tps, w: usize, h: usize, channels: usize) -> Image {
    let l = w.max(h) as f64;
    let step = (((w * h) as f64 / 100_000.0).sqrt().ceil() as usize).clamp(1, 16);
    let gx = (w - 1).div_ceil(step) + 1;
    let gy = (h - 1).div_ceil(step) + 1;
    let node = |i: usize, n: usize| (i * step).min(n - 1);
    // rooster: [kanaal][gy][gx]
    let mut grid = vec![0.0f32; channels * gx * gy];
    {
        let mut rows: Vec<Vec<f32>> = vec![Vec::new(); gy];
        let per = gy.div_ceil(threads()).max(1);
        std::thread::scope(|sc| {
            for (k, part) in rows.chunks_mut(per).enumerate() {
                sc.spawn(move || {
                    let mut v = vec![0.0f64; channels];
                    for (r, row) in part.iter_mut().enumerate() {
                        let j = k * per + r;
                        let y = (node(j, h) as f64 + 0.5) / l;
                        row.resize(channels * gx, 0.0);
                        for i in 0..gx {
                            let x = (node(i, w) as f64 + 0.5) / l;
                            tps.eval(x, y, &mut v);
                            for c in 0..channels {
                                row[c * gx + i] = v[c] as f32;
                            }
                        }
                    }
                });
            }
        });
        for (j, row) in rows.iter().enumerate() {
            for c in 0..channels {
                grid[(c * gy + j) * gx..(c * gy + j + 1) * gx]
                    .copy_from_slice(&row[c * gx..(c + 1) * gx]);
            }
        }
    }
    // interpolatiegewichten per kolom
    let cols: Vec<(usize, usize, f32)> = (0..w).map(|x| interval(x, w, gx, step)).collect();
    let mut out = Image::new(w, h, channels);
    let total_rows = channels * h;
    let per = total_rows.div_ceil(threads()).max(1);
    let grid = &grid;
    let cols = &cols;
    std::thread::scope(|sc| {
        for (k, part) in out.data.chunks_mut(per * w).enumerate() {
            sc.spawn(move || {
                for (r, row) in part.chunks_mut(w).enumerate() {
                    let gr = k * per + r;
                    let (c, y) = (gr / h, gr % h);
                    let (j0, j1, ty) = interval(y, h, gy, step);
                    let g0 = &grid[(c * gy + j0) * gx..(c * gy + j0 + 1) * gx];
                    let g1 = &grid[(c * gy + j1) * gx..(c * gy + j1 + 1) * gx];
                    for (o, &(i0, i1, tx)) in row.iter_mut().zip(cols) {
                        let a = g0[i0] + (g0[i1] - g0[i0]) * tx;
                        let b = g1[i0] + (g1[i1] - g1[i0]) * tx;
                        *o = a + (b - a) * ty;
                    }
                }
            });
        }
    });
    out
}

/// Knopen en gewicht voor bilineaire interpolatie op positie `x` (van `n` pixels, `g` knopen).
#[inline]
fn interval(x: usize, n: usize, g: usize, step: usize) -> (usize, usize, f32) {
    if g < 2 {
        return (0, 0, 0.0);
    }
    let i0 = (x / step).min(g - 2);
    let p0 = i0 * step;
    let p1 = ((i0 + 1) * step).min(n - 1);
    let t = if p1 > p0 {
        (x - p0) as f32 / (p1 - p0) as f32
    } else {
        0.0
    };
    (i0, i0 + 1, t)
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Het achtergrondmodel (zelfde afmetingen als het beeld), om aan de gebruiker te tonen.
pub fn model(img: &Image, samples: &[Sample], opts: &SplineOptions) -> Result<Image, String> {
    let tps = fit_samples(img, samples, opts)?;
    let mut m = render(&tps, img.width, img.height, img.channels);
    for v in &mut m.data {
        *v = finite_or_zero(*v).max(0.0);
    }
    Ok(m)
}

/// Corrigeer het beeld. Geeft `(gecorrigeerd beeld, model)`.
pub fn correct(
    img: &Image,
    samples: &[Sample],
    opts: &SplineOptions,
) -> Result<(Image, Image), String> {
    let tps = fit_samples(img, samples, opts)?;
    let (w, h) = (img.width, img.height);
    let raw = render(&tps, w, h, img.channels);
    let mut out = img.clone();
    let n = img.plane_len();
    for c in 0..img.channels {
        let mp = raw.plane(c);
        let med = finite_or_zero(stats::median(mp));
        let floor = (med.abs() * 1e-3).max(1e-6);
        let mode = opts.mode;
        let dst = &mut out.data[c * n..(c + 1) * n];
        let per = h.div_ceil(threads()).max(1) * w;
        std::thread::scope(|sc| {
            for (d, m) in dst.chunks_mut(per).zip(mp.chunks(per)) {
                sc.spawn(move || {
                    for (p, &mv) in d.iter_mut().zip(m) {
                        let v = match mode {
                            Mode::Subtract => *p - mv + med,
                            Mode::Divide => *p * med / mv.max(floor),
                        };
                        *p = finite_or_zero(v).max(0.0);
                    }
                });
            }
        });
    }
    let mut model = raw;
    for v in &mut model.data {
        *v = finite_or_zero(*v).max(0.0);
    }
    Ok((out, model))
}

/// Kies automatisch meetpunten: een regelmatig raster zonder vakken op sterren, nevels of
/// sterrenstelsels.
pub fn auto_samples(img: &Image, o: &SampleOptions) -> Vec<Sample> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || img.channels == 0 {
        return Vec::new();
    }
    let per_row = o.per_row.clamp(2, 200);
    let spacing = w as f32 / per_row as f32;
    let rows = ((h as f32 / spacing).round() as usize).max(1);
    let mut cand = Vec::with_capacity(per_row * rows);
    let mut cell = Vec::with_capacity(per_row * rows);
    for j in 0..rows {
        for i in 0..per_row {
            cand.push(Sample {
                x: (i as f32 + 0.5) / per_row as f32,
                y: (j as f32 + 0.5) / rows as f32,
            });
            cell.push((i as isize, j as isize));
        }
    }
    let lum = crate::stars::luminance(img);
    let sigma = noise_sigma(&lum, w).max(1e-7);
    let lum_img = Image {
        width: w,
        height: h,
        channels: 1,
        data: lum,
    };
    let meas = measure_inner(&lum_img, &cand, o.box_size, Some((&lum_img.data, sigma)));

    // 1. sterren: vakken met te veel heldere pixels vallen meteen af
    let idx: Vec<usize> = (0..cand.len())
        .filter(|&i| meas[i].0[0].is_finite() && meas[i].1 <= o.max_star_fraction)
        .collect();
    if idx.len() < 3 {
        return idx.into_iter().map(|i| cand[i]).collect();
    }
    let pts: Vec<(f64, f64)> = idx.iter().map(|&i| spline_xy(cand[i], w, h)).collect();
    let vals: Vec<f64> = idx.iter().map(|&i| meas[i].0[0] as f64).collect();
    let n = idx.len();
    let min_keep = (n / 4).max(3);
    let tol = o.tolerance.max(0.1) as f64;
    let lambda = REJECT_LAMBDA;
    let level = stats::median(&vals.iter().map(|v| *v as f32).collect::<Vec<_>>()) as f64;
    let floor = (SKY_FLOOR * level.abs()).max(1e-6);

    // restanten t.o.v. een stijf oppervlak door de punten met `use_pt[k] == true`
    let residuals = |use_pt: &[bool]| -> Option<Vec<f64>> {
        let kp: Vec<(f64, f64)> = (0..n).filter(|&k| use_pt[k]).map(|k| pts[k]).collect();
        let kv: Vec<f64> = (0..n).filter(|&k| use_pt[k]).map(|k| vals[k]).collect();
        let tps = fit_tps(&kp, &[kv], lambda)?;
        let mut e = [0.0f64];
        Some(
            (0..n)
                .map(|k| {
                    tps.eval(pts[k].0, pts[k].1, &mut e);
                    vals[k] - e[0]
                })
                .collect(),
        )
    };

    // 2. nevel en sterrenstelsels: iteratief clippen t.o.v. het oppervlak; een vak dat later
    //    weer past mag terugkomen
    let mut keep = vec![true; n];
    let mut s = 1e-6f64;
    let mut last_res = vec![0.0f64; n];
    for _ in 0..10 {
        let Some(res) = residuals(&keep) else {
            break;
        };
        last_res.clone_from(&res);
        let kept_res: Vec<f32> = (0..n).filter(|&k| keep[k]).map(|k| res[k] as f32).collect();
        s = (stats::sigma_mad(&kept_res) as f64).max(floor);
        let mut next: Vec<bool> = res
            .iter()
            .map(|r| *r <= tol * s && *r >= -2.0 * tol * s)
            .collect();
        if next.iter().filter(|k| **k).count() < min_keep {
            let mut order: Vec<usize> = (0..n).collect();
            order.sort_by(|a, b| res[*a].abs().total_cmp(&res[*b].abs()));
            next = vec![false; n];
            for k in order.into_iter().take(min_keep) {
                next[k] = true;
            }
        }
        if next == keep {
            break;
        }
        keep = next;
    }

    // 3. de flauwe rand van een object: de ring vakken rond duidelijke objecten (restant
    //    boven 3·tolerantie·σ) wordt getoetst tegen een oppervlak dat zonder die ring is
    //    aangepast (anders trekt de rand het oppervlak zelf omhoog). Hoogstens GROW_RINGS
    //    keer, zodat een brede, gladde bult (vignettering) niet helemaal wegvalt.
    let pos: Vec<(isize, isize)> = idx.iter().map(|&i| cell[i]).collect();
    let mut object: Vec<bool> = (0..n)
        .map(|k| !keep[k] && last_res[k] > 3.0 * tol * s)
        .collect();
    let mut grid_obj = vec![false; per_row * rows];
    for _ in 0..GROW_RINGS {
        grid_obj.iter_mut().for_each(|v| *v = false);
        for k in (0..n).filter(|&k| object[k]) {
            let (i, j) = pos[k];
            grid_obj[j as usize * per_row + i as usize] = true;
        }
        let ring: Vec<usize> = (0..n)
            .filter(|&k| keep[k])
            .filter(|&k| {
                let (i, j) = pos[k];
                (-1..=1).any(|dj| {
                    (-1..=1).any(|di| {
                        let (ii, jj) = (i + di, j + dj);
                        ii >= 0
                            && jj >= 0
                            && (ii as usize) < per_row
                            && (jj as usize) < rows
                            && grid_obj[jj as usize * per_row + ii as usize]
                    })
                })
            })
            .collect();
        if ring.is_empty() {
            break;
        }
        let mut without = keep.clone();
        for &k in &ring {
            without[k] = false;
        }
        if without.iter().filter(|k| **k).count() < min_keep {
            break;
        }
        let Some(res) = residuals(&without) else {
            break;
        };
        let out: Vec<usize> = ring.into_iter().filter(|&k| res[k] > tol * s).collect();
        if out.is_empty() {
            break;
        }
        for k in out {
            keep[k] = false;
            object[k] = true;
        }
    }
    (0..n).filter(|&k| keep[k]).map(|k| cand[idx[k]]).collect()
}

/// `λ` van het stijve hulpoppervlak waarmee nevelvakken herkend worden. Eigen keuze, op de
/// testscènes afgesteld: veel slapper volgt de nevel, veel stijver kan echte gradiënten
/// (gloed, vignettering) niet volgen.
const REJECT_LAMBDA: f64 = 3e-5;

/// Ondergrens voor σ van de restanten, als fractie van het achtergrondniveau. Zonder die
/// grens is σ bij grote meetvakken zo klein dat de kleine misfit van het stijve oppervlak al
/// "nevel" lijkt en een schone hemel grotendeels wordt afgewezen. Eigen keuze.
const SKY_FLOOR: f64 = 0.006;

/// Hoeveel ringen meetpunten rond een object hoogstens extra afvallen.
const GROW_RINGS: usize = 4;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::background::{subtract_background, BackgroundOptions};
    use crate::stars::{add_gaussian, tests::gauss};

    const W: usize = 256;
    const H: usize = 192;
    /// Nevel: middelpunt, straal r₀ en amplitude; profiel `A / (1 + (r/r₀)⁶)` (zachte rand).
    const NEB: (f32, f32, f32, f32) = (140.0, 115.0, 45.0, 0.1);

    /// Niet-polynomiale gradiënt: gloed buiten het midden + exponentieel vanaf de linkerrand.
    fn gradient(x: usize, y: usize, c: usize) -> f32 {
        let (x, y) = (x as f32, y as f32);
        let base = [0.06, 0.05, 0.04][c];
        let gx = 0.85 * W as f32;
        let gy = 0.15 * H as f32;
        let s = 0.35 * W as f32;
        let glow = 0.06 * (-((x - gx).powi(2) + (y - gy).powi(2)) / (2.0 * s * s)).exp();
        let edge = [0.05, 0.04, 0.03][c] * (-x / (0.25 * W as f32)).exp();
        base + glow + edge
    }

    fn nebula(x: usize, y: usize) -> f32 {
        let d2 = (x as f32 - NEB.0).powi(2) + (y as f32 - NEB.1).powi(2);
        NEB.3 / (1.0 + (d2 / (NEB.2 * NEB.2)).powi(3))
    }

    /// Sterren (x, y, amplitude), deterministisch.
    fn star_list() -> Vec<(f32, f32, f32)> {
        (0..60)
            .map(|i| {
                let u = |k: u64| (gauss(i, 100 + k) / 6.0 + 0.5).clamp(0.0, 1.0);
                let x = 4.0 + u(1) * (W as f32 - 8.0);
                let y = 4.0 + u(2) * (H as f32 - 8.0);
                let amp = if i < 12 {
                    0.3 + 0.3 * u(3)
                } else {
                    0.02 + 0.1 * u(3)
                };
                (x, y, amp)
            })
            .collect()
    }

    /// (beeld, signaal zonder achtergrond, ruis)
    fn scene() -> (Image, Image, Image) {
        let mut signal = Image::from_fn(W, H, 3, |x, y, _| nebula(x, y));
        for c in 0..3 {
            for &(x, y, a) in &star_list() {
                add_gaussian(signal.plane_mut(c), W, H, x, y, a, 3.0);
            }
        }
        let noise = Image::from_fn(W, H, 3, |x, y, c| 0.003 * gauss((c * H + y) * W + x, 7));
        let img = Image::from_fn(W, H, 3, |x, y, c| {
            gradient(x, y, c) + signal.get(x, y, c) + noise.get(x, y, c)
        });
        (img, signal, noise)
    }

    /// Restant van de achtergrond na correctie: (RMS, top-tot-top, nevelflux / echte flux).
    fn residual_stats(corr: &Image, signal: &Image, noise: &Image) -> (f32, f32, f32) {
        let n = corr.plane_len();
        let (mut rms, mut p2p, mut flux) = (0.0f64, 0.0f32, 0.0f64);
        for c in 0..corr.channels {
            let r: Vec<f32> = (0..n)
                .map(|i| corr.plane(c)[i] - signal.plane(c)[i] - noise.plane(c)[i])
                .collect();
            let mean = r.iter().map(|v| *v as f64).sum::<f64>() / n as f64;
            rms += r.iter().map(|v| (*v as f64 - mean).powi(2)).sum::<f64>() / n as f64;
            let mx = r.iter().cloned().fold(f32::MIN, f32::max);
            let mn = r.iter().cloned().fold(f32::MAX, f32::min);
            p2p = p2p.max(mx - mn);
            // nevelflux binnen 1.5 r₀, achtergrondniveau = gemiddelde restant buiten 2 r₀
            let (mut out_s, mut out_n) = (0.0f64, 0usize);
            for y in 0..H {
                for x in 0..W {
                    let d2 = (x as f32 - NEB.0).powi(2) + (y as f32 - NEB.1).powi(2);
                    if d2 > (2.0 * NEB.2).powi(2) {
                        out_s += r[y * W + x] as f64;
                        out_n += 1;
                    }
                }
            }
            let bg = out_s / out_n as f64;
            let (mut got, mut truth) = (0.0f64, 0.0f64);
            for y in 0..H {
                for x in 0..W {
                    let d2 = (x as f32 - NEB.0).powi(2) + (y as f32 - NEB.1).powi(2);
                    if d2 <= (1.5 * NEB.2).powi(2) {
                        got += nebula(x, y) as f64 + r[y * W + x] as f64 - bg;
                        truth += nebula(x, y) as f64;
                    }
                }
            }
            flux += got / truth / corr.channels as f64;
        }
        ((rms / corr.channels as f64).sqrt() as f32, p2p, flux as f32)
    }

    #[test]
    fn removes_non_polynomial_gradient_better_than_polynomial() {
        let (img, signal, noise) = scene();
        let samples = auto_samples(&img, &SampleOptions::default());
        let (corr, model) = correct(&img, &samples, &SplineOptions::default()).unwrap();
        assert!(model.data.iter().all(|v| v.is_finite()));
        let (rms, p2p, flux) = residual_stats(&corr, &signal, &noise);

        let mut poly = img.clone();
        subtract_background(
            &mut poly,
            &BackgroundOptions {
                degree: 2,
                ..Default::default()
            },
        );
        let (prms, pp2p, pflux) = residual_stats(&poly, &signal, &noise);
        eprintln!(
            "{} punten; spline: rms {rms:.5} p2p {p2p:.5} flux {flux:.4}; \
             polynoom: rms {prms:.5} p2p {pp2p:.5} flux {pflux:.4}",
            samples.len()
        );
        // de gradiënt zelf is ~0.10 top-tot-top
        assert!(rms < 0.002, "restant rms {rms}");
        assert!(p2p < 0.015, "restant top-tot-top {p2p}");
        assert!((flux - 1.0).abs() < 0.04, "nevelflux {flux}");
        assert!(
            rms * 3.0 < prms,
            "spline {rms} niet duidelijk beter dan polynoom {prms}"
        );
        assert!(
            p2p * 3.0 < pp2p,
            "spline {p2p} niet duidelijk beter dan polynoom {pp2p}"
        );
    }

    /// Pixelpositie van een meetpunt.
    fn px(s: Sample, w: usize, h: usize) -> (usize, usize) {
        (
            ((s.x * w as f32 - 0.5).round() as usize).min(w - 1),
            ((s.y * h as f32 - 0.5).round() as usize).min(h - 1),
        )
    }

    fn manual_grid(nx: usize, ny: usize) -> Vec<Sample> {
        let mut v = Vec::new();
        for j in 0..ny {
            for i in 0..nx {
                // licht verschoven, geen perfect raster
                let jit = 0.01 * gauss(j * nx + i, 9);
                let x = ((i as f32 + 0.5) / nx as f32 + jit).clamp(0.0, 1.0);
                let y = ((j as f32 + 0.5) / ny as f32 - jit).clamp(0.0, 1.0);
                // op een pixelmidden van het testbeeld, zodat het model daar exact af te lezen is
                v.push(Sample {
                    x: ((x * W as f32).floor() + 0.5) / W as f32,
                    y: ((y * H as f32).floor() + 0.5) / H as f32,
                });
            }
        }
        v
    }

    #[test]
    fn manual_samples_are_honoured_without_smoothing() {
        let (img, _, _) = scene();
        let samples = manual_grid(7, 5);
        let opts = SplineOptions {
            smoothing: 0.0,
            ..Default::default()
        };
        let m = model(&img, &samples, &opts).unwrap();
        let meas = measure(&img, &samples, opts.box_size);
        let mut worst = 0.0f32;
        let mut spread = 0.0f32;
        for (s, v) in samples.iter().zip(&meas) {
            spread = spread.max((v[0] - meas[0][0]).abs());
            let (x, y) = px(*s, W, H);
            for (c, val) in v.iter().enumerate() {
                worst = worst.max((m.get(x, y, c) - val).abs());
            }
        }
        eprintln!(
            "grootste afwijking model - meetwaarde: {worst:.2e} (meetwaarden spreiden {spread:.3})"
        );
        assert!(worst < 1e-5, "model wijkt {worst} af van de meetwaarden");
    }

    /// Grootste afwijking van een kanaal tot het kleinste-kwadratenvlak erdoorheen.
    fn plane_deviation(p: &[f32], w: usize, h: usize) -> f32 {
        let mut a = [[0.0f64; 4]; 3];
        for y in 0..h {
            for x in 0..w {
                let r = [1.0, x as f64, y as f64];
                for i in 0..3 {
                    for j in 0..3 {
                        a[i][j] += r[i] * r[j];
                    }
                    a[i][3] += r[i] * p[y * w + x] as f64;
                }
            }
        }
        let m: Vec<f64> = a.iter().flatten().copied().collect();
        let (mm, b): (Vec<f64>, Vec<f64>) = (
            m.chunks(4).flat_map(|r| r[..3].to_vec()).collect(),
            m.chunks(4).map(|r| r[3]).collect(),
        );
        let c = solve(mm, b, 3, 1).unwrap();
        let mut worst = 0.0f64;
        for y in 0..h {
            for x in 0..w {
                let f = c[0] + c[1] * x as f64 + c[2] * y as f64;
                worst = worst.max((p[y * w + x] as f64 - f).abs());
            }
        }
        worst as f32
    }

    #[test]
    fn large_smoothing_gives_a_plane() {
        let (img, _, _) = scene();
        let samples = manual_grid(8, 6);
        let stiff = model(
            &img,
            &samples,
            &SplineOptions {
                smoothing: 1.0,
                ..Default::default()
            },
        )
        .unwrap();
        let loose = model(
            &img,
            &samples,
            &SplineOptions {
                smoothing: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        let ds = plane_deviation(stiff.plane(0), W, H);
        let dl = plane_deviation(loose.plane(0), W, H);
        eprintln!("afwijking van een vlak: smoothing 1 → {ds:.2e}, smoothing 0 → {dl:.2e}");
        assert!(ds < 5e-4, "smoothing 1 is geen vlak: {ds}");
        assert!(dl > 20.0 * ds);
    }

    #[test]
    fn divide_flattens_vignetting() {
        // vignettering cos⁴(atan(r/f)) (geen polynoom), sterren en ruis, mono
        let (w, h) = (240, 160);
        let vig = |x: usize, y: usize| {
            let r = ((x as f32 - 130.0).powi(2) + (y as f32 - 75.0).powi(2)).sqrt();
            (1.0 / (1.0 + (r / 180.0).powi(2))).powi(2)
        };
        let mut flat = vec![0.2f32; w * h];
        let stars = star_list();
        for &(x, y, a) in &stars {
            add_gaussian(
                &mut flat,
                w,
                h,
                x * 240.0 / 256.0,
                y * 160.0 / 192.0,
                a,
                3.0,
            );
        }
        let img = Image::from_fn(w, h, 1, |x, y, _| {
            flat[y * w + x] * vig(x, y) + 0.002 * gauss(y * w + x, 11)
        });
        let samples = auto_samples(&img, &SampleOptions::default());
        let (corr, model) = correct(
            &img,
            &samples,
            &SplineOptions {
                mode: Mode::Divide,
                ..Default::default()
            },
        )
        .unwrap();
        // achtergrond in vakjes van 16×16 (mediaan): voor en na
        let spread = |im: &Image| {
            let mut meds = vec![];
            for y0 in (0..h - 15).step_by(16) {
                for x0 in (0..w - 15).step_by(16) {
                    let mut v = vec![];
                    for y in y0..y0 + 16 {
                        v.extend_from_slice(&im.plane(0)[y * w + x0..y * w + x0 + 16]);
                    }
                    meds.push(stats::median(&v));
                }
            }
            let mx = meds.iter().cloned().fold(f32::MIN, f32::max);
            let mn = meds.iter().cloned().fold(f32::MAX, f32::min);
            (mx - mn) / mn
        };
        let before = spread(&img);
        let after = spread(&corr);
        // het model gedeeld door de echte vignettering moet overal gelijk zijn
        let ratio: Vec<f32> = (0..w * h)
            .map(|i| model.plane(0)[i] / vig(i % w, i / w))
            .collect();
        let rmax = ratio.iter().cloned().fold(f32::MIN, f32::max);
        let rmin = ratio.iter().cloned().fold(f32::MAX, f32::min);
        let vig_err = (rmax - rmin) / rmin;
        eprintln!(
            "{} punten; spreiding vakmedianen {before:.3} → {after:.4}; \
             model/vignettering top-tot-top {vig_err:.4}",
            samples.len()
        );
        assert!(before > 1.0);
        assert!(after < 0.05, "na delen nog {after}");
        assert!(vig_err < 0.03, "vignettering geschat met fout {vig_err}");
    }

    #[test]
    fn auto_samples_avoid_nebula_core_and_bright_stars() {
        let (img, _, _) = scene();
        let o = SampleOptions::default();
        let samples = auto_samples(&img, &o);
        let b = box_px(W, H, o.box_size) as f32;
        assert!(
            samples.len() >= 40,
            "te weinig punten over: {}",
            samples.len()
        );
        for s in &samples {
            let (x, y) = (s.x * W as f32 - 0.5, s.y * H as f32 - 0.5);
            let d = ((x - NEB.0).powi(2) + (y - NEB.1).powi(2)).sqrt();
            assert!(d > NEB.2 + b, "meetpunt {s:?} op de nevel (afstand {d})");
            for &(sx, sy, a) in star_list().iter().filter(|t| t.2 >= 0.3) {
                let inside = (sx - x).abs() <= b / 2.0 + 1.0 && (sy - y).abs() <= b / 2.0 + 1.0;
                assert!(!inside, "meetpunt {s:?} op heldere ster ({sx}, {sy}, {a})");
            }
        }
    }

    #[test]
    fn too_few_samples_and_mono() {
        let (img, signal, noise) = scene();
        let opts = SplineOptions::default();
        let two = [Sample { x: 0.2, y: 0.2 }, Sample { x: 0.8, y: 0.7 }];
        assert!(correct(&img, &two, &opts).is_err());
        assert!(model(&img, &[], &opts).is_err());
        let same = [Sample { x: 0.5, y: 0.5 }; 4];
        assert!(correct(&img, &same, &opts).is_err());
        let line: Vec<Sample> = (0..5)
            .map(|i| Sample {
                x: 0.1 + 0.2 * i as f32,
                y: 0.1 + 0.2 * i as f32,
            })
            .collect();
        let exact = SplineOptions {
            smoothing: 0.0,
            ..opts
        };
        assert!(correct(&img, &line, &exact).is_err());

        // mono: alleen het groene kanaal
        let mono = |im: &Image| Image {
            width: W,
            height: H,
            channels: 1,
            data: im.plane(1).to_vec(),
        };
        let img1 = mono(&img);
        let samples = auto_samples(&img1, &SampleOptions::default());
        let (corr, model) = correct(&img1, &samples, &opts).unwrap();
        assert_eq!((corr.channels, model.channels), (1, 1));
        assert!(corr.data.iter().all(|v| v.is_finite() && *v >= 0.0));
        let (rms, _, flux) = residual_stats(&corr, &mono(&signal), &mono(&noise));
        eprintln!(
            "mono: {} punten, rms {rms:.5}, flux {flux:.4}",
            samples.len()
        );
        assert!(rms < 0.002 && (flux - 1.0).abs() < 0.04);
    }

    #[test]
    fn clean_sky_keeps_almost_all_samples() {
        // gladde, niet-polynomiale gradiënt zonder objecten en met weinig ruis: de stijve
        // hulpfit past er net niet precies door, maar dat mag geen punten kosten
        let img = Image::from_fn(W, H, 3, |x, y, c| {
            gradient(x, y, c) + 0.0003 * gauss((c * H + y) * W + x, 21)
        });
        let o = SampleOptions::default();
        let samples = auto_samples(&img, &o);
        let total = o.per_row * 12;
        eprintln!("schone hemel: {} van {total} punten", samples.len());
        assert!(
            samples.len() * 10 >= total * 9,
            "{} van {total}",
            samples.len()
        );
    }

    #[test]
    fn sample_serde_roundtrip() {
        let s = vec![Sample { x: 0.25, y: 0.75 }];
        let j = serde_json::to_string(&s).unwrap();
        let back: Vec<Sample> = serde_json::from_str(&j).unwrap();
        assert_eq!(s, back);
    }

    /// Tijdmeting op een 20 MP-kleurbeeld met ~300 meetpunten:
    /// `cargo test --release -p nachtwacht-imaging bgspline -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn timing_20mp() {
        let (w, h) = (5472, 3648);
        let img = Image::from_fn(w, h, 3, |x, y, c| {
            let u = x as f32 / w as f32;
            let v = y as f32 / h as f32;
            0.05 + 0.02 * c as f32
                + 0.05 * (-u / 0.3).exp()
                + 0.03 * u * v
                + 0.002 * gauss((c * h + y) * w + x, 5)
        });
        let t = std::time::Instant::now();
        let auto = auto_samples(&img, &SampleOptions::default());
        let t_auto = t.elapsed();
        let samples = manual_grid(25, 12);
        let t = std::time::Instant::now();
        let (corr, _) = correct(&img, &samples, &SplineOptions::default()).unwrap();
        let t_corr = t.elapsed();
        eprintln!(
            "20 MP ({} threads): auto_samples {:.2?} ({} punten), correct met {} punten {:.2?}",
            threads(),
            t_auto,
            auto.len(),
            samples.len(),
            t_corr
        );
        assert!(corr.data.iter().all(|v| v.is_finite()));
        let many = manual_grid(30, 20);
        let t = std::time::Instant::now();
        let (corr, _) = correct(&img, &many, &SplineOptions::default()).unwrap();
        eprintln!("correct met {} punten {:.2?}", many.len(), t.elapsed());
        assert!(corr.data.iter().all(|v| v.is_finite()));
    }
}
