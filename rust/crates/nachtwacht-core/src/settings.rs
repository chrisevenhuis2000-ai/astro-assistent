//! Instellingen en vaste mappen. Zelfde map en zelfde `settings.json` als de Python-app,
//! zodat je instellingen blijven staan als je overstapt.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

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
        "nina": {"host": "localhost", "port": 1888},
        "pipeline": {"folder": "", "python": "", "work_dir": ""},
        "update": {"repo": "chrisevenhuis2000-ai/astro-assistent", "check_on_start": true},
        "sky": {"survey": "dss"},
        "framing": {},
        "polar": {"inverted_view": true},
        "checklist": {}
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
        Self::load(data_dir().join("settings.json"))
    }

    pub fn load(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let mut data = defaults();
        if let Ok(text) = std::fs::read_to_string(&path) {
            if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&text) {
                merge(&mut data, v);
            }
        }
        Self { path, data }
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

    pub fn location(&self) -> Location {
        serde_json::from_value(self.data["location"].clone())
            .unwrap_or_else(|_| serde_json::from_value(defaults()["location"].clone()).unwrap())
    }

    pub fn horizon(&self) -> Vec<[f64; 2]> {
        serde_json::from_value(self.data["horizon"].clone()).unwrap_or_default()
    }

    pub fn file(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn broken_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        std::fs::write(&p, "{kapot").unwrap();
        assert_eq!(Settings::load(&p).data, defaults());
    }
}
