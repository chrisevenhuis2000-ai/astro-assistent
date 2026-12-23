//! Achtergrondbeheer van de apparaten: [`DeviceHub`].
//!
//! De interface (egui, elk beeld opnieuw getekend) en de CLI mogen nooit op een apparaat
//! wachten. Daarom draait elk gekoppeld apparaat op een eigen thread (een trage download van de
//! camera houdt een stopopdracht voor de montering niet op). Alle opdrachten van de hub zetten
//! alleen iets in een wachtrij en keren meteen terug; de toestand lees je als goedkope kopie met
//! [`DeviceHub::snapshot`]. Elke opdracht, elk resultaat, elke fout en elke veiligheidsactie komt
//! als regel in het logboek ([`HubEvent`]).
//!
//! - Status wordt ongeveer elke seconde gelezen, sneller tijdens richten, bewegen en belichten.
//! - Mislukt het lezen een paar keer op rij, dan gaat het apparaat naar `Error` en probeert de
//!   hub zelf opnieuw te verbinden, met steeds langere pauzes.
//! - [`DeviceHub::stop`] en [`DeviceHub::stop_all`] gaan voor in de wachtrij en schrappen
//!   bewegingen die daar nog stonden.
//! - Veiligheid ([`SafetyLimits`]): richten naar een doel onder de grens wordt geweigerd, en
//!   zakt de montering tijdens volgen of handmatig bewegen onder de grens, dan stopt de hub hem.
//! - Voor de CLI en de sequencer zijn er wachtende varianten (`*_and_wait`, [`DeviceHub::wait_idle`])
//!   met een [`CancelToken`]; ze gebruiken dezelfde opdrachten.

mod drivers;
#[cfg(test)]
mod tests;
mod worker;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_core::astro::horizon_alt;
use nachtwacht_core::ephem::{self, Equatorial, Observer};
use nachtwacht_i18n::tr;

use drivers::{CameraDriver, FocuserDriver, MountDriver, PanelDriver, RotatorDriver, WheelDriver};
use worker::{
    answer, kind_idx, lock, run, CameraCmd, Cmd, Ctx, Envelope, FocuserCmd, HubState, MountCmd,
    PanelCmd, Queue, Reply, RotatorCmd, Shared,
};

use crate::{
    Axis, Camera, CameraCaps, CameraStatus, DeviceError, DeviceInfo, DeviceKind, Exposure,
    FilterWheel, FilterWheelStatus, FlatPanel, FlatPanelStatus, Focuser, FocuserCaps,
    FocuserStatus, Frame, GuideDirection, Mount, MountCaps, MountStatus, Result, Rotator,
    RotatorStatus, TrackingRate,
};

/// Grootte van het logboek.
pub const EVENT_LOG_SIZE: usize = 500;
/// Aantal recente logregels in een [`HubSnapshot`].
pub const SNAPSHOT_EVENTS: usize = 50;

// ───────────────────────────── Coördinaten ─────────────────────────────

/// J2000 → JNow (schijnbare plaats van de dag: precessie, nutatie, aberratie). Uren en graden.
pub fn j2000_to_jnow(ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
    let e = ephem::apparent_place(ra_h * 15.0, dec_deg, t);
    (e.ra / 15.0, e.dec)
}

/// JNow → J2000, de omgekeerde van [`j2000_to_jnow`] (iteratief, beter dan 0,01″).
pub fn jnow_to_j2000(ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
    let to_vec = |ra_deg: f64, dec: f64| {
        let (a, d) = (ra_deg.to_radians(), dec.to_radians());
        [d.cos() * a.cos(), d.cos() * a.sin(), d.sin()]
    };
    let from_vec = |v: [f64; 3]| {
        let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let ra = v[1].atan2(v[0]).to_degrees().rem_euclid(360.0);
        let dec = (v[2] / n).clamp(-1.0, 1.0).asin().to_degrees();
        (ra, dec)
    };
    let target = to_vec(ra_h * 15.0, dec_deg);
    let mut g = target;
    for _ in 0..6 {
        let (gra, gdec) = from_vec(g);
        let a = ephem::apparent_place(gra, gdec, t);
        let av = to_vec(a.ra, a.dec);
        for i in 0..3 {
            g[i] += target[i] - av[i];
        }
    }
    let (ra, dec) = from_vec(g);
    (ra / 15.0, dec)
}

/// "05u35m17s".
pub fn fmt_ra(ra_h: f64) -> String {
    let s = (ra_h.rem_euclid(24.0) * 3600.0).round() as i64 % 86_400;
    format!("{:02}u{:02}m{:02}s", s / 3600, s / 60 % 60, s % 60)
}

/// "+22°00′59″".
pub fn fmt_dec(dec_deg: f64) -> String {
    let sign = if dec_deg < 0.0 { '-' } else { '+' };
    let s = (dec_deg.abs() * 3600.0).round() as i64;
    format!("{sign}{:02}°{:02}′{:02}″", s / 3600, s / 60 % 60, s % 60)
}

// ───────────────────────────── Openbare typen ─────────────────────────────

/// Verbinding van één apparaat.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum ConnState {
    #[default]
    Disconnected,
    Connecting,
    Connected,
    /// Verbinding mislukt of verloren; de tekst is voor de gebruiker.
    Error(String),
}

/// Waar een apparaat mee bezig is (volgens de hub).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Activity {
    #[default]
    Idle,
    Connecting,
    /// Richten naar dit doel, in het stelsel van de montering.
    Slewing {
        ra_h: f64,
        dec_deg: f64,
    },
    Parking,
    Homing,
    /// Handmatig bewegen met `nudge`.
    MovingAxis,
    Exposing {
        progress: f64,
        seconds: f64,
    },
    Downloading,
    MovingFocuser {
        target: i32,
    },
    MovingFilter {
        target: usize,
    },
    /// De rotator draait naar deze stand (graden).
    Rotating {
        target: f64,
    },
    /// De klep van het flatpaneel beweegt of de lamp komt op sterkte.
    PanelBusy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventLevel {
    Info,
    Warn,
    Error,
}

/// Eén regel in het logboek.
#[derive(Debug, Clone, PartialEq)]
pub struct HubEvent {
    /// Volgnummer, oplopend vanaf 1.
    pub seq: u64,
    pub time: DateTime<Utc>,
    pub kind: Option<DeviceKind>,
    pub level: EventLevel,
    pub text: String,
}

/// Toestand van één apparaatplek, hetzelfde voor elke soort.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SlotState {
    pub conn: ConnState,
    pub info: Option<DeviceInfo>,
    /// Tijd van de laatste geslaagde statusvraag.
    pub last_poll: Option<DateTime<Utc>>,
    pub activity: Activity,
    pub last_error: Option<String>,
    /// Opdrachten die nog in de wachtrij staan.
    pub queued: usize,
    /// Mislukte statusvragen op rij.
    pub failed_polls: u32,
    /// Pogingen tot opnieuw verbinden sinds de verbinding verloren ging.
    pub reconnect_attempts: u32,
    /// Wanneer de volgende poging is (alleen na verlies van de verbinding).
    pub next_reconnect: Option<DateTime<Utc>>,
}

/// Wat de hub weet van één apparaat.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceView<C, S> {
    pub state: SlotState,
    pub caps: Option<C>,
    pub status: Option<S>,
}

impl<C, S> Default for DeviceView<C, S> {
    fn default() -> Self {
        Self {
            state: SlotState::default(),
            caps: None,
            status: None,
        }
    }
}

/// Kopie van alles wat de interface wil tonen. Goedkoop genoeg om elk beeld op te vragen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HubSnapshot {
    pub mount: Option<DeviceView<MountCaps, MountStatus>>,
    /// Positie van de montering omgerekend naar J2000 (uren, graden), voor weergave.
    pub mount_j2000: Option<(f64, f64)>,
    pub camera: Option<DeviceView<CameraCaps, CameraStatus>>,
    pub focuser: Option<DeviceView<FocuserCaps, FocuserStatus>>,
    /// Het filterwiel heeft geen aparte mogelijkheden; namen staan in de status.
    pub filter_wheel: Option<DeviceView<(), FilterWheelStatus>>,
    pub rotator: Option<DeviceView<(), RotatorStatus>>,
    pub flat_panel: Option<DeviceView<(), FlatPanelStatus>>,
    /// Aantal opgehaalde beelden sinds de start van de hub.
    pub frame_count: u64,
    /// De laatste (hoogstens [`SNAPSHOT_EVENTS`]) logregels, oudste eerst.
    pub events: Vec<HubEvent>,
    /// Volgnummer van de nieuwste logregel (0: nog geen).
    pub event_seq: u64,
    pub safety: SafetyLimits,
}

impl HubSnapshot {
    /// De gemeenschappelijke toestand van een soort, als er een apparaat gekoppeld is.
    pub fn state(&self, kind: DeviceKind) -> Option<&SlotState> {
        match kind {
            DeviceKind::Mount => self.mount.as_ref().map(|v| &v.state),
            DeviceKind::Camera => self.camera.as_ref().map(|v| &v.state),
            DeviceKind::Focuser => self.focuser.as_ref().map(|v| &v.state),
            DeviceKind::FilterWheel => self.filter_wheel.as_ref().map(|v| &v.state),
            DeviceKind::Rotator => self.rotator.as_ref().map(|v| &v.state),
            DeviceKind::FlatPanel => self.flat_panel.as_ref().map(|v| &v.state),
        }
    }

    /// Verbonden, niets in de wachtrij en niet bezig.
    pub fn is_idle(&self, kind: DeviceKind) -> bool {
        self.state(kind).is_some_and(|s| {
            s.conn == ConnState::Connected && s.queued == 0 && s.activity == Activity::Idle
        })
    }
}

/// Veiligheidsgrenzen voor de montering.
#[derive(Debug, Clone, PartialEq)]
pub struct SafetyLimits {
    /// Minimale hoogte in graden (standaard 10). Zet op -90 om uit te zetten.
    pub min_altitude_deg: f64,
    /// Horizonprofiel als (azimut, hoogte)-paren zoals in de instellingen; leeg = geen.
    pub horizon: Vec<[f64; 2]>,
    /// Plaats van de waarnemer (de laptop rekent hiermee, niet met de montering).
    pub lat_deg: f64,
    pub lon_deg: f64,
}

impl Default for SafetyLimits {
    fn default() -> Self {
        Self {
            min_altitude_deg: 10.0,
            horizon: Vec::new(),
            lat_deg: 52.37,
            lon_deg: 4.90,
        }
    }
}

impl SafetyLimits {
    /// Plaats en horizon uit de instellingen, minimale hoogte 10°.
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        let l = s.location();
        Self {
            min_altitude_deg: 10.0,
            horizon: s.horizon(),
            lat_deg: l.lat,
            lon_deg: l.lon,
        }
    }

    /// Laagst toegestane hoogte in deze richting.
    pub fn limit_at(&self, az_deg: f64) -> f64 {
        if self.horizon.is_empty() {
            self.min_altitude_deg
        } else {
            self.min_altitude_deg
                .max(horizon_alt(&self.horizon, az_deg))
        }
    }

    /// Hoogte en azimut (graden) van een JNow-positie op tijdstip `t`.
    pub fn alt_az(&self, ra_jnow_h: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
        let h = Observer::new(self.lat_deg, self.lon_deg, 0.0).horizontal(
            Equatorial {
                ra: ra_jnow_h * 15.0,
                dec: dec_deg,
                dist_km: 0.0,
            },
            t,
        );
        (h.alt, h.az)
    }

    /// `Err((hoogte, grens))` als de positie (JNow) onder de grens staat.
    pub fn check(
        &self,
        ra_jnow_h: f64,
        dec_deg: f64,
        t: DateTime<Utc>,
    ) -> std::result::Result<(), (f64, f64)> {
        let (alt, az) = self.alt_az(ra_jnow_h, dec_deg, t);
        let lim = self.limit_at(az);
        if alt < lim {
            Err((alt, lim))
        } else {
            Ok(())
        }
    }
}

/// Afbreken van een wachtende aanroep, vanuit een andere thread.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
    /// Weer bruikbaar maken.
    pub fn reset(&self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Klok van de hub (voor tests met de simulatorklok).
pub type HubClock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// Instellingen van de hub. `Default` is goed voor echt gebruik.
#[derive(Clone)]
pub struct HubOptions {
    /// Statusvraag als het apparaat niets doet.
    pub poll_idle: Duration,
    /// Statusvraag tijdens richten, bewegen, focusseren en filter wisselen.
    pub poll_busy: Duration,
    /// Statusvraag tijdens een belichting.
    pub poll_exposing: Duration,
    /// Zoveel mislukte statusvragen op rij = verbinding verloren.
    pub fail_threshold: u32,
    /// Eerste pauze voor opnieuw verbinden; verdubbelt tot `reconnect_max`.
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    /// Langste duur van richten, parkeren of focusseren.
    pub move_timeout: Duration,
    /// Extra tijd bovenop de belichtingstijd voor uitlezen en ophalen.
    pub exposure_margin: Duration,
    pub clock: HubClock,
}

impl Default for HubOptions {
    fn default() -> Self {
        Self {
            poll_idle: Duration::from_millis(1000),
            poll_busy: Duration::from_millis(250),
            poll_exposing: Duration::from_millis(100),
            fail_threshold: 3,
            reconnect_min: Duration::from_secs(2),
            reconnect_max: Duration::from_secs(60),
            move_timeout: Duration::from_secs(600),
            exposure_margin: Duration::from_secs(120),
            clock: Arc::new(nachtwacht_core::clock::now),
        }
    }
}

impl std::fmt::Debug for HubOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HubOptions")
            .field("poll_idle", &self.poll_idle)
            .field("poll_busy", &self.poll_busy)
            .field("poll_exposing", &self.poll_exposing)
            .field("fail_threshold", &self.fail_threshold)
            .field("reconnect_min", &self.reconnect_min)
            .field("reconnect_max", &self.reconnect_max)
            .finish_non_exhaustive()
    }
}

/// Naam van een soort apparaat voor in teksten ("Montering").
pub fn kind_label(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Mount => tr!("Montering"),
        DeviceKind::Camera => tr!("Camera"),
        DeviceKind::Focuser => tr!("Focuser"),
        DeviceKind::FilterWheel => tr!("Filterwiel"),
        DeviceKind::Rotator => tr!("Rotator"),
        DeviceKind::FlatPanel => tr!("Flatpaneel"),
    }
}

// ───────────────────────────── De hub ─────────────────────────────

struct SlotHandle {
    queue: Arc<Queue>,
    thread: JoinHandle<()>,
}

/// Beheert hoogstens één apparaat van elke soort, elk op een eigen thread. Alle methoden keren
/// direct terug (behalve de `*_and_wait`-varianten en [`DeviceHub::wait_idle`]). `Send + Sync`:
/// deel hem met een `Arc` tussen interface, CLI en sequencer.
pub struct DeviceHub {
    shared: Arc<Shared>,
    slots: Mutex<[Option<SlotHandle>; 6]>,
    retired: Mutex<Vec<JoinHandle<()>>>,
    gen: AtomicU64,
}

impl Default for DeviceHub {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceHub {
    pub fn new() -> Self {
        Self::with_options(HubOptions::default())
    }

    pub fn with_options(opts: HubOptions) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(HubState::default()),
                frame: Mutex::new(None),
                opts,
            }),
            slots: Mutex::new([None, None, None, None, None, None]),
            retired: Mutex::new(Vec::new()),
            gen: AtomicU64::new(0),
        }
    }

    /// De klok van de hub ([`HubOptions::clock`]): de systeemklok, of in tests die van de
    /// simulator.
    pub fn now(&self) -> DateTime<Utc> {
        (self.shared.opts.clock)()
    }

    // ── koppelen ──

    pub fn attach_mount(&self, dev: Box<dyn Mount>) {
        self.attach(DeviceKind::Mount, |cx, q| {
            run(
                MountDriver {
                    dev,
                    last: None,
                    job: None,
                    nudging: false,
                    quiet_tracking: false,
                },
                q,
                cx,
            )
        });
    }

    pub fn attach_camera(&self, dev: Box<dyn Camera>) {
        self.attach(DeviceKind::Camera, |cx, q| {
            run(CameraDriver { dev, job: None }, q, cx)
        });
    }

    pub fn attach_focuser(&self, dev: Box<dyn Focuser>) {
        self.attach(DeviceKind::Focuser, |cx, q| {
            run(
                FocuserDriver {
                    dev,
                    max_step: None,
                    job: None,
                },
                q,
                cx,
            )
        });
    }

    pub fn attach_filter_wheel(&self, dev: Box<dyn FilterWheel>) {
        self.attach(DeviceKind::FilterWheel, |cx, q| {
            run(
                WheelDriver {
                    dev,
                    names: Vec::new(),
                    job: None,
                },
                q,
                cx,
            )
        });
    }

    pub fn attach_rotator(&self, dev: Box<dyn Rotator>) {
        self.attach(DeviceKind::Rotator, |cx, q| {
            run(RotatorDriver { dev, job: None }, q, cx)
        });
    }

    pub fn attach_flat_panel(&self, dev: Box<dyn FlatPanel>) {
        self.attach(DeviceKind::FlatPanel, |cx, q| {
            run(
                PanelDriver {
                    dev,
                    job: None,
                    last: None,
                },
                q,
                cx,
            )
        });
    }

    fn attach(&self, kind: DeviceKind, body: impl FnOnce(Ctx, Arc<Queue>) + Send + 'static) {
        self.detach(kind);
        let gen = self.gen.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut st = lock(&self.shared.state);
            st.gens[kind_idx(kind)] = gen;
            match kind {
                DeviceKind::Mount => {
                    st.mount = Some(DeviceView::default());
                    st.mount_j2000 = None;
                }
                DeviceKind::Camera => st.camera = Some(DeviceView::default()),
                DeviceKind::Focuser => st.focuser = Some(DeviceView::default()),
                DeviceKind::FilterWheel => st.wheel = Some(DeviceView::default()),
                DeviceKind::Rotator => st.rotator = Some(DeviceView::default()),
                DeviceKind::FlatPanel => st.panel = Some(DeviceView::default()),
            }
        }
        let queue = Arc::new(Queue::default());
        let cx = Ctx {
            sh: self.shared.clone(),
            kind,
            gen,
        };
        let q2 = queue.clone();
        let name = format!("nightgazer-{kind:?}").to_lowercase();
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(move || body(cx, q2))
            .expect("thread starten");
        lock(&self.slots)[kind_idx(kind)] = Some(SlotHandle { queue, thread });
    }

    /// Ontkoppel het apparaat van deze soort. Wacht niet: de thread stopt op de achtergrond
    /// (zonder iets te bewegen) en wordt bij het opruimen van de hub afgewacht. Stops die nog
    /// in de wachtrij stonden ([`DeviceHub::stop`], `nudge_stop`, afbreken, focuser stoppen)
    /// gaan eerst nog naar het apparaat; al het andere vervalt.
    pub fn detach(&self, kind: DeviceKind) {
        let h = lock(&self.slots)[kind_idx(kind)].take();
        if let Some(h) = h {
            {
                let mut q = lock(&h.queue.inner);
                q.shutdown = true;
                // een stop die net verstuurd is, moet het apparaat nog bereiken; de rest vervalt
                let mut keep = VecDeque::new();
                for e in q.cmds.drain(..) {
                    if e.cmd.is_stop() {
                        keep.push_back(e);
                    } else {
                        answer(
                            e.reply,
                            Err(DeviceError::Cancelled(
                                tr!("Apparaat ontkoppeld").to_string(),
                            )),
                        );
                    }
                }
                q.cmds = keep;
            }
            h.queue.cv.notify_all();
            lock(&self.retired).push(h.thread);
            let mut st = lock(&self.shared.state);
            st.gens[kind_idx(kind)] = 0;
            match kind {
                DeviceKind::Mount => {
                    st.mount = None;
                    st.mount_j2000 = None;
                }
                DeviceKind::Camera => st.camera = None,
                DeviceKind::Focuser => st.focuser = None,
                DeviceKind::FilterWheel => st.wheel = None,
                DeviceKind::Rotator => st.rotator = None,
                DeviceKind::FlatPanel => st.panel = None,
            }
        }
    }

    pub fn is_attached(&self, kind: DeviceKind) -> bool {
        lock(&self.slots)[kind_idx(kind)].is_some()
    }

    pub fn connect(&self, kind: DeviceKind) {
        self.send(kind, Cmd::Connect, None, false);
    }

    pub fn disconnect(&self, kind: DeviceKind) {
        self.send(kind, Cmd::Disconnect, None, false);
    }

    // ── toestand ──

    pub fn snapshot(&self) -> HubSnapshot {
        let st = lock(&self.shared.state);
        let skip = st.events.len().saturating_sub(SNAPSHOT_EVENTS);
        HubSnapshot {
            mount: st.mount.clone(),
            mount_j2000: st.mount_j2000,
            camera: st.camera.clone(),
            focuser: st.focuser.clone(),
            filter_wheel: st.wheel.clone(),
            rotator: st.rotator.clone(),
            flat_panel: st.panel.clone(),
            frame_count: st.frame_count,
            events: st.events.iter().skip(skip).cloned().collect(),
            event_seq: st.seq,
            safety: st.safety.clone(),
        }
    }

    /// Logregels met een volgnummer groter dan `seq` (die nog in het logboek staan).
    pub fn events_since(&self, seq: u64) -> Vec<HubEvent> {
        lock(&self.shared.state)
            .events
            .iter()
            .filter(|e| e.seq > seq)
            .cloned()
            .collect()
    }

    /// Haal het laatst opgehaalde beeld op (één keer; daarna `None` tot het volgende).
    pub fn take_frame(&self) -> Option<Arc<Frame>> {
        lock(&self.shared.frame).take()
    }

    /// Het laatst opgehaalde beeld, zonder het weg te nemen.
    pub fn latest_frame(&self) -> Option<Arc<Frame>> {
        lock(&self.shared.frame).clone()
    }

    pub fn set_safety_limits(&self, limits: SafetyLimits) {
        lock(&self.shared.state).safety = limits;
    }

    pub fn safety_limits(&self) -> SafetyLimits {
        lock(&self.shared.state).safety.clone()
    }

    /// Schrijf een eigen regel in het logboek (bv. van de sequencer).
    pub fn log(&self, kind: Option<DeviceKind>, level: EventLevel, text: impl Into<String>) {
        self.shared.log(kind, level, text.into());
    }

    // ── montering ──

    /// Richt naar een J2000-positie (uren, graden); de hub rekent om naar het stelsel van de
    /// montering. Geweigerd onder de veiligheidsgrens of als de montering geparkeerd is.
    pub fn slew_to_j2000(&self, ra_h: f64, dec_deg: f64) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SlewJ2000(ra_h, dec_deg)),
            None,
            false,
        );
    }

    /// Richt naar een positie in het stelsel van de montering (`MountStatus::equinox`).
    pub fn slew_to_native(&self, ra_h: f64, dec_deg: f64) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SlewNative(ra_h, dec_deg)),
            None,
            false,
        );
    }

    pub fn sync_j2000(&self, ra_h: f64, dec_deg: f64) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SyncJ2000(ra_h, dec_deg)),
            None,
            false,
        );
    }

    pub fn sync_native(&self, ra_h: f64, dec_deg: f64) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SyncNative(ra_h, dec_deg)),
            None,
            false,
        );
    }

    /// Stop richten en elke asbeweging. Gaat voor in de wachtrij en schrapt bewegingen die daar
    /// nog stonden.
    pub fn stop(&self) {
        self.send(DeviceKind::Mount, Cmd::Mount(MountCmd::Stop), None, true);
    }

    pub fn set_tracking(&self, on: bool) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SetTracking(on)),
            None,
            false,
        );
    }

    pub fn set_tracking_rate(&self, rate: TrackingRate) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SetTrackingRate(rate)),
            None,
            false,
        );
    }

    pub fn park(&self) {
        self.send(DeviceKind::Mount, Cmd::Mount(MountCmd::Park), None, false);
    }

    pub fn unpark(&self) {
        self.send(DeviceKind::Mount, Cmd::Mount(MountCmd::Unpark), None, false);
    }

    pub fn find_home(&self) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::FindHome),
            None,
            false,
        );
    }

    /// Beweeg een as met deze snelheid (graden/s, teken = richting); 0 stopt die as.
    pub fn nudge(&self, axis: Axis, rate_deg_s: f64) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::Nudge(axis, rate_deg_s)),
            None,
            false,
        );
    }

    /// Stop handmatig bewegen op beide assen. Gaat voor in de wachtrij.
    pub fn nudge_stop(&self) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::NudgeStop),
            None,
            true,
        );
    }

    /// Korte correctie (geleiden). Wordt niet gelogd.
    pub fn pulse_guide(&self, dir: GuideDirection, ms: u32) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::PulseGuide(dir, ms)),
            None,
            false,
        );
    }

    /// Stuur tijd en plaats van de laptop naar de montering.
    pub fn sync_time_and_site(
        &self,
        now: DateTime<Utc>,
        lat_deg: f64,
        lon_deg: f64,
        elevation_m: f64,
    ) {
        self.send(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::TimeSite(now, lat_deg, lon_deg, elevation_m)),
            None,
            false,
        );
    }

    // ── camera ──

    /// Belicht en haal het beeld op; het resultaat komt via [`DeviceHub::take_frame`] en
    /// `frame_count` in de snapshot.
    pub fn expose(&self, e: Exposure) {
        self.send(
            DeviceKind::Camera,
            Cmd::Camera(CameraCmd::Expose(e)),
            None,
            false,
        );
    }

    /// Breek de belichting af (beeld weg). Gaat voor in de wachtrij.
    pub fn abort_exposure(&self) {
        self.send(
            DeviceKind::Camera,
            Cmd::Camera(CameraCmd::Abort),
            None,
            true,
        );
    }

    /// Beëindig de belichting nu en haal op wat er is.
    pub fn stop_exposure(&self) {
        self.send(
            DeviceKind::Camera,
            Cmd::Camera(CameraCmd::Stop),
            None,
            false,
        );
    }

    pub fn set_cooler(&self, on: bool, target_c: Option<f64>) {
        self.send(
            DeviceKind::Camera,
            Cmd::Camera(CameraCmd::SetCooler(on, target_c)),
            None,
            false,
        );
    }

    // ── focuser ──

    pub fn focus_move_to(&self, position: i32) {
        self.send(
            DeviceKind::Focuser,
            Cmd::Focuser(FocuserCmd::MoveTo(position)),
            None,
            false,
        );
    }

    /// Beweeg ten opzichte van de huidige stand (die de werkthread vlak ervoor leest).
    pub fn focus_move_by(&self, steps: i32) {
        self.send(
            DeviceKind::Focuser,
            Cmd::Focuser(FocuserCmd::MoveBy(steps)),
            None,
            false,
        );
    }

    /// Stop de focuser. Gaat voor in de wachtrij.
    pub fn focus_halt(&self) {
        self.send(
            DeviceKind::Focuser,
            Cmd::Focuser(FocuserCmd::Halt),
            None,
            true,
        );
    }

    pub fn set_temp_comp(&self, on: bool) {
        self.send(
            DeviceKind::Focuser,
            Cmd::Focuser(FocuserCmd::TempComp(on)),
            None,
            false,
        );
    }

    // ── filterwiel ──

    /// Zet filter `index` (vanaf 0) voor de camera.
    pub fn set_filter(&self, index: usize) {
        self.send(DeviceKind::FilterWheel, Cmd::Wheel(index), None, false);
    }

    // ── rotator ──

    /// Draai de rotator naar deze stand (graden).
    pub fn rotate_to(&self, position_deg: f64) {
        self.send(
            DeviceKind::Rotator,
            Cmd::Rotator(RotatorCmd::MoveTo(position_deg)),
            None,
            false,
        );
    }

    /// Stop de rotator. Gaat voor in de wachtrij.
    pub fn rotator_halt(&self) {
        self.send(
            DeviceKind::Rotator,
            Cmd::Rotator(RotatorCmd::Halt),
            None,
            true,
        );
    }

    /// Zeg dat de huidige stand deze hoek aan de hemel is.
    pub fn rotator_sync(&self, position_deg: f64) {
        self.send(
            DeviceKind::Rotator,
            Cmd::Rotator(RotatorCmd::Sync(position_deg)),
            None,
            false,
        );
    }

    // ── flatpaneel ──

    /// Lamp van het flatpaneel aan op deze helderheid, of uit met `None`.
    pub fn panel_light(&self, brightness: Option<i32>) {
        self.send(
            DeviceKind::FlatPanel,
            Cmd::Panel(PanelCmd::Light(brightness)),
            None,
            false,
        );
    }

    /// Klep van het flatpaneel open of dicht.
    pub fn panel_cover(&self, open: bool) {
        self.send(
            DeviceKind::FlatPanel,
            Cmd::Panel(PanelCmd::Cover(open)),
            None,
            false,
        );
    }

    /// Stop de klep. Gaat voor in de wachtrij.
    pub fn panel_halt(&self) {
        self.send(
            DeviceKind::FlatPanel,
            Cmd::Panel(PanelCmd::HaltCover),
            None,
            true,
        );
    }

    // ── alles ──

    /// Noodstop: richten afbreken, assen stoppen, belichting afbreken, focuser stoppen. Kan
    /// altijd en vanuit elke thread; gaat overal voor in de wachtrij.
    pub fn stop_all(&self) {
        self.shared.log(
            None,
            EventLevel::Warn,
            tr!("Noodstop: alles wordt gestopt").to_string(),
        );
        for (kind, cmd) in [
            (DeviceKind::Mount, Cmd::Mount(MountCmd::Stop)),
            (DeviceKind::Camera, Cmd::Camera(CameraCmd::Abort)),
            (DeviceKind::Focuser, Cmd::Focuser(FocuserCmd::Halt)),
            (DeviceKind::Rotator, Cmd::Rotator(RotatorCmd::Halt)),
            (DeviceKind::FlatPanel, Cmd::Panel(PanelCmd::HaltCover)),
        ] {
            if self.is_attached(kind) {
                self.send(kind, cmd, None, true);
            }
        }
    }

    // ── wachtende varianten ──

    /// Wacht tot het apparaat verbonden is, niets in de wachtrij heeft en niet bezig is.
    pub fn wait_idle(
        &self,
        kind: DeviceKind,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let end = Instant::now() + timeout;
        loop {
            {
                let st = lock(&self.shared.state);
                let h = &*st;
                let s = match kind {
                    DeviceKind::Mount => h.mount.as_ref().map(|v| &v.state),
                    DeviceKind::Camera => h.camera.as_ref().map(|v| &v.state),
                    DeviceKind::Focuser => h.focuser.as_ref().map(|v| &v.state),
                    DeviceKind::FilterWheel => h.wheel.as_ref().map(|v| &v.state),
                    DeviceKind::Rotator => h.rotator.as_ref().map(|v| &v.state),
                    DeviceKind::FlatPanel => h.panel.as_ref().map(|v| &v.state),
                };
                let Some(s) = s else {
                    return Err(not_attached(kind));
                };
                if s.queued == 0 && s.activity == Activity::Idle {
                    return match &s.conn {
                        ConnState::Connected => Ok(()),
                        ConnState::Error(t) => Err(DeviceError::Io(t.clone())),
                        _ => Err(DeviceError::NotConnected(tr!(
                            "{dev} is niet verbonden",
                            dev = kind_label(kind)
                        ))),
                    };
                }
            }
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            if Instant::now() >= end {
                return Err(timed_out());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Verbind en wacht tot het gelukt of mislukt is.
    pub fn connect_and_wait(&self, kind: DeviceKind, timeout: Duration) -> Result<()> {
        let rx = self.send_wait(kind, Cmd::Connect);
        wait_reply(rx, timeout, &CancelToken::new()).map(|_| ())
    }

    /// Richt naar J2000 (uren, graden) en wacht tot de montering er staat. Afbreken via
    /// `cancel` stopt de montering.
    pub fn slew_and_wait(
        &self,
        ra_h: f64,
        dec_deg: f64,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SlewJ2000(ra_h, dec_deg)),
        );
        self.wait_or(rx, timeout, cancel, || self.stop())
            .map(|_| ())
    }

    /// Sync op een J2000-positie (uren, graden; de hub rekent om naar het stelsel van de
    /// montering) en wacht tot de montering hem aangenomen of geweigerd heeft.
    pub fn sync_and_wait(&self, ra_h: f64, dec_deg: f64, timeout: Duration) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::Mount,
            Cmd::Mount(MountCmd::SyncJ2000(ra_h, dec_deg)),
        );
        wait_reply(rx, timeout, &CancelToken::new()).map(|_| ())
    }

    /// Parkeer en wacht. Afbreken stopt de montering.
    pub fn park_and_wait(&self, timeout: Duration, cancel: &CancelToken) -> Result<()> {
        let rx = self.send_wait(DeviceKind::Mount, Cmd::Mount(MountCmd::Park));
        self.wait_or(rx, timeout, cancel, || self.stop())
            .map(|_| ())
    }

    /// Belicht, haal op en geef het beeld. Afbreken breekt de belichting af. Het beeld staat
    /// daarna ook in [`DeviceHub::latest_frame`] / `take_frame`.
    pub fn expose_and_wait(&self, e: Exposure, cancel: &CancelToken) -> Result<Arc<Frame>> {
        let timeout = Duration::from_secs_f64(e.seconds.max(0.0))
            + self.shared.opts.exposure_margin
            + Duration::from_secs(5);
        let rx = self.send_wait(DeviceKind::Camera, Cmd::Camera(CameraCmd::Expose(e)));
        match self.wait_or(rx, timeout, cancel, || self.abort_exposure())? {
            Some(f) => Ok(f),
            None => Err(DeviceError::Invalid(
                tr!("Geen beeld ontvangen").to_string(),
            )),
        }
    }

    /// Focuser naar een stand en wachten. Afbreken stopt de focuser.
    pub fn focus_move_and_wait(
        &self,
        position: i32,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::Focuser,
            Cmd::Focuser(FocuserCmd::MoveTo(position)),
        );
        self.wait_or(rx, timeout, cancel, || self.focus_halt())
            .map(|_| ())
    }

    /// Rotator naar een stand en wachten. Afbreken stopt de rotator.
    pub fn rotate_and_wait(
        &self,
        position_deg: f64,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::Rotator,
            Cmd::Rotator(RotatorCmd::MoveTo(position_deg)),
        );
        self.wait_or(rx, timeout, cancel, || self.rotator_halt())
            .map(|_| ())
    }

    /// Sync van de rotator en wachten op het antwoord.
    pub fn rotator_sync_and_wait(
        &self,
        position_deg: f64,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::Rotator,
            Cmd::Rotator(RotatorCmd::Sync(position_deg)),
        );
        self.wait_or(rx, timeout, cancel, || {}).map(|_| ())
    }

    /// Lamp van het flatpaneel zetten en wachten tot hij stabiel brandt (of uit is).
    pub fn panel_light_and_wait(
        &self,
        brightness: Option<i32>,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(
            DeviceKind::FlatPanel,
            Cmd::Panel(PanelCmd::Light(brightness)),
        );
        self.wait_or(rx, timeout, cancel, || {}).map(|_| ())
    }

    /// Klep van het flatpaneel open of dicht en wachten. Afbreken stopt de klep.
    pub fn panel_cover_and_wait(
        &self,
        open: bool,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(DeviceKind::FlatPanel, Cmd::Panel(PanelCmd::Cover(open)));
        self.wait_or(rx, timeout, cancel, || self.panel_halt())
            .map(|_| ())
    }

    /// Filter wisselen en wachten.
    pub fn set_filter_and_wait(
        &self,
        index: usize,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<()> {
        let rx = self.send_wait(DeviceKind::FilterWheel, Cmd::Wheel(index));
        self.wait_or(rx, timeout, cancel, || {}).map(|_| ())
    }

    fn wait_or(
        &self,
        rx: mpsc::Receiver<Result<Option<Arc<Frame>>>>,
        timeout: Duration,
        cancel: &CancelToken,
        on_abort: impl FnOnce(),
    ) -> Result<Option<Arc<Frame>>> {
        let r = wait_reply(rx, timeout, cancel);
        if matches!(
            r,
            Err(DeviceError::Cancelled(_)) | Err(DeviceError::Timeout(_))
        ) && (cancel.is_cancelled() || matches!(r, Err(DeviceError::Timeout(_))))
        {
            on_abort();
        }
        r
    }

    fn send_wait(&self, kind: DeviceKind, cmd: Cmd) -> mpsc::Receiver<Result<Option<Arc<Frame>>>> {
        let (tx, rx) = mpsc::channel();
        self.send(kind, cmd, Some(tx), false);
        rx
    }

    fn send(&self, kind: DeviceKind, cmd: Cmd, reply: Option<Reply>, urgent: bool) {
        let slots = lock(&self.slots);
        let Some(slot) = slots[kind_idx(kind)].as_ref() else {
            drop(slots);
            let e = not_attached(kind);
            self.shared.log(Some(kind), EventLevel::Warn, e.to_string());
            answer(reply, Err(e));
            return;
        };
        let mut q = lock(&slot.queue.inner);
        let mut purged = 0usize;
        if urgent {
            let mut keep = VecDeque::with_capacity(q.cmds.len());
            for e in q.cmds.drain(..) {
                if e.cmd.is_motion() {
                    purged += 1;
                    answer(
                        e.reply,
                        Err(DeviceError::Cancelled(
                            tr!("Geannuleerd door een stop").to_string(),
                        )),
                    );
                } else {
                    keep.push_back(e);
                }
            }
            q.cmds = keep;
            q.cmds.push_front(Envelope { cmd, reply });
        } else {
            q.cmds.push_back(Envelope { cmd, reply });
        }
        {
            let mut st = lock(&self.shared.state);
            if let Some(s) = st.slot_mut(kind) {
                s.queued = (s.queued + 1).saturating_sub(purged);
            }
            if purged > 0 {
                let now = self.shared.now();
                st.push_event(
                    now,
                    Some(kind),
                    EventLevel::Warn,
                    tr!("{n} opdracht(en) in de wachtrij geschrapt", n = purged),
                );
            }
        }
        drop(q);
        slot.queue.cv.notify_one();
    }
}

fn not_attached(kind: DeviceKind) -> DeviceError {
    DeviceError::NotConnected(tr!(
        "{dev}: geen apparaat gekoppeld",
        dev = kind_label(kind)
    ))
}

fn cancelled() -> DeviceError {
    DeviceError::Cancelled(tr!("Wachten afgebroken").to_string())
}

fn timed_out() -> DeviceError {
    DeviceError::Timeout(tr!("Wachten duurde te lang").to_string())
}

fn wait_reply(
    rx: mpsc::Receiver<Result<Option<Arc<Frame>>>>,
    timeout: Duration,
    cancel: &CancelToken,
) -> Result<Option<Arc<Frame>>> {
    let end = Instant::now() + timeout;
    loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(DeviceError::Cancelled(
                    tr!("Apparaat ontkoppeld").to_string(),
                ))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        if Instant::now() >= end {
            return Err(timed_out());
        }
    }
}

impl Drop for DeviceHub {
    /// Threads stoppen zonder iets te bewegen of te parkeren; een lopende belichting wordt
    /// afgebroken. Een stop die vlak hiervoor verstuurd is, komt nog bij het apparaat aan. Wacht hoogstens ~3 s op threads die in een trage driveraanroep zitten.
    fn drop(&mut self) {
        for k in DeviceKind::ALL {
            self.detach(k);
        }
        let threads: Vec<JoinHandle<()>> = std::mem::take(&mut *lock(&self.retired));
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end && !threads.iter().all(|t| t.is_finished()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        for t in threads {
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}
