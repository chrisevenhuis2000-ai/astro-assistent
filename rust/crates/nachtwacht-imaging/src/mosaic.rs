//! Mozaïek: gestapelde velden (panelen) tot één beeld samenvoegen.
//!
//! Deze module doet het beeldwerk; waar elk paneel op het mozaïek ligt, komt van buiten als
//! een [`MapGrid`] (in de praktijk uit plate solving, zie `nachtwacht_solve::mosaic`).
//!
//! 1. **Helderheid gelijktrekken.** Elk paneel heeft zijn eigen hemelachtergrond en
//!    doorzicht. Per paar overlappende panelen worden op een grof rooster blokmedianen
//!    vergeleken (medianen, zodat sterren niet meetellen). Daaruit volgt per paar een
//!    verhouding en een verschil; alle paren samen geven met kleinste kwadraten per paneel
//!    en per kanaal een factor en een optelterm, met het referentiepaneel vast op 1 en 0.
//!    Dat is de gebruikelijke globale aanpak voor mozaïeken (vgl. Montage: Berriman e.a.,
//!    ASP Conf. Ser. 314, 593, 2004, "background rectification").
//! 2. **Vloeiend mengen.** Elk paneel krijgt een gewicht dat van zijn rand (of van een rand
//!    zonder beelddata) naar binnen oploopt van 0 naar 1 over de overgangsbreedte
//!    (afstandstransformatie in twee gangen, G. Borgefors, CVGIP 34, 344, 1986, met een
//!    smoothstep erover). Het mozaïek is het gewogen gemiddelde. In de overlap loopt het ene
//!    paneel zo geleidelijk over in het andere en is er geen naad.
//!
//! Eigen implementatie; bemonsteren gebeurt bicubisch zoals bij het stapelen.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use nachtwacht_i18n::tr;

use crate::fits::{self, FitsError};
use crate::image::Image;
use crate::par;
use crate::stack::{check_cancel, sample};

/// Afbeelding van mozaïekpixels naar paneelpixels, bemonsterd op een grof rooster en
/// daartussen bilineair. Zo hoeft de (dure) hemelprojectie niet per pixel.
#[derive(Debug, Clone)]
pub struct MapGrid {
    step: f64,
    cols: usize,
    rows: usize,
    pts: Vec<(f64, f64)>,
}

impl MapGrid {
    /// Bemonster `f` (mozaïek → paneel; `None` = bestaat niet) om de `step` pixels over een
    /// mozaïek van `w` × `h`.
    pub fn from_fn(
        w: usize,
        h: usize,
        step: usize,
        f: impl Fn(f64, f64) -> Option<(f64, f64)>,
    ) -> Self {
        let step = step.max(4);
        let (cols, rows) = (w.div_ceil(step) + 1, h.div_ceil(step) + 1);
        let mut pts = Vec::with_capacity(cols * rows);
        for j in 0..rows {
            for i in 0..cols {
                pts.push(f((i * step) as f64, (j * step) as f64).unwrap_or((f64::NAN, f64::NAN)));
            }
        }
        Self {
            step: step as f64,
            cols,
            rows,
            pts,
        }
    }

    /// Paneelpositie van mozaïekpixel `(x, y)` (NaN waar de afbeelding niet bestaat).
    #[inline]
    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        let gx = (x / self.step).clamp(0.0, (self.cols - 1) as f64);
        let gy = (y / self.step).clamp(0.0, (self.rows - 1) as f64);
        let i = (gx as usize).min(self.cols - 2);
        let j = (gy as usize).min(self.rows - 2);
        let (fx, fy) = (gx - i as f64, gy - j as f64);
        let p = |a: usize, b: usize| self.pts[b * self.cols + a];
        let (p00, p10, p01, p11) = (p(i, j), p(i + 1, j), p(i, j + 1), p(i + 1, j + 1));
        let mix = |a: f64, b: f64, c: f64, d: f64| {
            (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
        };
        (
            mix(p00.0, p10.0, p01.0, p11.0),
            mix(p00.1, p10.1, p01.1, p11.1),
        )
    }

    /// Het deel van het mozaïek `(x0, y0, x1, y1)` (einde exclusief) waar een paneel van
    /// `pw` × `ph` kan liggen.
    fn bbox(&self, (pw, ph): (usize, usize), (w, h): (usize, usize)) -> Option<[usize; 4]> {
        let inside =
            |p: (f64, f64)| p.0 >= -1.0 && p.1 >= -1.0 && p.0 <= pw as f64 && p.1 <= ph as f64;
        let mut b: Option<[usize; 4]> = None;
        for j in 0..self.rows - 1 {
            for i in 0..self.cols - 1 {
                let hit = [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)]
                    .iter()
                    .any(|(a, c)| inside(self.pts[c * self.cols + a]));
                if hit {
                    let s = self.step as usize;
                    let r = [i * s, j * s, ((i + 1) * s).min(w), ((j + 1) * s).min(h)];
                    b = Some(match b {
                        None => r,
                        Some(o) => [
                            o[0].min(r[0]),
                            o[1].min(r[1]),
                            o[2].max(r[2]),
                            o[3].max(r[3]),
                        ],
                    });
                }
            }
        }
        b.filter(|b| b[2] > b[0] && b[3] > b[1])
    }

    /// Paneelpixels per mozaïekpixel (gemiddeld over het rooster).
    fn scale(&self) -> f64 {
        let (mut s, mut n) = (0.0, 0usize);
        for j in 0..self.rows {
            for i in 0..self.cols - 1 {
                let (a, b) = (self.pts[j * self.cols + i], self.pts[j * self.cols + i + 1]);
                let d = (a.0 - b.0).hypot(a.1 - b.1);
                if d.is_finite() {
                    s += d / self.step;
                    n += 1;
                }
            }
        }
        if n == 0 {
            1.0
        } else {
            s / n as f64
        }
    }
}

/// Waar het beeld van een paneel vandaan komt.
#[derive(Debug, Clone)]
pub enum Source {
    File(PathBuf),
    Image(Arc<Image>),
}

impl Source {
    fn load(&self) -> Result<Arc<Image>, FitsError> {
        Ok(match self {
            Source::File(p) => Arc::new(fits::read(p)?.0),
            Source::Image(i) => i.clone(),
        })
    }
}

/// Eén veld van het mozaïek.
#[derive(Debug, Clone)]
pub struct Panel {
    pub name: String,
    pub source: Source,
    /// Mozaïek → paneel.
    pub map: MapGrid,
}

#[derive(Debug, Clone)]
pub struct MosaicOptions {
    /// Overgangsbreedte als deel van de korte zijde van een paneel.
    pub feather: f64,
    /// Achtergrond per paneel gelijktrekken (optelterm).
    pub match_background: bool,
    /// Ook de schaal (doorzicht) per paneel gelijktrekken (factor).
    pub match_scale: bool,
    /// Referentiepaneel (blijft ongewijzigd); anders het paneel het dichtst bij het midden.
    pub reference: Option<usize>,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Default for MosaicOptions {
    fn default() -> Self {
        Self {
            feather: 0.08,
            match_background: true,
            match_scale: true,
            reference: None,
            cancel: None,
        }
    }
}

/// Wat er met een paneel gedaan is.
#[derive(Debug, Clone)]
pub struct PanelReport {
    pub name: String,
    /// Factor en optelterm per kanaal (`uit = factor · in + term`).
    pub gain: Vec<f64>,
    pub offset: Vec<f64>,
    /// Met zoveel andere panelen overlapt dit paneel (genoeg om te vergelijken).
    pub neighbours: usize,
    /// Deel van het mozaïek dat dit paneel bedekt.
    pub share: f64,
}

#[derive(Debug)]
pub struct MosaicResult {
    pub image: Image,
    pub panels: Vec<PanelReport>,
    pub reference: usize,
    /// Deel van het mozaïek met beelddata.
    pub coverage: f64,
    /// Grootste verschil (mediaan, absoluut) tussen twee panelen in hun overlap, na het
    /// gelijktrekken; in beeldwaarden.
    pub seam: f64,
    pub notes: Vec<String>,
}

/// Een pixel zonder beelddata: geen getal, of in alle kanalen precies nul (de rand die
/// stapelen achterlaat waar geen frame lag).
#[inline]
fn missing(img: &Image, i: usize) -> bool {
    let n = img.plane_len();
    (0..img.channels).all(|c| {
        let v = img.data[c * n + i];
        !v.is_finite() || v == 0.0
    })
}

/// Gewicht per paneelpixel: 0 aan de rand en waar data ontbreekt, oplopend naar 1 over
/// `feather` pixels.
fn edge_weight(img: &Image, feather: f64) -> Vec<f32> {
    let (w, h) = (img.width, img.height);
    let cap = feather.max(1.0) as f32;
    let mut d = vec![cap; w * h];
    for (i, v) in d.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        if missing(img, i) {
            *v = 0.0;
        } else {
            let e = x.min(y).min(w - 1 - x).min(h - 1 - y) as f32;
            *v = e.min(cap);
        }
    }
    // afstand tot ontbrekende data: twee gangen (3-4-benadering, hier 1 en √2)
    const D: f32 = std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut v = d[i];
            if x > 0 {
                v = v.min(d[i - 1] + 1.0);
            }
            if y > 0 {
                v = v.min(d[i - w] + 1.0);
                if x > 0 {
                    v = v.min(d[i - w - 1] + D);
                }
                if x + 1 < w {
                    v = v.min(d[i - w + 1] + D);
                }
            }
            d[i] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            let mut v = d[i];
            if x + 1 < w {
                v = v.min(d[i + 1] + 1.0);
            }
            if y + 1 < h {
                v = v.min(d[i + w] + 1.0);
                if x + 1 < w {
                    v = v.min(d[i + w + 1] + D);
                }
                if x > 0 {
                    v = v.min(d[i + w - 1] + D);
                }
            }
            d[i] = v;
        }
    }
    par::for_each_mut(&mut d, |v| {
        // de eerste twee pixels doen niet mee: de bicubische kern mag geen lege pixels raken
        let t = ((*v - 2.0) / (cap - 2.0).max(1.0)).clamp(0.0, 1.0);
        *v = if *v < 2.0 {
            0.0
        } else {
            (t * t * (3.0 - 2.0 * t)).max(1e-3)
        };
    });
    d
}

/// Blokmedianen van een paneel op het grove mozaïekrooster (`cell` mozaïekpixels per vak):
/// per kanaal één waarde per vak, NaN waar het paneel niet (helemaal) ligt.
fn thumbnail(img: &Image, map: &MapGrid, (tw, th, cell): (usize, usize, usize)) -> Vec<f32> {
    let (w, h, c) = (img.width, img.height, img.channels);
    let half = ((cell as f64 * map.scale()) / 2.0).max(1.0);
    let n = img.plane_len();
    let per: Vec<Vec<f32>> = par::map(tw * th, 64, |k| {
        let (cx, cy) = (
            (k % tw) as f64 * cell as f64 + cell as f64 / 2.0,
            (k / tw) as f64 * cell as f64 + cell as f64 / 2.0,
        );
        let (px, py) = map.at(cx, cy);
        let bad = vec![f32::NAN; c];
        if !px.is_finite()
            || px - half < 0.0
            || py - half < 0.0
            || px + half > (w - 1) as f64
            || py + half > (h - 1) as f64
        {
            return bad;
        }
        let (x0, x1) = ((px - half) as usize, (px + half) as usize);
        let (y0, y1) = ((py - half) as usize, (py + half) as usize);
        // hooguit ~256 monsters per vak
        let stride = (((x1 - x0 + 1) * (y1 - y0 + 1)) as f64 / 256.0)
            .sqrt()
            .ceil()
            .max(1.0) as usize;
        let mut vals = vec![Vec::with_capacity(256); c];
        let (mut total, mut empty) = (0usize, 0usize);
        for y in (y0..=y1).step_by(stride) {
            for x in (x0..=x1).step_by(stride) {
                let i = y * w + x;
                total += 1;
                if missing(img, i) {
                    empty += 1;
                    continue;
                }
                for (ch, v) in vals.iter_mut().enumerate() {
                    v.push(img.data[ch * n + i]);
                }
            }
        }
        if empty * 10 > total {
            return bad;
        }
        vals.iter().map(|v| crate::stats::median(v)).collect()
    });
    let mut out = vec![f32::NAN; tw * th * c];
    for (k, v) in per.iter().enumerate() {
        for ch in 0..c {
            out[ch * tw * th + k] = v[ch];
        }
    }
    out
}

/// Vergelijking van twee panelen in hun overlap, voor één kanaal: `a ≈ slope · b`, en de
/// vakken zelf voor het verschil.
struct Link {
    i: usize,
    j: usize,
    ch: usize,
    cells: Vec<(f32, f32)>,
    slope: f64,
}

fn std_dev(v: &[f64]) -> (f64, f64) {
    let n = v.len().max(1) as f64;
    let m = v.iter().sum::<f64>() / n;
    (
        m,
        (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / n).sqrt(),
    )
}

/// Verhouding tussen twee panelen uit de vakken van hun overlap: alleen als de twee echt
/// samen op en neer gaan (er is signaal: nevel, gradiënt), anders 1.
fn slope_of(cells: &[(f32, f32)]) -> f64 {
    let a: Vec<f64> = cells.iter().map(|c| c.0 as f64).collect();
    let b: Vec<f64> = cells.iter().map(|c| c.1 as f64).collect();
    let ((ma, sa), (mb, sb)) = (std_dev(&a), std_dev(&b));
    if sa <= 0.0 || sb <= 0.0 {
        return 1.0;
    }
    // uitschieters (een heldere ster die een vak toch beïnvloedt) eruit
    let keep: Vec<(f64, f64)> = a
        .iter()
        .zip(&b)
        .filter(|(x, y)| (**x - ma).abs() < 4.0 * sa && (**y - mb).abs() < 4.0 * sb)
        .map(|(x, y)| (*x, *y))
        .collect();
    if keep.len() < 16 {
        return 1.0;
    }
    let a: Vec<f64> = keep.iter().map(|k| k.0).collect();
    let b: Vec<f64> = keep.iter().map(|k| k.1).collect();
    let ((ma, sa), (mb, sb)) = (std_dev(&a), std_dev(&b));
    if sa <= 0.0 || sb <= 0.0 {
        return 1.0;
    }
    let r =
        keep.iter().map(|(x, y)| (x - ma) * (y - mb)).sum::<f64>() / (keep.len() as f64 * sa * sb);
    if r < 0.9 {
        return 1.0;
    }
    // meetkundig gemiddelde van de twee regressies: ruis in beide assen
    (sa / sb).clamp(0.5, 2.0)
}

/// Los `x_j − x_i = y` (gewogen) op met `x_ref = 0`; panelen zonder verbinding blijven 0.
fn solve_links(n: usize, reference: usize, eqs: &[(usize, usize, f64, f64)]) -> Vec<f64> {
    let mut m = vec![vec![0f64; n]; n];
    let mut r = vec![0f64; n];
    for &(i, j, y, w) in eqs {
        m[i][i] += w;
        m[j][j] += w;
        m[i][j] -= w;
        m[j][i] -= w;
        r[i] -= w * y;
        r[j] += w * y;
    }
    let big = eqs.iter().map(|e| e.3).sum::<f64>().max(1.0) * 1e6;
    m[reference][reference] += big;
    for (k, row) in m.iter_mut().enumerate() {
        row[k] += 1e-9;
    }
    crate::register::solve_n(m, r).unwrap_or_else(|| vec![0.0; n])
}

fn median64(v: &mut [f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Voeg de panelen samen tot een mozaïek van `w` × `h` pixels.
pub fn build(
    panels: &[Panel],
    (w, h): (usize, usize),
    o: &MosaicOptions,
    mut progress: impl FnMut(&str),
) -> Result<MosaicResult, FitsError> {
    if panels.len() < 2 {
        return Err(FitsError::Invalid(
            tr!("minstens twee panelen nodig").into(),
        ));
    }
    if w == 0 || h == 0 {
        return Err(FitsError::Invalid(
            tr!("het mozaïek heeft geen afmeting").into(),
        ));
    }
    let np = panels.len();
    let mut notes = vec![];
    // 1. grove blokmedianen per paneel
    let cell = (w.max(h) / 384).max(16);
    let (tw, th) = (w.div_ceil(cell), h.div_ceil(cell));
    let mut thumbs = vec![];
    let mut sizes = vec![];
    let mut channels = 0usize;
    for (k, p) in panels.iter().enumerate() {
        check_cancel(&o.cancel)?;
        progress(&tr!("paneel {a}/{b} vergelijken", a = k + 1, b = np));
        let img = p.source.load()?;
        if k == 0 {
            channels = img.channels;
        } else if img.channels != channels {
            return Err(FitsError::Invalid(
                tr!("de panelen hebben niet allemaal evenveel kanalen").into(),
            ));
        }
        sizes.push((img.width, img.height));
        thumbs.push(thumbnail(&img, &p.map, (tw, th, cell)));
    }
    let c = channels;
    let reference = o.reference.filter(|r| *r < np).unwrap_or_else(|| {
        let dist = |k: usize| {
            let (px, py) = panels[k].map.at(w as f64 / 2.0, h as f64 / 2.0);
            let d = (px - sizes[k].0 as f64 / 2.0).hypot(py - sizes[k].1 as f64 / 2.0);
            if d.is_finite() {
                d
            } else {
                f64::MAX
            }
        };
        (0..np)
            .min_by(|a, b| dist(*a).total_cmp(&dist(*b)))
            .unwrap_or(0)
    });
    // 2. paren vergelijken
    let tn = tw * th;
    let mut links = vec![];
    let mut neighbours = vec![0usize; np];
    for i in 0..np {
        for j in i + 1..np {
            let mut any = false;
            for ch in 0..c {
                let cells: Vec<(f32, f32)> = (0..tn)
                    .map(|k| (thumbs[i][ch * tn + k], thumbs[j][ch * tn + k]))
                    .filter(|(a, b)| a.is_finite() && b.is_finite())
                    .collect();
                if cells.len() >= 24 {
                    any = true;
                    let slope = if o.match_scale { slope_of(&cells) } else { 1.0 };
                    links.push(Link {
                        i,
                        j,
                        ch,
                        cells,
                        slope,
                    });
                }
            }
            if any {
                neighbours[i] += 1;
                neighbours[j] += 1;
            }
        }
    }
    let mut gain = vec![vec![1f64; c]; np];
    let mut offset = vec![vec![0f64; c]; np];
    if o.match_background || o.match_scale {
        for ch in 0..c {
            let of_ch: Vec<&Link> = links.iter().filter(|l| l.ch == ch).collect();
            // factor: g_i · a = g_j · b  →  ln g_j − ln g_i = ln(a/b) = ln slope
            let eqs: Vec<_> = of_ch
                .iter()
                .map(|l| (l.i, l.j, l.slope.ln(), l.cells.len() as f64))
                .collect();
            let lg = solve_links(np, reference, &eqs);
            for k in 0..np {
                gain[k][ch] = lg[k].exp();
            }
            if o.match_background {
                // term: o_j − o_i = mediaan(g_i·a − g_j·b)
                let eqs: Vec<_> = of_ch
                    .iter()
                    .map(|l| {
                        let mut d: Vec<f64> = l
                            .cells
                            .iter()
                            .map(|(a, b)| gain[l.i][ch] * *a as f64 - gain[l.j][ch] * *b as f64)
                            .collect();
                        (l.i, l.j, median64(&mut d), l.cells.len() as f64)
                    })
                    .collect();
                let off = solve_links(np, reference, &eqs);
                for k in 0..np {
                    offset[k][ch] = off[k];
                }
            }
        }
    }
    // wat er na het gelijktrekken nog over is
    let mut seam = 0f64;
    for l in &links {
        let mut d: Vec<f64> = l
            .cells
            .iter()
            .map(|(a, b)| {
                (gain[l.i][l.ch] * *a as f64 + offset[l.i][l.ch]
                    - gain[l.j][l.ch] * *b as f64
                    - offset[l.j][l.ch])
                    .abs()
            })
            .collect();
        seam = seam.max(median64(&mut d));
    }
    for (k, p) in panels.iter().enumerate() {
        if neighbours[k] == 0 {
            notes.push(tr!(
                "{a} overlapt met geen enkel ander paneel; de helderheid is niet gelijkgetrokken",
                a = p.name
            ));
        }
    }
    drop(thumbs);
    // 3. mengen
    let n = w * h;
    let mut sum = vec![0f32; n * c];
    let mut wsum = vec![0f32; n];
    let mut share = vec![0f64; np];
    for (k, p) in panels.iter().enumerate() {
        check_cancel(&o.cancel)?;
        progress(&tr!("paneel {a}/{b} plaatsen", a = k + 1, b = np));
        let img = p.source.load()?;
        let (pw, ph) = (img.width, img.height);
        let Some([x0, y0, x1, y1]) = p.map.bbox((pw, ph), (w, h)) else {
            notes.push(tr!("{a} valt buiten het mozaïek", a = p.name));
            continue;
        };
        let (bw, bh) = (x1 - x0, y1 - y0);
        let feather = o.feather.clamp(0.005, 0.5) * pw.min(ph) as f64;
        let ew = edge_weight(&img, feather);
        // gewicht per mozaïekpixel in het vak
        let mut wt = vec![0f32; bw * bh];
        par::rows_mut(&mut wt, bw, par::band_rows(bw), |r0, part| {
            for (j, v) in part.iter_mut().enumerate() {
                let (x, y) = (x0 + j % bw, y0 + r0 + j / bw);
                let (px, py) = p.map.at(x as f64, y as f64);
                if !(px >= 0.0 && py >= 0.0 && px <= (pw - 1) as f64 && py <= (ph - 1) as f64) {
                    continue;
                }
                *v = ew[(py.round() as usize).min(ph - 1) * pw + (px.round() as usize).min(pw - 1)];
            }
        });
        drop(ew);
        share[k] = wt.iter().filter(|v| **v > 0.0).count() as f64 / n as f64;
        let mut val = vec![0f32; bw * bh];
        for ch in 0..c {
            check_cancel(&o.cancel)?;
            let plane = img.plane(ch);
            let (g, off) = (gain[k][ch] as f32, offset[k][ch] as f32);
            let wt_ref = &wt;
            par::rows_mut(&mut val, bw, par::band_rows(bw), |r0, part| {
                for (j, v) in part.iter_mut().enumerate() {
                    let i = r0 * bw + j;
                    if wt_ref[i] <= 0.0 {
                        *v = 0.0;
                        continue;
                    }
                    let (x, y) = (x0 + j % bw, y0 + r0 + j / bw);
                    let (px, py) = p.map.at(x as f64, y as f64);
                    *v = sample(plane, pw, 0, ph, px as f32, py as f32) * g + off;
                }
            });
            let dst = &mut sum[ch * n..(ch + 1) * n];
            for row in 0..bh {
                let d = &mut dst[(y0 + row) * w + x0..(y0 + row) * w + x1];
                let (s, ws) = (
                    &val[row * bw..(row + 1) * bw],
                    &wt[row * bw..(row + 1) * bw],
                );
                for ((d, s), ws) in d.iter_mut().zip(s).zip(ws) {
                    *d += s * ws;
                }
            }
        }
        for row in 0..bh {
            let d = &mut wsum[(y0 + row) * w + x0..(y0 + row) * w + x1];
            for (d, ws) in d.iter_mut().zip(&wt[row * bw..(row + 1) * bw]) {
                *d += ws;
            }
        }
    }
    for ch in 0..c {
        for (v, ws) in sum[ch * n..(ch + 1) * n].iter_mut().zip(&wsum) {
            *v = if *ws > 0.0 { *v / ws } else { 0.0 };
        }
    }
    let coverage = wsum.iter().filter(|v| **v > 0.0).count() as f64 / n as f64;
    Ok(MosaicResult {
        image: Image {
            width: w,
            height: h,
            channels: c,
            data: sum,
        },
        panels: panels
            .iter()
            .enumerate()
            .map(|(k, p)| PanelReport {
                name: p.name.clone(),
                gain: gain[k].clone(),
                offset: offset[k].clone(),
                neighbours: neighbours[k],
                share: share[k],
            })
            .collect(),
        reference,
        coverage,
        seam,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::Affine;

    /// Een hemel met een gradiënt, een nevel en sterren.
    fn sky(x: f64, y: f64, ch: usize) -> f32 {
        let nebula =
            0.25 * (-((x - 700.0).powi(2) + (y - 520.0).powi(2)) / (2.0 * 220f64.powi(2))).exp();
        let grad = 0.05 + 0.00003 * x + 0.00002 * y;
        let mut v = grad + nebula * (1.0 - 0.2 * ch as f64);
        for k in 0..60 {
            let (sx, sy) = (
                (k * 197 % 1400) as f64 + 13.3,
                (k * 331 % 1000) as f64 + 7.7,
            );
            let d2 = (x - sx).powi(2) + (y - sy).powi(2);
            if d2 < 100.0 {
                v += 0.5 * (-d2 / (2.0 * 1.6f64.powi(2))).exp();
            }
        }
        v as f32
    }

    fn rot(deg: f64, dx: f64, dy: f64) -> Affine {
        let (s, c) = deg.to_radians().sin_cos();
        Affine {
            a: c,
            b: -s,
            c: dx,
            d: s,
            e: c,
            f: dy,
        }
    }

    #[test]
    fn four_panels_blend_without_seams_and_with_matched_brightness() {
        let (w, h) = (1400usize, 1000usize);
        let (pw, ph) = (800usize, 580usize);
        // mozaïek → paneel; elk paneel iets gedraaid, met eigen factor en achtergrond
        let place = [
            (rot(0.4, -10.0, -8.0), 1.00f32, 0.000f32),
            (rot(-0.6, -590.0, 2.0), 0.85, 0.020),
            (rot(0.3, -14.0, -415.0), 1.10, -0.010),
            (rot(-0.2, -596.0, -420.0), 0.93, 0.035),
        ];
        let panels: Vec<Panel> = place
            .iter()
            .enumerate()
            .map(|(k, (t, g, off))| {
                let inv = t.inverse().unwrap();
                let mut img = Image::from_fn(pw, ph, 3, |x, y, ch| {
                    let (mx, my) = inv.apply(x as f64, y as f64);
                    (sky(mx, my, ch) - off) / g
                });
                if k == 1 {
                    // een lege rand zoals stapelen die achterlaat
                    for ch in 0..3 {
                        for y in 0..ph {
                            for x in 0..12 {
                                img.plane_mut(ch)[y * pw + x] = 0.0;
                            }
                        }
                    }
                }
                let t = *t;
                Panel {
                    name: format!("Paneel {}", k + 1),
                    source: Source::Image(Arc::new(img)),
                    map: MapGrid::from_fn(w, h, 32, move |x, y| Some(t.apply(x, y))),
                }
            })
            .collect();
        let o = MosaicOptions {
            reference: Some(0),
            ..Default::default()
        };
        let r = build(&panels, (w, h), &o, |_| {}).unwrap();
        assert!(r.coverage > 0.9, "{}", r.coverage);
        assert!(r.seam < 0.002, "naad {}", r.seam);
        for (p, (_, g, off)) in r.panels.iter().zip(&place) {
            assert!(p.neighbours >= 2);
            for ch in 0..3 {
                assert!((p.gain[ch] - *g as f64).abs() < 0.03, "{p:?}");
                assert!((p.offset[ch] - *off as f64).abs() < 0.006, "{p:?}");
            }
        }
        // overal waar data is, de echte hemel (ook dwars over de naden)
        let mut worst = 0f32;
        let mut sum = 0f64;
        let mut cnt = 0usize;
        for y in (20..h - 20).step_by(7) {
            for x in (20..w - 20).step_by(7) {
                let v = r.image.get(x, y, 1);
                if v == 0.0 {
                    continue;
                }
                let e = (v - sky(x as f64, y as f64, 1)).abs();
                // sterren: bicubisch bemonsteren van een smalle ster wijkt iets af
                if sky(x as f64, y as f64, 1) < 0.4 {
                    worst = worst.max(e);
                }
                sum += e as f64;
                cnt += 1;
            }
        }
        assert!(cnt > 15_000);
        assert!(worst < 0.02, "grootste afwijking {worst}");
        assert!(sum / (cnt as f64) < 0.003, "gemiddeld {}", sum / cnt as f64);
        // zonder gelijktrekken is er wel een naad
        let o = MosaicOptions {
            reference: Some(0),
            match_background: false,
            match_scale: false,
            ..Default::default()
        };
        let raw = build(&panels, (w, h), &o, |_| {}).unwrap();
        assert!(
            raw.seam > 10.0 * r.seam.max(1e-4),
            "{} {}",
            raw.seam,
            r.seam
        );
    }

    #[test]
    fn map_grid_interpolates_and_needs_two_panels() {
        let g = MapGrid::from_fn(100, 80, 16, |x, y| Some((2.0 * x + 1.0, y - 3.0)));
        let (x, y) = g.at(37.5, 61.25);
        assert!((x - 76.0).abs() < 1e-9 && (y - 58.25).abs() < 1e-9);
        assert!((g.scale() - 2.0).abs() < 1e-9);
        let p = Panel {
            name: "a".into(),
            source: Source::Image(Arc::new(Image::new(10, 10, 1))),
            map: g,
        };
        assert!(build(&[p], (100, 80), &MosaicOptions::default(), |_| {}).is_err());
    }
}
