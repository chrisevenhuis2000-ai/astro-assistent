//! De klok van de app. Gewoon de systeemklok, behalve in de oefenmodus: dan loopt er een
//! gesimuleerde nacht, die op elk moment van de dag kan beginnen, sneller kan lopen en vooruit
//! kan springen. Alles wat "nu" nodig heeft om iets aan de hemel uit te rekenen of een opname
//! te dateren, vraagt het hier; meten hoe lang iets duurt blijft met [`std::time::Instant`].

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use chrono::{DateTime, Duration, Local, Utc};

/// Een klok die op `base` stond toen het `since` was en `rate` keer zo snel loopt als de
/// systeemklok.
#[derive(Debug, Clone, Copy)]
struct Sim {
    base: DateTime<Utc>,
    since: Instant,
    rate: f64,
}

impl Sim {
    fn at(&self, now: Instant) -> DateTime<Utc> {
        let s = now.saturating_duration_since(self.since).as_secs_f64() * self.rate;
        self.base + Duration::microseconds((s * 1e6) as i64)
    }
}

/// Snelste tempo van de gesimuleerde klok.
pub const MAX_RATE: f64 = 120.0;

static SIM: Mutex<Option<Sim>> = Mutex::new(None);

fn sim() -> MutexGuard<'static, Option<Sim>> {
    SIM.lock().unwrap_or_else(|e| e.into_inner())
}

/// Het tijdstip van nu (in de oefenmodus: van de gesimuleerde nacht).
pub fn now() -> DateTime<Utc> {
    match &*sim() {
        Some(s) => s.at(Instant::now()),
        None => Utc::now(),
    }
}

/// Als [`now`], in de tijdzone van de computer.
pub fn local() -> DateTime<Local> {
    now().with_timezone(&Local)
}

/// Loopt de gesimuleerde klok?
pub fn is_simulated() -> bool {
    sim().is_some()
}

/// Tempo van de klok: 1 voor de systeemklok.
pub fn rate() -> f64 {
    sim().map_or(1.0, |s| s.rate)
}

/// Laat de gesimuleerde klok op `start` beginnen, `rate` keer zo snel als echt.
pub fn simulate(start: DateTime<Utc>, rate: f64) {
    *sim() = Some(Sim {
        base: start,
        since: Instant::now(),
        rate: rate.clamp(0.0, MAX_RATE),
    });
}

/// Terug naar de systeemklok.
pub fn use_system() {
    *sim() = None;
}

/// Ander tempo; het tijdstip loopt door zonder sprong. Doet niets op de systeemklok.
pub fn set_rate(rate: f64) {
    if let Some(s) = &mut *sim() {
        let t = Instant::now();
        *s = Sim {
            base: s.at(t),
            since: t,
            rate: rate.clamp(0.0, MAX_RATE),
        };
    }
}

/// Spring vooruit naar `when`. Terug kan niet (opnames en logregels zouden dan door elkaar
/// lopen). Geeft of er gesprongen is.
pub fn jump_to(when: DateTime<Utc>) -> bool {
    match &mut *sim() {
        Some(s) => {
            let t = Instant::now();
            let ok = when > s.at(t);
            if ok {
                s.base = when;
                s.since = t;
            }
            ok
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    // één test: de klok is van het hele proces
    #[test]
    fn simulated_clock_runs_jumps_and_returns_to_the_system_clock() {
        assert!(!is_simulated());
        assert!((Utc::now() - now()).num_seconds().abs() < 2);
        assert!(!jump_to(Utc::now() + Duration::hours(1)));

        let start = Utc.with_ymd_and_hms(2026, 1, 15, 20, 0, 0).unwrap();
        simulate(start, 0.0);
        assert_eq!(now(), start);
        assert_eq!(local().with_timezone(&Utc), start);
        // sneller zetten geeft geen sprong
        set_rate(100.0);
        std::thread::sleep(std::time::Duration::from_millis(50));
        let a = (now() - start).num_milliseconds();
        assert!(a >= 5_000, "{a}");
        set_rate(0.0);
        let b = now();
        assert!((b - start).num_milliseconds() >= a);
        // alleen vooruit
        assert!(!jump_to(start));
        assert_eq!(now(), b);
        assert!(jump_to(start + Duration::hours(3)));
        assert_eq!(now(), start + Duration::hours(3));
        set_rate(1e9);
        assert_eq!(rate(), MAX_RATE);
        use_system();
        assert_eq!(rate(), 1.0);
        assert!((Utc::now() - now()).num_seconds().abs() < 2);
    }
}
