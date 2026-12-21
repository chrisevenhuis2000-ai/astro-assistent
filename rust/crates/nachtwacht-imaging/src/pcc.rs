//! Fotometrische kleurkalibratie (PCC): de witbalans uit de kleuren van echte sterren.
//!
//! Werkwijze volgens Vicent Peris en Juan Conejero, tutorial *Photometric Color Calibration*
//! (pixinsight.com, openbaar); eigen implementatie, met deze eigen keuzes waar de tutorial
//! niets vastlegt:
//! 1. **Plate solving, niet blind.** Met de benaderde beeldmiddelpunt (RA/Dec uit de
//!    FITS-header van NINA) en pixelschaal (brandpuntsafstand en pixelgrootte) wordt de
//!    catalogus gnomonisch geprojecteerd en met dezelfde vierhoek-koppeling als bij het
//!    stapelen op de gevonden sterren gelegd; draaiing en spiegeling worden gevonden.
//! 2. **Apertuurfotometrie** per kanaal; achtergrond als mediaan van een ring rond de ster
//!    (de tutorial gebruikt een MMT-achtergrond; een ring is de klassieke variant).
//! 3. **Kleurindices**: instrumenteel `B−G` en `R−G` (magnitudes), catalogus `B−V` en `r'−V`
//!    (APASS).
//! 4. **Uitschieters** weg met de Qn-schaal (Rousseeuw & Croux 1993) op 3σ, dan een
//!    **robuuste lijn** (kleinste absolute afwijking) per relatie.
//! 5. **Witreferentie**: haar cataloguskleur via de lijnen naar instrumentkleur, en dan
//!    de kanaalfactoren die haar grijs maken: `k_B = 10^(0,4·(B−G)_wit)`,
//!    `k_R = 10^(0,4·(R−G)_wit)`, `k_G = 1`. Standaard de zon (G2V): `B−V = 0,65`
//!    (Ramírez e.a. 2012), `r'−V = −0,17` (uit g−r = 0,44 met de omrekening van Jester e.a.
//!    2005).
//! 6. Daarna de achtergrond per kanaal gelijkgetrokken (neutraal grijs).

use crate::image::Image;
use crate::register::{register, Affine, RegisterOptions};
use crate::stars::{self, DetectOptions, Star};
use nachtwacht_i18n::tr;

/// Ster uit de catalogus.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatStar {
    pub ra: f64,
    pub dec: f64,
    pub v: f64,
    /// Johnson B − V
    pub bv: f64,
    /// Sloan r' − V
    pub rv: f64,
}

/// Witreferentie: (B−V, r'−V).
pub const WHITE_SUN: (f64, f64) = (0.65, -0.17);

/// Gnomonische projectie rond (ra0, dec0) in graden → standaardcoördinaten (ξ, η) in graden.
pub fn gnomonic(ra: f64, dec: f64, ra0: f64, dec0: f64) -> Option<(f64, f64)> {
    let (a, d, a0, d0) = (
        ra.to_radians(),
        dec.to_radians(),
        ra0.to_radians(),
        dec0.to_radians(),
    );
    let cosc = d0.sin() * d.sin() + d0.cos() * d.cos() * (a - a0).cos();
    if cosc <= 0.0 {
        return None;
    }
    let xi = d.cos() * (a - a0).sin() / cosc;
    let eta = (d0.cos() * d.sin() - d0.sin() * d.cos() * (a - a0).cos()) / cosc;
    Some((xi.to_degrees(), eta.to_degrees()))
}

/// Oplossing van de plate solve: catalogus (ξ, η in boogseconden) → pixel.
#[derive(Debug, Clone)]
pub struct Solution {
    pub transform: Affine,
    pub matched: usize,
    pub rms_px: f64,
    pub mirrored: bool,
    /// Gemeten schaal in boogseconden per pixel.
    pub scale: f64,
    /// Draaiing in graden.
    pub rotation: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Field {
    pub ra: f64,
    pub dec: f64,
    /// Boogseconden per pixel (benaderd).
    pub scale: f64,
}

/// Catalogusster in pixeleenheden rond het beeldmidden (voor de koppeling).
fn project(cat: &[CatStar], f: &Field, mirror: bool) -> Vec<(usize, Star)> {
    cat.iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let (xi, eta) = gnomonic(s.ra, s.dec, f.ra, f.dec)?;
            // oost links (zoals aan de hemel gezien); y naar beneden
            let mut x = -xi * 3600.0 / f.scale;
            let y = -eta * 3600.0 / f.scale;
            if mirror {
                x = -x;
            }
            Some((
                i,
                Star {
                    x: x as f32,
                    y: y as f32,
                    flux: 10f32.powf(-0.4 * s.v as f32),
                    peak: 1.0,
                    fwhm: 3.0,
                    roundness: 1.0,
                },
            ))
        })
        .collect()
}

/// Leg de catalogus op de gevonden sterren (posities rond het beeldmidden).
pub fn solve(
    detected: &[Star],
    w: usize,
    h: usize,
    cat: &[CatStar],
    f: &Field,
) -> Option<Solution> {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let radius = (w.min(h) as f32) / 2.0;
    // alleen sterren binnen dezelfde cirkel: dan maakt de onbekende draaiing niet uit
    let det: Vec<Star> = detected
        .iter()
        .filter(|s| ((s.x - cx).powi(2) + (s.y - cy).powi(2)).sqrt() < radius)
        .map(|s| Star {
            x: s.x - cx,
            y: s.y - cy,
            ..*s
        })
        .collect();
    let mut best: Option<Solution> = None;
    for mirror in [false, true] {
        let mut proj: Vec<Star> = project(cat, f, mirror)
            .into_iter()
            .map(|(_, s)| s)
            .filter(|s| (s.x * s.x + s.y * s.y).sqrt() < radius * 1.1)
            .collect();
        proj.sort_by(|a, b| b.flux.total_cmp(&a.flux));
        let o = RegisterOptions {
            quad_stars: 50,
            code_tolerance: 0.012,
            match_radius: 3.0,
            distortion: false,
        };
        if let Some(r) = register(&proj, &det, &o) {
            let t = r.transform;
            let s = Solution {
                transform: Affine {
                    c: t.c + cx as f64,
                    f: t.f + cy as f64,
                    ..t
                },
                matched: r.matched,
                rms_px: r.rms,
                mirrored: mirror,
                scale: f.scale / t.scale(),
                rotation: t.rotation_deg(),
            };
            if best.as_ref().is_none_or(|b| s.matched > b.matched) {
                best = Some(s);
            }
        }
    }
    best.filter(|s| s.matched >= 8)
}

/// Flux per kanaal in een apertuur, achtergrond uit een ring.
pub fn aperture(img: &Image, x: f32, y: f32, r: f32) -> Option<Vec<f32>> {
    let (w, h) = (img.width as isize, img.height as isize);
    let (r_in, r_out) = (1.5 * r, 2.5 * r);
    let ro = r_out.ceil() as isize;
    let (xi, yi) = (x.round() as isize, y.round() as isize);
    if xi - ro < 0 || yi - ro < 0 || xi + ro >= w || yi + ro >= h {
        return None;
    }
    let mut out = vec![];
    for c in 0..img.channels {
        let p = img.plane(c);
        let (mut sum, mut n) = (0f64, 0usize);
        let mut ring = vec![];
        for yy in yi - ro..=yi + ro {
            for xx in xi - ro..=xi + ro {
                let d = ((xx as f32 - x).powi(2) + (yy as f32 - y).powi(2)).sqrt();
                let v = p[(yy * w + xx) as usize];
                if d <= r {
                    sum += v as f64;
                    n += 1;
                } else if d >= r_in && d <= r_out {
                    ring.push(v);
                }
            }
        }
        let bg = crate::stats::median(&ring);
        out.push((sum - bg as f64 * n as f64) as f32);
    }
    Some(out)
}

/// Qn-schaal (Rousseeuw & Croux 1993): k-de kleinste paarafstand, k = C(h, 2), h = n/2 + 1.
pub fn qn(v: &[f64]) -> f64 {
    let n = v.len();
    if n < 2 {
        return 0.0;
    }
    let mut d = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in i + 1..n {
            d.push((v[i] - v[j]).abs());
        }
    }
    let hh = n / 2 + 1;
    let k = (hh * (hh - 1) / 2).clamp(1, d.len());
    let (_, kth, _) = d.select_nth_unstable_by(k - 1, f64::total_cmp);
    2.2219 * *kth
}

/// Lijn y = a·x + b met kleinste absolute afwijking (iteratief herwogen kleinste kwadraten).
pub fn lad_fit(x: &[f64], y: &[f64]) -> Option<(f64, f64)> {
    if x.len() < 3 {
        return None;
    }
    let mut wts = vec![1.0f64; x.len()];
    let mut ab = (0.0, 0.0);
    for _ in 0..50 {
        let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..x.len() {
            let w = wts[i];
            sw += w;
            sx += w * x[i];
            sy += w * y[i];
            sxx += w * x[i] * x[i];
            sxy += w * x[i] * y[i];
        }
        let det = sw * sxx - sx * sx;
        if det.abs() < 1e-12 {
            return None;
        }
        let a = (sw * sxy - sx * sy) / det;
        let b = (sy - a * sx) / sw;
        let done = (a - ab.0).abs() < 1e-9 && (b - ab.1).abs() < 1e-9;
        ab = (a, b);
        if done {
            break;
        }
        for i in 0..x.len() {
            wts[i] = 1.0 / (y[i] - a * x[i] - b).abs().max(1e-6);
        }
    }
    Some(ab)
}

/// Een gekoppelde ster: catalogus- en gemeten kleur.
#[derive(Debug, Clone, Copy)]
pub struct ColorPoint {
    pub bv: f64,
    pub rv: f64,
    /// m_B − m_G
    pub bg: f64,
    /// m_R − m_G
    pub rg: f64,
}

#[derive(Debug, Clone)]
pub struct Calibration {
    pub solution: Solution,
    pub points: Vec<ColorPoint>,
    /// Gebruikt na het weggooien van uitschieters.
    pub used: usize,
    /// (helling, snijpunt) van B−G tegen B−V en van R−G tegen r'−V.
    pub fit_b: (f64, f64),
    pub fit_r: (f64, f64),
    /// Factoren voor R, G, B.
    pub factors: [f32; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct PccOptions {
    /// Sterren met een piek boven deze waarde (0..1) tellen niet mee.
    pub saturation: f32,
    pub white: (f64, f64),
}

impl Default for PccOptions {
    fn default() -> Self {
        Self {
            saturation: 0.9,
            white: WHITE_SUN,
        }
    }
}

/// Meet en bereken de kanaalfactoren (past het beeld niet aan).
pub fn calibrate(
    img: &Image,
    cat: &[CatStar],
    field: &Field,
    o: &PccOptions,
) -> Result<Calibration, String> {
    if img.channels != 3 {
        return Err(tr!("kleurkalibratie vraagt een RGB-beeld (eerst debayeren)").to_string());
    }
    let lum = stars::luminance(img);
    let det = stars::detect(
        &lum,
        img.width,
        img.height,
        &DetectOptions {
            threshold: 5.0,
            max_stars: 1500,
            ..Default::default()
        },
    );
    if det.len() < 10 {
        return Err(tr!(
            "Te weinig sterren gevonden in het beeld ({a}; minstens 10 nodig).",
            a = det.len()
        ));
    }
    let solution = solve(&det, img.width, img.height, cat, field)
        .ok_or_else(|| tr!("Plate solve mislukt: de catalogus past niet op de sterren in het beeld. Klopt het beeldmidden (RA/Dec) en de pixelschaal (brandpuntsafstand en pixelgrootte)?").to_string())?;
    let fwhm = stars::median_fwhm(&det).max(1.5);
    let r = (2.0 * fwhm).max(4.0);
    // catalogus op het beeld, dan per catalogusster de dichtstbijzijnde gevonden ster
    let proj = project(cat, field, solution.mirrored);
    let maxv: Vec<f32> = (0..3)
        .map(|c| img.plane(c).iter().copied().fold(f32::MIN, f32::max))
        .collect();
    let mut points = vec![];
    for (i, s) in proj {
        let (x, y) = solution.transform.apply(s.x as f64, s.y as f64);
        let Some(d) = det
            .iter()
            .filter(|d| ((d.x as f64 - x).powi(2) + (d.y as f64 - y).powi(2)) < 4.0)
            .min_by(|a, b| {
                let da = (a.x as f64 - x).powi(2) + (a.y as f64 - y).powi(2);
                let db = (b.x as f64 - x).powi(2) + (b.y as f64 - y).powi(2);
                da.total_cmp(&db)
            })
        else {
            continue;
        };
        // verzadiging
        let (px, py) = (d.x.round() as usize, d.y.round() as usize);
        if (0..3).any(|c| img.plane(c)[py * img.width + px] >= o.saturation * maxv[c].max(1e-6)) {
            continue;
        }
        let Some(f) = aperture(img, d.x, d.y, r) else {
            continue;
        };
        if f.iter().any(|v| *v <= 0.0) {
            continue;
        }
        let m = |v: f32| -2.5 * (v as f64).log10();
        let c = cat[i];
        if !(c.bv.is_finite() && c.rv.is_finite()) {
            continue;
        }
        points.push(ColorPoint {
            bv: c.bv,
            rv: c.rv,
            bg: m(f[2]) - m(f[1]),
            rg: m(f[0]) - m(f[1]),
        });
    }
    if points.len() < 8 {
        return Err(tr!(
            "Te weinig bruikbare sterren voor de kleur ({a}; minstens 8 nodig): verzadigd, te zwak of zonder kleur in de catalogus.",
            a = points.len()
        ));
    }
    // uitschieters: 3σ (Qn) rond een eerste robuuste lijn, voor beide relaties
    let first_b = lad_fit(
        &points.iter().map(|p| p.bv).collect::<Vec<_>>(),
        &points.iter().map(|p| p.bg).collect::<Vec<_>>(),
    )
    .ok_or_else(|| tr!("lijnfit mislukt").to_string())?;
    let first_r = lad_fit(
        &points.iter().map(|p| p.rv).collect::<Vec<_>>(),
        &points.iter().map(|p| p.rg).collect::<Vec<_>>(),
    )
    .ok_or_else(|| tr!("lijnfit mislukt").to_string())?;
    let res_b: Vec<f64> = points
        .iter()
        .map(|p| p.bg - first_b.0 * p.bv - first_b.1)
        .collect();
    let res_r: Vec<f64> = points
        .iter()
        .map(|p| p.rg - first_r.0 * p.rv - first_r.1)
        .collect();
    let (sb, sr) = (qn(&res_b).max(1e-6), qn(&res_r).max(1e-6));
    let med = |v: &[f64]| {
        let mut s = v.to_vec();
        s.sort_by(f64::total_cmp);
        s[s.len() / 2]
    };
    let (mb, mr) = (med(&res_b), med(&res_r));
    let keep: Vec<ColorPoint> = points
        .iter()
        .zip(res_b.iter().zip(&res_r))
        .filter(|(_, (b, r))| (*b - mb).abs() <= 3.0 * sb && (*r - mr).abs() <= 3.0 * sr)
        .map(|(p, _)| *p)
        .collect();
    let fit_b = lad_fit(
        &keep.iter().map(|p| p.bv).collect::<Vec<_>>(),
        &keep.iter().map(|p| p.bg).collect::<Vec<_>>(),
    )
    .ok_or_else(|| tr!("lijnfit mislukt").to_string())?;
    let fit_r = lad_fit(
        &keep.iter().map(|p| p.rv).collect::<Vec<_>>(),
        &keep.iter().map(|p| p.rg).collect::<Vec<_>>(),
    )
    .ok_or_else(|| tr!("lijnfit mislukt").to_string())?;
    let bg_w = fit_b.0 * o.white.0 + fit_b.1;
    let rg_w = fit_r.0 * o.white.1 + fit_r.1;
    let factors = [
        10f64.powf(0.4 * rg_w) as f32,
        1.0,
        10f64.powf(0.4 * bg_w) as f32,
    ];
    Ok(Calibration {
        solution,
        used: keep.len(),
        points,
        fit_b,
        fit_r,
        factors,
    })
}

/// "05 35 17.3" of "-05 23 28" (ook met : of h/m/s) → getal in eenheden van het eerste veld.
pub fn sexagesimal(v: &str) -> Option<f64> {
    let t: String = v
        .trim()
        .trim_matches('\'')
        .chars()
        .map(|c| {
            if c.is_ascii_digit() || c == '.' || c == '-' || c == '+' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let parts: Vec<f64> = t
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    let first = *parts.first()?;
    let neg = v.trim().trim_matches('\'').trim().starts_with('-');
    let mag =
        first.abs() + parts.get(1).unwrap_or(&0.0) / 60.0 + parts.get(2).unwrap_or(&0.0) / 3600.0;
    Some(if neg { -mag } else { mag })
}

/// Beeldmidden (graden) uit de header: RA/DEC in graden (NINA), anders OBJCTRA/OBJCTDEC.
pub fn header_center(hdr: &crate::fits::Header) -> Option<(f64, f64)> {
    if let (Some(ra), Some(dec)) = (hdr.get_f64("RA"), hdr.get_f64("DEC")) {
        return Some((ra, dec));
    }
    let ra = sexagesimal(hdr.get("OBJCTRA")?)? * 15.0;
    let dec = sexagesimal(hdr.get("OBJCTDEC")?)?;
    Some((ra, dec))
}

/// Brandpuntsafstand (mm) en pixelgrootte (µm, inclusief binning) uit de header, als ze er
/// staan. XPIXSZ van NINA is al inclusief binning.
pub fn header_optics(hdr: &crate::fits::Header) -> (Option<f64>, Option<f64>) {
    (
        hdr.get_f64("FOCALLEN").filter(|f| *f > 0.0),
        hdr.get_f64("XPIXSZ").filter(|p| *p > 0.0),
    )
}

/// Pixelschaal in boogseconden: 206,265 · pixel (µm) / brandpunt (mm).
pub fn pixel_scale(focal_mm: f64, pixel_um: f64) -> f64 {
    206.265 * pixel_um / focal_mm.max(1e-6)
}

/// Pas de factoren toe en trek de achtergrond per kanaal gelijk (naar die van groen).
pub fn apply(img: &mut Image, factors: [f32; 3]) {
    for (c, k) in factors.iter().enumerate().take(img.channels) {
        img.plane_mut(c).iter_mut().for_each(|v| *v *= k);
    }
    if img.channels == 3 {
        let bg: Vec<f32> = (0..3).map(|c| crate::stats::median(img.plane(c))).collect();
        for c in [0, 2] {
            let d = bg[1] - bg[c];
            img.plane_mut(c).iter_mut().for_each(|v| *v += d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::gauss;

    #[test]
    fn helpers() {
        let (xi, eta) = gnomonic(10.5, 41.0, 10.0, 41.0).unwrap();
        assert!((xi - 0.5 * 41f64.to_radians().cos()).abs() < 1e-3 && eta.abs() < 0.01);
        let v: Vec<f64> = (0..101).map(|i| i as f64 / 100.0).collect();
        assert!(qn(&v) > 0.2 && qn(&v) < 0.35);
        let x: Vec<f64> = (0..30).map(|i| i as f64 * 0.1).collect();
        let mut y: Vec<f64> = x.iter().map(|x| 0.8 * x + 0.3).collect();
        y[5] += 4.0; // uitschieter
        let (a, b) = lad_fit(&x, &y).unwrap();
        assert!((a - 0.8).abs() < 1e-3 && (b - 0.3).abs() < 1e-3);
    }

    /// Sterrenveld met bekende kleuren en een gedraaide, gespiegelde camera.
    #[test]
    fn solves_and_recovers_white_balance() {
        let (w, h) = (900, 600);
        let field = Field {
            ra: 83.8,
            dec: -5.4,
            scale: 1.85,
        };
        // catalogus: 400 sterren in een cirkel van ~0,35°
        let mut k = 77u64;
        let mut rnd = || {
            k ^= k << 13;
            k ^= k >> 7;
            k ^= k << 17;
            (k % 1_000_000) as f64 / 1e6
        };
        let cat: Vec<CatStar> = (0..400)
            .map(|_| {
                let bv = -0.1 + 1.6 * rnd();
                CatStar {
                    ra: field.ra + (rnd() - 0.5) * 0.7 / field.dec.to_radians().cos(),
                    dec: field.dec + (rnd() - 0.5) * 0.7,
                    v: 9.0 + 5.0 * rnd(),
                    bv,
                    rv: -0.45 * bv + 0.1 + 0.05 * (rnd() - 0.5),
                }
            })
            .collect();
        // camera: draaiing 37°, gespiegeld, schaal 1,9"/px (niet precies de gok), verschoven
        let (rot, scale) = (37f64.to_radians(), 1.9);
        let (s, c) = rot.sin_cos();
        // instrument: B−G = 0,9·(B−V) + 0,25 ; R−G = 1,1·(r'−V) − 0,15
        let mut img = Image::new(w, h, 3);
        for ch in 0..3 {
            for (i, v) in img.plane_mut(ch).iter_mut().enumerate() {
                *v = 0.05 + 0.0015 * gauss(i, 40 + ch as u64);
            }
        }
        for st in &cat {
            let (xi, eta) = gnomonic(st.ra, st.dec, field.ra, field.dec).unwrap();
            let (u, v) = (xi * 3600.0 / scale, -eta * 3600.0 / scale); // gespiegeld: +xi
            let x = c * u - s * v + w as f64 / 2.0 + 12.0;
            let y = s * u + c * v + h as f64 / 2.0 - 7.0;
            if x < 10.0 || y < 10.0 || x > (w - 10) as f64 || y > (h - 10) as f64 {
                continue;
            }
            let g = 10f64.powf(-0.4 * (st.v - 9.0)) * 0.6;
            let bg = 0.9 * st.bv + 0.25;
            let rg = 1.1 * st.rv - 0.15;
            let fl = [g * 10f64.powf(-0.4 * rg), g, g * 10f64.powf(-0.4 * bg)];
            for (ch, f) in fl.iter().enumerate() {
                stars::add_gaussian(img.plane_mut(ch), w, h, x as f32, y as f32, *f as f32, 3.0);
            }
        }
        let cal = calibrate(&img, &cat, &field, &PccOptions::default()).unwrap();
        assert!(cal.solution.mirrored, "{:?}", cal.solution);
        assert!(
            (cal.solution.scale - 1.9).abs() < 0.02,
            "{:?}",
            cal.solution
        );
        assert!(cal.used > 50, "{}", cal.used);
        assert!(
            (cal.fit_b.0 - 0.9).abs() < 0.08 && (cal.fit_b.1 - 0.25).abs() < 0.06,
            "{:?}",
            cal.fit_b
        );
        assert!(
            (cal.fit_r.0 - 1.1).abs() < 0.3 && (cal.fit_r.1 + 0.15).abs() < 0.08,
            "{:?}",
            cal.fit_r
        );
        // na kalibratie: een G2V-ster heeft gelijke flux in R, G, B
        let want_b = 10f64.powf(0.4 * (0.9 * WHITE_SUN.0 + 0.25)) as f32;
        let want_r = 10f64.powf(0.4 * (1.1 * WHITE_SUN.1 - 0.15)) as f32;
        assert!(
            (cal.factors[2] / want_b - 1.0).abs() < 0.05,
            "{:?} {want_b}",
            cal.factors
        );
        assert!(
            (cal.factors[0] / want_r - 1.0).abs() < 0.05,
            "{:?} {want_r}",
            cal.factors
        );
        let mut out = img.clone();
        apply(&mut out, cal.factors);
        let bg: Vec<f32> = (0..3).map(|c| crate::stats::median(out.plane(c))).collect();
        assert!((bg[0] - bg[1]).abs() < 1e-4 && (bg[2] - bg[1]).abs() < 1e-4);
    }
}
