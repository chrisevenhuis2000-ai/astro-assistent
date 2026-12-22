//! Hemelfoto's voor de kadreerhulp: tegels uit een HiPS-survey (Hierarchical Progressive
//! Survey, IVOA-standaard) zoals de DSS2-kleurenopname van CDS Straatsburg. Dezelfde techniek
//! als Aladin, KStars en Stellarium: de hemel is in HEALPix-cellen verdeeld, elke cel is een
//! tegel van 512 × 512 pixels, en elke orde dieper is elke tegel in vier kleinere opgedeeld.
//! Hoe verder je inzoomt, hoe dieper de orde en hoe scherper het beeld.
//!
//! - [`Survey`]: waar de tegels staan (met spiegels) en tot welke orde ze gaan;
//! - [`TileCache`]: tegels in het geheugen en op schijf (zo werkt een eerder bekeken stuk
//!   hemel buiten zonder internet), en ophalen over het net;
//! - [`render`]: een kaartbeeld ([`View`], stereografisch) pixel voor pixel uit de tegels
//!   opbouwen; ontbrekende tegels vult het met een grovere orde uit de cache;
//! - [`prefetch_plan`]: welke tegels nodig zijn om een doel vooraf op te halen.
//!
//! Tegelpad volgens de HiPS-standaard: `Norder{k}/Dir{d}/Npix{n}.jpg`, met
//! `d = (n / 10000) * 10000`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::framing::View;

/// Laagste orde die elke HiPS heeft.
pub const MIN_ORDER: u8 = 3;

/// Een HiPS-survey.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Survey {
    /// Korte naam, ook de mapnaam van de cache.
    pub id: &'static str,
    /// Naam voor in beeld.
    pub name: &'static str,
    /// Basisadressen, de eerste eerst; de rest zijn spiegels.
    pub urls: &'static [&'static str],
    /// Diepste orde van de tegels.
    pub max_order: u8,
    /// Breedte (en hoogte) van een tegel in pixels.
    pub tile_width: u32,
    /// Bronvermelding die bij het beeld hoort.
    pub credit: &'static str,
}

/// DSS2 in kleur (CDS P/DSS2/color): de hele hemel, ongeveer 1″ per pixel op orde 9.
/// Licentie van de HiPS: ODbL-1.0; DSS © STScI/NASA.
pub const DSS2_COLOR: Survey = Survey {
    id: "dss2-color",
    name: "DSS2 kleur",
    urls: &[
        "https://alasky.cds.unistra.fr/DSS/DSSColor",
        "https://cdn.skies.esac.esa.int/DSSColor",
        "https://irsa.ipac.caltech.edu/data/hips/CDS/DSS2/color",
    ],
    max_order: 9,
    tile_width: 512,
    credit: "DSS2 · STScI/NASA, HiPS CDS Strasbourg",
};

/// Tegelsleutel: orde en HEALPix-nummer (nested).
pub type TileKey = (u8, u64);

/// Pad van een tegel ten opzichte van de surveymap.
pub fn tile_rel_path(order: u8, npix: u64) -> String {
    let dir = (npix / 10_000) * 10_000;
    format!("Norder{order}/Dir{dir}/Npix{npix}.jpg")
}

/// Grootte (graden) van één tegelpixel op orde `order`.
pub fn tile_pixel_deg(order: u8, tile_width: u32) -> f64 {
    // een HEALPix-cel op diepte d heeft een oppervlak van 4π / (12 · 4^d) sr
    let d = order as i32 + (tile_width as f64).log2().round() as i32;
    let cells = 12.0 * 4f64.powi(d);
    (4.0 * std::f64::consts::PI / cells).sqrt().to_degrees()
}

/// Kleinste orde waarbij een tegelpixel niet groter is dan een schermpixel.
pub fn order_for(deg_per_px: f64, survey: &Survey) -> u8 {
    let mut k = MIN_ORDER;
    while k < survey.max_order && tile_pixel_deg(k, survey.tile_width) > deg_per_px {
        k += 1;
    }
    k
}

/// Een gedecodeerde tegel (RGB, rij 0 boven, zoals het JPEG-bestand).
pub struct Tile {
    pub width: u32,
    pub rgb: Vec<u8>,
}

impl Tile {
    fn decode(bytes: &[u8]) -> Option<Tile> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg).ok()?;
        let rgb = img.to_rgb8();
        if rgb.width() != rgb.height() {
            return None;
        }
        Some(Tile {
            width: rgb.width(),
            rgb: rgb.into_raw(),
        })
    }

    /// Kleur op positie `(dx, dy)` binnen de HEALPix-cel (beide 0..1), bilineair.
    ///
    /// De HiPS-tegels zijn zo opgeslagen dat de cel-as `dx` (HEALPix i) langs de rijen
    /// omlaag loopt en `dy` (HEALPix j) langs de kolommen naar rechts: kolom = dy · w,
    /// rij = dx · w. Getoetst tegen de hips2fits-dienst van CDS (zie de test; van de acht
    /// mogelijke spiegelingen en draaiingen past alleen deze).
    pub fn sample(&self, dx: f64, dy: f64) -> [u8; 3] {
        let w = self.width as f64;
        let x = (dy * w - 0.5).clamp(0.0, w - 1.0);
        let y = (dx * w - 0.5).clamp(0.0, w - 1.0);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = (
            (x0 + 1).min(self.width as usize - 1),
            (y0 + 1).min(self.width as usize - 1),
        );
        let (fx, fy) = (x - x0 as f64, y - y0 as f64);
        let wd = self.width as usize;
        let px = |xx: usize, yy: usize, c: usize| self.rgb[(yy * wd + xx) * 3 + c] as f64;
        let mut out = [0u8; 3];
        for (c, o) in out.iter_mut().enumerate() {
            let top = px(x0, y0, c) * (1.0 - fx) + px(x1, y0, c) * fx;
            let bot = px(x0, y1, c) * (1.0 - fx) + px(x1, y1, c) * fx;
            *o = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
        }
        out
    }
}

/// Wat er met een tegel aan de hand is.
#[derive(Clone)]
enum Slot {
    Ready(Arc<Tile>),
    /// Bestaat niet (404: buiten de survey) of is kapot; niet steeds opnieuw proberen.
    Missing,
}

/// Tegels in het geheugen (beperkt aantal) en op schijf, en ophalen over het net.
pub struct TileCache {
    survey: Survey,
    dir: PathBuf,
    mem: Mutex<Mem>,
    max_mem: usize,
}

#[derive(Default)]
struct Mem {
    slots: HashMap<TileKey, Slot>,
    order: VecDeque<TileKey>,
}

/// Fout bij het ophalen van een tegel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// Geen verbinding met een van de servers.
    Offline(String),
    /// De tegel bestaat niet (buiten de survey).
    NotFound,
}

impl TileCache {
    /// Cache voor `survey` onder `root` (de survey krijgt een eigen map).
    pub fn new(survey: Survey, root: &Path) -> Self {
        Self {
            survey,
            dir: root.join(survey.id),
            mem: Mutex::new(Mem::default()),
            max_mem: 400,
        }
    }

    /// Standaardplek: `<datamap>/hemelfotos/<survey>`.
    pub fn default_root() -> PathBuf {
        nachtwacht_core::settings::data_dir().join("hemelfotos")
    }

    pub fn survey(&self) -> &Survey {
        &self.survey
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, key: TileKey) -> PathBuf {
        self.dir.join(tile_rel_path(key.0, key.1))
    }

    fn remember(&self, key: TileKey, slot: Slot) {
        let mut m = self.mem.lock().unwrap();
        if m.slots.insert(key, slot).is_none() {
            m.order.push_back(key);
        }
        while m.order.len() > self.max_mem {
            if let Some(old) = m.order.pop_front() {
                m.slots.remove(&old);
            }
        }
    }

    /// Tegel uit het geheugen of van schijf, zonder net. `None` als hij er (nog) niet is.
    pub fn get_local(&self, key: TileKey) -> Option<Arc<Tile>> {
        if let Some(s) = self.mem.lock().unwrap().slots.get(&key) {
            return match s {
                Slot::Ready(t) => Some(t.clone()),
                Slot::Missing => None,
            };
        }
        let bytes = std::fs::read(self.path(key)).ok()?;
        match Tile::decode(&bytes) {
            Some(t) => {
                let t = Arc::new(t);
                self.remember(key, Slot::Ready(t.clone()));
                Some(t)
            }
            None => {
                // kapot bestand: weg ermee, dan haalt het net hem opnieuw
                let _ = std::fs::remove_file(self.path(key));
                None
            }
        }
    }

    /// Staat de tegel op schijf (of is hij als ontbrekend bekend)?
    pub fn is_known(&self, key: TileKey) -> bool {
        self.mem.lock().unwrap().slots.contains_key(&key) || self.path(key).is_file()
    }

    /// Tegel ophalen: eerst lokaal, anders van de servers (op volgorde) en op schijf zetten.
    pub fn fetch(&self, agent: &ureq::Agent, key: TileKey) -> Result<Arc<Tile>, FetchError> {
        if let Some(t) = self.get_local(key) {
            return Ok(t);
        }
        if matches!(
            self.mem.lock().unwrap().slots.get(&key),
            Some(Slot::Missing)
        ) {
            return Err(FetchError::NotFound);
        }
        let rel = tile_rel_path(key.0, key.1);
        let mut last = String::new();
        for base in self.survey.urls {
            let url = format!("{base}/{rel}");
            match download_bytes(agent, &url) {
                Ok(bytes) => {
                    let Some(t) = Tile::decode(&bytes) else {
                        last = format!("{url}: geen geldige JPEG");
                        continue;
                    };
                    let path = self.path(key);
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let tmp = path.with_extension("part");
                    if std::fs::write(&tmp, &bytes).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                    let t = Arc::new(t);
                    self.remember(key, Slot::Ready(t.clone()));
                    return Ok(t);
                }
                Err(Some(404)) => {
                    self.remember(key, Slot::Missing);
                    return Err(FetchError::NotFound);
                }
                Err(_) => last = format!("{base}: geen verbinding"),
            }
        }
        Err(FetchError::Offline(last))
    }

    /// Grootte van de cache op schijf in bytes.
    pub fn disk_bytes(&self) -> u64 {
        fn walk(p: &Path) -> u64 {
            let Ok(rd) = std::fs::read_dir(p) else {
                return 0;
            };
            rd.flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => walk(&e.path()),
                    Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
                    Err(_) => 0,
                })
                .sum()
        }
        walk(&self.dir)
    }

    /// De hele cache op schijf en in het geheugen leegmaken.
    pub fn clear(&self) -> std::io::Result<()> {
        *self.mem.lock().unwrap() = Mem::default();
        if self.dir.exists() {
            std::fs::remove_dir_all(&self.dir)?;
        }
        Ok(())
    }
}

/// Agent voor het ophalen van tegels.
pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .user_agent(concat!("Nightgazer/", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .build()
        .into()
}

fn download_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, Option<u16>> {
    let mut resp = agent.get(url).call().map_err(|_| None)?;
    let status = resp.status().as_u16();
    if status != 200 {
        return Err(Some(status));
    }
    resp.body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_vec()
        .map_err(|_| None)
}

/// Resultaat van [`render`].
pub struct Rendered {
    pub width: usize,
    pub height: usize,
    /// RGBA, rij 0 boven; alfa 0 waar geen tegel was.
    pub rgba: Vec<u8>,
    /// Orde die voor deze schaal nodig is.
    pub order: u8,
    /// Tegels van die orde die nog niet lokaal zijn.
    pub missing: Vec<TileKey>,
}

/// Bouw het kaartbeeld van `view` (`width` × `height` pixels, het kaartmidden in het
/// midden, `scale` schermpixels per beeldpixel) uit de tegels die lokaal zijn.
/// Ontbreekt een tegel op de juiste orde, dan wordt een grovere orde gebruikt.
pub fn render(
    cache: &TileCache,
    view: &View,
    width: usize,
    height: usize,
    scale: f64,
    cancel: &AtomicBool,
) -> Option<Rendered> {
    let survey = *cache.survey();
    let order = order_for(scale / view.px_per_deg, &survey);
    let mut rgba = vec![0u8; width * height * 4];
    let mut missing: HashSet<TileKey> = HashSet::new();
    // laatst gebruikte tegels per orde (buurpixels liggen bijna altijd in dezelfde tegel)
    let mut recent: HashMap<TileKey, Option<Arc<Tile>>> = HashMap::new();
    let (cx, cy) = (width as f64 / 2.0, height as f64 / 2.0);
    for row in 0..height {
        if row % 32 == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        for col in 0..width {
            let sx = (col as f64 + 0.5 - cx) * scale;
            let sy = (row as f64 + 0.5 - cy) * scale;
            let (ra, dec) = view.to_sky(sx, sy);
            let (lon, lat) = (ra.to_radians(), dec.to_radians());
            let mut k = order;
            let px = loop {
                let (h, dx, dy) = cdshealpix::nested::hash_with_dxdy(k, lon, lat);
                let key = (k, h);
                let t = recent
                    .entry(key)
                    .or_insert_with(|| cache.get_local(key))
                    .clone();
                if t.is_none() && k == order && !cache.is_known(key) {
                    missing.insert(key);
                }
                if let Some(t) = t {
                    break Some(t.sample(dx, dy));
                }
                if k == MIN_ORDER {
                    break None;
                }
                k -= 1;
            };
            if let Some([r, g, b]) = px {
                let i = (row * width + col) * 4;
                rgba[i..i + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        if recent.len() > 256 {
            recent.clear();
        }
    }
    let mut missing: Vec<TileKey> = missing.into_iter().collect();
    // eerst de tegels dicht bij het midden
    let centre =
        cdshealpix::nested::hash(order, view.ra_deg.to_radians(), view.dec_deg.to_radians());
    missing.sort_by_key(|k| k.1.abs_diff(centre));
    Some(Rendered {
        width,
        height,
        rgba,
        order,
        missing,
    })
}

/// Tegels die nodig zijn om een cirkel met straal `radius_deg` rond (`ra`, `dec`) tot en
/// met orde `max_order` vooraf op te halen (van grof naar fijn), zonder wat al lokaal is.
pub fn prefetch_plan(
    cache: &TileCache,
    ra_deg: f64,
    dec_deg: f64,
    radius_deg: f64,
    max_order: u8,
) -> Vec<TileKey> {
    let max_order = max_order.min(cache.survey().max_order);
    let mut out = Vec::new();
    for k in MIN_ORDER..=max_order {
        let bmoc = cdshealpix::nested::cone_coverage_approx(
            k,
            ra_deg.to_radians(),
            dec_deg.to_radians(),
            radius_deg.to_radians().max(1e-6),
        );
        for h in bmoc.flat_iter() {
            let key = (k, h);
            if !cache.is_known(key) {
                out.push(key);
            }
        }
    }
    out
}

/// Kan een cel op orde `order` met middelpunt-declinatie `dec_deg` ooit boven de horizon
/// komen op breedte `lat_deg`? (Met een marge van een celgrootte.)
pub fn cell_can_rise(order: u8, dec_deg: f64, lat_deg: f64) -> bool {
    let margin = tile_pixel_deg(order, 1) * 1.5;
    if lat_deg >= 0.0 {
        dec_deg + margin >= lat_deg - 90.0
    } else {
        dec_deg - margin <= lat_deg + 90.0
    }
}

/// Alle tegels van de hele hemel van [`MIN_ORDER`] tot en met `max_order` (grof eerst), alleen
/// het deel dat op breedte `lat_deg` boven de horizon kan komen (`None`: de hele bol).
/// Geeft de tegels die nog niet lokaal zijn en het totaal.
pub fn allsky_plan(
    cache: &TileCache,
    max_order: u8,
    lat_deg: Option<f64>,
) -> (Vec<TileKey>, usize) {
    let max_order = max_order.min(cache.survey().max_order);
    let mut out = Vec::new();
    let mut total = 0;
    for k in MIN_ORDER..=max_order {
        for h in 0..cdshealpix::nested::n_hash(k) {
            if let Some(lat) = lat_deg {
                let (_, dec) = cdshealpix::nested::center(k, h);
                if !cell_can_rise(k, dec.to_degrees(), lat) {
                    continue;
                }
            }
            total += 1;
            let key = (k, h);
            if !cache.is_known(key) {
                out.push(key);
            }
        }
    }
    (out, total)
}

/// Geschatte gemiddelde grootte van een tegel op schijf per orde (kB), gemeten op DSS2 kleur.
pub fn tile_kb(order: u8) -> f64 {
    match order {
        0..=4 => 48.0,
        5 => 78.0,
        6 => 86.0,
        _ => 97.0,
    }
}

/// Aantal tegels en geschatte grootte (MB) van de hele hemel tot en met `max_order`, voor het
/// deel van de bol dat op `lat_deg` op kan komen (`None`: alles). Zonder schijf te lezen.
pub fn allsky_estimate(max_order: u8, lat_deg: Option<f64>) -> (usize, f64) {
    // aandeel van de bol boven declinatie δ0 = (1 − sin δ0) / 2
    let frac = match lat_deg {
        Some(l) => (1.0 + (90.0 - l.abs()).to_radians().sin()) / 2.0,
        None => 1.0,
    };
    let mut n = 0.0;
    let mut mb = 0.0;
    for k in MIN_ORDER..=max_order {
        let c = cdshealpix::nested::n_hash(k) as f64 * frac;
        n += c;
        mb += c * tile_kb(k) / 1024.0;
    }
    (n.round() as usize, mb)
}

/// Waar een punt `(dx, dy)` van cel `hash` op orde `order` ligt binnen zijn voorouder op orde
/// `anc` (≤ `order`): het nummer van die voorouder en `(dx, dy)` daarin. Zo kun je een fijne
/// cel tekenen met de tegel van een grovere orde, zonder naden.
pub fn in_ancestor(order: u8, hash: u64, anc: u8, dx: f64, dy: f64) -> (u64, f64, f64) {
    let d = order.saturating_sub(anc) as u32;
    if d == 0 {
        return (hash, dx, dy);
    }
    let sub = hash & ((1u64 << (2 * d)) - 1);
    // nested: de bits van i (langs dx) op de even plekken, die van j (langs dy) op de oneven
    let (mut i, mut j) = (0u64, 0u64);
    for b in 0..d {
        i |= ((sub >> (2 * b)) & 1) << b;
        j |= ((sub >> (2 * b + 1)) & 1) << b;
    }
    let n = (1u64 << d) as f64;
    (hash >> (2 * d), (i as f64 + dx) / n, (j as f64 + dy) / n)
}

/// Hemelpositie (lengte, breedte in radialen) van punt `(dx, dy)` in cel `hash` op orde
/// `order`.
pub fn cell_point(order: u8, hash: u64, dx: f64, dy: f64) -> (f64, f64) {
    // sph_coo wil dx en dy in [0, 1); de rand (1) een fractie eronder is dezelfde plek
    let e = 1.0 - 1e-12;
    cdshealpix::nested::sph_coo(order, hash, dx.clamp(0.0, e), dy.clamp(0.0, e))
}

/// HEALPix-cellen op orde `order` die (een deel van) een cirkel met straal `radius_deg` rond
/// (`ra`, `dec`) raken.
pub fn cells_in_cone(order: u8, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Vec<u64> {
    let r = radius_deg
        .to_radians()
        .clamp(1e-6, std::f64::consts::PI - 1e-6);
    cdshealpix::nested::cone_coverage_approx(order, ra_deg.to_radians(), dec_deg.to_radians(), r)
        .flat_iter()
        .collect()
}

/// Orde die bij een kaart van `fov_deg` breed op `screen_px` pixels hoort.
pub fn order_for_fov(fov_deg: f64, screen_px: f64, survey: &Survey) -> u8 {
    order_for(fov_deg / screen_px.max(1.0), survey)
}

/// Tegels ophalen met een paar draden tegelijk. `progress(gedaan, totaal)` na elke tegel.
/// Geeft het aantal opgehaalde tegels en de laatste verbindingsfout terug.
pub fn fetch_many(
    cache: &Arc<TileCache>,
    keys: &[TileKey],
    threads: usize,
    cancel: &AtomicBool,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> (usize, Option<String>) {
    let queue = Mutex::new(keys.iter().copied().collect::<VecDeque<_>>());
    let done = std::sync::atomic::AtomicUsize::new(0);
    let ok = std::sync::atomic::AtomicUsize::new(0);
    let fails = std::sync::atomic::AtomicUsize::new(0);
    let streak = std::sync::atomic::AtomicUsize::new(0);
    let err: Mutex<Option<String>> = Mutex::new(None);
    let total = keys.len();
    std::thread::scope(|s| {
        for _ in 0..threads.clamp(1, 8) {
            s.spawn(|| {
                let agent = agent();
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    // na een rij verbindingsfouten zonder één succes, of later een lange rij
                    // fouten achter elkaar: stoppen (geen internet meer)
                    if (fails.load(Ordering::Relaxed) >= 4 && ok.load(Ordering::Relaxed) == 0)
                        || streak.load(Ordering::Relaxed) >= 40
                    {
                        return;
                    }
                    let Some(key) = queue.lock().unwrap().pop_front() else {
                        return;
                    };
                    match cache.fetch(&agent, key) {
                        Ok(_) => {
                            ok.fetch_add(1, Ordering::Relaxed);
                            streak.store(0, Ordering::Relaxed);
                        }
                        Err(FetchError::NotFound) => {}
                        Err(FetchError::Offline(e)) => {
                            fails.fetch_add(1, Ordering::Relaxed);
                            streak.fetch_add(1, Ordering::Relaxed);
                            *err.lock().unwrap() = Some(e);
                        }
                    }
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    progress(n, total);
                }
            });
        }
    });
    let e = if ok.load(Ordering::Relaxed) == 0 || streak.load(Ordering::Relaxed) >= 40 {
        err.into_inner().unwrap()
    } else {
        None
    };
    (ok.load(Ordering::Relaxed), e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_follow_hips() {
        assert_eq!(tile_rel_path(3, 42), "Norder3/Dir0/Npix42.jpg");
        assert_eq!(
            tile_rel_path(9, 123_456),
            "Norder9/Dir120000/Npix123456.jpg"
        );
    }

    #[test]
    fn order_grows_when_zooming_in() {
        let s = DSS2_COLOR;
        // hele kaart van 60° op 1000 px: grof
        assert_eq!(order_for(0.06, &s), 3);
        // 2,8° op 1000 px (6D op 731 mm): orde 6
        assert_eq!(order_for(2.8 / 1000.0, &s), 6);
        // heel diep ingezoomd: niet voorbij de survey
        assert_eq!(order_for(1e-6, &s), 9);
        // orde 9 is ongeveer 0,8″ per pixel
        let p = tile_pixel_deg(9, 512) * 3600.0;
        assert!((p - 0.805).abs() < 0.01, "{p}");
    }

    fn solid(w: u32) -> Tile {
        // kleur codeert de positie: rood = kolom, groen = rij
        let mut rgb = Vec::new();
        for y in 0..w {
            for x in 0..w {
                rgb.extend_from_slice(&[(x * 255 / (w - 1)) as u8, (y * 255 / (w - 1)) as u8, 0]);
            }
        }
        Tile { width: w, rgb }
    }

    #[test]
    fn sample_maps_cell_axes_to_tile_pixels() {
        let t = solid(64);
        // dx = 0, dy = 0: linksboven
        let a = t.sample(0.0, 0.0);
        assert!(a[0] < 5 && a[1] < 5, "{a:?}");
        // dx = 1 (HEALPix i): onderaan, kolom 0
        let b = t.sample(1.0, 0.0);
        assert!(b[0] < 5 && b[1] > 250, "{b:?}");
        // dy = 1 (HEALPix j): rechtsboven
        let c = t.sample(0.0, 1.0);
        assert!(c[0] > 250 && c[1] < 5, "{c:?}");
    }

    #[test]
    fn render_uses_coarser_tiles_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::new(DSS2_COLOR, dir.path());
        // één tegel op orde 3 rond M42, effen grijs
        let h = cdshealpix::nested::hash(3, 83.82f64.to_radians(), (-5.39f64).to_radians());
        let img = image::RgbImage::from_pixel(64, 64, image::Rgb([90, 90, 90]));
        let p = cache.dir().join(tile_rel_path(3, h));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        img.save_with_format(&p, image::ImageFormat::Jpeg).unwrap();
        let view = View::new(83.82, -5.39, 400.0);
        let cancel = AtomicBool::new(false);
        let r = render(&cache, &view, 40, 30, 1.0, &cancel).unwrap();
        assert_eq!(r.order, 6);
        // het midden is gevuld (uit orde 3), terwijl orde 6 nog ontbreekt
        let mid = (15 * 40 + 20) * 4;
        assert_eq!(r.rgba[mid + 3], 255);
        assert!((r.rgba[mid] as i32 - 90).abs() < 6);
        assert!(!r.missing.is_empty());
        assert!(r.missing.iter().all(|k| k.0 == 6));
    }

    #[test]
    fn prefetch_goes_coarse_to_fine_and_skips_known() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::new(DSS2_COLOR, dir.path());
        let plan = prefetch_plan(&cache, 83.82, -5.39, 2.0, 6);
        assert!(plan.first().unwrap().0 == 3);
        assert!(plan.last().unwrap().0 == 6);
        assert!(plan.windows(2).all(|w| w[0].0 <= w[1].0));
        // een tegel van orde 3 met een kapotte/lege inhoud telt als bekend als hij bestaat
        let k = plan[0];
        let p = cache.dir().join(tile_rel_path(k.0, k.1));
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, b"x").unwrap();
        let plan2 = prefetch_plan(&cache, 83.82, -5.39, 2.0, 6);
        assert_eq!(plan2.len(), plan.len() - 1);
    }

    #[test]
    fn ancestor_coordinates_match_healpix() {
        for &(ra, dec) in &[
            (83.82f64, -5.39f64),
            (10.68, 41.27),
            (37.95, 89.26),
            (160.0, -60.0),
        ] {
            let (lon, lat) = (ra.to_radians(), dec.to_radians());
            let (h, dx, dy) = cdshealpix::nested::hash_with_dxdy(9, lon, lat);
            for anc in 3..=9u8 {
                let (ha, dxa, dya) = in_ancestor(9, h, anc, dx, dy);
                let (h2, dx2, dy2) = cdshealpix::nested::hash_with_dxdy(anc, lon, lat);
                assert_eq!(ha, h2, "{ra},{dec} orde {anc}");
                assert!((dxa - dx2).abs() < 1e-6 && (dya - dy2).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn allsky_plan_counts_and_skips_southern_sky() {
        let dir = tempfile::tempdir().unwrap();
        let cache = TileCache::new(DSS2_COLOR, dir.path());
        let (all, n_all) = allsky_plan(&cache, 4, None);
        assert_eq!(n_all, 768 + 3072);
        assert_eq!(all.len(), n_all);
        assert!(all.windows(2).all(|w| w[0].0 <= w[1].0));
        // vanaf 52° noord valt ongeveer een vijfde van de hemel nooit op
        let (_, n_nl) = allsky_plan(&cache, 4, Some(52.0));
        let f = n_nl as f64 / n_all as f64;
        assert!((0.78..0.86).contains(&f), "{f}");
        let (est, mb) = allsky_estimate(5, Some(52.0));
        assert!((12_000..14_000).contains(&est), "{est}");
        assert!((700.0..1000.0).contains(&mb), "{mb}");
    }

    /// Vergelijkt het eigen kaartbeeld met de hips2fits-dienst van CDS (online, met de
    /// hand: `cargo test -p nachtwacht-solve hips2fits -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn matches_hips2fits() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Arc::new(TileCache::new(DSS2_COLOR, dir.path()));
        let (w, h) = (300usize, 200usize);
        let fov = 2.0;
        let pos = std::env::var("HIPS_POS").unwrap_or_else(|_| "83.82,-5.39".into());
        let (ra, dec) = pos.split_once(',').unwrap();
        let (ra, dec): (f64, f64) = (ra.parse().unwrap(), dec.parse().unwrap());
        let view = View::new(ra, dec, w as f64 / fov);
        let cancel = AtomicBool::new(false);
        let first = render(&cache, &view, w, h, 1.0, &cancel).unwrap();
        let (n, e) = fetch_many(&cache, &first.missing, 4, &cancel, &|_, _| {});
        assert!(e.is_none(), "{e:?}");
        assert!(n > 0);
        let mine = render(&cache, &view, w, h, 1.0, &cancel).unwrap();
        let url = format!(
            "https://alasky.cds.unistra.fr/hips-image-services/hips2fits?hips=CDS%2FP%2FDSS2%2Fcolor&width={w}&height={h}&fov={fov}&projection=STG&ra={ra}&dec={dec}&format=jpg"
        );
        let mut resp = agent().get(&url).call().unwrap();
        let bytes = resp.body_mut().read_to_vec().unwrap();
        let theirs = image::load_from_memory(&bytes).unwrap().to_rgb8();
        if let Ok(out) = std::env::var("HIPS_DEBUG_DIR") {
            image::RgbaImage::from_raw(w as u32, h as u32, mine.rgba.clone())
                .unwrap()
                .save(format!("{out}/mine.png"))
                .unwrap();
            theirs.save(format!("{out}/theirs.png")).unwrap();
        }
        let mut diff = 0.0;
        for y in 0..h {
            for x in 0..w {
                let a = &mine.rgba[(y * w + x) * 4..(y * w + x) * 4 + 3];
                let b = theirs.get_pixel(x as u32, y as u32).0;
                diff += (0..3)
                    .map(|c| (a[c] as f64 - b[c] as f64).abs())
                    .sum::<f64>()
                    / 3.0;
            }
        }
        let mean = diff / (w * h) as f64;
        println!("gemiddeld verschil {mean:.1}");
        assert!(mean < 12.0, "{mean}");
    }
}
