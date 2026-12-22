//! Opbouw van het scherm *Bewerken*: werkbalk, procesverkenner en iconen (links), het beeld
//! met tabbladen voor previews (midden), procespaneel, historie en scripts (rechts) en de
//! procesconsole onderaan.

use super::console::{self, Level};
use super::params::{self, hint, mask_ui, params_ui};
use super::project::Icon;
use super::scripts;
use super::{
    render, render_like, render_mask, Compare, DragItem, EditState, Overlay, Stf, ViewSel,
};
use crate::theme::{is_red, Palette};
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Key, Modifiers, Rect, RichText, Stroke, Ui,
};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::workflow::{Kind, Step, StepInfo, Task, Workflow};
use serde_json::{json, Value};

const LEFT_W: f32 = 208.0;
const RIGHT_W: f32 = 330.0;
const GAP: f32 = 14.0;

/// Groepen in de procesverkenner.
fn groups() -> [(&'static str, &'static [Kind]); 7] {
    [
        (
            tr!("KANALEN"),
            &[
                Kind::Combineren,
                Kind::Dualband,
                Kind::Lrgb,
                Kind::PixelMath,
            ],
        ),
        (
            tr!("LINEAIR"),
            &[
                Kind::Banding,
                Kind::Achtergrond,
                Kind::GradientPunten,
                Kind::Kleurbalans,
                Kind::Kleurkalibratie,
            ],
        ),
        (
            tr!("DETAIL"),
            &[
                Kind::Deconvolutie,
                Kind::Ruis,
                Kind::RuisNlm,
                Kind::Verscherpen,
                Kind::AiModel,
            ],
        ),
        (tr!("STERREN"), &[Kind::SterrenWeg, Kind::SterrenTerug]),
        (tr!("STRETCH"), &[Kind::Stretch, Kind::Histogram]),
        (
            tr!("NA DE STRETCH"),
            &[
                Kind::LokaalContrast,
                Kind::Verzadiging,
                Kind::Curven,
                Kind::SterrenKleiner,
            ],
        ),
        (
            tr!("AFWERKEN"),
            &[Kind::Retoucheren, Kind::Orientatie, Kind::Bijsnijden],
        ),
    ]
}

/// Sneltoetsen van *Bewerken* (alleen als er geen tekstveld actief is).
fn shortcuts(ctx: &egui::Context, sh: &mut Shared) {
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    let cs = Modifiers::COMMAND | Modifiers::SHIFT;
    let key = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
    // eerst de combinaties met Shift, anders pakt Ctrl+Z ze
    if key(cs, Key::Z) {
        let s = &mut sh.edit;
        s.compare = if s.compare == Compare::Before {
            Compare::After
        } else {
            Compare::Before
        };
    }
    if key(cs, Key::J) {
        sh.edit_project_save(None);
    }
    if key(cs, Key::I) {
        if let Some(m) = &mut sh.edit.mask {
            m.omkeren = !m.omkeren;
            sh.edit.invalidate();
        }
    }
    if key(cs, Key::M) && sh.edit.mask.is_some() {
        sh.edit.mask_on = !sh.edit.mask_on;
        sh.edit.invalidate();
    }
    if key(Modifiers::COMMAND, Key::Z) {
        sh.edit.undo();
    }
    if key(Modifiers::COMMAND, Key::Y) {
        sh.edit.redo();
    }
    if key(Modifiers::COMMAND, Key::J) {
        sh.edit_project_open(ctx, None);
    }
    if key(Modifiers::COMMAND, Key::O) {
        if let Some(f) = crate::files::pick_file(&sh.edit.path, tr!("Beelden"), crate::files::FITS)
        {
            sh.edit.path = f;
            crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
            sh.edit_open(ctx);
        }
    }
    if key(Modifiers::NONE, Key::F5) {
        sh.edit_apply(ctx);
    }
    if key(Modifiers::NONE, Key::F12) {
        let s = &mut sh.edit;
        s.stf = if s.stf == Stf::Off {
            Stf::Auto
        } else {
            Stf::Off
        };
        s.dirty = true;
    }
    if key(Modifiers::ALT, Key::N) {
        sh.edit.drawing = !sh.edit.drawing;
        sh.edit.view = ViewSel::Main;
    }
    if key(Modifiers::ALT, Key::K) {
        sh.edit.mask_show = !sh.edit.mask_show;
        sh.edit.invalidate();
    }
    if key(Modifiers::NONE, Key::Escape) {
        if sh.edit.drawing {
            sh.edit.drawing = false;
        } else if sh.edit.working() {
            sh.edit_abort();
        }
    }
    let one = sh.edit.one_to_one();
    sh.edit.zoom.keys(ctx, one);
}

/// Texturen bijwerken voor de actieve weergave. Zoomen en schuiven gebruiken de bestaande
/// texturen; "voor" wordt alleen opnieuw gemaakt (en naar de GPU gestuurd) als het beeld
/// ervan echt veranderde (andere stap in de historie, andere weergave of schermstretch).
fn textures(ctx: &egui::Context, p: &Palette, s: &mut EditState) {
    let red = is_red(p);
    let key = (red, s.stf, s.view, s.mask_show, s.overlay);
    if !s.dirty && s.drawn_key == key {
        return;
    }
    s.drawn_key = key;
    s.dirty = false;
    let opts = egui::TextureOptions::LINEAR;
    let before_key = (red, s.stf, s.view, s.cursor, s.hist_version);
    let keep_before = s.tex_before.is_some() && s.before_key == Some(before_key);
    // `after == None` met een "voor": na is gelijk aan voor (zelfde textuur)
    let (before, after, has_base) = match s.view {
        ViewSel::Main => {
            let Some((cur, lin)) = s.current() else {
                return;
            };
            let before = (!keep_before).then(|| render(cur, lin, s.stf, red));
            let keep = same_stf(s.draft.kind());
            let after = match &s.trial {
                Some((id, img, st, _)) if *id == s.trial_id => {
                    Some(overlay_image(s, cur, lin, red).unwrap_or_else(|| {
                        render_like(img, if keep { cur } else { img }, st.linear, s.stf, red)
                    }))
                }
                _ => overlay_image(s, cur, lin, red),
            };
            (before, after, true)
        }
        ViewSel::Preview(id) => {
            let (cursor, version, trial_id) = (s.cursor, s.hist_version, s.trial_id);
            match s.preview(id) {
                Some(pv) if pv.version == version => {
                    // gerekend wordt het venster met marge, te zien is de regio
                    let base = pv
                        .states
                        .get(cursor)
                        .map(|(img, st)| (pv.win.view(img), st));
                    let before = base
                        .as_ref()
                        .filter(|_| !keep_before)
                        .map(|(img, st)| render(img, st.linear, s.stf, red));
                    let ov = base
                        .as_ref()
                        .and_then(|(img, st)| overlay_image(s, img, st.linear, red));
                    let keep = same_stf(s.draft.kind());
                    let after = match &pv.trial {
                        Some((tid, img, st)) if *tid == trial_id => ov.or_else(|| {
                            let img = pv.win.view(img);
                            let like = match &base {
                                Some((b, _)) if keep => b,
                                _ => &img,
                            };
                            Some(render_like(&img, like, st.linear, s.stf, red))
                        }),
                        _ => ov,
                    };
                    (before, after, base.is_some())
                }
                _ => (None, None, false),
            }
        }
    };
    if !has_base {
        s.tex_before = None;
        s.before_key = None;
    } else if let Some(b) = before {
        s.tex_before = Some(ctx.load_texture("bewerken-voor", b, opts));
        s.before_key = Some(before_key);
    }
    s.tex_after = match after {
        Some(a) => Some(ctx.load_texture("bewerken-na", a, opts)),
        None => s.tex_before.clone(),
    };
    s.tex_mask = None;
    if s.mask_show && s.view == ViewSel::Main {
        if let Some((id, m, w, h)) = &s.trial_mask {
            if *id == s.trial_id {
                s.tex_mask =
                    Some(ctx.load_texture("bewerken-masker", render_mask(m, *w, *h), opts));
            }
        }
    }
}

/// Stappen die het achtergrondniveau laten staan maar de ruis sterk verlagen: hun resultaat
/// krijgt in de vergelijking de schermstretch van het beeld ervóór. Een eigen automatische
/// stretch zou de lagere ruis meteen veel harder oprekken, en dan lijkt "na" lichter en
/// vlakker dan het is.
fn same_stf(k: Kind) -> bool {
    matches!(
        k,
        Kind::Ruis | Kind::RuisNlm | Kind::Deconvolutie | Kind::Verscherpen | Kind::AiModel
    )
}

/// Model of sterrenlaag in plaats van het resultaat (als dat gevraagd is en er is), met de
/// schermstretch van het huidige beeld `like`.
fn overlay_image(
    s: &EditState,
    like: &nachtwacht_imaging::Image,
    linear: bool,
    red: bool,
) -> Option<egui::ColorImage> {
    match s.overlay {
        Overlay::None => None,
        Overlay::Model => match s.trial_info() {
            Some(StepInfo::Gradient { model, .. }) => {
                Some(render_like(model, like, linear, s.stf, red))
            }
            _ => None,
        },
        Overlay::Stars => {
            let from_trial = s.trial_state().and_then(|t| t.stars.clone());
            let layer = from_trial.or_else(|| match s.view {
                ViewSel::Main => s.current_state().stars,
                ViewSel::Preview(id) => s.preview(id).and_then(|p| {
                    p.states.get(s.cursor).and_then(|x| {
                        x.1.stars.clone().map(|mut l| {
                            l.image = p.win.view(&l.image);
                            l
                        })
                    })
                }),
            })?;
            Some(if layer.linear {
                render_like(&layer.image, like, true, s.stf, red)
            } else {
                render(&layer.image, false, s.stf, red)
            })
        }
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    // iconen uit de instellingen (eenmalig)
    if sh.edit.icons.is_empty() {
        if let Ok(v) = serde_json::from_value::<Vec<Icon>>(sh.presets_value()["iconen"].clone()) {
            sh.edit.icons = v;
        }
    }
    let dropped = ui.input(|i| i.raw.dropped_files.first().cloned());
    if let Some(f) = dropped {
        if !f.path().as_os_str().is_empty() {
            let path = f.path().display().to_string();
            if path.ends_with(&format!(".{}", super::project::EXT)) {
                sh.edit_project_open(&ctx, Some(path));
            } else {
                sh.edit.path = path;
                crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
                sh.edit_open(&ctx);
            }
        }
    }
    shortcuts(&ctx, sh);
    sh.edit_tick(&ctx);
    page_header(
        ui,
        p,
        tr!("Bewerken"),
        tr!("Stap voor stap bewerken met maskers, previews op volle resolutie, historie en scripts; opslaan draait dezelfde stappen op het volle beeld"),
    );
    super::docs::strip(ui, p, sh);
    file_row(ui, p, sh);
    ui.add_space(8.0);
    if sh.edit.src.is_none() {
        empty_card(ui, p, sh);
        ui.add_space(12.0);
        // de console blijft ingeklapt tot er een beeld open is (of je hem zelf opent)
        console_card(ui, p, sh);
        return;
    }
    toolbar(ui, p, sh);
    ui.add_space(8.0);
    textures(&ctx, p, &mut sh.edit);

    // drie kolommen die samen precies de breedte van de pagina vullen (de rechterkolom
    // sluit aan op de rechterrand van de werkbalk erboven)
    let spacing = ui.spacing().item_spacing.x;
    // (2 px marge: de rand van de kaarten valt net buiten hun breedte)
    let img_w = (ui.available_width() - LEFT_W - RIGHT_W - 2.0 * GAP - 2.0).max(260.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(LEFT_W);
            explorer_card(ui, p, sh);
            ui.add_space(10.0);
            icons_card(ui, p, sh);
        });
        ui.add_space(GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(img_w);
            viewer(ui, p, sh, img_w);
        });
        ui.add_space(GAP);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(RIGHT_W);
            process_card(ui, p, sh);
            ui.add_space(10.0);
            history_card(ui, p, sh);
            ui.add_space(10.0);
            workflow_card(ui, p, sh);
        });
    });
    ui.add_space(10.0);
    console_card(ui, p, sh);
}

/// Nog geen beeld: tekening met de eerste stap (beeld of project openen), of een
/// laadindicator zolang een beeld geladen wordt.
fn empty_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let mut open_image = false;
    let mut open_project = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if sh.edit.busy {
            // beeld wordt geladen
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                crate::fx::orbit_spinner(ui, p, 34.0);
                ui.add_space(8.0);
                ui.label(RichText::new(tr!("Beeld laden…")).size(15.0).color(p.ink));
                ui.add_space(4.0);
                let name = std::path::Path::new(sh.edit.path.trim())
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                ui.label(RichText::new(name).size(12.5).color(p.muted));
                ui.add_space(12.0);
                let w = ui.available_width().min(420.0);
                for f in [1.0, 0.8, 0.9] {
                    crate::fx::skeleton(ui, p, vec2(w * f, 10.0));
                }
                ui.add_space(40.0);
            });
            return;
        }
        open_image = empty_state(
            ui,
            p,
            Illustration::Galaxy,
            tr!("Open een beeld om te beginnen"),
            tr!("Een gestapeld, lineair beeld (uit Stapelen of Combineren) of een eerder bewaard project. Je kunt een bestand ook op het venster slepen."),
            Some(tr!("Beeld openen…")),
        );
        ui.add_space(-6.0);
        ui.vertical_centered(|ui| {
            if normal(ui, p, tr!("Project openen…"))
                .on_hover_text(tr!("Een project (.ngproj) met zijn stappen, previews en masker (Ctrl+J)"))
                .clicked()
            {
                open_project = true;
            }
            ui.add_space(8.0);
        });
        more_help(
            ui,
            p,
            "bewerken-begin",
            tr!(
                "Open een gestapeld, lineair beeld (tab Stapelen of nightgazer-cli stapel) of een project (.ngproj). Kies links een proces, schuif rechts aan de instellingen en vergelijk voor en na; met Toepassen (F5) komt de stap in de historie."
            ),
        );
    });
    if open_image {
        if let Some(f) = crate::files::pick_file(&sh.edit.path, tr!("Beelden"), crate::files::FITS)
        {
            sh.edit.path = f;
            crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
            sh.edit_open(&ctx);
        }
    }
    if open_project {
        sh.edit_project_open(&ctx, None);
    }
}

/// Wat er nu loopt (zwaar werk: laden, toepassen, opslaan, werkstroom, batch, meten); `None`
/// als er niets loopt. Voorbeelden van een stap tellen niet mee: die staan op het beeld.
fn heavy_work(s: &EditState) -> Option<String> {
    if !(s.busy || s.full_loading || s.scripts.batch_running || s.pcc.running || s.psf_running) {
        return None;
    }
    if let Some((m, false)) = &s.message {
        return Some(m.clone());
    }
    Some(if s.full_loading {
        tr!("Volle resolutie laden…").to_string()
    } else if s.scripts.batch_running {
        tr!("Batch loopt…").to_string()
    } else if s.pcc.running || s.psf_running {
        tr!("Meten…").to_string()
    } else {
        tr!("Bezig…").to_string()
    })
}

/// Bestand openen, project-menu en de laatste melding.
fn file_row(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    ui.horizontal(|ui| {
        let busy = sh.edit.busy;
        if crate::files::file_bar(
            ui,
            &mut sh.settings,
            "bewerken",
            &mut sh.edit.path,
            busy,
            tr!("Pad naar een gestapeld .fits-bestand (of sleep het op het venster)"),
            crate::files::FITS,
            380.0,
        ) {
            sh.edit_open(&ctx);
        }
        ui.separator();
        ui.menu_button(tr!("Project"), |ui| {
            if ui.button(tr!("Openen…  (Ctrl+J)")).clicked() {
                ui.close();
                sh.edit_project_open(&ctx, None);
            }
            let has = sh.edit.src.is_some();
            if ui
                .add_enabled(has, egui::Button::new(tr!("Opslaan  (Ctrl+Shift+J)")))
                .clicked()
            {
                ui.close();
                sh.edit_project_save(None);
            }
            if ui
                .add_enabled(has, egui::Button::new(tr!("Opslaan als…")))
                .clicked()
            {
                ui.close();
                sh.edit.project_path = None;
                sh.edit_project_save(None);
            }
            let recent = crate::files::recent(&sh.settings, "projecten");
            if !recent.is_empty() {
                ui.separator();
                ui.label(RichText::new(tr!("Recent")).size(11.0).color(p.faint));
                for f in recent {
                    let name = std::path::Path::new(&f)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| f.clone());
                    if ui.button(name).on_hover_text(&f).clicked() {
                        ui.close();
                        sh.edit_project_open(&ctx, Some(f));
                    }
                }
            }
            if has {
                ui.separator();
                ui.label(RichText::new(tr!("Auteur")).size(11.0).color(p.faint));
                ui.text_edit_singleline(&mut sh.edit.project_author);
                ui.label(RichText::new(tr!("Beschrijving")).size(11.0).color(p.faint));
                ui.add(egui::TextEdit::multiline(&mut sh.edit.project_note).desired_rows(2));
            }
        });
        if let Some(pp) = &sh.edit.project_path {
            let name = std::path::Path::new(pp)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            ui.label(RichText::new(name).size(11.5).color(p.muted))
                .on_hover_text(pp);
        }
        // rechts: wat er loopt (met Afbreken), of de laatste melding
        if let Some(work) = heavy_work(&sh.edit) {
            let mut abort = false;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger(ui, p, tr!("Afbreken"))
                    .on_hover_text(tr!("Stopt het lopende werk na de huidige stap (Esc)"))
                    .clicked()
                {
                    abort = true;
                }
                let work = match nachtwacht_imaging::onnx::progress() {
                    Some((done, total)) => {
                        tr!("{a} · tegel {a2} van {a3}", a = work, a2 = done, a3 = total)
                    }
                    None => work.to_string(),
                };
                ui.add(egui::Label::new(RichText::new(work).color(p.muted)).truncate());
                crate::fx::orbit_spinner(ui, p, 18.0);
            });
            if abort {
                sh.edit_abort();
            }
        } else if let Some((m, err)) = &sh.edit.message {
            if *err {
                ui.add_space(4.0);
                crate::icons::icon(ui, crate::icons::Icon::Error, 14.0, p.critical);
            }
            ui.add(
                egui::Label::new(RichText::new(m).color(if *err { p.critical } else { p.muted }))
                    .truncate(),
            );
        }
    });
}

/// Segmentknop: een rij keuzes waarvan er één actief is.
fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, items: &[(T, &str, &str)]) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (v, label, tip) in items {
            if ui
                .add(egui::Button::new(*label).selected(*value == *v))
                .on_hover_text(*tip)
                .clicked()
                && *value != *v
            {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

fn toolbar(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().button_padding = egui::vec2(7.0, 3.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                let label = |ui: &mut Ui, t: &str| {
                    ui.label(
                        RichText::new(t)
                            .size(10.5)
                            .family(egui::FontFamily::Monospace)
                            .color(p.faint),
                    );
                };
                let s = &mut sh.edit;
                label(ui, tr!("ZOOM"));
                if ui.button("−").on_hover_text(tr!("Uitzoomen (Ctrl+−)")).clicked() {
                    s.zoom.level = (s.zoom.level / 1.5).max(1.0);
                }
                if ui.button("+").on_hover_text(tr!("Inzoomen (Ctrl++)")).clicked() {
                    s.zoom.level = (s.zoom.level * 1.5).min(Zoom::MAX);
                }
                if ui.button(tr!("Passend")).on_hover_text(tr!("Ctrl+0")).clicked() {
                    s.zoom = Zoom::default();
                }
                if ui.button("1:1").on_hover_text(tr!("Eén beeldpixel per schermpixel (Ctrl+1)")).clicked() {
                    if let Some(l) = s.one_to_one() {
                        s.zoom.level = l;
                    }
                }
                ui.separator();
                label(ui, "STF");
                if segmented(
                    ui,
                    &mut s.stf,
                    &[
                        (Stf::Auto, tr!("Auto"), tr!("Schermstretch per kanaal (F12 = aan/uit)")),
                        (Stf::Linked, tr!("Gekoppeld"), tr!("Zelfde stretch voor alle kanalen: echte kleurverhouding")),
                        (Stf::Off, tr!("Uit"), tr!("Lineaire waarden zoals ze zijn (F12)")),
                    ],
                ) {
                    s.dirty = true;
                }
                if ui
                    .button(tr!("STF → histogram"))
                    .on_hover_text(tr!("Zet de schermstretch als echte histogramstap klaar in het procespaneel"))
                    .clicked()
                {
                    if let Some(ps) = s.stf_params() {
                        s.kind = Kind::Histogram;
                        s.draft = Step::histogram_from_stf(&ps);
                        s.invalidate();
                        s.console.log(Level::Info, tr!("Schermstretch overgenomen in Histogram"));
                    }
                }
                ui.separator();
                label(ui, tr!("VERGELIJK"));
                segmented(
                    ui,
                    &mut s.compare,
                    &[
                        (Compare::Split, tr!("Voor | na"), tr!("Versleepbare scheiding")),
                        (Compare::Before, tr!("Voor"), tr!("Ctrl+Shift+Z wisselt voor en na")),
                        (Compare::After, tr!("Na"), tr!("Ctrl+Shift+Z wisselt voor en na")),
                    ],
                );
                ui.separator();
                if ui
                    .add(egui::Button::new(tr!("Preview tekenen")).selected(s.drawing))
                    .on_hover_text(tr!("Sleep een rechthoek op het beeld; dat stuk wordt op volle resolutie doorgerekend (Alt+N)"))
                    .clicked()
                {
                    s.drawing = !s.drawing;
                    s.view = ViewSel::Main;
                }
                let has_mask = s.mask.is_some();
                if ui
                    .add_enabled(has_mask, egui::Button::new(tr!("Masker tonen")).selected(s.mask_show))
                    .on_hover_text(tr!("Rode waas = beschermd (Alt+K)"))
                    .on_disabled_hover_text(tr!("Kies eerst een masker in het procespaneel"))
                    .clicked()
                {
                    s.mask_show = !s.mask_show;
                    s.invalidate();
                }
            });
        });
}

fn explorer_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("PROCESSEN"));
        ui.add(
            egui::TextEdit::singleline(&mut sh.edit.explorer_query)
                .hint_text(tr!("zoeken…"))
                .desired_width(ui.available_width()),
        );
        ui.add_space(4.0);
        // rijen dicht op elkaar: het is een lange lijst
        ui.spacing_mut().item_spacing.y = 2.0;
        let q = sh.edit.explorer_query.trim().to_lowercase();
        let favs = sh.edit_favourites();
        let linear = sh.edit.is_linear();
        let mut toggle: Option<Kind> = None;
        let mut pick: Option<Kind> = None;
        let matches = |k: &Kind| {
            q.is_empty()
                || k.label().to_lowercase().contains(&q)
                || nachtwacht_i18n::t(k.label()).to_lowercase().contains(&q)
                || k.key().contains(&q)
        };
        let fav_kinds: Vec<Kind> = Kind::ALL
            .into_iter()
            .filter(|k| favs.iter().any(|f| f == k.key()))
            .filter(&matches)
            .collect();
        let mut row = |ui: &mut Ui, k: Kind| {
            let fits_state = k.wants_linear().is_none_or(|w| w == linear);
            let fav = favs.iter().any(|f| f == k.key());
            ui.horizontal(|ui| {
                let text = RichText::new(k.label()).color(if fits_state { p.ink } else { p.faint });
                let w = ui.available_width() - 24.0;
                let r = ui
                    .allocate_ui_with_layout(
                        vec2(w, 22.0),
                        egui::Layout::top_down_justified(egui::Align::LEFT),
                        |ui| ui.add(egui::Button::selectable(sh.edit.kind == k, text)),
                    )
                    .inner;
                let r = if fits_state {
                    r
                } else {
                    r.on_hover_text(if linear {
                        tr!("Hoort na de stretch")
                    } else {
                        tr!("Hoort vóór de stretch")
                    })
                };
                if r.clicked() {
                    pick = Some(k);
                }
                let star = RichText::new(if fav { "★" } else { "☆" }).color(if fav {
                    p.accent
                } else {
                    p.faint
                });
                if ui
                    .add(egui::Button::new(star).frame(false))
                    .on_hover_text(if fav {
                        tr!("Uit favorieten")
                    } else {
                        tr!("Aan favorieten toevoegen")
                    })
                    .clicked()
                {
                    toggle = Some(k);
                }
            });
        };
        if !fav_kinds.is_empty() {
            section(ui, p, tr!("FAVORIETEN"));
            for k in fav_kinds {
                row(ui, k);
            }
            ui.add_space(6.0);
        }
        let mut any = false;
        for (title, kinds) in groups() {
            let shown: Vec<Kind> = kinds.iter().copied().filter(&matches).collect();
            if shown.is_empty() {
                continue;
            }
            any = true;
            section(ui, p, title);
            for k in shown {
                row(ui, k);
            }
            ui.add_space(4.0);
        }
        if !any {
            ui.label(RichText::new(tr!("Geen proces gevonden")).color(p.muted));
        }
        let mut state = if linear {
            tr!("Beeld: lineair").to_string()
        } else {
            tr!("Beeld: gestretcht").to_string()
        };
        if sh.edit.current_state().stars.is_some() {
            state.push_str(&format!(" · {}", tr!("sterren apart")));
        }
        ui.label(RichText::new(state).size(11.5).color(p.muted));
        if let Some(k) = toggle {
            sh.edit_toggle_favourite(k);
        }
        if let Some(k) = pick {
            sh.edit.select(k);
        }
    });
}

fn icons_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("ICONEN"));
        let mut load: Option<usize> = None;
        let mut delete: Option<usize> = None;
        let mut rename: Option<(usize, String)> = None;
        // een instantie hierop slepen maakt een icoon
        let zone_w = ui.available_width() - 6.0;
        let (_, dropped) = ui.dnd_drop_zone::<DragItem, ()>(egui::Frame::new().inner_margin(2), |ui| {
            ui.set_width(zone_w);
            if sh.edit.icons.is_empty() {
                ui.label(
                    RichText::new(tr!("Sleep ◆ Instantie uit het procespaneel hierheen om de instellingen als icoon te bewaren."))
                        .size(11.5)
                        .color(p.muted),
                );
            }
            for (i, icon) in sh.edit.icons.iter().enumerate() {
                let id = egui::Id::unique(("icoon", i));
                let r = ui
                    .dnd_drag_source(id, DragItem::Icon(i), |ui| {
                        egui::Frame::new()
                            .fill(p.surface2)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("◆").color(p.accent));
                                    ui.add(
                                        egui::Label::new(RichText::new(&icon.naam).color(p.ink))
                                            .truncate(),
                                    );
                                });
                            });
                    })
                    .response;
                let r = r.on_hover_text(tr!(
                    "{a}\nSlepen naar het beeld = toepassen · dubbelklik = in het paneel laden · rechtsklik = meer",
                    a = icon.task.summary()
                ));
                if r.double_clicked() {
                    load = Some(i);
                }
                r.context_menu(|ui| {
                    if ui.button(tr!("In het paneel laden")).clicked() {
                        load = Some(i);
                        ui.close();
                    }
                    let mut name = icon.naam.clone();
                    ui.horizontal(|ui| {
                        ui.label(tr!("Naam"));
                        if ui.text_edit_singleline(&mut name).changed() {
                            rename = Some((i, name.clone()));
                        }
                    });
                    if ui.button(tr!("Verwijderen")).clicked() {
                        delete = Some(i);
                        ui.close();
                    }
                });
            }
        });
        if let Some(item) = dropped {
            if let DragItem::Instance(task) = (*item).clone() {
                let name = if sh.edit.icon_name.trim().is_empty() {
                    task.step.kind().label().to_string()
                } else {
                    sh.edit.icon_name.trim().to_string()
                };
                sh.edit.icons.push(Icon {
                    naam: name.clone(),
                    task: *task,
                });
                sh.edit_icons_save();
                sh.edit.console.log(Level::Ok, tr!("Icoon gemaakt: {a}", a = name));
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut sh.edit.icon_name)
                    .hint_text(tr!("naam"))
                    .desired_width(ui.available_width() - 96.0),
            );
            if ui
                .button(tr!("+ Icoon"))
                .on_hover_text(tr!("Huidige instellingen van het procespaneel als icoon bewaren"))
                .clicked()
            {
                let task = sh.edit.draft_task();
                let name = if sh.edit.icon_name.trim().is_empty() {
                    task.step.kind().label().to_string()
                } else {
                    sh.edit.icon_name.trim().to_string()
                };
                sh.edit.icons.push(Icon {
                    naam: name.clone(),
                    task,
                });
                sh.edit.icon_name.clear();
                sh.edit_icons_save();
                sh.edit.console.log(Level::Ok, tr!("Icoon gemaakt: {a}", a = name));
            }
        });
        if let Some(i) = load {
            let t = sh.edit.icons[i].task.clone();
            sh.edit.load_task(&t);
        }
        if let Some((i, n)) = rename {
            sh.edit.icons[i].naam = n;
            sh.edit_icons_save();
        }
        if let Some(i) = delete {
            let gone = sh.edit.icons.remove(i);
            sh.edit_icons_save();
            sh.edit.console.log(Level::Info, tr!("Icoon verwijderd: {a}", a = gone.naam));
        }
    });
    let _ = ctx;
}

/// Tabbladen boven het beeld: hoofdbeeld en previews.
fn view_tabs(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let mut remove = None;
    let mut select = None;
    let mut rename: Option<(u32, String)> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let s = &sh.edit;
        let main_name = s
            .src
            .as_ref()
            .and_then(|src| std::path::Path::new(&src.path).file_stem())
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| tr!("Hoofdbeeld").into());
        if ui
            .add(
                egui::Button::new(RichText::new(main_name).color(p.ink))
                    .selected(s.view == ViewSel::Main),
            )
            .on_hover_text(tr!("Hoofdbeeld (werkbeeld)"))
            .clicked()
        {
            select = Some(ViewSel::Main);
        }
        for pv in &s.previews {
            let mut text = pv.name.clone();
            if pv.computing {
                text.push_str(" …");
            }
            let r = ui
                .add(
                    egui::Button::new(RichText::new(text).color(p.ink))
                        .selected(s.view == ViewSel::Preview(pv.id)),
                )
                .on_hover_text(tr!(
                    "Preview op volle resolutie · rechtsklik = hernoemen of verwijderen"
                ));
            if r.clicked() {
                select = Some(ViewSel::Preview(pv.id));
            }
            r.context_menu(|ui| {
                let mut name = pv.name.clone();
                ui.horizontal(|ui| {
                    ui.label(tr!("Naam"));
                    if ui.text_edit_singleline(&mut name).changed() {
                        rename = Some((pv.id, name.clone()));
                    }
                });
                if ui.button(tr!("Verwijderen")).clicked() {
                    remove = Some(pv.id);
                    ui.close();
                }
            });
            if ui
                .add(egui::Button::new(RichText::new("×").size(14.0).color(p.faint)).frame(false))
                .on_hover_text(tr!("Preview sluiten"))
                .clicked()
            {
                remove = Some(pv.id);
            }
        }
        if ui
            .add(egui::Button::new(RichText::new(tr!("+ Preview")).color(p.muted)).frame(false))
            .on_hover_text(tr!("Sleep een rechthoek op het hoofdbeeld (Alt+N)"))
            .clicked()
        {
            sh.edit.drawing = true;
            select = Some(ViewSel::Main);
        }
    });
    if let Some(v) = select {
        if sh.edit.view != v {
            sh.edit.view = v;
            sh.edit.zoom = Zoom::default();
            sh.edit.invalidate();
        }
    }
    if let Some((id, n)) = rename {
        if let Some(pv) = sh.edit.previews.iter_mut().find(|p| p.id == id) {
            pv.name = n;
        }
    }
    if let Some(id) = remove {
        sh.edit_remove_preview(id);
    }
}

fn viewer(ui: &mut Ui, p: &Palette, sh: &mut Shared, width: f32) {
    let ctx = ui.ctx().clone();
    view_tabs(ui, p, sh);
    ui.add_space(4.0);
    // titelregel: naam, kanalen, zoom, toestand
    {
        let s = &sh.edit;
        let linear = match s.active_preview() {
            Some(pv) => pv.states.get(s.cursor).map(|x| x.1.linear).unwrap_or(true),
            None => s.is_linear(),
        };
        let (w, h) = s
            .tex_after
            .as_ref()
            .map(|t| (t.resolution()[0], t.resolution()[1]))
            .unwrap_or((0, 0));
        let chans = s
            .current()
            .map(|(img, _)| {
                if img.channels >= 3 {
                    "RGB"
                } else {
                    tr!("Mono")
                }
            })
            .unwrap_or("");
        let ratio = s
            .last_rect_w
            .filter(|_| w > 0)
            .map(|rw| rw * s.zoom.level / w as f32)
            .unwrap_or(1.0);
        let ratio_txt = if ratio >= 1.0 {
            format!("{:.1}:1", ratio)
        } else {
            format!("1:{:.1}", 1.0 / ratio)
        };
        let mut parts = vec![
            format!("{w}×{h}"),
            chans.to_string(),
            ratio_txt,
            if linear {
                tr!("lineair").to_string()
            } else {
                tr!("gestretcht").to_string()
            },
        ];
        if let Some(pv) = s.active_preview() {
            parts.push(tr!("volle resolutie").into());
            if pv.approx {
                parts.push(tr!("een stap meet in de uitsnede zelf: kan iets afwijken").into());
            }
        } else if let Some(src) = &s.src {
            parts.push(tr!("werkbeeld 1:{a}", a = format!("{:.0}", src.scale)));
        }
        ui.label(
            RichText::new(parts.join("  ·  "))
                .size(11.0)
                .family(egui::FontFamily::Monospace)
                .color(p.muted),
        );
    }
    let max_h = remaining_height(ui, 40.0, 380.0);
    let max = vec2(width, max_h);
    let (Some(after), Some(before)) = (sh.edit.tex_after.clone(), sh.edit.tex_before.clone())
    else {
        // preview wordt nog berekend: plaatshouder met laadindicator (of de fout)
        let h = (width * 0.6).clamp(260.0, max_h.max(260.0));
        let (rect, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
        let failed = sh.edit.active_preview().and_then(|pv| pv.error.clone());
        let msg = match &failed {
            Some(e) => e.clone(),
            None if sh.edit.full_loading => tr!("Volle resolutie laden…").into(),
            None => tr!("Preview op volle resolutie berekenen…").into(),
        };
        if failed.is_some() {
            ui.painter().rect_filled(rect, 8, p.night);
        } else {
            crate::fx::shimmer(ui, p, rect);
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(Rect::from_center_size(
                        rect.center() - vec2(0.0, 18.0),
                        vec2(40.0, 40.0),
                    ))
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            crate::fx::orbit_spinner(&mut child, p, 30.0);
        }
        ui.painter().text(
            rect.center() + vec2(0.0, if failed.is_some() { 0.0 } else { 20.0 }),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(13.0),
            if failed.is_some() {
                p.critical
            } else {
                p.muted
            },
        );
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        return;
    };
    let res = after.resolution_vec2();
    let k = (max.x / res.x).min(max.y / res.y);
    let size = res * k;
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    sh.edit.last_rect_w = Some(rect.width());
    let painter = ui.painter_at(rect);
    let s = &mut sh.edit;
    // een laag (model, sterren) vult het hele beeld; voor/na-scheiding zou verwarren
    let split_mode = s.compare == Compare::Split
        && s.overlay == Overlay::None
        && before.resolution() == after.resolution();
    let sx = rect.left() + s.split * rect.width();
    // slepen: tekenen, de scheiding verplaatsen of verschuiven
    let id = egui::Id::unique("bewerken-scheiding");
    if resp.drag_started() {
        let near = split_mode
            && resp
                .interact_pointer_pos()
                .is_some_and(|q| (q.x - sx).abs() < 14.0);
        ui.data_mut(|d| d.insert_temp(id, near || (split_mode && s.zoom.level <= 1.0)));
        if s.drawing {
            ui.data_mut(|d| d.insert_temp(id.with("start"), resp.interact_pointer_pos()));
        }
    }
    // steunpunten van "Gradiënt (steunpunten)" op het hoofdbeeld
    let point_mode = s.kind == Kind::GradientPunten
        && s.view == ViewSel::Main
        && !s.drawing
        && s.overlay == Overlay::None
        && matches!(s.draft, Step::GradientPunten { .. });
    let free = s.view == ViewSel::Main && !s.drawing && s.overlay == Overlay::None;
    let spot_mode =
        free && s.kind == Kind::Retoucheren && matches!(s.draft, Step::Retoucheren { .. });
    let brush = super::params::Brush::load(&ctx);
    let paint_mode = free
        && brush.on
        && s.mask_on
        && matches!(
            s.mask.as_ref().map(|m| &m.soort),
            Some(nachtwacht_imaging::mask::MaskKind::Getekend { .. })
        );
    let point_mode = point_mode && !paint_mode;
    let spot_mode = spot_mode && !paint_mode;
    let moving_split: bool =
        !s.drawing && !paint_mode && ui.data(|d| d.get_temp(id)).unwrap_or(false);
    s.zoom
        .handle(ui, &resp, rect, !moving_split && !s.drawing && !paint_mode);
    let uv = s.zoom.uv();
    let shown = match s.compare {
        Compare::Before => &before,
        _ => &after,
    };
    painter.image(shown.id(), rect, uv, Color32::WHITE);
    if split_mode {
        let left = Rect::from_min_max(rect.min, pos2(sx, rect.bottom()));
        painter.image(
            before.id(),
            left,
            Rect::from_min_max(uv.min, pos2(uv.min.x + s.split * uv.width(), uv.max.y)),
            Color32::WHITE,
        );
    }
    if let Some(m) = &s.tex_mask {
        painter.image(m.id(), rect, uv, Color32::WHITE);
    }
    let overlay_label = match s.overlay {
        Overlay::Model => Some(tr!("Achtergrondmodel")),
        Overlay::Stars => Some(tr!("Sterrenlaag")),
        Overlay::None => None,
    };
    if split_mode {
        painter.line_segment(
            [pos2(sx, rect.top()), pos2(sx, rect.bottom())],
            Stroke::new(2.0, p.accent),
        );
        painter.circle_filled(pos2(sx, rect.center().y), 7.0, p.accent);
        if let Some(pos) = resp.interact_pointer_pos() {
            let click_moves = resp.clicked()
                && s.zoom.level <= 1.0
                && !s.drawing
                && !point_mode
                && !spot_mode
                && !paint_mode;
            if (resp.dragged() && moving_split) || click_moves {
                s.split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            }
        }
    }
    // previews op het hoofdbeeld tonen; klikken op het label opent ze
    let to_screen = |u: egui::Pos2| rect.min + ((u - uv.min) / uv.size()) * rect.size();
    if point_mode {
        let auto_pts: Vec<[f32; 2]> = match s.trial_info() {
            Some(StepInfo::Gradient {
                samples,
                automatic: true,
                ..
            }) => samples.clone(),
            _ => vec![],
        };
        let (own, auto) = match &s.draft {
            Step::GradientPunten {
                punten,
                automatisch,
                ..
            } => (punten.clone(), *automatisch || punten.is_empty()),
            _ => (vec![], true),
        };
        let shown: &[[f32; 2]] = if auto { &auto_pts } else { &own };
        for q in shown {
            let c = to_screen(pos2(q[0], q[1]));
            if !rect.contains(c) {
                continue;
            }
            if auto {
                painter.circle_stroke(c, 4.0, Stroke::new(1.5, egui::Color32::from_gray(200)));
            } else {
                painter.circle_filled(c, 4.5, p.accent);
                painter.circle_stroke(c, 4.5, Stroke::new(1.2, p.page));
            }
        }
        if resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let uvp = s.zoom.screen_to_uv(rect, pos);
                // automatisch → eigen lijst, beginnend met de punten die nu gekozen zijn
                let mut list = if auto { auto_pts.clone() } else { own.clone() };
                let near = list
                    .iter()
                    .enumerate()
                    .map(|(i, q)| (i, to_screen(pos2(q[0], q[1])).distance(pos)))
                    .filter(|(_, d)| *d < 8.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|x| x.0);
                match near {
                    Some(i) => {
                        list.remove(i);
                    }
                    None => list.push([uvp.x.clamp(0.0, 1.0), uvp.y.clamp(0.0, 1.0)]),
                }
                if let Step::GradientPunten {
                    punten,
                    automatisch,
                    ..
                } = &mut s.draft
                {
                    *punten = list;
                    *automatisch = false;
                }
                s.touch();
            }
        }
    }
    if spot_mode {
        let spots = match &s.draft {
            Step::Retoucheren { vlekken, .. } => vlekken.clone(),
            _ => vec![],
        };
        // straal op het scherm: deel van de beeldbreedte, meegeschaald met de zoom
        let px = |r: f32| r / uv.width() * rect.width();
        for (i, v) in spots.iter().enumerate() {
            let c = to_screen(pos2(v.x, v.y));
            painter.circle_stroke(c, px(v.straal), Stroke::new(1.5, p.accent));
            painter.text(
                c + vec2(px(v.straal) + 3.0, -px(v.straal)),
                Align2::LEFT_BOTTOM,
                (i + 1).to_string(),
                FontId::proportional(11.0),
                p.ink,
            );
            if let Some(b) = v.bron {
                let bc = to_screen(pos2(b[0], b[1]));
                painter.circle_stroke(bc, px(v.straal), Stroke::new(1.0, p.good));
                painter.line_segment([bc, c], Stroke::new(1.0, p.good));
            }
        }
        if let Some(h) = resp.hover_pos() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            painter.circle_stroke(
                h,
                px(super::params::retouch_radius(&ctx)),
                Stroke::new(1.0, Color32::from_gray(190)),
            );
        }
        if resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let uvp = s.zoom.screen_to_uv(rect, pos);
                let at = [uvp.x.clamp(0.0, 1.0), uvp.y.clamp(0.0, 1.0)];
                let shift = ui.input(|i| i.modifiers.shift);
                let radius = super::params::retouch_radius(&ctx);
                if let Step::Retoucheren { vlekken, .. } = &mut s.draft {
                    let hit = vlekken.iter().position(|v| {
                        to_screen(pos2(v.x, v.y)).distance(pos) < px(v.straal).max(6.0)
                    });
                    match (shift, hit) {
                        // Shift+klik: hier komt de kopie voor de laatste vlek vandaan
                        (true, _) => {
                            if let Some(last) = vlekken.last_mut() {
                                last.bron = Some(at);
                            }
                        }
                        (false, Some(i)) => {
                            vlekken.remove(i);
                        }
                        (false, None) => vlekken.push(nachtwacht_imaging::retouch::Spot {
                            x: at[0],
                            y: at[1],
                            straal: radius,
                            bron: None,
                        }),
                    }
                }
                s.touch();
            }
        }
    }
    if paint_mode {
        let px = brush.radius / uv.width() * rect.width();
        if let Some(h) = resp.hover_pos() {
            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
            painter.circle_stroke(
                h,
                px,
                Stroke::new(
                    1.2,
                    if brush.erase {
                        p.critical
                    } else {
                        Color32::WHITE
                    },
                ),
            );
        }
        if resp.dragged() || resp.clicked() || resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos().filter(|q| rect.contains(*q)) {
                let uvp = s.zoom.screen_to_uv(rect, pos);
                if let Some(nachtwacht_imaging::mask::MaskKind::Getekend { streken, .. }) =
                    s.mask.as_mut().map(|m| &mut m.soort)
                {
                    // niet elke muisbeweging een tik: pas als het penseel een stuk opschoof;
                    // bij een snelle haal de tussenliggende tikken erbij, zodat de lijn dicht blijft
                    let step = brush.radius * 0.35;
                    let (tx, ty) = (uvp.x.clamp(0.0, 1.0), uvp.y.clamp(0.0, 1.0));
                    let from = streken
                        .last()
                        .filter(|l| {
                            l.wissen == brush.erase && !resp.drag_started() && !resp.clicked()
                        })
                        .map(|l| (l.x, l.y));
                    let dist = from.map(|(x, y)| ((x - tx).powi(2) + (y - ty).powi(2)).sqrt());
                    if dist.is_none_or(|d| d > step) {
                        let n = dist.map_or(1, |d| ((d / step).ceil() as usize).clamp(1, 400));
                        let (fx, fy) = from.unwrap_or((tx, ty));
                        for i in 1..=n {
                            let t = i as f32 / n as f32;
                            streken.push(nachtwacht_imaging::mask::Stroke {
                                x: fx + (tx - fx) * t,
                                y: fy + (ty - fy) * t,
                                straal: brush.radius,
                                wissen: brush.erase,
                            });
                        }
                        s.mask_show = true;
                        s.touch();
                    }
                }
            }
        }
    }
    let mut open_preview = None;
    if s.view == ViewSel::Main
        && !s.hist[..s.cursor].iter().any(|e| {
            matches!(
                e.task.step,
                Step::Bijsnijden { .. } | Step::Orientatie { .. }
            )
        })
    {
        for pv in &s.previews {
            let r = Rect::from_min_max(
                to_screen(pos2(pv.region[0], pv.region[1])),
                to_screen(pos2(pv.region[2], pv.region[3])),
            );
            if !r.intersects(rect) {
                continue;
            }
            painter.rect_stroke(r, 0, Stroke::new(1.5, p.accent), egui::StrokeKind::Middle);
            let g = painter.layout_no_wrap(pv.name.clone(), FontId::proportional(11.5), p.ink);
            let lr = Rect::from_min_size(
                r.left_top() + vec2(0.0, -g.size().y - 6.0),
                g.size() + vec2(10.0, 4.0),
            );
            painter.rect_filled(lr, 4, p.accent_soft);
            painter.galley(lr.min + vec2(5.0, 2.0), g, p.ink);
            if resp.clicked() && resp.interact_pointer_pos().is_some_and(|q| lr.contains(q)) {
                open_preview = Some(pv.id);
            }
        }
    }
    // nieuwe preview tekenen
    let mut new_region = None;
    if s.drawing {
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        let start: Option<egui::Pos2> = ui.data(|d| d.get_temp(id.with("start"))).flatten();
        if let (Some(a), Some(b)) = (start, resp.interact_pointer_pos().or(resp.hover_pos())) {
            if resp.dragged() || resp.drag_stopped() {
                let r = Rect::from_two_pos(a, b).intersect(rect);
                painter.rect(
                    r,
                    0,
                    p.accent.gamma_multiply(0.12),
                    Stroke::new(1.5, p.accent),
                    egui::StrokeKind::Middle,
                );
                if resp.drag_stopped() && r.width() > 6.0 && r.height() > 6.0 {
                    let ua = s.zoom.screen_to_uv(rect, r.min);
                    let ub = s.zoom.screen_to_uv(rect, r.max);
                    new_region = Some([ua.x, ua.y, ub.x, ub.y]);
                }
            }
        }
        chip(
            &painter,
            p,
            rect.left_top() + vec2(8.0, 8.0),
            tr!("Sleep een rechthoek voor een preview · Esc = stoppen"),
        );
    } else if let (Some(t), true) = (overlay_label, s.compare != Compare::Before) {
        chip(&painter, p, rect.left_top() + vec2(8.0, 8.0), t);
    } else if split_mode {
        if s.split > 0.12 {
            chip(&painter, p, rect.left_top() + vec2(8.0, 8.0), tr!("Voor"));
        }
        if s.split < 0.88 {
            let g = painter.layout_no_wrap(tr!("Na").into(), FontId::proportional(12.0), p.ink);
            chip(
                &painter,
                p,
                pos2(rect.right() - 8.0 - g.size().x - 14.0, rect.top() + 8.0),
                tr!("Na"),
            );
        }
    } else {
        let t = match s.compare {
            Compare::Before => tr!("Voor"),
            _ => tr!("Na"),
        };
        chip(&painter, p, rect.left_top() + vec2(8.0, 8.0), t);
        if before.resolution() != after.resolution() {
            chip(
                &painter,
                p,
                rect.left_top() + vec2(8.0, 34.0),
                tr!("Maat veranderd"),
            );
        }
    }
    if let Some(h) = resp.hover_pos() {
        if !s.drawing {
            let icon = if split_mode && ((h.x - sx).abs() < 14.0 || s.zoom.level <= 1.0) {
                egui::CursorIcon::ResizeHorizontal
            } else if s.zoom.level > 1.0 {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Default
            };
            ctx.set_cursor_icon(icon);
        }
    }
    // slepen van een icoon of instantie op het beeld = toepassen
    let dragging = egui::DragAndDrop::has_payload_of_type::<DragItem>(&ctx);
    if dragging && resp.contains_pointer() {
        painter.rect_stroke(
            rect.shrink(1.0),
            0,
            Stroke::new(3.0, p.accent),
            egui::StrokeKind::Inside,
        );
        chip(
            &painter,
            p,
            rect.center_top() + vec2(-60.0, 8.0),
            tr!("Loslaten = toepassen"),
        );
    }
    let dropped = resp.dnd_release_payload::<DragItem>();
    // voorbeeld of preview wordt berekend: klein, rustig teken rechtsboven op het beeld
    let computing = s.running.is_some()
        || s.pending.is_some()
        || s.active_preview().is_some_and(|pv| pv.computing);
    if computing {
        // rechtsonder: de labels Voor/Na staan bovenin
        let at = Rect::from_min_size(
            pos2(rect.right() - 34.0, rect.bottom() - 34.0),
            vec2(26.0, 26.0),
        );
        painter.rect_filled(
            at,
            egui::CornerRadius::same(6),
            p.surface.gamma_multiply(0.85),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(at.shrink(3.0))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        crate::fx::orbit_spinner(&mut child, p, 20.0).on_hover_text(tr!("Voorbeeld berekenen…"));
    }
    // status onder het beeld
    ui.add_space(4.0);
    let status = if s.running.is_some() || s.pending.is_some() {
        tr!("Voorbeeld berekenen…").to_string()
    } else if let Some(e) = &s.trial_err {
        e.clone()
    } else if let Some((_, _, _, ms)) = &s.trial {
        tr!(
            "Voorbeeld klaar ({ms} ms). {a}.",
            ms = ms,
            a = s.zoom.status()
        )
    } else {
        tr!("Verander een instelling voor een voorbeeld.").into()
    };
    ui.label(
        RichText::new(format!(
            "{status}  {}",
            tr!("Spatie of middenknop + slepen = verschuiven.")
        ))
        .size(11.5)
        .color(if s.trial_err.is_some() {
            p.critical
        } else {
            p.muted
        }),
    );
    if let Some(r) = new_region {
        s.drawing = false;
        sh.edit_add_preview(&ctx, r);
    }
    if let Some(id) = open_preview {
        sh.edit.view = ViewSel::Preview(id);
        sh.edit.zoom = Zoom::default();
        sh.edit.invalidate();
    }
    if let Some(item) = dropped {
        let task = match (*item).clone() {
            DragItem::Instance(t) => Some(*t),
            DragItem::Icon(i) => sh.edit.icons.get(i).map(|ic| ic.task.clone()),
        };
        if let Some(t) = task {
            sh.edit_apply_task(&ctx, t);
        }
    }
}

fn chip(painter: &egui::Painter, p: &Palette, at: egui::Pos2, text: &str) {
    let g = painter.layout_no_wrap(text.to_string(), FontId::proportional(12.0), p.ink);
    let r = Rect::from_min_size(at, g.size() + vec2(14.0, 6.0));
    painter.rect_filled(
        r,
        egui::CornerRadius::same(6),
        p.surface.gamma_multiply(0.85),
    );
    painter.galley(r.min + vec2(7.0, 3.0), g, p.ink);
}

fn process_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let mut save_preset = false;
    let mut apply = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().slider_width = (ui.available_width() - 104.0 - 64.0).max(60.0);
        let kind = sh.edit.kind;
        ui.horizontal(|ui| {
            // lange namen ("Kleurkalibratie (fotometrisch)") lopen door op een tweede regel
            let w = (ui.available_width() - 104.0).max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(kind.label()).size(16.0).strong().color(p.ink),
                        )
                        .wrap(),
                    );
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                // nieuwe instantie: slepen naar het beeld (toepassen) of naar Iconen (bewaren)
                let task = sh.edit.draft_task();
                ui.dnd_drag_source(
                    egui::Id::unique("instantie"),
                    DragItem::Instance(Box::new(task)),
                    |ui| {
                        egui::Frame::new()
                            .fill(p.accent_soft)
                            .stroke(Stroke::new(1.0, p.accent))
                            .corner_radius(6)
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(RichText::new(tr!("◆ Instantie")).size(12.0).color(p.ink));
                            });
                    },
                )
                .response
                .on_hover_text(tr!(
                    "Sleep naar het beeld om meteen toe te passen, of naar Iconen om te bewaren"
                ));
            });
        });
        let linear = sh.edit.is_linear();
        if let Some(w) = kind.wants_linear() {
            if w != linear {
                ui.horizontal(|ui| {
                    dot(ui, p.warning);
                    ui.label(
                        RichText::new(if w {
                            tr!("Hoort vóór de stretch (beeld is al gestretcht)")
                        } else {
                            tr!("Hoort na de stretch (beeld is nog lineair)")
                        })
                        .size(11.5)
                        .color(p.ink),
                    );
                });
            }
        }
        // presets
        let mut chosen: Option<Step> = None;
        let user = sh.presets_value()["presets"][kind.key()].clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Preset")).color(p.muted));
            egui::ComboBox::from_id_salt("preset")
                .selected_text(tr!("kiezen…"))
                .width(ui.available_width() - 8.0)
                .show_ui(ui, |ui| {
                    for (name, st) in kind.presets() {
                        if ui.selectable_label(false, name).clicked() {
                            chosen = Some(st);
                        }
                    }
                    if let Some(map) = user.as_object() {
                        if !map.is_empty() {
                            ui.separator();
                        }
                        for (name, v) in map {
                            if let Ok(st) = serde_json::from_value::<Step>(v.clone()) {
                                if ui.selectable_label(false, name).clicked() {
                                    chosen = Some(st);
                                }
                            }
                        }
                    }
                });
        });
        ui.add_space(4.0);
        if let Some(mut st) = chosen {
            st.keep_measurement(&sh.edit.draft);
            sh.edit.draft = st;
            sh.edit.touch();
        }
        let histo = if kind == Kind::Histogram {
            sh.edit.histo().map(|h| params::Histo {
                bins: h.bins.clone(),
            })
        } else {
            None
        };
        let s = &mut sh.edit;
        if params_ui(ui, p, &mut s.draft, histo.as_ref()) {
            s.touch();
        }
        super::tools::extras_ui(ui, p, sh);
        // PixelMath: de andere open beelden met één klik als bron erbij
        let others = sh.edit_other_paths();
        if let Step::PixelMath { bronnen, .. } = &mut sh.edit.draft {
            let free: Vec<&String> = others
                .iter()
                .filter(|o| !bronnen.iter().any(|b| b.pad == **o))
                .collect();
            if !free.is_empty() {
                let mut add = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tr!("Open beelden:"))
                            .size(12.0)
                            .color(p.muted),
                    );
                    for o in free {
                        let name = std::path::Path::new(o)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        if ui
                            .small_button(format!("+ {name}"))
                            .on_hover_text(tr!("Als beeld in de formule gebruiken"))
                            .clicked()
                        {
                            add = Some(o.clone());
                        }
                    }
                });
                if let Some(pad) = add {
                    // de bestandsnaam als naam in de formule, als dat een geldige naam is
                    let stem: String = std::path::Path::new(&pad)
                        .file_stem()
                        .map(|n| n.to_string_lossy().to_lowercase())
                        .unwrap_or_default()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    let free_name = |n: &str| !bronnen.iter().any(|b| b.naam == n);
                    let naam =
                        if nachtwacht_imaging::pixelmath::valid_name(&stem) && free_name(&stem) {
                            stem
                        } else {
                            ["a", "b", "c", "d", "e", "f", "g", "h"]
                                .into_iter()
                                .find(|n| free_name(n))
                                .unwrap_or("z")
                                .to_string()
                        };
                    bronnen.push(nachtwacht_imaging::workflow::MathSource { naam, pad });
                    sh.edit.touch();
                }
            }
        }
        let s = &mut sh.edit;
        ui.add_space(6.0);
        let mask_title = match &s.mask {
            Some(m) if s.mask_on => tr!("Masker: {a}", a = m.summary()),
            Some(m) => tr!("Masker: {a} (uit)", a = m.summary()),
            None => tr!("Masker: geen").into(),
        };
        egui::CollapsingHeader::new(RichText::new(mask_title).color(p.ink))
            .id_salt("masker-paneel")
            .default_open(false)
            .show(ui, |ui| {
                if mask_ui(ui, p, &mut s.mask, &mut s.mask_on, &mut s.mask_show) {
                    s.invalidate();
                }
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let ready = matches!(&s.trial, Some((id, ..)) if *id == s.trial_id)
                && s.pending.is_none()
                && s.running.is_none();
            let r = btn(ui, p, BtnKind::Primary, ready, tr!("Toepassen"))
                .on_hover_text("F5")
                .on_disabled_hover_text(tr!("Wacht tot het voorbeeld klaar is (F5)"));
            if r.clicked() {
                apply = true;
            }
            if normal(ui, p, tr!("Standaard"))
                .on_hover_text(tr!("De standaardinstellingen van dit proces"))
                .clicked()
            {
                s.draft = kind.default_step();
                s.touch();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut s.preset_name)
                    .hint_text(tr!("naam van preset"))
                    .desired_width(ui.available_width() - 96.0),
            );
            if btn(
                ui,
                p,
                BtnKind::Normal,
                !s.preset_name.trim().is_empty(),
                tr!("Bewaren"),
            )
            .on_disabled_hover_text(tr!("Geef de preset eerst een naam"))
            .clicked()
            {
                save_preset = true;
            }
        });
    });
    if apply {
        sh.edit_apply(&ctx);
    }
    if save_preset {
        let name = sh.edit.preset_name.trim().to_string();
        let v = serde_json::to_value(&sh.edit.draft).unwrap_or(Value::Null);
        let key = sh.edit.kind.key();
        let b = sh.edit_settings_mut();
        if !b["presets"].is_object() {
            b["presets"] = json!({});
        }
        if !b["presets"][key].is_object() {
            b["presets"][key] = json!({});
        }
        b["presets"][key][&name] = v;
        let _ = sh.settings.save();
        sh.edit.message = Some((tr!("Preset “{name}” bewaard", name = name), false));
        sh.edit
            .console
            .log(Level::Ok, tr!("Preset “{name}” bewaard", name = name));
        sh.edit.preset_name.clear();
    }
}

fn history_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let mut to_panel: Option<Task> = None;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("HISTORIE"));
        let s = &mut sh.edit;
        let mut jump = None;
        let row =
            |ui: &mut Ui, i: usize, text: String, ms: Option<u128>, active: bool, undone: bool| {
                let col = if undone { p.muted } else { p.ink };
                let mut t = format!("{i}  {text}");
                if let Some(ms) = ms {
                    t.push_str(&format!("  ({ms} ms)"));
                }
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    ui.add(egui::Button::selectable(
                        active,
                        RichText::new(t).size(12.0).color(col),
                    ))
                })
                .inner
            };
        if row(ui, 0, tr!("Origineel").into(), None, s.cursor == 0, false).clicked() {
            jump = Some(0);
        }
        for (i, e) in s.hist.iter().enumerate() {
            let r = row(
                ui,
                i + 1,
                e.task.summary(),
                Some(e.ms),
                s.cursor == i + 1,
                i + 1 > s.cursor,
            );
            if r.clicked() {
                jump = Some(i + 1);
            }
            r.context_menu(|ui| {
                if ui.button(tr!("Instellingen in het paneel laden")).clicked() {
                    to_panel = Some(e.task.clone());
                    ui.close();
                }
            });
        }
        if let Some(j) = jump {
            if j != s.cursor {
                s.cursor = j;
                s.invalidate();
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if btn(ui, p, BtnKind::Normal, s.cursor > 0, tr!("Ongedaan maken"))
                .on_hover_text(tr!("Ctrl+Z"))
                .clicked()
            {
                s.undo();
            }
            if btn(
                ui,
                p,
                BtnKind::Normal,
                s.cursor < s.hist.len(),
                tr!("Opnieuw"),
            )
            .on_hover_text(tr!("Ctrl+Y"))
            .clicked()
            {
                s.redo();
            }
        });
    });
    if let Some(t) = to_panel {
        sh.edit.load_task(&t);
    }
    let _ = ctx;
}

fn workflow_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let mut replay: Option<Workflow> = None;
    let mut save_flow = false;
    let mut save_full = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("WERKSTROOM"));
        let flows = sh.edit_workflows();
        let busy = sh.edit.busy;
        egui::ComboBox::from_id_salt("werkstroom")
            .selected_text(tr!("Werkstroom toepassen…"))
            .width(ui.available_width() - 8.0)
            .show_ui(ui, |ui| {
                for (name, wf) in &flows {
                    if ui.selectable_label(false, name).clicked() && !busy {
                        replay = Some(wf.clone());
                    }
                }
                if flows.is_empty() {
                    ui.label(RichText::new(tr!("Nog geen bewaarde werkstromen")).color(p.muted));
                }
                ui.separator();
                for (name, wf) in sh.edit_examples() {
                    let tip = wf
                        .stappen
                        .iter()
                        .enumerate()
                        .map(|(i, t)| format!("{}. {}", i + 1, t.summary()))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if ui
                        .selectable_label(false, name)
                        .on_hover_text(tip)
                        .clicked()
                        && !busy
                    {
                        replay = Some(wf);
                    }
                }
            });
        let s = &mut sh.edit;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut s.flow_name)
                    .hint_text(tr!("naam van werkstroom"))
                    .desired_width(ui.available_width() - 96.0),
            );
            if btn(
                ui,
                p,
                BtnKind::Normal,
                s.cursor > 0 && !s.flow_name.trim().is_empty(),
                tr!("Bewaren"),
            )
            .on_disabled_hover_text(tr!("Pas eerst een stap toe en geef de werkstroom een naam"))
            .clicked()
            {
                save_flow = true;
            }
        });
        ui.add_space(8.0);
        if btn(
            ui,
            p,
            BtnKind::Normal,
            !busy && s.cursor > 0,
            tr!("Opslaan op volle resolutie (FITS, PNG, JPG)"),
        )
        .on_disabled_hover_text(if busy {
            tr!("Er loopt nog iets")
        } else {
            tr!("Pas eerst een stap toe")
        })
        .clicked()
        {
            save_full = true;
        }
        if let Some(src) = &s.src {
            let (w, h, _) = src.full;
            help_text(
                ui,
                p,
                &tr!(
                    "Voorbeeld op {a}×{a2} (volle beeld {w}×{h}{a3}).",
                    a = src.work.width,
                    a2 = src.work.height,
                    w = w,
                    h = h,
                    a3 = src
                        .bayer
                        .as_ref()
                        .map(|b| tr!(", mozaïek {b}", b = b))
                        .unwrap_or_default()
                ),
            );
        }
        ui.add_space(8.0);
        scripts::card_ui(ui, p, sh);
    });
    if save_flow {
        let name = sh.edit.flow_name.trim().to_string();
        let v = serde_json::to_value(sh.edit.workflow()).unwrap_or(Value::Null);
        sh.save_user("werkstromen", &name, v);
        sh.edit.message = Some((tr!("Werkstroom “{name}” bewaard", name = name), false));
        sh.edit
            .console
            .log(Level::Ok, tr!("Werkstroom “{name}” bewaard", name = name));
        sh.edit.flow_name.clear();
    }
    if let Some(wf) = replay {
        sh.edit_replay(&ctx, wf);
    }
    if save_full {
        sh.edit_save_full(&ctx);
    }
}

fn console_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let busy = sh.edit.working();
    let (cmd, abort) = card(p)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            console::show(ui, p, &mut sh.edit.console, busy)
        })
        .inner;
    if abort {
        sh.edit_abort();
    }
    if let Some(line) = cmd {
        sh.edit_command(&ctx, &line);
    }
    let _ = hint;
}
