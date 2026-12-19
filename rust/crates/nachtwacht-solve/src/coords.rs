//! Coördinaten rond het oplossen: J2000 ↔ "van de dag" (JNow) en afstanden en richtingen
//! aan de hemel. Alles in graden.
//!
//! Monteringen melden meestal JNow; de catalogus en de oplossing zijn J2000 (ICRS). De
//! omrekening is dezelfde als in [`nachtwacht_devices::manager::j2000_to_jnow`] (die werkt in
//! uren) en gebruikt [`nachtwacht_core::ephem`]:
//! - **precessie** IAU 1976 (Lieske), zoals in Meeus, *Astronomical Algorithms*, hfst. 21;
//! - **nutatie** met de vier grootste termen (Meeus hfst. 22, nauwkeurig tot ≈ 0,5″);
//! - **jaarlijkse aberratie** (Meeus hfst. 23, ≈ 20″).
//!
//! Niet meegenomen: refractie, dagelijkse aberratie en lichtafbuiging (alle < 1″ of voor een
//! montering niet relevant). [`precess_mean`] geeft alleen de precessie (gemiddelde plaats).

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem;

use crate::wcs::{dot, unit, Tangent};

/// J2000 → schijnbare plaats van de dag (precessie, nutatie, aberratie).
pub fn j2000_to_jnow(ra_deg: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
    let (ra_h, dec) = nachtwacht_devices::manager::j2000_to_jnow(ra_deg / 15.0, dec_deg, t);
    (ra_h * 15.0, dec)
}

/// Schijnbare plaats van de dag → J2000 (de omgekeerde van [`j2000_to_jnow`], iteratief,
/// beter dan 0,01″).
pub fn jnow_to_j2000(ra_deg: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
    let (ra_h, dec) = nachtwacht_devices::manager::jnow_to_j2000(ra_deg / 15.0, dec_deg, t);
    (ra_h * 15.0, dec)
}

/// Alleen precessie van J2000.0 naar de gemiddelde equinox van `t`.
pub fn precess_mean(ra_deg: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
    ephem::precess_from_j2000(ra_deg, dec_deg, ephem::centuries_tt(t))
}

/// Juliaans jaartal (bijv. 2026.97) van een tijdstip, voor de eigenbeweging.
pub fn julian_year(t: DateTime<Utc>) -> f64 {
    2000.0 + (ephem::julian_day(t) - 2_451_545.0) / 365.25
}

/// Hoekafstand in graden.
pub fn separation_deg(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let (a, b) = (unit(ra1, dec1), unit(ra2, dec2));
    // atan2 van |a×b| en a·b: nauwkeurig bij kleine en grote hoeken
    let c = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    dot(c, c).sqrt().atan2(dot(a, b)).to_degrees()
}

/// Positiehoek van punt 2 gezien vanuit punt 1, van noord via oost, 0..360°.
pub fn position_angle_deg(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    let (d1, d2) = (dec1.to_radians(), dec2.to_radians());
    let da = (ra2 - ra1).to_radians();
    let y = da.sin() * d2.cos();
    let x = d1.cos() * d2.sin() - d1.sin() * d2.cos() * da.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

/// Afstand van een punt (bijv. het opgeloste midden) tot een doel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offset {
    /// Hoekafstand in boogseconden.
    pub separation_arcsec: f64,
    /// Richting naar het doel, van noord via oost, graden.
    pub position_angle_deg: f64,
    /// Naar het doel: zoveel naar het oosten (ΔRA·cos δ, raakvlak rond het punt), ″.
    pub east_arcsec: f64,
    /// Naar het doel: zoveel naar het noorden (raakvlak rond het punt), ″.
    pub north_arcsec: f64,
    /// Verschil in RA (doel − punt) in graden, −180..180 (zonder cos δ).
    pub d_ra_deg: f64,
    /// Verschil in Dec (doel − punt) in graden.
    pub d_dec_deg: f64,
}

/// Hoe ver en in welke richting `to` ligt vanaf `from` (beide RA/Dec in graden, zelfde
/// equinox).
pub fn offset(from: (f64, f64), to: (f64, f64)) -> Offset {
    let t = Tangent::new(from.0, from.1);
    let (e, n) = t
        .project(to.0, to.1)
        .map(|(x, y)| (x * 3600.0, y * 3600.0))
        .unwrap_or((f64::NAN, f64::NAN));
    Offset {
        separation_arcsec: separation_deg(from.0, from.1, to.0, to.1) * 3600.0,
        position_angle_deg: position_angle_deg(from.0, from.1, to.0, to.1),
        east_arcsec: e,
        north_arcsec: n,
        d_ra_deg: (to.0 - from.0 + 540.0).rem_euclid(360.0) - 180.0,
        d_dec_deg: to.1 - from.1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn hms(h: f64, m: f64, s: f64) -> f64 {
        (h + m / 60.0 + s / 3600.0) * 15.0
    }
    fn dms(d: f64, m: f64, s: f64) -> f64 {
        d.signum() * (d.abs() + m / 60.0 + s / 3600.0)
    }

    /// Meeus, *Astronomical Algorithms* (2e druk), voorbeeld 21.b: θ Persei van J2000.0
    /// naar 2028 nov 13,19 TD. Eigenbeweging eerst zelf toegepast (+0,03425 s/jaar,
    /// −0,0895″/jaar over 28,86705 jaar), dan alleen de precessie.
    #[test]
    fn precession_matches_meeus_example_21b() {
        let years = 28.867_05;
        let ra = hms(2.0, 44.0, 11.986 + 0.03425 * years);
        let dec = dms(49.0, 13.0, 42.48 - 0.0895 * years);
        // 2028-11-13 04:33:36 TD ≈ 04:32:27 UTC (ΔT van ephem: 69,2 s)
        let t = Utc.with_ymd_and_hms(2028, 11, 13, 4, 32, 27).unwrap()
            + chrono::Duration::milliseconds(200);
        let (r, d) = precess_mean(ra, dec, t);
        let (er, ed) = (hms(2.0, 46.0, 11.331), dms(49.0, 20.0, 54.54));
        assert!(
            ((r - er) * 3600.0 * dec.to_radians().cos()).abs() < 0.05,
            "RA {} ″",
            (r - er) * 3600.0
        );
        assert!(
            ((d - ed) * 3600.0).abs() < 0.05,
            "Dec {} ″",
            (d - ed) * 3600.0
        );
    }

    /// Meeus voorbeeld 23.a: schijnbare plaats van θ Persei (met nutatie en aberratie):
    /// 2h46m14,390s +49°21′07,45″. Onze nutatie heeft alleen de grootste termen.
    #[test]
    fn apparent_place_matches_meeus_example_23a() {
        let years = 28.867_05;
        let ra = hms(2.0, 44.0, 11.986 + 0.03425 * years);
        let dec = dms(49.0, 13.0, 42.48 - 0.0895 * years);
        let t = Utc.with_ymd_and_hms(2028, 11, 13, 4, 32, 27).unwrap();
        let (r, d) = j2000_to_jnow(ra, dec, t);
        let (er, ed) = (hms(2.0, 46.0, 14.390), dms(49.0, 21.0, 7.45));
        let dra = (r - er) * 3600.0 * ed.to_radians().cos();
        let ddec = (d - ed) * 3600.0;
        assert!(dra.abs() < 1.0 && ddec.abs() < 1.0, "{dra} {ddec}");
        // en terug
        let (r2, d2) = jnow_to_j2000(r, d, t);
        assert!(separation_deg(r2, d2, ra, dec) * 3600.0 < 0.01);
    }

    #[test]
    fn offsets_and_angles() {
        // 1′ ten noorden
        let o = offset((10.0, 20.0), (10.0, 20.0 + 1.0 / 60.0));
        assert!((o.separation_arcsec - 60.0).abs() < 1e-6);
        assert!((o.north_arcsec - 60.0).abs() < 1e-3 && o.east_arcsec.abs() < 1e-6);
        assert!(o.position_angle_deg.abs() < 1e-6 || (o.position_angle_deg - 360.0).abs() < 1e-6);
        // ten oosten, over RA 0 heen
        let o = offset((359.99, 60.0), (0.01, 60.0));
        assert!(o.east_arcsec > 0.0 && (o.d_ra_deg - 0.02).abs() < 1e-9);
        assert!((o.position_angle_deg - 90.0).abs() < 0.1);
        assert!((o.east_arcsec - 0.02 * 3600.0 * 0.5).abs() < 0.01);
        assert!((separation_deg(0.0, 90.0, 123.0, -90.0) - 180.0).abs() < 1e-9);
        assert!(separation_deg(1.0, 1.0, 1.0, 1.0) < 1e-12);
        let y = julian_year(Utc.with_ymd_and_hms(2000, 1, 1, 12, 0, 0).unwrap());
        assert!((y - 2000.0).abs() < 1e-9);
    }
}
