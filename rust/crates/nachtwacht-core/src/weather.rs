//! Weersverwachting per uur van Open-Meteo (gratis, geen account nodig).
//!
//! Hier staat alleen het verwerken en beoordelen; het ophalen gebeurt in de app, zodat de
//! kern zonder netwerk te testen is. Zelfde regels als `astroassist/weather.py`.

use chrono::{DateTime, Duration, NaiveDateTime, Utc};
use nachtwacht_i18n::tr;
use serde::Serialize;
use serde_json::Value;

pub const URL: &str = "https://api.open-meteo.com/v1/forecast";
pub const HOURLY: [&str; 10] = [
    "cloud_cover",
    "cloud_cover_low",
    "cloud_cover_mid",
    "cloud_cover_high",
    "temperature_2m",
    "dew_point_2m",
    "relative_humidity_2m",
    "wind_speed_10m",
    "wind_gusts_10m",
    "precipitation_probability",
];

/// Volledige adres voor een verwachting van `days` dagen.
pub fn url(lat: f64, lon: f64, days: u32) -> String {
    format!(
        "{URL}?latitude={lat}&longitude={lon}&hourly={}&forecast_days={days}&timezone=UTC&wind_speed_unit=kmh",
        HOURLY.join(",")
    )
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hour {
    pub time: DateTime<Utc>,
    pub cloud: f64,
    pub low: f64,
    pub mid: f64,
    pub high: f64,
    pub temp: f64,
    pub dew: f64,
    pub rh: f64,
    pub wind: f64,
    pub gust: f64,
    pub rain: f64,
}

impl Hour {
    pub fn dew_margin(&self) -> f64 {
        self.temp - self.dew
    }

    /// 0 (vergeet het) tot 100 (perfect). Lage/middelbare bewolking telt zwaarder.
    pub fn score(&self) -> i32 {
        let mut s = 100.0;
        s -= 0.9 * self.low.max(self.mid);
        s -= 0.4 * self.high;
        if self.wind > 25.0 {
            // km/u: op een balkon op 3-4 m hoogte merkbaar in de guiding
            s -= (self.wind - 25.0) * 1.5;
        }
        if self.gust > 40.0 {
            s -= 10.0;
        }
        if self.rh > 90.0 {
            s -= 10.0;
        }
        s -= 0.3 * self.rain;
        // zoals Python int(): afkappen richting nul
        s.clamp(0.0, 100.0).trunc() as i32
    }
}

pub fn parse(data: &Value) -> Result<Vec<Hour>, String> {
    let h = &data["hourly"];
    let times = h["time"]
        .as_array()
        .ok_or(tr!("geen uurdata in het antwoord"))?;
    let g = |k: &str, i: usize| h[k].get(i).and_then(Value::as_f64).unwrap_or(0.0);
    times
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let s = t.as_str().ok_or(tr!("ongeldige tijd"))?;
            let time = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")
                .map_err(|e| tr!("ongeldige tijd {s}: {e}", s = s, e = e))?
                .and_utc();
            Ok(Hour {
                time,
                cloud: g("cloud_cover", i),
                low: g("cloud_cover_low", i),
                mid: g("cloud_cover_mid", i),
                high: g("cloud_cover_high", i),
                temp: g("temperature_2m", i),
                dew: g("dew_point_2m", i),
                rh: g("relative_humidity_2m", i),
                wind: g("wind_speed_10m", i),
                gust: g("wind_gusts_10m", i),
                rain: g("precipitation_probability", i),
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Go,
    Maybe,
    No,
    Unknown,
}

impl Verdict {
    pub fn title(self) -> &'static str {
        match self {
            Verdict::Go => tr!("Goede nacht"),
            Verdict::Maybe => tr!("Wisselend"),
            Verdict::No => tr!("Geen goede nacht"),
            Verdict::Unknown => tr!("Onbekend"),
        }
    }
}

/// Samenvatting voor de donkere uren: (oordeel, uitleg).
pub fn verdict(hours: &[Hour]) -> (Verdict, String) {
    if hours.is_empty() {
        return (
            Verdict::Unknown,
            tr!("Geen weerdata voor de donkere uren.").into(),
        );
    }
    let good = hours.iter().filter(|h| h.score() >= 70).count();
    let avg = hours.iter().map(|h| h.score() as f64).sum::<f64>() / hours.len() as f64;
    let min_margin = hours
        .iter()
        .map(Hour::dew_margin)
        .fold(f64::INFINITY, f64::min);
    let dew = if min_margin < 3.0 {
        tr!(" Let op dauw: zet de dauwverwarming aan.")
    } else {
        ""
    };
    if good >= 4 {
        (
            Verdict::Go,
            tr!(
                "{good} heldere uren (gemiddelde score {avg}).{dew}",
                good = good,
                avg = format!("{:.0}", avg),
                dew = dew
            ),
        )
    } else if good >= 2 {
        (
            Verdict::Maybe,
            tr!(
                "Maar {good} goede uren, wisselvallig.{dew}",
                good = good,
                dew = dew
            ),
        )
    } else {
        (
            Verdict::No,
            tr!(
                "Te veel bewolking (gemiddelde score {avg}).{dew}",
                avg = format!("{:.0}", avg),
                dew = dew
            ),
        )
    }
}

/// Langste aaneengesloten reeks uren met score >= 70.
pub fn best_window(hours: &[Hour]) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let mut best: Option<(usize, usize)> = None;
    let mut start = None;
    for i in 0..=hours.len() {
        let ok = hours.get(i).is_some_and(|h| h.score() >= 70);
        match (ok, start) {
            (true, None) => start = Some(i),
            (false, Some(s)) => {
                if best.is_none_or(|(a, b)| i - s > b - a) {
                    best = Some((s, i));
                }
                start = None;
            }
            _ => {}
        }
    }
    best.map(|(a, b)| (hours[a].time, hours[b - 1].time + Duration::hours(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        serde_json::json!({"hourly": {
            "time": ["2026-12-17T18:00", "2026-12-17T19:00", "2026-12-17T20:00", "2026-12-17T21:00",
                     "2026-12-17T22:00", "2026-12-17T23:00"],
            "cloud_cover": [100, 10, 5, 0, 0, 80],
            "cloud_cover_low": [100, 0, 0, 0, 0, 80],
            "cloud_cover_mid": [50, 10, 0, 0, 0, 20],
            "cloud_cover_high": [0, 20, 10, 0, 0, 0],
            "temperature_2m": [3, 2, 2, 1, 1, 1],
            "dew_point_2m": [0, 0, 0, -1, -1, null],
            "relative_humidity_2m": [80, 80, 85, 85, 88, 92],
            "wind_speed_10m": [10, 12, 30, 8, 8, 5],
            "wind_gusts_10m": [20, 20, 45, 15, 15, 10],
            "precipitation_probability": [40, 0, 0, 0, 0, 10]
        }})
    }

    #[test]
    fn parse_and_score_like_python() {
        let h = parse(&sample()).unwrap();
        assert_eq!(h.len(), 6);
        // zelfde getallen als weather.Hour.score() in Python
        let scores: Vec<i32> = h.iter().map(Hour::score).collect();
        assert_eq!(scores, vec![0, 83, 78, 100, 100, 15]);
        assert_eq!(h[5].dew, 0.0); // null wordt 0
    }

    #[test]
    fn verdict_and_window() {
        let h = parse(&sample()).unwrap();
        let (v, text) = verdict(&h);
        assert_eq!(v, Verdict::Go);
        assert!(text.contains("4 heldere uren"), "{text}");
        assert!(text.contains("dauw"));
        let (a, b) = best_window(&h).unwrap();
        assert_eq!(a, h[1].time);
        assert_eq!(b, h[4].time + Duration::hours(1));
        assert_eq!(verdict(&[]).0, Verdict::Unknown);
    }
}
