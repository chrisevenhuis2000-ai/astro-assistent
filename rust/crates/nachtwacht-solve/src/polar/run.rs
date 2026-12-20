//! De pooluitlijning met de apparatuur: drie opnames op verschillende standen van de uuras,
//! de as passen, en daarna doorlopend opnames om het bijdraaien te volgen. Loopt in een eigen
//! thread ([`PolarRun::start`]); de interface leest [`PolarRun::snapshot`] en bedient met
//! [`PolarRun::cancel`], [`PolarRun::finish`] en [`PolarRun::answer`]. Bestuurt de apparaten
//! alleen via de openbare API van [`DeviceHub`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem;
use nachtwacht_devices::manager::{CancelToken, DeviceHub, EventLevel, SafetyLimits};
use nachtwacht_devices::{DeviceKind, Exposure, MountStatus};
use nachtwacht_i18n::tr;

use super::history::PolarHistoryEntry;
use super::math::{fit_axis, Attitude, AxisFit, LiveReference, PolarError, PolarFrame, PolarSite};
use crate::service::{mount_j2000, OpticsHint, SolveService, SolveSettings};

/// Welke kant de uuras op draait tussen de meetpunten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RaDirection {
    /// Kies zelf: weg van de meridiaan, binnen de grenzen.
    Auto,
    /// Naar het westen (uurhoek neemt toe, met de hemel mee).
    West,
    /// Naar het oosten.
    East,
}

impl RaDirection {
    pub fn key(self) -> &'static str {
        match self {
            RaDirection::Auto => "auto",
            RaDirection::West => "west",
            RaDirection::East => "oost",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(RaDirection::Auto),
            "west" => Some(RaDirection::West),
            "oost" | "east" => Some(RaDirection::East),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RaDirection::Auto => tr!("automatisch"),
            RaDirection::West => tr!("naar het westen"),
            RaDirection::East => tr!("naar het oosten"),
        }
    }

    fn sign(self) -> f64 {
        if self == RaDirection::East {
            -1.0
        } else {
            1.0
        }
    }
}

/// Waar de meting begint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StartPoint {
    /// Waar de montering nu staat.
    Current,
    /// Eerst richten naar deze uurhoek (uren) en declinatie (graden), in het stelsel van de
    /// montering.
    HaDec { ha_h: f64, dec_deg: f64 },
}

/// Of het een meting met bijstellen is of een controle achteraf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Measure,
    /// Opnieuw drie punten meten (zonder bijstellen) om te zien of de fout echt klein is.
    Verify,
}

/// Alle keuzes van een run.
#[derive(Debug, Clone)]
pub struct PolarOptions {
    pub site: PolarSite,
    /// Stap van de uuras tussen de meetpunten, graden.
    pub step_deg: f64,
    pub direction: RaDirection,
    pub start: StartPoint,
    /// De uuras met de hand draaien (koppeling los); Nightgazer vraagt erom.
    pub manual: bool,
    pub exposure_s: f64,
    pub gain: Option<i32>,
    pub bin: u8,
    /// Wachten na het richten (trillingen), seconden.
    pub settle_s: f64,
    /// Doel van het bijstellen: totale fout in boogminuten.
    pub tolerance_arcmin: f64,
    /// Opnames per meetpunt als oplossen mislukt.
    pub attempts: u32,
    /// Na de meting doorgaan met bijstellen.
    pub live: bool,
    /// Na de meting wachten (fase [`Phase::Measured`]) tot [`PolarRun::adjust`] (bijstellen)
    /// of [`PolarRun::finish`] (klaar): zo kan iemand eerst de uitkomst lezen.
    pub pause_after_measure: bool,
    /// Stoppen na zoveel opnames bij het bijstellen (tests); `None` = tot [`PolarRun::finish`].
    pub max_live_frames: Option<u32>,
    pub purpose: Purpose,
    pub optics: OpticsHint,
    pub solve: SolveSettings,
    /// Graden boven de grens die elk meetpunt minstens moet hebben.
    pub margin_deg: f64,
    /// De montering volgt tijdens het bijstellen ook als hij niet verbonden is (handmatig met
    /// een eigen volgmotor).
    pub assume_tracking: bool,
}

impl Default for PolarOptions {
    fn default() -> Self {
        Self {
            site: PolarSite {
                lat_deg: 52.37,
                lon_deg: 4.90,
                refraction: Some(ephem::REFRACTION_STANDARD),
            },
            step_deg: DEFAULT_STEP_DEG,
            direction: RaDirection::Auto,
            start: StartPoint::Current,
            manual: false,
            exposure_s: 4.0,
            gain: None,
            bin: 1,
            settle_s: 2.0,
            tolerance_arcmin: DEFAULT_TOLERANCE_ARCMIN,
            attempts: 3,
            live: true,
            pause_after_measure: false,
            max_live_frames: None,
            purpose: Purpose::Measure,
            optics: OpticsHint::default(),
            solve: SolveSettings::default(),
            margin_deg: 1.0,
            assume_tracking: true,
        }
    }
}

/// Standaardstap tussen de meetpunten (graden).
pub const DEFAULT_STEP_DEG: f64 = 15.0;
/// Standaardtolerantie (boogminuten).
pub const DEFAULT_TOLERANCE_ARCMIN: f64 = 1.0;
/// Aantal meetpunten.
pub const POINTS: usize = 3;

/// Een gepland meetpunt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedPoint {
    /// Uurhoek (graden) en declinatie (graden) in het stelsel van de montering.
    pub ha_deg: f64,
    pub dec_deg: f64,
    pub alt_deg: f64,
    pub az_deg: f64,
    /// Laagst toegestane hoogte in die richting.
    pub limit_deg: f64,
}

/// De meetpunten vanaf (uurhoek, declinatie) in graden; kiest bij `Auto` de richting. Fout
/// (een tekst voor de gebruiker) als een punt onder de grens, over de meridiaan of te dicht
/// bij de pool valt.
#[allow(clippy::too_many_arguments)]
pub fn plan_points(
    limits: &SafetyLimits,
    lon_deg: f64,
    start_ha_deg: f64,
    dec_deg: f64,
    step_deg: f64,
    direction: RaDirection,
    now: DateTime<Utc>,
    seconds_per_point: f64,
    margin_deg: f64,
) -> Result<(Vec<PlannedPoint>, RaDirection), String> {
    if dec_deg.abs() > 80.0 {
        return Err(tr!(
            "De telescoop staat te dicht bij de pool (declinatie {a}°): draaien om de uuras verschuift het beeld dan bijna niet. Begin tussen −60° en +60° declinatie, bijvoorbeeld rond de meridiaan.",
            a = format!("{dec_deg:+.0}")
        ));
    }
    if !(3.0..=40.0).contains(&step_deg) {
        return Err(tr!("Kies een stap tussen 3° en 40°.").to_string());
    }
    let try_dir = |dir: RaDirection| -> Result<Vec<PlannedPoint>, String> {
        let ha0 = ephem::wrap180(start_ha_deg);
        let mut out = Vec::new();
        for k in 0..POINTS {
            // de hemel draait door terwijl er gemeten wordt
            let dt = seconds_per_point * k as f64;
            let ha = ephem::wrap180(
                ha0 + dir.sign() * step_deg * k as f64 + super::math::SIDEREAL_DEG_S * dt,
            );
            let t = now + chrono::Duration::milliseconds((dt * 1000.0) as i64);
            let ra_h = (ephem::last_deg(t, lon_deg) - ha).rem_euclid(360.0) / 15.0;
            let (alt, az) = limits.alt_az(ra_h, dec_deg, t);
            let lim = limits.limit_at(az);
            if ha.abs() < 1.0 || (ha0.abs() >= 1.0 && ha.signum() != ha0.signum()) {
                return Err(tr!(
                    "Punt {n} komt over de meridiaan (uurhoek {a}°): dan zou de montering omslaan.",
                    n = k + 1,
                    a = format!("{ha:+.0}")
                ));
            }
            if ha.abs() > 90.0 {
                return Err(tr!(
                    "Punt {n} ligt voorbij uurhoek ±6 uur: het contragewicht zou boven de telescoop komen.",
                    n = k + 1
                ));
            }
            if alt < lim + margin_deg {
                return Err(tr!(
                    "Punt {n} staat te laag: {a}° hoog bij azimut {b}°, de grens is daar {c}°.",
                    n = k + 1,
                    a = format!("{alt:.0}"),
                    b = format!("{az:.0}"),
                    c = format!("{lim:.0}")
                ));
            }
            out.push(PlannedPoint {
                ha_deg: ha,
                dec_deg,
                alt_deg: alt,
                az_deg: az,
                limit_deg: lim,
            });
        }
        Ok(out)
    };
    match direction {
        RaDirection::Auto => {
            // eerst weg van de meridiaan: ten westen ervan naar het westen, ten oosten naar
            // het oosten
            let first = if ephem::wrap180(start_ha_deg) >= 0.0 {
                RaDirection::West
            } else {
                RaDirection::East
            };
            let second = if first == RaDirection::West {
                RaDirection::East
            } else {
                RaDirection::West
            };
            match try_dir(first) {
                Ok(v) => Ok((v, first)),
                Err(e1) => try_dir(second).map(|v| (v, second)).map_err(|_| e1),
            }
        }
        d => try_dir(d).map(|v| (v, d)),
    }
}

// ───────────────────────────── toestand ─────────────────────────────

/// Waar de run is.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Checking,
    /// Richten naar of wachten bij meetpunt `n` (vanaf 0).
    Moving(usize),
    Exposing(usize),
    Solving(usize),
    /// Wacht op de gebruiker (de vraag staat in `prompt`).
    WaitingForUser,
    /// De meting is klaar; bij een meting met bijstellen gaat het meteen door.
    Measured,
    /// Bijstellen: opnames op het laatste punt.
    Adjusting,
    Done,
    Cancelled,
    Failed(String),
}

impl Phase {
    pub fn finished(&self) -> bool {
        matches!(self, Phase::Done | Phase::Cancelled | Phase::Failed(_))
    }
}

/// Wat er van een meetpunt bekend is.
#[derive(Debug, Clone, PartialEq)]
pub struct PointState {
    pub planned: Option<PlannedPoint>,
    /// Opgelost midden (J2000, graden).
    pub solved: Option<(f64, f64)>,
    pub attempts: u32,
    pub failed: bool,
    /// Rekentijd van de oplossing.
    pub solve_s: Option<f64>,
}

/// Eén regel in het logboek van de run.
#[derive(Debug, Clone, PartialEq)]
pub struct PolarLog {
    pub time: DateTime<Utc>,
    pub level: EventLevel,
    pub text: String,
}

/// Alles wat de interface laat zien.
#[derive(Debug, Clone, PartialEq)]
pub struct PolarSnapshot {
    pub phase: Phase,
    pub purpose: Purpose,
    pub direction: Option<RaDirection>,
    pub points: Vec<PointState>,
    pub fit: Option<AxisFit>,
    /// De fout bij de meting.
    pub measured: Option<PolarError>,
    /// De fout nu (tijdens en na het bijstellen).
    pub current: Option<PolarError>,
    /// Vorige fouten tijdens het bijstellen: (rechts, hoogte) in boogminuten, oudste eerst.
    pub trail: Vec<(f64, f64)>,
    pub live_frames: u32,
    pub live_failed: u32,
    /// Hoe goed hoogte en azimut in de laatste opname uit elkaar te houden zijn (0..1).
    pub conditioning: Option<f64>,
    pub prompt: Option<String>,
    pub log: Vec<PolarLog>,
    pub tolerance_arcmin: f64,
    /// Voortgang van de belichting (0..1).
    pub exposure_progress: Option<f64>,
    pub started: DateTime<Utc>,
    pub entry: Option<PolarHistoryEntry>,
}

impl PolarSnapshot {
    fn new(o: &PolarOptions, now: DateTime<Utc>) -> Self {
        Self {
            phase: Phase::Checking,
            purpose: o.purpose,
            direction: None,
            points: vec![],
            fit: None,
            measured: None,
            current: None,
            trail: vec![],
            live_frames: 0,
            live_failed: 0,
            conditioning: None,
            prompt: None,
            log: vec![],
            tolerance_arcmin: o.tolerance_arcmin,
            exposure_progress: None,
            started: now,
            entry: None,
        }
    }

    /// De fout om te tonen: tijdens het bijstellen de laatste, anders die van de meting.
    pub fn shown_error(&self) -> Option<&PolarError> {
        self.current.as_ref().or(self.measured.as_ref())
    }
}

struct Shared {
    snap: Mutex<PolarSnapshot>,
    cancel: CancelToken,
    finish: AtomicBool,
    answer: Mutex<Option<bool>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Een lopende pooluitlijning.
pub struct PolarRun {
    shared: Arc<Shared>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl PolarRun {
    /// Start in een eigen thread.
    pub fn start(hub: Arc<DeviceHub>, svc: Arc<SolveService>, opts: PolarOptions) -> Arc<Self> {
        let shared = Arc::new(Shared {
            snap: Mutex::new(PolarSnapshot::new(&opts, hub.now())),
            cancel: CancelToken::new(),
            finish: AtomicBool::new(false),
            answer: Mutex::new(None),
        });
        let s2 = shared.clone();
        let th = std::thread::Builder::new()
            .name("pooluitlijning".into())
            .spawn(move || {
                let mut w = Worker {
                    hub,
                    svc,
                    o: opts,
                    sh: s2,
                };
                w.run();
            })
            .ok();
        Arc::new(Self {
            shared,
            thread: Mutex::new(th),
        })
    }

    pub fn snapshot(&self) -> PolarSnapshot {
        lock(&self.shared.snap).clone()
    }

    /// Afbreken: lopende belichting en beweging stoppen, volgen terug zoals het was.
    pub fn cancel(&self) {
        self.shared.cancel.cancel();
    }

    /// Klaar met bijstellen.
    pub fn finish(&self) {
        self.shared.finish.store(true, Ordering::SeqCst);
    }

    /// Na een gepauzeerde meting: begin met bijstellen.
    pub fn adjust(&self) {
        *lock(&self.shared.answer) = Some(true);
    }

    /// Antwoord op de vraag in [`PolarSnapshot::prompt`].
    pub fn answer(&self, yes: bool) {
        *lock(&self.shared.answer) = Some(yes);
    }

    pub fn is_finished(&self) -> bool {
        lock(&self.shared.snap).phase.finished()
    }

    /// Wacht tot de run klaar is (hoogstens `timeout`).
    pub fn wait(&self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if self.is_finished() {
                if let Some(t) = lock(&self.thread).take() {
                    let _ = t.join();
                }
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }
}

impl Drop for PolarRun {
    fn drop(&mut self) {
        self.shared.cancel.cancel();
    }
}

/// Waarom de run stopt.
enum Stop {
    Cancelled,
    Failed(String),
}

type Step<T> = Result<T, Stop>;

struct Worker {
    hub: Arc<DeviceHub>,
    svc: Arc<SolveService>,
    o: PolarOptions,
    sh: Arc<Shared>,
}

impl Worker {
    fn snap(&self, f: impl FnOnce(&mut PolarSnapshot)) {
        f(&mut lock(&self.sh.snap));
    }

    fn log(&self, level: EventLevel, text: impl Into<String>) {
        let text = text.into();
        let now = self.hub.now();
        self.snap(|s| {
            s.log.push(PolarLog {
                time: now,
                level,
                text: text.clone(),
            });
            if s.log.len() > 300 {
                s.log.drain(..50);
            }
        });
        self.hub
            .log(None, level, format!("{} {text}", tr!("Pooluitlijning:")));
    }

    fn phase(&self, p: Phase) {
        self.snap(|s| s.phase = p);
    }

    fn check_cancel(&self) -> Step<()> {
        if self.sh.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    fn mount_status(&self) -> Option<MountStatus> {
        self.hub.snapshot().mount.and_then(|m| m.status)
    }

    fn mount_connected(&self) -> bool {
        self.hub.snapshot().is_idle(DeviceKind::Mount)
            || self
                .hub
                .snapshot()
                .state(DeviceKind::Mount)
                .is_some_and(|s| s.conn == nachtwacht_devices::manager::ConnState::Connected)
    }

    fn sleep(&self, secs: f64) -> Step<()> {
        let end = Instant::now() + Duration::from_secs_f64(secs.max(0.0));
        while Instant::now() < end {
            self.check_cancel()?;
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn run(&mut self) {
        let orig_tracking = self.mount_status().map(|m| m.tracking);
        let r = self.run_inner();
        if matches!(r, Err(Stop::Cancelled)) {
            // eerst alles stilzetten, daarna pas het volgen terugzetten
            self.hub.abort_exposure();
            if !self.o.manual {
                self.hub.stop();
                let _ = self.hub.wait_idle(
                    DeviceKind::Mount,
                    Duration::from_secs(10),
                    &CancelToken::new(),
                );
            }
        }
        // volgen terug zoals het was (ook na afbreken)
        if let Some(t) = orig_tracking {
            if self.mount_connected() {
                let st = self.mount_status().map(|m| m.tracking);
                if st != Some(t) {
                    self.hub.set_tracking(t);
                    let _ = self.hub.wait_idle(
                        DeviceKind::Mount,
                        Duration::from_secs(10),
                        &CancelToken::new(),
                    );
                    self.log(
                        EventLevel::Info,
                        if t {
                            tr!("Volgen weer aan, zoals het was.")
                        } else {
                            tr!("Volgen weer uit, zoals het was.")
                        },
                    );
                }
            }
        }
        match r {
            Ok(()) => {
                self.phase(Phase::Done);
            }
            Err(Stop::Cancelled) => {
                self.log(EventLevel::Warn, tr!("Afgebroken."));
                self.phase(Phase::Cancelled);
            }
            Err(Stop::Failed(e)) => {
                self.log(EventLevel::Error, e.clone());
                self.phase(Phase::Failed(e));
            }
        }
        self.snap(|s| {
            s.prompt = None;
            s.exposure_progress = None;
        });
    }

    fn run_inner(&mut self) -> Step<()> {
        self.phase(Phase::Checking);
        let snap = self.hub.snapshot();
        if !snap
            .state(DeviceKind::Camera)
            .is_some_and(|s| s.conn == nachtwacht_devices::manager::ConnState::Connected)
        {
            return Err(Stop::Failed(tr!("Verbind eerst de camera.").to_string()));
        }
        let mount = self.mount_status();
        if !self.o.manual {
            let Some(m) = &mount else {
                return Err(Stop::Failed(
                    tr!("Verbind eerst de montering (of kies: uuras met de hand draaien).")
                        .to_string(),
                ));
            };
            if m.parked {
                return Err(Stop::Failed(
                    tr!("De montering is geparkeerd. Ontparkeer hem eerst.").to_string(),
                ));
            }
            let caps = snap.mount.as_ref().and_then(|m| m.caps.clone());
            if caps.as_ref().is_some_and(|c| !c.can_slew) {
                return Err(Stop::Failed(
                    tr!("Deze montering kan niet richten: kies 'uuras met de hand draaien'.")
                        .to_string(),
                ));
            }
        }
        // volgen aan
        if let Some(m) = &mount {
            if !m.tracking {
                self.hub.set_tracking(true);
                let _ =
                    self.hub
                        .wait_idle(DeviceKind::Mount, Duration::from_secs(10), &self.sh.cancel);
                self.log(EventLevel::Info, tr!("Volgen aangezet."));
            }
        }
        let per_point = self.o.exposure_s + self.o.settle_s + 20.0;
        if let (StartPoint::HaDec { ha_h, dec_deg }, false) = (self.o.start, self.o.manual) {
            // eerst nagaan of alle drie de punten boven de grenzen liggen, dan pas bewegen
            plan_points(
                &self.hub.safety_limits(),
                self.o.site.lon_deg,
                ha_h * 15.0,
                dec_deg,
                self.o.step_deg,
                self.o.direction,
                self.hub.now(),
                per_point,
                self.o.margin_deg,
            )
            .map_err(Stop::Failed)?;
            let lst = self.lst_h();
            let ra = (lst - ha_h).rem_euclid(24.0);
            self.log(
                EventLevel::Info,
                tr!(
                    "Naar het beginpunt: uurhoek {a} u, declinatie {b}°.",
                    a = format!("{ha_h:+.1}"),
                    b = format!("{dec_deg:+.0}")
                ),
            );
            self.phase(Phase::Moving(0));
            self.slew_native(ra, dec_deg)?;
        }
        // de meetpunten plannen
        let mount = self.mount_status();
        let (planned, dir) = match &mount {
            Some(m) => {
                let ha = (self.lst_h() - m.ra_h) * 15.0;
                let lim = self.hub.safety_limits();
                match plan_points(
                    &lim,
                    self.o.site.lon_deg,
                    ha,
                    m.dec_deg,
                    self.o.step_deg,
                    self.o.direction,
                    self.hub.now(),
                    per_point,
                    self.o.margin_deg,
                ) {
                    Ok((p, d)) => (Some(p), d),
                    Err(e) if !self.o.manual => return Err(Stop::Failed(e)),
                    Err(e) => {
                        self.log(EventLevel::Warn, e);
                        (None, self.o.direction)
                    }
                }
            }
            None => (None, self.o.direction),
        };
        let dir = if dir == RaDirection::Auto {
            RaDirection::West
        } else {
            dir
        };
        self.snap(|s| {
            s.direction = Some(dir);
            s.points = (0..POINTS)
                .map(|i| PointState {
                    planned: planned.as_ref().map(|p| p[i]),
                    solved: None,
                    attempts: 0,
                    failed: false,
                    solve_s: None,
                })
                .collect();
        });
        self.log(
            EventLevel::Info,
            tr!(
                "Drie punten, steeds {a}° {b}.",
                a = format!("{:.0}", self.o.step_deg),
                b = dir.label()
            ),
        );
        // meten
        let mut atts: Vec<Attitude> = Vec::new();
        let mut frames: Vec<PolarFrame> = Vec::new();
        let start_ra = mount.as_ref().map(|m| m.ra_h);
        let start_dec = mount.as_ref().map(|m| m.dec_deg);
        // een extra punt als er een mislukt
        let mut pos = 0usize;
        let mut idx = 0usize;
        while atts.len() < POINTS && pos < POINTS + 1 {
            self.check_cancel()?;
            if idx >= POINTS {
                self.snap(|s| {
                    s.points.push(PointState {
                        planned: None,
                        solved: None,
                        attempts: 0,
                        failed: false,
                        solve_s: None,
                    })
                });
            }
            if pos > 0 {
                self.phase(Phase::Moving(idx));
                if self.o.manual {
                    let q = tr!(
                        "Draai de uuras ongeveer {a}° {b} (koppeling los, de declinatie niet aanraken), zet de koppeling vast en klik op Verder.",
                        a = format!("{:.0}", self.o.step_deg),
                        b = dir.label()
                    );
                    if !self.ask(q)? {
                        return Err(Stop::Cancelled);
                    }
                } else if let (Some(ra0), Some(dec0)) = (start_ra, start_dec) {
                    // alleen de uuras: zelfde declinatie in het stelsel van de montering
                    let ra =
                        (ra0 - dir.sign() * self.o.step_deg * pos as f64 / 15.0).rem_euclid(24.0);
                    self.slew_native(ra, dec0)?;
                }
            }
            self.sleep(self.o.settle_s)?;
            match self.measure_point(idx)? {
                Some(f) => {
                    let a = Attitude::from_frame(&self.o.site, &f);
                    if let Some(prev) = atts.last() {
                        let sep = super::math::angle(prev.c, a.c).to_degrees();
                        if self.o.manual && sep < 2.0 {
                            self.log(
                                EventLevel::Warn,
                                tr!(
                                    "Het beeld is maar {a}° verschoven; draai verder.",
                                    a = format!("{sep:.1}")
                                ),
                            );
                            continue;
                        }
                    }
                    atts.push(a);
                    frames.push(f);
                }
                None => {
                    self.snap(|s| s.points[idx].failed = true);
                    self.log(
                        EventLevel::Warn,
                        tr!(
                            "Punt {n} overgeslagen: niet op te lossen (wolken?).",
                            n = idx + 1
                        ),
                    );
                }
            }
            pos += 1;
            idx += 1;
        }
        if atts.len() < 2 {
            return Err(Stop::Failed(
                tr!("Te weinig punten opgelost om de as te bepalen. Wacht op een opening in de wolken en probeer het opnieuw.")
                    .to_string(),
            ));
        }
        if atts.len() == 2 {
            self.log(
                EventLevel::Warn,
                tr!("Maar twee punten: de uitkomst heeft geen controle en is minder zeker."),
            );
        }
        let pole = self.o.site.target_pole();
        let fit = fit_axis(&atts, pole).map_err(|e| Stop::Failed(e.to_string()))?;
        let err = PolarError::between(fit.axis, pole, self.o.site.north());
        self.log(
            EventLevel::Info,
            tr!(
                "Fout: hoogte {a}′, azimut {b}′, totaal {c}′ (onzekerheid ≈ {d}′, rest {e}″).",
                a = format!("{:+.1}", err.alt_arcmin),
                b = format!("{:+.1}", err.right_arcmin()),
                c = format!("{:.1}", err.total_arcmin),
                d = format!("{:.2}", fit.sigma_arcmin),
                e = format!("{:.1}", fit.rms_arcsec)
            ),
        );
        self.snap(|s| {
            s.fit = Some(fit.clone());
            s.measured = Some(err);
            s.phase = Phase::Measured;
        });
        let entry_base = PolarHistoryEntry {
            time: self.hub.now(),
            lat_deg: self.o.site.lat_deg,
            purpose: match self.o.purpose {
                Purpose::Measure => "meting".into(),
                Purpose::Verify => "controle".into(),
            },
            before_alt_arcmin: err.alt_arcmin,
            before_right_arcmin: err.right_arcmin(),
            before_total_arcmin: err.total_arcmin,
            after_alt_arcmin: None,
            after_right_arcmin: None,
            after_total_arcmin: None,
            uncertainty_arcmin: fit.sigma_arcmin,
            step_deg: self.o.step_deg,
            refraction: self.o.site.refraction.is_some(),
            frames: atts.len() as u32,
        };
        self.snap(|s| s.entry = Some(entry_base.clone()));
        if !self.o.live || self.o.purpose == Purpose::Verify {
            return Ok(());
        }
        if self.o.pause_after_measure {
            *lock(&self.sh.answer) = None;
            loop {
                self.check_cancel()?;
                if self.sh.finish.load(Ordering::SeqCst) {
                    return Ok(());
                }
                if lock(&self.sh.answer).take() == Some(true) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
        }
        // bijstellen op het laatste punt
        let tracking = self
            .mount_status()
            .map(|m| m.tracking)
            .unwrap_or(self.o.assume_tracking);
        let live = LiveReference {
            axis: fit.axis,
            reference: *atts.last().expect("punt"),
            tracking,
            north: self.o.site.north(),
        };
        let mut hint = frames.last().map(|f| f.centre);
        self.phase(Phase::Adjusting);
        self.log(
            EventLevel::Info,
            tr!("Bijstellen: draai aan de knoppen en kijk naar de getallen. Klik op Klaar als de fout klein genoeg is."),
        );
        let mut fails = 0u32;
        loop {
            self.check_cancel()?;
            if self.sh.finish.load(Ordering::SeqCst) {
                break;
            }
            if self
                .o
                .max_live_frames
                .is_some_and(|m| lock(&self.sh.snap).live_frames >= m)
            {
                break;
            }
            match self.expose_and_solve(hint, None)? {
                Some(f) => {
                    fails = 0;
                    hint = Some(f.centre);
                    let a = Attitude::from_frame(&self.o.site, &f);
                    let u = live.update(&a);
                    let e = PolarError::between(u.axis, pole, self.o.site.north());
                    self.snap(|s| {
                        if let Some(prev) = s.current {
                            s.trail.push((prev.right_arcmin(), prev.alt_arcmin));
                            if s.trail.len() > 60 {
                                s.trail.remove(0);
                            }
                        } else if let Some(m) = s.measured {
                            s.trail.push((m.right_arcmin(), m.alt_arcmin));
                        }
                        s.current = Some(e);
                        s.live_frames += 1;
                        s.conditioning = Some(u.conditioning);
                        if let Some(en) = s.entry.as_mut() {
                            en.after_alt_arcmin = Some(e.alt_arcmin);
                            en.after_right_arcmin = Some(e.right_arcmin());
                            en.after_total_arcmin = Some(e.total_arcmin);
                        }
                    });
                    if u.conditioning < 0.2 {
                        self.log(
                            EventLevel::Warn,
                            tr!("Hoogte en azimut zijn hier slecht uit elkaar te houden (bijna in het oost-westvlak). Meet liever dichter bij de meridiaan."),
                        );
                    }
                }
                None => {
                    fails += 1;
                    self.snap(|s| s.live_failed += 1);
                    if fails == 3 {
                        self.log(
                            EventLevel::Warn,
                            tr!("Drie opnames op rij niet opgelost (wolken, of te ver gedraaid?)."),
                        );
                    }
                }
            }
        }
        let fin = lock(&self.sh.snap).current;
        if let Some(e) = fin {
            self.log(
                EventLevel::Info,
                tr!(
                    "Klaar: fout nu {a}′ (was {b}′).",
                    a = format!("{:.1}", e.total_arcmin),
                    b = format!("{:.1}", err.total_arcmin)
                ),
            );
        }
        Ok(())
    }

    /// Lokale sterrentijd (uren) volgens de montering, anders uit de klok van de hub.
    fn lst_h(&self) -> f64 {
        self.mount_status()
            .and_then(|m| m.sidereal_time_h)
            .unwrap_or_else(|| ephem::last_deg(self.hub.now(), self.o.site.lon_deg) / 15.0)
    }

    fn slew_native(&self, ra_h: f64, dec: f64) -> Step<()> {
        self.check_cancel()?;
        self.hub.slew_to_native(ra_h, dec);
        match self
            .hub
            .wait_idle(DeviceKind::Mount, Duration::from_secs(600), &self.sh.cancel)
        {
            Ok(()) => {}
            Err(_) if self.sh.cancel.is_cancelled() => return Err(Stop::Cancelled),
            Err(e) => return Err(Stop::Failed(e.to_string())),
        }
        // weigerde de hub (onder de grens) of de montering?
        if let Some(m) = self.mount_status() {
            let d_ra = ((m.ra_h - ra_h + 12.0).rem_euclid(24.0) - 12.0) * 15.0;
            if d_ra.abs() > 1.0 || (m.dec_deg - dec).abs() > 1.0 {
                return Err(Stop::Failed(
                    tr!("Richten naar het meetpunt lukte niet (onder de grens of geweigerd). Kies een ander beginpunt of de andere richting.")
                        .to_string(),
                ));
            }
        }
        Ok(())
    }

    /// Vraag iets aan de gebruiker en wacht op het antwoord.
    fn ask(&self, q: String) -> Step<bool> {
        *lock(&self.sh.answer) = None;
        self.snap(|s| {
            s.prompt = Some(q);
            s.phase = Phase::WaitingForUser;
        });
        loop {
            self.check_cancel()?;
            if let Some(a) = lock(&self.sh.answer).take() {
                self.snap(|s| s.prompt = None);
                return Ok(a);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    /// Belicht en los op op meetpunt `idx`, met herkansingen.
    fn measure_point(&self, idx: usize) -> Step<Option<PolarFrame>> {
        for attempt in 1..=self.o.attempts.max(1) {
            self.snap(|s| s.points[idx].attempts = attempt);
            let t0 = Instant::now();
            if let Some(f) = self.expose_and_solve(None, Some(idx))? {
                let secs = t0.elapsed().as_secs_f64();
                self.snap(|s| {
                    s.points[idx].solved = Some(f.centre);
                    s.points[idx].solve_s = Some(secs);
                });
                self.log(
                    EventLevel::Info,
                    tr!(
                        "Punt {n} opgelost: {a} {b}.",
                        n = idx + 1,
                        a = nachtwacht_devices::manager::fmt_ra(f.centre.0 / 15.0),
                        b = nachtwacht_devices::manager::fmt_dec(f.centre.1)
                    ),
                );
                return Ok(Some(f));
            }
            if attempt < self.o.attempts {
                self.sleep(self.o.settle_s.max(1.0))?;
            }
        }
        Ok(None)
    }

    /// Eén opname maken en oplossen. `hint`: J2000-midden om rond te zoeken (anders de
    /// montering). `None` als de opname of het oplossen mislukt.
    fn expose_and_solve(
        &self,
        hint: Option<(f64, f64)>,
        point: Option<usize>,
    ) -> Step<Option<PolarFrame>> {
        if let Some(i) = point {
            self.phase(Phase::Exposing(i));
        }
        let e = Exposure {
            seconds: self.o.exposure_s,
            light: true,
            bin: self.o.bin.max(1),
            gain: self.o.gain,
            offset: None,
            subframe: None,
        };
        // voortgang van de belichting bijhouden zolang er gewacht wordt
        let frame = {
            let hub = self.hub.clone();
            let sh = self.sh.clone();
            let done = Arc::new(AtomicBool::new(false));
            let d2 = done.clone();
            let watcher = std::thread::spawn(move || {
                while !d2.load(Ordering::SeqCst) {
                    let p = hub.snapshot().camera.and_then(|c| match c.state.activity {
                        nachtwacht_devices::manager::Activity::Exposing { progress, .. } => {
                            Some(progress)
                        }
                        _ => None,
                    });
                    lock(&sh.snap).exposure_progress = p;
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            let r = self.hub.expose_and_wait(e, &self.sh.cancel);
            done.store(true, Ordering::SeqCst);
            let _ = watcher.join();
            self.snap(|s| s.exposure_progress = None);
            match r {
                Ok(f) => f,
                Err(_) if self.sh.cancel.is_cancelled() => return Err(Stop::Cancelled),
                Err(e) => {
                    self.log(
                        EventLevel::Warn,
                        tr!("Opname mislukt: {e}", e = e.to_string()),
                    );
                    return Ok(None);
                }
            }
        };
        if let Some(i) = point {
            self.phase(Phase::Solving(i));
        }
        let mount = hint.or_else(|| {
            self.hub.snapshot().mount.and_then(|m| m.status).map(|st| {
                let (ra, dec) = mount_j2000(&st, frame.start);
                (ra, dec)
            })
        });
        let mut set = self.o.solve.clone();
        if hint.is_some() {
            set.radius_deg = set.radius_deg.max(3.0);
        } else {
            // met een grote poolfout wijst de montering ernaast
            set.radius_deg = set.radius_deg.max(8.0);
        }
        if mount.is_some() {
            // de plek is ongeveer bekend: de hele hemel afzoeken kost bij wolken alleen tijd
            set.blind_fallback = false;
        }
        let opts = set.solve_options(&self.sh.cancel, None);
        match self
            .svc
            .solve_frame(&frame, mount, &self.o.optics, &set, &opts)
        {
            Ok(r) => {
                let mid =
                    frame.start + chrono::Duration::milliseconds((frame.exposure_s * 500.0) as i64);
                Ok(Some(PolarFrame::from_solution(&r.solution, mid)))
            }
            Err(crate::SolveError::Cancelled) => Err(Stop::Cancelled),
            Err(e) => {
                self.log(EventLevel::Warn, e.to_string());
                Ok(None)
            }
        }
    }
}
