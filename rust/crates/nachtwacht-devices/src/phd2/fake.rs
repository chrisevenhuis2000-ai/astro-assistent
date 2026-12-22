//! Een nagebootste PHD2-server: dezelfde TCP-regels (JSON-RPC 2.0 plus gebeurtenissen) met
//! een eenvoudige simulatie. Kalibreren duurt een paar opnames, geleidestappen hebben ruis,
//! na een dither komt de ster in een paar opnames terug, en een verloren ster, meldingen en
//! een weggevallen verbinding zijn op te roepen. Voor tests en de demostand van de app
//! (`NACHTWACHT_PHD2_DEMO`).
//!
//! De klok loopt `time_scale` keer zo snel als de echte tijd (0 = alleen met
//! [`FakePhd2::run_frames`]). Elke opname duurt `exposure_ms` gesimuleerde tijd.

use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{json, Value};

use super::protocol::{
    base64_encode, response_line, AlertKind, AppState, CalibratingEvent, EventMsg, GuideStepEvent,
    Phd2Event, RpcError, Settle, SettleDoneEvent, StarLostEvent, INVALID_PARAMS, METHOD_NOT_FOUND,
};

struct SettleJob {
    s: Settle,
    start_t: f64,
    in_range_since: Option<f64>,
    frames: u64,
    dropped: u64,
    /// Na `guide`: de settle begint pas als er geleid wordt (na het kalibreren).
    waiting_for_guiding: bool,
}

/// De toestand van de nagebootste PHD2. Openbare velden zijn voor tests en de demo.
pub struct FakeState {
    /// Snelheid van de klok (0 = stil, alleen [`FakePhd2::run_frames`]).
    pub time_scale: f64,
    /// Gesimuleerde seconden sinds de start.
    pub sim_t: f64,
    /// Tijdstempel (s sinds 1970) bij sim_t = 0.
    pub epoch0: f64,
    pub host: String,
    pub instance: u32,
    pub version: String,
    pub subver: String,
    pub app: AppState,
    pub equipment_connected: bool,
    pub calibrated: bool,
    pub profiles: Vec<(i64, String)>,
    pub profile_id: i64,
    pub exposure_ms: u32,
    pub pixel_scale: Option<f64>,
    /// Opnames die een kalibratie duurt.
    pub calibration_frames: u32,
    /// Ruis per as (pixels, standaardafwijking).
    pub noise_px: f64,
    /// Deel van de afwijking dat na een correctie overblijft (0..1).
    pub decay: f64,
    /// De volgende zoveel geleide-opnames is de ster weg.
    pub lose_star_frames: u32,
    /// `find_star` vindt iets.
    pub find_star_ok: bool,
    /// Kalibreren mislukt (CalibrationFailed).
    pub fail_calibration: bool,
    /// Op deze methoden komt geen antwoord (voor time-outs).
    pub silent_methods: Vec<String>,
    /// Alle ontvangen methoden, in volgorde.
    pub calls: Vec<String>,
    pub shutdown_requested: bool,
    /// Verschuiving van de lock-positie door alle dithers sinds de ster gekozen is (pixels in
    /// RA en Dec). De simulator schuift het beeld van de hoofdcamera evenveel.
    pub dithered: (f64, f64),
    offset: (f64, f64),
    settle: Option<SettleJob>,
    calib_step: u32,
    frame: u64,
    guide_frame: u64,
    guide_t0: f64,
    paused_full: bool,
    star: Option<(f64, f64)>,
    lock: Option<(f64, f64)>,
    rng: u64,
    outbox: Vec<(f64, Phd2Event)>,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            time_scale: 1.0,
            sim_t: 0.0,
            epoch0: chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            host: "NEPPC".into(),
            instance: 1,
            version: "2.6.13".into(),
            subver: "".into(),
            app: AppState::Stopped,
            equipment_connected: true,
            calibrated: false,
            profiles: vec![(1, "Simulator".into()), (2, "CEM25P 731mm".into())],
            profile_id: 2,
            exposure_ms: 2000,
            pixel_scale: Some(3.87),
            calibration_frames: 8,
            noise_px: 0.22,
            decay: 0.45,
            lose_star_frames: 0,
            find_star_ok: true,
            fail_calibration: false,
            silent_methods: Vec::new(),
            calls: Vec::new(),
            shutdown_requested: false,
            dithered: (0.0, 0.0),
            offset: (0.0, 0.0),
            settle: None,
            calib_step: 0,
            frame: 0,
            guide_frame: 0,
            guide_t0: 0.0,
            paused_full: false,
            star: None,
            lock: None,
            rng: 0x9E37_79B9_7F4A_7C15,
            outbox: Vec::new(),
        }
    }
}

impl FakeState {
    fn now(&self) -> f64 {
        self.epoch0 + self.sim_t
    }

    fn emit(&mut self, ev: Phd2Event) {
        let t = self.now();
        self.outbox.push((t, ev));
    }

    fn rand(&mut self) -> f64 {
        // xorshift64*
        let mut x = self.rng;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.rng = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn gauss(&mut self) -> f64 {
        let u = self.rand().max(1e-12);
        let v = self.rand();
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }

    fn mount(&self) -> String {
        "On Camera".into()
    }

    fn select_star(&mut self) {
        let p = (412.3 + self.rand() * 20.0, 297.8 + self.rand() * 20.0);
        self.star = Some(p);
        self.lock = Some(p);
        self.dithered = (0.0, 0.0);
        self.emit(Phd2Event::StarSelected { x: p.0, y: p.1 });
        self.emit(Phd2Event::LockPositionSet { x: p.0, y: p.1 });
    }

    fn start_guiding(&mut self) {
        self.app = AppState::Guiding;
        self.guide_frame = 0;
        self.guide_t0 = self.sim_t;
        self.emit(Phd2Event::StartGuiding);
        if let Some(j) = &mut self.settle {
            j.waiting_for_guiding = false;
            j.start_t = self.sim_t;
        }
    }

    fn settle_done(&mut self, error: Option<String>) {
        if let Some(j) = self.settle.take() {
            self.emit(Phd2Event::SettleDone(SettleDoneEvent {
                status: error.is_some() as i64,
                error,
                total_frames: j.frames,
                dropped_frames: j.dropped,
            }));
        }
    }

    /// Eén opname van de geleidecamera.
    fn step(&mut self) {
        self.sim_t += self.exposure_ms as f64 / 1000.0;
        match self.app {
            AppState::Looping => {
                self.frame += 1;
                let f = self.frame;
                self.emit(Phd2Event::LoopingExposures { frame: f });
            }
            AppState::Calibrating => {
                self.frame += 1;
                self.calib_step += 1;
                let n = self.calibration_frames.max(4);
                let q = self.calib_step * 4 / n;
                let dir = ["West", "East", "North", "South"][q.min(3) as usize];
                let dist = (self.calib_step % (n / 4).max(1)) as f64 * 6.5;
                let ev = CalibratingEvent {
                    mount: self.mount(),
                    dir: dir.into(),
                    dist,
                    dx: dist * 0.8,
                    dy: dist * 0.6,
                    step: self.calib_step as u64,
                    state: Some(format!("{dir} step {}", self.calib_step)),
                };
                self.emit(Phd2Event::Calibrating(ev));
                if self.calib_step >= n {
                    if self.fail_calibration {
                        self.emit(Phd2Event::CalibrationFailed {
                            reason: "Calibration failed: star did not move enough".into(),
                        });
                        self.app = AppState::Looping;
                        self.settle_done(Some("Calibration failed".into()));
                        return;
                    }
                    self.calibrated = true;
                    let m = self.mount();
                    self.emit(Phd2Event::CalibrationComplete { mount: m });
                    self.start_guiding();
                }
            }
            AppState::Guiding | AppState::LostLock => self.guide_step(),
            AppState::Paused if !self.paused_full => self.frame += 1,
            _ => {}
        }
    }

    fn guide_step(&mut self) {
        self.frame += 1;
        self.guide_frame += 1;
        let time = self.sim_t - self.guide_t0;
        if self.lose_star_frames > 0 {
            self.lose_star_frames -= 1;
            self.app = AppState::LostLock;
            let ev = StarLostEvent {
                frame: self.guide_frame,
                time,
                star_mass: 0.0,
                snr: 0.0,
                avg_dist: self.offset.0.hypot(self.offset.1),
                error_code: 2,
                status: "No star found".into(),
            };
            self.emit(Phd2Event::StarLost(ev));
            if let Some(j) = &mut self.settle {
                if !j.waiting_for_guiding {
                    j.frames += 1;
                    j.dropped += 1;
                }
            }
            self.check_settle(false);
            return;
        }
        self.app = AppState::Guiding;
        let (gr, gd) = (self.gauss(), self.gauss());
        self.offset.0 = self.offset.0 * self.decay + gr * self.noise_px;
        self.offset.1 = self.offset.1 * self.decay + gd * self.noise_px * 0.8;
        let (ra, dec) = self.offset;
        let pulse = |d: f64| (d.abs() * 160.0).round();
        let snr = 28.0 + self.gauss() * 1.5;
        let ev = GuideStepEvent {
            frame: self.guide_frame,
            time,
            mount: self.mount(),
            dx: ra * 0.94 - dec * 0.34,
            dy: ra * 0.34 + dec * 0.94,
            ra_raw: ra,
            dec_raw: dec,
            ra_guide: ra * 0.7,
            dec_guide: dec * 0.7,
            ra_duration_ms: pulse(ra),
            ra_direction: (pulse(ra) > 0.0).then(|| if ra > 0.0 { "West" } else { "East" }.into()),
            dec_duration_ms: pulse(dec),
            dec_direction: (pulse(dec) > 0.0)
                .then(|| if dec > 0.0 { "North" } else { "South" }.into()),
            star_mass: 41_000.0 + self.gauss() * 900.0,
            snr,
            hfd: 2.4 + self.gauss() * 0.05,
            avg_dist: ra.hypot(dec),
            ra_limited: false,
            dec_limited: false,
            error_code: None,
        };
        self.emit(Phd2Event::GuideStep(ev));
        if let Some(j) = &mut self.settle {
            if !j.waiting_for_guiding {
                j.frames += 1;
            }
        }
        self.check_settle(true);
    }

    fn check_settle(&mut self, locked: bool) {
        let t = self.sim_t;
        let dist = self.offset.0.hypot(self.offset.1);
        let Some(j) = &mut self.settle else { return };
        if j.waiting_for_guiding {
            return;
        }
        if locked && dist <= j.s.pixels {
            j.in_range_since.get_or_insert(t);
        } else {
            j.in_range_since = None;
        }
        let in_range = j.in_range_since.map_or(0.0, |s| t - s);
        let ev = Phd2Event::Settling {
            distance: (dist * 100.0).round() / 100.0,
            time: in_range,
            settle_time: j.s.time_s,
            star_locked: locked,
        };
        let done = j.in_range_since.is_some() && in_range >= j.s.time_s;
        let timed_out = t - j.start_t >= j.s.timeout_s;
        self.emit(ev);
        if done {
            self.settle_done(None);
        } else if timed_out {
            self.settle_done(Some("timed-out waiting for guider to settle".into()));
        }
    }

    fn initial(&self) -> Vec<Phd2Event> {
        let mut v = vec![Phd2Event::Version {
            phd_version: self.version.clone(),
            phd_subver: self.subver.clone(),
            msg_version: 1,
            overlap_support: true,
        }];
        if let Some((x, y)) = self.lock {
            v.push(Phd2Event::LockPositionSet { x, y });
        }
        if let Some((x, y)) = self.star {
            v.push(Phd2Event::StarSelected { x, y });
        }
        if self.calibrated {
            v.push(Phd2Event::CalibrationComplete {
                mount: self.mount(),
            });
        }
        match self.app {
            AppState::Guiding | AppState::LostLock => v.push(Phd2Event::StartGuiding),
            AppState::Calibrating => v.push(Phd2Event::StartCalibration {
                mount: self.mount(),
            }),
            AppState::Paused => v.push(Phd2Event::Paused),
            _ => {}
        }
        v.push(Phd2Event::AppState(self.app));
        v
    }

    fn err(code: i64, msg: &str) -> Result<Value, RpcError> {
        Err(RpcError {
            code,
            message: msg.into(),
        })
    }

    fn param<'a>(params: &'a Value, name: &str, index: usize) -> Option<&'a Value> {
        match params {
            Value::Object(m) => m.get(name),
            Value::Array(a) => a.get(index),
            _ => None,
        }
    }

    fn stop_all(&mut self) {
        if self.app.is_guiding() || self.app == AppState::Calibrating {
            self.emit(Phd2Event::GuidingStopped);
        }
        if self.app != AppState::Stopped && self.app != AppState::Selected {
            self.emit(Phd2Event::LoopingExposuresStopped);
        }
        if self.settle.is_some() {
            self.settle_done(Some("guiding stopped".into()));
        }
        self.app = if self.star.is_some() {
            AppState::Selected
        } else {
            AppState::Stopped
        };
        self.paused_full = false;
    }

    /// Een aanroep afhandelen.
    fn handle(&mut self, method: &str, p: &Value) -> Result<Value, RpcError> {
        let ok = Ok(json!(0));
        match method {
            "get_app_state" => Ok(json!(self.app.wire_name())),
            "get_connected" => Ok(json!(self.equipment_connected)),
            "set_connected" => {
                let Some(on) = Self::param(p, "connected", 0).and_then(Value::as_bool) else {
                    return Self::err(INVALID_PARAMS, "expected connected boolean param");
                };
                if !on {
                    self.stop_all();
                }
                self.equipment_connected = on;
                self.emit(Phd2Event::ConfigurationChange);
                ok
            }
            "get_profiles" => Ok(Value::Array(
                self.profiles
                    .iter()
                    .map(|(id, n)| {
                        let mut o = json!({"id": id, "name": n});
                        if *id == self.profile_id {
                            o["selected"] = json!(true);
                        }
                        o
                    })
                    .collect(),
            )),
            "get_profile" => {
                let name = self
                    .profiles
                    .iter()
                    .find(|p| p.0 == self.profile_id)
                    .map(|p| p.1.clone())
                    .unwrap_or_default();
                Ok(json!({"id": self.profile_id, "name": name}))
            }
            "set_profile" => {
                let Some(id) = Self::param(p, "id", 0).and_then(Value::as_i64) else {
                    return Self::err(INVALID_PARAMS, "expected profile id param");
                };
                if self.equipment_connected {
                    return Self::err(1, "cannot change profile when equipment is connected");
                }
                if !self.profiles.iter().any(|x| x.0 == id) {
                    return Self::err(1, "invalid profile id");
                }
                self.profile_id = id;
                self.calibrated = false;
                ok
            }
            "get_pixel_scale" => Ok(self.pixel_scale.map_or(Value::Null, |s| json!(s))),
            "get_exposure" => Ok(json!(self.exposure_ms)),
            "set_exposure" => match Self::param(p, "exposure", 0).and_then(Value::as_u64) {
                Some(ms) if self.exposure_durations().contains(&(ms as u32)) => {
                    self.exposure_ms = ms as u32;
                    ok
                }
                _ => Self::err(1, "could not set exposure duration"),
            },
            "get_exposure_durations" => Ok(json!(self.exposure_durations())),
            "loop" => {
                if !self.equipment_connected {
                    return Self::err(1, "could not start looping");
                }
                if self.app.is_guiding() {
                    self.emit(Phd2Event::GuidingStopped);
                }
                self.app = AppState::Looping;
                self.paused_full = false;
                ok
            }
            "stop_capture" => {
                self.stop_all();
                ok
            }
            "find_star" => {
                if !self.app.is_capturing() || !self.find_star_ok {
                    return Self::err(1, "could not find star");
                }
                self.select_star();
                let (x, y) = self.lock.unwrap_or_default();
                Ok(json!([x, y]))
            }
            "guide" => {
                let Some(s) = Self::param(p, "settle", 0).and_then(Settle::from_json) else {
                    return Self::err(INVALID_PARAMS, "expected settle object param");
                };
                let recal = Self::param(p, "recalibrate", 1)
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if !self.equipment_connected {
                    return Self::err(1, "all equipment must be connected first");
                }
                if self.settle.is_some() {
                    return Self::err(1, "cannot guide while settling");
                }
                if self.app == AppState::Calibrating {
                    return Self::err(1, "cannot guide while calibrating");
                }
                if !self.app.is_guiding() && !self.find_star_ok {
                    return Self::err(1, "could not find star");
                }
                self.settle = Some(SettleJob {
                    s: Settle {
                        time_s: s.time_s.floor(),
                        timeout_s: s.timeout_s.floor(),
                        ..s
                    },
                    start_t: self.sim_t,
                    in_range_since: None,
                    frames: 0,
                    dropped: 0,
                    waiting_for_guiding: !self.app.is_guiding(),
                });
                self.emit(Phd2Event::SettleBegin);
                if self.app.is_guiding() {
                    return ok;
                }
                if self.star.is_none() {
                    self.select_star();
                }
                if recal {
                    self.calibrated = false;
                }
                if self.calibrated {
                    self.start_guiding();
                } else {
                    self.app = AppState::Calibrating;
                    self.calib_step = 0;
                    let m = self.mount();
                    self.emit(Phd2Event::StartCalibration { mount: m });
                }
                ok
            }
            "dither" => {
                let Some(amount) = Self::param(p, "amount", 0).and_then(Value::as_f64) else {
                    return Self::err(INVALID_PARAMS, "expected dither amount param");
                };
                let ra_only = Self::param(p, "raOnly", 1)
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let Some(s) = Self::param(p, "settle", 2).and_then(Settle::from_json) else {
                    return Self::err(INVALID_PARAMS, "expected settle object param");
                };
                if !self.app.is_guiding() {
                    return Self::err(1, "cannot dither if not guiding");
                }
                if self.settle.is_some() {
                    return Self::err(1, "cannot dither while settling");
                }
                let a = amount.abs();
                let dx = (self.rand() * 2.0 - 1.0) * a;
                let dy = if ra_only {
                    0.0
                } else {
                    (self.rand() * 2.0 - 1.0) * a
                };
                // minstens de helft, zodat een dither altijd zichtbaar is
                let dx = if dx.abs() < a / 2.0 {
                    a / 2.0 * dx.signum()
                } else {
                    dx
                };
                self.offset.0 += dx;
                self.offset.1 += dy;
                self.dithered.0 += dx;
                self.dithered.1 += dy;
                if let Some(l) = &mut self.lock {
                    l.0 += dx;
                    l.1 += dy;
                }
                self.emit(Phd2Event::GuidingDithered { dx, dy });
                if let Some((x, y)) = self.lock {
                    self.emit(Phd2Event::LockPositionSet { x, y });
                }
                self.settle = Some(SettleJob {
                    s: Settle {
                        time_s: s.time_s.floor(),
                        timeout_s: s.timeout_s.floor(),
                        ..s
                    },
                    start_t: self.sim_t,
                    in_range_since: None,
                    frames: 0,
                    dropped: 0,
                    waiting_for_guiding: false,
                });
                self.emit(Phd2Event::SettleBegin);
                ok
            }
            "set_paused" => {
                let Some(on) = Self::param(p, "paused", 0).and_then(Value::as_bool) else {
                    return Self::err(INVALID_PARAMS, "expected bool param at index 0");
                };
                let full = Self::param(p, "type", 1).and_then(Value::as_str) == Some("full");
                if on && self.app != AppState::Paused {
                    self.paused_full = full;
                    self.app = AppState::Paused;
                    self.emit(Phd2Event::Paused);
                } else if !on && self.app == AppState::Paused {
                    self.app = AppState::Guiding;
                    self.paused_full = false;
                    self.emit(Phd2Event::Resumed);
                }
                ok
            }
            "get_paused" => Ok(json!(self.app == AppState::Paused)),
            "get_calibrated" => Ok(json!(self.calibrated)),
            "clear_calibration" => {
                self.calibrated = false;
                ok
            }
            "flip_calibration" => {
                if !self.calibrated {
                    return Self::err(1, "could not flip calibration");
                }
                let m = self.mount();
                self.emit(Phd2Event::CalibrationDataFlipped { mount: m });
                ok
            }
            "get_calibration_data" => {
                if !self.equipment_connected {
                    return Self::err(1, "device not connected");
                }
                let mut o = json!({"calibrated": self.calibrated});
                if self.calibrated {
                    o["xAngle"] = json!(-167.1);
                    o["xRate"] = json!(9.124);
                    o["xParity"] = json!("+");
                    o["yAngle"] = json!(103.1);
                    o["yRate"] = json!(9.33);
                    o["yParity"] = json!("+");
                    o["declination"] = json!(12.0);
                }
                Ok(o)
            }
            "get_lock_position" => Ok(self.lock.map_or(Value::Null, |(x, y)| json!([x, y]))),
            "get_current_equipment" => Ok(json!({
                "camera": {"name": "Simulator", "connected": self.equipment_connected},
                "mount": {"name": "On Camera", "connected": self.equipment_connected},
            })),
            "get_star_image" => {
                let size = Self::param(p, "size", 0)
                    .and_then(Value::as_u64)
                    .unwrap_or(15);
                if size < 15 {
                    return Self::err(INVALID_PARAMS, "invalid image size param");
                }
                let Some((sx, sy)) = self.star.filter(|_| self.app != AppState::Stopped) else {
                    return Self::err(2, "no star selected");
                };
                let half = ((size as i64 - 1) / 2).min(31);
                let w = (2 * half + 1) as usize;
                let (cx, cy) = (half as f64 + sx.fract(), half as f64 + sy.fract());
                let mut bytes = Vec::with_capacity(w * w * 2);
                for y in 0..w {
                    for x in 0..w {
                        let r2 = (x as f64 - cx).powi(2) + (y as f64 - cy).powi(2);
                        let v = 1000.0 + 30000.0 * (-r2 / (2.0 * 1.4f64.powi(2))).exp();
                        bytes.extend_from_slice(&(v as u16).to_le_bytes());
                    }
                }
                Ok(json!({"frame": self.frame, "width": w, "height": w,
                    "star_pos": {"X": cx, "Y": cy}, "pixels": base64_encode(&bytes)}))
            }
            "shutdown" => {
                self.shutdown_requested = true;
                ok
            }
            _ => Self::err(METHOD_NOT_FOUND, "method not found"),
        }
    }

    fn exposure_durations(&self) -> Vec<u32> {
        vec![
            10, 100, 200, 500, 1000, 1500, 2000, 2500, 3000, 3500, 4000, 4500, 5000, 6000, 7000,
            8000, 9000, 10000, 15000,
        ]
    }
}

type Writer = Arc<Mutex<TcpStream>>;

struct FInner {
    st: Mutex<FakeState>,
    stop: AtomicBool,
    accepting: AtomicBool,
    clients: Mutex<Vec<(u64, Writer)>>,
    next_client: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Nagebootste PHD2 op een eigen poort van 127.0.0.1.
pub struct FakePhd2 {
    inner: Arc<FInner>,
    port: u16,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl FakePhd2 {
    /// Op een vrije poort (0) of een vaste.
    pub fn start_on(port: u16, state: FakeState) -> std::io::Result<FakePhd2> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let inner = Arc::new(FInner {
            st: Mutex::new(state),
            stop: AtomicBool::new(false),
            accepting: AtomicBool::new(true),
            clients: Mutex::new(Vec::new()),
            next_client: AtomicU64::new(1),
        });
        let a = inner.clone();
        let acceptor = std::thread::Builder::new()
            .name("nep-phd2-accept".into())
            .spawn(move || accept_loop(a, listener))?;
        let b = inner.clone();
        let sim = std::thread::Builder::new()
            .name("nep-phd2-sim".into())
            .spawn(move || sim_loop(b))?;
        Ok(FakePhd2 {
            inner,
            port,
            threads: Mutex::new(vec![acceptor, sim]),
        })
    }

    /// Op een vrije poort, met de standaardtoestand.
    pub fn start() -> std::io::Result<FakePhd2> {
        Self::start_on(0, FakeState::default())
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Toestand bekijken of aanpassen; gebeurtenissen die daarbij ontstaan gaan meteen uit.
    pub fn with<T>(&self, f: impl FnOnce(&mut FakeState) -> T) -> T {
        let r = f(&mut lock(&self.inner.st));
        flush(&self.inner);
        r
    }

    /// Zoveel opnames meteen afspelen (de klok springt mee).
    pub fn run_frames(&self, n: u32) {
        for _ in 0..n {
            lock(&self.inner.st).step();
            flush(&self.inner);
        }
    }

    /// Een melding van PHD2.
    pub fn alert(&self, msg: &str, kind: AlertKind) {
        self.with(|s| {
            s.emit(Phd2Event::Alert {
                msg: msg.into(),
                kind,
            })
        });
    }

    /// De ster de volgende `frames` geleide-opnames kwijt.
    pub fn lose_star(&self, frames: u32) {
        self.with(|s| s.lose_star_frames = frames);
    }

    /// Alle verbindingen verbreken (PHD2 weg).
    pub fn drop_clients(&self) {
        for (_, w) in lock(&self.inner.clients).drain(..) {
            let _ = lock(&w).shutdown(Shutdown::Both);
        }
    }

    /// Nieuwe verbindingen aannemen of meteen sluiten.
    pub fn set_accepting(&self, on: bool) {
        self.inner.accepting.store(on, Ordering::SeqCst);
    }

    pub fn client_count(&self) -> usize {
        lock(&self.inner.clients).len()
    }

    /// Methoden die ontvangen zijn.
    pub fn calls(&self) -> Vec<String> {
        lock(&self.inner.st).calls.clone()
    }
}

impl Drop for FakePhd2 {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.drop_clients();
        for t in lock(&self.threads).drain(..) {
            let _ = t.join();
        }
    }
}

/// De gedeelde nagebootste PHD2 voor de demostand (één per proces, echte tijd).
pub fn demo() -> &'static FakePhd2 {
    static D: OnceLock<FakePhd2> = OnceLock::new();
    // liefst op de gewone poort van PHD2 (mooier op schermafbeeldingen), anders een vrije
    D.get_or_init(|| {
        FakePhd2::start_on(4400, FakeState::default())
            .or_else(|_| FakePhd2::start())
            .expect("nep-PHD2 starten")
    })
}

fn write_line(w: &Writer, line: &str) -> bool {
    let mut s = lock(w);
    s.write_all(line.as_bytes()).is_ok() && s.write_all(b"\r\n").is_ok()
}

fn flush(inner: &FInner) {
    let (out, host, inst) = {
        let mut s = lock(&inner.st);
        (std::mem::take(&mut s.outbox), s.host.clone(), s.instance)
    };
    if out.is_empty() {
        return;
    }
    let mut clients = lock(&inner.clients);
    for (t, ev) in out {
        let line = EventMsg {
            timestamp: (t * 1000.0).round() / 1000.0,
            host: host.clone(),
            inst,
            event: ev,
        }
        .to_line();
        clients.retain(|(_, w)| write_line(w, &line));
    }
}

fn accept_loop(inner: Arc<FInner>, listener: TcpListener) {
    let mut handlers: Vec<JoinHandle<()>> = Vec::new();
    while !inner.stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                if !inner.accepting.load(Ordering::SeqCst) {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let a = inner.clone();
                if let Ok(h) = std::thread::Builder::new()
                    .name("nep-phd2-client".into())
                    .spawn(move || client_loop(a, stream))
                {
                    handlers.push(h);
                }
                handlers.retain(|h| !h.is_finished());
            }
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    for h in handlers {
        let _ = h.join();
    }
}

fn client_loop(inner: Arc<FInner>, stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let Ok(w) = stream.try_clone() else { return };
    let writer: Writer = Arc::new(Mutex::new(w));
    let id = inner.next_client.fetch_add(1, Ordering::SeqCst);
    {
        // eerst de begingebeurtenissen, dan pas meedoen met de rest
        let mut clients = lock(&inner.clients);
        let (evs, t, host, inst) = {
            let s = lock(&inner.st);
            (s.initial(), s.now(), s.host.clone(), s.instance)
        };
        for ev in evs {
            let line = EventMsg {
                timestamp: t,
                host: host.clone(),
                inst,
                event: ev,
            }
            .to_line();
            if !write_line(&writer, &line) {
                return;
            }
        }
        clients.push((id, writer.clone()));
    }
    let mut stream = stream;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while !inner.stop.load(Ordering::SeqCst) {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=i).collect();
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    if text.is_empty() {
                        continue;
                    }
                    if let Some(resp) = answer(&inner, &text) {
                        if !write_line(&writer, &resp) {
                            return;
                        }
                    }
                    flush(&inner);
                    if lock(&inner.st).shutdown_requested {
                        // PHD2 sluit af: alle verbindingen weg, geen nieuwe meer
                        inner.accepting.store(false, Ordering::SeqCst);
                        for (_, w) in lock(&inner.clients).drain(..) {
                            let _ = lock(&w).shutdown(Shutdown::Both);
                        }
                        return;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                // is deze client door drop_clients weggehaald?
                if !lock(&inner.clients).iter().any(|c| c.0 == id) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    lock(&inner.clients).retain(|c| c.0 != id);
    let _ = stream.shutdown(Shutdown::Both);
}

fn answer(inner: &FInner, text: &str) -> Option<String> {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            return Some(response_line(
                &json!(0),
                Err(RpcError {
                    code: -32700,
                    message: format!("invalid JSON request: {e}"),
                }),
            ))
        }
    };
    let method = v.get("method").and_then(Value::as_str).unwrap_or_default();
    let id = v.get("id").cloned()?;
    let params = v.get("params").cloned().unwrap_or(Value::Null);
    let mut s = lock(&inner.st);
    s.calls.push(method.to_string());
    if s.silent_methods.iter().any(|m| m == method) {
        return None;
    }
    let r = s.handle(method, &params);
    Some(response_line(&id, r))
}

fn sim_loop(inner: Arc<FInner>) {
    while !inner.stop.load(Ordering::SeqCst) {
        let (scale, exp) = {
            let s = lock(&inner.st);
            (s.time_scale, s.exposure_ms)
        };
        if scale <= 0.0 {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        let wait = Duration::from_secs_f64((exp as f64 / 1000.0 / scale).max(0.002));
        let end = std::time::Instant::now() + wait;
        while std::time::Instant::now() < end && !inner.stop.load(Ordering::SeqCst) {
            std::thread::sleep((end - std::time::Instant::now()).min(Duration::from_millis(20)));
        }
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        lock(&inner.st).step();
        flush(&inner);
    }
}
