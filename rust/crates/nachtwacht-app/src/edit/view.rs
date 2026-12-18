//! Opbouw van het scherm *Bewerken*: werkbalk, procesverkenner en iconen (links), het beeld
//! met tabbladen voor previews (midden), procespaneel, historie en scripts (rechts) en de
//! procesconsole onderaan.

use super::console::{self, Level};
use super::params::{self, hint, mask_ui, params_ui};
use super::project::Icon;
use super::scripts;
use super::{render, render_mask, Compare, DragItem, EditState, Stf, ViewSel};
use crate::theme::{is_red, Palette};
use crate::widgets::*;
use crate::Shared;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Key, Modifiers, Rect, RichText, Stroke, Ui,
};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::workflow::{Kind, Step, Task, Workflow};
use serde_json::{json, Value};

const LEFT_W: f32 = 196.0;
const RIGHT_W: f32 = 330.0;
const GAP: f32 = 14.0;

/// Groepen in de procesverkenner.
fn groups() -> [(&'static str, &'static [Kind]); 5] {
    [
        (
            tr!("LINEAIR"),
            &[Kind::Banding, Kind::Achtergrond, Kind::Kleurbalans],
        ),
        (tr!("DETAIL"), &[Kind::Ruis, Kind::Verscherpen]),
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
        (tr!("AFWERKEN"), &[Kind::Bijsnijden]),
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

/// Texturen bijwerken voor de actieve weergave.
fn textures(ctx: &egui::Context, p: &Palette, s: &mut EditState) {
    let red = is_red(p);
    let key = (red, s.stf, s.view, s.mask_show);
    if !s.dirty && s.drawn_key == key {
        return;
    }
    s.drawn_key = key;
    s.dirty = false;
    let opts = egui::TextureOptions::LINEAR;
    let (before, after) = match s.view {
        ViewSel::Main => {
            let Some((cur, lin)) = s.current() else {
                return;
            };
            let before = render(cur, lin, s.stf, red);
            let after = match &s.trial {
                Some((id, img, l, _)) if *id == s.trial_id => render(img, *l, s.stf, red),
                _ => before.clone(),
            };
            (Some(before), Some(after))
        }
        ViewSel::Preview(id) => {
            let (cursor, version, trial_id) = (s.cursor, s.hist_version, s.trial_id);
            match s.preview(id) {
                Some(pv) if pv.version == version => {
                    let before = pv
                        .states
                        .get(cursor)
                        .map(|(img, l)| render(img, *l, s.stf, red));
                    let after = match &pv.trial {
                        Some((tid, img, l)) if *tid == trial_id => {
                            Some(render(img, *l, s.stf, red))
                        }
                        _ => before.clone(),
                    };
                    (before, after)
                }
                _ => (None, None),
            }
        }
    };
    s.tex_before = before.map(|b| ctx.load_texture("bewerken-voor", b, opts));
    s.tex_after = after.map(|a| ctx.load_texture("bewerken-na", a, opts));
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
    file_row(ui, p, sh);
    ui.add_space(6.0);
    if sh.edit.src.is_none() {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr!("Nog geen beeld geopend.")).color(p.ink));
            ui.label(
                RichText::new(tr!(
                    "Open een gestapeld, lineair beeld (tab Stapelen of nachtwacht-cli stapel) of een project (.ngproj). Kies links een proces, schuif rechts aan de instellingen en vergelijk voor en na; met Toepassen (F5) komt de stap in de historie."
                ))
                .color(p.muted),
            );
        });
        ui.add_space(10.0);
        console_card(ui, p, sh);
        return;
    }
    toolbar(ui, p, sh);
    ui.add_space(8.0);
    textures(&ctx, p, &mut sh.edit);

    let spacing = ui.spacing().item_spacing.x;
    let img_w =
        (ui.available_width() - LEFT_W - RIGHT_W - 2.0 * GAP - 4.0 * spacing - 4.0).max(260.0);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(LEFT_W);
            explorer_card(ui, p, sh);
            ui.add_space(10.0);
            icons_card(ui, p, sh);
        });
        ui.add_space(GAP);
        ui.vertical(|ui| {
            ui.set_width(img_w);
            viewer(ui, p, sh, img_w);
        });
        ui.add_space(GAP);
        ui.vertical(|ui| {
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
        if let Some((m, err)) = &sh.edit.message {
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
        ui.label(
            RichText::new(if linear {
                tr!("Beeld: lineair")
            } else {
                tr!("Beeld: gestretcht")
            })
            .size(11.5)
            .color(p.muted),
        );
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
                sh.edit.icons.push(Icon { naam: name.clone(), task });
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
                sh.edit.icons.push(Icon { naam: name.clone(), task });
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
            Some(pv) => pv.states.get(s.cursor).map(|x| x.1).unwrap_or(true),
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
                parts.push(tr!("stretch van de uitsnede zelf: kan iets afwijken").into());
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
        // preview wordt nog berekend
        let (rect, _) = ui.allocate_exact_size(vec2(width, 320.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8, p.night);
        let msg = match sh.edit.active_preview() {
            Some(pv) if pv.error.is_some() => pv.error.clone().unwrap_or_default(),
            _ if sh.edit.full_loading => tr!("Volle resolutie laden…").into(),
            _ => tr!("Preview op volle resolutie berekenen…").into(),
        };
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg,
            FontId::proportional(13.0),
            p.muted,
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
    let split_mode = s.compare == Compare::Split && before.resolution() == after.resolution();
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
    let moving_split: bool = !s.drawing && ui.data(|d| d.get_temp(id)).unwrap_or(false);
    s.zoom.handle(ui, &resp, rect, !moving_split && !s.drawing);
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
    if split_mode {
        painter.line_segment(
            [pos2(sx, rect.top()), pos2(sx, rect.bottom())],
            Stroke::new(2.0, p.accent),
        );
        painter.circle_filled(pos2(sx, rect.center().y), 7.0, p.accent);
        if let Some(pos) = resp.interact_pointer_pos() {
            let click_moves = resp.clicked() && s.zoom.level <= 1.0 && !s.drawing;
            if (resp.dragged() && moving_split) || click_moves {
                s.split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            }
        }
    }
    // previews op het hoofdbeeld tonen; klikken op het label opent ze
    let to_screen = |u: egui::Pos2| rect.min + ((u - uv.min) / uv.size()) * rect.size();
    let mut open_preview = None;
    if s.view == ViewSel::Main
        && !s.hist[..s.cursor]
            .iter()
            .any(|e| matches!(e.task.step, Step::Bijsnijden { .. }))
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
                tr!("Na het bijsnijden"),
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
            DragItem::Instance(t) => Some(t),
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
            ui.label(RichText::new(kind.label()).size(16.0).strong().color(p.ink));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // nieuwe instantie: slepen naar het beeld (toepassen) of naar Iconen (bewaren)
                let task = sh.edit.draft_task();
                ui.dnd_drag_source(
                    egui::Id::unique("instantie"),
                    DragItem::Instance(task),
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
        if let Some(st) = chosen {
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
            let b = egui::Button::new(RichText::new(tr!("Toepassen")).strong().color(p.page))
                .fill(p.accent);
            if ui.add_enabled(ready, b).on_hover_text("F5").clicked() {
                apply = true;
            }
            if ui.button(tr!("Standaard")).clicked() {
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
            if ui
                .add_enabled(
                    !s.preset_name.trim().is_empty(),
                    egui::Button::new(tr!("Bewaren")),
                )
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
            if ui
                .add_enabled(s.cursor > 0, egui::Button::new(tr!("Ongedaan maken")))
                .on_hover_text(tr!("Ctrl+Z"))
                .clicked()
            {
                s.undo();
            }
            if ui
                .add_enabled(s.cursor < s.hist.len(), egui::Button::new(tr!("Opnieuw")))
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
            });
        let s = &mut sh.edit;
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut s.flow_name)
                    .hint_text(tr!("naam van werkstroom"))
                    .desired_width(ui.available_width() - 96.0),
            );
            if ui
                .add_enabled(
                    s.cursor > 0 && !s.flow_name.trim().is_empty(),
                    egui::Button::new(tr!("Bewaren")),
                )
                .clicked()
            {
                save_flow = true;
            }
        });
        ui.add_space(4.0);
        if ui
            .add_enabled(
                !busy && s.cursor > 0,
                egui::Button::new(tr!("Opslaan op volle resolutie (FITS, PNG, JPG)")),
            )
            .clicked()
        {
            save_full = true;
        }
        if let Some(src) = &s.src {
            let (w, h, _) = src.full;
            ui.label(
                RichText::new(tr!(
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
                ))
                .size(11.5)
                .color(p.muted),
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
