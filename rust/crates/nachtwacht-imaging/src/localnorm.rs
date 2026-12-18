//! Lokale normalisatie: elk uitgelijnd frame lokaal gelijktrekken met de referentie vóór het
//! samenvoegen, zodat gradiënten die per sub verschillen (maan, lantaarnpaal, wolkjes,
//! andere stand na een meridian flip) het afwijzen niet in de war brengen.
//!
//! Model per kanaal: `ref(x, y) ≈ a(x, y)·frame(x, y) + b(x, y)`, met `a` en `b` gladde
//! functies op een grof rooster, geïnterpoleerd naar elk pixel.
//!
//! **Bronnen** (openbaar):
//! * C. Alard & R. H. Lupton, "A Method for Optimal Image Subtraction", ApJ 503, 325 (1998):
//!   twee opnamen van hetzelfde veld fotometrisch op elkaar afstemmen met een
//!   *ruimtelijk variërend* model, waarin het verschil in achtergrond een glad veld in x en y
//!   is en de fotometrische schaal uit de sterren komt. Hier zonder de kern-convolutie (de
//!   PSF wordt niet aangepast): alleen schaal en achtergrond, beide glad over het beeld.
//! * Het algemene idee van lokale normalisatie vóór het afwijzen bij het stapelen staat in
//!   openbare stapeldocumentatie (normaliseren per gebied in plaats van met één getal per
//!   frame); alleen dat idee is gebruikt, de werkwijze hieronder is eigen ontwerp.
//! * Robuuste locatie (mediaan) en spreiding (MAD; Rousseeuw & Croux 1993).
//!
//! **Eigen ontwerp:**
//! * *Rooster* van vakken van `grid` px (64..512) op het referentierooster. Per vak en kanaal
//!   het niveau van het **verschilbeeld** `ref − a·frame`: voor elk tweede referentiepixel in
//!   x en y wordt het frame op de bijbehorende plek bilineair bemonsterd (geen tussenbestand)
//!   en het verschil in het vak gezet; daarvan de mediaan na asymmetrische sigma-clipping
//!   (−3σ / +2,5σ, vier rondes); door de overgebleven waarden gaat een vlak (kleinste
//!   kwadraten) en de waarde van dat vlak in het vakmidden is het niveau, zodat een deels
//!   gemaskeerd vak niet het niveau van een ander zwaartepunt meet. Sterren uit beide beelden
//!   zijn uitgesloten (cirkel met straal `max(3, 2·FWHM) + 1`; "sterren" breder dan 3× de
//!   mediane FWHM, zoals een nevelkern die de detectie als ster zag, niet). Een satellietspoor of een zwakke ster die niet gevonden is, valt
//!   door de clipping weg. Het verschil wordt pixel voor pixel genomen en pas dán samengevat:
//!   het verschil van twee medianen is níet de mediaan van het verschil zodra een nevel en
//!   een gradiënt in hetzelfde vak zitten (in een test gaf dat 2–3σ fout in nevelvakken); zo
//!   valt de nevel er precies uit. Te weinig bruikbare pixels (< 32, bv. aan de rand na
//!   verschuiven): vak ongeldig.
//! * *Schaal a* (alleen bij "niveau + schaal"): uit fotometrie van de sterren die in beide
//!   beelden voorkomen (de sterren van de referentie, via de transformatie in het frame):
//!   aperture-som met straal `R = max(3, 2·FWHM)` min de mediaan van de ring R+1..R+4,
//!   verhouding `a = F_ref · |det T| / F_frame` (sommen zijn onafhankelijk van de seeing, in
//!   tegenstelling tot pixelwaarden). Alleen vrijstaande sterren (geen andere gevonden ster
//!   binnen apertuur + ring + 2·FWHM), want een buur die half in de apertuur valt, telt bij
//!   andere seeing anders mee. Uitschieters (variabelen, blends, een spoor door een
//!   ster) vallen weg buiten mediaan ± 4σ in log a. Per vak een Gaussisch gewogen gemiddelde
//!   van log a over de sterren (elk met gewicht 1/variantie uit de ruis van beide sommen;
//!   breedte `max(1,5·vak, ½·√(oppervlak/aantal))`), lokaal
//!   lineair (gewogen kleinste kwadraten met een vlak, zoals LOESS: W. S. Cleveland, JASA 74,
//!   829, 1979), zodat er aan de rand geen scheefheid ontstaat; met een voorkennis-gewicht
//!   van 2 sterren op de mediaan, zodat lege streken naar de mediaan gaan. Te weinig
//!   (gewogen < 8) sterren rondom: lokaal constant.
//!   Minder dan 5 bruikbare sterren: a = 1 overal (en dat wordt gemeld).
//! * *Niveau b* per vak = dat niveau van het verschil. Ongeldige vakken (te weinig pixels, of meer
//!   dan de helft weggeclipt: dan is het vak vooral structuur, zoals een nevelkern of een
//!   spoor) worden gevuld vanuit hun geldige buren. Geen mediaanfilter over het rooster: dat
//!   poetst op een grof rooster de kromming van een gradiënt weg (in een test gaf dat 2σ fout
//!   in de hoeken).
//! * *Interpolatie* bicubisch (Keys 1981, a = −0,5, dezelfde kern als bij het uitlijnen)
//!   tussen de vakmiddens; buiten het rooster worden de knopen kwadratisch doorgetrokken door
//!   de drie buitenste knopen (constant zou een steile gradiënt aan de rand afvlakken,
//!   lineair een kromme). Bicubisch en niet bilineair: bilineair
//!   heeft bij een kromme gradiënt tussen de knopen een fout van `f''·vak²/8` (in een test
//!   3× zo groot als de toegestane fout). Per rij één verticale interpolatie van het rooster,
//!   daarna per pixel vier gewichten die per kolom vooraf berekend zijn.
//! * Geheugen: per frame alleen het rooster (enkele kB) plus tijdens het meten één frame, de
//!   referentie en een sterrenmasker (1 byte per pixel) volledig; het stapelen zelf blijft in
//!   stroken.

use crate::image::Image;
use crate::register::Affine;
use crate::stars::Star;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalNormOptions {
    /// Grootte van een rastervak in pixels (64..512, standaard 128).
    pub grid: usize,
    /// Ook de schaal per vak (`a`), niet alleen het niveau (`b`).
    pub scale: bool,
}

impl Default for LocalNormOptions {
    fn default() -> Self {
        Self {
            grid: 128,
            scale: false,
        }
    }
}

impl LocalNormOptions {
    /// Rastergrootte binnen het toegestane bereik.
    pub fn cell(&self) -> usize {
        self.grid.clamp(64, 512)
    }
}

/// Robuust niveau per rastervak (op het referentierooster), per kanaal. NaN = ongeldig.
#[derive(Debug, Clone, PartialEq)]
pub struct CellLevels {
    pub cell: usize,
    pub gw: usize,
    pub gh: usize,
    pub loc: Vec<Vec<f32>>,
}

/// Mediaan na asymmetrische sigma-clipping; `None` bij te weinig waarden.
fn clipped_level(v: &mut Vec<f32>) -> Option<f32> {
    if v.len() < 32 {
        return None;
    }
    let start = v.len();
    for _ in 0..4 {
        let (m, mad) = crate::stats::median_mad(v);
        let s = 1.4826 * mad;
        if s <= 0.0 {
            return Some(m);
        }
        let before = v.len();
        v.retain(|x| *x >= m - 3.0 * s && *x <= m + 2.5 * s);
        if v.len() == before {
            break;
        }
        if v.len() < 32 {
            return None;
        }
    }
    // meer dan de helft weggeclipt: het vak is vooral structuur (nevelkern, spoor), geen
    // betrouwbaar niveau
    if 2 * v.len() < start {
        return None;
    }
    Some(crate::stats::median(v))
}

/// Waarde van een vak in zijn middelpunt: eerst clippen (zie [`clipped_level`]), dan een
/// vlak `v ≈ p + q·x + r·y` door de overgebleven waarden (kleinste kwadraten) en dat vlak in
/// het vakmidden. Een vlak in plaats van alleen de mediaan, omdat een deels gemaskeerd vak
/// (sterren, de rand) anders het niveau van een ander zwaartepunt meet.
fn cell_value(b: &[(u16, u16, f32)], cell: usize) -> Option<f32> {
    let mut v: Vec<f32> = b.iter().map(|p| p.2).collect();
    let level = clipped_level(&mut v)?;
    let s = 1.4826 * crate::stats::median_mad(&v).1;
    // dezelfde grenzen als de laatste ronde van het clippen, rond het gevonden niveau
    let (lo, hi) = if s > 0.0 {
        (level - 3.0 * s, level + 2.5 * s)
    } else {
        (f32::NEG_INFINITY, f32::INFINITY)
    };
    let c0 = (cell as f64 - 1.0) / 2.0;
    let mut mm = [[0f64; 3]; 3];
    let mut r = [0f64; 3];
    let mut n = 0;
    for &(x, y, val) in b {
        if val < lo || val > hi {
            continue;
        }
        let row = [
            1.0,
            (x as f64 - c0) / cell as f64,
            (y as f64 - c0) / cell as f64,
        ];
        for i in 0..3 {
            for j in 0..3 {
                mm[i][j] += row[i] * row[j];
            }
            r[i] += row[i] * val as f64;
        }
        n += 1;
    }
    if n < 32 {
        return Some(level);
    }
    match crate::register::solve3_pub(mm, r) {
        // het vlak mag het niveau niet ver van de mediaan trekken (bv. bij een smal stuk vak)
        Some(sol) if (sol[0] as f32 - level).abs() <= 3.0 * s.max(1e-9) => Some(sol[0] as f32),
        _ => Some(level),
    }
}

/// Sterrenmasker op het referentierooster: cirkels met straal `max(3, 2·FWHM) + 1` rond de
/// sterren van de referentie en rond de (teruggerekende) sterren van het frame.
fn star_mask(w: usize, h: usize, stars: impl Iterator<Item = (f32, f32, f32)>) -> Vec<bool> {
    let stars: Vec<(f32, f32, f32)> = stars.collect();
    let fw: Vec<f32> = stars.iter().map(|s| s.2).collect();
    let med = crate::stats::median(&fw).max(1.0);
    let mut m = vec![false; w * h];
    // "sterren" die veel breder zijn dan de mediaan (een nevelkern die de detectie als ster
    // zag) niet maskeren: een grote schijf uit een vak haalt het zwaartepunt van het vak weg
    for &(sx, sy, fwhm) in stars.iter().filter(|s| s.2 <= 3.0 * med) {
        let r = (2.0 * fwhm).max(3.0) + 1.0;
        let ri = r.ceil() as isize;
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if (dx * dx + dy * dy) as f32 > r * r {
                    continue;
                }
                let (x, y) = (sx.round() as isize + dx, sy.round() as isize + dy);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                    m[y as usize * w + x as usize] = true;
                }
            }
        }
    }
    m
}

/// Bilineair bemonsteren; `None` buiten het beeld.
#[inline]
fn bilinear(p: &[f32], w: usize, h: usize, x: f64, y: f64) -> Option<f32> {
    if x < 0.0 || y < 0.0 || x > (w - 1) as f64 || y > (h - 1) as f64 {
        return None;
    }
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = ((x - x0 as f64) as f32, (y - y0 as f64) as f32);
    let a = p[y0 * w + x0] * (1.0 - tx) + p[y0 * w + x1] * tx;
    let b = p[y1 * w + x0] * (1.0 - tx) + p[y1 * w + x1] * tx;
    Some(a * (1.0 - ty) + b * ty)
}

/// Niveau van het verschil `ref − a·frame` per rastervak van het referentierooster en per
/// kanaal (NaN = ongeldig vak). `t` brengt referentie- naar framecoördinaten; het frame wordt
/// bilineair bemonsterd. `a` = schaal per vak en kanaal (`None` = 1).
///
/// Het verschil wordt pixel voor pixel genomen en pas dan robuust samengevat: het verschil
/// van twee medianen is niet de mediaan van het verschil zodra er structuur (een nevel) en
/// een gradiënt in hetzelfde vak zitten; zo valt de nevel er precies uit.
pub fn offset_cells(
    reference: &Image,
    frame: &Image,
    ref_stars: &[Star],
    frame_stars: &[Star],
    t: &Affine,
    cell: usize,
    a: Option<&[Vec<f32>]>,
) -> Vec<Vec<f32>> {
    let (w, h) = (reference.width, reference.height);
    let (gw, gh) = (w.div_ceil(cell).max(1), h.div_ceil(cell).max(1));
    let inv = t.inverse().unwrap_or(Affine::IDENTITY);
    let mask = star_mask(
        w,
        h,
        ref_stars
            .iter()
            .map(|s| (s.x, s.y, s.fwhm))
            .chain(frame_stars.iter().map(|s| {
                let (x, y) = inv.apply(s.x as f64, s.y as f64);
                (x as f32, y as f32, s.fwhm)
            })),
    );
    let mut out = vec![];
    for c in 0..reference.channels.min(frame.channels) {
        let (pr, pf) = (reference.plane(c), frame.plane(c));
        let mut buckets: Vec<Vec<(u16, u16, f32)>> = vec![vec![]; gw * gh];
        for y in (0..h).step_by(2) {
            for x in (0..w).step_by(2) {
                let i = y * w + x;
                if mask[i] || !pr[i].is_finite() {
                    continue;
                }
                let (fx, fy) = t.apply(x as f64, y as f64);
                let Some(v) = bilinear(pf, frame.width, frame.height, fx, fy) else {
                    continue;
                };
                let k = (y / cell) * gw + x / cell;
                let ak = a.map_or(1.0, |a| a[c][k]);
                buckets[k].push(((x % cell) as u16, (y % cell) as u16, pr[i] - ak * v));
            }
        }
        out.push(
            buckets
                .iter()
                .map(|b| cell_value(b, cell).unwrap_or(f32::NAN))
                .collect(),
        );
    }
    out
}

/// Aperture-som boven de achtergrond per kanaal, en de ruis van die som. `None` als de
/// apertuur (met ring) niet in het beeld past.
pub fn aperture_flux(img: &Image, x: f32, y: f32, r: f32) -> Option<Vec<(f32, f32)>> {
    let (w, h) = (img.width as isize, img.height as isize);
    let ro = r + 4.0;
    let ri = ro.ceil() as isize;
    let (xc, yc) = (x.round() as isize, y.round() as isize);
    if xc - ri < 0 || yc - ri < 0 || xc + ri >= w || yc + ri >= h {
        return None;
    }
    let mut out = vec![];
    for c in 0..img.channels {
        let p = img.plane(c);
        let (mut sum, mut n) = (0f64, 0usize);
        let mut ring = vec![];
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                let (xx, yy) = (xc + dx, yc + dy);
                let d2 = (xx as f32 - x).powi(2) + (yy as f32 - y).powi(2);
                let v = p[(yy * w + xx) as usize];
                if d2 <= r * r {
                    sum += v as f64;
                    n += 1;
                } else if d2 >= (r + 1.0).powi(2) && d2 <= ro * ro {
                    ring.push(v);
                }
            }
        }
        if ring.len() < 8 || n == 0 {
            return None;
        }
        let (bg, mad) = crate::stats::median_mad(&ring);
        let flux = sum as f32 - n as f32 * bg;
        // ruis van de som plus die van de achtergrond (variantie mediaan ≈ π/2·σ²/m)
        let (nf, mf) = (n as f32, ring.len() as f32);
        let noise = 1.4826 * mad * (nf + nf * nf * 1.571 / mf).sqrt();
        out.push((flux, noise));
    }
    Some(out)
}

/// Positie op het referentierooster en per kanaal (verhouding, gewicht).
pub type StarRatio = (f32, f32, Vec<(f32, f32)>);

/// De normalisatie van één frame: `a` en `b` per vak en kanaal.
#[derive(Debug, Clone, PartialEq)]
pub struct NormMap {
    pub cell: usize,
    pub gw: usize,
    pub gh: usize,
    pub a: Vec<Vec<f32>>,
    pub b: Vec<Vec<f32>>,
    /// Aantal sterren waarop de schaal rust (0 = alleen niveau).
    pub stars: usize,
}

impl NormMap {
    /// Positie in rastereenheden (vakmiddens op gehele getallen), binnen de halve vakrand.
    #[inline]
    fn grid_pos(&self, v: f32, n: usize) -> f32 {
        ((v + 0.5) / self.cell as f32 - 0.5).clamp(-0.5, n as f32 - 0.5)
    }

    /// Waarde van rasterpunt `i` (mag −2..n+1 zijn). Buiten het rooster kwadratisch
    /// doorgetrokken door de drie buitenste knopen (lineair bij twee, constant bij één):
    /// exact voor een gradiënt met kromming, zodat de randen niet afwijken.
    #[inline]
    fn node(g: &[f32], stride: usize, n: usize, i: isize) -> f32 {
        let at = |k: usize| g[k * stride];
        if i >= 0 && (i as usize) < n {
            return at(i as usize);
        }
        // d = afstand buiten de rand (1 of 2); e0, e1, e2 = buitenste knopen naar binnen toe
        let (d, e0, e1, e2) = if i < 0 {
            let d = (-i) as f32;
            (d, at(0), at(1.min(n - 1)), at(2.min(n - 1)))
        } else {
            let d = (i - n as isize + 1) as f32;
            (
                d,
                at(n - 1),
                at(n.saturating_sub(2)),
                at(n.saturating_sub(3)),
            )
        };
        match n {
            1 => e0,
            2 => e0 + (e0 - e1) * d,
            // Lagrange door 0, 1, 2 in −d
            _ => {
                let l0 = (d + 1.0) * (d + 2.0) / 2.0;
                let l1 = -d * (d + 2.0);
                let l2 = d * (d + 1.0) / 2.0;
                l0 * e0 + l1 * e1 + l2 * e2
            }
        }
    }

    /// Kubisch (Keys, a = −0,5) langs één as door de knopen `i0−1 .. i0+2`.
    #[inline]
    fn cubic(g: &[f32], stride: usize, n: usize, f: f32) -> f32 {
        let i0 = f.floor();
        let t = f - i0;
        let i0 = i0 as isize;
        let w = [keys(t + 1.0), keys(t), keys(1.0 - t), keys(2.0 - t)];
        (0..4)
            .map(|k| w[k] * Self::node(g, stride, n, i0 - 1 + k as isize))
            .sum()
    }

    /// Rij `fy` (in rastereenheden) van een rooster, kubisch geïnterpoleerd.
    fn row(&self, g: &[f32], fy: f32, out: &mut [f32]) {
        for (i, o) in out.iter_mut().enumerate() {
            *o = Self::cubic(&g[i..], self.gw, self.gh, fy);
        }
    }

    /// `(a, b)` op referentiepositie (x, y) voor kanaal `ch`.
    pub fn eval(&self, ch: usize, x: f32, y: f32) -> (f32, f32) {
        let (fx, fy) = (self.grid_pos(x, self.gw), self.grid_pos(y, self.gh));
        let mut ra = vec![0f32; self.gw];
        let mut rb = vec![0f32; self.gw];
        self.row(&self.a[ch], fy, &mut ra);
        self.row(&self.b[ch], fy, &mut rb);
        (
            Self::cubic(&ra, 1, self.gw, fx),
            Self::cubic(&rb, 1, self.gw, fx),
        )
    }

    /// Pas toe op rijen `y0..` (breedte `w`) van het referentierooster; NaN blijft NaN.
    pub fn apply_rows(&self, ch: usize, y0: usize, w: usize, data: &mut [f32]) {
        let mut ra = vec![0f32; self.gw];
        let mut rb = vec![0f32; self.gw];
        // horizontale gewichten per kolom hangen niet van de rij af
        let cols: Vec<(isize, [f32; 4])> = (0..w)
            .map(|x| {
                let f = self.grid_pos(x as f32, self.gw);
                let i0 = f.floor();
                let t = f - i0;
                (
                    i0 as isize,
                    [keys(t + 1.0), keys(t), keys(1.0 - t), keys(2.0 - t)],
                )
            })
            .collect();
        for (j, row) in data.chunks_mut(w).enumerate() {
            let fy = self.grid_pos((y0 + j) as f32, self.gh);
            self.row(&self.a[ch], fy, &mut ra);
            self.row(&self.b[ch], fy, &mut rb);
            for (v, (i0, wx)) in row.iter_mut().zip(&cols) {
                if !v.is_finite() {
                    continue;
                }
                let (mut a, mut b) = (0f32, 0f32);
                for (k, wk) in wx.iter().enumerate() {
                    let i = i0 - 1 + k as isize;
                    a += wk * Self::node(&ra, 1, self.gw, i);
                    b += wk * Self::node(&rb, 1, self.gw, i);
                }
                *v = a * *v + b;
            }
        }
    }
}

/// Keys-kern (a = −0,5), zoals bij het uitlijnen.
#[inline]
fn keys(t: f32) -> f32 {
    let t = t.abs();
    if t < 1.0 {
        1.5 * t * t * t - 2.5 * t * t + 1.0
    } else if t < 2.0 {
        -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0
    } else {
        0.0
    }
}

/// Hoe één frame naar de referentie wordt gebracht: één verschuiving per kanaal (de gewone,
/// globale additieve normalisatie) of een lokale kaart.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameNorm {
    /// `v + shift[kanaal]`
    Shift(Vec<f32>),
    /// `a(x, y)·v + b(x, y)`
    Local(std::sync::Arc<NormMap>),
}

impl FrameNorm {
    /// Pas toe op rijen `y0..` (breedte `w`) van het referentierooster; NaN blijft NaN.
    pub fn apply_rows(&self, ch: usize, y0: usize, w: usize, data: &mut [f32]) {
        match self {
            FrameNorm::Shift(s) => {
                let s = s.get(ch).copied().unwrap_or(0.0);
                if s != 0.0 {
                    data.iter_mut().for_each(|v| *v += s);
                }
            }
            FrameNorm::Local(m) => m.apply_rows(ch, y0, w, data),
        }
    }

    /// `(a, b)` op referentiepositie (x, y).
    pub fn eval(&self, ch: usize, x: f32, y: f32) -> (f32, f32) {
        match self {
            FrameNorm::Shift(s) => (1.0, s.get(ch).copied().unwrap_or(0.0)),
            FrameNorm::Local(m) => m.eval(ch, x, y),
        }
    }

    pub fn is_local(&self) -> bool {
        matches!(self, FrameNorm::Local(_))
    }
}

/// Sterfotometrie voor de schaal: per ster (positie op het referentierooster) en kanaal de
/// verhouding `F_ref·|det T| / F_frame` met zijn gewicht (1 / variantie van de log). Alleen
/// sterren met een som van minstens 10× de ruis in beide beelden.
pub fn star_ratios(
    reference: &Image,
    frame: &Image,
    ref_stars: &[Star],
    t: &Affine,
    radius: f32,
) -> Vec<StarRatio> {
    let det = t.det().abs() as f32;
    let mut out = vec![];
    // alleen vrijstaande sterren: geen andere gevonden ster binnen apertuur + ring + 2·FWHM
    let free = |s: &Star| {
        ref_stars.iter().all(|o| {
            std::ptr::eq(o, s)
                || (o.x - s.x).powi(2) + (o.y - s.y).powi(2) > (radius + 4.0 + 2.0 * o.fwhm).powi(2)
        })
    };
    for s in ref_stars.iter().filter(|s| free(s)) {
        let Some(fr) = aperture_flux(reference, s.x, s.y, radius) else {
            continue;
        };
        let (fx, fy) = t.apply(s.x as f64, s.y as f64);
        let Some(ff) = aperture_flux(frame, fx as f32, fy as f32, radius) else {
            continue;
        };
        let ok = fr
            .iter()
            .zip(&ff)
            .all(|(a, b)| a.0 > 10.0 * a.1 && b.0 > 10.0 * b.1);
        if ok {
            // (verhouding, gewicht = 1 / variantie van log(verhouding))
            let ratios = fr
                .iter()
                .zip(&ff)
                .map(|(a, b)| {
                    let var = (a.1 / a.0).powi(2) + (b.1 / b.0).powi(2);
                    (a.0 * det / b.0, 1.0 / var.max(1e-8))
                })
                .collect();
            out.push((s.x, s.y, ratios));
        }
    }
    out
}

/// Ongeldige vakken vullen vanuit hun geldige buren (steeds het gemiddelde van de al bekende
/// buren). Geldige vakken blijven zoals ze zijn: geen mediaanfilter, want dat poetst op een
/// grof rooster de kromming van een gradiënt weg.
fn fill_invalid(g: &[f32], gw: usize, gh: usize) -> Option<Vec<f32>> {
    let mut m = g.to_vec();
    if m.iter().all(|v| !v.is_finite()) {
        return None;
    }
    // vullen: steeds het gemiddelde van de al bekende buren
    while m.iter().any(|v| !v.is_finite()) {
        let prev = m.clone();
        for j in 0..gh {
            for i in 0..gw {
                if prev[j * gw + i].is_finite() {
                    continue;
                }
                let (mut s, mut n) = (0f32, 0);
                for dj in -1isize..=1 {
                    for di in -1isize..=1 {
                        let (a, b) = (i as isize + di, j as isize + dj);
                        if a >= 0 && b >= 0 && (a as usize) < gw && (b as usize) < gh {
                            let x = prev[b as usize * gw + a as usize];
                            if x.is_finite() {
                                s += x;
                                n += 1;
                            }
                        }
                    }
                }
                if n > 0 {
                    m[j * gw + i] = s / n as f32;
                }
            }
        }
    }
    Some(m)
}

/// Schaal per vak uit de sterverhoudingen van één kanaal: (x, y, verhouding, gewicht).
fn scale_grid(
    ratios: &[(f32, f32, f32, f32)],
    gw: usize,
    gh: usize,
    cell: usize,
) -> Option<(Vec<f32>, usize)> {
    let ok = |r: &&(f32, f32, f32, f32)| r.2 > 0.0 && r.2.is_finite() && r.3 > 0.0;
    let logs: Vec<f32> = ratios.iter().filter(ok).map(|r| r.2.ln()).collect();
    if logs.len() < 5 {
        return None;
    }
    let (m, mad) = crate::stats::median_mad(&logs);
    let lim = 4.0 * 1.4826 * mad + 0.02;
    let kept: Vec<(f32, f32, f32, f32)> = ratios
        .iter()
        .filter(ok)
        .filter(|r| (r.2.ln() - m).abs() <= lim)
        .map(|r| (r.0, r.1, r.2.ln(), r.3))
        .collect();
    if kept.len() < 5 {
        return None;
    }
    // gewichten relatief: een gemiddelde ster telt 1
    let wmean = kept.iter().map(|r| r.3 as f64).sum::<f64>() / kept.len() as f64;
    let (w, h) = ((gw * cell) as f32, (gh * cell) as f32);
    let bw = (1.5 * cell as f32).max(0.5 * (w * h / kept.len() as f32).sqrt());
    let mut g = vec![0f32; gw * gh];
    for j in 0..gh {
        for i in 0..gw {
            let (cx, cy) = (
                (i as f32 + 0.5) * cell as f32,
                (j as f32 + 0.5) * cell as f32,
            );
            // lokaal lineair: l ≈ α + βx·dx + βy·dy (gewogen), voorkennis 2 sterren op α = m
            let mut mm = [[0f64; 3]; 3];
            let mut r = [0f64; 3];
            let (mut s0, mut n0) = (2.0 * m as f64, 2.0f64);
            for (x, y, l, sw) in &kept {
                let (dx, dy) = (((x - cx) / bw) as f64, ((y - cy) / bw) as f64);
                let wt = (-(dx * dx + dy * dy) / 2.0).exp() * (*sw as f64 / wmean);
                let row = [1.0, dx, dy];
                for a in 0..3 {
                    for b in 0..3 {
                        mm[a][b] += wt * row[a] * row[b];
                    }
                    r[a] += wt * row[a] * *l as f64;
                }
                s0 += wt * *l as f64;
                n0 += wt;
            }
            mm[0][0] += 2.0;
            r[0] += 2.0 * m as f64;
            // te weinig sterren rondom voor een helling: lokaal constant
            let alpha = match crate::register::solve3_pub(mm, r) {
                Some(sol) if n0 > 8.0 => sol[0],
                _ => s0 / n0,
            };
            g[j * gw + i] = (alpha as f32).exp().clamp(0.2, 5.0);
        }
    }
    Some((g, kept.len()))
}

/// Rasterformaat `(vakken breed, vakken hoog)` voor een beeld en vakgrootte.
pub fn grid_size(w: usize, h: usize, cell: usize) -> (usize, usize) {
    (w.div_ceil(cell).max(1), h.div_ceil(cell).max(1))
}

/// Schaal per vak en kanaal uit de sterverhoudingen; `None` per kanaal als er te weinig
/// bruikbare sterren zijn (dan geldt a = 1). Geeft ook het aantal gebruikte sterren.
pub fn scale_cells(
    ratios: &[StarRatio],
    channels: usize,
    (gw, gh): (usize, usize),
    cell: usize,
) -> (Vec<Vec<f32>>, usize) {
    let mut out = vec![];
    let mut stars = 0;
    for c in 0..channels {
        let rc: Vec<(f32, f32, f32, f32)> = ratios
            .iter()
            .filter(|r| r.2.len() > c)
            .map(|(x, y, v)| (*x, *y, v[c].0, v[c].1))
            .collect();
        match scale_grid(&rc, gw, gh, cell) {
            Some((g, n)) => {
                stars = stars.max(n);
                out.push(g);
            }
            None => out.push(vec![1.0; gw * gh]),
        }
    }
    (out, stars)
}

/// Maak de normalisatie van een frame uit de schaal per vak (`a`) en de niveaus van het
/// verschil per vak (`b`, uit [`offset_cells`] met diezelfde `a`). `Err` als er geen enkel
/// bruikbaar vak is.
pub fn build(
    (gw, gh): (usize, usize),
    cell: usize,
    a: Vec<Vec<f32>>,
    b: &[Vec<f32>],
    stars: usize,
) -> Result<NormMap, String> {
    let mut bf = vec![];
    for raw in b {
        bf.push(fill_invalid(raw, gw, gh).ok_or("geen enkel bruikbaar rastervak")?);
    }
    Ok(NormMap {
        cell,
        gw,
        gh,
        a,
        b: bf,
        stars,
    })
}

/// Alles in één: de normalisatie die `frame` (via `t`, referentie → frame) op `reference`
/// legt.
pub fn normalize_frame(
    reference: &Image,
    frame: &Image,
    ref_stars: &[Star],
    frame_stars: &[Star],
    t: &Affine,
    o: &LocalNormOptions,
    star_radius: f32,
) -> Result<NormMap, String> {
    let cell = o.cell();
    let gs = grid_size(reference.width, reference.height, cell);
    let ch = reference.channels.min(frame.channels);
    let (a, stars) = if o.scale {
        let ratios = star_ratios(reference, frame, ref_stars, t, star_radius);
        scale_cells(&ratios, ch, gs, cell)
    } else {
        (vec![vec![1.0; gs.0 * gs.1]; ch], 0)
    };
    let b = offset_cells(reference, frame, ref_stars, frame_stars, t, cell, Some(&a));
    build(gs, cell, a, &b, stars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    #[test]
    fn inverse_and_offsets_follow_the_sky() {
        let t = Affine {
            a: 0.999,
            b: -0.02,
            c: 3.4,
            d: 0.02,
            e: 0.999,
            f: -2.2,
        };
        let inv = t.inverse().unwrap();
        let (x, y) = t.apply(10.0, 20.0);
        let (bx, by) = inv.apply(x, y);
        assert!((bx - 10.0).abs() < 1e-9 && (by - 20.0).abs() < 1e-9);
        // hemel met nevel, vast aan de hemel; het frame heeft er een eigen kromme gradiënt
        // bij (in framecoördinaten): b moet precies die gradiënt terugzetten
        let (w, h) = (256, 192);
        let sky = |x: f64, y: f64| {
            0.1 + 0.0002 * x as f32
                + 0.02 * (-((x - 120.0).powi(2) + (y - 90.0).powi(2)) as f32 / 1800.0).exp()
        };
        let grad =
            |x: f64, y: f64| 0.01 * ((x - 100.0).powi(2) + (y - 50.0).powi(2)) as f32 / 40_000.0;
        let reference = Image::from_fn(w, h, 1, |x, y, _| {
            sky(x as f64, y as f64) + 0.001 * gauss(y * w + x, 1)
        });
        let frame = Image::from_fn(w, h, 1, |x, y, _| {
            let (rx, ry) = inv.apply(x as f64, y as f64);
            sky(rx, ry) + grad(x as f64, y as f64) + 0.001 * gauss(y * w + x, 2)
        });
        let m = normalize_frame(
            &reference,
            &frame,
            &[],
            &[],
            &t,
            &LocalNormOptions {
                grid: 64,
                scale: false,
            },
            3.0,
        )
        .unwrap();
        let mut worst = 0f32;
        for y in (8..h - 8).step_by(8) {
            for x in (8..w - 8).step_by(8) {
                let (fx, fy) = t.apply(x as f64, y as f64);
                let (_, b) = m.eval(0, x as f32, y as f32);
                worst = worst.max((b + grad(fx, fy)).abs());
            }
        }
        assert!(worst < 3e-4, "grootste fout {worst}");
    }

    #[test]
    fn scale_from_stars_and_offset_from_sky() {
        let (w, h) = (512, 384);
        let mut s = 7u64;
        let mut rnd = || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % 100_000) as f32 / 1e5
        };
        let stars: Vec<(f32, f32, f32)> = (0..200)
            .map(|_| (8.0 + rnd() * 496.0, 8.0 + rnd() * 368.0, 0.05 + 0.4 * rnd()))
            .collect();
        // frame: doorzicht 0,7 links tot 0,9 rechts, en een andere gradiënt
        let trans = |x: f32| 0.7 + 0.2 * x / w as f32;
        let mut reference = Image::new(w, h, 1);
        let mut frame = Image::new(w, h, 1);
        for (i, v) in reference.data.iter_mut().enumerate() {
            *v = 0.1 + 0.002 * gauss(i, 3);
        }
        for (i, v) in frame.data.iter_mut().enumerate() {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            *v = 0.1 * trans(x) + 0.03 * y / h as f32 + 0.002 * gauss(i, 4);
        }
        for (x, y, a) in &stars {
            add_gaussian(&mut reference.data, w, h, *x, *y, *a, 2.5);
            // zelfde flux, andere seeing: piek × (2,5/3,2)²
            add_gaussian(
                &mut frame.data,
                w,
                h,
                *x,
                *y,
                a * trans(*x) * (2.5f32 / 3.2).powi(2),
                3.2,
            );
        }
        let ref_stars: Vec<Star> = stars
            .iter()
            .map(|(x, y, a)| Star {
                x: *x,
                y: *y,
                flux: *a,
                peak: *a,
                fwhm: 3.2,
                roundness: 1.0,
            })
            .collect();
        let ratios = star_ratios(&reference, &frame, &ref_stars, &Affine::IDENTITY, 6.4);
        assert!(ratios.len() > 40, "{}", ratios.len());
        let o = LocalNormOptions {
            grid: 64,
            scale: true,
        };
        let m = normalize_frame(
            &reference,
            &frame,
            &ref_stars,
            &ref_stars,
            &Affine::IDENTITY,
            &o,
            6.4,
        )
        .unwrap();
        assert!(m.stars > 40);

        // schaal = 1 / doorzicht, links en rechts
        for (x, y) in [(60.0, 190.0), (256.0, 90.0), (450.0, 300.0)] {
            let (a, b) = m.eval(0, x, y);
            let want = 1.0 / trans(x);
            assert!(
                (a - want).abs() < 0.04 * want,
                "a({x}) = {a}, verwacht {want}"
            );
            // achtergrond: ref 0,1 = a·frame + b
            let f = 0.1 * trans(x) + 0.03 * y / h as f32;
            assert!((a * f + b - 0.1).abs() < 0.002, "b({x},{y}) = {b}");
        }
        // toepassen op een rij
        let mut row: Vec<f32> = (0..w).map(|x| 0.1 * trans(x as f32) + 0.015).collect();
        row[3] = f32::NAN;
        m.apply_rows(0, 192, w, &mut row);
        assert!(row[3].is_nan());
        let mid = row[150..350].iter().sum::<f32>() / 200.0;
        assert!((mid - 0.1).abs() < 0.003, "{mid}");
    }
}
