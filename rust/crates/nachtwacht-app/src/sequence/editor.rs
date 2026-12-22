//! Het deel "Plan": de lijst met nachtplannen links en het plan rechts (begin en einde,
//! doelblokken als kaarten, eindacties, algemene opties). Wat zelden verandert staat in
//! inklapbare onderdelen met de standaard ingevuld; een regel erboven zegt wat er geldt.

use eframe::egui::{self, Color32, RichText, Ui};
use nachtwacht_devices::manager::fmt_dec;
use nachtwacht_i18n::tr;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::planner::Equipment;

use super::{dur, new_block, new_set, segment, View};
use crate::devices::ra_fmt;
use crate::icons::Icon;
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;

const LEFT_W: f32 = 236.0;

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let before = sh.seq.plan.clone();
    let full = ui.available_width();
    let equip = sh.seq_equipment();
    // Smal venster: de lijst met plannen boven het plan in plaats van ernaast, zodat de
    // tabel met opnamesets de volle breedte houdt.
    if full < LEFT_W + 14.0 + 620.0 {
        ui.horizontal_top(|ui| {
            let half = (full - 12.0 - ui.spacing().item_spacing.x) / 2.0;
            ui.vertical(|ui| {
                ui.set_width(half);
                plans_card(ui, p, sh);
            });
            ui.add_space(12.0);
            if sh.seq.path.is_some() {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    summary_card(ui, p, sh);
                });
            }
        });
        ui.add_space(14.0);
        if sh.seq.path.is_none() {
            empty_card(ui, p, sh);
        } else {
            plan_card(ui, p, sh);
            ui.add_space(14.0);
            blocks(ui, p, sh, &equip);
            ui.add_space(14.0);
            end_card(ui, p, sh);
            ui.add_space(10.0);
            options_card(ui, p, sh);
            ui.add_space(20.0);
        }
        picker(ui, p, sh, &equip);
        delete_dialog(ui, p, sh);
        if sh.seq.plan != before {
            sh.seq_edited();
        }
        return;
    }
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(LEFT_W);
            plans_card(ui, p, sh);
            ui.add_space(10.0);
            if sh.seq.path.is_some() {
                summary_card(ui, p, sh);
            }
        });
        ui.add_space(14.0);
        ui.vertical(|ui| {
            // tussenruimte meetellen (twee keer `item_spacing` rond de 14 px), anders
            // wordt de pagina breder dan het venster
            let gaps = 14.0 + 2.0 * ui.spacing().item_spacing.x;
            ui.set_width((full - LEFT_W - gaps).max(480.0));
            if sh.seq.path.is_none() {
                empty_card(ui, p, sh);
                return;
            }
            plan_card(ui, p, sh);
            ui.add_space(14.0);
            blocks(ui, p, sh, &equip);
            ui.add_space(14.0);
            end_card(ui, p, sh);
            ui.add_space(10.0);
            options_card(ui, p, sh);
            ui.add_space(20.0);
        });
    });
    picker(ui, p, sh, &equip);
    delete_dialog(ui, p, sh);
    if sh.seq.plan != before {
        sh.seq_edited();
    }
}

// ───────────────────────────── Lijst met plannen ─────────────────────────────

fn plans_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Plannen"));
        ui.add_space(2.0);
        let mut open: Option<std::path::PathBuf> = None;
        if sh.seq.list.is_empty() {
            ui.label(
                RichText::new(tr!("Nog geen plannen."))
                    .size(12.5)
                    .color(p.muted),
            );
        }
        for e in &sh.seq.list {
            let sel = sh.seq.path.as_ref() == Some(&e.path);
            let r = egui::Frame::new()
                .fill(if sel {
                    p.surface2
                } else {
                    Color32::TRANSPARENT
                })
                .corner_radius(4)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(RichText::new(&e.name).size(13.0).color(if sel {
                            p.ink
                        } else {
                            p.ink.gamma_multiply(0.85)
                        }))
                        .truncate(),
                    );
                    ui.label(
                        RichText::new(if e.blocks == 1 {
                            tr!("1 doel").to_string()
                        } else {
                            tr!("{n} doelen", n = e.blocks)
                        })
                        .size(11.0)
                        .color(p.faint),
                    );
                })
                .response;
            if sel {
                let bar = egui::Rect::from_min_max(
                    egui::pos2(r.rect.left(), r.rect.top() + 6.0),
                    egui::pos2(r.rect.left() + 2.0, r.rect.bottom() - 6.0),
                );
                ui.painter().rect_filled(bar, 1.0, p.accent);
            }
            let r = ui.interact(r.rect, ui.scope_id().with(&e.path), egui::Sense::click());
            if r.hovered() && !sel {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() && !sel {
                open = Some(e.path.clone());
            }
        }
        if let Some(pth) = open {
            sh.seq_open(&pth);
        }
        ui.add_space(6.0);
        ui.separator();
        // hernoemen: tekstveld in de kaart
        if let Some(mut name) = sh.seq.rename.take() {
            ui.label(RichText::new(tr!("Nieuwe naam")).size(12.0).color(p.muted));
            let r = ui.add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY));
            r.request_focus();
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let mut keep = true;
            ui.horizontal(|ui| {
                if primary(ui, p, tr!("Hernoemen")).clicked() || enter {
                    sh.seq_rename(&name);
                    keep = false;
                }
                if normal(ui, p, tr!("Annuleren")).clicked() {
                    keep = false;
                }
            });
            if keep {
                sh.seq.rename = Some(name);
            }
            return;
        }
        let has = sh.seq.path.is_some() && !sh.seq.demo;
        // "Nieuw plan" is de duidelijke actie; de rest staat als icoontjes ernaast en in
        // het menu "…". De primaire knop blijft voor "Doel toevoegen" (één per scherm).
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if btn(ui, p, BtnKind::Normal, !sh.seq.demo, tr!("Nieuw plan")).clicked() {
                sh.seq_new();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let more = ui.add_enabled_ui(!sh.seq.demo, |ui| {
                    icon_button(ui, p, Icon::More, tr!("Meer"))
                });
                egui::Popup::menu(&more.inner)
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .show(|ui| {
                        if ui
                            .add_enabled(has, egui::Button::new(tr!("Hernoemen")))
                            .clicked()
                        {
                            sh.seq.rename = Some(sh.seq.plan.name.clone());
                            ui.close();
                        }
                        if ui
                            .add_enabled(has, egui::Button::new(tr!("Exporteren…")))
                            .on_hover_text(tr!(
                                "Het plan als bestand bewaren, om te delen of te bewaren"
                            ))
                            .clicked()
                        {
                            sh.seq_export();
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                has,
                                egui::Button::new(
                                    RichText::new(tr!("Verwijderen…")).color(p.critical),
                                ),
                            )
                            .clicked()
                        {
                            sh.seq.confirm_delete = true;
                            ui.close();
                        }
                    });
                if ui
                    .add_enabled_ui(!sh.seq.demo, |ui| {
                        icon_button(
                            ui,
                            p,
                            Icon::Folder,
                            tr!("Importeren… · een .ngseq-bestand van elders in de lijst zetten"),
                        )
                    })
                    .inner
                    .clicked()
                {
                    sh.seq_import();
                }
                if ui
                    .add_enabled_ui(has, |ui| icon_button(ui, p, Icon::Copy, tr!("Dupliceren")))
                    .inner
                    .clicked()
                {
                    sh.seq_duplicate();
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(tr!("Wijzigingen worden vanzelf bewaard."))
                .size(11.0)
                .color(p.faint),
        );
    });
}

fn summary_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let plan = &sh.seq.plan;
    let active: Vec<_> = plan.active_blocks().collect();
    let lights: u32 = active.iter().map(|(_, b)| b.lights_per_loop()).sum();
    let secs: f64 = active
        .iter()
        .map(|(_, b)| {
            b.sets
                .iter()
                .filter(|s| s.enabled && s.kind == FrameKind::Light)
                .map(|s| s.exposure_s * s.count as f64)
                .sum::<f64>()
                * b.target.fields().len() as f64
        })
        .sum();
    let fmt: Vec<&str> = {
        let mut v: Vec<SaveFormat> = Vec::new();
        for (_, b) in &active {
            for s in &b.sets {
                if !v.contains(&s.save) {
                    v.push(s.save);
                }
            }
        }
        v.into_iter().map(save_label).collect()
    };
    let darks = match &plan.end.darks {
        Some(d) => tr!("{n} per combinatie", n = d.per_combination),
        None => tr!("geen").to_string(),
    };
    let rows = [
        (
            tr!("Doelen"),
            tr!("{a} van {b} aan", a = active.len(), b = plan.blocks.len()),
        ),
        (tr!("Lights gevraagd"), format!("{lights} · {}", dur(secs))),
        (tr!("Opslaan"), fmt.join(", ")),
        (tr!("Darks"), darks),
        (
            tr!("Verwerken"),
            if plan.end.process {
                tr!("aan").to_string()
            } else {
                tr!("uit").to_string()
            },
        ),
    ];
    let check = sh
        .seq
        .analysis
        .as_ref()
        .filter(|a| a.plan == sh.seq.plan)
        .map(|a| {
            (
                a.report.errors().count(),
                a.report
                    .issues
                    .iter()
                    .filter(|i| i.level == nachtwacht_sequence::IssueLevel::Warning)
                    .count(),
            )
        });
    let mut go = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Overzicht"));
        ui.add_space(2.0);
        egui::Grid::new("seq-overzicht")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .show(ui, |ui| {
                for (k, v) in &rows {
                    ui.label(RichText::new(*k).size(12.0).color(p.muted));
                    ui.add(egui::Label::new(RichText::new(v).size(12.0).color(p.ink)).truncate());
                    ui.end_row();
                }
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (c, t) = match check {
                Some((0, 0)) => (p.good, tr!("Plan in orde").to_string()),
                Some((0, w)) => (p.warning, tr!("{n} waarschuwing(en)", n = w)),
                Some((e, _)) => (p.critical, tr!("{n} fout(en)", n = e)),
                None => (p.faint, tr!("Controleren…").to_string()),
            };
            dot(ui, c);
            ui.label(RichText::new(t).size(12.5).color(p.ink));
        });
        if crate::widgets::compact(ui, tr!("Controle en tijdlijn bekijken")).clicked() {
            go = true;
        }
    });
    if go {
        sh.seq_set_view(View::Check);
    }
}

fn empty_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let demo = sh.seq.demo;
        if empty_state(
            ui,
            p,
            Illustration::Planet,
            tr!("Nog geen nachtplan open"),
            tr!(
                "Een nachtplan zegt welke doelen de sequencer vannacht opneemt, in welke volgorde en wat er aan het eind gebeurt."
            ),
            Some(tr!("Nieuw plan")),
        ) {
            sh.seq_new();
        }
        // importeren blijft ook hier bereikbaar
        ui.vertical_centered(|ui| {
            if btn(ui, p, BtnKind::Normal, !demo, tr!("Importeren…"))
                .on_hover_text(tr!("Een .ngseq-bestand van elders in de lijst zetten"))
                .clicked()
            {
                sh.seq_import();
            }
        });
        ui.add_space(6.0);
    });
}

// ───────────────────────────── Plan: begin en einde ─────────────────────────────

fn plan_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let plan = &mut sh.seq.plan;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(&plan.name)
                    .size(17.0)
                    .family(crate::theme::semibold())
                    .color(p.ink),
            );
        });
        ui.add(
            egui::TextEdit::multiline(&mut plan.note)
                .hint_text(tr!("Notitie bij dit plan (optioneel)"))
                .desired_rows(1)
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        egui::Grid::new("seq-begin")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new(tr!("Niet beginnen voor")).color(p.muted));
                let tp = plan
                    .start
                    .not_before
                    .get_or_insert_with(|| TimePoint::at(TimeRef::AstronomicalDusk));
                time_point(ui, "seq-begin-tp", tp);
                ui.end_row();
                ui.label(RichText::new(tr!("Einde van de nacht")).color(p.muted));
                let tp = plan
                    .start
                    .night_end
                    .get_or_insert_with(|| TimePoint::at(TimeRef::AstronomicalDawn));
                time_point(ui, "seq-eind-tp", tp);
                ui.end_row();
            });
        ui.label(
            RichText::new(tr!(
                "Daarna begint er geen nieuwe light meer; een opname die over het einde zou gaan, begint niet. Dan volgen de eindacties."
            ))
            .size(11.5)
            .color(p.faint),
        );
        egui::CollapsingHeader::new(RichText::new(tr!("Wachten op het begin")).size(12.5))
            .id_salt("seq-wachten")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(tr!("Hoogstens"));
                    ui.add(
                        egui::DragValue::new(&mut plan.start.max_wait_min)
                            .range(0.0..=1440.0)
                            .speed(5.0)
                            .suffix(tr!(" min")),
                    );
                    ui.label(
                        RichText::new(tr!("wachten als je het plan eerder start; langer: niet starten"))
                            .size(12.0)
                            .color(p.muted),
                    );
                });
            });
    });
}

/// Een tijdstip: een moment van de zon of een kloktijd, met minuten ervoor of erna.
fn time_point(ui: &mut Ui, id: &str, tp: &mut TimePoint) {
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(id)
            .width(190.0)
            .selected_text(tp.reference.label())
            .show_ui(ui, |ui| {
                for r in TimeRef::ALL {
                    if ui
                        .selectable_value(&mut tp.reference, r, r.label())
                        .changed()
                        && r == TimeRef::Clock
                        && tp.clock.is_none()
                    {
                        tp.clock = Some("22:00".into());
                    }
                }
            });
        if tp.reference == TimeRef::Clock {
            let mut c = tp.clock.clone().unwrap_or_default();
            let ok = nachtwacht_imaging::night::parse_hm(&c).is_some();
            let r = ui.add(
                egui::TextEdit::singleline(&mut c)
                    .desired_width(54.0)
                    .hint_text("UU:MM")
                    .text_color_opt((!ok).then_some(Color32::from_rgb(0xe5, 0xa9, 0x3c))),
            );
            if r.changed() {
                tp.clock = Some(c);
            }
        }
        ui.add(
            egui::DragValue::new(&mut tp.offset_min)
                .range(-600.0..=600.0)
                .speed(1.0)
                .custom_formatter(|v, _| {
                    if v.abs() < 0.5 {
                        tr!("± 0 min").to_string()
                    } else {
                        format!("{v:+.0} min")
                    }
                })
                .custom_parser(|s| {
                    s.trim()
                        .trim_end_matches("min")
                        .trim()
                        .trim_start_matches('±')
                        .trim()
                        .parse::<f64>()
                        .ok()
                }),
        )
        .on_hover_text(tr!("Minuten erna (negatief: ervoor)"));
    });
}

// ───────────────────────────── Doelblokken ─────────────────────────────

/// Kleine melding in een doelkaart: zelfde kleuren als `notice`, maar compacter
/// (minder rand en kleinere tekst), zodat een kaart met meerdere punten rustig blijft.
pub fn compact_notice(ui: &mut Ui, p: &Palette, error: bool, text: &str) {
    let (col, icon) = if error {
        (p.critical, Icon::Error)
    } else {
        (p.warning, Icon::Warning)
    };
    egui::Frame::new()
        .fill(col.gamma_multiply(0.08))
        .stroke(egui::Stroke::new(1.0, col.gamma_multiply(0.35)))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                crate::icons::icon(ui, icon, 13.0, col);
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.ink)).wrap());
            });
        });
    ui.add_space(2.0);
}

#[derive(Clone, Copy)]
enum BlockAction {
    Up(usize),
    Down(usize),
    Duplicate(usize),
    AskDelete(usize),
    Delete(usize),
    CancelDelete,
}

fn blocks(ui: &mut Ui, p: &Palette, sh: &mut Shared, equip: &Equipment) {
    // de voorgestelde volgorde komt uit de controle (werkthread)
    let suggestion = sh
        .seq
        .analysis
        .as_ref()
        .filter(|a| a.plan == sh.seq.plan)
        .map(|a| a.order.clone())
        .filter(|o| o.iter().enumerate().any(|(i, k)| i != *k));
    ui.horizontal(|ui| {
        section(ui, p, tr!("Doelen, in volgorde"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary(ui, p, tr!("Doel toevoegen")).clicked() {
                sh.seq.picker = Some(usize::MAX);
                sh.seq.query.clear();
            }
            let tip = match &suggestion {
                Some(o) => tr!(
                    "Eerst wat het eerst ondergaat: {a}",
                    a = o
                        .iter()
                        .map(|&i| sh.seq.plan.blocks[i].target.name.clone())
                        .collect::<Vec<_>>()
                        .join(" → ")
                ),
                None => {
                    tr!("De volgorde is al zo dat wat het eerst ondergaat, eerst gaat.").to_string()
                }
            };
            if ui
                .add_enabled(
                    suggestion.is_some(),
                    egui::Button::new(tr!("Voorgestelde volgorde")),
                )
                .on_hover_text(&tip)
                .on_disabled_hover_text(&tip)
                .clicked()
            {
                if let Some(o) = &suggestion {
                    let old = sh.seq.plan.blocks.clone();
                    sh.seq.plan.blocks = o.iter().map(|&i| old[i].clone()).collect();
                    sh.seq.message = Some((tr!("Volgorde aangepast.").to_string(), false));
                }
            }
        });
    });
    ui.add_space(4.0);
    if sh.seq.plan.blocks.is_empty() {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(tr!(
                    "Nog geen doelen. Kies er een uit Doelen, de zoekcatalogus, een kadrering of met coördinaten."
                ))
                .color(p.muted),
            );
        });
        return;
    }
    let n = sh.seq.plan.blocks.len();
    let mut action: Option<BlockAction> = None;
    let def_min = sh.seq.plan.options.min_altitude_deg;
    let dither_default = sh.devices.guide.settings.dither_every;
    for i in 0..n {
        let issues: Vec<(nachtwacht_sequence::IssueLevel, String)> = sh
            .seq
            .analysis
            .as_ref()
            .filter(|a| a.plan == sh.seq.plan)
            .map(|a| {
                a.report
                    .issues
                    .iter()
                    .filter(|x| {
                        x.block == Some(i) && x.level > nachtwacht_sequence::IssueLevel::Info
                    })
                    .map(|x| (x.level, x.text.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let confirm = sh.seq.confirm_block == Some(i);
        let mut pick = false;
        let b = &mut sh.seq.plan.blocks[i];
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // nummer
                let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
                ui.painter().circle_filled(
                    r.center(),
                    11.0,
                    if b.enabled { p.accent_soft } else { p.surface2 },
                );
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    format!("{}", i + 1),
                    egui::FontId::monospace(12.0),
                    if b.enabled { p.ink } else { p.faint },
                );
                ui.add_space(4.0);
                let name = if b.target.name.is_empty() {
                    tr!("(geen doel)").to_string()
                } else {
                    b.target.name.clone()
                };
                ui.label(
                    RichText::new(name)
                        .size(15.0)
                        .family(crate::theme::semibold())
                        .color(if b.enabled { p.ink } else { p.muted }),
                );
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        ra_fmt(b.target.ra_h),
                        fmt_dec(b.target.dec_deg)
                    ))
                    .size(11.5)
                    .family(egui::FontFamily::Monospace)
                    .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if confirm {
                        if danger(ui, p, tr!("Verwijderen")).clicked() {
                            action = Some(BlockAction::Delete(i));
                        }
                        if crate::widgets::compact(ui, tr!("Annuleren")).clicked() {
                            action = Some(BlockAction::CancelDelete);
                        }
                        ui.label(RichText::new(tr!("Dit doel verwijderen?")).color(p.warning));
                        return;
                    }
                    // kleine bediening als icoontjes, elk met een uitleg bij aanwijzen
                    if icon_button(ui, p, Icon::Trash, tr!("Doel verwijderen")).clicked() {
                        action = Some(BlockAction::AskDelete(i));
                    }
                    if icon_button(ui, p, Icon::Copy, tr!("Dupliceren")).clicked() {
                        action = Some(BlockAction::Duplicate(i));
                    }
                    if ui
                        .add_enabled_ui(i + 1 < n, |ui| {
                            icon_button(ui, p, Icon::Down, tr!("Later in de nacht"))
                        })
                        .inner
                        .clicked()
                    {
                        action = Some(BlockAction::Down(i));
                    }
                    if ui
                        .add_enabled_ui(i > 0, |ui| {
                            icon_button(ui, p, Icon::Up, tr!("Eerder in de nacht"))
                        })
                        .inner
                        .clicked()
                    {
                        action = Some(BlockAction::Up(i));
                    }
                    ui.add_space(6.0);
                    check(ui, p, &mut b.enabled, tr!("aan")).on_hover_text(tr!(
                        "Uit: dit doel slaat de sequencer over, zonder het te wissen"
                    ));
                });
            });
            // doel: kadrering, camerahoek, mozaïek
            ui.horizontal_wrapped(|ui| {
                let mut bits: Vec<String> = Vec::new();
                if let Some(f) = &b.target.framing {
                    bits.push(tr!("kadrering {a}", a = f.clone()));
                }
                if let Some(a) = b.target.camera_angle_deg {
                    bits.push(tr!("camerahoek {a}°", a = format!("{a:.0}")));
                }
                if !b.target.panels.is_empty() {
                    bits.push(tr!("mozaïek van {n} panelen", n = b.target.panels.len()));
                }
                if !bits.is_empty() {
                    ui.label(RichText::new(bits.join(" · ")).size(12.0).color(p.muted));
                }
                if crate::widgets::compact(ui, tr!("Ander doel…")).clicked() {
                    pick = true;
                }
            });
            for (lvl, t) in &issues {
                compact_notice(ui, p, *lvl == nachtwacht_sequence::IssueLevel::Error, t);
            }
            ui.add_space(6.0);
            sets_table(ui, p, i, b, equip);
            ui.add_space(6.0);
            ui.separator();
            conditions(ui, p, i, b, def_min);
            options(ui, p, i, b, dither_default);
        });
        if pick {
            sh.seq.picker = Some(i);
            sh.seq.query.clear();
        }
        ui.add_space(8.0);
    }
    match action {
        Some(BlockAction::Up(i)) => sh.seq.plan.blocks.swap(i, i - 1),
        Some(BlockAction::Down(i)) => sh.seq.plan.blocks.swap(i, i + 1),
        Some(BlockAction::Duplicate(i)) => {
            let b = sh.seq.plan.blocks[i].clone();
            sh.seq.plan.blocks.insert(i + 1, b);
        }
        Some(BlockAction::AskDelete(i)) => sh.seq.confirm_block = Some(i),
        Some(BlockAction::Delete(i)) => {
            sh.seq.plan.blocks.remove(i);
            sh.seq.confirm_block = None;
        }
        Some(BlockAction::CancelDelete) => sh.seq.confirm_block = None,
        None => {}
    }
}

pub fn save_label(f: SaveFormat) -> &'static str {
    match f {
        SaveFormat::Fits => tr!("FITS"),
        SaveFormat::Raw => tr!("CR2"),
        SaveFormat::Both => tr!("FITS + CR2"),
    }
}

const ISOS: [u32; 8] = [100, 200, 400, 800, 1600, 3200, 6400, 12800];

fn sets_table(ui: &mut Ui, p: &Palette, bi: usize, b: &mut TargetBlock, equip: &Equipment) {
    let fields = b.target.fields().len() as f64;
    let mut remove: Option<usize> = None;
    let gain_mode = !equip.dslr || b.sets.iter().any(|s| s.gain.is_some() && s.iso.is_none());
    egui::Grid::new(("seq-sets", bi))
        .num_columns(8)
        .spacing([10.0, 4.0])
        .min_col_width(0.0)
        .show(ui, |ui| {
            let head = |ui: &mut Ui, t: &str| {
                ui.label(
                    RichText::new(t.to_uppercase())
                        .size(10.0)
                        .family(egui::FontFamily::Monospace)
                        .color(p.faint),
                );
            };
            head(ui, "");
            head(ui, tr!("Soort"));
            head(ui, tr!("Belichting"));
            head(ui, if gain_mode { tr!("Gain") } else { tr!("ISO") });
            head(ui, tr!("Aantal"));
            head(ui, tr!("Opslaan"));
            head(ui, tr!("Totaal"));
            head(ui, "");
            ui.end_row();
            for (si, s) in b.sets.iter_mut().enumerate() {
                check(ui, p, &mut s.enabled, "");
                egui::ComboBox::from_id_salt(("seq-soort", bi, si))
                    .width(70.0)
                    .selected_text(s.kind.label())
                    .show_ui(ui, |ui| {
                        for k in FrameKind::ALL {
                            ui.selectable_value(&mut s.kind, k, k.label());
                        }
                    });
                if s.kind == FrameKind::Flat && s.auto_exposure {
                    ui.label(RichText::new(tr!("automatisch")).color(p.muted))
                        .on_hover_text(tr!(
                            "De flats-assistent zoekt de belichting tot de pixels ongeveer half vol zijn."
                        ));
                } else {
                    ui.add(
                        egui::DragValue::new(&mut s.exposure_s)
                            .range(0.0..=3600.0)
                            .speed(1.0)
                            .max_decimals(3)
                            .suffix(" s"),
                    );
                }
                if gain_mode {
                    let mut g = s.gain.unwrap_or(0);
                    if ui
                        .add(egui::DragValue::new(&mut g).range(0..=1000))
                        .changed()
                    {
                        s.gain = Some(g);
                        s.iso = None;
                    }
                } else {
                    let label = s
                        .iso
                        .map(|i| format!("ISO {i}"))
                        .unwrap_or_else(|| tr!("camera").to_string());
                    egui::ComboBox::from_id_salt(("seq-iso", bi, si))
                        .width(84.0)
                        .selected_text(label)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut s.iso, None, tr!("zoals de camera"));
                            for v in ISOS {
                                ui.selectable_value(&mut s.iso, Some(v), format!("ISO {v}"));
                            }
                        });
                }
                ui.add(egui::DragValue::new(&mut s.count).range(0..=9999));
                egui::ComboBox::from_id_salt(("seq-opslaan", bi, si))
                    .width(92.0)
                    .selected_text(save_label(s.save))
                    .show_ui(ui, |ui| {
                        for f in [SaveFormat::Both, SaveFormat::Fits, SaveFormat::Raw] {
                            ui.selectable_value(&mut s.save, f, save_label(f))
                                .on_hover_text(save_tip(f));
                        }
                    })
                    .response
                    .on_hover_text(save_tip(s.save));
                let total = if s.kind == FrameKind::Bias {
                    format!("{}", s.count as f64 * fields)
                } else {
                    dur(s.exposure_s * s.count as f64 * fields)
                };
                ui.label(
                    RichText::new(total)
                        .size(12.0)
                        .family(egui::FontFamily::Monospace)
                        .color(p.muted),
                );
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let more = icon_button(ui, p, Icon::More, tr!("Binning, filter en de mapnaam"));
                    // blijft open tijdens het typen; sluit bij een klik ernaast
                    egui::Popup::menu(&more)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                        .show(|ui| {
                        ui.set_min_width(220.0);
                        ui.horizontal(|ui| {
                            ui.label(tr!("Binning"));
                            ui.add(egui::DragValue::new(&mut s.bin).range(1..=4));
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr!("Filter"));
                            let mut f = s.filter.clone().unwrap_or_default();
                            if ui
                                .add(egui::TextEdit::singleline(&mut f).desired_width(90.0))
                                .on_hover_text(tr!("Met een filterwiel draait de sequencer dit filter voor de camera en stelt hij de focus bij; zonder wiel gaat alleen de naam de header in."))
                                .changed()
                            {
                                s.filter = Some(f).filter(|x| !x.trim().is_empty());
                            }
                            // de filters van het verbonden wiel om uit te kiezen
                            if !equip.filter_names.is_empty() {
                                egui::ComboBox::from_id_salt(("set-filter", bi, si))
                                    .selected_text(tr!("kies"))
                                    .width(60.0)
                                    .show_ui(ui, |ui| {
                                        for n in &equip.filter_names {
                                            if ui.selectable_label(false, n).clicked() {
                                                s.filter = Some(n.clone());
                                            }
                                        }
                                    });
                            }
                        });
                        if gain_mode {
                            ui.horizontal(|ui| {
                                ui.label(tr!("Offset"));
                                let mut o = s.offset.unwrap_or(0);
                                if ui
                                    .add(egui::DragValue::new(&mut o).range(0..=1000))
                                    .changed()
                                {
                                    s.offset = Some(o);
                                }
                            });
                        }
                        if s.kind == FrameKind::Flat {
                            ui.checkbox(
                                &mut s.auto_exposure,
                                tr!("Belichting automatisch zoeken (flats-assistent)"),
                            )
                            .on_hover_text(tr!(
                                "Aan: de sequencer zoekt zelf de belichting voor ongeveer 45% vulling. Uit: de vaste belichting hierboven, zoals vroeger."
                            ));
                        }
                        ui.label(
                            RichText::new(tr!("Map: {a}", a = s.label()))
                                .size(11.5)
                                .family(egui::FontFamily::Monospace),
                        );
                    });
                    if icon_button(ui, p, Icon::Close, tr!("Set verwijderen")).clicked() {
                        remove = Some(si);
                    }
                });
                ui.end_row();
            }
        });
    if let Some(si) = remove {
        b.sets.remove(si);
    }
    ui.horizontal(|ui| {
        if crate::widgets::compact(ui, tr!("+ Opnameset")).clicked() {
            let s = b.sets.last().cloned().unwrap_or_else(|| new_set(equip));
            b.sets.push(s);
        }
        let lights: f64 = b
            .sets
            .iter()
            .filter(|s| s.enabled && s.kind == FrameKind::Light)
            .map(|s| s.exposure_s * s.count as f64)
            .sum::<f64>()
            * fields;
        let n = b.lights_per_loop();
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(if b.options.repeat {
                    tr!(
                        "per ronde {n} lights · {d}, herhaald tot een stopvoorwaarde",
                        n = n,
                        d = dur(lights)
                    )
                } else {
                    tr!("{n} lights · {d}", n = n, d = dur(lights))
                })
                .size(12.0)
                .color(p.muted),
            );
        });
    });
}

fn save_tip(f: SaveFormat) -> &'static str {
    match f {
        SaveFormat::Both => tr!(
            "FITS met het doel erin (voor de verwerking) en het originele CR2 in de submap .origineel"
        ),
        SaveFormat::Fits => tr!("Alleen een 16-bit FITS met het doel, de soort en de positie"),
        SaveFormat::Raw => tr!(
            "Alleen het originele CR2 (kleiner). Er staat geen doel in: met meer doelen houdt de verwerking ze niet uit elkaar"
        ),
    }
}

// ───────────────────────────── Voorwaarden ─────────────────────────────

/// Korte tekst van de voorwaarden ("hoogte ≥ 30° · maan ≥ 40° weg").
pub fn cond_summary(c: &Conditions, def_min: f64, is_stop: bool) -> String {
    let mut v: Vec<String> = Vec::new();
    if let Some(t) = &c.after {
        v.push(tr!("vanaf {a}", a = t.describe()));
    }
    if let Some(t) = &c.until {
        v.push(tr!("tot {a}", a = t.describe()));
    }
    if !is_stop || c.min_altitude_deg.is_some() {
        v.push(tr!(
            "hoogte ≥ {a}°",
            a = format!("{:.0}", c.min_altitude_deg.unwrap_or(def_min))
        ));
    }
    if c.above_horizon && !is_stop {
        v.push(tr!("boven de balkonhorizon").to_string());
    }
    if let Some(h) = c.hour_angle {
        v.push(tr!(
            "uurhoek {a} tot {b} u",
            a = format!("{:+.1}", h.from_h),
            b = format!("{:+.1}", h.to_h)
        ));
    }
    match &c.moon {
        Some(MoonRule::Down) => v.push(tr!("maan onder").to_string()),
        Some(MoonRule::Up) => v.push(tr!("maan op").to_string()),
        Some(MoonRule::MinSeparation { min_deg }) => {
            v.push(tr!("maan ≥ {a}° weg", a = format!("{min_deg:.0}")))
        }
        None => {}
    }
    if let Some(n) = c.max_loops {
        v.push(tr!("{n} ronde(s)", n = n));
    }
    if let Some(m) = c.max_integration_min {
        v.push(tr!("{a} integratie", a = dur(m * 60.0)));
    }
    if let Some(h) = c.project_hours {
        v.push(tr!("tot {a} uur over alle nachten", a = format!("{h:.1}")));
    }
    if c.until_next_target {
        v.push(tr!("tot het volgende doel kan").to_string());
    }
    if v.is_empty() {
        if is_stop {
            tr!("tot de sets klaar zijn of het doel te laag staat").to_string()
        } else {
            tr!("zodra het donker is").to_string()
        }
    } else {
        v.join(" · ")
    }
}

fn conditions(ui: &mut Ui, p: &Palette, bi: usize, b: &mut TargetBlock, def_min: f64) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Start")).size(12.0).color(p.faint));
        ui.label(
            RichText::new(cond_summary(&b.start, def_min, false))
                .size(12.5)
                .color(p.ink),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Stop")).size(12.0).color(p.faint));
        ui.label(
            RichText::new(cond_summary(&b.stop, def_min, true))
                .size(12.5)
                .color(p.ink),
        );
    });
    egui::CollapsingHeader::new(RichText::new(tr!("Voorwaarden aanpassen")).size(12.5))
        .id_salt(("seq-voorwaarden", bi))
        .show(ui, |ui| {
            ui.columns(2, |cols| {
                cols[0].label(
                    RichText::new(tr!("Start: alles moet gelden"))
                        .strong()
                        .size(12.5),
                );
                cond_editor(&mut cols[0], p, ("start", bi), &mut b.start, def_min, false);
                cols[1].label(
                    RichText::new(tr!("Stop: zodra één niet meer geldt"))
                        .strong()
                        .size(12.5),
                );
                cond_editor(&mut cols[1], p, ("stop", bi), &mut b.stop, def_min, true);
            });
        });
}

fn cond_editor(
    ui: &mut Ui,
    p: &Palette,
    id: (&str, usize),
    c: &mut Conditions,
    def_min: f64,
    is_stop: bool,
) {
    egui::Grid::new(("seq-cond", id.0, id.1))
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            opt_time(ui, p, (id.0, id.1, 0), tr!("Vanaf"), &mut c.after);
            ui.end_row();
            opt_time(ui, p, (id.0, id.1, 1), tr!("Tot"), &mut c.until);
            ui.end_row();
            let mut on = c.min_altitude_deg.is_some();
            if check(ui, p, &mut on, tr!("Hoogte ≥")).changed() {
                c.min_altitude_deg = on.then_some(def_min);
            }
            match c.min_altitude_deg.as_mut() {
                Some(v) => {
                    ui.add(egui::DragValue::new(v).range(0.0..=89.0).suffix("°"));
                }
                None => {
                    ui.label(
                        RichText::new(tr!("{a}° (plan)", a = format!("{def_min:.0}")))
                            .size(12.0)
                            .color(p.faint),
                    );
                }
            }
            ui.end_row();
            check(ui, p, &mut c.above_horizon, tr!("Boven de balkonhorizon"));
            ui.label("");
            ui.end_row();
            let mut on = c.hour_angle.is_some();
            if check(ui, p, &mut on, tr!("Uurhoek"))
                .on_hover_text(tr!(
                    "Uren van de meridiaan; negatief = nog oost (voor de meridiaan)"
                ))
                .changed()
            {
                c.hour_angle = on.then_some(HourAngleWindow {
                    from_h: -4.0,
                    to_h: 4.0,
                });
            }
            if let Some(h) = c.hour_angle.as_mut() {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut h.from_h)
                            .range(-12.0..=12.0)
                            .speed(0.1)
                            .suffix(" u"),
                    );
                    ui.label(tr!("tot"));
                    ui.add(
                        egui::DragValue::new(&mut h.to_h)
                            .range(-12.0..=12.0)
                            .speed(0.1)
                            .suffix(" u"),
                    );
                });
            } else {
                ui.label("");
            }
            ui.end_row();
            ui.label(tr!("Maan"));
            ui.horizontal(|ui| {
                let label = match &c.moon {
                    None => tr!("maakt niet uit"),
                    Some(MoonRule::Down) => tr!("onder de horizon"),
                    Some(MoonRule::Up) => tr!("boven de horizon"),
                    Some(MoonRule::MinSeparation { .. }) => tr!("op afstand"),
                };
                egui::ComboBox::from_id_salt(("seq-maan", id.0, id.1))
                    .width(130.0)
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.moon, None, tr!("maakt niet uit"));
                        ui.selectable_value(
                            &mut c.moon,
                            Some(MoonRule::Down),
                            tr!("onder de horizon"),
                        );
                        ui.selectable_value(
                            &mut c.moon,
                            Some(MoonRule::Up),
                            tr!("boven de horizon"),
                        );
                        let far = matches!(c.moon, Some(MoonRule::MinSeparation { .. }));
                        if ui.selectable_label(far, tr!("op afstand")).clicked() && !far {
                            c.moon = Some(MoonRule::MinSeparation { min_deg: 40.0 });
                        }
                    });
                if let Some(MoonRule::MinSeparation { min_deg }) = c.moon.as_mut() {
                    ui.add(egui::DragValue::new(min_deg).range(0.0..=180.0).suffix("°"));
                }
            });
            ui.end_row();
            if is_stop {
                let mut on = c.max_loops.is_some();
                if check(ui, p, &mut on, tr!("Rondes")).changed() {
                    c.max_loops = on.then_some(1);
                }
                if let Some(v) = c.max_loops.as_mut() {
                    ui.add(egui::DragValue::new(v).range(1..=999));
                } else {
                    ui.label("");
                }
                ui.end_row();
                let mut on = c.max_integration_min.is_some();
                if check(ui, p, &mut on, tr!("Integratie")).changed() {
                    c.max_integration_min = on.then_some(120.0);
                }
                if let Some(v) = c.max_integration_min.as_mut() {
                    ui.add(
                        egui::DragValue::new(v)
                            .range(1.0..=1440.0)
                            .suffix(tr!(" min")),
                    );
                } else {
                    ui.label("");
                }
                ui.end_row();
                let mut on = c.project_hours.is_some();
                if check(ui, p, &mut on, tr!("Totaal over alle nachten"))
                    .on_hover_text(tr!(
                        "Stoppen zodra dit doel over alle nachten samen zoveel uur belichting heeft. De lights van eerdere nachten in de uitvoermap tellen mee; is het totaal al gehaald, dan wordt het blok overgeslagen."
                    ))
                    .changed()
                {
                    c.project_hours = on.then_some(10.0);
                }
                if let Some(v) = c.project_hours.as_mut() {
                    ui.add(
                        egui::DragValue::new(v)
                            .range(0.5..=500.0)
                            .speed(0.5)
                            .suffix(tr!(" uur")),
                    );
                } else {
                    ui.label("");
                }
                ui.end_row();
                check(
                    ui,
                    p,
                    &mut c.until_next_target,
                    tr!("Tot het volgende doel kan"),
                );
                ui.label("");
                ui.end_row();
            }
        });
}

fn opt_time(
    ui: &mut Ui,
    p: &Palette,
    id: (&str, usize, u8),
    label: &str,
    t: &mut Option<TimePoint>,
) {
    let mut on = t.is_some();
    if check(ui, p, &mut on, label).changed() {
        *t = on.then(|| TimePoint::clock(if id.2 == 0 { "22:00" } else { "02:00" }));
    }
    match t.as_mut() {
        Some(tp) => time_point(ui, &format!("seq-t-{}-{}-{}", id.0, id.1, id.2), tp),
        None => {
            ui.label("");
        }
    }
}

// ───────────────────────────── Opties per doel ─────────────────────────────

fn options_summary(o: &TargetOptions, dither_default: u32) -> String {
    let mut v: Vec<String> = Vec::new();
    let on: Vec<&str> = [
        (o.slew, tr!("richten")),
        (o.centre, tr!("centreren")),
        (o.guide, tr!("geleiden")),
    ]
    .into_iter()
    .filter(|x| x.0)
    .map(|x| x.1)
    .collect();
    if !on.is_empty() {
        v.push(on.join(", "));
    }
    v.push(match o.dither_every {
        None if dither_default == 0 => tr!("niet ditheren (Apparatuur)").to_string(),
        None => tr!("dither elke {n} (Apparatuur)", n = dither_default),
        Some(0) => tr!("niet ditheren").to_string(),
        Some(n) => tr!("dither elke {n}", n = n),
    });
    if o.recentre_after_flip {
        v.push(tr!("na de flip centreren").to_string());
    }
    if let Some(d) = o.drift {
        v.push(tr!("drift elke {n}", n = d.every_frames));
    }
    if o.order == SetOrder::Rotate {
        v.push(tr!("sets om de beurt").to_string());
    }
    if o.repeat {
        v.push(tr!("herhalen").to_string());
    }
    v.join(" · ")
}

fn options(ui: &mut Ui, p: &Palette, bi: usize, b: &mut TargetBlock, dither_default: u32) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Opties")).size(12.0).color(p.faint));
        ui.label(
            RichText::new(options_summary(&b.options, dither_default))
                .size(12.5)
                .color(p.ink),
        );
    });
    let o = &mut b.options;
    egui::CollapsingHeader::new(RichText::new(tr!("Opties aanpassen")).size(12.5))
        .id_salt(("seq-opties", bi))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                check(ui, p, &mut o.slew, tr!("Richten"));
                check(ui, p, &mut o.centre, tr!("Centreren (plate solving)"));
                check(ui, p, &mut o.guide, tr!("Geleiden (PHD2)"));
            });
            egui::Grid::new(("seq-opt", bi))
                .num_columns(2)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    ui.label(tr!("Ditheren"));
                    ui.horizontal(|ui| {
                        let mode = match o.dither_every {
                            None => 0,
                            Some(0) => 2,
                            Some(_) => 1,
                        };
                        let mut m = mode;
                        egui::ComboBox::from_id_salt(("seq-dither", bi))
                            .width(190.0)
                            .selected_text(match m {
                                0 => tr!("zoals bij Apparatuur ({n})", n = dither_default),
                                1 => tr!("eigen aantal").to_string(),
                                _ => tr!("nooit").to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut m, 0, tr!("zoals bij Apparatuur ({n})", n = dither_default));
                                ui.selectable_value(&mut m, 1, tr!("eigen aantal"));
                                ui.selectable_value(&mut m, 2, tr!("nooit"));
                            });
                        if m != mode {
                            o.dither_every = match m {
                                0 => None,
                                1 => Some(dither_default.max(1)),
                                _ => Some(0),
                            };
                        }
                        if let Some(n) = o.dither_every.as_mut().filter(|n| **n > 0) {
                            ui.label(tr!("elke"));
                            ui.add(egui::DragValue::new(n).range(1..=50));
                            ui.label(tr!("lights"));
                        }
                    });
                    ui.end_row();
                    ui.label(tr!("Meridian flip"));
                    check(ui, p, &mut o.recentre_after_flip, tr!("daarna opnieuw centreren"));
                    ui.end_row();
                    ui.label(tr!("Drift"));
                    ui.horizontal(|ui| {
                        let mut on = o.drift.is_some();
                        if check(ui, p, &mut on, tr!("controleren"))
                            .on_hover_text(tr!("Plate solve van de laatste opname; opnieuw centreren als het doel te ver verschoven is"))
                            .changed()
                        {
                            o.drift = on.then_some(DriftCheck {
                                every_frames: 10,
                                max_arcsec: 60.0,
                            });
                        }
                        if let Some(d) = o.drift.as_mut() {
                            ui.label(tr!("elke"));
                            ui.add(egui::DragValue::new(&mut d.every_frames).range(1..=500));
                            ui.label(tr!("opnames, verder dan"));
                            ui.add(egui::DragValue::new(&mut d.max_arcsec).range(5.0..=3600.0).suffix("″"));
                        }
                    });
                    ui.end_row();
                    ui.label(tr!("Slechte opnames"));
                    ui.horizontal(|ui| {
                        check(ui, p, &mut o.retake_bad_frames, tr!("overdoen"))
                            .on_hover_text(tr!("Geleiden weggevallen of niet tot rust: opnieuw. De slechte gaat naar .afgekeurd"));
                        ui.label(tr!("hoogstens"));
                        ui.add(egui::DragValue::new(&mut o.max_retakes).range(0..=100));
                        ui.label(tr!("per doel"));
                    });
                    ui.end_row();
                    ui.label(tr!("Volgorde"));
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut o.order, SetOrder::Sequential, tr!("set na set"));
                        ui.radio_value(&mut o.order, SetOrder::Rotate, tr!("om de beurt (HDR, filters)"));
                    });
                    ui.end_row();
                    ui.label(tr!("Herhalen"));
                    check(ui, p, &mut o.repeat, tr!("de sets blijven rondgaan tot een stopvoorwaarde"));
                    ui.end_row();
                });
        });
}

// ───────────────────────────── Eindacties ─────────────────────────────

fn end_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let e: &mut EndActions = &mut sh.seq.plan.end;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Einde van de nacht"));
        ui.label(
            RichText::new(tr!(
                "Geleiden stoppen en parkeren gebeuren ook na afbreken. Darks, verwerken en de melding hoogstens één keer per nacht."
            ))
            .size(11.5)
            .color(p.faint),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            check(ui, p, &mut e.stop_guiding, tr!("Geleiden stoppen"));
            ui.add_space(8.0);
            check(ui, p, &mut e.park, tr!("Montering parkeren"));
            ui.add_space(8.0);
            ui.label(tr!("Camera"));
            egui::ComboBox::from_id_salt("seq-camera-eind")
                .width(150.0)
                .selected_text(match e.camera {
                    CameraEnd::Nothing => tr!("niets (DSLR)"),
                    CameraEnd::WarmUp => tr!("koeling uit"),
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut e.camera, CameraEnd::Nothing, tr!("niets (DSLR)"));
                    ui.selectable_value(&mut e.camera, CameraEnd::WarmUp, tr!("koeling uit"));
                });
        });
        ui.add_space(4.0);
        let mut darks = e.darks.is_some();
        if check(ui, p, &mut darks, tr!("Darks maken, bij dezelfde temperatuur als de lights"))
            .changed()
        {
            e.darks = darks.then(DarkSession::default);
        }
        if let Some(d) = e.darks.as_mut() {
            ui.indent("seq-darks", |ui| {
                ui.horizontal_wrapped(|ui| {
                    check(ui, p, &mut d.match_lights, tr!("per belichting en ISO van vannacht"));
                    ui.add(egui::DragValue::new(&mut d.per_combination).range(0..=200));
                    ui.label(tr!("darks"));
                    ui.add_space(8.0);
                    ui.label(tr!("bias per ISO"));
                    ui.add(egui::DragValue::new(&mut d.bias).range(0..=200));
                });
                ui.horizontal_wrapped(|ui| {
                    check(ui, p, &mut d.prompt_cover, tr!("eerst vragen om de telescoop af te dekken"));
                    ui.add_space(8.0);
                    ui.label(tr!("onbemand"));
                    egui::ComboBox::from_id_salt("seq-darks-onbemand")
                        .width(120.0)
                        .selected_text(match d.unattended {
                            UnattendedDarks::Skip => tr!("overslaan"),
                            UnattendedDarks::TakeAnyway => tr!("toch maken"),
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut d.unattended, UnattendedDarks::Skip, tr!("overslaan"));
                            ui.selectable_value(&mut d.unattended, UnattendedDarks::TakeAnyway, tr!("toch maken"));
                        })
                        .response
                        .on_hover_text(tr!("Overslaan is veilig: darks met licht erin zijn erger dan geen darks"));
                    ui.label(tr!("antwoord binnen"));
                    ui.add(egui::DragValue::new(&mut d.max_wait_min).range(1.0..=240.0).suffix(tr!(" min")));
                });
            });
        }
        check(
            ui,
            p,
            &mut e.process,
            tr!("Automatisch verwerken zoals op het tabblad Automatisch (per doel stapelen, afwerken, mailen)"),
        );
        check(ui, p, &mut e.notify_mail, tr!("Een korte mail met hoe de nacht ging"));
    });
}

// ───────────────────────────── Algemene opties ─────────────────────────────

fn safety_combo(ui: &mut Ui, id: &str, a: &mut SafetyAction) {
    let label = |a: SafetyAction| match a {
        SafetyAction::Warn => tr!("alleen melden"),
        SafetyAction::Pause => tr!("pauzeren"),
        SafetyAction::Abort => tr!("stoppen en parkeren"),
    };
    egui::ComboBox::from_id_salt(id)
        .width(150.0)
        .selected_text(label(*a))
        .show_ui(ui, |ui| {
            for x in [SafetyAction::Warn, SafetyAction::Pause, SafetyAction::Abort] {
                ui.selectable_value(a, x, label(x));
            }
        });
}

fn options_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let o = &mut sh.seq.plan.options;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Opties van het plan"));
        let fl = &o.flip;
        ui.label(
            RichText::new(tr!(
                "Minimale hoogte {a}° · flip {b} min na de meridiaan (grens montering {c} min) · bij weinig schijfruimte, lege accu of verlies van een apparaat: stoppen en parkeren",
                a = format!("{:.0}", o.min_altitude_deg),
                b = format!("{:.0}", fl.minutes_past),
                c = format!("{:.0}", fl.mount_limit_min)
            ))
            .size(12.0)
            .color(p.muted),
        );
        egui::CollapsingHeader::new(RichText::new(tr!("Algemeen")).size(12.5))
            .id_salt("seq-alg")
            .show(ui, |ui| {
                egui::Grid::new("seq-alg-grid")
                    .num_columns(2)
                    .spacing([10.0, 5.0])
                    .show(ui, |ui| {
                        ui.label(tr!("Uitvoermap"));
                        ui.horizontal(|ui| {
                            let mut d = o.output_dir.clone().unwrap_or_default();
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut d)
                                    .hint_text(tr!("leeg = de map van Automatisch"))
                                    .desired_width(300.0),
                            );
                            let mut changed = r.changed();
                            if normal(ui, p, tr!("Bladeren…")).clicked() {
                                if let Some(f) = crate::files::pick_folder(&d) {
                                    d = f;
                                    changed = true;
                                }
                            }
                            if changed {
                                o.output_dir = Some(crate::files::clean(&d)).filter(|x| !x.is_empty());
                            }
                        });
                        ui.end_row();
                        ui.label(tr!("Minimale hoogte"));
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut o.min_altitude_deg).range(0.0..=80.0).suffix("°"));
                            ui.label(RichText::new(tr!("voor doelen zonder eigen grens; de veiligheidsgrens van Apparatuur geldt altijd")).size(12.0).color(p.muted));
                        });
                        ui.end_row();
                        ui.label(tr!("Max. RMS geleiden"));
                        ui.horizontal(|ui| {
                            let mut on = o.max_rms_arcsec.is_some();
                            if check(ui, p, &mut on, "").changed() {
                                o.max_rms_arcsec = on.then_some(2.0);
                            }
                            if let Some(v) = o.max_rms_arcsec.as_mut() {
                                ui.add(egui::DragValue::new(v).range(0.1..=10.0).speed(0.05).suffix("″"));
                            }
                            ui.label(RichText::new(tr!("daarboven telt een opname als slecht geleid")).size(12.0).color(p.muted));
                        });
                        ui.end_row();
                        ui.label(tr!("Wolken"));
                        ui.horizontal(|ui| {
                            let c = &mut o.clouds;
                            check(ui, p, &mut c.enabled, tr!("wachten bij bewolking"));
                            if c.enabled {
                                let mut pct = (c.star_fraction * 100.0).round();
                                ui.label(RichText::new(tr!("onder")).size(12.0).color(p.muted));
                                if ui.add(egui::DragValue::new(&mut pct).range(10.0..=80.0).speed(1.0).suffix(tr!("% van de sterren"))).changed() {
                                    c.star_fraction = pct / 100.0;
                                }
                            }
                        })
                        .response
                        .on_hover_text(tr!("Zakt het aantal sterren in een opname ver onder wat gewoon is voor dit doel, dan telt die opname niet mee (hij gaat naar .afgekeurd) en wacht de sequencer. Om de zoveel seconden volgt een proefopname; zodra er weer sterren zijn gaat de nacht vanzelf verder. Werkt vanaf de vierde opname van een set."));
                        ui.end_row();
                        ui.label("");
                        ui.horizontal(|ui| {
                            let c = &mut o.clouds;
                            if c.enabled {
                                ui.label(RichText::new(tr!("proef elke")).size(12.0).color(p.muted));
                                ui.add(egui::DragValue::new(&mut c.probe_every_s).range(30.0..=900.0).speed(5.0).suffix(" s"));
                                let mut on = c.give_up_min.is_some();
                                if check(ui, p, &mut on, tr!("doel opgeven na")).changed() {
                                    c.give_up_min = on.then_some(60.0);
                                }
                                if let Some(v) = c.give_up_min.as_mut() {
                                    ui.add(egui::DragValue::new(v).range(5.0..=600.0).speed(1.0).suffix(tr!(" min")));
                                }
                            }
                        });
                        ui.end_row();
                        ui.label(tr!("Tijdzone"));
                        ui.horizontal(|ui| {
                            let mut on = o.utc_offset_min.is_some();
                            if check(ui, p, &mut on, tr!("vast")).changed() {
                                o.utc_offset_min = on.then_some(60);
                            }
                            if let Some(v) = o.utc_offset_min.as_mut() {
                                ui.label("UTC");
                                ui.add(egui::DragValue::new(v).range(-720..=840).speed(15.0).suffix(tr!(" min")));
                            } else {
                                ui.label(RichText::new(tr!("de klok van deze computer")).size(12.0).color(p.muted));
                            }
                        });
                        ui.end_row();
                        ui.label(tr!("Onbemand"));
                        check(ui, p, &mut o.unattended, tr!("standaard onbemand (vragen worden overgeslagen)"));
                        ui.end_row();
                    });
            });
        egui::CollapsingHeader::new(RichText::new(tr!("Meridian flip")).size(12.5))
            .id_salt("seq-flip")
            .show(ui, |ui| {
                let f = &mut o.flip;
                check(ui, p, &mut f.enabled, tr!("Flippen (Duitse montering)"));
                egui::Grid::new("seq-flip-grid")
                    .num_columns(2)
                    .spacing([10.0, 5.0])
                    .show(ui, |ui| {
                        ui.label(tr!("Flippen na"));
                        ui.add(egui::DragValue::new(&mut f.minutes_past).range(0.0..=60.0).suffix(tr!(" min na de meridiaan")));
                        ui.end_row();
                        ui.label(tr!("Grens montering"));
                        ui.horizontal(|ui| {
                            ui.add(egui::DragValue::new(&mut f.mount_limit_min).range(0.0..=120.0).suffix(tr!(" min")));
                            ui.label(RichText::new(tr!("tot hoever de montering na de meridiaan doorvolgt")).size(12.0).color(p.muted));
                        });
                        ui.end_row();
                        ui.label(tr!("Wachten"));
                        ui.add(egui::DragValue::new(&mut f.max_wait_min).range(0.0..=60.0).suffix(tr!(" min hoogstens, in plaats van een opname af te breken")));
                        ui.end_row();
                        ui.label(tr!("Daarna"));
                        ui.horizontal_wrapped(|ui| {
                            check(ui, p, &mut f.recentre, tr!("centreren"));
                            check(ui, p, &mut f.verify_pier_side, tr!("pierzijde controleren"));
                            check(ui, p, &mut f.phd2_flips_itself, tr!("PHD2 draait de kalibratie zelf om"));
                        });
                        ui.end_row();
                        ui.label(tr!("Uitdempen"));
                        ui.add(egui::DragValue::new(&mut f.settle_s).range(0.0..=120.0).suffix(" s"));
                        ui.end_row();
                        ui.label(tr!("Mislukt"));
                        egui::ComboBox::from_id_salt("seq-flip-mislukt")
                            .width(200.0)
                            .selected_text(match f.on_failure {
                                FlipFailure::ParkAndAbort => tr!("parkeren en stoppen"),
                                FlipFailure::SkipTarget => tr!("doel overslaan"),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut f.on_failure, FlipFailure::ParkAndAbort, tr!("parkeren en stoppen"));
                                ui.selectable_value(&mut f.on_failure, FlipFailure::SkipTarget, tr!("doel overslaan"));
                            });
                        ui.end_row();
                    });
            });
        egui::CollapsingHeader::new(RichText::new(tr!("Scherpstellen")).size(12.5))
            .id_salt("seq-af")
            .default_open(o.autofocus.enabled)
            .show(ui, |ui| autofocus_options(ui, p, &mut o.autofocus));
        egui::CollapsingHeader::new(RichText::new(tr!("Veiligheid")).size(12.5))
            .id_salt("seq-veilig")
            .show(ui, |ui| {
                let s = &mut o.safety;
                egui::Grid::new("seq-veilig-grid")
                    .num_columns(3)
                    .spacing([10.0, 5.0])
                    .show(ui, |ui| {
                        ui.label(tr!("Schijf"));
                        ui.add(egui::DragValue::new(&mut s.min_free_gb).range(0.0..=500.0).suffix(tr!(" GB vrij minstens")));
                        safety_combo(ui, "seq-v-schijf", &mut s.on_disk_low);
                        ui.end_row();
                        ui.label(tr!("Accu camera"));
                        ui.horizontal(|ui| {
                            ui.label(tr!("melden onder"));
                            ui.add(egui::DragValue::new(&mut s.battery_warn_pct).range(0..=100).suffix(" %"));
                            ui.label(tr!("ingrijpen onder"));
                            ui.add(egui::DragValue::new(&mut s.battery_stop_pct).range(0..=100).suffix(" %"));
                        });
                        safety_combo(ui, "seq-v-accu", &mut s.on_battery_low);
                        ui.end_row();
                        ui.label(tr!("Volgen gestopt"));
                        ui.label(RichText::new(tr!("eerst zelf weer aanzetten")).size(12.0).color(p.muted));
                        safety_combo(ui, "seq-v-volgen", &mut s.on_tracking_stopped);
                        ui.end_row();
                        ui.label(tr!("Apparaat kwijt"));
                        ui.add(egui::DragValue::new(&mut s.device_wait_min).range(0.0..=60.0).suffix(tr!(" min wachten")));
                        safety_combo(ui, "seq-v-kwijt", &mut s.on_device_lost);
                        ui.end_row();
                    });
            });
        egui::CollapsingHeader::new(RichText::new(tr!("Als een stap mislukt")).size(12.5))
            .id_salt("seq-fouten")
            .show(ui, |ui| {
                let e = &mut o.errors;
                egui::Grid::new("seq-fouten-grid")
                    .num_columns(3)
                    .spacing([10.0, 4.0])
                    .show(ui, |ui| {
                        for (name, pol) in [
                            (tr!("Richten"), &mut e.slew),
                            (tr!("Centreren"), &mut e.centre),
                            (tr!("Geleiden"), &mut e.guiding),
                            (tr!("Belichten"), &mut e.exposure),
                            (tr!("Opslaan"), &mut e.save),
                            (tr!("Ditheren"), &mut e.dither),
                        ] {
                            ui.label(name);
                            ui.add(egui::DragValue::new(&mut pol.retries).range(0..=10).prefix(tr!("nog ")).suffix(tr!(" keer proberen")));
                            egui::ComboBox::from_id_salt(("seq-fout", name))
                                .width(140.0)
                                .selected_text(pol.then.label())
                                .show_ui(ui, |ui| {
                                    for x in [OnFailure::Continue, OnFailure::SkipTarget, OnFailure::AbortNight] {
                                        ui.selectable_value(&mut pol.then, x, x.label());
                                    }
                                });
                            ui.end_row();
                        }
                    });
            });
    });
}

/// De opties van `scherpstellen`: wanneer de autofocus draait en wat er bij een mislukte run
/// gebeurt. Zonder motorfocuser vraagt de sequentie op die momenten om met de hand scherp te
/// stellen (bemand) of slaat het over (onbemand).
fn autofocus_options(ui: &mut Ui, p: &Palette, a: &mut AutofocusPlan) {
    check(ui, p, &mut a.enabled, tr!("Autofocus tijdens de nacht"));
    ui.label(
        RichText::new(tr!(
            "Met een motorfocuser draait de autofocus vanzelf; zonder motorfocuser vraagt de sequentie om met de hand scherp te stellen (Apparatuur › Scherpstellen)."
        ))
        .size(12.0)
        .color(p.muted),
    );
    ui.add_enabled_ui(a.enabled, |ui| {
        egui::Grid::new("seq-af-grid")
            .num_columns(2)
            .spacing([10.0, 5.0])
            .show(ui, |ui| {
                ui.label(tr!("Wanneer"));
                ui.horizontal_wrapped(|ui| {
                    check(
                        ui,
                        p,
                        &mut a.at_target_start,
                        tr!("bij het begin van elk doel"),
                    );
                    check(ui, p, &mut a.after_flip, tr!("na een meridian flip"));
                });
                ui.end_row();
                ui.label(tr!("Elke"));
                ui.horizontal(|ui| {
                    let mut on = a.every_frames.is_some();
                    if check(ui, p, &mut on, "").changed() {
                        a.every_frames = on.then_some(20);
                    }
                    let mut n = a.every_frames.unwrap_or(20);
                    if ui
                        .add_enabled(
                            on,
                            egui::DragValue::new(&mut n)
                                .range(1..=1000)
                                .suffix(tr!(" lights")),
                        )
                        .changed()
                    {
                        a.every_frames = Some(n);
                    }
                    let mut on = a.every_minutes.is_some();
                    if check(ui, p, &mut on, "").changed() {
                        a.every_minutes = on.then_some(60.0);
                    }
                    let mut m = a.every_minutes.unwrap_or(60.0);
                    if ui
                        .add_enabled(
                            on,
                            egui::DragValue::new(&mut m)
                                .range(5.0..=600.0)
                                .suffix(tr!(" min")),
                        )
                        .changed()
                    {
                        a.every_minutes = Some(m);
                    }
                });
                ui.end_row();
                ui.label(tr!("Temperatuur"));
                ui.horizontal(|ui| {
                    let mut on = a.temp_delta_c.is_some();
                    if check(ui, p, &mut on, tr!("veranderd met")).changed() {
                        a.temp_delta_c = on.then_some(1.0);
                    }
                    let mut v = a.temp_delta_c.unwrap_or(1.0);
                    if ui
                        .add_enabled(
                            on,
                            egui::DragValue::new(&mut v)
                                .range(0.2..=10.0)
                                .speed(0.1)
                                .suffix(" °C"),
                        )
                        .changed()
                    {
                        a.temp_delta_c = Some(v);
                    }
                });
                ui.end_row();
                ui.label(tr!("HFR"));
                ui.horizontal(|ui| {
                    let mut on = a.hfr_rise_pct.is_some();
                    if check(ui, p, &mut on, tr!("gestegen met")).changed() {
                        a.hfr_rise_pct = on.then_some(15.0);
                    }
                    let mut v = a.hfr_rise_pct.unwrap_or(15.0);
                    if ui
                        .add_enabled(
                            on,
                            egui::DragValue::new(&mut v).range(3.0..=100.0).suffix(" %"),
                        )
                        .changed()
                    {
                        a.hfr_rise_pct = Some(v);
                    }
                    ui.label(tr!("mediaan van"));
                    ui.add_enabled(
                        on,
                        egui::DragValue::new(&mut a.hfr_median_of)
                            .range(1..=20)
                            .suffix(tr!(" lights")),
                    );
                });
                ui.end_row();
                ui.label(tr!("Tijdens de run"));
                ui.horizontal(|ui| {
                    check(ui, p, &mut a.pause_guiding, tr!("geleiden pauzeren"));
                });
                ui.end_row();
                ui.label(tr!("Compensatie"));
                ui.horizontal(|ui| {
                    check(
                        ui,
                        p,
                        &mut a.temp_compensation,
                        tr!("tussen opnames bijstellen met de geleerde helling"),
                    );
                });
                ui.end_row();
                ui.label(tr!("Mislukt"));
                egui::ComboBox::from_id_salt("seq-af-mislukt")
                    .width(160.0)
                    .selected_text(a.on_failure.label())
                    .show_ui(ui, |ui| {
                        for x in [
                            OnFailure::Continue,
                            OnFailure::SkipTarget,
                            OnFailure::AbortNight,
                        ] {
                            ui.selectable_value(&mut a.on_failure, x, x.label());
                        }
                    });
                ui.end_row();
                ui.label(tr!("Met de hand"));
                ui.add(
                    egui::DragValue::new(&mut a.manual_wait_min)
                        .range(1.0..=120.0)
                        .suffix(tr!(" min hoogstens wachten op bevestiging")),
                );
                ui.end_row();
            });
    });
}

// ───────────────────────────── Doelkiezer ─────────────────────────────

fn picker(ui: &mut Ui, p: &Palette, sh: &mut Shared, equip: &Equipment) {
    let Some(which) = sh.seq.picker else {
        return;
    };
    let mut chosen: Option<Target> = None;
    let mut close = false;
    egui::Modal::new(egui::Id::unique("seq-doelkiezer")).show(ui.ctx(), |ui| {
        ui.set_width(560.0);
        ui.label(
            RichText::new(if which == usize::MAX {
                tr!("Doel toevoegen")
            } else {
                tr!("Ander doel")
            })
            .size(17.0)
            .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            for (i, t) in [
                tr!("Zoeken"),
                tr!("Vannacht"),
                tr!("Kadreringen"),
                tr!("Coördinaten"),
            ]
            .into_iter()
            .enumerate()
            {
                if segment(ui, p, t, sh.seq.picker_tab == i as u8) {
                    sh.seq.picker_tab = i as u8;
                }
            }
        });
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(340.0)
            .auto_shrink([false, true])
            .show(ui, |ui| match sh.seq.picker_tab {
                0 => {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut sh.seq.query)
                            .hint_text(tr!("M31, NGC 7000, Rozetnevel, Sh2-155 …"))
                            .desired_width(f32::INFINITY),
                    );
                    r.request_focus();
                    let q = sh.seq.query.trim().to_string();
                    if q.len() >= 2 {
                        for f in nachtwacht_core::catalog::search(&q, 12) {
                            let t = &f.target;
                            if target_row(
                                ui,
                                p,
                                &t.label(),
                                nachtwacht_i18n::t_dyn(&t.kind),
                                t.ra_h,
                                t.dec_d,
                            ) {
                                chosen = Some(Target::new(&t.name, t.ra_h, t.dec_d));
                            }
                        }
                    } else {
                        ui.label(RichText::new(tr!("Typ minstens twee letters.")).color(p.muted));
                    }
                }
                1 => {
                    let wanted = sh.settings.night_plan();
                    let mut list: Vec<&nachtwacht_core::astro::TargetPlan> = sh
                        .plans
                        .iter()
                        .filter(|t| wanted.contains(&t.target.name))
                        .collect();
                    let mut best: Vec<&nachtwacht_core::astro::TargetPlan> = sh
                        .plans
                        .iter()
                        .filter(|t| t.usable_hours > 0.5 && !wanted.contains(&t.target.name))
                        .collect();
                    best.sort_by(|a, b| b.usable_hours.total_cmp(&a.usable_hours));
                    if !list.is_empty() {
                        section(ui, p, tr!("In je nachtplan (Doelen)"));
                    }
                    let n = list.len();
                    list.extend(best.into_iter().take(12));
                    for (k, t) in list.into_iter().enumerate() {
                        if k == n {
                            section(ui, p, tr!("Het langst bruikbaar vannacht"));
                        }
                        let sub = tr!(
                            "{h} u bruikbaar, hoogst {a}°",
                            h = format!("{:.1}", t.usable_hours),
                            a = format!("{:.0}", t.max_alt)
                        );
                        if target_row(ui, p, &t.target.label(), &sub, t.target.ra_h, t.target.dec_d) {
                            chosen = Some(Target::new(&t.target.name, t.target.ra_h, t.target.dec_d));
                        }
                    }
                }
                2 => {
                    let names: Vec<String> = sh.settings.data["kadreringen"]
                        .as_object()
                        .map(|o| o.keys().cloned().collect())
                        .unwrap_or_default();
                    if names.is_empty() {
                        ui.label(
                            RichText::new(tr!(
                                "Nog geen kadreringen. Bewaar er een op het tabblad Kadreren (met camerahoek en mozaïek)."
                            ))
                            .color(p.muted),
                        );
                    }
                    for n in names {
                        if let Some(t) = target_from_framing(&sh.settings, &n) {
                            let mut sub = tr!(
                                "camerahoek {a}°",
                                a = format!("{:.0}", t.camera_angle_deg.unwrap_or(0.0))
                            );
                            if !t.panels.is_empty() {
                                sub.push_str(&tr!(" · mozaïek van {n} panelen", n = t.panels.len()));
                            }
                            if target_row(ui, p, &n, &sub, t.ra_h, t.dec_deg) {
                                chosen = Some(t);
                            }
                        }
                    }
                }
                _ => {
                    let (name, ra, dec) = &mut sh.seq.coord;
                    egui::Grid::new("seq-coord")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(tr!("Naam"));
                            ui.add(egui::TextEdit::singleline(name).desired_width(240.0));
                            ui.end_row();
                            ui.label(tr!("RA (J2000)"));
                            ui.add(egui::TextEdit::singleline(ra).hint_text("05 35 17").desired_width(240.0));
                            ui.end_row();
                            ui.label(tr!("Dec (J2000)"));
                            ui.add(egui::TextEdit::singleline(dec).hint_text("-05 23 28").desired_width(240.0));
                            ui.end_row();
                        });
                    let r = crate::devices::coords::parse_ra(ra);
                    let d = crate::devices::coords::parse_dec(dec).filter(|d| d.abs() <= 90.0);
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let ok = r.is_some() && d.is_some() && !name.trim().is_empty();
                        if btn(ui, p, BtnKind::Primary, ok, tr!("Gebruiken")).clicked() {
                            chosen = Some(Target::new(name.trim(), r.unwrap_or(0.0), d.unwrap_or(0.0)));
                        }
                        if let (Some(r), Some(d)) = (r, d) {
                            ui.label(
                                RichText::new(format!("{}  {}", ra_fmt(r), fmt_dec(d)))
                                    .family(egui::FontFamily::Monospace)
                                    .color(p.muted),
                            );
                        } else if !ra.is_empty() || !dec.is_empty() {
                            ui.label(RichText::new(tr!("Niet te lezen")).color(p.warning));
                        }
                    });
                }
            });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if normal(ui, p, tr!("Annuleren")).clicked() {
                close = true;
            }
        });
    });
    if let Some(t) = chosen {
        if which == usize::MAX {
            sh.seq.plan.blocks.push(new_block(t, equip));
        } else if let Some(b) = sh.seq.plan.blocks.get_mut(which) {
            b.target = t;
        }
        close = true;
    }
    if close {
        sh.seq.picker = None;
    }
}

/// Eén doel in de kiezer; `true` als erop geklikt is.
fn target_row(ui: &mut Ui, p: &Palette, name: &str, sub: &str, ra: f64, dec: f64) -> bool {
    let (r, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 5.0, p.surface3);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    painter.text(
        egui::pos2(r.left() + 8.0, r.top() + 11.0),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(13.5),
        p.ink,
    );
    painter.text(
        egui::pos2(r.left() + 8.0, r.top() + 26.0),
        egui::Align2::LEFT_CENTER,
        sub,
        egui::FontId::proportional(11.5),
        p.muted,
    );
    painter.text(
        egui::pos2(r.right() - 8.0, r.center().y),
        egui::Align2::RIGHT_CENTER,
        format!("{}  {}", ra_fmt(ra), fmt_dec(dec)),
        egui::FontId::monospace(11.0),
        p.muted,
    );
    resp.clicked()
}

fn delete_dialog(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if !sh.seq.confirm_delete {
        return;
    }
    let mut close = false;
    egui::Modal::new(egui::Id::unique("seq-verwijderen")).show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.label(RichText::new(tr!("Plan verwijderen?")).size(17.0).strong());
        ui.add_space(4.0);
        ui.label(tr!(
            "{a} wordt van schijf verwijderd. Opnames en voortgang van eerdere nachten blijven staan.",
            a = sh.seq.plan.name.clone()
        ));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if danger(ui, p, tr!("Verwijderen"))
                .clicked()
            {
                sh.seq_delete();
                close = true;
            }
            if normal(ui, p, tr!("Annuleren")).clicked() {
                close = true;
            }
        });
    });
    if close {
        sh.seq.confirm_delete = false;
    }
}
