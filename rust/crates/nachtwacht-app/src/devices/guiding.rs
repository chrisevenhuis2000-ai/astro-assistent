//! Kaart "Geleiden" (PHD2): verbinden met de PHD2-server, toestand en profiel, de knoppen
//! voor lus, ster kiezen, geleiden, stoppen, pauzeren, ditheren en kalibratie omdraaien, de
//! geleidegrafiek met RMS, het tot rust komen, herstel na een verloren ster, meldingen en de
//! instellingen (`apparatuur.guiding`).
//!
//! Alles wat op PHD2 wacht gebeurt in een werkthread ([`Shared::guide_run`]); het scherm leest
//! alleen de momentopname van de [`Guider`]. Belangrijke gebeurtenissen komen ook in het
//! logboek van het tabblad.

use super::guide_graph::{self, GraphOpts};
use super::*;
use nachtwacht_devices::manager::CancelToken;
use nachtwacht_devices::phd2::launch::{self, LaunchOutcome};
use nachtwacht_devices::phd2::{
    AlertKind, AppState, Guider, GuiderOp, GuiderStatus, GuidingSettings, Link, Phd2Event,
    RecoveryOutcome, RecoveryPhase,
};

/// Bericht van een werkthread.
pub enum GuideMsg {
    /// Een handeling is klaar: wat, en de uitkomst (tekst of fout).
    Done(String, Result<String, String>),
    /// Na verbinden: PHD2 gestart, profiel gekozen, apparatuur verbonden (of wat er misging).
    Setup(Result<String, String>),
}

#[derive(Default)]
pub struct GuidingUi {
    pub settings: GuidingSettings,
    pub guider: Option<Arc<Guider>>,
    /// Momentopname (elk beeld bijgewerkt).
    pub status: GuiderStatus,
    pub op: Option<GuiderOp>,
    pub recovery: Option<RecoveryPhase>,
    pub intent: bool,
    /// Wat de interface nu laat doen (een tekst), met de knop om af te breken.
    busy: Option<String>,
    cancel: CancelToken,
    /// Uitkomst van de laatste handeling: tekst, is fout.
    pub result: Option<(String, bool)>,
    pub setup: Option<(String, bool)>,
    pub setup_busy: bool,
    pub confirm_flip: bool,
    pub show_settings: bool,
    pub graph: GraphOpts,
    log_seq: u64,
    lost_logged: bool,
    last_link: Option<Link>,
}

impl GuidingUi {
    pub fn connected(&self) -> bool {
        self.guider.is_some() && self.status.connected()
    }

    /// Loskoppelen zonder PHD2 iets te laten doen (bij afsluiten of verbreken).
    pub fn close(&mut self) {
        if let Some(g) = self.guider.take() {
            g.close();
            self.cancel.cancel();
            // de verbinding sluiten kost even; niet in het scherm
            std::thread::spawn(move || drop(g));
        }
        self.status = GuiderStatus::default();
        self.op = None;
        self.recovery = None;
        self.intent = false;
        self.busy = None;
        self.setup_busy = false;
        self.log_seq = 0;
        self.last_link = None;
    }

    pub fn load(&mut self, a: &serde_json::Value) {
        self.settings = GuidingSettings::from_json(&a["guiding"]);
        let g = &a["guiding_grafiek"];
        if let Some(v) = g["schaal"].as_f64() {
            self.graph.scale = v;
        }
        if let Some(v) = g["venster"].as_u64() {
            self.graph.window = v as usize;
        }
        self.graph.pixels = g["pixels"].as_bool().unwrap_or(false);
    }

    pub fn store(&self, sec: &mut serde_json::Value) {
        sec["guiding"] = self.settings.to_json();
        sec["guiding_grafiek"] = json!({
            "schaal": self.graph.scale,
            "venster": self.graph.window,
            "pixels": self.graph.pixels,
        });
    }
}

/// Kleur en tekst van de toestand van PHD2.
pub fn state_look(p: &Palette, s: AppState) -> (Color32, &'static str) {
    match s {
        AppState::Stopped => (p.faint, tr!("Gestopt")),
        AppState::Selected => (p.muted, tr!("Ster gekozen")),
        AppState::Calibrating => (p.accent, tr!("Kalibreert")),
        AppState::Guiding => (p.good_text, tr!("Geleidt")),
        AppState::LostLock => (p.critical, tr!("Ster kwijt")),
        AppState::Paused => (p.warning, tr!("Gepauzeerd")),
        AppState::Looping => (p.accent, tr!("Lus")),
        AppState::Unknown => (p.faint, tr!("Onbekend")),
    }
}

fn op_text(o: GuiderOp) -> &'static str {
    match o {
        GuiderOp::Starting => tr!("geleiden starten"),
        GuiderOp::Dithering => tr!("ditheren"),
        GuiderOp::Stopping => tr!("stoppen"),
        GuiderOp::Recovering => tr!("herstellen"),
        GuiderOp::Looping => tr!("lus starten"),
        GuiderOp::FindingStar => tr!("ster kiezen"),
    }
}

fn settle_text(r: &nachtwacht_devices::phd2::SettleResult) -> String {
    tr!(
        "tot rust na {s} s ({n} opnames)",
        s = format!("{:.0}", r.elapsed.as_secs_f64()),
        n = r.total_frames
    )
}

impl Shared {
    fn guide_log(&mut self, level: EventLevel, text: String) {
        self.dev_hub().log(None, level, format!("PHD2 · {text}"));
    }

    /// Verbinden met PHD2 (en zo nodig starten, profiel kiezen, apparatuur verbinden).
    pub fn guide_connect(&mut self, ctx: &egui::Context) {
        if self.devices.guide.guider.is_some() {
            return;
        }
        let s = self.devices.guide.settings.clone();
        let g = Guider::connect(s.clone());
        g.start_monitor(Duration::from_millis(250));
        let client = g.client().clone();
        let u = &mut self.devices.guide;
        u.guider = Some(g);
        u.result = None;
        u.setup = None;
        u.setup_busy = true;
        u.cancel = CancelToken::new();
        let opts = client.options().clone();
        self.guide_log(
            EventLevel::Info,
            tr!("verbinden met {h}:{p}", h = opts.host, p = opts.port),
        );
        self.dev_spawn(ctx, move || {
            let mut notes: Vec<String> = Vec::new();
            let mut started = false;
            if s.auto_start {
                match launch::ensure_running(&opts.host, opts.port, &s.phd2_path) {
                    Ok(LaunchOutcome::Started(p)) => {
                        started = true;
                        notes.push(tr!("PHD2 gestart ({p})", p = p.display()));
                    }
                    Ok(LaunchOutcome::AlreadyRunning) => {}
                    Err(e) => return DevMsg::Guide(GuideMsg::Setup(Err(e.to_string()))),
                }
            }
            let wait = Duration::from_secs(if started { 60 } else { 6 });
            let ok = client.wait_status(wait, &CancelToken::new(), |st| {
                st.connected() && st.state_known && st.equipment_connected.is_some()
            });
            if ok.is_err() {
                return DevMsg::Guide(GuideMsg::Setup(Err(tr!(
                    "PHD2 is (nog) niet bereikbaar op {h}:{p}; Nightgazer blijft het proberen.",
                    h = opts.host,
                    p = opts.port
                ))));
            }
            let r = (|| -> nachtwacht_devices::Result<()> {
                let want = s.profile.trim();
                if !want.is_empty() {
                    let list = client.get_profiles()?;
                    let cur = client.get_profile()?;
                    match list.iter().find(|p| p.name == want) {
                        Some(p) if p.id != cur.id => {
                            if client.get_connected()? {
                                client.set_connected(false)?;
                            }
                            client.set_profile(p.id)?;
                            notes.push(tr!("profiel {p} gekozen", p = p.name));
                        }
                        Some(_) => {}
                        None => notes.push(tr!("profiel {p} bestaat niet in PHD2", p = want)),
                    }
                }
                if s.connect_equipment && !client.get_connected()? {
                    client.set_connected(true)?;
                    notes.push(tr!("apparatuur in PHD2 verbonden").to_string());
                }
                Ok(())
            })();
            DevMsg::Guide(GuideMsg::Setup(match r {
                Ok(()) => Ok(notes.join(" · ")),
                Err(e) => Err(e.to_string()),
            }))
        });
    }

    pub fn guide_disconnect(&mut self) {
        if self.devices.guide.guider.is_some() {
            self.guide_log(EventLevel::Info, tr!("verbinding gesloten").to_string());
        }
        self.devices.guide.close();
    }

    /// Een handeling in een werkthread; de uitkomst komt als [`GuideMsg::Done`].
    pub fn guide_run(
        &mut self,
        ctx: &egui::Context,
        what: &str,
        f: impl FnOnce(&Guider, &CancelToken) -> nachtwacht_devices::Result<String> + Send + 'static,
    ) {
        let Some(g) = self.devices.guide.guider.clone() else {
            return;
        };
        let u = &mut self.devices.guide;
        u.cancel = CancelToken::new();
        let cancel = u.cancel.clone();
        u.busy = Some(what.to_string());
        u.result = None;
        let what = what.to_string();
        self.dev_spawn(ctx, move || {
            let r = f(&g, &cancel).map_err(|e| e.to_string());
            DevMsg::Guide(GuideMsg::Done(what, r))
        });
    }

    /// Geleiden starten; PHD2 kiest zo nodig een ster en kalibreert.
    pub fn guide_begin(&mut self, ctx: &egui::Context) {
        self.guide_run(ctx, tr!("Geleiden"), |g, c| {
            g.start_with_settings(c).map(|r| settle_text(&r))
        });
    }

    /// Noodstop: geleiden eerst (een montering die stopt of richt mag niet geleid worden),
    /// zonder op PHD2 te wachten; het herstel gaat uit.
    pub fn guide_stop_all(&mut self) {
        let Some(g) = self.devices.guide.guider.clone() else {
            return;
        };
        self.devices.guide.cancel.cancel();
        if self.devices.guide.connected() {
            self.guide_log(
                EventLevel::Warn,
                tr!("noodstop: geleiden stoppen").to_string(),
            );
        }
        // zet ook het herstel uit, ook zonder verbinding
        std::thread::spawn(move || {
            let _ = g.stop_now();
        });
    }

    pub fn guide_msg(&mut self, m: GuideMsg) {
        match m {
            GuideMsg::Done(what, r) => {
                let u = &mut self.devices.guide;
                u.busy = None;
                let (text, err) = match r {
                    Ok(t) if t.is_empty() => (tr!("{w}: klaar", w = what), false),
                    Ok(t) => (format!("{what}: {t}"), false),
                    Err(e) => (format!("{what}: {e}"), true),
                };
                u.result = Some((text.clone(), err));
                if err {
                    self.guide_log(EventLevel::Error, text);
                }
            }
            GuideMsg::Setup(r) => {
                let u = &mut self.devices.guide;
                u.setup_busy = false;
                match r {
                    Ok(t) if t.is_empty() => u.setup = None,
                    Ok(t) => {
                        u.setup = Some((t.clone(), false));
                        self.guide_log(EventLevel::Info, t);
                    }
                    Err(e) => {
                        u.setup = Some((e.clone(), true));
                        self.guide_log(EventLevel::Warn, e);
                    }
                }
            }
        }
    }

    /// Instellingen gewijzigd: bewaren en meteen gebruiken.
    fn guide_settings_changed(&mut self) {
        if let Some(g) = &self.devices.guide.guider {
            g.set_settings(self.devices.guide.settings.clone());
        }
        self.dev_save();
    }

    /// Elk beeld: momentopname, logboek en verversen.
    pub fn guide_tick(&mut self, ctx: &egui::Context, on_page: bool) {
        let Some(g) = self.devices.guide.guider.clone() else {
            return;
        };
        let st = g.client().status();
        // verbinding in het logboek
        let link = st.link.clone();
        if self.devices.guide.last_link.as_ref() != Some(&link) {
            let prev = self.devices.guide.last_link.replace(link.clone());
            match &link {
                Link::Connected => {}
                Link::Lost { error, .. } if prev == Some(Link::Connected) || prev.is_none() => {
                    self.guide_log(EventLevel::Warn, error.clone())
                }
                _ => {}
            }
        }
        let new = g.client().events_since(self.devices.guide.log_seq);
        if let Some((n, _)) = new.last() {
            self.devices.guide.log_seq = *n;
        }
        for (_, m) in new {
            self.guide_log_event(&m.event, &st);
        }
        let u = &mut self.devices.guide;
        u.status = st;
        u.op = g.op();
        u.recovery = g.recovery();
        u.intent = g.intent();
        let every = match (on_page, u.status.connected()) {
            (true, true) => 200,
            (true, false) => 500,
            (false, _) => 1000,
        };
        ctx.request_repaint_after(Duration::from_millis(every));
    }

    fn guide_log_event(&mut self, ev: &Phd2Event, st: &GuiderStatus) {
        let (level, text) = match ev {
            Phd2Event::Version { phd_version, .. } => (
                EventLevel::Info,
                tr!("verbonden, PHD2 {v}", v = phd_version),
            ),
            Phd2Event::StartCalibration { .. } => {
                (EventLevel::Info, tr!("kalibreren begonnen").to_string())
            }
            Phd2Event::CalibrationComplete { .. } => {
                (EventLevel::Info, tr!("kalibratie klaar").to_string())
            }
            Phd2Event::CalibrationFailed { reason } => (
                EventLevel::Error,
                tr!("kalibratie mislukt: {e}", e = reason),
            ),
            Phd2Event::CalibrationDataFlipped { .. } => {
                (EventLevel::Info, tr!("kalibratie omgedraaid").to_string())
            }
            Phd2Event::StartGuiding => {
                self.devices.guide.lost_logged = false;
                (EventLevel::Info, tr!("geleiden begonnen").to_string())
            }
            Phd2Event::GuidingStopped => (EventLevel::Info, tr!("geleiden gestopt").to_string()),
            Phd2Event::GuidingDithered { dx, dy } => (
                EventLevel::Info,
                tr!(
                    "dither {dx}, {dy} px",
                    dx = format!("{dx:+.1}"),
                    dy = format!("{dy:+.1}")
                ),
            ),
            Phd2Event::SettleDone(d) if d.status == 0 => (
                EventLevel::Info,
                tr!("tot rust na {n} opnames", n = d.total_frames),
            ),
            Phd2Event::SettleDone(d) => (
                EventLevel::Warn,
                tr!(
                    "niet tot rust: {e}",
                    e = d.error.clone().unwrap_or_default()
                ),
            ),
            Phd2Event::StarLost(l) => {
                if self.devices.guide.lost_logged {
                    return;
                }
                self.devices.guide.lost_logged = true;
                (
                    EventLevel::Warn,
                    tr!("geleidester kwijt: {e}", e = l.status),
                )
            }
            Phd2Event::GuideStep(_) if self.devices.guide.lost_logged => {
                self.devices.guide.lost_logged = false;
                (EventLevel::Info, tr!("geleidester terug").to_string())
            }
            Phd2Event::Paused => (EventLevel::Info, tr!("gepauzeerd").to_string()),
            Phd2Event::Resumed => (EventLevel::Info, tr!("hervat").to_string()),
            Phd2Event::LockPositionLost => {
                (EventLevel::Warn, tr!("lock-positie kwijt").to_string())
            }
            Phd2Event::Alert { msg, kind } => (
                match kind {
                    AlertKind::Error => EventLevel::Error,
                    AlertKind::Warning => EventLevel::Warn,
                    _ => EventLevel::Info,
                },
                tr!("melding: {m}", m = msg),
            ),
            _ => return,
        };
        let _ = st;
        self.guide_log(level, text);
    }

    /// `NACHTWACHT_PHD2_DEMO`: de kaart met de nagebootste PHD2 (zie ontwikkelen.md).
    /// `uit`: niet verbonden; `instellingen`: niet verbonden met de instellingen open;
    /// `dither`: geleiden met steeds een dither; `kwijt`: de ster raakt weg (herstel);
    /// `omdraaien`: de vraag voor kalibratie omdraaien; anders: geleiden met een volle grafiek.
    pub fn dev_phd2_demo(&mut self, ctx: &egui::Context, how: &str) {
        self.dev_load();
        self.devices.demo = true;
        let fake = nachtwacht_devices::phd2::fake::demo();
        let u = &mut self.devices.guide;
        u.settings.host = nachtwacht_devices::phd2::DEMO_HOST.into();
        u.settings.port = fake.port();
        u.settings.auto_start = false;
        if how == "uit" || how == "instellingen" {
            u.show_settings = how == "instellingen";
            return;
        }
        fake.with(|s| {
            s.exposure_ms = 2000;
            s.time_scale = 1.0;
            s.calibrated = true;
            // de grafiek vol: zoveel stappen meteen, met tijden die op nu uitkomen
            s.epoch0 =
                nachtwacht_core::clock::now().timestamp_millis() as f64 / 1000.0 - 2.0 * 90.0;
        });
        if how == "dither" {
            // lang tot rust komen, zodat de voortgang lang in beeld is
            u.settings.settle_time_s = 40.0;
            u.settings.settle_timeout_s = 120.0;
        }
        self.guide_connect(ctx);
        if how == "omdraaien" {
            self.devices.guide.confirm_flip = true;
        }
        let g = self.devices.guide.guider.clone().expect("guider");
        let how = how.to_string();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let c = CancelToken::new();
            let client = g.client().clone();
            if client
                .wait_status(Duration::from_secs(10), &c, |s| {
                    s.connected() && s.state_known
                })
                .is_err()
            {
                return;
            }
            // snel tot rust, dan de grafiek vullen en in echte tijd verder
            fake.with(|s| s.time_scale = 25.0);
            let _ = g.start_with_settings(&c);
            fake.with(|s| s.time_scale = 0.0);
            fake.run_frames(88);
            fake.with(|s| s.time_scale = 1.0);
            ctx2.request_repaint();
            match how.as_str() {
                "dither" => {
                    // telkens kort na het tot rust komen weer een dither
                    std::thread::sleep(Duration::from_secs(2));
                    loop {
                        let _ = g.dither_with_settings(&c);
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
                "kwijt" => {
                    std::thread::sleep(Duration::from_secs(6));
                    fake.lose_star(60);
                    fake.alert(
                        "Star lost - mass changed (cloud?)",
                        nachtwacht_devices::phd2::AlertKind::Warning,
                    );
                }
                _ => {}
            }
        });
    }
}

// ───────────────────────────── kaart ─────────────────────────────

pub fn card_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        header(ui, p, sh, &ctx);
        let u = &sh.devices.guide;
        if u.guider.is_none() {
            not_connected(ui, p, sh, &ctx);
        } else if !u.status.connected() {
            connecting(ui, p, sh);
        } else {
            connected(ui, p, sh, &ctx);
        }
        if sh.devices.guide.show_settings {
            ui.add_space(6.0);
            ui.separator();
            settings_block(ui, p, sh);
        }
    });
    flip_dialog(ui, p, sh, &ctx);
}

fn header(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    ui.horizontal(|ui| {
        section(ui, p, tr!("Geleiden · PHD2"));
        let u = &sh.devices.guide;
        if u.guider.is_some() {
            match &u.status.link {
                Link::Connected => {
                    let (col, t) = state_look(p, u.status.state);
                    chip(ui, p, t, col);
                    if u.status.settling.is_some() {
                        chip(ui, p, tr!("Komt tot rust"), p.accent);
                    }
                    if matches!(
                        u.recovery,
                        Some(RecoveryPhase::Waiting { .. } | RecoveryPhase::Restarting { .. })
                    ) {
                        chip(ui, p, tr!("Herstel"), p.warning);
                    }
                }
                Link::Connecting | Link::Idle => {
                    chip(ui, p, tr!("Verbinden…"), p.accent);
                }
                Link::Lost { .. } => {
                    chip(ui, p, tr!("Geen verbinding"), p.critical);
                }
            }
            if let Some(v) = &u.status.phd2_version {
                ui.label(
                    RichText::new(format!("PHD2 {v}"))
                        .size(12.0)
                        .strong()
                        .color(p.ink),
                );
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let open = sh.devices.guide.show_settings;
            if ui
                .selectable_label(open, tr!("Instellingen"))
                .on_hover_text(tr!("Verbinding, tot rust komen, ditheren en herstel"))
                .clicked()
            {
                sh.devices.guide.show_settings = !open;
            }
            // de hoofdactie van het scherm is eerst "Probeer met de simulator"; zodra er een
            // apparaat verbonden is, is verbinden met PHD2 de hoofdactie van deze kaart
            let devices_on = DeviceKind::ALL.iter().any(|k| sh.devices.connected(*k));
            let kind = if devices_on {
                BtnKind::Primary
            } else {
                BtnKind::Normal
            };
            if sh.devices.guide.guider.is_some() {
                if normal(ui, p, tr!("Verbreken")).clicked() {
                    sh.guide_disconnect();
                }
            } else if btn(ui, p, kind, true, tr!("Verbinden"))
                .on_hover_text(tr!("Verbinden met de PHD2-server"))
                .clicked()
            {
                sh.guide_connect(ctx);
            }
        });
    });
}

fn not_connected(ui: &mut Ui, p: &Palette, sh: &mut Shared, _ctx: &egui::Context) {
    let s = &sh.devices.guide.settings;
    ui.add_space(2.0);
    help_text(
        ui,
        p,
        tr!(
            "PHD2 blijft het geleiden doen; Nightgazer bestuurt het via de server van PHD2: \
             geleiden starten en stoppen, ditheren tussen opnames, pauzeren bij een \
             meridiaanwissel en herstellen als de ster wegraakt."
        ),
    );
    ui.add_space(6.0);
    let items = [
        Pair::new(tr!("Adres"), format!("{}:{}", s.host, s.port)),
        Pair::new(tr!("Instantie"), s.instance().to_string()),
        Pair::new(
            tr!("PHD2 zelf starten"),
            if s.auto_start { tr!("ja") } else { tr!("nee") },
        ),
        Pair::new(
            tr!("Profiel"),
            if s.profile.is_empty() {
                tr!("zoals in PHD2").to_string()
            } else {
                s.profile.clone()
            },
        ),
    ];
    pairs_grid(ui, p, "phd2-adres", &items);
    ui.add_space(2.0);
    more_help(
        ui,
        p,
        "phd2-server",
        tr!(
            "In PHD2 moet Tools › Enable Server aan staan (standaard aan). De eerste PHD2 \
             luistert op poort 4400, een tweede (phd2 -i 2) op 4401."
        ),
    );
    result_lines(ui, p, sh);
}

fn connecting(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let u = &sh.devices.guide;
    let o = (&u.settings.host, u.settings.port);
    ui.add_space(2.0);
    match &u.status.link {
        Link::Lost { error, retry_in_s } => {
            notice(ui, p, NoticeKind::Error, error, None);
            ui.label(
                RichText::new(tr!(
                    "Nightgazer probeert het steeds opnieuw (volgende poging binnen {s} s).",
                    s = format!("{retry_in_s:.0}")
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        _ => {
            ui.horizontal(|ui| {
                crate::fx::orbit_spinner(ui, p, 18.0);
                ui.label(
                    RichText::new(tr!("Verbinden met {h}:{p}…", h = o.0, p = o.1)).color(p.muted),
                );
            });
        }
    }
    result_lines(ui, p, sh);
}

fn result_lines(ui: &mut Ui, p: &Palette, sh: &Shared) {
    let u = &sh.devices.guide;
    if u.setup_busy {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(
                RichText::new(tr!("PHD2 klaarzetten…"))
                    .size(11.5)
                    .color(p.accent),
            );
        });
    }
    for (t, err) in [&u.setup, &u.result].into_iter().flatten() {
        if *err {
            ui.add_space(4.0);
            notice(ui, p, NoticeKind::Error, t, None);
        } else {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("✓ {t}"))
                        .size(12.0)
                        .color(p.good_text),
                )
                .wrap(),
            );
        }
    }
}

fn connected(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    // ── stand van PHD2 ──
    ui.add_space(4.0);
    let st = sh.devices.guide.status.clone();
    let eq = st.equipment_connected == Some(true);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Profiel")).color(p.muted));
        let cur = st.profile.clone();
        let busy = sh.devices.guide.busy.is_some();
        let mut pick = None;
        ui.add_enabled_ui(!busy, |ui| {
            egui::ComboBox::from_id_salt("phd2-profiel")
                .selected_text(
                    cur.as_ref()
                        .map(|c| c.name.clone())
                        .unwrap_or_else(|| "?".into()),
                )
                .width(170.0)
                .show_ui(ui, |ui| {
                    for pr in &st.profiles {
                        let sel = cur.as_ref().is_some_and(|c| c.id == pr.id);
                        if ui.selectable_label(sel, &pr.name).clicked() && !sel {
                            pick = Some(pr.clone());
                        }
                    }
                })
                .response
                .on_hover_text(tr!(
                    "Profiel van PHD2 (camera, montering, brandpuntsafstand). Wisselen verbreekt \
                     even de apparatuur in PHD2."
                ));
        });
        if let Some(pr) = pick {
            let was = eq;
            sh.guide_run(ctx, tr!("Profiel wisselen"), move |g, _| {
                let c = g.client();
                if c.get_connected()? {
                    c.set_connected(false)?;
                }
                c.set_profile(pr.id)?;
                if was {
                    c.set_connected(true)?;
                }
                Ok(tr!("{p} gekozen", p = pr.name))
            });
        }
        ui.add_space(12.0);
        ui.label(RichText::new(tr!("Apparatuur in PHD2")).color(p.muted));
        let (txt, col) = match st.equipment_connected {
            Some(true) => (tr!("verbonden"), p.good_text),
            Some(false) => (tr!("niet verbonden"), p.warning),
            None => ("?", p.faint),
        };
        ui.label(RichText::new(txt).strong().color(col));
        let b = if eq {
            tr!("Verbreken")
        } else {
            tr!("Verbinden")
        };
        if ui
            .add_enabled(
                sh.devices.guide.busy.is_none() && !st.state.is_capturing(),
                egui::Button::new(b)
                    .small()
                    .min_size(egui::vec2(24.0, 24.0)),
            )
            .on_hover_text(tr!("Camera en montering in PHD2 verbinden of verbreken"))
            .on_disabled_hover_text(tr!("Niet tijdens lus of geleiden"))
            .clicked()
        {
            let on = !eq;
            sh.guide_run(
                ctx,
                if on {
                    tr!("Apparatuur verbinden")
                } else {
                    tr!("Apparatuur verbreken")
                },
                move |g, _| g.client().set_connected(on).map(|_| String::new()),
            );
        }
    });
    ui.add_space(4.0);
    let na = || tr!("onbekend").to_string();
    let mut scale = Pair::new(
        tr!("Pixelschaal"),
        st.pixel_scale
            .map(|s| format!("{s:.2}″/px"))
            .unwrap_or_else(na),
    );
    if st.pixel_scale.is_none() {
        scale.color = Some(p.warning);
        scale.hover = Some(
            tr!("Vul in PHD2 de brandpuntsafstand en de pixelgrootte in; anders zijn alle waarden in pixels.")
                .to_string(),
        );
    }
    let mut cal = Pair::new(
        tr!("Kalibratie"),
        match st.calibrated {
            Some(true) => tr!("aanwezig"),
            Some(false) => tr!("nog niet"),
            None => "?",
        },
    );
    if st.calibrated == Some(false) {
        cal.hover = Some(tr!("Bij Geleiden kalibreert PHD2 eerst (een paar minuten).").into());
    }
    let star = match (st.star_snr, st.star_hfd) {
        (Some(snr), Some(hfd)) => tr!(
            "SNR {snr} · HFD {hfd} px · massa {m}",
            snr = format!("{snr:.1}"),
            hfd = format!("{hfd:.2}"),
            m = st.star_mass.map(|m| format!("{m:.0}")).unwrap_or_default()
        ),
        _ => "–".into(),
    };
    let mut starp = Pair::new(tr!("Ster"), star);
    if st.star_snr.is_some_and(|s| s < 8.0) {
        starp.color = Some(p.warning);
    }
    let items = [
        scale,
        Pair::new(
            tr!("Belichting"),
            st.exposure_ms
                .map(|ms| format!("{:.1} s", ms as f64 / 1000.0))
                .unwrap_or_else(na),
        ),
        cal,
        Pair::new(
            tr!("Lock-positie"),
            st.lock_position
                .map(|(x, y)| format!("{x:.1}, {y:.1}"))
                .unwrap_or_else(|| "–".into()),
        ),
        starp,
        Pair::new(
            tr!("Instantie"),
            format!(
                "{} · {}:{}",
                st.instance.unwrap_or(1),
                sh.devices.guide.settings.host,
                sh.devices.guide.settings.port
            ),
        ),
    ];
    pairs_grid(ui, p, "phd2-stand", &items);
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
    actions(ui, p, sh, ctx, &st);
    progress(ui, p, sh, &st);
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(2.0);
    graph(ui, p, sh, &st);
}

fn actions(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context, st: &GuiderStatus) {
    let u = &sh.devices.guide;
    let eq = st.equipment_connected == Some(true);
    let s = st.state;
    let busy = u.busy.is_some() || u.op.is_some();
    let guiding = s.is_guiding();
    let settling = st.settling.is_some();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let can = !busy && eq;
        if btn(ui, p, BtnKind::Normal, can && !s.is_capturing(), tr!("Lus"))
            .on_hover_text(tr!(
                "Opnames van de geleidecamera in een lus, zonder te geleiden"
            ))
            .clicked()
        {
            sh.guide_run(ctx, tr!("Lus"), |g, _| {
                g.loop_exposures().map(|_| String::new())
            });
        }
        if ui
            .add_enabled(
                can && !guiding && s != AppState::Calibrating,
                egui::Button::new(tr!("Ster kiezen")),
            )
            .on_hover_text(tr!(
                "PHD2 kiest zelf een geschikte geleidester (start zo nodig de lus)"
            ))
            .clicked()
        {
            sh.guide_run(ctx, tr!("Ster kiezen"), |g, c| {
                g.find_star(c).map(|(x, y)| {
                    tr!(
                        "ster op {x}, {y}",
                        x = format!("{x:.0}"),
                        y = format!("{y:.0}")
                    )
                })
            });
        }
        if btn(
            ui,
            p,
            BtnKind::Primary,
            can && !guiding && s != AppState::Calibrating && s != AppState::Paused,
            tr!("Geleiden"),
        )
        .on_hover_text(tr!(
            "Geleiden starten: PHD2 kiest zo nodig een ster en kalibreert eerst; klaar als \
                 het geleiden tot rust is"
        ))
        .clicked()
        {
            sh.guide_begin(ctx);
        }
        let stop_on = s.is_capturing() || s == AppState::Paused || busy;
        if btn(ui, p, BtnKind::Danger, stop_on, tr!("Stop"))
            .on_hover_text(tr!(
                "Geleiden en opnames van PHD2 stoppen (ook een herstel)"
            ))
            .clicked()
        {
            sh.devices.guide.cancel.cancel();
            sh.guide_run(ctx, tr!("Stoppen"), |g, c| {
                g.stop_and_wait(Duration::from_secs(15), c)
                    .map(|_| String::new())
            });
        }
        if s == AppState::Paused {
            if btn(ui, p, BtnKind::Normal, !busy, tr!("Hervatten")).clicked() {
                sh.guide_run(ctx, tr!("Hervatten"), |g, _| {
                    g.resume().map(|_| String::new())
                });
            }
        } else if btn(ui, p, BtnKind::Normal, !busy && guiding, tr!("Pauzeren"))
            .on_hover_text(tr!(
                "Geen correcties meer, de opnames lopen door (bijvoorbeeld tijdens richten of \
                 een meridiaanwissel)"
            ))
            .clicked()
        {
            sh.guide_run(ctx, tr!("Pauzeren"), |g, _| {
                g.pause(false).map(|_| String::new())
            });
        }
        let dpx = sh.devices.guide.settings.dither_px;
        if ui
            .add_enabled(
                !busy && s == AppState::Guiding && !settling,
                egui::Button::new(tr!("Nu ditheren")),
            )
            .on_hover_text(tr!(
                "Lock-positie willekeurig tot {a} px verschuiven en wachten tot het geleiden \
                 weer tot rust is",
                a = format!("{dpx:.1}")
            ))
            .clicked()
        {
            sh.guide_run(ctx, tr!("Ditheren"), |g, c| {
                g.dither_with_settings(c).map(|r| settle_text(&r))
            });
        }
        if ui
            .add_enabled(
                !busy && st.calibrated == Some(true) && !guiding && s != AppState::Calibrating,
                egui::Button::new(tr!("Kalibratie omdraaien…")),
            )
            .on_hover_text(tr!(
                "Na een meridiaanwissel, als PHD2 dat niet zelf doet: de kalibratie van de andere \
                 kant van de pier gebruiken zonder opnieuw te kalibreren"
            ))
            .on_disabled_hover_text(tr!(
                "Alleen met een kalibratie en niet tijdens het geleiden"
            ))
            .clicked()
        {
            sh.devices.guide.confirm_flip = true;
        }
    });
    // wat loopt er
    let u = &sh.devices.guide;
    let running = u
        .busy
        .clone()
        .or_else(|| u.op.map(|o| op_text(o).to_string()));
    if let Some(w) = running {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(
                RichText::new(tr!("Bezig: {w}", w = w))
                    .size(12.0)
                    .color(p.accent),
            );
            if sh.devices.guide.busy.is_some()
                && crate::widgets::compact(ui, tr!("Afbreken"))
                    .on_hover_text(tr!("Niet langer wachten; bij Geleiden stopt PHD2"))
                    .clicked()
            {
                sh.devices.guide.cancel.cancel();
            }
        });
    }
    result_lines(ui, p, sh);
}

fn progress(ui: &mut Ui, p: &Palette, sh: &Shared, st: &GuiderStatus) {
    let u = &sh.devices.guide;
    // kalibreren
    if st.state == AppState::Calibrating {
        let t = match &st.calibration_step {
            Some(c) => tr!(
                "Kalibreren: {dir}, stap {n}, {d} px verplaatst",
                dir = c.dir,
                n = c.step,
                d = format!("{:.1}", c.dist)
            ),
            None => tr!("Kalibreren begint…").to_string(),
        };
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(RichText::new(t).size(12.0).color(p.accent));
        });
    }
    if let Some(e) = &st.last_calibration_error {
        if st.state != AppState::Guiding {
            notice(
                ui,
                p,
                NoticeKind::Error,
                &tr!("Kalibratie mislukt: {e}", e = e),
                None,
            );
        }
    }
    // tot rust komen
    if let Some(sp) = &st.settling {
        let tol = u.settings.settle_px;
        let frac = if sp.settle_time > 0.0 {
            (sp.time_in_range / sp.settle_time).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        ui.add_space(4.0);
        ui.scope(|ui| {
            ui.set_max_width(360.0);
            crate::fx::progress_bar(ui, p, Some(frac), tr!("Tot rust komen"));
        });
        {
            let mut t = tr!(
                "afstand {d} px (grens {tol}) · {a} van {b} s binnen de grens",
                d = format!("{:.2}", sp.distance),
                tol = format!("{tol:.1}"),
                a = format!("{:.0}", sp.time_in_range),
                b = format!("{:.0}", sp.settle_time)
            );
            if !sp.star_locked {
                t.push_str(&format!(" · {}", tr!("ster niet gevonden")));
            }
            ui.add(
                egui::Label::new(
                    RichText::new(t)
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(if sp.star_locked { p.muted } else { p.warning }),
                )
                .wrap(),
            );
        }
    } else if let Some(ls) = &st.last_settle {
        let ago = (st.last_event_t - ls.t).max(0.0);
        let (t, col) = if ls.ok {
            (
                tr!(
                    "Laatst tot rust gekomen na {n} opnames ({s} s geleden)",
                    n = ls.total_frames,
                    s = format!("{ago:.0}")
                ),
                p.muted,
            )
        } else {
            (
                tr!(
                    "Niet tot rust gekomen: {e}",
                    e = ls.error.clone().unwrap_or_default()
                ),
                p.warning,
            )
        };
        ui.label(RichText::new(t).size(12.0).color(col));
    }
    // herstel
    match &u.recovery {
        Some(RecoveryPhase::Waiting { until, .. }) => {
            let left = until.saturating_duration_since(std::time::Instant::now());
            notice(
                ui,
                p,
                NoticeKind::Warning,
                &tr!(
                    "Geleidester kwijt · wachten tot PHD2 hem terugvindt (nog {s} s), daarna {then}",
                    s = format!("{:.0}", left.as_secs_f64()),
                    then = if u.settings.recovery.restart {
                        tr!("opnieuw starten")
                    } else {
                        tr!("opgeven")
                    }
                ),
                None,
            );
        }
        Some(RecoveryPhase::Restarting { attempt, max }) => {
            notice(
                ui,
                p,
                NoticeKind::Warning,
                &tr!(
                    "Geleidester kwijt · opnieuw starten (lus, ster kiezen, geleiden), poging {a} van {m}",
                    a = attempt,
                    m = max
                ),
                None,
            );
        }
        Some(RecoveryPhase::Done(o)) => {
            let t = match o {
                RecoveryOutcome::Recovered => {
                    tr!("Herstel: PHD2 vond de ster zelf terug").to_string()
                }
                RecoveryOutcome::Restarted { attempts } => {
                    tr!("Herstel: opnieuw gestart na {n} poging(en)", n = attempts)
                }
            };
            ui.label(RichText::new(t).size(12.0).color(p.good_text));
        }
        Some(RecoveryPhase::Failed(e)) => {
            notice(
                ui,
                p,
                NoticeKind::Error,
                &tr!("Herstel opgegeven: {e}", e = e),
                None,
            );
        }
        None => {}
    }
    if st.state == AppState::LostLock && u.recovery.is_none() {
        let why = if !u.intent {
            tr!("niet door Nightgazer gestart, dus geen herstel")
        } else if !u.settings.recovery.enabled {
            tr!("herstel staat uit")
        } else {
            tr!("herstel start zo")
        };
        notice(
            ui,
            p,
            NoticeKind::Error,
            &tr!("Geleidester kwijt ({w})", w = why),
            None,
        );
    }
    // melding
    if let Some(a) = &st.last_alert {
        let kind = match a.kind {
            AlertKind::Error => NoticeKind::Error,
            AlertKind::Warning => NoticeKind::Warning,
            _ => NoticeKind::Info,
        };
        let when = chrono::DateTime::from_timestamp_millis((a.t * 1000.0) as i64)
            .map(hms)
            .unwrap_or_default();
        ui.add_space(4.0);
        notice(
            ui,
            p,
            kind,
            &tr!("Melding van PHD2 ({t}): {m}", t = when, m = a.msg),
            None,
        );
    }
}

/// Een kerncijfer onder de grafiek.
fn stat(ui: &mut Ui, p: &Palette, label: &str, value: String, sub: String, col: Color32) {
    egui::Frame::new()
        .fill(p.surface2)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(label)
                        .size(10.5)
                        .family(egui::FontFamily::Monospace)
                        .color(p.muted),
                );
                ui.label(
                    RichText::new(value)
                        .size(17.0)
                        .family(egui::FontFamily::Monospace)
                        .color(col),
                );
                ui.label(RichText::new(sub).size(10.5).color(p.faint));
            });
        });
}

fn graph(ui: &mut Ui, p: &Palette, sh: &mut Shared, st: &GuiderStatus) {
    let o = &mut sh.devices.guide.graph;
    let arcsec = st.pixel_scale.is_some() && !o.pixels;
    let (factor, unit) = if arcsec {
        (st.pixel_scale.unwrap_or(1.0), "″")
    } else {
        (1.0, " px")
    };
    let mut changed = false;
    ui.horizontal(|ui| {
        section(ui, p, tr!("Geleidegrafiek"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            egui::ComboBox::from_id_salt("phd2-venster")
                .selected_text(tr!("{n} stappen", n = o.window))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for w in guide_graph::WINDOWS {
                        changed |= ui
                            .selectable_value(&mut o.window, w, tr!("{n} stappen", n = w))
                            .changed();
                    }
                });
            egui::ComboBox::from_id_salt("phd2-schaal")
                .selected_text(format!("±{}{unit}", o.scale))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for s in guide_graph::SCALES {
                        changed |= ui
                            .selectable_value(&mut o.scale, s, format!("±{s}{unit}"))
                            .changed();
                    }
                });
            let r = ui
                .add_enabled(
                    st.pixel_scale.is_some(),
                    egui::Checkbox::new(&mut o.pixels, tr!("in pixels")),
                )
                .on_disabled_hover_text(tr!("PHD2 kent de pixelschaal niet: alles is in pixels"));
            changed |= r.changed();
        });
    });
    let opts = *o;
    let steps: Vec<_> = st.steps.iter().copied().collect();
    let markers: Vec<_> = st.markers.iter().copied().collect();
    guide_graph::draw(
        ui,
        p,
        &steps,
        &markers,
        &opts,
        (factor, unit),
        st.last_event_t,
        190.0,
    );
    ui.add_space(6.0);
    // RMS
    let (ra_c, dec_c) = guide_graph::colors(p);
    let px = st.rms_px(opts.window);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let show = |v: Option<f64>, f: f64| {
            v.map(|x| format!("{:.2}{unit}", x * f))
                .unwrap_or_else(|| "–".into())
        };
        let sub_px = |v: Option<f64>| {
            if arcsec {
                v.map(|x| format!("{x:.2} px")).unwrap_or_default()
            } else {
                String::new()
            }
        };
        stat(
            ui,
            p,
            tr!("RMS RA"),
            show(px.map(|r| r.ra), factor),
            sub_px(px.map(|r| r.ra)),
            ra_c,
        );
        stat(
            ui,
            p,
            tr!("RMS DEC"),
            show(px.map(|r| r.dec), factor),
            sub_px(px.map(|r| r.dec)),
            dec_c,
        );
        stat(
            ui,
            p,
            tr!("RMS TOTAAL"),
            show(px.map(|r| r.total), factor),
            sub_px(px.map(|r| r.total)),
            p.ink,
        );
        stat(
            ui,
            p,
            tr!("PIEK RA / DEC"),
            px.map(|r| {
                format!(
                    "{:.1} / {:.1}{unit}",
                    r.peak_ra * factor,
                    r.peak_dec * factor
                )
            })
            .unwrap_or_else(|| "–".into()),
            tr!("over {n} stappen", n = px.map(|r| r.n).unwrap_or(0)),
            p.ink,
        );
    });
    ui.add(
        egui::Label::new(
            RichText::new(tr!(
                "RMS zoals PHD2 hem rekent: de spreiding per as over de stappen in beeld. \
                 Lichte banen: tot rust komen. D = dither, × = ster kwijt, stippellijn groen = \
                 tot rust."
            ))
            .size(11.0)
            .color(p.faint),
        )
        .wrap(),
    );
    if changed {
        sh.dev_save();
    }
}

fn settings_block(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    ui.add_space(4.0);
    let before = sh.devices.guide.settings.clone();
    let profiles = sh.devices.guide.status.profiles.clone();
    let connected = sh.devices.guide.guider.is_some();
    super::ioptron_panel::columns(
        ui,
        sh,
        |ui, sh| {
            let s = &mut sh.devices.guide.settings;
            section(ui, p, tr!("Verbinding"));
            egui::Grid::new("phd2-verbinding")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr!("Computer")).color(p.muted));
                    ui.add(
                        egui::TextEdit::singleline(&mut s.host)
                            .desired_width(150.0)
                            .hint_text("localhost"),
                    )
                    .on_hover_text(tr!(
                        "localhost als PHD2 op deze laptop draait, anders het IP-adres"
                    ));
                    ui.end_row();
                    ui.label(RichText::new(tr!("Instantie")).color(p.muted));
                    ui.horizontal(|ui| {
                        let mut inst = s.instance();
                        if ui
                            .add(egui::DragValue::new(&mut inst).range(1..=9))
                            .changed()
                        {
                            s.set_instance(inst);
                        }
                        ui.label(
                            RichText::new(tr!("poort {p}", p = s.port))
                                .size(11.5)
                                .color(p.faint),
                        );
                    });
                    ui.end_row();
                    ui.label(RichText::new(tr!("Profiel")).color(p.muted));
                    egui::ComboBox::from_id_salt("phd2-profiel-start")
                        .selected_text(if s.profile.is_empty() {
                            tr!("zoals in PHD2").to_string()
                        } else {
                            s.profile.clone()
                        })
                        .width(150.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut s.profile,
                                String::new(),
                                tr!("zoals in PHD2"),
                            );
                            for pr in &profiles {
                                ui.selectable_value(&mut s.profile, pr.name.clone(), &pr.name);
                            }
                        })
                        .response
                        .on_hover_text(tr!("Dit profiel kiezen bij verbinden"));
                    ui.end_row();
                });
            ui.checkbox(
                &mut s.connect_equipment,
                tr!("Bij verbinden de apparatuur in PHD2 verbinden"),
            );
            ui.checkbox(
                &mut s.auto_start,
                tr!("PHD2 starten als hij nog niet draait"),
            )
            .on_hover_text(tr!(
                "Alleen op deze computer. Nightgazer sluit PHD2 nooit, ook niet als het hem zelf \
                 gestart heeft."
            ));
            if s.auto_start {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Pad")).color(p.muted));
                    let hint = launch::find_phd2("")
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| tr!("niet gevonden; vul het pad in").to_string());
                    ui.add(
                        egui::TextEdit::singleline(&mut s.phd2_path)
                            .desired_width(230.0)
                            .hint_text(hint),
                    );
                });
            }
            if connected {
                ui.label(
                    RichText::new(tr!(
                        "Computer en instantie gelden bij de volgende keer verbinden."
                    ))
                    .size(11.5)
                    .color(p.faint),
                );
            }
            ui.add_space(8.0);
            section(ui, p, tr!("Herstel als de ster wegraakt"));
            let r = &mut s.recovery;
            ui.checkbox(&mut r.enabled, tr!("Herstellen"))
                .on_hover_text(tr!(
                    "Alleen als het geleiden door Nightgazer gestart is en niet gepauzeerd"
                ));
            ui.add_enabled_ui(r.enabled, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Eerst wachten")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut r.wait_s)
                            .range(0.0..=600.0)
                            .speed(1.0)
                            .suffix(" s"),
                    );
                });
                ui.checkbox(
                    &mut r.restart,
                    tr!("Daarna opnieuw starten (lus, ster kiezen, geleiden)"),
                );
                ui.add_enabled_ui(r.restart, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr!("Pogingen")).color(p.muted));
                        ui.add(egui::DragValue::new(&mut r.max_attempts).range(1..=10));
                    });
                });
            });
        },
        |ui, sh| {
            let s = &mut sh.devices.guide.settings;
            section(ui, p, tr!("Tot rust komen (settle)"));
            egui::Grid::new("phd2-settle")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr!("Binnen")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut s.settle_px)
                            .range(0.1..=10.0)
                            .speed(0.05)
                            .fixed_decimals(1)
                            .suffix(" px"),
                    );
                    ui.end_row();
                    ui.label(RichText::new(tr!("Gedurende")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut s.settle_time_s)
                            .range(0.0..=120.0)
                            .speed(1.0)
                            .suffix(" s"),
                    );
                    ui.end_row();
                    ui.label(RichText::new(tr!("Hoogstens")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut s.settle_timeout_s)
                            .range(5.0..=600.0)
                            .speed(1.0)
                            .suffix(" s"),
                    );
                    ui.end_row();
                    ui.label(RichText::new(tr!("Kalibratie hoogstens")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut s.calibration_timeout_s)
                            .range(30.0..=1800.0)
                            .speed(5.0)
                            .suffix(" s"),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            section(ui, p, tr!("Ditheren"));
            egui::Grid::new("phd2-dither")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new(tr!("Hoeveel")).color(p.muted));
                    ui.add(
                        egui::DragValue::new(&mut s.dither_px)
                            .range(0.5..=50.0)
                            .speed(0.1)
                            .fixed_decimals(1)
                            .suffix(" px"),
                    )
                    .on_hover_text(tr!(
                        "Pixels van de geleidecamera, maal de ditherschaal in PHD2"
                    ));
                    ui.end_row();
                    ui.label(RichText::new(tr!("Na elke")).color(p.muted));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(&mut s.dither_every).range(0..=50));
                        ui.label(
                            RichText::new(if s.dither_every == 0 {
                                tr!("opnames (0 = nooit)")
                            } else {
                                tr!("opname(s)")
                            })
                            .color(p.muted),
                        );
                    });
                    ui.end_row();
                });
            ui.checkbox(&mut s.dither_ra_only, tr!("Alleen in RA"));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(tr!(
                        "Standaard voor 731 mm met een DSLR: 5 px ditheren na elke opname (genoeg om \
                         kleurruis en warme pixels van een ongekoelde camera uit te middelen), tot \
                         rust binnen 1,5 px gedurende 10 s, hoogstens 60 s. Met een kleine \
                         zoeker-geleider (≈ 4″/px) is 5 px ongeveer 20″, zo'n 10 pixels op de 6D."
                    ))
                    .size(11.5)
                    .color(p.faint),
                )
                .wrap(),
            );
        },
    );
    if sh.devices.guide.settings != before {
        sh.guide_settings_changed();
    }
}

fn flip_dialog(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    if !sh.devices.guide.confirm_flip {
        return;
    }
    let mut go = false;
    let mut cancel = false;
    let r = egui::Modal::new(egui::Id::unique("phd2-omdraaien")).show(ui.ctx(), |ui| {
        ui.set_width(440.0);
        ui.label(
            RichText::new(tr!("Kalibratie omdraaien?"))
                .size(18.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr!(
                "PHD2 draait de kalibratie om alsof de telescoop nu aan de andere kant van de \
                 pier staat. Doe dit alleen direct na een meridiaanwissel, en alleen als PHD2 \
                 de pierzijde niet zelf van de montering hoort (bij ASCOM met pierzijde doet \
                 PHD2 het vanzelf; dan zou omdraaien het juist fout maken)."
            ))
            .color(p.ink),
        );
        ui.add_space(8.0);
        notice(
            ui,
            p,
            NoticeKind::Warning,
            tr!("Twijfel je, wis dan liever de kalibratie in PHD2 en laat hem opnieuw kalibreren."),
            None,
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary(ui, p, tr!("Ja, omdraaien")).clicked() {
                go = true;
            }
            if normal(ui, p, tr!("Annuleren")).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() {
        cancel = true;
    }
    if go {
        sh.devices.guide.confirm_flip = false;
        sh.guide_run(ctx, tr!("Kalibratie omdraaien"), |g, _| {
            g.flip_calibration().map(|_| String::new())
        });
    } else if cancel || sh.devices.guide.guider.is_none() {
        sh.devices.guide.confirm_flip = false;
    }
}
