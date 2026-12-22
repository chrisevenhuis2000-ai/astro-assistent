//! Huisstijl van Nightgazer (kleuren en lettertypes van nightgazer.space) en de rode
//! nachtmodus. Inter voor tekst, JetBrains Mono voor labels en getallen; beide onder de
//! SIL Open Font License (assets/fonts).

use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};
use nachtwacht_i18n::tr;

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
    /// Derde categoriekleur (aqua); de tweede is de horizon (oranje).
    pub series3: Color32,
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
    page: hex(0x0e1022),
    sidebar: hex(0x0b0d1c),
    surface: hex(0x15182f),
    surface2: hex(0x1a1d38),
    surface3: hex(0x1f2340),
    border: hex(0x272c50),
    ink: hex(0xeef2fb),
    muted: hex(0x9aa6c8),
    faint: hex(0x6b7396),
    accent: hex(0x378add),
    accent2: hex(0x185fa5),
    accent_soft: hex(0x172447),
    grid: hex(0x1e2240),
    good: hex(0x2fae7b),
    good_text: hex(0x4fd39b),
    warning: hex(0xe5a93c),
    critical: hex(0xe0685a),
    series1: hex(0x378add),
    series3: hex(0x00a888),
    horizon: hex(0xe76624),
    moon: hex(0xc9d2ea),
    night: hex(0x0a0c1a),
    twilight: hex(0x1c2142),
    flip: hex(0x2aae9f),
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
    series3: hex(0xff9a7a),
    horizon: hex(0xff7a5a),
    moon: hex(0xa03030),
    night: hex(0x000000),
    twilight: hex(0x0c0000),
    flip: hex(0xff6040),
    reticle: hex(0xff2020),
};

/// Rode modus met een helderheid van 0.2 (heel gedimd) tot 1.0.
pub fn red(brightness: f32) -> Palette {
    let f = brightness.clamp(0.2, 1.0);
    let d = |c: Color32| {
        Color32::from_rgb(
            (c.r() as f32 * f).round() as u8,
            (c.g() as f32 * f).round() as u8,
            (c.b() as f32 * f).round() as u8,
        )
    };
    let mut p = RED;
    for c in [
        &mut p.ink,
        &mut p.muted,
        &mut p.faint,
        &mut p.accent,
        &mut p.accent2,
        &mut p.good,
        &mut p.good_text,
        &mut p.warning,
        &mut p.critical,
        &mut p.series1,
        &mut p.series3,
        &mut p.horizon,
        &mut p.moon,
        &mut p.flip,
        &mut p.reticle,
    ] {
        *c = d(*c);
    }
    p
}

/// Staat de rode nachtmodus aan (bij elke helderheid)?
pub fn is_red(p: &Palette) -> bool {
    p.page == RED.page && p.sidebar == RED.sidebar && p.surface == RED.surface
}

/// (kleur, woord) voor een score 0..100.
pub fn status(p: &Palette, score: f64) -> (Color32, &'static str) {
    if score >= 70.0 {
        (p.good_text, tr!("Helder"))
    } else if score >= 40.0 {
        (p.warning, tr!("Matig"))
    } else {
        (p.critical, tr!("Bewolkt"))
    }
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = Visuals::dark();
    v.panel_fill = p.page;
    v.window_fill = p.surface;
    // invoervelden liggen verdiept in de kaart
    v.extreme_bg_color = if is_red(p) { p.surface2 } else { p.page };
    v.faint_bg_color = p.surface2;
    v.override_text_color = Some(p.ink);
    v.hyperlink_color = p.accent;
    // ook de vulling van schuifregelaars en de gekozen rij in een tabel
    v.selection.bg_fill = p.accent_soft.lerp_to_gamma(p.accent, 0.22);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.window_stroke = Stroke::new(1.0, p.border);
    // één afronding voor knoppen, invoervelden en keuzelijsten
    let r = CornerRadius::same(crate::widgets::RADIUS);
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
        w.expansion = 0.0;
    }
    // `bg_fill` tekent de baan van een schuifregelaar en het rondje van een keuzerondje: die
    // moeten ook op een kaart te zien zijn (knoppen gebruiken `weak_bg_fill`)
    let groove = p.border.lerp_to_gamma(p.faint, 0.35);
    v.widgets.inactive.bg_fill = groove;
    v.widgets.hovered.bg_fill = groove.lerp_to_gamma(p.accent, 0.35);
    v.widgets.active.bg_fill = groove.lerp_to_gamma(p.accent, 0.55);
    // een knop zakt iets donkerder weg als je hem indrukt
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    v.slider_trailing_fill = true;
    v.handle_shape = egui::style::HandleShape::Rect { aspect_ratio: 0.36 };
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.ink);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_corner_radius = CornerRadius::same(crate::widgets::CARD_RADIUS);
    // uitgeschakeld blijft leesbaar: minder doorzichtig dan de standaard (0,5)
    v.disabled_alpha = 0.62;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    // vensters en lijsten liggen boven de pagina; kaarten niet
    let lift = |blur: u8, y: i8| egui::Shadow {
        offset: [0, y],
        blur,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    v.window_shadow = lift(40, 14);
    v.popup_shadow = lift(18, 6);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(10.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        // elke knop (ook een gewone `ui.button`) is minstens 28 px hoog
        s.spacing.interact_size.y = crate::widgets::BTN_H;
        s.spacing.slider_rail_height = 4.0;
        // schuifbalken krijgen hun eigen strook: ze liggen nooit over de inhoud
        s.spacing.scroll.floating_allocated_width = 8.0;
        s.spacing.scroll.bar_width = 8.0;
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Heading, FontId::new(20.0, semibold())),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.0, medium())),
            (
                TextStyle::Small,
                FontId::new(11.5, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(12.5, FontFamily::Monospace),
            ),
        ]
        .into();
    });
}

pub fn semibold() -> egui::FontFamily {
    egui::FontFamily::Name("semibold".into())
}

pub fn medium() -> egui::FontFamily {
    egui::FontFamily::Name("medium".into())
}

/// Lettertypes inbouwen (één keer bij het starten).
pub fn install_fonts(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    use std::sync::Arc;
    let mut f = FontDefinitions::default();
    let add = |f: &mut FontDefinitions, name: &str, bytes: &'static [u8]| {
        f.font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    };
    add(
        &mut f,
        "inter",
        include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    );
    add(
        &mut f,
        "inter-medium",
        include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    );
    add(
        &mut f,
        "inter-semibold",
        include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    );
    add(
        &mut f,
        "jbmono",
        include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    );
    // standaardlettertypes van egui blijven als terugval (symbolen, emoji)
    let fallback = f.families[&FontFamily::Proportional].clone();
    let mut prop = vec!["inter".to_string()];
    prop.extend(fallback.iter().cloned());
    f.families.insert(FontFamily::Proportional, prop);
    for (fam, main) in [("medium", "inter-medium"), ("semibold", "inter-semibold")] {
        let mut v = vec![main.to_string(), "inter".to_string()];
        v.extend(fallback.iter().cloned());
        f.families.insert(FontFamily::Name(fam.into()), v);
    }
    let mono_fb = f.families[&FontFamily::Monospace].clone();
    let mut mono = vec!["jbmono".to_string()];
    mono.extend(mono_fb);
    f.families.insert(FontFamily::Monospace, mono);
    ctx.set_fonts(f);
}
