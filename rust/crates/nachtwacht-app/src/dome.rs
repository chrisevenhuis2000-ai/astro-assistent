//! De hemelkoepel van "Vannacht" in 3D: de echte hemel boven je plek (schemering, sterren,
//! sterrenbeelden, Melkweg, verwachte bewolking), je horizon als silhouet, en de banen van de
//! maan en je doelen. Slepen draait de koepel; de tijdlijn eronder kiest het moment of speelt de
//! hele nacht af. De grafieken op hetzelfde scherm volgen dezelfde klok.
//!
//! Geen 3D-bibliotheek: een eenvoudige projectie (draaien om de verticaal, kantelen, een beetje
//! perspectief) en tekenen van achter naar voor met de egui-painter.

use crate::theme::{is_red, Palette};
use crate::widgets::local;
use crate::{fx, sky_art};
use chrono::{DateTime, Utc};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui,
};
use nachtwacht_core::astro::Night;
use nachtwacht_core::ephem::{self, Observer};
use nachtwacht_core::stars;
use nachtwacht_core::weather::Hour;
use nachtwacht_i18n::tr;
use std::f32::consts::{PI, TAU};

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

/// Alles wat de koepel nodig heeft naast de nacht zelf.
pub struct Sky<'a> {
    pub lat: f64,
    pub lon: f64,
    pub elevation: f64,
    pub horizon: &'a [[f64; 2]],
    pub hours: &'a [Hour],
    pub paths: &'a [Path<'a>],
}

// ------------------------------------------------------------------------------------------
// De nachtklok: het moment dat de koepel en de grafieken eronder samen laten zien.

/// Duur van het afspelen van een hele nacht en van de korte aanloop bij het openen (s).
const PLAY_S: f32 = 18.0;
const INTRO_S: f32 = 2.6;

#[derive(Clone, Copy, Default)]
struct Clock {
    /// Zelf gekozen moment; `None` = het standaardmoment (nu, of vroeg in de nacht).
    picked: Option<f32>,
    /// Afspelen: begin (egui-tijd) en het moment waar het begon.
    play: Option<(f64, f32)>,
    /// Aanloop van zonsondergang naar het standaardmoment, één keer per keer dat de app draait.
    intro: Option<f64>,
    seen: bool,
    shown: f32,
}

fn clock_id() -> egui::Id {
    egui::Id::unique("nachtklok")
}

fn edit_clock<R>(ctx: &egui::Context, f: impl FnOnce(&mut Clock) -> R) -> R {
    let mut c: Clock = ctx.data(|d| d.get_temp(clock_id())).unwrap_or_default();
    let r = f(&mut c);
    ctx.data_mut(|d| d.insert_temp(clock_id(), c));
    r
}

/// Het moment van de nacht dat nu getoond wordt (0 = zon onder, 1 = zon op). Eén keer per beeld
/// aanroepen, vóór de koepel en de grafieken. `default` is waar de klok zonder keuze staat.
pub fn tick(ctx: &egui::Context, default: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    edit_clock(ctx, |c| {
        if !c.seen {
            c.seen = true;
            c.intro = fx::intro_allowed().then_some(now);
        }
        let mut t = c.picked.unwrap_or(default);
        if let Some(at) = c.intro {
            let f = fx::fade_progress(now, at, INTRO_S);
            t = default * fx::ease_in_out(f);
            if f >= 1.0 {
                c.intro = None;
            }
            ctx.request_repaint();
        }
        if let Some((at, from)) = c.play {
            t = from + (now - at) as f32 / PLAY_S;
            if t >= 1.0 {
                t = 1.0;
                c.play = None;
            }
            c.picked = Some(t);
            fx::play_tick(ctx);
        }
        c.shown = t.clamp(0.0, 1.0);
        c.shown
    })
}

/// Het getoonde moment, voor de grafieken onder de koepel.
pub fn playhead(ctx: &egui::Context) -> f32 {
    edit_clock(ctx, |c| c.shown)
}

/// Zet de klok zelf op een moment (slepen); afspelen en de aanloop stoppen dan.
pub fn pick(ctx: &egui::Context, t: f32) {
    edit_clock(ctx, |c| {
        c.picked = Some(t.clamp(0.0, 1.0));
        c.play = None;
        c.intro = None;
        c.shown = t.clamp(0.0, 1.0);
    });
}

fn toggle_play(ctx: &egui::Context) {
    let now = ctx.input(|i| i.time);
    edit_clock(ctx, |c| {
        c.intro = None;
        c.play = match c.play {
            Some(_) => None,
            None => Some((now, if c.shown > 0.98 { 0.0 } else { c.shown })),
        };
    });
}

/// Bewolking (0..1) op een moment, tussen de uren in vloeiend.
fn cover_at(hours: &[Hour], t: DateTime<Utc>) -> Option<f32> {
    let i = hours.iter().rposition(|h| h.time <= t)?;
    let a = &hours[i];
    let b = hours.get(i + 1).unwrap_or(a);
    let f = ((t - a.time).num_seconds() as f32 / 3600.0).clamp(0.0, 1.0);
    Some(((a.cloud as f32) * (1.0 - f) + b.cloud as f32 * f) / 100.0)
}

/// Teken de koepel op moment `t_sel` (0 = zonsondergang, 1 = zonsopgang): de hemel met
/// schemering, wolken, Melkweg en sterren aan de binnenkant, je horizon als silhouet, en de
/// banen van de maan en je doelen.
pub fn sky_dome(ui: &mut Ui, p: &Palette, n: &Night, sky: &Sky, t_sel: f32, height: f32) {
    let id = egui::Id::unique("koepel");
    const HOME: View = View {
        yaw: PI,
        tilt: 0.32,
    };
    let mut view: View = ui.data(|d| d.get_temp(id)).unwrap_or(HOME);
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    if resp.dragged() {
        let d = resp.drag_delta();
        view.yaw -= d.x * 0.008;
        view.tilt = (view.tilt + d.y * 0.004).clamp(0.12, 1.2);
    }
    if resp.double_clicked() {
        // via de kortste weg terug
        view.yaw = HOME.yaw + ((view.yaw - HOME.yaw) / TAU).round() * TAU;
        view.tilt = HOME.tilt;
    }
    let yaw = ui
        .ctx()
        .animate_value_with_time(id.with("yaw"), view.yaw, 0.16);
    let tilt = ui
        .ctx()
        .animate_value_with_time(id.with("tilt"), view.tilt, 0.16);
    ui.data_mut(|d| d.insert_temp(id, view));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if resp.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect);
    let red = is_red(p);
    let st = tilt.sin();
    let r = (rect.width() * 0.44).min((rect.height() - 58.0) / (0.98 + 1.2 * st));
    let pr = Proj {
        c: pos2(rect.center().x, rect.bottom() - r * st * 1.2 - 24.0),
        r,
        yaw,
        tilt,
    };
    let span = (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    let t_at = n.sunset + chrono::Duration::seconds((span * t_sel.clamp(0.0, 1.0)) as i64);
    let obs = Observer::new(sky.lat, sky.lon, sky.elevation);
    let sun = obs.sun(t_at);
    let moon = obs.moon(t_at);
    let lst = ephem::last_deg(t_at, sky.lon);
    let cover = cover_at(sky.hours, t_at);
    let cov = cover.unwrap_or(0.0);
    let drift = t_sel * 5.0;
    let dark = 1.0 - sky_art::smooth(-14.0, -3.0, sun.alt as f32);
    let moonlight = if moon.alt > 0.0 {
        n.moon_illum as f32 / 100.0 * sky_art::smooth(0.0, 25.0, moon.alt as f32)
    } else {
        0.0
    };

    // --- grond
    let ring: Vec<Pos2> = (0..72).map(|i| pr.at(0.0, i as f64 * 5.0).0).collect();
    painter.add(Shape::convex_polygon(
        ring,
        p.night.lerp_to_gamma(p.surface, 0.5),
        Stroke::new(1.0, p.border),
    ));

    // --- hemel: één net over de koepel met een kleur per punt; de voorkant is doorzichtig
    let (na, nz) = (15usize, 60usize);
    let mut mesh = egui::Mesh::default();
    for i in 0..=na {
        // dichter op elkaar bij de horizon, daar verandert de kleur het snelst
        let f = i as f32 / na as f32;
        let alt = 90.0 * f * (0.45 + 0.55 * f);
        for j in 0..=nz {
            let az = j as f32 * 360.0 / nz as f32;
            let (q, depth) = pr.at(alt as f64, az as f64);
            let inside = sky_art::smooth(-0.30, 0.02, depth);
            let mut c = sky_art::sky(alt, az - sun.az as f32, sun.alt as f32);
            if inside > 0.0 {
                if dark > 0.0 {
                    let (ra, dec) = stars::ra_dec(alt as f64, az as f64, lst, sky.lat);
                    let (l, b) = stars::galactic(ra, dec);
                    let air = sky_art::smooth(0.0, 25.0, alt);
                    let mw = sky_art::milky_way(l as f32, b as f32)
                        * dark
                        * air
                        * (1.0 - 0.85 * moonlight);
                    for (k, w) in [66.0, 74.0, 104.0].iter().enumerate() {
                        c[k] += mw * w;
                    }
                    // maanlicht maakt de hele hemel wat lichter, het meest rond de maan
                    let d = separation(alt, az, moon.alt as f32, moon.az as f32);
                    let glow = moonlight * dark * (0.16 + 0.5 * (-(d / 22.0).powi(2)).exp());
                    for (k, w) in [62.0, 74.0, 104.0].iter().enumerate() {
                        c[k] += glow * w;
                    }
                }
                let cl = sky_art::clouds(alt, az, cov, drift) * 0.8;
                let cc = sky_art::cloud_color(sun.alt as f32);
                for k in 0..3 {
                    c[k] += (cc[k] - c[k]) * cl;
                }
            }
            mesh.colored_vertex(q, sky_art::to_color(p, c, inside));
            if i > 0 && j > 0 {
                let w = (nz + 1) as u32;
                let k = i as u32 * w + j as u32;
                mesh.add_triangle(k, k - 1, k - w);
                mesh.add_triangle(k - 1, k - w - 1, k - w);
            }
        }
    }
    painter.add(Shape::mesh(mesh));

    // zichtbaarheid van sterren en lijnen op een plek: niet door wolken, schemering of de
    // voorkant van de koepel heen
    let shine = |alt: f64, az: f64, depth: f32| -> f32 {
        let air = sky_art::smooth(0.0, 12.0, alt as f32);
        let cl = sky_art::clouds(alt as f32, az as f32, cov, drift);
        dark * air * (1.0 - cl).powi(2) * sky_art::smooth(-0.02, 0.10, depth)
    };

    // --- sterrenbeelden; die onder de muis licht op en krijgt zijn naam
    let mouse = resp.hover_pos().filter(|_| !resp.dragged());
    let mut near: Option<(f32, &str, &str)> = None;
    let mut segs: Vec<(&str, [Pos2; 2], f32)> = Vec::new();
    for fig in stars::figures() {
        for w in fig.points.windows(2) {
            let a = stars::alt_az(w[0].0, w[0].1, lst, sky.lat);
            let b = stars::alt_az(w[1].0, w[1].1, lst, sky.lat);
            if a.0 < 0.0 || b.0 < 0.0 {
                continue;
            }
            let ((qa, da), (qb, db)) = (pr.at(a.0, a.1), pr.at(b.0, b.1));
            let v = shine(a.0, a.1, da).min(shine(b.0, b.1, db));
            if v < 0.03 {
                continue;
            }
            segs.push((fig.id, [qa, qb], v));
            if let Some(m) = mouse {
                let d = seg_distance(m, qa, qb);
                if d < 12.0 && near.is_none_or(|x| d < x.0) {
                    near = Some((d, fig.id, fig.name));
                }
            }
        }
    }
    for (id, s, v) in &segs {
        let hot = near.is_some_and(|x| x.1 == *id);
        let (w, a) = if hot { (1.4, 0.95) } else { (1.0, 0.30) };
        painter.line_segment(*s, Stroke::new(w, p.accent.gamma_multiply(a * v)));
    }
    let faintest = 4.8 - 1.4 * moonlight;
    let scale = (r / 230.0).clamp(0.8, 1.6);
    for s in stars::bright_stars()
        .iter()
        .take_while(|s| s.mag <= faintest)
    {
        let (alt, az) = stars::alt_az(s.ra, s.dec, lst, sky.lat);
        if alt <= 0.0 {
            continue;
        }
        let (q, depth) = pr.at(alt, az);
        let v = shine(alt, az, depth) * if red { 0.75 } else { 1.0 };
        sky_art::star(&painter, p, q, s, scale, v);
    }

    // --- lijnen van de koepel: heel dun, alleen als houvast
    let grid = Stroke::new(1.0, p.ink.gamma_multiply(0.07));
    for alt in [30.0, 60.0] {
        painter.add(Shape::line(
            (0..=72).map(|i| pr.at(alt, i as f64 * 5.0).0).collect(),
            grid,
        ));
    }
    for az in (0..180).step_by(45) {
        painter.add(Shape::line(
            (0..=36)
                .map(|i| {
                    let a = i as f64 * 5.0;
                    if a <= 90.0 {
                        pr.at(a, az as f64).0
                    } else {
                        pr.at(180.0 - a, az as f64 + 180.0).0
                    }
                })
                .collect(),
            grid,
        ));
    }

    // --- je horizon als silhouet: muren, daken en bomen dekken de hemel af
    let wall = if red {
        Color32::BLACK
    } else {
        Color32::from_rgb(6, 7, 16)
    };
    let mut quads: Vec<(f32, [Pos2; 4])> = (0..72)
        .map(|i| {
            let (a0, a1) = (i as f64 * 5.0, (i + 1) as f64 * 5.0);
            let h0 = nachtwacht_core::astro::horizon_alt(sky.horizon, a0);
            let h1 = nachtwacht_core::astro::horizon_alt(sky.horizon, a1);
            let q = [pr.at(0.0, a0), pr.at(0.0, a1), pr.at(h1, a1), pr.at(h0, a0)];
            let depth = q.iter().map(|x| x.1).sum::<f32>() / 4.0;
            (depth, q.map(|x| x.0))
        })
        .collect();
    quads.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (depth, q) in &quads {
        let back = sky_art::smooth(-0.25, 0.25, *depth);
        let mut m = egui::Mesh::default();
        for v in q {
            m.colored_vertex(*v, wall.gamma_multiply(0.16 + 0.50 * back));
        }
        m.add_triangle(0, 1, 2);
        m.add_triangle(0, 2, 3);
        painter.add(Shape::mesh(m));
        painter.line_segment(
            [q[3], q[2]],
            Stroke::new(1.3, p.horizon.gamma_multiply(0.35 + 0.5 * back)),
        );
    }

    // --- windrichtingen op de rand
    for (az, name) in [
        (0.0, "N"),
        (45.0, ""),
        (90.0, tr!("O")),
        (135.0, ""),
        (180.0, tr!("Z")),
        (225.0, ""),
        (270.0, "W"),
        (315.0, ""),
    ] {
        let (q, depth) = pr.at(0.0, az);
        let out = (q - pr.c).normalized();
        painter.line_segment(
            [q, q + out * if name.is_empty() { 3.0 } else { 5.0 }],
            Stroke::new(1.0, p.faint),
        );
        // achteraan staat de letter binnen de ring, op de grond
        let at = if depth > 0.3 {
            q + vec2(0.0, 13.0)
        } else {
            q + out * 14.0
        };
        painter.text(
            at,
            Align2::CENTER_CENTER,
            name,
            FontId::new(11.5, crate::theme::medium()),
            p.muted,
        );
    }

    // --- banen: wat geweest is dun, wat nog komt helder; onder de horizon niet
    let moon_pts: Vec<(DateTime<Utc>, f64, f64)> = n
        .moon_alt
        .iter()
        .zip(&n.moon_az)
        .map(|((t, alt), az)| (*t, *alt, *az))
        .collect();
    let mut labels: Vec<(Pos2, String, Color32, f64, bool)> = Vec::new();
    let mut draw_path = |pts: &[(DateTime<Utc>, f64, f64)], col: Color32, name: &str, moon| {
        for w in pts.windows(2) {
            if w[0].1 < 0.0 || w[1].1 < 0.0 {
                continue;
            }
            let (a, da) = pr.at(w[0].1, w[0].2);
            let (b, db) = pr.at(w[1].1, w[1].2);
            let back = sky_art::smooth(-0.3, 0.2, da + db);
            let past = w[1].0 <= t_at;
            let k = if past { 0.32 } else { 0.95 } * (0.55 + 0.45 * back);
            painter.line_segment(
                [a, b],
                Stroke::new(if past { 1.3 } else { 1.9 }, col.gamma_multiply(k)),
            );
        }
        // plek op het gekozen moment, tussen twee punten in
        if let Some(i) = pts.iter().rposition(|q| q.0 <= t_at) {
            let a = pts[i];
            let b = pts.get(i + 1).copied().unwrap_or(a);
            let f = ((t_at - a.0).num_seconds() as f64 / 600.0).clamp(0.0, 1.0);
            let alt = a.1 + (b.1 - a.1) * f;
            let daz = (b.2 - a.2 + 540.0).rem_euclid(360.0) - 180.0;
            if alt > 0.0 {
                let (s, _) = pr.at(alt, a.2 + daz * f);
                labels.push((s, name.to_string(), col, alt, moon));
            }
        }
    };
    draw_path(&moon_pts, p.moon, tr!("Maan"), true);
    for path in sky.paths {
        draw_path(&path.points, path.color, path.name, false);
    }

    let mut hover_text: Option<String> = None;
    let mut taken: Vec<Rect> = Vec::new();
    for (s, name, col, alt, is_moon) in &labels {
        if *is_moon {
            painter.circle_filled(*s, 17.0, p.moon.gamma_multiply(0.05));
            moon_sphere(&painter, p, *s, 9.0, n.moon_illum, n.moon_waxing);
        } else {
            painter.circle_filled(*s, 9.0, col.gamma_multiply(0.22));
            painter.circle_filled(*s, 5.5, p.night);
            painter.circle_filled(*s, 4.0, *col);
        }
        let g = painter.layout_no_wrap(
            name.clone(),
            FontId::new(12.0, crate::theme::medium()),
            p.ink,
        );
        // rechtsboven, of onder de stip als daar al een naam staat of de rand te dichtbij is
        let mut at = *s + vec2(12.0, -10.0 - g.size().y);
        if at.x + g.size().x > rect.right() - 4.0 {
            at.x = s.x - 12.0 - g.size().x;
        }
        let mut lab = Rect::from_min_size(at, g.size()).expand2(vec2(5.0, 2.0));
        if taken.iter().any(|t| t.intersects(lab)) {
            lab = lab.translate(vec2(0.0, g.size().y + 22.0));
        }
        painter.rect_filled(lab, 4.0, p.night.gamma_multiply(0.62));
        painter.galley(lab.min + vec2(5.0, 2.0), g, p.ink);
        taken.push(lab);
        if mouse.is_some_and(|m| m.distance(*s) < 14.0) {
            hover_text = Some(tr!(
                "{name} · {t} · {alt}° hoog",
                name = name,
                t = local(t_at),
                alt = format!("{alt:.0}")
            ));
        }
    }

    // --- het moment in woorden, rechtsboven
    let clock = painter.text(
        rect.right_top() + vec2(0.0, -4.0),
        Align2::RIGHT_TOP,
        local(t_at),
        FontId::new(22.0, crate::theme::semibold()),
        p.ink,
    );
    let light = if sun.alt < -18.0 {
        tr!("Astronomisch donker")
    } else if sun.alt < -12.0 {
        tr!("Astronomische schemering")
    } else if sun.alt < -6.0 {
        tr!("Nautische schemering")
    } else {
        tr!("Burgerlijke schemering")
    };
    let mut y = clock.bottom() + 2.0;
    let mut line = |text: &str| {
        let g = painter.text(
            pos2(rect.right(), y),
            Align2::RIGHT_TOP,
            text,
            FontId::proportional(12.0),
            p.muted,
        );
        y = g.bottom() + 1.0;
    };
    line(light);
    if let Some(c) = cover {
        line(&tr!("{a}% bewolkt", a = format!("{:.0}", c * 100.0)));
    }

    // --- naam van het sterrenbeeld onder de muis, linksboven; anders de uitleg bij hover
    let hint = ui
        .ctx()
        .animate_bool_with_time(id.with("hint"), resp.hovered(), 0.2);
    if let (Some((_, _, name)), None) = (near, &hover_text) {
        painter.text(
            rect.left_top(),
            Align2::LEFT_TOP,
            name,
            FontId::new(14.0, crate::theme::semibold()),
            p.ink,
        );
    } else if hint > 0.0 {
        let g = painter.layout(
            tr!("Slepen = draaien · dubbelklik = terug").to_string(),
            FontId::proportional(11.5),
            p.muted,
            150.0,
        );
        painter.galley_with_override_text_color(rect.left_top(), g, p.muted.gamma_multiply(hint));
    }
    if let Some(t) = hover_text {
        resp.on_hover_text(t);
    }
}

fn separation(alt1: f32, az1: f32, alt2: f32, az2: f32) -> f32 {
    let (a, b) = (alt1.to_radians(), alt2.to_radians());
    let d = (az1 - az2).to_radians();
    (a.sin() * b.sin() + a.cos() * b.cos() * d.cos())
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn seg_distance(m: Pos2, a: Pos2, b: Pos2) -> f32 {
    let d = b - a;
    let f = ((m - a).dot(d) / d.length_sq().max(1e-3)).clamp(0.0, 1.0);
    m.distance(a + d * f)
}

/// Hoogte van de tijdlijn onder de koepel.
pub const SCRUB_H: f32 = 40.0;

/// Tijdlijn onder de koepel: afspelen, en een schuif met de hemelkleur van de nacht erin.
pub fn time_scrubber(ui: &mut Ui, p: &Palette, n: &Night, t_sel: f32) {
    let ctx = ui.ctx().clone();
    let (full, _) = ui.allocate_exact_size(vec2(ui.available_width(), SCRUB_H), Sense::hover());
    let painter = ui.painter_at(full.expand(2.0));

    // --- knop
    let b = Rect::from_center_size(
        pos2(full.left() + 15.0, full.top() + 13.0),
        vec2(28.0, 28.0),
    );
    let br = ui.interact(b, egui::Id::unique("koepel-afspelen"), Sense::click());
    let playing = edit_clock(&ctx, |c| c.play.is_some());
    let label = if playing {
        tr!("Pauze")
    } else {
        tr!("Nacht afspelen")
    };
    br.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if br.clicked() {
        toggle_play(&ctx);
    }
    let h = ctx.animate_bool_with_time(br.id, br.hovered() || br.has_focus(), 0.12);
    let c = b.center();
    painter.circle(
        c,
        13.0,
        p.surface3.lerp_to_gamma(p.accent, h),
        Stroke::new(1.0, p.border.lerp_to_gamma(p.accent, h)),
    );
    let ink = p.ink.lerp_to_gamma(crate::widgets::ON_ACCENT, h);
    if playing {
        for x in [-3.0, 3.0] {
            painter.rect_filled(
                Rect::from_center_size(c + vec2(x, 0.0), vec2(2.6, 9.0)),
                1.0,
                ink,
            );
        }
    } else {
        painter.add(Shape::convex_polygon(
            vec![
                c + vec2(-3.0, -5.0),
                c + vec2(5.5, 0.0),
                c + vec2(-3.0, 5.0),
            ],
            ink,
            Stroke::NONE,
        ));
    }
    br.on_hover_text(label);

    // --- schuif
    let rect = Rect::from_min_max(pos2(full.left() + 38.0, full.top()), full.max);
    let resp = ui.interact(
        rect,
        egui::Id::unique("koepel-schuif"),
        Sense::click_and_drag(),
    );
    let track = Rect::from_x_y_ranges(
        (rect.left() + 8.0)..=(rect.right() - 8.0),
        (rect.top() + 9.0)..=(rect.top() + 17.0),
    );
    let span = (n.sunrise - n.sunset).num_seconds().max(1) as f32;
    let frac = |t: DateTime<Utc>| ((t - n.sunset).num_seconds() as f32 / span).clamp(0.0, 1.0);
    let dark = n
        .dark_start
        .zip(n.dark_end)
        .map(|(a, b)| (frac(a), frac(b)));
    sky_art::night_gradient(&painter, p, track, dark);
    painter.rect_stroke(
        track,
        2.0,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Outside,
    );
    let mut t_now = t_sel;
    if let Some(m) = resp.interact_pointer_pos() {
        t_now = ((m.x - track.left()) / track.width()).clamp(0.0, 1.0);
        pick(&ctx, t_now);
    }
    resp.widget_info(|| egui::WidgetInfo::slider(true, t_now as f64, tr!("Moment van de nacht")));
    let t_at = n.sunset + chrono::Duration::seconds((span * t_now) as i64);
    let x = track.left() + t_now * track.width();
    let hot = ctx.animate_bool_with_time(resp.id, resp.hovered() || resp.dragged(), 0.12);
    painter.rect(
        Rect::from_center_size(pos2(x, track.center().y), vec2(5.0 + hot, 18.0 + 2.0 * hot)),
        3.0,
        p.ink,
        Stroke::new(2.0, p.surface),
        egui::StrokeKind::Outside,
    );
    if resp.hovered() || resp.dragged() {
        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
    }
    // het gekozen tijdstip; de begin- en eindtijd wijken als het label ze zou raken
    let font = FontId::proportional(11.5);
    let sel = painter.layout_no_wrap(
        local(t_at),
        FontId::new(11.5, crate::theme::medium()),
        p.ink,
    );
    let half = sel.size().x / 2.0;
    let cx = x.clamp(track.left() + half, track.right() - half);
    let start = painter.layout_no_wrap(local(n.sunset), font.clone(), p.muted);
    let end = painter.layout_no_wrap(local(n.sunrise), font, p.muted);
    let gap = 8.0;
    let y = rect.bottom();
    if cx - half > track.left() + start.size().x + gap {
        painter.galley(pos2(track.left(), y - start.size().y), start, p.muted);
    }
    if cx + half < track.right() - end.size().x - gap {
        painter.galley(
            pos2(track.right() - end.size().x, y - end.size().y),
            end,
            p.muted,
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
    // de grote maria, alleen waar de zon erop schijnt
    if r >= 8.0 {
        for (x, y, s) in [
            (-0.38f32, -0.30f32, 0.27f32),
            (0.12, -0.42, 0.19),
            (0.42, -0.12, 0.17),
            (0.55, 0.16, 0.12),
            (-0.52, 0.10, 0.24),
            (-0.18, 0.34, 0.15),
        ] {
            let edge = side * k * (1.0 - y * y).sqrt();
            if (x - edge) * side > s {
                painter.circle_filled(c + vec2(x, y) * r, s * r, p.surface3.gamma_multiply(0.20));
                painter.circle_filled(
                    c + vec2(x, y) * r,
                    s * r * 0.65,
                    p.surface3.gamma_multiply(0.16),
                );
            }
        }
    }
    painter.circle_stroke(c, r, Stroke::new(1.0, p.moon.gamma_multiply(0.35)));
}
