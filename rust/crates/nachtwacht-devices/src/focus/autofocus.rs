//! Autofocus voor een motorfocuser: V-curve meten, passen, naar het minimum, controleren.
//!
//! Alles via de openbare API van [`DeviceHub`] (`focus_move_and_wait`, `expose_and_wait`,
//! `snapshot`, `log`), net als de sequencer en de CLI. Blokkeert: roep aan vanuit een
//! werkthread. Afbreken met de [`CancelToken`]; de focuser gaat dan terug naar de stand van het
//! begin.
//!
//! Verloop:
//! 1. **Begin.** Stand, temperatuur en filter lezen; een opname op de huidige stand (de HFR
//!    "voor").
//! 2. **Grof zoeken** (als er bij het begin te weinig sterren zijn of de sterren donuts zijn):
//!    met stappen van 4 × de fijne stap afwisselend links en rechts, steeds verder (hoogstens
//!    `max_grove_stappen` keer), tot er een stand is die beter is dan het begin (HFR, of
//!    contrast als er geen sterren zijn); daarna die kant op tot het weer slechter wordt.
//! 3. **V-curve.** `punten` standen rond het midden, altijd in de naderrichting gemeten (dus
//!    met de speling steeds aan dezelfde kant), per stand `opnames_per_punt` opnames en de
//!    mediaan. Bij voorkeur steeds dezelfde sterren. Ligt het laagste punt aan de rand, dan
//!    worden er aan die kant punten bijgemeten (hoogstens twee keer).
//! 4. **Passen** ([`super::vcurve`]): hyperbool, parabool of trendlijnen; afgewezen bij een
//!    te lage R² of een minimum buiten het gemeten bereik.
//! 5. **Naar het minimum**, in de naderrichting (overschieten of vaste correctie voor de
//!    speling), nooit buiten het bereik van de focuser.
//! 6. **Controle.** Een opname op de nieuwe stand; slechter dan bij het begin (meer dan de
//!    marge) → terug naar de beginstand en de run telt als mislukt.

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_i18n::tr;
use serde::Serialize;

use super::metrics::{self, FocusMetrics, MetricOptions, Region};
use super::settings::{
    auto_step, Approach, BacklashMethod, BacklashSettings, FocusSettings, HistoryEntry,
};
use super::vcurve::{self, VCurve, VPoint};
use crate::manager::{CancelToken, DeviceHub, EventLevel};
use crate::{DeviceError, DeviceKind, Exposure, Frame};

/// Wat er nodig is voor een run.
#[derive(Debug, Clone, PartialEq)]
pub struct AutofocusRequest {
    pub settings: FocusSettings,
    /// Optiek (voor de stapgrootte uit de kritieke focuszone).
    pub focal_mm: f64,
    pub aperture_mm: f64,
    /// Wie de run start (`app`, `sequentie`, `cli`), voor de geschiedenis.
    pub source: String,
}

/// Fase van de run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AfPhase {
    Starting,
    Coarse,
    Sampling,
    Fitting,
    Moving,
    Validating,
    Restoring,
    Done,
}

impl AfPhase {
    pub fn label(self) -> &'static str {
        match self {
            AfPhase::Starting => tr!("begint"),
            AfPhase::Coarse => tr!("grof zoeken"),
            AfPhase::Sampling => tr!("V-curve meten"),
            AfPhase::Fitting => tr!("passen"),
            AfPhase::Moving => tr!("naar de beste stand"),
            AfPhase::Validating => tr!("controleren"),
            AfPhase::Restoring => tr!("terug naar het begin"),
            AfPhase::Done => tr!("klaar"),
        }
    }
}

/// Eén gemeten stand.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AfPoint {
    pub position: i32,
    /// Mediaan over de opnames (camerapixels).
    pub hfr: Option<f64>,
    pub fwhm: Option<f64>,
    pub stars: usize,
    pub contrast: f64,
    /// HFR per opname.
    pub samples: Vec<f64>,
    /// Een punt van het grove zoeken (niet in de passing).
    pub coarse: bool,
    pub donut: bool,
}

impl AfPoint {
    pub fn valid(&self, min_stars: usize) -> bool {
        self.hfr.is_some() && self.stars >= min_stars
    }
}

/// Voortgang voor de interface.
#[derive(Debug, Clone, PartialEq)]
pub enum AfEvent {
    Phase(AfPhase),
    Point(AfPoint),
    Fit(Box<VCurve>),
    Log(String),
}

/// Afloop.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum AfOutcome {
    Success,
    Failed(String),
    Cancelled,
}

/// Het verslag van een run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutofocusReport {
    pub started: DateTime<Utc>,
    pub finished: DateTime<Utc>,
    pub outcome: AfOutcome,
    pub start_position: i32,
    /// Waar de focuser na afloop staat.
    pub final_position: i32,
    /// Gevonden beste stand (ook bij een mislukte controle).
    pub best_position: Option<i32>,
    pub hfr_before: Option<f64>,
    pub hfr_after: Option<f64>,
    pub points: Vec<AfPoint>,
    pub curve: Option<VCurve>,
    pub step: i32,
    pub temperature_c: Option<f64>,
    pub filter: Option<String>,
    /// Focusverschil van het gebruikte filter min dat van het referentiefilter.
    pub filter_offset: i32,
    pub reference_position: Option<i32>,
    pub backlash: BacklashSettings,
    pub approach: Approach,
    pub exposure_s: f64,
    pub source: String,
    pub log: Vec<String>,
}

impl AutofocusReport {
    pub fn success(&self) -> bool {
        self.outcome == AfOutcome::Success
    }

    pub fn r2(&self) -> Option<f64> {
        self.curve
            .as_ref()
            .and_then(|c| c.chosen.as_ref())
            .map(|f| f.r2)
    }

    /// Een regel voor de geschiedenis (ook mislukte runs, met `gelukt: false`).
    pub fn history_entry(&self) -> HistoryEntry {
        let fit = self.curve.as_ref().and_then(|c| c.chosen.as_ref());
        let pos = self.best_position.unwrap_or(self.final_position);
        HistoryEntry {
            time: self.finished,
            temperature_c: self.temperature_c,
            position: pos,
            reference_position: self.reference_position.unwrap_or(pos - self.filter_offset),
            hfr: self.hfr_after,
            hfr_before: self.hfr_before,
            r2: fit.map(|f| f.r2),
            filter: self.filter.clone(),
            fit: fit.map(|f| f.kind),
            success: self.success(),
            source: self.source.clone(),
        }
    }

    /// Korte samenvatting voor een logboek.
    pub fn summary(&self) -> String {
        let f2 = |v: Option<f64>| v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "–".into());
        match &self.outcome {
            AfOutcome::Success => tr!(
                "Autofocus: stand {p} (was {s}), HFR {a} → {b}, R² {r}",
                p = self.final_position,
                s = self.start_position,
                a = f2(self.hfr_before),
                b = f2(self.hfr_after),
                r = f2(self.r2())
            ),
            AfOutcome::Failed(e) => tr!(
                "Autofocus mislukt: {e}; focuser op {p}",
                e = e,
                p = self.final_position
            ),
            AfOutcome::Cancelled => tr!(
                "Autofocus afgebroken; focuser op {p}",
                p = self.final_position
            ),
        }
    }
}

/// Fout die de run stopt.
enum Stop {
    Cancelled,
    Failed(String),
}

impl From<DeviceError> for Stop {
    fn from(e: DeviceError) -> Self {
        match e {
            DeviceError::Cancelled(_) => Stop::Cancelled,
            e => Stop::Failed(e.to_string()),
        }
    }
}

struct Runner<'a> {
    hub: &'a DeviceHub,
    s: FocusSettings,
    cancel: CancelToken,
    on: &'a dyn Fn(&AfEvent),
    report: AutofocusReport,
    /// Logische stand (met vaste correctie kan de motor anders staan).
    pos: i32,
    first_move: bool,
    /// Vaste correctie: motorstand min logische stand, en de laatste draairichting.
    offset: i32,
    last_dir: i32,
    max_step: i32,
    max_adu: u32,
    deadline: Instant,
    ref_stars: Option<Vec<(f64, f64)>>,
    opts: MetricOptions,
}

const MOVE_TIMEOUT: Duration = Duration::from_secs(300);

impl<'a> Runner<'a> {
    fn log(&mut self, text: String) {
        self.hub
            .log(Some(DeviceKind::Focuser), EventLevel::Info, text.clone());
        (self.on)(&AfEvent::Log(text.clone()));
        self.report.log.push(text);
    }

    fn phase(&self, p: AfPhase) {
        (self.on)(&AfEvent::Phase(p));
    }

    fn check(&self) -> Result<(), Stop> {
        if self.cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        if Instant::now() > self.deadline {
            return Err(Stop::Failed(tr!(
                "duurde langer dan {s} s",
                s = format!("{:.0}", self.s.timeout_s)
            )));
        }
        Ok(())
    }

    fn clamp(&self, p: i32) -> i32 {
        p.clamp(0, self.max_step)
    }

    fn raw_move(&mut self, p: i32) -> Result<(), Stop> {
        self.check()?;
        self.hub
            .focus_move_and_wait(self.clamp(p), MOVE_TIMEOUT, &self.cancel)?;
        Ok(())
    }

    /// Naar een stand, met de speling volgens de instellingen.
    fn goto(&mut self, target: i32) -> Result<(), Stop> {
        let target = self.clamp(target);
        let dir = self.s.approach.sign();
        let b = self.s.backlash.steps.max(0);
        let against = (target - self.pos) * dir < 0;
        match self.s.backlash.method {
            BacklashMethod::Overshoot => {
                if (against || self.first_move) && b > 0 {
                    self.raw_move(target - dir * b)?;
                }
                self.raw_move(target)?;
            }
            BacklashMethod::Compensate => {
                // bij elke omkering van de draairichting schuift de motor `b` extra mee;
                // de logische stand blijft de stand in de naderrichting
                let d = (target - self.pos).signum();
                if d != 0 && self.last_dir != 0 && d != self.last_dir {
                    self.offset += d * b;
                }
                if d != 0 {
                    self.last_dir = d;
                }
                self.raw_move(target + self.offset)?;
            }
            BacklashMethod::None => self.raw_move(target)?,
        }
        self.pos = target;
        self.first_move = false;
        Ok(())
    }

    fn expose(&mut self) -> Result<Arc<Frame>, Stop> {
        self.check()?;
        let e = Exposure {
            seconds: self.s.exposure_s.max(0.001),
            light: true,
            bin: self.s.bin.max(1),
            gain: self.s.gain,
            offset: None,
            subframe: None,
        };
        Ok(self.hub.expose_and_wait(e, &self.cancel)?)
    }

    fn measure_frame(&mut self, f: &Frame) -> FocusMetrics {
        let region = Region::centre(f.width, f.height, self.s.region_pct);
        let plane =
            metrics::plane_from_frame(f, Some(region), self.max_adu, metrics::BayerMode::Equalise);
        if self.s.same_stars {
            if let Some(refs) = &self.ref_stars {
                let m = metrics::measure_at(&plane, refs, &self.opts);
                if m.stars_used >= self.s.min_stars {
                    return m;
                }
            }
        }
        let m = metrics::measure_plane(&plane, &self.opts);
        if self.s.same_stars && self.ref_stars.is_none() && m.stars_used >= self.s.min_stars {
            self.ref_stars = Some(m.stars.iter().map(|s| (s.x, s.y)).collect());
        }
        m
    }

    /// Meet op de huidige stand: `opnames_per_punt` opnames, mediaan.
    fn sample(&mut self, coarse: bool) -> Result<AfPoint, Stop> {
        let n = self.s.exposures_per_point.max(1);
        let mut hfrs = Vec::new();
        let mut fwhms = Vec::new();
        let mut stars = Vec::new();
        let mut contrast = Vec::new();
        let mut donuts = 0;
        for _ in 0..n {
            let f = self.expose()?;
            let m = self.measure_frame(&f);
            if let Some(h) = m.hfr.filter(|_| m.stars_used >= self.s.min_stars) {
                hfrs.push(h);
            }
            if let Some(w) = m.fwhm {
                fwhms.push(w);
            }
            if m.donut {
                donuts += 1;
            }
            stars.push(m.stars_used as f64);
            contrast.push(m.contrast);
        }
        let p = AfPoint {
            position: self.pos,
            hfr: (!hfrs.is_empty()).then(|| metrics::median(&hfrs)),
            fwhm: (!fwhms.is_empty()).then(|| metrics::median(&fwhms)),
            stars: metrics::median(&stars).round() as usize,
            contrast: metrics::median(&contrast),
            samples: hfrs,
            coarse,
            donut: donuts * 2 > n,
        };
        (self.on)(&AfEvent::Point(p.clone()));
        self.report.points.push(p.clone());
        Ok(p)
    }

    /// Lager = beter: HFR, of zonder sterren het omgekeerde contrast.
    fn badness(&self, p: &AfPoint) -> Option<f64> {
        if p.valid(self.s.min_stars) {
            p.hfr
        } else if p.contrast > 0.0 {
            Some(1e6 / p.contrast)
        } else {
            None
        }
    }

    /// Grof zoeken vanaf de huidige stand. Geeft het midden voor de V-curve.
    fn coarse(&mut self, step: i32, here: &AfPoint) -> Result<i32, Stop> {
        self.phase(AfPhase::Coarse);
        let big = 4 * step;
        let start = self.pos;
        self.log(tr!(
            "Ver uit focus ({n} sterren{d}): grof zoeken met stappen van {s}",
            n = here.stars,
            d = if here.donut { tr!(", donuts") } else { "" },
            s = big
        ));
        let here_v = self.badness(here);
        let mut best = (here_v, start);
        // een richting zoeken: afwisselend links en rechts, steeds verder, tot er iets te zien
        // is dat beter is dan hier (ver uit focus zie je soms helemaal niets)
        let mut found: Option<(i32, i32, Option<f64>)> = None;
        for k in 1..=self.s.max_coarse_steps.max(1) as i32 {
            let mut tried = Vec::new();
            for d in [1, -1] {
                let p = self.clamp(start + d * k * big);
                if (p - start).abs() < (k - 1) * big + 1 {
                    continue; // tegen de rand: hier kwamen we al
                }
                self.goto(p)?;
                let pt = self.sample(true)?;
                let v = self.badness(&pt);
                if better(v, best.0) {
                    best = (v, p);
                }
                tried.push((d, p, v));
            }
            if tried.is_empty() {
                break;
            }
            let side = tried
                .iter()
                .filter(|t| t.2.is_some())
                .min_by(|a, b| a.2.unwrap().total_cmp(&b.2.unwrap()))
                .copied();
            match side {
                Some(t) if better(t.2, here_v) => {
                    found = Some(t);
                    break;
                }
                _ if here_v.is_some() => {
                    // hier was al iets te zien en geen kant is beter: we zitten dichtbij
                    return Ok(best.1);
                }
                _ => {}
            }
        }
        let Some((dir, p0, v0)) = found else {
            if best.0.is_none() {
                return Err(Stop::Failed(
                    tr!("geen sterren en geen contrast te zien (wolken, dop erop?)").to_string(),
                ));
            }
            return Ok(best.1);
        };
        let mut p = p0;
        let mut prev = v0;
        for _ in 0..self.s.max_coarse_steps {
            let next = self.clamp(p + dir * big);
            if next == p {
                self.log(
                    tr!("Grof zoeken: eind van het bereik van de focuser bereikt").to_string(),
                );
                break;
            }
            self.goto(next)?;
            let pt = self.sample(true)?;
            let v = self.badness(&pt);
            if better(v, best.0) {
                best = (v, next);
            }
            if !better(v, prev) {
                break; // voorbij het minimum
            }
            prev = v;
            p = next;
        }
        if best.0.is_none() {
            return Err(Stop::Failed(
                tr!("geen sterren gevonden tijdens het grof zoeken (wolken?)").to_string(),
            ));
        }
        self.log(tr!("Grof zoeken: midden van de V-curve op {p}", p = best.1));
        Ok(best.1)
    }

    /// Meet deze standen in de naderrichting.
    fn sample_positions(&mut self, mut list: Vec<i32>) -> Result<(), Stop> {
        let dir = self.s.approach.sign();
        list.sort_by_key(|p| p * dir);
        list.dedup();
        for p in list {
            self.goto(p)?;
            self.sample(false)?;
        }
        Ok(())
    }

    fn fine_points(&self) -> Vec<VPoint> {
        let mut v: Vec<VPoint> = self
            .report
            .points
            .iter()
            .filter(|p| !p.coarse && p.valid(self.s.min_stars))
            .map(|p| VPoint {
                x: p.position as f64,
                y: p.hfr.unwrap_or(0.0),
            })
            .collect();
        v.sort_by(|a, b| a.x.total_cmp(&b.x));
        v
    }

    fn run(&mut self, step: i32) -> Result<(), Stop> {
        self.phase(AfPhase::Starting);
        let p0 = self.pos;
        // begin: een opname zonder te bewegen
        let here = self.sample(true)?;
        self.report.hfr_before = here.hfr.filter(|_| here.valid(self.s.min_stars));
        self.log(tr!(
            "Begin op {p}: HFR {h}, {n} sterren",
            p = p0,
            h = here
                .hfr
                .map(|x| format!("{x:.2}"))
                .unwrap_or_else(|| "–".into()),
            n = here.stars
        ));
        let far = !here.valid(self.s.min_stars) || here.donut;
        let centre = if far && self.s.coarse {
            self.coarse(step, &here)?
        } else {
            p0
        };
        // V-curve
        self.phase(AfPhase::Sampling);
        let n = self.s.points.max(5) as i32;
        let half = (n - 1) / 2;
        let mut lo = centre - half * step;
        let mut hi = lo + (n - 1) * step;
        if lo < 0 {
            hi -= lo;
            lo = 0;
        }
        if hi > self.max_step {
            lo = (lo - (hi - self.max_step)).max(0);
            hi = self.max_step;
        }
        self.log(tr!(
            "V-curve: {n} standen van {a} tot {b}, stap {s}",
            n = n,
            a = lo,
            b = hi,
            s = step
        ));
        let list: Vec<i32> = (0..n).map(|i| self.clamp(lo + i * step)).collect();
        self.sample_positions(list)?;
        // minimum aan de rand: bijmeten
        for _ in 0..2 {
            let pts = self.fine_points();
            if pts.len() < 3 {
                break;
            }
            let ymin = pts.iter().map(|p| p.y).fold(f64::MAX, f64::min);
            let imin = pts.iter().position(|p| p.y == ymin).unwrap_or(0);
            let (first, last) = (pts[0], pts[pts.len() - 1]);
            let left_ok = imin >= 2 && first.y >= 1.25 * ymin;
            let right_ok = imin + 2 < pts.len() && last.y >= 1.25 * ymin;
            if left_ok && right_ok {
                break;
            }
            let k = (n / 2).max(2);
            let extra: Vec<i32> = if !left_ok {
                (1..=k).map(|i| first.x as i32 - i * step).collect()
            } else {
                (1..=k).map(|i| last.x as i32 + i * step).collect()
            };
            let extra: Vec<i32> = extra
                .into_iter()
                .filter(|p| *p >= 0 && *p <= self.max_step)
                .collect();
            if extra.is_empty() {
                return Err(Stop::Failed(
                    tr!("het minimum ligt buiten het bereik van de focuser").to_string(),
                ));
            }
            self.log(tr!(
                "Laagste punt aan de rand: {k} standen bijmeten",
                k = extra.len()
            ));
            self.sample_positions(extra)?;
        }
        // passen
        self.phase(AfPhase::Fitting);
        let pts = self.fine_points();
        let curve = vcurve::analyse(&pts, self.s.fit, self.s.min_r2, step as f64);
        (self.on)(&AfEvent::Fit(Box::new(curve.clone())));
        self.report.curve = Some(curve.clone());
        let invalid = self
            .report
            .points
            .iter()
            .filter(|p| !p.coarse && !p.valid(self.s.min_stars))
            .count();
        let Some(fit) = curve.chosen.clone() else {
            let why = if pts.len() < 5 && invalid > 0 {
                tr!(
                    "te weinig standen met genoeg sterren ({a} van {b}; wolken?)",
                    a = pts.len(),
                    b = pts.len() + invalid
                )
            } else {
                tr!("geen goede passing: {r}", r = curve.reason)
            };
            return Err(Stop::Failed(why));
        };
        let best = self.clamp(fit.best_x.round() as i32);
        self.report.best_position = Some(best);
        self.log(tr!(
            "Passing {k}: beste stand {b}, HFR {h}, R² {r}",
            k = fit.kind.label(),
            b = best,
            h = format!("{:.2}", fit.min_y),
            r = format!("{:.3}", fit.r2)
        ));
        self.phase(AfPhase::Moving);
        self.goto(best)?;
        if self.s.validate {
            self.phase(AfPhase::Validating);
            let v = self.sample(true)?;
            self.report.hfr_after = v.hfr.filter(|_| v.valid(self.s.min_stars));
            let tol = 1.0 + self.s.worse_tolerance_pct.max(0.0) / 100.0;
            match (self.report.hfr_before, self.report.hfr_after) {
                (_, None) => {
                    return Err(Stop::Failed(
                        tr!("geen sterren in de controleopname").to_string(),
                    ))
                }
                (Some(b), Some(a)) if a > b * tol => {
                    return Err(Stop::Failed(tr!(
                        "controle slechter dan bij het begin (HFR {a} tegen {b})",
                        a = format!("{a:.2}"),
                        b = format!("{b:.2}")
                    )));
                }
                (_, Some(a)) => {
                    if a > fit.min_y * 1.3 {
                        self.log(tr!(
                            "Let op: controle HFR {a} ligt ruim boven de passing ({m}); speling?",
                            a = format!("{a:.2}"),
                            m = format!("{:.2}", fit.min_y)
                        ));
                    }
                }
            }
        } else {
            self.report.hfr_after = Some(fit.min_y);
        }
        Ok(())
    }
}

fn better(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a < b * 0.97,
        (Some(_), None) => true,
        _ => false,
    }
}

/// Draai een autofocusrun. Blokkeert; `on` krijgt de voortgang (vanuit deze thread).
pub fn run(
    hub: &DeviceHub,
    req: &AutofocusRequest,
    cancel: &CancelToken,
    on: &dyn Fn(&AfEvent),
) -> AutofocusReport {
    let started = nachtwacht_core::clock::now();
    let snap = hub.snapshot();
    let s = req.settings.clone();
    let mut report = AutofocusReport {
        started,
        finished: started,
        outcome: AfOutcome::Failed(String::new()),
        start_position: 0,
        final_position: 0,
        best_position: None,
        hfr_before: None,
        hfr_after: None,
        points: Vec::new(),
        curve: None,
        step: 0,
        temperature_c: None,
        filter: None,
        filter_offset: 0,
        reference_position: None,
        backlash: s.backlash,
        approach: s.approach,
        exposure_s: s.exposure_s,
        source: req.source.clone(),
        log: Vec::new(),
    };
    let fail = |mut r: AutofocusReport, e: String| {
        hub.log(
            Some(DeviceKind::Focuser),
            EventLevel::Warn,
            tr!("Autofocus niet gestart: {e}", e = e.clone()),
        );
        r.outcome = AfOutcome::Failed(e);
        r.finished = nachtwacht_core::clock::now();
        r
    };
    let Some(foc) = snap.focuser.as_ref() else {
        return fail(report, tr!("geen focuser gekoppeld").to_string());
    };
    let (Some(fcaps), Some(fst)) = (foc.caps.clone(), foc.status.clone()) else {
        return fail(report, tr!("de focuser is niet verbonden").to_string());
    };
    if !fcaps.absolute {
        return fail(
            report,
            tr!("deze focuser kent geen absolute stand; autofocus kan dan niet").to_string(),
        );
    }
    let Some(ccaps) = snap.camera.as_ref().and_then(|c| c.caps.clone()) else {
        return fail(report, tr!("de camera is niet verbonden").to_string());
    };
    let um_step = s
        .microns_per_step
        .or(fcaps.step_size_um)
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0);
    let step = auto_step(&s, req.focal_mm, req.aperture_mm, ccaps.pixel_um.0, um_step);
    report.step = step;
    report.start_position = fst.position;
    report.final_position = fst.position;
    report.temperature_c = fst.temperature_c;
    // filter en focusverschil ten opzichte van het referentiefilter
    if let Some(ws) = snap.filter_wheel.as_ref().and_then(|w| w.status.clone()) {
        if let Some(i) = ws.position {
            report.filter = ws.names.get(i).cloned();
            let off = |k: usize| ws.focus_offsets.get(k).copied().unwrap_or(0);
            let r = s
                .reference_filter
                .as_ref()
                .and_then(|n| ws.names.iter().position(|x| x.eq_ignore_ascii_case(n)))
                .unwrap_or(0);
            report.filter_offset = off(i) - off(r);
        }
    }
    let max_step = if fcaps.max_step > 0 {
        fcaps.max_step
    } else {
        i32::MAX / 2
    };
    let mut r = Runner {
        hub,
        cancel: cancel.clone(),
        on,
        pos: fst.position,
        first_move: true,
        offset: 0,
        last_dir: 0,
        max_step,
        max_adu: ccaps.max_adu,
        deadline: Instant::now() + Duration::from_secs_f64(s.timeout_s.max(10.0)),
        ref_stars: None,
        opts: MetricOptions {
            max_stars: s.max_stars.max(1),
            ..MetricOptions::default()
        },
        s,
        report,
    };
    r.log(tr!(
        "Autofocus begint op {p} (stap {s}, {n} punten, {e} s per opname)",
        p = fst.position,
        s = step,
        n = r.s.points,
        e = r.s.exposure_s
    ));
    let res = r.run(step);
    let start = r.report.start_position;
    match res {
        Ok(()) => {
            r.report.outcome = AfOutcome::Success;
        }
        Err(stop) => {
            r.report.outcome = match stop {
                Stop::Cancelled => AfOutcome::Cancelled,
                Stop::Failed(e) => AfOutcome::Failed(e),
            };
            // terug naar het begin, ook na afbreken (met een eigen token)
            r.phase(AfPhase::Restoring);
            r.cancel = CancelToken::new();
            r.deadline = Instant::now() + Duration::from_secs(600);
            if r.goto(start).is_err() {
                r.log(tr!("Terug naar de beginstand {p} lukte niet", p = start));
            }
        }
    }
    r.report.final_position = r.pos;
    if let Some(b) = r.report.best_position {
        r.report.reference_position = Some(b - r.report.filter_offset);
    }
    r.report.finished = nachtwacht_core::clock::now();
    let text = r.report.summary();
    let level = if r.report.success() {
        EventLevel::Info
    } else {
        EventLevel::Warn
    };
    hub.log(Some(DeviceKind::Focuser), level, text.clone());
    r.report.log.push(text);
    r.phase(AfPhase::Done);
    r.report
}

/// Bijstellen voor de temperatuur: verschuif de focuser met `slope` stappen per °C sinds
/// `ref_temp_c`, in de naderrichting. Geeft de nieuwe stand. Blokkeert.
pub fn apply_temperature_shift(
    hub: &DeviceHub,
    settings: &FocusSettings,
    shift_steps: i32,
    cancel: &CancelToken,
) -> Result<i32, String> {
    let snap = hub.snapshot();
    let foc = snap
        .focuser
        .as_ref()
        .ok_or_else(|| tr!("geen focuser gekoppeld").to_string())?;
    let st = foc
        .status
        .clone()
        .ok_or_else(|| tr!("de focuser is niet verbonden").to_string())?;
    let max = foc.caps.as_ref().map(|c| c.max_step).unwrap_or(0);
    let max = if max > 0 { max } else { i32::MAX / 2 };
    let target = (st.position + shift_steps).clamp(0, max);
    let dir = settings.approach.sign();
    let b = settings.backlash.steps.max(0);
    let against = (target - st.position) * dir < 0;
    if against && b > 0 && settings.backlash.method != BacklashMethod::None {
        // ook bij vaste correctie: een kleine verschuiving tegen de naderrichting in
        // eindigt altijd met een beweging in de naderrichting (overschieten)
        hub.focus_move_and_wait((target - dir * b).clamp(0, max), MOVE_TIMEOUT, cancel)
            .map_err(|e| e.to_string())?;
    }
    hub.focus_move_and_wait(target, MOVE_TIMEOUT, cancel)
        .map_err(|e| e.to_string())?;
    Ok(target)
}
