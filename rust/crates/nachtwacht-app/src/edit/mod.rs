//! Scherm "Bewerken": een beeld stap voor stap bewerken, met per proces een paneel, maskers,
//! previews op volle resolutie, een historie met ongedaan maken, presets en procesiconen,
//! projecten, scripts (werkstromen) en een procesconsole.
//!
//! Alles gebeurt op een verkleind werkbeeld (snel); previews rekenen hun stuk op volle
//! resolutie en "Opslaan op volle resolutie" draait dezelfde stappen (de werkstroom) op het
//! hele beeld. Schaalgevoelige stappen (ruis, verscherpen, lokaal contrast) laten op het
//! verkleinde beeld de fijnste lagen weg, zodat het voorbeeld lijkt op wat het volle beeld
//! krijgt.

pub mod console;
pub mod docs;
pub mod params;
pub mod project;
pub mod scripts;
pub mod tools;
mod view;

pub use view::show;

use crate::{Msg, Shared};
use console::{Command, Console, Level};
use eframe::egui::{self, ColorImage};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::debayer::{self, Bayer};
use nachtwacht_imaging::mask::{Mask, MaskType};
use nachtwacht_imaging::region::{self, Region, Window};
use nachtwacht_imaging::stretch::{auto_stf, linked, StfParams};
use nachtwacht_imaging::workflow::{FlowState, Kind, Step, StepInfo, Task, Workflow};
use nachtwacht_imaging::{display, fits, Image};
use params::Histo;
use project::{Icon, PreviewSpec, Project, ViewSpec};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Langste zijde van het werkbeeld.
/// Standaard langste zijde van het werkbeeld (pixels).
pub const WORK: usize = 1200;

/// Langste zijde van het werkbeeld (instelling Prestaties › Werkbeeld; 0 = standaard).
static WORK_SIZE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Zet de langste zijde van het werkbeeld voor de volgende beelden (0 = standaard).
pub fn set_work_size(px: usize) {
    WORK_SIZE.store(px, Ordering::Relaxed);
}

/// Langste zijde van het werkbeeld.
pub fn work_size() -> usize {
    match WORK_SIZE.load(Ordering::Relaxed) {
        0 => WORK,
        n => n.clamp(400, 4000),
    }
}
/// Wachttijd na de laatste schuifbeweging voordat het voorbeeld rekent.
const DEBOUNCE: Duration = Duration::from_millis(250);

pub struct Source {
    pub path: String,
    pub full: (usize, usize, usize),
    pub bayer: Option<String>,
    pub work: Image,
    /// Volle pixels per werkpixel.
    pub scale: f32,
    /// Beeldmidden (RA, Dec in graden) uit de FITS-header, voor de kleurkalibratie.
    pub center: Option<(f64, f64)>,
    /// Brandpuntsafstand (mm) en pixelgrootte (µm) uit de header.
    pub optics: (Option<f64>, Option<f64>),
    /// Lineair bij het openen (`NGLINEAR` in de header; zonder: ja).
    pub linear: bool,
}

#[derive(Clone)]
pub struct Entry {
    pub task: Task,
    pub img: Image,
    /// Toestand na de stap: lineair, apart gezette sterren.
    pub st: FlowState,
    pub ms: u128,
}

/// Wat het beeld in plaats van het resultaat laat zien.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlay {
    None,
    /// Het achtergrondmodel van "Gradiënt (steunpunten)".
    Model,
    /// De apart gezette sterren.
    Stars,
}

/// Welke weergave actief is: het hoofdbeeld of een preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewSel {
    Main,
    Preview(u32),
}

/// Schermstretch voor lineaire data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stf {
    /// Per kanaal (neutrale achtergrond).
    Auto,
    /// Gekoppeld: hetzelfde voor alle kanalen (kleur blijft zoals in de data).
    Linked,
    /// Uit: de echte, donkere lineaire waarden.
    Off,
}

impl Stf {
    fn key(self) -> &'static str {
        match self {
            Stf::Auto => "auto",
            Stf::Linked => "gekoppeld",
            Stf::Off => "uit",
        }
    }
    fn from_key(k: &str) -> Self {
        match k {
            "gekoppeld" | "linked" => Stf::Linked,
            "uit" | "off" => Stf::Off,
            _ => Stf::Auto,
        }
    }
}

/// Wat het beeld laat zien: voor/na met een scheiding, alleen voor of alleen na.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compare {
    Split,
    Before,
    After,
}

/// Een uitsnede die op volle resolutie wordt doorgerekend.
pub struct Preview {
    pub id: u32,
    pub name: String,
    pub region: Region,
    /// Het venster dat gerekend wordt (regio plus marge voor de stappen); `states` en
    /// `trial` hebben de grootte van `win.outer`, te zien is `win.view`.
    pub win: Window,
    /// Toestand na 0..=hist.len() stappen (voor `version`).
    pub states: Vec<(Image, FlowState)>,
    pub version: u64,
    pub computing: bool,
    pub approx: bool,
    pub error: Option<String>,
    pub trial: Option<(u64, Image, FlowState)>,
}

/// Iets wat je op het beeld kunt slepen.
#[derive(Debug, Clone)]
pub enum DragItem {
    /// Het open proces met zijn instellingen (de "nieuwe instantie").
    Instance(Box<Task>),
    Icon(usize),
}

pub struct EditState {
    pub path: String,
    pub busy: bool,
    pub message: Option<(String, bool)>,
    pub src: Option<Source>,
    /// Volle resolutie (gedebayerd) voor previews; wordt pas geladen als het nodig is.
    pub full: Option<Arc<Image>>,
    pub full_loading: bool,
    pub hist: Vec<Entry>,
    /// Aantal actieve stappen (ongedaan maken schuift deze terug).
    pub cursor: usize,
    /// Telt op bij elke wijziging van de historie (voor previews).
    pub hist_version: u64,
    pub kind: Kind,
    pub draft: Step,
    pub mask: Option<Mask>,
    pub mask_on: bool,
    pub mask_show: bool,
    /// Voorbeeld van `draft` op het huidige beeld: (id, beeld, toestand erna, ms).
    pub trial: Option<(u64, Image, FlowState, u128)>,
    /// Masker van het laatste voorbeeld (om te tonen).
    pub trial_mask: Option<(u64, Vec<f32>, usize, usize)>,
    pub trial_id: u64,
    pub running: Option<u64>,
    pub pending: Option<Instant>,
    pub trial_err: Option<String>,
    /// Plaats van de voor/na-scheiding (0..1).
    pub split: f32,
    pub compare: Compare,
    pub stf: Stf,
    pub zoom: crate::widgets::Zoom,
    pub tex_before: Option<egui::TextureHandle>,
    pub tex_after: Option<egui::TextureHandle>,
    pub tex_mask: Option<egui::TextureHandle>,
    pub dirty: bool,
    pub drawn_key: (bool, Stf, ViewSel, bool, Overlay),
    /// Waarvan `tex_before` gemaakt is (rood, stretch, weergave, cursor, historieversie).
    pub before_key: Option<(bool, Stf, ViewSel, usize, u64)>,
    /// Model of sterrenlaag tonen in plaats van het resultaat.
    pub overlay: Overlay,
    /// Fotometrische kleurkalibratie: invoer en laatste meting.
    pub pcc: tools::PccPanel,
    /// "PSF meten op het hele beeld" loopt.
    pub psf_running: bool,
    pub histo: Option<(u64, usize, Histo)>,
    pub view: ViewSel,
    pub previews: Vec<Preview>,
    pub next_preview: u32,
    /// Tekenmodus voor een nieuwe preview (Alt+N).
    pub drawing: bool,
    /// Breedte op het scherm van het beeldvak bij zoom 1 (voor 1:1).
    pub last_rect_w: Option<f32>,
    pub preset_name: String,
    pub flow_name: String,
    pub icon_name: String,
    pub icons: Vec<Icon>,
    pub explorer_query: String,
    /// Na het laden meteen deze werkstroom toepassen (testhaak NACHTWACHT_EDIT_STEPS).
    pub auto_replay: Option<Workflow>,
    /// Project dat na het laden en doorrekenen nog verder ingesteld moet worden.
    pending_project: Option<Project>,
    /// consoleopdrachten die na het laden draaien (NACHTWACHT_EDIT_CMDS)
    pub pending_cmds: Vec<String>,
    pub project_path: Option<String>,
    pub project_author: String,
    pub project_note: String,
    pub cancel: Arc<AtomicBool>,
    pub console: Console,
    pub scripts: scripts::ScriptsState,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            path: String::new(),
            busy: false,
            message: None,
            src: None,
            full: None,
            full_loading: false,
            hist: vec![],
            cursor: 0,
            hist_version: 0,
            kind: Kind::Achtergrond,
            draft: Kind::Achtergrond.default_step(),
            mask: None,
            mask_on: true,
            mask_show: false,
            trial: None,
            trial_mask: None,
            trial_id: 0,
            running: None,
            pending: None,
            trial_err: None,
            split: 0.5,
            compare: Compare::Split,
            stf: Stf::Auto,
            zoom: crate::widgets::Zoom::default(),
            tex_before: None,
            tex_after: None,
            tex_mask: None,
            dirty: false,
            drawn_key: (false, Stf::Auto, ViewSel::Main, false, Overlay::None),
            before_key: None,
            overlay: Overlay::None,
            pcc: tools::PccPanel::default(),
            psf_running: false,
            histo: None,
            view: ViewSel::Main,
            previews: vec![],
            next_preview: 1,
            drawing: false,
            last_rect_w: None,
            preset_name: String::new(),
            flow_name: String::new(),
            icon_name: String::new(),
            icons: vec![],
            explorer_query: String::new(),
            auto_replay: None,
            pending_project: None,
            pending_cmds: vec![],
            project_path: None,
            project_author: String::new(),
            project_note: String::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            console: Console::default(),
            scripts: scripts::ScriptsState::default(),
        }
    }
}

/// Berichten van werk in de achtergrond.
pub enum EditMsg {
    Loaded(Result<Source, String>),
    Trial(
        u64,
        Result<(Image, FlowState), String>,
        u128,
        Option<Vec<f32>>,
    ),
    PreviewTrial(u64, u32, Result<(Image, FlowState), String>),
    Replayed(Result<Vec<Entry>, String>),
    Progress(String),
    Saved(Result<String, String>),
    Full(Result<Arc<Image>, String>),
    PreviewStates(u32, u64, Result<PreviewRun, String>),
    /// Uitkomst van "Meten" bij de fotometrische kleurkalibratie.
    PccMeasured(Result<tools::PccMeasurement, String>),
    /// FWHM, β en aantal sterren van de PSF op het hele beeld.
    PsfMeasured(Result<(f32, Option<f32>, usize), String>),
    /// Automatisch gekozen steunpunten voor "Gradiënt (steunpunten)".
    Samples(Result<Vec<[f32; 2]>, String>),
    /// Direct toegepaste stap (icoon of instantie op het beeld gesleept).
    Applied(Result<Box<Entry>, String>),
    Log(Level, String),
    Batch(scripts::BatchEvent),
}

impl EditState {
    /// Het huidige beeld en of het nog lineair is.
    pub fn current(&self) -> Option<(&Image, bool)> {
        match self.cursor {
            0 => self.src.as_ref().map(|s| (&s.work, s.linear)),
            n => self.hist.get(n - 1).map(|e| (&e.img, e.st.linear)),
        }
    }

    /// Toestand op de huidige plek in de historie (lineair, apart gezette sterren).
    pub fn current_state(&self) -> FlowState {
        match self.cursor {
            0 => FlowState::new(self.src.as_ref().is_none_or(|s| s.linear)),
            n => self
                .hist
                .get(n - 1)
                .map(|e| e.st.clone())
                .unwrap_or_default(),
        }
    }

    /// Toestand na het voorbeeld van het open proces, in de actieve weergave (hoofdbeeld of
    /// preview), als dat voorbeeld bij de huidige instellingen hoort.
    pub fn trial_state(&self) -> Option<&FlowState> {
        match self.view {
            ViewSel::Main => match &self.trial {
                Some((id, _, st, _)) if *id == self.trial_id => Some(st),
                _ => None,
            },
            ViewSel::Preview(pid) => match self.preview(pid).and_then(|p| p.trial.as_ref()) {
                Some((id, _, st)) if *id == self.trial_id => Some(st),
                _ => None,
            },
        }
    }

    /// Melding van het laatste voorbeeld (PSF, steunpunten, ruis, sterren).
    pub fn trial_info(&self) -> Option<&StepInfo> {
        self.trial_state().and_then(|s| s.info.as_ref())
    }

    /// Werkbeeld na `n` stappen.
    fn state(&self, n: usize) -> Option<&Image> {
        match n {
            0 => self.src.as_ref().map(|s| &s.work),
            n => self.hist.get(n - 1).map(|e| &e.img),
        }
    }

    pub fn is_linear(&self) -> bool {
        self.current().map(|c| c.1).unwrap_or(true)
    }

    /// De stap zoals hij nu zou worden toegepast (met masker als dat aan staat).
    pub fn draft_task(&self) -> Task {
        Task::new(
            self.draft.clone(),
            self.mask.clone().filter(|_| self.mask_on),
        )
    }

    pub fn invalidate(&mut self) {
        self.trial = None;
        self.trial_err = None;
        for pv in &mut self.previews {
            pv.trial = None;
        }
        self.pending = Some(Instant::now() - DEBOUNCE);
        self.dirty = true;
    }

    pub fn touch(&mut self) {
        self.trial_err = None;
        self.pending = Some(Instant::now());
    }

    pub fn select(&mut self, k: Kind) {
        if self.kind != k {
            self.kind = k;
            self.draft = k.default_step();
            self.overlay = Overlay::None;
            self.invalidate();
        }
    }

    /// Laad een stap (met masker) in het procespaneel.
    pub fn load_task(&mut self, t: &Task) {
        self.overlay = Overlay::None;
        self.kind = t.step.kind();
        self.draft = t.step.clone();
        self.mask = t.masker.clone();
        self.mask_on = true;
        self.invalidate();
    }

    pub fn undo(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.console.log(
                Level::Info,
                tr!("Ongedaan: {a}", a = self.hist[self.cursor].task.summary()),
            );
            self.invalidate();
        }
    }

    pub fn redo(&mut self) {
        if self.cursor < self.hist.len() {
            self.cursor += 1;
            self.console.log(
                Level::Info,
                tr!(
                    "Opnieuw: {a}",
                    a = self.hist[self.cursor - 1].task.summary()
                ),
            );
            self.invalidate();
        }
    }

    pub fn workflow(&self) -> Workflow {
        Workflow::new(
            self.hist[..self.cursor]
                .iter()
                .map(|e| e.task.clone())
                .collect(),
        )
    }

    fn preview(&self, id: u32) -> Option<&Preview> {
        self.previews.iter().find(|p| p.id == id)
    }

    fn preview_mut(&mut self, id: u32) -> Option<&mut Preview> {
        self.previews.iter_mut().find(|p| p.id == id)
    }

    pub fn active_preview(&self) -> Option<&Preview> {
        match self.view {
            ViewSel::Preview(id) => self.preview(id),
            ViewSel::Main => None,
        }
    }

    /// Geen werk meer bezig (voor de knop Afbreken en het herstarten na een update).
    pub fn working(&self) -> bool {
        self.busy
            || self.running.is_some()
            || self.full_loading
            || self.previews.iter().any(|p| p.computing)
            || self.scripts.batch_running
            || self.pcc.running
            || self.psf_running
    }

    /// Statistiek van het huidige beeld, opnieuw als de toestand veranderde.
    pub fn histo(&mut self) -> Option<&Histo> {
        let key = (self.hist_version, self.cursor);
        if self.histo.as_ref().map(|h| (h.0, h.1)) != Some(key) {
            let h = self.current().map(|(img, _)| Histo::of(img))?;
            self.histo = Some((key.0, key.1, h));
        }
        self.histo.as_ref().map(|h| &h.2)
    }

    /// Schermstretch-parameters van het huidige beeld (voor "STF overnemen").
    pub fn stf_params(&self) -> Option<Vec<StfParams>> {
        let (img, _) = self.current()?;
        let ps: Vec<_> = (0..img.channels)
            .map(|c| auto_stf(img.plane(c), -2.8, 0.25))
            .collect();
        Some(match self.stf {
            Stf::Linked => vec![linked(&ps); ps.len()],
            _ => ps,
        })
    }
}

fn read_full(path: &str) -> Result<(Image, Option<Bayer>, fits::Header), String> {
    let (img, hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let bayer = (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten();
    Ok((img, bayer, hdr))
}

fn load(path: &str) -> Result<Source, String> {
    let (img, bayer, hdr) = read_full(path)?;
    let center = nachtwacht_imaging::pcc::header_center(&hdr);
    let optics = nachtwacht_imaging::pcc::header_optics(&hdr);
    let linear = nachtwacht_imaging::workflow::header_linear(&hdr);
    let full = (img.width, img.height, img.channels);
    let (img, mut scale) = match bayer {
        Some(b) => (
            debayer::debayer(
                &img.data,
                img.width,
                img.height,
                b,
                debayer::Method::SuperPixel,
            ),
            2.0,
        ),
        None => (img, 1.0),
    };
    let f = img.width.max(img.height).div_ceil(work_size()).max(1);
    let work = crate::image_page::shrink(&img, f);
    scale *= f as f32;
    Ok(Source {
        path: path.to_string(),
        full,
        bayer: bayer.map(|b| b.name()),
        work,
        scale,
        center,
        optics,
        linear,
    })
}

/// Volle resolutie, gedebayerd zoals bij opslaan (MHC).
fn load_full(path: &str) -> Result<Image, String> {
    let (img, bayer, _) = read_full(path)?;
    Ok(match bayer {
        Some(b) => debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc),
        None => img,
    })
}

/// Volle beeld door de werkstroom; FITS, 16-bit PNG en JPG. Zonder `out_dir` naast het
/// origineel, anders in die map.
pub fn save_full(
    path: &str,
    wf: &Workflow,
    out_dir: Option<&std::path::Path>,
    formats: scripts::Formats,
    cancel: Option<&AtomicBool>,
    progress: impl Fn(String),
) -> Result<String, String> {
    let (img, mut hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let img = match (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => {
            debayer::strip_bayer_keys(&mut hdr);
            debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc)
        }
        None => img,
    };
    let start = FlowState::new(nachtwacht_imaging::workflow::header_linear(&hdr));
    let (res, end) = wf.run_with(&img, start, 1.0, cancel, |i, n, s| {
        progress(tr!(
            "Volle resolutie: stap {a} van {n}, {a2}…",
            a = i + 1,
            n = n,
            a2 = s.summary()
        ))
    })?;
    let linear = end.linear;
    let src = std::path::Path::new(path);
    let base = match out_dir {
        Some(d) => d.join(src.file_name().unwrap_or_default()),
        None => src.to_path_buf(),
    };
    let mut written = vec![];
    if formats.fits {
        let fits_out = base.with_extension("bewerkt.fits");
        fits::write(&fits_out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
        written.push(fits_out.display().to_string());
        if let Some(layer) = &end.stars {
            // sterren weggehaald en niet teruggezet: de sterrenlaag apart bewaren
            let stars_out = base.with_extension("sterren.fits");
            fits::write(&stars_out, &layer.image, Some(&hdr)).map_err(|e| e.to_string())?;
            written.push(stars_out.display().to_string());
        }
    }
    if formats.xisf {
        let out = base.with_extension("bewerkt.xisf");
        nachtwacht_imaging::xisf::write(&out, &res, Some(&hdr))?;
        written.push(out.display().to_string());
    }
    std::fs::write(base.with_extension("werkstroom.json"), wf.to_json())
        .map_err(|e| e.to_string())?;
    if formats.png || formats.jpg {
        let mut png = res;
        if linear {
            nachtwacht_imaging::stretch::auto_stretch(&mut png, false, 0.2);
        }
        if formats.png {
            let png_out = base.with_extension("bewerkt.png");
            nachtwacht_imaging::icc::save_png16(&png_out, &png)?;
            written.push(png_out.display().to_string());
        }
        if formats.jpg {
            // JPG om te delen of te mailen (8 bit, kwaliteit 92); beide met het sRGB-profiel
            let jpg_out = base.with_extension("bewerkt.jpg");
            nachtwacht_imaging::icc::save_jpg(&jpg_out, &png, 92)?;
            written.push(jpg_out.display().to_string());
        }
    }
    Ok(written.join(", "))
}

/// Schermbeeld: lineair met de gekozen schermstretch, anders zoals het is.
pub fn render(img: &Image, linear: bool, stf: Stf, red: bool) -> ColorImage {
    render_like(img, img, linear, stf, red)
}

/// Als [`render`], maar met de schermstretch van `like` (voor model en sterrenlaag, zodat ze
/// even helder lijken als het beeld zelf).
pub fn render_like(img: &Image, like: &Image, linear: bool, stf: Stf, red: bool) -> ColorImage {
    // parallel en via een tabel per kanaal; bit voor bit gelijk aan de oude lus
    // (nachtwacht_imaging::display, getest)
    let params = (linear && stf != Stf::Off)
        .then(|| display::screen_params_for(img.channels, like, stf == Stf::Linked));
    let rgba = display::render_rgba(img, params.as_deref(), red);
    ColorImage::from_rgba_unmultiplied([img.width, img.height], &rgba)
}

/// Masker als doorzichtige rode laag (rood = waar de stap werkt).
pub fn render_mask(mask: &[f32], w: usize, h: usize) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([w, h], &display::render_mask_rgba(mask))
}

fn run_tasks(
    start: &Image,
    linear: bool,
    tasks: &[Task],
    scale: f32,
    cancel: &AtomicBool,
) -> Result<Vec<Entry>, String> {
    let mut cur = start.clone();
    let mut st = FlowState::new(linear);
    let mut out = vec![];
    for (i, t) in tasks.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(tr!("Afgebroken").into());
        }
        let t0 = Instant::now();
        cur = t.apply(&cur, &mut st, scale).map_err(|e| {
            tr!(
                "Stap {a} ({a2}): {e}",
                a = i + 1,
                a2 = t.step.kind().label(),
                e = e
            )
        })?;
        out.push(Entry {
            task: t.clone(),
            img: cur.clone(),
            st: st.without_info(),
            ms: t0.elapsed().as_millis(),
        });
    }
    Ok(out)
}

impl Shared {
    fn edit_spawn(&self, ctx: &egui::Context, job: impl FnOnce() -> EditMsg + Send + 'static) {
        self.spawn(ctx, move || Msg::Edit(job()));
    }

    fn edit_log(&mut self, level: Level, text: impl Into<String>) {
        self.edit.console.log(level, text);
    }

    pub fn edit_open(&mut self, ctx: &egui::Context) {
        let path = self.edit.path.trim().to_string();
        if path.is_empty() || self.edit.busy {
            return;
        }
        self.edit.busy = true;
        self.edit.message = Some((tr!("Laden…").into(), false));
        self.edit_log(Level::Info, tr!("Openen: {a}", a = path));
        self.edit_spawn(ctx, move || EditMsg::Loaded(load(&path)));
    }

    /// Verwerk een bericht van een achtergrondtaak.
    pub fn edit_msg(&mut self, ctx: &egui::Context, m: EditMsg) {
        match m {
            EditMsg::Loaded(res) => self.edit_loaded(ctx, res),
            EditMsg::Trial(id, res, ms, mask) => self.edit_trial(id, res, ms, mask),
            EditMsg::PreviewTrial(id, pid, res) => {
                let s = &mut self.edit;
                if id != s.trial_id {
                    return;
                }
                let mut err = None;
                if let Some(pv) = s.preview_mut(pid) {
                    match res {
                        Ok((img, lin)) => pv.trial = Some((id, img, lin)),
                        Err(e) => err = Some(e),
                    }
                }
                if let Some(e) = err {
                    s.trial_err = Some(e);
                }
                s.dirty = true;
            }
            EditMsg::Replayed(res) => self.edit_replayed(ctx, res),
            EditMsg::Progress(m) => self.edit.message = Some((m, false)),
            EditMsg::Saved(res) => {
                self.edit.busy = false;
                match res {
                    Ok(p) => {
                        self.edit_log(Level::Ok, tr!("Opgeslagen: {p}", p = p));
                        self.edit.message = Some((tr!("Opgeslagen: {p}", p = p), false));
                    }
                    Err(e) => {
                        self.edit_log(Level::Error, e.clone());
                        self.edit.message = Some((e, true));
                    }
                }
            }
            EditMsg::Full(res) => {
                self.edit.full_loading = false;
                match res {
                    Ok(img) => {
                        self.edit_log(
                            Level::Ok,
                            tr!(
                                "Volle resolutie geladen voor previews ({w}×{h})",
                                w = img.width,
                                h = img.height
                            ),
                        );
                        self.edit.full = Some(img);
                        self.edit_previews_refresh(ctx);
                    }
                    Err(e) => self.edit_log(Level::Error, e),
                }
            }
            EditMsg::PreviewStates(pid, version, res) => {
                let s = &mut self.edit;
                let cur_version = s.hist_version;
                let mut log = None;
                if let Some(pv) = s.preview_mut(pid) {
                    if version == cur_version {
                        pv.computing = false;
                        match res {
                            Ok((states, approx, win)) => {
                                pv.states = states;
                                pv.win = win;
                                pv.version = version;
                                pv.approx = approx;
                                pv.error = None;
                                log = Some((
                                    Level::Ok,
                                    tr!("{a} bijgewerkt op volle resolutie", a = pv.name),
                                ));
                            }
                            Err(e) => {
                                pv.error = Some(e.clone());
                                log = Some((Level::Error, format!("{}: {e}", pv.name)));
                            }
                        }
                    }
                }
                s.dirty = true;
                s.invalidate();
                if let Some((l, t)) = log {
                    self.edit_log(l, t);
                }
                if self
                    .edit
                    .previews
                    .iter()
                    .any(|p| p.version != self.edit.hist_version && !p.computing)
                {
                    self.edit_previews_refresh(ctx);
                }
            }
            EditMsg::Applied(res) => {
                self.edit.busy = false;
                match res {
                    Ok(e) => {
                        self.edit_log(
                            Level::Ok,
                            tr!("Toegepast: {a} ({ms} ms)", a = e.task.summary(), ms = e.ms),
                        );
                        let s = &mut self.edit;
                        s.hist.truncate(s.cursor);
                        s.hist.push(*e);
                        s.cursor = s.hist.len();
                        s.hist_version += 1;
                        s.invalidate();
                        self.edit_previews_refresh(ctx);
                    }
                    Err(e) => self.edit_log(Level::Error, e),
                }
            }
            EditMsg::Log(l, t) => self.edit_log(l, t),
            EditMsg::Batch(ev) => self.edit_batch_event(ev),
            EditMsg::PccMeasured(res) => self.edit_pcc_measured(res),
            EditMsg::PsfMeasured(res) => self.edit_psf_measured(res),
            EditMsg::Samples(res) => self.edit_samples(res),
        }
    }

    fn edit_loaded(&mut self, ctx: &egui::Context, res: Result<Source, String>) {
        let s = &mut self.edit;
        s.busy = false;
        match res {
            Ok(src) => {
                s.message = None;
                s.pcc = tools::PccPanel::default();
                let (w, h, c) = src.full;
                let info = tr!(
                    "Geladen: {w}×{h}, {a} kanaal/kanalen{a2}; werkbeeld {a3}×{a4}",
                    w = w,
                    h = h,
                    a = c,
                    a2 = src
                        .bayer
                        .as_ref()
                        .map(|b| tr!(", mozaïek {b}", b = b))
                        .unwrap_or_default(),
                    a3 = src.work.width,
                    a4 = src.work.height
                );
                s.src = Some(src);
                s.full = None;
                s.hist.clear();
                s.cursor = 0;
                s.hist_version += 1;
                s.previews.clear();
                s.view = ViewSel::Main;
                s.zoom = crate::widgets::Zoom::default();
                s.invalidate();
                s.console.log(Level::Ok, info);
                s.console.opened_image();
                if let Some(p) = &s.pending_project {
                    let wf = Workflow::new(p.stappen.clone());
                    self.edit_replay(ctx, wf);
                } else if let Some(wf) = s.auto_replay.take() {
                    self.edit_replay(ctx, wf);
                }
                let mut cmds = std::mem::take(&mut self.edit.pending_cmds).into_iter();
                while let Some(c) = cmds.next() {
                    let tabs = self.edit_docs.count();
                    self.edit_command(ctx, &c);
                    if self.edit_docs.count() != tabs {
                        // een nieuw tabje: de rest hoort bij het beeld dat daar nu laadt
                        self.edit.pending_cmds = cmds.collect();
                        break;
                    }
                }
            }
            Err(e) => {
                s.pending_project = None;
                s.console.log(Level::Error, e.clone());
                s.message = Some((e, true));
            }
        }
    }

    fn edit_trial(
        &mut self,
        id: u64,
        res: Result<(Image, FlowState), String>,
        ms: u128,
        mask: Option<Vec<f32>>,
    ) {
        let s = &mut self.edit;
        if s.running == Some(id) {
            s.running = None;
        }
        if id != s.trial_id {
            return; // verouderd
        }
        if let (Some(m), Some((img, _))) = (mask, s.current()) {
            s.trial_mask = Some((id, m, img.width, img.height));
        } else {
            s.trial_mask = None;
        }
        match res {
            Ok((img, st)) => {
                s.trial = Some((id, img, st, ms));
                s.dirty = true;
            }
            Err(e) => s.trial_err = Some(e),
        }
    }

    fn edit_replayed(&mut self, ctx: &egui::Context, res: Result<Vec<Entry>, String>) {
        let s = &mut self.edit;
        s.busy = false;
        match res {
            Ok(v) => {
                let n = v.len();
                s.cursor = v.len();
                s.hist = v;
                s.hist_version += 1;
                if let Some(p) = s.pending_project.take() {
                    s.cursor = p.cursor.min(n);
                    s.icons = p.iconen.clone();
                    s.previews.clear();
                    for spec in &p.previews {
                        let id = s.next_preview;
                        s.next_preview += 1;
                        s.previews
                            .push(new_preview(id, spec.naam.clone(), spec.regio));
                    }
                    if let Some(st) = &p.concept {
                        s.kind = st.kind();
                        s.draft = st.clone();
                    }
                    s.mask = p.masker.clone();
                    s.zoom.level = p.weergave.zoom.max(1.0);
                    s.zoom.center = egui::vec2(p.weergave.midden[0], p.weergave.midden[1]);
                    s.split = p.weergave.scheiding.clamp(0.0, 1.0);
                    s.stf = Stf::from_key(&p.weergave.stf);
                    s.view = match p.weergave.actief {
                        0 => ViewSel::Main,
                        i => s
                            .previews
                            .get(i - 1)
                            .map(|pv| ViewSel::Preview(pv.id))
                            .unwrap_or(ViewSel::Main),
                    };
                    s.project_author = p.auteur.clone();
                    s.project_note = p.beschrijving.clone();
                    s.message = Some((tr!("Project geopend ({a} stappen)", a = n), false));
                    s.console.log(
                        Level::Ok,
                        tr!(
                            "Project geopend: {a} stappen, {a2} previews",
                            a = n,
                            a2 = p.previews.len()
                        ),
                    );
                } else {
                    s.message = Some((tr!("Werkstroom toegepast ({a} stappen)", a = n), false));
                    s.console
                        .log(Level::Ok, tr!("Werkstroom toegepast ({a} stappen)", a = n));
                }
                s.invalidate();
                self.edit_previews_refresh(ctx);
            }
            Err(e) => {
                s.pending_project = None;
                s.console.log(Level::Error, e.clone());
                s.message = Some((e, true));
            }
        }
    }

    /// Start het voorbeeld als de schuifjes even stil staan en er niets loopt.
    pub fn edit_tick(&mut self, ctx: &egui::Context) {
        let s = &mut self.edit;
        let Some(t) = s.pending else { return };
        if s.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        let wait = DEBOUNCE.saturating_sub(t.elapsed());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        let (Some((cur, linear)), Some(src)) = (s.current(), s.src.as_ref()) else {
            return;
        };
        let (img, scale, task) = (cur.clone(), src.scale, s.draft_task());
        let mut st = s.current_state();
        let want_mask = s.mask.is_some() && (s.mask_show || s.mask_on);
        let mask_spec = s.mask.clone();
        // de actieve preview rekent mee op volle resolutie
        let pv_job = s.active_preview().and_then(|pv| {
            (pv.version == s.hist_version)
                .then(|| pv.states.get(s.cursor).cloned())
                .flatten()
                .map(|st| (pv.id, pv.win.outer, st))
        });
        s.pending = None;
        s.trial_id += 1;
        let id = s.trial_id;
        s.running = Some(id);
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        self.edit_spawn(ctx, move || {
            if let Some((pid, region, (crop, mut pst))) = pv_job {
                let r = region::apply_in_region(&task, &crop, &mut pst, region, &img, None)
                    .map(|r| (r.image, pst));
                let _ = tx.send(Msg::Edit(EditMsg::PreviewTrial(id, pid, r)));
                c2.request_repaint();
            }
            let t0 = Instant::now();
            let r = task.apply(&img, &mut st, scale).map(|out| (out, st));
            let mask = mask_spec
                .filter(|_| want_mask)
                .map(|m| m.build(&img, linear, scale));
            EditMsg::Trial(id, r, t0.elapsed().as_millis(), mask)
        });
    }

    pub fn edit_apply(&mut self, ctx: &egui::Context) {
        let s = &mut self.edit;
        let ready = matches!(&s.trial, Some((id, ..)) if *id == s.trial_id) && s.pending.is_none();
        if !ready {
            // voorbeeld nog niet klaar: de stap gewoon rekenen en dan toevoegen
            let task = s.draft_task();
            self.edit_apply_task(ctx, task);
            return;
        }
        let Some((_, img, st, ms)) = s.trial.take() else {
            return;
        };
        let task = s.draft_task();
        s.console.log(
            Level::Ok,
            tr!("Toegepast: {a} ({ms} ms)", a = task.summary(), ms = ms),
        );
        s.hist.truncate(s.cursor);
        s.hist.push(Entry {
            task,
            img,
            st: st.without_info(),
            ms,
        });
        s.cursor = s.hist.len();
        s.hist_version += 1;
        s.dirty = true;
        s.invalidate();
        self.edit_previews_refresh(ctx);
    }

    /// Een stap meteen toepassen (icoon of instantie op het beeld gesleept).
    pub fn edit_apply_task(&mut self, ctx: &egui::Context, task: Task) {
        let s = &mut self.edit;
        let (Some((cur, _)), Some(src)) = (s.current(), s.src.as_ref()) else {
            return;
        };
        let mut st = s.current_state();
        if s.busy {
            s.console
                .log(Level::Warn, tr!("Even wachten: er loopt nog iets"));
            return;
        }
        let (img, scale) = (cur.clone(), src.scale);
        s.busy = true;
        s.console
            .log(Level::Info, tr!("Toepassen: {a}…", a = task.summary()));
        self.edit_spawn(ctx, move || {
            let t0 = Instant::now();
            EditMsg::Applied(task.apply(&img, &mut st, scale).map(|out| {
                Box::new(Entry {
                    st: st.without_info(),
                    task,
                    img: out,
                    ms: t0.elapsed().as_millis(),
                })
            }))
        });
    }

    pub fn edit_save_full(&mut self, ctx: &egui::Context) {
        let Some(src) = &self.edit.src else { return };
        let path = src.path.clone();
        let wf = self.edit.workflow();
        self.edit.busy = true;
        self.edit.cancel.store(false, Ordering::Relaxed);
        self.edit.message = Some((tr!("Volle resolutie: bezig…").into(), false));
        self.edit_log(
            Level::Info,
            tr!(
                "Opslaan op volle resolutie ({a} stappen)…",
                a = wf.stappen.len()
            ),
        );
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        let cancel = self.edit.cancel.clone();
        self.edit_spawn(ctx, move || {
            EditMsg::Saved(save_full(
                &path,
                &wf,
                None,
                scripts::Formats::default(),
                Some(&cancel),
                |m| {
                    let _ = tx.send(Msg::Edit(EditMsg::Progress(m.clone())));
                    let _ = tx.send(Msg::Edit(EditMsg::Log(Level::Info, m)));
                    c2.request_repaint();
                },
            ))
        });
    }

    pub fn edit_replay(&mut self, ctx: &egui::Context, wf: Workflow) {
        let Some(src) = &self.edit.src else { return };
        let (img, scale, linear) = (src.work.clone(), src.scale, src.linear);
        self.edit.busy = true;
        self.edit.cancel.store(false, Ordering::Relaxed);
        self.edit.message = Some((tr!("Werkstroom toepassen…").into(), false));
        self.edit_log(
            Level::Info,
            tr!("Werkstroom toepassen ({a} stappen)…", a = wf.stappen.len()),
        );
        let cancel = self.edit.cancel.clone();
        self.edit_spawn(ctx, move || {
            EditMsg::Replayed(run_tasks(&img, linear, &wf.stappen, scale, &cancel))
        });
    }

    /// Lopend werk stoppen (na de huidige stap).
    pub fn edit_abort(&mut self) {
        self.edit.cancel.store(true, Ordering::Relaxed);
        nachtwacht_imaging::onnx::request_abort();
        // een lopend voorbeeld negeren we gewoon
        self.edit.trial_id += 1;
        self.edit.running = None;
        self.edit_log(Level::Warn, tr!("Afbreken gevraagd"));
    }

    // --- previews -------------------------------------------------------------------------

    /// Nieuwe preview voor `region` (genormaliseerd); wordt meteen de actieve weergave.
    pub fn edit_add_preview(&mut self, ctx: &egui::Context, region: Region) {
        let s = &mut self.edit;
        let id = s.next_preview;
        s.next_preview += 1;
        let name = tr!("Preview {a}", a = id);
        s.console.log(
            Level::Info,
            tr!(
                "{a} gemaakt: {a2}",
                a = name,
                a2 = format!(
                    "{:.2} {:.2} {:.2} {:.2}",
                    region[0], region[1], region[2], region[3]
                )
            ),
        );
        s.previews.push(new_preview(id, name, region));
        s.view = ViewSel::Preview(id);
        s.zoom = crate::widgets::Zoom::default();
        s.invalidate();
        self.edit_previews_refresh(ctx);
    }

    pub fn edit_remove_preview(&mut self, id: u32) {
        let s = &mut self.edit;
        s.previews.retain(|p| p.id != id);
        if s.view == ViewSel::Preview(id) {
            s.view = ViewSel::Main;
            s.zoom = crate::widgets::Zoom::default();
        }
        s.invalidate();
    }

    /// Reken verouderde previews opnieuw door (laadt eerst de volle resolutie).
    pub fn edit_previews_refresh(&mut self, ctx: &egui::Context) {
        if self.edit.previews.is_empty() {
            return;
        }
        let Some(src) = &self.edit.src else { return };
        let Some(full) = self.edit.full.clone() else {
            if !self.edit.full_loading {
                self.edit.full_loading = true;
                let path = src.path.clone();
                self.edit_log(Level::Info, tr!("Volle resolutie laden voor previews…"));
                self.edit_spawn(ctx, move || EditMsg::Full(load_full(&path).map(Arc::new)));
            }
            return;
        };
        let version = self.edit.hist_version;
        let linear = src.linear;
        let work: Vec<Image> = (0..=self.edit.hist.len())
            .filter_map(|i| self.edit.state(i).cloned())
            .collect();
        let tasks: Vec<Task> = self.edit.hist.iter().map(|e| e.task.clone()).collect();
        let jobs: Vec<(u32, Region)> = self
            .edit
            .previews
            .iter_mut()
            .filter(|p| p.version != version && !p.computing)
            .map(|p| {
                p.computing = true;
                (p.id, p.region)
            })
            .collect();
        for (pid, region) in jobs {
            let (full, work, tasks) = (full.clone(), work.clone(), tasks.clone());
            self.edit_spawn(ctx, move || {
                EditMsg::PreviewStates(
                    pid,
                    version,
                    preview_states(&full, linear, region, &work, &tasks),
                )
            });
        }
    }

    // --- iconen en favorieten -------------------------------------------------------------

    pub fn edit_icons_save(&mut self) {
        let v = serde_json::to_value(&self.edit.icons).unwrap_or(Value::Null);
        self.edit_settings_mut()["iconen"] = v;
        let _ = self.settings.save();
    }

    pub fn edit_favourites(&self) -> Vec<String> {
        self.settings.data["bewerken"]["favorieten"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn edit_toggle_favourite(&mut self, k: Kind) {
        let mut f = self.edit_favourites();
        if let Some(i) = f.iter().position(|x| x == k.key()) {
            f.remove(i);
        } else {
            f.push(k.key().to_string());
        }
        self.edit_settings_mut()["favorieten"] = json!(f);
        let _ = self.settings.save();
    }

    pub fn edit_settings_mut(&mut self) -> &mut Value {
        let root = &mut self.settings.data;
        if !root["bewerken"].is_object() {
            root["bewerken"] = json!({});
        }
        &mut root["bewerken"]
    }

    pub fn presets_value(&self) -> &Value {
        &self.settings.data["bewerken"]
    }

    /// Bewaar een benoemde waarde in een groep van de instellingen van *Bewerken*.
    pub fn save_user(&mut self, group: &str, name: &str, v: Value) {
        let b = self.edit_settings_mut();
        if !b[group].is_object() {
            b[group] = json!({});
        }
        if !name.is_empty() {
            b[group][name] = v;
            let _ = self.settings.save();
        }
    }

    // --- projecten ------------------------------------------------------------------------

    pub fn edit_project(&self) -> Option<Project> {
        let s = &self.edit;
        let src = s.src.as_ref()?;
        Some(Project {
            versie: 1,
            bron: src.path.clone(),
            bron_relatief: None,
            auteur: s.project_author.clone(),
            beschrijving: s.project_note.clone(),
            opgeslagen: String::new(),
            stappen: s.hist.iter().map(|e| e.task.clone()).collect(),
            cursor: s.cursor,
            previews: s
                .previews
                .iter()
                .map(|p| PreviewSpec {
                    naam: p.name.clone(),
                    regio: p.region,
                })
                .collect(),
            iconen: s.icons.clone(),
            concept: Some(s.draft.clone()),
            masker: s.mask.clone(),
            weergave: ViewSpec {
                zoom: s.zoom.level,
                midden: [s.zoom.center.x, s.zoom.center.y],
                scheiding: s.split,
                stf: s.stf.key().into(),
                actief: match s.view {
                    ViewSel::Main => 0,
                    ViewSel::Preview(id) => s
                        .previews
                        .iter()
                        .position(|p| p.id == id)
                        .map(|i| i + 1)
                        .unwrap_or(0),
                },
            },
        })
    }

    /// Project opslaan; zonder pad op de vorige plek of via een venster.
    pub fn edit_project_save(&mut self, path: Option<String>) {
        let Some(mut proj) = self.edit_project() else {
            self.edit_log(Level::Warn, tr!("Open eerst een beeld"));
            return;
        };
        let path = path.or_else(|| self.edit.project_path.clone()).or_else(|| {
            let start = self
                .edit
                .src
                .as_ref()
                .map(|s| s.path.clone())
                .unwrap_or_default();
            let mut d = rfd::FileDialog::new()
                .add_filter(tr!("Nightgazer-project"), &[project::EXT])
                .set_file_name(
                    std::path::Path::new(&start)
                        .with_extension(project::EXT)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "project.ngproj".into()),
                );
            if let Some(dir) = std::path::Path::new(&start).parent() {
                d = d.set_directory(dir);
            }
            d.save_file().map(|p| p.display().to_string())
        });
        let Some(path) = path else { return };
        match proj.save(&path) {
            Ok(p) => {
                crate::files::remember(&mut self.settings, "projecten", &p);
                self.edit.project_path = Some(p.clone());
                self.edit.message = Some((tr!("Project bewaard: {a}", a = p), false));
                self.edit_log(Level::Ok, tr!("Project bewaard: {a}", a = p));
            }
            Err(e) => {
                self.edit.message = Some((e.clone(), true));
                self.edit_log(Level::Error, e);
            }
        }
    }

    /// Project openen; zonder pad via een venster.
    pub fn edit_project_open(&mut self, ctx: &egui::Context, path: Option<String>) {
        let path = path.or_else(|| {
            crate::files::pick_file(
                self.edit.project_path.as_deref().unwrap_or(""),
                tr!("Nightgazer-project"),
                &[project::EXT],
            )
        });
        let Some(path) = path else { return };
        match Project::load(&path) {
            Ok(p) => {
                crate::files::remember(&mut self.settings, "projecten", &path);
                self.edit_log(
                    Level::Info,
                    tr!(
                        "Project openen: {a} ({a2} stappen)",
                        a = path,
                        a2 = p.stappen.len()
                    ),
                );
                self.edit.project_path = Some(path);
                self.edit.path = p.bron.clone();
                self.edit.pending_project = Some(p);
                self.edit_open(ctx);
            }
            Err(e) => {
                self.edit.message = Some((e.clone(), true));
                self.edit_log(Level::Error, e);
            }
        }
    }

    // --- console --------------------------------------------------------------------------

    pub fn edit_command(&mut self, ctx: &egui::Context, line: &str) {
        self.edit_log(Level::Input, line.to_string());
        let cmd = match console::parse(line) {
            Ok(c) => c,
            Err(e) => {
                self.edit_log(Level::Error, e);
                return;
            }
        };
        let need_image = !matches!(
            cmd,
            Command::Help
                | Command::Clear
                | Command::Open(_)
                | Command::OpenTab(_)
                | Command::ProjectOpen(_)
                | Command::Abort
                | Command::Status
                | Command::Batch(..)
                | Command::Process(_)
                | Command::Set(..)
                | Command::Preset(_)
                | Command::Mask(_)
        );
        if need_image && self.edit.src.is_none() {
            self.edit_log(Level::Warn, tr!("Open eerst een beeld"));
            return;
        }
        match cmd {
            Command::Help => {
                let lines: Vec<String> = console::help()
                    .into_iter()
                    .map(|(c, h)| format!("{c:<44} {h}"))
                    .collect();
                self.edit_log(Level::Info, lines.join("\n"));
            }
            Command::Clear => self.edit.console.lines.clear(),
            Command::Open(p) => {
                self.edit.path = crate::files::clean(&p);
                self.edit_open(ctx);
            }
            Command::OpenTab(p) => {
                if self.edit_doc_new() {
                    self.edit.path = crate::files::clean(&p);
                    self.edit_open(ctx);
                } else {
                    self.edit_log(Level::Warn, tr!("Wacht tot het rekenen klaar is"));
                }
            }
            Command::Apply => self.edit_apply(ctx),
            Command::Undo => self.edit.undo(),
            Command::Redo => self.edit.redo(),
            Command::Process(name) => match find_kind(&name) {
                Some(k) => {
                    self.edit.select(k);
                    self.edit_log(Level::Ok, tr!("Proces: {a}", a = k.label()));
                    let keys = serde_json::to_value(&self.edit.draft)
                        .ok()
                        .and_then(|v| {
                            v.as_object().map(|o| {
                                o.iter()
                                    .filter(|(k, _)| *k != "stap" && *k != "soort")
                                    .map(|(k, v)| format!("{k}={}", tidy_json(v)))
                                    .collect::<Vec<_>>()
                                    .join("  ")
                            })
                        })
                        .unwrap_or_default();
                    if !keys.is_empty() {
                        self.edit_log(Level::Info, keys);
                    }
                }
                None => self.edit_log(Level::Error, tr!("Onbekend proces: {a}", a = name)),
            },
            Command::Set(key, val) => match console::set_param(&self.edit.draft, &key, &val) {
                Ok(st) => {
                    self.edit.draft = st;
                    self.edit.touch();
                    self.edit_log(Level::Ok, self.edit.draft.summary());
                }
                Err(e) => self.edit_log(Level::Error, e),
            },
            Command::Preset(name) => {
                let k = self.edit.kind;
                let lname = name.to_lowercase();
                let builtin = k
                    .presets()
                    .into_iter()
                    .find(|(n, _)| n.to_lowercase() == lname)
                    .map(|x| x.1);
                let user = self.presets_value()["presets"][k.key()]
                    .as_object()
                    .and_then(|m| {
                        m.iter()
                            .find(|(n, _)| n.to_lowercase() == lname)
                            .and_then(|(_, v)| serde_json::from_value::<Step>(v.clone()).ok())
                    });
                match builtin.or(user) {
                    Some(st) => {
                        self.edit.draft = st;
                        self.edit.touch();
                        self.edit_log(Level::Ok, tr!("Preset geladen: {a}", a = name));
                    }
                    None => self.edit_log(
                        Level::Error,
                        tr!("Geen preset {a} bij {a2}", a = name, a2 = k.label()),
                    ),
                }
            }
            Command::Mask(what) => {
                let s = &mut self.edit;
                match what.as_str() {
                    "uit" | "geen" | "off" | "none" => s.mask = None,
                    "omkeren" | "invert" => {
                        if let Some(m) = &mut s.mask {
                            m.omkeren = !m.omkeren;
                        }
                    }
                    "tonen" | "show" => s.mask_show = !s.mask_show,
                    "aan" | "on" | "schakel" => s.mask_on = !s.mask_on,
                    other => match MaskType::from_key(other) {
                        Some(t) => s.mask = Some(t.default_mask()),
                        None => {
                            s.console
                                .log(Level::Error, tr!("Onbekend masker: {a}", a = other));
                            return;
                        }
                    },
                }
                s.invalidate();
                let txt = s
                    .mask
                    .as_ref()
                    .map(|m| m.summary())
                    .unwrap_or_else(|| tr!("geen").into());
                s.console.log(Level::Ok, tr!("Masker: {a}", a = txt));
            }
            Command::Workflow(name) => match self.edit_find_workflow(&name) {
                Some(wf) => self.edit_replay(ctx, wf),
                None => self.edit_log(Level::Error, tr!("Geen werkstroom {a}", a = name)),
            },
            Command::SaveFull => self.edit_save_full(ctx),
            Command::ProjectSave(p) => self.edit_project_save(p),
            Command::ProjectOpen(p) => self.edit_project_open(ctx, Some(crate::files::clean(&p))),
            Command::Zoom(z) => {
                let s = &mut self.edit;
                match z.as_str() {
                    "passend" | "fit" | "0" => s.zoom = crate::widgets::Zoom::default(),
                    "1:1" | "1" | "100" => s.zoom.level = s.one_to_one().unwrap_or(1.0),
                    other => match other
                        .trim_end_matches(['x', '×'])
                        .replace(',', ".")
                        .parse::<f32>()
                    {
                        Ok(v) => s.zoom.level = v.clamp(1.0, crate::widgets::Zoom::MAX),
                        Err(_) => {
                            s.console
                                .log(Level::Error, tr!("Zoom: passend, 1:1 of een getal"));
                            return;
                        }
                    },
                }
                s.console.log(
                    Level::Ok,
                    tr!("Zoom {a}×", a = format!("{:.1}", s.zoom.level)),
                );
            }
            Command::Stf(m) => {
                let s = &mut self.edit;
                s.stf = match m.as_str() {
                    "auto" | "aan" | "on" => Stf::Auto,
                    "gekoppeld" | "linked" => Stf::Linked,
                    "uit" | "off" => Stf::Off,
                    _ => {
                        s.console
                            .log(Level::Error, tr!("stf: auto, gekoppeld of uit"));
                        return;
                    }
                };
                s.dirty = true;
                s.console
                    .log(Level::Ok, tr!("Schermstretch: {a}", a = s.stf.key()));
            }
            Command::Preview(Some(r)) => self.edit_add_preview(ctx, r),
            Command::Preview(None) => {
                self.edit.drawing = true;
                self.edit.view = ViewSel::Main;
                self.edit_log(Level::Info, tr!("Sleep een rechthoek op het beeld"));
            }
            Command::Batch(dir, name) => match self.edit_find_workflow(&name) {
                Some(wf) => {
                    self.edit.scripts.batch_dir = dir;
                    self.edit_batch_start(ctx, wf);
                }
                None => self.edit_log(Level::Error, tr!("Geen werkstroom {a}", a = name)),
            },
            Command::Abort => self.edit_abort(),
            Command::Measure if self.edit.draft.kind() == Kind::Deconvolutie => {
                self.edit_psf_measure(ctx)
            }
            Command::Measure => {
                if self.edit.draft.kind() != Kind::Kleurkalibratie {
                    self.edit.kind = Kind::Kleurkalibratie;
                    self.edit.draft = Kind::Kleurkalibratie.default_step();
                }
                self.edit_pcc_measure(ctx);
            }
            Command::Show(what) => {
                let s = &mut self.edit;
                s.overlay = match what.as_str() {
                    "model" | "achtergrond" => Overlay::Model,
                    "sterren" | "stars" => Overlay::Stars,
                    "uit" | "off" | "beeld" => Overlay::None,
                    _ => {
                        s.console
                            .log(Level::Error, tr!("toon: model, sterren of uit"));
                        return;
                    }
                };
                s.dirty = true;
            }
            Command::Status => {
                let s = &self.edit;
                let mut out = vec![];
                match &s.src {
                    Some(src) => out.push(tr!("Beeld: {a}", a = src.path)),
                    None => out.push(tr!("Geen beeld open").into()),
                }
                out.push(tr!(
                    "Historie: {a} van {a2} stappen actief",
                    a = s.cursor,
                    a2 = s.hist.len()
                ));
                out.push(tr!("Proces: {a}", a = s.draft.summary()));
                out.push(tr!(
                    "Masker: {a}",
                    a = s
                        .mask
                        .as_ref()
                        .map(|m| m.summary())
                        .unwrap_or_else(|| tr!("geen").into())
                ));
                out.push(tr!("Previews: {a}", a = s.previews.len()));
                if let Some(p) = &s.project_path {
                    out.push(tr!("Project: {a}", a = p));
                }
                self.edit_log(Level::Info, out.join("\n"));
            }
        }
    }

    /// Ingebouwde voorbeeldwerkstromen (naam in de gekozen taal).
    pub fn edit_examples(&self) -> Vec<(String, Workflow)> {
        Workflow::examples()
            .into_iter()
            .map(|(n, w)| (n.to_string(), w))
            .collect()
    }

    pub fn edit_workflows(&self) -> Vec<(String, Workflow)> {
        self.presets_value()["werkstromen"]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter_map(|(n, v)| {
                        serde_json::from_value::<Workflow>(v.clone())
                            .ok()
                            .map(|w| (n.clone(), w))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn edit_find_workflow(&self, name: &str) -> Option<Workflow> {
        let l = name.to_lowercase();
        self.edit_workflows()
            .into_iter()
            .find(|(n, _)| n.to_lowercase() == l)
            .map(|x| x.1)
            .or_else(|| {
                // voorbeelden, ook zonder het woord "Voorbeeld:" ervoor
                self.edit_examples()
                    .into_iter()
                    .find(|(n, _)| {
                        let n = n.to_lowercase();
                        n == l || n.split_once(": ").is_some_and(|(_, rest)| rest == l)
                    })
                    .map(|x| x.1)
            })
            .or_else(|| {
                std::fs::read_to_string(name)
                    .ok()
                    .and_then(|t| Workflow::from_json(&t).ok())
            })
    }
}

impl EditState {
    /// Zoomniveau waarbij één beeldpixel één schermpixel is (in het laatst getekende vak).
    pub fn one_to_one(&self) -> Option<f32> {
        let tex = self.tex_after.as_ref()?;
        let shown = self.last_rect_w?;
        Some((tex.resolution()[0] as f32 / shown).clamp(1.0, crate::widgets::Zoom::MAX))
    }
}

fn new_preview(id: u32, name: String, region: Region) -> Preview {
    Preview {
        id,
        name,
        region,
        states: vec![],
        version: u64::MAX,
        computing: false,
        approx: false,
        error: None,
        trial: None,
        win: Window::plain(1, 1, region),
    }
}

/// Toestanden van een preview (ter grootte van het venster), of er een stap bij zat die
/// kan afwijken, en het venster zelf.
pub type PreviewRun = (Vec<(Image, FlowState)>, bool, Window);

/// Ruimte (pixels op volle resolutie) rond het venster voor de stap die je nog instelt.
const PREVIEW_EXTRA: usize = 64;

/// Alle toestanden van een preview: het venster van het volle beeld (de regio plus de marge
/// die de stappen nodig hebben) door elke stap.
fn preview_states(
    full: &Image,
    linear: bool,
    r: Region,
    work: &[Image],
    tasks: &[Task],
) -> Result<PreviewRun, String> {
    let win = region::window(full.width, full.height, r, tasks, PREVIEW_EXTRA);
    let (states, approx) = region::run(full, linear, &win, work, tasks).map_err(|(i, e)| {
        tr!(
            "Stap {a} ({a2}): {e}",
            a = i + 1,
            a2 = tasks[i].step.kind().label(),
            e = e
        )
    })?;
    Ok((states, approx, win))
}

/// Proces bij een naam of sleutel (ook Engelse namen).
pub fn find_kind(name: &str) -> Option<Kind> {
    let l = name.trim().to_lowercase().replace(' ', "-");
    Kind::ALL.into_iter().find(|k| {
        k.key() == l
            || k.label().to_lowercase().replace(' ', "-") == l
            || nachtwacht_i18n::t(k.label())
                .to_lowercase()
                .replace(' ', "-")
                == l
    })
}

/// JSON-waarde kort tonen: f32-ruis als 0.949999988 wordt 0.95.
fn tidy_json(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => {
                let t = format!("{f:.4}");
                t.trim_end_matches('0').trim_end_matches('.').to_string()
            }
            _ => n.to_string(),
        },
        serde_json::Value::Array(a) => {
            format!(
                "[{}]",
                a.iter().map(tidy_json).collect::<Vec<_>>().join(",")
            )
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_kind_by_key_and_label() {
        assert_eq!(find_kind("ruis"), Some(Kind::Ruis));
        assert_eq!(find_kind("Lokaal contrast"), Some(Kind::LokaalContrast));
        assert_eq!(find_kind("sterren-kleiner"), Some(Kind::SterrenKleiner));
        assert_eq!(find_kind("vliegtuig"), None);
    }

    #[test]
    fn preview_states_follow_history() {
        let mut full = Image::new(64, 64, 3);
        for (i, v) in full.data.iter_mut().enumerate() {
            *v = 0.05 + 0.001 * (i % 17) as f32;
        }
        let work = crate::image_page::shrink(&full, 2);
        let tasks: Vec<Task> = vec![Kind::Stretch.default_step().into()];
        let after = tasks[0]
            .apply(&work, &mut FlowState::new(true), 2.0)
            .unwrap();
        let (states, _, win) = preview_states(
            &full,
            true,
            [0.25, 0.25, 0.75, 0.75],
            &[work, after],
            &tasks,
        )
        .unwrap();
        assert_eq!(states.len(), 2);
        assert!(states[0].1.linear && !states[1].1.linear);
        let shown = win.view(&states[1].0);
        assert_eq!((shown.width, shown.height), (32, 32));
    }
}
