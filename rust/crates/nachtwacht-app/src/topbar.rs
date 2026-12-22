//! Bovenbalk zoals in een browser: terug/vooruit/vernieuwen, een adresbalk die laat zien waar
//! je bent en waarin je een tabblad of doel zoekt (Ctrl+K of Ctrl+L), statuschips (NINA, weer,
//! maan) en de vensterknoppen. Het venster heeft geen systeemtitelbalk meer; slepen in de balk
//! verplaatst het venster, dubbelklikken maximaliseert.

use crate::theme::Palette;
use crate::{page_name, Page, Shared, GROUPS};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense,
    Stroke, Ui, ViewportCommand,
};
use nachtwacht_i18n::{t, tr};

pub const HEIGHT: f32 = 48.0;
/// Breedte van de zijbalk; het merkvlak links in de balk lijnt daarop uit.
pub const SIDEBAR_W: f32 = 210.0;
/// Hoogte van de adresbalk en de knoppen ernaast.
const CTRL_H: f32 = 30.0;

#[derive(Default)]
pub struct TopBar {
    back: Vec<Page>,
    fwd: Vec<Page>,
    last: Option<Page>,
    query: String,
    /// Tijdstip (egui-tijd) van de laatste tabbladwissel, voor de overgang.
    pub changed_at: f64,
}

impl TopBar {
    /// Onthoud tabbladwissels voor terug/vooruit (ook wissels van elders in de app).
    pub fn track(&mut self, page: Page, now: f64) {
        match self.last {
            Some(l) if l != page => {
                self.back.push(l);
                if self.back.len() > 50 {
                    self.back.remove(0);
                }
                self.fwd.clear();
                self.changed_at = now;
            }
            None => self.changed_at = now,
            _ => {}
        }
        self.last = Some(page);
    }

    fn go_back(&mut self, page: &mut Page, now: f64) {
        if let Some(b) = self.back.pop() {
            self.fwd.push(*page);
            *page = b;
            self.last = Some(b);
            self.changed_at = now;
        }
    }

    fn go_fwd(&mut self, page: &mut Page, now: f64) {
        if let Some(f) = self.fwd.pop() {
            self.back.push(*page);
            *page = f;
            self.last = Some(f);
            self.changed_at = now;
        }
    }
}

/// Groep van een tabblad (voor het "adres").
fn group_of(page: Page) -> &'static str {
    GROUPS
        .iter()
        .find(|g| g.1.contains(&page))
        .map(|g| g.0)
        .unwrap_or("")
}

/// Gemiddelde score van de donkere uren, zoals op Vannacht.
fn night_score(sh: &Shared) -> Option<f64> {
    let n = &sh.night;
    let (a, b) = (n.dark_start?, n.dark_end?);
    let hs: Vec<_> = sh
        .weather
        .hours
        .iter()
        .filter(|h| h.time >= a && h.time <= b)
        .collect();
    (!hs.is_empty()).then(|| hs.iter().map(|h| h.score() as f64).sum::<f64>() / hs.len() as f64)
}

pub fn show(
    ui: &mut Ui,
    p: &Palette,
    logo: Option<&egui::TextureHandle>,
    bar: &mut TopBar,
    page: &mut Page,
    red: &mut bool,
    sh: &mut Shared,
) {
    let ctx = ui.ctx().clone();
    let now = ui.input(|i| i.time);
    let full = ui.max_rect();

    // de hele balk is sleepbaar; knoppen en de adresbalk erboven vangen hun eigen klikken
    let drag = ui.interact(
        full,
        egui::Id::unique("titelbalk-slepen"),
        Sense::click_and_drag(),
    );
    if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }

    // sneltoetsen zoals in een browser
    let search_id = egui::Id::unique("adresbalk");
    if ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::COMMAND, egui::Key::K)
            || i.consume_key(egui::Modifiers::COMMAND, egui::Key::L)
    }) {
        ctx.memory_mut(|m| m.request_focus(search_id));
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)) {
        bar.go_back(page, now);
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight)) {
        bar.go_fwd(page, now);
    }

    // merkvlak, even breed als de zijbalk, met een scheidingslijn in het verlengde ervan
    let brand = Rect::from_min_size(full.min, vec2(SIDEBAR_W, full.height()));
    if brand_area(ui, p, logo, brand).clicked() {
        *page = Page::Tonight;
    }
    ui.painter().line_segment(
        [
            pos2(brand.right() - 0.5, brand.top()),
            pos2(brand.right() - 0.5, brand.bottom()),
        ],
        Stroke::new(1.0, p.border),
    );

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.add_space(SIDEBAR_W + 12.0);
        if icon_button(ui, p, "‹", !bar.back.is_empty(), tr!("Terug (Alt+←)")) {
            bar.go_back(page, now);
        }
        if icon_button(ui, p, "›", !bar.fwd.is_empty(), tr!("Vooruit (Alt+→)")) {
            bar.go_fwd(page, now);
        }
        let nina_on = sh.settings.nina_enabled();
        let tip = if nina_on {
            tr!("Weer en NINA vernieuwen")
        } else {
            tr!("Weer vernieuwen")
        };
        if icon_button(ui, p, "⟳", true, tip) {
            sh.refresh_weather(&ctx);
            if nina_on {
                sh.refresh_nina(&ctx);
            }
        }
        ui.add_space(10.0);

        // rechts eerst de vensterknoppen en chips, zodat de adresbalk de rest kan vullen
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            window_buttons(ui, p);
            ui.add_space(10.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            if chip_button(ui, p, tr!("Rode modus (Ctrl+R)"), *red) {
                *red = !*red;
            }
            // maan
            let n = &sh.night;
            if chip(
                ui,
                p,
                &format!("{:.0}%", n.moon_illum),
                ChipIcon::Moon(n.moon_illum, n.moon_waxing),
                tr!("Maan vannacht"),
            ) {
                *page = Page::Tonight;
            }
            // weer
            let (col, txt) = match night_score(sh) {
                Some(s) => (crate::theme::status(p, s).0, format!("{s:.0}")),
                None => (p.faint, "–".into()),
            };
            if chip(
                ui,
                p,
                &txt,
                ChipIcon::Dot(col),
                tr!("Score voor vannacht (van 100)"),
            ) {
                *page = Page::Tonight;
            }
            // NINA (alleen met de NINA-koppeling aan)
            let (col, tip) = if !nina_on {
                (p.faint, "")
            } else if sh.nina.status.is_some() {
                (p.good, tr!("NINA verbonden"))
            } else if sh.nina.error.is_some() {
                (p.critical, tr!("NINA niet bereikbaar"))
            } else {
                (p.faint, tr!("NINA nog niet verbonden"))
            };
            if nina_on && chip(ui, p, "NINA", ChipIcon::Dot(col), tip) {
                *page = Page::Nina;
            }
            // sequentie (alleen als er een nacht loopt of net klaar is)
            if let Some((text, col, tip)) = sh.seq_chip(p) {
                let text = if text.chars().count() > 22 {
                    format!("{}…", text.chars().take(21).collect::<String>())
                } else {
                    text
                };
                if chip(ui, p, &text, ChipIcon::Dot(col), &tip) {
                    *page = Page::Sequence;
                }
            }
            ui.add_space(10.0);
            // adresbalk vult wat overblijft
            let w = ui.available_width().clamp(220.0, 620.0);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                address_bar(ui, p, bar, page, sh, search_id, w);
            });
        });
    });
    // dunne lijn onder de balk
    ui.painter().line_segment(
        [
            pos2(full.left(), full.bottom() - 0.5),
            pos2(full.right(), full.bottom() - 0.5),
        ],
        Stroke::new(1.0, p.border),
    );
}

/// Woordmerk van nightgazer.space links in de balk; klikken gaat naar Vannacht.
fn brand_area(
    ui: &mut Ui,
    p: &Palette,
    logo: Option<&egui::TextureHandle>,
    r: Rect,
) -> egui::Response {
    let resp = ui.interact(r, egui::Id::unique("merk"), Sense::click());
    let painter = ui.painter_at(r);
    let red = crate::theme::is_red(p);
    // alleen rood: het blauwe deel van het logo mag je nachtzicht niet storen
    let tint = if red {
        Color32::from_rgb(p.ink.r(), 0, 0)
    } else {
        Color32::WHITE
    };
    match logo {
        Some(tex) => {
            // het woordmerk (oog + NIGHTGAZER + .space), op hoogte geschaald en verticaal gecentreerd
            let size = tex.resolution_vec2();
            let h = 34.0;
            let w = (size.x / size.y * h).min(r.width() - 30.0);
            let h = w * size.y / size.x;
            let img =
                Rect::from_min_size(pos2(r.left() + 16.0, r.center().y - h / 2.0), vec2(w, h));
            painter.image(
                tex.id(),
                img,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                tint,
            );
        }
        None => {
            painter.text(
                pos2(r.left() + 16.0, r.center().y),
                Align2::LEFT_CENTER,
                "NIGHTGAZER",
                FontId::proportional(15.0),
                p.ink,
            );
        }
    }
    resp.on_hover_text(tr!("Naar Vannacht"))
}

/// Vierkante knop met afgeronde hoeken en één lijnicoon; zacht oplichten bij hover.
fn icon_button(ui: &mut Ui, p: &Palette, glyph: &str, enabled: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(
        vec2(CTRL_H, CTRL_H),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id, enabled && resp.hovered(), 0.12);
    let painter = ui.painter_at(r);
    if t > 0.0 {
        painter.rect_filled(r, CornerRadius::same(7), p.surface3.gamma_multiply(t));
    }
    let col = if enabled {
        p.muted.lerp_to_gamma(p.ink, t)
    } else {
        p.faint.gamma_multiply(0.6)
    };
    let c = r.center();
    let st = Stroke::new(1.6, col);
    match glyph {
        "‹" | "›" => {
            let s = if glyph == "‹" { 1.0 } else { -1.0 };
            painter.line_segment([c + vec2(2.5 * s, -5.0), c + vec2(-2.5 * s, 0.0)], st);
            painter.line_segment([c + vec2(-2.5 * s, 0.0), c + vec2(2.5 * s, 5.0)], st);
        }
        _ => {
            // vernieuwen: cirkelboog met open stuk rechtsboven en een gevulde pijlpunt
            use std::f32::consts::PI;
            let rad = 6.5;
            let (a0, a1) = (-0.30 * PI, 1.45 * PI);
            let pts: Vec<_> = (0..=32)
                .map(|i| {
                    let a = a0 + (a1 - a0) * i as f32 / 32.0;
                    c + vec2(a.cos(), a.sin()) * rad
                })
                .collect();
            painter.add(egui::Shape::line(pts, st));
            // pijlpunt aan het eind, langs de raaklijn (met de klok mee)
            let end = c + vec2(a1.cos(), a1.sin()) * rad;
            let tangent = vec2(-a1.sin(), a1.cos());
            let normal = vec2(a1.cos(), a1.sin());
            let tip = end + tangent * 3.5;
            painter.add(egui::Shape::convex_polygon(
                vec![tip, end + normal * 3.0, end - normal * 3.0],
                col,
                Stroke::NONE,
            ));
        }
    }
    let resp = resp.on_hover_text(tip);
    enabled && resp.clicked()
}

enum ChipIcon {
    Dot(Color32),
    Moon(f64, bool),
}

/// Pil met een stip of maantje en een korte tekst. Geeft `true` bij klikken.
fn chip(ui: &mut Ui, p: &Palette, text: &str, icon: ChipIcon, tip: &str) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::monospace(11.5), p.ink);
    let w = galley.size().x + 34.0;
    let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let painter = ui.painter_at(r);
    painter.rect(
        r,
        CornerRadius::same(13),
        p.surface2.lerp_to_gamma(p.surface3, t),
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    let ic = pos2(r.left() + 14.0, r.center().y);
    match icon {
        ChipIcon::Dot(c) => {
            painter.circle_filled(ic, 4.0, c);
        }
        ChipIcon::Moon(illum, waxing) => {
            crate::dome::moon_sphere(&painter, p, ic, 6.0, illum, waxing);
        }
    }
    painter.galley(
        pos2(r.left() + 24.0, r.center().y - galley.size().y / 2.0),
        galley,
        p.ink,
    );
    resp.on_hover_text(tip).clicked()
}

/// Knop voor de rode modus: een half gevuld cirkeltje.
fn chip_button(ui: &mut Ui, p: &Palette, tip: &str, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
    let t = ui
        .ctx()
        .animate_bool_with_time(resp.id, resp.hovered() || on, 0.12);
    let painter = ui.painter_at(r);
    painter.rect(
        r,
        CornerRadius::same(13),
        p.surface2.lerp_to_gamma(p.accent_soft, t),
        Stroke::new(1.0, if on { p.accent } else { p.border }),
        egui::StrokeKind::Inside,
    );
    let c = r.center();
    painter.circle_stroke(c, 6.0, Stroke::new(1.4, p.ink));
    let half: Vec<_> = (0..=16)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * i as f32 / 16.0;
            c + vec2(a.cos(), a.sin()) * 6.0
        })
        .collect();
    painter.add(egui::Shape::convex_polygon(
        half,
        if on { p.critical } else { p.ink },
        Stroke::NONE,
    ));
    resp.on_hover_text(tip).clicked()
}

/// Minimaliseren, maximaliseren en sluiten, rechts zoals op Windows.
fn window_buttons(ui: &mut Ui, p: &Palette) {
    let ctx = ui.ctx().clone();
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    for (kind, tip) in [
        (2, tr!("Sluiten")),
        (
            1,
            if max {
                tr!("Verkleinen")
            } else {
                tr!("Maximaliseren")
            },
        ),
        (0, tr!("Minimaliseren")),
    ] {
        let (r, resp) = ui.allocate_exact_size(vec2(40.0, 30.0), Sense::click());
        let t = ctx.animate_bool_with_time(resp.id, resp.hovered(), 0.10);
        let painter = ui.painter_at(r);
        let hover_fill = if kind == 2 { p.critical } else { p.surface3 };
        if t > 0.0 {
            painter.rect_filled(r, CornerRadius::same(6), hover_fill.gamma_multiply(t));
        }
        let c = r.center();
        let ink = Stroke::new(1.3, p.muted.lerp_to_gamma(p.ink, t));
        match kind {
            0 => {
                painter.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], ink);
            }
            1 => {
                painter.rect_stroke(
                    Rect::from_center_size(c, vec2(10.0, 10.0)),
                    CornerRadius::same(1),
                    ink,
                    egui::StrokeKind::Middle,
                );
                if max {
                    painter.line_segment([c + vec2(-3.0, -7.0), c + vec2(7.0, -7.0)], ink);
                    painter.line_segment([c + vec2(7.0, -7.0), c + vec2(7.0, 3.0)], ink);
                }
            }
            _ => {
                painter.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], ink);
                painter.line_segment([c + vec2(5.0, -5.0), c + vec2(-5.0, 5.0)], ink);
            }
        }
        let resp = resp.on_hover_text(tip);
        if resp.clicked() {
            ctx.send_viewport_cmd(match kind {
                0 => ViewportCommand::Minimized(true),
                1 => ViewportCommand::Maximized(!max),
                _ => ViewportCommand::Close,
            });
        }
    }
}

/// Resultaat in de lijst onder de adresbalk.
enum Hit {
    Page(Page),
    Target(String, String),
}

fn address_bar(
    ui: &mut Ui,
    p: &Palette,
    bar: &mut TopBar,
    page: &mut Page,
    sh: &mut Shared,
    id: egui::Id,
    width: f32,
) {
    let focused = ui.ctx().memory(|m| m.has_focus(id));
    let ft = ui
        .ctx()
        .animate_bool_with_time(id.with("focus"), focused, 0.15);
    // vaste maat: 30 px hoog, hoeken 8 px, alles verticaal op één middellijn
    let (rect, resp) = ui.allocate_exact_size(vec2(width, CTRL_H), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_with_time(id.with("hover"), resp.hovered(), 0.12);
    let painter = ui.painter_at(rect.expand(2.0));
    let fill = p
        .surface2
        .lerp_to_gamma(p.surface3, hover * 0.5)
        .lerp_to_gamma(p.surface, ft);
    painter.rect(
        rect,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0, p.border.lerp_to_gamma(p.accent, ft)),
        egui::StrokeKind::Inside,
    );
    if ft > 0.0 {
        // focusring
        painter.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(10),
            Stroke::new(2.0, p.accent.gamma_multiply(0.25 * ft)),
            egui::StrokeKind::Outside,
        );
    }
    let cy = rect.center().y;
    // vergrootglas, precies op de middellijn
    let ic = pos2(rect.left() + 17.0, cy - 1.0);
    let ink = p.muted.lerp_to_gamma(p.ink, ft);
    painter.circle_stroke(ic, 4.75, Stroke::new(1.5, ink));
    painter.line_segment(
        [ic + vec2(3.6, 3.6), ic + vec2(7.0, 7.0)],
        Stroke::new(1.7, ink),
    );
    // sneltoets als toetsje rechts
    let kbd = painter.layout_no_wrap("Ctrl K".into(), FontId::monospace(10.5), p.muted);
    let kr = Rect::from_min_size(
        pos2(rect.right() - 10.0 - kbd.size().x - 12.0, cy - 10.0),
        vec2(kbd.size().x + 12.0, 20.0),
    );
    if !focused {
        painter.rect(
            kr,
            CornerRadius::same(5),
            p.surface,
            Stroke::new(1.0, p.border),
            egui::StrokeKind::Inside,
        );
        painter.galley(pos2(kr.left() + 6.0, cy - kbd.size().y / 2.0), kbd, p.muted);
    }
    let font = FontId::proportional(13.0);
    let row_h = ui.fonts_mut(|f| f.row_height(&font));
    let text_rect = Rect::from_min_max(
        pos2(rect.left() + 32.0, cy - row_h / 2.0),
        pos2(kr.left() - 8.0, cy + row_h / 2.0),
    );
    let hint = if focused {
        tr!("Zoek een tabblad of doel (M42, Rozetnevel…)").to_string()
    } else {
        String::new()
    };
    let te = egui::TextEdit::singleline(&mut bar.query)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .hint_text(RichText::new(hint).color(p.faint))
        .desired_width(text_rect.width())
        .font(font.clone());
    ui.put(text_rect, te);
    if !focused && bar.query.is_empty() {
        // adres in twee tinten: groep gedempt, tabblad in tekstkleur
        let mut job = egui::text::LayoutJob::default();
        let fmt = |c: Color32| egui::TextFormat {
            font_id: font.clone(),
            color: c,
            ..Default::default()
        };
        if !group_of(*page).is_empty() {
            job.append(&capital(t(group_of(*page))), 0.0, fmt(p.muted));
            job.append("  ›  ", 0.0, fmt(p.faint));
        }
        job.append(t_page(*page), 0.0, fmt(p.ink));
        let g = ui.fonts_mut(|f| f.layout_job(job));
        painter.galley(pos2(text_rect.left(), cy - g.size().y / 2.0), g, p.ink);
    }
    if resp.clicked() {
        ui.ctx().memory_mut(|m| m.request_focus(id));
    }

    let q = bar.query.trim().to_string();
    if !focused || q.is_empty() {
        if !focused {
            bar.query.clear();
        }
        return;
    }
    // resultaten: tabbladen die passen, daarna doelen uit de catalogus
    let ql = q.to_lowercase();
    let mut hits: Vec<Hit> = crate::PAGES
        .iter()
        .filter(|(_, n)| t(n).to_lowercase().contains(&ql) || n.to_lowercase().contains(&ql))
        .filter(|(pg, _)| *pg != Page::Nina || sh.settings.nina_enabled())
        .map(|(pg, _)| Hit::Page(*pg))
        .take(4)
        .collect();
    if q.len() >= 2 {
        for f in nachtwacht_core::catalog::search(&q, 6) {
            hits.push(Hit::Target(f.target.name.clone(), f.target.label()));
        }
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut chosen: Option<usize> = enter.then_some(0).filter(|_| !hits.is_empty());

    egui::Area::new(id.with("lijst"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(rect.left(), rect.bottom() + 4.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::same(6))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(120),
                })
                .show(ui, |ui| {
                    ui.set_width(rect.width() - 12.0);
                    if hits.is_empty() {
                        ui.label(RichText::new(tr!("Niets gevonden")).color(p.muted));
                    }
                    for (i, h) in hits.iter().enumerate() {
                        let (kind, text) = match h {
                            Hit::Page(pg) => (tr!("TABBLAD"), t_page(*pg).to_string()),
                            Hit::Target(_, label) => (tr!("DOEL"), label.clone()),
                        };
                        let (r, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                        let hl = ui.ctx().animate_bool_with_time(
                            resp.id,
                            resp.hovered() || (i == 0),
                            0.08,
                        );
                        if hl > 0.0 {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::same(6),
                                p.surface3.gamma_multiply(hl),
                            );
                        }
                        ui.painter().text(
                            pos2(r.left() + 10.0, r.center().y),
                            Align2::LEFT_CENTER,
                            kind,
                            FontId::monospace(10.0),
                            p.faint,
                        );
                        ui.painter().text(
                            pos2(r.left() + 76.0, r.center().y),
                            Align2::LEFT_CENTER,
                            text,
                            FontId::proportional(13.0),
                            p.ink,
                        );
                        if resp.clicked() {
                            chosen = Some(i);
                        }
                    }
                });
        });
    if let Some(i) = chosen {
        match &hits[i] {
            Hit::Page(pg) => *page = *pg,
            Hit::Target(name, _) => {
                sh.tg.query = name.clone();
                sh.selected = Some(name.clone());
                *page = Page::Targets;
            }
        }
        bar.query.clear();
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
    }
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        bar.query.clear();
        ui.ctx().memory_mut(|m| m.surrender_focus(id));
    }
}

fn t_page(pg: Page) -> &'static str {
    t(page_name(pg))
}

fn capital(s: &str) -> String {
    let lower = s.to_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}
