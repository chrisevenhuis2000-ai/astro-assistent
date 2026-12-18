//! Scherm "Checklist": opbouw en afbouw, afvinken per nacht (zelfde opslag als de Python-app).

use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use chrono::Local;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_core::checklist::{night_key, total, ITEMS};
use nachtwacht_i18n::tr;
use serde_json::{json, Map, Value};

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let key = night_key(Local::now());
    let done = {
        let st = &sh.settings.data["checklist"][&key];
        ITEMS
            .iter()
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
                RichText::new(tr!("{done} van {a} klaar", done = done, a = total()))
                    .color(if done == total() {
                        p.good_text
                    } else {
                        p.accent
                    })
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
        for (group, items) in ITEMS {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(nachtwacht_i18n::t(group)).strong().size(15.0));
                for t in items {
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
            ui.add_space(4.0);
        }
    }
    if changed {
        let _ = sh.settings.save();
    }
}
