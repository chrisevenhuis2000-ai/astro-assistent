//! Scherm "Projecten": een doel over meerdere nachten. Per object zie je in welke nachten het
//! is opgenomen, hoeveel belichting er samen is en hoe ver je bent ten opzichte van je doel.
//! *Alle nachten samen stapelen* kalibreert elke nacht met zijn eigen bias, darks en flat en
//! stapelt daarna alle subs in één keer ([`nachtwacht_imaging::project`]).

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::project::{self, Project, State};
use nachtwacht_imaging::session;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Wat het doorzoeken van de hoofdmap oplevert.
pub type Found = (PathBuf, Vec<Project>, BTreeMap<String, State>);

#[derive(Default)]
pub struct ProjectsState {
    /// De hoofdmap met de nachtmappen.
    pub root: String,
    /// De map waar `projects` uit komt.
    pub loaded: Option<PathBuf>,
    pub loading: bool,
    pub projects: Vec<Project>,
    pub states: BTreeMap<String, State>,
    /// Sleutel van het gekozen project.
    pub selected: Option<String>,
    pub running: bool,
    pub cancel: Option<Arc<AtomicBool>>,
    pub log: Vec<String>,
    /// De laatste stapel van deze sessie, met de sleutel van het project.
    pub outcome: Option<(String, session::Outcome)>,
    pub error: Option<String>,
    /// De eerste keer vanzelf doorzoeken is gedaan.
    pub started: bool,
}

/// De hoofdmap uit de instellingen: de map van *Automatisch*, anders die van de sequencer.
pub fn default_root(settings: &nachtwacht_core::settings::Settings) -> PathBuf {
    nachtwacht_sequence::StartOptions::from_settings(settings).output_root
}

impl Shared {
    pub fn projects_load(&mut self, ctx: &egui::Context) {
        let root = PathBuf::from(crate::files::clean(&self.projects.root));
        if !root.is_dir() {
            self.projects.error = Some(tr!("Die map bestaat niet.").into());
            return;
        }
        self.projects.loading = true;
        self.projects.error = None;
        self.spawn(ctx, move || {
            let found = project::discover(&root);
            let states = project::load_states(&root);
            Msg::ProjectsLoaded(Box::new((root, found, states)))
        });
    }

    pub fn projects_loaded(&mut self, found: Found) {
        let st = &mut self.projects;
        st.loading = false;
        st.loaded = Some(found.0);
        st.projects = found.1;
        st.states = found.2;
        let keep = st
            .selected
            .as_ref()
            .is_some_and(|k| st.projects.iter().any(|p| p.key == *k));
        if !keep {
            // het eerste project met meer dan één nacht, anders het grootste
            st.selected = st
                .projects
                .iter()
                .find(|p| p.nights.len() > 1)
                .or(st.projects.first())
                .map(|p| p.key.clone());
        }
    }

    pub fn project_run(&mut self, ctx: &egui::Context, key: &str) {
        let (Some(root), Some(p)) = (
            self.projects.loaded.clone(),
            self.projects
                .projects
                .iter()
                .find(|p| p.key == key)
                .cloned(),
        ) else {
            return;
        };
        let st = &mut self.projects;
        st.running = true;
        st.log.clear();
        st.error = None;
        st.outcome = None;
        let cancel = Arc::new(AtomicBool::new(false));
        st.cancel = Some(cancel.clone());
        let opts = crate::stack_page::stack_options(&self.settings);
        let tx = self.tx.clone();
        let c = ctx.clone();
        let key = key.to_string();
        self.spawn(ctx, move || {
            let mut lib = crate::stack_page::library();
            let res = project::run(&root, &p, &mut lib, &opts, Some(cancel), |m| {
                let _ = tx.send(Msg::ProjectLine(m.to_string()));
                c.request_repaint();
            });
            Msg::ProjectDone(key, res.map(Box::new).map_err(|e| e.to_string()))
        });
    }

    pub fn project_done(&mut self, key: String, res: Result<Box<session::Outcome>, String>) {
        let st = &mut self.projects;
        st.running = false;
        st.cancel = None;
        match res {
            Ok(o) => {
                if let Some(root) = &st.loaded {
                    st.states = project::load_states(root);
                }
                st.outcome = Some((key, *o));
            }
            Err(e) if e == nachtwacht_imaging::stack::CANCELLED => {
                st.log.push(tr!("Afgebroken.").into());
            }
            Err(e) => {
                st.error = Some(crate::files::friendly(tr!("Stapelen"), &e));
                st.log.push(tr!("Mislukt: {e}", e = e));
            }
        }
    }

    /// De toestand van een project bewaren (doel, nachten aan of uit).
    fn project_save(&mut self, key: &str, state: State) {
        if let Some(root) = &self.projects.loaded {
            if let Err(e) = project::save_state(root, key, &state) {
                self.projects.error = Some(crate::files::friendly(tr!("Bewaren"), &e.to_string()));
            }
        }
        self.projects.states.insert(key.to_string(), state);
    }
}

fn hours(secs: f64) -> String {
    tr!("{a} u", a = format!("{:.1}", secs / 3600.0))
}

fn status_line(p: &Project, st: &State) -> (String, bool) {
    if p.nights.len() < 2 {
        return (tr!("één nacht").into(), false);
    }
    match &st.last {
        None => (tr!("nog niet samen gestapeld").into(), true),
        Some(_) if st.stale(p) => (tr!("nieuwe opnames sinds de laatste stapel").into(), true),
        Some(l) => (tr!("samen gestapeld op {a}", a = l.date.clone()), false),
    }
}

fn progress_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("VOORTGANG"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(c) = &sh.projects.cancel {
                    let stopping = c.load(Ordering::Relaxed);
                    let r = btn(ui, p, BtnKind::Danger, !stopping, tr!("Afbreken")).on_hover_text(
                        tr!("Stopt na het frame of de strook waar hij nu mee bezig is"),
                    );
                    if r.clicked() {
                        c.store(true, Ordering::Relaxed);
                    }
                }
            });
        });
        let stage = crate::stack_page::run_stage(&sh.projects.log);
        ui.add_space(4.0);
        let steps = crate::stack_page::run_steps();
        stepper(ui, p, &steps, stage.step.min(3), true);
        ui.add_space(8.0);
        let label = match stage.step {
            0 => tr!("Kalibratiemasters maken of uit de bibliotheek halen…"),
            1 => tr!("Elke sub kalibreren (en debayeren bij een kleurencamera)…"),
            2 => tr!("Sterren zoeken, uitlijnen en stapelen… dit duurt het langst."),
            _ => tr!("Afronden…"),
        };
        crate::fx::progress_bar(ui, p, stage.fraction, label);
        if !stage.line.is_empty() {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(&stage.line)
                        .family(egui::FontFamily::Monospace)
                        .size(12.0)
                        .color(p.muted),
                )
                .truncate(),
            );
        }
    });
}

fn log_card(ui: &mut Ui, p: &Palette, log: &[String]) {
    egui::CollapsingHeader::new(
        RichText::new(tr!("Logboek ({a} regels)", a = log.len()))
            .size(12.5)
            .color(p.accent),
    )
    .id_salt("project-logboek")
    .default_open(false)
    .show(ui, |ui| {
        egui::ScrollArea::vertical()
            .id_salt("project-log")
            .max_height(220.0)
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for l in log {
                    ui.add(
                        egui::Label::new(
                            RichText::new(l)
                                .family(egui::FontFamily::Monospace)
                                .size(12.0),
                        )
                        .truncate(),
                    );
                }
            });
    });
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    page_header(
        ui,
        p,
        tr!("Projecten"),
        tr!("Een doel over meerdere nachten: zien hoeveel er al is en alle nachten samen stapelen"),
    );
    if sh.projects.root.is_empty() {
        sh.projects.root = default_root(&sh.settings).display().to_string();
    }
    let busy = sh.projects.loading || sh.projects.running;
    let mut go = false;
    if !sh.projects.started {
        sh.projects.started = true;
        go = PathBuf::from(crate::files::clean(&sh.projects.root)).is_dir();
    }
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut sh.projects.root)
                .hint_text(tr!("Map met de nachten (een map per nacht)"))
                .desired_width((ui.available_width() - 230.0).max(160.0)),
        );
        go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if btn(ui, p, BtnKind::Normal, !busy, tr!("Bladeren…")).clicked() {
            if let Some(d) = crate::files::pick_folder(&sh.projects.root) {
                sh.projects.root = d;
                go = true;
            }
        }
        if btn(
            ui,
            p,
            BtnKind::Normal,
            !busy && !sh.projects.root.trim().is_empty(),
            tr!("Vernieuwen"),
        )
        .on_hover_text(tr!(
            "De nachtmappen opnieuw doorzoeken; alleen nieuwe of gewijzigde nachten worden gelezen"
        ))
        .clicked()
        {
            go = true;
        }
    });
    if go && !busy {
        sh.projects_load(&ctx);
    }
    if let Some(e) = sh.projects.error.clone() {
        ui.add_space(6.0);
        notice(ui, p, NoticeKind::Error, &e, None);
    }
    ui.add_space(8.0);
    if sh.projects.running {
        progress_card(ui, p, sh);
        ui.add_space(8.0);
    }
    if sh.projects.loading {
        crate::fx::progress_bar(ui, p, None, tr!("Nachten doorzoeken…"));
        return;
    }
    if sh.projects.projects.is_empty() {
        let text = if sh.projects.loaded.is_some() {
            tr!("In deze map staan geen nachten met lights waarvan het doel in de header staat. Kies de map waar de sequencer of NINA per nacht een map maakt.")
        } else {
            tr!("Kies de map waar je opnames per nacht in een eigen map staan. Nightgazer telt per doel de nachten bij elkaar op.")
        };
        empty_state(
            ui,
            p,
            Illustration::Frames,
            tr!("Nog geen projecten"),
            text,
            None,
        );
        return;
    }

    let top = egui::Layout::top_down(egui::Align::Min);
    // lijst smal, details breed: de tabel met nachten heeft de ruimte nodig
    let gap = ui.spacing().item_spacing.x;
    let total = ui.available_width();
    let left = (total * 0.34).clamp(240.0, 400.0);
    let right = (total - left - gap).max(200.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(left, 0.0), top, |ui| {
            ui.set_width(left);
            list_card(ui, p, sh);
        });
        ui.allocate_ui_with_layout(egui::vec2(right, 0.0), top, |ui| {
            ui.set_width(right);
            let sel = sh
                .projects
                .selected
                .as_ref()
                .and_then(|k| sh.projects.projects.iter().find(|x| x.key == *k))
                .cloned();
            if let Some(pr) = sel {
                detail_card(ui, p, sh, &pr, &ctx);
            }
        });
    });
}

fn list_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("DOELEN"));
        ui.add_space(2.0);
        let mut pick = None;
        for pr in &sh.projects.projects {
            let st = sh.projects.states.get(&pr.key).cloned().unwrap_or_default();
            let selected = sh.projects.selected.as_deref() == Some(pr.key.as_str());
            let secs: f64 = pr.active(&st).map(|n| n.seconds).sum();
            let fill = if selected { p.accent_soft } else { p.surface };
            let resp = egui::Frame::new()
                .fill(fill)
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&pr.object).strong().color(p.ink));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(session::integration_label(secs))
                                    .family(egui::FontFamily::Monospace)
                                    .color(p.ink),
                            );
                        });
                    });
                    let nights = pr.active(&st).count();
                    let (status, attention) = status_line(pr, &st);
                    ui.label(
                        RichText::new(tr!(
                            "{a} nachten · {b} lights · {c}",
                            a = nights,
                            b = pr.active(&st).map(|n| n.lights).sum::<usize>(),
                            c = status
                        ))
                        .size(12.0)
                        .color(if attention {
                            p.warning
                        } else {
                            p.muted
                        }),
                    );
                    if let Some(f) = st.progress(pr) {
                        ui.add_space(3.0);
                        ui.add(
                            egui::ProgressBar::new(f as f32)
                                .desired_height(5.0)
                                .fill(if f >= 1.0 { p.good } else { p.accent }),
                        )
                        .on_hover_text(tr!(
                            "{a} van {b} uur",
                            a = format!("{:.1}", secs / 3600.0),
                            b = format!("{:.1}", st.goal_hours.unwrap_or(0.0))
                        ));
                    }
                })
                .response
                .interact(egui::Sense::click());
            if resp.clicked() {
                pick = Some(pr.key.clone());
            }
            ui.add_space(2.0);
        }
        if let Some(k) = pick {
            sh.projects.selected = Some(k);
        }
    });
}

fn detail_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, pr: &Project, ctx: &egui::Context) {
    let mut st = sh.projects.states.get(&pr.key).cloned().unwrap_or_default();
    let before = st.clone();
    let busy = sh.projects.running || sh.projects.loading;
    let outcome = sh
        .projects
        .outcome
        .as_ref()
        .filter(|o| o.0 == pr.key)
        .map(|o| o.1.clone());
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, &pr.object);
        let secs: f64 = pr.active(&st).map(|n| n.seconds).sum();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(session::integration_label(secs))
                    .size(22.0)
                    .family(crate::theme::semibold())
                    .color(p.ink),
            );
            ui.label(
                RichText::new(tr!(
                    "opgenomen in {a} nachten",
                    a = pr.active(&st).count()
                ))
                .color(p.muted),
            );
        });
        let filters = pr.filters();
        if filters.len() > 1 {
            let parts: Vec<String> = filters
                .iter()
                .map(|f| {
                    format!(
                        "{} {}",
                        session::filter_label(f.filter.as_deref()),
                        session::integration_label(f.seconds)
                    )
                })
                .collect();
            ui.label(RichText::new(parts.join(" · ")).size(12.0).color(p.muted));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut on = st.goal_hours.is_some();
            if check(ui, p, &mut on, tr!("Doel")).changed() {
                st.goal_hours = on.then_some(10.0);
            }
            if let Some(g) = st.goal_hours.as_mut() {
                ui.add(
                    egui::DragValue::new(g)
                        .range(0.5..=500.0)
                        .speed(0.5)
                        .suffix(tr!(" uur")),
                );
                let f = (secs / (*g * 3600.0)).min(1.0);
                ui.add(
                    egui::ProgressBar::new(f as f32)
                        .desired_width(160.0)
                        .desired_height(8.0)
                        .fill(if f >= 1.0 { p.good } else { p.accent }),
                );
                let left = (*g * 3600.0 - secs).max(0.0);
                ui.label(
                    RichText::new(if left > 0.0 {
                        tr!("nog {a}", a = hours(left))
                    } else {
                        tr!("gehaald").into()
                    })
                    .color(if left > 0.0 { p.muted } else { p.good_text }),
                );
            }
        });
        help_text(
            ui,
            p,
            tr!("Het doel is voor jezelf. Wil je dat de sequencer stopt bij een totaal, zet dan bij het doel in Sequentie de stopvoorwaarde Totaal over alle nachten aan."),
        );
    });
    ui.add_space(8.0);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("NACHTEN"));
        egui::Grid::new("project-nachten")
            .num_columns(7)
            .striped(true)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                for h in [
                    tr!("Nacht"),
                    "Lights",
                    tr!("Belichting"),
                    "Flats",
                    "Darks",
                    "Bias",
                    tr!("In de stapel"),
                ] {
                    ui.label(RichText::new(h).color(p.muted).size(12.0));
                }
                ui.end_row();
                for n in &pr.nights {
                    let mut on = !st.excluded.contains(&n.name);
                    ui.add_enabled_ui(!busy, |ui| {
                        if check(ui, p, &mut on, n.name.as_str())
                            .on_hover_text(n.dir.display().to_string())
                            .changed()
                        {
                            if on {
                                st.excluded.retain(|x| x != &n.name);
                            } else {
                                st.excluded.push(n.name.clone());
                            }
                        }
                    });
                    ui.label(format!("{}", n.lights));
                    ui.label(session::integration_label(n.seconds));
                    if n.flats == 0 {
                        ui.label(RichText::new(tr!("geen")).color(p.warning))
                            .on_hover_text(tr!(
                                "Zonder flats van deze nacht blijven stof en vignettering van die nacht in de subs zitten. Flats van een andere nacht passen niet als de camera eraf is geweest."
                            ));
                    } else {
                        ui.label(format!("{}", n.flats));
                    }
                    for k in [n.darks, n.bias] {
                        if k == 0 {
                            ui.label(RichText::new("–").color(p.muted)).on_hover_text(tr!(
                                "Niet in deze nacht; als de bibliotheek een passende master heeft, wordt die gebruikt"
                            ));
                        } else {
                            ui.label(format!("{k}"));
                        }
                    }
                    let share = st
                        .last
                        .as_ref()
                        .filter(|_| !st.stale(pr))
                        .and_then(|l| l.shares.iter().find(|x| x.name == n.name));
                    match share {
                        Some(s) => {
                            let text = if s.fwhm > 0.0 {
                                tr!(
                                    "{u} van {n} · FWHM {f} px",
                                    u = s.used,
                                    n = s.total,
                                    f = format!("{:.2}", s.fwhm)
                                )
                            } else {
                                tr!("{u} van {n}", u = s.used, n = s.total)
                            };
                            ui.label(text);
                        }
                        None => {
                            ui.label(RichText::new("–").color(p.muted));
                        }
                    }
                    ui.end_row();
                }
            });
        ui.add_space(8.0);
        let active_lights: usize = pr.active(&st).map(|n| n.lights).sum();
        ui.horizontal(|ui| {
            let can = !busy && active_lights >= 2;
            if btn(ui, p, BtnKind::Primary, can, tr!("Alle nachten samen stapelen"))
                .on_hover_text(tr!(
                    "Elke nacht wordt met zijn eigen bias, darks en flat gekalibreerd; daarna gaan alle subs samen door het uitlijnen, wegen en stapelen. De stapelopties van het tabblad Stapelen gelden ook hier."
                ))
                .clicked()
            {
                sh.project_run(ctx, &pr.key);
            }
            if let Some(root) = &sh.projects.loaded {
                let out = project::out_dir(root, &pr.object);
                if out.is_dir() && normal(ui, p, tr!("Map openen")).clicked() {
                    crate::stack_page::open_folder(&out);
                }
            }
        });
        if !sh.projects.log.is_empty() && !sh.projects.running {
            ui.add_space(4.0);
            log_card(ui, p, &sh.projects.log);
        }
    });
    // de laatste stapel
    if let Some(last) = st.last.clone() {
        ui.add_space(8.0);
        let path = PathBuf::from(&last.stack);
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, tr!("LAATSTE STAPEL"));
            ui.label(
                RichText::new(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                )
                .strong()
                .color(p.ink),
            );
            ui.label(
                RichText::new(tr!(
                    "{d}: {u} van {n} subs uit {k} nachten, {h} belichting",
                    d = last.date.clone(),
                    u = last.used,
                    n = last.total,
                    k = last.nights.len(),
                    h = session::integration_label(last.integration)
                ))
                .size(12.0)
                .color(p.muted),
            );
            if st.stale(pr) {
                ui.add_space(4.0);
                notice(
                    ui,
                    p,
                    NoticeKind::Info,
                    tr!("Er zijn opnames bijgekomen of nachten aan- of uitgezet sinds deze stapel. Stapel opnieuw om ze mee te nemen."),
                    None,
                );
            }
            path_label(ui, p, &last.stack, 72);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let exists = path.is_file();
                if btn(ui, p, BtnKind::Primary, exists && !busy, tr!("Bewerken")).clicked() {
                    sh.edit.path = last.stack.clone();
                    crate::files::remember(&mut sh.settings, "bewerken", &last.stack);
                    sh.edit_open(ctx);
                    sh.goto = Some(crate::Page::Edit);
                }
                if btn(ui, p, BtnKind::Normal, exists, tr!("Bekijken")).clicked() {
                    sh.image.path = last.stack.clone();
                    sh.image_open(ctx);
                    sh.goto = Some(crate::Page::Image);
                }
                if let Some(o) = &outcome {
                    if !o.filters.is_empty() && normal(ui, p, tr!("Combineren…")).clicked() {
                        sh.combine_from_outcome(ctx, o);
                        sh.goto = Some(crate::Page::Combine);
                    }
                }
            });
        });
    }
    if let Some(o) = &outcome {
        ui.add_space(8.0);
        crate::stack_page::quality_card(ui, p, o);
    }
    if st != before {
        sh.project_save(&pr.key, st);
    }
}
