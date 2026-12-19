//! Snelheidsmeting (`nachtwacht-cli snelheid`): synthetische, vaste testbeelden en de tijd
//! van elke stap. Dezelfde meting geeft de cijfers vóór en na een optimalisatie.

use crate::debayer::{self, Bayer, Method};
use crate::image::Image;
use crate::mask::MaskType;
use crate::workflow::{FlowState, Kind, Step, Task};
use crate::{calibrate, cr2, display, fits, par, region, register, stack, stars, stretch};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Eén meting.
#[derive(Debug, Clone)]
pub struct Measurement {
    pub name: String,
    pub seconds: f64,
    /// Megapixels die de stap verwerkte (beeldgrootte).
    pub megapixels: f64,
    /// Opmerking (bv. waarom overgeslagen).
    pub note: String,
    /// Vingerafdruk van de uitkomst (FNV-1a over de bits), om te controleren dat een
    /// optimalisatie niets verandert.
    pub hash: Option<u64>,
    /// Extra geheugen (MB) op het hoogtepunt van de meting, boven wat er vóór in gebruik
    /// was (alleen Linux: VmHWM na het terugzetten via /proc/self/clear_refs).
    pub peak_mb: Option<f64>,
}

impl Measurement {
    pub fn mp_per_s(&self) -> f64 {
        if self.seconds > 0.0 {
            self.megapixels / self.seconds
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Megapixels van het testbeeld (standaard 20, zoals een Canon 6D).
    pub mp: f64,
    /// Alleen metingen waarvan de naam met een van deze begint (leeg = alles).
    pub only: Vec<String>,
    /// Map voor tijdelijke bestanden (FITS, CR2, stapel).
    pub dir: PathBuf,
    /// Aantal frames voor de kleine stapel.
    pub frames: usize,
}

/// Breedte en hoogte bij `mp` megapixels in de verhouding 3:2, hoogte een veelvoud van 16
/// (20 MP geeft 5472×3648, zoals een Canon 6D).
pub fn size_for(mp: f64) -> (usize, usize) {
    let h = ((mp * 1e6 / 1.5).sqrt() as usize / 16 * 16).max(16);
    let w = h * 3 / 2;
    (w, h)
}

/// FNV-1a over 32-bit woorden.
pub fn hash_words(words: impl IntoIterator<Item = u32>) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for w in words {
        for b in w.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    h
}

pub fn hash_f32(v: &[f32]) -> u64 {
    hash_words(v.iter().map(|x| x.to_bits()))
}

pub fn hash_image(img: &Image) -> u64 {
    hash_words(
        [img.width as u32, img.height as u32, img.channels as u32]
            .into_iter()
            .chain(img.data.iter().map(|x| x.to_bits())),
    )
}

fn hash_bytes(v: &[u8]) -> u64 {
    hash_words(v.iter().map(|b| *b as u32))
}

/// Vaste pseudo-willekeur (xorshift).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Bij benadering normaal verdeeld (som van vier uniforme getallen).
    fn gauss(&mut self) -> f32 {
        (self.next() + self.next() + self.next() + self.next() - 2.0) * 1.732
    }
}

/// Synthetisch lineair kleurbeeld: gradiënt, een nevel, sterren en ruis. Met `dx, dy` een
/// verschoven opname van hetzelfde veld (voor uitlijnen en stapelen).
pub fn synthetic(w: usize, h: usize, channels: usize, seed: u64, dx: f32, dy: f32) -> Image {
    let mut img = Image::new(w, h, channels);
    let tint = [1.0f32, 0.85, 0.7];
    let (cx, cy, r) = (w as f32 * 0.55, h as f32 * 0.45, w.min(h) as f32 * 0.25);
    for c in 0..channels {
        let t = tint[c.min(2)];
        par::rows_mut(img.plane_mut(c), w, 64, |y0, band| {
            let mut rng = Rng(0x9E3779B97F4A7C15 ^ seed ^ ((y0 as u64 + 1) << 20) ^ c as u64);
            for (i, v) in band.iter_mut().enumerate() {
                let (x, y) = ((i % w) as f32 - dx, (y0 + i / w) as f32 - dy);
                let grad = 0.04 + 0.02 * x / w as f32 + 0.01 * y / h as f32;
                let d2 = ((x - cx).powi(2) + (y - cy).powi(2)) / (r * r);
                let neb = 0.06 * t * (-d2).exp() * (1.0 + 0.3 * (x * 0.01).sin());
                *v = grad * t + neb + 0.004 * rng.gauss();
            }
        });
    }
    // sterren: vaste posities, voor alle kanalen
    let mut rng = Rng(0xD1B54A32D192ED03);
    let n_stars = (w * h / 6000).max(50);
    let positions: Vec<(f32, f32, f32)> = (0..n_stars)
        .map(|_| {
            let a = rng.next();
            (
                rng.next() * w as f32,
                rng.next() * h as f32,
                0.02 + 0.6 * a * a * a,
            )
        })
        .collect();
    for c in 0..channels {
        let p = img.plane_mut(c);
        for (x, y, amp) in &positions {
            stars::add_gaussian(p, w, h, x + dx, y + dy, amp * tint[c.min(2)].sqrt(), 3.0);
        }
    }
    img
}

/// Mozaïek (RGGB) uit een kleurbeeld.
pub fn mosaic(img: &Image) -> Vec<f32> {
    let b = Bayer([0, 1, 1, 2]);
    let (w, h) = (img.width, img.height);
    par::fill(w * h, par::CHUNK, |i0, part: &mut [f32]| {
        for (k, v) in part.iter_mut().enumerate() {
            let i = i0 + k;
            let (x, y) = (i % w, i / w);
            *v = img.plane(b.color(x, y) as usize)[i];
        }
    })
}

fn meas(name: &str, seconds: f64, megapixels: f64, note: String, hash: Option<u64>) -> Measurement {
    Measurement {
        name: name.to_string(),
        seconds,
        megapixels,
        note,
        hash,
        peak_mb: LAST_PEAK.lock().ok().and_then(|mut p| p.take()),
    }
}

/// Piekgeheugen van de laatste [`timed`].
static LAST_PEAK: std::sync::Mutex<Option<f64>> = std::sync::Mutex::new(None);

/// Waarde in kB van een regel uit /proc/self/status (Linux).
fn proc_kb(key: &str) -> Option<f64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with(key))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

/// Huidig en hoogste geheugengebruik van het proces (MB), alleen op Linux.
pub fn memory_mb() -> Option<(f64, f64)> {
    Some((proc_kb("VmRSS:")? / 1024.0, proc_kb("VmHWM:")? / 1024.0))
}

fn timed<R>(f: impl FnOnce() -> R) -> (f64, R) {
    // hoogtepunt terugzetten naar het huidige gebruik (Linux), dan meten
    let base = std::fs::write("/proc/self/clear_refs", "5")
        .ok()
        .and_then(|_| proc_kb("VmRSS:"));
    let t0 = Instant::now();
    let r = f();
    let secs = t0.elapsed().as_secs_f64();
    let peak = base.and_then(|b| Some((proc_kb("VmHWM:")? - b).max(0.0) / 1024.0));
    if let Ok(mut p) = LAST_PEAK.lock() {
        *p = peak;
    }
    (secs, r)
}

/// Voer de metingen uit; `report` krijgt elke meting zodra hij klaar is, `log` voortgang.
pub fn run(
    o: &Options,
    mut report: impl FnMut(&Measurement),
    mut log: impl FnMut(&str),
) -> Result<Vec<Measurement>, String> {
    std::fs::create_dir_all(&o.dir).map_err(|e| format!("{}: {e}", o.dir.display()))?;
    let (w, h) = size_for(o.mp);
    let mp = (w * h) as f64 / 1e6;
    let want =
        |name: &str| o.only.is_empty() || o.only.iter().any(|p| name.starts_with(p.as_str()));
    let mut out: Vec<Measurement> = vec![];
    let mut push = |m: Measurement| {
        report(&m);
        out.push(m);
    };

    log(&format!("testbeeld {w}×{h} ({mp:.1} MP, 3 kanalen) maken…"));
    let linear = synthetic(w, h, 3, 1, 0.0, 0.0);
    let mut stretched = linear.clone();
    stretch::auto_stretch(&mut stretched, false, 0.2);

    // --- werkstroomstappen --------------------------------------------------------------
    let mut star_state: Option<FlowState> = None;
    for k in Kind::ALL {
        let name = format!("stap:{}", k.key());
        if !want(&name) && !(k == Kind::SterrenWeg && want("stap:sterren-terug")) {
            continue;
        }
        let input_linear = k.wants_linear() != Some(false);
        let input = if input_linear { &linear } else { &stretched };
        let step = match bench_step(k, o, input) {
            Ok(s) => s,
            Err(e) => {
                push(meas(&name, 0.0, mp, e, None));
                continue;
            }
        };
        let mut st = match (k, &star_state) {
            (Kind::SterrenTerug, Some(s)) => s.clone(),
            _ => FlowState::new(input_linear),
        };
        log(&format!("{name}…"));
        let (secs, res) = timed(|| step.apply(input, &mut st, 1.0));
        if k == Kind::SterrenWeg {
            star_state = Some(st.without_info());
        }
        if want(&name) {
            let hash = res.as_ref().ok().map(hash_image);
            push(meas(&name, secs, mp, res.err().unwrap_or_default(), hash));
        }
    }

    // --- maskers ------------------------------------------------------------------------
    for t in MaskType::ALL {
        let name = format!("masker:{}", t.key());
        if !want(&name) {
            continue;
        }
        log(&format!("{name}…"));
        let m = t.default_mask();
        let (secs, r) = timed(|| m.build(&linear, true, 1.0));
        push(meas(&name, secs, mp, String::new(), Some(hash_f32(&r))));
    }
    if want("masker:mengen") {
        let mask = MaskType::Helderheid
            .default_mask()
            .build(&linear, true, 1.0);
        let (secs, r) = timed(|| crate::mask::blend(&linear, &stretched, &mask));
        push(meas(
            "masker:mengen",
            secs,
            mp,
            String::new(),
            Some(hash_image(&r)),
        ));
    }

    // --- scherm -------------------------------------------------------------------------
    let work = shrink_for_screen(&linear);
    let wmp = work.plane_len() as f64 / 1e6;
    let screen: [(&str, &Image, bool, f64); 4] = [
        ("scherm:stf-8bit-vol", &linear, false, mp),
        ("scherm:stf-8bit-vol-oud", &linear, true, mp),
        ("scherm:stf-8bit-werkbeeld", &work, false, wmp),
        ("scherm:stf-8bit-werkbeeld-oud", &work, true, wmp),
    ];
    for (name, img, old, m) in screen {
        if !want(name) {
            continue;
        }
        log(&format!("{name}…"));
        let (secs, r) = timed(|| {
            if old {
                // zoals de app tot en met 0.21 rekende: alles na elkaar, exacte MTF
                let params: Vec<_> = (0..img.channels)
                    .map(|c| stretch::auto_stf(img.plane(c), -2.8, 0.2))
                    .collect();
                display::render_rgba_reference(img, Some(&params), false)
            } else {
                let params = display::screen_params(img, false);
                display::render_rgba(img, Some(&params), false)
            }
        });
        let note = if old {
            "referentie: zoals vóór 0.22"
        } else {
            ""
        };
        push(meas(name, secs, m, note.into(), Some(hash_bytes(&r))));
    }
    // --- preview op volle resolutie: alleen het venster rekenen ---------------------------
    if want("preview:venster") {
        log("preview:venster…");
        let tasks: Vec<Task> = [
            Kind::Ruis,
            Kind::Stretch,
            Kind::LokaalContrast,
            Kind::Curven,
        ]
        .map(|k| Task::from(k.default_step()))
        .into();
        // werkbeelden zoals in de app: dezelfde stappen op het verkleinde beeld
        let scale = linear.width as f32 / work.width as f32;
        let mut states = vec![work.clone()];
        let mut st = FlowState::new(true);
        for t in &tasks {
            let next = t.apply(states.last().unwrap(), &mut st, scale)?;
            states.push(next);
        }
        let win = region::window(w, h, [0.4, 0.4, 0.6, 0.6], &tasks, 0);
        let (secs, r) = timed(|| region::run(&linear, true, &win, &states, &tasks));
        let (res, _) = r.map_err(|(i, e)| format!("stap {}: {e}", i + 1))?;
        let shown = win.view(&res.last().unwrap().0);
        let outer = res[0].0.plane_len() as f64 / 1e6;
        push(meas(
            "preview:venster",
            secs,
            outer,
            format!(
                "ruis, stretch, lokaal contrast, curven; regio {}×{} px, venster {}×{} px",
                shown.width, shown.height, res[0].0.width, res[0].0.height
            ),
            Some(hash_image(&shown)),
        ));
    }
    for (name, old) in [("scherm:rgb8", false), ("scherm:rgb8-oud", true)] {
        if !want(name) {
            continue;
        }
        let (secs, r) = timed(|| {
            if old {
                stretched.to_rgb8()
            } else {
                display::to_rgb8(&stretched)
            }
        });
        let note = if old {
            "referentie: Image::to_rgb8"
        } else {
            ""
        };
        push(meas(name, secs, mp, note.into(), Some(hash_bytes(&r))));
    }

    // --- bestanden ----------------------------------------------------------------------
    let fits_path = o.dir.join("snelheid.fits");
    if want("fits:schrijven") || want("fits:lezen") {
        log("fits…");
        let (secs, r) = timed(|| fits::write(&fits_path, &linear, None));
        r.map_err(|e| e.to_string())?;
        if want("fits:schrijven") {
            let bytes = std::fs::read(&fits_path).unwrap_or_default();
            push(meas(
                "fits:schrijven",
                secs,
                mp,
                String::new(),
                Some(hash_bytes(&bytes)),
            ));
        }
        if want("fits:lezen") {
            let (secs, r) = timed(|| fits::read(&fits_path));
            let (img, _) = r.map_err(|e| e.to_string())?;
            push(meas(
                "fits:lezen",
                secs,
                mp,
                String::new(),
                Some(hash_image(&img)),
            ));
        }
        let _ = std::fs::remove_file(&fits_path);
    }
    let cfa = mosaic(&linear);
    if want("cr2:decoderen") {
        log("cr2 maken…");
        // ruw beeld met een rand zoals bij de 6D (actief gebied iets kleiner)
        let (rw, rh) = (w + 96, h + 60);
        let raw: Vec<u16> = (0..rw * rh)
            .map(|i| {
                let (x, y) = (i % rw, i / rw);
                if (84..84 + w).contains(&x) && (50..50 + h).contains(&y) {
                    let v = cfa[(y - 50) * w + (x - 84)];
                    (2048.0 + v.clamp(0.0, 1.0) * 12000.0) as u16
                } else {
                    2048
                }
            })
            .collect();
        let active = [84u16, 50, (84 + w) as u16, (50 + h) as u16];
        if rw <= u16::MAX as usize && rh <= u16::MAX as usize {
            let (bytes, _) = cr2::synth::make_cr2_from(rw, rh, active, raw);
            log("cr2:decoderen…");
            let (secs, r) = timed(|| cr2::decode(&bytes));
            let (note, hash) = match r {
                Ok((img, _)) => (
                    "synthetisch CR2 (vaste codes, geen echte Canon-tabellen)".to_string(),
                    Some(hash_image(&img)),
                ),
                Err(e) => (e.to_string(), None),
            };
            push(meas("cr2:decoderen", secs, mp, note, hash));
        }
    }

    // --- voorbewerking ------------------------------------------------------------------
    for (name, m) in [
        ("debayer:mhc", Method::Mhc),
        ("debayer:bilineair", Method::Bilinear),
        ("debayer:superpixel", Method::SuperPixel),
    ] {
        if !want(name) {
            continue;
        }
        log(&format!("{name}…"));
        let (secs, r) = timed(|| debayer::debayer(&cfa, w, h, Bayer([0, 1, 1, 2]), m));
        push(meas(name, secs, mp, String::new(), Some(hash_image(&r))));
    }
    if want("kalibreren") {
        log("kalibreren…");
        let mono = |f: &(dyn Fn(usize) -> f32 + Sync)| {
            let mut img = Image::new(w, h, 1);
            par::chunks_mut(&mut img.data, par::CHUNK, |i0, part| {
                for (k, v) in part.iter_mut().enumerate() {
                    *v = f(i0 + k);
                }
            });
            img
        };
        let masters = calibrate::Masters {
            bias: Some(mono(&|i| 0.03 + 0.0005 * ((i * 7) % 13) as f32)),
            dark: Some(mono(&|i| 0.032 + 0.001 * ((i * 11) % 17) as f32)),
            flat: Some(mono(&|i| {
                let (x, y) = (
                    (i % w) as f32 / w as f32 - 0.5,
                    (i / w) as f32 / h as f32 - 0.5,
                );
                1.0 - 0.3 * (x * x + y * y)
            })),
            optimize: true,
        };
        let mut light = Image {
            width: w,
            height: h,
            channels: 1,
            data: cfa.clone(),
        };
        let (secs, r) = timed(|| masters.calibrate(&mut light));
        let ks = r.map_err(|e| e.to_string())?;
        push(meas(
            "kalibreren",
            secs,
            mp,
            format!("bias, dark met schaling (k = {:.4}), flat", ks[0]),
            Some(hash_image(&light)),
        ));
    }
    drop(cfa);
    let lum = stars::luminance(&linear);
    let mut found = vec![];
    if want("sterren:zoeken") || want("uitlijnen") {
        log("sterren:zoeken…");
        let (secs, r) = timed(|| stars::detect(&lum, w, h, &stars::DetectOptions::default()));
        found = r;
        if want("sterren:zoeken") {
            let hash =
                hash_words(found.iter().flat_map(|s| {
                    [s.x, s.y, s.flux, s.peak, s.fwhm, s.roundness].map(f32::to_bits)
                }));
            push(meas(
                "sterren:zoeken",
                secs,
                mp,
                format!("{} sterren", found.len()),
                Some(hash),
            ));
        }
    }
    if want("uitlijnen") {
        log("uitlijnen…");
        let moved: Vec<stars::Star> = found
            .iter()
            .map(|s| {
                let mut t = *s;
                t.x += 7.3;
                t.y -= 4.1;
                t
            })
            .collect();
        let (secs, r) =
            timed(|| register::register(&found, &moved, &register::RegisterOptions::default()));
        let (note, hash) = match r {
            Some(r) => {
                let t = r.transform;
                let words = [t.a, t.b, t.c, t.d, t.e, t.f]
                    .into_iter()
                    .flat_map(|v| {
                        let b = v.to_bits();
                        [b as u32, (b >> 32) as u32]
                    })
                    .collect::<Vec<_>>();
                (
                    format!("{} gekoppeld, rms {:.3} px", r.matched, r.rms),
                    Some(hash_words(words)),
                )
            }
            None => ("mislukt".into(), None),
        };
        push(meas("uitlijnen", secs, mp, note, hash));
    }
    drop(lum);
    drop(linear);
    drop(stretched);

    if want("stapelen") && o.frames >= 2 {
        let (sw, shh) = size_for(o.mp / 4.0);
        log(&format!("stapel van {} frames {sw}×{shh} maken…", o.frames));
        let paths: Vec<PathBuf> = (0..o.frames)
            .map(|i| {
                let p = o.dir.join(format!("snelheid-sub{i:02}.fits"));
                let (dx, dy) = ((i as f32 * 3.7) % 11.0 - 5.0, (i as f32 * 5.3) % 9.0 - 4.0);
                let img = synthetic(sw, shh, 3, 100 + i as u64, dx, dy);
                fits::write(&p, &img, None).map(|_| p)
            })
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        log("stapelen…");
        let (secs, r) = timed(|| stack::stack(&paths, &stack::StackOptions::default(), |_| {}));
        let (note, hash) = match r {
            Ok(s) => (
                format!(
                    "{} frames van {:.1} MP, {} gebruikt",
                    o.frames,
                    (sw * shh) as f64 / 1e6,
                    s.frames.iter().filter(|f| f.skipped.is_none()).count()
                ),
                Some(hash_image(&s.integration.image)),
            ),
            Err(e) => (e.to_string(), None),
        };
        for p in &paths {
            let _ = std::fs::remove_file(p);
        }
        let total = (sw * shh) as f64 / 1e6 * o.frames as f64;
        push(meas("stapelen", secs, total, note, hash));
    }
    Ok(out)
}

/// Werkbeeld zoals Bewerken het toont (langste zijde ≤ 1200, gemiddelde over blokken).
fn shrink_for_screen(img: &Image) -> Image {
    let f = img.width.max(img.height).div_ceil(1200).max(1);
    let (w, h) = (img.width / f, img.height / f);
    let mut out = Image::new(w, h, img.channels);
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            for x in 0..w {
                let mut s = 0f32;
                for yy in y * f..(y + 1) * f {
                    s += src[yy * img.width + x * f..yy * img.width + (x + 1) * f]
                        .iter()
                        .sum::<f32>();
                }
                dst[y * w + x] = s / (f * f) as f32;
            }
        }
    }
    out
}

/// De standaardstap van `k`; stappen die bestanden nodig hebben krijgen tijdelijke FITS
/// uit het testbeeld.
fn bench_step(k: Kind, o: &Options, input: &Image) -> Result<Step, String> {
    let mut step = k.default_step();
    let write = |name: &str, plane: usize| -> Result<String, String> {
        let p: &Path = &o.dir.join(name);
        let mono = Image {
            width: input.width,
            height: input.height,
            channels: 1,
            data: input.plane(plane.min(input.channels - 1)).to_vec(),
        };
        fits::write(p, &mono, None).map_err(|e| e.to_string())?;
        Ok(p.display().to_string())
    };
    match k {
        Kind::Combineren => {
            use crate::channels::Slot;
            for (slot, name, plane) in [
                (Slot::Ha, "snelheid-ha.fits", 0),
                (Slot::Oiii, "snelheid-oiii.fits", 1),
                (Slot::Sii, "snelheid-sii.fits", 2),
            ] {
                step.set_combine_source(slot, write(name, plane)?);
            }
        }
        Kind::Lrgb => {
            let path = write("snelheid-l.fits", 1)?;
            if let Step::Lrgb { l, .. } = &mut step {
                *l = path;
            }
        }
        _ => {}
    }
    Ok(step)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elke gemeten stap (werkstroom, maskers, scherm, FITS, CR2, debayer, kalibreren,
    /// sterren, uitlijnen, stapelen) geeft met 1 thread bit voor bit hetzelfde als met 4.
    /// Het beeld is groot genoeg voor meerdere stukken per vlak.
    #[test]
    fn same_result_for_any_thread_count() {
        let run_with = |t: usize| {
            let dir = tempfile::tempdir().unwrap();
            let o = Options {
                mp: 0.05,
                only: vec![],
                dir: dir.path().to_path_buf(),
                frames: 2,
            };
            par::with_threads(t, || run(&o, |_| {}, |_| {}).unwrap())
        };
        let one = run_with(1);
        let four = run_with(4);
        assert_eq!(one.len(), four.len());
        for (a, b) in one.iter().zip(&four) {
            assert_eq!(a.name, b.name);
            assert!(
                a.hash.is_some() || !a.note.is_empty(),
                "{}: geen uitkomst",
                a.name
            );
            assert_eq!(a.hash, b.hash, "{}: 1 en 4 threads verschillen", a.name);
        }
    }
}
