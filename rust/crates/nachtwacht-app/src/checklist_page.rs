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
            if btn(ui, p, BtnKind::Normal, done > 0, tr!("Alles uitvinken")).clicked() {
                sh.settings.section_mut("checklist")[&key] = json!({});
                let _ = sh.settings.save();
            }
            ui.add_space(12.0);
            let all = done == total;
            let td = egui::Layout::top_down(egui::Align::Min);
            ui.allocate_ui_with_layout(egui::vec2(190.0, 44.0), td, |ui| {
                ui.set_width(190.0);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr!("{done} van {a} klaar", done = done, a = total))
                        .family(crate::theme::semibold())
                        .color(if all { p.good_text } else { p.ink }),
                );
                ui.label(
                    RichText::new(if all {
                        tr!("Alles staat klaar. Heldere nacht!")
                    } else {
                        tr!("Vink af wat je gedaan hebt")
                    })
                    .size(12.0)
                    .color(p.muted),
                );
            });
            progress_ring(ui, p, done as f32 / total.max(1) as f32, all);
        });
    });
    if crate::settings_page::nina_off_notice(ui, p, sh) {
        return;
    }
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
                    // beloning: het moment waarop de groep af raakte (alleen als dat nu gebeurt,
                    // niet als hij bij het openen al af was)
                    let reward = completed_at(ui, (&key, gi), all);
                    let head = ui.horizontal(|ui| {
                        state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
                        ui.label(
                            RichText::new(nachtwacht_i18n::t(group))
                                .family(crate::theme::semibold())
                                .size(15.0)
                                .color(p.ink),
                        );
                        if all {
                            crate::icons::icon(ui, crate::icons::Icon::Check, 15.0, p.good_text)
                                .on_hover_text(tr!("Deze groep is klaar"));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{n_done}/{}", items.len()))
                                    .family(egui::FontFamily::Monospace)
                                    .color(if all { p.good_text } else { p.muted }),
                            );
                            // één ster per punt: wat af is licht op; is alles af, dan tekenen
                            // de lijnen zich één keer tot een sterrenbeeld
                            let lit: Vec<bool> = items
                                .iter()
                                .map(|t| night[*t].as_bool().unwrap_or(false))
                                .collect();
                            constellation(ui, p, gi, &lit, reward);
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

/// Ring bovenaan met hoeveel er al klaar is; groeit zacht mee.
fn progress_ring(ui: &mut Ui, p: &Palette, frac: f32, all: bool) {
    let size = 44.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let f = ui
        .ctx()
        .animate_value_with_time(egui::Id::unique("checklist-ring"), frac, 0.2);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let c = rect.center();
    let r = size / 2.0 - 3.0;
    painter.circle_stroke(c, r, egui::Stroke::new(4.0, p.surface3));
    if f > 0.001 {
        let n = (64.0 * f).ceil().max(2.0) as usize;
        let a0 = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let a = a0 + std::f32::consts::TAU * f * i as f32 / n as f32;
                c + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        let col = if all { p.good } else { p.accent };
        painter.add(egui::Shape::line(pts, egui::Stroke::new(4.0, col)));
    }
    if all {
        crate::icons::paint(
            painter,
            egui::Rect::from_center_size(c, egui::vec2(16.0, 16.0)),
            crate::icons::Icon::Check,
            p.good_text,
        );
    } else {
        painter.text(
            c,
            egui::Align2::CENTER_CENTER,
            format!("{:.0}%", frac * 100.0),
            egui::FontId::monospace(10.5),
            p.ink,
        );
    }
}

/// Wanneer de groep `gi` van deze nacht af raakte (egui-tijd), als dat in deze sessie gebeurde.
/// Was hij bij het eerste beeld al af, dan geen beloning: de sterren staan dan meteen stil.
fn completed_at(ui: &Ui, key: (&str, usize), all: bool) -> Option<f64> {
    let id = egui::Id::unique(("checklist-beloning", key));
    let now = ui.input(|i| i.time);
    ui.data_mut(|d| {
        let (prev, at): (bool, Option<f64>) = d.get_temp(id).unwrap_or((all, None));
        let at = match (prev, all) {
            (false, true) => Some(now),
            (_, false) => None,
            _ => at,
        };
        d.insert_temp(id, (all, at));
        at
    })
}

/// Vaste, licht slingerende plekken voor de sterren van groep `gi` (0..1 in x en y).
fn star_spots(gi: usize, n: usize) -> Vec<egui::Pos2> {
    let mut h = 0x9e37_79b9u32.wrapping_mul(gi as u32 + 7);
    (0..n)
        .map(|i| {
            h ^= h << 13;
            h ^= h >> 17;
            h ^= h << 5;
            let x = if n > 1 {
                i as f32 / (n - 1) as f32
            } else {
                0.5
            };
            let y = 0.15 + 0.7 * (h % 1000) as f32 / 1000.0;
            egui::pos2(x, y)
        })
        .collect()
}

/// Klein sterrenbeeld: één ster per punt van de groep. Afgevinkt = helder; als de hele groep af
/// is, tekenen de lijnen zich één keer (kalm, < 1 s) en blijven daarna stil staan.
fn constellation(ui: &mut Ui, p: &Palette, gi: usize, lit: &[bool], reward: Option<f64>) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(96.0, 24.0), egui::Sense::hover());
    if !ui.is_rect_visible(rect) || lit.is_empty() {
        return;
    }
    let painter = ui.painter_at(rect.expand(4.0));
    let inner = rect.shrink2(egui::vec2(4.0, 2.0));
    let pts: Vec<egui::Pos2> = star_spots(gi, lit.len())
        .into_iter()
        .map(|q| inner.min + egui::vec2(q.x * inner.width(), q.y * inner.height()))
        .collect();
    let all = lit.iter().all(|l| *l);
    // voortgang van het tekenen van de lijnen: 1 = stil en af
    let draw = match reward {
        Some(at) if all && crate::fx::level() != crate::fx::Level::Off => {
            let now = ui.input(|i| i.time);
            let f = crate::fx::fade_progress(now, at, 0.9);
            if f < 1.0 {
                ui.ctx().request_repaint();
            }
            crate::fx::ease_in_out(f)
        }
        _ => 1.0,
    };
    if all {
        let segs = (pts.len() - 1) as f32;
        let upto = draw * segs;
        for (i, w) in pts.windows(2).enumerate() {
            let k = (upto - i as f32).clamp(0.0, 1.0);
            if k <= 0.0 {
                break;
            }
            let end = w[0] + (w[1] - w[0]) * k;
            painter.line_segment(
                [w[0], end],
                egui::Stroke::new(1.0, p.good.gamma_multiply(0.55)),
            );
        }
    }
    for (i, (c, on)) in pts.iter().zip(lit).enumerate() {
        if *on {
            // een ster licht op zodra de lijn hem bereikt (of meteen, buiten de beloning)
            let reached = !all || draw * (pts.len() - 1) as f32 >= i as f32 - 0.01;
            let col = if all && reached { p.good_text } else { p.ink };
            if all && reached {
                painter.circle_filled(*c, 4.0, col.gamma_multiply(0.18));
            }
            painter.circle_filled(*c, 1.9, col);
        } else {
            painter.circle_filled(*c, 1.6, p.faint);
        }
    }
}
