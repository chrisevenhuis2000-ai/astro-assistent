//! Het deel "Nacht": de controle vooraf en starten (of hervatten), en tijdens de nacht de
//! voortgang, de laatste opname, grafieken, de stand per doel, het logboek en de bediening.
//! Het scherm leest alleen de snapshot en de gebeurtenissen van de engine (zie `mod.rs`).

use chrono::{DateTime, Utc};
use eframe::egui::{self, vec2, Color32, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_sequence::engine::TriggerKind;
use nachtwacht_sequence::model::FrameKind;
use nachtwacht_sequence::{Outcome, ResumeMode, RunState};

use super::check::{log_row, target_color};
use super::{can_start, condense, dur, hm, log_match, log_text, preflight, PreState, RunCtx, View};
use crate::theme::Palette;
use crate::widgets::*;
use crate::Shared;

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.seq.run.is_none() {
        start_view(ui, p, sh);
        return;
    }
    run_view(ui, p, sh);
}

// ───────────────────────────── Voor het starten ─────────────────────────────

fn start_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    if sh.seq.path.is_none() {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr!("Kies of maak eerst een plan.")).color(p.muted));
            if normal(ui, p, tr!("Naar het plan")).clicked() {
                sh.seq_set_view(View::Plan);
            }
        });
        return;
    }
    let have = sh.seq_have();
    let items = preflight(&sh.seq.plan, &have);
    let report = sh
        .seq
        .analysis
        .as_ref()
        .filter(|a| a.plan == sh.seq.plan)
        .map(|a| {
            (
                a.report.ok(),
                a.report
                    .errors()
                    .map(|i| i.text.clone())
                    .collect::<Vec<_>>(),
            )
        });
    let report_ok = report.as_ref().is_some_and(|r| r.0);
    let ok = can_start(&items, report_ok);
    let resume = sh.seq_resume_info();
    let full = ui.available_width();
    let right_w = (full * 0.42).clamp(340.0, 480.0);
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(full - right_w - 12.0 - 2.0 * ui.spacing().item_spacing.x);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("Controle vooraf"));
                ui.add_space(4.0);
                // de laatste kolom krijgt de rest; een Grid laat die anders smal afbreken
                let rest = (ui.available_width() - 170.0).max(140.0);
                egui::Grid::new("seq-preflight")
                    .min_col_width(0.0)
                    .spacing(vec2(10.0, 8.0))
                    .show(ui, |ui| {
                        for it in &items {
                            let (icon, col) = match it.state {
                                PreState::Ok => ("✓", p.good),
                                PreState::NotNeeded => ("–", p.faint),
                                PreState::Warn => ("!", p.warning),
                                PreState::Block => ("×", p.critical),
                            };
                            ui.label(RichText::new(icon).strong().monospace().color(col));
                            ui.label(RichText::new(nachtwacht_i18n::t(it.label)).strong().color(p.ink));
                            wide_label(
                                ui,
                                rest,
                                RichText::new(&it.detail).size(12.5).color(
                                    if it.state == PreState::Ok {
                                        p.muted
                                    } else {
                                        col
                                    },
                                ),
                            );
                            ui.end_row();
                        }
                        let (icon, col, text) = match &report {
                            None => ("…", p.faint, tr!("Het plan wordt gecontroleerd…").to_string()),
                            Some((true, _)) => ("✓", p.good, tr!("Geen fouten").to_string()),
                            Some((false, e)) => ("×", p.critical, e.join(" · ")),
                        };
                        ui.label(RichText::new(icon).strong().monospace().color(col));
                        ui.label(RichText::new(tr!("Plan")).strong().color(p.ink));
                        wide_label(ui, rest, RichText::new(text).size(12.5).color(col));
                        ui.end_row();
                    });
                if crate::widgets::compact(ui, tr!("Naar Apparatuur")).clicked() {
                    sh.goto = Some(crate::Page::Devices);
                }
            });
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(right_w);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("Starten"));
                ui.add_space(2.0);
                ui.label(RichText::new(&sh.seq.plan.name).size(17.0).strong().color(p.ink));
                let n = sh.seq.plan.active_blocks().count();
                ui.label(
                    RichText::new(tr!("{n} doel(en) · de sequencer wacht zelf op het begin van de nacht", n = n))
                        .size(12.5)
                        .color(p.muted),
                );
                ui.add_space(8.0);
                let mut un = sh.seq.plan.options.unattended;
                if check(ui, p, &mut un, tr!("Onbemand")).changed() {
                    sh.seq.plan.options.unattended = un;
                    sh.seq_edited();
                }
                ui.label(
                    RichText::new(tr!(
                        "Niemand in de buurt: vragen (telescoop afdekken voor darks) worden overgeslagen in plaats van afgewacht."
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
                ui.add_space(10.0);
                if let Some((frames, when)) = resume {
                    egui::Frame::new()
                        .fill(p.surface2)
                        .corner_radius(egui::CornerRadius::same(6))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(tr!(
                                    "Deze nacht is al begonnen: {n} opnames, laatst om {t}.",
                                    n = frames,
                                    t = local(when)
                                ))
                                .color(p.ink),
                            );
                            ui.label(
                                RichText::new(tr!(
                                    "Hervatten telt wat er al is en gaat verder waar het stopte."
                                ))
                                .size(12.0)
                                .color(p.muted),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if btn(ui, p, BtnKind::Primary, ok, tr!("Hervatten")).clicked() {
                                    sh.seq_start(&ctx, ResumeMode::Auto);
                                }
                                if btn(ui, p, BtnKind::Normal, ok, tr!("Opnieuw beginnen…")).clicked() {
                                    sh.seq.run_fresh_ask = true;
                                }
                            });
                        });
                } else {
                    let b = btn(ui, p, BtnKind::Primary, ok, tr!("Nacht starten"));
                    if b.clicked() {
                        sh.seq_start(&ctx, ResumeMode::Auto);
                    }
                }
                if !ok {
                    ui.add_space(6.0);
                    notice(
                        ui,
                        p,
                        NoticeKind::Error,
                        tr!("Los eerst op wat hiernaast rood staat."),
                        None,
                    );
                }
                ui.add_space(8.0);
                ui.label(
                    RichText::new(tr!(
                        "De nacht loopt door op andere tabbladen; bovenin staat dan een statuschip. Tip: eerst proefdraaien bij Controle en tijdlijn."
                    ))
                    .size(12.0)
                    .color(p.faint),
                );
            });
        });
    });
    if sh.seq.run_fresh_ask {
        let r = egui::Modal::new(egui::Id::unique("seq-fresh")).show(&ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(tr!("Opnieuw beginnen?")).size(17.0).strong());
            ui.add_space(4.0);
            ui.label(tr!(
                "De opnames van vannacht blijven staan, maar de sequencer telt ze niet mee: elk doel begint weer bij nul."
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if danger(ui, p, tr!("Opnieuw beginnen")).clicked() {
                    sh.seq.run_fresh_ask = false;
                    sh.seq_start(&ctx, ResumeMode::Fresh);
                }
                if normal(ui, p, tr!("Annuleren")).clicked() {
                    sh.seq.run_fresh_ask = false;
                }
            });
        });
        if r.should_close() {
            sh.seq.run_fresh_ask = false;
        }
    }
}

// ───────────────────────────── Tijdens en na de nacht ─────────────────────────────

fn run_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let full = ui.available_width();
    let right_w = (full * 0.36).clamp(320.0, 440.0);
    let left_w = full - right_w - 12.0 - 2.0 * ui.spacing().item_spacing.x;
    let finished = !sh.seq.running();
    if finished {
        summary_card(ui, p, sh);
        ui.add_space(10.0);
    }
    let seq = &mut sh.seq;
    let Some(run) = seq.run.as_mut() else {
        return;
    };
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left_w);
            if !finished {
                status_card(ui, p, run);
                ui.add_space(10.0);
            }
            charts_card(ui, p, run);
            ui.add_space(10.0);
            log_card(
                ui,
                p,
                &mut seq.prefs.log_filter,
                &mut seq.log_query,
                &mut seq.log_msg,
                run,
            );
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(right_w);
            // een lopende autofocus bovenaan, anders onder de laatste opname
            let live = run.snap.autofocus.is_some();
            if live {
                autofocus_card(ui, p, run);
                ui.add_space(10.0);
            }
            frame_card(ui, p, run);
            ui.add_space(10.0);
            if !live && !run.snap.autofocus_runs.is_empty() {
                autofocus_card(ui, p, run);
                ui.add_space(10.0);
            }
            blocks_card(ui, p, run);
        });
    });
    ui.add_space(20.0);
}

fn state_color(p: &Palette, s: RunState, paused: bool) -> Color32 {
    if paused {
        return p.warning;
    }
    match s {
        RunState::Flipping | RunState::WaitingForFlip => p.flip,
        RunState::Recovering | RunState::WaitingForUser | RunState::Paused => p.warning,
        RunState::WaitingForStart | RunState::WaitingForTarget => p.muted,
        _ => p.good,
    }
}

fn status_card(ui: &mut Ui, p: &Palette, run: &mut RunCtx) {
    let s = run.snap.clone();
    let o = run.offset_min;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("Nu"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(t) = s.now {
                    ui.label(RichText::new(hm(t, o)).monospace().color(p.muted));
                }
                if s.resumed {
                    ui.label(RichText::new(tr!("hervat")).size(12.0).color(p.muted));
                }
            });
        });
        ui.horizontal(|ui| {
            let col = state_color(p, s.state, s.paused);
            // een rustig pulserend bolletje zolang de sequencer echt iets doet
            let active = !s.paused
                && !matches!(
                    s.state,
                    RunState::WaitingForStart
                        | RunState::WaitingForTarget
                        | RunState::WaitingForUser
                        | RunState::WaitingForFlip
                        | RunState::Paused
                        | RunState::Finished
                );
            status_pill(ui, p, s.state.label(), col, active);
            if let Some(why) = &s.pause_reason {
                ui.label(RichText::new(why).size(12.5).color(p.warning));
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let t = s.target.clone().unwrap_or_else(|| "—".into());
            let t = match &s.field {
                Some(f) if f != &t => format!("{t} · {f}"),
                _ => t,
            };
            ui.label(
                RichText::new(t)
                    .size(20.0)
                    .family(crate::theme::semibold())
                    .color(p.ink),
            );
            if let Some(set) = &s.set {
                ui.label(RichText::new(set).monospace().color(p.muted));
            }
            if let Some((i, n)) = s.frame {
                ui.label(RichText::new(tr!("opname {i} van {n}", i = i, n = n)).color(p.ink));
            }
        });
        if let Some(e) = &s.exposure {
            let f = if e.seconds > 0.0 {
                (1.0 - e.remaining_s / e.seconds).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };
            ui.add_space(4.0);
            crate::fx::progress_bar(
                ui,
                p,
                Some(f),
                &tr!(
                    "{a} s van {b} s",
                    a = format!("{:.0}", e.seconds - e.remaining_s),
                    b = format!("{:.0}", e.seconds)
                ),
            );
        }
        ui.add_space(8.0);
        let opt = |t: Option<DateTime<Utc>>| t.map(|t| hm(t, o)).unwrap_or_else(|| "—".into());
        let next = match &s.next_trigger {
            Some(nt) => {
                let what = match nt.kind {
                    TriggerKind::MeridianFlip => tr!("meridian flip"),
                    TriggerKind::Dither => tr!("dither"),
                    TriggerKind::DriftCheck => tr!("driftcontrole"),
                    TriggerKind::BlockEnd => tr!("einde van het doel"),
                    TriggerKind::NightEnd => tr!("einde van de nacht"),
                    TriggerKind::Autofocus => tr!("autofocus"),
                };
                match (nt.at, nt.after_frames) {
                    (Some(t), _) => tr!("{w} om {t}", w = what, t = hm(t, o)),
                    (None, Some(n)) => tr!("{w} na {n} opname(n)", w = what, n = n),
                    _ => what.to_string(),
                }
            }
            None => "—".into(),
        };
        ui.columns(3, |c| {
            mini(&mut c[0], p, tr!("Doel klaar"), &opt(s.block_eta));
            mini(
                &mut c[1],
                p,
                tr!("Nacht klaar"),
                &opt(s.night_eta.or(s.night_end)),
            );
            mini(
                &mut c[2],
                p,
                tr!("Meridian flip"),
                &s.flip_at
                    .map(|t| hm(t, o))
                    .unwrap_or_else(|| tr!("geen").to_string()),
            );
        });
        ui.add_space(4.0);
        let mut line = tr!("Hierna: {a}", a = next);
        if let Some(n) = s.dither_in {
            line.push_str(" · ");
            line.push_str(&tr!("dither over {n} opname(n)", n = n));
        }
        ui.label(RichText::new(line).size(12.5).color(p.muted));
        ui.add_space(10.0);
        controls(ui, p, run);
    });
}

/// Statuschip van de sequencer met een bolletje dat rustig pulseert zolang hij bezig is.
/// Vraagt zelf geen extra beelden: het tabblad ververst tijdens de nacht al een paar keer per
/// seconde, en op het animatieniveau "uit" staat het bolletje stil.
fn status_pill(ui: &mut Ui, p: &Palette, text: &str, col: Color32, active: bool) {
    egui::Frame::new()
        .fill(p.surface2)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(10.0, 16.0), egui::Sense::hover());
                let c = r.center();
                if active && crate::fx::level() != crate::fx::Level::Off {
                    let t = crate::fx::time(ui.ctx()) as f32;
                    let f = crate::fx::phase(t, 2.6);
                    ui.painter().circle_filled(
                        c,
                        3.5 + 4.5 * f,
                        col.gamma_multiply(0.30 * (1.0 - f)),
                    );
                }
                ui.painter().circle_filled(c, 3.5, col);
                ui.label(RichText::new(text).size(12.0).color(p.ink));
            });
        });
}

fn mini(ui: &mut Ui, p: &Palette, label: &str, value: &str) {
    section(ui, p, label);
    ui.add(egui::Label::new(RichText::new(value).size(15.0).strong().color(p.ink)).truncate());
}

fn controls(ui: &mut Ui, p: &Palette, run: &mut RunCtx) {
    let s = &run.snap;
    let busy_end = matches!(s.state, RunState::EndActions | RunState::Finished);
    ui.horizontal_wrapped(|ui| {
        if s.paused {
            if primary(ui, p, tr!("Hervatten")).clicked() {
                run.engine.resume();
            }
        } else if btn(
            ui,
            p,
            BtnKind::Normal,
            !busy_end,
            tr!("Pauzeren na deze opname"),
        )
        .on_hover_text(tr!(
            "De opname loopt af; daarna wacht de sequencer (geleiden blijft aan)."
        ))
        .clicked()
        {
            run.engine.pause();
        }
        if btn(ui, p, BtnKind::Normal, !busy_end, tr!("Doel overslaan…")).clicked() {
            run.confirm_skip = true;
        }
        if btn(
            ui,
            p,
            BtnKind::Normal,
            !busy_end,
            tr!("Stoppen na deze opname"),
        )
        .on_hover_text(tr!(
            "Daarna de eindacties: geleiden stoppen, parkeren, darks, verwerken."
        ))
        .clicked()
        {
            run.engine.stop_after_frame();
        }
        if danger(ui, p, tr!("Nu stoppen…")).clicked() {
            run.confirm_stop = true;
        }
    });
    let ctx = ui.ctx().clone();
    if run.confirm_stop {
        let r = egui::Modal::new(egui::Id::unique("seq-stop-now")).show(&ctx, |ui| {
            ui.set_width(430.0);
            ui.label(RichText::new(tr!("Nu stoppen?")).size(17.0).strong());
            ui.add_space(4.0);
            ui.label(tr!(
                "De lopende opname wordt afgebroken. Daarna alleen de veilige eindacties: geleiden stoppen en parkeren zoals het plan zegt. Darks en verwerken worden overgeslagen; hervatten kan later."
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if danger(ui, p, tr!("Nu stoppen")).clicked() {
                    run.engine.stop_now();
                    run.confirm_stop = false;
                }
                if normal(ui, p, tr!("Doorgaan")).clicked() {
                    run.confirm_stop = false;
                }
            });
        });
        if r.should_close() {
            run.confirm_stop = false;
        }
    }
    if run.confirm_skip {
        let t = run.snap.target.clone().unwrap_or_default();
        let r = egui::Modal::new(egui::Id::unique("seq-skip")).show(&ctx, |ui| {
            ui.set_width(400.0);
            ui.label(RichText::new(tr!("{t} overslaan?", t = t)).size(17.0).strong());
            ui.add_space(4.0);
            ui.label(tr!(
                "De lopende opname wordt afgebroken en de sequencer gaat naar het volgende doel. Wat er al is, blijft bewaard."
            ));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if primary(ui, p, tr!("Overslaan")).clicked() {
                    run.engine.skip_target();
                    run.confirm_skip = false;
                }
                if normal(ui, p, tr!("Annuleren")).clicked() {
                    run.confirm_skip = false;
                }
            });
        });
        if r.should_close() {
            run.confirm_skip = false;
        }
    }
}

/// De live stapel van het doel dat nu loopt.
fn live_view(ui: &mut Ui, p: &Palette, run: &RunCtx) {
    let lv = &run.live;
    let w = ui.available_width();
    match &lv.tex {
        Some((tex, (tw, th))) => {
            let h = (w * *th as f32 / (*tw).max(1) as f32).min(300.0);
            let wd = h * *tw as f32 / (*th).max(1) as f32;
            let tint = if crate::theme::is_red(p) {
                Color32::from_rgb(255, 70, 50)
            } else {
                Color32::WHITE
            };
            ui.vertical_centered(|ui| {
                ui.add(
                    egui::Image::new(tex)
                        .fit_to_exact_size(vec2(wd, h))
                        .tint(tint)
                        .corner_radius(4),
                );
            });
        }
        None => {
            let (r, _) = ui.allocate_exact_size(vec2(w, 200.0), egui::Sense::hover());
            ui.painter().rect_filled(r, 4.0, p.surface2);
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                tr!("Nog geen light om te stapelen"),
                egui::FontId::proportional(12.5),
                p.muted,
            );
        }
    }
    ui.add_space(6.0);
    if lv.frames == 0 {
        if let Some(n) = &lv.note {
            ui.label(RichText::new(n).size(12.0).color(p.warning));
        }
        return;
    }
    ui.label(RichText::new(&lv.key).strong().color(p.ink));
    ui.label(
        RichText::new(tr!(
            "{n} opnames · {m} min belicht · ruis ongeveer {g}× lager dan één opname",
            n = lv.frames,
            m = format!("{:.0}", lv.exposure_s / 60.0),
            g = format!("{:.1}", lv.gain)
        ))
        .size(12.0)
        .color(p.muted),
    );
    if lv.skipped > 0 {
        let why = lv.note.clone().unwrap_or_default();
        ui.label(
            RichText::new(tr!(
                "{n} opnames niet meegenomen{w}",
                n = lv.skipped,
                w = if why.is_empty() {
                    String::new()
                } else {
                    format!(" ({why})")
                }
            ))
            .size(12.0)
            .color(p.warning),
        );
    }
    help_text(
        ui,
        p,
        tr!("Een snelle voorvertoning zonder kalibratie; het echte stapelen gebeurt na de nacht."),
    );
}

fn frame_card(ui: &mut Ui, p: &Palette, run: &mut RunCtx) {
    let o = run.offset_min;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        segmented(
            ui,
            p,
            &mut run.show_live,
            &[(false, tr!("Laatste opname")), (true, tr!("Live stapel"))],
        );
        ui.add_space(4.0);
        if run.show_live {
            live_view(ui, p, run);
            return;
        }
        let w = ui.available_width();
        match &run.thumb {
            Some((path, tex, (tw, th))) => {
                // een nieuwe opname vaagt zacht in in plaats van te verspringen
                crate::fx::fade_in(ui, egui::Id::unique(("seq-frame", path)));
                let h = (w * *th as f32 / (*tw).max(1) as f32).min(300.0);
                let wd = h * *tw as f32 / (*th).max(1) as f32;
                let tint = if crate::theme::is_red(p) {
                    Color32::from_rgb(255, 70, 50)
                } else {
                    Color32::WHITE
                };
                ui.vertical_centered(|ui| {
                    ui.add(
                        egui::Image::new(tex)
                            .fit_to_exact_size(vec2(wd, h))
                            .tint(tint)
                            .corner_radius(4),
                    );
                });
            }
            None => {
                let (r, _) = ui.allocate_exact_size(vec2(w, 200.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 4.0, p.surface2);
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    tr!("Nog geen opname"),
                    egui::FontId::proportional(12.5),
                    p.muted,
                );
            }
        }
        ui.add_space(6.0);
        let Some(f) = &run.snap.last_frame else {
            return;
        };
        ui.label(
            RichText::new(format!("{} · {} · {}/{}", f.target, f.set, f.index, f.of))
                .strong()
                .color(p.ink),
        );
        ui.label(
            RichText::new(tr!(
                "{t}, {s} s{x}",
                t = hm(f.start, o),
                s = format!("{:.0}", f.exposure_s),
                x = if f.retaken {
                    tr!(" · wordt overgedaan")
                } else {
                    ""
                }
            ))
            .size(12.0)
            .color(if f.retaken { p.warning } else { p.muted }),
        );
        ui.add_space(4.0);
        egui::Grid::new("seq-frame-stats")
            .spacing(vec2(14.0, 3.0))
            .show(ui, |ui| {
                let k = |ui: &mut Ui, t: &str| {
                    ui.label(RichText::new(t).size(12.0).color(p.muted));
                };
                k(ui, tr!("HFR"));
                ui.monospace(
                    f.hfr_px
                        .map(|h| format!("{h:.2} px"))
                        .unwrap_or_else(|| "—".into()),
                );
                k(ui, tr!("Sterren"));
                ui.monospace(f.stars.to_string());
                ui.end_row();
                k(ui, tr!("Achtergrond"));
                ui.monospace(format!("{} ADU", f.background_adu));
                k(ui, tr!("Geleiden"));
                ui.label(
                    RichText::new(match f.guide_rms {
                        Some(r) if f.rms_in_pixels => format!("{r:.2} px"),
                        Some(r) => format!("{r:.2}\""),
                        None => "—".into(),
                    })
                    .monospace()
                    .color(if f.guiding_lost { p.warning } else { p.ink }),
                );
                ui.end_row();
            });
        if let Some(path) = f.paths.first() {
            ui.add(
                egui::Label::new(
                    RichText::new(path.display().to_string())
                        .size(11.0)
                        .color(p.faint),
                )
                .truncate(),
            );
        }
    });
}

fn charts_card(ui: &mut Ui, p: &Palette, run: &RunCtx) {
    let lights: Vec<_> = run
        .frames
        .iter()
        .filter(|f| f.kind == FrameKind::Light)
        .collect();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Verloop van de lights"));
        ui.add_space(4.0);
        let pts = |g: &dyn Fn(&nachtwacht_sequence::FrameRecord) -> Option<f64>| -> Vec<(DateTime<Utc>, f64)> {
            lights.iter().filter_map(|f| g(f).map(|v| (f.start, v))).collect()
        };
        let hfr = pts(&|f| f.hfr_px);
        let stars = pts(&|f| Some(f.stars as f64));
        let rms = pts(&|f| f.guide_rms);
        let bg = pts(&|f| Some(f.background_adu as f64));
        let rms_title = if lights.iter().any(|f| f.rms_in_pixels) {
            tr!("Geleiden, RMS (px)")
        } else {
            tr!("Geleiden, RMS (boogseconden)")
        };
        ui.columns(2, |c| {
            for (i, (title, pts, unit)) in [
                (tr!("HFR (px)"), &hfr, ""),
                (tr!("Sterren"), &stars, ""),
                (rms_title, &rms, ""),
                (tr!("Achtergrond (ADU)"), &bg, ""),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut c[i % 2];
                ui.label(RichText::new(title).size(12.0).color(p.muted));
                time_series(ui, p, pts, None, unit, 104.0);
                ui.add_space(4.0);
            }
        });
    });
}

/// Autofocus in de nacht: de lopende run met zijn V-curve, anders de laatste, en de lijst.
fn autofocus_card(ui: &mut Ui, p: &Palette, run: &RunCtx) {
    let o = run.offset_min;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Autofocus"));
        ui.add_space(4.0);
        if let Some(live) = &run.snap.autofocus {
            ui.label(
                RichText::new(tr!(
                    "Loopt ({r}): {f}",
                    r = live.reason.clone(),
                    f = live.phase.clone()
                ))
                .size(12.5)
                .color(p.accent),
            );
            let pts: Vec<(i32, Option<f64>, bool)> =
                live.points.iter().map(|(x, y)| (*x, *y, false)).collect();
            crate::devices::focus::vcurve_plot(ui, p, &pts, live.curve.as_ref(), None, 150.0);
        } else if let Some(r) = run.snap.autofocus_runs.last() {
            let pts: Vec<(i32, Option<f64>, bool)> = r
                .points
                .iter()
                .map(|q| (q.position, q.hfr, q.coarse))
                .collect();
            crate::devices::focus::vcurve_plot(
                ui,
                p,
                &pts,
                r.curve.as_ref(),
                Some(r.final_position),
                150.0,
            );
            let col = if r.success() { p.muted } else { p.warning };
            ui.label(RichText::new(r.summary()).size(12.0).color(col));
        }
        if let Some((best, now)) = run.snap.focus_hfr {
            ui.label(
                RichText::new(tr!(
                    "HFR-bewaking: beste {a}, nu {b}",
                    a = format!("{best:.2}"),
                    b = format!("{now:.2}")
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        if !run.snap.autofocus_runs.is_empty() {
            ui.add_space(4.0);
            egui::Grid::new("seq-run-af")
                .striped(true)
                .spacing(vec2(10.0, 3.0))
                .show(ui, |ui| {
                    for r in run.snap.autofocus_runs.iter().rev().take(6) {
                        let c = if r.success() { p.ink } else { p.warning };
                        ui.label(
                            RichText::new(hm(r.finished, o))
                                .monospace()
                                .size(12.0)
                                .color(c),
                        );
                        ui.label(
                            RichText::new(r.final_position.to_string())
                                .monospace()
                                .size(12.0)
                                .color(c),
                        );
                        ui.label(
                            RichText::new(
                                r.hfr_after
                                    .map(|v| format!("HFR {v:.2}"))
                                    .unwrap_or_else(|| "–".into()),
                            )
                            .monospace()
                            .size(12.0)
                            .color(c),
                        );
                        ui.label(
                            RichText::new(
                                r.temperature_c
                                    .map(|t| format!("{t:.1} °C"))
                                    .unwrap_or_default(),
                            )
                            .monospace()
                            .size(12.0)
                            .color(p.muted),
                        );
                        ui.end_row();
                    }
                });
        }
    });
}

fn blocks_card(ui: &mut Ui, p: &Palette, run: &RunCtx) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("Per doel"));
        ui.add_space(4.0);
        egui::Grid::new("seq-run-blocks")
            .striped(true)
            .spacing(vec2(10.0, 5.0))
            .show(ui, |ui| {
                for (i, b) in run.snap.blocks.iter().enumerate() {
                    let req: u32 = run
                        .plan
                        .blocks
                        .iter()
                        .filter(|x| x.enabled)
                        .nth(i)
                        .map(|x| {
                            x.sets
                                .iter()
                                .filter(|s| s.enabled && s.kind == FrameKind::Light)
                                .map(|s| s.count)
                                .sum()
                        })
                        .unwrap_or(0);
                    let now = run.snap.block == Some(i);
                    ui.horizontal(|ui| {
                        dot(ui, target_color(p, i));
                        ui.label(RichText::new(&b.name).color(p.ink).strong_if(now));
                    });
                    ui.monospace(if req > 0 {
                        format!("{}/{}", b.frames, req)
                    } else {
                        b.frames.to_string()
                    });
                    ui.monospace(dur(b.integration_s));
                    let (t, c) = if now && !b.finished {
                        (tr!("bezig").to_string(), p.good)
                    } else if b.finished {
                        (
                            b.reason.clone().unwrap_or_else(|| tr!("klaar").to_string()),
                            p.muted,
                        )
                    } else {
                        (
                            b.reason.clone().unwrap_or_else(|| tr!("wacht").to_string()),
                            p.faint,
                        )
                    };
                    ui.add(
                        egui::Label::new(RichText::new(t.clone()).size(12.0).color(c)).truncate(),
                    )
                    .on_hover_text(t);
                    ui.end_row();
                }
            });
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "{n} opnames bewaard, {r} overgedaan",
                n = run.snap.frames_saved,
                r = run.snap.frames_retaken
            ))
            .size(12.0)
            .color(p.muted),
        );
    });
}

trait StrongIf {
    fn strong_if(self, on: bool) -> Self;
}

impl StrongIf for RichText {
    fn strong_if(self, on: bool) -> Self {
        if on {
            self.strong()
        } else {
            self
        }
    }
}

fn log_card(
    ui: &mut Ui,
    p: &Palette,
    filter: &mut u8,
    query: &mut String,
    msg: &mut Option<String>,
    run: &RunCtx,
) {
    let o = run.offset_min;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("Logboek"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(d) = &run.snap.night_dir {
                    if crate::widgets::compact(ui, tr!("Map openen")).clicked() {
                        crate::stack_page::open_folder(d);
                    }
                }
                if crate::widgets::compact(ui, tr!("Bewaren…")).clicked() {
                    let text = log_text(&run.events, o, 0, "");
                    if let Some(to) = rfd::FileDialog::new()
                        .set_file_name(format!(
                            "sequentie-{}.log",
                            run.snap.night.map(|d| d.to_string()).unwrap_or_default()
                        ))
                        .save_file()
                    {
                        *msg = Some(match std::fs::write(&to, text) {
                            Ok(()) => tr!("Bewaard als {a}", a = to.display().to_string()),
                            Err(e) => e.to_string(),
                        });
                    }
                }
                if crate::widgets::compact(ui, tr!("Kopiëren")).clicked() {
                    ui.ctx().copy_text(log_text(&run.events, o, *filter, query));
                    *msg = Some(tr!("Gekopieerd").to_string());
                }
            });
        });
        ui.horizontal(|ui| {
            for (v, label) in [
                (0u8, tr!("Alles")),
                (1, tr!("Waarschuwingen")),
                (2, tr!("Fouten")),
            ] {
                if ui.selectable_label(*filter == v, label).clicked() {
                    *filter = v;
                }
            }
            ui.add_space(8.0);
            ui.add(
                egui::TextEdit::singleline(query)
                    .hint_text(tr!("Zoeken"))
                    .desired_width(160.0),
            );
        });
        if let Some(m) = msg.as_ref() {
            ui.label(RichText::new(m).size(12.0).color(p.muted));
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical()
            .id_salt("seq-log")
            .max_height(260.0)
            .min_scrolled_height(220.0)
            .auto_shrink([false, true])
            .stick_to_bottom(true)
            .show(ui, |ui| {
                let shown: Vec<_> = run
                    .events
                    .iter()
                    .filter(|e| log_match(e, *filter, query))
                    .cloned()
                    .collect();
                if shown.is_empty() {
                    ui.label(RichText::new(tr!("Nog niets")).color(p.faint));
                }
                for row in condense(&shown) {
                    log_row(ui, p, &row, o);
                }
            });
    });
}

fn summary_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(run) = sh.seq.run.as_ref() else {
        return;
    };
    let s = &run.snap;
    let (col, text) = match &s.outcome {
        Some(o @ Outcome::Completed) => (p.good, o.describe()),
        Some(o @ Outcome::Stopped) => (p.warning, o.describe()),
        Some(o) => (p.critical, o.describe()),
        None => (p.warning, tr!("De nacht is gestopt.").to_string()),
    };
    let integ: f64 = s.blocks.iter().map(|b| b.integration_s).sum();
    let process = run.plan.end.process;
    let dir = s.night_dir.clone();
    let mut close = false;
    let mut to_auto = false;
    let dawn = matches!(s.outcome, Some(Outcome::Completed | Outcome::Stopped));
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if dawn {
            // rechtsboven een rustige zonsopkomst: de nacht is voorbij
            let w = 220.0f32.min(ui.available_width() * 0.35);
            let rect = egui::Rect::from_min_size(
                egui::pos2(ui.max_rect().right() - w, ui.max_rect().top()),
                vec2(w, 84.0),
            );
            sunrise(ui, p, rect);
        }
        section(ui, p, tr!("Afgelopen"));
        ui.horizontal(|ui| {
            dot(ui, col);
            ui.label(RichText::new(text).size(18.0).strong().color(p.ink));
        });
        ui.label(
            RichText::new(tr!(
                "{n} opnames, {t} belichting op de doelen, {r} overgedaan",
                n = s.frames_saved,
                t = dur(integ),
                r = s.frames_retaken
            ))
            .color(p.muted),
        );
        if let Some(d) = &dir {
            path_label(ui, p, &d.display().to_string(), 70);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(d) = &dir {
                if normal(ui, p, tr!("Map openen")).clicked() {
                    crate::stack_page::open_folder(d);
                }
            }
            if process && normal(ui, p, tr!("Naar Automatisch (verwerken)")).clicked() {
                to_auto = true;
            }
            if ui
                .button(tr!("Sluiten"))
                .on_hover_text(tr!(
                    "Terug naar de controle vooraf; het logboek staat in de nachtmap."
                ))
                .clicked()
            {
                close = true;
            }
        });
    });
    if to_auto {
        sh.goto = Some(crate::Page::Pipeline);
    }
    if close {
        sh.seq.run = None;
        sh.seq.resume = None;
    }
}

/// Zonsopkomst boven een horizon: de zon komt één keer rustig op (ongeveer 3 s, alleen op
/// animatieniveau "volledig") en blijft dan stil staan. Vraagt daarna geen beelden meer.
fn sunrise(ui: &Ui, p: &Palette, rect: egui::Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let id = egui::Id::unique("seq-zonsopkomst");
    let start: f64 = ctx.data_mut(|d| *d.get_temp_mut_or(id, now));
    let rise = if crate::fx::level() == crate::fx::Level::Full {
        let f = crate::fx::fade_progress(now, start, 3.0);
        if f < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }
        crate::fx::ease_out_cubic(f)
    } else {
        1.0
    };
    let painter = ui.painter_at(rect);
    let horizon = rect.bottom() - 18.0;
    // zachte gloed aan de horizon
    for i in 0..6 {
        let f = i as f32 / 6.0;
        let band =
            egui::Rect::from_x_y_ranges(rect.x_range(), (horizon - 46.0 * (1.0 - f))..=horizon);
        painter.rect_filled(band, 0.0, p.warning.gamma_multiply(0.018 * rise));
    }
    let c = egui::pos2(rect.center().x + 20.0, horizon + 14.0 - 30.0 * rise);
    let sky = ui.painter_at(egui::Rect::from_x_y_ranges(
        rect.x_range(),
        rect.top()..=horizon,
    ));
    sky.circle_filled(c, 26.0, p.warning.gamma_multiply(0.10 * rise));
    sky.circle_filled(c, 15.0, p.warning.gamma_multiply(0.35 + 0.55 * rise));
    // stralen
    for k in 0..7 {
        let a = std::f32::consts::PI * (1.0 + (k as f32 + 0.5) / 7.0);
        let dir = vec2(a.cos(), a.sin());
        sky.line_segment(
            [c + dir * 21.0, c + dir * (21.0 + 9.0 * rise)],
            egui::Stroke::new(1.4, p.warning.gamma_multiply(0.55 * rise)),
        );
    }
    // horizon met een paar heuvels
    painter.line_segment(
        [
            egui::pos2(rect.left(), horizon),
            egui::pos2(rect.right(), horizon),
        ],
        egui::Stroke::new(1.0, p.border),
    );
    let hills: Vec<egui::Pos2> = (0..=40)
        .map(|i| {
            let x = rect.left() + rect.width() * i as f32 / 40.0;
            let y = horizon
                - 5.0 * ((i as f32 * 0.37).sin() * 0.6 + (i as f32 * 0.13).cos() * 0.4).abs();
            egui::pos2(x, y)
        })
        .collect();
    painter.add(egui::Shape::line(
        hills,
        egui::Stroke::new(1.2, p.muted.gamma_multiply(0.6)),
    ));
    // de laatste sterren vervagen
    for (i, (x, y)) in [
        (0.08, 0.2),
        (0.22, 0.45),
        (0.86, 0.15),
        (0.72, 0.38),
        (0.4, 0.12),
    ]
    .iter()
    .enumerate()
    {
        let pos = egui::pos2(
            rect.left() + rect.width() * x,
            rect.top() + (horizon - rect.top()) * y,
        );
        let a = (0.7 - 0.5 * rise) * (0.6 + 0.1 * i as f32);
        painter.circle_filled(pos, 1.1, p.ink.gamma_multiply(a));
    }
}

// ───────────────────────────── Vensters boven alles ─────────────────────────────

/// Vraag van de engine (bijvoorbeeld "dek de telescoop af voor de darks"): op elk tabblad.
pub fn prompt_dialog(ctx: &egui::Context, p: &Palette, sh: &mut Shared) {
    let Some(run) = sh.seq.run.as_ref() else {
        return;
    };
    let Some(q) = run.snap.prompt.clone() else {
        return;
    };
    let now = run.snap.now.unwrap_or_else(nachtwacht_core::clock::now);
    let left = (q.deadline - now).num_seconds().max(0);
    let engine = run.engine.clone();
    egui::Modal::new(egui::Id::unique(("seq-prompt", q.id))).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.horizontal(|ui| {
            dot(ui, p.warning);
            ui.label(
                RichText::new(tr!("De sequencer vraagt"))
                    .size(17.0)
                    .strong(),
            );
        });
        ui.add_space(6.0);
        ui.label(RichText::new(&q.text).size(14.0).color(p.ink));
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr!(
                "Zonder antwoord wordt dit over {m}:{s} overgeslagen.",
                m = left / 60,
                s = format!("{:02}", left % 60)
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if primary(ui, p, tr!("Gedaan, ga door")).clicked() {
                if sh.practice.is_some() {
                    nachtwacht_devices::sim::World::shared().set_lens_cap(true);
                }
                engine.confirm(q.id, true);
            }
            if normal(ui, p, tr!("Overslaan")).clicked() {
                engine.confirm(q.id, false);
            }
        });
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
}

/// Afsluiten terwijl de nacht loopt: bevestigen, dan veilig stoppen en pas daarna sluiten.
pub fn close_dialog(ctx: &egui::Context, p: &Palette, sh: &mut Shared) {
    if !sh.seq.close_asked {
        return;
    }
    let closing = sh.seq.closing;
    let mut cancel = false;
    let mut stop = false;
    let mut force = false;
    egui::Modal::new(egui::Id::unique("seq-close")).show(ctx, |ui| {
        ui.set_width(460.0);
        match closing {
            None => {
                ui.label(RichText::new(tr!("Er loopt een sequentie")).size(17.0).strong());
                ui.add_space(4.0);
                ui.label(tr!(
                    "Als Nightgazer sluit, stopt de nacht. Eerst wordt de lopende opname afgebroken, het geleiden gestopt en de montering geparkeerd (als het plan parkeert); daarna sluit het venster. Hervatten kan later bij Sequentie."
                ));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if danger(ui, p, tr!("Stoppen en afsluiten")).clicked() {
                        stop = true;
                    }
                    if primary(ui, p, tr!("Doorgaan met de nacht")).clicked() {
                        cancel = true;
                    }
                });
            }
            Some(t) => {
                ui.horizontal(|ui| {
                    crate::fx::orbit_spinner(ui, p, 18.0);
                    ui.label(RichText::new(tr!("Veilig stoppen…")).size(17.0).strong());
                });
                ui.add_space(4.0);
                if let Some(run) = &sh.seq.run {
                    ui.label(RichText::new(run.snap.state.label()).color(p.muted));
                }
                if t.elapsed() > std::time::Duration::from_secs(120) {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr!(
                            "Dit duurt lang. Je kunt toch afsluiten; controleer dan zelf of de montering geparkeerd is."
                        ))
                        .color(p.warning),
                    );
                    if danger(ui, p, tr!("Toch afsluiten")).clicked() {
                        force = true;
                    }
                }
            }
        }
    });
    if cancel {
        sh.seq.close_asked = false;
    }
    if stop {
        sh.seq.closing = Some(std::time::Instant::now());
        if let Some(r) = &sh.seq.run {
            r.engine.stop_now();
        }
    }
    if force {
        sh.seq.closing = None;
        sh.seq.close_asked = false;
        sh.seq.force_close = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
    if sh.seq.closing.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}
/// Tekst in een cel van een Grid die over de volle `width` mag lopen voor hij afbreekt.
fn wide_label(ui: &mut Ui, width: f32, text: RichText) {
    ui.vertical(|ui| {
        ui.set_max_width(width);
        ui.set_min_width(width);
        ui.add_space(6.0);
        ui.add(egui::Label::new(text).wrap());
    });
}
