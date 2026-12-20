//! Geschiedenis van de pooluitlijning: datum, fout voor en na het bijstellen. Een eigen
//! bestand in de gegevensmap (`pooluitlijning-historie.json`), zoals de geschiedenis van het
//! scherpstellen: de app bewaart `settings.json` als geheel.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Eén meting (met of zonder bijstellen) of controle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PolarHistoryEntry {
    #[serde(rename = "tijd")]
    pub time: DateTime<Utc>,
    #[serde(rename = "breedte")]
    pub lat_deg: f64,
    /// `meting` of `controle`.
    #[serde(rename = "soort")]
    pub purpose: String,
    #[serde(rename = "voor_hoogte")]
    pub before_alt_arcmin: f64,
    /// Links-rechts gezien van achter de montering (positief = te ver naar rechts).
    #[serde(rename = "voor_rechts")]
    pub before_right_arcmin: f64,
    #[serde(rename = "voor_totaal")]
    pub before_total_arcmin: f64,
    #[serde(rename = "na_hoogte", default, skip_serializing_if = "Option::is_none")]
    pub after_alt_arcmin: Option<f64>,
    #[serde(rename = "na_rechts", default, skip_serializing_if = "Option::is_none")]
    pub after_right_arcmin: Option<f64>,
    #[serde(rename = "na_totaal", default, skip_serializing_if = "Option::is_none")]
    pub after_total_arcmin: Option<f64>,
    #[serde(rename = "onzekerheid")]
    pub uncertainty_arcmin: f64,
    #[serde(rename = "stap")]
    pub step_deg: f64,
    #[serde(rename = "refractie")]
    pub refraction: bool,
    #[serde(rename = "punten")]
    pub frames: u32,
}

/// Alle bewaarde metingen.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PolarHistory {
    #[serde(rename = "metingen")]
    pub runs: Vec<PolarHistoryEntry>,
}

/// Zoveel metingen blijven bewaard.
pub const HISTORY_MAX: usize = 200;

impl PolarHistory {
    pub fn default_path() -> PathBuf {
        nachtwacht_core::settings::data_dir().join("pooluitlijning-historie.json")
    }

    /// Lees; ontbrekend of onleesbaar = leeg.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Bewaar atomisch.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(&tmp, path)
    }

    /// Voeg een meting toe aan het bestand.
    pub fn append(path: &Path, e: PolarHistoryEntry) -> std::io::Result<PolarHistory> {
        let mut h = Self::load(path);
        h.runs.push(e);
        if h.runs.len() > HISTORY_MAX {
            let cut = h.runs.len() - HISTORY_MAX;
            h.runs.drain(..cut);
        }
        h.save(path)?;
        Ok(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn entry(i: u32) -> PolarHistoryEntry {
        PolarHistoryEntry {
            time: Utc.with_ymd_and_hms(2026, 10, 3, 21, 0, 0).unwrap()
                + chrono::Duration::seconds(i as i64),
            lat_deg: 52.37,
            purpose: "meting".into(),
            before_alt_arcmin: 12.5,
            before_right_arcmin: -3.0,
            before_total_arcmin: 12.9,
            after_alt_arcmin: i.is_multiple_of(2).then_some(0.4),
            after_right_arcmin: i.is_multiple_of(2).then_some(0.1),
            after_total_arcmin: i.is_multiple_of(2).then_some(0.41),
            uncertainty_arcmin: 0.2,
            step_deg: 15.0,
            refraction: true,
            frames: 3,
        }
    }

    #[test]
    fn round_trip_and_cap() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.json");
        assert!(PolarHistory::load(&path).runs.is_empty());
        let mut last = PolarHistory::default();
        for i in 0..(HISTORY_MAX as u32 + 5) {
            last = PolarHistory::append(&path, entry(i)).unwrap();
        }
        assert_eq!(last.runs.len(), HISTORY_MAX);
        let back = PolarHistory::load(&path);
        assert_eq!(back, last);
        assert_eq!(back.runs[0], entry(5));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"voor_totaal\"") && text.contains("\"metingen\""));
        // zonder bijstellen geen na_-velden
        assert!(serde_json::to_string(&entry(1))
            .unwrap()
            .find("na_")
            .is_none());
    }
}
