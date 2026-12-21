//! Meldingen op de telefoon via [ntfy](https://docs.ntfy.sh/publish/): een gratis, open
//! dienst (of een eigen server) waar de telefoon-app zich op een zelfgekozen onderwerp
//! abonneert. Nightgazer stuurt er een kort bericht heen als er 's nachts iets gebeurt.
//!
//! Protocol ("Publish as JSON"): `POST <server>/` met
//! `{"topic": …, "title": …, "message": …, "priority": 1..5, "tags": […]}`; een toegangstoken
//! gaat mee als `Authorization: Bearer <token>`.

use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

/// De openbare server van ntfy.
pub const DEFAULT_SERVER: &str = "https://ntfy.sh";

/// Soort gebeurtenis; bepaalt of er een melding gaat en hoe dringend die is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// De nacht is klaar (of gestopt).
    Finished,
    /// Er is iets misgegaan waardoor de nacht stilstaat of een doel is overgeslagen.
    Problem,
    /// Nightgazer wacht op een antwoord (afdekken, flatpaneel, scherpstellen).
    Question,
    /// Wolken: wachten, of weer verder.
    Clouds,
    /// Een nieuw doel is begonnen.
    Target,
    /// Meridiaanflip gedaan.
    Flip,
}

impl Event {
    pub const ALL: [Event; 6] = [
        Event::Finished,
        Event::Problem,
        Event::Question,
        Event::Clouds,
        Event::Target,
        Event::Flip,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Event::Finished => "klaar",
            Event::Problem => "probleem",
            Event::Question => "vraag",
            Event::Clouds => "wolken",
            Event::Target => "doel",
            Event::Flip => "flip",
        }
    }

    /// Prioriteit bij ntfy: 3 = gewoon, 4 = hoog (trilt door), 5 = dringend.
    pub fn priority(self) -> u8 {
        match self {
            Event::Problem | Event::Question => 4,
            Event::Finished | Event::Clouds => 3,
            Event::Target | Event::Flip => 2,
        }
    }

    /// Emoji-label van ntfy (korte code).
    pub fn tag(self) -> &'static str {
        match self {
            Event::Finished => "white_check_mark",
            Event::Problem => "warning",
            Event::Question => "question",
            Event::Clouds => "cloud",
            Event::Target => "telescope",
            Event::Flip => "arrows_counterclockwise",
        }
    }

    /// Staat deze soort standaard aan?
    pub fn default_on(self) -> bool {
        !matches!(self, Event::Target | Event::Flip)
    }
}

/// Instellingen (onder `"meldingen"`).
#[derive(Debug, Clone, PartialEq)]
pub struct PushConfig {
    pub enabled: bool,
    pub server: String,
    pub topic: String,
    /// Toegangstoken voor een afgeschermd onderwerp (leeg = geen).
    pub token: String,
    /// Soorten die uit staan (sleutels van [`Event::key`]).
    pub off: Vec<String>,
}

impl Default for PushConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server: DEFAULT_SERVER.into(),
            topic: String::new(),
            token: String::new(),
            off: Event::ALL
                .iter()
                .filter(|e| !e.default_on())
                .map(|e| e.key().to_string())
                .collect(),
        }
    }
}

impl PushConfig {
    pub fn from_settings(v: &Value) -> Self {
        let d = Self::default();
        let text = |k: &str, def: &str| {
            v[k].as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(def)
                .to_string()
        };
        Self {
            enabled: v["aan"].as_bool().unwrap_or(false),
            server: text("server", DEFAULT_SERVER),
            topic: text("onderwerp", ""),
            token: crate::mail::reveal(v["token"].as_str().unwrap_or("")),
            off: v["uit"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or(d.off),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "aan": self.enabled,
            "server": self.server,
            "onderwerp": self.topic,
            "token": crate::mail::conceal(&self.token),
            "uit": self.off,
        })
    }

    /// Gaat er voor deze soort een melding?
    pub fn wants(&self, e: Event) -> bool {
        self.enabled && !self.topic.trim().is_empty() && !self.off.iter().any(|k| k == e.key())
    }

    pub fn set_wanted(&mut self, e: Event, on: bool) {
        self.off.retain(|k| k != e.key());
        if !on {
            self.off.push(e.key().to_string());
        }
    }
}

/// Een willekeurig, lastig te raden onderwerp: wie het onderwerp kent kan meelezen, dus het
/// werkt als een wachtwoord.
pub fn suggest_topic() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut x = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1)
        ^ (std::process::id() as u64).rotate_left(32)
        ^ 0x9e37_79b9_7f4a_7c15;
    const ABC: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut s = String::from("nightgazer-");
    for _ in 0..14 {
        // xorshift64*
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let r = x.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33;
        s.push(ABC[(r % ABC.len() as u64) as usize] as char);
    }
    s
}

/// Is dit een bruikbaar onderwerp? ntfy staat letters, cijfers, `_` en `-` toe, tot 64 tekens.
pub fn valid_topic(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 64
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Het bericht zoals het naar de server gaat.
pub fn payload(cfg: &PushConfig, e: Event, title: &str, message: &str) -> Value {
    json!({
        "topic": cfg.topic.trim(),
        "title": title,
        "message": message,
        "priority": e.priority(),
        "tags": [e.tag()],
    })
}

/// Stuur een melding, ongeacht of de soort aan staat (de aanroeper vraagt [`PushConfig::wants`]).
pub fn send(cfg: &PushConfig, e: Event, title: &str, message: &str) -> Result<(), String> {
    let topic = cfg.topic.trim();
    if !valid_topic(topic) {
        return Err(tr!(
            "Het onderwerp mag alleen letters, cijfers, - en _ bevatten (hoogstens 64 tekens)."
        )
        .to_string());
    }
    let server = cfg.server.trim().trim_end_matches('/');
    if !(server.starts_with("https://") || server.starts_with("http://")) {
        return Err(tr!("Het adres van de server moet met https:// beginnen.").to_string());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let body = payload(cfg, e, title, message).to_string();
    let mut req = agent
        .post(format!("{server}/"))
        .header("Content-Type", "application/json");
    if !cfg.token.trim().is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", cfg.token.trim()));
    }
    let r = req
        .send(body.as_bytes())
        .map_err(|e| tr!("De meldingsserver is niet bereikbaar: {e}", e = e).to_string())?;
    match r.status().as_u16() {
        200..=299 => Ok(()),
        401 | 403 => Err(tr!(
            "De meldingsserver weigert het bericht: dit onderwerp is afgeschermd. Vul een toegangstoken in of kies een ander onderwerp."
        )
        .to_string()),
        429 => Err(tr!("Te veel meldingen achter elkaar; de server laat er even geen meer door.").to_string()),
        s => Err(tr!("De meldingsserver antwoordt met fout {a}.", a = s)),
    }
}

/// Proefmelding vanuit Instellingen.
pub fn send_test(cfg: &PushConfig) -> Result<(), String> {
    send(
        cfg,
        Event::Finished,
        tr!("Proefmelding van Nightgazer"),
        tr!("Als je dit op je telefoon ziet, werken de meldingen."),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// Eén verzoek opvangen en met `status` antwoorden; geeft het hele verzoek terug.
    fn serve_once(status: u16) -> (String, std::thread::JoinHandle<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let mut buf = vec![];
            let mut tmp = [0u8; 4096];
            loop {
                let n = s.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if buf.len() >= i + 4 + len {
                        break;
                    }
                }
            }
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            String::from_utf8_lossy(&buf).to_string()
        });
        (addr, h)
    }

    #[test]
    fn sends_json_with_topic_priority_and_token() {
        let (addr, h) = serve_once(200);
        let cfg = PushConfig {
            enabled: true,
            server: addr,
            topic: "nightgazer-test".into(),
            token: "tk_geheim".into(),
            ..PushConfig::default()
        };
        send(
            &cfg,
            Event::Problem,
            "Montering weg",
            "M31 · opname 12 van 60",
        )
        .unwrap();
        let req = h.join().unwrap();
        assert!(req.starts_with("POST / HTTP/1.1"), "{req}");
        assert!(req
            .to_lowercase()
            .contains("authorization: bearer tk_geheim"));
        let body: Value = serde_json::from_str(req.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(body["topic"], "nightgazer-test");
        assert_eq!(body["title"], "Montering weg");
        assert_eq!(body["message"], "M31 · opname 12 van 60");
        assert_eq!(body["priority"], 4);
        assert_eq!(body["tags"][0], "warning");
    }

    #[test]
    fn refusals_and_bad_input_give_clear_errors() {
        let (addr, h) = serve_once(403);
        let cfg = PushConfig {
            enabled: true,
            server: addr,
            topic: "abc".into(),
            ..PushConfig::default()
        };
        assert!(send(&cfg, Event::Finished, "t", "m").is_err());
        h.join().unwrap();
        let bad = PushConfig {
            topic: "met spatie".into(),
            ..cfg.clone()
        };
        assert!(send(&bad, Event::Finished, "t", "m").is_err());
        let bad = PushConfig {
            server: "ntfy.sh".into(),
            ..cfg
        };
        assert!(send(&bad, Event::Finished, "t", "m").is_err());
    }

    #[test]
    fn settings_round_trip_and_event_switches() {
        let mut c = PushConfig::default();
        assert!(!c.wants(Event::Finished), "uit zolang er geen onderwerp is");
        c.enabled = true;
        c.topic = suggest_topic();
        assert!(valid_topic(&c.topic), "{}", c.topic);
        assert_ne!(suggest_topic(), "nightgazer-");
        c.token = "tk_x".into();
        assert!(c.wants(Event::Finished) && c.wants(Event::Problem));
        assert!(!c.wants(Event::Target), "standaard uit");
        c.set_wanted(Event::Target, true);
        c.set_wanted(Event::Clouds, false);
        let back = PushConfig::from_settings(&c.to_json());
        assert_eq!(back, c);
        assert!(back.wants(Event::Target) && !back.wants(Event::Clouds));
        // lege instellingen = standaard
        assert_eq!(
            PushConfig::from_settings(&Value::Null),
            PushConfig::default()
        );
    }
}
