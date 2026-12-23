//! De vier apparaatkaarten links: driver kiezen, Alpaca-apparaat zoeken (de velden voor
//! iOptron, ASCOM en Canon staan in `native.rs`), verbinden, status en een uitklapbare lijst van wat
//! het apparaat kan.

use std::time::Duration;

use super::*;
use nachtwacht_devices::alpaca::{self, AlpacaDeviceEntry};
use nachtwacht_devices::manager::fmt_dec;
use nachtwacht_devices::{GainMode, SensorType, TrackingRate};

/// Een gevonden Alpaca-server met zijn apparaten.
#[derive(Debug, Clone)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub name: String,
    pub devices: Vec<AlpacaDeviceEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SearchState {
    pub busy: bool,
    pub done: bool,
    pub servers: Vec<Server>,
}

impl Shared {
    /// Zoek Alpaca-servers (netwerk en deze computer, plus het getypte adres) en hun apparaten,
    /// in een werkthread.
    pub fn dev_search(&mut self, ctx: &egui::Context, kind: DeviceKind) {
        let i = idx(kind);
        let typed = {
            let a = &self.devices.alpaca[i];
            a.port
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|_| !a.host.trim().is_empty())
                .map(|p| (a.host.trim().to_string(), p))
        };
        self.devices.search[i] = SearchState {
            busy: true,
            done: false,
            servers: Vec::new(),
        };
        self.dev_spawn(ctx, move || {
            let mut hosts = alpaca::discover(Duration::from_millis(1500));
            if let Some(t) = typed {
                let same = |h: &(String, u16)| {
                    h.1 == t.1 && (h.0 == t.0 || (is_local(&h.0) && is_local(&t.0)))
                };
                if !hosts.iter().any(same) {
                    hosts.push(t);
                }
            }
            let servers = hosts
                .into_iter()
                .map(|(host, port)| {
                    let name = alpaca::server_info(&host, port)
                        .map(|s| s.server_name)
                        .unwrap_or_default();
                    match alpaca::configured_devices(&host, port) {
                        Ok(devices) => Server {
                            host,
                            port,
                            name,
                            devices,
                            error: None,
                        },
                        Err(e) => Server {
                            host,
                            port,
                            name,
                            devices: Vec::new(),
                            error: Some(e.to_string()),
                        },
                    }
                })
                .collect();
            DevMsg::Found(kind, servers)
        });
    }
}

fn is_local(h: &str) -> bool {
    matches!(h, "localhost" | "127.0.0.1" | "::1")
}

/// Soort driver, zoals in de keuzelijst van een kaart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Driver {
    Geen,
    Sim,
    Alpaca,
    Ioptron,
    Ascom,
    Canon,
    Indi,
}

impl Driver {
    fn of(c: &DriverChoice) -> Self {
        match c {
            DriverChoice::Geen => Driver::Geen,
            DriverChoice::Sim => Driver::Sim,
            DriverChoice::Alpaca { .. } => Driver::Alpaca,
            DriverChoice::Ioptron { .. } => Driver::Ioptron,
            DriverChoice::Ascom { .. } => Driver::Ascom,
            DriverChoice::Canon { .. } => Driver::Canon,
            DriverChoice::Indi { .. } => Driver::Indi,
        }
    }

    /// Welke drivers bij deze soort apparaat horen (iOptron alleen voor de montering, Canon
    /// alleen voor de camera).
    fn for_kind(kind: DeviceKind) -> &'static [Driver] {
        match kind {
            DeviceKind::Mount => &[
                Driver::Geen,
                Driver::Sim,
                Driver::Alpaca,
                Driver::Ioptron,
                Driver::Ascom,
                Driver::Indi,
            ],
            DeviceKind::Camera => &[
                Driver::Geen,
                Driver::Sim,
                Driver::Alpaca,
                Driver::Canon,
                Driver::Ascom,
                Driver::Indi,
            ],
            _ => &[
                Driver::Geen,
                Driver::Sim,
                Driver::Alpaca,
                Driver::Ascom,
                Driver::Indi,
            ],
        }
    }

    fn name(self) -> &'static str {
        match self {
            Driver::Geen => tr!("Geen"),
            Driver::Sim => tr!("Simulator"),
            Driver::Alpaca => tr!("Alpaca (netwerk)"),
            Driver::Ioptron => tr!("iOptron (seriële poort)"),
            Driver::Ascom => tr!("ASCOM (Windows)"),
            Driver::Canon => tr!("Canon (USB)"),
            Driver::Indi => tr!("INDI (netwerk)"),
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Driver::Geen => tr!("Geen apparaat van deze soort"),
            Driver::Sim => tr!("Ingebouwde simulator om alles uit te proberen"),
            Driver::Alpaca => {
                tr!("Alpaca-apparaat of ASCOM Remote op het netwerk of deze computer")
            }
            Driver::Ioptron => {
                tr!("iOptron-montering rechtstreeks via USB of RS-232, zonder ASCOM")
            }
            Driver::Ascom => tr!("Een ASCOM-driver die op deze Windows-computer geïnstalleerd is"),
            Driver::Canon => {
                tr!("Canon EOS-camera rechtstreeks via USB, zonder EOS Utility, SDK of ASCOM")
            }
            Driver::Indi => {
                tr!("Apparaat van een INDI-server, bijvoorbeeld een Raspberry Pi bij de telescoop")
            }
        }
    }
}

/// Keuze uit de getypte Alpaca-velden, als ze kloppen.
fn alpaca_choice(a: &AlpacaEdit) -> Option<DriverChoice> {
    let host = a.host.trim();
    let poort = a.port.trim().parse::<u16>().ok().filter(|p| *p > 0)?;
    let nummer = a.number.trim().parse::<u32>().unwrap_or(0);
    (!host.is_empty()).then(|| DriverChoice::Alpaca {
        host: host.to_string(),
        poort,
        nummer,
    })
}

pub fn device_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, kind: DeviceKind) {
    let i = idx(kind);
    let state = sh.devices.snap.state(kind).cloned();
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            kind_icon(ui, kind, p.accent);
            ui.label(
                RichText::new(kind_name(kind))
                    .size(15.0)
                    .family(crate::theme::semibold())
                    .color(p.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let conn = state.as_ref().map(|s| s.conn.clone()).unwrap_or_default();
                if sh.devices.choices[i].is_set() {
                    let (col, text) = conn_look(p, &conn);
                    let r = chip(ui, p, &text, col);
                    if let ConnState::Error(e) = &conn {
                        r.on_hover_text(e.as_str());
                    }
                    if conn == ConnState::Connecting {
                        crate::fx::orbit_spinner(ui, p, 18.0);
                    }
                }
            });
        });
        ui.add_space(2.0);
        // driver
        let conn_now = state.as_ref().map(|s| s.conn.clone()).unwrap_or_default();
        let locked = matches!(conn_now, ConnState::Connected | ConnState::Connecting);
        ui.add_enabled_ui(!locked, |ui| {
            super::native::field_row(ui, p, tr!("Verbinding"), |ui| {
                driver_combo(ui, sh, kind);
            });
        });
        match sh.devices.choices[i] {
            DriverChoice::Alpaca { .. } => alpaca_fields(ui, p, sh, kind, &ctx),
            DriverChoice::Ioptron { .. } => super::native::ioptron_fields(ui, p, sh, &ctx, locked),
            DriverChoice::Ascom { .. } => {
                super::native::ascom_fields(ui, p, sh, kind, &ctx, locked)
            }
            DriverChoice::Canon { .. } => super::native::canon_fields(ui, p, sh, &ctx, locked),
            DriverChoice::Indi { .. } => super::indi_ui::indi_fields(ui, p, sh, kind, &ctx, locked),
            _ => {}
        }
        // naam en driver
        if let Some(info) = state.as_ref().and_then(|s| s.info.as_ref()) {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&info.name).strong().color(p.ink)).truncate());
            let mut drv = info.driver_info.clone();
            if !info.driver_version.is_empty() {
                drv.push_str(&format!(" · {}", info.driver_version));
            }
            if !drv.trim().is_empty() {
                ui.add(egui::Label::new(RichText::new(drv).size(11.5).color(p.muted)).truncate());
            }
            if kind == DeviceKind::Mount
                && sh.devices.iopt.control.is_some()
                && sh.devices.connected(kind)
            {
                super::native::ioptron_connected_info(ui, p, sh);
            }
        }
        if let Some(s) = &state {
            if let ConnState::Error(e) = &s.conn {
                ui.add_space(4.0);
                notice(ui, p, NoticeKind::Error, e, None);
                if let Some(t) = s.next_reconnect {
                    ui.label(
                        RichText::new(tr!(
                            "Nieuwe poging over {a} s (poging {b})",
                            a = secs_until(t),
                            b = s.reconnect_attempts + 1
                        ))
                        .size(11.5)
                        .color(p.muted),
                    );
                }
            }
            if s.activity != Activity::Idle {
                ui.add_space(4.0);
                activity_line(ui, p, &sh.devices.snap, kind, &s.activity);
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let conn = state.as_ref().map(|s| s.conn.clone()).unwrap_or_default();
            let set = sh.devices.choices[i].is_set();
            match conn {
                ConnState::Connected | ConnState::Connecting => {
                    if normal(ui, p, tr!("Verbreken")).clicked() {
                        sh.dev_disconnect(kind);
                    }
                }
                ConnState::Error(_) => {
                    if primary(ui, p, tr!("Opnieuw verbinden")).clicked() {
                        sh.dev_connect(kind);
                    }
                    if normal(ui, p, tr!("Verbreken")).clicked() {
                        sh.dev_disconnect(kind);
                    }
                }
                ConnState::Disconnected if !set => {
                    ui.label(
                        RichText::new(tr!("Geen apparaat van deze soort"))
                            .size(12.0)
                            .color(p.faint),
                    );
                }
                ConnState::Disconnected => {
                    let missing = match &sh.devices.choices[i] {
                        DriverChoice::Ioptron { poort, .. } if poort.trim().is_empty() => {
                            Some(tr!("Kies eerst een poort"))
                        }
                        DriverChoice::Ascom { progid } if progid.is_empty() => {
                            Some(tr!("Kies eerst een driver"))
                        }
                        DriverChoice::Ascom { .. } if !super::native::ascom_available() => {
                            Some(tr!("ASCOM werkt alleen op Windows"))
                        }
                        _ => None,
                    };
                    // één primaire knop per scherm: wachten er meer apparaten, dan is
                    // "Alles verbinden" de hoofdactie en blijft deze knop gewoon
                    let waiting = DeviceKind::ALL
                        .iter()
                        .filter(|k| {
                            sh.devices.choices[idx(**k)].is_set() && !sh.devices.connected(**k)
                        })
                        .count();
                    let look = if waiting > 1 {
                        BtnKind::Normal
                    } else {
                        BtnKind::Primary
                    };
                    let r = btn(ui, p, look, missing.is_none(), tr!("Verbinden"));
                    let r = match missing {
                        Some(why) => r.on_disabled_hover_text(why),
                        None => r,
                    };
                    if r.clicked() {
                        sh.dev_save();
                        sh.dev_connect(kind);
                    }
                }
            }
        });
        if sh.devices.connected(kind) {
            egui::CollapsingHeader::new(RichText::new(tr!("Details")).color(p.muted))
                .id_salt(("dev-details", i))
                .show(ui, |ui| details(ui, p, sh, kind));
        }
    });
}

/// Keuzelijst met de drivers van deze soort; een andere keuze koppelt het oude apparaat los.
fn driver_combo(ui: &mut Ui, sh: &mut Shared, kind: DeviceKind) {
    let i = idx(kind);
    let cur = Driver::of(&sh.devices.choices[i]);
    let mut pick = cur;
    egui::ComboBox::from_id_salt(("driver", i))
        .selected_text(cur.name())
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for d in Driver::for_kind(kind) {
                if *d == Driver::Ascom && !super::native::ascom_available() {
                    ui.add_enabled(
                        false,
                        egui::Button::selectable(false, tr!("ASCOM (alleen Windows)")),
                    )
                    .on_disabled_hover_text(tr!(
                        "ASCOM-drivers bestaan alleen op Windows. Gebruik hier Alpaca, \
                         bijvoorbeeld via ASCOM Remote op de Windows-laptop."
                    ));
                    continue;
                }
                if ui
                    .add(egui::Button::selectable(pick == *d, d.name()))
                    .on_hover_text(d.hint())
                    .clicked()
                {
                    pick = *d;
                }
            }
        })
        .response
        .on_disabled_hover_text(tr!(
            "Verbreek eerst de verbinding om een andere driver te kiezen"
        ));
    if pick != cur {
        sh.devices.choices[i] = match pick {
            Driver::Geen => DriverChoice::Geen,
            Driver::Sim => DriverChoice::Sim,
            Driver::Alpaca => {
                alpaca_choice(&sh.devices.alpaca[i]).unwrap_or(DriverChoice::Alpaca {
                    host: "localhost".into(),
                    poort: 11111,
                    nummer: 0,
                })
            }
            Driver::Ioptron => DriverChoice::Ioptron {
                poort: sh.devices.ioptron.port.trim().to_string(),
                baud: sh.devices.ioptron.baud,
            },
            Driver::Ascom => DriverChoice::Ascom {
                progid: sh.devices.ascom[i].clone(),
            },
            Driver::Canon => DriverChoice::Canon {
                id: sh.devices.canon_id.trim().to_string(),
            },
            Driver::Indi => {
                let (host, poort) = super::indi_ui::parse_address(&sh.devices.indi.address);
                DriverChoice::Indi {
                    host,
                    poort,
                    apparaat: sh.devices.indi.last[i].clone(),
                }
            }
        };
        sh.dev_choice_changed(kind);
    }
}

/// Klein lijnicoon per soort apparaat (montering, camera, focuser, filterwiel).
pub fn kind_icon(ui: &mut Ui, kind: DeviceKind, col: Color32) {
    use egui::{pos2, vec2, Stroke};
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    let st = Stroke::new(1.4, col);
    match kind {
        DeviceKind::Mount => {
            // buis schuin omhoog op een statief
            painter.line_segment(
                [c + vec2(-6.0, 2.0), c + vec2(6.0, -6.0)],
                Stroke::new(3.0, col),
            );
            painter.line_segment([c + vec2(0.0, -1.0), c + vec2(-5.0, 8.0)], st);
            painter.line_segment([c + vec2(0.0, -1.0), c + vec2(5.0, 8.0)], st);
        }
        DeviceKind::Camera => {
            let body = egui::Rect::from_center_size(c + vec2(0.0, 1.0), vec2(15.0, 10.0));
            painter.rect_stroke(body, 2.0, st, egui::StrokeKind::Inside);
            painter.line_segment(
                [
                    pos2(c.x - 3.0, body.top()),
                    pos2(c.x - 1.5, body.top() - 2.5),
                ],
                st,
            );
            painter.line_segment(
                [
                    pos2(c.x - 1.5, body.top() - 2.5),
                    pos2(c.x + 2.5, body.top() - 2.5),
                ],
                st,
            );
            painter.line_segment(
                [
                    pos2(c.x + 2.5, body.top() - 2.5),
                    pos2(c.x + 4.0, body.top()),
                ],
                st,
            );
            painter.circle_stroke(c + vec2(0.0, 1.0), 2.8, st);
        }
        DeviceKind::Focuser => {
            painter.circle_stroke(c, 7.0, st);
            painter.circle_stroke(c, 3.0, st);
            painter.line_segment([c + vec2(0.0, -7.0), c + vec2(0.0, -4.0)], st);
        }
        DeviceKind::FilterWheel => {
            painter.circle_stroke(c, 7.5, st);
            for k in 0..4 {
                let a = std::f32::consts::FRAC_PI_2 * k as f32 + 0.4;
                painter.circle_stroke(c + vec2(a.cos(), a.sin()) * 3.8, 1.8, st);
            }
        }
        DeviceKind::Rotator => {
            // ring met een pijl langs de rand
            painter.circle_stroke(c, 7.0, st);
            painter.line_segment([c + vec2(7.0, 0.0), c + vec2(4.0, -3.0)], st);
            painter.line_segment([c + vec2(7.0, 0.0), c + vec2(9.5, -3.0)], st);
            painter.circle_filled(c, 1.5, col);
        }
        DeviceKind::FlatPanel => {
            // egaal verlicht vlak met stralen
            let r = egui::Rect::from_center_size(c, vec2(11.0, 11.0));
            painter.rect_stroke(r, 2.0, st, egui::StrokeKind::Inside);
            painter.circle_filled(c, 2.2, col);
        }
    }
}

/// De apparaten zonder driver, compact in één kaart: icoon, naam en de keuzelijst. Zodra er een
/// driver gekozen is, krijgt het apparaat zijn eigen kaart.
pub fn unchosen_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let none = DeviceKind::ALL
        .iter()
        .all(|k| !sh.devices.choices[idx(*k)].is_set());
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(
            ui,
            p,
            if none {
                tr!("APPARATEN")
            } else {
                tr!("NOG NIET GEKOZEN")
            },
        );
        ui.add_space(4.0);
        for k in DeviceKind::ALL {
            if sh.devices.choices[idx(k)].is_set() {
                continue;
            }
            ui.horizontal(|ui| {
                ui.set_min_height(30.0);
                kind_icon(ui, k, p.muted);
                ui.add_space(4.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(96.0, 28.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(96.0);
                        ui.label(RichText::new(kind_name(k)).color(p.ink));
                    },
                );
                driver_combo(ui, sh, k);
            });
        }
        ui.add_space(2.0);
        help_text(
            ui,
            p,
            tr!("Kies een driver; het apparaat krijgt dan zijn eigen kaart."),
        );
    });
}

fn alpaca_fields(ui: &mut Ui, p: &Palette, sh: &mut Shared, kind: DeviceKind, ctx: &egui::Context) {
    let i = idx(kind);
    let mut commit = false;
    {
        let a = &mut sh.devices.alpaca[i];
        super::native::field_row(ui, p, tr!("Adres"), |ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut a.host)
                    .desired_width(ui.available_width())
                    .hint_text("localhost"),
            );
            commit |= r.changed();
        });
        super::native::field_row(ui, p, tr!("Poort"), |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut a.port).desired_width(64.0));
            commit |= r.changed();
            ui.label(RichText::new(tr!("nr.")).color(p.muted));
            let r = ui.add(egui::TextEdit::singleline(&mut a.number).desired_width(40.0));
            commit |= r.changed();
        });
    }
    let valid = alpaca_choice(&sh.devices.alpaca[i]);
    if commit {
        if let Some(c) = valid.clone() {
            if sh.devices.choices[i] != c {
                sh.devices.choices[i] = c;
                sh.dev_save();
            }
        }
    }
    if valid.is_none() {
        notice(
            ui,
            p,
            NoticeKind::Warning,
            tr!("Vul een adres en een poort (1–65535) in"),
            None,
        );
    }
    let busy = sh.devices.search[i].busy;
    ui.horizontal(|ui| {
        if btn(ui, p, BtnKind::Normal, !busy, tr!("Zoeken"))
            .on_hover_text(tr!(
                "Zoek Alpaca-servers op je netwerk en op deze computer, plus het adres hierboven"
            ))
            .clicked()
        {
            sh.dev_search(ctx, kind);
        }
        if busy {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(RichText::new(tr!("Zoeken op het netwerk…")).color(p.muted));
        }
    });
    let s = sh.devices.search[i].clone();
    if !s.done {
        return;
    }
    let mut pick: Option<(String, u16, u32)> = None;
    if s.servers.is_empty() {
        notice(
            ui,
            p,
            NoticeKind::Warning,
            tr!(
                "Geen Alpaca-servers gevonden. Staat de server aan (bv. ASCOM Remote of de \
                 Alpaca-simulators) en laat de firewall poort 32227 (UDP) door? Je kunt het \
                 adres ook hierboven invullen."
            ),
            None,
        );
    }
    for srv in &s.servers {
        let title = if srv.name.is_empty() {
            format!("{}:{}", srv.host, srv.port)
        } else {
            format!("{} · {}:{}", srv.name, srv.host, srv.port)
        };
        ui.add(egui::Label::new(RichText::new(title).size(12.0).color(p.ink)).truncate());
        if let Some(e) = &srv.error {
            ui.label(RichText::new(e).size(11.5).color(p.critical));
            continue;
        }
        let mine: Vec<&AlpacaDeviceEntry> = srv.devices.iter().filter(|d| d.kind == kind).collect();
        if mine.is_empty() {
            ui.label(
                RichText::new(tr!(
                    "Geen {a} op deze server",
                    a = kind_name(kind).to_lowercase()
                ))
                .size(11.5)
                .color(p.muted),
            );
        }
        for d in mine {
            let cur = matches!(&sh.devices.choices[i],
                DriverChoice::Alpaca { host, poort, nummer }
                    if *host == srv.host && *poort == srv.port && *nummer == d.number);
            let text = format!("{}  #{}", d.name, d.number);
            if ui
                .selectable_label(cur, RichText::new(text).size(12.0))
                .clicked()
            {
                pick = Some((srv.host.clone(), srv.port, d.number));
            }
        }
    }
    if let Some((host, port, number)) = pick {
        sh.devices.alpaca[i] = AlpacaEdit {
            host: host.clone(),
            port: port.to_string(),
            number: number.to_string(),
        };
        sh.devices.choices[i] = DriverChoice::Alpaca {
            host,
            poort: port,
            nummer: number,
        };
        sh.dev_save();
    }
}

fn rate_name(r: TrackingRate) -> &'static str {
    match r {
        TrackingRate::Sidereal => tr!("siderisch"),
        TrackingRate::Lunar => tr!("maan"),
        TrackingRate::Solar => tr!("zon"),
        TrackingRate::King => tr!("King"),
    }
}

pub fn tracking_rate_name(r: TrackingRate) -> &'static str {
    rate_name(r)
}

fn ranges_text(r: &[(f64, f64)]) -> String {
    if r.is_empty() {
        return tr!("niet").into();
    }
    r.iter()
        .map(|(a, b)| {
            if (a - b).abs() < 1e-12 {
                format!("{a:.3}°/s")
            } else {
                format!("{a:.3}–{b:.3}°/s")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Alles wat het apparaat kan, in gewone woorden.
fn details(ui: &mut Ui, p: &Palette, sh: &Shared, kind: DeviceKind) {
    let snap = &sh.devices.snap;
    if let Some(info) = snap.state(kind).and_then(|s| s.info.as_ref()) {
        if !info.description.is_empty() {
            ui.label(RichText::new(&info.description).size(12.0).color(p.muted));
        }
    }
    egui::Grid::new(("dev-caps", idx(kind)))
        .num_columns(2)
        .spacing([10.0, 4.0])
        .show(ui, |ui| {
            if let Some(i) = snap
                .state(kind)
                .and_then(|s| s.info.as_ref())
                .and_then(|i| i.interface_version)
            {
                kv(ui, p, tr!("Interfaceversie"), i.to_string());
            }
            match kind {
                DeviceKind::Mount => {
                    let Some(c) = snap.mount.as_ref().and_then(|m| m.caps.as_ref()) else {
                        return;
                    };
                    kv(ui, p, tr!("Richten"), yes_no(c.can_slew));
                    kv(ui, p, tr!("Synchroniseren"), yes_no(c.can_sync));
                    kv(ui, p, tr!("Parkeren"), yes_no(c.can_park));
                    kv(ui, p, tr!("Ontparkeren"), yes_no(c.can_unpark));
                    kv(ui, p, tr!("Thuisstand zoeken"), yes_no(c.can_find_home));
                    kv(ui, p, tr!("Volgen aan/uit"), yes_no(c.can_set_tracking));
                    kv(ui, p, tr!("Pulsgeleiden"), yes_no(c.can_pulse_guide));
                    kv(
                        ui,
                        p,
                        tr!("Meldt pierzijde"),
                        yes_no(c.can_report_pier_side),
                    );
                    kv(
                        ui,
                        p,
                        tr!("Handbediening RA"),
                        ranges_text(&c.axis_rates[0]),
                    );
                    kv(
                        ui,
                        p,
                        tr!("Handbediening Dec"),
                        ranges_text(&c.axis_rates[1]),
                    );
                    let rates: Vec<&str> = c.tracking_rates.iter().map(|r| rate_name(*r)).collect();
                    kv(ui, p, tr!("Volgsnelheden"), rates.join(", "));
                    if let Some(st) = snap.mount.as_ref().and_then(|m| m.status.as_ref()) {
                        let eq = match st.equinox {
                            nachtwacht_devices::Equinox::J2000 => "J2000",
                            _ => "JNow",
                        };
                        kv(ui, p, tr!("Coördinatenstelsel"), eq);
                    }
                }
                DeviceKind::Camera => {
                    let Some(c) = snap.camera.as_ref().and_then(|m| m.caps.as_ref()) else {
                        return;
                    };
                    if !c.sensor_name.is_empty() {
                        kv(ui, p, tr!("Sensor"), c.sensor_name.clone());
                    }
                    kv(
                        ui,
                        p,
                        tr!("Beeld"),
                        format!("{} × {} px · {:.2} µm", c.width, c.height, c.pixel_um.0),
                    );
                    let ty = match c.sensor {
                        SensorType::Mono => tr!("mono").to_string(),
                        SensorType::Rggb => tr!("kleur (RGGB-matrix)").to_string(),
                        SensorType::Color => tr!("kleur").to_string(),
                        SensorType::Other => tr!("ander patroon (als mono)").to_string(),
                    };
                    kv(ui, p, tr!("Soort"), ty);
                    kv(ui, p, tr!("Binning tot"), format!("{0}×{0}", c.max_bin));
                    kv(
                        ui,
                        p,
                        tr!("Belichting"),
                        format!("{} – {} s", c.exposure_min_s, c.exposure_max_s),
                    );
                    let g = match &c.gain {
                        GainMode::None => tr!("niet instelbaar").to_string(),
                        GainMode::Range { min, max } => format!("{min} – {max}"),
                        GainMode::List(l) => l.join(", "),
                    };
                    kv(ui, p, tr!("Versterking"), g);
                    if let Some((a, b)) = c.offset_range {
                        kv(ui, p, tr!("Offset"), format!("{a} – {b}"));
                    }
                    kv(ui, p, tr!("Afbreken"), yes_no(c.can_abort));
                    kv(ui, p, tr!("Eerder stoppen en bewaren"), yes_no(c.can_stop));
                    kv(ui, p, tr!("Koeling"), yes_no(c.can_cool));
                    kv(ui, p, tr!("Sluiter"), yes_no(c.has_shutter));
                    kv(ui, p, tr!("Hoogste ADU"), c.max_adu.to_string());
                }
                DeviceKind::Focuser => {
                    let Some(c) = snap.focuser.as_ref().and_then(|m| m.caps.as_ref()) else {
                        return;
                    };
                    kv(ui, p, tr!("Absolute stand"), yes_no(c.absolute));
                    kv(ui, p, tr!("Hoogste stand"), c.max_step.to_string());
                    kv(ui, p, tr!("Grootste stap"), c.max_increment.to_string());
                    if let Some(s) = c.step_size_um {
                        kv(ui, p, tr!("Stapgrootte"), format!("{s} µm"));
                    }
                    kv(
                        ui,
                        p,
                        tr!("Temperatuurcompensatie"),
                        yes_no(c.temp_comp_available),
                    );
                }
                DeviceKind::FilterWheel => {
                    let Some(s) = snap.filter_wheel.as_ref().and_then(|m| m.status.as_ref()) else {
                        return;
                    };
                    kv(ui, p, tr!("Filters"), s.names.len().to_string());
                    kv(ui, p, tr!("Namen"), s.names.join(", "));
                }
                DeviceKind::Rotator => {
                    let Some(s) = snap.rotator.as_ref().and_then(|m| m.status.as_ref()) else {
                        return;
                    };
                    kv(ui, p, tr!("Stand"), format!("{:.1}°", s.position_deg));
                    if let Some(m) = s.mechanical_deg {
                        kv(ui, p, tr!("Mechanische stand"), format!("{m:.1}°"));
                    }
                    kv(ui, p, tr!("Omgekeerd"), yes_no(s.reverse));
                }
                DeviceKind::FlatPanel => {
                    let Some(s) = snap.flat_panel.as_ref().and_then(|m| m.status.as_ref()) else {
                        return;
                    };
                    kv(
                        ui,
                        p,
                        tr!("Lamp"),
                        yes_no(s.light != nachtwacht_devices::LightState::NotPresent),
                    );
                    kv(
                        ui,
                        p,
                        tr!("Klep"),
                        yes_no(s.cover != nachtwacht_devices::CoverState::NotPresent),
                    );
                    kv(
                        ui,
                        p,
                        tr!("Hoogste helderheid"),
                        s.max_brightness.to_string(),
                    );
                }
            }
        });
    if kind == DeviceKind::Mount {
        if let Some(st) = snap.mount.as_ref().and_then(|m| m.status.as_ref()) {
            ui.label(
                RichText::new(tr!(
                    "Laatst gelezen: RA {a}, Dec {b}",
                    a = ra_fmt(st.ra_h),
                    b = fmt_dec(st.dec_deg)
                ))
                .size(11.5)
                .color(p.faint),
            );
        }
    }
}
