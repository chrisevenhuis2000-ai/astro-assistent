//! Wat we van PHD2 weten, bijgehouden uit de gebeurtenissen en de periodieke vragen: de
//! [`GuiderStatus`]-momentopname, de geleidestappen voor de grafiek en het RMS-rekenwerk.
//! Zuiver (geen netwerk), los getest.

use std::collections::VecDeque;

use super::protocol::{
    AlertKind, AppState, CalibratingEvent, EventMsg, GuideStepEvent, Phd2Event, SettleDoneEvent,
};

/// Verbinding met de PHD2-server.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Link {
    /// Nog niet geprobeerd of bewust gesloten.
    #[default]
    Idle,
    Connecting,
    Connected,
    /// Weg; de tekst zegt waarom. Nieuwe poging over `retry_in_s` seconden (geschat).
    Lost {
        error: String,
        retry_in_s: f64,
    },
}

/// Eén geleidestap voor grafiek en RMS.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GuideSample {
    /// Tijdstip van PHD2 (seconden sinds 1970).
    pub t: f64,
    pub frame: u64,
    /// Afwijking in pixels van de geleidecamera (`RADistanceRaw`, `DECDistanceRaw`).
    pub ra_px: f64,
    pub dec_px: f64,
    /// Pulsduur in ms; positief = west/noord, negatief = oost/zuid.
    pub ra_pulse_ms: f64,
    pub dec_pulse_ms: f64,
    pub snr: f64,
    pub mass: f64,
    pub hfd: f64,
    /// Tijdens het tot rust komen (na guide of dither).
    pub settling: bool,
}

impl GuideSample {
    pub fn from_event(t: f64, g: &GuideStepEvent, settling: bool) -> Self {
        let sign = |d: &Option<String>, pos: &str| match d.as_deref() {
            Some(x) if x.eq_ignore_ascii_case(pos) => 1.0,
            Some(_) => -1.0,
            None => 0.0,
        };
        GuideSample {
            t,
            frame: g.frame,
            ra_px: g.ra_raw,
            dec_px: g.dec_raw,
            ra_pulse_ms: g.ra_duration_ms * sign(&g.ra_direction, "West"),
            dec_pulse_ms: g.dec_duration_ms * sign(&g.dec_direction, "North"),
            snr: g.snr,
            mass: g.star_mass,
            hfd: g.hfd,
            settling,
        }
    }
}

/// Bijzonder moment in de grafiek.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkerKind {
    /// Lock-positie verschoven (dx, dy in pixels).
    Dither,
    StarLost,
    /// Tot rust gekomen (of niet).
    Settled {
        ok: bool,
    },
    GuidingStarted,
    GuidingStopped,
    Paused,
    Resumed,
    CalibrationStarted,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    pub t: f64,
    pub kind: MarkerKind,
}

/// Voortgang van het tot rust komen na `guide` of `dither`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SettleProgress {
    /// Begin (tijd van PHD2).
    pub since: f64,
    /// Huidige afstand tot de lock-positie (pixels).
    pub distance: f64,
    /// Seconden dat de afstand al onder de grens is.
    pub time_in_range: f64,
    /// Gevraagde tijd onder de grens.
    pub settle_time: f64,
    pub star_locked: bool,
    pub frames: u64,
}

/// Uitkomst van het laatste tot rust komen.
#[derive(Debug, Clone, PartialEq)]
pub struct SettleOutcome {
    pub t: f64,
    pub ok: bool,
    pub error: Option<String>,
    pub total_frames: u64,
    pub dropped_frames: u64,
}

/// Laatste melding van PHD2.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertInfo {
    pub t: f64,
    pub msg: String,
    pub kind: AlertKind,
}

/// Een profiel van PHD2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
}

/// Kalibratiegegevens (`get_calibration_data`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CalibrationData {
    pub calibrated: bool,
    pub x_angle: f64,
    pub x_rate: f64,
    pub x_parity: String,
    pub y_angle: f64,
    pub y_rate: f64,
    pub y_parity: String,
    pub declination: Option<f64>,
}

/// RMS over een venster, in pixels van de geleidecamera.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rms {
    pub ra: f64,
    pub dec: f64,
    pub total: f64,
    /// Grootste afwijking (absoluut) in het venster.
    pub peak_ra: f64,
    pub peak_dec: f64,
    /// Aantal stappen in het venster.
    pub n: usize,
}

impl Rms {
    /// Dezelfde waarden in boogseconden.
    pub fn scaled(&self, arcsec_per_px: f64) -> Rms {
        Rms {
            ra: self.ra * arcsec_per_px,
            dec: self.dec * arcsec_per_px,
            total: self.total * arcsec_per_px,
            peak_ra: self.peak_ra * arcsec_per_px,
            peak_dec: self.peak_dec * arcsec_per_px,
            n: self.n,
        }
    }
}

/// RMS van de laatste `window` stappen, zoals PHD2 hem toont: de standaardafwijking per as
/// (rond het gemiddelde), totaal = √(RA² + Dec²). `None` zonder stappen.
pub fn rms(samples: &[GuideSample], window: usize) -> Option<Rms> {
    let n = samples.len().min(window.max(1));
    if n == 0 {
        return None;
    }
    let w = &samples[samples.len() - n..];
    let sd = |get: fn(&GuideSample) -> f64| {
        let mean = w.iter().map(get).sum::<f64>() / n as f64;
        (w.iter().map(|s| (get(s) - mean).powi(2)).sum::<f64>() / n as f64).sqrt()
    };
    let peak = |get: fn(&GuideSample) -> f64| w.iter().map(|s| get(s).abs()).fold(0.0, f64::max);
    let ra = sd(|s| s.ra_px);
    let dec = sd(|s| s.dec_px);
    Some(Rms {
        ra,
        dec,
        total: ra.hypot(dec),
        peak_ra: peak(|s| s.ra_px),
        peak_dec: peak(|s| s.dec_px),
        n,
    })
}

/// Alles wat Nightgazer van PHD2 weet, als goedkope momentopname.
#[derive(Debug, Clone, Default)]
pub struct GuiderStatus {
    pub link: Link,
    pub host: String,
    pub port: u16,
    /// Uit `Version`.
    pub phd2_version: Option<String>,
    pub msg_version: Option<i64>,
    /// Instantie volgens PHD2.
    pub instance: Option<u32>,
    pub state: AppState,
    /// Hebben we de toestand al van PHD2 (na verbinden).
    pub state_known: bool,
    /// Alle apparatuur in PHD2 verbonden (`get_connected`); `None` = nog niet gevraagd.
    pub equipment_connected: Option<bool>,
    pub profile: Option<Profile>,
    pub profiles: Vec<Profile>,
    /// Boogseconden per pixel van de geleidecamera; `None` als PHD2 hem niet weet.
    pub pixel_scale: Option<f64>,
    pub exposure_ms: Option<u32>,
    pub calibrated: Option<bool>,
    /// Laatste kalibratiestap (tijdens het kalibreren).
    pub calibration_step: Option<CalibratingEvent>,
    pub last_calibration_error: Option<String>,
    /// Geleidestappen, oudste eerst (hoogstens [`GuiderStatus::HISTORY`]).
    pub steps: VecDeque<GuideSample>,
    pub markers: VecDeque<Marker>,
    /// Laatste ster: SNR, massa, HFD (pixels).
    pub star_snr: Option<f64>,
    pub star_mass: Option<f64>,
    pub star_hfd: Option<f64>,
    pub lock_position: Option<(f64, f64)>,
    pub star_position: Option<(f64, f64)>,
    /// Loopt er nu een settle (na guide of dither).
    pub settling: Option<SettleProgress>,
    pub last_settle: Option<SettleOutcome>,
    pub last_alert: Option<AlertInfo>,
    /// Laatste keer dat de ster weg was, met de melding van PHD2.
    pub last_star_lost: Option<(f64, String)>,
    /// Opeenvolgende opnames zonder ster (0 zodra hij terug is).
    pub lost_frames: u32,
    /// Laatste lusopname.
    pub loop_frame: Option<u64>,
    /// Tijd van PHD2 bij de laatste gebeurtenis.
    pub last_event_t: f64,
    /// Aantal ontvangen gebeurtenissen.
    pub events: u64,
}

impl GuiderStatus {
    /// Zoveel geleidestappen bewaren we (bij 2 s per opname ruim een uur).
    pub const HISTORY: usize = 2000;
    pub const MARKERS: usize = 300;

    /// RMS over de laatste `window` stappen, in pixels.
    pub fn rms_px(&self, window: usize) -> Option<Rms> {
        let (a, b) = self.steps.as_slices();
        if b.is_empty() {
            rms(a, window)
        } else {
            let v: Vec<GuideSample> = self.steps.iter().copied().collect();
            rms(&v, window)
        }
    }

    /// RMS in boogseconden, als de pixelschaal bekend is.
    pub fn rms_arcsec(&self, window: usize) -> Option<Rms> {
        Some(self.rms_px(window)?.scaled(self.pixel_scale?))
    }

    pub fn connected(&self) -> bool {
        self.link == Link::Connected
    }

    fn mark(&mut self, t: f64, kind: MarkerKind) {
        self.markers.push_back(Marker { t, kind });
        while self.markers.len() > Self::MARKERS {
            self.markers.pop_front();
        }
    }

    /// Verwerk één gebeurtenis van PHD2.
    pub fn apply(&mut self, m: &EventMsg) {
        let t = m.timestamp;
        self.events += 1;
        self.last_event_t = self.last_event_t.max(t);
        if m.inst > 0 {
            self.instance = Some(m.inst);
        }
        let before = self.state;
        self.state = self.state.after(&m.event);
        match &m.event {
            Phd2Event::AppState(_) => self.state_known = true,
            Phd2Event::Version {
                phd_version,
                phd_subver,
                msg_version,
                ..
            } => {
                self.phd2_version = Some(format!("{phd_version}{phd_subver}"));
                self.msg_version = Some(*msg_version);
            }
            Phd2Event::GuideStep(g) => {
                let s = GuideSample::from_event(t, g, self.settling.is_some());
                self.steps.push_back(s);
                while self.steps.len() > Self::HISTORY {
                    self.steps.pop_front();
                }
                self.star_snr = Some(g.snr);
                self.star_mass = Some(g.star_mass);
                self.star_hfd = Some(g.hfd);
                self.lost_frames = 0;
            }
            Phd2Event::SettleBegin => {
                self.settling = Some(SettleProgress {
                    since: t,
                    ..Default::default()
                });
            }
            Phd2Event::Settling {
                distance,
                time,
                settle_time,
                star_locked,
            } => {
                let p = self.settling.get_or_insert(SettleProgress {
                    since: t,
                    ..Default::default()
                });
                p.distance = *distance;
                p.time_in_range = *time;
                p.settle_time = *settle_time;
                p.star_locked = *star_locked;
                p.frames += 1;
            }
            Phd2Event::SettleDone(SettleDoneEvent {
                status,
                error,
                total_frames,
                dropped_frames,
            }) => {
                self.settling = None;
                let ok = *status == 0;
                self.last_settle = Some(SettleOutcome {
                    t,
                    ok,
                    error: error.clone(),
                    total_frames: *total_frames,
                    dropped_frames: *dropped_frames,
                });
                self.mark(t, MarkerKind::Settled { ok });
            }
            Phd2Event::StarLost(l) => {
                self.lost_frames += 1;
                self.star_snr = Some(l.snr);
                self.star_mass = Some(l.star_mass);
                self.last_star_lost = Some((t, l.status.clone()));
                // één streep per keer dat hij wegraakt, niet per opname
                if self.lost_frames == 1 {
                    self.mark(t, MarkerKind::StarLost);
                }
                if before == AppState::Looping || before == AppState::Stopped {
                    // tijdens de lus is er geen lock om te verliezen
                    self.state = before;
                }
            }
            Phd2Event::StarSelected { x, y } => self.star_position = Some((*x, *y)),
            Phd2Event::LockPositionSet { x, y } => self.lock_position = Some((*x, *y)),
            Phd2Event::LockPositionLost => self.lock_position = None,
            Phd2Event::StartGuiding => {
                self.calibration_step = None;
                self.mark(t, MarkerKind::GuidingStarted);
            }
            Phd2Event::GuidingStopped => {
                self.settling = None;
                self.mark(t, MarkerKind::GuidingStopped);
            }
            Phd2Event::GuidingDithered { .. } => self.mark(t, MarkerKind::Dither),
            Phd2Event::Paused => self.mark(t, MarkerKind::Paused),
            Phd2Event::Resumed => self.mark(t, MarkerKind::Resumed),
            Phd2Event::StartCalibration { .. } => {
                self.calibration_step = None;
                self.last_calibration_error = None;
                self.mark(t, MarkerKind::CalibrationStarted);
            }
            Phd2Event::Calibrating(c) => self.calibration_step = Some(c.clone()),
            Phd2Event::CalibrationComplete { .. } => {
                self.calibrated = Some(true);
                self.calibration_step = None;
            }
            Phd2Event::CalibrationFailed { reason } => {
                self.calibration_step = None;
                self.last_calibration_error = Some(reason.clone());
            }
            Phd2Event::LoopingExposures { frame } => self.loop_frame = Some(*frame),
            Phd2Event::LoopingExposuresStopped => {
                self.loop_frame = None;
                self.settling = None;
            }
            Phd2Event::Alert { msg, kind } => {
                self.last_alert = Some(AlertInfo {
                    t,
                    msg: msg.clone(),
                    kind: *kind,
                })
            }
            _ => {}
        }
    }

    /// Verbinding (opnieuw) gemaakt: wat van de vorige sessie was, geldt niet meer.
    pub fn reset_session(&mut self) {
        let keep_steps = std::mem::take(&mut self.steps);
        let keep_markers = std::mem::take(&mut self.markers);
        let (host, port, profiles) = (
            std::mem::take(&mut self.host),
            self.port,
            std::mem::take(&mut self.profiles),
        );
        *self = GuiderStatus {
            host,
            port,
            profiles,
            steps: keep_steps,
            markers: keep_markers,
            ..Default::default()
        };
    }
}
