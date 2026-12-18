//! Scherm "Instellingen & updates".

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Shared, UpdatePhase};
use eframe::egui::{self, RichText, Ui};
use serde_json::json;

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    page_header(
        ui,
        p,
        "Instellingen & updates",
        &format!("Opgeslagen in {}", sh.settings.path.display()),
    );
    let mut loc = sh.settings.location();
    let mut changed = false;
    ui.columns(2, |cols| {
        card(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "LOCATIE");
            egui::Grid::new("loc").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                ui.label("Naam");
                changed |= ui.text_edit_singleline(&mut loc.name).changed();
                ui.end_row();
                ui.label("Breedte (°N)");
                changed |= ui.add(egui::DragValue::new(&mut loc.lat).speed(0.01).range(-90.0..=90.0).max_decimals(4)).changed();
                ui.end_row();
                ui.label("Lengte (°O)");
                changed |= ui.add(egui::DragValue::new(&mut loc.lon).speed(0.01).range(-180.0..=180.0).max_decimals(4)).changed();
                ui.end_row();
                ui.label("Hoogte (m)");
                changed |= ui.add(egui::DragValue::new(&mut loc.elevation).speed(1.0)).changed();
                ui.end_row();
            });
            ui.label(RichText::new("Breedte en lengte in graden, bijvoorbeeld uit Google Maps (rechtsklik op je plek). Oost en noord zijn positief.").size(11.5).color(p.muted));
        });
        cols[0].add_space(8.0);
        card(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            if equipment_card(ui, p, sh) {
                sh.recompute();
            }
        });
        cols[0].add_space(8.0);
        card(p).show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "NINA");
            let mut host = sh.settings.data["nina"]["host"].as_str().unwrap_or("localhost").to_string();
            let mut port = sh.settings.data["nina"]["port"].as_u64().unwrap_or(1888) as u32;
            let mut nc = false;
            egui::Grid::new("nina").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                ui.label("Adres");
                nc |= ui.text_edit_singleline(&mut host).changed();
                ui.end_row();
                ui.label("Poort");
                nc |= ui.add(egui::DragValue::new(&mut port).range(1..=65535)).changed();
                ui.end_row();
            });
            if nc {
                sh.settings.section_mut("nina")["host"] = json!(host.trim());
                sh.settings.section_mut("nina")["port"] = json!(port);
                let _ = sh.settings.save();
            }
            ui.label(RichText::new("localhost als NINA op deze laptop draait, anders het IP-adres van de laptop.").size(11.5).color(p.muted));
        });
        card(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            if horizon_card(ui, p, sh) {
                sh.recompute();
            }
        });
        cols[1].add_space(8.0);
        card(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "UPDATES");
            ui.label(format!("Deze versie: {}", nachtwacht_core::VERSION));
            let mut auto = sh.settings.data["update"]["check_on_start"].as_bool().unwrap_or(true);
            if check(ui, p, &mut auto, "Bij het starten naar updates zoeken").changed() {
                sh.settings.section_mut("update")["check_on_start"] = json!(auto);
                let _ = sh.settings.save();
            }
            ui.horizontal(|ui| {
                let busy = matches!(sh.update.phase, UpdatePhase::Checking | UpdatePhase::Downloading(_));
                if ui.add_enabled(!busy, egui::Button::new("Zoek naar update")).clicked() {
                    sh.check_update(ui.ctx());
                }
                if let UpdatePhase::Available(info) = &sh.update.phase {
                    let info = info.clone();
                    let b = egui::Button::new(RichText::new("Downloaden en installeren").color(egui::Color32::from_rgb(11, 11, 20)).strong()).fill(p.accent);
                    if ui.add(b).clicked() {
                        sh.install_update(ui.ctx(), info);
                    }
                }
                if ui.button("Terug naar vorige versie").clicked() {
                    let v = nachtwacht_update::Store::default_store().rollback();
                    sh.update.phase = UpdatePhase::Message(match v {
                        Some(v) => format!("Bij de volgende start draait versie {v}."),
                        None => "Bij de volgende start draait de geïnstalleerde versie.".into(),
                    });
                }
            });
            ui.label(RichText::new(sh.update.phase.text()).color(p.muted));
        });
        cols[1].add_space(8.0);
        card(p).show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "RODE MODUS");
            let mut pct = (sh.settings.data["ui"]["red_brightness"].as_f64().unwrap_or(1.0) * 100.0)
                .round() as i32;
            let r = ui.add(egui::Slider::new(&mut pct, 20..=100).suffix(" %").text("Helderheid"));
            if r.changed() {
                sh.settings.section_mut("ui")["red_brightness"] = json!(pct as f64 / 100.0);
            }
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                let _ = sh.settings.save();
            }
            ui.label(RichText::new("Hoe lager, hoe beter je ogen aan het donker gewend blijven. Zet de rode modus aan met Ctrl+R of onderaan de zijbalk.").size(11.5).color(p.muted));
        });
    });
    if changed {
        sh.settings.section_mut("location").clone_from(&json!(loc));
        let _ = sh.settings.save();
        sh.recompute();
    }
}

/// Telescoop, camera en montering. Geeft `true` als iets veranderde dat de planning raakt.
fn equipment_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    use nachtwacht_core::settings::CAMERAS;
    section(ui, p, "UITRUSTING");
    let mut eq = sh.settings.equipment();
    let mut o = sh.settings.optics();
    let (mut ch_eq, mut ch_o) = (false, false);
    let w = ui.available_width() - 150.0;
    egui::Grid::new("uitrusting")
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            ui.label(RichText::new("Telescoop").strong());
            ch_eq |= ui
                .add(egui::TextEdit::singleline(&mut eq.telescope).desired_width(w))
                .changed();
            ui.end_row();
            ui.label("Brandpuntsafstand");
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.focal_length_mm)
                        .speed(1.0)
                        .range(50.0..=5000.0)
                        .suffix(" mm"),
                )
                .on_hover_text("Met reducer of corrector: de afstand die eruit komt")
                .changed();
            ui.end_row();
            ui.label("Opening");
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.aperture_mm)
                        .speed(1.0)
                        .range(20.0..=1000.0)
                        .suffix(" mm"),
                )
                .changed();
            ui.end_row();
            ui.label(RichText::new("Camera").strong());
            ui.horizontal(|ui| {
                ch_eq |= ui
                    .add(egui::TextEdit::singleline(&mut eq.camera).desired_width(w - 110.0))
                    .changed();
                egui::ComboBox::from_id_salt("camera-kies")
                    .selected_text("Kies…")
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for c in CAMERAS {
                            if ui.selectable_label(eq.camera == c.name, c.name).clicked() {
                                eq.camera = c.name.to_string();
                                o.sensor_w_mm = c.sensor_w_mm;
                                o.sensor_h_mm = c.sensor_h_mm;
                                o.pixel_um = c.pixel_um;
                                ch_eq = true;
                                ch_o = true;
                            }
                        }
                    });
            });
            ui.end_row();
            ui.label("Sensor");
            ui.horizontal(|ui| {
                ch_o |= ui
                    .add(
                        egui::DragValue::new(&mut o.sensor_w_mm)
                            .speed(0.1)
                            .range(1.0..=60.0)
                            .max_decimals(2)
                            .suffix(" mm"),
                    )
                    .changed();
                ui.label("×");
                ch_o |= ui
                    .add(
                        egui::DragValue::new(&mut o.sensor_h_mm)
                            .speed(0.1)
                            .range(1.0..=60.0)
                            .max_decimals(2)
                            .suffix(" mm"),
                    )
                    .changed();
            });
            ui.end_row();
            ui.label("Pixelgrootte");
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.pixel_um)
                        .speed(0.01)
                        .range(0.5..=20.0)
                        .max_decimals(2)
                        .suffix(" µm"),
                )
                .changed();
            ui.end_row();
            ui.label(RichText::new("Montering").strong());
            ch_eq |= ui
                .add(egui::TextEdit::singleline(&mut eq.mount).desired_width(w))
                .changed();
            ui.end_row();
        });
    let fov = nachtwacht_core::astro::fov_deg(&o);
    ui.label(
        RichText::new(format!(
            "f/{:.1} · beeldveld {:.2}° × {:.2}° · {:.2}\"/pixel",
            o.focal_length_mm / o.aperture_mm.max(1.0),
            fov.0,
            fov.1,
            nachtwacht_core::astro::pixel_scale(&o)
        ))
        .color(p.accent),
    );
    ui.label(
        RichText::new(
            "Het beeldveld werkt door in Doelen (kader en \"In beeld\") en in de zijbalk.",
        )
        .size(11.5)
        .color(p.muted),
    );
    if ch_eq {
        sh.settings.section_mut("equipment").clone_from(&json!(eq));
    }
    if ch_o {
        sh.settings.section_mut("optics").clone_from(&json!(o));
    }
    if ch_eq || ch_o {
        let _ = sh.settings.save();
    }
    ch_o
}

/// De horizon vanaf je plek. Geeft `true` als hij veranderde.
fn horizon_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    section(ui, p, "HORIZON");
    ui.label(RichText::new("Hoe hoog moet een doel staan om vrij te zijn van muren, daken en bomen? Klik of sleep in de grafiek per richting.").size(11.5).color(p.muted));
    let mut hz = sh.settings.horizon();
    let mut changed = horizon_editor(ui, p, &mut hz, 170.0);
    ui.horizontal(|ui| {
        let id = egui::Id::unique("horizon-alles");
        let mut all: f64 = ui.data(|d| d.get_temp(id)).unwrap_or(20.0);
        if ui
            .button("Overal")
            .on_hover_text("Zet alle richtingen op dezelfde hoogte")
            .clicked()
        {
            hz = (0..16).map(|i| [i as f64 * 22.5, all]).collect();
            changed = true;
        }
        ui.add(egui::DragValue::new(&mut all).range(0.0..=60.0).suffix("°"));
        ui.data_mut(|d| d.insert_temp(id, all));
        if ui
            .button("Importeer NINA-horizon…")
            .on_hover_text("Een .hrz-bestand: per regel azimut en hoogte")
            .clicked()
        {
            if let Some(f) = crate::files::pick_file("", "NINA-horizon", &["hrz", "txt"]) {
                match std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| nachtwacht_core::settings::parse_nina_horizon(&t))
                {
                    Ok(h) => {
                        hz = h;
                        changed = true;
                        ui.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("horizon-msg"),
                                format!("{} punten ingelezen.", hz.len()),
                            )
                        });
                    }
                    Err(e) => ui.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("horizon-msg"),
                            crate::files::friendly("Horizon inlezen", &e),
                        );
                    }),
                }
            }
        }
    });
    if let Some(m) = ui.data(|d| d.get_temp::<String>(egui::Id::unique("horizon-msg"))) {
        ui.label(RichText::new(m).size(11.5).color(p.muted));
    }
    if changed {
        sh.settings.data["horizon"] = json!(hz);
        let _ = sh.settings.save();
    }
    changed
}
