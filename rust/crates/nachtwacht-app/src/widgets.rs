//! Zelfgetekende onderdelen: kaarten, kerncijfers, scoremeter, maanfase en grafieken.

use crate::theme::{status, Palette};
use chrono::{DateTime, Local, Utc};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Shape, Stroke,
    Ui,
};
use nachtwacht_core::astro::{Night, TargetPlan};
use nachtwacht_core::weather::Hour;
use nachtwacht_i18n::tr;
use std::f32::consts::PI;

pub fn local(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

pub fn local_opt(t: Option<DateTime<Utc>>) -> String {
    t.map(local).unwrap_or_else(|| "–".into())
}

const DAYS: [&str; 7] = [
    nachtwacht_i18n::n_("ma"),
    nachtwacht_i18n::n_("di"),
    nachtwacht_i18n::n_("wo"),
    nachtwacht_i18n::n_("do"),
    nachtwacht_i18n::n_("vr"),
    nachtwacht_i18n::n_("za"),
    nachtwacht_i18n::n_("zo"),
];

pub fn weekday(t: DateTime<Utc>) -> &'static str {
    use chrono::Datelike;
    nachtwacht_i18n::t(DAYS[t.with_timezone(&Local).weekday().num_days_from_monday() as usize])
}

const MONTHS: [&str; 12] = [
    nachtwacht_i18n::n_("jan"),
    nachtwacht_i18n::n_("feb"),
    nachtwacht_i18n::n_("mrt"),
    nachtwacht_i18n::n_("apr"),
    nachtwacht_i18n::n_("mei"),
    nachtwacht_i18n::n_("jun"),
    nachtwacht_i18n::n_("jul"),
    nachtwacht_i18n::n_("aug"),
    nachtwacht_i18n::n_("sep"),
    nachtwacht_i18n::n_("okt"),
    nachtwacht_i18n::n_("nov"),
    nachtwacht_i18n::n_("dec"),
];

fn month(m0: u32) -> &'static str {
    nachtwacht_i18n::t(MONTHS[m0 as usize])
}

/// Bv. "Nacht van do 17 op vr 18 dec" (of "… 31 dec op vr 1 jan").
pub fn night_label(evening: DateTime<Utc>, morning: DateTime<Utc>) -> String {
    use chrono::Datelike;
    let (a, b) = (evening.with_timezone(&Local), morning.with_timezone(&Local));
    let first = if a.month() == b.month() {
        format!("{} {}", weekday(evening), a.day())
    } else {
        format!("{} {} {}", weekday(evening), a.day(), month(a.month0()))
    };
    tr!(
        "Nacht van {first} op {a} {a2} {a3}",
        first = first,
        a = weekday(morning),
        a2 = b.day(),
        a3 = month(b.month0())
    )
}

/// Gekleurd statusbolletje in de tekstregel.
pub fn dot(ui: &mut Ui, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    ui.painter().circle_filled(r.center(), 4.0, c);
}

/// Vinkvakje met een duidelijk zichtbare rand (het standaardvakje valt weg op de kaarten).
pub fn check(
    ui: &mut Ui,
    p: &Palette,
    on: &mut bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    ui.scope(|ui| {
        let v = &mut ui.visuals_mut().widgets;
        v.inactive.bg_stroke = Stroke::new(1.5, p.muted);
        v.inactive.bg_fill = p.page;
        v.inactive.weak_bg_fill = p.page;
        v.hovered.bg_stroke = Stroke::new(1.5, p.accent);
        ui.spacing_mut().icon_width = 16.0;
        ui.spacing_mut().icon_width_inner = 9.0;
        ui.checkbox(on, text)
    })
    .inner
}

pub fn card(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(16, 14))
}

/// Sectielabel: klein, monospace, in hoofdletters (zoals op nightgazer.space).
pub fn section(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(text.to_uppercase())
            .size(10.5)
            .family(egui::FontFamily::Monospace)
            .color(p.muted),
    );
}

pub fn page_header(ui: &mut Ui, p: &Palette, title: &str, sub: &str) {
    ui.label(
        RichText::new(title)
            .size(22.0)
            .family(crate::theme::semibold())
            .color(p.ink),
    );
    ui.label(RichText::new(sub).size(13.0).color(p.muted));
    ui.add_space(10.0);
}

/// Kaartje met een kerncijfer: label, grote waarde, toelichting en een statusbolletje.
pub fn kpi(ui: &mut Ui, p: &Palette, label: &str, value: &str, sub: &str, dot: Option<Color32>) {
    card(p).show(ui, |ui| {
        ui.set_min_height(78.0);
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, label);
            if let Some(c) = dot {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, c);
                });
            }
        });
        ui.label(
            RichText::new(value)
                .size(20.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(p.muted)).truncate());
    });
}

/// Kaartje met een kerncijfer dat nog laadt: het label en schimmerende plaatshouders.
pub fn kpi_loading(ui: &mut Ui, p: &Palette, label: &str) {
    card(p).show(ui, |ui| {
        ui.set_min_height(78.0);
        ui.set_width(ui.available_width());
        section(ui, p, label);
        ui.add_space(4.0);
        crate::fx::skeleton(ui, p, vec2(90.0, 20.0));
        crate::fx::skeleton(ui, p, vec2((ui.available_width() * 0.8).min(200.0), 10.0));
    });
}

/// Ronde meter 0..100.
pub fn score_ring(ui: &mut Ui, p: &Palette, score: Option<f64>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    // de score telt op vanaf 0 als het scherm verschijnt of de score verandert
    let id = ui.scope_id().with("score-ring");
    let started: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    ui.data_mut(|d| d.insert_temp(id, true));
    let score = score.map(|s| {
        let target = if started { s as f32 } else { 0.0 };
        ui.ctx().animate_value_with_time(id.with("v"), target, 0.9) as f64
    });
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let r = size / 2.0 - 10.0;
    let arc = |frac: f32| -> Vec<egui::Pos2> {
        let start = 0.75 * PI; // linksonder, met de klok mee over 270°
        let n = 64;
        (0..=n)
            .map(|i| {
                let a = start + 1.5 * PI * frac * i as f32 / n as f32;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect()
    };
    painter.add(Shape::line(arc(1.0), Stroke::new(6.0, p.surface3)));
    if let Some(s) = score {
        let (col, _) = status(p, s);
        painter.add(Shape::line(
            arc((s as f32 / 100.0).max(0.02)),
            Stroke::new(6.0, col),
        ));
    }
    let txt = score
        .map(|s| format!("{s:.0}"))
        .unwrap_or_else(|| "–".into());
    painter.text(
        c - vec2(0.0, 6.0),
        Align2::CENTER_CENTER,
        txt,
        FontId::proportional(34.0),
        p.ink,
    );
    painter.text(
        c + vec2(0.0, 22.0),
        Align2::CENTER_CENTER,
        tr!("VAN 100"),
        FontId::proportional(10.5),
        p.muted,
    );
}

fn x_of(t: DateTime<Utc>, n: &Night, r: Rect) -> f32 {
    let t0 = n.sunset.timestamp() as f32;
    let t1 = n.sunrise.timestamp() as f32;
    r.left() + (t.timestamp() as f32 - t0) / (t1 - t0) * r.width()
}

fn night_background(painter: &egui::Painter, p: &Palette, n: &Night, r: Rect) {
    painter.rect_filled(r, CornerRadius::same(8), p.twilight);
    if let (Some(a), Some(b)) = (n.dark_start, n.dark_end) {
        let x0 = x_of(a, n, r).max(r.left());
        let x1 = x_of(b, n, r).min(r.right());
        painter.rect_filled(
            Rect::from_x_y_ranges(x0..=x1, r.y_range()),
            CornerRadius::ZERO,
            p.night,
        );
    }
}

fn hour_axis(painter: &egui::Painter, p: &Palette, n: &Night, r: Rect) {
    let mut t = n.sunset.with_timezone(&Local);
    use chrono::Timelike;
    t = t.with_minute(0).unwrap().with_second(0).unwrap() + chrono::Duration::hours(1);
    while t.with_timezone(&Utc) < n.sunrise {
        if t.hour().is_multiple_of(2) {
            let x = x_of(t.with_timezone(&Utc), n, r);
            painter.text(
                pos2(x, r.bottom() + 6.0),
                Align2::CENTER_TOP,
                t.format("%H:%M").to_string(),
                FontId::proportional(11.0),
                p.muted,
            );
        }
        t += chrono::Duration::hours(1);
    }
}

/// Bewolking per uur over de nacht, met schemering/donker en eronder de score per uur.
pub fn night_chart(ui: &mut Ui, p: &Palette, n: &Night, hours: &[Hour], height: f32) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(44.0, 8.0), outer.max - vec2(8.0, 46.0));
    night_background(&painter, p, n, r);
    painter.text(
        pos2(r.left() - 8.0, r.bottom() + 27.0),
        Align2::RIGHT_CENTER,
        tr!("score"),
        FontId::proportional(10.5),
        p.muted,
    );
    for v in [0.0, 50.0, 100.0] {
        let y = r.bottom() - v / 100.0 * r.height();
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(r.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.0}%"),
            FontId::proportional(11.0),
            p.muted,
        );
    }
    // staafjes bewolking
    let mut hover: Option<&Hour> = None;
    let slot = r.width() * 3600.0 / (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    for h in hours {
        let bw = (slot * 0.62).max(3.0);
        // staafje midden in zijn uur; uren die buiten de nacht vallen niet tekenen
        let x = x_of(h.time, n, r) + slot / 2.0 - bw / 2.0;
        if x < r.left() - 1.0 || x + bw > r.right() + 1.0 {
            continue;
        }
        let x0 = x;
        let top = r.bottom() - (h.cloud as f32 / 100.0) * r.height();
        let bar = Rect::from_x_y_ranges(x0..=x0 + bw, top..=r.bottom());
        let (col, _) = status(p, h.score() as f64);
        painter.rect_filled(bar, CornerRadius::same(3), p.series1.gamma_multiply(0.85));
        painter.rect_filled(
            Rect::from_x_y_ranges(x0..=x0 + bw, (r.bottom() + 24.0)..=(r.bottom() + 30.0)),
            CornerRadius::same(2),
            col,
        );
        if resp
            .hover_pos()
            .is_some_and(|m| m.x >= x0 && m.x <= x0 + bw)
        {
            hover = Some(h);
        }
    }
    hour_axis(&painter, p, n, r);
    if let Some(h) = hover {
        let (_, w) = status(p, h.score() as f64);
        resp.on_hover_text(tr!("{a}: {w} (score {a2})\nBewolking {a3}% (laag {a4}, midden {a5}, hoog {a6})\n{a7}° / dauwpunt {a8}°, wind {a9} km/u", a = local(h.time), w = w, a2 = h.score(), a3 = format!("{:.0}", h.cloud), a4 = format!("{:.0}", h.low), a5 = format!("{:.0}", h.mid), a6 = format!("{:.0}", h.high), a7 = format!("{:.0}", h.temp), a8 = format!("{:.0}", h.dew), a9 = format!("{:.0}", h.wind)));
    }
}

/// Hoogte van een doel door de nacht, met balkonhorizon, maan en meridian flip.
pub fn altitude_chart(
    ui: &mut Ui,
    p: &Palette,
    n: &Night,
    plan: &TargetPlan,
    horizon: &[[f64; 2]],
    height: f32,
) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(40.0, 10.0), outer.max - vec2(8.0, 48.0));
    night_background(&painter, p, n, r);
    let y_of = |alt: f64| r.bottom() - (alt.clamp(0.0, 90.0) as f32 / 90.0) * r.height();
    for v in [0.0, 30.0, 60.0, 90.0] {
        let y = y_of(v);
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(r.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.0}°"),
            FontId::proportional(11.0),
            p.muted,
        );
    }
    // balkonhorizon onder de curve (op de azimut van het doel)
    let hz: Vec<egui::Pos2> = plan
        .curve
        .iter()
        .map(|(t, _, az)| {
            pos2(
                x_of(*t, n, r),
                y_of(nachtwacht_core::astro::horizon_alt(horizon, *az)),
            )
        })
        .collect();
    for w in hz.windows(2) {
        let quad = vec![
            w[0],
            w[1],
            pos2(w[1].x, r.bottom()),
            pos2(w[0].x, r.bottom()),
        ];
        painter.add(Shape::convex_polygon(
            quad,
            p.horizon.gamma_multiply(0.18),
            Stroke::NONE,
        ));
    }
    painter.add(Shape::dashed_line(
        &hz,
        Stroke::new(1.5, p.horizon),
        6.0,
        4.0,
    ));
    // maan
    let moon: Vec<_> = n
        .moon_alt
        .iter()
        .filter(|(_, a)| *a > 0.0)
        .map(|(t, a)| pos2(x_of(*t, n, r), y_of(*a)))
        .collect();
    if moon.len() > 1 {
        painter.add(Shape::dashed_line(
            &moon,
            Stroke::new(1.2, p.moon),
            3.0,
            3.0,
        ));
    }
    // doel
    let pts: Vec<_> = plan
        .curve
        .iter()
        .filter(|c| c.1 > 0.0)
        .map(|(t, a, _)| pos2(x_of(*t, n, r), y_of(*a)))
        .collect();
    painter.add(Shape::line(pts, Stroke::new(2.5, p.series1)));
    if let Some(tr) = plan.transit.filter(|t| *t >= n.sunset && *t <= n.sunrise) {
        let x = x_of(tr, n, r);
        painter.add(Shape::dashed_line(
            &[pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(1.2, p.flip),
            4.0,
            3.0,
        ));
        let y = y_of(plan.transit_alt.min(plan.max_alt));
        painter.circle_filled(pos2(x, y), 5.0, p.flip);
        painter.text(
            pos2(x + 8.0, y - 10.0),
            Align2::LEFT_CENTER,
            tr!("flip {a}", a = local(tr)),
            FontId::proportional(11.0),
            p.ink,
        );
    }
    hour_axis(&painter, p, n, r);
    // legenda
    let mut x = r.left();
    let y = outer.bottom() - 10.0;
    for (name, col) in [
        (plan.target.name.as_str(), p.series1),
        (tr!("Balkonhorizon"), p.horizon),
        (tr!("Maan"), p.moon),
        (tr!("Meridian flip"), p.flip),
    ] {
        painter.line_segment([pos2(x, y), pos2(x + 14.0, y)], Stroke::new(2.0, col));
        let g = painter.text(
            pos2(x + 20.0, y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(11.0),
            p.muted,
        );
        x = g.right() + 18.0;
    }
}

/// Beeldveld van de camera met de grootte van het doel erin (schematisch, noord boven).
pub fn fov_preview(ui: &mut Ui, p: &Palette, plan: &TargetPlan, fov: (f64, f64), height: f32) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, CornerRadius::same(10), p.night);
    // ster-achtige stipjes (vast patroon)
    let mut s: u32 = 12345;
    for _ in 0..140 {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let x = outer.left() + (s >> 8) as f32 % outer.width();
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let y = outer.top() + (s >> 8) as f32 % outer.height();
        painter.circle_filled(pos2(x, y), 0.8, p.muted.gamma_multiply(0.5));
    }
    let t = &plan.target;
    let span_w = (fov.0 * 1.35).max(t.size_w / 60.0 * 1.15);
    let scale = (outer.width() as f64 - 20.0) / span_w;
    let scale =
        scale.min((outer.height() as f64 - 20.0) / (fov.1 * 1.35).max(t.size_h / 60.0 * 1.15));
    let c = outer.center();
    let ow = (t.size_w / 60.0 * scale) as f32;
    let oh = (t.size_h / 60.0 * scale) as f32;
    let n = 48;
    let blob: Vec<_> = (0..n)
        .map(|i| {
            let a = 2.0 * PI * i as f32 / n as f32;
            c + vec2(ow / 2.0 * a.cos(), oh / 2.0 * a.sin())
        })
        .collect();
    painter.add(Shape::convex_polygon(
        blob,
        p.accent2.gamma_multiply(0.25),
        Stroke::new(1.0, p.accent2.gamma_multiply(0.6)),
    ));
    let fw = (fov.0 * scale) as f32;
    let fh = (fov.1 * scale) as f32;
    let frame = Rect::from_center_size(c, vec2(fw, fh));
    painter.rect_stroke(
        frame,
        CornerRadius::ZERO,
        Stroke::new(1.5, p.accent),
        egui::StrokeKind::Middle,
    );
    painter.text(
        frame.left_top() + vec2(6.0, 6.0),
        Align2::LEFT_TOP,
        tr!(
            "Beeldveld {a}° × {a2}°",
            a = format!("{:.2}", fov.0),
            a2 = format!("{:.2}", fov.1)
        ),
        FontId::proportional(11.0),
        p.accent,
    );
    painter.text(
        outer.right_bottom() - vec2(12.0, 26.0),
        Align2::CENTER_CENTER,
        "N",
        FontId::proportional(11.0),
        p.ink,
    );
    painter.text(
        outer.right_bottom() - vec2(32.0, 10.0),
        Align2::CENTER_CENTER,
        "O",
        FontId::proportional(11.0),
        p.ink,
    );
}

const COMPASS: [&str; 8] = [
    "N",
    nachtwacht_i18n::n_("NO"),
    nachtwacht_i18n::n_("O"),
    nachtwacht_i18n::n_("ZO"),
    nachtwacht_i18n::n_("Z"),
    nachtwacht_i18n::n_("ZW"),
    "W",
    "NW",
];

/// Horizon tekenen: per richting (elke 22,5°) de laagste bruikbare hoogte. Klik of sleep in de
/// grafiek om een richting hoger of lager te zetten. Geeft `true` als het profiel veranderde;
/// het wordt dan opgeslagen als 16 punten.
pub fn horizon_editor(ui: &mut Ui, p: &Palette, horizon: &mut Vec<[f64; 2]>, height: f32) -> bool {
    use nachtwacht_core::astro::horizon_alt;
    const N: usize = 16;
    const TOP: f64 = 60.0;
    let mut alts: Vec<f64> = (0..N)
        .map(|i| horizon_alt(horizon, i as f64 * 360.0 / N as f64))
        .collect();
    let w = ui.available_width();
    let (resp, painter) = ui.allocate_painter(vec2(w, height), Sense::click_and_drag());
    let rect = resp.rect;
    let plot = Rect::from_min_max(
        pos2(rect.left() + 30.0, rect.top() + 6.0),
        pos2(rect.right() - 8.0, rect.bottom() - 20.0),
    );
    let x_of = |az: f64| plot.left() + (az / 360.0) as f32 * plot.width();
    let y_of = |alt: f64| plot.bottom() - (alt.clamp(0.0, TOP) / TOP) as f32 * plot.height();
    painter.rect_filled(plot, CornerRadius::same(2), p.night);
    for a in [0.0, 15.0, 30.0, 45.0, 60.0] {
        let y = y_of(a);
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{a:.0}°"),
            FontId::proportional(10.5),
            p.muted,
        );
    }
    for (i, name) in COMPASS.iter().enumerate() {
        let x = x_of(i as f64 * 45.0);
        painter.line_segment(
            [pos2(x, plot.top()), pos2(x, plot.bottom())],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(x, plot.bottom() + 4.0),
            Align2::CENTER_TOP,
            nachtwacht_i18n::t(name),
            FontId::proportional(10.5),
            p.muted,
        );
    }
    // klikken of slepen: de dichtstbijzijnde richting krijgt de hoogte onder de muis
    let mut changed = false;
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.is_pointer_button_down_on() && plot.expand(12.0).contains(pos) {
            let az = ((pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0) as f64 * 360.0;
            let i = ((az / (360.0 / N as f64)).round() as usize) % N;
            let alt = (((plot.bottom() - pos.y) / plot.height()) as f64 * TOP)
                .clamp(0.0, TOP)
                .round();
            if (alts[i] - alt).abs() > 0.1 {
                alts[i] = alt;
                changed = true;
            }
        }
    }
    let pts: Vec<egui::Pos2> = (0..=N)
        .map(|i| pos2(x_of(i as f64 * 360.0 / N as f64), y_of(alts[i % N])))
        .collect();
    // gevulde vorm per strook (een concave polygoon tekent egui niet goed)
    for wnd in pts.windows(2) {
        let (a, b) = (wnd[0], wnd[1]);
        painter.add(Shape::convex_polygon(
            vec![a, b, pos2(b.x, plot.bottom()), pos2(a.x, plot.bottom())],
            p.horizon.gamma_multiply(0.22),
            Stroke::NONE,
        ));
    }
    painter.add(Shape::line(pts.clone(), Stroke::new(2.0, p.horizon)));
    for pt in &pts[..N] {
        painter.circle_filled(*pt, 4.0, p.horizon);
    }
    if let Some(h) = resp.hover_pos().filter(|h| plot.contains(*h)) {
        let az = ((h.x - plot.left()) / plot.width()) as f64 * 360.0;
        let i = ((az / (360.0 / N as f64)).round() as usize) % N;
        let dir = i as f64 * 360.0 / N as f64;
        painter.circle_stroke(pts[i], 7.0, Stroke::new(1.5, p.ink));
        resp.clone().on_hover_text(tr!(
            "{dir}°{a}: vrij boven {a2}°",
            dir = format!("{:.1}", dir),
            a = if i.is_multiple_of(2) {
                format!(" ({})", nachtwacht_i18n::t(COMPASS[i / 2]))
            } else {
                String::new()
            },
            a2 = format!("{:.0}", alts[i])
        ));
    }
    if changed {
        *horizon = (0..N)
            .map(|i| [i as f64 * 360.0 / N as f64, alts[i]])
            .collect();
    }
    changed
}

/// In- en uitzoomen op een beeld: `level` 1 = het hele beeld, `center` in beeldcoördinaten
/// (0..1). Muiswiel = zoomen rond de muis, slepen = verschuiven, dubbelklik = passend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub level: f32,
    pub center: egui::Vec2,
}

impl Default for Zoom {
    fn default() -> Self {
        Self {
            level: 1.0,
            center: vec2(0.5, 0.5),
        }
    }
}

impl Zoom {
    pub const MAX: f32 = 16.0;

    fn clamp(&mut self) {
        self.level = self.level.clamp(1.0, Self::MAX);
        let half = 0.5 / self.level;
        self.center.x = self.center.x.clamp(half, 1.0 - half);
        self.center.y = self.center.y.clamp(half, 1.0 - half);
    }

    /// Het zichtbare deel van het beeld (uv-coördinaten).
    pub fn uv(&self) -> Rect {
        let mut z = *self;
        z.clamp();
        let s = 1.0 / z.level;
        Rect::from_center_size(pos2(z.center.x, z.center.y), vec2(s, s))
    }

    /// Positie op het scherm -> uv-coördinaat in het beeld.
    pub fn screen_to_uv(&self, rect: Rect, pos: egui::Pos2) -> egui::Pos2 {
        let uv = self.uv();
        let f = (pos - rect.min) / rect.size();
        uv.min + f * uv.size()
    }

    /// Zoomen naar `level` met het punt onder `anchor` (scherm) op dezelfde plek.
    pub fn zoom_at(&mut self, rect: Rect, anchor: egui::Pos2, level: f32) {
        let at = self.screen_to_uv(rect, anchor);
        let f = (anchor - rect.min) / rect.size();
        self.level = level.clamp(1.0, Self::MAX);
        let s = 1.0 / self.level;
        self.center = vec2(at.x - (f.x - 0.5) * s, at.y - (f.y - 0.5) * s);
        self.clamp();
    }

    /// Muiswiel, slepen (als `pan`) en dubbelklik verwerken. Geeft `true` als er iets veranderde.
    pub fn handle(&mut self, ui: &Ui, resp: &egui::Response, rect: Rect, pan: bool) -> bool {
        let before = *self;
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 400.0);
            if dy.abs() > 0.0 {
                if let Some(pos) = resp.hover_pos() {
                    self.zoom_at(rect, pos, self.level * (dy * 0.003).exp());
                }
                ui.ctx()
                    .input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        // spatie of middenknop: altijd verschuiven, ook als slepen iets anders doet
        let force = ui.input(|i| i.key_down(egui::Key::Space))
            || resp.dragged_by(egui::PointerButton::Middle);
        if (pan || force) && resp.dragged() && self.level > 1.0 {
            self.center -= resp.drag_delta() / rect.size() / self.level;
            self.clamp();
        }
        if resp.double_clicked() {
            *self = Zoom::default();
        }
        *self != before
    }

    /// Sneltoetsen: Ctrl + en Ctrl − zoomen rond het midden, Ctrl+0 = passend, Ctrl+1 = 1:1
    /// (`one_to_one` = het zoomniveau waarbij één beeldpixel één schermpixel is).
    pub fn keys(&mut self, ctx: &egui::Context, one_to_one: Option<f32>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let c = egui::Modifiers::COMMAND;
        let press = |k: egui::Key| ctx.input_mut(|i| i.consume_key(c, k));
        if press(egui::Key::Plus) || press(egui::Key::Equals) {
            self.level = (self.level * 1.5).min(Self::MAX);
            self.clamp();
        }
        if press(egui::Key::Minus) {
            self.level = (self.level / 1.5).max(1.0);
            self.clamp();
        }
        if press(egui::Key::Num0) {
            *self = Zoom::default();
        }
        if press(egui::Key::Num1) {
            if let Some(l) = one_to_one {
                self.level = l;
                self.clamp();
            }
        }
    }

    /// Korte uitleg plus zoomniveau, voor onder het beeld.
    pub fn status(&self) -> String {
        if self.level <= 1.001 {
            tr!("Muiswiel = inzoomen").into()
        } else {
            tr!(
                "Zoom {a}× · slepen = verschuiven · dubbelklik = passend",
                a = format!("{:.1}", self.level)
            )
        }
    }
}

/// Ruimte voor een beeld: de resterende hoogte van het venster, minstens `min`.
pub fn remaining_height(ui: &Ui, reserve: f32, min: f32) -> f32 {
    (ui.clip_rect().bottom() - ui.cursor().top() - reserve).max(min)
}

/// Tijdvakken (van, tot).
pub type Spans = Vec<(DateTime<Utc>, DateTime<Utc>)>;
/// Een rij in het nachtplan: naam, bruikbare tijd, ingeplande tijd.
pub type PlanRow = (String, Spans, Spans);

/// Nachtplan als tijdlijn: één rij per doel, het blok waarin het aan de beurt is, en dun
/// de rest van zijn bruikbare tijd.
pub fn plan_chart(ui: &mut Ui, p: &Palette, n: &Night, rows: &[PlanRow]) {
    let row_h = 26.0;
    let height = 26.0 + rows.len() as f32 * row_h;
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(110.0, 0.0), outer.max - vec2(8.0, 22.0));
    night_background(&painter, p, n, r);
    for (i, (name, usable, slots)) in rows.iter().enumerate() {
        let y = r.top() + (i as f32 + 0.5) * row_h;
        painter.text(
            pos2(outer.left(), y),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.5),
            p.ink,
        );
        for (a, b) in usable {
            let band =
                Rect::from_x_y_ranges(x_of(*a, n, r)..=x_of(*b, n, r), (y - 2.0)..=(y + 2.0));
            painter.rect_filled(band, CornerRadius::same(2), p.series1.gamma_multiply(0.35));
        }
        for (a, b) in slots {
            let band =
                Rect::from_x_y_ranges(x_of(*a, n, r)..=x_of(*b, n, r), (y - 8.0)..=(y + 8.0));
            painter.rect_filled(band, CornerRadius::same(4), p.series1);
            let label = format!("{} – {}", local(*a), local(*b));
            if band.width() > 90.0 {
                painter.text(
                    band.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::monospace(10.5),
                    Color32::from_rgb(11, 11, 20),
                );
            }
        }
    }
    hour_axis(&painter, p, n, r);
}

/// Eenvoudige lijngrafiek over de tijd (guiding, HFR): één reeks, een stippellijn voor de
/// grens en tijdlabels onderaan. Punten zonder waarde worden overgeslagen.
pub fn time_series(
    ui: &mut Ui,
    p: &Palette,
    points: &[(DateTime<Utc>, f64)],
    limit: Option<f64>,
    unit: &str,
    height: f32,
) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(40.0, 6.0), outer.max - vec2(6.0, 20.0));
    if points.len() < 2 {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("Nog te weinig metingen"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    let t0 = points[0].0;
    let t1 = points[points.len() - 1].0;
    let span = (t1 - t0).num_seconds().max(1) as f32;
    let top = points
        .iter()
        .map(|x| x.1)
        .chain(limit)
        .fold(0.0f64, f64::max)
        .max(0.1)
        * 1.15;
    let x_of = |t: DateTime<Utc>| r.left() + (t - t0).num_seconds() as f32 / span * r.width();
    let y_of = |v: f64| r.bottom() - (v / top) as f32 * r.height();
    for v in [0.0, top / 2.0] {
        let y = y_of(v);
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(r.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.1}{unit}"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    if let Some(l) = limit {
        let y = y_of(l);
        painter.extend(Shape::dashed_line(
            &[pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.muted),
            5.0,
            4.0,
        ));
    }
    let line: Vec<_> = points
        .iter()
        .map(|(t, v)| pos2(x_of(*t), y_of(*v)))
        .collect();
    painter.add(Shape::line(line.clone(), Stroke::new(1.6, p.series1)));
    if points.len() <= 60 {
        for q in &line {
            painter.circle_filled(*q, 2.2, p.series1);
        }
    }
    for (t, align) in [(t0, Align2::LEFT_TOP), (t1, Align2::RIGHT_TOP)] {
        painter.text(
            pos2(x_of(t), r.bottom() + 5.0),
            align,
            local(t),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    if let Some(m) = resp.hover_pos() {
        if let Some((t, v)) = points
            .iter()
            .min_by(|a, b| (x_of(a.0) - m.x).abs().total_cmp(&(x_of(b.0) - m.x).abs()))
        {
            painter.circle_stroke(pos2(x_of(*t), y_of(*v)), 4.0, Stroke::new(1.5, p.ink));
            resp.on_hover_text(format!("{}: {v:.2}{unit}", local(*t)));
        }
    }
}

/// Temperatuur en dauwpunt per uur: één as in °C, twee lijnen met de naam aan het eind.
pub fn temp_chart(ui: &mut Ui, p: &Palette, n: &Night, hours: &[Hour], height: f32) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(36.0, 8.0), outer.max - vec2(74.0, 26.0));
    night_background(&painter, p, n, r);
    if hours.is_empty() {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("Nog geen weerdata"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    let lo = hours
        .iter()
        .map(|h| h.temp.min(h.dew))
        .fold(f64::INFINITY, f64::min)
        .floor()
        - 1.0;
    let hi = hours
        .iter()
        .map(|h| h.temp.max(h.dew))
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil()
        + 1.0;
    let y_of = |v: f64| r.bottom() - ((v - lo) / (hi - lo).max(1.0)) as f32 * r.height();
    let step = ((hi - lo) / 3.0).ceil().max(1.0);
    let mut v = lo.ceil();
    while v <= hi {
        let y = y_of(v);
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(r.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.0}°"),
            FontId::proportional(11.0),
            p.muted,
        );
        v += step;
    }
    // band tussen temperatuur en dauwpunt: rood waar het krap wordt (< 3°)
    for w in hours.windows(2) {
        let (x0, x1) = (
            x_of(w[0].time, n, r).clamp(r.left(), r.right()),
            x_of(w[1].time, n, r).clamp(r.left(), r.right()),
        );
        let tight = w[0].dew_margin() < 3.0 || w[1].dew_margin() < 3.0;
        if tight {
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(x0, y_of(w[0].temp)),
                    pos2(x1, y_of(w[1].temp)),
                    pos2(x1, y_of(w[1].dew)),
                    pos2(x0, y_of(w[0].dew)),
                ],
                p.critical.gamma_multiply(0.14),
                Stroke::NONE,
            ));
        }
    }
    let line = |vals: &dyn Fn(&Hour) -> f64| -> Vec<egui::Pos2> {
        hours
            .iter()
            .map(|h| pos2(x_of(h.time, n, r).clamp(r.left(), r.right()), y_of(vals(h))))
            .collect()
    };
    let temp = line(&|h| h.temp);
    let dew = line(&|h| h.dew);
    painter.add(Shape::line(temp.clone(), Stroke::new(2.0, p.series1)));
    painter.add(Shape::line(dew.clone(), Stroke::new(2.0, p.moon)));
    // namen aan het eind van de lijnen (geen legenda nodig)
    if let (Some(a), Some(b)) = (temp.last(), dew.last()) {
        let (mut ya, mut yb) = (a.y, b.y);
        if (ya - yb).abs() < 14.0 {
            let mid = (ya + yb) / 2.0;
            let up = if ya <= yb { -7.0 } else { 7.0 };
            ya = mid + up;
            yb = mid - up;
        }
        painter.text(
            pos2(r.right() + 6.0, ya),
            Align2::LEFT_CENTER,
            tr!("Temperatuur"),
            FontId::proportional(11.0),
            p.ink,
        );
        painter.text(
            pos2(r.right() + 6.0, yb),
            Align2::LEFT_CENTER,
            tr!("Dauwpunt"),
            FontId::proportional(11.0),
            p.ink,
        );
    }
    hour_axis(&painter, p, n, r);
    // kruisdraad met de waarden van dat uur
    if let Some(m) = resp.hover_pos().filter(|m| r.x_range().contains(m.x)) {
        if let Some(h) = hours.iter().min_by(|a, b| {
            (x_of(a.time, n, r) - m.x)
                .abs()
                .total_cmp(&(x_of(b.time, n, r) - m.x).abs())
        }) {
            let x = x_of(h.time, n, r);
            painter.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(1.0, p.faint),
            );
            for (v, c) in [(h.temp, p.series1), (h.dew, p.moon)] {
                painter.circle_filled(pos2(x, y_of(v)), 5.0, p.surface);
                painter.circle_filled(pos2(x, y_of(v)), 3.5, c);
            }
            resp.on_hover_text(tr!(
                "{a}: {t}° / dauwpunt {d}° (marge {m}°)",
                a = local(h.time),
                t = format!("{:.1}", h.temp),
                d = format!("{:.1}", h.dew),
                m = format!("{:.1}", h.dew_margin())
            ));
        }
    }
}

/// De nacht als tijdlijn met benoemde rijen: schemering, echt donker, maan op, beste venster.
/// Platte balken met tijden erbij, zodat het niet op een schuifregelaar lijkt.
pub fn night_timeline(
    ui: &mut Ui,
    p: &Palette,
    n: &Night,
    best: Option<(DateTime<Utc>, DateTime<Utc>)>,
) {
    let rows = 4;
    let row_h = 26.0;
    let (outer, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), rows as f32 * row_h + 26.0),
        Sense::hover(),
    );
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(118.0, 4.0), outer.max - vec2(8.0, 22.0));
    // uurlijnen
    {
        let mut t = n.sunset.with_timezone(&Local);
        use chrono::Timelike;
        t = t.with_minute(0).unwrap().with_second(0).unwrap() + chrono::Duration::hours(1);
        while t.with_timezone(&Utc) < n.sunrise {
            let x = x_of(t.with_timezone(&Utc), n, r);
            painter.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(1.0, p.grid),
            );
            t += chrono::Duration::hours(1);
        }
    }
    hour_axis(&painter, p, n, r);
    let moon_up: Vec<(DateTime<Utc>, DateTime<Utc>)> = {
        let mut out = Vec::new();
        let mut start: Option<DateTime<Utc>> = None;
        for (i, (t, alt)) in n.moon_alt.iter().enumerate() {
            let last = i + 1 == n.moon_alt.len();
            if *alt > 0.0 && start.is_none() {
                start = Some(*t);
            }
            if (*alt <= 0.0 || last) && start.is_some() {
                out.push((start.take().unwrap(), *t));
            }
        }
        out
    };
    let dark: Vec<(DateTime<Utc>, DateTime<Utc>)> =
        n.dark_start.zip(n.dark_end).into_iter().collect();
    let twilight = vec![(n.sunset, n.sunrise)];
    let best: Vec<_> = best.into_iter().collect();
    let spec: [(&str, &Spans, Color32); 4] = [
        (tr!("Zon onder"), &twilight, p.faint.gamma_multiply(0.55)),
        (tr!("Echt donker"), &dark, p.accent2),
        (tr!("Maan op"), &moon_up, p.moon.gamma_multiply(0.7)),
        (tr!("Beste venster"), &best, p.good),
    ];
    let mut hover: Option<String> = None;
    for (i, (name, spans, col)) in spec.iter().enumerate() {
        let y = r.top() + i as f32 * row_h;
        painter.text(
            pos2(outer.left(), y + row_h / 2.0),
            Align2::LEFT_CENTER,
            *name,
            FontId::proportional(12.0),
            p.muted,
        );
        if spans.is_empty() {
            painter.text(
                pos2(r.left() + 4.0, y + row_h / 2.0),
                Align2::LEFT_CENTER,
                "–",
                FontId::proportional(12.0),
                p.faint,
            );
        }
        for (a, b) in spans.iter() {
            let (x0, x1) = (x_of(*a, n, r).max(r.left()), x_of(*b, n, r).min(r.right()));
            let bar = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), (y + 7.0)..=(y + row_h - 7.0));
            painter.rect_filled(bar, CornerRadius::same(2), *col);
            if resp
                .hover_pos()
                .is_some_and(|m| bar.expand(3.0).contains(m))
            {
                hover = Some(format!("{name}: {} – {}", local(*a), local(*b)));
            }
        }
    }
    if let Some(t) = hover {
        resp.on_hover_text(t);
    }
}

/// Stappen onder elkaar met nummers en een verbindingslijn. Eén stap staat open met de uitleg
/// en een knop naar de volgende; de rest is één korte regel. Klik op een stap om hem te openen.
/// `steps` zijn (titel, korte regel, uitleg), als Nederlandse sleutels voor de vertaling.
pub fn step_list(
    ui: &mut Ui,
    p: &Palette,
    key: &str,
    steps: &[(&'static str, &'static str, &'static str)],
) {
    let id = egui::Id::unique(("stappen", key.to_string()));
    let mut active: usize = ui
        .data(|d| d.get_temp(id))
        .unwrap_or(0)
        .min(steps.len().saturating_sub(1));
    let opened_at: f64 = ui.data(|d| d.get_temp(id.with("t"))).unwrap_or(0.0);
    let now = ui.input(|i| i.time);
    let mut centers: Vec<egui::Pos2> = Vec::new();
    let mut go: Option<usize> = None;
    for (i, (title, short, detail)) in steps.iter().enumerate() {
        let is_active = i == active;
        let done = i < active;
        let row = ui.horizontal_top(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            let c = r.center();
            centers.push(c);
            let painter = ui.painter();
            if is_active {
                painter.circle_filled(c, 12.0, p.accent);
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    FontId::monospace(12.0),
                    Color32::from_rgb(11, 11, 20),
                );
            } else if done {
                painter.circle_filled(c, 12.0, p.surface3);
                let s = Stroke::new(1.8, p.good_text);
                painter.line_segment([c + vec2(-5.0, 0.0), c + vec2(-1.5, 3.5)], s);
                painter.line_segment([c + vec2(-1.5, 3.5), c + vec2(5.0, -4.0)], s);
            } else {
                painter.circle_filled(c, 12.0, p.surface);
                painter.circle_stroke(c, 12.0, Stroke::new(1.2, p.border));
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    FontId::monospace(12.0),
                    p.muted,
                );
            }
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(nachtwacht_i18n::t(title))
                        .strong()
                        .size(14.0)
                        .color(if is_active {
                            p.ink
                        } else if done {
                            p.muted
                        } else {
                            p.ink.gamma_multiply(0.85)
                        }),
                );
                ui.label(
                    RichText::new(nachtwacht_i18n::t(short))
                        .size(12.5)
                        .color(p.muted),
                );
                if is_active {
                    // uitleg schuift zacht in beeld
                    let f = ((now - opened_at) / 0.25).clamp(0.0, 1.0) as f32;
                    if f < 1.0 {
                        ui.ctx().request_repaint();
                    }
                    ui.scope(|ui| {
                        ui.multiply_opacity(f);
                        ui.add_space(4.0);
                        if !detail.is_empty() {
                            ui.label(
                                RichText::new(nachtwacht_i18n::t(detail))
                                    .size(12.5)
                                    .color(p.ink.gamma_multiply(0.9)),
                            );
                        }
                        ui.add_space(4.0);
                        let (label, next) = if i + 1 < steps.len() {
                            (tr!("Volgende stap"), i + 1)
                        } else {
                            (tr!("Opnieuw beginnen"), 0)
                        };
                        if compact(ui, label).clicked() {
                            go = Some(next);
                        }
                    });
                }
                ui.add_space(6.0);
            });
        });
        let resp = ui.interact(row.response.rect, id.with(i), Sense::click());
        if resp.hovered() && !is_active {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() && !is_active {
            go = Some(i);
        }
    }
    // verbindingslijn tussen de bolletjes
    for w in centers.windows(2) {
        ui.painter().line_segment(
            [w[0] + vec2(0.0, 13.0), w[1] - vec2(0.0, 13.0)],
            Stroke::new(1.0, p.border),
        );
    }
    if let Some(g) = go {
        active = g;
        ui.data_mut(|d| d.insert_temp(id.with("t"), now));
    }
    ui.data_mut(|d| d.insert_temp(id, active));
}

// ==========================================================================================
// Bouwstenen voor alle schermen. Ze staan in een eigen module zodat de tabbladen ze stap voor
// stap kunnen overnemen; wat nog nergens gebruikt wordt, geeft geen waarschuwing.
pub use kit::*;

#[allow(dead_code)]
mod kit {
    use super::*;

    // Bouwstenen voor alle schermen: knoppen, schakelaar, keuzestrook, meldingen, uitleg,
    // lege toestanden, paden en een stappenbalk. Kleuren komen altijd uit het palet.

    /// Hoogte van een gewone knop en van een compacte knop.
    pub const BTN_H: f32 = 28.0;
    pub const BTN_H_COMPACT: f32 = 24.0;
    /// Afronding van knoppen, invoervelden en meldingen.
    pub const RADIUS: u8 = 6;
    /// Tekstkleur op een accentvlak (donker op blauw of rood).
    pub const ON_ACCENT: Color32 = Color32::from_rgb(11, 11, 20);

    /// Soort knop: één hoofdactie per scherm, gewone knoppen, en gevaarlijke acties.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum BtnKind {
        Primary,
        Normal,
        Danger,
    }

    /// Een knop van deze soort als `egui::Button`, voor `ui.add(...)` of `ui.add_enabled(...)`.
    /// `enabled` kiest de uitgeschakelde stijl (leesbaar grijs in plaats van half doorzichtig blauw
    /// of rood); geef dezelfde waarde aan `add_enabled`.
    pub fn button_of<'a>(
        ui: &Ui,
        p: &Palette,
        kind: BtnKind,
        enabled: bool,
        text: &str,
    ) -> egui::Button<'a> {
        // hover van het vorige beeld, zodat ook gekleurde knoppen oplichten
        let hovered = ui
            .ctx()
            .read_response(ui.next_auto_id())
            .is_some_and(|r| r.hovered());
        let base = |t: RichText| {
            egui::Button::new(t)
                .min_size(vec2(0.0, BTN_H))
                .corner_radius(CornerRadius::same(RADIUS))
        };
        match (kind, enabled) {
            (BtnKind::Normal, _) => base(RichText::new(text)),
            (_, false) => base(RichText::new(text).color(p.muted))
                .fill(p.surface3)
                .stroke(Stroke::new(1.0, p.border)),
            (BtnKind::Primary, true) => base(
                RichText::new(text)
                    .color(ON_ACCENT)
                    .family(crate::theme::semibold()),
            )
            .fill(if hovered {
                p.accent.lerp_to_gamma(p.ink, 0.14)
            } else {
                p.accent
            })
            .stroke(Stroke::NONE),
            (BtnKind::Danger, true) => base(RichText::new(text).color(p.critical))
                .fill(p.critical.gamma_multiply(if hovered { 0.26 } else { 0.14 }))
                .stroke(Stroke::new(1.0, p.critical.gamma_multiply(0.65))),
        }
    }

    /// Knop van een soort, aan of uit.
    pub fn btn(
        ui: &mut Ui,
        p: &Palette,
        kind: BtnKind,
        enabled: bool,
        text: &str,
    ) -> egui::Response {
        let b = button_of(ui, p, kind, enabled, text);
        ui.add_enabled(enabled, b)
    }

    /// De hoofdactie van een scherm (blauw; in de rode modus rood). Eén per scherm.
    pub fn primary(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
        let on = ui.is_enabled();
        btn(ui, p, BtnKind::Primary, on, text)
    }

    /// Een gewone knop (zelfde als `ui.button`, maar altijd minstens 28 px hoog).
    pub fn normal(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
        let on = ui.is_enabled();
        btn(ui, p, BtnKind::Normal, on, text)
    }

    /// Een knop voor iets dat je niet ongedaan maakt (stoppen, verwijderen): rode tekst en rand.
    pub fn danger(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
        let on = ui.is_enabled();
        btn(ui, p, BtnKind::Danger, on, text)
    }

    /// Compacte knop van 24 px hoog, voor in rijen en tabellen (vervangt `ui.small_button`).
    pub fn compact<'a>(ui: &mut Ui, text: impl egui::IntoAtoms<'a>) -> egui::Response {
        ui.add(
            egui::Button::new(text)
                .small()
                .min_size(vec2(BTN_H_COMPACT, BTN_H_COMPACT))
                .corner_radius(CornerRadius::same(RADIUS)),
        )
    }

    /// Vierkante knop van 24 px met alleen een icoon; de uitleg verschijnt bij hover.
    pub fn icon_button(
        ui: &mut Ui,
        p: &Palette,
        icon: crate::icons::Icon,
        hover: &str,
    ) -> egui::Response {
        let r = ui.add(
            egui::Button::new("")
                .small()
                .min_size(vec2(BTN_H_COMPACT, BTN_H_COMPACT))
                .corner_radius(CornerRadius::same(RADIUS))
                .frame_when_inactive(false),
        );
        let col = if !ui.is_enabled() {
            p.faint
        } else if r.hovered() {
            p.ink
        } else {
            p.muted
        };
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(r.rect.center(), vec2(14.0, 14.0)),
            icon,
            col,
        );
        if hover.is_empty() {
            r
        } else {
            r.on_hover_text(hover)
        }
    }

    /// Aan/uit-schakelaar (32 × 18). Geeft de response; `changed()` als hij omging.
    pub fn switch(ui: &mut Ui, p: &Palette, on: &mut bool) -> egui::Response {
        let (rect, mut resp) = ui.allocate_exact_size(vec2(32.0, 18.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            resp.mark_changed();
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *on, ""));
        let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.12);
        let track = p.surface3.lerp_to_gamma(p.accent, t);
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(9),
            track,
            Stroke::new(1.0, if resp.hovered() { p.accent } else { p.border }),
            egui::StrokeKind::Inside,
        );
        let x = egui::lerp(rect.left() + 9.0..=rect.right() - 9.0, t);
        painter.circle_filled(
            pos2(x, rect.center().y),
            6.0,
            p.muted.lerp_to_gamma(ON_ACCENT, t),
        );
        resp
    }

    /// Keuzestrook met een paar knoppen naast elkaar; de gekozen knop is gemarkeerd.
    /// Geeft `true` als de keuze veranderde.
    pub fn segmented<T: PartialEq + Copy>(
        ui: &mut Ui,
        p: &Palette,
        value: &mut T,
        options: &[(T, &str)],
    ) -> bool {
        let mut changed = false;
        egui::Frame::new()
            .fill(p.surface2)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(RADIUS + 1))
            .inner_margin(egui::Margin::same(2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (v, label) in options {
                        let sel = *value == *v;
                        let b = egui::Button::new(RichText::new(*label).color(if sel {
                            p.ink
                        } else {
                            p.muted
                        }))
                        .min_size(vec2(0.0, BTN_H_COMPACT))
                        .corner_radius(CornerRadius::same(RADIUS - 1));
                        let b = if sel {
                            b.fill(p.accent_soft).stroke(Stroke::new(1.0, p.accent))
                        } else {
                            b.frame_when_inactive(false)
                        };
                        if ui.add(b).clicked() && !sel {
                            *value = *v;
                            changed = true;
                        }
                    }
                });
            });
        changed
    }

    /// Soort melding.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum NoticeKind {
        Info,
        Warning,
        Error,
        Good,
    }

    impl NoticeKind {
        fn look(self, p: &Palette) -> (Color32, crate::icons::Icon) {
            use crate::icons::Icon;
            match self {
                NoticeKind::Info => (p.accent, Icon::Info),
                NoticeKind::Warning => (p.warning, Icon::Warning),
                NoticeKind::Error => (p.critical, Icon::Error),
                NoticeKind::Good => (p.good_text, Icon::Good),
            }
        }
    }

    /// Meldingsbalk over de volle breedte: icoon, getinte achtergrond, tekst en eventueel een
    /// knop rechts. Geeft `true` als op de knop geklikt is.
    pub fn notice(
        ui: &mut Ui,
        p: &Palette,
        kind: NoticeKind,
        text: &str,
        action: Option<&str>,
    ) -> bool {
        let (col, icon) = kind.look(p);
        let mut clicked = false;
        egui::Frame::new()
            .fill(col.gamma_multiply(0.10))
            .stroke(Stroke::new(1.0, col.gamma_multiply(0.45)))
            .corner_radius(CornerRadius::same(RADIUS))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    crate::icons::icon(ui, icon, 16.0, col);
                    // ruimte voor de knop rechts vrijhouden; de tekst loopt door op een
                    // nieuwe regel
                    let btn_w = action.map_or(0.0, |a| {
                        let font = egui::TextStyle::Button.resolve(ui.style());
                        ui.painter()
                            .layout_no_wrap(a.to_string(), font, p.ink)
                            .size()
                            .x
                            + 2.0 * ui.spacing().button_padding.x
                            + 2.0 * ui.spacing().item_spacing.x
                    });
                    let w = (ui.available_width() - btn_w).max(80.0);
                    ui.scope(|ui| {
                        ui.set_max_width(w);
                        ui.add(egui::Label::new(RichText::new(text).color(p.ink)).wrap());
                    });
                    if let Some(a) = action {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            clicked = compact(ui, a).clicked();
                        });
                    }
                });
            });
        clicked
    }

    /// Uitlegtekst: gedempt, links uitgelijnd (nooit uitgevuld), hooguit ~560 px breed.
    pub fn help_text(ui: &mut Ui, p: &Palette, text: &str) -> egui::Response {
        let w = ui.available_width().min(560.0);
        ui.allocate_ui_with_layout(
            vec2(w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.muted)).wrap()),
        )
        .inner
    }

    /// Ingeklapte "Meer uitleg" met een langere uitleg erin. `id_salt` maakt hem uniek.
    pub fn more_help(ui: &mut Ui, p: &Palette, id_salt: &str, text: &str) {
        egui::CollapsingHeader::new(RichText::new(tr!("Meer uitleg")).size(12.5).color(p.accent))
            .id_salt(("meer-uitleg", id_salt))
            .default_open(false)
            .show(ui, |ui| {
                help_text(ui, p, text);
            });
    }

    /// Een lang pad korter maken door het midden weg te laten: het begin (schijf of eerste map)
    /// en het eind (de laatste mappen en de bestandsnaam) blijven staan, liefst vanaf een
    /// scheidingsteken. Hooguit `max_chars` tekens.
    pub fn short_path(path: &str, max_chars: usize) -> String {
        let chars: Vec<char> = path.chars().collect();
        if chars.len() <= max_chars || max_chars < 5 {
            return path.to_string();
        }
        let keep = max_chars - 1; // één teken voor "…"
        let head_n = (keep / 3).max(1);
        let tail_n = keep - head_n;
        let mut tail_start = chars.len() - tail_n;
        // het eind laten beginnen bij een scheidingsteken, als er een in de eerste helft zit
        if let Some(i) =
            (tail_start..chars.len() - tail_n / 2).find(|&i| chars[i] == '/' || chars[i] == '\\')
        {
            tail_start = i;
        }
        let mut head_end = head_n;
        // het begin laten eindigen na een scheidingsteken, als dat kan
        if let Some(i) = (1..head_n)
            .rev()
            .find(|&i| chars[i] == '/' || chars[i] == '\\')
        {
            if i + 1 >= head_n / 2 {
                head_end = i + 1;
            }
        }
        let head: String = chars[..head_end].iter().collect();
        let tail: String = chars[tail_start..].iter().collect();
        let tail = tail.trim_start_matches(['/', '\\']);
        let sep = if path.contains('\\') && !path.contains('/') {
            '\\'
        } else {
            '/'
        };
        if head.ends_with(['/', '\\']) {
            format!("{head}…{sep}{tail}")
        } else {
            format!("{head}…{tail}")
        }
    }

    /// Een pad als label, ingekort met [`short_path`]; het hele pad staat in de hover.
    pub fn path_label(ui: &mut Ui, p: &Palette, path: &str, max_chars: usize) -> egui::Response {
        let short = short_path(path, max_chars);
        let r = ui.add(
            egui::Label::new(RichText::new(&short).size(12.0).color(p.muted))
                .wrap_mode(egui::TextWrapMode::Extend),
        );
        if short != path {
            r.on_hover_text(path)
        } else {
            r
        }
    }

    /// Stappenbalk voor een proces in een paar stappen (1 Apparatuur — 2 Drie punten — …).
    /// `steps` zijn al vertaalde namen; `active` is de huidige stap (0-gebaseerd; `steps.len()`
    /// = alles klaar). Met `busy` pulseert de huidige stap zacht.
    pub fn stepper(ui: &mut Ui, p: &Palette, steps: &[&str], active: usize, busy: bool) {
        let h = 30.0;
        let w = ui.available_width().min(760.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if !ui.is_rect_visible(rect) || steps.is_empty() {
            return;
        }
        let painter = ui.painter_at(rect.expand(8.0));
        let n = steps.len();
        let seg = w / n as f32;
        let t = if busy {
            crate::fx::loader_clock(ui.ctx())
        } else {
            0.0
        };
        for (i, name) in steps.iter().enumerate() {
            let c = pos2(rect.left() + seg * i as f32 + 12.0, rect.center().y);
            let label_col = if i == active { p.ink } else { p.muted };
            let galley =
                painter.layout_no_wrap(name.to_string(), FontId::proportional(12.5), label_col);
            let text_w = galley.size().x;
            if i + 1 < n {
                let x1 = rect.left() + seg * (i + 1) as f32 + 2.0;
                let x0 = c.x + 22.0 + text_w;
                if x1 > x0 {
                    painter.line_segment(
                        [pos2(x0, c.y), pos2(x1 - 2.0, c.y)],
                        Stroke::new(1.0, if i < active { p.accent } else { p.border }),
                    );
                }
            }
            if i == active && busy && t > 0.0 {
                let f = crate::fx::phase(t, 1.6);
                painter.circle_filled(c, 11.0 + 6.0 * f, p.accent.gamma_multiply(0.30 * (1.0 - f)));
            }
            if i < active {
                painter.circle_filled(c, 11.0, p.surface3);
                crate::icons::paint(
                    &painter,
                    Rect::from_center_size(c, vec2(12.0, 12.0)),
                    crate::icons::Icon::Check,
                    p.good_text,
                );
            } else {
                let (fill, ink) = if i == active {
                    (p.accent, ON_ACCENT)
                } else {
                    (p.surface, p.muted)
                };
                painter.circle_filled(c, 11.0, fill);
                if i > active {
                    painter.circle_stroke(c, 11.0, Stroke::new(1.0, p.border));
                }
                painter.text(
                    c,
                    Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    FontId::monospace(11.5),
                    ink,
                );
            }
            painter.galley(
                pos2(c.x + 16.0, c.y - galley.size().y / 2.0),
                galley,
                label_col,
            );
        }
    }

    /// Tekening voor een lege toestand.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Illustration {
        /// Planeet met ring en een maantje dat eromheen draait.
        Planet,
        /// Stapel opnames.
        Frames,
        /// Spiraalstelsel dat langzaam draait.
        Galaxy,
        /// Telescoop op een statief met een twinkelende ster.
        Telescope,
        /// Sterrenbeeld waarvan de lijnen zich tekenen.
        Constellation,
    }

    /// Lege toestand: gecentreerde tekening op een sterrenveld, een titel, één gedempte zin en
    /// eventueel een hoofdknop. Geeft `true` als op de knop geklikt is.
    pub fn empty_state(
        ui: &mut Ui,
        p: &Palette,
        art: Illustration,
        title: &str,
        text: &str,
        action: Option<&str>,
    ) -> bool {
        let mut clicked = false;
        let w = ui.available_width();
        ui.vertical_centered(|ui| {
            ui.add_space(14.0);
            let (rect, _) = ui.allocate_exact_size(vec2(w.min(420.0), 150.0), Sense::hover());
            if ui.is_rect_visible(rect) {
                let painter = ui.painter_at(rect);
                crate::fx::starfield_oval(&painter, p, rect, art as u64 + 11);
                illustration(&painter, p, rect.center(), art);
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(title)
                    .size(17.0)
                    .family(crate::theme::semibold())
                    .color(p.ink),
            );
            ui.add_space(2.0);
            ui.allocate_ui_with_layout(
                vec2(w.min(440.0), 0.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.add(egui::Label::new(RichText::new(text).color(p.muted)).wrap());
                },
            );
            if let Some(a) = action {
                ui.add_space(10.0);
                clicked = primary(ui, p, a).clicked();
            }
            ui.add_space(14.0);
        });
        clicked
    }

    /// Tekent een illustratie rond `c` (ongeveer 180 × 130 px). Beweegt zacht als het decor
    /// mag bewegen (zie `fx`).
    pub fn illustration(painter: &egui::Painter, p: &Palette, c: egui::Pos2, art: Illustration) {
        let t = crate::fx::decor_clock(painter.ctx(), p);
        match art {
            Illustration::Planet => {
                let tilt = -0.28f32;
                let rot = |v: egui::Vec2| {
                    vec2(
                        v.x * tilt.cos() - v.y * tilt.sin(),
                        v.x * tilt.sin() + v.y * tilt.cos(),
                    )
                };
                let ellipse = |rx: f32, ry: f32, a0: f32, a1: f32| -> Vec<egui::Pos2> {
                    (0..=40)
                        .map(|i| {
                            let a = a0 + (a1 - a0) * i as f32 / 40.0;
                            c + rot(vec2(rx * a.cos(), ry * a.sin()))
                        })
                        .collect()
                };
                let ring = Stroke::new(1.6, p.accent.gamma_multiply(0.8));
                let orbit = Stroke::new(1.0, p.border);
                // achterkant van de ring en van de baan
                painter.add(Shape::line(ellipse(50.0, 12.0, PI, 2.0 * PI), ring));
                painter.add(Shape::line(ellipse(78.0, 24.0, PI, 2.0 * PI), orbit));
                let a = 0.6 + t * 0.45;
                let moon = c + rot(vec2(78.0 * a.cos(), 24.0 * a.sin()));
                let front = a.sin() > 0.0;
                if !front {
                    painter.circle_filled(moon, 5.0, p.moon.gamma_multiply(0.7));
                }
                painter.circle_filled(c, 28.0, p.surface3);
                painter.circle_stroke(c, 28.0, Stroke::new(1.5, p.accent));
                // banden en een lichte kant
                for dy in [-9.0f32, 4.0] {
                    let half = (28.0f32.powi(2) - dy * dy).sqrt() - 3.0;
                    painter.line_segment(
                        [c + rot(vec2(-half, dy)), c + rot(vec2(half, dy))],
                        Stroke::new(1.0, p.accent.gamma_multiply(0.35)),
                    );
                }
                painter.add(Shape::line(
                    (0..=12)
                        .map(|i| {
                            let a = PI * (1.1 + 0.35 * i as f32 / 12.0);
                            c + vec2(a.cos(), a.sin()) * 23.0
                        })
                        .collect(),
                    Stroke::new(1.2, p.ink.gamma_multiply(0.35)),
                ));
                painter.add(Shape::line(ellipse(50.0, 12.0, 0.0, PI), ring));
                painter.add(Shape::line(ellipse(78.0, 24.0, 0.0, PI), orbit));
                if front {
                    painter.circle_filled(moon, 5.5, p.moon);
                }
            }
            Illustration::Frames => {
                let size = vec2(76.0, 54.0);
                let lift = 3.0 * (t * 1.3).sin();
                for k in (0..4).rev() {
                    let off = vec2(-14.0 + 9.0 * k as f32, 14.0 - 9.0 * k as f32);
                    let off = if k == 0 { off + vec2(0.0, lift) } else { off };
                    let r = Rect::from_center_size(c - off + vec2(10.0, -10.0), size);
                    painter.rect(
                        r,
                        CornerRadius::same(5),
                        if k == 0 { p.night } else { p.surface2 },
                        Stroke::new(
                            1.3,
                            if k == 0 {
                                p.accent
                            } else {
                                p.border.lerp_to_gamma(p.muted, 0.2)
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    if k == 0 {
                        // een paar sterren en een nevel in de bovenste opname
                        for (i, (x, y, s)) in [
                            (-24.0, -12.0, 1.2),
                            (18.0, -16.0, 1.6),
                            (26.0, 10.0, 1.0),
                            (-10.0, 14.0, 1.3),
                            (-28.0, 8.0, 0.9),
                        ]
                        .iter()
                        .enumerate()
                        {
                            let tw = 0.65 + 0.35 * (t * 1.7 + i as f32 * 1.3).sin();
                            painter.circle_filled(
                                r.center() + vec2(*x, *y),
                                *s,
                                p.ink.gamma_multiply(tw),
                            );
                        }
                        painter.circle_filled(
                            r.center() + vec2(2.0, 0.0),
                            9.0,
                            p.series3.gamma_multiply(0.12),
                        );
                        painter.circle_filled(
                            r.center() + vec2(2.0, 0.0),
                            4.5,
                            p.series3.gamma_multiply(0.25),
                        );
                    }
                }
            }
            Illustration::Galaxy => {
                let tilt = -0.4f32;
                painter.circle_filled(c, 18.0, p.accent.gamma_multiply(0.08));
                painter.circle_filled(c, 9.0, p.accent.gamma_multiply(0.18));
                painter.circle_filled(c, 3.5, p.ink.gamma_multiply(0.85));
                let n = 64;
                for arm in 0..2 {
                    for i in 0..n {
                        let k = i as f32 / n as f32;
                        let a = k * 3.0 * PI + arm as f32 * PI + t * 0.12;
                        let rad = 7.0 + k * 62.0;
                        let v = vec2(rad * a.cos(), rad * a.sin() * 0.5);
                        let v = vec2(
                            v.x * tilt.cos() - v.y * tilt.sin(),
                            v.x * tilt.sin() + v.y * tilt.cos(),
                        );
                        let col = if i % 5 == 0 {
                            p.series3
                        } else {
                            p.accent.lerp_to_gamma(p.muted, k)
                        };
                        let tw = 0.7 + 0.3 * (t * 1.3 + i as f32).sin();
                        painter.circle_filled(
                            c + v,
                            0.6 + 1.6 * (1.0 - k),
                            col.gamma_multiply((1.0 - k * 0.8) * 0.85 * tw),
                        );
                    }
                }
            }
            Illustration::Telescope => {
                let dir = vec2((-38f32).to_radians().cos(), (-38f32).to_radians().sin());
                let nrm = vec2(-dir.y, dir.x);
                let base = c + vec2(-22.0, 10.0);
                let len = 78.0;
                let tube = |w0: f32, w1: f32, a: f32, b: f32| -> Vec<egui::Pos2> {
                    vec![
                        base + dir * a + nrm * w0,
                        base + dir * b + nrm * w1,
                        base + dir * b - nrm * w1,
                        base + dir * a - nrm * w0,
                    ]
                };
                // statief
                let mount = base + dir * 26.0 + nrm * 8.0;
                let st = Stroke::new(1.6, p.muted);
                for foot in [vec2(-34.0, 48.0), vec2(26.0, 48.0), vec2(-4.0, 52.0)] {
                    painter.line_segment([mount, mount + foot], st);
                }
                painter.circle_filled(mount, 4.0, p.muted);
                painter.add(Shape::convex_polygon(
                    tube(7.0, 9.0, -6.0, len),
                    p.surface3,
                    Stroke::new(1.5, p.accent),
                ));
                painter.add(Shape::convex_polygon(
                    tube(9.5, 10.5, len - 10.0, len + 2.0),
                    p.surface2,
                    Stroke::new(1.5, p.accent),
                ));
                painter.add(Shape::convex_polygon(
                    tube(3.0, 3.0, -16.0, -6.0),
                    p.surface2,
                    Stroke::new(1.3, p.muted),
                ));
                // de ster waar hij op richt
                let star = base + dir * (len + 34.0);
                let tw = 0.75 + 0.25 * (t * 2.1).sin();
                let s = 7.0 * tw;
                let sc = p.ink.gamma_multiply(0.9);
                painter.line_segment(
                    [star - vec2(s, 0.0), star + vec2(s, 0.0)],
                    Stroke::new(1.3, sc),
                );
                painter.line_segment(
                    [star - vec2(0.0, s), star + vec2(0.0, s)],
                    Stroke::new(1.3, sc),
                );
                painter.circle_filled(star, 2.2, sc);
                painter.circle_filled(star, 8.0 * tw, p.accent.gamma_multiply(0.12));
            }
            Illustration::Constellation => {
                let pts: [egui::Vec2; 7] = [
                    vec2(-74.0, -22.0),
                    vec2(-44.0, -30.0),
                    vec2(-16.0, -18.0),
                    vec2(8.0, -4.0),
                    vec2(14.0, 26.0),
                    vec2(58.0, 30.0),
                    vec2(66.0, -2.0),
                ];
                let edges = [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5), (5, 6), (6, 3)];
                // lijnen tekenen zich één voor één, dan blijft het beeld even staan
                let drawn = if t > 0.0 {
                    let f = crate::fx::phase(t, 9.0) * 9.0 / 5.0;
                    f.min(1.0) * edges.len() as f32
                } else {
                    edges.len() as f32
                };
                for (i, (a, b)) in edges.iter().enumerate() {
                    let f = (drawn - i as f32).clamp(0.0, 1.0);
                    if f <= 0.0 {
                        continue;
                    }
                    let (pa, pb) = (c + pts[*a], c + pts[*b]);
                    painter.line_segment(
                        [pa, pa + (pb - pa) * f],
                        Stroke::new(1.2, p.accent.gamma_multiply(0.55)),
                    );
                }
                for (i, v) in pts.iter().enumerate() {
                    let tw = 0.7 + 0.3 * (t * 1.5 + i as f32 * 2.1).sin();
                    painter.circle_filled(c + *v, 6.0, p.accent.gamma_multiply(0.10 * tw));
                    painter.circle_filled(
                        c + *v,
                        2.4 + (i % 3) as f32 * 0.4,
                        p.ink.gamma_multiply(tw),
                    );
                }
            }
        }
    }

    #[cfg(test)]
    mod kit_tests {
        use super::*;

        #[test]
        fn short_path_keeps_start_and_end() {
            assert_eq!(short_path("/a/b.fits", 40), "/a/b.fits");
            let p = "/home/chris/Astro/2026-12-18 M42 Orion/lights/LIGHT_0001.fits";
            let s = short_path(p, 32);
            assert!(s.chars().count() <= 32, "{s}");
            assert!(s.contains('…'));
            assert!(s.starts_with("/home/"), "{s}");
            assert!(s.ends_with("LIGHT_0001.fits"), "{s}");
            let w = r"C:\Users\Chris\Pictures\Astro\2026\M31\lights\IMG_0001.CR2";
            let s = short_path(w, 30);
            assert!(s.chars().count() <= 30, "{s}");
            assert!(s.starts_with("C:\\"), "{s}");
            assert!(s.ends_with("IMG_0001.CR2"), "{s}");
            assert!(!s.contains('/'), "{s}");
            // een lange naam zonder mappen wordt in het midden ingekort
            let s = short_path(&"x".repeat(100), 20);
            assert_eq!(s.chars().count(), 20);
            // te kleine limiet: niets doen
            assert_eq!(short_path("/abc/def/ghi", 3), "/abc/def/ghi");
        }
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    #[test]
    fn zoom_keeps_point_under_mouse() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0));
        let mut z = Zoom::default();
        let anchor = pos2(100.0, 50.0);
        let before = z.screen_to_uv(rect, anchor);
        z.zoom_at(rect, anchor, 4.0);
        let after = z.screen_to_uv(rect, anchor);
        assert!((before - after).length() < 1e-5, "{before:?} {after:?}");
        assert!((z.uv().width() - 0.25).abs() < 1e-6);
        // niet buiten het beeld
        z.zoom_at(rect, pos2(0.0, 0.0), 2.0);
        assert!(z.uv().min.x >= 0.0 && z.uv().min.y >= 0.0);
        z.zoom_at(rect, anchor, 0.5);
        assert_eq!(z, Zoom::default());
    }
}
