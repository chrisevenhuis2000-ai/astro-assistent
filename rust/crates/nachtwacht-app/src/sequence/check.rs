//! Het deel "Controle en tijdlijn": de controle van het plan voor een gekozen nacht
//! (meldingen, kerncijfers, tabel per doel), de nacht als tijdlijn en *Proefdraaien* tegen de
//! simulator. Alles wordt in werkthreads berekend (zie `mod.rs`); hier wordt alleen getekend.

use chrono::{DateTime, Duration, Utc};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Shape, Stroke, Ui,
};
use nachtwacht_i18n::tr;
use nachtwacht_sequence::engine::Level;
use nachtwacht_sequence::IssueLevel;

use super::{condense, dur, gb, hm, Analysis, DryResult, View};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;

/// Kleur per doel (dezelfde in de tijdlijn, de tabel en het proefdraaien).
pub fn target_color(p: &Palette, i: usize) -> Color32 {
    [p.series1, p.horizon, p.series3, p.accent2, p.good][i % 5]
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.seq.path.is_none() {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr!("Kies of maak eerst een plan.")).color(p.muted));
            if normal(ui, p, tr!("Naar het plan")).clicked() {
                sh.seq_set_view(View::Plan);
            }
        });
        return;
    }
    date_row(ui, p, sh);
    ui.add_space(10.0);
    // even uit de toestand halen (het proefdraaien hieronder heeft `sh` nodig)
    let Some(a) = sh.seq.analysis.take() else {
        waiting(ui, p);
        return;
    };
    if a.date != sh.seq.date {
        sh.seq.analysis = Some(a);
        waiting(ui, p);
        return;
    }
    body(ui, p, sh, &a);
    sh.seq.analysis = Some(a);
}

fn waiting(ui: &mut Ui, p: &Palette) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(RichText::new(tr!("De nacht wordt doorgerekend…")).color(p.muted));
        });
    });
}

fn body(ui: &mut Ui, p: &Palette, sh: &mut Shared, a: &Analysis) {
    let stale = a.plan != sh.seq.plan;
    kpis(ui, p, a);
    ui.add_space(10.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("De nacht"));
            if stale {
                crate::fx::orbit_spinner(ui, p, 18.0);
            }
        });
        ui.add_space(4.0);
        timeline_chart(ui, p, a, sh.seq.dry.as_ref(), 300.0);
        legend(ui, p, a);
    });
    ui.add_space(10.0);
    let full = ui.available_width();
    // smal venster: controle, tabel en proefdraaien onder elkaar
    if full < 900.0 {
        issues_card(ui, p, a);
        ui.add_space(10.0);
        table_card(ui, p, a);
        ui.add_space(10.0);
        dry_card(ui, p, sh, a);
        ui.add_space(20.0);
        return;
    }
    let right_w = (full * 0.38).clamp(330.0, 440.0);
    let left_w = full - right_w - 12.0 - 2.0 * ui.spacing().item_spacing.x;
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left_w);
            issues_card(ui, p, a);
            ui.add_space(10.0);
            table_card(ui, p, a);
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(right_w);
            dry_card(ui, p, sh, a);
        });
    });
    ui.add_space(20.0);
}

fn date_row(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    // loopt om in een smal venster
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Nacht van")).color(p.muted));
        if crate::widgets::compact(ui, "◀").on_hover_text(tr!("Dag eerder")).clicked() {
            sh.seq.date -= Duration::days(1);
        }
        let d = sh.seq.date;
        ui.label(
            RichText::new(format!(
                "{} {}",
                weekday(
                    d.and_hms_opt(20, 0, 0)
                        .expect("20:00")
                        .and_utc()
                ),
                d.format("%d-%m-%Y")
            ))
            .strong()
            .color(p.ink),
        );
        if crate::widgets::compact(ui, "▶").on_hover_text(tr!("Dag later")).clicked() {
            sh.seq.date += Duration::days(1);
        }
        let today = nachtwacht_sequence::NightTimes::date_for(
            &nachtwacht_sequence::Site::from_settings(&sh.settings),
            nachtwacht_core::clock::now(),
        );
        if sh.seq.date != today && normal(ui, p, tr!("Vannacht")).clicked() {
            sh.seq.date = today;
        }
        ui.add_space(8.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "De controle rekent met je locatie, horizon en apparatuur, en met de weersverwachting als die bewaard is."
                ))
                .size(12.0)
                .color(p.faint),
            )
            .wrap(),
        );
    });
}

fn kpis(ui: &mut Ui, p: &Palette, a: &Analysis) {
    let r = &a.report;
    let o = r.utc_offset_min;
    let integ: f64 = r.blocks.iter().map(|b| b.integration_s).sum();
    let frames: u32 = r.blocks.iter().map(|b| b.frames).sum();
    let req: u32 = r.blocks.iter().map(|b| b.frames_requested).sum();
    let errors = r.errors().count();
    let warns = r
        .issues
        .iter()
        .filter(|i| i.level == IssueLevel::Warning)
        .count();
    let flips = r.blocks.iter().filter(|b| b.flip_at.is_some()).count();
    let cards: [(&str, String, String, Option<Color32>); 5] = [
        (
            tr!("Controle"),
            if errors > 0 {
                tr!("{n} fout(en)", n = errors)
            } else if warns > 0 {
                tr!("{n} × let op", n = warns)
            } else {
                tr!("in orde").to_string()
            },
            if errors > 0 {
                tr!("zo kan het plan niet starten")
            } else {
                tr!("het plan kan starten")
            }
            .to_string(),
            Some(if errors > 0 {
                p.critical
            } else if warns > 0 {
                p.warning
            } else {
                p.good
            }),
        ),
        (
            tr!("Nacht"),
            format!("{}–{}", hm(r.start, o), hm(r.end, o)),
            tr!("{h} uur echt donker", h = format!("{:.1}", r.dark_hours)),
            None,
        ),
        (
            tr!("Belichting"),
            dur(integ),
            tr!("{a} van {b} lights", a = frames, b = req),
            Some(if frames >= req { p.good } else { p.warning }),
        ),
        (
            tr!("Meridian flips"),
            flips.to_string(),
            r.blocks
                .iter()
                .filter_map(|b| b.flip_at.map(|t| format!("{} {}", b.name, hm(t, o))))
                .collect::<Vec<_>>()
                .join(" · "),
            None,
        ),
        (
            tr!("Schijf"),
            gb(r.disk_bytes),
            tr!("lights en darks samen").to_string(),
            None,
        ),
    ];
    // vijf naast elkaar; in een smal venster drie en twee
    let per_row = if ui.available_width() < 900.0 { 3 } else { 5 };
    for (ri, row) in cards.chunks(per_row).enumerate() {
        if ri > 0 {
            ui.add_space(8.0);
        }
        ui.columns(per_row, |c| {
            for (i, (label, value, sub, dot)) in row.iter().enumerate() {
                kpi(&mut c[i], p, label, value, sub, *dot);
            }
        });
    }
}

// ───────────────────────────── Tijdlijn ─────────────────────────────

/// De nacht: schemering als banden, hoogte per doel met de grens eronder, de maan, en
/// onderaan per doel het venster, het geplande blok, de flip en (na proefdraaien) wat de
/// proefnacht deed.
pub fn timeline_chart(
    ui: &mut Ui,
    p: &Palette,
    a: &Analysis,
    dry: Option<&DryResult>,
    height: f32,
) {
    let tl = &a.timeline;
    let r = &a.report;
    let o = r.utc_offset_min;
    let lanes = r.blocks.len().max(1);
    let lane_h = if dry.is_some() { 22.0 } else { 16.0 };
    let lanes_h = lanes as f32 * lane_h + 8.0;
    let (outer, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height + lanes_h), Sense::hover());
    let painter = ui.painter_at(outer);
    let name_w = 96.0;
    let chart = Rect::from_min_max(
        outer.min + vec2(name_w, 16.0),
        pos2(outer.right() - 8.0, outer.top() + height - 22.0),
    );
    let lanes_rect = Rect::from_min_max(
        pos2(chart.left(), outer.top() + height),
        pos2(chart.right(), outer.bottom()),
    );
    let (Some(&t0), Some(&t1)) = (tl.times.first(), tl.times.last()) else {
        return;
    };
    let span = (t1 - t0).num_seconds().max(1) as f32;
    let x_of = |t: DateTime<Utc>| {
        chart.left() + ((t - t0).num_seconds() as f32 / span).clamp(0.0, 1.0) * chart.width()
    };
    let y_of = |alt: f64| chart.bottom() - (alt.clamp(0.0, 90.0) / 90.0) as f32 * chart.height();

    // schemering: van licht (zon net onder) naar donker
    let n = &tl.night;
    let band = |a: Option<DateTime<Utc>>, b: Option<DateTime<Utc>>, c: Color32| {
        if let (Some(a), Some(b)) = (a, b) {
            if b > a {
                painter.rect_filled(
                    Rect::from_min_max(pos2(x_of(a), chart.top()), pos2(x_of(b), chart.bottom())),
                    0.0,
                    c,
                );
            }
        }
    };
    let tw = p.twilight;
    let fade = |k: f32| Color32::from_rgba_unmultiplied(tw.r(), tw.g(), tw.b(), (255.0 * k) as u8);
    band(Some(n.sunset), n.civil_dusk, fade(0.55));
    band(n.civil_dusk, n.nautical_dusk, fade(0.35));
    band(n.nautical_dusk, n.astro_dusk, fade(0.18));
    band(n.astro_dusk, n.astro_dawn, p.night);
    band(n.astro_dawn, n.nautical_dawn, fade(0.18));
    band(n.nautical_dawn, n.civil_dawn, fade(0.35));
    band(n.civil_dawn, Some(n.sunrise), fade(0.55));
    // hoogte-as
    for alt in [0.0, 30.0, 60.0, 90.0] {
        let y = y_of(alt);
        painter.line_segment(
            [pos2(chart.left(), y), pos2(chart.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(chart.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{alt:.0}°"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    // uren
    let mut h = t0 + Duration::minutes((60 - ((t0.timestamp() / 60 + o as i64) % 60)) % 60);
    while h <= t1 {
        let x = x_of(h);
        painter.line_segment(
            [pos2(x, chart.bottom()), pos2(x, chart.bottom() + 4.0)],
            Stroke::new(1.0, p.muted),
        );
        painter.text(
            pos2(x, chart.bottom() + 5.0),
            Align2::CENTER_TOP,
            hm(h, o),
            FontId::monospace(10.0),
            p.muted,
        );
        h += Duration::hours(1);
    }
    // maan
    if tl.moon_alt.iter().any(|&m| m > 0.0) {
        let pts: Vec<_> = tl
            .times
            .iter()
            .zip(&tl.moon_alt)
            .map(|(t, m)| pos2(x_of(*t), y_of(*m)))
            .collect();
        for seg in pts.windows(2) {
            if seg[0].y < chart.bottom() - 0.5 || seg[1].y < chart.bottom() - 0.5 {
                painter.extend(Shape::dashed_line(seg, Stroke::new(1.4, p.moon), 4.0, 3.0));
            }
        }
        if let Some((i, _)) = tl
            .moon_alt
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
        {
            painter.text(
                pts[i] + vec2(0.0, -4.0),
                Align2::CENTER_BOTTOM,
                tr!("maan {n}%", n = format!("{:.0}", tl.moon_illum)),
                FontId::proportional(10.5),
                p.moon,
            );
        }
    }
    // grens en hoogte per doel
    for c in &tl.targets {
        let col = target_color(p, c.block);
        let soft = col.gamma_multiply(0.55);
        let lim: Vec<_> = tl
            .times
            .iter()
            .zip(&c.limit)
            .map(|(t, l)| pos2(x_of(*t), y_of(*l)))
            .collect();
        for seg in lim.windows(2) {
            painter.extend(Shape::dashed_line(seg, Stroke::new(1.0, soft), 2.0, 3.0));
        }
        let line: Vec<_> = tl
            .times
            .iter()
            .zip(&c.alt)
            .filter(|(_, a)| **a > -1.0)
            .map(|(t, a)| pos2(x_of(*t), y_of(*a)))
            .collect();
        if line.len() > 1 {
            painter.add(Shape::line(line, Stroke::new(1.8, col)));
        }
        // dikker waar het blok gepland is
        if let Some((pa, pb)) = r
            .blocks
            .iter()
            .find(|b| b.index == c.block)
            .and_then(|b| b.planned)
        {
            let thick: Vec<_> = tl
                .times
                .iter()
                .zip(&c.alt)
                .filter(|(t, a)| **t >= pa && **t <= pb && **a > 0.0)
                .map(|(t, a)| pos2(x_of(*t), y_of(*a)))
                .collect();
            if thick.len() > 1 {
                painter.add(Shape::line(thick, Stroke::new(4.0, col)));
            }
        }
        // naam bij het hoogste punt
        if let Some((i, m)) = c.alt.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)) {
            if *m > 0.0 {
                painter.text(
                    pos2(x_of(tl.times[i]), y_of(*m) - 6.0),
                    Align2::CENTER_BOTTOM,
                    &c.name,
                    FontId::proportional(11.5),
                    col,
                );
            }
        }
    }
    // begin en einde van het plan
    for (t, label) in [(r.start, tr!("begin")), (r.end, tr!("einde"))] {
        let x = x_of(t);
        painter.line_segment(
            [pos2(x, chart.top() - 2.0), pos2(x, lanes_rect.bottom())],
            Stroke::new(1.2, p.accent),
        );
        painter.text(
            pos2(x, chart.top() - 3.0),
            Align2::CENTER_BOTTOM,
            format!("{label} {}", hm(t, o)),
            FontId::proportional(10.5),
            p.accent,
        );
    }
    // banen per doel
    for (li, b) in r.blocks.iter().enumerate() {
        let col = target_color(p, b.index);
        let y0 = lanes_rect.top() + 4.0 + li as f32 * lane_h;
        let row = Rect::from_min_max(pos2(chart.left(), y0), pos2(chart.right(), y0 + 12.0));
        painter.text(
            pos2(outer.left() + 2.0, row.center().y),
            Align2::LEFT_CENTER,
            trunc(&b.name, 13),
            FontId::proportional(11.0),
            p.ink,
        );
        painter.rect_filled(row, 2.0, p.surface2);
        if let Some((wa, wb)) = b.window {
            painter.rect_filled(
                Rect::from_min_max(pos2(x_of(wa), row.top()), pos2(x_of(wb), row.bottom())),
                2.0,
                col.gamma_multiply(0.22),
            );
        }
        if let Some((pa, pb)) = b.planned {
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(x_of(pa), row.top() + 2.0),
                    pos2(x_of(pb), row.bottom() - 2.0),
                ),
                2.0,
                col,
            );
        }
        if let Some(t) = b.transit {
            let x = x_of(t);
            painter.line_segment(
                [pos2(x, row.top() - 1.0), pos2(x, row.bottom() + 1.0)],
                Stroke::new(1.0, p.ink),
            );
        }
        if let Some(t) = b.flip_at {
            let c = pos2(x_of(t), row.center().y);
            painter.add(Shape::convex_polygon(
                vec![
                    c + vec2(0.0, -7.0),
                    c + vec2(6.0, 0.0),
                    c + vec2(0.0, 7.0),
                    c + vec2(-6.0, 0.0),
                ],
                p.flip,
                Stroke::new(1.0, p.page),
            ));
            // ook in de grafiek
            painter.line_segment(
                [pos2(c.x, chart.top()), pos2(c.x, chart.bottom())],
                Stroke::new(1.0, p.flip.gamma_multiply(0.7)),
            );
        }
        // wat de proefnacht deed
        if let Some(d) = dry {
            let mut runs: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
            for f in d.frames.iter().filter(|f| f.block == Some(b.index)) {
                let end = f.start + Duration::milliseconds((f.exposure_s * 1000.0) as i64);
                match runs.last_mut() {
                    Some(last) if (f.start - last.1).num_seconds() < 600 => last.1 = end,
                    _ => runs.push((f.start, end)),
                }
            }
            for (ra, rb) in runs {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(x_of(ra), row.bottom() + 2.0),
                        pos2(x_of(rb).max(x_of(ra) + 2.0), row.bottom() + 6.0),
                    ),
                    1.0,
                    p.ink.gamma_multiply(0.75),
                );
            }
        }
    }
    // tooltip: tijd en hoogtes
    if let Some(m) = resp.hover_pos() {
        if chart.contains(m) || lanes_rect.contains(m) {
            let f = ((m.x - chart.left()) / chart.width()).clamp(0.0, 1.0);
            let i = ((f * (tl.times.len() - 1) as f32).round() as usize).min(tl.times.len() - 1);
            painter.line_segment(
                [pos2(m.x, chart.top()), pos2(m.x, chart.bottom())],
                Stroke::new(1.0, p.muted),
            );
            let mut s = hm(tl.times[i], o);
            for c in &tl.targets {
                s.push_str(&format!(
                    "\n{}: {:.0}° ({} {:.0}°)",
                    c.name,
                    c.alt[i],
                    tr!("grens"),
                    c.limit[i]
                ));
            }
            s.push_str(&format!("\n{}: {:.0}°", tr!("Maan"), tl.moon_alt[i]));
            resp.on_hover_text(s);
        }
    }
}

fn legend(ui: &mut Ui, p: &Palette, a: &Analysis) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        let item = |ui: &mut Ui, shape: u8, c: Color32, text: &str| {
            // een geneste rij loopt niet vanzelf om: zelf meten en zo nodig een nieuwe regel
            let w = 23.0
                + ui.painter()
                    .layout_no_wrap(
                        text.to_string(),
                        egui::TextStyle::Body.resolve(ui.style()),
                        p.ink,
                    )
                    .size()
                    .x;
            if ui.available_size_before_wrap().x < w {
                ui.end_row();
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (r, _) = ui.allocate_exact_size(vec2(18.0, 12.0), Sense::hover());
                let pt = ui.painter();
                match shape {
                    0 => {
                        pt.rect_filled(r.shrink2(vec2(0.0, 2.0)), 2.0, c);
                    }
                    1 => {
                        pt.extend(Shape::dashed_line(
                            &[r.left_center(), r.right_center()],
                            Stroke::new(1.4, c),
                            3.0,
                            2.0,
                        ));
                    }
                    _ => {
                        let m = r.center();
                        pt.add(Shape::convex_polygon(
                            vec![
                                m + vec2(0.0, -6.0),
                                m + vec2(5.0, 0.0),
                                m + vec2(0.0, 6.0),
                                m + vec2(-5.0, 0.0),
                            ],
                            c,
                            Stroke::NONE,
                        ));
                    }
                }
                ui.label(RichText::new(text).size(11.5).color(p.muted));
            });
        };
        item(ui, 0, p.night, tr!("echt donker"));
        item(ui, 1, p.muted, tr!("grens (horizon, minimale hoogte)"));
        item(ui, 1, p.moon, tr!("maan"));
        item(ui, 0, p.muted.gamma_multiply(0.3), tr!("venster"));
        item(ui, 0, p.muted, tr!("gepland"));
        item(ui, 2, p.flip, tr!("meridian flip"));
        if a.report.blocks.iter().any(|b| b.transit.is_some()) {
            item(ui, 1, p.ink, tr!("doorgang (streepje)"));
        }
    });
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

// ───────────────────────────── Meldingen en tabel ─────────────────────────────

pub fn issue_icon(p: &Palette, l: IssueLevel) -> (&'static str, Color32) {
    match l {
        IssueLevel::Error => ("×", p.critical),
        IssueLevel::Warning => ("!", p.warning),
        IssueLevel::Info => ("i", p.muted),
    }
}

fn issues_card(ui: &mut Ui, p: &Palette, a: &Analysis) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Controle"));
        ui.add_space(4.0);
        if a.report.issues.is_empty() {
            notice(
                ui,
                p,
                NoticeKind::Good,
                tr!("Niets gevonden: het plan kan zo de nacht in."),
                None,
            );
            return;
        }
        let mut list: Vec<_> = a.report.issues.iter().collect();
        list.sort_by_key(|i| std::cmp::Reverse(i.level as u8));
        for i in list {
            // fouten en waarschuwingen als (compacte) melding, opmerkingen als tekst
            if i.level != IssueLevel::Info {
                super::editor::compact_notice(ui, p, i.level == IssueLevel::Error, &i.text);
                continue;
            }
            let (icon, col) = issue_icon(p, i.level);
            ui.horizontal_top(|ui| {
                ui.label(RichText::new(icon).strong().color(col).monospace());
                ui.add(
                    egui::Label::new(RichText::new(&i.text).color(
                        if i.level == IssueLevel::Info {
                            p.muted
                        } else {
                            p.ink
                        },
                    ))
                    .wrap(),
                );
            });
        }
    });
}

fn table_card(ui: &mut Ui, p: &Palette, a: &Analysis) {
    let r = &a.report;
    let o = r.utc_offset_min;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Per doel"));
        ui.add_space(4.0);
        let head = |ui: &mut Ui, t: &str| {
            ui.label(RichText::new(t).size(11.5).color(p.muted));
        };
        let span = |x: Option<(DateTime<Utc>, DateTime<Utc>)>| match x {
            Some((a, b)) => format!("{}–{}", hm(a, o), hm(b, o)),
            None => "—".to_string(),
        };
        egui::Grid::new("seq-check-table")
            .striped(true)
            .spacing(vec2(12.0, 5.0))
            .show(ui, |ui| {
                head(ui, tr!("Doel"));
                head(ui, tr!("Venster"));
                head(ui, tr!("Gepland"));
                head(ui, tr!("Doorgang"));
                head(ui, tr!("Flip"));
                head(ui, tr!("Lights"));
                head(ui, tr!("Belichting"));
                head(ui, tr!("Schijf"));
                ui.end_row();
                for b in &r.blocks {
                    ui.horizontal(|ui| {
                        dot(ui, target_color(p, b.index));
                        ui.label(RichText::new(trunc(&b.name, 18)).color(p.ink));
                    });
                    ui.monospace(span(b.window));
                    ui.monospace(span(b.planned));
                    ui.monospace(
                        b.transit
                            .map(|t| format!("{} ({:.0}°)", hm(t, o), b.max_alt_deg))
                            .unwrap_or_else(|| "—".into()),
                    );
                    ui.label(
                        RichText::new(b.flip_at.map(|t| hm(t, o)).unwrap_or_else(|| "—".into()))
                            .monospace()
                            .color(if b.flip_at.is_some() { p.flip } else { p.muted }),
                    );
                    ui.label(
                        RichText::new(format!("{}/{}", b.frames, b.frames_requested))
                            .monospace()
                            .color(if b.frames >= b.frames_requested {
                                p.ink
                            } else {
                                p.warning
                            }),
                    );
                    ui.monospace(dur(b.integration_s));
                    ui.monospace(gb(b.bytes));
                    ui.end_row();
                }
                let integ: f64 = r.blocks.iter().map(|b| b.integration_s).sum();
                let frames: u32 = r.blocks.iter().map(|b| b.frames).sum();
                let req: u32 = r.blocks.iter().map(|b| b.frames_requested).sum();
                ui.label(RichText::new(tr!("Totaal")).strong().color(p.ink));
                ui.label("");
                ui.label("");
                ui.label("");
                ui.label("");
                ui.label(
                    RichText::new(format!("{frames}/{req}"))
                        .monospace()
                        .strong(),
                );
                ui.label(RichText::new(dur(integ)).monospace().strong());
                ui.label(RichText::new(gb(r.disk_bytes)).monospace().strong())
                    .on_hover_text(tr!("Met de darks aan het eind"));
                ui.end_row();
            });
    });
}

// ───────────────────────────── Proefdraaien ─────────────────────────────

fn dry_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, a: &Analysis) {
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Proefdraaien"));
        ui.add_space(2.0);
        help_text(ui, p, tr!(
                    "De hele nacht tegen de simulator, in versneld tempo: richten, centreren, geleiden, flips, darks. Er wordt niets bewaard en je apparatuur doet niets."
                ));
        ui.add_space(6.0);
        let running = sh.seq.dry_running;
        ui.horizontal(|ui| {
            let b = btn(ui, p, BtnKind::Primary, !running && !sh.seq.running(), if sh.seq.dry.is_some() { tr!("Opnieuw proefdraaien") } else { tr!("Proefdraaien") });
            if b.clicked() {
                sh.seq_dry_run(&ctx);
            }
            if running {
                crate::fx::orbit_spinner(ui, p, 18.0);
            }
            if sh.seq.running() {
                ui.label(RichText::new(tr!("Niet terwijl de nacht loopt.")).size(12.0).color(p.muted));
            }
        });
        let o = a.report.utc_offset_min;
        if running {
            ui.add_space(6.0);
            let (start, end) = (a.report.start, a.report.end);
            let now = sh.seq.dry_events.last().map(|e| e.time).unwrap_or(start);
            let f = ((now - start).num_seconds() as f32
                / (end - start).num_seconds().max(1) as f32)
                .clamp(0.0, 1.0);
            crate::fx::progress_bar(ui, p, Some(f), &tr!("proefnacht om {t}", t = hm(now, o)));
            ui.add_space(4.0);
            let rows = condense(&sh.seq.dry_events);
            for row in rows.iter().rev().take(8).rev() {
                log_row(ui, p, row, o);
            }
            return;
        }
        if let Some(e) = &sh.seq.dry_error {
            ui.add_space(6.0);
            notice(ui, p, NoticeKind::Error, &tr!("Proefdraaien mislukt: {e}", e = e.clone()), None);
        }
        let Some(d) = sh.seq.dry.as_ref() else {
            return;
        };
        ui.add_space(8.0);
        let (col, text) = match &d.outcome {
            Some(oc @ nachtwacht_sequence::Outcome::Completed) => (p.good, oc.describe()),
            Some(oc) => (p.warning, oc.describe()),
            None => (p.warning, tr!("De proefnacht is niet afgelopen.").to_string()),
        };
        ui.horizontal(|ui| {
            dot(ui, col);
            ui.label(RichText::new(text).strong().color(p.ink));
        });
        ui.label(
            RichText::new(tr!(
                "{n} opnames bewaard (met darks), {r} overgedaan · gerekend in {s} s",
                n = d.frames_saved,
                r = d.frames_retaken,
                s = format!("{:.1}", d.wall_s)
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.add_space(6.0);
        egui::Grid::new("seq-dry-blocks")
            .spacing(vec2(10.0, 4.0))
            .show(ui, |ui| {
                for (i, b) in d.blocks.iter().enumerate() {
                    ui.horizontal(|ui| {
                        dot(ui, target_color(p, i));
                        ui.label(RichText::new(trunc(&b.name, 16)).color(p.ink));
                    });
                    ui.monospace(tr!("{n} lights · {t}", n = b.frames, t = dur(b.integration_s)));
                    let why = b.reason.clone().unwrap_or_else(|| {
                        if b.finished {
                            tr!("klaar").to_string()
                        } else {
                            String::new()
                        }
                    });
                    ui.label(RichText::new(trunc(&why, 30)).size(12.0).color(p.muted))
                        .on_hover_text(why);
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        egui::CollapsingHeader::new(RichText::new(tr!("Verloop van de proefnacht")).color(p.ink))
            .id_salt("seq-dry-log")
            .default_open(true)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("seq-dry-scroll")
                    .max_height(260.0)
                    .min_scrolled_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for row in condense(&d.events) {
                            log_row(ui, p, &row, o);
                        }
                    });
            });
    });
}

/// Een regel uit het samengevatte verloop: tijd(en), bolletje, tekst.
pub fn log_row(ui: &mut Ui, p: &Palette, row: &super::Row, o: i32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let t = match row.until {
            Some(u) => format!("{}–{}", hm(row.time, o), hm(u, o)),
            None => format!("{}      ", hm(row.time, o)),
        };
        ui.label(RichText::new(t).monospace().size(11.5).color(p.muted));
        let col = match row.level {
            Level::Info => p.ink,
            Level::Warn => p.warning,
            Level::Error => p.critical,
        };
        ui.add(egui::Label::new(RichText::new(&row.text).size(12.5).color(col)).wrap());
    });
}
