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
            ui.label(RichText::new("De balkonhorizon en de optiek stel je voorlopig in de Python-versie in; ze worden hier gewoon gebruikt.").size(11.5).color(p.muted));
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
