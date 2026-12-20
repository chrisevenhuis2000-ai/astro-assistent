//! Scherpstellen tijdens de nacht: de triggers, de autofocusrun (of de vraag om handmatig
//! scherp te stellen) en de temperatuurcorrectie tussen opnames.
//!
//! Triggers (zie [`AutofocusPlan`]): begin van een doel (na richten en centreren, vóór het
//! geleiden), na de meridian flip (idem), elke N lights, elke N minuten, een
//! temperatuurverandering van de focuser, en een HFR die een percentage boven de beste mediaan
//! van dit veld ligt (mediaan van de laatste paar lights, zodat één wazige opname door een
//! windvlaag niets doet). Een filterwissel als trigger is er voor later.
//!
//! Zonder motorfocuser met absolute stand worden dezelfde triggers een vraag aan de gebruiker.

use std::collections::VecDeque;

use chrono::{DateTime, Utc};
use nachtwacht_devices::focus::{
    self, AfEvent, AfOutcome, AutofocusReport, AutofocusRequest, FocusHistory,
};
use nachtwacht_i18n::tr;

use super::{lock, AfLive, EventKind, FieldState, Flow, Halt, Level, RunState, Runner, Step};
use crate::model::{AutofocusPlan, CaptureSet, OnFailure};

/// Wat de triggers per veld bijhouden.
#[derive(Debug, Clone, Default)]
pub(super) struct AfTrack {
    /// Lights sinds de vorige run (of het begin).
    lights_since: u32,
    last_time: Option<DateTime<Utc>>,
    last_temp: Option<f64>,
    last_filter: Option<String>,
    /// HFR van de laatste lights (camerapixels).
    recent: VecDeque<f64>,
    /// Beste mediaan van `recent` sinds de vorige run.
    best: Option<f64>,
    /// Temperatuur waarbij de focuser voor het laatst (bij)gesteld is.
    comp_temp: Option<f64>,
}

fn median(v: &VecDeque<f64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    let mut s: Vec<f64> = v.iter().copied().collect();
    s.sort_by(f64::total_cmp);
    let m = s.len() / 2;
    Some(if s.len().is_multiple_of(2) {
        (s[m - 1] + s[m]) / 2.0
    } else {
        s[m]
    })
}

impl Runner<'_> {
    fn af_plan(&self) -> AutofocusPlan {
        self.plan.options.autofocus.clone()
    }

    /// Een motorfocuser met absolute stand, verbonden.
    fn motor_focuser(&self) -> bool {
        self.rig
            .hub
            .snapshot()
            .focuser
            .and_then(|f| f.caps)
            .is_some_and(|c| c.absolute)
    }

    fn focuser_temp(&self) -> Option<f64> {
        self.rig
            .hub
            .snapshot()
            .focuser
            .and_then(|f| f.status)
            .and_then(|s| s.temperature_c)
    }

    /// Na elke bewaarde light: HFR bijhouden voor de trigger.
    pub(super) fn note_focus_hfr(&mut self, fs: &mut FieldState, hfr: Option<f64>) {
        let k = self.plan.options.autofocus.hfr_median_of.max(1) as usize;
        let t = &mut fs.af;
        t.lights_since += 1;
        if let Some(h) = hfr.filter(|h| h.is_finite() && *h > 0.0) {
            t.recent.push_back(h);
            while t.recent.len() > k {
                t.recent.pop_front();
            }
            if t.recent.len() == k {
                let m = median(&t.recent).unwrap_or(h);
                if t.best.is_none_or(|b| m < b) {
                    t.best = Some(m);
                }
            }
        }
        let shown = t.best.zip(median(&t.recent));
        self.snap(|s| s.focus_hfr = shown);
    }

    pub(super) fn autofocus_at_start(&mut self, fs: &mut FieldState) -> Flow {
        let p = self.af_plan();
        if p.enabled && p.at_target_start {
            self.run_autofocus(tr!("begin van het doel").to_string(), fs)?;
        } else {
            self.reset_track(fs);
        }
        Ok(())
    }

    pub(super) fn autofocus_after_flip(&mut self, fs: &mut FieldState) -> Flow {
        let p = self.af_plan();
        if p.enabled && p.after_flip {
            self.run_autofocus(tr!("na de meridian flip").to_string(), fs)?;
        }
        Ok(())
    }

    /// Tussen opnames: een trigger? Anders misschien de temperatuurcorrectie.
    pub(super) fn autofocus_if_due(&mut self, set: &CaptureSet, fs: &mut FieldState) -> Flow {
        let p = self.af_plan();
        if p.enabled {
            if let Some(reason) = self.af_reason(&p, set, fs) {
                fs.af.last_filter = set.filter.clone();
                return self.run_autofocus(reason, fs);
            }
        }
        if fs.af.last_filter.is_none() {
            fs.af.last_filter = set.filter.clone();
        }
        if p.temp_compensation {
            self.temperature_compensation(fs)?;
        }
        Ok(())
    }

    /// De eerste trigger die geldt, als tekst.
    fn af_reason(&self, p: &AutofocusPlan, set: &CaptureSet, fs: &FieldState) -> Option<String> {
        let t = &fs.af;
        if let Some(n) = p.every_frames.filter(|n| *n > 0) {
            if t.lights_since >= n {
                return Some(tr!("{n} opnames sinds de vorige keer", n = t.lights_since));
            }
        }
        if let Some(m) = p.every_minutes.filter(|m| *m > 0.0) {
            if let Some(last) = t.last_time {
                let min = (self.now() - last).num_seconds() as f64 / 60.0;
                if min >= m {
                    return Some(tr!(
                        "{m} minuten sinds de vorige keer",
                        m = format!("{min:.0}")
                    ));
                }
            }
        }
        if let Some(d) = p.temp_delta_c.filter(|d| *d > 0.0) {
            if let (Some(a), Some(b)) = (t.last_temp, self.focuser_temp()) {
                if (b - a).abs() >= d {
                    return Some(tr!(
                        "temperatuur {a} → {b} °C",
                        a = format!("{a:.1}"),
                        b = format!("{b:.1}")
                    ));
                }
            }
        }
        if let Some(pct) = p.hfr_rise_pct.filter(|p| *p > 0.0) {
            let k = p.hfr_median_of.max(1) as usize;
            if let (Some(best), true) = (t.best, t.recent.len() >= k) {
                let now = median(&t.recent).unwrap_or(best);
                let rise = (now / best - 1.0) * 100.0;
                if rise >= pct {
                    return Some(tr!(
                        "HFR {a} → {b} px (+{p} %)",
                        a = format!("{best:.2}"),
                        b = format!("{now:.2}"),
                        p = format!("{rise:.0}")
                    ));
                }
            }
        }
        if p.on_filter_change {
            if let (Some(a), Some(b)) = (&t.last_filter, &set.filter) {
                if !a.eq_ignore_ascii_case(b) {
                    return Some(tr!("filter {a} → {b}", a = a.clone(), b = b.clone()));
                }
            }
        }
        None
    }

    /// Opnieuw beginnen met tellen (na een run of een vraag).
    fn reset_track(&self, fs: &mut FieldState) {
        let temp = self.focuser_temp();
        let t = &mut fs.af;
        t.lights_since = 0;
        t.last_time = Some(self.now());
        t.last_temp = temp;
        t.recent.clear();
        t.best = None;
        t.comp_temp = temp;
        self.snap(|s| s.focus_hfr = None);
    }

    /// Scherpstellen: met een motorfocuser een autofocusrun, anders een vraag.
    fn run_autofocus(&mut self, reason: String, fs: &mut FieldState) -> Flow {
        let p = self.af_plan();
        if !self.motor_focuser() {
            let text = tr!(
                "Stel opnieuw scherp ({r}) en bevestig. Apparatuur › Scherpstellen helpt (HFR en Bahtinov).",
                r = reason.clone()
            );
            let done = self.ask(text, p.manual_wait_min)?;
            if done {
                self.info(tr!("Handmatig scherpgesteld ({r})", r = reason));
            }
            self.reset_track(fs);
            return Ok(());
        }
        let prev = lock(&self.sh.inner).snap.state;
        self.set_state(RunState::Autofocus);
        self.started(Step::Autofocus, tr!("Autofocus: {r}", r = reason.clone()));
        let paused = fs.guiding && p.pause_guiding;
        if paused {
            if let Some(g) = &self.rig.guider {
                if let Err(e) = g.pause(false) {
                    self.warn(tr!("PHD2 pauzeren lukte niet: {e}", e = e.to_string()));
                }
            }
        }
        self.snap(|s| {
            s.autofocus = Some(AfLive {
                reason: reason.clone(),
                ..AfLive::default()
            })
        });
        let req = AutofocusRequest {
            settings: self.rig.focus.clone(),
            focal_mm: self.rig.focus_optics.0,
            aperture_mm: self.rig.focus_optics.1,
            source: "sequentie".into(),
        };
        let hub = self.rig.hub.clone();
        let sh = self.sh;
        let report: AutofocusReport = self.blocking(
            |_| 1.0,
            move |tok| {
                let on = |e: &AfEvent| {
                    let mut g = lock(&sh.inner);
                    let Some(live) = g.snap.autofocus.as_mut() else {
                        return;
                    };
                    match e {
                        AfEvent::Phase(ph) => live.phase = ph.label().to_string(),
                        AfEvent::Point(pt) if !pt.coarse => live.points.push((pt.position, pt.hfr)),
                        AfEvent::Fit(c) => live.curve = Some((**c).clone()),
                        _ => {}
                    }
                };
                focus::autofocus::run(&hub, &req, tok, &on)
            },
        );
        if paused {
            if let Some(g) = &self.rig.guider {
                let _ = g.resume();
            }
        }
        // geschiedenis (ook mislukte runs: die tellen niet mee voor de helling)
        if let Some(path) = &self.rig.focus_history {
            if report.outcome != AfOutcome::Cancelled {
                if let Err(e) = FocusHistory::append(path, report.history_entry()) {
                    self.warn(tr!(
                        "Autofocusgeschiedenis bewaren mislukt: {e}",
                        e = e.to_string()
                    ));
                }
            }
        }
        let text = report.summary();
        let ok = report.success();
        let outcome = report.outcome.clone();
        self.snap(|s| {
            s.autofocus = None;
            s.autofocus_runs.push(report.clone());
            if s.autofocus_runs.len() > 100 {
                s.autofocus_runs.remove(0);
            }
        });
        self.say(
            if ok { Level::Info } else { Level::Warn },
            EventKind::Autofocus(Box::new(report)),
            text.clone(),
        );
        self.reset_track(fs);
        self.set_state(prev);
        // stop nu / doel overslaan tijdens de run
        self.control(false)?;
        match outcome {
            AfOutcome::Success => {
                self.finished(Step::Autofocus, text);
                Ok(())
            }
            AfOutcome::Cancelled => Ok(()),
            AfOutcome::Failed(e) => {
                self.failed(Step::Autofocus, p.on_failure.label(), text);
                match p.on_failure {
                    OnFailure::Continue => Ok(()),
                    OnFailure::SkipTarget => Err(Halt::Skip(tr!("autofocus: {e}", e = e))),
                    OnFailure::AbortNight => Err(Halt::Abort(tr!("autofocus: {e}", e = e))),
                }
            }
        }
    }

    /// De helling (stappen per °C): vast ingesteld, anders geleerd uit de geschiedenis.
    fn temp_slope(&self) -> Option<f64> {
        if let Some(s) = self.rig.focus.temp_comp.slope {
            return Some(s);
        }
        let path = self.rig.focus_history.as_ref()?;
        FocusHistory::load(path).slope().map(|s| s.steps_per_c)
    }

    /// Tussen opnames: de focuser met de helling meeschuiven als de temperatuur genoeg
    /// veranderde sinds de laatste stand.
    fn temperature_compensation(&mut self, fs: &mut FieldState) -> Flow {
        if !self.motor_focuser() {
            return Ok(());
        }
        let Some(now_t) = self.focuser_temp() else {
            return Ok(());
        };
        let Some(ref_t) = fs.af.comp_temp else {
            fs.af.comp_temp = Some(now_t);
            return Ok(());
        };
        let thr = self.rig.focus.temp_comp.threshold_c.max(0.1);
        if (now_t - ref_t).abs() < thr {
            return Ok(());
        }
        let Some(slope) = self.temp_slope() else {
            return Ok(());
        };
        let shift = (slope * (now_t - ref_t)).round() as i32;
        fs.af.comp_temp = Some(now_t);
        if shift == 0 {
            return Ok(());
        }
        let hub = self.rig.hub.clone();
        let settings = self.rig.focus.clone();
        let r = self.blocking(
            |_| 1.0,
            move |tok| focus::apply_temperature_shift(&hub, &settings, shift, tok),
        );
        self.control(false)?;
        match r {
            Ok(p) => self.say(
                Level::Info,
                EventKind::StepFinished(Step::FocusCompensation),
                tr!(
                    "Focus bijgesteld voor de temperatuur ({a} → {b} °C): {s} stappen, nu {p}",
                    a = format!("{ref_t:.1}"),
                    b = format!("{now_t:.1}"),
                    s = format!("{shift:+}"),
                    p = p
                ),
            ),
            Err(e) => self.failed(
                Step::FocusCompensation,
                tr!("doorgaan"),
                tr!("Focus bijstellen voor de temperatuur mislukt: {e}", e = e),
            ),
        }
        Ok(())
    }
}
