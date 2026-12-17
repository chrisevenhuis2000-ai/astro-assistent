//! Hemelcoördinaten: TAN-projectie (gnomonisch) en nette RA/Dec-tekst.

use crate::ephem::DEG;

/// TAN-projectie rond (ra0, dec0): (xi oost, eta noord) in "graden" van het vlak.
pub fn gnomonic(ra0: f64, dec0: f64, ra: f64, dec: f64) -> (f64, f64) {
    let (a0, d0, a, d) = (ra0 * DEG, dec0 * DEG, ra * DEG, dec * DEG);
    let cosc = d0.sin() * d.sin() + d0.cos() * d.cos() * (a - a0).cos();
    let xi = d.cos() * (a - a0).sin() / cosc;
    let eta = (d0.cos() * d.sin() - d0.sin() * d.cos() * (a - a0).cos()) / cosc;
    (xi / DEG, eta / DEG)
}

/// Omgekeerde TAN-projectie: vlakcoördinaten (graden, xi oost, eta noord) → (ra, dec) in graden.
pub fn deproject(ra0: f64, dec0: f64, xi: f64, eta: f64) -> (f64, f64) {
    let (a0, d0) = (ra0 * DEG, dec0 * DEG);
    let (x, y) = (xi * DEG, eta * DEG);
    let rho = x.hypot(y);
    if rho == 0.0 {
        return (ra0, dec0);
    }
    let c = rho.atan();
    let dec = (c.cos() * d0.sin() + y * c.sin() * d0.cos() / rho).asin();
    let ra = a0 + (x * c.sin()).atan2(rho * d0.cos() * c.cos() - y * d0.sin() * c.sin());
    ((ra / DEG).rem_euclid(360.0), dec / DEG)
}

pub fn ra_str(ra_deg: f64) -> String {
    let h = ra_deg.rem_euclid(360.0) / 15.0;
    let hh = h.trunc();
    let mm = ((h - hh) * 60.0).trunc();
    let ss = ((h - hh) * 60.0 - mm) * 60.0;
    format!("RA {:02}h{:02}m{:04.1}s", hh as i64, mm as i64, ss)
}

pub fn dec_str(dec: f64) -> String {
    let sign = if dec < 0.0 { "-" } else { "+" };
    let d = dec.abs();
    let dd = d.trunc();
    let mm = ((d - dd) * 60.0).trunc();
    let ss = ((d - dd) * 60.0 - mm) * 60.0;
    format!("Dec {sign}{:02}°{:02}'{:02.0}\"", dd as i64, mm as i64, ss)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projection_roundtrip() {
        for (ra0, dec0) in [(83.8, -5.4), (10.7, 41.3), (200.0, 85.0)] {
            let (ra, dec) = deproject(ra0, dec0, 0.7, -0.4);
            let (xi, eta) = gnomonic(ra0, dec0, ra, dec);
            assert!((xi - 0.7).abs() < 1e-9 && (eta + 0.4).abs() < 1e-9);
        }
        assert_eq!(deproject(10.0, 20.0, 0.0, 0.0), (10.0, 20.0));
    }

    #[test]
    fn strings() {
        assert_eq!(ra_str(83.82), "RA 05h35m16.8s");
        assert!(dec_str(-5.391).starts_with("Dec -05°23'"));
    }
}
