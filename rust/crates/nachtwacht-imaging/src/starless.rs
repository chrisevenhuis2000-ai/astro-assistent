//! Sterren verwijderen en terugzetten: splits een beeld in een sterloos beeld (nevel,
//! sterrenstelsel, achtergrond) en een sterrenbeeld, zodat de nevel apart bewerkt kan worden
//! en de sterren daarna terugkomen ([`recombine`]). Klassieke aanpak, zonder neuraal netwerk.
//!
//! Bronnen en werkwijze:
//! 1. **Detectiebeeld**: de helderheid (gemiddelde van de kanalen); bij lineaire data een
//!    tijdelijk automatisch gestrekte kopie ([`crate::stretch::auto_stf`]). Het masker komt
//!    uit dit beeld; het scheiden en opvullen gebeurt op de oorspronkelijke (lineaire) data.
//! 2. **Sterren vinden** met [`crate::stars::detect`] (DAOPHOT/SExtractor-aanpak: P. B.
//!    Stetson, PASP 99, 1987; E. Bertin & S. Arnouts, A&AS 117, 1996). Eigen keuze: in vakken
//!    van 512 px met 48 px overlap, parallel, zonder bovengrens op het aantal (een echt veld
//!    heeft er duizenden). Per vak krijgt een hoekpixel buiten het zoekgebied een kunstmatig
//!    hoge waarde, zodat `detect` niet de helderste ster van elk vak als "verzadigd" weggooit.
//! 3. **Verzadigde sterren**: samenhangende gebieden ≥ 98 % van het maximum. Eigen criterium:
//!    een vlakke top met steile flank (r_top ≥ 2 px en straal op halve hoogte
//!    r½ ≤ 1,5·r_top + mediaan-FWHM) is een ster; anders wordt de onderliggende FWHM geschat
//!    als 2·√(r½² − r_top²) (exact voor een afgekapte Gauss) en geldt de FWHM-grens hieronder.
//! 4. **Voetafdruk per ster**: het gladgestreken profiel (Gauss, σ = 1 px) wordt in 16
//!    richtingen naar buiten gevolgd tot het minder dan 2σ boven de lokale achtergrond ligt,
//!    weer gaat stijgen (buurster, nevel) of vlak wordt (ster op een rug). De lokale
//!    achtergrond is een vlak, robuust gefit op een ring rond de ster (twee keer: daarna op
//!    de gevonden straal), zodat een helling in de nevel niet meetelt. Geen richting mag
//!    verder komen dan het robuuste profiel (70e percentiel over de richtingen) + 1 px, zodat
//!    een filament door de ster de voetafdruk niet uitrekt. Zo groeit de voetafdruk mee met
//!    de helderheid, krijgen verzadigde sterren en hun halo een grote voetafdruk (tot
//!    `max_star_size`) en volgen licht langgerekte sterren hun vorm. Daarna maal `growth` en
//!    een zachte (cosinus-)rand van `feather` px.
//! 5. **Zwakke sterren** (en samengesmolten paren die `detect` afwijst) via de fijne lagen van
//!    een à-trous-wavelettransformatie met B3-spline (J.-L. Starck & F. Murtagh,
//!    *Astronomical Image and Data Analysis*, 2006): lokale maxima van `F = c₀ − c₂`
//!    (schalen 1–2 px) boven 0,8·`threshold`·σ_F, met een eigen voetafdruk zoals in 4.
//! 6. **Opvullen** per kanaal: harmonische interpolatie (Δu = 0 in het gat, de pixels
//!    eromheen als randvoorwaarde; het diffusie-idee van M. Bertalmío e.a., *Image
//!    Inpainting*, SIGGRAPH 2000, in zijn eenvoudigste, isotrope vorm), opgelost van grof naar
//!    fijn op een piramide die met "pull" (middelen van alleen de bekende pixels) wordt
//!    opgebouwd en met "push" (bilineair vergroten) weer afgedaald, zoals bij S. J. Gortler
//!    e.a., *The Lumigraph*, SIGGRAPH 1996; per niveau 30–40 SOR-stappen. Een lineaire helling
//!    loopt zo exact door het gat, grotere structuur vloeiend. Optioneel ruis erbij met de σ
//!    van het kanaal (uit de fijnste waveletlaag; deterministische generator, splitmix64 +
//!    Box–Muller), zodat gevulde plekken geen gladde vlekken worden.
//! 7. `sterloos = min(beeld, beeld·(1 − m) + vulling·m)` en `sterren = beeld − sterloos`:
//!    sterren zijn nooit negatief en optellen geeft precies het beeld terug.
//!
//! **Wat geen ster is** (blijft staan), eigen criteria:
//! * door `detect`: langgerekt (rondheid < 0,5) of uitgebreid (venster convergeert niet);
//! * FWHM > 2·mediaan-FWHM + 0,5 px (of > `max_star_size`/2), tenzij het licht in de top
//!   fijnschalig is (dan is het een samensmelting van sterren);
//! * verzadigde gebieden breder dan `max_star_size`, of zonder steile flank (zie 3);
//! * zwakke toppen: schaalverhouding `(c₀−c₂)/(c₀−c₄)` rond de top onder 0,75× die van een
//!   Gauss-ster met de mediaan-FWHM (dan zit het licht op grotere schaal: knoop, kern), een
//!   rug (verhouding van de krommingen in de Hessiaan < 0,35: filament), of binnen een
//!   herkend object.
//!
//! **Grenzen** (vergeleken met neurale sterverwijdering, die hier niet bekeken is): de vulling
//! is glad, dus structuur ónder een ster wordt niet "verzonnen" maar overbrugd; een filament
//! dat door een gat loopt wordt daar zwakker. Diffractiespikes en reflecties worden niet
//! herkend. Sterren direct op een filament, en de zwakste sterren (onder ~5σ), blijven soms
//! staan. Een sterk verzadigde kern van een sterrenstelsel met een steile rand, kleiner dan
//! `max_star_size`, kan voor een ster doorgaan. In dichte velden raken de gaten elkaar en
//! wordt een groot deel van het beeld opgevuld. De ruis wordt per kanaal globaal geschat,
//! niet afhankelijk van de helderheid.

use crate::image::Image;
use crate::stars::{self, DetectOptions, Star};
use crate::{stats, stretch};
use std::f32::consts::{PI, TAU};

/// Aantal richtingen waarin het profiel van een ster gevolgd wordt.
const DIRS: usize = 16;
/// Het profiel eindigt waar het minder dan zoveel σ (van het gladgestreken beeld) boven de
/// lokale achtergrond ligt.
const PROFILE_K: f32 = 2.0;
/// B3-spline-kern van de à-trous-transformatie.
const B3: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
/// Vakgrootte en overlap voor de detectie.
const TILE: usize = 512;
const TILE_PAD: usize = 48;
/// Kleinste verhouding van de krommingen (Hessiaan) in de top van een zwakke ster; daaronder
/// is het een rug (filament).
const RIDGE_MIN: f32 = 0.35;
/// Over-relaxatie bij het opvullen.
const OMEGA: f32 = 1.6;

/// Instellingen voor [`separate`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarlessOptions {
    /// Detectiedrempel in σ boven de achtergrond (zoals [`DetectOptions::threshold`]);
    /// lager vindt zwakkere sterren maar ook meer ruis. Zinvol 3..10, standaard 5.
    pub threshold: f32,
    /// Voetafdruk van elke ster maal deze factor (1 = precies tot waar het profiel in de ruis
    /// verdwijnt). Zinvol 1..2, standaard 1,15.
    pub growth: f32,
    /// Breedte van de zachte rand van het masker, in px. Zinvol 0..8, standaard 2.
    pub feather: f32,
    /// Grootste doorsnede (px) van een ster met halo; grotere verzadigde vlekken zijn een
    /// object en blijven staan. Zinvol 16..300, standaard 80.
    pub max_star_size: f32,
    /// Het beeld is lineair: detecteer op een tijdelijk gestrekte kopie.
    pub linear: bool,
    /// Ruis toevoegen in de opgevulde gaten.
    pub noise_fill: bool,
}

impl Default for StarlessOptions {
    fn default() -> Self {
        Self {
            threshold: 5.0,
            growth: 1.15,
            feather: 2.0,
            max_star_size: 80.0,
            linear: false,
            noise_fill: true,
        }
    }
}

/// Hoe sterren en sterloos beeld weer samenkomen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendMode {
    /// `sterloos + hoeveelheid·sterren`: voor lineaire data.
    Add,
    /// `1 − (1 − a)(1 − hoeveelheid·b)`: voor gestrekte data.
    Screen,
}

/// Resultaat van [`separate`].
#[derive(Debug, Clone)]
pub struct Separation {
    pub starless: Image,
    /// `beeld − sterloos` (≥ 0).
    pub stars: Image,
    /// Sterrenmasker 0..1 (`width × height`).
    pub mask: Vec<f32>,
    /// Aantal verwijderde bronnen (sterren, verzadigde sterren en kleine structuren).
    pub count: usize,
}

/// Splits `img` in een sterloos beeld en een sterrenbeeld.
pub fn separate(img: &Image, o: &StarlessOptions) -> Separation {
    let (w, h) = (img.width, img.height);
    let (mask, count) = build_mask(img, o);
    let hole: Vec<bool> = mask.iter().map(|m| *m > 0.0).collect();
    let mut starless = img.clone();
    if hole.iter().any(|b| *b) {
        let sigmas: Vec<f32> = (0..img.channels)
            .map(|c| {
                if o.noise_fill {
                    plane_noise(img.plane(c), w, h)
                } else {
                    0.0
                }
            })
            .collect();
        let fills: Vec<Vec<f32>> = std::thread::scope(|sc| {
            let handles: Vec<_> = (0..img.channels)
                .map(|c| {
                    let hole = &hole;
                    sc.spawn(move || inpaint(img.plane(c), hole, w, h))
                })
                .collect();
            handles
                .into_iter()
                .map(|t| t.join().expect("opvullen"))
                .collect()
        });
        for (c, fill) in fills.iter().enumerate() {
            let sigma = sigmas[c];
            let seed = 0x5eed_0000 + c as u64;
            let dst = starless.plane_mut(c);
            for (i, d) in dst.iter_mut().enumerate() {
                let m = mask[i];
                if m <= 0.0 {
                    continue;
                }
                let src = *d;
                let f = fill[i] + sigma * hash_normal(i as u64, seed);
                let v = src * (1.0 - m) + f * m;
                let s = v.min(src);
                *d = if s < 0.0 { src.min(0.0) } else { s };
            }
        }
    }
    let mut stars = img.clone();
    for (s, v) in stars.data.iter_mut().zip(&starless.data) {
        *s -= v;
    }
    Separation {
        starless,
        stars,
        mask,
        count,
    }
}

/// Zet sterren terug: [`BlendMode::Add`] voor lineaire, [`BlendMode::Screen`] voor gestrekte
/// data. `amount` schaalt de sterren (0 = alleen het sterloze beeld). Uitvoer 0..1.
pub fn recombine(starless: &Image, stars: &Image, amount: f32, mode: BlendMode) -> Image {
    assert_eq!(
        (starless.width, starless.height, starless.channels),
        (stars.width, stars.height, stars.channels),
        "sterloos en sterren moeten even groot zijn"
    );
    let mut out = starless.clone();
    for (o, b) in out.data.iter_mut().zip(&stars.data) {
        let a = *o;
        let v = match mode {
            BlendMode::Add => a + amount * b,
            BlendMode::Screen => {
                let a = a.clamp(0.0, 1.0);
                let b = (amount * b).clamp(0.0, 1.0);
                // = 1 − (1 − a)(1 − b), zo geschreven dat b = 0 precies a geeft
                a + b * (1.0 - a)
            }
        };
        *o = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    }
    out
}

/// Alleen het sterrenmasker (0..1) en het aantal bronnen.
pub fn build_mask(img: &Image, o: &StarlessOptions) -> (Vec<f32>, usize) {
    let (w, h) = (img.width, img.height);
    let mut mask = vec![0f32; w * h];
    if w < 16 || h < 16 {
        return (mask, 0);
    }
    let mut d = stars::luminance(img);
    if o.linear {
        let p = stretch::auto_stf(&d, -2.8, 0.25);
        stretch::apply_stf(&mut d, p);
    }
    let ctx = Ctx::new(d, w, h, o);
    let mut count = 0;
    let mut objects: Vec<(f32, f32, f32)> = vec![];
    let mut feet: Vec<Footprint> = vec![];

    // verzadigde gebieden
    let sat = ctx.saturated();
    for b in &sat {
        match b.kind {
            BlobKind::Star => {
                feet.push(ctx.footprint(b.x, b.y, b.r_top + 1.0, ctx.rmax(), b.r_top))
            }
            BlobKind::Object => objects.push((b.x, b.y, b.r_half.max(b.r_top) * 1.5 + 2.0)),
        }
    }
    // gewone sterren
    for s in &ctx.stars {
        if sat
            .iter()
            .any(|b| dist2(b.x, b.y, s.x, s.y) < (b.r_half.max(b.r_top) + 1.0).powi(2))
        {
            continue;
        }
        if s.fwhm > ctx.obj_fwhm {
            // breed: een object, tenzij het licht in de top fijnschalig is (dan is het een
            // samensmelting van sterren, die de fijne-toppenstap hieronder oppakt)
            let (ix, iy) = (s.x.round() as usize, s.y.round() as usize);
            let mut best = 0f32;
            for y in iy.saturating_sub(3)..=(iy + 3).min(h - 1) {
                for x in ix.saturating_sub(3)..=(ix + 3).min(w - 1) {
                    best = best.max(ctx.fine_ratio(x, y));
                }
            }
            if best < ctx.ratio_min {
                objects.push((s.x, s.y, 1.5 * s.fwhm));
            }
            continue;
        }
        let sd = s.fwhm / 2.3548;
        let s2 = sd * sd;
        // top van het gladgestreken profiel en de straal waar het onder kσ zakt (Gauss)
        let peak_s = s.peak * s2 / (s2 + 1.0);
        let ratio = (peak_s / (PROFILE_K * ctx.sigma_s)).max(1.0);
        let r_an = (2.0 * (s2 + 1.0) * ratio.ln()).sqrt();
        let rcap = (1.5 * r_an + 2.0).clamp(2.0, ctx.rmax());
        feet.push(ctx.footprint(s.x, s.y, r_an + 3.0, rcap, 0.5 * s.fwhm));
    }
    for f in &feet {
        paint(&mut mask, w, h, f, o.growth, o.feather);
        count += 1;
    }
    // zwakke sterren via de fijne waveletlagen
    for f in ctx.fine_peaks(&mask, &objects) {
        paint(&mut mask, w, h, &f, o.growth, o.feather);
        count += 1;
    }
    (mask, count)
}

/// Waar een profiel (waarden boven de achtergrond bij r = 1, 2, …; `None` = buiten het beeld)
/// eindigt: onder kσ, weer stijgend (buurster, nevelstructuur) of vlak (rug, filament).
fn profile_end(t: &[Option<f32>], sig: f32, rmin: f32) -> f32 {
    let mut best = f32::MAX;
    let mut best_r = rmin;
    for (j, v) in t.iter().enumerate() {
        let r = (j + 1) as f32;
        let Some(v) = *v else {
            return r;
        };
        if v < PROFILE_K * sig {
            return r;
        }
        if v < best {
            best = v;
            best_r = r;
        } else if r > rmin && v > best + 3.0 * sig {
            return best_r;
        }
        if r >= rmin && j >= 3 {
            if let Some(p) = t[j - 3] {
                if p - v < 0.25 * sig {
                    return r;
                }
            }
        }
    }
    t.len() as f32
}

fn dist2(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    (ax - bx).powi(2) + (ay - by).powi(2)
}

// ---------------------------------------------------------------------------------------
// hulpfuncties: threads, convolutie, ruis

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4)
        .max(1)
}

/// `f(y, rij)` voor elke rij van `out` (breedte `w`), verdeeld over threads.
fn par_rows<F>(out: &mut [f32], w: usize, f: F)
where
    F: Fn(usize, &mut [f32]) + Sync,
{
    if w == 0 || out.is_empty() {
        return;
    }
    let h = out.len() / w;
    let per = h.div_ceil(threads()).max(1);
    std::thread::scope(|sc| {
        for (k, part) in out.chunks_mut(per * w).enumerate() {
            let f = &f;
            sc.spawn(move || {
                for (j, row) in part.chunks_mut(w).enumerate() {
                    f(k * per + j, row);
                }
            });
        }
    });
}

/// Spiegelen aan de rand (zonder het randpixel te herhalen).
#[inline]
fn mirror(i: isize, n: usize) -> usize {
    let n = n as isize;
    if n <= 1 {
        return 0;
    }
    let period = 2 * (n - 1);
    let mut i = i.rem_euclid(period);
    if i >= n {
        i = period - i;
    }
    i as usize
}

/// Scheidbare convolutie met kern `k` (oneven lengte), spiegelende randen; `step` > 1 geeft
/// de kern "met gaten" van de à-trous-transformatie.
fn convolve(p: &[f32], w: usize, h: usize, k: &[f32], step: usize) -> Vec<f32> {
    let r = (k.len() / 2) as isize;
    let st = step as isize;
    let reach = (r * st) as usize;
    let mut tmp = vec![0f32; w * h];
    par_rows(&mut tmp, w, |y, row| {
        let src = &p[y * w..(y + 1) * w];
        for (x, o) in row.iter_mut().enumerate() {
            let mut s = 0.0;
            if x >= reach && x + reach < w {
                let x0 = x - reach;
                for (j, kv) in k.iter().enumerate() {
                    s += kv * src[x0 + j * step];
                }
            } else {
                for (j, kv) in k.iter().enumerate() {
                    s += kv * src[mirror(x as isize + (j as isize - r) * st, w)];
                }
            }
            *o = s;
        }
    });
    let mut out = vec![0f32; w * h];
    par_rows(&mut out, w, |y, row| {
        for (j, kv) in k.iter().enumerate() {
            let yy = mirror(y as isize + (j as isize - r) * st, h);
            for (o, v) in row.iter_mut().zip(&tmp[yy * w..(yy + 1) * w]) {
                *o += kv * v;
            }
        }
    });
    out
}

/// Ruis (σ) van `p − p⊛K` bij witte ruis met σ = 1, voor de scheidbare kern K = k ⊗ k.
fn detail_noise(k: &[f32]) -> f32 {
    let c = k[k.len() / 2];
    let s2: f32 = k.iter().map(|v| v * v).sum();
    (1.0 - 2.0 * c * c + s2 * s2).sqrt()
}

/// 1D-kern `a ⊛ (b met gaten van stap step)`.
fn conv_kernels(a: &[f32], b: &[f32], step: usize) -> Vec<f32> {
    let n = a.len() + (b.len() - 1) * step;
    let mut out = vec![0f32; n];
    for (i, av) in a.iter().enumerate() {
        for (j, bv) in b.iter().enumerate() {
            out[i + j * step] += av * bv;
        }
    }
    out
}

fn gauss_kernel(sigma: f32) -> Vec<f32> {
    let r = (3.0 * sigma).ceil() as isize;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let s: f32 = k.iter().sum();
    k.iter().map(|v| v / s).collect()
}

/// Ruis (σ) van een vlak, uit de fijnste waveletlaag (robuust tegen sterren en nevel).
fn plane_noise(p: &[f32], w: usize, h: usize) -> f32 {
    let c1 = convolve(p, w, h, &B3, 1);
    let w0: Vec<f32> = p.iter().zip(&c1).map(|(a, b)| a - b).collect();
    stats::sigma_mad(&w0) / detail_noise(&B3)
}

/// Deterministische, (bij benadering) normaal verdeelde ruis met σ = 1.
fn hash_normal(i: u64, seed: u64) -> f32 {
    let mut x = i
        .wrapping_mul(0xd1b5_4a32_d192_ed03)
        .wrapping_add(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    // splitmix64
    let mut next = || {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    };
    let a = next();
    let b = next();
    // Box–Muller
    let u = ((a >> 11) as f64 + 0.5) / (1u64 << 53) as f64;
    let v = (b >> 11) as f64 / (1u64 << 53) as f64;
    ((-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()) as f32
}

/// Bilineair bemonsteren; `None` buiten het beeld.
#[inline]
fn sample(p: &[f32], w: usize, h: usize, x: f32, y: f32) -> Option<f32> {
    if !(x >= 0.0 && y >= 0.0 && x <= (w - 1) as f32 && y <= (h - 1) as f32) {
        return None;
    }
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (tx, ty) = (x - x0 as f32, y - y0 as f32);
    let a = p[y0 * w + x0] * (1.0 - tx) + p[y0 * w + x1] * tx;
    let b = p[y1 * w + x0] * (1.0 - tx) + p[y1 * w + x1] * tx;
    Some(a * (1.0 - ty) + b * ty)
}

// ---------------------------------------------------------------------------------------
// masker

/// Lokale achtergrond als vlak `a + bx·dx + by·dy` rond een ster.
#[derive(Debug, Clone, Copy)]
struct Plane {
    a: f32,
    bx: f32,
    by: f32,
}

impl Plane {
    fn at(&self, dx: f32, dy: f32) -> f32 {
        self.a + self.bx * dx + self.by * dy
    }
}

/// Voetafdruk: middelpunt en straal per richting.
#[derive(Debug, Clone, Copy)]
struct Footprint {
    x: f32,
    y: f32,
    radii: [f32; DIRS],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlobKind {
    Star,
    Object,
}

#[derive(Debug, Clone, Copy)]
struct Blob {
    x: f32,
    y: f32,
    r_top: f32,
    r_half: f32,
    kind: BlobKind,
}

struct Ctx<'a> {
    w: usize,
    h: usize,
    o: &'a StarlessOptions,
    /// Detectiebeeld en gladgestreken versie (Gauss σ = 1).
    d: Vec<f32>,
    s: Vec<f32>,
    /// Fijne lagen `c₀ − c₂` en `c₀ − c₄`.
    fine: Vec<f32>,
    coarse: Vec<f32>,
    sigma_s: f32,
    sigma_f: f32,
    stars: Vec<Star>,
    med_fwhm: f32,
    obj_fwhm: f32,
    /// Deel van de top van een ster dat in `fine` zit, en de kleinste verhouding
    /// `fine / coarse` rond een top waarbij iets nog als puntbron telt.
    fine_frac: f32,
    ratio_min: f32,
}

impl<'a> Ctx<'a> {
    fn new(d: Vec<f32>, w: usize, h: usize, o: &'a StarlessOptions) -> Self {
        let c1 = convolve(&d, w, h, &B3, 1);
        let w0: Vec<f32> = d.iter().zip(&c1).map(|(a, b)| a - b).collect();
        let sigma = (stats::sigma_mad(&w0) / detail_noise(&B3)).max(1e-7);
        drop(w0);
        let c2 = convolve(&c1, w, h, &B3, 2);
        drop(c1);
        let fine: Vec<f32> = d.iter().zip(&c2).map(|(a, b)| a - b).collect();
        let c3 = convolve(&c2, w, h, &B3, 4);
        drop(c2);
        let c4 = convolve(&c3, w, h, &B3, 8);
        drop(c3);
        let coarse: Vec<f32> = d.iter().zip(&c4).map(|(a, b)| a - b).collect();
        drop(c4);
        let g = gauss_kernel(1.0);
        let s = convolve(&d, w, h, &g, 1);
        let sigma_s = sigma * g.iter().map(|v| v * v).sum::<f32>();
        let k12 = conv_kernels(&B3, &B3, 2);
        let sigma_f = sigma * detail_noise(&k12);
        let stars = detect_tiled(&d, w, h, o.threshold);
        let med_fwhm = if stars.len() >= 3 {
            stars::median_fwhm(&stars).max(1.0)
        } else {
            3.0
        };
        let obj_fwhm = (2.0 * med_fwhm + 0.5).min(0.5 * o.max_star_size.max(4.0));
        // verwachte verhouding (c₀−c₂)/(c₀−c₄) in de top van een Gauss-ster; de B3-kernen
        // benaderd als Gauss met variantie 1+4 en 1+4+16+64
        let s2 = (med_fwhm / 2.3548).powi(2);
        let fine_frac = 1.0 - s2 / (s2 + 5.0);
        let ratio_min = 0.75 * fine_frac / (1.0 - s2 / (s2 + 85.0));
        Self {
            w,
            h,
            o,
            d,
            s,
            fine,
            coarse,
            sigma_s,
            sigma_f,
            stars,
            med_fwhm,
            obj_fwhm,
            fine_frac,
            ratio_min,
        }
    }

    /// `Σ fine / Σ coarse` over 3×3 rond (x, y): hoe puntvormig is het licht daar?
    fn fine_ratio(&self, x: usize, y: usize) -> f32 {
        let (mut a, mut b) = (0f32, 0f32);
        for yy in y.saturating_sub(1)..=(y + 1).min(self.h - 1) {
            for xx in x.saturating_sub(1)..=(x + 1).min(self.w - 1) {
                a += self.fine[yy * self.w + xx];
                b += self.coarse[yy * self.w + xx];
            }
        }
        if b > 0.0 {
            a / b
        } else {
            0.0
        }
    }

    /// Grootste straal van een voetafdruk.
    fn rmax(&self) -> f32 {
        (0.5 * self.o.max_star_size).max(2.0)
    }

    /// Robuust vlak door een ring (straal r..r+3) rond (cx, cy) in het gladde beeld.
    fn ring_background(&self, cx: f32, cy: f32, r: f32) -> Plane {
        let mut pts: Vec<(f32, f32, f32)> = Vec::with_capacity(144);
        for k in 0..48 {
            let (sn, cs) = (k as f32 * TAU / 48.0).sin_cos();
            for dr in [0.0, 1.5, 3.0] {
                let (dx, dy) = ((r + dr) * cs, (r + dr) * sn);
                if let Some(v) = sample(&self.s, self.w, self.h, cx + dx, cy + dy) {
                    pts.push((dx, dy, v));
                }
            }
        }
        if pts.len() < 6 {
            let v = sample(&self.s, self.w, self.h, cx, cy).unwrap_or(0.0);
            return Plane {
                a: v,
                bx: 0.0,
                by: 0.0,
            };
        }
        let vals: Vec<f32> = pts.iter().map(|p| p.2).collect();
        let (med, mad) = stats::median_mad(&vals);
        // buursterren en heldere structuur in de ring tellen niet mee
        let lim = med + 3.0 * (1.4826 * mad).max(self.sigma_s);
        pts.retain(|p| p.2 <= lim);
        let n = pts.len() as f32;
        let mx = pts.iter().map(|p| p.0).sum::<f32>() / n;
        let my = pts.iter().map(|p| p.1).sum::<f32>() / n;
        let mv = pts.iter().map(|p| p.2).sum::<f32>() / n;
        let (mut sxx, mut syy, mut sxv, mut syv) = (0f32, 0f32, 0f32, 0f32);
        for p in &pts {
            let (dx, dy, dv) = (p.0 - mx, p.1 - my, p.2 - mv);
            sxx += dx * dx;
            syy += dy * dy;
            sxv += dx * dv;
            syv += dy * dv;
        }
        let bx = if sxx > 1e-3 { sxv / sxx } else { 0.0 };
        let by = if syy > 1e-3 { syv / syy } else { 0.0 };
        Plane {
            a: mv - bx * mx - by * my,
            bx,
            by,
        }
    }

    /// Volg het profiel in `DIRS` richtingen naar buiten. Elke richting stopt op zichzelf,
    /// maar nooit veel verder dan het "robuuste" profiel (70e percentiel over de richtingen):
    /// een filament of buurster in enkele richtingen trekt de voetafdruk zo niet uit.
    fn trace(&self, cx: f32, cy: f32, bg: Plane, rmin: f32, rcap: f32) -> [f32; DIRS] {
        let sig = self.sigma_s;
        let nr = (rcap.floor() as usize).max(1);
        let mut prof: Vec<Option<f32>> = vec![None; DIRS * nr];
        for k in 0..DIRS {
            let (sn, cs) = (k as f32 * TAU / DIRS as f32).sin_cos();
            for j in 0..nr {
                let r = (j + 1) as f32;
                let (dx, dy) = (r * cs, r * sn);
                prof[k * nr + j] =
                    sample(&self.s, self.w, self.h, cx + dx, cy + dy).map(|v| v - bg.at(dx, dy));
            }
        }
        let mut vals = Vec::with_capacity(DIRS);
        let robust: Vec<Option<f32>> = (0..nr)
            .map(|j| {
                vals.clear();
                vals.extend((0..DIRS).filter_map(|k| prof[k * nr + j]));
                if vals.len() < 3 {
                    return None;
                }
                vals.sort_by(f32::total_cmp);
                Some(vals[(0.7 * (vals.len() - 1) as f32).round() as usize])
            })
            .collect();
        let cap = (profile_end(&robust, sig, rmin) + 1.0).min(rcap);
        let mut radii = [0f32; DIRS];
        for (k, r) in radii.iter_mut().enumerate() {
            *r = profile_end(&prof[k * nr..(k + 1) * nr], sig, rmin)
                .min(cap)
                .max(rmin);
        }
        // losse inkepingen (ruis) opvullen met de mediaan van de buren
        let orig = radii;
        for (k, r) in radii.iter_mut().enumerate() {
            let mut nb = [0f32; 5];
            for (j, v) in nb.iter_mut().enumerate() {
                *v = orig[(k + DIRS + j - 2) % DIRS];
            }
            nb.sort_by(f32::total_cmp);
            *r = r.max(nb[2]);
        }
        radii
    }

    /// Voetafdruk: eerst een ring op `r_ring`, daarna op de gemeten straal + 2.
    fn footprint(&self, x: f32, y: f32, r_ring: f32, rcap: f32, rmin: f32) -> Footprint {
        let rmin = rmin.min(rcap);
        let bg = self.ring_background(x, y, r_ring.min(self.rmax() + 2.0));
        let r1 = self.trace(x, y, bg, rmin, rcap);
        let mut sorted = r1;
        sorted.sort_by(f32::total_cmp);
        let bg = self.ring_background(x, y, sorted[DIRS / 2] + 2.0);
        Footprint {
            x,
            y,
            radii: self.trace(x, y, bg, rmin, rcap),
        }
    }

    /// Mediaan van de straal waar het profiel onder `level` boven de achtergrond zakt.
    fn level_radius(&self, cx: f32, cy: f32, bg: Plane, level: f32, rcap: f32) -> f32 {
        let mut rs: Vec<f32> = (0..DIRS)
            .map(|k| {
                let (sn, cs) = (k as f32 * TAU / DIRS as f32).sin_cos();
                let mut r = 0.5f32;
                while r <= rcap {
                    let (dx, dy) = (r * cs, r * sn);
                    match sample(&self.d, self.w, self.h, cx + dx, cy + dy) {
                        Some(v) if v - bg.at(dx, dy) >= level => r += 0.5,
                        _ => break,
                    }
                }
                r
            })
            .collect();
        rs.sort_by(f32::total_cmp);
        rs[DIRS / 2]
    }

    /// Verzadigde gebieden (≥ 98 % van het maximum), ingedeeld in ster of object.
    fn saturated(&self) -> Vec<Blob> {
        let (w, h) = (self.w, self.h);
        let dmax = self.d.iter().copied().fold(f32::MIN, f32::max);
        let med = stats::median(&self.d);
        if dmax.is_nan() || dmax <= med + 20.0 * self.sigma_s {
            return vec![];
        }
        let thr = 0.98 * dmax;
        let mut seen = vec![false; w * h];
        let mut out = vec![];
        let mut stack = vec![];
        for start in 0..w * h {
            if seen[start] || self.d[start] < thr {
                continue;
            }
            seen[start] = true;
            stack.push(start);
            let (mut n, mut sx, mut sy) = (0usize, 0f64, 0f64);
            while let Some(i) = stack.pop() {
                let (x, y) = (i % w, i / w);
                n += 1;
                sx += x as f64;
                sy += y as f64;
                for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        let j = yy * w + xx;
                        if !seen[j] && self.d[j] >= thr {
                            seen[j] = true;
                            stack.push(j);
                        }
                    }
                }
            }
            let (x, y) = ((sx / n as f64) as f32, (sy / n as f64) as f32);
            let r_top = (n as f32 / PI).sqrt();
            if 2.0 * r_top > self.o.max_star_size {
                out.push(Blob {
                    x,
                    y,
                    r_top,
                    r_half: r_top,
                    kind: BlobKind::Object,
                });
                continue;
            }
            let bg = self.ring_background(x, y, (3.0 * r_top + 4.0).min(self.rmax()));
            let level = 0.5 * (dmax - bg.a);
            let r_half = self.level_radius(x, y, bg, level, self.rmax());
            let steep = r_top >= 2.0 && r_half <= 1.5 * r_top + self.med_fwhm;
            let f_est = 2.0 * (r_half * r_half - r_top * r_top).max(0.0).sqrt();
            let kind = if steep || f_est <= self.obj_fwhm {
                BlobKind::Star
            } else {
                BlobKind::Object
            };
            out.push(Blob {
                x,
                y,
                r_top,
                r_half,
                kind,
            });
        }
        out
    }

    /// Zwakke (of door `detect` afgewezen, bv. dubbele) sterren: lokale maxima van de fijne
    /// waveletlagen `F = c₀ − c₂` die nog niet in het masker zitten, rond zijn, hun licht op
    /// de fijnste schalen hebben en niet in een object liggen.
    fn fine_peaks(&self, mask: &[f32], objects: &[(f32, f32, f32)]) -> Vec<Footprint> {
        let (w, h) = (self.w, self.h);
        let hi = (0.8 * self.o.threshold).max(2.5) * self.sigma_f;
        let f = &self.fine;
        let s2 = (self.med_fwhm / 2.3548).powi(2);
        let mut out = vec![];
        for y in 3..h.saturating_sub(3) {
            for x in 3..w - 3 {
                let i = y * w + x;
                let v = f[i];
                if v < hi || mask[i] >= 0.5 {
                    continue;
                }
                // lokaal maximum in 5×5 (bij gelijke waarden telt de eerste)
                let mut is_max = true;
                'win: for yy in y - 2..=y + 2 {
                    for xx in x - 2..=x + 2 {
                        let u = f[yy * w + xx];
                        if u > v || (u == v && (yy * w + xx) < i) {
                            is_max = false;
                            break 'win;
                        }
                    }
                }
                if !is_max {
                    continue;
                }
                // schaal: zit het licht rond de top op de fijnste schalen?
                if self.fine_ratio(x, y) < self.ratio_min {
                    continue;
                }
                let (mut sw, mut sx, mut sy) = (0f32, 0f32, 0f32);
                for yy in y - 1..=y + 1 {
                    for xx in x - 1..=x + 1 {
                        let u = f[yy * w + xx].max(0.0);
                        sw += u;
                        sx += u * (xx as f32 - x as f32);
                        sy += u * (yy as f32 - y as f32);
                    }
                }
                // vorm: Hessiaan van het gladde beeld (stap 2 px). Een ster is in alle
                // richtingen gekromd, een filament of rand maar in één.
                let sv = |dx: isize, dy: isize| {
                    self.s[(y as isize + dy) as usize * w + (x as isize + dx) as usize]
                };
                let hxx = sv(2, 0) + sv(-2, 0) - 2.0 * sv(0, 0);
                let hyy = sv(0, 2) + sv(0, -2) - 2.0 * sv(0, 0);
                let hxy = (sv(2, 2) + sv(-2, -2) - sv(2, -2) - sv(-2, 2)) / 4.0;
                let tr = hxx + hyy;
                let det = ((hxx - hyy).powi(2) / 4.0 + hxy * hxy).sqrt();
                let (k1, k2) = (tr / 2.0 - det, tr / 2.0 + det); // k1 ≤ k2
                if k1 >= 0.0 || k2 / k1 < RIDGE_MIN {
                    continue;
                }
                let (mx, my) = if sw > 0.0 {
                    (sx / sw, sy / sw)
                } else {
                    (0.0, 0.0)
                };
                let (cx, cy) = (x as f32 + mx, y as f32 + my);
                if objects
                    .iter()
                    .any(|(ox, oy, r)| dist2(*ox, *oy, cx, cy) < r * r)
                {
                    continue;
                }
                // geschatte top van de ster en de straal waar die in de ruis verdwijnt
                let peak = v / self.fine_frac;
                let peak_s = peak * s2 / (s2 + 1.0);
                let ratio = (peak_s / (PROFILE_K * self.sigma_s)).max(1.0);
                let r_an = (2.0 * (s2 + 1.0) * ratio.ln()).sqrt();
                let rcap = (1.5 * r_an + 2.0).clamp(2.0, self.rmax());
                out.push(self.footprint(cx, cy, r_an + 3.0, rcap, 0.5 * self.med_fwhm));
            }
        }
        out
    }
}

/// Sterren zoeken in overlappende vakken, parallel, zonder bovengrens.
fn detect_tiled(d: &[f32], w: usize, h: usize, threshold: f32) -> Vec<Star> {
    let mut tiles = vec![];
    for y0 in (0..h).step_by(TILE) {
        for x0 in (0..w).step_by(TILE) {
            tiles.push((x0, y0, (x0 + TILE).min(w), (y0 + TILE).min(h)));
        }
    }
    let opts = DetectOptions {
        threshold,
        max_stars: usize::MAX,
    };
    let t = threads().min(tiles.len()).max(1);
    let tiles = &tiles;
    let mut all: Vec<Star> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..t)
            .map(|k| {
                sc.spawn(move || {
                    let mut found = vec![];
                    for &(x0, y0, x1, y1) in tiles.iter().skip(k).step_by(t) {
                        let (ex0, ey0) = (x0.saturating_sub(TILE_PAD), y0.saturating_sub(TILE_PAD));
                        let (ex1, ey1) = ((x1 + TILE_PAD).min(w), (y1 + TILE_PAD).min(h));
                        let tw = ex1 - ex0;
                        let mut sub = Vec::with_capacity(tw * (ey1 - ey0));
                        for y in ey0..ey1 {
                            sub.extend_from_slice(&d[y * w + ex0..y * w + ex1]);
                        }
                        // hoekpixel buiten het zoekgebied: niets geldt nog als "verzadigd"
                        sub[0] = 1.0e6;
                        for mut s in stars::detect(&sub, tw, ey1 - ey0, &opts) {
                            s.x += ex0 as f32;
                            s.y += ey0 as f32;
                            let (ix, iy) = (s.x.round() as usize, s.y.round() as usize);
                            if ix >= x0 && ix < x1 && iy >= y0 && iy < y1 {
                                found.push(s);
                            }
                        }
                    }
                    found
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|t| t.join().expect("detectie"))
            .collect()
    });
    all.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    all
}

/// Teken een voetafdruk in het masker (maximum), met zachte rand.
fn paint(mask: &mut [f32], w: usize, h: usize, f: &Footprint, growth: f32, feather: f32) {
    let g = growth.max(0.1);
    let mut rr = [0f32; DIRS];
    for (o, r) in rr.iter_mut().zip(&f.radii) {
        *o = r * g + 0.5;
    }
    let feather = feather.max(0.0);
    let reach = rr.iter().copied().fold(0.0, f32::max) + feather + 1.0;
    let x0 = (f.x - reach).floor().max(0.0) as usize;
    let y0 = (f.y - reach).floor().max(0.0) as usize;
    let x1 = ((f.x + reach).ceil().max(0.0) as usize).min(w - 1);
    let y1 = ((f.y + reach).ceil().max(0.0) as usize).min(h - 1);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (dx, dy) = (x as f32 - f.x, y as f32 - f.y);
            let d = (dx * dx + dy * dy).sqrt();
            if d > reach {
                continue;
            }
            let pos = (dy.atan2(dx) / TAU).rem_euclid(1.0) * DIRS as f32;
            let k0 = (pos.floor() as usize) % DIRS;
            let t = pos - pos.floor();
            let r = rr[k0] * (1.0 - t) + rr[(k0 + 1) % DIRS] * t;
            let m = if d <= r {
                1.0
            } else if d < r + feather {
                0.5 * (1.0 + (PI * (d - r) / feather).cos())
            } else {
                0.0
            };
            let i = y * w + x;
            if m > mask[i] {
                mask[i] = m;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// opvullen

struct Level {
    w: usize,
    h: usize,
    v: Vec<f32>,
    known: Vec<bool>,
}

/// Vul de gaten (`hole`) harmonisch op, van grof naar fijn.
fn inpaint(p: &[f32], hole: &[bool], w: usize, h: usize) -> Vec<f32> {
    let mut levels = vec![Level {
        w,
        h,
        v: p.to_vec(),
        known: hole.iter().map(|b| !b).collect(),
    }];
    loop {
        let l = levels.last().expect("niveau");
        if l.known.iter().all(|k| *k) || (l.w <= 1 && l.h <= 1) {
            break;
        }
        // pull: gemiddelde van de bekende kinderen
        let (cw, ch) = (l.w.div_ceil(2), l.h.div_ceil(2));
        let mut v = vec![0f32; cw * ch];
        let mut known = vec![false; cw * ch];
        for y in 0..ch {
            for x in 0..cw {
                let (mut s, mut n) = (0f32, 0u32);
                for yy in 2 * y..(2 * y + 2).min(l.h) {
                    for xx in 2 * x..(2 * x + 2).min(l.w) {
                        let i = yy * l.w + xx;
                        if l.known[i] {
                            s += l.v[i];
                            n += 1;
                        }
                    }
                }
                if n > 0 {
                    v[y * cw + x] = s / n as f32;
                    known[y * cw + x] = true;
                }
            }
        }
        levels.push(Level {
            w: cw,
            h: ch,
            v,
            known,
        });
    }
    let last = levels.len() - 1;
    {
        let l = &mut levels[last];
        let (s, n) =
            l.v.iter()
                .zip(&l.known)
                .filter(|(_, k)| **k)
                .fold((0f64, 0usize), |(s, n), (v, _)| (s + *v as f64, n + 1));
        if n == 0 {
            return p.to_vec();
        }
        let mean = (s / n as f64) as f32;
        for (v, k) in l.v.iter_mut().zip(&l.known) {
            if !k {
                *v = mean;
            }
        }
        relax(l, 200);
    }
    for li in (0..last).rev() {
        let (fine, coarse) = levels.split_at_mut(li + 1);
        let (f, c) = (&mut fine[li], &coarse[0]);
        // push: onbekende pixels beginnen bij de bilineair vergrote grovere oplossing
        for y in 0..f.h {
            let fy = ((y as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (c.h - 1) as f32);
            for x in 0..f.w {
                let i = y * f.w + x;
                if f.known[i] {
                    continue;
                }
                let fx = ((x as f32 + 0.5) / 2.0 - 0.5).clamp(0.0, (c.w - 1) as f32);
                f.v[i] = sample(&c.v, c.w, c.h, fx, fy).unwrap_or(0.0);
            }
        }
        relax(f, if li == 0 { 30 } else { 40 });
    }
    levels.swap_remove(0).v
}

/// SOR-stappen voor Δu = 0 op de onbekende pixels.
fn relax(l: &mut Level, iters: usize) {
    let (w, h) = (l.w, l.h);
    let idx: Vec<usize> = (0..w * h).filter(|&i| !l.known[i]).collect();
    let v = &mut l.v;
    for _ in 0..iters {
        for &i in &idx {
            let (x, y) = (i % w, i / w);
            let (mut s, mut n) = (0f32, 0f32);
            if x > 0 {
                s += v[i - 1];
                n += 1.0;
            }
            if x + 1 < w {
                s += v[i + 1];
                n += 1.0;
            }
            if y > 0 {
                s += v[i - w];
                n += 1.0;
            }
            if y + 1 < h {
                s += v[i + w];
                n += 1.0;
            }
            if n > 0.0 {
                v[i] += OMEGA * (s / n - v[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    /// Gelijkverdeeld 0..1, deterministisch.
    fn unif(i: usize, seed: u64) -> f32 {
        (hash_normal(i as u64, seed ^ 0xabcd).abs() * 1000.0).fract()
    }

    /// Testscène met bekende waarheid.
    struct Scene {
        img: Image,
        /// Nevel + ruis: het ware sterloze beeld.
        truth: Image,
        /// Nevel zonder ruis.
        clean: Image,
        /// Sterlicht zonder ruis en zonder afkappen (luminantie, kanaal 0).
        light: Vec<f32>,
        sigma: f32,
    }

    #[derive(Clone, Copy)]
    struct Spec {
        n: usize,
        channels: usize,
        stars: usize,
        sigma: f32,
        /// Schaal van de nevel (1 = gestrekt-achtig, klein = lineair).
        scale: f32,
        amp_max: f32,
        filament: bool,
        saturated: bool,
        seed: u64,
    }

    fn nebula(x: f32, y: f32, s: &Spec) -> f32 {
        let mut v = 0.12 + 0.0005 * x + 0.0003 * y;
        v += 0.12 * (-((x - 170.0).powi(2) + (y - 90.0).powi(2)) / (2.0 * 40.0f32.powi(2))).exp();
        if s.filament {
            v += 0.05 * (-filament_dist(x, y).powi(2) / (2.0 * 1.4f32.powi(2))).exp();
        }
        v * s.scale
    }

    /// Afstand tot een licht gebogen filament (y ≈ 200 − 0,6x + 8 sin(x/25)).
    fn filament_dist(x: f32, y: f32) -> f32 {
        let yc = 200.0 - 0.6 * x + 8.0 * (x / 25.0).sin();
        let slope = -0.6 + 8.0 / 25.0 * (x / 25.0).cos();
        (y - yc) / (1.0 + slope * slope).sqrt()
    }

    /// Kleur van de nevel en van de sterren per kanaal.
    const NEB_COL: [f32; 3] = [1.0, 0.6, 0.35];

    fn star_col(k: usize, c: usize) -> f32 {
        let t = unif(k, 77);
        [0.8 + 0.4 * t, 1.0, 1.2 - 0.4 * t][c]
    }

    fn scene(s: &Spec) -> Scene {
        let n = s.n;
        let ch = s.channels;
        let mut clean = Image::new(n, n, ch);
        for (c, nc) in NEB_COL.iter().enumerate().take(ch) {
            let col = if ch == 1 { 1.0 } else { *nc };
            for (i, v) in clean.plane_mut(c).iter_mut().enumerate() {
                *v = col * nebula((i % n) as f32, (i / n) as f32, s);
            }
        }
        let mut star_planes = vec![vec![0f32; n * n]; ch];
        let mut light = vec![0f32; n * n];
        let mut add = |x: f32, y: f32, a: f32, f: f32, k: usize| {
            for (c, p) in star_planes.iter_mut().enumerate() {
                let col = if ch == 1 { 1.0 } else { star_col(k, c) };
                add_gaussian(p, n, n, x, y, a * col, f);
            }
            add_gaussian(&mut light, n, n, x, y, a, f);
        };
        let amp_min = 3.0 * s.sigma;
        for k in 0..s.stars {
            let x = 4.0 + unif(k, s.seed) * (n as f32 - 8.0);
            let y = 4.0 + unif(k, s.seed + 1) * (n as f32 - 8.0);
            let a = amp_min * (s.amp_max / amp_min).powf(unif(k, s.seed + 2));
            let f = 2.6 + 0.8 * unif(k, s.seed + 3);
            add(x, y, a, f, k);
        }
        if s.saturated {
            add(60.3, 170.6, 6.0, 3.5, 1000);
            add(200.4, 200.2, 3.0, 3.2, 1001);
        }
        let mut img = clean.clone();
        let mut truth = clean.clone();
        for (c, sp) in star_planes.iter().enumerate() {
            let ti = truth.plane_mut(c);
            for (i, t) in ti.iter_mut().enumerate() {
                *t += s.sigma * gauss(i + c * n * n, s.seed + 9);
            }
            let tcopy = ti.to_vec();
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                *v = (tcopy[i] + sp[i]).clamp(0.0, 1.0);
            }
        }
        // waarheid ook binnen 0..1 (de nevel zelf komt daar niet aan)
        truth.clamp01();
        Scene {
            img,
            truth,
            clean,
            light,
            sigma: s.sigma,
        }
    }

    struct Metrics {
        /// Overgebleven sterlicht als deel van het oorspronkelijke.
        residual: f32,
        /// RMSE (in σ) t.o.v. het ware sterloze beeld: overal en in de gaten (m > 0,5).
        rmse_all: f32,
        rmse_holes: f32,
        /// Idem in de gaten, maar t.o.v. de nevel zonder ruis en zonder het filament.
        rmse_holes_clean: f32,
        hole_frac: f32,
    }

    fn metrics(sc: &Scene, sep: &Separation, c: usize, skip: impl Fn(usize) -> bool) -> Metrics {
        let n = sc.img.plane_len();
        let (st, tr, cl, im) = (
            sep.starless.plane(c),
            sc.truth.plane(c),
            sc.clean.plane(c),
            sc.img.plane(c),
        );
        let (mut res, mut tot) = (0f64, 0f64);
        let (mut e_all, mut e_h, mut nh) = (0f64, 0f64, 0usize);
        let (mut e_c, mut nc) = (0f64, 0usize);
        for i in 0..n {
            // sterlicht: waar het ware sterlicht > σ/2
            if sc.light[i] > 0.5 * sc.sigma {
                res += (st[i] - tr[i]) as f64;
                tot += (im[i] - tr[i]) as f64;
            }
            let e = (st[i] - tr[i]) as f64;
            e_all += e * e;
            if sep.mask[i] > 0.5 {
                e_h += e * e;
                nh += 1;
                if !skip(i) {
                    e_c += ((st[i] - cl[i]) as f64).powi(2);
                    nc += 1;
                }
            }
        }
        let s = sc.sigma as f64;
        Metrics {
            residual: (res / tot) as f32,
            rmse_all: ((e_all / n as f64).sqrt() / s) as f32,
            rmse_holes: ((e_h / nh.max(1) as f64).sqrt() / s) as f32,
            rmse_holes_clean: ((e_c / nc.max(1) as f64).sqrt() / s) as f32,
            hole_frac: nh as f32 / n as f32,
        }
    }

    fn near_filament(i: usize, n: usize) -> bool {
        filament_dist((i % n) as f32, (i / n) as f32).abs() < 5.0
    }

    /// Contrast van het filament: rug min zijbanden, gemiddeld over de lengte.
    fn filament_contrast(p: &[f32], n: usize) -> f32 {
        let (mut ridge, mut nr, mut side, mut ns) = (0f64, 0usize, 0f64, 0usize);
        for y in 0..n {
            for x in 20..n - 20 {
                let d = filament_dist(x as f32, y as f32).abs();
                if d < 0.7 {
                    ridge += p[y * n + x] as f64;
                    nr += 1;
                } else if (6.0..9.0).contains(&d) {
                    side += p[y * n + x] as f64;
                    ns += 1;
                }
            }
        }
        (ridge / nr as f64 - side / ns as f64) as f32
    }

    /// Ruis (σ) van de fijnste waveletlaag op de pixels waar `sel` geldt.
    fn local_noise(p: &[f32], n: usize, sel: impl Fn(usize) -> bool) -> f32 {
        let c1 = convolve(p, n, n, &B3, 1);
        let v: Vec<f32> = (0..n * n)
            .filter(|i| sel(*i))
            .map(|i| p[i] - c1[i])
            .collect();
        stats::sigma_mad(&v) / detail_noise(&B3)
    }

    fn base_spec() -> Spec {
        Spec {
            n: 256,
            channels: 1,
            stars: 150,
            sigma: 0.004,
            scale: 1.0,
            amp_max: 0.6,
            filament: true,
            saturated: true,
            seed: 11,
        }
    }

    fn report(name: &str, sep: &Separation, m: &Metrics) {
        eprintln!(
            "{name}: bronnen {}, gat {:.1} %, rest sterlicht {:.2} %, RMSE overal {:.2}σ, \
             gaten {:.2}σ, gaten t.o.v. ruisvrije nevel (zonder filament) {:.2}σ",
            sep.count,
            100.0 * m.hole_frac,
            100.0 * m.residual,
            m.rmse_all,
            m.rmse_holes,
            m.rmse_holes_clean
        );
    }

    #[test]
    fn removes_stars_and_keeps_nebula_and_filament() {
        let sc = scene(&base_spec());
        let n = 256;
        let sep = separate(&sc.img, &StarlessOptions::default());
        let m = metrics(&sc, &sep, 0, |i| near_filament(i, n));
        report("standaard", &sep, &m);
        assert!(m.residual < 0.03, "rest sterlicht {}", m.residual);
        assert!(m.rmse_all < 1.0, "{}", m.rmse_all);
        // met ruisvulling is √2·σ de ondergrens t.o.v. een ruizige waarheid
        assert!(m.rmse_holes < 1.7, "{}", m.rmse_holes);
        // ruisvulling: dezelfde ruis in de gaten als erbuiten
        let s_in = local_noise(sep.starless.plane(0), n, |i| sep.mask[i] > 0.99);
        let s_out = local_noise(sep.starless.plane(0), n, |i| sep.mask[i] == 0.0);
        eprintln!(
            "ruis in gaten {:.2}σ, erbuiten {:.2}σ",
            s_in / sc.sigma,
            s_out / sc.sigma
        );
        assert!((s_in / s_out - 1.0).abs() < 0.3, "{s_in} {s_out}");
        // filament
        let ct = filament_contrast(sc.truth.plane(0), n);
        let cs = filament_contrast(sep.starless.plane(0), n);
        let fm = (0..n * n)
            .filter(|&i| filament_dist((i % n) as f32, (i / n) as f32).abs() < 1.0)
            .map(|i| sep.mask[i])
            .sum::<f32>()
            / (0..n * n)
                .filter(|&i| filament_dist((i % n) as f32, (i / n) as f32).abs() < 1.0)
                .count() as f32;
        eprintln!(
            "filament: contrast {ct:.4} → {cs:.4} ({:+.1} %), {:.0} % van de rug onder het masker",
            100.0 * (cs / ct - 1.0),
            100.0 * fm
        );
        assert!((cs / ct - 1.0).abs() < 0.15, "{ct} {cs}");

        // zonder ruisvulling: de vulling zelf t.o.v. de ruisvrije nevel
        let o = StarlessOptions {
            noise_fill: false,
            ..Default::default()
        };
        let sep = separate(&sc.img, &o);
        let m = metrics(&sc, &sep, 0, |i| near_filament(i, n));
        report("zonder ruisvulling", &sep, &m);
        assert!(m.residual < 0.03, "{}", m.residual);
        assert!(m.rmse_holes_clean < 1.0, "{}", m.rmse_holes_clean);
    }

    #[test]
    fn fill_continues_a_gradient() {
        let n = 128;
        let ramp = |x: usize, y: usize| 0.2 + 0.002 * x as f32 + 0.001 * y as f32;
        let p: Vec<f32> = (0..n * n).map(|i| ramp(i % n, i / n)).collect();
        let hole: Vec<bool> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f32, (i / n) as f32);
                dist2(x, y, 64.0, 64.0) < 25.0f32.powi(2) || dist2(x, y, 20.0, 100.0) < 36.0
            })
            .collect();
        let f = inpaint(&p, &hole, n, n);
        let err = (0..n * n)
            .filter(|&i| hole[i])
            .map(|i| (f[i] - p[i]).abs())
            .fold(0.0, f32::max);
        // de helling over het grote gat is 0,11: de fout moet daar ruim onder blijven
        eprintln!("helling door gat: grootste fout {err:.5}");
        assert!(err < 0.002, "{err}");
    }

    #[test]
    fn keeps_galaxy_core_and_nebula_knot() {
        let n = 256;
        let sigma = 0.004;
        let (gx, gy, kx, ky) = (90.0, 128.0, 190.0, 80.0);
        let mut clean = vec![0.1f32; n * n];
        add_gaussian(&mut clean, n, n, gx, gy, 0.5, 24.0);
        add_gaussian(&mut clean, n, n, kx, ky, 0.25, 7.0);
        let mut light = vec![0f32; n * n];
        let mut k = 0;
        let mut placed = 0;
        while placed < 40 {
            let x = 6.0 + unif(k, 5) * (n as f32 - 12.0);
            let y = 6.0 + unif(k, 6) * (n as f32 - 12.0);
            let a = 0.02 * 15f32.powf(unif(k, 7));
            k += 1;
            if dist2(x, y, gx, gy) < 45f32.powi(2) || dist2(x, y, kx, ky) < 15f32.powi(2) {
                continue;
            }
            add_gaussian(&mut light, n, n, x, y, a, 3.0);
            placed += 1;
        }
        let truth: Vec<f32> = (0..n * n)
            .map(|i| clean[i] + sigma * gauss(i, 21))
            .collect();
        let img = Image {
            width: n,
            height: n,
            channels: 1,
            data: (0..n * n).map(|i| (truth[i] + light[i]).min(1.0)).collect(),
        };
        let sep = separate(&img, &StarlessOptions::default());
        let removed = |cx: f32, cy: f32, r: f32| {
            let (mut rem, mut tot) = (0f64, 0f64);
            for (i, cl) in clean.iter().enumerate() {
                if dist2((i % n) as f32, (i / n) as f32, cx, cy) < r * r {
                    rem += (img.data[i] - sep.starless.data[i]) as f64;
                    tot += (cl - 0.1) as f64;
                }
            }
            (rem / tot) as f32
        };
        let g = removed(gx, gy, 24.0);
        let kn = removed(kx, ky, 8.0);
        let (mut res, mut tot) = (0f64, 0f64);
        for i in 0..n * n {
            if light[i] > 0.5 * sigma {
                res += (sep.starless.data[i] - truth[i]) as f64;
                tot += (img.data[i] - truth[i]) as f64;
            }
        }
        eprintln!(
            "object: weggehaald van kern sterrenstelsel {:.2} %, van nevelknoop {:.2} %, \
             rest sterlicht {:.2} %, {} bronnen",
            100.0 * g,
            100.0 * kn,
            100.0 * res / tot,
            sep.count
        );
        assert!(g.abs() < 0.01, "sterrenstelsel aangetast: {g}");
        assert!(kn.abs() < 0.02, "knoop aangetast: {kn}");
        assert!(res / tot < 0.03, "{}", res / tot);
    }

    #[test]
    fn recombine_restores_the_input() {
        let sc = scene(&base_spec());
        let sep = separate(&sc.img, &StarlessOptions::default());
        assert!(sep.stars.data.iter().all(|v| *v >= 0.0));
        let back = recombine(&sep.starless, &sep.stars, 1.0, BlendMode::Add);
        let err = back
            .data
            .iter()
            .zip(&sc.img.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-5, "{err}");
        let none = recombine(&sep.starless, &sep.stars, 0.0, BlendMode::Add);
        assert!(none.data == sep.starless.data);
        // Screen: monotoon in de hoeveelheid, binnen 0..1, 0 = sterloos
        let amounts = [0.0, 0.25, 0.5, 1.0, 2.0];
        let outs: Vec<Image> = amounts
            .iter()
            .map(|a| recombine(&sep.starless, &sep.stars, *a, BlendMode::Screen))
            .collect();
        assert!(outs[0].data == sep.starless.data);
        for o in &outs {
            assert!(o.data.iter().all(|v| (0.0..=1.0).contains(v)));
        }
        for w in outs.windows(2) {
            assert!(w[0].data.iter().zip(&w[1].data).all(|(a, b)| b >= a));
        }
        // Screen met hoeveelheid 1 ligt nooit boven optellen
        assert!(outs[3]
            .data
            .iter()
            .zip(&back.data)
            .all(|(s, a)| *s <= a + 1e-6));
    }

    #[test]
    fn colour_fill_has_no_fringes() {
        let spec = Spec {
            channels: 3,
            ..base_spec()
        };
        let sc = scene(&spec);
        let o = StarlessOptions {
            noise_fill: false,
            ..Default::default()
        };
        let sep = separate(&sc.img, &o);
        let n = sc.img.plane_len();
        let sel: Vec<usize> = (0..n)
            .filter(|&i| sep.mask[i] > 0.9 && !near_filament(i, 256))
            .collect();
        let sum = |c: usize| {
            sel.iter()
                .map(|&i| sep.starless.plane(c)[i] as f64)
                .sum::<f64>()
        };
        let (r, g, b) = (sum(0), sum(1), sum(2));
        let dev_rg = (r / g) / (NEB_COL[0] / NEB_COL[1]) as f64 - 1.0;
        let dev_bg = (b / g) / (NEB_COL[2] / NEB_COL[1]) as f64 - 1.0;
        // per gat: kleur in 8×8-blokken die grotendeels gat zijn
        let mut worst = 0f64;
        for by in 0..32 {
            for bx in 0..32 {
                let px: Vec<usize> = (0..64)
                    .map(|k| (by * 8 + k / 8) * 256 + bx * 8 + k % 8)
                    .filter(|&i| sep.mask[i] > 0.9 && !near_filament(i, 256))
                    .collect();
                if px.len() < 40 {
                    continue;
                }
                let s = |c: usize| {
                    px.iter()
                        .map(|&i| sep.starless.plane(c)[i] as f64)
                        .sum::<f64>()
                };
                let d = ((s(0) / s(1)) / (NEB_COL[0] / NEB_COL[1]) as f64 - 1.0).abs();
                worst = worst.max(d);
            }
        }
        let m: Vec<Metrics> = (0..3)
            .map(|c| metrics(&sc, &sep, c, |i| near_filament(i, 256)))
            .collect();
        eprintln!(
            "kleur: R/G in gaten {:+.2} %, B/G {:+.2} %, slechtste 8×8-blok R/G {:.2} %, \
             rest sterlicht R/G/B {:.2}/{:.2}/{:.2} %",
            100.0 * dev_rg,
            100.0 * dev_bg,
            100.0 * worst,
            100.0 * m[0].residual,
            100.0 * m[1].residual,
            100.0 * m[2].residual
        );
        assert!(
            dev_rg.abs() < 0.01 && dev_bg.abs() < 0.01,
            "{dev_rg} {dev_bg}"
        );
        assert!(worst < 0.04, "{worst}");
    }

    #[test]
    fn linear_input_works() {
        let spec = Spec {
            scale: 0.08,
            sigma: 0.0004,
            amp_max: 0.3,
            ..base_spec()
        };
        let sc = scene(&spec);
        let n = 256;
        let o = StarlessOptions {
            linear: true,
            ..Default::default()
        };
        let sep = separate(&sc.img, &o);
        let m = metrics(&sc, &sep, 0, |i| near_filament(i, n));
        report("lineair", &sep, &m);
        let ct = filament_contrast(sc.truth.plane(0), n);
        let cs = filament_contrast(sep.starless.plane(0), n);
        eprintln!("lineair filament: {:+.1} %", 100.0 * (cs / ct - 1.0));
        assert!(m.residual < 0.03, "{}", m.residual);
        assert!(
            m.rmse_all < 1.0 && m.rmse_holes < 1.7,
            "{} {}",
            m.rmse_all,
            m.rmse_holes
        );
        assert!((cs / ct - 1.0).abs() < 0.2, "{ct} {cs}");
        let back = recombine(&sep.starless, &sep.stars, 1.0, BlendMode::Add);
        assert!(back
            .data
            .iter()
            .zip(&sc.img.data)
            .all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn dense_field() {
        let spec = Spec {
            stars: 600,
            filament: false,
            seed: 31,
            ..base_spec()
        };
        let sc = scene(&spec);
        let sep = separate(&sc.img, &StarlessOptions::default());
        let m = metrics(&sc, &sep, 0, |_| false);
        report("dicht veld (600 sterren)", &sep, &m);
        assert!(m.residual < 0.05, "{}", m.residual);
        assert!(m.rmse_all < 2.0, "{}", m.rmse_all);
    }

    /// Snelheid op 20 MP: `cargo test --release -p nachtwacht-imaging starless -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn timing_20mp() {
        let (w, h, ch) = (5472, 3648, 3);
        let mut img = Image::new(w, h, ch);
        for (c, col) in NEB_COL.iter().enumerate() {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let neb = 0.1
                    + 0.15
                        * (-((x - 2700.0).powi(2) + (y - 1800.0).powi(2)) / (2.0 * 900f32.powi(2)))
                            .exp();
                *v = col * neb + 0.004 * gauss(i + c * w * h, 3);
            }
        }
        let stars = 4000;
        for k in 0..stars {
            let x = 4.0 + unif(k, 1) * (w as f32 - 8.0);
            let y = 4.0 + unif(k, 2) * (h as f32 - 8.0);
            let a = 0.012 * 100f32.powf(unif(k, 3));
            let f = 2.6 + 1.0 * unif(k, 4);
            for c in 0..ch {
                add_gaussian(img.plane_mut(c), w, h, x, y, a * star_col(k, c), f);
            }
        }
        img.clamp01();
        let t = std::time::Instant::now();
        let sep = separate(&img, &StarlessOptions::default());
        let dt = t.elapsed();
        let frac = sep.mask.iter().filter(|m| **m > 0.5).count() as f32 / (w * h) as f32;
        eprintln!(
            "20 MP ({w}×{h}×{ch}, {stars} sterren): {:.1} s op {} threads, {} bronnen, gat {:.1} %",
            dt.as_secs_f32(),
            threads(),
            sep.count,
            100.0 * frac
        );
    }
}
