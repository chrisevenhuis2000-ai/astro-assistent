//! Niet-lineaire stretches.
//!
//! * **MTF / automatische stretch.** De "midtones transfer function" is de rationele functie
//!   `MTF(m, x) = (m - 1) x / ((2m - 1) x - m)`, met `MTF(m, m) = 0.5`. De automatische
//!   variant kiest het zwartpunt een paar MAD onder de mediaan en de middentonen zo dat de
//!   achtergrond op een vast doel komt (standaard 0.25), zoals in de openbare
//!   documentatie van o.a. Siril en PixInsight wordt beschreven.
//! * **GHS (Generalized Hyperbolic Stretch).** Volgens de vergelijkingen die Mike Cranfield en
//!   Dave Payne openbaar publiceerden (ghsastro.co.uk): een familie basisfuncties met
//!   stretchfactor D en lokale intensiteit b rond een symmetriepunt SP, met lineaire
//!   bescherming onder LP en boven HP.

use crate::image::Image;
use crate::stats;

/// Midtones transfer function.
#[inline]
pub fn mtf(m: f32, x: f32) -> f32 {
    if x <= 0.0 {
        0.0
    } else if x >= 1.0 {
        1.0
    } else if (m - 0.5).abs() < 1e-7 {
        x
    } else {
        (m - 1.0) * x / ((2.0 * m - 1.0) * x - m)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StfParams {
    pub shadows: f32,
    pub midtones: f32,
    pub highlights: f32,
}

/// Parameters voor de automatische stretch van één kanaal.
pub fn auto_stf(plane: &[f32], shadows_clip_mad: f32, target_bg: f32) -> StfParams {
    let (med, mad) = stats::median_mad(plane);
    let sigma = 1.4826 * mad;
    let c0 = (med + shadows_clip_mad * sigma).clamp(0.0, 1.0);
    let m = mtf(target_bg, (med - c0) / (1.0 - c0).max(1e-6));
    StfParams {
        shadows: c0,
        midtones: m,
        highlights: 1.0,
    }
}

pub fn apply_stf(plane: &mut [f32], p: StfParams) {
    let range = (p.highlights - p.shadows).max(1e-6);
    crate::par::for_each_mut(plane, |v| {
        *v = mtf(p.midtones, ((*v - p.shadows) / range).clamp(0.0, 1.0));
    });
}

/// Automatische stretch. `linked = false` rekt elk kanaal apart (neutraliseert ook de
/// achtergrondkleur); `true` gebruikt het gemiddelde van de kanaalparameters.
pub fn auto_stretch(img: &mut Image, linked: bool, target_bg: f32) {
    let params: Vec<StfParams> = crate::par::map(img.channels, img.data.len(), |c| {
        auto_stf(img.plane(c), -2.8, target_bg)
    });
    for c in 0..img.channels {
        let p = if linked {
            let n = params.len() as f32;
            StfParams {
                shadows: params.iter().map(|p| p.shadows).sum::<f32>() / n,
                midtones: params.iter().map(|p| p.midtones).sum::<f32>() / n,
                highlights: 1.0,
            }
        } else {
            params[c]
        };
        apply_stf(img.plane_mut(c), p);
    }
}

/// Parameters van de Generalized Hyperbolic Stretch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ghs {
    /// Stretchfactor (0 = niets doen). Typisch 1..15.
    pub d: f64,
    /// Lokale intensiteit: -1 = logaritmisch, 0 = exponentieel, 1 = harmonisch, >1 = sterker
    /// geconcentreerd rond SP.
    pub b: f64,
    /// Symmetriepunt: waar het contrast het meest toeneemt (meestal net boven de achtergrond).
    pub sp: f64,
    /// Onder LP lineair (schaduwen beschermen). 0 <= LP <= SP.
    pub lp: f64,
    /// Boven HP lineair (hooglichten/sterren beschermen). SP <= HP <= 1.
    pub hp: f64,
}

impl Default for Ghs {
    fn default() -> Self {
        Self {
            d: 5.0,
            b: 0.0,
            sp: 0.0,
            lp: 0.0,
            hp: 1.0,
        }
    }
}

impl Ghs {
    /// Basisfunctie T(x) voor x >= 0 en de afgeleide T'(x).
    fn base(&self, x: f64) -> (f64, f64) {
        let (d, b) = (self.d, self.b);
        if (b + 1.0).abs() < 1e-9 {
            ((1.0 + d * x).ln(), d / (1.0 + d * x))
        } else if b < 0.0 {
            let q = 1.0 - b * d * x;
            (
                (1.0 - q.powf((b + 1.0) / b)) / (d * (b + 1.0)),
                q.powf(1.0 / b),
            )
        } else if b.abs() < 1e-9 {
            (1.0 - (-d * x).exp(), d * (-d * x).exp())
        } else {
            let q = 1.0 + b * d * x;
            (1.0 - q.powf(-1.0 / b), d * q.powf(-1.0 / b - 1.0))
        }
    }

    fn raw(&self, x: f64) -> f64 {
        let (sp, lp, hp) = (self.sp, self.lp.min(self.sp), self.hp.max(self.sp));
        if x < lp {
            let (t, dt) = self.base(sp - lp);
            -t - dt * (lp - x)
        } else if x < sp {
            -self.base(sp - x).0
        } else if x <= hp {
            self.base(x - sp).0
        } else {
            let (t, dt) = self.base(hp - sp);
            t + dt * (x - hp)
        }
    }

    /// Een opzoektabel; snel genoeg voor beelden van tientallen megapixels.
    pub fn lut(&self, size: usize) -> Vec<f32> {
        if self.d <= 0.0 {
            return (0..size).map(|i| i as f32 / (size - 1) as f32).collect();
        }
        let (r0, r1) = (self.raw(0.0), self.raw(1.0));
        (0..size)
            .map(|i| ((self.raw(i as f64 / (size - 1) as f64) - r0) / (r1 - r0)) as f32)
            .collect()
    }

    pub fn apply(&self, img: &mut Image) {
        const N: usize = 65536;
        let lut = self.lut(N);
        for v in &mut img.data {
            let pos = v.clamp(0.0, 1.0) * (N - 1) as f32;
            let i = (pos as usize).min(N - 2);
            let f = pos - i as f32;
            *v = lut[i] * (1.0 - f) + lut[i + 1] * f;
        }
    }
}

/// Opzoektabel voor de schermstretch (STF) van één kanaal.
///
/// Juan Conejero's tutorial *24-bit STF* laat zien dat een tabel met 16 bit ingang bij een
/// sterke stretch bandvorming geeft in de donkere achtergrond, juist waar de data zit. In
/// plaats van 24 bit (16 MB per kanaal) gebruiken we een niet-uniforme tabel, zoals de
/// tutorialsamenvatting als alternatief noemt: de index loopt over `u = √x'`, dus dicht
/// bemonsterd bij nul, met lineaire interpolatie. 65 537 punten, 256 KB per kanaal.
pub struct StfLut {
    shadows: f32,
    inv_range: f32,
    table: Vec<f32>,
}

impl StfLut {
    const N: usize = 65536;

    pub fn new(p: StfParams) -> Self {
        let table = (0..=Self::N)
            .map(|i| {
                let u = i as f32 / Self::N as f32;
                mtf(p.midtones, u * u)
            })
            .collect();
        Self {
            shadows: p.shadows,
            inv_range: 1.0 / (p.highlights - p.shadows).max(1e-6),
            table,
        }
    }

    /// Gestretchte waarde (0..1) van een lineaire waarde.
    #[inline]
    pub fn get(&self, x: f32) -> f32 {
        let xc = ((x - self.shadows) * self.inv_range).clamp(0.0, 1.0);
        let t = xc.sqrt() * Self::N as f32;
        let i = (t as usize).min(Self::N - 1);
        let f = t - i as f32;
        self.table[i] + f * (self.table[i + 1] - self.table[i])
    }
}

/// Gekoppelde parameters: gemiddelde van de kanalen.
pub fn linked(params: &[StfParams]) -> StfParams {
    let n = params.len().max(1) as f32;
    StfParams {
        shadows: params.iter().map(|p| p.shadows).sum::<f32>() / n,
        midtones: params.iter().map(|p| p.midtones).sum::<f32>() / n,
        highlights: params.iter().map(|p| p.highlights).sum::<f32>() / n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtf_properties() {
        for m in [0.05f32, 0.25, 0.5, 0.8] {
            assert!((mtf(m, m) - 0.5).abs() < 1e-6);
            assert_eq!(mtf(m, 0.0), 0.0);
            assert_eq!(mtf(m, 1.0), 1.0);
        }
    }

    #[test]
    fn auto_stretch_puts_background_on_target() {
        // donkere achtergrond (0.02 ± ruis) met een paar heldere sterren
        let mut img = Image::from_fn(200, 200, 1, |x, y, _| {
            let noise = (((x * 7919 + y * 104729) % 1000) as f32 / 1000.0 - 0.5) * 0.004;
            if (x % 50 == 0) && (y % 50 == 0) {
                0.9
            } else {
                0.02 + noise
            }
        });
        auto_stretch(&mut img, false, 0.25);
        let med = crate::stats::median(img.plane(0));
        assert!((med - 0.25).abs() < 0.02, "{med}");
    }

    #[test]
    fn ghs_is_monotonic_with_fixed_ends() {
        for b in [-1.0, -0.5, 0.0, 1.0, 4.0] {
            let g = Ghs {
                d: 8.0,
                b,
                sp: 0.1,
                lp: 0.02,
                hp: 0.9,
            };
            let lut = g.lut(4096);
            assert!(
                lut[0].abs() < 1e-6 && (lut[4095] - 1.0).abs() < 1e-6,
                "b={b}"
            );
            assert!(
                lut.windows(2).all(|w| w[1] >= w[0] - 1e-7),
                "niet stijgend bij b={b}"
            );
            // contrast bij SP is groter dan gemiddeld
            let i = (0.1 * 4095.0) as usize;
            assert!((lut[i + 5] - lut[i - 5]) / (10.0 / 4095.0) > 1.0, "b={b}");
        }
    }

    #[test]
    fn ghs_zero_is_identity() {
        let g = Ghs {
            d: 0.0,
            ..Default::default()
        };
        let mut img = Image::from_fn(4, 1, 1, |x, _, _| x as f32 / 3.0);
        let before = img.clone();
        g.apply(&mut img);
        for (a, b) in img.data.iter().zip(&before.data) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn stf_lut_matches_exact_mtf_even_for_strong_stretch() {
        for p in [
            StfParams {
                shadows: 0.0,
                midtones: 0.5,
                highlights: 1.0,
            },
            StfParams {
                shadows: 0.0012,
                midtones: 0.0008,
                highlights: 1.0,
            },
            StfParams {
                shadows: 0.05,
                midtones: 0.02,
                highlights: 0.8,
            },
        ] {
            let lut = StfLut::new(p);
            let mut worst = 0f32;
            for k in 0..200_000 {
                let x = (k as f32 / 200_000.0).powi(3);
                let exact = mtf(
                    p.midtones,
                    ((x - p.shadows) / (p.highlights - p.shadows)).clamp(0.0, 1.0),
                );
                worst = worst.max((lut.get(x) - exact).abs());
            }
            assert!(worst < 0.5 / 255.0, "{p:?}: {worst}");
        }
        assert_eq!(
            StfLut::new(StfParams {
                shadows: 0.0,
                midtones: 0.5,
                highlights: 1.0
            })
            .get(0.25),
            0.25
        );
    }
}
