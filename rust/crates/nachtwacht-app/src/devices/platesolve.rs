//! Kaart "Plate solving" op het tabblad Apparatuur: de sterrencatalogus (downloaden,
//! controleren), een opname oplossen, het resultaat (midden, draaiing, schaal en de
//! brandpuntsafstand die daarbij hoort, afwijking van de montering), synchroniseren met
//! bewaking, centreren met een stappenlogboek, de geschiedenis en de instellingen. Daarnaast
//! de overlay op het camerabeeld (gekoppelde sterren, objecten, noord en oost).
//!
//! Al het zware werk (catalogus bekijken, downloaden, controleren, belichten, oplossen,
//! centreren, de WCS in een FITS zetten) gebeurt in een werkthread; die meldt zich via
//! [`SolveMsg`]. Met de simulator als camera lost de app op tegen de hemel van de simulator
//! ([`SimCatalog`]), zonder download.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use nachtwacht_devices::manager::fmt_dec;
use nachtwacht_devices::Exposure;
use nachtwacht_solve::download::{self, Status};
use nachtwacht_solve::{
    centre_on_target_and_wait, check_sync, sync_to, CancelToken, CatalogFile, CentreMethod,
    CentreOptions, CentreOutcome, CentreReport, CentreStep, OpticsHint, SimCatalog, SolveProgress,
    SolveRecord, SolveService, SolveSettings, StarCatalog, StepKind,
};

use super::*;

/// Wat de sterrencatalogus op schijf is.
#[derive(Debug, Clone)]
pub struct CatalogInfo {
    pub path: PathBuf,
    pub status: Status,
    /// Aantal sterren en magnitudebereik (als hij te openen is).
    pub stars: Option<(usize, f32, f32)>,
    pub error: Option<String>,
    /// Pad komt uit `NACHTWACHT_STERRENCATALOGUS`.
    pub env: bool,
}

/// Bericht van een werkthread van deze kaart.
pub enum SolveMsg {
    Catalog(CatalogInfo),
    Downloaded(Result<(), String>),
    Verified(Result<bool, String>),
    Solved(Result<Arc<SolveRecord>, String>),
    Step(CentreStep),
    Centred(Box<CentreReport>),
    Synced(Result<String, String>),
    Wcs(Result<String, String>),
}

/// Wat er nu loopt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Solve,
    ExposeSolve,
    Centre,
    Sync,
}

/// Doel om op te centreren (J2000, uren en graden).
#[derive(Debug, Clone, PartialEq)]
pub struct CentreTarget {
    pub name: String,
    pub ra_h: f64,
    pub dec: f64,
}

pub struct SolveUi {
    pub settings: SolveSettings,
    service: Option<(bool, Arc<SolveService>)>,
    pub catalog: Option<CatalogInfo>,
    catalog_busy: bool,
    pub download: Option<(Arc<AtomicU64>, CancelToken)>,
    pub download_error: Option<String>,
    pub verify_busy: bool,
    pub verified: Option<Result<bool, String>>,
    pub job: Option<(Job, Instant)>,
    cancel: CancelToken,
    progress: Arc<Mutex<Option<SolveProgress>>>,
    /// Laatste oplossing om te tonen, en de laatste fout.
    pub last: Option<Arc<SolveRecord>>,
    pub error: Option<String>,
    pub steps: Vec<CentreStep>,
    /// Tijdens het centreren: afstand tot het doel per opname (″).
    pub live: Vec<(u32, f64)>,
    pub report: Option<CentreReport>,
    pub centre_target: Option<CentreTarget>,
    pub message: Option<(String, bool)>,
    /// Sync na bevestiging (te ver van de montering).
    pub confirm_sync: Option<String>,
    pub show_settings: bool,
    pub show_stars: bool,
    pub show_objects: bool,
    pub show_compass: bool,
    /// Bewaarde opnames per begintijd (om de WCS erin te zetten).
    saved: VecDeque<(DateTime<Utc>, Vec<PathBuf>)>,
    wcs_done: VecDeque<DateTime<Utc>>,
}

impl Default for SolveUi {
    fn default() -> Self {
        Self {
            settings: SolveSettings::default(),
            service: None,
            catalog: None,
            catalog_busy: false,
            download: None,
            download_error: None,
            verify_busy: false,
            verified: None,
            job: None,
            cancel: CancelToken::new(),
            progress: Arc::new(Mutex::new(None)),
            last: None,
            error: None,
            steps: Vec::new(),
            live: Vec::new(),
            report: None,
            centre_target: None,
            message: None,
            confirm_sync: None,
            show_settings: false,
            show_stars: true,
            show_objects: true,
            show_compass: true,
            saved: VecDeque::new(),
            wcs_done: VecDeque::new(),
        }
    }
}

impl SolveUi {
    pub fn load(&mut self, a: &serde_json::Value) {
        self.settings = SolveSettings::from_json(&a["platesolve"]);
        let o = &a["platesolve"]["overlay"];
        self.show_stars = o["sterren"].as_bool().unwrap_or(true);
        self.show_objects = o["objecten"].as_bool().unwrap_or(true);
        self.show_compass = o["kompas"].as_bool().unwrap_or(true);
    }

    pub fn store(&self, a: &mut serde_json::Value) {
        let mut v = self.settings.to_json();
        v["overlay"] = json!({
            "sterren": self.show_stars,
            "objecten": self.show_objects,
            "kompas": self.show_compass,
        });
        a["platesolve"] = v;
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }
}

fn lockp<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// De catalogus op schijf bekijken (werkthread).
fn catalog_info() -> CatalogInfo {
    let path = download::active_path();
    let env = std::env::var_os(download::ENV_CATALOG).is_some_and(|v| !v.is_empty());
    let src = download::Source::official();
    let status = download::status(&path, &src);
    let (stars, error) = match status {
        Status::Present { .. } | Status::Other { .. } => match CatalogFile::open(&path) {
            Ok(c) => {
                let (lo, hi) = c.mag_range();
                (Some((c.star_count(), lo, hi)), None)
            }
            Err(e) => (None, Some(e.to_string())),
        },
        _ => (None, None),
    };
    CatalogInfo {
        path,
        status,
        stars,
        error,
        env,
    }
}

impl Shared {
    fn solve_send(&self, ctx: &egui::Context, job: impl FnOnce() -> SolveMsg + Send + 'static) {
        self.dev_spawn(ctx, move || DevMsg::Solve(job()));
    }

    /// Lost de camera op tegen de simulatorhemel?
    pub fn solve_uses_sim(&self) -> bool {
        self.devices.choices[idx(DeviceKind::Camera)] == DriverChoice::Sim
    }

    /// De dienst bij de gekozen camera (simulator of catalogusbestand). Fout als de catalogus
    /// er (nog) niet is.
    pub fn solve_service(&mut self) -> Result<Arc<SolveService>, String> {
        let sim = self.solve_uses_sim();
        if let Some((s, svc)) = &self.devices.solve.service {
            if *s == sim {
                return Ok(svc.clone());
            }
        }
        let cat: Arc<dyn StarCatalog> = if sim {
            Arc::new(SimCatalog)
        } else {
            Arc::new(download::open_default().map_err(|e| e.to_string())?)
        };
        let svc = Arc::new(SolveService::new(cat));
        self.devices.solve.service = Some((sim, svc.clone()));
        Ok(svc)
    }

    /// Optiek voor de schaalhint: de simulator kent zijn eigen optiek.
    pub fn solve_optics(&self) -> OpticsHint {
        if self.solve_uses_sim() {
            let c = nachtwacht_devices::sim::World::shared().config();
            OpticsHint {
                focal_mm: c.focal_length_mm,
                pixel_um: c.pixel_um,
            }
        } else {
            OpticsHint::from_settings(&self.settings)
        }
    }

    pub fn solve_refresh_catalog(&mut self, ctx: &egui::Context) {
        if self.devices.solve.catalog_busy {
            return;
        }
        self.devices.solve.catalog_busy = true;
        self.solve_send(ctx, || SolveMsg::Catalog(catalog_info()));
    }

    pub fn solve_download(&mut self, ctx: &egui::Context) {
        if self.devices.solve.download.is_some() {
            return;
        }
        let bytes = Arc::new(AtomicU64::new(0));
        let cancel = CancelToken::new();
        self.devices.solve.download = Some((bytes.clone(), cancel.clone()));
        self.devices.solve.download_error = None;
        let ctx2 = ctx.clone();
        self.solve_send(ctx, move || {
            let src = download::Source::official();
            let r = download::download(
                &src,
                &download::default_path(),
                &mut |a, _| {
                    bytes.store(a, Ordering::Relaxed);
                    ctx2.request_repaint_after(Duration::from_millis(200));
                },
                &cancel,
            );
            SolveMsg::Downloaded(r.map_err(|e| e.to_string()))
        });
    }

    pub fn solve_verify(&mut self, ctx: &egui::Context) {
        self.devices.solve.verify_busy = true;
        self.devices.solve.verified = None;
        self.solve_send(ctx, || {
            let r = download::verify(&download::active_path(), &download::Source::official());
            SolveMsg::Verified(r.map_err(|e| e.to_string()))
        });
    }

    fn solve_begin(&mut self, job: Job) -> CancelToken {
        let s = &mut self.devices.solve;
        s.cancel = CancelToken::new();
        s.job = Some((job, Instant::now()));
        s.error = None;
        s.message = None;
        *lockp(&s.progress) = None;
        s.cancel.clone()
    }

    fn solve_options(&self, cancel: &CancelToken) -> nachtwacht_solve::SolveOptions {
        let p = self.devices.solve.progress.clone();
        self.devices.solve.settings.solve_options(
            cancel,
            Some(Arc::new(move |pr: &SolveProgress| {
                *lockp(&p) = Some(*pr);
            })),
        )
    }

    /// "Los laatste opname op".
    pub fn solve_last_frame(&mut self, ctx: &egui::Context) {
        let Some(hub) = self.devices.hub().cloned() else {
            return;
        };
        // het tabblad neemt elk beeld van de hub over; daar staat het laatste
        let Some(frame) = self
            .devices
            .cam
            .last_frame
            .clone()
            .or_else(|| hub.latest_frame())
        else {
            return;
        };
        let svc = match self.solve_service() {
            Ok(s) => s,
            Err(e) => {
                self.devices.solve.error = Some(e);
                return;
            }
        };
        let cancel = self.solve_begin(Job::Solve);
        let (optics, set) = (self.solve_optics(), self.devices.solve.settings.clone());
        let opts = self.solve_options(&cancel);
        self.solve_send(ctx, move || {
            SolveMsg::Solved(
                svc.solve_current(&hub, &frame, &optics, &set, &opts)
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// "Opname maken en oplossen".
    pub fn solve_expose(&mut self, ctx: &egui::Context) {
        let Some(hub) = self.devices.hub().cloned() else {
            return;
        };
        let svc = match self.solve_service() {
            Ok(s) => s,
            Err(e) => {
                self.devices.solve.error = Some(e);
                return;
            }
        };
        let cancel = self.solve_begin(Job::ExposeSolve);
        let (optics, set) = (self.solve_optics(), self.devices.solve.settings.clone());
        let opts = self.solve_options(&cancel);
        let e = Exposure {
            seconds: set.exposure_s,
            light: true,
            bin: set.bin,
            gain: self.devices.cam.gain,
            offset: self.devices.cam.offset,
            subframe: None,
        };
        self.solve_send(ctx, move || {
            let frame = match hub.expose_and_wait(e, &cancel) {
                Ok(f) => f,
                Err(e) => return SolveMsg::Solved(Err(e.to_string())),
            };
            SolveMsg::Solved(
                svc.solve_current(&hub, &frame, &optics, &set, &opts)
                    .map_err(|e| e.to_string()),
            )
        });
    }

    /// Centreren op een doel (na bevestiging).
    pub fn solve_centre(&mut self, ctx: &egui::Context, t: CentreTarget) {
        let Some(hub) = self.devices.hub().cloned() else {
            return;
        };
        let svc = match self.solve_service() {
            Ok(s) => s,
            Err(e) => {
                self.devices.solve.error = Some(e);
                return;
            }
        };
        let cancel = self.solve_begin(Job::Centre);
        self.devices.solve.steps.clear();
        self.devices.solve.live.clear();
        self.devices.solve.report = None;
        self.devices.solve.centre_target = Some(t.clone());
        self.devices.cam.object = t.name.clone();
        let mut opts = CentreOptions::new(self.devices.solve.settings.clone(), self.solve_optics());
        opts.gain = self.devices.cam.gain;
        opts.offset = self.devices.cam.offset;
        opts.guider = self.devices.guide.guider.clone();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        opts.on_step = Some(Arc::new(move |s: &CentreStep| {
            let _ = tx.send(DevMsg::Solve(SolveMsg::Step(s.clone())));
            ctx2.request_repaint();
        }));
        self.solve_send(ctx, move || {
            let r = centre_on_target_and_wait(&hub, &svc, (t.ra_h * 15.0, t.dec), &opts, &cancel);
            SolveMsg::Centred(Box::new(r))
        });
    }

    /// PHD2 geleidt nu (volgens de laatste momentopname).
    fn solve_guiding(&self) -> bool {
        let g = &self.devices.guide;
        g.connected()
            && matches!(
                g.status.state,
                nachtwacht_devices::phd2::AppState::Guiding
                    | nachtwacht_devices::phd2::AppState::Calibrating
                    | nachtwacht_devices::phd2::AppState::LostLock
            )
    }

    /// "Synchroniseer montering": controleren, zo nodig om bevestiging vragen, dan sync.
    pub fn solve_sync(&mut self, ctx: &egui::Context, force: bool) {
        let Some(rec) = self.devices.solve.last.clone() else {
            return;
        };
        let Some(hub) = self.devices.hub().cloned() else {
            return;
        };
        let guiding = self.solve_guiding();
        let limit = self.devices.solve.settings.sync_limit_deg;
        if !force {
            match check_sync(&hub.snapshot(), &rec, limit, guiding) {
                Ok(_) => {}
                Err(e) if e.confirmable() => {
                    self.devices.solve.confirm_sync = Some(e.to_string());
                    return;
                }
                Err(e) => {
                    self.devices.solve.message = Some((e.to_string(), true));
                    return;
                }
            }
        }
        self.solve_begin(Job::Sync);
        self.solve_send(ctx, move || {
            SolveMsg::Synced(sync_to(&hub, &rec, limit, guiding, force).map(|o| {
                tr!(
                    "Montering gesynchroniseerd ({a}′ verschoven).",
                    a = format!("{:.1}", o.separation_arcsec / 60.0)
                )
            }))
        });
    }

    pub fn solve_cancel(&mut self) {
        self.devices.solve.cancel.cancel();
    }

    /// Een opname is bewaard: onthouden, en is hij al opgelost, dan de WCS erin zetten.
    pub fn solve_saved(&mut self, ctx: &egui::Context, start: DateTime<Utc>, paths: Vec<PathBuf>) {
        let s = &mut self.devices.solve;
        s.saved.push_back((start, paths));
        while s.saved.len() > 20 {
            s.saved.pop_front();
        }
        if let Some(r) = s.last.clone().filter(|r| r.time == start) {
            self.solve_write_wcs(ctx, &r);
        }
    }

    /// De WCS-sleutels in de bewaarde FITS van deze opname zetten (alleen toevoegen; de
    /// beeldgegevens blijven gelijk). Een CR2 blijft onaangeroerd.
    fn solve_write_wcs(&mut self, ctx: &egui::Context, rec: &SolveRecord) {
        let s = &mut self.devices.solve;
        if s.wcs_done.contains(&rec.time) {
            return;
        }
        let Some((_, paths)) = s.saved.iter().find(|(t, _)| *t == rec.time) else {
            return;
        };
        let fits: Vec<PathBuf> = paths
            .iter()
            .filter(|p| {
                p.extension().is_some_and(|e| {
                    e.eq_ignore_ascii_case("fits") || e.eq_ignore_ascii_case("fit")
                })
            })
            .cloned()
            .collect();
        if fits.is_empty() {
            return;
        }
        s.wcs_done.push_back(rec.time);
        while s.wcs_done.len() > 20 {
            s.wcs_done.pop_front();
        }
        let cards = rec.solution.fits_cards();
        self.solve_send(ctx, move || {
            let mut done = Vec::new();
            for p in fits {
                let tmp = p.with_extension("wcs.tmp");
                let r = nachtwacht_solve::wcs::copy_fits_with_cards(&p, &tmp, &cards)
                    .and_then(|_| std::fs::rename(&tmp, &p));
                if let Err(e) = r {
                    let _ = std::fs::remove_file(&tmp);
                    return SolveMsg::Wcs(Err(format!("{}: {e}", p.display())));
                }
                done.push(
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default(),
                );
            }
            SolveMsg::Wcs(Ok(done.join(", ")))
        });
    }

    pub(super) fn solve_msg(&mut self, ctx: &egui::Context, m: SolveMsg) {
        let s = &mut self.devices.solve;
        match m {
            SolveMsg::Catalog(i) => {
                s.catalog_busy = false;
                s.catalog = Some(i);
            }
            SolveMsg::Downloaded(r) => {
                s.download = None;
                match r {
                    Ok(()) => {
                        s.message = Some((
                            tr!("Sterrencatalogus gedownload en gecontroleerd.").into(),
                            false,
                        ));
                        // een eerdere poging zonder catalogus vergeten
                        if s.service.as_ref().is_some_and(|x| !x.0) {
                            s.service = None;
                        }
                    }
                    Err(e) => s.download_error = Some(e),
                }
                self.solve_refresh_catalog(ctx);
            }
            SolveMsg::Verified(r) => {
                s.verify_busy = false;
                s.verified = Some(r);
            }
            SolveMsg::Solved(r) => {
                s.job = None;
                match r {
                    Ok(rec) => {
                        s.last = Some(rec.clone());
                        s.error = None;
                        self.solve_write_wcs(ctx, &rec);
                    }
                    Err(e) => s.error = Some(e),
                }
            }
            SolveMsg::Step(st) => {
                if st.kind == StepKind::Solve {
                    if let Some(l) = s.service.as_ref().and_then(|x| x.1.last()) {
                        if let Some(t) = &s.centre_target {
                            let d = l.solution.offset_to(t.ra_h * 15.0, t.dec).separation_arcsec;
                            s.live.push((st.attempt, d));
                        }
                        s.last = Some(l);
                    }
                }
                s.steps.push(st);
            }
            SolveMsg::Centred(r) => {
                s.job = None;
                if let Some(l) = r.last.clone() {
                    s.last = Some(l);
                }
                if let CentreOutcome::Failed(e) = &r.outcome {
                    s.error = Some(e.clone());
                }
                s.report = Some(*r);
            }
            SolveMsg::Synced(r) => {
                s.job = None;
                s.message = Some(match r {
                    Ok(t) => (t, false),
                    Err(e) => (e, true),
                });
            }
            SolveMsg::Wcs(r) => {
                s.message = Some(match r {
                    Ok(n) => (tr!("WCS in de header gezet: {n}", n = n), false),
                    Err(e) => (tr!("WCS niet in het bestand gezet: {e}", e = e), true),
                });
            }
        }
    }
}

// ───────────────────────────── demo ─────────────────────────────

impl Shared {
    /// `NACHTWACHT_SOLVE_DEMO`: alles op de simulator met een wijsfout van ≈ 29′, richten op
    /// M42 (of het beste doel). `catalogus`: daarna niets (de kaart met de catalogusstatus);
    /// `centreren`: richten en dan centreren op het doel, 10× trager (tempo 2×, 3 s
    /// wachttijd), zodat de stappen in beeld komen; `sync`: oplossen en dan *Synchroniseer
    /// montering* met een te kleine grens (de bevestiging); anders: een opname van 10 s en
    /// die oplossen (resultaat en overlay). Niets wordt bewaard.
    pub fn dev_solve_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.dev_load();
        self.devices.demo = true;
        self.devices.cam.seconds = 10.0;
        self.devices.cam.save = false;
        let s = &mut self.devices.solve.settings;
        s.exposure_s = 10.0;
        if how == "centreren" {
            s.settle_s = 3.0;
        }
        if how == "sync" {
            s.sync_limit_deg = 0.2;
        }
        let world = nachtwacht_devices::sim::World::shared();
        world.set_time_scale(20.0);
        world.set_pointing_error_arcmin(25.0, -15.0);
        world.set_rotation(12.0);
        self.dev_try_simulator();
        let hub = self.dev_hub();
        let pick = self.dev_demo_picker();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        let how = how.to_string();
        std::thread::spawn(move || {
            let cancel = Default::default();
            for k in DeviceKind::ALL {
                let _ = hub.wait_idle(k, Duration::from_secs(20), &cancel);
            }
            let Some((name, ra, dec)) = pick() else {
                return;
            };
            let _ = tx.send(DevMsg::DemoTarget(name, ra, dec));
            ctx2.request_repaint();
            hub.unpark();
            let _ = hub.wait_idle(DeviceKind::Mount, Duration::from_secs(30), &cancel);
            hub.set_tracking(true);
            hub.set_filter(0);
            let w = nachtwacht_devices::sim::World::shared();
            let best = w.best_focus().round() as i32 + w.config().backlash_steps;
            hub.focus_move_to(best);
            let _ = hub.wait_idle(DeviceKind::Focuser, Duration::from_secs(20), &cancel);
            if how == "centreren" {
                // eerst snel in de buurt, daarna trager zodat de stappen te volgen zijn
                let _ = hub.slew_and_wait(ra, dec, Duration::from_secs(120), &cancel);
                nachtwacht_devices::sim::World::shared().set_time_scale(2.0);
                let _ = tx.send(DevMsg::DemoCentre);
                ctx2.request_repaint();
                return;
            }
            let _ = hub.slew_and_wait(ra, dec, Duration::from_secs(120), &cancel);
            if how == "catalogus" {
                return;
            }
            let before = hub.snapshot().frame_count;
            let _ = tx.send(DevMsg::DemoExpose);
            ctx2.request_repaint();
            let end = Instant::now() + Duration::from_secs(120);
            while hub.snapshot().frame_count == before && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = tx.send(DevMsg::DemoSolve);
            ctx2.request_repaint();
            if how == "sync" {
                // wachten tot de oplossing er is
                std::thread::sleep(Duration::from_secs(8));
                let _ = tx.send(DevMsg::DemoSync);
                ctx2.request_repaint();
            }
        });
    }
}

// ───────────────────────────── kaart ─────────────────────────────

fn mb(b: u64) -> String {
    format!("{:.1}", b as f64 / 1e6)
}

/// "1u02m03s" of "−4m10s" voor een verschil in RA (graden).
fn d_ra_text(d_deg: f64) -> String {
    let s = (d_deg.abs() * 240.0).round() as i64; // tijdseconden
    let sign = if d_deg < 0.0 { "−" } else { "+" };
    if s >= 3600 {
        format!("{sign}{}u{:02}m{:02}s", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{sign}{}m{:02}s", s / 60, s % 60)
    }
}

/// Afstand in de handigste eenheid.
fn dist_text(arcsec: f64) -> String {
    let a = arcsec.abs();
    if a >= 3600.0 {
        format!("{:.2}°", arcsec / 3600.0)
    } else if a >= 60.0 {
        format!("{:.1}′", arcsec / 60.0)
    } else {
        format!("{arcsec:.1}″")
    }
}

pub fn card_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.devices.solve.catalog.is_none() {
        let ctx = ui.ctx().clone();
        sh.solve_refresh_catalog(&ctx);
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        header(ui, p, sh);
        ui.add_space(4.0);
        catalog_block(ui, p, sh);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(2.0);
        actions(ui, p, sh);
        if let Some(r) = sh.devices.solve.last.clone() {
            ui.add_space(6.0);
            result_block(ui, p, sh, &r);
        }
        if sh.devices.solve.job.map(|j| j.0) == Some(Job::Centre)
            || sh.devices.solve.report.is_some()
            || !sh.devices.solve.steps.is_empty()
        {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(2.0);
            centre_block(ui, p, sh);
        }
        ui.add_space(6.0);
        history_block(ui, p, sh);
        settings_block(ui, p, sh);
    });
    sync_dialog(ui, p, sh);
}

fn header(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    ui.horizontal(|ui| {
        section(ui, p, tr!("PLATE SOLVING"));
        let s = &sh.devices.solve;
        match s.job.map(|j| j.0) {
            Some(Job::Centre) => chip(ui, p, tr!("Centreert"), p.accent),
            Some(Job::Sync) => chip(ui, p, tr!("Sync"), p.accent),
            Some(_) => chip(ui, p, tr!("Lost op"), p.accent),
            None => match (&s.last, &s.error) {
                (_, Some(_)) => chip(ui, p, tr!("Niet opgelost"), p.warning),
                (Some(_), None) => chip(ui, p, tr!("Opgelost"), p.good_text),
                _ => chip(ui, p, tr!("Klaar"), p.muted),
            },
        };
        if sh.solve_uses_sim() {
            chip(ui, p, tr!("Simulatorhemel"), p.series3);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(tr!("eigen solver · geen internet nodig"))
                    .size(11.5)
                    .color(p.faint),
            );
        });
    });
}

fn catalog_block(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let s = &sh.devices.solve;
    let src = download::Source::official();
    let Some(info) = s.catalog.clone() else {
        ui.label(RichText::new(tr!("Sterrencatalogus bekijken…")).color(p.muted));
        return;
    };
    let mut download = false;
    let mut cancel_dl = false;
    let mut verify = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Sterrencatalogus")).color(p.muted));
        let (text, col) = match (&info.status, &info.stars) {
            (Status::Present { .. }, Some((n, _, _))) => {
                (tr!("{n} sterren, klaar", n = thousands(*n)), p.good_text)
            }
            (Status::Other { .. }, Some((n, _, _))) => (
                tr!("eigen catalogus, {n} sterren", n = thousands(*n)),
                p.good_text,
            ),
            (Status::Partial { bytes }, _) => (
                tr!(
                    "onderbroken download ({a} van {b} MB)",
                    a = mb(*bytes),
                    b = mb(src.size)
                ),
                p.warning,
            ),
            (Status::Missing, _) => (
                tr!("nog niet gedownload ({a} MB)", a = mb(src.size)),
                p.warning,
            ),
            _ => (tr!("onleesbaar").to_string(), p.critical),
        };
        chip(ui, p, &text, col);
        let have = info.stars.is_some();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if s.download.is_some() {
                if ui.add(stop_button(p, tr!("Stoppen"), false)).clicked() {
                    cancel_dl = true;
                }
            } else if !info.env && (!have || matches!(info.status, Status::Partial { .. })) {
                let label = if matches!(info.status, Status::Partial { .. }) {
                    tr!("Verder downloaden")
                } else {
                    tr!("Downloaden")
                };
                if ui
                    .add(primary(p, label))
                    .on_hover_text(tr!(
                        "Eén keer ≈ 26 MB van GitHub; daarna lost Nightgazer zonder internet op."
                    ))
                    .clicked()
                {
                    download = true;
                }
            }
            if have
                && !info.env
                && ui
                    .add_enabled(!s.verify_busy, egui::Button::new(tr!("Controleren")))
                    .on_hover_text(tr!("Het controlegetal (SHA-256) van het bestand nagaan"))
                    .clicked()
            {
                verify = true;
            }
        });
    });
    if let Some((bytes, _)) = &s.download {
        let b = bytes.load(Ordering::Relaxed);
        let f = (b as f64 / src.size as f64).clamp(0.0, 1.0) as f32;
        ui.add(egui::ProgressBar::new(f).desired_height(8.0).fill(p.accent));
        ui.label(
            RichText::new(tr!(
                "Downloaden: {a} van {b} MB ({c}%)",
                a = mb(b),
                b = mb(src.size),
                c = format!("{:.0}", f * 100.0)
            ))
            .size(12.0)
            .color(p.muted),
        );
    }
    if let Some(e) = &s.download_error {
        ui.add(egui::Label::new(RichText::new(e).size(12.0).color(p.critical)).wrap());
    }
    let mut line = info.path.display().to_string();
    if let Some((_, lo, hi)) = info.stars {
        line = format!(
            "{line} · {}",
            tr!(
                "magnitude {a} tot {b}",
                a = format!("{lo:.1}"),
                b = format!("{hi:.1}")
            )
        );
    }
    ui.add(
        egui::Label::new(
            RichText::new(line)
                .size(11.0)
                .family(egui::FontFamily::Monospace)
                .color(p.faint),
        )
        .truncate(),
    )
    .on_hover_text(info.path.display().to_string());
    if info.stars.is_none() && s.download.is_none() && !info.env {
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "Nodig om echte opnames op te lossen: één keer ≈ 26 MB van GitHub (2,6 miljoen sterren uit Hipparcos en Tycho-2). Daarna lost Nightgazer op zonder internet."
                ))
                .size(12.0)
                .color(p.muted),
            )
            .wrap(),
        );
    }
    if info.env {
        ui.label(
            RichText::new(tr!("Pad uit NACHTWACHT_STERRENCATALOGUS."))
                .size(11.0)
                .color(p.faint),
        );
    }
    if let Some(e) = &info.error {
        ui.label(RichText::new(e).size(12.0).color(p.critical));
    }
    match &s.verified {
        Some(Ok(true)) => {
            ui.label(
                RichText::new(tr!("Controlegetal klopt: het bestand is compleet."))
                    .size(12.0)
                    .color(p.good_text),
            );
        }
        Some(Ok(false)) => {
            ui.label(
                RichText::new(tr!(
                    "Het controlegetal klopt niet. Verwijder het bestand en download opnieuw."
                ))
                .size(12.0)
                .color(p.critical),
            );
        }
        Some(Err(e)) => {
            ui.label(RichText::new(e).size(12.0).color(p.critical));
        }
        None if s.verify_busy => {
            ui.label(RichText::new(tr!("Controleren…")).size(12.0).color(p.muted));
        }
        None => {}
    }
    if sh.solve_uses_sim() {
        ui.label(
            RichText::new(tr!(
                "De simulatorcamera lost op tegen de hemel van de simulator; de catalogus is nodig voor echte opnames."
            ))
            .size(11.5)
            .color(p.muted),
        );
    }
    if download {
        sh.solve_download(&ctx);
    }
    if cancel_dl {
        if let Some((_, c)) = &sh.devices.solve.download {
            c.cancel();
        }
    }
    if verify {
        sh.solve_verify(&ctx);
    }
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let sep = if matches!(nachtwacht_i18n::lang(), nachtwacht_i18n::Lang::En) {
        ','
    } else {
        '.'
    };
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    out
}

fn actions(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let cam = sh.devices.connected(DeviceKind::Camera);
    let mount = sh.devices.connected(DeviceKind::Mount);
    let has_cat = sh.solve_uses_sim()
        || sh
            .devices
            .solve
            .catalog
            .as_ref()
            .is_some_and(|c| c.stars.is_some());
    let busy = sh.devices.solve.busy();
    let cam_busy = sh.devices.cam.busy()
        || sh.devices.snap.camera.as_ref().is_some_and(|c| {
            matches!(
                c.state.activity,
                Activity::Exposing { .. } | Activity::Downloading
            )
        });
    let has_frame = sh.devices.cam.last_frame.is_some()
        || sh.devices.hub().is_some_and(|h| h.latest_frame().is_some());
    let why = if !has_cat {
        Some(tr!("Download eerst de sterrencatalogus"))
    } else if !cam {
        Some(tr!("Verbind eerst een camera"))
    } else if cam_busy {
        Some(tr!("De camera is bezig"))
    } else {
        None
    };
    let mut solve_last = false;
    let mut expose = false;
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        let r = ui.add_enabled(
            why.is_none() && !busy,
            primary(p, tr!("Opname maken en oplossen")).min_size(egui::vec2(0.0, 30.0)),
        );
        let r = r.on_hover_text(tr!(
            "Belicht {s} s met de camera, zoekt de sterren en bepaalt waar de telescoop werkelijk staat",
            s = format!("{}", sh.devices.solve.settings.exposure_s)
        ));
        if let Some(w) = why {
            r.clone().on_disabled_hover_text(w);
        }
        expose = r.clicked();
        let r = ui.add_enabled(
            has_cat && has_frame && !busy,
            egui::Button::new(tr!("Los laatste opname op")).min_size(egui::vec2(0.0, 30.0)),
        );
        solve_last = r.clicked();
        if busy
            && ui
                .add(stop_button(p, tr!("Afbreken"), false).min_size(egui::vec2(0.0, 30.0)))
                .clicked()
        {
            cancel = true;
        }
    });
    if !mount {
        ui.label(
            RichText::new(tr!(
                "Zonder montering wordt de hele hemel afgezocht (langzamer); sync en centreren hebben een montering nodig."
            ))
            .size(11.5)
            .color(p.faint),
        );
    }
    // voortgang
    let s = &sh.devices.solve;
    if let Some((job, t0)) = s.job {
        let el = t0.elapsed().as_secs_f32();
        let text = match job {
            Job::ExposeSolve => {
                match sh
                    .devices
                    .snap
                    .camera
                    .as_ref()
                    .map(|c| c.state.activity.clone())
                {
                    Some(Activity::Exposing { progress, seconds }) => tr!(
                        "Belichten: nog {a} s",
                        a = format!("{:.1}", (1.0 - progress) * seconds)
                    ),
                    Some(Activity::Downloading) => tr!("Beeld ophalen…").to_string(),
                    _ => solving_text(s, el),
                }
            }
            Job::Solve => solving_text(s, el),
            Job::Centre => tr!("Centreren loopt… ({a} s)", a = format!("{el:.0}")),
            Job::Sync => tr!("Synchroniseren…").to_string(),
        };
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(14.0).color(p.accent));
            ui.label(RichText::new(text).size(12.5).color(p.muted));
        });
        if let Some(pr) = *lockp(&s.progress) {
            if pr.blind {
                ui.add(
                    egui::ProgressBar::new(pr.fraction as f32)
                        .desired_height(6.0)
                        .fill(p.accent),
                );
            }
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
    if let Some(e) = &s.error {
        ui.add(egui::Label::new(RichText::new(e).size(12.5).color(p.critical)).wrap());
    }
    if let Some((m, err)) = &s.message {
        ui.add(
            egui::Label::new(RichText::new(m).size(12.5).color(if *err {
                p.warning
            } else {
                p.good_text
            }))
            .wrap(),
        );
    }
    if expose {
        sh.solve_expose(&ctx);
    }
    if solve_last {
        sh.solve_last_frame(&ctx);
    }
    if cancel {
        sh.solve_cancel();
    }
}

fn solving_text(s: &SolveUi, el: f32) -> String {
    match *lockp(&s.progress) {
        Some(pr) if pr.blind => tr!(
            "Hele hemel afzoeken: {a}% ({b} s)",
            a = format!("{:.0}", pr.fraction * 100.0),
            b = format!("{el:.0}")
        ),
        _ => tr!(
            "Sterren zoeken en oplossen… ({a} s)",
            a = format!("{el:.0}")
        ),
    }
}

fn result_block(ui: &mut Ui, p: &Palette, sh: &mut Shared, r: &SolveRecord) {
    let ctx = ui.ctx().clone();
    let sol = &r.solution;
    ui.horizontal(|ui| {
        section(ui, p, tr!("RESULTAAT"));
        ui.label(
            RichText::new(format!(
                "{} · {}",
                hms(r.time),
                tr!("catalogus: {c}", c = r.catalog)
            ))
            .size(11.5)
            .color(p.faint),
        );
    });
    let (jra, jdec) = r.centre_jnow();
    let mut rot = Pair::new(
        tr!("Draaiing"),
        format!(
            "{:.2}°{}",
            sol.rotation_deg,
            if sol.mirrored {
                tr!(" · gespiegeld")
            } else {
                ""
            }
        ),
    );
    rot.hover = Some(tr!("Positiehoek van boven in het beeld, van noord via oost").to_string());
    let mut items = vec![
        Pair::new(
            tr!("Midden (J2000)"),
            format!("{}  {}", ra_fmt(sol.ra_deg / 15.0), fmt_dec(sol.dec_deg)),
        ),
        Pair::new(
            tr!("Midden (van de dag)"),
            format!("{}  {}", ra_fmt(jra / 15.0), fmt_dec(jdec)),
        ),
        rot,
        Pair::new(
            tr!("Veld"),
            format!("{:.2}° × {:.2}°", sol.field_width_deg, sol.field_height_deg),
        ),
    ];
    let mut scale = Pair::new(tr!("Schaal"), format!("{:.3}″/px", sol.scale_arcsec));
    if let Some(f) = r.focal_implied_mm {
        scale.value = format!("{} · {:.0} mm", scale.value, f);
        scale.hover = Some(tr!(
            "Brandpuntsafstand die bij deze schaal hoort; ingesteld: {a} mm",
            a = format!("{:.0}", r.focal_setting_mm)
        ));
    }
    let mismatch = r.focal_mismatch().filter(|m| m.abs() > 0.02);
    if mismatch.is_some() {
        scale.color = Some(p.warning);
    }
    items.push(scale);
    let mut stars = Pair::new(
        tr!("Sterren"),
        tr!(
            "{n} gekoppeld · rms {r}″",
            n = sol.matched,
            r = format!("{:.2}", sol.rms_arcsec)
        ),
    );
    if sol.rms_arcsec > 2.0 * sol.scale_arcsec {
        stars.color = Some(p.warning);
    }
    items.push(stars);
    items.push(Pair::new(
        tr!("Tijd"),
        format!(
            "{:.2} s{}",
            r.duration.as_secs_f64(),
            if sol.blind {
                tr!(" · blind gevonden")
            } else {
                ""
            }
        ),
    ));
    if let Some(o) = &r.mount_offset {
        let mut it = Pair::new(
            tr!("Montering ernaast"),
            format!(
                "{} · ΔRA {} · ΔDec {}",
                dist_text(o.separation_arcsec),
                d_ra_text(-o.d_ra_deg),
                dist_text(-o.d_dec_deg * 3600.0)
            ),
        );
        it.hover = Some(
            tr!(
                "Opgelost midden min positie van de montering: {e} oost, {n} noord",
                e = dist_text(o.east_arcsec),
                n = dist_text(o.north_arcsec)
            )
            .to_string(),
        );
        if o.separation_arcsec > sh.devices.solve.settings.sync_limit_deg * 3600.0 {
            it.color = Some(p.critical);
        } else if o.separation_arcsec > 300.0 {
            it.color = Some(p.warning);
        }
        items.push(it);
    } else {
        items.push(Pair::new(tr!("Montering ernaast"), tr!("geen montering")));
    }
    pairs_grid(ui, p, "platesolve-uitkomst", &items);
    if let Some(m) = mismatch {
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "De gemeten brandpuntsafstand ({a} mm) wijkt {b}% af van de instelling ({c} mm). Pas hem aan in Instellingen › Uitrusting, dan klopt ook het beeldveld bij Doelen en Kadreren.",
                    a = format!("{:.0}", r.focal_implied_mm.unwrap_or(0.0)),
                    b = format!("{:+.1}", m * 100.0),
                    c = format!("{:.0}", r.focal_setting_mm)
                ))
                .size(12.0)
                .color(p.warning),
            )
            .wrap(),
        );
    }
    ui.add_space(6.0);
    // sync en centreren
    let mount = sh.devices.connected(DeviceKind::Mount);
    let busy = sh.devices.solve.busy();
    let target = sh.devices.mount.target.clone();
    let mut sync = false;
    let mut centre = false;
    ui.horizontal_wrapped(|ui| {
        let r = ui
            .add_enabled(mount && !busy, egui::Button::new(tr!("Synchroniseer montering…")))
            .on_hover_text(tr!(
                "Vertel de montering dat hij op het opgeloste midden staat (J2000, omgerekend naar het stelsel van de montering)"
            ));
        sync = r.clicked();
        let label = match &target {
            Some(t) if !t.name.is_empty() => tr!("Centreer op {a}…", a = t.name),
            Some(_) => tr!("Centreer op het doel…").to_string(),
            None => tr!("Centreer…").to_string(),
        };
        let r = ui
            .add_enabled(
                mount && !busy && target.is_some(),
                egui::Button::new(label),
            )
            .on_disabled_hover_text(tr!("Kies eerst een doel bij Montering › Richten"));
        centre = r.clicked();
        ui.separator();
        let mut ch = false;
        ch |= check(ui, p, &mut sh.devices.solve.show_stars, tr!("Sterren")).changed();
        ch |= check(ui, p, &mut sh.devices.solve.show_objects, tr!("Objecten")).changed();
        ch |= check(ui, p, &mut sh.devices.solve.show_compass, tr!("Noord/oost")).changed();
        if ch {
            sh.dev_save();
        }
    });
    if sync {
        sh.solve_sync(&ctx, false);
    }
    if centre {
        if let Some(t) = target {
            sh.devices.mount.confirm = Some(super::mount::Confirm::Centre(t));
        }
    }
}

fn step_icon(k: StepKind) -> &'static str {
    match k {
        StepKind::GuidingStopped => "⏸",
        StepKind::Slew | StepKind::Correct => "↗",
        StepKind::Settle => "…",
        StepKind::Expose => "◉",
        StepKind::Solve => "✦",
        StepKind::Sync => "⟲",
        StepKind::Done => "✔",
        StepKind::Failed => "✖",
    }
}

fn centre_block(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let s = &sh.devices.solve;
    ui.horizontal(|ui| {
        section(ui, p, tr!("CENTREREN"));
        if let Some(t) = &s.centre_target {
            ui.label(
                RichText::new(format!(
                    "{} · {}  {}",
                    if t.name.is_empty() {
                        tr!("eigen coördinaten")
                    } else {
                        t.name.as_str()
                    },
                    ra_fmt(t.ra_h),
                    fmt_dec(t.dec)
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        let set = &s.settings;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(tr!(
                    "tolerantie {a}″ · hoogstens {b} opnames · {c}",
                    a = format!("{:.0}", set.centre_tolerance_arcsec),
                    b = set.centre_attempts,
                    c = set.centre_method.label().to_lowercase()
                ))
                .size(11.0)
                .color(p.faint),
            );
        });
    });
    // pogingen als kleine balkjes: afstand tot het doel per opname
    let atts: Vec<(u32, f64)> = match &s.report {
        Some(r) => r
            .attempts
            .iter()
            .map(|a| (a.n, a.offset.separation_arcsec))
            .collect(),
        None => s.live.clone(),
    };
    if let Some(r) = &s.report {
        let (txt, col) = match r.outcome {
            CentreOutcome::Centred => (r.summary(), p.good_text),
            CentreOutcome::Cancelled => (r.summary(), p.muted),
            _ => (r.summary(), p.warning),
        };
        ui.add(egui::Label::new(RichText::new(txt).color(col).strong()).wrap());
        if r.guiding_stopped {
            ui.label(
                RichText::new(tr!(
                    "Het geleiden is voor het centreren gestopt; start het opnieuw op de kaart Geleiden."
                ))
                .size(12.0)
                .color(p.warning),
            );
        }
    }
    {
        if !atts.is_empty() {
            let tol = s.settings.centre_tolerance_arcsec;
            let max = atts.iter().map(|a| a.1).fold(tol * 2.0, f64::max).max(1.0);
            egui::Grid::new("centreer-pogingen")
                .num_columns(3)
                .spacing([10.0, 3.0])
                .show(ui, |ui| {
                    for (n, d) in &atts {
                        ui.label(
                            RichText::new(tr!("opname {n}", n = n))
                                .size(12.0)
                                .color(p.muted),
                        );
                        let w = 220.0;
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(w, 10.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 3.0, p.surface2);
                        // logaritmisch, zodat 30′ en 10″ allebei te zien zijn
                        let f = ((1.0 + d).ln() / (1.0 + max).ln()).clamp(0.02, 1.0) as f32;
                        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(w * f, 10.0));
                        let col = if *d <= tol { p.good } else { p.accent };
                        ui.painter().rect_filled(bar, 3.0, col);
                        let tx = rect.left() + w * ((1.0 + tol).ln() / (1.0 + max).ln()) as f32;
                        ui.painter().line_segment(
                            [
                                egui::pos2(tx, rect.top() - 2.0),
                                egui::pos2(tx, rect.bottom() + 2.0),
                            ],
                            egui::Stroke::new(1.0, p.ink),
                        );
                        ui.label(
                            RichText::new(dist_text(*d))
                                .family(egui::FontFamily::Monospace)
                                .size(12.0)
                                .color(if *d <= tol { p.good_text } else { p.ink }),
                        );
                        ui.end_row();
                    }
                });
        }
    }
    // stappenlogboek
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(p.surface2)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if s.steps.is_empty() {
                ui.label(
                    RichText::new(tr!("Wacht op de eerste stap…"))
                        .size(12.0)
                        .color(p.muted),
                );
            }
            for st in s
                .steps
                .iter()
                .rev()
                .take(14)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(
                        RichText::new(hms(st.time))
                            .size(11.5)
                            .family(egui::FontFamily::Monospace)
                            .color(p.faint),
                    );
                    let col = match st.kind {
                        StepKind::Done => p.good_text,
                        StepKind::Failed | StepKind::GuidingStopped => p.warning,
                        _ => p.accent,
                    };
                    ui.label(RichText::new(step_icon(st.kind)).size(12.0).color(col));
                    if st.attempt > 0 {
                        ui.label(
                            RichText::new(format!("#{}", st.attempt))
                                .size(11.5)
                                .family(egui::FontFamily::Monospace)
                                .color(p.muted),
                        );
                    }
                    ui.add(
                        egui::Label::new(RichText::new(&st.text).size(12.0).color(p.ink)).wrap(),
                    );
                });
            }
        });
}

fn history_block(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some((_, svc)) = sh.devices.solve.service.clone() else {
        return;
    };
    let hist = svc.history();
    if hist.is_empty() {
        return;
    }
    egui::CollapsingHeader::new(
        RichText::new(tr!("Geschiedenis ({n})", n = hist.len()))
            .size(12.5)
            .color(p.muted),
    )
    .id_salt("platesolve-geschiedenis")
    .show(ui, |ui| {
        egui::Grid::new("platesolve-hist")
            .num_columns(6)
            .striped(true)
            .spacing([12.0, 3.0])
            .show(ui, |ui| {
                for h in [
                    tr!("Tijd"),
                    tr!("Midden (J2000)"),
                    tr!("Draaiing"),
                    tr!("Montering ernaast"),
                    tr!("Sterren"),
                    tr!("Duur"),
                ] {
                    ui.label(RichText::new(h).size(11.5).color(p.faint));
                }
                ui.end_row();
                let mono = |t: String, c: Color32| {
                    RichText::new(t)
                        .size(11.5)
                        .family(egui::FontFamily::Monospace)
                        .color(c)
                };
                for e in hist.iter().rev().take(12) {
                    ui.label(mono(hms(e.time), p.muted));
                    match &e.result {
                        Ok(r) => {
                            let s = &r.solution;
                            ui.label(mono(
                                format!("{} {}", ra_fmt(s.ra_deg / 15.0), fmt_dec(s.dec_deg)),
                                p.ink,
                            ));
                            ui.label(mono(format!("{:.1}°", s.rotation_deg), p.ink));
                            ui.label(mono(
                                r.mount_offset
                                    .map(|o| dist_text(o.separation_arcsec))
                                    .unwrap_or_else(|| "–".into()),
                                p.ink,
                            ));
                            ui.label(mono(s.matched.to_string(), p.ink));
                        }
                        Err(err) => {
                            ui.add(
                                egui::Label::new(RichText::new(err).size(11.5).color(p.warning))
                                    .truncate(),
                            )
                            .on_hover_text(err.as_str());
                            ui.label("");
                            ui.label("");
                            ui.label("");
                        }
                    }
                    ui.label(mono(format!("{:.1} s", e.duration.as_secs_f64()), p.muted));
                    ui.end_row();
                }
            });
    });
}

fn settings_block(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let tol_note = tr!("Centreren is klaar binnen deze afstand. 30″ is 16 pixels bij 1,85″/px.");
    let limit_note =
        tr!("Verder dan dit van de montering: om bevestiging vragen (en centreren stopt)");
    let settle_note = tr!("Na richten wachten tot de montering stil staat");
    let downsample_note =
        tr!("Beeld verkleinen voor het zoeken van sterren; automatisch: lange zijde ≈ 3000 pixels");
    let method_note = tr!(
        "Sync: de montering leert zijn fout (zoals NINA). Verschuiven: het model van de montering blijft onaangeroerd."
    );
    let blind_note = tr!("Niets gevonden rond de montering: de hele hemel afzoeken");
    let frame_note = tr!("Belichting en binning voor Opname maken en oplossen en voor centreren");
    let r = egui::CollapsingHeader::new(
        RichText::new(tr!("Instellingen voor oplossen en centreren"))
            .size(12.5)
            .color(p.muted),
    )
    .id_salt("platesolve-instellingen")
    .open(sh.devices.solve.show_settings.then_some(true))
    .show(ui, |ui| {
        let s = &mut sh.devices.solve.settings;
        let mut ch = false;
        let label = |ui: &mut Ui, t: &str, tip: &str| {
            ui.label(RichText::new(t).color(p.muted)).on_hover_text(tip);
        };
        let two = ui.available_width() > 640.0;
        let mut left = |ui: &mut Ui, ch: &mut bool| {
            section(ui, p, tr!("OPLOSSEN"));
            egui::Grid::new("ps-set-a")
                .num_columns(2)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    label(
                        ui,
                        tr!("Zoekstraal"),
                        tr!("Zo ver van de positie van de montering wordt gezocht"),
                    );
                    *ch |= ui
                        .add(
                            egui::DragValue::new(&mut s.radius_deg)
                                .range(0.5..=90.0)
                                .speed(0.1)
                                .suffix("°"),
                        )
                        .changed();
                    ui.end_row();
                    label(
                        ui,
                        tr!("Tijdslimiet"),
                        tr!("Daarna stoppen zonder oplossing"),
                    );
                    *ch |= ui
                        .add(
                            egui::DragValue::new(&mut s.timeout_s)
                                .range(5.0..=600.0)
                                .speed(1.0)
                                .suffix(" s"),
                        )
                        .changed();
                    ui.end_row();
                    label(
                        ui,
                        tr!("Schaaltolerantie"),
                        tr!("Zoveel mag de pixelschaal van de optiek in de instellingen afwijken"),
                    );
                    let mut pct = s.scale_tolerance * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct)
                                .range(1.0..=50.0)
                                .speed(0.5)
                                .suffix(" %"),
                        )
                        .changed()
                    {
                        s.scale_tolerance = pct / 100.0;
                        *ch = true;
                    }
                    ui.end_row();
                    label(ui, tr!("Verkleinen"), downsample_note);
                    let name = |d: usize| {
                        if d == 0 {
                            tr!("automatisch").to_string()
                        } else {
                            format!("{d}×")
                        }
                    };
                    egui::ComboBox::from_id_salt("ps-verkleinen")
                        .selected_text(name(s.downsample))
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for d in [0usize, 1, 2, 3, 4] {
                                *ch |= ui.selectable_value(&mut s.downsample, d, name(d)).changed();
                            }
                        });
                    ui.end_row();
                    label(ui, tr!("Blind zoeken"), blind_note);
                    *ch |= check(ui, p, &mut s.blind_fallback, tr!("als terugval")).changed();
                    ui.end_row();
                    label(ui, tr!("Oplosopname"), frame_note);
                    ui.horizontal(|ui| {
                        *ch |= ui
                            .add(
                                egui::DragValue::new(&mut s.exposure_s)
                                    .range(0.1..=120.0)
                                    .speed(0.1)
                                    .suffix(" s"),
                            )
                            .changed();
                        egui::ComboBox::from_id_salt("ps-bin")
                            .selected_text(format!("bin {}", s.bin))
                            .width(70.0)
                            .show_ui(ui, |ui| {
                                for b in 1..=4u8 {
                                    *ch |= ui
                                        .selectable_value(&mut s.bin, b, format!("bin {b}"))
                                        .changed();
                                }
                            });
                    });
                    ui.end_row();
                });
        };
        let mut right = |ui: &mut Ui, ch: &mut bool| {
            section(ui, p, tr!("SYNC EN CENTREREN"));
            egui::Grid::new("ps-set-b")
                .num_columns(2)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    label(ui, tr!("Tolerantie"), tol_note);
                    *ch |= ui
                        .add(
                            egui::DragValue::new(&mut s.centre_tolerance_arcsec)
                                .range(2.0..=3600.0)
                                .speed(1.0)
                                .suffix("″"),
                        )
                        .changed();
                    ui.end_row();
                    label(ui, tr!("Pogingen"), tr!("Hoogstens zoveel opnames"));
                    *ch |= ui
                        .add(egui::DragValue::new(&mut s.centre_attempts).range(1..=20))
                        .changed();
                    ui.end_row();
                    label(ui, tr!("Methode"), method_note);
                    egui::ComboBox::from_id_salt("ps-methode")
                        .selected_text(s.centre_method.label())
                        .width(230.0)
                        .show_ui(ui, |ui| {
                            for m in [CentreMethod::Sync, CentreMethod::Offset] {
                                *ch |= ui
                                    .selectable_value(&mut s.centre_method, m, m.label())
                                    .changed();
                            }
                        });
                    ui.end_row();
                    label(ui, tr!("Wachttijd"), settle_note);
                    *ch |= ui
                        .add(
                            egui::DragValue::new(&mut s.settle_s)
                                .range(0.0..=60.0)
                                .speed(0.2)
                                .suffix(" s"),
                        )
                        .changed();
                    ui.end_row();
                    label(ui, tr!("Sync-grens"), limit_note);
                    *ch |= ui
                        .add(
                            egui::DragValue::new(&mut s.sync_limit_deg)
                                .range(0.1..=180.0)
                                .speed(0.1)
                                .suffix("°"),
                        )
                        .changed();
                    ui.end_row();
                });
        };
        if two {
            let col = (ui.available_width() - 24.0) / 2.0;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(col);
                    left(ui, &mut ch);
                });
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_width(col);
                    right(ui, &mut ch);
                });
            });
        } else {
            left(ui, &mut ch);
            ui.add_space(6.0);
            right(ui, &mut ch);
        }
        if crate::widgets::compact(ui, tr!("Standaardwaarden")).clicked() {
            *s = SolveSettings::default();
            ch = true;
        }
        ch
    });
    if r.body_returned == Some(true) {
        sh.dev_save();
    }
}

fn sync_dialog(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(text) = sh.devices.solve.confirm_sync.clone() else {
        return;
    };
    let mut go = false;
    let mut cancel = false;
    let r = egui::Modal::new(egui::Id::unique("platesolve-sync")).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.label(
            RichText::new(tr!("Toch synchroniseren?"))
                .size(18.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.label(RichText::new(text).color(p.warning));
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "Een sync zo ver weg wijst meestal op een verkeerde tijd, datum of plaats in de montering, of een verkeerde oplossing. Na een verkeerde sync richt de montering overal naast."
            ))
            .color(p.ink),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add(primary(p, tr!("Ja, toch sync")).min_size(egui::vec2(150.0, 32.0)))
                .clicked()
            {
                go = true;
            }
            if ui.button(tr!("Annuleren")).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() {
        cancel = true;
    }
    if go {
        sh.devices.solve.confirm_sync = None;
        let ctx = ui.ctx().clone();
        sh.solve_sync(&ctx, true);
    } else if cancel {
        sh.devices.solve.confirm_sync = None;
    }
}

// ───────────────────────────── overlay ─────────────────────────────

/// Teken de oplossing over het camerabeeld: gekoppelde sterren, objecten met naam, noord en
/// oost. `rect`: waar het beeld staat; `uv`: zichtbaar deel (zoom); `size` en `start` van de
/// getoonde opname (de overlay hoort alleen bij dezelfde opname).
pub fn overlay(
    ui: &Ui,
    p: &Palette,
    sh: &Shared,
    rect: egui::Rect,
    uv: egui::Rect,
    size: (u32, u32),
    start: DateTime<Utc>,
) {
    let s = &sh.devices.solve;
    let Some(r) = &s.last else { return };
    if r.time != start || r.size != size {
        return;
    }
    let (w, h) = (size.0 as f32, size.1 as f32);
    let to_screen = |x: f64, y: f64| -> egui::Pos2 {
        let u = (x as f32 + 0.5) / w;
        let v = (y as f32 + 0.5) / h;
        egui::pos2(
            rect.left() + (u - uv.min.x) / uv.width() * rect.width(),
            rect.top() + (v - uv.min.y) / uv.height() * rect.height(),
        )
    };
    let painter = ui.painter_at(rect);
    let px_per_img = rect.width() / (uv.width() * w);
    if s.show_stars {
        let col = p.good;
        for st in r.stars.iter().filter(|s| s.matched) {
            let c = to_screen(st.x, st.y);
            painter.circle_stroke(
                c,
                (7.0 * px_per_img).clamp(4.0, 14.0),
                egui::Stroke::new(1.2, col),
            );
        }
    }
    let sol = &r.solution;
    if s.show_objects {
        let radius = (sol.field_width_deg.hypot(sol.field_height_deg)) / 2.0;
        for f in nachtwacht_core::catalog::search_objects() {
            let t = &f.target;
            let d = nachtwacht_solve::coords::separation_deg(
                sol.ra_deg,
                sol.dec_deg,
                t.ra_h * 15.0,
                t.dec_d,
            );
            if d > radius + t.size_w.max(t.size_h) / 120.0 {
                continue;
            }
            // te kleine of te zwakke objecten niet: dat wordt een woud van namen
            let big = t.size_w.max(t.size_h) * 60.0 / sol.scale_arcsec > 25.0;
            if !big && t.mag > 11.0 {
                continue;
            }
            let Some((x, y)) = sol.sky_to_pixel(t.ra_h * 15.0, t.dec_d) else {
                continue;
            };
            let c = to_screen(x, y);
            let rr =
                ((t.size_w.max(t.size_h) * 30.0 / sol.scale_arcsec) as f32 * px_per_img).max(8.0);
            painter.circle_stroke(c, rr, egui::Stroke::new(1.0, p.series3));
            let name = if t.common.is_empty() {
                t.name.clone()
            } else {
                format!("{} · {}", t.name, nachtwacht_i18n::t_dyn(&t.common))
            };
            // naam rechtsboven de cirkel, of linksboven als hij anders buiten het beeld valt
            let g = painter.layout_no_wrap(name, egui::FontId::proportional(12.0), p.series3);
            let mut at = c + egui::vec2(rr * 0.72 + 4.0, -rr * 0.72 - 2.0 - g.size().y);
            if at.x + g.size().x > rect.right() - 4.0 {
                at.x = c.x - rr * 0.72 - 4.0 - g.size().x;
            }
            painter.galley(at, g, p.series3);
        }
    }
    if s.show_compass {
        // noord en oost uit de WCS, in de hoek linksboven van het zichtbare deel
        let (cx, cy) = (sol.width as f64 / 2.0, sol.height as f64 / 2.0);
        let (ra, dec) = sol.pixel_to_sky(cx, cy);
        let step = 0.05;
        let n = sol.sky_to_pixel(ra, (dec + step).min(89.999));
        let e = sol.sky_to_pixel(ra + step / dec.to_radians().cos().max(0.05), dec);
        if let (Some(n), Some(e)) = (n, e) {
            let dir = |q: (f64, f64)| {
                let v = egui::vec2((q.0 - cx) as f32, (q.1 - cy) as f32);
                v / v.length().max(1e-6)
            };
            let o = rect.left_top() + egui::vec2(44.0, 44.0);
            let len = 30.0;
            for (d, name) in [(dir(n), tr!("N")), (dir(e), tr!("O"))] {
                painter.arrow(o, d * len, egui::Stroke::new(1.6, p.accent));
                painter.text(
                    o + d * (len + 9.0),
                    egui::Align2::CENTER_CENTER,
                    name,
                    egui::FontId::proportional(12.5),
                    p.accent,
                );
            }
        }
    }
    // kleine legenda rechtsonder
    let txt = tr!(
        "{n} catalogussterren in beeld teruggevonden · draaiing {r}°",
        n = r.matched_overlay(),
        r = format!("{:.1}", sol.rotation_deg)
    );
    let galley = painter.layout_no_wrap(txt, egui::FontId::proportional(11.5), p.ink);
    let at = rect.right_bottom() - egui::vec2(10.0, 8.0) - galley.size();
    painter.rect_filled(
        egui::Rect::from_min_size(at, galley.size()).expand2(egui::vec2(6.0, 3.0)),
        4.0,
        p.page.gamma_multiply(0.85),
    );
    painter.galley(at, galley, p.ink);
}
