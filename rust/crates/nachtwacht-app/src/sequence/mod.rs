//! Tabblad "Sequentie": een hele nacht onbemand opnemen met de sequencer
//! ([`nachtwacht_sequence`]).
//!
//! Drie delen, bovenaan te kiezen:
//!
//! - **Plan** (`editor.rs`): de bewaarde nachtplannen (`<gegevensmap>/sequenties/*.ngseq`) en
//!   het plan zelf: begin en einde, doelblokken met opnamesets, voorwaarden en opties, de
//!   eindacties en de algemene opties. Wijzigingen worden vanzelf bewaard.
//! - **Controle en tijdlijn** (`check.rs`): de controle van het plan (`planner::analyse`) met
//!   meldingen, de nacht als tijdlijn (schemering, hoogte per doel, grens, blokken, flips,
//!   maan) en *Proefdraaien* tegen de simulator.
//! - **Nacht** (`run.rs`): controle vooraf van wat er bij *Apparatuur* verbonden is, starten
//!   of hervatten, en tijdens de nacht de voortgang, grafieken, het logboek en de bediening.
//!
//! Alle rekenwerk (controle, tijdlijn, proefdraaien, het voorbeeld van de laatste opname)
//! draait in werkthreads; de engine draait op zijn eigen thread en het scherm leest alleen
//! [`Engine::snapshot`] en [`Engine::events_since`]. De engine gebruikt de hub, PHD2 en de
//! plate solver van *Apparatuur*. Een lopende nacht loopt door op andere tabbladen; de
//! bovenbalk toont dan een statuschip.

mod check;
mod editor;
mod live;
mod run;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use eframe::egui::{self, Color32};
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::config::DriverChoice;
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use nachtwacht_sequence::engine::{self, BlockSummary, EventKind, FrameRecord, Level};
use nachtwacht_sequence::model::{CaptureSet, NightPlan, Target, TargetBlock, PLAN_EXTENSION};
use nachtwacht_sequence::planner::{self, Equipment, PlanReport};
use nachtwacht_sequence::{
    Checkpoint, Engine, NightClock, NightTimes, Outcome, ResumeMode, Rig, RunState, SeqEvent,
    SimOptions, SimRig, Site, Snapshot, StartOptions,
};
use serde_json::json;

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};

pub use run::{close_dialog, prompt_dialog};

// ───────────────────────────── Toestand ─────────────────────────────

/// Welk deel van het tabblad open staat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Plan,
    Check,
    Run,
}

impl View {
    pub fn key(self) -> &'static str {
        match self {
            View::Plan => "plan",
            View::Check => "controle",
            View::Run => "nacht",
        }
    }

    pub fn from_key(k: &str) -> Option<View> {
        [View::Plan, View::Check, View::Run]
            .into_iter()
            .find(|v| v.key() == k)
    }
}

/// Wat het tabblad onthoudt in `settings.json` → `sequentie`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SeqPrefs {
    /// Bestandsnaam van het laatst geopende plan (in de map met plannen).
    pub plan: String,
    pub view: View,
    /// Logboek: 0 = alles, 1 = waarschuwingen en fouten, 2 = alleen fouten.
    pub log_filter: u8,
}

impl SeqPrefs {
    pub fn from_settings(s: &Settings) -> Self {
        let v = &s.data["sequentie"];
        Self {
            plan: v["plan"].as_str().unwrap_or_default().to_string(),
            view: v["weergave"]
                .as_str()
                .and_then(View::from_key)
                .unwrap_or_default(),
            log_filter: v["logboek"].as_u64().unwrap_or(0).min(2) as u8,
        }
    }

    pub fn store(&self, s: &mut Settings) {
        let sec = s.section_mut("sequentie");
        if !sec.is_object() {
            *sec = json!({});
        }
        sec["plan"] = json!(self.plan);
        sec["weergave"] = json!(self.view.key());
        sec["logboek"] = json!(self.log_filter);
    }
}

/// Eén regel in de lijst met plannen.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanEntry {
    pub path: PathBuf,
    pub name: String,
    pub blocks: usize,
}

/// De map met nachtplannen: lijst, nieuw, dupliceren, hernoemen, verwijderen, importeren.
/// Zonder venster, zodat het te testen is.
#[derive(Debug, Clone)]
pub struct PlanStore {
    pub dir: PathBuf,
}

/// Een bestandsnaam (zonder extensie) uit de naam van een plan: spaties blijven, tekens die
/// Windows niet toestaat worden een streepje.
pub fn file_stem_for(name: &str) -> String {
    let s: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if s.is_empty() {
        "plan".into()
    } else {
        s.to_string()
    }
}

impl PlanStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path_for(&self, name: &str) -> PathBuf {
        self.dir
            .join(format!("{}.{PLAN_EXTENSION}", file_stem_for(name)))
    }

    /// Alle plannen, op naam. Een bestand dat niet te lezen is, staat er ook in (met zijn
    /// bestandsnaam), zodat je het kunt verwijderen.
    pub fn list(&self) -> Vec<PlanEntry> {
        let mut v: Vec<PlanEntry> = nachtwacht_sequence::model::list_plans(&self.dir)
            .into_iter()
            .map(|p| {
                let stem = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                match NightPlan::load(&p) {
                    Ok(plan) => PlanEntry {
                        name: if plan.name.trim().is_empty() {
                            stem
                        } else {
                            plan.name.clone()
                        },
                        blocks: plan.blocks.len(),
                        path: p,
                    },
                    Err(_) => PlanEntry {
                        name: stem,
                        blocks: 0,
                        path: p,
                    },
                }
            })
            .collect();
        v.sort_by_key(|e| e.name.to_lowercase());
        v
    }

    /// Een naam die nog niet als bestand bestaat: `base`, `base 2`, `base 3` …
    pub fn unique_name(&self, base: &str) -> String {
        let base = base.trim();
        let base = if base.is_empty() { "Plan" } else { base };
        if !self.path_for(base).exists() {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base} {n}"))
            .find(|n| !self.path_for(n).exists())
            .expect("vrije naam")
    }

    fn write(&self, plan: &NightPlan) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let p = self.path_for(&plan.name);
        plan.save(&p).map_err(|e| e.to_string())?;
        Ok(p)
    }

    /// Een nieuw plan onder een vrije naam.
    pub fn create(&self, mut plan: NightPlan) -> Result<PathBuf, String> {
        plan.name = self.unique_name(&plan.name);
        self.write(&plan)
    }

    /// Een kopie: "<naam> (kopie)".
    pub fn duplicate(&self, path: &Path) -> Result<PathBuf, String> {
        let mut plan = NightPlan::load(path).map_err(|e| e.to_string())?;
        plan.name = self.unique_name(&tr!("{a} (kopie)", a = plan.name.clone()));
        self.write(&plan)
    }

    /// Andere naam (en dus ander bestand). Weigert een naam die al bestaat.
    pub fn rename(&self, path: &Path, new_name: &str) -> Result<PathBuf, String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err(tr!("Geef het plan een naam.").to_string());
        }
        let mut plan = NightPlan::load(path).map_err(|e| e.to_string())?;
        let to = self.path_for(new_name);
        let same_file = to == path
            || to.to_string_lossy().to_lowercase() == path.to_string_lossy().to_lowercase();
        if !same_file && to.exists() {
            return Err(tr!("Er is al een plan met de naam {a}.", a = new_name).to_string());
        }
        plan.name = new_name.to_string();
        if same_file {
            // alleen hoofdletters anders: hetzelfde bestand bijwerken en dan de naam van het
            // bestand aanpassen (gaat op Windows en Linux; anders blijft de oude bestandsnaam)
            plan.save(path).map_err(|e| e.to_string())?;
            if to != path && std::fs::rename(path, &to).is_err() {
                return Ok(path.to_path_buf());
            }
            return Ok(to);
        }
        plan.save(&to).map_err(|e| e.to_string())?;
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(to)
    }

    pub fn delete(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Een plan van elders (gecontroleerd en zo nodig omgezet naar de huidige indeling) in
    /// de map zetten, onder een vrije naam.
    pub fn import(&self, src: &Path) -> Result<PathBuf, String> {
        let mut plan = NightPlan::load(src).map_err(|e| e.to_string())?;
        if plan.name.trim().is_empty() {
            plan.name = src
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "Plan".into());
        }
        self.create(plan)
    }
}

/// Een nieuw plan met de standaarden van de sequencer; zonder doelen.
pub fn blank_plan(name: &str) -> NightPlan {
    NightPlan::builder(name).build()
}

/// Een nieuw doelblok met één set lights in het standaardformaat voor deze camera.
pub fn new_block(target: Target, equip: &Equipment) -> TargetBlock {
    TargetBlock::new(target).set(new_set(equip))
}

/// Een nieuwe set lights: 180 s, ISO 800, 40 opnames (gain bij een astrocamera), in het
/// standaardformaat voor deze camera ([`Equipment::default_save`]).
pub fn new_set(equip: &Equipment) -> CaptureSet {
    let mut s = CaptureSet::lights(180.0, 40)
        .iso(800)
        .save(equip.default_save());
    if !equip.dslr {
        s.iso = None;
        s.gain = Some(100);
    }
    s
}

// ───────────────────────────── Controle vooraf ─────────────────────────────

/// Wat er bij *Apparatuur* verbonden is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Have {
    pub mount: bool,
    pub camera: bool,
    pub guider: bool,
    pub catalogue: bool,
    pub mount_name: String,
    pub camera_name: String,
}

/// Uitkomst van één punt van de controle vooraf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreState {
    Ok,
    /// Ontbreekt, maar het plan heeft het niet nodig.
    NotNeeded,
    /// Ontbreekt: het plan kan wel, maar minder (ongeleid, niet gecentreerd).
    Warn,
    /// Ontbreekt: zo kan het plan niet starten.
    Block,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PreItem {
    pub label: &'static str,
    pub state: PreState,
    pub detail: String,
}

/// Wat het plan van de apparatuur vraagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Needs {
    pub slew: bool,
    pub guide: bool,
    pub centre: bool,
}

impl Needs {
    pub fn of(plan: &NightPlan) -> Self {
        let mut n = Needs::default();
        for (_, b) in plan.active_blocks() {
            let lights = b
                .sets
                .iter()
                .any(|s| s.enabled && s.kind == nachtwacht_sequence::model::FrameKind::Light);
            n.slew |= b.options.slew && lights;
            n.guide |= b.options.guide && lights;
            n.centre |= lights
                && (b.options.centre
                    || b.options.drift.is_some()
                    || (plan.options.flip.enabled && plan.options.flip.recentre));
        }
        n
    }
}

/// De controle vooraf: wat er verbonden moet zijn voor dit plan en wat ontbreekt.
pub fn preflight(plan: &NightPlan, have: &Have) -> Vec<PreItem> {
    let need = Needs::of(plan);
    let item = |label, ok: bool, needed: bool, block: bool, yes: String, no: String| PreItem {
        label,
        state: match (ok, needed, block) {
            (true, ..) => PreState::Ok,
            (false, false, _) => PreState::NotNeeded,
            (false, true, true) => PreState::Block,
            (false, true, false) => PreState::Warn,
        },
        detail: if ok { yes } else { no },
    };
    vec![
        item(
            nachtwacht_i18n::n_("Montering"),
            have.mount,
            need.slew,
            true,
            tr!("{a} verbonden", a = have.mount_name.clone()),
            if need.slew {
                tr!("Niet verbonden. Verbind de montering bij Apparatuur: het plan richt op de doelen.").to_string()
            } else {
                tr!("Niet verbonden; het plan richt niet.").to_string()
            },
        ),
        item(
            nachtwacht_i18n::n_("Camera"),
            have.camera,
            true,
            true,
            tr!("{a} verbonden", a = have.camera_name.clone()),
            tr!("Niet verbonden. Verbind de camera bij Apparatuur.").to_string(),
        ),
        item(
            nachtwacht_i18n::n_("PHD2"),
            have.guider,
            need.guide,
            false,
            tr!("Verbonden").to_string(),
            if need.guide {
                tr!("Niet verbonden: er wordt ongeleid opgenomen (of het doel overgeslagen, zoals het foutbeleid zegt). Verbind PHD2 bij Apparatuur › Geleiden.").to_string()
            } else {
                tr!("Niet verbonden; het plan geleidt niet.").to_string()
            },
        ),
        item(
            nachtwacht_i18n::n_("Sterrencatalogus"),
            have.catalogue,
            need.centre,
            false,
            tr!("Aanwezig: centreren met plate solving").to_string(),
            if need.centre {
                tr!("Ontbreekt: er wordt niet gecentreerd (ook niet na de flip). Download hem bij Apparatuur › Plate solving.").to_string()
            } else {
                tr!("Ontbreekt; het plan centreert niet.").to_string()
            },
        ),
    ]
}

/// Mag de nacht starten: geen ontbrekend onderdeel dat het plan nodig heeft, en een plan
/// zonder fouten.
pub fn can_start(items: &[PreItem], report_ok: bool) -> bool {
    report_ok && items.iter().all(|i| i.state != PreState::Block)
}

// ───────────────────────────── Werkthreads ─────────────────────────────

/// De nacht als tijdlijn: tijden, hoogte per doel en de grens eronder.
#[derive(Debug, Clone)]
pub struct Timeline {
    pub night: NightTimes,
    /// Elke vijf minuten van zonsondergang tot zonsopkomst.
    pub times: Vec<DateTime<Utc>>,
    pub moon_alt: Vec<f64>,
    /// Maanfase: verlicht deel in procent.
    pub moon_illum: f64,
    pub targets: Vec<Curve>,
}

#[derive(Debug, Clone)]
pub struct Curve {
    pub block: usize,
    pub name: String,
    pub alt: Vec<f64>,
    /// Laagst toegestane hoogte in de richting van het doel (veiligheidsgrens, eigen grens,
    /// balkonhorizon).
    pub limit: Vec<f64>,
}

/// Uitkomst van de controle in een werkthread.
pub struct Analysis {
    pub plan: NightPlan,
    pub date: NaiveDate,
    pub report: PlanReport,
    pub timeline: Timeline,
    /// Voorgestelde volgorde (indices in het plan).
    pub order: Vec<usize>,
}

/// Uitkomst van het proefdraaien, voor het scherm.
#[derive(Debug, Clone)]
pub struct DryResult {
    pub outcome: Option<Outcome>,
    pub events: Vec<SeqEvent>,
    pub blocks: Vec<BlockSummary>,
    pub frames: Vec<FrameRecord>,
    pub frames_saved: u32,
    pub frames_retaken: u32,
    pub wall_s: f64,
}

pub enum SeqMsg {
    Analysed(u64, Box<Analysis>),
    DryEvent(Box<SeqEvent>),
    DryDone(Result<Box<DryResult>, String>),
    /// Voorbeeld van een opname: pad, grijswaarden (breedte, hoogte, pixels).
    Thumb(PathBuf, Result<(usize, usize, Vec<u8>), String>),
    /// De live stapel is bijgewerkt.
    Live(Box<live::Update>),
}

/// Een lopende of afgelopen nacht.
pub struct RunCtx {
    pub engine: Arc<Engine>,
    pub plan: NightPlan,
    pub snap: Snapshot,
    pub events: Vec<SeqEvent>,
    seen: u64,
    pub frames: Vec<FrameRecord>,
    /// Plaatselijke tijd = UTC + zoveel minuten.
    pub offset_min: i32,
    pub started: Instant,
    pub thumb: Option<(PathBuf, egui::TextureHandle, (usize, usize))>,
    thumb_loading: Option<PathBuf>,
    /// Live stapel: de stand, de werkdraad en of de kaart hem toont.
    pub live: live::LiveView,
    live_tx: Option<std::sync::mpsc::Sender<live::Job>>,
    /// `NACHTWACHT_SEQ_LIVE=map`: deze opnamen gaan naar de live stapel (schermafdrukken).
    live_demo: Option<Vec<PathBuf>>,
    live_sent: usize,
    pub show_live: bool,
    /// De gesimuleerde opstelling van een demo (houdt hub en PHD2 in leven).
    demo: Option<Demo>,
    /// "Nu stoppen" gevraagd: bevestigen.
    pub confirm_stop: bool,
    pub confirm_skip: bool,
}

impl RunCtx {
    pub fn running(&self) -> bool {
        !self.engine.is_finished()
    }

    /// Is dit een demo tegen de simulator (geen echte nacht)?
    pub fn is_demo(&self) -> bool {
        self.demo.is_some()
    }
}

/// Een demo tegen de simulator: de opstelling en het tempo van de klok.
struct Demo {
    _rig: SimRig,
    pace: Arc<AtomicU64>,
    /// Na zoveel opnames vertragen (tot dan op volle snelheid, zodat de grafieken vol zijn).
    slow_after: u32,
    slow_ms: u64,
    /// In deze toestanden zo traag (ms per stap), zodat de flip of de vraag in beeld blijft.
    hold: &'static [RunState],
    hold_ms: u64,
}

/// Klok voor de demo's: als de simulatorklok, maar met een instelbare pauze per stap.
struct PacedClock {
    inner: nachtwacht_sequence::SimNightClock,
    pace_ms: Arc<AtomicU64>,
}

impl NightClock for PacedClock {
    fn now(&self) -> DateTime<Utc> {
        self.inner.now()
    }

    fn tick(&self, max_s: f64) {
        let ms = self.pace_ms.load(Ordering::Relaxed);
        if ms > 2 {
            std::thread::sleep(Duration::from_millis(ms));
        }
        self.inner.tick(max_s);
    }

    fn simulated(&self) -> bool {
        true
    }
}

/// Een onafgemaakte nacht: aantal opnames en wanneer het checkpoint bijgewerkt is.
pub type ResumeInfo = (usize, DateTime<Utc>);

/// Een lopende reeks opnames in het verloop: set, doel, aantal, overgedaan, van, tot.
type FrameRun = (String, String, u32, u32, DateTime<Utc>, DateTime<Utc>);

/// Alles van het tabblad Sequentie.
pub struct SeqState {
    loaded: bool,
    pub prefs: SeqPrefs,
    pub store: PlanStore,
    pub list: Vec<PlanEntry>,
    pub path: Option<PathBuf>,
    pub plan: NightPlan,
    /// Het plan zoals het op schijf staat (om te zien of er iets te bewaren is).
    saved: NightPlan,
    edited_at: Option<Instant>,
    pub message: Option<(String, bool)>,
    pub rename: Option<String>,
    pub confirm_delete: bool,
    /// Bevestigen dat dit doelblok weg mag.
    pub confirm_block: Option<usize>,
    /// Doelkiezer open voor dit blok (`usize::MAX` = een nieuw blok).
    pub picker: Option<usize>,
    pub picker_tab: u8,
    pub query: String,
    pub coord: (String, String, String),
    /// Datum (avond) van de nacht in de controle.
    pub date: NaiveDate,
    pub analysis: Option<Analysis>,
    analysing: Option<u64>,
    gen: u64,
    pub dry: Option<DryResult>,
    pub dry_running: bool,
    pub dry_events: Vec<SeqEvent>,
    pub dry_error: Option<String>,
    pub run: Option<RunCtx>,
    pub log_query: String,
    pub log_msg: Option<String>,
    /// Afsluiten gevraagd terwijl de nacht loopt.
    pub close_asked: bool,
    /// Bezig met stoppen voor het afsluiten (sinds).
    pub closing: Option<Instant>,
    /// "Toch afsluiten" gekozen: het venster sluit zonder te wachten.
    pub force_close: bool,
    /// "Opnieuw beginnen" gevraagd: bevestigen.
    pub run_fresh_ask: bool,
    /// Checkpoint van de nacht van vandaag voor het gekozen plan (opnames, tijd van het
    /// laatste bijwerken), met wanneer het gelezen is.
    resume: Option<(Instant, Option<ResumeInfo>)>,
    /// Demo voor schermafbeeldingen: niets bewaren.
    pub demo: bool,
    tx: Sender<SeqMsg>,
    rx: Receiver<SeqMsg>,
}

impl Default for SeqState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            loaded: false,
            prefs: SeqPrefs::default(),
            store: PlanStore::new(nachtwacht_sequence::model::plans_dir()),
            list: Vec::new(),
            path: None,
            plan: NightPlan::default(),
            saved: NightPlan::default(),
            edited_at: None,
            message: None,
            rename: None,
            confirm_delete: false,
            confirm_block: None,
            picker: None,
            picker_tab: 0,
            query: String::new(),
            coord: Default::default(),
            date: nachtwacht_core::clock::now().date_naive(),
            analysis: None,
            analysing: None,
            gen: 0,
            dry: None,
            dry_running: false,
            dry_events: Vec::new(),
            dry_error: None,
            run: None,
            log_query: String::new(),
            log_msg: None,
            close_asked: false,
            closing: None,
            force_close: false,
            run_fresh_ask: false,
            resume: None,
            demo: false,
            tx,
            rx,
        }
    }
}

impl SeqState {
    /// Loopt er een nacht (niet afgelopen)?
    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(RunCtx::running)
    }

    pub fn dirty(&self) -> bool {
        self.plan != self.saved
    }
}

/// Plaatselijke tijd "HH:MM" bij een vast verschil met UTC.
pub fn hm(t: DateTime<Utc>, offset_min: i32) -> String {
    let tz = chrono::FixedOffset::east_opt(offset_min * 60)
        .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("0"));
    t.with_timezone(&tz).format("%H:%M").to_string()
}

/// Duur in uren en minuten: "2 u 05", "45 min".
pub fn dur(s: f64) -> String {
    let m = (s / 60.0).round() as i64;
    if m >= 60 {
        tr!("{h} u {m}", h = m / 60, m = format!("{:02}", m % 60))
    } else {
        format!("{m} min")
    }
}

/// Gigabytes met één decimaal.
pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

// ───────────────────────────── Verloop (proefdraaien, logboek) ─────────────────────────────

/// Een regel in het samengevatte verloop.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub time: DateTime<Utc>,
    pub until: Option<DateTime<Utc>>,
    pub level: Level,
    pub text: String,
}

/// Het verloop van een nacht in hoofdlijnen: opeenvolgende opnames van dezelfde set worden
/// één regel ("12 × LIGHT_180s_ISO800, 21:14–21:52"), dithers en toestanden vallen weg.
pub fn condense(events: &[SeqEvent]) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    // lopende reeks opnames: (set, doel, aantal, slecht)
    let mut run: Option<FrameRun> = None;
    let flush = |run: &mut Option<FrameRun>, out: &mut Vec<Row>| {
        if let Some((set, target, n, bad, a, z)) = run.take() {
            let mut text = if target.is_empty() {
                tr!("{n} × {s}", n = n, s = set)
            } else {
                tr!("{n} × {s} ({t})", n = n, s = set, t = target)
            };
            if bad > 0 {
                text.push_str(&tr!(", {b} overgedaan", b = bad));
            }
            out.push(Row {
                time: a,
                until: (n > 1).then_some(z),
                level: if bad > 0 { Level::Warn } else { Level::Info },
                text,
            });
        }
    };
    for e in events {
        match &e.kind {
            EventKind::State(_) => continue,
            EventKind::StepStarted(engine::Step::Dither | engine::Step::Expose)
            | EventKind::StepFinished(
                engine::Step::Dither | engine::Step::Expose | engine::Step::Save,
            ) => continue,
            EventKind::FrameSaved(r) => {
                let same = run
                    .as_ref()
                    .is_some_and(|x| x.0 == r.set && x.1 == r.target);
                if !same {
                    flush(&mut run, &mut out);
                    run = Some((r.set.clone(), r.target.clone(), 0, 0, e.time, e.time));
                }
                if let Some(x) = run.as_mut() {
                    x.2 += 1;
                    if r.retaken {
                        x.3 += 1;
                    }
                    x.5 = e.time;
                }
                continue;
            }
            _ => {}
        }
        flush(&mut run, &mut out);
        out.push(Row {
            time: e.time,
            until: None,
            level: e.level,
            text: e.text.clone(),
        });
    }
    flush(&mut run, &mut out);
    out
}

/// Voldoet een gebeurtenis aan het filter van het logboek (0 alles, 1 waarschuwingen en
/// fouten, 2 fouten) en de zoektekst?
pub fn log_match(e: &SeqEvent, filter: u8, query: &str) -> bool {
    if matches!(e.kind, EventKind::State(_)) {
        return false;
    }
    let lvl = match e.level {
        Level::Info => 0,
        Level::Warn => 1,
        Level::Error => 2,
    };
    if lvl < filter {
        return false;
    }
    let q = query.trim().to_lowercase();
    q.is_empty() || e.text.to_lowercase().contains(&q)
}

/// Het logboek als tekst (kopiëren, bewaren).
pub fn log_text(events: &[SeqEvent], offset_min: i32, filter: u8, query: &str) -> String {
    let mut s = String::new();
    for e in events.iter().filter(|e| log_match(e, filter, query)) {
        let mark = match e.level {
            Level::Info => " ",
            Level::Warn => "!",
            Level::Error => "✗",
        };
        let tz = chrono::FixedOffset::east_opt(offset_min * 60)
            .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("0"));
        s.push_str(&format!(
            "{} {mark} {}\n",
            e.time.with_timezone(&tz).format("%H:%M:%S"),
            e.text
        ));
    }
    s
}

// ───────────────────────────── Eindacties via de app ─────────────────────────────

/// De eindacties van de sequencer in de app: *verwerken* gaat via dezelfde code als het
/// tabblad *Automatisch* ([`crate::auto_page::process_folder`]); het tabblad toont de
/// voortgang en het resultaat ook. De melding gaat als gewone mail.
pub struct AppHooks {
    pub settings: Settings,
    pub tx: Sender<Msg>,
    pub ctx: egui::Context,
}

impl nachtwacht_sequence::EndHooks for AppHooks {
    fn process_night(&self, night_dir: &Path, say: &mut dyn FnMut(&str)) -> Result<String, String> {
        let _ = self
            .tx
            .send(Msg::AutoBegin(tr!("na de sequencer").to_string()));
        self.ctx.request_repaint();
        let say = std::cell::RefCell::new(say);
        let res = crate::auto_page::process_folder(night_dir, &self.settings, false, |m| {
            (say.borrow_mut())(m);
            let _ = self.tx.send(Msg::AutoLine(m.to_string()));
            self.ctx.request_repaint();
        });
        let out = res
            .as_ref()
            .map(|r| r.subject.clone())
            .map_err(Clone::clone);
        let _ = self.tx.send(Msg::AutoDone(res.map(Box::new)));
        self.ctx.request_repaint();
        out
    }

    fn notify(&self, subject: &str, body: &str) -> Result<(), String> {
        nachtwacht_sequence::SettingsHooks::new(self.settings.clone()).notify(subject, body)
    }
}

// ───────────────────────────── Shared ─────────────────────────────

impl Shared {
    pub fn seq_load(&mut self) {
        if self.seq.loaded {
            return;
        }
        self.seq.loaded = true;
        self.seq.prefs = SeqPrefs::from_settings(&self.settings);
        let site = Site::from_settings(&self.settings);
        self.seq.date = NightTimes::date_for(&site, nachtwacht_core::clock::now());
        self.seq_refresh_list();
        let want = self.seq.store.dir.join(&self.seq.prefs.plan);
        let pick = if !self.seq.prefs.plan.is_empty() && want.is_file() {
            Some(want)
        } else {
            self.seq.list.first().map(|e| e.path.clone())
        };
        if let Some(p) = pick {
            self.seq_open(&p);
        }
    }

    fn seq_save_prefs(&mut self) {
        if self.seq.demo {
            return;
        }
        let prefs = self.seq.prefs.clone();
        prefs.store(&mut self.settings);
        let _ = self.settings.save();
    }

    pub fn seq_set_view(&mut self, v: View) {
        if self.seq.prefs.view != v {
            self.seq.prefs.view = v;
            self.seq_save_prefs();
        }
    }

    pub fn seq_refresh_list(&mut self) {
        self.seq.list = self.seq.store.list();
    }

    /// Open een plan uit de lijst (het huidige wordt eerst bewaard).
    pub fn seq_open(&mut self, path: &Path) {
        self.seq_flush();
        match NightPlan::load(path) {
            Ok(plan) => {
                self.seq.saved = plan.clone();
                self.seq.plan = plan;
                self.seq.path = Some(path.to_path_buf());
                self.seq.message = None;
                self.seq.dry = None;
                self.seq.dry_events.clear();
                self.seq.dry_error = None;
                self.seq.resume = None;
                self.seq.prefs.plan = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.seq_save_prefs();
            }
            Err(e) => self.seq.message = Some((e.to_string(), true)),
        }
    }

    /// Het plan is gewijzigd: straks bewaren en opnieuw controleren.
    pub fn seq_edited(&mut self) {
        self.seq.edited_at = Some(Instant::now());
    }

    /// Bewaar het plan nu, als er iets gewijzigd is.
    pub fn seq_flush(&mut self) {
        if !self.seq.dirty() || self.seq.demo {
            return;
        }
        let Some(path) = self.seq.path.clone() else {
            return;
        };
        match self.seq.plan.save(&path) {
            Ok(()) => {
                self.seq.saved = self.seq.plan.clone();
                if let Some(e) = self.seq.list.iter_mut().find(|e| e.path == path) {
                    e.blocks = self.seq.plan.blocks.len();
                }
            }
            Err(e) => self.seq.message = Some((e.to_string(), true)),
        }
    }

    fn seq_after_store(&mut self, r: Result<PathBuf, String>, ok: String) {
        match r {
            Ok(p) => {
                self.seq_refresh_list();
                self.seq_open(&p);
                self.seq.message = Some((ok, false));
            }
            Err(e) => self.seq.message = Some((e, true)),
        }
    }

    pub fn seq_new(&mut self) {
        self.seq_flush();
        let name = tr!("Nieuw plan").to_string();
        let r = self.seq.store.create(blank_plan(&name));
        self.seq_after_store(r, tr!("Nieuw plan gemaakt.").to_string());
    }

    pub fn seq_duplicate(&mut self) {
        self.seq_flush();
        let Some(p) = self.seq.path.clone() else {
            return;
        };
        let r = self.seq.store.duplicate(&p);
        self.seq_after_store(r, tr!("Kopie gemaakt.").to_string());
    }

    pub fn seq_rename(&mut self, name: &str) {
        self.seq_flush();
        let Some(p) = self.seq.path.clone() else {
            return;
        };
        let r = self.seq.store.rename(&p, name);
        self.seq_after_store(r, tr!("Hernoemd.").to_string());
    }

    pub fn seq_delete(&mut self) {
        let Some(p) = self.seq.path.take() else {
            return;
        };
        match self.seq.store.delete(&p) {
            Ok(()) => {
                self.seq.plan = NightPlan::default();
                self.seq.saved = NightPlan::default();
                self.seq.analysis = None;
                self.seq_refresh_list();
                if let Some(first) = self.seq.list.first().map(|e| e.path.clone()) {
                    self.seq_open(&first);
                }
                self.seq.message = Some((tr!("Plan verwijderd.").to_string(), false));
            }
            Err(e) => {
                self.seq.path = Some(p);
                self.seq.message = Some((e, true));
            }
        }
    }

    pub fn seq_import(&mut self) {
        let Some(f) = crate::files::pick_file(
            &self.seq.store.dir.display().to_string(),
            tr!("Nachtplan"),
            &[PLAN_EXTENSION, "json"],
        ) else {
            return;
        };
        self.seq_flush();
        let r = self.seq.store.import(Path::new(&f));
        self.seq_after_store(r, tr!("Plan geïmporteerd.").to_string());
    }

    pub fn seq_export(&mut self) {
        let name = file_stem_for(&self.seq.plan.name);
        let Some(to) = rfd::FileDialog::new()
            .add_filter(tr!("Nachtplan"), &[PLAN_EXTENSION])
            .set_file_name(format!("{name}.{PLAN_EXTENSION}"))
            .save_file()
        else {
            return;
        };
        self.seq.message = Some(match self.seq.plan.save(&to) {
            Ok(()) => (tr!("Bewaard als {a}", a = to.display().to_string()), false),
            Err(e) => (e.to_string(), true),
        });
    }

    /// De uitrusting voor de controle: wat bij Apparatuur gekozen is (niet of het nu
    /// verbonden is; dat is de controle vooraf).
    pub fn seq_equipment(&self) -> Equipment {
        let mut e = Equipment::from_settings(&self.settings);
        let sim_cam = self.devices.choices[crate::devices::idx(DeviceKind::Camera)]
            == DriverChoice::Sim
            || self.settings.data["apparatuur"]["camera"]["driver"].as_str() == Some("sim");
        e.has_solver = sim_cam || nachtwacht_solve::download::active_path().is_file();
        // de filters van het wiel zijn alleen bekend als het verbonden is
        if let Some(st) = self
            .devices
            .hub()
            .and_then(|h| h.snapshot().filter_wheel)
            .and_then(|v| v.status)
        {
            e.filter_wheel = true;
            e.filter_names = st.names;
        }
        e
    }

    /// Elk beeld, ook op een ander tabblad: berichten van de werkthreads, bewaren, controle
    /// opnieuw, en de lopende nacht volgen.
    pub fn seq_tick(&mut self, ctx: &egui::Context, on_page: bool) {
        if on_page {
            self.seq_load();
        }
        while let Ok(m) = self.seq.rx.try_recv() {
            match m {
                SeqMsg::Analysed(g, a) => {
                    if self.seq.analysing == Some(g) {
                        self.seq.analysing = None;
                    }
                    if g == self.seq.gen {
                        self.seq.analysis = Some(*a);
                    }
                }
                SeqMsg::DryEvent(e) => {
                    self.seq.dry_events.push(*e);
                    if self.seq.dry_events.len() > 4000 {
                        self.seq.dry_events.drain(..1000);
                    }
                }
                SeqMsg::DryDone(r) => {
                    self.seq.dry_running = false;
                    match r {
                        Ok(d) => self.seq.dry = Some(*d),
                        Err(e) => self.seq.dry_error = Some(e),
                    }
                }
                SeqMsg::Live(u) => {
                    if let Some(run) = self.seq.run.as_mut() {
                        run.live.apply(ctx, *u);
                    }
                }
                SeqMsg::Thumb(path, r) => {
                    if let Some(run) = self.seq.run.as_mut() {
                        if run.thumb_loading.as_ref() == Some(&path) {
                            run.thumb_loading = None;
                        }
                        if let Ok((w, h, px)) = r {
                            let img = egui::ColorImage::from_gray([w, h], &px);
                            let tex = ctx.load_texture(
                                "sequentie-laatste",
                                img,
                                egui::TextureOptions::LINEAR,
                            );
                            run.thumb = Some((path, tex, (w, h)));
                        }
                    }
                }
            }
        }
        if self.seq.loaded {
            // bewaren na een korte pauze in het typen
            if self
                .seq
                .edited_at
                .is_some_and(|t| t.elapsed() > Duration::from_millis(700))
            {
                self.seq.edited_at = None;
                self.seq_flush();
            }
            if on_page {
                self.seq_request_analysis(ctx);
            }
        }
        self.seq_follow(ctx, on_page);
        if self.seq.dry_running || self.seq.analysing.is_some() {
            ctx.request_repaint_after(Duration::from_millis(150));
        }
    }

    /// Controle en tijdlijn opnieuw (in een werkthread) als het plan of de datum veranderd is.
    fn seq_request_analysis(&mut self, ctx: &egui::Context) {
        let fresh = self
            .seq
            .analysis
            .as_ref()
            .is_some_and(|a| a.plan == self.seq.plan && a.date == self.seq.date);
        if fresh || self.seq.analysing.is_some() || self.seq.path.is_none() {
            return;
        }
        if self
            .seq
            .edited_at
            .is_some_and(|t| t.elapsed() < Duration::from_millis(250))
        {
            ctx.request_repaint_after(Duration::from_millis(260));
            return;
        }
        self.seq.gen += 1;
        let g = self.seq.gen;
        self.seq.analysing = Some(g);
        let plan = self.seq.plan.clone();
        let date = self.seq.date;
        let settings = self.settings.clone();
        let equip = self.seq_equipment();
        let demo = self.seq.demo;
        let tx = self.seq.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            // de demo rekent met een ruime schijf (de schermafbeelding hangt niet van de
            // machine af)
            let free = if demo {
                Some(2_000_000_000_000)
            } else {
                free_for(&plan, &settings)
            };
            let a = analyse_plan(plan, date, &settings, &equip, free);
            let _ = tx.send(SeqMsg::Analysed(g, Box::new(a)));
            ctx.request_repaint();
        });
    }

    /// Proefdraaien tegen de simulator (werkthread).
    pub fn seq_dry_run(&mut self, ctx: &egui::Context) {
        if self.seq.dry_running {
            return;
        }
        self.seq_flush();
        self.seq.dry_running = true;
        self.seq.dry = None;
        self.seq.dry_error = None;
        self.seq.dry_events.clear();
        let plan = self.seq.plan.clone();
        // de proef heeft dezelfde extra apparaten als de eigen opstelling
        let equip = self.seq_equipment();
        let o = SimOptions {
            site: Site::from_settings(&self.settings),
            night: Some(self.seq.date),
            flat_panel: equip.flat_panel,
            rotator: equip.rotator,
            ..SimOptions::default()
        };
        let tx = self.seq.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let c2 = ctx.clone();
            let mut last = Instant::now();
            let r = nachtwacht_sequence::dry_run(&plan, &o, |e| {
                let _ = tx2.send(SeqMsg::DryEvent(Box::new(e.clone())));
                if last.elapsed() > Duration::from_millis(100) {
                    last = Instant::now();
                    c2.request_repaint();
                }
            });
            let msg = r.map(|rep| {
                // de proefmap is tijdelijk
                if let Some(d) = &rep.night_dir {
                    if let Some(root) = d.parent() {
                        if root
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().starts_with("nightgazer-proef"))
                        {
                            let _ = std::fs::remove_dir_all(root);
                        }
                    }
                }
                Box::new(DryResult {
                    outcome: rep.outcome.clone(),
                    frames: rep
                        .events
                        .iter()
                        .filter_map(|e| match &e.kind {
                            EventKind::FrameSaved(r) => Some((**r).clone()),
                            _ => None,
                        })
                        .collect(),
                    events: rep.events,
                    blocks: rep.snapshot.blocks.clone(),
                    frames_saved: rep.snapshot.frames_saved,
                    frames_retaken: rep.snapshot.frames_retaken,
                    wall_s: rep.wall.as_secs_f64(),
                })
            });
            let _ = tx.send(SeqMsg::DryDone(msg));
            ctx.request_repaint();
        });
    }

    /// Wat er bij Apparatuur verbonden is.
    pub fn seq_have(&self) -> Have {
        let d = &self.devices;
        let name = |k: DeviceKind| {
            d.snap
                .state(k)
                .and_then(|s| s.info.as_ref())
                .map(|i| i.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| crate::devices::kind_name(k).to_string())
        };
        Have {
            mount: d.connected(DeviceKind::Mount),
            camera: d.connected(DeviceKind::Camera),
            guider: d.guide.connected(),
            catalogue: self.solve_uses_sim() || nachtwacht_solve::download::active_path().is_file(),
            mount_name: name(DeviceKind::Mount),
            camera_name: name(DeviceKind::Camera),
        }
    }

    /// De nachtmap en het checkpoint van vannacht voor het gekozen plan: (opnames, laatst
    /// bijgewerkt). Eens per vijf seconden opnieuw gelezen.
    pub fn seq_resume_info(&mut self) -> Option<(usize, DateTime<Utc>)> {
        if let Some((t, v)) = &self.seq.resume {
            if t.elapsed() < Duration::from_secs(5) {
                return *v;
            }
        }
        let site = Site::from_settings(&self.settings);
        let date = NightTimes::date_for(&site, nachtwacht_core::clock::now());
        let opts = StartOptions::from_settings(&self.settings);
        let dir = engine::night_dir(&self.seq.plan, &opts, date);
        let v = Checkpoint::load_for(&self.seq.plan, date, &dir)
            .filter(|cp| !cp.complete)
            .map(|cp| {
                let n: usize = cp.blocks.iter().map(|b| b.frames()).sum::<usize>()
                    + cp.darks.iter().map(|d| d.files.len()).sum::<usize>();
                (
                    n,
                    cp.updated
                        .or(cp.started)
                        .unwrap_or_else(nachtwacht_core::clock::now),
                )
            });
        self.seq.resume = Some((Instant::now(), v));
        v
    }

    /// Start (of hervat) de nacht met de apparatuur van Apparatuur.
    pub fn seq_start(&mut self, ctx: &egui::Context, mode: ResumeMode) {
        if self.seq.running() {
            return;
        }
        self.seq_flush();
        let Some(hub) = self.devices.hub().cloned() else {
            self.seq.message = Some((
                tr!("Verbind eerst de camera en montering bij Apparatuur.").to_string(),
                true,
            ));
            return;
        };
        let plan = self.seq.plan.clone();
        let mut rig = Rig::new(hub).with_settings(&self.settings);
        rig.optics = self.solve_optics();
        if self.devices.guide.connected() {
            rig.guider = self.devices.guide.guider.clone();
        }
        if Needs::of(&plan).centre {
            match self.solve_service() {
                Ok(s) => rig.solver = Some(s),
                Err(e) => self.dev_hub().log(
                    None,
                    nachtwacht_devices::manager::EventLevel::Warn,
                    tr!("Sequencer: niet centreren ({e})", e = e),
                ),
            }
        }
        rig.hooks = Arc::new(AppHooks {
            settings: self.settings.clone(),
            tx: self.tx.clone(),
            ctx: ctx.clone(),
        });
        let site = rig.site.clone();
        let date = NightTimes::date_for(&site, nachtwacht_core::clock::now());
        let mut opts = StartOptions::from_settings(&self.settings);
        opts.night = Some(date);
        opts.resume = mode;
        opts.unattended = Some(plan.options.unattended);
        let offset = NightTimes::compute(&site, date, plan.options.utc_offset_min).utc_offset_min;
        let engine = Arc::new(Engine::start(plan.clone(), rig, opts));
        self.seq.run = Some(RunCtx::new(engine, plan, offset, None));
        self.seq.resume = None;
        self.seq_set_view(View::Run);
    }

    /// Volg de lopende nacht: gebeurtenissen, toestand, voorbeeld van de laatste opname.
    fn seq_follow(&mut self, ctx: &egui::Context, on_page: bool) {
        let tx = self.seq.tx.clone();
        let Some(run) = self.seq.run.as_mut() else {
            return;
        };
        let new = run.engine.events_since(run.seen);
        for e in new {
            run.seen = e.seq;
            if let EventKind::FrameSaved(r) = &e.kind {
                run.frames.push((**r).clone());
                // goede lights gaan meteen naar de live stapel van dit doel
                if r.kind == nachtwacht_sequence::model::FrameKind::Light
                    && !r.retaken
                    && !r.clouded
                {
                    if let Some(path) = r.paths.first() {
                        let jtx = run
                            .live_tx
                            .get_or_insert_with(|| live::spawn(tx.clone(), ctx.clone()));
                        // voor schermafdrukken: opnamen uit een eigen map in plaats van de
                        // kleine beelden van de simulator
                        let path = match &run.live_demo {
                            Some(files) if !files.is_empty() => {
                                run.live_sent += 1;
                                files[(run.live_sent - 1) % files.len()].clone()
                            }
                            _ => path.clone(),
                        };
                        let _ = jtx.send(live::Job {
                            key: format!("{} {} · {}", r.target, r.field, r.set),
                            path,
                            exposure_s: r.exposure_s,
                        });
                    }
                }
            }
            run.events.push(e);
        }
        if run.events.len() > 20_000 {
            run.events.drain(..5_000);
        }
        run.snap = run.engine.snapshot();
        // voorbeeld van de laatste opname (werkthread)
        if let Some(path) = run.snap.last_frame.as_ref().and_then(|f| f.paths.first()) {
            let have = run.thumb.as_ref().is_some_and(|t| &t.0 == path);
            if !have && run.thumb_loading.is_none() {
                run.thumb_loading = Some(path.clone());
                let p = path.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let r = thumbnail(&p, 420);
                    let _ = tx.send(SeqMsg::Thumb(p, r));
                    ctx.request_repaint();
                });
            }
        }
        // demo: eerst snel (grafieken vol), daarna in een rustig tempo
        if let Some(d) = &run.demo {
            if d.hold.contains(&run.snap.state) {
                d.pace.store(d.hold_ms, Ordering::Relaxed);
            } else if run.snap.frames_saved >= d.slow_after {
                d.pace.store(d.slow_ms, Ordering::Relaxed);
            }
        }
        if run.running() {
            ctx.request_repaint_after(Duration::from_millis(if on_page { 200 } else { 700 }));
        }
        // afsluiten na het stoppen
        if self.seq.closing.is_some() && !self.seq.running() {
            self.seq.closing = None;
            self.seq.close_asked = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Kort voor de bovenbalk: tekst, kleur en uitleg; `None` als er geen nacht is.
    pub fn seq_chip(&self, p: &Palette) -> Option<(String, Color32, String)> {
        let run = self.seq.run.as_ref()?;
        let s = &run.snap;
        let (col, text) = match (&s.outcome, s.state) {
            (Some(Outcome::Completed | Outcome::Stopped), _) => (p.good, tr!("klaar").to_string()),
            (Some(_), _) => (p.critical, tr!("gestopt").to_string()),
            (None, RunState::Paused | RunState::WaitingForUser) => {
                (p.warning, s.state.label().to_string())
            }
            (None, RunState::Flipping | RunState::WaitingForFlip) => {
                (p.flip, tr!("flip").to_string())
            }
            (None, _) => {
                let t = match (&s.target, s.frame) {
                    (Some(t), Some((i, n))) => format!("{t} {i}/{n}"),
                    (Some(t), None) => t.clone(),
                    _ => s.state.label().to_string(),
                };
                (p.good, t)
            }
        };
        let tip = tr!(
            "Sequentie {a}: {b}. Klik voor het tabblad Sequentie.",
            a = run.plan.name.clone(),
            b = s.state.label()
        );
        Some((text, col, tip))
    }

    /// Wat een herstart (update) of de automatische verwerking nu zou storen.
    pub fn seq_busy(&self) -> Option<String> {
        if self.seq.running() {
            Some(tr!("Er loopt een sequentie.").to_string())
        } else if self.seq.dry_running {
            Some(tr!("Er wordt proefgedraaid.").to_string())
        } else {
            None
        }
    }

    /// Testhaak `NACHTWACHT_SEQ_DEMO` (zie `docs/nightgazer/ontwikkelen.md`): een demoplan
    /// met twee doelen en, afhankelijk van de waarde, de controle, een proefnacht of een
    /// nacht tegen de simulator. Niets wordt bewaard.
    pub fn seq_env_hook(&mut self, ctx: &egui::Context) {
        let Ok(how) = std::env::var("NACHTWACHT_SEQ_DEMO") else {
            return;
        };
        self.seq_demo(ctx, &how);
    }

    pub fn seq_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.seq.loaded = true;
        self.seq.demo = true;
        // de controle rekent met een camera en montering op de simulator
        let a = self.settings.section_mut("apparatuur");
        if !a.is_object() {
            *a = json!({});
        }
        a["camera"] = json!({"driver": "sim"});
        a["montering"] = json!({"driver": "sim"});
        let site = Site::from_settings(&self.settings);
        let date = NightTimes::date_for(&site, nachtwacht_core::clock::now());
        self.seq.date = date;
        let plan = demo_plan(how, &site, date);
        // een lijstje plannen om te tonen (niet op schijf)
        let entry = |name: &str, n: usize| PlanEntry {
            path: PathBuf::from(format!("{name}.{PLAN_EXTENSION}")),
            name: name.to_string(),
            blocks: n,
        };
        self.seq.list = vec![
            entry(&plan.name, plan.blocks.len()),
            entry(tr!("Maan en planeten"), 1),
            entry(tr!("Mozaïek Cygnus"), 1),
        ];
        self.seq.path = Some(self.seq.list[0].path.clone());
        self.seq.plan = plan.clone();
        self.seq.saved = plan.clone();
        let view = match how {
            "controle" | "proef" => View::Check,
            "loopt" | "flip" | "prompt" | "klaar" | "autofocus" => View::Run,
            _ => View::Plan,
        };
        self.seq.prefs.view = view;
        if how == "proef" {
            self.seq_dry_run(ctx);
        }
        if matches!(how, "loopt" | "flip" | "prompt" | "klaar" | "autofocus") {
            if let Err(e) = self.seq_demo_run(ctx, how, plan, &site, date) {
                self.seq.message = Some((e, true));
            }
        }
    }

    fn seq_demo_run(
        &mut self,
        _ctx: &egui::Context,
        how: &str,
        plan: NightPlan,
        site: &Site,
        date: NaiveDate,
    ) -> Result<(), String> {
        let night = NightTimes::compute(site, date, plan.options.utc_offset_min);
        let dusk = night
            .astro_dusk
            .unwrap_or(night.sunset + chrono::Duration::hours(2));
        // het begin van de gesimuleerde klok
        let start = match how {
            // kort voor de meridiaan van het eerste doel
            "flip" => {
                let b = &plan.blocks[0].target;
                site.next_meridian(b.ra_h, b.dec_deg, dusk) - chrono::Duration::minutes(40)
            }
            // midden in de nacht: een paar korte opnames en dan de darks (met de vraag)
            "prompt" => dusk + chrono::Duration::hours(4),
            _ => dusk - chrono::Duration::minutes(5),
        };
        let o = SimOptions {
            site: site.clone(),
            night: Some(date),
            answer_prompts: false,
            pointing_error_arcmin: (6.0, -4.0),
            focuser: plan.options.autofocus.active(),
            temp_drift_c_per_h: if how == "autofocus" { -1.5 } else { 0.0 },
            ..SimOptions::default()
        };
        let sim = SimRig::new(&o, start)?;
        if o.focuser {
            // onscherp beginnen: de eerste autofocus heeft iets te doen
            sim.world.set_realistic_defocus(true, 0.3);
        }
        let pace = Arc::new(AtomicU64::new(2));
        let mut rig = sim.rig.clone();
        rig.clock = Arc::new(PacedClock {
            inner: nachtwacht_sequence::SimNightClock {
                jump_s: 10.0,
                ..nachtwacht_sequence::SimNightClock::new(sim.world.clone())
            },
            pace_ms: pace.clone(),
        });
        let root = std::env::temp_dir().join(format!("nightgazer-demo-{}", std::process::id()));
        let opts = StartOptions {
            night: Some(date),
            unattended: Some(false),
            ..StartOptions::new(root)
        };
        let offset = night.utc_offset_min;
        let (slow_after, slow_ms) = match how {
            "loopt" => (28, 140),
            "autofocus" => (u32::MAX, 120),
            "flip" => (6, 260),
            "prompt" => (u32::MAX, 2),
            _ => (u32::MAX, 2),
        };
        let engine = Arc::new(Engine::start(plan.clone(), rig, opts));
        self.seq.run = Some(RunCtx::new(
            engine,
            plan,
            offset,
            Some(Demo {
                _rig: sim,
                pace,
                slow_after,
                slow_ms,
                hold: match how {
                    "flip" => &[RunState::Flipping, RunState::WaitingForFlip],
                    "prompt" => &[RunState::WaitingForUser],
                    "autofocus" => &[RunState::Autofocus],
                    _ => &[],
                },
                hold_ms: match how {
                    "prompt" => 1000,
                    "autofocus" => 300,
                    _ => 2500,
                },
            }),
        ));
        Ok(())
    }
}

impl RunCtx {
    fn new(engine: Arc<Engine>, plan: NightPlan, offset_min: i32, demo: Option<Demo>) -> Self {
        Self {
            snap: engine.snapshot(),
            engine,
            plan,
            events: Vec::new(),
            seen: 0,
            frames: Vec::new(),
            offset_min,
            started: Instant::now(),
            thumb: None,
            thumb_loading: None,
            live: Default::default(),
            live_tx: None,
            live_demo: std::env::var_os("NACHTWACHT_SEQ_LIVE")
                .map(PathBuf::from)
                .filter(|d| d.is_dir())
                .map(|d| {
                    let mut f: Vec<PathBuf> = std::fs::read_dir(d)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|x| x == "fits"))
                        .collect();
                    f.sort();
                    f
                }),
            live_sent: 0,
            // voor schermafdrukken: meteen de live stapel tonen
            show_live: std::env::var_os("NACHTWACHT_SEQ_LIVE").is_some(),
            demo,
            confirm_stop: false,
            confirm_skip: false,
        }
    }
}

/// Het demoplan: M42 en de Rozetnevel met een paar sets, darks en verwerking.
fn demo_plan(how: &str, site: &Site, date: NaiveDate) -> NightPlan {
    use nachtwacht_sequence::model::*;
    let eq = Equipment::simulator();
    let find = |n: &str| {
        nachtwacht_core::catalog::search(n, 1)
            .into_iter()
            .next()
            .map(|f| (f.target.name.clone(), f.target.ra_h, f.target.dec_d))
            .unwrap_or((n.to_string(), 5.588, -5.39))
    };
    let (n1, r1, d1) = find("M42");
    let (n2, r2, d2) = find("NGC 2244");
    let mut m42 = TargetBlock::new(Target::new(&n1, r1, d1))
        .set(
            CaptureSet::lights(180.0, 30)
                .iso(800)
                .save(eq.default_save()),
        )
        .set(
            CaptureSet::lights(15.0, 20)
                .iso(800)
                .save(eq.default_save()),
        )
        .start(Conditions {
            min_altitude_deg: Some(25.0),
            ..Conditions::default()
        })
        .stop(Conditions {
            until: Some(TimePoint::clock("01:30")),
            ..Conditions::default()
        });
    m42.options.dither_every = Some(2);
    let mut rozet = TargetBlock::new(Target {
        framing: Some("Rozetnevel".into()),
        camera_angle_deg: Some(90.0),
        ..Target::new(&n2, r2, d2)
    })
    .set(
        CaptureSet::lights(300.0, 40)
            .iso(1600)
            .save(eq.default_save()),
    )
    .start(Conditions {
        min_altitude_deg: Some(30.0),
        moon: Some(MoonRule::MinSeparation { min_deg: 40.0 }),
        ..Conditions::default()
    })
    .stop(Conditions {
        max_integration_min: Some(180.0),
        ..Conditions::default()
    });
    rozet.options.drift = Some(DriftCheck {
        every_frames: 10,
        max_arcsec: 60.0,
    });
    let mut plan = NightPlan::builder(tr!("Winter: Orion en Rozet"))
        .block(m42)
        .block(rozet)
        .end(EndActions {
            darks: Some(DarkSession {
                per_combination: 15,
                ..DarkSession::default()
            }),
            process: true,
            notify_mail: true,
            ..EndActions::default()
        })
        .build();
    plan.note = tr!("M42 kort en lang (HDR), daarna de Rozet tot drie uur integratie.").to_string();
    match how {
        // korte nachten voor de demo's die naar het eind toe werken
        "klaar" | "prompt" => {
            plan.blocks[0].sets[0].count = 6;
            plan.blocks[0].sets[1].count = 4;
            plan.blocks[1].sets[0].count = 5;
            plan.blocks[0].stop.until = None;
            plan.blocks[1].start.moon = None;
            if let Some(d) = plan.end.darks.as_mut() {
                d.per_combination = 3;
            }
            if how == "prompt" {
                plan.blocks.truncate(1);
                plan.blocks[0].sets.remove(0);
                plan.blocks[0].sets[0].count = 3;
                plan.end.process = false;
                plan.end.notify_mail = false;
            }
        }
        "flip" => {
            plan.blocks[0].stop.until = None;
            plan.blocks[0].sets[0].count = 40;
        }
        // scherpstellen: bij het begin van elk doel, elke 8 lights, bij 1 °C en bij 15 % HFR
        "autofocus" | "scherpstellen" => {
            plan.options.autofocus = AutofocusPlan {
                enabled: true,
                every_frames: Some(8),
                every_minutes: Some(60.0),
                temp_compensation: true,
                ..AutofocusPlan::default()
            };
            plan.blocks[0].sets[0].exposure_s = 30.0;
        }
        _ => {}
    }
    let _ = (site, date);
    plan
}

/// De controle, de tijdlijn en de voorgestelde volgorde (werkthread).
/// Vrije ruimte in de uitvoermap van het plan.
pub fn free_for(plan: &NightPlan, settings: &Settings) -> Option<u64> {
    let opts = StartOptions::from_settings(settings);
    let root = plan
        .options
        .output_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or(opts.output_root);
    nachtwacht_sequence::clock::free_bytes(&root)
}

/// De controle en de tijdlijn van een plan (werkthread). `free`: vrije schijfruimte.
pub fn analyse_plan(
    plan: NightPlan,
    date: NaiveDate,
    settings: &Settings,
    equip: &Equipment,
    free: Option<u64>,
) -> Analysis {
    let site = Site::from_settings(settings);
    let forecast = planner::cached_forecast(&site);
    let night_dir =
        nachtwacht_sequence::night_dir(&plan, &StartOptions::from_settings(settings), date);
    let earlier = planner::earlier_integration(&plan, &night_dir);
    let report = planner::analyse_with(
        &plan,
        &site,
        date,
        equip,
        free,
        forecast.as_deref(),
        &earlier,
    );
    let order = planner::suggest_order(&plan, &site, date);
    let night = NightTimes::compute(&site, date, plan.options.utc_offset_min);
    let mut times = Vec::new();
    let mut t = night.sunset;
    while t <= night.sunrise {
        times.push(t);
        t += chrono::Duration::minutes(5);
    }
    let moon_alt = times.iter().map(|t| site.moon(0.0, 0.0, *t).0).collect();
    let mid = night.sunset + (night.sunrise - night.sunset) / 2;
    let moon_illum = nachtwacht_core::ephem::moon_phase(mid).0;
    let def = plan.options.min_altitude_deg;
    let targets = plan
        .blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.enabled)
        .map(|(i, b)| {
            let f = &b.target.fields()[0];
            let own = b.start.min_altitude_deg.or(Some(def));
            let (alt, limit) = times
                .iter()
                .map(|t| {
                    let (alt, az) = site.alt_az(f.ra_h, f.dec_deg, *t);
                    (alt, site.limit_at(az, own, b.start.above_horizon))
                })
                .unzip();
            Curve {
                block: i,
                name: if b.target.name.is_empty() {
                    tr!("Doel {n}", n = i + 1)
                } else {
                    b.target.name.clone()
                },
                alt,
                limit,
            }
        })
        .collect();
    Analysis {
        plan,
        date,
        report,
        timeline: Timeline {
            night,
            times,
            moon_alt,
            moon_illum,
            targets,
        },
        order,
    }
}

/// Een klein grijs voorbeeld van een opname (FITS of CR2): een Bayer-beeld per 2×2 samen,
/// verkleind tot hoogstens `side` pixels en automatisch gestrekt. Werkthread.
pub fn thumbnail(path: &Path, side: usize) -> Result<(usize, usize, Vec<u8>), String> {
    use nachtwacht_imaging::stretch::{auto_stf, StfLut};
    let (img, h) = nachtwacht_imaging::fits::read(path).map_err(|e| e.to_string())?;
    let (w0, h0) = (img.width, img.height);
    if w0 < 2 || h0 < 2 {
        return Err(tr!("Het beeld is onvolledig").to_string());
    }
    let bayer = img.channels == 1 && h.get("BAYERPAT").is_some();
    // grijs, een waarde per pixel (Bayer: per 2×2)
    let (gw, gh, gray): (usize, usize, Vec<f32>) = if bayer {
        let (w, hh) = (w0 / 2, h0 / 2);
        let d = &img.data;
        let mut g = Vec::with_capacity(w * hh);
        for y in 0..hh {
            for x in 0..w {
                let i = 2 * y * w0 + 2 * x;
                g.push((d[i] + d[i + 1] + d[i + w0] + d[i + w0 + 1]) / 4.0);
            }
        }
        (w, hh, g)
    } else if img.channels >= 3 {
        let n = w0 * h0;
        let g = (0..n)
            .map(|i| (img.data[i] + img.data[n + i] + img.data[2 * n + i]) / 3.0)
            .collect();
        (w0, h0, g)
    } else {
        (w0, h0, img.data[..w0 * h0].to_vec())
    };
    let k = gw.max(gh).div_ceil(side.max(1)).max(1);
    let (w, hh) = ((gw / k).max(1), (gh / k).max(1));
    let mut small = vec![0f32; w * hh];
    for y in 0..hh {
        for x in 0..w {
            let mut s = 0.0;
            for dy in 0..k {
                let row = (y * k + dy) * gw;
                for dx in 0..k {
                    s += gray[row + x * k + dx];
                }
            }
            small[y * w + x] = s / (k * k) as f32;
        }
    }
    let lut = StfLut::new(auto_stf(&small, -2.8, 0.25));
    let px = small
        .iter()
        .map(|v| (lut.get(*v).clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
        .collect();
    Ok((w, hh, px))
}

// ───────────────────────────── Scherm ─────────────────────────────

pub fn show(ui: &mut egui::Ui, p: &Palette, sh: &mut Shared) {
    sh.seq_load();
    let running = sh.seq.running();
    let sub = match &sh.seq.run {
        Some(r) if running => tr!(
            "De nacht loopt: {a} · {b}",
            a = r.plan.name.clone(),
            b = r.snap.state.label()
        ),
        _ => tr!("Een hele nacht onbemand opnemen: plan, controle en de nacht zelf").to_string(),
    };
    page_header(ui, p, tr!("Sequentie"), &sub);
    // keuze van het deel, met rechts de status van het plan
    ui.horizontal(|ui| {
        let mut v = sh.seq.prefs.view;
        for (view, label) in [
            (View::Plan, tr!("Plan")),
            (View::Check, tr!("Controle en tijdlijn")),
            (View::Run, tr!("Nacht")),
        ] {
            if segment(ui, p, label, v == view) {
                v = view;
            }
        }
        if v != sh.seq.prefs.view {
            sh.seq_set_view(v);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some((text, col, _)) = sh.seq_chip(p) {
                crate::devices::chip(ui, p, &text, col);
            } else if sh.seq.path.is_some() {
                let (t, c) = match &sh.seq.analysis {
                    Some(a) if a.plan == sh.seq.plan => {
                        let e = a.report.errors().count();
                        if e > 0 {
                            (tr!("{n} fout(en)", n = e), p.critical)
                        } else {
                            (tr!("plan in orde").to_string(), p.good)
                        }
                    }
                    _ => (tr!("controleren…").to_string(), p.faint),
                };
                crate::devices::chip(ui, p, &t, c);
                ui.label(
                    egui::RichText::new(&sh.seq.plan.name)
                        .color(p.muted)
                        .size(12.5),
                );
            }
        });
    });
    ui.add_space(10.0);
    if let Some((m, err)) = sh.seq.message.clone() {
        ui.horizontal(|ui| {
            dot(ui, if err { p.critical } else { p.good });
            ui.label(egui::RichText::new(m).color(if err { p.critical } else { p.muted }));
            if crate::widgets::compact(ui, "×").clicked() {
                sh.seq.message = None;
            }
        });
        ui.add_space(4.0);
    }
    match sh.seq.prefs.view {
        View::Plan => editor::show(ui, p, sh),
        View::Check => check::show(ui, p, sh),
        View::Run => run::show(ui, p, sh),
    }
}

/// Een knop in de keuzebalk bovenaan: actief met een accentstreep eronder.
pub fn segment(ui: &mut egui::Ui, p: &Palette, text: &str, on: bool) -> bool {
    let b = egui::Button::new(egui::RichText::new(text).size(13.5).color(if on {
        p.ink
    } else {
        p.muted
    }))
    .fill(if on { p.surface2 } else { Color32::TRANSPARENT })
    .stroke(egui::Stroke::new(
        1.0,
        if on { p.border } else { Color32::TRANSPARENT },
    ))
    .corner_radius(egui::CornerRadius::same(6))
    .min_size(egui::vec2(0.0, 30.0));
    let r = ui.add(b);
    if on {
        let y = r.rect.bottom() - 1.0;
        ui.painter().line_segment(
            [
                egui::pos2(r.rect.left() + 10.0, y),
                egui::pos2(r.rect.right() - 10.0, y),
            ],
            egui::Stroke::new(2.0, p.accent),
        );
    }
    r.clicked()
}

// ───────────────────────────── Tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_sequence::model::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "ng-seq-app-{name}-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn plan_with(name: &str, n: usize) -> NightPlan {
        let mut p = blank_plan(name);
        for i in 0..n {
            p.blocks.push(new_block(
                Target::new(&format!("Doel {i}"), 5.0 + i as f64, 10.0),
                &Equipment::simulator(),
            ));
        }
        p
    }

    #[test]
    fn plan_list_new_duplicate_rename_delete_import() {
        let dir = tmp("lijst");
        let store = PlanStore::new(&dir);
        assert!(store.list().is_empty());
        let a = store.create(plan_with("Winter", 2)).unwrap();
        assert_eq!(a, dir.join("Winter.ngseq"));
        // dezelfde naam nog eens: een vrije naam
        let b = store.create(plan_with("Winter", 1)).unwrap();
        assert_eq!(b, dir.join("Winter 2.ngseq"));
        assert_eq!(NightPlan::load(&b).unwrap().name, "Winter 2");
        let c = store.duplicate(&a).unwrap();
        let cp = NightPlan::load(&c).unwrap();
        assert_eq!(cp.name, "Winter (kopie)");
        assert_eq!(cp.blocks.len(), 2);
        let names: Vec<String> = store.list().into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["Winter", "Winter (kopie)", "Winter 2"]);
        // hernoemen: nieuw bestand, oude weg, naam in het plan mee
        let r = store.rename(&b, "Lente: M51/M101").unwrap();
        assert_eq!(r, dir.join("Lente- M51-M101.ngseq"));
        assert!(!b.exists());
        assert_eq!(NightPlan::load(&r).unwrap().name, "Lente: M51/M101");
        assert!(store.rename(&r, "Winter").is_err(), "naam bestaat al");
        assert!(store.rename(&r, "  ").is_err());
        // alleen hoofdletters anders: zelfde bestand (Windows)
        let r2 = store.rename(&a, "winter").unwrap();
        assert_eq!(NightPlan::load(&r2).unwrap().name, "winter");
        store.delete(&c).unwrap();
        assert_eq!(store.list().len(), 2);
        // importeren: een oud plan van elders, omgezet en onder een vrije naam
        let ext = tmp("extern").join("oud.ngseq");
        std::fs::write(
            &ext,
            r#"{"naam": "winter", "doelen": [{"doel": {"naam": "M42", "ra_uur": 5.6, "dec_graden": -5.4},
                 "opnames": [{"belichting_s": 60, "aantal": 5}]}]}"#,
        )
        .unwrap();
        let imp = store.import(&ext).unwrap();
        let ip = NightPlan::load(&imp).unwrap();
        assert_eq!(ip.blocks[0].sets[0].count, 5);
        assert_ne!(imp, r2, "niet over het bestaande plan heen");
        // een kapot bestand staat in de lijst (om te verwijderen) en importeren weigert
        std::fs::write(dir.join("kapot.ngseq"), "{ niet").unwrap();
        assert!(store.list().iter().any(|e| e.name == "kapot"));
        assert!(store.import(&dir.join("kapot.ngseq")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_names_are_safe_on_windows() {
        assert_eq!(file_stem_for("M31 / M33?"), "M31 - M33-");
        assert_eq!(file_stem_for("  ...  "), "plan");
        assert_eq!(file_stem_for("Orion: M42"), "Orion- M42");
    }

    fn have_all() -> Have {
        Have {
            mount: true,
            camera: true,
            guider: true,
            catalogue: true,
            mount_name: "CEM25P".into(),
            camera_name: "Canon EOS 6D".into(),
        }
    }

    fn state(items: &[PreItem], label: &str) -> PreState {
        items.iter().find(|i| i.label == label).unwrap().state
    }

    #[test]
    fn preflight_lists_what_is_missing() {
        let plan = plan_with("p", 1);
        let all = preflight(&plan, &have_all());
        assert!(all.iter().all(|i| i.state == PreState::Ok));
        assert!(can_start(&all, true));
        assert!(
            !can_start(&all, false),
            "fouten in het plan houden de start tegen"
        );
        // zonder camera of montering: niet starten
        let no_cam = preflight(
            &plan,
            &Have {
                camera: false,
                ..have_all()
            },
        );
        assert_eq!(state(&no_cam, "Camera"), PreState::Block);
        assert!(!can_start(&no_cam, true));
        let no_mount = preflight(
            &plan,
            &Have {
                mount: false,
                ..have_all()
            },
        );
        assert_eq!(state(&no_mount, "Montering"), PreState::Block);
        // zonder PHD2 en catalogus: wel starten, met een waarschuwing
        let bare = preflight(
            &plan,
            &Have {
                guider: false,
                catalogue: false,
                ..have_all()
            },
        );
        assert_eq!(state(&bare, "PHD2"), PreState::Warn);
        assert_eq!(state(&bare, "Sterrencatalogus"), PreState::Warn);
        assert!(can_start(&bare, true));
        // een plan dat niet richt, geleidt of centreert heeft ze niet nodig
        let mut simple = plan.clone();
        simple.blocks[0].options.slew = false;
        simple.blocks[0].options.guide = false;
        simple.blocks[0].options.centre = false;
        simple.blocks[0].options.recentre_after_flip = false;
        simple.options.flip.enabled = false;
        let s = preflight(
            &simple,
            &Have {
                mount: false,
                guider: false,
                catalogue: false,
                ..have_all()
            },
        );
        assert_eq!(state(&s, "Montering"), PreState::NotNeeded);
        assert_eq!(state(&s, "PHD2"), PreState::NotNeeded);
        assert_eq!(state(&s, "Sterrencatalogus"), PreState::NotNeeded);
        assert!(can_start(&s, true));
    }

    #[test]
    fn settings_round_trip() {
        let mut s = Settings::load(tmp("inst").join("settings.json"));
        assert_eq!(SeqPrefs::from_settings(&s), SeqPrefs::default());
        let p = SeqPrefs {
            plan: "Winter.ngseq".into(),
            view: View::Check,
            log_filter: 2,
        };
        p.store(&mut s);
        s.save().unwrap();
        let back = Settings::load(&s.path);
        assert_eq!(SeqPrefs::from_settings(&back), p);
        // andere sleutels in de sectie blijven staan
        let mut s2 = back;
        s2.section_mut("sequentie")["eigen"] = json!(1);
        p.store(&mut s2);
        assert_eq!(s2.data["sequentie"]["eigen"], json!(1));
        for v in [View::Plan, View::Check, View::Run] {
            assert_eq!(View::from_key(v.key()), Some(v));
        }
    }

    #[test]
    fn new_sets_use_the_format_for_the_camera() {
        let canon = Equipment::simulator();
        assert_eq!(new_set(&canon).save, SaveFormat::Both);
        assert_eq!(new_set(&canon).iso, Some(800));
        let astro = Equipment {
            dslr: false,
            ..Equipment::simulator()
        };
        let s = new_set(&astro);
        assert_eq!(s.save, SaveFormat::Fits);
        assert!(s.iso.is_none() && s.gain.is_some());
    }

    fn ev(seq: u64, min: i64, kind: EventKind, text: &str) -> SeqEvent {
        SeqEvent {
            seq,
            time: nachtwacht_core::clock::now() + chrono::Duration::minutes(min),
            level: Level::Info,
            kind,
            text: text.into(),
        }
    }

    fn frame(set: &str, retaken: bool) -> EventKind {
        EventKind::FrameSaved(Box::new(FrameRecord {
            block: Some(0),
            target: "M42".into(),
            field: String::new(),
            set: set.into(),
            kind: FrameKind::Light,
            index: 1,
            of: 3,
            paths: vec![],
            start: nachtwacht_core::clock::now(),
            exposure_s: 180.0,
            hfr_px: Some(2.0),
            stars: 100,
            background_adu: 1000,
            guide_rms: Some(0.8),
            rms_in_pixels: false,
            guiding_lost: false,
            unsettled: false,
            retaken,
            clouded: false,
            pier_side: None,
        }))
    }

    #[test]
    fn the_course_of_a_night_is_condensed() {
        use nachtwacht_sequence::engine::Step;
        let events = vec![
            ev(1, 0, EventKind::StepStarted(Step::Slew), "Richten op M42"),
            ev(2, 1, EventKind::State(RunState::Exposing), "x"),
            ev(3, 2, frame("LIGHT_180s", false), "1"),
            ev(4, 3, EventKind::StepStarted(Step::Dither), "dither"),
            ev(5, 4, frame("LIGHT_180s", true), "2"),
            ev(6, 5, frame("LIGHT_180s", false), "3"),
            ev(7, 6, frame("LIGHT_15s", false), "4"),
            ev(8, 7, EventKind::StepStarted(Step::Flip), "Meridian flip"),
        ];
        let rows = condense(&events);
        let texts: Vec<&str> = rows.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Richten op M42",
                "3 × LIGHT_180s (M42), 1 overgedaan",
                "1 × LIGHT_15s (M42)",
                "Meridian flip"
            ]
        );
        assert_eq!(rows[1].level, Level::Warn);
        assert!(rows[1].until.is_some() && rows[2].until.is_none());
        // logboekfilter en tekst
        let mut warn = ev(9, 8, EventKind::Message, "Geleiden weggevallen");
        warn.level = Level::Warn;
        assert!(log_match(&warn, 1, "geleiden"));
        assert!(!log_match(&warn, 2, ""));
        assert!(
            !log_match(&events[1], 0, ""),
            "toestanden niet in het logboek"
        );
        let t = log_text(&[warn], 60, 0, "");
        assert!(t.contains("! Geleiden weggevallen"), "{t}");
    }
}
