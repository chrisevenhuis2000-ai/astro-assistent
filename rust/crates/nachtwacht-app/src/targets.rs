//! Scherm "Doelen": doelen met een score voor vannacht, zoeken in ruim 4000 objecten,
//! eigen doelen, een nachtplan met meerdere doelen, hoogtecurve en beeldveld.

use crate::skyview::{self, Entry};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use nachtwacht_core::astro::{fov_deg, pixel_scale, TargetPlan};
use nachtwacht_core::catalog::{self, Found, Target};
use nachtwacht_core::plan;
use nachtwacht_core::sky::{dec_str, deproject, ra_str};
use nachtwacht_core::skyimages as sky;
use nachtwacht_i18n::tr;
use serde_json::json;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Score,
    Usable,
    Name,
    Flip,
    MaxAlt,
    Moon,
    Fill,
}

pub fn fill_text(f: f64) -> String {
    if f > 1.0 {
        tr!("te groot").into()
    } else if f < 0.15 {
        tr!("klein").into()
    } else {
        format!("{:.0}%", f * 100.0)
    }
}

/// Invoer van het venster "Eigen doel".
#[derive(Debug, Clone, Default)]
pub struct AddForm {
    pub name: String,
    pub ra: String,
    pub dec: String,
    pub size_w: f64,
    pub size_h: f64,
    pub kind: String,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct TargetsUi {
    pub query: String,
    /// Zoekresultaten voor `query` (zoeken kost even tijd, dus bewaard).
    pub hits: (String, Vec<Found>),
    pub add: Option<AddForm>,
    pub plan_confirm: bool,
}

/// Antwoord van het online opzoeken.
pub fn resolved(sh: &mut Shared, name: String, r: Result<(f64, f64), String>) {
    let Some(f) = sh.tg.add.as_mut().filter(|f| f.name.trim() == name) else {
        return;
    };
    f.busy = false;
    match r {
        Ok((ra, dec)) => {
            f.ra = nachtwacht_core::sky::ra_str(ra * 15.0);
            f.dec = nachtwacht_core::sky::dec_str(dec);
            f.error = None;
        }
        Err(e) => f.error = Some(crate::files::friendly(tr!("Opzoeken"), &e)),
    }
}

fn is_own(sh: &Shared, name: &str) -> bool {
    !catalog::targets().iter().any(|t| t.name == name)
        && sh.plans.iter().any(|p| p.target.name == name)
}

fn add_own(sh: &mut Shared, t: Target) {
    let mut own = sh.settings.own_targets();
    own.retain(|o| o.name != t.name);
    let name = t.name.clone();
    own.push(t);
    sh.settings.set_own_targets(&own);
    let _ = sh.settings.save();
    sh.recompute();
    sh.selected = Some(name);
    sh.tg.query.clear();
}

fn remove_own(sh: &mut Shared, name: &str) {
    let mut own = sh.settings.own_targets();
    own.retain(|o| o.name != name);
    sh.settings.set_own_targets(&own);
    let mut pl = sh.settings.night_plan();
    pl.retain(|n| n != name);
    sh.settings.set_night_plan(&pl);
    let _ = sh.settings.save();
    sh.recompute();
    sh.selected = None;
}

fn sort(plans: &mut [TargetPlan], key: SortKey, desc: bool, n: &nachtwacht_core::astro::Night) {
    plans.sort_by(|a, b| {
        let o = match key {
            SortKey::Score => plan::score(a, n)
                .total_cmp(&plan::score(b, n))
                .then(a.usable_hours.total_cmp(&b.usable_hours)),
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
            ui.set_max_width((ui.available_width() - 260.0).max(300.0));
            page_header(
                ui,
                p,
                tr!("Doelen"),
                &tr!("Beeldveld {a}° × {a2}° · {a3}\"/pixel · bruikbaar = in het donker en boven je balkonhorizon", a = format!("{:.2}", fov.0), a2 = format!("{:.2}", fov.1), a3 = format!("{:.2}", pixel_scale(&optics))),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // alleen met de NINA-koppeling aan
            if sh.settings.nina_enabled() {
                let on = sh.selected.is_some();
                send = btn(ui, p, BtnKind::Primary, on, tr!("Zet in NINA-sequence")).on_hover_text(tr!("Zet het gekozen doel (met je uitsnede) in de eerste target-container van de geladen sequence")).clicked();
            }
            let sel = sh.selected.clone();
            let ready = sh.devices.connected(nachtwacht_devices::DeviceKind::Mount)
                && sh.devices.connected(nachtwacht_devices::DeviceKind::Camera);
            if btn(ui, p, BtnKind::Normal, sel.is_some() && ready, tr!("Richten en centreren…"))
                .on_hover_text(tr!("Met je eigen montering en camera: richten, oplossen en bijsturen tot het doel in het midden staat"))
                .on_disabled_hover_text(tr!("Kies een doel en verbind montering en camera op het tabblad Apparatuur"))
                .clicked()
            {
                if let Some(pl) = sel.and_then(|n| sh.plans.iter().find(|p| p.target.name == n)) {
                    let t = &pl.target;
                    sh.devices.mount.set_target(t.name.clone(), t.ra_h, t.dec_d);
                    sh.devices.mount.confirm = Some(crate::devices::confirm_centre(t.name.clone(), t.ra_h, t.dec_d));
                    sh.goto = Some(crate::Page::Devices);
                }
            }
            if btn(ui, p, BtnKind::Normal, sh.selected.is_some(), tr!("Kadreren"))
                .on_hover_text(tr!("Het beeldveld van je camera op de sterrenkaart: verslepen, draaien, mozaïek"))
                .clicked()
            {
                if let Some(n) = sh.selected.clone() {
                    sh.framing_open(&n);
                }
            }
        });
    });
    if send {
        sh.target_confirm = sh.selected.clone();
    }
    if let Some(m) = &sh.target_msg {
        ui.label(RichText::new(m).color(p.muted));
    }
    toolbar(ui, p, sh);
    add_dialog(ui, p, sh);
    if let Some(name) = sh.target_confirm.clone() {
        let mut go = false;
        let r = egui::Modal::new(egui::Id::unique("doel-naar-nina")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(
                RichText::new(tr!("{name} naar NINA sturen?", name = name))
                    .size(17.0)
                    .strong(),
            );
            ui.add_space(6.0);
            ui.label(tr!(
                "Het doel komt in de eerste target-container van de sequence die nu in NINA \
                 geladen is. Wat daar staat, wordt vervangen."
            ));
            if !sh.settings.data["framing"][&name].is_null() {
                ui.label(RichText::new(tr!("Met jouw uitsnede en draaiing.")).color(p.muted));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary(ui, p, tr!("Versturen")).clicked() {
                    go = true;
                }
                if normal(ui, p, tr!("Annuleren")).clicked() {
                    sh.target_confirm = None;
                }
            });
        });
        if r.should_close() {
            sh.target_confirm = None;
        }
        if go {
            sh.target_confirm = None;
            if let Some(t) = sh
                .plans
                .iter()
                .find(|x| x.target.name == name)
                .map(|x| x.target.clone())
            {
                sh.send_target(ui.ctx(), &t);
            }
        }
    }
    let (key, desc) = (sh.sort_key, sh.sort_desc);
    let night = sh.night.clone();
    sort(&mut sh.plans, key, desc, &night);
    if sh.selected.is_none() {
        sh.selected = sh.plans.first().map(|p| p.target.name.clone());
    }
    // zoekterm filtert de tabel; treffers buiten de tabel staan eronder
    let q = sh.tg.query.trim().to_lowercase();
    let qn = catalog::norm(&q);
    let rows: Vec<usize> = (0..sh.plans.len())
        .filter(|i| {
            let t = &sh.plans[*i].target;
            q.is_empty()
                || catalog::norm(&t.name).starts_with(&qn)
                || t.label().to_lowercase().contains(&q)
                || t.kind.to_lowercase().contains(&q)
                || nachtwacht_i18n::t_dyn(&t.kind).to_lowercase().contains(&q)
        })
        .collect();
    if !q.is_empty()
        && !rows
            .iter()
            .any(|i| Some(&sh.plans[*i].target.name) == sh.selected.as_ref())
    {
        sh.selected = rows.first().map(|i| sh.plans[*i].target.name.clone());
    }
    let mut in_plan = sh.settings.night_plan();
    let mut plan_changed = false;

    let avail_h = ui.available_height();
    card(p).inner_margin(egui::Margin::same(6)).show(ui, |ui| {
        let mut clicked: Option<String> = None;
        let mut new_sort: Option<SortKey> = None;
        // gekozen rij: rustig vlak met gewone tekst (accent op accent leest slecht)
        ui.visuals_mut().selection.bg_fill = p.accent_soft;
        ui.visuals_mut().selection.stroke.color = p.ink;
        // in een smal venster vervalt het hoogtelijntje; dezelfde grafiek staat groot eronder
        let wide = ui.available_width() > 960.0;
        let mut table = TableBuilder::new(ui)
            .striped(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .sense(egui::Sense::click())
            .min_scrolled_height(0.0)
            .max_scroll_height((avail_h * 0.36).max(160.0))
            .column(Column::exact(44.0))
            .column(
                Column::remainder()
                    .at_least(if wide { 190.0 } else { 150.0 })
                    .clip(true),
            )
            .column(Column::remainder());
        if wide {
            table = table.column(Column::exact(92.0));
        }
        table
            .columns(Column::remainder(), 6)
            .header(28.0, |mut h| {
                h.col(|ui| {
                    ui.label(
                        RichText::new(tr!("Plan"))
                            .size(11.5)
                            .strong()
                            .color(p.muted),
                    )
                    .on_hover_text(tr!("Vink doelen aan voor het nachtplan"));
                });
                for (t, k) in [
                    (tr!("Doel"), Some(SortKey::Name)),
                    (tr!("Score"), Some(SortKey::Score)),
                    (tr!("Hoogte"), None),
                    (tr!("Bruikbaar"), Some(SortKey::Usable)),
                    (tr!("Venster"), None),
                    (tr!("Meridian flip"), Some(SortKey::Flip)),
                    (tr!("Max hoogte"), Some(SortKey::MaxAlt)),
                    (tr!("Maan-afstand"), Some(SortKey::Moon)),
                    (tr!("In beeld"), Some(SortKey::Fill)),
                ]
                .into_iter()
                .filter(|(t, _)| wide || *t != tr!("Hoogte"))
                {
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
                        let r = if k.is_some() {
                            r.on_hover_text(tr!("Klik om te sorteren"))
                        } else {
                            r
                        };
                        if r.clicked() && k.is_some() {
                            new_sort = k;
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(28.0, rows.len(), |mut row| {
                    let pl = &sh.plans[rows[row.index()]];
                    let sel = sh.selected.as_deref() == Some(pl.target.name.as_str());
                    row.set_selected(sel);
                    row.col(|ui| {
                        let mut on = in_plan.contains(&pl.target.name);
                        if check(ui, p, &mut on, "").changed() {
                            if on {
                                in_plan.push(pl.target.name.clone());
                            } else {
                                in_plan.retain(|n| *n != pl.target.name);
                            }
                            plan_changed = true;
                        }
                    });
                    row.col(|ui| {
                        let own = !catalog::targets().iter().any(|t| t.name == pl.target.name);
                        let name = pl.target.label();
                        ui.add(egui::Label::new(name.as_str()).truncate().selectable(false));
                        if own {
                            ui.label(RichText::new("eigen").size(10.5).color(p.muted));
                        }
                    });
                    row.col(|ui| {
                        let sc = plan::score(pl, &night);
                        let (c, word) = crate::theme::status(p, sc);
                        score_bar(ui, p, sc, c).on_hover_text(tr!(
                            "{word}: bruikbare uren, hoogte, maan en beeldvulling samen",
                            word = word
                        ));
                    });
                    if wide {
                        row.col(|ui| altitude_spark(ui, p, &night, pl));
                    }
                    row.col(|ui| {
                        let c = if pl.usable_hours >= 3.0 {
                            p.good_text
                        } else if pl.usable_hours > 0.0 {
                            p.warning
                        } else {
                            p.faint
                        };
                        ui.label(
                            RichText::new(tr!("{a} u", a = format!("{:.1}", pl.usable_hours)))
                                .color(c),
                        );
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
        if rows.is_empty() {
            ui.label(
                RichText::new(tr!("Geen doel in je lijst past bij de zoekterm.")).color(p.muted),
            );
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
    if plan_changed {
        sh.settings.set_night_plan(&in_plan);
        let _ = sh.settings.save();
    }
    if !q.is_empty() {
        search_hits(ui, p, sh);
    }
    plan_card(ui, p, sh);

    let Some(plan) = sh
        .plans
        .iter()
        .find(|x| Some(&x.target.name) == sh.selected.as_ref())
        .cloned()
    else {
        return;
    };
    if is_own(sh, &plan.target.name) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr!("{a} is een eigen doel.", a = plan.target.name)).color(p.muted),
            );
            if crate::widgets::compact(ui, tr!("Verwijderen uit mijn doelen")).clicked() {
                remove_own(sh, &plan.target.name);
            }
        });
        if sh.selected.is_none() {
            return;
        }
    }
    // het detailgebied hoort bij de gekozen rij: kort invagen als je een ander doel kiest
    ui.scope(|ui| detail(ui, p, sh, &plan, fov));
}

/// Kerncijfers, hoogtegrafiek en hemelbeeld van het gekozen doel.
fn detail(ui: &mut Ui, p: &Palette, sh: &mut Shared, plan: &TargetPlan, fov: (f64, f64)) {
    crate::fx::fade_in(ui, egui::Id::unique(("doel-detail", &plan.target.name)));
    ui.add_space(6.0);
    let t = &plan.target;
    ui.columns(4, |cols| {
        let kind = if t.common.is_empty() {
            nachtwacht_i18n::t_dyn(&t.kind).to_string()
        } else {
            format!(
                "{} · {}",
                nachtwacht_i18n::t_dyn(&t.common),
                nachtwacht_i18n::t_dyn(&t.kind)
            )
        };
        kpi(
            &mut cols[0],
            p,
            tr!("DOEL"),
            &t.name,
            &if t.mag < 90.0 {
                tr!(
                    "{kind} · mag. {a}",
                    kind = kind,
                    a = format!("{:.1}", t.mag)
                )
            } else {
                kind.clone()
            },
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
            _ => tr!("Niet in het donker boven je horizon").into(),
        };
        kpi(
            &mut cols[1],
            p,
            tr!("BRUIKBAAR"),
            &tr!("{a} u", a = format!("{:.1}", plan.usable_hours)),
            &win,
            Some(dot),
        );
        kpi(
            &mut cols[2],
            p,
            tr!("MERIDIAN FLIP"),
            &local_opt(plan.transit),
            &tr!("Hoogste punt {a}°", a = format!("{:.0}", plan.max_alt)),
            None,
        );
        kpi(
            &mut cols[3],
            p,
            tr!("IN BEELD"),
            &format!("{}' × {}'", t.size_w, t.size_h),
            &tr!(
                "Vult {a} van {a2}° × {a3}°",
                a = fill_text(plan.fov_fill),
                a2 = format!("{:.1}", fov.0),
                a3 = format!("{:.1}", fov.1)
            ),
            None,
        );
    });
    ui.add_space(6.0);
    let n = sh.night.clone();
    let horizon = sh.settings.horizon();
    let h = (ui.available_height() - 40.0).max(260.0);
    let nina_on = sh.settings.nina_enabled();
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(w * 0.62 - 6.0, h), td, |ui| {
            card(p).show(ui, |ui| {
                section(ui, p, tr!("HOOGTE DOOR DE NACHT"));
                altitude_chart(ui, p, &n, plan, &horizon, h - 70.0);
                if let Some(tr) = plan.transit.filter(|x| *x >= n.sunset && *x <= n.sunrise) {
                    let flip = if nina_on {
                        tr!(
                            "NINA flipt rond {a}: laat de kabels genoeg speling.",
                            a = local(tr)
                        )
                    } else {
                        tr!(
                            "De montering flipt rond {a}: laat de kabels genoeg speling.",
                            a = local(tr)
                        )
                    };
                    ui.label(RichText::new(flip).color(p.muted));
                }
            });
        });
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), td, |ui| {
            card(p).show(ui, |ui| sky_card(ui, p, sh, plan, fov, h - 40.0));
        });
    });
}

/// Score als een kort gekleurd balkje met het getal ernaast: leest sneller dan alleen een getal.
fn score_bar(ui: &mut Ui, p: &Palette, score: f64, col: egui::Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(64.0, 18.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.center().y - 2.5),
            egui::vec2(32.0, 5.0),
        );
        painter.rect_filled(bar, egui::CornerRadius::same(3), p.surface3);
        let f = (score / 100.0).clamp(0.0, 1.0) as f32;
        painter.rect_filled(
            egui::Rect::from_min_size(
                bar.min,
                egui::vec2((bar.width() * f).max(3.0), bar.height()),
            ),
            egui::CornerRadius::same(3),
            col,
        );
        painter.text(
            egui::pos2(bar.right() + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            format!("{score:.0}"),
            egui::FontId::monospace(12.5),
            col,
        );
    }
    resp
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
                tr!("In je camera"),
                tr!("Survey-opname met het kader van je camera erop"),
            ),
            (
                1u8,
                tr!("Foto"),
                tr!("De foto uit het Wikipedia-artikel over dit object"),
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
                .on_hover_text(tr!(
                    "DSS2 werkt overal; Pan-STARRS is scherper maar alleen boven declinatie -30°"
                ));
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
                .on_hover_text(tr!(
                    "Draaiing van de camera (positiehoek, tegen de klok in vanaf noord)"
                ));
            if r.changed() {
                new_framing = Some(((xi, eta, rot), false));
            }
            if r.drag_stopped() || r.lost_focus() {
                new_framing = Some(((xi, eta, rot), true));
            }
            if ui
                .button(tr!("Midden"))
                .on_hover_text(tr!("Kader terug op het object, zonder draaiing"))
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
            ui.add_space(4.0);
            notice(
                ui,
                p,
                NoticeKind::Warning,
                &tr!("Geen beeld: {e}", e = e),
                None,
            );
        }
        _ => {
            let (r, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), img_h),
                egui::Sense::hover(),
            );
            ui.painter()
                .rect_filled(r, egui::CornerRadius::same(10), p.night);
            // laden: de draaiende stip boven de tekst
            ui.put(
                egui::Rect::from_center_size(
                    r.center() - egui::vec2(0.0, 18.0),
                    egui::vec2(28.0, 28.0),
                ),
                |ui: &mut Ui| crate::fx::orbit_spinner(ui, p, 28.0),
            );
            ui.painter().text(
                r.center() + egui::vec2(0.0, 14.0),
                egui::Align2::CENTER_CENTER,
                tr!("{a} wordt opgehaald…", a = t.name),
                egui::FontId::proportional(13.0),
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
            tr!(
                "Kadermidden {a}, {a2} · draaiing {rot}°. ",
                a = ra_str(ra),
                a2 = dec_str(dec),
                rot = format!("{:+.0}", rot)
            )
        } else {
            tr!("Kader staat midden op het object. ").into()
        };
        ui.label(
            RichText::new(tr!(
                "{head}Sleep het kader, draai met het muiswiel (Shift = 5°), dubbelklik = terug.",
                head = head
            ))
            .size(11.5)
            .color(p.muted),
        );
    }
}

/// Zoekveld en de knop voor een eigen doel.
fn toolbar(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut sh.tg.query)
                .hint_text(tr!(
                    "Zoek: M101, NGC 7000, Caldwell 49, Rozetnevel, bolhoop…"
                ))
                .desired_width(380.0),
        );
        if r.changed() {
            sh.selected = None;
        }
        if !sh.tg.query.is_empty() && crate::widgets::compact(ui, tr!("Wissen")).clicked() {
            sh.tg.query.clear();
        }
        if normal(ui, p, tr!("Eigen doel…"))
            .on_hover_text(tr!(
                "Een doel dat niet in de catalogus staat: met coördinaten of online opzoeken"
            ))
            .clicked()
        {
            sh.tg.add = Some(AddForm {
                name: sh.tg.query.trim().to_string(),
                size_w: 30.0,
                size_h: 30.0,
                kind: nachtwacht_i18n::n_("Nevel").into(),
                ..Default::default()
            });
        }
    });
    ui.add_space(4.0);
}

/// Treffers uit de grote catalogus die nog niet in je lijst staan.
fn search_hits(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let q = sh.tg.query.trim().to_string();
    if sh.tg.hits.0 != q {
        sh.tg.hits = (q.clone(), catalog::search(&q, 12));
    }
    let hits: Vec<Found> = sh
        .tg
        .hits
        .1
        .iter()
        .filter(|f| !sh.plans.iter().any(|p| p.target.name == f.target.name))
        .take(8)
        .cloned()
        .collect();
    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("IN DE CATALOGUS"));
        if hits.is_empty() {
            ui.label(RichText::new(tr!("Niets anders gevonden in de catalogus.")).color(p.muted));
        }
        let mut add: Option<Target> = None;
        egui::Grid::new("zoek-treffers")
            .num_columns(4)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for f in &hits {
                    let t = &f.target;
                    ui.label(RichText::new(t.label()).strong());
                    let also = f
                        .aliases
                        .iter()
                        .filter(|a| !a.starts_with("PGC") && !a.starts_with("UGC"))
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    ui.label(RichText::new(also).color(p.muted));
                    let mag = if t.mag < 90.0 {
                        tr!(" · mag. {a}", a = format!("{:.1}", t.mag))
                    } else {
                        String::new()
                    };
                    ui.label(
                        RichText::new(format!(
                            "{} · {:.0}' × {:.0}'{mag}",
                            nachtwacht_i18n::t_dyn(&t.kind),
                            t.size_w,
                            t.size_h
                        ))
                        .color(p.muted),
                    );
                    if crate::widgets::compact(ui, tr!("Toevoegen")).clicked() {
                        add = Some(t.clone());
                    }
                    ui.end_row();
                }
            });
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr!("Staat het er niet bij?"))
                    .size(11.5)
                    .color(p.muted),
            );
            if crate::widgets::compact(ui, tr!("Online opzoeken…")).clicked() {
                let name = q.clone();
                sh.tg.add = Some(AddForm {
                    name: name.clone(),
                    size_w: 30.0,
                    size_h: 30.0,
                    kind: nachtwacht_i18n::n_("Nevel").into(),
                    busy: true,
                    ..Default::default()
                });
                lookup(sh, ui.ctx(), name);
            }
        });
        ui.label(
            RichText::new(tr!("Catalogus: {a}", a = catalog::SEARCH_SOURCE))
                .size(10.5)
                .color(p.faint),
        );
        if let Some(t) = add {
            add_own(sh, t);
        }
    });
}

fn lookup(sh: &mut Shared, ctx: &egui::Context, name: String) {
    let tx = sh.tx.clone();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = catalog::resolve_online(&name);
        let _ = tx.send(crate::Msg::Resolved(name.trim().to_string(), r));
        ctx.request_repaint();
    });
}

/// Venster om zelf een doel in te voeren.
fn add_dialog(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(mut f) = sh.tg.add.take() else {
        return;
    };
    let mut keep = true;
    let mut done: Option<Target> = None;
    let mut look = false;
    let r = egui::Modal::new(egui::Id::unique("eigen-doel")).show(ui.ctx(), |ui| {
        ui.set_width(420.0);
        ui.label(
            RichText::new(tr!("Eigen doel"))
                .size(17.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        help_text(
            ui,
            p,
            tr!("Een doel dat niet in de catalogus staat: zoek de naam online op of vul de coördinaten zelf in."),
        );
        ui.add_space(10.0);
        egui::Grid::new("eigen-doel-velden")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr!("Naam"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(200.0));
                    if btn(
                        ui,
                        p,
                        BtnKind::Normal,
                        !f.busy && !f.name.trim().is_empty(),
                        tr!("Online opzoeken"),
                    )
                        .on_hover_text(tr!("Zoekt de naam op bij CDS (Simbad, NED, VizieR)"))
                        .clicked()
                    {
                        look = true;
                    }
                    if f.busy {
                        crate::fx::orbit_spinner(ui, p, 20.0).on_hover_text(tr!("Opzoeken…"));
                    }
                });
                ui.end_row();
                ui.label("RA");
                ui.add(
                    egui::TextEdit::singleline(&mut f.ra)
                        .hint_text("21:11:48")
                        .desired_width(140.0),
                );
                ui.end_row();
                ui.label(tr!("Dec"));
                ui.add(
                    egui::TextEdit::singleline(&mut f.dec)
                        .hint_text("+59:59:00")
                        .desired_width(140.0),
                );
                ui.end_row();
                ui.label(tr!("Grootte"));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut f.size_w)
                            .range(0.1..=600.0)
                            .suffix("'"),
                    );
                    ui.label("×");
                    ui.add(
                        egui::DragValue::new(&mut f.size_h)
                            .range(0.1..=600.0)
                            .suffix("'"),
                    );
                });
                ui.end_row();
                ui.label(tr!("Soort"));
                egui::ComboBox::from_id_salt("eigen-soort")
                    .selected_text(nachtwacht_i18n::t_dyn(&f.kind).to_string())
                    .show_ui(ui, |ui| {
                        for k in [
                            nachtwacht_i18n::n_("Nevel"),
                            nachtwacht_i18n::n_("Emissienevel"),
                            nachtwacht_i18n::n_("Reflectienevel"),
                            nachtwacht_i18n::n_("Donkere nevel"),
                            nachtwacht_i18n::n_("Supernovarest"),
                            nachtwacht_i18n::n_("Planetaire nevel"),
                            nachtwacht_i18n::n_("Sterrenstelsel"),
                            nachtwacht_i18n::n_("Open sterrenhoop"),
                            nachtwacht_i18n::n_("Bolhoop"),
                            nachtwacht_i18n::n_("Komeet of ander"),
                        ] {
                            ui.selectable_value(&mut f.kind, k.to_string(), nachtwacht_i18n::t(k));
                        }
                    });
                ui.end_row();
            });
        let ra = catalog::parse_ra(&f.ra);
        let dec = catalog::parse_dec(&f.dec);
        ui.add_space(8.0);
        if let Some(e) = &f.error {
            notice(ui, p, NoticeKind::Warning, e, None);
        } else if (!f.ra.is_empty() && ra.is_none()) || (!f.dec.is_empty() && dec.is_none()) {
            notice(
                ui,
                p,
                NoticeKind::Warning,
                tr!("RA als uu:mm:ss (of graden met °), Dec als ±gg:mm:ss."),
                None,
            );
        } else {
            help_text(ui, p, tr!("Coördinaten J2000, zoals in Stellarium of Simbad."));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let ok = !f.name.trim().is_empty() && ra.is_some() && dec.is_some();
            if btn(ui, p, BtnKind::Primary, ok, tr!("Toevoegen"))
                .on_disabled_hover_text(tr!("Vul een naam, RA en Dec in"))
                .clicked()
            {
                done = Some(Target {
                    name: f.name.trim().to_string(),
                    common: String::new(),
                    kind: f.kind.clone(),
                    ra_h: ra.unwrap_or(0.0),
                    dec_d: dec.unwrap_or(0.0),
                    size_w: f.size_w,
                    size_h: f.size_h,
                    mag: 99.0,
                });
            }
            if normal(ui, p, tr!("Annuleren")).clicked() {
                keep = false;
            }
        });
    });
    if r.should_close() {
        keep = false;
    }
    if look {
        f.busy = true;
        f.error = None;
        let name = f.name.trim().to_string();
        sh.tg.add = Some(f);
        lookup(sh, ui.ctx(), name);
        return;
    }
    if let Some(t) = done {
        add_own(sh, t);
        return;
    }
    if keep {
        sh.tg.add = Some(f);
    }
}

/// Nachtplan: de aangevinkte doelen verdeeld over de nacht.
fn plan_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let names = sh.settings.night_plan();
    let chosen: Vec<&TargetPlan> = names
        .iter()
        .filter_map(|n| sh.plans.iter().find(|x| &x.target.name == n))
        .collect();
    if chosen.is_empty() {
        return;
    }
    let slots = plan::schedule(&chosen);
    let step = chrono::Duration::minutes(10);
    let rows: Vec<_> = chosen
        .iter()
        .map(|pl| {
            // bruikbare stukken als (van, tot)
            let mut usable = Vec::new();
            let mut run: Option<chrono::DateTime<chrono::Utc>> = None;
            for (i, (t, _, _)) in pl.curve.iter().enumerate() {
                let u = pl.usable.get(i) == Some(&true);
                if u && run.is_none() {
                    run = Some(*t);
                }
                if !u {
                    if let Some(a) = run.take() {
                        usable.push((a, *t));
                    }
                }
            }
            if let (Some(a), Some(last)) = (run, pl.curve.last()) {
                usable.push((a, last.0 + step));
            }
            let mine: Vec<_> = slots
                .iter()
                .filter(|s| s.name == pl.target.name)
                .map(|s| (s.from, s.to))
                .collect();
            (pl.target.name.clone(), usable, mine)
        })
        .collect();
    let order: Vec<String> = {
        let mut o: Vec<String> = Vec::new();
        for s in &slots {
            if !o.contains(&s.name) {
                o.push(s.name.clone());
            }
        }
        o
    };
    let missing: Vec<&String> = names.iter().filter(|n| !order.contains(n)).collect();
    let n = sh.night.clone();
    ui.add_space(6.0);
    let mut send = false;
    let mut clear = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("NACHTPLAN"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                clear = crate::widgets::compact(ui, tr!("Plan wissen")).clicked();
                if sh.settings.nina_enabled() {
                    send = btn(ui, p, BtnKind::Normal, !order.is_empty(), tr!("Plan naar NINA"))
                        .on_hover_text(tr!("Doel 1 in de eerste target-container van de sequence, doel 2 in de tweede, enz."))
                        .clicked();
                }
            });
        });
        plan_chart(ui, p, &n, &rows);
        let text = slots
            .iter()
            .map(|s| format!("{} {}–{}", s.name, local(s.from), local(s.to)))
            .collect::<Vec<_>>()
            .join("  ·  ");
        ui.label(RichText::new(text).family(egui::FontFamily::Monospace).size(11.5));
        if !missing.is_empty() {
            ui.add_space(4.0);
            notice(
                ui,
                p,
                NoticeKind::Warning,
                &tr!("Geen tijd over voor: {a}.", a = missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")),
                None,
            );
        }
        ui.add_space(4.0);
        help_text(ui, p, tr!("Wie het eerst ondergaat, gaat eerst; elk doel krijgt een eerlijk deel van de donkere tijd. Dun = wanneer het doel bruikbaar is."));
    });
    if clear {
        sh.settings.set_night_plan(&[]);
        let _ = sh.settings.save();
    }
    if send {
        sh.tg.plan_confirm = true;
    }
    if sh.tg.plan_confirm {
        let mut go = false;
        let r = egui::Modal::new(egui::Id::unique("plan-naar-nina")).show(ui.ctx(), |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(tr!("Nachtplan naar NINA sturen?")).size(17.0).strong());
            ui.add_space(6.0);
            ui.label(tr!("De geladen sequence heeft {a} target-containers nodig. Ze worden in deze volgorde gevuld: {a2}. Wat er stond, wordt vervangen. De wisseltijden stel je in NINA in (bijvoorbeeld met een tijdsvoorwaarde per container).", a = order.len(), a2 = order.join(", ")));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if primary(ui, p, tr!("Versturen")).clicked() {
                    go = true;
                }
                if normal(ui, p, tr!("Annuleren")).clicked() {
                    sh.tg.plan_confirm = false;
                }
            });
        });
        if r.should_close() {
            sh.tg.plan_confirm = false;
        }
        if go {
            sh.tg.plan_confirm = false;
            sh.send_plan(ui.ctx(), order);
        }
    }
}
