//! Scherm "NINA": live status van de apparatuur en de belangrijkste knoppen.

use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_core::nina::{describe, Action};

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| page_header(ui, p, "NINA", "Live status via de Advanced API-plugin"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!sh.nina.busy, egui::Button::new("Nu verversen"))
                .clicked()
            {
                sh.refresh_nina(ui.ctx());
            }
            ui.checkbox(&mut sh.nina.auto, "Elke 5 s verversen");
        });
    });
    // automatisch verversen zolang dit scherm open staat
    if sh.nina.auto && !sh.nina.busy && sh.nina.last.is_none_or(|t| t.elapsed().as_secs_f32() > 5.0)
    {
        sh.refresh_nina(ui.ctx());
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));

    match (&sh.nina.status, &sh.nina.error) {
        (_, Some(e)) => {
            ui.label(RichText::new(e).color(p.warning));
        }
        (Some(_), None) => {
            ui.label(
                RichText::new(format!(
                    "Verbonden met NINA · bijgewerkt {}",
                    sh.nina.updated
                ))
                .color(p.good_text),
            );
        }
        _ => {
            ui.label(RichText::new("Nog niet verbonden").color(p.muted));
        }
    }
    ui.add_space(4.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(st) = &sh.nina.status {
            egui::Grid::new("nina-status")
                .num_columns(3)
                .spacing([12.0, 10.0])
                .show(ui, |ui| {
                    for (name, text, ok) in describe(st) {
                        dot(ui, if ok { p.good } else { p.critical });
                        ui.label(RichText::new(name).strong());
                        ui.label(text);
                        ui.end_row();
                    }
                });
        } else {
            ui.label(
                RichText::new("Geen status. Draait NINA met de Advanced API aan?").color(p.muted),
            );
        }
    });
    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, "BEDIENING");
        egui::Grid::new("nina-knoppen")
            .num_columns(2)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                for (i, a) in Action::ALL.iter().enumerate() {
                    let mut b = egui::Button::new(a.label()).min_size(egui::vec2(220.0, 34.0));
                    if *a == Action::SequenceStart {
                        b = egui::Button::new(
                            RichText::new(a.label())
                                .strong()
                                .color(egui::Color32::from_rgb(11, 11, 20)),
                        )
                        .fill(p.accent)
                        .min_size(egui::vec2(220.0, 34.0));
                    }
                    if ui.add(b).clicked() {
                        if a.needs_confirm() {
                            sh.nina.confirm = Some(*a);
                        } else {
                            sh.nina_action(ui.ctx(), *a);
                        }
                    }
                    if i % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
        if !sh.nina.log.is_empty() {
            ui.label(RichText::new(&sh.nina.log).color(p.muted));
        }
    });
    if let Some(a) = sh.nina.confirm {
        let r = egui::Modal::new(egui::Id::unique("nina-bevestig")).show(ui.ctx(), |ui| {
            ui.set_width(320.0);
            ui.label(RichText::new(format!("{}?", a.label())).size(17.0).strong());
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Ja").clicked() {
                    sh.nina.confirm = None;
                    sh.nina_action(ui.ctx(), a);
                }
                if ui.button("Nee").clicked() {
                    sh.nina.confirm = None;
                }
            });
        });
        if r.should_close() {
            sh.nina.confirm = None;
        }
    }
    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, "EENMALIG INSTELLEN");
        ui.label("Open NINA > Plugins > Available, installeer Advanced API, herstart NINA en zet in Plugins > Installed > Advanced API de schakelaar API enabled aan (poort 1888). Draait de app op een andere computer dan NINA, vul dan in Instellingen het IP-adres van de laptop in.");
    });
}
