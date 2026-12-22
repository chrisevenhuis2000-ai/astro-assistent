//! Focuser, filterwiel, veiligheid, simulator en logboek.

use super::*;
use nachtwacht_devices::sim::World;

// ───────────────────────────── Focuser ─────────────────────────────

pub fn focuser_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(view) = sh.devices.snap.focuser.clone() else {
        return;
    };
    let caps = view.caps.clone().unwrap_or_default();
    let st = view.status.clone().unwrap_or_default();
    let moving = st.moving || matches!(view.state.activity, Activity::MovingFocuser { .. });
    if sh.devices.focus_follow && !moving {
        sh.devices.focus_target = st.position;
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("FOCUSER"));
            if moving {
                chip(ui, p, tr!("Beweegt"), p.accent);
                crate::fx::orbit_spinner(ui, p, 18.0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(t) = st.temperature_c {
                    ui.label(
                        RichText::new(format!("{t:.1} °C"))
                            .family(egui::FontFamily::Monospace)
                            .color(p.muted),
                    );
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(st.position.to_string())
                    .size(26.0)
                    .family(egui::FontFamily::Monospace)
                    .color(p.ink),
            );
            ui.vertical(|ui| {
                ui.add_space(6.0);
                let mut t = if caps.max_step > 0 {
                    tr!("van {a} stappen", a = caps.max_step)
                } else {
                    tr!("stappen").to_string()
                };
                if let Activity::MovingFocuser { target } = view.state.activity {
                    t = tr!("naar {a}", a = target);
                }
                ui.label(RichText::new(t).size(12.0).color(p.muted));
            });
        });
        let hub = sh.devices.hub().cloned();
        ui.horizontal(|ui| {
            let max = if caps.max_step > 0 {
                caps.max_step
            } else {
                i32::MAX
            };
            if ui
                .add(
                    egui::DragValue::new(&mut sh.devices.focus_target)
                        .range(0..=max)
                        .speed(10.0),
                )
                .changed()
            {
                sh.devices.focus_follow = false;
            }
            if btn(ui, p, BtnKind::Primary, caps.absolute, tr!("Ga"))
                .on_disabled_hover_text(tr!("Deze focuser kent alleen stappen in en uit"))
                .clicked()
            {
                if let Some(h) = &hub {
                    h.focus_move_to(sh.devices.focus_target);
                }
                sh.devices.focus_follow = true;
            }
            if btn(ui, p, BtnKind::Danger, moving, tr!("Stop")).clicked() {
                if let Some(h) = &hub {
                    h.focus_halt();
                }
            }
        });
        let step_row = |ui: &mut Ui, label: &str, steps: [i32; 3]| {
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(84.0, 20.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(84.0);
                        ui.label(RichText::new(label).color(p.muted));
                    },
                );
                for s in steps {
                    let text = format!("{}{}", if s > 0 { "+" } else { "−" }, s.abs());
                    if ui
                        .add(egui::Button::new(text).min_size(egui::vec2(58.0, 26.0)))
                        .clicked()
                    {
                        if let Some(h) = &hub {
                            h.focus_move_by(s);
                        }
                    }
                }
            });
        };
        step_row(ui, tr!("Naar binnen"), [-1000, -100, -10]);
        step_row(ui, tr!("Naar buiten"), [10, 100, 1000]);
        if caps.temp_comp_available {
            let mut on = st.temp_comp;
            if check(ui, p, &mut on, tr!("Temperatuurcompensatie")).changed() {
                if let Some(h) = &hub {
                    h.set_temp_comp(on);
                }
            }
        }
        let mut extra = Vec::new();
        if caps.max_increment > 0 {
            extra.push(tr!("grootste stap {a}", a = caps.max_increment));
        }
        if let Some(s) = caps.step_size_um {
            extra.push(tr!("{a} µm per stap", a = s));
        }
        if !extra.is_empty() {
            ui.label(RichText::new(extra.join(" · ")).size(11.5).color(p.faint));
        }
        ui.separator();
        super::focus::af_controls(ui, p, sh, caps.absolute);
    });
}

// ───────────────────────────── Filterwiel ─────────────────────────────

pub fn wheel_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(view) = sh.devices.snap.filter_wheel.clone() else {
        return;
    };
    let st = view.status.clone().unwrap_or_default();
    let target = match view.state.activity {
        Activity::MovingFilter { target } => Some(target),
        _ => None,
    };
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("FILTERWIEL"));
            if target.is_some() || st.position.is_none() {
                chip(ui, p, tr!("Draait"), p.accent);
                crate::fx::orbit_spinner(ui, p, 18.0);
            } else if let Some(n) = st.position.and_then(|i| st.names.get(i)) {
                chip(ui, p, n, p.good_text);
            }
        });
        if st.names.is_empty() {
            ui.label(RichText::new(tr!("Geen filters gemeld")).color(p.muted));
            return;
        }
        let n = st.names.len();
        let w = ((ui.available_width() - 4.0 * (n as f32 - 1.0)) / n as f32).clamp(36.0, 64.0);
        let mut pick = None;
        ui.spacing_mut().button_padding = egui::vec2(4.0, 4.0);
        // vaste breedtes (geen Grid): de kaart wordt nooit breder, ook niet net na het
        // vergroten van het venster
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
        ui.horizontal(|ui| {
            for (i, name) in st.names.iter().enumerate() {
                let active = st.position == Some(i);
                let going = target == Some(i);
                let mut b = egui::Button::new(RichText::new(name).strong().color(if active {
                    p.ink
                } else {
                    p.muted
                }))
                .min_size(egui::vec2(w, 32.0));
                if active {
                    b = b
                        .fill(p.accent_soft)
                        .stroke(egui::Stroke::new(1.5, p.accent));
                } else if going {
                    b = b.stroke(egui::Stroke::new(1.0, p.accent.gamma_multiply(0.6)));
                }
                if ui.add(b).clicked() && !active {
                    pick = Some(i);
                }
            }
        });
        ui.horizontal(|ui| {
            for i in 0..n {
                let off = st.focus_offsets.get(i).copied().unwrap_or(0);
                ui.add_sized(
                    egui::vec2(w, 14.0),
                    egui::Label::new(
                        RichText::new(format!("{off:+}"))
                            .size(11.0)
                            .family(egui::FontFamily::Monospace)
                            .color(p.faint),
                    ),
                );
            }
        });
        ui.label(
            RichText::new(tr!("Onder elk filter: focusverschil in stappen"))
                .size(11.0)
                .color(p.faint),
        );
        if let (Some(i), Some(h)) = (pick, sh.devices.hub()) {
            h.set_filter(i);
        }
    });
}

// ───────────────────────────── Rotator ─────────────────────────────

pub fn rotator_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(view) = sh.devices.snap.rotator.clone() else {
        return;
    };
    let st = view.status.unwrap_or_default();
    let target = match view.state.activity {
        Activity::Rotating { target } => Some(target),
        _ => None,
    };
    let id = egui::Id::unique("rotator-doel");
    let mut want: f64 = ui
        .ctx()
        .data(|d| d.get_temp(id))
        .unwrap_or(st.position_deg.round());
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("ROTATOR"));
            if target.is_some() || st.moving {
                chip(ui, p, tr!("Draait"), p.accent);
                crate::fx::orbit_spinner(ui, p, 18.0);
            }
        });
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{:.1}°", st.position_deg))
                    .size(26.0)
                    .strong()
                    .color(p.ink),
            );
            if let Some(t) = target {
                ui.label(RichText::new(tr!("naar {a}°", a = format!("{t:.1}"))).color(p.muted));
            }
        });
        if let Some(m) = st.mechanical_deg {
            if nachtwacht_devices::angle_diff(m, st.position_deg).abs() > 0.05 {
                ui.label(
                    RichText::new(tr!("mechanisch {a}°", a = format!("{m:.1}")))
                        .size(11.5)
                        .color(p.faint),
                );
            }
        }
        ui.add_space(4.0);
        let hub = sh.devices.hub().cloned();
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut want)
                    .range(0.0..=359.9)
                    .speed(0.5)
                    .fixed_decimals(1)
                    .suffix("°"),
            );
            if ui.button(tr!("Draai")).clicked() {
                if let Some(h) = &hub {
                    h.rotate_to(want);
                }
            }
            if ui
                .add_enabled(
                    target.is_some() || st.moving,
                    egui::Button::new(tr!("Stop")),
                )
                .clicked()
            {
                if let Some(h) = &hub {
                    h.rotator_halt();
                }
            }
            if ui
                .button(tr!("Gelijkzetten"))
                .on_hover_text(tr!(
                    "Zeg dat de huidige stand de ingevulde hoek is, bijvoorbeeld de camerahoek uit plate solving. Er draait niets."
                ))
                .clicked()
            {
                if let Some(h) = &hub {
                    h.rotator_sync(want);
                }
            }
        });
        ui.label(
            RichText::new(tr!(
                "De sequencer draait naar de camerahoek van een kadrering en controleert die met plate solving."
            ))
            .size(11.0)
            .color(p.faint),
        );
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, want));
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

pub fn panel_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    use nachtwacht_devices::{CoverState, LightState};
    let Some(view) = sh.devices.snap.flat_panel.clone() else {
        return;
    };
    let st = view.status.unwrap_or_default();
    let busy = view.state.activity == Activity::PanelBusy;
    let id = egui::Id::unique("flatpaneel-helderheid");
    let max = st.max_brightness.max(1);
    let mut want: i32 = ui
        .ctx()
        .data(|d| d.get_temp(id))
        .unwrap_or(if st.brightness > 0 {
            st.brightness
        } else {
            max / 2
        });
    want = want.clamp(1, max);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("FLATPANEEL"));
            let light = match st.light {
                LightState::Ready => Some((tr!("Lamp aan"), p.good_text)),
                LightState::NotReady => Some((tr!("Lamp komt op"), p.accent)),
                LightState::Error => Some((tr!("Lamp: fout"), p.critical)),
                _ => None,
            };
            if let Some((t, c)) = light {
                chip(ui, p, t, c);
            }
            let cover = match st.cover {
                CoverState::Open => Some((tr!("Klep open"), p.muted)),
                CoverState::Closed => Some((tr!("Klep dicht"), p.good_text)),
                CoverState::Moving => Some((tr!("Klep beweegt"), p.accent)),
                CoverState::Error => Some((tr!("Klep: fout"), p.critical)),
                _ => None,
            };
            if let Some((t, c)) = cover {
                chip(ui, p, t, c);
            }
            if busy {
                crate::fx::orbit_spinner(ui, p, 18.0);
            }
        });
        let hub = sh.devices.hub().cloned();
        if st.light != LightState::NotPresent {
            ui.horizontal(|ui| {
                ui.label(tr!("Helderheid"));
                ui.add(egui::Slider::new(&mut want, 1..=max));
            });
            ui.horizontal(|ui| {
                if ui.button(tr!("Lamp aan")).clicked() {
                    if let Some(h) = &hub {
                        h.panel_light(Some(want));
                    }
                }
                if ui
                    .add_enabled(st.brightness > 0, egui::Button::new(tr!("Lamp uit")))
                    .clicked()
                {
                    if let Some(h) = &hub {
                        h.panel_light(None);
                    }
                }
            });
        }
        if st.cover != CoverState::NotPresent {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(st.cover != CoverState::Open, egui::Button::new(tr!("Klep open")))
                    .clicked()
                {
                    if let Some(h) = &hub {
                        h.panel_cover(true);
                    }
                }
                if ui
                    .add_enabled(
                        st.cover != CoverState::Closed,
                        egui::Button::new(tr!("Klep dicht")),
                    )
                    .clicked()
                {
                    if let Some(h) = &hub {
                        h.panel_cover(false);
                    }
                }
                if st.cover == CoverState::Moving && ui.button(tr!("Stop")).clicked() {
                    if let Some(h) = &hub {
                        h.panel_halt();
                    }
                }
            });
        }
        ui.label(
            RichText::new(tr!(
                "Bij flats zet de sequencer de lamp zelf aan en weer uit; met een klep maakt hij ook de darks zonder dat je hoeft af te dekken."
            ))
            .size(11.0)
            .color(p.faint),
        );
    });
    ui.ctx().data_mut(|d| d.insert_temp(id, want));
}

// ───────────────────────────── Veiligheid ─────────────────────────────

pub fn safety_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("VEILIGHEID"));
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Minimale hoogte")).color(p.ink));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut sh.devices.min_alt)
                        .range(0.0..=60.0)
                        .speed(0.5)
                        .max_decimals(1)
                        .suffix("°"),
                )
                .changed();
        });
        changed |= check(
            ui,
            p,
            &mut sh.devices.use_horizon,
            tr!("Balkonhorizon gebruiken"),
        )
        .changed();
        help_text(
            ui,
            p,
            tr!(
                "Nightgazer richt niet naar een doel onder deze grens en stopt de montering \
                 als hij tijdens volgen of handbediening eronder zakt."
            ),
        );
        if sh.devices.use_horizon
            && ui
                .add(
                    egui::Button::new(
                        RichText::new(tr!("Horizon aanpassen in Instellingen"))
                            .size(12.0)
                            .color(p.accent),
                    )
                    .frame(false),
                )
                .clicked()
        {
            sh.goto = Some(crate::Page::Settings);
        }
        if changed {
            sh.dev_apply_safety();
            sh.dev_save();
        }
    });
}

// ───────────────────────────── Simulator ─────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct SimUi {
    loaded: bool,
    clouds: f64,
    seeing: f64,
    temp: f64,
    err_ra: f64,
    err_dec: f64,
    speed: f64,
}

pub fn simulator_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let world = World::shared();
    let s = &mut sh.devices.sim;
    if !s.loaded {
        let c = world.config();
        *s = SimUi {
            loaded: true,
            clouds: c.clouds,
            seeing: c.seeing_arcsec,
            temp: c.temperature_c,
            err_ra: c.pointing_error_arcmin.0,
            err_dec: c.pointing_error_arcmin.1,
            speed: c.time_scale,
        };
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("SIMULATOR"));
        help_text(
            ui,
            p,
            tr!("Stel het weer en de opstelling van de simulator in om functies uit te proberen."),
        );
        ui.spacing_mut().slider_width = (ui.available_width() - 200.0).max(60.0);
        egui::Grid::new("sim")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new(tr!("Bewolking")).color(p.ink));
                let mut pct = s.clouds * 100.0;
                if ui
                    .add(
                        egui::Slider::new(&mut pct, 0.0..=100.0)
                            .suffix("%")
                            .max_decimals(0),
                    )
                    .changed()
                {
                    s.clouds = pct / 100.0;
                    world.set_clouds(s.clouds);
                }
                ui.end_row();
                ui.label(RichText::new(tr!("Seeing")).color(p.ink));
                if ui
                    .add(
                        egui::Slider::new(&mut s.seeing, 0.8..=6.0)
                            .suffix("″")
                            .max_decimals(1),
                    )
                    .changed()
                {
                    world.set_seeing(s.seeing);
                }
                ui.end_row();
                ui.label(RichText::new(tr!("Temperatuur")).color(p.ink));
                if ui
                    .add(
                        egui::Slider::new(&mut s.temp, -20.0..=30.0)
                            .suffix(" °C")
                            .max_decimals(0),
                    )
                    .changed()
                {
                    world.set_temperature(s.temp);
                }
                ui.end_row();
                ui.label(RichText::new(tr!("Wijsfout RA")).color(p.ink));
                let a = ui
                    .add(
                        egui::Slider::new(&mut s.err_ra, -60.0..=60.0)
                            .suffix("′")
                            .max_decimals(0),
                    )
                    .changed();
                ui.end_row();
                ui.label(RichText::new(tr!("Wijsfout Dec")).color(p.ink));
                let b = ui
                    .add(
                        egui::Slider::new(&mut s.err_dec, -60.0..=60.0)
                            .suffix("′")
                            .max_decimals(0),
                    )
                    .changed();
                ui.end_row();
                if a || b {
                    world.set_pointing_error_arcmin(s.err_ra, s.err_dec);
                }
                ui.label(RichText::new(tr!("Tempo")).color(p.ink))
                    .on_hover_text(tr!(
                        "Bewegingen en belichtingen zoveel keer sneller dan echt"
                    ));
                if ui
                    .add(
                        egui::Slider::new(&mut s.speed, 1.0..=50.0)
                            .logarithmic(true)
                            .suffix("×")
                            .max_decimals(0),
                    )
                    .changed()
                {
                    world.set_time_scale(s.speed);
                }
                ui.end_row();
            });
    });
}

// ───────────────────────────── Logboek ─────────────────────────────

const FILTERS: [&str; 3] = [
    nachtwacht_i18n::n_("Alles"),
    nachtwacht_i18n::n_("Waarschuwingen en fouten"),
    nachtwacht_i18n::n_("Alleen fouten"),
];

fn shown(filter: u8, l: EventLevel) -> bool {
    match filter {
        1 => l != EventLevel::Info,
        2 => l == EventLevel::Error,
        _ => true,
    }
}

/// Waar een logregel vandaan komt: het apparaat, het geleiden (PHD2) of "Alles".
fn source(e: &HubEvent) -> &'static str {
    match e.kind {
        Some(k) => kind_name(k),
        // meldingen van het geleiden horen bij geen apparaat van de hub
        None if e.text.starts_with("PHD2 ·") => tr!("Geleiden"),
        None => tr!("Alles"),
    }
}

fn line(e: &HubEvent) -> String {
    let dev = source(e);
    let lvl = match e.level {
        EventLevel::Info => "",
        EventLevel::Warn => " [!]",
        EventLevel::Error => " [FOUT]",
    };
    format!("{}  {:<12}{}  {}", hms(e.time), dev, lvl, e.text)
}

pub fn log_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let filter = sh.devices.log_filter;
        let rows: Vec<&HubEvent> = sh
            .devices
            .log
            .iter()
            .rev()
            .filter(|e| shown(filter, e.level))
            .collect();
        let text = || {
            rows.iter()
                .rev()
                .map(|e| line(e))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let mut new_filter = filter;
        let mut msg = None;
        ui.horizontal(|ui| {
            section(ui, p, tr!("LOGBOEK"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if btn(ui, p, BtnKind::Normal, !rows.is_empty(), tr!("Bewaren…"))
                    .on_hover_text(tr!("Bewaren als tekstbestand"))
                    .clicked()
                {
                    let name = format!(
                        "nightgazer-apparatuur-{}.txt",
                        chrono::Local::now().format("%Y-%m-%d_%H-%M")
                    );
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(name)
                        .add_filter(tr!("Tekst"), &["txt"])
                        .save_file()
                    {
                        msg = Some(match std::fs::write(&path, text() + "\n") {
                            Ok(()) => tr!("Bewaard: {a}", a = path.display()),
                            Err(e) => tr!("Bewaren mislukt: {e}", e = e),
                        });
                    }
                }
                if btn(ui, p, BtnKind::Normal, !rows.is_empty(), tr!("Kopiëren")).clicked() {
                    ui.ctx().copy_text(text());
                    msg = Some(tr!("Logboek gekopieerd").to_string());
                }
                egui::ComboBox::from_id_salt("log-filter")
                    .selected_text(nachtwacht_i18n::t(FILTERS[filter as usize]))
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for (i, f) in FILTERS.iter().enumerate() {
                            ui.selectable_value(&mut new_filter, i as u8, nachtwacht_i18n::t(f));
                        }
                    });
            });
        });
        if let Some(m) = &sh.devices.log_msg {
            ui.label(RichText::new(m).size(11.5).color(p.muted));
        }
        egui::ScrollArea::vertical()
            .id_salt("apparatuur-log")
            .max_height(220.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if rows.is_empty() {
                    ui.label(RichText::new(tr!("Nog geen meldingen")).color(p.faint));
                }
                // vaste kolommen voor tijd en bron; de melding loopt door op een nieuwe regel
                // in plaats van de kaart breder te maken
                for e in rows.iter().take(300) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.add_sized(
                            egui::vec2(60.0, 16.0),
                            egui::Label::new(
                                RichText::new(hms(e.time))
                                    .size(11.5)
                                    .family(egui::FontFamily::Monospace)
                                    .color(p.faint),
                            ),
                        );
                        ui.allocate_ui_with_layout(
                            egui::vec2(84.0, 16.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(84.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(source(e)).size(12.0).color(p.muted),
                                    )
                                    .truncate(),
                                );
                            },
                        );
                        let col = match e.level {
                            EventLevel::Info => p.ink,
                            l => level_color(p, l),
                        };
                        ui.add(
                            egui::Label::new(RichText::new(&e.text).size(12.5).color(col)).wrap(),
                        );
                    });
                }
            });
        if new_filter != filter {
            sh.devices.log_filter = new_filter;
        }
        if msg.is_some() {
            sh.devices.log_msg = msg;
        }
    });
}
