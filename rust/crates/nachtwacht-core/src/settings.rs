//! Instellingen en vaste mappen. Zelfde map en zelfde `settings.json` als de Python-app,
//! zodat je instellingen blijven staan als je overstapt.

use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Map voor instellingen, updates en logs (blijft staan bij updates).
///
/// Windows: `%LOCALAPPDATA%\AstroAssistent`, Linux: `$XDG_DATA_HOME/astro-assistent`
/// (standaard `~/.local/share/astro-assistent`). `ASTROASSIST_HOME` gaat voor.
pub fn data_dir() -> PathBuf {
    let base = if let Some(o) = std::env::var_os("ASTROASSIST_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(o)
    } else if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join("AppData").join("Local"));
        local.join("AstroAssistent")
    } else {
        let xdg = std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".local").join("share"));
        xdg.join("astro-assistent")
    };
    let _ = std::fs::create_dir_all(&base);
    base
}

/// Naam van de map met alles van de oefenmodus, in [`data_dir`].
pub const PRACTICE_DIR: &str = "oefenen";

static PRACTICE: AtomicBool = AtomicBool::new(false);

/// Oefenmodus aan of uit. Aan: [`user_dir`] is een eigen map, zodat oefenen nooit iets
/// verandert aan je eigen instellingen, plannen, opnames, masters en geschiedenis.
pub fn set_practice(on: bool) {
    PRACTICE.store(on, Ordering::SeqCst);
}

pub fn is_practice() -> bool {
    PRACTICE.load(Ordering::SeqCst)
}

/// Map voor wat van de gebruiker is: instellingen, sequenties, opnames, masters, historie.
/// Gelijk aan [`data_dir`], behalve in de oefenmodus. Wat je maar één keer wilt downloaden
/// (sterrencatalogus, hemelfoto's, updates) staat altijd in [`data_dir`].
pub fn user_dir() -> PathBuf {
    if !is_practice() {
        return data_dir();
    }
    let d = data_dir().join(PRACTICE_DIR);
    let _ = std::fs::create_dir_all(&d);
    d
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn defaults() -> Value {
    json!({
        "location": {"name": "Thuis (balkon)", "lat": 52.09, "lon": 5.12, "elevation": 10},
        "horizon": [[0, 20], [90, 20], [180, 20], [270, 20]],
        "optics": {"focal_length_mm": 731, "aperture_mm": 152, "sensor_w_mm": 35.8,
                   "sensor_h_mm": 23.9, "pixel_um": 6.54},
        "equipment": {"telescope": "Explore Scientific 152 Mak-Newton", "camera": "Canon EOS 6D",
                      "mount": "iOptron CEM25P"},
        "nina": {"enabled": false, "host": "localhost", "port": 1888},
        "pipeline": {"folder": "", "python": "", "work_dir": ""},
        "update": {"repo": "chrisevenhuis2000-ai/astro-assistent", "check_on_start": true},
        "sky": {"survey": "dss"},
        "framing": {},
        "polar": {"inverted_view": true},
        "checklist": {},
        "watch": {"rms_max": 1.5, "hfr_rise_pct": 30, "dew_margin": 2.0, "cloud_max": 60},
        "phone": {"enabled": false, "port": 8642}
    })
}

fn merge(base: &mut Value, extra: Value) {
    match (base, extra) {
        (Value::Object(b), Value::Object(e)) => {
            for (k, v) in e {
                match b.get_mut(&k) {
                    Some(slot @ Value::Object(_)) if v.is_object() => merge(slot, v),
                    _ => {
                        b.insert(k, v);
                    }
                }
            }
        }
        (b, e) => *b = e,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Optics {
    pub focal_length_mm: f64,
    pub aperture_mm: f64,
    pub sensor_w_mm: f64,
    pub sensor_h_mm: f64,
    pub pixel_um: f64,
}

impl Default for Optics {
    fn default() -> Self {
        serde_json::from_value(defaults()["optics"].clone()).unwrap()
    }
}

/// Namen van de uitrusting (de getallen staan in [`Optics`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Equipment {
    pub telescope: String,
    pub camera: String,
    pub mount: String,
}

impl Default for Equipment {
    fn default() -> Self {
        serde_json::from_value(defaults()["equipment"].clone()).unwrap()
    }
}

impl Equipment {
    /// Korte cameranaam voor labels: "Canon EOS 6D" -> "6D", "ZWO ASI2600MC Pro" -> "ASI2600MC Pro".
    pub fn camera_short(&self) -> String {
        short_name(&self.camera)
    }

    /// Korte naam van de montering: "iOptron CEM25P" -> "CEM25P".
    pub fn mount_short(&self) -> String {
        short_name(&self.mount)
    }
}

fn short_name(name: &str) -> String {
    let mut n = name.trim();
    for brand in [
        "Canon EOS ",
        "Canon ",
        "Nikon ",
        "Sony ",
        "ZWO ",
        "QHY ",
        "iOptron ",
        "Sky-Watcher ",
        "Skywatcher ",
        "Celestron ",
    ] {
        if let Some(rest) = n.strip_prefix(brand) {
            n = rest;
            break;
        }
    }
    if n.is_empty() {
        name.trim().to_string()
    } else {
        n.to_string()
    }
}

/// Camera's met bekende sensormaat en pixelgrootte, om snel te kiezen.
pub struct CameraPreset {
    pub name: &'static str,
    pub sensor_w_mm: f64,
    pub sensor_h_mm: f64,
    pub pixel_um: f64,
}

pub const CAMERAS: &[CameraPreset] = &[
    CameraPreset {
        name: "Canon EOS 6D",
        sensor_w_mm: 35.8,
        sensor_h_mm: 23.9,
        pixel_um: 6.54,
    },
    CameraPreset {
        name: "Canon EOS 6D Mark II",
        sensor_w_mm: 35.9,
        sensor_h_mm: 24.0,
        pixel_um: 5.67,
    },
    CameraPreset {
        name: "Canon EOS 5D Mark IV",
        sensor_w_mm: 36.0,
        sensor_h_mm: 24.0,
        pixel_um: 5.36,
    },
    CameraPreset {
        name: "Canon EOS R / Ra",
        sensor_w_mm: 36.0,
        sensor_h_mm: 24.0,
        pixel_um: 5.36,
    },
    CameraPreset {
        name: "Canon EOS 600D / 700D",
        sensor_w_mm: 22.3,
        sensor_h_mm: 14.9,
        pixel_um: 4.29,
    },
    CameraPreset {
        name: "Nikon D810A",
        sensor_w_mm: 35.9,
        sensor_h_mm: 24.0,
        pixel_um: 4.88,
    },
    CameraPreset {
        name: "Sony A7 III",
        sensor_w_mm: 35.6,
        sensor_h_mm: 23.8,
        pixel_um: 5.93,
    },
    CameraPreset {
        name: "ZWO ASI2600MC Pro",
        sensor_w_mm: 23.5,
        sensor_h_mm: 15.7,
        pixel_um: 3.76,
    },
    CameraPreset {
        name: "ZWO ASI533MC Pro",
        sensor_w_mm: 11.31,
        sensor_h_mm: 11.31,
        pixel_um: 3.76,
    },
    CameraPreset {
        name: "ZWO ASI294MC Pro",
        sensor_w_mm: 19.1,
        sensor_h_mm: 13.0,
        pixel_um: 4.63,
    },
    CameraPreset {
        name: "ZWO ASI183MC Pro",
        sensor_w_mm: 13.2,
        sensor_h_mm: 8.8,
        pixel_um: 2.4,
    },
];

/// Horizon uit een NINA-horizonbestand (.hrz): per regel "azimut hoogte", `#` = commentaar.
pub fn parse_nina_horizon(text: &str) -> Result<Vec<[f64; 2]>, String> {
    let mut pts = vec![];
    for (i, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let nums: Vec<f64> = line
            .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<f64>())
            .collect::<Result<_, _>>()
            .map_err(|_| tr!("regel {n}: geen getallen ({line})", n = i + 1, line = line))?;
        if nums.len() < 2 {
            return Err(tr!("regel {n}: azimut en hoogte verwacht", n = i + 1));
        }
        pts.push([nums[0].rem_euclid(360.0), nums[1].clamp(0.0, 90.0)]);
    }
    if pts.is_empty() {
        return Err(tr!("geen punten gevonden").into());
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    Ok(pts)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub elevation: f64,
}

/// Alle instellingen. Onbekende sleutels (ook van nieuwere versies) blijven bewaard.
#[derive(Debug, Clone)]
pub struct Settings {
    pub path: PathBuf,
    pub data: Value,
}

impl Settings {
    pub fn load_default() -> Self {
        Self::load(user_dir().join("settings.json"))
    }

    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut data = defaults();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&text) {
                let had_nina = v.get("nina").is_some_and(Value::is_object);
                let has_switch = v["nina"].get("enabled").is_some();
                merge(&mut data, v);
                if had_nina && !has_switch {
                    // van voor de schakelaar: de app praatte altijd met NINA, dus aan laten
                    data["nina"]["enabled"] = Value::Bool(true);
                }
            }
        }
        Self { path, data }
    }

    /// NINA-koppeling gebruiken (tabblad NINA, de NINA-chip, NINA als begin van Automatisch).
    /// Nieuwe installaties: uit (de eigen besturing is de standaard). Instellingen van voor
    /// deze schakelaar met een NINA-adres: aan, zodat er voor bestaande gebruikers niets
    /// verandert.
    pub fn nina_enabled(&self) -> bool {
        self.data["nina"]["enabled"].as_bool().unwrap_or(false)
    }

    pub fn set_nina_enabled(&mut self, on: bool) {
        self.section_mut("nina")["enabled"] = Value::Bool(on);
    }

    pub fn save(&self) -> std::io::Result<()> {
        let tmp = self.path.with_extension("tmp");
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&tmp, serde_json::to_string_pretty(&self.data)?)?;
        std::fs::rename(&tmp, &self.path)
    }

    pub fn section(&self, key: &str) -> &Value {
        &self.data[key]
    }

    pub fn section_mut(&mut self, key: &str) -> &mut Value {
        let obj = self
            .data
            .as_object_mut()
            .expect("instellingen zijn een object");
        obj.entry(key.to_string())
            .or_insert_with(|| Value::Object(Map::new()))
    }

    pub fn optics(&self) -> Optics {
        serde_json::from_value(self.data["optics"].clone()).unwrap_or_default()
    }

    pub fn equipment(&self) -> Equipment {
        serde_json::from_value(self.data["equipment"].clone()).unwrap_or_default()
    }

    pub fn location(&self) -> Location {
        serde_json::from_value(self.data["location"].clone())
            .unwrap_or_else(|_| serde_json::from_value(defaults()["location"].clone()).unwrap())
    }

    pub fn horizon(&self) -> Vec<[f64; 2]> {
        serde_json::from_value(self.data["horizon"].clone()).unwrap_or_default()
    }

    /// Eigen doelen (Doelen > toevoegen), naast de vaste lijst.
    pub fn own_targets(&self) -> Vec<crate::catalog::Target> {
        self.data["own_targets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| serde_json::from_value(v.clone()).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_own_targets(&mut self, list: &[crate::catalog::Target]) {
        if let Some(o) = self.data.as_object_mut() {
            o.insert("own_targets".into(), serde_json::json!(list));
        }
    }

    /// Doelen in het nachtplan, op naam.
    pub fn night_plan(&self) -> Vec<String> {
        self.data["night_plan"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn set_night_plan(&mut self, names: &[String]) {
        if let Some(o) = self.data.as_object_mut() {
            o.insert("night_plan".into(), serde_json::json!(names));
        }
    }

    pub fn file(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_targets_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(dir.path().join("s.json"));
        assert!(s.own_targets().is_empty());
        let t = crate::catalog::search("NGC 6888", 1)[0].target.clone();
        s.set_own_targets(std::slice::from_ref(&t));
        s.set_night_plan(&["M42".into(), t.name.clone()]);
        s.save().unwrap();
        let s2 = Settings::load(dir.path().join("s.json"));
        assert_eq!(s2.own_targets(), vec![t]);
        assert_eq!(s2.night_plan(), ["M42", "NGC 6888"]);
    }

    #[test]
    fn short_names() {
        let e = Equipment::default();
        assert_eq!(e.camera_short(), "6D");
        assert_eq!(e.mount_short(), "CEM25P");
        assert_eq!(short_name("ZWO ASI2600MC Pro"), "ASI2600MC Pro");
        assert_eq!(short_name("Mijn camera"), "Mijn camera");
    }

    #[test]
    fn nina_horizon_file() {
        let h = parse_nina_horizon("# balkon\n0 20\n90\t35\n180,10\n\n270 25 # muur\n").unwrap();
        assert_eq!(
            h,
            vec![[0.0, 20.0], [90.0, 35.0], [180.0, 10.0], [270.0, 25.0]]
        );
        assert!(parse_nina_horizon("hallo").is_err());
        assert!(parse_nina_horizon("").is_err());
    }

    #[test]
    fn reads_python_settings_and_keeps_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        std::fs::write(
            &p,
            r#"{"location": {"lat": 51.5}, "framing": {"M42": {"ra": 1.0}}, "nieuw": 3}"#,
        )
        .unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.location().lat, 51.5);
        assert_eq!(s.location().lon, 5.12);
        assert_eq!(s.optics().focal_length_mm, 731.0);
        assert_eq!(s.data["nieuw"], 3);
        assert_eq!(s.data["framing"]["M42"]["ra"], 1.0);
        s.save().unwrap();
        let again = Settings::load(&p);
        assert_eq!(again.data, s.data);
    }

    #[test]
    fn nina_switch_migration() {
        let dir = tempfile::tempdir().unwrap();
        // nieuw: geen bestand → uit
        let fresh = Settings::load(dir.path().join("geen.json"));
        assert!(!fresh.nina_enabled());
        // bestaande instellingen (met NINA-adres, van voor de schakelaar) → aan
        let p = dir.path().join("settings.json");
        std::fs::write(&p, r#"{"nina": {"host": "192.168.1.20", "port": 1888}}"#).unwrap();
        let mut s = Settings::load(&p);
        assert!(s.nina_enabled());
        assert_eq!(s.data["nina"]["host"], "192.168.1.20");
        // uitzetten blijft uit, ook na opnieuw laden
        s.set_nina_enabled(false);
        s.save().unwrap();
        assert!(!Settings::load(&p).nina_enabled());
        s.set_nina_enabled(true);
        s.save().unwrap();
        assert!(Settings::load(&p).nina_enabled());
        // bestand zonder NINA-deel (nooit opgeslagen met NINA) → uit
        std::fs::write(&p, r#"{"location": {"lat": 51.5}}"#).unwrap();
        assert!(!Settings::load(&p).nina_enabled());
    }

    #[test]
    fn broken_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        std::fs::write(&p, "{kapot").unwrap();
        assert_eq!(Settings::load(&p).data, defaults());
    }
}
