//! Maskers: bepalen waar een bewerkingsstap werkt. Een masker is een grijswaardenvlak 0..1,
//! even groot als het beeld: 1 = de stap werkt volledig, 0 = het pixel blijft zoals het was,
//! daartussen wordt gemengd (`uit = voor·(1−m) + na·m`).
//!
//! Het masker wordt telkens afgeleid uit het beeld vóór de stap, zodat dezelfde werkstroom op
//! het volle beeld precies hetzelfde masker maakt als op het verkleinde voorbeeld. Soorten:
//!
//! * **Helderheid**: de helderheid (Rec. 709-gewichten), bij lineaire data eerst met een
//!   automatische schermstretch zichtbaar gemaakt, dan zwart-, wit- en middentonenpunt
//!   (dezelfde MTF als de stretch) en een Gaussische vervaging.
//! * **Sterren**: de fijne lagen van een à-trous-ontleding boven een drempel in σ van de ruis
//!   (zoals in `finish::star_mask`), met instelbare groei (dilatie) en vervaging.
//! * **Bereik**: helderheid binnen [laag, hoog] met zachte randen.
//! * **Kleur**: tint (HSV) rond een gekozen hoek met een breedte, alleen bij voldoende
//!   verzadiging.
//!
//! Eigen implementatie op basis van algemeen bekende beeldbewerking (luminantie, MTF,
//! morfologische dilatie, Gauss-vervaging, HSV); geen code van andere programma's.

use crate::image::Image;
use crate::par;
use crate::{mmt, stars, stretch};
use serde::{Deserialize, Serialize};

fn one() -> f32 {
    1.0
}

/// Soort masker met zijn instellingen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "soort", rename_all = "kebab-case")]
pub enum MaskKind {
    Helderheid {
        zwart: f32,
        wit: f32,
        middentonen: f32,
        vervagen: f32,
    },
    Sterren {
        lagen: usize,
        drempel: f32,
        groei: usize,
        vervagen: f32,
    },
    Bereik {
        laag: f32,
        hoog: f32,
        zachtheid: f32,
        vervagen: f32,
    },
    Kleur {
        /// Tint in graden (0 = rood, 120 = groen, 240 = blauw).
        tint: f32,
        /// Halve breedte in graden.
        breedte: f32,
        zachtheid: f32,
        min_verzadiging: f32,
    },
    /// Met de hand getekend: penseelstreken op het beeld.
    Getekend {
        #[serde(default)]
        streken: Vec<Stroke>,
        vervagen: f32,
    },
}

/// Eén tik van het penseel. Plaats als deel van breedte en hoogte van het hele beeld, de
/// straal als deel van de breedte.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub x: f32,
    pub y: f32,
    pub straal: f32,
    /// Wissen in plaats van tekenen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wissen: bool,
}

/// Teken de streken in een vlak van `w`×`h` dat het deel `region` van het hele beeld
/// toont. Elke tik is een schijf met een zachte rand (de buitenste 30% loopt af).
pub fn paint(strokes: &[Stroke], w: usize, h: usize, region: [f32; 4]) -> Vec<f32> {
    let mut m = vec![0f32; w * h];
    let (rw, rh) = (
        (region[2] - region[0]).max(1e-6),
        (region[3] - region[1]).max(1e-6),
    );
    // pixels van dit vlak per hele beeldbreedte
    let full_w = w as f32 / rw;
    for s in strokes {
        let r = (s.straal * full_w).max(0.5);
        let cx = (s.x - region[0]) / rw * w as f32 - 0.5;
        let cy = (s.y - region[1]) / rh * h as f32 - 0.5;
        let x0 = (cx - r).floor().max(0.0) as usize;
        let y0 = (cy - r).floor().max(0.0) as usize;
        let x1 = ((cx + r).ceil() as isize).min(w as isize - 1);
        let y1 = ((cy + r).ceil() as isize).min(h as isize - 1);
        if x1 < 0 || y1 < 0 {
            continue;
        }
        for y in y0..=y1 as usize {
            for x in x0..=x1 as usize {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                let v = 1.0 - smoothstep(r * 0.7, r, d);
                let p = &mut m[y * w + x];
                *p = if s.wissen { p.min(1.0 - v) } else { p.max(v) };
            }
        }
    }
    m
}

/// Masker zoals het bij een stap hoort.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mask {
    #[serde(flatten)]
    pub soort: MaskKind,
    /// Omgekeerd toepassen (1 − m): de stap werkt juist waar het masker zwart is.
    #[serde(default)]
    pub omkeren: bool,
    /// Hoe sterk het masker werkt (0 = stap overal vol, 1 = masker volledig).
    #[serde(default = "one")]
    pub sterkte: f32,
}

/// Soorten voor menu's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskType {
    Helderheid,
    Sterren,
    Bereik,
    Kleur,
    Getekend,
}

impl MaskType {
    pub const ALL: [MaskType; 5] = [
        MaskType::Helderheid,
        MaskType::Sterren,
        MaskType::Bereik,
        MaskType::Kleur,
        MaskType::Getekend,
    ];

    pub fn label(self) -> &'static str {
        use nachtwacht_i18n::tr;
        match self {
            MaskType::Helderheid => tr!("Helderheid"),
            MaskType::Sterren => tr!("Sterren"),
            MaskType::Bereik => tr!("Bereik"),
            MaskType::Kleur => tr!("Kleur"),
            MaskType::Getekend => tr!("Getekend"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            MaskType::Helderheid => "helderheid",
            MaskType::Sterren => "sterren",
            MaskType::Bereik => "bereik",
            MaskType::Kleur => "kleur",
            MaskType::Getekend => "getekend",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.key() == k)
    }

    /// Standaardinstellingen van deze soort.
    pub fn default_mask(self) -> Mask {
        let soort = match self {
            MaskType::Helderheid => MaskKind::Helderheid {
                zwart: 0.0,
                wit: 1.0,
                middentonen: 0.5,
                vervagen: 2.0,
            },
            MaskType::Sterren => MaskKind::Sterren {
                lagen: 3,
                drempel: 3.0,
                groei: 2,
                vervagen: 1.0,
            },
            MaskType::Bereik => MaskKind::Bereik {
                laag: 0.3,
                hoog: 1.0,
                zachtheid: 0.1,
                vervagen: 2.0,
            },
            MaskType::Kleur => MaskKind::Kleur {
                tint: 0.0,
                breedte: 30.0,
                zachtheid: 15.0,
                min_verzadiging: 0.1,
            },
            MaskType::Getekend => MaskKind::Getekend {
                streken: vec![],
                vervagen: 4.0,
            },
        };
        Mask {
            soort,
            omkeren: false,
            sterkte: 1.0,
        }
    }
}

impl Mask {
    pub fn kind(&self) -> MaskType {
        match self.soort {
            MaskKind::Helderheid { .. } => MaskType::Helderheid,
            MaskKind::Sterren { .. } => MaskType::Sterren,
            MaskKind::Bereik { .. } => MaskType::Bereik,
            MaskKind::Kleur { .. } => MaskType::Kleur,
            MaskKind::Getekend { .. } => MaskType::Getekend,
        }
    }

    /// Korte omschrijving, bijvoorbeeld voor de historie.
    pub fn summary(&self) -> String {
        let mut s = self.kind().label().to_lowercase();
        if self.omkeren {
            s = nachtwacht_i18n::tr!("{a}, omgekeerd", a = s);
        }
        s
    }

    /// Maak het masker voor `img`. `linear` = het beeld is nog niet gestretcht; `scale` =
    /// pixels van het volle beeld per pixel van `img` (vervaging en groei schalen mee).
    pub fn build(&self, img: &Image, linear: bool, scale: f32) -> Vec<f32> {
        self.build_with(img, linear, scale, None)
    }

    /// Als `build`, maar de schermstretch voor lineaire data komt uit `reference` (het hele
    /// beeld) in plaats van uit `img` zelf. Zo krijgt een uitsnede (preview) hetzelfde masker
    /// als dat stuk van het hele beeld.
    pub fn build_with(
        &self,
        img: &Image,
        linear: bool,
        scale: f32,
        reference: Option<&Image>,
    ) -> Vec<f32> {
        self.build_in(img, linear, scale, reference, [0.0, 0.0, 1.0, 1.0])
    }

    /// Als `build_with`, voor een uitsnede: `region` is het deel van het hele beeld dat
    /// `img` toont (een getekend masker ligt vast op het hele beeld).
    pub fn build_in(
        &self,
        img: &Image,
        linear: bool,
        scale: f32,
        reference: Option<&Image>,
        region: [f32; 4],
    ) -> Vec<f32> {
        let (w, h) = (img.width, img.height);
        let s = scale.max(1.0);
        let reference = reference.unwrap_or(img);
        let lum = || {
            let mut l = stars::luminance(img);
            if linear {
                // lineaire data is bijna zwart: eerst zichtbaar maken zoals op het scherm
                let p = stretch::auto_stf(&stars::luminance(reference), -2.8, 0.25);
                stretch::apply_stf(&mut l, p);
            }
            l
        };
        let mut m: Vec<f32> = match &self.soort {
            MaskKind::Helderheid {
                zwart,
                wit,
                middentonen,
                vervagen,
            } => {
                let range = (wit - zwart).max(1e-4);
                let l: Vec<f32> = par::map_slice(&lum(), |v| {
                    stretch::mtf(*middentonen, ((v - zwart) / range).clamp(0.0, 1.0))
                });
                gaussian_blur(&l, w, h, vervagen / s)
            }
            MaskKind::Sterren {
                lagen,
                drempel,
                groei,
                vervagen,
            } => {
                let l = stars::luminance(img);
                let n = (*lagen).clamp(1, 6);
                let (layers, _) = mmt::decompose(&l, w, h, n);
                let sigma = mmt::noise_sigma(&layers[0]).max(1e-5);
                let mut m: Vec<f32> = par::fill(l.len(), par::CHUNK, |i0, part: &mut [f32]| {
                    for (k, o) in part.iter_mut().enumerate() {
                        let v: f32 = layers.iter().map(|ly| ly[i0 + k]).sum();
                        *o = ((v - drempel * sigma) / (2.0 * drempel * sigma).max(1e-6))
                            .clamp(0.0, 1.0);
                    }
                });
                let grow = ((*groei as f32) / s).round() as usize;
                for _ in 0..grow {
                    m = dilate3(&m, w, h);
                }
                gaussian_blur(&m, w, h, vervagen / s)
            }
            MaskKind::Bereik {
                laag,
                hoog,
                zachtheid,
                vervagen,
            } => {
                let (lo, hi, soft) = (*laag, *hoog, zachtheid.max(1e-4));
                let l: Vec<f32> = par::map_slice(&lum(), |&v| {
                    smoothstep(lo - soft, lo, v) * (1.0 - smoothstep(hi, hi + soft, v))
                });
                gaussian_blur(&l, w, h, vervagen / s)
            }
            MaskKind::Kleur {
                tint,
                breedte,
                zachtheid,
                min_verzadiging,
            } => {
                let n = img.plane_len();
                let mut work = img.clone();
                if linear {
                    for c in 0..work.channels {
                        let p = stretch::auto_stf(
                            reference.plane(c.min(reference.channels - 1)),
                            -2.8,
                            0.25,
                        );
                        stretch::apply_stf(work.plane_mut(c), p);
                    }
                }
                par::fill(n, par::CHUNK, |i0, part: &mut [f32]| {
                    for (k, o) in part.iter_mut().enumerate() {
                        let i = i0 + k;
                        let ch = |c: usize| work.data[c.min(work.channels - 1) * n + i];
                        let (hue, sat) = hue_sat(ch(0), ch(1), ch(2));
                        let d = hue_distance(hue, *tint);
                        let soft = zachtheid.max(0.5);
                        let wh = 1.0 - smoothstep(*breedte, breedte + soft, d);
                        let ws = smoothstep(min_verzadiging * 0.5, *min_verzadiging, sat);
                        *o = wh * ws;
                    }
                })
            }
            MaskKind::Getekend { streken, vervagen } => {
                gaussian_blur(&paint(streken, w, h, region), w, h, vervagen / s)
            }
        };
        let k = self.sterkte.clamp(0.0, 1.0);
        let omkeren = self.omkeren;
        par::for_each_mut(&mut m, |v| {
            let x = if omkeren { 1.0 - *v } else { *v };
            // sterkte < 1: buiten het masker werkt de stap toch gedeeltelijk
            *v = (1.0 - k) + k * x.clamp(0.0, 1.0);
        });
        m
    }
}

/// Meng voor en na met een masker. Andere maat (bijsnijden): gewoon `after`.
pub fn blend(before: &Image, after: &Image, mask: &[f32]) -> Image {
    blend_into(before, after.clone(), mask)
}

/// Als [`blend`], maar mengt in `after` zelf (geen extra kopie van het hele beeld).
pub fn blend_into(before: &Image, mut after: Image, mask: &[f32]) -> Image {
    if before.width != after.width
        || before.height != after.height
        || before.channels != after.channels
        || mask.len() != before.plane_len()
    {
        return after;
    }
    let n = before.plane_len();
    for c in 0..before.channels {
        let b = before.plane(c);
        let o = &mut after.data[c * n..(c + 1) * n];
        par::chunks_mut(o, par::CHUNK, |i0, part| {
            for (k, a) in part.iter_mut().enumerate() {
                let i = i0 + k;
                let m = mask[i];
                *a = b[i] * (1.0 - m) + *a * m;
            }
        });
    }
    after
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    if e1 <= e0 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Tint in graden (0..360) en verzadiging (0..1) volgens HSV.
pub fn hue_sat(r: f32, g: f32, b: f32) -> (f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if max <= 1e-6 || d <= 1e-6 {
        return (0.0, 0.0);
    }
    let h = if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h.rem_euclid(360.0), d / max)
}

fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

/// 3×3-maximumfilter (dilatie).
fn dilate3(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0; p.len()];
    par::rows_mut(&mut out, w, par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            let y = y0 + r;
            let ys = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
            for (x, o) in row.iter_mut().enumerate() {
                let xs = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
                let mut m = f32::MIN;
                for yy in ys {
                    for xx in xs {
                        m = m.max(p[yy * w + xx]);
                    }
                }
                *o = m;
            }
        }
    });
    out
}

/// Scheidbare Gauss-vervaging met `sigma` in pixels (0 = niets doen).
pub fn gaussian_blur(p: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma < 0.3 || w == 0 || h == 0 {
        return p.to_vec();
    }
    let r = (sigma * 3.0).ceil() as isize;
    let k: Vec<f32> = (-r..=r)
        .map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|v| v / sum).collect();
    let clampi = |v: isize, n: usize| v.clamp(0, n as isize - 1) as usize;
    let mut tmp = vec![0.0; p.len()];
    par::rows_mut(&mut tmp, w, par::band_rows(w), |y0, band| {
        for (ry, trow) in band.chunks_mut(w).enumerate() {
            let y = y0 + ry;
            let row = &p[y * w..(y + 1) * w];
            for (x, t) in trow.iter_mut().enumerate() {
                let mut s = 0.0;
                for (j, kv) in k.iter().enumerate() {
                    s += kv * row[clampi(x as isize + j as isize - r, w)];
                }
                *t = s;
            }
        }
    });
    let mut out = vec![0.0; p.len()];
    par::rows_mut(&mut out, w, par::band_rows(w), |y0, band| {
        // optellen in een eigen rij en één keer wegschrijven: nooit lezen uit nog onaangeraakt
        // geheugen (dat kost bij meerdere threads veel paginafouten)
        let mut acc = vec![0.0f32; w];
        for (ry, orow) in band.chunks_mut(w).enumerate() {
            let y = y0 + ry;
            // rij voor rij optellen (cachevriendelijk); per pixel dezelfde volgorde van
            // optellen als voorheen (kern j = 0, 1, ..., beginnend bij 0), dus bit voor bit gelijk
            acc.fill(0.0);
            for (j, kv) in k.iter().enumerate() {
                let yy = clampi(y as isize + j as isize - r, h);
                for (o, t) in acc.iter_mut().zip(&tmp[yy * w..(yy + 1) * w]) {
                    *o += kv * t;
                }
            }
            orow.copy_from_slice(&acc);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::add_gaussian;

    fn sample() -> Image {
        let n = 96;
        let mut img = Image::new(n, n, 3);
        for c in 0..3 {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                // links donker, rechts helder
                *v = 0.1 + 0.8 * (i % n) as f32 / n as f32;
            }
            add_gaussian(p, n, n, 20.0, 48.0, 0.6, 1.5);
        }
        img
    }

    #[test]
    fn brightness_mask_follows_brightness_and_inverts() {
        let img = sample();
        let mut m = MaskType::Helderheid.default_mask();
        let a = m.build(&img, false, 1.0);
        let n = img.width;
        assert!(a[40 * n + 90] > a[40 * n + 5]);
        m.omkeren = true;
        let b = m.build(&img, false, 1.0);
        for i in 0..a.len() {
            assert!((a[i] + b[i] - 1.0).abs() < 1e-4);
        }
        assert!(a.iter().all(|v| (0.0..=1.0).contains(v)));
    }

    #[test]
    fn strength_zero_means_no_mask() {
        let img = sample();
        let mut m = MaskType::Bereik.default_mask();
        m.sterkte = 0.0;
        assert!(m
            .build(&img, false, 1.0)
            .iter()
            .all(|v| (*v - 1.0).abs() < 1e-6));
    }

    #[test]
    fn star_mask_finds_the_star() {
        let mut img = Image::new(64, 64, 1);
        for v in img.plane_mut(0).iter_mut() {
            *v = 0.1;
        }
        add_gaussian(img.plane_mut(0), 64, 64, 32.0, 32.0, 0.5, 1.5);
        // een beetje ruis, zodat σ niet nul is
        for (i, v) in img.plane_mut(0).iter_mut().enumerate() {
            *v += 0.002 * crate::stars::tests::gauss(i, 3);
        }
        let m = MaskType::Sterren.default_mask().build(&img, false, 1.0);
        assert!(m[32 * 64 + 32] > 0.8, "{}", m[32 * 64 + 32]);
        assert!(m[5 * 64 + 5] < 0.1, "{}", m[5 * 64 + 5]);
    }

    #[test]
    fn colour_mask_picks_red() {
        let mut img = Image::new(2, 1, 3);
        // pixel 0 rood, pixel 1 blauw
        img.plane_mut(0).copy_from_slice(&[0.9, 0.1]);
        img.plane_mut(1).copy_from_slice(&[0.1, 0.1]);
        img.plane_mut(2).copy_from_slice(&[0.1, 0.9]);
        let m = MaskType::Kleur.default_mask().build(&img, false, 1.0);
        assert!(m[0] > 0.9 && m[1] < 0.1, "{m:?}");
    }

    #[test]
    fn blend_mixes_by_mask() {
        let mut a = Image::new(2, 1, 1);
        a.plane_mut(0).copy_from_slice(&[0.0, 0.0]);
        let mut b = Image::new(2, 1, 1);
        b.plane_mut(0).copy_from_slice(&[1.0, 1.0]);
        let out = blend(&a, &b, &[0.25, 1.0]);
        assert_eq!(out.plane(0), &[0.25, 1.0]);
    }

    #[test]
    fn json_roundtrip() {
        for t in MaskType::ALL {
            let m = t.default_mask();
            let j = serde_json::to_string(&m).unwrap();
            assert!(j.contains(&format!("\"soort\":\"{}\"", t.key())), "{j}");
            let back: Mask = serde_json::from_str(&j).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn painted_mask_follows_the_region() {
        let strokes = [
            Stroke {
                x: 0.5,
                y: 0.5,
                straal: 0.1,
                wissen: false,
            },
            Stroke {
                x: 0.55,
                y: 0.5,
                straal: 0.03,
                wissen: true,
            },
        ];
        let full = paint(&strokes, 200, 100, [0.0, 0.0, 1.0, 1.0]);
        assert!(full[50 * 200 + 90] > 0.99, "in de schijf");
        assert!(full[50 * 200 + 110] < 0.01, "gewist");
        assert_eq!(full[10 * 200 + 10], 0.0);
        // dezelfde streken op de rechterhelft: hetzelfde stuk van het masker
        let half = paint(&strokes, 100, 100, [0.5, 0.0, 1.0, 1.0]);
        for (x, y) in [(5, 50), (15, 50), (17, 45), (40, 50)] {
            assert!(
                (half[y * 100 + x] - full[y * 200 + 100 + x]).abs() < 1e-5,
                "{x},{y}"
            );
        }
        let img = Image::new(200, 100, 1);
        let mut m = MaskType::Getekend.default_mask();
        if let MaskKind::Getekend { streken, vervagen } = &mut m.soort {
            *streken = strokes.to_vec();
            *vervagen = 0.0;
        }
        assert_eq!(m.build(&img, false, 1.0), full);
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Mask>(&json).unwrap(), m);
    }
}
