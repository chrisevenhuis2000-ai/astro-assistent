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
            if ui
                .add_enabled(!sh.weather.loading, egui::Button::new(tr!("Vernieuwen")))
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

    ui.columns(2, |cols| {
        let (left, right) = cols.split_at_mut(1);
        let ui = &mut left[0];
        // --- oordeel
        {
            card(p).show(ui, |ui| {
                ui.set_min_size(egui::vec2(ui.available_width(), 186.0));
                ui.horizontal(|ui| {
                    let avg = (!dark.is_empty()).then(|| {
                        dark.iter().map(|h| h.score() as f64).sum::<f64>() / dark.len() as f64
                    });
                    score_ring(ui, p, avg, 150.0);
                    ui.vertical(|ui| {
                        ui.add_space(18.0);
                        section(ui, p, tr!("OORDEEL"));
                        if let (Some(err), true) = (&sh.weather.error, sh.weather.hours.is_empty())
                        {
                            ui.label(RichText::new(tr!("Geen weerdata")).size(26.0).strong());
                            ui.label(
                                RichText::new(crate::files::friendly(tr!("Weer ophalen"), err))
                                    .color(p.muted),
                            )
                            .on_hover_text(err.as_str());
                            ui.label(
                                RichText::new(tr!("Probeer Vernieuwen zodra je internet hebt."))
                                    .color(p.muted),
                            );
                        } else if sh.weather.loading && sh.weather.hours.is_empty() {
                            ui.label(RichText::new(tr!("Weer ophalen…")).size(26.0).strong());
                        } else {
                            let (v, text) = weather::verdict(&dark);
                            let col = match v {
                                Verdict::Go => p.good_text,
                                Verdict::Maybe => p.warning,
                                Verdict::No => p.critical,
                                Verdict::Unknown => p.muted,
                            };
                            ui.label(RichText::new(v.title()).size(30.0).strong().color(col));
                            ui.label(RichText::new(text).color(p.muted));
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
                                ui.label(RichText::new(txt).size(11.5).color(col));
                            }
                            if let Some((a, b)) = weather::best_window(&dark) {
                                ui.label(
                                    RichText::new(tr!(
                                        "Beste venster: {a} – {a2}",
                                        a = local(a),
                                        a2 = local(b)
                                    ))
                                    .color(p.muted),
                                );
                            }
                        }
                    });
                });
            });
        }
        // --- kerncijfers
        let ui = &mut right[0];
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
                        ui.set_min_height(74.0);
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            section(ui, p, tr!("MAAN"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    moon_icon(ui, p, n.moon_illum, n.moon_waxing, 26.0);
                                },
                            );
                        });
                        ui.label(
                            RichText::new(format!("{:.0}%", n.moon_illum))
                                .size(20.0)
                                .strong(),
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
                    if dark.is_empty() {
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
                    if dark.is_empty() {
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
    });

    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        section(ui, p, tr!("DE NACHT IN ÉÉN OOGOPSLAG"));
        night_chart(ui, p, &n, &hours, 240.0);
    });
    ui.add_space(6.0);
    section(ui, p, tr!("WEER PER UUR · OPEN-METEO"));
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
