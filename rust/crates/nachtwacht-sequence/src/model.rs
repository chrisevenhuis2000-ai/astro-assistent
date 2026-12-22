//! Het nachtplan: wat de sequencer vannacht doet, als JSON in een `.ngseq`-bestand.
//!
//! Een [`NightPlan`] heeft startvoorwaarden ([`StartConditions`]), een lijst doelblokken
//! ([`TargetBlock`]) en wat er aan het eind gebeurt ([`EndActions`]), plus algemene opties
//! ([`PlanOptions`]: meridian flip, veiligheid, foutbeleid). De sleutels in het bestand zijn
//! Nederlands, zoals in `settings.json`; de indeling staat in `docs/nightgazer/sequencer.md`.
//!
//! Elk veld heeft een standaard (`#[serde(default)]`), zodat een plan met alleen een doel en
//! een opnameset al geldig is. Het veld `versie` zegt welke indeling het bestand heeft; oudere
//! bestanden gaan bij het lezen door [`migrate`].

use std::path::{Path, PathBuf};

pub use nachtwacht_devices::capture::SaveFormat;
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Huidige versie van de indeling.
pub const PLAN_VERSION: u32 = 1;
/// Extensie van een nachtplan.
pub const PLAN_EXTENSION: &str = "ngseq";

// ───────────────────────────── Tijd ─────────────────────────────

/// Waar een tijdstip aan vastzit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeRef {
    /// Een kloktijd (`klok`, "HH:MM", plaatselijke tijd).
    #[serde(rename = "klok")]
    Clock,
    #[serde(rename = "zonsondergang")]
    Sunset,
    /// Zon 6° onder de horizon, avond.
    #[serde(rename = "burgerlijke_schemering")]
    CivilDusk,
    /// Zon 12° onder de horizon, avond.
    #[serde(rename = "nautische_schemering")]
    NauticalDusk,
    /// Zon 18° onder de horizon, avond: het begin van echt donker.
    #[serde(rename = "astronomische_schemering")]
    AstronomicalDusk,
    /// Zon 18° onder de horizon, ochtend: het einde van echt donker.
    #[serde(rename = "astronomische_dageraad")]
    AstronomicalDawn,
    #[serde(rename = "nautische_dageraad")]
    NauticalDawn,
    #[serde(rename = "burgerlijke_dageraad")]
    CivilDawn,
    #[serde(rename = "zonsopkomst")]
    Sunrise,
}

impl TimeRef {
    pub const ALL: [TimeRef; 9] = [
        TimeRef::Clock,
        TimeRef::Sunset,
        TimeRef::CivilDusk,
        TimeRef::NauticalDusk,
        TimeRef::AstronomicalDusk,
        TimeRef::AstronomicalDawn,
        TimeRef::NauticalDawn,
        TimeRef::CivilDawn,
        TimeRef::Sunrise,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TimeRef::Clock => tr!("kloktijd"),
            TimeRef::Sunset => tr!("zonsondergang"),
            TimeRef::CivilDusk => tr!("burgerlijke schemering"),
            TimeRef::NauticalDusk => tr!("nautische schemering"),
            TimeRef::AstronomicalDusk => tr!("astronomische schemering"),
            TimeRef::AstronomicalDawn => tr!("astronomische dageraad"),
            TimeRef::NauticalDawn => tr!("nautische dageraad"),
            TimeRef::CivilDawn => tr!("burgerlijke dageraad"),
            TimeRef::Sunrise => tr!("zonsopkomst"),
        }
    }
}

/// Een tijdstip in de nacht: een kloktijd of een moment van de zon, plus minuten verschuiving
/// (negatief = eerder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TimePoint {
    #[serde(rename = "ten_opzichte_van")]
    pub reference: TimeRef,
    /// Bij [`TimeRef::Clock`]: "HH:MM" plaatselijke tijd. Tijden voor 12:00 horen bij de
    /// ochtend na de avond van de nacht.
    #[serde(rename = "klok", skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    #[serde(rename = "minuten")]
    pub offset_min: f64,
}

impl Default for TimePoint {
    fn default() -> Self {
        TimePoint::at(TimeRef::AstronomicalDusk)
    }
}

impl TimePoint {
    pub fn at(reference: TimeRef) -> Self {
        Self {
            reference,
            clock: None,
            offset_min: 0.0,
        }
    }

    /// Kloktijd "HH:MM".
    pub fn clock(hm: &str) -> Self {
        Self {
            reference: TimeRef::Clock,
            clock: Some(hm.trim().to_string()),
            offset_min: 0.0,
        }
    }

    pub fn offset(mut self, minutes: f64) -> Self {
        self.offset_min = minutes;
        self
    }

    /// Leesbaar: "astronomische schemering + 30 min", "23:30".
    pub fn describe(&self) -> String {
        let base = match (self.reference, &self.clock) {
            (TimeRef::Clock, Some(c)) => c.clone(),
            (r, _) => r.label().to_string(),
        };
        if self.offset_min.abs() < 0.5 {
            base
        } else {
            format!("{base} {:+.0} min", self.offset_min)
        }
    }
}

// ───────────────────────────── Voorwaarden ─────────────────────────────

/// Een regel voor de maan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "regel")]
pub enum MoonRule {
    /// De maan staat onder de horizon.
    #[serde(rename = "onder")]
    Down,
    /// De maan staat boven de horizon (bijvoorbeeld voor maanfoto's of smalband).
    #[serde(rename = "op")]
    Up,
    /// Minstens zoveel graden van de maan (alleen als de maan op is).
    #[serde(rename = "afstand")]
    MinSeparation {
        #[serde(rename = "min_graden")]
        min_deg: f64,
    },
}

/// Uurhoek-venster: "uren van de meridiaan". Negatief = oost (voor de meridiaan).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HourAngleWindow {
    #[serde(rename = "van_uur")]
    pub from_h: f64,
    #[serde(rename = "tot_uur")]
    pub to_h: f64,
}

/// Voorwaarden van een blok. Alles is optioneel; wat niet is ingevuld, telt niet mee.
///
/// Als *startvoorwaarde* moet alles waar zijn voor het blok begint (anders wacht de
/// sequencer, of slaat het blok over als het vannacht niet meer kan). Als *stopvoorwaarde*
/// stopt het blok zodra één ervan niet meer geldt of een teller vol is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conditions {
    /// Niet voor dit tijdstip.
    #[serde(rename = "vanaf", skip_serializing_if = "Option::is_none")]
    pub after: Option<TimePoint>,
    /// Niet na dit tijdstip.
    #[serde(rename = "tot", skip_serializing_if = "Option::is_none")]
    pub until: Option<TimePoint>,
    /// Het doel staat minstens zo hoog (graden). De veiligheidsgrens van de montering geldt
    /// altijd daarbovenop.
    #[serde(rename = "min_hoogte", skip_serializing_if = "Option::is_none")]
    pub min_altitude_deg: Option<f64>,
    /// Het doel staat boven de balkonhorizon uit de instellingen.
    #[serde(rename = "boven_horizon")]
    pub above_horizon: bool,
    #[serde(rename = "uurhoek", skip_serializing_if = "Option::is_none")]
    pub hour_angle: Option<HourAngleWindow>,
    #[serde(rename = "maan", skip_serializing_if = "Option::is_none")]
    pub moon: Option<MoonRule>,
    /// Hoogstens zoveel rondes door de opnamesets.
    #[serde(rename = "max_rondes", skip_serializing_if = "Option::is_none")]
    pub max_loops: Option<u32>,
    /// Stoppen na zoveel minuten belichting (lights) in dit blok.
    #[serde(rename = "max_integratie_min", skip_serializing_if = "Option::is_none")]
    pub max_integration_min: Option<f64>,
    /// Stoppen zodra dit doel over alle nachten samen zoveel uur belichting heeft: de lights
    /// van eerdere nachten in de uitvoermap (hetzelfde `OBJECT`) tellen mee. Is het totaal al
    /// gehaald, dan wordt het blok overgeslagen.
    #[serde(rename = "project_uren", skip_serializing_if = "Option::is_none")]
    pub project_hours: Option<f64>,
    /// Stoppen zodra het volgende blok kan beginnen.
    #[serde(rename = "tot_volgend_doel")]
    pub until_next_target: bool,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            after: None,
            until: None,
            min_altitude_deg: None,
            above_horizon: true,
            hour_angle: None,
            moon: None,
            max_loops: None,
            max_integration_min: None,
            project_hours: None,
            until_next_target: false,
        }
    }
}

/// Wanneer de nacht begint en eindigt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartConditions {
    /// Niet beginnen voor dit moment (standaard: astronomische schemering).
    #[serde(rename = "niet_voor", skip_serializing_if = "Option::is_none")]
    pub not_before: Option<TimePoint>,
    /// De nacht eindigt op dit moment (standaard: astronomische dageraad). Daarna geen
    /// nieuwe lights meer; de eindacties volgen.
    #[serde(rename = "einde_nacht", skip_serializing_if = "Option::is_none")]
    pub night_end: Option<TimePoint>,
    /// Zo lang (minuten) mag de sequencer wachten op het begin; daarna weigert hij te starten.
    #[serde(rename = "max_wachten_min")]
    pub max_wait_min: f64,
}

impl Default for StartConditions {
    fn default() -> Self {
        Self {
            not_before: Some(TimePoint::at(TimeRef::AstronomicalDusk)),
            night_end: Some(TimePoint::at(TimeRef::AstronomicalDawn)),
            max_wait_min: 12.0 * 60.0,
        }
    }
}

// ───────────────────────────── Opnames ─────────────────────────────

/// Soort opname.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FrameKind {
    #[serde(rename = "light")]
    Light,
    #[serde(rename = "dark")]
    Dark,
    #[serde(rename = "bias")]
    Bias,
    #[serde(rename = "flat")]
    Flat,
}

impl FrameKind {
    pub const ALL: [FrameKind; 4] = [
        FrameKind::Light,
        FrameKind::Dark,
        FrameKind::Bias,
        FrameKind::Flat,
    ];

    /// Mapnaam en IMAGETYP: `LIGHT`, `DARK`, `BIAS`, `FLAT`.
    pub fn key(self) -> &'static str {
        match self {
            FrameKind::Light => "LIGHT",
            FrameKind::Dark => "DARK",
            FrameKind::Bias => "BIAS",
            FrameKind::Flat => "FLAT",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FrameKind::Light => tr!("light"),
            FrameKind::Dark => tr!("dark"),
            FrameKind::Bias => tr!("bias"),
            FrameKind::Flat => tr!("flat"),
        }
    }

    /// Sluiter open (light en flat) of dicht (dark en bias).
    pub fn light_path(self) -> bool {
        matches!(self, FrameKind::Light | FrameKind::Flat)
    }
}

mod save_format {
    use super::SaveFormat;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(f: &SaveFormat, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(f.key())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SaveFormat, D::Error> {
        let s = String::deserialize(d)?;
        SaveFormat::from_key(&s)
            .ok_or_else(|| serde::de::Error::custom(format!("onbekend formaat {s}")))
    }
}

/// Eén reeks gelijke opnames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSet {
    #[serde(rename = "soort")]
    pub kind: FrameKind,
    #[serde(rename = "belichting_s")]
    pub exposure_s: f64,
    /// ISO (DSLR); wordt de index in de ISO-lijst van de camera. Gaat voor `gain`.
    #[serde(rename = "iso", skip_serializing_if = "Option::is_none")]
    pub iso: Option<u32>,
    /// Versterking zoals de camera hem kent (astrocamera).
    #[serde(rename = "gain", skip_serializing_if = "Option::is_none")]
    pub gain: Option<i32>,
    #[serde(rename = "offset", skip_serializing_if = "Option::is_none")]
    pub offset: Option<i32>,
    #[serde(rename = "aantal")]
    pub count: u32,
    #[serde(rename = "binning")]
    pub bin: u8,
    /// Filternaam: met een filterwiel draait de sequencer dit filter voor de camera; de naam
    /// gaat altijd de header in (`FILTER`).
    #[serde(rename = "filter", skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// `fits`, `cr2` of `beide`. Standaard FITS: alleen daarin staat het doel (OBJECT), en de
    /// automatische verwerking stapelt per doel.
    #[serde(rename = "opslaan", with = "save_format")]
    pub save: SaveFormat,
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Flats: de belichting zelf zoeken (flats-assistent, histogram op ≈ 45 %) na het
    /// bevestigen van het paneel. Uit = de vaste `belichting_s`, zoals vroeger.
    #[serde(rename = "automatisch", skip_serializing_if = "std::ops::Not::not")]
    pub auto_exposure: bool,
}

impl Default for CaptureSet {
    fn default() -> Self {
        Self {
            kind: FrameKind::Light,
            exposure_s: 120.0,
            iso: Some(800),
            gain: None,
            offset: None,
            count: 20,
            bin: 1,
            filter: None,
            save: SaveFormat::Fits,
            enabled: true,
            auto_exposure: false,
        }
    }
}

impl CaptureSet {
    pub fn lights(exposure_s: f64, count: u32) -> Self {
        Self {
            exposure_s,
            count,
            ..Self::default()
        }
    }

    pub fn darks(exposure_s: f64, count: u32) -> Self {
        Self {
            kind: FrameKind::Dark,
            exposure_s,
            count,
            ..Self::default()
        }
    }

    pub fn iso(mut self, iso: u32) -> Self {
        self.iso = Some(iso);
        self.gain = None;
        self
    }

    pub fn save(mut self, f: SaveFormat) -> Self {
        self.save = f;
        self
    }

    /// Flats met een zelf gezochte belichting.
    pub fn auto_flat(&self) -> bool {
        self.kind == FrameKind::Flat && self.auto_exposure
    }

    /// Kort label, ook de mapnaam: `LIGHT_300s_ISO800`, `DARK_300s_ISO800_Ha`,
    /// `FLAT_auto_ISO800` (flats met een gezochte belichting).
    pub fn label(&self) -> String {
        let exp = if (self.exposure_s - self.exposure_s.round()).abs() < 1e-9 {
            format!("{:.0}", self.exposure_s)
        } else {
            format!("{}", self.exposure_s)
        };
        let mut s = if self.auto_flat() {
            format!("{}_auto", self.kind.key())
        } else {
            format!("{}_{exp}s", self.kind.key())
        };
        if let Some(i) = self.iso {
            s.push_str(&format!("_ISO{i}"));
        } else if let Some(g) = self.gain {
            s.push_str(&format!("_gain{g}"));
        }
        if self.bin > 1 {
            s.push_str(&format!("_bin{}", self.bin));
        }
        if let Some(f) = self.filter.as_deref().filter(|f| !f.trim().is_empty()) {
            s.push('_');
            s.push_str(&safe_name(f));
        }
        s
    }
}

// ───────────────────────────── Doelen ─────────────────────────────

/// Eén paneel van een mozaïek.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    #[serde(rename = "naam")]
    pub name: String,
    /// J2000, uren.
    #[serde(rename = "ra_uur")]
    pub ra_h: f64,
    /// J2000, graden.
    #[serde(rename = "dec_graden")]
    pub dec_deg: f64,
}

/// Het doel van een blok.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Target {
    #[serde(rename = "naam")]
    pub name: String,
    /// Midden, J2000, uren.
    #[serde(rename = "ra_uur")]
    pub ra_h: f64,
    /// Midden, J2000, graden.
    #[serde(rename = "dec_graden")]
    pub dec_deg: f64,
    /// Naam van een bewaarde kadrering (`kadreringen` in de instellingen), ter informatie.
    #[serde(rename = "kadrering", skip_serializing_if = "Option::is_none")]
    pub framing: Option<String>,
    /// Gewenste camerahoek (positiehoek van "boven", graden). Zonder rotator: na het centreren
    /// meldt de sequencer hoe ver de camera ernaast staat.
    #[serde(rename = "camerahoek", skip_serializing_if = "Option::is_none")]
    pub camera_angle_deg: Option<f64>,
    /// Panelen van een mozaïek; leeg = één veld op het midden.
    #[serde(rename = "panelen", skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<Panel>,
}

impl Default for Target {
    fn default() -> Self {
        Self {
            name: String::new(),
            ra_h: 0.0,
            dec_deg: 0.0,
            framing: None,
            camera_angle_deg: None,
            panels: Vec::new(),
        }
    }
}

impl Target {
    pub fn new(name: &str, ra_h: f64, dec_deg: f64) -> Self {
        Self {
            name: name.to_string(),
            ra_h,
            dec_deg,
            ..Self::default()
        }
    }

    /// De velden die opgenomen worden: de panelen, of het midden.
    pub fn fields(&self) -> Vec<Panel> {
        if self.panels.is_empty() {
            vec![Panel {
                name: String::new(),
                ra_h: self.ra_h,
                dec_deg: self.dec_deg,
            }]
        } else {
            self.panels.clone()
        }
    }
}

/// Elke zoveel opnames een plate solve; centreer opnieuw als het doel verder dan
/// `max_arcsec` verschoven is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DriftCheck {
    #[serde(rename = "elke_opnames")]
    pub every_frames: u32,
    #[serde(rename = "max_boogsec")]
    pub max_arcsec: f64,
}

/// Volgorde van de sets binnen een ronde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SetOrder {
    /// Eerst alle opnames van set 1, dan set 2 …
    #[default]
    #[serde(rename = "na_elkaar")]
    Sequential,
    /// Om de beurt één opname van elke set (handig bij filters of HDR).
    #[serde(rename = "om_de_beurt")]
    Rotate,
}

/// Opties per doel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetOptions {
    /// Naar het doel richten bij het begin.
    #[serde(rename = "richten")]
    pub slew: bool,
    /// Met plate solving centreren na het richten.
    #[serde(rename = "centreren")]
    pub centre: bool,
    /// Geleiden met PHD2.
    #[serde(rename = "geleiden")]
    pub guide: bool,
    /// Ditheren na elke zoveelste light; `None` = zoals bij Apparatuur › Geleiden ingesteld
    /// (`dither_elke`); 0 = nooit.
    #[serde(rename = "dither_elke", skip_serializing_if = "Option::is_none")]
    pub dither_every: Option<u32>,
    /// Opnieuw centreren na de meridian flip.
    #[serde(rename = "centreren_na_flip")]
    pub recentre_after_flip: bool,
    #[serde(rename = "drift", skip_serializing_if = "Option::is_none")]
    pub drift: Option<DriftCheck>,
    /// Een opname waarin het geleiden wegviel, een dither nog niet tot rust was of de RMS
    /// boven `max_rms_boogsec` lag, opnieuw maken. De mislukte gaat naar de submap
    /// `.afgekeurd` (de stapelaar slaat mappen met een punt over) en staat in het logboek.
    #[serde(rename = "slechte_opnames_overdoen")]
    pub retake_bad_frames: bool,
    /// Hoogstens zoveel keer per blok opnieuw.
    #[serde(rename = "max_overdoen")]
    pub max_retakes: u32,
    #[serde(rename = "volgorde")]
    pub order: SetOrder,
    /// De sets blijven herhalen tot een stopvoorwaarde geldt (anders één ronde of
    /// `max_rondes`).
    #[serde(rename = "herhalen")]
    pub repeat: bool,
}

impl Default for TargetOptions {
    fn default() -> Self {
        Self {
            slew: true,
            centre: true,
            guide: true,
            dither_every: None,
            recentre_after_flip: true,
            drift: None,
            retake_bad_frames: true,
            max_retakes: 5,
            order: SetOrder::Sequential,
            repeat: false,
        }
    }
}

/// Eén doel met zijn opnames en voorwaarden.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetBlock {
    #[serde(rename = "doel")]
    pub target: Target,
    #[serde(rename = "start")]
    pub start: Conditions,
    #[serde(rename = "stop")]
    pub stop: Conditions,
    #[serde(rename = "sets")]
    pub sets: Vec<CaptureSet>,
    #[serde(rename = "opties")]
    pub options: TargetOptions,
    #[serde(rename = "aan")]
    pub enabled: bool,
}

impl Default for TargetBlock {
    fn default() -> Self {
        Self {
            target: Target::default(),
            start: Conditions::default(),
            stop: Conditions::default(),
            sets: Vec::new(),
            options: TargetOptions::default(),
            enabled: true,
        }
    }
}

impl TargetBlock {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            ..Self::default()
        }
    }

    pub fn set(mut self, s: CaptureSet) -> Self {
        self.sets.push(s);
        self
    }

    pub fn options(mut self, o: TargetOptions) -> Self {
        self.options = o;
        self
    }

    pub fn start(mut self, c: Conditions) -> Self {
        self.start = c;
        self
    }

    pub fn stop(mut self, c: Conditions) -> Self {
        self.stop = c;
        self
    }

    /// Lights per ronde (alle velden).
    pub fn lights_per_loop(&self) -> u32 {
        self.sets
            .iter()
            .filter(|s| s.enabled && s.kind == FrameKind::Light)
            .map(|s| s.count)
            .sum::<u32>()
            * self.target.fields().len() as u32
    }
}

// ───────────────────────────── Einde ─────────────────────────────

/// Wat de camera aan het eind doet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "actie")]
pub enum CameraEnd {
    /// Niets (een DSLR heeft geen koeling).
    #[default]
    #[serde(rename = "niets")]
    Nothing,
    /// Koeling uit (een gekoelde camera warmt dan langzaam op).
    #[serde(rename = "opwarmen")]
    WarmUp,
}

/// Wat te doen met darks als er niemand is om de telescoop af te dekken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UnattendedDarks {
    /// Overslaan (veilig: darks met licht erin zijn erger dan geen darks).
    #[default]
    #[serde(rename = "overslaan")]
    Skip,
    /// Toch maken (de telescoop is al afgedekt, bijvoorbeeld een dop die vanzelf dichtgaat).
    #[serde(rename = "toch_maken")]
    TakeAnyway,
}

/// Darks (en bias) aan het eind van de nacht, voor een ongekoelde DSLR bij dezelfde
/// temperatuur als de lights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DarkSession {
    /// Per combinatie van belichting en ISO uit de lights van vannacht zoveel darks.
    #[serde(rename = "zelfde_als_lights")]
    pub match_lights: bool,
    #[serde(rename = "per_combinatie")]
    pub per_combination: u32,
    /// Eigen sets erbij (darks of bias).
    #[serde(rename = "extra", skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<CaptureSet>,
    /// Aantal bias-opnames (kortste sluitertijd) per ISO; 0 = geen.
    #[serde(rename = "bias")]
    pub bias: u32,
    /// Eerst vragen of de telescoop is afgedekt (bevestigen in de app of de CLI).
    #[serde(rename = "afdekken_vragen")]
    pub prompt_cover: bool,
    #[serde(rename = "onbemand")]
    pub unattended: UnattendedDarks,
    /// Zo lang op de bevestiging wachten; daarna overslaan.
    #[serde(rename = "max_wachten_min")]
    pub max_wait_min: f64,
}

impl Default for DarkSession {
    fn default() -> Self {
        Self {
            match_lights: true,
            per_combination: 20,
            extra: Vec::new(),
            bias: 0,
            prompt_cover: true,
            unattended: UnattendedDarks::Skip,
            max_wait_min: 30.0,
        }
    }
}

/// Wat er na het laatste blok gebeurt (ook na afbreken: zie [`crate::engine`]).
///
/// Geleiden stoppen, parkeren en de camera gebeuren elke keer dat de nacht eindigt (veilig om
/// te herhalen: na hervatten moet de montering weer geparkeerd worden). Darks (per opname
/// bijgehouden), verwerken en de melding gebeuren hoogstens één keer per nacht, ook na
/// hervatten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EndActions {
    #[serde(rename = "geleiden_stoppen")]
    pub stop_guiding: bool,
    #[serde(rename = "parkeren")]
    pub park: bool,
    #[serde(rename = "camera")]
    pub camera: CameraEnd,
    #[serde(rename = "darks", skip_serializing_if = "Option::is_none")]
    pub darks: Option<DarkSession>,
    /// De automatische verwerking (stapelen, afwerken, mailen zoals bij *Automatisch*).
    #[serde(rename = "verwerken")]
    pub process: bool,
    /// Een korte mail met hoe de nacht ging (los van de verwerking).
    #[serde(rename = "melding_mailen")]
    pub notify_mail: bool,
}

impl Default for EndActions {
    fn default() -> Self {
        Self {
            stop_guiding: true,
            park: true,
            camera: CameraEnd::Nothing,
            darks: None,
            process: false,
            notify_mail: false,
        }
    }
}

// ───────────────────────────── Opties ─────────────────────────────

/// Wat te doen als een stap na alle pogingen mislukt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnFailure {
    /// Verder alsof er niets is (bijvoorbeeld ongecentreerd of ongeleid).
    #[serde(rename = "doorgaan")]
    Continue,
    /// Dit doel overslaan, door met het volgende.
    #[serde(rename = "doel_overslaan")]
    SkipTarget,
    /// De nacht stoppen; de eindacties (parkeren) volgen.
    #[serde(rename = "nacht_stoppen")]
    AbortNight,
}

impl OnFailure {
    pub fn label(self) -> &'static str {
        match self {
            OnFailure::Continue => tr!("doorgaan"),
            OnFailure::SkipTarget => tr!("doel overslaan"),
            OnFailure::AbortNight => tr!("nacht stoppen"),
        }
    }
}

/// Opnieuw proberen, en daarna.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ErrorPolicy {
    /// Extra pogingen na de eerste.
    #[serde(rename = "opnieuw")]
    pub retries: u32,
    #[serde(rename = "daarna")]
    pub then: OnFailure,
}

impl ErrorPolicy {
    pub const fn new(retries: u32, then: OnFailure) -> Self {
        Self { retries, then }
    }
}

/// Foutbeleid per soort stap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ErrorPolicies {
    #[serde(rename = "richten")]
    pub slew: ErrorPolicy,
    #[serde(rename = "centreren")]
    pub centre: ErrorPolicy,
    /// Geleiden starten of herstellen; `doorgaan` = ongeleid verder.
    #[serde(rename = "geleiden")]
    pub guiding: ErrorPolicy,
    #[serde(rename = "belichten")]
    pub exposure: ErrorPolicy,
    #[serde(rename = "opslaan")]
    pub save: ErrorPolicy,
    #[serde(rename = "ditheren")]
    pub dither: ErrorPolicy,
}

impl Default for ErrorPolicies {
    fn default() -> Self {
        Self {
            slew: ErrorPolicy::new(2, OnFailure::SkipTarget),
            centre: ErrorPolicy::new(1, OnFailure::Continue),
            guiding: ErrorPolicy::new(2, OnFailure::SkipTarget),
            exposure: ErrorPolicy::new(3, OnFailure::SkipTarget),
            save: ErrorPolicy::new(1, OnFailure::AbortNight),
            dither: ErrorPolicy::new(1, OnFailure::Continue),
        }
    }
}

/// Als de meridian flip mislukt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FlipFailure {
    /// Parkeren en de nacht stoppen (veilig: geen montering die tegen de pier loopt).
    #[default]
    #[serde(rename = "parkeren_en_stoppen")]
    ParkAndAbort,
    /// Dit doel overslaan; het volgende doel krijgt een nieuwe kans.
    #[serde(rename = "doel_overslaan")]
    SkipTarget,
}

/// Meridian flip voor een Duitse montering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FlipSettings {
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Flippen zoveel minuten na de meridiaan.
    #[serde(rename = "minuten_na_meridiaan")]
    pub minutes_past: f64,
    /// Tot zoveel minuten na de meridiaan volgt de montering zelf door (zijn eigen grens).
    #[serde(rename = "grens_montering_min")]
    pub mount_limit_min: f64,
    /// Hoogstens zo lang (minuten) wachten tot het flipmoment in plaats van een opname te
    /// beginnen die eroverheen zou gaan. Langer wachten nodig: de controle waarschuwt.
    #[serde(rename = "max_wachten_min")]
    pub max_wait_min: f64,
    /// PHD2 draait de kalibratie zelf om (ASCOM-montering die de pierzijde meldt). Uit: na de
    /// flip `flip_calibration` aanroepen.
    #[serde(rename = "phd2_draait_zelf")]
    pub phd2_flips_itself: bool,
    /// Na de flip opnieuw plate solven en centreren.
    #[serde(rename = "centreren")]
    pub recentre: bool,
    /// Controleren dat de pierzijde veranderd is (als de montering die meldt).
    #[serde(rename = "pierzijde_controleren")]
    pub verify_pier_side: bool,
    /// Wachten na de flip voor het geleiden start (s): trillingen uitdempen.
    #[serde(rename = "wachten_na_flip_s")]
    pub settle_s: f64,
    #[serde(rename = "bij_mislukken")]
    pub on_failure: FlipFailure,
}

impl Default for FlipSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            minutes_past: 5.0,
            mount_limit_min: 15.0,
            max_wait_min: 10.0,
            phd2_flips_itself: false,
            recentre: true,
            verify_pier_side: true,
            settle_s: 5.0,
            on_failure: FlipFailure::ParkAndAbort,
        }
    }
}

/// Wat te doen bij een veiligheidsprobleem.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SafetyAction {
    /// Alleen melden.
    #[serde(rename = "melden")]
    Warn,
    /// Pauzeren tot de gebruiker hervat (of het probleem weg is).
    #[serde(rename = "pauzeren")]
    Pause,
    /// De nacht stoppen; de eindacties (parkeren) volgen.
    #[serde(rename = "stoppen")]
    Abort,
}

/// Bewaking tijdens de nacht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetySettings {
    /// Minder vrije ruimte dan dit (GB) op de schijf van de uitvoermap.
    #[serde(rename = "min_vrij_gb")]
    pub min_free_gb: f64,
    #[serde(rename = "schijf_vol")]
    pub on_disk_low: SafetyAction,
    /// Accu van de camera (Canon): waarschuwen onder dit percentage.
    #[serde(rename = "accu_waarschuwen_pct")]
    pub battery_warn_pct: u8,
    /// … en ingrijpen onder dit percentage.
    #[serde(rename = "accu_stoppen_pct")]
    pub battery_stop_pct: u8,
    #[serde(rename = "accu_leeg")]
    pub on_battery_low: SafetyAction,
    /// De montering volgt niet meer (zonder dat wij dat vroegen): eerst één keer zelf weer
    /// aanzetten, daarna dit.
    #[serde(rename = "volgen_gestopt")]
    pub on_tracking_stopped: SafetyAction,
    /// Montering of camera kwijt: zo lang wachten (minuten) of de hub hem terugkrijgt.
    #[serde(rename = "apparaat_wachten_min")]
    pub device_wait_min: f64,
    #[serde(rename = "apparaat_kwijt")]
    pub on_device_lost: SafetyAction,
}

impl Default for SafetySettings {
    fn default() -> Self {
        Self {
            min_free_gb: 5.0,
            on_disk_low: SafetyAction::Abort,
            battery_warn_pct: 30,
            battery_stop_pct: 15,
            on_battery_low: SafetyAction::Abort,
            on_tracking_stopped: SafetyAction::Abort,
            device_wait_min: 5.0,
            on_device_lost: SafetyAction::Abort,
        }
    }
}

/// Autofocus tijdens de nacht: wanneer, en wat er tijdens een run gebeurt. De run zelf
/// (belichting, stap, speling, passing) staat bij Apparatuur › Scherpstellen
/// (`apparatuur.scherpstellen`), zodat hij overal hetzelfde werkt.
///
/// Zonder motorfocuser (handmatig scherpstellen) doen dezelfde triggers geen run maar een
/// vraag: "stel opnieuw scherp en bevestig" (onbemand: alleen een melding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutofocusPlan {
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Bij het begin van elk doel (na richten en centreren, voor het geleiden).
    #[serde(rename = "bij_begin_doel")]
    pub at_target_start: bool,
    /// Na een meridian flip (de buis hangt anders: de focus kan verschuiven).
    #[serde(rename = "na_flip")]
    pub after_flip: bool,
    /// Elke zoveel lights; leeg = niet.
    #[serde(rename = "elke_opnames", skip_serializing_if = "Option::is_none")]
    pub every_frames: Option<u32>,
    /// Elke zoveel minuten; leeg = niet.
    #[serde(rename = "elke_minuten", skip_serializing_if = "Option::is_none")]
    pub every_minutes: Option<f64>,
    /// Als de temperatuur van de focuser zoveel graden veranderde sinds de vorige run.
    /// (Leeg wordt als `null` bewaard: de standaard is niet leeg.)
    #[serde(rename = "temperatuur_verschil_c")]
    pub temp_delta_c: Option<f64>,
    /// Als de HFR (mediaan van de laatste `hfr_mediaan_van` lights) zoveel procent boven de
    /// beste mediaan van dit blok ligt.
    #[serde(rename = "hfr_stijging_pct")]
    pub hfr_rise_pct: Option<f64>,
    #[serde(rename = "hfr_mediaan_van")]
    pub hfr_median_of: u32,
    /// Na een filterwissel (de sequencer zet eerst het filter en stelt dan scherp).
    #[serde(rename = "bij_filterwissel")]
    pub on_filter_change: bool,
    /// Het geleiden pauzeren tijdens de run (standaard blijft PHD2 doorgeleiden).
    #[serde(rename = "geleiden_pauzeren")]
    pub pause_guiding: bool,
    /// Tussen opnames de focuser bijstellen met de geleerde temperatuurhelling.
    #[serde(rename = "temperatuurcompensatie")]
    pub temp_compensation: bool,
    /// Wat te doen als de run mislukt (de focuser staat dan weer op zijn beginstand).
    #[serde(rename = "bij_mislukken")]
    pub on_failure: OnFailure,
    /// Hoogstens zoveel minuten wachten op de gebruiker bij handmatig scherpstellen.
    #[serde(rename = "handmatig_wachten_min")]
    pub manual_wait_min: f64,
}

impl Default for AutofocusPlan {
    fn default() -> Self {
        Self {
            enabled: false,
            at_target_start: true,
            after_flip: true,
            every_frames: None,
            every_minutes: None,
            temp_delta_c: Some(1.0),
            hfr_rise_pct: Some(15.0),
            hfr_median_of: 3,
            on_filter_change: false,
            pause_guiding: false,
            temp_compensation: false,
            on_failure: OnFailure::Continue,
            manual_wait_min: 10.0,
        }
    }
}

impl AutofocusPlan {
    /// Staat er minstens één trigger aan?
    pub fn any_trigger(&self) -> bool {
        self.at_target_start
            || self.after_flip
            || self.every_frames.is_some_and(|n| n > 0)
            || self.every_minutes.is_some_and(|m| m > 0.0)
            || self.temp_delta_c.is_some_and(|t| t > 0.0)
            || self.hfr_rise_pct.is_some_and(|p| p > 0.0)
            || self.on_filter_change
    }

    /// Staat hij aan met minstens één trigger?
    pub fn active(&self) -> bool {
        self.enabled && self.any_trigger()
    }
}

/// Algemene opties van het plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanOptions {
    /// Map waarin elke nacht een eigen submap krijgt (`JJJJ-MM-DD`); leeg = de map van
    /// *Automatisch* (`nacht.map`), anders `<gegevensmap>/opnames`.
    #[serde(rename = "uitvoermap", skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    /// Niemand in de buurt: wachtstappen (afdekken voor darks, flatpaneel) worden overgeslagen.
    #[serde(rename = "onbemand")]
    pub unattended: bool,
    /// Plaatselijke tijd = UTC + zoveel minuten, voor kloktijden; leeg = de klok van de
    /// computer.
    #[serde(rename = "utc_verschil_min", skip_serializing_if = "Option::is_none")]
    pub utc_offset_min: Option<i32>,
    /// Standaard minimale hoogte (graden) voor blokken zonder eigen grens.
    #[serde(rename = "min_hoogte")]
    pub min_altitude_deg: f64,
    #[serde(rename = "meridian_flip")]
    pub flip: FlipSettings,
    #[serde(rename = "veiligheid")]
    pub safety: SafetySettings,
    #[serde(rename = "fouten")]
    pub errors: ErrorPolicies,
    /// Een opname telt als slecht geleid boven deze RMS (boogseconden); leeg = alleen bij ster
    /// kwijt of geen settle.
    #[serde(rename = "max_rms_boogsec", skip_serializing_if = "Option::is_none")]
    pub max_rms_arcsec: Option<f64>,
    #[serde(rename = "scherpstellen")]
    pub autofocus: AutofocusPlan,
    #[serde(rename = "wolken")]
    pub clouds: CloudGuard,
    /// Helderheid van het flatpaneel bij flats, in procenten van zijn maximum.
    #[serde(rename = "flatpaneel_pct")]
    pub flat_panel_pct: u8,
}

/// Wolkenwacht: zakt het aantal sterren in een opname ver onder wat gewoon is voor dit doel,
/// dan telt de opname niet mee en wacht de sequencer tot het weer opklaart.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CloudGuard {
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Bewolkt als er minder dan dit deel van het gewone aantal sterren is (0..1).
    #[serde(rename = "sterren_deel")]
    pub star_fraction: f64,
    /// Tijdens het wachten om de zoveel seconden een proefopname.
    #[serde(rename = "proef_elke_s")]
    pub probe_every_s: f64,
    /// Na zoveel minuten wachten dit doel opgeven; leeg = wachten tot het doel of de nacht
    /// voorbij is.
    #[serde(rename = "opgeven_na_min", skip_serializing_if = "Option::is_none")]
    pub give_up_min: Option<f64>,
}

impl Default for CloudGuard {
    fn default() -> Self {
        Self {
            enabled: true,
            star_fraction: 0.4,
            probe_every_s: 120.0,
            give_up_min: Some(60.0),
        }
    }
}

/// Minder sterren dan dit in een gewone opname: te weinig om wolken aan af te lezen.
pub const CLOUD_MIN_STARS: f64 = 25.0;
/// Zoveel goede opnames van een set zijn nodig voordat de wolkenwacht oordeelt.
pub const CLOUD_MIN_FRAMES: u32 = 3;

impl Default for PlanOptions {
    fn default() -> Self {
        Self {
            output_dir: None,
            unattended: false,
            utc_offset_min: None,
            min_altitude_deg: 20.0,
            flip: FlipSettings::default(),
            safety: SafetySettings::default(),
            errors: ErrorPolicies::default(),
            max_rms_arcsec: None,
            autofocus: AutofocusPlan::default(),
            clouds: CloudGuard::default(),
            flat_panel_pct: 50,
        }
    }
}

// ───────────────────────────── Het plan ─────────────────────────────

/// Een nachtplan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NightPlan {
    #[serde(rename = "versie")]
    pub version: u32,
    #[serde(rename = "naam")]
    pub name: String,
    #[serde(rename = "notitie", skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(rename = "start")]
    pub start: StartConditions,
    #[serde(rename = "blokken")]
    pub blocks: Vec<TargetBlock>,
    #[serde(rename = "einde")]
    pub end: EndActions,
    #[serde(rename = "opties")]
    pub options: PlanOptions,
}

impl Default for NightPlan {
    fn default() -> Self {
        Self {
            version: PLAN_VERSION,
            name: String::new(),
            note: String::new(),
            start: StartConditions::default(),
            blocks: Vec::new(),
            end: EndActions::default(),
            options: PlanOptions::default(),
        }
    }
}

/// Fout bij lezen of schrijven van een plan. De tekst is voor de gebruiker.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanError(pub String);

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlanError {}

impl NightPlan {
    pub fn builder(name: &str) -> PlanBuilder {
        PlanBuilder {
            plan: NightPlan {
                name: name.to_string(),
                ..NightPlan::default()
            },
        }
    }

    /// Lees uit JSON (met migratie van oudere versies).
    pub fn from_json(text: &str) -> Result<NightPlan, PlanError> {
        let v: Value = serde_json::from_str(text).map_err(|e| {
            PlanError(tr!(
                "Het nachtplan is geen geldige JSON: {e}",
                e = e.to_string()
            ))
        })?;
        let v = migrate(v)?;
        serde_json::from_value(v).map_err(|e| {
            PlanError(tr!(
                "Het nachtplan is niet te lezen: {e}",
                e = e.to_string()
            ))
        })
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn load(path: &Path) -> Result<NightPlan, PlanError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            PlanError(tr!(
                "{path} is niet te lezen: {e}",
                path = path.display(),
                e = e.to_string()
            ))
        })?;
        Self::from_json(&text)
    }

    /// Bewaar atomair (eerst een tijdelijk bestand, dan hernoemen).
    pub fn save(&self, path: &Path) -> Result<(), PlanError> {
        crate::checkpoint::write_atomic(path, self.to_json().as_bytes()).map_err(|e| {
            PlanError(tr!(
                "{path} is niet te bewaren: {e}",
                path = path.display(),
                e = e
            ))
        })
    }

    /// Ingeschakelde blokken.
    pub fn active_blocks(&self) -> impl Iterator<Item = (usize, &TargetBlock)> {
        self.blocks.iter().enumerate().filter(|(_, b)| b.enabled)
    }

    /// Een vingerafdruk van alles wat bepaalt welke opnames er gemaakt worden (doelen, sets,
    /// volgorde); om bij hervatten te zien of het nog hetzelfde plan is.
    pub fn fingerprint(&self) -> String {
        let shape: Vec<Value> = self
            .blocks
            .iter()
            .map(|b| {
                serde_json::json!([
                    b.target.name,
                    format!("{:.5}", b.target.ra_h),
                    format!("{:.4}", b.target.dec_deg),
                    b.target.panels.len(),
                    b.sets.iter().map(|s| s.label()).collect::<Vec<_>>(),
                ])
            })
            .collect();
        let text = serde_json::to_string(&shape).unwrap_or_default();
        // FNV-1a, 64 bit: stabiel tussen versies en platforms
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in text.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    }
}

/// Bouwer voor een plan in code (tests, CLI, later de app).
#[derive(Debug, Clone)]
pub struct PlanBuilder {
    plan: NightPlan,
}

impl PlanBuilder {
    pub fn block(mut self, b: TargetBlock) -> Self {
        self.plan.blocks.push(b);
        self
    }

    pub fn start(mut self, s: StartConditions) -> Self {
        self.plan.start = s;
        self
    }

    pub fn not_before(mut self, t: TimePoint) -> Self {
        self.plan.start.not_before = Some(t);
        self
    }

    pub fn night_end(mut self, t: TimePoint) -> Self {
        self.plan.start.night_end = Some(t);
        self
    }

    pub fn end(mut self, e: EndActions) -> Self {
        self.plan.end = e;
        self
    }

    pub fn options(mut self, o: PlanOptions) -> Self {
        self.plan.options = o;
        self
    }

    pub fn output_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.plan.options.output_dir = Some(dir.into().display().to_string());
        self
    }

    pub fn unattended(mut self, on: bool) -> Self {
        self.plan.options.unattended = on;
        self
    }

    pub fn autofocus(mut self, a: AutofocusPlan) -> Self {
        self.plan.options.autofocus = a;
        self
    }

    pub fn utc_offset_min(mut self, m: i32) -> Self {
        self.plan.options.utc_offset_min = Some(m);
        self
    }

    pub fn build(self) -> NightPlan {
        self.plan
    }
}

/// Breng een plan van een oudere indeling naar de huidige.
///
/// - Zonder `versie` (versie 0, de proefindeling): blokken heetten `doelen` en de
///   opnamesets `opnames`. Die worden hernoemd.
/// - Een nieuwere versie dan deze Nightgazer kent: weigeren, met uitleg.
pub fn migrate(mut v: Value) -> Result<Value, PlanError> {
    let Some(obj) = v.as_object_mut() else {
        return Err(PlanError(
            tr!("Het nachtplan is geen JSON-object.").to_string(),
        ));
    };
    let version = obj.get("versie").and_then(Value::as_u64).unwrap_or(0) as u32;
    if version > PLAN_VERSION {
        return Err(PlanError(tr!(
            "Dit nachtplan is gemaakt met een nieuwere Nightgazer (indeling {v}, deze versie kent tot {max}). Werk Nightgazer bij.",
            v = version,
            max = PLAN_VERSION
        )));
    }
    if version == 0 {
        if let Some(d) = obj.remove("doelen") {
            obj.entry("blokken").or_insert(d);
        }
        if let Some(Value::Array(blocks)) = obj.get_mut("blokken") {
            for b in blocks {
                if let Some(o) = b.as_object_mut() {
                    if let Some(s) = o.remove("opnames") {
                        o.entry("sets").or_insert(s);
                    }
                }
            }
        }
        obj.insert("versie".into(), Value::from(1));
    }
    Ok(v)
}

/// Een naam die veilig in een bestandsnaam of map kan.
pub fn safe_name(s: &str) -> String {
    let t: String = s
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let t = t.trim_matches('_').to_string();
    if t.is_empty() {
        "doel".into()
    } else {
        t
    }
}

/// Map met de nachtplannen: `<gegevensmap>/sequenties`.
pub fn plans_dir() -> PathBuf {
    nachtwacht_core::settings::user_dir().join("sequenties")
}

/// Alle `.ngseq`-bestanden in een map, op naam.
pub fn list_plans(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == PLAN_EXTENSION))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Een doel met kadrering uit de instellingen (`kadreringen`, bewaard door *Kadreren*):
/// midden, camerahoek en de panelen van een mozaïek (met het beeldveld uit de optiek).
pub fn target_from_framing(
    settings: &nachtwacht_core::settings::Settings,
    name: &str,
) -> Option<Target> {
    let v = &settings.data["kadreringen"][name];
    if !v.is_object() {
        return None;
    }
    let ra = v["ra"].as_f64()?;
    let dec = v["dec"].as_f64()?;
    let rot = v["rotatie"].as_f64().unwrap_or(0.0);
    let cols = v["kolommen"].as_u64().unwrap_or(1).clamp(1, 8) as u32;
    let rows = v["rijen"].as_u64().unwrap_or(1).clamp(1, 8) as u32;
    let overlap = v["overlap"].as_f64().unwrap_or(0.2);
    let fov = nachtwacht_core::astro::fov_deg(&settings.optics());
    let fr = nachtwacht_solve::framing::Framing {
        ra_deg: ra,
        dec_deg: dec,
        rotation_deg: rot,
        fov_deg: fov,
        cols,
        rows,
        overlap,
    };
    let panels = if cols * rows > 1 {
        fr.panel_centres()
            .into_iter()
            .enumerate()
            .map(|(i, (r, d))| Panel {
                name: tr!("Paneel {n}", n = i + 1),
                ra_h: r / 15.0,
                dec_deg: d,
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(Target {
        name: name.to_string(),
        ra_h: ra / 15.0,
        dec_deg: dec,
        framing: Some(name.to_string()),
        camera_angle_deg: Some(rot),
        panels,
    })
}
