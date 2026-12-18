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
                        if ui.small_button(label).clicked() {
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
