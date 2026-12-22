//! Instellingen voor scherpstellen en autofocus (`settings.json` → `apparatuur.scherpstellen`)
//! en de geschiedenis van autofocusruns (`<gegevensmap>/scherpstellen-historie.json`), met de
//! temperatuurhelling die daaruit geleerd wordt.
//!
//! De geschiedenis staat in een eigen bestand en niet in `settings.json`: de sequencer, de CLI
//! en de app schrijven er elk na een run een regel bij, en `settings.json` wordt door de app als
//! geheel bewaard (een regel van de sequencer zou daar overschreven worden).

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::vcurve::{FitKind, FitMethod};

/// Hoe de autofocus met speling (backlash) omgaat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BacklashMethod {
    /// Altijd van dezelfde kant aankomen: tegen de naderrichting in eerst `stappen` verder en
    /// dan terug.
    #[default]
    #[serde(rename = "overschieten")]
    Overshoot,
    /// Vaste correctie: bewegingen tegen de naderrichting in gaan `stappen` verder.
    #[serde(rename = "compensatie")]
    Compensate,
    /// Niets (focuser zonder speling of met eigen correctie).
    #[serde(rename = "geen")]
    None,
}

impl BacklashMethod {
    pub const ALL: [BacklashMethod; 3] = [
        BacklashMethod::Overshoot,
        BacklashMethod::Compensate,
        BacklashMethod::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BacklashMethod::Overshoot => nachtwacht_i18n::tr!("overschieten"),
            BacklashMethod::Compensate => nachtwacht_i18n::tr!("vaste correctie"),
            BacklashMethod::None => nachtwacht_i18n::tr!("geen"),
        }
    }
}

/// Van welke kant de eindstand benaderd wordt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Approach {
    /// Naar buiten (hogere stand): de uittrek drukt tegen de zwaartekracht in bij een
    /// telescoop die omhoog kijkt.
    #[default]
    #[serde(rename = "naar_buiten")]
    Outward,
    #[serde(rename = "naar_binnen")]
    Inward,
}

impl Approach {
    /// +1 naar buiten, −1 naar binnen.
    pub fn sign(self) -> i32 {
        match self {
            Approach::Outward => 1,
            Approach::Inward => -1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Approach::Outward => nachtwacht_i18n::tr!("naar buiten"),
            Approach::Inward => nachtwacht_i18n::tr!("naar binnen"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BacklashSettings {
    #[serde(rename = "methode")]
    pub method: BacklashMethod,
    #[serde(rename = "stappen")]
    pub steps: i32,
}

impl Default for BacklashSettings {
    fn default() -> Self {
        Self {
            method: BacklashMethod::Overshoot,
            steps: 100,
        }
    }
}

/// Temperatuurcompensatie door Nightgazer (los van de compensatie die een focuser zelf kan).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TempCompSettings {
    /// Tussen opnames bijstellen met de geleerde helling.
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Pas bijstellen als de temperatuur zoveel graden veranderd is.
    #[serde(rename = "drempel_c")]
    pub threshold_c: f64,
    /// Eigen helling (stappen per °C); leeg = geleerd uit de geschiedenis.
    #[serde(rename = "helling", skip_serializing_if = "Option::is_none")]
    pub slope: Option<f64>,
}

impl Default for TempCompSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_c: 0.5,
            slope: None,
        }
    }
}

/// Keuzes van de hulp bij handmatig scherpstellen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ManualSettings {
    #[serde(rename = "belichting_s")]
    pub exposure_s: f64,
    /// Zijde van de uitsnede rond de ster (camerapixels).
    #[serde(rename = "uitsnede_px")]
    pub crop_px: u32,
    /// Zoveel metingen in de trend.
    #[serde(rename = "trend")]
    pub trend_len: usize,
    /// Verwachte hoek tussen buitenste en middelste streep van het Bahtinov-masker.
    #[serde(rename = "bahtinov_hoek")]
    pub bahtinov_angle_deg: f64,
    /// Kalibratie: +1 als een positieve fout "naar buiten draaien" betekent, −1 omgekeerd.
    #[serde(rename = "bahtinov_richting", skip_serializing_if = "Option::is_none")]
    pub bahtinov_sign: Option<i8>,
}

impl Default for ManualSettings {
    fn default() -> Self {
        Self {
            exposure_s: 1.0,
            crop_px: 160,
            trend_len: 40,
            bahtinov_angle_deg: 20.0,
            bahtinov_sign: None,
        }
    }
}

/// Alle instellingen van `apparatuur.scherpstellen`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusSettings {
    #[serde(rename = "belichting_s")]
    pub exposure_s: f64,
    #[serde(rename = "gain", skip_serializing_if = "Option::is_none")]
    pub gain: Option<i32>,
    #[serde(rename = "binning")]
    pub bin: u8,
    /// Meetpunten in de V-curve.
    #[serde(rename = "punten")]
    pub points: u32,
    /// Vaste stap; leeg = uit de kritieke focuszone.
    #[serde(rename = "stapgrootte", skip_serializing_if = "Option::is_none")]
    pub step: Option<i32>,
    /// Stap = zoveel × de kritieke focuszone (bij automatisch).
    #[serde(rename = "cfz_factor")]
    pub step_factor: f64,
    /// Micrometer per stap; leeg = wat de focuser meldt.
    #[serde(rename = "micron_per_stap", skip_serializing_if = "Option::is_none")]
    pub microns_per_step: Option<f64>,
    #[serde(rename = "speling")]
    pub backlash: BacklashSettings,
    #[serde(rename = "naderen")]
    pub approach: Approach,
    #[serde(rename = "opnames_per_punt")]
    pub exposures_per_point: u32,
    #[serde(rename = "min_sterren")]
    pub min_stars: usize,
    #[serde(rename = "max_sterren")]
    pub max_stars: usize,
    #[serde(rename = "passing")]
    pub fit: FitMethod,
    #[serde(rename = "min_r2")]
    pub min_r2: f64,
    #[serde(rename = "max_duur_s")]
    pub timeout_s: f64,
    /// Alleen het middelste deel van het beeld meten (procent van breedte en hoogte).
    #[serde(rename = "deelbeeld_pct")]
    pub region_pct: u32,
    /// Steeds dezelfde sterren meten (anders de mediaan over alle sterren per opname).
    #[serde(rename = "zelfde_sterren")]
    pub same_stars: bool,
    /// Eerst grof zoeken als er bij het begin geen of alleen donutsterren zijn.
    #[serde(rename = "grof_zoeken")]
    pub coarse: bool,
    #[serde(rename = "max_grove_stappen")]
    pub max_coarse_steps: u32,
    /// Aan het eind een controleopname; slechter dan bij het begin → terug.
    #[serde(rename = "controle")]
    pub validate: bool,
    #[serde(rename = "max_slechter_pct")]
    pub worse_tolerance_pct: f64,
    #[serde(rename = "golflengte_nm")]
    pub wavelength_nm: f64,
    /// Filter waarvoor de focusstand in de geschiedenis staat (de verschillen per filter van
    /// het filterwiel worden ervan afgetrokken); leeg = het eerste filter.
    #[serde(rename = "referentiefilter", skip_serializing_if = "Option::is_none")]
    pub reference_filter: Option<String>,
    #[serde(rename = "temperatuurcompensatie")]
    pub temp_comp: TempCompSettings,
    #[serde(rename = "handmatig")]
    pub manual: ManualSettings,
}

impl Default for FocusSettings {
    fn default() -> Self {
        Self {
            exposure_s: 3.0,
            gain: None,
            bin: 1,
            points: 9,
            step: None,
            step_factor: 1.0,
            microns_per_step: None,
            backlash: BacklashSettings::default(),
            approach: Approach::Outward,
            exposures_per_point: 1,
            min_stars: 5,
            max_stars: 30,
            fit: FitMethod::Auto,
            min_r2: 0.8,
            timeout_s: 900.0,
            region_pct: 60,
            same_stars: true,
            coarse: true,
            max_coarse_steps: 12,
            validate: true,
            worse_tolerance_pct: 10.0,
            wavelength_nm: 550.0,
            reference_filter: None,
            temp_comp: TempCompSettings::default(),
            manual: ManualSettings::default(),
        }
    }
}

impl FocusSettings {
    /// Uit `apparatuur.scherpstellen` (ontbrekend of onleesbaar: standaard).
    pub fn from_json(v: &serde_json::Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    /// Uit de instellingen van de gebruiker.
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        Self::from_json(&s.data["apparatuur"]["scherpstellen"])
    }
}

/// Kritieke focuszone in micrometer: 4,88 · λ · N² (λ in µm, N = f/D).
pub fn critical_focus_zone_um(wavelength_nm: f64, focal_mm: f64, aperture_mm: f64) -> f64 {
    let n = focal_mm / aperture_mm.max(1e-6);
    4.88 * (wavelength_nm / 1000.0) * n * n
}

/// Stapgrootte voor de V-curve in focuserstappen: de vaste stap uit de instellingen, anders
/// `factor` × de grootste van de kritieke focuszone en de onscherpte die een vlek van twee
/// pixels geeft (2 · N · pixel; anders is de V bij grote pixels te vlak om te meten).
pub fn auto_step(
    s: &FocusSettings,
    focal_mm: f64,
    aperture_mm: f64,
    pixel_um: f64,
    microns_per_step: f64,
) -> i32 {
    if let Some(st) = s.step.filter(|v| *v > 0) {
        return st;
    }
    let n = focal_mm / aperture_mm.max(1e-6);
    let cfz = critical_focus_zone_um(s.wavelength_nm, focal_mm, aperture_mm);
    let blur = 2.0 * n * pixel_um.max(0.0) * s.bin.max(1) as f64;
    let um = cfz.max(blur) * s.step_factor.max(0.1);
    (um / microns_per_step.max(1e-6)).round().max(1.0) as i32
}

/// Eén autofocusrun in de geschiedenis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    #[serde(rename = "tijd")]
    pub time: DateTime<Utc>,
    #[serde(rename = "temperatuur_c", skip_serializing_if = "Option::is_none")]
    pub temperature_c: Option<f64>,
    /// Gevonden stand.
    #[serde(rename = "positie")]
    pub position: i32,
    /// Stand voor het referentiefilter (gevonden stand − verschil van het gebruikte filter).
    #[serde(rename = "referentie_positie")]
    pub reference_position: i32,
    #[serde(rename = "hfr", skip_serializing_if = "Option::is_none")]
    pub hfr: Option<f64>,
    #[serde(rename = "hfr_voor", skip_serializing_if = "Option::is_none")]
    pub hfr_before: Option<f64>,
    #[serde(rename = "r2", skip_serializing_if = "Option::is_none")]
    pub r2: Option<f64>,
    #[serde(rename = "filter", skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(rename = "passing", skip_serializing_if = "Option::is_none")]
    pub fit: Option<FitKind>,
    #[serde(rename = "gelukt")]
    pub success: bool,
    /// Wie de run startte: `app`, `sequentie`, `cli`.
    #[serde(rename = "bron", default)]
    pub source: String,
}

/// De geschiedenis (nieuwste achteraan).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FocusHistory {
    #[serde(rename = "runs")]
    pub runs: Vec<HistoryEntry>,
}

/// Zoveel runs blijven bewaard.
pub const HISTORY_MAX: usize = 300;

impl FocusHistory {
    /// Standaardbestand in de gegevensmap.
    pub fn default_path() -> PathBuf {
        nachtwacht_core::settings::user_dir().join("scherpstellen-historie.json")
    }

    /// Lees; ontbrekend of onleesbaar = leeg.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Bewaar atomisch (tijdelijk bestand, dan hernoemen).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap_or_default())?;
        std::fs::rename(&tmp, path)
    }

    /// Voeg een run toe aan het bestand (lezen, toevoegen, bewaren).
    pub fn append(path: &Path, e: HistoryEntry) -> std::io::Result<FocusHistory> {
        let mut h = Self::load(path);
        h.runs.push(e);
        if h.runs.len() > HISTORY_MAX {
            let cut = h.runs.len() - HISTORY_MAX;
            h.runs.drain(..cut);
        }
        h.save(path)?;
        Ok(h)
    }

    /// De temperatuurhelling uit de geslaagde runs (zie [`learn_slope`]).
    pub fn slope(&self) -> Option<TempSlope> {
        learn_slope(&self.runs)
    }
}

/// Geleerde helling: stand (referentiefilter) = `intercept` + `steps_per_c` · T.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempSlope {
    pub steps_per_c: f64,
    pub intercept: f64,
    pub n: usize,
    /// Temperatuurbereik van de gebruikte runs (°C).
    pub span_c: f64,
    /// Spreiding van de standen rond de lijn (1,4826 × MAD, stappen).
    pub scatter: f64,
}

impl TempSlope {
    /// Verwachte verschuiving (stappen) van `from_c` naar `to_c`.
    pub fn shift(&self, from_c: f64, to_c: f64) -> f64 {
        self.steps_per_c * (to_c - from_c)
    }
}

/// Theil-Sen-helling (mediaan van alle paarhellingen met minstens 0,5 °C verschil) over de
/// laatste 40 geslaagde runs met een temperatuur. Minstens drie runs en 1,5 °C bereik, anders
/// `None`: met minder is een helling vooral ruis.
pub fn learn_slope(runs: &[HistoryEntry]) -> Option<TempSlope> {
    let pts: Vec<(f64, f64)> = runs
        .iter()
        .rev()
        .filter(|r| r.success)
        .filter_map(|r| r.temperature_c.map(|t| (t, r.reference_position as f64)))
        .take(40)
        .collect();
    if pts.len() < 3 {
        return None;
    }
    let tmin = pts.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let tmax = pts.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    if tmax - tmin < 1.5 {
        return None;
    }
    let mut slopes = Vec::new();
    for i in 0..pts.len() {
        for j in i + 1..pts.len() {
            let dt = pts[j].0 - pts[i].0;
            if dt.abs() >= 0.5 {
                slopes.push((pts[j].1 - pts[i].1) / dt);
            }
        }
    }
    if slopes.is_empty() {
        return None;
    }
    let m = super::metrics::median(&slopes);
    let ints: Vec<f64> = pts.iter().map(|(t, p)| p - m * t).collect();
    let b = super::metrics::median(&ints);
    let res: Vec<f64> = pts.iter().map(|(t, p)| (p - (b + m * t)).abs()).collect();
    Some(TempSlope {
        steps_per_c: m,
        intercept: b,
        n: pts.len(),
        span_c: tmax - tmin,
        scatter: 1.4826 * super::metrics::median(&res),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_defaults() {
        let mut s = FocusSettings {
            step: Some(120),
            backlash: BacklashSettings {
                method: BacklashMethod::Compensate,
                steps: 75,
            },
            fit: FitMethod::Trend,
            approach: Approach::Inward,
            ..FocusSettings::default()
        };
        s.temp_comp.enabled = true;
        s.temp_comp.slope = Some(-7.5);
        s.manual.bahtinov_sign = Some(-1);
        let j = s.to_json();
        assert_eq!(j["speling"]["methode"], "compensatie");
        assert_eq!(j["naderen"], "naar_binnen");
        assert_eq!(j["passing"], "trendlijnen");
        assert_eq!(FocusSettings::from_json(&j), s);
        // onbekend of leeg: standaard, losse velden aangevuld
        assert_eq!(
            FocusSettings::from_json(&serde_json::json!(null)),
            FocusSettings::default()
        );
        let part = FocusSettings::from_json(&serde_json::json!({"punten": 7}));
        assert_eq!(part.points, 7);
        assert_eq!(part.exposure_s, FocusSettings::default().exposure_s);
    }

    #[test]
    fn critical_focus_zone_and_step() {
        // f/4,8: 4,88 · 0,55 · 4,81² ≈ 62 µm
        let cfz = critical_focus_zone_um(550.0, 731.0, 152.0);
        assert!((cfz - 62.1).abs() < 0.3, "{cfz}");
        let s = FocusSettings::default();
        assert_eq!(auto_step(&s, 731.0, 152.0, 6.54, 1.0), 63);
        // grote pixels: de V moet meetbaar blijven
        assert!(auto_step(&s, 731.0, 152.0, 78.0, 1.0) > 700);
        let fixed = FocusSettings {
            step: Some(40),
            ..FocusSettings::default()
        };
        assert_eq!(auto_step(&fixed, 731.0, 152.0, 6.54, 1.0), 40);
    }

    fn entry(t: f64, pos: i32, ok: bool) -> HistoryEntry {
        HistoryEntry {
            time: nachtwacht_core::clock::now(),
            temperature_c: Some(t),
            position: pos,
            reference_position: pos,
            hfr: Some(2.0),
            hfr_before: None,
            r2: Some(0.98),
            filter: None,
            fit: Some(FitKind::Hyperbola),
            success: ok,
            source: "test".into(),
        }
    }

    #[test]
    fn slope_is_learned_from_successful_runs() {
        let runs = vec![
            entry(12.0, 25_016, true),
            entry(10.0, 25_000, true),
            entry(8.0, 24_985, true),
            entry(6.0, 24_968, true),
            entry(4.0, 24_951, true),
            entry(9.0, 30_000, false), // mislukt: telt niet
            entry(7.0, 25_300, true),  // uitschieter: Theil-Sen trekt zich er weinig van aan
        ];
        let s = learn_slope(&runs).unwrap();
        assert!((s.steps_per_c - 8.0).abs() < 0.8, "{s:?}");
        assert_eq!(s.n, 6);
        assert!((s.shift(10.0, 7.0) + 3.0 * s.steps_per_c).abs() < 1e-9);
        // te weinig bereik of runs
        assert!(learn_slope(&runs[..2]).is_none());
        assert!(learn_slope(&[
            entry(10.0, 1, true),
            entry(10.5, 2, true),
            entry(11.0, 3, true)
        ])
        .is_none());
    }

    #[test]
    fn history_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.json");
        assert!(FocusHistory::load(&p).runs.is_empty());
        FocusHistory::append(&p, entry(10.0, 100, true)).unwrap();
        let h = FocusHistory::append(&p, entry(8.0, 90, true)).unwrap();
        assert_eq!(h.runs.len(), 2);
        let back = FocusHistory::load(&p);
        assert_eq!(back, h);
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("referentie_positie"));
    }
}
