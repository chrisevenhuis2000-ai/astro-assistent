//! Rekenwerk voor het tabblad Apparatuur zonder venster: coördinaten lezen, uurhoek en
//! meridiaan, verwachte pierzijde en snelheden voor de handbediening.

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem;
use nachtwacht_devices::PierSide;

/// Siderische snelheid in graden per (zonne)seconde.
pub const SIDEREAL_DEG_S: f64 = 360.985_647_366_29 / 86_400.0;

/// Rechte klimming in uren uit wat de gebruiker typt: `05 35 17`, `05:35:17`, `5h35m17s`,
/// `5.588h`, `5.588` of `83.82°` (graden).
pub fn parse_ra(s: &str) -> Option<f64> {
    nachtwacht_core::catalog::parse_ra(s)
}

/// Declinatie in graden: `-05 23 28`, `-5:23:28`, `-5°23'28"`, `-5.39`.
pub fn parse_dec(s: &str) -> Option<f64> {
    nachtwacht_core::catalog::parse_dec(s)
}

/// Lokale sterrentijd in uren voor deze lengte (laptopklok).
pub fn lst_h(t: DateTime<Utc>, lon_deg: f64) -> f64 {
    ephem::last_deg(t, lon_deg) / 15.0
}

/// Uurhoek in uren, tussen -12 (oost) en +12 (west).
pub fn hour_angle_h(lst_h: f64, ra_h: f64) -> f64 {
    let ha = (lst_h - ra_h).rem_euclid(24.0);
    if ha >= 12.0 {
        ha - 24.0
    } else {
        ha
    }
}

/// Pierzijde van een Duitse equatoriale montering die naar een doel met deze uurhoek kijkt,
/// zonder doorvolgen voorbij de meridiaan: ten westen van de meridiaan staat de telescoop aan
/// de oostkant van de pier (ASCOM pierEast), ten oosten ervan aan de westkant.
pub fn expected_pier_side(ha_h: f64) -> PierSide {
    if ha_h >= 0.0 {
        PierSide::East
    } else {
        PierSide::West
    }
}

/// "1u 23m" (positief) voor een duur in uren.
pub fn fmt_duration_h(h: f64) -> String {
    let m = (h.abs() * 60.0).round() as i64;
    if m >= 60 {
        format!("{}u {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

/// Een toegestane snelheid (graden/s) zo dicht mogelijk bij `want`, uit de bereiken van één
/// as. `None` als de as niet handmatig kan bewegen.
pub fn fit_rate(ranges: &[(f64, f64)], want: f64) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    for &(lo, hi) in ranges {
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let v = want.clamp(lo, hi);
        if v <= 0.0 {
            continue;
        }
        let d = (v - want).abs();
        if best.is_none_or(|b| d < b.1) {
            best = Some((v, d));
        }
    }
    best.map(|b| b.0)
}

/// Hoogste snelheid die deze as toestaat.
pub fn max_rate(ranges: &[(f64, f64)]) -> Option<f64> {
    ranges
        .iter()
        .map(|r| r.0.max(r.1))
        .filter(|v| *v > 0.0)
        .reduce(f64::max)
}

/// Snelheden voor de handbediening als veelvoud van siderisch; 0 betekent "maximaal".
pub const NUDGE_PRESETS: [f64; 5] = [0.5, 16.0, 64.0, 256.0, 0.0];

/// De snelheden (siderisch veelvoud, graden/s) die op beide assen haalbaar zijn. Een preset
/// die de montering niet (ongeveer) kan, valt weg; "maximaal" blijft altijd.
pub fn nudge_options(axis_rates: &[Vec<(f64, f64)>; 2]) -> Vec<(f64, f64)> {
    let max = match (max_rate(&axis_rates[0]), max_rate(&axis_rates[1])) {
        (Some(a), Some(b)) => a.min(b),
        _ => return Vec::new(),
    };
    let mut out = Vec::new();
    for x in NUDGE_PRESETS {
        if x == 0.0 {
            if out
                .last()
                .is_none_or(|l: &(f64, f64)| (l.1 - max).abs() > 1e-9)
            {
                out.push((0.0, max));
            }
            continue;
        }
        let want = x * SIDEREAL_DEG_S;
        let ok = axis_rates
            .iter()
            .all(|r| fit_rate(r, want).is_some_and(|v| (v - want).abs() <= want * 0.05));
        if ok && want < max * 0.999 {
            out.push((x, want));
        }
    }
    out
}

/// Waarde voor de snelheidskeuze: "16×", "0,5×" of "max".
pub fn nudge_label(mult: f64, deg_s: f64) -> String {
    if mult == 0.0 {
        format!("max · {:.2}°/s", deg_s)
    } else if mult < 1.0 {
        format!("{mult}× · {:.4}°/s", deg_s)
    } else {
        format!("{mult:.0}× · {:.3}°/s", deg_s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn reads_the_usual_ways_to_type_coordinates() {
        let m42 = 5.0 + 35.0 / 60.0 + 17.0 / 3600.0;
        for s in ["05 35 17", "05:35:17", "5h35m17s"] {
            assert!((parse_ra(s).unwrap() - m42).abs() < 1e-9, "{s}");
        }
        assert!((parse_ra("5.588h").unwrap() - 5.588).abs() < 1e-9);
        assert!((parse_ra("83.82°").unwrap() - 83.82 / 15.0).abs() < 1e-9);
        assert_eq!(parse_ra("25:00:00"), None);
        assert_eq!(parse_ra("abc"), None);
        assert!((parse_dec("-05 23 28").unwrap() + 5.391_111).abs() < 1e-5);
        assert!((parse_dec("-5.39").unwrap() + 5.39).abs() < 1e-9);
        assert_eq!(parse_dec("95"), None);
    }

    #[test]
    fn hour_angle_and_pier_side() {
        assert!((hour_angle_h(2.0, 23.0) - 3.0).abs() < 1e-9);
        assert!((hour_angle_h(23.0, 2.0) + 3.0).abs() < 1e-9);
        assert_eq!(expected_pier_side(1.0), PierSide::East);
        assert_eq!(expected_pier_side(-0.1), PierSide::West);
        let t = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let l = lst_h(t, 5.0);
        assert!((0.0..24.0).contains(&l));
        assert_eq!(fmt_duration_h(1.5), "1u 30m");
        assert_eq!(fmt_duration_h(-0.25), "15m");
    }

    #[test]
    fn nudge_rates_follow_the_mount() {
        // simulator: 0..4 °/s op beide assen
        let sim = [vec![(0.0, 4.0)], vec![(0.0, 4.0)]];
        let o = nudge_options(&sim);
        assert_eq!(
            o.iter().map(|x| x.0).collect::<Vec<_>>(),
            vec![0.5, 16.0, 64.0, 256.0, 0.0]
        );
        assert_eq!(o.last().unwrap().1, 4.0);
        // vaste snelheden: alleen wat erbij past
        let fixed = [vec![(0.067, 0.067), (1.0, 1.0)], vec![(0.0, 2.0)]];
        let o = nudge_options(&fixed);
        assert_eq!(o.iter().map(|x| x.0).collect::<Vec<_>>(), vec![16.0, 0.0]);
        assert_eq!(o.last().unwrap().1, 1.0);
        assert!(nudge_options(&[vec![], vec![(0.0, 1.0)]]).is_empty());
        assert_eq!(fit_rate(&[(0.0, 1.0)], 2.0), Some(1.0));
        assert_eq!(fit_rate(&[], 2.0), None);
    }
}
