//! Van een opname naar een sterlijst voor de solver.
//!
//! - Een Bayer-mozaïek (DSLR, kleurcamera) wordt eerst samengevoegd tot superpixels van
//!   2 × 2 (de som van R, G, G, B): een helderheidsbeeld op halve resolutie zonder
//!   kleurpatroon.
//! - Daarna eventueel verder verkleind (gemiddelde over blokken), zodat de lange zijde
//!   hoogstens ≈ 3000 pixels is: sneller, en de sterren worden niet te groot.
//! - Sterren zoeken met [`nachtwacht_imaging::stars::detect`]. Die slaat verzadigde sterren
//!   over (hun vorm is onbetrouwbaar), maar voor het herkennen zijn juist de helderste sterren
//!   nodig: verzadigde kernen worden daarom apart gezocht (aaneengesloten pixels op het
//!   maximum) en als helderste sterren toegevoegd.
//! - Hete pixels (bronnen scherper dan 1 pixel) gaan alleen weg als de sterren zelf duidelijk
//!   groter zijn; in een onderbemonsterd beeld zijn veel echte sterren net zo scherp (zie
//!   `without_hot_pixels`).
//! - Posities gaan terug naar pixels van het volle beeld.

use nachtwacht_devices::{Frame, SensorType};
use nachtwacht_imaging::fits::Header;
use nachtwacht_imaging::stars::{self, DetectOptions};
use nachtwacht_imaging::Image;

use crate::catalog::StarCatalog;
use crate::solver::{solve, Hints, ImageStar, Solution, SolveOptions, StarField};
use crate::SolveError;

/// Hoe de sterren gezocht worden.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrepareOptions {
    /// Extra verkleining (1 = niet, 0 = automatisch: lange zijde ≤ 3000 pixels).
    pub downsample: usize,
    /// Hoogstens zoveel sterren.
    pub max_stars: usize,
    /// Drempel in σ boven de achtergrond.
    pub threshold: f32,
}

impl Default for PrepareOptions {
    fn default() -> Self {
        Self {
            downsample: 0,
            max_stars: 300,
            threshold: 5.0,
        }
    }
}

/// Lange zijde na automatisch verkleinen.
const AUTO_SIDE: usize = 3000;

/// Gemiddelde over blokken van `k × k`.
fn shrink(p: &[f32], w: usize, h: usize, k: usize) -> (Vec<f32>, usize, usize) {
    if k <= 1 {
        return (p.to_vec(), w, h);
    }
    let (nw, nh) = (w / k, h / k);
    let mut out = vec![0f32; nw * nh];
    let inv = 1.0 / (k * k) as f32;
    for y in 0..nh {
        for x in 0..nw {
            let mut s = 0f32;
            for yy in y * k..(y + 1) * k {
                s += p[yy * w + x * k..yy * w + (x + 1) * k].iter().sum::<f32>();
            }
            out[y * nw + x] = s * inv;
        }
    }
    (out, nw, nh)
}

/// Kernen op het maximum: aaneengesloten pixels op ≥ 97 % van het maximum. Dat zijn
/// verzadigde sterren, maar ook de helderste ster als niets verzadigd is: `detect` neemt het
/// maximum van het beeld als verzadigingsniveau en slaat die dus over. Een kern van één of twee
/// pixels kan ook een hete pixel zijn; die telt alleen mee als er licht omheen ligt (een ster
/// met staarten), of met `allow_lone` (onderbemonsterd beeld: sterren zijn net zo scherp).
fn saturated(p: &[f32], w: usize, h: usize, allow_lone: bool) -> Vec<(f64, f64, usize)> {
    let m = p.iter().copied().fold(f32::MIN, f32::max);
    if m.is_nan() || m <= 0.0 {
        return vec![];
    }
    let thr = 0.97 * m;
    // achtergrond: mediaan van een steekproef
    let bg = {
        let sample: Vec<f32> = p.iter().step_by(7).copied().collect();
        nachtwacht_imaging::stats::median(&sample)
    };
    let mut seen = vec![false; p.len()];
    let mut out = vec![];
    let max_area = (w * h / 1000).max(50);
    let mut stack = vec![];
    for start in 0..p.len() {
        if seen[start] || p[start] < thr {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut n, mut sx, mut sy) = (0usize, 0f64, 0f64);
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            n += 1;
            sx += x as f64;
            sy += y as f64;
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let (xx, yy) = (x as isize + dx, y as isize + dy);
                    if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                        continue;
                    }
                    let j = yy as usize * w + xx as usize;
                    if !seen[j] && p[j] >= thr {
                        seen[j] = true;
                        stack.push(j);
                    }
                }
            }
        }
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        let compact = bw <= 3 * bh + 2 && bh <= 3 * bw + 2;
        // de ring van pixels rond een kleine kern: bij een ster een flink deel van de kern
        // (bij FWHM 3 pixels ≈ 60 %), bij een hete pixel alleen achtergrond
        let lone = || {
            let (mut sum, mut k) = (0f64, 0usize);
            for yy in y0.saturating_sub(1)..=(y1 + 1).min(h - 1) {
                for xx in x0.saturating_sub(1)..=(x1 + 1).min(w - 1) {
                    let v = p[yy * w + xx];
                    if v < thr {
                        sum += v as f64;
                        k += 1;
                    }
                }
            }
            k == 0 || sum / k as f64 - (bg as f64) < 0.2 * (m - bg) as f64
        };
        let star_like = n >= 3 || allow_lone || !lone();
        if star_like && n <= max_area && compact {
            out.push((sx / n as f64, sy / n as f64, n));
        }
        if out.len() > 500 {
            break;
        }
    }
    out
}

/// Bronnen scherper dan dit (FWHM in pixels van het zoekbeeld) kunnen hete pixels zijn.
const SHARP_FWHM: f32 = 1.0;
/// Is de mediaan-FWHM van de bronnen die niet zo scherp zijn kleiner dan dit, dan is het
/// beeld onderbemonsterd: de sterren zijn ongeveer één pixel groot. (Gemeten met de
/// simulator: onderbemonsterd 1,3 tot 1,6, sterren van 1,9 pixels 2,0, de 6D op 731 mm 3,8.)
const UNDERSAMPLED_FWHM: f32 = 1.8;

/// Hete pixels weg, maar alleen als ze van sterren te onderscheiden zijn; geeft ook of het
/// beeld onderbemonsterd is.
///
/// Een ster van ongeveer één pixel (korte brandpuntsafstand, grote pixels, Bayer-superpixels)
/// meet scherper of minder scherp al naar gelang waar hij binnen een pixel valt: midden op
/// een pixel lijkt hij op een hete pixel, op een pixelgrens niet. Weggooien op scherpte laat
/// dan een willekeurig deel van de echte sterren vallen (in de simulator twee derde, ook
/// heldere), en wat overblijft lijkt te slecht op de catalogus om vierhoeken te vinden.
/// Daarom alleen weg als de sterren die goed te meten zijn duidelijk groter zijn dan een hete
/// pixel; anders blijven de scherpe bronnen, en de toets van de solver (hoeveel
/// catalogussterren op een beeldster vallen) kan tegen wat valse sterren.
fn without_hot_pixels(found: Vec<stars::Star>) -> (Vec<stars::Star>, bool) {
    let (wide, sharp): (Vec<stars::Star>, Vec<stars::Star>) =
        found.iter().partition(|s| s.fwhm >= SHARP_FWHM);
    let undersampled = wide.is_empty() || stars::median_fwhm(&wide) < UNDERSAMPLED_FWHM;
    if undersampled || sharp.is_empty() {
        (found, undersampled)
    } else {
        (wide, false)
    }
}

/// Sterren in een helderheidsvlak `p` (`w × h`); `factor` is de verkleining ten opzichte van
/// het volle beeld (`full_w × full_h`).
pub fn field_from_plane(
    p: &[f32],
    w: usize,
    h: usize,
    factor: usize,
    (full_w, full_h): (usize, usize),
    o: &PrepareOptions,
) -> Result<StarField, SolveError> {
    if w < 16 || h < 16 || p.len() < w * h {
        return Err(SolveError::Image {
            detail: format!("{w} × {h}"),
        });
    }
    let (found, undersampled) = without_hot_pixels(stars::detect(
        p,
        w,
        h,
        &DetectOptions {
            threshold: o.threshold,
            // ruimte voor de scherpe bronnen die hieronder misschien nog afvallen
            max_stars: o.max_stars.max(10) * 4,
            min_fwhm: 0.0,
        },
    ));
    let top = found.iter().map(|s| s.flux as f64).fold(1.0, f64::max);
    let mut list: Vec<ImageStar> = found.iter().map(ImageStar::from).collect();
    for (x, y, n) in saturated(p, w, h, undersampled) {
        let r = (n as f64).sqrt().max(3.0);
        if list
            .iter()
            .any(|s| (s.x - x).powi(2) + (s.y - y).powi(2) < r * r)
        {
            continue;
        }
        list.push(ImageStar {
            x,
            y,
            flux: top * (10.0 + n as f64),
        });
    }
    let f = factor as f64;
    let stars = list
        .into_iter()
        .map(|s| ImageStar {
            x: (s.x + 0.5) * f - 0.5,
            y: (s.y + 0.5) * f - 0.5,
            flux: s.flux,
        })
        .collect();
    Ok(StarField {
        stars,
        width: full_w,
        height: full_h,
    })
}

fn auto_k(w: usize, h: usize, downsample: usize) -> usize {
    if downsample > 0 {
        downsample
    } else {
        w.max(h).div_ceil(AUTO_SIDE).max(1)
    }
}

/// Helderheidsvlak, verkleind, met de totale verkleiningsfactor.
fn luminance(
    data: impl Fn(usize) -> f32,
    w: usize,
    h: usize,
    channels: usize,
    bayer: bool,
    downsample: usize,
) -> (Vec<f32>, usize, usize, usize) {
    let n = w * h;
    let (p, pw, ph, f) = if bayer && channels == 1 {
        let (bw, bh) = (w / 2, h / 2);
        let mut out = vec![0f32; bw * bh];
        for y in 0..bh {
            for x in 0..bw {
                let i = 2 * y * w + 2 * x;
                out[y * bw + x] = data(i) + data(i + 1) + data(i + w) + data(i + w + 1);
            }
        }
        (out, bw, bh, 2)
    } else {
        let c = channels.max(1);
        let out: Vec<f32> = (0..n)
            .map(|i| (0..c).map(|k| data(k * n + i)).sum::<f32>() / c as f32)
            .collect();
        (out, w, h, 1)
    };
    let k = auto_k(pw, ph, downsample);
    let (q, qw, qh) = shrink(&p, pw, ph, k);
    (q, qw, qh, f * k)
}

/// Sterren uit een opname van de camera (16 bits, mono, Bayer of RGB).
pub fn field_from_frame(f: &Frame, o: &PrepareOptions) -> Result<StarField, SolveError> {
    let (w, h, c) = (
        f.width as usize,
        f.height as usize,
        f.channels.max(1) as usize,
    );
    if f.data.len() < w * h * c {
        return Err(SolveError::Image {
            detail: "te weinig pixels".into(),
        });
    }
    let bayer = f.sensor != SensorType::Mono && c == 1;
    let (p, pw, ph, factor) =
        luminance(|i| f.data[i] as f32 / 65535.0, w, h, c, bayer, o.downsample);
    field_from_plane(&p, pw, ph, factor, (w, h), o)
}

/// Sterren uit een beeld (bijv. van [`nachtwacht_imaging::fits::read`]); `bayer` = het is
/// een ruw kleurmozaïek (BAYERPAT in de header, of een CR2).
pub fn field_from_image(
    img: &Image,
    bayer: bool,
    o: &PrepareOptions,
) -> Result<StarField, SolveError> {
    let (w, h, c) = (img.width, img.height, img.channels.max(1));
    let (p, pw, ph, factor) = luminance(|i| img.data[i], w, h, c, bayer, o.downsample);
    field_from_plane(&p, pw, ph, factor, (w, h), o)
}

fn prepare_opts(opts: &SolveOptions) -> PrepareOptions {
    PrepareOptions {
        downsample: opts.downsample,
        max_stars: opts.max_stars,
        ..PrepareOptions::default()
    }
}

/// Een camera-opname oplossen. Zonder `epoch_year` in de opties geldt het tijdstip van de
/// opname voor de eigenbeweging.
pub fn solve_frame(
    frame: &Frame,
    hints: &Hints,
    catalog: &dyn StarCatalog,
    opts: &SolveOptions,
) -> Result<Solution, SolveError> {
    let field = field_from_frame(frame, &prepare_opts(opts))?;
    let mut o = opts.clone();
    if o.epoch_year.is_none() {
        o.epoch_year = Some(crate::coords::julian_year(frame.start));
    }
    solve(&field, hints, catalog, &o)
}

/// Een beeld met (optioneel) zijn FITS-header oplossen. Uit de header: Bayer-patroon
/// (`BAYERPAT`) en, als de opties geen epoche hebben, `DATE-OBS`.
pub fn solve_image(
    img: &Image,
    header: Option<&Header>,
    hints: &Hints,
    catalog: &dyn StarCatalog,
    opts: &SolveOptions,
) -> Result<Solution, SolveError> {
    let bayer = img.channels == 1 && header.is_some_and(|h| h.get("BAYERPAT").is_some());
    let field = field_from_image(img, bayer, &prepare_opts(opts))?;
    let mut o = opts.clone();
    if o.epoch_year.is_none() {
        o.epoch_year = header
            .and_then(|h| h.get("DATE-OBS"))
            .and_then(|d| {
                chrono::NaiveDateTime::parse_from_str(d.trim(), "%Y-%m-%dT%H:%M:%S%.f")
                    .or_else(|_| {
                        chrono::NaiveDateTime::parse_from_str(d.trim(), "%Y-%m-%dT%H:%M:%S")
                    })
                    .ok()
            })
            .map(|t| crate::coords::julian_year(t.and_utc()));
    }
    solve(&field, hints, catalog, &o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bayer_superpixels_and_saturated_cores() {
        // 200 × 120 mozaïek met één heldere, verzadigde ster en twee gewone
        let (w, h) = (400usize, 240usize);
        let mut p = vec![0.1f32; w * h];
        stars::add_gaussian(&mut p, w, h, 100.0, 60.0, 3.0, 6.0);
        stars::add_gaussian(&mut p, w, h, 300.0, 180.0, 0.2, 5.0);
        stars::add_gaussian(&mut p, w, h, 250.0, 50.0, 0.1, 5.0);
        for v in &mut p {
            *v = v.min(0.9);
        }
        // licht ruis
        for (i, v) in p.iter_mut().enumerate() {
            *v += ((i * 7919 % 101) as f32 / 101.0 - 0.5) * 0.002;
        }
        let img = Image {
            width: w,
            height: h,
            channels: 1,
            data: p,
        };
        let f = field_from_image(&img, true, &PrepareOptions::default()).unwrap();
        assert_eq!((f.width, f.height), (w, h));
        let near = |x: f64, y: f64, d: f64| {
            f.stars
                .iter()
                .any(|s| (s.x - x).abs() < d && (s.y - y).abs() < d)
        };
        assert!(
            near(100.0, 60.0, 2.0),
            "verzadigde ster ontbreekt: {:?}",
            f.stars
        );
        assert!(
            near(300.0, 180.0, 1.0) && near(250.0, 50.0, 1.0),
            "{:?}",
            f.stars
        );
        // de verzadigde ster is de helderste
        let first = f
            .stars
            .iter()
            .max_by(|a, b| a.flux.total_cmp(&b.flux))
            .unwrap();
        assert!((first.x - 100.0).abs() < 2.0, "{first:?}");
    }

    /// Het vlak, de sterren (x, y, flux) en de hete pixels.
    type Plane = (Vec<f32>, Vec<(f64, f64, f64)>, Vec<(usize, usize)>);

    /// Vlak met achtergrond 0,1, wat ruis en sterren (per pixel geïntegreerde Gauss, door
    /// 8 × 8 deelpunten), plus losse hete pixels.
    fn plane(w: usize, h: usize, n: usize, fwhm: f64, hot: usize, seed: u64) -> Plane {
        let mut x = seed;
        let mut rnd = move || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut p = vec![0.1f32; w * h];
        for v in p.iter_mut() {
            // ≈ normaal: som van vier gelijkmatige
            let g = (rnd() + rnd() + rnd() + rnd() - 2.0) * 1.73;
            *v += (0.002 * g) as f32;
        }
        let sigma = fwhm / 2.3548;
        let mut stars = vec![];
        for _ in 0..n {
            let (sx, sy) = (
                10.0 + rnd() * (w as f64 - 20.0),
                10.0 + rnd() * (h as f64 - 20.0),
            );
            let flux = 0.15 + 0.5 * rnd().powi(2);
            stars.push((sx, sy, flux));
            for yy in (sy as usize - 4)..=(sy as usize + 4) {
                for xx in (sx as usize - 4)..=(sx as usize + 4) {
                    let mut s = 0.0;
                    for j in 0..8 {
                        for i in 0..8 {
                            let dx = xx as f64 - 0.5 + (i as f64 + 0.5) / 8.0 - sx;
                            let dy = yy as f64 - 0.5 + (j as f64 + 0.5) / 8.0 - sy;
                            s += (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
                        }
                    }
                    p[yy * w + xx] +=
                        (flux * s / 64.0 / (2.0 * std::f64::consts::PI * sigma * sigma)) as f32;
                }
            }
        }
        let hot: Vec<(usize, usize)> = (0..hot)
            .map(|_| {
                let (hx, hy) = (
                    10 + (rnd() * (w - 20) as f64) as usize,
                    10 + (rnd() * (h - 20) as f64) as usize,
                );
                p[hy * w + hx] += 0.05;
                (hx, hy)
            })
            .collect();
        (p, stars, hot)
    }

    fn found(f: &StarField, x: f64, y: f64) -> bool {
        f.stars.iter().any(|s| (s.x - x).hypot(s.y - y) < 1.0)
    }

    /// Sterren van ongeveer één pixel (FWHM 1,2): hoe scherp ze meten hangt af van waar ze
    /// binnen een pixel vallen. Ze moeten er (bijna) allemaal in, ook de helderste (die op het maximum van
    /// het beeld ligt), anders lijkt de sterlijst niet meer op de catalogus.
    #[test]
    fn keeps_undersampled_stars() {
        let (w, h) = (400usize, 300usize);
        let (p, truth, _) = plane(w, h, 60, 1.2, 0, 11);
        let f = field_from_plane(&p, w, h, 1, (w, h), &PrepareOptions::default()).unwrap();
        let hits = truth.iter().filter(|t| found(&f, t.0, t.1)).count();
        assert!(hits >= 57, "{hits} van {}", truth.len());
        let brightest = truth.iter().max_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        assert!(found(&f, brightest.0, brightest.1), "{brightest:?}");
        // met de oude regel (scherper dan 1 pixel = hete pixel) viel het grootste deel weg
        let strict = stars::detect(
            &p,
            w,
            h,
            &DetectOptions {
                min_fwhm: 1.0,
                ..DetectOptions::default()
            },
        );
        eprintln!(
            "{hits} van {} gevonden; met de oude regel {}",
            truth.len(),
            strict.len()
        );
        assert!(strict.len() < 45, "{}", strict.len());
    }

    /// Sterren van een paar pixels: losse hete pixels blijven er wel uit (nabije paren
    /// smelten samen, vandaar niet alle 60).
    #[test]
    fn drops_hot_pixels_when_stars_are_resolved() {
        let (w, h) = (400usize, 300usize);
        let (p, truth, hot) = plane(w, h, 60, 3.0, 40, 12);
        let f = field_from_plane(&p, w, h, 1, (w, h), &PrepareOptions::default()).unwrap();
        let hits = truth.iter().filter(|t| found(&f, t.0, t.1)).count();
        assert!(hits >= 55, "{hits} van {}", truth.len());
        // ook de helderste (niet verzadigd, maar op het maximum van het beeld)
        let brightest = truth.iter().max_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
        assert!(found(&f, brightest.0, brightest.1), "{brightest:?}");
        let false_hits = hot
            .iter()
            .filter(|&&(x, y)| found(&f, x as f64, y as f64))
            .filter(|&&(x, y)| {
                !truth
                    .iter()
                    .any(|t| (t.0 - x as f64).hypot(t.1 - y as f64) < 6.0)
            })
            .count();
        assert_eq!(false_hits, 0);
    }
}
