//! Synthetische sterrencatalogus van de simulator, en de kleine rekenhulpen die de simulator
//! deelt (eigen toevalsgenerator, foutfunctie).
//!
//! De hemel is verdeeld in cellen van gelijke oppervlakte: 720 banden die even hoog zijn in
//! sin(declinatie) (dus elk even groot), elk in 57 vakjes in rechte klimming. Eén cel is ongeveer
//! één vierkante graad. De sterren in een cel volgen uit een hash van het celnummer, dus dezelfde
//! vraag geeft altijd dezelfde sterren, zonder dat er een bestand nodig is. Doordat de cellen even
//! groot zijn en de posities binnen een cel gelijkmatig in (sin δ, α) liggen, is de dichtheid
//! overal gelijk, ook bij de polen.
//!
//! Helderheden volgen een eenvoudige telwet: per magnitude zwakker ongeveer 2,8 keer zoveel
//! sterren, tot magnitude [`FAINTEST_MAG`]. Met [`STARS_PER_SQ_DEG`] = 60 staan er in een
//! beeldveld van 2,8° × 1,9° (Canon 6D op 731 mm) gemiddeld zo'n 320 sterren.

use std::f64::consts::PI;

/// Een ster uit de synthetische catalogus. Posities in J2000, graden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimStar {
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Visuele magnitude.
    pub mag: f64,
    /// Kleurindex B−V (blauw ≈ 0, zonachtig ≈ 0,65, rood > 1,2).
    pub bv: f64,
}

/// Zwakste ster in de catalogus.
pub const FAINTEST_MAG: f64 = 14.0;
/// Helderste ster in de catalogus (helderder wordt afgekapt).
pub const BRIGHTEST_MAG: f64 = 0.0;
/// Gemiddeld aantal sterren tot [`FAINTEST_MAG`] per vierkante graad.
pub const STARS_PER_SQ_DEG: f64 = 60.0;
/// log10 van de groei per magnitude (2,8×).
const MAG_SLOPE: f64 = 0.447;
const BANDS: usize = 720;
const CELLS_PER_BAND: usize = 57;
const CATALOG_SEED: u64 = 0x4e69_6768_7467_617a;

/// Alle sterren binnen `radius_deg` van (`ra_deg`, `dec_deg`) (J2000, graden), gesorteerd van
/// helder naar zwak. Altijd dezelfde uitkomst voor dezelfde vraag; een latere plate solver kan
/// deze functie in tests als catalogus gebruiken.
pub fn stars_in_cone(ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Vec<SimStar> {
    field_stars(
        ra_deg,
        dec_deg,
        radius_deg,
        CATALOG_SEED,
        STARS_PER_SQ_DEG,
        FAINTEST_MAG,
    )
}

/// Als [`stars_in_cone`], met een eigen zaad, dichtheid (sterren per vierkante graad) en
/// zwakste magnitude: vulling van een echt sterveld onder de grens van de catalogus.
pub fn field_stars(
    ra_deg: f64,
    dec_deg: f64,
    radius_deg: f64,
    seed: u64,
    per_sq_deg: f64,
    faintest: f64,
) -> Vec<SimStar> {
    let r = radius_deg.clamp(0.0, 180.0);
    let (ra0, dec0) = (ra_deg.rem_euclid(360.0), dec_deg.clamp(-90.0, 90.0));
    let c = unit(ra0, dec0);
    let cos_r = (r * PI / 180.0).cos();
    let dz = 2.0 / BANDS as f64;
    let z_lo = ((dec0 - r).max(-90.0) * PI / 180.0).sin();
    let z_hi = ((dec0 + r).min(90.0) * PI / 180.0).sin();
    let b0 = (((z_lo + 1.0) / dz).floor() as isize).clamp(0, BANDS as isize - 1) as usize;
    let b1 = (((z_hi + 1.0) / dz).floor() as isize).clamp(0, BANDS as isize - 1) as usize;
    let w = 360.0 / CELLS_PER_BAND as f64;
    // halve breedte in rechte klimming; pool binnen de kegel: alles
    let pole_inside = dec0 + r >= 90.0 || dec0 - r <= -90.0;
    let half = if pole_inside {
        180.0
    } else {
        let s = (r * PI / 180.0).sin() / (dec0 * PI / 180.0).cos();
        if s >= 1.0 {
            180.0
        } else {
            s.asin() * 180.0 / PI
        }
    };
    let cells: Vec<usize> = if half >= 179.0 {
        (0..CELLS_PER_BAND).collect()
    } else {
        let c0 = ((ra0 - half) / w).floor() as isize;
        let c1 = ((ra0 + half) / w).floor() as isize;
        let mut v: Vec<usize> = (c0..=c1)
            .map(|i| i.rem_euclid(CELLS_PER_BAND as isize) as usize)
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut out = Vec::new();
    for b in b0..=b1 {
        for &cell in &cells {
            for s in cell_stars(b, cell, seed, per_sq_deg, faintest) {
                let u = unit(s.ra_deg, s.dec_deg);
                if u[0] * c[0] + u[1] * c[1] + u[2] * c[2] >= cos_r {
                    out.push(s);
                }
            }
        }
    }
    out.sort_by(|a, b| a.mag.total_cmp(&b.mag));
    out
}

fn unit(ra_deg: f64, dec_deg: f64) -> [f64; 3] {
    let (a, d) = (ra_deg * PI / 180.0, dec_deg * PI / 180.0);
    [d.cos() * a.cos(), d.cos() * a.sin(), d.sin()]
}

/// De sterren van één cel.
fn cell_stars(band: usize, cell: usize, seed: u64, per_sq_deg: f64, faintest: f64) -> Vec<SimStar> {
    let dz = 2.0 / BANDS as f64;
    let w = 360.0 / CELLS_PER_BAND as f64;
    let area_sq_deg = 41_252.96 / (BANDS * CELLS_PER_BAND) as f64;
    let mean = per_sq_deg * area_sq_deg;
    let mut rng = Rng::new(
        seed ^ ((band * CELLS_PER_BAND + cell) as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15),
    );
    // Poisson benaderd met een normale verdeling (gemiddelde ~60)
    let n = (mean + mean.sqrt() * rng.gauss()).round().max(0.0) as usize;
    let z0 = -1.0 + band as f64 * dz;
    let a0 = cell as f64 * w;
    (0..n)
        .map(|_| {
            let z = (z0 + rng.f64() * dz).clamp(-1.0, 1.0);
            let ra = a0 + rng.f64() * w;
            let mag = (faintest + rng.f64_open().log10() / MAG_SLOPE).max(BRIGHTEST_MAG);
            let bv = (0.65 + 0.4 * rng.gauss()).clamp(-0.3, 2.0);
            SimStar {
                ra_deg: ra,
                dec_deg: z.asin() * 180.0 / PI,
                mag,
                bv,
            }
        })
        .collect()
}

/// Kleine, snelle toevalsgenerator (SplitMix64): deterministisch en zonder afhankelijkheden.
#[derive(Debug, Clone)]
pub(crate) struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        mix(self.0)
    }

    /// Gelijkmatig in [0, 1).
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Gelijkmatig in (0, 1].
    pub fn f64_open(&mut self) -> f64 {
        1.0 - self.f64()
    }

    /// Normaal verdeeld (Box-Muller).
    pub fn gauss(&mut self) -> f64 {
        let u = self.f64_open();
        let v = self.f64();
        (-2.0 * u.ln()).sqrt() * (2.0 * PI * v).cos()
    }
}

/// Menger van SplitMix64; ook bruikbaar als hash.
pub(crate) fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Foutfunctie (Abramowitz & Stegun 7.1.26, fout < 1,5e-7).
pub(crate) fn erf(x: f64) -> f64 {
    let s = x.signum();
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-x * x).exp();
    s * y
}
