//! Geleiden als dienst bovenop [`Phd2Client`]: de instellingen (`settings.json` →
//! `apparatuur.guiding`), handelingen die wachten tot PHD2 klaar is (met [`CancelToken`] en
//! time-out), en het herstel als de ster wegraakt.
//!
//! Bedoeld voor de interface én de sequencer: die roept `dither_and_wait` aan als
//! [`should_dither`] het zegt, en bij een meridiaanwissel `stop_and_wait` (of `pause`), daarna
//! `flip_calibration` en `start_guiding_and_wait`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

use super::client::{Phd2Client, Phd2Options};
use super::protocol::{port_for_instance, AppState, Phd2Event, Settle};
use crate::manager::CancelToken;
use crate::{DeviceError, Result};

/// Wat te doen als de geleidester wegraakt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecoverySettings {
    /// Herstel aan.
    #[serde(rename = "aan")]
    pub enabled: bool,
    /// Zo lang (s) wachten tot PHD2 de ster zelf terugvindt (wolkje, vliegtuig).
    #[serde(rename = "wachten_s")]
    pub wait_s: f64,
    /// Daarna zelf opnieuw beginnen: lus, ster kiezen, geleiden.
    #[serde(rename = "opnieuw_starten")]
    pub restart: bool,
    /// Zo vaak opnieuw beginnen voor we het opgeven.
    #[serde(rename = "pogingen")]
    pub max_attempts: u32,
}

impl Default for RecoverySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            wait_s: 30.0,
            restart: true,
            max_attempts: 3,
        }
    }
}

/// Instellingen van het geleiden, bewaard onder `apparatuur.guiding`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuidingSettings {
    pub host: String,
    /// TCP-poort; instantie n luistert op 4400 + n − 1.
    #[serde(rename = "poort")]
    pub port: u16,
    /// PHD2 starten als hij nog niet draait.
    #[serde(rename = "phd2_starten")]
    pub auto_start: bool,
    /// Eigen pad naar phd2(.exe); leeg = op de gewone plekken zoeken.
    #[serde(rename = "phd2_pad")]
    pub phd2_path: String,
    /// Profiel om te kiezen bij verbinden (naam); leeg = laten zoals het is.
    #[serde(rename = "profiel")]
    pub profile: String,
    /// Bij verbinden ook de apparatuur in PHD2 verbinden.
    #[serde(rename = "apparatuur_verbinden")]
    pub connect_equipment: bool,
    #[serde(rename = "settle_pixels")]
    pub settle_px: f64,
    #[serde(rename = "settle_tijd_s")]
    pub settle_time_s: f64,
    #[serde(rename = "settle_timeout_s")]
    pub settle_timeout_s: f64,
    /// Langste kalibratie bij `guide` (bovenop de settle-time-out).
    #[serde(rename = "kalibratie_timeout_s")]
    pub calibration_timeout_s: f64,
    #[serde(rename = "dither_pixels")]
    pub dither_px: f64,
    #[serde(rename = "dither_alleen_ra")]
    pub dither_ra_only: bool,
    /// Dither na elke n-de opname; 0 = nooit.
    #[serde(rename = "dither_elke")]
    pub dither_every: u32,
    #[serde(rename = "herstel")]
    pub recovery: RecoverySettings,
}

impl Default for GuidingSettings {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 4400,
            auto_start: false,
            phd2_path: String::new(),
            profile: String::new(),
            connect_equipment: true,
            settle_px: 1.5,
            settle_time_s: 10.0,
            settle_timeout_s: 60.0,
            calibration_timeout_s: 300.0,
            dither_px: 5.0,
            dither_ra_only: false,
            dither_every: 1,
            recovery: RecoverySettings::default(),
        }
    }
}

impl GuidingSettings {
    /// Lees uit `apparatuur.guiding` (ontbrekende velden: standaard).
    pub fn from_json(v: &serde_json::Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_default()
    }

    pub fn settle(&self) -> Settle {
        Settle {
            pixels: self.settle_px,
            time_s: self.settle_time_s,
            timeout_s: self.settle_timeout_s,
        }
    }

    /// Instantie bij de poort (4400 → 1).
    pub fn instance(&self) -> u32 {
        super::protocol::instance_for_port(self.port).unwrap_or(1)
    }

    pub fn set_instance(&mut self, n: u32) {
        self.port = port_for_instance(n);
    }

    pub fn options(&self) -> Phd2Options {
        Phd2Options {
            host: if self.host.trim().is_empty() {
                "localhost".into()
            } else {
                self.host.trim().to_string()
            },
            port: self.port,
            ..Default::default()
        }
    }
}

/// Moet er na deze opname geditherd worden? `frames_done` telt de opnames sinds het begin
/// (of sinds de laatste keer dat het geleiden opnieuw gestart is). Dithers na opname n, 2n, …
pub fn should_dither(frames_done: u64, every: u32) -> bool {
    every > 0 && frames_done > 0 && frames_done.is_multiple_of(every as u64)
}

/// Uitkomst van tot rust komen.
#[derive(Debug, Clone, PartialEq)]
pub struct SettleResult {
    pub total_frames: u64,
    pub dropped_frames: u64,
    pub elapsed: Duration,
}

/// Wat het herstel deed.
#[derive(Debug, Clone, PartialEq)]
pub enum RecoveryOutcome {
    /// PHD2 vond de ster zelf terug.
    Recovered,
    /// Opnieuw gestart; na zoveel pogingen gelukt.
    Restarted { attempts: u32 },
}

/// Fase van het herstel (voor de interface).
#[derive(Debug, Clone, PartialEq)]
pub enum RecoveryPhase {
    /// Wachten tot PHD2 de ster zelf terugvindt (tot dit moment).
    Waiting {
        since: Instant,
        until: Instant,
    },
    /// Opnieuw beginnen, poging n van max.
    Restarting {
        attempt: u32,
        max: u32,
    },
    Done(RecoveryOutcome),
    Failed(String),
}

/// Welke handeling loopt (voor de interface).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuiderOp {
    Starting,
    Dithering,
    Stopping,
    Recovering,
    Looping,
    FindingStar,
}

struct GState {
    settings: GuidingSettings,
    op: Option<GuiderOp>,
    recovery: Option<RecoveryPhase>,
    /// Het herstel heeft het voor deze keer opgegeven (tot het geleiden weer loopt).
    gave_up: bool,
}

/// Geleiden met PHD2: handelingen, herstel en (optioneel) een bewaker die bij een verloren
/// ster zelf herstelt.
pub struct Guider {
    client: Arc<Phd2Client>,
    st: Mutex<GState>,
    /// De gebruiker of sequencer wil dat er geleid wordt (alleen dan herstellen we).
    intent: AtomicBool,
    /// Afbreken van het herstel van de bewaker.
    recovery_cancel: CancelToken,
    stop: Arc<AtomicBool>,
    monitor: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ruimte bovenop de time-out van PHD2 voor het laatste bericht.
const MARGIN: Duration = Duration::from_secs(15);

impl Guider {
    pub fn new(client: Arc<Phd2Client>, settings: GuidingSettings) -> Arc<Guider> {
        Arc::new(Guider {
            client,
            st: Mutex::new(GState {
                settings,
                op: None,
                recovery: None,
                gave_up: false,
            }),
            intent: AtomicBool::new(false),
            recovery_cancel: CancelToken::new(),
            stop: Arc::new(AtomicBool::new(false)),
            monitor: Mutex::new(None),
        })
    }

    /// Verbind met de PHD2 uit deze instellingen.
    pub fn connect(settings: GuidingSettings) -> Arc<Guider> {
        let c = Arc::new(Phd2Client::connect(settings.options()));
        Guider::new(c, settings)
    }

    pub fn client(&self) -> &Arc<Phd2Client> {
        &self.client
    }

    pub fn settings(&self) -> GuidingSettings {
        lock(&self.st).settings.clone()
    }

    pub fn set_settings(&self, s: GuidingSettings) {
        lock(&self.st).settings = s;
    }

    pub fn op(&self) -> Option<GuiderOp> {
        lock(&self.st).op
    }

    pub fn recovery(&self) -> Option<RecoveryPhase> {
        lock(&self.st).recovery.clone()
    }

    /// Wil de gebruiker of sequencer nu geleiden (dan herstelt de bewaker).
    pub fn intent(&self) -> bool {
        self.intent.load(Ordering::SeqCst)
    }

    fn begin(&self, op: GuiderOp) -> Result<OpGuard<'_>> {
        let mut g = lock(&self.st);
        if let Some(o) = g.op {
            if o != GuiderOp::Recovering || op != GuiderOp::Stopping {
                return Err(DeviceError::Invalid(
                    tr!("PHD2 is nog bezig met iets anders").to_string(),
                ));
            }
        }
        g.op = Some(op);
        Ok(OpGuard { g: self, op })
    }

    // ── handelingen ──

    /// Begin met geleiden (PHD2 kiest zo nodig een ster en kalibreert) en wacht tot het
    /// geleiden tot rust gekomen is. Afbreken stopt de opnames van PHD2.
    pub fn start_guiding_and_wait(
        &self,
        settle: Settle,
        recalibrate: bool,
        cancel: &CancelToken,
    ) -> Result<SettleResult> {
        let _op = self.begin(GuiderOp::Starting)?;
        self.intent.store(true, Ordering::SeqCst);
        lock(&self.st).gave_up = false;
        let cal = Duration::from_secs_f64(lock(&self.st).settings.calibration_timeout_s.max(0.0));
        let timeout = Duration::from_secs_f64(settle.timeout_s.max(1.0)) + cal + MARGIN;
        let r = self.guide_and_wait(settle, recalibrate, timeout, cancel);
        if r.is_err() {
            if cancel.is_cancelled() {
                let _ = self.client.stop_capture();
            }
            if !self.client.state().is_guiding() {
                self.intent.store(false, Ordering::SeqCst);
            }
        }
        r
    }

    fn guide_and_wait(
        &self,
        settle: Settle,
        recalibrate: bool,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<SettleResult> {
        let t0 = Instant::now();
        let seq = self.client.last_seq();
        self.client.guide(&settle, recalibrate, None)?;
        self.wait_settle(seq, timeout, cancel, t0)
    }

    /// Dither en wacht tot het geleiden weer tot rust is. Afbreken laat PHD2 gewoon verder
    /// geleiden (de lock-positie blijft verschoven).
    pub fn dither_and_wait(
        &self,
        amount_px: f64,
        ra_only: bool,
        settle: Settle,
        cancel: &CancelToken,
    ) -> Result<SettleResult> {
        let _op = self.begin(GuiderOp::Dithering)?;
        if !self.client.state().is_guiding() {
            return Err(DeviceError::Invalid(
                tr!("Ditheren kan alleen tijdens het geleiden").to_string(),
            ));
        }
        let t0 = Instant::now();
        let seq = self.client.last_seq();
        self.client.dither(amount_px, ra_only, &settle)?;
        let timeout = Duration::from_secs_f64(settle.timeout_s.max(1.0)) + MARGIN;
        self.wait_settle(seq, timeout, cancel, t0)
    }

    /// Dither met de instellingen (hoeveelheid, alleen RA, settle).
    pub fn dither_with_settings(&self, cancel: &CancelToken) -> Result<SettleResult> {
        let s = self.settings();
        self.dither_and_wait(s.dither_px, s.dither_ra_only, s.settle(), cancel)
    }

    /// Start geleiden met de instellingen.
    pub fn start_with_settings(&self, cancel: &CancelToken) -> Result<SettleResult> {
        let s = self.settings();
        self.start_guiding_and_wait(s.settle(), false, cancel)
    }

    fn wait_settle(
        &self,
        seq: u64,
        timeout: Duration,
        cancel: &CancelToken,
        t0: Instant,
    ) -> Result<SettleResult> {
        let done = self.client.wait_event(seq, timeout, cancel, |e| match e {
            Phd2Event::SettleDone(d) => Some(d.clone()),
            _ => None,
        })?;
        if done.status == 0 {
            Ok(SettleResult {
                total_frames: done.total_frames,
                dropped_frames: done.dropped_frames,
                elapsed: t0.elapsed(),
            })
        } else {
            Err(DeviceError::Driver {
                code: done.status as i32,
                message: tr!(
                    "PHD2 kwam niet tot rust: {e}",
                    e = done.error.unwrap_or_else(|| "?".into())
                ),
            })
        }
    }

    /// Stop opnames en geleiden en wacht tot PHD2 stilstaat. Ook als er een herstel loopt
    /// (dat wordt afgebroken).
    pub fn stop_and_wait(&self, timeout: Duration, cancel: &CancelToken) -> Result<()> {
        self.intent.store(false, Ordering::SeqCst);
        self.recovery_cancel.cancel();
        let _op = self.begin(GuiderOp::Stopping);
        self.client.stop_capture()?;
        self.wait_stopped(timeout, cancel)
    }

    fn wait_stopped(&self, timeout: Duration, cancel: &CancelToken) -> Result<()> {
        let end = Instant::now() + timeout;
        loop {
            // met een gekozen ster meldt PHD2 daarna "Selected"
            if matches!(
                self.client.get_app_state()?,
                AppState::Stopped | AppState::Selected
            ) {
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err(DeviceError::Cancelled(tr!("Afgebroken").to_string()));
            }
            if Instant::now() >= end {
                return Err(DeviceError::Timeout(
                    tr!("PHD2 stopte niet op tijd").to_string(),
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Alleen het verzoek tot stoppen, zonder wachten (voor de noodstop). Zet ook het herstel
    /// uit.
    pub fn stop_now(&self) -> Result<()> {
        self.intent.store(false, Ordering::SeqCst);
        self.recovery_cancel.cancel();
        self.client.stop_capture()
    }

    /// Geleiden pauzeren (`full`: ook de opnames van PHD2). Het herstel slaapt zolang.
    pub fn pause(&self, full: bool) -> Result<()> {
        self.client.set_paused(true, full)
    }

    /// Hervatten na [`Guider::pause`].
    pub fn resume(&self) -> Result<()> {
        self.client.set_paused(false, false)
    }

    /// Kalibratie omdraaien na een meridiaanwissel (zonder opnieuw te kalibreren).
    pub fn flip_calibration(&self) -> Result<()> {
        self.client.flip_calibration()
    }

    /// Lus starten.
    pub fn loop_exposures(&self) -> Result<()> {
        let _op = self.begin(GuiderOp::Looping)?;
        self.client.loop_exposures()
    }

    /// Ster automatisch kiezen; start zo nodig eerst de lus en wacht op een opname.
    pub fn find_star(&self, cancel: &CancelToken) -> Result<(f64, f64)> {
        let _op = self.begin(GuiderOp::FindingStar)?;
        self.loop_then_find(cancel)
    }

    fn loop_then_find(&self, cancel: &CancelToken) -> Result<(f64, f64)> {
        if !self.client.state().is_capturing() {
            let seq = self.client.last_seq();
            self.client.loop_exposures()?;
            let frame = self.frame_wait();
            self.client.wait_event(seq, frame, cancel, |e| {
                matches!(e, Phd2Event::LoopingExposures { .. }).then_some(())
            })?;
        }
        self.client.find_star(None)
    }

    /// Tijd voor een paar opnames van de geleidecamera.
    fn frame_wait(&self) -> Duration {
        let ms = self.client.status().exposure_ms.unwrap_or(2000).max(100) as u64;
        Duration::from_millis(ms * 4) + Duration::from_secs(10)
    }

    // ── herstel ──

    /// Herstel na een verloren ster: eerst wachten tot PHD2 hem zelf terugvindt, daarna (als
    /// dat aan staat) opnieuw beginnen met lus, ster kiezen en geleiden, hoogstens zo vaak als
    /// ingesteld. Is de bewaker al aan het herstellen, dan wacht dit op zijn uitkomst.
    pub fn recover(&self, cancel: &CancelToken) -> Result<RecoveryOutcome> {
        let mut joined = false;
        let _op = loop {
            {
                let mut g = lock(&self.st);
                match g.op {
                    None if joined => {
                        return match g.recovery.clone() {
                            Some(RecoveryPhase::Failed(e)) => Err(DeviceError::Timeout(e)),
                            Some(RecoveryPhase::Done(o)) => Ok(o),
                            _ => Ok(RecoveryOutcome::Recovered),
                        };
                    }
                    None => {
                        g.op = Some(GuiderOp::Recovering);
                        break OpGuard {
                            g: self,
                            op: GuiderOp::Recovering,
                        };
                    }
                    Some(GuiderOp::Recovering) => joined = true,
                    Some(_) => {
                        return Err(DeviceError::Invalid(
                            tr!("PHD2 is nog bezig met iets anders").to_string(),
                        ))
                    }
                }
            }
            if cancel.is_cancelled() {
                return Err(DeviceError::Cancelled(tr!("Afgebroken").to_string()));
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let r = self.recover_inner(cancel);
        let mut g = lock(&self.st);
        g.recovery = Some(match &r {
            Ok(o) => RecoveryPhase::Done(o.clone()),
            Err(e) => RecoveryPhase::Failed(e.to_string()),
        });
        if r.is_err() {
            g.gave_up = true;
        }
        r
    }

    fn recover_inner(&self, cancel: &CancelToken) -> Result<RecoveryOutcome> {
        let rs = self.settings().recovery;
        let wait = Duration::from_secs_f64(rs.wait_s.max(0.0));
        let now = Instant::now();
        lock(&self.st).recovery = Some(RecoveryPhase::Waiting {
            since: now,
            until: now + wait,
        });
        // wacht op een geleidestap (de ster is terug)
        let back = self.client.wait_status(wait, cancel, |s| {
            s.state == AppState::Guiding && s.lost_frames == 0
        });
        match back {
            Ok(()) => return Ok(RecoveryOutcome::Recovered),
            Err(DeviceError::Timeout(_)) => {}
            Err(e) => return Err(e),
        }
        if !rs.restart {
            return Err(DeviceError::Timeout(tr!(
                "Geleidester na {s} s niet teruggevonden",
                s = format!("{:.0}", rs.wait_s)
            )));
        }
        let settle = self.settings().settle();
        let cal = Duration::from_secs_f64(self.settings().calibration_timeout_s.max(0.0));
        let mut last = DeviceError::Timeout(tr!("Geleidester niet teruggevonden").to_string());
        for attempt in 1..=rs.max_attempts.max(1) {
            if cancel.is_cancelled() {
                return Err(DeviceError::Cancelled(tr!("Afgebroken").to_string()));
            }
            lock(&self.st).recovery = Some(RecoveryPhase::Restarting {
                attempt,
                max: rs.max_attempts.max(1),
            });
            let r = (|| {
                self.client.stop_capture()?;
                self.wait_stopped(Duration::from_secs(30), cancel)?;
                self.loop_then_find(cancel)?;
                let timeout = Duration::from_secs_f64(settle.timeout_s.max(1.0)) + cal + MARGIN;
                self.guide_and_wait(settle, false, timeout, cancel)
            })();
            match r {
                Ok(_) => return Ok(RecoveryOutcome::Restarted { attempts: attempt }),
                Err(e @ DeviceError::Cancelled(_)) => return Err(e),
                Err(e) => last = e,
            }
            // even wachten voor de volgende poging (wolk trekt misschien weg)
            let pause = wait.min(Duration::from_secs(30));
            let end = Instant::now() + pause;
            while Instant::now() < end && !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Err(DeviceError::Timeout(tr!(
            "Geleiden niet hersteld na {n} pogingen: {e}",
            n = rs.max_attempts.max(1),
            e = last
        )))
    }

    /// Voor de sequencer vóór elke opname: loopt het geleiden? Zo niet en is de ster weg,
    /// herstel (als dat aan staat). Fout als er niet geleid wordt.
    pub fn ensure_guiding(&self, cancel: &CancelToken) -> Result<()> {
        match self.client.state() {
            AppState::Guiding => Ok(()),
            AppState::LostLock if self.settings().recovery.enabled => {
                self.recover(cancel).map(|_| ())
            }
            other => Err(DeviceError::Invalid(tr!(
                "PHD2 leidt niet (toestand {s})",
                s = other.wire_name()
            ))),
        }
    }

    /// Bewaker stoppen en een lopend herstel afbreken (bij loskoppelen). PHD2 zelf blijft
    /// doen wat hij deed.
    pub fn close(&self) {
        self.intent.store(false, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        self.recovery_cancel.cancel();
    }

    /// Start de bewaker: herstelt vanzelf als de ster wegraakt terwijl er geleid moet worden.
    /// Kijkt elke `interval`.
    pub fn start_monitor(self: &Arc<Self>, interval: Duration) {
        let mut m = lock(&self.monitor);
        if m.is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        let stop = self.stop.clone();
        *m = Some(
            std::thread::Builder::new()
                .name("phd2-bewaker".into())
                .spawn(move || {
                    while !stop.load(Ordering::SeqCst) {
                        std::thread::sleep(interval);
                        let Some(g) = weak.upgrade() else { return };
                        g.monitor_tick();
                    }
                })
                .expect("thread"),
        );
    }

    fn monitor_tick(&self) {
        let st = self.client.state();
        if st == AppState::Guiding {
            let mut g = lock(&self.st);
            g.gave_up = false;
            if matches!(g.recovery, Some(RecoveryPhase::Failed(_))) {
                g.recovery = None;
            }
            return;
        }
        let rs = self.settings().recovery;
        let busy = lock(&self.st).op.is_some();
        let gave_up = lock(&self.st).gave_up;
        if st == AppState::LostLock && self.intent() && rs.enabled && !busy && !gave_up {
            self.recovery_cancel.reset();
            let _ = self.recover(&self.recovery_cancel.clone());
        }
    }
}

impl Drop for Guider {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.recovery_cancel.cancel();
        if let Some(t) = lock(&self.monitor).take() {
            // de bewaker houdt alleen een zwakke verwijzing; hij kan zelf de laatste zijn
            if t.thread().id() != std::thread::current().id() {
                let _ = t.join();
            }
        }
    }
}

struct OpGuard<'a> {
    g: &'a Guider,
    op: GuiderOp,
}

impl Drop for OpGuard<'_> {
    fn drop(&mut self) {
        let mut st = lock(&self.g.st);
        if st.op == Some(self.op) {
            st.op = None;
        }
    }
}
