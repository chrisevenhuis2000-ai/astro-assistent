//! Proefdraaien: het hele plan tegen de ingebouwde simulator, met een versnelde klok, zonder
//! hardware. Gebruikt door de tests, `nachtwacht sequentie proef` en later de knop
//! *Proefdraaien*.
//!
//! De wereld begint kort voor het begin van de nacht; tijdens wachten en belichten springt de
//! klok vooruit ([`SimNightClock`]), daartussen loopt hij `clock_rate` keer zo snel als de
//! echte tijd (richten, centreren, PHD2). Een nacht van tien uur duurt zo enkele seconden.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use nachtwacht_devices::focus::FocusSettings;
use nachtwacht_devices::manager::{CancelToken, DeviceHub, HubOptions, SafetyLimits};
use nachtwacht_devices::phd2::fake::{FakePhd2, FakeState};
use nachtwacht_devices::phd2::{
    Guider, GuidingSettings, Phd2Client, Phd2Options, RecoverySettings,
};
use nachtwacht_devices::sim::{
    SimCamera, SimClock, SimConfig, SimFilterWheel, SimFlatPanel, SimFocuser, SimMount, SimRotator,
    World,
};
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use nachtwacht_solve::{OpticsHint, SimCatalog, SolveService, SolveSettings};

use crate::clock::SimNightClock;
use crate::engine::{Engine, Outcome, Rig, SeqEvent, Snapshot, StartOptions};
use crate::hooks::RecordingHooks;
use crate::model::{NightPlan, TimeRef};
use crate::sky::{NightTimes, Site};

/// Instellingen voor het proefdraaien.
#[derive(Debug, Clone)]
pub struct SimOptions {
    pub site: Site,
    /// Datum van de avond; standaard de nacht van vandaag.
    pub night: Option<NaiveDate>,
    /// Begin van de gesimuleerde klok; standaard 10 minuten voor het begin van het plan.
    pub start: Option<DateTime<Utc>>,
    /// Snelheid van de klok tussen het wachten door.
    pub clock_rate: f64,
    /// Sprong van de klok per wachtstap (seconden).
    pub jump_s: f64,
    /// Kleine sensor met hetzelfde beeldveld als een 6D op 731 mm (sneller tekenen).
    pub sensor: (u32, u32),
    /// Met een nagebootste PHD2 (geleiden, dither, herstel).
    pub guiding: bool,
    /// Met plate solving (simulatorcatalogus) voor centreren.
    pub solving: bool,
    /// Wijsfout van de montering (boogminuten), om centreren iets te doen te geven.
    pub pointing_error_arcmin: (f64, f64),
    /// Uitvoermap (standaard een tijdelijke map).
    pub output_root: Option<PathBuf>,
    /// Langste echte duur.
    pub timeout: StdDuration,
    /// Snelheid van de nagebootste PHD2.
    pub phd2_time_scale: f64,
    /// Proefdraaien: vragen (afdekken voor darks, flatpaneel) meteen met "gedaan"
    /// beantwoorden, zoals een gebruiker die erbij is. Uit: ze verlopen na hun wachttijd.
    pub answer_prompts: bool,
    /// Met een motorfocuser (en de autofocusinstellingen van de simulator). [`dry_run`] zet
    /// hem zelf aan als het plan scherpstelt.
    pub focuser: bool,
    /// Met een filterwiel (L, R, G, B, Ha, OIII, SII). [`dry_run`] zet het zelf aan als het
    /// plan filters noemt.
    pub filter_wheel: bool,
    /// Met een flatpaneel met klep: flats en darks gaan dan zonder vraag.
    pub flat_panel: bool,
    /// Met een rotator, voor de camerahoek van een kadrering.
    pub rotator: bool,
    /// Temperatuurverloop (°C per uur) van de gesimuleerde nacht.
    pub temp_drift_c_per_h: f64,
}

impl Default for SimOptions {
    fn default() -> Self {
        Self {
            site: Site::default(),
            night: None,
            start: None,
            clock_rate: 60.0,
            jump_s: 30.0,
            sensor: (456, 304),
            guiding: true,
            solving: true,
            pointing_error_arcmin: (10.0, -6.0),
            output_root: None,
            timeout: StdDuration::from_secs(600),
            phd2_time_scale: 400.0,
            answer_prompts: true,
            focuser: false,
            filter_wheel: false,
            flat_panel: false,
            rotator: false,
            temp_drift_c_per_h: 0.0,
        }
    }
}

/// Een gesimuleerde opstelling: wereld, hub, (nagebootste) PHD2 en de uitrusting voor de
/// engine.
pub struct SimRig {
    pub world: World,
    pub hub: Arc<DeviceHub>,
    pub phd2: Option<FakePhd2>,
    pub guider: Option<Arc<Guider>>,
    pub rig: Rig,
    pub hooks: Arc<RecordingHooks>,
}

impl SimRig {
    /// Bouw de opstelling, verbind alles en wacht tot de eerste status er is. De wereld begint
    /// op `start`.
    pub fn new(o: &SimOptions, start: DateTime<Utc>) -> Result<SimRig, String> {
        let (w, h) = o.sensor;
        let shrink = 5472.0 / w.max(1) as f64;
        let pixel = 6.54 * shrink;
        let world = World::new(SimConfig {
            clock: SimClock::scaled(start, o.clock_rate),
            lat_deg: o.site.lat_deg,
            lon_deg: o.site.lon_deg,
            elevation_m: o.site.elevation_m,
            sensor_width: w,
            sensor_height: h,
            pixel_um: pixel,
            // grotere pixels vangen meer hemel: zo blijft de achtergrond per pixel zoals bij
            // de echte sensor (anders loopt een lange belichting vol)
            sky_mag_arcsec2: 20.0 + 5.0 * shrink.max(1.0).log10(),
            pointing_error_arcmin: o.pointing_error_arcmin,
            seed: 11,
            ..SimConfig::default()
        });
        let wc = world.clone();
        let hub = Arc::new(DeviceHub::with_options(HubOptions {
            poll_idle: StdDuration::from_millis(20),
            poll_busy: StdDuration::from_millis(10),
            poll_exposing: StdDuration::from_millis(5),
            reconnect_min: StdDuration::from_millis(20),
            reconnect_max: StdDuration::from_millis(100),
            clock: Arc::new(move || wc.now()),
            ..HubOptions::default()
        }));
        hub.set_safety_limits(SafetyLimits {
            min_altitude_deg: o.site.min_altitude_deg,
            horizon: o.site.horizon.clone(),
            lat_deg: o.site.lat_deg,
            lon_deg: o.site.lon_deg,
        });
        hub.attach_mount(Box::new(SimMount::new(world.clone())));
        hub.attach_camera(Box::new(SimCamera::new(world.clone())));
        if o.focuser {
            hub.attach_focuser(Box::new(SimFocuser::new(world.clone())));
        }
        if o.filter_wheel {
            hub.attach_filter_wheel(Box::new(SimFilterWheel::new(world.clone())));
        }
        if o.flat_panel {
            hub.attach_flat_panel(Box::new(SimFlatPanel::new(world.clone())));
        }
        if o.rotator {
            hub.attach_rotator(Box::new(SimRotator::new(world.clone())));
        }
        let t = StdDuration::from_secs(10);
        if o.flat_panel {
            hub.connect_and_wait(DeviceKind::FlatPanel, t)
                .map_err(|e| e.to_string())?;
        }
        if o.rotator {
            hub.connect_and_wait(DeviceKind::Rotator, t)
                .map_err(|e| e.to_string())?;
        }
        if o.filter_wheel {
            hub.connect_and_wait(DeviceKind::FilterWheel, t)
                .map_err(|e| e.to_string())?;
        }
        hub.connect_and_wait(DeviceKind::Mount, t)
            .map_err(|e| e.to_string())?;
        hub.connect_and_wait(DeviceKind::Camera, t)
            .map_err(|e| e.to_string())?;
        if o.focuser {
            hub.connect_and_wait(DeviceKind::Focuser, t)
                .map_err(|e| e.to_string())?;
        }
        let end = Instant::now() + t;
        while hub.snapshot().camera.and_then(|c| c.caps).is_none()
            || hub.snapshot().mount.and_then(|m| m.status).is_none()
            || (o.focuser && hub.snapshot().focuser.and_then(|f| f.caps).is_none())
            || (o.filter_wheel && hub.snapshot().filter_wheel.and_then(|f| f.status).is_none())
            || (o.flat_panel && hub.snapshot().flat_panel.and_then(|f| f.status).is_none())
            || (o.rotator && hub.snapshot().rotator.and_then(|f| f.status).is_none())
        {
            if Instant::now() > end {
                return Err(tr!("de simulator antwoordt niet").to_string());
            }
            std::thread::sleep(StdDuration::from_millis(5));
        }
        let (phd2, guider) = if o.guiding {
            let mut st = FakeState::default();
            st.time_scale = o.phd2_time_scale;
            st.pixel_scale = Some(1.85 * 4.0);
            let fake = FakePhd2::start_on(0, st).map_err(|e| e.to_string())?;
            let client = Arc::new(Phd2Client::connect(Phd2Options {
                host: "127.0.0.1".into(),
                port: fake.port(),
                call_timeout: StdDuration::from_secs(5),
                reconnect_min: StdDuration::from_millis(20),
                reconnect_max: StdDuration::from_millis(100),
                poll_interval: StdDuration::from_millis(100),
                ..Phd2Options::default()
            }));
            let g = Guider::new(
                client.clone(),
                GuidingSettings {
                    settle_px: 1.5,
                    settle_time_s: 3.0,
                    settle_timeout_s: 60.0,
                    calibration_timeout_s: 120.0,
                    dither_every: 1,
                    recovery: RecoverySettings {
                        enabled: true,
                        wait_s: 0.3,
                        restart: true,
                        max_attempts: 3,
                    },
                    ..GuidingSettings::default()
                },
            );
            let end = Instant::now() + StdDuration::from_secs(10);
            while !(client.status().connected() && client.status().state_known) {
                if Instant::now() > end {
                    return Err(tr!("de nagebootste PHD2 antwoordt niet").to_string());
                }
                std::thread::sleep(StdDuration::from_millis(5));
            }
            (Some(fake), Some(g))
        } else {
            (None, None)
        };
        let hooks = Arc::new(RecordingHooks::default());
        let c = world.config();
        let mut rig = Rig::new(hub.clone());
        rig.guider = guider.clone();
        rig.site = o.site.clone();
        rig.clock = Arc::new(SimNightClock {
            jump_s: o.jump_s,
            temp_drift_c_per_h: o.temp_drift_c_per_h,
            ..SimNightClock::new(world.clone())
        });
        rig.focus = FocusSettings {
            exposure_s: 2.0,
            points: 7,
            min_stars: 3,
            region_pct: 90,
            ..FocusSettings::default()
        };
        rig.hooks = hooks.clone();
        rig.optics = OpticsHint {
            focal_mm: c.focal_length_mm,
            pixel_um: c.pixel_um,
        };
        rig.focus_optics = (c.focal_length_mm, c.aperture_mm);
        rig.solve_settings = SolveSettings {
            settle_s: 0.0,
            exposure_s: 4.0,
            timeout_s: 20.0,
            blind_fallback: false,
            centre_attempts: 4,
            ..SolveSettings::default()
        };
        if o.solving {
            rig.solver = Some(Arc::new(SolveService::new(Arc::new(SimCatalog))));
        }
        rig.capture.telescope = Some(tr!("Simulator").to_string());
        rig.capture.focal_length_mm = Some(c.focal_length_mm);
        rig.capture.site = Some((o.site.lat_deg, o.site.lon_deg, o.site.elevation_m));
        rig.free_bytes = Arc::new(|_| Some(500_000_000_000));
        Ok(SimRig {
            world,
            hub,
            phd2,
            guider,
            rig,
            hooks,
        })
    }
}

impl Drop for SimRig {
    fn drop(&mut self) {
        if let Some(g) = &self.guider {
            g.close();
        }
        self.hub.stop_all();
        let _ = self.hub.wait_idle(
            DeviceKind::Mount,
            StdDuration::from_millis(200),
            &CancelToken::new(),
        );
    }
}

/// Uitkomst van een proefnacht.
#[derive(Debug, Clone)]
pub struct SimReport {
    pub outcome: Option<Outcome>,
    pub events: Vec<SeqEvent>,
    pub snapshot: Snapshot,
    pub night_dir: Option<PathBuf>,
    /// Echte duur.
    pub wall: StdDuration,
}

impl SimReport {
    /// De tijdlijn als regels "HH:MM  tekst" (plaatselijke tijd van het plan).
    pub fn timeline(&self, utc_offset_min: i32) -> Vec<String> {
        let tz = chrono::FixedOffset::east_opt(utc_offset_min * 60)
            .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("0"));
        self.events
            .iter()
            .filter(|e| !matches!(e.kind, crate::engine::EventKind::State(_)))
            .map(|e| {
                format!(
                    "{}  {}",
                    e.time.with_timezone(&tz).format("%H:%M:%S"),
                    e.text
                )
            })
            .collect()
    }
}

/// Het begin van de gesimuleerde klok voor dit plan: 10 minuten voor het begin van de nacht.
pub fn default_start(plan: &NightPlan, site: &Site, date: NaiveDate) -> DateTime<Utc> {
    let night = NightTimes::compute(site, date, plan.options.utc_offset_min);
    plan.start
        .not_before
        .as_ref()
        .and_then(|p| night.resolve(p))
        .unwrap_or_else(|| night.moment(TimeRef::AstronomicalDusk))
        - Duration::minutes(10)
}

/// Draai het plan helemaal tegen de simulator. `on_event` krijgt elke gebeurtenis zodra hij
/// er is (voor een voortgangslog).
pub fn dry_run(
    plan: &NightPlan,
    o: &SimOptions,
    mut on_event: impl FnMut(&SeqEvent),
) -> Result<SimReport, String> {
    let date = o
        .night
        .unwrap_or_else(|| NightTimes::date_for(&o.site, Utc::now()));
    let start = o
        .start
        .unwrap_or_else(|| default_start(plan, &o.site, date));
    let af = &plan.options.autofocus;
    let o = &SimOptions {
        focuser: o.focuser || af.enabled || af.temp_compensation,
        filter_wheel: o.filter_wheel
            || plan.blocks.iter().any(|b| {
                b.sets
                    .iter()
                    .any(|s| s.enabled && s.filter.as_deref().is_some_and(|f| !f.trim().is_empty()))
            }),
        ..o.clone()
    };
    let sim = SimRig::new(o, start)?;
    let tmp;
    let root = match &o.output_root {
        Some(p) => p.clone(),
        None => {
            tmp = std::env::temp_dir().join(format!(
                "nightgazer-proef-{}-{}",
                std::process::id(),
                Utc::now().timestamp_millis()
            ));
            tmp
        }
    };
    let mut plan = plan.clone();
    plan.options.output_dir = None;
    let opts = StartOptions {
        night: Some(date),
        ..StartOptions::new(root)
    };
    let t0 = Instant::now();
    let engine = Engine::start(plan, sim.rig.clone(), opts);
    let mut seen = 0;
    let mut events = Vec::new();
    loop {
        for e in engine.events_since(seen) {
            seen = e.seq;
            on_event(&e);
            events.push(e);
        }
        if engine.is_finished() {
            break;
        }
        if o.answer_prompts {
            if let Some(p) = engine.snapshot().prompt {
                engine.confirm(p.id, true);
            }
        }
        if t0.elapsed() > o.timeout {
            engine.stop_now();
            let _ = engine.wait(StdDuration::from_secs(30));
            break;
        }
        std::thread::sleep(StdDuration::from_millis(5));
    }
    let outcome = engine.wait(StdDuration::from_secs(30));
    for e in engine.events_since(seen) {
        on_event(&e);
        events.push(e);
    }
    let snapshot = engine.snapshot();
    Ok(SimReport {
        outcome,
        night_dir: snapshot.night_dir.clone(),
        events,
        snapshot,
        wall: t0.elapsed(),
    })
}
