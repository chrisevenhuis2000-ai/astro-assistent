//! Hemelfoto onder de kadreerkaart: DSS2 in kleur uit HiPS-tegels (zie
//! `nachtwacht_solve::hips`). Elke HEALPix-tegel is een eigen textuur die als een gebogen net
//! van driehoekjes op zijn echte plek aan de hemel wordt getekend, net als in Aladin en
//! Stellarium. Slepen en zoomen tekent dus alleen opnieuw: de foto zit vast aan de hemel en
//! niets verspringt. Ontbreekt een tegel nog, dan wordt dat stuk getekend met een grovere
//! tegel die er al wel is; werkthreads halen ontbrekende tegels van schijf of internet.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, pos2, Color32, Pos2};
use nachtwacht_i18n::tr;
use nachtwacht_solve::framing::View;
use nachtwacht_solve::hips::{self, Tile, TileCache, TileKey, DSS2_COLOR};

/// Geschatte grootte van een tegel op schijf (voor de melding bij vooraf ophalen).
const TILE_KB: usize = 45;
/// Zoveel tegeltexturen houden we vast (een tegel is 1 MB op de grafische kaart).
const MAX_TEXTURES: usize = 220;
/// Zoveel nieuwe texturen per beeld naar de grafische kaart (houdt slepen vloeiend).
const UPLOADS_PER_FRAME: usize = 10;
/// Werkthreads die tegels laden of ophalen.
const LOADERS: usize = 6;
/// Meer cellen dan dit in beeld: een orde grover tekenen.
const MAX_CELLS: usize = 260;

enum Msg {
    Loaded(TileKey, Arc<Tile>),
    Missing(TileKey),
    Offline(String),
    Online,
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

/// Wachtrij voor de laders: wat nu in beeld nodig is, het belangrijkste eerst. Wordt elk beeld
/// vervangen, dus tegels voor een stuk hemel waar je al weg bent, worden niet meer geladen.
#[derive(Default)]
struct Queue {
    want: VecDeque<(TileKey, bool)>,
    busy: HashSet<TileKey>,
}

pub struct PhotoState {
    pub enabled: bool,
    pub online: bool,
    /// Helderheid van de foto (0,2–1).
    pub dim: f32,
    cache: Arc<TileCache>,
    textures: HashMap<TileKey, (egui::TextureHandle, u64)>,
    uploads: VecDeque<(TileKey, Arc<Tile>)>,
    /// Tegels die niet bestaan (buiten de survey) of nu niet te krijgen zijn.
    missing: HashSet<TileKey>,
    queue: Arc<(Mutex<Queue>, std::sync::Condvar)>,
    loaders_started: bool,
    frame_no: u64,
    /// Orde en cellen van het laatste beeld.
    order: u8,
    cells: Vec<u64>,
    /// Tegels van die orde die nog geladen of opgehaald worden.
    pub left: usize,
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
    online_flag: Arc<AtomicBool>,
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
            textures: HashMap::new(),
            uploads: VecDeque::new(),
            missing: HashSet::new(),
            queue: Arc::new((Mutex::new(Queue::default()), std::sync::Condvar::new())),
            loaders_started: false,
            frame_no: 0,
            order: hips::MIN_ORDER,
            cells: Vec::new(),
            left: 0,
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
            online_flag: Arc::new(AtomicBool::new(true)),
        }
    }
}

/// Middelpunt van een cel en de straal van de cirkel eromheen (graden).
fn cell_size_deg(order: u8) -> f64 {
    hips::tile_pixel_deg(order, 1)
}

impl PhotoState {
    pub fn credit(&self) -> &'static str {
        self.cache.survey().credit
    }

    pub fn has_image(&self) -> bool {
        !self.textures.is_empty()
    }

    /// Opnieuw beginnen (na aan/uit, online/offline of de cache wissen).
    pub fn reset(&mut self) {
        self.textures.clear();
        self.uploads.clear();
        self.missing.clear();
        self.offline = None;
        let (q, _) = &*self.queue;
        q.lock().unwrap().want.clear();
    }

    fn online_now(&self) -> bool {
        self.online && std::env::var_os("NACHTWACHT_OFFLINE").is_none()
    }

    fn start_loaders(&mut self, ctx: &egui::Context) {
        if self.loaders_started {
            return;
        }
        self.loaders_started = true;
        for _ in 0..LOADERS {
            let queue = self.queue.clone();
            let cache = self.cache.clone();
            let tx = self.tx.clone();
            let ctx = ctx.clone();
            let online = self.online_flag.clone();
            std::thread::spawn(move || {
                let agent = hips::agent();
                let mut fails = 0u32;
                loop {
                    let (key, net) = {
                        let (m, cv) = &*queue;
                        let mut q = m.lock().unwrap();
                        loop {
                            if let Some(k) = q.want.pop_front() {
                                if q.busy.insert(k.0) {
                                    break k;
                                }
                                continue;
                            }
                            q = cv.wait(q).unwrap();
                        }
                    };
                    let msg = if let Some(t) = cache.get_local(key) {
                        Msg::Loaded(key, t)
                    } else if net && online.load(Ordering::Relaxed) {
                        match cache.fetch(&agent, key) {
                            Ok(t) => {
                                if fails > 0 {
                                    let _ = tx.send(Msg::Online);
                                }
                                fails = 0;
                                Msg::Loaded(key, t)
                            }
                            Err(hips::FetchError::NotFound) => Msg::Missing(key),
                            Err(hips::FetchError::Offline(e)) => {
                                fails += 1;
                                // even wachten, anders hamert elke draad op een dode lijn
                                std::thread::sleep(Duration::from_millis(
                                    (250 * fails as u64).min(3000),
                                ));
                                Msg::Offline(e)
                            }
                        }
                    } else {
                        Msg::Missing(key)
                    };
                    queue.0.lock().unwrap().busy.remove(&key);
                    let _ = tx.send(msg);
                    ctx.request_repaint();
                }
            });
        }
    }

    /// Berichten verwerken, bepalen welke tegels er nu in beeld nodig zijn en die laten laden.
    /// `size` is de kaartgrootte in punten.
    pub fn tick(&mut self, ctx: &egui::Context, view: &View, size: egui::Vec2) {
        self.frame_no += 1;
        let mut offline_now: Option<String> = None;
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Loaded(k, t) => {
                    self.missing.remove(&k);
                    self.uploads.push_back((k, t));
                }
                Msg::Missing(k) => {
                    self.missing.insert(k);
                }
                Msg::Offline(e) => offline_now = Some(e),
                Msg::Online => self.offline = None,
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
                    self.missing.clear();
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
                    self.missing.clear();
                }
                Msg::Disk(b) => self.disk = Some(b),
            }
        }
        if let Some(e) = offline_now {
            self.offline = Some(e);
        }
        if !self.enabled || size.x < 8.0 || size.y < 8.0 {
            return;
        }
        self.start_loaders(ctx);
        self.online_flag.store(self.online_now(), Ordering::Relaxed);
        // tegels naar de grafische kaart, een paar per beeld
        let opts = egui::TextureOptions::LINEAR;
        for _ in 0..UPLOADS_PER_FRAME {
            let Some((k, t)) = self.uploads.pop_front() else {
                break;
            };
            if self.textures.contains_key(&k) {
                continue;
            }
            let w = t.width as usize;
            let img = egui::ColorImage::from_rgb([w, w], &t.rgb);
            let tex = ctx.load_texture(format!("hips-{}-{}", k.0, k.1), img, opts);
            self.textures.insert(k, (tex, self.frame_no));
        }
        if !self.uploads.is_empty() {
            ctx.request_repaint();
        }
        // welke cellen zijn er in beeld, en op welke orde
        let survey = *self.cache.survey();
        let half = (size.x as f64).hypot(size.y as f64) / 2.0;
        let radius = (half / view.px_per_deg * 1.05).min(179.0);
        let mut order = hips::order_for(1.0 / view.px_per_deg, &survey);
        let mut cells = hips::cells_in_cone(order, view.ra_deg, view.dec_deg, radius);
        while cells.len() > MAX_CELLS && order > hips::MIN_ORDER {
            order -= 1;
            cells = hips::cells_in_cone(order, view.ra_deg, view.dec_deg, radius);
        }
        // dichtbij het midden eerst
        let centre = (view.ra_deg.to_radians(), view.dec_deg.to_radians());
        cells.sort_by(|a, b| {
            let da = cell_dist(order, *a, centre);
            let db = cell_dist(order, *b, centre);
            da.total_cmp(&db)
        });
        self.order = order;
        self.cells = cells;
        // markeer wat in beeld gebruikt wordt (ook de grovere tegels die invallen)
        let mut want: Vec<(TileKey, bool)> = Vec::new();
        let mut left = 0;
        let coarse = order.saturating_sub(2).max(hips::MIN_ORDER);
        let mut coarse_seen = HashSet::new();
        for &h in &self.cells {
            let key = (order, h);
            if let Some(t) = self.textures.get_mut(&key) {
                t.1 = self.frame_no;
            } else if !self.missing.contains(&key) {
                left += 1;
                want.push((key, true));
            }
            // grovere tegels eronder (twee ordes), zodat er meteen iets staat
            for co in coarse..order {
                let (ha, _, _) = hips::in_ancestor(order, h, co, 0.5, 0.5);
                let ck = (co, ha);
                if coarse_seen.insert(ck)
                    && !self.textures.contains_key(&ck)
                    && !self.missing.contains(&ck)
                {
                    want.insert(0, (ck, true));
                }
            }
            for a in hips::MIN_ORDER..order {
                let (ha, _, _) = hips::in_ancestor(order, h, a, 0.5, 0.5);
                if let Some(t) = self.textures.get_mut(&(a, ha)) {
                    t.1 = self.frame_no;
                }
            }
        }
        // grove tegels uit een eerdere orde die nergens meer nodig zijn: weg als het er te veel worden
        if self.textures.len() > MAX_TEXTURES {
            let mut old: Vec<(TileKey, u64)> =
                self.textures.iter().map(|(k, v)| (*k, v.1)).collect();
            old.sort_by_key(|o| o.1);
            let n = self.textures.len() - MAX_TEXTURES;
            for (k, used) in old.into_iter().take(n) {
                if used < self.frame_no {
                    self.textures.remove(&k);
                }
            }
        }
        // niet steeds dezelfde ontbrekende tegels opnieuw vragen terwijl ze al geladen worden
        want.retain(|(k, _)| !self.uploads.iter().any(|u| u.0 == *k));
        self.left = if self.online_now() || left == 0 {
            left
        } else {
            0
        };
        let (m, cv) = &*self.queue;
        let mut q = m.lock().unwrap();
        q.want = want.into_iter().collect();
        if !q.want.is_empty() {
            cv.notify_all();
        }
    }

    /// De foto tekenen; de kaart staat in `rect` met het kaartmidden op `c`.
    pub fn draw(&self, painter: &egui::Painter, c: Pos2, view: &View, red: bool) {
        if !self.enabled || self.cells.is_empty() {
            return;
        }
        let d = (self.dim.clamp(0.1, 1.0) * 255.0) as u8;
        let tint = if red {
            // rode modus: alleen het rode kanaal, iets gedempt
            Color32::from_rgb((d as f32 * 0.8) as u8, 0, 0)
        } else {
            Color32::from_gray(d)
        };
        let clip = painter.clip_rect().expand(2.0);
        let order = self.order;
        // stukjes per celzijde: grote cellen buigen, dus fijner verdelen
        let n = (cell_size_deg(order).ceil() as usize).clamp(2, 12);
        for &h in &self.cells {
            // de fijnste tegel die er is: deze cel zelf of een voorouder
            let mut found = None;
            for a in (hips::MIN_ORDER..=order).rev() {
                let (ha, _, _) = hips::in_ancestor(order, h, a, 0.5, 0.5);
                if let Some((t, _)) = self.textures.get(&(a, ha)) {
                    found = Some((a, t.id()));
                    break;
                }
            }
            let Some((anc, tex)) = found else { continue };
            let mut mesh = egui::Mesh::with_texture(tex);
            let mut ok = true;
            let mut any_inside = false;
            for i in 0..=n {
                for j in 0..=n {
                    let (dx, dy) = (i as f64 / n as f64, j as f64 / n as f64);
                    let (lon, lat) = cdshealpix_sph(order, h, dx, dy);
                    let Some((x, y)) = view.to_screen(lon.to_degrees(), lat.to_degrees()) else {
                        ok = false;
                        break;
                    };
                    let p = pos2(c.x + x as f32, c.y + y as f32);
                    any_inside |= clip.contains(p);
                    let (_, u, v) = hips::in_ancestor(order, h, anc, dx, dy);
                    // tegelpixels: kolom = dy, rij = dx (getoetst tegen hips2fits)
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: p,
                        uv: pos2(v as f32, u as f32),
                        color: tint,
                    });
                }
                if !ok {
                    break;
                }
            }
            if !ok {
                continue;
            }
            if !any_inside {
                // een cel kan groter zijn dan het beeld; dan liggen alle hoekpunten erbuiten
                let big = cell_size_deg(order) * view.px_per_deg > clip.width() as f64;
                if !big {
                    continue;
                }
            }
            let row = (n + 1) as u32;
            for i in 0..n as u32 {
                for j in 0..n as u32 {
                    let a = i * row + j;
                    let b = a + 1;
                    let cc = a + row;
                    let dd = cc + 1;
                    mesh.add_triangle(a, b, cc);
                    mesh.add_triangle(b, dd, cc);
                }
            }
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    /// Korte status voor in de kaart.
    pub fn status(&self) -> Option<String> {
        if !self.enabled {
            return None;
        }
        if self.offline.is_some() && self.left > 0 {
            return Some(tr!("Hemelfoto: geen internet, alleen wat al bewaard is").to_string());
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

fn cdshealpix_sph(order: u8, h: u64, dx: f64, dy: f64) -> (f64, f64) {
    hips::cell_point(order, h, dx, dy)
}

/// Afstand (radialen, benaderd) van het midden van een cel tot `centre`.
fn cell_dist(order: u8, h: u64, centre: (f64, f64)) -> f64 {
    let (lon, lat) = hips::cell_point(order, h, 0.5, 0.5);
    let d = (lat.sin() * centre.1.sin() + lat.cos() * centre.1.cos() * (lon - centre.0).cos())
        .clamp(-1.0, 1.0);
    d.acos()
}
