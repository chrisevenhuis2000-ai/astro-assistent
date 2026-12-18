//! Nachtbewaking: houdt de status van NINA bij terwijl de sequence loopt en geeft
//! meldingen (guiding slecht, sterren worden dikker, dauw, wolken, sequence klaar).
//!
//! Alles hier is zonder venster en zonder netwerk, zodat het te testen is: de app
//! stopt elke opgehaalde status in [`Monitor::push`] en vraagt [`Monitor::alerts`].

use crate::nina::NinaStatus;
use crate::weather::Hour;
use chrono::{DateTime, Duration, Utc};
use nachtwacht_i18n::tr;
use serde_json::Value;
use std::collections::VecDeque;

/// Hoe lang de grafieken terugkijken.
pub const KEEP: Duration = Duration::hours(3);

/// Eén keer status ophalen, teruggebracht tot wat de bewaking nodig heeft.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub t: DateTime<Utc>,
    pub camera: Option<String>,
    pub exposing: bool,
    pub guiding: bool,
    pub rms_total: Option<f64>,
    pub rms_ra: Option<f64>,
    pub rms_dec: Option<f64>,
    pub parked: Option<bool>,
    /// Tijd tot de meridian flip zoals NINA hem geeft (bv. "01:12:00").
    pub flip: Option<String>,
}

/// Eén opname uit de beeldgeschiedenis van NINA.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub t: Option<DateTime<Utc>>,
    pub hfr: Option<f64>,
    pub stars: Option<u32>,
    pub exposure: Option<f64>,
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    /// Vaste sleutel, zodat "negeren" blijft werken als de tekst verandert.
    pub key: &'static str,
    pub level: Level,
    pub text: String,
}

/// Grenzen voor de meldingen (Instellingen > Bewaking).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Guiding-RMS in boogseconden.
    pub rms_max: f64,
    /// Zoveel procent dikkere sterren dan de mediaan van de nacht.
    pub hfr_rise_pct: f64,
    /// Temperatuur min dauwpunt in °C.
    pub dew_margin: f64,
    /// Bewolking in procent in het komende uur.
    pub cloud_max: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            rms_max: 1.5,
            hfr_rise_pct: 30.0,
            dew_margin: 2.0,
            cloud_max: 60.0,
        }
    }
}

impl Limits {
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let f = |k: &str, def: f64| v[k].as_f64().filter(|x| x.is_finite()).unwrap_or(def);
        Self {
            rms_max: f("rms_max", d.rms_max),
            hfr_rise_pct: f("hfr_rise_pct", d.hfr_rise_pct),
            dew_margin: f("dew_margin", d.dew_margin),
            cloud_max: f("cloud_max", d.cloud_max),
        }
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches('"').parse().ok(),
        _ => None,
    }
    .filter(|x: &f64| x.is_finite())
}

fn connected(v: &Option<Value>) -> Option<&Value> {
    v.as_ref()
        .filter(|d| d["Connected"].as_bool().unwrap_or(false))
}

/// Camera-standen van NINA waarin er een opname loopt.
fn is_exposing(state: &str) -> bool {
    let s = state.to_ascii_lowercase();
    ["exposing", "download", "waiting", "reading"]
        .iter()
        .any(|k| s.contains(k))
}

/// Breng een status van NINA terug tot een [`Sample`].
pub fn sample(st: &NinaStatus, t: DateTime<Utc>) -> Sample {
    let cam = connected(&st.camera);
    let camera = cam.and_then(|c| c["CameraState"].as_str().map(String::from));
    let guider = connected(&st.guider);
    let rms = |axis: &str| guider.and_then(|g| num(&g["RMSError"][axis]["Arcseconds"]));
    let rms_total = rms("Total");
    // De Advanced API geeft "State" ("Guiding", "Looping", ...) bij nieuwere versies;
    // zonder die waarde gaan we uit van guiding zodra er een RMS is.
    let guiding = guider.is_some_and(|g| match g["State"].as_str() {
        Some(s) => s.eq_ignore_ascii_case("guiding"),
        None => rms_total.is_some_and(|r| r > 0.0),
    });
    let mount = connected(&st.mount);
    Sample {
        t,
        exposing: camera.as_deref().is_some_and(is_exposing),
        camera,
        guiding,
        rms_total,
        rms_ra: rms("RA"),
        rms_dec: rms(tr!("Dec")),
        parked: mount.and_then(|m| m["AtPark"].as_bool()),
        flip: mount
            .and_then(|m| m["TimeToMeridianFlipString"].as_str())
            .filter(|f| !f.is_empty() && *f != "--")
            .map(String::from),
    }
}

fn parse_time(v: &Value) -> Option<DateTime<Utc>> {
    let s = v.as_str()?;
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    // NINA schrijft soms lokale tijd zonder zone; dan als lokale tijd lezen
    let naive = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    naive
        .and_local_timezone(chrono::Local)
        .single()
        .map(|t| t.with_timezone(&Utc))
}

/// Lees de beeldgeschiedenis (`/image-history?all=true`). Velden die ontbreken worden
/// overgeslagen, zodat oudere en nieuwere versies van de plugin allebei werken.
pub fn parse_history(v: &Value) -> Vec<Frame> {
    let list = match v {
        Value::Array(a) => a.as_slice(),
        _ => return Vec::new(),
    };
    list.iter()
        .filter(|e| e.is_object())
        .map(|e| Frame {
            t: parse_time(&e["Date"]),
            hfr: num(&e["HFR"]).filter(|h| *h > 0.0),
            stars: num(&e["Stars"]).map(|s| s.max(0.0) as u32),
            exposure: num(&e["ExposureTime"]),
            kind: e["ImageType"].as_str().unwrap_or("LIGHT").to_string(),
        })
        .collect()
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

/// Alles wat de bewaking over de nacht onthoudt.
#[derive(Debug, Clone, Default)]
pub struct Monitor {
    pub samples: VecDeque<Sample>,
    pub frames: Vec<Frame>,
    /// Eerste keer dat NINA na een verbinding niet meer antwoordde.
    pub lost_since: Option<DateTime<Utc>>,
    pub was_connected: bool,
    /// De camera heeft deze nacht opnames gemaakt.
    pub was_exposing: bool,
    /// De montering was deze nacht niet geparkeerd.
    pub was_unparked: bool,
}

impl Monitor {
    pub fn push(&mut self, s: Sample) {
        self.was_connected = true;
        self.lost_since = None;
        self.was_exposing |= s.exposing;
        self.was_unparked |= s.parked == Some(false);
        let cutoff = s.t - KEEP;
        self.samples.push_back(s);
        while self.samples.front().is_some_and(|x| x.t < cutoff) {
            self.samples.pop_front();
        }
    }

    /// NINA antwoordde niet.
    pub fn lost(&mut self, t: DateTime<Utc>) {
        if self.was_connected && self.lost_since.is_none() {
            self.lost_since = Some(t);
        }
    }

    pub fn last(&self) -> Option<&Sample> {
        self.samples.back()
    }

    /// Lichtframes met een HFR, oudste eerst.
    pub fn lights(&self) -> Vec<&Frame> {
        self.frames
            .iter()
            .filter(|f| f.kind.eq_ignore_ascii_case("light") && f.hfr.is_some())
            .collect()
    }

    /// Hoe lang de camera al niets doet terwijl hij eerder wel opnames maakte.
    fn idle_for(&self, now: DateTime<Utc>) -> Option<Duration> {
        if !self.was_exposing {
            return None;
        }
        let last_busy = self.samples.iter().rev().find(|s| s.exposing)?;
        let last = self.last()?;
        (!last.exposing).then(|| now - last_busy.t)
    }

    /// Meldingen voor nu, ernstigste eerst.
    pub fn alerts(&self, hours: &[Hour], now: DateTime<Utc>, lim: &Limits) -> Vec<Alert> {
        let mut out = Vec::new();
        if let Some(since) = self.lost_since {
            if now - since >= Duration::seconds(30) {
                out.push(Alert {
                    key: "nina-weg",
                    level: Level::Critical,
                    text: tr!(
                        "NINA antwoordt al {a} min niet meer",
                        a = (now - since).num_minutes().max(1)
                    ),
                });
            }
        }
        if let Some(last) = self.last() {
            // guiding: kijk naar de laatste paar minuten, niet naar één uitschieter
            let recent: Vec<f64> = self
                .samples
                .iter()
                .filter(|s| now - s.t <= Duration::minutes(2) && s.guiding)
                .filter_map(|s| s.rms_total)
                .collect();
            if last.exposing && !last.guiding && self.samples.iter().any(|s| s.guiding) {
                out.push(Alert {
                    key: "guiding-weg",
                    level: Level::Critical,
                    text: tr!("De camera neemt op, maar de guiding loopt niet meer").into(),
                });
            } else if recent.len() >= 3 {
                let m = median(recent).unwrap_or(0.0);
                if m > lim.rms_max {
                    out.push(Alert {
                        key: "guiding-rms",
                        level: Level::Warning,
                        text: tr!(
                            "Guiding onrustig: RMS {m}\" (grens {a}\")",
                            m = format!("{:.2}", m),
                            a = format!("{:.1}", lim.rms_max)
                        ),
                    });
                }
            }
            if self.was_unparked && last.parked == Some(true) {
                out.push(Alert {
                    key: "klaar",
                    level: Level::Info,
                    text: tr!("De montering is geparkeerd: de sequence is klaar").into(),
                });
            } else if let Some(idle) = self.idle_for(now) {
                if idle >= Duration::minutes(5) {
                    out.push(Alert {
                        key: "stil",
                        level: Level::Warning,
                        text: tr!(
                            "De camera maakt al {a} min geen opnames meer",
                            a = idle.num_minutes()
                        ),
                    });
                }
            }
        }
        // sterren dikker: laatste 3 lichtframes tegen de mediaan van de nacht
        let lights = self.lights();
        if lights.len() >= 8 {
            let all = median(lights.iter().filter_map(|f| f.hfr).collect());
            let tail = median(
                lights[lights.len() - 3..]
                    .iter()
                    .filter_map(|f| f.hfr)
                    .collect(),
            );
            if let (Some(a), Some(t)) = (all, tail) {
                let rise = (t / a - 1.0) * 100.0;
                if rise > lim.hfr_rise_pct {
                    out.push(Alert {
                        key: "hfr",
                        level: Level::Warning,
                        text: tr!("Sterren worden dikker: HFR {t} tegen {a} gemiddeld (+{rise}%). Focus of dauw?", t = format!("{:.2}", t), a = format!("{:.2}", a), rise = format!("{:.0}", rise)),
                    });
                }
            }
        }
        // weer in het komende uur, alleen tijdens een sessie (overdag geen dauwmeldingen)
        let hours = if self.was_connected { hours } else { &[] };
        let soon: Vec<&Hour> = hours
            .iter()
            .filter(|h| h.time + Duration::minutes(59) >= now && h.time <= now + Duration::hours(1))
            .collect();
        if let Some(h) = soon
            .iter()
            .min_by(|a, b| a.dew_margin().total_cmp(&b.dew_margin()))
        {
            if h.dew_margin() < lim.dew_margin {
                out.push(Alert {
                    key: "dauw",
                    level: Level::Warning,
                    text: tr!(
                        "Dauwkans: {a}° met dauwpunt {a2}° rond {a3}",
                        a = format!("{:.0}", h.temp),
                        a2 = format!("{:.0}", h.dew),
                        a3 = h.time.with_timezone(&chrono::Local).format("%H:%M")
                    ),
                });
            }
        }
        if let Some(h) = soon
            .iter()
            .max_by(|a, b| a.low.max(a.mid).total_cmp(&b.low.max(b.mid)))
        {
            let c = h.low.max(h.mid);
            if c > lim.cloud_max {
                out.push(Alert {
                    key: "wolken",
                    level: Level::Warning,
                    text: tr!(
                        "Wolken op komst: {c}% rond {a}",
                        c = format!("{:.0}", c),
                        a = h.time.with_timezone(&chrono::Local).format("%H:%M")
                    ),
                });
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.level));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn t(min: i64) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-18T22:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
            + Duration::minutes(min)
    }

    fn status(state: &str, rms: Option<f64>, parked: bool) -> NinaStatus {
        NinaStatus {
            version: "2.2".into(),
            camera: Some(json!({"Connected": true, "CameraState": state})),
            mount: Some(
                json!({"Connected": true, "AtPark": parked, "TimeToMeridianFlipString": "01:10:00"}),
            ),
            guider: Some(match rms {
                Some(r) => json!({"Connected": true, "State": "Guiding",
                                  "RMSError": {"Total": {"Arcseconds": r}, "RA": {"Arcseconds": r * 0.6},
                                               "Dec": {"Arcseconds": r * 0.8}}}),
                None => json!({"Connected": true, "State": "Stopped"}),
            }),
            focuser: None,
        }
    }

    fn hour(min: i64, temp: f64, dew: f64, low: f64) -> Hour {
        Hour {
            time: t(min),
            cloud: low,
            low,
            mid: 0.0,
            high: 0.0,
            temp,
            dew,
            rh: 80.0,
            wind: 5.0,
            gust: 10.0,
            rain: 0.0,
        }
    }

    #[test]
    fn sample_reads_status() {
        let s = sample(&status("Exposing", Some(0.8), false), t(0));
        assert!(s.exposing && s.guiding);
        assert_eq!(s.rms_total, Some(0.8));
        assert_eq!(s.flip.as_deref(), Some("01:10:00"));
        assert_eq!(s.parked, Some(false));
        let off = sample(&NinaStatus::default(), t(0));
        assert!(!off.exposing && !off.guiding && off.camera.is_none());
    }

    #[test]
    fn calm_night_has_no_alerts() {
        let mut m = Monitor::default();
        for i in 0..10 {
            m.push(sample(&status("Exposing", Some(0.7), false), t(i)));
        }
        let hours = [hour(0, 4.0, -1.0, 0.0), hour(60, 3.0, -1.0, 10.0)];
        assert!(m.alerts(&hours, t(10), &Limits::default()).is_empty());
    }

    #[test]
    fn guiding_problems() {
        let lim = Limits::default();
        let mut m = Monitor::default();
        for i in 0..4 {
            m.push(sample(&status("Exposing", Some(2.4), false), t(i)));
        }
        let a = m.alerts(&[], t(3), &lim);
        assert_eq!(a[0].key, "guiding-rms", "{a:?}");
        m.push(sample(&status("Exposing", None, false), t(4)));
        let a = m.alerts(&[], t(4), &lim);
        assert_eq!(a[0].key, "guiding-weg");
        assert_eq!(a[0].level, Level::Critical);
    }

    #[test]
    fn finished_idle_and_lost() {
        let lim = Limits::default();
        let mut m = Monitor::default();
        m.push(sample(&status("Exposing", Some(0.7), false), t(0)));
        m.push(sample(&status("Idle", Some(0.7), false), t(6)));
        assert_eq!(m.alerts(&[], t(6), &lim)[0].key, "stil");
        m.push(sample(&status("Idle", None, true), t(7)));
        assert_eq!(m.alerts(&[], t(7), &lim)[0].key, "klaar");
        m.lost(t(8));
        assert!(m
            .alerts(&[], t(8), &lim)
            .iter()
            .all(|a| a.key != "nina-weg"));
        let a = m.alerts(&[], t(10), &lim);
        assert_eq!(a[0].key, "nina-weg");
        assert!(a[0].text.contains("2 min"), "{}", a[0].text);
    }

    #[test]
    fn weather_and_hfr() {
        let lim = Limits::default();
        let mut m = Monitor::default();
        m.push(sample(&status("Exposing", Some(0.7), false), t(0)));
        let hours = [hour(0, 3.0, 2.0, 10.0), hour(60, 3.0, 0.0, 90.0)];
        let keys: Vec<_> = m
            .alerts(&hours, t(10), &lim)
            .iter()
            .map(|a| a.key)
            .collect();
        assert_eq!(keys, ["dauw", "wolken"]);
        // zonder sessie geen weermeldingen
        assert!(Monitor::default().alerts(&hours, t(10), &lim).is_empty());
        // wolken over drie uur tellen nog niet
        assert!(m
            .alerts(&[hour(180, 5.0, 0.0, 95.0)], t(0), &lim)
            .is_empty());

        let hist: Vec<Value> = (0..10)
            .map(|i| {
                json!({"HFR": if i < 7 { 2.0 } else { 2.9 }, "Stars": 400, "ImageType": "LIGHT",
                            "ExposureTime": 120.0, "Date": "2026-12-18T22:00:00Z"})
            })
            .collect();
        m.frames = parse_history(&json!(hist));
        assert_eq!(m.frames.len(), 10);
        let a = m.alerts(&[], t(10), &lim);
        assert_eq!(a[0].key, "hfr");
        assert!(a[0].text.contains("+45%"), "{}", a[0].text);
    }

    #[test]
    fn history_is_tolerant() {
        assert!(parse_history(&json!({"oops": 1})).is_empty());
        let f = parse_history(
            &json!([{"HFR": "NaN"}, {"HFR": 1.8, "Date": "2026-12-18T23:10:05.123"}, 5]),
        );
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].hfr, None);
        assert_eq!(f[1].hfr, Some(1.8));
        assert!(f[1].t.is_some());
        assert_eq!(f[1].kind, "LIGHT");
    }

    #[test]
    fn old_samples_drop_off() {
        let mut m = Monitor::default();
        for i in 0..200 {
            m.push(sample(&status("Exposing", Some(0.7), false), t(i)));
        }
        assert_eq!(m.samples.len(), 181);
    }

    #[test]
    fn limits_from_settings() {
        let l = Limits::from_json(&json!({"rms_max": 2.0, "cloud_max": "x"}));
        assert_eq!(l.rms_max, 2.0);
        assert_eq!(l.cloud_max, 60.0);
    }
}
