//! Binnenkant van de hub: opdrachten, wachtrij, gedeelde toestand en de lus van een werkthread
//! (statusvragen, verbindingsverlies, opnieuw verbinden).

use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_i18n::tr;

use super::{
    kind_label, Activity, ConnState, DeviceView, EventLevel, HubEvent, HubOptions, SafetyLimits,
    SlotState, EVENT_LOG_SIZE,
};
use crate::{
    Axis, CameraCaps, CameraStatus, Device, DeviceError, DeviceInfo, DeviceKind, Exposure,
    FilterWheelStatus, FlatPanelStatus, FocuserCaps, FocuserStatus, Frame, GuideDirection,
    MountCaps, MountStatus, Result, RotatorStatus, TrackingRate,
};

// ───────────────────────────── Intern: opdrachten ─────────────────────────────

pub(super) type Reply = mpsc::Sender<Result<Option<Arc<Frame>>>>;

#[derive(Debug, Clone)]
pub(super) enum MountCmd {
    SlewJ2000(f64, f64),
    SlewNative(f64, f64),
    SyncJ2000(f64, f64),
    SyncNative(f64, f64),
    Stop,
    SetTracking(bool),
    SetTrackingRate(TrackingRate),
    Park,
    Unpark,
    FindHome,
    Nudge(Axis, f64),
    NudgeStop,
    PulseGuide(GuideDirection, u32),
    TimeSite(DateTime<Utc>, f64, f64, f64),
}

#[derive(Debug, Clone)]
pub(super) enum CameraCmd {
    Expose(Exposure),
    Abort,
    Stop,
    SetCooler(bool, Option<f64>),
}

#[derive(Debug, Clone)]
pub(super) enum FocuserCmd {
    MoveTo(i32),
    MoveBy(i32),
    Halt,
    TempComp(bool),
}

#[derive(Debug, Clone)]
pub(super) enum RotatorCmd {
    MoveTo(f64),
    Halt,
    Sync(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum PanelCmd {
    /// Lamp aan op deze helderheid, of uit.
    Light(Option<i32>),
    /// Klep open of dicht.
    Cover(bool),
    HaltCover,
}

#[derive(Debug, Clone)]
pub(super) enum Cmd {
    Connect,
    Disconnect,
    Mount(MountCmd),
    Camera(CameraCmd),
    Focuser(FocuserCmd),
    Wheel(usize),
    Rotator(RotatorCmd),
    Panel(PanelCmd),
}

impl Cmd {
    /// Beweegt deze opdracht iets (en vervalt hij dus bij een stop)?
    pub(super) fn is_motion(&self) -> bool {
        matches!(
            self,
            Cmd::Mount(
                MountCmd::SlewJ2000(..)
                    | MountCmd::SlewNative(..)
                    | MountCmd::Park
                    | MountCmd::FindHome
                    | MountCmd::Nudge(..)
                    | MountCmd::PulseGuide(..)
            ) | Cmd::Camera(CameraCmd::Expose(_))
                | Cmd::Focuser(FocuserCmd::MoveTo(_) | FocuserCmd::MoveBy(_))
                | Cmd::Rotator(RotatorCmd::MoveTo(_))
                | Cmd::Panel(PanelCmd::Cover(_))
        )
    }
}

impl Cmd {
    /// Een stop die ook bij ontkoppelen en afsluiten nog naar het apparaat moet.
    pub(super) fn is_stop(&self) -> bool {
        matches!(
            self,
            Cmd::Mount(MountCmd::Stop | MountCmd::NudgeStop)
                | Cmd::Camera(CameraCmd::Abort)
                | Cmd::Focuser(FocuserCmd::Halt)
                | Cmd::Rotator(RotatorCmd::Halt)
                | Cmd::Panel(PanelCmd::HaltCover)
        )
    }
}

pub(super) struct Envelope {
    pub(super) cmd: Cmd,
    pub(super) reply: Option<Reply>,
}

#[derive(Default)]
pub(super) struct QState {
    pub(super) cmds: VecDeque<Envelope>,
    pub(super) shutdown: bool,
}

#[derive(Default)]
pub(super) struct Queue {
    pub(super) inner: Mutex<QState>,
    pub(super) cv: Condvar,
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn answer(reply: Option<Reply>, r: Result<Option<Arc<Frame>>>) {
    if let Some(tx) = reply {
        let _ = tx.send(r);
    }
}

pub(super) fn kind_idx(k: DeviceKind) -> usize {
    k.index()
}

// ───────────────────────────── Intern: gedeelde toestand ─────────────────────────────

#[derive(Default)]
pub(super) struct HubState {
    pub(super) mount: Option<DeviceView<MountCaps, MountStatus>>,
    pub(super) mount_j2000: Option<(f64, f64)>,
    pub(super) camera: Option<DeviceView<CameraCaps, CameraStatus>>,
    pub(super) focuser: Option<DeviceView<FocuserCaps, FocuserStatus>>,
    pub(super) wheel: Option<DeviceView<(), FilterWheelStatus>>,
    pub(super) rotator: Option<DeviceView<(), RotatorStatus>>,
    pub(super) panel: Option<DeviceView<(), FlatPanelStatus>>,
    pub(super) frame_count: u64,
    pub(super) events: VecDeque<HubEvent>,
    pub(super) seq: u64,
    pub(super) safety: SafetyLimits,
    pub(super) gens: [u64; 6],
}

impl HubState {
    pub(super) fn slot_mut(&mut self, k: DeviceKind) -> Option<&mut SlotState> {
        match k {
            DeviceKind::Mount => self.mount.as_mut().map(|v| &mut v.state),
            DeviceKind::Camera => self.camera.as_mut().map(|v| &mut v.state),
            DeviceKind::Focuser => self.focuser.as_mut().map(|v| &mut v.state),
            DeviceKind::FilterWheel => self.wheel.as_mut().map(|v| &mut v.state),
            DeviceKind::Rotator => self.rotator.as_mut().map(|v| &mut v.state),
            DeviceKind::FlatPanel => self.panel.as_mut().map(|v| &mut v.state),
        }
    }

    pub(super) fn push_event(
        &mut self,
        time: DateTime<Utc>,
        kind: Option<DeviceKind>,
        level: EventLevel,
        text: String,
    ) {
        self.seq += 1;
        if self.events.len() >= EVENT_LOG_SIZE {
            self.events.pop_front();
        }
        self.events.push_back(HubEvent {
            seq: self.seq,
            time,
            kind,
            level,
            text,
        });
    }
}

pub(super) struct Shared {
    pub(super) state: Mutex<HubState>,
    pub(super) frame: Mutex<Option<Arc<Frame>>>,
    pub(super) opts: HubOptions,
}

impl Shared {
    pub(super) fn now(&self) -> DateTime<Utc> {
        (self.opts.clock)()
    }

    pub(super) fn log(&self, kind: Option<DeviceKind>, level: EventLevel, text: String) {
        let now = self.now();
        lock(&self.state).push_event(now, kind, level, text);
    }
}

/// Toegang van een werkthread tot de gedeelde toestand; schrijft alleen zolang zijn apparaat
/// nog gekoppeld is (generatie klopt).
pub(super) struct Ctx {
    pub(super) sh: Arc<Shared>,
    pub(super) kind: DeviceKind,
    pub(super) gen: u64,
}

impl Ctx {
    pub(super) fn now(&self) -> DateTime<Utc> {
        self.sh.now()
    }

    pub(super) fn with<R>(&self, f: impl FnOnce(&mut HubState) -> R) -> Option<R> {
        let mut st = lock(&self.sh.state);
        if st.gens[kind_idx(self.kind)] != self.gen {
            return None;
        }
        Some(f(&mut st))
    }

    pub(super) fn slot(&self, f: impl FnOnce(&mut SlotState)) {
        let kind = self.kind;
        self.with(|st| {
            if let Some(s) = st.slot_mut(kind) {
                f(s)
            }
        });
    }

    pub(super) fn activity(&self, a: Activity) {
        self.slot(|s| s.activity = a);
    }

    pub(super) fn log(&self, level: EventLevel, text: String) {
        let (now, kind) = (self.now(), self.kind);
        self.with(|st| st.push_event(now, Some(kind), level, text));
    }

    pub(super) fn info(&self, text: String) {
        self.log(EventLevel::Info, text);
    }

    /// Fout loggen en als laatste fout bewaren.
    pub(super) fn fail(&self, level: EventLevel, text: String) {
        let t = text.clone();
        self.slot(|s| s.last_error = Some(t));
        self.log(level, text);
    }

    pub(super) fn safety(&self) -> SafetyLimits {
        lock(&self.sh.state).safety.clone()
    }

    pub(super) fn label(&self) -> &'static str {
        kind_label(self.kind)
    }
}

// ───────────────────────────── Intern: werkthread ─────────────────────────────

pub(super) trait Driver: Send + 'static {
    fn dev(&mut self) -> &mut dyn Device;
    /// Mogelijkheden lezen na verbinden.
    fn load(&mut self, cx: &Ctx) -> Result<()>;
    /// Status lezen en lopende opdrachten bijwerken. Een fout telt als mislukte statusvraag.
    fn poll(&mut self, cx: &Ctx) -> Result<()>;
    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx);
    fn poll_interval(&self, o: &HubOptions) -> Duration;
    /// Lopende opdrachten afbreken met deze fout (zonder het apparaat aan te sturen).
    fn cancel(&mut self, err: DeviceError, cx: &Ctx);
    /// Netjes stoppen bij afsluiten (niets bewegen; een belichting mag afgebroken worden).
    fn shutdown(&mut self, cx: &Ctx);
    /// Status en mogelijkheden wissen na verbreken.
    fn clear(&mut self, cx: &Ctx);
}

pub(super) struct Link {
    pub(super) connected: bool,
    pub(super) fails: u32,
    pub(super) auto: bool,
    pub(super) attempts: u32,
    pub(super) backoff: Duration,
    pub(super) next_reconnect: Instant,
    pub(super) next_poll: Instant,
}

pub(super) enum Msg {
    Shutdown,
    Cmd(Envelope),
    Tick,
}

pub(super) fn run<D: Driver>(mut d: D, q: Arc<Queue>, cx: Ctx) {
    let opts = cx.sh.opts.clone();
    let mut link = Link {
        connected: false,
        fails: 0,
        auto: false,
        attempts: 0,
        backoff: opts.reconnect_min,
        next_reconnect: Instant::now(),
        next_poll: Instant::now(),
    };
    loop {
        let due = match (link.connected, link.auto) {
            (true, _) => Some(link.next_poll),
            (false, true) => Some(link.next_reconnect),
            _ => None,
        };
        let msg = {
            let mut g = lock(&q.inner);
            loop {
                if g.shutdown {
                    // bij ontkoppelen blijven alleen stops staan: die gaan nog naar het
                    // apparaat, daarna stopt de thread
                    break match g.cmds.pop_front() {
                        Some(e) => Msg::Cmd(e),
                        None => Msg::Shutdown,
                    };
                }
                if let Some(e) = g.cmds.pop_front() {
                    break Msg::Cmd(e);
                }
                let now = Instant::now();
                match due {
                    Some(t) if t <= now => break Msg::Tick,
                    Some(t) => {
                        g =
                            q.cv.wait_timeout(g, t - now)
                                .unwrap_or_else(|e| e.into_inner())
                                .0
                    }
                    None => {
                        g =
                            q.cv.wait_timeout(g, Duration::from_secs(1))
                                .unwrap_or_else(|e| e.into_inner())
                                .0
                    }
                }
            }
        };
        match msg {
            Msg::Shutdown => {
                d.shutdown(&cx);
                if link.connected {
                    let _ = d.dev().disconnect();
                }
                return;
            }
            Msg::Cmd(Envelope { cmd, reply }) => {
                match cmd {
                    Cmd::Connect => connect(&mut d, &cx, &mut link, reply),
                    Cmd::Disconnect => {
                        d.cancel(
                            DeviceError::Cancelled(tr!("Verbinding verbroken").to_string()),
                            &cx,
                        );
                        let r = d.dev().disconnect();
                        link.connected = false;
                        link.auto = false;
                        d.clear(&cx);
                        cx.slot(|s| {
                            s.conn = ConnState::Disconnected;
                            s.activity = Activity::Idle;
                            s.next_reconnect = None;
                            s.reconnect_attempts = 0;
                            s.failed_polls = 0;
                        });
                        cx.info(tr!("{dev}: verbinding verbroken", dev = cx.label()));
                        answer(reply, r.map(|_| None));
                    }
                    other => {
                        if link.connected {
                            d.handle(other, reply, &cx);
                            link.next_poll = Instant::now();
                        } else {
                            let e = DeviceError::NotConnected(tr!(
                                "{dev} is niet verbonden",
                                dev = cx.label()
                            ));
                            cx.fail(EventLevel::Warn, e.to_string());
                            answer(reply, Err(e));
                        }
                    }
                }
                cx.slot(|s| s.queued = s.queued.saturating_sub(1));
            }
            Msg::Tick => {
                let now = Instant::now();
                if link.connected && now >= link.next_poll {
                    match d.poll(&cx) {
                        Ok(()) => {
                            link.fails = 0;
                            let t = cx.now();
                            cx.slot(|s| {
                                s.last_poll = Some(t);
                                s.failed_polls = 0;
                            });
                        }
                        Err(e) => {
                            link.fails += 1;
                            let (fails, text) = (link.fails, e.to_string());
                            cx.slot(|s| {
                                s.failed_polls = fails;
                                s.last_error = Some(text);
                            });
                            if link.fails >= opts.fail_threshold {
                                lost(&mut d, &cx, &mut link, &opts, e);
                            }
                        }
                    }
                    link.next_poll = Instant::now() + d.poll_interval(&opts);
                } else if !link.connected && link.auto && now >= link.next_reconnect {
                    reconnect(&mut d, &cx, &mut link, &opts);
                }
            }
        }
    }
}

pub(super) fn open<D: Driver>(d: &mut D, cx: &Ctx) -> Result<DeviceInfo> {
    d.dev().connect()?;
    let info = d.dev().info()?;
    d.load(cx)?;
    d.poll(cx)?;
    Ok(info)
}

pub(super) fn connect<D: Driver>(d: &mut D, cx: &Ctx, link: &mut Link, reply: Option<Reply>) {
    if link.connected {
        answer(reply, Ok(None));
        return;
    }
    link.auto = false;
    cx.slot(|s| {
        s.conn = ConnState::Connecting;
        s.activity = Activity::Connecting;
        s.next_reconnect = None;
    });
    cx.info(tr!("{dev}: verbinden…", dev = cx.label()));
    match open(d, cx) {
        Ok(info) => {
            link.connected = true;
            link.fails = 0;
            link.next_poll = Instant::now() + d.poll_interval(&cx.sh.opts);
            let (name, t) = (info.name.clone(), cx.now());
            cx.slot(|s| {
                s.conn = ConnState::Connected;
                s.activity = Activity::Idle;
                s.info = Some(info);
                s.last_poll = Some(t);
                s.failed_polls = 0;
                s.reconnect_attempts = 0;
            });
            cx.info(tr!(
                "{dev} verbonden ({name})",
                dev = cx.label(),
                name = name
            ));
            answer(reply, Ok(None));
        }
        Err(e) => {
            let _ = d.dev().disconnect();
            let text = tr!("{dev}: verbinden mislukt: {err}", dev = cx.label(), err = e);
            let t2 = text.clone();
            cx.slot(|s| {
                s.conn = ConnState::Error(t2);
                s.activity = Activity::Idle;
            });
            cx.fail(EventLevel::Error, text);
            answer(reply, Err(e));
        }
    }
}

pub(super) fn lost<D: Driver>(
    d: &mut D,
    cx: &Ctx,
    link: &mut Link,
    opts: &HubOptions,
    e: DeviceError,
) {
    link.connected = false;
    link.auto = true;
    link.attempts = 0;
    link.backoff = opts.reconnect_min;
    link.next_reconnect = Instant::now() + link.backoff;
    let text = tr!(
        "{dev}: verbinding verloren: {err}",
        dev = cx.label(),
        err = e
    );
    d.cancel(DeviceError::Io(text.clone()), cx);
    let next = cx.now() + chrono::Duration::from_std(link.backoff).unwrap_or_default();
    let t2 = text.clone();
    cx.slot(|s| {
        s.conn = ConnState::Error(t2);
        s.activity = Activity::Idle;
        s.next_reconnect = Some(next);
        s.reconnect_attempts = 0;
    });
    cx.fail(EventLevel::Error, text);
}

pub(super) fn reconnect<D: Driver>(d: &mut D, cx: &Ctx, link: &mut Link, opts: &HubOptions) {
    link.attempts += 1;
    let _ = d.dev().disconnect();
    match open(d, cx) {
        Ok(info) => {
            link.connected = true;
            link.auto = false;
            link.fails = 0;
            link.next_poll = Instant::now() + d.poll_interval(opts);
            let t = cx.now();
            cx.slot(|s| {
                s.conn = ConnState::Connected;
                s.info = Some(info);
                s.last_poll = Some(t);
                s.failed_polls = 0;
                s.next_reconnect = None;
                s.reconnect_attempts = 0;
            });
            cx.info(tr!("{dev}: verbinding hersteld", dev = cx.label()));
        }
        Err(e) => {
            link.backoff = (link.backoff * 2).min(opts.reconnect_max);
            link.next_reconnect = Instant::now() + link.backoff;
            let next = cx.now() + chrono::Duration::from_std(link.backoff).unwrap_or_default();
            let n = link.attempts;
            cx.slot(|s| {
                s.next_reconnect = Some(next);
                s.reconnect_attempts = n;
            });
            cx.log(
                EventLevel::Warn,
                tr!(
                    "{dev}: opnieuw verbinden mislukt (poging {n}): {err}",
                    dev = cx.label(),
                    n = n,
                    err = e
                ),
            );
        }
    }
}

/// Een lopende opdracht die klaar is als de status dat zegt.
pub(super) struct Job<K> {
    pub(super) what: K,
    pub(super) reply: Option<Reply>,
    pub(super) started: Instant,
    pub(super) seen_moving: bool,
}

impl<K> Job<K> {
    pub(super) fn new(what: K, reply: Option<Reply>) -> Self {
        Self {
            what,
            reply,
            started: Instant::now(),
            seen_moving: false,
        }
    }
}

/// Na deze tijd mag "beweegt niet" als "klaar" gelden, ook als we de beweging nooit zagen.
pub(super) const SETTLE: Duration = Duration::from_millis(1500);
