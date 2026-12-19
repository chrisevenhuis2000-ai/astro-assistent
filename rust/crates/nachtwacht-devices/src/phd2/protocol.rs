//! Het berichtformaat van de PHD2-server: zuiver, zonder netwerk (los getest).
//!
//! Elke regel is één JSON-object, afgesloten met CR LF. Van PHD2 komen twee soorten:
//! gebeurtenissen (`{"Event": "GuideStep", "Timestamp": …, "Host": …, "Inst": 1, …}`) en
//! antwoorden op een aanroep (`{"jsonrpc": "2.0", "result": 0, "id": 3}` of met `"error":
//! {"code": 1, "message": "…"}`). Wij sturen JSON-RPC 2.0-aanroepen met benoemde parameters.
//!
//! Namen en velden volgen de wiki-pagina *EventMonitoring* en `src/event_server.cpp` van
//! OpenPHDGuiding/phd2 (eigen werk vanaf die beschrijving).

use serde_json::{json, Map, Value};

/// Toestand van PHD2 zoals de server hem noemt (`AppState`, `get_app_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppState {
    /// Niets aan de gang.
    #[default]
    Stopped,
    /// Ster gekozen, maar geen lus, kalibratie of geleiden.
    Selected,
    Calibrating,
    Guiding,
    /// Geleiden, maar de ster was in de laatste opname weg.
    LostLock,
    Paused,
    /// Opnames in een lus, zonder geleiden.
    Looping,
    /// Een naam die wij (nog) niet kennen.
    Unknown,
}

impl AppState {
    pub fn parse(s: &str) -> AppState {
        match s {
            "Stopped" => AppState::Stopped,
            "Selected" => AppState::Selected,
            "Calibrating" => AppState::Calibrating,
            "Guiding" => AppState::Guiding,
            "LostLock" => AppState::LostLock,
            "Paused" => AppState::Paused,
            "Looping" => AppState::Looping,
            _ => AppState::Unknown,
        }
    }

    /// De naam op de lijn.
    pub fn wire_name(self) -> &'static str {
        match self {
            AppState::Stopped => "Stopped",
            AppState::Selected => "Selected",
            AppState::Calibrating => "Calibrating",
            AppState::Guiding => "Guiding",
            AppState::LostLock => "LostLock",
            AppState::Paused => "Paused",
            AppState::Looping => "Looping",
            AppState::Unknown => "Unknown",
        }
    }

    /// Stuurt PHD2 de montering bij (of probeert hij dat, bij een verloren ster).
    pub fn is_guiding(self) -> bool {
        matches!(self, AppState::Guiding | AppState::LostLock)
    }

    /// Maakt de camera van PHD2 opnames.
    pub fn is_capturing(self) -> bool {
        matches!(
            self,
            AppState::Looping | AppState::Calibrating | AppState::Guiding | AppState::LostLock
        )
    }

    /// De toestand na deze gebeurtenis. PHD2 stuurt `AppState` alleen bij het verbinden; de
    /// wiki geeft deze tabel om hem daarna bij te houden (GuideStep → Guiding, Paused →
    /// Paused, StartCalibration → Calibrating, LoopingExposures → Looping,
    /// LoopingExposuresStopped → Stopped, StarLost → LostLock). Aangevuld met wat logisch
    /// volgt (StartGuiding, GuidingStopped, Resumed, StarSelected); bij twijfel vraagt de
    /// client daarna `get_app_state`.
    pub fn after(self, ev: &Phd2Event) -> AppState {
        match ev {
            Phd2Event::AppState(s) => *s,
            Phd2Event::GuideStep(_) | Phd2Event::StartGuiding => AppState::Guiding,
            Phd2Event::Paused => AppState::Paused,
            Phd2Event::StartCalibration { .. } | Phd2Event::Calibrating(_) => AppState::Calibrating,
            Phd2Event::LoopingExposures { .. } => AppState::Looping,
            Phd2Event::LoopingExposuresStopped | Phd2Event::GuidingStopped => AppState::Stopped,
            Phd2Event::StarLost(_) => AppState::LostLock,
            Phd2Event::Resumed if self == AppState::Paused => AppState::Guiding,
            Phd2Event::StarSelected { .. } if self == AppState::Stopped => AppState::Selected,
            _ => self,
        }
    }

    /// Moet de client na deze gebeurtenis de toestand opnieuw opvragen (de tabel van de wiki
    /// zegt er niets over of het hangt af van wat er daarvoor gebeurde).
    pub fn needs_resync(ev: &Phd2Event) -> bool {
        matches!(
            ev,
            Phd2Event::GuidingStopped
                | Phd2Event::Resumed
                | Phd2Event::CalibrationFailed { .. }
                | Phd2Event::CalibrationComplete { .. }
                | Phd2Event::SettleDone(_)
                | Phd2Event::ConfigurationChange
                | Phd2Event::LockPositionLost
        )
    }
}

/// Wanneer PHD2 het geleiden na `guide` of `dither` stabiel vindt (het `settle`-object).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settle {
    /// Grootste afwijking in pixels van de geleidecamera.
    pub pixels: f64,
    /// Zo lang (seconden) moet de afwijking eronder blijven.
    pub time_s: f64,
    /// Na zoveel seconden geeft PHD2 het op (`SettleDone` met een fout).
    pub timeout_s: f64,
}

impl Settle {
    pub fn to_json(&self) -> Value {
        // PHD2 rondt time en timeout naar beneden af op hele seconden
        json!({
            "pixels": self.pixels,
            "time": self.time_s.max(0.0).floor() as i64,
            "timeout": self.timeout_s.max(1.0).floor() as i64,
        })
    }

    pub fn from_json(v: &Value) -> Option<Settle> {
        Some(Settle {
            pixels: v.get("pixels")?.as_f64()?,
            time_s: v.get("time")?.as_f64()?,
            timeout_s: v.get("timeout")?.as_f64()?,
        })
    }
}

/// Eén regel uit de PHD2-geleidelog (`GuideStep`). Afstanden in pixels van de geleidecamera.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GuideStepEvent {
    pub frame: u64,
    /// Seconden sinds het geleiden begon.
    pub time: f64,
    pub mount: String,
    pub dx: f64,
    pub dy: f64,
    /// Afwijking langs RA en Dec (`RADistanceRaw`, `DECDistanceRaw`).
    pub ra_raw: f64,
    pub dec_raw: f64,
    /// Na het geleidealgoritme (`RADistanceGuide`, `DECDistanceGuide`).
    pub ra_guide: f64,
    pub dec_guide: f64,
    /// Pulsduur in ms en richting ("East"/"West", "North"/"South"); ontbreekt zonder puls.
    pub ra_duration_ms: f64,
    pub ra_direction: Option<String>,
    pub dec_duration_ms: f64,
    pub dec_direction: Option<String>,
    pub star_mass: f64,
    pub snr: f64,
    pub hfd: f64,
    pub avg_dist: f64,
    pub ra_limited: bool,
    pub dec_limited: bool,
    pub error_code: Option<i64>,
}

/// `StarLost`: een opname zonder geleidester.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StarLostEvent {
    pub frame: u64,
    pub time: f64,
    pub star_mass: f64,
    pub snr: f64,
    pub avg_dist: f64,
    pub error_code: i64,
    pub status: String,
}

/// `SettleDone`: na `guide` of `dither`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SettleDoneEvent {
    /// 0 = gelukt.
    pub status: i64,
    pub error: Option<String>,
    pub total_frames: u64,
    pub dropped_frames: u64,
}

/// `Calibrating`: één kalibratiestap.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CalibratingEvent {
    pub mount: String,
    /// Richting van deze fase ("West", "East", "Backlash", "North", "South").
    pub dir: String,
    pub dist: f64,
    pub dx: f64,
    pub dy: f64,
    pub step: u64,
    pub state: Option<String>,
}

/// Soort melding van `Alert`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlertKind {
    #[default]
    Info,
    Question,
    Warning,
    Error,
}

impl AlertKind {
    pub fn parse(s: &str) -> AlertKind {
        match s {
            "question" => AlertKind::Question,
            "warning" => AlertKind::Warning,
            "error" => AlertKind::Error,
            _ => AlertKind::Info,
        }
    }
    pub fn wire_name(self) -> &'static str {
        match self {
            AlertKind::Info => "info",
            AlertKind::Question => "question",
            AlertKind::Warning => "warning",
            AlertKind::Error => "error",
        }
    }
}

/// Een gebeurtenis van PHD2 (zonder de gemeenschappelijke velden).
#[derive(Debug, Clone, PartialEq)]
pub enum Phd2Event {
    Version {
        phd_version: String,
        phd_subver: String,
        msg_version: i64,
        overlap_support: bool,
    },
    AppState(AppState),
    GuideStep(GuideStepEvent),
    SettleBegin,
    Settling {
        distance: f64,
        /// Seconden dat de afstand al onder de grens is.
        time: f64,
        settle_time: f64,
        star_locked: bool,
    },
    SettleDone(SettleDoneEvent),
    StarLost(StarLostEvent),
    StarSelected {
        x: f64,
        y: f64,
    },
    StartGuiding,
    GuidingStopped,
    GuidingDithered {
        dx: f64,
        dy: f64,
    },
    Paused,
    Resumed,
    StartCalibration {
        mount: String,
    },
    Calibrating(CalibratingEvent),
    CalibrationComplete {
        mount: String,
    },
    CalibrationFailed {
        reason: String,
    },
    CalibrationDataFlipped {
        mount: String,
    },
    LockPositionSet {
        x: f64,
        y: f64,
    },
    LockPositionLost,
    LockPositionShiftLimitReached,
    LoopingExposures {
        frame: u64,
    },
    LoopingExposuresStopped,
    Alert {
        msg: String,
        kind: AlertKind,
    },
    GuideParamChange {
        name: String,
        value: Value,
    },
    ConfigurationChange,
    /// Een gebeurtenis die wij niet kennen (naam), bv. van een nieuwere PHD2.
    Other(String),
}

/// Een gebeurtenis met de velden die elk bericht heeft.
#[derive(Debug, Clone, PartialEq)]
pub struct EventMsg {
    /// Seconden sinds 1970 (UTC), met fracties.
    pub timestamp: f64,
    pub host: String,
    /// Instantienummer van PHD2 (vanaf 1).
    pub inst: u32,
    pub event: Phd2Event,
}

/// Fout uit een JSON-RPC-antwoord.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

/// JSON-RPC: methode niet gevonden.
pub const METHOD_NOT_FOUND: i64 = -32601;
/// JSON-RPC: ongeldige parameters.
pub const INVALID_PARAMS: i64 = -32602;

/// Wat er op één regel van PHD2 kan staan.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    Event(EventMsg),
    Response {
        id: u64,
        result: std::result::Result<Value, RpcError>,
    },
    /// Onleesbaar of onbekend; de tekst zegt wat er mis is.
    Invalid(String),
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn u(v: &Value, k: &str) -> u64 {
    v.get(k)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64)))
        .unwrap_or(0)
}
fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}
fn opt_s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}
fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// Lees één regel van PHD2.
pub fn parse_line(line: &str) -> Incoming {
    let line = line.trim();
    let v: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Incoming::Invalid(format!("{e}: {}", short(line))),
    };
    if let Some(name) = v.get("Event").and_then(Value::as_str) {
        return Incoming::Event(EventMsg {
            timestamp: f(&v, "Timestamp"),
            host: s(&v, "Host"),
            inst: u(&v, "Inst") as u32,
            event: parse_event(name, &v),
        });
    }
    if v.get("jsonrpc").is_some() || v.get("result").is_some() || v.get("error").is_some() {
        let Some(id) = v.get("id").and_then(Value::as_u64) else {
            // PHD2 antwoordt op onleesbare JSON met id 0
            return Incoming::Invalid(format!("antwoord zonder id: {}", short(line)));
        };
        let result = match v.get("error") {
            Some(e) if !e.is_null() => Err(RpcError {
                code: e.get("code").and_then(Value::as_i64).unwrap_or(0),
                message: s(e, "message"),
            }),
            _ => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
        };
        return Incoming::Response { id, result };
    }
    Incoming::Invalid(format!("onbekend bericht: {}", short(line)))
}

fn short(s: &str) -> String {
    s.chars().take(120).collect()
}

/// Lees de velden van een gebeurtenis met deze naam.
pub fn parse_event(name: &str, v: &Value) -> Phd2Event {
    match name {
        "Version" => Phd2Event::Version {
            phd_version: s(v, "PHDVersion"),
            phd_subver: s(v, "PHDSubver"),
            msg_version: v.get("MsgVersion").and_then(Value::as_i64).unwrap_or(0),
            overlap_support: b(v, "OverlapSupport"),
        },
        "AppState" => Phd2Event::AppState(AppState::parse(&s(v, "State"))),
        "GuideStep" => Phd2Event::GuideStep(GuideStepEvent {
            frame: u(v, "Frame"),
            time: f(v, "Time"),
            mount: s(v, "Mount"),
            dx: f(v, "dx"),
            dy: f(v, "dy"),
            ra_raw: f(v, "RADistanceRaw"),
            dec_raw: f(v, "DECDistanceRaw"),
            ra_guide: f(v, "RADistanceGuide"),
            dec_guide: f(v, "DECDistanceGuide"),
            ra_duration_ms: f(v, "RADuration"),
            ra_direction: opt_s(v, "RADirection"),
            dec_duration_ms: f(v, "DECDuration"),
            dec_direction: opt_s(v, "DECDirection"),
            star_mass: f(v, "StarMass"),
            snr: f(v, "SNR"),
            hfd: f(v, "HFD"),
            avg_dist: f(v, "AvgDist"),
            ra_limited: b(v, "RALimited"),
            dec_limited: b(v, "DecLimited"),
            error_code: v.get("ErrorCode").and_then(Value::as_i64),
        }),
        "SettleBegin" => Phd2Event::SettleBegin,
        "Settling" => Phd2Event::Settling {
            distance: f(v, "Distance"),
            time: f(v, "Time"),
            settle_time: f(v, "SettleTime"),
            star_locked: b(v, "StarLocked"),
        },
        "SettleDone" => Phd2Event::SettleDone(SettleDoneEvent {
            status: v.get("Status").and_then(Value::as_i64).unwrap_or(0),
            error: opt_s(v, "Error"),
            total_frames: u(v, "TotalFrames"),
            dropped_frames: u(v, "DroppedFrames"),
        }),
        "StarLost" => Phd2Event::StarLost(StarLostEvent {
            frame: u(v, "Frame"),
            time: f(v, "Time"),
            star_mass: f(v, "StarMass"),
            snr: f(v, "SNR"),
            avg_dist: f(v, "AvgDist"),
            error_code: v.get("ErrorCode").and_then(Value::as_i64).unwrap_or(0),
            status: s(v, "Status"),
        }),
        "StarSelected" => Phd2Event::StarSelected {
            x: f(v, "X"),
            y: f(v, "Y"),
        },
        "StartGuiding" => Phd2Event::StartGuiding,
        "GuidingStopped" => Phd2Event::GuidingStopped,
        "GuidingDithered" => Phd2Event::GuidingDithered {
            dx: f(v, "dx"),
            dy: f(v, "dy"),
        },
        "Paused" => Phd2Event::Paused,
        "Resumed" => Phd2Event::Resumed,
        "StartCalibration" => Phd2Event::StartCalibration {
            mount: s(v, "Mount"),
        },
        "Calibrating" => Phd2Event::Calibrating(CalibratingEvent {
            mount: s(v, "Mount"),
            dir: s(v, "dir"),
            dist: f(v, "dist"),
            dx: f(v, "dx"),
            dy: f(v, "dy"),
            step: u(v, "step"),
            state: opt_s(v, "State"),
        }),
        "CalibrationComplete" => Phd2Event::CalibrationComplete {
            mount: s(v, "Mount"),
        },
        "CalibrationFailed" => Phd2Event::CalibrationFailed {
            reason: s(v, "Reason"),
        },
        "CalibrationDataFlipped" => Phd2Event::CalibrationDataFlipped {
            mount: s(v, "Mount"),
        },
        "LockPositionSet" => Phd2Event::LockPositionSet {
            x: f(v, "X"),
            y: f(v, "Y"),
        },
        "LockPositionLost" => Phd2Event::LockPositionLost,
        "LockPositionShiftLimitReached" => Phd2Event::LockPositionShiftLimitReached,
        "LoopingExposures" => Phd2Event::LoopingExposures {
            frame: u(v, "Frame"),
        },
        "LoopingExposuresStopped" => Phd2Event::LoopingExposuresStopped,
        "Alert" => Phd2Event::Alert {
            msg: s(v, "Msg"),
            kind: AlertKind::parse(&s(v, "Type")),
        },
        "GuideParamChange" => Phd2Event::GuideParamChange {
            name: s(v, "Name"),
            value: v.get("Value").cloned().unwrap_or(Value::Null),
        },
        "ConfigurationChange" => Phd2Event::ConfigurationChange,
        other => Phd2Event::Other(other.to_string()),
    }
}

impl Phd2Event {
    /// Naam van de gebeurtenis zoals PHD2 hem stuurt.
    pub fn name(&self) -> &str {
        match self {
            Phd2Event::Version { .. } => "Version",
            Phd2Event::AppState(_) => "AppState",
            Phd2Event::GuideStep(_) => "GuideStep",
            Phd2Event::SettleBegin => "SettleBegin",
            Phd2Event::Settling { .. } => "Settling",
            Phd2Event::SettleDone(_) => "SettleDone",
            Phd2Event::StarLost(_) => "StarLost",
            Phd2Event::StarSelected { .. } => "StarSelected",
            Phd2Event::StartGuiding => "StartGuiding",
            Phd2Event::GuidingStopped => "GuidingStopped",
            Phd2Event::GuidingDithered { .. } => "GuidingDithered",
            Phd2Event::Paused => "Paused",
            Phd2Event::Resumed => "Resumed",
            Phd2Event::StartCalibration { .. } => "StartCalibration",
            Phd2Event::Calibrating(_) => "Calibrating",
            Phd2Event::CalibrationComplete { .. } => "CalibrationComplete",
            Phd2Event::CalibrationFailed { .. } => "CalibrationFailed",
            Phd2Event::CalibrationDataFlipped { .. } => "CalibrationDataFlipped",
            Phd2Event::LockPositionSet { .. } => "LockPositionSet",
            Phd2Event::LockPositionLost => "LockPositionLost",
            Phd2Event::LockPositionShiftLimitReached => "LockPositionShiftLimitReached",
            Phd2Event::LoopingExposures { .. } => "LoopingExposures",
            Phd2Event::LoopingExposuresStopped => "LoopingExposuresStopped",
            Phd2Event::Alert { .. } => "Alert",
            Phd2Event::GuideParamChange { .. } => "GuideParamChange",
            Phd2Event::ConfigurationChange => "ConfigurationChange",
            Phd2Event::Other(n) => n,
        }
    }

    /// De velden van deze gebeurtenis als JSON, zoals PHD2 ze stuurt (voor de nagebootste
    /// server en tests).
    pub fn fields(&self) -> Map<String, Value> {
        let v = match self {
            Phd2Event::Version {
                phd_version,
                phd_subver,
                msg_version,
                overlap_support,
            } => json!({"PHDVersion": phd_version, "PHDSubver": phd_subver,
                "OverlapSupport": overlap_support, "MsgVersion": msg_version}),
            Phd2Event::AppState(st) => json!({"State": st.wire_name()}),
            Phd2Event::GuideStep(g) => {
                let mut m = json!({"Frame": g.frame, "Time": g.time, "Mount": g.mount,
                    "dx": g.dx, "dy": g.dy, "RADistanceRaw": g.ra_raw,
                    "DECDistanceRaw": g.dec_raw, "RADistanceGuide": g.ra_guide,
                    "DECDistanceGuide": g.dec_guide});
                if let Some(d) = &g.ra_direction {
                    m["RADuration"] = json!(g.ra_duration_ms);
                    m["RADirection"] = json!(d);
                }
                if let Some(d) = &g.dec_direction {
                    m["DECDuration"] = json!(g.dec_duration_ms);
                    m["DECDirection"] = json!(d);
                }
                m["StarMass"] = json!(g.star_mass);
                m["SNR"] = json!(g.snr);
                m["HFD"] = json!(g.hfd);
                m["AvgDist"] = json!(g.avg_dist);
                if let Some(c) = g.error_code {
                    m["ErrorCode"] = json!(c);
                }
                if g.ra_limited {
                    m["RALimited"] = json!(true);
                }
                if g.dec_limited {
                    m["DecLimited"] = json!(true);
                }
                m
            }
            Phd2Event::Settling {
                distance,
                time,
                settle_time,
                star_locked,
            } => json!({"Distance": distance, "Time": time, "SettleTime": settle_time,
                "StarLocked": star_locked}),
            Phd2Event::SettleDone(d) => {
                let mut m = json!({"Status": d.status});
                if let Some(e) = &d.error {
                    m["Error"] = json!(e);
                }
                m["TotalFrames"] = json!(d.total_frames);
                m["DroppedFrames"] = json!(d.dropped_frames);
                m
            }
            Phd2Event::StarLost(l) => json!({"Frame": l.frame, "Time": l.time,
                "StarMass": l.star_mass, "SNR": l.snr, "AvgDist": l.avg_dist,
                "ErrorCode": l.error_code, "Status": l.status}),
            Phd2Event::StarSelected { x, y } | Phd2Event::LockPositionSet { x, y } => {
                json!({"X": x, "Y": y})
            }
            Phd2Event::GuidingDithered { dx, dy } => json!({"dx": dx, "dy": dy}),
            Phd2Event::StartCalibration { mount }
            | Phd2Event::CalibrationComplete { mount }
            | Phd2Event::CalibrationDataFlipped { mount } => json!({"Mount": mount}),
            Phd2Event::Calibrating(c) => {
                let mut m = json!({"Mount": c.mount, "dir": c.dir, "dist": c.dist,
                    "dx": c.dx, "dy": c.dy, "pos": [0.0, 0.0], "step": c.step});
                if let Some(s) = &c.state {
                    m["State"] = json!(s);
                }
                m
            }
            Phd2Event::CalibrationFailed { reason } => json!({"Reason": reason}),
            Phd2Event::LoopingExposures { frame } => json!({"Frame": frame}),
            Phd2Event::Alert { msg, kind } => json!({"Msg": msg, "Type": kind.wire_name()}),
            Phd2Event::GuideParamChange { name, value } => json!({"Name": name, "Value": value}),
            _ => json!({}),
        };
        match v {
            Value::Object(m) => m,
            _ => Map::new(),
        }
    }
}

impl EventMsg {
    /// Eén regel zoals PHD2 hem stuurt (zonder CR LF).
    pub fn to_line(&self) -> String {
        let mut m = Map::new();
        m.insert("Event".into(), json!(self.event.name()));
        m.insert("Timestamp".into(), json!(self.timestamp));
        m.insert("Host".into(), json!(self.host));
        m.insert("Inst".into(), json!(self.inst));
        m.extend(self.event.fields());
        Value::Object(m).to_string()
    }
}

/// Een aanroep als regel (zonder CR LF). `params` mag `Null` zijn (dan zonder parameters).
pub fn request_line(id: u64, method: &str, params: &Value) -> String {
    let mut m = Map::new();
    m.insert("jsonrpc".into(), json!("2.0"));
    m.insert("method".into(), json!(method));
    if !params.is_null() {
        m.insert("params".into(), params.clone());
    }
    m.insert("id".into(), json!(id));
    Value::Object(m).to_string()
}

/// Een antwoord als regel (voor de nagebootste server).
pub fn response_line(id: &Value, result: std::result::Result<Value, RpcError>) -> String {
    let mut m = Map::new();
    m.insert("jsonrpc".into(), json!("2.0"));
    match result {
        Ok(v) => {
            m.insert("result".into(), v);
        }
        Err(e) => {
            m.insert(
                "error".into(),
                json!({"code": e.code, "message": e.message}),
            );
        }
    }
    m.insert("id".into(), id.clone());
    Value::Object(m).to_string()
}

/// TCP-poort van een PHD2-instantie (1 → 4400, 2 → 4401, …).
pub fn port_for_instance(instance: u32) -> u16 {
    (4400 + instance.max(1) as u64 - 1).min(u16::MAX as u64) as u16
}

/// Instantie bij een poort (4400 → 1), als het een PHD2-poort is.
pub fn instance_for_port(port: u16) -> Option<u32> {
    (4400..4500)
        .contains(&port)
        .then(|| (port - 4400) as u32 + 1)
}

/// Basis-64 (standaardalfabet) terug naar bytes; `None` bij een ongeldig teken.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in s.bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Bytes naar basis-64 (voor de nagebootste server).
pub fn base64_encode(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(A[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
