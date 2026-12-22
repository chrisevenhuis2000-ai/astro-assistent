//! Draaien, spiegelen en retoucheren: het beeld rechtzetten en vlekken wegwerken.
//!
//! Een vlek (satellietflits die het stapelen overleefde, een stofdonut, een hete pixelgroep)
//! verdwijnt op twee manieren. **Klonen** kopieert een stukje van een andere plek, met een
//! zachte rand. **Opvullen** heeft geen bron nodig: de waarden op een ring net buiten de
//! vlek worden naar binnen geïnterpoleerd (gewogen met de omgekeerde afstand in het
//! kwadraat) en krijgen dezelfde fijne ruis als de ring, zodat de plek niet glad afsteekt.

use serde::{Deserialize, Serialize};

use crate::image::Image;
use crate::stats;

/// Eén vlek. Plaatsen als deel van breedte en hoogte, de straal als deel van de breedte,
/// zodat dezelfde stap op een verkleind voorbeeld en op het volle beeld klopt.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub straal: f32,
    /// Waar de kopie vandaan komt; zonder bron wordt de vlek opgevuld uit de omgeving.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bron: Option<[f32; 2]>,
}

/// Draai `kwartslagen` × 90° met de klok mee, na het spiegelen (horizontaal = links en
/// rechts verwisselen).
pub fn orient(img: &Image, kwartslagen: u32, spiegel_h: bool, spiegel_v: bool) -> Image {
    let (w, h) = (img.width, img.height);
    let q = kwartslagen % 4;
    let (ow, oh) = if q % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = Image::new(ow, oh, img.channels);
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for oy in 0..oh {
            for ox in 0..ow {
                // terug naar de plek in het gespiegelde beeld
                let (mx, my) = match q {
                    0 => (ox, oy),
                    1 => (oy, h - 1 - ox),
                    2 => (w - 1 - ox, h - 1 - oy),
                    _ => (w - 1 - oy, ox),
                };
                let sx = if spiegel_h { w - 1 - mx } else { mx };
                let sy = if spiegel_v { h - 1 - my } else { my };
                dst[oy * ow + ox] = src[sy * w + sx];
            }
        }
    }
    out
}

/// Waar een punt (deel van breedte en hoogte) na [`orient`] terechtkomt.
pub fn orient_point(p: [f32; 2], kwartslagen: u32, spiegel_h: bool, spiegel_v: bool) -> [f32; 2] {
    let x = if spiegel_h { 1.0 - p[0] } else { p[0] };
    let y = if spiegel_v { 1.0 - p[1] } else { p[1] };
    match kwartslagen % 4 {
        0 => [x, y],
        1 => [1.0 - y, x],
        2 => [1.0 - x, 1.0 - y],
        _ => [y, 1.0 - x],
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Gewicht van de retouche op afstand `d` van het midden: 1 in de kern, naar 0 op de rand.
fn weight(d: f32, r: f32, zacht: f32) -> f32 {
    let inner = r * (1.0 - zacht.clamp(0.0, 0.95));
    if d <= inner {
        1.0
    } else {
        smooth((r - d) / (r - inner).max(1e-3))
    }
}

/// Vaste "willekeur" per pixel (zelfde uitkomst bij elk aantal kernen en elke herhaling):
/// ongeveer normaal verdeeld met σ = 1.
fn noise(x: usize, y: usize, c: usize) -> f32 {
    let mut s = (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f)
        ^ (c as u64).wrapping_mul(0x1656_67b1_9e37_79f9);
    let mut sum = 0.0f32;
    for _ in 0..4 {
        s ^= s >> 33;
        s = s.wrapping_mul(0xff51_afd7_ed55_8ccd);
        s ^= s >> 33;
        sum += (s >> 40) as f32 / (1u64 << 24) as f32;
    }
    // som van vier uniforme getallen: gemiddelde 2, σ = √(4/12)
    (sum - 2.0) / (1.0f32 / 3.0).sqrt()
}

fn clone_spot(img: &mut Image, cx: f32, cy: f32, r: f32, zacht: f32, sx: f32, sy: f32) {
    let (w, h) = (img.width as isize, img.height as isize);
    let (dx, dy) = ((sx - cx).round() as isize, (sy - cy).round() as isize);
    let before = img.clone();
    let ri = r.ceil() as isize;
    let (icx, icy) = (cx.round() as isize, cy.round() as isize);
    for y in (icy - ri).max(0)..=(icy + ri).min(h - 1) {
        for x in (icx - ri).max(0)..=(icx + ri).min(w - 1) {
            let d = (((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)) as f32).sqrt();
            if d > r {
                continue;
            }
            let (ux, uy) = (x + dx, y + dy);
            if ux < 0 || uy < 0 || ux >= w || uy >= h {
                continue;
            }
            let k = weight(d, r, zacht);
            for c in 0..img.channels {
                let s = before.plane(c)[(uy * w + ux) as usize];
                let p = &mut img.plane_mut(c)[(y * w + x) as usize];
                *p = *p * (1.0 - k) + s * k;
            }
        }
    }
}

fn heal_spot(img: &mut Image, cx: f32, cy: f32, r: f32, zacht: f32) {
    let (w, h) = (img.width as isize, img.height as isize);
    let before = img.clone();
    // monsters op een ring net buiten de vlek: de mediaan van een klein vakje per monster
    let ring = r * 1.3 + 1.5;
    let n = ((2.0 * std::f32::consts::PI * ring / 2.0).ceil() as usize).clamp(12, 96);
    let half = ((r * 0.15).round() as isize).clamp(1, 3);
    let ri = r.ceil() as isize;
    let (icx, icy) = (cx.round() as isize, cy.round() as isize);
    for c in 0..img.channels {
        let src = before.plane(c);
        let mut samples: Vec<(f32, f32, f32)> = vec![];
        let mut diffs: Vec<f32> = vec![];
        for i in 0..n {
            let a = i as f32 / n as f32 * 2.0 * std::f32::consts::PI;
            let (px, py) = (cx + ring * a.cos(), cy + ring * a.sin());
            let (ix, iy) = (px.round() as isize, py.round() as isize);
            let mut vals = vec![];
            for yy in (iy - half).max(0)..=(iy + half).min(h - 1) {
                for xx in (ix - half).max(0)..=(ix + half).min(w - 1) {
                    vals.push(src[(yy * w + xx) as usize]);
                    if xx + 1 < w {
                        diffs.push(src[(yy * w + xx + 1) as usize] - src[(yy * w + xx) as usize]);
                    }
                }
            }
            if !vals.is_empty() {
                samples.push((px, py, stats::median(&vals)));
            }
        }
        if samples.is_empty() {
            continue;
        }
        // ruis van pixel tot pixel op de ring (verschil van buren heeft √2 keer de ruis)
        let sigma = if diffs.len() > 8 {
            stats::sigma_mad(&diffs) / std::f32::consts::SQRT_2
        } else {
            0.0
        };
        let dst = img.plane_mut(c);
        for y in (icy - ri).max(0)..=(icy + ri).min(h - 1) {
            for x in (icx - ri).max(0)..=(icx + ri).min(w - 1) {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d > r {
                    continue;
                }
                let (mut num, mut den) = (0.0f32, 0.0f32);
                for (px, py, v) in &samples {
                    let q = 1.0 / ((x as f32 - px).powi(2) + (y as f32 - py).powi(2)).max(0.25);
                    num += v * q;
                    den += q;
                }
                let fill = num / den + sigma * noise(x as usize, y as usize, c);
                let k = weight(d, r, zacht);
                let p = &mut dst[(y * w + x) as usize];
                *p = *p * (1.0 - k) + fill * k;
            }
        }
    }
}

/// Werk de vlekken weg, in volgorde. `zacht` (0..1) is het deel van de straal dat geleidelijk
/// overloopt.
pub fn retouch(img: &Image, spots: &[Spot], zacht: f32) -> Image {
    let mut out = img.clone();
    let (w, h) = (img.width as f32, img.height as f32);
    for s in spots {
        let r = (s.straal * w).max(1.0);
        let (cx, cy) = (s.x * w - 0.5, s.y * h - 0.5);
        match s.bron {
            Some([bx, by]) => clone_spot(&mut out, cx, cy, r, zacht, bx * w - 0.5, by * h - 0.5),
            None => heal_spot(&mut out, cx, cy, r, zacht),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_moves_pixels_and_points_alike() {
        let img = Image::from_fn(6, 4, 2, |x, y, c| (x + 10 * y + 100 * c) as f32);
        for q in 0..4 {
            for (fh, fv) in [(false, false), (true, false), (false, true), (true, true)] {
                let out = orient(&img, q, fh, fv);
                assert_eq!(
                    (out.width, out.height),
                    if q % 2 == 1 { (4, 6) } else { (6, 4) }
                );
                // pixel (1, 2): waar komt hij terecht?
                let p = orient_point([1.5 / 6.0, 2.5 / 4.0], q, fh, fv);
                let (ox, oy) = (
                    (p[0] * out.width as f32) as usize,
                    (p[1] * out.height as f32) as usize,
                );
                assert_eq!(out.get(ox, oy, 1), img.get(1, 2, 1), "{q} {fh} {fv}");
            }
        }
        // vier kwartslagen is niets doen; twee keer spiegelen ook
        let once = orient(&img, 1, false, false);
        assert_eq!(once.get(3, 0, 0), img.get(0, 0, 0));
        let back = orient(&orient(&img, 1, false, false), 3, false, false);
        assert_eq!(back, img);
        assert_eq!(orient(&orient(&img, 0, true, true), 2, false, false), img);
    }

    fn sky(w: usize, h: usize) -> Image {
        Image::from_fn(w, h, 3, |x, y, c| {
            0.1 + 0.0004 * x as f32 + 0.0002 * y as f32 + 0.003 * noise(x, y, c + 7)
        })
    }

    #[test]
    fn healing_removes_a_blob_and_keeps_the_noise() {
        let (w, h) = (120, 80);
        let clean = sky(w, h);
        let mut dirty = clean.clone();
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 60.0).powi(2) + (y as f32 - 40.0).powi(2)).sqrt();
                if d < 5.0 {
                    for c in 0..3 {
                        dirty.plane_mut(c)[y * w + x] += 0.5;
                    }
                }
            }
        }
        let spot = Spot {
            x: 60.5 / w as f32,
            y: 40.5 / h as f32,
            straal: 8.0 / w as f32,
            bron: None,
        };
        let out = retouch(&dirty, &[spot], 0.3);
        let mut inside = vec![];
        for y in 34..47 {
            for x in 54..67 {
                inside.push(out.get(x, y, 1) - clean.get(x, y, 1));
            }
        }
        let worst = inside.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(worst < 0.03, "rest {worst}");
        // niet glad: de opvulling heeft ruis van dezelfde orde als de hemel
        let s = stats::sigma_mad(&inside);
        assert!(s > 0.001 && s < 0.01, "ruis {s}");
        // buiten de straal verandert niets
        assert_eq!(out.get(10, 10, 0), dirty.get(10, 10, 0));
        assert_eq!(out.get(60, 52, 2), dirty.get(60, 52, 2));
    }

    #[test]
    fn cloning_copies_from_the_source() {
        let (w, h) = (100, 60);
        let mut img = sky(w, h);
        img.plane_mut(0)[30 * w + 70] = 0.9;
        let spot = Spot {
            x: 20.5 / w as f32,
            y: 30.5 / h as f32,
            straal: 6.0 / w as f32,
            bron: Some([70.5 / w as f32, 30.5 / h as f32]),
        };
        let out = retouch(&img, &[spot], 0.5);
        assert!((out.get(20, 30, 0) - 0.9).abs() < 1e-6);
        assert!((out.get(22, 30, 1) - img.get(72, 30, 1)).abs() < 1e-6);
        // op de rand loopt het over: daar is het nog bijna het origineel
        assert!((out.get(26, 30, 1) - img.get(26, 30, 1)).abs() < 0.002);
        // een bron buiten het beeld doet niets en geeft geen paniek
        let off = Spot {
            bron: Some([1.5, 0.5]),
            ..spot
        };
        assert_eq!(retouch(&img, &[off], 0.5), img);
    }
}
