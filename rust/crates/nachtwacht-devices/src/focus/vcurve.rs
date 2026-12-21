//! De V-curve: HFR tegen focuserstand, en drie manieren om het minimum te vinden.
//!
//! - **Hyperbool** HFR(x) = a·√(1 + ((x − c)/b)²). Dit is de vorm die je krijgt als de
//!   onscherpte lineair met de afstand tot focus groeit en kwadratisch optelt bij de seeing: ver
//!   weg twee rechte lijnen (helling ±a/b), dichtbij een ronde bodem op hoogte a. Gefit met
//!   gewogen kleinste kwadraten: voor vaste (c, b) is a lineair (gesloten vorm), (c, ln b)
//!   met Nelder-Mead vanuit een raster.
//! - **Parabool** door de punten rond het laagste punt (gewone kwadratische regressie); alleen
//!   goed dicht bij focus.
//! - **Trendlijnen** (Weber & Brady 2001): een rechte door de punten links en een door de
//!   punten rechts van het laagste punt, het snijpunt is de focus.
//!
//! Robuust: iteratief herwogen (Huber, k = 1,5 × 1,4826 × MAD van de residuen) en daarna
//! punten met een residu boven 3,5 × die spreiding als uitschieter weg (hoogstens een kwart).
//! R² = 1 − SS_res/SS_tot over de punten die meetellen. Een passing met R² onder de grens, een
//! minimum buiten het gemeten bereik (meer dan een halve stap) of een verkeerde vorm (bolle
//! parabool, trendlijnen met de verkeerde helling) wordt afgewezen.

use serde::{Deserialize, Serialize};

/// Welke passing de autofocus gebruikt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FitMethod {
    /// Hyperbool als die goed is, anders parabool, anders trendlijnen.
    #[default]
    #[serde(rename = "automatisch")]
    Auto,
    #[serde(rename = "hyperbool")]
    Hyperbola,
    #[serde(rename = "parabool")]
    Parabola,
    #[serde(rename = "trendlijnen")]
    Trend,
}

impl FitMethod {
    pub const ALL: [FitMethod; 4] = [
        FitMethod::Auto,
        FitMethod::Hyperbola,
        FitMethod::Parabola,
        FitMethod::Trend,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FitMethod::Auto => nachtwacht_i18n::tr!("automatisch"),
            FitMethod::Hyperbola => nachtwacht_i18n::tr!("hyperbool"),
            FitMethod::Parabola => nachtwacht_i18n::tr!("parabool"),
            FitMethod::Trend => nachtwacht_i18n::tr!("trendlijnen"),
        }
    }
}

/// Soort van een uitgevoerde passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FitKind {
    #[serde(rename = "hyperbool")]
    Hyperbola,
    #[serde(rename = "parabool")]
    Parabola,
    #[serde(rename = "trendlijnen")]
    Trend,
}

impl FitKind {
    pub fn label(self) -> &'static str {
        match self {
            FitKind::Hyperbola => nachtwacht_i18n::tr!("hyperbool"),
            FitKind::Parabola => nachtwacht_i18n::tr!("parabool"),
            FitKind::Trend => nachtwacht_i18n::tr!("trendlijnen"),
        }
    }
}

/// Eén meetpunt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VPoint {
    pub x: f64,
    pub y: f64,
}

/// Een passing met zijn kwaliteit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fit {
    pub kind: FitKind,
    /// Stand van het minimum.
    pub best_x: f64,
    /// HFR in het minimum (volgens de passing).
    pub min_y: f64,
    pub r2: f64,
    /// Hyperbool: [a, b, c]; parabool: [p0, p1, p2]; trend: [m1, b1, m2, b2].
    pub params: Vec<f64>,
    /// Indexen van punten die als uitschieter niet meetelden.
    pub outliers: Vec<usize>,
}

impl Fit {
    /// De passing op stand `x`.
    pub fn eval(&self, x: f64) -> f64 {
        let p = &self.params;
        match self.kind {
            FitKind::Hyperbola => p[0] * (1.0 + ((x - p[2]) / p[1]).powi(2)).sqrt(),
            FitKind::Parabola => p[0] + p[1] * x + p[2] * x * x,
            FitKind::Trend => (p[0] * x + p[1]).max(p[2] * x + p[3]),
        }
    }
}

/// Alle passingen en de keuze.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct VCurve {
    pub hyperbola: Option<Fit>,
    pub parabola: Option<Fit>,
    pub trend: Option<Fit>,
    pub chosen: Option<Fit>,
    /// Waarom niets gekozen is (leeg als er wel iets gekozen is).
    pub reason: String,
}

fn r_squared(pts: &[VPoint], w: &[f64], f: impl Fn(f64) -> f64) -> f64 {
    let sw: f64 = w.iter().sum();
    if sw <= 0.0 {
        return 0.0;
    }
    let mean = pts.iter().zip(w).map(|(p, w)| p.y * w).sum::<f64>() / sw;
    let ss_tot: f64 = pts
        .iter()
        .zip(w)
        .map(|(p, w)| w * (p.y - mean).powi(2))
        .sum();
    let ss_res: f64 = pts
        .iter()
        .zip(w)
        .map(|(p, w)| w * (p.y - f(p.x)).powi(2))
        .sum();
    if ss_tot <= 0.0 {
        return 0.0;
    }
    1.0 - ss_res / ss_tot
}

fn median(v: &[f64]) -> f64 {
    super::metrics::median(v)
}

/// Herwegen en uitschieters weg: geeft gewichten (0 = uitschieter).
fn reweight(res: &[f64], outlier_budget: usize) -> (Vec<f64>, Vec<usize>) {
    let abs: Vec<f64> = res.iter().map(|r| r.abs()).collect();
    let s = (1.4826 * median(&abs)).max(1e-9);
    let k = 1.5 * s;
    let mut w: Vec<f64> = abs
        .iter()
        .map(|a| if *a <= k { 1.0 } else { k / a })
        .collect();
    let mut idx: Vec<usize> = (0..res.len()).filter(|&i| abs[i] > 3.5 * s).collect();
    idx.sort_by(|a, b| abs[*b].total_cmp(&abs[*a]));
    idx.truncate(outlier_budget);
    for &i in &idx {
        w[i] = 0.0;
    }
    idx.sort_unstable();
    (w, idx)
}

fn hyper_a(pts: &[VPoint], w: &[f64], c: f64, b: f64) -> (f64, f64) {
    let (mut num, mut den) = (0f64, 0f64);
    let g: Vec<f64> = pts
        .iter()
        .map(|p| (1.0 + ((p.x - c) / b).powi(2)).sqrt())
        .collect();
    for ((p, gi), wi) in pts.iter().zip(&g).zip(w) {
        num += wi * p.y * gi;
        den += wi * gi * gi;
    }
    let a = if den > 0.0 { num / den } else { 0.0 };
    let sse: f64 = pts
        .iter()
        .zip(&g)
        .zip(w)
        .map(|((p, gi), wi)| wi * (p.y - a * gi).powi(2))
        .sum();
    (a, sse)
}

/// Nelder-Mead in twee dimensies.
fn nelder_mead(f: impl Fn(f64, f64) -> f64, start: (f64, f64), step: (f64, f64)) -> (f64, f64) {
    let mut s = [
        start,
        (start.0 + step.0, start.1),
        (start.0, start.1 + step.1),
    ];
    let mut v = s.map(|p| f(p.0, p.1));
    for _ in 0..300 {
        let mut idx = [0usize, 1, 2];
        idx.sort_by(|a, b| v[*a].total_cmp(&v[*b]));
        let (b, m, w) = (idx[0], idx[1], idx[2]);
        let c = ((s[b].0 + s[m].0) / 2.0, (s[b].1 + s[m].1) / 2.0);
        let r = (2.0 * c.0 - s[w].0, 2.0 * c.1 - s[w].1);
        let fr = f(r.0, r.1);
        if fr < v[b] {
            let e = (3.0 * c.0 - 2.0 * s[w].0, 3.0 * c.1 - 2.0 * s[w].1);
            let fe = f(e.0, e.1);
            if fe < fr {
                s[w] = e;
                v[w] = fe;
            } else {
                s[w] = r;
                v[w] = fr;
            }
        } else if fr < v[m] {
            s[w] = r;
            v[w] = fr;
        } else {
            let k = ((c.0 + s[w].0) / 2.0, (c.1 + s[w].1) / 2.0);
            let fk = f(k.0, k.1);
            if fk < v[w] {
                s[w] = k;
                v[w] = fk;
            } else {
                for i in [m, w] {
                    s[i] = ((s[i].0 + s[b].0) / 2.0, (s[i].1 + s[b].1) / 2.0);
                    v[i] = f(s[i].0, s[i].1);
                }
            }
        }
        let spread = (v[w] - v[b]).abs();
        if spread < 1e-12 * (1.0 + v[b].abs()) {
            break;
        }
    }
    let mut best = 0;
    for i in 1..3 {
        if v[i] < v[best] {
            best = i;
        }
    }
    s[best]
}

/// Hyperbool door de punten.
pub fn fit_hyperbola(pts: &[VPoint]) -> Option<Fit> {
    if pts.len() < 4 {
        return None;
    }
    let xmin = pts.iter().map(|p| p.x).fold(f64::MAX, f64::min);
    let xmax = pts.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    let span = (xmax - xmin).max(1.0);
    let budget = (pts.len() / 4).min(2);
    let mut w = vec![1.0; pts.len()];
    let mut outliers = Vec::new();
    let mut best = (0.0, span / 4.0);
    for round in 0..4 {
        // raster als begin
        let mut start = (f64::MAX, (xmin + xmax) / 2.0, (span / 4.0).ln());
        for i in 0..=20 {
            let c = xmin - 0.25 * span + 1.5 * span * i as f64 / 20.0;
            for j in 0..=12 {
                let b = span * 0.01 * (100f64).powf(j as f64 / 12.0);
                let (_, sse) = hyper_a(pts, &w, c, b);
                if sse < start.0 {
                    start = (sse, c, b.ln());
                }
            }
        }
        let (c, lb) = nelder_mead(
            |c, lb| hyper_a(pts, &w, c, lb.exp().clamp(1e-6, 1e9)).1,
            (start.1, start.2),
            (span * 0.05, 0.3),
        );
        best = (c, lb.exp().clamp(1e-6, 1e9));
        if round == 3 {
            break;
        }
        let (a, _) = hyper_a(pts, &w, best.0, best.1);
        let res: Vec<f64> = pts
            .iter()
            .map(|p| p.y - a * (1.0 + ((p.x - best.0) / best.1).powi(2)).sqrt())
            .collect();
        let (nw, out) = reweight(&res, budget);
        w = nw;
        outliers = out;
    }
    let (a, _) = hyper_a(pts, &w, best.0, best.1);
    if !(a.is_finite() && a > 0.0) {
        return None;
    }
    let f = Fit {
        kind: FitKind::Hyperbola,
        best_x: best.0,
        min_y: a,
        r2: 0.0,
        params: vec![a, best.1, best.0],
        outliers: outliers.clone(),
    };
    let wr: Vec<f64> = (0..pts.len())
        .map(|i| if outliers.contains(&i) { 0.0 } else { 1.0 })
        .collect();
    let r2 = r_squared(pts, &wr, |x| f.eval(x));
    Some(Fit { r2, ..f })
}

/// Gewogen kleinste kwadraten voor een polynoom van graad `deg` (≤ 2).
fn poly(pts: &[VPoint], w: &[f64], deg: usize) -> Option<Vec<f64>> {
    let n = deg + 1;
    // genormaliseerde x tegen slechte conditie
    let mx = pts.iter().map(|p| p.x).sum::<f64>() / pts.len() as f64;
    let sx = (pts.iter().map(|p| (p.x - mx).powi(2)).sum::<f64>() / pts.len() as f64)
        .sqrt()
        .max(1e-9);
    let mut a = vec![vec![0f64; n + 1]; n];
    for (p, wi) in pts.iter().zip(w) {
        let t = (p.x - mx) / sx;
        let pw: Vec<f64> = (0..2 * n).map(|k| t.powi(k as i32)).collect();
        for r in 0..n {
            for c in 0..n {
                a[r][c] += wi * pw[r + c];
            }
            a[r][n] += wi * p.y * pw[r];
        }
    }
    // Gauss-eliminatie
    for col in 0..n {
        let piv = (col..n).max_by(|i, j| a[*i][col].abs().total_cmp(&a[*j][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        let pivot = a[col].clone();
        for (r, row) in a.iter_mut().enumerate().take(n) {
            if r != col {
                let f = row[col] / pivot[col];
                for (x, p) in row[col..=n].iter_mut().zip(&pivot[col..=n]) {
                    *x -= f * p;
                }
            }
        }
    }
    let q: Vec<f64> = (0..n).map(|i| a[i][n] / a[i][i]).collect();
    // terug naar x: y = Σ q_k ((x − mx)/sx)^k
    Some(match deg {
        1 => vec![q[0] - q[1] * mx / sx, q[1] / sx],
        _ => {
            let (q0, q1, q2) = (q[0], q[1], q[2]);
            vec![
                q0 - q1 * mx / sx + q2 * mx * mx / (sx * sx),
                q1 / sx - 2.0 * q2 * mx / (sx * sx),
                q2 / (sx * sx),
            ]
        }
    })
}

/// Parabool door de punten rond het laagste punt (hoogstens 7).
pub fn fit_parabola(pts: &[VPoint]) -> Option<Fit> {
    if pts.len() < 3 {
        return None;
    }
    let mut sorted: Vec<VPoint> = pts.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));
    let imin = (0..sorted.len())
        .min_by(|a, b| sorted[*a].y.total_cmp(&sorted[*b].y))
        .unwrap_or(0);
    let half = 3usize;
    let lo = imin.saturating_sub(half);
    let hi = (imin + half + 1).min(sorted.len());
    let (lo, hi) = if hi - lo < 5 && sorted.len() >= 5 {
        if lo == 0 {
            (0, 5.min(sorted.len()))
        } else {
            (sorted.len().saturating_sub(5), sorted.len())
        }
    } else {
        (lo, hi)
    };
    let sel = &sorted[lo..hi];
    let mut w = vec![1.0; sel.len()];
    let mut outliers_local = Vec::new();
    let mut p = poly(sel, &w, 2)?;
    if sel.len() >= 5 {
        let res: Vec<f64> = sel
            .iter()
            .map(|q| q.y - (p[0] + p[1] * q.x + p[2] * q.x * q.x))
            .collect();
        let (nw, out) = reweight(&res, 1);
        if !out.is_empty() {
            w = nw
                .iter()
                .map(|x| if *x == 0.0 { 0.0 } else { 1.0 })
                .collect();
            outliers_local = out;
            p = poly(sel, &w, 2)?;
        }
    }
    if p[2] <= 0.0 {
        return None;
    }
    let best_x = -p[1] / (2.0 * p[2]);
    let f = Fit {
        kind: FitKind::Parabola,
        best_x,
        min_y: p[0] + p[1] * best_x + p[2] * best_x * best_x,
        r2: 0.0,
        params: p,
        outliers: Vec::new(),
    };
    let r2 = r_squared(sel, &w, |x| f.eval(x));
    // uitschieters terug naar indexen van de oorspronkelijke lijst
    let outliers = outliers_local
        .iter()
        .filter_map(|&i| {
            let q = sel[i];
            pts.iter().position(|o| o.x == q.x && o.y == q.y)
        })
        .collect();
    Some(Fit { r2, outliers, ..f })
}

/// Trendlijnen links en rechts van het laagste punt.
pub fn fit_trend(pts: &[VPoint]) -> Option<Fit> {
    if pts.len() < 5 {
        return None;
    }
    let imin = (0..pts.len()).min_by(|a, b| pts[*a].y.total_cmp(&pts[*b].y))?;
    let xm = pts[imin].x;
    let ymin = pts[imin].y;
    // de vlakke bodem doet niet mee: alleen punten duidelijk boven het minimum
    let left: Vec<VPoint> = pts
        .iter()
        .filter(|p| p.x < xm && p.y > 1.15 * ymin)
        .copied()
        .collect();
    let right: Vec<VPoint> = pts
        .iter()
        .filter(|p| p.x > xm && p.y > 1.15 * ymin)
        .copied()
        .collect();
    if left.len() < 2 || right.len() < 2 {
        return None;
    }
    let l = poly(&left, &vec![1.0; left.len()], 1)?;
    let r = poly(&right, &vec![1.0; right.len()], 1)?;
    let (b1, m1, b2, m2) = (l[0], l[1], r[0], r[1]);
    if m1 >= 0.0 || m2 <= 0.0 {
        return None;
    }
    let x = (b2 - b1) / (m1 - m2);
    let f = Fit {
        kind: FitKind::Trend,
        best_x: x,
        min_y: m1 * x + b1,
        r2: 0.0,
        params: vec![m1, b1, m2, b2],
        outliers: Vec::new(),
    };
    let used: Vec<VPoint> = left.iter().chain(&right).copied().collect();
    let r2 = r_squared(&used, &vec![1.0; used.len()], |x| f.eval(x));
    Some(Fit { r2, ..f })
}

/// Alle passingen en de keuze volgens `method`. `step` is de stapgrootte (voor "binnen het
/// gemeten bereik"), `min_r2` de ondergrens voor R².
pub fn analyse(pts: &[VPoint], method: FitMethod, min_r2: f64, step: f64) -> VCurve {
    let mut v = VCurve {
        hyperbola: fit_hyperbola(pts),
        parabola: fit_parabola(pts),
        trend: fit_trend(pts),
        ..VCurve::default()
    };
    if pts.len() < 3 {
        v.reason = nachtwacht_i18n::tr!("te weinig meetpunten").to_string();
        return v;
    }
    let xmin = pts.iter().map(|p| p.x).fold(f64::MAX, f64::min);
    let xmax = pts.iter().map(|p| p.x).fold(f64::MIN, f64::max);
    let slack = step.abs() * 0.5;
    let ok = |f: &Option<Fit>| -> Result<Fit, String> {
        let Some(f) = f else {
            return Err(nachtwacht_i18n::tr!("geen passing mogelijk").to_string());
        };
        if !f.best_x.is_finite() || f.best_x < xmin - slack || f.best_x > xmax + slack {
            return Err(nachtwacht_i18n::tr!(
                "{k}: minimum buiten het gemeten bereik",
                k = f.kind.label()
            ));
        }
        if f.r2 < min_r2 {
            return Err(nachtwacht_i18n::tr!(
                "{k}: R² {r} onder {m}",
                k = f.kind.label(),
                r = format!("{:.2}", f.r2),
                m = format!("{min_r2:.2}")
            ));
        }
        Ok(f.clone())
    };
    let order: &[&Option<Fit>] = match method {
        FitMethod::Auto => &[&v.hyperbola, &v.parabola, &v.trend],
        FitMethod::Hyperbola => &[&v.hyperbola],
        FitMethod::Parabola => &[&v.parabola],
        FitMethod::Trend => &[&v.trend],
    };
    let mut why = Vec::new();
    let mut chosen = None;
    for f in order {
        match ok(f) {
            Ok(f) => {
                chosen = Some(f);
                break;
            }
            Err(e) => why.push(e),
        }
    }
    if chosen.is_none() {
        v.reason = why.join("; ");
    }
    v.chosen = chosen;
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::synth::Rng;

    fn hyper(x: f64, a: f64, b: f64, c: f64) -> f64 {
        a * (1.0 + ((x - c) / b).powi(2)).sqrt()
    }

    fn curve(c: f64, noise: f64, seed: u64) -> Vec<VPoint> {
        let mut r = Rng::new(seed);
        (0..9)
            .map(|i| {
                let x = 24_700.0 + 75.0 * i as f64;
                VPoint {
                    x,
                    y: hyper(x, 1.8, 90.0, c) * (1.0 + noise * r.gauss()),
                }
            })
            .collect()
    }

    #[test]
    fn hyperbola_recovers_minimum() {
        let pts = curve(25_013.0, 0.0, 1);
        let f = fit_hyperbola(&pts).unwrap();
        assert!((f.best_x - 25_013.0).abs() < 1.0, "{f:?}");
        assert!((f.min_y - 1.8).abs() < 0.01);
        assert!(f.r2 > 0.999);
    }

    #[test]
    fn noisy_curves_stay_within_a_fraction_of_the_step() {
        for seed in 1..20 {
            let pts = curve(25_040.0, 0.03, seed);
            let v = analyse(&pts, FitMethod::Auto, 0.8, 75.0);
            let f = v.chosen.expect("passing");
            assert_eq!(f.kind, FitKind::Hyperbola);
            assert!(
                (f.best_x - 25_040.0).abs() < 25.0,
                "seed {seed}: {}",
                f.best_x
            );
        }
    }

    #[test]
    fn an_outlier_is_rejected() {
        let mut pts = curve(25_000.0, 0.01, 3);
        pts[5].y *= 2.2; // een opname met een vliegtuig of een windvlaag
        let f = fit_hyperbola(&pts).unwrap();
        assert!(f.outliers.contains(&5), "{f:?}");
        assert!((f.best_x - 25_000.0).abs() < 15.0, "{}", f.best_x);
        assert!(f.r2 > 0.95);
    }

    #[test]
    fn parabola_and_trend_agree_on_a_clean_curve() {
        let pts = curve(25_010.0, 0.0, 1);
        let p = fit_parabola(&pts).unwrap();
        let t = fit_trend(&pts).unwrap();
        assert!((p.best_x - 25_010.0).abs() < 15.0, "{p:?}");
        assert!((t.best_x - 25_010.0).abs() < 25.0, "{t:?}");
        assert!(t.r2 > 0.95);
    }

    #[test]
    fn bad_data_is_refused() {
        // vlak en willekeurig (wolken): geen V
        let mut r = Rng::new(5);
        let pts: Vec<VPoint> = (0..9)
            .map(|i| VPoint {
                x: 1000.0 + 50.0 * i as f64,
                y: 3.0 + 0.8 * r.gauss(),
            })
            .collect();
        let v = analyse(&pts, FitMethod::Auto, 0.8, 50.0);
        assert!(v.chosen.is_none(), "{v:?}");
        assert!(!v.reason.is_empty());
        // minimum buiten het bereik: alleen een helling gemeten
        let pts: Vec<VPoint> = (0..9)
            .map(|i| {
                let x = 24_000.0 + 50.0 * i as f64;
                VPoint {
                    x,
                    y: hyper(x, 1.8, 90.0, 25_000.0),
                }
            })
            .collect();
        let v = analyse(&pts, FitMethod::Auto, 0.8, 50.0);
        assert!(v.chosen.is_none(), "{v:?}");
    }
}
