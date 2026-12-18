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
            masked(&task, crop, out, linear, work_before)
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
            masked(&task, crop, out, linear, work_before)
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
            masked(&task, crop, out, linear, work_before)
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
            masked(&task, crop, out, linear, work_before)
        }
        _ => task.apply_masked(crop, st, 1.0, |m| {
            m.build_with(crop, linear, 1.0, Some(work_before))
        })?,
    };
    Ok(RegionResult { image: out, approx })
}

/// Meng met het masker van de taak (voor de stappen die hun uitkomst zelf uitrekenen).
fn masked(task: &Task, crop: &Image, out: Image, linear: bool, work: &Image) -> Image {
    match &task.masker {
        Some(m) => {
            let mask = m.build_with(crop, linear, 1.0, Some(work));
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
}
