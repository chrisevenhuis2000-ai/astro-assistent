//! Scherm "Automatisch": na de nacht vanzelf stapelen, afwerken en mailen, helemaal in
//! Nightgazer (zonder Python of Siril). Start zodra de eigen sequencer klaar is, NINA de
//! montering parkeert (met de NINA-koppeling aan) of op een vaste tijd; met de Windows
//! Taakplanner ook als de app dicht is.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use chrono::{Local, NaiveTime, Timelike};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_core::mail::{self, MailConfig, Security};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::night::{self, NightConfig, NightOptions, Trigger};
use nachtwacht_imaging::session;
use serde_json::json;
use std::path::{Path, PathBuf};

/// Resultaat van een automatische nacht, voor het scherm.
#[derive(Debug, Clone)]
pub struct AutoReport {
    pub folder: PathBuf,
    pub targets: Vec<(Option<String>, session::Outcome, Option<PathBuf>)>,
    pub failed: Vec<(String, String)>,
    /// `None` = niet gemaild; anders het resultaat.
    pub mail: Option<Result<String, String>>,
    pub subject: String,
    pub body: String,
}

/// Gevonden nachtmap, aantal opnames, of hij al verwerkt is en (als hij van de sequencer
/// komt) de naam van het plan.
pub type Found = (PathBuf, usize, bool, Option<String>);

#[derive(Default)]
pub struct AutoState {
    pub running: bool,
    pub log: Vec<String>,
    pub error: Option<String>,
    pub report: Option<AutoReport>,
    pub preview: Option<(PathBuf, egui::TextureHandle)>,
    pub mail_testing: bool,
    pub mail_test: Option<Result<String, String>>,
    pub pw: String,
    pub pw_loaded: bool,
    /// Gevonden nacht voor de ingestelde map: (map, gevonden nachtmap, aantal, al verwerkt).
    pub found: Option<(String, Option<Found>)>,
    pub found_at: Option<std::time::Instant>,
    /// Het einde van de sequence is al gezien (niet nog een keer starten).
    pub nina_seen: bool,
    /// De sequencer-run waarvan het einde al gezien is (adres van de engine).
    pub seq_seen: Option<usize>,
    pub task_msg: Option<(String, bool)>,
}

fn today() -> String {
    // de "nacht van" gisteren tot 12 uur 's middags, zoals NINA
    (Local::now() - chrono::Duration::hours(12))
        .format("%Y-%m-%d")
        .to_string()
}

impl Shared {
    fn night_cfg(&self) -> NightConfig {
        NightConfig::from_settings(&self.settings.data["nacht"])
    }

    /// Start de automatische nacht. `force` = ook als hij al verwerkt is.
    pub fn auto_run(&mut self, ctx: &egui::Context, force: bool, why: &str) {
        if self.auto.running {
            return;
        }
        let cfg = self.night_cfg();
        let root = PathBuf::from(crate::files::clean(&cfg.folder));
        if cfg.folder.trim().is_empty() {
            self.auto.error = Some(tr!("Kies eerst de map waarin de opnames staan.").into());
            return;
        }
        let wf = cfg.workflow(&self.settings.data["bewerken"]);
        if !cfg.workflow.is_empty() && wf.is_none() {
            self.auto.log.push(tr!(
                "Werkstroom {a} niet gevonden; de standaardafwerking wordt gebruikt.",
                a = cfg.workflow.clone()
            ));
        }
        let st = &mut self.auto;
        st.running = true;
        st.error = None;
        st.log
            .push(format!("▶ {} · {}", Local::now().format("%H:%M"), why));
        let tx = self.tx.clone();
        let c = ctx.clone();
        let settings = self.settings.clone();
        self.spawn(ctx, move || {
            let say = |m: &str| {
                let _ = tx.send(Msg::AutoLine(m.to_string()));
                c.request_repaint();
            };
            let Some(dir) = night::pick_folder(&root) else {
                return Msg::AutoDone(Err(tr!(
                    "Geen opnames gevonden in {a}.",
                    a = root.display().to_string()
                )));
            };
            Msg::AutoDone(process_folder(&dir, &settings, force, say).map(Box::new))
        });
    }

    pub fn auto_done(&mut self, ctx: &egui::Context, res: Result<Box<AutoReport>, String>) {
        let st = &mut self.auto;
        st.running = false;
        st.found_at = None;
        match res {
            Ok(r) => {
                if let Some(Ok(m) | Err(m)) = &r.mail {
                    st.log.push(m.clone());
                }
                st.log.push(tr!("■ Klaar").into());
                if let Some(jpg) = r.targets.iter().find_map(|t| t.2.clone()) {
                    if let Some(t) = load_preview(ctx, &jpg) {
                        st.preview = Some((jpg, t));
                    }
                }
                if let Some(o) = r
                    .targets
                    .iter()
                    .map(|t| &t.1)
                    .find(|o| !o.filters.is_empty())
                {
                    let (found, _) = crate::combine_page::from_outcome(o);
                    crate::combine_page::remember(&mut self.settings, &found);
                }
                self.auto.report = Some(*r);
            }
            Err(e) => {
                st.log.push(format!("✗ {e}"));
                st.error = Some(e);
            }
        }
    }

    pub fn auto_test_mail(&mut self, ctx: &egui::Context) {
        let Some(mc) = MailConfig::from_settings(&self.settings.data["mail"]) else {
            self.auto.mail_test =
                Some(Err(tr!("Vul minstens de server en de ontvanger in.").into()));
            return;
        };
        self.auto.mail_testing = true;
        self.auto.mail_test = None;
        self.spawn(ctx, move || {
            Msg::MailTested(
                mail::send_test(&mc)
                    .map(|_| tr!("Testmail verstuurd naar {a}", a = mc.to.join(", "))),
            )
        });
    }

    /// Elke frame: kijken of de automatische nacht moet starten.
    pub fn auto_tick(&mut self, ctx: &egui::Context) {
        // testhaak voor screenshots: meteen (opnieuw) verwerken
        static DEMO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if std::env::var_os("NACHTWACHT_AUTO_RUN").is_some()
            && !DEMO.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            self.auto_run(ctx, true, "NACHTWACHT_AUTO_RUN");
        }
        let cfg = self.night_cfg();
        if !cfg.enabled || cfg.folder.trim().is_empty() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
        let nina_on = self.settings.nina_enabled();
        if nina_on
            && matches!(cfg.trigger, Trigger::Nina | Trigger::Both)
            && !self.nina.auto
            && !self.nina.busy
            && self.nina.last.is_none_or(|t| t.elapsed().as_secs() > 30)
        {
            // zonder bewaking op het tabblad NINA toch af en toe kijken of de sequence klaar is
            self.refresh_nina(ctx);
        }
        if self.auto.running || self.busy_work().is_some() {
            return;
        }
        let done_today = self.settings.data["nacht"]["laatste"].as_str() == Some(&today());
        // "na de sequencer": een echte nacht van de eigen sequencer is net afgelopen (zonder
        // eigen eindactie verwerken, anders doet die het al)
        let seq_done = self
            .seq
            .run
            .as_ref()
            .filter(|r| !r.running() && !r.is_demo() && !r.plan.end.process)
            .map(|r| std::sync::Arc::as_ptr(&r.engine) as usize);
        if let Some(id) = seq_done.filter(|id| self.auto.seq_seen != Some(*id)) {
            self.auto.seq_seen = Some(id);
            if matches!(cfg.trigger, Trigger::Nina | Trigger::Both) && !done_today {
                self.mark_started();
                self.auto_run(ctx, false, tr!("De sequencer is klaar"));
                return;
            }
        }
        let parked = nina_on && self.nina.alerts.iter().any(|a| a.key == "klaar");
        if !parked {
            self.auto.nina_seen = false;
        }
        if matches!(cfg.trigger, Trigger::Nina | Trigger::Both) && parked && !self.auto.nina_seen {
            self.auto.nina_seen = true;
            if !done_today {
                self.mark_started();
                self.auto_run(ctx, false, tr!("NINA is klaar (montering geparkeerd)"));
                return;
            }
        }
        if matches!(cfg.trigger, Trigger::Time | Trigger::Both) && !done_today {
            if let Some((h, m)) = night::parse_hm(&cfg.time) {
                let now = Local::now().time();
                let at = NaiveTime::from_hms_opt(h, m, 0).unwrap_or_default();
                let mins = (now.num_seconds_from_midnight() as i64
                    - at.num_seconds_from_midnight() as i64)
                    / 60;
                // tot vier uur na de ingestelde tijd inhalen (laptop sliep, app later geopend)
                if (0..240).contains(&mins) {
                    self.mark_started();
                    self.auto_run(ctx, false, &tr!("vaste tijd {a}", a = cfg.time.clone()));
                }
            }
        }
    }

    pub(crate) fn mark_started(&mut self) {
        self.settings.section_mut("nacht")["laatste"] = json!(today());
        let _ = self.settings.save();
    }
}

/// De verwerking van één nachtmap zoals *Automatisch* hem doet: per doel stapelen en
/// afwerken met de instellingen van *Automatisch* en *Stapelen*, masters uit de bibliotheek,
/// en mailen als dat aan staat. Ook de eindactie *verwerken* van de sequencer gebruikt dit
/// (zie [`crate::sequence::AppHooks`]). Draait in een werkthread.
pub fn process_folder(
    dir: &Path,
    settings: &nachtwacht_core::settings::Settings,
    force: bool,
    say: impl Fn(&str),
) -> Result<AutoReport, String> {
    let cfg = NightConfig::from_settings(&settings.data["nacht"]);
    let opts = NightOptions {
        workflow: cfg.workflow(&settings.data["bewerken"]),
        finish: cfg.finish,
        force,
        stack: crate::stack_page::stack_options(settings),
        cancel: None,
    };
    let mailcfg = if cfg.mail {
        MailConfig::from_settings(&settings.data["mail"])
    } else {
        None
    };
    let mut lib = crate::stack_page::library();
    let res = night::run(dir, &mut lib, &opts, &say)?;
    let (subject, body) = night::summary(&res);
    let mail = if !cfg.mail {
        None
    } else if let Some(mc) = mailcfg {
        say(&tr!("E-mail versturen naar {a}…", a = mc.to.join(", ")));
        let mut att = vec![];
        for t in &res.targets {
            if let Some(a) = t
                .mail_jpg
                .as_deref()
                .and_then(|p| mail::Attach::file(p).ok())
            {
                if (a.data.len() as u64) < mail::MAX_ATTACHMENT {
                    att.push(a);
                }
            }
        }
        Some(
            mail::send(&mc, &subject, &body, att)
                .map(|_| tr!("Verstuurd naar {a}", a = mc.to.join(", "))),
        )
    } else {
        Some(Err(
            tr!("Niet gemaild: vul de mailserver en ontvanger in.").into()
        ))
    };
    Ok(AutoReport {
        folder: res.folder.clone(),
        targets: res
            .targets
            .into_iter()
            .map(|t| (t.object, t.outcome, t.jpg))
            .collect(),
        failed: res.failed,
        mail,
        subject,
        body,
    })
}

/// Komt deze nachtmap van de sequencer (er staat een voortgangsbestand in)? Geeft de naam van
/// het plan.
pub fn from_sequencer(dir: &Path) -> Option<String> {
    let cp = nachtwacht_sequence::checkpoint::Checkpoint::load(dir)?;
    Some(cp.plan_name)
}

fn load_preview(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let img = image::open(path).ok()?.thumbnail(1000, 1000).to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    Some(ctx.load_texture("automatisch-resultaat", ci, egui::TextureOptions::LINEAR))
}

fn set(sh: &mut Shared, sec: &str, key: &str, v: serde_json::Value) {
    sh.settings.section_mut(sec)[key] = v;
    let _ = sh.settings.save();
}

fn text_row(ui: &mut Ui, sh: &mut Shared, label: &str, sec: &str, key: &str, hint: &str) {
    let mut v = sh.settings.data[sec][key]
        .as_str()
        .unwrap_or("")
        .to_string();
    ui.label(RichText::new(label).color(crate::theme::DARK.muted));
    if ui
        .add(
            egui::TextEdit::singleline(&mut v)
                .hint_text(hint)
                .desired_width(f32::INFINITY),
        )
        .changed()
    {
        set(sh, sec, key, json!(v.trim()));
    }
    ui.end_row();
}

fn primary(p: &Palette, text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text)
            .strong()
            .color(egui::Color32::from_rgb(11, 11, 20)),
    )
    .fill(p.accent)
    .min_size(egui::vec2(150.0, 32.0))
}

/// Het ingebouwde deel van het tabblad.
pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let cfg = NightConfig::from_settings(&sh.settings.data["nacht"]);
    // gevonden nacht opnieuw bepalen als de map verandert of eens per minuut
    let stale = sh.auto.found.as_ref().is_none_or(|f| f.0 != cfg.folder)
        || sh.auto.found_at.is_none_or(|t| t.elapsed().as_secs() > 60);
    if stale && !sh.auto.running {
        let root = PathBuf::from(crate::files::clean(&cfg.folder));
        let f = (!cfg.folder.trim().is_empty())
            .then(|| night::pick_folder(&root))
            .flatten()
            .map(|d| {
                let n = night::newest_frame(&d).1;
                let done = night::already_done(&d);
                let seq = from_sequencer(&d);
                (d, n, done, seq)
            });
        sh.auto.found = Some((cfg.folder.clone(), f));
        sh.auto.found_at = Some(std::time::Instant::now());
    }

    ui.columns(2, |cols| {
        let (l, r) = cols.split_at_mut(1);
        egui::ScrollArea::vertical()
            .id_salt("auto-links")
            .auto_shrink([false, false])
            .show(&mut l[0], |ui| {
                night_card(ui, p, sh, &cfg);
                ui.add_space(8.0);
                finish_card(ui, p, sh, &cfg);
                ui.add_space(8.0);
                mail_card(ui, p, sh, &cfg);
            });
        egui::ScrollArea::vertical()
            .id_salt("auto-rechts")
            .auto_shrink([false, false])
            .show(&mut r[0], |ui| right_column(ui, p, sh, &cfg, &ctx));
    });
}

fn right_column(ui: &mut Ui, p: &Palette, sh: &mut Shared, cfg: &NightConfig, ctx: &egui::Context) {
    {
        let ctx = ctx.clone();
        ui.horizontal(|ui| {
            let can = !sh.auto.running && !cfg.folder.trim().is_empty();
            if ui
                .add_enabled(can, primary(p, tr!("Nu verwerken")))
                .on_disabled_hover_text(tr!("Kies eerst de map met opnames"))
                .clicked()
            {
                sh.auto_run(&ctx, false, tr!("met de hand gestart"));
            }
            if ui
                .add_enabled(can, egui::Button::new(tr!("Opnieuw")))
                .on_hover_text(tr!("Ook als deze nacht al verwerkt is"))
                .clicked()
            {
                sh.auto_run(&ctx, true, tr!("opnieuw, met de hand gestart"));
            }
            if let Some((_, Some((d, ..)))) = &sh.auto.found {
                if ui.button(tr!("Map openen")).clicked() {
                    crate::stack_page::open_folder(d);
                }
            }
        });
        if let Some(e) = &sh.auto.error {
            ui.label(RichText::new(e).color(p.critical));
        }
        ui.add_space(6.0);
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, tr!("VOORTGANG"));
            egui::ScrollArea::vertical()
                .id_salt("auto-log")
                .max_height(200.0)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    if sh.auto.log.is_empty() {
                        ui.label(RichText::new(tr!("Nog niets gestart.")).color(p.muted));
                    }
                    for l in &sh.auto.log {
                        ui.add(
                            egui::Label::new(
                                RichText::new(l)
                                    .family(egui::FontFamily::Monospace)
                                    .size(12.0),
                            )
                            .truncate(),
                        );
                    }
                    if sh.auto.running {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                RichText::new(tr!("Bezig… een volle nacht kan een tijd duren."))
                                    .color(p.muted),
                            );
                        });
                    }
                });
        });
        ui.add_space(8.0);
        result_card(ui, p, sh);
    }
}

fn night_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, cfg: &NightConfig) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("AUTOMATISCHE NACHT"));
        let mut on = cfg.enabled;
        if check(ui, p, &mut on, tr!("Elke nacht vanzelf verwerken")).changed() {
            set(sh, "nacht", "aan", json!(on));
        }
        ui.add_space(4.0);
        let folder_label = if sh.settings.nina_enabled() {
            tr!("Map waarin NINA de opnames bewaart")
        } else {
            tr!("Map met je opnames (de opnamemap van de sequencer)")
        };
        ui.label(RichText::new(folder_label).color(p.muted));
        let hint = if sh.settings.nina_enabled() {
            tr!("bv. D:\\Astro\\NINA")
        } else {
            tr!("bv. D:\\Astro\\opnames")
        };
        ui.horizontal(|ui| {
            let mut f = cfg.folder.clone();
            let r = ui.add(
                egui::TextEdit::singleline(&mut f)
                    .hint_text(hint)
                    .desired_width(ui.available_width() - 90.0),
            );
            let mut changed = r.changed();
            if ui.button(tr!("Bladeren…")).clicked() {
                if let Some(d) = crate::files::pick_folder(&f) {
                    f = d;
                    changed = true;
                }
            }
            if changed {
                set(sh, "nacht", "map", json!(crate::files::clean(&f)));
                sh.auto.found = None;
            }
        });
        match &sh.auto.found {
            Some((_, Some((d, n, done, seq)))) => {
                let name = d.file_name().unwrap_or_default().to_string_lossy();
                ui.horizontal_wrapped(|ui| {
                    dot(ui, if *done { p.good } else { p.accent });
                    ui.label(
                        RichText::new(if *done {
                            tr!(
                                "Laatste nacht: {a} ({n} opnames) · al verwerkt",
                                a = name,
                                n = n
                            )
                        } else {
                            tr!(
                                "Laatste nacht: {a} ({n} opnames) · nog niet verwerkt",
                                a = name,
                                n = n
                            )
                        })
                        .size(12.0),
                    );
                    if let Some(plan) = seq {
                        ui.label(
                            RichText::new(tr!("· van de sequencer (plan {a})", a = plan.clone()))
                                .size(12.0)
                                .color(p.muted),
                        );
                    }
                });
            }
            Some((f, None)) if !f.is_empty() => {
                ui.label(
                    RichText::new(tr!("Geen opnames gevonden in deze map."))
                        .size(12.0)
                        .color(p.warning),
                );
            }
            _ => {}
        }
        ui.add_space(6.0);
        ui.label(RichText::new(tr!("Starten")).color(p.muted));
        let mut trig = cfg.trigger;
        let mut changed = false;
        // zonder NINA-koppeling betekenen dezelfde keuzes: na de eigen sequencer
        let nina_on = sh.settings.nina_enabled();
        let (both, only) = if nina_on {
            (
                tr!("Zodra NINA of de sequencer klaar is, anders op de vaste tijd"),
                tr!("Alleen zodra NINA (montering geparkeerd) of de sequencer klaar is"),
            )
        } else {
            (
                tr!("Zodra de sequencer klaar is, anders op de vaste tijd"),
                tr!("Alleen zodra de sequencer klaar is"),
            )
        };
        changed |= ui.radio_value(&mut trig, Trigger::Both, both).changed();
        changed |= ui.radio_value(&mut trig, Trigger::Nina, only).changed();
        changed |= ui
            .radio_value(&mut trig, Trigger::Time, tr!("Alleen op de vaste tijd"))
            .changed();
        if changed {
            let k = match trig {
                Trigger::Both => "beide",
                Trigger::Nina => "nina",
                Trigger::Time => "tijd",
            };
            set(sh, "nacht", "start", json!(k));
        }
        ui.horizontal(|ui| {
            ui.label(tr!("Vaste tijd"));
            let mut t = sh.settings.data["nacht"]["tijd"]
                .as_str()
                .unwrap_or(&cfg.time)
                .to_string();
            let ok = night::parse_hm(&t).is_some();
            let r = ui.add(
                egui::TextEdit::singleline(&mut t)
                    .desired_width(64.0)
                    .text_color(if ok { p.ink } else { p.warning }),
            );
            if r.changed() {
                set(sh, "nacht", "tijd", json!(t.trim()));
            }
            ui.label(
                RichText::new(tr!("(UU:MM, tot vier uur later ingehaald)"))
                    .size(11.5)
                    .color(p.muted),
            );
        });
        if matches!(cfg.trigger, Trigger::Nina | Trigger::Both) {
            let text = if nina_on {
                tr!(
                    "Nightgazer vraagt NINA elke halve minuut of de montering geparkeerd is. Zet \
                     aan het eind van je NINA-sequence dus 'Park Scope'."
                )
            } else {
                tr!(
                    "Start zodra een nacht van het tabblad Sequentie afgelopen is. Staat in het \
                     plan de eindactie 'verwerken' aan, dan verwerkt de sequencer zelf en wacht \
                     dit tabblad niet nog een keer."
                )
            };
            ui.label(RichText::new(text).size(11.5).color(p.muted));
        }
        ui.add_space(6.0);
        task_row(ui, p, sh, cfg);
    });
}

/// Windows Taakplanner: dezelfde verwerking als de app dicht is.
fn task_row(ui: &mut Ui, p: &Palette, sh: &mut Shared, cfg: &NightConfig) {
    let cli = std::env::current_exe().ok().and_then(|e| {
        e.parent().map(|d| {
            d.join(if cfg!(windows) {
                "nachtwacht-cli.exe"
            } else {
                "nachtwacht-cli"
            })
        })
    });
    ui.label(
        RichText::new(tr!(
            "Is Nightgazer 's ochtends dicht? Zet dan een taak in de Windows Taakplanner; die \
             draait op de vaste tijd 'nachtwacht-cli nacht'. Een nacht die de app al deed, \
             slaat hij over."
        ))
        .size(11.5)
        .color(p.muted),
    );
    ui.horizontal(|ui| {
        let can = cfg!(windows) && cli.as_ref().is_some_and(|c| c.exists());
        let why = if cfg!(windows) {
            tr!("nachtwacht-cli.exe staat niet naast Nightgazer")
        } else {
            tr!("Alleen op Windows; gebruik op Linux cron met 'nachtwacht-cli nacht'")
        };
        if ui
            .add_enabled(can, egui::Button::new(tr!("Taak aanmaken")))
            .on_disabled_hover_text(why)
            .clicked()
        {
            let cli = cli.clone().unwrap_or_default();
            let tr_arg = format!("\"{}\" nacht", cli.display());
            let res = schtasks(&[
                "/Create", "/F", "/SC", "DAILY", "/ST", &cfg.time, "/TN", TASK, "/TR", &tr_arg,
            ]);
            sh.auto.task_msg = Some(match res {
                Ok(_) => (
                    tr!(
                        "Taak '{a}' staat elke dag om {b}.",
                        a = TASK,
                        b = cfg.time.clone()
                    ),
                    false,
                ),
                Err(e) => (e, true),
            });
        }
        if ui
            .add_enabled(cfg!(windows), egui::Button::new(tr!("Taak verwijderen")))
            .clicked()
        {
            sh.auto.task_msg = Some(match schtasks(&["/Delete", "/F", "/TN", TASK]) {
                Ok(_) => (tr!("Taak verwijderd.").into(), false),
                Err(e) => (e, true),
            });
        }
    });
    if let Some((m, err)) = &sh.auto.task_msg {
        ui.label(
            RichText::new(m)
                .size(12.0)
                .color(if *err { p.warning } else { p.good }),
        );
    }
}

const TASK: &str = "Nightgazer automatische nacht";

fn schtasks(args: &[&str]) -> Result<String, String> {
    let mut c = std::process::Command::new("schtasks");
    c.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string()
        + String::from_utf8_lossy(&out.stderr).trim();
    if out.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

fn finish_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, cfg: &NightConfig) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("STAPELEN"));
        let o = crate::stack_page::stack_options(&sh.settings);
        let on_off = |b: bool| if b { tr!("aan") } else { tr!("uit") };
        ui.label(
            RichText::new(tr!(
                "Cosmetisch {a} · lokale normalisatie {b} · drizzle {c}",
                a = on_off(!o.cosmetic.is_off()),
                b = on_off(o.local_norm.is_some()),
                c = o
                    .drizzle
                    .map(|d| d.label())
                    .unwrap_or_else(|| tr!("uit").into())
            ))
            .size(12.0),
        );
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr!("Dezelfde opties als in het tabblad Stapelen."))
                    .size(11.5)
                    .color(p.muted),
            );
            if crate::widgets::compact(ui, tr!("Aanpassen")).clicked() {
                sh.goto = Some(crate::Page::Stack);
            }
        });
        ui.add_space(8.0);
        section(ui, p, tr!("AFWERKEN"));
        let mut fin = cfg.finish;
        if check(
            ui,
            p,
            &mut fin,
            tr!("Na het stapelen afwerken tot een JPG en TIFF"),
        )
        .changed()
        {
            set(sh, "nacht", "afwerken", json!(fin));
        }
        let names: Vec<String> = sh.edit_workflows().into_iter().map(|w| w.0).collect();
        let std_label = tr!("Standaardafwerking");
        let shown = if cfg.workflow.is_empty() {
            std_label.to_string()
        } else {
            cfg.workflow.clone()
        };
        ui.add_enabled_ui(cfg.finish, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr!("Werkstroom"));
                egui::ComboBox::from_id_salt("auto-werkstroom")
                    .selected_text(shown)
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(cfg.workflow.is_empty(), std_label)
                            .clicked()
                        {
                            set(sh, "nacht", "werkstroom", json!(""));
                        }
                        for n in &names {
                            if ui.selectable_label(&cfg.workflow == n, n).clicked() {
                                set(sh, "nacht", "werkstroom", json!(n));
                            }
                        }
                    });
            });
            let text = if cfg.workflow.is_empty() {
                tr!(
                    "Achtergrond, kleurbalans, lichte ruisreductie, stretch (HDR-stretch als er \
                     korte en lange subs zijn samengevoegd), iets meer kleur en 2% van de randen \
                     eraf. Een eigen werkstroom (bv. met rijbanding voor de 6D) maak en bewaar je \
                     in Bewerken > Scripts."
                )
            } else {
                tr!("Je eigen werkstroom uit Bewerken, op het volle beeld.")
            };
            ui.label(RichText::new(text).size(11.5).color(p.muted));
        });
    });
}

fn mail_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, cfg: &NightConfig) {
    let ctx = ui.ctx().clone();
    if !sh.auto.pw_loaded {
        sh.auto.pw = mail::reveal(
            sh.settings.data["mail"]["wachtwoord"]
                .as_str()
                .unwrap_or(""),
        );
        sh.auto.pw_loaded = true;
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("E-MAIL"));
        let mut m = cfg.mail;
        if check(ui, p, &mut m, tr!("Het eindbeeld mailen")).changed() {
            set(sh, "nacht", "mailen", json!(m));
        }
        ui.horizontal(|ui| {
            ui.label(tr!("Dienst"));
            egui::ComboBox::from_id_salt("mail-dienst")
                .selected_text(tr!("Kies om in te vullen…"))
                .width(200.0)
                .show_ui(ui, |ui| {
                    for (name, server, port, sec) in mail::PROVIDERS {
                        if ui.selectable_label(false, name).clicked() {
                            set(sh, "mail", "server", json!(server));
                            set(sh, "mail", "poort", json!(port));
                            set(sh, "mail", "beveiliging", json!(sec.key()));
                        }
                    }
                });
        });
        egui::Grid::new("mail-grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .min_col_width(90.0)
            .show(ui, |ui| {
                text_row(ui, sh, tr!("Server"), "mail", "server", "smtp.gmail.com");
                ui.label(RichText::new(tr!("Poort")).color(p.muted));
                ui.horizontal(|ui| {
                    let sec = Security::from_key(
                        sh.settings.data["mail"]["beveiliging"].as_str().unwrap_or(""),
                    );
                    let mut port = sh.settings.data["mail"]["poort"]
                        .as_u64()
                        .unwrap_or(sec.default_port() as u64) as u32;
                    if ui
                        .add(egui::DragValue::new(&mut port).range(1..=65535))
                        .changed()
                    {
                        set(sh, "mail", "poort", json!(port));
                    }
                    let mut s = sec;
                    egui::ComboBox::from_id_salt("mail-beveiliging")
                        .selected_text(match s {
                            Security::StartTls => "STARTTLS",
                            Security::Tls => "SSL/TLS",
                            Security::None => tr!("geen"),
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut s, Security::StartTls, "STARTTLS");
                            ui.selectable_value(&mut s, Security::Tls, "SSL/TLS");
                            ui.selectable_value(&mut s, Security::None, tr!("geen"));
                        });
                    if s != sec {
                        set(sh, "mail", "beveiliging", json!(s.key()));
                        set(sh, "mail", "poort", json!(s.default_port()));
                    }
                });
                ui.end_row();
                text_row(ui, sh, tr!("Gebruiker"), "mail", "gebruiker", "naam@gmail.com");
                ui.label(RichText::new(tr!("Wachtwoord")).color(p.muted));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut sh.auto.pw)
                            .password(true)
                            .hint_text(tr!("app-wachtwoord"))
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    let pw = sh.auto.pw.clone();
                    mail::set_password(sh.settings.section_mut("mail"), &pw);
                    let _ = sh.settings.save();
                }
                ui.end_row();
                text_row(ui, sh, tr!("Van"), "mail", "van", tr!("leeg = gebruiker"));
                text_row(ui, sh, tr!("Naar"), "mail", "aan", tr!("adres; meerdere met komma's"));
            });
        ui.label(
            RichText::new(if cfg!(windows) {
                tr!("Bij Gmail heb je een app-wachtwoord nodig (Google-account > Beveiliging > App-wachtwoorden). Het wachtwoord wordt versleuteld bewaard; alleen jouw Windows-account kan het lezen.")
            } else {
                tr!("Bij Gmail heb je een app-wachtwoord nodig (Google-account > Beveiliging > App-wachtwoorden). Laat het veld leeg om de omgevingsvariabele ASTRO_SMTP_PASSWORD te gebruiken.")
            })
            .size(11.5)
            .color(p.muted),
        );
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!sh.auto.mail_testing, egui::Button::new(tr!("Testmail sturen")))
                .clicked()
            {
                sh.auto_test_mail(&ctx);
            }
            if sh.auto.mail_testing {
                ui.spinner();
            }
            match &sh.auto.mail_test {
                Some(Ok(m)) => {
                    ui.label(RichText::new(m).size(12.0).color(p.good));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(e).size(12.0).color(p.warning));
                }
                None => {}
            }
        });
    });
}

fn result_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let Some(r) = sh.auto.report.clone() else {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section(ui, p, tr!("LAATSTE RESULTAAT"));
            ui.label(
                RichText::new(tr!(
                    "Nog niets verwerkt. Na een nacht staat hier het eindbeeld, met per object \
                     hoeveel subs er gebruikt zijn."
                ))
                .color(p.muted),
            );
        });
        return;
    };
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("LAATSTE RESULTAAT"));
        if let Some(plan) = from_sequencer(&r.folder) {
            ui.label(
                RichText::new(tr!(
                    "Nacht {a}, opgenomen door de sequencer (plan {b})",
                    a = r
                        .folder
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string(),
                    b = plan
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        if let Some((_, tex)) = &sh.auto.preview {
            ui.add(
                egui::Image::new(tex)
                    .max_width(ui.available_width())
                    .max_height(300.0)
                    .corner_radius(4.0),
            );
        }
        for (obj, o, jpg) in &r.targets {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(obj.clone().unwrap_or_else(|| tr!("zonder naam").into()))
                        .strong(),
                );
                ui.label(
                    RichText::new(tr!(
                        "{u} van {n} subs · {h} h{x}",
                        u = o.used,
                        n = o.total,
                        h = format!("{:.1}", o.integration / 3600.0),
                        x = if o.hdr { " · HDR" } else { "" }
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !o.filters.is_empty()
                        && crate::widgets::compact(ui, tr!("Combineren"))
                            .on_hover_text(tr!("De masters per filter in het tabblad Combineren zetten (RGB, LRGB of een smalbandpalet)"))
                            .clicked()
                    {
                        sh.combine_from_outcome(&ctx, o);
                        sh.goto = Some(crate::Page::Combine);
                    }
                    if crate::widgets::compact(ui, tr!("Bewerken")).clicked() {
                        sh.edit.path = o.stack.display().to_string();
                        sh.edit_open(&ctx);
                        sh.goto = Some(crate::Page::Edit);
                    }
                    if let Some(j) = jpg {
                        if crate::widgets::compact(ui, tr!("Bekijken")).clicked() {
                            if let Some(t) = load_preview(&ctx, j) {
                                sh.auto.preview = Some((j.clone(), t));
                            }
                        }
                    }
                });
            });
        }
        for (obj, o, _) in &r.targets {
            if o.filters.is_empty() {
                continue;
            }
            if r.targets.len() > 1 {
                ui.label(
                    RichText::new(obj.clone().unwrap_or_else(|| tr!("zonder naam").into()))
                        .size(12.0)
                        .strong(),
                );
            }
            for l in o.filter_lines() {
                ui.label(RichText::new(l).size(12.0).color(p.muted));
            }
        }
        for (name, why) in &r.failed {
            ui.label(
                RichText::new(tr!(
                    "Niet gelukt: {a} ({b})",
                    a = name.clone(),
                    b = why.clone()
                ))
                .size(12.0)
                .color(p.warning),
            );
        }
        match &r.mail {
            Some(Ok(m)) => {
                ui.label(
                    RichText::new(format!("E-mail: {m}"))
                        .size(12.0)
                        .color(p.good),
                );
            }
            Some(Err(e)) => {
                ui.label(
                    RichText::new(format!("E-mail: {e}"))
                        .size(12.0)
                        .color(p.warning),
                );
            }
            None => {}
        }
        ui.horizontal(|ui| {
            if crate::widgets::compact(ui, tr!("Map openen")).clicked() {
                crate::stack_page::open_folder(&r.folder.join(session::OUT_DIR));
            }
        });
    });
    if let Some((_, o, _)) = r.targets.first() {
        ui.add_space(8.0);
        crate::stack_page::quality_card(ui, p, o);
    }
}
