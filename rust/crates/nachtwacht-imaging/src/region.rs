//! Een werkstroomstap op een uitsnede (preview) op volle resolutie, zo dat de uitkomst
//! overeenkomt met hetzelfde stuk van het hele bewerkte beeld.
//!
//! De meeste stappen werken lokaal (ruis, verscherpen, curven, verzadiging, lokaal contrast,
//! sterren kleiner) en kunnen gewoon op de uitsnede draaien. Stappen die statistiek van het
//! hele beeld gebruiken, krijgen die van het (verkleinde) werkbeeld op hetzelfde punt in de
//! historie:
//!
//! * **automatische stretch**: de zwart- en middentonenpunten per kanaal komen uit het
//!   werkbeeld (dus een histogramstap met die waarden);
//! * **achtergrond**: het gladde achtergrondmodel van het werkbeeld wordt bilineair naar de
//!   uitsnede overgezet en afgetrokken;
//! * **kleurbalans**: de verschuiving per kanaal (achtergrond neutraal) komt uit het
//!   werkbeeld; witbalans en groen weg zijn per pixel;
//! * **maskers**: de schermstretch voor lineaire data komt uit het werkbeeld;
//! * **gradiënt (steunpunten)**: de spline wordt op het werkbeeld gepast (met dezelfde of
//!   automatisch gekozen punten) en het model bilineair naar de uitsnede overgezet;
//! * **kleurkalibratie**: de factoren zijn per pixel, de achtergrondmediaan voor "neutraal"
//!   komt uit het werkbeeld.
//!
//! Sterren weg/terug, deconvolutie en NLM draaien op de uitsnede zelf; de apart gezette
//! sterren van een preview zijn die van de uitsnede (in de [`FlowState`] van de preview).
//!
//! Masked stretch en HDR-stretch draaien op de uitsnede zelf en kunnen iets afwijken; de
//! functie meldt dat met `approx = true`.

use crate::bgspline;
use crate::image::Image;
use crate::workflow::{
    gradient_samples, neutralize_to_green, scale_channels, FlowState, Step, StepInfo, StretchKind,
    Task,
};
use crate::{stats, stretch};

/// Uitsnede in genormaliseerde coördinaten van het hele beeld: [x0, y0, x1, y1].
pub type Region = [f32; 4];

/// Snijd `region` uit `img` (hele pixels; minstens 8×8).
pub fn crop(img: &Image, r: Region) -> Image {
    let (x0, y0, x1, y1) = pixel_bounds(img.width, img.height, r);
    crop_px(img, x0, y0, x1, y1)
}

/// Pixelgrenzen (x0, y0, x1, y1) van een regio, binnen het beeld en minstens 8 px.
pub fn pixel_bounds(w: usize, h: usize, r: Region) -> (usize, usize, usize, usize) {
    let fx = |v: f32| ((v.clamp(0.0, 1.0)) * w as f32).round() as usize;
    let fy = |v: f32| ((v.clamp(0.0, 1.0)) * h as f32).round() as usize;
    let (mut x0, mut x1) = (fx(r[0].min(r[2])), fx(r[0].max(r[2])));
    let (mut y0, mut y1) = (fy(r[1].min(r[3])), fy(r[1].max(r[3])));
    let min = 8.min(w).min(h);
    if x1 - x0 < min {
        x1 = (x0 + min).min(w);
        x0 = x1 - min;
    }
    if y1 - y0 < min {
        y1 = (y0 + min).min(h);
        y0 = y1 - min;
    }
    (x0, y0, x1, y1)
}

/// Het stuk dat een preview doorrekent (`outer`, met marge) en het stuk dat je ziet
/// (`inner`: pixels binnen de uitsnede `outer`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// Uitsnede met marge, precies op hele pixels (genormaliseerd).
    pub outer: Region,
    /// x0, y0, x1, y1 van het zichtbare stuk binnen de uitsnede `outer`.
    pub inner: [usize; 4],
}

impl Window {
    /// Een venster zonder marge (oude previews, tests).
    pub fn plain(w: usize, h: usize, region: Region) -> Self {
        let (x0, y0, x1, y1) = pixel_bounds(w, h, region);
        Self {
            outer: exact(w, h, x0, y0, x1, y1),
            inner: [0, 0, x1 - x0, y1 - y0],
        }
    }

    /// Het zichtbare stuk van een beeld ter grootte van `outer`. Een beeld van een andere
    /// grootte komt ongewijzigd terug.
    pub fn view(&self, img: &Image) -> Image {
        let [x0, y0, x1, y1] = self.inner;
        if x1 > img.width
            || y1 > img.height
            || (x0 == 0 && y0 == 0 && x1 == img.width && y1 == img.height)
        {
            return img.clone();
        }
        crop_px(img, x0, y0, x1, y1)
    }
}

/// Genormaliseerde regio die met [`pixel_bounds`] precies deze pixels geeft.
fn exact(w: usize, h: usize, x0: usize, y0: usize, x1: usize, y1: usize) -> Region {
    [
        x0 as f32 / w as f32,
        y0 as f32 / h as f32,
        x1 as f32 / w as f32,
        y1 as f32 / h as f32,
    ]
}

/// Snijd pixels x0..x1 × y0..y1 uit.
fn crop_px(img: &Image, x0: usize, y0: usize, x1: usize, y1: usize) -> Image {
    let (w, h) = (x1 - x0, y1 - y0);
    let mut out = Image::new(w, h, img.channels);
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            dst[y * w..(y + 1) * w]
                .copy_from_slice(&src[(y0 + y) * img.width + x0..(y0 + y) * img.width + x1]);
        }
    }
    out
}

/// Hoe ver (pixels op volle resolutie) een stap om een pixel heen kijkt. `tile` > 0: de
/// stap werkt in een vast raster van tegels vanaf de linkerbovenhoek (CLAHE); het venster
/// moet dan op dat raster beginnen en eindigen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Footprint {
    pub px: usize,
    pub tile: usize,
}

/// Voetafdruk van een taak (stap plus masker) op volle resolutie.
pub fn footprint(task: &Task) -> Footprint {
    let layers = |n: usize| 1usize << n.min(10);
    let mut f = match &task.step {
        Step::Ruis {
            drempels,
            kleurruis,
            ..
        } => {
            let n = if *kleurruis {
                drempels.len().max(5)
            } else {
                drempels.len()
            };
            Footprint {
                px: layers(n),
                tile: 0,
            }
        }
        Step::Verscherpen { versterking } => Footprint {
            px: layers(versterking.len()),
            tile: 0,
        },
        // sterrenmasker (3 lagen, 2× verbreden, 3×3 vervagen) en tot 5× een 3×3-minimum
        Step::SterrenKleiner { .. } => Footprint { px: 16, tile: 0 },
        Step::LokaalContrast { straal, .. } => {
            let tile = (2 * (*straal).max(8)).max(8);
            Footprint { px: tile, tile }
        }
        Step::RuisNlm { .. } => Footprint { px: 32, tile: 0 },
        Step::Deconvolutie { .. } => Footprint { px: 128, tile: 0 },
        // genoeg omgeving voor het netwerk; de tegels zelf liggen op een preview anders
        Step::AiModel { .. } => Footprint { px: 64, tile: 0 },
        Step::SterrenWeg {
            rand, max_grootte, ..
        } => Footprint {
            px: (max_grootte.max(0.0) + rand.max(0.0)).ceil() as usize + 16,
            tile: 0,
        },
        Step::Stretch(StretchKind::Hdr { .. }) => Footprint { px: 64, tile: 0 },
        _ => Footprint::default(),
    };
    if let Some(m) = &task.masker {
        f.px += mask_footprint(&m.soort);
    }
    f
}

fn mask_footprint(m: &crate::mask::MaskKind) -> usize {
    use crate::mask::MaskKind;
    let blur = |s: f32| {
        if s < 0.3 {
            0
        } else {
            (s * 3.0).ceil() as usize
        }
    };
    match m {
        MaskKind::Helderheid { vervagen, .. } | MaskKind::Bereik { vervagen, .. } => {
            blur(*vervagen)
        }
        MaskKind::Sterren {
            lagen,
            groei,
            vervagen,
            ..
        } => (1usize << (*lagen).clamp(1, 6)) + groei + blur(*vervagen),
        MaskKind::Kleur { .. } => 0,
        MaskKind::Getekend { vervagen, .. } => blur(*vervagen),
    }
}

/// Stappen waarvan de uitkomst op een uitsnede zichtbaar kan afwijken van het hele beeld,
/// ook met marge: ze meten iets over (een groot deel van) het beeld dat het werkbeeld niet
/// kan leveren (PSF, sterdetectie, rijmediaan, kanaalniveaus) of werken niet per pixel.
pub fn approximate(step: &Step) -> bool {
    matches!(
        step,
        Step::Stretch(StretchKind::Masked { .. })
            | Step::Stretch(StretchKind::Hdr { .. })
            | Step::Banding { .. }
            | Step::Deconvolutie { .. }
            | Step::SterrenWeg { .. }
            | Step::Dualband { .. }
            | Step::Bijsnijden { .. }
            | Step::Orientatie { .. }
            | Step::Retoucheren { .. }
            | Step::PixelMath { .. }
            | Step::AiModel { .. }
    )
}

/// Venster voor een preview van `region` (beeld `w`×`h`) door `tasks`, met `extra` pixels
/// ruimte voor de stap die je nog aan het instellen bent. Van achter naar voren: elke stap
/// heeft het venster van de stap erna nodig plus zijn eigen voetafdruk.
pub fn window(w: usize, h: usize, region: Region, tasks: &[Task], extra: usize) -> Window {
    let (ix0, iy0, ix1, iy1) = pixel_bounds(w, h, region);
    let (mut x0, mut y0, mut x1, mut y1) = (ix0, iy0, ix1, iy1);
    let mut grow = |px: usize, tile: usize| {
        x0 = x0.saturating_sub(px);
        y0 = y0.saturating_sub(px);
        x1 = (x1 + px).min(w);
        y1 = (y1 + px).min(h);
        if tile > 0 {
            x0 -= x0 % tile;
            y0 -= y0 % tile;
            x1 = (x1.div_ceil(tile) * tile).min(w);
            y1 = (y1.div_ceil(tile) * tile).min(h);
        }
    };
    grow(extra, 0);
    for t in tasks.iter().rev() {
        let f = footprint(t);
        grow(f.px, f.tile);
    }
    Window {
        outer: exact(w, h, x0, y0, x1, y1),
        inner: [ix0 - x0, iy0 - y0, ix1 - x0, iy1 - y0],
    }
}

/// Toestanden na 0..=n stappen en of er een stap bij zat die kan afwijken.
pub type States = (Vec<(Image, FlowState)>, bool);

/// Alle toestanden van een preview: het venster van het volle beeld door elke stap van
/// `tasks` (`work[i]` is het werkbeeld vóór stap `i`, `work[i + 1]` erna als dat er is).
/// Bijsnijden geldt voor het hele beeld en slaat de preview over. Geeft de toestanden (ter
/// grootte van `win.outer`) en of er een stap bij zat die kan afwijken.
pub fn run(
    full: &Image,
    linear: bool,
    win: &Window,
    work: &[Image],
    tasks: &[Task],
) -> Result<States, (usize, String)> {
    let mut cur = crop(full, win.outer);
    let mut st = FlowState::new(linear);
    let mut approx = false;
    let mut out = vec![(cur.clone(), st.clone())];
    for (i, t) in tasks.iter().enumerate() {
        approx |= approximate(&t.step);
        if !t.step.whole_image_only() {
            let res = apply_in_region(t, &cur, &mut st, win.outer, &work[i], work.get(i + 1))
                .map_err(|e| (i, e))?;
            approx |= res.approx;
            cur = res.image;
        }
        st.info = None;
        out.push((cur.clone(), st.clone()));
    }
    Ok((out, approx))
}

/// Bilineair monster van een vlak in genormaliseerde coördinaten (pixelmiddens).
fn sample(p: &[f32], w: usize, h: usize, u: f32, v: f32) -> f32 {
    let x = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let a = p[y0 * w + x0] * (1.0 - fx) + p[y0 * w + x1] * fx;
    let b = p[y1 * w + x0] * (1.0 - fx) + p[y1 * w + x1] * fx;
    a * (1.0 - fy) + b * fy
}

/// Uitkomst van een stap op een uitsnede.
pub struct RegionResult {
    pub image: Image,
    /// De stap gebruikte de statistiek van de uitsnede zelf (kan iets afwijken).
    pub approx: bool,
}

/// Voer `task` uit op `crop` (de uitsnede `region` op volle resolutie, toestand vóór de stap).
/// `st` is de toestand van de preview (lineair, sterren van de uitsnede) en wordt bijgewerkt.
/// `work_before` is het hele werkbeeld op hetzelfde punt; `work_after` het werkbeeld na de
/// stap (nodig voor de achtergrond), mag `None` zijn als die nog niet bestaat.
pub fn apply_in_region(
    task: &Task,
    crop: &Image,
    st: &mut FlowState,
    region: Region,
    work_before: &Image,
    work_after: Option<&Image>,
) -> Result<RegionResult, String> {
    let mut approx = false;
    let linear = st.linear;
    let step: Step = match &task.step {
        // stappen met statistiek van het hele beeld: vertaal ze naar een stap per pixel
        Step::Stretch(StretchKind::Auto { achtergrond }) => {
            let params: Vec<_> = (0..work_before.channels)
                .map(|c| stretch::auto_stf(work_before.plane(c), -2.8, *achtergrond))
                .collect();
            Step::histogram_from_stf(&params)
        }
        Step::Stretch(_) => {
            approx = true;
            task.step.clone()
        }
        other => other.clone(),
    };
    let task = Task::new(step, task.masker.clone());
    // stappen die het hele beeld nodig hebben krijgen hun model uit het werkbeeld; de rest
    // rekent op de uitsnede zelf
    let out = match &task.step {
        Step::Achtergrond { .. } => {
            let after = match work_after {
                Some(a) => a.clone(),
                None => task
                    .step
                    .apply(work_before, &mut FlowState::new(linear), 1.0)?,
            };
            let mut out = crop.clone();
            let (w, h) = (work_before.width, work_before.height);
            for c in 0..crop.channels.min(after.channels) {
                let diff: Vec<f32> = after
                    .plane(c)
                    .iter()
                    .zip(work_before.plane(c))
                    .map(|(a, b)| a - b)
                    .collect();
                add_resampled(out.plane_mut(c), crop.width, crop.height, region, |u, v| {
                    sample(&diff, w, h, u, v)
                });
            }
            masked(&task, crop, out, linear, work_before, region)
        }
        Step::GradientPunten {
            punten,
            automatisch,
            per_rij,
            tolerantie,
            vakgrootte,
            gladheid,
            modus,
        } => {
            let samples = gradient_samples(
                work_before,
                punten,
                *automatisch,
                *per_rij,
                *tolerantie,
                *vakgrootte,
            );
            let model = bgspline::model(
                work_before,
                &samples,
                &bgspline::SplineOptions {
                    smoothing: gladheid.clamp(0.0, 1.0),
                    mode: bgspline::Mode::Subtract,
                    box_size: vakgrootte.clamp(0.003, 0.1),
                },
            )?;
            let (w, h) = (work_before.width, work_before.height);
            let mut out = crop.clone();
            for c in 0..crop.channels.min(model.channels) {
                let mp = model.plane(c);
                let med = stats::median(mp);
                let floor = (med.abs() * 1e-3).max(1e-6);
                let (cw, ch) = (crop.width, crop.height);
                let o = out.plane_mut(c);
                for y in 0..ch {
                    let v = region[1] + (y as f32 + 0.5) / ch as f32 * (region[3] - region[1]);
                    for x in 0..cw {
                        let u = region[0] + (x as f32 + 0.5) / cw as f32 * (region[2] - region[0]);
                        let mv = sample(mp, w, h, u, v);
                        let p = &mut o[y * cw + x];
                        let r = match modus {
                            crate::workflow::GradientMode::Aftrekken => *p - mv + med,
                            crate::workflow::GradientMode::Delen => *p * med / mv.max(floor),
                        };
                        *p = if r.is_finite() {
                            r.clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                    }
                }
            }
            st.info = Some(StepInfo::Gradient {
                samples: samples.iter().map(|s| [s.x, s.y]).collect(),
                model,
                automatic: *automatisch || punten.is_empty(),
            });
            masked(&task, crop, out, linear, work_before, region)
        }
        Step::Kleurbalans {
            neutraal: true,
            rood,
            blauw,
            groen_weg,
        } if crop.channels >= 3 && work_before.channels >= 3 => {
            let meds: Vec<f32> = (0..3)
                .map(|c| stats::median(work_before.plane(c)))
                .collect();
            let target = meds.iter().cloned().fold(f32::MAX, f32::min);
            let mut shifted = crop.clone();
            for (c, m) in meds.iter().enumerate() {
                for v in shifted.plane_mut(c) {
                    *v -= m - target;
                }
            }
            let out = Step::Kleurbalans {
                neutraal: false,
                rood: *rood,
                blauw: *blauw,
                groen_weg: *groen_weg,
            }
            .apply(&shifted, &mut FlowState::new(linear), 1.0)?;
            masked(&task, crop, out, linear, work_before, region)
        }
        Step::Kleurkalibratie {
            factoren,
            neutraal: true,
            ..
        } if crop.channels >= 3 && work_before.channels >= 3 => {
            let mut whole = work_before.clone();
            scale_channels(&mut whole, factoren);
            let meds: Vec<f32> = (0..3).map(|c| stats::median(whole.plane(c))).collect();
            let mut out = crop.clone();
            scale_channels(&mut out, factoren);
            neutralize_to_green(&mut out, &meds);
            out.clamp01();
            masked(&task, crop, out, linear, work_before, region)
        }
        Step::LokaalContrast {
            straal,
            limiet,
            hoeveelheid,
        } => {
            let o = crate::hdr::ClaheOptions {
                radius: (*straal).max(8),
                clip: *limiet,
                amount: *hoeveelheid,
            };
            // tegels op hetzelfde raster als in het hele beeld: reken op het grootste stuk van
            // de uitsnede dat op dat raster begint en eindigt (of op de beeldrand); de rand
            // daarbuiten valt in de marge van het venster en blijft ongewijzigd
            let tile = crate::hdr::clahe_tile(&o);
            let span = |a: f32, b: f32| (b - a).max(1e-9);
            let fw = (crop.width as f32 / span(region[0], region[2])).round() as usize;
            let fh = (crop.height as f32 / span(region[1], region[3])).round() as usize;
            let ox = (region[0].min(region[2]) * fw as f32).round() as usize;
            let oy = (region[1].min(region[3]) * fh as f32).round() as usize;
            let aligned = |o: usize, n: usize, full: usize| {
                let a = o.div_ceil(tile) * tile;
                let b = if o + n >= full {
                    o + n
                } else {
                    (o + n) / tile * tile
                };
                (a.min(o + n) - o, b.max(a) - o)
            };
            let (ax0, ax1) = aligned(ox, crop.width, fw);
            let (ay0, ay1) = aligned(oy, crop.height, fh);
            let out = if ax1 > ax0 && ay1 > ay0 {
                let sub = crop_px(crop, ax0, ay0, ax1, ay1);
                let res = crate::hdr::local_contrast_at(&sub, &o, None, (ox + ax0, oy + ay0));
                let mut out = crop.clone();
                let sw = ax1 - ax0;
                for c in 0..out.channels {
                    let (src, cw) = (res.plane(c), crop.width);
                    let dst = out.plane_mut(c);
                    for y in 0..ay1 - ay0 {
                        let d0 = (ay0 + y) * cw + ax0;
                        dst[d0..d0 + sw].copy_from_slice(&src[y * sw..(y + 1) * sw]);
                    }
                }
                out
            } else {
                crate::hdr::local_contrast(crop, &o, None)
            };
            masked(&task, crop, out, linear, work_before, region)
        }
        _ => task.apply_masked(crop, st, 1.0, |m| {
            m.build_in(crop, linear, 1.0, Some(work_before), region)
        })?,
    };
    Ok(RegionResult { image: out, approx })
}

/// Meng met het masker van de taak (voor de stappen die hun uitkomst zelf uitrekenen).
fn masked(
    task: &Task,
    crop: &Image,
    out: Image,
    linear: bool,
    work: &Image,
    region: Region,
) -> Image {
    match &task.masker {
        Some(m) => {
            let mask = m.build_in(crop, linear, 1.0, Some(work), region);
            crate::mask::blend(crop, &out, &mask)
        }
        None => out,
    }
}

/// Tel `f(u, v)` (genormaliseerde coördinaten van het hele beeld) op bij elk pixel van een
/// vlak van de uitsnede `region`.
fn add_resampled(o: &mut [f32], cw: usize, ch: usize, region: Region, f: impl Fn(f32, f32) -> f32) {
    for y in 0..ch {
        let v = region[1] + (y as f32 + 0.5) / ch as f32 * (region[3] - region[1]);
        for x in 0..cw {
            let u = region[0] + (x as f32 + 0.5) / cw as f32 * (region[2] - region[0]);
            o[y * cw + x] += f(u, v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::Kind;

    fn gradient(n: usize) -> Image {
        let mut img = Image::new(n, n, 3);
        for c in 0..3 {
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                let (x, y) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
                *v = 0.05
                    + 0.02 * c as f32
                    + 0.03 * x
                    + 0.02 * y
                    + 0.001 * crate::stars::tests::gauss(i, c as u64);
            }
        }
        img
    }

    #[test]
    fn crop_bounds_are_sane() {
        let img = gradient(100);
        let c = crop(&img, [0.25, 0.5, 0.75, 1.0]);
        assert_eq!((c.width, c.height), (50, 50));
        assert_eq!(c.get(0, 0, 0), img.get(25, 50, 0));
        // te klein wordt minstens 8 px
        let c = crop(&img, [0.5, 0.5, 0.5, 0.5]);
        assert_eq!((c.width, c.height), (8, 8));
    }

    #[test]
    fn auto_stretch_in_region_matches_whole_image() {
        let full = gradient(128);
        let region = [0.5, 0.5, 1.0, 1.0];
        let task: Task = Kind::Stretch.default_step().into();
        let whole = task.apply(&full, &mut FlowState::new(true), 1.0).unwrap();
        let part = apply_in_region(
            &task,
            &crop(&full, region),
            &mut FlowState::new(true),
            region,
            &full,
            None,
        )
        .unwrap();
        let want = crop(&whole, region);
        for (a, b) in part.image.data.iter().zip(&want.data) {
            assert!((a - b).abs() < 1e-4, "{a} {b}");
        }
        assert!(!part.approx);
    }

    #[test]
    fn background_in_region_uses_whole_model() {
        let full = gradient(128);
        let region = [0.0, 0.0, 0.5, 0.5];
        let task: Task = Kind::Achtergrond.default_step().into();
        let whole = task.apply(&full, &mut FlowState::new(true), 1.0).unwrap();
        let part = apply_in_region(
            &task,
            &crop(&full, region),
            &mut FlowState::new(true),
            region,
            &full,
            Some(&whole),
        )
        .unwrap();
        let want = crop(&whole, region);
        let err: f32 = part
            .image
            .data
            .iter()
            .zip(&want.data)
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / want.data.len() as f32;
        assert!(err < 1e-4, "{err}");
    }

    #[test]
    fn gradient_points_in_region_use_the_whole_model() {
        let full = gradient(128);
        let region = [0.5, 0.25, 1.0, 0.75];
        let task: Task = Kind::GradientPunten.default_step().into();
        let whole = task.apply(&full, &mut FlowState::new(true), 1.0).unwrap();
        let part = apply_in_region(
            &task,
            &crop(&full, region),
            &mut FlowState::new(true),
            region,
            &full,
            None,
        )
        .unwrap();
        let want = crop(&whole, region);
        let err = part
            .image
            .data
            .iter()
            .zip(&want.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 2e-3, "{err}");
    }

    #[test]
    fn stars_in_a_preview_follow_the_whole_image_stretch() {
        let mut full = gradient(128);
        for c in 0..3 {
            crate::stars::add_gaussian(full.plane_mut(c), 128, 128, 90.0, 90.0, 0.4, 2.5);
        }
        let region = [0.5, 0.5, 1.0, 1.0];
        let mut st = FlowState::new(true);
        let mut cur = crop(&full, region);
        let steps = [
            Kind::SterrenWeg.default_step(),
            Kind::Stretch.default_step(),
            Kind::SterrenTerug.default_step(),
        ];
        let mut work = full.clone();
        let mut wst = FlowState::new(true);
        let mut params = None;
        for s in &steps {
            let t: Task = s.clone().into();
            if s.kind() == Kind::Stretch {
                params = s.pointwise_stf(&work);
            }
            cur = apply_in_region(&t, &cur, &mut st, region, &work, None)
                .unwrap()
                .image;
            work = t.apply(&work, &mut wst, 1.0).unwrap();
        }
        assert!(!st.linear && st.stars.is_none());
        assert_eq!((cur.width, cur.height), (64, 64));
        // gelijk aan de stretch van het hele (sterloze) werkbeeld op de originele uitsnede
        let params = params.unwrap();
        let mut want = crop(&full, region);
        for (c, p) in params.iter().enumerate() {
            stretch::apply_stf(want.plane_mut(c), *p);
        }
        let err = cur
            .data
            .iter()
            .zip(&want.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-3, "{err}");
    }

    /// Synthetisch beeld met overal dezelfde statistiek: zwakke gradiënt, ruis en sterren
    /// verspreid over het hele beeld.
    fn field(w: usize, h: usize) -> Image {
        let mut img = Image::new(w, h, 3);
        for c in 0..3 {
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                *v = 0.06
                    + 0.01 * c as f32
                    + 0.02 * x
                    + 0.01 * y
                    + 0.004 * crate::stars::tests::gauss(i, 7 + c as u64);
            }
        }
        let mut k = 0u64;
        for j in 0..40 {
            k = k
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407 + j);
            let x = (k >> 33) as f32 / (1u64 << 31) as f32 * w as f32;
            let y = ((k >> 11) & 0x3fffff) as f32 / (1u64 << 22) as f32 * h as f32;
            let amp = 0.05 + 0.4 * ((k >> 5) & 0xff) as f32 / 255.0;
            for c in 0..3 {
                crate::stars::add_gaussian(
                    img.plane_mut(c),
                    w,
                    h,
                    x,
                    y,
                    amp * (1.0 - 0.1 * c as f32),
                    2.5,
                );
            }
        }
        img
    }

    /// Grootste verschil tussen de preview (venster met marge) en hetzelfde stuk van het
    /// hele beeld na `task`. Het werkbeeld is hier het volle beeld zelf (schaal 1), zodat
    /// alleen de rand en de statistiek van het venster nog kunnen verschillen.
    fn region_vs_full(task: &Task, img: &Image, linear: bool, region: Region, margin: bool) -> f32 {
        let whole = task.apply(img, &mut FlowState::new(linear), 1.0).unwrap();
        let win = if margin {
            window(img.width, img.height, region, std::slice::from_ref(task), 0)
        } else {
            Window::plain(img.width, img.height, region)
        };
        let (states, _) = run(
            img,
            linear,
            &win,
            &[img.clone(), whole.clone()],
            std::slice::from_ref(task),
        )
        .map_err(|e| e.1)
        .unwrap();
        let got = win.view(&states.last().unwrap().0);
        let want = crop(&whole, region);
        assert_eq!((got.width, got.height), (want.width, want.height));
        got.data
            .iter()
            .zip(&want.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn region_equals_full_per_step_kind() {
        let lin = field(240, 200);
        let mut nonlin = lin.clone();
        stretch::auto_stretch(&mut nonlin, false, 0.2);
        let region = [0.3, 0.35, 0.7, 0.7];
        let mut report = vec![];
        for kind in Kind::ALL {
            // bestanden of een eerdere stap nodig; bijsnijden geldt voor het hele beeld
            if matches!(
                kind,
                Kind::Combineren
                    | Kind::Lrgb
                    | Kind::SterrenTerug
                    | Kind::Bijsnijden
                    | Kind::Orientatie
                    | Kind::Retoucheren
                    | Kind::PixelMath
                    | Kind::AiModel
            ) {
                continue;
            }
            let task: Task = kind.default_step().into();
            let linear = kind.wants_linear() != Some(false);
            let img = if linear { &lin } else { &nonlin };
            let d = region_vs_full(&task, img, linear, region, true);
            eprintln!("{:<16} {:.2e}", kind.key(), d);
            if footprint(&task).px > 0 {
                // de marge moet helpen: zonder marge wijkt de rand af
                let d0 = region_vs_full(&task, img, linear, region, false);
                eprintln!("{:<16} {:.2e} zonder marge", "", d0);
                assert!(d <= d0, "{}: {d} > {d0}", kind.key());
            }
            report.push((kind, d));
        }
        for (kind, d) in report {
            let tol = match kind {
                // per pixel, of statistiek uit het werkbeeld (hier het hele beeld)
                Kind::Histogram
                | Kind::Curven
                | Kind::Verzadiging
                | Kind::Kleurbalans
                | Kind::Kleurkalibratie
                | Kind::Stretch
                | Kind::LokaalContrast => 1e-5,
                Kind::Achtergrond => 1e-4,
                Kind::GradientPunten => 2e-3,
                // lokaal, met marge; ruisniveau (MAD) en signaalmasker uit het venster
                Kind::Ruis => 2e-3,
                Kind::Verscherpen | Kind::RuisNlm | Kind::SterrenKleiner => 5e-3,
                // PSF en sterren in het venster gemeten; hier (gelijkmatig veld) nog gelijk
                Kind::Deconvolutie | Kind::SterrenWeg => 1e-4,
                // rijmediaan en kanaalniveaus over het hele beeld: alleen bij benadering
                Kind::Banding | Kind::Dualband => f32::INFINITY,
                _ => 0.0,
            };
            assert!(d <= tol, "{}: {d}", kind.key());
        }
    }

    #[test]
    fn region_chain_with_margins_equals_full() {
        let full = field(480, 360);
        let region = [0.4, 0.3, 0.6, 0.6];
        let tasks: Vec<Task> = vec![
            Kind::Stretch.default_step().into(),
            Step::LokaalContrast {
                straal: 16,
                limiet: 2.5,
                hoeveelheid: 0.7,
            }
            .into(),
            Step::LokaalContrast {
                straal: 20,
                limiet: 2.0,
                hoeveelheid: 0.5,
            }
            .into(),
            Kind::Curven.default_step().into(),
        ];
        let mut work = vec![full.clone()];
        let mut st = FlowState::new(true);
        for t in &tasks {
            let next = t.apply(work.last().unwrap(), &mut st, 1.0).unwrap();
            work.push(next);
        }
        let win = window(full.width, full.height, region, &tasks, 0);
        let (states, approx) = run(&full, true, &win, &work, &tasks).unwrap();
        assert!(!approx);
        for (k, (s, _)) in states.iter().enumerate() {
            let g = win.view(s);
            let wnt = crop(&work[k], region);
            let d = g
                .data
                .iter()
                .zip(&wnt.data)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(d <= 1e-5, "na stap {k}: {d}");
        }
        let got = win.view(&states.last().unwrap().0);
        let want = crop(work.last().unwrap(), region);
        let d = got
            .data
            .iter()
            .zip(&want.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(d <= 1e-5, "{d}");
        // het venster is kleiner dan het hele beeld
        let [x0, y0, x1, y1] = win.outer;
        assert!(x1 - x0 < 1.0 && y1 - y0 < 1.0, "{:?}", win.outer);
    }
}
