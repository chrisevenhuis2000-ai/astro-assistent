//! Scherm "Checklist": opbouw en afbouw, afvinken per nacht (zelfde opslag als de Python-app).

use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use chrono::Local;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_core::checklist::{items as list_for, night_key, total_for};
use nachtwacht_i18n::tr;
use serde_json::{json, Map, Value};

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let key = night_key(Local::now());
    // zonder NINA-koppeling: de lijst voor je eigen aansturing
    let nina = sh.settings.nina_enabled();
    let list = list_for(nina);
    let total = total_for(nina);
    let done = {
        let st = &sh.settings.data["checklist"][&key];
        list.iter()
            .flat_map(|g| g.1.iter())
            .filter(|t| st[**t].as_bool().unwrap_or(false))
            .count()
    };
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                tr!("Checklist"),
                &tr!(
                    "Voor de nacht van {key} · wordt per nacht bewaard",
                    key = key
                ),
            )
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr!("Alles uitvinken")).clicked() {
                sh.settings.section_mut("checklist")[&key] = json!({});
                let _ = sh.settings.save();
            }
            ui.label(
                RichText::new(tr!("{done} van {a} klaar", done = done, a = total))
                    .color(if done == total { p.good_text } else { p.accent })
                    .strong(),
            );
        });
    });
    let mut changed = false;
    {
        let store = sh.settings.section_mut("checklist");
        if !store.is_object() {
            *store = Value::Object(Map::new());
        }
        let obj = store.as_object_mut().unwrap();
        // alleen de laatste 10 nachten bewaren
        let mut keys: Vec<String> = obj.keys().cloned().collect();
        keys.sort();
        if keys.len() > 10 {
            for k in &keys[..keys.len() - 10] {
                if *k != key {
                    obj.remove(k);
                }
            }
        }
        let night = obj.entry(key.clone()).or_insert_with(|| json!({}));
        // twee kolommen; een groep die af is klapt dicht
        ui.columns(2, |cols| {
            for (gi, (group, items)) in list.iter().enumerate() {
                let ui = &mut cols[if gi < 2 { 0 } else { 1 }];
                let n_done = items
                    .iter()
                    .filter(|t| night[**t].as_bool().unwrap_or(false))
                    .count();
                let all = n_done == items.len();
                card(p).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let id = egui::Id::unique(("checklist-groep", gi, all));
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            id,
                            !all,
                        );
                    let head = ui.horizontal(|ui| {
                        state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
                        ui.label(RichText::new(nachtwacht_i18n::t(group)).strong().size(15.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{n_done}/{}", items.len()))
                                    .family(egui::FontFamily::Monospace)
                                    .color(if all { p.good_text } else { p.muted }),
                            );
                            // voortgangsbalkje, groeit zacht mee
                            let f = ui.ctx().animate_value_with_time(
                                id.with("f"),
                                n_done as f32 / items.len() as f32,
                                0.3,
                            );
                            let (r, _) =
                                ui.allocate_exact_size(egui::vec2(70.0, 4.0), egui::Sense::hover());
                            ui.painter().rect_filled(r, 2.0, p.surface3);
                            ui.painter().rect_filled(
                                egui::Rect::from_min_size(
                                    r.min,
                                    egui::vec2(r.width() * f, r.height()),
                                ),
                                2.0,
                                if all { p.good } else { p.accent },
                            );
                        });
                    });
                    if head.response.interact(egui::Sense::click()).clicked() {
                        state.toggle(ui);
                    }
                    state.show_body_unindented(ui, |ui| {
                        for t in items.iter() {
                            let mut on = night[*t].as_bool().unwrap_or(false);
                            // het standaardlettertype heeft geen ′; de opgeslagen sleutel blijft gelijk aan de Python-app
                            let shown = nachtwacht_i18n::t(t).replace('′', "'");
                            let text = if on {
                                RichText::new(shown).color(p.muted)
                            } else {
                                RichText::new(shown)
                            };
                            if check(ui, p, &mut on, text).changed() {
                                night[*t] = json!(on);
                                changed = true;
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });
    }
    if changed {
        let _ = sh.settings.save();
    }
}
