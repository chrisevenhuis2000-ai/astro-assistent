//! Camera: belichten (één keer of continu), voortgang, het laatste beeld met statistiek, en
//! elke opname bewaren als 16-bit FITS (of, bij een Canon, als het originele CR2, als FITS of
//! allebei). Verwerken en bewaren gebeurt in een werkthread.

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use eframe::egui::{ColorImage, TextureHandle};
use nachtwacht_devices::capture::{self, CaptureInfo, FrameStats, SaveFormat};
use nachtwacht_devices::{CameraState, Exposure, Frame, GainMode};
use nachtwacht_imaging::stretch::{auto_stf, StfLut, StfParams};
use nachtwacht_imaging::Image;

use super::*;
use crate::theme::is_red;

/// Belichtingstijden voor de snelknoppen (seconden).
const PRESETS: [f64; 9] = [0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0];
/// Deelbeeld: percentage van breedte en hoogte, rond het midden.
const CROPS: [u8; 4] = [100, 50, 25, 10];
/// Langste zijde van het schermbeeld.
const PREVIEW_SIDE: usize = 1600;

/// Een verwerkte opname, klaar om te tonen.
pub struct Processed {
    pub preview: Image,
    pub stf: Vec<StfParams>,
    pub stats: FrameStats,
    pub size: (u32, u32),
    pub exposure_s: f64,
    pub light: bool,
    pub bin: u8,
    pub gain: Option<String>,
    pub start: DateTime<Utc>,
    pub arcsec_px: Option<f64>,
}

pub struct CameraUi {
    pub seconds: f64,
    pub gain: Option<i32>,
    pub offset: Option<i32>,
    pub bin: u8,
    pub light: bool,
    pub crop_pct: u8,
    pub object: String,
    pub save: bool,
    pub save_dir: String,
    pub looping: bool,
    pub cooler_target: f64,
    waiting: bool,
    started: Option<Instant>,
    frames_before: u64,
    pending_info: Option<CaptureInfo>,
    processing: bool,
    queued: Option<Arc<Frame>>,
    /// Het laatst binnengekomen beeld (voor "Los laatste opname op").
    pub last_frame: Option<Arc<Frame>>,
    pub processed: Option<Processed>,
    tex: Option<TextureHandle>,
    red_drawn: bool,
    dirty: bool,
    pub zoom: Zoom,
    pub last_saved: Option<Result<String, String>>,
}

impl Default for CameraUi {
    fn default() -> Self {
        Self {
            seconds: 2.0,
            gain: None,
            offset: None,
            bin: 1,
            light: true,
            crop_pct: 100,
            object: String::new(),
            save: false,
            save_dir: String::new(),
            looping: false,
            cooler_target: -10.0,
            waiting: false,
            started: None,
            frames_before: 0,
            pending_info: None,
            processing: false,
            queued: None,
            last_frame: None,
            processed: None,
            tex: None,
            red_drawn: false,
            dirty: false,
            zoom: Zoom::default(),
            last_saved: None,
        }
    }
}

impl CameraUi {
    pub fn load(&mut self, a: &serde_json::Value) {
        let b = &a["belichting"];
        self.seconds = b["seconden"].as_f64().unwrap_or(2.0);
        self.gain = b["gain"].as_i64().map(|g| g as i32);
        self.offset = b["offset"].as_i64().map(|g| g as i32);
        self.bin = b["bin"].as_u64().unwrap_or(1).clamp(1, 8) as u8;
        self.light = b["licht"].as_bool().unwrap_or(true);
        self.crop_pct = b["deelbeeld"].as_u64().unwrap_or(100).clamp(1, 100) as u8;
        self.save = a["opnames_bewaren"].as_bool().unwrap_or(false);
        self.save_dir = a["opslaan_map"].as_str().unwrap_or_default().to_string();
        self.cooler_target = b["koeling"].as_f64().unwrap_or(-10.0);
    }

    pub fn store(&self, a: &mut serde_json::Value) {
        a["belichting"] = json!({
            "seconden": self.seconds,
            "gain": self.gain,
            "offset": self.offset,
            "bin": self.bin,
            "licht": self.light,
            "deelbeeld": self.crop_pct,
            "koeling": self.cooler_target,
        });
        a["opnames_bewaren"] = json!(self.save);
        a["opslaan_map"] = json!(self.save_dir);
    }

    /// Bezig met een opname (of een reeks)?
    pub fn busy(&self) -> bool {
        self.waiting || self.looping
    }
}

/// Voorbeeld en statistiek van een opname (werkthread).
fn process(f: &Frame, max_adu: u32, focal: Option<f64>, gain: Option<String>) -> Processed {
    let preview = capture::preview(f, PREVIEW_SIDE);
    let stf = (0..preview.channels)
        .map(|c| auto_stf(preview.plane(c), -2.8, 0.25))
        .collect();
    Processed {
        stats: capture::stats(f, max_adu),
        preview,
        stf,
        size: (f.width, f.height),
        exposure_s: f.exposure_s,
        light: f.light,
        bin: f.bin,
        gain: gain.or_else(|| f.gain.map(|g| format!("gain {g}"))),
        start: f.start,
        arcsec_px: capture::arcsec_per_px(f, focal),
    }
}

/// Schermbeeld met de automatische stretch; in de rode modus alleen rood.
fn render(pr: &Processed, red: bool) -> ColorImage {
    let img = &pr.preview;
    let luts: Vec<StfLut> = (0..img.channels)
        .map(|c| StfLut::new(pr.stf[c.min(pr.stf.len() - 1)]))
        .collect();
    let n = img.plane_len();
    let mut rgba = Vec::with_capacity(n * 4);
    let to8 = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    for i in 0..n {
        let v: [f32; 3] = if img.channels >= 3 {
            [0, 1, 2].map(|c| luts[c].get(img.plane(c)[i]))
        } else {
            [luts[0].get(img.data[i]); 3]
        };
        if red {
            rgba.extend([to8((v[0] + v[1] + v[2]) / 3.0), 0, 0, 255]);
        } else {
            rgba.extend([to8(v[0]), to8(v[1]), to8(v[2]), 255]);
        }
    }
    ColorImage::from_rgba_unmultiplied([img.width, img.height], &rgba)
}

impl Shared {
    /// Start één belichting met de instellingen van het formulier.
    pub fn cam_expose(&mut self) {
        // de camera is van de sequencer zolang er een nacht loopt
        if self.seq.running() || self.devices.focus.owns_camera() {
            return;
        }
        let Some(hub) = self.devices.hub().cloned() else {
            return;
        };
        let snap = hub.snapshot();
        let Some(caps) = snap.camera.as_ref().and_then(|c| c.caps.clone()) else {
            return;
        };
        let c = &mut self.devices.cam;
        let lo = caps.exposure_min_s.max(0.0);
        let hi = if caps.exposure_max_s > lo {
            caps.exposure_max_s
        } else {
            3600.0
        };
        let seconds = c.seconds.clamp(lo, hi);
        let bin = c.bin.clamp(1, caps.max_bin.max(1));
        let subframe = (c.crop_pct < 100).then(|| {
            let (w, h) = (
                (caps.width as u64 * c.crop_pct as u64 / 100) as u32,
                (caps.height as u64 * c.crop_pct as u64 / 100) as u32,
            );
            let (w, h) = (
                w.max(16) / bin as u32 * bin as u32,
                h.max(16) / bin as u32 * bin as u32,
            );
            ((caps.width - w) / 2, (caps.height - h) / 2, w, h)
        });
        let gain = match caps.gain {
            GainMode::None => None,
            _ => c.gain,
        };
        let e = Exposure {
            seconds,
            light: c.light,
            bin,
            gain,
            offset: caps.offset_range.and(c.offset),
            subframe,
        };
        let mut info = CaptureInfo::from_snapshot(&snap).with_settings(&self.settings);
        info.object = Some(c.object.trim().to_string()).filter(|o| !o.is_empty());
        c.pending_info = Some(info);
        c.waiting = true;
        c.started = Some(Instant::now());
        c.frames_before = snap.frame_count;
        hub.expose(e);
    }

    pub(super) fn cam_tick(&mut self, ctx: &egui::Context, hub: &Arc<DeviceHub>) {
        if let Some(f) = hub.take_frame() {
            let snap = &self.devices.snap;
            let max_adu = snap
                .camera
                .as_ref()
                .and_then(|c| c.caps.as_ref())
                .map(|c| c.max_adu)
                .unwrap_or(0);
            let c = &mut self.devices.cam;
            c.waiting = false;
            c.last_frame = Some(f.clone());
            let info = c.pending_info.take().unwrap_or_else(|| {
                let mut i =
                    CaptureInfo::from_snapshot(&self.devices.snap).with_settings(&self.settings);
                i.object =
                    Some(self.devices.cam.object.trim().to_string()).filter(|o| !o.is_empty());
                i
            });
            // een beeld van de sequencer: die bewaart zelf (nooit dubbel bewaren of doorlussen)
            // ook een beeld van het scherpstellen wordt niet bewaard
            let seq = self.seq.running() || self.devices.focus.owns_camera();
            let c = &mut self.devices.cam;
            if seq {
                c.looping = false;
            }
            if c.save && !seq {
                let dir = PathBuf::from(crate::files::clean(&c.save_dir));
                let (f2, info2) = (f.clone(), info.clone());
                // met een origineel camerabestand (CR2): zoals gekozen; anders altijd FITS
                let fmt = self.devices.canon.prefs.save;
                self.dev_spawn(ctx, move || {
                    DevMsg::Saved(
                        capture::save_as(&f2, &info2, &dir, fmt).map(|ps| {
                            ps.iter()
                                .map(|p| p.display().to_string())
                                .collect::<Vec<_>>()
                                .join("\n")
                        }),
                        f2.start,
                    )
                });
            }
            let c = &mut self.devices.cam;
            if c.processing {
                c.queued = Some(f);
            } else {
                c.processing = true;
                let focal = info.focal_length_mm;
                let gain = info.gain_label(&f);
                self.dev_spawn(ctx, move || {
                    DevMsg::Processed(Box::new(process(&f, max_adu, focal, gain)))
                });
            }
            if self.devices.cam.looping {
                self.cam_expose();
            }
        } else if self.devices.cam.waiting {
            // geen beeld gekomen en de camera doet niets meer: mislukt of afgebroken
            let idle = self
                .devices
                .snap
                .camera
                .as_ref()
                .is_none_or(|c| c.state.queued == 0 && c.state.activity == Activity::Idle);
            let c = &mut self.devices.cam;
            if idle
                && elapsed_s(c.started) > 1.0
                && self.devices.snap.frame_count == c.frames_before
            {
                c.waiting = false;
                c.looping = false;
                c.pending_info = None;
            }
        }
    }

    pub(super) fn cam_processed(&mut self, p: Processed) {
        let c = &mut self.devices.cam;
        c.processing = false;
        if c.processed.as_ref().is_none_or(|o| o.size != p.size) {
            c.zoom = Zoom::default();
        }
        c.processed = Some(p);
        c.dirty = true;
        if let Some(f) = c.queued.take() {
            let max_adu = self
                .devices
                .snap
                .camera
                .as_ref()
                .and_then(|c| c.caps.as_ref())
                .map(|c| c.max_adu)
                .unwrap_or(0);
            let focal = Some(self.settings.optics().focal_length_mm);
            c.processing = true;
            // namen van de versterking komen uit de mogelijkheden van de camera
            let gain = CaptureInfo::from_snapshot(&self.devices.snap).gain_label(&f);
            let tx = self.devices.tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(DevMsg::Processed(Box::new(process(
                    &f, max_adu, focal, gain,
                ))));
            });
        }
    }
}

pub fn panel(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let Some(view) = sh.devices.snap.camera.clone() else {
        return;
    };
    let caps = view.caps.clone().unwrap_or_default();
    let status = view.status.clone().unwrap_or_default();
    // standaardversterking: wat de camera nu heeft, anders iets in het midden
    if sh.devices.cam.gain.is_none() {
        sh.devices.cam.gain = match &caps.gain {
            GainMode::None => None,
            GainMode::Range { min, max } => Some(status.gain.unwrap_or((min + max) / 2)),
            GainMode::List(l) => status
                .gain
                .or_else(|| l.iter().position(|x| x.contains("800")).map(|i| i as i32))
                .or(Some(l.len() as i32 / 2)),
        };
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("CAMERA"));
            let (text, col) = match (&view.state.activity, status.state) {
                (Activity::Exposing { .. }, _) | (_, CameraState::Exposing) => {
                    (tr!("Belicht"), p.accent)
                }
                (Activity::Downloading, _) | (_, CameraState::Download | CameraState::Reading) => {
                    (tr!("Beeld ophalen"), p.accent)
                }
                (_, CameraState::Error) => (tr!("Fout"), p.critical),
                _ => (tr!("Klaar"), p.good_text),
            };
            chip(ui, p, text, col);
            if sh.devices.cam.looping {
                chip(ui, p, tr!("Continu"), p.accent);
            }
            if let Some(t) = status.temperature_c {
                ui.label(
                    RichText::new(tr!("Sensor {a} °C", a = format!("{t:.1}")))
                        .size(12.0)
                        .color(p.muted),
                );
            }
            if let Some(b) = status.battery_pct {
                let col = if b <= 25 { p.warning } else { p.muted };
                ui.label(
                    RichText::new(tr!("Batterij {b}%", b = b))
                        .size(12.0)
                        .color(col),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(if sh.devices.snap.frame_count == 1 {
                        tr!("1 opname").to_string()
                    } else {
                        tr!("{a} opnames", a = sh.devices.snap.frame_count).to_string()
                    })
                    .size(12.0)
                    .color(p.muted),
                );
            });
        });
        ui.add_space(4.0);
        let w = ui.available_width();
        let ctrl_w = 280.0;
        if w > 600.0 {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(ctrl_w);
                    controls(ui, p, sh, &view, &caps, &status);
                });
                ui.add_space(14.0);
                let rest = ui.available_width();
                ui.vertical(|ui| {
                    ui.set_width(rest);
                    frame_stats(ui, p, sh);
                });
            });
        } else {
            controls(ui, p, sh, &view, &caps, &status);
            ui.add_space(8.0);
            frame_stats(ui, p, sh);
        }
        ui.add_space(8.0);
        frame_image(ui, p, sh);
    });
}

fn label_w(ui: &mut Ui, p: &Palette, text: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(82.0, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(82.0);
            ui.label(RichText::new(text).color(p.muted));
        },
    );
}

fn controls(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    view: &nachtwacht_devices::manager::DeviceView<
        nachtwacht_devices::CameraCaps,
        nachtwacht_devices::CameraStatus,
    >,
    caps: &nachtwacht_devices::CameraCaps,
    status: &nachtwacht_devices::CameraStatus,
) {
    let mut changed = false;
    let c = &mut sh.devices.cam;
    // belichtingstijd
    ui.horizontal(|ui| {
        label_w(ui, p, tr!("Belichting"));
        changed |= ui
            .add(
                egui::DragValue::new(&mut c.seconds)
                    .range(caps.exposure_min_s.max(0.0001)..=caps.exposure_max_s.max(1.0))
                    .speed(0.1)
                    .max_decimals(3)
                    .suffix(" s"),
            )
            .changed();
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        for s in PRESETS {
            if s < caps.exposure_min_s || (caps.exposure_max_s > 0.0 && s > caps.exposure_max_s) {
                continue;
            }
            let t = if s < 1.0 {
                format!("{s}")
            } else {
                format!("{s:.0}")
            };
            if ui
                .selectable_label((c.seconds - s).abs() < 1e-9, RichText::new(t).size(12.0))
                .clicked()
            {
                c.seconds = s;
                changed = true;
            }
        }
    });
    // versterking
    match &caps.gain {
        GainMode::List(l) if !l.is_empty() => {
            ui.horizontal(|ui| {
                label_w(ui, p, tr!("ISO / gain"));
                let mut g = c.gain.unwrap_or(0).clamp(0, l.len() as i32 - 1) as usize;
                let before = g;
                egui::ComboBox::from_id_salt("cam-gain")
                    .selected_text(l[g].clone())
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for (k, name) in l.iter().enumerate() {
                            ui.selectable_value(&mut g, k, name);
                        }
                    });
                if g != before || c.gain.is_none() {
                    c.gain = Some(g as i32);
                    changed |= g != before;
                }
            });
        }
        GainMode::Range { min, max } => {
            ui.horizontal(|ui| {
                label_w(ui, p, tr!("Gain"));
                let mut g = c.gain.unwrap_or(*min);
                if ui
                    .add(egui::DragValue::new(&mut g).range(*min..=*max))
                    .changed()
                {
                    changed = true;
                }
                c.gain = Some(g);
            });
        }
        _ => {}
    }
    if let Some((lo, hi)) = caps.offset_range {
        ui.horizontal(|ui| {
            label_w(ui, p, tr!("Offset"));
            let mut o = c.offset.or(status.offset).unwrap_or(lo);
            changed |= ui
                .add(egui::DragValue::new(&mut o).range(lo..=hi))
                .changed();
            c.offset = Some(o);
        });
    }
    if caps.max_bin > 1 {
        ui.horizontal(|ui| {
            label_w(ui, p, tr!("Binning"));
            let before = c.bin;
            egui::ComboBox::from_id_salt("cam-bin")
                .selected_text(format!("{0}×{0}", c.bin))
                .width(70.0)
                .show_ui(ui, |ui| {
                    for b in 1..=caps.max_bin {
                        ui.selectable_value(&mut c.bin, b, format!("{b}×{b}"));
                    }
                });
            changed |= before != c.bin;
        });
    }
    ui.horizontal(|ui| {
        label_w(ui, p, tr!("Soort"));
        if ui.selectable_label(c.light, tr!("Light")).clicked() {
            c.light = true;
            changed = true;
        }
        if ui
            .selectable_label(!c.light, tr!("Dark"))
            .on_hover_text(tr!("Sluiter dicht, als de camera er een heeft"))
            .clicked()
        {
            c.light = false;
            changed = true;
        }
    });
    let canon = matches!(
        sh.devices.choices[idx(DeviceKind::Camera)],
        DriverChoice::Canon { .. }
    );
    let c = &mut sh.devices.cam;
    if canon && !c.light {
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "Dek de telescoop en de zoeker af: licht komt anders via de tubus binnen."
                ))
                .size(11.5)
                .color(p.warning),
            )
            .wrap(),
        );
    }
    ui.horizontal(|ui| {
        label_w(ui, p, tr!("Deelbeeld"));
        let before = c.crop_pct;
        let name = |pct: u8| {
            if pct >= 100 {
                tr!("hele beeld").to_string()
            } else {
                tr!("midden {a}%", a = pct)
            }
        };
        egui::ComboBox::from_id_salt("cam-crop")
            .selected_text(name(c.crop_pct))
            .width(120.0)
            .show_ui(ui, |ui| {
                for pct in CROPS {
                    ui.selectable_value(&mut c.crop_pct, pct, name(pct));
                }
            });
        changed |= before != c.crop_pct;
    });
    ui.horizontal(|ui| {
        label_w(ui, p, tr!("Doel"));
        ui.add(
            egui::TextEdit::singleline(&mut c.object)
                .hint_text(tr!("naam in de header"))
                .desired_width(150.0),
        );
    });
    ui.add_space(6.0);
    // knoppen
    let exposing = matches!(
        view.state.activity,
        Activity::Exposing { .. } | Activity::Downloading
    ) || c.waiting;
    let mut expose = false;
    let mut abort = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !exposing,
                primary(p, tr!("Opname")).min_size(egui::vec2(86.0, 30.0)),
            )
            .clicked()
        {
            expose = true;
        }
        let mut lp = c.looping;
        if ui
            .selectable_label(lp, tr!("Continu"))
            .on_hover_text(tr!("Steeds een nieuwe opname tot je stopt"))
            .clicked()
        {
            lp = !lp;
            if lp && !exposing {
                expose = true;
            }
            c.looping = lp;
        }
        if ui
            .add_enabled(
                exposing || c.looping,
                stop_button(p, tr!("Afbreken"), false),
            )
            .clicked()
        {
            abort = true;
        }
    });
    // voortgang
    match &view.state.activity {
        Activity::Exposing { progress, seconds } => {
            let left = (1.0 - progress) * seconds;
            ui.add(
                egui::ProgressBar::new(*progress as f32)
                    .desired_height(8.0)
                    .fill(p.accent),
            );
            ui.label(
                RichText::new(tr!(
                    "Nog {a} s van {b} s",
                    a = format!("{left:.1}"),
                    b = format!("{seconds:.1}")
                ))
                .size(12.0)
                .color(p.muted),
            );
        }
        Activity::Downloading => match sh.devices.canon.download() {
            Some((done, total)) => super::canon_panel::download_bar(ui, p, done, total),
            None => {
                ui.add(
                    egui::ProgressBar::new(1.0)
                        .desired_height(8.0)
                        .fill(p.accent),
                );
                ui.label(
                    RichText::new(tr!("Beeld ophalen…"))
                        .size(12.0)
                        .color(p.muted),
                );
            }
        },
        _ => {}
    }
    // bewaren
    ui.add_space(6.0);
    if canon {
        ui.horizontal(|ui| {
            changed |= check(ui, p, &mut c.save, tr!("Opnames bewaren als")).changed();
            let prefs = &mut sh.devices.canon.prefs;
            let before = prefs.save;
            ui.add_enabled_ui(c.save, |ui| {
                egui::ComboBox::from_id_salt("cam-bewaren")
                    .selected_text(prefs.save.label())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for f in SaveFormat::ALL {
                            ui.selectable_value(&mut prefs.save, f, f.label());
                        }
                    })
                    .response
                    .on_hover_text(tr!(
                        "CR2: het originele bestand van de camera, byte voor byte; de stapelaar \
                         leest het rechtstreeks. FITS: 16-bit met de volledige header (doel, \
                         RA/Dec, focus, filter, temperatuur). Beide: allebei met dezelfde naam."
                    ));
            });
            changed |= prefs.save != before;
        });
    } else {
        changed |= check(ui, p, &mut c.save, tr!("Opnames bewaren (16-bit FITS)")).changed();
    }
    if c.save {
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut c.save_dir).desired_width(170.0));
            if crate::widgets::compact(ui, tr!("Kies map…")).clicked() {
                if let Some(d) = crate::files::pick_folder(&c.save_dir) {
                    c.save_dir = d;
                    changed = true;
                }
            }
        });
    }
    match &c.last_saved {
        Some(Ok(path)) => {
            let name = path
                .lines()
                .map(|l| {
                    std::path::Path::new(l)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join(" + ");
            ui.add(
                egui::Label::new(
                    RichText::new(tr!("Bewaard: {a}", a = name))
                        .size(11.5)
                        .color(p.muted),
                )
                .truncate(),
            )
            .on_hover_text(path.as_str());
        }
        Some(Err(e)) => {
            ui.label(
                RichText::new(tr!("Bewaren mislukt: {e}", e = e))
                    .size(11.5)
                    .color(p.critical),
            );
        }
        None => {}
    }
    // koeling
    if caps.can_cool {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut on = status.cooler_on.unwrap_or(false);
            if check(ui, p, &mut on, tr!("Koeling")).changed() {
                let t = c.cooler_target;
                if let Some(h) = sh.devices.hub.as_ref() {
                    h.set_cooler(on, Some(t));
                }
            }
            if ui
                .add(
                    egui::DragValue::new(&mut c.cooler_target)
                        .range(-40.0..=30.0)
                        .speed(0.5)
                        .suffix(" °C"),
                )
                .changed()
            {
                changed = true;
            }
            if let Some(pw) = status.cooler_power_pct {
                ui.label(
                    RichText::new(tr!("vermogen {a}%", a = format!("{pw:.0}")))
                        .size(12.0)
                        .color(p.muted),
                );
            }
        });
    }
    if changed {
        sh.dev_save();
    }
    if expose {
        sh.dev_save();
        sh.cam_expose();
    }
    if abort {
        sh.devices.cam.looping = false;
        if let Some(h) = sh.devices.hub() {
            h.abort_exposure();
        }
    }
}

/// Het laatste beeld, zo breed als de kaart, met zoomen en verschuiven.
fn frame_image(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let red = is_red(p);
    let c = &mut sh.devices.cam;
    if let (Some(pr), true) = (&c.processed, c.dirty || c.red_drawn != red) {
        let ci = render(pr, red);
        // mipmaps: verkleind blijven sterren zichtbaar en wordt de ruis niet korrelig
        let opts = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
        c.tex = Some(ui.ctx().load_texture("apparatuur-opname", ci, opts));
        c.dirty = false;
        c.red_drawn = red;
    }
    let Some(tex) = &c.tex else {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 200.0),
            egui::Sense::hover(),
        );
        ui.painter().rect_filled(rect, 4.0, p.surface2);
        let text = if c.waiting {
            tr!("De eerste opname komt eraan…")
        } else {
            tr!("Nog geen opname. Kies een belichting en klik op Opname.")
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(13.0),
            p.muted,
        );
        return;
    };
    let s = tex.resolution_vec2();
    let k = (ui.available_width() / s.x).min(460.0 / s.y);
    let (rect, resp) = ui.allocate_exact_size(s * k, egui::Sense::click_and_drag());
    c.zoom.handle(ui, &resp, rect, true);
    if c.zoom.level > 1.0 && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    ui.painter_at(rect)
        .image(tex.id(), rect, c.zoom.uv(), Color32::WHITE);
    let uv = c.zoom.uv();
    let status = c.zoom.status();
    if let Some(pr) = &sh.devices.cam.processed {
        super::platesolve::overlay(ui, p, sh, rect, uv, pr.size, pr.start);
    }
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, p.border),
        egui::StrokeKind::Outside,
    );
    ui.label(RichText::new(status).size(11.0).color(p.faint));
}

/// Gegevens en cijfers van het laatste beeld.
fn frame_stats(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    section(ui, p, tr!("LAATSTE OPNAME"));
    let c = &sh.devices.cam;
    let Some(pr) = &c.processed else {
        ui.label(
            RichText::new(if c.processing {
                tr!("Beeld verwerken…")
            } else {
                tr!("Nog geen opname.")
            })
            .color(p.muted),
        );
        return;
    };
    let mut line = vec![
        format!("{} s", trim_num(pr.exposure_s)),
        if pr.light {
            tr!("light").to_string()
        } else {
            tr!("dark").to_string()
        },
    ];
    if let Some(g) = &pr.gain {
        line.push(g.clone());
    }
    line.push(format!("bin {}", pr.bin));
    line.push(format!("{} × {}", pr.size.0, pr.size.1));
    line.push(hms(pr.start));
    ui.add(egui::Label::new(RichText::new(line.join(" · ")).size(12.0).color(p.muted)).wrap());
    let st = &pr.stats;
    let arc = |px: f64| {
        pr.arcsec_px
            .map(|a| format!(" · {:.1}″", px * a))
            .unwrap_or_default()
    };
    let mut sat = Pair::new(tr!("Verzadigd"), format!("{:.3}%", st.saturated_pct));
    if st.saturated_pct > 0.1 {
        sat.color = Some(p.warning);
    }
    let items = [
        Pair::new(
            tr!("Min / mediaan / max"),
            format!("{} / {} / {}", st.min, st.median, st.max),
        ),
        Pair::new(tr!("Gemiddeld"), format!("{:.1} ADU", st.mean)),
        sat,
        Pair::new(tr!("Sterren"), st.stars.to_string()),
        Pair::new(
            tr!("FWHM"),
            st.fwhm_px
                .map(|f| format!("{f:.2} px{}", arc(f)))
                .unwrap_or_else(|| "–".into()),
        ),
        Pair::new(
            tr!("HFR"),
            st.hfr_px
                .map(|h| format!("{h:.2} px{}", arc(h)))
                .unwrap_or_else(|| "–".into()),
        ),
    ];
    ui.add_space(2.0);
    pairs_grid(ui, p, "opname-cijfers", &items);
    if pr.light && st.stars == 0 {
        ui.label(
            RichText::new(tr!(
                "Geen sterren gevonden: bewolkt, te kort belicht of ver uit focus?"
            ))
            .size(12.0)
            .color(p.warning),
        );
    }
    ui.label(
        RichText::new(tr!(
            "Sterren, FWHM en HFR gemeten in het midden van het beeld."
        ))
        .size(11.0)
        .color(p.faint),
    );
}

fn trim_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').to_string()
    }
}
