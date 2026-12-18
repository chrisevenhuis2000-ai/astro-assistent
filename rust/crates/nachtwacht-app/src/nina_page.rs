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
            check(ui, p, &mut sh.nina.auto, "Nacht bewaken (elke 5 s)");
        });
    });

    match (&sh.nina.status, &sh.nina.error) {
        (_, Some(e)) => {
            let n = &sh.settings.data["nina"];
            let addr = format!(
                "{}:{}",
                n["host"].as_str().unwrap_or("localhost"),
                n["port"].as_u64().unwrap_or(1888)
            );
            let text = if e.contains("niet bereikbaar") {
                format!("NINA reageert niet op {addr}. Staat NINA aan en is de Advanced API ingeschakeld?")
            } else {
                crate::files::friendly("NINA", e)
            };
            ui.label(RichText::new(text).color(p.warning))
                .on_hover_text(e.as_str());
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
    let connected = sh.nina.status.is_some();
    if !sh.nina.monitor.samples.is_empty() {
        ui.add_space(6.0);
        night_view(ui, p, sh);
    }
    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, "BEDIENING");
        if !connected {
            ui.label(
                RichText::new("De knoppen werken zodra NINA verbonden is.")
                    .size(11.5)
                    .color(p.muted),
            );
        }
        egui::Grid::new("nina-knoppen")
            .num_columns(2)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                for (i, a) in Action::ALL.iter().enumerate() {
                    let mut b = egui::Button::new(a.label()).min_size(egui::vec2(220.0, 34.0));
                    if *a == Action::SequenceStart && connected {
                        b = egui::Button::new(
                            RichText::new(a.label())
                                .strong()
                                .color(egui::Color32::from_rgb(11, 11, 20)),
                        )
                        .fill(p.accent)
                        .min_size(egui::vec2(220.0, 34.0));
                    }
                    if ui
                        .add_enabled(connected, b)
                        .on_disabled_hover_text("NINA is niet verbonden")
                        .clicked()
                    {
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
    if connected {
        return;
    }
    ui.add_space(6.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, "EENMALIG INSTELLEN");
        ui.label("Open NINA > Plugins > Available, installeer Advanced API, herstart NINA en zet in Plugins > Installed > Advanced API de schakelaar API enabled aan (poort 1888). Draait de app op een andere computer dan NINA, vul dan in Instellingen het IP-adres van de laptop in.");
    });
}

/// Nachtweergave: kerncijfers, guiding en HFR door de nacht, de laatste opname en het
/// weer van de komende uren.
fn night_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    use chrono::Utc;
    let m = &sh.nina.monitor;
    let lim = nachtwacht_core::watch::Limits::from_json(&sh.settings.data["watch"]);
    let last = m.last().cloned();
    let lights = m.lights();
    ui.columns(4, |c| {
        let cam = last.as_ref().and_then(|s| s.camera.clone());
        kpi(
            &mut c[0],
            p,
            "CAMERA",
            cam.as_deref().unwrap_or("–"),
            if last.as_ref().is_some_and(|s| s.exposing) {
                "neemt op"
            } else {
                "wacht"
            },
            None,
        );
        let rms = last.as_ref().and_then(|s| s.rms_total);
        let ra_dec = match (
            last.as_ref().and_then(|s| s.rms_ra),
            last.as_ref().and_then(|s| s.rms_dec),
        ) {
            (Some(r), Some(d)) => format!("RA {r:.2}\" · Dec {d:.2}\""),
            _ if last.as_ref().is_some_and(|s| s.guiding) => "guidet".into(),
            _ => "guidet niet".into(),
        };
        kpi(
            &mut c[1],
            p,
            "GUIDING",
            &rms.map(|r| format!("{r:.2}\"")).unwrap_or("–".into()),
            &ra_dec,
            rms.map(|r| if r > lim.rms_max { p.warning } else { p.good }),
        );
        kpi(
            &mut c[2],
            p,
            "MERIDIAN FLIP",
            last.as_ref().and_then(|s| s.flip.as_deref()).unwrap_or("–"),
            "uu:mm:ss tot de flip",
            None,
        );
        let hfr = lights.last().and_then(|f| f.hfr);
        kpi(
            &mut c[3],
            p,
            "OPNAMES",
            &lights.len().to_string(),
            &hfr.map(|h| format!("laatste HFR {h:.2}"))
                .unwrap_or("nog geen lichtframes".into()),
            None,
        );
    });
    ui.add_space(6.0);
    let rms_pts: Vec<_> = m
        .samples
        .iter()
        .filter(|s| s.guiding)
        .filter_map(|s| s.rms_total.map(|r| (s.t, r)))
        .collect();
    let hfr_pts: Vec<_> = lights.iter().filter_map(|f| Some((f.t?, f.hfr?))).collect();
    let thumb = sh.nina.thumb.as_ref().map(|t| t.1.clone());
    ui.columns(2, |c| {
        card(p).show(&mut c[0], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "GUIDING-RMS (BOOGSECONDEN)");
            time_series(ui, p, &rms_pts, Some(lim.rms_max), "\"", 120.0);
            ui.add_space(8.0);
            section(ui, p, "HFR PER OPNAME");
            time_series(ui, p, &hfr_pts, None, "", 120.0);
            ui.label(
                RichText::new("Stippellijn: je grens uit Instellingen > Bewaking.")
                    .size(11.0)
                    .color(p.muted),
            );
        });
        card(p).show(&mut c[1], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, "LAATSTE OPNAME");
            match &thumb {
                Some(t) => {
                    let w = ui.available_width();
                    let [iw, ih] = t.resolution();
                    let h = (w * ih as f32 / iw.max(1) as f32).min(260.0);
                    ui.add(
                        egui::Image::new(t)
                            .fit_to_exact_size(egui::vec2(w, h))
                            .corner_radius(6),
                    );
                }
                None => {
                    ui.label(
                        RichText::new("Verschijnt na de eerste opname van de sequence.")
                            .color(p.muted),
                    );
                }
            }
            ui.add_space(8.0);
            section(ui, p, "KOMENDE UREN");
            let now = Utc::now();
            let soon: Vec<_> = sh
                .weather
                .hours
                .iter()
                .filter(|h| h.time + chrono::Duration::minutes(59) >= now)
                .take(4)
                .collect();
            if soon.is_empty() {
                ui.label(RichText::new("Geen weerbericht").color(p.muted));
            }
            egui::Grid::new("nina-weer")
                .num_columns(3)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for h in soon {
                        let c = h.low.max(h.mid);
                        let d = h.dew_margin();
                        ui.label(RichText::new(local(h.time)).family(egui::FontFamily::Monospace));
                        ui.label(
                            RichText::new(format!("wolken {c:.0}%")).color(if c > lim.cloud_max {
                                p.warning
                            } else {
                                p.ink
                            }),
                        );
                        ui.label(
                            RichText::new(format!("dauwmarge {d:.1}°"))
                                .color(if d < lim.dew_margin { p.warning } else { p.ink }),
                        );
                        ui.end_row();
                    }
                });
        });
    });
}
