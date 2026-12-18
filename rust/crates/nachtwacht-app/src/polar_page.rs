//! Scherm "Pooluitlijning": waar Polaris in de poolzoeker van de CEM25P moet staan, plus het
//! stappenplan (grof met de poolzoeker, fijn met TPPA in NINA).

use crate::skyview::{self, Entry, Ready};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;
use chrono::Utc;
use eframe::egui::{self, pos2, vec2, Align2, FontId, RichText, Sense, Stroke, Ui};
use nachtwacht_core::astro::{clock_str, polaris_position};
use nachtwacht_core::skyimages::{self as sky, POLARIS};
use nachtwacht_i18n::tr;
use serde_json::json;
use std::f32::consts::PI;

const STEPS: [(&str, &[&str]); 3] = [
    (
        nachtwacht_i18n::n_("Stap 1 – Grof met de poolzoeker"),
        &[
            nachtwacht_i18n::n_("Zet de montering in de nul-positie (contragewicht omlaag, telescoop naar de pool)."),
            nachtwacht_i18n::n_("Kijk door de poolzoeker en zet Polaris met de azimut- en poolhoogteknoppen op de plek die hiernaast getekend staat (op de cirkel, op de aangegeven klokstand)."),
            nachtwacht_i18n::n_("Controleer de klokstand één keer met je handcontroller. Klopt hij gespiegeld, zet dan het vinkje \"omkerend beeld\" om; de app onthoudt dat."),
        ],
    ),
    (
        nachtwacht_i18n::n_("Stap 2 – Fijn met NINA (TPPA)"),
        &[
            nachtwacht_i18n::n_("Installeer in NINA de plugin Three Point Polar Alignment (Plugins > Available)."),
            nachtwacht_i18n::n_("Verbind camera en montering, open Imaging > Three Point Polar Alignment."),
            nachtwacht_i18n::n_("Belichting 2–4 s, ISO 1600, start. NINA draait drie keer een stukje en meet de fout."),
            nachtwacht_i18n::n_("Draai aan de azimut- en hoogteknoppen tot de totale fout onder de 1' zit (op 731 mm met guiding is < 2' ook prima). Draai de knoppen daarna licht tegen elkaar vast."),
        ],
    ),
    (
        nachtwacht_i18n::n_("Stap 3 – Controleren"),
        &[nachtwacht_i18n::n_("Start PHD2 en kijk naar de Dec-correcties: gaan die vooral één kant op, dan is de uitlijning nog niet goed. Een Guiding Assistant-run in PHD2 geeft de restfout in boogminuten.")],
    ),
];

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let loc = sh.settings.location();
    let mut inverted = sh.settings.data["polar"]["inverted_view"]
        .as_bool()
        .unwrap_or(true);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                tr!("Pooluitlijning"),
                &tr!(
                    "{a} · grof met de poolzoeker, fijn met TPPA in NINA",
                    a = sh.settings.equipment().mount
                ),
            )
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if check(
                ui,
                p,
                &mut inverted,
                tr!("Omgekeerd beeld (zoals door de poolzoeker)"),
            )
            .changed()
            {
                sh.settings.section_mut("polar")["inverted_view"] = json!(inverted);
                let _ = sh.settings.save();
            }
        });
    });
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
    let now = Utc::now();
    let pos = polaris_position(loc.lat, loc.lon, now);
    let pole = sky::pole_of_date_j2000(now);
    let ctx = ui.ctx().clone();
    let (ra, dec) = POLARIS;
    sh.request_sky(
        &ctx,
        "poolzoeker",
        skyview::survey_job("dss", ra, dec, 4.4, 900, 900),
    );
    sh.request_sky(
        &ctx,
        "zoekkaart",
        skyview::survey_job("mellinger", ra, dec, 110.0, 900, 900),
    );
    let clock = if inverted {
        pos.clock_scope
    } else {
        pos.clock_sky
    };

    let h = ui.available_height().max(480.0);
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(vec2(w * 0.42, h), td, |ui| {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(tr!("Vooraf")).strong());
                ui.label(tr!("Statief waterpas (libel op de montering), poolhoogteschaal grof op je breedtegraad, montering ongeveer op het noorden. Op een balkon: zet de pootjes op vaste punten (stickers), dan hoef je de volgende keer alleen fijn bij te stellen."));
                for (title, items) in STEPS {
                    ui.add_space(8.0);
                    ui.label(RichText::new(nachtwacht_i18n::t(title)).strong().color(p.accent));
                    for (i, t) in items.iter().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(format!("{}.", i + 1)).color(p.muted));
                            ui.label(nachtwacht_i18n::t(t));
                        });
                    }
                }
            });
        });
        ui.allocate_ui_with_layout(vec2(ui.available_width(), h), td, |ui| {
            ui.columns(3, |c| {
                kpi(&mut c[0], p, tr!("POLARIS IN DE POOLZOEKER"), &tr!("{a} uur", a = clock_str(clock)), if inverted { tr!("omkerend beeld") } else { tr!("zoals met het blote oog") }, None);
                let hh = pos.hour_angle_h.trunc();
                let mm = ((pos.hour_angle_h - hh) * 60.0).trunc();
                kpi(&mut c[1], p, tr!("UURHOEK POLARIS"), &format!("{:02}:{:02}", hh as i64, mm as i64), &tr!("locatie {a}° N {a2}° O", a = format!("{:.2}", loc.lat), a2 = format!("{:.2}", loc.lon)), None);
                kpi(&mut c[2], p, tr!("AFSTAND TOT DE POOL"), &format!("{:.1}'", pos.distance_deg * 60.0), tr!("Polaris staat op deze cirkel om de pool"), None);
            });
            ui.add_space(6.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    for (i, name) in [(0u8, tr!("Poolzoeker")), (1u8, tr!("Zoekkaart (blote oog)"))] {
                        if ui.add(egui::Button::new(name).selected(sh.polar_view == i)).clicked() {
                            sh.polar_view = i;
                        }
                    }
                });
                let hint = if sh.polar_view == 0 {
                    tr!("Zo zie je het door de poolzoeker, met de echte sterren eromheen. Zet Polaris in het rondje.")
                } else {
                    tr!("Kijk naar het noorden. Volg vanaf de Grote Beer de lijn Merak - Dubhe ongeveer vijf keer zo ver door, dan kom je bij Polaris. Cassiopeia staat aan de andere kant.")
                };
                ui.label(RichText::new(hint).color(p.muted));
                let side = ui.available_width().min(h - 230.0).max(260.0);
                let key = if sh.polar_view == 0 { "poolzoeker" } else { "zoekkaart" };
                let img = match sh.sky.images.get(key) {
                    Some(Entry::Ready(r)) => Some(r.as_ref()),
                    _ => None,
                };
                if sh.polar_view == 0 {
                    ui.vertical_centered(|ui| reticle(ui, p, clock, side, img, pole));
                } else {
                    // de zoekkaart is wat je met het blote oog ziet: niet omgekeerd
                    ui.vertical_centered(|ui| skyview::pole_finder(ui, p, img, pole, pos.clock_sky, side));
                }
                match (img, sh.sky.images.get(key)) {
                    (Some(r), _) => skyview::credit(ui, p, r),
                    (None, Some(Entry::Failed(e))) if sh.polar_view == 0 => {
                        ui.label(RichText::new(tr!("Poolzoekerbeeld niet geladen: {e}", e = e)).size(11.5).color(p.muted));
                    }
                    (None, Some(Entry::Failed(_))) => {}
                    _ => {
                        ui.label(RichText::new(tr!("Sterrenbeeld wordt online opgehaald (één keer, daarna bewaard)…")).size(11.5).color(p.muted));
                    }
                }
            });
        });
    });
}

/// Dradenkruis van de poolzoeker met klok en Polaris op de juiste klokstand.
fn reticle(
    ui: &mut Ui,
    p: &Palette,
    clock: f64,
    side: f32,
    sky_img: Option<&Ready>,
    pole: (f64, f64),
) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, egui::CornerRadius::same(12), p.night);
    let c = rect.center();
    let r = side / 2.0 - 10.0;
    let ring = r * 0.62;
    if let Some(img) = sky_img {
        skyview::polar_sky(&painter, p, img, pole, clock, c, ring, r);
    }
    let red = Stroke::new(1.5, p.reticle);
    painter.circle_stroke(c, r, red);
    painter.circle_stroke(c, ring, red);
    painter.line_segment([c - vec2(r, 0.0), c + vec2(r, 0.0)], red);
    painter.line_segment([c - vec2(0.0, r), c + vec2(0.0, r)], red);
    for hr in 1..=12 {
        let a = (90.0 - hr as f32 * 30.0) * PI / 180.0;
        let q = c + vec2(a.cos(), -a.sin()) * (ring - 16.0);
        painter.text(
            q,
            Align2::CENTER_CENTER,
            hr.to_string(),
            FontId::proportional(12.0),
            p.muted,
        );
    }
    let a = (90.0 - clock as f32 * 30.0) * PI / 180.0;
    let star = c + vec2(a.cos(), -a.sin()) * ring;
    painter.circle_filled(star, 6.0, p.accent);
    painter.circle_stroke(star, 12.0, Stroke::new(2.0, p.accent));
    painter.text(
        pos2(star.x + 16.0, star.y),
        Align2::LEFT_CENTER,
        tr!("Polaris"),
        FontId::proportional(13.0),
        p.ink,
    );
}
