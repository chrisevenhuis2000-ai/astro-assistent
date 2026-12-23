//! Tabblad "Apparatuur": eigen aansturing van montering, camera, focuser en filterwiel via
//! [`nachtwacht_devices`] (Alpaca, ASCOM op Windows, iOptron over de seriële poort, een Canon
//! EOS rechtstreeks over USB of de ingebouwde simulator), naast de koppeling met NINA.
//!
//! Het scherm praat alleen met de [`DeviceHub`]: elke knop zet een opdracht in de wachtrij en
//! keert direct terug; wat er getoond wordt komt uit `hub.snapshot()`. Zoeken naar
//! Alpaca-apparaten en het verwerken van opnames (voorbeeld, statistiek, FITS bewaren) gebeurt
//! in een eigen thread en meldt zich terug via [`DevMsg`]. Zo wacht het scherm nooit op een
//! apparaat of het netwerk.
//!
//! - `connect.rs`: de vier apparaatkaarten links (driver kiezen, Alpaca zoeken, verbinden).
//! - `native.rs`: de velden voor iOptron (seriële poort), ASCOM (driver, instellingenvenster) en
//!   Canon (cameralijst).
//! - `ioptron_panel.rs`: instellingen die alleen een iOptron-montering heeft.
//! - `canon_panel.rs`: instellingen en live view van een Canon EOS over USB.
//! - `mount.rs`: positie, richten met bevestiging, handbediening, parkeren, tijd en plaats.
//! - `camera.rs`: belichten, continu, voorbeeld met statistiek en bewaren als FITS.
//! - `other.rs`: focuser, filterwiel, veiligheid, simulator en logboek.
//! - `focus.rs`: scherpstellen (hulp met HFR en Bahtinov-masker) en autofocus.
//! - `guiding.rs` en `guide_graph.rs`: geleiden met PHD2 (de kaart Geleiden en de grafiek).
//! - `platesolve.rs`: plate solving, sync en centreren (kaart en overlay op het camerabeeld).
//! - `flats.rs`: de flats-assistent (belichting zoeken, flats, bias of dark-flats, controle).
//! - `coords.rs`: rekenwerk zonder venster (getest).

mod camera;
mod canon_panel;
mod connect;
pub mod coords;
pub mod flats;
pub mod focus;
mod guide_graph;
mod guiding;
mod indi_ui;
mod ioptron_panel;
mod mount;
mod native;
mod other;
pub mod platesolve;

use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::practice::route::Step;
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, Color32, RichText, Ui};
use nachtwacht_devices::config::{self, DriverChoice};
use nachtwacht_devices::manager::{
    kind_label, Activity, ConnState, DeviceHub, EventLevel, HubEvent, HubSnapshot, SafetyLimits,
};
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use serde_json::json;

/// Sleutels in `settings.json` → `apparatuur`, in de volgorde van [`DeviceKind::ALL`].
const KIND_KEYS: [&str; 6] = [
    "montering",
    "camera",
    "focuser",
    "filterwiel",
    "rotator",
    "flatpaneel",
];

pub fn idx(kind: DeviceKind) -> usize {
    kind.index()
}

/// Bericht van een werkthread naar het scherm.
pub enum DevMsg {
    /// Uitkomst van "Zoeken" voor een apparaatsoort.
    Found(DeviceKind, Vec<connect::Server>),
    /// Een opname is verwerkt (voorbeeld en statistiek).
    Processed(Box<camera::Processed>),
    /// Een opname is bewaard (of niet), met de begintijd van de opname.
    Saved(Result<String, String>, chrono::DateTime<chrono::Utc>),
    /// De demo heeft een doel gekozen (naam, RA en Dec J2000).
    DemoTarget(String, f64, f64),
    /// De demo is klaar met richten: neem een opname.
    DemoExpose,
    /// Demo plate solving: los de laatste opname op.
    DemoSolve,
    /// Demo plate solving: centreer op het doel van de montering.
    DemoCentre,
    /// Demo plate solving: vraag om een sync (met een te kleine grens: de bevestiging).
    DemoSync,
    /// Demo flats: de camera is er, start de assistent met deze opties.
    FlatsDemo(Box<nachtwacht_sequence::flats::FlatOptions>),
    /// Gevonden seriële poorten.
    Ports(Vec<nachtwacht_devices::ioptron::PortInfo>),
    /// ASCOM-profiel gelezen: versie van het platform en de drivers van deze soort.
    AscomDrivers(
        DeviceKind,
        Option<String>,
        Vec<nachtwacht_devices::ascom::AscomDriverEntry>,
    ),
    /// Het instellingenvenster van een ASCOM-driver is gesloten.
    AscomSetup(DeviceKind, Result<(), String>),
    /// Iets van het iOptron-paneel.
    Ioptron(ioptron_panel::IoptMsg),
    /// Gevonden Canon-camera's.
    CanonCameras(Vec<nachtwacht_devices::ptp::PtpDeviceEntry>),
    /// Iets van het Canon-paneel.
    Canon(canon_panel::CanonMsg),
    /// Iets van de kaart Geleiden (PHD2).
    Guide(guiding::GuideMsg),
    /// Iets van de kaart Plate solving.
    Solve(platesolve::SolveMsg),
    /// Iets van het scherpstellen (hulp of autofocus).
    Focus(focus::FocusMsg),
}

/// Velden voor een Alpaca-adres zoals ze getypt worden.
#[derive(Debug, Clone, Default)]
pub struct AlpacaEdit {
    pub host: String,
    pub port: String,
    pub number: String,
}

/// Alles van het tabblad Apparatuur.
pub struct DevicesState {
    hub: Option<Arc<DeviceHub>>,
    loaded: bool,
    /// Gekozen driver per soort (volgorde [`DeviceKind::ALL`]).
    pub choices: [DriverChoice; 6],
    /// Met welke keuze het apparaat nu aan de hub hangt.
    attached: [Option<DriverChoice>; 6],
    pub alpaca: [AlpacaEdit; 6],
    pub search: [connect::SearchState; 6],
    /// iOptron: poort en baudrate zoals gekozen, en de gevonden poorten.
    pub ioptron: native::IoptronEdit,
    pub ports: native::PortList,
    /// ASCOM: laatst gekozen driver per soort, de geïnstalleerde drivers en het venster.
    pub ascom: [String; 6],
    pub ascom_list: [native::AscomList; 6],
    pub ascom_setup: [native::AscomSetup; 6],
    /// INDI: het adres van de server, de apparaten die hij meldde en de laatste keuze per soort.
    pub indi: indi_ui::IndiEdit,
    /// Instellingen van een gekoppelde iOptron-montering.
    pub iopt: ioptron_panel::IoptronUi,
    /// Canon: laatst gekozen camera (id leeg = de eerste Canon) met zijn naam, de gevonden
    /// camera's, en de instellingen en live view van een gekoppelde Canon.
    pub canon_id: String,
    pub canon_name: String,
    pub canon_list: native::CanonList,
    pub canon: canon_panel::CanonUi,
    /// Geleiden met PHD2.
    pub guide: guiding::GuidingUi,
    /// Plate solving, sync en centreren.
    pub solve: platesolve::SolveUi,
    /// De flats-assistent.
    pub flats: flats::FlatsUi,
    tx: Sender<DevMsg>,
    rx: Receiver<DevMsg>,
    /// Snapshot van dit beeld (goedkope kopie).
    pub snap: HubSnapshot,
    // veiligheid
    pub min_alt: f64,
    pub use_horizon: bool,
    // montering
    pub mount: mount::MountUi,
    // camera
    pub cam: camera::CameraUi,
    // focuser
    pub focus_target: i32,
    /// Doelstand volgt de focuser tot je hem zelf aanpast.
    pub focus_follow: bool,
    /// Scherpstellen: de hulp en de autofocus.
    pub focus: focus::FocusUi,
    // logboek
    pub log: VecDeque<HubEvent>,
    log_seq: u64,
    pub log_filter: u8,
    pub log_msg: Option<String>,
    /// Simulator: de schuifregelaars
    pub sim: other::SimUi,
    /// Een melding bovenaan het tabblad (tekst, is fout).
    pub notice: Option<(String, bool)>,
    /// Demo voor schermafbeeldingen loopt.
    demo: bool,
}

impl Default for DevicesState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            hub: None,
            loaded: false,
            choices: Default::default(),
            attached: Default::default(),
            alpaca: Default::default(),
            search: Default::default(),
            ioptron: Default::default(),
            ports: Default::default(),
            ascom: Default::default(),
            ascom_list: Default::default(),
            ascom_setup: Default::default(),
            indi: Default::default(),
            iopt: Default::default(),
            canon_id: String::new(),
            canon_name: String::new(),
            canon_list: Default::default(),
            canon: Default::default(),
            guide: Default::default(),
            solve: Default::default(),
            flats: Default::default(),
            tx,
            rx,
            snap: HubSnapshot::default(),
            min_alt: 10.0,
            use_horizon: true,
            mount: Default::default(),
            cam: Default::default(),
            focus_target: 0,
            focus_follow: true,
            focus: Default::default(),
            log: VecDeque::new(),
            log_seq: 0,
            log_filter: 0,
            log_msg: None,
            sim: Default::default(),
            notice: None,
            demo: false,
        }
    }
}

impl DevicesState {
    /// De hub, als hij al bestaat.
    pub fn hub(&self) -> Option<&Arc<DeviceHub>> {
        self.hub.as_ref()
    }

    /// Is er een apparaat van deze soort gekoppeld en verbonden?
    pub fn connected(&self, kind: DeviceKind) -> bool {
        self.snap
            .state(kind)
            .is_some_and(|s| s.conn == ConnState::Connected)
    }

    fn any_attached(&self) -> bool {
        DeviceKind::ALL
            .iter()
            .any(|k| self.snap.state(*k).is_some())
    }

    fn any_busy(&self) -> bool {
        DeviceKind::ALL.iter().any(|k| {
            self.snap.state(*k).is_some_and(|s| {
                s.activity != Activity::Idle
                    || s.queued > 0
                    || matches!(s.conn, ConnState::Connecting | ConnState::Error(_))
            })
        })
    }

    /// Veiligheidsgrenzen uit de instellingen plus de keuzes van dit tabblad.
    pub fn limits(&self, settings: &nachtwacht_core::settings::Settings) -> SafetyLimits {
        let mut l = SafetyLimits::from_settings(settings);
        l.min_altitude_deg = self.min_alt;
        if !self.use_horizon {
            l.horizon.clear();
        }
        l
    }

    /// Bij het afsluiten: beweegt de montering met de hand of richt hij, stop hem dan eerst.
    /// De hub bezorgt die stop nog bij het opruimen en beweegt verder niets.
    pub fn shutdown(&mut self) {
        let Some(hub) = self.hub.take() else { return };
        let moving = self.snap.mount.as_ref().is_some_and(|m| {
            !matches!(m.state.activity, Activity::Idle) || self.mount.nudging.is_some()
        });
        if moving {
            hub.stop();
        }
        self.iopt.reset(None);
        self.canon.reset(None);
        drop(hub);
    }

    /// Bij het afsluiten van de app: los van PHD2 (PHD2 zelf blijft doen wat hij deed).
    pub fn shutdown_guiding(&mut self) {
        self.guide.close();
    }
}

// ───────────────────────────── instellingen ─────────────────────────────

impl Shared {
    /// Lees de keuzes ook als het tabblad nog niet open is geweest.
    pub fn dev_ensure_loaded(&mut self) {
        self.dev_load();
    }

    fn dev_load(&mut self) {
        if self.devices.loaded {
            return;
        }
        let d = &mut self.devices;
        d.loaded = true;
        let a = self.settings.data["apparatuur"].clone();
        for (i, key) in KIND_KEYS.iter().enumerate() {
            d.choices[i] = serde_json::from_value(a[*key].clone()).unwrap_or_default();
            d.alpaca[i] = match &d.choices[i] {
                DriverChoice::Alpaca {
                    host,
                    poort,
                    nummer,
                } => AlpacaEdit {
                    host: host.clone(),
                    port: poort.to_string(),
                    number: nummer.to_string(),
                },
                _ => AlpacaEdit {
                    host: "localhost".into(),
                    port: "11111".into(),
                    number: "0".into(),
                },
            };
            match &d.choices[i] {
                DriverChoice::Ioptron { poort, baud } if i == 0 => {
                    d.ioptron = native::IoptronEdit {
                        port: poort.clone(),
                        baud: *baud,
                        manual: false,
                    };
                }
                DriverChoice::Ascom { progid } => d.ascom[i] = progid.clone(),
                DriverChoice::Canon { id } if i == 1 => d.canon_id = id.clone(),
                DriverChoice::Indi {
                    host,
                    poort,
                    apparaat,
                } => {
                    d.indi.address = indi_ui::format_address(host, *poort);
                    d.indi.last[i] = apparaat.clone();
                }
                _ => {}
            }
        }
        // de laatst gebruikte Canon (ook als nu iets anders gekozen is) en de Canon-keuzes
        if let Some(e) = a["canon_laatst"].as_object() {
            if !matches!(d.choices[1], DriverChoice::Canon { .. }) {
                d.canon_id = e
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into();
            }
            d.canon_name = e
                .get("naam")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .into();
        }
        d.canon.prefs = canon_panel::CanonPrefs::from_json(&a["canon"]);
        d.guide.load(&a);
        d.solve.load(&a);
        // de laatst gebruikte iOptron-poort en ASCOM-drivers, ook als nu iets anders gekozen is
        if let Some(e) = a["ioptron_laatst"].as_object() {
            if !matches!(d.choices[0], DriverChoice::Ioptron { .. }) {
                d.ioptron.port = e
                    .get("poort")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .into();
                d.ioptron.baud = e.get("baud").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            }
        }
        for (i, key) in KIND_KEYS.iter().enumerate() {
            if d.ascom[i].is_empty() {
                if let Some(v) = a["ascom_laatst"][*key].as_str() {
                    d.ascom[i] = v.into();
                }
            }
        }
        d.min_alt = a["min_hoogte"].as_f64().unwrap_or(10.0);
        d.use_horizon = a["horizon_gebruiken"].as_bool().unwrap_or(true);
        d.cam.load(&a);
        d.focus.load(&a);
        d.mount.nudge_mult = a["nudge_snelheid"].as_f64().unwrap_or(16.0);
        if d.cam.save_dir.is_empty() {
            d.cam.save_dir = nachtwacht_core::settings::user_dir()
                .join("opnames")
                .display()
                .to_string();
        }
    }

    /// Bewaar de keuzes van dit tabblad; andere sleutels in `apparatuur` blijven staan.
    pub fn dev_save(&mut self) {
        if self.devices.demo {
            return;
        }
        let d = &self.devices;
        let mut sec = self.settings.section_mut("apparatuur").clone();
        if !sec.is_object() {
            sec = json!({});
        }
        for (i, key) in KIND_KEYS.iter().enumerate() {
            sec[*key] = serde_json::to_value(&d.choices[i]).unwrap_or_default();
        }
        if !d.ioptron.port.trim().is_empty() {
            sec["ioptron_laatst"] = json!({"poort": d.ioptron.port.trim(), "baud": d.ioptron.baud});
        }
        if matches!(d.choices[1], DriverChoice::Canon { .. }) || !d.canon_id.is_empty() {
            sec["canon_laatst"] = json!({"id": d.canon_id.trim(), "naam": d.canon_name});
        }
        sec["canon"] = d.canon.prefs.to_json();
        d.guide.store(&mut sec);
        d.solve.store(&mut sec);
        let mut last = json!({});
        for (i, key) in KIND_KEYS.iter().enumerate() {
            if !d.ascom[i].is_empty() {
                last[*key] = json!(d.ascom[i]);
            }
        }
        if last.as_object().is_some_and(|o| !o.is_empty()) {
            sec["ascom_laatst"] = last;
        }
        sec["min_hoogte"] = json!(d.min_alt);
        sec["horizon_gebruiken"] = json!(d.use_horizon);
        sec["nudge_snelheid"] = json!(d.mount.nudge_mult);
        d.cam.store(&mut sec);
        d.focus.store(&mut sec);
        *self.settings.section_mut("apparatuur") = sec;
        let _ = self.settings.save();
    }

    /// De hub (aangemaakt bij het eerste gebruik), met de veiligheidsgrenzen erop.
    pub fn dev_hub(&mut self) -> Arc<DeviceHub> {
        if self.devices.hub.is_none() {
            let hub = Arc::new(DeviceHub::new());
            hub.set_safety_limits(self.devices.limits(&self.settings));
            self.devices.hub = Some(hub);
        }
        self.devices.hub.clone().expect("hub")
    }

    pub fn dev_apply_safety(&mut self) {
        let l = self.devices.limits(&self.settings);
        if let Some(h) = &self.devices.hub {
            h.set_safety_limits(l);
        }
    }

    /// Koppel (zo nodig opnieuw) en verbind het apparaat van deze soort.
    pub fn dev_connect(&mut self, kind: DeviceKind) {
        let i = idx(kind);
        let choice = self.devices.choices[i].clone();
        if !choice.is_set() {
            return;
        }
        if self.practice.is_some() && choice != DriverChoice::Sim {
            self.devices.notice = Some((
                tr!("In de oefenmodus werkt alleen de simulator. Stop met oefenen om je eigen apparatuur te gebruiken.").to_string(),
                true,
            ));
            return;
        }
        let hub = self.dev_hub();
        if self.devices.attached[i].as_ref() != Some(&choice) || !hub.is_attached(kind) {
            let ok = match kind {
                DeviceKind::Mount => config::open_mount_with_control(&choice).map(|(d, ctl)| {
                    hub.attach_mount(d);
                    self.devices.iopt.reset(ctl);
                }),
                DeviceKind::Camera => config::open_camera_with_control(&choice).map(|(d, ctl)| {
                    // keuzes van de gebruiker meegeven; de camera is nog niet verbonden, dus
                    // dit bewaart ze alleen (geen USB-verkeer)
                    if let Some(c) = &ctl {
                        let _ = c.set_options(self.devices.canon.prefs.options());
                    }
                    hub.attach_camera(d);
                    self.devices.canon.reset(ctl);
                }),
                DeviceKind::Focuser => config::open_focuser(&choice).map(|d| hub.attach_focuser(d)),
                DeviceKind::FilterWheel => {
                    config::open_filter_wheel(&choice).map(|d| hub.attach_filter_wheel(d))
                }
                DeviceKind::Rotator => config::open_rotator(&choice).map(|d| hub.attach_rotator(d)),
                DeviceKind::FlatPanel => {
                    config::open_flat_panel(&choice).map(|d| hub.attach_flat_panel(d))
                }
            };
            if ok.is_none() {
                return;
            }
            self.devices.attached[i] = Some(choice);
        }
        hub.connect(kind);
        // de simulator (en de nagebootste iOptron) staat op de plek en de klok van de laptop,
        // net als een goed ingestelde echte montering
        let fake = matches!(&self.devices.choices[i],
            DriverChoice::Ioptron { poort, .. } if nachtwacht_devices::ioptron::is_demo_port(poort));
        if kind == DeviceKind::Mount && (self.devices.choices[i] == DriverChoice::Sim || fake) {
            let loc = self.settings.location();
            hub.sync_time_and_site(
                nachtwacht_core::clock::now(),
                loc.lat,
                loc.lon,
                loc.elevation,
            );
        }
        self.devices.snap = hub.snapshot();
    }

    pub fn dev_disconnect(&mut self, kind: DeviceKind) {
        if kind == DeviceKind::Mount {
            self.dev_nudge_release();
        }
        if let Some(h) = &self.devices.hub {
            if h.is_attached(kind) {
                h.disconnect(kind);
            }
        }
    }

    /// Andere driver gekozen: het oude apparaat loskoppelen.
    pub fn dev_choice_changed(&mut self, kind: DeviceKind) {
        let i = idx(kind);
        if let Some(h) = &self.devices.hub {
            if h.is_attached(kind) {
                if kind == DeviceKind::Mount && self.devices.mount.nudging.is_some() {
                    h.nudge_stop();
                    self.devices.mount.nudging = None;
                }
                h.detach(kind);
            }
        }
        if kind == DeviceKind::Mount {
            self.devices.iopt.reset(None);
        }
        if kind == DeviceKind::Camera {
            self.devices.canon.reset(None);
        }
        self.devices.attached[i] = None;
        self.devices.search[i] = Default::default();
        self.dev_save();
    }

    /// Alle vier op de simulator en verbinden ("Probeer met de simulator").
    pub fn dev_try_simulator(&mut self) {
        for k in DeviceKind::ALL {
            if self.devices.choices[idx(k)] != DriverChoice::Sim {
                self.devices.choices[idx(k)] = DriverChoice::Sim;
                self.dev_choice_changed(k);
            }
        }
        for k in DeviceKind::ALL {
            self.dev_connect(k);
        }
    }

    fn dev_spawn(&self, ctx: &egui::Context, job: impl FnOnce() -> DevMsg + Send + 'static) {
        let tx = self.devices.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    /// Elk beeld, ook op een ander tabblad: berichten, nieuwe opnames, het logboek,
    /// veiligheid van de handbediening en het verversen van het scherm.
    pub fn dev_tick(&mut self, ctx: &egui::Context, on_page: bool) {
        if on_page {
            self.dev_load();
        }
        while let Ok(m) = self.devices.rx.try_recv() {
            match m {
                DevMsg::Found(kind, list) => {
                    let s = &mut self.devices.search[idx(kind)];
                    s.busy = false;
                    s.done = true;
                    s.servers = list;
                }
                DevMsg::Processed(p) => self.cam_processed(*p),
                DevMsg::Saved(r, start) => {
                    if let Ok(paths) = &r {
                        let list = paths.lines().map(std::path::PathBuf::from).collect();
                        self.solve_saved(ctx, start, list);
                    }
                    self.devices.cam.last_saved = Some(r);
                }
                DevMsg::Solve(m) => self.solve_msg(ctx, m),
                DevMsg::DemoTarget(name, ra, dec) => {
                    self.devices.mount.set_target(name.clone(), ra, dec);
                    self.devices.cam.object = name;
                }
                DevMsg::DemoExpose => self.cam_expose(),
                DevMsg::DemoSolve => self.solve_last_frame(ctx),
                DevMsg::DemoSync => self.solve_sync(ctx, false),
                DevMsg::FlatsDemo(o) => self.flats_start(*o),
                DevMsg::DemoCentre => {
                    if let Some(t) = self.devices.mount.target.clone() {
                        self.solve_centre(
                            ctx,
                            platesolve::CentreTarget {
                                name: t.name,
                                ra_h: t.ra_h,
                                dec: t.dec,
                            },
                        );
                    }
                }
                DevMsg::Ioptron(m) => self.devices.iopt.handle(m),
                DevMsg::Canon(m) => self.canon_msg(ctx, m),
                DevMsg::Guide(m) => self.guide_msg(m),
                DevMsg::Focus(m) => self.focus_msg(ctx, m),
                other => self.dev_native_msg(other),
            }
        }
        self.focus_tick(ctx);
        self.iopt_tick(ctx);
        self.canon_tick(ctx);
        self.guide_tick(ctx, on_page);
        let Some(hub) = self.devices.hub.clone() else {
            return;
        };
        self.devices.snap = hub.snapshot();
        // logboek bijhouden
        let new = hub.events_since(self.devices.log_seq);
        if let Some(last) = new.last() {
            self.devices.log_seq = last.seq;
        }
        for e in new {
            self.devices.log.push_back(e);
        }
        while self.devices.log.len() > nachtwacht_devices::manager::EVENT_LOG_SIZE {
            self.devices.log.pop_front();
        }
        // handbediening: loslaten van het tabblad of het venster stopt altijd
        let focused = ctx.input(|i| i.focused);
        if self.devices.mount.nudging.is_some() && (!on_page || !focused) {
            self.dev_nudge_release();
        }
        self.cam_tick(ctx, &hub);
        // verversen: alleen als er iets gekoppeld is
        if self.devices.any_attached() {
            let busy = self.devices.any_busy() || self.devices.cam.looping;
            let every = match (on_page, busy) {
                (true, true) => 100,
                (true, false) => 500,
                (false, true) => 500,
                (false, false) => 2000,
            };
            ctx.request_repaint_after(Duration::from_millis(every));
        }
    }

    /// Demo voor schermafbeeldingen (`NACHTWACHT_DEVICES_DEMO=1`): alles op de simulator,
    /// verbinden, ontparkeren, naar M42 (of het hoogste doel) richten en een opname maken.
    pub fn dev_demo(&mut self, ctx: &egui::Context) {
        self.dev_load();
        self.devices.demo = true;
        self.devices.cam.seconds = 30.0;
        self.devices.cam.save = false;
        let world = nachtwacht_devices::sim::World::shared();
        world.set_time_scale(20.0);
        world.set_pointing_error_arcmin(0.0, 0.0);
        self.dev_try_simulator();
        let hub = self.dev_hub();
        let pick = self.dev_demo_picker();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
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
            hub.set_filter(0);
            // scherpstellen: de simulator kent zijn beste stand (plus speling bij naar buiten)
            let w = nachtwacht_devices::sim::World::shared();
            let best = w.best_focus().round() as i32 + w.config().backlash_steps;
            hub.focus_move_to(best);
            let _ = hub.slew_and_wait(ra, dec, Duration::from_secs(120), &cancel);
            let _ = hub.wait_idle(DeviceKind::Focuser, Duration::from_secs(20), &cancel);
            let _ = hub.wait_idle(DeviceKind::FilterWheel, Duration::from_secs(10), &cancel);
            let _ = tx.send(DevMsg::DemoExpose);
            ctx2.request_repaint();
        });
        if let Ok(d) = std::env::var("NACHTWACHT_DEVICES_DIALOG") {
            match d.as_str() {
                "richten" => self.devices.mount.demo_confirm = true,
                "zoeken" => {
                    self.devices.choices[idx(DeviceKind::Camera)] = DriverChoice::Alpaca {
                        host: "127.0.0.1".into(),
                        poort: 11111,
                        nummer: 0,
                    };
                    self.devices.alpaca[idx(DeviceKind::Camera)] = AlpacaEdit {
                        host: "127.0.0.1".into(),
                        port: "11111".into(),
                        number: "0".into(),
                    };
                    self.dev_choice_changed(DeviceKind::Camera);
                    self.dev_search(ctx, DeviceKind::Camera);
                }
                _ => {}
            }
        }
    }

    /// Doel voor een demo: M42, anders het eerste uit het nachtplan boven de grens, anders het
    /// hoogste. Te gebruiken in een werkthread.
    fn dev_demo_picker(&self) -> impl FnOnce() -> Option<(String, f64, f64)> + Send + 'static {
        let limits = self.devices.limits(&self.settings);
        let night_plan = self.settings.night_plan();
        let plans: Vec<(String, f64, f64)> = self
            .plans
            .iter()
            .map(|p| (p.target.name.clone(), p.target.ra_h, p.target.dec_d))
            .collect();
        move || {
            let now = nachtwacht_core::clock::now();
            let above = |ra: f64, dec: f64| {
                let (r, d) = nachtwacht_devices::manager::j2000_to_jnow(ra, dec, now);
                let (alt, az) = limits.alt_az(r, d, now);
                (alt - limits.limit_at(az), alt)
            };
            let find = |n: &str| plans.iter().find(|p| p.0 == n).cloned();
            let pick = std::iter::once("M42".to_string())
                .chain(night_plan)
                .filter_map(|n| find(&n))
                .find(|p| above(p.1, p.2).0 > 3.0);
            pick.or_else(|| {
                plans
                    .iter()
                    .max_by(|a, b| above(a.1, a.2).1.total_cmp(&above(b.1, b.2).1))
                    .cloned()
            })
        }
    }

    /// Testhaken voor schermafbeeldingen en proeven zonder apparatuur (zie
    /// `docs/nightgazer/ontwikkelen.md`): `NACHTWACHT_DEVICES_DEMO`, `NACHTWACHT_IOPTRON_DEMO`,
    /// `NACHTWACHT_ASCOM_DEMO`, `NACHTWACHT_CANON_DEMO`, `NACHTWACHT_PHD2_DEMO`,
    /// `NACHTWACHT_SOLVE_DEMO`, `NACHTWACHT_FOCUS_DEMO` en `NACHTWACHT_FLATS_DEMO`.
    pub fn dev_env_hooks(&mut self, ctx: &egui::Context) {
        if let Ok(v) = std::env::var("NACHTWACHT_FLATS_DEMO") {
            self.dev_load();
            self.devices.demo = true;
            self.dev_flats_demo(ctx, &v);
        } else if let Ok(v) = std::env::var("NACHTWACHT_FOCUS_DEMO") {
            self.dev_focus_demo(ctx, &v);
        } else if let Ok(v) = std::env::var("NACHTWACHT_PHD2_DEMO") {
            self.dev_phd2_demo(ctx, &v);
        } else if let Ok(v) = std::env::var("NACHTWACHT_SOLVE_DEMO") {
            self.dev_solve_demo(ctx, &v);
        } else if std::env::var_os("NACHTWACHT_DEVICES_DEMO").is_some() {
            self.dev_demo(ctx);
        } else if let Ok(v) = std::env::var("NACHTWACHT_IOPTRON_DEMO") {
            self.dev_ioptron_demo(ctx, &v);
        } else if let Ok(v) = std::env::var("NACHTWACHT_ASCOM_DEMO") {
            self.dev_ascom_demo(ctx, &v);
        } else if let Ok(v) = std::env::var("NACHTWACHT_CANON_DEMO") {
            self.dev_canon_demo(ctx, &v);
        }
    }

    /// `NACHTWACHT_CANON_DEMO`: de camera op de Canon-driver met de nagebootste 6D (id `nep`;
    /// de cameralijst toont hem ook). `kaart`: alleen kiezen, niet verbinden; `knop`: de
    /// modusknop staat op Av; `live`: live view aan, met een kader voor 5×; `ophalen`: een
    /// opname van 2 s die langzaam binnenkomt (voortgang zichtbaar) en als CR2 bewaard wordt;
    /// elke andere waarde: verbinden. Niets van de keuzes wordt bewaard.
    fn dev_canon_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.dev_load();
        self.devices.demo = true;
        let fake = nachtwacht_devices::canon::demo_fake();
        let slow = how == "ophalen";
        fake.with(|s| {
            // wat groter dan het piepkleine testbeeld, en een zoekerbeeld met sterren
            s.raw_size = if slow { (2736, 1824) } else { (912, 608) };
            s.active = if slow {
                [42, 26, 2736, 1824]
            } else {
                [14, 8, 912, 608]
            };
            s.lv_jpeg = canon_panel::demo_liveview_jpeg();
            if slow {
                s.chunk_delay = Duration::from_millis(1500);
            }
        });
        if how == "knop" {
            fake.set_dial(2);
        }
        let entry = nachtwacht_devices::canon::demo_entry();
        let c = idx(DeviceKind::Camera);
        self.devices.canon_id = entry.id.clone();
        self.devices.canon_name = entry.name.clone();
        self.devices.choices[c] = DriverChoice::Canon { id: entry.id };
        self.dev_choice_changed(DeviceKind::Camera);
        if how == "kaart" {
            return;
        }
        self.devices.cam.seconds = 2.0;
        self.devices.cam.object = "M42".into();
        if slow {
            self.devices.cam.save = true;
            self.devices.cam.seconds = 2.0;
        }
        self.dev_connect(DeviceKind::Camera);
        let hub = self.dev_hub();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        let live = how == "live";
        std::thread::spawn(move || {
            let cancel = Default::default();
            let _ = hub.wait_idle(DeviceKind::Camera, Duration::from_secs(20), &cancel);
            std::thread::sleep(Duration::from_millis(800));
            if live {
                let _ = tx.send(DevMsg::Canon(canon_panel::CanonMsg::DemoLive));
            } else if slow {
                let _ = tx.send(DevMsg::DemoExpose);
            }
            ctx2.request_repaint();
        });
    }

    /// `NACHTWACHT_IOPTRON_DEMO`: de montering op de nagebootste iOptron (poort `nep`).
    /// `kaart`: alleen kiezen; anders verbinden en naar een doel richten.
    fn dev_ioptron_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.dev_load();
        self.devices.demo = true;
        let m = idx(DeviceKind::Mount);
        let port = if how == "kaart" { "" } else { "nep" };
        self.devices.ioptron = native::IoptronEdit {
            port: port.into(),
            baud: 0,
            manual: false,
        };
        self.devices.choices[m] = DriverChoice::Ioptron {
            poort: port.into(),
            baud: 0,
        };
        self.dev_choice_changed(DeviceKind::Mount);
        if how == "kaart" {
            return;
        }
        self.dev_connect(DeviceKind::Mount);
        if std::env::var("NACHTWACHT_DEVICES_DIALOG").as_deref() == Ok("nulstand") {
            self.devices.iopt.confirm_zero = true;
        }
        let hub = self.dev_hub();
        let pick = self.dev_demo_picker();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let cancel = Default::default();
            let _ = hub.wait_idle(DeviceKind::Mount, Duration::from_secs(20), &cancel);
            let Some((name, ra, dec)) = pick() else {
                return;
            };
            let _ = tx.send(DevMsg::DemoTarget(name, ra, dec));
            ctx2.request_repaint();
            let _ = hub.slew_and_wait(ra, dec, Duration::from_secs(120), &cancel);
            ctx2.request_repaint();
        });
    }

    /// `NACHTWACHT_ASCOM_DEMO`: alle vier de kaarten op ASCOM, met voorbeelddrivers (alsof dit
    /// Windows is). `venster`: daarna ook het instellingenvenster van de montering "open".
    fn dev_ascom_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.dev_load();
        self.devices.demo = true;
        for k in DeviceKind::ALL {
            let i = idx(k);
            let progid = match (how, k) {
                ("geen" | "leeg", _) => String::new(),
                (_, DeviceKind::Mount) => "ASCOM.iOptron2017.Telescope".into(),
                (_, DeviceKind::Camera) => "ASCOM.Simulator.Camera".into(),
                (_, DeviceKind::Focuser) => "ASCOM.Simulator.Focuser".into(),
                (_, DeviceKind::FilterWheel) => "ASCOM.Simulator.FilterWheel".into(),
                (_, DeviceKind::Rotator) => "ASCOM.Simulator.Rotator".into(),
                (_, DeviceKind::FlatPanel) => "ASCOM.Simulator.CoverCalibrator".into(),
            };
            self.devices.ascom[i] = progid.clone();
            self.devices.choices[i] = DriverChoice::Ascom { progid };
            self.dev_choice_changed(k);
        }
        if how == "venster" {
            self.dev_ascom_setup(ctx, DeviceKind::Mount, self.devices.ascom[0].clone());
        }
    }

    /// Handbediening loslaten: assen stoppen.
    pub fn dev_nudge_release(&mut self) {
        if self.devices.mount.nudging.take().is_some() {
            if let Some(h) = &self.devices.hub {
                h.nudge_stop();
            }
        }
    }
}

// ───────────────────────────── kleine onderdelen ─────────────────────────────

/// Kleur en tekst van een verbindingsstaat.
pub fn conn_look(p: &Palette, c: &ConnState) -> (Color32, String) {
    match c {
        ConnState::Disconnected => (p.faint, tr!("Niet verbonden").into()),
        ConnState::Connecting => (p.accent, tr!("Verbinden…").into()),
        ConnState::Connected => (p.good_text, tr!("Verbonden").into()),
        ConnState::Error(_) => (p.critical, tr!("Fout").into()),
    }
}

/// Klein label met een gekleurde stip, zoals een statuschip.
pub fn chip(ui: &mut Ui, p: &Palette, text: &str, col: Color32) -> egui::Response {
    egui::Frame::new()
        .fill(p.surface2)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, col);
                ui.label(RichText::new(text).size(11.5).color(p.ink));
            });
        })
        .response
}

/// Een regel "label  waarde" in een `Grid` (label gedempt, waarde in monospace).
pub fn kv(ui: &mut Ui, p: &Palette, label: &str, value: impl Into<String>) {
    ui.label(RichText::new(label).color(p.muted));
    ui.label(
        RichText::new(value.into())
            .family(egui::FontFamily::Monospace)
            .color(p.ink),
    );
    ui.end_row();
}

/// Eén waarde in een [`pairs_grid`].
pub struct Pair {
    pub label: String,
    pub value: String,
    pub color: Option<Color32>,
    pub hover: Option<String>,
}

impl Pair {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            color: None,
            hover: None,
        }
    }
}

/// Label-waardeparen, twee paren per rij als er ruimte is, anders onder elkaar.
pub fn pairs_grid(ui: &mut Ui, p: &Palette, id: &str, items: &[Pair]) {
    // twee paren per rij alleen als de breedste label en waarde er ook echt twee keer naast
    // elkaar in passen (anders wordt de kaart breder dan de pagina)
    let widest = |mono: bool, f: &dyn Fn(&Pair) -> &str| -> f32 {
        let font = if mono {
            egui::FontId::monospace(egui::TextStyle::Body.resolve(ui.style()).size)
        } else {
            egui::TextStyle::Body.resolve(ui.style())
        };
        items
            .iter()
            .map(|it| {
                ui.painter()
                    .layout_no_wrap(f(it).to_string(), font.clone(), p.ink)
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
    };
    let pair_w = widest(false, &|it| &it.label) + widest(true, &|it| &it.value) + 14.0;
    let avail = ui.available_width();
    if pair_w > avail {
        // zelfs één paar per rij past niet: label boven de waarde, de waarde loopt door
        for it in items {
            ui.label(RichText::new(&it.label).size(12.0).color(p.muted));
            let r = ui.add(
                egui::Label::new(
                    RichText::new(&it.value)
                        .family(egui::FontFamily::Monospace)
                        .color(it.color.unwrap_or(p.ink)),
                )
                .wrap(),
            );
            if let Some(h) = &it.hover {
                r.on_hover_text(h.as_str());
            }
            ui.add_space(2.0);
        }
        return;
    }
    let per_row = if avail > 600.0 && 2.0 * pair_w + 14.0 <= avail {
        2
    } else {
        1
    };
    egui::Grid::new(id)
        .num_columns(per_row * 2)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            for (i, it) in items.iter().enumerate() {
                ui.label(RichText::new(&it.label).color(p.muted));
                let r = ui.label(
                    RichText::new(&it.value)
                        .family(egui::FontFamily::Monospace)
                        .color(it.color.unwrap_or(p.ink)),
                );
                if let Some(h) = &it.hover {
                    r.on_hover_text(h.as_str());
                }
                if (i + 1) % per_row == 0 {
                    ui.end_row();
                }
            }
        });
}

/// "Ja"/"nee" voor de mogelijkhedenlijst.
pub fn yes_no(b: bool) -> &'static str {
    if b {
        tr!("ja")
    } else {
        tr!("nee")
    }
}

/// Wat een apparaat volgens de hub aan het doen is, voor in een regel.
pub fn activity_text(a: &Activity) -> Option<String> {
    Some(match a {
        Activity::Idle => return None,
        Activity::Connecting => tr!("verbinden").into(),
        Activity::Slewing { .. } => tr!("richten").into(),
        Activity::Parking => tr!("parkeren").into(),
        Activity::Homing => tr!("naar de thuisstand").into(),
        Activity::MovingAxis => tr!("handmatig bewegen").into(),
        Activity::Exposing { progress, .. } => {
            tr!("belichten {a}%", a = format!("{:.0}", progress * 100.0))
        }
        Activity::Downloading => tr!("beeld ophalen").into(),
        Activity::MovingFocuser { target } => tr!("naar stand {a}", a = target),
        Activity::MovingFilter { .. } => tr!("filter wisselen").into(),
        Activity::Rotating { target } => tr!("draaien naar {a}°", a = format!("{target:.1}")),
        Activity::PanelBusy => tr!("flatpaneel bezig").into(),
    })
}

/// Hoek in graden tussen twee punten aan de hemel (RA in uren, Dec in graden).
pub fn separation_deg(ra1_h: f64, dec1: f64, ra2_h: f64, dec2: f64) -> f64 {
    let (r1, d1) = ((ra1_h * 15.0).to_radians(), dec1.to_radians());
    let (r2, d2) = ((ra2_h * 15.0).to_radians(), dec2.to_radians());
    let c = d1.sin() * d2.sin() + d1.cos() * d2.cos() * (r1 - r2).cos();
    c.clamp(-1.0, 1.0).acos().to_degrees()
}

/// Wat een apparaat nu doet, met iets dat beweegt: een voortgangsbalk bij belichten en
/// ophalen, anders een draaiende stip met de tekst (bij richten met de afstand die nog rest).
pub fn activity_line(ui: &mut Ui, p: &Palette, snap: &HubSnapshot, kind: DeviceKind, a: &Activity) {
    match a {
        Activity::Idle => {}
        Activity::Exposing { progress, seconds } => {
            crate::fx::progress_bar(
                ui,
                p,
                Some(*progress as f32),
                &tr!("Belichten · {a} s", a = format!("{seconds:.0}")),
            );
        }
        Activity::Downloading => {
            crate::fx::progress_bar(ui, p, None, tr!("Beeld ophalen…"));
        }
        other => {
            let mut text = activity_text(other).unwrap_or_default();
            if let Activity::Slewing { ra_h, dec_deg } = other {
                let left = (kind == DeviceKind::Mount)
                    .then(|| snap.mount.as_ref().and_then(|m| m.status.as_ref()))
                    .flatten()
                    .map(|st| separation_deg(st.ra_h, st.dec_deg, *ra_h, *dec_deg));
                if let Some(d) = left {
                    text = tr!("richten · nog {a}°", a = format!("{d:.1}"));
                }
            }
            ui.horizontal(|ui| {
                crate::fx::orbit_spinner(ui, p, 18.0);
                let mut c = text.chars();
                let cap = c
                    .next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default();
                ui.label(RichText::new(cap).size(12.5).color(p.accent));
            });
        }
    }
}

/// Breedte van de linkerkolom met de apparaatkaarten.
const LEFT_W: f32 = 330.0;
/// Ruimte tussen de linker- en de rechterkolom.
const COL_GAP: f32 = 16.0;

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    sh.dev_load();
    header(ui, p, sh);
    if let Some((t, err)) = sh.devices.notice.clone() {
        let kind = if err {
            NoticeKind::Error
        } else {
            NoticeKind::Info
        };
        if notice(ui, p, kind, &t, Some(tr!("Sluiten"))) {
            sh.devices.notice = None;
        }
        ui.add_space(8.0);
    }
    let full = ui.available_width();
    let left_w = LEFT_W.min((full * 0.36).max(306.0));
    let gap = ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        // geen tussenruimte van egui tussen de kolommen: alleen COL_GAP
        ui.spacing_mut().item_spacing.x = 0.0;
        let left = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.set_width(left_w);
            // gekozen apparaten als volledige kaart; de rest compact in één kaart
            for k in DeviceKind::ALL {
                if sh.devices.choices[idx(k)].is_set() {
                    connect::device_card(ui, p, sh, k);
                    ui.add_space(10.0);
                }
            }
            if DeviceKind::ALL
                .iter()
                .any(|k| !sh.devices.choices[idx(*k)].is_set())
            {
                connect::unchosen_card(ui, p, sh);
                ui.add_space(10.0);
            }
            // in de oefenmodus zit dit in de virtuele telescoop
            if sh.practice.is_none() && sh.devices.choices.contains(&DriverChoice::Sim) {
                other::simulator_card(ui, p, sh);
                ui.add_space(10.0);
            }
            other::safety_card(ui, p, sh);
        });
        ui.add_space(COL_GAP);
        // werkelijke breedte links (lange teksten kunnen hem iets breder maken)
        let main_w = (full - left.response.rect.width() - COL_GAP).max(320.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.set_width(main_w);
            ui.set_max_width(main_w);
            main_area(ui, p, sh);
        });
    });
    mount::dialogs(ui, p, sh);
}

/// Ondertitel: wat er nu verbonden is (ook PHD2), of dat er nog niets gekozen is.
fn subtitle(sh: &Shared) -> String {
    let chosen = sh.devices.choices.iter().filter(|c| c.is_set()).count();
    let mut on: Vec<String> = DeviceKind::ALL
        .iter()
        .filter(|k| sh.devices.connected(**k))
        .map(|k| kind_name(*k).to_string())
        .collect();
    let devices_on = on.len();
    if sh.devices.guide.connected() {
        on.push("PHD2".into());
    }
    if on.is_empty() {
        return if chosen == 0 {
            tr!("Nog geen apparaten gekozen · montering, camera, focuser en filterwiel zelf bedienen")
                .to_string()
        } else {
            tr!(
                "{a} apparaat/apparaten gekozen, nog niets verbonden",
                a = chosen
            )
        };
    }
    let mut t = tr!("Verbonden: {a}", a = on.join(", "));
    if chosen > devices_on {
        t.push_str(" · ");
        t.push_str(&tr!("{a} nog niet verbonden", a = chosen - devices_on));
    }
    t
}

fn header(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let chosen = sh.devices.choices.iter().filter(|c| c.is_set()).count();
    let connected = DeviceKind::ALL
        .iter()
        .filter(|k| sh.devices.connected(**k))
        .count();
    let sub = subtitle(sh);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            // de ondertitel loopt om vóór de knoppen rechts
            ui.set_max_width((ui.available_width() - 370.0).max(240.0));
            page_header(ui, p, tr!("Apparatuur"), &sub)
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let attached = sh.devices.any_attached();
            let guiding = sh.devices.guide.guider.is_some();
            let stop = btn(ui, p, BtnKind::Danger, attached || guiding, tr!("Alles stoppen"))
                .on_hover_text(tr!(
                    "Geleiden stoppen, richten en bewegen stoppen, belichting afbreken, focuser stoppen"
                ));
            if stop.clicked() {
                sh.devices.cam.looping = false;
                sh.devices.focus.stop();
                sh.devices.mount.nudging = None;
                // eerst het geleiden: een montering die stopt of richt mag niet bijgestuurd
                // worden (het verzoek gaat direct de deur uit; de montering wacht er niet op)
                sh.guide_stop_all();
                if let Some(h) = &sh.devices.hub {
                    h.stop_all();
                }
            }
            let any_conn = DeviceKind::ALL.iter().any(|k| {
                sh.devices
                    .snap
                    .state(*k)
                    .is_some_and(|s| s.conn != ConnState::Disconnected)
            });
            if btn(ui, p, BtnKind::Normal, any_conn, tr!("Alles verbreken")).clicked() {
                for k in DeviceKind::ALL {
                    sh.dev_disconnect(k);
                }
            }
            if btn(
                ui,
                p,
                BtnKind::Normal,
                chosen > connected,
                tr!("Alles verbinden"),
            )
            .clicked()
            {
                for k in DeviceKind::ALL {
                    if !sh.devices.connected(k) {
                        sh.dev_connect(k);
                    }
                }
            }
        });
    });
}

fn main_area(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let d = &sh.devices;
    let any_conn = DeviceKind::ALL.iter().any(|k| d.connected(*k));
    if !any_conn {
        // verbonden met PHD2 maar (nog) geen apparaten: het geleiden bovenaan
        let guiding_first = sh.devices.guide.guider.is_some();
        if guiding_first {
            guiding::card_ui(ui, p, sh);
            ui.add_space(10.0);
        }
        start_hint(ui, p, sh);
        if !guiding_first {
            guiding::card_ui(ui, p, sh);
            ui.add_space(10.0);
        }
    } else {
        if d.connected(DeviceKind::Mount) {
            sh.practice_jump(ui, &[Step::Unpark, Step::Centre]);
            mount::panel(ui, p, sh);
            ui.add_space(10.0);
            if sh.devices.iopt.control.is_some() {
                ioptron_panel::panel(ui, p, sh);
                ui.add_space(10.0);
            }
        }
        if sh.devices.connected(DeviceKind::Camera) {
            sh.practice_jump(ui, &[Step::Test]);
            camera::panel(ui, p, sh);
            ui.add_space(10.0);
            if sh.devices.canon.control.is_some() {
                canon_panel::panel(ui, p, sh);
                ui.add_space(10.0);
            }
            sh.practice_jump(ui, &[Step::Focus]);
            focus::aid_card(ui, p, sh);
            ui.add_space(10.0);
            sh.practice_jump(ui, &[Step::Flats]);
            flats::card_ui(ui, p, sh);
            ui.add_space(10.0);
        }
        if sh.devices.connected(DeviceKind::Camera) || sh.devices.connected(DeviceKind::Mount) {
            platesolve::card_ui(ui, p, sh);
            ui.add_space(10.0);
        }
        sh.practice_jump(ui, &[Step::Guide]);
        guiding::card_ui(ui, p, sh);
        ui.add_space(10.0);
        let foc = sh.devices.connected(DeviceKind::Focuser);
        let fw = sh.devices.connected(DeviceKind::FilterWheel);
        if foc || fw {
            let w = ui.available_width();
            if foc && fw && w > 640.0 {
                let half = (w - 10.0 - 2.0 * ui.spacing().item_spacing.x) / 2.0;
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        other::focuser_card(ui, p, sh);
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        other::wheel_card(ui, p, sh);
                    });
                });
            } else {
                if foc {
                    other::focuser_card(ui, p, sh);
                    ui.add_space(10.0);
                }
                if fw {
                    other::wheel_card(ui, p, sh);
                }
            }
            ui.add_space(10.0);
            if foc {
                focus::af_card(ui, p, sh);
                ui.add_space(10.0);
            }
        }
        let rot = sh.devices.connected(DeviceKind::Rotator);
        let panel = sh.devices.connected(DeviceKind::FlatPanel);
        if rot || panel {
            let w = ui.available_width();
            if rot && panel && w > 640.0 {
                let half = (w - 10.0 - 2.0 * ui.spacing().item_spacing.x) / 2.0;
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        other::rotator_card(ui, p, sh);
                    });
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.set_width(half);
                        other::panel_card(ui, p, sh);
                    });
                });
            } else {
                if rot {
                    other::rotator_card(ui, p, sh);
                    ui.add_space(10.0);
                }
                if panel {
                    other::panel_card(ui, p, sh);
                }
            }
            ui.add_space(10.0);
        }
    }
    if sh.devices.any_attached() || !sh.devices.log.is_empty() {
        other::log_card(ui, p, sh);
    }
}

fn start_hint(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let chosen = sh.devices.choices.iter().any(|c| c.is_set());
    if chosen {
        let connecting = DeviceKind::ALL.iter().any(|k| {
            sh.devices
                .snap
                .state(*k)
                .is_some_and(|s| s.conn == ConnState::Connecting)
        });
        if connecting {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    crate::fx::orbit_spinner(ui, p, 22.0);
                    ui.label(RichText::new(tr!("Verbinden…")).color(p.ink));
                });
            });
        } else if notice(
            ui,
            p,
            NoticeKind::Info,
            tr!(
                "Nog niets verbonden. Klik bij een apparaat op Verbinden; zodra het verbonden is, \
                 verschijnt hier de bediening."
            ),
            Some(tr!("Alles verbinden")),
        ) {
            for k in DeviceKind::ALL {
                if !sh.devices.connected(k) {
                    sh.dev_connect(k);
                }
            }
        }
        ui.add_space(10.0);
        return;
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if crate::widgets::empty_state(
            ui,
            p,
            Illustration::Telescope,
            tr!("Eigen aansturing"),
            tr!(
                "Bedien montering, camera, focuser en filterwiel rechtstreeks vanuit Nightgazer: \
                 kies links per apparaat een driver, of probeer alles eerst met de simulator."
            ),
            Some(tr!("Probeer met de simulator")),
        ) {
            sh.dev_try_simulator();
        }
        ui.vertical_centered(|ui| {
            ui.set_max_width(ui.available_width().min(560.0));
            more_help(
                ui,
                p,
                "apparatuur-uitleg",
                tr!(
                    "Kies links per apparaat een driver: een Alpaca-apparaat op je netwerk \
                     (bijvoorbeeld via ASCOM Remote of de ASCOM-simulators), een ASCOM-driver op \
                     deze Windows-computer, een iOptron-montering rechtstreeks via de seriële \
                     poort, een Canon EOS rechtstreeks via USB, of de ingebouwde simulator. De \
                     simulator gedraagt zich als een echte opstelling met een Canon 6D op je \
                     telescoop: richten, opnames met sterren, focus en filters. Zo kun je alles \
                     eerst rustig uitproberen, zonder NINA."
                ),
            );
        });
    });
    ui.add_space(10.0);
}

/// Rechte klimming als "05u35m17s" (Engels: "05h35m17s").
pub fn ra_fmt(h: f64) -> String {
    let s = nachtwacht_devices::manager::fmt_ra(h);
    if matches!(nachtwacht_i18n::lang(), nachtwacht_i18n::Lang::En) {
        s.replacen('u', "h", 1)
    } else {
        s
    }
}

/// Bevestiging "Richten en centreren op …" (voor Kadreren en Doelen).
pub fn confirm_centre(name: String, ra_h: f64, dec: f64) -> mount::Confirm {
    mount::Confirm::Centre(mount::Target { name, ra_h, dec })
}

/// Seconden tot een tijdstip (voor de aftelling van opnieuw verbinden).
pub fn secs_until(t: chrono::DateTime<chrono::Utc>) -> i64 {
    (t - nachtwacht_core::clock::now()).num_seconds().max(0)
}

/// Kort lokaal tijdstip met seconden.
pub fn hms(t: chrono::DateTime<chrono::Utc>) -> String {
    t.with_timezone(&chrono::Local)
        .format("%H:%M:%S")
        .to_string()
}

/// Wanneer een werkthread voor het laatst iets deed (voor "bezig…").
pub fn elapsed_s(t: Option<Instant>) -> f32 {
    t.map(|t| t.elapsed().as_secs_f32()).unwrap_or(f32::MAX)
}

/// Naam van een soort, vertaald.
pub fn kind_name(kind: DeviceKind) -> &'static str {
    kind_label(kind)
}

/// Kleur van een logregel.
pub fn level_color(p: &Palette, l: EventLevel) -> Color32 {
    match l {
        EventLevel::Info => p.muted,
        EventLevel::Warn => p.warning,
        EventLevel::Error => p.critical,
    }
}
