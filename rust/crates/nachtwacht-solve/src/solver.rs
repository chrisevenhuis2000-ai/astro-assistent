//! Het oplossen: welke plek aan de hemel past bij deze sterren?
//!
//! Eigen ontwerp (clean-room; bronnen in `docs/nightgazer/algoritmen.md`):
//! 1. **Sterren kiezen.** De helderste sterren van het beeld, ontdubbeld; daaruit een
//!    gelijkmatige selectie: een ster blijft als hoogstens één helderdere ster binnen een
//!    vaste straal ligt. Dat hangt niet af van draaiing of spiegeling, dus de catalogus kiest
//!    met dezelfde regel (straal × pixelschaal) grotendeels dezelfde sterren.
//! 2. **Vierhoeken** (zie [`crate::quad`]) uit die sterren, met codes die niet veranderen bij
//!    verschuiven, draaien en schalen; van het beeld ook de gespiegelde codes. Ze gaan in een
//!    index met een tolerantie.
//! 3. **Vakken aan de hemel.** De hemel wordt bedekt met vakken (rond punten van een
//!    Fibonacci-rooster); per vak worden de catalogussterren gnomonisch geprojecteerd rond het
//!    midden van het vak, op dezelfde manier geselecteerd en tot vierhoeken gemaakt. Met een
//!    geschatte positie eerst het vak rond die positie, daarna vakken op volgorde van afstand
//!    (naar buiten); zonder positie of als dat niets oplevert (blind) de hele hemel.
//! 4. **Hypothesen.** Elke catalogusvierhoek met een passende beeldcode (en een passende
//!    schaal, als die bekend is) geeft een gelijkvormigheidstransformatie beeld → hemel. Die
//!    wordt getoetst door de catalogussterren in het beeld te projecteren en te tellen hoeveel
//!    er op een beeldster vallen; de kans dat dat toeval is, volgt uit een Poissonverdeling.
//! 5. **Verfijnen.** Bij een geslaagde toets: herhaaldelijk koppelen en een affiene afbeelding
//!    op het raakvlak rond het beeldmidden passen (kleinste kwadraten, uitschieters weg), met
//!    een steeds kleinere koppelstraal. Het resultaat is een TAN-WCS.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::catalog::{StarCatalog, J2000_YEAR};
use crate::coords::Offset;
use crate::quad::{self, ImageQuad, PointGrid, QuadIndex};
use crate::wcs::{radec, unit, Tangent, Wcs};
use crate::{CancelToken, SolveError};

/// Een gekoppeld paar: beeldpositie (pixels) en positie in een vlak aan de hemel.
type Pair = ((f64, f64), (f64, f64));

const ARCSEC_PER_RAD: f64 = 206_264.806_247_096_36;
/// Minder sterren dan dit: niet te doen.
pub const MIN_STARS: usize = 6;
/// Zoveel helderdere buren mag een gekozen ster hebben, plus één.
const KEEP: usize = 2;
/// Streefaantal gekozen sterren voor vierhoeken in het beeld.
const SEL_TARGET: f64 = 40.0;
const SEL_MAX: usize = 70;
/// Hoeveel sterren binnen een cirkel AB hoogstens meedoen als C of D.
const INNER_MAX: usize = 9;
/// Beeldsterren voor de eerste toets.
const N_VERIFY: usize = 150;

/// Een ster in het beeld: positie in pixels (0 = midden van de eerste pixel, y omlaag) en
/// helderheid (alleen de volgorde telt).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageStar {
    pub x: f64,
    pub y: f64,
    pub flux: f64,
}

impl From<&nachtwacht_imaging::stars::Star> for ImageStar {
    fn from(s: &nachtwacht_imaging::stars::Star) -> Self {
        Self {
            x: s.x as f64,
            y: s.y as f64,
            flux: s.flux as f64,
        }
    }
}

/// De sterren van één beeld en de afmetingen van dat beeld.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StarField {
    pub stars: Vec<ImageStar>,
    pub width: usize,
    pub height: usize,
}

/// Geschatte positie van het beeldmidden (J2000) en hoe ver de echte ernaast mag liggen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PositionHint {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub radius_deg: f64,
}

/// Geschatte pixelschaal met relatieve tolerantie (0,1 = 10 %).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScaleHint {
    pub arcsec_per_px: f64,
    pub tolerance: f64,
}

impl ScaleHint {
    pub fn new(arcsec_per_px: f64, tolerance: f64) -> Self {
        Self {
            arcsec_per_px,
            tolerance,
        }
    }

    /// Uit brandpuntsafstand (mm), pixelgrootte (µm) en binning; tolerantie 5 %.
    pub fn from_optics(focal_mm: f64, pixel_um: f64, binning: u32) -> Self {
        Self::new(
            206.264_806 * pixel_um * binning.max(1) as f64 / focal_mm.max(1e-6),
            0.05,
        )
    }

    pub fn with_tolerance(self, tolerance: f64) -> Self {
        Self { tolerance, ..self }
    }
}

/// Wat vooraf bekend is. Alles mag ontbreken (dan blind en met onbekende schaal: traag).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Hints {
    pub position: Option<PositionHint>,
    pub scale: Option<ScaleHint>,
}

/// Voortgang tijdens het zoeken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolveProgress {
    /// 0..1 over het hele zoekplan.
    pub fraction: f64,
    /// Doorzochte vakken.
    pub done: usize,
    pub total: usize,
    /// Bezig met de blinde zoektocht over de hele hemel.
    pub blind: bool,
}

/// Wordt aangeroepen (vanuit werkthreads) na elk doorzocht vak.
pub type ProgressFn = Arc<dyn Fn(&SolveProgress) + Send + Sync>;

/// Instellingen.
#[derive(Clone)]
pub struct SolveOptions {
    /// Hoogstens zoveel beeldsterren (helderste eerst).
    pub max_stars: usize,
    /// Daarna stoppen met [`SolveError::Timeout`].
    pub timeout: Duration,
    /// Na een vergeefse zoektocht rond de geschatte positie de hele hemel afzoeken.
    pub blind_fallback: bool,
    /// Beeld verkleinen voor het zoeken van sterren (1 = niet, 0 = automatisch: de lange
    /// zijde tot ≈ 3000 pixels, Bayer-beelden eerst als superpixels).
    pub downsample: usize,
    /// Epoche voor de eigenbeweging (Juliaans jaar); `None` = J2000.0.
    pub epoch_year: Option<f64>,
    /// Aantal threads (0 = zoals de rest van Nightgazer).
    pub threads: usize,
    pub cancel: CancelToken,
    pub progress: Option<ProgressFn>,
}

impl Default for SolveOptions {
    fn default() -> Self {
        Self {
            max_stars: 300,
            timeout: Duration::from_secs(60),
            blind_fallback: true,
            downsample: 0,
            epoch_year: None,
            threads: 0,
            cancel: CancelToken::new(),
            progress: None,
        }
    }
}

impl std::fmt::Debug for SolveOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SolveOptions")
            .field("max_stars", &self.max_stars)
            .field("timeout", &self.timeout)
            .field("blind_fallback", &self.blind_fallback)
            .field("downsample", &self.downsample)
            .field("epoch_year", &self.epoch_year)
            .field("threads", &self.threads)
            .field("progress", &self.progress.is_some())
            .finish()
    }
}

/// De oplossing.
#[derive(Debug, Clone, PartialEq)]
pub struct Solution {
    /// TAN-WCS met het raakpunt in het beeldmidden.
    pub wcs: Wcs,
    pub width: usize,
    pub height: usize,
    /// Beeldmidden, J2000, graden.
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Boogseconden per pixel.
    pub scale_arcsec: f64,
    /// Positiehoek van "boven" in het beeld, van noord via oost (0..360°).
    pub rotation_deg: f64,
    /// Beeld gespiegeld ten opzichte van de hemel.
    pub mirrored: bool,
    /// Veldgrootte in graden.
    pub field_width_deg: f64,
    pub field_height_deg: f64,
    /// Gekoppelde sterren in de laatste passing.
    pub matched: usize,
    /// Restafwijking (rms) van de gekoppelde sterren, boogseconden.
    pub rms_arcsec: f64,
    pub elapsed: Duration,
    /// Gevonden bij de blinde zoektocht (niet rond de geschatte positie).
    pub blind: bool,
    /// Doorzochte vakken.
    pub patches: usize,
}

impl Solution {
    pub fn pixel_to_sky(&self, x: f64, y: f64) -> (f64, f64) {
        self.wcs.pixel_to_sky(x, y)
    }

    pub fn sky_to_pixel(&self, ra_deg: f64, dec_deg: f64) -> Option<(f64, f64)> {
        self.wcs.sky_to_pixel(ra_deg, dec_deg)
    }

    /// Van het beeldmidden naar een doel (J2000): afstand en richting.
    pub fn offset_to(&self, ra_deg: f64, dec_deg: f64) -> Offset {
        crate::coords::offset((self.ra_deg, self.dec_deg), (ra_deg, dec_deg))
    }

    /// Beeldmidden als schijnbare plaats van de dag (wat een montering verwacht).
    pub fn center_jnow(&self, t: chrono::DateTime<chrono::Utc>) -> (f64, f64) {
        crate::coords::j2000_to_jnow(self.ra_deg, self.dec_deg, t)
    }

    /// FITS-sleutels: de WCS plus een paar toelichtende.
    pub fn fits_cards(&self) -> Vec<(String, String, String)> {
        let mut v = self.wcs.fits_cards();
        v.push((
            "PLTSOLVD".into(),
            "T".into(),
            "plate solved by Nightgazer".into(),
        ));
        v
    }

    fn from_wcs(wcs: Wcs, w: usize, h: usize) -> Self {
        let wcs = wcs.recentered(w, h);
        let s = wcs.scale_arcsec();
        Self {
            ra_deg: wcs.crval.0,
            dec_deg: wcs.crval.1,
            scale_arcsec: s,
            rotation_deg: wcs.rotation_deg(),
            mirrored: wcs.mirrored(),
            field_width_deg: w as f64 * s / 3600.0,
            field_height_deg: h as f64 * s / 3600.0,
            wcs,
            width: w,
            height: h,
            matched: 0,
            rms_arcsec: 0.0,
            elapsed: Duration::ZERO,
            blind: false,
            patches: 0,
        }
    }
}

/// Waarom een zoektocht stopte.
#[derive(Debug)]
enum Stop {
    Timeout,
    Cancelled,
    Error(SolveError),
}

impl From<SolveError> for Stop {
    fn from(e: SolveError) -> Self {
        Stop::Error(e)
    }
}

/// De beeldkant: gekozen sterren, vierhoeken en roosters om te koppelen.
struct ImageSide {
    w: f64,
    h: f64,
    /// Alle bruikbare sterren, helderste eerst.
    pts: Vec<(f64, f64)>,
    grid: PointGrid,
    /// De eerste N_VERIFY sterren.
    ver_pts: Vec<(f64, f64)>,
    ver_grid: PointGrid,
    index: QuadIndex,
    /// Koppelstraal voor de eerste toets (pixels).
    r_match: f64,
    r_select: f64,
    dmin: f64,
    dmax: f64,
}

/// Eén schaalbereik met de afmetingen die erbij horen.
#[derive(Debug, Clone, Copy)]
struct Band {
    s_lo: f64,
    s_hi: f64,
    s_mid: f64,
    cover_deg: f64,
    query_deg: f64,
}

/// Een gevonden en getoetste hypothese (nog niet verfijnd).
struct Found {
    sol: Solution,
}

/// De bijna-gelijkmatige punten van een Fibonacci-rooster op de bol, met onderlinge afstand
/// ≈ `spacing_deg`.
fn lattice(spacing_deg: f64) -> Vec<(f64, f64)> {
    let s = spacing_deg.to_radians();
    let n = ((4.0 * std::f64::consts::PI / (s * s)).ceil() as usize).max(12);
    let ga = std::f64::consts::PI * (3.0 - 5f64.sqrt());
    (0..n)
        .map(|i| {
            let z = 1.0 - (2.0 * i as f64 + 1.0) / n as f64;
            let ra = (i as f64 * ga).to_degrees().rem_euclid(360.0);
            (ra, z.asin().to_degrees())
        })
        .collect()
}

/// Roosterafstand bij een gewenste dekkingsstraal (zie de test `lattice_covers_the_sky`).
fn lattice_spacing(cover_deg: f64) -> f64 {
    cover_deg * 1.35
}

/// ln P(X ≥ n) voor X ~ Poisson(λ) (goed genoeg voor n > λ).
fn ln_poisson_tail(n: usize, lambda: f64) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let lambda = lambda.max(1e-12);
    let nf = n as f64;
    if lambda >= nf {
        return 0.0;
    }
    let ln_fact: f64 = (2..=n).map(|k| (k as f64).ln()).sum();
    let first = nf * lambda.ln() - lambda - ln_fact;
    first - (1.0 - lambda / (nf + 1.0)).ln()
}

/// Bruikbare sterren: eindig, in het beeld, ontdubbeld (binnen 1,5 px), helderste eerst.
fn clean(field: &StarField, max: usize) -> Vec<ImageStar> {
    let (w, h) = (field.width as f64, field.height as f64);
    let mut v: Vec<ImageStar> = field
        .stars
        .iter()
        .copied()
        .filter(|s| {
            s.x.is_finite()
                && s.y.is_finite()
                && s.flux.is_finite()
                && s.x >= -0.5
                && s.y >= -0.5
                && s.x <= w - 0.5
                && s.y <= h - 0.5
        })
        .collect();
    v.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    let pts: Vec<(f64, f64)> = v.iter().map(|s| (s.x, s.y)).collect();
    let grid = PointGrid::new(&pts, 2.0);
    let mut out = Vec::new();
    for (i, s) in v.iter().enumerate() {
        let mut dup = false;
        grid.within(&pts, s.x, s.y, 1.5, |k| dup |= k < i);
        if !dup {
            out.push(*s);
            if out.len() >= max.max(MIN_STARS) {
                break;
            }
        }
    }
    out
}

impl ImageSide {
    fn new(stars: &[ImageStar], w: usize, h: usize, tol: f64) -> Self {
        let (wf, hf) = (w as f64, h as f64);
        let pts: Vec<(f64, f64)> = stars.iter().map(|s| (s.x, s.y)).collect();
        let diag = wf.hypot(hf);
        let r_match = (0.004 * diag).clamp(2.5, 15.0);
        let grid = PointGrid::new(&pts, r_match);
        let ver_pts: Vec<(f64, f64)> = pts.iter().take(N_VERIFY).copied().collect();
        let ver_grid = PointGrid::new(&ver_pts, r_match);
        let r_select = (KEEP as f64 * wf * hf / (std::f64::consts::PI * SEL_TARGET)).sqrt();
        let short = wf.min(hf);
        let (dmin, dmax) = (0.12 * short, 0.8 * short);
        let sel = quad::select_uniform(&pts, r_select, KEEP, 2.0, SEL_MAX);
        let sel_pts: Vec<(f64, f64)> = sel.iter().map(|&i| pts[i]).collect();
        let mut index = QuadIndex::new(tol);
        quad::for_each_quad(&sel_pts, dmin, dmax, INNER_MAX, 0.03, |a, b, c, d| {
            let p = [sel_pts[a], sel_pts[b], sel_pts[c], sel_pts[d]];
            let ids = [sel[a], sel[b], sel[c], sel[d]].map(|i| i as u16);
            let ab = (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1) as f32;
            let code = quad::raw_code(p);
            for mirrored in [false, true] {
                let c = if mirrored {
                    [code[0], -code[1], code[2], -code[3]]
                } else {
                    code
                };
                for (v, sab, scd) in quad::variants(c, tol) {
                    let (mut a_, mut b_, mut c_, mut d_) = (ids[0], ids[1], ids[2], ids[3]);
                    if sab {
                        std::mem::swap(&mut a_, &mut b_);
                    }
                    if scd {
                        std::mem::swap(&mut c_, &mut d_);
                    }
                    index.push(ImageQuad {
                        stars: [a_, b_, c_, d_],
                        code: v.map(|x| x as f32),
                        mirrored,
                        ab,
                    });
                }
            }
            true
        });
        index.finish();
        Self {
            w: wf,
            h: hf,
            pts,
            grid,
            ver_pts,
            ver_grid,
            index,
            r_match,
            r_select,
            dmin,
            dmax,
        }
    }

    fn diag(&self) -> f64 {
        self.w.hypot(self.h)
    }
}

/// Schaalbereiken: één rond de opgegeven schaal, anders een reeks voor velden van 0,6° tot
/// 12° (diagonaal), de gangbare eerst.
fn bands(scale: Option<ScaleHint>, img: &ImageSide) -> Vec<Band> {
    let diag = img.diag();
    let make = |s_lo: f64, s_hi: f64| {
        let half_diag_deg = 0.5 * diag * s_hi / 3600.0;
        let cover_deg = (1.5 * half_diag_deg).clamp(1.0, 8.0);
        Band {
            s_lo,
            s_hi,
            s_mid: (s_lo * s_hi).sqrt(),
            cover_deg,
            query_deg: cover_deg + 1.02 * half_diag_deg + 0.05,
        }
    };
    match scale {
        Some(s) => {
            let t = s.tolerance.clamp(0.01, 0.5);
            vec![make(
                s.arcsec_per_px * (1.0 - t),
                s.arcsec_per_px * (1.0 + t),
            )]
        }
        None => {
            let s_min = 0.6 * 3600.0 / diag;
            let s_max = 12.0 * 3600.0 / diag;
            let ratio: f64 = 1.25;
            let n = ((s_max / s_min).ln() / ratio.ln()).ceil() as usize;
            let mut v: Vec<Band> = (0..n)
                .map(|i| {
                    let lo = s_min * ratio.powi(i as i32);
                    make(lo / 1.02, lo * ratio * 1.02)
                })
                .collect();
            // velden rond 2,5° eerst
            let typ = 2.5 * 3600.0 / diag;
            v.sort_by(|a, b| {
                (a.s_mid / typ)
                    .ln()
                    .abs()
                    .total_cmp(&(b.s_mid / typ).ln().abs())
            });
            v
        }
    }
}

/// Codetolerantie: meetfouten plus wat de stereografische projectie aan de rand van een vak
/// over de grootte van een vierhoek aan schaalverloop geeft (≈ tan(θ/2) × grootte).
fn code_tolerance(bands: &[Band], img: &ImageSide) -> f64 {
    let worst = bands
        .iter()
        .map(|b| {
            let quad = (img.dmax * b.s_hi / 3600.0).to_radians();
            (b.query_deg.to_radians() / 2.0).tan() * quad
        })
        .fold(0.0, f64::max);
    (0.008 + 1.2 * worst).clamp(0.008, 0.03)
}

struct Search<'a> {
    img: ImageSide,
    cat: &'a dyn StarCatalog,
    epoch: f64,
    mag_limit: f64,
    deadline: Instant,
    cancel: &'a CancelToken,
    timeout: Duration,
    scale_known: bool,
}

/// Een gelijkvormigheid: q = α·p + β (complex), p = (x, ±y).
#[derive(Debug, Clone, Copy)]
struct Similarity {
    a: (f64, f64),
    b: (f64, f64),
    mirrored: bool,
}

impl Similarity {
    #[inline]
    fn p(&self, x: f64, y: f64) -> (f64, f64) {
        (x, if self.mirrored { -y } else { y })
    }

    #[inline]
    fn fwd(&self, x: f64, y: f64) -> (f64, f64) {
        let p = self.p(x, y);
        (
            self.a.0 * p.0 - self.a.1 * p.1 + self.b.0,
            self.a.0 * p.1 + self.a.1 * p.0 + self.b.1,
        )
    }

    fn scale(&self) -> f64 {
        self.a.0.hypot(self.a.1)
    }

    /// Kleinste kwadraten uit puntparen (beeld p → vlak q).
    fn fit(p: &[(f64, f64)], q: &[(f64, f64)], mirrored: bool) -> Option<Self> {
        let n = p.len() as f64;
        let pp: Vec<(f64, f64)> = p
            .iter()
            .map(|&(x, y)| (x, if mirrored { -y } else { y }))
            .collect();
        let pm = pp
            .iter()
            .fold((0.0, 0.0), |s, v| (s.0 + v.0 / n, s.1 + v.1 / n));
        let qm = q
            .iter()
            .fold((0.0, 0.0), |s, v| (s.0 + v.0 / n, s.1 + v.1 / n));
        let (mut num_r, mut num_i, mut den) = (0.0, 0.0, 0.0);
        for (a, b) in pp.iter().zip(q) {
            let (px, py) = (a.0 - pm.0, a.1 - pm.1);
            let (qx, qy) = (b.0 - qm.0, b.1 - qm.1);
            // (q)·conj(p)
            num_r += qx * px + qy * py;
            num_i += qy * px - qx * py;
            den += px * px + py * py;
        }
        if den <= 0.0 {
            return None;
        }
        let a = (num_r / den, num_i / den);
        let b = (
            qm.0 - (a.0 * pm.0 - a.1 * pm.1),
            qm.1 - (a.0 * pm.1 + a.1 * pm.0),
        );
        Some(Self { a, b, mirrored })
    }
}

impl Search<'_> {
    fn check(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        if Instant::now() > self.deadline {
            return Err(Stop::Timeout);
        }
        Ok(())
    }

    /// Eén vak doorzoeken. `stop_at`: een ander vak met een lager nummer heeft al iets
    /// gevonden, dan heeft verder zoeken geen zin.
    fn patch(
        &self,
        band: &Band,
        centre: (f64, f64),
        my_idx: usize,
        found_idx: &AtomicUsize,
    ) -> Result<Option<Found>, Stop> {
        self.check()?;
        let stars = self.cat.stars_in_cone_at(
            centre.0,
            centre.1,
            band.query_deg,
            self.mag_limit,
            self.epoch,
        )?;
        if stars.len() < 4 {
            return Ok(None);
        }
        let tp = Tangent::new(centre.0, centre.1);
        // niet dieper dan nodig: per veldoppervlak een paar keer zoveel sterren als het beeld
        let img = &self.img;
        let field_area = img.w * img.h * (band.s_mid / 3600.0).powi(2);
        let patch_area = 2.0
            * std::f64::consts::PI
            * (1.0 - band.query_deg.to_radians().cos())
            * (180.0 / std::f64::consts::PI).powi(2);
        let per_field = (4 * img.pts.len()).clamp(200, 1000) as f64;
        let keep = (patch_area / field_area * per_field).ceil() as usize;
        // stereografisch vlak in boogseconden (oost, noord): hoekgetrouw, dus vierhoeken aan
        // de rand van het vak houden hun vorm
        let cat_pts: Vec<(f64, f64)> = stars
            .iter()
            .take(keep)
            .filter_map(|s| {
                tp.stereo_vec(unit(s.ra_deg, s.dec_deg))
                    .map(|(x, y)| (x * ARCSEC_PER_RAD, y * ARCSEC_PER_RAD))
            })
            .collect();
        let sel = quad::select_uniform(
            &cat_pts,
            img.r_select * band.s_mid,
            KEEP,
            2.0 * band.s_mid,
            usize::MAX,
        );
        let sel_pts: Vec<(f64, f64)> = sel.iter().map(|&i| cat_pts[i]).collect();
        let (dmin, dmax) = (img.dmin * band.s_lo * 0.97, img.dmax * band.s_hi * 1.03);
        let mut result: Result<Option<Found>, Stop> = Ok(None);
        let mut count = 0usize;
        let tol_scale = if self.scale_known { 0.0 } else { 0.02 };
        quad::for_each_quad(&sel_pts, dmin, dmax, INNER_MAX, 0.0, |a, b, c, d| {
            count += 1;
            if count.is_multiple_of(4096) {
                if let Err(e) = self.check() {
                    result = Err(e);
                    return false;
                }
                if found_idx.load(Ordering::Relaxed) < my_idx {
                    return false;
                }
            }
            let p = [sel_pts[a], sel_pts[b], sel_pts[c], sel_pts[d]];
            let (code, sab, scd) = quad::canonical(quad::raw_code(p));
            let mut ids = [sel[a], sel[b], sel[c], sel[d]];
            if sab {
                ids.swap(0, 1);
            }
            if scd {
                ids.swap(2, 3);
            }
            let ab_cat = (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1);
            let mut hit: Option<Found> = None;
            img.index.lookup(&code, |iq| {
                if hit.is_some() {
                    return;
                }
                let s = ab_cat / iq.ab as f64;
                if s < band.s_lo * (1.0 - tol_scale) || s > band.s_hi * (1.0 + tol_scale) {
                    return;
                }
                if let Some(f) = self.hypothesis(iq, &ids, &cat_pts, &tp, band) {
                    hit = Some(f);
                }
            });
            if let Some(f) = hit {
                result = Ok(Some(f));
                return false;
            }
            true
        });
        result
    }

    /// Toets één koppeling van een beeld- en een catalogusvierhoek.
    fn hypothesis(
        &self,
        iq: &ImageQuad,
        cat_ids: &[usize; 4],
        cat_pts: &[(f64, f64)],
        tp: &Tangent,
        band: &Band,
    ) -> Option<Found> {
        let img = &self.img;
        let p: Vec<(f64, f64)> = iq.stars.iter().map(|&i| img.pts[i as usize]).collect();
        let q: Vec<(f64, f64)> = cat_ids.iter().map(|&i| cat_pts[i]).collect();
        let sim = Similarity::fit(&p, &q, iq.mirrored)?;
        let s = sim.scale();
        if s < band.s_lo * 0.98 || s > band.s_hi * 1.02 {
            return None;
        }
        // tel catalogussterren die op een beeldster vallen (helderste eerst)
        let n_img = img.ver_pts.len();
        let k_max = (2 * n_img).clamp(20, 300);
        let (mx, my) = (img.w / 2.0, img.h / 2.0);
        let c = sim.fwd(mx, my);
        let rad = 0.5 * img.diag() * s;
        let rad2 = rad * rad;
        // inverse: p = (q − β)/α
        let n2 = sim.a.0 * sim.a.0 + sim.a.1 * sim.a.1;
        let inv = |qx: f64, qy: f64| {
            let (dx, dy) = (qx - sim.b.0, qy - sim.b.1);
            let px = (dx * sim.a.0 + dy * sim.a.1) / n2;
            let py = (dy * sim.a.0 - dx * sim.a.1) / n2;
            (px, if sim.mirrored { -py } else { py })
        };
        let mut used = vec![false; n_img];
        let mut pairs: Vec<Pair> = Vec::new();
        let mut k = 0usize;
        for &(qx, qy) in cat_pts {
            if (qx - c.0).powi(2) + (qy - c.1).powi(2) > rad2 {
                continue;
            }
            let (x, y) = inv(qx, qy);
            if x < 0.0 || y < 0.0 || x > img.w || y > img.h {
                continue;
            }
            k += 1;
            if let Some((j, _)) = img.ver_grid.nearest(&img.ver_pts, x, y, img.r_match) {
                if !used[j] {
                    used[j] = true;
                    pairs.push((img.ver_pts[j], (qx, qy)));
                }
            }
            if k >= k_max {
                break;
            }
            // vroeg afhaken: na 40 sterren nog bijna niets
            if k == 40 && pairs.len() < 4 {
                return None;
            }
        }
        let n = pairs.len();
        let area = img.w * img.h;
        let lambda = k as f64 * n_img as f64 * std::f64::consts::PI * img.r_match.powi(2) / area;
        if n < 6 || ln_poisson_tail(n, lambda) > -13.8 {
            return None;
        }
        // eerste benadering: affien uit alle gekoppelde sterren (niet alleen de vier van de
        // vierhoek), via het vlak van het vak naar de hemel
        let (cx, cy) = ((img.w - 1.0) / 2.0, (img.h - 1.0) / 2.0);
        let aff = fit_similarity(&pairs, (cx, cy), iq.mirrored)?;
        let to_sky = |x: f64, y: f64| {
            let (u, v) = aff.apply(x - cx, y - cy);
            radec(tp.stereo_inverse(u / ARCSEC_PER_RAD, v / ARCSEC_PER_RAD))
        };
        let wcs = wcs_from_fn(to_sky, img.w, img.h);
        self.refine(wcs, band).map(|sol| Found { sol })
    }

    /// Herhaaldelijk koppelen en passen; `None` als de oplossing niet overtuigt.
    fn refine(&self, mut wcs: Wcs, band: &Band) -> Option<Solution> {
        let img = &self.img;
        let (w, h) = (img.w as usize, img.h as usize);
        let half_diag = 0.5 * img.diag() * wcs.scale_arcsec() / 3600.0;
        let centre = wcs.center(w, h);
        let stars = self
            .cat
            .stars_in_cone_at(
                centre.0,
                centre.1,
                half_diag * 1.15 + 0.02,
                self.mag_limit,
                self.epoch,
            )
            .ok()?;
        let n_img = img.pts.len();
        let k_max = (3 * n_img).clamp(60, 2000);
        let mut r = img.r_match;
        let mirrored = wcs.mirrored();
        // (gekoppeld, rms ″, straal, catalogussterren, goed verspreid)
        let mut last: Option<(usize, f64, f64, usize, bool)> = None;
        for it in 0..8 {
            let tp = Tangent::new(wcs.crval.0, wcs.crval.1);
            // catalogussterren die in het beeld vallen, helderste eerst
            let mut cat: Vec<Pair> = Vec::new(); // (pixel, vlak in graden)
            for s in &stars {
                let Some((xi, eta)) = tp.project_vec(unit(s.ra_deg, s.dec_deg)) else {
                    continue;
                };
                let (xi, eta) = (xi.to_degrees(), eta.to_degrees());
                let Some((x, y)) = wcs.plane_to_pixel(xi, eta) else {
                    continue;
                };
                if x < -0.5 || y < -0.5 || x > img.w - 0.5 || y > img.h - 0.5 {
                    continue;
                }
                cat.push(((x, y), (xi, eta)));
                if cat.len() >= k_max {
                    break;
                }
            }
            // koppelen: per beeldster de dichtstbijzijnde catalogusster
            let mut best: Vec<Option<(usize, f64)>> = vec![None; n_img];
            for (ci, &((x, y), _)) in cat.iter().enumerate() {
                if let Some((j, d2)) = img.grid.nearest(&img.pts, x, y, r) {
                    if best[j].is_none_or(|b| d2 < b.1) {
                        best[j] = Some((ci, d2));
                    }
                }
            }
            let mut pairs: Vec<Pair> = best
                .iter()
                .enumerate()
                .filter_map(|(j, b)| b.map(|(ci, _)| (img.pts[j], cat[ci].1)))
                .collect();
            if pairs.len() < 6 {
                return None;
            }
            let (cx, cy) = ((img.w - 1.0) / 2.0, (img.h - 1.0) / 2.0);
            // eerst gelijkvormig (stabiel als de sterren nog in één deel van het beeld liggen),
            // affien pas als er genoeg goed verspreide sterren zijn
            let affine = it >= 2 && pairs.len() >= 20 && spread_ok(&pairs, img.w, img.h);
            let fit_any = |ps: &[Pair]| {
                if affine {
                    fit_affine(ps, (cx, cy))
                } else {
                    fit_similarity(ps, (cx, cy), mirrored)
                }
            };
            let mut fit = fit_any(&pairs)?;
            // uitschieters weg en opnieuw
            let resid = |f: &Affine, pr: &Pair| {
                let (u, v) = f.apply(pr.0 .0 - cx, pr.0 .1 - cy);
                (u - pr.1 .0).hypot(v - pr.1 .1)
            };
            let rms = |f: &Affine, ps: &[Pair]| {
                (ps.iter().map(|p| resid(f, p).powi(2)).sum::<f64>() / ps.len() as f64).sqrt()
            };
            let s_deg = fit.scale();
            let lim = (3.0 * rms(&fit, &pairs)).max(0.5 * s_deg);
            pairs.retain(|p| resid(&fit, p) <= lim);
            if pairs.len() < 6 {
                return None;
            }
            fit = fit_any(&pairs)?;
            let rms_deg = rms(&fit, &pairs);
            // nieuw raakpunt op de plek van het beeldmidden
            let crval = tp.deproject(fit.c, fit.f);
            wcs = Wcs {
                crval,
                crpix: (cx, cy),
                cd: [[fit.a, fit.b], [fit.d, fit.e]],
            };
            let rms_px = rms_deg / fit.scale().max(1e-12);
            // kans op toeval met de straal die bij deze spreiding hoort
            let spread = spread_ok(&pairs, img.w, img.h);
            last = Some((
                pairs.len(),
                rms_deg * 3600.0,
                r.max(3.0 * rms_px),
                cat.len(),
                spread,
            ));
            let r_new = (4.0 * rms_px).clamp(1.5, r);
            if it >= 3 && (r_new - r).abs() < 0.05 * r {
                break;
            }
            r = r_new;
        }
        let (n, rms_arcsec, r, k, spread) = last?;
        let scale = wcs.scale_arcsec();
        let lambda = k as f64 * n_img as f64 * std::f64::consts::PI * r * r / (img.w * img.h);
        let ok_scale =
            !self.scale_known || (scale >= band.s_lo * 0.97 && scale <= band.s_hi * 1.03);
        // een echte oplossing ligt op ruis en wat vervorming na goed; een bijna-goede
        // (verkeerde schaal of draaiing) blijft op een grote spreiding hangen
        let rms_px = rms_arcsec / scale;
        if n < 8
            || ln_poisson_tail(n, lambda) > -23.0
            || !ok_scale
            || !spread
            || rms_px > 0.35 * img.r_match
        {
            return None;
        }
        let mut sol = Solution::from_wcs(wcs, w, h);
        sol.matched = n;
        sol.rms_arcsec = rms_arcsec;
        Some(sol)
    }
}

/// Liggen de gekoppelde sterren verspreid over het beeld (niet in één hoekje, waar ook een
/// verkeerde schaal of draaiing nog past)?
fn spread_ok(pairs: &[Pair], w: f64, h: f64) -> bool {
    let n = pairs.len() as f64;
    let (mx, my) = pairs
        .iter()
        .fold((0.0, 0.0), |s, p| (s.0 + p.0 .0 / n, s.1 + p.0 .1 / n));
    let (sx, sy) = pairs.iter().fold((0.0, 0.0), |s, p| {
        (
            s.0 + (p.0 .0 - mx).powi(2) / n,
            s.1 + (p.0 .1 - my).powi(2) / n,
        )
    });
    // gelijkmatig verdeeld: σ = zijde/√12 ≈ 0,29·zijde
    sx.sqrt() >= 0.12 * w && sy.sqrt() >= 0.12 * h
}

/// `(ξ, η) = [a b; d e]·(x − cx, y − cy) + (c, f)`, in graden.
#[derive(Debug, Clone, Copy)]
struct Affine {
    a: f64,
    b: f64,
    c: f64,
    d: f64,
    e: f64,
    f: f64,
}

impl Affine {
    fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.b * y + self.c,
            self.d * x + self.e * y + self.f,
        )
    }

    fn scale(&self) -> f64 {
        (self.a * self.e - self.b * self.d).abs().sqrt()
    }
}

fn solve3(m: [[f64; 3]; 3], r: [f64; 3]) -> Option<[f64; 3]> {
    let det = |m: &[[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let d = det(&m);
    if d.abs() < 1e-300 || !d.is_finite() {
        return None;
    }
    let mut out = [0.0; 3];
    for (k, o) in out.iter_mut().enumerate() {
        let mut mk = m;
        for i in 0..3 {
            mk[i][k] = r[i];
        }
        *o = det(&mk) / d;
    }
    Some(out)
}

/// Kleinste kwadraten: pixel (rond `c`) → vlak.
fn fit_affine(pairs: &[Pair], c: (f64, f64)) -> Option<Affine> {
    if pairs.len() < 3 {
        return None;
    }
    // schalen voor de conditie: pixels / 1000
    let k = 1e-3;
    let mut m = [[0.0; 3]; 3];
    let (mut rx, mut ry) = ([0.0; 3], [0.0; 3]);
    for &((x, y), (u, v)) in pairs {
        let row = [(x - c.0) * k, (y - c.1) * k, 1.0];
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
    Some(Affine {
        a: sx[0] * k,
        b: sx[1] * k,
        c: sx[2],
        d: sy[0] * k,
        e: sy[1] * k,
        f: sy[2],
    })
}

/// Kleinste kwadraten met alleen schaal, draaiing en verschuiving (en de gegeven spiegeling).
fn fit_similarity(pairs: &[Pair], c: (f64, f64), mirrored: bool) -> Option<Affine> {
    if pairs.len() < 2 {
        return None;
    }
    let p: Vec<(f64, f64)> = pairs.iter().map(|q| (q.0 .0 - c.0, q.0 .1 - c.1)).collect();
    let q: Vec<(f64, f64)> = pairs.iter().map(|q| q.1).collect();
    let s = Similarity::fit(&p, &q, mirrored)?;
    let (ar, ai) = s.a;
    Some(if mirrored {
        Affine {
            a: ar,
            b: ai,
            c: s.b.0,
            d: ai,
            e: -ar,
            f: s.b.1,
        }
    } else {
        Affine {
            a: ar,
            b: -ai,
            c: s.b.0,
            d: ai,
            e: ar,
            f: s.b.1,
        }
    })
}

/// WCS uit een afbeelding pixel → hemel (raakpunt in het midden, CD uit eindige verschillen).
fn wcs_from_fn(f: impl Fn(f64, f64) -> (f64, f64), w: f64, h: f64) -> Wcs {
    let (cx, cy) = ((w - 1.0) / 2.0, (h - 1.0) / 2.0);
    let crval = f(cx, cy);
    let t = Tangent::new(crval.0, crval.1);
    let d = 0.25 * w.min(h);
    let p = |x: f64, y: f64| {
        let (ra, dec) = f(x, y);
        t.project(ra, dec).unwrap_or((0.0, 0.0))
    };
    let (xp, xm) = (p(cx + d, cy), p(cx - d, cy));
    let (yp, ym) = (p(cx, cy + d), p(cx, cy - d));
    Wcs {
        crval,
        crpix: (cx, cy),
        cd: [
            [(xp.0 - xm.0) / (2.0 * d), (yp.0 - ym.0) / (2.0 * d)],
            [(xp.1 - xm.1) / (2.0 * d), (yp.1 - ym.1) / (2.0 * d)],
        ],
    }
}

/// Een zoekplan: vakken van één schaalbereik.
struct Plan {
    band: Band,
    centres: Vec<(f64, f64)>,
    blind: bool,
}

fn plans(bands: &[Band], hint: Option<PositionHint>, blind: bool) -> Vec<Plan> {
    let mut out = Vec::new();
    let mut done: Vec<Vec<bool>> = Vec::new();
    for band in bands {
        let grid = lattice(lattice_spacing(band.cover_deg));
        let mut seen = vec![false; grid.len()];
        if let Some(hn) = hint {
            let mut c = vec![(hn.ra_deg.rem_euclid(360.0), hn.dec_deg.clamp(-90.0, 90.0))];
            if hn.radius_deg > band.cover_deg {
                let reach = hn.radius_deg + band.cover_deg;
                let mut near: Vec<(f64, usize)> = grid
                    .iter()
                    .enumerate()
                    .map(|(i, g)| {
                        (
                            crate::coords::separation_deg(hn.ra_deg, hn.dec_deg, g.0, g.1),
                            i,
                        )
                    })
                    .filter(|x| x.0 <= reach)
                    .collect();
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (_, i) in near {
                    seen[i] = true;
                    c.push(grid[i]);
                }
            }
            out.push(Plan {
                band: *band,
                centres: c,
                blind: false,
            });
        }
        done.push(seen);
    }
    if blind || hint.is_none() {
        for (band, seen) in bands.iter().zip(done) {
            let grid = lattice(lattice_spacing(band.cover_deg));
            // vanaf de geschatte positie naar buiten, anders in roostervolgorde
            let mut c: Vec<(f64, f64)> = grid
                .into_iter()
                .zip(seen)
                .filter(|(_, s)| !s)
                .map(|(g, _)| g)
                .collect();
            if let Some(hn) = hint {
                c.sort_by(|a, b| {
                    crate::coords::separation_deg(hn.ra_deg, hn.dec_deg, a.0, a.1).total_cmp(
                        &crate::coords::separation_deg(hn.ra_deg, hn.dec_deg, b.0, b.1),
                    )
                });
            }
            out.push(Plan {
                band: *band,
                centres: c,
                blind: true,
            });
        }
    }
    out
}

/// Los een sterveld op. Zie de moduledocumentatie voor de werkwijze.
pub fn solve(
    field: &StarField,
    hints: &Hints,
    catalog: &dyn StarCatalog,
    opts: &SolveOptions,
) -> Result<Solution, SolveError> {
    let t0 = Instant::now();
    if field.width < 16 || field.height < 16 {
        return Err(SolveError::Image {
            detail: format!("{} × {}", field.width, field.height),
        });
    }
    let stars = clean(field, opts.max_stars);
    if stars.len() < MIN_STARS {
        return Err(SolveError::TooFewStars {
            found: stars.len(),
            needed: MIN_STARS,
        });
    }
    // eerst een voorlopige beeldkant om de schaalbereiken te bepalen
    let probe = ImageSide::new(&[], field.width, field.height, 0.01);
    let bands = bands(hints.scale, &probe);
    let tol = code_tolerance(&bands, &probe);
    let img = ImageSide::new(&stars, field.width, field.height, tol);
    if img.index.len() < 4 {
        return Err(SolveError::TooFewStars {
            found: stars.len(),
            needed: MIN_STARS,
        });
    }
    let search = Search {
        img,
        cat: catalog,
        epoch: opts.epoch_year.unwrap_or(J2000_YEAR),
        mag_limit: catalog.faintest_mag(),
        deadline: t0 + opts.timeout,
        cancel: &opts.cancel,
        timeout: opts.timeout,
        scale_known: hints.scale.is_some(),
    };
    let plans = plans(&bands, hints.position, opts.blind_fallback);
    let total: usize = plans.iter().map(|p| p.centres.len()).sum();
    let threads = if opts.threads > 0 {
        opts.threads
    } else {
        nachtwacht_imaging::par::threads()
    }
    .max(1);
    let done = AtomicUsize::new(0);
    let mut patches_before = 0;
    for plan in &plans {
        let found_idx = AtomicUsize::new(usize::MAX);
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, Solution)>> = Mutex::new(Vec::new());
        let stop: Mutex<Option<Stop>> = Mutex::new(None);
        let halt = AtomicBool::new(false);
        let n = plan.centres.len();
        std::thread::scope(|sc| {
            for _ in 0..threads.min(n) {
                sc.spawn(|| loop {
                    if halt.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n || i > found_idx.load(Ordering::Relaxed) {
                        break;
                    }
                    match search.patch(&plan.band, plan.centres[i], i, &found_idx) {
                        Ok(Some(f)) => {
                            found_idx.fetch_min(i, Ordering::Relaxed);
                            results
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push((i, f.sol));
                        }
                        Ok(None) => {}
                        Err(e) => {
                            halt.store(true, Ordering::Relaxed);
                            let mut s = stop.lock().unwrap_or_else(|e| e.into_inner());
                            if s.is_none() {
                                *s = Some(e);
                            }
                            break;
                        }
                    }
                    let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                    if let Some(p) = &opts.progress {
                        p(&SolveProgress {
                            fraction: d as f64 / total.max(1) as f64,
                            done: d,
                            total,
                            blind: plan.blind,
                        });
                    }
                });
            }
        });
        let mut res = results.into_inner().unwrap_or_else(|e| e.into_inner());
        res.sort_by_key(|r| r.0);
        if let Some((i, mut sol)) = res.into_iter().next() {
            sol.elapsed = t0.elapsed();
            sol.blind = plan.blind;
            sol.patches = patches_before + i + 1;
            return Ok(sol);
        }
        if let Some(e) = stop.into_inner().unwrap_or_else(|e| e.into_inner()) {
            return Err(match e {
                Stop::Timeout => SolveError::Timeout {
                    seconds: search.timeout.as_secs_f64(),
                },
                Stop::Cancelled => SolveError::Cancelled,
                Stop::Error(e) => e,
            });
        }
        patches_before += n;
    }
    Err(SolveError::NoMatch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lattice_covers_the_sky() {
        for cover in [1.0, 2.55, 6.0] {
            let g = lattice(lattice_spacing(cover));
            let mut x = 99u64;
            let mut worst: f64 = 0.0;
            for _ in 0..3000 {
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let u = (x >> 11) as f64 / (1u64 << 53) as f64;
                x = x
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let v = (x >> 11) as f64 / (1u64 << 53) as f64;
                let (ra, dec) = (u * 360.0, (2.0 * v - 1.0).asin().to_degrees());
                let d = g
                    .iter()
                    .map(|p| crate::coords::separation_deg(ra, dec, p.0, p.1))
                    .fold(f64::MAX, f64::min);
                worst = worst.max(d);
            }
            assert!(worst <= cover, "dekking {cover}: {worst}");
            assert!(worst > 0.6 * cover, "te dicht: {worst}");
        }
    }

    #[test]
    fn poisson_tail_is_sane() {
        assert!((ln_poisson_tail(1, 0.5) - (1.0 - (-0.5f64).exp()).ln()).abs() < 0.2);
        assert!(ln_poisson_tail(12, 0.5) < -27.0);
        assert_eq!(ln_poisson_tail(3, 5.0), 0.0);
    }
}
