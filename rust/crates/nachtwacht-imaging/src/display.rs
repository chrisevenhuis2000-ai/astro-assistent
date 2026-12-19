//! Van een f32-beeld naar 8-bit pixels voor het scherm (schermstretch / STF).
//!
//! De uitkomst is bit voor bit gelijk aan de rechttoe-rechtaan berekening
//! ([`render_rgba_reference`]): per pixel `mtf(m, clamp((v − s) / (1 − s)))`, dan
//! `(x · 255 + 0,5) as u8`. Sneller door:
//!
//! * parallel per band van rijen ([`crate::par`]);
//! * een opzoektabel van 4096 vakken over de genormaliseerde waarde: een vak waarin de
//!   8-bit uitkomst overal gelijk is (beide randen geven dezelfde byte en liggen ver genoeg
//!   van een afrondgrens), geeft die byte meteen; in de overige vakken (minder dan 1 op 10,
//!   rond de 255 overgangen) wordt de waarde exact uitgerekend.

use crate::image::Image;
use crate::par;
use crate::stretch::{auto_stf, linked, mtf, StfParams};

/// Schermstretch-parameters per kanaal uit `like` (automatisch: zwartpunt −2,8 MAD,
/// achtergrond op 0,2). `linked`: voor alle kanalen het gemiddelde.
pub fn screen_params(like: &Image, linked_channels: bool) -> Vec<StfParams> {
    screen_params_for(like.channels, like, linked_channels)
}

/// Schermstretch voor een beeld met `channels` kanalen, gemeten op `like`: kanaal `c` neemt
/// kanaal `min(c, laatste)` van `like` (zo toont de app een model of sterrenlaag even
/// helder als het beeld zelf).
pub fn screen_params_for(channels: usize, like: &Image, linked_channels: bool) -> Vec<StfParams> {
    let last = like.channels.max(1) - 1;
    let mut params: Vec<StfParams> = par::map(channels, like.data.len(), |c| {
        auto_stf(like.plane(c.min(last)), -2.8, 0.2)
    });
    if linked_channels {
        let l = linked(&params);
        params = vec![l; params.len()];
    }
    params
}

#[inline]
fn norm(p: StfParams, v: f32) -> f32 {
    ((v - p.shadows) / (1.0 - p.shadows).max(1e-6)).clamp(0.0, 1.0)
}

#[inline]
fn to8(x: f32) -> u8 {
    (x * 255.0 + 0.5) as u8
}

/// Exacte gestretchte waarde (0..1).
#[inline]
fn show(p: Option<StfParams>, v: f32) -> f32 {
    match p {
        Some(p) => mtf(p.midtones, norm(p, v)),
        None => v.clamp(0.0, 1.0),
    }
}

/// Opzoektabel voor de 8-bit uitkomst van één kanaal.
struct ByteLut {
    p: Option<StfParams>,
    /// byte per vak, of `AMBIGUOUS` (exact uitrekenen).
    table: Vec<u16>,
}

const BINS: usize = 4096;
const AMBIGUOUS: u16 = 256;

impl ByteLut {
    fn new(p: Option<StfParams>) -> Self {
        let f = |u: f32| match p {
            Some(p) => mtf(p.midtones, u),
            None => u,
        };
        // veilig: ver genoeg van een afrondgrens (k + 0,5) / 255
        let safe = |x: f32| {
            let t = x * 255.0 + 0.5;
            (t - t.round()).abs() > 1e-3
        };
        let table = (0..BINS)
            .map(|i| {
                let lo = i as f32 / BINS as f32;
                let hi = (i + 1) as f32 / BINS as f32;
                let (a, b) = (f(lo), f(hi));
                if to8(a) == to8(b) && safe(a) && safe(b) && a <= b {
                    to8(a) as u16
                } else {
                    AMBIGUOUS
                }
            })
            .collect();
        Self { p, table }
    }

    #[inline]
    fn get(&self, v: f32) -> u8 {
        let u = match self.p {
            Some(p) => norm(p, v),
            None => v.clamp(0.0, 1.0),
        };
        // NaN valt hier op vak 0 en daarna door de exacte weg
        let i = ((u * BINS as f32) as usize).min(BINS - 1);
        match self.table[i] {
            AMBIGUOUS => to8(show(self.p, v)),
            b => b as u8,
        }
    }
}

/// Parameters per uitgangskanaal (R, G, B) of `None` (geen stretch).
fn per_rgb(img: &Image, params: Option<&[StfParams]>) -> [Option<StfParams>; 3] {
    [0, 1, 2].map(|c| {
        let ch = c.min(img.channels - 1);
        params.map(|p| p[ch.min(p.len() - 1)])
    })
}

/// Naar RGBA (8 bit). `params`: schermstretch per kanaal, of `None` voor de waarden zoals ze
/// zijn (0..1). `red`: rode modus (helderheid in het rode kanaal).
pub fn render_rgba(img: &Image, params: Option<&[StfParams]>, red: bool) -> Vec<u8> {
    let n = img.plane_len();
    let ps = per_rgb(img, params);
    let chans = [0, 1, 2].map(|c| c.min(img.channels - 1));
    let mut out = vec![0u8; n * 4];
    if red {
        // het gemiddelde van drie gestretchte waarden: exact uitrekenen
        par::chunks_mut(&mut out, par::CHUNK * 4, |i0, part| {
            for (k, px) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let i = i0 / 4 + k;
                let v = [0, 1, 2].map(|c| show(ps[c], img.plane(chans[c])[i]));
                px.copy_from_slice(&[to8((v[0] + v[1] + v[2]) / 3.0), 0, 0, 255]);
            }
        });
        return out;
    }
    let luts: Vec<ByteLut> = par::map(3, 3 * BINS * 8, |c| ByteLut::new(ps[c]));
    par::chunks_mut(&mut out, par::CHUNK * 4, |i0, part| {
        let i0 = i0 / 4;
        let len = part.len() / 4;
        let src = chans.map(|c| &img.plane(c)[i0..i0 + len]);
        for (k, px) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px[0] = luts[0].get(src[0][k]);
            px[1] = luts[1].get(src[1][k]);
            px[2] = luts[2].get(src[2][k]);
            px[3] = 255;
        }
    });
    out
}

/// De rechttoe-rechtaan versie van [`render_rgba`] (voor tests en vergelijking).
pub fn render_rgba_reference(img: &Image, params: Option<&[StfParams]>, red: bool) -> Vec<u8> {
    let n = img.plane_len();
    let ps = per_rgb(img, params);
    let mut rgba = Vec::with_capacity(n * 4);
    for i in 0..n {
        let v: [f32; 3] = [0, 1, 2].map(|c| {
            let ch = c.min(img.channels - 1);
            show(ps[c], img.plane(ch)[i])
        });
        if red {
            rgba.extend([to8((v[0] + v[1] + v[2]) / 3.0), 0, 0, 255]);
        } else {
            rgba.extend([to8(v[0]), to8(v[1]), to8(v[2]), 255]);
        }
    }
    rgba
}

/// Masker als doorzichtige rode laag (rood = waar de stap werkt).
pub fn render_mask_rgba(mask: &[f32]) -> Vec<u8> {
    let mut out = vec![0u8; mask.len() * 4];
    par::chunks_mut(&mut out, par::CHUNK * 4, |i0, part| {
        for (px, v) in part.as_chunks_mut::<4>().0.iter_mut().zip(&mask[i0 / 4..]) {
            let a = ((1.0 - v.clamp(0.0, 1.0)) * 95.0) as u8;
            px.copy_from_slice(&[200, 30, 30, a]);
        }
    });
    out
}

/// 8-bit RGB, parallel; gelijk aan [`Image::to_rgb8`].
pub fn to_rgb8(img: &Image) -> Vec<u8> {
    let n = img.plane_len();
    let chans = [0, 1, 2].map(|c| if img.channels >= 3 { c } else { 0 });
    let mut out = vec![0u8; n * 3];
    par::chunks_mut(&mut out, par::CHUNK * 3, |i0, part| {
        let i0 = i0 / 3;
        for (k, px) in part.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            for c in 0..3 {
                px[c] = (img.plane(chans[c])[i0 + k].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_image(w: usize, h: usize, c: usize) -> Image {
        Image::from_fn(w, h, c, |px, py, pc| {
            let mut x = 0x2545F4914F6CDD1Du64 ^ ((px * 7919 + py * 104729 + pc * 1299709) as u64);
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x = x.wrapping_mul(0x2545F4914F6CDD1D);
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let u = (x >> 40) as f32 / (1u64 << 24) as f32;
            // vooral donkere lineaire waarden, wat negatief en wat boven 1
            u * u * u * 1.2 - 0.05
        })
    }

    #[test]
    fn lut_render_equals_reference() {
        let img = test_image(397, 211, 3);
        for linked_ch in [false, true] {
            let params = screen_params(&img, linked_ch);
            for red in [false, true] {
                let a = par::with_threads(1, || render_rgba(&img, Some(&params), red));
                let b = par::with_threads(4, || render_rgba(&img, Some(&params), red));
                let r = render_rgba_reference(&img, Some(&params), red);
                assert!(a == r, "1 thread wijkt af (red {red})");
                assert!(b == r, "4 threads wijkt af (red {red})");
            }
        }
        let none = render_rgba(&img, None, false);
        assert!(none == render_rgba_reference(&img, None, false));
    }

    #[test]
    fn lut_exact_on_every_float_near_boundaries() {
        // alle f32 rond elke afrondgrens voor een paar sterke stretches
        for m in [0.002f32, 0.03, 0.25, 0.5, 0.9] {
            let p = StfParams {
                shadows: 0.01,
                midtones: m,
                highlights: 1.0,
            };
            let lut = ByteLut::new(Some(p));
            let mut v = -0.01f32;
            while v < 1.02 {
                assert_eq!(lut.get(v), to8(show(Some(p), v)), "m {m}, v {v}");
                v += 1.0 / 65536.0 / 3.0;
            }
        }
    }

    #[test]
    fn mono_and_nan() {
        let mut img = test_image(64, 33, 1);
        img.data[5] = f32::NAN;
        let params = screen_params(&img, false);
        assert!(
            render_rgba(&img, Some(&params), false)
                == render_rgba_reference(&img, Some(&params), false)
        );
        assert_eq!(to_rgb8(&img), img.to_rgb8());
        let c = test_image(300, 300, 3);
        assert_eq!(par::with_threads(3, || to_rgb8(&c)), c.to_rgb8());
    }
}
