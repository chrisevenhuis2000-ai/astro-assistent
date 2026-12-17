//! Scherm "Doelen": alle doelen gesorteerd op bruikbare uren, met hoogtecurve en beeldveld.

use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use nachtwacht_core::astro::{fov_deg, pixel_scale, TargetPlan};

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
    if let Some(m) = &sh.target_msg {
        ui.label(RichText::new(m).color(p.muted));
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
                    ui.label(RichText::new(format!("NINA flipt rond {}: laat de kabels genoeg speling.", local(tr))).color(p.muted));
                }
            });
        });
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), td, |ui| {
            card(p).show(ui, |ui| {
                section(ui, p, "IN JE 6D (SCHEMATISCH)");
                fov_preview(ui, p, &plan, fov, h - 70.0);
                ui.label(RichText::new("Echte hemelbeelden en het verslepen van de uitsnede komen in de volgende stap.").size(11.5).color(p.muted));
            });
        });
    });
}
