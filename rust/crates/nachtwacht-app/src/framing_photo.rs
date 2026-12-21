//! Hemelfoto onder de kadreerkaart: DSS2 in kleur uit HiPS-tegels (zie
//! `nachtwacht_solve::hips`). Het beeld wordt in een werkthread opgebouwd uit de tegels die
//! al op schijf staan (meteen, ook zonder internet), daarna worden ontbrekende tegels
//! opgehaald en wordt het beeld steeds scherper. Tijdens slepen en zoomen schuift en schaalt
//! het vorige beeld mee tot het nieuwe klaar is.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, vec2, Color32, Pos2, Rect};
use nachtwacht_i18n::tr;
use nachtwacht_solve::framing::View;
use nachtwacht_solve::hips::{self, Rendered, TileCache, DSS2_COLOR};

/// Grootste beeld dat we per keer opbouwen (pixels); daarboven grovere beeldpixels.
const MAX_PIXELS: f64 = 2_400_000.0;
/// Even wachten na de laatste beweging voor een nieuw beeld wordt opgebouwd.
const SETTLE: Duration = Duration::from_millis(140);
/// Tegels per ronde ophalen voor het beeld opnieuw wordt opgebouwd.
const CHUNK: usize = 12;
/// Geschatte grootte van een tegel op schijf (voor de melding bij vooraf ophalen).
const TILE_KB: usize = 45;

enum Msg {
    Image {
        gen: u64,
        view: View,
        scale: f64,
        r: Rendered,
        left: usize,
    },
    Offline {
        gen: u64,
        msg: String,
    },
    Done {
        gen: u64,
    },
    PrefetchProgress(usize, usize),
    PrefetchDone(usize, Option<String>),
    SkyPlanned {
        missing: usize,
        total: usize,
    },
    SkyProgress(usize, usize),
    SkyDone {
        fetched: usize,
        err: Option<String>,
        cancelled: bool,
    },
    Disk(u64),
}

struct Shown {
    tex: egui::TextureHandle,
    view: View,
    size: [usize; 2],
    scale: f64,
}

pub struct PhotoState {
    pub enabled: bool,
    pub online: bool,
    /// Helderheid van de foto (0,2–1).
    pub dim: f32,
    cache: Arc<TileCache>,
    shown: Option<Shown>,
    /// Waarvoor het laatst een beeld gevraagd is: view, breedte, hoogte, schaal.
    asked: Option<(View, usize, usize, f64)>,
    last_view: Option<(View, Instant)>,
    gen: u64,
    cancel: Arc<AtomicBool>,
    pub busy: bool,
    /// Tegels die voor het huidige beeld nog opgehaald worden.
    pub left: usize,
    pub order: u8,
    pub offline: Option<String>,
    prefetch_cancel: Option<Arc<AtomicBool>>,
    pub prefetch_progress: Option<(usize, usize)>,
    pub prefetch_msg: Option<(String, bool)>,
    pub disk: Option<u64>,
    /// Download van de hele hemel: orde, stopknop, voortgang en melding.
    pub sky_order: Option<u8>,
    sky_cancel: Option<Arc<AtomicBool>>,
    pub sky_planning: bool,
    /// (gedaan, te doen, totaal aantal tegels in het plan, begonnen)
    pub sky_progress: Option<(usize, usize, usize, Instant)>,
    pub sky_msg: Option<(String, bool)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
}

impl Default for PhotoState {
    fn default() -> Self {
        let (tx, rx) = channel();
        let root = std::env::var_os("NACHTWACHT_HIPS_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(TileCache::default_root);
        Self {
            enabled: true,
            online: true,
            dim: 0.9,
            cache: Arc::new(TileCache::new(DSS2_COLOR, &root)),
            shown: None,
            asked: None,
            last_view: None,
            gen: 0,
            cancel: Arc::new(AtomicBool::new(false)),
            busy: false,
            left: 0,
            order: hips::MIN_ORDER,
            offline: None,
            prefetch_cancel: None,
            prefetch_progress: None,
            prefetch_msg: None,
            disk: None,
            sky_order: None,
            sky_cancel: None,
            sky_planning: false,
            sky_progress: None,
            sky_msg: None,
            tx,
            rx,
        }
    }
}

impl PhotoState {
    pub fn credit(&self) -> &'static str {
        self.cache.survey().credit
    }

    pub fn has_image(&self) -> bool {
        self.shown.is_some()
    }

    /// Alles opnieuw opbouwen (bijvoorbeeld na aanzetten of na de cache wissen).
    pub fn reset(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.shown = None;
        self.asked = None;
        self.busy = false;
        self.left = 0;
        self.offline = None;
    }

    /// Berichten van de werkthreads verwerken en zo nodig een nieuw beeld aanvragen.
    /// `size` is de kaartgrootte in punten.
    pub fn tick(&mut self, ctx: &egui::Context, view: &View, size: egui::Vec2) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Image {
                    gen,
                    view,
                    scale,
                    r,
                    left,
                } => {
                    if gen != self.gen {
                        continue;
                    }
                    self.order = r.order;
                    self.left = left;
                    let img =
                        egui::ColorImage::from_rgba_unmultiplied([r.width, r.height], &r.rgba);
                    let opts = egui::TextureOptions::LINEAR;
                    match &mut self.shown {
                        Some(s) if s.size == [r.width, r.height] => {
                            s.tex.set(img, opts);
                            s.view = view;
                            s.scale = scale;
                        }
                        _ => {
                            self.shown = Some(Shown {
                                tex: ctx.load_texture("hemelfoto", img, opts),
                                view,
                                size: [r.width, r.height],
                                scale,
                            });
                        }
                    }
                }
                Msg::Offline { gen, msg } => {
                    if gen == self.gen {
                        self.offline = Some(msg);
                    }
                }
                Msg::Done { gen } => {
                    if gen == self.gen {
                        self.busy = false;
                        self.left = 0;
                    }
                }
                Msg::PrefetchProgress(d, t) => self.prefetch_progress = Some((d, t)),
                Msg::PrefetchDone(n, err) => {
                    self.prefetch_cancel = None;
                    self.prefetch_progress = None;
                    self.prefetch_msg = Some(match err {
                        Some(e) => (
                            tr!(
                                "Niet gelukt, geen verbinding met de tegelservers ({e}).",
                                e = e
                            ),
                            true,
                        ),
                        None => (
                            tr!(
                                "Klaar: {n} tegels bewaard. Dit doel werkt nu ook zonder internet.",
                                n = n
                            ),
                            false,
                        ),
                    });
                    self.refresh_disk();
                    // het beeld kan nu scherper
                    self.asked = None;
                }
                Msg::SkyPlanned { missing, total } => {
                    self.sky_planning = false;
                    self.sky_progress = Some((0, missing, total, Instant::now()));
                }
                Msg::SkyProgress(d, t) => {
                    if let Some(p) = &mut self.sky_progress {
                        p.0 = d;
                        p.1 = t;
                    }
                }
                Msg::SkyDone {
                    fetched,
                    err,
                    cancelled,
                } => {
                    let total = self.sky_progress.map(|p| p.2).unwrap_or(0);
                    self.sky_cancel = None;
                    self.sky_planning = false;
                    self.sky_progress = None;
                    self.sky_msg = Some(if cancelled {
                        (
                            tr!("Gestopt na {n} tegels. Klik nog eens om verder te gaan; wat er al is, blijft.", n = fetched),
                            false,
                        )
                    } else if let Some(e) = err {
                        (
                            tr!("Onderbroken: geen verbinding met de tegelservers ({e}). Gaat bij de volgende start vanzelf verder.", e = e),
                            true,
                        )
                    } else {
                        (
                            tr!("Klaar: de hele hemel staat op deze computer ({n} tegels). Kadreren werkt nu overal zonder internet.", n = total),
                            false,
                        )
                    });
                    self.refresh_disk();
                    self.asked = None;
                }
                Msg::Disk(b) => self.disk = Some(b),
            }
        }
        if !self.enabled || size.x < 8.0 || size.y < 8.0 {
            return;
        }
        let now = Instant::now();
        match self.last_view {
            Some((v, _)) if v == *view => {}
            _ => self.last_view = Some((*view, now)),
        }
        let settled = self
            .last_view
            .is_some_and(|(_, t)| now.duration_since(t) >= SETTLE);
        // beeldpixels: scherp op het scherm, maar begrensd
        let ppp = ctx.pixels_per_point() as f64;
        let mut scale = 1.0 / ppp;
        let px = (size.x as f64 / scale) * (size.y as f64 / scale);
        if px > MAX_PIXELS {
            scale *= (px / MAX_PIXELS).sqrt();
        }
        let (w, h) = (
            (size.x as f64 / scale).round() as usize,
            (size.y as f64 / scale).round() as usize,
        );
        let want = (*view, w, h, scale);
        if self.asked == Some(want) {
            return;
        }
        if !settled && self.shown.is_some() {
            // nog in beweging: het oude beeld schuift mee; straks opnieuw kijken
            ctx.request_repaint_after(SETTLE);
            return;
        }
        self.asked = Some(want);
        self.start(ctx, want);
    }

    fn start(&mut self, ctx: &egui::Context, (view, w, h, scale): (View, usize, usize, f64)) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = cancel.clone();
        self.gen += 1;
        self.busy = true;
        self.offline = None;
        let gen = self.gen;
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let online = self.online && std::env::var_os("NACHTWACHT_OFFLINE").is_none();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let send = |r: Rendered, left: usize| {
                let _ = tx.send(Msg::Image {
                    gen,
                    view,
                    scale,
                    r,
                    left,
                });
                ctx.request_repaint();
            };
            let Some(r) = hips::render(&cache, &view, w, h, scale, &cancel) else {
                return;
            };
            let mut missing = r.missing.clone();
            send(r, if online { missing.len() } else { 0 });
            if online {
                while !missing.is_empty() && !cancel.load(Ordering::Relaxed) {
                    let n = missing.len().min(CHUNK);
                    let chunk: Vec<_> = missing.drain(..n).collect();
                    let (got, err) = hips::fetch_many(&cache, &chunk, 6, &cancel, &|_, _| {});
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some(e) = err {
                        let _ = tx.send(Msg::Offline { gen, msg: e });
                        break;
                    }
                    if got > 0 || missing.is_empty() {
                        let Some(r) = hips::render(&cache, &view, w, h, scale, &cancel) else {
                            return;
                        };
                        send(r, missing.len());
                    }
                }
            }
            let _ = tx.send(Msg::Done { gen });
            ctx.request_repaint();
        });
    }

    /// De foto tekenen; de kaart staat in `rect` met het kaartmidden op `c`.
    pub fn draw(&self, painter: &egui::Painter, c: Pos2, view: &View, red: bool) {
        if !self.enabled {
            return;
        }
        let Some(s) = &self.shown else { return };
        let Some((ox, oy)) = view.to_screen(s.view.ra_deg, s.view.dec_deg) else {
            return;
        };
        if s.view.flipped != view.flipped {
            return;
        }
        let ratio = (view.px_per_deg / s.view.px_per_deg) as f32;
        let size = vec2(s.size[0] as f32, s.size[1] as f32) * s.scale as f32 * ratio;
        let rect = Rect::from_center_size(c + vec2(ox as f32, oy as f32), size);
        let d = (self.dim.clamp(0.1, 1.0) * 255.0) as u8;
        let tint = if red {
            // rode modus: alleen het rode kanaal, iets gedempt
            Color32::from_rgb((d as f32 * 0.8) as u8, 0, 0)
        } else {
            Color32::from_gray(d)
        };
        painter.image(
            s.tex.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            tint,
        );
    }

    /// Korte status voor in de kaart.
    pub fn status(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        if self.offline.is_some() {
            return Some(tr!("Hemelfoto: geen internet, alleen wat al bewaard is").to_string());
        }
        if !self.online && self.busy {
            return None;
        }
        if self.left > 0 {
            return Some(tr!(
                "Hemelfoto scherper maken… nog {n} tegels",
                n = self.left
            ));
        }
        None
    }

    /// Tegels voor een doel vooraf ophalen (cirkel met straal `radius_deg`, tot zo diep dat
    /// je nog `zoom` keer verder kunt inzoomen dan de passende kaart).
    pub fn prefetch(
        &mut self,
        ctx: &egui::Context,
        ra: f64,
        dec: f64,
        radius_deg: f64,
        deg_per_px: f64,
    ) {
        if self.prefetch_cancel.is_some() {
            return;
        }
        let order = hips::order_for(deg_per_px, self.cache.survey());
        let plan = hips::prefetch_plan(&self.cache, ra, dec, radius_deg, order);
        if plan.is_empty() {
            self.prefetch_msg = Some((
                tr!("Alles voor dit doel staat al op schijf.").to_string(),
                false,
            ));
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.prefetch_cancel = Some(cancel.clone());
        self.prefetch_progress = Some((0, plan.len()));
        self.prefetch_msg = None;
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let ctx = ctx.clone();
        let last = Arc::new(Mutex::new(Instant::now()));
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let ctx2 = ctx.clone();
            let progress = move |d: usize, t: usize| {
                let mut l = last.lock().unwrap();
                if d == t || l.elapsed() > Duration::from_millis(150) {
                    *l = Instant::now();
                    let _ = tx2.send(Msg::PrefetchProgress(d, t));
                    ctx2.request_repaint();
                }
            };
            let (n, err) = hips::fetch_many(&cache, &plan, 6, &cancel, &progress);
            let _ = tx.send(Msg::PrefetchDone(n, err));
            ctx.request_repaint();
        });
    }

    /// Hoeveel tegels en megabytes vooraf ophalen zou kosten.
    pub fn prefetch_estimate(
        &self,
        ra: f64,
        dec: f64,
        radius_deg: f64,
        deg_per_px: f64,
    ) -> (usize, usize) {
        let order = hips::order_for(deg_per_px, self.cache.survey());
        let n = hips::prefetch_plan(&self.cache, ra, dec, radius_deg, order).len();
        (n, (n * TILE_KB).div_ceil(1024))
    }

    /// De hele hemel tot en met orde `order` ophalen, op de achtergrond, alleen het deel dat
    /// vanaf breedte `lat` op kan komen. Slaat over wat al op schijf staat, dus na stoppen of
    /// een herstart gaat hij verder waar hij was.
    pub fn download_sky(&mut self, ctx: &egui::Context, order: u8, lat: Option<f64>) {
        if self.sky_cancel.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.sky_cancel = Some(cancel.clone());
        self.sky_order = Some(order);
        self.sky_planning = true;
        self.sky_progress = None;
        self.sky_msg = None;
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let (plan, total) = hips::allsky_plan(&cache, order, lat);
            let _ = tx.send(Msg::SkyPlanned {
                missing: plan.len(),
                total,
            });
            ctx.request_repaint();
            let last = Mutex::new(Instant::now());
            let tx2 = tx.clone();
            let ctx2 = ctx.clone();
            let progress = move |d: usize, t: usize| {
                let mut l = last.lock().unwrap();
                if d == t || l.elapsed() > Duration::from_millis(400) {
                    *l = Instant::now();
                    let _ = tx2.send(Msg::SkyProgress(d, t));
                    ctx2.request_repaint();
                }
            };
            let (fetched, err) = if plan.is_empty() {
                (0, None)
            } else {
                hips::fetch_many(&cache, &plan, 8, &cancel, &progress)
            };
            let _ = tx.send(Msg::SkyDone {
                fetched,
                err,
                cancelled: cancel.load(Ordering::Relaxed),
            });
            ctx.request_repaint();
        });
    }

    pub fn sky_downloading(&self) -> bool {
        self.sky_cancel.is_some()
    }

    pub fn stop_sky(&mut self) {
        if let Some(c) = &self.sky_cancel {
            c.store(true, Ordering::Relaxed);
        }
    }

    pub fn prefetching(&self) -> bool {
        self.prefetch_cancel.is_some()
    }

    pub fn stop_prefetch(&mut self) {
        if let Some(c) = &self.prefetch_cancel {
            c.store(true, Ordering::Relaxed);
        }
    }

    /// Grootte van de cache op schijf opnieuw meten (in een werkthread).
    pub fn refresh_disk(&self) {
        let tx = self.tx.clone();
        let cache = self.cache.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Disk(cache.disk_bytes()));
        });
    }

    pub fn clear_cache(&mut self) -> std::io::Result<()> {
        self.stop_prefetch();
        self.stop_sky();
        let r = self.cache.clear();
        self.disk = Some(0);
        self.reset();
        r
    }

    pub fn cache_dir(&self) -> std::path::PathBuf {
        self.cache.dir().to_path_buf()
    }
}
