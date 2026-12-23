//! Live stapelen: elke nieuwe opname wordt meteen uitgelijnd op de eerste en bij het
//! gemiddelde opgeteld, zodat je tijdens de nacht ziet hoe het beeld groeit.
//!
//! Dit is een snelle voorvertoning, geen vervanging van het echte stapelen: geen kalibratie,
//! geen verwerping van satellieten, bilineaire bemonstering en bij een Bayer-mozaïek de halve
//! resolutie (superpixels). Wel met de achtergrond per opname gelijkgetrokken aan de eerste,
//! zodat een lichtere hemel het gemiddelde niet scheef trekt.

use crate::register::{self, RegisterOptions};
use crate::stars::{self, DetectOptions, Star};
use crate::subframes::Loaded;
use crate::{stats, Image};
use nachtwacht_i18n::tr;

/// Wat het toevoegen van één opname opleverde.
#[derive(Debug, Clone, PartialEq)]
pub struct Added {
    pub stars: usize,
    /// Gekoppelde sterren en restfout (px van de live stapel); bij de eerste opname 0.
    pub matched: usize,
    pub rms: f64,
    /// Verschuiving ten opzichte van de eerste opname (px).
    pub shift: (f64, f64),
}

#[derive(Default)]
pub struct LiveStack {
    width: usize,
    height: usize,
    channels: usize,
    /// Som per kanaal en het aantal opnames per pixel.
    sum: Vec<f32>,
    count: Vec<f32>,
    reference: Vec<Star>,
    /// Achtergrond (mediaan) van de eerste opname, per kanaal.
    background: Vec<f32>,
    /// Ruis van één opname (de eerste), om de winst tegen af te zetten.
    pub single_noise: f32,
    pub frames: usize,
    pub skipped: usize,
    pub exposure_s: f64,
}

impl LiveStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.frames == 0
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Voeg een opname toe. Een fout betekent: deze opname is overgeslagen (te weinig sterren,
    /// niet uit te lijnen, ander formaat); de stapel blijft zoals hij was.
    pub fn add(&mut self, l: &Loaded, exposure_s: f64) -> Result<Added, String> {
        let img = &l.image;
        let (w, h, c) = (img.width, img.height, img.channels);
        let lum = stars::luminance(img);
        let o = DetectOptions {
            max_stars: 400,
            ..DetectOptions::default()
        };
        let found = stars::detect(&lum, w, h, &o);
        let bg: Vec<f32> = (0..c).map(|k| stats::median(img.plane(k))).collect();
        if self.frames == 0 {
            if found.len() < 8 {
                self.skipped += 1;
                return Err(tr!(
                    "te weinig sterren om mee te beginnen ({n})",
                    n = found.len()
                ));
            }
            self.width = w;
            self.height = h;
            self.channels = c;
            self.sum = img.data.clone();
            self.count = vec![1.0; w * h];
            self.background = bg;
            self.single_noise = crate::stack::fine_noise(&lum, w, h);
            self.frames = 1;
            self.exposure_s = exposure_s;
            let n = found.len();
            self.reference = found;
            return Ok(Added {
                stars: n,
                matched: 0,
                rms: 0.0,
                shift: (0.0, 0.0),
            });
        }
        if (w, h, c) != (self.width, self.height, self.channels) {
            self.skipped += 1;
            return Err(tr!("ander formaat dan de eerste opname").to_string());
        }
        let ro = RegisterOptions {
            distortion: false,
            ..RegisterOptions::default()
        };
        let Some(reg) = register::register(&self.reference, &found, &ro) else {
            self.skipped += 1;
            return Err(tr!(
                "niet uit te lijnen op de eerste opname ({n} sterren)",
                n = found.len()
            ));
        };
        let t = reg.transform;
        let n = w * h;
        // per pixel van de stapel: waar ligt hij in deze opname?
        let mut add = vec![0f32; n * c];
        let mut hit = vec![0f32; n];
        for y in 0..h {
            for x in 0..w {
                let (u, v) = t.apply(x as f64, y as f64);
                if u < 0.0 || v < 0.0 || u > (w - 1) as f64 || v > (h - 1) as f64 {
                    continue;
                }
                let (x0, y0) = (u.floor() as usize, v.floor() as usize);
                let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
                let (fx, fy) = ((u - x0 as f64) as f32, (v - y0 as f64) as f32);
                let i = y * w + x;
                hit[i] = 1.0;
                for (k, b) in bg.iter().enumerate() {
                    let p = &img.data[k * n..(k + 1) * n];
                    let top = p[y0 * w + x0] * (1.0 - fx) + p[y0 * w + x1] * fx;
                    let bot = p[y1 * w + x0] * (1.0 - fx) + p[y1 * w + x1] * fx;
                    add[k * n + i] = top * (1.0 - fy) + bot * fy - b + self.background[k];
                }
            }
        }
        for k in 0..c {
            for i in 0..n {
                if hit[i] > 0.0 {
                    self.sum[k * n + i] += add[k * n + i];
                }
            }
        }
        for (cnt, h) in self.count.iter_mut().zip(&hit) {
            *cnt += h;
        }
        self.frames += 1;
        self.exposure_s += exposure_s;
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let (u, v) = t.apply(cx, cy);
        Ok(Added {
            stars: found.len(),
            matched: reg.matched,
            rms: reg.rms,
            shift: (u - cx, v - cy),
        })
    }

    /// Het gemiddelde tot nu toe (lineair).
    pub fn image(&self) -> Image {
        let mut out = Image::new(self.width.max(1), self.height.max(1), self.channels.max(1));
        if self.frames == 0 {
            return out;
        }
        let n = self.width * self.height;
        for k in 0..self.channels {
            for i in 0..n {
                out.data[k * n + i] = self.sum[k * n + i] / self.count[i].max(1.0);
            }
        }
        out
    }

    /// Ruis van de stapel nu (zelfde maat als [`Self::single_noise`]).
    pub fn noise(&self) -> f32 {
        if self.frames == 0 {
            return 0.0;
        }
        let img = self.image();
        let lum = stars::luminance(&img);
        crate::stack::fine_noise(&lum, self.width, self.height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 + 0.5) / (1u64 << 24) as f32
        }
        fn normal(&mut self) -> f32 {
            let (a, b) = (self.next(), self.next());
            (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
        }
    }

    fn frame(rng: &mut Rng, dx: f32, dy: f32, sky: f32, stars_on: bool) -> Loaded {
        let (w, h) = (320usize, 240usize);
        let mut img = Image::new(w, h, 1);
        for v in img.data.iter_mut() {
            *v = sky + 0.004 * rng.normal();
        }
        if stars_on {
            let mut place = Rng(99);
            for k in 0..60 {
                let x = 15.0 + place.next() * (w as f32 - 30.0) + dx;
                let y = 15.0 + place.next() * (h as f32 - 30.0) + dy;
                let amp = 0.15 + 0.3 * ((k * 31) % 17) as f32 / 17.0;
                stars::add_gaussian(img.plane_mut(0), w, h, x, y, amp, 3.0);
            }
        }
        Loaded {
            image: img,
            scale: 1.0,
            full: (w, h),
        }
    }

    #[test]
    fn aligns_dithered_frames_and_lowers_the_noise() {
        let mut rng = Rng(7);
        let mut ls = LiveStack::new();
        let first = ls
            .add(&frame(&mut rng, 0.0, 0.0, 0.05, true), 60.0)
            .unwrap();
        assert!(first.stars >= 40 && first.matched == 0);
        for k in 1..9 {
            // dither, en een hemel die lichter wordt
            let (dx, dy) = (((k * 7) % 5) as f32 - 2.0, ((k * 3) % 5) as f32 - 2.0);
            let a = ls
                .add(&frame(&mut rng, dx, dy, 0.05 + 0.01 * k as f32, true), 60.0)
                .unwrap();
            assert!(a.matched >= 20, "{a:?}");
            assert!((a.shift.0 - dx as f64).abs() < 0.3 && (a.shift.1 - dy as f64).abs() < 0.3);
        }
        assert_eq!((ls.frames, ls.skipped), (9, 0));
        assert_eq!(ls.exposure_s, 540.0);
        // negen opnames: de ruis zakt naar ongeveer een derde
        let gain = ls.single_noise / ls.noise();
        assert!((2.3..3.6).contains(&gain), "{gain}");
        // de sterren liggen op elkaar: nog even scherp als in één opname
        let img = ls.image();
        let found = stars::detect(img.plane(0), 320, 240, &DetectOptions::default());
        let fwhm = stars::median_fwhm(&found);
        assert!((2.7..3.5).contains(&fwhm), "{fwhm}");
        // de achtergrond is die van de eerste opname gebleven
        assert!((stats::median(img.plane(0)) - 0.05).abs() < 0.003);
    }

    #[test]
    fn skips_frames_it_cannot_align() {
        let mut rng = Rng(3);
        let mut ls = LiveStack::new();
        // bewolkt begin: geen sterren, dus nog geen referentie
        assert!(ls
            .add(&frame(&mut rng, 0.0, 0.0, 0.05, false), 60.0)
            .is_err());
        assert!(ls.is_empty());
        ls.add(&frame(&mut rng, 0.0, 0.0, 0.05, true), 60.0)
            .unwrap();
        assert!(ls
            .add(&frame(&mut rng, 0.0, 0.0, 0.2, false), 60.0)
            .is_err());
        assert_eq!((ls.frames, ls.skipped), (1, 2));
        let before = ls.image();
        assert!((stats::median(before.plane(0)) - 0.05).abs() < 0.003);
    }
}
