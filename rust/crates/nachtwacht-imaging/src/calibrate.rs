//! Kalibratie: master bias, master dark en master flat maken, en lights kalibreren.
//!
//! Werkwijze volgens Vicent Peris, tutorial *Master Calibration Frames* (pixinsight.com,
//! openbaar), eigen implementatie:
//! * **Master bias en master dark**: zuiver gemiddelde met Winsorized sigma-clipping (3σ),
//!   zonder normalisatie of weging, zodat het pedestal blijft staan. De bias gaat er pas bij
//!   het kalibreren af.
//! * **Dark-schaling ("optimalisatie")**: de thermische dark `D₀ = dark − bias` wordt per frame
//!   met een factor k geschaald. De tutorial zegt alleen dat k de ruis minimaliseert; de
//!   schatter is hier een eigen keuze: kleinste kwadraten op de fijnste schaal (pixel min het
//!   gemiddelde van zijn vier buren van dezelfde kleur), dus
//!   `k = Σ hp(L−B)·hp(D₀) / Σ hp(D₀)²`, met sterren en kosmische straling na een eerste
//!   schatting weggelaten (> 5σ). Dat is precies de k waarbij de fijne ruis van het resultaat
//!   minimaal is. Voor de Canon 6D (geen koeling, dark en light op verschillende temperatuur)
//!   is dit nuttig.
//! * **Flats**: bias eraf, geschaalde dark eraf, gedeeld door de eigen mediaan
//!   (multiplicatief), dan geïntegreerd (percentile clipping bij sky-flats, anders
//!   Winsorized). De master flat wordt per Bayer-positie op gemiddelde 1 gezet, zodat hij
//!   de kleurbalans niet verschuift.
//! * **Light**: `(L − B − k·D₀) / F`.

use crate::debayer::Bayer;
use crate::fits::{self, FitsError, Header};
use crate::image::Image;
use crate::integrate::{integrate_files, Integration, Rejection};
use std::path::PathBuf;

/// Fijnste schaal: pixel min het gemiddelde van de buren op ±2 (zelfde Bayer-kleur).
/// Alleen voor 2 ≤ x < w−2 en 2 ≤ y < h−2.
fn highpass(p: &[f32], w: usize, x: usize, y: usize) -> f32 {
    let i = y * w + x;
    p[i] - 0.25 * (p[i - 2] + p[i + 2] + p[i - 2 * w] + p[i + 2 * w])
}

/// Schaalfactor k voor de thermische dark, zie de moduledocumentatie. `light` is al zonder
/// bias. Bereik 0..10; zonder bruikbaar dark-signaal 1.
pub fn dark_scale(light: &[f32], dark0: &[f32], w: usize, h: usize) -> f32 {
    if w < 8 || h < 8 {
        return 1.0;
    }
    // paren rij voor rij in dezelfde volgorde (parallel gevuld); de sommen hieronder blijven
    // in één thread, zodat k bit voor bit gelijk blijft
    let iw = w - 4;
    let mut pairs = vec![(0f32, 0f32); iw * (h - 4)];
    crate::par::rows_mut(&mut pairs, iw, crate::par::band_rows(iw), |r0, band| {
        for (r, row) in band.chunks_mut(iw).enumerate() {
            let y = 2 + r0 + r;
            for (k, o) in row.iter_mut().enumerate() {
                let x = 2 + k;
                *o = (highpass(light, w, x, y), highpass(dark0, w, x, y));
            }
        }
    });
    let fit = |pairs: &[(f32, f32)], keep: &dyn Fn(f32, f32) -> bool| {
        let (mut num, mut den) = (0f64, 0f64);
        for (l, d) in pairs {
            if keep(*l, *d) {
                num += (*l as f64) * (*d as f64);
                den += (*d as f64) * (*d as f64);
            }
        }
        (den > 0.0).then(|| (num / den) as f32)
    };
    let Some(mut k) = fit(&pairs, &|_, _| true) else {
        return 1.0;
    };
    for _ in 0..3 {
        let res: Vec<f32> = crate::par::map_slice(&pairs, |(l, d)| l - k * d);
        let sigma = crate::stats::sigma_mad(&res).max(1e-12);
        let Some(k2) = fit(&pairs, &|l, d| (l - k * d).abs() <= 5.0 * sigma) else {
            break;
        };
        k = k2;
    }
    k.clamp(0.0, 10.0)
}

/// Zet een master flat per Bayer-positie (of in zijn geheel) op gemiddelde 1.
pub fn normalize_flat(flat: &mut [f32], w: usize, cfa: bool) {
    let groups = if cfa { 4 } else { 1 };
    let pos = |i: usize| {
        if cfa {
            ((i / w) & 1) * 2 + ((i % w) & 1)
        } else {
            0
        }
    };
    let mut sum = [0f64; 4];
    let mut n = [0usize; 4];
    for (i, v) in flat.iter().enumerate() {
        sum[pos(i)] += *v as f64;
        n[pos(i)] += 1;
    }
    let mean: Vec<f32> = (0..groups)
        .map(|g| (sum[g] / n[g].max(1) as f64) as f32)
        .collect();
    for (i, v) in flat.iter_mut().enumerate() {
        let m = mean[pos(i)];
        *v = if m > 0.0 { *v / m } else { 1.0 };
    }
}

/// Masters voor het kalibreren. `dark` is de master dark mét bias (zoals Peris).
#[derive(Debug, Clone, Default)]
pub struct Masters {
    pub bias: Option<Image>,
    pub dark: Option<Image>,
    pub flat: Option<Image>,
    /// Dark-schaling per frame (anders k = 1).
    pub optimize: bool,
}

impl Masters {
    pub fn load(
        bias: Option<&str>,
        dark: Option<&str>,
        flat: Option<&str>,
        optimize: bool,
    ) -> Result<Self, FitsError> {
        let rd = |p: Option<&str>| p.map(|p| fits::read(p).map(|x| x.0)).transpose();
        Ok(Self {
            bias: rd(bias)?,
            dark: rd(dark)?,
            flat: rd(flat)?,
            optimize,
        })
    }

    fn check(&self, img: &Image) -> Result<(), FitsError> {
        for (name, m) in [
            ("bias", &self.bias),
            ("dark", &self.dark),
            ("flat", &self.flat),
        ] {
            if let Some(m) = m {
                if (m.width, m.height, m.channels) != (img.width, img.height, img.channels) {
                    return Err(FitsError::Invalid(format!(
                        "master {name} heeft een ander formaat ({}×{}) dan het frame ({}×{})",
                        m.width, m.height, img.width, img.height
                    )));
                }
            }
        }
        Ok(())
    }

    /// Thermische dark D₀ = dark − bias voor kanaal `c`.
    fn dark0(&self, c: usize) -> Option<Vec<f32>> {
        let d = self.dark.as_ref()?.plane(c);
        Some(match &self.bias {
            Some(b) => {
                let b = b.plane(c);
                crate::par::fill(d.len(), crate::par::CHUNK, |i0, part: &mut [f32]| {
                    for ((o, d), b) in part.iter_mut().zip(&d[i0..]).zip(&b[i0..]) {
                        *o = d - b;
                    }
                })
            }
            None => d.to_vec(),
        })
    }

    /// Bias en (geschaalde) dark eraf, zonder flat. Geeft k per kanaal.
    pub fn subtract(&self, img: &mut Image) -> Result<Vec<f32>, FitsError> {
        self.check(img)?;
        let (w, h) = (img.width, img.height);
        let mut ks = vec![];
        for c in 0..img.channels {
            let p = img.plane_mut(c);
            if let Some(b) = &self.bias {
                let b = b.plane(c);
                crate::par::chunks_mut(p, crate::par::CHUNK, |i0, part| {
                    part.iter_mut().zip(&b[i0..]).for_each(|(v, b)| *v -= b)
                });
            }
            let k = match self.dark0(c) {
                Some(d0) => {
                    // zonder bias zit het pedestal in de dark: dan niet schalen
                    let k = if self.optimize && self.bias.is_some() {
                        dark_scale(p, &d0, w, h)
                    } else {
                        1.0
                    };
                    crate::par::chunks_mut(p, crate::par::CHUNK, |i0, part| {
                        part.iter_mut()
                            .zip(&d0[i0..])
                            .for_each(|(v, d)| *v -= k * d)
                    });
                    k
                }
                None => 0.0,
            };
            ks.push(k);
        }
        Ok(ks)
    }

    /// Volledige kalibratie van een light: `(L − B − k·D₀) / F`. Geeft k per kanaal.
    pub fn calibrate(&self, img: &mut Image) -> Result<Vec<f32>, FitsError> {
        let ks = self.subtract(img)?;
        if let Some(f) = &self.flat {
            for c in 0..img.channels {
                let f = f.plane(c);
                crate::par::chunks_mut(img.plane_mut(c), crate::par::CHUNK, |i0, part| {
                    part.iter_mut()
                        .zip(&f[i0..])
                        .for_each(|(v, f)| *v = if *f > 1e-6 { *v / f } else { 0.0 })
                });
            }
        }
        Ok(ks)
    }
}

fn strip(m: &Option<Image>, c: usize, y0: usize, n: usize) -> Option<&[f32]> {
    m.as_ref().map(|m| &m.plane(c)[y0 * m.width..][..n])
}

/// Soort master.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Bias,
    Dark,
    Flat,
}

/// Standaardafwijzing volgens de tutorial.
pub fn default_rejection(kind: Kind, frames: usize) -> Rejection {
    match kind {
        Kind::Flat if frames < 15 => Rejection::Percentile {
            low: 0.1,
            high: 0.02,
        },
        _ => Rejection::Winsorized {
            low: 3.0,
            high: 3.0,
        },
    }
}

/// Maak een master. Voor flats worden `masters` (bias, dark) eerst per frame toegepast.
/// Geeft de integratie, de header van het eerste frame en (bij flats) k per frame.
pub fn make_master(
    kind: Kind,
    paths: &[PathBuf],
    rej: Rejection,
    masters: &Masters,
    mut progress: impl FnMut(&str),
) -> Result<(Integration, Header, Vec<f32>), FitsError> {
    let first = paths
        .first()
        .ok_or_else(|| FitsError::Invalid("geen frames".into()))?;
    let (_, mut header) = fits::read(first)?;
    let cfa = Bayer::from_header(&header).is_some();
    let mut scale = vec![1.0f32; paths.len()];
    let mut ks = vec![vec![0.0f32]; paths.len()];
    if kind == Kind::Flat {
        // eerste ronde: per flat k en mediaan na bias/dark
        for (i, p) in paths.iter().enumerate() {
            let (mut img, _) = fits::read(p)?;
            ks[i] = masters.subtract(&mut img)?;
            let m = crate::stats::median(&img.data);
            if m <= 0.0 {
                return Err(FitsError::Invalid(format!(
                    "flat {} heeft geen signaal na bias/dark",
                    p.display()
                )));
            }
            scale[i] = 1.0 / m;
            progress(&format!("flat {}/{} voorbereid", i + 1, paths.len()));
        }
    }
    let prep = |i: usize, c: usize, y0: usize, d: &mut [f32]| {
        if kind != Kind::Flat {
            return;
        }
        let n = d.len();
        if let Some(b) = strip(&masters.bias, c, y0, n) {
            d.iter_mut().zip(b).for_each(|(v, b)| *v -= b);
        }
        if let Some(dk) = strip(&masters.dark, c, y0, n) {
            let k = ks[i].get(c).copied().unwrap_or(1.0);
            let b = strip(&masters.bias, c, y0, n);
            for (j, v) in d.iter_mut().enumerate() {
                let d0 = dk[j] - b.map_or(0.0, |b| b[j]);
                *v -= k * d0;
            }
        }
    };
    let mut res = integrate_files(paths, rej, &scale, &prep, |a, b| {
        progress(&format!("integreren {}%", 100 * a / b.max(1)))
    })?;
    if kind == Kind::Flat {
        let (w, nc) = (res.image.width, res.image.channels);
        for c in 0..nc {
            normalize_flat(res.image.plane_mut(c), w, cfa && nc == 1);
        }
    }
    header.set(
        "IMAGETYP",
        match kind {
            Kind::Bias => "Master Bias",
            Kind::Dark => "Master Dark",
            Kind::Flat => "Master Flat",
        },
    );
    header.set("NCOMBINE", paths.len().to_string());
    let ks = ks.into_iter().map(|k| k[0]).collect();
    Ok((res, header, ks))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eenvoudige pseudo-ruis (deterministisch).
    fn noise(i: usize, seed: usize) -> f32 {
        let mut x = (i as u64).wrapping_mul(6364136223846793005)
            ^ (seed as u64).wrapping_mul(1442695040888963407);
        x ^= x >> 33;
        x = x.wrapping_mul(0xff51afd7ed558ccd);
        x ^= x >> 33;
        // som van 4 uniforme ≈ normaal, sd ≈ 1
        let u = |s: u32| ((x >> s) & 0xffff) as f32 / 65535.0;
        (u(0) + u(16) + u(32) + u(48) - 2.0) * 1.732
    }

    fn thermal(w: usize, h: usize) -> Vec<f32> {
        (0..w * h)
            .map(|i| {
                let hot = i % 97 == 0;
                0.002 + if hot { 0.05 } else { 0.0 } + 0.0004 * noise(i, 99).abs()
            })
            .collect()
    }

    #[test]
    fn dark_scale_finds_factor() {
        let (w, h) = (128, 96);
        let d0 = thermal(w, h);
        for k in [0.3f32, 1.0, 2.5] {
            let light: Vec<f32> = (0..w * h)
                .map(|i| {
                    let star = if i % 1500 == 700 { 0.5 } else { 0.0 };
                    0.05 + k * d0[i] + 0.001 * noise(i, 1) + star
                })
                .collect();
            let got = dark_scale(&light, &d0, w, h);
            assert!((got - k).abs() < 0.03 * k.max(1.0), "k {k} -> {got}");
        }
    }

    #[test]
    fn masters_and_calibration_end_to_end() {
        let (w, h) = (64, 48);
        let dir = tempfile::tempdir().unwrap();
        let pedestal = 0.03;
        let d0 = thermal(w, h);
        // vignettering per Bayer-positie anders (kleur van de flat-lamp)
        let vig = |x: usize, y: usize| {
            let (dx, dy) = (x as f32 - 32.0, y as f32 - 24.0);
            (1.0 - (dx * dx + dy * dy) / 6000.0) * [1.0, 0.9, 0.9, 0.7][(y & 1) * 2 + (x & 1)]
        };
        let mut hdr = Header::default();
        hdr.set("BAYERPAT", "RGGB");
        let write = |name: &str, f: &dyn Fn(usize, usize) -> f32| {
            let img = Image::from_fn(w, h, 1, |x, y, _| f(x, y));
            let p = dir.path().join(name);
            fits::write(&p, &img, Some(&hdr)).unwrap();
            p
        };
        let biases: Vec<_> = (0..12)
            .map(|s| {
                write(&format!("b{s}.fits"), &|x, y| {
                    pedestal + 0.0005 * noise(y * w + x, s)
                })
            })
            .collect();
        let darks: Vec<_> = (0..12)
            .map(|s| {
                write(&format!("d{s}.fits"), &|x, y| {
                    pedestal + 2.0 * d0[y * w + x] + 0.0005 * noise(y * w + x, 100 + s)
                })
            })
            .collect();
        let flats: Vec<_> = (0..9)
            .map(|s| {
                write(&format!("f{s}.fits"), &|x, y| {
                    let star = if s == 4 && (x, y) == (10, 10) {
                        0.2
                    } else {
                        0.0
                    };
                    pedestal
                        + 0.02 * d0[y * w + x]
                        + (0.4 + 0.01 * s as f32) * vig(x, y) * (1.0 + star)
                        + 0.0005 * noise(y * w + x, 200 + s)
                })
            })
            .collect();
        let none = Masters::default();
        let (mb, _, _) = make_master(
            Kind::Bias,
            &biases,
            default_rejection(Kind::Bias, 12),
            &none,
            |_| {},
        )
        .unwrap();
        let (md, hd, _) = make_master(
            Kind::Dark,
            &darks,
            default_rejection(Kind::Dark, 12),
            &none,
            |_| {},
        )
        .unwrap();
        assert!(
            (crate::stats::median(&mb.image.data) - pedestal).abs() < 2e-4,
            "pedestal blijft"
        );
        assert_eq!(hd.get("IMAGETYP"), Some("Master Dark"));
        let bd = Masters {
            bias: Some(mb.image.clone()),
            dark: Some(md.image.clone()),
            flat: None,
            optimize: true,
        };
        let (mf, _, ks) = make_master(
            Kind::Flat,
            &flats,
            default_rejection(Kind::Flat, 9),
            &bd,
            |_| {},
        )
        .unwrap();
        // dark van 2× naar 0,02×: k ≈ 0,01
        assert!(ks.iter().all(|k| (*k - 0.01).abs() < 0.01), "{ks:?}");
        // ster uit de flat weggegooid, vorm = vignettering met gemiddelde 1 per positie
        let f = &mf.image;
        assert!(mf.rejected_high > 0.0);
        let ratio = f.get(10, 10, 0) / f.get(12, 10, 0);
        let want = vig(10, 10) / vig(12, 10);
        assert!((ratio - want).abs() < 0.01, "{ratio} {want}");
        // light met k = 0,5 en vignettering: na kalibratie vlak
        let light = Image::from_fn(w, h, 1, |x, y, _| {
            let i = y * w + x;
            pedestal + 1.0 * d0[i] + 0.1 * vig(x, y) + 0.0002 * noise(i, 7)
        });
        let mut cal = light.clone();
        let m = Masters {
            flat: Some(mf.image.clone()),
            ..bd.clone()
        };
        let ks = m.calibrate(&mut cal).unwrap();
        assert!((ks[0] - 0.5).abs() < 0.05, "{ks:?}");
        // vlak per Bayer-positie (hot pixels weg, vignettering weg)
        for pos in 0..4 {
            let vals: Vec<f32> = (0..w * h)
                .filter(|i| ((i / w) & 1) * 2 + ((i % w) & 1) == pos)
                .map(|i| cal.data[i])
                .collect();
            let (med, mad) = crate::stats::median_mad(&vals);
            let worst = vals.iter().map(|v| (v - med).abs()).fold(0.0f32, f32::max);
            assert!(
                1.4826 * mad < 0.002 && worst < 0.01,
                "pos {pos}: sd {} worst {worst}",
                1.4826 * mad
            );
        }
    }
}
