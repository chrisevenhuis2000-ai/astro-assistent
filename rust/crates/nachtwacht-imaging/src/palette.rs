//! Smalbandpaletten: Hα, OIII en SII (mono of uit een dualbandopname) tot een kleurbeeld,
//! met balans per bron, groen/magenta-correctie en natuurlijke sterkleuren.
//!
//! **Bronnen** (openbaar, algemene kennis):
//! * *Paletten*: de "Hubble-palet"-toewijzing SHO (R = SII, G = Hα, B = OIII) zoals die bij
//!   de publieksbeelden van de Hubble-ruimtetelescoop gangbaar is (o.a. *Pillars of
//!   Creation*, J. Hester & P. Scowen, 1995) en de varianten HOO, HSO en OSH, die in de
//!   amateurliteratuur algemeen beschreven worden als permutaties van dezelfde drie lijnen.
//!   HOO: R = Hα, G = B = OIII (OIII komt dan als blauwgroen/cyaan, dicht bij zijn echte
//!   kleur van 496/501 nm).
//! * *Vrije formules*: per uitvoerkanaal een gewogen som `a·Hα + b·OIII + c·SII` (drie
//!   schuiven per kanaal). Een volledige formuletaal is er niet.
//! * *Groen/magenta*: tintselectief in CIE 1976 L\*a\*b\* / LCh(ab) (CIE 15:2004):
//!   chroma `C = √(a*² + b*²)`, tint `h = atan2(b*, a*)`. Groen ligt rond h ≈ 136° (zuiver
//!   sRGB-groen), magenta rond h ≈ 328°; omrekening met [`crate::narrowband`] (lineaire RGB,
//!   D65).
//! * *Sterren apart*: [`crate::starless`] per bron (zie de grenzen daar).
//!
//! **Eigen keuzes:**
//! * *Balans per bron* (zodat zwak OIII en SII niet verdrinken in Hα): per bron de
//!   achtergrond (mediaan) eraf, ruis σ (fijnste schaal, [`crate::stack::fine_noise`]), en een signaalniveau `S` = het 95e percentiel
//!   van de pixels die meer dan 3σ boven de achtergrond liggen, **zonder sterren** (cirkels
//!   met straal `max(4, 3·FWHM)` rond de gevonden sterren; het 95e en niet het 99e
//!   percentiel, zodat sterranden die buiten de cirkels vallen het niveau niet bepalen). `Signaal` deelt elke bron door
//!   zijn `S`: de helderste nevel van elke bron komt rond 1, wat de bron ook aan flux heeft
//!   (lineair; de stretch volgt in Bewerken). `Stretch` rekt daarna elke bron apart met de
//!   automatische MTF-stretch naar een achtergrond van 0,15 (uitkomst niet lineair). `Uit`
//!   trekt alleen de achtergrond af en deelt alle bronnen door hetzelfde getal (de grootste
//!   `S`), zodat de onderlinge verhouding blijft. Daarna het gewicht per bron.
//! * Uitkomst: `sokkel + Σ` per kanaal, met sokkel `0,02 + 5·σ` (σ de grootste ruis van een
//!   gebruikte bron na het op schaal brengen), zodat een latere stretch een zwartpunt vindt
//!   en de ruis van een opgehaalde zwakke bron niet op 0 wordt afgekapt; daarna negatief op 0
//!   en alles gedeeld door het maximum als iets boven 1 komt (lineair blijft lineair; sterren
//!   in een sterk opgehaalde bron bepalen dan het maximum, de stretch in Bewerken haalt de
//!   nevel weer op).
//! * *Groen/magenta*: venster `cos²(π/2 · Δh / 50°)` rond de tint; `C' = C·(1 − sterkte·venster)`.
//!   "Groen naar goud" draait groene tinten met maximaal 50° naar geel/oranje (h ≈ 86°): de
//!   bekende goudtinten van SHO-beelden.
//! * *Natuurlijke sterren*: elke bron wordt gesplitst in nevel en sterren; de nevels gaan
//!   door het palet, de sterren worden één helderheidslaag (het gemiddelde van de sterlagen
//!   op de schaal van de sterkste bron, maal `hoeveelheid`). Kleur: uit een RGB-master als
//!   die er is (de kleurverhouding `c_k = rgb_k / gemiddelde(rgb)` van zijn eigen sterlaag,
//!   begrensd 0,2..3, met verzadiging), anders wit. Lineair opgeteld, bij `Stretch` met
//!   screen.
//!
//! **Grenzen:** de dynamische "Foraxx"-mengformules zijn niet opgenomen: de precieze
//! gepubliceerde formule kon niet met zekerheid worden nagegaan. Sterren die de
//! sterverwijdering mist (heel zwak, op een filament, diffractiespikes) houden de paletkleur;
//! halo's kunnen een rand in paletkleur houden. De RGB-master moet op dezelfde referentie
//! liggen als de smalbandmasters (anders komen de kleuren naast de sterren). Bij een
//! dualbandopname hebben de sterren al de kleur van het filter (groen/rood), dus zonder
//! RGB-opname worden ze wit.

use crate::image::Image;
use crate::starless::{self, BlendMode, StarlessOptions};
use crate::stars::{self, DetectOptions};
use crate::{narrowband, stretch};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

/// Smalbandbronnen in deze volgorde: Hα, OIII, SII.
pub const SOURCES: [&str; 3] = ["Hα", "OIII", "SII"];

/// Paletkeuze. De matrix staat per uitvoerkanaal (R, G, B) als `[Hα, OIII, SII]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Palette {
    /// Hubble: R = SII, G = Hα, B = OIII.
    #[default]
    Sho,
    /// R = Hα, G = B = OIII.
    Hoo,
    /// R = Hα, G = SII, B = OIII.
    Hso,
    /// R = OIII, G = SII, B = Hα.
    Osh,
    /// Vrije gewogen sommen (de matrix in de opties).
    Eigen,
}

impl Palette {
    pub const ALL: [Palette; 5] = [
        Palette::Sho,
        Palette::Hoo,
        Palette::Hso,
        Palette::Osh,
        Palette::Eigen,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Palette::Sho => "sho",
            Palette::Hoo => "hoo",
            Palette::Hso => "hso",
            Palette::Osh => "osh",
            Palette::Eigen => "eigen",
        }
    }

    pub fn from_key(k: &str) -> Option<Self> {
        let k = k.trim().to_lowercase();
        Palette::ALL.into_iter().find(|p| p.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Palette::Sho => "SHO (Hubble)",
            Palette::Hoo => "HOO",
            Palette::Hso => "HSO",
            Palette::Osh => "OSH",
            Palette::Eigen => tr!("Eigen formule"),
        }
    }

    /// Vaste matrix van een palet (`None` voor `Eigen`).
    pub fn matrix(self) -> Option<[[f32; 3]; 3]> {
        Some(match self {
            Palette::Sho => [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            Palette::Hoo => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
            Palette::Hso => [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
            Palette::Osh => [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]],
            Palette::Eigen => return None,
        })
    }
}

/// Hoe de bronnen onderling in balans gebracht worden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Balance {
    /// Alleen achtergrond eraf, alle bronnen door hetzelfde getal.
    Uit,
    /// Elke bron door zijn eigen signaalniveau (lineair).
    #[default]
    Signaal,
    /// Als `Signaal`, daarna elke bron apart gestrekt (niet lineair).
    Stretch,
}

impl Balance {
    pub fn label(self) -> &'static str {
        match self {
            Balance::Uit => tr!("uit"),
            Balance::Signaal => tr!("signaal gelijk (lineair)"),
            Balance::Stretch => tr!("elke bron apart strekken"),
        }
    }
}

/// Tintcorrecties na het palet.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HueOptions {
    /// Groen minder verzadigd, 0..1.
    pub green: f32,
    /// Groen naar goud draaien, 0..1 (1 = 50°).
    pub gold: f32,
    /// Magenta minder verzadigd, 0..1.
    pub magenta: f32,
}

impl Default for HueOptions {
    fn default() -> Self {
        Self {
            green: 0.0,
            gold: 0.0,
            magenta: 0.0,
        }
    }
}

/// Natuurlijke sterkleuren.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StarColours {
    pub enabled: bool,
    /// Helderheid van de teruggezette sterren, 0..2.
    pub amount: f32,
    /// Verzadiging van de RGB-sterkleur, 0..2 (0 = wit).
    pub saturation: f32,
    /// Detectiedrempel van de sterverwijdering (σ).
    pub threshold: f32,
    /// Voetafdruk × deze factor.
    pub growth: f32,
}

impl Default for StarColours {
    fn default() -> Self {
        Self {
            enabled: false,
            amount: 1.0,
            saturation: 1.0,
            threshold: 5.0,
            growth: 1.15,
        }
    }
}

/// Alle instellingen voor [`combine`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaletteOptions {
    pub palette: Palette,
    /// Matrix voor [`Palette::Eigen`]: per kanaal (R, G, B) de gewichten van `[Hα, OIII, SII]`
    /// (−1..3).
    pub matrix: [[f32; 3]; 3],
    pub balance: Balance,
    /// Gewicht per bron (Hα, OIII, SII), 0..4.
    pub weights: [f32; 3],
    pub hue: HueOptions,
    pub stars: StarColours,
}

impl Default for PaletteOptions {
    fn default() -> Self {
        Self {
            palette: Palette::Sho,
            matrix: Palette::Sho.matrix().expect("vast"),
            balance: Balance::Signaal,
            weights: [1.0; 3],
            hue: HueOptions::default(),
            stars: StarColours::default(),
        }
    }
}

impl PaletteOptions {
    /// Met een vast palet (de matrix wordt erbij gezet).
    pub fn with_palette(p: Palette) -> Self {
        let mut o = Self {
            palette: p,
            ..Default::default()
        };
        if let Some(m) = p.matrix() {
            o.matrix = m;
        }
        o
    }

    /// De matrix die echt gebruikt wordt.
    pub fn effective_matrix(&self) -> [[f32; 3]; 3] {
        self.palette.matrix().unwrap_or(self.matrix)
    }
}

/// Wat er per bron gemeten is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceLevel {
    pub background: f32,
    pub noise: f32,
    /// Signaalniveau boven de achtergrond (95e percentiel zonder sterren).
    pub signal: f32,
}

/// Uitkomst van [`combine`].
#[derive(Debug, Clone)]
pub struct PaletteResult {
    pub image: Image,
    /// `false` bij [`Balance::Stretch`].
    pub linear: bool,
    pub levels: [Option<SourceLevel>; 3],
    /// Verwijderde sterren per bron (natuurlijke sterkleuren).
    pub stars_removed: usize,
    pub notes: Vec<String>,
}

/// Sterrenmasker: cirkels met straal `max(4, 3·FWHM)` rond de gevonden sterren.
fn star_mask(p: &[f32], w: usize, h: usize) -> Vec<bool> {
    let s = stars::detect(p, w, h, &DetectOptions::default());
    let mut m = vec![false; w * h];
    for st in &s {
        let r = (3.0 * st.fwhm).max(4.0);
        let (x0, x1) = (
            (st.x - r).floor().max(0.0) as usize,
            (st.x + r).ceil() as usize,
        );
        let (y0, y1) = (
            (st.y - r).floor().max(0.0) as usize,
            (st.y + r).ceil() as usize,
        );
        for y in y0..=y1.min(h - 1) {
            for x in x0..=x1.min(w - 1) {
                if (x as f32 - st.x).powi(2) + (y as f32 - st.y).powi(2) <= r * r {
                    m[y * w + x] = true;
                }
            }
        }
    }
    m
}

/// Achtergrond, ruis en signaalniveau van één bron.
pub fn measure(p: &[f32], w: usize, h: usize) -> SourceLevel {
    let bg = crate::channels::sky_level(p, w, h);
    let noise = crate::stack::fine_noise(p, w, h).max(1e-7);
    let mask = star_mask(p, w, h);
    let mut sig: Vec<f32> = p
        .iter()
        .zip(&mask)
        .filter(|(v, m)| !**m && v.is_finite() && **v - bg > 3.0 * noise)
        .map(|(v, _)| v - bg)
        .collect();
    let signal = if sig.len() >= 20 {
        // het element op die rang (zelfde als na volledig sorteren, maar in lineaire tijd)
        let k = ((sig.len() as f32 * 0.95) as usize).min(sig.len() - 1);
        *sig.select_nth_unstable_by(k, f32::total_cmp).1
    } else {
        // geen nevel: dan de ruis als maat (een lege bron wordt niet opgeblazen)
        10.0 * noise
    };
    SourceLevel {
        background: bg,
        noise,
        signal: signal.max(3.0 * noise),
    }
}

/// Bronnen op schaal brengen volgens de balans. `levels` per bron; `starless` geeft de
/// bronnen waarop gemeten wordt (zonder sterren als die apart gaan).
fn normalise(
    src: &[Option<Image>; 3],
    levels: &[Option<SourceLevel>; 3],
    o: &PaletteOptions,
) -> [Option<Vec<f32>>; 3] {
    let common = levels
        .iter()
        .flatten()
        .map(|l| l.signal)
        .fold(0f32, f32::max)
        .max(1e-9);
    let mut out: [Option<Vec<f32>>; 3] = [None, None, None];
    for k in 0..3 {
        let (Some(img), Some(l)) = (&src[k], levels[k]) else {
            continue;
        };
        let scale = match o.balance {
            Balance::Uit => common,
            _ => l.signal,
        };
        let wt = o.weights[k].clamp(0.0, 4.0);
        let mut v: Vec<f32> = crate::par::map_slice(&img.data, |x| (x - l.background) / scale);
        if o.balance == Balance::Stretch {
            // eigen MTF: de nevel (≈ 1) blijft hoog, de achtergrond naar 0,15
            let mut p: Vec<f32> = v.iter().map(|x| (x * 0.5 + 0.02).clamp(0.0, 1.0)).collect();
            let s = stretch::auto_stf(&p, -2.8, 0.15);
            stretch::apply_stf(&mut p, s);
            v = p;
        }
        crate::par::for_each_mut(&mut v, |x| *x *= wt);
        out[k] = Some(v);
    }
    out
}

/// Tint en chroma in LCh(ab) per pixel aanpassen (zie het hoofd van de module).
#[allow(clippy::needless_range_loop)]
pub fn adjust_hues(img: &mut Image, o: &HueOptions) {
    if img.channels < 3 || (o.green <= 0.0 && o.gold <= 0.0 && o.magenta <= 0.0) {
        return;
    }
    const GREEN: f32 = 136.0;
    const MAGENTA: f32 = 328.0;
    const WIDTH: f32 = 50.0;
    let win = |h: f32, c: f32| {
        let d = (h - c + 540.0).rem_euclid(360.0) - 180.0;
        if d.abs() >= WIDTH {
            0.0
        } else {
            (std::f32::consts::FRAC_PI_2 * d / WIDTH).cos().powi(2)
        }
    };
    let n = img.plane_len();
    let (r, rest) = img.data.split_at_mut(n);
    let (g, b) = rest.split_at_mut(n);
    let bands: Vec<_> = r
        .chunks_mut(crate::par::CHUNK)
        .zip(g.chunks_mut(crate::par::CHUNK))
        .zip(b.chunks_mut(crate::par::CHUNK))
        .collect();
    crate::par::for_each_owned(bands, |_, ((r, g), b)| {
        for i in 0..r.len() {
            let rgb = [r[i], g[i], b[i]];
            let lab = narrowband::rgb_to_lab(rgb);
            let c = lab[1].hypot(lab[2]);
            if c < 1e-4 {
                continue;
            }
            let mut h = lab[2].atan2(lab[1]).to_degrees();
            let wg = win(h, GREEN);
            let wm = win(h, MAGENTA);
            let mut c2 = c * (1.0 - o.green.clamp(0.0, 1.0) * wg);
            c2 *= 1.0 - o.magenta.clamp(0.0, 1.0) * wm;
            h -= o.gold.clamp(0.0, 1.0) * wg * WIDTH;
            let (s, co) = h.to_radians().sin_cos();
            let back = narrowband::lab_to_rgb([lab[0], c2 * co, c2 * s]);
            r[i] = back[0].max(0.0);
            g[i] = back[1].max(0.0);
            b[i] = back[2].max(0.0);
        }
    });
}

/// Smalbandbronnen (Hα, OIII, SII; even groot, op elkaar, lineair) met een palet
/// combineren. `rgb` (optioneel, op dezelfde referentie) geeft de sterkleuren.
#[allow(clippy::needless_range_loop)]
pub fn combine(
    ha: Option<&Image>,
    oiii: Option<&Image>,
    sii: Option<&Image>,
    rgb: Option<&Image>,
    o: &PaletteOptions,
) -> Result<PaletteResult, String> {
    let src_in = [ha, oiii, sii];
    let m = o.effective_matrix();
    // welke bronnen zijn nodig?
    for k in 0..3 {
        let needed = (0..3).any(|c| m[c][k].abs() > 1e-6);
        if needed && src_in[k].is_none() {
            return Err(tr!(
                "{a} heeft {b} nodig: kies een bestand of zet het gewicht op 0",
                a = o.palette.label(),
                b = SOURCES[k]
            ));
        }
    }
    let first = src_in
        .iter()
        .flatten()
        .next()
        .ok_or_else(|| tr!("geen smalbandbronnen").to_string())?;
    let (w, h) = (first.width, first.height);
    for (k, s) in src_in.iter().enumerate() {
        if let Some(s) = s {
            if (s.width, s.height) != (w, h) {
                return Err(tr!(
                    "{a} is niet even groot als de andere bronnen: eerst op elkaar leggen",
                    a = SOURCES[k]
                ));
            }
        }
    }
    if let Some(r) = rgb {
        if (r.width, r.height) != (w, h) {
            return Err(tr!("de RGB-master is niet even groot: eerst op elkaar leggen").into());
        }
    }
    let mono: [Option<Image>; 3] = src_in.map(|s| s.map(crate::channels::to_mono));
    let mut notes = vec![];
    // sterren apart
    let mut star_layers: [Option<Image>; 3] = [None, None, None];
    let mut nebula = mono.clone();
    let mut removed = 0usize;
    if o.stars.enabled {
        let so = StarlessOptions {
            threshold: o.stars.threshold,
            growth: o.stars.growth,
            linear: true,
            ..Default::default()
        };
        for k in 0..3 {
            if let Some(img) = &mono[k] {
                let sep = starless::separate(img, &so);
                removed += sep.count;
                nebula[k] = Some(sep.starless);
                star_layers[k] = Some(sep.stars);
            }
        }
    }
    let measured = crate::par::map(3, w * h * 3, |k| {
        nebula[k]
            .as_ref()
            .map(|img| measure(&img.data, img.width, img.height))
    });
    let levels: [Option<SourceLevel>; 3] = [measured[0], measured[1], measured[2]];
    let norm = normalise(&nebula, &levels, o);
    let n = w * h;
    let pedestal = if o.balance == Balance::Stretch {
        0.0
    } else {
        let common = levels
            .iter()
            .flatten()
            .map(|l| l.signal)
            .fold(0f32, f32::max)
            .max(1e-9);
        let worst = (0..3)
            .filter_map(|k| {
                let l = levels[k]?;
                let used: f32 = (0..3).map(|c| m[c][k].abs()).sum();
                let scale = if o.balance == Balance::Uit {
                    common
                } else {
                    l.signal
                };
                (used > 0.0).then(|| used * o.weights[k].clamp(0.0, 4.0) * l.noise / scale)
            })
            .fold(0f32, f32::max);
        0.02 + 5.0 * worst
    };
    let mut out = Image::new(w, h, 3);
    for c in 0..3 {
        let dst = out.plane_mut(c);
        // per pixel: sokkel + Σ coef·bron (bronnen in vaste volgorde), dan ≥ 0
        let terms: Vec<(&Vec<f32>, f32)> = (0..3)
            .filter_map(|k| match (&norm[k], m[c][k]) {
                (Some(src), coef) if coef != 0.0 => Some((src, coef)),
                _ => None,
            })
            .collect();
        crate::par::chunks_mut(dst, crate::par::CHUNK, |i0, part| {
            for (j, d) in part.iter_mut().enumerate() {
                let mut v = pedestal;
                for (src, coef) in &terms {
                    v += coef * src[i0 + j];
                }
                *d = v.max(0.0);
            }
        });
    }
    adjust_hues(&mut out, &o.hue);
    let linear = o.balance != Balance::Stretch;
    if o.stars.enabled {
        // één helderheidslaag op de schaal van de sterkste bron
        let ref_signal = levels
            .iter()
            .flatten()
            .map(|l| l.signal)
            .fold(0f32, f32::max)
            .max(1e-9);
        let layers: Vec<&Image> = star_layers.iter().flatten().collect();
        let mut lum = vec![0f32; n];
        for l in &layers {
            for (d, v) in lum.iter_mut().zip(&l.data) {
                *d += v.max(0.0) / layers.len() as f32;
            }
        }
        let amount = o.stars.amount.clamp(0.0, 2.0);
        for v in &mut lum {
            *v = *v / ref_signal * amount;
        }
        // sterkleur uit de sterlaag van de RGB-master, licht vervaagd (σ = 1 px) zodat de
        // verhouding in de flanken niet door de ruis gaat zwemmen; onder 3σ van de ruis: wit
        let tint: Option<(Image, f32)> = rgb.map(|r| {
            let rgb3 = if r.channels >= 3 {
                r.clone()
            } else {
                Image::from_fn(w, h, 3, |x, y, _| r.get(x, y, 0))
            };
            let mut st = starless::separate(
                &rgb3,
                &StarlessOptions {
                    threshold: o.stars.threshold,
                    growth: o.stars.growth,
                    linear: true,
                    ..Default::default()
                },
            )
            .stars;
            for c in 0..3 {
                let b = crate::mask::gaussian_blur(st.plane(c), w, h, 1.0);
                st.plane_mut(c).copy_from_slice(&b);
            }
            let noise = (0..3)
                .map(|c| crate::stack::fine_noise(rgb3.plane(c), w, h))
                .sum::<f32>()
                / 3.0;
            (st, noise)
        });
        if tint.is_none() {
            notes.push(tr!("geen RGB-master: sterren wit").to_string());
        }
        let sat = o.stars.saturation.clamp(0.0, 2.0);
        let mut stars_img = Image::new(w, h, 3);
        for i in 0..n {
            let mut col = [1f32; 3];
            if let Some((t, noise)) = &tint {
                let v = [t.data[i], t.data[n + i], t.data[2 * n + i]].map(|x| x.max(0.0));
                let mean = (v[0] + v[1] + v[2]) / 3.0;
                if mean > 3.0 * noise {
                    col = v.map(|x| (1.0 + sat * (x / mean - 1.0)).clamp(0.2, 3.0));
                }
            }
            for c in 0..3 {
                stars_img.data[c * n + i] = lum[i] * col[c];
            }
        }
        if linear {
            for (d, s) in out.data.iter_mut().zip(&stars_img.data) {
                *d += s;
            }
        } else {
            out = starless::recombine(&out, &stars_img, 1.0, BlendMode::Screen);
        }
    }
    // alleen terugschalen als iets boven 1 komt (maximum: volgorde maakt niet uit)
    let hi = crate::par::map_ranges(out.data.len(), crate::par::CHUNK, |r| {
        out.data[r].iter().fold(0f32, |a, b| a.max(*b))
    })
    .into_iter()
    .fold(0f32, f32::max);
    if hi > 1.0 {
        crate::par::for_each_mut(&mut out.data, |v| *v /= hi);
    }
    Ok(PaletteResult {
        image: out,
        linear,
        levels,
        stars_removed: removed,
        notes,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};
    #[allow(unused_imports)]
    use crate::stats;

    /// Drie emissiegebieden: links alleen Hα, midden Hα + SII, rechts OIII (zwak: 5 % van
    /// Hα), met sterren in alle bronnen. Geeft Hα, OIII, SII en de middens van de gebieden.
    pub(crate) fn emission_scene(w: usize, h: usize) -> ([Image; 3], [(usize, usize); 3]) {
        let centres = [(w / 6, h / 2), (w / 2, h / 2), (5 * w / 6, h / 2)];
        let blob = |x: usize, y: usize, k: usize| {
            let (cx, cy) = centres[k];
            let d2 = (x as f32 - cx as f32).powi(2) + (y as f32 - cy as f32).powi(2);
            (-d2 / (2.0 * (w as f32 / 14.0).powi(2))).exp()
        };
        let amps: [[f32; 3]; 3] = [
            // gebied:  links, midden, rechts
            [0.40, 0.30, 0.0], // Hα
            [0.0, 0.0, 0.02],  // OIII (zwak)
            [0.0, 0.25, 0.0],  // SII
        ];
        let star_amp = [0.30f32, 0.20, 0.15];
        let mut out: Vec<Image> = vec![];
        for s in 0..3 {
            let mut p: Vec<f32> = (0..w * h)
                .map(|i| {
                    let (x, y) = (i % w, i / w);
                    0.05 + (0..3).map(|k| amps[s][k] * blob(x, y, k)).sum::<f32>()
                        + 0.0015 * gauss(i, 400 + s as u64)
                })
                .collect();
            for k in 0..40usize {
                let x = 5.0 + ((k * 7919 + 3) % (w - 10)) as f32;
                let y = 5.0 + ((k * 104_729 + 11) % (h - 10)) as f32;
                add_gaussian(
                    &mut p,
                    w,
                    h,
                    x,
                    y,
                    star_amp[s] * (0.3 + (k % 5) as f32 / 5.0),
                    2.5,
                );
            }
            out.push(Image {
                width: w,
                height: h,
                channels: 1,
                data: p,
            });
        }
        let sii = out.pop().unwrap();
        let oiii = out.pop().unwrap();
        let ha = out.pop().unwrap();
        ([ha, oiii, sii], centres)
    }

    fn px(img: &Image, (x, y): (usize, usize)) -> [f32; 3] {
        // gemiddelde over 5×5
        let mut v = [0f32; 3];
        for yy in y - 2..=y + 2 {
            for xx in x - 2..=x + 2 {
                for (c, vc) in v.iter_mut().enumerate() {
                    *vc += img.get(xx, yy, c) / 25.0;
                }
            }
        }
        v
    }

    fn hue(rgb: [f32; 3], bg: [f32; 3]) -> f32 {
        let d = [rgb[0] - bg[0], rgb[1] - bg[1], rgb[2] - bg[2]].map(|x| x.max(0.0));
        crate::mask::hue_sat(d[0], d[1], d[2]).0
    }

    #[test]
    fn sho_and_hoo_map_emission_to_expected_hues() {
        let (w, h) = (240, 120);
        let ([ha, oiii, sii], c) = emission_scene(w, h);
        let r = combine(
            Some(&ha),
            Some(&oiii),
            Some(&sii),
            None,
            &PaletteOptions::default(),
        )
        .unwrap();
        assert!(r.linear);
        let bg = px(&r.image, (w / 2, 6));
        // SHO: Hα alleen → groen (≈120°), Hα+SII → geel/oranje (30..75°), OIII → blauw (≈240°)
        let h0 = hue(px(&r.image, c[0]), bg);
        let h1 = hue(px(&r.image, c[1]), bg);
        let h2 = hue(px(&r.image, c[2]), bg);
        assert!((h0 - 120.0).abs() < 15.0, "Hα {h0}");
        assert!((30.0..=80.0).contains(&h1), "Hα+SII {h1}");
        assert!((h2 - 240.0).abs() < 15.0, "OIII {h2}");
        // HOO: Hα → rood (≈0°), OIII → cyaan (≈180°)
        let r = combine(
            Some(&ha),
            Some(&oiii),
            None,
            None,
            &PaletteOptions::with_palette(Palette::Hoo),
        )
        .unwrap();
        let bg = px(&r.image, (w / 2, 6));
        let h0 = hue(px(&r.image, c[0]), bg);
        let h2 = hue(px(&r.image, c[2]), bg);
        assert!(!(15.0..=345.0).contains(&h0), "HOO Hα {h0}");
        assert!((h2 - 180.0).abs() < 15.0, "HOO OIII {h2}");
        // SHO zonder SII: fout die zegt wat er mist
        let e = combine(
            Some(&ha),
            Some(&oiii),
            None,
            None,
            &PaletteOptions::default(),
        )
        .unwrap_err();
        assert!(e.contains("SII"), "{e}");
        // eigen formule: R = 0,5·Hα + 0,5·SII
        let mut o = PaletteOptions::with_palette(Palette::Eigen);
        o.matrix = [[0.5, 0.0, 0.5], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let r = combine(Some(&ha), Some(&oiii), Some(&sii), None, &o).unwrap();
        let bg = px(&r.image, (w / 2, 6));
        let v = px(&r.image, c[0]);
        let (red, green) = (v[0] - bg[0], v[1] - bg[1]);
        assert!(red > 0.02 && green.abs() < 0.1 * red, "{v:?} {bg:?}");
    }

    #[test]
    fn weak_oiii_stays_visible_after_balancing() {
        let (w, h) = (240, 120);
        let ([ha, oiii, sii], c) = emission_scene(w, h);
        let run = |b: Balance| {
            let mut o = PaletteOptions::with_palette(Palette::Hoo);
            o.balance = b;
            let r = combine(Some(&ha), Some(&oiii), Some(&sii), None, &o).unwrap();
            let bg = px(&r.image, (w / 2, 6));
            let red = px(&r.image, c[0])[0] - bg[0];
            let blue = px(&r.image, c[2])[2] - bg[2];
            blue / red
        };
        let off = run(Balance::Uit);
        let on = run(Balance::Signaal);
        let st = run(Balance::Stretch);
        // zonder balans: OIII ≈ 5 % van Hα; met balans van dezelfde orde
        assert!(off < 0.1, "uit {off}");
        assert!(on > 0.45, "signaal {on}");
        assert!(st > 0.6, "stretch {st}");
    }

    #[test]
    fn green_reduction_is_hue_selective() {
        let (w, h) = (240, 120);
        let ([ha, oiii, sii], c) = emission_scene(w, h);
        let plain = combine(
            Some(&ha),
            Some(&oiii),
            Some(&sii),
            None,
            &PaletteOptions::default(),
        )
        .unwrap()
        .image;
        let mut o = PaletteOptions::default();
        o.hue.green = 1.0;
        let fixed = combine(Some(&ha), Some(&oiii), Some(&sii), None, &o)
            .unwrap()
            .image;
        let chroma = |img: &Image, p| {
            let l = narrowband::rgb_to_lab(px(img, p));
            l[1].hypot(l[2])
        };
        // groen (Hα-gebied) veel minder verzadigd, blauw (OIII) onveranderd
        assert!(chroma(&fixed, c[0]) < 0.3 * chroma(&plain, c[0]));
        let (a, b) = (chroma(&fixed, c[2]), chroma(&plain, c[2]));
        assert!((a - b).abs() < 0.03 * b, "{a} {b}");
        // goud: groen draait naar geel
        let mut o = PaletteOptions::default();
        o.hue.gold = 1.0;
        let gold = combine(Some(&ha), Some(&oiii), Some(&sii), None, &o)
            .unwrap()
            .image;
        let bg = px(&gold, (w / 2, 6));
        let hg = hue(px(&gold, c[0]), bg);
        assert!((20.0..=90.0).contains(&hg), "goud {hg}");
    }

    #[test]
    fn natural_star_colours() {
        let (w, h) = (240, 120);
        let ([ha, oiii, sii], c) = emission_scene(w, h);
        // ster op een lege plek (geen nevel): (x, y)
        let star = (36usize, 15usize);
        let mut srcs = [ha, oiii, sii];
        for (k, s) in srcs.iter_mut().enumerate() {
            add_gaussian(
                &mut s.data,
                w,
                h,
                star.0 as f32,
                star.1 as f32,
                [0.5, 0.2, 0.1][k],
                2.5,
            );
        }
        let [ha, oiii, sii] = &srcs;
        let tint_at = |img: &Image| {
            let v = px(img, star);
            let bg = px(img, (star.0 + 12, star.1));
            let d = [v[0] - bg[0], v[1] - bg[1], v[2] - bg[2]];
            let m = d.iter().sum::<f32>() / 3.0;
            [d[0] / m, d[1] / m, d[2] / m]
        };
        // zonder optie: de ster krijgt de paletkleur (SHO: sterk gekleurd)
        let plain = combine(
            Some(ha),
            Some(oiii),
            Some(sii),
            None,
            &PaletteOptions::default(),
        )
        .unwrap();
        let t = tint_at(&plain.image);
        let spread = t.iter().fold(0f32, |a, b| a.max(*b)) - t.iter().fold(9f32, |a, b| a.min(*b));
        assert!(spread > 0.5, "paletster {t:?}");
        // met optie, zonder RGB: wit
        let mut o = PaletteOptions::default();
        o.stars.enabled = true;
        let r = combine(Some(ha), Some(oiii), Some(sii), None, &o).unwrap();
        assert!(r.stars_removed > 0);
        let t = tint_at(&r.image);
        for v in t {
            assert!((v - 1.0).abs() < 0.15, "witte ster {t:?}");
        }
        // de nevel houdt het palet (Hα-gebied blijft groen)
        let bg = px(&r.image, (w / 2, 6));
        let hn = hue(px(&r.image, c[0]), bg);
        assert!((hn - 120.0).abs() < 20.0, "nevel {hn}");
        // met een RGB-master: de sterkleur van RGB (oranje ster 1,3 : 1 : 0,7)
        let rgb = Image::from_fn(w, h, 3, |x, y, ch| {
            let d2 = (x as f32 - star.0 as f32).powi(2) + (y as f32 - star.1 as f32).powi(2);
            0.1 + [1.3, 1.0, 0.7][ch] * 0.3 * (-d2 / (2.0 * (2.5f32 / 2.3548).powi(2))).exp()
                + 0.001 * gauss(y * w + x, 900 + ch as u64)
        });
        let r = combine(Some(ha), Some(oiii), Some(sii), Some(&rgb), &o).unwrap();
        // sterkleur = verschil met hetzelfde beeld zonder teruggezette sterren (zelfde nevel)
        let o0 = PaletteOptions {
            stars: StarColours {
                amount: 0.0,
                ..o.stars
            },
            ..o
        };
        let r0 = combine(Some(ha), Some(oiii), Some(sii), Some(&rgb), &o0).unwrap();
        let (a, b) = (px(&r.image, star), px(&r0.image, star));
        let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
        let m = d.iter().sum::<f32>() / 3.0;
        let t = d.map(|x| x / m);
        let want = [1.3f32, 1.0, 0.7];
        for k in 0..3 {
            assert!((t[k] - want[k]).abs() < 0.15, "RGB-ster {t:?}");
        }
    }

    #[test]
    fn options_round_trip() {
        let mut o = PaletteOptions::with_palette(Palette::Hso);
        o.weights = [1.0, 1.5, 0.8];
        o.hue.green = 0.6;
        o.stars.enabled = true;
        let j = serde_json::to_string(&o).unwrap();
        assert_eq!(serde_json::from_str::<PaletteOptions>(&j).unwrap(), o);
        assert_eq!(Palette::from_key("HOO"), Some(Palette::Hoo));
        assert_eq!(
            serde_json::from_str::<PaletteOptions>("{}").unwrap(),
            PaletteOptions::default()
        );
    }
}
