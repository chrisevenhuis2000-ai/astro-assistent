//! Eigen efemeriden voor zon, maan en sterren (geen externe bibliotheek).
//!
//! Gebaseerd op de gepubliceerde algoritmen uit Jean Meeus, *Astronomical Algorithms*
//! (2e druk): siderische tijd (h. 12), nutatie (h. 22), precessie (h. 21), schijnbare
//! plaats van sterren (h. 23), zon (h. 25) en maan (h. 47, de grootste termen van ELP-2000/82).
//! De nauwkeurigheid (enkele boogseconden voor de zon, ~10" voor de maan) is ruim voldoende
//! voor planning: op- en ondergangstijden kloppen tot op enkele seconden met PyEphem.

use chrono::{DateTime, Utc};

/// Verschil TT - UT in seconden. Voor de jaren rond 2026 is dit ~69 s; een paar seconden
/// fout maakt voor de planning niets uit.
const DELTA_T_S: f64 = 69.2;

pub const DEG: f64 = std::f64::consts::PI / 180.0;

#[inline]
pub fn norm360(x: f64) -> f64 {
    x.rem_euclid(360.0)
}

/// Hoek in graden naar het bereik (-180, 180].
#[inline]
pub fn wrap180(x: f64) -> f64 {
    let y = norm360(x);
    if y > 180.0 {
        y - 360.0
    } else {
        y
    }
}

/// Juliaanse datum (UT) van een tijdstip.
pub fn julian_day(t: DateTime<Utc>) -> f64 {
    let secs = t.timestamp() as f64 + t.timestamp_subsec_nanos() as f64 * 1e-9;
    secs / 86400.0 + 2_440_587.5
}

/// Juliaanse eeuwen TT sinds J2000.0.
pub fn centuries_tt(t: DateTime<Utc>) -> f64 {
    (julian_day(t) + DELTA_T_S / 86400.0 - 2_451_545.0) / 36525.0
}

/// Nutatie in lengte en scheefheid (graden), plus de ware scheefheid van de ecliptica.
#[derive(Debug, Clone, Copy)]
pub struct Nutation {
    pub dpsi: f64,
    pub deps: f64,
    pub eps: f64,
}

pub fn nutation(t_c: f64) -> Nutation {
    let om = (125.04452 - 1934.136261 * t_c) * DEG;
    let l = (280.4665 + 36000.7698 * t_c) * DEG;
    let lm = (218.3165 + 481267.8813 * t_c) * DEG;
    let dpsi = (-17.20 * om.sin() - 1.32 * (2.0 * l).sin() - 0.23 * (2.0 * lm).sin()
        + 0.21 * (2.0 * om).sin())
        / 3600.0;
    let deps = (9.20 * om.cos() + 0.57 * (2.0 * l).cos() + 0.10 * (2.0 * lm).cos()
        - 0.09 * (2.0 * om).cos())
        / 3600.0;
    let eps0 = 23.0 + 26.0 / 60.0 + 21.448 / 3600.0
        - (46.8150 * t_c + 0.00059 * t_c * t_c - 0.001813 * t_c.powi(3)) / 3600.0;
    Nutation {
        dpsi,
        deps,
        eps: eps0 + deps,
    }
}

/// Schijnbare siderische tijd in Greenwich, in graden.
pub fn gast_deg(t: DateTime<Utc>) -> f64 {
    let jd = julian_day(t);
    let tu = (jd - 2_451_545.0) / 36525.0;
    let gmst = 280.460_618_37 + 360.985_647_366_29 * (jd - 2_451_545.0) + 0.000_387_933 * tu * tu
        - tu.powi(3) / 38_710_000.0;
    let n = nutation(centuries_tt(t));
    norm360(gmst + n.dpsi * (n.eps * DEG).cos())
}

/// Plaatselijke schijnbare siderische tijd in graden (oosterlengte positief).
pub fn last_deg(t: DateTime<Utc>, lon_deg: f64) -> f64 {
    norm360(gast_deg(t) + lon_deg)
}

/// Equatoriale coördinaten in graden, met afstand in km (0 = oneindig ver).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Equatorial {
    pub ra: f64,
    pub dec: f64,
    pub dist_km: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Horizontal {
    /// Hoogte in graden.
    pub alt: f64,
    /// Azimut in graden, vanaf noord via oost.
    pub az: f64,
}

fn ecl_to_eq(lambda: f64, beta: f64, eps: f64) -> (f64, f64) {
    let (l, b, e) = (lambda * DEG, beta * DEG, eps * DEG);
    let ra = (l.sin() * e.cos() - b.tan() * e.sin()).atan2(l.cos());
    let dec = (b.sin() * e.cos() + b.cos() * e.sin() * l.sin()).asin();
    (norm360(ra / DEG), dec / DEG)
}

/// Zon: schijnbare ecliptische lengte (graden) en afstand (AE).
pub fn sun_ecliptic(t_c: f64) -> (f64, f64) {
    let l0 = 280.46646 + 36000.76983 * t_c + 0.0003032 * t_c * t_c;
    let m = (357.52911 + 35999.05029 * t_c - 0.0001537 * t_c * t_c) * DEG;
    let e = 0.016708634 - 0.000042037 * t_c - 0.0000001267 * t_c * t_c;
    let c = (1.914602 - 0.004817 * t_c - 0.000014 * t_c * t_c) * m.sin()
        + (0.019993 - 0.000101 * t_c) * (2.0 * m).sin()
        + 0.000289 * (3.0 * m).sin();
    let true_long = l0 + c;
    let v = m + c * DEG;
    let r = 1.000001018 * (1.0 - e * e) / (1.0 + e * v.cos());
    let om = (125.04 - 1934.136 * t_c) * DEG;
    let lambda = true_long - 0.00569 - 0.00478 * om.sin();
    (norm360(lambda), r)
}

pub fn sun_equatorial(t: DateTime<Utc>) -> Equatorial {
    let tc = centuries_tt(t);
    let (lambda, r) = sun_ecliptic(tc);
    let om = (125.04 - 1934.136 * tc) * DEG;
    let eps = nutation(tc).eps - nutation(tc).deps + 0.00256 * om.cos();
    let (ra, dec) = ecl_to_eq(lambda, 0.0, eps);
    Equatorial {
        ra,
        dec,
        dist_km: r * 149_597_870.7,
    }
}

/// Schijnbare straal van de zon in graden.
pub fn sun_radius_deg(dist_km: f64) -> f64 {
    959.63 / 3600.0 / (dist_km / 149_597_870.7)
}

// --- Maan (Meeus h. 47) -----------------------------------------------------------------

// D, M, M', F, Σl (1e-6 graad), Σr (1e-3 km)
const MOON_LR: [(i8, i8, i8, i8, f64, f64); 34] = [
    (0, 0, 1, 0, 6288774.0, -20905355.0),
    (2, 0, -1, 0, 1274027.0, -3699111.0),
    (2, 0, 0, 0, 658314.0, -2955968.0),
    (0, 0, 2, 0, 213618.0, -569925.0),
    (0, 1, 0, 0, -185116.0, 48888.0),
    (0, 0, 0, 2, -114332.0, -3149.0),
    (2, 0, -2, 0, 58793.0, 246158.0),
    (2, -1, -1, 0, 57066.0, -152138.0),
    (2, 0, 1, 0, 53322.0, -170733.0),
    (2, -1, 0, 0, 45758.0, -204586.0),
    (0, 1, -1, 0, -40923.0, -129620.0),
    (1, 0, 0, 0, -34720.0, 108743.0),
    (0, 1, 1, 0, -30383.0, 104755.0),
    (2, 0, 0, -2, 15327.0, 10321.0),
    (0, 0, 1, 2, -12528.0, 0.0),
    (0, 0, 1, -2, 10980.0, 79661.0),
    (4, 0, -1, 0, 10675.0, -34782.0),
    (0, 0, 3, 0, 10034.0, -23210.0),
    (4, 0, -2, 0, 8548.0, -21636.0),
    (2, 1, -1, 0, -7888.0, 24208.0),
    (2, 1, 0, 0, -6766.0, 30824.0),
    (1, 0, -1, 0, -5163.0, -8379.0),
    (1, 1, 0, 0, 4987.0, -16675.0),
    (2, -1, 1, 0, 4036.0, -12831.0),
    (2, 0, 2, 0, 3994.0, -10445.0),
    (4, 0, 0, 0, 3861.0, -11650.0),
    (2, 0, -3, 0, 3665.0, 14403.0),
    (0, 1, -2, 0, -2689.0, -7003.0),
    (2, 0, -1, 2, -2602.0, 0.0),
    (2, -1, -2, 0, 2390.0, 10056.0),
    (1, 0, 1, 0, -2348.0, 6322.0),
    (2, -2, 0, 0, 2236.0, -9884.0),
    (0, 1, 2, 0, -2120.0, 5751.0),
    (2, -2, -1, 0, 2048.0, -4950.0),
];

// D, M, M', F, Σb (1e-6 graad)
const MOON_B: [(i8, i8, i8, i8, f64); 30] = [
    (0, 0, 0, 1, 5128122.0),
    (0, 0, 1, 1, 280602.0),
    (0, 0, 1, -1, 277693.0),
    (2, 0, 0, -1, 173237.0),
    (2, 0, -1, 1, 55413.0),
    (2, 0, -1, -1, 46271.0),
    (2, 0, 0, 1, 32573.0),
    (0, 0, 2, 1, 17198.0),
    (2, 0, 1, -1, 9266.0),
    (0, 0, 2, -1, 8822.0),
    (2, -1, 0, -1, 8216.0),
    (2, 0, -2, -1, 4324.0),
    (2, 0, 1, 1, 4200.0),
    (2, 1, 0, -1, -3359.0),
    (2, -1, -1, 1, 2463.0),
    (2, -1, 0, 1, 2211.0),
    (2, -1, -1, -1, 2065.0),
    (0, 1, -1, -1, -1870.0),
    (4, 0, -1, -1, 1828.0),
    (0, 1, 0, 1, -1794.0),
    (0, 0, 0, 3, -1749.0),
    (0, 1, -1, 1, -1565.0),
    (1, 0, 0, 1, -1491.0),
    (0, 1, 1, 1, -1475.0),
    (0, 1, 1, -1, -1410.0),
    (0, 1, 0, -1, -1344.0),
    (1, 0, 0, -1, -1335.0),
    (0, 0, 3, 1, 1107.0),
    (4, 0, 0, -1, 1021.0),
    (4, 0, -1, 1, 833.0),
];

/// Geocentrische ecliptische lengte, breedte (graden, schijnbaar) en afstand (km) van de maan.
pub fn moon_ecliptic(t_c: f64) -> (f64, f64, f64) {
    let t = t_c;
    let lp = 218.3164477 + 481267.88123421 * t - 0.0015786 * t * t + t.powi(3) / 538841.0;
    let d = 297.8501921 + 445267.1114034 * t - 0.0018819 * t * t + t.powi(3) / 545868.0;
    let m = 357.5291092 + 35999.0502909 * t - 0.0001536 * t * t;
    let mp = 134.9633964 + 477198.8675055 * t + 0.0087414 * t * t + t.powi(3) / 69699.0;
    let f = 93.2720950 + 483202.0175233 * t - 0.0036539 * t * t;
    let a1 = (119.75 + 131.849 * t) * DEG;
    let a2 = (53.09 + 479264.290 * t) * DEG;
    let a3 = (313.45 + 481266.484 * t) * DEG;
    let e = 1.0 - 0.002516 * t - 0.0000074 * t * t;
    let ef = |mc: i8| match mc.abs() {
        1 => e,
        2 => e * e,
        _ => 1.0,
    };
    let (mut sl, mut sr, mut sb) = (0.0, 0.0, 0.0);
    for &(cd, cm, cmp, cf, l, r) in MOON_LR.iter() {
        let arg = (cd as f64 * d + cm as f64 * m + cmp as f64 * mp + cf as f64 * f) * DEG;
        sl += l * ef(cm) * arg.sin();
        sr += r * ef(cm) * arg.cos();
    }
    for &(cd, cm, cmp, cf, b) in MOON_B.iter() {
        let arg = (cd as f64 * d + cm as f64 * m + cmp as f64 * mp + cf as f64 * f) * DEG;
        sb += b * ef(cm) * arg.sin();
    }
    let (lpr, mpr, fr) = (lp * DEG, mp * DEG, f * DEG);
    sl += 3958.0 * a1.sin() + 1962.0 * (lpr - fr).sin() + 318.0 * a2.sin();
    sb += -2235.0 * lpr.sin()
        + 382.0 * a3.sin()
        + 175.0 * (a1 - fr).sin()
        + 175.0 * (a1 + fr).sin()
        + 127.0 * (lpr - mpr).sin()
        - 115.0 * (lpr + mpr).sin();
    let n = nutation(t);
    let lambda = norm360(lp + sl / 1e6 + n.dpsi);
    let beta = sb / 1e6;
    let dist = 385000.56 + sr / 1000.0;
    (lambda, beta, dist)
}

pub fn moon_equatorial(t: DateTime<Utc>) -> Equatorial {
    let tc = centuries_tt(t);
    let (l, b, d) = moon_ecliptic(tc);
    let (ra, dec) = ecl_to_eq(l, b, nutation(tc).eps);
    Equatorial {
        ra,
        dec,
        dist_km: d,
    }
}

/// Schijnbare straal van de maan in graden.
pub fn moon_radius_deg(dist_km: f64) -> f64 {
    (1737.4 / dist_km).asin() / DEG
}

/// Verlicht deel van de maan (0..100 %) en of de maan wassend is.
pub fn moon_phase(t: DateTime<Utc>) -> (f64, bool) {
    let tc = centuries_tt(t);
    let (lm, bm, dm) = moon_ecliptic(tc);
    let (ls, rs) = sun_ecliptic(tc);
    let cos_psi = (bm * DEG).cos() * ((lm - ls) * DEG).cos();
    let psi = cos_psi.clamp(-1.0, 1.0).acos();
    let r = rs * 149_597_870.7;
    let i = (r * psi.sin()).atan2(dm - r * psi.cos());
    let k = (1.0 + i.cos()) / 2.0;
    (k * 100.0, norm360(lm - ls) < 180.0)
}

// --- Sterren: van J2000 naar de schijnbare plaats van nu ---------------------------------

/// Precessie van J2000.0 naar de equinox van datum (Meeus 21.2/21.3).
pub fn precess_from_j2000(ra: f64, dec: f64, t_c: f64) -> (f64, f64) {
    let t = t_c;
    let zeta = (2306.2181 * t + 0.30188 * t * t + 0.017998 * t.powi(3)) / 3600.0 * DEG;
    let z = (2306.2181 * t + 1.09468 * t * t + 0.018203 * t.powi(3)) / 3600.0 * DEG;
    let theta = (2004.3109 * t - 0.42665 * t * t - 0.041833 * t.powi(3)) / 3600.0 * DEG;
    let (a0, d0) = (ra * DEG, dec * DEG);
    let a = d0.cos() * (a0 + zeta).sin();
    let b = theta.cos() * d0.cos() * (a0 + zeta).cos() - theta.sin() * d0.sin();
    let c = theta.sin() * d0.cos() * (a0 + zeta).cos() + theta.cos() * d0.sin();
    let ra_n = a.atan2(b) + z;
    let dec_n = if c.abs() > 0.99 {
        (a * a + b * b).sqrt().acos().copysign(c)
    } else {
        c.asin()
    };
    (norm360(ra_n / DEG), dec_n / DEG)
}

/// Schijnbare plaats (precessie, nutatie en jaarlijkse aberratie) van een J2000-positie.
pub fn apparent_place(ra2000: f64, dec2000: f64, t: DateTime<Utc>) -> Equatorial {
    let tc = centuries_tt(t);
    let (ra, dec) = precess_from_j2000(ra2000, dec2000, tc);
    let n = nutation(tc);
    let (a, d, e) = (ra * DEG, dec * DEG, n.eps * DEG);
    let d_ra1 = (e.cos() + e.sin() * a.sin() * d.tan()) * n.dpsi - a.cos() * d.tan() * n.deps;
    let d_dec1 = e.sin() * a.cos() * n.dpsi + a.sin() * n.deps;
    let (ls, _) = sun_ecliptic(tc);
    let l = ls * DEG;
    let kappa = 20.49552 / 3600.0;
    let d_ra2 = -kappa * (a.cos() * l.cos() * e.cos() + a.sin() * l.sin()) / d.cos();
    let d_dec2 = -kappa
        * (l.cos() * e.cos() * (e.tan() * d.cos() - a.sin() * d.sin())
            + a.cos() * d.sin() * l.sin());
    Equatorial {
        ra: norm360(ra + d_ra1 + d_ra2),
        dec: dec + d_dec1 + d_dec2,
        dist_km: 0.0,
    }
}

// --- Waarnemer ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
pub struct Observer {
    pub lat: f64,
    pub lon: f64,
    pub elevation_m: f64,
}

impl Observer {
    pub fn new(lat: f64, lon: f64, elevation_m: f64) -> Self {
        Self {
            lat,
            lon,
            elevation_m,
        }
    }

    /// Topocentrische equatoriale coördinaten (parallax), alleen van belang voor de maan.
    pub fn topocentric(&self, eq: Equatorial, t: DateTime<Utc>) -> Equatorial {
        if eq.dist_km <= 0.0 {
            return eq;
        }
        let phi = self.lat * DEG;
        let u = (0.996_647_19 * phi.tan()).atan();
        let h = self.elevation_m / 6_378_140.0;
        let rho_s = 0.996_647_19 * u.sin() + h * phi.sin();
        let rho_c = u.cos() + h * phi.cos();
        let re = 6378.14;
        let lst = last_deg(t, self.lon) * DEG;
        let (a, d) = (eq.ra * DEG, eq.dec * DEG);
        let x = eq.dist_km * d.cos() * a.cos() - re * rho_c * lst.cos();
        let y = eq.dist_km * d.cos() * a.sin() - re * rho_c * lst.sin();
        let z = eq.dist_km * d.sin() - re * rho_s;
        let r = (x * x + y * y + z * z).sqrt();
        Equatorial {
            ra: norm360(y.atan2(x) / DEG),
            dec: (z / r).asin() / DEG,
            dist_km: r,
        }
    }

    /// Hoogte en azimut van een (schijnbare, topocentrische) positie.
    pub fn horizontal(&self, eq: Equatorial, t: DateTime<Utc>) -> Horizontal {
        let ha = (last_deg(t, self.lon) - eq.ra) * DEG;
        let (phi, d) = (self.lat * DEG, eq.dec * DEG);
        let alt = (phi.sin() * d.sin() + phi.cos() * d.cos() * ha.cos())
            .clamp(-1.0, 1.0)
            .asin();
        let az = (-d.cos() * ha.sin()).atan2(d.sin() * phi.cos() - d.cos() * ha.cos() * phi.sin());
        Horizontal {
            alt: alt / DEG,
            az: norm360(az / DEG),
        }
    }

    /// Uurhoek in uren (0..24).
    pub fn hour_angle_h(&self, ra_deg: f64, t: DateTime<Utc>) -> f64 {
        norm360(last_deg(t, self.lon) - ra_deg) / 15.0
    }

    pub fn sun(&self, t: DateTime<Utc>) -> Horizontal {
        self.horizontal(sun_equatorial(t), t)
    }

    pub fn moon_topocentric(&self, t: DateTime<Utc>) -> Equatorial {
        self.topocentric(moon_equatorial(t), t)
    }

    pub fn moon(&self, t: DateTime<Utc>) -> Horizontal {
        self.horizontal(self.moon_topocentric(t), t)
    }
}

/// Hoekafstand tussen twee posities, in graden.
pub fn separation(a: Equatorial, b: Equatorial) -> f64 {
    let (a1, d1, a2, d2) = (a.ra * DEG, a.dec * DEG, b.ra * DEG, b.dec * DEG);
    // haversine: nauwkeurig ook bij kleine hoeken
    let h = ((d2 - d1) / 2.0).sin().powi(2) + d1.cos() * d2.cos() * ((a2 - a1) / 2.0).sin().powi(2);
    2.0 * h.sqrt().min(1.0).asin() / DEG
}

// --- Refractie -----------------------------------------------------------------------------

/// Standaarddruk (hPa) en -temperatuur (°C) van de refractieformules hieronder.
pub const REFRACTION_STANDARD: (f64, f64) = (1010.0, 10.0);

/// Factor voor andere druk en temperatuur (Meeus, *Astronomical Algorithms*, h. 16).
fn refraction_scale(pressure_hpa: f64, temp_c: f64) -> f64 {
    (pressure_hpa / 1010.0) * (283.0 / (273.0 + temp_c))
}

/// Refractie in graden bij een **schijnbare** hoogte (graden): hoeveel een ster hoger staat dan
/// zonder atmosfeer. Formule van Bennett met de verbetering uit Meeus (16.3 en de opmerking
/// erbij, nauwkeurig tot ≈ 1″ boven 15°), geschaald naar druk en temperatuur. Onder −1° (onder
/// de horizon) 0.
pub fn refraction_deg(apparent_alt_deg: f64, pressure_hpa: f64, temp_c: f64) -> f64 {
    let h = apparent_alt_deg.min(90.0);
    if h < -1.0 {
        return 0.0;
    }
    let r = 1.0 / ((h + 7.31 / (h + 4.4)) * DEG).tan();
    let r = r - 0.06 * ((14.7 * r + 13.0) * DEG).sin();
    (r.max(0.0) / 60.0) * refraction_scale(pressure_hpa, temp_c)
}

/// Schijnbare hoogte bij een ware (geometrische) hoogte, graden.
pub fn apparent_altitude(true_alt_deg: f64, pressure_hpa: f64, temp_c: f64) -> f64 {
    // vaste punt: h_app = h_true + R(h_app); convergeert snel (R verandert langzaam)
    let mut h = true_alt_deg;
    for _ in 0..8 {
        h = true_alt_deg + refraction_deg(h, pressure_hpa, temp_c);
    }
    h
}

/// Ware hoogte bij een schijnbare hoogte, graden.
pub fn true_altitude(apparent_alt_deg: f64, pressure_hpa: f64, temp_c: f64) -> f64 {
    apparent_alt_deg - refraction_deg(apparent_alt_deg, pressure_hpa, temp_c)
}

/// Gemiddelde luchtdruk op een hoogte boven zeeniveau (barometrische formule, schaalhoogte
/// ≈ 8,4 km), hPa.
pub fn pressure_at_elevation(elevation_m: f64) -> f64 {
    1013.25 * (-elevation_m.max(-400.0) / 8_400.0).exp()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn refraction_against_published_values() {
        let (p, t) = REFRACTION_STANDARD;
        // klassieke formule R = 58,3″ tan z − 0,067″ tan³ z (Smart, *Textbook on Spherical
        // Astronomy*): op 45° hoogte 58,2″
        let r45 = refraction_deg(45.0, p, t) * 3600.0;
        assert!((r45 - 58.2).abs() < 1.0, "45°: {r45}″");
        // de bekende horizontale refractie van ongeveer 34′
        let r0 = refraction_deg(0.0, p, t) * 60.0;
        assert!((r0 - 34.0).abs() < 1.0, "horizon: {r0}′");
        // 30°: klassiek 58,3 tan 60° − 0,067 tan³ 60° = 100,6″
        let r30 = refraction_deg(30.0, p, t) * 3600.0;
        assert!((r30 - 100.6).abs() < 1.5, "30°: {r30}″");
        // heen en terug
        for h in [5.0, 20.0, 52.37, 80.0] {
            let app = apparent_altitude(h, p, t);
            assert!((true_altitude(app, p, t) - h).abs() * 3600.0 < 0.05);
        }
        // kouder en hogere druk: meer refractie
        assert!(refraction_deg(45.0, 1030.0, -10.0) > refraction_deg(45.0, p, t));
        assert!((pressure_at_elevation(0.0) - 1013.25).abs() < 1e-9);
        assert!((pressure_at_elevation(840.0) - 916.8).abs() < 0.5);
    }

    #[test]
    fn meeus_example_moon_47a() {
        // Meeus vb. 47.a: 1992-04-12 0h TD: λ = 133.162655, β = -3.229126, Δ = 368409.7 km
        let jd_tt = 2448724.5;
        let tc = (jd_tt - 2451545.0) / 36525.0;
        let (l, b, d) = moon_ecliptic(tc);
        assert!((l - 133.162655).abs() < 0.01, "lengte {l}");
        assert!((b + 3.229126).abs() < 0.01, "breedte {b}");
        assert!((d - 368409.7).abs() < 50.0, "afstand {d}");
    }

    #[test]
    fn meeus_example_sun_25a() {
        // Meeus vb. 25.a: 1992-10-13 0h TD: schijnbare λ = 199.90895 (lage nauwkeurigheid)
        let tc = (2448908.5 - 2451545.0) / 36525.0;
        let (l, r) = sun_ecliptic(tc);
        assert!((l - 199.90895).abs() < 0.002, "{l}");
        assert!((r - 0.99766).abs() < 1e-4, "{r}");
    }

    #[test]
    fn meeus_example_sidereal_12a() {
        // Meeus vb. 12.a: 1987-04-10 0h UT, GMST = 13h10m46.3668s
        let t = Utc.with_ymd_and_hms(1987, 4, 10, 0, 0, 0).unwrap();
        let gmst_h = (gast_deg(t) - {
            let n = nutation(centuries_tt(t));
            n.dpsi * (n.eps * DEG).cos()
        }) / 15.0;
        let expect = 13.0 + 10.0 / 60.0 + 46.3668 / 3600.0;
        assert!((gmst_h - expect).abs() * 3600.0 < 0.1, "{gmst_h}");
    }

    #[test]
    fn separation_basic() {
        let a = Equatorial {
            ra: 10.0,
            dec: 0.0,
            dist_km: 0.0,
        };
        let b = Equatorial {
            ra: 20.0,
            dec: 0.0,
            dist_km: 0.0,
        };
        assert!((separation(a, b) - 10.0).abs() < 1e-9);
    }
}
