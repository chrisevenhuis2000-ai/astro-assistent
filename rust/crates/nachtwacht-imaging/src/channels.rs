//! Losse mono-masters samenvoegen: filters herkennen, op elkaar leggen, kanalen gelijktrekken
//! en combineren tot een kleurbeeld (RGB en LRGB).
//!
//! **Bronnen** (openbaar, algemene kennis van kleur en statistiek):
//! * *Filternamen*: het `FILTER`-sleutelwoord van de FITS-header zoals NINA, SGP en de
//!   ASCOM-filterwielen het schrijven (vrije tekst). De gangbare spellingen (L/Lum/Luminance,
//!   Ha/H-alpha/Hα, OIII/O3, SII/S2, met of zonder bandbreedte zoals "Ha 7nm") worden hier
//!   op één naam gebracht; eigen lijst.
//! * *Op elkaar leggen*: dezelfde stervierhoeken en affiene transformatie als bij het
//!   stapelen ([`crate::register`]), bicubisch bemonsterd ([`crate::compose::warp`]). Het
//!   gemeenschappelijke deel is een rechthoek binnen alle verschoven beelden.
//! * *Achtergrond en ruis*: mediaan en MAD (Rousseeuw & Croux 1993, zie [`crate::stats`]);
//!   ruis op de fijnste schaal zoals bij het stapelen ([`crate::stack::fine_noise`]).
//! * *Lineaire fit naar een referentiekanaal*: het algemene idee (een kanaal met een rechte
//!   lijn `ref ≈ a + b·kanaal` op de schaal en achtergrond van een ander brengen vóór het
//!   combineren) staat in openbare beschrijvingen van de mono-werkwijze. Omdat beide
//!   beelden ruis hebben, geeft gewone kleinste kwadraten een te kleine helling
//!   ("regression dilution"); hier daarom de regressie van W. E. Deming (*Statistical
//!   Adjustment of Data*, 1943) met de verhouding van de ruisvarianties `δ = σ_ref² / σ_k²`,
//!   met twee rondes 3σ-afwijzing op de residuen en zonder (bijna) verzadigde pixels.
//! * *LRGB*: helderheid uit L, kleur uit RGB in CIE 1976 L\*a\*b\* (CIE 15:2004), met de
//!   omrekening uit [`crate::narrowband`] (lineaire RGB, sRGB-primairen, D65). Kleurruis
//!   wordt verminderd door a\* en b\* te vervagen (Gauss): het oog ziet detail vooral in de
//!   helderheid, het klassieke argument voor LRGB.
//!
//! **Eigen keuzes:**
//! * Referentie voor het op elkaar leggen: L als die er is, anders Hα, anders het beeld met
//!   de meeste en scherpste sterren (aantal / FWHM², zoals bij het stapelen).
//! * Gemeenschappelijk deel: begin met het hele beeld en schuif steeds de rand met het
//!   grootste aandeel ongeldige pixels één pixel naar binnen, tot geen rand meer een
//!   ongeldige pixel raakt. Bij kleine verschuivingen en draaiingen is dat (bijna) de
//!   grootste rechthoek; nooit zit er een rand zonder gegevens in.
//! * RGB: elk kanaal eerst achtergrond en ruis gemeten; "achtergrond gelijk" schuift elk
//!   kanaal naar de achtergrond van de referentie; "lineaire fit" brengt ook de schaal gelijk
//!   (dat maakt het gemiddelde beeld bij benadering grijs: een kleurkalibratie hoort er
//!   daarna bij). Daarna de gewichten rond de gemeenschappelijke achtergrond, zodat een
//!   gewicht de achtergrond niet verkleurt.
//! * LRGB werkt op gestrekte gegevens. Ziet een invoer er lineair uit (heuristiek
//!   [`looks_linear`]: een heel donkere of heel smalle achtergrondpiek), dan wordt
//!   hij eerst automatisch gestrekt (L apart, RGB gekoppeld) en staat dat in de meldingen;
//!   met `stretch_linear = false` volgt een duidelijke fout.
//!   Chroma volgt standaard de nieuwe helderheid (`C·L*_nieuw / L*_oud`, begrensd 0,5..2),
//!   zodat een helderdere L de kleur niet uitwast.
//!
//! **Grenzen:** het op elkaar leggen gebruikt één affiene transformatie (geen veldvervorming);
//! filters met heel andere sterren (smalband met weinig sterren) kunnen te weinig koppelingen
//! geven, dan volgt een duidelijke fout. Een lineaire fit tussen kanalen met heel
//! verschillende nevelstructuur (bv. R en B bij een emissienevel) wordt vooral door de
//! achtergrond en sterren bepaald.

use crate::image::Image;
use crate::register::{register, Affine, RegisterOptions};
use crate::stars::{self, DetectOptions};
use crate::{compose, mask, narrowband, stats, stretch};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

/// Bron-plek voor het combineren (en de bekende filters).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Slot {
    L,
    R,
    G,
    B,
    Ha,
    Oiii,
    Sii,
}

impl Slot {
    pub const ALL: [Slot; 7] = [
        Slot::L,
        Slot::R,
        Slot::G,
        Slot::B,
        Slot::Ha,
        Slot::Oiii,
        Slot::Sii,
    ];

    /// Vaste naam (bestandsnamen, CLI, JSON): `L`, `R`, `G`, `B`, `Ha`, `OIII`, `SII`.
    pub fn key(self) -> &'static str {
        match self {
            Slot::L => "L",
            Slot::R => "R",
            Slot::G => "G",
            Slot::B => "B",
            Slot::Ha => "Ha",
            Slot::Oiii => "OIII",
            Slot::Sii => "SII",
        }
    }

    /// Naam op het scherm.
    pub fn label(self) -> &'static str {
        match self {
            Slot::Ha => "Hα",
            s => s.key(),
        }
    }

    pub fn index(self) -> usize {
        Slot::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    pub fn is_narrowband(self) -> bool {
        matches!(self, Slot::Ha | Slot::Oiii | Slot::Sii)
    }

    /// Uit een (genormaliseerde of ruwe) filternaam.
    pub fn from_filter(name: &str) -> Option<Slot> {
        let n = normalize_filter(name)?;
        Slot::ALL.into_iter().find(|s| s.key() == n)
    }

    /// Volgorde in lijsten: L, R, G, B, Hα, OIII, SII, daarna de rest.
    pub fn order(name: Option<&str>) -> usize {
        name.and_then(Slot::from_filter)
            .map(|s| s.index())
            .unwrap_or(Slot::ALL.len())
    }
}

/// De filternaam uit de header op één naam brengen: `L`, `R`, `G`, `B`, `Ha`, `OIII`, `SII`
/// voor de bekende filters, anders de naam zoals hij is (zonder spaties aan de randen).
/// Leeg, "none", "geen" of "no filter" = geen filter (`None`).
pub fn normalize_filter(raw: &str) -> Option<String> {
    let t = raw.trim().trim_matches('\'').trim();
    if t.is_empty() {
        return None;
    }
    // compact: kleine letters, zonder spaties, streepjes, haken en de bandbreedte ("7nm")
    let mut c: String = t
        .to_lowercase()
        .chars()
        .filter(|ch| !matches!(ch, ' ' | '-' | '_' | '[' | ']' | '(' | ')' | '.' | '/'))
        .collect();
    if let Some(p) = c.find("nm") {
        // "ha7nm", "oiii65nm": cijfers vóór "nm" (en "nm" zelf) weghalen
        let head = c[..p].trim_end_matches(|ch: char| ch.is_ascii_digit());
        if c[p + 2..].is_empty() && head.len() < p {
            c = head.to_string();
        }
    }
    let c = c.replace('α', "a");
    let known = match c.as_str() {
        "none" | "nofilter" | "geen" | "geenfilter" | "empty" | "leeg" => return None,
        "l" | "lum" | "luminance" | "luminantie" | "lumi" | "clear" => "L",
        "r" | "red" | "rood" => "R",
        "g" | "green" | "groen" => "G",
        "b" | "blue" | "blauw" => "B",
        "ha" | "halpha" | "h" | "hydrogenalpha" | "waterstofalfa" | "ha656" => "Ha",
        "oiii" | "o3" | "o" | "oxygen" | "oxygeniii" | "zuurstof" => "OIII",
        "sii" | "s2" | "s" | "sulfur" | "sulphur" | "zwavel" => "SII",
        _ => return Some(t.to_string()),
    };
    Some(known.to_string())
}

// ---------------------------------------------------------------- statistiek

/// Hemelachtergrond, ook als een nevel het grootste deel van het beeld vult. De gewone
/// mediaan ligt dan in de nevel, in elk kanaal anders, en geeft bij het gelijktrekken een
/// kleurzweem. Hier: alleen de onderste helft van de hemelverdeling gebruiken, want nevel en
/// sterren tellen alleen iets óp. Begin bij het 5e percentiel en zet herhaald
/// `m ← gemiddelde van [m − 3σ, m] + 0,7912·σ` (0,7912 = minus het gemiddelde van een
/// standaardnormale verdeling afgekapt op [−3, 0]), met σ de pixelruis op de fijnste schaal
/// ([`crate::stack::fine_noise`]). Voor zuivere hemel is de echte achtergrond het vaste punt.
/// Eigen keuze, geen standaardmethode; vraagt dat ruwweg 5 % van het beeld hemel is.
pub fn sky_level(p: &[f32], w: usize, h: usize) -> f32 {
    let all = stats::sample(p);
    if all.is_empty() {
        return 0.0;
    }
    let s = crate::stack::fine_noise(p, w, h);
    if s.is_nan() || s <= 0.0 {
        return stats::median(&all);
    }
    let mut sorted = all.clone();
    let k = sorted.len() / 20;
    let (_, q, _) = sorted.select_nth_unstable_by(k, |a, b| a.total_cmp(b));
    let mut m = *q as f64;
    let s64 = s as f64;
    for _ in 0..200 {
        let (lo, hi) = (m - 3.0 * s64, m);
        let (mut sum, mut n) = (0f64, 0usize);
        for v in &all {
            let v = *v as f64;
            if v >= lo && v <= hi {
                sum += v;
                n += 1;
            }
        }
        if n < 16 {
            break;
        }
        let m2 = sum / n as f64 + 0.7912 * s64;
        let done = (m2 - m).abs() <= 1e-3 * s64;
        m = m2;
        if done {
            break;
        }
    }
    m as f32
}

/// Achtergrond ([`sky_level`]) en ruis (σ op de fijnste schaal) van een vlak.
pub fn background_noise(p: &[f32], w: usize, h: usize) -> (f32, f32) {
    let bg = sky_level(p, w, h);
    let noise = crate::stack::fine_noise(p, w, h);
    (bg, noise.max(1e-7))
}

/// Uitkomst van [`linear_fit`]: `ref ≈ offset + slope·kanaal`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fit {
    pub offset: f32,
    pub slope: f32,
    /// Gebruikte pixels.
    pub used: usize,
}

/// Deming-regressie van `reference` op `target` (zie het hoofd van de module). `noise`
/// = (σ van target, σ van reference). Pixels boven `high` (verzadigd) of niet eindig tellen
/// niet mee; twee rondes 3σ-afwijzing op de residuen.
pub fn linear_fit(target: &[f32], reference: &[f32], noise: (f32, f32), high: f32) -> Fit {
    let step = target.len().div_ceil(1_000_000).max(1);
    let mut idx: Vec<usize> = (0..target.len())
        .step_by(step)
        .filter(|&i| {
            let (x, y) = (target[i], reference[i]);
            x.is_finite() && y.is_finite() && x < high && y < high
        })
        .collect();
    let delta = ((noise.1 * noise.1) / (noise.0 * noise.0).max(1e-20)) as f64;
    let mut fit = Fit {
        offset: 0.0,
        slope: 1.0,
        used: 0,
    };
    for round in 0..3 {
        if idx.len() < 16 {
            break;
        }
        let n = idx.len() as f64;
        let (mut mx, mut my) = (0f64, 0f64);
        for &i in &idx {
            mx += target[i] as f64;
            my += reference[i] as f64;
        }
        mx /= n;
        my /= n;
        let (mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64);
        for &i in &idx {
            let (dx, dy) = (target[i] as f64 - mx, reference[i] as f64 - my);
            sxx += dx * dx;
            syy += dy * dy;
            sxy += dx * dy;
        }
        let slope = if sxy.abs() < 1e-30 {
            1.0
        } else {
            let d = syy - delta * sxx;
            (d + (d * d + 4.0 * delta * sxy * sxy).sqrt()) / (2.0 * sxy)
        };
        fit = Fit {
            offset: (my - slope * mx) as f32,
            slope: slope as f32,
            used: idx.len(),
        };
        if round == 2 {
            break;
        }
        let res: Vec<f32> = idx
            .iter()
            .map(|&i| reference[i] - fit.offset - fit.slope * target[i])
            .collect();
        let s = stats::sigma_mad(&res).max(1e-9);
        idx = idx
            .into_iter()
            .zip(&res)
            .filter(|(_, r)| r.abs() <= 3.0 * s)
            .map(|(i, _)| i)
            .collect();
    }
    fit
}

// ---------------------------------------------------------------- op elkaar leggen

/// Rechthoek in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Crop {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// Een uitsnede van een beeld.
pub fn crop(img: &Image, c: &Crop) -> Image {
    Image::from_fn(c.width, c.height, img.channels, |x, y, ch| {
        img.get(c.x + x, c.y + y, ch)
    })
}

/// Hoe één beeld op de referentie gelegd is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AlignReport {
    /// Gekoppelde sterren (bij de referentie zelf: het aantal sterren).
    pub matched: usize,
    /// Restfout in px.
    pub rms: f64,
    /// Verschuiving van het beeldmidden (px), draaiing (°) en schaal.
    pub shift: (f64, f64),
    pub rotation: f64,
    pub scale: f64,
    pub reference: bool,
}

impl AlignReport {
    fn of(t: &Affine, matched: usize, rms: f64, (w, h): (usize, usize)) -> Self {
        let (cx, cy) = (w as f64 / 2.0, h as f64 / 2.0);
        let (x, y) = t.apply(cx, cy);
        Self {
            matched,
            rms,
            shift: (x - cx, y - cy),
            rotation: t.rotation_deg(),
            scale: t.scale(),
            reference: false,
        }
    }
}

/// Sterscore (aantal / FWHM²) en sterren van een beeld.
fn star_list(img: &Image) -> (Vec<stars::Star>, f32) {
    let lum = stars::luminance(img);
    let s = stars::detect(&lum, img.width, img.height, &DetectOptions::default());
    let score = s.len() as f32 / stars::median_fwhm(&s).max(0.5).powi(2);
    (s, score)
}

/// Sterscore van een beeld: aantal sterren / FWHM² (zoals bij het stapelen).
pub fn star_score(img: &Image) -> f32 {
    star_list(img).1
}

/// Referentie kiezen: L, anders Hα, anders de hoogste sterscore.
pub fn pick_reference(slots: &[Option<Slot>], scores: &[f32]) -> usize {
    for want in [Slot::L, Slot::Ha] {
        if let Some(i) = slots.iter().position(|s| *s == Some(want)) {
            return i;
        }
    }
    (0..scores.len())
        .max_by(|a, b| scores[*a].total_cmp(&scores[*b]))
        .unwrap_or(0)
}

/// Grootste rechthoek (zie het hoofd van de module) waarin alle pixels geldig zijn.
pub fn common_area(valid: &[bool], w: usize, h: usize) -> Option<Crop> {
    let (mut x0, mut y0, mut x1, mut y1) = (0usize, 0usize, w, h);
    loop {
        if x1 < x0 + 8 || y1 < y0 + 8 {
            return None;
        }
        let row = |y: usize| (x0..x1).filter(|&x| !valid[y * w + x]).count();
        let col = |x: usize| (y0..y1).filter(|&y| !valid[y * w + x]).count();
        let (bw, bh) = ((x1 - x0) as f32, (y1 - y0) as f32);
        let bad = [
            row(y0) as f32 / bw,
            row(y1 - 1) as f32 / bw,
            col(x0) as f32 / bh,
            col(x1 - 1) as f32 / bh,
        ];
        let (k, worst) = bad
            .iter()
            .enumerate()
            .fold((0, 0f32), |a, (i, v)| if *v > a.1 { (i, *v) } else { a });
        if worst <= 0.0 {
            break;
        }
        match k {
            0 => y0 += 1,
            1 => y1 -= 1,
            2 => x0 += 1,
            _ => x1 -= 1,
        }
    }
    Some(Crop {
        x: x0,
        y: y0,
        width: x1 - x0,
        height: y1 - y0,
    })
}

/// Leg alle beelden op `images[reference]` en snijd ze bij tot het gemeenschappelijke deel.
/// Geeft de beelden (zelfde volgorde), de uitsnede (in referentiecoördinaten) en per beeld
/// het verslag. Fout als een beeld niet uit te lijnen is.
pub fn align_images(
    images: &[&Image],
    reference: usize,
) -> Result<(Vec<Image>, Crop, Vec<AlignReport>), String> {
    let r = images
        .get(reference)
        .ok_or_else(|| tr!("geen referentiebeeld").to_string())?;
    let (w, h) = (r.width, r.height);
    let (ref_stars, _) = star_list(r);
    if ref_stars.len() < 6 {
        return Err(tr!("te weinig sterren in het referentiebeeld om op te leggen").into());
    }
    let mut out = vec![];
    let mut reps = vec![];
    for (i, img) in images.iter().enumerate() {
        if i == reference {
            out.push((*img).clone());
            let mut rep = AlignReport::of(&Affine::IDENTITY, ref_stars.len(), 0.0, (w, h));
            rep.reference = true;
            reps.push(rep);
            continue;
        }
        let (s, _) = star_list(img);
        // minstens 8 koppelingen en een kwart van de kleinste sterrenlijst (tegen een toevallige
        // oplossing met weinig sterren, bv. 180° gedraaid in een regelmatig veld)
        let need = 8.max(ref_stars.len().min(s.len()).min(160) / 4);
        let reg = register(&ref_stars, &s, &RegisterOptions::default())
            .filter(|r| r.matched >= need)
            .ok_or_else(|| {
                tr!(
                    "beeld {a} is niet op de referentie te leggen (te weinig gemeenschappelijke sterren)",
                    a = i + 1
                )
            })?;
        out.push(compose::warp(img, &reg.transform, w, h));
        reps.push(AlignReport::of(
            &reg.transform,
            reg.matched,
            reg.rms,
            (w, h),
        ));
    }
    let n = w * h;
    let valid: Vec<bool> = (0..n)
        .map(|i| {
            out.iter()
                .all(|im| (0..im.channels).all(|c| im.data[c * n + i].is_finite()))
        })
        .collect();
    let c = common_area(&valid, w, h)
        .ok_or_else(|| tr!("de beelden overlappen te weinig").to_string())?;
    let mut cropped: Vec<Image> = out.iter().map(|im| crop(im, &c)).collect();
    for im in &mut cropped {
        for v in &mut im.data {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }
    Ok((cropped, c, reps))
}

/// Verkleinen naar `w`×`h` met een vakgemiddelde (elk doelpixel het gemiddelde van de
/// bronpixels die erin vallen; vergroten = dichtstbijzijnde).
pub fn resize(img: &Image, w: usize, h: usize) -> Image {
    let (sw, sh) = (img.width, img.height);
    let mut out = Image::new(w, h, img.channels);
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            let y0 = y * sh / h;
            let y1 = ((y + 1) * sh / h).max(y0 + 1).min(sh);
            for x in 0..w {
                let x0 = x * sw / w;
                let x1 = ((x + 1) * sw / w).max(x0 + 1).min(sw);
                let mut s = 0f32;
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        s += src[yy * sw + xx];
                    }
                }
                dst[y * w + x] = s / ((y1 - y0) * (x1 - x0)) as f32;
            }
        }
    }
    out
}

/// Beeld naar één vlak: mono blijft, kleur wordt het gemiddelde van de kanalen.
pub fn to_mono(img: &Image) -> Image {
    if img.channels == 1 {
        return img.clone();
    }
    let n = img.plane_len();
    let mut out = Image::new(img.width, img.height, 1);
    crate::par::chunks_mut(&mut out.data, crate::par::CHUNK, |i0, part| {
        for (k, o) in part.iter_mut().enumerate() {
            let i = i0 + k;
            *o = (0..img.channels).map(|c| img.data[c * n + i]).sum::<f32>() / img.channels as f32;
        }
    });
    out
}

// ---------------------------------------------------------------- bronnen

/// De bronnen voor het combineren, per plek (allemaal mono, even groot en op elkaar).
#[derive(Debug, Clone, Default)]
pub struct Sources {
    pub images: [Option<Image>; 7],
}

impl Sources {
    pub fn get(&self, s: Slot) -> Option<&Image> {
        self.images[s.index()].as_ref()
    }

    /// Een bron zetten; een kleurbeeld wordt mono (gemiddelde van de kanalen).
    pub fn set(&mut self, s: Slot, img: Image) {
        self.images[s.index()] = Some(to_mono(&img));
    }

    pub fn present(&self) -> Vec<Slot> {
        Slot::ALL
            .into_iter()
            .filter(|s| self.get(*s).is_some())
            .collect()
    }

    /// Formaat van de bronnen; fout als ze niet even groot zijn.
    pub fn size(&self) -> Result<(usize, usize), String> {
        let mut size: Option<(Slot, usize, usize)> = None;
        for s in self.present() {
            let im = self.get(s).expect("aanwezig");
            match size {
                None => size = Some((s, im.width, im.height)),
                Some((s0, w, h)) if (w, h) != (im.width, im.height) => {
                    return Err(tr!(
                        "{a} ({b}) en {c} ({d}) zijn niet even groot: eerst op elkaar leggen",
                        a = s0.label(),
                        b = format!("{w}×{h}"),
                        c = s.label(),
                        d = format!("{}×{}", im.width, im.height)
                    ))
                }
                _ => {}
            }
        }
        size.map(|s| (s.1, s.2))
            .ok_or_else(|| tr!("geen bronnen").to_string())
    }

    /// Controle bij even grote bronnen: hoe ver (px, grootste verplaatsing over de hoeken)
    /// ligt elke bron van de eerste af? Even groot betekent niet op elkaar: twee masters die
    /// elk op hun eigen referentieframe gestapeld zijn, zijn even groot maar verschoven.
    /// `None` als de sterren niet te koppelen zijn.
    pub fn misalignment(&self) -> Vec<(Slot, Option<f64>)> {
        let present = self.present();
        let Some(first) = present.first().and_then(|s| self.get(*s)) else {
            return vec![];
        };
        let (rs, _) = star_list(first);
        let (w, h) = (first.width as f64, first.height as f64);
        present[1..]
            .iter()
            .map(|s| {
                let img = self.get(*s).expect("aanwezig");
                let (ts, _) = star_list(img);
                let need = 8.max(rs.len().min(ts.len()).min(160) / 4);
                let d = register(&rs, &ts, &RegisterOptions::default())
                    .filter(|r| r.matched >= need)
                    .map(|r| {
                        [(0.0, 0.0), (w, 0.0), (0.0, h), (w, h)]
                            .iter()
                            .map(|&(x, y)| {
                                let (u, v) = r.transform.apply(x, y);
                                ((u - x).powi(2) + (v - y).powi(2)).sqrt()
                            })
                            .fold(0.0, f64::max)
                    });
                (*s, d)
            })
            .collect()
    }

    /// Alle bronnen op de referentie (L, anders Hα, anders de beste) leggen en bijsnijden.
    pub fn align(&mut self) -> Result<(Crop, Vec<(Slot, AlignReport)>), String> {
        let present = self.present();
        if present.is_empty() {
            return Err(tr!("geen bronnen").into());
        }
        let imgs: Vec<&Image> = present
            .iter()
            .map(|s| self.get(*s).expect("aanwezig"))
            .collect();
        let scores: Vec<f32> = imgs.iter().map(|im| star_list(im).1).collect();
        let slots: Vec<Option<Slot>> = present.iter().map(|s| Some(*s)).collect();
        let r = pick_reference(&slots, &scores);
        let (out, c, reps) = align_images(&imgs, r)?;
        for (s, im) in present.iter().zip(out) {
            self.images[s.index()] = Some(im);
        }
        Ok((c, present.into_iter().zip(reps).collect()))
    }
}

// ---------------------------------------------------------------- RGB

/// Hoe de kanalen gelijkgetrokken worden vóór het combineren.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Equalize {
    /// Niets: de kanalen zoals ze zijn.
    Uit,
    /// Alleen de achtergrond gelijk (verschuiven).
    #[default]
    Achtergrond,
    /// Achtergrond én schaal: lineaire fit naar het referentiekanaal.
    LineaireFit,
}

impl Equalize {
    pub fn label(self) -> &'static str {
        match self {
            Equalize::Uit => tr!("uit"),
            Equalize::Achtergrond => tr!("achtergrond gelijk"),
            Equalize::LineaireFit => tr!("lineaire fit"),
        }
    }
}

/// Instellingen voor [`combine_rgb`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RgbOptions {
    /// Gewicht per kanaal (R, G, B), 0..3, standaard 1.
    pub weights: [f32; 3],
    pub equalize: Equalize,
    /// Referentiekanaal voor achtergrond en fit: 0 = R, 1 = G (standaard), 2 = B.
    pub reference: usize,
}

impl Default for RgbOptions {
    fn default() -> Self {
        Self {
            weights: [1.0; 3],
            equalize: Equalize::Achtergrond,
            reference: 1,
        }
    }
}

/// Wat [`combine_rgb`] gemeten en gedaan heeft.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbReport {
    /// Achtergrond en ruis per kanaal vóór het gelijktrekken.
    pub background: [f32; 3],
    pub noise: [f32; 3],
    /// Toegepaste lineaire transformatie per kanaal (`a + b·kanaal`).
    pub fits: [Fit; 3],
    /// Gemeenschappelijke achtergrond na afloop.
    pub common_background: f32,
}

/// Drie lineaire mono-masters (even groot, op elkaar) tot een lineair RGB-beeld.
pub fn combine_rgb(
    r: &Image,
    g: &Image,
    b: &Image,
    o: &RgbOptions,
) -> Result<(Image, RgbReport), String> {
    let chans = [to_mono(r), to_mono(g), to_mono(b)];
    let (w, h) = (chans[0].width, chans[0].height);
    if chans.iter().any(|c| (c.width, c.height) != (w, h)) {
        return Err(tr!("R, G en B zijn niet even groot: eerst op elkaar leggen").into());
    }
    let rf = o.reference.min(2);
    let bn: Vec<(f32, f32)> = chans
        .iter()
        .map(|c| background_noise(&c.data, w, h))
        .collect();
    let mut fits = [Fit {
        offset: 0.0,
        slope: 1.0,
        used: 0,
    }; 3];
    for k in 0..3 {
        fits[k] = match o.equalize {
            Equalize::Uit => fits[k],
            Equalize::Achtergrond => Fit {
                offset: bn[rf].0 - bn[k].0,
                slope: 1.0,
                used: w * h,
            },
            Equalize::LineaireFit if k == rf => fits[k],
            Equalize::LineaireFit => {
                linear_fit(&chans[k].data, &chans[rf].data, (bn[k].1, bn[rf].1), 0.95)
            }
        };
    }
    let common = match o.equalize {
        Equalize::Uit => (0..3).map(|k| o.weights[k].max(0.0) * bn[k].0).sum::<f32>() / 3.0,
        _ => bn[rf].0,
    };
    let mut out = Image::new(w, h, 3);
    for k in 0..3 {
        let f = fits[k];
        let wt = o.weights[k].max(0.0);
        let bgk = f.offset + f.slope * bn[k].0;
        for (d, v) in out.plane_mut(k).iter_mut().zip(&chans[k].data) {
            let x = f.offset + f.slope * v;
            // gewicht rond de eigen achtergrond, daarna naar de gemeenschappelijke
            *d = if o.equalize == Equalize::Uit {
                wt * x
            } else {
                common + wt * (x - bgk)
            };
        }
    }
    Ok((
        out,
        RgbReport {
            background: [bn[0].0, bn[1].0, bn[2].0],
            noise: [bn[0].1, bn[1].1, bn[2].1],
            fits,
            common_background: common,
        },
    ))
}

// ---------------------------------------------------------------- LRGB

/// Ziet dit beeld er lineair uit? Heuristiek: de mediaan van de helderheid ligt onder 0,04
/// (achtergrond afgetrokken), of de spreiding van de achtergrond (MAD-σ) is kleiner dan 6 %
/// van de mediaan (een smalle piek; een stretch rekt de schaduwen en daarmee de ruis op).
pub fn looks_linear(img: &Image) -> bool {
    let lum = stars::luminance(img);
    let (med, mad) = stats::median_mad(&lum);
    let sigma = 1.4826 * mad;
    // donker (achtergrond afgetrokken) of een smalle piek: lineair
    med < 0.04 || sigma < 0.06 * med
}

/// Instellingen voor [`lrgb`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LrgbOptions {
    /// Aandeel van L in de helderheid: 0 = alleen RGB, 1 = alleen L (standaard).
    pub lum_weight: f32,
    /// Kleurverzadiging 0..2 (1 = zoals RGB).
    pub saturation: f32,
    /// Kleurruis verminderen 0..1 (0 = uit): vervaging van a* en b* met σ = 0,5 + 4·sterkte px.
    pub chroma_noise: f32,
    /// Chroma meeschalen met de nieuwe helderheid.
    pub chroma_follows_l: bool,
    /// Lineaire invoer eerst automatisch strekken (anders weigeren).
    pub stretch_linear: bool,
}

impl Default for LrgbOptions {
    fn default() -> Self {
        Self {
            lum_weight: 1.0,
            saturation: 1.0,
            chroma_noise: 0.3,
            chroma_follows_l: true,
            stretch_linear: true,
        }
    }
}

/// Uitkomst van [`lrgb`].
#[derive(Debug, Clone)]
pub struct LrgbResult {
    pub image: Image,
    pub notes: Vec<String>,
}

fn stretched_copy(img: &Image, linked: bool) -> Image {
    let mut x = img.clone();
    let hi = x.data.iter().fold(0f32, |a, b| a.max(*b));
    if hi > 1.0 {
        for v in &mut x.data {
            *v /= hi;
        }
    }
    stretch::auto_stretch(&mut x, linked, 0.2);
    x
}

/// Helderheid uit `l`, kleur uit `rgb` (gestrekt, even groot, op elkaar).
pub fn lrgb(l: &Image, rgb: &Image, o: &LrgbOptions) -> Result<LrgbResult, String> {
    if rgb.channels != 3 {
        return Err(tr!("LRGB vraagt een RGB-beeld voor de kleur").into());
    }
    if (l.width, l.height) != (rgb.width, rgb.height) {
        return Err(tr!("L en RGB zijn niet even groot: eerst op elkaar leggen").into());
    }
    let mut notes = vec![];
    let mut lum = to_mono(l);
    let mut col = rgb.clone();
    if looks_linear(&lum) {
        if !o.stretch_linear {
            return Err(
                tr!("L lijkt lineair: LRGB werkt op gestrekte beelden; eerst strekken").into(),
            );
        }
        lum = stretched_copy(&lum, true);
        notes.push(tr!("L was lineair: eerst automatisch gestrekt").to_string());
    }
    if looks_linear(&col) {
        if !o.stretch_linear {
            return Err(
                tr!("RGB lijkt lineair: LRGB werkt op gestrekte beelden; eerst strekken").into(),
            );
        }
        col = stretched_copy(&col, true);
        notes.push(tr!("RGB was lineair: eerst automatisch gestrekt (gekoppeld)").to_string());
    }
    let (w, h) = (l.width, l.height);
    let n = w * h;
    let mut lab_l = vec![0f32; n];
    let mut lab_a = vec![0f32; n];
    let mut lab_b = vec![0f32; n];
    for i in 0..n {
        let c = narrowband::rgb_to_lab([
            col.data[i].clamp(0.0, 1.0),
            col.data[n + i].clamp(0.0, 1.0),
            col.data[2 * n + i].clamp(0.0, 1.0),
        ]);
        lab_l[i] = c[0];
        lab_a[i] = c[1];
        lab_b[i] = c[2];
    }
    if o.chroma_noise > 0.0 {
        let s = 0.5 + 4.0 * o.chroma_noise.clamp(0.0, 1.0);
        lab_a = mask::gaussian_blur(&lab_a, w, h, s);
        lab_b = mask::gaussian_blur(&lab_b, w, h, s);
    }
    let wl = o.lum_weight.clamp(0.0, 1.0);
    let sat = o.saturation.clamp(0.0, 3.0);
    let mut out = Image::new(w, h, 3);
    for i in 0..n {
        // L als helderheid Y (0..1) naar L*
        let y = lum.data[i].clamp(0.0, 1.0);
        let l_new = narrowband::rgb_to_lab([y, y, y])[0];
        let l_mix = (1.0 - wl) * lab_l[i] + wl * l_new;
        let mut k = sat;
        if o.chroma_follows_l && lab_l[i] > 1.0 {
            k *= (l_mix / lab_l[i]).clamp(0.5, 2.0);
        }
        let rgb2 = narrowband::lab_to_rgb([l_mix, lab_a[i] * k, lab_b[i] * k]);
        for (c, v) in rgb2.iter().enumerate() {
            out.data[c * n + i] = v.clamp(0.0, 1.0);
        }
    }
    Ok(LrgbResult { image: out, notes })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    #[test]
    fn filter_names_are_normalised() {
        let cases = [
            ("L", Some("L")),
            ("Lum", Some("L")),
            ("Luminance", Some("L")),
            (" luminance ", Some("L")),
            ("R", Some("R")),
            ("Red", Some("R")),
            ("G", Some("G")),
            ("Blue", Some("B")),
            ("Ha", Some("Ha")),
            ("H-alpha", Some("Ha")),
            ("Hα", Some("Ha")),
            ("H_Alpha", Some("Ha")),
            ("Ha 7nm", Some("Ha")),
            ("Ha3nm", Some("Ha")),
            ("OIII", Some("OIII")),
            ("O3", Some("OIII")),
            ("[O III]", Some("OIII")),
            ("OIII 6.5nm", Some("OIII")),
            ("SII", Some("SII")),
            ("S2", Some("SII")),
            ("S-II", Some("SII")),
            ("", None),
            ("  ", None),
            ("None", None),
            ("No Filter", None),
            ("L-eXtreme", Some("L-eXtreme")),
            ("UV/IR Cut", Some("UV/IR Cut")),
        ];
        for (raw, want) in cases {
            assert_eq!(normalize_filter(raw).as_deref(), want, "{raw:?}");
        }
        assert_eq!(Slot::from_filter("h-alpha"), Some(Slot::Ha));
        assert_eq!(Slot::from_filter("L-eXtreme"), None);
        assert!(Slot::order(Some("L")) < Slot::order(Some("Ha")));
        assert!(Slot::order(Some("SII")) < Slot::order(Some("L-eXtreme")));
    }

    #[test]
    fn deming_fit_recovers_scale_and_offset() {
        let (w, h) = (200, 150);
        let n = w * h;
        // referentie: achtergrond + gladde structuur + ruis; doel = (ref − 0,1)/2 + eigen ruis
        let truth: Vec<f32> = (0..n)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                0.1 + 0.3 * (-((x - 100.0).powi(2) + (y - 75.0).powi(2)) / 2000.0).exp()
            })
            .collect();
        let refp: Vec<f32> = (0..n).map(|i| truth[i] + 0.004 * gauss(i, 1)).collect();
        let tgt: Vec<f32> = (0..n)
            .map(|i| (truth[i] - 0.1) * 0.5 + 0.02 + 0.004 * gauss(i, 2))
            .collect();
        let nr = crate::stack::fine_noise(&refp, w, h);
        let nt = crate::stack::fine_noise(&tgt, w, h);
        let f = linear_fit(&tgt, &refp, (nt, nr), 0.95);
        // ref = 0.1 + 2·(tgt − 0.02) = 0.06 + 2·tgt
        assert!((f.slope - 2.0).abs() < 0.03, "{f:?}");
        assert!((f.offset - 0.06).abs() < 0.004, "{f:?}");
        // gewone kleinste kwadraten zou hier merkbaar te laag uitkomen (δ = 1 als referentie)
        let ols = {
            let mx = tgt.iter().sum::<f32>() / n as f32;
            let my = refp.iter().sum::<f32>() / n as f32;
            let sxy: f32 = (0..n).map(|i| (tgt[i] - mx) * (refp[i] - my)).sum();
            let sxx: f32 = (0..n).map(|i| (tgt[i] - mx).powi(2)).sum();
            sxy / sxx
        };
        assert!(ols < f.slope - 0.01, "OLS {ols} vs Deming {}", f.slope);
    }

    /// Een kleurscène (vlakke kleurvakken + sterren) en drie kanalen met eigen gain, sokkel
    /// en ruis. Geeft (waarheid, R, G, B, gains).
    pub(crate) fn colour_scene(w: usize, h: usize) -> (Image, [Image; 3], [f32; 3]) {
        let gains = [0.6f32, 1.0, 1.4];
        let offsets = [0.05f32, 0.08, 0.03];
        let patches: [[f32; 3]; 4] = [
            [0.20, 0.05, 0.03], // rood (Hα-achtig)
            [0.03, 0.12, 0.15], // blauwgroen (OIII)
            [0.06, 0.07, 0.18], // blauw (reflectie)
            [0.10, 0.10, 0.10], // grijs
        ];
        // vier ronde vakken (straal w/10) op een lege achtergrond
        let truth = Image::from_fn(w, h, 3, |x, y, c| {
            let q = (x * 2 / w) + 2 * (y * 2 / h);
            let (cx, cy) = ((x * 2 / w) * w / 2 + w / 4, (y * 2 / h) * h / 2 + h / 4);
            let d2 = (x as f32 - cx as f32).powi(2) + (y as f32 - cy as f32).powi(2);
            if d2 < (w as f32 / 10.0).powi(2) {
                patches[q][c]
            } else {
                0.0
            }
        });
        let mut chans: Vec<Image> = (0..3)
            .map(|c| {
                let mut p: Vec<f32> = (0..w * h)
                    .map(|i| offsets[c] + gains[c] * truth.data[c * w * h + i])
                    .collect();
                for k in 0..30 {
                    let (sx, sy) = (
                        8.0 + ((k * 37) % (w - 16)) as f32,
                        8.0 + ((k * 53) % (h - 16)) as f32,
                    );
                    add_gaussian(&mut p, w, h, sx, sy, gains[c] * 0.3, 2.5);
                }
                for (i, v) in p.iter_mut().enumerate() {
                    *v += 0.002 * gauss(i, 30 + c as u64);
                }
                Image {
                    width: w,
                    height: h,
                    channels: 1,
                    data: p,
                }
            })
            .collect();
        let b = chans.pop().unwrap();
        let g = chans.pop().unwrap();
        let r = chans.pop().unwrap();
        (truth, [r, g, b], gains)
    }

    fn patch_mean(img: &Image, c: usize, x0: usize, y0: usize, s: usize) -> f32 {
        let mut v = 0.0;
        for y in y0..y0 + s {
            for x in x0..x0 + s {
                v += img.get(x, y, c);
            }
        }
        v / (s * s) as f32
    }

    #[test]
    fn rgb_combination_recovers_colour_and_equalises_background() {
        let (w, h) = (160, 120);
        let (truth, [r, g, b], gains) = colour_scene(w, h);
        let o = RgbOptions {
            weights: [1.0 / gains[0], 1.0 / gains[1], 1.0 / gains[2]],
            ..Default::default()
        };
        let (img, rep) = combine_rgb(&r, &g, &b, &o).unwrap();
        // achtergrond van alle kanalen gelijk (binnen de ruis)
        let bgs: Vec<f32> = (0..3).map(|c| stats::median(img.plane(c))).collect();
        assert!(
            (bgs[0] - bgs[1]).abs() < 0.002 && (bgs[2] - bgs[1]).abs() < 0.002,
            "{bgs:?} {rep:?}"
        );
        // kleur van elk vak: chromaticiteit r/(r+g+b) binnen 0,02
        let mut worst = 0f32;
        for (qx, qy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (x0, y0) = (qx * w / 2 + w / 4 - 5, qy * h / 2 + h / 4 - 5);
            let got: Vec<f32> = (0..3)
                .map(|c| patch_mean(&img, c, x0, y0, 10) - bgs[c])
                .collect();
            let want: Vec<f32> = (0..3).map(|c| patch_mean(&truth, c, x0, y0, 10)).collect();
            let (sg, sw) = (got.iter().sum::<f32>(), want.iter().sum::<f32>());
            for c in 0..3 {
                worst = worst.max((got[c] / sg - want[c] / sw).abs());
            }
        }
        assert!(worst < 0.02, "kleurfout {worst}");
        // zonder gelijktrekken blijven de sokkels verschillen
        let off = RgbOptions {
            equalize: Equalize::Uit,
            ..o
        };
        let (raw, _) = combine_rgb(&r, &g, &b, &off).unwrap();
        let d = (stats::median(raw.plane(2)) - stats::median(raw.plane(1))).abs();
        assert!(d > 0.02, "{d}");
    }

    #[test]
    fn linear_fit_option_matches_channel_scales() {
        let (w, h) = (160, 120);
        let (_, [r, g, _], _) = colour_scene(w, h);
        // B = 2,5 × G + 0,04: na de fit moet B ≈ G
        let b = Image::from_fn(w, h, 1, |x, y, _| 0.04 + 2.5 * g.get(x, y, 0));
        let o = RgbOptions {
            equalize: Equalize::LineaireFit,
            ..Default::default()
        };
        let (img, rep) = combine_rgb(&r, &g, &b, &o).unwrap();
        assert!((rep.fits[2].slope - 0.4).abs() < 0.01, "{:?}", rep.fits[2]);
        let diff: f32 = (0..w * h)
            .map(|i| (img.data[2 * w * h + i] - img.data[w * h + i]).abs())
            .sum::<f32>()
            / (w * h) as f32;
        assert!(diff < 0.002, "{diff}");
    }

    #[test]
    fn size_mismatch_and_missing_sources_are_errors() {
        let a = Image::new(10, 10, 1);
        let b = Image::new(12, 10, 1);
        assert!(combine_rgb(&a, &a, &b, &RgbOptions::default()).is_err());
        let mut s = Sources::default();
        assert!(s.size().is_err());
        s.set(Slot::Ha, a.clone());
        s.set(Slot::Oiii, b);
        let e = s.size().unwrap_err();
        assert!(e.contains("Hα") && e.contains("OIII"), "{e}");
        assert!(lrgb(&a, &a, &LrgbOptions::default()).is_err());
        // JSON heen en terug
        let o = RgbOptions {
            weights: [0.8, 1.0, 1.3],
            equalize: Equalize::LineaireFit,
            reference: 0,
        };
        let j = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<RgbOptions>(&j).unwrap(), o);
        let lo = LrgbOptions {
            chroma_noise: 0.4,
            ..Default::default()
        };
        let j = serde_json::to_string(&lo).unwrap();
        assert_eq!(serde_json::from_str::<LrgbOptions>(&j).unwrap(), lo);
    }

    /// Sterrenveld met bekende posities; `shift`/`rot` verplaatsen het (rond het midden).
    pub(crate) fn star_field(
        w: usize,
        h: usize,
        shift: (f32, f32),
        rot_deg: f32,
        amp: f32,
        seed: u64,
    ) -> Image {
        let mut p = vec![0.05f32; w * h];
        let (c, s) = (rot_deg.to_radians().cos(), rot_deg.to_radians().sin());
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        for k in 0..80usize {
            // willekeurig maar vast (geen rooster: dat is symmetrisch en misleidt het koppelen)
            let x = 6.0 + (w - 12) as f32 * (0.5 + 0.5 * gauss(k, 11).clamp(-1.7, 1.7) / 1.7);
            let y = 6.0 + (h - 12) as f32 * (0.5 + 0.5 * gauss(k, 12).clamp(-1.7, 1.7) / 1.7);
            let a = amp * (0.15 + 0.85 * (0.5 + 0.5 * gauss(k, 13).clamp(-1.7, 1.7) / 1.7));
            let (dx, dy) = (x - cx, y - cy);
            let (xr, yr) = (
                cx + c * dx - s * dy + shift.0,
                cy + s * dx + c * dy + shift.1,
            );
            add_gaussian(&mut p, w, h, xr, yr, a, 2.6);
        }
        for (i, v) in p.iter_mut().enumerate() {
            *v += 0.0015 * gauss(i, seed);
        }
        Image {
            width: w,
            height: h,
            channels: 1,
            data: p,
        }
    }

    #[test]
    fn sources_are_aligned_and_cropped() {
        let (w, h) = (240, 180);
        let mut s = Sources::default();
        s.set(Slot::Ha, star_field(w, h, (0.0, 0.0), 0.0, 0.5, 1));
        s.set(Slot::Oiii, star_field(w, h, (3.4, -2.7), 0.0, 0.3, 2));
        s.set(Slot::Sii, star_field(w, h, (-4.2, 1.6), 0.6, 0.25, 3));
        // even groot, maar niet op elkaar: de controle ziet het
        let mis = s.misalignment();
        let d_o = mis.iter().find(|m| m.0 == Slot::Oiii).unwrap().1.unwrap();
        assert!((d_o - 4.35).abs() < 0.15, "OIII {d_o} px");
        assert!(mis.iter().all(|m| m.1.unwrap() > 3.0), "{mis:?}");
        let (c, reps) = s.align().unwrap();
        assert!(reps.iter().any(|r| r.0 == Slot::Ha && r.1.reference));
        let o = reps.iter().find(|r| r.0 == Slot::Oiii).unwrap().1;
        assert!(
            (o.shift.0 - 3.4).abs() < 0.1 && (o.shift.1 + 2.7).abs() < 0.1,
            "{o:?}"
        );
        assert!(c.width < w && c.height < h && c.width > w - 20, "{c:?}");
        // na het leggen zitten de sterren op dezelfde plek: verschil van genormaliseerde
        // beelden klein vergeleken met vóór
        let ha = s.get(Slot::Ha).unwrap();
        let sii = s.get(Slot::Sii).unwrap();
        let (ss, _) = star_list(ha);
        let (st, _) = star_list(sii);
        let mut d = vec![];
        for a in ss.iter().take(30) {
            if let Some(b) = st.iter().min_by(|p, q| {
                let dp = (p.x - a.x).powi(2) + (p.y - a.y).powi(2);
                let dq = (q.x - a.x).powi(2) + (q.y - a.y).powi(2);
                dp.total_cmp(&dq)
            }) {
                d.push(((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt());
            }
        }
        let med = stats::median(&d);
        assert!(med < 0.15, "mediane afstand {med} px ({d:?})");
        assert!(s.size().is_ok());
        // na het leggen: hooguit een tiende pixel
        assert!(
            s.misalignment().iter().all(|m| m.1.unwrap() < 0.1),
            "{:?}",
            s.misalignment()
        );
    }

    #[test]
    fn sky_level_ignores_a_large_nebula() {
        // hemel 0.05 met ruis 0.002; (a) een vlakke nevel over ruim de helft van het beeld,
        // (b) een brede nevel (σ 35 px) die het grootste deel van het beeld vult
        let (w, h) = (200usize, 150usize);
        let make = |f: &dyn Fn(f32, f32) -> f32| -> Vec<f32> {
            (0..w * h)
                .map(|i| {
                    let (x, y) = ((i % w) as f32 - 100.0, (i / w) as f32 - 75.0);
                    0.05 + f(x, y) + 0.002 * gauss(i, 5)
                })
                .collect()
        };
        let step = make(&|x, y| {
            if x * x + y * y < 70.0 * 70.0 {
                0.03
            } else {
                0.0
            }
        });
        let broad = make(&|x, y| 0.03 * (-(x * x + y * y) / (2.0 * 35.0 * 35.0)).exp());
        for (name, p) in [("vlak", step), ("breed", broad)] {
            let med = stats::median(&p) - 0.05;
            let sky = sky_level(&p, w, h) - 0.05;
            assert!(med > 0.004, "{name}: gewone mediaan +{med} zit in de nevel");
            // (b) heeft ook in de hoeken nog wat nevel; de mediaan zit er 4× verder naast
            assert!(
                sky.abs() < 0.0015 && sky.abs() < 0.3 * med,
                "{name}: hemel +{sky}, mediaan +{med}"
            );
        }
    }

    #[test]
    fn common_area_is_inside_valid_region() {
        let (w, h) = (100, 80);
        // geldig: een gedraaide rechthoek
        let valid: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 50.0, (i / w) as f32 - 40.0);
                let (xr, yr) = (0.996 * x + 0.087 * y, -0.087 * x + 0.996 * y);
                xr.abs() < 46.0 && yr.abs() < 36.0
            })
            .collect();
        let c = common_area(&valid, w, h).unwrap();
        for y in c.y..c.y + c.height {
            for x in c.x..c.x + c.width {
                assert!(valid[y * w + x]);
            }
        }
        assert!(c.width * c.height > 60 * 50, "{c:?}");
    }

    #[test]
    fn lrgb_takes_detail_from_l_and_colour_from_rgb() {
        let (w, h) = (128, 96);
        // gestrekte scène: kleurvakken met fijn detail (streepjes) in de helderheid
        let detail = |x: usize, y: usize| 0.25 + 0.2 * (((x / 2) + (y / 3)) % 2) as f32;
        let colours = [[0.9f32, 0.35, 0.3], [0.3, 0.55, 0.9]];
        let truth = Image::from_fn(w, h, 3, |x, y, c| {
            colours[(x * 2 / w).min(1)][c] * detail(x, y) * 1.6
        });
        let l = Image::from_fn(w, h, 1, |x, y, _| {
            let n = w * h;
            let i = y * w + x;
            (truth.data[i] + truth.data[n + i] + truth.data[2 * n + i]) / 3.0
        });
        // RGB: vaag (detail weg) en met kleurruis
        let mut rgb = truth.clone();
        for c in 0..3 {
            let p = mask::gaussian_blur(truth.plane(c), w, h, 3.0);
            let q: Vec<f32> = p
                .iter()
                .enumerate()
                .map(|(i, v)| v + 0.03 * gauss(i, 70 + c as u64))
                .collect();
            rgb.plane_mut(c).copy_from_slice(&q);
        }
        let o = LrgbOptions {
            chroma_noise: 0.5,
            stretch_linear: false,
            ..Default::default()
        };
        let r = lrgb(&l, &rgb, &o).unwrap();
        // scherpte: gradiëntenergie van de helderheid
        let sharp = |img: &Image| {
            let lum = stars::luminance(img);
            let mut e = 0f32;
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let i = y * w + x;
                    e += (lum[i + 1] - lum[i - 1]).powi(2) + (lum[i + w] - lum[i - w]).powi(2);
                }
            }
            e
        };
        let (s_out, s_rgb, s_l) = (sharp(&r.image), sharp(&rgb), sharp(&l));
        assert!(s_out > 0.6 * s_l, "uit {s_out} L {s_l}");
        assert!(s_out > 1.5 * s_rgb, "uit {s_out} RGB {s_rgb}");
        // tint per vak: hoek in a*b* binnen 8° van de waarheid
        for (qx, col) in [(16usize, 0usize), (90, 1)] {
            let mut a = [0f32; 2];
            let mut t = [0f32; 2];
            for y in 20..76 {
                for x in qx..qx + 20 {
                    let px = |im: &Image| [im.get(x, y, 0), im.get(x, y, 1), im.get(x, y, 2)];
                    let lo = narrowband::rgb_to_lab(px(&r.image));
                    let lt = narrowband::rgb_to_lab(px(&truth));
                    a[0] += lo[1];
                    a[1] += lo[2];
                    t[0] += lt[1];
                    t[1] += lt[2];
                }
            }
            let ha = a[1].atan2(a[0]).to_degrees();
            let ht = t[1].atan2(t[0]).to_degrees();
            let d = (ha - ht + 540.0).rem_euclid(360.0) - 180.0;
            assert!(d.abs() < 8.0, "vak {col}: tint {ha} vs {ht}");
        }
    }

    #[test]
    fn lrgb_on_linear_input_stretches_or_refuses() {
        let (w, h) = (200, 150);
        let l = star_field(w, h, (0.0, 0.0), 0.0, 0.3, 5);
        let mut rgb = Image::new(w, h, 3);
        for c in 0..3 {
            rgb.plane_mut(c).copy_from_slice(&l.data);
        }
        assert!(looks_linear(&l));
        let r = lrgb(&l, &rgb, &LrgbOptions::default()).unwrap();
        assert_eq!(r.notes.len(), 2, "{:?}", r.notes);
        assert!(stats::median(r.image.plane(1)) > 0.1);
        let refuse = LrgbOptions {
            stretch_linear: false,
            ..Default::default()
        };
        assert!(lrgb(&l, &rgb, &refuse).is_err());
    }
}
