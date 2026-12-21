//! Frames per pixel samenvoegen (integreren) met uitschieters weggooien.
//!
//! Bronnen (openbare beschrijvingen, eigen implementatie):
//! * **Sigma-clipping**: klassiek; rond de mediaan, iteratief.
//! * **Winsorized sigma-clipping**: de sigma wordt robuust geschat door de waarden eerst te
//!   "winsoriseren" (alles buiten mediaan ± 1,5σ op die grens zetten) en de spreiding
//!   daarvan met 1,134 te vermenigvuldigen, herhaald tot ze stabiel is (Huber, *Robust
//!   Statistics*, 1981). Daarna gewone afwijzing met die sigma.
//! * **Percentile clipping**: een pixel valt af als hij meer dan een vast deel van de mediaan
//!   onder of boven die mediaan ligt. Goed bij weinig frames en bij sky-flats met sterren
//!   (Peris, tutorial *Master Calibration Frames*: bovengrens meestal < 0,02).
//!
//! Gegevens worden in stroken van rijen gelezen ([`crate::fits::RowReader`]), zodat ook
//! vijftig frames van 20 MP niet tegelijk in het geheugen hoeven.

use crate::fits::{FitsError, RowReader};
use crate::image::Image;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Rejection {
    /// Gewoon gemiddelde.
    None,
    /// Iteratieve sigma-clipping rond de mediaan.
    Sigma { low: f32, high: f32 },
    /// Winsorized sigma-clipping (aanrader bij ≥ 10 frames).
    Winsorized { low: f32, high: f32 },
    /// Percentile clipping, grenzen als fractie van de mediaan (bv. 0,1 en 0,02).
    Percentile { low: f32, high: f32 },
    /// Lineaire-fit-clipping: een rechte lijn door de gesorteerde waarden; wat aan de
    /// uiteinden meer dan `low`/`high` σ van de lijn ligt, valt af. Geschikt voor grote
    /// stapels (≥ 20 frames) waarin de helderheid per frame verloopt (opkomende maan,
    /// schemer), omdat de lijn dat verloop volgt waar een vaste mediaan dat niet kan.
    LinearFit { low: f32, high: f32 },
    /// Generalized ESD-toets (B. Rosner, Technometrics 25, 165, 1983): toetst één voor één
    /// de meest afwijkende waarde, met `significance` (bv. 0,05) en hooguit het deel
    /// `max_outliers` (bv. 0,3) uitschieters. Voor grote stapels (≥ 25 frames).
    Esd {
        significance: f32,
        max_outliers: f32,
    },
    /// De `low` laagste en `high` hoogste waarden vallen altijd af. Voor heel kleine stapels
    /// (3 tot 6 frames) waar een sigma niets zegt.
    MinMax { low: u32, high: u32 },
}

/// Kwantiel van de standaardnormale verdeling (P. J. Acklam's rationale benadering, relatieve
/// fout < 1,2·10⁻⁹).
fn normal_quantile(p: f64) -> f64 {
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383577518672690e+02,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let p = p.clamp(1e-300, 1.0 - 1e-16);
    if p < 0.02425 {
        let q = (-2.0 * p.ln()).sqrt();
        (((((C[0] * q + C[1]) * q + C[2]) * q + C[3]) * q + C[4]) * q + C[5])
            / ((((D[0] * q + D[1]) * q + D[2]) * q + D[3]) * q + 1.0)
    } else if p <= 1.0 - 0.02425 {
        let q = p - 0.5;
        let r = q * q;
        (((((A[0] * r + A[1]) * r + A[2]) * r + A[3]) * r + A[4]) * r + A[5]) * q
            / (((((B[0] * r + B[1]) * r + B[2]) * r + B[3]) * r + B[4]) * r + 1.0)
    } else {
        -normal_quantile(1.0 - p)
    }
}

/// Kwantiel van Students t met `nu` vrijheidsgraden: reeks rond het normale kwantiel
/// (Abramowitz & Stegun, *Handbook of Mathematical Functions*, 26.7.5). Goed genoeg voor de
/// ESD-toets vanaf een handvol vrijheidsgraden; voor 1 en 2 de exacte formules.
fn t_quantile(p: f64, nu: f64) -> f64 {
    if nu <= 1.0 {
        return (std::f64::consts::PI * (p - 0.5)).tan();
    }
    if nu <= 2.0 {
        let a = 4.0 * p * (1.0 - p);
        return 2.0 * (p - 0.5) * (2.0 / a.max(1e-300)).sqrt();
    }
    let z = normal_quantile(p);
    let (z3, z5, z7, z9) = (z.powi(3), z.powi(5), z.powi(7), z.powi(9));
    z + (z3 + z) / (4.0 * nu)
        + (5.0 * z5 + 16.0 * z3 + 3.0 * z) / (96.0 * nu * nu)
        + (3.0 * z7 + 19.0 * z5 + 17.0 * z3 - 15.0 * z) / (384.0 * nu.powi(3))
        + (79.0 * z9 + 776.0 * z7 + 1482.0 * z5 - 1920.0 * z3 - 945.0 * z) / (92160.0 * nu.powi(4))
}

/// Kritieke waarden λ₁..λ_r van de ESD-toets voor `n` waarden (Rosner 1983, vgl. 2.5).
fn esd_lambdas(n: usize, alpha: f64, r: usize) -> Vec<f32> {
    (1..=r)
        .map(|i| {
            let m = (n - i + 1) as f64; // waarden die nog over zijn
            let p = 1.0 - alpha / (2.0 * m);
            let nu = m - 2.0;
            if nu < 1.0 {
                return f32::INFINITY;
            }
            let t = t_quantile(p, nu);
            ((m - 1.0) * t / ((nu + t * t) * m).sqrt()) as f32
        })
        .collect()
}

thread_local! {
    /// De kritieke waarden van de laatste stapelgrootte: per pixel opnieuw rekenen is te duur.
    static ESD_CACHE: std::cell::RefCell<(usize, u32, usize, Vec<f32>)> =
        const { std::cell::RefCell::new((0, 0, 0, Vec::new())) };
}

/// Aantal uitschieters volgens de ESD-toets en het venster `[a, b)` van gesorteerde `vals`
/// dat overblijft.
fn esd_window(vals: &[f32], significance: f32, max_outliers: f32) -> (usize, usize) {
    let n = vals.len();
    let r = ((n as f32 * max_outliers.clamp(0.0, 0.5)).floor() as usize).min(n.saturating_sub(3));
    if r == 0 {
        return (0, n);
    }
    ESD_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if (c.0, c.1, c.2) != (n, significance.to_bits(), r) {
            *c = (
                n,
                significance.to_bits(),
                r,
                esd_lambdas(n, significance.clamp(1e-6, 0.5) as f64, r),
            );
        }
        let (mut a, mut b) = (0usize, n);
        let mut keep = (0usize, n);
        // lopende som en kwadraatsom van het venster
        let mut sum: f64 = vals.iter().map(|v| *v as f64).sum();
        let mut sq: f64 = vals.iter().map(|v| (*v as f64).powi(2)).sum();
        for lambda in c.3.iter() {
            let m = (b - a) as f64;
            let mean = sum / m;
            let var = ((sq - m * mean * mean) / (m - 1.0)).max(0.0);
            let sd = var.sqrt();
            if sd <= 0.0 {
                break;
            }
            let (lo, hi) = (mean - vals[a] as f64, vals[b - 1] as f64 - mean);
            let (dev, x) = if hi >= lo {
                b -= 1;
                (hi, vals[b] as f64)
            } else {
                a += 1;
                (lo, vals[a - 1] as f64)
            };
            sum -= x;
            sq -= x * x;
            // de laatste stap waarin de toets nog slaagt, bepaalt het aantal uitschieters
            if dev / sd > *lambda as f64 {
                keep = (a, b);
            }
        }
        keep
    })
}

/// Venster `[a, b)` na lineaire-fit-clipping van gesorteerde `vals`.
fn linear_fit_window(vals: &[f32], low: f32, high: f32) -> (usize, usize) {
    let (mut a, mut b) = (0usize, vals.len());
    loop {
        let m = b - a;
        if m < 5 {
            break;
        }
        // kleinste kwadraten y = c0 + c1·(i − midden)
        let mid = (m as f64 - 1.0) / 2.0;
        let (mut sy, mut sxy, mut sxx) = (0f64, 0f64, 0f64);
        for (i, v) in vals[a..b].iter().enumerate() {
            let x = i as f64 - mid;
            sy += *v as f64;
            sxy += x * *v as f64;
            sxx += x * x;
        }
        let (c0, c1) = (sy / m as f64, sxy / sxx.max(1e-300));
        let at = |i: usize| c0 + c1 * (i as f64 - mid);
        // gemiddelde absolute afwijking van de lijn, als σ (× √(π/2) voor een normale verdeling)
        let mad = vals[a..b]
            .iter()
            .enumerate()
            .map(|(i, v)| (*v as f64 - at(i)).abs())
            .sum::<f64>()
            / m as f64;
        let s = mad * 1.2533;
        if s <= 0.0 {
            break;
        }
        let (na, nb) = (a, b);
        while b - a > 3 && at(a - na) - vals[a] as f64 > low as f64 * s {
            a += 1;
        }
        while b - a > 3 && vals[b - 1] as f64 - at(b - 1 - na) > high as f64 * s {
            b -= 1;
        }
        if (a, b) == (na, nb) {
            break;
        }
    }
    (a, b)
}

impl Rejection {
    /// De methoden met hun naam op de opdrachtregel en in de app, met gangbare grenzen.
    pub const NAMES: [&'static str; 7] = [
        "winsor",
        "sigma",
        "lineair",
        "esd",
        "percentiel",
        "minmax",
        "geen",
    ];

    /// Methode bij een naam uit [`Self::NAMES`], met de gangbare grenzen.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "winsor" => Self::Winsorized {
                low: 3.0,
                high: 3.0,
            },
            "sigma" => Self::Sigma {
                low: 3.0,
                high: 3.0,
            },
            "lineair" => Self::LinearFit {
                low: 5.0,
                high: 3.5,
            },
            "esd" => Self::Esd {
                significance: 0.05,
                max_outliers: 0.3,
            },
            "percentiel" => Self::Percentile {
                low: 0.1,
                high: 0.02,
            },
            "minmax" => Self::MinMax { low: 1, high: 1 },
            "geen" => Self::None,
            _ => return None,
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Winsorized { .. } => "winsor",
            Self::Sigma { .. } => "sigma",
            Self::LinearFit { .. } => "lineair",
            Self::Esd { .. } => "esd",
            Self::Percentile { .. } => "percentiel",
            Self::MinMax { .. } => "minmax",
            Self::None => "geen",
        }
    }

    /// De twee grenzen als getallen (laag, hoog); bij ESD (deel uitschieters, significantie).
    pub fn limits(&self) -> Option<(f32, f32)> {
        match *self {
            Self::Winsorized { low, high }
            | Self::Sigma { low, high }
            | Self::LinearFit { low, high }
            | Self::Percentile { low, high } => Some((low, high)),
            Self::Esd {
                significance,
                max_outliers,
            } => Some((max_outliers, significance)),
            Self::MinMax { low, high } => Some((low as f32, high as f32)),
            Self::None => None,
        }
    }

    /// Dezelfde methode met andere grenzen (zie [`Self::limits`]); `None` laat een grens staan.
    pub fn with_limits(self, lo: Option<f32>, hi: Option<f32>) -> Self {
        let Some((l, h)) = self.limits() else {
            return self;
        };
        let (low, high) = (lo.unwrap_or(l), hi.unwrap_or(h));
        match self {
            Self::Winsorized { .. } => Self::Winsorized { low, high },
            Self::Sigma { .. } => Self::Sigma { low, high },
            Self::LinearFit { .. } => Self::LinearFit { low, high },
            Self::Percentile { .. } => Self::Percentile { low, high },
            Self::Esd { .. } => Self::Esd {
                significance: high,
                max_outliers: low,
            },
            Self::MinMax { .. } => Self::MinMax {
                low: low.max(0.0) as u32,
                high: high.max(0.0) as u32,
            },
            Self::None => Self::None,
        }
    }
}

/// Resultaat van één pixel: waarde en aantal afgewezen frames onder/boven.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Combined {
    pub value: f32,
    pub low: u32,
    pub high: u32,
}

fn median_sorted(v: &[f32]) -> f32 {
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Gemiddelde en steekproef-standaardafwijking (delen door n − 1).
fn mean_sd(v: &[f32]) -> (f32, f32) {
    let n = v.len() as f32;
    let m = v.iter().sum::<f32>() / n;
    let var = v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / (n - 1.0).max(1.0);
    (m, var.sqrt())
}

/// Robuuste sigma via winsoriseren (Huber): grens mediaan ± 1,5σ, correctie 1,134.
fn winsorized_sigma(sorted: &[f32], m: f32) -> f32 {
    let (_, mut s) = mean_sd(sorted);
    let mut w = sorted.to_vec();
    for _ in 0..20 {
        if s <= 0.0 {
            break;
        }
        let (lo, hi) = (m - 1.5 * s, m + 1.5 * s);
        for (wi, v) in w.iter_mut().zip(sorted) {
            *wi = v.clamp(lo, hi);
        }
        let s_new = 1.134 * mean_sd(&w).1;
        let done = (s_new - s).abs() <= 5e-4 * s;
        s = s_new;
        if done {
            break;
        }
    }
    s
}

/// Voeg de waarden van één pixel samen. `v` wordt gesorteerd (werkgeheugen).
pub fn combine(v: &mut [f32], rej: Rejection) -> Combined {
    let mut pairs: Vec<(f32, f32)> = v.iter().map(|x| (*x, 1.0)).collect();
    combine_weighted(&mut pairs, rej)
}

/// Als [`combine`], met een gewicht per waarde: (waarde, gewicht). NaN telt niet mee
/// (bijvoorbeeld buiten de rand van een uitgelijnd frame).
pub fn combine_weighted(v: &mut [(f32, f32)], rej: Rejection) -> Combined {
    v.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    // NaN sorteert achteraan (total_cmp): afknippen
    let n = v.iter().take_while(|p| !p.0.is_nan()).count();
    let v = &v[..n];
    let wmean = |s: &[(f32, f32)]| {
        let (num, den) = s.iter().fold((0f64, 0f64), |a, p| {
            (a.0 + (p.0 * p.1) as f64, a.1 + p.1 as f64)
        });
        if den > 0.0 {
            (num / den) as f32
        } else {
            s.iter().map(|p| p.0).sum::<f32>() / s.len().max(1) as f32
        }
    };
    if n == 0 {
        return Combined {
            value: f32::NAN,
            low: 0,
            high: 0,
        };
    }
    if n < 3 || rej == Rejection::None {
        return Combined {
            value: wmean(v),
            low: 0,
            high: 0,
        };
    }
    let vals: Vec<f32> = v.iter().map(|p| p.0).collect();
    // `vals` is gesorteerd; we houden het venster [a, b) over
    let (mut a, mut b) = (0usize, n);
    match rej {
        Rejection::None => {}
        Rejection::Percentile { low, high } => {
            let m = median_sorted(&vals);
            let base = m.abs().max(1e-12);
            while a < b && (m - vals[a]) > low * base {
                a += 1;
            }
            while b > a && (vals[b - 1] - m) > high * base {
                b -= 1;
            }
        }
        Rejection::LinearFit { low, high } => (a, b) = linear_fit_window(&vals, low, high),
        Rejection::Esd {
            significance,
            max_outliers,
        } => (a, b) = esd_window(&vals, significance, max_outliers),
        Rejection::MinMax { low, high } => {
            // er blijft altijd minstens één waarde over
            let (lo, hi) = (low as usize, high as usize);
            if lo + hi < n {
                a = lo;
                b = n - hi;
            }
        }
        Rejection::Sigma { low, high } | Rejection::Winsorized { low, high } => {
            let winsor = matches!(rej, Rejection::Winsorized { .. });
            loop {
                let w = &vals[a..b];
                if w.len() < 3 {
                    break;
                }
                let m = median_sorted(w);
                let s = if winsor {
                    winsorized_sigma(w, m)
                } else {
                    mean_sd(w).1
                };
                if s <= 0.0 {
                    break;
                }
                let (na, nb) = (a, b);
                while a < b && vals[a] < m - low * s {
                    a += 1;
                }
                while b > a && vals[b - 1] > m + high * s {
                    b -= 1;
                }
                if (a, b) == (na, nb) {
                    break;
                }
            }
        }
    }
    let value = if a < b {
        wmean(&v[a..b])
    } else {
        median_sorted(&vals)
    };
    Combined {
        value,
        low: a as u32,
        high: (n - b) as u32,
    }
}

/// Uitkomst van [`integrate_files`].
#[derive(Debug, Clone)]
pub struct Integration {
    pub image: Image,
    /// Fractie afgewezen pixels onder en boven (0..1).
    pub rejected_low: f64,
    pub rejected_high: f64,
    /// Per frame: fractie van zijn (geldige) waarden die is afgewezen.
    pub frame_rejected: Vec<f64>,
}

/// Voorbewerking per strook: `(frame, kanaal, eerste rij, rijen)`; mag de waarden aanpassen.
pub type Prep<'a> = dyn Fn(usize, usize, usize, &mut [f32]) + Sync + 'a;

/// Integreer bestanden per pixel. Elk frame wordt eerst door `prep` gehaald en dan met
/// `scale[i]` vermenigvuldigd (1 = geen normalisatie).
pub fn integrate_files(
    paths: &[PathBuf],
    rej: Rejection,
    scale: &[f32],
    prep: &Prep,
    progress: impl FnMut(usize, usize),
) -> Result<Integration, FitsError> {
    if paths.is_empty() {
        return Err(FitsError::Invalid("geen frames".into()));
    }
    let mut readers = paths
        .iter()
        .map(RowReader::open)
        .collect::<Result<Vec<_>, _>>()?;
    let (w, h, c) = (
        readers[0].width(),
        readers[0].height(),
        readers[0].channels(),
    );
    if readers
        .iter()
        .any(|r| (r.width(), r.height(), r.channels()) != (w, h, c))
    {
        return Err(FitsError::Invalid(
            "frames hebben niet allemaal hetzelfde formaat".into(),
        ));
    }
    let n = readers.len();
    let mut fetch = |i: usize, ch: usize, y0: usize, rows: usize| {
        let mut d = readers[i].rows(ch, y0, rows)?;
        prep(i, ch, y0, &mut d);
        let s = scale.get(i).copied().unwrap_or(1.0);
        if s != 1.0 {
            d.iter_mut().for_each(|v| *v *= s);
        }
        Ok(d)
    };
    integrate_with(n, (w, h, c), &mut fetch, rej, &[], progress)
}

/// Haalt rijen van een frame op: `(frame, kanaal, eerste rij, rijen)`.
pub type Fetch<'a> = dyn FnMut(usize, usize, usize, usize) -> Result<Vec<f32>, FitsError> + 'a;

/// De kern van het integreren: `n` frames van `(w, h, kanalen)`, per strook opgehaald via
/// `fetch`, per pixel samengevoegd met `rej` en `weights` (leeg = allemaal 1).
pub fn integrate_with(
    n: usize,
    (w, h, c): (usize, usize, usize),
    fetch: &mut Fetch,
    rej: Rejection,
    weights: &[f32],
    mut progress: impl FnMut(usize, usize),
) -> Result<Integration, FitsError> {
    let mut out = Image::new(w, h, c);
    let (mut lo, mut hi, mut tot) = (0u64, 0u64, 0u64);
    let mut per_frame = vec![(0u64, 0u64); n];
    // strook van ±32 MB aan invoer
    let strip = ((8 << 20) / (w * n).max(1)).clamp(1, h);
    let total = c * h.div_ceil(strip);
    let mut done = 0;
    for ch in 0..c {
        let mut y0 = 0;
        while y0 < h {
            let rows = strip.min(h - y0);
            let mut data = Vec::with_capacity(n);
            for i in 0..n {
                data.push(fetch(i, ch, y0, rows)?);
            }
            let dst = &mut out.plane_mut(ch)[y0 * w..(y0 + rows) * w];
            type Counts = (u64, u64, u64, Vec<(u64, u64)>);
            // per stuk geteld (gehele getallen: de som hangt niet af van de verdeling)
            let counts: Vec<Counts> =
                crate::par::chunks_mut_map(dst, crate::par::CHUNK / 4, |start, part| {
                    let mut buf = vec![(0f32, 1f32); n];
                    let (mut l, mut hh, mut used) = (0u64, 0u64, 0u64);
                    // per frame: (afgewezen, geldig)
                    let mut pf = vec![(0u64, 0u64); n];
                    for (j, o) in part.iter_mut().enumerate() {
                        let idx = start + j;
                        for (k, (b, d)) in buf.iter_mut().zip(&data).enumerate() {
                            *b = (d[idx], weights.get(k).copied().unwrap_or(1.0));
                        }
                        let r = combine_weighted(&mut buf, rej);
                        *o = if r.value.is_nan() { 0.0 } else { r.value };
                        l += r.low as u64;
                        hh += r.high as u64;
                        let valid = buf.iter().filter(|p| !p.0.is_nan()).count();
                        used += valid as u64;
                        // welke frames vielen af: buiten [laagste, hoogste behouden]
                        let (a, b) = (r.low as usize, valid - r.high as usize);
                        let (lo, hi) = if a < b {
                            (buf[a].0, buf[b - 1].0)
                        } else {
                            (f32::INFINITY, f32::NEG_INFINITY)
                        };
                        for (k, d) in data.iter().enumerate() {
                            let v = d[idx];
                            if v.is_nan() {
                                continue;
                            }
                            pf[k].1 += 1;
                            if (r.low > 0 && v < lo) || (r.high > 0 && v > hi) {
                                pf[k].0 += 1;
                            }
                        }
                    }
                    (l, hh, used, pf)
                });
            for (l, hh, u, pf) in counts {
                lo += l;
                hi += hh;
                tot += u;
                for (acc, p) in per_frame.iter_mut().zip(pf) {
                    acc.0 += p.0;
                    acc.1 += p.1;
                }
            }
            y0 += rows;
            done += 1;
            progress(done, total);
        }
    }
    let tot = tot.max(1) as f64;
    Ok(Integration {
        image: out,
        rejected_low: lo as f64 / tot,
        rejected_high: hi as f64 / tot,
        frame_rejected: per_frame
            .iter()
            .map(|(r, v)| *r as f64 / (*v).max(1) as f64)
            .collect(),
    })
}

/// Bestanden uit argumenten: een map wordt vervangen door zijn FITS-bestanden (gesorteerd).
pub fn expand_paths(args: &[String]) -> std::io::Result<Vec<PathBuf>> {
    let mut out = vec![];
    for a in args {
        let p = PathBuf::from(a);
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ["fits", "fit", "fts"].contains(&e.to_lowercase().as_str())
                    })
                })
                .collect();
            v.sort();
            out.extend(v);
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits;

    #[test]
    fn combine_rejects_outliers() {
        let base = [1.0, 1.02, 0.98, 1.01, 0.99, 1.0, 1.03, 0.97, 1.0, 1.01];
        let mut v: Vec<f32> = base.iter().copied().chain([5.0, -3.0]).collect();
        let r = combine(
            &mut v,
            Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
        );
        assert!((r.value - 1.001).abs() < 0.01, "{r:?}");
        assert_eq!((r.low, r.high), (1, 1));
        let mut v: Vec<f32> = base.iter().copied().chain([5.0]).collect();
        let r = combine(
            &mut v,
            Rejection::Sigma {
                low: 3.0,
                high: 3.0,
            },
        );
        assert_eq!(r.high, 1);
        // percentile: ster in een sky-flat (5 % boven de mediaan) eruit, 1 % erin
        let mut v = vec![1.0, 1.0, 1.01, 0.995, 1.05];
        let r = combine(
            &mut v,
            Rejection::Percentile {
                low: 0.1,
                high: 0.02,
            },
        );
        assert_eq!((r.low, r.high), (0, 1));
        let mut v = vec![2.0, 4.0];
        assert_eq!(
            combine(
                &mut v,
                Rejection::Winsorized {
                    low: 3.0,
                    high: 3.0
                }
            )
            .value,
            3.0
        );
    }

    #[test]
    fn integrates_files_in_strips() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = vec![];
        for i in 0..7 {
            let img = Image::from_fn(13, 11, 1, |x, y, _| {
                let hot = i == 3 && x == 5 && y == 4;
                if hot {
                    1.0
                } else {
                    0.1 + 0.001 * (x + y) as f32 + 0.002 * ((i * 7 + x * 3 + y) % 5) as f32
                }
            });
            let p = dir.path().join(format!("f{i}.fits"));
            fits::write(&p, &img, None).unwrap();
            paths.push(p);
        }
        let r = integrate_files(
            &paths,
            Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
            &[],
            &|_, _, _, _| {},
            |_, _| {},
        )
        .unwrap();
        let v = r.image.get(5, 4, 0);
        assert!((v - 0.109 - 0.004).abs() < 0.003, "{v}");
        assert!(r.rejected_high > 0.0);
        // het hete pixel zit in frame 3
        assert!(r.frame_rejected[3] > 0.0);
        assert!(r.frame_rejected[3] >= r.frame_rejected[0]);
        // prep en schaal worden toegepast
        let r = integrate_files(
            &paths,
            Rejection::None,
            &[2.0; 7],
            &|_, _, _, d| d.iter_mut().for_each(|v| *v = 0.25),
            |_, _| {},
        )
        .unwrap();
        assert!(r.image.data.iter().all(|v| (*v - 0.5).abs() < 1e-6));
    }

    #[test]
    fn t_quantiles_match_the_tables() {
        // tabelwaarden (tweezijdig 5% en 1%)
        for (p, nu, want) in [
            (0.975, 10.0, 2.228),
            (0.975, 30.0, 2.042),
            (0.995, 20.0, 2.845),
            (0.975, 5.0, 2.571),
            (0.975, 2.0, 4.303),
            (0.975, 1.0, 12.706),
        ] {
            let got = t_quantile(p, nu);
            assert!(
                (got - want).abs() < 0.012 * want,
                "t({p}, {nu}) = {got}, tabel {want}"
            );
        }
        assert!((normal_quantile(0.975) - 1.959964).abs() < 1e-5);
        // Rosner (1983): n = 54, α = 0,05 geeft λ₁ = 3,158 en λ₁₀ = 3,089... (tabel in het
        // NIST/SEMATECH e-Handbook, 1.3.5.17.3)
        let l = esd_lambdas(54, 0.05, 10);
        assert!(
            (l[0] - 3.158).abs() < 0.01 && (l[9] - 3.089).abs() < 0.01,
            "{l:?}"
        );
    }

    #[test]
    fn new_rejections_remove_outliers_and_keep_clean_data() {
        // 30 nette waarden rond 100 met een satelliet (hoog) en een dode pixel (laag)
        let clean: Vec<f32> = (0..30)
            .map(|k| 100.0 + ((k * 37 % 30) as f32 - 14.5) * 0.2)
            .collect();
        let mut dirty = clean.clone();
        dirty[3] = 400.0;
        dirty[17] = 250.0;
        dirty[9] = 0.0;
        for rej in [
            Rejection::LinearFit {
                low: 4.0,
                high: 3.0,
            },
            Rejection::Esd {
                significance: 0.05,
                max_outliers: 0.3,
            },
        ] {
            let c = combine(&mut dirty.clone(), rej);
            assert_eq!((c.low, c.high), (1, 2), "{rej:?}");
            assert!((c.value - 100.0).abs() < 0.3, "{rej:?}: {}", c.value);
            // zonder uitschieters blijft (bijna) alles staan
            let c = combine(&mut clean.clone(), rej);
            assert!(c.low + c.high <= 1, "{rej:?}: {c:?}");
        }
        let c = combine(&mut dirty.clone(), Rejection::MinMax { low: 1, high: 2 });
        assert_eq!((c.low, c.high), (1, 2));
        assert!((c.value - 100.0).abs() < 0.3);
        // te veel gevraagd: niets afwijzen in plaats van niets overhouden
        let c = combine(&mut [1.0, 2.0, 3.0], Rejection::MinMax { low: 2, high: 2 });
        assert_eq!((c.low, c.high, c.value), (0, 0, 2.0));
        // lineaire fit volgt een verloop: een oplopende reeks zonder uitschieters blijft heel
        let mut ramp: Vec<f32> = (0..40).map(|k| 50.0 + k as f32).collect();
        let c = combine(
            &mut ramp,
            Rejection::LinearFit {
                low: 3.0,
                high: 3.0,
            },
        );
        assert_eq!((c.low, c.high), (0, 0));
    }
}
