//! iOptron-, ASCOM- en Canon-velden op de apparaatkaarten: seriële poort en baudrate voor een
//! iOptron-montering, een geïnstalleerde ASCOM-driver met zijn eigen instellingenvenster, of
//! een Canon EOS die over USB aangesloten is.
//!
//! Poorten en camera's opsommen, het ASCOM-profiel lezen en het venster van de driver openen
//! kan even duren (of blijft hangen tot de gebruiker het venster sluit); dat loopt altijd in een
//! werkthread en meldt zich terug via [`DevMsg`].

use super::*;
use nachtwacht_devices::ascom::{self, AscomDriverEntry};
use nachtwacht_devices::canon;
use nachtwacht_devices::ioptron::{self, PortInfo};
use nachtwacht_devices::ptp::PtpDeviceEntry;

/// De iOptron-velden zoals gekozen of getypt.
#[derive(Debug, Clone, Default)]
pub struct IoptronEdit {
    pub port: String,
    /// 0 = automatisch (eerst 9600, dan 115200).
    pub baud: u32,
    /// De poort zelf intikken in plaats van uit de lijst kiezen.
    pub manual: bool,
}

/// Gevonden seriële poorten.
#[derive(Debug, Clone, Default)]
pub struct PortList {
    pub busy: bool,
    pub done: bool,
    pub ports: Vec<PortInfo>,
}

/// Geïnstalleerde ASCOM-drivers van één soort.
#[derive(Debug, Clone, Default)]
pub struct AscomList {
    pub busy: bool,
    pub done: bool,
    /// Versie van het ASCOM Platform; `None` als het niet geïnstalleerd is.
    pub platform: Option<String>,
    pub drivers: Vec<AscomDriverEntry>,
}

/// Gevonden Canon-camera's.
#[derive(Debug, Clone, Default)]
pub struct CanonList {
    pub busy: bool,
    pub done: bool,
    pub cameras: Vec<PtpDeviceEntry>,
}

/// Het instellingenvenster van een ASCOM-driver.
#[derive(Debug, Clone, Default)]
pub struct AscomSetup {
    /// Het venster is open (de werkthread wacht tot het sluit).
    pub open: bool,
    pub result: Option<Result<(), String>>,
}

// ───────────────────────────── testhaken ─────────────────────────────

/// `NACHTWACHT_ASCOM_DEMO`: doen alsof dit Windows met het ASCOM Platform is (voor
/// schermafbeeldingen op Linux). `geen`: platform niet geïnstalleerd; `leeg`: geen drivers;
/// elke andere waarde: een paar voorbeelddrivers.
fn ascom_demo() -> Option<String> {
    std::env::var("NACHTWACHT_ASCOM_DEMO").ok()
}

/// Kan ASCOM hier gekozen worden (Windows, of de testhaak).
pub fn ascom_available() -> bool {
    ascom::available() || ascom_demo().is_some()
}

fn entry(progid: &str, name: &str) -> AscomDriverEntry {
    AscomDriverEntry {
        progid: progid.into(),
        name: name.into(),
    }
}

fn ascom_scan(kind: DeviceKind) -> (Option<String>, Vec<AscomDriverEntry>) {
    match ascom_demo().as_deref() {
        None => (ascom::platform_version(), ascom::list_drivers(kind)),
        Some("geen") => (None, Vec::new()),
        Some("leeg") => (Some("7.0".into()), Vec::new()),
        Some(_) => {
            std::thread::sleep(Duration::from_millis(300));
            let list = match kind {
                DeviceKind::Mount => vec![
                    entry("ASCOM.iOptron2017.Telescope", "iOptron ASCOM Driver 2017"),
                    entry("ASCOM.Simulator.Telescope", "Telescope Simulator for .NET"),
                ],
                DeviceKind::Camera => vec![entry("ASCOM.Simulator.Camera", "Camera V3 simulator")],
                DeviceKind::Focuser => {
                    vec![entry("ASCOM.Simulator.Focuser", "Focuser Simulator")]
                }
                DeviceKind::FilterWheel => {
                    vec![entry(
                        "ASCOM.Simulator.FilterWheel",
                        "Filter Wheel Simulator",
                    )]
                }
                DeviceKind::Rotator => vec![entry("ASCOM.Simulator.Rotator", "Rotator Simulator")],
                DeviceKind::FlatPanel => vec![entry(
                    "ASCOM.Simulator.CoverCalibrator",
                    "CoverCalibrator Simulator",
                )],
            };
            (Some("7.0".into()), list)
        }
    }
}

/// Seriële poorten van het systeem, plus die uit `NACHTWACHT_PORTS_DEMO`
/// (`COM3=Omschrijving;COM4=…`, een testhaak voor schermafbeeldingen).
fn scan_ports() -> Vec<PortInfo> {
    let mut list = ioptron::list_ports();
    if std::env::var("NACHTWACHT_IOPTRON_DEMO").is_ok_and(|v| v != "kaart") {
        list.push(PortInfo {
            name: "nep".into(),
            description: "demo (FakeIoptron)".into(),
        });
    }
    if let Ok(v) = std::env::var("NACHTWACHT_PORTS_DEMO") {
        for part in v.split(';').filter(|s| !s.trim().is_empty()) {
            let (name, description) = part.split_once('=').unwrap_or((part, ""));
            list.push(PortInfo {
                name: name.trim().into(),
                description: description.trim().into(),
            });
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// Aangesloten Canon-camera's, plus de nagebootste 6D als `NACHTWACHT_CANON_DEMO` gezet is
/// (een testhaak voor schermafbeeldingen en proeven zonder camera).
pub fn scan_canon() -> Vec<PtpDeviceEntry> {
    let mut list = canon::list_cameras();
    if std::env::var_os("NACHTWACHT_CANON_DEMO").is_some() {
        std::thread::sleep(Duration::from_millis(300));
        list.push(canon::demo_entry());
    }
    list
}

/// Hoe een camera in de lijst staat: "Canon EOS 6D · usb:1:7".
pub fn camera_label(c: &PtpDeviceEntry) -> String {
    if c.id.is_empty() {
        c.name.clone()
    } else {
        format!("{} · {}", c.name, c.id)
    }
}

// ───────────────────────────── werkthreads ─────────────────────────────

impl Shared {
    /// Zoek seriële poorten (werkthread).
    pub fn dev_scan_ports(&mut self, ctx: &egui::Context) {
        if self.devices.ports.busy {
            return;
        }
        self.devices.ports.busy = true;
        self.dev_spawn(ctx, || DevMsg::Ports(scan_ports()));
    }

    /// Zoek aangesloten Canon-camera's (werkthread).
    pub fn dev_scan_canon(&mut self, ctx: &egui::Context) {
        if self.devices.canon_list.busy {
            return;
        }
        self.devices.canon_list.busy = true;
        self.dev_spawn(ctx, || DevMsg::CanonCameras(scan_canon()));
    }

    /// Lees het ASCOM-profiel voor deze soort (werkthread).
    pub fn dev_scan_ascom(&mut self, ctx: &egui::Context, kind: DeviceKind) {
        let l = &mut self.devices.ascom_list[idx(kind)];
        if l.busy {
            return;
        }
        l.busy = true;
        self.dev_spawn(ctx, move || {
            let (platform, drivers) = ascom_scan(kind);
            DevMsg::AscomDrivers(kind, platform, drivers)
        });
    }

    /// Open het instellingenvenster van de driver (werkthread; keert terug als het sluit).
    pub fn dev_ascom_setup(&mut self, ctx: &egui::Context, kind: DeviceKind, progid: String) {
        let s = &mut self.devices.ascom_setup[idx(kind)];
        if s.open {
            return;
        }
        s.open = true;
        s.result = None;
        let demo = ascom_demo().is_some();
        self.dev_spawn(ctx, move || {
            let r = if demo {
                std::thread::sleep(Duration::from_secs(20));
                Ok(())
            } else {
                ascom::setup_dialog(&progid).map_err(|e| e.to_string())
            };
            DevMsg::AscomSetup(kind, r)
        });
    }

    /// Een bericht van een van de werkthreads hierboven.
    pub fn dev_native_msg(&mut self, m: DevMsg) {
        match m {
            DevMsg::Ports(list) => {
                let p = &mut self.devices.ports;
                p.busy = false;
                p.done = true;
                p.ports = list;
                // een getypte poort die nu in de lijst staat: weer gewoon kiezen
                let e = &mut self.devices.ioptron;
                if e.manual && p.ports.iter().any(|x| x.name == e.port) {
                    e.manual = false;
                }
            }
            DevMsg::AscomDrivers(kind, platform, drivers) => {
                let l = &mut self.devices.ascom_list[idx(kind)];
                l.busy = false;
                l.done = true;
                l.platform = platform;
                l.drivers = drivers;
            }
            DevMsg::CanonCameras(list) => {
                let l = &mut self.devices.canon_list;
                l.busy = false;
                l.done = true;
                l.cameras = list;
                // naam bij het gekozen id bijwerken
                let id = self.devices.canon_id.clone();
                if let Some(c) = l.cameras.iter().find(|c| c.id == id && !id.is_empty()) {
                    self.devices.canon_name = c.name.clone();
                }
            }
            DevMsg::AscomSetup(kind, r) => {
                let s = &mut self.devices.ascom_setup[idx(kind)];
                s.open = false;
                s.result = Some(r);
            }
            _ => {}
        }
    }

    /// Zet de iOptron-keuze uit de velden en bewaar hem.
    fn ioptron_commit(&mut self) {
        let e = &self.devices.ioptron;
        let c = DriverChoice::Ioptron {
            poort: e.port.trim().to_string(),
            baud: e.baud,
        };
        let i = idx(DeviceKind::Mount);
        if self.devices.choices[i] != c {
            self.devices.choices[i] = c;
            self.dev_save();
        }
    }

    /// Zet de Canon-keuze (id leeg = de eerste Canon) en bewaar hem.
    fn canon_commit(&mut self, id: String, name: String) {
        self.devices.canon_id = id.clone();
        self.devices.canon_name = name;
        let c = DriverChoice::Canon { id };
        let i = idx(DeviceKind::Camera);
        if self.devices.choices[i] != c {
            self.devices.choices[i] = c;
            self.dev_choice_changed(DeviceKind::Camera);
        } else {
            self.dev_save();
        }
    }
}

// ───────────────────────────── iOptron ─────────────────────────────

const BAUDS: [u32; 3] = [0, 9600, 115_200];

fn baud_label(b: u32) -> String {
    match b {
        0 => tr!("Automatisch").to_string(),
        b => format!("{b}"),
    }
}

fn port_label(p: &PortInfo) -> String {
    if p.description.is_empty() {
        p.name.clone()
    } else {
        format!("{} · {}", p.name, p.description)
    }
}

/// Note onder de velden: wat bewerkt kan worden en wat niet.
fn small(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).size(11.5).color(color)).wrap());
}

/// Breedte van de labels links op een apparaatkaart (Verbinding, Poort, Adres …): de breedste
/// in de huidige taal, zodat alle bediening op één lijn begint.
fn label_w(ui: &Ui) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    [
        tr!("Verbinding"),
        tr!("Driver"),
        tr!("Poort"),
        tr!("Baudrate"),
        tr!("Adres"),
        tr!("Camera"),
    ]
    .iter()
    .map(|t| {
        ui.fonts_mut(|f| {
            f.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x
        })
    })
    .fold(40.0_f32, f32::max)
        + 6.0
}

/// Een regel "label  bediening" op een apparaatkaart; alle labels even breed.
pub fn field_row<R>(ui: &mut Ui, p: &Palette, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let w = label_w(ui);
    ui.horizontal(|ui| {
        let h = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(w, h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(w);
                ui.label(RichText::new(label).color(p.muted));
            },
        );
        add(ui)
    })
    .inner
}

/// Een rondje met een i, met uitleg als je eroverheen gaat (het lettertype heeft geen ⓘ).
pub fn info_icon(ui: &mut Ui, p: &Palette, tip: &str) {
    let (r, resp) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::hover());
    let col = if resp.hovered() { p.ink } else { p.muted };
    let c = r.center();
    ui.painter()
        .circle_stroke(c, 7.0, egui::Stroke::new(1.2, col));
    ui.painter().text(
        c + egui::vec2(0.0, 0.5),
        egui::Align2::CENTER_CENTER,
        "i",
        egui::FontId::proportional(11.0),
        col,
    );
    resp.on_hover_text(tip);
}

/// Knopje "opnieuw zoeken" met een getekend pijltje (het lettertype heeft geen ⟳).
pub fn refresh_button(ui: &mut Ui, p: &Palette, enabled: bool, tip: &str) -> bool {
    let size = egui::vec2(26.0, ui.spacing().interact_size.y);
    let r = ui.add_enabled(enabled, egui::Button::new("").min_size(size));
    let col = if enabled { p.muted } else { p.faint };
    let c = r.rect.center();
    let painter = ui.painter_at(r.rect);
    use std::f32::consts::PI;
    let rad = 5.5;
    let (a0, a1) = (-0.30 * PI, 1.45 * PI);
    let pts: Vec<_> = (0..=28)
        .map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / 28.0;
            c + egui::vec2(a.cos(), a.sin()) * rad
        })
        .collect();
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.5, col)));
    let end = c + egui::vec2(a1.cos(), a1.sin()) * rad;
    let tangent = egui::vec2(-a1.sin(), a1.cos());
    let normal = egui::vec2(a1.cos(), a1.sin());
    painter.add(egui::Shape::convex_polygon(
        vec![end + tangent * 3.0, end + normal * 2.6, end - normal * 2.6],
        col,
        egui::Stroke::NONE,
    ));
    r.on_hover_text(tip).clicked()
}

pub fn ioptron_fields(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    ctx: &egui::Context,
    locked: bool,
) {
    if !sh.devices.ports.done && !sh.devices.ports.busy {
        sh.dev_scan_ports(ctx);
    }
    let ports = sh.devices.ports.clone();
    let mut commit = false;
    let mut rescan = false;
    ui.add_enabled_ui(!locked, |ui| {
        field_row(ui, p, tr!("Poort"), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let e = &mut sh.devices.ioptron;
            let listed = ports.ports.iter().find(|x| x.name == e.port);
            let shown = match (listed, e.manual, e.port.trim().is_empty()) {
                (_, true, _) => tr!("Zelf invullen").to_string(),
                (Some(x), _, _) => port_label(x),
                (None, _, true) => tr!("Kies een poort").to_string(),
                (None, _, false) => e.port.clone(),
            };
            let w = (ui.available_width() - 30.0).max(100.0);
            ui.scope(|ui| {
                ui.set_max_width(w);
                egui::ComboBox::from_id_salt("ioptron-poort")
                    .selected_text(shown)
                    .width(w - 2.0)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for x in &ports.ports {
                            let sel = !e.manual && x.name == e.port;
                            if ui
                                .add(egui::Button::selectable(sel, port_label(x)))
                                .clicked()
                            {
                                e.port = x.name.clone();
                                e.manual = false;
                                commit = true;
                            }
                        }
                        if ports.ports.is_empty() {
                            ui.label(
                                RichText::new(tr!("Geen poorten gevonden"))
                                    .size(12.0)
                                    .color(p.muted),
                            );
                        }
                        ui.separator();
                        if ui
                            .add(egui::Button::selectable(e.manual, tr!("Zelf invullen…")))
                            .clicked()
                        {
                            e.manual = true;
                        }
                    });
            });
            rescan = refresh_button(ui, p, !ports.busy, tr!("Poorten opnieuw zoeken"));
        });
        let e = &mut sh.devices.ioptron;
        let unlisted = !e.port.trim().is_empty() && !ports.ports.iter().any(|x| x.name == e.port);
        if e.manual || (ports.done && unlisted) {
            field_row(ui, p, "", |ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(&mut e.port)
                        .desired_width(ui.available_width())
                        .hint_text(if cfg!(windows) {
                            "COM3"
                        } else {
                            "/dev/ttyUSB0"
                        }),
                );
                commit |= r.changed();
            });
        }
        field_row(ui, p, tr!("Baudrate"), |ui| {
            let mut b = e.baud;
            egui::ComboBox::from_id_salt("ioptron-baud")
                .selected_text(baud_label(b))
                .width(130.0)
                .show_ui(ui, |ui| {
                    for x in BAUDS {
                        ui.selectable_value(&mut b, x, baud_label(x));
                    }
                })
                .response
                .on_hover_text(tr!(
                    "Automatisch probeert eerst 9600 baud (CEM25, iEQ30/45, CEM60) en daarna \
                     115200 (CEM40-reeks)"
                ));
            if b != e.baud {
                e.baud = b;
                commit = true;
            }
        });
    });
    if rescan {
        sh.devices.ports.done = false;
        sh.dev_scan_ports(ctx);
    }
    if commit {
        sh.ioptron_commit();
    }
    let ports = &sh.devices.ports;
    if ports.busy {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(
                RichText::new(tr!("Poorten zoeken…"))
                    .size(12.0)
                    .color(p.muted),
            );
        });
    } else if ports.done && ports.ports.is_empty() {
        small(
            ui,
            tr!(
                "Geen seriële poorten gevonden. Zit de kabel erin en staat de montering aan? Een \
                 USB-serieelkabel of de USB-poort van de montering heeft een driver voor de chip \
                 nodig (bijvoorbeeld Prolific, FTDI, CH340 of CP210x); in Apparaatbeheer staat de \
                 poort dan onder Poorten (COM & LPT). Je kunt de naam ook zelf invullen."
            ),
            p.warning,
        );
    }
    if sh.devices.ioptron.port.trim().is_empty() {
        small(
            ui,
            tr!("Kies de poort waaraan de montering hangt"),
            p.warning,
        );
    }
    if !locked {
        small(
            ui,
            tr!(
                "Rechtstreeks via het iOptron-protocol, zonder ASCOM: CEM25(/P), CEM25-EC, \
                 CEM40(-EC), CEM60(-EC), iEQ30 Pro, iEQ45 Pro, SmartEQ Pro+ en Cube II, in \
                 equatoriale stand."
            ),
            p.faint,
        );
    }
}

/// Model, firmware en een eventuele waarschuwing van de verbonden iOptron-montering.
pub fn ioptron_connected_info(ui: &mut Ui, p: &Palette, sh: &Shared) {
    let Some(x) = sh.devices.iopt.extras.as_ref() else {
        return;
    };
    let fw = &x.firmware;
    let d = |o: &Option<String>| o.clone().unwrap_or_else(|| "?".into());
    let row = |ui: &mut Ui, k: &str, v: String| {
        ui.label(RichText::new(k).size(11.5).color(p.faint));
        ui.label(RichText::new(v).size(11.5).color(p.muted));
        ui.end_row();
    };
    egui::Grid::new("ioptron-info")
        .num_columns(2)
        .spacing([8.0, 1.0])
        .show(ui, |ui| {
            row(ui, tr!("Poort"), format!("{} · {} baud", x.port, x.baud));
            row(ui, tr!("Hoofdbord"), d(&fw.mainboard));
            row(ui, tr!("Handcontroller"), d(&fw.hand_controller));
            row(
                ui,
                tr!("Motoren"),
                format!("RA {} · Dec {}", d(&fw.ra_motor), d(&fw.dec_motor)),
            );
        });
    if let Some(w) = &x.warning {
        small(ui, w.clone(), p.warning);
    }
}

// ───────────────────────────── ASCOM ─────────────────────────────

pub fn ascom_fields(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    kind: DeviceKind,
    ctx: &egui::Context,
    connected: bool,
) {
    let i = idx(kind);
    if !ascom_available() {
        small(
            ui,
            tr!(
                "ASCOM-drivers werken alleen op Windows. Gebruik op deze computer Alpaca (bv. via \
                 ASCOM Remote op de Windows-laptop) of de iOptron-driver."
            ),
            p.warning,
        );
        return;
    }
    if !sh.devices.ascom_list[i].done && !sh.devices.ascom_list[i].busy {
        sh.dev_scan_ascom(ctx, kind);
    }
    let list = sh.devices.ascom_list[i].clone();
    let cur = match &sh.devices.choices[i] {
        DriverChoice::Ascom { progid } => progid.clone(),
        _ => String::new(),
    };
    let mut pick: Option<String> = None;
    let mut rescan = false;
    ui.add_enabled_ui(!connected, |ui| {
        field_row(ui, p, tr!("Driver"), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let shown = list
                .drivers
                .iter()
                .find(|d| d.progid == cur)
                .map(|d| d.name.clone())
                .unwrap_or_else(|| {
                    if cur.is_empty() {
                        tr!("Kies een driver").to_string()
                    } else {
                        cur.clone()
                    }
                });
            let full = list
                .drivers
                .iter()
                .find(|d| d.progid == cur)
                .map(|d| format!("{}\n{}", d.name, d.progid))
                .unwrap_or_else(|| cur.clone());
            let w = (ui.available_width() - 30.0).max(120.0);
            ui.scope(|ui| {
                ui.set_max_width(w);
                egui::ComboBox::from_id_salt(("ascom-driver", i))
                    .selected_text(shown)
                    .width(w - 2.0)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for d in &list.drivers {
                            if ui
                                .add(egui::Button::selectable(d.progid == cur, d.name.as_str()))
                                .on_hover_text(d.progid.as_str())
                                .clicked()
                            {
                                pick = Some(d.progid.clone());
                            }
                        }
                        if list.drivers.is_empty() {
                            ui.label(
                                RichText::new(tr!("Geen drivers gevonden"))
                                    .size(12.0)
                                    .color(p.muted),
                            );
                        }
                    })
                    .response
                    .on_hover_text(&full);
            });
            rescan = refresh_button(ui, p, !list.busy, tr!("Drivers opnieuw zoeken"));
        });
    });
    if let Some(progid) = pick {
        sh.devices.ascom[i] = progid.clone();
        if sh.devices.choices[i]
            != (DriverChoice::Ascom {
                progid: progid.clone(),
            })
        {
            sh.devices.choices[i] = DriverChoice::Ascom { progid };
            sh.dev_save();
        }
    }
    if rescan {
        sh.devices.ascom_list[i].done = false;
        sh.dev_scan_ascom(ctx, kind);
    }
    if list.busy {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(
                RichText::new(tr!("ASCOM-drivers zoeken…"))
                    .size(12.0)
                    .color(p.muted),
            );
        });
    } else if list.done {
        match &list.platform {
            None => small(
                ui,
                tr!(
                    "Het ASCOM Platform is niet geïnstalleerd. Installeer het van ascom-standards.org \
                     en daarna de ASCOM-driver van je apparaat, en zoek dan opnieuw."
                ),
                p.warning,
            ),
            Some(v) if list.drivers.is_empty() => small(
                ui,
                tr!(
                    "ASCOM Platform {v} gevonden, maar geen driver voor een {a}. Installeer de \
                     ASCOM-driver van de fabrikant en zoek opnieuw.",
                    v = v,
                    a = kind_name(kind).to_lowercase()
                ),
                p.warning,
            ),
            Some(v) => small(
                ui,
                tr!("ASCOM Platform {v}", v = v),
                p.faint,
            ),
        }
    }
    // instellingen van de driver
    let setup = sh.devices.ascom_setup[i].clone();
    ui.horizontal(|ui| {
        let can = !cur.is_empty() && !connected && !setup.open;
        let r = btn(
            ui,
            p,
            BtnKind::Normal,
            can,
            tr!("Instellingen van de driver…"),
        )
        .on_hover_text(tr!(
            "Opent het instellingenvenster van de ASCOM-driver zelf (poort, model, \
                 locatie …). Nightgazer wacht tot je het sluit."
        ));
        let r = if connected {
            r.on_disabled_hover_text(tr!(
                "Verbreek eerst de verbinding: veel drivers staan hun instellingen niet toe \
                 terwijl ze verbonden zijn"
            ))
        } else {
            r
        };
        if r.clicked() {
            sh.dev_ascom_setup(ctx, kind, cur.clone());
        }
        info_icon(
            ui,
            p,
            tr!(
                "Nightgazer is een 64-bits programma en kan 32-bits drivers die alleen als DLL \
             bestaan niet laden. Gebruik zo'n driver via ASCOM Remote (kies dan Alpaca)."
            ),
        );
    });
    if setup.open {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            small(
                ui,
                tr!("Het venster van de driver is open; sluit het om verder te gaan."),
                p.accent,
            );
        });
    } else if let Some(r) = &setup.result {
        match r {
            Ok(()) => small(ui, tr!("Instellingen van de driver gesloten"), p.muted),
            Err(e) => small(ui, e.clone(), p.critical),
        }
    }
}

// ───────────────────────────── Canon ─────────────────────────────

pub fn canon_fields(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context, locked: bool) {
    if !sh.devices.canon_list.done && !sh.devices.canon_list.busy {
        sh.dev_scan_canon(ctx);
    }
    let list = sh.devices.canon_list.clone();
    let cur = match &sh.devices.choices[idx(DeviceKind::Camera)] {
        DriverChoice::Canon { id } => id.clone(),
        _ => String::new(),
    };
    let first = tr!("Eerste Canon die gevonden wordt");
    let mut pick: Option<(String, String)> = None;
    let mut rescan = false;
    ui.add_enabled_ui(!locked, |ui| {
        field_row(ui, p, tr!("Camera"), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let listed = list.cameras.iter().find(|c| c.id == cur);
            let shown = match (cur.is_empty(), listed) {
                (true, _) => tr!("Eerste Canon").to_string(),
                (false, Some(c)) => c.name.clone(),
                (false, None) if !sh.devices.canon_name.is_empty() => sh.devices.canon_name.clone(),
                (false, None) => cur.clone(),
            };
            let w = (ui.available_width() - 30.0).max(100.0);
            ui.scope(|ui| {
                ui.set_max_width(w);
                egui::ComboBox::from_id_salt("canon-camera")
                    .selected_text(shown.clone())
                    .width(w - 2.0)
                    .truncate()
                    .show_ui(ui, |ui| {
                        if ui
                            .add(egui::Button::selectable(cur.is_empty(), first))
                            .on_hover_text(tr!(
                                "Verbindt met de eerste Canon die aangesloten is; handig als je \
                                 maar één camera hebt"
                            ))
                            .clicked()
                        {
                            pick = Some((String::new(), String::new()));
                        }
                        if !list.cameras.is_empty() {
                            ui.separator();
                        }
                        for c in &list.cameras {
                            if ui
                                .add(egui::Button::selectable(c.id == cur, camera_label(c)))
                                .clicked()
                            {
                                pick = Some((c.id.clone(), c.name.clone()));
                            }
                        }
                        if list.done && list.cameras.is_empty() {
                            ui.label(
                                RichText::new(tr!("Geen Canon gevonden"))
                                    .size(12.0)
                                    .color(p.muted),
                            );
                        }
                    })
                    .response
                    .on_hover_text(listed.map(camera_label).unwrap_or(shown));
            });
            rescan = refresh_button(ui, p, !list.busy, tr!("Camera's opnieuw zoeken"));
        });
    });
    if let Some((id, name)) = pick {
        sh.canon_commit(id, name);
    }
    if rescan {
        sh.devices.canon_list.done = false;
        sh.dev_scan_canon(ctx);
    }
    let list = &sh.devices.canon_list;
    let none = list.done && list.cameras.is_empty();
    if list.busy {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(
                RichText::new(tr!("Camera's zoeken…"))
                    .size(12.0)
                    .color(p.muted),
            );
        });
    } else if list.done && list.cameras.is_empty() && !locked {
        small(
            ui,
            tr!(
                "Geen Canon-camera gevonden. Controleer: de camera staat aan en niet in \
                 slaapstand (druk de ontspanknop half in), de USB-kabel zit erin (liefst \
                 rechtstreeks, niet via een hub), EOS Utility is gesloten en Windows Foto's \
                 (importeren) of Verkenner heeft de camera niet geopend. Klik daarna op het \
                 pijltje."
            ),
            p.warning,
        );
        if !cfg!(windows) {
            small(
                ui,
                tr!(
                    "Onder Linux: koppel de camera los in bestandsbeheer (gvfs neemt hem anders \
                     in beslag) en zorg dat je het USB-apparaat mag openen (udev-regel, zie \
                     Problemen oplossen)."
                ),
                p.warning,
            );
        }
    } else if list.done && !cur.is_empty() && !list.cameras.iter().any(|c| c.id == cur) && !locked {
        small(
            ui,
            tr!(
                "De gekozen camera is nu niet aangesloten. Zet hem aan, of kies Eerste Canon die \
                 gevonden wordt (een USB-adres verandert soms na het opnieuw insteken)."
            ),
            p.warning,
        );
    }
    if !locked && !none {
        small(
            ui,
            tr!(
                "Rechtstreeks over USB (PTP), zonder EOS Utility of de Canon-SDK; onder Windows \
                 met de standaarddriver van Windows. Gemaakt voor de EOS 6D; andere EOS-camera's \
                 uit dezelfde tijd werken naar verwachting ook. Zet de modusknop op M of B en de \
                 lens of camera op handmatig scherpstellen."
            ),
            p.faint,
        );
    }
}
