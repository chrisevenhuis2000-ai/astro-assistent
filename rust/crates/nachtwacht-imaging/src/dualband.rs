//! Dualbandfilter op een kleurencamera (zoals de Canon 6D met een Hα/OIII-filter): Hα en
//! OIII uit de R-, G- en B-kanalen halen, met correctie voor overspraak.
//!
//! **Model** (algemene kennis van kleurfilters): achter een dualbandfilter komt er licht van
//! twee lijnen binnen, Hα (656 nm) en OIII (496/501 nm). Elk kleurfilter van de Bayer-matrix
//! laat van elke lijn een deel door, dus per pixel (na het aftrekken van de achtergrond)
//! `[R, G, B]ᵀ = M · [Hα, OIII]ᵀ`, met `M` een 3×2-mengmatrix. Bij een gewone kleurensensor
//! ziet rood vooral Hα, en zien groen en blauw samen OIII (500 nm ligt tussen hun pieken
//! in), maar groen en blauw zien ook een beetje Hα en rood een beetje OIII: dat is de
//! overspraak.
//!
//! **Oplossen**: gewogen kleinste kwadraten per pixel, `x = (MᵀWM)⁻¹MᵀW·y` met
//! `W = diag(1/σ_R², 1/σ_G², 1/σ_B²)` (ruis per kanaal op de fijnste schaal), het standaard
//! lineaire model met drie metingen en twee onbekenden. Zonder correctie ("eenvoudig"):
//! `Hα = R`, `OIII = (G + B)/2`, de gebruikelijke snelle scheiding.
//!
//! **Standaardmatrix — een benadering, geen officiële waarde**: Hα → (R 1,00, G 0,08,
//! B 0,03), OIII → (R 0,06, G 0,70, B 0,55). Dit is een ruwe schatting van een typische
//! Bayer-sensor zonder IR-filteraanpassing; de echte waarden hangen af van de camera, het
//! filter en zelfs de opening. Er zijn geen fabriekswaarden voor de 6D of een bepaald filter
//! gebruikt of verzonnen. Pas de schuiven aan tot een ster- of nevelgebied dat alleen Hα
//! hoort te zijn geen OIII meer laat zien (en omgekeerd). De schaal van een kolom bepaalt
//! alleen de helderheid van die uitvoer; de verhoudingen binnen een kolom bepalen de
//! scheiding.
//!
//! **Uit het mozaïek (CFA)**: per 2×2-superpixel R, het gemiddelde van de twee G's en B,
//! dan hetzelfde oplossen; de uitvoer is half zo groot. Dat vermijdt dat het debayeren
//! kleuren uit de buren mengt. Dit werkt op één CFA-bestand (een gekalibreerde sub of een
//! CFA-master); het stapelen zelf maakt standaard gedebayerde masters, dus de gewone weg is
//! extraheren uit de gedebayerde stapel. Per sub extraheren en dan apart stapelen is niet
//! ingebouwd.
//!
//! **Grenzen**: sterren (continuüm, breed spectrum binnen de twee doorlaatbanden) worden
//! verdeeld alsof ze Hα en OIII zijn; ruis in OIII is bij een kleurensensor groter dan bij
//! mono. De achtergrond wordt met één getal per kanaal afgetrokken (eerst gradiënten
//! wegwerken helpt).

use crate::debayer::Bayer;
use crate::image::Image;
use crate::stack;
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

/// Benaderde standaardmatrix: per kanaal (R, G, B) de respons op `[Hα, OIII]`.
pub const DEFAULT_MATRIX: [[f32; 2]; 3] = [[1.0, 0.06], [0.08, 0.70], [0.03, 0.55]];

/// Instellingen voor [`extract`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DualbandOptions {
    /// Mengmatrix: per kanaal (R, G, B) de respons op `[Hα, OIII]` (0..1,5).
    pub matrix: [[f32; 2]; 3],
    /// Overspraak corrigeren (anders Hα = R, OIII = (G + B)/2).
    pub correct: bool,
    /// Kanalen wegen naar hun ruis.
    pub noise_weights: bool,
}

impl Default for DualbandOptions {
    fn default() -> Self {
        Self {
            matrix: DEFAULT_MATRIX,
            correct: true,
            noise_weights: true,
        }
    }
}

/// Uitkomst: twee lineaire mono-beelden.
#[derive(Debug, Clone)]
pub struct Extracted {
    pub ha: Image,
    pub oiii: Image,
    /// Achtergrond en ruis per invoerkanaal.
    pub background: [f32; 3],
    pub noise: [f32; 3],
}

/// Hα, OIII, achtergrond en ruis per invoerkanaal.
type Solved = (Vec<f32>, Vec<f32>, [f32; 3], [f32; 3]);

/// Hα en OIII per pixel uit drie vlakken (achtergrond eraf).
fn solve(planes: [&[f32]; 3], w: usize, h: usize, o: &DualbandOptions) -> Result<Solved, String> {
    let mut bg = [0f32; 3];
    let mut noise = [0f32; 3];
    let per: Vec<(f32, f32)> = crate::par::map(3, w * h * 3, |c| {
        (
            crate::channels::sky_level(planes[c], w, h),
            stack::fine_noise(planes[c], w, h).max(1e-7),
        )
    });
    for c in 0..3 {
        (bg[c], noise[c]) = per[c];
    }
    let n = w * h;
    let mut ha = vec![0f32; n];
    let mut oi = vec![0f32; n];
    // achtergrond terug op een sokkel (de gemiddelde achtergrond van de invoer)
    let ped = (bg[0] + bg[1] + bg[2]) / 3.0;
    if !o.correct {
        crate::par::chunks_mut2(&mut ha, &mut oi, crate::par::CHUNK, |i0, ha, oi| {
            for (k, (a, b)) in ha.iter_mut().zip(oi.iter_mut()).enumerate() {
                let i = i0 + k;
                *a = planes[0][i] - bg[0];
                *b = 0.5 * ((planes[1][i] - bg[1]) + (planes[2][i] - bg[2]));
                *a += ped;
                *b += ped;
            }
        });
    } else {
        let m = o.matrix;
        let wt: [f64; 3] = if o.noise_weights {
            noise.map(|s| 1.0 / (s as f64 * s as f64))
        } else {
            [1.0; 3]
        };
        // MᵀWM (2×2) en de inverse
        let (mut a11, mut a12, mut a22) = (0f64, 0f64, 0f64);
        for c in 0..3 {
            let (p, q) = (m[c][0] as f64, m[c][1] as f64);
            a11 += wt[c] * p * p;
            a12 += wt[c] * p * q;
            a22 += wt[c] * q * q;
        }
        let det = a11 * a22 - a12 * a12;
        if det.abs() < 1e-12 * (a11 * a22).abs().max(1e-30) {
            return Err(tr!("de mengmatrix scheidt Hα en OIII niet (kolommen evenredig)").into());
        }
        let (i11, i12, i22) = (a22 / det, -a12 / det, a11 / det);
        // rij-coëfficiënten: x = Σ_c k_c · y_c
        let mut kh = [0f32; 3];
        let mut ko = [0f32; 3];
        for c in 0..3 {
            let (p, q) = (m[c][0] as f64, m[c][1] as f64);
            kh[c] = (wt[c] * (i11 * p + i12 * q)) as f32;
            ko[c] = (wt[c] * (i12 * p + i22 * q)) as f32;
        }
        crate::par::chunks_mut2(&mut ha, &mut oi, crate::par::CHUNK, |i0, ha, oi| {
            for (k, (a, b)) in ha.iter_mut().zip(oi.iter_mut()).enumerate() {
                let i = i0 + k;
                let y = [
                    planes[0][i] - bg[0],
                    planes[1][i] - bg[1],
                    planes[2][i] - bg[2],
                ];
                *a = kh[0] * y[0] + kh[1] * y[1] + kh[2] * y[2];
                *b = ko[0] * y[0] + ko[1] * y[1] + ko[2] * y[2];
                *a += ped;
                *b += ped;
            }
        });
    }
    Ok((ha, oi, bg, noise))
}

/// Hα en OIII uit een (gedebayerd, lineair) RGB-beeld.
pub fn extract(rgb: &Image, o: &DualbandOptions) -> Result<Extracted, String> {
    if rgb.channels != 3 {
        return Err(
            tr!("dualband vraagt een kleurenbeeld (RGB) of een mozaïek met BAYERPAT").into(),
        );
    }
    let (w, h) = (rgb.width, rgb.height);
    let (ha, oi, background, noise) = solve([rgb.plane(0), rgb.plane(1), rgb.plane(2)], w, h, o)?;
    let mk = |d: Vec<f32>| Image {
        width: w,
        height: h,
        channels: 1,
        data: d,
    };
    Ok(Extracted {
        ha: mk(ha),
        oiii: mk(oi),
        background,
        noise,
    })
}

/// Hα en OIII rechtstreeks uit een Bayer-mozaïek (superpixel, half formaat).
pub fn extract_cfa(cfa: &Image, bayer: Bayer, o: &DualbandOptions) -> Result<Extracted, String> {
    if cfa.channels != 1 {
        return Err(tr!("een mozaïek heeft één kanaal").into());
    }
    let (w, h) = (cfa.width / 2, cfa.height / 2);
    if w < 2 || h < 2 {
        return Err(tr!("beeld te klein").into());
    }
    let mut planes = [vec![0f32; w * h], vec![0f32; w * h], vec![0f32; w * h]];
    for y in 0..h {
        for x in 0..w {
            let mut g = 0f32;
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (xx, yy) = (2 * x + dx, 2 * y + dy);
                let v = cfa.data[yy * cfa.width + xx];
                match bayer.color(xx, yy) {
                    0 => planes[0][y * w + x] = v,
                    1 => g += 0.5 * v,
                    _ => planes[2][y * w + x] = v,
                }
            }
            planes[1][y * w + x] = g;
        }
    }
    let (ha, oi, background, noise) = solve([&planes[0], &planes[1], &planes[2]], w, h, o)?;
    let mk = |d: Vec<f32>| Image {
        width: w,
        height: h,
        channels: 1,
        data: d,
    };
    Ok(Extracted {
        ha: mk(ha),
        oiii: mk(oi),
        background,
        noise,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};
    use crate::stats;

    /// Ware Hα- en OIII-kaarten (nevel, filament, sterren) en een OSC-opname met een bekende
    /// mengmatrix, achtergrond per kanaal en ruis.
    fn scene(w: usize, h: usize, m: [[f32; 2]; 3]) -> (Vec<f32>, Vec<f32>, Image) {
        let n = w * h;
        let mut ha = vec![0f32; n];
        let mut oi = vec![0f32; n];
        for i in 0..n {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let (u, v) = (x / w as f32, y / h as f32);
            ha[i] = 0.12 * (-((u - 0.35).powi(2) + (v - 0.5).powi(2)) / 0.02).exp()
                + 0.05 * (-((v - 0.3 - 0.3 * u).powi(2)) / 0.0008).exp();
            oi[i] = 0.06 * (-((u - 0.65).powi(2) + (v - 0.45).powi(2)) / 0.015).exp();
        }
        for k in 0..25usize {
            let x = 4.0 + ((k * 7919) % (w - 8)) as f32;
            let y = 4.0 + ((k * 104_729) % (h - 8)) as f32;
            add_gaussian(&mut ha, w, h, x, y, 0.2, 2.5);
            add_gaussian(&mut oi, w, h, x, y, 0.15, 2.5);
        }
        let bg = [0.08f32, 0.10, 0.07];
        let img = Image::from_fn(w, h, 3, |x, y, c| {
            let i = y * w + x;
            bg[c] + m[c][0] * ha[i] + m[c][1] * oi[i] + 0.0015 * gauss(i, 600 + c as u64)
        });
        (ha, oi, img)
    }

    fn rms_err(got: &Image, truth: &[f32]) -> f32 {
        // vergelijk boven de eigen achtergrond (mediaan)
        let gb = stats::median(&got.data);
        let tb = stats::median(truth);
        let s: f32 = got
            .data
            .iter()
            .zip(truth)
            .map(|(g, t)| ((g - gb) - (t - tb)).powi(2))
            .sum();
        (s / truth.len() as f32).sqrt()
    }

    #[test]
    fn crosstalk_correction_recovers_planted_maps() {
        let (w, h) = (200, 140);
        let m = [[1.0, 0.12], [0.15, 0.75], [0.06, 0.6]];
        let (ha, oi, img) = scene(w, h, m);
        let o = DualbandOptions {
            matrix: m,
            ..Default::default()
        };
        let r = extract(&img, &o).unwrap();
        let (eh, eo) = (rms_err(&r.ha, &ha), rms_err(&r.oiii, &oi));
        // eenvoudig: Hα = R, OIII = (G + B)/2 (eigen schaal: vergelijk na beste schaal)
        let simple = extract(
            &img,
            &DualbandOptions {
                correct: false,
                ..o
            },
        )
        .unwrap();
        let best = |got: &Image, truth: &[f32]| {
            let gb = stats::median(&got.data);
            let tb = stats::median(truth);
            let (mut sgt, mut stt) = (0f32, 0f32);
            for (g, t) in got.data.iter().zip(truth) {
                sgt += (g - gb) * (t - tb);
                stt += (t - tb).powi(2);
            }
            let k = sgt / stt;
            let s: f32 = got
                .data
                .iter()
                .zip(truth)
                .map(|(g, t)| ((g - gb) / k - (t - tb)).powi(2))
                .sum();
            (s / truth.len() as f32).sqrt()
        };
        let (sh, so) = (best(&simple.ha, &ha), best(&simple.oiii, &oi));
        // gecorrigeerd: fout dicht bij de ruis; eenvoudig: duidelijk slechter
        assert!(eh < 0.004 && eo < 0.004, "gecorrigeerd {eh} {eo}");
        assert!(so > 1.8 * eo, "OIII eenvoudig {so} vs {eo}");
        // Hα: over het hele beeld bepaalt de ruis de fout ({sh} vs {eh} is daarom geen goede
        // maat); het lek in een gebied met alleen OIII (11×11 gemiddeld) wel
        // gemiddelde fout (uitkomst − waarheid, elk boven de eigen achtergrond) in 11×11
        let leak = |img: &Image, truth: &[f32], (cx, cy): (usize, usize)| {
            let (b, tb) = (stats::median(&img.data), stats::median(truth));
            let mut s = 0f32;
            for y in cy - 5..=cy + 5 {
                for x in cx - 5..=cx + 5 {
                    s += (img.data[y * w + x] - b) - (truth[y * w + x] - tb);
                }
            }
            s / 121.0
        };
        let (oc, hc) = ((w * 65 / 100, h * 45 / 100), (w * 35 / 100, h / 2));
        let (lc, ls) = (leak(&r.ha, &ha, oc), leak(&simple.ha, &ha, oc));
        assert!(lc.abs() < 0.0015, "Hα-lek gecorrigeerd {lc}");
        assert!(ls > 0.005, "Hα-lek eenvoudig {ls}");
        let (lc, ls) = (leak(&r.oiii, &oi, hc), leak(&simple.oiii, &oi, hc));
        assert!(lc.abs() < 0.0015, "OIII-lek gecorrigeerd {lc}");
        assert!(ls > 0.008, "OIII-lek eenvoudig {ls}");
        assert!(sh > 0.0, "{sh}");
    }

    #[test]
    fn extraction_from_the_mosaic() {
        let (w, h) = (200, 140);
        let m = DEFAULT_MATRIX;
        let (ha, oi, img) = scene(w, h, m);
        let bayer = Bayer::parse("RGGB").unwrap();
        let cfa = Image::from_fn(w, h, 1, |x, y, _| img.get(x, y, bayer.color(x, y) as usize));
        let r = extract_cfa(&cfa, bayer, &DualbandOptions::default()).unwrap();
        assert_eq!((r.ha.width, r.ha.height), (w / 2, h / 2));
        // waarheid op half formaat: het R-pixel van elk 2×2-blok voor Hα, gemiddelde voor OIII
        let half = |t: &[f32]| -> Vec<f32> {
            (0..(w / 2) * (h / 2))
                .map(|j| {
                    let (x, y) = (2 * (j % (w / 2)), 2 * (j / (w / 2)));
                    0.25 * (t[y * w + x]
                        + t[y * w + x + 1]
                        + t[(y + 1) * w + x]
                        + t[(y + 1) * w + x + 1])
                })
                .collect()
        };
        let (th, to) = (half(&ha), half(&oi));
        // tolerantie ruimer: de drie kleuren van een superpixel liggen niet op dezelfde plek
        assert!(rms_err(&r.ha, &th) < 0.01, "{}", rms_err(&r.ha, &th));
        assert!(rms_err(&r.oiii, &to) < 0.01, "{}", rms_err(&r.oiii, &to));
        // fouten
        assert!(extract(&cfa, &DualbandOptions::default()).is_err());
        let bad = DualbandOptions {
            matrix: [[1.0, 1.0], [0.5, 0.5], [0.2, 0.2]],
            ..Default::default()
        };
        assert!(extract(&img, &bad).is_err());
        let j = serde_json::to_string(&DualbandOptions::default()).unwrap();
        assert_eq!(
            serde_json::from_str::<DualbandOptions>(&j).unwrap(),
            DualbandOptions::default()
        );
    }
}
