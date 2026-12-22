//! Ingebouwde simulator: montering, camera, focuser en filterwiel die samen één gedeelde
//! "wereld" ([`World`]) gebruiken en zich natuurkundig aannemelijk gedragen. Zo zijn plate
//! solving, centreren, autofocus, de sequencer en de meridian flip te testen en te laten zien
//! zonder telescoop.
//!
//! - De montering is een Duitse equatoriale montering met twee assen, eindige draaisnelheid,
//!   parkeren, een meridian-flipmodel (pierzijde uit de uurhoek; na de meridiaan doorvolgen tot
//!   een grens, daarna stopt het volgen) en een instelbare wijsfout die een sync opheft.
//! - De camera tekent het stuk hemel waar de montering *werkelijk* heen wijst (wijsfout en
//!   rotatie meegenomen) met sterren uit [`stars_in_cone`], hemelachtergrond, ruis, hete
//!   pixels, verzadiging, Bayer-patroon, onscherpte uit de focuserstand en sporen als de
//!   montering niet volgt of beweegt.
//! - De focuser heeft speling (backlash): bij omkeren gaat een aantal stappen verloren.
//! - Het filterwiel heeft focusverschillen per filter en heeft even tijd nodig om te draaien.
//!
//! Tijd: de wereld loopt op een klok ([`SimClock`]), de systeemklok of een handmatige klok voor
//! tests. Bewegingen en belichtingen gaan `time_scale` keer zo snel; de draaiing van de hemel
//! (siderische tijd) loopt gewoon met de klok mee.
//!
//! Assen van de montering (mechanisch, graden): `theta` is de stand van de uuras, `delta` die
//! van de declinatie-as. Voor `delta ≤ 90` staat de telescoop aan de oostkant van de pier
//! (kijkt naar het westen, uurhoek = `theta`, declinatie = `delta`); daarboven aan de westkant
//! (uurhoek = `theta + 180`, declinatie = `180 − delta`). Het contragewicht hangt omlaag zolang
//! `theta` tussen 0 en 180 ligt; parkeren en "home" is `theta = 90, delta = 90` (naar de pool,
//! contragewicht omlaag).

mod devices;
mod frame;
pub mod guide;
mod render;
mod scene;
mod sky;
#[cfg(test)]
mod tests;

pub use devices::{SimCamera, SimFilterWheel, SimFlatPanel, SimFocuser, SimMount, SimRotator};
pub use scene::{Glow, SimSky, SkySource, GLOW_MAG};
pub use sky::{field_stars, stars_in_cone, SimStar, BRIGHTEST_MAG, FAINTEST_MAG, STARS_PER_SQ_DEG};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use chrono::{DateTime, Duration, Utc};
use nachtwacht_core::ephem::{self, norm360, wrap180};
use nachtwacht_i18n::tr;

use crate::{DeviceError, DeviceKind, PierSide, Result, TrackingRate};

/// Draaisnelheid van de hemel in graden per (zonne)seconde.
const SIDEREAL_DEG_S: f64 = 360.985_647_366_29 / 86_400.0;
/// Snelheid bij pulsgeleiden: halve siderische snelheid.
const GUIDE_RATE_DEG_S: f64 = 0.5 * SIDEREAL_DEG_S;
/// Elektronen per seconde per cm² opening van een ster van magnitude 0 (breedband, met QE).
const ZERO_POINT_E: f64 = 4.0e5;
/// ISO-waarden van de simulatorcamera (index = versterking).
const ISO: [u32; 7] = [100, 200, 400, 800, 1600, 3200, 6400];
const DEFAULT_GAIN: usize = 3;
const ARCSEC_PER_RAD: f64 = 206_264.806;
const MAX_TRACK_SAMPLES: usize = 400;

// ───────────────────────────── Klok ─────────────────────────────

/// Klok van de simulator: de klok van de app, een handmatige klok die tests zelf verzetten, of een
/// klok die gewoon doorloopt maar op een vast tijdstip begon (voor tests met de hub, die echte
/// tijd nodig hebben, maar elke keer hetzelfde stuk hemel willen zien).
#[derive(Clone, Default)]
pub enum SimClock {
    /// De klok van de app ([`nachtwacht_core::clock`]): de systeemklok, of in de oefenmodus
    /// de gesimuleerde nacht.
    #[default]
    System,
    Manual(Arc<Mutex<DateTime<Utc>>>),
    /// Loopt met de systeemklok mee vanaf `start` (op het moment `since`).
    Running {
        start: DateTime<Utc>,
        since: std::time::Instant,
    },
    /// Loopt `rate` keer zo snel als de systeemklok en kan vooruit springen
    /// ([`SimClock::advance`]): voor een hele gesimuleerde nacht in een paar seconden (de
    /// sequencer en zijn tests). `base` is (tijd van de klok, systeemmoment) bij de laatste
    /// sprong.
    Scaled {
        base: Arc<Mutex<(DateTime<Utc>, std::time::Instant)>>,
        rate: f64,
    },
}

impl std::fmt::Debug for SimClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SimClock::System => write!(f, "SimClock::System"),
            SimClock::Manual(t) => write!(f, "SimClock::Manual({})", *lock(t)),
            SimClock::Running { start, .. } => write!(f, "SimClock::Running(vanaf {start})"),
            SimClock::Scaled { rate, .. } => write!(f, "SimClock::Scaled({rate}×)"),
        }
    }
}

impl SimClock {
    /// Handmatige klok die op `start` begint en alleen verder loopt met [`SimClock::advance`].
    pub fn manual(start: DateTime<Utc>) -> Self {
        SimClock::Manual(Arc::new(Mutex::new(start)))
    }

    /// Klok die nu op `start` staat en daarna in het gewone tempo verder loopt.
    pub fn running_from(start: DateTime<Utc>) -> Self {
        SimClock::Running {
            start,
            since: std::time::Instant::now(),
        }
    }

    /// Klok die nu op `start` staat en daarna `rate` keer zo snel als de systeemklok loopt;
    /// [`SimClock::advance`] en [`SimClock::set`] laten hem vooruit springen.
    pub fn scaled(start: DateTime<Utc>, rate: f64) -> Self {
        SimClock::Scaled {
            base: Arc::new(Mutex::new((start, std::time::Instant::now()))),
            rate: rate.max(0.0),
        }
    }

    pub fn now(&self) -> DateTime<Utc> {
        match self {
            SimClock::System => nachtwacht_core::clock::now(),
            SimClock::Scaled { base, rate } => {
                let (t, since) = *lock(base);
                t + Duration::microseconds((since.elapsed().as_secs_f64() * rate * 1e6) as i64)
            }
            SimClock::Manual(t) => *lock(t),
            SimClock::Running { start, since } => {
                *start + Duration::from_std(since.elapsed()).unwrap_or_else(|_| Duration::zero())
            }
        }
    }

    /// Zet een handmatige of versnelde klok `secs` seconden vooruit (de andere klokken negeren
    /// dit).
    pub fn advance(&self, secs: f64) {
        match self {
            SimClock::Manual(t) => {
                let mut g = lock(t);
                *g += Duration::microseconds((secs * 1e6).round() as i64);
            }
            SimClock::Scaled { .. } => {
                let now = self.now();
                self.set(now + Duration::microseconds((secs.max(0.0) * 1e6).round() as i64));
            }
            _ => {}
        }
    }

    /// Zet een handmatige of versnelde klok op een tijdstip (de andere klokken negeren dit).
    pub fn set(&self, when: DateTime<Utc>) {
        match self {
            SimClock::Manual(t) => *lock(t) = when,
            SimClock::Scaled { base, .. } => *lock(base) = (when, std::time::Instant::now()),
            _ => {}
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ───────────────────────────── Instellingen ─────────────────────────────

/// Alle knoppen van de gesimuleerde wereld. `Default` is een Canon 6D op een 152/731-refractor
/// op een iOptron-achtige montering in Amsterdam.
#[derive(Debug, Clone)]
pub struct SimConfig {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_m: f64,
    pub focal_length_mm: f64,
    pub aperture_mm: f64,
    pub sensor_width: u32,
    pub sensor_height: u32,
    pub pixel_um: f64,
    /// Kleurensensor met RGGB-matrix (anders mono).
    pub color: bool,
    pub max_adu: u16,
    pub bias_adu: u16,
    pub camera_name: String,
    /// Camera met koeling (een DSLR heeft dat niet).
    pub cooled: bool,
    /// Draaisnelheid van de montering bij richten, graden per seconde per as.
    pub slew_speed_deg_s: f64,
    /// Hoeveel keer sneller bewegingen en belichtingen gaan dan in het echt.
    pub time_scale: f64,
    pub clock: SimClock,
    /// Wijsfout als indexfout van de assen (uuras, declinatie-as) in boogminuten. Een sync op de
    /// werkelijke positie heft hem op.
    pub pointing_error_arcmin: (f64, f64),
    /// Hoe ver (graden uurhoek) de montering na de meridiaan doorvolgt voordat hij stopt.
    pub meridian_limit_deg: f64,
    /// Beste focus (stappen) bij [`SimConfig::focus_reference_c`] en filter L.
    pub best_focus: i32,
    /// Verschuiving van de beste focus per graad Celsius.
    pub focus_drift_per_c: f64,
    pub focus_reference_c: f64,
    pub focuser_start: i32,
    pub focuser_max_step: i32,
    pub focuser_speed_steps_s: f64,
    /// Speling: bij omkeren gaan zoveel stappen verloren.
    pub backlash_steps: i32,
    /// Verplaatsing van het brandpunt per stap, micrometer.
    pub focus_step_um: f64,
    /// Buitentemperatuur.
    pub temperature_c: f64,
    /// Helderheid van de hemel in magnitude per boogseconde².
    pub sky_mag_arcsec2: f64,
    /// Seeing (FWHM) in boogseconden.
    pub seeing_arcsec: f64,
    /// Bewolking 0 (helder) tot 1 (dicht).
    pub clouds: f64,
    /// Hoek van de camera: positiehoek van "boven" in het beeld, van noord via oost, graden
    /// (aan de oostkant van de pier; na een flip 180° meer).
    pub rotation_deg: f64,
    /// Filters met hun focusverschil in stappen.
    pub filters: Vec<(String, i32)>,
    /// Tijd die het filterwiel nodig heeft om te draaien, seconden.
    pub filter_move_s: f64,
    /// Hete pixels per miljoen pixels.
    pub hot_pixels_per_mpx: f64,
    /// Zaad voor ruis en hete pixels.
    pub seed: u64,
    /// Onscherpe sterren als schijfje van de opening (met het gat van de vangspiegel) in plaats
    /// van een bredere Gauss: zoals een echte telescoop ver uit focus ("donuts"). Uit: het
    /// eenvoudige model van eerder (seeing en onscherpte kwadratisch opgeteld).
    pub realistic_defocus: bool,
    /// Centrale obstructie (diameter vangspiegel / opening); 0 = lenzenkijker. Alleen met
    /// `realistic_defocus`.
    pub obstruction: f64,
    /// Een Bahtinov-masker voor de opening: de helderste sterren krijgen drie
    /// diffractiestrepen.
    pub bahtinov: Option<SimBahtinov>,
    /// Pooluitlijnfout van de montering in boogminuten: (hoogte, azimut) van het uiteinde van
    /// de uuras dat naar de zichtbare pool wijst. Hoogte positief = de as wijst te hoog;
    /// azimut positief = de as wijst ten oosten van de pool (op beide halfronden). De
    /// montering weet hier niets van: richten en volgen gaan om de scheve as, dus de wijsfout
    /// hangt van de plek af en het beeld draait mee. Standaard (0, 0).
    pub polar_error_arcmin: (f64, f64),
    /// Atmosferische refractie: de sterren in het beeldmidden staan lager dan waar de buis
    /// heen wijst (alleen het midden, als verschuiving van het hele veld). Standaard uit.
    pub refraction: bool,
    /// Flat-field: in plaats van de hemel een gelijkmatig verlicht vlak (paneel, T-shirt of
    /// schemerhemel) met vignettering en stofdonuts. `None` = gewone hemel.
    pub flat: Option<SimFlat>,
    /// Echte sterren en nevels in plaats van de verzonnen hemel.
    pub sky: Option<SkySource>,
    /// Periodieke fout van het wormwiel: (uitslag in boogseconden, periode in seconden). Zonder
    /// geleiden trekt hij de sterren in rechte klimming uit. Standaard (0, 0).
    pub periodic_error: (f64, f64),
    /// De dop zit op de telescoop: elke opname is donker.
    pub lens_cap: bool,
    /// Temperatuurverloop in graden per uur (afkoelen: negatief); de focus loopt mee.
    pub temp_drift_c_per_h: f64,
    /// Vignettering en stofdonuts ook in gewone opnames, zodat flats echt iets te corrigeren
    /// hebben: (minder licht in de hoek, aantal stofdonuts), dezelfde als in [`SimFlat`].
    pub shading: Option<(f64, usize)>,
}

/// Een gelijkmatig verlicht vlak voor de telescoop (flats maken in de simulator).
#[derive(Debug, Clone, PartialEq)]
pub struct SimFlat {
    /// Elektronen per seconde per pixel in het midden, groen kanaal, zonder filter.
    pub e_per_s: f64,
    /// Kleur van het licht (R, G, B) ten opzichte van groen.
    pub tint: [f64; 3],
    /// Vignettering: zoveel minder licht in de hoek (0,3 = hoek op 70 %).
    pub vignetting: f64,
    /// Aantal stofdonuts.
    pub dust: usize,
    /// Verandering van de helderheid per seconde (exponentieel, op de klok van de wereld):
    /// negatief in de avondschemering, positief bij dageraad, 0 voor een paneel.
    pub change_per_s: f64,
}

impl Default for SimFlat {
    fn default() -> Self {
        Self {
            e_per_s: 60_000.0,
            tint: [0.75, 1.0, 0.6],
            vignetting: 0.3,
            dust: 4,
            change_per_s: 0.0,
        }
    }
}

/// Een Bahtinov-masker in de simulator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimBahtinov {
    /// Hoek tussen een buitenste en de middelste streep (graden).
    pub angle_deg: f64,
    /// Draaiing van het masker (richting van de middelste streep in het beeld, graden).
    pub rotation_deg: f64,
    /// Zoveel van de helderste sterren krijgen strepen.
    pub stars: usize,
}

impl Default for SimBahtinov {
    fn default() -> Self {
        Self {
            angle_deg: 20.0,
            rotation_deg: 35.0,
            stars: 2,
        }
    }
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            lat_deg: 52.37,
            lon_deg: 4.90,
            elevation_m: 0.0,
            focal_length_mm: 731.0,
            aperture_mm: 152.0,
            sensor_width: 5472,
            sensor_height: 3648,
            pixel_um: 6.54,
            color: true,
            max_adu: 16383,
            bias_adu: 2048,
            camera_name: "Sim Canon EOS 6D".into(),
            cooled: false,
            slew_speed_deg_s: 4.0,
            time_scale: 1.0,
            clock: SimClock::System,
            pointing_error_arcmin: (12.0, -8.0),
            meridian_limit_deg: 15.0,
            best_focus: 25_000,
            focus_drift_per_c: 8.0,
            focus_reference_c: 10.0,
            focuser_start: 24_850,
            focuser_max_step: 50_000,
            focuser_speed_steps_s: 800.0,
            backlash_steps: 80,
            focus_step_um: 1.0,
            temperature_c: 10.0,
            sky_mag_arcsec2: 20.0,
            seeing_arcsec: 2.5,
            clouds: 0.0,
            rotation_deg: 0.0,
            filters: [
                ("L", 0),
                ("R", 10),
                ("G", 0),
                ("B", -15),
                ("Ha", 40),
                ("OIII", -5),
                ("SII", 45),
            ]
            .iter()
            .map(|(n, o)| (n.to_string(), *o))
            .collect(),
            filter_move_s: 1.0,
            hot_pixels_per_mpx: 200.0,
            seed: 1,
            realistic_defocus: false,
            obstruction: 0.0,
            bahtinov: None,
            polar_error_arcmin: (0.0, 0.0),
            refraction: false,
            flat: None,
            sky: None,
            periodic_error: (0.0, 0.0),
            lens_cap: false,
            temp_drift_c_per_h: 0.0,
            shading: None,
        }
    }
}

impl SimConfig {
    /// Standaardwereld met de optiek en plaats uit de instellingen van de gebruiker.
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        let o = s.optics();
        let l = s.location();
        let mut c = Self {
            lat_deg: l.lat,
            lon_deg: l.lon,
            elevation_m: l.elevation,
            ..Self::default()
        };
        if o.focal_length_mm > 0.0 {
            c.focal_length_mm = o.focal_length_mm;
        }
        if o.aperture_mm > 0.0 {
            c.aperture_mm = o.aperture_mm;
        }
        if o.pixel_um > 0.0 && o.sensor_w_mm > 0.0 && o.sensor_h_mm > 0.0 {
            c.pixel_um = o.pixel_um;
            c.sensor_width = (o.sensor_w_mm * 1000.0 / o.pixel_um).round().max(16.0) as u32;
            c.sensor_height = (o.sensor_h_mm * 1000.0 / o.pixel_um).round().max(16.0) as u32;
        }
        c
    }

    /// Hoek van één (ongebinde) pixel aan de hemel, boogseconden.
    pub fn pixel_scale_arcsec(&self) -> f64 {
        self.pixel_um / self.focal_length_mm * 1e-3 * ARCSEC_PER_RAD
    }
}

// ───────────────────────────── Pooluitlijnfout ─────────────────────────────

/// Rekenwerk voor de scheve uuras: vectoren in het stelsel (uurhoek, declinatie) met x naar
/// (H = 0, δ = 0), y naar het westen (H = 90°) en z naar de noordpool, en in het
/// horizonstelsel (noord, oost, zenit).
mod polar {
    use nachtwacht_core::ephem::{self, DEG};

    pub fn hadec_vec(ha: f64, dec: f64) -> [f64; 3] {
        let (h, d) = (ha * DEG, dec * DEG);
        [d.cos() * h.cos(), d.cos() * h.sin(), d.sin()]
    }

    pub fn vec_hadec(v: [f64; 3]) -> (f64, f64) {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        (
            v[1].atan2(v[0]) / DEG,
            (v[2] / n).clamp(-1.0, 1.0).asin() / DEG,
        )
    }

    /// Eenheidsvector naar het noorden (toenemende declinatie) in (H, δ).
    pub fn north_tangent(ha: f64, dec: f64) -> [f64; 3] {
        let (h, d) = (ha * DEG, dec * DEG);
        [-d.sin() * h.cos(), -d.sin() * h.sin(), d.cos()]
    }

    /// Positiehoek (van noord via oost, graden) van `u` gezien vanaf `v`.
    pub fn position_angle(v: [f64; 3], u: [f64; 3]) -> f64 {
        let (ha, dec) = vec_hadec(v);
        let n = north_tangent(ha, dec);
        let h = ha * DEG;
        // oost = toenemende rechte klimming = afnemende uurhoek
        let e = [h.sin(), -h.cos(), 0.0];
        let w = [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        dot(w, e).atan2(dot(w, n)) / DEG
    }

    pub fn eq_to_neu(v: [f64; 3], lat: f64) -> [f64; 3] {
        let (s, c) = (lat * DEG).sin_cos();
        [-s * v[0] + c * v[2], -v[1], c * v[0] + s * v[2]]
    }

    pub fn neu_to_eq(h: [f64; 3], lat: f64) -> [f64; 3] {
        let (s, c) = (lat * DEG).sin_cos();
        [-s * h[0] + c * h[2], -h[1], c * h[0] + s * h[2]]
    }

    /// Draai om het zenit over `d` graden van noord naar oost.
    pub fn rot_az(h: [f64; 3], d: f64) -> [f64; 3] {
        let (s, c) = (d * DEG).sin_cos();
        [h[0] * c - h[1] * s, h[0] * s + h[1] * c, h[2]]
    }

    /// De ster die in deze (schijnbare) richting te zien is, staat de refractie lager.
    pub fn lower_by_refraction(h: [f64; 3]) -> [f64; 3] {
        let n = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
        let alt = (h[2] / n).clamp(-1.0, 1.0).asin() / DEG;
        let (p, t) = ephem::REFRACTION_STANDARD;
        let true_alt = ephem::true_altitude(alt, p, t);
        let az = h[1].atan2(h[0]);
        let (sa, ca) = (true_alt * DEG).sin_cos();
        [ca * az.cos(), ca * az.sin(), sa]
    }
}

// ───────────────────────────── Toestand ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
enum AfterSlew {
    Nothing,
    Park,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SlewTarget {
    /// Een plek aan de hemel in de coördinaten van de montering (JNow, graden).
    Sky { ra: f64, dec: f64, side: PierSide },
    /// Een vaste asstand (parkeren, home).
    Mech {
        theta: f64,
        delta: f64,
        then: AfterSlew,
    },
}

#[derive(Debug, Clone)]
struct MountState {
    theta: f64,
    delta: f64,
    tracking: bool,
    rate: TrackingRate,
    slew: Option<SlewTarget>,
    /// Snelheid van `move_axis` (graden/s; Ra positief = naar oost, Dec positief = naar noord).
    axis_rate: [f64; 2],
    parked: bool,
    at_home: bool,
    /// Wat de montering denkt dat de indexfout van de assen is (na een sync).
    sync: (f64, f64),
    site: (f64, f64, f64),
    utc_offset_s: f64,
}

#[derive(Debug, Clone)]
struct FocuserState {
    motor: f64,
    target: f64,
    /// Werkelijke stand van de uittrek (motor min speling).
    real: f64,
    temp_comp: bool,
    tc_ref: (f64, f64),
}

#[derive(Debug, Clone)]
struct WheelState {
    pos: usize,
    target: usize,
    remaining_s: f64,
}

/// De rotator: draait met een vaste snelheid langs de kortste weg naar zijn doel.
#[derive(Debug, Clone)]
struct RotatorState {
    /// Mechanische stand (graden, 0..360).
    pos: f64,
    target: f64,
    /// Verschil tussen de gemelde en de mechanische stand (na een sync).
    sync_offset: f64,
}

/// Het flatpaneel: een klep die even nodig heeft en een lamp.
#[derive(Debug, Clone)]
struct PanelState {
    /// 0 = dicht, 1 = open.
    cover: f64,
    cover_target: f64,
    /// Helderheid (0 = uit).
    brightness: i32,
    /// Het flat-field in de wereld komt van dit paneel (en niet van een test of de schemering).
    owns_flat: bool,
}

/// Hoogste helderheid van het gesimuleerde flatpaneel.
pub const SIM_PANEL_MAX: i32 = 255;
/// Draaisnelheid van de gesimuleerde rotator, graden per seconde.
const ROTATOR_DEG_PER_S: f64 = 6.0;
/// Tijd die de klep van het gesimuleerde paneel nodig heeft, seconden.
const COVER_MOVE_S: f64 = 3.0;

/// Werkelijke richting van de optiek op één moment (JNow, graden).
#[derive(Debug, Clone, Copy)]
struct Pointing {
    ra: f64,
    dec: f64,
    rot: f64,
}

#[derive(Debug, Clone)]
struct ExpState {
    start_t: f64,
    end_t: f64,
    seconds: f64,
    light: bool,
    bin: u32,
    gain: usize,
    subframe: (u32, u32, u32, u32),
    track: Vec<Pointing>,
    focus_real: f64,
    filter: usize,
    temperature: f64,
    clouds: f64,
    seeing: f64,
    sky_mag: f64,
    frame_no: u64,
}

#[derive(Debug, Clone)]
enum CamPhase {
    Idle,
    Exposing(Box<ExpState>),
    Ready(Box<ExpState>),
}

#[derive(Debug)]
struct WorldState {
    cfg: SimConfig,
    epoch: DateTime<Utc>,
    /// Seconden sinds `epoch` tot waar de wereld is bijgewerkt.
    t: f64,
    mount: MountState,
    focuser: FocuserState,
    wheel: WheelState,
    rotator: RotatorState,
    panel: PanelState,
    camera: CamPhase,
    gain: usize,
    cooler: Option<f64>,
    offline: [bool; 6],
    frames: u64,
    hot: Arc<Vec<(u32, u32, f32)>>,
    limit_stops: u64,
    /// Accu van de camera zoals de status hem meldt (`None`: geen accu, zoals voorheen).
    battery_pct: Option<u8>,
    /// Wereldtijd (s sinds `epoch`) waarop het flat-field zijn helderheid `e_per_s` had.
    flat_t0: f64,
    /// Geleiden: verschuiving van de lock-positie door ditheren (RA·cos δ en Dec,
    /// boogseconden) en de rms van de rest. `None`: er wordt niet geleid.
    guide: Option<((f64, f64), f64)>,
    /// Waar de optiek heen wees toen het geleiden begon (JNow, graden), zonder dither.
    guide_lock: Option<(f64, f64)>,
    /// Een wolkenband die overtrekt: (begin, duur in s, dichtheid op het hoogtepunt).
    cloud_pass: Option<(f64, f64, f64)>,
}

/// De gedeelde gesimuleerde wereld. Goedkoop te klonen (een `Arc`); alle apparaten die dezelfde
/// `World` krijgen, zien dezelfde hemel, montering, focus en filter.
#[derive(Clone)]
pub struct World(Arc<Mutex<WorldState>>);

impl std::fmt::Debug for World {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("World")
    }
}

/// Waar de optiek werkelijk heen wijst (voor tests en demo's, bv. om centreren te controleren).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TruePointing {
    /// Rechte klimming en declinatie van het beeldmidden, JNow, graden.
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Hetzelfde in J2000.
    pub ra2000_deg: f64,
    pub dec2000_deg: f64,
    pub pier_side: PierSide,
    /// Positiehoek van "boven" in het beeld, van noord via oost (graden).
    pub image_rotation_deg: f64,
    /// Boogseconden per ongebinde pixel.
    pub scale_arcsec: f64,
}

impl World {
    pub fn new(cfg: SimConfig) -> Self {
        World(Arc::new(Mutex::new(Self::fresh(cfg))))
    }

    /// Begin opnieuw met deze instellingen: montering geparkeerd, focuser op zijn beginstand,
    /// geen lopende belichting. Apparaten die deze wereld al gebruiken, zien de nieuwe.
    pub fn reset(&self, cfg: SimConfig) {
        *lock(&self.0) = Self::fresh(cfg);
    }

    fn fresh(cfg: SimConfig) -> WorldState {
        let epoch = cfg.clock.now();
        let mut rng = sky::Rng::new(sky::mix(cfg.seed ^ 0x4807));
        let n_hot =
            (cfg.sensor_width as f64 * cfg.sensor_height as f64 * 1e-6 * cfg.hot_pixels_per_mpx)
                .round() as usize;
        let hot = (0..n_hot)
            .map(|_| {
                let x = (rng.f64() * cfg.sensor_width as f64) as u32;
                let y = (rng.f64() * cfg.sensor_height as f64) as u32;
                // e⁻ per seconde bij 20 °C; een paar zijn erg heet
                let rate = (2.0 + 60.0 * rng.f64().powi(3)) as f32;
                (x, y, rate)
            })
            .collect();
        let site = (cfg.lat_deg, cfg.lon_deg, cfg.elevation_m);
        WorldState {
            mount: MountState {
                theta: 90.0,
                delta: 90.0,
                tracking: false,
                rate: TrackingRate::Sidereal,
                slew: None,
                axis_rate: [0.0; 2],
                parked: true,
                at_home: true,
                sync: (0.0, 0.0),
                site,
                utc_offset_s: 0.0,
            },
            focuser: FocuserState {
                motor: cfg.focuser_start as f64,
                target: cfg.focuser_start as f64,
                real: (cfg.focuser_start - cfg.backlash_steps) as f64,
                temp_comp: false,
                tc_ref: (cfg.temperature_c, cfg.focuser_start as f64),
            },
            wheel: WheelState {
                pos: 0,
                target: 0,
                remaining_s: 0.0,
            },
            rotator: RotatorState {
                pos: 0.0,
                target: 0.0,
                sync_offset: 0.0,
            },
            panel: PanelState {
                cover: 1.0,
                cover_target: 1.0,
                brightness: 0,
                owns_flat: false,
            },
            camera: CamPhase::Idle,
            gain: DEFAULT_GAIN,
            cooler: None,
            offline: [false; 6],
            frames: 0,
            hot: Arc::new(hot),
            limit_stops: 0,
            battery_pct: None,
            flat_t0: 0.0,
            guide: None,
            guide_lock: None,
            cloud_pass: None,
            cfg,
            epoch,
            t: 0.0,
        }
    }

    /// De wereld van dit proces met de standaardinstellingen en de systeemklok; hiermee werken
    /// `SimMount::new(World::shared())` enz. samen.
    pub fn shared() -> World {
        static W: OnceLock<World> = OnceLock::new();
        W.get_or_init(|| World::new(SimConfig::default())).clone()
    }

    /// Toestand, bijgewerkt tot nu.
    fn state(&self) -> MutexGuard<'_, WorldState> {
        let mut g = lock(&self.0);
        let now = g.cfg.clock.now();
        g.advance_to(now);
        g
    }

    pub fn now(&self) -> DateTime<Utc> {
        lock(&self.0).cfg.clock.now()
    }

    /// Zet een handmatige klok vooruit en werk de wereld bij (de systeemklok negeert dit).
    pub fn advance(&self, secs: f64) {
        let clock = lock(&self.0).cfg.clock.clone();
        clock.advance(secs);
        drop(self.state());
    }

    pub fn config(&self) -> SimConfig {
        lock(&self.0).cfg.clone()
    }

    pub fn set_clouds(&self, clouds: f64) {
        self.state().cfg.clouds = clouds.clamp(0.0, 1.0);
    }

    /// Laat een wolkenband overtrekken: in `minutes` van helder naar `peak` en weer terug.
    pub fn pass_clouds(&self, peak: f64, minutes: f64) {
        let mut g = self.state();
        g.cloud_pass = Some((g.t, minutes.max(0.1) * 60.0, peak.clamp(0.0, 1.0)));
    }

    /// Bewolking op dit moment, 0 tot 1 (ingesteld of overtrekkend).
    pub fn clouds_now(&self) -> f64 {
        let g = self.state();
        g.clouds_at(g.t)
    }

    /// Temperatuurverloop in graden per uur.
    pub fn set_temp_drift(&self, c_per_h: f64) {
        self.state().cfg.temp_drift_c_per_h = c_per_h;
    }

    /// Dop op of van de telescoop.
    pub fn set_lens_cap(&self, on: bool) {
        self.state().cfg.lens_cap = on;
    }

    /// Is dit apparaat losgetrokken ([`World::set_offline`])?
    pub fn is_offline(&self, kind: DeviceKind) -> bool {
        lock(&self.0).offline[kind_index(kind)]
    }

    /// Er wordt geleid, met deze verschuiving door ditheren (RA·cos δ en Dec, boogseconden)
    /// en deze rms (boogseconden), of niet meer.
    pub fn set_guiding(&self, guide: Option<((f64, f64), f64)>) {
        let mut g = self.state();
        if guide.is_none() {
            g.guide_lock = None;
        }
        g.guide = guide;
    }

    /// Kan de geleidecamera een ster volgen: ontparkeerd, volgend, stil, helder, dop eraf?
    pub fn guide_star_visible(&self) -> bool {
        let g = self.state();
        g.mount.tracking
            && !g.mount.parked
            && !g.mount_moving()
            && !g.cfg.lens_cap
            && g.cfg.flat.is_none()
            && g.clouds_at(g.t) < 0.7
    }

    pub fn set_temperature(&self, celsius: f64) {
        self.state().cfg.temperature_c = celsius;
    }

    pub fn set_seeing(&self, fwhm_arcsec: f64) {
        self.state().cfg.seeing_arcsec = fwhm_arcsec.max(0.1);
    }

    pub fn set_sky_brightness(&self, mag_arcsec2: f64) {
        self.state().cfg.sky_mag_arcsec2 = mag_arcsec2;
    }

    /// Onscherpe sterren als donut (met deze obstructie) of als bredere Gauss.
    pub fn set_realistic_defocus(&self, on: bool, obstruction: f64) {
        let mut g = self.state();
        g.cfg.realistic_defocus = on;
        g.cfg.obstruction = obstruction.clamp(0.0, 0.9);
    }

    /// Bahtinov-masker voor de opening, of weg.
    pub fn set_bahtinov(&self, mask: Option<SimBahtinov>) {
        self.state().cfg.bahtinov = mask;
    }

    pub fn set_rotation(&self, deg: f64) {
        self.state().cfg.rotation_deg = deg;
    }

    /// Nieuwe wijsfout (indexfout van uuras en declinatie-as, boogminuten). Een eerdere sync
    /// blijft staan, dus na deze aanroep wijst de montering er weer naast.
    pub fn set_pointing_error_arcmin(&self, ra_axis: f64, dec_axis: f64) {
        self.state().cfg.pointing_error_arcmin = (ra_axis, dec_axis);
    }

    pub fn set_time_scale(&self, scale: f64) {
        self.state().cfg.time_scale = scale.max(1e-3);
    }

    /// Laat een apparaat alle aanroepen weigeren met een verbindingsfout (stekker eruit), of
    /// weer werken.
    pub fn set_offline(&self, kind: DeviceKind, offline: bool) {
        self.state().offline[kind_index(kind)] = offline;
    }

    /// Laadtoestand van de camera, als die gemeld wordt.
    pub fn battery_pct(&self) -> Option<u8> {
        self.state().battery_pct
    }

    /// Accu van de camera in de status (zoals een Canon hem meldt); `None` = geen accu.
    pub fn set_battery_pct(&self, pct: Option<u8>) {
        self.state().battery_pct = pct;
    }

    /// Nieuwe pooluitlijnfout (boogminuten, zie [`SimConfig::polar_error_arcmin`]): alsof
    /// iemand aan de hoogte- en azimutknoppen draait. De hele kop draait mee, dus het beeld
    /// verschuift.
    pub fn set_polar_error_arcmin(&self, alt: f64, az: f64) {
        self.state().cfg.polar_error_arcmin = (alt, az);
    }

    /// De pooluitlijnfout van dit moment (hoogte, azimut) in boogminuten.
    pub fn polar_error_arcmin(&self) -> (f64, f64) {
        lock(&self.0).cfg.polar_error_arcmin
    }

    /// Refractie aan of uit (zie [`SimConfig::refraction`]).
    pub fn set_refraction(&self, on: bool) {
        self.state().cfg.refraction = on;
    }

    /// Flat-field aan (met deze helderheid vanaf nu) of uit.
    pub fn set_flat(&self, flat: Option<SimFlat>) {
        let mut g = self.state();
        g.flat_t0 = g.t;
        g.cfg.flat = flat;
    }

    /// Helderheid van het flat-field nu (elektronen per seconde per pixel, midden, groen).
    pub fn flat_brightness(&self) -> Option<f64> {
        let g = self.state();
        g.flat_brightness_at(g.t)
    }

    /// Hoe vaak de montering gestopt is omdat hij te ver voorbij de meridiaan volgde.
    pub fn meridian_limit_stops(&self) -> u64 {
        self.state().limit_stops
    }

    /// Waar de optiek nu werkelijk heen wijst.
    pub fn true_pointing(&self) -> TruePointing {
        let g = self.state();
        let p = g.true_pointing_at(g.t);
        let (ra2000, dec2000) = crate::manager::jnow_to_j2000(p.ra / 15.0, p.dec, g.at(g.t));
        TruePointing {
            ra_deg: p.ra,
            dec_deg: p.dec,
            ra2000_deg: ra2000 * 15.0,
            dec2000_deg: dec2000,
            pier_side: g.true_side(),
            image_rotation_deg: p.rot,
            scale_arcsec: g.cfg.pixel_scale_arcsec(),
        }
    }

    /// Werkelijke stand van de focuser-uittrek (na speling), in stappen.
    pub fn focuser_real_position(&self) -> f64 {
        self.state().focuser.real
    }

    /// Draai met de hand aan de focusknop: de uittrek verschuift zoveel stappen, zonder dat de
    /// motor het weet (zoals bij een focuser zonder motor).
    pub fn turn_focus(&self, steps: f64) {
        let mut g = self.state();
        let max = g.cfg.focuser_max_step as f64;
        g.focuser.real = (g.focuser.real + steps).clamp(0.0, max);
        // de motor staat nu op dezelfde stand, anders springt de uittrek bij zijn volgende stap
        g.focuser.motor = g.focuser.real;
        g.focuser.target = g.focuser.real;
    }

    /// Stand van de assen van de montering (uuras, declinatie-as) in graden: de tekening van
    /// de opstelling volgt hiermee ook het richten zelf.
    pub fn axes(&self) -> (f64, f64) {
        let g = self.state();
        (g.mount.theta, g.mount.delta)
    }

    /// Beste focusstand (stappen, als werkelijke uittrek) bij de huidige temperatuur en het
    /// huidige filter.
    pub fn best_focus(&self) -> f64 {
        let g = self.state();
        g.best_focus(g.cfg.temperature_c, g.wheel.pos)
    }
}

fn kind_index(k: DeviceKind) -> usize {
    k.index()
}

/// Asstand → (uurhoek, declinatie, pierzijde), graden.
fn mech_to_hadec(theta: f64, delta: f64) -> (f64, f64, PierSide) {
    if delta <= 90.0 {
        (wrap180(theta), delta, PierSide::East)
    } else {
        (wrap180(theta + 180.0), 180.0 - delta, PierSide::West)
    }
}

/// (uurhoek, declinatie) aan deze pierzijde → asstand, met `theta` in [-90, 270).
fn hadec_to_mech(ha: f64, dec: f64, side: PierSide) -> (f64, f64) {
    let norm = |x: f64| (x + 90.0).rem_euclid(360.0) - 90.0;
    match side {
        PierSide::West => (norm(ha - 180.0), 180.0 - dec),
        _ => (norm(ha), dec),
    }
}

fn side_for_ha(ha: f64) -> PierSide {
    if wrap180(ha) >= 0.0 {
        PierSide::East
    } else {
        PierSide::West
    }
}

fn rate_deg_s(rate: TrackingRate) -> f64 {
    match rate {
        TrackingRate::Sidereal => SIDEREAL_DEG_S,
        TrackingRate::Lunar => (360.985_647 - 13.176) / 86_400.0,
        TrackingRate::Solar => 360.0 / 86_400.0,
        TrackingRate::King => 15.0369 / 3600.0,
    }
}

impl WorldState {
    fn at(&self, t: f64) -> DateTime<Utc> {
        self.epoch + Duration::microseconds((t * 1e6).round() as i64)
    }

    fn world_lst(&self, t: f64) -> f64 {
        ephem::last_deg(self.at(t), self.cfg.lon_deg)
    }

    fn mount_time(&self, t: f64) -> DateTime<Utc> {
        self.at(t + self.mount.utc_offset_s)
    }

    fn mount_lst(&self, t: f64) -> f64 {
        ephem::last_deg(self.mount_time(t), self.mount.site.1)
    }

    fn pe(&self) -> (f64, f64) {
        (
            self.cfg.pointing_error_arcmin.0 / 60.0,
            self.cfg.pointing_error_arcmin.1 / 60.0,
        )
    }

    fn true_side(&self) -> PierSide {
        let (_, _, side) = mech_to_hadec(self.mount.theta, self.mount.delta + self.pe().1);
        side
    }

    fn true_pointing_at(&self, t: f64) -> Pointing {
        let (e0, e1) = self.pe();
        let theta = self.mount.theta + e0 + self.worm_error();
        let (ha, dec, side) = mech_to_hadec(theta, self.mount.delta + e1);
        let rot = self.cfg.rotation_deg
            + self.rotator.pos
            + if side == PierSide::West { 180.0 } else { 0.0 };
        let (ha, dec, drot) = self.sky_from_mount(ha, dec);
        Pointing {
            ra: norm360(self.world_lst(t) - ha),
            dec,
            rot: norm360(rot + drot),
        }
    }

    /// Van (uurhoek, declinatie) in het stelsel van de montering naar de hemel: de scheve uuras
    /// ([`SimConfig::polar_error_arcmin`]) en refractie. Geeft (uurhoek, declinatie, extra
    /// draaiing van het beeld) in graden.
    fn sky_from_mount(&self, ha: f64, dec: f64) -> (f64, f64, f64) {
        let (alt_e, az_e) = self.cfg.polar_error_arcmin;
        if alt_e == 0.0 && az_e == 0.0 && !self.cfg.refraction {
            return (ha, dec, 0.0);
        }
        let lat = self.cfg.lat_deg;
        let north = lat >= 0.0;
        // de montering staat alsof hij op breedte lat' en met de kop een hoek d gedraaid staat
        let (lat_m, d) = if north {
            (lat + alt_e / 60.0, az_e / 60.0)
        } else {
            (lat - alt_e / 60.0, -az_e / 60.0)
        };
        let v = polar::hadec_vec(ha, dec);
        // "boven" van de montering: een klein stukje naar zijn noorden
        let eps = 1e-4;
        let n = polar::north_tangent(ha, dec);
        let u = [v[0] + eps * n[0], v[1] + eps * n[1], v[2] + eps * n[2]];
        let refr = self.cfg.refraction;
        let map = |w: [f64; 3]| {
            let mut h = polar::rot_az(polar::eq_to_neu(w, lat_m), d);
            if refr {
                h = polar::lower_by_refraction(h);
            }
            polar::neu_to_eq(h, lat)
        };
        let (vt, ut) = (map(v), map(u));
        let (ha_t, dec_t) = polar::vec_hadec(vt);
        let pa = polar::position_angle(vt, ut);
        (ha_t, dec_t, pa)
    }

    fn flat_brightness_at(&self, t: f64) -> Option<f64> {
        self.cfg
            .flat
            .as_ref()
            .map(|f| f.e_per_s * (f.change_per_s * (t - self.flat_t0)).exp())
    }

    fn clouds_at(&self, t: f64) -> f64 {
        let pass = self.cloud_pass.map_or(0.0, |(t0, dur, peak)| {
            let f = (t - t0) / dur;
            if (0.0..1.0).contains(&f) {
                // de band komt vlot op en blijft een tijd hangen
                peak * (std::f64::consts::PI * f).sin().powf(0.6)
            } else {
                0.0
            }
        });
        self.cfg.clouds.max(pass)
    }

    /// Periodieke fout van de uuras (graden) bij deze stand van de worm.
    fn worm_error(&self) -> f64 {
        let (amp, period) = self.cfg.periodic_error;
        if amp == 0.0 || period <= 0.0 {
            return 0.0;
        }
        let turn = self.mount.theta / (period * SIDEREAL_DEG_S);
        amp / 3600.0 * (std::f64::consts::TAU * turn).sin()
    }

    /// Lopen de sterren tijdens het volgen weg door de periodieke fout?
    fn drifting(&self) -> bool {
        self.cfg.periodic_error.0 != 0.0 && self.mount.tracking && self.guide.is_none()
    }

    /// Geleiden: zet de assen bij zodat de optiek op de lock-positie (plus dither) blijft. Is de
    /// montering verplaatst, dan wordt de nieuwe plek de lock-positie.
    fn guide_step(&mut self, t: f64) {
        let Some(((dx, dy), _)) = self.guide else {
            return;
        };
        if !self.mount.tracking || self.mount.parked || self.mount_moving() {
            self.guide_lock = None;
            return;
        }
        let p = self.true_pointing_at(t);
        let cos = p.dec.to_radians().cos().max(0.05);
        let (ox, oy) = (dx / 3600.0 / cos, dy / 3600.0);
        let (ra, dec) = *self.guide_lock.get_or_insert((p.ra - ox, p.dec - oy));
        let (e_ra, e_dec) = (wrap180(ra + ox - p.ra), dec + oy - p.dec);
        // een geleider haalt hoogstens een paar boogminuten in; daarna is de ster een andere
        if (e_ra * cos).hypot(e_dec) > 0.1 {
            self.guide_lock = Some((p.ra - ox, p.dec - oy));
            return;
        }
        // naar oost is RA omhoog en uurhoek omlaag
        self.mount.theta -= e_ra;
        let s = if self.mount.delta <= 90.0 { 1.0 } else { -1.0 };
        self.mount.delta += s * e_dec;
    }

    /// Wat de montering denkt: (ra graden, dec graden), in JNow.
    fn mount_radec(&self) -> (f64, f64) {
        let m = &self.mount;
        let (ha, dec, _) = mech_to_hadec(m.theta + m.sync.0, m.delta + m.sync.1);
        (norm360(self.mount_lst(self.t) - ha), dec)
    }

    fn mount_side(&self) -> PierSide {
        if self.mount.delta <= 90.0 {
            PierSide::East
        } else {
            PierSide::West
        }
    }

    fn best_focus(&self, temp: f64, filter: usize) -> f64 {
        let off = self.cfg.filters.get(filter).map(|f| f.1).unwrap_or(0);
        self.cfg.best_focus as f64
            + self.cfg.focus_drift_per_c * (temp - self.cfg.focus_reference_c)
            + off as f64
    }

    fn mount_moving(&self) -> bool {
        self.mount.slew.is_some() || self.mount.axis_rate != [0.0, 0.0]
    }

    fn moving(&self) -> bool {
        self.mount_moving()
            || self.focuser.motor != self.focuser.target
            || self.wheel.remaining_s > 0.0
    }

    fn advance_to(&mut self, now: DateTime<Utc>) {
        let target = (now - self.epoch).num_microseconds().unwrap_or(i64::MAX) as f64 * 1e-6;
        let mut steps = 0u32;
        while self.t < target - 1e-9 {
            let mut dt = target - self.t;
            if self.moving() && steps < 100_000 {
                dt = dt.min(0.2 / self.cfg.time_scale);
            }
            if let CamPhase::Exposing(e) = &self.camera {
                if e.end_t > self.t + 1e-9 {
                    dt = dt.min(e.end_t - self.t);
                }
                // de periodieke fout volgen met genoeg punten voor een glad spoor
                if self.drifting() {
                    dt = dt.min(((e.end_t - e.start_t) / 60.0).clamp(1.0, 20.0));
                }
            }
            steps += 1;
            let moving = self.mount_moving() || self.drifting();
            self.step(dt);
            self.t += dt;
            self.guide_step(self.t);
            self.after_step(moving);
        }
    }

    fn after_step(&mut self, mount_was_moving: bool) {
        let t = self.t;
        if !matches!(self.camera, CamPhase::Exposing(_)) {
            return;
        }
        let p = self.true_pointing_at(t);
        if let CamPhase::Exposing(e) = &mut self.camera {
            let done = t >= e.end_t - 1e-9;
            if mount_was_moving || done {
                if e.track.len() >= MAX_TRACK_SAMPLES {
                    // halveer: houd elk tweede punt (begin blijft)
                    let kept: Vec<Pointing> = e.track.iter().step_by(2).copied().collect();
                    e.track = kept;
                }
                e.track.push(p);
            }
            if done {
                let e = std::mem::replace(&mut self.camera, CamPhase::Idle);
                if let CamPhase::Exposing(e) = e {
                    self.camera = CamPhase::Ready(e);
                }
            }
        }
    }

    /// Leg de huidige richting vast in een lopende belichting (bij een wijziging van beweging).
    fn mark_track(&mut self) {
        let p = self.true_pointing_at(self.t);
        if let CamPhase::Exposing(e) = &mut self.camera {
            if e.track.len() < MAX_TRACK_SAMPLES {
                e.track.push(p);
            }
        }
    }

    fn step(&mut self, dt: f64) {
        self.mount_step(dt);
        self.focuser_step(dt);
        self.cfg.temperature_c += self.cfg.temp_drift_c_per_h * dt / 3600.0;
        let ts = self.cfg.time_scale;
        let w = &mut self.wheel;
        if w.remaining_s > 0.0 {
            w.remaining_s -= dt * ts;
            if w.remaining_s <= 0.0 {
                w.remaining_s = 0.0;
                w.pos = w.target;
            }
        }
        // rotator: langs de kortste weg
        let r = &mut self.rotator;
        let left = crate::angle_diff(r.target, r.pos);
        let max = ROTATOR_DEG_PER_S * dt * ts;
        if left.abs() <= max {
            r.pos = r.target;
        } else {
            r.pos = (r.pos + max * left.signum()).rem_euclid(360.0);
        }
        // klep van het flatpaneel
        let p = &mut self.panel;
        if p.cover != p.cover_target {
            let d = dt * ts / COVER_MOVE_S;
            p.cover = if p.cover_target > p.cover {
                (p.cover + d).min(p.cover_target)
            } else {
                (p.cover - d).max(p.cover_target)
            };
            self.panel_light_changed();
        }
    }

    /// Het paneel bepaalt wat de camera ziet: lamp aan = een egaal verlicht vlak, klep dicht
    /// zonder lamp = donker, klep open = de hemel.
    fn panel_light_changed(&mut self) {
        let p = &self.panel;
        let lit = p.brightness > 0;
        let closed = p.cover < 1.0;
        if lit || closed {
            let e = if lit {
                SimFlat::default().e_per_s * p.brightness as f64 / SIM_PANEL_MAX as f64
            } else {
                0.0
            };
            self.cfg.flat = Some(SimFlat {
                e_per_s: e,
                ..SimFlat::default()
            });
            self.flat_t0 = self.t;
            self.panel.owns_flat = true;
        } else if p.owns_flat {
            self.cfg.flat = None;
            self.panel.owns_flat = false;
        }
    }

    fn mount_step(&mut self, dt: f64) {
        if self.mount.parked {
            return;
        }
        let ts = self.cfg.time_scale;
        if let Some(target) = self.mount.slew {
            let (tt, td, then) = match target {
                SlewTarget::Sky { ra, dec, side } => {
                    let lst = self.mount_lst(self.t + dt);
                    let (th, de) = hadec_to_mech(wrap180(lst - ra), dec, side);
                    (
                        th - self.mount.sync.0,
                        de - self.mount.sync.1,
                        AfterSlew::Nothing,
                    )
                }
                SlewTarget::Mech { theta, delta, then } => (theta, delta, then),
            };
            let m = &mut self.mount;
            let v = self.cfg.slew_speed_deg_s * ts * dt;
            let (d0, d1) = (tt - m.theta, td - m.delta);
            m.theta += d0.clamp(-v, v);
            m.delta += d1.clamp(-v, v);
            if d0.abs() <= v && d1.abs() <= v {
                m.slew = None;
                match then {
                    AfterSlew::Park => {
                        m.parked = true;
                        m.tracking = false;
                    }
                    AfterSlew::Home => m.at_home = true,
                    AfterSlew::Nothing => {}
                }
            }
            return;
        }
        let lim = self.cfg.meridian_limit_deg;
        let m = &mut self.mount;
        if m.tracking {
            m.theta += rate_deg_s(m.rate) * dt;
        }
        if m.axis_rate[0] != 0.0 {
            m.theta -= m.axis_rate[0] * ts * dt;
        }
        if m.axis_rate[1] != 0.0 {
            let s = if m.delta <= 90.0 { 1.0 } else { -1.0 };
            m.delta = (m.delta + s * m.axis_rate[1] * ts * dt).clamp(-90.0, 270.0);
        }
        let moving = m.tracking || m.axis_rate != [0.0, 0.0];
        if moving && (m.theta > 180.0 + lim || m.theta < -lim) {
            m.theta = m.theta.clamp(-lim, 180.0 + lim);
            m.tracking = false;
            m.axis_rate = [0.0; 2];
            self.limit_stops += 1;
        }
    }

    fn focuser_step(&mut self, dt: f64) {
        let max = self.cfg.focuser_max_step as f64;
        let b = self.cfg.backlash_steps as f64;
        let v = self.cfg.focuser_speed_steps_s * self.cfg.time_scale * dt;
        let temp = self.cfg.temperature_c;
        let drift = self.cfg.focus_drift_per_c;
        let f = &mut self.focuser;
        if f.temp_comp {
            let desired = (f.tc_ref.1 + drift * (temp - f.tc_ref.0))
                .round()
                .clamp(0.0, max);
            f.target = desired;
        }
        let d = f.target - f.motor;
        if d != 0.0 {
            if d.abs() <= v {
                f.motor = f.target;
            } else {
                f.motor += v.copysign(d);
            }
            if d > 0.0 {
                f.real = f.real.max(f.motor - b);
            } else {
                f.real = f.real.min(f.motor);
            }
        }
    }

    fn check(&self, kind: DeviceKind, connected: bool) -> Result<()> {
        if self.offline[kind_index(kind)] {
            return Err(DeviceError::Io(
                tr!("Simulator: geen verbinding (uitgezet)").to_string(),
            ));
        }
        if !connected {
            return Err(DeviceError::NotConnected(
                tr!("Simulator: niet verbonden").to_string(),
            ));
        }
        Ok(())
    }
}
