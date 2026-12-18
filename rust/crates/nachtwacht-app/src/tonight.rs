//! Scherm "Vannacht": score, kerncijfers, de nacht in één grafiek en het weer per uur.

use crate::theme::{status, Palette};
use crate::widgets::*;
use crate::Shared;
use chrono::Duration;
use eframe::egui::{self, RichText, Ui};
use egui_extras::{Column, TableBuilder};
use nachtwacht_core::weather::{self, Hour, Verdict};

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let loc = sh.settings.location();
    let n = sh.night.clone();
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                "Vannacht",
                &format!(
                    "{} · {} · {:.2}° N {:.2}° O",
                    night_label(n.sunset, n.sunrise),
                    loc.name,
                    loc.lat,
                    loc.lon
                ),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add_enabled(!sh.weather.loading, egui::Button::new("Vernieuwen"))
                .clicked()
            {
                sh.refresh_weather(ui.ctx());
            }
            let before = sh.day_offset;
            egui::ComboBox::from_id_salt("dag")
                .selected_text(["Vannacht", "Morgennacht", "Overmorgen"][sh.day_offset as usize])
                .show_ui(ui, |ui| {
                    for (i, t) in ["Vannacht", "Morgennacht", "Overmorgen"].iter().enumerate() {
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
                        section(ui, p, "OORDEEL");
                        if let (Some(err), true) = (&sh.weather.error, sh.weather.hours.is_empty())
                        {
                            ui.label(RichText::new("Geen weerdata").size(26.0).strong());
                            ui.label(
                                RichText::new(crate::files::friendly("Weer ophalen", err))
                                    .color(p.muted),
                            )
                            .on_hover_text(err.as_str());
                            ui.label(
                                RichText::new("Probeer Vernieuwen zodra je internet hebt.")
                                    .color(p.muted),
                            );
                        } else if sh.weather.loading && sh.weather.hours.is_empty() {
                            ui.label(RichText::new("Weer ophalen…").size(26.0).strong());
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
                                    (format!("Weer van {when}; vernieuwen lukte niet"), p.warning)
                                } else if age > Duration::hours(3) {
                                    (format!("Weer van {when}"), p.warning)
                                } else {
                                    (format!("Weer van {when}"), p.faint)
                                };
                                ui.label(RichText::new(txt).size(11.5).color(col));
                            }
                            if let Some((a, b)) = weather::best_window(&dark) {
                                ui.label(
                                    RichText::new(format!(
                                        "Beste venster: {} – {}",
                                        local(a),
                                        local(b)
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
                        "ECHT DONKER",
                        &format!("{} – {}", local(a), local(b)),
                        &format!(
                            "{:.1} uur, waarvan {:.1} zonder maan",
                            n.dark_hours, n.moonless_dark_hours
                        ),
                        None,
                    ),
                    _ => kpi(
                        ui,
                        p,
                        "ECHT DONKER",
                        "Geen",
                        "Het wordt niet helemaal donker",
                        Some(p.warning),
                    ),
                }
                let ui = &mut c[1];
                {
                    let up = n.moon_alt.first().is_some_and(|m| m.1 > 0.0);
                    let rise = if up {
                        "al op".to_string()
                    } else {
                        format!("op {}", local_opt(n.moonrise))
                    };
                    card(p).show(ui, |ui| {
                        ui.set_min_height(74.0);
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            section(ui, p, "MAAN");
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
                            RichText::new(format!(
                                "{} · {rise} · onder {}",
                                if n.moon_waxing { "wassend" } else { "afnemend" },
                                local_opt(n.moonset)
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
                        kpi(ui, p, "DAUW", "–", "Nog geen weerdata", None);
                    } else {
                        let m = dark
                            .iter()
                            .map(Hour::dew_margin)
                            .fold(f64::INFINITY, f64::min);
                        let (v, s, c) = if m <= 0.0 {
                            (
                                "Hoog risico",
                                "Temperatuur zakt tot het dauwpunt: dauwband aan".to_string(),
                                p.critical,
                            )
                        } else if m < 2.0 {
                            (
                                "Hoog risico",
                                format!("Tot {m:.1}° boven het dauwpunt: dauwband aan"),
                                p.critical,
                            )
                        } else if m < 4.0 {
                            (
                                "Let op",
                                format!("Tot {m:.1}° boven het dauwpunt"),
                                p.warning,
                            )
                        } else {
                            (
                                "Laag",
                                format!("Minstens {m:.1}° boven het dauwpunt"),
                                p.good,
                            )
                        };
                        kpi(ui, p, "DAUW", v, &s, Some(c));
                    }
                }
                let ui = &mut c[1];
                {
                    if dark.is_empty() {
                        kpi(ui, p, "WIND", "–", "Nog geen weerdata", None);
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
                            " · let op op het balkon"
                        } else {
                            ""
                        };
                        kpi(
                            ui,
                            p,
                            "WIND",
                            &format!("{wind:.0} km/u"),
                            &format!("Vlagen tot {gust:.0} km/u{extra}"),
                            Some(c),
                        );
                    }
                }
            });
        }
    });

    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        section(ui, p, "DE NACHT IN ÉÉN OOGOPSLAG");
        night_chart(ui, p, &n, &hours, 240.0);
    });
    ui.add_space(6.0);
    section(ui, p, "WEER PER UUR · OPEN-METEO");
    card(p).show(ui, |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .columns(Column::remainder(), 7)
            .header(26.0, |mut h| {
                for t in [
                    "Tijd",
                    "Lucht",
                    "Bewolking",
                    "Laag · midden · hoog",
                    "Temp / dauwpunt",
                    "Wind",
                    "Neerslag",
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
                            ui.label(t.color(p.warning)).on_hover_text(
                                "Minder dan 3° boven het dauwpunt: kans op beslagen optiek",
                            );
                        } else {
                            ui.label(t);
                        }
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0} km/u (vlagen {:.0})", h.wind, h.gust));
                    });
                    row.col(|ui| {
                        ui.label(format!("{:.0}%", h.rain));
                    });
                });
            });
    });
}
