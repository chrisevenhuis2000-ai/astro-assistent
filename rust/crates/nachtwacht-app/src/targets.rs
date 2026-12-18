//! Scherm "Doelen": alle doelen gesorteerd op bruikbare uren, met hoogtecurve en beeldveld.

use crate::skyview::{self, Entry};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use nachtwacht_core::astro::{fov_deg, pixel_scale, TargetPlan};
use nachtwacht_core::sky::{dec_str, deproject, ra_str};
use nachtwacht_core::skyimages as sky;
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Usable,
    Name,
    Flip,
    MaxAlt,
    Moon,
    Fill,
}

pub fn fill_text(f: f64) -> String {
    if f > 1.0 {
        "te groot".into()
    } else if f < 0.15 {
        "klein".into()
    } else {
        format!("{:.0}%", f * 100.0)
    }
}

fn sort(plans: &mut [TargetPlan], key: SortKey, desc: bool) {
    plans.sort_by(|a, b| {
        let o = match key {
            SortKey::Usable => a
                .usable_hours
                .total_cmp(&b.usable_hours)
                .then(a.max_alt.total_cmp(&b.max_alt)),
            SortKey::Name => b.target.name.cmp(&a.target.name),
            SortKey::Flip => b.transit.cmp(&a.transit),
            SortKey::MaxAlt => a.max_alt.total_cmp(&b.max_alt),
            SortKey::Moon => a.moon_sep.total_cmp(&b.moon_sep),
            SortKey::Fill => a.fov_fill.total_cmp(&b.fov_fill),
        };
        if desc {
            o.reverse()
        } else {
            o
        }
    });
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let optics = sh.settings.optics();
    let fov = fov_deg(&optics);
    let mut send = false;
    sh.prefetch_sky(ui.ctx());
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                "Doelen",
                &format!(
                    "Beeldveld {:.2}° × {:.2}° · {:.2}\"/pixel · bruikbaar = in het donker en boven je balkonhorizon",
                    fov.0,
                    fov.1,
                    pixel_scale(&optics)
                ),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let b = egui::Button::new(RichText::new("Zet in NINA-sequence").strong().color(egui::Color32::from_rgb(11, 11, 20))).fill(p.accent);
            send = ui.add(b).on_hover_text("Zet het gekozen doel (met je uitsnede) in de eerste target-container van de geladen sequence").clicked();
        });
    });
    if send {
        sh.target_confirm = sh.selected.clone();
    }
    if let Some(m) = &sh.target_msg {
        ui.label(RichText::new(m).color(p.muted));
    }
    if let Some(name) = sh.target_confirm.clone() {
        let mut go = false;
        let r = egui::Modal::new(egui::Id::unique("doel-naar-nina")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(
                RichText::new(format!("{name} naar NINA sturen?"))
                    .size(17.0)
                    .strong(),
            );
            ui.add_space(6.0);
            ui.label(
                "Het doel komt in de eerste target-container van de sequence die nu in NINA \
                 geladen is. Wat daar staat, wordt vervangen.",
            );
            if !sh.settings.data["framing"][&name].is_null() {
                ui.label(RichText::new("Met jouw uitsnede en draaiing.").color(p.muted));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let b = egui::Button::new(
                    RichText::new("Versturen")
                        .strong()
                        .color(egui::Color32::from_rgb(11, 11, 20)),
                )
                .fill(p.accent);
                if ui.add(b).clicked() {
                    go = true;
                }
                if ui.button("Annuleren").clicked() {
                    sh.target_confirm = None;
                }
            });
        });
        if r.should_close() {
            sh.target_confirm = None;
        }
        if go {
            sh.target_confirm = None;
            if let Some(t) = nachtwacht_core::catalog::targets()
                .iter()
                .find(|t| t.name == name)
            {
                sh.send_target(ui.ctx(), t);
            }
        }
    }
    let (key, desc) = (sh.sort_key, sh.sort_desc);
    sort(&mut sh.plans, key, desc);
    if sh.selected.is_none() {
        sh.selected = sh.plans.first().map(|p| p.target.name.clone());
    }

    let avail_h = ui.available_height();
    card(p).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        let mut clicked: Option<String> = None;
        let mut new_sort: Option<SortKey> = None;
        TableBuilder::new(ui)
            .striped(true)
            .sense(egui::Sense::click())
            .min_scrolled_height(0.0)
            .max_scroll_height((avail_h * 0.36).max(160.0))
            .column(Column::remainder().at_least(220.0))
            .columns(Column::remainder(), 7)
            .header(28.0, |mut h| {
                for (t, k) in [
                    ("Doel", Some(SortKey::Name)),
                    ("Soort", None),
                    ("Bruikbaar", Some(SortKey::Usable)),
                    ("Venster", None),
                    ("Meridian flip", Some(SortKey::Flip)),
                    ("Max hoogte", Some(SortKey::MaxAlt)),
                    ("Maan-afstand", Some(SortKey::Moon)),
                    ("In beeld", Some(SortKey::Fill)),
                ] {
                    h.col(|ui| {
                        let r = ui.add(
                            egui::Label::new(RichText::new(t).size(11.5).strong().color(p.muted))
                                .sense(egui::Sense::click()),
                        );
                        if k == Some(key) {
                            // pijltje voor de sorteerrichting
                            let c = egui::pos2(r.rect.right() + 9.0, r.rect.center().y);
                            let d = if desc { 1.0 } else { -1.0 };
                            let tri = vec![
                                c + egui::vec2(-4.0, -3.0 * d),
                                c + egui::vec2(4.0, -3.0 * d),
                                c + egui::vec2(0.0, 3.0 * d),
                            ];
                            ui.painter().add(egui::Shape::convex_polygon(
                                tri,
                                p.accent,
                                egui::Stroke::NONE,
                            ));
                        }
                        let r = r.on_hover_text("Klik om te sorteren");
                        if r.clicked() {
                            new_sort = k;
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, sh.plans.len(), |mut row| {
                    let pl = &sh.plans[row.index()];
                    let sel = sh.selected.as_deref() == Some(pl.target.name.as_str());
                    row.set_selected(sel);
                    row.col(|ui| {
                        ui.label(pl.target.label());
                    });
                    row.col(|ui| {
                        ui.label(&pl.target.kind);
                    });
                    row.col(|ui| {
                        let c = if pl.usable_hours >= 3.0 {
                            p.good_text
                        } else if pl.usable_hours > 0.0 {
                            p.warning
                        } else {
                            p.faint
                        };
                        ui.label(RichText::new(format!("{:.1} u", pl.usable_hours)).color(c));
                    });
                    row.col(|ui| {
                        ui.label(match (pl.usable_from, pl.usable_to) {
                            (Some(a), Some(b)) => format!("{} – {}", local(a), local(b)),
                            _ => "–".into(),
                        });
                    });
                    row.col(|ui| {
                        ui.label(local_opt(pl.transit));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}°", pl.max_alt));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}°", pl.moon_sep));
                    });
                    row.col(|ui| {
                        ui.label(fill_text(pl.fov_fill));
                    });
                    if row.response().clicked() {
                        clicked = Some(pl.target.name.clone());
                    }
                });
            });
        if let Some(c) = clicked {
            sh.selected = Some(c);
        }
        if let Some(k) = new_sort {
            if k == sh.sort_key {
                sh.sort_desc = !sh.sort_desc;
            } else {
                sh.sort_key = k;
                sh.sort_desc = k != SortKey::Name;
            }
        }
    });

    let Some(plan) = sh
        .plans
        .iter()
        .find(|x| Some(&x.target.name) == sh.selected.as_ref())
        .cloned()
    else {
        return;
    };
    ui.add_space(6.0);
    let t = &plan.target;
    ui.columns(4, |cols| {
        let kind = if t.common.is_empty() {
            t.kind.clone()
        } else {
            format!("{} · {}", t.common, t.kind)
        };
        kpi(
            &mut cols[0],
            p,
            "DOEL",
            &t.name,
            &format!("{kind} · mag. {:.1}", t.mag),
            None,
        );
        let dot = if plan.usable_hours >= 3.0 {
            p.good
        } else if plan.usable_hours > 0.0 {
            p.warning
        } else {
            p.critical
        };
        let win = match (plan.usable_from, plan.usable_to) {
            (Some(a), Some(b)) => format!("{} – {}", local(a), local(b)),
            _ => "Niet in het donker boven je horizon".into(),
        };
        kpi(
            &mut cols[1],
            p,
            "BRUIKBAAR",
            &format!("{:.1} uur", plan.usable_hours),
            &win,
            Some(dot),
        );
        kpi(
            &mut cols[2],
            p,
            "MERIDIAN FLIP",
            &local_opt(plan.transit),
            &format!("Hoogste punt {:.0}°", plan.max_alt),
            None,
        );
        kpi(
            &mut cols[3],
            p,
            "IN BEELD",
            &format!("{}' × {}'", t.size_w, t.size_h),
            &format!(
                "Vult {} van {:.1}° × {:.1}°",
                fill_text(plan.fov_fill),
                fov.0,
                fov.1
            ),
            None,
        );
    });
    ui.add_space(6.0);
    let n = sh.night.clone();
    let horizon = sh.settings.horizon();
    let h = (ui.available_height() - 40.0).max(260.0);
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(w * 0.62 - 6.0, h), td, |ui| {
            card(p).show(ui, |ui| {
                section(ui, p, "HOOGTE DOOR DE NACHT");
                altitude_chart(ui, p, &n, &plan, &horizon, h - 70.0);
                if let Some(tr) = plan.transit.filter(|x| *x >= n.sunset && *x <= n.sunrise) {
                    ui.label(
                        RichText::new(format!(
                            "NINA flipt rond {}: laat de kabels genoeg speling.",
                            local(tr)
                        ))
                        .color(p.muted),
                    );
                }
            });
        });
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), td, |ui| {
            card(p).show(ui, |ui| sky_card(ui, p, sh, &plan, fov, h - 40.0));
        });
    });
}

/// Bewaarde uitsnede (xi, eta, draaiing) van een doel, in graden.
pub fn framing(sh: &Shared, name: &str) -> (f64, f64, f64) {
    let fr = &sh.settings.data["framing"][name];
    (
        fr[0].as_f64().unwrap_or(0.0),
        fr[1].as_f64().unwrap_or(0.0),
        fr[2].as_f64().unwrap_or(0.0),
    )
}

fn set_framing(sh: &mut Shared, name: &str, (xi, eta, rot): (f64, f64, f64), save: bool) {
    let fr = sh.settings.section_mut("framing");
    if let Some(obj) = fr.as_object_mut() {
        if xi.abs() < 1e-4 && eta.abs() < 1e-4 && rot.abs() < 0.5 {
            obj.remove(name);
        } else {
            let r = |v: f64, n: f64| (v * n).round() / n;
            obj.insert(
                name.to_string(),
                json!([r(xi, 1e5), r(eta, 1e5), r(rot, 10.0)]),
            );
        }
    }
    if save {
        let _ = sh.settings.save();
    }
}

/// Kaart met het hemelbeeld: survey-opname met je 6D-kader of de foto van Wikipedia.
fn sky_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, plan: &TargetPlan, fov: (f64, f64), h: f32) {
    let t = &plan.target;
    let (mut xi, mut eta, mut rot) = framing(sh, &t.name);
    let mut new_framing: Option<((f64, f64, f64), bool)> = None;
    ui.horizontal(|ui| {
        for (i, name, tip) in [
            (
                0u8,
                "In je camera",
                "Survey-opname met het kader van je camera erop",
            ),
            (
                1u8,
                "Foto",
                "De foto uit het Wikipedia-artikel over dit object",
            ),
        ] {
            if ui
                .add(egui::Button::new(name).selected(sh.img_mode == i))
                .on_hover_text(tip)
                .clicked()
            {
                sh.img_mode = i;
            }
        }
    });
    if sh.img_mode == 0 {
        ui.horizontal(|ui| {
            let mut survey = sh.survey_key();
            let before = survey.clone();
            egui::ComboBox::from_id_salt("survey")
                .selected_text(sky::survey_name(&survey))
                .show_ui(ui, |ui| {
                    for k in ["dss", "panstarrs"] {
                        ui.selectable_value(&mut survey, k.to_string(), sky::survey_name(k));
                    }
                })
                .response
                .on_hover_text(
                    "DSS2 werkt overal; Pan-STARRS is scherper maar alleen boven declinatie -30°",
                );
            if survey != before {
                sh.settings.section_mut("sky")["survey"] = json!(survey);
                let _ = sh.settings.save();
            }
            let r = ui
                .add(
                    egui::DragValue::new(&mut rot)
                        .range(-180.0..=180.0)
                        .speed(0.5)
                        .max_decimals(0)
                        .suffix("°"),
                )
                .on_hover_text(
                    "Draaiing van de camera (positiehoek, tegen de klok in vanaf noord)",
                );
            if r.changed() {
                new_framing = Some(((xi, eta, rot), false));
            }
            if r.drag_stopped() || r.lost_focus() {
                new_framing = Some(((xi, eta, rot), true));
            }
            if ui
                .button("Midden")
                .on_hover_text("Kader terug op het object, zonder draaiing")
                .clicked()
            {
                new_framing = Some(((0.0, 0.0, 0.0), true));
            }
        });
    }
    let ctx = ui.ctx().clone();
    let key = if sh.img_mode == 0 {
        let (s, ra, dec, f) = sky::target_survey_args(
            &sh.survey_key(),
            t.ra_h * 15.0,
            t.dec_d,
            t.size_w,
            t.size_h,
            fov.0,
        );
        let key = format!("survey:{s}:{ra:.5}:{dec:.5}:{f}");
        sh.request_sky(&ctx, &key, skyview::survey_job(s, ra, dec, f, 900, 600));
        key
    } else {
        let key = format!("wiki:{}", t.name);
        sh.request_sky(&ctx, &key, skyview::wiki_job(t.name.clone()));
        key
    };
    let img_h = (h - 125.0).max(200.0);
    let mut ready = false;
    match sh.sky.images.get(&key) {
        Some(Entry::Ready(r)) => {
            ready = true;
            let frame = (sh.img_mode == 0).then_some(fov);
            let edit = skyview::image_panel(ui, p, r, frame, (xi, eta, rot), img_h);
            if let Some(f) = edit.changed {
                new_framing = Some((f, edit.commit));
            } else if edit.commit {
                new_framing = Some(((xi, eta, rot), true));
            }
            skyview::credit(ui, p, r);
        }
        Some(Entry::Failed(e)) => {
            let e = e.clone();
            if sh.img_mode == 0 {
                fov_preview(ui, p, plan, fov, img_h);
            }
            ui.label(
                RichText::new(format!("Geen beeld: {e}"))
                    .size(11.5)
                    .color(p.warning),
            );
        }
        _ => {
            let (r, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), img_h),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(r, egui::CornerRadius::same(10), p.night);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                format!("{} wordt opgehaald…", t.name),
                egui::FontId::proportional(14.0),
                p.muted,
            );
        }
    }
    if let Some((f, save)) = new_framing {
        (xi, eta, rot) = f;
        set_framing(sh, &t.name, f, save);
    }
    if sh.img_mode == 0 && ready {
        let moved = !sh.settings.data["framing"][&t.name].is_null();
        let (ra, dec) = deproject(t.ra_h * 15.0, t.dec_d, xi, eta);
        let head = if moved {
            format!(
                "Kadermidden {}, {} · draaiing {rot:+.0}°. ",
                ra_str(ra),
                dec_str(dec)
            )
        } else {
            "Kader staat midden op het object. ".into()
        };
        ui.label(
            RichText::new(format!(
                "{head}Sleep het kader, draai met het muiswiel (Shift = 5°), dubbelklik = terug."
            ))
            .size(11.5)
            .color(p.muted),
        );
    }
}
