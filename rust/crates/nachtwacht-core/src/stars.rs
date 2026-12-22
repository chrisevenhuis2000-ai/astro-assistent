//! Heldere sterren (tot magnitude 5) en de lijnfiguren van de sterrenbeelden, voor de
//! hemelkoepel en de sterrenvelden in de app. Bron en licentie: `data/LEESMIJ.md`.
//!
//! De plekken zijn J2000; voor een tekening van de hele hemel maakt de precessie (≈ 0,4°) niet
//! uit. Voor plate solving is er de echte sterrencatalogus.

use std::sync::OnceLock;

/// Licentietekst van d3-celestial (bron van de sterren en lijnen); hoort bij elke uitgave en
/// staat daarom in de app zelf, onder Instellingen.
pub const LICENSE: &str = include_str!("../data/d3-celestial-LICENSE.txt");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    /// Rechte klimming en declinatie in graden (J2000).
    pub ra: f64,
    pub dec: f64,
    pub mag: f32,
    /// Kleurindex B−V (blauw < 0 < wit < 1 < oranje).
    pub bv: f32,
}

/// Eén doorgetrokken lijn van een sterrenbeeld.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// Afkorting van de IAU, bijvoorbeeld `Ori`.
    pub id: &'static str,
    pub name: &'static str,
    /// (rechte klimming, declinatie) in graden.
    pub points: Vec<(f64, f64)>,
}

fn lines(text: &'static str) -> impl Iterator<Item = &'static str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// Alle sterren tot magnitude 5, de helderste eerst.
pub fn bright_stars() -> &'static [Star] {
    static S: OnceLock<Vec<Star>> = OnceLock::new();
    S.get_or_init(|| {
        lines(include_str!("../data/heldere-sterren.csv"))
            .filter_map(|l| {
                let v: Vec<f64> = l.split(',').filter_map(|x| x.parse().ok()).collect();
                (v.len() == 4).then(|| Star {
                    ra: v[0],
                    dec: v[1],
                    mag: v[2] as f32,
                    bv: v[3] as f32,
                })
            })
            .collect()
    })
}

/// De lijnen van alle sterrenbeelden.
pub fn figures() -> &'static [Figure] {
    static F: OnceLock<Vec<Figure>> = OnceLock::new();
    F.get_or_init(|| {
        lines(include_str!("../data/sterrenbeelden.csv"))
            .filter_map(|l| {
                let mut p = l.splitn(3, ';');
                let (id, name, pts) = (p.next()?, p.next()?, p.next()?);
                let points = pts
                    .split(',')
                    .filter_map(|q| {
                        let (a, b) = q.split_once(' ')?;
                        Some((a.parse().ok()?, b.parse().ok()?))
                    })
                    .collect();
                Some(Figure { id, name, points })
            })
            .collect()
    })
}

/// Hoogte en azimut (graden, noord = 0, oost = 90) bij een plaatselijke sterrentijd `lst`
/// (graden) en breedte `lat`. Snel en zonder refractie: voor tekeningen.
pub fn alt_az(ra: f64, dec: f64, lst: f64, lat: f64) -> (f64, f64) {
    let h = (lst - ra).to_radians();
    let (d, f) = (dec.to_radians(), lat.to_radians());
    let alt = (d.sin() * f.sin() + d.cos() * f.cos() * h.cos())
        .clamp(-1.0, 1.0)
        .asin();
    let az = (-d.cos() * h.sin()).atan2(d.sin() * f.cos() - d.cos() * f.sin() * h.cos());
    (alt.to_degrees(), az.to_degrees().rem_euclid(360.0))
}

/// Galactische lengte en breedte (graden) van een J2000-plek.
pub fn galactic(ra: f64, dec: f64) -> (f64, f64) {
    let (ra_p, dec_p, l_p) = (192.859_48f64, 27.128_25f64.to_radians(), 122.931_92f64);
    let (a, d) = ((ra - ra_p).to_radians(), dec.to_radians());
    let b = (d.sin() * dec_p.sin() + d.cos() * dec_p.cos() * a.cos())
        .clamp(-1.0, 1.0)
        .asin();
    let y = d.cos() * a.sin();
    let x = d.sin() * dec_p.cos() - d.cos() * dec_p.sin() * a.cos();
    (
        (l_p - y.atan2(x).to_degrees()).rem_euclid(360.0),
        b.to_degrees(),
    )
}

/// Rechte klimming en declinatie van een hoogte en azimut (omgekeerde van [`alt_az`]).
pub fn ra_dec(alt: f64, az: f64, lst: f64, lat: f64) -> (f64, f64) {
    let (a, z, f) = (alt.to_radians(), az.to_radians(), lat.to_radians());
    let dec = (a.sin() * f.sin() + a.cos() * f.cos() * z.cos())
        .clamp(-1.0, 1.0)
        .asin();
    let h = (-a.cos() * z.sin()).atan2(a.sin() * f.cos() - a.cos() * f.sin() * z.cos());
    ((lst - h.to_degrees()).rem_euclid(360.0), dec.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ephem::{last_deg, Equatorial, Observer};
    use chrono::{TimeZone, Utc};

    #[test]
    fn data_is_complete() {
        let s = bright_stars();
        assert!(s.len() > 1200, "{}", s.len());
        // Sirius is de helderste
        assert!((s[0].ra - 101.29).abs() < 0.1 && (s[0].dec + 16.72).abs() < 0.1);
        let ids: std::collections::HashSet<_> = figures().iter().map(|f| f.id).collect();
        assert!(ids.len() >= 85, "{}", ids.len());
        assert!(figures().iter().all(|f| f.points.len() > 1));
    }

    #[test]
    fn fast_alt_az_matches_ephemeris() {
        let t = Utc.with_ymd_and_hms(2026, 12, 21, 22, 0, 0).unwrap();
        let o = Observer::new(52.09, 5.12, 0.0);
        let lst = last_deg(t, 5.12);
        for s in bright_stars().iter().take(200) {
            let want = o.horizontal(
                Equatorial {
                    ra: s.ra,
                    dec: s.dec,
                    dist_km: 0.0,
                },
                t,
            );
            let (alt, az) = alt_az(s.ra, s.dec, lst, 52.09);
            assert!((alt - want.alt).abs() < 0.05, "{alt} {}", want.alt);
            let daz = (az - want.az + 540.0).rem_euclid(360.0) - 180.0;
            assert!((daz * alt.to_radians().cos()).abs() < 0.05);
            let (ra, dec) = ra_dec(alt, az, lst, 52.09);
            let dra = (ra - s.ra + 540.0).rem_euclid(360.0) - 180.0;
            assert!((dra * dec.to_radians().cos()).abs() < 1e-6 && (dec - s.dec).abs() < 1e-6);
        }
    }

    #[test]
    fn galactic_reference_points() {
        // centrum van de Melkweg en de noordelijke galactische pool
        let (l, b) = galactic(266.405, -28.936);
        assert!(b.abs() < 0.05 && !(0.05..=359.95).contains(&l), "{l} {b}");
        assert!((galactic(192.859, 27.128).1 - 90.0).abs() < 0.01);
    }
}
