//! Centreren: richten, opname, oplossen, bijsturen, tot het doel binnen de tolerantie in het
//! midden staat. Dit is wat het tabblad Apparatuur, `nightgazer-cli centreer` en straks de
//! sequencer en de meridian flip aanroepen: één blokkerende functie
//! ([`centre_on_target_and_wait`]) met een [`CancelToken`] en een [`CentreReport`] als
//! uitkomst (met het stappenlogboek).
//!
//! Werkwijze per poging:
//! 1. (alleen de eerste keer) geleidt PHD2, dan eerst het geleiden stoppen en dat melden;
//! 2. richten naar het doel (de hub weigert onder de veiligheidsgrens);
//! 3. wachten tot de montering uitgedempt is ([`SolveSettings::settle_s`]);
//! 4. opname en oplossen met de positie van de montering als hint;
//! 5. afstand tot het doel; binnen de tolerantie: klaar;
//! 6. bijsturen: sync op de opgeloste positie en opnieuw richten ([`CentreMethod::Sync`],
//!    standaard, zoals NINA), of naar een verschoven positie richten zonder sync
//!    ([`CentreMethod::Offset`]). Een montering die niet kan synchroniseren krijgt altijd de
//!    verschuiving. Een sync verder dan [`SolveSettings::sync_limit_deg`] wordt geweigerd: dan
//!    klopt er iets niet (tijd of plaats van de montering, of een verkeerde oplossing).

use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_devices::manager::{DeviceHub, EventLevel};
use nachtwacht_devices::phd2::{AppState, Guider};
use nachtwacht_devices::{DeviceKind, Exposure};
use nachtwacht_i18n::tr;

use crate::coords::{self, Offset};
use crate::service::{
    mount_j2000, CentreMethod, OpticsHint, SolveRecord, SolveService, SolveSettings,
};
use crate::{CancelToken, SolveError};

/// Soort stap in het logboek van centreren.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKind {
    GuidingStopped,
    Slew,
    Settle,
    Expose,
    Solve,
    Sync,
    Correct,
    Done,
    Failed,
}

/// Eén regel in het stappenlogboek.
#[derive(Debug, Clone, PartialEq)]
pub struct CentreStep {
    pub time: DateTime<Utc>,
    /// Poging (vanaf 1; 0 = voorbereiding).
    pub attempt: u32,
    pub kind: StepKind,
    /// Tekst voor de gebruiker, in de gekozen taal.
    pub text: String,
    pub warn: bool,
}

/// Eén opname met oplossing.
#[derive(Debug, Clone, PartialEq)]
pub struct CentreAttempt {
    pub n: u32,
    /// Opgelost midden, J2000, graden.
    pub solved: (f64, f64),
    /// Van het opgeloste midden naar het doel.
    pub offset: Offset,
    pub rotation_deg: f64,
    pub solve_s: f64,
    /// Hoe daarna bijgestuurd is (geen: klaar of laatste poging).
    pub corrected: Option<CentreMethod>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CentreOutcome {
    /// Het doel staat binnen de tolerantie in het midden.
    Centred,
    /// Alle pogingen gebruikt; de laatste afstand staat in de pogingen.
    NotWithinTolerance,
    Cancelled,
    /// Iets anders ging mis (richten geweigerd, geen sterren, sync geweigerd …); de tekst is
    /// voor de gebruiker.
    Failed(String),
}

/// Uitkomst van [`centre_on_target_and_wait`].
#[derive(Debug, Clone)]
pub struct CentreReport {
    /// Doel, J2000, graden.
    pub target: (f64, f64),
    pub outcome: CentreOutcome,
    pub attempts: Vec<CentreAttempt>,
    pub steps: Vec<CentreStep>,
    /// PHD2 geleidde en is eerst gestopt (de aanroeper start het geleiden zo nodig opnieuw).
    pub guiding_stopped: bool,
    /// De laatste oplossing (ook als centreren niet lukte).
    pub last: Option<Arc<SolveRecord>>,
    pub duration: Duration,
}

impl CentreReport {
    pub fn ok(&self) -> bool {
        self.outcome == CentreOutcome::Centred
    }

    /// Afstand tot het doel bij de laatste opname (″).
    pub fn final_error_arcsec(&self) -> Option<f64> {
        self.attempts.last().map(|a| a.offset.separation_arcsec)
    }

    /// Korte samenvatting voor een logregel of de CLI.
    pub fn summary(&self) -> String {
        let err = self
            .final_error_arcsec()
            .map(|e| format!("{e:.1}"))
            .unwrap_or_else(|| "–".into());
        match &self.outcome {
            CentreOutcome::Centred => tr!(
                "Gecentreerd na {n} opname(s): {e}″ van het doel.",
                n = self.attempts.len(),
                e = err
            ),
            CentreOutcome::NotWithinTolerance => tr!(
                "Niet binnen de tolerantie na {n} opname(s): nog {e}″ van het doel.",
                n = self.attempts.len(),
                e = err
            ),
            CentreOutcome::Cancelled => tr!("Centreren afgebroken.").to_string(),
            CentreOutcome::Failed(t) => tr!("Centreren mislukt: {t}", t = t),
        }
    }
}

/// Wordt aangeroepen bij elke nieuwe stap (vanuit de thread die centreert).
pub type StepFn = Arc<dyn Fn(&CentreStep) + Send + Sync>;

/// Alles wat centreren nodig heeft naast doel en hub.
#[derive(Clone)]
pub struct CentreOptions {
    pub settings: SolveSettings,
    pub optics: OpticsHint,
    /// Versterking en offset van de oplosopname (belichting en binning komen uit
    /// `settings`).
    pub gain: Option<i32>,
    pub offset: Option<i32>,
    /// Geleiden met PHD2: wordt eerst gestopt als hij geleidt.
    pub guider: Option<Arc<Guider>>,
    pub on_step: Option<StepFn>,
    /// Langste duur van één richtbeweging.
    pub slew_timeout: Duration,
}

impl CentreOptions {
    pub fn new(settings: SolveSettings, optics: OpticsHint) -> Self {
        Self {
            settings,
            optics,
            gain: None,
            offset: None,
            guider: None,
            on_step: None,
            slew_timeout: Duration::from_secs(600),
        }
    }

    fn exposure(&self) -> Exposure {
        Exposure {
            seconds: self.settings.exposure_s,
            light: true,
            bin: self.settings.bin.max(1),
            gain: self.gain,
            offset: self.offset,
            subframe: None,
        }
    }
}

/// Geleidt PHD2 nu (of kalibreert of zoekt hij)? Zonder verbinding: nee.
/// Een hoek in boogseconden leesbaar: onder 2′ in ″, daarboven in ′, boven 2° in °.
pub fn arc(arcsec: f64, sign: bool) -> String {
    let a = arcsec.abs();
    let (v, unit) = if a >= 7200.0 {
        (arcsec / 3600.0, "°")
    } else if a >= 120.0 {
        (arcsec / 60.0, "′")
    } else {
        (arcsec, "″")
    };
    if sign {
        format!("{v:+.1}{unit}")
    } else {
        format!("{v:.1}{unit}")
    }
}

pub fn guider_active(g: &Guider) -> bool {
    let st = g.client().status();
    st.connected()
        && matches!(
            st.state,
            AppState::Guiding | AppState::Calibrating | AppState::LostLock | AppState::Paused
        )
}

struct Run<'a> {
    hub: &'a DeviceHub,
    opts: &'a CentreOptions,
    steps: Vec<CentreStep>,
}

impl Run<'_> {
    fn step(&mut self, attempt: u32, kind: StepKind, text: String) {
        let warn = matches!(kind, StepKind::Failed | StepKind::GuidingStopped);
        let s = CentreStep {
            time: nachtwacht_core::clock::now(),
            attempt,
            kind,
            text,
            warn,
        };
        self.hub.log(
            Some(DeviceKind::Mount),
            if warn {
                EventLevel::Warn
            } else {
                EventLevel::Info
            },
            tr!("Centreren: {t}", t = s.text),
        );
        if let Some(f) = &self.opts.on_step {
            f(&s);
        }
        self.steps.push(s);
    }
}

fn sleep_cancellable(d: Duration, cancel: &CancelToken) -> bool {
    let end = Instant::now() + d;
    while Instant::now() < end {
        if cancel.is_cancelled() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20).min(end - Instant::now()));
    }
    !cancel.is_cancelled()
}

/// Richtpunt voor een verschoven correctie: de montering wees naar `mount` en het beeld stond
/// op `solved`; om `target` in het midden te krijgen richt je op `mount + (target − solved)`.
/// Verschillen in RA en Dec (niet op de hemelbol): zo valt een vaste indexfout van de assen
/// precies weg, ook dicht bij de pool. Dec wordt binnen ±90° gehouden.
pub fn offset_aim(mount: (f64, f64), solved: (f64, f64), target: (f64, f64)) -> (f64, f64) {
    let d_ra = (target.0 - solved.0 + 540.0).rem_euclid(360.0) - 180.0;
    let d_dec = target.1 - solved.1;
    let ra = (mount.0 + d_ra).rem_euclid(360.0);
    let dec = (mount.1 + d_dec).clamp(-89.999, 89.999);
    (ra, dec)
}

/// Richt op een doel (J2000, graden) en centreer het binnen
/// [`SolveSettings::centre_tolerance_arcsec`] met hoogstens
/// [`SolveSettings::centre_attempts`] opnames. Blokkeert tot het klaar, mislukt of
/// afgebroken is; afbreken stopt de montering of breekt de opname af. Houdt zich aan de
/// veiligheidsgrenzen van de hub (richten onder de grens wordt geweigerd).
pub fn centre_on_target_and_wait(
    hub: &DeviceHub,
    service: &SolveService,
    target: (f64, f64),
    opts: &CentreOptions,
    cancel: &CancelToken,
) -> CentreReport {
    let t0 = Instant::now();
    let mut run = Run {
        hub,
        opts,
        steps: Vec::new(),
    };
    let mut attempts: Vec<CentreAttempt> = Vec::new();
    let mut last: Option<Arc<SolveRecord>> = None;
    let mut guiding_stopped = false;
    let outcome = centre_loop(
        &mut run,
        service,
        target,
        cancel,
        &mut attempts,
        &mut last,
        &mut guiding_stopped,
    );
    let outcome = match outcome {
        Ok(o) => o,
        Err(e) => e,
    };
    let report = CentreReport {
        target,
        outcome,
        attempts,
        steps: Vec::new(),
        guiding_stopped,
        last,
        duration: t0.elapsed(),
    };
    let n = report.attempts.len() as u32;
    let kind = if report.ok() {
        StepKind::Done
    } else {
        StepKind::Failed
    };
    run.step(n, kind, report.summary());
    CentreReport {
        steps: run.steps,
        ..report
    }
}

fn centre_loop(
    run: &mut Run,
    service: &SolveService,
    target: (f64, f64),
    cancel: &CancelToken,
    attempts: &mut Vec<CentreAttempt>,
    last: &mut Option<Arc<SolveRecord>>,
    guiding_stopped: &mut bool,
) -> Result<CentreOutcome, CentreOutcome> {
    let hub = run.hub;
    let opts = run.opts;
    let s = &opts.settings;
    let fail = |e: String| CentreOutcome::Failed(e);
    let check_cancel = || {
        if cancel.is_cancelled() {
            Err(CentreOutcome::Cancelled)
        } else {
            Ok(())
        }
    };
    let dev_err = |e: nachtwacht_devices::DeviceError| {
        if cancel.is_cancelled() {
            CentreOutcome::Cancelled
        } else {
            CentreOutcome::Failed(e.to_string())
        }
    };
    // voorwaarden
    let snap = hub.snapshot();
    let Some(mv) = snap.mount.as_ref().filter(|m| m.status.is_some()) else {
        return Err(fail(tr!("geen montering verbonden.").to_string()));
    };
    if snap.camera.is_none() {
        return Err(fail(tr!("geen camera verbonden.").to_string()));
    }
    if mv.status.as_ref().is_some_and(|s| s.parked) {
        return Err(fail(
            tr!("de montering is geparkeerd. Ontparkeer eerst.").to_string(),
        ));
    }
    let can_sync = mv.caps.as_ref().is_none_or(|c| c.can_sync);
    let method = if can_sync {
        s.centre_method
    } else {
        CentreMethod::Offset
    };
    // geleiden eerst stoppen
    if let Some(g) = &opts.guider {
        if guider_active(g) {
            g.stop_and_wait(Duration::from_secs(30), cancel)
                .map_err(&dev_err)?;
            *guiding_stopped = true;
            run.step(
                0,
                StepKind::GuidingStopped,
                tr!("PHD2 geleidde; het geleiden is gestopt (start het daarna zelf opnieuw).")
                    .to_string(),
            );
        }
    }
    check_cancel()?;
    let mut aim = target;
    run.step(
        1,
        StepKind::Slew,
        tr!(
            "richten naar RA {ra}, Dec {dec} (J2000).",
            ra = nachtwacht_devices::manager::fmt_ra(aim.0 / 15.0),
            dec = nachtwacht_devices::manager::fmt_dec(aim.1)
        ),
    );
    hub.slew_and_wait(aim.0 / 15.0, aim.1, opts.slew_timeout, cancel)
        .map_err(&dev_err)?;
    let max = s.centre_attempts.max(1);
    for n in 1..=max {
        if s.settle_s > 0.0 {
            run.step(
                n,
                StepKind::Settle,
                tr!(
                    "{s} s wachten tot de montering stil staat.",
                    s = format!("{:.0}", s.settle_s)
                ),
            );
            if !sleep_cancellable(Duration::from_secs_f64(s.settle_s), cancel) {
                return Err(CentreOutcome::Cancelled);
            }
        }
        let e = opts.exposure();
        run.step(
            n,
            StepKind::Expose,
            tr!(
                "opname {n} van {max}: {s} s belichten.",
                n = n,
                max = max,
                s = format!("{}", e.seconds)
            ),
        );
        let frame = hub.expose_and_wait(e, cancel).map_err(&dev_err)?;
        check_cancel()?;
        // positie van de montering tijdens de opname
        let mount = hub
            .snapshot()
            .mount
            .and_then(|m| m.status)
            .map(|st| mount_j2000(&st, frame.start));
        let sopts = s.solve_options(cancel, None);
        let rec = match service.solve_frame(&frame, mount, &opts.optics, s, &sopts) {
            Ok(r) => r,
            Err(SolveError::Cancelled) => return Err(CentreOutcome::Cancelled),
            Err(e) => return Err(fail(e.to_string())),
        };
        *last = Some(rec.clone());
        let sol = &rec.solution;
        let off = coords::offset((sol.ra_deg, sol.dec_deg), target);
        run.step(
            n,
            StepKind::Solve,
            tr!(
                "opgelost in {t} s: {d} van het doel ({e} oost, {no} noord), draaiing {r}°.",
                t = format!("{:.1}", rec.duration.as_secs_f64()),
                d = arc(off.separation_arcsec, false),
                e = arc(off.east_arcsec, true),
                no = arc(off.north_arcsec, true),
                r = format!("{:.1}", sol.rotation_deg)
            ),
        );
        let mut att = CentreAttempt {
            n,
            solved: (sol.ra_deg, sol.dec_deg),
            offset: off,
            rotation_deg: sol.rotation_deg,
            solve_s: rec.duration.as_secs_f64(),
            corrected: None,
        };
        if off.separation_arcsec <= s.centre_tolerance_arcsec {
            attempts.push(att);
            return Ok(CentreOutcome::Centred);
        }
        if n == max {
            attempts.push(att);
            return Ok(CentreOutcome::NotWithinTolerance);
        }
        check_cancel()?;
        // bijsturen
        let Some(m) = mount else {
            attempts.push(att);
            return Err(fail(tr!("positie van de montering onbekend.").to_string()));
        };
        let miss = coords::separation_deg(m.0, m.1, sol.ra_deg, sol.dec_deg);
        if miss > s.sync_limit_deg {
            attempts.push(att);
            return Err(fail(tr!(
                "het beeld staat {a}° van waar de montering denkt te staan (grens {b}°). Controleer tijd en plaats in de montering.",
                a = format!("{miss:.1}"),
                b = format!("{:.1}", s.sync_limit_deg)
            )));
        }
        att.corrected = Some(method);
        attempts.push(att);
        match method {
            CentreMethod::Sync => {
                run.step(
                    n,
                    StepKind::Sync,
                    tr!(
                        "sync op de opgeloste positie ({a}′ van de montering).",
                        a = format!("{:.1}", miss * 60.0)
                    ),
                );
                hub.sync_and_wait(sol.ra_deg / 15.0, sol.dec_deg, Duration::from_secs(30))
                    .map_err(&dev_err)?;
                aim = target;
            }
            CentreMethod::Offset => {
                aim = offset_aim(m, (sol.ra_deg, sol.dec_deg), target);
            }
        }
        check_cancel()?;
        run.step(
            n + 1,
            StepKind::Correct,
            tr!(
                "opnieuw richten naar RA {ra}, Dec {dec}.",
                ra = nachtwacht_devices::manager::fmt_ra(aim.0 / 15.0),
                dec = nachtwacht_devices::manager::fmt_dec(aim.1)
            ),
        );
        hub.slew_and_wait(aim.0 / 15.0, aim.1, opts.slew_timeout, cancel)
            .map_err(&dev_err)?;
    }
    Ok(CentreOutcome::NotWithinTolerance)
}

#[cfg(test)]
mod tests {
    use super::arc;

    #[test]
    fn angles_read_in_the_right_unit() {
        assert_eq!(arc(12.34, false), "12.3″");
        assert_eq!(arc(-0.04, true), "-0.0″");
        assert_eq!(arc(2453.4, true), "+40.9′");
        assert_eq!(arc(9000.0, false), "2.5°");
    }
}
