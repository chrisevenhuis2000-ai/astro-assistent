//! Hemelbeelden in het venster: laden op de achtergrond, als textuur bewaren (ook in rood voor
//! de nachtmodus) en tekenen: doelbeeld met je 6D-kader, poolzoeker met echte sterren en de
//! zoekkaart voor het blote oog. Zelfde gedrag als `astroassist/ui/skyview.py`.

use crate::theme::Palette;
use crate::{Msg, Shared};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, CornerRadius, FontId, Mesh, Pos2, Rect, Shape,
    Stroke, TextureHandle, Ui, Vec2,
};
use nachtwacht_core::skyimages::{self as sky, SkyMeta};
use nachtwacht_i18n::tr;
use std::collections::HashMap;

/// Wat een achtergrondtaak teruggeeft.
pub struct Loaded {
    pub meta: Option<SkyMeta>,
    pub color: ColorImage,
    pub red: ColorImage,
    pub credit: String,
    /// (tekst, adres) voor de bronvermelding
    pub links: Vec<(String, String)>,
}

pub struct Ready {
    pub meta: Option<SkyMeta>,
    pub tex: TextureHandle,
    pub red: TextureHandle,
    pub size: Vec2,
    pub credit: String,
    pub links: Vec<(String, String)>,
}

impl Ready {
    pub fn texture(&self, p: &Palette) -> &TextureHandle {
        if crate::theme::is_red(p) {
            &self.red
        } else {
            &self.tex
        }
    }
}

pub enum Entry {
    Loading,
    Failed(String),
    Ready(Box<Ready>),
}

#[derive(Default)]
pub struct SkyState {
    pub images: HashMap<String, Entry>,
    pub prefetched: bool,
}

/// JPG/PNG → kleur en rood (zelfde helderheid, alleen rood: max(R, G, B)).
pub fn decode(data: &[u8]) -> Result<(ColorImage, ColorImage), String> {
    let img = image::load_from_memory(data)
        .map_err(|e| tr!("beeld onleesbaar: {e}", e = e))?
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let color = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
    let red: Vec<u8> = img
        .as_raw()
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[0].max(p[1]).max(p[2]), 0, 0, 255])
        .collect();
    Ok((color, ColorImage::from_rgba_unmultiplied(size, &red)))
}

impl Shared {
    /// Start het laden van een hemelbeeld als het er nog niet is.
    pub fn request_sky(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        job: impl FnOnce() -> Result<Loaded, String> + Send + 'static,
    ) {
        if self.sky.images.contains_key(key) {
            return;
        }
        self.sky.images.insert(key.to_string(), Entry::Loading);
        let key = key.to_string();
        self.spawn(ctx, move || Msg::Sky(key, job()));
    }

    pub fn sky_loaded(&mut self, ctx: &egui::Context, key: String, res: Result<Loaded, String>) {
        let e = match res {
            Ok(l) => {
                let size = vec2(l.color.width() as f32, l.color.height() as f32);
                let o = egui::TextureOptions::LINEAR;
                Entry::Ready(Box::new(Ready {
                    meta: l.meta,
                    tex: ctx.load_texture(format!("{key}-kleur"), l.color, o),
                    red: ctx.load_texture(format!("{key}-rood"), l.red, o),
                    size,
                    credit: l.credit,
                    links: l.links,
                }))
            }
            Err(e) => Entry::Failed(e),
        };
        self.sky.images.insert(key, e);
    }

    /// Survey-opnames van de doelen van vannacht alvast binnenhalen (voor op het balkon zonder wifi).
    pub fn prefetch_sky(&mut self, ctx: &egui::Context) {
        if self.sky.prefetched {
            return;
        }
        self.sky.prefetched = true;
        let fov = nachtwacht_core::astro::fov_deg(&self.settings.optics());
        let survey = self.survey_key();
        let todo: Vec<_> = self
            .plans
            .iter()
            .filter(|p| p.usable_hours > 0.0)
            .map(|p| {
                let t = &p.target;
                sky::target_survey_args(&survey, t.ra_h * 15.0, t.dec_d, t.size_w, t.size_h, fov.0)
            })
            .collect();
        let _ = ctx;
        std::thread::spawn(move || {
            for (s, ra, dec, f) in todo {
                if sky::survey_image(s, ra, dec, f, 900, 600).is_err() {
                    return; // geen internet: gewoon stoppen
                }
            }
        });
    }

    pub fn survey_key(&self) -> String {
        self.settings.data["sky"]["survey"]
            .as_str()
            .unwrap_or("dss")
            .to_string()
    }
}

pub fn survey_job(
    s: &'static str,
    ra: f64,
    dec: f64,
    fov: f64,
    w: u32,
    h: u32,
) -> impl FnOnce() -> Result<Loaded, String> + Send + 'static {
    move || {
        let img = sky::survey_image(s, ra, dec, fov, w, h)?;
        let (color, red) = decode(&img.data)?;
        Ok(Loaded {
            credit: img.meta.credit.clone(),
            meta: Some(img.meta),
            color,
            red,
            links: vec![],
        })
    }
}

pub fn wiki_job(name: String) -> impl FnOnce() -> Result<Loaded, String> + Send + 'static {
    move || {
        let ph = sky::wiki_photo(&name, 900)?;
        let (color, red) = decode(&ph.data)?;
        Ok(Loaded {
            meta: None,
            color,
            red,
            credit: tr!("maker en licentie staan op de bestandspagina").into(),
            links: vec![
                (tr!("Foto: Wikimedia Commons").into(), ph.file_url()),
                (ph.title.clone(), ph.page_url.clone()),
            ],
        })
    }
}

/// Bronvermelding onder een beeld.
pub fn credit(ui: &mut Ui, p: &Palette, r: &Ready) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (t, url) in &r.links {
            ui.hyperlink_to(egui::RichText::new(t).size(11.0).color(p.muted), url);
            ui.label(egui::RichText::new("·").size(11.0).color(p.faint));
        }
        ui.label(egui::RichText::new(&r.credit).size(11.0).color(p.muted));
    });
}

// --- Tekenen ------------------------------------------------------------------------------------

/// Draai `v` met de klok mee (in schermcoördinaten, y omlaag) over `deg` graden.
pub fn rot(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

/// Teken een beeld in een cirkel, gedraaid om `anchor` (beeldpixels), dat in het midden komt.
/// `k` = schermpunten per beeldpixel. Werkt als een rond knipmasker.
#[allow(clippy::too_many_arguments)]
pub fn draw_disc(
    painter: &egui::Painter,
    tex: &TextureHandle,
    size: Vec2,
    anchor: Vec2,
    rot_deg: f32,
    k: f32,
    centre: Pos2,
    radius: f32,
    tint: Color32,
) {
    let mut mesh = Mesh::with_texture(tex.id());
    let uv = |s: Pos2| {
        let img = anchor + rot(s - centre, -rot_deg) / k;
        pos2(img.x / size.x, img.y / size.y)
    };
    mesh.vertices.push(egui::epaint::Vertex {
        pos: centre,
        uv: uv(centre),
        color: tint,
    });
    let n = 128;
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let s = centre + vec2(a.cos(), a.sin()) * radius;
        mesh.vertices.push(egui::epaint::Vertex {
            pos: s,
            uv: uv(s),
            color: tint,
        });
        if i > 0 {
            mesh.indices.extend([0, i as u32, i as u32 + 1]);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Knip een lijnstuk af op een cirkel; `None` als het er helemaal buiten valt.
fn clip_segment(a: Pos2, b: Pos2, c: Pos2, r: f32) -> Option<(Pos2, Pos2)> {
    let d = b - a;
    let f = a - c;
    let (qa, qb, qc) = (d.dot(d), 2.0 * f.dot(d), f.dot(f) - r * r);
    if qa == 0.0 {
        return (qc <= 0.0).then_some((a, b));
    }
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let t0 = ((-qb - sq) / (2.0 * qa)).max(0.0);
    let t1 = ((-qb + sq) / (2.0 * qa)).min(1.0);
    (t0 < t1).then(|| (a + d * t0, a + d * t1))
}

/// Echte sterren in de poolzoeker: pool in het midden, Polaris op de ring (`ring` punten).
#[allow(clippy::too_many_arguments)]
pub fn polar_sky(
    painter: &egui::Painter,
    p: &Palette,
    r: &Ready,
    pole: (f64, f64),
    clock: f64,
    centre: Pos2,
    ring: f32,
    radius: f32,
) {
    let Some(meta) = &r.meta else { return };
    let ((px, py), rot_deg, sep) = sky::orientation(meta, pole, clock);
    let k = ring / sep as f32;
    let scale = r.size.x / meta.width as f32; // beeldpixels van de textuur per meta-pixel
    draw_disc(
        painter,
        r.texture(p),
        r.size,
        vec2(px as f32, py as f32) * scale,
        rot_deg as f32,
        k / scale,
        centre,
        radius,
        Color32::WHITE,
    );
}

/// Zoekkaart voor het blote oog: kijk naar het noorden, zenit boven.
pub fn pole_finder(
    ui: &mut Ui,
    p: &Palette,
    img: Option<&Ready>,
    pole: (f64, f64),
    clock: f64,
    side: f32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(12), p.night);
    let c = rect.center();
    let big_r = side / 2.0 - 8.0;
    let meta = img.and_then(|r| r.meta.clone()).unwrap_or_else(|| {
        SkyMeta::new("mellinger", sky::POLARIS.0, sky::POLARIS.1, 110.0, 900, 900)
    });
    let ((px, py), rot_deg, _) = sky::orientation(&meta, pole, clock);
    let pole_px = vec2(px as f32, py as f32);
    let k = big_r / (meta.width as f32 * 0.5);
    if let Some(r) = img {
        let scale = r.size.x / meta.width as f32;
        draw_disc(
            &painter,
            r.texture(p),
            r.size,
            pole_px * scale,
            rot_deg as f32,
            k / scale,
            c,
            big_r,
            Color32::from_white_alpha(217),
        );
    }
    let screen = |ra: f64, dec: f64| {
        let (x, y) = meta.project(ra, dec);
        c + rot((vec2(x as f32, y as f32) - pole_px) * k, rot_deg as f32)
    };
    let pos = |name: &str| {
        let (ra, dec, _) = sky::star(name).expect("ster in de lijst");
        screen(ra, dec)
    };
    let line = Stroke::new(1.6, p.series1.gamma_multiply(0.67));
    for (a, b) in sky::LINES {
        if let Some((a, b)) = clip_segment(pos(a), pos(b), c, big_r) {
            painter.line_segment([a, b], line);
        }
    }
    // wijzers: Merak → Dubhe → Polaris
    if let Some((a, b)) = clip_segment(pos(sky::POINTERS.1), pos(tr!("Polaris")), c, big_r) {
        painter.extend(Shape::dashed_line(
            &[a, b],
            Stroke::new(1.4, p.accent.gamma_multiply(0.8)),
            7.0,
            5.0,
        ));
    }
    for (name, ra, dec, mag) in sky::STARS {
        let q = screen(ra, dec);
        if q.distance(c) > big_r {
            continue;
        }
        let rad = (5.5 - mag as f32 * 1.2).max(1.5);
        let col = if name == tr!("Polaris") {
            p.accent
        } else {
            p.ink
        };
        painter.circle_filled(q, rad, col);
    }
    let inside = |q: Pos2| q.distance(c) < big_r - 4.0;
    for name in [tr!("Dubhe"), "Merak", "Capella", "Vega", "Deneb"] {
        let q = pos(name);
        if inside(q) {
            painter.text(
                q + vec2(6.0, 0.0),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(11.0),
                p.muted,
            );
        }
    }
    for (title, star) in sky::CONSTELLATIONS {
        let q = pos(star);
        if inside(q) {
            // naam buiten het sterrenbeeld, van de pool af
            let out = (q - c).normalized();
            painter.text(
                q + out * 38.0,
                Align2::CENTER_CENTER,
                nachtwacht_i18n::t(title),
                FontId::proportional(12.5),
                p.ink,
            );
        }
    }
    let q = pos(tr!("Polaris"));
    painter.text(
        q + vec2(8.0, 0.0),
        Align2::LEFT_CENTER,
        tr!("Polaris"),
        FontId::proportional(12.5),
        p.ink,
    );
    painter.circle_stroke(c, big_r, Stroke::new(1.5, p.border));
    for (at, text) in [
        (rect.center_top() + vec2(0.0, 10.0), tr!("zenit (boven)")),
        (
            rect.center_bottom() - vec2(0.0, 10.0),
            tr!("horizon (noorden)"),
        ),
    ] {
        // eigen achtergrondje, zodat sterren op de rand de tekst niet raken
        let g = painter.layout_no_wrap(text.into(), FontId::proportional(11.0), p.muted);
        let r = Align2::CENTER_CENTER.anchor_size(at, g.size());
        painter.rect_filled(r.expand(3.0), CornerRadius::same(4), p.night);
        painter.galley(r.min, g, p.muted);
    }
}

/// Wat het doelbeeld met de muis deed.
#[derive(Default)]
pub struct FrameEdit {
    /// nieuwe (xi, eta, rot)
    pub changed: Option<(f64, f64, f64)>,
    /// klaar met slepen/draaien: nu bewaren
    pub commit: bool,
}

/// Doelbeeld. Met `frame` (beeldveld in graden) komt het camerakader erop; slepen = verschuiven,
/// muiswiel = draaien (Shift = 5°), dubbelklik = terug naar het midden.
///
/// `framing` = (xi oost, eta noord, rot) in graden; rot tegen de klok in vanaf noord (zoals NINA).
pub fn image_panel(
    ui: &mut Ui,
    p: &Palette,
    r: &Ready,
    frame: Option<(f64, f64)>,
    framing: (f64, f64, f64),
    height: f32,
) -> FrameEdit {
    let mut out = FrameEdit::default();
    let sense = if frame.is_some() {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, CornerRadius::same(10), p.night);
    let s = (outer.width() / r.size.x).min(outer.height() / r.size.y);
    let dst = Rect::from_center_size(outer.center(), r.size * s);
    painter.image(
        r.texture(p).id(),
        dst,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    let (Some(frame), Some(meta)) = (frame, &r.meta) else {
        return out;
    };
    let k = (dst.width() as f64 / meta.width as f64 * meta.px_per_deg()) as f32; // punten per graad
    let (mut xi, mut eta, mut rot_deg) = framing;
    let lim = meta.fov / 2.0;
    let limh = lim * meta.height as f64 / meta.width as f64;

    // muis
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(if resp.dragged() {
            egui::CursorIcon::Grabbing
        } else {
            egui::CursorIcon::Grab
        });
    }
    if resp.double_clicked() {
        out.changed = Some((0.0, 0.0, 0.0));
        out.commit = true;
    } else if resp.dragged() {
        let d = resp.drag_delta();
        xi = (xi - d.x as f64 / k as f64).clamp(-lim, lim);
        eta = (eta - d.y as f64 / k as f64).clamp(-limh, limh);
        out.changed = Some((xi, eta, rot_deg));
    }
    if resp.drag_stopped() {
        out.commit = true;
    }
    if resp.hovered() {
        // egui kan een frame twee keer doorlopen; tel de wieltikken maar één keer
        let first_pass = ui.ctx().current_pass_index() == 0;
        let (notches, shift) = ui.input(|i| {
            let n: i32 = i
                .raw
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => {
                        Some(delta.y.signum() as i32)
                    }
                    _ => None,
                })
                .sum();
            (n, i.modifiers.shift)
        });
        // de pagina niet laten meescrollen
        ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
        if notches != 0 && first_pass {
            let step = if shift { 5.0 } else { 1.0 };
            rot_deg = ((rot_deg + notches as f64 * step + 180.0).rem_euclid(360.0)) - 180.0;
            out.changed = Some((xi, eta, rot_deg));
            out.commit = true;
        }
    }

    let c0 = dst.center();
    let ink = p.ink.gamma_multiply(0.5);
    for (dx, dy) in [(-6.0, 0.0), (6.0, 0.0), (0.0, -6.0), (0.0, 6.0)] {
        let v = vec2(dx, dy);
        painter.line_segment([c0 + v * 0.4, c0 + v], Stroke::new(1.0, ink));
    }
    let c = c0 + vec2(-(xi as f32) * k, -(eta as f32) * k);
    let (fw, fh) = (frame.0 as f32 * k, frame.1 as f32 * k);
    let r_ = -(rot_deg as f32);
    let corners: Vec<Pos2> = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .iter()
        .map(|(sx, sy)| c + rot(vec2(sx * fw / 2.0, sy * fh / 2.0), r_))
        .collect();
    let st = Stroke::new(1.6, p.accent);
    painter.add(Shape::closed_line(corners.clone(), st));
    // 'boven' van de sensor
    painter.line_segment(
        [
            c + rot(vec2(0.0, -fh / 2.0), r_),
            c + rot(vec2(0.0, -fh / 2.0 - 8.0), r_),
        ],
        st,
    );
    let dot = Stroke::new(1.0, p.accent.gamma_multiply(0.7));
    painter.line_segment(
        [c + rot(vec2(-8.0, 0.0), r_), c + rot(vec2(8.0, 0.0), r_)],
        dot,
    );
    painter.line_segment(
        [c + rot(vec2(0.0, -8.0), r_), c + rot(vec2(0.0, 8.0), r_)],
        dot,
    );
    let mut label = tr!(
        "Beeldveld {a}° × {a2}°",
        a = format!("{:.2}", frame.0),
        a2 = format!("{:.2}", frame.1)
    );
    if rot_deg.abs() >= 0.5 {
        label.push_str(&format!(" · {rot_deg:+.0}°"));
    }
    painter.text(
        corners[0] + vec2(6.0, 4.0),
        Align2::LEFT_TOP,
        label,
        FontId::proportional(11.5),
        p.ink,
    );
    // noord/oost
    let o = pos2(dst.right() - 18.0, dst.bottom() - 18.0);
    let st = Stroke::new(1.2, p.ink.gamma_multiply(0.7));
    painter.line_segment([o, o + vec2(0.0, -26.0)], st);
    painter.line_segment([o, o + vec2(-26.0, 0.0)], st);
    painter.text(
        o + vec2(0.0, -34.0),
        Align2::CENTER_CENTER,
        "N",
        FontId::proportional(11.0),
        p.ink,
    );
    painter.text(
        o + vec2(-34.0, 0.0),
        Align2::CENTER_CENTER,
        "O",
        FontId::proportional(11.0),
        p.ink,
    );
    out
}
