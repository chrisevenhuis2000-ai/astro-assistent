//! De virtuele telescoop: een tekening van de opstelling die live meebeweegt met de
//! simulator, en de knoppen die je in het echt met de hand bedient (poolknoppen, focusknop,
//! dop, flatpaneel, Bahtinov-masker) plus het weer en de pech.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui,
};
use nachtwacht_devices::sim::{SimBahtinov, SimFlat, World};
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;

use super::route::{blur_um, polar_total, POLAR_OK_ARCMIN};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;

type V3 = [f64; 3];

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V3) -> V3 {
    let n = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-9);
    mul(a, 1.0 / n)
}

/// (uurhoek, declinatie) in graden → eenheidsvector (noord, oost, omhoog).
pub fn hadec_to_neu(ha: f64, dec: f64, lat: f64) -> V3 {
    let (h, d, l) = (ha.to_radians(), dec.to_radians(), lat.to_radians());
    [
        l.cos() * d.sin() - l.sin() * d.cos() * h.cos(),
        -d.cos() * h.sin(),
        l.sin() * d.sin() + l.cos() * d.cos() * h.cos(),
    ]
}

/// Richtingen van de opstelling bij deze asstand: (poolas, van de montering naar de buis, waar
/// de buis heen wijst).
pub fn rig(theta: f64, delta: f64, lat: f64) -> (V3, V3, V3) {
    // een declinatie-as voorbij de pool is dezelfde plek aan de andere kant
    let (ha, dec) = if delta <= 90.0 {
        (theta, delta)
    } else {
        (theta + 180.0, 180.0 - delta)
    };
    let pole = hadec_to_neu(0.0, 90.0, lat);
    let saddle = hadec_to_neu(theta - 90.0, 0.0, lat);
    (pole, saddle, hadec_to_neu(ha, dec, lat))
}

/// Kijkhoek op de opstelling: evenwijdige projectie.
struct Cam {
    right: V3,
    up: V3,
    to_eye: V3,
    c: Pos2,
    k: f32,
}

impl Cam {
    /// `az`: vanwaar je kijkt (graden, noord via oost), licht van boven.
    fn new(az: f32, c: Pos2, k: f32) -> Self {
        let (a, e) = ((az as f64).to_radians(), 14f64.to_radians());
        let to_eye = [a.cos() * e.cos(), a.sin() * e.cos(), e.sin()];
        // (noord, oost, omhoog) is linksdraaiend, vandaar deze volgorde
        let right = norm(cross(to_eye, [0.0, 0.0, 1.0]));
        let up = cross(right, to_eye);
        Self {
            right,
            up,
            to_eye,
            c,
            k,
        }
    }

    fn at(&self, v: V3) -> Pos2 {
        let d = |a: V3| (a[0] * v[0] + a[1] * v[1] + a[2] * v[2]) as f32;
        self.c + vec2(d(self.right), -d(self.up)) * self.k
    }

    fn depth(&self, v: V3) -> f64 {
        self.to_eye[0] * v[0] + self.to_eye[1] * v[1] + self.to_eye[2] * v[2]
    }
}

/// Omhullende veelhoek van een puntenwolk (monotone keten).
fn hull(mut pts: Vec<Pos2>) -> Vec<Pos2> {
    pts.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let turn = |o: Pos2, a: Pos2, b: Pos2| (a - o).x * (b - o).y - (a - o).y * (b - o).x;
    let half = |it: &mut dyn Iterator<Item = Pos2>| {
        let mut h: Vec<Pos2> = vec![];
        for q in it {
            while h.len() > 1 && turn(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
        h
    };
    let mut a = half(&mut pts.iter().copied());
    a.extend(half(&mut pts.iter().rev().copied()));
    a
}

fn ring(cam: &Cam, c: V3, axis: V3, r: f64) -> Vec<Pos2> {
    let axis = norm(axis);
    let side = if axis[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = norm(cross(axis, side));
    let v = cross(axis, u);
    (0..28)
        .map(|i| {
            let (s, co) = (std::f64::consts::TAU * i as f64 / 28.0).sin_cos();
            cam.at(add(c, add(mul(u, r * co), mul(v, r * s))))
        })
        .collect()
}

/// Een cilinder van `a` naar `b`; het uiteinde naar de kijker toe krijgt `cap`.
#[allow(clippy::too_many_arguments)]
fn cylinder(
    out: &mut Vec<(f64, Vec<Shape>)>,
    cam: &Cam,
    a: V3,
    b: V3,
    r: f64,
    fill: Color32,
    cap: Color32,
    edge: Color32,
) {
    let axis = add(b, mul(a, -1.0));
    let (ra, rb) = (ring(cam, a, axis, r), ring(cam, b, axis, r));
    let front_b = cam.depth(axis) > 0.0;
    let mut pts = ra.clone();
    pts.extend(rb.iter().copied());
    let st = Stroke::new(1.0, edge);
    let mut shapes = vec![Shape::convex_polygon(hull(pts), fill, st)];
    shapes.push(Shape::convex_polygon(
        hull(if front_b { rb } else { ra }),
        cap,
        st,
    ));
    out.push((cam.depth(mul(add(a, b), 0.5)), shapes));
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

/// De tekening. Slepen draait om de opstelling heen.
pub fn draw(ui: &mut Ui, p: &Palette, view_az: &mut f32, height: f32) {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    if resp.dragged() {
        *view_az = (*view_az - resp.drag_delta().x * 0.5).rem_euclid(360.0);
    }
    let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let w = World::shared();
    let cfg = w.config();
    let (theta, delta) = w.axes();
    let (pole, saddle, tube) = rig(theta, delta, cfg.lat_deg);

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(8), p.night);
    crate::fx::starfield(&painter, p, rect, 41);
    let clouds = w.clouds_now() as f32;
    if clouds > 0.02 {
        cloud_layer(&painter, p, rect, clouds);
    }
    let k = height * 0.27;
    let cam = Cam::new(
        *view_az,
        pos2(rect.center().x, rect.bottom() - height * 0.17),
        k,
    );

    // grond met de windstreken
    let ground: Vec<Pos2> = (0..48)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / 48.0).sin_cos();
            cam.at([1.25 * c, 1.25 * s, 0.0])
        })
        .collect();
    painter.add(Shape::convex_polygon(
        ground,
        p.surface.gamma_multiply(0.85),
        Stroke::new(1.0, p.border),
    ));
    for (name, v) in [
        (tr!("N"), [1.0, 0.0]),
        (tr!("O"), [0.0, 1.0]),
        (tr!("Z"), [-1.0, 0.0]),
        (tr!("W"), [0.0, -1.0]),
    ] {
        painter.text(
            cam.at([1.08 * v[0], 1.08 * v[1], 0.0]),
            Align2::CENTER_CENTER,
            name,
            FontId::monospace(11.0),
            if name == tr!("N") { p.accent } else { p.faint },
        );
    }

    let metal = mix(p.surface3, p.muted, 0.35);
    let dark = mix(p.surface2, p.muted, 0.12);
    let white = mix(p.surface3, p.ink, 0.72);
    let edge = p.night;
    let mut parts: Vec<(f64, Vec<Shape>)> = vec![];
    let head: V3 = [0.0, 0.0, 1.05];
    for a in [30f64, 150.0, 270.0] {
        let (s, c) = a.to_radians().sin_cos();
        let foot = [0.62 * c, 0.62 * s, 0.0];
        cylinder(
            &mut parts,
            &cam,
            foot,
            [0.07 * c, 0.07 * s, 0.86],
            0.035,
            metal,
            metal,
            edge,
        );
    }
    cylinder(
        &mut parts,
        &cam,
        [0.0, 0.0, 0.82],
        head,
        0.09,
        dark,
        dark,
        edge,
    );
    // uuras, declinatie-as met contragewicht, buis
    let ra_top = add(head, mul(pole, 0.26));
    cylinder(
        &mut parts,
        &cam,
        add(head, mul(pole, -0.16)),
        ra_top,
        0.1,
        dark,
        metal,
        edge,
    );
    let mount_pt = add(ra_top, mul(saddle, 0.24));
    cylinder(&mut parts, &cam, ra_top, mount_pt, 0.075, dark, metal, edge);
    let cw = add(ra_top, mul(saddle, -0.62));
    cylinder(&mut parts, &cam, ra_top, cw, 0.018, metal, metal, edge);
    cylinder(
        &mut parts,
        &cam,
        add(ra_top, mul(saddle, -0.44)),
        add(ra_top, mul(saddle, -0.58)),
        0.095,
        metal,
        metal,
        edge,
    );
    let r = 0.135;
    let axis = add(mount_pt, mul(saddle, r + 0.02));
    let (back, front) = (add(axis, mul(tube, -0.52)), add(axis, mul(tube, 0.58)));
    // opening: de vangspiegel, de dop, het masker of het paneel
    let mouth = if cfg.lens_cap { dark } else { p.night };
    cylinder(&mut parts, &cam, back, front, r, white, mouth, edge);
    if cfg.flat.is_some() {
        let a = add(front, mul(tube, 0.05));
        let lit = mix(p.moon, Color32::WHITE, 0.2);
        cylinder(
            &mut parts,
            &cam,
            a,
            add(a, mul(tube, 0.03)),
            r * 1.35,
            dark,
            lit,
            edge,
        );
    }
    // camera aan de zijkant voorin (Newton) en de geleidekijker bovenop
    let side = norm(cross(tube, saddle));
    let foc = add(axis, mul(tube, 0.4));
    cylinder(
        &mut parts,
        &cam,
        add(foc, mul(side, r)),
        add(foc, mul(side, r + 0.17)),
        0.055,
        dark,
        mix(p.accent2, p.accent, 0.4),
        edge,
    );
    let g = add(axis, mul(saddle, r + 0.055));
    cylinder(
        &mut parts,
        &cam,
        add(g, mul(tube, -0.2)),
        add(g, mul(tube, 0.22)),
        0.042,
        dark,
        p.night,
        edge,
    );
    parts.sort_by(|a, b| a.0.total_cmp(&b.0));

    // waar hij heen kijkt
    if !cfg.lens_cap && cfg.flat.is_none() {
        let far = add(front, mul(tube, 2.6));
        let col = p.accent;
        for i in 0..14 {
            let t = |j: f64| add(front, mul(add(far, mul(front, -1.0)), j / 14.0));
            painter.line_segment(
                [cam.at(t(i as f64)), cam.at(t(i as f64 + 0.55))],
                Stroke::new(1.5, col.gamma_multiply(0.55 * (1.0 - i as f32 / 14.0))),
            );
        }
    }
    for (_, s) in parts {
        painter.extend(s);
    }
    if cfg.bahtinov.is_some() && !cfg.lens_cap {
        let n = add(front, mul(tube, 0.012));
        if cam.depth(tube) > 0.0 {
            painter.add(Shape::closed_line(
                ring(&cam, n, tube, r),
                Stroke::new(2.0, p.warning),
            ));
        }
    }

    // stand in woorden
    let (alt, az) = (
        tube[2].clamp(-1.0, 1.0).asin().to_degrees(),
        tube[1].atan2(tube[0]).to_degrees().rem_euclid(360.0),
    );
    painter.text(
        rect.left_top() + vec2(12.0, 10.0),
        Align2::LEFT_TOP,
        tr!(
            "hoogte {a}°  azimut {b}°",
            a = format!("{alt:.0}"),
            b = format!("{az:.0}")
        ),
        FontId::monospace(11.0),
        p.muted,
    );
    painter.text(
        rect.right_top() + vec2(-12.0, 10.0),
        Align2::RIGHT_TOP,
        tr!("sleep om te draaien"),
        FontId::proportional(11.0),
        p.faint,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, tr!("Virtuele telescoop"))
    });
}

/// Een paar rustige wolkenbanden, dichter bij meer bewolking.
fn cloud_layer(painter: &egui::Painter, p: &Palette, rect: Rect, amount: f32) {
    let t = crate::fx::decor_clock(painter.ctx(), p);
    let col = mix(p.surface3, p.muted, 0.25);
    for i in 0..9 {
        let f = i as f32;
        let speed = 5.0 + 2.0 * (f * 1.7).sin();
        let span = rect.width() + 220.0;
        let x = rect.left() - 110.0 + (f * 137.0 + t * speed).rem_euclid(span);
        let y = rect.top() + rect.height() * (0.12 + 0.045 * f);
        for j in 0..4 {
            let r = 26.0 + 9.0 * ((f + j as f32) * 2.3).sin();
            painter.circle_filled(
                pos2(x + (j as f32 - 1.5) * 30.0, y + 5.0 * (j as f32).cos()),
                r,
                col.gamma_multiply(0.16 * amount),
            );
        }
    }
}

/// Een draaiknop: −− − + ++ om een waarde met de hand te verdraaien. Geeft het aantal stappen.
fn knob(ui: &mut Ui, coarse: &str, fine: &str, minus: &str, plus: &str) -> f64 {
    let mut d = 0.0;
    for (t, v, tip) in [
        ("−−", -10.0, coarse),
        ("−", -1.0, fine),
        ("+", 1.0, fine),
        ("++", 10.0, coarse),
    ] {
        let dir = if v < 0.0 { minus } else { plus };
        let r = compact(ui, t).on_hover_text(format!("{dir} · {tip}"));
        // ingedrukt houden draait door
        let held = r.is_pointer_button_down_on()
            && ui.input(|i| {
                i.pointer
                    .press_start_time()
                    .is_some_and(|s| i.time - s > 0.45)
            });
        if held {
            d += v * ui.input(|i| i.stable_dt.min(0.1) as f64) * 8.0;
            ui.ctx().request_repaint();
        } else if r.clicked() {
            d += v;
        }
    }
    d
}

fn label(ui: &mut Ui, p: &Palette, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(p.ink));
}

/// De knoppen onder de tekening.
pub fn controls(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let w = World::shared();
    let cfg = w.config();
    let id = ui.scope_id().with("scoop");
    section(ui, p, tr!("MET DE HAND"));
    egui::Grid::new(id.with("hand"))
        .num_columns(2)
        .spacing([10.0, 7.0])
        .show(ui, |ui| {
            let (alt, az) = w.polar_error_arcmin();
            label(ui, p, tr!("Hoogteknop"));
            let d_alt = ui
                .horizontal(|ui| knob(ui, tr!("grof"), tr!("fijn"), tr!("lager"), tr!("hoger")))
                .inner;
            ui.end_row();
            label(ui, p, tr!("Azimutknop"));
            let d_az = ui
                .horizontal(|ui| {
                    knob(
                        ui,
                        tr!("grof"),
                        tr!("fijn"),
                        tr!("naar het westen"),
                        tr!("naar het oosten"),
                    )
                })
                .inner;
            ui.end_row();
            if d_alt != 0.0 || d_az != 0.0 {
                w.set_polar_error_arcmin(alt + 0.5 * d_alt, az + 0.5 * d_az);
            }
            label(ui, p, tr!("Focusknop"));
            let d = ui
                .horizontal(|ui| {
                    knob(
                        ui,
                        tr!("grof"),
                        tr!("fijn"),
                        tr!("naar binnen"),
                        tr!("naar buiten"),
                    )
                })
                .inner;
            if d != 0.0 {
                w.turn_focus(d * 10.0);
            }
            ui.end_row();
        });
    ui.add_space(2.0);
    // hoe het staat; op een eigen regel, zodat het ook in een smal venster past
    ui.horizontal_wrapped(|ui| {
        let look = |on: bool| if on { p.good_text } else { p.muted };
        let total = polar_total(&w);
        ui.label(
            RichText::new(tr!("poolas {a}′", a = format!("{total:.1}")))
                .size(12.0)
                .color(look(total < POLAR_OK_ARCMIN)),
        )
        .on_hover_text(tr!(
            "In het echt zie je dit getal niet; daarvoor is de meting bij Pooluitlijning."
        ));
        ui.label(RichText::new("·").size(12.0).color(p.faint));
        let sharp = blur_um(&w) < 14.0;
        ui.label(
            RichText::new(if sharp {
                tr!("scherp")
            } else {
                tr!("onscherp")
            })
            .size(12.0)
            .color(look(sharp)),
        );
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        let mut cap = cfg.lens_cap;
        if check(ui, p, &mut cap, tr!("Dop erop")).changed() {
            w.set_lens_cap(cap);
        }
        let mut flat = cfg.flat.is_some();
        if check(ui, p, &mut flat, tr!("Flatpaneel")).changed() {
            w.set_flat(flat.then(SimFlat::default));
        }
        let mut mask = cfg.bahtinov.is_some();
        if check(ui, p, &mut mask, tr!("Bahtinov")).changed() {
            w.set_bahtinov(mask.then(SimBahtinov::default));
        }
    });
    ui.add_space(8.0);
    section(ui, p, tr!("WEER EN PECH"));
    ui.spacing_mut().slider_width = (ui.available_width() - 185.0).clamp(60.0, 220.0);
    egui::Grid::new(id.with("weer"))
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            label(ui, p, tr!("Bewolking"));
            let mut pct = cfg.clouds * 100.0;
            if ui
                .add(
                    egui::Slider::new(&mut pct, 0.0..=100.0)
                        .suffix("%")
                        .max_decimals(0),
                )
                .changed()
            {
                w.set_clouds(pct / 100.0);
            }
            ui.end_row();
            label(ui, p, tr!("Seeing"));
            let mut s = cfg.seeing_arcsec;
            if ui
                .add(
                    egui::Slider::new(&mut s, 0.8..=6.0)
                        .suffix("″")
                        .max_decimals(1),
                )
                .changed()
            {
                w.set_seeing(s);
            }
            ui.end_row();
            label(ui, p, tr!("Temperatuur"));
            let mut t = cfg.temperature_c;
            if ui
                .add(
                    egui::Slider::new(&mut t, -15.0..=25.0)
                        .suffix(" °C")
                        .max_decimals(0),
                )
                .on_hover_text(tr!("Kouder of warmer: het scherpstelpunt loopt mee"))
                .changed()
            {
                w.set_temperature(t);
            }
            ui.end_row();
        });
    ui.add_space(4.0);
    let mut note = None;
    ui.horizontal_wrapped(|ui| {
        if compact(ui, tr!("Wolkenband"))
            .on_hover_text(tr!("Twintig minuten bewolking die overtrekt"))
            .clicked()
        {
            w.pass_clouds(0.95, 20.0);
            note = Some(tr!("Er trekt een wolkenband over"));
        }
        if compact(ui, tr!("Geleidester kwijt"))
            .on_hover_text(tr!("PHD2 ziet zijn ster even niet meer"))
            .clicked()
        {
            if let Some(pr) = &sh.practice {
                pr.link().lose_star(30);
            }
            note = Some(tr!("PHD2 raakt de geleidester kwijt"));
        }
        if w.battery_pct().is_some_and(|b| b < 20)
            && compact(ui, RichText::new(tr!("Volle accu")).color(p.accent))
                .on_hover_text(tr!("Zet een opgeladen accu in de camera"))
                .clicked()
        {
            w.set_battery_pct(Some(100));
            note = Some(tr!("Een volle accu in de camera gezet"));
        }
        for (kind, off, on, said) in [
            (
                DeviceKind::Camera,
                tr!("Camerakabel los"),
                tr!("Camerakabel vast"),
                tr!("De kabel van de camera zit los"),
            ),
            (
                DeviceKind::Mount,
                tr!("Monteringkabel los"),
                tr!("Monteringkabel vast"),
                tr!("De kabel van de montering zit los"),
            ),
        ] {
            let out = w.is_offline(kind);
            if compact(ui, if out { on } else { off }).clicked() {
                w.set_offline(kind, !out);
                if !out {
                    note = Some(said);
                }
            }
        }
    });
    if let (Some(n), Some(pr)) = (note, &mut sh.practice) {
        pr.note(n);
    }
}

/// Het losse venster, te openen vanaf elk scherm.
pub fn window(ctx: &egui::Context, p: &Palette, sh: &mut Shared) {
    let Some((mut open, mut az)) = sh.practice.as_ref().map(|x| (x.scope_open, x.view_az)) else {
        return;
    };
    if !open {
        return;
    }
    let area = ctx.content_rect();
    egui::Window::new(RichText::new(tr!("Virtuele telescoop")).size(14.0))
        .id(egui::Id::unique("virtuele-telescoop"))
        .open(&mut open)
        .collapsible(true)
        .resizable(false)
        .default_pos(pos2(area.right() - 404.0, area.top() + 100.0))
        .frame(
            egui::Frame::window(&ctx.global_style())
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.border))
                .inner_margin(egui::Margin::same(12)),
        )
        .show(ctx, |ui| {
            ui.set_width(356.0);
            draw(ui, p, &mut az, 210.0);
            ui.add_space(8.0);
            controls(ui, p, sh);
        });
    if let Some(pr) = &mut sh.practice {
        pr.scope_open = open;
        pr.view_az = az;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: V3, b: V3) -> f64 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    #[test]
    fn tube_points_where_the_axes_say() {
        // op de meridiaan, declinatie 0: pal zuid op 90° − breedte
        let v = hadec_to_neu(0.0, 0.0, 52.0);
        assert!(v[0] < 0.0 && v[1].abs() < 1e-9);
        assert!((v[2].asin().to_degrees() - 38.0).abs() < 1e-6);
        // uurhoek 6 h (90°): west
        assert!(hadec_to_neu(90.0, 0.0, 52.0)[1] < -0.99);
        // de drie assen staan haaks op elkaar, aan beide kanten van de pier
        for (theta, delta) in [(20.0, 30.0), (200.0, 150.0), (-60.0, 80.0)] {
            let (pole, saddle, tube) = rig(theta, delta, 52.0);
            assert!(dot(pole, saddle).abs() < 1e-9);
            assert!(dot(saddle, tube).abs() < 1e-9);
        }
        // dezelfde plek aan de hemel, maar de buis aan de andere kant
        let (_, s1, t1) = rig(20.0, 30.0, 52.0);
        let (_, s2, t2) = rig(200.0, 150.0, 52.0);
        assert!(dot(t1, t2) > 0.999_999 && dot(s1, s2) < -0.999_999);
        // kijkt hij naar het westen, dan hangt de buis aan de oostkant
        assert!(s1[1] > 0.0);
    }

    #[test]
    fn east_is_right_when_looking_north() {
        // van het zuiden af naar het noorden kijken
        let cam = Cam::new(180.0, Pos2::ZERO, 1.0);
        assert!(cam.at([0.0, 1.0, 0.0]).x > 0.5);
        assert!(cam.at([0.0, 0.0, 1.0]).y < -0.5);
    }
}
