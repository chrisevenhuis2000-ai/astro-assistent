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

/// Vinkvakje: gevuld als het aan staat, en het vinkje tekent zichzelf bij het aanklikken. De
/// tekst mag over meer regels lopen; het vakje staat dan bij de eerste regel.
pub fn check(
    ui: &mut Ui,
    p: &Palette,
    on: &mut bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    const BOX: f32 = 16.0;
    let text: egui::WidgetText = text.into();
    let gap = if text.is_empty() { 0.0 } else { 7.0 };
    let wrap = (ui.available_width() - BOX - gap).max(40.0);
    let galley = text.into_galley(ui, None, wrap, egui::TextStyle::Body);
    let h = galley.size().y.max(BOX).max(24.0);
    let (rect, mut resp) =
        ui.allocate_exact_size(vec2(BOX + gap + galley.size().x, h), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, galley.text())
    });
    if ui.is_rect_visible(rect) {
        let t = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("aan"), *on, 0.16);
        let hot = ui.ctx().animate_bool_with_time(
            resp.id.with("muis"),
            resp.hovered() || resp.has_focus(),
            0.10,
        );
        let line = galley.rows.first().map_or(BOX, |r| r.height());
        let one_line = galley.rows.len() <= 1;
        let top = if one_line {
            rect.center().y - galley.size().y / 2.0
        } else {
            rect.top()
        };
        let b = Rect::from_center_size(
            pos2(rect.left() + BOX / 2.0, top + line / 2.0),
            vec2(BOX - 1.0, BOX - 1.0),
        );
        let painter = ui.painter();
        let edge = p.faint.lerp_to_gamma(p.accent, hot.max(t));
        painter.rect(
            b,
            CornerRadius::same(4),
            p.page.lerp_to_gamma(p.accent, t),
            Stroke::new(1.3, edge),
            egui::StrokeKind::Inside,
        );
        if t > 0.0 {
            let q = [vec2(-3.6, 0.2), vec2(-1.1, 2.8), vec2(3.8, -2.9)].map(|v| b.center() + v);
            let st = Stroke::new(1.9, ON_ACCENT);
            painter.line_segment([q[0], q[0] + (q[1] - q[0]) * (t / 0.4).min(1.0)], st);
            if t > 0.4 {
                painter.line_segment([q[1], q[1] + (q[2] - q[1]) * ((t - 0.4) / 0.6)], st);
            }
        }
        painter.galley(pos2(rect.left() + BOX + gap, top), galley, p.ink);
    }
    resp
}

/// Afronding van een kaart.
pub const CARD_RADIUS: u8 = 10;

pub fn card(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(
            1.0,
            // het vlak zelf maakt de kaart; de rand is alleen een zachte afwerking
            if crate::theme::is_red(p) {
                p.border
            } else {
                p.surface.lerp_to_gamma(p.border, 0.55)
            },
        ))
        .corner_radius(CornerRadius::same(CARD_RADIUS))
        .inner_margin(egui::Margin::symmetric(16, 14))
}

/// Kop van een kaart, in gewone letters. Teksten die in de bron in hoofdletters staan
/// (`WEER PER UUR`) worden omgezet; afkortingen blijven zoals ze horen.
pub fn section(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(sentence_case(text))
            .size(13.0)
            .family(crate::theme::semibold())
            .color(p.ink.lerp_to_gamma(p.muted, 0.25)),
    );
}

/// `BEWOLKING PER UUR` → `Bewolking per uur`. Tekst met kleine letters erin blijft gelijk.
pub fn sentence_case(text: &str) -> String {
    const KEEP: [&str; 14] = [
        "NINA", "PHD2", "HFR", "FWHM", "RMS", "CLI", "FITS", "HDR", "RA", "DEC", "ISO", "ASCOM",
        "USB", "GPS",
    ];
    if text.chars().any(char::is_lowercase) {
        return text.to_string();
    }
    let mut first = true;
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive([' ', '-', '(', '/']) {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        if KEEP.contains(&bare) {
            out.push_str(word);
        } else if first {
            let mut c = word.chars();
            out.extend(c.next());
            out.push_str(&c.as_str().to_lowercase());
        } else {
            out.push_str(&word.to_lowercase());
        }
        first &= bare.is_empty();
        // na een punt in het midden begint een nieuw deel
        if word.trim() == "·" {
            first = true;
        }
    }
    out
}

/// Klein bijschrift boven een kerncijfer.
pub fn caption(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(
        RichText::new(sentence_case(text))
            .size(12.0)
            .family(crate::theme::medium())
            .color(p.muted),
    );
}

pub fn page_header(ui: &mut Ui, p: &Palette, title: &str, sub: &str) {
    ui.label(
        RichText::new(title)
            .size(24.0)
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
            caption(ui, p, label);
            if let Some(c) = dot {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    ui.painter()
                        .circle_filled(r.center(), 7.0, c.gamma_multiply(0.18));
                    ui.painter().circle_filled(r.center(), 4.0, c);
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
        caption(ui, p, label);
        ui.add_space(4.0);
        crate::fx::skeleton(ui, p, vec2(90.0, 20.0));
        crate::fx::skeleton(ui, p, vec2((ui.available_width() * 0.8).min(200.0), 10.0));
    });
}

/// Eén uur in de nachtring: plek in de nacht (0 = zon onder, 1 = zon op) en de score.
pub struct RingHour {
    pub from: f32,
    pub to: f32,
    pub score: f64,
}

/// De nacht als ring, als een wijzerplaat van zonsondergang (linksonder) tot zonsopkomst
/// (rechtsonder): elk uur een segment in de kleur van zijn score, met de gemiddelde score van
/// het donker in het midden. `mark` is het moment dat de koepel toont.
pub fn night_ring(
    ui: &mut Ui,
    p: &Palette,
    score: Option<f64>,
    hours: &[RingHour],
    mark: f32,
    size: f32,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let id = egui::Id::unique("nachtring");
    let grow = crate::fx::appear(ui.ctx(), id.with(hours.is_empty()), 0.9);
    let shown = score.map(|s| {
        ui.ctx()
            .animate_value_with_time(id.with("score"), s as f32, 0.6)
            * grow
    });
    let painter = ui.painter_at(rect);
    let c = rect.center();
    let r = size / 2.0 - 9.0;
    const START: f32 = 0.75 * PI;
    const SWEEP: f32 = 1.5 * PI;
    let at = |f: f32, r: f32| {
        let a = START + SWEEP * f;
        c + vec2(a.cos(), a.sin()) * r
    };
    let arc = |a: f32, b: f32, w: f32, col: Color32| {
        let n = (((b - a) * 90.0).ceil() as usize).max(2);
        painter.add(Shape::line(
            (0..=n)
                .map(|i| at(a + (b - a) * i as f32 / n as f32, r))
                .collect(),
            Stroke::new(w, col),
        ));
    };
    if hours.is_empty() {
        arc(0.0, 1.0, 7.0, p.surface3);
    }
    let gap = 0.006;
    let mut hover = None;
    for h in hours {
        let (a, b) = (h.from + gap, h.to - gap);
        if b <= a {
            continue;
        }
        arc(a, b, 7.0, p.surface3);
        // de ring loopt vol van de avond naar de ochtend
        let k = ((grow - a) / (b - a)).clamp(0.0, 1.0);
        let (col, word) = status(p, h.score);
        if k > 0.0 {
            arc(a, a + (b - a) * k, 7.0, col);
        }
        if let Some(m) = resp.hover_pos() {
            let d = m - c;
            let f = (d.y.atan2(d.x) - START).rem_euclid(2.0 * PI) / SWEEP;
            if (d.length() - r).abs() < 12.0 && f >= h.from && f < h.to {
                hover = Some(format!("{word} · {:.0}", h.score));
            }
        }
    }
    // wijzer op het getoonde moment
    painter.line_segment(
        [at(mark, r - 9.0), at(mark, r + 7.0)],
        Stroke::new(2.0, p.ink),
    );
    painter.text(
        c - vec2(0.0, 3.0),
        Align2::CENTER_CENTER,
        shown.map_or("–".into(), |s| format!("{s:.0}")),
        FontId::new(38.0, crate::theme::semibold()),
        p.ink,
    );
    painter.text(
        c + vec2(0.0, 25.0),
        Align2::CENTER_CENTER,
        tr!("van 100"),
        FontId::proportional(12.0),
        p.muted,
    );
    if let Some(t) = hover {
        resp.on_hover_text(t);
    }
}

fn x_of(t: DateTime<Utc>, n: &Night, r: Rect) -> f32 {
    let t0 = n.sunset.timestamp() as f32;
    let t1 = n.sunrise.timestamp() as f32;
    r.left() + (t.timestamp() as f32 - t0) / (t1 - t0) * r.width()
}

fn night_background(painter: &egui::Painter, p: &Palette, n: &Night, r: Rect) {
    let f = |t: DateTime<Utc>| ((x_of(t, n, r) - r.left()) / r.width()).clamp(0.0, 1.0);
    let dark = n.dark_start.zip(n.dark_end).map(|(a, b)| (f(a), f(b)));
    crate::sky_art::night_gradient(painter, p, r, dark);
}

/// Dunne lijn op het moment dat de hemelkoepel toont, door alle grafieken op Vannacht heen.
fn playhead_line(painter: &egui::Painter, p: &Palette, r: Rect) {
    let x = r.left() + crate::dome::playhead(painter.ctx()) * r.width();
    painter.line_segment(
        [pos2(x, r.top()), pos2(x, r.bottom())],
        Stroke::new(1.0, p.ink.gamma_multiply(0.55)),
    );
}

/// Klikken of slepen in een grafiek zet de nachtklok op dat moment.
fn pick_time(resp: &egui::Response, r: Rect) {
    if let Some(m) = resp.interact_pointer_pos() {
        crate::dome::pick(&resp.ctx, (m.x - r.left()) / r.width());
    }
}

/// Vloeiende kromme door de punten (Catmull-Rom), `sub` stukjes per punt.
fn smooth_curve(pts: &[egui::Pos2], sub: usize) -> Vec<egui::Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * sub);
    for i in 0..pts.len() - 1 {
        let a = pts[i.saturating_sub(1)];
        let (b, c) = (pts[i], pts[i + 1]);
        let d = pts[(i + 2).min(pts.len() - 1)];
        for k in 0..sub {
            let t = k as f32 / sub as f32;
            let (t2, t3) = (t * t, t * t * t);
            let y = 0.5
                * (2.0 * b.y
                    + (c.y - a.y) * t
                    + (2.0 * a.y - 5.0 * b.y + 4.0 * c.y - d.y) * t2
                    + (3.0 * b.y - a.y - 3.0 * c.y + d.y) * t3);
            // niet buiten de twee punten schieten
            let y = y.clamp(b.y.min(c.y), b.y.max(c.y));
            out.push(pos2(b.x + (c.x - b.x) * t, y));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// Vlak onder een kromme, van `top` naar `bottom` verlopend.
fn area(painter: &egui::Painter, pts: &[egui::Pos2], base: f32, top: Color32, bottom: Color32) {
    let mut m = egui::Mesh::default();
    for (i, q) in pts.iter().enumerate() {
        m.colored_vertex(*q, top);
        m.colored_vertex(pos2(q.x, base), bottom);
        if i > 0 {
            let k = i as u32 * 2;
            m.add_triangle(k - 2, k - 1, k);
            m.add_triangle(k - 1, k, k + 1);
        }
    }
    painter.add(Shape::mesh(m));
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

/// Bewolking per uur over de nacht als wolkendek (laag, midden en hoog samen), met de score per
/// uur eronder. Klikken of slepen zet de nachtklok.
pub fn night_chart(ui: &mut Ui, p: &Palette, n: &Night, hours: &[Hour], height: f32) {
    let (outer, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(44.0, 8.0), outer.max - vec2(8.0, 46.0));
    pick_time(&resp, r);
    night_background(&painter, p, n, r);
    for v in [0.0, 50.0, 100.0] {
        let y = r.bottom() - v / 100.0 * r.height();
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
        );
        painter.text(
            pos2(r.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.0}%"),
            FontId::proportional(11.0),
            p.muted,
        );
    }
    let slot = r.width() * 3600.0 / (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    let grow = crate::fx::appear(
        ui.ctx(),
        egui::Id::unique(("wolkendek", hours.is_empty())),
        0.7,
    );
    let mut hover: Option<&Hour> = None;
    if !hours.is_empty() {
        let y = |v: f64| r.bottom() - (v as f32 / 100.0 * grow).clamp(0.0, 1.0) * r.height();
        // het punt staat midden in zijn uur; aan de randen loopt de waarde door
        let line = |v: &dyn Fn(&Hour) -> f64| {
            let mut pts: Vec<_> = hours
                .iter()
                .map(|h| pos2(x_of(h.time, n, r) + slot / 2.0, y(v(h))))
                .collect();
            pts.insert(0, pos2(pts[0].x.min(r.left()), pts[0].y));
            let last = pts[pts.len() - 1];
            pts.push(pos2(last.x.max(r.right()), last.y));
            smooth_curve(&pts, 8)
        };
        let clip = ui.painter_at(r);
        let all = line(&|h| h.cloud);
        // lage en middelbare bewolking houdt het licht tegen: die is dichter getekend
        let low = line(&|h| h.low.max(h.mid).min(h.cloud));
        area(
            &clip,
            &all,
            r.bottom(),
            p.moon.gamma_multiply(0.34),
            p.moon.gamma_multiply(0.10),
        );
        area(
            &clip,
            &low,
            r.bottom(),
            p.moon.gamma_multiply(0.42),
            p.moon.gamma_multiply(0.16),
        );
        clip.add(Shape::line(
            low,
            Stroke::new(1.2, p.moon.gamma_multiply(0.45)),
        ));
        clip.add(Shape::line(all, Stroke::new(1.8, p.moon)));
    }
    painter.text(
        pos2(r.left() - 8.0, r.bottom() + 33.0),
        Align2::RIGHT_CENTER,
        tr!("score"),
        FontId::proportional(11.0),
        p.muted,
    );
    for h in hours {
        let x0 = x_of(h.time, n, r).max(r.left());
        let x1 = (x_of(h.time, n, r) + slot).min(r.right());
        if x1 - x0 < 3.0 {
            continue;
        }
        let (col, _) = status(p, h.score() as f64);
        painter.rect_filled(
            Rect::from_x_y_ranges(
                (x0 + 1.0)..=(x1 - 1.0),
                (r.bottom() + 30.0)..=(r.bottom() + 36.0),
            ),
            CornerRadius::same(2),
            col.gamma_multiply(grow),
        );
        if resp.hover_pos().is_some_and(|m| m.x >= x0 && m.x < x1) {
            hover = Some(h);
        }
    }
    hour_axis(&painter, p, n, r);
    playhead_line(&painter, p, r);
    if let Some(h) = hover {
        let c = pos2(
            (x_of(h.time, n, r) + slot / 2.0).clamp(r.left(), r.right()),
            r.bottom() - h.cloud as f32 / 100.0 * r.height(),
        );
        painter.circle_filled(c, 5.5, p.night);
        painter.circle_filled(c, 3.8, p.moon);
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
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(40.0, 10.0), outer.max - vec2(8.0, 48.0));
    night_background(&painter, p, n, r);
    let y_of = |alt: f64| r.bottom() - (alt.clamp(0.0, 90.0) as f32 / 90.0) * r.height();
    for v in [0.0, 30.0, 60.0, 90.0] {
        let y = y_of(v);
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
    // de lijn tekent zich van avond naar ochtend; de bruikbare uren zijn ingekleurd
    let grow = crate::fx::appear(
        ui.ctx(),
        egui::Id::unique(("hoogtelijn", &plan.target.name)),
        0.7,
    );
    let curve = painter.with_clip_rect(Rect::from_min_max(
        r.min - vec2(0.0, 4.0),
        pos2(r.left() + r.width() * grow + 1.0, r.bottom()),
    ));
    let mut run: Vec<egui::Pos2> = Vec::new();
    for ((t, a, _), ok) in plan
        .curve
        .iter()
        .zip(&plan.usable)
        .map(|(c, u)| (c, *u))
        .chain(plan.curve.last().map(|c| (c, false)))
    {
        if ok {
            run.push(pos2(x_of(*t, n, r), y_of(*a)));
        } else if !run.is_empty() {
            area(
                &curve,
                &run,
                r.bottom(),
                p.series1.gamma_multiply(0.38),
                p.series1.gamma_multiply(0.04),
            );
            run.clear();
        }
    }
    let pts: Vec<_> = plan
        .curve
        .iter()
        .filter(|c| c.1 > 0.0)
        .map(|(t, a, _)| pos2(x_of(*t, n, r), y_of(*a)))
        .collect();
    curve.add(Shape::line(pts, Stroke::new(2.4, p.series1)));
    if let Some(tr) = plan.transit.filter(|t| *t >= n.sunset && *t <= n.sunrise) {
        let x = x_of(tr, n, r);
        painter.add(Shape::dashed_line(
            &[pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(1.2, p.flip),
            4.0,
            3.0,
        ));
        let y = y_of(plan.transit_alt.min(plan.max_alt));
        painter.circle_filled(pos2(x, y), 6.5, p.night);
        painter.circle_filled(pos2(x, y), 4.5, p.flip);
        // aan de rechterrand staat de tekst links van de lijn
        let left = x > r.right() - 80.0;
        painter.text(
            pos2(
                x + if left { -10.0 } else { 10.0 },
                (y - 10.0).max(r.top() + 8.0),
            ),
            if left {
                Align2::RIGHT_CENTER
            } else {
                Align2::LEFT_CENTER
            },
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
    // kruisdraad met de hoogte op dat moment
    if let Some(m) = resp.hover_pos().filter(|m| r.contains(*m)) {
        if let Some((t, a, az)) = plan.curve.iter().min_by(|a, b| {
            (x_of(a.0, n, r) - m.x)
                .abs()
                .total_cmp(&(x_of(b.0, n, r) - m.x).abs())
        }) {
            let x = x_of(*t, n, r);
            painter.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(1.0, p.ink.gamma_multiply(0.4)),
            );
            if *a > 0.0 {
                painter.circle_filled(pos2(x, y_of(*a)), 5.5, p.night);
                painter.circle_filled(pos2(x, y_of(*a)), 3.8, p.series1);
            }
            resp.on_hover_text(tr!(
                "{t}: {a}° hoog, richting {az}°",
                t = local(*t),
                a = format!("{a:.0}"),
                az = format!("{az:.0}")
            ));
        }
    }
}

/// Hoogteverloop in het klein, voor in een tabelrij: de bruikbare uren gevuld, de rest als dunne
/// lijn, met het echte donker als donkerder vlak.
pub fn altitude_spark(ui: &mut Ui, p: &Palette, n: &Night, plan: &TargetPlan) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().min(84.0), 20.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    if let Some((a, b)) = n.dark_start.zip(n.dark_end) {
        painter.rect_filled(
            Rect::from_x_y_ranges(x_of(a, n, rect)..=x_of(b, n, rect), rect.y_range()),
            CornerRadius::same(2),
            p.night.gamma_multiply(0.8),
        );
    }
    let at = |c: &(DateTime<Utc>, f64, f64)| {
        pos2(
            x_of(c.0, n, rect),
            rect.bottom() - 1.0 - (c.1.clamp(0.0, 90.0) / 90.0) as f32 * (rect.height() - 3.0),
        )
    };
    let mut run = Vec::new();
    for (i, c) in plan.curve.iter().enumerate() {
        let ok = plan.usable.get(i).copied().unwrap_or(false);
        if ok {
            run.push(at(c));
        }
        if !ok || i + 1 == plan.curve.len() {
            if run.len() > 1 {
                area(
                    &painter,
                    &run,
                    rect.bottom(),
                    p.series1.gamma_multiply(0.55),
                    p.series1.gamma_multiply(0.15),
                );
                painter.add(Shape::line(
                    std::mem::take(&mut run),
                    Stroke::new(1.5, p.series1),
                ));
            }
            run.clear();
        }
    }
    painter.add(Shape::line(
        plan.curve.iter().filter(|c| c.1 > 0.0).map(at).collect(),
        Stroke::new(1.0, p.muted.gamma_multiply(0.45)),
    ));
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
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
    let (outer, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(36.0, 8.0), outer.max - vec2(78.0, 26.0));
    pick_time(&resp, r);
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
            Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
    let temp = smooth_curve(&line(&|h| h.temp), 6);
    let dew = smooth_curve(&line(&|h| h.dew), 6);
    painter.add(Shape::line(temp.clone(), Stroke::new(2.2, p.series1)));
    painter.add(Shape::line(dew.clone(), Stroke::new(1.8, p.moon)));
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
    playhead_line(&painter, p, r);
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
        Sense::click_and_drag(),
    );
    let painter = ui.painter_at(outer);
    let r = Rect::from_min_max(outer.min + vec2(118.0, 4.0), outer.max - vec2(8.0, 22.0));
    pick_time(&resp, r);
    let grow = crate::fx::appear(ui.ctx(), egui::Id::unique("nachtbalken"), 0.6);
    // uurlijnen
    {
        let mut t = n.sunset.with_timezone(&Local);
        use chrono::Timelike;
        t = t.with_minute(0).unwrap().with_second(0).unwrap() + chrono::Duration::hours(1);
        while t.with_timezone(&Utc) < n.sunrise {
            let x = x_of(t.with_timezone(&Utc), n, r);
            painter.line_segment(
                [pos2(x, r.top()), pos2(x, r.bottom())],
                Stroke::new(1.0, p.ink.gamma_multiply(0.07)),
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
            let x1 = x0 + (x1 - x0).max(2.0) * grow;
            let bar = Rect::from_x_y_ranges(x0..=x1, (y + 6.0)..=(y + row_h - 6.0));
            painter.rect_filled(bar, CornerRadius::same(4), *col);
            if resp
                .hover_pos()
                .is_some_and(|m| bar.expand(3.0).contains(m))
            {
                hover = Some(format!("{name}: {} – {}", local(*a), local(*b)));
            }
        }
    }
    playhead_line(&painter, p, r);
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
        let next = ui.next_auto_id();
        let last = ui.ctx().read_response(next);
        let over = last.as_ref().is_some_and(|r| r.hovered() && enabled);
        let down = last.is_some_and(|r| r.is_pointer_button_down_on() && enabled);
        let hot = ui
            .ctx()
            .animate_bool_with_time(next.with("knop"), over, 0.12);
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
            .fill(if down {
                p.accent.lerp_to_gamma(p.accent2, 0.5)
            } else {
                p.accent.lerp_to_gamma(p.ink, 0.16 * hot)
            })
            .stroke(Stroke::NONE),
            (BtnKind::Danger, true) => base(RichText::new(text).color(p.critical))
                .fill(
                    p.critical
                        .gamma_multiply(if down { 0.34 } else { 0.14 + 0.12 * hot }),
                )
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
            .fill(p.page)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(RADIUS + 1))
            .inner_margin(egui::Margin::same(2))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    // het gemarkeerde vlak schuift naar de nieuwe keuze; eerst een lege plek in
                    // de tekenvolgorde, want de knoppen weten pas daarna waar ze staan
                    let slot = ui.painter().add(Shape::Noop);
                    let id = ui.scope_id().with("keuzevlak");
                    let left = ui.cursor().left();
                    let mut target: Option<Rect> = None;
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
                            b.fill(Color32::TRANSPARENT).stroke(Stroke::NONE)
                        } else {
                            b.frame_when_inactive(false)
                        };
                        let r = ui.add(b);
                        if r.clicked() && !sel {
                            *value = *v;
                            changed = true;
                        }
                        if sel {
                            target = Some(r.rect);
                        }
                    }
                    if let Some(t) = target {
                        // plek ten opzichte van de strook, zodat scrollen niets laat schuiven
                        let x = glide(ui.ctx(), id.with("x"), t.left() - left);
                        let w = glide(ui.ctx(), id.with("w"), t.width());
                        ui.painter().set(
                            slot,
                            egui::epaint::RectShape::new(
                                Rect::from_min_size(pos2(left + x, t.top()), vec2(w, t.height())),
                                CornerRadius::same(RADIUS - 1),
                                p.accent_soft.lerp_to_gamma(p.accent, 0.18),
                                Stroke::new(1.0, p.accent.gamma_multiply(0.75)),
                                egui::StrokeKind::Inside,
                            ),
                        );
                    }
                });
            });
        changed
    }

    /// Waarde die naar zijn doel glijdt (gemarkeerd vlak, streep in de zijbalk); meteen goed als
    /// animaties uit staan.
    pub fn glide(ctx: &egui::Context, id: egui::Id, target: f32) -> f32 {
        let time = if crate::fx::level() == crate::fx::Level::Off {
            0.0
        } else {
            0.16
        };
        ctx.animate_value_with_time(id, target, time)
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

    /// Tekening voor een lege toestand. Allemaal echte hemel: de sterren staan waar ze horen.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Illustration {
        /// Grote en Kleine Beer rond de pool (plannen, welkom).
        Planet,
        /// Stapel opnames van hetzelfde stukje hemel.
        Frames,
        /// Spiraalstelsel in een sterrenveld.
        Galaxy,
        /// Orion met zijn buren (apparatuur, een beeld openen).
        Telescope,
        /// Zwaan, Lier en Arend: de Zomerdriehoek.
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
            let (rect, _) = ui.allocate_exact_size(vec2(w.min(620.0), 190.0), Sense::hover());
            if ui.is_rect_visible(rect) {
                illustration_in(ui, p, rect, art);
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

    /// Tekent een illustratie in `rect`, naar de randen toe uitdovend. De lijnen van het
    /// sterrenbeeld tekenen zich één keer als hij verschijnt; daarna twinkelt hij alleen nog als
    /// het decor mag bewegen (zie `fx`).
    pub fn illustration_in(ui: &Ui, p: &Palette, rect: Rect, art: Illustration) {
        let reveal = crate::fx::appear(ui.ctx(), egui::Id::unique(("illustratie", art as u8)), 1.6);
        paint_illustration(&ui.painter_at(rect), p, rect, art, reveal, true);
    }

    /// [`illustration_in`] met een eigen painter: `reveal` is hoe ver de lijnen getekend zijn.
    pub fn paint_illustration(
        painter: &egui::Painter,
        p: &Palette,
        rect: Rect,
        art: Illustration,
        reveal: f32,
        oval: bool,
    ) {
        use crate::sky_art::{field, galaxy, Field};
        let t = crate::fx::decor_clock(painter.ctx(), p);
        let sky = |center: (f64, f64), width: f64, figures: &[&str], scale: f32| {
            field(
                painter,
                p,
                rect,
                &Field {
                    center,
                    width: width * (rect.width() / rect.height()) as f64,
                    figures,
                    reveal,
                    oval,
                    scale,
                },
                t,
            )
        };
        match art {
            Illustration::Planet => sky((195.0, 67.0), 54.0, &["UMa", "UMi"], 1.25),
            Illustration::Telescope => sky((83.5, 1.0), 32.0, &["Ori"], 1.4),
            Illustration::Constellation => sky((294.0, 25.0), 52.0, &["Cyg", "Lyr", "Aql"], 1.25),
            Illustration::Galaxy => {
                sky((20.0, 33.0), 34.0, &[], 1.0);
                galaxy(
                    painter,
                    p,
                    rect.center(),
                    (rect.height() * 0.62).min(rect.width() * 0.42),
                    t * -0.02,
                );
            }
            Illustration::Frames => {
                sky((56.8, 24.0), 40.0, &[], 0.9);
                // de opnames schuiven bij het verschijnen op elkaar, de bovenste is het resultaat
                let size = vec2(132.0, 88.0).min(rect.size() * 0.62);
                for k in (0..4).rev() {
                    let spread = 9.0 + 9.0 * (1.0 - reveal);
                    let off = vec2(k as f32 * spread, -(k as f32) * spread * 0.75);
                    let r = Rect::from_center_size(rect.center() + vec2(-14.0, 10.0) + off, size);
                    let top = k == 0;
                    painter.rect_filled(r.expand(1.0), CornerRadius::same(5), p.surface);
                    painter.rect(
                        r,
                        CornerRadius::same(4),
                        p.night,
                        Stroke::new(
                            1.0,
                            if top {
                                p.muted.gamma_multiply(0.8)
                            } else {
                                p.border.lerp_to_gamma(p.muted, 0.25)
                            },
                        ),
                        egui::StrokeKind::Inside,
                    );
                    // de Plejaden, in elke opname op dezelfde plek
                    let inner = r.shrink(2.0);
                    field(
                        &painter.with_clip_rect(inner.intersect(painter.clip_rect())),
                        p,
                        inner,
                        &Field {
                            center: (56.85, 24.1),
                            width: 3.4,
                            figures: &[],
                            reveal: 1.0,
                            oval: false,
                            scale: if top { 1.7 } else { 0.9 },
                        },
                        0.0,
                    );
                }
            }
        }
    }

    /// Kleine illustratie rond `c`, zonder eigen plek in de opmaak.
    pub fn illustration(painter: &egui::Painter, p: &Palette, c: egui::Pos2, art: Illustration) {
        let rect = Rect::from_center_size(c, vec2(300.0, 160.0));
        paint_illustration(painter, p, rect, art, 1.0, true);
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
    fn sentence_case_keeps_abbreviations() {
        assert_eq!(sentence_case("BEWOLKING PER UUR"), "Bewolking per uur");
        assert_eq!(sentence_case("HFR PER OPNAME"), "HFR per opname");
        assert_eq!(
            sentence_case("GUIDING-RMS (BOOGSECONDEN)"),
            "Guiding-RMS (boogseconden)"
        );
        assert_eq!(sentence_case("MOZAÏEK"), "Mozaïek");
        assert_eq!(sentence_case("Geleiden · PHD2"), "Geleiden · PHD2");
        assert_eq!(sentence_case("NIGHT · OPEN"), "Night · Open");
    }

    #[test]
    fn smooth_curve_stays_between_points() {
        let pts: Vec<_> = [10.0, 80.0, 20.0, 20.0, 60.0]
            .iter()
            .enumerate()
            .map(|(i, y)| pos2(i as f32 * 10.0, *y))
            .collect();
        let c = smooth_curve(&pts, 6);
        assert_eq!(c.first(), pts.first());
        assert_eq!(c.last(), pts.last());
        assert!(c.iter().all(|q| (10.0..=80.0).contains(&q.y)));
        assert!(c.windows(2).all(|w| w[1].x > w[0].x));
    }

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
