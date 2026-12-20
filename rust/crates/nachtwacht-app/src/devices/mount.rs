//! Montering: positie, volgen, richten naar een doel (met bevestiging), handbediening,
//! parkeren en thuisstand, en tijd en plaats naar de montering.

use chrono::Utc;

use super::coords::{self, fit_rate, nudge_label, nudge_options};
use super::*;
use nachtwacht_core::catalog;
use nachtwacht_devices::manager::{fmt_dec, j2000_to_jnow};
use nachtwacht_devices::{Axis, Equinox, MountStatus, PierSide, TrackingRate};

/// Een doel om naar te richten (J2000).
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub name: String,
    pub ra_h: f64,
    pub dec: f64,
}

/// Wat na bevestiging gebeurt.
#[derive(Debug, Clone, PartialEq)]
pub enum Confirm {
    Slew(Target),
    /// Richten en centreren met plate solving.
    Centre(Target),
    Sync(Target),
    Park,
    Home,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    N,
    S,
    E,
    W,
}

pub struct MountUi {
    pub query: String,
    pub ra_text: String,
    pub dec_text: String,
    pub coord_error: Option<String>,
    pub target: Option<Target>,
    pub confirm: Option<Confirm>,
    /// Richting die nu met de hand bewogen wordt.
    pub nudging: Option<Dir>,
    /// Snelheid van de handbediening als siderisch veelvoud (0 = maximaal).
    pub nudge_mult: f64,
    /// Demo: bevestiging voor richten openen zodra er een doel is.
    pub demo_confirm: bool,
}

impl Default for MountUi {
    fn default() -> Self {
        Self {
            query: String::new(),
            ra_text: String::new(),
            dec_text: String::new(),
            coord_error: None,
            target: None,
            confirm: None,
            nudging: None,
            nudge_mult: 16.0,
            demo_confirm: false,
        }
    }
}

impl MountUi {
    pub fn set_target(&mut self, name: String, ra_h: f64, dec: f64) {
        self.ra_text = ra_fmt(ra_h);
        self.dec_text = fmt_dec(dec);
        self.coord_error = None;
        self.target = Some(Target { name, ra_h, dec });
    }
}

fn pier_text(s: PierSide) -> &'static str {
    match s {
        PierSide::East => tr!("oost, kijkt west"),
        PierSide::West => tr!("west, kijkt oost"),
        PierSide::Unknown => tr!("onbekend"),
    }
}

/// Wat het scherm over een doel laat zien voordat de montering beweegt.
struct Preview {
    alt: f64,
    az: f64,
    limit: f64,
    ha_h: f64,
    pier: PierSide,
}

fn preview(sh: &Shared, t: &Target) -> Preview {
    let now = Utc::now();
    let lim = &sh.devices.snap.safety;
    let (ra, dec) = j2000_to_jnow(t.ra_h, t.dec, now);
    let (alt, az) = lim.alt_az(ra, dec, now);
    let ha = coords::hour_angle_h(coords::lst_h(now, lim.lon_deg), ra);
    Preview {
        alt,
        az,
        limit: lim.limit_at(az),
        ha_h: ha,
        pier: coords::expected_pier_side(ha),
    }
}

fn meridian_text(ha_h: f64) -> String {
    if ha_h < 0.0 {
        tr!(
            "door de meridiaan over {a}",
            a = coords::fmt_duration_h(ha_h)
        )
    } else {
        tr!("{a} voorbij de meridiaan", a = coords::fmt_duration_h(ha_h))
    }
}

pub fn panel(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(view) = sh.devices.snap.mount.clone() else {
        return;
    };
    let caps = view.caps.clone().unwrap_or_default();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("MONTERING"));
            if let Some(st) = &view.status {
                if st.slewing {
                    chip(ui, p, tr!("Richt"), p.accent);
                }
                if st.parked {
                    chip(ui, p, tr!("Geparkeerd"), p.warning);
                }
                if st.at_home {
                    chip(ui, p, tr!("Thuisstand"), p.muted);
                }
                if st.pulse_guiding {
                    chip(ui, p, tr!("Geleidt"), p.accent);
                }
                if st.tracking {
                    chip(ui, p, tr!("Volgt"), p.good_text);
                } else if !st.parked {
                    chip(ui, p, tr!("Volgt niet"), p.faint);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(stop_button(p, tr!("Stop montering"), false))
                    .on_hover_text(tr!("Richten en handmatig bewegen stoppen"))
                    .clicked()
                {
                    sh.devices.mount.nudging = None;
                    if let Some(h) = sh.devices.hub() {
                        h.stop();
                    }
                }
            });
        });
        ui.add_space(4.0);
        position(ui, p, sh, view.status.as_ref(), &caps);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(2.0);
        slew_panel(ui, p, sh, view.status.as_ref(), &caps);
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(2.0);
        let two = ui.available_width() > 560.0;
        manual(ui, p, sh, view.status.as_ref(), &caps, two);
    });
}

fn position(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    st: Option<&MountStatus>,
    caps: &nachtwacht_devices::MountCaps,
) {
    section(ui, p, tr!("POSITIE"));
    let Some(st) = st else {
        ui.label(RichText::new(tr!("Wacht op de eerste meting…")).color(p.muted));
        return;
    };
    let lim = sh.devices.snap.safety.clone();
    let now = Utc::now();
    let lst = st
        .sidereal_time_h
        .unwrap_or_else(|| coords::lst_h(now, lim.lon_deg));
    let ra_now = if st.equinox == Equinox::J2000 {
        j2000_to_jnow(st.ra_h, st.dec_deg, now).0
    } else {
        st.ra_h
    };
    let ha = coords::hour_angle_h(lst, ra_now);
    let eq = if st.equinox == Equinox::J2000 {
        "J2000"
    } else {
        "JNow"
    };
    let mut items: Vec<Pair> = vec![Pair::new(
        tr!("RA / Dec ({a})", a = eq),
        format!("{}  {}", ra_fmt(st.ra_h), fmt_dec(st.dec_deg)),
    )];
    if let (Some(alt), Some(az)) = (st.alt_deg, st.az_deg) {
        let limit = lim.limit_at(az);
        let mut it = Pair::new(tr!("Hoogte / azimut"), format!("{alt:.1}° / {az:.1}°"));
        it.hover = Some(tr!(
            "Grens in deze richting: {a}°",
            a = format!("{limit:.0}")
        ));
        if alt < limit {
            it.color = Some(p.critical);
        }
        items.push(it);
    }
    if let Some((ra, dec)) = sh.devices.snap.mount_j2000 {
        items.push(Pair::new(
            tr!("RA / Dec (J2000)"),
            format!("{}  {}", ra_fmt(ra), fmt_dec(dec)),
        ));
    }
    items.push(Pair::new(tr!("Sterrentijd"), ra_fmt(lst)));
    items.push(Pair::new(
        tr!("Uurhoek"),
        format!(
            "{}{}",
            if ha < 0.0 { "−" } else { "+" },
            coords::fmt_duration_h(ha)
        ),
    ));
    items.push(Pair::new(tr!("Meridiaan"), meridian_text(ha)));
    if caps.can_report_pier_side || st.pier_side != PierSide::Unknown {
        if st.pier_side_estimated {
            let mut it = Pair::new(
                tr!("Pierzijde"),
                tr!("{a} (geschat)", a = pier_text(st.pier_side)),
            );
            it.hover = Some(
                tr!(
                    "Deze montering meldt zijn pierzijde niet. Nightgazer schat hem uit de uurhoek \
                     na elke richtbeweging en meridiaanwissel; direct na verbinden is het een gok."
                )
                .to_string(),
            );
            it.color = Some(p.muted);
            items.push(it);
        } else {
            items.push(Pair::new(tr!("Pierzijde"), pier_text(st.pier_side)));
        }
    }
    pairs_grid(ui, p, "mount-pos", &items);
    ui.add_space(4.0);
    // volgen
    ui.horizontal(|ui| {
        let mut on = st.tracking;
        let r = ui.add_enabled_ui(caps.can_set_tracking && !st.parked, |ui| {
            check(ui, p, &mut on, tr!("Volgen"))
        });
        if r.inner.changed() {
            if let Some(h) = sh.devices.hub() {
                h.set_tracking(on);
            }
        }
        if caps.tracking_rates.len() > 1 {
            let mut rate = st.tracking_rate;
            egui::ComboBox::from_id_salt("volgsnelheid")
                .selected_text(super::connect::tracking_rate_name(rate))
                .width(110.0)
                .show_ui(ui, |ui| {
                    for r in &caps.tracking_rates {
                        ui.selectable_value(&mut rate, *r, super::connect::tracking_rate_name(*r));
                    }
                });
            if rate != st.tracking_rate {
                if let Some(h) = sh.devices.hub() {
                    h.set_tracking_rate(rate);
                }
            }
        } else if st.tracking_rate != TrackingRate::Sidereal {
            ui.label(super::connect::tracking_rate_name(st.tracking_rate));
        }
    });
}

fn slew_panel(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    st: Option<&MountStatus>,
    caps: &nachtwacht_devices::MountCaps,
) {
    section(ui, p, tr!("RICHTEN"));
    // zoeken in de catalogus
    let r = ui.add(
        egui::TextEdit::singleline(&mut sh.devices.mount.query)
            .hint_text(tr!("Zoek een doel: M42, NGC 7000, Rozetnevel"))
            .desired_width(ui.available_width()),
    );
    let q = sh.devices.mount.query.trim().to_string();
    let mut chosen: Option<Target> = None;
    if !q.is_empty() {
        let hits = catalog::search(&q, 6);
        if hits.is_empty() {
            ui.label(
                RichText::new(tr!("Niets gevonden"))
                    .size(12.0)
                    .color(p.muted),
            );
        }
        for f in hits {
            let t = &f.target;
            let text = format!("{}   {}  {}", t.label(), ra_fmt(t.ra_h), fmt_dec(t.dec_d));
            if ui
                .add(
                    egui::Button::new(RichText::new(text).size(12.0))
                        .frame(false)
                        .truncate(),
                )
                .clicked()
                || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                chosen = Some(Target {
                    name: t.name.clone(),
                    ra_h: t.ra_h,
                    dec: t.dec_d,
                });
            }
        }
    } else {
        // snelkeuze: het nachtplan
        let plan = sh.settings.night_plan();
        if !plan.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr!("Nachtplan:")).size(12.0).color(p.muted));
                for n in plan.iter().take(8) {
                    if crate::widgets::compact(ui, n).clicked() {
                        if let Some(pl) = sh.plans.iter().find(|x| &x.target.name == n) {
                            chosen = Some(Target {
                                name: n.clone(),
                                ra_h: pl.target.ra_h,
                                dec: pl.target.dec_d,
                            });
                        }
                    }
                }
            });
        }
    }
    // of zelf typen
    ui.add_space(2.0);
    ui.label(
        RichText::new(tr!("Of typ coördinaten (J2000):"))
            .size(12.0)
            .color(p.muted),
    );
    let mut use_coords = false;
    ui.horizontal(|ui| {
        let m = &mut sh.devices.mount;
        let w = ((ui.available_width() - 90.0) / 2.0).clamp(80.0, 130.0);
        let a = ui.add(
            egui::TextEdit::singleline(&mut m.ra_text)
                .hint_text("RA 05 35 17")
                .desired_width(w),
        );
        let b = ui.add(
            egui::TextEdit::singleline(&mut m.dec_text)
                .hint_text("Dec -05 23 28")
                .desired_width(w),
        );
        let enter =
            (a.lost_focus() || b.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui.button(tr!("Gebruik")).clicked() || enter {
            use_coords = true;
        }
    });
    if use_coords {
        let m = &mut sh.devices.mount;
        match (coords::parse_ra(&m.ra_text), coords::parse_dec(&m.dec_text)) {
            (Some(ra), Some(dec)) => {
                m.coord_error = None;
                chosen = Some(Target {
                    name: String::new(),
                    ra_h: ra,
                    dec,
                });
            }
            (None, _) => {
                m.coord_error =
                    Some(tr!("RA niet herkend. Bijvoorbeeld 05 35 17, 05:35:17 of 5.588h.").into())
            }
            (_, None) => {
                m.coord_error =
                    Some(tr!("Dec niet herkend. Bijvoorbeeld -05 23 28 of -5.39 (graden).").into())
            }
        }
    }
    if let Some(e) = &sh.devices.mount.coord_error {
        ui.label(RichText::new(e).size(12.0).color(p.warning));
    }
    if let Some(t) = chosen {
        sh.devices.mount.query.clear();
        if !t.name.is_empty() {
            sh.devices.cam.object = t.name.clone();
        }
        sh.devices.mount.set_target(t.name, t.ra_h, t.dec);
    }
    // het gekozen doel
    let Some(t) = sh.devices.mount.target.clone() else {
        ui.label(
            RichText::new(tr!("Kies een doel om te zien hoe hoog het staat."))
                .size(12.0)
                .color(p.faint),
        );
        return;
    };
    ui.add_space(4.0);
    let pv = preview(sh, &t);
    egui::Frame::new()
        .fill(p.surface2)
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let name = if t.name.is_empty() {
                tr!("Eigen coördinaten").to_string()
            } else {
                t.name.clone()
            };
            ui.label(RichText::new(name).strong().color(p.ink));
            target_lines(ui, p, &t, &pv, st);
        });
    ui.add_space(4.0);
    let parked = st.is_some_and(|s| s.parked);
    let below = pv.alt < pv.limit;
    let reason = if parked {
        Some(tr!("Ontparkeer de montering eerst"))
    } else if below {
        Some(tr!("Het doel staat onder de veiligheidsgrens"))
    } else if !caps.can_slew {
        Some(tr!("Deze montering kan niet richten"))
    } else {
        None
    };
    ui.horizontal(|ui| {
        let r = ui.add_enabled(reason.is_none(), primary(p, tr!("Richten…")));
        let r = match reason {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        if r.clicked() {
            sh.devices.mount.confirm = Some(Confirm::Slew(t.clone()));
        }
        let cam = sh.devices.connected(DeviceKind::Camera);
        let r = ui
            .add_enabled(
                reason.is_none() && cam && !sh.devices.solve.busy(),
                egui::Button::new(tr!("Richten en centreren…")),
            )
            .on_hover_text(tr!(
                "Richten, een opname oplossen en bijsturen tot het doel in het midden staat"
            ));
        let r = if !cam {
            r.on_disabled_hover_text(tr!("Verbind eerst een camera"))
        } else {
            r
        };
        if r.clicked() {
            sh.devices.mount.confirm = Some(Confirm::Centre(t.clone()));
        }
        if caps.can_sync
            && ui
                .add_enabled(!parked, egui::Button::new(tr!("Sync…")))
                .on_hover_text(tr!(
                    "Vertel de montering dat hij nu precies op dit doel staat"
                ))
                .clicked()
        {
            sh.devices.mount.confirm = Some(Confirm::Sync(t.clone()));
        }
    });
    if let Some(why) = reason {
        ui.label(RichText::new(why).size(12.0).color(p.warning));
    }
}

fn target_lines(ui: &mut Ui, p: &Palette, t: &Target, pv: &Preview, st: Option<&MountStatus>) {
    let ok = pv.alt >= pv.limit;
    let mut alt = Pair::new(tr!("Hoogte nu"), format!("{:.1}°", pv.alt));
    alt.color = Some(if ok { p.good_text } else { p.critical });
    let items = [
        Pair::new(
            tr!("J2000"),
            format!("{}  {}", ra_fmt(t.ra_h), fmt_dec(t.dec)),
        ),
        alt,
        Pair::new(tr!("Meridiaan"), meridian_text(pv.ha_h)),
        Pair::new(
            tr!("Grens daar"),
            tr!(
                "{a}° (azimut {b}°)",
                a = format!("{:.0}", pv.limit),
                b = format!("{:.0}", pv.az)
            ),
        ),
        Pair::new(tr!("Pierzijde daarna"), pier_text(pv.pier)),
    ];
    pairs_grid(ui, p, &format!("doel-info-{}", t.name), &items);
    if let Some(cur) = st.map(|s| s.pier_side) {
        if cur != PierSide::Unknown && cur != pv.pier && !st.is_some_and(|s| s.parked) {
            ui.label(
                RichText::new(tr!(
                    "De telescoop gaat naar de andere kant van de pier (meridian flip)."
                ))
                .size(12.0)
                .color(p.warning),
            );
        }
    }
    ui.label(
        RichText::new(tr!(
            "De pierzijde is een verwachting uit de uurhoek; sommige monteringen volgen eerst nog door."
        ))
        .size(11.0)
        .color(p.faint),
    );
}

/// Handbediening, parkeren en thuisstand, tijd en plaats.
fn manual(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    st: Option<&MountStatus>,
    caps: &nachtwacht_devices::MountCaps,
    wide: bool,
) {
    let opts = nudge_options(&caps.axis_rates);
    let parked = st.is_some_and(|s| s.parked);
    let mut held: Option<Dir> = None;
    let mut pad = |ui: &mut Ui, sh: &mut Shared| {
        section(ui, p, tr!("HANDBEDIENING"));
        if opts.is_empty() {
            ui.label(
                RichText::new(tr!("Deze montering kan niet met de hand bewogen worden."))
                    .color(p.muted),
            );
            return;
        }
        let size = egui::vec2(44.0, 36.0);
        let can = !parked;
        egui::Grid::new("dpad")
            .num_columns(3)
            .spacing([4.0, 4.0])
            .show(ui, |ui| {
                let mut btn = |ui: &mut Ui, sh: &mut Shared, d: Dir, label: &str, tip: &str| {
                    let active = sh.devices.mount.nudging == Some(d);
                    let mut b = egui::Button::new(RichText::new(label).strong()).min_size(size);
                    if active {
                        b = b
                            .fill(p.accent_soft)
                            .stroke(egui::Stroke::new(1.0, p.accent));
                    }
                    let r = ui
                        .add_enabled(can, b)
                        .on_hover_text(tip)
                        .on_disabled_hover_text(tr!("Ontparkeer de montering eerst"));
                    if r.is_pointer_button_down_on() {
                        held = Some(d);
                    }
                };
                ui.label("");
                btn(
                    ui,
                    sh,
                    Dir::N,
                    "N",
                    tr!("Naar het noorden (ingedrukt houden)"),
                );
                ui.label("");
                ui.end_row();
                btn(
                    ui,
                    sh,
                    Dir::E,
                    tr!("O"),
                    tr!("Naar het oosten (ingedrukt houden)"),
                );
                if ui
                    .add(stop_button(p, "■", false).min_size(size))
                    .on_hover_text(tr!("Stop"))
                    .clicked()
                {
                    sh.devices.mount.nudging = None;
                    if let Some(h) = sh.devices.hub() {
                        h.stop();
                    }
                }
                btn(
                    ui,
                    sh,
                    Dir::W,
                    "W",
                    tr!("Naar het westen (ingedrukt houden)"),
                );
                ui.end_row();
                ui.label("");
                btn(
                    ui,
                    sh,
                    Dir::S,
                    tr!("Z"),
                    tr!("Naar het zuiden (ingedrukt houden)"),
                );
                ui.label("");
                ui.end_row();
            });
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Snelheid")).color(p.muted));
            let cur = opts
                .iter()
                .position(|o| o.0 == sh.devices.mount.nudge_mult)
                .unwrap_or(0);
            let mut sel = cur;
            egui::ComboBox::from_id_salt("nudge-snelheid")
                .selected_text(nudge_label(opts[cur].0, opts[cur].1))
                .width(150.0)
                .show_ui(ui, |ui| {
                    for (k, o) in opts.iter().enumerate() {
                        ui.selectable_value(&mut sel, k, nudge_label(o.0, o.1));
                    }
                });
            if sel != cur {
                sh.devices.mount.nudge_mult = opts[sel].0;
                sh.dev_save();
            }
        });
    };
    let right = |ui: &mut Ui, sh: &mut Shared| {
        section(ui, p, tr!("PARKEREN EN THUISSTAND"));
        ui.horizontal_wrapped(|ui| {
            if caps.can_park
                && ui
                    .add_enabled(!parked, egui::Button::new(tr!("Parkeren…")))
                    .clicked()
            {
                sh.devices.mount.confirm = Some(Confirm::Park);
            }
            if caps.can_unpark
                && ui
                    .add_enabled(parked, egui::Button::new(tr!("Ontparkeren")))
                    .clicked()
            {
                if let Some(h) = sh.devices.hub() {
                    h.unpark();
                }
            }
            if caps.can_find_home
                && ui
                    .add_enabled(!parked, egui::Button::new(tr!("Thuisstand…")))
                    .clicked()
            {
                sh.devices.mount.confirm = Some(Confirm::Home);
            }
        });
        ui.add_space(6.0);
        time_site(ui, p, sh, st);
    };
    if wide {
        let w = ui.available_width();
        let col = (w - 24.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(col);
                pad(ui, sh);
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(col);
                right(ui, sh);
            });
        });
    } else {
        pad(ui, sh);
        ui.add_space(6.0);
        right(ui, sh);
    }
    // ingedrukt houden: beginnen, wisselen of loslaten
    let cur = sh.devices.mount.nudging;
    if held != cur {
        if cur.is_some() {
            sh.dev_nudge_release();
        }
        if let (Some(d), Some(hub)) = (held, sh.devices.hub().cloned()) {
            let mult = sh.devices.mount.nudge_mult;
            let (axis, sign, ranges) = match d {
                Dir::N => (Axis::Dec, 1.0, &caps.axis_rates[1]),
                Dir::S => (Axis::Dec, -1.0, &caps.axis_rates[1]),
                Dir::E => (Axis::Ra, 1.0, &caps.axis_rates[0]),
                Dir::W => (Axis::Ra, -1.0, &caps.axis_rates[0]),
            };
            let want = opts
                .iter()
                .find(|o| o.0 == mult)
                .or(opts.first())
                .map(|o| o.1)
                .unwrap_or(0.0);
            if let Some(rate) = fit_rate(ranges, want) {
                hub.nudge(axis, sign * rate);
                sh.devices.mount.nudging = Some(d);
            }
        }
    }
    if sh.devices.mount.nudging.is_some() {
        ui.ctx().request_repaint();
    }
}

fn time_site(ui: &mut Ui, p: &Palette, sh: &mut Shared, st: Option<&MountStatus>) {
    section(ui, p, tr!("TIJD EN PLAATS"));
    let loc = sh.settings.location();
    let poll = sh
        .devices
        .snap
        .mount
        .as_ref()
        .and_then(|m| m.state.last_poll);
    let mut warn = false;
    if let Some(st) = st {
        if let (Some(utc), Some(at)) = (st.utc, poll) {
            let d = (utc - at).num_milliseconds() as f64 / 1000.0;
            warn |= d.abs() > 2.0;
            ui.label(
                RichText::new(tr!(
                    "Klok van de montering: {a} s t.o.v. de laptop",
                    a = format!("{d:+.1}")
                ))
                .size(12.5)
                .color(if d.abs() > 2.0 { p.warning } else { p.muted }),
            );
        }
        if let (Some(lat), Some(lon)) = (st.site_lat_deg, st.site_lon_deg) {
            let dl = (lat - loc.lat).abs().max((lon - loc.lon).abs());
            warn |= dl > 0.01;
            ui.label(
                RichText::new(tr!(
                    "Plaats in de montering: {a}°, {b}° (verschil {c}°)",
                    a = format!("{lat:.3}"),
                    b = format!("{lon:.3}"),
                    c = format!("{dl:.3}")
                ))
                .size(12.5)
                .color(if dl > 0.01 { p.warning } else { p.muted }),
            );
        }
    }
    if warn {
        ui.label(
            RichText::new(tr!(
                "Tijd of plaats wijkt af: de montering richt dan naast het doel."
            ))
            .size(12.0)
            .color(p.warning),
        );
    }
    if ui
        .button(tr!("Tijd en plaats naar montering"))
        .on_hover_text(tr!(
            "Stuurt de klok van deze laptop en de plaats uit Instellingen ({a}) naar de montering",
            a = loc.name
        ))
        .clicked()
    {
        if let Some(h) = sh.devices.hub() {
            h.sync_time_and_site(Utc::now(), loc.lat, loc.lon, loc.elevation);
        }
    }
}

/// Bevestiging voor alles waarbij de montering beweegt (of gaat geloven dat hij ergens anders
/// staat).
pub fn dialogs(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.devices.mount.demo_confirm {
        if let Some(t) = sh.devices.mount.target.clone() {
            sh.devices.mount.demo_confirm = false;
            sh.devices.mount.confirm = Some(Confirm::Slew(t));
        }
    }
    let Some(c) = sh.devices.mount.confirm.clone() else {
        return;
    };
    if !sh.devices.connected(DeviceKind::Mount) {
        sh.devices.mount.confirm = None;
        return;
    }
    let st = sh
        .devices
        .snap
        .mount
        .as_ref()
        .and_then(|m| m.status.clone());
    let mut go = false;
    let mut cancel = false;
    let r = egui::Modal::new(egui::Id::unique("apparatuur-bevestig")).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        let (title, action) = match &c {
            Confirm::Slew(t) => (
                tr!(
                    "Richten naar {a}?",
                    a = if t.name.is_empty() {
                        tr!("deze coördinaten")
                    } else {
                        t.name.as_str()
                    }
                ),
                tr!("Ja, richten"),
            ),
            Confirm::Centre(t) => (
                tr!(
                    "Richten en centreren op {a}?",
                    a = if t.name.is_empty() {
                        tr!("deze coördinaten")
                    } else {
                        t.name.as_str()
                    }
                ),
                tr!("Ja, richten en centreren"),
            ),
            Confirm::Sync(t) => (
                tr!(
                    "Sync op {a}?",
                    a = if t.name.is_empty() {
                        tr!("deze coördinaten")
                    } else {
                        t.name.as_str()
                    }
                ),
                tr!("Ja, sync"),
            ),
            Confirm::Park => (tr!("Montering parkeren?").to_string(), tr!("Ja, parkeren")),
            Confirm::Home => (
                tr!("Naar de thuisstand?").to_string(),
                tr!("Ja, naar de thuisstand"),
            ),
        };
        ui.label(
            RichText::new(title)
                .size(18.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        ui.add_space(6.0);
        match &c {
            Confirm::Slew(t) | Confirm::Centre(t) => {
                let pv = preview(sh, t);
                target_lines(ui, p, t, &pv, st.as_ref());
                ui.add_space(4.0);
                if matches!(c, Confirm::Centre(_)) {
                    let s = &sh.devices.solve.settings;
                    ui.label(
                        RichText::new(tr!(
                            "Daarna opnames van {a} s, oplossen en bijsturen ({b}) tot het doel binnen {c}″ staat, hoogstens {d} keer.",
                            a = format!("{}", s.exposure_s),
                            b = s.centre_method.label().to_lowercase(),
                            c = format!("{:.0}", s.centre_tolerance_arcsec),
                            d = s.centre_attempts
                        ))
                        .color(p.ink),
                    );
                    if sh.devices.guide.connected() {
                        ui.label(
                            RichText::new(tr!(
                                "Geleidt PHD2, dan wordt het geleiden eerst gestopt."
                            ))
                            .color(p.muted),
                        );
                    }
                    ui.add_space(4.0);
                }
                ui.label(
                    RichText::new(tr!(
                        "De montering draait nu echt. Kijk of er niets in de weg zit: \
                         kabels, de dauwkap, de balkonrand of de muur."
                    ))
                    .color(p.warning),
                );
            }
            Confirm::Sync(t) => {
                ui.label(
                    RichText::new(tr!(
                        "De montering gaat ervan uit dat hij nu precies op {a} {b} (J2000) staat. \
                     Doe dit alleen als het doel echt in het midden van het beeld staat, \
                     anders richt hij daarna overal naast.",
                        a = ra_fmt(t.ra_h),
                        b = fmt_dec(t.dec)
                    ))
                    .color(p.ink),
                );
            }
            Confirm::Park | Confirm::Home => {
                ui.label(
                    RichText::new(tr!(
                        "De montering draait naar zijn vaste stand. Kijk of er niets in de \
                         weg zit: kabels, de dauwkap, de balkonrand of de muur."
                    ))
                    .color(p.warning),
                );
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add(primary(p, action).min_size(egui::vec2(150.0, 32.0)))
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
        sh.devices.mount.confirm = None;
        let Some(hub) = sh.devices.hub().cloned() else {
            return;
        };
        match c {
            Confirm::Slew(t) => hub.slew_to_j2000(t.ra_h, t.dec),
            Confirm::Centre(t) => {
                let ctx = ui.ctx().clone();
                sh.solve_centre(
                    &ctx,
                    super::platesolve::CentreTarget {
                        name: t.name,
                        ra_h: t.ra_h,
                        dec: t.dec,
                    },
                );
            }
            Confirm::Sync(t) => hub.sync_j2000(t.ra_h, t.dec),
            Confirm::Park => hub.park(),
            Confirm::Home => hub.find_home(),
        }
    } else if cancel {
        sh.devices.mount.confirm = None;
    }
}
