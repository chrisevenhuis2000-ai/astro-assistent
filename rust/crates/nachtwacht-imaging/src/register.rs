//! Frames op elkaar leggen aan de hand van sterren.
//!
//! Koppelen met vierhoek-descriptoren, het idee uit Juan Conejero's tutorial over
//! StarAlignment (pixinsight.com: polygoondescriptoren met de twee verst uiteen liggende
//! sterren als assenstelsel) en zoals beschreven voor astrometry.net (D. Lang e.a., AJ 139,
//! 1782, 2010). Eigen implementatie:
//! 1. per ster vierhoeken met drie van zijn zes naaste buren;
//! 2. de verst uiteen liggende twee (A, B) worden (0,0) en (1,0); de andere twee (C, D) geven
//!    een code van vier getallen die niet verandert bij verschuiven, draaien en schalen
//!    (gespiegeld geeft een andere code, zoals het hoort);
//! 3. gelijke codes stemmen voor sterparen; RANSAC met een gelijkvormigheidstransformatie uit
//!    twee paren kiest het beste model;
//! 4. daarna kleinste kwadraten (affien) op alle sterren die binnen een paar pixels vallen.
//!
//! Een affiene transformatie is genoeg voor één telescoop zonder grote veldvervorming. Het
//! spline-model voor distorsie uit de tutorial komt later, voor mozaïeken.

use crate::stars::Star;

/// Een punt in de referentie en zijn tegenhanger.
pub type PointPair = ((f64, f64), (f64, f64));

/// `x' = a·x + b·y + c`, `y' = d·x + e·y + f`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub e: f64,
    pub f: f64,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 0.0,
        e: 1.0,
        f: 0.0,
    };

    #[inline]
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.b * y + self.c,
            self.d * x + self.e * y + self.f,
        )
    }

    /// Draaiing in graden (tegen de klok in, in beeldcoördinaten).
    pub fn rotation_deg(&self) -> f64 {
        self.d.atan2(self.a).to_degrees()
    }

    pub fn scale(&self) -> f64 {
        (self.a * self.e - self.b * self.d).abs().sqrt()
    }

    /// Determinant van het lineaire deel (oppervlakteverhouding doel/bron).
    pub fn det(&self) -> f64 {
        self.a * self.e - self.b * self.d
    }

    /// De omgekeerde transformatie (`None` als die niet bestaat).
    pub fn inverse(&self) -> Option<Self> {
        let d = self.det();
        if d.abs() < 1e-12 {
            return None;
        }
        let (a, b, d_, e) = (self.e / d, -self.b / d, -self.d / d, self.a / d);
        Some(Self {
            a,
            b,
            c: -(a * self.c + b * self.f),
            d: d_,
            e,
            f: -(d_ * self.c + e * self.f),
        })
    }

    /// Gelijkvormig model uit twee puntparen (p → q).
    pub fn similarity(
        p1: (f64, f64),
        p2: (f64, f64),
        q1: (f64, f64),
        q2: (f64, f64),
    ) -> Option<Self> {
        let (dpx, dpy) = (p1.0 - p2.0, p1.1 - p2.1);
        let (dqx, dqy) = (q1.0 - q2.0, q1.1 - q2.1);
        let n = dpx * dpx + dpy * dpy;
        if n < 1e-9 {
            return None;
        }
        // α = dq / dp (complex)
        let ar = (dqx * dpx + dqy * dpy) / n;
        let ai = (dqy * dpx - dqx * dpy) / n;
        Some(Self {
            a: ar,
            b: -ai,
            c: q1.0 - (ar * p1.0 - ai * p1.1),
            d: ai,
            e: ar,
            f: q1.1 - (ai * p1.0 + ar * p1.1),
        })
    }

    /// Kleinste kwadraten (affien) uit ≥ 3 paren.
    pub fn fit(pairs: &[PointPair]) -> Option<Self> {
        if pairs.len() < 3 {
            return None;
        }
        // normaalvergelijkingen M·[a b c] = r, met M = Σ [x y 1]ᵀ[x y 1]
        let mut m = [[0f64; 3]; 3];
        let (mut rx, mut ry) = ([0f64; 3], [0f64; 3]);
        // centreren voor de numerieke stabiliteit
        let n = pairs.len() as f64;
        let (cx, cy) = pairs
            .iter()
            .fold((0.0, 0.0), |s, (p, _)| (s.0 + p.0 / n, s.1 + p.1 / n));
        for ((x, y), (u, v)) in pairs {
            let row = [x - cx, y - cy, 1.0];
            for i in 0..3 {
                for j in 0..3 {
                    m[i][j] += row[i] * row[j];
                }
                rx[i] += row[i] * u;
                ry[i] += row[i] * v;
            }
        }
        let sx = solve3(m, rx)?;
        let sy = solve3(m, ry)?;
        Some(Self {
            a: sx[0],
            b: sx[1],
            c: sx[2] - sx[0] * cx - sx[1] * cy,
            d: sy[0],
            e: sy[1],
            f: sy[2] - sy[0] * cx - sy[1] * cy,
        })
    }
}

/// Los een 3×3-stelsel op (regel van Cramer); `None` als het (bijna) singulier is.
pub(crate) fn solve3_pub(m: [[f64; 3]; 3], r: [f64; 3]) -> Option<[f64; 3]> {
    solve3(m, r)
}

fn solve3(m: [[f64; 3]; 3], r: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: &[[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(&m);
    if d.abs() < 1e-12 {
        return None;
    }
    let mut out = [0f64; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let mut mk = m;
        for i in 0..3 {
            mk[i][k] = r[i];
        }
        *o = det(&mk) / d;
    }
    Some(out)
}

#[derive(Debug, Clone)]
struct Quad {
    idx: [usize; 4],
    code: [f64; 4],
}

fn quads(stars: &[Star]) -> Vec<Quad> {
    let n = stars.len();
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for i in 0..n {
        let mut nb: Vec<(f32, usize)> = (0..n)
            .filter(|j| *j != i)
            .map(|j| {
                let d = (stars[j].x - stars[i].x).powi(2) + (stars[j].y - stars[i].y).powi(2);
                (d, j)
            })
            .collect();
        nb.sort_by(|a, b| a.0.total_cmp(&b.0));
        nb.truncate(6);
        for a in 0..nb.len() {
            for b in a + 1..nb.len() {
                for c in b + 1..nb.len() {
                    let mut idx = [i, nb[a].1, nb[b].1, nb[c].1];
                    idx.sort_unstable();
                    if !seen.insert(idx) {
                        continue;
                    }
                    if let Some(q) = quad_code(stars, idx) {
                        out.push(q);
                    }
                }
            }
        }
    }
    out
}

/// Code van vier sterren; `idx` in de volgorde A, B, C, D na het kiezen.
fn quad_code(stars: &[Star], idx: [usize; 4]) -> Option<Quad> {
    let p = |k: usize| (stars[idx[k]].x as f64, stars[idx[k]].y as f64);
    // verst uiteen liggende paar
    let mut best = (0, 1, -1.0);
    for i in 0..4 {
        for j in i + 1..4 {
            let (a, b) = (p(i), p(j));
            let d = (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2);
            if d > best.2 {
                best = (i, j, d);
            }
        }
    }
    let (ia, ib, d2) = best;
    if d2 < 25.0 {
        return None;
    }
    let rest: Vec<usize> = (0..4).filter(|k| *k != ia && *k != ib).collect();
    let (a, b) = (p(ia), p(ib));
    // t(z) = (z − A) / (B − A)
    let to = |z: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (zx, zy) = (z.0 - a.0, z.1 - a.1);
        let n = dx * dx + dy * dy;
        ((zx * dx + zy * dy) / n, (zy * dx - zx * dy) / n)
    };
    let (mut ka, mut kb) = (ia, ib);
    let (mut c, mut d) = (to(p(rest[0]), a, b), to(p(rest[1]), a, b));
    if c.0 + d.0 > 1.0 {
        // A en B wisselen: t → 1 − t
        std::mem::swap(&mut ka, &mut kb);
        c = (1.0 - c.0, -c.1);
        d = (1.0 - d.0, -d.1);
    }
    let (mut kc, mut kd) = (rest[0], rest[1]);
    if c.0 > d.0 {
        std::mem::swap(&mut c, &mut d);
        std::mem::swap(&mut kc, &mut kd);
    }
    Some(Quad {
        idx: [idx[ka], idx[kb], idx[kc], idx[kd]],
        code: [c.0, c.1, d.0, d.1],
    })
}

/// Uitkomst van [`register`]: van referentie- naar doelcoördinaten.
#[derive(Debug, Clone)]
pub struct Registration {
    pub transform: Affine,
    /// Gekoppelde sterren.
    pub matched: usize,
    /// Restfout in pixels (RMS).
    pub rms: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct RegisterOptions {
    /// Zoveel helderste sterren voor de vierhoeken.
    pub quad_stars: usize,
    /// Tolerantie van de code.
    pub code_tolerance: f64,
    /// Afstand (px) waarbinnen een ster als gekoppeld telt.
    pub match_radius: f64,
}

impl Default for RegisterOptions {
    fn default() -> Self {
        Self {
            quad_stars: 40,
            code_tolerance: 0.01,
            match_radius: 2.0,
        }
    }
}

/// Zoek de transformatie die `reference`-sterren op `target`-sterren legt.
pub fn register(reference: &[Star], target: &[Star], o: &RegisterOptions) -> Option<Registration> {
    let rs = &reference[..reference.len().min(o.quad_stars)];
    let ts = &target[..target.len().min(o.quad_stars)];
    if rs.len() < 4 || ts.len() < 4 {
        return None;
    }
    let (rq, tq) = (quads(rs), quads(ts));
    // stemmen
    let mut votes = vec![0u32; rs.len() * ts.len()];
    let tol2 = o.code_tolerance * o.code_tolerance;
    for t in &tq {
        for r in &rq {
            let d: f64 = (0..4).map(|k| (t.code[k] - r.code[k]).powi(2)).sum();
            if d < tol2 {
                for k in 0..4 {
                    votes[r.idx[k] * ts.len() + t.idx[k]] += 1;
                }
            }
        }
    }
    let mut cand: Vec<(u32, usize, usize)> = votes
        .iter()
        .enumerate()
        .filter(|(_, v)| **v >= 1)
        .map(|(k, v)| (*v, k / ts.len(), k % ts.len()))
        .collect();
    cand.sort_by_key(|c| std::cmp::Reverse(c.0));
    let (mut used_r, mut used_t) = (vec![false; rs.len()], vec![false; ts.len()]);
    let mut pairs = vec![];
    for (_, r, t) in cand {
        if !used_r[r] && !used_t[t] {
            used_r[r] = true;
            used_t[t] = true;
            pairs.push((r, t));
        }
    }
    pairs.truncate(25);
    if pairs.len() < 2 {
        return None;
    }
    let pt = |s: &Star| (s.x as f64, s.y as f64);
    // RANSAC over paren van kandidaten
    let mut best: Option<(usize, Affine)> = None;
    let r2 = (2.0 * o.match_radius).powi(2);
    for i in 0..pairs.len() {
        for j in i + 1..pairs.len() {
            let (a, b) = (pairs[i], pairs[j]);
            let Some(m) =
                Affine::similarity(pt(&rs[a.0]), pt(&rs[b.0]), pt(&ts[a.1]), pt(&ts[b.1]))
            else {
                continue;
            };
            if !(0.8..1.25).contains(&m.scale()) {
                continue;
            }
            let inl = pairs
                .iter()
                .filter(|(r, t)| {
                    let (x, y) = m.apply(rs[*r].x as f64, rs[*r].y as f64);
                    (x - ts[*t].x as f64).powi(2) + (y - ts[*t].y as f64).powi(2) < r2
                })
                .count();
            if best.as_ref().is_none_or(|b| inl > b.0) {
                best = Some((inl, m));
            }
        }
    }
    let (inl, mut model) = best?;
    if inl < 3 {
        return None;
    }
    // verfijnen met alle sterren
    let mut result = None;
    for radius in [3.0 * o.match_radius, 2.0 * o.match_radius, o.match_radius] {
        let matched = match_all(reference, target, &model, radius);
        if matched.len() < 6 {
            return result;
        }
        let Some(m) = Affine::fit(&matched) else {
            return result;
        };
        model = m;
        let rms = (matched
            .iter()
            .map(|(p, q)| {
                let (x, y) = model.apply(p.0, p.1);
                (x - q.0).powi(2) + (y - q.1).powi(2)
            })
            .sum::<f64>()
            / matched.len() as f64)
            .sqrt();
        result = Some(Registration {
            transform: model,
            matched: matched.len(),
            rms,
        });
    }
    result
}

/// Naaste-buurkoppeling onder het model, één-op-één.
fn match_all(reference: &[Star], target: &[Star], m: &Affine, radius: f64) -> Vec<PointPair> {
    // raster voor snel zoeken
    let cell = radius.max(1.0);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> = Default::default();
    for (k, s) in target.iter().enumerate() {
        grid.entry(((s.x as f64 / cell) as i64, (s.y as f64 / cell) as i64))
            .or_default()
            .push(k);
    }
    let mut cand = vec![];
    for (i, s) in reference.iter().enumerate() {
        let (x, y) = m.apply(s.x as f64, s.y as f64);
        let (gx, gy) = ((x / cell) as i64, (y / cell) as i64);
        let mut best: Option<(f64, usize)> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                for &k in grid.get(&(gx + dx, gy + dy)).into_iter().flatten() {
                    let d = (target[k].x as f64 - x).powi(2) + (target[k].y as f64 - y).powi(2);
                    if d < radius * radius && best.is_none_or(|b| d < b.0) {
                        best = Some((d, k));
                    }
                }
            }
        }
        if let Some((d, k)) = best {
            cand.push((d, i, k));
        }
    }
    cand.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = vec![false; target.len()];
    let mut out = vec![];
    for (_, i, k) in cand {
        if !used[k] {
            used[k] = true;
            out.push((
                (reference[i].x as f64, reference[i].y as f64),
                (target[k].x as f64, target[k].y as f64),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: usize, w: f64, h: f64, seed: u64) -> Vec<Star> {
        let mut x = seed;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1_000_000) as f64 / 1e6
        };
        let mut v: Vec<Star> = (0..n)
            .map(|_| Star {
                x: (rnd() * w) as f32,
                y: (rnd() * h) as f32,
                flux: (1.0 / (0.01 + rnd())) as f32,
                peak: 1.0,
                fwhm: 3.0,
                roundness: 1.0,
            })
            .collect();
        v.sort_by(|a, b| b.flux.total_cmp(&a.flux));
        v
    }

    fn moved(stars: &[Star], t: &Affine, w: f64, h: f64, jitter: f64, seed: u64) -> Vec<Star> {
        let mut k = seed;
        stars
            .iter()
            .filter_map(|s| {
                k = k
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let j = ((k >> 40) as f64 / (1u64 << 24) as f64 - 0.5) * 2.0 * jitter;
                let (x, y) = t.apply(s.x as f64, s.y as f64);
                (x >= 0.0 && y >= 0.0 && x < w && y < h).then_some(Star {
                    x: (x + j) as f32,
                    y: (y - j) as f32,
                    ..*s
                })
            })
            .collect()
    }

    #[test]
    fn affine_fit_and_similarity() {
        let t = Affine {
            a: 0.99,
            b: -0.05,
            c: 10.0,
            d: 0.04,
            e: 1.01,
            f: -3.0,
        };
        let pairs: Vec<_> = [(0.0, 0.0), (100.0, 5.0), (30.0, 80.0), (70.0, 60.0)]
            .iter()
            .map(|p| (*p, t.apply(p.0, p.1)))
            .collect();
        let f = Affine::fit(&pairs).unwrap();
        assert!((f.a - t.a).abs() < 1e-9 && (f.f - t.f).abs() < 1e-6);
        let rot = |deg: f64, dx: f64, dy: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            Affine {
                a: c,
                b: -s,
                c: dx,
                d: s,
                e: c,
                f: dy,
            }
        };
        let r = rot(30.0, 5.0, -7.0);
        let s = Affine::similarity(
            (1.0, 2.0),
            (50.0, 9.0),
            r.apply(1.0, 2.0),
            r.apply(50.0, 9.0),
        )
        .unwrap();
        assert!((s.rotation_deg() - 30.0).abs() < 1e-9 && (s.c - 5.0).abs() < 1e-9);
    }

    #[test]
    fn registers_shift_rotation_and_meridian_flip() {
        let (w, h) = (2000.0, 1400.0);
        let reference = field(300, w, h, 7);
        let rot = |deg: f64, dx: f64, dy: f64| {
            let (s, c) = deg.to_radians().sin_cos();
            // draaien om het midden
            let (cx, cy) = (w / 2.0, h / 2.0);
            Affine {
                a: c,
                b: -s,
                c: cx - c * cx + s * cy + dx,
                d: s,
                e: c,
                f: cy - s * cx - c * cy + dy,
            }
        };
        for (deg, dx, dy) in [
            (0.0, 12.3, -8.7),
            (1.5, -40.0, 25.5),
            (180.0, 3.0, 4.0),
            (-0.3, 0.4, 0.2),
        ] {
            let t = rot(deg, dx, dy);
            let mut target = moved(&reference, &t, w, h, 0.05, 11);
            // wat sterren weg en wat ruis-sterren erbij, zoals bij een ander frame
            target.retain(|s| (s.x as i32) % 13 != 0);
            target.extend(field(20, w, h, 99));
            target.sort_by(|a, b| b.flux.total_cmp(&a.flux));
            let r = register(&reference, &target, &RegisterOptions::default())
                .unwrap_or_else(|| panic!("geen registratie bij {deg}°"));
            for (x, y) in [(0.0, 0.0), (w, h), (w / 2.0, 100.0)] {
                let (a, b) = (r.transform.apply(x, y), t.apply(x, y));
                assert!(
                    (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05,
                    "{deg}°: {a:?} {b:?}"
                );
            }
            assert!(r.matched > 200 && r.rms < 0.1, "{deg}°: {r:?}");
        }
        // gespiegeld beeld wordt niet als gelijk geaccepteerd
        let mirror = Affine {
            a: -1.0,
            b: 0.0,
            c: w,
            d: 0.0,
            e: 1.0,
            f: 0.0,
        };
        let target = moved(&reference, &mirror, w, h, 0.0, 1);
        assert!(register(&reference, &target, &RegisterOptions::default())
            .is_none_or(|r| r.transform.a < 0.0));
    }
}
