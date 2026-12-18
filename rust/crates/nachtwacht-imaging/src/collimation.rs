//! Collimatie meten met een onscherpe ster ("donut"), zoals `astroassist/collimation.py`.
//!
//! Bij een goed gecollimeerde telescoop zit de schaduw van de vangspiegel precies in het
//! midden van de lichte schijf. We meten het midden van de buitenrand en van het gat en geven
//! de verschuiving terug, als fractie van de straal en als richting in het beeld.

use crate::image::Image;
use std::collections::VecDeque;

/// Grijswaardenbeeld, rij voor rij.
#[derive(Debug, Clone, PartialEq)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
}

impl Gray {
    pub fn new(width: usize, height: usize, data: Vec<f32>) -> Self {
        assert_eq!(data.len(), width * height);
        Self {
            width,
            height,
            data,
        }
    }

    /// Kanalen optellen (zoals de Python-versie bij FITS-kleurbeelden).
    pub fn from_image_sum(img: &Image) -> Self {
        let n = img.plane_len();
        let mut d = vec![0.0f32; n];
        for c in 0..img.channels {
            for (o, v) in d.iter_mut().zip(img.plane(c)) {
                *o += *v;
            }
        }
        Self::new(img.width, img.height, d)
    }

    /// Gemiddelde van R, G en B uit 8-bit RGB(A)-pixels.
    pub fn from_rgb8(width: usize, height: usize, px: &[u8], stride: usize) -> Self {
        let d = px
            .chunks_exact(stride)
            .take(width * height)
            .map(|p| (p[0] as f32 + p[1] as f32 + p[2] as f32) / 3.0)
            .collect();
        Self::new(width, height, d)
    }

    /// Uit een FITS-bestand: kleurkanalen opgeteld, Bayer-mozaïek (BAYERPAT) 2×2 weggemiddeld.
    pub fn from_fits_bytes(bytes: &[u8]) -> Result<Self, crate::fits::FitsError> {
        let (img, hdr) = crate::fits::parse(bytes)?;
        let g = Self::from_image_sum(&img);
        let bayer = hdr.get("BAYERPAT").is_some_and(|b| !b.trim().is_empty());
        Ok(if bayer && img.channels == 1 {
            g.bin2()
        } else {
            g
        })
    }

    #[inline]
    fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x]
    }

    /// 2×2 optellen (Bayer-mozaïek wegmiddelen, of verkleinen).
    pub fn bin2(&self) -> Self {
        let (w, h) = (self.width / 2, self.height / 2);
        let mut d = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                d.push(
                    self.at(2 * x, 2 * y)
                        + self.at(2 * x + 1, 2 * y)
                        + self.at(2 * x, 2 * y + 1)
                        + self.at(2 * x + 1, 2 * y + 1),
                );
            }
        }
        Self::new(w, h, d)
    }

    /// Kastgemiddelde met straal `r`, randen herhaald (zoals numpy `pad(mode="edge")`).
    pub fn box_blur(&self, r: usize) -> Self {
        if r < 1 {
            return self.clone();
        }
        let (w, h) = (self.width, self.height);
        let k = (2 * r + 1) as f64;
        let mut tmp = vec![0.0f32; w * h];
        for x in 0..w {
            let mut s: f64 = 0.0;
            let get = |yy: isize| self.at(x, yy.clamp(0, h as isize - 1) as usize) as f64;
            for i in -(r as isize)..=(r as isize) {
                s += get(i);
            }
            for y in 0..h {
                tmp[y * w + x] = (s / k) as f32;
                s += get(y as isize + r as isize + 1) - get(y as isize - r as isize);
            }
        }
        let mut out = vec![0.0f32; w * h];
        for y in 0..h {
            let row = &tmp[y * w..(y + 1) * w];
            let get = |xx: isize| row[xx.clamp(0, w as isize - 1) as usize] as f64;
            let mut s: f64 = 0.0;
            for i in -(r as isize)..=(r as isize) {
                s += get(i);
            }
            for x in 0..w {
                out[y * w + x] = (s / k) as f32;
                s += get(x as isize + r as isize + 1) - get(x as isize - r as isize);
            }
        }
        Self::new(w, h, out)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DonutResult {
    pub ok: bool,
    pub message: String,
    pub outer_xy: (f64, f64),
    pub outer_r: f64,
    pub inner_xy: (f64, f64),
    pub inner_r: f64,
    pub offset_px: f64,
    /// verschuiving gedeeld door de buitenstraal
    pub offset_frac: f64,
    /// richting van de schaduw in het beeld, 0 = rechts, 90 = omhoog
    pub angle_deg: f64,
    /// factor van het analysebeeld terug naar het origineel
    pub scale: f64,
}

impl DonutResult {
    fn fail(msg: &str) -> Self {
        Self {
            ok: false,
            message: msg.into(),
            outer_xy: (0.0, 0.0),
            outer_r: 0.0,
            inner_xy: (0.0, 0.0),
            inner_r: 0.0,
            offset_px: 0.0,
            offset_frac: 0.0,
            angle_deg: 0.0,
            scale: 1.0,
        }
    }

    pub fn clock(&self) -> f64 {
        ((90.0 - self.angle_deg) / 30.0).rem_euclid(12.0)
    }

    /// Klokstand als heel uur (12 in plaats van 0).
    pub fn clock_hour(&self) -> i64 {
        match self.clock().round() as i64 % 12 {
            0 => 12,
            h => h,
        }
    }

    pub fn quality(&self) -> &'static str {
        if self.offset_frac < 0.02 {
            nachtwacht_i18n::n_("Uitstekend")
        } else if self.offset_frac < 0.05 {
            nachtwacht_i18n::n_("Goed")
        } else if self.offset_frac < 0.10 {
            nachtwacht_i18n::n_("Matig")
        } else {
            nachtwacht_i18n::n_("Slecht")
        }
    }
}

pub fn direction_word(angle_deg: f64) -> &'static str {
    const NAMES: [&str; 8] = [
        "rechts",
        "rechtsboven",
        "boven",
        "linksboven",
        "links",
        "linksonder",
        "onder",
        "rechtsonder",
    ];
    NAMES[(((angle_deg.rem_euclid(360.0)) + 22.5) / 45.0).floor() as usize % 8]
}

pub fn advice(r: &DonutResult) -> String {
    if r.offset_frac < 0.02 {
        return "De schaduw zit in het midden. Niets aan doen.".into();
    }
    format!(
        "De schaduw zit {:.1}% van de straal naar {} verschoven (klokstand {} uur in het beeld). \
         Draai een kwartslag aan één collimatieschroef van de hoofdspiegel, centreer de ster en meet \
         opnieuw. De app onthoudt welke schroef het beter maakte.",
        r.offset_frac * 100.0,
        direction_word(r.angle_deg),
        r.clock_hour()
    )
}

/// Effect van de laatste draai vergeleken met de vorige meting.
pub fn effect(prev_frac: f64, now_frac: f64) -> &'static str {
    if now_frac < prev_frac * 0.85 {
        nachtwacht_i18n::n_("beter")
    } else if now_frac > prev_frac * 1.15 {
        nachtwacht_i18n::n_("slechter")
    } else {
        nachtwacht_i18n::n_("gelijk")
    }
}

const N4: [(isize, isize); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Aaneengesloten (4-buren) deel van `mask` vanaf de startpunten.
fn flood(mask: &[bool], w: usize, h: usize, seeds: impl IntoIterator<Item = usize>) -> Vec<bool> {
    let mut out = vec![false; w * h];
    let mut q = VecDeque::new();
    for s in seeds {
        if mask[s] && !out[s] {
            out[s] = true;
            q.push_back(s);
        }
    }
    while let Some(i) = q.pop_front() {
        let (x, y) = ((i % w) as isize, (i / w) as isize);
        for (dx, dy) in N4 {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w as isize || ny >= h as isize {
                continue;
            }
            let j = ny as usize * w + nx as usize;
            if mask[j] && !out[j] {
                out[j] = true;
                q.push_back(j);
            }
        }
    }
    out
}

fn median(v: &[f32]) -> f64 {
    let mut s: Vec<f32> = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2] as f64
    } else {
        (s[n / 2 - 1] as f64 + s[n / 2] as f64) / 2.0
    }
}

pub fn analyse(img: &Gray, max_size: usize) -> DonutResult {
    let mut a = img.clone();
    let mut scale = 1.0;
    while a.width.max(a.height) > max_size {
        a = a.bin2();
        scale *= 2.0;
    }
    if a.data.is_empty() {
        return DonutResult::fail("Leeg beeld");
    }
    let (w, h) = (a.width, a.height);
    let bg = median(&a.data);
    let dev: Vec<f32> = a
        .data
        .iter()
        .map(|v| (*v as f64 - bg).abs() as f32)
        .collect();
    let noise = median(&dev) * 1.4826 + 1e-6;
    let sm = a.box_blur(2);
    let peak = sm.data.iter().cloned().fold(f32::MIN, f32::max) as f64;
    if peak - bg < 8.0 * noise {
        return DonutResult::fail(
            "Geen duidelijke ster gevonden. Kies een heldere ster en belicht langer.",
        );
    }

    // Ruwe positie: helderste gebied na stevig vervagen (vult het gat in de donut op).
    let big = a.box_blur((w.min(h) / 40).max(4));
    let mut best = 0;
    for (i, v) in big.data.iter().enumerate() {
        if *v > big.data[best] {
            best = i;
        }
    }

    let thr = (bg + 0.25 * (peak - bg)) as f32;
    let mask: Vec<bool> = sm.data.iter().map(|v| *v > thr).collect();
    let seed = if mask[best] {
        best
    } else {
        let (cx, cy) = ((best % w) as i64, (best / w) as i64);
        match mask
            .iter()
            .enumerate()
            .filter(|(_, m)| **m)
            .min_by_key(|(i, _)| {
                let (x, y) = ((*i % w) as i64, (*i / w) as i64);
                (x - cx).pow(2) + (y - cy).pow(2)
            }) {
            Some((i, _)) => i,
            None => best,
        }
    };
    let ring = flood(&mask, w, h, [seed]);
    let mut n = 0usize;
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for (i, r) in ring.iter().enumerate() {
        if *r {
            n += 1;
            let (x, y) = (i % w, i / w);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
    }
    if n < 50 {
        return DonutResult::fail(
            "Ster te klein. Draai de focus verder uit tot je een duidelijke ring ziet.",
        );
    }
    let pad = 3;
    let (x0, y0) = (x0.saturating_sub(pad), y0.saturating_sub(pad));
    let (x1, y1) = ((x1 + pad).min(w - 1), (y1 + pad).min(h - 1));
    if x0 == 0 || y0 == 0 || x1 == w - 1 || y1 == h - 1 {
        return DonutResult::fail("De ster raakt de rand van het beeld. Zet hem in het midden.");
    }

    // Binnen het kader: wat niet bij de ring hoort en de rand niet raakt, is het gat.
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut free = vec![false; bw * bh];
    for y in 0..bh {
        for x in 0..bw {
            free[y * bw + x] = !ring[(y + y0) * w + x + x0];
        }
    }
    let border = (0..bw)
        .flat_map(|x| [x, (bh - 1) * bw + x])
        .chain((0..bh).flat_map(|y| [y * bw, y * bw + bw - 1]));
    let outside = flood(&free, bw, bh, border);
    let (mut fs, mut fx, mut fy) = (0usize, 0.0f64, 0.0f64);
    let (mut hs, mut hx, mut hy) = (0usize, 0.0f64, 0.0f64);
    for y in 0..bh {
        for x in 0..bw {
            let i = y * bw + x;
            let hole = free[i] && !outside[i];
            if !free[i] || hole {
                fs += 1;
                fx += x as f64;
                fy += y as f64;
            }
            if hole {
                hs += 1;
                hx += x as f64;
                hy += y as f64;
            }
        }
    }
    let ox = fx / fs as f64 + x0 as f64;
    let oy = fy / fs as f64 + y0 as f64;
    let outer_r = (fs as f64 / std::f64::consts::PI).sqrt();
    if hs < 10 {
        let mut r = DonutResult::fail(
            "Geen schaduw van de vangspiegel te zien. Draai de focus verder uit.",
        );
        r.outer_xy = (ox * scale, oy * scale);
        r.outer_r = outer_r * scale;
        r.scale = scale;
        return r;
    }
    let ix = hx / hs as f64 + x0 as f64;
    let iy = hy / hs as f64 + y0 as f64;
    let inner_r = (hs as f64 / std::f64::consts::PI).sqrt();
    let (dx, dy) = (ix - ox, iy - oy);
    let off = dx.hypot(dy);
    let angle = (-dy).atan2(dx).to_degrees(); // y-as omlaag in beelden
    let mut res = DonutResult {
        ok: true,
        message: String::new(),
        outer_xy: (ox * scale, oy * scale),
        outer_r: outer_r * scale,
        inner_xy: (ix * scale, iy * scale),
        inner_r: inner_r * scale,
        offset_px: off * scale,
        offset_frac: off / outer_r,
        angle_deg: angle,
        scale,
    };
    res.message = advice(&res);
    res
}

/// Synthetische onscherpe ster om de analyse te testen (ruis uit een vaste reeks).
#[allow(clippy::too_many_arguments)]
pub fn make_test_donut(
    w: usize,
    h: usize,
    cx: f64,
    cy: f64,
    r_out: f64,
    r_in: f64,
    dx: f64,
    dy: f64,
    noise: f32,
) -> Gray {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut rnd = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    let mut d = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f64, y as f64);
            let outer = (fx - cx).powi(2) + (fy - cy).powi(2) <= r_out * r_out;
            let inner = (fx - cx - dx).powi(2) + (fy - cy - dy).powi(2) <= r_in * r_in;
            // som van 3 uniforme getallen ~ normaal genoeg voor ruis
            let n = (rnd() + rnd() + rnd() - 1.5) * 2.0;
            let v = 100.0 + if outer && !inner { 800.0 } else { 0.0 } + n * noise as f64;
            d.push(v as f32);
        }
    }
    Gray::new(w, h, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_offset_of_synthetic_donut() {
        let img = make_test_donut(600, 400, 300.0, 200.0, 60.0, 22.0, 6.0, -3.0, 3.0);
        let r = analyse(&img, 900);
        assert!(r.ok, "{}", r.message);
        assert!((r.outer_r - 60.0).abs() < 1.5, "{}", r.outer_r);
        assert!((r.inner_r - 22.0).abs() < 1.5, "{}", r.inner_r);
        // het gat zit 6 rechts en 3 omhoog (y omlaag in het beeld)
        assert!((r.inner_xy.0 - 306.0).abs() < 0.5 && (r.inner_xy.1 - 197.0).abs() < 0.5);
        assert!((r.angle_deg - 26.57).abs() < 3.0, "{}", r.angle_deg);
        assert_eq!(direction_word(r.angle_deg), "rechtsboven");
        assert_eq!(r.clock_hour(), 2);
        assert!(
            r.offset_frac > 0.08 && r.offset_frac < 0.14,
            "{}",
            r.offset_frac
        );
        assert_eq!(r.quality(), "Slecht");
    }

    #[test]
    fn centred_donut_is_excellent_and_bins_large_images() {
        let img = make_test_donut(2000, 1400, 1000.0, 700.0, 150.0, 55.0, 0.0, 0.0, 3.0);
        let r = analyse(&img, 900);
        assert!(r.ok);
        assert_eq!(r.scale, 4.0);
        assert!(r.offset_frac < 0.02, "{}", r.offset_frac);
        assert!((r.outer_r - 150.0).abs() < 6.0, "{}", r.outer_r);
        assert!(r.message.contains("Niets aan doen"));
    }

    #[test]
    fn rejects_bad_images() {
        let flat = make_test_donut(300, 200, 150.0, 100.0, 0.0, 0.0, 0.0, 0.0, 3.0);
        assert!(analyse(&flat, 900).message.contains("Geen duidelijke ster"));
        let edge = make_test_donut(300, 200, 20.0, 100.0, 40.0, 15.0, 0.0, 0.0, 3.0);
        assert!(analyse(&edge, 900).message.contains("rand"));
        let solid = make_test_donut(300, 200, 150.0, 100.0, 40.0, 0.0, 0.0, 0.0, 3.0);
        assert!(analyse(&solid, 900).message.contains("Geen schaduw"));
    }

    #[test]
    fn words_and_effect() {
        assert_eq!(direction_word(0.0), "rechts");
        assert_eq!(direction_word(100.0), "boven");
        assert_eq!(direction_word(-90.0), "onder");
        assert_eq!(effect(0.10, 0.05), "beter");
        assert_eq!(effect(0.05, 0.10), "slechter");
        assert_eq!(effect(0.05, 0.051), "gelijk");
    }

    #[test]
    fn box_blur_keeps_constant_and_mean() {
        let g = Gray::new(5, 4, (0..20).map(|i| i as f32).collect());
        let b = g.box_blur(1);
        assert_eq!(b.data.len(), 20);
        // middenpixel (2,1): gemiddelde van 3x3 rond 7
        assert!((b.at(2, 1) - 7.0).abs() < 1e-5);
        let c = Gray::new(4, 4, vec![3.0; 16]).box_blur(2);
        assert!(c.data.iter().all(|v| (v - 3.0).abs() < 1e-5));
    }
}
