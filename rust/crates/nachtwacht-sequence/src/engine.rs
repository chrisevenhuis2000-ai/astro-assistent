//! De engine: voert een [`NightPlan`] uit op een eigen thread.
//!
//! De engine bestuurt de apparatuur alleen via de openbare API's: [`DeviceHub`] (richten,
//! belichten, parkeren, status), [`Guider`] (PHD2: geleiden, ditheren, herstel, flip van de
//! kalibratie) en `nachtwacht-solve` (centreren, plate solve voor de driftcontrole). Elke stap
//! is af te breken; de toestand staat in een goedkope [`Snapshot`], wat er gebeurt in een
//! genummerde gebeurtenissenstroom ([`SeqEvent`], [`Engine::events_since`]) en in een logboek
//! per nacht in de nachtmap.
//!
//! Toestanden (zie ook `docs/nightgazer/architectuur.md`):
//!
//! ```text
//! Starting → WaitingForStart → (per blok, per veld)
//!     WaitingForTarget → Slewing → Centring → StartingGuiding
//!     → [tussen opnames: controle → pauze? → veiligheid → stopvoorwaarden → flip? → dither?
//!        → drift?] → Exposing → (opslaan, kwaliteit, checkpoint) → …
//!     WaitingForFlip → Flipping → (Centring, StartingGuiding) → …
//! → EndActions (geleiden stoppen, parkeren, darks, camera, verwerken, mail) → Finished
//! Paused en WaitingForUser kunnen tussen opnames en bij wachtstappen.
//! ```

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use nachtwacht_devices::capture::{self, CaptureInfo, SaveFormat};
use nachtwacht_devices::focus::{AutofocusReport, FocusSettings};
use nachtwacht_devices::manager::{CancelToken, ConnState, DeviceHub};
use nachtwacht_devices::phd2::{self, AppState, Guider, MarkerKind};
use nachtwacht_devices::{
    CameraCaps, DeviceError, DeviceKind, Exposure, Frame, GainMode, PierSide,
};
use nachtwacht_i18n::tr;
use nachtwacht_solve::{
    centre_on_target_and_wait, CentreOptions, OpticsHint, SolveService, SolveSettings,
};
use serde::Serialize;

use crate::checkpoint::{Checkpoint, SetProgress};
use crate::clock::{NightClock, SystemClock};
use crate::hooks::{EndHooks, RecordingHooks};
use crate::model::{
    CameraEnd, CaptureSet, ErrorPolicy, FlipFailure, FrameKind, NightPlan, OnFailure, Panel,
    SafetyAction, SetOrder, TargetBlock, UnattendedDarks,
};
use crate::sky::{self, secs, NightTimes, Site, Verdict};

/// Logboek van de nacht in de nachtmap.
pub const LOG_FILE: &str = "sequentie-logboek.txt";

/// Zo lang (minuten) wacht de vraag om het flatpaneel op een antwoord.
const FLAT_PROMPT_MIN: f64 = 30.0;
/// Zoveel gebeurtenissen blijven in het geheugen (het logbestand heeft ze allemaal).
const MAX_EVENTS: usize = 5000;
/// Geschatte tijd tussen opnames (ophalen, bewaren) voor de eerste meting.
const DEFAULT_OVERHEAD_S: f64 = 10.0;
/// Marge voor ophalen en opslaan na een belichting bij het plannen rond flip en dageraad.
const DOWNLOAD_MARGIN_S: f64 = 15.0;
/// Duurde het werk tussen twee opnames (herstellen, ditheren, centreren) langer dan dit, dan
/// worden het einde van de nacht en de stopvoorwaarden opnieuw bekeken.
const RECHECK_AFTER_S: f64 = 10.0;
/// De camerahoek mag zoveel graden van de gevraagde afwijken.
const ROTATE_TOLERANCE_DEG: f64 = 1.0;
/// Zo vaak draait en controleert de rotator hooguit.
const ROTATE_ROUNDS: usize = 3;

#[path = "engine_af.rs"]
mod af;
#[path = "engine_panel.rs"]
mod panel;

// ───────────────────────────── Uitrusting ─────────────────────────────

/// Vrije ruimte (bytes) op de schijf van een pad; `None` = onbekend.
pub type FreeBytesFn = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// Alles waarmee de engine werkt. `hub` is verplicht; zonder `guider` wordt er niet
/// geleid, zonder `solver` niet gecentreerd (met een melding).
#[derive(Clone)]
pub struct Rig {
    pub hub: Arc<DeviceHub>,
    pub guider: Option<Arc<Guider>>,
    pub solver: Option<Arc<SolveService>>,
    pub solve_settings: SolveSettings,
    pub optics: OpticsHint,
    pub site: Site,
    pub clock: Arc<dyn NightClock>,
    pub hooks: Arc<dyn EndHooks>,
    /// Vaste gegevens voor de FITS-header (telescoop, brandpuntsafstand, plaats): zie
    /// [`CaptureInfo::with_settings`].
    pub capture: CaptureInfo,
    /// Vrije ruimte op de schijf van een pad (standaard [`crate::clock::free_bytes`]).
    pub free_bytes: FreeBytesFn,
    /// Langste duur van één richtbeweging of parkeren.
    pub move_timeout: StdDuration,
    /// Langste wachttijd op PHD2 bij stoppen.
    pub guide_timeout: StdDuration,
    /// Hoe een autofocusrun gaat (Apparatuur › Scherpstellen).
    pub focus: FocusSettings,
    /// Brandpuntsafstand en opening (mm) voor de stap uit de kritieke focuszone.
    pub focus_optics: (f64, f64),
    /// Geschiedenis van de runs (temperatuurhelling); `None` = niet bijhouden.
    pub focus_history: Option<PathBuf>,
}

impl Rig {
    /// Uitrusting met alleen een hub, de systeemklok en geen eindacties.
    pub fn new(hub: Arc<DeviceHub>) -> Rig {
        Rig {
            hub,
            guider: None,
            solver: None,
            solve_settings: SolveSettings::default(),
            optics: OpticsHint::default(),
            site: Site::default(),
            clock: Arc::new(SystemClock),
            hooks: Arc::new(RecordingHooks::default()),
            capture: CaptureInfo::default(),
            free_bytes: Arc::new(crate::clock::free_bytes),
            move_timeout: StdDuration::from_secs(600),
            guide_timeout: StdDuration::from_secs(30),
            focus: FocusSettings::default(),
            focus_optics: {
                let o = nachtwacht_core::settings::Optics::default();
                (o.focal_length_mm, o.aperture_mm)
            },
            focus_history: None,
        }
    }

    /// Plaats, optiek, plate-solve-instellingen, FITS-gegevens en eindacties uit de
    /// instellingen van de gebruiker.
    pub fn with_settings(mut self, s: &nachtwacht_core::settings::Settings) -> Rig {
        self.site = Site::from_settings(s);
        self.optics = OpticsHint::from_settings(s);
        self.solve_settings = SolveSettings::from_json(&s.data["apparatuur"]["platesolve"]);
        self.capture = CaptureInfo::default().with_settings(s);
        self.hooks = Arc::new(crate::hooks::SettingsHooks::new(s.clone()));
        self.focus = FocusSettings::from_settings(s);
        let o = s.optics();
        self.focus_optics = (o.focal_length_mm, o.aperture_mm);
        self.focus_history = Some(nachtwacht_devices::focus::FocusHistory::default_path());
        self
    }
}

/// Hervatten of opnieuw beginnen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResumeMode {
    /// Hervatten als er voor dit plan en deze nacht een checkpoint is.
    #[default]
    Auto,
    /// Opnieuw beginnen (een oud checkpoint wordt overschreven; bestanden blijven).
    Fresh,
}

/// Hoe de engine start.
#[derive(Debug, Clone)]
pub struct StartOptions {
    /// Map waarin de nachtmap komt (`<map>/JJJJ-MM-DD`). Het plan (`uitvoermap`) gaat voor.
    pub output_root: PathBuf,
    /// Datum van de avond; standaard de nacht van nu (voor 12:00 de avond ervoor).
    pub night: Option<NaiveDate>,
    pub resume: ResumeMode,
    /// Overschrijft `onbemand` uit het plan.
    pub unattended: Option<bool>,
}

impl StartOptions {
    pub fn new(output_root: impl Into<PathBuf>) -> Self {
        Self {
            output_root: output_root.into(),
            night: None,
            resume: ResumeMode::Auto,
            unattended: None,
        }
    }

    /// De uitvoermap uit de instellingen: die van *Automatisch* (`nacht.map`), anders
    /// `<gegevensmap>/opnames`.
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        let m = s.data["nacht"]["map"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_string();
        let root = if m.is_empty() {
            nachtwacht_core::settings::user_dir().join("opnames")
        } else {
            PathBuf::from(m)
        };
        Self::new(root)
    }
}

/// De nachtmap voor dit plan, deze opties en deze nacht.
pub fn night_dir(plan: &NightPlan, opts: &StartOptions, night: NaiveDate) -> PathBuf {
    let root = plan
        .options
        .output_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| opts.output_root.clone());
    root.join(night.format("%Y-%m-%d").to_string())
}

// ───────────────────────────── Gebeurtenissen en toestand ─────────────────────────────

/// Soort stap, voor gebeurtenissen en het logboek.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Step {
    Start,
    WaitForStart,
    WaitForTarget,
    Unpark,
    Slew,
    Centre,
    Guide,
    Dither,
    Expose,
    Save,
    Flip,
    DriftCheck,
    GuideRecovery,
    Safety,
    StopGuiding,
    Park,
    Darks,
    Camera,
    Process,
    Notify,
    Block,
    Autofocus,
    FocusCompensation,
    Filter,
    FlatPanel,
    Rotator,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Step::Start => tr!("starten"),
            Step::WaitForStart => tr!("wachten op het begin"),
            Step::WaitForTarget => tr!("wachten op het doel"),
            Step::Unpark => tr!("ontparkeren"),
            Step::Slew => tr!("richten"),
            Step::Centre => tr!("centreren"),
            Step::Guide => tr!("geleiden starten"),
            Step::Dither => tr!("ditheren"),
            Step::Expose => tr!("belichten"),
            Step::Save => tr!("opslaan"),
            Step::Flip => tr!("meridian flip"),
            Step::DriftCheck => tr!("driftcontrole"),
            Step::GuideRecovery => tr!("geleiden herstellen"),
            Step::Safety => tr!("veiligheid"),
            Step::StopGuiding => tr!("geleiden stoppen"),
            Step::Park => tr!("parkeren"),
            Step::Darks => tr!("darks"),
            Step::Camera => tr!("camera"),
            Step::Process => tr!("verwerken"),
            Step::Notify => tr!("melding mailen"),
            Step::Block => tr!("blok"),
            Step::Autofocus => tr!("autofocus"),
            Step::Filter => tr!("filter wisselen"),
            Step::FlatPanel => tr!("flatpaneel"),
            Step::Rotator => tr!("camerahoek"),
            Step::FocusCompensation => tr!("temperatuurcorrectie focus"),
        }
    }
}

/// Een eindactie; [`EndStep::key`] staat in het checkpoint als hij gedaan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EndStep {
    StopGuiding,
    Park,
    Darks,
    Camera,
    Process,
    Notify,
}

impl EndStep {
    pub fn key(self) -> &'static str {
        match self {
            EndStep::StopGuiding => "geleiden_stoppen",
            EndStep::Park => "parkeren",
            EndStep::Darks => "darks",
            EndStep::Camera => "camera",
            EndStep::Process => "verwerken",
            EndStep::Notify => "melding",
        }
    }
}

/// Wat de engine nu doet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub enum RunState {
    #[default]
    Starting,
    WaitingForStart,
    WaitingForTarget,
    Slewing,
    Centring,
    StartingGuiding,
    Exposing,
    Dithering,
    WaitingForFlip,
    Flipping,
    Recovering,
    DriftCheck,
    Autofocus,
    /// Bewolkt: wachten tot er weer sterren zijn.
    Clouds,
    Paused,
    WaitingForUser,
    EndActions,
    Finished,
}

impl RunState {
    pub fn label(self) -> &'static str {
        match self {
            RunState::Starting => tr!("starten"),
            RunState::WaitingForStart => tr!("wachten op het begin van de nacht"),
            RunState::WaitingForTarget => tr!("wachten tot het doel kan"),
            RunState::Slewing => tr!("richten"),
            RunState::Centring => tr!("centreren"),
            RunState::StartingGuiding => tr!("geleiden starten"),
            RunState::Exposing => tr!("belichten"),
            RunState::Dithering => tr!("ditheren"),
            RunState::WaitingForFlip => tr!("wachten op de meridian flip"),
            RunState::Flipping => tr!("meridian flip"),
            RunState::Recovering => tr!("geleiden herstellen"),
            RunState::DriftCheck => tr!("driftcontrole"),
            RunState::Autofocus => tr!("autofocus"),
            RunState::Clouds => tr!("wachten op helder weer"),
            RunState::Paused => tr!("gepauzeerd"),
            RunState::WaitingForUser => tr!("wacht op jou"),
            RunState::EndActions => tr!("eindacties"),
            RunState::Finished => tr!("klaar"),
        }
    }
}

/// Hoe de nacht afliep.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Outcome {
    /// Alle blokken klaar of de nacht om.
    Completed,
    /// Door de gebruiker gestopt.
    Stopped,
    /// Afgebroken (veiligheid of foutbeleid), met de reden; de eindacties zijn gedaan.
    Aborted(String),
    /// Kon niet beginnen.
    Failed(String),
}

impl Outcome {
    pub fn describe(&self) -> String {
        match self {
            Outcome::Completed => tr!("De nacht is klaar.").to_string(),
            Outcome::Stopped => tr!("Gestopt door de gebruiker.").to_string(),
            Outcome::Aborted(r) => tr!("Afgebroken: {r}", r = r),
            Outcome::Failed(r) => tr!("Niet gestart: {r}", r = r),
        }
    }
}

/// Een vraag aan de gebruiker (afdekken voor darks, flatpaneel).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Prompt {
    pub id: u64,
    pub text: String,
    /// Daarna gaat de engine verder zonder (overslaan).
    pub deadline: DateTime<Utc>,
}

/// Wat er van een bewaarde opname bekend is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameRecord {
    pub block: Option<usize>,
    pub target: String,
    /// Paneel (leeg = geen mozaïek).
    pub field: String,
    pub set: String,
    pub kind: FrameKind,
    /// Volgnummer in de set (vanaf 1, alle rondes).
    pub index: u32,
    /// Gepland tot en met deze ronde (aantal × rondes tot nu).
    pub of: u32,
    pub paths: Vec<PathBuf>,
    pub start: DateTime<Utc>,
    pub exposure_s: f64,
    pub hfr_px: Option<f64>,
    pub stars: usize,
    /// Mediaan van het beeld (ADU): de achtergrond.
    pub background_adu: u16,
    /// Totale RMS van het geleiden tijdens de opname (boogseconden, of pixels als de
    /// pixelschaal van PHD2 onbekend is: zie `rms_in_pixels`).
    pub guide_rms: Option<f64>,
    pub rms_in_pixels: bool,
    pub guiding_lost: bool,
    pub unsettled: bool,
    /// Wordt overgedaan (verplaatst naar `.afgekeurd`).
    pub retaken: bool,
    /// Bewolkt: veel minder sterren dan gewoon (verplaatst naar `.afgekeurd`, telt niet mee).
    pub clouded: bool,
    pub pier_side: Option<PierSide>,
}

impl FrameRecord {
    /// Slecht: geleiden weg of niet tot rust.
    pub fn bad(&self) -> bool {
        self.guiding_lost || self.unsettled
    }
}

/// Een gebeurtenis in de stroom.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum EventKind {
    StepStarted(Step),
    StepFinished(Step),
    /// Mislukt, met wat er nu gebeurt.
    StepFailed {
        step: Step,
        action: String,
    },
    FrameSaved(Box<FrameRecord>),
    /// Een autofocusrun is klaar (gelukt, mislukt of afgebroken).
    Autofocus(Box<AutofocusReport>),
    Prompt(Prompt),
    PromptAnswered {
        id: u64,
        yes: bool,
    },
    State(RunState),
    Message,
    Finished(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeqEvent {
    pub seq: u64,
    /// Tijd van de klok van de engine (bij proefdraaien de gesimuleerde tijd).
    pub time: DateTime<Utc>,
    pub level: Level,
    pub kind: EventKind,
    pub text: String,
}

/// Voortgang van de lopende belichting.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExposureProgress {
    pub started: DateTime<Utc>,
    pub seconds: f64,
    pub remaining_s: f64,
}

/// Soort van de volgende trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum TriggerKind {
    MeridianFlip,
    Dither,
    DriftCheck,
    Autofocus,
    BlockEnd,
    NightEnd,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NextTrigger {
    pub kind: TriggerKind,
    /// Moment (tijdtriggers).
    pub at: Option<DateTime<Utc>>,
    /// Na zoveel opnames (dither, drift).
    pub after_frames: Option<u32>,
}

/// Overzicht per blok.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockSummary {
    pub name: String,
    pub frames: usize,
    pub integration_s: f64,
    pub finished: bool,
    pub reason: Option<String>,
}

/// Alles wat de interface wil tonen. Goedkoop: één kopie onder een slot.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct Snapshot {
    pub state: RunState,
    pub plan: String,
    pub night: Option<NaiveDate>,
    pub night_dir: Option<PathBuf>,
    pub now: Option<DateTime<Utc>>,
    pub block: Option<usize>,
    pub target: Option<String>,
    pub field: Option<String>,
    pub set: Option<String>,
    /// Opname i van n in de huidige set (ronde).
    pub frame: Option<(u32, u32)>,
    pub exposure: Option<ExposureProgress>,
    pub block_eta: Option<DateTime<Utc>>,
    pub night_eta: Option<DateTime<Utc>>,
    pub night_end: Option<DateTime<Utc>>,
    pub flip_at: Option<DateTime<Utc>>,
    pub next_trigger: Option<NextTrigger>,
    /// Opnames tot de volgende dither.
    pub dither_in: Option<u32>,
    pub prompt: Option<Prompt>,
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub last_frame: Option<FrameRecord>,
    pub frames_saved: u32,
    pub frames_retaken: u32,
    pub blocks: Vec<BlockSummary>,
    pub resumed: bool,
    pub outcome: Option<Outcome>,
    pub last_event: u64,
    /// De lopende autofocusrun (live V-curve).
    pub autofocus: Option<AfLive>,
    /// De runs van deze nacht (nieuwste laatst).
    pub autofocus_runs: Vec<AutofocusReport>,
    /// HFR-bewaking voor de autofocus: (beste mediaan van dit veld, mediaan van de laatste
    /// opnames), camerapixels.
    pub focus_hfr: Option<(f64, f64)>,
}

/// Voortgang van een lopende autofocusrun voor de interface.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
pub struct AfLive {
    pub reason: String,
    pub phase: String,
    /// (stand, HFR) per gemeten punt, zonder de grove punten.
    pub points: Vec<(i32, Option<f64>)>,
    pub curve: Option<nachtwacht_devices::focus::VCurve>,
}

// ───────────────────────────── Bediening ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopKind {
    AfterFrame,
    Now,
}

#[derive(Default)]
struct Control {
    pause: bool,
    stop: Option<StopKind>,
    skip: bool,
    answer: Option<(u64, bool)>,
    /// Hoe vaak "stop nu" is gevraagd.
    stop_now_count: u32,
    /// Stand van `stop_now_count` bij het begin van de eindacties; alleen een nieuwe "stop
    /// nu" daarna breekt de eindacties af.
    end_actions_mark: Option<u32>,
}

struct Inner {
    snap: Snapshot,
    events: VecDeque<SeqEvent>,
    seq: u64,
    log: Option<std::fs::File>,
}

struct Shared {
    inner: Mutex<Inner>,
    ctl: Mutex<Control>,
    /// Breekt de lopende stap af (stop nu, doel overslaan).
    op: CancelToken,
    done: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Een lopende (of afgelopen) nacht. Alle methoden keren direct terug; deel hem met een `Arc`
/// tussen interface en CLI.
pub struct Engine {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Engine {
    /// Start het plan op een eigen thread.
    pub fn start(plan: NightPlan, rig: Rig, opts: StartOptions) -> Engine {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner {
                snap: Snapshot {
                    plan: plan.name.clone(),
                    ..Snapshot::default()
                },
                events: VecDeque::new(),
                seq: 0,
                log: None,
            }),
            ctl: Mutex::new(Control::default()),
            op: CancelToken::new(),
            done: AtomicBool::new(false),
        });
        let sh = shared.clone();
        let t = std::thread::Builder::new()
            .name("sequencer".into())
            .spawn(move || {
                let outcome = {
                    let mut r = Runner::new(&sh, plan, rig, opts);
                    r.run()
                };
                let text = outcome.describe();
                emit(
                    &sh,
                    None,
                    Level::Info,
                    EventKind::Finished(outcome.clone()),
                    text,
                );
                {
                    let mut g = lock(&sh.inner);
                    g.snap.state = RunState::Finished;
                    g.snap.outcome = Some(outcome);
                    g.snap.exposure = None;
                    g.snap.prompt = None;
                    g.log = None;
                }
                sh.done.store(true, Ordering::SeqCst);
            })
            .expect("thread");
        Engine {
            shared,
            thread: Mutex::new(Some(t)),
        }
    }

    /// Kopie van de toestand.
    pub fn snapshot(&self) -> Snapshot {
        lock(&self.shared.inner).snap.clone()
    }

    /// Gebeurtenissen met een volgnummer groter dan `seq` (0: alles wat nog in het geheugen
    /// staat), oudste eerst.
    pub fn events_since(&self, seq: u64) -> Vec<SeqEvent> {
        lock(&self.shared.inner)
            .events
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect()
    }

    /// Pauzeren na de lopende opname. Het geleiden loopt door.
    pub fn pause(&self) {
        lock(&self.shared.ctl).pause = true;
    }

    /// Verder na een pauze (ook na een pauze door de veiligheid).
    pub fn resume(&self) {
        lock(&self.shared.ctl).pause = false;
    }

    /// Stoppen na de lopende opname; daarna alle eindacties (ook darks en verwerken).
    pub fn stop_after_frame(&self) {
        let mut c = lock(&self.shared.ctl);
        if c.stop.is_none() {
            c.stop = Some(StopKind::AfterFrame);
        }
    }

    /// Nu stoppen: de lopende stap (belichting, richten, wachten) wordt afgebroken. Daarna
    /// alleen de veilige eindacties (geleiden stoppen, parkeren als het plan dat zegt, camera).
    /// Nog een keer tijdens de eindacties breekt ook die af.
    pub fn stop_now(&self) {
        let mut c = lock(&self.shared.ctl);
        c.stop = Some(StopKind::Now);
        c.stop_now_count += 1;
        drop(c);
        self.shared.op.cancel();
    }

    /// Het lopende doel overslaan (de lopende belichting wordt afgebroken).
    pub fn skip_target(&self) {
        lock(&self.shared.ctl).skip = true;
        self.shared.op.cancel();
    }

    /// Antwoord op een vraag ([`Snapshot::prompt`]): `yes` = gedaan, ga door; `false` =
    /// overslaan.
    pub fn confirm(&self, prompt_id: u64, yes: bool) {
        lock(&self.shared.ctl).answer = Some((prompt_id, yes));
    }

    pub fn is_finished(&self) -> bool {
        self.shared.done.load(Ordering::SeqCst)
    }

    /// Wacht (hoogstens `timeout`) tot de nacht klaar is.
    pub fn wait(&self, timeout: StdDuration) -> Option<Outcome> {
        let end = std::time::Instant::now() + timeout;
        while !self.is_finished() {
            if std::time::Instant::now() >= end {
                return None;
            }
            std::thread::sleep(StdDuration::from_millis(5));
        }
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
        self.snapshot().outcome
    }
}

impl Drop for Engine {
    /// Een engine die nog loopt, wordt nu gestopt (veilige eindacties) en afgewacht.
    fn drop(&mut self) {
        if !self.is_finished() {
            self.stop_now();
        }
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }
}

fn emit(sh: &Shared, now: Option<DateTime<Utc>>, level: Level, kind: EventKind, text: String) {
    let mut g = lock(&sh.inner);
    g.seq += 1;
    let time = now
        .or(g.snap.now)
        .unwrap_or_else(nachtwacht_core::clock::now);
    let e = SeqEvent {
        seq: g.seq,
        time,
        level,
        kind,
        text,
    };
    if let Some(f) = g.log.as_mut() {
        let mark = match level {
            Level::Info => " ",
            Level::Warn => "!",
            Level::Error => "✗",
        };
        let _ = writeln!(
            f,
            "{} {mark} {}",
            e.time.with_timezone(&Local).format("%Y-%m-%d %H:%M:%S"),
            e.text
        );
        let _ = f.flush();
    }
    g.snap.last_event = e.seq;
    g.events.push_back(e);
    while g.events.len() > MAX_EVENTS {
        g.events.pop_front();
    }
}

// ───────────────────────────── De uitvoering ─────────────────────────────

/// Waarom de normale gang onderbroken wordt.
#[derive(Debug, Clone, PartialEq)]
enum Halt {
    /// Dit doel (of veld) is klaar of wordt overgeslagen, met de reden.
    Skip(String),
    /// De nacht is om (dageraad of einde nacht).
    NightOver(String),
    /// Afbreken met eindacties.
    Abort(String),
    /// De gebruiker stopt.
    Stop(StopKind),
}

type Flow<T = ()> = Result<T, Halt>;

/// Toestand per veld tijdens het opnemen.
#[derive(Debug, Clone, Default)]
struct FieldState {
    /// De montering staat voor de meridiaan (oostkant van de hemel): er komt nog een flip.
    pre_meridian: bool,
    /// Pierzijde na het richten, als de montering hem (niet geschat) meldt.
    side: Option<PierSide>,
    side_estimated: bool,
    flipped: bool,
    guiding: bool,
    lights_since_dither: u32,
    lights_since_drift: u32,
    last_light: Option<Arc<Frame>>,
    /// Scherpstellen: zie `engine_af.rs`.
    af: af::AfTrack,
    /// Wolkenwacht per set (sets met een andere belichting hebben een ander aantal sterren).
    clouds: HashMap<usize, CloudTrack>,
    /// Sinds wanneer er op helder weer gewacht wordt.
    cloud_wait: Option<DateTime<Utc>>,
}

/// Wat gewoon is voor één set: het beste aantal sterren, dat langzaam meezakt (het doel
/// zakt, de hemel wordt lichter) en meteen meestijgt met een betere opname.
#[derive(Debug, Clone, Copy, Default)]
struct CloudTrack {
    best: f64,
    frames: u32,
}

impl CloudTrack {
    fn note(&mut self, stars: usize) {
        self.best = (self.best * 0.98).max(stars as f64);
        self.frames += 1;
    }

    /// Bewolkt volgens `g`? Zonder genoeg goede opnames of sterren valt er niets te zeggen.
    fn clouded(&self, stars: usize, g: &crate::model::CloudGuard) -> bool {
        g.enabled
            && self.frames >= crate::model::CLOUD_MIN_FRAMES
            && self.best >= crate::model::CLOUD_MIN_STARS
            && (stars as f64) < g.star_fraction * self.best
    }
}

struct Runner<'a> {
    sh: &'a Shared,
    plan: NightPlan,
    rig: Rig,
    opts: StartOptions,
    night: Option<NightTimes>,
    night_end: DateTime<Utc>,
    dir: PathBuf,
    cp: Checkpoint,
    unattended: bool,
    overhead_s: f64,
    battery_warned: bool,
    prompt_seq: u64,
    tracking_expected: bool,
    frames_saved: u32,
    frames_retaken: u32,
    /// Gevonden belichting van sets met automatische flats ("blok/veld/set").
    flat_exposures: HashMap<String, f64>,
    /// Al gezegd dat er een filter gevraagd wordt zonder filterwiel.
    filter_warned: bool,
    /// Wat het flatpaneel nu voor ons doet (zie `engine_panel.rs`).
    panel_mode: panel::PanelMode,
    /// Per blok de belichting (s) van dit doel uit eerdere nachten, voor `project_uren`.
    earlier_s: Vec<f64>,
}

impl<'a> Runner<'a> {
    fn new(sh: &'a Shared, plan: NightPlan, rig: Rig, opts: StartOptions) -> Self {
        let unattended = opts.unattended.unwrap_or(plan.options.unattended);
        Runner {
            sh,
            plan,
            rig,
            opts,
            night: None,
            night_end: nachtwacht_core::clock::now(),
            dir: PathBuf::new(),
            cp: Checkpoint::default(),
            unattended,
            overhead_s: DEFAULT_OVERHEAD_S,
            battery_warned: false,
            prompt_seq: 0,
            tracking_expected: false,
            frames_saved: 0,
            frames_retaken: 0,
            flat_exposures: HashMap::new(),
            filter_warned: false,
            panel_mode: panel::PanelMode::Free,
            earlier_s: vec![],
        }
    }

    fn now(&self) -> DateTime<Utc> {
        self.rig.clock.now()
    }

    fn night(&self) -> &NightTimes {
        self.night.as_ref().expect("nacht berekend")
    }

    // ── melden ──

    fn say(&self, level: Level, kind: EventKind, text: String) {
        let now = self.now();
        lock(&self.sh.inner).snap.now = Some(now);
        emit(self.sh, Some(now), level, kind, text);
    }

    fn info(&self, text: String) {
        self.say(Level::Info, EventKind::Message, text);
    }

    fn warn(&self, text: String) {
        self.say(Level::Warn, EventKind::Message, text);
    }

    fn started(&self, step: Step, text: String) {
        self.say(Level::Info, EventKind::StepStarted(step), text);
    }

    fn finished(&self, step: Step, text: String) {
        self.say(Level::Info, EventKind::StepFinished(step), text);
    }

    fn failed(&self, step: Step, action: &str, text: String) {
        self.say(
            Level::Warn,
            EventKind::StepFailed {
                step,
                action: action.to_string(),
            },
            text,
        );
    }

    fn set_state(&self, s: RunState) {
        let changed = {
            let mut g = lock(&self.sh.inner);
            g.snap.now = Some(self.rig.clock.now());
            let c = g.snap.state != s;
            g.snap.state = s;
            c
        };
        if changed {
            self.say(Level::Info, EventKind::State(s), s.label().to_string());
        }
    }

    fn snap(&self, f: impl FnOnce(&mut Snapshot)) {
        let mut g = lock(&self.sh.inner);
        g.snap.now = Some(self.rig.clock.now());
        f(&mut g.snap);
    }

    fn update_blocks(&self) {
        let list: Vec<BlockSummary> = self
            .plan
            .blocks
            .iter()
            .zip(&self.cp.blocks)
            .map(|(b, p)| BlockSummary {
                name: b.target.name.clone(),
                frames: p.frames(),
                integration_s: p.integration_s,
                finished: p.finished,
                reason: p.reason.clone(),
            })
            .collect();
        let (saved, retaken) = (self.frames_saved, self.frames_retaken);
        self.snap(|s| {
            s.blocks = list;
            s.frames_saved = saved;
            s.frames_retaken = retaken;
        });
    }

    fn save_checkpoint(&mut self) -> Flow {
        self.cp.updated = Some(self.now());
        if let Err(e) = self.cp.save(&self.dir) {
            let p = self.plan.options.errors.save;
            self.failed(
                Step::Save,
                p.then.label(),
                tr!("Voortgang bewaren mislukt: {e}", e = e),
            );
            if p.then == OnFailure::AbortNight {
                return Err(Halt::Abort(tr!("voortgang niet te bewaren: {e}", e = e)));
            }
        }
        self.update_blocks();
        Ok(())
    }

    // ── bediening ──

    /// Kijk of de gebruiker iets wil. `between_frames`: hier mag ook gepauzeerd worden.
    fn control(&mut self, between_frames: bool) -> Flow {
        let (stop, skip, pause) = {
            let mut c = lock(&self.sh.ctl);
            let skip = std::mem::take(&mut c.skip);
            (c.stop, skip, c.pause)
        };
        if let Some(k) = stop {
            if k == StopKind::Now || between_frames {
                return Err(Halt::Stop(k));
            }
        }
        if skip {
            self.sh.op.reset();
            return Err(Halt::Skip(
                tr!("overgeslagen door de gebruiker").to_string(),
            ));
        }
        if pause && between_frames {
            self.paused(None)?;
        }
        Ok(())
    }

    /// Pauzeren tot hervat (of stop). `reason`: van de veiligheid.
    fn paused(&mut self, reason: Option<String>) -> Flow {
        if reason.is_some() {
            lock(&self.sh.ctl).pause = true;
        }
        let prev = lock(&self.sh.inner).snap.state;
        self.set_state(RunState::Paused);
        self.snap(|s| {
            s.paused = true;
            s.pause_reason = reason.clone();
            s.exposure = None;
        });
        self.info(match &reason {
            Some(r) => tr!("Gepauzeerd: {r}. Hervat als het opgelost is.", r = r),
            None => tr!("Gepauzeerd na de opname.").to_string(),
        });
        if let Some(r) = &reason {
            self.push(
                nachtwacht_core::push::Event::Problem,
                tr!("De nacht is gepauzeerd").to_string(),
                tr!("Gepauzeerd: {r}. Hervat als het opgelost is.", r = r),
            );
        }
        loop {
            {
                let c = lock(&self.sh.ctl);
                if let Some(k) = c.stop {
                    drop(c);
                    self.snap(|s| s.paused = false);
                    return Err(Halt::Stop(k));
                }
                if !c.pause {
                    break;
                }
            }
            if lock(&self.sh.ctl).skip {
                break;
            }
            self.rig.clock.tick(1.0);
        }
        self.snap(|s| {
            s.paused = false;
            s.pause_reason = None;
        });
        self.info(tr!("Hervat.").to_string());
        self.set_state(prev);
        Ok(())
    }

    /// Wacht tot `until` (nachttijd), met bediening; `between_frames` zoals bij `control`.
    fn wait_until(&mut self, until: DateTime<Utc>, between_frames: bool) -> Flow {
        loop {
            self.control(between_frames)?;
            let now = self.now();
            if now >= until {
                return Ok(());
            }
            self.snap(|_| {});
            let left = (until - now).num_milliseconds() as f64 / 1000.0;
            self.rig.clock.tick(left.max(0.001));
        }
    }

    /// Voer een blokkerende aanroep uit op een hulpthread terwijl de klok doorloopt
    /// (proefdraaien: de wereld springt mee; `max_jump` seconden per stap). De aanroep krijgt
    /// de afbreektoken van de engine.
    fn blocking<T: Send>(
        &self,
        mut jump: impl FnMut(&Self) -> f64,
        f: impl FnOnce(&CancelToken) -> T + Send,
    ) -> T {
        let done = AtomicBool::new(false);
        let out: Mutex<Option<T>> = Mutex::new(None);
        let token = self.sh.op.clone();
        std::thread::scope(|s| {
            s.spawn(|| {
                let r = f(&token);
                *lock(&out) = Some(r);
                done.store(true, Ordering::SeqCst);
            });
            while !done.load(Ordering::SeqCst) {
                let j = jump(self);
                let cancel = {
                    let c = lock(&self.sh.ctl);
                    match c.end_actions_mark {
                        Some(mark) => c.stop_now_count > mark,
                        None => c.stop == Some(StopKind::Now),
                    }
                };
                if cancel {
                    self.sh.op.cancel();
                }
                self.rig.clock.tick(j);
            }
        });
        let r = lock(&out).take();
        r.expect("uitkomst")
    }

    /// Doe `f` met het foutbeleid: opnieuw proberen, dan doorgaan, doel overslaan of de nacht
    /// stoppen. `Ok(None)` = mislukt en doorgaan.
    fn with_policy<T>(
        &mut self,
        step: Step,
        p: ErrorPolicy,
        what: &str,
        mut f: impl FnMut(&mut Self) -> Result<T, String>,
    ) -> Flow<Option<T>> {
        let mut last = String::new();
        for attempt in 0..=p.retries {
            self.control(false)?;
            match f(self) {
                Ok(v) => return Ok(Some(v)),
                Err(e) => {
                    self.control(false)?;
                    last = e;
                    if attempt < p.retries {
                        self.failed(
                            step,
                            tr!("opnieuw").as_ref(),
                            tr!(
                                "{what} mislukt ({e}); poging {n} van {m}",
                                what = what,
                                e = last.clone(),
                                n = attempt + 2,
                                m = p.retries + 1
                            ),
                        );
                    }
                }
            }
        }
        self.failed(
            step,
            p.then.label(),
            tr!(
                "{what} mislukt: {e} → {a}",
                what = what,
                e = last.clone(),
                a = p.then.label()
            ),
        );
        match p.then {
            OnFailure::Continue => Ok(None),
            OnFailure::SkipTarget => Err(Halt::Skip(tr!("{what}: {e}", what = what, e = last))),
            OnFailure::AbortNight => Err(Halt::Abort(tr!("{what}: {e}", what = what, e = last))),
        }
    }

    // ── begin ──

    fn run(&mut self) -> Outcome {
        self.set_state(RunState::Starting);
        let now = self.now();
        let date = self
            .opts
            .night
            .unwrap_or_else(|| NightTimes::date_for(&self.rig.site, now));
        let night = NightTimes::compute(&self.rig.site, date, self.plan.options.utc_offset_min);
        self.night_end = self
            .plan
            .start
            .night_end
            .as_ref()
            .and_then(|p| night.resolve(p))
            .unwrap_or_else(|| night.moment(crate::model::TimeRef::AstronomicalDawn));
        self.night = Some(night);
        self.dir = night_dir(&self.plan, &self.opts, date);
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            return Outcome::Failed(tr!(
                "nachtmap {d} niet te maken: {e}",
                d = self.dir.display(),
                e = e.to_string()
            ));
        }
        if let Ok(f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(LOG_FILE))
        {
            lock(&self.sh.inner).log = Some(f);
        }
        let (dir, end) = (self.dir.clone(), self.night_end);
        self.snap(|s| {
            s.night = Some(date);
            s.night_dir = Some(dir);
            s.night_end = Some(end);
        });
        // hervatten?
        let resumed = match self.opts.resume {
            ResumeMode::Auto => Checkpoint::load_for(&self.plan, date, &self.dir),
            ResumeMode::Fresh => None,
        };
        match resumed {
            Some(mut c) => {
                c.align_with(&self.plan);
                let adopted = self.adopt_untracked(&mut c);
                c.starts += 1;
                self.cp = c;
                self.snap(|s| s.resumed = true);
                self.started(
                    Step::Start,
                    tr!(
                        "Nachtplan {p} hervat ({n} opnames al gedaan) in {d}",
                        p = self.plan.name.clone(),
                        n = self.cp.blocks.iter().map(|b| b.frames()).sum::<usize>(),
                        d = self.dir.display()
                    ),
                );
                if adopted > 0 {
                    self.warn(tr!(
                        "{n} opname(s) stonden al op schijf maar nog niet in de voortgang (onderbroken tijdens bewaren); die tellen mee.",
                        n = adopted
                    ));
                }
            }
            None => {
                self.cp = Checkpoint::new(&self.plan, date, now);
                self.cp.starts = 1;
                self.started(
                    Step::Start,
                    tr!(
                        "Nachtplan {p} gestart, nacht van {n}, opnames in {d}",
                        p = self.plan.name.clone(),
                        n = date.format("%Y-%m-%d").to_string(),
                        d = self.dir.display()
                    ),
                );
            }
        }
        {
            let n = self.night();
            let text = tr!(
                "Zon onder {a}, donker {b}–{c}, einde nacht {d}",
                a = n.local_hm(n.sunset),
                b = n.local_hm(n.moment(crate::model::TimeRef::AstronomicalDusk)),
                c = n.local_hm(n.moment(crate::model::TimeRef::AstronomicalDawn)),
                d = n.local_hm(self.night_end)
            );
            self.info(text);
        }
        // doelen met een totaal over meerdere nachten: wat is er al
        self.earlier_s = crate::planner::earlier_integration(&self.plan, &self.dir);
        for (bi, b) in self.plan.blocks.clone().iter().enumerate() {
            if let Some(h) = b.stop.project_hours {
                let had = self.earlier_s[bi] / 3600.0;
                self.info(tr!(
                    "{t}: {a} van {b} uur opgenomen in eerdere nachten",
                    t = b.target.name.clone(),
                    a = format!("{had:.1}"),
                    b = format!("{h:.1}")
                ));
            }
        }
        if let Err(Halt::Abort(e)) = self.save_checkpoint() {
            return Outcome::Failed(e);
        }
        let halt = self.main();
        let outcome = match &halt {
            Ok(()) => Outcome::Completed,
            Err(Halt::NightOver(r)) => {
                self.info(tr!("De nacht is om: {r}", r = r.clone()));
                Outcome::Completed
            }
            Err(Halt::Stop(_)) => Outcome::Stopped,
            Err(Halt::Abort(r)) => Outcome::Aborted(r.clone()),
            Err(Halt::Skip(r)) => Outcome::Aborted(r.clone()),
        };
        if let Outcome::Failed(_) = outcome {
            return outcome;
        }
        let stop_kind = match &halt {
            Err(Halt::Stop(k)) => Some(*k),
            _ => None,
        };
        self.end_actions(&outcome, stop_kind);
        let (subject, body) = self.summary(&outcome);
        let event = match outcome {
            Outcome::Aborted(_) | Outcome::Failed(_) => nachtwacht_core::push::Event::Problem,
            _ => nachtwacht_core::push::Event::Finished,
        };
        self.push(event, subject, body);
        outcome
    }

    fn adopt_untracked(&self, c: &mut Checkpoint) -> usize {
        let mut n = 0;
        for (bi, b) in self.plan.blocks.iter().enumerate() {
            let fields = b.target.fields();
            let Some(bp) = c.blocks.get_mut(bi) else {
                continue;
            };
            for (fi, f) in fields.iter().enumerate() {
                for (si, s) in b.sets.iter().enumerate() {
                    let dir = self.set_dir(b, f, s);
                    if let Some(sp) = bp.fields.get_mut(fi).and_then(|x| x.sets.get_mut(si)) {
                        let k = Checkpoint::adopt_untracked(sp, &dir, s.count);
                        if k > 0 && s.kind == FrameKind::Light {
                            bp.integration_s += k as f64 * s.exposure_s;
                        }
                        n += k;
                    }
                }
            }
        }
        n
    }

    fn main(&mut self) -> Flow {
        // wachten op het begin
        let start = self
            .plan
            .start
            .not_before
            .as_ref()
            .and_then(|p| self.night().resolve(p));
        if let Some(t0) = start {
            let now = self.now();
            if t0 > now {
                let wait_min = (t0 - now).num_seconds() as f64 / 60.0;
                if wait_min > self.plan.start.max_wait_min {
                    return Err(Halt::Abort(tr!(
                        "het begin ({t}) is pas over {m} minuten",
                        t = self.night().local_hm(t0),
                        m = format!("{wait_min:.0}")
                    )));
                }
                self.set_state(RunState::WaitingForStart);
                self.started(
                    Step::WaitForStart,
                    tr!("Wachten tot {t}", t = self.night().local_hm(t0)),
                );
                self.snap(|s| {
                    s.next_trigger = Some(NextTrigger {
                        kind: TriggerKind::BlockEnd,
                        at: Some(t0),
                        after_frames: None,
                    })
                });
                self.wait_until(t0, true)?;
                self.finished(Step::WaitForStart, tr!("Begin van de nacht").to_string());
            }
        }
        if self.now() >= self.night_end {
            return Err(Halt::NightOver(tr!(
                "het einde van de nacht ({t}) is al voorbij",
                t = self.night().local_hm(self.night_end)
            )));
        }
        let order: Vec<usize> = self.plan.active_blocks().map(|(i, _)| i).collect();
        for (k, &bi) in order.iter().enumerate() {
            if self.cp.blocks[bi].finished {
                continue;
            }
            let next = order[k + 1..]
                .iter()
                .copied()
                .find(|j| !self.cp.blocks[*j].finished);
            let r = self.run_block(bi, next);
            let reason = match r {
                Ok(()) => None,
                Err(Halt::Skip(r)) => Some(r),
                Err(h) => {
                    let _ = self.save_checkpoint();
                    return Err(h);
                }
            };
            let name = self.plan.blocks[bi].target.name.clone();
            let bp = &mut self.cp.blocks[bi];
            bp.finished = true;
            bp.reason = reason.clone();
            let frames = bp.frames();
            let integ = bp.integration_s;
            match reason {
                Some(r) => self.say(
                    Level::Warn,
                    EventKind::StepFinished(Step::Block),
                    tr!(
                        "{t} klaar: {r} ({n} opnames, {m} min)",
                        t = name,
                        r = r,
                        n = frames,
                        m = format!("{:.0}", integ / 60.0)
                    ),
                ),
                None => self.finished(
                    Step::Block,
                    tr!(
                        "{t} klaar ({n} opnames, {m} min)",
                        t = name,
                        n = frames,
                        m = format!("{:.0}", integ / 60.0)
                    ),
                ),
            }
            self.save_checkpoint()?;
        }
        Ok(())
    }

    // ── een blok ──

    fn set_dir(&self, b: &TargetBlock, f: &Panel, s: &CaptureSet) -> PathBuf {
        let mut d = match s.kind {
            FrameKind::Light | FrameKind::Flat => {
                self.dir.join(crate::model::safe_name(&b.target.name))
            }
            FrameKind::Dark | FrameKind::Bias => self.dir.join(s.kind.key()),
        };
        if !f.name.is_empty() && s.kind.light_path() {
            d = d.join(crate::model::safe_name(&f.name));
        }
        d.join(s.label())
    }

    fn run_block(&mut self, bi: usize, next: Option<usize>) -> Flow {
        let b = self.plan.blocks[bi].clone();
        let fields = b.target.fields();
        self.snap(|s| {
            s.block = Some(bi);
            s.target = Some(b.target.name.clone());
        });
        self.started(
            Step::Block,
            tr!(
                "Doel {t}: {n} set(s), {f} veld(en)",
                t = b.target.name.clone(),
                n = b.sets.iter().filter(|s| s.enabled).count(),
                f = fields.len()
            ),
        );
        if b.sets.iter().all(|s| !s.enabled || s.count == 0) {
            return Err(Halt::Skip(tr!("geen opnames ingesteld").to_string()));
        }
        self.push(
            nachtwacht_core::push::Event::Target,
            tr!("Volgende doel: {t}", t = b.target.name.clone()),
            tr!(
                "Doel {t}: {n} set(s), {f} veld(en)",
                t = b.target.name.clone(),
                n = b.sets.iter().filter(|s| s.enabled).count(),
                f = fields.len()
            ),
        );
        for (fi, f) in fields.iter().enumerate() {
            if self.field_done(&b, bi, fi) {
                continue;
            }
            self.snap(|s| s.field = (!f.name.is_empty()).then(|| f.name.clone()));
            match self.run_field(&b, bi, fi, f, next) {
                Ok(()) => {}
                // een veld dat niet meer kan, maakt het blok klaar (de andere panelen ook)
                Err(h) => {
                    self.stop_guiding_quietly();
                    return Err(h);
                }
            }
        }
        self.stop_guiding_quietly();
        Ok(())
    }

    /// Alle sets van dit veld klaar (zonder herhalen)?
    fn field_done(&self, b: &TargetBlock, bi: usize, fi: usize) -> bool {
        let fp = &self.cp.blocks[bi].fields[fi];
        !b.options.repeat
            && b.stop.max_loops.is_none()
            && b.sets
                .iter()
                .zip(&fp.sets)
                .all(|(s, p)| !s.enabled || p.done >= s.count)
            && self.cp.blocks[bi].loops >= 1
    }

    fn field_label(b: &TargetBlock, f: &Panel) -> String {
        if f.name.is_empty() {
            b.target.name.clone()
        } else {
            format!("{} {}", b.target.name, f.name)
        }
    }

    fn run_field(
        &mut self,
        b: &TargetBlock,
        bi: usize,
        fi: usize,
        f: &Panel,
        next: Option<usize>,
    ) -> Flow {
        let needs_sky = b
            .sets
            .iter()
            .any(|s| s.enabled && s.kind == FrameKind::Light);
        let label = Self::field_label(b, f);
        // wachten tot de startvoorwaarden gelden
        if needs_sky {
            self.wait_for_start(b, f, &label)?;
        }
        let mut fs = FieldState::default();
        if needs_sky && b.options.slew {
            self.acquire(b, f, &label, &mut fs)?;
        }
        if needs_sky {
            self.autofocus_at_start(&mut fs)?;
        }
        if needs_sky && b.options.guide {
            self.start_guiding(&mut fs)?;
        }
        // opnemen
        loop {
            let Some(si) = self.next_set(b, bi, fi) else {
                // ronde klaar
                let bp = &mut self.cp.blocks[bi];
                bp.loops += 1;
                let loops = bp.loops;
                self.save_checkpoint()?;
                let more = (b.options.repeat || b.stop.max_loops.is_some())
                    && b.stop.max_loops.is_none_or(|m| loops < m);
                if !more {
                    return Ok(());
                }
                self.info(tr!(
                    "{t}: ronde {n} klaar, volgende ronde",
                    t = label.clone(),
                    n = loops
                ));
                for sp in &mut self.cp.blocks[bi].fields[fi].sets {
                    sp.done = 0;
                }
                continue;
            };
            let set = b.sets[si].clone();
            // eerst het filter, dan pas scherpstellen: autofocus hoort door het nieuwe filter
            if !self.select_filter(&set, &label)? {
                self.cp.blocks[bi].fields[fi].sets[si].done = set.count;
                self.save_checkpoint()?;
                continue;
            }
            self.between_frames(b, bi, fi, f, &set, &mut fs, next)?;
            self.capture(b, bi, fi, si, f, &set, &mut fs)?;
        }
    }

    /// De volgende set met nog een opname te gaan in deze ronde.
    fn next_set(&self, b: &TargetBlock, bi: usize, fi: usize) -> Option<usize> {
        let sp = &self.cp.blocks[bi].fields[fi].sets;
        let open: Vec<usize> = b
            .sets
            .iter()
            .enumerate()
            .filter(|(i, s)| s.enabled && s.count > 0 && sp[*i].done < s.count)
            .map(|(i, _)| i)
            .collect();
        match b.options.order {
            SetOrder::Sequential => open.first().copied(),
            // om de beurt: de set die het minst gedaan heeft (bij gelijk de eerste)
            SetOrder::Rotate => open.into_iter().min_by_key(|i| sp[*i].done),
        }
    }

    fn wait_for_start(&mut self, b: &TargetBlock, f: &Panel, label: &str) -> Flow {
        let def = self.plan.options.min_altitude_deg;
        loop {
            self.control(true)?;
            let now = self.now();
            if now >= self.night_end {
                return Err(Halt::NightOver(tr!("einde van de nacht").to_string()));
            }
            let v = sky::check(
                &b.start,
                &self.rig.site,
                self.night(),
                f.ra_h,
                f.dec_deg,
                now,
                def,
            );
            match v {
                Verdict::Ok => {
                    if lock(&self.sh.inner).snap.state == RunState::WaitingForTarget {
                        self.finished(Step::WaitForTarget, tr!("{t} kan nu", t = label));
                    }
                    return Ok(());
                }
                Verdict::Over { reason } => {
                    return Err(Halt::Skip(tr!("kan vannacht niet meer: {r}", r = reason)));
                }
                Verdict::NotYet { reason, from } => {
                    if let Some(t) = from {
                        if t >= self.night_end {
                            return Err(Halt::Skip(tr!(
                                "pas na het einde van de nacht: {r}",
                                r = reason
                            )));
                        }
                    }
                    if lock(&self.sh.inner).snap.state != RunState::WaitingForTarget {
                        self.set_state(RunState::WaitingForTarget);
                        self.started(
                            Step::WaitForTarget,
                            tr!("{t} wacht: {r}", t = label, r = reason),
                        );
                    }
                    let until = from
                        .unwrap_or(now + Duration::minutes(5))
                        .min(now + Duration::minutes(5))
                        .max(now + Duration::seconds(1));
                    self.wait_until(until.min(self.night_end), true)?;
                }
            }
        }
    }

    /// Richten, pierzijde onthouden, centreren.
    fn acquire(&mut self, b: &TargetBlock, f: &Panel, label: &str, fs: &mut FieldState) -> Flow {
        self.unpark_if_needed()?;
        self.set_state(RunState::Slewing);
        self.started(
            Step::Slew,
            tr!(
                "Richten op {t} ({ra} {dec})",
                t = label,
                ra = nachtwacht_devices::manager::fmt_ra(f.ra_h),
                dec = nachtwacht_devices::manager::fmt_dec(f.dec_deg)
            ),
        );
        let p = self.plan.options.errors.slew;
        let ok = self.with_policy(Step::Slew, p, tr!("Richten"), |r| r.slew(f))?;
        if ok.is_none() {
            return Ok(());
        }
        self.tracking_expected = true;
        self.note_side(f, fs);
        self.finished(Step::Slew, tr!("Op {t}", t = label));
        if b.options.centre {
            self.centre(b, f, label, fs, false)?;
        }
        Ok(())
    }

    fn slew(&self, f: &Panel) -> Result<(), String> {
        let (ra, dec, t) = (f.ra_h, f.dec_deg, self.rig.move_timeout);
        let hub = self.rig.hub.clone();
        self.blocking(|_| 2.0, move |c| hub.slew_and_wait(ra, dec, t, c))
            .map_err(|e| e.to_string())
    }

    /// Pierzijde na het richten: voor of na de meridiaan?
    fn note_side(&self, f: &Panel, fs: &mut FieldState) {
        let snap = self.rig.hub.snapshot();
        let st = snap.mount.as_ref().and_then(|m| m.status.as_ref());
        let ha = self.rig.site.hour_angle_h(f.ra_h, f.dec_deg, self.now());
        fs.side = st.map(|s| s.pier_side).filter(|s| *s != PierSide::Unknown);
        fs.side_estimated = st.is_some_and(|s| s.pier_side_estimated);
        fs.pre_meridian = match fs.side {
            // ASCOM: pierWest = kijkt naar het oosten (voor de meridiaan)
            Some(PierSide::West) => true,
            Some(PierSide::East) => false,
            _ => ha < 0.0,
        };
        if fs.side.is_some() && fs.side_estimated && (ha < 0.0) != fs.pre_meridian {
            // de geschatte pierzijde spreekt de uurhoek tegen: de uurhoek wint
            fs.pre_meridian = ha < 0.0;
        }
    }

    fn unpark_if_needed(&mut self) -> Flow {
        let snap = self.rig.hub.snapshot();
        let parked = snap
            .mount
            .as_ref()
            .and_then(|m| m.status.as_ref())
            .is_some_and(|s| s.parked);
        if !parked {
            return Ok(());
        }
        self.started(Step::Unpark, tr!("Montering ontparkeren").to_string());
        let hub = self.rig.hub.clone();
        let t = self.rig.move_timeout;
        let r = self.blocking(
            |_| 2.0,
            move |c| {
                hub.unpark();
                hub.wait_idle(DeviceKind::Mount, t, c)?;
                hub.set_tracking(true);
                hub.wait_idle(DeviceKind::Mount, t, c)
            },
        );
        self.control(false)?;
        match r {
            Ok(()) => {
                self.finished(Step::Unpark, tr!("Ontparkeerd, volgen aan").to_string());
                Ok(())
            }
            Err(e) => Err(Halt::Abort(tr!(
                "ontparkeren mislukt: {e}",
                e = e.to_string()
            ))),
        }
    }

    /// Centreren met plate solving (stopt het geleiden eerst).
    fn centre(
        &mut self,
        b: &TargetBlock,
        f: &Panel,
        label: &str,
        fs: &mut FieldState,
        after_flip: bool,
    ) -> Flow {
        let Some(solver) = self.rig.solver.clone() else {
            self.warn(
                tr!("Centreren overgeslagen: geen plate solver (sterrencatalogus) beschikbaar.")
                    .to_string(),
            );
            return Ok(());
        };
        self.set_state(RunState::Centring);
        self.started(Step::Centre, tr!("Centreren op {t}", t = label));
        let mut opts = CentreOptions::new(self.rig.solve_settings.clone(), self.rig.optics);
        opts.guider = self.rig.guider.clone();
        opts.slew_timeout = self.rig.move_timeout;
        let target = (f.ra_h * 15.0, f.dec_deg);
        let res = self.centre_run(&solver, target, &opts)?;
        if self.rig.guider.is_some() {
            fs.guiding = false;
        }
        if let Some(rep) = res {
            self.finished(Step::Centre, rep.summary());
            if let (Some(want), Some(a)) = (b.target.camera_angle_deg, rep.attempts.last()) {
                let d = nachtwacht_solve::framing::rotation_advice(want, a.rotation_deg);
                if self.has_rotator() {
                    self.rotate_camera(&solver, target, &opts, want, a.rotation_deg)?;
                } else if d.abs() > 3.0 && !after_flip {
                    self.warn(tr!(
                        "Camerahoek {a}° in plaats van {w}° ({d}° draaien); zonder rotator blijft hij zo.",
                        a = format!("{:.1}", a.rotation_deg),
                        w = format!("{want:.1}"),
                        d = format!("{d:+.1}")
                    ));
                }
            }
        }
        self.note_side(f, fs);
        Ok(())
    }

    /// Eén keer centreren volgens het foutbeleid; `None` = mislukt en het beleid zegt doorgaan.
    fn centre_run(
        &mut self,
        solver: &Arc<SolveService>,
        target: (f64, f64),
        opts: &CentreOptions,
    ) -> Flow<Option<nachtwacht_solve::CentreReport>> {
        let hub = self.rig.hub.clone();
        let p = self.plan.options.errors.centre;
        self.with_policy(Step::Centre, p, tr!("Centreren"), |r| {
            let (hub, solver, opts) = (hub.clone(), solver.clone(), opts.clone());
            let rep = r.blocking(
                |_| 1.0,
                move |c| centre_on_target_and_wait(&hub, &solver, target, &opts, c),
            );
            if rep.ok() {
                Ok(rep)
            } else {
                Err(rep.summary())
            }
        })
    }

    fn has_rotator(&self) -> bool {
        self.rig
            .hub
            .snapshot()
            .rotator
            .is_some_and(|v| v.state.conn == ConnState::Connected && v.status.is_some())
    }

    /// Draai de camera met de rotator naar de gewenste hoek. De rotator krijgt eerst de
    /// gemeten hoek als stand (sync), draait dan het verschil, en een nieuwe plate solve
    /// (met opnieuw centreren) controleert het. Een kader op 180° verder is hetzelfde kader,
    /// dus de draai is nooit meer dan 90°.
    fn rotate_camera(
        &mut self,
        solver: &Arc<SolveService>,
        target: (f64, f64),
        opts: &CentreOptions,
        want: f64,
        measured: f64,
    ) -> Flow {
        use nachtwacht_solve::framing::{norm360, rotation_advice};
        let mut measured = measured;
        for round in 0..ROTATE_ROUNDS {
            let d = rotation_advice(want, measured);
            if d.abs() <= ROTATE_TOLERANCE_DEG {
                if round > 0 {
                    self.finished(
                        Step::Rotator,
                        tr!(
                            "Camerahoek {a}° (gevraagd {w}°)",
                            a = format!("{measured:.1}"),
                            w = format!("{want:.1}")
                        ),
                    );
                }
                return Ok(());
            }
            self.started(
                Step::Rotator,
                tr!(
                    "Camera draaien: {d}° (van {a}° naar {w}°)",
                    d = format!("{d:+.1}"),
                    a = format!("{measured:.1}"),
                    w = format!("{want:.1}")
                ),
            );
            let hub = self.rig.hub.clone();
            let timeout = self.rig.move_timeout;
            let (from, to) = (norm360(measured), norm360(measured + d));
            let r = self.blocking(
                |_| 1.0,
                move |c| {
                    hub.rotator_sync_and_wait(from, timeout, c)?;
                    hub.rotate_and_wait(to, timeout, c)
                },
            );
            self.control(false)?;
            if let Err(e) = r {
                self.failed(
                    Step::Rotator,
                    tr!("doorgaan").as_ref(),
                    tr!("De rotator draaide niet: {e}", e = e.to_string()),
                );
                return Ok(());
            }
            // controleren (en opnieuw centreren: de draai-as ligt zelden precies in het midden)
            let Some(rep) = self.centre_run(solver, target, opts)? else {
                return Ok(());
            };
            let Some(a) = rep.attempts.last() else {
                return Ok(());
            };
            measured = a.rotation_deg;
        }
        let d = rotation_advice(want, measured);
        if d.abs() <= ROTATE_TOLERANCE_DEG {
            self.finished(
                Step::Rotator,
                tr!(
                    "Camerahoek {a}° (gevraagd {w}°)",
                    a = format!("{measured:.1}"),
                    w = format!("{want:.1}")
                ),
            );
        } else {
            self.failed(
                Step::Rotator,
                tr!("doorgaan").as_ref(),
                tr!(
                    "Camerahoek blijft {a}° in plaats van {w}°. Draait de rotator de goede kant op? Zet anders \"omkeren\" aan in zijn driver.",
                    a = format!("{measured:.1}"),
                    w = format!("{want:.1}")
                ),
            );
        }
        Ok(())
    }

    fn start_guiding(&mut self, fs: &mut FieldState) -> Flow {
        let Some(g) = self.rig.guider.clone() else {
            self.warn(tr!("Geleiden overgeslagen: PHD2 is niet verbonden.").to_string());
            return Ok(());
        };
        self.set_state(RunState::StartingGuiding);
        self.started(Step::Guide, tr!("Geleiden starten met PHD2").to_string());
        let p = self.plan.options.errors.guiding;
        let t0 = self.now();
        let r = self.with_policy(Step::Guide, p, tr!("Geleiden starten"), |r| {
            let g = g.clone();
            r.blocking(|_| 1.0, move |c| g.start_with_settings(c))
                .map_err(|e| e.to_string())
        })?;
        fs.guiding = r.is_some();
        fs.lights_since_dither = 0;
        if r.is_some() {
            let s = (self.now() - t0).num_seconds();
            self.finished(
                Step::Guide,
                tr!("Geleiden loopt (tot rust na {s} s)", s = s),
            );
        }
        Ok(())
    }

    fn stop_guiding_quietly(&mut self) {
        if let Some(g) = &self.rig.guider {
            if g.intent() || crate::engine::guider_busy(g) {
                let g = g.clone();
                let t = self.rig.guide_timeout;
                let _ = self.blocking(|_| 1.0, move |_| g.stop_and_wait(t, &CancelToken::new()));
            }
        }
    }

    // ── tussen opnames ──

    #[allow(clippy::too_many_arguments)]
    fn between_frames(
        &mut self,
        b: &TargetBlock,
        bi: usize,
        fi: usize,
        f: &Panel,
        set: &CaptureSet,
        fs: &mut FieldState,
        next: Option<usize>,
    ) -> Flow {
        self.control(true)?;
        self.safety()?;
        let light = set.kind == FrameKind::Light;
        let exp = self.exposure_seconds(set);
        let now = self.now();
        if light {
            // einde van de nacht
            if now + secs(exp + DOWNLOAD_MARGIN_S) > self.night_end {
                return Err(Halt::NightOver(tr!(
                    "de volgende opname zou na het einde van de nacht ({t}) eindigen",
                    t = self.night().local_hm(self.night_end)
                )));
            }
            self.stop_conditions(b, bi, f, exp, next)?;
            if self.plan.options.flip.enabled && b.options.slew {
                self.flip_if_due(b, f, fs, exp)?;
            }
            if fs.cloud_wait.is_some() {
                // bewolkt: niet ditheren, scherpstellen of het geleiden herstellen (dat lukt
                // toch niet); wachten en dan een proefopname
                return self.wait_for_sky(b, bi, f, fs, exp, next);
            }
            if fs.guiding {
                self.ensure_guiding(fs)?;
            }
            self.autofocus_if_due(set, fs)?;
            self.dither_if_due(b, fs)?;
            self.drift_if_due(b, f, fs)?;
            // herstellen, ditheren of opnieuw centreren kan minuten duren: daarna opnieuw
            // kijken of de opname nog voor het einde van de nacht en binnen de voorwaarden past
            let later = self.now();
            if later - now > secs(RECHECK_AFTER_S) {
                if later + secs(exp + DOWNLOAD_MARGIN_S) > self.night_end {
                    return Err(Halt::NightOver(tr!(
                        "de volgende opname zou na het einde van de nacht ({t}) eindigen",
                        t = self.night().local_hm(self.night_end)
                    )));
                }
                self.stop_conditions(b, bi, f, exp, next)?;
            }
        }
        self.update_eta(b, bi, fi, exp, fs);
        Ok(())
    }

    /// Bewolkt: wacht tot de volgende proefopname, of geef het doel op.
    fn wait_for_sky(
        &mut self,
        b: &TargetBlock,
        bi: usize,
        f: &Panel,
        fs: &mut FieldState,
        exp: f64,
        next: Option<usize>,
    ) -> Flow {
        let g = self.plan.options.clouds;
        let since = fs.cloud_wait.unwrap_or_else(|| self.now());
        if let Some(max) = g.give_up_min {
            if self.now() - since >= secs(max * 60.0) {
                return Err(Halt::Skip(tr!(
                    "na {m} minuten nog steeds bewolkt",
                    m = format!("{max:.0}")
                )));
            }
        }
        self.set_state(RunState::Clouds);
        let until = self.now() + secs(g.probe_every_s.max(10.0));
        self.wait_until(until, true)?;
        self.safety()?;
        if self.now() + secs(exp + DOWNLOAD_MARGIN_S) > self.night_end {
            return Err(Halt::NightOver(tr!(
                "de volgende opname zou na het einde van de nacht ({t}) eindigen",
                t = self.night().local_hm(self.night_end)
            )));
        }
        self.stop_conditions(b, bi, f, exp, next)
    }

    /// Melding voor de telefoon, op een eigen draad (de server kan traag zijn).
    fn push(&self, event: nachtwacht_core::push::Event, title: String, body: String) {
        let hooks = self.rig.hooks.clone();
        std::thread::spawn(move || hooks.push(event, &title, &body));
    }

    fn exposure_seconds(&self, set: &CaptureSet) -> f64 {
        if set.kind == FrameKind::Bias {
            self.camera_caps()
                .map(|c| c.exposure_min_s)
                .unwrap_or(0.0)
                .max(0.0)
        } else {
            set.exposure_s.max(0.0)
        }
    }

    fn camera_caps(&self) -> Option<CameraCaps> {
        self.rig.hub.snapshot().camera.and_then(|c| c.caps)
    }

    fn stop_conditions(
        &mut self,
        b: &TargetBlock,
        bi: usize,
        f: &Panel,
        exp: f64,
        next: Option<usize>,
    ) -> Flow {
        let def = self.plan.options.min_altitude_deg;
        let now = self.now();
        let end = now + secs(exp + DOWNLOAD_MARGIN_S);
        for t in [now, end] {
            let v = sky::check(
                &b.stop,
                &self.rig.site,
                self.night(),
                f.ra_h,
                f.dec_deg,
                t,
                def,
            );
            if let Some(r) = v.reason() {
                return Err(Halt::Skip(if t == now {
                    tr!("stopvoorwaarde: {r}", r = r)
                } else {
                    tr!("stopvoorwaarde bij het eind van de opname: {r}", r = r)
                }));
            }
        }
        let bp = &self.cp.blocks[bi];
        if let Some(m) = b.stop.max_integration_min {
            if bp.integration_s + exp > m * 60.0 + 1e-6 {
                return Err(Halt::Skip(tr!(
                    "{m} minuten belicht",
                    m = format!("{:.0}", bp.integration_s / 60.0)
                )));
            }
        }
        if let Some(h) = b.stop.project_hours {
            let earlier = self.earlier_s.get(bi).copied().unwrap_or(0.0);
            if earlier + bp.integration_s + exp > h * 3600.0 + 1e-6 {
                return Err(Halt::Skip(tr!(
                    "het totaal van {h} uur over alle nachten is gehaald",
                    h = format!("{h:.1}")
                )));
            }
        }
        if b.stop.until_next_target {
            if let Some(j) = next {
                let nb = &self.plan.blocks[j];
                let p = nb.target.fields()[0].clone();
                let v = sky::check(
                    &nb.start,
                    &self.rig.site,
                    self.night(),
                    p.ra_h,
                    p.dec_deg,
                    now,
                    def,
                );
                if v.is_ok() {
                    return Err(Halt::Skip(tr!(
                        "het volgende doel ({t}) kan beginnen",
                        t = nb.target.name.clone()
                    )));
                }
            }
        }
        Ok(())
    }

    // ── veiligheid ──

    fn safety(&mut self) -> Flow {
        let s = self.plan.options.safety.clone();
        // schijf
        if let Some(free) = (self.rig.free_bytes)(&self.dir) {
            let gb = free as f64 / 1e9;
            if gb < s.min_free_gb {
                self.safety_action(
                    s.on_disk_low,
                    tr!(
                        "nog maar {g} GB vrij op de schijf (grens {m} GB)",
                        g = format!("{gb:.1}"),
                        m = format!("{:.1}", s.min_free_gb)
                    ),
                )?;
            }
        }
        // apparaten
        for kind in [DeviceKind::Mount, DeviceKind::Camera] {
            if !self.rig.hub.is_attached(kind) {
                continue;
            }
            if !self.connected(kind) {
                let name = nachtwacht_devices::manager::kind_label(kind);
                self.warn(tr!(
                    "{d} is de verbinding kwijt; wachten (hoogstens {m} min) of hij terugkomt",
                    d = name,
                    m = format!("{:.0}", s.device_wait_min)
                ));
                let until = std::time::Instant::now()
                    + StdDuration::from_secs_f64(s.device_wait_min.max(0.0) * 60.0);
                while !self.connected(kind) && std::time::Instant::now() < until {
                    self.control(false)?;
                    std::thread::sleep(StdDuration::from_millis(50));
                }
                if self.connected(kind) {
                    self.info(tr!("{d} is terug", d = name));
                } else {
                    self.safety_action(
                        s.on_device_lost,
                        tr!("{d} is de verbinding kwijt", d = name),
                    )?;
                }
            }
        }
        let snap = self.rig.hub.snapshot();
        // accu
        if let Some(pct) = snap
            .camera
            .as_ref()
            .and_then(|c| c.status.as_ref())
            .and_then(|s| s.battery_pct)
        {
            if pct < s.battery_stop_pct {
                self.safety_action(s.on_battery_low, tr!("accu van de camera op {p}%", p = pct))?;
            } else if pct < s.battery_warn_pct && !self.battery_warned {
                self.battery_warned = true;
                self.warn(tr!("Accu van de camera op {p}%", p = pct));
            }
        }
        // volgen
        if self.tracking_expected {
            if let Some(st) = snap.mount.as_ref().and_then(|m| m.status.as_ref()) {
                if !st.tracking && !st.parked && !st.slewing {
                    self.warn(
                        tr!("De montering volgt niet meer; volgen weer aanzetten").to_string(),
                    );
                    let hub = self.rig.hub.clone();
                    let r = self.blocking(
                        |_| 0.5,
                        move |c| {
                            hub.set_tracking(true);
                            hub.wait_idle(DeviceKind::Mount, StdDuration::from_secs(30), c)
                        },
                    );
                    let tracking = self
                        .rig
                        .hub
                        .snapshot()
                        .mount
                        .and_then(|m| m.status)
                        .is_some_and(|s| s.tracking);
                    if r.is_err() || !tracking {
                        self.safety_action(
                            s.on_tracking_stopped,
                            tr!("de montering volgt niet meer").to_string(),
                        )?;
                    }
                }
            }
        }
        Ok(())
    }

    fn connected(&self, kind: DeviceKind) -> bool {
        self.rig
            .hub
            .snapshot()
            .state(kind)
            .is_some_and(|s| s.conn == ConnState::Connected)
    }

    fn safety_action(&mut self, a: SafetyAction, reason: String) -> Flow {
        match a {
            SafetyAction::Warn => {
                self.say(
                    Level::Warn,
                    EventKind::StepFailed {
                        step: Step::Safety,
                        action: tr!("melden").to_string(),
                    },
                    reason,
                );
                Ok(())
            }
            SafetyAction::Pause => {
                self.failed(Step::Safety, tr!("pauzeren"), reason.clone());
                self.paused(Some(reason))
            }
            SafetyAction::Abort => {
                self.failed(Step::Safety, tr!("nacht stoppen"), reason.clone());
                Err(Halt::Abort(reason))
            }
        }
    }

    // ── meridian flip ──

    fn flip_if_due(&mut self, b: &TargetBlock, f: &Panel, fs: &mut FieldState, exp: f64) -> Flow {
        if !fs.pre_meridian || fs.flipped {
            self.snap(|s| s.flip_at = None);
            return Ok(());
        }
        let fl = self.plan.options.flip.clone();
        let now = self.now();
        let at = sky::flip_time(&self.rig.site, f.ra_h, f.dec_deg, now, fl.minutes_past);
        self.snap(|s| s.flip_at = Some(at));
        let end = now + secs(exp + DOWNLOAD_MARGIN_S);
        if end <= at {
            return Ok(());
        }
        if now < at {
            let wait = (at - now).num_seconds() as f64 / 60.0;
            if wait > fl.max_wait_min {
                self.warn(tr!(
                    "Wachten op de meridian flip duurt {m} min (langer dan {x} min ingesteld); de opname zou anders over het flipmoment gaan.",
                    m = format!("{wait:.0}"),
                    x = format!("{:.0}", fl.max_wait_min)
                ));
            }
            self.set_state(RunState::WaitingForFlip);
            self.started(
                Step::Flip,
                tr!(
                    "Wachten op de meridian flip om {t} ({m} min)",
                    t = self.night().local_hm(at),
                    m = format!("{wait:.0}")
                ),
            );
            self.wait_until(at, true)?;
        }
        self.flip(b, f, fs)
    }

    fn flip(&mut self, b: &TargetBlock, f: &Panel, fs: &mut FieldState) -> Flow {
        let fl = self.plan.options.flip.clone();
        let label = Self::field_label(b, f);
        self.set_state(RunState::Flipping);
        self.started(Step::Flip, tr!("Meridian flip voor {t}", t = label.clone()));
        let before = fs.side;
        // 1. geleiden stoppen
        if let Some(g) = self.rig.guider.clone() {
            if fs.guiding || g.intent() {
                let t = self.rig.guide_timeout;
                let r = self.blocking(|_| 1.0, move |c| g.stop_and_wait(t, c));
                self.control(false)?;
                if let Err(e) = r {
                    self.warn(tr!("Geleiden stoppen voor de flip: {e}", e = e.to_string()));
                }
                fs.guiding = false;
            }
        }
        // 2. zeker voorbij de meridiaan
        let ha = self.rig.site.hour_angle_h(f.ra_h, f.dec_deg, self.now());
        if ha <= 0.0 {
            let at =
                self.rig.site.meridian_near(f.ra_h, f.dec_deg, self.now()) + Duration::seconds(30);
            self.wait_until(at, false)?;
        }
        // 3. opnieuw richten: de montering flipt
        let mut result = self.slew(f);
        self.control(false)?;
        if result.is_ok() {
            self.note_side(f, fs);
            // 4. pierzijde controleren
            if fl.verify_pier_side {
                match (before, fs.side, fs.side_estimated) {
                    (Some(a), Some(c), false) if a == c => {
                        result = Err(tr!(
                            "de pierzijde is na het richten nog steeds {s}: de montering heeft niet geflipt",
                            s = side_name(c)
                        ));
                    }
                    (_, Some(c), false) => self.info(tr!("Pierzijde nu {s}", s = side_name(c))),
                    (_, Some(c), true) => self.info(tr!(
                        "Pierzijde (geschat door de montering) nu {s}",
                        s = side_name(c)
                    )),
                    _ => self.info(
                        tr!("De montering meldt geen pierzijde; flip niet te controleren")
                            .to_string(),
                    ),
                }
            }
        }
        if let Err(e) = result {
            return self.flip_failed(e);
        }
        fs.flipped = true;
        fs.pre_meridian = false;
        self.snap(|s| s.flip_at = None);
        // 5. uitdempen, centreren
        if fl.settle_s > 0.0 {
            let until = self.now() + secs(fl.settle_s);
            self.wait_until(until, false)?;
        }
        if fl.recentre && b.options.recentre_after_flip && b.options.centre {
            self.centre(b, f, &label, fs, true)?;
            if !fs.flipped {
                return self.flip_failed(tr!("centreren na de flip mislukt").to_string());
            }
        }
        // 5b. scherpstellen (de buis hangt nu anders)
        self.autofocus_after_flip(fs)?;
        // 6. PHD2: kalibratie omdraaien, geleiden opnieuw
        if b.options.guide {
            if let Some(g) = self.rig.guider.clone() {
                if !fl.phd2_flips_itself {
                    match g.flip_calibration() {
                        Ok(()) => self.info(tr!("PHD2: kalibratie omgedraaid voor de nieuwe pierzijde").to_string()),
                        Err(e) => self.warn(tr!(
                            "PHD2: kalibratie omdraaien mislukt ({e}); PHD2 kalibreert zo nodig opnieuw",
                            e = e.to_string()
                        )),
                    }
                }
                self.start_guiding(fs)?;
            }
        }
        self.push(
            nachtwacht_core::push::Event::Flip,
            tr!("Meridian flip klaar").to_string(),
            tr!("Meridian flip klaar voor {t}", t = label.clone()),
        );
        self.finished(Step::Flip, tr!("Meridian flip klaar voor {t}", t = label));
        Ok(())
    }

    fn flip_failed(&mut self, e: String) -> Flow {
        let fl = &self.plan.options.flip;
        match fl.on_failure {
            FlipFailure::ParkAndAbort => {
                self.failed(
                    Step::Flip,
                    tr!("parkeren en stoppen"),
                    tr!("Meridian flip mislukt: {e}", e = e.clone()),
                );
                Err(Halt::Abort(tr!("meridian flip mislukt: {e}", e = e)))
            }
            FlipFailure::SkipTarget => {
                self.failed(
                    Step::Flip,
                    tr!("doel overslaan"),
                    tr!("Meridian flip mislukt: {e}", e = e.clone()),
                );
                Err(Halt::Skip(tr!("meridian flip mislukt: {e}", e = e)))
            }
        }
    }

    // ── geleiden, dither, drift ──

    fn ensure_guiding(&mut self, fs: &mut FieldState) -> Flow {
        let Some(g) = self.rig.guider.clone() else {
            return Ok(());
        };
        if g.client().state() == AppState::Guiding {
            return Ok(());
        }
        self.set_state(RunState::Recovering);
        self.started(
            Step::GuideRecovery,
            tr!(
                "PHD2 leidt niet (toestand {s}); herstellen",
                s = g.client().state().wire_name()
            ),
        );
        let p = self.plan.options.errors.guiding;
        let r = self.with_policy(Step::GuideRecovery, p, tr!("Geleiden herstellen"), |r| {
            let g = g.clone();
            r.blocking(
                |_| 1.0,
                move |c| {
                    match g.ensure_guiding(c) {
                        Ok(()) => Ok(()),
                        // na opgeven of gestopt: opnieuw starten
                        Err(_) => g.start_with_settings(c).map(|_| ()),
                    }
                },
            )
            .map_err(|e| e.to_string())
        })?;
        match r {
            Some(()) => {
                fs.lights_since_dither = 0;
                self.finished(Step::GuideRecovery, tr!("Geleiden hersteld").to_string());
            }
            None => {
                fs.guiding = false;
                self.warn(tr!("Verder zonder geleiden").to_string());
            }
        }
        Ok(())
    }

    fn dither_every(&self, b: &TargetBlock) -> u32 {
        b.options.dither_every.unwrap_or_else(|| {
            self.rig
                .guider
                .as_ref()
                .map(|g| g.settings().dither_every)
                .unwrap_or(0)
        })
    }

    fn dither_if_due(&mut self, b: &TargetBlock, fs: &mut FieldState) -> Flow {
        let every = self.dither_every(b);
        if !fs.guiding || !phd2::guider::should_dither(fs.lights_since_dither as u64, every) {
            let left = (every > 0 && fs.guiding).then(|| every - fs.lights_since_dither % every);
            self.snap(|s| s.dither_in = left);
            return Ok(());
        }
        let Some(g) = self.rig.guider.clone() else {
            return Ok(());
        };
        self.set_state(RunState::Dithering);
        self.started(Step::Dither, tr!("Ditheren").to_string());
        let p = self.plan.options.errors.dither;
        let t0 = self.now();
        let r = self.with_policy(Step::Dither, p, tr!("Ditheren"), |r| {
            let g = g.clone();
            r.blocking(|_| 1.0, move |c| g.dither_with_settings(c))
                .map_err(|e| e.to_string())
        })?;
        fs.lights_since_dither = 0;
        if r.is_some() {
            let s = (self.now() - t0).num_seconds();
            self.finished(Step::Dither, tr!("Geditherd, tot rust na {s} s", s = s));
        }
        Ok(())
    }

    fn drift_if_due(&mut self, b: &TargetBlock, f: &Panel, fs: &mut FieldState) -> Flow {
        let Some(d) = b.options.drift else {
            return Ok(());
        };
        if d.every_frames == 0 || fs.lights_since_drift < d.every_frames || !b.options.centre {
            return Ok(());
        }
        let (Some(solver), Some(frame)) = (self.rig.solver.clone(), fs.last_light.clone()) else {
            return Ok(());
        };
        fs.lights_since_drift = 0;
        self.set_state(RunState::DriftCheck);
        self.started(
            Step::DriftCheck,
            tr!("Driftcontrole: laatste opname oplossen").to_string(),
        );
        let (hub, set, optics) = (
            self.rig.hub.clone(),
            self.rig.solve_settings.clone(),
            self.rig.optics,
        );
        let r = self.blocking(
            |_| 1.0,
            move |c| solver.solve_current(&hub, &frame, &optics, &set, &set.solve_options(c, None)),
        );
        self.control(false)?;
        match r {
            Ok(rec) => {
                let off = rec.solution.offset_to(f.ra_h * 15.0, f.dec_deg);
                let sep = off.separation_arcsec;
                if sep > d.max_arcsec {
                    self.finished(
                        Step::DriftCheck,
                        tr!(
                            "Doel {s}″ verschoven (grens {m}″): opnieuw centreren",
                            s = format!("{sep:.0}"),
                            m = format!("{:.0}", d.max_arcsec)
                        ),
                    );
                    let label = Self::field_label(b, f);
                    let was = fs.guiding;
                    self.centre(b, f, &label, fs, false)?;
                    if was && b.options.guide {
                        self.start_guiding(fs)?;
                    }
                } else {
                    self.finished(
                        Step::DriftCheck,
                        tr!("Doel {s}″ van het midden: goed", s = format!("{sep:.0}")),
                    );
                }
            }
            Err(e) => self.failed(
                Step::DriftCheck,
                tr!("doorgaan"),
                tr!("Driftcontrole: oplossen mislukt ({e})", e = e.to_string()),
            ),
        }
        Ok(())
    }

    fn update_eta(&self, b: &TargetBlock, bi: usize, fi: usize, exp: f64, fs: &FieldState) {
        let now = self.now();
        let left: f64 = b
            .sets
            .iter()
            .zip(&self.cp.blocks[bi].fields[fi].sets)
            .filter(|(s, _)| s.enabled)
            .map(|(s, p)| s.count.saturating_sub(p.done) as f64 * (s.exposure_s + self.overhead_s))
            .sum();
        let fields_left = b.target.fields().len().saturating_sub(fi + 1) as f64;
        let per_field: f64 = b
            .sets
            .iter()
            .filter(|s| s.enabled)
            .map(|s| s.count as f64 * (s.exposure_s + self.overhead_s))
            .sum();
        let mut block_eta = now + secs(left + fields_left * per_field);
        if b.options.repeat {
            block_eta = self.night_end;
        }
        let block_eta = block_eta.min(self.night_end);
        // de rest van de nacht: de andere blokken die nog moeten
        let mut night_eta = block_eta;
        for (j, ob) in self.plan.active_blocks() {
            if j <= bi || self.cp.blocks[j].finished {
                continue;
            }
            if ob.options.repeat {
                night_eta = self.night_end;
                break;
            }
            let t: f64 = ob
                .sets
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.count as f64 * (s.exposure_s + self.overhead_s))
                .sum::<f64>()
                * ob.target.fields().len() as f64;
            night_eta += secs(t);
        }
        let night_eta = night_eta.min(self.night_end);
        let flip_at = lock(&self.sh.inner).snap.flip_at;
        let mut trig = NextTrigger {
            kind: TriggerKind::NightEnd,
            at: Some(self.night_end),
            after_frames: None,
        };
        if let Some(fa) = flip_at.filter(|_| fs.pre_meridian && !fs.flipped) {
            if fa < self.night_end && fa < block_eta {
                trig = NextTrigger {
                    kind: TriggerKind::MeridianFlip,
                    at: Some(fa),
                    after_frames: None,
                };
            }
        }
        if trig.kind == TriggerKind::NightEnd && block_eta < self.night_end {
            trig = NextTrigger {
                kind: TriggerKind::BlockEnd,
                at: Some(block_eta),
                after_frames: None,
            };
        }
        let every = self.dither_every(b);
        let dither_in = (every > 0 && fs.guiding).then(|| every - fs.lights_since_dither % every);
        let _ = exp;
        self.snap(|s| {
            s.block_eta = Some(block_eta);
            s.night_eta = Some(night_eta);
            s.next_trigger = Some(trig);
            s.dither_in = dither_in;
        });
    }

    // ── een opname ──

    fn resolve_gain(&self, set: &CaptureSet) -> Result<Option<i32>, String> {
        let Some(iso) = set.iso else {
            return Ok(set.gain);
        };
        match self.camera_caps().map(|c| c.gain) {
            Some(GainMode::List(names)) => names
                .iter()
                .position(|n| number_in(n) == Some(iso as i64))
                .map(|i| Some(i as i32))
                .ok_or_else(|| tr!("de camera kent ISO {i} niet", i = iso)),
            _ => Ok(set.gain),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn capture(
        &mut self,
        b: &TargetBlock,
        bi: usize,
        fi: usize,
        si: usize,
        f: &Panel,
        set: &CaptureSet,
        fs: &mut FieldState,
    ) -> Flow {
        let label = Self::field_label(b, f);
        let gain = match self.resolve_gain(set) {
            Ok(g) => g,
            Err(e) => return Err(Halt::Skip(e)),
        };
        let (done, total) = {
            let sp = &self.cp.blocks[bi].fields[fi].sets[si];
            (sp.done, set.count)
        };
        let set_label = set.label();
        self.snap(|s| {
            s.set = Some(set_label.clone());
            s.frame = Some((done + 1, planned_through(done + 1, total)));
        });
        // het flatpaneel: aan voor flats, klep dicht voor darks en bias, anders vrij
        let panel_ready = match set.kind {
            FrameKind::Flat => self.panel_for_flats()?,
            FrameKind::Dark | FrameKind::Bias => self.panel_for_darks()?,
            _ => {
                self.panel_release()?;
                false
            }
        };
        let flat_prompt = set.kind == FrameKind::Flat && done == 0 && !panel_ready;
        if flat_prompt
            && !self.ask(
                tr!(
                    "Leg het flatpaneel op de telescoop en zet het aan voor {t}, en bevestig.",
                    t = label.clone()
                ),
                FLAT_PROMPT_MIN,
            )?
        {
            self.cp.blocks[bi].fields[fi].sets[si].done = total;
            self.warn(tr!("Flats voor {t} overgeslagen", t = label.clone()));
            return self.save_checkpoint();
        }
        let key = format!("{bi}/{fi}/{si}");
        if set.auto_flat() && !self.flat_exposures.contains_key(&key) {
            // de flats-assistent zoekt de belichting (ook na een herstart midden in de set)
            match self.find_flat_exposure(set, &label) {
                Some(t) => {
                    self.flat_exposures.insert(key.clone(), t);
                }
                None => {
                    self.cp.blocks[bi].fields[fi].sets[si].done = total;
                    self.warn(tr!("Flats voor {t} overgeslagen", t = label.clone()));
                    return self.save_checkpoint();
                }
            }
        }
        let seconds = match self.flat_exposures.get(&key) {
            Some(t) if set.auto_flat() => *t,
            _ => self.exposure_seconds(set),
        };
        let e = Exposure {
            seconds,
            light: set.kind.light_path(),
            bin: set.bin.max(1),
            gain,
            offset: set.offset,
            subframe: None,
        };
        // belichten, met het foutbeleid
        self.set_state(RunState::Exposing);
        let gw = self.guide_window();
        let t_start = self.now();
        let p = self.plan.options.errors.exposure;
        let what = tr!(
            "{k} {i}/{n} van {t} ({s} s)",
            k = set.kind.label(),
            i = done + 1,
            n = total,
            t = label.clone(),
            s = format!("{seconds}")
        );
        self.started(Step::Expose, what.clone());
        let frame = self.with_policy(Step::Expose, p, &what, |r| r.expose(e.clone()))?;
        self.snap(|s| s.exposure = None);
        let Some(frame) = frame else {
            // doorgaan: deze opname telt als gedaan (zonder bestand), anders blijft hij hangen
            self.cp.blocks[bi].fields[fi].sets[si].done += 1;
            return self.save_checkpoint();
        };
        let elapsed = (self.now() - t_start).num_milliseconds() as f64 / 1000.0;
        self.overhead_s = (0.7 * self.overhead_s + 0.3 * (elapsed - seconds).max(0.0)).max(1.0);
        // geleiden tijdens de opname
        let (rms, in_px, lost, unsettled) = if fs.guiding && set.kind == FrameKind::Light {
            self.guide_quality(gw)
        } else {
            (None, false, false, false)
        };
        let too_rough = self
            .plan
            .options
            .max_rms_arcsec
            .zip(rms)
            .is_some_and(|(m, r)| !in_px && r > m);
        // bewaren
        let dir = self.set_dir(b, f, set);
        let mut info = self.rig.capture.clone();
        let snapinfo = CaptureInfo::from_snapshot(&self.rig.hub.snapshot());
        info.ra_dec_j2000 = snapinfo.ra_dec_j2000;
        info.alt_az = snapinfo.alt_az;
        info.pier_side = snapinfo.pier_side;
        info.focuser_position = snapinfo.focuser_position;
        info.focuser_temp_c = snapinfo.focuser_temp_c;
        info.filter = set.filter.clone().or(snapinfo.filter);
        info.gain_names = snapinfo.gain_names;
        info.object = Some(label.clone());
        let fmt = set.save;
        let kind = set.kind;
        let fr = frame.clone();
        let p = self.plan.options.errors.save;
        let paths = self.with_policy(Step::Save, p, tr!("Opslaan"), |_| {
            save_frame(&fr, &info, &dir, fmt, kind)
        })?;
        let Some(paths) = paths else {
            self.cp.blocks[bi].fields[fi].sets[si].done += 1;
            return self.save_checkpoint();
        };
        let max_adu = self.camera_caps().map(|c| c.max_adu).unwrap_or(0);
        let st = capture::stats(&frame, max_adu);
        let bad = lost || unsettled || too_rough;
        // wolkenwacht
        let track = fs.clouds.get(&si).copied().unwrap_or_default();
        let clouded =
            set.kind == FrameKind::Light && track.clouded(st.stars, &self.plan.options.clouds);
        let bp = &self.cp.blocks[bi];
        let retake = !clouded
            && bad
            && b.options.retake_bad_frames
            && set.kind == FrameKind::Light
            && bp.retakes < b.options.max_retakes;
        let index = self.cp.blocks[bi].fields[fi].sets[si].files.len() as u32 + 1;
        let mut rec = FrameRecord {
            block: Some(bi),
            target: b.target.name.clone(),
            field: f.name.clone(),
            set: set.label(),
            kind: set.kind,
            index,
            of: planned_through(index, total),
            paths: paths.clone(),
            start: frame.start,
            exposure_s: frame.exposure_s,
            hfr_px: st.hfr_px,
            stars: st.stars,
            background_adu: st.median,
            guide_rms: rms,
            rms_in_pixels: in_px,
            guiding_lost: lost,
            unsettled: unsettled || too_rough,
            retaken: retake,
            clouded,
            pier_side: info.pier_side,
        };
        // voortgang
        let sp = &mut self.cp.blocks[bi].fields[fi].sets[si];
        if clouded {
            // telt niet mee en gaat opzij; de gewone grens op overdoen blijft buiten spel
            let moved = move_rejected(&paths, &dir);
            rec.paths = moved.clone();
            sp.retaken
                .extend(moved.iter().map(|p| p.display().to_string()));
            self.frames_retaken += 1;
        } else if retake {
            let moved = move_rejected(&paths, &dir);
            rec.paths = moved.clone();
            sp.retaken
                .extend(moved.iter().map(|p| p.display().to_string()));
            self.cp.blocks[bi].retakes += 1;
            self.frames_retaken += 1;
        } else {
            sp.done += 1;
            if let Some(p) = paths.first() {
                sp.files.push(p.display().to_string());
            }
            if set.kind == FrameKind::Light {
                self.cp.blocks[bi].integration_s += frame.exposure_s;
            }
            self.frames_saved += 1;
        }
        if set.kind == FrameKind::Light {
            fs.lights_since_dither += 1;
            fs.lights_since_drift += 1;
            fs.last_light = Some(frame.clone());
            if !retake && !clouded {
                self.note_focus_hfr(fs, st.hfr_px);
                fs.clouds.entry(si).or_default().note(st.stars);
            }
        }
        match (clouded, fs.cloud_wait) {
            (true, None) => {
                fs.cloud_wait = Some(self.now());
                let text = tr!(
                    "Bewolkt bij {t}: {a} sterren tegen gewoonlijk {b}. Wachten tot het opklaart; elke {s} s een proefopname.",
                    t = label.clone(),
                    a = st.stars,
                    b = format!("{:.0}", track.best),
                    s = format!("{:.0}", self.plan.options.clouds.probe_every_s)
                );
                self.warn(text.clone());
                self.push(
                    nachtwacht_core::push::Event::Clouds,
                    tr!("Bewolkt: de nacht wacht").to_string(),
                    text,
                );
            }
            (false, Some(since)) if set.kind == FrameKind::Light => {
                fs.cloud_wait = None;
                fs.lights_since_dither = 0;
                let text = tr!(
                    "Opgeklaard na {m} minuten: {t} gaat verder.",
                    m = format!("{:.0}", (self.now() - since).num_seconds() as f64 / 60.0),
                    t = label.clone()
                );
                self.info(text.clone());
                self.push(
                    nachtwacht_core::push::Event::Clouds,
                    tr!("Opgeklaard: de nacht gaat verder").to_string(),
                    text,
                );
            }
            _ => {}
        }
        self.save_checkpoint()?;
        let text = frame_text(&rec);
        let level = if bad || clouded {
            Level::Warn
        } else {
            Level::Info
        };
        self.snap(|s| s.last_frame = Some(rec.clone()));
        self.say(level, EventKind::FrameSaved(Box::new(rec)), text);
        Ok(())
    }

    /// Automatische flats: zoek de belichting met de flats-assistent. `None` = niet gelukt
    /// (staat in het logboek).
    fn find_flat_exposure(&mut self, set: &CaptureSet, label: &str) -> Option<f64> {
        let o = crate::flats::FlatOptions {
            iso: set.iso,
            gain: set.gain,
            bin: set.bin.max(1),
            filter: set.filter.clone(),
            ..crate::flats::FlatOptions::default()
        };
        let start = if set.exposure_s > 0.0 {
            set.exposure_s
        } else {
            crate::flats::FlatSource::Panel.first_exposure_s()
        };
        self.info(tr!(
            "Flats voor {t}: belichting zoeken…",
            t = label.to_string()
        ));
        let hub = self.rig.hub.clone();
        let tries: Mutex<Vec<crate::flats::FlatTry>> = Mutex::new(vec![]);
        let r = self.blocking(
            |_| 0.5,
            |c| crate::flats::find_exposure(&hub, &o, start, c, |t| lock(&tries).push(t.clone())),
        );
        for t in lock(&tries).iter() {
            self.info(tr!(
                "Proef {t}: {l}",
                t = crate::flats::exposure_text(t.exposure_s),
                l = t.levels.text()
            ));
        }
        match r {
            Ok(t) => {
                self.info(tr!(
                    "Belichting gevonden: {t} ({l}).",
                    t = crate::flats::exposure_text(t.exposure_s),
                    l = t.levels.text()
                ));
                Some(t.exposure_s)
            }
            Err(e) => {
                self.warn(e.to_string());
                None
            }
        }
    }

    /// Zet het filter van de set voor de camera. Zonder filterwiel gebeurt er niets (de naam
    /// gaat alleen de header in). `false` = het filter zit niet in het wiel of het wisselen
    /// mislukte: deze set overslaan in plaats van met het verkeerde filter belichten.
    fn select_filter(&mut self, set: &CaptureSet, label: &str) -> Flow<bool> {
        let Some(want) = set
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty())
        else {
            return Ok(true);
        };
        let snap = self.rig.hub.snapshot();
        let Some(st) = snap.filter_wheel.as_ref().and_then(|v| v.status.clone()) else {
            if !self.filter_warned {
                self.filter_warned = true;
                self.info(tr!(
                    "Er is geen filterwiel verbonden: het filter ({f}) wissel je zelf; de naam gaat wel de header in.",
                    f = want
                ));
            }
            return Ok(true);
        };
        let Some(idx) = find_filter(&st.names, want) else {
            self.warn(tr!(
                "Filter {f} zit niet in het filterwiel ({n}): set {s} van {t} overgeslagen",
                f = want,
                n = st.names.join(", "),
                s = set.label(),
                t = label
            ));
            return Ok(false);
        };
        if st.position == Some(idx) {
            return Ok(true);
        }
        let name = st.names[idx].clone();
        self.started(Step::Filter, tr!("Filter {f}", f = name.clone()));
        let p = self.plan.options.errors.exposure;
        let timeout = self.rig.move_timeout;
        let what = tr!("Filter wisselen naar {f}", f = name.clone());
        let r = self.with_policy(Step::Filter, p, &what, |r| {
            let hub = r.rig.hub.clone();
            r.blocking(|_| 1.0, move |c| hub.set_filter_and_wait(idx, timeout, c))
                .map_err(|e| e.to_string())
        });
        match r {
            Ok(Some(())) => {}
            Ok(None) => {
                self.warn(tr!(
                    "Filter wisselen mislukt: set {s} van {t} overgeslagen",
                    s = set.label(),
                    t = label
                ));
                return Ok(false);
            }
            Err(h) => return Err(h),
        }
        self.say(
            Level::Info,
            EventKind::StepFinished(Step::Filter),
            tr!("Filter {f} staat voor de camera", f = name),
        );
        // focus bijstellen met het verschil in focusoffset tussen de twee filters
        let off = |i: usize| st.focus_offsets.get(i).copied().unwrap_or(0);
        let shift = st.position.map(|old| off(idx) - off(old)).unwrap_or(0);
        let focuser = snap.focuser.as_ref().and_then(|v| v.status.clone());
        if let (true, Some(fst)) = (shift != 0, focuser) {
            let hub = self.rig.hub.clone();
            let target = fst.position + shift;
            let r = self.blocking(
                |_| 1.0,
                move |c| hub.focus_move_and_wait(target, timeout, c),
            );
            self.control(false)?;
            match r {
                Ok(()) => self.info(tr!(
                    "Focus bijgesteld voor het filter: {s} stappen, nu {p}",
                    s = format!("{shift:+}"),
                    p = target
                )),
                Err(e) => self.failed(
                    Step::Filter,
                    tr!("doorgaan").as_ref(),
                    tr!(
                        "Focus bijstellen voor het filter mislukt: {e}",
                        e = e.to_string()
                    ),
                ),
            }
        }
        Ok(true)
    }

    /// Belicht en wacht; de klok springt mee (proefdraaien) tot het eind van de belichting.
    fn expose(&self, e: Exposure) -> Result<Arc<Frame>, String> {
        let seconds = e.seconds;
        let started = self.now();
        let end = started + secs(seconds);
        self.snap(|s| {
            s.exposure = Some(ExposureProgress {
                started,
                seconds,
                remaining_s: seconds,
            })
        });
        let hub = self.rig.hub.clone();
        // tijdens het belichten springt de klok hoogstens tot het eind van de belichting
        let r = self.blocking(
            |me| {
                let now = me.now();
                let rem = (end - now).num_milliseconds() as f64 / 1000.0;
                me.snap(|s| {
                    if let Some(x) = s.exposure.as_mut() {
                        x.remaining_s = rem.max(0.0);
                    }
                });
                rem.max(0.05)
            },
            move |c| hub.expose_and_wait(e, c),
        );
        r.map_err(|e| match e {
            DeviceError::Cancelled(_) => tr!("afgebroken").to_string(),
            e => e.to_string(),
        })
    }

    fn guide_window(&self) -> Option<f64> {
        self.rig
            .guider
            .as_ref()
            .map(|g| g.client().status().last_event_t)
    }

    /// RMS (″ of px), in pixels?, ster kwijt, niet tot rust, over het venster sinds `t0`.
    fn guide_quality(&self, t0: Option<f64>) -> (Option<f64>, bool, bool, bool) {
        let (Some(g), Some(t0)) = (self.rig.guider.as_ref(), t0) else {
            return (None, false, false, false);
        };
        let st = g.client().status();
        let samples: Vec<phd2::GuideSample> =
            st.steps.iter().filter(|s| s.t > t0).copied().collect();
        let lost = st
            .markers
            .iter()
            .any(|m| m.t > t0 && m.kind == MarkerKind::StarLost)
            || st.state != AppState::Guiding;
        let unsettled = samples.iter().any(|s| s.settling)
            || st
                .markers
                .iter()
                .any(|m| m.t > t0 && matches!(m.kind, MarkerKind::Dither));
        let rms = phd2::status::rms(&samples, samples.len().max(1));
        let (v, px) = match (rms, st.pixel_scale) {
            (Some(r), Some(sc)) => (Some(r.scaled(sc).total), false),
            (Some(r), None) => (Some(r.total), true),
            _ => (None, false),
        };
        (v, px, lost, unsettled)
    }

    /// Een ja/nee-vraag aan de gebruiker; onbemand: nee (overslaan). Zonder antwoord binnen
    /// `wait_min` minuten: nee.
    fn ask(&mut self, text: String, wait_min: f64) -> Flow<bool> {
        if self.unattended {
            self.info(tr!("Onbemand: overgeslagen: {t}", t = text));
            return Ok(false);
        }
        self.prompt_seq += 1;
        let id = self.prompt_seq;
        let wait_min = wait_min.max(1.0);
        let deadline = self.now() + secs(wait_min * 60.0);
        let p = Prompt {
            id,
            text: text.clone(),
            deadline,
        };
        lock(&self.sh.ctl).answer = None;
        self.push(
            nachtwacht_core::push::Event::Question,
            tr!("Nightgazer wacht op jou").to_string(),
            text.clone(),
        );
        let prev = lock(&self.sh.inner).snap.state;
        self.set_state(RunState::WaitingForUser);
        self.snap(|s| s.prompt = Some(p.clone()));
        self.say(Level::Warn, EventKind::Prompt(p), text);
        let r = loop {
            if let Err(h) = self.control(false) {
                self.snap(|s| s.prompt = None);
                return Err(h);
            }
            let a = lock(&self.sh.ctl).answer;
            if let Some((aid, yes)) = a {
                if aid == id {
                    break yes;
                }
            }
            if self.now() >= deadline {
                self.warn(tr!(
                    "Geen antwoord binnen {m} minuten: overgeslagen",
                    m = format!("{wait_min:.0}")
                ));
                break false;
            }
            self.rig.clock.tick(1.0);
        };
        self.snap(|s| s.prompt = None);
        self.say(
            Level::Info,
            EventKind::PromptAnswered { id, yes: r },
            if r {
                tr!("Bevestigd").to_string()
            } else {
                tr!("Overgeslagen").to_string()
            },
        );
        self.set_state(prev);
        Ok(r)
    }

    // ── eindacties ──

    fn end_done(&self, s: EndStep) -> bool {
        self.cp.end_done.iter().any(|k| k == s.key())
    }

    fn mark_end(&mut self, s: EndStep) {
        if !self.end_done(s) {
            self.cp.end_done.push(s.key().to_string());
        }
        let _ = self.save_checkpoint();
    }

    fn end_actions(&mut self, outcome: &Outcome, stop: Option<StopKind>) {
        self.set_state(RunState::EndActions);
        self.snap(|s| {
            s.exposure = None;
            s.next_trigger = None;
            s.flip_at = None;
        });
        // een eerdere "stop nu" heeft de token afgebroken; de eindacties krijgen een schone
        {
            let mut c = lock(&self.sh.ctl);
            c.end_actions_mark = Some(c.stop_now_count);
            self.sh.op.reset();
        }
        let e = self.plan.end.clone();
        let aborted = matches!(outcome, Outcome::Aborted(_));
        let user_stop_now = stop == Some(StopKind::Now);
        // 1. geleiden stoppen (altijd bij afbreken)
        if e.stop_guiding || aborted || user_stop_now {
            if let Some(g) = self.rig.guider.clone() {
                self.started(Step::StopGuiding, tr!("Geleiden stoppen").to_string());
                let t = self.rig.guide_timeout;
                match self.blocking(|_| 1.0, move |c| g.stop_and_wait(t, c)) {
                    Ok(()) => self.finished(Step::StopGuiding, tr!("Geleiden gestopt").to_string()),
                    Err(err) => self.failed(Step::StopGuiding, tr!("doorgaan"), err.to_string()),
                }
            }
            self.mark_end(EndStep::StopGuiding);
        }
        // 2. parkeren (altijd bij afbreken)
        if (e.park || aborted) && self.rig.hub.is_attached(DeviceKind::Mount) {
            self.started(Step::Park, tr!("Montering parkeren").to_string());
            let hub = self.rig.hub.clone();
            let t = self.rig.move_timeout;
            match self.blocking(|_| 2.0, move |c| hub.park_and_wait(t, c)) {
                Ok(()) => {
                    self.tracking_expected = false;
                    self.finished(Step::Park, tr!("Montering geparkeerd").to_string());
                    self.mark_end(EndStep::Park);
                }
                Err(err) => self.say(
                    Level::Error,
                    EventKind::StepFailed {
                        step: Step::Park,
                        action: tr!("handmatig parkeren!").to_string(),
                    },
                    tr!(
                        "Parkeren mislukt: {e}. Parkeer de montering zelf!",
                        e = err.to_string()
                    ),
                ),
            }
        }
        // 3. darks (alleen na een gewone nacht of stoppen na de opname)
        if let Some(d) = e.darks.clone() {
            if !aborted && !user_stop_now && !self.end_done(EndStep::Darks) {
                match self.darks(&d) {
                    Ok(()) => self.mark_end(EndStep::Darks),
                    Err(Halt::Stop(_)) => {}
                    Err(h) => self.warn(tr!("Darks gestopt: {h}", h = halt_text(&h))),
                }
            }
        }
        self.panel_off_at_end();
        // 4. camera
        if e.camera == CameraEnd::WarmUp {
            let can_cool = self.camera_caps().is_some_and(|c| c.can_cool);
            if can_cool {
                self.started(Step::Camera, tr!("Koeling van de camera uit").to_string());
                self.rig.hub.set_cooler(false, None);
                self.finished(
                    Step::Camera,
                    tr!("Koeling uit: de camera warmt langzaam op").to_string(),
                );
            }
            self.mark_end(EndStep::Camera);
        }
        // 5. verwerken
        let have_frames = self.cp.blocks.iter().any(|b| b.frames() > 0);
        if e.process && !user_stop_now && !self.end_done(EndStep::Process) {
            if have_frames {
                self.started(
                    Step::Process,
                    tr!("Automatische verwerking van de nacht").to_string(),
                );
                let hooks = self.rig.hooks.clone();
                let dir = self.dir.clone();
                let sh = self.sh;
                let clock = self.rig.clock.clone();
                let r = hooks.process_night(&dir, &mut |m: &str| {
                    emit(
                        sh,
                        Some(clock.now()),
                        Level::Info,
                        EventKind::Message,
                        m.to_string(),
                    )
                });
                match r {
                    Ok(s) => self.finished(Step::Process, tr!("Verwerkt: {s}", s = s)),
                    Err(err) => self.failed(
                        Step::Process,
                        tr!("doorgaan"),
                        tr!("Verwerken mislukt: {e}", e = err),
                    ),
                }
            } else {
                self.info(tr!("Niets te verwerken: geen opnames").to_string());
            }
            self.mark_end(EndStep::Process);
        }
        // 6. melding
        if e.notify_mail && !self.end_done(EndStep::Notify) {
            self.started(Step::Notify, tr!("Melding mailen").to_string());
            let (subject, body) = self.summary(outcome);
            match self.rig.hooks.notify(&subject, &body) {
                Ok(()) => self.finished(Step::Notify, tr!("Melding verstuurd").to_string()),
                Err(err) => self.failed(
                    Step::Notify,
                    tr!("doorgaan"),
                    tr!("Melding mailen mislukt: {e}", e = err),
                ),
            }
            self.mark_end(EndStep::Notify);
        }
        // na afbreken (lege accu, kabel los) moet je kunnen hervatten als het verholpen is;
        // verwerken en melden horen dan opnieuw bij het echte einde
        self.cp.complete = match outcome {
            Outcome::Aborted(_) => false,
            Outcome::Stopped => stop == Some(StopKind::AfterFrame),
            _ => true,
        };
        if matches!(outcome, Outcome::Aborted(_)) {
            self.cp.end_done.clear();
        }
        let _ = self.save_checkpoint();
    }

    /// Darks (en bias) met de telescoop afgedekt.
    fn darks(&mut self, d: &crate::model::DarkSession) -> Flow {
        let sets = self.dark_sets(d);
        if sets.is_empty() {
            self.info(tr!("Geen darks nodig").to_string());
            return Ok(());
        }
        let total: u32 = sets.iter().map(|s| s.count).sum();
        let open: u32 = sets
            .iter()
            .map(|s| {
                let done = self
                    .cp
                    .darks
                    .iter()
                    .find(|p| p.label == s.label())
                    .map_or(0, |p| p.done);
                s.count.saturating_sub(done)
            })
            .sum();
        if open == 0 {
            return Ok(());
        }
        self.started(
            Step::Darks,
            tr!(
                "Darks en bias: {n} opnames in {s} set(s)",
                n = total,
                s = sets.len()
            ),
        );
        // met een klep op het flatpaneel hoeft niemand af te dekken
        let covered = self.panel_for_darks()?;
        if d.prompt_cover && !covered {
            let go = if self.unattended {
                match d.unattended {
                    UnattendedDarks::Skip => {
                        self.info(tr!("Onbemand: darks overgeslagen (niemand om de telescoop af te dekken)").to_string());
                        return Ok(());
                    }
                    UnattendedDarks::TakeAnyway => true,
                }
            } else {
                self.ask(
                    tr!("Dek de telescoop af voor de darks en bevestig.").to_string(),
                    d.max_wait_min,
                )?
            };
            if !go {
                self.info(tr!("Darks overgeslagen").to_string());
                return Ok(());
            }
        }
        self.snap(|s| {
            s.block = None;
            s.target = Some(tr!("Darks").to_string());
            s.field = None;
        });
        let dummy_block = TargetBlock::default();
        let field = Panel {
            name: String::new(),
            ra_h: 0.0,
            dec_deg: 0.0,
        };
        for s in sets {
            let label = s.label();
            let idx = match self.cp.darks.iter().position(|p| p.label == label) {
                Some(i) => i,
                None => {
                    self.cp.darks.push(SetProgress {
                        label: label.clone(),
                        ..SetProgress::default()
                    });
                    self.cp.darks.len() - 1
                }
            };
            let dir = self.set_dir(&dummy_block, &field, &s);
            Checkpoint::adopt_untracked(&mut self.cp.darks[idx], &dir, s.count);
            while self.cp.darks[idx].done < s.count {
                self.control(true)?;
                if let Err(Halt::Abort(r)) = self.safety() {
                    return Err(Halt::Abort(r));
                }
                let gain = self.resolve_gain(&s).map_err(Halt::Skip)?;
                let n = self.cp.darks[idx].done;
                self.snap(|x| {
                    x.set = Some(label.clone());
                    x.frame = Some((n + 1, s.count));
                });
                self.set_state(RunState::Exposing);
                let seconds = self.exposure_seconds(&s);
                let e = Exposure {
                    seconds,
                    light: false,
                    bin: s.bin.max(1),
                    gain,
                    offset: s.offset,
                    subframe: None,
                };
                let what = tr!(
                    "{k} {i}/{n} ({s} s)",
                    k = s.kind.label(),
                    i = n + 1,
                    n = s.count,
                    s = format!("{seconds}")
                );
                self.started(Step::Expose, what.clone());
                let p = self.plan.options.errors.exposure;
                let Some(frame) =
                    self.with_policy(Step::Expose, p, &what, |r| r.expose(e.clone()))?
                else {
                    return Err(Halt::Skip(tr!("belichten mislukt").to_string()));
                };
                self.snap(|x| x.exposure = None);
                let mut info = self.rig.capture.clone();
                info.gain_names = CaptureInfo::from_snapshot(&self.rig.hub.snapshot()).gain_names;
                let paths = save_frame(&frame, &info, &dir, s.save, s.kind)
                    .map_err(|e| Halt::Abort(tr!("opslaan: {e}", e = e)))?;
                let sp = &mut self.cp.darks[idx];
                sp.done += 1;
                if let Some(p) = paths.first() {
                    sp.files.push(p.display().to_string());
                }
                self.frames_saved += 1;
                self.save_checkpoint()?;
                let max_adu = self.camera_caps().map(|c| c.max_adu).unwrap_or(0);
                let st = capture::stats(&frame, max_adu);
                let rec = FrameRecord {
                    block: None,
                    target: String::new(),
                    field: String::new(),
                    set: label.clone(),
                    kind: s.kind,
                    index: self.cp.darks[idx].files.len() as u32,
                    of: s.count,
                    paths,
                    start: frame.start,
                    exposure_s: frame.exposure_s,
                    hfr_px: None,
                    stars: st.stars,
                    background_adu: st.median,
                    guide_rms: None,
                    rms_in_pixels: false,
                    guiding_lost: false,
                    unsettled: false,
                    retaken: false,
                    clouded: false,
                    pier_side: None,
                };
                let text = frame_text(&rec);
                self.snap(|x| x.last_frame = Some(rec.clone()));
                self.say(Level::Info, EventKind::FrameSaved(Box::new(rec)), text);
            }
        }
        self.finished(Step::Darks, tr!("Darks klaar").to_string());
        self.panel_off_at_end();
        Ok(())
    }

    /// De dark- en bias-sets voor het eind: per combinatie (belichting, ISO/gain, binning) van
    /// de lights die vannacht gemaakt zijn, plus de eigen sets.
    pub(crate) fn dark_sets(&self, d: &crate::model::DarkSession) -> Vec<CaptureSet> {
        let mut out: Vec<CaptureSet> = Vec::new();
        let mut push = |s: CaptureSet| {
            if s.count > 0 && !out.iter().any(|o| o.label() == s.label()) {
                out.push(s);
            }
        };
        if d.match_lights {
            for (b, bp) in self.plan.blocks.iter().zip(&self.cp.blocks) {
                for (si, s) in b.sets.iter().enumerate() {
                    let n: usize = bp
                        .fields
                        .iter()
                        .map(|f| f.sets.get(si).map_or(0, |x| x.files.len()))
                        .sum();
                    if s.kind == FrameKind::Light && n > 0 {
                        push(CaptureSet {
                            kind: FrameKind::Dark,
                            count: d.per_combination,
                            filter: None,
                            save: s.save,
                            ..s.clone()
                        });
                        if d.bias > 0 {
                            push(CaptureSet {
                                kind: FrameKind::Bias,
                                exposure_s: 0.0,
                                count: d.bias,
                                filter: None,
                                save: s.save,
                                ..s.clone()
                            });
                        }
                    }
                }
            }
        }
        for s in &d.extra {
            if s.enabled {
                push(s.clone());
            }
        }
        out
    }

    fn summary(&self, outcome: &Outcome) -> (String, String) {
        let subject = tr!(
            "Nightgazer: nachtplan {p} · {o}",
            p = self.plan.name.clone(),
            o = match outcome {
                Outcome::Completed => tr!("klaar").to_string(),
                Outcome::Stopped => tr!("gestopt").to_string(),
                Outcome::Aborted(_) => tr!("afgebroken").to_string(),
                Outcome::Failed(_) => tr!("niet gestart").to_string(),
            }
        );
        let mut body = outcome.describe();
        body.push_str("\n\n");
        for (b, bp) in self.plan.blocks.iter().zip(&self.cp.blocks) {
            body.push_str(&tr!(
                "{t}: {n} opnames, {m} min belicht",
                t = b.target.name.clone(),
                n = bp.frames(),
                m = format!("{:.0}", bp.integration_s / 60.0)
            ));
            if let Some(r) = &bp.reason {
                body.push_str(&format!(" ({r})"));
            }
            body.push('\n');
        }
        if self.frames_retaken > 0 {
            body.push_str(&tr!("Overgedaan: {n}\n", n = self.frames_retaken));
        }
        body.push_str(&tr!("Map: {d}\n", d = self.dir.display()));
        (subject, body)
    }
}

pub(crate) fn guider_busy(g: &Guider) -> bool {
    nachtwacht_solve::centre::guider_active(g)
}

fn halt_text(h: &Halt) -> String {
    match h {
        Halt::Skip(r) | Halt::NightOver(r) | Halt::Abort(r) => r.clone(),
        Halt::Stop(_) => tr!("gestopt").to_string(),
    }
}

fn side_name(s: PierSide) -> &'static str {
    match s {
        PierSide::East => tr!("oost"),
        PierSide::West => tr!("west"),
        PierSide::Unknown => tr!("onbekend"),
    }
}

/// Het getal in een naam als "ISO 800".
fn number_in(label: &str) -> Option<i64> {
    let digits: String = label
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Submap van een set voor de originele camerabestanden (CR2) bij [`SaveFormat::Both`]. Met
/// een punt ervoor, zodat de stapelaar en de automatische verwerking hem overslaan: zij lezen
/// de FITS ernaast (met het doel in `OBJECT`) en zien zo elke opname één keer.
pub const ORIGINALS_DIR: &str = ".origineel";

/// Bewaar een opname in `dir`.
///
/// - [`SaveFormat::Fits`]: een 16-bit FITS met de volledige header.
/// - [`SaveFormat::Raw`]: alleen het originele bestand (CR2); zonder origineel een FITS.
/// - [`SaveFormat::Both`]: de FITS in `dir`, het origineel met dezelfde naam in
///   `dir/.origineel/` ([`ORIGINALS_DIR`]).
///
/// Flats krijgen IMAGETYP = FLAT in de FITS (de camera weet niet dat het een flat is). Het
/// eerste pad is altijd het bestand dat de verwerking leest (de FITS als die er is).
pub fn save_frame(
    f: &Frame,
    info: &CaptureInfo,
    dir: &Path,
    fmt: SaveFormat,
    kind: FrameKind,
) -> Result<Vec<PathBuf>, String> {
    let n = f.width as usize * f.height as usize * f.channels.max(1) as usize;
    if f.data.len() != n {
        return Err(tr!("Het beeld is onvolledig").to_string());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let raw_ext = f.raw_file.as_ref().map(|r| {
        let e: String = r
            .extension
            .trim()
            .trim_start_matches('.')
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if e.is_empty() {
            "raw".to_string()
        } else {
            e
        }
    });
    let want_raw = raw_ext.is_some() && fmt != SaveFormat::Fits;
    let want_fits = fmt != SaveFormat::Raw || raw_ext.is_none();
    let raw_dir = if fmt == SaveFormat::Both {
        dir.join(ORIGINALS_DIR)
    } else {
        dir.to_path_buf()
    };
    let base = capture::file_name(f, info);
    let base = base.strip_suffix(".fits").unwrap_or(&base).to_string();
    let base = if kind == FrameKind::Flat {
        format!("flat_{base}")
    } else {
        base
    };
    // een naam die in beide mappen nog vrij is
    let ext = raw_ext.clone().unwrap_or_default();
    let mut stem = base.clone();
    let mut n = 1;
    loop {
        let taken = (want_fits && dir.join(format!("{stem}.fits")).exists())
            || (want_raw && raw_dir.join(format!("{stem}.{ext}")).exists());
        if !taken {
            break;
        }
        n += 1;
        stem = format!("{base}_{n}");
    }
    let mut out = Vec::new();
    if want_fits {
        let p = dir.join(format!("{stem}.fits"));
        let mut h = capture::header(f, info);
        if kind == FrameKind::Flat {
            h.set("IMAGETYP", "FLAT".to_string());
        }
        nachtwacht_imaging::fits::write_u16(
            &p,
            (
                f.width as usize,
                f.height as usize,
                f.channels.max(1) as usize,
            ),
            &f.data,
            Some(&h),
        )
        .map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(p);
    }
    if want_raw {
        std::fs::create_dir_all(&raw_dir).map_err(|e| format!("{}: {e}", raw_dir.display()))?;
        let p = raw_dir.join(format!("{stem}.{ext}"));
        capture::write_raw(&p, f)?;
        out.push(p);
    }
    Ok(out)
}

/// Een afgekeurde opname naar `<setmap>/.afgekeurd/` (de stapelaar slaat mappen met een punt
/// over). Geeft de nieuwe paden.
fn move_rejected(paths: &[PathBuf], dir: &Path) -> Vec<PathBuf> {
    let rej = dir.join(".afgekeurd");
    let _ = std::fs::create_dir_all(&rej);
    paths
        .iter()
        .map(|p| {
            let to = rej.join(p.file_name().unwrap_or_default());
            match std::fs::rename(p, &to) {
                Ok(()) => to,
                Err(_) => p.clone(),
            }
        })
        .collect()
}

/// Opnames gepland tot en met de ronde waarin opname `index` valt (bij herhalen loopt de
/// teller door: opname 13 van een set van 10 is "13/20").
fn planned_through(index: u32, per_round: u32) -> u32 {
    if per_round == 0 {
        return index;
    }
    index.div_ceil(per_round) * per_round
}

fn frame_text(r: &FrameRecord) -> String {
    let name = r
        .paths
        .first()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut t = tr!(
        "Opname {i}/{n} {s}: {f}",
        i = r.index,
        n = r.of,
        s = r.set.clone(),
        f = name
    );
    if let Some(h) = r.hfr_px {
        t.push_str(&tr!(" · HFR {h} px", h = format!("{h:.2}")));
    }
    if r.kind == FrameKind::Light {
        t.push_str(&tr!(" · {n} sterren", n = r.stars));
    }
    t.push_str(&tr!(" · achtergrond {b}", b = r.background_adu));
    if let Some(rms) = r.guide_rms {
        t.push_str(&if r.rms_in_pixels {
            tr!(" · RMS {r} px", r = format!("{rms:.2}"))
        } else {
            tr!(" · RMS {r}″", r = format!("{rms:.2}"))
        });
    }
    if r.guiding_lost {
        t.push_str(tr!(" · geleiden weggevallen"));
    }
    if r.unsettled {
        t.push_str(tr!(" · niet tot rust"));
    }
    if r.retaken {
        t.push_str(tr!(" · wordt overgedaan"));
    }
    if r.clouded {
        t.push_str(tr!(" · bewolkt, telt niet mee"));
    }
    t
}

/// Plaats van een filter in het wiel: eerst de naam letterlijk (hoofdletters en spaties
/// maken niet uit), anders dezelfde band volgens [`normalize_filter`] ("H-alpha 7nm" = "Ha").
pub fn find_filter(names: &[String], want: &str) -> Option<usize> {
    let w = want.trim().to_lowercase();
    if let Some(i) = names.iter().position(|n| n.trim().to_lowercase() == w) {
        return Some(i);
    }
    let key = nachtwacht_imaging::channels::normalize_filter(want)?;
    names
        .iter()
        .position(|n| nachtwacht_imaging::channels::normalize_filter(n).as_deref() == Some(&key))
}
