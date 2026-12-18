//! Doelen kiezen voor een nacht: één score per doel, en een verdeling van de nacht over
//! meerdere doelen.

use crate::astro::{Night, TargetPlan};
use chrono::{DateTime, Duration, Utc};

/// Score van 0 tot 100: hoe goed past dit doel vannacht bij jouw opstelling?
///
/// - bruikbare uren (in het donker boven je horizon): tot 45 punten bij 6 uur of meer;
/// - hoogste stand: tot 20 punten, vol vanaf 65° (laag kost veel lucht en seeing);
/// - maan: tot 15 punten, minder naarmate de maan voller en dichterbij staat;
/// - beeldvulling: tot 20 punten, het best tussen 20% en 90% van het beeldveld.
pub fn score(p: &TargetPlan, n: &Night) -> f64 {
    if p.usable_hours <= 0.0 {
        return 0.0;
    }
    let hours = (p.usable_hours / 6.0).min(1.0) * 45.0;
    let alt = ((p.max_alt - 25.0) / 40.0).clamp(0.0, 1.0) * 20.0;
    // maan: vol en dichtbij is slecht; een nieuwe maan of een maan onder de horizon telt niet
    let moon_up = n.moon_alt.iter().any(|(_, a)| *a > 0.0);
    let illum = if moon_up { n.moon_illum / 100.0 } else { 0.0 };
    let near = (1.0 - (p.moon_sep - 20.0) / 70.0).clamp(0.0, 1.0);
    let moon = (1.0 - illum * (0.4 + 0.6 * near)) * 15.0;
    let f = p.fov_fill;
    let fill = if f > 1.0 {
        (1.0 / f) * 12.0 // past niet: mozaïek of alleen het midden
    } else if (0.2..=0.9).contains(&f) {
        20.0
    } else if f < 0.2 {
        (f / 0.2).sqrt() * 20.0
    } else {
        20.0 - (f - 0.9) * 40.0
    };
    (hours + alt + moon + fill).clamp(0.0, 100.0).round()
}

/// Eén blok in het nachtplan.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub name: String,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
}

/// Verdeel de nacht over de gekozen doelen (in tijdstappen van de hoogtecurve).
///
/// Werkwijze: wie het eerst ondergaat, gaat eerst, maar elk doel krijgt hoogstens een
/// eerlijk deel van de bruikbare tijd zolang een ander doel nog tijd nodig heeft. Een doel
/// wisselt niet heen en weer: het houdt zijn beurt tot zijn deel op is of het ondergaat.
pub fn schedule(plans: &[&TargetPlan]) -> Vec<Slot> {
    let Some(first) = plans.first() else {
        return Vec::new();
    };
    let steps = first.curve.len();
    let step = Duration::minutes(10);
    // laatste bruikbare stap per doel = wanneer het "ondergaat"
    let set: Vec<usize> = plans
        .iter()
        .map(|p| p.usable.iter().rposition(|u| *u).unwrap_or(0))
        .collect();
    let total: usize = (0..steps)
        .filter(|i| plans.iter().any(|p| p.usable.get(*i) == Some(&true)))
        .count();
    let share = total.div_ceil(plans.len()).max(1);
    let mut used = vec![0usize; plans.len()];
    let mut current: Option<usize> = None;
    let mut owner: Vec<Option<usize>> = vec![None; steps];
    for (i, slot) in owner.iter_mut().enumerate() {
        let ok = |k: usize| plans[k].usable.get(i) == Some(&true);
        // wie later nog tijd nodig heeft en dan nog kan
        let others_waiting = |k: usize| {
            (0..plans.len())
                .any(|o| o != k && used[o] < share && plans[o].usable[i..].iter().any(|u| *u))
        };
        let keep = current.filter(|&k| ok(k) && (used[k] < share || !others_waiting(k)));
        let pick = keep.or_else(|| {
            let mut c: Vec<usize> = (0..plans.len()).filter(|&k| ok(k)).collect();
            c.sort_by_key(|&k| (used[k] >= share, set[k]));
            c.first().copied()
        });
        if let Some(k) = pick {
            used[k] += 1;
        }
        current = pick;
        *slot = pick;
    }
    let mut out: Vec<Slot> = Vec::new();
    for (i, o) in owner.iter().enumerate() {
        let Some(k) = o else { continue };
        let t = plans[*k].curve[i].0;
        match out.last_mut() {
            Some(s) if s.name == plans[*k].target.name && s.to == t => s.to = t + step,
            _ => out.push(Slot {
                name: plans[*k].target.name.clone(),
                from: t,
                to: t + step,
            }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Target;

    fn t0() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-18T17:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    /// Doel dat bruikbaar is van stap `a` tot en met `b` (van 60 stappen).
    fn plan(name: &str, a: usize, b: usize) -> TargetPlan {
        let curve: Vec<_> = (0..60)
            .map(|i| (t0() + Duration::minutes(10 * i as i64), 40.0, 180.0))
            .collect();
        let usable: Vec<bool> = (0..60).map(|i| i >= a && i <= b).collect();
        TargetPlan {
            target: Target {
                name: name.into(),
                common: String::new(),
                kind: "Nevel".into(),
                ra_h: 0.0,
                dec_d: 0.0,
                size_w: 60.0,
                size_h: 40.0,
                mag: 5.0,
            },
            usable_hours: usable.iter().filter(|u| **u).count() as f64 / 6.0,
            curve,
            usable,
            transit: None,
            transit_alt: 60.0,
            max_alt: 70.0,
            usable_from: None,
            usable_to: None,
            moon_sep: 90.0,
            fov_fill: 0.5,
        }
    }

    fn night(illum: f64) -> Night {
        Night {
            sunset: t0(),
            sunrise: t0() + Duration::hours(14),
            dark_start: None,
            dark_end: None,
            moon_illum: illum,
            moonrise: None,
            moonset: None,
            moon_alt: vec![(t0(), 30.0)],
            moon_az: vec![180.0],
            dark_hours: 10.0,
            moonless_dark_hours: 0.0,
            moon_waxing: true,
        }
    }

    #[test]
    fn score_prefers_good_targets() {
        let good = plan("A", 0, 40);
        assert_eq!(score(&good, &night(0.0)), 100.0);
        let mut small = plan("B", 0, 40);
        small.fov_fill = 0.02;
        assert!(score(&small, &night(0.0)) < 95.0);
        let mut moon = plan("C", 0, 40);
        moon.moon_sep = 15.0;
        assert_eq!(score(&moon, &night(100.0)), 85.0);
        let short = plan("D", 0, 5);
        assert!(score(&short, &night(0.0)) < score(&good, &night(0.0)));
        let none = plan("E", 99, 99);
        assert_eq!(score(&none, &night(0.0)), 0.0);
    }

    #[test]
    fn setting_target_goes_first_and_time_is_shared() {
        // A gaat vroeg onder, B is de hele nacht op
        let a = plan("A", 0, 20);
        let b = plan("B", 0, 59);
        let s = schedule(&[&b, &a]);
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].name, "A");
        assert_eq!(s[0].from, t0());
        assert_eq!(s[0].to, t0() + Duration::minutes(210));
        assert_eq!(s[1].name, "B");
        assert_eq!(s[1].to, t0() + Duration::minutes(600));
    }

    #[test]
    fn two_all_night_targets_split_the_night() {
        let a = plan("A", 0, 59);
        let b = plan("B", 0, 59);
        let s = schedule(&[&a, &b]);
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].to - s[0].from, Duration::minutes(300));
        assert_eq!(s[1].to - s[1].from, Duration::minutes(300));
    }

    #[test]
    fn late_target_waits_for_its_turn() {
        let early = plan("Vroeg", 0, 59);
        let late = plan("Laat", 40, 59);
        let s = schedule(&[&early, &late]);
        let names: Vec<_> = s.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Vroeg", "Laat"], "{s:?}");
        assert_eq!(s[1].from, t0() + Duration::minutes(400));
        assert!(schedule(&[]).is_empty());
    }
}
