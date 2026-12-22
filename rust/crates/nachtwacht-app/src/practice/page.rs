//! Het tabblad Oefenen (beginscherm en route) en de strook boven elk scherm tijdens het
//! oefenen.

use eframe::egui::{
    self, vec2, Align, Align2, CornerRadius, FontId, Layout, RichText, Sense, Stroke, Ui,
};
use nachtwacht_core::clock;
use nachtwacht_i18n::tr;

use super::route::Step;
use super::{captures_root, scope, Ask, Level, Moment, StartOpts};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use crate::widgets::*;
use crate::{Page, Shared};

pub const STRIP_H: f32 = 40.0;

/// Wat het beginscherm onthoudt.
#[derive(Default)]
pub struct StartUi {
    opts: Option<StartOpts>,
    pub error: Option<String>,
    /// Grootte van de oefenopnames (bytes), eens berekend.
    size: Option<u64>,
    confirm_clear: bool,
}

fn dir_size(d: &std::path::Path) -> u64 {
    std::fs::read_dir(d)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.practice.is_some() {
        route(ui, p, sh);
    } else {
        start(ui, p, sh);
    }
}

// ───────────────────────────── Beginscherm ─────────────────────────────

/// Een keuze als kaartje: titel en uitleg, met een rand als hij gekozen is.
fn choice(ui: &mut Ui, p: &Palette, on: bool, w: f32, title: &str, text: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(w, 86.0), Sense::click());
    let t = ui.ctx().animate_bool_with_time(r.id, on, 0.14);
    let h = ui
        .ctx()
        .animate_bool_with_time(r.id.with("hover"), r.hovered(), 0.14);
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        CornerRadius::same(RADIUS),
        p.surface2.lerp_to_gamma(p.accent_soft, t),
        Stroke::new(
            1.0 + 0.5 * t,
            p.border
                .lerp_to_gamma(p.muted, h * 0.5)
                .lerp_to_gamma(p.accent, t),
        ),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink2(vec2(12.0, 11.0));
    painter.text(
        inner.left_top(),
        Align2::LEFT_TOP,
        title,
        FontId::new(13.5, theme::semibold()),
        p.ink,
    );
    let g = painter.layout(
        text.to_string(),
        FontId::proportional(12.0),
        p.muted,
        inner.width(),
    );
    painter.galley(inner.left_top() + vec2(0.0, 21.0), g, p.muted);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, title));
    r.clicked()
}

fn start(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    page_header(
        ui,
        p,
        tr!("Oefenen"),
        tr!("Een hele nacht nadoen zonder telescoop: verbinden, richten, scherpstellen, opnemen en bewerken"),
    );
    let mut o = sh
        .practice_ui
        .opts
        .unwrap_or_else(|| StartOpts::from_settings(&sh.settings));
    let before = o;
    let mut go = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // kop met de telescoop onder de sterren
        let (band, _) = ui.allocate_exact_size(vec2(ui.available_width(), 132.0), Sense::hover());
        let painter = ui.painter_at(band);
        painter.rect_filled(band, CornerRadius::same(8), p.night);
        crate::fx::starfield(&painter, p, band, 23);
        illustration(
            &painter,
            p,
            band.right_center() - vec2(110.0, 0.0),
            Illustration::Telescope,
        );
        painter.text(
            band.left_center() + vec2(22.0, -13.0),
            Align2::LEFT_CENTER,
            tr!("Je eerste nacht, binnen op de bank"),
            FontId::new(20.0, theme::semibold()),
            p.ink,
        );
        painter.text(
            band.left_center() + vec2(22.0, 13.0),
            Align2::LEFT_CENTER,
            tr!("Alles werkt zoals buiten, alleen de telescoop is nagebootst."),
            FontId::proportional(13.0),
            p.muted,
        );
        ui.add_space(14.0);
        let gap = ui.spacing().item_spacing.x;
        let w = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
        section(ui, p, tr!("WANNEER BEGIN JE?"));
        ui.horizontal(|ui| {
            for (m, t, d) in [
                (
                    Moment::Dusk,
                    tr!("In de schemer"),
                    tr!("Rustig opbouwen; over een half uur is het donker."),
                ),
                (
                    Moment::Dark,
                    tr!("Het is donker"),
                    tr!("Meteen aan de slag met sterren."),
                ),
                (
                    Moment::Midnight,
                    tr!("Midden in de nacht"),
                    tr!("Andere doelen, en minder tijd tot de ochtend."),
                ),
            ] {
                if choice(ui, p, o.moment == m, w, t, d) {
                    o.moment = m;
                }
            }
        });
        ui.add_space(10.0);
        section(ui, p, tr!("HOE MOEILIJK?"));
        ui.horizontal(|ui| {
            for (l, t, d) in [
                (
                    Level::Easy,
                    tr!("Rustige nacht"),
                    tr!("Kleine fouten in de opstelling en geen pech. Goed om te beginnen."),
                ),
                (
                    Level::Real,
                    tr!("Gewone nacht"),
                    tr!("Poolas flink scheef, ver uit focus, en het koelt af."),
                ),
                (
                    Level::Trouble,
                    tr!("Nacht met pech"),
                    tr!("Ook wolken, een geleidester die wegvalt en een lege accu."),
                ),
            ] {
                if choice(ui, p, o.level == l, w, t, d) {
                    o.level = l;
                }
            }
        });
        ui.add_space(14.0);
        let blocked = sh.practice_blocked();
        ui.horizontal(|ui| {
            let r = btn(
                ui,
                p,
                BtnKind::Primary,
                blocked.is_none(),
                tr!("Begin met oefenen"),
            );
            go = r.clicked();
            if let Some(b) = &blocked {
                ui.label(RichText::new(b).size(12.5).color(p.warning));
            }
        });
        if let Some(e) = &sh.practice_ui.error {
            ui.add_space(6.0);
            notice(ui, p, NoticeKind::Error, e, None);
        }
    });
    if o != before {
        sh.practice_ui.opts = Some(o);
        o.store(&mut sh.settings);
        let _ = sh.settings.save();
    }
    if go {
        sh.practice_ui.error = None;
        sh.practice_ask = Some(Ask::Start(o));
    }
    ui.add_space(12.0);
    ui.columns(2, |c| {
        card(p).show(&mut c[0], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, tr!("WAT JE DOET"));
            for (i, s) in Step::ALL.into_iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:>2}", i + 1))
                            .monospace()
                            .size(11.5)
                            .color(p.faint),
                    );
                    ui.label(RichText::new(s.title()).size(13.0).color(p.ink));
                });
            }
        });
        card(p).show(&mut c[1], |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, tr!("GOED OM TE WETEN"));
            for t in [
                tr!("De camera ziet de echte hemel: sterren uit de catalogus en nevels uit de hemelfoto (DSS2). Zonder internet tekent de app de nevels zelf."),
                tr!("Je eigen instellingen, plannen en opnames blijven zoals ze zijn. Oefenen heeft een eigen map."),
                tr!("Er wordt niets gemaild en er gaat niets naar echte apparatuur."),
                tr!("De klok kan 10 of 60 keer zo snel, dus een nacht past in een half uur."),
            ] {
                help_text(ui, p, t);
                ui.add_space(5.0);
            }
            stored(ui, p, sh);
        });
    });
}

/// Hoeveel ruimte de oefenopnames innemen, met een knop om ze te wissen.
fn stored(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let root = captures_root();
    let u = &mut sh.practice_ui;
    let size = *u.size.get_or_insert_with(|| dir_size(&root));
    if size < 1_000_000 {
        return;
    }
    let mb = size as f64 / 1e6;
    let text = if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{mb:.0} MB")
    };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr!("Oefenopnames: {a}", a = text))
                .size(12.5)
                .color(p.ink),
        );
        if u.confirm_clear {
            if compact(ui, RichText::new(tr!("Ja, wissen")).color(p.critical)).clicked() {
                // alleen de map met oefenopnames, die de oefenmodus zelf heeft gemaakt
                u.error = std::fs::remove_dir_all(&root)
                    .err()
                    .map(|e| tr!("Wissen lukte niet: {a}", a = e));
                u.size = None;
                u.confirm_clear = false;
            }
            if compact(ui, tr!("Annuleren")).clicked() {
                u.confirm_clear = false;
            }
        } else if compact(ui, tr!("Wissen…")).clicked() {
            u.confirm_clear = true;
        }
    });
}

impl Shared {
    /// Waarom oefenen nu niet kan beginnen.
    pub fn practice_blocked(&self) -> Option<String> {
        if let Some(b) = self.busy_work() {
            return Some(b);
        }
        let on = nachtwacht_devices::DeviceKind::ALL
            .iter()
            .any(|k| self.devices.connected(*k))
            || self.devices.guide.connected();
        on.then(|| tr!("Verbreek eerst de verbinding met je apparatuur.").to_string())
    }
}

// ───────────────────────────── Route ─────────────────────────────

fn route(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(pr) = &sh.practice else { return };
    let (cur, done, target) = (pr.current(), pr.done, pr.target.clone());
    let n = done.iter().filter(|d| **d).count();
    let real = pr.real_stars;
    page_header(
        ui,
        p,
        tr!("Oefenen"),
        &tr!(
            "{a} van de {b} stappen klaar · doel van deze nacht: {c}",
            a = n,
            b = done.len(),
            c = target.label()
        ),
    );
    let mut show_me = None;
    let mut go = None;
    let full = ui.available_width();
    let right_w = 380f32.min(full * 0.42);
    let left_w = full - right_w - 14.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.set_width(left_w);
            ui.set_max_width(left_w);
            if cur.is_none() {
                finished(ui, p, sh);
                ui.add_space(10.0);
            }
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("DE NACHT IN STAPPEN"));
                for (i, s) in Step::ALL.into_iter().enumerate() {
                    let open = cur == Some(s);
                    step_row(ui, p, sh, i, s, done[i], open, &mut go, &mut show_me);
                }
            });
            ui.add_space(10.0);
            journal(ui, p, sh);
        });
        ui.add_space(14.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.set_width(right_w);
            ui.set_max_width(right_w);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("VIRTUELE TELESCOOP"));
                if let Some(pr) = &mut sh.practice {
                    scope::draw(ui, p, &mut pr.view_az, 240.0);
                }
                ui.add_space(8.0);
                scope::controls(ui, p, sh);
            });
            if !real {
                ui.add_space(10.0);
                notice(
                    ui,
                    p,
                    NoticeKind::Info,
                    tr!("De sterrencatalogus is nog niet gedownload, dus de sterren zijn verzonnen. Ophalen kan bij Apparatuur, in de kaart Plate solving."),
                    None,
                );
            }
        });
    });
    if let Some(s) = go {
        sh.practice_goto(s);
    }
    if let Some(s) = show_me {
        sh.practice_show(ui.ctx(), s);
    }
}

#[allow(clippy::too_many_arguments)]
fn step_row(
    ui: &mut Ui,
    p: &Palette,
    sh: &Shared,
    i: usize,
    s: Step,
    done: bool,
    open: bool,
    go: &mut Option<Step>,
    show_me: &mut Option<Step>,
) {
    let fill = if open {
        p.surface2
    } else {
        egui::Color32::TRANSPARENT
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(RADIUS)
        .inner_margin(egui::Margin::symmetric(10, if open { 10 } else { 5 }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                let c = r.center();
                if done {
                    ui.painter()
                        .circle_filled(c, 11.0, p.good.gamma_multiply(0.18));
                    icons::paint(
                        ui.painter(),
                        egui::Rect::from_center_size(c, vec2(13.0, 13.0)),
                        Icon::Check,
                        p.good_text,
                    );
                } else {
                    let col = if open { p.accent } else { p.border };
                    if open {
                        ui.painter().circle_filled(c, 11.0, p.accent_soft);
                    }
                    ui.painter().circle_stroke(c, 11.0, Stroke::new(1.0, col));
                    ui.painter().text(
                        c,
                        Align2::CENTER_CENTER,
                        format!("{}", i + 1),
                        FontId::monospace(11.0),
                        if open { p.ink } else { p.faint },
                    );
                }
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.add_space(3.0);
                    let ink = if done || open { p.ink } else { p.muted };
                    let mut t = RichText::new(s.title()).size(13.5).color(ink);
                    if open {
                        t = t.family(theme::semibold());
                    }
                    ui.label(t);
                    if !open {
                        return;
                    }
                    ui.add_space(2.0);
                    help_text(ui, p, s.why());
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(s.how()).size(13.0).color(p.ink)).wrap());
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, p, s.page_label()).clicked() {
                            *go = Some(s);
                        }
                        let can = sh.practice_can_show(s);
                        let r = btn(ui, p, BtnKind::Normal, can.is_ok(), tr!("Doe het voor"));
                        let r = match can {
                            Ok(()) => r.on_hover_text(tr!(
                                "De app doet deze stap; kijk mee hoe het gaat."
                            )),
                            Err(e) => r.on_disabled_hover_text(e),
                        };
                        if r.clicked() {
                            *show_me = Some(s);
                        }
                        if sh.practice_working() {
                            ui.add(egui::Spinner::new().size(14.0));
                            ui.label(RichText::new(tr!("Bezig…")).size(12.5).color(p.muted));
                        }
                    });
                });
            });
        });
}

fn finished(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(tr!("Je hebt de hele nacht doorlopen"))
                .size(17.0)
                .family(theme::semibold())
                .color(p.ink),
        );
        help_text(
            ui,
            p,
            tr!("Buiten gaat het precies zo, in dezelfde volgorde. Oefen nog eens met een moeilijker nacht, of stop en verbind je eigen telescoop."),
        );
        ui.add_space(6.0);
        if primary(ui, p, tr!("Stoppen met oefenen")).clicked() {
            sh.practice_ask = Some(Ask::Stop);
        }
    });
}

fn journal(ui: &mut Ui, p: &Palette, sh: &Shared) {
    let Some(pr) = &sh.practice else { return };
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("WAT ER GEBEURDE"));
        for (t, text) in pr.journal.iter().rev().take(12) {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(local(*t))
                        .monospace()
                        .size(11.5)
                        .color(p.faint),
                );
                ui.label(RichText::new(text).size(12.5).color(p.muted));
            });
        }
    });
}

// ───────────────────────────── Strook ─────────────────────────────

/// De strook onder de bovenbalk: je oefent, hoe laat het is, het tempo en de volgende stap.
pub fn strip(ui: &mut Ui, p: &Palette, sh: &mut Shared, page: Page) {
    let Some(pr) = &sh.practice else { return };
    let (cur, leaving, scope_open) = (pr.current(), pr.leaving.is_some(), pr.scope_open);
    let dark = pr.night.dark_start;
    let full = ui.max_rect();
    ui.painter().line_segment(
        [full.left_bottom(), full.right_bottom()],
        Stroke::new(1.0, p.accent.gamma_multiply(0.45)),
    );
    let hint = sh.practice_hint();
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(14.0);
        let t = RichText::new(crate::widgets::sentence_case(tr!("OEFENMODUS")))
            .size(13.0)
            .family(crate::theme::semibold())
            .color(p.accent);
        ui.label(t).on_hover_text(tr!(
            "De telescoop is nagebootst. Je eigen instellingen en opnames blijven zoals ze zijn."
        ));
        ui.add_space(8.0);
        let now = clock::local();
        ui.label(
            RichText::new(format!(
                "{} {}",
                weekday(clock::now()),
                now.format("%H:%M:%S")
            ))
            .monospace()
            .size(13.0)
            .color(p.ink),
        )
        .on_hover_text(tr!(
            "De tijd in de oefennacht: {a}",
            a = now.format("%Y-%m-%d")
        ));
        ui.add_space(4.0);
        let mut rate = clock::rate().round() as u32;
        if segmented(ui, p, &mut rate, &[(1, "1×"), (10, "10×"), (60, "60×")]) {
            clock::set_rate(rate as f64);
        }
        if let Some(d) = dark.filter(|d| *d > clock::now()) {
            if compact(ui, tr!("Naar het donker"))
                .on_hover_text(tr!(
                    "Zet de klok op het begin van de nacht, {a}",
                    a = local(d)
                ))
                .clicked()
            {
                clock::jump_to(d);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(14.0);
            if leaving {
                ui.label(
                    RichText::new(tr!("Oefening wordt afgesloten…"))
                        .size(12.5)
                        .color(p.muted),
                );
                crate::fx::orbit_spinner(ui, p, 16.0);
                return;
            }
            if compact(ui, tr!("Stoppen")).clicked() {
                sh.practice_ask = Some(Ask::Stop);
            }
            if page != Page::Practice {
                let mut t = RichText::new(tr!("Telescoop"));
                if scope_open {
                    t = t.color(p.accent);
                }
                let r = compact(ui, t);
                if r.on_hover_text(tr!(
                    "De virtuele telescoop: knoppen, dop, flatpaneel, weer en pech"
                ))
                .clicked()
                {
                    if let Some(pr) = &mut sh.practice {
                        pr.scope_open = !scope_open;
                    }
                }
            }
            if let Some(h) = hint {
                ui.add(egui::Label::new(RichText::new(h).size(12.5).color(p.warning)).truncate());
                return;
            }
            let (text, to) = match cur {
                Some(s) => (
                    tr!("Stap {a}: {b}", a = s as usize + 1, b = s.title()),
                    Some(s),
                ),
                None => (tr!("Alle stappen klaar").to_string(), None),
            };
            if page != Page::Practice {
                if let Some(s) = to {
                    if compact(ui, tr!("Ga erheen")).clicked() {
                        sh.practice_goto(s);
                    }
                }
                let how = cur.map(|s| s.how()).unwrap_or_default();
                let r = ui.add(
                    egui::Label::new(RichText::new(text).size(12.5).color(p.ink))
                        .truncate()
                        .sense(Sense::click()),
                );
                if r.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(how)
                    .clicked()
                {
                    sh.goto = Some(Page::Practice);
                }
            }
        });
    });
}
