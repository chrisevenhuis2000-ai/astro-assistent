//! Scherm "Vannacht": score, kerncijfers, de nacht in één grafiek en het weer per uur.

use crate::theme::{status, Palette};
use crate::widgets::*;
use crate::Shared;
use chrono::Duration;
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use nachtwacht_core::weather::{self, Hour, Verdict};
use nachtwacht_i18n::tr;

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let loc = sh.settings.location();
    let n = sh.night.clone();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                tr!("Vannacht"),
                &format!(
                    "{} · {} · {:.2}° N {:.2}° {}",
                    night_label(n.sunset, n.sunrise),
                    loc.name,
                    loc.lat,
                    loc.lon,
                    tr!("O")
                ),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // zonder weerdata staat de knop in de oordeelkaart
            let in_card = sh.weather.error.is_some() && sh.weather.hours.is_empty();
            if !in_card
                && btn(
                    ui,
                    p,
                    BtnKind::Normal,
                    !sh.weather.loading,
                    tr!("Vernieuwen"),
                )
                .clicked()
            {
                sh.refresh_weather(ui.ctx());
            }
            let before = sh.day_offset;
            egui::ComboBox::from_id_salt("dag")
                .selected_text(
                    [tr!("Vannacht"), tr!("Morgennacht"), tr!("Overmorgen")]
                        [sh.day_offset as usize],
                )
                .show_ui(ui, |ui| {
                    for (i, t) in [tr!("Vannacht"), tr!("Morgennacht"), tr!("Overmorgen")]
                        .iter()
                        .enumerate()
                    {
                        ui.selectable_value(&mut sh.day_offset, i as i64, *t);
                    }
                });
            if before != sh.day_offset {
                sh.recompute();
            }
        });
    });

    let hours: Vec<Hour> = sh
        .weather
        .hours
        .iter()
        .filter(|h| h.time >= n.sunset - Duration::minutes(30) && h.time <= n.sunrise)
        .cloned()
        .collect();
    let dark: Vec<Hour> = match (n.dark_start, n.dark_end) {
        (Some(a), Some(b)) => hours
            .iter()
            .filter(|h| h.time >= a && h.time <= b)
            .cloned()
            .collect(),
        _ => vec![],
    };
    let dark = if dark.is_empty() { hours.clone() } else { dark };

    let best = weather::best_window(&dark);
    // de nachtklok: één moment voor de ring, de koepel en alle grafieken
    let t_sel = {
        let now = nachtwacht_core::clock::now();
        let t = if now > n.sunset && now < n.sunrise {
            now
        } else {
            n.dark_start.unwrap_or(n.sunset) + Duration::hours(1)
        };
        crate::dome::tick(ui.ctx(), night_frac(&n, t).clamp(0.0, 1.0))
    };
    ui.columns(2, |cols| {
        let (left, right) = cols.split_at_mut(1);
        let ui = &mut left[0];
        // --- oordeel
        let no_data = sh.weather.error.is_some() && sh.weather.hours.is_empty();
        if no_data {
            // zonder weerdata: een compacte kaart met de reden en de knop om het opnieuw te
            // proberen, in plaats van een lege meter
            let err = sh.weather.error.clone().unwrap_or_default();
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 22.0, p.warning.gamma_multiply(0.12));
                    crate::icons::paint(
                        ui.painter(),
                        egui::Rect::from_center_size(r.center(), egui::vec2(20.0, 20.0)),
                        crate::icons::Icon::Warning,
                        p.warning,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        section(ui, p, tr!("OORDEEL"));
                        ui.label(
                            RichText::new(tr!("Geen weerdata"))
                                .size(20.0)
                                .family(crate::theme::semibold())
                                .color(p.ink),
                        );
                    });
                });
                ui.add_space(6.0);
                help_text(ui, p, &crate::files::friendly(tr!("Weer ophalen"), &err))
                    .on_hover_text(err.as_str());
                help_text(
                    ui,
                    p,
                    tr!("Zonder weer rekent de app de nacht, de maan en je doelen gewoon uit."),
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if primary(ui, p, tr!("Opnieuw proberen")).clicked() {
                        sh.refresh_weather(ui.ctx());
                    }
                });
            });
        } else {
            card(p).show(ui, |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), 186.0));
                ui.horizontal(|ui| {
                    let avg = (!dark.is_empty()).then(|| {
                        dark.iter().map(|h| h.score() as f64).sum::<f64>() / dark.len() as f64
                    });
                    let ring: Vec<RingHour> = hours
                        .iter()
                        .map(|h| RingHour {
                            from: night_frac(&n, h.time).max(0.0),
                            to: night_frac(&n, h.time + Duration::hours(1)).min(1.0),
                            score: h.score() as f64,
                        })
                        .collect();
                    night_ring(ui, p, avg, &ring, t_sel, 160.0);
                    ui.add_space(12.0);
                    ui.vertical(|ui| {
                        ui.add_space(18.0);
                        caption(ui, p, tr!("OORDEEL"));
                        if sh.weather.loading && sh.weather.hours.is_empty() {
                            ui.horizontal(|ui| {
                                crate::fx::orbit_spinner(ui, p, 22.0);
                                ui.label(
                                    RichText::new(tr!("Weer ophalen…"))
                                        .size(22.0)
                                        .family(crate::theme::semibold())
                                        .color(p.ink),
                                );
                            });
                            ui.add_space(8.0);
                            let w = ui.available_width();
                            crate::fx::skeleton(ui, p, egui::vec2((w * 0.8).min(280.0), 12.0));
                            ui.add_space(4.0);
                            crate::fx::skeleton(ui, p, egui::vec2((w * 0.55).min(190.0), 12.0));
                            ui.add_space(4.0);
                            crate::fx::skeleton(ui, p, egui::vec2((w * 0.4).min(140.0), 10.0));
                        } else {
                            let (v, text) = weather::verdict(&dark);
                            let col = match v {
                                Verdict::Go => p.good_text,
                                Verdict::Maybe => p.warning,
                                Verdict::No => p.critical,
                                Verdict::Unknown => p.muted,
                            };
                            ui.label(
                                RichText::new(v.title())
                                    .size(30.0)
                                    .family(crate::theme::semibold())
                                    .color(col),
                            );
                            ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
                            if let Some((a, b)) = weather::best_window(&dark) {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(tr!(
                                        "Beste venster: {a} – {a2}",
                                        a = local(a),
                                        a2 = local(b)
                                    ))
                                    .color(p.ink),
                                );
                            }
                            if let Some(at) = sh.weather.fetched {
                                let age = chrono::Utc::now() - at;
                                let when = format!("{} {}", weekday(at), local(at));
                                let (txt, col) = if sh.weather.error.is_some() {
                                    (
                                        tr!("Weer van {when}; vernieuwen lukte niet", when = when),
                                        p.warning,
                                    )
                                } else if age > Duration::hours(3) {
                                    (tr!("Weer van {when}", when = when), p.warning)
                                } else {
                                    (tr!("Weer van {when}", when = when), p.faint)
                                };
                                ui.add_space(6.0);
                                ui.label(RichText::new(txt).size(11.5).color(col));
                            }
                        }
                    });
                });
            });
        }
        ui.add_space(2.0);
        // --- kerncijfers
        {
            ui.columns(2, |c| {
                let ui = &mut c[0];
                match (n.dark_start, n.dark_end) {
                    (Some(a), Some(b)) => kpi(
                        ui,
                        p,
                        tr!("ECHT DONKER"),
                        &format!("{} – {}", local(a), local(b)),
                        &tr!(
                            "{a} uur, waarvan {a2} zonder maan",
                            a = format!("{:.1}", n.dark_hours),
                            a2 = format!("{:.1}", n.moonless_dark_hours)
                        ),
                        None,
                    ),
                    _ => kpi(
                        ui,
                        p,
                        tr!("ECHT DONKER"),
                        tr!("Geen"),
                        tr!("Het wordt niet helemaal donker"),
                        Some(p.warning),
                    ),
                }
                let ui = &mut c[1];
                {
                    let up = n.moon_alt.first().is_some_and(|m| m.1 > 0.0);
                    let rise = if up {
                        tr!("al op").to_string()
                    } else {
                        tr!("op {a}", a = local_opt(n.moonrise))
                    };
                    card(p).show(ui, |ui| {
                        ui.set_min_height(78.0);
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            caption(ui, p, tr!("MAAN"));
                            // los getekend, zodat deze kaart even hoog blijft als de andere
                            let row = ui.max_rect();
                            crate::dome::moon_sphere(
                                ui.painter(),
                                p,
                                egui::pos2(row.right() - 15.0, row.top() + 15.0),
                                14.0,
                                n.moon_illum,
                                n.moon_waxing,
                            );
                        });
                        ui.label(
                            RichText::new(format!("{:.0}%", n.moon_illum))
                                .size(20.0)
                                .family(crate::theme::semibold()),
                        );
                        ui.label(
                            RichText::new(tr!(
                                "{a} · {rise} · onder {a2}",
                                a = if n.moon_waxing {
                                    tr!("wassend")
                                } else {
                                    tr!("afnemend")
                                },
                                rise = rise,
                                a2 = local_opt(n.moonset)
                            ))
                            .size(12.0)
                            .color(p.muted),
                        );
                    });
                }
            });
            ui.add_space(2.0);
            ui.columns(2, |c| {
                let ui = &mut c[0];
                {
                    if dark.is_empty() && sh.weather.loading {
                        kpi_loading(ui, p, tr!("DAUW"));
                    } else if dark.is_empty() {
                        kpi(ui, p, tr!("DAUW"), "–", tr!("Nog geen weerdata"), None);
                    } else {
                        let m = dark
                            .iter()
                            .map(Hour::dew_margin)
                            .fold(f64::INFINITY, f64::min);
                        let (v, s, c) = if m <= 0.0 {
                            (
                                tr!("Hoog risico"),
                                tr!("Temperatuur zakt tot het dauwpunt: dauwband aan").to_string(),
                                p.critical,
                            )
                        } else if m < 2.0 {
                            (
                                tr!("Hoog risico"),
                                tr!(
                                    "Tot {m}° boven het dauwpunt: dauwband aan",
                                    m = format!("{:.1}", m)
                                ),
                                p.critical,
                            )
                        } else if m < 4.0 {
                            (
                                tr!("Let op"),
                                tr!("Tot {m}° boven het dauwpunt", m = format!("{:.1}", m)),
                                p.warning,
                            )
                        } else {
                            (
                                tr!("Laag"),
                                tr!("Minstens {m}° boven het dauwpunt", m = format!("{:.1}", m)),
                                p.good,
                            )
                        };
                        kpi(ui, p, tr!("DAUW"), v, &s, Some(c));
                    }
                }
                let ui = &mut c[1];
                {
                    if dark.is_empty() && sh.weather.loading {
                        kpi_loading(ui, p, tr!("WIND"));
                    } else if dark.is_empty() {
                        kpi(ui, p, tr!("WIND"), "–", tr!("Nog geen weerdata"), None);
                    } else {
                        let wind = dark.iter().map(|h| h.wind).fold(0.0, f64::max);
                        let gust = dark.iter().map(|h| h.gust).fold(0.0, f64::max);
                        let c = if wind <= 20.0 && gust <= 35.0 {
                            p.good
                        } else if wind <= 30.0 {
                            p.warning
                        } else {
                            p.critical
                        };
                        let extra = if c != p.good {
                            tr!(" · let op op het balkon")
                        } else {
                            ""
                        };
                        kpi(
                            ui,
                            p,
                            tr!("WIND"),
                            &tr!("{a} km/u", a = format!("{wind:.0}")),
                            &tr!(
                                "Vlagen tot {gust} km/u{extra}",
                                gust = format!("{:.0}", gust),
                                extra = extra
                            ),
                            Some(c),
                        );
                    }
                }
            });
        }
        // --- hemelkoepel in 3D; de kaart loopt door tot de onderkant van de linkerkolom
        let left_bottom = left[0].min_rect().bottom();
        let ui = &mut right[0];
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            // de kop deelt zijn regel met de klok van de koepel (rechts)
            section(ui, p, tr!("DE HEMEL VANNACHT"));
            // 7 = wat de kaart onder de tijdschuif nog toevoegt; 40 + 2 × ruimte = de tijdschuif
            let gap = ui.spacing().item_spacing.y;
            let room = left_bottom - 7.0 - ui.cursor().top() - crate::dome::SCRUB_H - 2.0 * gap;
            let dome_h = room.clamp(330.0, 480.0);
            let paths = dome_paths(p, sh, &n);
            let horizon = sh.settings.horizon();
            let sky = crate::dome::Sky {
                lat: loc.lat,
                lon: loc.lon,
                elevation: loc.elevation,
                horizon: &horizon,
                hours: &hours,
                paths: &paths,
            };
            crate::dome::sky_dome(ui, p, &n, &sky, t_sel, dome_h);
            crate::dome::time_scrubber(ui, p, &n, t_sel);
        });
    });

    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        section(ui, p, tr!("BEWOLKING PER UUR"));
        let r = ui
            .scope(|ui| night_chart(ui, p, &n, &hours, 190.0))
            .response
            .rect;
        no_data_overlay(ui, p, r, &hours, sh.weather.loading);
    });
    ui.add_space(6.0);
    ui.columns(2, |c| {
        card(p).show(&mut c[0], |ui| {
            section(ui, p, tr!("TEMPERATUUR EN DAUWPUNT"));
            let r = ui
                .scope(|ui| temp_chart(ui, p, &n, &hours, 170.0))
                .response
                .rect;
            no_data_overlay(ui, p, r, &hours, sh.weather.loading);
        });
        // even hoog als de temperatuurkaart ernaast (15 = onderrand van de kaart)
        let left_bottom = c[0].min_rect().bottom();
        card(p).show(&mut c[1], |ui| {
            ui.set_min_height(left_bottom - ui.min_rect().top() - 15.0);
            section(ui, p, tr!("DONKER EN MAAN"));
            ui.add_space(4.0);
            night_timeline(ui, p, &n, best);
        });
    });
    ui.add_space(6.0);
    let open = egui::CollapsingHeader::new(
        RichText::new(tr!("Weer per uur (Open-Meteo)"))
            .size(13.0)
            .family(crate::theme::medium())
            .color(p.muted),
    )
    .id_salt("weer-per-uur")
    .default_open(false)
    .show(ui, |_| {})
    .fully_open();
    if !open {
        return;
    }
    card(p).show(ui, |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .columns(Column::remainder(), 7)
            .header(26.0, |mut h| {
                for t in [
                    tr!("Tijd"),
                    tr!("Lucht"),
                    tr!("Bewolking"),
                    tr!("Laag · midden · hoog"),
                    tr!("Temp / dauwpunt"),
                    tr!("Wind"),
                    tr!("Neerslag"),
                ] {
                    h.col(|ui| {
                        ui.label(RichText::new(t).size(11.5).strong().color(p.muted));
                    });
                }
            })
            .body(|body| {
                body.rows(26.0, hours.len(), |mut row| {
                    let h = &hours[row.index()];
                    let (col, word) = status(p, h.score() as f64);
                    row.col(|ui| {
                        ui.label(format!("{} {}", weekday(h.time), local(h.time)));
                    });
                    row.col(|ui| {
                        ui.horizontal(|ui| {
                            dot(ui, col);
                            ui.label(RichText::new(word).color(col));
                        });
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}%", h.cloud));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0} · {:.0} · {:.0}", h.low, h.mid, h.high));
                    });
                    row.col(|ui| {
                        let t = RichText::new(format!("{:.0}° / {:.0}°", h.temp, h.dew));
                        if h.dew_margin() < 3.0 {
                            ui.label(t.color(p.warning)).on_hover_text(tr!(
                                "Minder dan 3° boven het dauwpunt: kans op beslagen optiek"
                            ));
                        } else {
                            ui.label(t);
                        }
                    });
                    row.col(|ui| {
                        ui.label(tr!(
                            "{a} km/u (vlagen {a2})",
                            a = format!("{:.0}", h.wind),
                            a2 = format!("{:.0}", h.gust)
                        ));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}%", h.rain));
                    });
                });
            });
    });
}

/// Plek van een tijdstip in de nacht: 0 = zon onder, 1 = zon op.
fn night_frac(n: &nachtwacht_core::astro::Night, t: chrono::DateTime<chrono::Utc>) -> f32 {
    (t - n.sunset).num_seconds() as f32 / (n.sunrise - n.sunset).num_seconds().max(1) as f32
}

/// Banen voor de koepel: de doelen uit je nachtplan, anders de twee met de hoogste score.
/// Twee doelen plus de balkonhorizon: zo blijven de kleuren (blauw, oranje, aqua) uit elkaar.
fn dome_paths<'a>(
    p: &Palette,
    sh: &'a Shared,
    n: &nachtwacht_core::astro::Night,
) -> Vec<crate::dome::Path<'a>> {
    let plan = sh.settings.night_plan();
    let mut list: Vec<&nachtwacht_core::astro::TargetPlan> = sh
        .plans
        .iter()
        .filter(|t| plan.contains(&t.target.name))
        .collect();
    if list.is_empty() {
        list = sh.plans.iter().collect();
        list.sort_by(|a, b| {
            nachtwacht_core::plan::score(b, n).total_cmp(&nachtwacht_core::plan::score(a, n))
        });
    }
    let colors = [p.series1, p.series3];
    list.into_iter()
        .take(2)
        .zip(colors)
        .map(|(t, color)| crate::dome::Path {
            name: &t.target.name,
            color,
            points: t.curve.clone(),
        })
        .collect()
}

/// Over een lege weergrafiek: een korte zin in het midden.
fn no_data_overlay(ui: &mut Ui, p: &Palette, rect: egui::Rect, hours: &[Hour], loading: bool) {
    if !hours.is_empty() {
        return;
    }
    // tijdens het laden staat de laadstip al in de oordeelkaart; hier alleen een rustige tekst
    ui.painter().text(
        rect.center() - egui::vec2(0.0, 10.0),
        egui::Align2::CENTER_CENTER,
        if loading {
            tr!("Weer ophalen…")
        } else {
            tr!("Nog geen weerdata")
        },
        egui::FontId::proportional(13.0),
        p.muted,
    );
}
