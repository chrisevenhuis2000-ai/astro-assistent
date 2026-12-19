//! Klok van de driver: echt, of met de hand verzet (tests en de nagebootste camera delen er
//! één, zodat belichtingen zonder te wachten en toch precies verlopen).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};

pub trait Clock: Send + Sync {
    /// Monotone tijd sinds een willekeurig vast punt.
    fn now(&self) -> Duration;
    fn utc(&self) -> DateTime<Utc>;
    fn sleep(&self, d: Duration);
    /// Loopt deze klok met de echte tijd mee (dan mag een timerdraad echt slapen)?
    fn is_real(&self) -> bool;
}

/// De echte klok.
#[derive(Debug, Clone)]
pub struct RealClock {
    base: Instant,
}

impl Default for RealClock {
    fn default() -> Self {
        Self {
            base: Instant::now(),
        }
    }
}

impl Clock for RealClock {
    fn now(&self) -> Duration {
        self.base.elapsed()
    }

    fn utc(&self) -> DateTime<Utc> {
        Utc::now()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }

    fn is_real(&self) -> bool {
        true
    }
}

/// Een klok die alleen verspringt met [`ManualClock::advance`] of `sleep`.
#[derive(Debug, Clone)]
pub struct ManualClock {
    inner: Arc<Mutex<(Duration, DateTime<Utc>)>>,
}

impl ManualClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            inner: Arc::new(Mutex::new((Duration::ZERO, start))),
        }
    }

    pub fn advance(&self, d: Duration) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.0 += d;
        g.1 += chrono::Duration::from_std(d).unwrap_or_default();
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        Self::new(
            DateTime::parse_from_rfc3339("2026-12-17T22:00:00Z")
                .map(|t| t.with_timezone(&Utc))
                .unwrap_or_else(|_| Utc::now()),
        )
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0
    }

    fn utc(&self) -> DateTime<Utc> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).1
    }

    fn sleep(&self, d: Duration) {
        self.advance(d);
    }

    fn is_real(&self) -> bool {
        false
    }
}
