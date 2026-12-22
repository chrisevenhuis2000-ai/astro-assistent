//! Een eigen AI-model draaien: een ONNX-bestand dat de gebruiker zelf aanwijst, in tegels
//! over het beeld.
//!
//! Nightgazer levert geen model mee: de gewichten van de bekende modellen voor sterren weg
//! en ruis mogen niet zomaar verspreid worden. Deze module weet daarom niets van een bepaald
//! model. Hij verwacht alleen de vorm die beeld-naar-beeld-netwerken gemeen hebben: één
//! invoer van vier assen (1 × kanalen × hoogte × breedte, of 1 × hoogte × breedte × kanalen)
//! met 1 of 3 kanalen, en een uitvoer van dezelfde grootte.
//!
//! Het rekenwerk doet `tract` (zuiver Rust, MIT/Apache-2.0), op de processor. Het beeld gaat
//! in overlappende tegels door het model; in de overlap lopen de tegels geleidelijk in
//! elkaar over, zodat er geen naden ontstaan.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;
use tract_onnx::tract_hir::infer::Factoid;

use crate::image::Image;
use crate::par;

/// Volgorde van de assen van de invoer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// 1 × kanalen × hoogte × breedte.
    Nchw,
    /// 1 × hoogte × breedte × kanalen.
    Nhwc,
}

/// Welke waarden het model verwacht en teruggeeft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Range {
    /// 0 tot 1.
    #[default]
    #[serde(rename = "0..1")]
    NulEen,
    /// −1 tot 1.
    #[serde(rename = "-1..1")]
    MinEen,
}

/// Wat het modelbestand over zijn invoer zegt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub layout: Layout,
    /// 1 of 3.
    pub channels: usize,
    /// Vaste tegel (hoogte, breedte) als het model die voorschrijft.
    pub fixed: Option<(usize, usize)>,
    /// De invoervorm zoals in het bestand, bijvoorbeeld `1×3×?×?`.
    pub shape: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Zijde van een tegel in pixels, als het model geen vaste grootte voorschrijft.
    pub tile: usize,
    /// Overlap tussen tegels in pixels.
    pub overlap: usize,
    pub range: Range,
    /// Het beeld is lineair: tijdelijk stretchen voor het model en daarna terugrekenen.
    pub stretch: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tile: 256,
            overlap: 32,
            range: Range::NulEen,
            stretch: false,
        }
    }
}

pub const TILE_MIN: usize = 64;
pub const TILE_MAX: usize = 1024;

type Runnable = Arc<TypedRunnableModel>;

struct Loaded {
    key: (String, Option<SystemTime>, u64, usize, usize),
    info: ModelInfo,
    plan: Runnable,
    /// Kanalen van de uitvoer.
    out_channels: usize,
}

static CACHE: Mutex<Option<Arc<Loaded>>> = Mutex::new(None);
static ABORT: AtomicBool = AtomicBool::new(false);
static DONE: AtomicUsize = AtomicUsize::new(0);
static TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Vraag een lopende berekening te stoppen (na de tegels die al bezig zijn).
pub fn request_abort() {
    ABORT.store(true, Ordering::Relaxed);
}

/// Voortgang van de lopende berekening: tegels klaar en in totaal.
pub fn progress() -> Option<(usize, usize)> {
    let t = TOTAL.load(Ordering::Relaxed);
    (t > 0).then(|| (DONE.load(Ordering::Relaxed).min(t), t))
}

fn short(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    let line = s.lines().next().unwrap_or("").trim();
    line.chars().take(200).collect()
}

fn read_model(path: &Path) -> Result<InferenceModel, String> {
    if !path.is_file() {
        return Err(tr!(
            "AI-model: het bestand {a} bestaat niet",
            a = path.display()
        ));
    }
    tract_onnx::onnx().model_for_path(path).map_err(|e| {
        tr!(
            "AI-model: {a} is geen leesbaar ONNX-model ({e})",
            a = file_name(path),
            e = short(e)
        )
    })
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

fn info_of(model: &InferenceModel) -> Result<ModelInfo, String> {
    if model.inputs.len() != 1 {
        return Err(tr!(
            "AI-model: het model heeft {n} invoeren; alleen modellen met één beeld als invoer werken",
            n = model.inputs.len()
        ));
    }
    let fact = model.input_fact(0).map_err(short)?;
    let dims: Vec<Option<usize>> = fact
        .shape
        .dims()
        .map(|d| {
            d.concretize()
                .and_then(|d| d.to_i64().ok().and_then(|v| usize::try_from(v).ok()))
        })
        .collect();
    let shape = dims
        .iter()
        .map(|d| d.map_or("?".to_string(), |v| v.to_string()))
        .collect::<Vec<_>>()
        .join("×");
    let bad = || {
        tr!(
            "AI-model: de invoer heeft de vorm {a}; nodig is 1 × kanalen × hoogte × breedte of 1 × hoogte × breedte × kanalen, met 1 of 3 kanalen",
            a = if shape.is_empty() { "?".to_string() } else { shape.clone() }
        )
    };
    if dims.len() != 4 || fact.shape.is_open() || dims[0].is_some_and(|b| b != 1) {
        return Err(bad());
    }
    let is_c = |d: Option<usize>| matches!(d, Some(1) | Some(3));
    let (layout, channels, h, w) = if is_c(dims[1]) {
        (Layout::Nchw, dims[1].unwrap_or(3), dims[2], dims[3])
    } else if is_c(dims[3]) {
        (Layout::Nhwc, dims[3].unwrap_or(3), dims[1], dims[2])
    } else {
        return Err(bad());
    };
    let fixed = match (h, w) {
        (Some(h), Some(w)) => Some((h, w)),
        (None, None) => None,
        // één vaste zijde: de andere even groot nemen
        (Some(s), None) | (None, Some(s)) => Some((s, s)),
    };
    if fixed.is_some_and(|(h, w)| h < 8 || w < 8 || h > 4096 || w > 4096) {
        return Err(bad());
    }
    Ok(ModelInfo {
        layout,
        channels,
        fixed,
        shape,
    })
}

/// Lees wat het modelbestand over zijn invoer zegt, zonder iets te rekenen.
pub fn inspect(path: &Path) -> Result<ModelInfo, String> {
    info_of(&read_model(path)?)
}

/// De tegel die bij deze opties gebruikt wordt (hoogte, breedte).
pub fn tile_for(info: &ModelInfo, opt: &Options) -> (usize, usize) {
    info.fixed.unwrap_or_else(|| {
        // een veelvoud van 32: netwerken halveren het beeld meestal een paar keer
        let t = (opt.tile.clamp(TILE_MIN, TILE_MAX) / 32) * 32;
        (t, t)
    })
}

fn load(path: &Path, opt: &Options) -> Result<Arc<Loaded>, String> {
    let meta = std::fs::metadata(path).ok();
    let model = read_model(path)?;
    let info = info_of(&model)?;
    let (th, tw) = tile_for(&info, opt);
    let key = (
        path.to_string_lossy().into_owned(),
        meta.as_ref().and_then(|m| m.modified().ok()),
        meta.as_ref().map_or(0, |m| m.len()),
        th,
        tw,
    );
    if let Some(l) = CACHE.lock().unwrap().as_ref() {
        if l.key == key {
            return Ok(l.clone());
        }
    }
    let shape = match info.layout {
        Layout::Nchw => tvec!(1, info.channels, th, tw),
        Layout::Nhwc => tvec!(1, th, tw, info.channels),
    };
    let cannot = |e: TractError| {
        tr!(
            "AI-model: {a} kan niet gedraaid worden ({e}). Niet elk ONNX-model wordt ondersteund.",
            a = file_name(path),
            e = short(e)
        )
    };
    let typed = model
        .with_input_fact(0, f32::fact(&*shape).into())
        .and_then(|m| m.into_optimized())
        .map_err(cannot)?;
    let out_shape = typed
        .output_fact(0)
        .ok()
        .and_then(|f| f.shape.as_concrete().map(|s| s.to_vec()));
    let plan = typed.into_runnable().map_err(cannot)?;
    let wrong = |got: String| {
        tr!(
            "AI-model: de uitkomst van {a} heeft de vorm {a2}, niet de grootte van de invoer. Alleen modellen die een beeld van dezelfde grootte teruggeven werken.",
            a = file_name(path),
            a2 = got
        )
    };
    let Some(os) = out_shape else {
        return Err(wrong("?".into()));
    };
    let text = os
        .iter()
        .map(|v| v.to_string())
        .collect::<Vec<_>>()
        .join("×");
    let out_channels = match (info.layout, os.as_slice()) {
        (Layout::Nchw, [1, c, h, w]) if *h == th && *w == tw && (*c == 1 || *c == 3) => *c,
        (Layout::Nhwc, [1, h, w, c]) if *h == th && *w == tw && (*c == 1 || *c == 3) => *c,
        _ => return Err(wrong(text)),
    };
    let loaded = Arc::new(Loaded {
        key,
        info,
        plan,
        out_channels,
    });
    *CACHE.lock().unwrap() = Some(loaded.clone());
    Ok(loaded)
}

/// Spiegel een index terug het bereik 0..len in (voor de rand van het beeld).
fn reflect(i: isize, len: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let period = 2 * (len as isize - 1);
    let mut k = i.rem_euclid(period);
    if k >= len as isize {
        k = period - k;
    }
    k as usize
}

/// Beginpunten van de tegels langs één as.
fn starts(len: usize, tile: usize, overlap: usize) -> Vec<usize> {
    if len <= tile {
        return vec![0];
    }
    let step = tile - overlap;
    let mut v = vec![];
    let mut p = 0;
    while p + tile < len {
        v.push(p);
        p += step;
    }
    v.push(len - tile);
    v
}

/// Gewicht van een pixel in een tegel langs één as: loopt in de overlap op van 0 (de
/// buitenste pixel, waar het model geen omgeving had) naar 1, behalve aan een kant die tegen
/// de rand van het beeld ligt.
fn ramp(i: usize, tile: usize, overlap: usize, at_start: bool, at_end: bool) -> f32 {
    let mut w = 1.0f32;
    if overlap >= 2 {
        if !at_start && i < overlap {
            w = w.min(i as f32 / overlap as f32);
        }
        if !at_end && i + overlap >= tile {
            w = w.min((tile - 1 - i) as f32 / overlap as f32);
        }
    }
    w
}

/// Tijdelijke stretch voor een lineair beeld: zwartpunt en middentoon zo dat de achtergrond
/// rond 0,2 komt (dezelfde vorm als een automatische schermstretch), voor alle kanalen
/// gelijk zodat de kleur blijft.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stretch {
    black: f32,
    mid: f32,
}

fn mtf(m: f32, x: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else if x >= 1.0 {
        1.0
    } else {
        (m - 1.0) * x / ((2.0 * m - 1.0) * x - m)
    }
}

impl Stretch {
    fn measure(img: &Image) -> Self {
        let (med, mad) = crate::stats::median_mad(&img.data);
        let black = (med - 2.8 * 1.4826 * mad).clamp(0.0, 0.9);
        let m = ((med - black) / (1.0 - black)).clamp(1e-5, 0.999);
        // de middentoon die de mediaan naar 0,2 brengt
        let mid = mtf(0.2, m).clamp(1e-5, 0.5);
        Self { black, mid }
    }
    fn forward(&self, x: f32) -> f32 {
        mtf(self.mid, (x - self.black) / (1.0 - self.black))
    }
    fn inverse(&self, y: f32) -> f32 {
        mtf(1.0 - self.mid, y) * (1.0 - self.black) + self.black
    }
}

/// Draai het model over het beeld. De uitkomst heeft de vorm van het beeld.
pub fn run(img: &Image, path: &Path, opt: &Options) -> Result<Image, String> {
    ABORT.store(false, Ordering::Relaxed);
    let res = run_inner(img, path, opt);
    TOTAL.store(0, Ordering::Relaxed);
    DONE.store(0, Ordering::Relaxed);
    res
}

fn run_inner(img: &Image, path: &Path, opt: &Options) -> Result<Image, String> {
    let (w, h, ch) = (img.width, img.height, img.channels);
    if w < 8 || h < 8 || !(ch == 1 || ch == 3) {
        return Err(
            tr!("AI-model: het beeld is te klein of heeft een vreemd aantal kanalen").into(),
        );
    }
    let model = load(path, opt)?;
    let info = &model.info;
    let (th, tw) = tile_for(info, opt);
    let ov = opt.overlap.min(th.min(tw) / 3);
    let mc = info.channels;
    let n = w * h;

    let stretch = opt.stretch.then(|| Stretch::measure(img));
    // het beeld zoals het model het krijgt (0..1)
    let prep = |v: f32| -> f32 {
        let v = match &stretch {
            Some(s) => s.forward(v),
            None => v.clamp(0.0, 1.0),
        };
        if v.is_finite() {
            v
        } else {
            0.0
        }
    };
    let src: Vec<f32> = par::map_slice(&img.data, |v| prep(*v));

    // een model met één kanaal draait per kanaal van het beeld; een model met drie kanalen
    // krijgt een mono-beeld drie keer
    let passes: Vec<Vec<usize>> = match (mc, ch) {
        (1, _) => (0..ch).map(|c| vec![c]).collect(),
        (_, 1) => vec![vec![0, 0, 0]],
        _ => vec![vec![0, 1, 2]],
    };
    let ys = starts(h, th, ov);
    let xs = starts(w, tw, ov);
    let tiles: Vec<(usize, usize)> = ys
        .iter()
        .flat_map(|y| xs.iter().map(move |x| (*y, *x)))
        .collect();
    TOTAL.store(tiles.len() * passes.len(), Ordering::Relaxed);
    DONE.store(0, Ordering::Relaxed);

    let to_model = |v: f32| match opt.range {
        Range::NulEen => v,
        Range::MinEen => 2.0 * v - 1.0,
    };
    let from_model = |v: f32| match opt.range {
        Range::NulEen => v,
        Range::MinEen => 0.5 * (v + 1.0),
    };
    let oc = model.out_channels;
    let shape: Vec<usize> = match info.layout {
        Layout::Nchw => vec![1, mc, th, tw],
        Layout::Nhwc => vec![1, th, tw, mc],
    };
    // één tegel: (kanaal k, rij, kolom) → waarden van de uitvoer, als oc vlakken van th×tw
    let run_tile = |planes: &[usize], ty: usize, tx: usize| -> Result<Vec<f32>, String> {
        let mut input = vec![0f32; mc * th * tw];
        for (k, &c) in planes.iter().enumerate() {
            let plane = &src[c * n..(c + 1) * n];
            for y in 0..th {
                let sy = reflect((ty + y) as isize, h);
                for x in 0..tw {
                    let sx = reflect((tx + x) as isize, w);
                    let v = to_model(plane[sy * w + sx]);
                    let at = match info.layout {
                        Layout::Nchw => (k * th + y) * tw + x,
                        Layout::Nhwc => (y * tw + x) * mc + k,
                    };
                    input[at] = v;
                }
            }
        }
        let tensor = Tensor::from_shape(&shape, &input).map_err(short)?;
        let out = model
            .plan
            .run(tvec!(tensor.into()))
            .map_err(|e| tr!("AI-model: het rekenen is mislukt ({e})", e = short(e)))?;
        let view = out[0].try_as_plain_ram().map_err(short)?;
        let data = view.as_slice::<f32>().map_err(short)?;
        if data.len() != oc * th * tw {
            return Err(tr!("AI-model: de uitkomst heeft een onverwachte grootte").into());
        }
        let mut planes_out = vec![0f32; oc * th * tw];
        for k in 0..oc {
            for y in 0..th {
                for x in 0..tw {
                    let at = match info.layout {
                        Layout::Nchw => (k * th + y) * tw + x,
                        Layout::Nhwc => (y * tw + x) * oc + k,
                    };
                    planes_out[(k * th + y) * tw + x] = from_model(data[at]);
                }
            }
        }
        Ok(planes_out)
    };

    let mut out = Image::new(w, h, ch);
    let mut weight = vec![0f32; n];
    let batch = par::threads().max(1);
    for (pi, planes) in passes.iter().enumerate() {
        let mut acc = vec![0f32; ch * n];
        weight.iter_mut().for_each(|v| *v = 0.0);
        for group in tiles.chunks(batch) {
            if ABORT.load(Ordering::Relaxed) {
                return Err(tr!("AI-model: gestopt").into());
            }
            let results = par::map(group.len(), 1, |i| {
                let r = run_tile(planes, group[i].0, group[i].1);
                DONE.fetch_add(1, Ordering::Relaxed);
                r
            });
            for (&(ty, tx), r) in group.iter().zip(results) {
                let r = r?;
                for y in 0..th.min(h) {
                    let wy = ramp(y, th, ov, ty == 0, ty + th >= h);
                    for x in 0..tw.min(w) {
                        let wt = wy * ramp(x, tw, ov, tx == 0, tx + tw >= w);
                        let at = (ty + y) * w + tx + x;
                        weight[at] += wt;
                        let t = y * tw + x;
                        match (mc, ch) {
                            // per kanaal: deze ronde vult alleen kanaal `pi`
                            (1, _) => acc[pi * n + at] += wt * r[t],
                            // mono-beeld door een kleurmodel: gemiddelde van de uitvoer
                            (_, 1) => {
                                let v =
                                    (0..oc).map(|k| r[k * th * tw + t]).sum::<f32>() / oc as f32;
                                acc[at] += wt * v;
                            }
                            _ => {
                                for c in 0..3 {
                                    let k = if oc == 3 { c } else { 0 };
                                    acc[c * n + at] += wt * r[k * th * tw + t];
                                }
                            }
                        }
                    }
                }
            }
        }
        let filled: Vec<usize> = match (mc, ch) {
            (1, _) => vec![pi],
            _ => (0..ch).collect(),
        };
        for c in filled {
            for i in 0..n {
                let wt = weight[i];
                out.data[c * n + i] = if wt > 0.0 {
                    acc[c * n + i] / wt
                } else {
                    src[c * n + i]
                };
            }
        }
    }

    // terug naar de schaal van het beeld. Alleen het verschil dat het model maakte gaat
    // terug: waar het model niets veranderde, blijft het beeld precies wat het was (ook
    // waarden onder het zwartpunt of boven 1).
    let back = |v: f32| match &stretch {
        Some(s) => s.inverse(v.clamp(0.0, 1.0)),
        None => v,
    };
    for ((o, &orig), &fed) in out.data.iter_mut().zip(&img.data).zip(&src) {
        let v = orig + back(*o) - back(fed);
        *o = if v.is_finite() { v } else { orig };
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_axis() {
        assert_eq!(starts(100, 256, 32), vec![0]);
        assert_eq!(starts(256, 256, 32), vec![0]);
        let s = starts(600, 256, 32);
        assert_eq!(s.first(), Some(&0));
        assert_eq!(s.last(), Some(&(600 - 256)));
        for p in s.windows(2) {
            assert!(p[1] - p[0] <= 256 - 32, "{s:?}");
        }
    }

    #[test]
    fn reflect_stays_inside() {
        assert_eq!(reflect(-1, 10), 1);
        assert_eq!(reflect(10, 10), 8);
        assert_eq!(reflect(3, 10), 3);
        assert_eq!(reflect(25, 4), 1);
        assert_eq!(reflect(7, 1), 0);
    }

    #[test]
    fn stretch_can_be_undone() {
        let mut img = Image::new(64, 64, 1);
        for (i, v) in img.data.iter_mut().enumerate() {
            *v = 0.01 + 0.002 * ((i * 37 % 101) as f32 / 101.0);
        }
        img.data[100] = 0.8;
        let s = Stretch::measure(&img);
        let mid = s.forward(crate::stats::median(&img.data));
        assert!((mid - 0.2).abs() < 0.02, "{mid}");
        for &v in &[0.0105f32, 0.012, 0.05, 0.3, 0.8] {
            let back = s.inverse(s.forward(v));
            assert!((back - v).abs() < 2e-4 * v.max(0.05), "{v} → {back}");
        }
    }
}
