//! Scherm "Pipeline": de bestaande astro-pipeline (Python + Siril) starten, het logboek live
//! volgen en het nieuwste resultaat bekijken.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_core::pipeline::{latest_result, read_work_dir};
use nachtwacht_i18n::tr;
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct PipelineState {
    pub log: String,
    pub child: Option<Arc<Mutex<std::process::Child>>>,
    pub preview: Option<(PathBuf, egui::TextureHandle)>,
    pub checked: bool,
    pub no_mail: bool,
}

fn python(sh: &Shared) -> String {
    match sh.settings.data["pipeline"]["python"].as_str() {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => if cfg!(windows) { "python" } else { "python3" }.to_string(),
    }
}

fn work_dir(sh: &Shared, folder: &str) -> Option<PathBuf> {
    match sh.settings.data["pipeline"]["work_dir"].as_str() {
        Some(w) if !w.is_empty() => Some(PathBuf::from(w)),
        _ if !folder.is_empty() => read_work_dir(Path::new(folder)),
        _ => None,
    }
}

fn load_preview(ctx: &egui::Context, path: &Path) -> Option<egui::TextureHandle> {
    let img = image::open(path).ok()?.thumbnail(900, 900).to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.as_raw(),
    );
    Some(ctx.load_texture("pipeline-resultaat", ci, egui::TextureOptions::LINEAR))
}

fn start(sh: &mut Shared, ctx: &egui::Context, folder: &str, cmd: &str) {
    let dir = PathBuf::from(folder);
    if !dir.join("astro_pipeline").exists() {
        sh.pipeline.log.push_str(tr!(
            "⚠ In deze map staat geen astro_pipeline. Kies de juiste map.\n"
        ));
        return;
    }
    let mut args = vec!["-m", "astro_pipeline", cmd, "--config", "config.yaml"];
    if cmd == "run" && sh.pipeline.no_mail {
        args.push("--geen-email");
    }
    let py = python(sh);
    sh.pipeline
        .log
        .push_str(&format!("▶ {py} {}\n", args.join(" ")));
    let mut c = Command::new(&py);
    c.args(&args)
        .current_dir(&dir)
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // geen los consolevenster
    }
    match c.spawn() {
        Ok(mut child) => {
            let out = child.stdout.take();
            let err = child.stderr.take();
            let child = Arc::new(Mutex::new(child));
            sh.pipeline.child = Some(child.clone());
            for stream in [
                out.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
                err.map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            ]
            .into_iter()
            .flatten()
            {
                let tx = sh.tx.clone();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(stream).lines().map_while(Result::ok) {
                        let _ = tx.send(Msg::PipelineLine(line));
                        ctx.request_repaint();
                    }
                });
            }
            let tx = sh.tx.clone();
            let ctx = ctx.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let status = child.lock().unwrap().try_wait();
                match status {
                    Ok(Some(s)) => {
                        let _ = tx.send(Msg::PipelineDone(s.code().unwrap_or(-1)));
                        ctx.request_repaint();
                        break;
                    }
                    Ok(None) => continue,
                    Err(_) => {
                        let _ = tx.send(Msg::PipelineDone(-1));
                        break;
                    }
                }
            });
        }
        Err(e) => sh
            .pipeline
            .log
            .push_str(&tr!("⚠ Starten mislukt: {e}\n", e = e)),
    }
}

/// Tabblad *Automatisch*: de ingebouwde automatische nacht, of de oude astro-pipeline.
pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    page_header(
        ui,
        p,
        tr!("Automatisch"),
        tr!("Na de nacht vanzelf stapelen, afwerken en mailen"),
    );
    let legacy = sh.settings.data["nacht"]["modus"].as_str() == Some("siril");
    let mut sel = legacy;
    // rustige keuze: de oude Siril-pipeline blijft bereikbaar, maar valt niet op
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr!("Verwerken met"))
                .size(12.5)
                .color(p.muted),
        );
        segmented(
            ui,
            p,
            &mut sel,
            &[
                (false, tr!("Nightgazer (ingebouwd)")),
                (true, tr!("astro-pipeline (Python + Siril)")),
            ],
        );
    });
    if sel != legacy {
        sh.settings.section_mut("nacht")["modus"] = json!(if sel { "siril" } else { "ingebouwd" });
        let _ = sh.settings.save();
    }
    ui.add_space(12.0);
    if sel {
        help_text(
            ui,
            p,
            tr!(
                "De oude pipeline uit oktober: sorteert, kalibreert en stapelt met Siril en mailt het \
                 resultaat. De ingebouwde versie doet hetzelfde zonder Python en Siril, met HDR en je \
                 eigen werkstroom."
            ),
        );
        ui.add_space(8.0);
        legacy_body(ui, p, sh);
    } else {
        crate::auto_page::show(ui, p, sh);
    }
}

fn legacy_body(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let mut folder = sh.settings.data["pipeline"]["folder"]
        .as_str()
        .unwrap_or("")
        .to_string();
    ui.horizontal(|ui| {
        ui.label(tr!("Pipeline-map:"));
        let r = ui.add(
            egui::TextEdit::singleline(&mut folder)
                .hint_text(tr!("Map van astro-pipeline (waar config.yaml staat)"))
                .desired_width(ui.available_width() - 110.0),
        );
        let mut changed = r.changed();
        if normal(ui, p, tr!("Bladeren…")).clicked() {
            if let Some(d) = crate::files::pick_folder(&folder) {
                folder = d;
                changed = true;
            }
        }
        if changed {
            folder = crate::files::clean(&folder);
            sh.settings.section_mut("pipeline")["folder"] = json!(folder.trim());
            let _ = sh.settings.save();
            sh.pipeline.checked = false;
        }
    });
    let running = sh.pipeline.child.is_some();
    let has_config = !folder.trim().is_empty()
        && std::path::Path::new(folder.trim())
            .join("config.yaml")
            .exists();
    if !folder.trim().is_empty() && !has_config {
        ui.add_space(4.0);
        notice(
            ui,
            p,
            NoticeKind::Warning,
            tr!("In deze map staat geen config.yaml. Kies de map van astro-pipeline."),
            None,
        );
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let can = !running && has_config;
        let why = if running {
            tr!("De pipeline draait al")
        } else {
            tr!("Kies eerst de map van astro-pipeline (waar config.yaml staat)")
        };
        if btn(ui, p, BtnKind::Primary, can, tr!("Pipeline nu draaien"))
            .on_disabled_hover_text(why)
            .clicked()
        {
            start(sh, ui.ctx(), folder.trim(), "run");
        }
        if btn(ui, p, BtnKind::Normal, can, tr!("Alleen sorteren"))
            .on_disabled_hover_text(why)
            .clicked()
        {
            start(sh, ui.ctx(), folder.trim(), "sort");
        }
        if btn(ui, p, BtnKind::Normal, can, tr!("Testmail"))
            .on_disabled_hover_text(why)
            .clicked()
        {
            start(sh, ui.ctx(), folder.trim(), "test-email");
        }
        if btn(ui, p, BtnKind::Danger, running, tr!("Stoppen"))
            .on_disabled_hover_text(tr!("Er draait niets"))
            .clicked()
        {
            if let Some(c) = &sh.pipeline.child {
                let _ = c.lock().unwrap().kill();
            }
        }
        check(ui, p, &mut sh.pipeline.no_mail, tr!("Geen e-mail sturen"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if normal(ui, p, tr!("Resultatenmap openen")).clicked() {
                if let Some(wd) = work_dir(sh, folder.trim()).filter(|w| w.exists()) {
                    let opener = if cfg!(windows) {
                        "explorer"
                    } else {
                        "xdg-open"
                    };
                    let _ = Command::new(opener).arg(wd).spawn();
                }
            }
        });
    });
    if !sh.pipeline.checked {
        sh.pipeline.checked = true;
        if let Some(res) = work_dir(sh, folder.trim()).and_then(|w| latest_result(&w)) {
            if sh.pipeline.preview.as_ref().is_none_or(|p| p.0 != res) {
                if let Some(t) = load_preview(ui.ctx(), &res) {
                    sh.pipeline.preview = Some((res, t));
                }
            }
        }
    }
    if running {
        ui.add_space(8.0);
        crate::fx::progress_bar(ui, p, None, tr!("De pipeline draait…"));
    }
    ui.add_space(8.0);
    let h = (ui.available_height() - 10.0).max(360.0);
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(egui::vec2(w * 0.62, h), td, |ui| {
            card(p).show(ui, |ui| {
                ui.set_min_height(h - 30.0);
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(if sh.pipeline.log.is_empty() {
                                tr!("Nog niets gestart.")
                            } else {
                                &sh.pipeline.log
                            })
                            .monospace()
                            .size(12.0),
                        );
                    });
            });
        });
        ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), h), td, |ui| {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("LAATSTE RESULTAAT"));
                match &sh.pipeline.preview {
                    Some((path, tex)) => {
                        ui.add(
                            egui::Image::new(tex)
                                .max_width(ui.available_width())
                                .max_height(h - 90.0),
                        );
                        ui.label(
                            RichText::new(path.file_name().unwrap_or_default().to_string_lossy())
                                .color(p.muted),
                        );
                    }
                    None => {
                        help_text(ui, p, tr!("Nog geen resultaat gevonden"));
                    }
                }
            });
        });
    });
}
