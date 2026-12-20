//! Planning van een nacht: duisternis, maan, hoogte van doelen, meridian flip en Polaris.
//!
//! Dezelfde regels als `astroassist/astro.py`, zodat de Rust- en de Python-app hetzelfde zeggen.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use crate::catalog::Target;
use crate::ephem::{self, apparent_place, separation, Equatorial, Observer};
use crate::settings::Optics;

/// Minimale hoogte op deze azimut volgens het horizonprofiel (lineair, rondlopend).
pub fn horizon_alt(horizon: &[[f64; 2]], az_deg: f64) -> f64 {
    if horizon.is_empty() {
        return 0.0;
    }
    let mut pts: Vec<(f64, f64)> = horizon
        .iter()
        .map(|p| (p[0].rem_euclid(360.0), p[1]))
        .collect();
    pts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if pts.len() == 1 {
        return pts[0].1;
    }
    let az = az_deg.rem_euclid(360.0);
    let last = *pts.last().unwrap();
    let first = pts[0];
    let mut ext = vec![(last.0 - 360.0, last.1)];
    ext.extend(pts.iter().copied());
    ext.push((first.0 + 360.0, first.1));
    for w in ext.windows(2) {
        let ((a0, h0), (a1, h1)) = (w[0], w[1]);
        if a0 <= az && az <= a1 {
            if a1 == a0 {
                return h0;
            }
            return h0 + (h1 - h0) * (az - a0) / (a1 - a0);
        }
    }
    first.1
}

/// Zoek het eerste moment na `start` waarop `f(t)` door nul gaat in de gevraagde richting
/// (stijgend voor opkomst, dalend voor ondergang). Zoekt maximaal `window`.
fn crossing<F: Fn(DateTime<Utc>) -> f64>(
    f: F,
    start: DateTime<Utc>,
    rising: bool,
    window: Duration,
) -> Option<DateTime<Utc>> {
    let step = Duration::minutes(10);
    let mut t0 = start;
    let mut v0 = f(t0);
    while t0 - start < window {
        let t1 = t0 + step;
        let v1 = f(t1);
        let hit = if rising {
            v0 < 0.0 && v1 >= 0.0
        } else {
            v0 >= 0.0 && v1 < 0.0
        };
        if hit {
            let (mut lo, mut hi) = (t0, t1);
            for _ in 0..40 {
                let mid = lo + (hi - lo) / 2;
                let vm = f(mid);
                let before = if rising { vm < 0.0 } else { vm >= 0.0 };
                if before {
                    lo = mid;
                } else {
                    hi = mid;
                }
                if hi - lo < Duration::milliseconds(200) {
                    break;
                }
            }
            return Some(lo + (hi - lo) / 2);
        }
        t0 = t1;
        v0 = v1;
    }
    None
}

const SEARCH: i64 = 30; // uur

/// Zon: bovenrand op -0°34' (geen refractie), zoals PyEphem met horizon "-0:34".
fn sun_limb_event(o: &Observer, start: DateTime<Utc>, rising: bool) -> Option<DateTime<Utc>> {
    let h = -34.0 / 60.0;
    crossing(
        |t| {
            let eq = ephem::sun_equatorial(t);
            o.horizontal(eq, t).alt + ephem::sun_radius_deg(eq.dist_km) - h
        },
        start,
        rising,
        Duration::hours(SEARCH),
    )
}

/// Zon: middelpunt op een vaste hoogte (schemering: -6° burgerlijk, -12° nautisch, -18°
/// astronomisch). Eerste moment na `start`, binnen 30 uur.
pub fn sun_center_event(
    o: &Observer,
    alt: f64,
    start: DateTime<Utc>,
    rising: bool,
) -> Option<DateTime<Utc>> {
    crossing(
        |t| o.sun(t).alt - alt,
        start,
        rising,
        Duration::hours(SEARCH),
    )
}

/// Maan: bovenrand op de wiskundige horizon.
fn moon_event(o: &Observer, start: DateTime<Utc>, rising: bool) -> Option<DateTime<Utc>> {
    crossing(
        |t| {
            let eq = o.moon_topocentric(t);
            o.horizontal(eq, t).alt + ephem::moon_radius_deg(eq.dist_km)
        },
        start,
        rising,
        Duration::hours(SEARCH),
    )
}

/// Eén nacht: van zonsondergang tot zonsopkomst.
#[derive(Debug, Clone, Serialize)]
pub struct Night {
    pub sunset: DateTime<Utc>,
    pub sunrise: DateTime<Utc>,
    /// Einde astronomische schemering (zon -18°). `None` als het niet echt donker wordt.
    pub dark_start: Option<DateTime<Utc>>,
    pub dark_end: Option<DateTime<Utc>>,
    /// Verlicht deel van de maan, 0..100 %.
    pub moon_illum: f64,
    pub moonrise: Option<DateTime<Utc>>,
    pub moonset: Option<DateTime<Utc>>,
    /// Hoogte van de maan elke 10 minuten.
    pub moon_alt: Vec<(DateTime<Utc>, f64)>,
    /// Azimut van de maan op dezelfde tijden als `moon_alt`.
    pub moon_az: Vec<f64>,
    pub dark_hours: f64,
    pub moonless_dark_hours: f64,
    pub moon_waxing: bool,
}

/// Nacht die begint op de avond na `noon` (geef het plaatselijke middaguur in UTC).
pub fn night_for(lat: f64, lon: f64, elevation: f64, noon: DateTime<Utc>) -> Night {
    let o = Observer::new(lat, lon, elevation);
    let sunset = sun_limb_event(&o, noon, false).unwrap_or(noon + Duration::hours(6));
    let sunrise = sun_limb_event(&o, sunset, true).unwrap_or(sunset + Duration::hours(12));
    let mut dark_start = sun_center_event(&o, -18.0, noon, false);
    let mut dark_end = dark_start.and_then(|d| sun_center_event(&o, -18.0, d, true));
    if matches!(dark_start, Some(d) if d > sunrise) {
        dark_start = None;
        dark_end = None;
    }

    let mid = sunset + (sunrise - sunset) / 2;
    let (illum, waxing) = ephem::moon_phase(mid);
    let moonrise = moon_event(&o, sunset, true);
    let moonset = moon_event(&o, sunset, false);

    let mut samples = Vec::new();
    let mut moon_az = Vec::new();
    let mut t = sunset;
    while t <= sunrise {
        let m = o.moon(t);
        samples.push((t, m.alt));
        moon_az.push(m.az);
        t += Duration::minutes(10);
    }

    let (mut dark_h, mut moonless) = (0.0, 0.0);
    if let (Some(ds), Some(de)) = (dark_start, dark_end) {
        dark_h = (de - ds).num_milliseconds() as f64 / 3.6e6;
        for &(t0, alt) in &samples {
            if ds <= t0 && t0 < de && alt < -0.5 {
                moonless += 10.0 / 60.0;
            }
        }
    }
    Night {
        sunset,
        sunrise,
        dark_start,
        dark_end,
        moon_illum: illum,
        moonrise,
        moonset,
        moon_alt: samples,
        moon_az,
        dark_hours: dark_h,
        moonless_dark_hours: moonless,
        moon_waxing: waxing,
    }
}

/// Beeldveld (breedte, hoogte) in graden.
pub fn fov_deg(optics: &Optics) -> (f64, f64) {
    let f = optics.focal_length_mm;
    let w = 2.0 * (optics.sensor_w_mm / (2.0 * f)).atan().to_degrees();
    let h = 2.0 * (optics.sensor_h_mm / (2.0 * f)).atan().to_degrees();
    (w, h)
}

/// Pixelschaal in boogseconden per pixel.
pub fn pixel_scale(optics: &Optics) -> f64 {
    206.265 * optics.pixel_um / optics.focal_length_mm
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetPlan {
    pub target: Target,
    /// (tijd, hoogte, azimut) elke 10 minuten.
    pub curve: Vec<(DateTime<Utc>, f64, f64)>,
    /// Per punt van `curve`: in het donker en boven de horizon.
    pub usable: Vec<bool>,
    /// Doorgang door de meridiaan (= moment van de meridian flip).
    pub transit: Option<DateTime<Utc>>,
    pub transit_alt: f64,
    pub max_alt: f64,
    /// Uren in het donker en boven de balkonhorizon.
    pub usable_hours: f64,
    pub usable_from: Option<DateTime<Utc>>,
    pub usable_to: Option<DateTime<Utc>>,
    pub moon_sep: f64,
    /// Grootste afmeting gedeeld door het beeldveld (1.0 = vult het beeld).
    pub fov_fill: f64,
}

/// Volgende bovendoorgang door de meridiaan na `start`.
pub fn next_transit(
    o: &Observer,
    ra2000: f64,
    dec2000: f64,
    start: DateTime<Utc>,
) -> DateTime<Utc> {
    let mut t = start;
    let mut first = true;
    for _ in 0..4 {
        let eq = apparent_place(ra2000, dec2000, t);
        let ha = o.hour_angle_h(eq.ra, t); // 0..24
        let dh = if first {
            (24.0 - ha) % 24.0
        } else {
            -ephem::wrap180(ha * 15.0) / 15.0
        };
        first = false;
        let secs = dh * 3600.0 / 1.002_737_909_35;
        t += Duration::milliseconds((secs * 1000.0) as i64);
    }
    t
}

pub fn plan_target(
    t: &Target,
    lat: f64,
    lon: f64,
    elevation: f64,
    night: &Night,
    horizon: &[[f64; 2]],
    optics: &Optics,
) -> TargetPlan {
    let o = Observer::new(lat, lon, elevation);
    let (ra, dec) = (t.ra_h * 15.0, t.dec_d);
    let mut curve = Vec::new();
    let mut usable = Vec::new();
    let mut mask = Vec::new();
    let mut t0 = night.sunset;
    while t0 <= night.sunrise {
        let h = o.horizontal(apparent_place(ra, dec, t0), t0);
        curve.push((t0, h.alt, h.az));
        let dark = match (night.dark_start, night.dark_end) {
            (Some(ds), Some(de)) => ds <= t0 && t0 <= de,
            _ => false,
        };
        let ok = dark && h.alt >= horizon_alt(horizon, h.az);
        mask.push(ok);
        if ok {
            usable.push(t0);
        }
        t0 += Duration::minutes(10);
    }

    let mut transit = Some(next_transit(&o, ra, dec, night.sunset - Duration::hours(2)));
    if matches!(transit, Some(tr) if tr > night.sunrise + Duration::hours(2)) {
        transit = None;
    }
    let transit_alt = 90.0 - (lat - t.dec_d).abs();

    let mid = night.sunset + (night.sunrise - night.sunset) / 2;
    let star = apparent_place(ra, dec, mid);
    let moon = o.moon_topocentric(mid);
    let sep = separation(
        star,
        Equatorial {
            dist_km: 0.0,
            ..moon
        },
    );

    let (fw, fh) = fov_deg(optics);
    let fill = (t.size_w / 60.0 / fw).max(t.size_h / 60.0 / fh);
    let step = Duration::minutes(10);
    TargetPlan {
        target: t.clone(),
        max_alt: curve.iter().map(|c| c.1).fold(-90.0, f64::max),
        curve,
        usable: mask,
        transit,
        transit_alt,
        usable_hours: usable.len() as f64 * 10.0 / 60.0,
        usable_from: usable.first().copied(),
        usable_to: usable.last().map(|u| *u + step),
        moon_sep: sep,
        fov_fill: fill,
    }
}

// --- Polaris voor de poolzoeker ------------------------------------------------------------

/// Polaris, J2000 (Hipparcos): RA 2h31m49.09s, Dec +89°15'50.8".
pub const POLARIS_RA2000: f64 = (2.0 + 31.0 / 60.0 + 49.09 / 3600.0) * 15.0;
pub const POLARIS_DEC2000: f64 = 89.0 + 15.0 / 60.0 + 50.8 / 3600.0;
/// Eigenbeweging (mas/jaar) van Polaris: µα* = 44.48, µδ = -11.85.
const POLARIS_PM: (f64, f64) = (44.48, -11.85);

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PolarisPosition {
    /// Uurhoek van Polaris (0..24).
    pub hour_angle_h: f64,
    /// Klokstand zoals met het blote oog richting noorden (12 = boven).
    pub clock_sky: f64,
    /// Klokstand in een omkerende poolzoeker.
    pub clock_scope: f64,
    /// Afstand van Polaris tot de pool in graden.
    pub distance_deg: f64,
    pub lst_h: f64,
}

pub fn polaris_position(lat: f64, lon: f64, when: DateTime<Utc>) -> PolarisPosition {
    let o = Observer::new(lat, lon, 0.0);
    let years = (ephem::julian_day(when) - 2_451_545.0) / 365.25;
    let dec0 = POLARIS_DEC2000 + POLARIS_PM.1 / 3.6e6 * years;
    let ra0 = POLARIS_RA2000 + POLARIS_PM.0 / 3.6e6 * years / (dec0 * ephem::DEG).cos();
    let eq = apparent_place(ra0, dec0, when);
    let lst_h = ephem::last_deg(when, lon) / 15.0;
    let ha = (lst_h - eq.ra / 15.0).rem_euclid(24.0);
    let clock_sky = (12.0 - ha / 2.0).rem_euclid(12.0);
    let clock_scope = (clock_sky + 6.0).rem_euclid(12.0);
    let _ = o;
    PolarisPosition {
        hour_angle_h: ha,
        clock_sky,
        clock_scope,
        distance_deg: 90.0 - eq.dec,
        lst_h,
    }
}

/// Klokstand als tekst, bv. `3:45`.
pub fn clock_str(c: f64) -> String {
    let mut h = (c as i64).rem_euclid(12);
    if h == 0 {
        h = 12;
    }
    let mut m = ((c - c.trunc()) * 60.0).round() as i64;
    if m == 60 {
        h = h % 12 + 1;
        m = 0;
    }
    format!("{h}:{m:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_interpolates_and_wraps() {
        let hz = [[0.0, 10.0], [90.0, 30.0], [270.0, 20.0]];
        assert!((horizon_alt(&hz, 45.0) - 20.0).abs() < 1e-9);
        assert!((horizon_alt(&hz, 315.0) - 15.0).abs() < 1e-9);
        assert_eq!(horizon_alt(&[], 10.0), 0.0);
    }

    #[test]
    fn clock_strings() {
        assert_eq!(clock_str(0.0), "12:00");
        assert_eq!(clock_str(3.75), "3:45");
        assert_eq!(clock_str(11.9999), "12:00");
    }

    #[test]
    fn fov_for_6d_at_731mm() {
        let (w, h) = fov_deg(&Optics::default());
        assert!(
            (w - 2.805).abs() < 0.01 && (h - 1.873).abs() < 0.01,
            "{w} {h}"
        );
        assert!((pixel_scale(&Optics::default()) - 1.845).abs() < 0.01);
    }
}
