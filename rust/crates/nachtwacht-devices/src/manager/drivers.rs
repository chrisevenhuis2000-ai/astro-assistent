//! Per soort apparaat: hoe opdrachten uitgevoerd worden en wanneer ze klaar zijn, en wat er
//! bij elke statusvraag gecontroleerd wordt (veiligheid van de montering, voortgang van een
//! belichting).

use std::sync::Arc;
use std::time::Duration;

use nachtwacht_core::ephem::{self, Equatorial};
use nachtwacht_i18n::tr;

use super::worker::{
    answer, lock, CameraCmd, Cmd, Ctx, Driver, FocuserCmd, Job, MountCmd, PanelCmd, Reply,
    RotatorCmd, SETTLE,
};
use super::{fmt_dec, fmt_ra, j2000_to_jnow, jnow_to_j2000, Activity, EventLevel, HubOptions};
use crate::{
    angle_diff, Axis, Camera, CameraState, CameraStatus, CoverState, Device, DeviceError, Equinox,
    Exposure, FilterWheel, FlatPanel, FlatPanelStatus, Focuser, FocuserStatus, LightState, Mount,
    MountStatus, Result, Rotator,
};

// ───────────────────────────── Montering ─────────────────────────────

#[derive(Debug, Clone, Copy)]
pub(super) enum MountJob {
    Slew(f64, f64),
    Park,
    Home,
}

pub(super) struct MountDriver {
    pub(super) dev: Box<dyn Mount>,
    pub(super) last: Option<MountStatus>,
    pub(super) job: Option<Job<MountJob>>,
    pub(super) nudging: bool,
    /// Wij zetten het volgen zelf uit: geen waarschuwing bij de volgende statusvraag.
    pub(super) quiet_tracking: bool,
}

impl MountDriver {
    fn finish(&mut self, r: Result<()>, cx: &Ctx) {
        // eerst de toestand, dan pas het antwoord: wie op het antwoord wacht en meteen de
        // momentopname leest, mag daar geen "bezig" meer zien
        let job = self.job.take();
        cx.activity(if self.nudging {
            Activity::MovingAxis
        } else {
            Activity::Idle
        });
        if let Some(j) = job {
            answer(j.reply, r.map(|_| None));
        }
    }

    fn fresh_status(&mut self, cx: &Ctx) -> Result<MountStatus> {
        let st = self.dev.status()?;
        let s2 = st.clone();
        cx.with(|h| {
            if let Some(v) = h.mount.as_mut() {
                v.status = Some(s2);
            }
        });
        Ok(st)
    }

    fn native_from_j2000(&mut self, ra_h: f64, dec: f64, cx: &Ctx) -> Result<(f64, f64)> {
        let eq = match &self.last {
            Some(s) => s.equinox,
            None => self.fresh_status(cx)?.equinox,
        };
        Ok(if eq == Equinox::J2000 {
            (ra_h, dec)
        } else {
            j2000_to_jnow(ra_h, dec, cx.now())
        })
    }

    fn start_slew(
        &mut self,
        ra_h: f64,
        dec: f64,
        reply: &mut Option<Reply>,
        cx: &Ctx,
    ) -> Result<()> {
        let st = self.fresh_status(cx)?;
        if st.parked {
            return Err(DeviceError::Invalid(
                tr!("Richten kan niet: de montering is geparkeerd. Ontparkeer eerst.").to_string(),
            ));
        }
        let now = cx.now();
        let (ra_now, dec_now) = if st.equinox == Equinox::J2000 {
            j2000_to_jnow(ra_h, dec, now)
        } else {
            (ra_h, dec)
        };
        if let Err((alt, lim)) = cx.safety().check(ra_now, dec_now, now) {
            return Err(DeviceError::Safety(tr!(
                "Richten geweigerd: het doel staat op {alt}°, onder de grens van {lim}°",
                alt = format!("{alt:.1}"),
                lim = format!("{lim:.1}")
            )));
        }
        self.dev.slew_to(ra_h, dec)?;
        self.nudging = false;
        if let Some(j) = self.job.take() {
            answer(
                j.reply,
                Err(DeviceError::Cancelled(
                    tr!("Vervangen door een nieuwe opdracht").to_string(),
                )),
            );
        }
        self.job = Some(Job::new(MountJob::Slew(ra_h, dec), reply.take()));
        cx.activity(Activity::Slewing { ra_h, dec_deg: dec });
        cx.info(tr!(
            "Richten naar RA {ra}, Dec {dec}",
            ra = fmt_ra(ra_h),
            dec = fmt_dec(dec)
        ));
        Ok(())
    }

    fn start_job(&mut self, what: MountJob, reply: &mut Option<Reply>, cx: &Ctx) {
        self.nudging = false;
        self.quiet_tracking = true;
        if let Some(j) = self.job.take() {
            answer(
                j.reply,
                Err(DeviceError::Cancelled(
                    tr!("Vervangen door een nieuwe opdracht").to_string(),
                )),
            );
        }
        self.job = Some(Job::new(what, reply.take()));
        let (a, text) = match what {
            MountJob::Park => (Activity::Parking, tr!("Parkeren…")),
            MountJob::Home => (Activity::Homing, tr!("Naar de thuisstand…")),
            MountJob::Slew(ra_h, dec_deg) => (Activity::Slewing { ra_h, dec_deg }, tr!("Richten…")),
        };
        cx.activity(a);
        cx.info(text.to_string());
    }

    fn exec(&mut self, c: MountCmd, reply: &mut Option<Reply>, cx: &Ctx) -> Result<()> {
        match c {
            MountCmd::SlewJ2000(ra, dec) => {
                let (r, d) = self.native_from_j2000(ra, dec, cx)?;
                self.start_slew(r, d, reply, cx)
            }
            MountCmd::SlewNative(ra, dec) => self.start_slew(ra, dec, reply, cx),
            MountCmd::SyncJ2000(ra, dec) => {
                let (r, d) = self.native_from_j2000(ra, dec, cx)?;
                self.dev.sync_to(r, d)?;
                cx.info(tr!(
                    "Gesynchroniseerd op RA {ra}, Dec {dec} (J2000)",
                    ra = fmt_ra(ra),
                    dec = fmt_dec(dec)
                ));
                Ok(())
            }
            MountCmd::SyncNative(ra, dec) => {
                self.dev.sync_to(ra, dec)?;
                cx.info(tr!(
                    "Gesynchroniseerd op RA {ra}, Dec {dec}",
                    ra = fmt_ra(ra),
                    dec = fmt_dec(dec)
                ));
                Ok(())
            }
            MountCmd::Stop => {
                let r = self.dev.abort_slew();
                self.nudging = false;
                // eerst de toestand, dan pas het antwoord (zie `finish`): anders staat er na
                // het stoppen nog even "richt". Mislukt de vraag, dan meldt de volgende poll het
                let _ = self.fresh_status(cx);
                cx.activity(Activity::Idle);
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(tr!("Gestopt").to_string())),
                    );
                }
                cx.log(EventLevel::Warn, tr!("Montering gestopt").to_string());
                r
            }
            MountCmd::SetTracking(on) => {
                self.dev.set_tracking(on)?;
                self.quiet_tracking = true;
                cx.info(
                    if on {
                        tr!("Volgen aan")
                    } else {
                        tr!("Volgen uit")
                    }
                    .to_string(),
                );
                Ok(())
            }
            MountCmd::SetTrackingRate(rate) => {
                self.dev.set_tracking_rate(rate)?;
                cx.info(tr!("Volgsnelheid: {rate}", rate = format!("{rate:?}")));
                Ok(())
            }
            MountCmd::Park => {
                self.dev.park()?;
                self.start_job(MountJob::Park, reply, cx);
                Ok(())
            }
            MountCmd::Unpark => {
                self.dev.unpark()?;
                cx.info(tr!("Ontparkeerd").to_string());
                Ok(())
            }
            MountCmd::FindHome => {
                self.dev.find_home()?;
                self.start_job(MountJob::Home, reply, cx);
                Ok(())
            }
            MountCmd::Nudge(axis, rate) => {
                self.dev.move_axis(axis, rate)?;
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(
                            tr!("Vervangen door een nieuwe opdracht").to_string(),
                        )),
                    );
                }
                self.nudging = rate != 0.0;
                cx.activity(if self.nudging {
                    Activity::MovingAxis
                } else {
                    Activity::Idle
                });
                let axis = match axis {
                    Axis::Ra => "RA",
                    Axis::Dec => "Dec",
                };
                cx.info(tr!(
                    "Handmatig bewegen: {axis} met {rate}°/s",
                    axis = axis,
                    rate = format!("{rate:.3}")
                ));
                Ok(())
            }
            MountCmd::NudgeStop => {
                let r1 = self.dev.move_axis(Axis::Ra, 0.0);
                let r2 = self.dev.move_axis(Axis::Dec, 0.0);
                self.nudging = false;
                if self.job.is_none() {
                    cx.activity(Activity::Idle);
                }
                cx.info(tr!("Handmatig bewegen gestopt").to_string());
                r1.and(r2)
            }
            MountCmd::PulseGuide(dir, ms) => self.dev.pulse_guide(dir, ms),
            MountCmd::TimeSite(t, lat, lon, elev) => {
                self.dev.set_utc(t)?;
                self.dev.set_site(lat, lon, elev)?;
                cx.info(tr!("Tijd en plaats naar de montering gestuurd").to_string());
                Ok(())
            }
        }
    }

    fn safety_stop(&mut self, alt: f64, lim: f64, cx: &Ctx) {
        let _ = self.dev.set_tracking(false);
        let _ = self.dev.abort_slew();
        self.nudging = false;
        self.quiet_tracking = true;
        cx.activity(Activity::Idle);
        cx.fail(
            EventLevel::Error,
            tr!(
                "Veiligheidsstop: de montering stond op {alt}°, onder de grens van {lim}°. Volgen is uitgezet.",
                alt = format!("{alt:.1}"),
                lim = format!("{lim:.1}")
            ),
        );
    }
}

impl Driver for MountDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        let caps = self.dev.caps()?;
        cx.with(|h| {
            if let Some(v) = h.mount.as_mut() {
                v.caps = Some(caps);
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        let now = cx.now();
        let j2000 = if st.equinox == Equinox::J2000 {
            (st.ra_h, st.dec_deg)
        } else {
            jnow_to_j2000(st.ra_h, st.dec_deg, now)
        };
        let s2 = st.clone();
        cx.with(|h| {
            if let Some(v) = h.mount.as_mut() {
                v.status = Some(s2);
            }
            h.mount_j2000 = Some(j2000);
        });
        let quiet = std::mem::replace(&mut self.quiet_tracking, false);
        if let Some(prev) = &self.last {
            if prev.tracking && !st.tracking && self.job.is_none() && !quiet {
                cx.log(
                    EventLevel::Warn,
                    tr!("De montering volgt niet meer (grens bij de meridiaan?)").to_string(),
                );
            }
        }
        if let Some(job) = self.job.as_mut() {
            if st.slewing {
                job.seen_moving = true;
            }
            let el = job.started.elapsed();
            let settled = job.seen_moving || el >= SETTLE;
            let done = match job.what {
                MountJob::Slew(ra, dec) => {
                    let near = {
                        let a = Equatorial {
                            ra: ra * 15.0,
                            dec,
                            dist_km: 0.0,
                        };
                        let b = Equatorial {
                            ra: st.ra_h * 15.0,
                            dec: st.dec_deg,
                            dist_km: 0.0,
                        };
                        ephem::separation(a, b) < 0.02
                    };
                    !st.slewing && (settled || near)
                }
                MountJob::Park => st.parked,
                MountJob::Home => st.at_home || (!st.slewing && settled),
            };
            if done {
                let text = match job.what {
                    MountJob::Slew(..) => tr!("Montering staat op het doel"),
                    MountJob::Park => tr!("Montering geparkeerd"),
                    MountJob::Home => tr!("Montering in de thuisstand"),
                };
                cx.info(text.to_string());
                self.finish(Ok(()), cx);
            } else if el > cx.sh.opts.move_timeout {
                let _ = self.dev.abort_slew();
                let e = DeviceError::Timeout(
                    tr!("De montering kwam niet op tijd aan; gestopt").to_string(),
                );
                cx.fail(EventLevel::Error, e.to_string());
                self.finish(Err(e), cx);
            }
        }
        // veiligheid tijdens volgen of handmatig bewegen
        if self.job.is_none() && !st.parked && (st.tracking || self.nudging) {
            let (ra_now, dec_now) = if st.equinox == Equinox::J2000 {
                j2000_to_jnow(st.ra_h, st.dec_deg, now)
            } else {
                (st.ra_h, st.dec_deg)
            };
            if let Err((alt, lim)) = cx.safety().check(ra_now, dec_now, now) {
                self.safety_stop(alt, lim, cx);
            }
        }
        self.last = Some(st);
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Mount(c) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        let mut reply = reply;
        match self.exec(c, &mut reply, cx) {
            Ok(()) => answer(reply, Ok(None)),
            Err(e) => {
                cx.fail(
                    if matches!(e, DeviceError::Safety(_)) {
                        EventLevel::Warn
                    } else {
                        EventLevel::Error
                    },
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() || self.nudging {
            o.poll_busy
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        self.nudging = false;
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        self.last = None;
        cx.with(|h| {
            if let Some(v) = h.mount.as_mut() {
                v.status = None;
            }
            h.mount_j2000 = None;
        });
    }
}

// ───────────────────────────── Camera ─────────────────────────────

pub(super) struct CameraDriver {
    pub(super) dev: Box<dyn Camera>,
    pub(super) job: Option<Job<Exposure>>,
}

impl CameraDriver {
    fn store(&self, st: &CameraStatus, cx: &Ctx) {
        let s2 = st.clone();
        cx.with(|h| {
            if let Some(v) = h.camera.as_mut() {
                v.status = Some(s2);
            }
        });
    }

    fn exec(&mut self, c: CameraCmd, reply: &mut Option<Reply>, cx: &Ctx) -> Result<()> {
        match c {
            CameraCmd::Expose(e) => {
                if self.job.is_some() {
                    return Err(DeviceError::Invalid(
                        tr!("De camera is al bezig met een belichting").to_string(),
                    ));
                }
                self.dev.start_exposure(&e)?;
                cx.activity(Activity::Exposing {
                    progress: 0.0,
                    seconds: e.seconds,
                });
                cx.info(if e.light {
                    tr!("Belichting gestart: {s} s", s = e.seconds)
                } else {
                    tr!("Donkerbeeld gestart: {s} s", s = e.seconds)
                });
                self.job = Some(Job::new(e, reply.take()));
                Ok(())
            }
            CameraCmd::Abort => {
                let r = self.dev.abort_exposure();
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(
                            tr!("Belichting afgebroken").to_string(),
                        )),
                    );
                    cx.log(EventLevel::Warn, tr!("Belichting afgebroken").to_string());
                }
                cx.activity(Activity::Idle);
                r
            }
            CameraCmd::Stop => {
                self.dev.stop_exposure()?;
                cx.info(tr!("Belichting eerder beëindigd").to_string());
                Ok(())
            }
            CameraCmd::SetCooler(on, target) => {
                self.dev.set_cooler(on, target)?;
                cx.info(match (on, target) {
                    (true, Some(t)) => tr!("Koeling aan ({t} °C)", t = format!("{t:.0}")),
                    (true, None) => tr!("Koeling aan").to_string(),
                    (false, _) => tr!("Koeling uit").to_string(),
                });
                Ok(())
            }
        }
    }
}

impl Driver for CameraDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        let caps = self.dev.caps()?;
        cx.with(|h| {
            if let Some(v) = h.camera.as_mut() {
                v.caps = Some(caps);
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        self.store(&st, cx);
        let Some(job) = self.job.as_mut() else {
            return Ok(());
        };
        if st.image_ready {
            cx.activity(Activity::Downloading);
            let job = self.job.take().expect("job");
            match self.dev.download() {
                Ok(frame) => {
                    let frame = Arc::new(frame);
                    *lock(&cx.sh.frame) = Some(frame.clone());
                    cx.with(|h| h.frame_count += 1);
                    cx.info(tr!(
                        "Beeld binnen ({w}×{h})",
                        w = frame.width,
                        h = frame.height
                    ));
                    cx.activity(Activity::Idle);
                    answer(job.reply, Ok(Some(frame)));
                }
                Err(e) => {
                    cx.fail(
                        EventLevel::Error,
                        tr!("Ophalen van het beeld mislukt: {err}", err = e),
                    );
                    cx.activity(Activity::Idle);
                    answer(job.reply, Err(e));
                }
            }
            if let Ok(st) = self.dev.status() {
                self.store(&st, cx);
            }
            return Ok(());
        }
        if st.state == CameraState::Error {
            let job = self.job.take().expect("job");
            let e = DeviceError::Driver {
                code: 0,
                message: tr!("De camera meldt een fout tijdens de belichting").to_string(),
            };
            cx.fail(EventLevel::Error, e.to_string());
            cx.activity(Activity::Idle);
            answer(job.reply, Err(e));
            return Ok(());
        }
        let el = job.started.elapsed();
        let secs = job.what.seconds;
        let progress = st
            .progress
            .unwrap_or_else(|| (el.as_secs_f64() / secs.max(1e-3)).min(1.0));
        if el > Duration::from_secs_f64(secs) + cx.sh.opts.exposure_margin {
            let job = self.job.take().expect("job");
            let _ = self.dev.abort_exposure();
            let e =
                DeviceError::Timeout(tr!("De belichting duurt te lang; afgebroken").to_string());
            cx.fail(EventLevel::Error, e.to_string());
            cx.activity(Activity::Idle);
            answer(job.reply, Err(e));
        } else {
            cx.activity(Activity::Exposing {
                progress,
                seconds: secs,
            });
        }
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Camera(c) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        let mut reply = reply;
        match self.exec(c, &mut reply, cx) {
            Ok(()) => answer(reply, Ok(None)),
            Err(e) => {
                cx.fail(
                    EventLevel::Error,
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() {
            o.poll_exposing
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        if self.job.is_some() {
            let _ = self.dev.abort_exposure();
        }
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        cx.with(|h| {
            if let Some(v) = h.camera.as_mut() {
                v.status = None;
            }
        });
    }
}

// ───────────────────────────── Focuser ─────────────────────────────

pub(super) struct FocuserDriver {
    pub(super) dev: Box<dyn Focuser>,
    pub(super) max_step: Option<i32>,
    pub(super) job: Option<Job<i32>>,
}

impl FocuserDriver {
    fn store(&self, st: &FocuserStatus, cx: &Ctx) {
        let s2 = st.clone();
        cx.with(|h| {
            if let Some(v) = h.focuser.as_mut() {
                v.status = Some(s2);
            }
        });
    }

    fn start_move(&mut self, target: i32, reply: &mut Option<Reply>, cx: &Ctx) -> Result<()> {
        let target = match self.max_step {
            Some(m) => target.clamp(0, m),
            None => target,
        };
        self.dev.move_to(target)?;
        if let Some(j) = self.job.take() {
            answer(
                j.reply,
                Err(DeviceError::Cancelled(
                    tr!("Vervangen door een nieuwe opdracht").to_string(),
                )),
            );
        }
        self.job = Some(Job::new(target, reply.take()));
        cx.activity(Activity::MovingFocuser { target });
        cx.info(tr!("Focuser naar {p}", p = target));
        Ok(())
    }

    fn exec(&mut self, c: FocuserCmd, reply: &mut Option<Reply>, cx: &Ctx) -> Result<()> {
        match c {
            FocuserCmd::MoveTo(p) => self.start_move(p, reply, cx),
            FocuserCmd::MoveBy(d) => {
                let st = self.dev.status()?;
                self.store(&st, cx);
                self.start_move(st.position.saturating_add(d), reply, cx)
            }
            FocuserCmd::Halt => {
                let r = self.dev.halt();
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(tr!("Gestopt").to_string())),
                    );
                }
                cx.activity(Activity::Idle);
                cx.log(EventLevel::Warn, tr!("Focuser gestopt").to_string());
                r
            }
            FocuserCmd::TempComp(on) => {
                self.dev.set_temp_comp(on)?;
                cx.info(
                    if on {
                        tr!("Temperatuurcompensatie aan")
                    } else {
                        tr!("Temperatuurcompensatie uit")
                    }
                    .to_string(),
                );
                Ok(())
            }
        }
    }
}

impl Driver for FocuserDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        let caps = self.dev.caps()?;
        self.max_step = (caps.absolute && caps.max_step > 0).then_some(caps.max_step);
        cx.with(|h| {
            if let Some(v) = h.focuser.as_mut() {
                v.caps = Some(caps);
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        self.store(&st, cx);
        if let Some(job) = self.job.as_mut() {
            if st.moving {
                job.seen_moving = true;
            }
            let el = job.started.elapsed();
            if !st.moving && (job.seen_moving || el >= SETTLE || st.position == job.what) {
                let job = self.job.take().expect("job");
                cx.info(tr!("Focuser staat op {p}", p = st.position));
                cx.activity(Activity::Idle);
                answer(job.reply, Ok(None));
            } else if el > cx.sh.opts.move_timeout {
                let job = self.job.take().expect("job");
                let _ = self.dev.halt();
                let e = DeviceError::Timeout(
                    tr!("De focuser kwam niet op tijd aan; gestopt").to_string(),
                );
                cx.fail(EventLevel::Error, e.to_string());
                cx.activity(Activity::Idle);
                answer(job.reply, Err(e));
            }
        }
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Focuser(c) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        let mut reply = reply;
        match self.exec(c, &mut reply, cx) {
            Ok(()) => answer(reply, Ok(None)),
            Err(e) => {
                cx.fail(
                    EventLevel::Error,
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() {
            o.poll_busy
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        cx.with(|h| {
            if let Some(v) = h.focuser.as_mut() {
                v.status = None;
            }
        });
    }
}

// ───────────────────────────── Filterwiel ─────────────────────────────

pub(super) struct WheelDriver {
    pub(super) dev: Box<dyn FilterWheel>,
    pub(super) names: Vec<String>,
    pub(super) job: Option<Job<usize>>,
}

impl WheelDriver {
    fn name(&self, i: usize) -> String {
        self.names
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("{}", i + 1))
    }
}

impl Driver for WheelDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        cx.with(|h| {
            if let Some(v) = h.wheel.as_mut() {
                v.caps = Some(());
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        self.names = st.names.clone();
        let pos = st.position;
        cx.with(|h| {
            if let Some(v) = h.wheel.as_mut() {
                v.status = Some(st);
            }
        });
        if let Some(job) = self.job.as_mut() {
            if pos.is_none() {
                job.seen_moving = true;
            }
            if pos == Some(job.what) {
                let job = self.job.take().expect("job");
                cx.info(tr!(
                    "Filter {name} staat ervoor",
                    name = self.name(job.what)
                ));
                cx.activity(Activity::Idle);
                answer(job.reply, Ok(None));
            } else if job.started.elapsed() > cx.sh.opts.move_timeout {
                let job = self.job.take().expect("job");
                let e =
                    DeviceError::Timeout(tr!("Het filterwiel kwam niet op tijd aan").to_string());
                cx.fail(EventLevel::Error, e.to_string());
                cx.activity(Activity::Idle);
                answer(job.reply, Err(e));
            }
        }
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Wheel(i) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        match self.dev.set_position(i) {
            Ok(()) => {
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(
                            tr!("Vervangen door een nieuwe opdracht").to_string(),
                        )),
                    );
                }
                self.job = Some(Job::new(i, reply));
                cx.activity(Activity::MovingFilter { target: i });
                cx.info(tr!("Filter naar {name}", name = self.name(i)));
            }
            Err(e) => {
                cx.fail(
                    EventLevel::Error,
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() {
            o.poll_busy
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        cx.with(|h| {
            if let Some(v) = h.wheel.as_mut() {
                v.status = None;
            }
        });
    }
}

// ───────────────────────────── Rotator ─────────────────────────────

/// Zo dicht bij het doel geldt de rotator als aangekomen (graden).
const ROTATOR_TOLERANCE_DEG: f64 = 0.5;

pub(super) struct RotatorDriver {
    pub(super) dev: Box<dyn Rotator>,
    pub(super) job: Option<Job<f64>>,
}

impl Driver for RotatorDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        cx.with(|h| {
            if let Some(v) = h.rotator.as_mut() {
                v.caps = Some(());
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        cx.with(|h| {
            if let Some(v) = h.rotator.as_mut() {
                v.status = Some(st);
            }
        });
        if let Some(job) = self.job.as_mut() {
            if st.moving {
                job.seen_moving = true;
            }
            let off = angle_diff(job.what, st.position_deg).abs();
            let still = !st.moving && (job.seen_moving || job.started.elapsed() > SETTLE);
            if still && off <= ROTATOR_TOLERANCE_DEG {
                let job = self.job.take().expect("job");
                cx.info(tr!(
                    "Rotator staat op {a}°",
                    a = format!("{:.1}", st.position_deg)
                ));
                cx.activity(Activity::Idle);
                answer(job.reply, Ok(None));
            } else if still || job.started.elapsed() > cx.sh.opts.move_timeout {
                let job = self.job.take().expect("job");
                let e = DeviceError::Timeout(tr!(
                    "De rotator kwam niet aan: hij staat op {a}° in plaats van {b}°",
                    a = format!("{:.1}", st.position_deg),
                    b = format!("{:.1}", job.what)
                ));
                cx.fail(EventLevel::Error, e.to_string());
                cx.activity(Activity::Idle);
                answer(job.reply, Err(e));
            }
        }
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Rotator(c) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        let r = match c {
            RotatorCmd::MoveTo(deg) => {
                let deg = deg.rem_euclid(360.0);
                match self.dev.move_to(deg) {
                    Ok(()) => {
                        if let Some(j) = self.job.take() {
                            answer(
                                j.reply,
                                Err(DeviceError::Cancelled(
                                    tr!("Vervangen door een nieuwe opdracht").to_string(),
                                )),
                            );
                        }
                        self.job = Some(Job::new(deg, reply));
                        cx.activity(Activity::Rotating { target: deg });
                        cx.info(tr!("Rotator naar {a}°", a = format!("{deg:.1}")));
                        return;
                    }
                    Err(e) => Err(e),
                }
            }
            RotatorCmd::Halt => {
                let r = self.dev.halt();
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(tr!("Gestopt").to_string())),
                    );
                }
                cx.activity(Activity::Idle);
                cx.log(EventLevel::Warn, tr!("Rotator gestopt").to_string());
                r
            }
            RotatorCmd::Sync(deg) => {
                let r = self.dev.sync(deg.rem_euclid(360.0));
                if r.is_ok() {
                    cx.info(tr!(
                        "Rotator gelijkgezet: de stand is nu {a}°",
                        a = format!("{:.1}", deg.rem_euclid(360.0))
                    ));
                }
                r
            }
        };
        match r {
            Ok(()) => answer(reply, Ok(None)),
            Err(e) => {
                cx.fail(
                    EventLevel::Error,
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() {
            o.poll_busy
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        cx.with(|h| {
            if let Some(v) = h.rotator.as_mut() {
                v.status = None;
            }
        });
    }
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

pub(super) struct PanelDriver {
    pub(super) dev: Box<dyn FlatPanel>,
    pub(super) job: Option<Job<PanelCmd>>,
    pub(super) last: Option<FlatPanelStatus>,
}

impl PanelDriver {
    /// Is het doel van de lopende opdracht bereikt? `Err` = het paneel meldt een fout.
    fn reached(goal: PanelCmd, st: &FlatPanelStatus) -> std::result::Result<bool, String> {
        match goal {
            PanelCmd::Light(Some(_)) => match st.light {
                LightState::Ready => Ok(true),
                LightState::Error => {
                    Err(tr!("Het flatpaneel meldt een fout van de lamp").to_string())
                }
                _ => Ok(false),
            },
            PanelCmd::Light(None) => match st.light {
                LightState::Off | LightState::NotPresent => Ok(true),
                LightState::Error => {
                    Err(tr!("Het flatpaneel meldt een fout van de lamp").to_string())
                }
                _ => Ok(false),
            },
            PanelCmd::Cover(open) => match st.cover {
                CoverState::Open => Ok(open),
                CoverState::Closed => Ok(!open),
                CoverState::Error => {
                    Err(tr!("Het flatpaneel meldt een fout van de klep").to_string())
                }
                _ => Ok(false),
            },
            PanelCmd::HaltCover => Ok(true),
        }
    }
}

impl Driver for PanelDriver {
    fn dev(&mut self) -> &mut dyn Device {
        &mut *self.dev
    }

    fn load(&mut self, cx: &Ctx) -> Result<()> {
        cx.with(|h| {
            if let Some(v) = h.panel.as_mut() {
                v.caps = Some(());
            }
        });
        Ok(())
    }

    fn poll(&mut self, cx: &Ctx) -> Result<()> {
        let st = self.dev.status()?;
        self.last = Some(st);
        cx.with(|h| {
            if let Some(v) = h.panel.as_mut() {
                v.status = Some(st);
            }
        });
        if let Some(job) = self.job.as_ref() {
            let done = match Self::reached(job.what, &st) {
                Ok(true) => Some(Ok(())),
                Ok(false) if job.started.elapsed() > cx.sh.opts.move_timeout => {
                    Some(Err(tr!("Het flatpaneel reageerde niet op tijd").to_string()))
                }
                Ok(false) => None,
                Err(e) => Some(Err(e)),
            };
            if let Some(r) = done {
                let job = self.job.take().expect("job");
                cx.activity(Activity::Idle);
                match r {
                    Ok(()) => {
                        cx.info(match job.what {
                            PanelCmd::Light(Some(_)) => tr!(
                                "Flatpaneel aan op {b} van {m}",
                                b = st.brightness,
                                m = st.max_brightness
                            ),
                            PanelCmd::Light(None) => tr!("Flatpaneel uit").to_string(),
                            PanelCmd::Cover(true) => tr!("Klep open").to_string(),
                            _ => tr!("Klep dicht").to_string(),
                        });
                        answer(job.reply, Ok(None));
                    }
                    Err(e) => {
                        cx.fail(EventLevel::Error, e.clone());
                        answer(job.reply, Err(DeviceError::Timeout(e)));
                    }
                }
            }
        }
        Ok(())
    }

    fn handle(&mut self, cmd: Cmd, reply: Option<Reply>, cx: &Ctx) {
        let Cmd::Panel(c) = cmd else {
            return answer(reply, Err(DeviceError::Invalid("wrong device".into())));
        };
        let last = self.last.unwrap_or_default();
        let r = match c {
            PanelCmd::Light(b) => {
                if last.light == LightState::NotPresent && self.last.is_some() {
                    Err(DeviceError::Invalid(
                        tr!("Dit paneel heeft geen lamp").to_string(),
                    ))
                } else {
                    let b = b.map(|v| v.clamp(1, last.max_brightness.max(1)));
                    self.dev.set_light(b).map(|()| PanelCmd::Light(b))
                }
            }
            PanelCmd::Cover(open) => {
                if last.cover == CoverState::NotPresent && self.last.is_some() {
                    Err(DeviceError::Invalid(
                        tr!("Dit paneel heeft geen klep").to_string(),
                    ))
                } else {
                    self.dev.set_cover(open).map(|()| PanelCmd::Cover(open))
                }
            }
            PanelCmd::HaltCover => {
                let r = self.dev.halt_cover();
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(tr!("Gestopt").to_string())),
                    );
                }
                cx.activity(Activity::Idle);
                cx.log(EventLevel::Warn, tr!("Klep gestopt").to_string());
                return match r {
                    Ok(()) => answer(reply, Ok(None)),
                    Err(e) => answer(reply, Err(e)),
                };
            }
        };
        match r {
            Ok(goal) => {
                if let Some(j) = self.job.take() {
                    answer(
                        j.reply,
                        Err(DeviceError::Cancelled(
                            tr!("Vervangen door een nieuwe opdracht").to_string(),
                        )),
                    );
                }
                self.job = Some(Job::new(goal, reply));
                cx.activity(Activity::PanelBusy);
            }
            Err(e) => {
                cx.fail(
                    EventLevel::Error,
                    tr!("{dev}: {err}", dev = cx.label(), err = e),
                );
                answer(reply, Err(e));
            }
        }
    }

    fn poll_interval(&self, o: &HubOptions) -> Duration {
        if self.job.is_some() {
            o.poll_busy
        } else {
            o.poll_idle
        }
    }

    fn cancel(&mut self, err: DeviceError, cx: &Ctx) {
        let job = self.job.take();
        cx.activity(Activity::Idle);
        if let Some(j) = job {
            answer(j.reply, Err(err));
        }
    }

    fn shutdown(&mut self, cx: &Ctx) {
        self.cancel(DeviceError::Cancelled(tr!("Afgesloten").to_string()), cx);
    }

    fn clear(&mut self, cx: &Ctx) {
        cx.with(|h| {
            if let Some(v) = h.panel.as_mut() {
                v.status = None;
            }
        });
    }
}
