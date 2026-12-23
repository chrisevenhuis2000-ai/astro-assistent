//! Nightgazer: het venster (Rust-versie).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use nachtwacht_i18n::tr;

mod auto_page;
mod checklist_page;
mod collimation_page;
mod combine_page;
mod devices;
mod dome;
mod edit;
mod files;
mod framing_page;
mod framing_photo;
mod fx;
mod icons;
mod image_page;
mod mosaic_page;
mod nina_page;
mod phone;
mod pipeline_page;
mod polar_page;
mod practice;
mod projects_page;
mod sequence;
mod settings_page;
mod sky_art;
mod skyview;
mod stack_page;
mod subs_page;
mod targets;
mod theme;
mod tonight;
mod topbar;
mod widgets;

use chrono::{DateTime, Duration, Local, TimeZone, Utc};
use eframe::egui::{self, RichText};
use nachtwacht_core::astro::{night_for, plan_target, Night, TargetPlan};
use nachtwacht_core::nina::{Action, NinaClient, NinaStatus};
use nachtwacht_core::settings::Settings;
use nachtwacht_core::weather::{self, Hour};
use nachtwacht_update::{ReleaseInfo, Store};
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Tonight,
    Targets,
    Checklist,
    Polar,
    Collimation,
    Image,
    Edit,
    Devices,
    Framing,
    Sequence,
    Nina,
    Pipeline,
    Stack,
    Subs,
    Projects,
    Mosaic,
    Combine,
    Practice,
    Settings,
}

impl Page {
    /// Sleutel voor NACHTWACHT_PAGE en voor het onthouden van het laatste tabblad.
    fn key(self) -> &'static str {
        match self {
            Page::Tonight => "vannacht",
            Page::Targets => "doelen",
            Page::Checklist => "checklist",
            Page::Polar => "pool",
            Page::Collimation => "collimatie",
            Page::Image => "beeld",
            Page::Edit => "bewerken",
            Page::Devices => "apparatuur",
            Page::Framing => "kadreren",
            Page::Sequence => "sequentie",
            Page::Nina => "nina",
            Page::Pipeline => "pipeline",
            Page::Stack => "stapelen",
            Page::Subs => "subs",
            Page::Projects => "projecten",
            Page::Mosaic => "mozaiek",
            Page::Combine => "combineren",
            Page::Practice => "oefenen",
            Page::Settings => "instellingen",
        }
    }

    fn from_key(k: &str) -> Option<Page> {
        PAGES.iter().map(|x| x.0).find(|p| p.key() == k)
    }
}

/// Zijbalk in de volgorde van een avond; Instellingen staat los onderaan.
const GROUPS: [(&str, &[Page]); 4] = [
    (
        nachtwacht_i18n::n_("PLANNEN"),
        &[Page::Tonight, Page::Targets, Page::Practice],
    ),
    (
        nachtwacht_i18n::n_("OPBOUWEN"),
        &[Page::Checklist, Page::Polar, Page::Collimation],
    ),
    (
        nachtwacht_i18n::n_("OPNEMEN"),
        &[Page::Devices, Page::Framing, Page::Sequence, Page::Nina],
    ),
    (
        nachtwacht_i18n::n_("VERWERKEN"),
        &[
            Page::Stack,
            Page::Subs,
            Page::Projects,
            Page::Mosaic,
            Page::Combine,
            Page::Image,
            Page::Edit,
            Page::Pipeline,
        ],
    ),
];

/// Icoon van een tabblad in de zijbalk.
fn page_icon(pg: Page) -> icons::Icon {
    use icons::Icon;
    match pg {
        Page::Tonight => Icon::Moon,
        Page::Targets => Icon::Target,
        Page::Checklist => Icon::Checklist,
        Page::Polar => Icon::Polar,
        Page::Collimation => Icon::Collimation,
        Page::Devices => Icon::Devices,
        Page::Framing => Icon::Framing,
        Page::Sequence => Icon::Sequence,
        Page::Nina => Icon::Monitor,
        Page::Stack => Icon::Stack,
        Page::Subs => Icon::Blink,
        Page::Projects => Icon::Projects,
        Page::Mosaic => Icon::Mosaic,
        Page::Combine => Icon::Combine,
        Page::Image => Icon::Image,
        Page::Edit => Icon::Sliders,
        Page::Pipeline => Icon::Auto,
        Page::Practice => Icon::Play,
        Page::Settings => Icon::Settings,
    }
}

/// Leeft er iets op dit tabblad? Kleur, pulseren (bezig) en uitleg. Alleen wat de gedeelde
/// staat al weet; geen eigen bijhouden.
fn page_status(sh: &Shared, p: &theme::Palette, pg: Page) -> Option<(egui::Color32, bool, String)> {
    match pg {
        Page::Devices
            if nachtwacht_devices::DeviceKind::ALL
                .iter()
                .any(|k| sh.devices.connected(*k)) =>
        {
            Some((p.good, false, tr!("Apparatuur verbonden").into()))
        }
        Page::Sequence if sh.seq.running() => {
            Some((p.good, true, tr!("Er loopt een sequentie").into()))
        }
        Page::Nina if sh.settings.nina_enabled() && sh.nina.status.is_some() => {
            Some((p.good, false, tr!("Verbonden met NINA").into()))
        }
        Page::Stack if sh.stack.running => Some((p.accent, true, tr!("Er wordt gestapeld").into())),
        Page::Projects if sh.projects.running => {
            Some((p.accent, true, tr!("Er wordt gestapeld").into()))
        }
        Page::Subs if sh.subs.running => {
            Some((p.accent, true, tr!("Er worden subs gemeten").into()))
        }
        Page::Mosaic if sh.mosaic.running => {
            Some((p.accent, true, tr!("Er wordt een mozaïek gemaakt").into()))
        }
        Page::Pipeline if sh.auto.running || sh.pipeline.child.is_some() => {
            Some((p.accent, true, tr!("Er wordt verwerkt").into()))
        }
        Page::Polar if sh.polar.running() => {
            Some((p.accent, true, tr!("De pooluitlijning loopt").into()))
        }
        Page::Practice if sh.practice.is_some() => {
            Some((p.accent, false, tr!("Je bent aan het oefenen").into()))
        }
        Page::Edit if sh.edit.scripts.batch_running => {
            Some((p.accent, true, tr!("Er loopt een reeks bewerkingen").into()))
        }
        _ => None,
    }
}

/// Hoogte van een rij in de zijbalk.
const NAV_H: f32 = 32.0;

/// Achtergrond van een rij in de zijbalk die zacht oplicht bij hover; geeft de mate (0..1).
fn nav_row_fill(ui: &egui::Ui, p: &theme::Palette, r: &egui::Response, sel: bool) -> f32 {
    let t = ui
        .ctx()
        .animate_bool_with_time(r.id.with("hover"), r.hovered() || sel, 0.14);
    // het vlak van het gekozen tabblad tekent de zijbalk zelf (dat schuift)
    let fill = p.surface2.gamma_multiply(if sel { 0.0 } else { t * 0.75 });
    ui.painter()
        .rect_filled(r.rect, egui::CornerRadius::same(widgets::RADIUS), fill);
    t
}

/// Eén rij in de zijbalk: icoon, naam en eventueel een statusbolletje. `true` als erop
/// geklikt is.
fn nav_button(
    ui: &mut egui::Ui,
    p: &theme::Palette,
    pg: Page,
    sel: bool,
    status: Option<(egui::Color32, bool, String)>,
) -> bool {
    let name = nachtwacht_i18n::t(page_name(pg));
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), NAV_H),
        egui::Sense::click(),
    );
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, sel, name));
    if ui.is_rect_visible(rect) {
        let t = nav_row_fill(ui, p, &r, sel);
        let on = ui
            .ctx()
            .animate_bool_with_time(r.id.with("gekozen"), sel, 0.16);
        let col = p.muted.lerp_to_gamma(p.ink, on.max(t * 0.6));
        let icol = col.lerp_to_gamma(p.accent, on);
        let painter = ui.painter();
        icons::paint(
            painter,
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 19.0, rect.center().y),
                egui::vec2(16.0, 16.0),
            ),
            page_icon(pg),
            icol,
        );
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            name,
            egui::FontId::new(13.5, theme::medium()),
            col,
        );
        if let Some((c, pulse, _)) = &status {
            let at = egui::pos2(rect.right() - 12.0, rect.center().y);
            if *pulse {
                fx::paint_pulse_dot(painter, p, at, *c);
            } else {
                painter.circle_filled(at, 3.5, *c);
            }
        }
    }
    let r = match &status {
        Some((_, _, tip)) => r.on_hover_text(tip),
        None => r,
    };
    r.clicked()
}

/// Rij "Rode modus" met een schakelaar; klikken op de hele rij zet hem om.
fn red_toggle_row(ui: &mut egui::Ui, p: &theme::Palette, red: &mut bool) {
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), NAV_H),
        egui::Sense::click(),
    );
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, *red, tr!("Rode modus")));
    if r.clicked() {
        *red = !*red;
    }
    if ui.is_rect_visible(rect) {
        let t = nav_row_fill(ui, p, &r, false);
        let col = p.muted.lerp_to_gamma(p.ink, t * 0.6);
        let painter = ui.painter();
        icons::paint(
            painter,
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 19.0, rect.center().y),
                egui::vec2(16.0, 16.0),
            ),
            icons::Icon::Eye,
            if *red { p.accent } else { col },
        );
        painter.text(
            egui::pos2(rect.left() + 36.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            tr!("Rode modus"),
            egui::FontId::new(13.5, theme::medium()),
            col,
        );
        // schakelaar rechts
        let on = ui
            .ctx()
            .animate_bool_with_time(r.id.with("aan"), *red, 0.12);
        let sw = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 24.0, rect.center().y),
            egui::vec2(30.0, 16.0),
        );
        painter.rect(
            sw,
            egui::CornerRadius::same(8),
            p.surface3.lerp_to_gamma(p.accent, on),
            egui::Stroke::new(1.0, if r.hovered() { p.accent } else { p.border }),
            egui::StrokeKind::Inside,
        );
        let x = egui::lerp(sw.left() + 8.0..=sw.right() - 8.0, on);
        painter.circle_filled(
            egui::pos2(x, sw.center().y),
            5.5,
            p.muted.lerp_to_gamma(widgets::ON_ACCENT, on),
        );
    }
    r.on_hover_text(tr!("Ctrl+R"));
}

/// Vlak met een accentstreep achter het gekozen tabblad.
fn nav_highlight(p: &theme::Palette, r: egui::Rect) -> egui::Shape {
    let bar = egui::Rect::from_min_max(
        egui::pos2(r.left(), r.top() + 8.0),
        egui::pos2(r.left() + 3.0, r.bottom() - 8.0),
    );
    egui::Shape::Vec(vec![
        egui::Shape::rect_filled(r, egui::CornerRadius::same(widgets::RADIUS), p.surface3),
        egui::Shape::rect_filled(bar, egui::CornerRadius::same(2), p.accent),
    ])
}

fn page_name(pg: Page) -> &'static str {
    PAGES.iter().find(|x| x.0 == pg).map(|x| x.1).unwrap_or("")
}

const PAGES: [(Page, &str); 19] = [
    (Page::Tonight, nachtwacht_i18n::n_("Vannacht")),
    (Page::Targets, nachtwacht_i18n::n_("Doelen")),
    (Page::Checklist, nachtwacht_i18n::n_("Checklist")),
    (Page::Polar, nachtwacht_i18n::n_("Pooluitlijning")),
    (Page::Collimation, nachtwacht_i18n::n_("Collimatie")),
    (Page::Image, nachtwacht_i18n::n_("Beeld")),
    (Page::Edit, nachtwacht_i18n::n_("Bewerken")),
    (Page::Devices, nachtwacht_i18n::n_("Apparatuur")),
    (Page::Framing, nachtwacht_i18n::n_("Kadreren")),
    (Page::Sequence, nachtwacht_i18n::n_("Sequentie")),
    (Page::Nina, "NINA"),
    (Page::Stack, nachtwacht_i18n::n_("Stapelen")),
    (Page::Subs, nachtwacht_i18n::n_("Subs keuren")),
    (Page::Projects, nachtwacht_i18n::n_("Projecten")),
    (Page::Mosaic, nachtwacht_i18n::n_("Mozaïek")),
    (Page::Combine, nachtwacht_i18n::n_("Combineren")),
    (Page::Pipeline, nachtwacht_i18n::n_("Automatisch")),
    (Page::Practice, nachtwacht_i18n::n_("Oefenen")),
    (Page::Settings, nachtwacht_i18n::n_("Instellingen")),
];

#[derive(Default)]
pub struct WeatherState {
    pub hours: Vec<Hour>,
    pub loading: bool,
    pub error: Option<String>,
    /// Wanneer `hours` is opgehaald (ook als het uit de bewaarde kopie komt).
    pub fetched: Option<DateTime<Utc>>,
}

/// Laatst opgehaalde weersverwachting, zodat Vannacht ook zonder internet iets laat zien.
fn weather_cache_path() -> std::path::PathBuf {
    nachtwacht_core::settings::data_dir().join("weer-cache.json")
}

fn save_weather_cache(lat: f64, lon: f64, raw: &serde_json::Value) {
    let v = serde_json::json!({
        "fetched": Utc::now().to_rfc3339(),
        "lat": lat,
        "lon": lon,
        "data": raw,
    });
    let _ = std::fs::write(weather_cache_path(), v.to_string());
}

/// De bewaarde verwachting, als die voor deze plek is en niet ouder dan drie dagen.
fn load_weather_cache(lat: f64, lon: f64) -> Option<(Vec<Hour>, DateTime<Utc>)> {
    let text = std::fs::read_to_string(weather_cache_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let near = |a: &serde_json::Value, b: f64| a.as_f64().is_some_and(|a| (a - b).abs() < 0.05);
    if !near(&v["lat"], lat) || !near(&v["lon"], lon) {
        return None;
    }
    let fetched = DateTime::parse_from_rfc3339(v["fetched"].as_str()?)
        .ok()?
        .with_timezone(&Utc);
    if Utc::now() - fetched > Duration::days(3) {
        return None;
    }
    let hours = weather::parse(&v["data"]).ok()?;
    Some((hours, fetched))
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
            UpdatePhase::Checking => tr!("Zoeken…").into(),
            UpdatePhase::UpToDate => tr!("Je hebt de nieuwste versie.").into(),
            UpdatePhase::Available(i) => tr!("Versie {a} is beschikbaar.", a = i.version),
            UpdatePhase::Downloading(f) => tr!("Downloaden… {a}%", a = format!("{:.0}", f * 100.0)),
            UpdatePhase::Installed(v) => {
                tr!(
                    "Versie {v} staat klaar. Start Nightgazer opnieuw om hem te gebruiken.",
                    v = v
                )
            }
            UpdatePhase::Message(m) => m.clone(),
        }
    }
}

pub struct UpdateState {
    pub phase: UpdatePhase,
    /// Na het installeren meteen herstarten (gekozen via "Bijwerken en herstarten").
    pub restart_after: bool,
    /// Versie waarvoor je in de melding "Later" koos; die melding blijft dan weg.
    pub dismissed: Option<String>,
    /// Tijdstip (seconden sinds de start) van de laatste automatische controle.
    pub last_check: Option<f64>,
    /// Herstart staat klaar: bij het afsluiten wordt Nightgazer opnieuw gestart.
    pub restart_pending: bool,
}

/// Hoe vaak Nightgazer tijdens gebruik opnieuw naar updates zoekt.
const UPDATE_EVERY_S: f64 = 6.0 * 3600.0;

impl UpdateState {
    /// Moet er nu (weer) automatisch gezocht worden?
    fn due(&self, now: f64) -> bool {
        let idle = matches!(
            self.phase,
            UpdatePhase::Idle | UpdatePhase::UpToDate | UpdatePhase::Message(_)
        );
        idle && self.last_check.is_none_or(|t| now - t >= UPDATE_EVERY_S)
    }
}

/// Uitkomst van het doorzoeken van een nachtmap.
pub type StackScan = (
    Vec<nachtwacht_imaging::session::FrameMeta>,
    nachtwacht_imaging::session::Plan,
);

pub enum Msg {
    Weather(Result<Vec<Hour>, String>),
    Update(UpdatePhase),
    Nina(Result<NinaStatus, String>),
    NinaAction(String),
    NinaHistory(Result<serde_json::Value, String>),
    NinaThumb(usize, Result<Vec<u8>, String>),
    TargetSent(String),
    Resolved(String, Result<(f64, f64), String>),
    PipelineLine(String),
    PipelineDone(i32),
    Sky(String, Result<skyview::Loaded, String>),
    Donut(Result<collimation_page::Analysed, String>),
    ImageLoaded(Result<image_page::Loaded, String>),
    ImageSaved(Result<String, String>),
    Edit(edit::EditMsg),
    Combine(Box<combine_page::CombineMsg>),
    StackScanned(Result<Box<StackScan>, String>),
    StackLine(String),
    StackDone(Result<Box<nachtwacht_imaging::session::Outcome>, String>),
    StackImported(Result<usize, String>),
    ProjectsLoaded(Box<projects_page::Found>),
    ProjectLine(String),
    MosaicLine(String),
    SubsProgress(usize, usize),
    SubsRow(Box<subs_page::Raw>),
    SubsSkipped(String),
    SubsAdvice(Result<nachtwacht_imaging::exposure::Advice, String>),
    SubsDone(Result<(), String>),
    MosaicDone(Result<Box<mosaic_page::Done>, String>),
    ProjectDone(
        String,
        Result<Box<nachtwacht_imaging::session::Outcome>, String>,
    ),
    /// De sequencer begint aan het verwerken (eindactie): de reden voor het logboek.
    AutoBegin(String),
    AutoLine(String),
    AutoDone(Result<Box<auto_page::AutoReport>, String>),
    MailTested(Result<String, String>),
    /// De pooluitlijning van de demo (NACHTWACHT_POLAR_DEMO) is gestart.
    PolarRun(std::sync::Arc<nachtwacht_solve::polar::PolarRun>),
}

#[derive(Default)]
pub struct NinaState {
    pub status: Option<NinaStatus>,
    pub error: Option<String>,
    pub busy: bool,
    pub auto: bool,
    pub last: Option<std::time::Instant>,
    pub updated: String,
    pub log: String,
    pub confirm: Option<Action>,
    /// Nachtbewaking: grafieken en meldingen.
    pub monitor: nachtwacht_core::watch::Monitor,
    pub history_busy: bool,
    pub history_last: Option<std::time::Instant>,
    /// Laatste opname als JPG, met het aantal opnames toen hij werd opgehaald.
    pub thumb: Option<(usize, egui::TextureHandle, std::sync::Arc<Vec<u8>>)>,
    pub thumb_busy: bool,
    /// Aantal opnames bij de laatste poging, zodat een mislukte poging niet blijft herhalen.
    pub thumb_tried: usize,
    pub alerts: Vec<nachtwacht_core::watch::Alert>,
    /// Meldingen die je hebt weggeklikt (tot ze vanzelf verdwijnen).
    pub dismissed: std::collections::HashSet<&'static str>,
    pub phone: phone::Phone,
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
    pub nina: NinaState,
    pub pipeline: pipeline_page::PipelineState,
    pub auto: auto_page::AutoState,
    /// Uitkomst van "Zet in NINA-sequence" op het tabblad Doelen.
    pub target_msg: Option<String>,
    /// Doel dat na bevestiging naar NINA gaat.
    pub target_confirm: Option<String>,
    pub sky: skyview::SkyState,
    pub tg: targets::TargetsUi,
    /// Doelen: 0 = survey met je 6D-kader, 1 = foto van Wikipedia
    pub img_mode: u8,
    /// Pooluitlijning: 0 = poolzoeker, 1 = zoekkaart
    pub polar_view: u8,
    /// Pooluitlijning met plate solving.
    pub polar: polar_page::PolarUi,
    pub coll: collimation_page::CollState,
    pub image: image_page::ImageState,
    pub edit: edit::EditState,
    /// De andere open beelden van Bewerken.
    pub edit_docs: edit::docs::Docs,
    pub stack: stack_page::StackState,
    pub projects: projects_page::ProjectsState,
    pub mosaic: mosaic_page::MosaicState,
    pub subs: subs_page::SubsState,
    /// Eigen aansturing van de apparatuur (tabblad Apparatuur).
    pub devices: devices::DevicesState,
    /// Kadreerhulp (tabblad Kadreren).
    pub framing: framing_page::FramingState,
    pub combine: combine_page::CombineState,
    /// Een scherm vraagt om naar een ander tabblad te gaan.
    pub goto: Option<Page>,
    /// Tabblad Sequentie: plannen, controle en de lopende nacht.
    pub seq: sequence::SeqState,
    /// De lopende oefening (oefenmodus), anders `None`.
    pub practice: Option<practice::Practice>,
    pub practice_ui: practice::page::StartUi,
    /// Een scherm vraagt om te beginnen of te stoppen met oefenen.
    pub practice_ask: Option<practice::Ask>,
    pub tx: Sender<Msg>,
}

/// Middag van de dag waarop de nacht begint (voor 12 uur 's middags: de nacht van gisteren).
fn night_noon(offset_days: i64) -> DateTime<Utc> {
    let now = nachtwacht_core::clock::local();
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
    /// Een verse staat bij deze instellingen (bij de start, en voor de oefenmodus).
    pub fn new(settings: Settings, tx: Sender<Msg>) -> Self {
        let loc = settings.location();
        let night = night_for(loc.lat, loc.lon, loc.elevation, night_noon(0));
        let mut sh = Self {
            settings,
            day_offset: 0,
            night,
            plans: vec![],
            selected: None,
            sort_key: targets::SortKey::Score,
            sort_desc: true,
            weather: WeatherState::default(),
            update: UpdateState {
                phase: UpdatePhase::Idle,
                restart_after: false,
                dismissed: None,
                last_check: None,
                restart_pending: false,
            },
            nina: NinaState {
                auto: true,
                ..Default::default()
            },
            pipeline: Default::default(),
            auto: Default::default(),
            target_msg: None,
            target_confirm: None,
            sky: Default::default(),
            tg: Default::default(),
            img_mode: 0,
            polar_view: 0,
            polar: Default::default(),
            coll: Default::default(),
            image: Default::default(),
            edit: Default::default(),
            edit_docs: Default::default(),
            stack: Default::default(),
            projects: Default::default(),
            mosaic: Default::default(),
            subs: Default::default(),
            devices: Default::default(),
            framing: Default::default(),
            combine: Default::default(),
            goto: None,
            seq: Default::default(),
            practice: None,
            practice_ui: Default::default(),
            practice_ask: None,
            tx,
        };
        sh.recompute();
        sh
    }

    pub fn recompute(&mut self) {
        let loc = self.settings.location();
        self.night = night_for(loc.lat, loc.lon, loc.elevation, night_noon(self.day_offset));
        let (hz, optics) = (self.settings.horizon(), self.settings.optics());
        let own = self.settings.own_targets();
        self.plans = nachtwacht_core::catalog::targets()
            .iter()
            .chain(own.iter().filter(|o| {
                !nachtwacht_core::catalog::targets()
                    .iter()
                    .any(|t| t.name == o.name)
            }))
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

    /// Laat eerst het bewaarde weer zien (als dat er is) en haal daarna een nieuwe verwachting op.
    pub fn load_cached_weather(&mut self) {
        let loc = self.settings.location();
        if let Some((hours, at)) = load_weather_cache(loc.lat, loc.lon) {
            self.weather.hours = hours;
            self.weather.fetched = Some(at);
        }
    }

    pub fn refresh_weather(&mut self, ctx: &egui::Context) {
        if let Some(pr) = &self.practice {
            // een oefennacht heeft zijn eigen weer
            self.weather.hours = practice::weather(&pr.night, pr.level);
            return;
        }
        let loc = self.settings.location();
        self.weather.loading = true;
        self.weather.error = None;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = fetch_weather(loc.lat, loc.lon).map(|(hours, raw)| {
                save_weather_cache(loc.lat, loc.lon, &raw);
                hours
            });
            let _ = tx.send(Msg::Weather(res));
            ctx.request_repaint();
        });
    }

    pub fn nina_client(&self) -> NinaClient {
        let n = &self.settings.data["nina"];
        NinaClient::new(
            n["host"].as_str().unwrap_or("localhost"),
            n["port"].as_u64().unwrap_or(1888) as u16,
        )
    }

    fn spawn(&self, ctx: &egui::Context, job: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    pub fn refresh_nina(&mut self, ctx: &egui::Context) {
        self.nina.busy = true;
        self.nina.last = Some(std::time::Instant::now());
        let cli = self.nina_client();
        self.spawn(ctx, move || Msg::Nina(cli.status().map_err(|e| e.0)));
    }

    fn refresh_history(&mut self, ctx: &egui::Context) {
        self.nina.history_busy = true;
        self.nina.history_last = Some(std::time::Instant::now());
        let cli = self.nina_client();
        self.spawn(ctx, move || {
            Msg::NinaHistory(cli.image_history().map_err(|e| e.0))
        });
    }

    fn refresh_thumb(&mut self, ctx: &egui::Context, count: usize) {
        self.nina.thumb_busy = true;
        self.nina.thumb_tried = count;
        let cli = self.nina_client();
        self.spawn(ctx, move || {
            Msg::NinaThumb(count, cli.latest_image_jpg(70).map_err(|e| e.0))
        });
    }

    /// Bewaking: status elke 5 s, beeldgeschiedenis elke 30 s, nieuwe opname ophalen
    /// zodra er een bij is. Loopt op elk tabblad, zodat meldingen altijd komen.
    fn watch_tick(&mut self, ctx: &egui::Context) {
        let due =
            |t: Option<std::time::Instant>, s: f32| t.is_none_or(|t| t.elapsed().as_secs_f32() > s);
        // zonder NINA-koppeling wordt NINA niet bevraagd
        let auto = self.nina.auto && self.settings.nina_enabled();
        if auto && !self.nina.busy && due(self.nina.last, 5.0) {
            self.refresh_nina(ctx);
        }
        let connected = self.nina.status.is_some();
        if auto && connected && !self.nina.history_busy && due(self.nina.history_last, 30.0) {
            self.refresh_history(ctx);
        }
        let n = self.nina.monitor.frames.len();
        if connected && n > 0 && !self.nina.thumb_busy && n > self.nina.thumb_tried {
            self.refresh_thumb(ctx, n);
        }
        let lim = nachtwacht_core::watch::Limits::from_json(&self.settings.data["watch"]);
        let alerts =
            self.nina
                .monitor
                .alerts(&self.weather.hours, nachtwacht_core::clock::now(), &lim);
        // weggeklikte meldingen komen pas terug als ze eerst zijn verdwenen
        self.nina
            .dismissed
            .retain(|k| alerts.iter().any(|a| a.key == *k));
        let new = alerts.iter().any(|a| {
            a.level >= nachtwacht_core::watch::Level::Warning
                && !self.nina.dismissed.contains(a.key)
                && !self.nina.alerts.iter().any(|o| o.key == a.key)
        });
        if new {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Critical,
            ));
        }
        self.nina.alerts = alerts;
        let ph = &self.settings.data["phone"];
        let (on, port) = (
            ph["enabled"].as_bool().unwrap_or(false),
            ph["port"].as_u64().unwrap_or(8642) as u16,
        );
        self.nina.phone.sync(on, port);
        if self.nina.phone.running() {
            self.update_phone_view();
        }
        if auto {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    fn update_phone_view(&mut self) {
        let m = &self.nina.monitor;
        let last = m.last();
        let lights = m.lights();
        let now = nachtwacht_core::clock::now();
        let view = phone::View {
            updated: self.nina.updated.clone(),
            connected: self.nina.status.is_some(),
            rows: self
                .nina
                .status
                .as_ref()
                .map(nachtwacht_core::nina::describe)
                .unwrap_or_default(),
            alerts: self
                .nina
                .alerts
                .iter()
                .map(|a| (a.level, a.text.clone()))
                .collect(),
            frames: lights.len(),
            hfr: lights.last().and_then(|f| f.hfr),
            rms: last.and_then(|s| s.rms_total),
            flip: last.and_then(|s| s.flip.clone()),
            weather: self
                .weather
                .hours
                .iter()
                .filter(|h| h.time + chrono::Duration::minutes(59) >= now)
                .take(4)
                .map(|h| (widgets::local(h.time), h.low.max(h.mid), h.dew_margin()))
                .collect(),
            jpg: self.nina.thumb.as_ref().map(|t| t.2.clone()),
            focus: self.focus_phone(),
            polar: self.polar_phone(),
            nina: self.settings.nina_enabled(),
        };
        if let Ok(mut v) = self.nina.phone.view.lock() {
            *v = view;
        }
    }

    pub fn nina_action(&mut self, ctx: &egui::Context, a: Action) {
        let cli = self.nina_client();
        self.nina.log = format!("{}…", a.label());
        self.spawn(ctx, move || {
            Msg::NinaAction(match cli.action(a) {
                Ok(r) => format!("{}: {r}", a.label()),
                Err(e) => tr!("{a} mislukt: {e}", a = a.label(), e = e),
            })
        });
    }

    /// Zet het doel (met de bewaarde uitsnede) in de sequence van NINA.
    pub fn send_target(&mut self, ctx: &egui::Context, t: &nachtwacht_core::catalog::Target) {
        let fr = &self.settings.data["framing"][&t.name];
        let (xi, eta, rot) = (
            fr[0].as_f64().unwrap_or(0.0),
            fr[1].as_f64().unwrap_or(0.0),
            fr[2].as_f64().unwrap_or(0.0),
        );
        let framed = !fr.is_null();
        let (ra, dec) = nachtwacht_core::sky::deproject(t.ra_h * 15.0, t.dec_d, xi, eta);
        let cli = self.nina_client();
        let name = t.name.clone();
        self.target_msg = Some(tr!("{name} naar NINA sturen…", name = name));
        self.spawn(ctx, move || {
            Msg::TargetSent(match cli.set_sequence_target(&name, ra, dec, 0, rot) {
                Ok(_) if framed => tr!("{name} staat in de sequence, met jouw uitsnede: {a}, {a2}, draaiing {rot}°. Zonder rotator draai je de camera zelf.", name = name, a = nachtwacht_core::sky::ra_str(ra), a2 = nachtwacht_core::sky::dec_str(dec), rot = format!("{:+.0}", rot)),
                Ok(_) => tr!("{name} staat in de sequence.", name = name),
                Err(e) => e.0,
            })
        });
    }

    /// Zet het nachtplan in NINA: doel 1 in target-container 1, doel 2 in container 2, enz.
    pub fn send_plan(&mut self, ctx: &egui::Context, names: Vec<String>) {
        let cli = self.nina_client();
        let jobs: Vec<(String, f64, f64, f64)> = names
            .iter()
            .filter_map(|n| self.plans.iter().find(|p| &p.target.name == n))
            .map(|p| {
                let t = &p.target;
                let (xi, eta, rot) = targets::framing(self, &t.name);
                let (ra, dec) = nachtwacht_core::sky::deproject(t.ra_h * 15.0, t.dec_d, xi, eta);
                (t.name.clone(), ra, dec, rot)
            })
            .collect();
        self.target_msg = Some(tr!("Nachtplan naar NINA sturen…").into());
        self.spawn(ctx, move || {
            let mut ok = Vec::new();
            for (i, (name, ra, dec, rot)) in jobs.iter().enumerate() {
                if let Err(e) = cli.set_sequence_target(name, *ra, *dec, i as u32, *rot) {
                    return Msg::TargetSent(tr!("{a} van de {a2} doelen staan in NINA. {name} lukte niet: {a3}. Heeft de sequence {a2} target-containers?", a = ok.len(), a2 = jobs.len(), name = name, a3 = e.0));
                }
                ok.push(name.clone());
            }
            Msg::TargetSent(tr!("Nachtplan staat in NINA: {a}.", a = ok.join(", ")))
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

    /// Is er werk bezig dat een herstart zou afbreken (stapelen, pijplijn, bewerken)?
    pub fn busy_work(&self) -> Option<String> {
        if let Some(s) = self.seq_busy() {
            Some(s)
        } else if self.stack.running {
            Some(tr!("Er wordt nog gestapeld.").into())
        } else if self.auto.running {
            Some(tr!("De automatische nacht wordt verwerkt.").into())
        } else if self.pipeline.child.is_some() {
            Some(tr!("De pijplijn draait nog.").into())
        } else if self.devices.cam.busy() {
            Some(tr!("De camera neemt nog op.").into())
        } else if self.edit.busy || self.edit.scripts.batch_running {
            Some(tr!("Een bewerking is nog bezig.").into())
        } else {
            None
        }
    }

    /// Update downloaden en installeren; met `restart` start Nightgazer daarna vanzelf opnieuw.
    pub fn install_update(&mut self, ctx: &egui::Context, info: ReleaseInfo, restart: bool) {
        self.update.restart_after = restart;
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

fn fetch_weather(lat: f64, lon: f64) -> Result<(Vec<Hour>, serde_json::Value), String> {
    // Voor tests en schermafbeeldingen zonder internet: verwachting uit een bestand.
    if let Some(f) = std::env::var_os("NACHTWACHT_WEATHER_FILE") {
        let text = std::fs::read_to_string(f).map_err(|e| e.to_string())?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        return Ok((weather::parse(&json)?, json));
    }
    if std::env::var_os("NACHTWACHT_OFFLINE").is_some() {
        return Err(tr!("offline (NACHTWACHT_OFFLINE)").into());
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
    Ok((weather::parse(&json)?, json))
}

struct App {
    page: Page,
    red: bool,
    sh: Shared,
    rx: Receiver<Msg>,
    logo: Option<egui::TextureHandle>,
    first_frame: bool,
    /// Welkom tonen bij de allereerste start (nog geen instellingenbestand).
    welcome: bool,
    /// Vinkje in het welkom: de hemelfoto's van de hele hemel downloaden.
    welcome_sky: bool,
    bar: topbar::TopBar,
    /// De gewone staat, opzijgezet zolang er geoefend wordt.
    parked: Option<(Shared, Receiver<Msg>)>,
}

impl App {
    /// Beginnen of stoppen met oefenen: de gewone staat gaat opzij, of komt terug.
    fn practice_switch(&mut self, ctx: &egui::Context) {
        match self.sh.practice_ask {
            Some(practice::Ask::Start(o)) => {
                self.sh.practice_ask = None;
                if self.parked.is_some() || self.sh.practice_blocked().is_some() {
                    return;
                }
                // de (nog lege) hub los van de gedeelde simulator
                self.sh.devices.shutdown();
                let (tx, rx) = channel();
                match practice::begin(&self.sh.settings, o, |s| Shared::new(s, tx)) {
                    Ok(new) => {
                        let old = std::mem::replace(&mut self.sh, new);
                        self.parked = Some((old, std::mem::replace(&mut self.rx, rx)));
                        self.page = Page::Practice;
                    }
                    Err(e) => self.sh.practice_ui.error = Some(e),
                }
            }
            Some(practice::Ask::Stop) => {
                if !self.sh.practice_wind_down() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    return;
                }
                let Some((old, rx)) = self.parked.take() else {
                    return;
                };
                self.sh.devices.shutdown();
                self.sh.devices.shutdown_guiding();
                self.sh = old;
                self.rx = rx;
                practice::end();
                self.sh.practice_ui = Default::default();
                self.page = Page::Practice;
            }
            None => {}
        }
    }

    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        fx::start_fps_log();
        let (tx, rx) = channel();
        let settings = Settings::load_default();
        let lang = std::env::var("NACHTWACHT_LANG")
            .ok()
            .or_else(|| settings.data["ui"]["lang"].as_str().map(str::to_string))
            .unwrap_or_default();
        nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::from_code(&lang));
        settings_page::apply_performance(&settings.data);
        let welcome = std::env::var_os("NACHTWACHT_WELCOME").is_some()
            || (!settings.path.exists() && std::env::var_os("NACHTWACHT_PAGE").is_none());
        let mut sh = Shared::new(settings, tx);
        sh.load_cached_weather();
        sh.refresh_weather(&cc.egui_ctx);
        sh.seq_env_hook(&cc.egui_ctx);
        // Voor tests en schermafbeeldingen: een donut-beeld meteen meten, of een andere weergave.
        if let Ok(f) = std::env::var("NACHTWACHT_DONUT_FILE") {
            sh.coll.path = f;
            collimation_page::open_path(&mut sh, &cc.egui_ctx);
        }
        if let Ok(f) = std::env::var("NACHTWACHT_IMAGE_FILE") {
            sh.image.path = f;
            sh.image_open(&cc.egui_ctx);
        }
        if let Ok(f) = std::env::var("NACHTWACHT_EDIT_FILE") {
            if let Ok(t) = std::env::var("NACHTWACHT_EDIT_STEPS") {
                sh.edit.auto_replay = std::fs::read_to_string(&t)
                    .ok()
                    .and_then(|j| nachtwacht_imaging::workflow::Workflow::from_json(&j).ok());
            }
            if let Ok(k) = std::env::var("NACHTWACHT_EDIT_KIND") {
                if let Some(kind) = nachtwacht_imaging::workflow::Kind::ALL
                    .into_iter()
                    .find(|x| x.key() == k)
                {
                    sh.edit.kind = kind;
                    sh.edit.draft = kind.default_step();
                }
            }
            if let Ok(m) = std::env::var("NACHTWACHT_EDIT_MASK") {
                sh.edit.mask =
                    nachtwacht_imaging::mask::MaskType::from_key(&m).map(|t| t.default_mask());
                sh.edit.mask_show = true;
            }
            if let Ok(c) = std::env::var("NACHTWACHT_EDIT_CMDS") {
                sh.edit.pending_cmds = c.split(';').map(|x| x.trim().to_string()).collect();
            }
            sh.edit.path = f;
            sh.edit_open(&cc.egui_ctx);
        }
        if let Ok(f) = std::env::var("NACHTWACHT_EDIT_PROJECT") {
            sh.edit_project_open(&cc.egui_ctx, Some(f));
        }
        if let Ok(d) = std::env::var("NACHTWACHT_STACK_DIR") {
            sh.stack.dir = d;
            sh.stack_scan(&cc.egui_ctx);
        }
        sh.dev_env_hooks(&cc.egui_ctx);
        sh.polar_env_hook(&cc.egui_ctx);
        sh.framing_env_hook();
        sh.framing_sky_resume(&cc.egui_ctx);
        combine_page::env_hooks(&mut sh);
        if std::env::var_os("NACHTWACHT_POLAR_FINDER").is_some() {
            sh.polar_view = 1;
        }
        // voor schermafbeeldingen: doen alsof er een update klaarstaat
        if let Ok(v) = std::env::var("NACHTWACHT_UPDATE_DEMO") {
            sh.update.phase = match std::env::var("NACHTWACHT_UPDATE_DEMO_PHASE").as_deref() {
                Ok("installed") => {
                    sh.update.restart_after = true;
                    UpdatePhase::Installed(v)
                }
                Ok("downloading") => {
                    sh.update.restart_after = true;
                    UpdatePhase::Downloading(0.42)
                }
                _ => UpdatePhase::Available(ReleaseInfo {
                    version: v,
                    notes: String::new(),
                    zip_url: String::new(),
                    sha_url: None,
                    page_url: String::new(),
                    size: 0,
                    prerelease: true,
                }),
            };
        }
        if auto_update_check(&sh) {
            sh.update.last_check = Some(0.0);
            sh.check_update(&cc.egui_ctx);
        }
        let logo = image::load_from_memory(include_bytes!("../assets/nightgazer-logo.png"))
            .ok()
            .map(|img| {
                // lege rand rond het woordmerk weghalen, zodat het precies uitlijnt
                let rgba = crop_transparent(img.to_rgba8());
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [rgba.width() as usize, rgba.height() as usize],
                    rgba.as_raw(),
                );
                // mipmaps: scherp en zonder kartels als het logo klein getekend wordt
                let opts = egui::TextureOptions::LINEAR
                    .with_mipmap_mode(Some(egui::TextureFilter::Linear));
                cc.egui_ctx.load_texture("logo", ci, opts)
            });
        // tabblad: uit de omgeving (tests), anders het laatst gebruikte
        let page = std::env::var("NACHTWACHT_PAGE")
            .ok()
            .and_then(|k| Page::from_key(&k))
            .or_else(|| {
                std::env::var_os("NACHTWACHT_PAGE")
                    .is_none()
                    .then(|| {
                        sh.settings.data["ui"]["page"]
                            .as_str()
                            .and_then(Page::from_key)
                    })
                    .flatten()
            })
            .unwrap_or(Page::Tonight);
        // testhaak: meteen beginnen met oefenen (zie docs/nightgazer/ontwikkelen.md)
        if let Ok(v) = std::env::var("NACHTWACHT_PRACTICE") {
            sh.practice_ask = Some(practice::Ask::Start(practice::StartOpts::from_hook(&v)));
        }
        let red = std::env::var_os("NACHTWACHT_RED").is_some();
        Self {
            page,
            red,
            sh,
            rx,
            logo,
            first_frame: true,
            welcome,
            welcome_sky: false,
            bar: topbar::TopBar::default(),
            parked: None,
        }
    }
}

impl App {
    fn show_welcome(&mut self, ctx: &egui::Context, p: &theme::Palette) {
        use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke};
        let loc = self.sh.settings.location();
        let eq = self.sh.settings.equipment();
        let mut close: Option<Option<Page>> = None;
        // achtergrond: het scherm verduisterd, zodat het welkom alle aandacht krijgt
        let screen = ctx.content_rect();
        let bg = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique("welkom-achtergrond"),
        ));
        bg.rect_filled(
            screen,
            egui::CornerRadius::ZERO,
            p.night.gamma_multiply(0.86),
        );

        /// Een stap van het welkom: icoon in een rondje, titel, de huidige waarde en een zin uitleg.
        fn step(
            ui: &mut egui::Ui,
            p: &theme::Palette,
            n: usize,
            icon: Option<icons::Icon>,
            title: &str,
            value: &str,
            why: &str,
        ) {
            ui.horizontal_top(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
                let c = r.center();
                ui.painter().circle_filled(c, 18.0, p.accent_soft);
                ui.painter()
                    .circle_stroke(c, 18.0, Stroke::new(1.0, p.accent.gamma_multiply(0.5)));
                let ir = Rect::from_center_size(c, vec2(18.0, 18.0));
                match icon {
                    Some(i) => icons::paint(ui.painter(), ir, i, p.accent),
                    None => {
                        // plaatspin: rondje met een punt eronder
                        let top = c - vec2(0.0, 3.0);
                        ui.painter().add(egui::Shape::convex_polygon(
                            vec![
                                top + vec2(-5.2, 1.8),
                                top + vec2(5.2, 1.8),
                                c + vec2(0.0, 8.5),
                            ],
                            p.accent,
                            Stroke::NONE,
                        ));
                        ui.painter().circle_filled(top, 5.6, p.accent);
                        ui.painter().circle_filled(top, 2.2, p.accent_soft);
                    }
                }
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{n}"))
                                .family(egui::FontFamily::Monospace)
                                .size(11.5)
                                .color(p.faint),
                        );
                        ui.label(
                            RichText::new(title)
                                .family(theme::semibold())
                                .size(14.5)
                                .color(p.ink),
                        );
                    });
                    if !value.is_empty() {
                        ui.add(
                            egui::Label::new(RichText::new(value).size(13.0).color(p.ink))
                                .truncate(),
                        );
                    }
                    ui.add(egui::Label::new(RichText::new(why).size(12.5).color(p.muted)).wrap());
                });
            });
        }

        /// De volgorde van een avond als stippen op een lijn; de stippen lichten bij het openen
        /// één keer na elkaar op (rustig), daarna staat alles stil.
        fn night_line(ui: &mut egui::Ui, p: &theme::Palette, names: &[&str]) {
            let w = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(w, 54.0), Sense::hover());
            if !ui.is_rect_visible(rect) || names.len() < 2 {
                return;
            }
            let painter = ui.painter_at(rect);
            let n = names.len();
            let x0 = rect.left() + 40.0;
            let x1 = rect.right() - 46.0;
            let y = rect.center().y;
            let xs: Vec<f32> = (0..n)
                .map(|i| x0 + (x1 - x0) * i as f32 / (n - 1) as f32)
                .collect();
            // één keer oplichten, vanaf het eerste beeld van het welkom
            let id = egui::Id::unique("welkom-lijn");
            let now = ui.input(|i| i.time);
            let start: f64 = ui.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
            let f = if fx::level() == fx::Level::Off {
                1.0
            } else {
                fx::fade_progress(now, start + 0.3, 1.6)
            };
            if f < 1.0 {
                ui.ctx().request_repaint();
            }
            let lit = fx::ease_in_out(f) * (n - 1) as f32;
            painter.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.5, p.border));
            let xe = x0 + (x1 - x0) * lit / (n - 1) as f32;
            painter.line_segment([pos2(x0, y), pos2(xe, y)], Stroke::new(1.5, p.accent));
            for (i, (x, name)) in xs.iter().zip(names).enumerate() {
                let on = lit + 0.01 >= i as f32;
                let c = pos2(*x, y);
                if on {
                    painter.circle_filled(c, 7.5, p.accent.gamma_multiply(0.18));
                    painter.circle_filled(c, 4.0, p.accent);
                } else {
                    painter.circle_filled(c, 4.0, p.surface);
                    painter.circle_stroke(c, 4.0, Stroke::new(1.0, p.border));
                }
                // namen om en om boven en onder de lijn, zodat lange namen elkaar niet raken
                let (pos, align) = if i % 2 == 0 {
                    (c + vec2(0.0, -11.0), Align2::CENTER_BOTTOM)
                } else {
                    (c + vec2(0.0, 11.0), Align2::CENTER_TOP)
                };
                painter.text(
                    pos,
                    align,
                    *name,
                    FontId::proportional(11.5),
                    if on { p.ink } else { p.muted },
                );
            }
        }

        egui::Modal::new(egui::Id::unique("welkom"))
            .frame(egui::Frame::popup(&ctx.global_style()).inner_margin(20.0))
            .backdrop_color(egui::Color32::TRANSPARENT)
            .show(ctx, |ui| {
                ui.set_width(500.0);
                // kop: een stukje sterrenhemel met een planeet waar een maantje omheen draait
                let (band, _) = ui.allocate_exact_size(vec2(500.0, 120.0), Sense::hover());
                {
                    let painter = ui.painter_at(band);
                    painter.rect_filled(band, egui::CornerRadius::same(8), p.night);
                    let r = egui::Rect::from_min_max(
                        egui::pos2(band.center().x + 10.0, band.top()),
                        band.max,
                    );
                    widgets::illustration_in(ui, p, r, widgets::Illustration::Planet);
                    painter.text(
                        band.left_center() + vec2(20.0, -12.0),
                        Align2::LEFT_CENTER,
                        tr!("Welkom bij Nightgazer"),
                        FontId::new(21.0, theme::semibold()),
                        p.ink,
                    );
                    painter.text(
                        band.left_center() + vec2(20.0, 14.0),
                        Align2::LEFT_CENTER,
                        tr!("Van planning tot eindbeeld"),
                        FontId::proportional(13.0),
                        p.muted,
                    );
                }
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    widgets::help_text(
                        ui,
                        p,
                        tr!("Drie dingen en je kunt beginnen. Alles kun je later aanpassen in Instellingen."),
                    );
                });
                let row = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(vec2(500.0, 32.0), row, |ui| {
                    ui.label(RichText::new(tr!("Taal")).size(12.5).color(p.muted));
                    let mut lang = nachtwacht_i18n::lang();
                    let opts = [
                        (nachtwacht_i18n::Lang::Nl, nachtwacht_i18n::Lang::Nl.name()),
                        (nachtwacht_i18n::Lang::En, nachtwacht_i18n::Lang::En.name()),
                    ];
                    if widgets::segmented(ui, p, &mut lang, &opts) {
                        nachtwacht_i18n::set_lang(lang);
                        self.sh.settings.section_mut("ui")["lang"] = serde_json::json!(lang.code());
                    }
                });
                ui.add_space(14.0);
                step(
                    ui,
                    p,
                    1,
                    None,
                    tr!("Je plek"),
                    &format!(
                        "{} · {:.2}° N {:.2}° {}",
                        loc.name,
                        loc.lat,
                        loc.lon,
                        tr!("O")
                    ),
                    tr!("Hiermee rekent de app de nacht, de maan en het weer uit."),
                );
                ui.add_space(12.0);
                step(
                    ui,
                    p,
                    2,
                    Some(icons::Icon::Devices),
                    tr!("Je uitrusting en horizon"),
                    &tr!("{a} met {a2}", a = eq.telescope, a2 = eq.camera),
                    tr!("Hiermee bepaalt de app wat in je beeld past en wanneer een doel vrij staat."),
                );
                ui.add_space(12.0);
                step(
                    ui,
                    p,
                    3,
                    Some(icons::Icon::Moon),
                    tr!("Je eerste nacht"),
                    "",
                    tr!("Een avond gaat in deze volgorde; de Checklist loopt hem met je af."),
                );
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.add_space(42.0);
                    let names = [
                        tr!("Apparatuur"),
                        tr!("Pooluitlijning"),
                        tr!("Scherpstellen"),
                        tr!("Kadreren"),
                        tr!("Sequentie"),
                        tr!("Automatisch"),
                    ];
                    ui.vertical(|ui| night_line(ui, p, &names));
                });
                if !self.sh.settings.nina_enabled() {
                    ui.horizontal(|ui| {
                        ui.add_space(42.0);
                        widgets::help_text(
                            ui,
                            p,
                            tr!(
                                "Neem je liever op met NINA? Zet dan in Instellingen de NINA-koppeling aan."
                            ),
                        );
                    });
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(42.0);
                    ui.vertical(|ui| {
                        let (_, mb) = nachtwacht_solve::hips::allsky_estimate(5, Some(loc.lat));
                        widgets::check(
                            ui,
                            p,
                            &mut self.welcome_sky,
                            tr!(
                                "Hemelfoto's van de hele hemel downloaden (ongeveer {s} GB)",
                                s = crate::framing_page::dec1(mb / 1024.0)
                            ),
                        );
                        widgets::help_text(
                            ui,
                            p,
                            tr!("Voor Kadreren: een echte foto van de hemel achter je beeldveld, ook zonder internet. Loopt op de achtergrond; kan ook later, in Kadreren."),
                        );
                    });
                });
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    if widgets::primary(ui, p, tr!("Naar Instellingen")).clicked() {
                        close = Some(Some(Page::Settings));
                    }
                    if widgets::normal(ui, p, tr!("Eerst oefenen"))
                        .on_hover_text(tr!("Een hele nacht nadoen met een nagebootste telescoop"))
                        .clicked()
                    {
                        close = Some(Some(Page::Practice));
                    }
                    if widgets::normal(ui, p, tr!("Later")).clicked() {
                        close = Some(None);
                    }
                });
            });
        if let Some(go) = close {
            self.welcome = false;
            if self.welcome_sky {
                self.sh.framing_sky_start(ctx, 5);
            }
            if let Some(pg) = go {
                self.page = pg;
            }
            // vanaf nu bestaat het instellingenbestand, dus geen welkom meer
            let _ = self.sh.settings.save();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            Store::default_store().mark_boot_ok(nachtwacht_core::VERSION);
            // oude installatie (nachtwacht.exe) omzetten naar Nightgazer.exe
            std::thread::spawn(nachtwacht_update::migrate::after_boot);
        }
        // tijdens gebruik af en toe opnieuw naar updates zoeken
        let t_now = ctx.input(|i| i.time);
        if auto_update_check(&self.sh) && self.sh.update.due(t_now) {
            self.sh.update.last_check = Some(t_now);
            self.sh.check_update(ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(600));
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Weather(Ok(h)) => {
                    self.sh.weather = WeatherState {
                        hours: h,
                        loading: false,
                        error: None,
                        fetched: Some(Utc::now()),
                    };
                }
                Msg::Weather(Err(e)) => {
                    // het bewaarde weer blijft staan; alleen de fout erbij
                    self.sh.weather.loading = false;
                    self.sh.weather.error = Some(e);
                }
                Msg::Update(p) => {
                    let installed = matches!(p, UpdatePhase::Installed(_));
                    self.sh.update.phase = p;
                    if installed && self.sh.update.restart_after && self.sh.busy_work().is_none() {
                        self.restart_for_update(ctx);
                    }
                }
                Msg::Nina(r) => {
                    self.sh.nina.busy = false;
                    match r {
                        Ok(st) => {
                            let s =
                                nachtwacht_core::watch::sample(&st, nachtwacht_core::clock::now());
                            self.sh.nina.monitor.push(s);
                            self.sh.nina.status = Some(st);
                            self.sh.nina.error = None;
                            self.sh.nina.updated = nachtwacht_core::clock::local()
                                .format("%H:%M:%S")
                                .to_string();
                        }
                        Err(e) => {
                            self.sh.nina.monitor.lost(nachtwacht_core::clock::now());
                            self.sh.nina.status = None;
                            self.sh.nina.error = Some(e);
                        }
                    }
                }
                Msg::NinaAction(t) => {
                    self.sh.nina.log = t;
                    self.sh.nina.last = None; // meteen verversen
                }
                Msg::NinaHistory(r) => {
                    self.sh.nina.history_busy = false;
                    if let Ok(v) = r {
                        self.sh.nina.monitor.frames = nachtwacht_core::watch::parse_history(&v);
                    }
                }
                Msg::NinaThumb(n, r) => {
                    self.sh.nina.thumb_busy = false;
                    if let Some((bytes, img)) = r
                        .ok()
                        .and_then(|b| image::load_from_memory(&b).ok().map(|i| (b, i)))
                    {
                        {
                            let rgba = img.to_rgba8();
                            let ci = egui::ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            );
                            let tex = ctx.load_texture("nina-laatste", ci, Default::default());
                            self.sh.nina.thumb = Some((n, tex, std::sync::Arc::new(bytes)));
                        }
                    }
                }
                Msg::Resolved(name, r) => targets::resolved(&mut self.sh, name, r),
                Msg::TargetSent(t) => self.sh.target_msg = Some(t),
                Msg::PipelineLine(l) => {
                    let log = &mut self.sh.pipeline.log;
                    log.push_str(&l);
                    log.push('\n');
                    if log.len() > 400_000 {
                        let cut = log.len() - 300_000;
                        let cut = (cut..log.len())
                            .find(|i| log.is_char_boundary(*i))
                            .unwrap_or(cut);
                        log.drain(..cut);
                    }
                }
                Msg::Sky(key, res) => self.sh.sky_loaded(ctx, key, res),
                Msg::Donut(res) => self.sh.coll_done(ctx, res),
                Msg::ImageLoaded(res) => self.sh.image_loaded(res),
                Msg::ImageSaved(res) => {
                    self.sh.image.busy = false;
                    self.sh.image.message = Some(match res {
                        Ok(p) => (tr!("Opgeslagen: {p}", p = p), false),
                        Err(e) => (e, true),
                    });
                }
                Msg::Edit(m) => self.sh.edit_msg(ctx, m),
                Msg::Combine(m) => self.sh.combine_msg(ctx, *m),
                Msg::StackScanned(res) => {
                    let st = &mut self.sh.stack;
                    st.scanning = false;
                    match res {
                        Ok(b) => {
                            let (frames, plan) = *b;
                            st.frames = frames;
                            st.plan = Some(plan);
                            // testhaak: meteen stapelen (één keer)
                            if std::env::var_os("NACHTWACHT_STACK_RUN").is_some()
                                && !st.auto_started
                            {
                                st.auto_started = true;
                                self.sh.stack_run(ctx);
                            }
                        }
                        Err(e) => st.error = Some(e),
                    }
                }
                Msg::StackLine(l) => self.sh.stack.log.push(l),
                Msg::ProjectsLoaded(f) => self.sh.projects_loaded(*f),
                Msg::ProjectLine(l) => self.sh.projects.log.push(l),
                Msg::MosaicLine(l) => self.sh.mosaic.log.push(l),
                Msg::SubsProgress(a, b) => self.sh.subs.progress = (a, b),
                Msg::SubsRow(r) => self.sh.subs_row(ctx, *r),
                Msg::SubsSkipped(l) => self.sh.subs.skipped.push(l),
                Msg::SubsAdvice(a) => self.sh.subs.advice = Some(a),
                Msg::SubsDone(r) => self.sh.subs_done(r),
                Msg::MosaicDone(res) => self.sh.mosaic_done(res),
                Msg::ProjectDone(k, res) => self.sh.project_done(k, res),
                Msg::StackDone(res) => {
                    let st = &mut self.sh.stack;
                    st.running = false;
                    st.cancel = None;
                    match res {
                        Ok(o) => {
                            st.result = Some(o.stack.clone());
                            crate::stack_page::remember_dither(&mut self.sh.settings, &o);
                            let (found, _) = combine_page::from_outcome(&o);
                            combine_page::remember(&mut self.sh.settings, &found);
                            self.sh.stack.outcome = Some(*o);
                        }
                        Err(e) if e == nachtwacht_imaging::stack::CANCELLED => {
                            st.log.push(tr!("Afgebroken.").into());
                        }
                        Err(e) => {
                            st.error = Some(files::friendly(tr!("Stapelen"), &e));
                            st.log.push(tr!("Mislukt: {e}", e = e));
                        }
                    }
                }
                Msg::StackImported(res) => {
                    let st = &mut self.sh.stack;
                    st.running = false;
                    match res {
                        Ok(0) => st.log.push(
                            tr!("Geen groepen van minstens twee darks of bias gevonden.").into(),
                        ),
                        Ok(n) => st.log.push(tr!("{n} masters toegevoegd.", n = n)),
                        Err(e) => st.log.push(tr!("Mislukt: {e}", e = e)),
                    }
                    // het plan kan nu een master uit de bibliotheek gebruiken
                    if self.sh.stack.plan.is_some() {
                        self.sh.stack_scan(ctx);
                    }
                }
                Msg::PolarRun(run) => self.sh.polar.set_run(run),
                Msg::AutoBegin(why) => {
                    self.sh.auto.running = true;
                    self.sh.auto.error = None;
                    self.sh.auto.log.push(format!(
                        "▶ {} · {}",
                        nachtwacht_core::clock::local().format("%H:%M"),
                        why
                    ));
                    if !self.sh.seq.demo {
                        self.sh.mark_started();
                    }
                }
                Msg::AutoLine(l) => {
                    let log = &mut self.sh.auto.log;
                    log.push(l);
                    if log.len() > 2000 {
                        log.drain(..500);
                    }
                }
                Msg::AutoDone(res) => self.sh.auto_done(ctx, res),
                Msg::MailTested(res) => {
                    self.sh.auto.mail_testing = false;
                    self.sh.auto.mail_test = Some(res);
                }
                Msg::PipelineDone(code) => {
                    self.sh
                        .pipeline
                        .log
                        .push_str(&tr!("■ Klaar (code {code})\n", code = code));
                    self.sh.pipeline.child = None;
                    self.sh.pipeline.checked = false;
                }
            }
        }
        self.practice_switch(ctx);
        self.sh.watch_tick(ctx);
        self.sh.auto_tick(ctx);
        self.sh.dev_tick(ctx, self.page == Page::Devices);
        self.sh.polar_tick(ctx);
        self.sh.seq_tick(ctx, self.page == Page::Sequence);
        self.sh.practice_tick(ctx);
        // afsluiten terwijl de sequencer loopt: eerst vragen, dan veilig stoppen
        if ctx.input(|i| i.viewport().close_requested())
            && self.sh.seq.running()
            && self.sh.seq.closing.is_none()
            && !self.sh.seq.force_close
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.sh.seq.close_asked = true;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::R)) {
            self.red = !self.red;
        }
        let p = if self.red {
            let b = self.sh.settings.data["ui"]["red_brightness"]
                .as_f64()
                .unwrap_or(1.0);
            theme::red(b as f32)
        } else {
            theme::DARK
        };
        theme::apply(ctx, &p);
        fx::count_frame();
        fx::note_input(ctx);
        fx::set_level_from_setting(self.sh.settings.data["ui"]["animaties"].as_str());
        // tijdens een nacht, een stapeling of verwerking staat al het decor stil
        fx::set_night_running(
            self.sh.seq.running()
                || self.sh.stack.running
                || self.sh.auto.running
                || self.sh.pipeline.child.is_some()
                || self.sh.devices.cam.busy(),
        );
        let now = ctx.input(|i| i.time);
        self.bar.track(self.page, now);

        egui::Panel::top("bovenbalk")
            .exact_size(topbar::HEIGHT)
            .resizable(false)
            .frame(egui::Frame::new().fill(p.sidebar))
            .show(ui, |ui| {
                topbar::show(
                    ui,
                    &p,
                    self.logo.as_ref(),
                    &mut self.bar,
                    &mut self.page,
                    &mut self.red,
                    &mut self.sh,
                )
            });

        if self.sh.practice.is_some() {
            egui::Panel::top("oefenstrook")
                .exact_size(practice::page::STRIP_H)
                .resizable(false)
                .frame(egui::Frame::new().fill(p.accent_soft))
                .show(ui, |ui| {
                    practice::page::strip(ui, &p, &mut self.sh, self.page)
                });
        }

        egui::Panel::left("zijbalk")
            .exact_size(topbar::SIDEBAR_W)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar)
                    .inner_margin(egui::Margin::symmetric(14, 16)),
            )
            .show(ui, |ui| {
                // alleen een lijn aan de rechterkant (het logo staat in de bovenbalk)
                let full = ui.max_rect().expand2(egui::vec2(14.0, 16.0));
                ui.painter().line_segment(
                    [
                        egui::pos2(full.right() - 0.5, full.top()),
                        egui::pos2(full.right() - 0.5, full.bottom()),
                    ],
                    egui::Stroke::new(1.0, p.border),
                );
                let eq = self.sh.settings.equipment();
                let o = self.sh.settings.optics();
                let gear = format!(
                    "{:.0} mm f/{:.1} · {} · {}",
                    o.focal_length_mm,
                    o.focal_length_mm / o.aperture_mm.max(1.0),
                    eq.camera_short(),
                    eq.mount_short()
                );
                let r = ui.add(
                    egui::Label::new(RichText::new(&gear).size(11.5).color(p.muted))
                        .truncate()
                        .sense(egui::Sense::click()),
                );
                if r.on_hover_text(tr!(
                    "{a}\n{a2}\n{a3}\nKlik om te wijzigen",
                    a = eq.telescope,
                    a2 = eq.camera,
                    a3 = eq.mount
                ))
                .clicked()
                {
                    self.page = Page::Settings;
                }
                ui.add_space(12.0);
                let mut go: Option<Page> = None;
                let nina_on = self.sh.settings.nina_enabled();
                if self.page == Page::Nina && !nina_on {
                    self.page = Page::Sequence;
                }
                // op een laag scherm past de lijst niet boven Instellingen en de rode modus:
                // dan schuift alleen de lijst
                let reserve = 2.0 * NAV_H + 48.0;
                egui::ScrollArea::vertical()
                    .id_salt("zijbalk")
                    .max_height((ui.available_height() - reserve).max(120.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let slot = ui.painter().add(egui::Shape::Noop);
                        let (left, top) = (ui.cursor().left(), ui.cursor().top());
                        let mut at: Option<egui::Rect> = None;
                        for (gi, (group, pages)) in GROUPS.iter().enumerate() {
                            if gi > 0 {
                                ui.add_space(10.0);
                            }
                            ui.label(
                                RichText::new(widgets::sentence_case(nachtwacht_i18n::t(group)))
                                    .size(11.5)
                                    .family(theme::medium())
                                    .color(p.faint),
                            );
                            ui.add_space(2.0);
                            for pg in pages.iter() {
                                // zonder NINA-koppeling verdwijnt het NINA-tabblad uit de zijbalk
                                if *pg == Page::Nina && !nina_on {
                                    continue;
                                }
                                let st = page_status(&self.sh, &p, *pg);
                                if self.page == *pg {
                                    at = Some(egui::Rect::from_min_size(
                                        ui.cursor().min,
                                        egui::vec2(ui.available_width(), NAV_H),
                                    ));
                                }
                                if nav_button(ui, &p, *pg, self.page == *pg, st) {
                                    go = Some(*pg);
                                }
                            }
                        }
                        // het vlak met de streep schuift naar het gekozen tabblad
                        if let Some(r) = at {
                            let y = widgets::glide(
                                ui.ctx(),
                                egui::Id::unique("zijbalk-vlak"),
                                r.top() - top,
                            );
                            let r = egui::Rect::from_min_size(egui::pos2(left, top + y), r.size());
                            ui.painter().set(slot, nav_highlight(&p, r));
                        }
                    });
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.label(
                        RichText::new(tr!("Versie {a}", a = nachtwacht_core::VERSION))
                            .size(11.0)
                            .color(p.faint),
                    );
                    ui.add_space(4.0);
                    red_toggle_row(ui, &p, &mut self.red);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    if self.page == Page::Settings {
                        let r = egui::Rect::from_min_size(
                            egui::pos2(ui.cursor().left(), ui.cursor().bottom() - NAV_H),
                            egui::vec2(ui.available_width(), NAV_H),
                        );
                        ui.painter().add(nav_highlight(&p, r));
                    }
                    if nav_button(ui, &p, Page::Settings, self.page == Page::Settings, None) {
                        go = Some(Page::Settings);
                    }
                    let y = ui.cursor().bottom() - 5.0;
                    ui.painter().line_segment(
                        [
                            egui::pos2(ui.cursor().left() + 8.0, y),
                            egui::pos2(ui.cursor().right() - 8.0, y),
                        ],
                        egui::Stroke::new(1.0, p.border),
                    );
                    ui.add_space(10.0);
                    // na "Later" blijft een kleine herinnering in de zijbalk staan
                    let up = &self.sh.update;
                    let reminder = match &up.phase {
                        UpdatePhase::Available(i)
                            if up.dismissed.as_deref() == Some(&i.version) =>
                        {
                            Some(tr!("Update {a} beschikbaar", a = i.version))
                        }
                        UpdatePhase::Installed(v) if !up.restart_after => {
                            Some(tr!("Herstarten voor {a}", a = v))
                        }
                        _ => None,
                    };
                    if let Some(text) = reminder {
                        let t = RichText::new(text).color(p.accent).strong();
                        if ui.add(egui::Button::new(t).fill(p.accent_soft)).clicked() {
                            // melding bovenaan weer tonen
                            self.sh.update.dismissed = None;
                            self.sh.update.restart_after = true;
                        }
                    }
                });
                if let Some(pg) = go.filter(|g| *g != self.page) {
                    self.page = pg;
                    self.sh.settings.section_mut("ui")["page"] = serde_json::json!(pg.key());
                    let _ = self.sh.settings.save();
                }
            });

        if self.welcome {
            self.show_welcome(ctx, &p);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.page)
                    // rechts weinig marge: daar staat de schuifbalk, in zijn eigen strook
                    .inner_margin(egui::Margin {
                        left: 24,
                        right: PAGE_GUTTER_OUTER,
                        top: 18,
                        bottom: 0,
                    }),
            )
            .show(ui, |ui| {
                // korte overgang bij een ander tabblad: alleen invagen, invoer werkt meteen
                let shown = fx::fade_from(ui, self.bar.changed_at, 0.20);
                if update_banner(ui, &p, &mut self.sh) {
                    self.restart_for_update(ui.ctx());
                }
                if alert_banner(ui, &p, &mut self.sh) {
                    self.page = if self.sh.settings.nina_enabled() {
                        Page::Nina
                    } else {
                        Page::Sequence
                    };
                }
                // breedte van het schuifvlak zonder de strook van de schuifbalk (8 px)
                let avail_w = ui.available_width() - 8.0;
                let settled = now - self.bar.changed_at > 0.5;
                let out = egui::ScrollArea::vertical()
                    .id_salt(self.page.key())
                    .auto_shrink([false, false])
                    // altijd een strook voor de schuifbalk, zodat de rechterkant niet
                    // verspringt als een pagina net wel of net niet hoeft te schuiven
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                    .content_margin(egui::Margin {
                        left: 0,
                        right: PAGE_GUTTER_INNER,
                        top: 0,
                        bottom: 18,
                    })
                    .show(ui, |ui| {
                        // de inhoud komt een paar pixels omhoog; dat is alleen tekenen, klikken
                        // werkt vanaf het eerste beeld op de goede plek
                        let lift = egui::emath::TSTransform::from_translation(egui::vec2(
                            0.0,
                            if fx::level() == fx::Level::Full {
                                (10.0 * (1.0 - shown)).round()
                            } else {
                                0.0
                            },
                        ));
                        ui.with_visual_transform(lift, |ui| match self.page {
                            Page::Tonight => tonight::show(ui, &p, &mut self.sh),
                            Page::Targets => targets::show(ui, &p, &mut self.sh),
                            Page::Settings => settings_page::show(ui, &p, &mut self.sh),
                            Page::Devices => devices::show(ui, &p, &mut self.sh),
                            Page::Framing => framing_page::show(ui, &p, &mut self.sh),
                            Page::Sequence => sequence::show(ui, &p, &mut self.sh),
                            Page::Nina => nina_page::show(ui, &p, &mut self.sh),
                            Page::Polar => polar_page::show(ui, &p, &mut self.sh),
                            Page::Checklist => checklist_page::show(ui, &p, &mut self.sh),
                            Page::Pipeline => pipeline_page::show(ui, &p, &mut self.sh),
                            Page::Collimation => collimation_page::show(ui, &p, &mut self.sh),
                            Page::Image => image_page::show(ui, &p, &mut self.sh),
                            Page::Edit => edit::show(ui, &p, &mut self.sh),
                            Page::Stack => stack_page::show(ui, &p, &mut self.sh),
                            Page::Subs => subs_page::show(ui, &p, &mut self.sh),
                            Page::Projects => projects_page::show(ui, &p, &mut self.sh),
                            Page::Mosaic => mosaic_page::show(ui, &p, &mut self.sh),
                            Page::Combine => combine_page::show(ui, &p, &mut self.sh),
                            Page::Practice => practice::page::show(ui, &p, &mut self.sh),
                        })
                    });
                if settled {
                    report_overflow(self.page, out.content_size.x - avail_w);
                }
            });
        if self.page != Page::Practice {
            practice::scope::window(ctx, &p, &mut self.sh);
        }
        sequence::prompt_dialog(ctx, &p, &mut self.sh);
        sequence::close_dialog(ctx, &p, &mut self.sh);
        if let Some(pg) = self.sh.goto.take() {
            self.page = pg;
        }
        resize_edges(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // een nacht die nog loopt (toch afsluiten): nu stoppen en kort op de eindacties wachten
        if let Some(r) = &self.sh.seq.run {
            if !r.engine.is_finished() {
                r.engine.stop_now();
                let _ = r.engine.wait(std::time::Duration::from_secs(20));
            }
        }
        self.sh.devices.shutdown();
        self.sh.devices.shutdown();
        self.sh.devices.shutdown_guiding();
        if self.sh.update.restart_pending {
            if let Err(e) = nachtwacht_update::restart() {
                eprintln!("Herstarten na update mislukt: {e}");
            }
        }
    }
}

impl App {
    /// De update is geïnstalleerd: venster sluiten; bij het afsluiten start de nieuwe versie.
    fn restart_for_update(&mut self, ctx: &egui::Context) {
        self.sh.update.restart_pending = true;
        let _ = self.sh.settings.save();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// Marge rechts van de inhoud: buiten de schuifbalk (`OUTER`, in het paneel) en tussen de
/// schuifbalk en de inhoud (`INNER`, in het schuifvlak). Samen met de eigen strook van de
/// schuifbalk (8 px, zie `theme`) is dat net zoveel als links (24 px).
const PAGE_GUTTER_OUTER: i8 = 6;
const PAGE_GUTTER_INNER: i8 = 10;

/// Een pagina die breder is dan het venster duwt het schuifvlak (en de schuifbalk) rechts
/// buiten beeld: een verticaal schuifvlak groeit mee met te brede inhoud. Meestal komt dat door
/// een vaste breedte die de tussenruimte (`item_spacing`) vergeet. In een debugbouw meldt dit
/// het één keer per pagina op stderr, zodat het snel te vinden is.
fn report_overflow(page: Page, over: f32) {
    if !cfg!(debug_assertions) || over <= 0.5 {
        return;
    }
    use std::sync::Mutex;
    static SEEN: Mutex<Vec<(Page, i32)>> = Mutex::new(Vec::new());
    let px = over.round() as i32;
    if let Ok(mut seen) = SEEN.lock() {
        if !seen.contains(&(page, px)) {
            seen.push((page, px));
            eprintln!("opmaak: pagina {} is {px} px te breed", page.key());
        }
    }
}

/// Meldingen boven het schuifvlak houden dezelfde rechterkant aan als de inhoud.
fn banner_margin() -> egui::Margin {
    egui::Margin {
        right: PAGE_GUTTER_INNER + 8,
        ..Default::default()
    }
}

/// Automatisch naar updates zoeken (instelling aan, niet offline)?
fn auto_update_check(sh: &Shared) -> bool {
    std::env::var_os("NACHTWACHT_OFFLINE").is_none()
        && sh.settings.data["update"]["check_on_start"]
            .as_bool()
            .unwrap_or(true)
}

/// Melding boven elk scherm zodra er een update is, met "Bijwerken en herstarten".
/// Geeft `true` als er nu herstart moet worden.
fn update_banner(ui: &mut egui::Ui, p: &theme::Palette, sh: &mut Shared) -> bool {
    let up = &sh.update;
    let show = match &up.phase {
        UpdatePhase::Available(i) => up.dismissed.as_deref() != Some(i.version.as_str()),
        UpdatePhase::Downloading(_) | UpdatePhase::Installed(_) => up.restart_after,
        UpdatePhase::Message(_) => up.restart_after,
        _ => false,
    };
    if !show {
        return false;
    }
    let busy = sh.busy_work();
    let mut restart = false;
    let mut install: Option<ReleaseInfo> = None;
    let phase = sh.update.phase.clone();
    let failed = matches!(phase, UpdatePhase::Message(_));
    let col = if failed { p.warning } else { p.accent };
    egui::Frame::new()
        .fill(p.accent_soft)
        .stroke(egui::Stroke::new(1.0, col.gamma_multiply(0.7)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .outer_margin(banner_margin())
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::dot(ui, col);
                let (title, sub): (String, Option<String>) = match &phase {
                    UpdatePhase::Available(i) => (
                        tr!("Nightgazer {a} staat klaar", a = i.version),
                        Some(tr!("Je draait nu {a}.", a = nachtwacht_core::VERSION)),
                    ),
                    UpdatePhase::Downloading(f) => (
                        tr!("Update downloaden… {a}%", a = format!("{:.0}", f * 100.0)),
                        Some(tr!("Nightgazer start daarna vanzelf opnieuw.").into()),
                    ),
                    UpdatePhase::Installed(v) => (
                        tr!("Versie {a} is geïnstalleerd", a = v),
                        busy.clone(),
                    ),
                    UpdatePhase::Message(m) => (tr!("Bijwerken lukte niet").into(), Some(m.clone())),
                    _ => (String::new(), None),
                };
                ui.label(RichText::new(title).color(p.ink).strong());
                if let Some(s) = sub {
                    ui.label(RichText::new(s).color(p.muted).size(12.0));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let primary = |text: String| {
                        egui::Button::new(
                            RichText::new(text)
                                .color(egui::Color32::from_rgb(11, 11, 20))
                                .strong(),
                        )
                        .fill(p.accent)
                    };
                    match &phase {
                        UpdatePhase::Available(i) => {
                            if crate::widgets::compact(ui, tr!("Later")).clicked() {
                                sh.update.dismissed = Some(i.version.clone());
                            }
                            let r = ui.add(primary(tr!("Bijwerken en herstarten").into()));
                            let r = match &busy {
                                Some(b) => r.on_hover_text(tr!(
                                    "{a} Nightgazer herstart pas als je daarna op Nu herstarten klikt.",
                                    a = b
                                )),
                                None => r,
                            };
                            if r.clicked() {
                                install = Some(i.clone());
                            }
                        }
                        UpdatePhase::Downloading(f) => {
                            ui.allocate_ui(egui::vec2(160.0, 20.0), |ui| {
                                fx::progress_bar(ui, p, Some(*f), "");
                            });
                        }
                        UpdatePhase::Installed(_) => {
                            if crate::widgets::compact(ui, tr!("Later")).clicked() {
                                sh.update.restart_after = false;
                            }
                            if ui.add(primary(tr!("Nu herstarten").into())).clicked() {
                                restart = true;
                            }
                        }
                        UpdatePhase::Message(_) if crate::widgets::compact(ui, tr!("Sluiten")).clicked() => {
                            sh.update.restart_after = false;
                        }
                        _ => {}
                    }
                });
            });
        });
    ui.add_space(6.0);
    if let Some(info) = install {
        sh.install_update(ui.ctx(), info, true);
    }
    restart
}

/// Het venster heeft geen systeemrand meer: aan de randen zelf het formaat laten wijzigen.
fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon, ResizeDirection as D};
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(m) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let r = ctx.content_rect();
    let e = 5.0;
    let (l, rt, t, b) = (
        m.x - r.left() < e,
        r.right() - m.x < e,
        m.y - r.top() < e,
        r.bottom() - m.y < e,
    );
    let dir = match (l, rt, t, b) {
        (true, _, true, _) => Some((D::NorthWest, CursorIcon::ResizeNorthWest)),
        (_, true, true, _) => Some((D::NorthEast, CursorIcon::ResizeNorthEast)),
        (true, _, _, true) => Some((D::SouthWest, CursorIcon::ResizeSouthWest)),
        (_, true, _, true) => Some((D::SouthEast, CursorIcon::ResizeSouthEast)),
        (true, ..) => Some((D::West, CursorIcon::ResizeWest)),
        (_, true, ..) => Some((D::East, CursorIcon::ResizeEast)),
        (_, _, true, _) => Some((D::North, CursorIcon::ResizeNorth)),
        (.., true) => Some((D::South, CursorIcon::ResizeSouth)),
        _ => None,
    };
    if let Some((d, cur)) = dir {
        ctx.set_cursor_icon(cur);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

/// Meldingen van de nachtbewaking boven elk scherm. Geeft `true` als je op "Bekijken" klikt.
fn alert_banner(ui: &mut egui::Ui, p: &theme::Palette, sh: &mut Shared) -> bool {
    use nachtwacht_core::watch::Level;
    let mut open = false;
    let shown: Vec<_> = sh
        .nina
        .alerts
        .iter()
        .filter(|a| !sh.nina.dismissed.contains(a.key))
        .cloned()
        .collect();
    for a in shown {
        let col = match a.level {
            Level::Critical => p.critical,
            Level::Warning => p.warning,
            Level::Info => p.accent,
        };
        egui::Frame::new()
            .fill(p.surface2)
            .stroke(egui::Stroke::new(1.0, col.gamma_multiply(0.7)))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .outer_margin(banner_margin())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    widgets::dot(ui, col);
                    ui.label(RichText::new(&a.text).color(p.ink));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::widgets::compact(ui, tr!("Negeren")).clicked() {
                            sh.nina.dismissed.insert(a.key);
                        }
                        if crate::widgets::compact(ui, tr!("Bekijken")).clicked() {
                            open = true;
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }
    open
}

/// Snijd volledig doorzichtige randen van een afbeelding weg.
fn crop_transparent(img: image::RgbaImage) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (x, y, px) in img.enumerate_pixels() {
        if px[3] > 8 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    if x1 < x0 || y1 < y0 {
        return img;
    }
    image::imageops::crop_imm(&img, x0, y0, x1 - x0 + 1, y1 - y0 + 1).to_image()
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
        .with_title("Nightgazer")
        .with_inner_size([1320.0, 860.0])
        .with_min_inner_size([1060.0, 640.0])
        // eigen bovenbalk in plaats van de titelbalk van het systeem
        .with_decorations(false);
    if let Some(i) = icon {
        vp = vp.with_icon(i);
    }
    // vensterstand (grootte, plek, gemaximaliseerd) wordt door eframe onthouden
    let opts = eframe::NativeOptions {
        viewport: vp,
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        tr!("Nightgazer"),
        opts,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

#[cfg(test)]
mod update_tests {
    use super::*;

    fn state(phase: UpdatePhase, last: Option<f64>) -> UpdateState {
        UpdateState {
            phase,
            restart_after: false,
            dismissed: None,
            last_check: last,
            restart_pending: false,
        }
    }

    #[test]
    fn periodic_check_waits_six_hours() {
        assert!(state(UpdatePhase::Idle, None).due(0.0));
        assert!(!state(UpdatePhase::UpToDate, Some(0.0)).due(3600.0));
        assert!(state(UpdatePhase::UpToDate, Some(0.0)).due(UPDATE_EVERY_S));
        assert!(state(UpdatePhase::Message("x".into()), Some(10.0)).due(UPDATE_EVERY_S + 10.0));
    }

    #[test]
    fn no_check_while_busy_or_update_waiting() {
        assert!(!state(UpdatePhase::Checking, None).due(1e9));
        assert!(!state(UpdatePhase::Downloading(0.5), None).due(1e9));
        assert!(!state(UpdatePhase::Installed("1.0.0".into()), None).due(1e9));
    }
}
