//! Drizzle: uitgelijnde frames lineair samenvoegen op een (fijner) uitvoerrooster zonder ze
//! eerst te interpoleren; ook rechtstreeks uit het Bayer-mozaïek (zonder debayeren).
//!
//! **Bronnen** (openbaar):
//! * A. S. Fruchter & R. N. Hook, "Drizzle: A Method for the Linear Reconstruction of
//!   Undersampled Images", PASP 114, 144 (2002). Variable-pixel linear reconstruction: elk
//!   invoerpixel krimpt tot een "druppel" (zijde `pixfrac` × de pixel), wordt via de
//!   uitlijning op het uitvoerrooster gelegd (schaal 1×, 2×, 3×) en zijn waarde telt mee in
//!   elk uitvoerpixel naar rato van de overlappende oppervlakte `a` en het framegewicht `w`:
//!   `I = Σ a·w·v / Σ a·w`, met `W = Σ a·w` als gewichtskaart. Zonder dithering, of met te
//!   weinig frames, blijven er gaten (`W = 0`) en een ongelijke ruis.
//! * Afwijzen kan niet per pixelstapel (er is geen vaste stapel per uitvoerpixel). Daarom de
//!   werkwijze uit hetzelfde artikel (§ 7, "blot" en kosmische straling) en de
//!   driz_cr-stap van MultiDrizzle (A. M. Koekemoer, A. S. Fruchter, R. N. Hook & W. Hack,
//!   *MultiDrizzle: An Integrated Pyraf Script for Registering, Cleaning and Combining
//!   Images*, HST Calibration Workshop 2002, p. 337): eerst een gewone stapel met afwijzing,
//!   die wordt terug op elk invoerframe gelegd ("blot"), en een invoerpixel valt af als
//!   `|data − blot| > SNR·σ + schaal·afgeleide`, waarbij de afgeleide het grootste verschil
//!   van het blot-pixel met zijn buren is (zodat een sterkern die net anders valt niet
//!   afvalt). Buren van een afgewezen pixel vallen af bij een lagere drempel.
//! * Bayer-drizzle: elk pixel van het mozaïek telt alleen in het kleurvlak van zijn eigen
//!   filter; met genoeg gedithere frames is er dan geen interpolatie (debayeren) nodig. Dat is
//!   de toepassing van dezelfde formule per kleurvlak (zoals beschreven in openbare
//!   documentatie van DSLR-stapelprogramma's); de code is eigen werk.
//!
//! **Eigen keuzes:**
//! * Coördinaten: pixel (x, y) is het vierkant `[x − ½, x + ½]`. Een referentiepositie X
//!   hoort op het uitvoerrooster bij `U = (X + ½)·schaal`, zodat uitvoerpixel u precies
//!   `[u, u + 1)` beslaat. De uitvoer houdt het oppervlaktehelderheid-niveau van de invoer
//!   (gewogen gemiddelde): een 2×-beeld heeft dezelfde achtergrondwaarde, de flux van een ster
//!   is de som gedeeld door schaal².
//! * Overlap: een druppel is na een affiene transformatie een parallellogram. Is de
//!   transformatie (bijna) zonder draaiing, of precies 90°/180° gedraaid (|b|, |d| of |a|,
//!   |e| < 10⁻³), dan is dat een rechthoek en is de overlap `ox·oy`; anders wordt het
//!   parallellogram tegen elk uitvoerpixel geknipt (Sutherland–Hodgman) en de oppervlakte met
//!   de schoenveterformule bepaald. Beide zijn exact.
//! * Afwijzen: `SNR = 3`, `schaal = 1,2` (standaard; instelbaar), tweede drempel 0,6× voor de
//!   directe buren. σ per frame en kleur uit de MAD van de fijnste schaal (buren van dezelfde
//!   kleur), met een hemelgedomineerd ruismodel `σ(v) = σ_bg·√(max(1, v/achtergrond))` voor
//!   heldere delen. Het blot-beeld is de gewone stapel, bicubisch (Keys) bemonsterd.
//! * Normalisatie: dezelfde als bij het gewone stapelen (één verschuiving per kanaal of de
//!   lokale kaart, [`crate::localnorm`]), per framepixel opgezocht op zijn referentiepositie
//!   (kaart vooraf op een rooster van 16 px in framecoördinaten bemonsterd, bilineair).
//! * Gaten (uitvoerpixels zonder enige bijdrage) worden gevuld uit de gewone stapel
//!   (bicubisch vergroot) en gemeld, met het aandeel binnen het deel dat alle frames dekken.
//! * Dekking: `W / (gemiddeld framegewicht · pixfrac² · kleurfractie)` ≈ het aantal frames
//!   dat een uitvoerpixel effectief dekt (kleurfractie ¼ voor R en B, ½ voor G op een
//!   mozaïek, 1 anders). De dekkingskaart is het minimum over de kleuren.
//! * Geheugen: het hele uitvoerbeeld en de gewichten staan in het geheugen
//!   (2 × kanalen × 4 byte per uitvoerpixel), plus één invoerframe en de gewone stapel. Voor
//!   20 MP en 2× in RGB is dat ≈ 2,5 GB; boven 4 GB weigert drizzle (3× op 20 MP past
//!   niet).
//! * Wat drizzle wél en níet doet: de waarde van een invoerpixel is al over de hele pixel
//!   geïntegreerd; dat kan geen methode ongedaan maken. Het tweede moment van een ster wordt
//!   ster ⊗ pixel ⊗ druppel ⊗ uitvoerpixel, dus de "moment-FWHM" is iets *groter* dan die
//!   van een goede (bicubische) gewone stapel. De winst is de bemonstering: details die
//!   kleiner zijn dan een invoerpixel (dubbelsterren, sterkernen) worden op het fijnere
//!   rooster zichtbaar in plaats van weggemiddeld (zie de test met dubbelsterren), en bij
//!   een mozaïek vervalt het interpoleren van het debayeren.

use crate::debayer::Bayer;
use crate::fits::{self, FitsError};
use crate::image::Image;
use crate::localnorm::FrameNorm;
use crate::register::Affine;
use crate::stack::{check_cancel, sample};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

/// Grens voor het geheugen van drizzle (bytes).
pub const MEMORY_LIMIT: u64 = 4 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DrizzleOptions {
    /// Uitvoerschaal: 1, 2 of 3.
    pub scale: u32,
    /// Grootte van de druppel als deel van een pixel (0,1..1).
    pub pixfrac: f32,
    /// Uit het Bayer-mozaïek (elk pixel alleen in zijn eigen kleur) als de frames dat zijn.
    pub bayer: bool,
    /// Afwijzen: drempel in σ (0 = niet afwijzen).
    pub kappa: f32,
    /// Afwijzen: gewicht van de afgeleide van de gewone stapel.
    pub deriv_scale: f32,
}

impl Default for DrizzleOptions {
    fn default() -> Self {
        Self {
            scale: 2,
            pixfrac: 0.8,
            bayer: false,
            kappa: 3.0,
            deriv_scale: 1.2,
        }
    }
}

impl DrizzleOptions {
    /// Bayer-drizzle op 1× (geen debayeren).
    pub fn bayer_1x() -> Self {
        Self {
            scale: 1,
            pixfrac: 1.0,
            bayer: true,
            ..Self::default()
        }
    }

    /// Korte naam voor verslagen: "Bayer 1×", "2×", "2× Bayer".
    pub fn label(&self) -> String {
        match (self.scale, self.bayer) {
            (1, true) => "Bayer 1×".into(),
            (s, true) => format!("{s}× Bayer"),
            (s, false) => format!("{s}×"),
        }
    }
}

/// Een frame voor drizzle: het bestand (mozaïek of gedebayerd), de uitlijning
/// (referentie → frame), het gewicht en de normalisatie zoals bij het gewone stapelen.
#[derive(Debug, Clone)]
pub struct DrizzleFrame {
    pub path: PathBuf,
    pub to_frame: Affine,
    pub weight: f32,
    pub norm: FrameNorm,
}

/// Hoe goed er gedithered is, uit de verschuivingen van het uitlijnen.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DitherStats {
    pub frames: usize,
    /// RMS-afstand van de verschuivingen tot hun gemiddelde (px).
    pub spread: f32,
    /// Deel van de 4×4 subpixelvakken (verschuiving modulo 1) dat bezet is.
    pub phase_cover: f32,
    /// Deel van de 4×4 vakken van de verschuiving modulo 2 (Bayer-patroon) dat bezet is.
    pub bayer_cover: f32,
}

/// Dithering uit de transformaties (referentie → frame), gemeten in het beeldmidden.
pub fn dither_stats(transforms: &[Affine], (w, h): (usize, usize)) -> DitherStats {
    let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
    let shifts: Vec<(f64, f64)> = transforms
        .iter()
        .map(|t| {
            let (x, y) = t.apply(cx, cy);
            (x - cx, y - cy)
        })
        .collect();
    let n = shifts.len();
    if n == 0 {
        return DitherStats::default();
    }
    let (mx, my) = shifts.iter().fold((0.0, 0.0), |a, s| {
        (a.0 + s.0 / n as f64, a.1 + s.1 / n as f64)
    });
    let spread = (shifts
        .iter()
        .map(|s| (s.0 - mx).powi(2) + (s.1 - my).powi(2))
        .sum::<f64>()
        / n as f64)
        .sqrt();
    let cover = |period: f64| {
        let mut bins = [false; 16];
        for s in &shifts {
            let fx = (s.0.rem_euclid(period) / period * 4.0) as usize;
            let fy = (s.1.rem_euclid(period) / period * 4.0) as usize;
            bins[fy.min(3) * 4 + fx.min(3)] = true;
        }
        bins.iter().filter(|b| **b).count() as f32 / 16.0
    };
    DitherStats {
        frames: n,
        spread: spread as f32,
        phase_cover: cover(1.0),
        bayer_cover: cover(2.0),
    }
}

/// Oordeel over drizzle voor deze subs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Good,
    Doubtful,
    Bad,
}

/// Advies: is drizzle zinvol met zoveel subs, deze dithering (als die al gemeten is) en deze
/// FWHM (px)?
pub fn advice(
    subs: usize,
    dither: Option<&DitherStats>,
    fwhm: Option<f32>,
    o: &DrizzleOptions,
) -> (Verdict, String) {
    if subs < 15 {
        return (
            Verdict::Bad,
            tr!(
                "Te weinig subs voor drizzle ({n}): minstens 20, liefst 40 of meer.",
                n = subs
            ),
        );
    }
    let Some(d) = dither else {
        return (
            Verdict::Doubtful,
            tr!(
                "{n} subs; de dithering is nog niet gemeten (dat gebeurt bij het stapelen). Drizzle werkt alleen met dithering (PHD2/NINA: elke 1 à 3 subs).",
                n = subs
            ),
        );
    };
    let cover = if o.bayer && o.scale == 1 {
        d.bayer_cover
    } else {
        d.phase_cover
    };
    if d.spread < 1.0 {
        return (
            Verdict::Bad,
            tr!(
                "Bijna geen dithering gemeten (spreiding {a} px): drizzle geeft dan gaten en ruispatronen.",
                a = format!("{:.1}", d.spread)
            ),
        );
    }
    if cover < 0.5 {
        return (
            Verdict::Doubtful,
            tr!(
                "Dithering ongelijk verdeeld: {a}% van de subpixelposities gedekt.",
                a = format!("{:.0}", 100.0 * cover)
            ),
        );
    }
    if o.scale >= 2 {
        if let Some(f) = fwhm.filter(|f| *f > 3.5) {
            return (
                Verdict::Doubtful,
                tr!(
                    "Sterren zijn al {a} px breed: 2× drizzle maakt het beeld groter, niet scherper.",
                    a = format!("{f:.1}")
                ),
            );
        }
        if subs < 30 {
            return (
                Verdict::Doubtful,
                tr!(
                    "Kan, maar met {n} subs blijft 2× ruizig; 40 of meer is beter.",
                    n = subs
                ),
            );
        }
    }
    (
        Verdict::Good,
        tr!(
            "Goede voorwaarden: {n} subs, dithering {a} px, {b}% van de posities gedekt.",
            n = subs,
            a = format!("{:.1}", d.spread),
            b = format!("{:.0}", 100.0 * cover)
        ),
    )
}

/// Verslag van een drizzle.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DrizzleReport {
    pub scale: u32,
    pub pixfrac: f32,
    pub bayer: bool,
    pub frames: usize,
    /// Dekking (≈ aantal frames) binnen het deel dat alle frames dekken: minimum en mediaan.
    pub coverage_min: f32,
    pub coverage_median: f32,
    /// Uitvoerpixels zonder bijdrage binnen het deel dat alle frames dekken (gevuld uit de
    /// gewone stapel), en hun aandeel daarin. Gaten langs de rand, buiten dat deel, worden
    /// ook gevuld maar niet geteld.
    pub holes: usize,
    pub hole_fraction: f64,
    /// Deel van de invoerpixels dat is afgewezen.
    pub rejected: f64,
    pub dither: DitherStats,
    /// Geschat piekgeheugen (bytes).
    pub memory: u64,
    pub warnings: Vec<String>,
}

pub struct DrizzleResult {
    pub image: Image,
    /// Dekking per uitvoerpixel (minimum over de kleuren), ≈ aantal frames.
    pub coverage: Image,
    pub report: DrizzleReport,
}

/// Geschat piekgeheugen: uitvoer + gewichten, dekking, één invoerframe met vlaggen en de
/// gewone stapel.
pub fn memory_estimate(
    (rw, rh, oc): (usize, usize, usize),
    input_channels: usize,
    scale: u32,
) -> u64 {
    let out = (rw * rh) as u64 * (scale * scale) as u64;
    let first = (rw * rh * oc) as u64 * 4;
    let frame = (rw * rh * input_channels) as u64 * (4 + 1);
    out * oc as u64 * 8 + out * 4 + frame + first
}

/// Ruis en achtergrond per kleur (mozaïek) of per vlak: fijnste schaal met buren van dezelfde
/// kleur.
fn noise_and_level(p: &[f32], w: usize, h: usize, bayer: Option<Bayer>) -> ([f32; 3], [f32; 3]) {
    let step = if bayer.is_some() { 2 } else { 1 };
    let class = |x: usize, y: usize| bayer.map_or(0, |b| b.color(x, y) as usize);
    let mut d: [Vec<f32>; 3] = [vec![], vec![], vec![]];
    let mut lv: [Vec<f32>; 3] = [vec![], vec![], vec![]];
    let ystep = ((h / 600).max(1)) | 1; // oneven, zodat alle kleuren meedoen
    for y in (step..h.saturating_sub(step)).step_by(ystep) {
        for x in step..w.saturating_sub(step) {
            let i = y * w + x;
            let v = p[i];
            let n = 0.25 * (p[i - step] + p[i + step] + p[i - step * w] + p[i + step * w]);
            let c = class(x, y);
            d[c].push(v - n);
            lv[c].push(v);
        }
    }
    let (mut s, mut l) = ([0f32; 3], [0f32; 3]);
    for c in 0..3 {
        if !d[c].is_empty() {
            s[c] = crate::stats::sigma_mad(&d[c]) / 1.25f32.sqrt();
            l[c] = crate::stats::median(&lv[c]);
        }
    }
    (s, l)
}

/// Normalisatie per framepixel: (a, b) op een rooster van 16 px in framecoördinaten.
struct NormSampler {
    step: usize,
    lw: usize,
    lh: usize,
    ab: Vec<(f32, f32)>,
}

impl NormSampler {
    fn new(norm: &FrameNorm, ch: usize, inv: &Affine, w: usize, h: usize) -> Self {
        if let FrameNorm::Shift(s) = norm {
            let b = s.get(ch).copied().unwrap_or(0.0);
            return Self {
                step: w.max(h).max(1),
                lw: 1,
                lh: 1,
                ab: vec![(1.0, b)],
            };
        }
        let step = 16;
        let (lw, lh) = (w.div_ceil(step) + 1, h.div_ceil(step) + 1);
        let mut ab = Vec::with_capacity(lw * lh);
        for j in 0..lh {
            for i in 0..lw {
                let (x, y) = inv.apply((i * step) as f64, (j * step) as f64);
                ab.push(norm.eval(ch, x as f32, y as f32));
            }
        }
        Self { step, lw, lh, ab }
    }

    #[inline]
    fn at(&self, x: usize, y: usize) -> (f32, f32) {
        if self.ab.len() == 1 {
            return self.ab[0];
        }
        let (fx, fy) = (x as f32 / self.step as f32, y as f32 / self.step as f32);
        let (i0, j0) = (
            (fx as usize).min(self.lw - 2),
            (fy as usize).min(self.lh - 2),
        );
        let (tx, ty) = (fx - i0 as f32, fy - j0 as f32);
        let g = |i: usize, j: usize| self.ab[j * self.lw + i];
        let (a00, a10, a01, a11) = (g(i0, j0), g(i0 + 1, j0), g(i0, j0 + 1), g(i0 + 1, j0 + 1));
        let lerp = |p: f32, q: f32, t: f32| p + (q - p) * t;
        (
            lerp(lerp(a00.0, a10.0, tx), lerp(a01.0, a11.0, tx), ty),
            lerp(lerp(a00.1, a10.1, tx), lerp(a01.1, a11.1, tx), ty),
        )
    }
}

/// Oppervlakte van de doorsnede van een convexe veelhoek met het vierkant `[u, u+1]×[v, v+1]`
/// (Sutherland–Hodgman, daarna de schoenveterformule).
fn clip_area(poly: &[(f64, f64)], u: f64, v: f64) -> f64 {
    let mut pts: Vec<(f64, f64)> = poly.to_vec();
    // vier halfvlakken: x ≥ u, x ≤ u+1, y ≥ v, y ≤ v+1
    for k in 0..4 {
        if pts.is_empty() {
            return 0.0;
        }
        let inside = |p: (f64, f64)| match k {
            0 => p.0 >= u,
            1 => p.0 <= u + 1.0,
            2 => p.1 >= v,
            _ => p.1 <= v + 1.0,
        };
        let cut = |a: (f64, f64), b: (f64, f64)| {
            let t = match k {
                0 => (u - a.0) / (b.0 - a.0),
                1 => (u + 1.0 - a.0) / (b.0 - a.0),
                2 => (v - a.1) / (b.1 - a.1),
                _ => (v + 1.0 - a.1) / (b.1 - a.1),
            };
            (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
        };
        let mut out = Vec::with_capacity(pts.len() + 2);
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            match (inside(a), inside(b)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cut(a, b)),
                (false, true) => {
                    out.push(cut(a, b));
                    out.push(b);
                }
                (false, false) => {}
            }
        }
        pts = out;
    }
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        s += a.0 * b.1 - b.0 * a.1;
    }
    0.5 * s.abs()
}

/// Gegevens van één frame die de druppelstap nodig heeft.
struct FrameData<'a> {
    /// Genormaliseerde waarden per invoervlak (NaN = niet gebruiken).
    planes: &'a [Vec<f32>],
    w: usize,
    h: usize,
    bayer: Option<Bayer>,
    inv: Affine,
    to_frame: Affine,
    weight: f32,
}

/// Druppels van één frame in een band uitvoerrijen `[r0, r1)` optellen. `data` en `wsum`
/// bevatten per uitvoerkanaal de rijen van deze band.
#[allow(clippy::too_many_arguments)]
fn drop_band(
    f: &FrameData,
    (ow, oh): (usize, usize),
    scale: f64,
    pixfrac: f64,
    (r0, r1): (usize, usize),
    data: &mut [&mut [f32]],
    wsum: &mut [&mut [f32]],
) {
    // invoerpixels die deze band kunnen raken: hoeken van de band terug naar het frame
    let (y_lo, y_hi) = (r0 as f64 / scale - 0.5, r1 as f64 / scale - 0.5);
    let x_hi = ow as f64 / scale - 0.5;
    let (mut fx0, mut fx1, mut fy0, mut fy1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for (x, y) in [(-0.5, y_lo), (x_hi, y_lo), (-0.5, y_hi), (x_hi, y_hi)] {
        let (a, b) = f.to_frame.apply(x, y);
        fx0 = fx0.min(a);
        fx1 = fx1.max(a);
        fy0 = fy0.min(b);
        fy1 = fy1.max(b);
    }
    let pad = 1.0 + pixfrac;
    let ix0 = (fx0 - pad).floor().max(0.0) as usize;
    let ix1 = ((fx1 + pad).ceil().max(0.0) as usize).min(f.w);
    let iy0 = (fy0 - pad).floor().max(0.0) as usize;
    let iy1 = ((fy1 + pad).ceil().max(0.0) as usize).min(f.h);
    if ix0 >= ix1 || iy0 >= iy1 {
        return;
    }
    let inv = &f.inv;
    let half = 0.5 * pixfrac;
    // randvectoren van de druppel in uitvoereenheden
    let eu = (scale * half * inv.a, scale * half * inv.d);
    let ev = (scale * half * inv.b, scale * half * inv.e);
    let tol = 1e-3 * (inv.a.abs() + inv.e.abs() + inv.b.abs() + inv.d.abs());
    let axis = (inv.b.abs() < tol && inv.d.abs() < tol) || (inv.a.abs() < tol && inv.e.abs() < tol);
    let (hx, hy) = (eu.0.abs() + ev.0.abs(), eu.1.abs() + ev.1.abs());
    let (rf0, rf1) = (r0 as f64, r1 as f64);
    for y in iy0..iy1 {
        for x in ix0..ix1 {
            let i = y * f.w + x;
            for (pl, plane) in f.planes.iter().enumerate() {
                let v = plane[i];
                if !v.is_finite() {
                    continue;
                }
                let c = match f.bayer {
                    Some(b) => b.color(x, y) as usize,
                    None => pl,
                };
                let (rx, ry) = inv.apply(x as f64, y as f64);
                let (uc, vc) = ((rx + 0.5) * scale, (ry + 0.5) * scale);
                if vc + hy <= rf0 || vc - hy >= rf1 {
                    continue;
                }
                let (u0, u1) = ((uc - hx).max(0.0), (uc + hx).min(ow as f64));
                let (v0, v1) = ((vc - hy).max(rf0), (vc + hy).min(rf1).min(oh as f64));
                if u0 >= u1 || v0 >= v1 {
                    continue;
                }
                let (dst, wdst) = (&mut data[c], &mut wsum[c]);
                if axis {
                    for vv in v0.floor() as usize..v1.ceil() as usize {
                        let oy = (vv as f64 + 1.0).min(vc + hy) - (vv as f64).max(vc - hy);
                        if oy <= 0.0 {
                            continue;
                        }
                        let row = (vv - r0) * ow;
                        for uu in u0.floor() as usize..u1.ceil() as usize {
                            let ox = (uu as f64 + 1.0).min(uc + hx) - (uu as f64).max(uc - hx);
                            if ox <= 0.0 {
                                continue;
                            }
                            let a = (ox * oy) as f32 * f.weight;
                            dst[row + uu] += a * v;
                            wdst[row + uu] += a;
                        }
                    }
                } else {
                    let poly = [
                        (uc - eu.0 - ev.0, vc - eu.1 - ev.1),
                        (uc + eu.0 - ev.0, vc + eu.1 - ev.1),
                        (uc + eu.0 + ev.0, vc + eu.1 + ev.1),
                        (uc - eu.0 + ev.0, vc - eu.1 + ev.1),
                    ];
                    for vv in v0.floor() as usize..v1.ceil() as usize {
                        let row = (vv - r0) * ow;
                        for uu in u0.floor() as usize..u1.ceil() as usize {
                            let a = clip_area(&poly, uu as f64, vv as f64);
                            if a <= 0.0 {
                                continue;
                            }
                            let a = a as f32 * f.weight;
                            dst[row + uu] += a * v;
                            wdst[row + uu] += a;
                        }
                    }
                }
            }
        }
    }
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4)
}

/// Een voorbereid frame: vlakken (afgewezen = NaN), breedte, hoogte, het patroon (mozaïek)
/// en het aantal (afgewezen, bekeken).
type Prepared = (Vec<Vec<f32>>, usize, usize, Option<Bayer>, (u64, u64));

/// Lees een frame, normaliseer het en wijs af tegen de gewone stapel ("blot").
fn prepare_frame(
    f: &DrizzleFrame,
    first: &Image,
    o: &DrizzleOptions,
) -> Result<Prepared, FitsError> {
    let (img, hdr) = fits::read(&f.path)?;
    let (w, h) = (img.width, img.height);
    let bayer = if o.bayer && img.channels == 1 {
        Bayer::from_header(&hdr)
    } else {
        None
    };
    if bayer.is_none() && img.channels != first.channels {
        return Err(FitsError::Invalid(format!(
            "{}: {} kanalen, de stapel heeft er {}",
            f.path.display(),
            img.channels,
            first.channels
        )));
    }
    let inv = f
        .to_frame
        .inverse()
        .ok_or_else(|| FitsError::Invalid("uitlijning niet om te keren".into()))?;
    let (fw, fh) = (first.width, first.height);
    let mut planes = vec![];
    let (mut rejected, mut seen) = (0u64, 0u64);
    for pl in 0..img.channels {
        let p = img.plane(pl);
        let (sig, lvl) = noise_and_level(p, w, h, bayer);
        let samplers: Vec<NormSampler> = match bayer {
            Some(_) => (0..3)
                .map(|c| NormSampler::new(&f.norm, c, &inv, w, h))
                .collect(),
            None => vec![NormSampler::new(&f.norm, pl, &inv, w, h)],
        };
        // genormaliseerde waarde en z = |v − blot| / drempel (als u8: z·64)
        // Ruis uit het verschil met de gewone stapel (MAD), zodat ook gecorreleerde ruis (na
        // het debayeren is de fijnste schaal te rustig) goed meetelt; nooit lager dan de
        // schatting van de fijnste schaal.
        let sig = if o.kappa > 0.0 {
            let mut d: [Vec<f32>; 3] = [vec![], vec![], vec![]];
            let fp_of = |c: usize| first.plane(c);
            for y in (2..h.saturating_sub(2)).step_by(3) {
                for x in (2..w.saturating_sub(2)).step_by(3) {
                    let raw = p[y * w + x];
                    if !raw.is_finite() {
                        continue;
                    }
                    let (c, smp) = match bayer {
                        Some(b) => {
                            let c = b.color(x, y) as usize;
                            (c, &samplers[c])
                        }
                        None => (pl, &samplers[0]),
                    };
                    let (rx, ry) = inv.apply(x as f64, y as f64);
                    if rx < 2.0 || ry < 2.0 || rx > fw as f64 - 3.0 || ry > fh as f64 - 3.0 {
                        continue;
                    }
                    let (a, b) = smp.at(x, y);
                    if a.abs() < 1e-6 {
                        continue;
                    }
                    let blot = sample(fp_of(c), fw, 0, fh, rx as f32, ry as f32);
                    let cls = if bayer.is_some() { c } else { 0 };
                    let level = (blot - b) / a;
                    let ratio = if lvl[cls] > 1e-6 {
                        (level / lvl[cls]).max(1.0)
                    } else {
                        1.0
                    };
                    d[cls].push((a * raw + b - blot) / (a.abs() * ratio.sqrt()));
                }
            }
            let mut out = sig;
            for (cls, v) in d.iter_mut().enumerate() {
                if v.len() >= 1000 {
                    let m = v.len() / 2;
                    v.select_nth_unstable_by(m, f32::total_cmp);
                    let med = v[m];
                    let mut dev: Vec<f32> = v.iter().map(|x| (x - med).abs()).collect();
                    dev.select_nth_unstable_by(m, f32::total_cmp);
                    out[cls] = out[cls].max(1.4826 * dev[m]);
                }
            }
            out
        } else {
            sig
        };
        let mut vals = vec![f32::NAN; w * h];
        let mut z = vec![0u8; w * h];
        let rows = h.div_ceil(threads()).max(1);
        std::thread::scope(|sc| {
            for (k, (vpart, zpart)) in vals
                .chunks_mut(rows * w)
                .zip(z.chunks_mut(rows * w))
                .enumerate()
            {
                let samplers = &samplers;
                sc.spawn(move || {
                    for (j, (vrow, zrow)) in
                        vpart.chunks_mut(w).zip(zpart.chunks_mut(w)).enumerate()
                    {
                        let y = k * rows + j;
                        for x in 0..w {
                            let raw = p[y * w + x];
                            if !raw.is_finite() {
                                continue;
                            }
                            let (c, s) = match bayer {
                                Some(b) => {
                                    let c = b.color(x, y) as usize;
                                    (c, &samplers[c])
                                }
                                None => (pl, &samplers[0]),
                            };
                            let (a, b) = s.at(x, y);
                            let v = a * raw + b;
                            vrow[x] = v;
                            if o.kappa <= 0.0 {
                                continue;
                            }
                            let (rx, ry) = inv.apply(x as f64, y as f64);
                            if rx < -0.5
                                || ry < -0.5
                                || rx > fw as f64 - 0.5
                                || ry > fh as f64 - 0.5
                            {
                                continue;
                            }
                            let fp = first.plane(c);
                            let blot = sample(fp, fw, 0, fh, rx as f32, ry as f32);
                            let (xr, yr) = (
                                (rx.round() as usize).min(fw - 1),
                                (ry.round() as usize).min(fh - 1),
                            );
                            let centre = fp[yr * fw + xr];
                            let mut deriv = 0f32;
                            for (dx, dy) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                                let (xx, yy) = (xr as isize + dx, yr as isize + dy);
                                if xx >= 0 && yy >= 0 && (xx as usize) < fw && (yy as usize) < fh {
                                    deriv = deriv
                                        .max((centre - fp[yy as usize * fw + xx as usize]).abs());
                                }
                            }
                            let cls = if bayer.is_some() { c } else { 0 };
                            let level = if a.abs() > 1e-6 { (blot - b) / a } else { blot };
                            let ratio = if lvl[cls] > 1e-6 {
                                (level / lvl[cls]).max(1.0)
                            } else {
                                1.0
                            };
                            let sigma = a.abs() * sig[cls] * ratio.sqrt();
                            let thr = o.kappa * sigma + o.deriv_scale * deriv;
                            if thr > 0.0 {
                                zrow[x] = ((v - blot).abs() / thr * 64.0).min(255.0) as u8;
                            }
                        }
                    }
                });
            }
        });
        if o.kappa > 0.0 {
            // afwijzen: z > 1, of z > 0,6 naast een pixel met z > 1
            let mut drop = vec![false; w * h];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    let zi = z[i];
                    if zi > 64 {
                        drop[i] = true;
                    } else if zi > 38 {
                        let near = (x > 0 && z[i - 1] > 64)
                            || (x + 1 < w && z[i + 1] > 64)
                            || (y > 0 && z[i - w] > 64)
                            || (y + 1 < h && z[i + w] > 64);
                        drop[i] = near;
                    }
                }
            }
            for (v, d) in vals.iter_mut().zip(&drop) {
                if v.is_finite() {
                    seen += 1;
                    if *d {
                        *v = f32::NAN;
                        rejected += 1;
                    }
                }
            }
        } else {
            seen += vals.iter().filter(|v| v.is_finite()).count() as u64;
        }
        planes.push(vals);
    }
    Ok((planes, w, h, bayer, (rejected, seen)))
}

/// Drizzle de frames op het referentierooster van `first` (de gewone stapel, voor het
/// afwijzen en voor gaten), met schaal en druppelgrootte uit `o`.
pub fn drizzle(
    frames: &[DrizzleFrame],
    first: &Image,
    o: &DrizzleOptions,
    cancel: &Option<Arc<AtomicBool>>,
    mut progress: impl FnMut(&str),
) -> Result<DrizzleResult, FitsError> {
    if frames.is_empty() {
        return Err(FitsError::Invalid("geen frames voor drizzle".into()));
    }
    let scale = o.scale.clamp(1, 3);
    let pixfrac = o.pixfrac.clamp(0.1, 1.0) as f64;
    let (rw, rh, oc) = (first.width, first.height, first.channels);
    let in_ch = if o.bayer { 1 } else { oc };
    let memory = memory_estimate((rw, rh, oc), in_ch, scale);
    if memory > MEMORY_LIMIT {
        return Err(FitsError::Invalid(format!(
            "drizzle {scale}× van {rw}×{rh} met {oc} kanalen vraagt ≈ {:.1} GB; dat is meer dan 4 GB (kies een kleinere schaal)",
            memory as f64 / (1u64 << 30) as f64
        )));
    }
    let s = scale as usize;
    let (ow, oh) = (rw * s, rh * s);
    let n_out = ow * oh;
    let mut data = vec![0f32; n_out * oc];
    let mut wsum = vec![0f32; n_out * oc];
    let (mut rejected, mut seen) = (0u64, 0u64);
    let mut bayer_seen = false;
    for (k, f) in frames.iter().enumerate() {
        check_cancel(cancel)?;
        let (planes, w, h, bayer, (rj, sn)) = prepare_frame(f, first, o)?;
        bayer_seen |= bayer.is_some();
        rejected += rj;
        seen += sn;
        let fd = FrameData {
            planes: &planes,
            w,
            h,
            bayer,
            inv: f.to_frame.inverse().unwrap_or(Affine::IDENTITY),
            to_frame: f.to_frame,
            weight: f.weight.max(0.0),
        };
        // banden uitvoerrijen over de kernen
        let nb = (threads() * 2).min(oh).max(1);
        let band = oh.div_ceil(nb);
        let mut dparts: Vec<Vec<&mut [f32]>> = (0..nb).map(|_| vec![]).collect();
        let mut wparts: Vec<Vec<&mut [f32]>> = (0..nb).map(|_| vec![]).collect();
        for plane in data.chunks_mut(n_out) {
            for (b, part) in plane.chunks_mut(band * ow).enumerate() {
                dparts[b].push(part);
            }
        }
        for plane in wsum.chunks_mut(n_out) {
            for (b, part) in plane.chunks_mut(band * ow).enumerate() {
                wparts[b].push(part);
            }
        }
        std::thread::scope(|sc| {
            for (b, (mut dp, mut wp)) in dparts.into_iter().zip(wparts).enumerate() {
                let fd = &fd;
                sc.spawn(move || {
                    let r0 = b * band;
                    let r1 = ((b + 1) * band).min(oh);
                    drop_band(
                        fd,
                        (ow, oh),
                        scale as f64,
                        pixfrac,
                        (r0, r1),
                        &mut dp,
                        &mut wp,
                    );
                });
            }
        });
        progress(&format!("drizzle {}/{}", k + 1, frames.len()));
    }
    // binnengebied: wat alle frames dekken (verschuiving + 2 px van de rand af)
    let dither = dither_stats(
        &frames.iter().map(|f| f.to_frame).collect::<Vec<_>>(),
        (rw, rh),
    );
    let margin = frames
        .iter()
        .map(|f| {
            let (x, y) = f.to_frame.apply(rw as f64 / 2.0, rh as f64 / 2.0);
            let (dx, dy) = (x - rw as f64 / 2.0, y - rh as f64 / 2.0);
            // ook de draaiing tot in de hoeken
            let rot = f.to_frame.b.abs().max(f.to_frame.d.abs()) * (rw.max(rh) as f64);
            dx.abs().max(dy.abs()) + rot
        })
        .fold(0.0, f64::max)
        + 2.0;
    let m_out = ((margin * s as f64).ceil() as usize)
        .min(ow / 2)
        .min(oh / 2);
    let interior =
        |u: usize, v: usize| u >= m_out && v >= m_out && u + m_out < ow && v + m_out < oh;
    // normaliseren, gaten vullen
    let wmean = frames.iter().map(|f| f.weight.max(0.0)).sum::<f32>() / frames.len() as f32;
    let pf2 = (pixfrac * pixfrac) as f32;
    let frac = |c: usize| {
        if bayer_seen {
            if c == 1 {
                0.5
            } else {
                0.25
            }
        } else {
            1.0
        }
    };
    let (mut holes, mut holes_in, mut n_in) = (0usize, 0usize, 0usize);
    for c in 0..oc {
        let fp = first.plane(c);
        let (dp, wp) = (
            &mut data[c * n_out..(c + 1) * n_out],
            &mut wsum[c * n_out..(c + 1) * n_out],
        );
        let tiny = 1e-6 * wmean.max(1e-12);
        for v in 0..oh {
            for u in 0..ow {
                let i = v * ow + u;
                let inside = interior(u, v);
                if inside && c == 0 {
                    n_in += 1;
                }
                if wp[i] > tiny {
                    dp[i] /= wp[i];
                } else {
                    let (x, y) = (
                        (u as f32 + 0.5) / s as f32 - 0.5,
                        (v as f32 + 0.5) / s as f32 - 0.5,
                    );
                    dp[i] = sample(fp, rw, 0, rh, x, y);
                    wp[i] = 0.0;
                    holes += 1;
                    if inside {
                        holes_in += 1;
                    }
                }
            }
        }
        // dekking ≈ aantal frames
        let norm = 1.0 / (wmean.max(1e-12) * pf2 * frac(c));
        wp.iter_mut().for_each(|x| *x *= norm);
    }
    // dekkingskaart: minimum over de kleuren, in het eerste vlak van wsum
    for c in 1..oc {
        let (a, b) = wsum.split_at_mut(c * n_out);
        for (x, y) in a[..n_out].iter_mut().zip(&b[..n_out]) {
            *x = x.min(*y);
        }
    }
    wsum.truncate(n_out);
    wsum.shrink_to_fit();
    let mut inner: Vec<f32> = (0..n_out)
        .filter(|&i| interior(i % ow, i / ow))
        .step_by(((n_in / 1_000_000).max(1)) | 1)
        .map(|i| wsum[i])
        .collect();
    let (cmin, cmed) = if inner.is_empty() {
        (0.0, 0.0)
    } else {
        let min = inner.iter().copied().fold(f32::INFINITY, f32::min);
        let m = inner.len() / 2;
        inner.select_nth_unstable_by(m, f32::total_cmp);
        (min, inner[m])
    };
    let hole_fraction = holes_in as f64 / (n_in * oc).max(1) as f64;
    let mut warnings = vec![];
    if o.bayer && !bayer_seen {
        warnings.push(
            tr!("De frames zijn geen Bayer-mozaïek; gewone drizzle uit de gedebayerde frames gedaan.")
                .to_string(),
        );
    }
    // gaten langs de rand (buiten het deel dat alle frames dekken) horen bij het ditheren
    let _ = holes;
    let holes = holes_in;
    if holes > 0 {
        warnings.push(tr!(
            "{a} uitvoerpixels zonder bijdrage ({b}% van het gedekte deel); gevuld uit de gewone stapel. Meer subs of meer dithering nodig.",
            a = holes,
            b = format!("{:.2}", 100.0 * hole_fraction)
        ));
    }
    if dither.spread < 1.0 && frames.len() > 1 {
        warnings.push(tr!(
            "Bijna geen dithering gemeten (spreiding {a} px): drizzle geeft dan gaten en ruispatronen.",
            a = format!("{:.1}", dither.spread)
        ));
    } else if cmin < 1.0 && n_in > 0 {
        warnings.push(tr!(
            "Lage dekking op sommige plekken (minimum {a}); het beeld kan daar vlekkerig zijn.",
            a = format!("{cmin:.2}")
        ));
    }
    Ok(DrizzleResult {
        image: Image {
            width: ow,
            height: oh,
            channels: oc,
            data,
        },
        coverage: Image {
            width: ow,
            height: oh,
            channels: 1,
            data: wsum,
        },
        report: DrizzleReport {
            scale,
            pixfrac: pixfrac as f32,
            bayer: bayer_seen,
            frames: frames.len(),
            coverage_min: cmin,
            coverage_median: cmed,
            holes,
            hole_fraction,
            rejected: rejected as f64 / seen.max(1) as f64,
            dither,
            memory,
            warnings,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrate::Rejection;
    use crate::stack::{integrate_aligned, AlignedFrame};
    use crate::stars::tests::gauss;

    fn shift(dx: f64, dy: f64) -> Affine {
        Affine {
            c: dx,
            f: dy,
            ..Affine::IDENTITY
        }
    }

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 1_000_000) as f64 / 1e6
        }
    }

    /// Pixelgeïntegreerd beeld (5×5 deelmonsters per pixel) van `scene(x, y, kanaal)` in
    /// referentiecoördinaten, gezien door een frame dat `d` verschoven is.
    fn render(
        (w, h, ch): (usize, usize, usize),
        d: (f64, f64),
        scene: &dyn Fn(f64, f64, usize) -> f32,
    ) -> Image {
        Image::from_fn(w, h, ch, |x, y, c| {
            let mut s = 0f32;
            for j in 0..5 {
                for i in 0..5 {
                    let (u, v) = ((i as f64 - 2.0) / 5.0, (j as f64 - 2.0) / 5.0);
                    s += scene(x as f64 + u - d.0, y as f64 + v - d.1, c);
                }
            }
            s / 25.0
        })
    }

    /// Gewone stapel (bicubisch, Winsorized) als eerste ronde.
    fn first_pass(paths: &[PathBuf], shifts: &[(f64, f64)], size: (usize, usize, usize)) -> Image {
        let frames: Vec<AlignedFrame> = paths
            .iter()
            .zip(shifts)
            .map(|(p, d)| AlignedFrame {
                path: p.clone(),
                to_frame: shift(d.0, d.1),
                weight: 1.0,
                norm: FrameNorm::Shift(vec![0.0; size.2]),
            })
            .collect();
        integrate_aligned(
            &frames,
            size,
            Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
            &None,
            |_, _| {},
        )
        .unwrap()
        .image
    }

    fn dframes(paths: &[PathBuf], shifts: &[(f64, f64)], ch: usize) -> Vec<DrizzleFrame> {
        paths
            .iter()
            .zip(shifts)
            .map(|(p, d)| DrizzleFrame {
                path: p.clone(),
                to_frame: shift(d.0, d.1),
                weight: 1.0,
                norm: FrameNorm::Shift(vec![0.0; ch]),
            })
            .collect()
    }

    /// FWHM (momenten, achtergrond eraf) rond (x, y) in pixels van `img`.
    fn fwhm_at(img: &Image, x: f64, y: f64, r: f64) -> (f64, f64) {
        let (x0, y0) = (x.round() as isize, y.round() as isize);
        let ri = r.ceil() as isize + 3;
        let mut ring = vec![];
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                if ((dx * dx + dy * dy) as f64).sqrt() > r + 1.0 {
                    ring.push(img.get((x0 + dx) as usize, (y0 + dy) as usize, 0));
                }
            }
        }
        let bg = crate::stats::median(&ring) as f64;
        let (mut s, mut sx, mut sy, mut sxx) = (0f64, 0f64, 0f64, 0f64);
        for dy in -ri..=ri {
            for dx in -ri..=ri {
                let (px, py) = (x0 + dx, y0 + dy);
                let d2 = (px as f64 - x).powi(2) + (py as f64 - y).powi(2);
                if d2 > r * r {
                    continue;
                }
                let v = img.get(px as usize, py as usize, 0) as f64 - bg;
                s += v;
                sx += v * px as f64;
                sy += v * py as f64;
                sxx += v * ((px as f64 - x).powi(2) + (py as f64 - y).powi(2));
            }
        }
        let _ = (sx, sy);
        // σ² = ½·⟨r²⟩ voor een ronde ster
        (2.3548 * (0.5 * sxx / s).sqrt(), s)
    }

    /// Diepste relatieve dip tussen twee pieken langs een rij (0 = niet gescheiden).
    fn dip(row: &[f32]) -> f64 {
        let mut best = 0f64;
        for m in 1..row.len().saturating_sub(1) {
            let l = row[..m].iter().cloned().fold(f32::MIN, f32::max);
            let r = row[m + 1..].iter().cloned().fold(f32::MIN, f32::max);
            let lo = l.min(r);
            if row[m] < lo {
                best = best.max(1.0 - (row[m] / lo) as f64);
            }
        }
        best
    }

    #[test]
    fn two_x_resolves_more_conserves_flux_and_rejects_a_trail() {
        let (w, h, n) = (96usize, 96usize, 24usize);
        let sig = 1.3 / 2.3548; // onderbemonsterd: FWHM 1,3 px
        let mut stars: Vec<(f64, f64)> = (0..16)
            .map(|k| {
                (
                    16.0 + 20.0 * (k % 4) as f64 + 0.3 * k as f64 / 16.0,
                    16.0 + 20.0 * (k / 4) as f64 + 0.17,
                )
            })
            .collect();
        // dubbelsterren, 1,7 px uit elkaar, met het midden op verschillende fasen t.o.v. het rooster
        let sep = 1.7;
        let pairs: Vec<(f64, f64)> = (0..9)
            .map(|k| {
                (
                    26.0 + 20.0 * (k % 3) as f64 + k as f64 / 9.0,
                    26.0 + 20.0 * (k / 3) as f64 + 0.3,
                )
            })
            .collect();
        let singles = stars.len();
        for (mx, my) in &pairs {
            stars.push((mx - sep / 2.0, *my));
            stars.push((mx + sep / 2.0, *my));
        }
        let amp = 0.3f32;
        let scene = |x: f64, y: f64, _c: usize| {
            let mut v = 0.05f32;
            for (sx, sy) in &stars {
                let d2 = (x - sx).powi(2) + (y - sy).powi(2);
                if d2 < 25.0 {
                    v += amp * (-d2 / (2.0 * sig * sig)).exp() as f32;
                }
            }
            v
        };
        let mut rng = Rng(77);
        let mut shifts = vec![(0.0, 0.0)];
        for _ in 1..n {
            shifts.push((4.0 * rng.f() - 2.0, 4.0 * rng.f() - 2.0));
        }
        let dir = tempfile::tempdir().unwrap();
        let mut paths = vec![];
        for (k, d) in shifts.iter().enumerate() {
            let mut img = render((w, h, 1), *d, &scene);
            for (i, v) in img.data.iter_mut().enumerate() {
                *v += 0.002 * gauss(i, 500 + k as u64);
            }
            if k == 5 {
                // satellietspoor (in framecoördinaten)
                for x in 0..w {
                    let y = 7.0 + 0.4 * x as f32;
                    for yy in (y as usize).saturating_sub(2)..(y as usize + 3).min(h) {
                        img.data[yy * w + x] += 0.1 * (-(yy as f32 - y).powi(2) / 1.5).exp();
                    }
                }
            }
            let p = dir.path().join(format!("f{k}.fits"));
            fits::write(&p, &img, None).unwrap();
            paths.push(p);
        }
        let first = first_pass(&paths, &shifts, (w, h, 1));
        let pf = 0.6;
        let o = DrizzleOptions {
            scale: 2,
            pixfrac: pf,
            ..Default::default()
        };
        let r = drizzle(&dframes(&paths, &shifts, 1), &first, &o, &None, |_| {}).unwrap();
        assert_eq!((r.image.width, r.image.height), (2 * w, 2 * h));
        assert_eq!(r.report.holes, 0, "{:?}", r.report);
        assert!(r.report.rejected > 0.0);
        // flux: gemiddeld over de enkele sterren binnen 1 %
        let flux_true = amp as f64 * 2.0 * std::f64::consts::PI * sig * sig;
        let (mut fs, mut fd, mut f1s, mut f2s) = (vec![], vec![], 0f64, 0f64);
        for (sx, sy) in &stars[..singles] {
            let (f1, s1) = fwhm_at(&first, *sx, *sy, 4.0);
            let (f2, s2) = fwhm_at(
                &r.image,
                (sx + 0.5) * 2.0 - 0.5,
                (sy + 0.5) * 2.0 - 0.5,
                8.0,
            );
            fs.push(f1);
            fd.push(f2 / 2.0);
            f1s += s1 / singles as f64;
            f2s += s2 / 4.0 / singles as f64;
        }
        eprintln!("flux gewoon {f1s:.4}, drizzle {f2s:.4}, waar {flux_true:.4}");
        assert!(
            (f2s - flux_true).abs() < 0.01 * flux_true,
            "flux 2× {f2s} / {flux_true}"
        );
        assert!((f2s - f1s).abs() < 0.01 * f1s, "flux 2× {f2s} / 1× {f1s}");
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let (ms, md) = (med(&mut fs), med(&mut fd));
        // tweede-moment-FWHM: ster ⊗ pixel (1/12) ⊗ druppel (pf²/12) ⊗ uitvoerpixel (¼/12)
        let s2 = sig * sig;
        let theo_s = 2.3548 * (s2 + 1.0 / 12.0).sqrt();
        let theo_d = 2.3548 * (s2 + (1.0 + (pf * pf) as f64 + 0.25) / 12.0).sqrt();
        // scheiding van de dubbelsterren
        let (mut res_s, mut res_d, mut min_d) = (0, 0, 1f64);
        for (mx, my) in &pairs {
            let y1 = my.round() as usize;
            let x0 = (mx - 3.0).floor() as usize;
            let row1: Vec<f32> = (x0..x0 + 7).map(|x| first.get(x, y1, 0)).collect();
            let y2 = ((my + 0.5) * 2.0 - 0.5).round() as usize;
            let u0 = ((mx - 3.0 + 0.5) * 2.0) as usize;
            let row2: Vec<f32> = (u0..u0 + 13).map(|u| r.image.get(u, y2, 0)).collect();
            let (ds, dd) = (dip(&row1), dip(&row2));
            res_s += usize::from(ds >= 0.05);
            res_d += usize::from(dd >= 0.05);
            min_d = min_d.min(dd);
        }
        eprintln!(
            "FWHM (2e moment) gewoon {ms:.3} px (theorie {theo_s:.3}), drizzle {md:.3} px (theorie {theo_d:.3}); \
             dubbelsterren gescheiden: gewoon {res_s}/9, drizzle {res_d}/9 (kleinste dip {:.1} %); afgewezen {:.3}%",
            100.0 * min_d,
            100.0 * r.report.rejected
        );
        assert!((ms / theo_s - 1.0).abs() < 0.04, "gewoon {ms} / {theo_s}");
        assert!((md / theo_d - 1.0).abs() < 0.04, "drizzle {md} / {theo_d}");
        assert_eq!(res_d, 9, "drizzle scheidt niet alle paren");
        assert!(res_s <= 6, "gewoon scheidt {res_s}/9");
        // spoor weg: langs het spoor (in het referentierooster van frame 5) geen restant
        let (dx, dy) = shifts[5];
        let mut worst = 0f32;
        for x in 4..w - 4 {
            let (fx, fy) = (x as f64, 7.0 + 0.4 * x as f64);
            let (rx, ry) = (fx - dx, fy - dy);
            if ry < 4.0
                || ry > h as f64 - 5.0
                || stars
                    .iter()
                    .any(|s| (s.0 - rx).powi(2) + (s.1 - ry).powi(2) < 25.0)
            {
                continue;
            }
            let (u, v) = (((rx + 0.5) * 2.0) as usize, ((ry + 0.5) * 2.0) as usize);
            worst = worst.max((r.image.get(u, v, 0) - 0.05).abs());
        }
        assert!(worst < 0.004, "spoorrest {worst}");
    }

    #[test]
    fn uniform_sky_stays_uniform() {
        let (w, h, n) = (64usize, 64usize, 16usize);
        let mut rng = Rng(3);
        let mut shifts = vec![(0.0, 0.0)];
        for _ in 1..n {
            shifts.push((6.0 * rng.f() - 3.0, 6.0 * rng.f() - 3.0));
        }
        let dir = tempfile::tempdir().unwrap();
        let write = |noise: f32, tag: &str| {
            let mut paths = vec![];
            for k in 0..n {
                let img = Image::from_fn(w, h, 1, |x, y, _| {
                    0.1 + noise * gauss(y * w + x, 40 + k as u64)
                });
                let p = dir.path().join(format!("{tag}{k}.fits"));
                fits::write(&p, &img, None).unwrap();
                paths.push(p);
            }
            paths
        };
        let o = DrizzleOptions {
            scale: 2,
            pixfrac: 0.7,
            ..Default::default()
        };
        // zonder ruis: overal precies de hemelwaarde (gewicht-genormaliseerd)
        let clean = write(0.0, "c");
        let first = first_pass(&clean, &shifts, (w, h, 1));
        let r = drizzle(&dframes(&clean, &shifts, 1), &first, &o, &None, |_| {}).unwrap();
        let worst = r
            .image
            .data
            .iter()
            .map(|v| (v - 0.1).abs())
            .fold(0f32, f32::max);
        assert!(worst < 1e-5, "{worst}");
        // met ruis: geen moiré. Gemiddelden van blokken van 8×8 uitvoerpixels (= 4×4 invoer)
        // spreiden niet meer dan 1,5× zo veel als dezelfde blokken van de gewone stapel, en
        // de dekking zakt nergens onder de helft van de mediaan.
        let noisy = write(0.002, "n");
        let first = first_pass(&noisy, &shifts, (w, h, 1));
        let r = drizzle(&dframes(&noisy, &shifts, 1), &first, &o, &None, |_| {}).unwrap();
        let block_sd = |img: &Image, b: usize, m: usize| {
            let mut v = vec![];
            for by in (m..img.height - m - b).step_by(b) {
                for bx in (m..img.width - m - b).step_by(b) {
                    let mut s = 0f32;
                    for y in by..by + b {
                        for x in bx..bx + b {
                            s += img.get(x, y, 0);
                        }
                    }
                    v.push(s / (b * b) as f32);
                }
            }
            let mean = v.iter().sum::<f32>() / v.len() as f32;
            (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
        };
        let (sd_d, sd_s) = (block_sd(&r.image, 8, 10), block_sd(&first, 4, 5));
        eprintln!(
            "vlakke hemel: blokspreiding drizzle {sd_d:.6}, gewoon {sd_s:.6}; dekking min {:.2} mediaan {:.2}",
            r.report.coverage_min, r.report.coverage_median
        );
        assert!(sd_d < 1.5 * sd_s, "drizzle {sd_d}, gewoon {sd_s}");
        assert!(
            r.report.coverage_min > 0.5 * r.report.coverage_median,
            "{:?}",
            r.report
        );
        assert!(
            (r.report.coverage_median - n as f32).abs() < 0.2 * n as f32,
            "{:?}",
            r.report
        );
    }

    /// Kleurscène: gekleurde sterren en fijne kleurstructuur.
    fn colour_scene(x: f64, y: f64, c: usize) -> f32 {
        let base = [0.05f32, 0.06, 0.04][c];
        // fijne strepen alleen in rood en blauw (periode 3,3 px, schuin)
        let stripes = match c {
            0 => 0.02 * (1.0 + ((x + 0.5 * y) * 1.9).sin() as f32),
            2 => 0.02 * (1.0 + ((x - 0.4 * y) * 1.7).cos() as f32),
            _ => 0.0,
        };
        let mut v = base + if y > 40.0 { stripes } else { 0.0 };
        let stars = [
            (12.3, 12.7, [0.5f32, 0.25, 0.08]),
            (30.6, 15.2, [0.1, 0.2, 0.45]),
            (20.1, 30.4, [0.3, 0.3, 0.3]),
            (40.8, 28.9, [0.45, 0.1, 0.35]),
            (48.2, 12.0, [0.08, 0.3, 0.1]),
        ];
        let s2 = 2.0 * (1.6f64 / 2.3548).powi(2);
        for (sx, sy, col) in stars {
            let d2 = (x - sx).powi(2) + (y - sy).powi(2);
            if d2 < 30.0 {
                v += col[c] * (-d2 / s2).exp() as f32;
            }
        }
        v
    }

    #[test]
    fn bayer_drizzle_has_less_colour_error_than_debayer_then_stack() {
        let (w, h, n) = (64usize, 64usize, 20usize);
        let b = Bayer::parse("RGGB").unwrap();
        let mut hdr = fits::Header::default();
        hdr.set("BAYERPAT", "RGGB");
        let mut rng = Rng(19);
        let mut shifts = vec![(0.0, 0.0)];
        for _ in 1..n {
            shifts.push((6.0 * rng.f() - 3.0, 6.0 * rng.f() - 3.0));
        }
        let dir = tempfile::tempdir().unwrap();
        let (mut cfa_paths, mut rgb_paths) = (vec![], vec![]);
        for (k, d) in shifts.iter().enumerate() {
            let rgb = render((w, h, 3), *d, &colour_scene);
            let cfa: Vec<f32> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    rgb.get(x, y, b.color(x, y) as usize) + 0.001 * gauss(i, 900 + k as u64)
                })
                .collect();
            let mono = Image {
                width: w,
                height: h,
                channels: 1,
                data: cfa.clone(),
            };
            let p = dir.path().join(format!("cfa{k}.fits"));
            fits::write(&p, &mono, Some(&hdr)).unwrap();
            cfa_paths.push(p);
            let deb = crate::debayer::debayer(&cfa, w, h, b, crate::debayer::Method::Mhc);
            let p = dir.path().join(format!("rgb{k}.fits"));
            fits::write(&p, &deb, None).unwrap();
            rgb_paths.push(p);
        }
        let truth = render((w, h, 3), (0.0, 0.0), &colour_scene);
        let first = first_pass(&rgb_paths, &shifts, (w, h, 3));
        let o = DrizzleOptions::bayer_1x();
        let r = drizzle(&dframes(&cfa_paths, &shifts, 3), &first, &o, &None, |_| {}).unwrap();
        assert!(r.report.bayer);
        assert_eq!(r.report.holes, 0, "{:?}", r.report);
        // kleurfout: RMS van (R−G) en (B−G) tegenover de waarheid, binnen de rand
        let chroma = |img: &Image| {
            let mut s = 0f64;
            let mut m = 0;
            for y in 6..h - 6 {
                for x in 6..w - 6 {
                    let g = |im: &Image, c| im.get(x, y, c) as f64;
                    let e1 = (g(img, 0) - g(img, 1)) - (g(&truth, 0) - g(&truth, 1));
                    let e2 = (g(img, 2) - g(img, 1)) - (g(&truth, 2) - g(&truth, 1));
                    s += e1 * e1 + e2 * e2;
                    m += 2;
                }
            }
            (s / m as f64).sqrt()
        };
        let (cd, cs) = (chroma(&r.image), chroma(&first));
        eprintln!("Bayer-drizzle: kleurfout {cd:.5} tegen {cs:.5} na debayeren en stapelen");
        assert!(cd < 0.7 * cs, "kleurfout drizzle {cd}, debayer+stapel {cs}");
    }

    #[test]
    fn without_dither_holes_are_found_and_reported() {
        let (w, h, n) = (32usize, 32usize, 6usize);
        let mut hdr = fits::Header::default();
        hdr.set("BAYERPAT", "RGGB");
        let dir = tempfile::tempdir().unwrap();
        let shifts = vec![(0.0, 0.0); n];
        let (mut cfa, mut rgb) = (vec![], vec![]);
        for k in 0..n {
            let img = Image::from_fn(w, h, 1, |x, y, _| 0.1 + 0.001 * gauss(y * w + x, k as u64));
            let p = dir.path().join(format!("c{k}.fits"));
            fits::write(&p, &img, Some(&hdr)).unwrap();
            cfa.push(p);
            let deb = Image::from_fn(w, h, 3, |x, y, _| img.get(x, y, 0));
            let p = dir.path().join(format!("r{k}.fits"));
            fits::write(&p, &deb, None).unwrap();
            rgb.push(p);
        }
        let first = first_pass(&rgb, &shifts, (w, h, 3));
        let r = drizzle(
            &dframes(&cfa, &shifts, 3),
            &first,
            &DrizzleOptions::bayer_1x(),
            &None,
            |_| {},
        )
        .unwrap();
        // R en B: driekwart leeg, G: de helft
        assert!(r.report.hole_fraction > 0.5, "{:?}", r.report);
        assert!(r.report.warnings.len() >= 2, "{:?}", r.report.warnings);
        assert!(
            r.image.data.iter().all(|v| (v - 0.1).abs() < 0.01),
            "gaten gevuld"
        );
        let st = dither_stats(&vec![Affine::IDENTITY; 10], (w, h));
        let (v, _) = advice(30, Some(&st), None, &DrizzleOptions::bayer_1x());
        assert_eq!(v, Verdict::Bad);
        let (v, _) = advice(8, None, None, &DrizzleOptions::default());
        assert_eq!(v, Verdict::Bad);
    }

    #[test]
    fn rotated_drops_and_memory_limit() {
        // een druppel onder 30° draait: de overlap telt op tot de oppervlakte
        let poly: Vec<(f64, f64)> = (0..4)
            .map(|k| {
                let a = std::f64::consts::FRAC_PI_6 + k as f64 * std::f64::consts::FRAC_PI_2;
                (5.0 + 0.7 * a.cos(), 5.0 + 0.7 * a.sin())
            })
            .collect();
        let mut tot = 0.0;
        for v in 3..8 {
            for u in 3..8 {
                tot += clip_area(&poly, u as f64, v as f64);
            }
        }
        assert!((tot - 0.98).abs() < 1e-9, "{tot}");
        // 20 MP, RGB: 2× past, 3× niet
        let size = (5472, 3648, 3);
        assert!(memory_estimate(size, 3, 2) < MEMORY_LIMIT);
        assert!(memory_estimate(size, 1, 2) < MEMORY_LIMIT);
        assert!(memory_estimate(size, 3, 3) > MEMORY_LIMIT);
        let st = dither_stats(
            &[
                shift(0.0, 0.0),
                shift(1.3, -0.4),
                shift(-2.6, 2.2),
                shift(0.5, 1.75),
            ],
            (100, 100),
        );
        assert_eq!(st.frames, 4);
        assert!(st.spread > 1.0 && st.phase_cover > 0.2);
    }
}
