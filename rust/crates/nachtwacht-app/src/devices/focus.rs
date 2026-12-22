//! Scherpstellen: de kaart "Scherpstellen" bij de camera (hulp bij handmatig scherpstellen,
//! met HFR, trend, sterprofiel en het Bahtinov-masker) en de autofocus voor een motorfocuser
//! (knop in de focuserkaart, V-curve, logboek, resultaat, geschiedenis en instellingen in de
//! kaart "Autofocus").
//!
//! Meten gebeurt altijd in een werkthread (`nachtwacht_devices::focus`); het scherm krijgt
//! [`FocusMsg`]-berichten. De hulp neemt korte opnames (een uitsnede rond de ster als de camera
//! dat kan) of gebruikt het live-viewbeeld van een Canon. Afbreken kan altijd: de hulp stopt na
//! de lopende opname (die wordt afgebroken), de autofocus zet de focuser terug op de beginstand.

use std::sync::Mutex;

use eframe::egui::{
    pos2, vec2, Align2, ColorImage, FontId, Rect, Sense, Shape, Stroke, TextureHandle,
};
use nachtwacht_devices::focus::bahtinov::{self, BahtinovOptions, Turn};
use nachtwacht_devices::focus::metrics::{self, BayerMode, StarMeasure};
use nachtwacht_devices::focus::{
    AfEvent, AfOutcome, AfPhase, AfPoint, Approach, AutofocusReport, AutofocusRequest,
    BacklashMethod, BahtinovQuality, FitMethod, FocusHistory, FocusSettings, HistoryEntry,
    MetricOptions, Plane, Region, TempSlope, VCurve,
};
use nachtwacht_devices::manager::CancelToken;
use nachtwacht_devices::{Exposure, GainMode};

use super::*;
use crate::theme::is_red;

/// Zoveel Bahtinov-metingen gaan in het gemiddelde voor de ijking.
const CALIB_N: usize = 3;
/// Onder deze fout (pixels) is de ster scherp genoeg volgens het masker.
const BAHTINOV_TOL_PX: f64 = 0.15;

// ───────────────────────────── toestand ─────────────────────────────

/// Bericht van een werkthread van het scherpstellen.
pub enum FocusMsg {
    /// Een meting van de hulp.
    Measure(Box<Measure>),
    /// Een overzichtsbeeld (heel beeld, om een ster te kiezen).
    Overview(Box<Overview>, Option<(f64, f64)>),
    /// De hulp is gestopt (met een fout, of `None` als er om gevraagd werd).
    AidStopped(Option<String>),
    /// Voortgang van de autofocus.
    Af(AfEvent),
    /// De autofocus is klaar (met de bijgewerkte geschiedenis als die bewaard is).
    AfDone(Box<AutofocusReport>, Option<FocusHistory>),
    /// Demo: de opstelling is klaar, begin.
    DemoGo,
}

/// Wat de werkthread van de hulp leest; de knoppen veranderen het tussendoor.
#[derive(Debug, Clone)]
struct AidCfg {
    /// De ster, in pixels van de bron (camera of zoekerbeeld).
    star: Option<(f64, f64)>,
    /// Eerst (weer) een heel beeld om een ster te kiezen.
    overview: bool,
    bahtinov: bool,
    exposure_s: f64,
    crop: u32,
    angle_deg: f64,
    prev_normal: Option<(f64, f64)>,
    gain: Option<i32>,
}

/// Een grijs beeldje (8 bit) met de plek in het meetvlak.
#[derive(Debug, Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
    /// Vlakcoördinaat van pixel (0, 0).
    pub origin: (f64, f64),
}

/// Het hele beeld, verkleind, om een ster aan te klikken.
#[derive(Debug, Clone)]
pub struct Overview {
    pub img: Gray,
    /// Grootte van de bron (camera- of zoekerbeeldpixels).
    pub src: (f64, f64),
}

/// Wat het masker zegt, klaar om te tekenen.
#[derive(Debug, Clone)]
pub struct BahtView {
    pub quality: BahtinovQuality,
    /// Fout in bronpixels.
    pub error_px: Option<f64>,
    pub error_um: Option<f64>,
    /// (hoek in graden, afstand) van de strepen, in vlakcoördinaten.
    pub lines: Vec<(f64, f64)>,
    pub centre: (f64, f64),
    pub crossing: Option<(f64, f64)>,
    pub message: String,
}

/// Eén meting van de hulp.
#[derive(Debug, Clone)]
pub struct Measure {
    pub hfr: Option<f64>,
    pub fwhm: Option<f64>,
    pub stars: usize,
    pub peak: f64,
    pub saturation: f64,
    pub saturated: bool,
    pub donut: bool,
    /// De ster in bronpixels.
    pub star: Option<(f64, f64)>,
    pub zoom: Option<Gray>,
    /// Doorsnede horizontaal en verticaal (achtergrond eraf).
    pub profile: (Vec<f64>, Vec<f64>),
    pub bahtinov: Option<BahtView>,
    /// Bronpixels per vlakpixel (HFR staat al in bronpixels).
    pub scale: f64,
    pub live_view: bool,
    /// Boogseconden per bronpixel (bij camerabeelden).
    pub arcsec_px: Option<f64>,
    pub overview: Option<Overview>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Calib {
    Idle,
    /// Fout vóór het draaien, en hoeveel metingen er toen waren.
    Turning(f64, u64),
}

/// De hulp bij handmatig scherpstellen.
pub struct AidUi {
    pub running: bool,
    /// Bron: het live-viewbeeld van een Canon in plaats van eigen opnames.
    pub live_view: bool,
    pub bahtinov: bool,
    /// Grote cijfers (leesbaar van een afstand).
    pub big: bool,
    cfg: Arc<Mutex<AidCfg>>,
    cancel: CancelToken,
    lv_busy: bool,
    pub last: Option<Measure>,
    /// (seconden sinds het begin, HFR, Bahtinov-fout in µm of px)
    pub trend: VecDeque<(f64, Option<f64>, Option<f64>)>,
    started: Option<Instant>,
    pub best: Option<f64>,
    pub overview: Option<Overview>,
    overview_tex: Option<(TextureHandle, bool)>,
    zoom_tex: Option<(TextureHandle, bool)>,
    calib: Calib,
    recent_err: VecDeque<f64>,
    pub frames: u64,
    pub error: Option<String>,
}

impl Default for AidUi {
    fn default() -> Self {
        Self {
            running: false,
            live_view: false,
            bahtinov: false,
            big: false,
            cfg: Arc::new(Mutex::new(AidCfg {
                star: None,
                overview: true,
                bahtinov: false,
                exposure_s: 1.0,
                crop: 160,
                angle_deg: 20.0,
                prev_normal: None,
                gain: None,
            })),
            cancel: CancelToken::new(),
            lv_busy: false,
            last: None,
            trend: VecDeque::new(),
            started: None,
            best: None,
            overview: None,
            overview_tex: None,
            zoom_tex: None,
            calib: Calib::Idle,
            recent_err: VecDeque::new(),
            frames: 0,
            error: None,
        }
    }
}

impl AidUi {
    fn cfg(&self) -> std::sync::MutexGuard<'_, AidCfg> {
        self.cfg.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Opnieuw beginnen met de trend en de beste waarde.
    fn reset_trend(&mut self) {
        self.trend.clear();
        self.best = None;
        self.started = Some(Instant::now());
        self.recent_err.clear();
    }

    /// Beter of slechter dan de metingen ervoor (3 % marge); `None` = te weinig of gelijk.
    pub fn direction(&self) -> Option<bool> {
        let v: Vec<f64> = self.trend.iter().filter_map(|t| t.1).collect();
        if v.len() < 3 {
            return None;
        }
        let last = v[v.len() - 1];
        let prev = &v[v.len().saturating_sub(4)..v.len() - 1];
        let m = prev.iter().sum::<f64>() / prev.len() as f64;
        if last < m * 0.97 {
            Some(true)
        } else if last > m * 1.03 {
            Some(false)
        } else {
            None
        }
    }

    fn mean_err(&self) -> Option<f64> {
        if self.recent_err.len() < CALIB_N {
            return None;
        }
        let n = self.recent_err.len();
        let v: Vec<f64> = self.recent_err.iter().skip(n - CALIB_N).copied().collect();
        Some(metrics::median(&v))
    }
}

/// De autofocus.
#[derive(Default)]
pub struct AfUi {
    pub running: bool,
    cancel: CancelToken,
    pub phase: Option<AfPhase>,
    pub points: Vec<AfPoint>,
    pub curve: Option<VCurve>,
    pub log: Vec<String>,
    pub report: Option<AutofocusReport>,
    pub history: FocusHistory,
    pub settings_open: bool,
    pub history_open: bool,
}

/// Alles van het scherpstellen.
#[derive(Default)]
pub struct FocusUi {
    /// `apparatuur.scherpstellen`.
    pub settings: FocusSettings,
    pub aid: AidUi,
    pub af: AfUi,
    /// Demo: de geschiedenis niet in het bestand van de gebruiker schrijven.
    pub demo: bool,
    /// Demo: deze kaart in beeld houden (0 = Scherpstellen, 1 = Autofocus).
    pub demo_scroll: Option<u8>,
}

impl FocusUi {
    pub fn load(&mut self, a: &serde_json::Value) {
        self.settings = FocusSettings::from_json(&a["scherpstellen"]);
        self.af.history = FocusHistory::load(&FocusHistory::default_path());
    }

    pub fn store(&self, a: &mut serde_json::Value) {
        a["scherpstellen"] = self.settings.to_json();
    }

    /// Gebruikt het scherpstellen nu de camera (dan geen eigen opnames en niets bewaren)?
    pub fn owns_camera(&self) -> bool {
        (self.aid.running && !self.aid.live_view) || self.af.running
    }

    /// Stop alles (bv. bij "Alles stoppen").
    pub fn stop(&mut self) {
        self.aid.cancel.cancel();
        self.aid.running = false;
        self.af.cancel.cancel();
    }
}

// ───────────────────────────── meten (werkthread) ─────────────────────────────

fn star_opts() -> MetricOptions {
    MetricOptions {
        max_stars: 10,
        edge_margin: 2,
        ..MetricOptions::default()
    }
}

/// Grijs beeldje van een stuk van het vlak: achtergrond zwart, de helderste pixel wit, met een
/// wortel zodat de zwakke delen (strepen, de rand van een donut) zichtbaar blijven.
fn gray(p: &Plane, x0: usize, y0: usize, w: usize, h: usize, bg: f64, cap: Option<f64>) -> Gray {
    let mut top = bg + 1.0;
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            top = top.max(p.at(x, y) as f64);
        }
    }
    // met het masker: hard afknippen, anders verdwijnen de zwakke strepen naast de kern
    let top = cap.map_or(top, |c| top.min(c));
    let mut data = Vec::with_capacity(w * h);
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            let v = ((p.at(x, y) as f64 - bg) / (top - bg))
                .clamp(0.0, 1.0)
                .sqrt();
            data.push((v * 255.0 + 0.5) as u8);
        }
    }
    Gray {
        w,
        h,
        data,
        origin: (x0 as f64, y0 as f64),
    }
}

/// Verkleind overzicht van een heel vlak (hoogstens `side` breed), met een stretch op
/// achtergrond + 2σ … achtergrond + 40σ.
fn overview_of(p: &Plane, side: usize) -> Gray {
    let (bg, noise) = metrics::background_noise(p);
    let k = (p.width.max(p.height) as f64 / side as f64).ceil().max(1.0) as usize;
    let (w, h) = (p.width / k, p.height / k);
    let lo = bg + noise;
    let hi = bg + 40.0 * noise.max(1e-3);
    let mut data = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            // de helderste in het blokje: sterren blijven zichtbaar
            let mut m = f32::MIN;
            for yy in y * k..(y * k + k).min(p.height) {
                for xx in x * k..(x * k + k).min(p.width) {
                    m = m.max(p.at(xx, yy));
                }
            }
            let v = ((m as f64 - lo) / (hi - lo)).clamp(0.0, 1.0).sqrt();
            data.push((v * 255.0 + 0.5) as u8);
        }
    }
    Gray {
        w,
        h,
        data,
        origin: (0.0, 0.0),
    }
}

/// De ster om te volgen: de helderste onverzadigde, of met een Bahtinov-masker gewoon de
/// helderste (een verzadigde kern hindert de strepen niet, en zwakke sterren geven geen strepen).
fn pick_star(p: &Plane, bahtinov: bool) -> Option<StarMeasure> {
    let opts = star_opts();
    if !bahtinov {
        return metrics::auto_star(p, &opts);
    }
    // de strepen maken de ster onrond, dus niet via de sterzoeker: de helderste plek na 3×3
    // middelen (een hete pixel valt dan weg), niet te dicht bij de rand
    let edge = (0.1 * p.width.min(p.height) as f64) as usize + 1;
    let (mut best, mut at) = (f32::MIN, None);
    for y in edge..p.height.saturating_sub(edge) {
        for x in edge..p.width.saturating_sub(edge) {
            let mut v = 0.0;
            for dy in 0..3 {
                for dx in 0..3 {
                    v += p.at(x + dx - 1, y + dy - 1);
                }
            }
            if v > best {
                best = v;
                at = Some((x as f64, y as f64));
            }
        }
    }
    let (x, y) = at?;
    metrics::measure_at(p, &[(x, y)], &opts)
        .stars
        .into_iter()
        .next()
        .or(Some(StarMeasure {
            x,
            y,
            flux: 0.0,
            peak: best as f64 / 9.0,
            peak_adu: best as f64 / 9.0,
            hfr: 0.0,
            fwhm: 0.0,
            roundness: 0.0,
            snr: 0.0,
            saturated: true,
            donut: false,
            obstruction: None,
            aperture: 0.0,
            background: 0.0,
        }))
}

/// De helderste pixel (vlakcoördinaten), voor als er geen ster te meten is.
fn brightest(p: &Plane) -> (f64, f64) {
    let (mut bi, mut bv) = (0, f32::MIN);
    for (i, v) in p.data.iter().enumerate() {
        if *v > bv {
            bv = *v;
            bi = i;
        }
    }
    ((bi % p.width) as f64, (bi / p.width) as f64)
}

/// Meet de ster bij `hint` (vlakcoördinaten) in een uitsnede. `optics`: (pixel µm,
/// brandpuntsafstand mm, opening mm) voor de Bahtinov-fout in micrometer.
fn analyse_crop(
    p: &Plane,
    hint: Option<(f64, f64)>,
    cfg: &AidCfg,
    optics: Option<(f64, f64, f64)>,
) -> Measure {
    let opts = star_opts();
    let (bg, noise) = metrics::background_noise(p);
    let near: Option<StarMeasure> = hint.and_then(|(x, y)| {
        metrics::measure_at(p, &[(x, y)], &opts)
            .stars
            .into_iter()
            .next()
    });
    let star = near.or_else(|| pick_star(p, cfg.bahtinov));
    let all = metrics::find_stars(p, bg, noise, &opts);
    let centre = star
        .as_ref()
        .map(|s| (s.x, s.y))
        .or(hint)
        .unwrap_or_else(|| brightest(p));
    let peak = p.data.iter().copied().fold(f32::MIN, f32::max) as f64;
    let saturated = peak >= 0.95 * p.saturation as f64;
    let measured = star.as_ref().filter(|s| s.hfr > 0.0);
    let hfr = measured.map(|s| s.hfr * p.scale);
    let fwhm = measured.map(|s| s.fwhm * p.scale);
    let half = star
        .as_ref()
        .map(|s| (3.0 * s.hfr).clamp(8.0, 30.0))
        .unwrap_or(12.0) as usize;
    let profile = metrics::cross_section(p, centre.0, centre.1, half, bg);
    let zoom = if cfg.bahtinov {
        gray(p, 0, 0, p.width, p.height, bg, Some(bg + 40.0 * noise))
    } else {
        let side = star
            .as_ref()
            .map(|s| (8.0 * s.hfr).clamp(24.0, 96.0))
            .unwrap_or(48.0)
            .min(p.width.min(p.height) as f64) as usize;
        let x0 = ((centre.0 - side as f64 / 2.0).round().max(0.0) as usize).min(p.width - side);
        let y0 = ((centre.1 - side as f64 / 2.0).round().max(0.0) as usize).min(p.height - side);
        gray(p, x0, y0, side, side, bg, None)
    };
    let bahtinov = cfg.bahtinov.then(|| {
        let r = bahtinov::analyse(
            p,
            centre,
            &BahtinovOptions {
                prev_normal: cfg.prev_normal,
                ..BahtinovOptions::default()
            },
        );
        let err_src = r.error_px.map(|e| e * p.scale);
        let angle = r.half_angle_deg.unwrap_or(cfg.angle_deg);
        BahtView {
            quality: r.quality,
            error_px: err_src,
            error_um: match (err_src, optics) {
                (Some(e), Some((pix, f, d))) if pix > 0.0 && f > 0.0 && d > 0.0 => {
                    Some(bahtinov::focus_error_um(e, pix, f, d, angle))
                }
                _ => None,
            },
            lines: r
                .spikes
                .iter()
                .map(|s| (s.angle_deg, s.offset_px))
                .collect(),
            centre: r.centre,
            crossing: r.crossing,
            message: r.message,
        }
    });
    let star_src = star.as_ref().map(|s| p.to_camera(s.x, s.y));
    Measure {
        hfr,
        fwhm,
        stars: all.len(),
        peak,
        saturation: p.saturation as f64,
        saturated,
        donut: star.as_ref().is_some_and(|s| s.donut),
        star: star_src,
        zoom: Some(zoom),
        profile,
        bahtinov,
        scale: p.scale,
        live_view: false,
        arcsec_px: optics.map(|(pix, f, _)| 206.265 * pix / f.max(1.0)),
        overview: None,
    }
}

/// Een zoekerbeeld meten (werkthread): de ster in `cfg` of de helderste.
fn analyse_live(img: &ColorImage, cfg: &AidCfg) -> Measure {
    let (w, h) = (img.width(), img.height());
    let data: Vec<f32> = img
        .pixels()
        .iter()
        .map(|c| c.r().max(c.g()).max(c.b()) as f32)
        .collect();
    let full = Plane::new(w, h, data, 255.0);
    let star = match cfg.star.filter(|_| !cfg.overview) {
        Some(s) => Some(s),
        None => pick_star(&full, cfg.bahtinov).map(|s| (s.x, s.y)),
    };
    let overview = Overview {
        img: overview_of(&full, 420),
        src: (w as f64, h as f64),
    };
    let mut m = match star {
        Some((x, y)) => {
            let crop = full.crop_around(x, y, cfg.crop as usize);
            let hint = crop.from_camera(x, y);
            analyse_crop(&crop, Some(hint), cfg, None)
        }
        None => Measure {
            hfr: None,
            fwhm: None,
            stars: 0,
            peak: 0.0,
            saturation: 255.0,
            saturated: false,
            donut: false,
            star: None,
            zoom: None,
            profile: (Vec::new(), Vec::new()),
            bahtinov: None,
            scale: 1.0,
            live_view: true,
            arcsec_px: None,
            overview: None,
        },
    };
    m.live_view = true;
    m.overview = Some(overview);
    m
}

/// De lus van de hulp met eigen opnames (werkthread). Stopt bij afbreken of een fout.
fn camera_loop(
    hub: Arc<DeviceHub>,
    cfg: Arc<Mutex<AidCfg>>,
    cancel: CancelToken,
    optics: (f64, f64),
    send: impl Fn(FocusMsg),
) {
    let lock = || cfg.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        if cancel.is_cancelled() {
            send(FocusMsg::AidStopped(None));
            return;
        }
        let c = lock().clone();
        let snap = hub.snapshot();
        let Some(caps) = snap.camera.as_ref().and_then(|c| c.caps.clone()) else {
            send(FocusMsg::AidStopped(Some(
                tr!("de camera is niet verbonden").to_string(),
            )));
            return;
        };
        let full = c.overview || c.star.is_none();
        let bin = if full { caps.max_bin.clamp(1, 2) } else { 1 };
        let region = c
            .star
            .filter(|_| !full)
            .map(|s| Region::around(s.0, s.1, c.crop, caps.width, caps.height));
        let lo = caps.exposure_min_s.max(0.0);
        let hi = if caps.exposure_max_s > lo {
            caps.exposure_max_s
        } else {
            3600.0
        };
        let e = Exposure {
            seconds: c.exposure_s.clamp(lo, hi),
            light: true,
            bin,
            gain: match caps.gain {
                GainMode::None => None,
                _ => c.gain,
            },
            offset: None,
            subframe: region.map(|r| (r.x, r.y, r.w, r.h)),
        };
        let f = match hub.expose_and_wait(e, &cancel) {
            Ok(f) => f,
            Err(err) => {
                send(FocusMsg::AidStopped(
                    (!cancel.is_cancelled()).then(|| err.to_string()),
                ));
                return;
            }
        };
        let fb = f.bin.max(1) as f64;
        if full {
            let p = metrics::plane_from_frame(&f, None, caps.max_adu, BayerMode::SuperPixel);
            let star = pick_star(&p, c.bahtinov).map(|s| {
                let (x, y) = p.to_camera(s.x, s.y);
                (x * fb, y * fb)
            });
            let ov = Overview {
                img: overview_of(&p, 420),
                src: (caps.width as f64, caps.height as f64),
            };
            {
                let mut g = lock();
                g.overview = false;
                if g.star.is_none() {
                    g.star = star;
                }
            }
            send(FocusMsg::Overview(Box::new(ov), star));
            continue;
        }
        // een camera zonder deelbeeld levert het hele beeld: zelf uitsnijden
        let r = region.expect("region");
        let whole = f.width as u64 * fb as u64 >= caps.width as u64;
        let mut p = if whole {
            metrics::plane_from_frame(&f, Some(r), caps.max_adu, BayerMode::Equalise)
        } else {
            let mut p = metrics::plane_from_frame(&f, None, caps.max_adu, BayerMode::Equalise);
            p.origin = (p.origin.0 + r.x as f64, p.origin.1 + r.y as f64);
            p
        };
        p.scale = p.scale.max(1.0);
        let hint = c.star.map(|s| p.from_camera(s.0, s.1));
        let pix = caps.pixel_um.0 * fb;
        let mut m = analyse_crop(&p, hint, &c, Some((pix, optics.0, optics.1)));
        {
            let mut g = lock();
            // de ster volgen als hij wat verschuift (niet naar een andere springen)
            if let (Some(s), Some(old)) = (m.star, g.star) {
                if (s.0 - old.0).hypot(s.1 - old.1) < c.crop as f64 / 4.0 {
                    g.star = Some(s);
                }
            }
            if g.bahtinov {
                g.prev_normal = None;
            }
        }
        m.live_view = false;
        send(FocusMsg::Measure(Box::new(m)));
    }
}

// ───────────────────────────── bediening ─────────────────────────────

impl Shared {
    fn focus_optics(&self) -> (f64, f64) {
        let o = self.settings.optics();
        (o.focal_length_mm, o.aperture_mm)
    }

    /// Start de hulp (eigen opnames of het zoekerbeeld).
    pub fn aid_start(&mut self, ctx: &egui::Context) {
        if self.seq.running() || self.devices.focus.af.running {
            return;
        }
        let live = self.devices.focus.aid.live_view && self.devices.canon.control.is_some();
        let s = self.devices.focus.settings.manual;
        let gain = self.devices.cam.gain;
        let a = &mut self.devices.focus.aid;
        a.live_view = live;
        a.running = true;
        a.error = None;
        a.frames = 0;
        a.lv_busy = false;
        a.calib = Calib::Idle;
        a.reset_trend();
        a.cancel = CancelToken::new();
        {
            let mut c = a.cfg();
            c.exposure_s = s.exposure_s;
            c.crop = s.crop_px.max(32);
            c.angle_deg = s.bahtinov_angle_deg;
            c.bahtinov = a.bahtinov;
            c.gain = gain;
            c.overview = c.star.is_none() || a.overview.is_none();
            c.prev_normal = None;
        }
        if live {
            return;
        }
        let cfg = a.cfg.clone();
        let cancel = a.cancel.clone();
        let hub = self.dev_hub();
        let optics = self.focus_optics();
        let tx = self.devices.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            camera_loop(hub, cfg, cancel, optics, |m| {
                let _ = tx.send(DevMsg::Focus(m));
                ctx.request_repaint();
            })
        });
    }

    pub fn aid_stop(&mut self) {
        let a = &mut self.devices.focus.aid;
        a.cancel.cancel();
        a.running = false;
        a.calib = Calib::Idle;
    }

    /// Een zoekerbeeld van de Canon: meten als de hulp het zoekerbeeld gebruikt.
    pub(super) fn aid_live_frame(&mut self, ctx: &egui::Context, img: &ColorImage) {
        let a = &mut self.devices.focus.aid;
        if !a.running || !a.live_view || a.lv_busy {
            return;
        }
        a.lv_busy = true;
        let cfg = a.cfg().clone();
        let img = img.clone();
        self.dev_spawn(ctx, move || {
            DevMsg::Focus(FocusMsg::Measure(Box::new(analyse_live(&img, &cfg))))
        });
    }

    /// Start de autofocus in een werkthread.
    pub fn af_start(&mut self, ctx: &egui::Context) {
        if self.seq.running() || self.devices.focus.af.running {
            return;
        }
        self.aid_stop();
        let hub = self.dev_hub();
        let (focal_mm, aperture_mm) = self.focus_optics();
        let req = AutofocusRequest {
            settings: self.devices.focus.settings.clone(),
            focal_mm,
            aperture_mm,
            source: "app".into(),
        };
        let demo = self.devices.focus.demo;
        let af = &mut self.devices.focus.af;
        af.running = true;
        af.phase = Some(AfPhase::Starting);
        af.points.clear();
        af.curve = None;
        af.log.clear();
        af.cancel = CancelToken::new();
        let cancel = af.cancel.clone();
        let tx = self.devices.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let on = |e: &AfEvent| {
                let _ = tx.send(DevMsg::Focus(FocusMsg::Af(e.clone())));
                ctx.request_repaint();
            };
            let rep = nachtwacht_devices::focus::autofocus::run(&hub, &req, &cancel, &on);
            let hist = (rep.outcome != AfOutcome::Cancelled && !demo)
                .then(|| {
                    FocusHistory::append(&FocusHistory::default_path(), rep.history_entry()).ok()
                })
                .flatten();
            let _ = tx.send(DevMsg::Focus(FocusMsg::AfDone(Box::new(rep), hist)));
            ctx.request_repaint();
        });
    }

    pub fn af_stop(&mut self) {
        self.devices.focus.af.cancel.cancel();
    }

    /// Een bericht van een werkthread hierboven.
    pub(super) fn focus_msg(&mut self, ctx: &egui::Context, m: FocusMsg) {
        if let FocusMsg::DemoGo = m {
            match std::env::var("NACHTWACHT_FOCUS_DEMO").as_deref() {
                Ok("autofocus" | "historie") => self.af_start(ctx),
                _ => self.aid_start(ctx),
            }
            return;
        }
        let f = &mut self.devices.focus;
        match m {
            FocusMsg::DemoGo => {}
            FocusMsg::Measure(m) => {
                let a = &mut f.aid;
                if m.live_view {
                    a.lv_busy = false;
                    if let Some(o) = &m.overview {
                        a.overview = Some(o.clone());
                        a.overview_tex = None;
                    }
                    let mut c = a.cfg();
                    c.overview = false;
                    if c.star.is_none() {
                        c.star = m.star;
                    } else if let (Some(s), Some(old)) = (m.star, c.star) {
                        if (s.0 - old.0).hypot(s.1 - old.1) < c.crop as f64 / 4.0 {
                            c.star = Some(s);
                        }
                    }
                }
                if !a.running {
                    return;
                }
                a.frames += 1;
                let t = elapsed_s(a.started) as f64;
                let berr = m.bahtinov.as_ref().and_then(|b| b.error_um.or(b.error_px));
                if let Some(e) = m.bahtinov.as_ref().and_then(|b| b.error_px) {
                    a.recent_err.push_back(e);
                    while a.recent_err.len() > 20 {
                        a.recent_err.pop_front();
                    }
                }
                a.trend.push_back((t, m.hfr, berr));
                let n = f.settings.manual.trend_len.max(5);
                while a.trend.len() > n {
                    a.trend.pop_front();
                }
                if let Some(h) = m.hfr {
                    if a.best.is_none_or(|b| h < b) {
                        a.best = Some(h);
                    }
                }
                a.zoom_tex = None;
                a.last = Some(*m);
            }
            FocusMsg::Overview(o, _) => {
                f.aid.overview = Some(*o);
                f.aid.overview_tex = None;
            }
            FocusMsg::AidStopped(e) => {
                f.aid.running = false;
                if e.is_some() {
                    f.aid.error = e;
                }
            }
            FocusMsg::Af(e) => {
                let af = &mut f.af;
                match e {
                    AfEvent::Phase(p) => af.phase = Some(p),
                    AfEvent::Point(p) => af.points.push(p),
                    AfEvent::Fit(c) => af.curve = Some(*c),
                    AfEvent::Log(l) => {
                        af.log.push(l);
                        if af.log.len() > 200 {
                            af.log.remove(0);
                        }
                    }
                }
            }
            FocusMsg::AfDone(r, hist) => {
                let af = &mut f.af;
                af.running = false;
                af.phase = Some(AfPhase::Done);
                if af.curve.is_none() {
                    af.curve = r.curve.clone();
                }
                if let Some(h) = hist {
                    af.history = h;
                } else if f.demo && r.outcome != AfOutcome::Cancelled {
                    af.history.runs.push(r.history_entry());
                }
                af.report = Some(*r);
            }
        }
    }

    /// Bahtinov ijken: eerste klik onthoudt de fout, tweede klik (na een stukje naar buiten
    /// draaien) bepaalt de richting.
    fn aid_calibrate(&mut self) {
        let a = &mut self.devices.focus.aid;
        match a.calib {
            Calib::Idle => {
                if let Some(e) = a.mean_err() {
                    a.calib = Calib::Turning(e, a.frames);
                }
            }
            Calib::Turning(before, at) => {
                if a.frames < at + CALIB_N as u64 {
                    return;
                }
                let Some(after) = a.mean_err() else { return };
                a.calib = Calib::Idle;
                match bahtinov::calibrate_sign(before, after, 0.3) {
                    Some(s) => {
                        self.devices.focus.settings.manual.bahtinov_sign = Some(s);
                        self.devices.focus.aid.error = None;
                        self.dev_save();
                    }
                    None => {
                        self.devices.focus.aid.error = Some(
                            tr!("De streep verschoof te weinig. Draai iets verder en ijk opnieuw.")
                                .to_string(),
                        );
                    }
                }
            }
        }
    }

    /// Elk beeld: de telefoonpagina bijwerken en blijven verversen zolang er gemeten wordt.
    pub(super) fn focus_tick(&mut self, ctx: &egui::Context) {
        if self.nina.phone.running() {
            let fv = self.focus_phone();
            if let Ok(mut v) = self.nina.phone.view.lock() {
                if v.focus != fv {
                    v.focus = fv;
                }
            }
        }
        let f = &self.devices.focus;
        if f.aid.running || f.af.running {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Wat de telefoonpagina over het scherpstellen laat zien.
    pub fn focus_phone(&self) -> Option<crate::phone::FocusView> {
        let f = &self.devices.focus;
        if f.af.running {
            let last = f.af.points.iter().rev().find_map(|p| p.hfr);
            return Some(crate::phone::FocusView {
                title: tr!("Autofocus").to_string(),
                hfr: last,
                best: f
                    .af
                    .curve
                    .as_ref()
                    .and_then(|c| c.chosen.as_ref())
                    .map(|c| c.min_y),
                trend: f
                    .af
                    .phase
                    .map(|p| p.label().to_string())
                    .unwrap_or_default(),
                bahtinov: None,
            });
        }
        if !f.aid.running {
            return None;
        }
        let m = f.aid.last.as_ref();
        let b = m.and_then(|m| m.bahtinov.as_ref());
        Some(crate::phone::FocusView {
            title: tr!("Scherpstellen").to_string(),
            hfr: m.and_then(|m| m.hfr),
            best: f.aid.best,
            trend: match f.aid.direction() {
                Some(true) => tr!("beter").to_string(),
                Some(false) => tr!("slechter").to_string(),
                None => String::new(),
            },
            bahtinov: b.and_then(|b| bahtinov_text(b, f.settings.manual.bahtinov_sign)),
        })
    }
}

// ───────────────────────────── demo ─────────────────────────────

impl Shared {
    /// `NACHTWACHT_FOCUS_DEMO` (zie `docs/nightgazer/ontwikkelen.md`): alles op de simulator
    /// met echte donuts. `handmatig`: de hulp loopt terwijl de focuser langzaam naar scherp
    /// gaat; `bahtinov`: hetzelfde met een Bahtinov-masker voor de opening; `autofocus`: een
    /// autofocusrun vanaf een onscherpe stand; `historie`: een voorbeeldgeschiedenis met een
    /// temperatuurhelling en een geslaagde run. Niets wordt bewaard.
    pub fn dev_focus_demo(&mut self, ctx: &egui::Context, how: &str) {
        use nachtwacht_devices::sim::{SimBahtinov, World};
        self.dev_load();
        self.devices.demo = true;
        self.devices.focus.demo = true;
        self.devices.cam.save = false;
        let world = World::shared();
        world.set_time_scale(20.0);
        world.set_pointing_error_arcmin(0.0, 0.0);
        world.set_realistic_defocus(true, 0.3);
        let bahtinov = how == "bahtinov";
        if bahtinov {
            world.set_bahtinov(Some(SimBahtinov::default()));
            self.devices.focus.aid.bahtinov = true;
            // de richting van de simulator, alsof hij al geijkt is
            self.devices.focus.settings.manual.bahtinov_sign = Some(-1);
        }
        let s = &mut self.devices.focus.settings;
        s.exposure_s = 4.0;
        s.bin = 2;
        s.manual.exposure_s = if bahtinov { 4.0 } else { 0.5 };
        s.manual.crop_px = if bahtinov { 220 } else { 160 };
        if how == "historie" {
            self.devices.focus.af.history = demo_history();
            self.devices.focus.af.history_open = true;
        }
        let scroll = std::env::var("NACHTWACHT_FOCUS_SCROLL").ok();
        self.devices.focus.demo_scroll = match scroll.as_deref() {
            Some("nee") => None,
            Some("focuser") => Some(1),
            _ if matches!(how, "autofocus" | "historie") => Some(1),
            _ => Some(0),
        };
        self.dev_try_simulator();
        let hub = self.dev_hub();
        let pick = self.dev_demo_picker();
        let tx = self.devices.tx.clone();
        let ctx2 = ctx.clone();
        let how2 = how.to_string();
        std::thread::spawn(move || {
            let cancel = CancelToken::new();
            for k in DeviceKind::ALL {
                let _ = hub.wait_idle(k, Duration::from_secs(20), &cancel);
            }
            let Some((name, ra, dec)) = pick() else {
                return;
            };
            let _ = tx.send(DevMsg::DemoTarget(name, ra, dec));
            hub.unpark();
            let _ = hub.wait_idle(DeviceKind::Mount, Duration::from_secs(30), &cancel);
            hub.set_tracking(true);
            hub.set_filter(0);
            let w = World::shared();
            let best = w.best_focus().round() as i32 + w.config().backlash_steps;
            let start = match how2.as_str() {
                "handmatig" => best + 420,
                "bahtinov" => best + 70,
                _ => best + 380,
            };
            hub.focus_move_to(start);
            let _ = hub.slew_and_wait(ra, dec, Duration::from_secs(120), &cancel);
            let _ = hub.wait_idle(DeviceKind::Focuser, Duration::from_secs(20), &cancel);
            // de hulp in gewoon tempo (een opname duurt dan echt zo lang)
            match how2.as_str() {
                "handmatig" | "bahtinov" => w.set_time_scale(1.0),
                "autofocus" => w.set_time_scale(2.0),
                _ => {}
            }
            let _ = tx.send(DevMsg::Focus(FocusMsg::DemoGo));
            ctx2.request_repaint();
            // langzaam naar scherp draaien, alsof iemand aan de knop zit
            let (n, ms, by) = match how2.as_str() {
                "handmatig" => (13, 2200, -35),
                "bahtinov" => (9, 5000, -16),
                _ => (0, 0, 0),
            };
            for _ in 0..n {
                std::thread::sleep(Duration::from_millis(ms));
                hub.focus_move_by(by);
            }
        });
    }
}

/// Een geloofwaardige geschiedenis: twee weken, 3 … 13 °C, −8 stappen per °C.
fn demo_history() -> FocusHistory {
    let now = nachtwacht_core::clock::now();
    let mut rng = nachtwacht_devices::focus::synth::Rng::new(7);
    let runs = (0..16)
        .map(|i| {
            let t = 3.0 + 10.0 * rng.f64();
            let pos = (25_080.0 - 8.0 * (t - 10.0) + 6.0 * rng.gauss()).round() as i32;
            HistoryEntry {
                time: now - chrono::Duration::hours(14 * 24 - i * 20),
                temperature_c: Some((t * 10.0).round() / 10.0),
                position: pos,
                reference_position: pos,
                hfr: Some(1.9 + 0.3 * rng.f64()),
                hfr_before: Some(2.6 + rng.f64()),
                r2: Some(0.97 + 0.025 * rng.f64()),
                filter: Some("L".into()),
                fit: Some(nachtwacht_devices::focus::FitKind::Hyperbola),
                success: i != 5,
                source: if i % 3 == 0 { "app" } else { "sequentie" }.into(),
            }
        })
        .collect();
    FocusHistory { runs }
}

/// "−12 µm · draai naar binnen" (of in pixels als de optiek onbekend is).
fn bahtinov_text(b: &BahtView, sign: Option<i8>) -> Option<String> {
    let e = b.error_px?;
    let num = match b.error_um {
        Some(u) => format!("{u:+.0} µm"),
        None => format!("{e:+.2} px"),
    };
    let adv = bahtinov::advice(e, sign, BAHTINOV_TOL_PX);
    Some(match adv {
        Some(t) => format!("{num} · {}", t.label()),
        None => num,
    })
}

// ───────────────────────────── grafieken ─────────────────────────────

fn tex_of(ui: &Ui, name: &str, g: &Gray, red: bool, nearest: bool) -> TextureHandle {
    let rgba: Vec<u8> = g
        .data
        .iter()
        .flat_map(|v| {
            if red {
                [*v, 0, 0, 255]
            } else {
                [*v, *v, *v, 255]
            }
        })
        .collect();
    let img = ColorImage::from_rgba_unmultiplied([g.w, g.h], &rgba);
    let opts = if nearest {
        egui::TextureOptions::NEAREST
    } else {
        egui::TextureOptions::LINEAR
    };
    ui.ctx().load_texture(name, img, opts)
}

/// V-curve: punten (stand, HFR, grof), de passing en de gekozen stand. `now` = waar de
/// focuser nu staat.
pub fn vcurve_plot(
    ui: &mut Ui,
    p: &Palette,
    points: &[(i32, Option<f64>, bool)],
    curve: Option<&VCurve>,
    now: Option<i32>,
    height: f32,
) {
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4.0, p.surface2);
    let r = Rect::from_min_max(outer.min + vec2(44.0, 8.0), outer.max - vec2(10.0, 22.0));
    let valid: Vec<(f64, f64, bool)> = points
        .iter()
        .filter_map(|(x, y, c)| y.map(|y| (*x as f64, y, *c)))
        .collect();
    if valid.is_empty() {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("Nog geen meetpunten"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    let fit = curve.and_then(|c| c.chosen.as_ref());
    let xs = valid
        .iter()
        .map(|v| v.0)
        .chain(fit.map(|f| f.best_x))
        .chain(now.map(|n| n as f64));
    let (mut x0, mut x1) = xs.fold((f64::MAX, f64::MIN), |a, x| (a.0.min(x), a.1.max(x)));
    if x1 - x0 < 1.0 {
        x0 -= 50.0;
        x1 += 50.0;
    }
    let pad = (x1 - x0) * 0.06;
    let (x0, x1) = (x0 - pad, x1 + pad);
    let ymax = valid.iter().map(|v| v.1).fold(0.0f64, f64::max).max(0.5) * 1.12;
    let xo = |x: f64| r.left() + ((x - x0) / (x1 - x0)) as f32 * r.width();
    let yo = |y: f64| r.bottom() - (y / ymax).clamp(-0.02, 1.05) as f32 * r.height();
    for k in 0..=2 {
        let v = ymax * k as f64 / 2.0;
        let y = yo(v);
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, p.grid),
        );
        painter.text(
            pos2(r.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{v:.1}"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    for (x, al) in [(x0 + pad, Align2::LEFT_TOP), (x1 - pad, Align2::RIGHT_TOP)] {
        painter.text(
            pos2(xo(x), r.bottom() + 5.0),
            al,
            format!("{x:.0}"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    painter.text(
        pos2(outer.left() + 6.0, outer.bottom() - 4.0),
        Align2::LEFT_BOTTOM,
        "HFR",
        FontId::monospace(9.5),
        p.faint,
    );
    if let Some(f) = fit {
        let line: Vec<_> = (0..=80)
            .map(|i| {
                let x = x0 + (x1 - x0) * i as f64 / 80.0;
                pos2(xo(x), yo(f.eval(x)))
            })
            .collect();
        painter.add(Shape::line(line, Stroke::new(1.6, p.accent)));
        let bx = xo(f.best_x);
        painter.extend(Shape::dashed_line(
            &[pos2(bx, r.top()), pos2(bx, r.bottom())],
            Stroke::new(1.2, p.good),
            4.0,
            3.0,
        ));
        painter.text(
            pos2(bx + 4.0, r.top() + 2.0),
            Align2::LEFT_TOP,
            format!("{:.0}", f.best_x),
            FontId::monospace(10.5),
            p.good,
        );
    }
    if let Some(n) = now {
        let x = xo(n as f64);
        painter.line_segment(
            [pos2(x, r.bottom() - 6.0), pos2(x, r.bottom())],
            Stroke::new(2.0, p.ink),
        );
    }
    for (x, y, coarse) in &valid {
        let q = pos2(xo(*x), yo(*y));
        if *coarse {
            painter.circle_stroke(q, 3.0, Stroke::new(1.2, p.faint));
        } else {
            painter.circle_filled(q, 3.4, p.series1);
        }
    }
    if let Some(m) = resp.hover_pos() {
        if let Some((x, y, _)) = valid
            .iter()
            .min_by(|a, b| (xo(a.0) - m.x).abs().total_cmp(&(xo(b.0) - m.x).abs()))
        {
            painter.circle_stroke(pos2(xo(*x), yo(*y)), 5.0, Stroke::new(1.5, p.ink));
            resp.on_hover_text(tr!(
                "stand {a}: HFR {b}",
                a = format!("{x:.0}"),
                b = format!("{y:.2}")
            ));
        }
    }
}

/// Focusstand (referentiefilter) tegen temperatuur, met de geleerde lijn.
pub fn temp_plot(
    ui: &mut Ui,
    p: &Palette,
    runs: &[HistoryEntry],
    slope: Option<TempSlope>,
    height: f32,
) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4.0, p.surface2);
    let r = Rect::from_min_max(outer.min + vec2(54.0, 8.0), outer.max - vec2(10.0, 22.0));
    let pts: Vec<(f64, f64)> = runs
        .iter()
        .filter(|e| e.success)
        .filter_map(|e| e.temperature_c.map(|t| (t, e.reference_position as f64)))
        .collect();
    if pts.is_empty() {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("Nog geen geslaagde runs met een temperatuur"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    let (mut t0, mut t1) = pts
        .iter()
        .fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.0), a.1.max(q.0)));
    let (mut y0, mut y1) = pts
        .iter()
        .fold((f64::MAX, f64::MIN), |a, q| (a.0.min(q.1), a.1.max(q.1)));
    if t1 - t0 < 1.0 {
        t0 -= 1.0;
        t1 += 1.0;
    }
    if y1 - y0 < 20.0 {
        y0 -= 20.0;
        y1 += 20.0;
    }
    let (pt, py) = ((t1 - t0) * 0.08, (y1 - y0) * 0.12);
    let (t0, t1, y0, y1) = (t0 - pt, t1 + pt, y0 - py, y1 + py);
    let xo = |t: f64| r.left() + ((t - t0) / (t1 - t0)) as f32 * r.width();
    let yo = |y: f64| r.bottom() - ((y - y0) / (y1 - y0)) as f32 * r.height();
    for (v, al) in [
        (y0 + py, Align2::RIGHT_BOTTOM),
        (y1 - py, Align2::RIGHT_TOP),
    ] {
        painter.text(
            pos2(r.left() - 6.0, yo(v)),
            al,
            format!("{v:.0}"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    for (t, al) in [(t0 + pt, Align2::LEFT_TOP), (t1 - pt, Align2::RIGHT_TOP)] {
        painter.text(
            pos2(xo(t), r.bottom() + 5.0),
            al,
            format!("{t:.1} °C"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    if let Some(s) = slope {
        let a = pos2(xo(t0), yo(s.intercept + s.steps_per_c * t0));
        let b = pos2(xo(t1), yo(s.intercept + s.steps_per_c * t1));
        painter
            .with_clip_rect(r)
            .line_segment([a, b], Stroke::new(1.5, p.accent));
    }
    for (t, y) in &pts {
        painter.circle_filled(pos2(xo(*t), yo(*y)), 3.2, p.series1);
    }
}

/// Doorsnede (horizontaal en verticaal) door de ster.
fn profile_plot(ui: &mut Ui, p: &Palette, h: &[f64], v: &[f64], height: f32) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4.0, p.surface2);
    let r = outer.shrink2(vec2(8.0, 8.0));
    let top = h.iter().chain(v).copied().fold(1.0f64, f64::max);
    for (line, c) in [(h, p.series1), (v, p.accent)] {
        if line.len() < 2 {
            continue;
        }
        let n = line.len() - 1;
        let pts: Vec<_> = line
            .iter()
            .enumerate()
            .map(|(i, y)| {
                pos2(
                    r.left() + i as f32 / n as f32 * r.width(),
                    r.bottom() - (y / top).clamp(-0.05, 1.0) as f32 * r.height(),
                )
            })
            .collect();
        painter.add(Shape::line(pts, Stroke::new(1.5, c)));
    }
    painter.line_segment(
        [pos2(r.center().x, r.top()), pos2(r.center().x, r.bottom())],
        Stroke::new(1.0, p.grid),
    );
}

/// HFR van de laatste metingen (en de beste als stippellijn), of met het masker de fout van
/// de middelste streep (met de nullijn).
fn trend_plot(ui: &mut Ui, p: &Palette, a: &AidUi, bahtinov: bool, height: f32) {
    let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4.0, p.surface2);
    let r = Rect::from_min_max(outer.min + vec2(40.0, 8.0), outer.max - vec2(8.0, 8.0));
    let pts: Vec<(usize, f64)> = a
        .trend
        .iter()
        .enumerate()
        .filter_map(|(i, t)| if bahtinov { t.2 } else { t.1 }.map(|h| (i, h)))
        .collect();
    if pts.len() < 2 {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("De trend verschijnt na een paar metingen"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    let n = a.trend.len().max(2) - 1;
    let amp = pts.iter().map(|q| q.1.abs()).fold(0.1f64, f64::max) * 1.15;
    let (lo, hi) = if bahtinov { (-amp, amp) } else { (0.0, amp) };
    let xo = |i: usize| r.left() + i as f32 / n as f32 * r.width();
    let yo = |v: f64| r.bottom() - ((v - lo) / (hi - lo)) as f32 * r.height();
    let marks = if bahtinov {
        [lo / 2.0, 0.0, hi / 2.0]
    } else {
        [0.0, hi / 2.0, f64::NAN]
    };
    for v in marks.into_iter().filter(|v| v.is_finite()) {
        let col = if bahtinov && v == 0.0 { p.good } else { p.grid };
        painter.line_segment(
            [pos2(r.left(), yo(v)), pos2(r.right(), yo(v))],
            Stroke::new(1.0, col),
        );
        let d = if bahtinov && amp > 10.0 { 0 } else { 1 };
        painter.text(
            pos2(r.left() - 6.0, yo(v)),
            Align2::RIGHT_CENTER,
            format!("{v:.d$}"),
            FontId::monospace(10.0),
            p.muted,
        );
    }
    if let (false, Some(b)) = (bahtinov, a.best) {
        painter.extend(Shape::dashed_line(
            &[pos2(r.left(), yo(b)), pos2(r.right(), yo(b))],
            Stroke::new(1.0, p.good),
            5.0,
            4.0,
        ));
    }
    let line: Vec<_> = pts.iter().map(|(i, v)| pos2(xo(*i), yo(*v))).collect();
    painter.add(Shape::line(line.clone(), Stroke::new(1.8, p.series1)));
    if let Some(q) = line.last() {
        painter.circle_filled(*q, 3.5, p.series1);
    }
}

// ───────────────────────────── kaart Scherpstellen ─────────────────────────────

fn big_number(ui: &mut Ui, p: &Palette, label: &str, value: String, size: f32, col: Color32) {
    ui.vertical(|ui| {
        ui.label(RichText::new(label).size(11.5).color(p.muted));
        ui.label(
            RichText::new(value)
                .size(size)
                .family(egui::FontFamily::Monospace)
                .color(col),
        );
    });
}

fn f2(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "–".into())
}

/// De kaart "Scherpstellen" (bij de camera).
pub fn aid_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let red = is_red(p);
    let seq = sh.seq.running();
    let canon = sh.devices.canon.control.is_some();
    let af = sh.devices.focus.af.running;
    let ctx = ui.ctx().clone();
    if sh.devices.focus.demo_scroll == Some(0) {
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("SCHERPSTELLEN"));
            let a = &sh.devices.focus.aid;
            if a.running {
                chip(ui, p, tr!("Meet"), p.accent);
                if let Some(d) = a.direction() {
                    if d {
                        chip(ui, p, tr!("beter"), p.good);
                    } else {
                        chip(ui, p, tr!("slechter"), p.warning);
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let a = &mut sh.devices.focus.aid;
                ui.toggle_value(&mut a.big, tr!("Groot"))
                    .on_hover_text(tr!("Alleen de grote cijfers, leesbaar van een afstand"));
            });
        });
        // bediening
        ui.horizontal_wrapped(|ui| {
            let running = sh.devices.focus.aid.running;
            if running {
                if danger(ui, p, tr!("Stop")).clicked() {
                    sh.aid_stop();
                }
            } else {
                let r = btn(ui, p, BtnKind::Primary, !seq && !af, tr!("Start"))
                    .on_disabled_hover_text(tr!(
                        "De camera is nu van de sequentie of de autofocus"
                    ));
                if r.clicked() {
                    sh.aid_start(&ctx);
                }
            }
            if canon {
                let a = &mut sh.devices.focus.aid;
                ui.add_enabled_ui(!running, |ui| {
                    ui.radio_value(&mut a.live_view, false, tr!("Opnames"));
                    ui.radio_value(&mut a.live_view, true, tr!("Live view"));
                });
            }
            let m = &mut sh.devices.focus.settings.manual;
            let mut changed = false;
            if !sh.devices.focus.aid.live_view {
                ui.label(RichText::new(tr!("Belichting")).color(p.muted));
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut m.exposure_s)
                            .range(0.001..=60.0)
                            .speed(0.05)
                            .suffix(" s"),
                    )
                    .changed();
            }
            ui.label(RichText::new(tr!("Uitsnede")).color(p.muted));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut m.crop_px)
                        .range(32..=600)
                        .speed(2.0)
                        .suffix(" px"),
                )
                .changed();
            let a = &mut sh.devices.focus.aid;
            // het vinkje niet in een te smalle rest proppen: dan liever een nieuwe regel
            if ui.available_size_before_wrap().x < 160.0 {
                ui.end_row();
            }
            if check(ui, p, &mut a.bahtinov, tr!("Bahtinov-masker")).changed() {
                let mut c = a.cfg();
                c.bahtinov = a.bahtinov;
                c.prev_normal = None;
            }
            if changed {
                let (e, crop) = (m.exposure_s, m.crop_px);
                let mut c = sh.devices.focus.aid.cfg();
                c.exposure_s = e;
                c.crop = crop.max(32);
                drop(c);
                sh.dev_save();
            }
        });
        if let Some(e) = sh.devices.focus.aid.error.clone() {
            notice(ui, p, NoticeKind::Error, &e, None);
        }
        let a = &sh.devices.focus.aid;
        if a.running && a.live_view && !sh.devices.canon.lv_on {
            notice(
                ui,
                p,
                NoticeKind::Warning,
                tr!("Zet live view aan in het Canon-paneel en zoom in op de ster (5× of 10×)."),
                None,
            );
        }
        if !a.running && a.last.is_none() {
            help_text(
                ui,
                p,
                tr!(
                    "Neemt korte opnames (alleen een uitsnede rond de ster als de camera dat kan) \
                     of gebruikt het live-viewbeeld van een Canon, en meet steeds de HFR van één \
                     ster. Draai aan de focuser tot het getal zo klein mogelijk is. Met een \
                     Bahtinov-masker: tot de middelste streep precies door het kruispunt gaat."
                ),
            );
            return;
        }
        ui.add_space(4.0);
        if sh.devices.focus.aid.big {
            big_view(ui, p, sh);
        } else {
            full_view(ui, p, sh, red);
        }
    });
}

/// Grote cijfers: HFR, beste, beter/slechter en het advies van het masker.
fn big_view(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let a = &sh.devices.focus.aid;
    let m = a.last.as_ref();
    let sign = sh.devices.focus.settings.manual.bahtinov_sign;
    let dir_col = match a.direction() {
        Some(true) => p.good,
        Some(false) => p.warning,
        None => p.ink,
    };
    ui.horizontal(|ui| {
        big_number(
            ui,
            p,
            tr!("HFR (px)"),
            f2(m.and_then(|m| m.hfr)),
            84.0,
            dir_col,
        );
        ui.add_space(24.0);
        big_number(ui, p, tr!("Beste"), f2(a.best), 48.0, p.good);
    });
    if let Some(b) = m.and_then(|m| m.bahtinov.as_ref()) {
        let t = bahtinov_text(b, sign).unwrap_or_else(|| b.message.clone());
        let col = match b
            .error_px
            .and_then(|e| bahtinov::advice(e, sign, BAHTINOV_TOL_PX))
        {
            Some(Turn::InFocus) => p.good,
            _ => p.ink,
        };
        ui.label(
            RichText::new(t)
                .size(40.0)
                .family(crate::theme::semibold())
                .color(col),
        );
    }
    match a.direction() {
        Some(true) => {
            ui.label(RichText::new(tr!("beter")).size(36.0).color(p.good));
        }
        Some(false) => {
            ui.label(RichText::new(tr!("slechter")).size(36.0).color(p.warning));
        }
        None => {}
    }
}

fn full_view(ui: &mut Ui, p: &Palette, sh: &mut Shared, red: bool) {
    let w = ui.available_width();
    let left_w = (w * 0.42).clamp(220.0, 360.0);
    // Smalle kolom (kleinste venster): beelden boven de getallen.
    if w < 560.0 {
        images(ui, p, sh, red, w.min(360.0));
        ui.add_space(8.0);
        numbers(ui, p, sh);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(left_w);
            images(ui, p, sh, red, left_w);
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            numbers(ui, p, sh);
        });
    });
}

/// Vergrote ster (met de strepen van het masker) en het overzicht om een ster te kiezen.
fn images(ui: &mut Ui, p: &Palette, sh: &mut Shared, red: bool, w: f32) {
    let a = &mut sh.devices.focus.aid;
    let bahtinov = a.bahtinov;
    if let Some(z) = a.last.as_ref().and_then(|m| m.zoom.as_ref()) {
        if a.zoom_tex.as_ref().is_none_or(|t| t.1 != red) {
            a.zoom_tex = Some((tex_of(ui, "scherp-ster", z, red, !bahtinov), red));
        }
    }
    let side = w.min(300.0);
    ui.label(
        RichText::new(tr!("Ster, vergroot"))
            .size(11.5)
            .color(p.muted),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, Color32::BLACK);
    if let (Some((tex, _)), Some(m)) = (&a.zoom_tex, a.last.as_ref()) {
        painter.image(
            tex.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if let (Some(b), Some(z)) = (&m.bahtinov, &m.zoom) {
            let k = side / z.w as f32;
            let to = |x: f64, y: f64| {
                rect.min
                    + vec2(
                        ((x - z.origin.0 + 0.5) as f32) * k,
                        ((y - z.origin.1 + 0.5) as f32) * k,
                    )
            };
            // alleen de buitenste stukken, zodat de strepen zelf bij de ster zichtbaar blijven
            let (near, far) = (0.3 * z.w as f64, 1.5 * z.w as f64);
            for (i, (ang, off)) in b.lines.iter().enumerate() {
                let ar = ang.to_radians();
                let (dx, dy) = (ar.cos(), ar.sin());
                let (nx, ny) = (-ar.sin(), ar.cos());
                let (cx, cy) = (b.centre.0 + off * nx, b.centre.1 + off * ny);
                let col = if i == 1 { p.warning } else { p.accent };
                for sgn in [-1.0, 1.0] {
                    painter.line_segment(
                        [
                            to(cx + sgn * dx * near, cy + sgn * dy * near),
                            to(cx + sgn * dx * far, cy + sgn * dy * far),
                        ],
                        Stroke::new(1.4, col.gamma_multiply(0.8)),
                    );
                }
            }
            if let Some((x, y)) = b.crossing {
                painter.circle_stroke(to(x, y), 5.0, Stroke::new(1.5, p.good));
            }
        }
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            tr!("Nog geen ster"),
            FontId::proportional(12.0),
            p.muted,
        );
    }
    ui.add_space(6.0);
    // overzicht: klik = deze ster
    if let Some(o) = a.overview.clone() {
        if a.overview_tex.as_ref().is_none_or(|t| t.1 != red) {
            a.overview_tex = Some((tex_of(ui, "scherp-overzicht", &o.img, red, false), red));
        }
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(tr!("Overzicht · klik op een ster"))
                    .size(11.5)
                    .color(p.muted),
            );
        });
        let k = w / o.img.w as f32;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, o.img.h as f32 * k), Sense::click());
        if let Some((tex, _)) = &a.overview_tex {
            ui.painter_at(rect).image(
                tex.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let to_src = |q: egui::Pos2| {
            (
                ((q.x - rect.left()) / rect.width()) as f64 * o.src.0,
                ((q.y - rect.top()) / rect.height()) as f64 * o.src.1,
            )
        };
        let star = a.cfg().star;
        if let Some((x, y)) = star {
            let q = rect.min
                + vec2(
                    (x / o.src.0) as f32 * rect.width(),
                    (y / o.src.1) as f32 * rect.height(),
                );
            ui.painter_at(rect)
                .circle_stroke(q, 7.0, Stroke::new(1.5, p.reticle));
        }
        if resp.clicked() {
            if let Some(q) = resp.interact_pointer_pos() {
                let mut c = a.cfg();
                c.star = Some(to_src(q));
                c.overview = false;
                c.prev_normal = None;
                drop(c);
                a.reset_trend();
            }
        }
        ui.horizontal(|ui| {
            if crate::widgets::compact(ui, tr!("Helderste ster")).clicked() {
                let mut c = a.cfg();
                c.star = None;
                c.overview = true;
                drop(c);
                a.reset_trend();
            }
            if !a.live_view && crate::widgets::compact(ui, tr!("Nieuw overzicht")).clicked() {
                a.cfg().overview = true;
            }
        });
    }
}

/// Cijfers, trend, profiel en het masker.
fn numbers(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let sign = sh.devices.focus.settings.manual.bahtinov_sign;
    let a = &sh.devices.focus.aid;
    let m = a.last.clone();
    let unit = if m.as_ref().is_some_and(|m| m.live_view) {
        tr!("zoekerpixels")
    } else {
        tr!("px")
    };
    let dir_col = match a.direction() {
        Some(true) => p.good,
        Some(false) => p.warning,
        None => p.ink,
    };
    let baht = m.as_ref().and_then(|m| m.bahtinov.clone());
    ui.horizontal(|ui| {
        if let Some(b) = &baht {
            let (label, value) = match (b.error_um, b.error_px) {
                (Some(u), _) => (tr!("Fout (µm)"), format!("{u:+.0}")),
                (None, Some(e)) => (tr!("Fout (px)"), format!("{e:+.2}")),
                _ => (tr!("Fout"), "–".to_string()),
            };
            big_number(ui, p, label, value, 44.0, p.ink);
            ui.add_space(14.0);
            big_number(
                ui,
                p,
                &format!("HFR ({unit})"),
                f2(m.as_ref().and_then(|m| m.hfr)),
                30.0,
                dir_col,
            );
        } else {
            big_number(
                ui,
                p,
                &format!("HFR ({unit})"),
                f2(m.as_ref().and_then(|m| m.hfr)),
                44.0,
                dir_col,
            );
            ui.add_space(14.0);
            big_number(
                ui,
                p,
                &format!("FWHM ({unit})"),
                f2(m.as_ref().and_then(|m| m.fwhm)),
                30.0,
                p.ink,
            );
            ui.add_space(14.0);
            big_number(ui, p, tr!("Beste"), f2(a.best), 30.0, p.good);
        }
    });
    let mut info = Vec::new();
    if let Some(m) = &m {
        if let (Some(f), Some(s)) = (m.fwhm, m.arcsec_px) {
            info.push(tr!("FWHM {a}″", a = format!("{:.1}", f * s)));
        }
        info.push(tr!("sterren in de uitsnede: {n}", n = m.stars));
        info.push(tr!("piek {a}", a = format!("{:.0}", m.peak)));
        if m.donut {
            info.push(tr!("donut: ver van scherp").to_string());
        }
    }
    info.push(tr!("{n} metingen", n = a.frames));
    ui.label(RichText::new(info.join(" · ")).size(12.0).color(p.muted));
    if let Some(m) = &m {
        if m.saturated && baht.is_none() {
            notice(ui, p, NoticeKind::Warning, tr!(
                    "De ster is verzadigd: de HFR klopt dan niet. Kortere belichting of een zwakkere ster."
                ), None);
        } else if m.peak < 0.25 * m.saturation && m.hfr.is_some() && baht.is_none() {
            ui.label(
                RichText::new(tr!("Zwakke ster: een langere belichting meet rustiger."))
                    .size(12.0)
                    .color(p.faint),
            );
        }
        if m.star.is_none() {
            notice(
                ui,
                p,
                NoticeKind::Warning,
                tr!("Geen ster gevonden: langer belichten of een andere ster kiezen."),
                None,
            );
        }
    }
    ui.add_space(4.0);
    let t = if baht.is_some() {
        tr!("Trend van de fout (groen: scherp)")
    } else {
        tr!("Trend (stippellijn: beste)")
    };
    ui.label(RichText::new(t).size(11.5).color(p.muted));
    trend_plot(ui, p, a, baht.is_some(), 92.0);
    if let Some(m) = &m {
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!("Doorsnede door de ster (horizontaal, verticaal)"))
                .size(11.5)
                .color(p.muted),
        );
        profile_plot(ui, p, &m.profile.0, &m.profile.1, 70.0);
    }
    // Bahtinov
    if let Some(b) = baht {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let (t, col) = match b.quality {
                BahtinovQuality::Good => (tr!("strepen gevonden"), p.good),
                BahtinovQuality::Weak => (tr!("strepen zwak"), p.warning),
                BahtinovQuality::NotFound => (tr!("geen strepen"), p.critical),
            };
            ui.label(RichText::new(tr!("Bahtinov")).strong().color(p.ink));
            chip(ui, p, t, col);
        });
        match bahtinov_text(&b, sign) {
            Some(t) => {
                let col = match b
                    .error_px
                    .and_then(|e| bahtinov::advice(e, sign, BAHTINOV_TOL_PX))
                {
                    Some(Turn::InFocus) => p.good,
                    _ => p.ink,
                };
                ui.label(
                    RichText::new(t)
                        .size(24.0)
                        .family(crate::theme::semibold())
                        .color(col),
                );
            }
            None => {
                ui.label(RichText::new(&b.message).size(12.0).color(p.muted));
            }
        }
        let calib = sh.devices.focus.aid.calib;
        ui.horizontal_wrapped(|ui| {
            match calib {
                Calib::Idle => {
                    let ok = sh.devices.focus.aid.mean_err().is_some();
                    if btn(ui, p, BtnKind::Normal, ok, tr!("IJken"))
                        .on_hover_text(tr!(
                            "Eén keer per opstelling: zo weet Nightgazer welke kant op je moet draaien"
                        ))
                        .clicked()
                    {
                        sh.aid_calibrate();
                    }
                    let t = match sign {
                        Some(_) => tr!("richting geijkt"),
                        None => tr!("richting nog niet geijkt"),
                    };
                    ui.label(RichText::new(t).size(12.0).color(p.muted));
                }
                Calib::Turning(..) => {
                    notice(ui, p, NoticeKind::Warning, tr!(
                            "Draai de focuser een klein stukje naar buiten (de buis langer) en klik dan op Klaar."
                        ), None);
                    if normal(ui, p, tr!("Klaar")).clicked() {
                        sh.aid_calibrate();
                    }
                    if crate::widgets::compact(ui, tr!("Annuleren")).clicked() {
                        sh.devices.focus.aid.calib = Calib::Idle;
                    }
                }
            }
        });
    }
}

// ───────────────────────────── autofocus ─────────────────────────────

/// Het stuk Autofocus in de focuserkaart: knop, fase en het laatste resultaat.
pub fn af_controls(ui: &mut Ui, p: &Palette, sh: &mut Shared, absolute: bool) {
    let ctx = ui.ctx().clone();
    let cam = sh.devices.connected(DeviceKind::Camera);
    let seq = sh.seq.running();
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if sh.devices.focus.af.running {
            if danger(ui, p, tr!("Autofocus stoppen")).clicked() {
                sh.af_stop();
            }
            let ph = sh
                .devices
                .focus
                .af
                .phase
                .map(|p| p.label())
                .unwrap_or_default();
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(RichText::new(ph).color(p.accent));
        } else {
            let why = if !absolute {
                Some(tr!("Deze focuser kent geen absolute stand"))
            } else if !cam {
                Some(tr!("Verbind eerst de camera"))
            } else if seq {
                Some(tr!("Er loopt een sequentie; die doet de autofocus zelf"))
            } else {
                None
            };
            let mut r = btn(ui, p, BtnKind::Primary, why.is_none(), tr!("Autofocus"));
            if let Some(w) = why {
                r = r.on_disabled_hover_text(w);
            }
            if r.clicked() {
                sh.af_start(&ctx);
            }
            if let Some(rep) = &sh.devices.focus.af.report {
                let col = if rep.success() { p.good } else { p.warning };
                ui.add(
                    egui::Label::new(RichText::new(rep.summary()).size(12.0).color(col)).truncate(),
                );
            }
        }
    });
}

/// De kaart Autofocus: V-curve, stappen, resultaat, geschiedenis en instellingen.
pub fn af_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let pos = sh
        .devices
        .snap
        .focuser
        .as_ref()
        .and_then(|f| f.status.as_ref())
        .map(|s| s.position);
    if sh.devices.focus.demo_scroll == Some(1) {
        ui.scroll_to_cursor_animation(Some(egui::Align::TOP), egui::style::ScrollAnimation::none());
    }
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            section(ui, p, tr!("AUTOFOCUS"));
            let af = &sh.devices.focus.af;
            if af.running {
                chip(ui, p, af.phase.map(|p| p.label()).unwrap_or_default(), p.accent);
            } else if let Some(r) = &af.report {
                let (t, c) = match &r.outcome {
                    AfOutcome::Success => (tr!("gelukt"), p.good),
                    AfOutcome::Failed(_) => (tr!("mislukt"), p.critical),
                    AfOutcome::Cancelled => (tr!("afgebroken"), p.warning),
                };
                chip(ui, p, t, c);
            }
        });
        // stappenbalk: waar de autofocus nu is (de huidige stap pulseert zolang hij loopt)
        let af = &sh.devices.focus.af;
        let done = af
            .report
            .as_ref()
            .is_some_and(|r| matches!(r.outcome, AfOutcome::Success));
        if af.running || done {
            let steps = [
                tr!("Grof zoeken"),
                tr!("V-curve meten"),
                tr!("Passen"),
                tr!("Naar de beste stand"),
                tr!("Controleren"),
            ];
            let active = if af.running {
                match af.phase {
                    Some(AfPhase::Sampling) => 1,
                    Some(AfPhase::Fitting) => 2,
                    Some(AfPhase::Moving | AfPhase::Restoring) => 3,
                    Some(AfPhase::Validating) => 4,
                    Some(AfPhase::Done) => steps.len(),
                    _ => 0,
                }
            } else {
                steps.len()
            };
            ui.add_space(6.0);
            stepper(ui, p, &steps, active, af.running);
            ui.add_space(6.0);
        }
        let af = &sh.devices.focus.af;
        let w = ui.available_width();
        let wide = w > 640.0;
        let pts: Vec<(i32, Option<f64>, bool)> = af
            .points
            .iter()
            .map(|q| (q.position, q.hfr, q.coarse))
            .collect();
        let curve = af.curve.clone();
        let show_curve = af.running || af.report.is_some();
        if show_curve {
            ui.horizontal_top(|ui| {
                let cw = if wide { w * 0.58 } else { w };
                ui.vertical(|ui| {
                    ui.set_width(cw);
                    vcurve_plot(ui, p, &pts, curve.as_ref(), pos, 200.0);
                    if let Some(f) = curve.as_ref().and_then(|c| c.chosen.as_ref()) {
                        ui.label(
                            RichText::new(tr!(
                                "{k}: minimum op {x}, HFR {y}, R² {r}",
                                k = f.kind.label(),
                                x = format!("{:.0}", f.best_x),
                                y = format!("{:.2}", f.min_y),
                                r = format!("{:.3}", f.r2)
                            ))
                            .size(12.0)
                            .color(p.muted),
                        );
                    } else if let Some(c) = curve.as_ref().filter(|c| !c.reason.is_empty()) {
                        notice(ui, p, NoticeKind::Warning, &c.reason, None);
                    }
                });
                if wide {
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        result_and_log(ui, p, &sh.devices.focus.af);
                    });
                }
            });
            if !wide {
                result_and_log(ui, p, &sh.devices.focus.af);
            }
        } else {
            help_text(ui, p, tr!(
                    "Klik bij de focuser op Autofocus. Nightgazer meet een V-curve (HFR tegen \
                     focusstand), past er een hyperbool door en zet de focuser in het minimum. \
                     De run komt in de geschiedenis, met de temperatuur: zo leert Nightgazer hoeveel \
                     de focus per graad verschuift."
                ));
        }
        ui.add_space(4.0);
        history_section(ui, p, sh);
        settings_section(ui, p, sh);
    });
}

fn result_and_log(ui: &mut Ui, p: &Palette, af: &AfUi) {
    if let Some(r) = &af.report {
        egui::Grid::new("af-result")
            .num_columns(2)
            .spacing([10.0, 3.0])
            .show(ui, |ui| {
                let kv = |ui: &mut Ui, k: &str, v: String| {
                    ui.label(RichText::new(k).size(12.0).color(p.muted));
                    ui.label(RichText::new(v).monospace().color(p.ink));
                    ui.end_row();
                };
                kv(
                    ui,
                    tr!("Focusstand"),
                    format!("{} → {}", r.start_position, r.final_position),
                );
                kv(
                    ui,
                    tr!("HFR voor, na"),
                    format!("{} → {}", f2(r.hfr_before), f2(r.hfr_after)),
                );
                kv(
                    ui,
                    "R²",
                    r.r2()
                        .map(|v| format!("{v:.3}"))
                        .unwrap_or_else(|| "–".into()),
                );
                kv(ui, tr!("Stap"), r.step.to_string());
                if let Some(t) = r.temperature_c {
                    kv(ui, tr!("Temperatuur"), format!("{t:.1} °C"));
                }
                if let Some(f) = &r.filter {
                    kv(ui, tr!("Filter"), f.clone());
                }
                kv(
                    ui,
                    tr!("Duur"),
                    format!("{} s", (r.finished - r.started).num_seconds()),
                );
            });
        if let AfOutcome::Failed(e) = &r.outcome {
            notice(ui, p, NoticeKind::Error, e, None);
        }
    }
    ui.add_space(4.0);
    ui.label(RichText::new(tr!("Stappen")).size(11.5).color(p.muted));
    egui::ScrollArea::vertical()
        .id_salt("af-log")
        .max_height(110.0)
        .stick_to_bottom(true)
        .show(ui, |ui| {
            for l in &af.log {
                ui.label(RichText::new(l).size(11.5).monospace().color(p.ink));
            }
        });
}

fn history_section(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let af = &mut sh.devices.focus.af;
    let n = af.history.runs.len();
    let slope = af.history.slope();
    let r = egui::CollapsingHeader::new(RichText::new(tr!("Geschiedenis ({n})", n = n)).size(12.5))
        .id_salt("af-historie")
        .open(Some(af.history_open))
        .show(ui, |ui| {
            let w = ui.available_width();
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((w * 0.55).max(260.0).min(w));
                    {
                        {
                            egui::Grid::new("af-historie-grid")
                                .striped(true)
                                .spacing([10.0, 3.0])
                                .show(ui, |ui| {
                                    for h in [
                                        tr!("Tijd"),
                                        tr!("Temp."),
                                        tr!("Focusstand"),
                                        "HFR",
                                        "R²",
                                        "",
                                    ] {
                                        ui.label(RichText::new(h).size(11.5).color(p.muted));
                                    }
                                    ui.end_row();
                                    for e in af.history.runs.iter().rev().take(8) {
                                        let c = if e.success { p.ink } else { p.faint };
                                        let t = e
                                            .time
                                            .with_timezone(&chrono::Local)
                                            .format("%d-%m %H:%M")
                                            .to_string();
                                        ui.label(RichText::new(t).monospace().size(11.5).color(c));
                                        ui.label(
                                            RichText::new(
                                                e.temperature_c
                                                    .map(|t| format!("{t:.1}°"))
                                                    .unwrap_or_else(|| "–".into()),
                                            )
                                            .monospace()
                                            .size(11.5)
                                            .color(c),
                                        );
                                        ui.label(
                                            RichText::new(e.position.to_string())
                                                .monospace()
                                                .size(11.5)
                                                .color(c),
                                        );
                                        ui.label(
                                            RichText::new(f2(e.hfr))
                                                .monospace()
                                                .size(11.5)
                                                .color(c),
                                        );
                                        ui.label(
                                            RichText::new(
                                                e.r2.map(|v| format!("{v:.3}"))
                                                    .unwrap_or_else(|| "–".into()),
                                            )
                                            .monospace()
                                            .size(11.5)
                                            .color(c),
                                        );
                                        ui.label(
                                            RichText::new(if e.success {
                                                ""
                                            } else {
                                                tr!("mislukt")
                                            })
                                            .size(11.5)
                                            .color(p.warning),
                                        );
                                        ui.end_row();
                                    }
                                });
                        }
                    }
                    if n > 8 {
                        ui.label(
                            RichText::new(tr!(
                                "de nieuwste 8 van {n}; alles staat in scherpstellen-historie.json",
                                n = n
                            ))
                            .size(11.5)
                            .color(p.faint),
                        );
                    }
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(tr!("Stand tegen temperatuur"))
                            .size(11.5)
                            .color(p.muted),
                    );
                    temp_plot(ui, p, &af.history.runs, slope, 150.0);
                    let t = match slope {
                        Some(s) => tr!(
                            "{a} stappen per °C (uit {n} runs over {b} °C, spreiding {c})",
                            a = format!("{:+.1}", s.steps_per_c),
                            n = s.n,
                            b = format!("{:.1}", s.span_c),
                            c = format!("{:.0}", s.scatter)
                        ),
                        None => {
                            tr!("Nog geen helling: minstens 3 geslaagde runs over 1,5 °C nodig")
                                .to_string()
                        }
                    };
                    ui.label(RichText::new(t).size(12.0).color(p.muted));
                });
            });
        });
    if r.header_response.clicked() {
        af.history_open = !af.history_open;
    }
}

fn settings_section(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let open = sh.devices.focus.af.settings_open;
    let mut changed = false;
    let r = egui::CollapsingHeader::new(RichText::new(tr!("Instellingen")).size(12.5))
        .id_salt("af-instellingen")
        .open(Some(open))
        .show(ui, |ui| {
            let s = &mut sh.devices.focus.settings;
            egui::Grid::new("af-inst-grid")
                .num_columns(2)
                .spacing([10.0, 5.0])
                .show(ui, |ui| {
                    ui.label(tr!("Belichting"));
                    ui.horizontal(|ui| {
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.exposure_s)
                                    .range(0.1..=120.0)
                                    .speed(0.1)
                                    .suffix(" s"),
                            )
                            .changed();
                        ui.label(tr!("binning"));
                        changed |= ui
                            .add(egui::DragValue::new(&mut s.bin).range(1..=4))
                            .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Punten"));
                    ui.horizontal(|ui| {
                        changed |= ui
                            .add(egui::DragValue::new(&mut s.points).range(5..=21))
                            .changed();
                        ui.label(tr!("opnames per punt"));
                        changed |= ui
                            .add(egui::DragValue::new(&mut s.exposures_per_point).range(1..=5))
                            .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Stapgrootte"));
                    ui.horizontal(|ui| {
                        let mut auto = s.step.is_none();
                        if check(ui, p, &mut auto, tr!("uit de kritieke focuszone")).changed() {
                            s.step = (!auto).then_some(100);
                            changed = true;
                        }
                        match s.step.as_mut() {
                            Some(v) => {
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(v)
                                            .range(1..=100_000)
                                            .suffix(tr!(" stappen")),
                                    )
                                    .changed();
                            }
                            None => {
                                ui.label(tr!("×"));
                                changed |= ui
                                    .add(
                                        egui::DragValue::new(&mut s.step_factor)
                                            .range(0.25..=5.0)
                                            .speed(0.05),
                                    )
                                    .changed();
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(tr!("µm per stap"));
                    ui.horizontal(|ui| {
                        let mut own = s.microns_per_step.is_some();
                        if check(ui, p, &mut own, tr!("eigen waarde")).changed() {
                            s.microns_per_step = own.then_some(1.0);
                            changed = true;
                        }
                        if let Some(v) = s.microns_per_step.as_mut() {
                            changed |= ui
                                .add(
                                    egui::DragValue::new(v)
                                        .range(0.01..=100.0)
                                        .speed(0.01)
                                        .suffix(" µm"),
                                )
                                .changed();
                        } else {
                            ui.label(
                                RichText::new(tr!("wat de focuser meldt"))
                                    .size(12.0)
                                    .color(p.muted),
                            );
                        }
                    });
                    ui.end_row();
                    ui.label(tr!("Speling"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("af-speling")
                            .width(140.0)
                            .selected_text(s.backlash.method.label())
                            .show_ui(ui, |ui| {
                                for m in BacklashMethod::ALL {
                                    changed |= ui
                                        .selectable_value(&mut s.backlash.method, m, m.label())
                                        .changed();
                                }
                            });
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.backlash.steps)
                                    .range(0..=10_000)
                                    .suffix(tr!(" stappen")),
                            )
                            .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Eindigen"));
                    egui::ComboBox::from_id_salt("af-naderen")
                        .width(140.0)
                        .selected_text(s.approach.label())
                        .show_ui(ui, |ui| {
                            for a in [Approach::Outward, Approach::Inward] {
                                changed |=
                                    ui.selectable_value(&mut s.approach, a, a.label()).changed();
                            }
                        });
                    ui.end_row();
                    ui.label(tr!("Passing"));
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("af-passing")
                            .width(140.0)
                            .selected_text(s.fit.label())
                            .show_ui(ui, |ui| {
                                for m in FitMethod::ALL {
                                    changed |=
                                        ui.selectable_value(&mut s.fit, m, m.label()).changed();
                                }
                            });
                        ui.label(tr!("min. R²"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.min_r2)
                                    .range(0.3..=0.999)
                                    .speed(0.005),
                            )
                            .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Sterren"));
                    ui.horizontal(|ui| {
                        ui.label(tr!("minstens"));
                        changed |= ui
                            .add(egui::DragValue::new(&mut s.min_stars).range(1..=50))
                            .changed();
                        ui.label(tr!("deelbeeld"));
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.region_pct)
                                    .range(10..=100)
                                    .suffix(" %"),
                            )
                            .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Controle"));
                    ui.horizontal(|ui| {
                        changed |=
                            check(ui, p, &mut s.validate, tr!("na afloop; slechter dan")).changed();
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.worse_tolerance_pct)
                                    .range(0.0..=100.0)
                                    .suffix(" %"),
                            )
                            .changed();
                        ui.label(tr!("→ terug"));
                    });
                    ui.end_row();
                    ui.label(tr!("Grof zoeken"));
                    ui.horizontal(|ui| {
                        changed |= check(
                            ui,
                            p,
                            &mut s.coarse,
                            tr!("als er bij het begin geen of alleen donutsterren zijn"),
                        )
                        .changed();
                    });
                    ui.end_row();
                    ui.label(tr!("Temperatuur"));
                    ui.horizontal(|ui| {
                        changed |= check(
                            ui,
                            p,
                            &mut s.temp_comp.enabled,
                            tr!("bijstellen tijdens een sequentie, vanaf"),
                        )
                        .changed();
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut s.temp_comp.threshold_c)
                                    .range(0.1..=10.0)
                                    .speed(0.1)
                                    .suffix(" °C"),
                            )
                            .changed();
                    });
                    ui.end_row();
                    ui.label("");
                    ui.horizontal(|ui| {
                        let mut own = s.temp_comp.slope.is_some();
                        if check(ui, p, &mut own, tr!("eigen helling")).changed() {
                            s.temp_comp.slope = own.then_some(0.0);
                            changed = true;
                        }
                        if let Some(v) = s.temp_comp.slope.as_mut() {
                            changed |= ui
                                .add(
                                    egui::DragValue::new(v)
                                        .range(-10_000.0..=10_000.0)
                                        .speed(0.5)
                                        .suffix(tr!(" stappen/°C")),
                                )
                                .changed();
                        } else {
                            ui.label(
                                RichText::new(tr!("geleerd uit de geschiedenis"))
                                    .size(12.0)
                                    .color(p.muted),
                            );
                        }
                    });
                    ui.end_row();
                });
        });
    if r.header_response.clicked() {
        sh.devices.focus.af.settings_open = !open;
    }
    if changed {
        sh.dev_save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_devices::focus::synth::{self, SynthStar};

    fn cfg(bahtinov: bool) -> AidCfg {
        AidCfg {
            star: None,
            overview: false,
            bahtinov,
            exposure_s: 1.0,
            crop: 64,
            angle_deg: 20.0,
            prev_normal: None,
            gain: None,
        }
    }

    #[test]
    fn crop_measures_the_star_near_the_hint() {
        // σ = 2 px: HFR = σ·√(π/2) ≈ 2,51 px
        let stars = [
            SynthStar::gauss(40.3, 37.6, 60_000.0, 2.0),
            SynthStar::gauss(12.0, 14.0, 20_000.0, 2.0),
        ];
        let data = synth::render(80, 80, &stars, 1000.0, 8.0, 3);
        let mut p = Plane::new(80, 80, data, 60_000.0);
        p.origin = (500.0, 300.0);
        let m = analyse_crop(
            &p,
            Some((40.0, 38.0)),
            &cfg(false),
            Some((6.0, 700.0, 150.0)),
        );
        let (x, y) = m.star.expect("ster");
        assert!(
            (x - 540.3).abs() < 0.3 && (y - 337.6).abs() < 0.3,
            "{x} {y}"
        );
        let h = m.hfr.expect("hfr");
        assert!((h - 2.51).abs() < 0.25, "{h}");
        assert!(m.fwhm.is_some() && !m.saturated && !m.donut);
        assert!(m.zoom.is_some());
        assert_eq!(m.profile.0.len(), m.profile.1.len());
        assert!(m.arcsec_px.is_some_and(|a| (a - 1.768).abs() < 0.01));
    }

    #[test]
    fn live_view_frame_finds_the_brightest_unsaturated_star() {
        // de helderste (rechtsonder) is verzadigd (> 255): de hulp neemt de volgende
        let stars = [
            SynthStar::gauss(170.0, 130.0, 9_000.0, 1.6),
            SynthStar::gauss(120.0, 90.0, 3_000.0, 1.6),
            SynthStar::gauss(50.0, 40.0, 1_500.0, 1.6),
        ];
        let data = synth::render(200, 160, &stars, 20.0, 2.0, 5);
        let px: Vec<Color32> = data
            .iter()
            .map(|v| {
                let g = v.clamp(0.0, 255.0) as u8;
                Color32::from_rgb(g, g, g)
            })
            .collect();
        let img = ColorImage::new([200, 160], px);
        let m = analyse_live(&img, &cfg(false));
        assert!(m.live_view);
        let (x, y) = m.star.expect("ster");
        assert!((x - 120.0).abs() < 1.0 && (y - 90.0).abs() < 1.0, "{x} {y}");
        assert!(m.overview.is_some());
        assert!(m.arcsec_px.is_none());
    }

    #[test]
    fn better_or_worse_needs_a_clear_change() {
        let mut a = AidUi::default();
        assert_eq!(a.direction(), None);
        for h in [3.0, 3.0, 3.0, 2.5] {
            a.trend.push_back((0.0, Some(h), None));
        }
        assert_eq!(a.direction(), Some(true));
        a.trend.push_back((0.0, Some(3.2), None));
        assert_eq!(a.direction(), Some(false));
        a.trend.push_back((0.0, Some(2.94), None));
        a.trend.push_back((0.0, Some(2.94), None));
        a.trend.push_back((0.0, Some(2.95), None));
        assert_eq!(a.direction(), None);
    }

    #[test]
    fn bahtinov_text_shows_microns_and_advice() {
        let mut b = BahtView {
            quality: BahtinovQuality::Good,
            error_px: Some(1.2),
            error_um: Some(75.4),
            lines: Vec::new(),
            centre: (0.0, 0.0),
            crossing: None,
            message: String::new(),
        };
        let t = bahtinov_text(&b, None).unwrap();
        assert!(t.starts_with("+75 µm") && !t.contains('·'), "{t}");
        let t = bahtinov_text(&b, Some(-1)).unwrap();
        assert!(t.ends_with(Turn::Inward.label()), "{t}");
        b.error_um = None;
        b.error_px = Some(-0.05);
        let t = bahtinov_text(&b, None).unwrap();
        assert!(
            t.starts_with("-0.05 px") && t.ends_with(Turn::InFocus.label()),
            "{t}"
        );
        b.error_px = None;
        assert!(bahtinov_text(&b, Some(1)).is_none());
    }
}
