//! Subs beoordelen: per opname de maten waarop je keurt (sterren, FWHM, eccentriciteit, ruis,
//! achtergrond), regels om af te keuren, een kleine weergave om subs snel achter elkaar te
//! bekijken (blink) en de scherpte over het veld (tilt en veldkromming).
//!
//! Werkt op ruwe lights (FITS met een Bayer-mozaïek, Canon CR2) en op gekalibreerde of
//! gestapelde beelden. Van een Bayer-mozaïek wordt eerst per 2 × 2 pixels één superpixel
//! gemaakt; de FWHM is daarna teruggerekend naar pixels van het volle beeld.
//!
//! De maten zijn de gebruikelijke: FWHM en eccentriciteit `e = √(1 − (b/a)²)` uit de tweede
//! momenten van elke ster (zie [`crate::stars`]), de ruis op de fijnste schaal en de mediane
//! achtergrond. Voor tilt en veldkromming wordt door de FWHM van alle sterren een vlak met een
//! radiale term gelegd, `FWHM = a + b·x + c·y + d·r²` (kleinste kwadraten met één ronde
//! 3σ-verwerping): `b` en `c` zijn de tilt, `d` de kromming. Eigen opzet.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use nachtwacht_i18n::tr;

use crate::debayer::Bayer;
use crate::fits::FitsError;
use crate::image::Image;
use crate::stars::{self, DetectOptions, Star};

/// De maten van één sub waarop gekeurd wordt.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Quality {
    pub stars: usize,
    /// Mediane FWHM in pixels van het volle beeld.
    pub fwhm: f32,
    /// Mediane eccentriciteit (0 = rond, naar 1 = streep).
    pub eccentricity: f32,
    pub noise: f32,
    pub background: f32,
}

/// Eccentriciteit uit de rondheid (verhouding korte/lange as) van een ster.
pub fn eccentricity_of(roundness: f32) -> f32 {
    (1.0 - roundness.clamp(0.0, 1.0).powi(2)).max(0.0).sqrt()
}

/// Mediane eccentriciteit van een stel sterren (0 zonder sterren).
pub fn median_eccentricity(stars: &[Star]) -> f32 {
    if stars.is_empty() {
        return 0.0;
    }
    let v: Vec<f32> = stars.iter().map(|s| eccentricity_of(s.roundness)).collect();
    crate::stats::median(&v)
}

/// Regels om subs af te keuren. Verhoudingen zijn ten opzichte van de mediaan van alle subs
/// die samen beoordeeld worden. `None` = die regel staat uit.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// FWHM hoogstens zoveel keer de mediaan (wazig: seeing, wolk, uit focus).
    pub max_fwhm_ratio: Option<f32>,
    /// Eccentriciteit hoogstens zoveel (langwerpige sterren: wind, volgfout).
    pub max_eccentricity: Option<f32>,
    /// Minstens dit deel van het mediane aantal sterren (wolk, dauw).
    pub min_stars_ratio: Option<f32>,
    /// Achtergrond hoogstens zoveel keer de mediaan (maan, schemer, lamp van de buren).
    pub max_background_ratio: Option<f32>,
    /// Ruis hoogstens zoveel keer de mediaan.
    pub max_noise_ratio: Option<f32>,
}

impl Default for Rules {
    /// Zoals het stapelen altijd al deed: alleen duidelijk wazige subs vallen af.
    fn default() -> Self {
        Self {
            max_fwhm_ratio: Some(1.6),
            max_eccentricity: None,
            min_stars_ratio: None,
            max_background_ratio: None,
            max_noise_ratio: None,
        }
    }
}

impl Rules {
    /// Geen enkele regel.
    pub const NONE: Self = Self {
        max_fwhm_ratio: None,
        max_eccentricity: None,
        min_stars_ratio: None,
        max_background_ratio: None,
        max_noise_ratio: None,
    };

    /// Strenger: voor wie genoeg subs heeft en alleen de beste wil.
    pub fn strict() -> Self {
        Self {
            max_fwhm_ratio: Some(1.3),
            max_eccentricity: Some(0.6),
            min_stars_ratio: Some(0.6),
            max_background_ratio: Some(1.5),
            max_noise_ratio: None,
        }
    }
}

/// Medianen van een stel subs (waar de verhoudingen tegen afgezet worden).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Medians {
    pub stars: f32,
    pub fwhm: f32,
    pub eccentricity: f32,
    pub noise: f32,
    pub background: f32,
}

pub fn medians(q: &[Quality]) -> Medians {
    if q.is_empty() {
        return Medians::default();
    }
    let med =
        |f: &dyn Fn(&Quality) -> f32| crate::stats::median(&q.iter().map(f).collect::<Vec<_>>());
    Medians {
        stars: med(&|x| x.stars as f32),
        fwhm: med(&|x| x.fwhm),
        eccentricity: med(&|x| x.eccentricity),
        noise: med(&|x| x.noise),
        background: med(&|x| x.background),
    }
}

/// Keur de subs: per sub `None` (doet mee) of de reden waarom niet.
pub fn judge(q: &[Quality], r: &Rules) -> Vec<Option<String>> {
    let m = medians(q);
    q.iter()
        .map(|x| {
            if let Some(k) = r.max_fwhm_ratio {
                if m.fwhm > 0.0 && x.fwhm > k * m.fwhm {
                    return Some(tr!(
                        "FWHM {a} > {k} × mediaan {b}",
                        a = format!("{:.2}", x.fwhm),
                        k = k,
                        b = format!("{:.2}", m.fwhm)
                    ));
                }
            }
            if let Some(k) = r.max_eccentricity {
                if x.eccentricity > k {
                    return Some(tr!(
                        "eccentriciteit {a} > {k} (langwerpige sterren)",
                        a = format!("{:.2}", x.eccentricity),
                        k = k
                    ));
                }
            }
            if let Some(k) = r.min_stars_ratio {
                if (x.stars as f32) < k * m.stars {
                    return Some(tr!(
                        "{a} sterren, minder dan {k} × mediaan {b}",
                        a = x.stars,
                        k = k,
                        b = format!("{:.0}", m.stars)
                    ));
                }
            }
            if let Some(k) = r.max_background_ratio {
                if m.background > 0.0 && x.background > k * m.background {
                    return Some(tr!(
                        "achtergrond {a} × de mediaan (meer dan {k})",
                        a = format!("{:.2}", x.background / m.background),
                        k = k
                    ));
                }
            }
            if let Some(k) = r.max_noise_ratio {
                if m.noise > 0.0 && x.noise > k * m.noise {
                    return Some(tr!(
                        "ruis {a} × de mediaan (meer dan {k})",
                        a = format!("{:.2}", x.noise / m.noise),
                        k = k
                    ));
                }
            }
            None
        })
        .collect()
}

/// Een opname, klaar om te meten: helderheid (bij een Bayer-mozaïek in superpixels) en kleur
/// op dezelfde grootte.
pub struct Loaded {
    /// Kleur (3 kanalen) of mono (1 kanaal), `width` × `height`.
    pub image: Image,
    /// Pixels van het volle beeld per pixel hier (2 bij een Bayer-mozaïek).
    pub scale: f32,
    /// Afmeting van het volle beeld.
    pub full: (usize, usize),
}

/// Lees een FITS of CR2; een Bayer-mozaïek wordt superpixels (R, gemiddelde G, B).
pub fn load(path: &Path) -> Result<Loaded, FitsError> {
    let (img, hdr) = if crate::cr2::is_cr2(path) {
        crate::cr2::read(path).map_err(|e| FitsError::Invalid(e.to_string()))?
    } else {
        crate::fits::read(path)?
    };
    let full = (img.width, img.height);
    let bayer = if img.channels == 1 {
        Bayer::from_header(&hdr)
    } else {
        None
    };
    let Some(b) = bayer else {
        return Ok(Loaded {
            image: img,
            scale: 1.0,
            full,
        });
    };
    let (w, h) = (img.width / 2, img.height / 2);
    let src = img.plane(0);
    let sw = img.width;
    let mut out = Image::new(w, h, 3);
    let n = w * h;
    let (r, rest) = out.data.split_at_mut(n);
    let (g, bl) = rest.split_at_mut(n);
    for y in 0..h {
        for x in 0..w {
            let (mut acc, mut cnt) = ([0f32; 3], [0f32; 3]);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let c = b.color(2 * x + dx, 2 * y + dy) as usize;
                acc[c] += src[(2 * y + dy) * sw + 2 * x + dx];
                cnt[c] += 1.0;
            }
            let i = y * w + x;
            r[i] = acc[0] / cnt[0].max(1.0);
            g[i] = acc[1] / cnt[1].max(1.0);
            bl[i] = acc[2] / cnt[2].max(1.0);
        }
    }
    Ok(Loaded {
        image: out,
        scale: 2.0,
        full,
    })
}

/// Alles wat van één sub gemeten is.
#[derive(Debug, Clone)]
pub struct Measure {
    pub path: PathBuf,
    pub quality: Quality,
    /// Scherpte over het veld, als er genoeg sterren zijn.
    pub field: Option<FieldMap>,
    /// Afmeting van het volle beeld.
    pub size: (usize, usize),
}

/// Meet een geladen opname.
pub fn measure_loaded(path: &Path, l: &Loaded) -> Measure {
    let (w, h) = (l.image.width, l.image.height);
    let lum = stars::luminance(&l.image);
    let o = DetectOptions {
        max_stars: 1500,
        ..DetectOptions::default()
    };
    let found = stars::detect(&lum, w, h, &o);
    let quality = Quality {
        stars: found.len(),
        fwhm: stars::median_fwhm(&found) * l.scale,
        eccentricity: median_eccentricity(&found),
        noise: crate::stack::fine_noise(&lum, w, h),
        background: crate::stats::median(&lum),
    };
    Measure {
        path: path.to_path_buf(),
        quality,
        field: field_map(&found, (w, h), l.scale),
        size: l.full,
    }
}

/// Lees en meet een opname.
pub fn measure(path: &Path) -> Result<Measure, FitsError> {
    Ok(measure_loaded(path, &load(path)?))
}

/// Een kleine, lineaire weergave (hoogstens `max_width` breed) om subs te vergelijken.
pub fn thumbnail(l: &Loaded, max_width: usize) -> Image {
    let (w, h, c) = (l.image.width, l.image.height, l.image.channels);
    let f = w.div_ceil(max_width.max(16)).max(1);
    if f == 1 {
        return l.image.clone();
    }
    let (tw, th) = (w / f, h / f);
    let mut out = Image::new(tw.max(1), th.max(1), c);
    for ch in 0..c {
        let src = l.image.plane(ch);
        let dst = out.plane_mut(ch);
        for y in 0..th {
            for x in 0..tw {
                let mut acc = 0f32;
                for dy in 0..f {
                    let row = &src[(y * f + dy) * w + x * f..(y * f + dy) * w + x * f + f];
                    acc += row.iter().sum::<f32>();
                }
                dst[y * tw + x] = acc / (f * f) as f32;
            }
        }
    }
    out
}

/// Scherpte over het veld.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldMap {
    /// Mediane FWHM per vak van een rooster van `GRID` × `GRID` (rij voor rij, `None` bij
    /// minder dan drie sterren), in pixels van het volle beeld.
    pub cells: Vec<Option<f32>>,
    /// FWHM in het midden volgens het model.
    pub centre: f32,
    /// Tilt: verschil in FWHM van rand tot rand langs de steilste richting, als deel van
    /// `centre` (0,1 = 10%).
    pub tilt: f32,
    /// Richting waarin de sterren groter worden, in graden (0 = rechts, 90 = onder).
    pub tilt_angle_deg: f32,
    /// Veldkromming: hoeveel groter de sterren in de hoeken zijn dan in het midden, als deel
    /// van `centre` (negatief = hoeken scherper dan het midden).
    pub curvature: f32,
    pub stars: usize,
}

/// Vakken per zijde van het rooster in [`FieldMap`].
pub const GRID: usize = 5;

impl FieldMap {
    /// Gemiddelde van meerdere kaarten (één sub is ruizig; een nacht samen is betrouwbaar).
    /// De tilt wordt als vector gemiddeld, zodat tegengestelde richtingen elkaar opheffen.
    pub fn average(maps: &[&FieldMap]) -> Option<FieldMap> {
        if maps.is_empty() {
            return None;
        }
        let n = maps.len() as f32;
        let cells = (0..GRID * GRID)
            .map(|i| {
                let v: Vec<f32> = maps.iter().filter_map(|m| m.cells[i]).collect();
                (!v.is_empty()).then(|| v.iter().sum::<f32>() / v.len() as f32)
            })
            .collect();
        let (mut tx, mut ty) = (0f32, 0f32);
        for m in maps {
            let a = m.tilt_angle_deg.to_radians();
            tx += m.tilt * a.cos();
            ty += m.tilt * a.sin();
        }
        let (tx, ty) = (tx / n, ty / n);
        Some(FieldMap {
            cells,
            centre: maps.iter().map(|m| m.centre).sum::<f32>() / n,
            tilt: tx.hypot(ty),
            tilt_angle_deg: ty.atan2(tx).to_degrees(),
            curvature: maps.iter().map(|m| m.curvature).sum::<f32>() / n,
            stars: maps.iter().map(|m| m.stars).sum::<usize>() / maps.len(),
        })
    }

    /// Oordeel in woorden over tilt en kromming.
    pub fn verdict(&self) -> String {
        let tilt = match self.tilt {
            t if t < 0.05 => tr!("geen tilt van betekenis").to_string(),
            t if t < 0.10 => tr!("lichte tilt ({a}%)", a = format!("{:.0}", t * 100.0)),
            t => tr!(
                "duidelijke tilt ({a}%): de sensor staat scheef ten opzichte van het beeldvlak",
                a = format!("{:.0}", t * 100.0)
            ),
        };
        let curve = match self.curvature {
            c if c.abs() < 0.08 => tr!("vlak veld").to_string(),
            c if c > 0.0 => tr!(
                "hoeken {a}% minder scherp dan het midden (veldkromming, coma of afstand tot de corrector)",
                a = format!("{:.0}", c * 100.0)
            ),
            c => tr!(
                "midden {a}% minder scherp dan de hoeken (scherpgesteld op de rand)",
                a = format!("{:.0}", -c * 100.0)
            ),
        };
        format!("{tilt}; {curve}")
    }
}

/// Leg het model `FWHM = a + b·x + c·y + d·r²` door de sterren (`scale` = pixels van het
/// volle beeld per pixel van `stars`). `None` bij minder dan 40 sterren.
pub fn field_map(stars: &[Star], (w, h): (usize, usize), scale: f32) -> Option<FieldMap> {
    let usable: Vec<&Star> = stars.iter().filter(|s| s.fwhm > 0.0).collect();
    if usable.len() < 40 || w == 0 || h == 0 {
        return None;
    }
    // genormaliseerd: de halve diagonaal is 1, zodat r² in de hoeken 1 is
    let half = (w as f64).hypot(h as f64) / 2.0;
    let norm = |s: &Star| {
        (
            (s.x as f64 - w as f64 / 2.0) / half,
            (s.y as f64 - h as f64 / 2.0) / half,
        )
    };
    let mut keep = vec![true; usable.len()];
    let mut k = [0f64; 4];
    for _ in 0..2 {
        let mut m = vec![vec![0f64; 4]; 4];
        let mut r = vec![0f64; 4];
        for (s, _) in usable.iter().zip(&keep).filter(|(_, k)| **k) {
            let (x, y) = norm(s);
            let t = [1.0, x, y, x * x + y * y];
            for i in 0..4 {
                for j in 0..4 {
                    m[i][j] += t[i] * t[j];
                }
                r[i] += t[i] * s.fwhm as f64;
            }
        }
        let sol = crate::register::solve_n(m, r)?;
        k.copy_from_slice(&sol);
        let res: Vec<f64> = usable
            .iter()
            .map(|s| {
                let (x, y) = norm(s);
                s.fwhm as f64 - (k[0] + k[1] * x + k[2] * y + k[3] * (x * x + y * y))
            })
            .collect();
        let n = keep.iter().filter(|k| **k).count().max(1) as f64;
        let sd = (res
            .iter()
            .zip(&keep)
            .filter(|(_, k)| **k)
            .map(|(e, _)| e * e)
            .sum::<f64>()
            / n)
            .sqrt();
        for (kp, e) in keep.iter_mut().zip(&res) {
            *kp = e.abs() <= 3.0 * sd.max(1e-6);
        }
    }
    let centre = k[0];
    if centre <= 0.0 {
        return None;
    }
    // van rand tot rand langs de steilste richting: de helling maal de breedte van het veld
    // in die richting
    let slope = k[1].hypot(k[2]);
    let (ux, uy) = if slope > 0.0 {
        (k[1] / slope, k[2] / slope)
    } else {
        (1.0, 0.0)
    };
    let extent = ux.abs() * (w as f64 / half) + uy.abs() * (h as f64 / half);
    let mut cells = vec![];
    for gy in 0..GRID {
        for gx in 0..GRID {
            let v: Vec<f32> = usable
                .iter()
                .filter(|s| {
                    ((s.x as usize * GRID) / w).min(GRID - 1) == gx
                        && ((s.y as usize * GRID) / h).min(GRID - 1) == gy
                })
                .map(|s| s.fwhm * scale)
                .collect();
            cells.push((v.len() >= 3).then(|| crate::stats::median(&v)));
        }
    }
    Some(FieldMap {
        cells,
        centre: centre as f32 * scale,
        tilt: (slope * extent / centre) as f32,
        tilt_angle_deg: uy.atan2(ux).to_degrees() as f32,
        curvature: (k[3] / centre) as f32,
        stars: usable.len(),
    })
}

/// Zet een afgekeurde sub opzij in de map `afgekeurd` naast het bestand (of weer terug).
/// Geeft het nieuwe pad.
pub fn set_aside(path: &Path, aside: bool) -> std::io::Result<PathBuf> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default();
    let target = if aside {
        let d = dir.join(ASIDE);
        std::fs::create_dir_all(&d)?;
        d.join(name)
    } else {
        // uit `…/afgekeurd/` terug naar de map erboven
        dir.parent().unwrap_or(dir).join(name)
    };
    if target.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("{} bestaat al", target.display()),
        ));
    }
    std::fs::rename(path, &target)?;
    Ok(target)
}

/// Naam van de map voor afgekeurde subs.
pub const ASIDE: &str = "afgekeurd";

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(w: usize, h: usize, fwhm: impl Fn(f32, f32) -> f32, n: usize, sky: f32) -> Image {
        let mut img = Image::from_fn(w, h, 1, |x, y, _| {
            // vaste "ruis" zodat de achtergrond niet helemaal vlak is
            sky + 0.002 * (((x * 7919 + y * 104729) % 97) as f32 / 97.0 - 0.5)
        });
        for k in 0..n {
            let (x, y) = (
                20.0 + ((k * 1973) % (w - 40)) as f32 + 0.37,
                20.0 + ((k * 3571) % (h - 40)) as f32 + 0.61,
            );
            // wisselende helderheid: de detector slaat sterren op het hoogste niveau over
            // (verzadigd)
            let amp = 0.25 + 0.3 * ((k * 31) % 17) as f32 / 17.0;
            stars::add_gaussian(img.plane_mut(0), w, h, x, y, amp, fwhm(x, y));
        }
        img
    }

    fn measure_img(img: Image) -> Measure {
        let full = (img.width, img.height);
        measure_loaded(
            Path::new("x.fits"),
            &Loaded {
                image: img,
                scale: 1.0,
                full,
            },
        )
    }

    #[test]
    fn rules_reject_blurry_cloudy_and_bright_subs() {
        let good = Quality {
            stars: 400,
            fwhm: 3.0,
            eccentricity: 0.35,
            noise: 0.001,
            background: 0.05,
        };
        let q = [
            good,
            good,
            good,
            Quality { fwhm: 5.2, ..good },
            Quality {
                eccentricity: 0.75,
                ..good
            },
            Quality { stars: 90, ..good },
            Quality {
                background: 0.11,
                ..good
            },
        ];
        // standaard: alleen de wazige
        let d = judge(&q, &Rules::default());
        assert_eq!(d.iter().filter(|x| x.is_some()).count(), 1);
        assert!(d[3].as_ref().unwrap().contains("FWHM"));
        // streng: alle vier de slechte, om de juiste reden
        let s = judge(&q, &Rules::strict());
        assert!(s[..3].iter().all(Option::is_none));
        assert!(s[4].as_ref().unwrap().contains("eccentriciteit"));
        assert!(s[5].as_ref().unwrap().contains("sterren"));
        assert!(s[6].as_ref().unwrap().contains("achtergrond"));
        assert!(judge(&q, &Rules::NONE).iter().all(Option::is_none));
        // instellingen heen en terug
        let json = serde_json::to_value(Rules::strict()).unwrap();
        assert_eq!(
            serde_json::from_value::<Rules>(json).unwrap(),
            Rules::strict()
        );
    }

    #[test]
    fn measures_fwhm_and_finds_tilt_and_curvature() {
        let (w, h) = (900usize, 600usize);
        // vlak veld
        let flat = measure_img(frame(w, h, |_, _| 3.0, 300, 0.05));
        assert!(flat.quality.stars > 200, "{:?}", flat.quality);
        assert!((flat.quality.fwhm - 3.0).abs() < 0.3, "{:?}", flat.quality);
        assert!(flat.quality.eccentricity < 0.45);
        assert!((flat.quality.background - 0.05).abs() < 0.005);
        let f = flat.field.unwrap();
        assert!(f.tilt < 0.05 && f.curvature.abs() < 0.08, "{f:?}");
        assert_eq!(f.cells.len(), GRID * GRID);
        // tilt: rechts 30% groter dan links
        let tilted = measure_img(frame(
            w,
            h,
            |x, _| 3.0 * (0.85 + 0.3 * x / w as f32),
            300,
            0.05,
        ));
        let f = tilted.field.unwrap();
        assert!((f.tilt - 0.3).abs() < 0.08, "{f:?}");
        assert!(f.tilt_angle_deg.abs() < 20.0, "{f:?}");
        assert!(f.verdict().contains("tilt"));
        // kromming: hoeken 40% groter dan het midden
        let half = (w as f32).hypot(h as f32) / 2.0;
        let curved = measure_img(frame(
            w,
            h,
            |x, y| {
                let r = (x - w as f32 / 2.0).hypot(y - h as f32 / 2.0) / half;
                3.0 * (1.0 + 0.4 * r * r)
            },
            300,
            0.05,
        ));
        let f = curved.field.unwrap();
        assert!((f.curvature - 0.4).abs() < 0.12, "{f:?}");
        assert!(f.tilt < 0.08, "{f:?}");
        // te weinig sterren: geen kaart
        assert!(measure_img(frame(w, h, |_, _| 3.0, 12, 0.05))
            .field
            .is_none());
    }

    #[test]
    fn bayer_frames_become_superpixels_and_thumbnails_shrink() {
        let dir = tempfile::tempdir().unwrap();
        let (w, h) = (400usize, 300usize);
        let img = frame(w, h, |_, _| 4.0, 80, 0.05);
        let mut hdr = crate::fits::Header::default();
        hdr.set("BAYERPAT", "RGGB");
        let p = dir.path().join("light.fits");
        crate::fits::write(&p, &img, Some(&hdr)).unwrap();
        let l = load(&p).unwrap();
        assert_eq!(
            (l.image.width, l.image.height, l.image.channels),
            (200, 150, 3)
        );
        assert_eq!((l.scale, l.full), (2.0, (400, 300)));
        let m = measure_loaded(&p, &l);
        // FWHM terug in pixels van het volle beeld
        assert!((m.quality.fwhm - 4.0).abs() < 0.8, "{:?}", m.quality);
        let t = thumbnail(&l, 64);
        assert!(t.width <= 64 && t.width >= 40 && t.channels == 3);
        // opzij zetten en terug
        let aside = set_aside(&p, true).unwrap();
        assert!(aside.ends_with("afgekeurd/light.fits") && !p.exists());
        let back = set_aside(&aside, false).unwrap();
        assert_eq!(back, p);
        assert!(p.exists());
    }

    #[test]
    fn set_aside_moves_and_restores_and_the_scan_skips_the_folder() {
        let dir = std::env::temp_dir().join(format!("ng-subs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img = frame(64, 48, |_, _| 3.0, 4, 0.05);
        for name in ["a.fits", "b.fits"] {
            crate::fits::write(dir.join(name), &img, None).unwrap();
        }
        let aside = set_aside(&dir.join("b.fits"), true).unwrap();
        assert_eq!(aside, dir.join(ASIDE).join("b.fits"));
        assert!(aside.is_file() && !dir.join("b.fits").exists());
        // het stapelen ziet de opzij gezette sub niet meer
        let seen = crate::session::scan(&dir);
        assert_eq!(seen.len(), 1);
        assert!(seen[0].path.ends_with("a.fits"));
        let back = set_aside(&aside, false).unwrap();
        assert_eq!(back, dir.join("b.fits"));
        assert_eq!(crate::session::scan(&dir).len(), 2);
        // niets overschrijven
        crate::fits::write(dir.join(ASIDE).join("a.fits"), &img, None).unwrap();
        assert!(set_aside(&dir.join("a.fits"), true).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opposite_tilts_cancel_in_the_average() {
        let map = |angle: f32| FieldMap {
            cells: vec![Some(3.0); GRID * GRID],
            centre: 3.0,
            tilt: 0.2,
            tilt_angle_deg: angle,
            curvature: 0.1,
            stars: 100,
        };
        let (a, b) = (map(0.0), map(180.0));
        let avg = FieldMap::average(&[&a, &b]).unwrap();
        assert!(avg.tilt < 1e-4, "{}", avg.tilt);
        assert!((avg.curvature - 0.1).abs() < 1e-6);
        let same = FieldMap::average(&[&a, &a]).unwrap();
        assert!((same.tilt - 0.2).abs() < 1e-5 && same.tilt_angle_deg.abs() < 1e-3);
        assert!(FieldMap::average(&[]).is_none());
    }
}
