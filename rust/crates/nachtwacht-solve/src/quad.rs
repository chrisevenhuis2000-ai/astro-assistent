//! Vierhoeken van sterren en hun vormcode, en een index om codes snel te vergelijken.
//!
//! Een vierhoek bestaat uit twee sterren A, B die het verst uit elkaar liggen en twee sterren
//! C, D binnen de cirkel met AB als middellijn (het idee van D. Lang e.a., *AJ* 139, 1782,
//! 2010). Na de gelijkvormigheidstransformatie die A naar (0, 0) en B naar (1, 0) brengt,
//! vormen de posities van C en D een code van vier getallen die niet verandert bij
//! verschuiven, draaien en schalen. Spiegelen geeft de complex toegevoegde code (y → −y).
//!
//! Volgorde (eigen keuze): A en B zo dat x_C + x_D ≤ 1 (anders A ↔ B, wat x → 1 − x en
//! y → −y geeft), daarna C en D op oplopende x. Waar dat bij de beeldvierhoeken op het randje
//! is, gaan alle varianten binnen de tolerantie de index in, zodat ruis de volgorde niet kan
//! omgooien.

/// Code (x_C, y_C, x_D, y_D).
pub(crate) type Code = [f64; 4];

#[inline]
fn cdiv(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let n = b.0 * b.0 + b.1 * b.1;
    ((a.0 * b.0 + a.1 * b.1) / n, (a.1 * b.0 - a.0 * b.1) / n)
}

/// Code van vier punten in de volgorde A, B, C, D.
#[inline]
pub(crate) fn raw_code(p: [(f64, f64); 4]) -> Code {
    let ab = (p[1].0 - p[0].0, p[1].1 - p[0].1);
    let c = cdiv((p[2].0 - p[0].0, p[2].1 - p[0].1), ab);
    let d = cdiv((p[3].0 - p[0].0, p[3].1 - p[0].1), ab);
    [c.0, c.1, d.0, d.1]
}

/// A ↔ B verwisselen.
#[inline]
fn swap_ab(c: Code) -> Code {
    [1.0 - c[0], -c[1], 1.0 - c[2], -c[3]]
}

#[inline]
fn swap_cd(c: Code) -> Code {
    [c[2], c[3], c[0], c[1]]
}

/// Strikte standaardvorm; geeft ook of A↔B en C↔D verwisseld zijn.
#[inline]
pub(crate) fn canonical(c: Code) -> (Code, bool, bool) {
    let (c, ab) = if c[0] + c[2] > 1.0 {
        (swap_ab(c), true)
    } else {
        (c, false)
    };
    if c[0] > c[2] {
        (swap_cd(c), ab, true)
    } else {
        (c, ab, false)
    }
}

/// Alle varianten (A↔B, C↔D) die binnen `tol` aan de standaardvorm voldoen.
pub(crate) fn variants(c: Code, tol: f64) -> Vec<(Code, bool, bool)> {
    let mut out = Vec::with_capacity(4);
    for ab in [false, true] {
        let x = if ab { swap_ab(c) } else { c };
        if x[0] + x[2] > 1.0 + 2.0 * tol {
            continue;
        }
        for cd in [false, true] {
            let y = if cd { swap_cd(x) } else { x };
            if y[0] > y[2] + tol {
                continue;
            }
            out.push((y, ab, cd));
        }
    }
    out
}

/// Een vierhoek uit het beeld zoals hij in de index staat.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ImageQuad {
    /// Sterren in de volgorde A, B, C, D van de standaardvorm.
    pub stars: [u16; 4],
    pub code: [f32; 4],
    /// Code van het gespiegelde beeld (y → −y).
    pub mirrored: bool,
    /// Lengte AB in pixels.
    pub ab: f32,
}

/// Codes van beeldvierhoeken, op roostercel gesorteerd. Elke vierhoek staat in alle cellen
/// die zijn tolerantiedoos raakt; opzoeken kost dus één binaire zoektocht.
#[derive(Debug, Default)]
pub(crate) struct QuadIndex {
    keys: Vec<(u64, u32)>,
    pub quads: Vec<ImageQuad>,
    cell: f64,
    tol: f64,
}

#[inline]
fn q(v: f64, cell: f64) -> u64 {
    (((v + 2.0) / cell).floor().max(0.0) as u64).min(0xFFFF)
}

#[inline]
fn key(k: [u64; 4]) -> u64 {
    (k[0] << 48) | (k[1] << 32) | (k[2] << 16) | k[3]
}

impl QuadIndex {
    pub fn new(tol: f64) -> Self {
        Self {
            keys: Vec::new(),
            quads: Vec::new(),
            cell: 2.0 * tol,
            tol,
        }
    }

    pub fn push(&mut self, quad: ImageQuad) {
        let i = self.quads.len() as u32;
        let c = quad.code.map(|v| v as f64);
        let lo: Vec<u64> = c.iter().map(|v| q(v - self.tol, self.cell)).collect();
        let hi: Vec<u64> = c.iter().map(|v| q(v + self.tol, self.cell)).collect();
        for a in lo[0]..=hi[0] {
            for b in lo[1]..=hi[1] {
                for cc in lo[2]..=hi[2] {
                    for d in lo[3]..=hi[3] {
                        self.keys.push((key([a, b, cc, d]), i));
                    }
                }
            }
        }
        self.quads.push(quad);
    }

    pub fn finish(&mut self) {
        self.keys.sort_unstable();
    }

    pub fn len(&self) -> usize {
        self.quads.len()
    }

    /// Beeldvierhoeken met een code binnen de tolerantie (euclidisch) van `c`.
    #[inline]
    pub fn lookup(&self, c: &Code, mut f: impl FnMut(&ImageQuad)) {
        let k = key([
            q(c[0], self.cell),
            q(c[1], self.cell),
            q(c[2], self.cell),
            q(c[3], self.cell),
        ]);
        let start = self.keys.partition_point(|e| e.0 < k);
        let t2 = self.tol * self.tol;
        for &(kk, i) in &self.keys[start..] {
            if kk != k {
                break;
            }
            let qd = &self.quads[i as usize];
            let d2: f64 = (0..4).map(|j| (qd.code[j] as f64 - c[j]).powi(2)).sum();
            if d2 <= t2 {
                f(qd);
            }
        }
    }
}

/// Eenvoudig rooster voor buren zoeken in het vlak.
#[derive(Debug, Clone)]
pub(crate) struct PointGrid {
    cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    start: Vec<u32>,
    items: Vec<u32>,
}

impl PointGrid {
    pub fn new(pts: &[(f64, f64)], cell: f64) -> Self {
        let cell = cell.max(1e-9);
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in pts {
            x0 = x0.min(p.0);
            y0 = y0.min(p.1);
            x1 = x1.max(p.0);
            y1 = y1.max(p.1);
        }
        if pts.is_empty() {
            (x0, y0, x1, y1) = (0.0, 0.0, 0.0, 0.0);
        }
        // niet veel meer cellen dan punten (kleine zoekstraal over een groot beeld)
        let area = (x1 - x0).max(cell) * (y1 - y0).max(cell);
        let cell = cell.max((area / (4 * pts.len() + 64) as f64).sqrt());
        let nx = (((x1 - x0) / cell).floor() as usize + 1).min(4096);
        let ny = (((y1 - y0) / cell).floor() as usize + 1).min(4096);
        let mut g = Self {
            cell,
            x0,
            y0,
            nx,
            ny,
            start: vec![0; nx * ny + 1],
            items: vec![0; pts.len()],
        };
        let cells: Vec<usize> = pts.iter().map(|p| g.cell_of(p.0, p.1)).collect();
        for &c in &cells {
            g.start[c + 1] += 1;
        }
        for i in 0..nx * ny {
            g.start[i + 1] += g.start[i];
        }
        let mut fill = g.start.clone();
        for (i, &c) in cells.iter().enumerate() {
            g.items[fill[c] as usize] = i as u32;
            fill[c] += 1;
        }
        g
    }

    #[inline]
    fn cell_xy(&self, x: f64, y: f64) -> (isize, isize) {
        (
            ((x - self.x0) / self.cell).floor() as isize,
            ((y - self.y0) / self.cell).floor() as isize,
        )
    }

    #[inline]
    fn cell_of(&self, x: f64, y: f64) -> usize {
        let (i, j) = self.cell_xy(x, y);
        let i = i.clamp(0, self.nx as isize - 1) as usize;
        let j = j.clamp(0, self.ny as isize - 1) as usize;
        j * self.nx + i
    }

    /// Alle punten binnen `r` van (x, y) (in willekeurige volgorde); `pts` zoals bij `new`.
    #[inline]
    pub fn within(&self, pts: &[(f64, f64)], x: f64, y: f64, r: f64, mut f: impl FnMut(usize)) {
        let (i0, j0) = self.cell_xy(x - r, y - r);
        let (i1, j1) = self.cell_xy(x + r, y + r);
        let r2 = r * r;
        for j in j0.max(0)..=j1.min(self.ny as isize - 1) {
            for i in i0.max(0)..=i1.min(self.nx as isize - 1) {
                let c = j as usize * self.nx + i as usize;
                for &k in &self.items[self.start[c] as usize..self.start[c + 1] as usize] {
                    let p = pts[k as usize];
                    if (p.0 - x).powi(2) + (p.1 - y).powi(2) <= r2 {
                        f(k as usize);
                    }
                }
            }
        }
    }

    /// Dichtstbijzijnde punt binnen `r` (index en afstand²).
    #[inline]
    pub fn nearest(&self, pts: &[(f64, f64)], x: f64, y: f64, r: f64) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        self.within(pts, x, y, r, |k| {
            let d = (pts[k].0 - x).powi(2) + (pts[k].1 - y).powi(2);
            if best.is_none_or(|b| d < b.1) {
                best = Some((k, d));
            }
        });
        best
    }
}

/// Houd sterren die tot de `keep` helderste binnen straal `r` horen (`pts` van helder naar
/// zwak); een ster met een heldere buur binnen `min_sep` valt weg (dubbelster die het beeld
/// als één vlek ziet). Hoogstens `limit` stuks. Draaiing speelt geen rol, dus beeld en
/// catalogus kiezen grotendeels dezelfde sterren.
pub(crate) fn select_uniform(
    pts: &[(f64, f64)],
    r: f64,
    keep: usize,
    min_sep: f64,
    limit: usize,
) -> Vec<usize> {
    let grid = PointGrid::new(pts, r.max(min_sep));
    let mut out = Vec::new();
    for (i, p) in pts.iter().enumerate() {
        let mut brighter = 0;
        let mut too_close = false;
        let ms2 = min_sep * min_sep;
        grid.within(pts, p.0, p.1, r, |k| {
            if k < i {
                brighter += 1;
                if (pts[k].0 - p.0).powi(2) + (pts[k].1 - p.1).powi(2) < ms2 {
                    too_close = true;
                }
            }
        });
        if brighter < keep && !too_close {
            out.push(i);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// Alle vierhoeken: paren (A, B) met afstand in `[dmin, dmax]` en daarbinnen paren (C, D) uit
/// de `max_inner` helderste sterren binnen de cirkel met middellijn AB (straal × `1 + margin`).
/// `f(a, b, c, d)` met indices in `pts` (van helder naar zwak); stopt als `f` false geeft.
pub(crate) fn for_each_quad(
    pts: &[(f64, f64)],
    dmin: f64,
    dmax: f64,
    max_inner: usize,
    margin: f64,
    mut f: impl FnMut(usize, usize, usize, usize) -> bool,
) {
    if pts.len() < 4 || dmax <= 0.0 {
        return;
    }
    let grid = PointGrid::new(pts, dmax);
    let mut inner: Vec<usize> = Vec::new();
    let mut nb: Vec<usize> = Vec::new();
    for a in 0..pts.len() {
        let pa = pts[a];
        nb.clear();
        grid.within(pts, pa.0, pa.1, dmax, |b| {
            if b > a {
                nb.push(b);
            }
        });
        nb.sort_unstable();
        for &b in &nb {
            let pb = pts[b];
            let d = (pb.0 - pa.0).hypot(pb.1 - pa.1);
            if d < dmin || d > dmax {
                continue;
            }
            let (mx, my) = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
            inner.clear();
            grid.within(pts, mx, my, d / 2.0 * (1.0 + margin), |k| {
                if k != a && k != b {
                    inner.push(k);
                }
            });
            inner.sort_unstable();
            inner.truncate(max_inner);
            for i in 0..inner.len() {
                for j in i + 1..inner.len() {
                    if !f(a, b, inner[i], inner[j]) {
                        return;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sim(p: [(f64, f64); 4], s: f64, rot: f64, t: (f64, f64), mirror: bool) -> [(f64, f64); 4] {
        let (sn, cs) = rot.sin_cos();
        p.map(|(x, y)| {
            let y = if mirror { -y } else { y };
            (s * (cs * x - sn * y) + t.0, s * (sn * x + cs * y) + t.1)
        })
    }

    #[test]
    fn codes_are_invariant_and_mirror_conjugates() {
        let p = [(0.0, 0.0), (10.0, 1.0), (4.0, 2.5), (6.0, -1.5)];
        let (c0, _, _) = canonical(raw_code(p));
        let q = sim(p, 3.7, 1.1, (100.0, -50.0), false);
        let (c1, _, _) = canonical(raw_code(q));
        for k in 0..4 {
            assert!((c0[k] - c1[k]).abs() < 1e-12);
        }
        // andere volgorde van de sterren: zelfde standaardcode
        let (c2, _, _) = canonical(raw_code([q[1], q[0], q[3], q[2]]));
        for k in 0..4 {
            assert!((c0[k] - c2[k]).abs() < 1e-12);
        }
        // gespiegeld: toegevoegde code
        let m = sim(p, 2.0, 0.3, (5.0, 5.0), true);
        let (cm, _, _) = canonical(raw_code(m));
        let conj = canonical([c0[0], -c0[1], c0[2], -c0[3]]).0;
        for k in 0..4 {
            assert!((cm[k] - conj[k]).abs() < 1e-12);
        }
    }

    #[test]
    fn index_finds_codes_within_tolerance_including_borderline_variants() {
        let mut idx = QuadIndex::new(0.01);
        // op het randje: x_C + x_D ≈ 1
        let c = [0.3, 0.1, 0.7005, -0.2];
        for (v, _, _) in variants(c, 0.01) {
            idx.push(ImageQuad {
                stars: [0, 1, 2, 3],
                code: v.map(|x| x as f32),
                mirrored: false,
                ab: 1.0,
            });
        }
        idx.finish();
        assert!(idx.len() >= 2);
        // dezelfde vierhoek met een klein beetje ruis, strikt standaard gemaakt
        for noise in [[0.003, 0.0, -0.002, 0.001], [-0.004, 0.002, 0.0, -0.003]] {
            let n = [
                c[0] + noise[0],
                c[1] + noise[1],
                c[2] + noise[2],
                c[3] + noise[3],
            ];
            let (k, _, _) = canonical(n);
            let mut hits = 0;
            idx.lookup(&k, |_| hits += 1);
            assert!(hits >= 1, "{n:?}");
        }
        let mut hits = 0;
        idx.lookup(&[0.1, 0.3, 0.2, 0.0], |_| hits += 1);
        assert_eq!(hits, 0);
    }

    #[test]
    fn uniform_selection_ignores_rotation() {
        let mut pts = vec![];
        let mut x = 7u64;
        for _ in 0..300 {
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            let a = (x >> 11) as f64 / (1u64 << 53) as f64;
            x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
            let b = (x >> 11) as f64 / (1u64 << 53) as f64;
            pts.push((a * 1000.0, b * 1000.0));
        }
        let s1 = select_uniform(&pts, 120.0, 2, 1.0, 1000);
        let rot: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (-y * 2.0, x * 2.0)).collect();
        let s2 = select_uniform(&rot, 240.0, 2, 2.0, 1000);
        assert_eq!(s1, s2);
        assert!(s1.len() > 20 && s1.len() < 150, "{}", s1.len());
        let mut n = 0;
        for_each_quad(&pts, 200.0, 400.0, 8, 0.0, |a, b, c, d| {
            let ab = (pts[a].0 - pts[b].0).hypot(pts[a].1 - pts[b].1);
            let m = ((pts[a].0 + pts[b].0) / 2.0, (pts[a].1 + pts[b].1) / 2.0);
            for k in [c, d] {
                assert!((pts[k].0 - m.0).hypot(pts[k].1 - m.1) <= ab / 2.0 + 1e-9);
            }
            n += 1;
            true
        });
        assert!(n > 1000);
    }
}
