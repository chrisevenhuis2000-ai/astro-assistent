//! De hemelkoepel van "Vannacht" in 3D: je balkonhorizon, de baan van de maan en van je doelen
//! door de nacht, van schuin boven gezien. Slepen draait de koepel, de tijdlijn eronder zet de
//! maan en de doelen op hun plek op dat moment.
//!
//! Geen 3D-bibliotheek: een eenvoudige projectie (draaien om de verticaal, kantelen, een beetje
//! perspectief) en tekenen van achter naar voor met de egui-painter.

use crate::theme::Palette;
use crate::widgets::local;
use chrono::{DateTime, Utc};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui,
};
use nachtwacht_core::astro::Night;
use nachtwacht_i18n::tr;
use std::f32::consts::PI;

/// Eén baan door de nacht: naam, kleur en (tijd, hoogte, azimut).
pub struct Path<'a> {
    pub name: &'a str,
    pub color: Color32,
    pub points: Vec<(DateTime<Utc>, f64, f64)>,
}

/// Kijkhoek van de koepel; blijft bewaard tussen frames.
#[derive(Clone, Copy)]
struct View {
    yaw: f32,
    tilt: f32,
}

struct Proj {
    c: Pos2,
    r: f32,
    yaw: f32,
    tilt: f32,
}

impl Proj {
    /// (scherm, diepte): diepte > 0 is achter de koepel.
    fn at(&self, alt: f64, az: f64) -> (Pos2, f32) {
        let (a, z) = ((alt as f32).to_radians(), (az as f32).to_radians());
        let (e, n, u) = (a.cos() * z.sin(), a.cos() * z.cos(), a.sin());
        let (sy, cy) = self.yaw.sin_cos();
        let x = e * cy - n * sy;
        let d = e * sy + n * cy;
        let (st, ct) = self.tilt.sin_cos();
        let up = u * ct + d * st;
        let depth = d * ct - u * st;
        let k = 1.0 / (1.0 + 0.18 * depth);
        (self.c + vec2(x, -up) * self.r * k, depth)
    }
}

/// Teken de koepel en de tijdlijn eronder. `t_sel` is het moment (0 = zonsondergang,
/// 1 = zonsopgang). Geeft de hoogte terug die gebruikt is.
pub fn sky_dome(
    ui: &mut Ui,
    p: &Palette,
    n: &Night,
    horizon: &[[f64; 2]],
    paths: &[Path],
    t_sel: &mut f32,
    height: f32,
) {
    let id = egui::Id::unique("koepel");
    let mut view: View = ui.data(|d| d.get_temp(id)).unwrap_or(View {
        yaw: PI,
        tilt: 0.42,
    });
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        view.yaw -= d.x * 0.008;
        view.tilt = (view.tilt + d.y * 0.004).clamp(0.12, 1.2);
    }
    if resp.double_clicked() {
        view = View {
            yaw: PI,
            tilt: 0.42,
        };
    }
    // even naar de standaardstand terugdraaien, als animatie
    let yaw = ui
        .ctx()
        .animate_value_with_time(id.with("yaw"), view.yaw, 0.12);
    let tilt = ui
        .ctx()
        .animate_value_with_time(id.with("tilt"), view.tilt, 0.12);
    ui.data_mut(|d| d.insert_temp(id, view));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    let painter = ui.painter_at(rect);
    let r = (rect.width() * 0.40).min(rect.height() * 0.52);
    let pr = Proj {
        c: pos2(rect.center().x, rect.bottom() - r * 0.42 - 34.0),
        r,
        yaw,
        tilt,
    };

    // grond
    let ring: Vec<(Pos2, f32)> = (0..=72).map(|i| pr.at(0.0, i as f64 * 5.0)).collect();
    painter.add(Shape::convex_polygon(
        ring.iter().map(|q| q.0).collect(),
        p.night,
        Stroke::new(1.0, p.border),
    ));
    // gloed van de hemel achter de koepel
    painter.circle_filled(pr.at(90.0, 0.0).0, r * 0.08, p.accent.gamma_multiply(0.05));

    // lijnen van de koepel: eerst wat achter ligt (dun en vaag), daarna wat voor ligt
    let grid = |front: bool| {
        let mut shapes = Vec::new();
        let mut add = |pts: Vec<(Pos2, f32)>| {
            for w in pts.windows(2) {
                let back = (w[0].1 + w[1].1) > 0.0;
                if back == front {
                    continue;
                }
                let col = if back {
                    p.grid
                } else {
                    p.border.gamma_multiply(1.2)
                };
                shapes.push(Shape::line_segment([w[0].0, w[1].0], Stroke::new(1.0, col)));
            }
        };
        for alt in [30.0, 60.0] {
            add((0..=72).map(|i| pr.at(alt, i as f64 * 5.0)).collect());
        }
        for az in (0..360).step_by(45) {
            add((0..=18).map(|i| pr.at(i as f64 * 5.0, az as f64)).collect());
        }
        shapes
    };
    painter.extend(grid(false));

    // balkonhorizon als muur langs de rand
    for i in 0..72 {
        let (a0, a1) = (i as f64 * 5.0, (i + 1) as f64 * 5.0);
        let (h0, h1) = (
            nachtwacht_core::astro::horizon_alt(horizon, a0),
            nachtwacht_core::astro::horizon_alt(horizon, a1),
        );
        let q = [pr.at(0.0, a0), pr.at(0.0, a1), pr.at(h1, a1), pr.at(h0, a0)];
        let back = q.iter().map(|x| x.1).sum::<f32>() > 0.0;
        let fill = p.horizon.gamma_multiply(if back { 0.10 } else { 0.20 });
        painter.add(Shape::convex_polygon(
            q.iter().map(|x| x.0).collect(),
            fill,
            Stroke::NONE,
        ));
        painter.line_segment(
            [q[3].0, q[2].0],
            Stroke::new(if back { 1.0 } else { 1.6 }, p.horizon.gamma_multiply(0.9)),
        );
    }

    // windrichtingen op de rand
    for (az, name) in [
        (0.0, "N"),
        (90.0, tr!("O")),
        (180.0, tr!("Z")),
        (270.0, "W"),
    ] {
        let (q, depth) = pr.at(0.0, az);
        let out = (q - pr.c).normalized() * 14.0;
        painter.text(
            q + out,
            Align2::CENTER_CENTER,
            name,
            FontId::monospace(11.0),
            if depth > 0.0 { p.faint } else { p.muted },
        );
    }
    let (zen, _) = pr.at(90.0, 0.0);
    painter.text(
        zen + vec2(0.0, -8.0),
        Align2::CENTER_BOTTOM,
        tr!("zenit"),
        FontId::monospace(10.0),
        p.faint,
    );

    // tijd die bij de tijdlijn hoort
    let span = (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    let t_at = n.sunset + chrono::Duration::seconds((span * t_sel.clamp(0.0, 1.0)) as i64);

    // banen: maan en doelen; boven de horizon dik, eronder niet getekend
    let moon_pts: Vec<(DateTime<Utc>, f64, f64)> = n
        .moon_alt
        .iter()
        .zip(&n.moon_az)
        .map(|((t, alt), az)| (*t, *alt, *az))
        .collect();
    let mut labels: Vec<(Pos2, String, Color32)> = Vec::new();
    let mut draw_path = |pts: &[(DateTime<Utc>, f64, f64)], col: Color32, name: &str| {
        for w in pts.windows(2) {
            if w[0].1 < 0.0 || w[1].1 < 0.0 {
                continue;
            }
            let (a, da) = pr.at(w[0].1, w[0].2);
            let (b, db) = pr.at(w[1].1, w[1].2);
            let back = da + db > 0.0;
            painter.line_segment(
                [a, b],
                Stroke::new(
                    if back { 1.5 } else { 2.0 },
                    col.gamma_multiply(if back { 0.55 } else { 1.0 }),
                ),
            );
        }
        // positie op het gekozen moment
        if let Some(q) = pts.iter().min_by_key(|q| (q.0 - t_at).num_seconds().abs()) {
            if q.1 > 0.0 {
                let (s, _) = pr.at(q.1, q.2);
                labels.push((s, name.to_string(), col));
            }
        }
    };
    draw_path(&moon_pts, p.moon, tr!("Maan"));
    for path in paths {
        draw_path(&path.points, path.color, path.name);
    }
    painter.extend(grid(true));

    // stippen en namen op het gekozen moment (de maan als bolletje met schijngestalte)
    let mut hover_text: Option<String> = None;
    let mouse = resp.hover_pos();
    for (i, (s, name, col)) in labels.iter().enumerate() {
        if i == 0 && *col == p.moon {
            moon_sphere(&painter, p, *s, 9.0, n.moon_illum, n.moon_waxing);
        } else {
            painter.circle_filled(*s, 6.0, p.surface);
            painter.circle_filled(*s, 4.5, *col);
        }
        painter.text(
            *s + vec2(12.0, -10.0),
            Align2::LEFT_BOTTOM,
            name,
            FontId::proportional(12.0),
            p.ink,
        );
        if mouse.is_some_and(|m| m.distance(*s) < 14.0) {
            hover_text = Some(format!("{name} · {}", local(t_at)));
        }
    }
    if let Some(t) = hover_text {
        resp.clone().on_hover_text(t);
    }

    // hint linksboven
    painter.text(
        rect.left_top() + vec2(4.0, 2.0),
        Align2::LEFT_TOP,
        tr!("Slepen = draaien · dubbelklik = terug"),
        FontId::proportional(11.0),
        p.faint,
    );
}

/// Tijdlijn onder de koepel: een echte schuifregelaar met de donkere uren erin getekend.
pub fn time_scrubber(ui: &mut Ui, p: &Palette, n: &Night, t_sel: &mut f32) {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let track = Rect::from_x_y_ranges(
        (rect.left() + 8.0)..=(rect.right() - 8.0),
        (rect.top() + 8.0)..=(rect.top() + 14.0),
    );
    let span = (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    let x_of = |t: DateTime<Utc>| {
        track.left() + ((t - n.sunset).num_seconds() as f32 / span).clamp(0.0, 1.0) * track.width()
    };
    painter.rect_filled(track, 3.0, p.twilight);
    if let (Some(a), Some(b)) = (n.dark_start, n.dark_end) {
        painter.rect_filled(
            Rect::from_x_y_ranges(x_of(a)..=x_of(b), track.y_range()),
            3.0,
            p.night,
        );
    }
    if let Some(m) = resp.interact_pointer_pos() {
        *t_sel = ((m.x - track.left()) / track.width()).clamp(0.0, 1.0);
    }
    let t_at = n.sunset + chrono::Duration::seconds((span * *t_sel) as i64);
    let x = track.left() + *t_sel * track.width();
    let knob = pos2(x, track.center().y);
    let hot = resp.hovered() || resp.dragged();
    painter.circle_filled(knob, if hot { 8.0 } else { 7.0 }, p.ink);
    painter.circle_stroke(
        knob,
        if hot { 8.0 } else { 7.0 },
        Stroke::new(2.0, p.accent),
    );
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    // het gekozen tijdstip; de begin- en eindtijd wijken als het label ze zou raken
    let sel = painter.layout_no_wrap(local(t_at), FontId::monospace(11.5), p.ink);
    let half = sel.size().x / 2.0;
    let cx = x.clamp(track.left() + half, track.right() - half);
    let edge_font = FontId::monospace(10.5);
    let start = painter.layout_no_wrap(local(n.sunset), edge_font.clone(), p.faint);
    let end = painter.layout_no_wrap(local(n.sunrise), edge_font, p.faint);
    let gap = 8.0;
    let y = rect.bottom() - 2.0;
    if cx - half > track.left() + start.size().x + gap {
        painter.galley(pos2(track.left(), y - start.size().y), start, p.faint);
    }
    if cx + half < track.right() - end.size().x - gap {
        painter.galley(
            pos2(track.right() - end.size().x, y - end.size().y),
            end,
            p.faint,
        );
    }
    painter.galley(pos2(cx - half, y - sel.size().y), sel, p.ink);
}

/// Maan als bolletje: donkere kant, verlichte kant met de juiste schijngestalte en een zachte
/// schaduw naar de rand toe.
pub fn moon_sphere(
    painter: &egui::Painter,
    p: &Palette,
    c: Pos2,
    r: f32,
    illum_pct: f64,
    waxing: bool,
) {
    painter.circle_filled(c, r + 2.0, p.moon.gamma_multiply(0.08));
    painter.circle_filled(c, r, p.surface3);
    let k = 1.0 - 2.0 * illum_pct as f32 / 100.0;
    let side = if waxing { 1.0 } else { -1.0 };
    let n = 32;
    let mut mesh = egui::Mesh::default();
    // per horizontale strook een rechthoekje van terminator tot rand, met schaduw naar de rand
    for i in 0..n {
        let y0 = -r + 2.0 * r * i as f32 / n as f32;
        let y1 = -r + 2.0 * r * (i + 1) as f32 / n as f32;
        let ym = (y0 + y1) / 2.0;
        let w = (r * r - ym * ym).max(0.0).sqrt();
        let (xa, xb) = (side * k * w, side * w);
        let (l, rr) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let base = mesh.vertices.len() as u32;
        let shade = |x: f32| {
            let f = 1.0 - 0.35 * ((x / r).powi(2) + (ym / r).powi(2)).min(1.0);
            p.moon.gamma_multiply(f)
        };
        mesh.colored_vertex(c + vec2(l, y0), shade(l));
        mesh.colored_vertex(c + vec2(rr, y0), shade(rr));
        mesh.colored_vertex(c + vec2(rr, y1), shade(rr));
        mesh.colored_vertex(c + vec2(l, y1), shade(l));
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }
    painter.add(Shape::mesh(mesh));
    painter.circle_stroke(c, r, Stroke::new(1.0, p.moon.gamma_multiply(0.35)));
}
