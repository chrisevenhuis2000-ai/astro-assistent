//! E-mail met het eindbeeld van de nacht, rechtstreeks via SMTP (zonder Python of Siril).
//!
//! Instellingen staan in de sectie `mail` van de instellingen:
//! `server`, `poort`, `beveiliging` (`starttls`, `tls` of `geen`), `gebruiker`, `wachtwoord`,
//! `van` en `aan` (komma's of puntkomma's tussen meerdere adressen).
//!
//! Het wachtwoord wordt op Windows versleuteld bewaard met DPAPI (alleen jouw Windows-account
//! kan het lezen). Leeg wachtwoord: dan geldt de omgevingsvariabele `ASTRO_SMTP_PASSWORD`,
//! dezelfde als bij de oude astro-pipeline.

use lettre::message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};
use nachtwacht_i18n::tr;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

/// Grootste bijlage; grotere beelden worden verkleind meegestuurd door de aanroeper of
/// alleen genoemd (Gmail staat 25 MB toe, inclusief de base64-opslag).
pub const MAX_ATTACHMENT: u64 = 18 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// Poort 587: gewone verbinding die naar TLS overschakelt.
    StartTls,
    /// Poort 465: meteen TLS.
    Tls,
    /// Geen versleuteling (alleen voor een server op je eigen netwerk).
    None,
}

impl Security {
    pub fn key(self) -> &'static str {
        match self {
            Security::StartTls => "starttls",
            Security::Tls => "tls",
            Security::None => "geen",
        }
    }
    pub fn from_key(s: &str) -> Self {
        match s {
            "tls" | "ssl" => Security::Tls,
            "geen" | "none" => Security::None,
            _ => Security::StartTls,
        }
    }
    pub fn default_port(self) -> u16 {
        match self {
            Security::StartTls => 587,
            Security::Tls => 465,
            Security::None => 25,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MailConfig {
    pub server: String,
    pub port: u16,
    pub security: Security,
    pub user: String,
    /// Al ontsleuteld.
    pub password: String,
    pub from: String,
    pub to: Vec<String>,
}

/// Lijst adressen uit "a@b.nl, c@d.nl; e@f.nl".
pub fn split_addresses(s: &str) -> Vec<String> {
    s.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(String::from)
        .collect()
}

impl MailConfig {
    /// Uit de sectie `mail` van de instellingen. `None` als er geen server of ontvanger is.
    pub fn from_settings(v: &Value) -> Option<Self> {
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let server = s("server");
        let to = split_addresses(&s("aan"));
        if server.is_empty() || to.is_empty() {
            return None;
        }
        let security = Security::from_key(&s("beveiliging"));
        let port = v["poort"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
            .unwrap_or(security.default_port());
        let user = s("gebruiker");
        let mut password = reveal(&s("wachtwoord"));
        if password.is_empty() {
            password = std::env::var("ASTRO_SMTP_PASSWORD").unwrap_or_default();
        }
        let from = match s("van") {
            f if f.is_empty() => user.clone(),
            f => f,
        };
        Some(Self {
            server,
            port,
            security,
            user,
            password,
            from,
            to,
        })
    }
}

/// Bekende instellingen voor veelgebruikte diensten: (naam, server, poort, beveiliging).
pub const PROVIDERS: [(&str, &str, u16, Security); 5] = [
    ("Gmail", "smtp.gmail.com", 587, Security::StartTls),
    (
        "Outlook / Hotmail",
        "smtp-mail.outlook.com",
        587,
        Security::StartTls,
    ),
    ("KPN", "smtp.kpnmail.nl", 587, Security::StartTls),
    ("Ziggo", "smtp.ziggo.nl", 587, Security::StartTls),
    ("iCloud", "smtp.mail.me.com", 587, Security::StartTls),
];

/// Een bijlage: bestandsnaam, MIME-type en inhoud.
pub struct Attach {
    pub name: String,
    pub mime: String,
    pub data: Vec<u8>,
}

impl Attach {
    /// Een bestand van schijf; het MIME-type volgt uit de extensie.
    pub fn file(path: &Path) -> std::io::Result<Self> {
        let data = std::fs::read(path)?;
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mime = match ext.as_str() {
            "jpg" | "jpeg" => "image/jpeg",
            "png" => "image/png",
            "tif" | "tiff" => "image/tiff",
            "txt" | "log" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        };
        Ok(Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            mime: mime.into(),
            data,
        })
    }
}

fn mailbox(s: &str) -> Result<Mailbox, String> {
    s.parse::<Mailbox>()
        .map_err(|_| tr!("Ongeldig e-mailadres: {a}", a = s).to_string())
}

/// Bouw het bericht (los van het versturen, zodat het te testen is).
pub fn build(
    cfg: &MailConfig,
    subject: &str,
    body: &str,
    attachments: Vec<Attach>,
) -> Result<Message, String> {
    let mut b = Message::builder()
        .from(mailbox(&cfg.from)?)
        .subject(subject);
    for t in &cfg.to {
        b = b.to(mailbox(t)?);
    }
    let text = SinglePart::builder()
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string());
    let msg = if attachments.is_empty() {
        b.singlepart(text)
    } else {
        let mut mp = MultiPart::mixed().singlepart(text);
        for a in attachments {
            let ct = ContentType::parse(&a.mime).unwrap_or(ContentType::TEXT_PLAIN);
            mp = mp.singlepart(Attachment::new(a.name).body(a.data, ct));
        }
        b.multipart(mp)
    };
    msg.map_err(|e| e.to_string())
}

/// Verstuur een bericht. Geeft een foutmelding in gewone taal.
pub fn send(
    cfg: &MailConfig,
    subject: &str,
    body: &str,
    attachments: Vec<Attach>,
) -> Result<(), String> {
    let msg = build(cfg, subject, body, attachments)?;
    let tls = || {
        TlsParameters::new(cfg.server.clone())
            .map_err(|e| tr!("TLS lukt niet: {e}", e = e).to_string())
    };
    let mut t = SmtpTransport::builder_dangerous(&cfg.server)
        .port(cfg.port)
        .timeout(Some(Duration::from_secs(60)));
    t = match cfg.security {
        Security::StartTls => t.tls(Tls::Required(tls()?)),
        Security::Tls => t.tls(Tls::Wrapper(tls()?)),
        Security::None => t.tls(Tls::None),
    };
    if !cfg.user.is_empty() {
        t = t.credentials(Credentials::new(cfg.user.clone(), cfg.password.clone()));
    }
    t.build().send(&msg).map(|_| ()).map_err(|e| explain(&e))
}

fn explain(e: &lettre::transport::smtp::Error) -> String {
    let raw = e.to_string();
    let low = raw.to_lowercase();
    if e.is_permanent() && (low.contains("auth") || low.contains("535") || low.contains("534")) {
        tr!("De mailserver weigert de inlog. Controleer gebruikersnaam en wachtwoord; bij Gmail is een app-wachtwoord nodig. ({e})", e = raw)
    } else if low.contains("timed out") || low.contains("timeout") {
        tr!(
            "Geen antwoord van de mailserver. Controleer server en poort, en je internet. ({e})",
            e = raw
        )
    } else if low.contains("dns") || low.contains("resolve") || low.contains("lookup") {
        tr!(
            "Mailserver niet gevonden. Controleer de servernaam. ({e})",
            e = raw
        )
    } else {
        tr!("Versturen mislukt: {e}", e = raw)
    }
}

/// Testmail zonder bijlage.
pub fn send_test(cfg: &MailConfig) -> Result<(), String> {
    send(
        cfg,
        tr!("Nightgazer: testmail"),
        tr!("Dit is een testbericht van Nightgazer. Komt dit aan, dan krijg je na een automatische nacht hier ook je eindbeeld."),
        vec![],
    )
}

// ---------------------------------------------------------------- wachtwoord bewaren

const PREFIX: &str = "dpapi:";

/// Maak een wachtwoord klaar om te bewaren. Op Windows versleuteld met DPAPI.
pub fn conceal(plain: &str) -> String {
    if plain.is_empty() {
        return String::new();
    }
    #[cfg(windows)]
    if let Some(b) = dpapi::protect(plain.as_bytes()) {
        return format!("{PREFIX}{}", b64::encode(&b));
    }
    plain.to_string()
}

/// Het bewaarde wachtwoord weer leesbaar maken.
pub fn reveal(stored: &str) -> String {
    let Some(rest) = stored.strip_prefix(PREFIX) else {
        return stored.to_string();
    };
    #[cfg(windows)]
    {
        if let Some(p) = b64::decode(rest).and_then(|b| dpapi::unprotect(&b)) {
            return String::from_utf8_lossy(&p).into_owned();
        }
    }
    let _ = rest;
    String::new()
}

/// Zet het wachtwoord in de mailsectie (versleuteld waar dat kan).
pub fn set_password(section: &mut Value, plain: &str) {
    section["wachtwoord"] = json!(conceal(plain));
}

#[cfg_attr(not(windows), allow(dead_code))]
mod b64 {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    pub fn decode(s: &str) -> Option<Vec<u8>> {
        let mut out = vec![];
        let mut buf = 0u32;
        let mut bits = 0;
        for ch in s.bytes().filter(|c| *c != b'=') {
            let v = A.iter().position(|a| *a == ch)? as u32;
            buf = buf << 6 | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((buf >> bits & 0xff) as u8);
            }
        }
        Some(out)
    }
}

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    fn run(input: &[u8], protect: bool) -> Option<Vec<u8>> {
        let inp = CRYPT_INTEGER_BLOB {
            cbData: input.len() as u32,
            pbData: input.as_ptr() as *mut u8,
        };
        let mut out = CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: std::ptr::null_mut(),
        };
        // SAFETY: geldige in- en uitvoerblobs; de uitvoer wordt met LocalFree vrijgegeven.
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &inp,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            } else {
                CryptUnprotectData(
                    &inp,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out,
                )
            }
        };
        if ok == 0 || out.pbData.is_null() {
            return None;
        }
        // SAFETY: Windows gaf een buffer van cbData bytes terug.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
        unsafe { LocalFree(out.pbData as _) };
        Some(v)
    }

    pub fn protect(b: &[u8]) -> Option<Vec<u8>> {
        run(b, true)
    }
    pub fn unprotect(b: &[u8]) -> Option<Vec<u8>> {
        run(b, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_from_settings() {
        let v = json!({"server": "smtp.gmail.com", "gebruiker": "a@b.nl", "aan": "a@b.nl; c@d.nl",
                        "beveiliging": "tls", "wachtwoord": "geheim"});
        let c = MailConfig::from_settings(&v).unwrap();
        assert_eq!(c.port, 465);
        assert_eq!(c.from, "a@b.nl");
        assert_eq!(c.to, vec!["a@b.nl", "c@d.nl"]);
        assert_eq!(c.password, "geheim");
        assert!(MailConfig::from_settings(&json!({"server": "x"})).is_none());
    }

    #[test]
    fn builds_message_with_attachment() {
        let c = MailConfig::from_settings(
            &json!({"server": "s", "gebruiker": "a@b.nl", "aan": "c@d.nl"}),
        )
        .unwrap();
        let m = build(
            &c,
            "M42",
            "tekst",
            vec![Attach {
                name: "m42.jpg".into(),
                mime: "image/jpeg".into(),
                data: vec![1, 2, 3],
            }],
        )
        .unwrap();
        let raw = String::from_utf8_lossy(&m.formatted()).into_owned();
        assert!(raw.contains("Subject: M42"));
        assert!(raw.contains("m42.jpg"));
        assert!(build(&c, "x", "y", vec![]).is_ok());
        let bad = MailConfig {
            to: vec!["geen adres".into()],
            ..c
        };
        assert!(build(&bad, "x", "y", vec![]).is_err());
    }

    #[test]
    fn base64_roundtrip() {
        for s in ["", "a", "ab", "abc", "abcd", "wachtwoord met spaties!"] {
            assert_eq!(
                b64::decode(&b64::encode(s.as_bytes())).unwrap(),
                s.as_bytes()
            );
        }
        assert_eq!(b64::encode(b"Man"), "TWFu");
    }

    #[test]
    fn plain_password_on_other_systems() {
        let c = conceal("x");
        assert_eq!(reveal(&c), "x");
        assert_eq!(reveal(""), "");
    }
}
