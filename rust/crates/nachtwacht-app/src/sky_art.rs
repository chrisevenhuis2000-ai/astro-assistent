//! De echte hemel als beeld: kleuren van schemering en nacht, sterren met hun eigen
//! helderheid en kleur, de Melkweg, en sterrenvelden met een sterrenbeeld. Gebruikt door de
//! hemelkoepel, de nachtgrafieken, het welkom en de lege schermen.

use crate::theme::{is_red, Palette};
use eframe::egui::{
    self, pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
};
use nachtwacht_core::stars::{bright_stars, figures, Star};

type Rgb = [f32; 3];

fn mix(a: Rgb, b: Rgb, f: f32) -> Rgb {
    let f = f.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * f,
        a[1] + (b[1] - a[1]) * f,
        a[2] + (b[2] - a[2]) * f,
    ]
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let f = ((x - a) / (b - a)).clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

/// Naar een schermkleur; in de rode modus blijft alleen de (gedimde) helderheid over, in rood.
pub fn to_color(p: &Palette, c: Rgb, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    if is_red(p) {
        let l = (0.3 * c[0] + 0.5 * c[1] + 0.2 * c[2]) / 255.0;
        let v = (l * 0.45 * p.accent.r() as f32).min(110.0) as u8;
        return Color32::from_rgb(v, 0, 0).gamma_multiply(a);
    }
    Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8).gamma_multiply(a)
}

/// Hoeveel schemering er nog is: 0 = astronomisch donker (zon −18°), 1 = zon aan de horizon.
fn twilight(sun_alt: f32) -> f32 {
    smooth(-18.0, 1.0, sun_alt)
}

/// Kleur van een heldere hemel op hoogte `alt` (graden), `sun_dist` graden in azimut van de zon
/// af, met de zon op `sun_alt`. De gloed zit laag aan de kant van de zon, zoals in het echt.
pub fn sky(alt: f32, sun_dist: f32, sun_alt: f32) -> Rgb {
    let h = 1.0 - (alt.clamp(0.0, 90.0) / 90.0); // 1 aan de horizon
    let night = mix([9.0, 13.0, 36.0], [32.0, 43.0, 88.0], h.powf(2.2));
    let tw = twilight(sun_alt);
    if tw <= 0.0 {
        return night;
    }
    let near = (sun_dist.to_radians().cos() * 0.5 + 0.5).powf(1.6);
    let day = mix([26.0, 44.0, 98.0], [92.0, 122.0, 184.0], h.powf(1.6));
    let c = mix(night, day, tw * (0.55 + 0.35 * near));
    let glow = near * h.powf(5.0) * smooth(0.02, 0.5, tw);
    mix(c, [236.0, 146.0, 92.0], glow * 0.85)
}

/// Kleur van een ster uit de kleurindex B−V.
pub fn star_color(p: &Palette, bv: f32) -> Color32 {
    if is_red(p) {
        return p.ink;
    }
    let c = if bv < 0.4 {
        mix(
            [168.0, 196.0, 255.0],
            [246.0, 247.0, 255.0],
            (bv + 0.2) / 0.6,
        )
    } else {
        mix(
            [246.0, 247.0, 255.0],
            [255.0, 196.0, 140.0],
            (bv - 0.4) / 1.2,
        )
    };
    Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8)
}

/// Straal en dekking van een ster van deze magnitude; `scale` 1 = klein beeld.
pub fn star_size(mag: f32, scale: f32) -> (f32, f32) {
    let k = (5.2 - mag).clamp(0.2, 6.5);
    (
        (0.50 + 0.08 * k + 0.036 * k * k) * scale,
        (0.34 + 0.19 * k).min(1.0),
    )
}

/// Teken één ster, met een zachte gloed om de helderste.
pub fn star(painter: &Painter, p: &Palette, c: Pos2, s: &Star, scale: f32, alpha: f32) {
    let (r, a) = star_size(s.mag, scale);
    let col = star_color(p, s.bv);
    let a = a * alpha;
    if a < 0.02 {
        return;
    }
    if s.mag < 1.8 {
        painter.circle_filled(c, r * 3.4, col.gamma_multiply(a * 0.07));
        painter.circle_filled(c, r * 2.0, col.gamma_multiply(a * 0.16));
    }
    painter.circle_filled(c, r.max(0.5), col.gamma_multiply(a));
}

/// Helderheid van de Melkweg (0..1) op een galactische plek: een band die naar het centrum toe
/// breder en helderder is, met de donkere spleet van Zwaan tot Schorpioen. Een schets, geen foto.
pub fn milky_way(l: f32, b: f32) -> f32 {
    let toward = 0.5 + 0.5 * l.to_radians().cos();
    let width = 7.0 + 7.0 * toward;
    let wob = 2.2 * (l * 0.061).sin() + 1.4 * (l * 0.147 + 1.0).sin();
    let core = (-((b - wob) / width).powi(2)).exp();
    let bright = 0.38 + 0.62 * toward.powf(1.4) + 0.18 * (-((l - 78.0) / 14.0).powi(2)).exp();
    let rift = if !(88.0..=330.0).contains(&l) {
        0.45 * (-((b - wob - 0.8) / 2.6).powi(2)).exp() * toward
    } else {
        0.0
    };
    let grain = 0.86 + 0.14 * (l * 0.31 + b * 0.8).sin() * (l * 0.13 - b * 0.45).cos();
    ((core * bright * grain) * (1.0 - rift)).clamp(0.0, 1.0)
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u32;
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor(), y.floor());
    let (fx, fy) = (smooth(0.0, 1.0, x - xi), smooth(0.0, 1.0, y - yi));
    let (xi, yi) = (xi as i32, yi as i32);
    let a = hash(xi, yi) + (hash(xi + 1, yi) - hash(xi, yi)) * fx;
    let b = hash(xi, yi + 1) + (hash(xi + 1, yi + 1) - hash(xi, yi + 1)) * fx;
    a + (b - a) * fy
}

/// Dichtheid van de wolken (0..1) bij een bewolkingsgraad `cover` (0..1). De vlekken zijn
/// willekeurig, het aandeel bedekte hemel volgt de verwachting; `drift` laat ze overdrijven.
pub fn clouds(alt: f32, az: f32, cover: f32, drift: f32) -> f32 {
    if cover <= 0.02 {
        return 0.0;
    }
    // op een vlak wolkendek geprojecteerd: naar de horizon toe dichter op elkaar
    let k = 1.0 / (alt.to_radians().sin() + 0.35);
    let (s, c) = az.to_radians().sin_cos();
    let (x, y) = (s * k * 2.6 + drift, c * k * 2.6);
    let n = 0.65 * noise(x + 40.0, y + 40.0) + 0.35 * noise(x * 2.3 + 90.0, y * 2.3 + 7.0);
    let edge = 0.82 - 0.72 * cover;
    smooth(edge, edge + 0.26, n) * (0.45 + 0.55 * cover)
}

/// Kleur van een wolk: grijsblauw, met wat schemerlicht erin.
pub fn cloud_color(sun_alt: f32) -> Rgb {
    mix([58.0, 66.0, 96.0], [150.0, 156.0, 182.0], twilight(sun_alt))
}

/// Achtergrond van een nachtgrafiek: de schemering loopt vloeiend over in de nacht. `dark` zijn
/// begin en eind van het echte donker als plek 0..1 op de tijdas.
pub fn night_gradient(painter: &Painter, p: &Palette, r: Rect, dark: Option<(f32, f32)>) {
    let sun_alt = |x: f32| -> f32 {
        match dark {
            Some((a, _)) if x < a => -18.0 * x / a.max(1e-3),
            Some((_, b)) if x > b => -18.0 * (1.0 - x) / (1.0 - b).max(1e-3),
            Some(_) => -18.0,
            // het wordt niet echt donker: midden in de nacht −14°
            None => -14.0 * (std::f32::consts::PI * x).sin(),
        }
    };
    let n = 48;
    let mut m = Mesh::default();
    for i in 0..=n {
        let x = i as f32 / n as f32;
        for (row, (alt, y)) in [(55.0, r.top()), (12.0, r.bottom())].iter().enumerate() {
            let c = sky(*alt, 70.0, sun_alt(x));
            // rustig houden: de lijnen erop moeten goed leesbaar blijven
            let c = mix([10.0, 13.0, 30.0], c, 0.62);
            m.colored_vertex(pos2(r.left() + x * r.width(), *y), to_color(p, c, 1.0));
            if i > 0 && row == 1 {
                let k = (i * 2) as u32;
                m.add_triangle(k - 2, k - 1, k);
                m.add_triangle(k - 1, k, k + 1);
            }
        }
    }
    painter.add(Shape::mesh(m));
}

/// Een stuk echte hemel in beeld.
pub struct Field<'a> {
    /// Midden (rechte klimming en declinatie in graden) en breedte van het beeld in graden.
    pub center: (f64, f64),
    pub width: f64,
    /// Afkortingen van de sterrenbeelden waarvan de lijnen getekend worden.
    pub figures: &'a [&'a str],
    /// Hoe ver de lijnen getekend zijn (0..1).
    pub reveal: f32,
    /// Naar de randen toe uitdoven in een ovaal.
    pub oval: bool,
    pub scale: f32,
}

/// Teken een [`Field`]: noord boven, oost links. `t` is de decorklok (twinkelen en heel traag
/// meedraaien met de hemel).
pub fn field(painter: &Painter, p: &Palette, r: Rect, f: &Field, t: f32) {
    let (ra0, dec0) = (f.center.0 + (t as f64 * 0.03) % 360.0, f.center.1);
    let (sd0, cd0) = dec0.to_radians().sin_cos();
    let px = r.width() as f64 / (2.0 * (f.width.to_radians() / 4.0).tan() * 2.0);
    // stereografisch: weinig vervorming, ook bij een breed veld
    let at = |ra: f64, dec: f64| -> Option<Pos2> {
        let (sd, cd) = dec.to_radians().sin_cos();
        let (sh, ch) = (ra - ra0).to_radians().sin_cos();
        let cosc = sd0 * sd + cd0 * cd * ch;
        if cosc < -0.2 {
            return None;
        }
        let k = 2.0 / (1.0 + cosc);
        let x = k * cd * sh;
        let y = k * (cd0 * sd - sd0 * cd * ch);
        Some(r.center() - vec2((x * px) as f32, (y * px) as f32))
    };
    let edge = |q: Pos2| -> f32 {
        if !f.oval {
            return 1.0;
        }
        let d = (q - r.center()) / (r.size() * 0.5);
        1.0 - smooth(0.45, 1.0, d.length())
    };
    let grown = r.expand(20.0);
    let line_col = if is_red(p) { p.accent2 } else { p.accent };
    for fig in figures().iter().filter(|g| f.figures.contains(&g.id)) {
        let n = (fig.points.len() - 1) as f32;
        for (i, w) in fig.points.windows(2).enumerate() {
            let k = (f.reveal * n - i as f32).clamp(0.0, 1.0);
            let (Some(a), Some(b)) = (at(w[0].0, w[0].1), at(w[1].0, w[1].1)) else {
                continue;
            };
            if k <= 0.0 || !(grown.contains(a) || grown.contains(b)) {
                continue;
            }
            // vlak voor de sterren stoppen, zodat de lijnen ze niet raken
            let d = b - a;
            let gap = (5.0 * f.scale / d.length().max(1.0)).min(0.3);
            let (a, b) = (a + d * gap, a + d * (gap + (1.0 - 2.0 * gap) * k));
            let e = edge(a + (b - a) * 0.5);
            painter.line_segment(
                [a, b],
                Stroke::new(1.1 * f.scale, line_col.gamma_multiply(0.55 * e)),
            );
        }
    }
    for (i, s) in bright_stars().iter().enumerate() {
        let Some(q) = at(s.ra, s.dec) else { continue };
        if !grown.contains(q) {
            continue;
        }
        let tw = if t > 0.0 {
            0.9 + 0.1 * (t * (0.8 + (i % 7) as f32 * 0.17) + i as f32).sin()
        } else {
            1.0
        };
        let dim = if is_red(p) { 0.7 } else { 1.0 };
        star(painter, p, q, s, f.scale, edge(q) * tw * dim);
    }
}

/// Spiraalstelsel van bovenaf, als textuur (één keer berekend): een zachte kern, twee
/// logaritmische armen, stofbanen en roze stervormingsgebieden.
fn galaxy_texture(ctx: &egui::Context) -> TextureHandle {
    let id = egui::Id::unique("stelsel-textuur");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return t;
    }
    let n = 256usize;
    let mut px = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            let x = (i as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let y = (j as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let r = (x * x + y * y).sqrt();
            let a = y.atan2(x);
            let fall = (-r * 3.4).exp() * smooth(1.0, 0.72, r);
            let wind = a - (r + 0.04).ln() * 2.7;
            let wob = 0.5 * noise(x * 6.0 + 9.0, y * 6.0 + 9.0) - 0.25;
            let arm = (0.5 + 0.5 * (2.0 * (wind + wob)).cos()).powf(2.2);
            let dust = (0.5 + 0.5 * (2.0 * (wind + wob) + 0.95).cos()).powf(7.0);
            let grain = 0.6 + 0.8 * noise(x * 38.0 + 70.0, y * 38.0 + 70.0);
            let disc = fall * (0.22 + 1.5 * arm * grain * smooth(0.05, 0.25, r));
            let disc = disc * (1.0 - 0.6 * dust * smooth(0.08, 0.2, r));
            let core = (-(r / 0.10).powi(2)).exp() + 0.45 * (-(r / 0.2).powi(2)).exp();
            let pink = arm
                * smooth(0.62, 0.95, noise(x * 27.0 + 3.0, y * 27.0 + 5.0))
                * smooth(0.3, 0.8, noise(x * 9.0 + 31.0, y * 9.0 + 15.0))
                * smooth(0.18, 0.3, r)
                * fall
                * 1.6;
            let c = [
                disc * 176.0 + core * 255.0 + pink * 230.0,
                disc * 204.0 + core * 232.0 + pink * 110.0,
                disc * 255.0 + core * 196.0 + pink * 160.0,
            ];
            let v = c[0].max(c[1]).max(c[2]).max(1.0);
            let al = (v / 255.0).min(1.0);
            let q = |k: f32| (k / v * 255.0).clamp(0.0, 255.0) as u8;
            px.push(Color32::from_rgba_unmultiplied(
                q(c[0]),
                q(c[1]),
                q(c[2]),
                (al * 255.0) as u8,
            ));
        }
    }
    let img = egui::ColorImage::new([n, n], px);
    let tex = ctx.load_texture("stelsel", img, egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// Teken het spiraalstelsel rond `c`, schuin gezien en gedraaid over `spin` radialen.
pub fn galaxy(painter: &Painter, p: &Palette, c: Pos2, radius: f32, spin: f32) {
    let tex = galaxy_texture(painter.ctx());
    let tint = if is_red(p) {
        p.accent.gamma_multiply(0.8)
    } else {
        Color32::WHITE
    };
    let (ts, tc) = (-0.42f32).sin_cos();
    let mut m = Mesh::with_texture(tex.id());
    for (u, v) in [(0.0f32, 0.0f32), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let (x, y) = ((u * 2.0 - 1.0) * radius, (v * 2.0 - 1.0) * radius);
        let (s, k) = spin.sin_cos();
        let (x, y) = (x * k - y * s, (x * s + y * k) * 0.52);
        m.vertices.push(egui::epaint::Vertex {
            pos: c + vec2(x * tc - y * ts, x * ts + y * tc),
            uv: pos2(u, v),
            color: tint,
        });
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(m));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_gets_darker_after_sunset_and_glows_toward_sun() {
        let lum = |c: Rgb| c[0] + c[1] + c[2];
        assert!(lum(sky(10.0, 0.0, -3.0)) > lum(sky(10.0, 0.0, -10.0)));
        assert!(lum(sky(10.0, 0.0, -10.0)) > lum(sky(10.0, 0.0, -18.0)));
        // warm aan de kant van de zon, blauw ertegenover
        let (a, b) = (sky(2.0, 0.0, -4.0), sky(2.0, 180.0, -4.0));
        assert!(a[0] > a[2] && b[2] > b[0], "{a:?} {b:?}");
        // onder −18° verandert er niets meer
        assert_eq!(sky(30.0, 0.0, -18.0), sky(30.0, 0.0, -40.0));
    }

    #[test]
    fn cloud_patches_follow_the_forecast() {
        let share = |cover: f32| {
            let mut n = 0.0;
            for i in 0..18 {
                for j in 0..36 {
                    n += clouds(i as f32 * 5.0, j as f32 * 10.0, cover, 0.0);
                }
            }
            n / (18.0 * 36.0)
        };
        assert_eq!(share(0.0), 0.0);
        assert!(share(0.2) < share(0.5) && share(0.5) < share(0.9));
        assert!(share(1.0) > 0.85, "{}", share(1.0));
    }
}
