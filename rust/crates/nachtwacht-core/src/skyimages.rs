//! Online hemelbeelden: survey-opnames (CDS hips2fits) en foto's van Wikipedia, met een cache.
//!
//! Zelfde gedrag als `astroassist/skyimages.py`: alles wordt één keer gedownload en daarna uit
//! `<datadir>/cache/sky` gelezen (zelfde bestandsnamen als de Python-app, dus de cache wordt
//! gedeeld). De beelden zijn J2000, noord boven en oost links, in een TAN-projectie.

use crate::ephem::{self, DEG};
use crate::settings::data_dir;
use crate::sky::gnomonic;
use chrono::{DateTime, Utc};
use nachtwacht_i18n::tr;
use sha1::{Digest, Sha1};
use std::path::PathBuf;
use std::time::Duration;

pub const HIPS_HOSTS: [&str; 2] = [
    "https://alasky.cds.unistra.fr",
    "https://alaskybis.cds.unistra.fr",
];

/// (sleutel, HiPS-id, naam, bronvermelding)
pub const SURVEYS: [(&str, &str, &str, &str); 3] = [
    (
        "dss",
        "CDS/P/DSS2/color",
        nachtwacht_i18n::n_("DSS2 kleur"),
        nachtwacht_i18n::n_(
            "Beeld: Digitized Sky Survey (STScI/NASA, Caltech/Palomar, AAO) via CDS hips2fits",
        ),
    ),
    (
        "panstarrs",
        "CDS/P/PanSTARRS/DR1/color-z-zg-g",
        "Pan-STARRS",
        nachtwacht_i18n::n_("Beeld: Pan-STARRS1 (STScI/IfA Hawaii) via CDS hips2fits"),
    ),
    (
        "mellinger",
        "CDS/P/Mellinger/color",
        "Mellinger",
        nachtwacht_i18n::n_("Beeld: Axel Mellinger, Milky Way Panorama, via CDS hips2fits"),
    ),
];

fn survey(key: &str) -> &'static (&'static str, &'static str, &'static str, &'static str) {
    SURVEYS.iter().find(|s| s.0 == key).unwrap_or(&SURVEYS[0])
}

pub fn survey_name(key: &str) -> &'static str {
    nachtwacht_i18n::t(survey(key).2)
}

/// Polaris, J2000 (Hipparcos), zoals in de Python-app.
pub const POLARIS: (f64, f64) = (37.9546, 89.2641);

fn user_agent() -> String {
    format!(
        "Nachtwacht/{} (https://github.com/chrisevenhuis2000-ai/astro-assistent)",
        crate::VERSION
    )
}

/// Beschrijving van een survey-opname: midden, beeldveld en grootte.
#[derive(Debug, Clone, PartialEq)]
pub struct SkyMeta {
    pub ra: f64,
    pub dec: f64,
    /// graden langs de breedte
    pub fov: f64,
    pub width: u32,
    pub height: u32,
    pub credit: String,
}

impl SkyMeta {
    pub fn new(survey_key: &str, ra: f64, dec: f64, fov: f64, width: u32, height: u32) -> Self {
        Self {
            ra,
            dec,
            fov,
            width,
            height,
            credit: nachtwacht_i18n::t(survey(survey_key).3).to_string(),
        }
    }

    pub fn px_per_deg(&self) -> f64 {
        self.width as f64 / self.fov
    }

    /// Pixel (x, y) van een hemelpositie (graden J2000) in dit beeld.
    pub fn project(&self, ra: f64, dec: f64) -> (f64, f64) {
        let (xi, eta) = gnomonic(self.ra, self.dec, ra, dec);
        let s = self.px_per_deg();
        (
            self.width as f64 / 2.0 - xi * s,
            self.height as f64 / 2.0 - eta * s,
        )
    }
}

/// Een gedownload beeld (JPG-bytes) met de bijbehorende gegevens.
#[derive(Debug, Clone)]
pub struct SkyImage {
    pub data: Vec<u8>,
    pub meta: SkyMeta,
}

// --- Cache --------------------------------------------------------------------------------

pub fn cache_dir() -> PathBuf {
    data_dir().join("cache").join("sky")
}

fn cache_file(key: &str) -> PathBuf {
    let digest = Sha1::digest(key.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    cache_dir().join(format!("{hex}.bin"))
}

pub fn is_cached(key: &str) -> bool {
    cache_file(key).exists()
}

/// Lees uit de cache, of haal op met `fetch` en bewaar (atomair via een tijdelijk bestand).
pub fn cached(
    key: &str,
    fetch: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<Vec<u8>, String> {
    let f = cache_file(key);
    if let Ok(d) = std::fs::read(&f) {
        if !d.is_empty() {
            return Ok(d);
        }
    }
    let data = fetch()?;
    if std::fs::create_dir_all(cache_dir()).is_ok() {
        let tmp = f.with_extension(format!(
            "{}.{:?}.tmp",
            std::process::id(),
            std::thread::current().id()
        ));
        if std::fs::write(&tmp, &data).is_ok() && std::fs::rename(&tmp, &f).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    Ok(data)
}

// --- Survey-opnames -------------------------------------------------------------------------

/// Querystring zoals Python's `urlencode` hem maakt (voor gelijke cachesleutels).
pub(crate) fn quote_plus(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn hips_url(
    survey_key: &str,
    ra: f64,
    dec: f64,
    fov: f64,
    width: u32,
    height: u32,
    host: &str,
) -> String {
    let q = [
        ("hips", survey(survey_key).1.to_string()),
        ("width", width.to_string()),
        ("height", height.to_string()),
        ("fov", format!("{fov:.4}")),
        ("ra", format!("{ra:.5}")),
        ("dec", format!("{dec:.5}")),
        ("projection", "TAN".into()),
        ("format", "jpg".into()),
    ];
    let qs: Vec<String> = q
        .iter()
        .map(|(k, v)| format!("{k}={}", quote_plus(v)))
        .collect();
    format!("{host}/hips-image-services/hips2fits?{}", qs.join("&"))
}

pub(crate) fn agent(timeout_s: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_s)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub(crate) fn get_bytes(
    agent: &ureq::Agent,
    url: &str,
    want_image: bool,
) -> Result<Vec<u8>, String> {
    let mut r = agent
        .get(url)
        .header("User-Agent", &user_agent())
        .call()
        .map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let ctype = r
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = r
        .body_mut()
        .with_config()
        .limit(60_000_000)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    if status != 200 || (want_image && !ctype.starts_with("image")) {
        let txt: String = String::from_utf8_lossy(&body).chars().take(200).collect();
        return Err(format!("{status} {txt}"));
    }
    Ok(body)
}

/// Survey-opname rond ra/dec (graden). Valt terug op de tweede CDS-server.
pub fn survey_image(
    survey_key: &str,
    ra: f64,
    dec: f64,
    fov: f64,
    width: u32,
    height: u32,
) -> Result<SkyImage, String> {
    let key = hips_url(survey_key, ra, dec, fov, width, height, "");
    let data = cached(&key, || {
        if std::env::var_os("NACHTWACHT_OFFLINE").is_some() {
            return Err("offline (NACHTWACHT_OFFLINE)".into());
        }
        let a = agent(40);
        let mut last = String::new();
        for host in HIPS_HOSTS {
            match get_bytes(
                &a,
                &hips_url(survey_key, ra, dec, fov, width, height, host),
                true,
            ) {
                Ok(d) => return Ok(d),
                Err(e) => last = e,
            }
        }
        Err(tr!(
            "Hemelbeeld ophalen lukte niet ({last}). Is er internet?",
            last = last
        ))
    })?;
    Ok(SkyImage {
        data,
        meta: SkyMeta::new(survey_key, ra, dec, fov, width, height),
    })
}

/// DSS-opname rond Polaris, groot genoeg voor het hele poolzoekerbeeld.
pub fn polar_scope_image() -> Result<SkyImage, String> {
    survey_image("dss", POLARIS.0, POLARIS.1, 4.4, 900, 900)
}

/// Brede opname rond Polaris met Grote Beer en Cassiopeia erin.
pub fn pole_finder_image() -> Result<SkyImage, String> {
    survey_image("mellinger", POLARIS.0, POLARIS.1, 110.0, 900, 900)
}

/// Gegevens van de beeldvulling voor het tabblad Doelen: (survey, ra, dec, fov) zoals Python.
pub fn target_survey_args(
    survey_key: &str,
    ra_deg: f64,
    dec_deg: f64,
    size_w_arcmin: f64,
    size_h_arcmin: f64,
    fov_w_deg: f64,
) -> (&'static str, f64, f64, f64) {
    let fov = fov_w_deg
        .max(size_w_arcmin / 60.0)
        .max(size_h_arcmin / 60.0 * 1.5)
        * 1.6;
    let mut key = survey(survey_key).0;
    if key == "panstarrs" && dec_deg < -29.0 {
        key = "dss";
    }
    (key, ra_deg, dec_deg, (fov * 1000.0).round() / 1000.0)
}

// --- Wikipedia --------------------------------------------------------------------------------

pub fn wiki_title(name: &str) -> String {
    let special = [
        ("M65/M66", "Leo Triplet"),
        ("NGC 869/884", "Double Cluster"),
        ("Sh2-155", "Cave Nebula"),
        ("NGC 6960", "Veil Nebula"),
        ("NGC 6992", "Veil Nebula"),
        ("NGC 2264", "Cone Nebula"),
        ("IC 434", "Horsehead Nebula"),
    ];
    if let Some((_, t)) = special.iter().find(|(n, _)| *n == name) {
        return t.to_string();
    }
    if let Some(num) = name.strip_prefix('M') {
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
            return format!("Messier {num}");
        }
    }
    name.to_string()
}

#[derive(Debug, Clone)]
pub struct WikiPhoto {
    pub data: Vec<u8>,
    pub title: String,
    pub file: String,
    pub page_url: String,
}

impl WikiPhoto {
    pub fn file_url(&self) -> String {
        format!(
            "https://commons.wikimedia.org/wiki/File:{}",
            quote_plus(&self.file.replace(' ', "_")).replace("%2F", "/")
        )
    }
}

/// De hoofdafbeelding van het (Engelstalige) Wikipedia-artikel over dit object.
pub fn wiki_photo(name: &str, size: u32) -> Result<WikiPhoto, String> {
    let title = wiki_title(name);
    let meta_key = format!("wiki-meta:{title}:{size}");
    let offline = std::env::var_os("NACHTWACHT_OFFLINE").is_some();
    let meta = cached(&meta_key, || {
        if offline {
            return Err("offline (NACHTWACHT_OFFLINE)".into());
        }
        let a = agent(30);
        let mut r = a
            .get("https://en.wikipedia.org/w/api.php")
            .header("User-Agent", &user_agent())
            .query("action", "query")
            .query("titles", &title)
            .query("prop", "pageimages|info")
            .query("piprop", "thumbnail|name")
            .query("pithumbsize", size.to_string())
            .query("inprop", "url")
            .query("redirects", "1")
            .query("format", "json")
            .query("formatversion", "2")
            .call()
            .map_err(|e| e.to_string())?;
        let text = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let page = &v["query"]["pages"][0];
        let Some(src) = page["thumbnail"]["source"].as_str() else {
            return Err(tr!(
                "Geen foto gevonden op Wikipedia voor {title}.",
                title = title
            ));
        };
        Ok([
            src,
            page["pageimage"].as_str().unwrap_or(""),
            page["fullurl"].as_str().unwrap_or(""),
            page["title"].as_str().unwrap_or(&title),
        ]
        .join("\n")
        .into_bytes())
    })?;
    let meta = String::from_utf8_lossy(&meta).to_string();
    let mut parts = meta.split('\n');
    let src = parts.next().unwrap_or("").to_string();
    let file = parts.next().unwrap_or("").to_string();
    let page_url = parts.next().unwrap_or("").to_string();
    let real_title = parts.next().unwrap_or(&title).to_string();
    let data = cached(&src, || {
        if offline {
            return Err("offline (NACHTWACHT_OFFLINE)".into());
        }
        get_bytes(&agent(30), &src, false)
    })?;
    Ok(WikiPhoto {
        data,
        title: real_title,
        file,
        page_url,
    })
}

// --- Poolgebied ---------------------------------------------------------------------------------

/// Waar de hemelpool van `when` ligt in J2000-coördinaten (alleen precessie, Meeus 21.2).
///
/// Uit de precessieformule volgt dat het punt met α₀ + ζ = 0 en δ₀ = 90° − θ op δ = 90° uitkomt.
pub fn pole_of_date_j2000(when: DateTime<Utc>) -> (f64, f64) {
    let t = ephem::centuries_tt(when);
    let zeta = 2306.2181 * t + 0.30188 * t * t + 0.017998 * t.powi(3);
    let theta = 2004.3109 * t - 0.42665 * t * t - 0.041833 * t.powi(3);
    ((-zeta / 3600.0).rem_euclid(360.0), 90.0 - theta / 3600.0)
}

/// (pool-pixel, draaiing in graden met de klok mee, afstand pool–Polaris in beeldpixels).
///
/// Draait het beeld zo dat Polaris vanaf de pool op de gegeven klokstand staat.
pub fn orientation(meta: &SkyMeta, pole: (f64, f64), clock: f64) -> ((f64, f64), f64, f64) {
    let (px, py) = meta.project(pole.0, pole.1);
    let (sx, sy) = meta.project(POLARIS.0, POLARIS.1);
    let ang_img = (-(sy - py)).atan2(sx - px) / DEG;
    (
        (px, py),
        ang_img - (90.0 - clock * 30.0),
        (sx - px).hypot(sy - py),
    )
}

/// Heldere sterren rond de pool (J2000, graden, magnitude) voor de zoekkaart.
pub const STARS: [(&str, f64, f64, f64); 24] = [
    ("Polaris", 37.95, 89.26, 2.0),
    ("Kochab", 222.68, 74.16, 2.1),
    ("Pherkad", 230.18, 71.83, 3.0),
    ("zeta UMi", 236.01, 77.79, 4.3),
    ("eps UMi", 251.49, 82.04, 4.2),
    ("delta UMi", 263.05, 86.59, 4.4),
    ("eta UMi", 244.38, 75.76, 5.0),
    ("Dubhe", 165.93, 61.75, 1.8),
    ("Merak", 165.46, 56.38, 2.4),
    ("Phecda", 178.46, 53.69, 2.4),
    ("Megrez", 183.86, 57.03, 3.3),
    ("Alioth", 193.51, 55.96, 1.8),
    ("Mizar", 200.98, 54.93, 2.2),
    ("Alkaid", 206.89, 49.31, 1.9),
    ("Caph", 2.29, 59.15, 2.3),
    ("Schedar", 10.13, 56.54, 2.2),
    ("gamma Cas", 14.18, 60.72, 2.2),
    ("Ruchbah", 21.45, 60.24, 2.7),
    ("Segin", 28.60, 63.67, 3.4),
    ("Alderamin", 319.64, 62.59, 2.5),
    ("Errai", 354.84, 77.63, 3.2),
    ("Capella", 79.17, 45.99, 0.1),
    ("Vega", 279.23, 38.78, 0.0),
    ("Deneb", 310.36, 45.28, 1.3),
];

pub const LINES: [(&str, &str); 18] = [
    ("Polaris", "delta UMi"),
    ("delta UMi", "eps UMi"),
    ("eps UMi", "zeta UMi"),
    ("zeta UMi", "eta UMi"),
    ("eta UMi", "Pherkad"),
    ("Pherkad", "Kochab"),
    ("Kochab", "zeta UMi"),
    ("Dubhe", "Merak"),
    ("Merak", "Phecda"),
    ("Phecda", "Megrez"),
    ("Megrez", "Dubhe"),
    ("Megrez", "Alioth"),
    ("Alioth", "Mizar"),
    ("Mizar", "Alkaid"),
    ("Caph", "Schedar"),
    ("Schedar", "gamma Cas"),
    ("gamma Cas", "Ruchbah"),
    ("Ruchbah", "Segin"),
];

/// Verleng Merak → Dubhe ongeveer 5× en je komt bij Polaris.
pub const POINTERS: (&str, &str) = ("Merak", "Dubhe");

pub const CONSTELLATIONS: [(&str, &str); 4] = [
    (nachtwacht_i18n::n_("Grote Beer"), "Megrez"),
    ("Cassiopeia", "gamma Cas"),
    (nachtwacht_i18n::n_("Kleine Beer"), "Pherkad"),
    ("Cepheus", "Alderamin"),
];

pub fn star(name: &str) -> Option<(f64, f64, f64)> {
    STARS.iter().find(|s| s.0 == name).map(|s| (s.1, s.2, s.3))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn cache_keys_match_python() {
        // Uitkomst van astroassist/skyimages.py (hips_url met host="" en sha1).
        let k = hips_url("dss", 83.82, -5.391, 3.312, 900, 600, "");
        assert_eq!(k, "/hips-image-services/hips2fits?hips=CDS%2FP%2FDSS2%2Fcolor&width=900&height=600&fov=3.3120&ra=83.82000&dec=-5.39100&projection=TAN&format=jpg");
        assert!(cache_file(&k).ends_with("53f935b4d7f2065d41f84641f03aff80d5339a21.bin"));
        let k = hips_url("mellinger", POLARIS.0, POLARIS.1, 110.0, 900, 900, "");
        assert!(cache_file(&k).ends_with("19af85b33b8cfad8bc5b8ce52a5bf4bcee9ac2d9.bin"));
        let k = hips_url("panstarrs", 10.6847, 41.269, 4.4, 900, 900, "");
        assert!(cache_file(&k).ends_with("2763352138a760cddea54a3ba0ec2d7c8f880d88.bin"));
    }

    #[test]
    fn pole_of_date_precesses_back_to_90() {
        let t = Utc.with_ymd_and_hms(2026, 12, 17, 0, 0, 0).unwrap();
        let (ra, dec) = pole_of_date_j2000(t);
        let (_, d) = ephem::precess_from_j2000(ra, dec, ephem::centuries_tt(t));
        assert!(d > 89.9999, "{d}");
        // PyEphem: Equatorial(0, 90, epoch=2026/12/17) in J2000 = (359.82729°, 89.849914°)
        assert!(
            (ra - 359.82729).abs() < 1e-4 && (dec - 89.849914).abs() < 1e-5,
            "{ra} {dec}"
        );
    }

    #[test]
    fn orientation_puts_polaris_on_clock() {
        let m = SkyMeta::new("dss", POLARIS.0, POLARIS.1, 4.4, 900, 900);
        let pole = (0.0, 90.0);
        for clock in [0.0, 3.0, 7.5] {
            let ((px, py), rot, sep) = orientation(&m, pole, clock);
            let (sx, sy) = m.project(POLARIS.0, POLARIS.1);
            // draai (met de klok mee in y-omlaag) en kijk welke klokstand Polaris krijgt
            let a = rot * DEG;
            let (dx, dy) = (sx - px, sy - py);
            let (rx, ry) = (dx * a.cos() - dy * a.sin(), dx * a.sin() + dy * a.cos());
            let ang = (-ry).atan2(rx) / DEG; // 90 = boven = 12 uur
            let got = ((90.0 - ang) / 30.0).rem_euclid(12.0);
            assert!(
                (got - clock)
                    .rem_euclid(12.0)
                    .min((clock - got).rem_euclid(12.0))
                    < 1e-6
            );
            assert!((sep / m.px_per_deg() - 0.7359).abs() < 0.01);
        }
    }

    #[test]
    fn wiki_titles() {
        assert_eq!(wiki_title("M31"), "Messier 31");
        assert_eq!(wiki_title("IC 434"), "Horsehead Nebula");
        assert_eq!(wiki_title("NGC 7000"), "NGC 7000");
        assert_eq!(wiki_title("Mx"), "Mx");
    }

    #[test]
    fn survey_args() {
        let (k, _, _, fov) = target_survey_args("panstarrs", 83.8, -40.0, 85.0, 60.0, 2.8);
        assert_eq!(k, "dss");
        assert!((fov - 2.8 * 1.6).abs() < 1e-9);
        let (k, ..) = target_survey_args("panstarrs", 10.0, 41.0, 10.0, 10.0, 2.8);
        assert_eq!(k, "panstarrs");
    }
}
