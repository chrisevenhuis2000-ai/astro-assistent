//! Nachtwacht: het venster (Rust-versie, in aanbouw).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod settings_page;
mod targets;
mod theme;
mod tonight;
mod widgets;

use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use eframe::egui::{self, RichText};
use nachtwacht_core::astro::{night_for, plan_target, Night, TargetPlan};
use nachtwacht_core::settings::Settings;
use nachtwacht_core::weather::{self, Hour};
use nachtwacht_update::{ReleaseInfo, Store};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Tonight,
    Targets,
    Checklist,
    Polar,
    Collimation,
    Nina,
    Pipeline,
    Settings,
}

const PAGES: [(Page, &str); 8] = [
    (Page::Tonight, "Vannacht"),
    (Page::Targets, "Doelen"),
    (Page::Checklist, "Checklist"),
    (Page::Polar, "Pooluitlijning"),
    (Page::Collimation, "Collimatie"),
    (Page::Nina, "NINA"),
    (Page::Pipeline, "Pipeline"),
    (Page::Settings, "Instellingen"),
];

#[derive(Default)]
pub struct WeatherState {
    pub hours: Vec<Hour>,
    pub loading: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading(f32),
    Installed(String),
    Message(String),
}

impl UpdatePhase {
    pub fn text(&self) -> String {
        match self {
            UpdatePhase::Idle => String::new(),
            UpdatePhase::Checking => "Zoeken…".into(),
            UpdatePhase::UpToDate => "Je hebt de nieuwste versie.".into(),
            UpdatePhase::Available(i) => format!("Versie {} is beschikbaar.", i.version),
            UpdatePhase::Downloading(f) => format!("Downloaden… {:.0}%", f * 100.0),
            UpdatePhase::Installed(v) => {
                format!("Versie {v} staat klaar. Start Nachtwacht opnieuw om hem te gebruiken.")
            }
            UpdatePhase::Message(m) => m.clone(),
        }
    }
}

pub struct UpdateState {
    pub phase: UpdatePhase,
}

enum Msg {
    Weather(Result<Vec<Hour>, String>),
    Update(UpdatePhase),
}

/// Alles wat de schermen delen.
pub struct Shared {
    pub settings: Settings,
    pub day_offset: i64,
    pub night: Night,
    pub plans: Vec<TargetPlan>,
    pub selected: Option<String>,
    pub sort_key: targets::SortKey,
    pub sort_desc: bool,
    pub weather: WeatherState,
    pub update: UpdateState,
    tx: Sender<Msg>,
}

/// Middag van de dag waarop de nacht begint (voor 12 uur 's middags: de nacht van gisteren).
fn night_noon(offset_days: i64) -> DateTime<Utc> {
    let now = Local::now();
    let day = if now.time() >= chrono::NaiveTime::from_hms_opt(12, 0, 0).unwrap() {
        now
    } else {
        now - Duration::days(1)
    };
    let date = day.date_naive() + Duration::days(offset_days);
    Local
        .from_local_datetime(&date.and_hms_opt(12, 0, 0).unwrap())
        .earliest()
        .unwrap()
        .with_timezone(&Utc)
}

impl Shared {
    pub fn recompute(&mut self) {
        let loc = self.settings.location();
        self.night = night_for(loc.lat, loc.lon, loc.elevation, night_noon(self.day_offset));
        let (hz, optics) = (self.settings.horizon(), self.settings.optics());
        self.plans = nachtwacht_core::catalog::targets()
            .iter()
            .map(|t| {
                plan_target(
                    t,
                    loc.lat,
                    loc.lon,
                    loc.elevation,
                    &self.night,
                    &hz,
                    &optics,
                )
            })
            .collect();
    }

    pub fn refresh_weather(&mut self, ctx: &egui::Context) {
        let loc = self.settings.location();
        self.weather.loading = true;
        self.weather.error = None;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = fetch_weather(loc.lat, loc.lon);
            let _ = tx.send(Msg::Weather(res));
            ctx.request_repaint();
        });
    }

    pub fn check_update(&mut self, ctx: &egui::Context) {
        let repo = self.settings.data["update"]["repo"]
            .as_str()
            .unwrap_or("chrisevenhuis2000-ai/astro-assistent")
            .to_string();
        self.update.phase = UpdatePhase::Checking;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let phase = match nachtwacht_update::check(&repo) {
                Ok(Some(info)) if nachtwacht_update::is_update(&info, nachtwacht_core::VERSION) => {
                    UpdatePhase::Available(info)
                }
                Ok(_) => UpdatePhase::UpToDate,
                Err(e) => UpdatePhase::Message(e.to_string()),
            };
            let _ = tx.send(Msg::Update(phase));
            ctx.request_repaint();
        });
    }

    pub fn install_update(&mut self, ctx: &egui::Context, info: ReleaseInfo) {
        self.update.phase = UpdatePhase::Downloading(0.0);
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let mut last = 0.0f32;
            let res = nachtwacht_update::download_and_install(&info, &mut |done, total| {
                if total > 0 {
                    let f = done as f32 / total as f32;
                    if f - last > 0.02 {
                        last = f;
                        let _ = tx.send(Msg::Update(UpdatePhase::Downloading(f)));
                        ctx.request_repaint();
                    }
                }
            });
            let phase = match res {
                Ok(v) => UpdatePhase::Installed(v),
                Err(e) => UpdatePhase::Message(e.to_string()),
            };
            let _ = tx.send(Msg::Update(phase));
            ctx.request_repaint();
        });
    }
}

fn fetch_weather(lat: f64, lon: f64) -> Result<Vec<Hour>, String> {
    // Voor tests en schermafbeeldingen zonder internet: verwachting uit een bestand.
    if let Some(f) = std::env::var_os("NACHTWACHT_WEATHER_FILE") {
        let text = std::fs::read_to_string(f).map_err(|e| e.to_string())?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        return weather::parse(&json);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let mut resp = agent
        .get(&weather::url(lat, lon, 3))
        .call()
        .map_err(|e| e.to_string())?;
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    weather::parse(&json)
}

struct App {
    page: Page,
    red: bool,
    sh: Shared,
    rx: Receiver<Msg>,
    logo: Option<egui::TextureHandle>,
    first_frame: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = channel();
        let settings = Settings::load_default();
        let loc = settings.location();
        let night = night_for(loc.lat, loc.lon, loc.elevation, night_noon(0));
        let mut sh = Shared {
            settings,
            day_offset: 0,
            night,
            plans: vec![],
            selected: None,
            sort_key: targets::SortKey::Usable,
            sort_desc: true,
            weather: WeatherState::default(),
            update: UpdateState {
                phase: UpdatePhase::Idle,
            },
            tx,
        };
        sh.recompute();
        sh.refresh_weather(&cc.egui_ctx);
        if std::env::var_os("NACHTWACHT_OFFLINE").is_none()
            && sh.settings.data["update"]["check_on_start"]
                .as_bool()
                .unwrap_or(true)
        {
            sh.check_update(&cc.egui_ctx);
        }
        let logo = image::load_from_memory(include_bytes!("../assets/mark-128.png"))
            .ok()
            .map(|img| {
                let rgba = img.to_rgba8();
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                cc.egui_ctx
                    .load_texture("logo", ci, egui::TextureOptions::LINEAR)
            });
        let page = match std::env::var("NACHTWACHT_PAGE").as_deref() {
            Ok("doelen") => Page::Targets,
            Ok("instellingen") => Page::Settings,
            _ => Page::Tonight,
        };
        let red = std::env::var_os("NACHTWACHT_RED").is_some();
        Self {
            page,
            red,
            sh,
            rx,
            logo,
            first_frame: true,
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            Store::default_store().mark_boot_ok(nachtwacht_core::VERSION);
        }
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Weather(Ok(h)) => {
                    self.sh.weather = WeatherState {
                        hours: h,
                        loading: false,
                        error: None,
                    };
                }
                Msg::Weather(Err(e)) => {
                    self.sh.weather = WeatherState {
                        hours: vec![],
                        loading: false,
                        error: Some(e),
                    };
                }
                Msg::Update(p) => self.sh.update.phase = p,
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            self.red = !self.red;
        }
        let p = if self.red { theme::RED } else { theme::DARK };
        theme::apply(ctx, &p);

        egui::Panel::left("zijbalk")
            .exact_size(210.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(14, 16))
                    .stroke(egui::Stroke::new(1.0, p.border)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(logo) = &self.logo {
                        ui.add(
                            egui::Image::new(logo)
                                .fit_to_exact_size(egui::vec2(38.0, 38.0))
                                .tint(if self.red {
                                    p.ink
                                } else {
                                    egui::Color32::WHITE
                                }),
                        );
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Nachtwacht")
                                .size(19.0)
                                .strong()
                                .family(egui::FontFamily::Proportional),
                        );
                        ui.label(
                            RichText::new("ES 152 · 6D · CEM25P")
                                .size(11.0)
                                .color(p.muted),
                        );
                    });
                });
                ui.add_space(16.0);
                for (pg, name) in PAGES {
                    let sel = self.page == pg;
                    let fill = if sel {
                        p.accent_soft
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    let col = if sel { p.ink } else { p.muted };
                    let b = egui::Button::new(
                        RichText::new(format!("     {name}")).size(14.0).color(col),
                    )
                    .fill(fill)
                    .stroke(egui::Stroke::NONE)
                    .min_size(egui::vec2(ui.available_width(), 34.0));
                    let r = ui.add(b);
                    let c = egui::pos2(r.rect.left() + 14.0, r.rect.center().y);
                    if sel {
                        ui.painter().circle_filled(c, 3.5, p.accent);
                    } else {
                        ui.painter()
                            .circle_stroke(c, 3.0, egui::Stroke::new(1.0, p.faint));
                    }
                    if r.clicked() {
                        self.page = pg;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "Versie {} · Rust-voorproef",
                            nachtwacht_core::VERSION
                        ))
                        .size(11.0)
                        .color(p.faint),
                    );
                    let label = if self.red {
                        "Rode nachtmodus: aan (Ctrl+R)"
                    } else {
                        "Rode nachtmodus (Ctrl+R)"
                    };
                    if ui
                        .add(egui::Button::new(RichText::new(label).color(p.muted)).frame(false))
                        .on_hover_text("Ctrl+R")
                        .clicked()
                    {
                        self.red = !self.red;
                    }
                    if let UpdatePhase::Available(i) = &self.sh.update.phase {
                        let t = RichText::new(format!("Update {} beschikbaar", i.version))
                            .color(p.accent)
                            .strong();
                        if ui.add(egui::Button::new(t).fill(p.accent_soft)).clicked() {
                            self.page = Page::Settings;
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.page).inner_margin(egui::Margin::symmetric(24, 18)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match self.page {
                    Page::Tonight => tonight::show(ui, &p, &mut self.sh),
                    Page::Targets => targets::show(ui, &p, &mut self.sh),
                    Page::Settings => settings_page::show(ui, &p, &mut self.sh),
                    other => {
                        let name = PAGES.iter().find(|x| x.0 == other).map(|x| x.1).unwrap_or("");
                        widgets::page_header(ui, &p, name, "Nog in aanbouw in de Rust-versie");
                        widgets::card(&p).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new("Dit scherm komt in de volgende stap naar de Rust-versie.").size(15.0));
                            ui.label(RichText::new("Gebruik zolang de gewone Nachtwacht; die blijft gewoon werken en deelt je instellingen met deze versie.").color(p.muted));
                        });
                    }
                });
            });
    }
}

fn main() -> eframe::Result<()> {
    if nachtwacht_update::launch_newer_if_any(nachtwacht_core::VERSION) {
        return Ok(());
    }
    let icon = image::load_from_memory(include_bytes!("../assets/icon-256.png"))
        .ok()
        .map(|img| {
            let rgba = img.to_rgba8();
            egui::IconData {
                width: rgba.width(),
                height: rgba.height(),
                rgba: rgba.into_raw(),
            }
        });
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Nachtwacht")
        .with_inner_size([1320.0, 860.0])
        .with_min_inner_size([980.0, 640.0]);
    if let Some(i) = icon {
        vp = vp.with_icon(i);
    }
    let opts = eframe::NativeOptions {
        viewport: vp,
        ..Default::default()
    };
    eframe::run_native(
        "Nachtwacht",
        opts,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}
