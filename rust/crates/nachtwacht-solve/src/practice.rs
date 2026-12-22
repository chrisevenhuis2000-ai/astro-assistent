//! De hemel van de oefenmodus: wat de simulatorcamera ziet als je oefent.
//!
//! - **Sterren** uit de catalogus waarmee ook wordt opgelost: de echte sterrencatalogus als die
//!   gedownload is, anders de verzonnen sterren van de simulator. Daaronder komt een vulling van
//!   zwakke verzonnen sterren (dichter bij de Melkweg), zodat een veld er vol uitziet. Die zijn
//!   zwakker dan de catalogus gaat en storen het oplossen dus niet.
//! - **Nevels en stelsels** uit de hemelfoto (DSS2, dezelfde tegels als Kadreren): de sterren van
//!   de foto worden weggefilterd en de helderheid wordt teruggerekend. Is er geen foto en geen
//!   internet, dan tekent deze module de objecten uit de catalogus zelf, met de juiste plek,
//!   grootte en helderheid maar een verzonnen vorm.
//!
//! Per plek wordt één keer gekozen tussen foto en tekening, zodat alle opnames van een nacht
//! hetzelfde laten zien en te stapelen zijn.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nachtwacht_core::catalog::{self as objects, Target};
use nachtwacht_devices::sim::{field_stars, Glow, SimSky, SimStar};

use crate::framing::View;
use crate::hips::{self, TileCache};
use crate::{CatalogStar, SolveError, StarCatalog};

/// Zwakste ster van de vulling.
const FILL_FAINTEST: f64 = 15.5;
/// Sterren van de vulling per vierkante graad midden in de Melkweg; bij de galactische polen
/// een achtste daarvan.
const FILL_PER_SQ_DEG: f64 = 2400.0;
/// Dichtheid en grens van [`InventedCatalog`].
const INVENTED_PER_SQ_DEG: f64 = 200.0;
const INVENTED_FAINTEST: f64 = 13.0;
/// Pixels per zijde van een nevelbeeld.
const GLOW_SIZE: usize = 1400;
/// Zoveel plekken blijven in het geheugen.
const KEEP: usize = 4;
/// Langste wachttijd op hemelfoto's van het net, één keer per plek.
const FETCH_LIMIT: Duration = Duration::from_secs(20);
/// Waarde (zie `GLOW_MAG`) van het helderste deel van de foto: ongeveer magnitude 19 per
/// boogseconde².
const PHOTO_PEAK: f32 = 14.0;

/// Verzonnen sterren voor de oefenhemel zolang de sterrencatalogus niet is opgehaald. Anders dan
/// [`crate::SimCatalog`] net zo dicht en helder als de echte hemel: op een opname van een paar
/// seconden met een groot stelsel in beeld staan er genoeg om op te lossen.
#[derive(Debug, Clone, Copy, Default)]
pub struct InventedCatalog;

impl StarCatalog for InventedCatalog {
    fn stars_in_cone_at(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
        _epoch_year: f64,
    ) -> Result<Vec<CatalogStar>, SolveError> {
        Ok(field_stars(
            ra_deg,
            dec_deg,
            radius_deg,
            0x6f65_6665_6e65_6e21,
            INVENTED_PER_SQ_DEG,
            INVENTED_FAINTEST,
        )
        .into_iter()
        .filter(|s| s.mag <= mag_limit)
        .map(|s| CatalogStar {
            ra_deg: s.ra_deg,
            dec_deg: s.dec_deg,
            mag: s.mag as f32,
        })
        .collect())
    }

    fn faintest_mag(&self) -> f64 {
        INVENTED_FAINTEST
    }

    fn name(&self) -> String {
        "oefenhemel".into()
    }
}

/// Waar de nevels van een plek vandaan komen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlowSource {
    /// De hemelfoto (DSS2).
    Photo,
    /// Zelf getekend uit de objectcatalogus.
    Drawn,
}

/// Sleutel van een plek: middelpunt op een raster en de straal, in honderdsten van graden.
type Key = (i64, i64, i64);

/// De hemel van de oefenmodus.
pub struct PracticeSky {
    catalog: Arc<dyn StarCatalog>,
    tiles: Option<Arc<TileCache>>,
    online: bool,
    made: Mutex<VecDeque<(Key, GlowSource, Arc<Glow>)>>,
}

impl PracticeSky {
    /// `tiles`: de cache met hemelfoto's (`None`: altijd zelf tekenen); `online`: ontbrekende
    /// tegels mogen van het net komen.
    pub fn new(catalog: Arc<dyn StarCatalog>, tiles: Option<Arc<TileCache>>, online: bool) -> Self {
        Self {
            catalog,
            tiles,
            online,
            made: Mutex::new(VecDeque::new()),
        }
    }

    pub fn catalog(&self) -> &Arc<dyn StarCatalog> {
        &self.catalog
    }

    /// Bron van het laatst gemaakte nevelbeeld.
    pub fn last_source(&self) -> Option<GlowSource> {
        self.lock().back().map(|m| m.1)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<(Key, GlowSource, Arc<Glow>)>> {
        self.made.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn photo(&self, ra: f64, dec: f64, radius: f64) -> Option<Glow> {
        let cache = self.tiles.as_ref()?;
        let deg_per_px = 2.0 * radius / GLOW_SIZE as f64;
        let view = View::new(ra, dec, 1.0 / deg_per_px);
        let go = AtomicBool::new(false);
        let mut r = hips::render(cache, &view, GLOW_SIZE, GLOW_SIZE, 1.0, &go)?;
        if !r.missing.is_empty() && self.online {
            // hoogstens FETCH_LIMIT: daarna is de camera klaar met "uitlezen"
            let stop = AtomicBool::new(false);
            let done = AtomicBool::new(false);
            std::thread::scope(|s| {
                s.spawn(|| {
                    let end = std::time::Instant::now() + FETCH_LIMIT;
                    while !done.load(Ordering::Relaxed) && std::time::Instant::now() < end {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    stop.store(true, Ordering::Relaxed);
                });
                hips::fetch_many(cache, &r.missing, 6, &stop, &|_, _| {});
                done.store(true, Ordering::Relaxed);
            });
            r = hips::render(cache, &view, GLOW_SIZE, GLOW_SIZE, 1.0, &go)?;
        }
        // grovere tegels mogen een paar gaten vullen, maar niet het hele beeld dragen
        if r.missing.len() > 2 || r.rgba.as_chunks::<4>().0.iter().any(|p| p[3] == 0) {
            return None;
        }
        Some(Glow {
            ra_deg: ra,
            dec_deg: dec,
            size: GLOW_SIZE,
            deg_per_px,
            rgb: photo_to_glow(&r.rgba, GLOW_SIZE),
        })
    }
}

impl SimSky for PracticeSky {
    fn stars(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Vec<SimStar> {
        let limit = self.catalog.faintest_mag();
        let mut out: Vec<SimStar> = self
            .catalog
            .stars_in_cone(ra_deg, dec_deg, radius_deg, limit)
            .unwrap_or_default()
            .into_iter()
            .map(|s| SimStar {
                ra_deg: s.ra_deg,
                dec_deg: s.dec_deg,
                mag: s.mag as f64,
                bv: colour_of(s.ra_deg, s.dec_deg),
            })
            .collect();
        out.extend(cluster_stars(ra_deg, dec_deg, radius_deg, limit));
        let b = galactic_latitude(ra_deg, dec_deg);
        let density = FILL_PER_SQ_DEG * (0.125 + 0.875 * (-b.abs() / 14.0).exp());
        out.extend(
            field_stars(
                ra_deg,
                dec_deg,
                radius_deg,
                0x7a77_616b_6b65,
                density,
                FILL_FAINTEST,
            )
            .into_iter()
            .filter(|s| s.mag > limit),
        );
        out.sort_by(|a, b| a.mag.total_cmp(&b.mag));
        out
    }

    fn glow(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Option<Arc<Glow>> {
        // op een raster van een kwart graad: kleine verschuivingen (dither, centreren) delen
        // hetzelfde beeld
        const GRID: f64 = 0.25;
        let dec = ((dec_deg / GRID).round() * GRID).clamp(-90.0, 90.0);
        let ra_step = GRID / dec.to_radians().cos().max(0.02);
        let ra = ((ra_deg / ra_step).round() * ra_step).rem_euclid(360.0);
        let radius = ((radius_deg + 0.75 * GRID) * 20.0).ceil() / 20.0;
        let q = |v: f64| (v * 100.0).round() as i64;
        let key = (q(ra), q(dec), q(radius));
        // het slot blijft dicht tijdens het maken: twee opnames van dezelfde plek maken hem één
        // keer
        let mut made = self.lock();
        if let Some(i) = made.iter().position(|m| m.0 == key) {
            let m = made.remove(i)?;
            let g = m.2.clone();
            made.push_back(m);
            return Some(g);
        }
        let (src, g) = match self.photo(ra, dec, radius) {
            Some(g) => (GlowSource::Photo, g),
            None => (GlowSource::Drawn, draw(ra, dec, radius)),
        };
        let g = Arc::new(g);
        made.push_back((key, src, g.clone()));
        while made.len() > KEEP {
            made.pop_front();
        }
        Some(g)
    }
}

/// Een vaste kleurindex bij een sterpositie (de catalogus kent geen kleuren).
fn colour_of(ra: f64, dec: f64) -> f64 {
    let h = hash((ra * 1e5) as i64, (dec * 1e5) as i64, 7);
    // de meeste sterren tussen wit en geel, een staart naar rood
    -0.1 + 0.9 * h + 0.9 * h.powi(6)
}

/// Galactische breedte (graden) van een plek in J2000.
fn galactic_latitude(ra: f64, dec: f64) -> f64 {
    let (gr, gd) = (192.859_48f64.to_radians(), 27.128_25f64.to_radians());
    let (a, d) = (ra.to_radians(), dec.to_radians());
    (d.sin() * gd.sin() + d.cos() * gd.cos() * (a - gr).cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees()
}

// ───────────────────────────── Van foto naar nevels ─────────────────────────────

/// Maak van een hemelfoto de helderheid van de nevels: sterren wegfilteren (openen: eerst het
/// minimum, dan het maximum in een venster), licht gladstrijken, de achtergrond eraf en de
/// gammakromme van de foto terugrekenen.
fn photo_to_glow(rgba: &[u8], n: usize) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; n * n];
    for c in 0..3 {
        let mut a: Vec<f32> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p[c] as f32 / 255.0)
            .collect();
        let r = 3;
        a = extreme(&a, n, r, f32::min);
        a = extreme(&a, n, r, f32::max);
        a = blur(&a, n, 2);
        // de achtergrond is het donkerste deel; bij een nevel die alles vult is dat te streng,
        // dus nooit hoger dan een kwart van de schaal
        let mut s: Vec<f32> = a.iter().step_by(37).copied().collect();
        s.sort_by(f32::total_cmp);
        let bg = s[s.len() / 10].min(0.25);
        for (o, v) in out.iter_mut().zip(&a) {
            let x = ((v - bg) / (1.0 - bg)).max(0.0);
            o[c] = x * x * PHOTO_PEAK;
        }
    }
    out
}

/// Minimum of maximum in een vierkant van `2r + 1` pixels, eerst langs de rijen, dan de
/// kolommen.
fn extreme(a: &[f32], n: usize, r: usize, f: fn(f32, f32) -> f32) -> Vec<f32> {
    let pass = |src: &[f32], step: usize, line: usize| {
        let mut dst = vec![0f32; n * n];
        for l in 0..n {
            for i in 0..n {
                let (lo, hi) = (i.saturating_sub(r), (i + r).min(n - 1));
                dst[l * line + i * step] = (lo..=hi)
                    .map(|k| src[l * line + k * step])
                    .reduce(f)
                    .unwrap_or(0.0);
            }
        }
        dst
    };
    let rows = pass(a, 1, n);
    pass(&rows, n, 1)
}

/// Twee keer een lopend gemiddelde over `2r + 1` pixels per as (bijna een Gauss).
fn blur(a: &[f32], n: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], step: usize, line: usize| {
        let mut dst = vec![0f32; n * n];
        for l in 0..n {
            for i in 0..n {
                let (lo, hi) = (i.saturating_sub(r), (i + r).min(n - 1));
                let s: f32 = (lo..=hi).map(|k| src[l * line + k * step]).sum();
                dst[l * line + i * step] = s / (hi - lo + 1) as f32;
            }
        }
        dst
    };
    let mut b = a.to_vec();
    for _ in 0..2 {
        b = pass(&b, 1, n);
        b = pass(&b, n, 1);
    }
    b
}

// ───────────────────────────── Zelf tekenen ─────────────────────────────

/// Getal in [0, 1) dat vast bij (a, b, zaad) hoort.
fn hash(a: i64, b: i64, seed: u64) -> f64 {
    let mut z = (a as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(seed.wrapping_mul(0x1656_67B1_9E37_79F9));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// Vloeiende ruis (vijf lagen) rond 0,5; `x` en `y` in eenheden van de grootste vlekken.
fn noise(x: f64, y: f64, seed: u64) -> f64 {
    let layer = |x: f64, y: f64, s: u64| {
        let (ix, iy) = (x.floor(), y.floor());
        let ease = |t: f64| t * t * (3.0 - 2.0 * t);
        let (fx, fy) = (ease(x - ix), ease(y - iy));
        let (i, j) = (ix as i64, iy as i64);
        let top = hash(i, j, s) * (1.0 - fx) + hash(i + 1, j, s) * fx;
        let bot = hash(i, j + 1, s) * (1.0 - fx) + hash(i + 1, j + 1, s) * fx;
        top * (1.0 - fy) + bot * fy
    };
    let (mut v, mut amp, mut f, mut sum) = (0.0, 1.0, 1.0, 0.0);
    for k in 0..5 {
        v += amp * layer(x * f, y * f, seed + k);
        sum += amp;
        amp *= 0.55;
        f *= 2.1;
    }
    v / sum
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shape {
    Galaxy,
    Emission,
    Reflection,
    Remnant,
    Planetary,
    Globular,
    Open,
    Nothing,
}

fn shape_of(kind: &str) -> Shape {
    let k = kind.to_lowercase();
    if k.contains("stelsel") {
        Shape::Galaxy
    } else if k.contains("planetaire") {
        Shape::Planetary
    } else if k.contains("supernova") {
        Shape::Remnant
    } else if k.contains("bolhoop") {
        Shape::Globular
    } else if k.contains("reflectie") {
        Shape::Reflection
    } else if k.contains("donkere") {
        Shape::Nothing
    } else if k.contains("nevel") || k.contains("hii") {
        Shape::Emission
    } else if k.contains("hoop") {
        Shape::Open
    } else {
        Shape::Nothing
    }
}

/// Objecten die (deels) binnen `radius` graden liggen: de doelen van de app en de grotere
/// objecten uit de zoekcatalogus, zonder dubbele.
fn objects_near(ra: f64, dec: f64, radius: f64) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    let all = objects::targets()
        .iter()
        .chain(objects::search_objects().iter().map(|f| &f.target));
    for t in all {
        if t.size_w <= 0.0 || (t.dec_d - dec).abs() > radius + t.size_w / 60.0 {
            continue;
        }
        let d = sep(ra, dec, t.ra_h * 15.0, t.dec_d);
        if d > radius + t.size_w / 120.0 {
            continue;
        }
        let dup = out.iter().any(|o| {
            o.name == t.name
                || (sep(o.ra_h * 15.0, o.dec_d, t.ra_h * 15.0, t.dec_d) * 60.0
                    < 0.25 * o.size_w.max(t.size_w)
                    && shape_of(&o.kind) == shape_of(&t.kind))
        });
        if !dup {
            out.push(t.clone());
        }
    }
    out
}

fn sep(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    crate::coords::separation_deg(ra1, dec1, ra2, dec2)
}

/// Extra sterren van open sterrenhopen en bolhopen die onder de grens van de catalogus vallen.
fn cluster_stars(ra: f64, dec: f64, radius: f64, limit: f64) -> Vec<SimStar> {
    let mut out = Vec::new();
    for t in objects_near(ra, dec, radius) {
        let (n, tight) = match shape_of(&t.kind) {
            Shape::Globular => (900, 3.0),
            Shape::Open => (120, 1.2),
            _ => continue,
        };
        let (r0, seed) = (t.size_w / 120.0, (t.ra_h * 1e4) as u64);
        for i in 0..n {
            let h = |k: i64| hash(i, k, seed);
            let r = r0 * h(1).powf(tight * 0.5 + 0.5);
            let a = std::f64::consts::TAU * h(2);
            let (ra2, dec2) =
                nachtwacht_core::sky::deproject(t.ra_h * 15.0, t.dec_d, r * a.cos(), r * a.sin());
            out.push(SimStar {
                ra_deg: ra2,
                dec_deg: dec2,
                mag: limit + 0.3 + (FILL_FAINTEST - limit).max(1.0) * h(3).powf(0.5),
                bv: 0.3 + 0.9 * h(4),
            });
        }
    }
    out
}

/// Positiehoek (graden, noord over oost) van de lange as van bekende stelsels, afgerond.
/// Wie zonder internet leert kadreren, ziet ze dan liggen zoals aan de echte hemel.
fn position_angle(name: &str) -> Option<f64> {
    Some(match name {
        "M31" => 35.0,
        "M33" => 23.0,
        "M51" => 163.0,
        "M63" => 105.0,
        "M64" => 115.0,
        "M65" => 174.0,
        "M66" => 173.0,
        "M81" => 157.0,
        "M82" => 65.0,
        "M104" => 90.0,
        "M106" => 150.0,
        "M110" => 170.0,
        "NGC 253" => 52.0,
        "NGC 891" => 22.0,
        "NGC 3628" => 104.0,
        "NGC 4565" => 136.0,
        _ => return None,
    })
}

/// Teken de objecten rond een plek.
fn draw(ra: f64, dec: f64, radius: f64) -> Glow {
    let n = GLOW_SIZE;
    let deg_per_px = 2.0 * radius / n as f64;
    let mut rgb = vec![[0f32; 3]; n * n];
    let mid = n as f64 / 2.0 - 0.5;
    for t in objects_near(ra, dec, radius) {
        let shape = shape_of(&t.kind);
        if matches!(shape, Shape::Nothing | Shape::Open) {
            continue;
        }
        let (xi, eta) = nachtwacht_core::sky::gnomonic(ra, dec, t.ra_h * 15.0, t.dec_d);
        let (cx, cy) = (mid - xi / deg_per_px, mid - eta / deg_per_px);
        // halve assen in pixels
        let a = (t.size_w / 120.0 / deg_per_px).max(1.0);
        let b = (t.size_h / 120.0 / deg_per_px).clamp(0.2 * a, a);
        let seed = ((t.ra_h * 1e4) as u64) ^ ((t.dec_d * 1e3) as i64 as u64);
        // de lange as wijst onder de positiehoek: vanaf noord (boven) naar oost (links)
        let pa = position_angle(&t.name)
            .map_or(std::f64::consts::PI * hash(1, 1, seed), f64::to_radians);
        let (cos, sin) = pa.sin_cos();
        // gemiddelde oppervlaktehelderheid uit magnitude en grootte
        let area = std::f64::consts::PI * a * b * (deg_per_px * 3600.0).powi(2);
        let mag = if t.mag < 30.0 { t.mag } else { 10.0 };
        let mean = 10f64.powf(-0.4 * (mag + 2.5 * area.log10() - 22.0));
        let mean = mean.clamp(0.25, 60.0);
        let reach = 1.35 * a;
        let lo = |c: f64| (c - reach).floor().max(0.0) as usize;
        let hi = |c: f64| ((c + reach).ceil().max(-1.0) + 1.0).min(n as f64) as usize;
        for y in lo(cy)..hi(cy) {
            for x in lo(cx)..hi(cx) {
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                // in het stelsel van het object, 1 = de rand
                let u = (dx * cos + dy * sin) / a;
                let v = (-dx * sin + dy * cos) / b;
                let r = u.hypot(v);
                if r > 1.35 {
                    continue;
                }
                let px = &mut rgb[y * n + x];
                for (o, c) in px.iter_mut().zip(colour(shape, u, v, r, seed)) {
                    *o += (c * mean) as f32;
                }
            }
        }
    }
    Glow {
        ra_deg: ra,
        dec_deg: dec,
        size: n,
        deg_per_px,
        rgb,
    }
}

/// Helderheid per kanaal op een plek in een object (`r` = 1 is de rand); gemiddeld rond 1.
fn colour(shape: Shape, u: f64, v: f64, r: f64, seed: u64) -> [f64; 3] {
    // naar de rand toe zacht naar nul
    let edge = ((1.35 - r) / 0.5).clamp(0.0, 1.0);
    let edge = edge * edge * (3.0 - 2.0 * edge);
    match shape {
        Shape::Galaxy => {
            let core = 9.0 * (-r / 0.09).exp();
            let turn = v.atan2(u) * 2.0 - 5.5 * (r + 0.05).ln();
            let arms = 0.55 + 0.45 * turn.cos();
            let dust = 0.6 + 0.8 * noise(6.0 * u, 6.0 * v, seed);
            let disk = 3.2 * (-r / 0.33).exp() * arms * dust;
            [
                (core + 0.9 * disk) * edge,
                (0.85 * core + 0.95 * disk) * edge,
                (0.6 * core + 1.15 * disk) * edge,
            ]
        }
        Shape::Emission => {
            let cloud = noise(2.6 * u + 5.0, 2.6 * v, seed);
            let lanes = noise(5.0 * u, 5.0 * v + 9.0, seed + 40);
            let body = ((cloud - 0.32).max(0.0) * 3.4).powf(1.6) * (1.0 - r * r * 0.6).max(0.0);
            let i = (body * (0.35 + 1.3 * lanes) + 3.0 * (-r * r / 0.03).exp()) * edge;
            let hot = (-r * r / 0.12).exp();
            [1.7 * i, (0.45 + 0.5 * hot) * i, (0.6 + 0.5 * hot) * i]
        }
        Shape::Reflection => {
            let i = (2.5 * (-r / 0.3).exp()) * (0.5 + noise(3.0 * u, 3.0 * v, seed)) * edge;
            [0.6 * i, 0.9 * i, 1.6 * i]
        }
        Shape::Remnant => {
            // dunne slierten: de ruis dicht bij zijn midden
            let f = noise(3.0 * u, 3.0 * v, seed) - 0.5;
            let wisps = (-(f * f) / 0.000_9).exp();
            let g = noise(3.0 * u + 0.12, 3.0 * v, seed) - 0.5;
            let teal = (-(g * g) / 0.000_9).exp();
            let shell = (-(r - 0.8).powi(2) / 0.08).exp() + 0.15;
            [
                4.0 * wisps * shell * edge,
                2.6 * teal * shell * edge,
                2.9 * teal * shell * edge,
            ]
        }
        Shape::Planetary => {
            let ring = (-(r - 0.62).powi(2) / 0.03).exp();
            let fill = 0.7 * (-r * r / 0.4).exp();
            let outer = (-(r - 0.85).powi(2) / 0.02).exp();
            [
                (1.8 * outer + 0.6 * ring) * edge,
                (1.8 * ring + fill) * edge,
                (1.7 * ring + 1.2 * fill) * edge,
            ]
        }
        Shape::Globular => {
            let i = 5.0 / (1.0 + (r / 0.12).powi(2)).powf(1.3) * edge;
            [1.05 * i, i, 0.85 * i]
        }
        Shape::Open | Shape::Nothing => [0.0; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SimCatalog;

    fn sky() -> PracticeSky {
        PracticeSky::new(Arc::new(SimCatalog), None, false)
    }

    fn target(name: &str) -> &'static Target {
        objects::by_name(name).unwrap()
    }

    /// Helderheid (som van de kanalen) op een plek aan de hemel.
    fn at(g: &Glow, ra: f64, dec: f64) -> f32 {
        let (xi, eta) = nachtwacht_core::sky::gnomonic(g.ra_deg, g.dec_deg, ra, dec);
        let mid = g.size as f64 / 2.0 - 0.5;
        let (x, y) = (mid - xi / g.deg_per_px, mid - eta / g.deg_per_px);
        g.rgb[y.round() as usize * g.size + x.round() as usize]
            .iter()
            .sum()
    }

    #[test]
    fn andromeda_lies_at_its_real_angle() {
        let t = target("M31");
        let (ra, dec) = (t.ra_h * 15.0, t.dec_d);
        let g = draw(ra, dec, 2.0);
        let towards = |pa: f64| {
            let (s, c) = pa.to_radians().sin_cos();
            let (r, d) = nachtwacht_core::sky::deproject(ra, dec, 0.9 * s, 0.9 * c);
            at(&g, r, d)
        };
        // langs de lange as (35° van noord naar oost) is er licht, dwars erop niet
        for pa in [35.0, 215.0] {
            assert!(towards(pa) > 3.0 * towards(pa + 90.0) + 0.01, "{pa}");
        }
    }

    #[test]
    fn every_target_kind_has_a_shape() {
        for t in objects::targets() {
            let s = shape_of(&t.kind);
            assert!(
                s != Shape::Nothing || t.kind.contains("Donkere"),
                "{}: {}",
                t.name,
                t.kind
            );
        }
    }

    #[test]
    fn drawn_objects_sit_at_their_catalogue_position() {
        let s = sky();
        for name in ["M42", "M31", "M51", "M57", "M13"] {
            let t = target(name);
            let (ra, dec) = (t.ra_h * 15.0, t.dec_d);
            // iets naast het doel gericht, zoals na een dither
            let g = s.glow(ra + 0.3, dec - 0.2, 1.7).unwrap();
            assert_eq!(s.last_source(), Some(GlowSource::Drawn));
            let on = at(&g, ra, dec);
            let off = at(&g, ra, dec + 1.6 * t.size_w / 120.0 + 0.05);
            assert!(on > 0.5 && on > 3.0 * off, "{name}: {on} tegen {off}");
        }
    }

    #[test]
    fn nearby_pointings_share_one_picture() {
        let s = sky();
        let a = s.glow(83.80, -5.40, 1.7).unwrap();
        let b = s.glow(83.81, -5.39, 1.7).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert!(!Arc::ptr_eq(&a, &s.glow(120.0, 40.0, 1.7).unwrap()));
        // het beeld is ruim genoeg voor de hele kegel, ook naast het raster
        assert!(a.deg_per_px * a.size as f64 / 2.0 >= 1.7 + 0.125);
    }

    #[test]
    fn catalogue_stars_stay_and_filling_is_fainter() {
        let s = sky();
        let (ra, dec) = (83.8, -5.4);
        let cat = SimCatalog.stars_in_cone(ra, dec, 1.0, 14.0).unwrap();
        let all = s.stars(ra, dec, 1.0);
        assert!(all.len() > cat.len());
        assert!(all.windows(2).all(|w| w[0].mag <= w[1].mag));
        // de helderste sterren zijn precies die van de catalogus: het oplossen klopt dus
        for (a, c) in all.iter().zip(&cat).take(50) {
            assert_eq!((a.ra_deg, a.dec_deg), (c.ra_deg, c.dec_deg));
        }
        // meer sterren in de Melkweg dan bij de galactische pool
        let plane = s.stars(300.0, 35.0, 1.0).len();
        let pole = s.stars(192.9, 27.1, 1.0).len();
        assert!(plane > 2 * pole, "{plane} {pole}");
    }

    #[test]
    fn photo_conversion_drops_stars_and_keeps_nebulae() {
        let n = 120;
        let mut px = vec![0u8; n * n * 4];
        for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = ((i % n) as f64, (i / n) as f64);
            let nebula = 120.0 * (-((x - 80.0).powi(2) + (y - 80.0).powi(2)) / 300.0).exp();
            let star = if (x - 30.0).hypot(y - 30.0) < 2.5 {
                220.0
            } else {
                0.0
            };
            let v = (20.0 + nebula + star).min(255.0) as u8;
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let g = photo_to_glow(&px, n);
        assert!(g[30 * n + 30][1] < 0.05, "ster: {}", g[30 * n + 30][1]);
        assert!(g[80 * n + 80][1] > 1.2, "nevel: {}", g[80 * n + 80][1]);
        assert!(g[5 * n + 110][1] < 0.05);
    }
}
