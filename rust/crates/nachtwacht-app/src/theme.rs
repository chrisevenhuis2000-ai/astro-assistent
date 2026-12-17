//! Kleuren voor de gewone donkere stijl en de rode nachtmodus (zelfde tokens als de Python-app).

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub page: Color32,
    pub sidebar: Color32,
    pub surface: Color32,
    pub surface2: Color32,
    pub surface3: Color32,
    pub border: Color32,
    pub ink: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent2: Color32,
    pub accent_soft: Color32,
    pub grid: Color32,
    pub good: Color32,
    pub good_text: Color32,
    pub warning: Color32,
    pub critical: Color32,
    pub series1: Color32,
    pub horizon: Color32,
    pub moon: Color32,
    pub night: Color32,
    pub twilight: Color32,
    pub flip: Color32,
    /// Verlichte dradenkruis van de poolzoeker (geen statuskleur)
    pub reticle: Color32,
}

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const DARK: Palette = Palette {
    page: hex(0x080b16),
    sidebar: hex(0x0b1020),
    surface: hex(0x10172b),
    surface2: hex(0x161f38),
    surface3: hex(0x1e2846),
    border: hex(0x212b4a),
    ink: hex(0xe8ecf4),
    muted: hex(0x8b93a7),
    faint: hex(0x5b6377),
    accent: hex(0xffc46b),
    accent2: hex(0xf29a3a),
    accent_soft: hex(0x2e2817),
    grid: hex(0x20283a),
    good: hex(0x0aac23),
    good_text: hex(0x53c556),
    warning: hex(0xfbb315),
    critical: hex(0xdc3c3d),
    series1: hex(0x338ced),
    horizon: hex(0xe76624),
    moon: hex(0xc9cfdb),
    night: hex(0x070a10),
    twilight: hex(0x1a2236),
    flip: hex(0xfbb315),
    reticle: hex(0xeb6263),
};

pub const RED: Palette = Palette {
    page: hex(0x000000),
    sidebar: hex(0x040000),
    surface: hex(0x0a0000),
    surface2: hex(0x120202),
    surface3: hex(0x1a0404),
    border: hex(0x2a0808),
    ink: hex(0xff4a4a),
    muted: hex(0xb02a2a),
    faint: hex(0x6e1a1a),
    accent: hex(0xff3b3b),
    accent2: hex(0xd62a2a),
    accent_soft: hex(0x2a0606),
    grid: hex(0x1e0505),
    good: hex(0xc01f1f),
    good_text: hex(0xff5c5c),
    warning: hex(0xe03a2a),
    critical: hex(0xff2020),
    series1: hex(0xff4040),
    horizon: hex(0xff7a5a),
    moon: hex(0xa03030),
    night: hex(0x000000),
    twilight: hex(0x0c0000),
    flip: hex(0xff6040),
    reticle: hex(0xff2020),
};

/// Staat de rode nachtmodus aan?
pub fn is_red(p: &Palette) -> bool {
    p.page == RED.page && p.ink == RED.ink
}

/// (kleur, woord) voor een score 0..100.
pub fn status(p: &Palette, score: f64) -> (Color32, &'static str) {
    if score >= 70.0 {
        (p.good_text, "Helder")
    } else if score >= 40.0 {
        (p.warning, "Matig")
    } else {
        (p.critical, "Bewolkt")
    }
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = Visuals::dark();
    v.panel_fill = p.page;
    v.window_fill = p.surface;
    v.extreme_bg_color = p.surface2;
    v.faint_bg_color = p.surface2;
    v.override_text_color = Some(p.ink);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_stroke = Stroke::new(1.0, p.border);
    let r = CornerRadius::same(8);
    for (w, fill) in [
        (&mut v.widgets.noninteractive, p.surface),
        (&mut v.widgets.inactive, p.surface2),
        (&mut v.widgets.hovered, p.surface3),
        (&mut v.widgets.active, p.border),
        (&mut v.widgets.open, p.surface3),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.corner_radius = r;
        w.bg_stroke = Stroke::new(1.0, p.border);
        w.fg_stroke = Stroke::new(1.0, p.ink);
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(14.0, 7.0);
        s.spacing.interact_size.y = 30.0;
    });
}
