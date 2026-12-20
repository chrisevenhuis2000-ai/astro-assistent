//! Scherptemaat per opname of per uitsnede: mediaan van HFR en FWHM over de beste sterren,
//! het aantal sterren, een contrastmaat als er geen sterren zijn (planeet, maan, ver onscherp),
//! het herkennen van "donuts" en een vlag voor onderbemonstering.
//!
//! Werkwijze (eigen implementatie):
//!
//! 1. **Vlak.** Een mono- of kleuropname wordt één helderheidsvlak (ADU). Een Bayer-opname
//!    blijft op volle resolutie ([`BayerMode::Equalise`]): per plek in het 2×2-patroon gaat de
//!    eigen achtergrond eraf en wordt het signaal geschaald naar groen (de verhouding van het
//!    sterlicht per kleur, gemeten op de heldere pixels). Zo blijft een scherpe ster van
//!    anderhalve pixel een ster van anderhalve pixel; superpixels (2×2 optellen) halveren de
//!    bemonstering, wat bij een 6D op 731 mm (1,85″/px) de sterren onder één pixel zou duwen.
//! 2. **Zoeken op meerdere schalen.** Een kastgemiddelde met straal 1, 3, 7 en 15 px; lokale
//!    maxima boven `drempel × σ/(2r+1)`. Een kleine ster valt op de kleine schaal op, een grote
//!    donut (waar het midden juist donker is) op de grote.
//! 3. **Meten per ster.** Achtergrond uit een ring om de ster (mediaan), zwaartepunt en
//!    HFR = Σ r·I / Σ I binnen een opening die met de ster meegroeit (2,2 × HFR + 3 px). Dit is
//!    de definitie van Weber & Brady (2001, *Fast auto-focus method and software for CCD-based
//!    telescopes*): het gemiddelde van de afstand tot het zwaartepunt, gewogen met het licht.
//!    FWHM uit de tweede momenten (Gauss-equivalent), met de correctie voor de pixelbreedte
//!    (variantie − 1/12 per as).
//! 4. **Donuts.** Bij een telescoop met centrale obstructie (Maksutov-Newton, Newton, SCT) is
//!    een ver onscherpe ster een ring met een donker midden. Het zwaartepunt ligt door de
//!    symmetrie toch in het midden, en Σ r·I / Σ I is gewoon de gemiddelde straal van de ring:
//!    die groeit recht evenredig met de onscherpte (voor een ring met buitenstraal R en
//!    binnenstraal εR is hij ⅔·R·(1 − ε³)/(1 − ε²)). De HFR blijft dus geldig; alleen de FWHM
//!    uit momenten zegt dan weinig. Een ster telt als donut als het midden (r < ¼ HFR) minder
//!    dan 70 % van het helderste punt van het radiaalprofiel haalt en de HFR boven 2,5 px ligt.
//! 5. **Robuust.** Verzadigde sterren, sterren aan de rand en langgerekte sterren (rondheid
//!    < 0,5, behalve donuts) vallen af; van de rest de `max_stars` helderste; daarvan worden
//!    uitschieters verwijderd (|HFR − mediaan| > 3 × 1,4826 × MAD) en de mediaan genomen.
//! 6. **Contrast.** Zonder sterren: genormaliseerde gradiëntenergie (Brenner, verschil over twee
//!    pixels), min de bijdrage van de ruis (2σ² per verschil), gedeeld door het kwadraat van het
//!    gemiddelde signaal boven de achtergrond. Hoger = scherper; de schaal is willekeurig, alleen
//!    vergelijken binnen één reeks.

use crate::{Frame, SensorType};

/// Hoe een Bayer-opname een helderheidsvlak wordt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BayerMode {
    /// Volle resolutie: per kleurplek achtergrond eraf en signaal schalen naar groen.
    #[default]
    Equalise,
    /// 2×2 optellen (halve resolutie, minder ruis).
    SuperPixel,
}

/// Een stuk van de sensor in camerapixels (na binning).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Region {
    /// Het middelste stuk van `pct` procent van breedte en hoogte.
    pub fn centre(width: u32, height: u32, pct: u32) -> Region {
        let pct = pct.clamp(5, 100);
        let w = (width as u64 * pct as u64 / 100) as u32;
        let h = (height as u64 * pct as u64 / 100) as u32;
        Region {
            x: (width - w) / 2,
            y: (height - h) / 2,
            w,
            h,
        }
    }

    /// Een vierkant van `side` rond (x, y), binnen de sensor geschoven.
    pub fn around(x: f64, y: f64, side: u32, width: u32, height: u32) -> Region {
        let side = side.min(width).min(height).max(8);
        let x0 = (x - side as f64 / 2.0)
            .round()
            .clamp(0.0, (width - side) as f64) as u32;
        let y0 = (y - side as f64 / 2.0)
            .round()
            .clamp(0.0, (height - side) as f64) as u32;
        Region {
            x: x0,
            y: y0,
            w: side,
            h: side,
        }
    }
}

/// Eén helderheidsvlak om op te meten, in ADU.
#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f32>,
    /// Camerapixel van het punt (0, 0) van dit vlak.
    pub origin: (f64, f64),
    /// Camerapixels per pixel van dit vlak (1, of 2 bij superpixels).
    pub scale: f64,
    /// Verzadigingsniveau in dezelfde eenheid als `data` (na schalen).
    pub saturation: f32,
}

impl Plane {
    /// Een vlak uit losse waarden (tests, live view).
    pub fn new(width: usize, height: usize, data: Vec<f32>, saturation: f32) -> Plane {
        assert_eq!(data.len(), width * height);
        Plane {
            width,
            height,
            data,
            origin: (0.0, 0.0),
            scale: 1.0,
            saturation,
        }
    }

    #[inline]
    pub fn at(&self, x: usize, y: usize) -> f32 {
        self.data[y * self.width + x]
    }

    /// Van vlakcoördinaten naar camerapixels.
    pub fn to_camera(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.origin.0 + (x + 0.5) * self.scale - 0.5,
            self.origin.1 + (y + 0.5) * self.scale - 0.5,
        )
    }

    /// Van camerapixels naar vlakcoördinaten.
    pub fn from_camera(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.origin.0 + 0.5) / self.scale - 0.5,
            (y - self.origin.1 + 0.5) / self.scale - 0.5,
        )
    }

    /// Een uitsnede van `side` vlakpixels rond (x, y) (vlakcoördinaten), binnen het vlak.
    pub fn crop_around(&self, x: f64, y: f64, side: usize) -> Plane {
        let side = side.min(self.width).min(self.height).max(1);
        let x0 = ((x - side as f64 / 2.0).round().max(0.0) as usize).min(self.width - side);
        let y0 = ((y - side as f64 / 2.0).round().max(0.0) as usize).min(self.height - side);
        let mut data = Vec::with_capacity(side * side);
        for yy in y0..y0 + side {
            data.extend_from_slice(&self.data[yy * self.width + x0..yy * self.width + x0 + side]);
        }
        Plane {
            width: side,
            height: side,
            data,
            origin: (
                self.origin.0 + x0 as f64 * self.scale,
                self.origin.1 + y0 as f64 * self.scale,
            ),
            scale: self.scale,
            saturation: self.saturation,
        }
    }
}

/// Maak een vlak van een opname: alleen `region` (camerapixels; `None` = alles), Bayer
/// volgens `mode`. `max_adu` is het verzadigingsniveau van de camera (0 = 65535).
pub fn plane_from_frame(f: &Frame, region: Option<Region>, max_adu: u32, mode: BayerMode) -> Plane {
    let (fw, fh) = (f.width, f.height);
    let mut r = region.unwrap_or(Region {
        x: 0,
        y: 0,
        w: fw,
        h: fh,
    });
    r.x = r.x.min(fw.saturating_sub(1));
    r.y = r.y.min(fh.saturating_sub(1));
    r.w = r.w.min(fw - r.x).max(1);
    r.h = r.h.min(fh - r.y).max(1);
    let sat = if max_adu == 0 {
        65_535.0
    } else {
        max_adu.min(65_535) as f32
    };
    let (w, h) = (r.w as usize, r.h as usize);
    let n = (fw as usize) * (fh as usize);
    let get = |c: usize, x: usize, y: usize| -> f32 {
        f.data[c * n + (r.y as usize + y) * fw as usize + r.x as usize + x] as f32
    };
    let bayer = f.sensor == SensorType::Rggb && f.channels == 1;
    if f.channels >= 3 {
        let mut data = vec![0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                data[y * w + x] = (get(0, x, y) + get(1, x, y) + get(2, x, y)) / 3.0;
            }
        }
        return Plane {
            width: w,
            height: h,
            data,
            origin: (r.x as f64, r.y as f64),
            scale: 1.0,
            saturation: sat,
        };
    }
    if !bayer {
        let mut data = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                data.push(get(0, x, y));
            }
        }
        return Plane {
            width: w,
            height: h,
            data,
            origin: (r.x as f64, r.y as f64),
            scale: 1.0,
            saturation: sat,
        };
    }
    match mode {
        BayerMode::SuperPixel => {
            // 2×2 optellen, beginnend op een even plek van het patroon
            let (ox, oy) = ((r.x & 1) as usize, (r.y & 1) as usize);
            let (w2, h2) = ((w - ox) / 2, (h - oy) / 2);
            let mut data = Vec::with_capacity(w2 * h2);
            for y in 0..h2 {
                for x in 0..w2 {
                    let (xx, yy) = (ox + 2 * x, oy + 2 * y);
                    data.push(
                        (get(0, xx, yy)
                            + get(0, xx + 1, yy)
                            + get(0, xx, yy + 1)
                            + get(0, xx + 1, yy + 1))
                            / 4.0,
                    );
                }
            }
            Plane {
                width: w2.max(1),
                height: h2.max(1),
                data,
                origin: (
                    (r.x as usize + ox) as f64 + 0.5,
                    (r.y as usize + oy) as f64 + 0.5,
                ),
                scale: 2.0,
                saturation: sat,
            }
        }
        BayerMode::Equalise => {
            let raw: Vec<f32> = (0..w * h).map(|i| get(0, i % w, i / w)).collect();
            equalise_cfa(raw, w, h, (r.x as usize, r.y as usize), f.bayer_offset, sat)
        }
    }
}

/// Kleurplek (0..4) van pixel (x, y) in camerapixels: 0 = R, 1 en 2 = G, 3 = B.
fn cfa_index(x: usize, y: usize, off: (u8, u8)) -> usize {
    ((y + off.1 as usize) & 1) * 2 + ((x + off.0 as usize) & 1)
}

/// Bayer op volle resolutie: per kleurplek achtergrond eraf, signaal schalen naar groen.
fn equalise_cfa(
    mut raw: Vec<f32>,
    w: usize,
    h: usize,
    origin: (usize, usize),
    off: (u8, u8),
    sat: f32,
) -> Plane {
    let mut vals: [Vec<f32>; 4] = Default::default();
    for y in (0..h).step_by(1) {
        for x in 0..w {
            vals[cfa_index(origin.0 + x, origin.1 + y, off)].push(raw[y * w + x]);
        }
    }
    let mut med = [0f32; 4];
    let mut sig = [1f32; 4];
    for c in 0..4 {
        if !vals[c].is_empty() {
            let (m, mad) = nachtwacht_imaging::stats::median_mad(&vals[c]);
            med[c] = m;
            sig[c] = (1.4826 * mad).max(1e-3);
        }
    }
    // helder signaal per kleurplek (vooral sterren): som boven 5σ
    let mut signal = [0f64; 4];
    for c in 0..4 {
        let thr = med[c] + 5.0 * sig[c];
        signal[c] = vals[c]
            .iter()
            .filter(|v| **v > thr && **v < sat * 0.98)
            .map(|v| (*v - med[c]) as f64)
            .sum();
    }
    let g = (signal[1] + signal[2]) / 2.0;
    let mut gain = [1f32; 4];
    for c in 0..4 {
        gain[c] = if g > 0.0 && signal[c] > 0.0 {
            (g / signal[c]).clamp(0.25, 4.0) as f32
        } else {
            // geen sterlicht: ruis gelijk maken
            let gs = (sig[1] + sig[2]) / 2.0;
            (gs / sig[c]).clamp(0.25, 4.0)
        };
    }
    let base = (med[1] + med[2]) / 2.0;
    let mut sat_out = f32::MAX;
    for (c, (m, k)) in med.iter().zip(gain).enumerate() {
        let _ = c;
        sat_out = sat_out.min(base + (sat - m) * k);
    }
    for y in 0..h {
        for x in 0..w {
            let c = cfa_index(origin.0 + x, origin.1 + y, off);
            let v = &mut raw[y * w + x];
            *v = base + (*v - med[c]) * gain[c];
        }
    }
    Plane {
        width: w,
        height: h,
        data: raw,
        origin: (origin.0 as f64, origin.1 as f64),
        scale: 1.0,
        saturation: sat_out.max(base + 1.0),
    }
}

/// Instellingen van de meting.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricOptions {
    /// Drempel in σ (op het gladgestreken beeld).
    pub threshold: f32,
    /// Hoogstens zoveel sterren tellen mee (de helderste onverzadigde).
    pub max_stars: usize,
    /// Zo ver (vlakpixels) van de rand blijven.
    pub edge_margin: usize,
    /// Een ster met een pixel boven deze fractie van de verzadiging telt als verzadigd.
    pub saturation_frac: f32,
    /// Grootste straal van een ster (vlakpixels).
    pub max_radius: f64,
}

impl Default for MetricOptions {
    fn default() -> Self {
        Self {
            threshold: 5.0,
            max_stars: 30,
            edge_margin: 4,
            saturation_frac: 0.95,
            max_radius: 60.0,
        }
    }
}

/// Eén gemeten ster (vlakcoördinaten; HFR en FWHM in vlakpixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StarMeasure {
    pub x: f64,
    pub y: f64,
    pub flux: f64,
    /// Hoogste waarde boven de achtergrond.
    pub peak: f64,
    /// Hoogste waarde zelf (met achtergrond), om verzadiging te tonen.
    pub peak_adu: f64,
    pub hfr: f64,
    pub fwhm: f64,
    pub roundness: f64,
    pub snr: f64,
    pub saturated: bool,
    pub donut: bool,
    /// Binnen- / buitenstraal van een donut (de schaduw van de vangspiegel), als te meten.
    pub obstruction: Option<f64>,
    /// Straal van de meetopening.
    pub aperture: f64,
    pub background: f64,
}

/// Uitkomst voor één opname of uitsnede. HFR en FWHM in camerapixels.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusMetrics {
    /// Gevonden (meetbare) sterren, voor de selectie.
    pub stars_found: usize,
    /// Meegeteld na selectie en uitschieters.
    pub stars_used: usize,
    pub rejected: usize,
    pub saturated_stars: usize,
    pub hfr: Option<f64>,
    /// Spreiding (1,4826 × MAD) van de HFR over de gebruikte sterren.
    pub hfr_spread: Option<f64>,
    pub fwhm: Option<f64>,
    /// Contrastmaat (hoger = scherper), ook zonder sterren.
    pub contrast: f64,
    pub donuts: usize,
    /// De meeste gebruikte sterren zijn donuts: ver onscherp.
    pub donut: bool,
    pub obstruction: Option<f64>,
    /// FWHM onder 1,5 px: de HFR schommelt meer met waar een ster binnen een pixel valt.
    pub undersampled: bool,
    /// Hoogste pixel in het vlak (ADU) en of dat verzadigd is.
    pub peak_adu: f64,
    pub saturated: bool,
    pub background: f64,
    pub noise: f64,
    /// De gebruikte sterren (vlakcoördinaten van het gemeten vlak).
    pub stars: Vec<StarMeasure>,
    /// Camerapixels per vlakpixel.
    pub scale: f64,
}

/// Mediaan van een lijst (leeg: 0).
pub fn median(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    let m = s.len() / 2;
    let (lo, mid, _) = s.select_nth_unstable_by(m, f64::total_cmp);
    let mid = *mid;
    if v.len().is_multiple_of(2) {
        let below = lo.iter().copied().fold(f64::MIN, f64::max);
        (below + mid) / 2.0
    } else {
        mid
    }
}

/// Mediaan en 1,4826 × MAD.
pub fn median_sigma(v: &[f64]) -> (f64, f64) {
    let m = median(v);
    let d: Vec<f64> = v.iter().map(|x| (x - m).abs()).collect();
    (m, 1.4826 * median(&d))
}

/// Achtergrond en ruis van een vlak (mediaan en MAD over een regelmatige steekproef).
pub fn background_noise(p: &Plane) -> (f64, f64) {
    let step = (p.data.len() / 200_000).max(1);
    let s: Vec<f32> = p.data.iter().step_by(step).copied().collect();
    let (m, mad) = nachtwacht_imaging::stats::median_mad(&s);
    (m as f64, (1.4826 * mad as f64).max(1e-6))
}

/// Integraalbeeld (som van alles links-boven, één extra rij en kolom).
fn integral(p: &[f32], w: usize, h: usize) -> Vec<f64> {
    let mut s = vec![0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut row = 0f64;
        for x in 0..w {
            row += p[y * w + x] as f64;
            s[(y + 1) * (w + 1) + x + 1] = s[y * (w + 1) + x + 1] + row;
        }
    }
    s
}

/// Kastgemiddelde met straal `r` (randen afgekapt) uit een integraalbeeld.
fn box_mean(s: &[f64], w: usize, h: usize, r: usize) -> Vec<f32> {
    let mut out = vec![0f32; w * h];
    for y in 0..h {
        let (y0, y1) = (y.saturating_sub(r), (y + r + 1).min(h));
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(r), (x + r + 1).min(w));
            let a = s[y1 * (w + 1) + x1] - s[y0 * (w + 1) + x1] - s[y1 * (w + 1) + x0]
                + s[y0 * (w + 1) + x0];
            out[y * w + x] = (a / ((x1 - x0) * (y1 - y0)) as f64) as f32;
        }
    }
    out
}

/// Achtergrondkaart: mediaan per tegel van `tile` px, bilineair tussen de tegelmiddens. Zo
/// tellen verlopen (lichtvervuiling, maan) niet mee bij het zoeken op grote schaal.
fn background_map(p: &Plane, tile: usize) -> Vec<f32> {
    let (w, h) = (p.width, p.height);
    let (nx, ny) = (w.div_ceil(tile).max(1), h.div_ceil(tile).max(1));
    let mut med = vec![0f32; nx * ny];
    let mut buf: Vec<f32> = Vec::with_capacity(tile * tile);
    for ty in 0..ny {
        for tx in 0..nx {
            buf.clear();
            for y in (ty * tile..((ty + 1) * tile).min(h)).step_by(2) {
                for x in (tx * tile..((tx + 1) * tile).min(w)).step_by(2) {
                    buf.push(p.data[y * w + x]);
                }
            }
            buf.sort_by(f32::total_cmp);
            med[ty * nx + tx] = buf.get(buf.len() / 2).copied().unwrap_or(0.0);
        }
    }
    let mut out = vec![0f32; w * h];
    let t = tile as f32;
    for y in 0..h {
        let fy = ((y as f32 + 0.5) / t - 0.5).clamp(0.0, (ny - 1) as f32);
        let (y0, ay) = (fy.floor() as usize, fy - fy.floor());
        let y1 = (y0 + 1).min(ny - 1);
        for x in 0..w {
            let fx = ((x as f32 + 0.5) / t - 0.5).clamp(0.0, (nx - 1) as f32);
            let (x0, ax) = (fx.floor() as usize, fx - fx.floor());
            let x1 = (x0 + 1).min(nx - 1);
            let top = med[y0 * nx + x0] * (1.0 - ax) + med[y0 * nx + x1] * ax;
            let bot = med[y1 * nx + x0] * (1.0 - ax) + med[y1 * nx + x1] * ax;
            out[y * w + x] = top * (1.0 - ay) + bot * ay;
        }
    }
    out
}

/// Kandidaten (x, y, waarde, schaal) op vier schalen; de grootste schaal eerst, zodat een
/// donut als geheel wordt gemeten en niet als een paar losse plekjes op de ring.
fn candidates(p: &Plane, bg: f64, noise: f64, threshold: f32) -> Vec<(usize, usize, f32, usize)> {
    let (w, h) = (p.width, p.height);
    // tegels ruim groter dan de grootste kast (31 px), zodat een donut de mediaan niet optilt
    let res: Vec<f32> = if w.min(h) >= 192 {
        let map = background_map(p, 64);
        p.data.iter().zip(&map).map(|(v, b)| v - b).collect()
    } else {
        p.data.iter().map(|v| v - bg as f32).collect()
    };
    let s = integral(&res, w, h);
    let mut out = Vec::new();
    for r in [15usize, 7, 3, 1] {
        if 8 * r > w.min(h) {
            continue;
        }
        let sm = box_mean(&s, w, h, r);
        let thr = threshold * (noise as f32) / (2 * r + 1) as f32;
        let win = r.max(2) as isize;
        let mut found = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let v = sm[y * w + x];
                if v < thr {
                    continue;
                }
                let mut is_max = true;
                'w: for dy in -win..=win {
                    for dx in -win..=win {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let (xx, yy) = (x as isize + dx, y as isize + dy);
                        if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                            continue;
                        }
                        let u = sm[yy as usize * w + xx as usize];
                        if u > v || (u == v && (dy < 0 || (dy == 0 && dx < 0))) {
                            is_max = false;
                            break 'w;
                        }
                    }
                }
                if is_max {
                    found.push((x, y, v));
                }
            }
        }
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        // genoeg om de beste sterren te vinden; meer kost alleen tijd (zwakke vlekjes)
        found.truncate(80);
        out.extend(found.into_iter().map(|(x, y, v)| (x, y, v, r)));
    }
    out
}

/// Meet één ster rond (x, y) (vlakcoördinaten). `None` als er niets meetbaars is of de ster
/// tegen de rand valt.
pub fn measure_star(
    p: &Plane,
    x: f64,
    y: f64,
    noise: f64,
    opts: &MetricOptions,
) -> Option<StarMeasure> {
    measure_star_from(p, x, y, noise, opts, 5.0)
}

/// Als [`measure_star`], met een beginopening van `ap0` px (groot voor donuts: met een kleine
/// opening in het gat van een donut is er niets te zien).
pub fn measure_star_from(
    p: &Plane,
    x: f64,
    y: f64,
    noise: f64,
    opts: &MetricOptions,
    ap0: f64,
) -> Option<StarMeasure> {
    let (w, h) = (p.width as f64, p.height as f64);
    let (mut cx, mut cy) = (x, y);
    let mut ap = ap0.clamp(5.0, opts.max_radius);
    let mut last: Option<StarMeasure> = None;
    for it in 0..10 {
        // met een grote beginopening telt ruis boven 1σ zwaar mee in de straal: de eerste
        // ronde alleen duidelijke pixels (3σ) voor de schatting van de opening
        let k_sig = if it == 0 && ap > 5.0 { 3.0 } else { 1.0 };
        let ring_in = ap + 2.0;
        let ring_out = ap + 6.0;
        let margin = opts.edge_margin as f64;
        if cx - ring_out < margin
            || cy - ring_out < margin
            || cx + ring_out > w - 1.0 - margin
            || cy + ring_out > h - 1.0 - margin
        {
            // de ring past niet: met een kleinere ring proberen kan alleen als hij al klein is
            if last.is_none() {
                if ap <= 5.0 {
                    return None;
                }
                // de grote beginopening past niet: kleiner proberen
                ap = (ap * 0.6).max(5.0);
                continue;
            }
            last = last.filter(|s| {
                s.x - s.aperture >= margin
                    && s.y - s.aperture >= margin
                    && s.x + s.aperture <= w - 1.0 - margin
                    && s.y + s.aperture <= h - 1.0 - margin
            });
            break;
        }
        // achtergrond in de ring
        let (xa, xb) = (
            (cx - ring_out).floor() as usize,
            (cx + ring_out).ceil() as usize,
        );
        let (ya, yb) = (
            (cy - ring_out).floor() as usize,
            (cy + ring_out).ceil() as usize,
        );
        let mut ring = Vec::new();
        for yy in ya..=yb.min(p.height - 1) {
            for xx in xa..=xb.min(p.width - 1) {
                let d = ((xx as f64 - cx).powi(2) + (yy as f64 - cy).powi(2)).sqrt();
                if d >= ring_in && d <= ring_out {
                    ring.push(p.at(xx, yy) as f64);
                }
            }
        }
        if ring.len() < 8 {
            return None;
        }
        let (bg, rs) = median_sigma(&ring);
        let sig = rs.max(noise * 0.5).max(1e-6);
        // zwaartepunt, flux, HFR, momenten binnen de opening
        let (mut s, mut sx, mut sy) = (0f64, 0f64, 0f64);
        let mut sr = 0f64;
        let mut peak = f64::MIN;
        let mut peak_adu = f64::MIN;
        let mut sat = false;
        let mut npix = 0usize;
        let (xa, xb) = (
            (cx - ap).floor().max(0.0) as usize,
            (cx + ap).ceil() as usize,
        );
        let (ya, yb) = (
            (cy - ap).floor().max(0.0) as usize,
            (cy + ap).ceil() as usize,
        );
        for yy in ya..=yb.min(p.height - 1) {
            for xx in xa..=xb.min(p.width - 1) {
                let (dx, dy) = (xx as f64 - cx, yy as f64 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d > ap {
                    continue;
                }
                npix += 1;
                let raw = p.at(xx, yy) as f64;
                if raw >= (p.saturation * opts.saturation_frac) as f64 {
                    sat = true;
                }
                let v = raw - bg;
                peak = peak.max(v);
                peak_adu = peak_adu.max(raw);
                if v <= k_sig * sig {
                    continue;
                }
                s += v;
                sx += v * xx as f64;
                sy += v * yy as f64;
                sr += v * d;
            }
        }
        if s <= 0.0 || peak < 3.0 * sig {
            return None;
        }
        let (nx, ny) = (sx / s, sy / s);
        let hfr_c = sr / s;
        // momenten en HFR rond het nieuwe zwaartepunt
        let (mut m0, mut mxx, mut myy, mut mxy, mut mr) = (0f64, 0f64, 0f64, 0f64, 0f64);
        for yy in ya..=yb.min(p.height - 1) {
            for xx in xa..=xb.min(p.width - 1) {
                let (dx, dy) = (xx as f64 - nx, yy as f64 - ny);
                let d = (dx * dx + dy * dy).sqrt();
                if d > ap {
                    continue;
                }
                let v = p.at(xx, yy) as f64 - bg;
                if v <= k_sig * sig {
                    continue;
                }
                m0 += v;
                mxx += v * dx * dx;
                myy += v * dy * dy;
                mxy += v * dx * dy;
                mr += v * d;
            }
        }
        if m0 <= 0.0 {
            return None;
        }
        let hfr = mr / m0;
        let (vxx, vyy, vxy) = (mxx / m0, myy / m0, mxy / m0);
        let tr = vxx + vyy;
        let det = (tr * tr / 4.0 - (vxx * vyy - vxy * vxy)).max(0.0).sqrt();
        let (l1, l2) = (tr / 2.0 + det, (tr / 2.0 - det).max(0.0));
        let var = ((l1 + l2) / 2.0 - 1.0 / 12.0).max(0.01);
        let fwhm = 2.3548 * var.sqrt();
        let roundness = if l1 > 0.0 { (l2 / l1).sqrt() } else { 0.0 };
        let snr = s / (sig * (npix as f64).sqrt()).max(1e-9);
        let star = StarMeasure {
            x: nx,
            y: ny,
            flux: s,
            peak,
            peak_adu,
            hfr,
            fwhm,
            roundness,
            snr,
            saturated: sat,
            donut: false,
            obstruction: None,
            aperture: ap,
            background: bg,
        };
        let _ = hfr_c;
        // weglopen: de straal vult de hele (al grote) opening = geen ster maar ruis of een
        // vlak verloop (een ster of donut heeft HFR ≈ 0,45 × opening)
        if k_sig == 1.0 && ap >= 0.5 * opts.max_radius && hfr > 0.58 * ap {
            return None;
        }
        let new_ap = (2.2 * hfr + 3.0).clamp(4.0, opts.max_radius);
        let moved = (nx - cx).hypot(ny - cy);
        cx = nx;
        cy = ny;
        last = Some(star);
        if k_sig == 1.0 && (new_ap - ap).abs() < 0.5 && moved < 0.05 {
            break;
        }
        ap = new_ap;
    }
    let mut st = last?;
    // gevuld genoeg? Een paar losse sterren samen gemeten (vanuit een grote kandidaat) heeft
    // een grote straal maar bijna lege pixels ertussen; een ster of donut niet
    let rf = (1.5 * st.hfr).max(1.5);
    let sig2 = 2.0 * noise.max(1e-6);
    let (mut tot, mut lit) = (0usize, 0usize);
    let (xa, xb) = (
        (st.x - rf).floor().max(0.0) as usize,
        (st.x + rf).ceil() as usize,
    );
    let (ya, yb) = (
        (st.y - rf).floor().max(0.0) as usize,
        (st.y + rf).ceil() as usize,
    );
    for yy in ya..=yb.min(p.height - 1) {
        for xx in xa..=xb.min(p.width - 1) {
            if (xx as f64 - st.x).hypot(yy as f64 - st.y) > rf {
                continue;
            }
            tot += 1;
            if p.at(xx, yy) as f64 - st.background > sig2 {
                lit += 1;
            }
        }
    }
    if tot > 0 && (lit as f64) < 0.25 * tot as f64 {
        return None;
    }
    let (donut, obs) = donut_shape(p, st.x, st.y, st.hfr, st.aperture, st.background);
    st.donut = donut;
    st.obstruction = obs;
    Some(st)
}

/// Radiaalprofiel rond (x, y): gemiddelde waarde boven `bg` per ring van `step` px, tot `r`.
pub fn radial_profile(p: &Plane, x: f64, y: f64, r: f64, step: f64, bg: f64) -> Vec<f64> {
    let n = (r / step).ceil().max(1.0) as usize;
    let mut sum = vec![0f64; n];
    let mut cnt = vec![0usize; n];
    let (xa, xb) = ((x - r).floor().max(0.0) as usize, (x + r).ceil() as usize);
    let (ya, yb) = ((y - r).floor().max(0.0) as usize, (y + r).ceil() as usize);
    for yy in ya..=yb.min(p.height.saturating_sub(1)) {
        for xx in xa..=xb.min(p.width.saturating_sub(1)) {
            let d = (xx as f64 - x).hypot(yy as f64 - y);
            let i = (d / step) as usize;
            if i < n {
                sum[i] += p.at(xx, yy) as f64 - bg;
                cnt[i] += 1;
            }
        }
    }
    sum.iter()
        .zip(&cnt)
        .map(|(s, c)| if *c > 0 { s / *c as f64 } else { 0.0 })
        .collect()
}

/// Is dit een donut (donker midden)? Met een schatting van binnen- / buitenstraal.
fn donut_shape(p: &Plane, x: f64, y: f64, hfr: f64, ap: f64, bg: f64) -> (bool, Option<f64>) {
    if hfr < 2.5 {
        return (false, None);
    }
    let prof = radial_profile(p, x, y, ap, 1.0, bg);
    let (imax, vmax) =
        prof.iter().enumerate().fold(
            (0, f64::MIN),
            |a, (i, v)| if *v > a.1 { (i, *v) } else { a },
        );
    if vmax <= 0.0 {
        return (false, None);
    }
    let core_r = (0.25 * hfr).max(1.0).ceil() as usize;
    let centre: f64 = prof[..core_r.min(prof.len())].iter().sum::<f64>() / core_r as f64;
    let donut = centre < 0.7 * vmax && imax as f64 >= 0.3 * hfr;
    if !donut {
        return (false, None);
    }
    // halve hoogte binnen en buiten de top
    let half = vmax / 2.0;
    let inner = (0..imax).rev().find(|&i| prof[i] < half).map(|i| {
        let (a, b) = (prof[i], prof[i + 1]);
        i as f64 + (half - a) / (b - a).max(1e-9) + 0.5
    });
    let outer = (imax..prof.len()).find(|&i| prof[i] < half).map(|i| {
        let (a, b) = (prof[i - 1], prof[i]);
        (i - 1) as f64 + (a - half) / (a - b).max(1e-9) + 0.5
    });
    let obs = match (inner, outer) {
        (Some(i), Some(o)) if o > i && o > 0.0 => Some((i / o).clamp(0.0, 0.95)),
        _ => None,
    };
    (true, obs)
}

/// Contrastmaat van een vlak (genormaliseerde gradiëntenergie, ruis eraf). Hoger = scherper.
pub fn contrast(p: &Plane, bg: f64, noise: f64) -> f64 {
    let (w, h) = (p.width, p.height);
    if w < 4 || h < 4 {
        return 0.0;
    }
    let (mut sd, mut n) = (0f64, 0usize);
    for y in 0..h {
        for x in 0..w - 2 {
            let d = (p.at(x + 2, y) - p.at(x, y)) as f64;
            sd += d * d;
            n += 1;
        }
    }
    for y in 0..h - 2 {
        for x in 0..w {
            let d = (p.at(x, y + 2) - p.at(x, y)) as f64;
            sd += d * d;
            n += 1;
        }
    }
    let mean_sig: f64 = p
        .data
        .iter()
        .map(|v| (*v as f64 - bg).max(0.0))
        .sum::<f64>()
        / p.data.len() as f64;
    if mean_sig <= 0.0 || n == 0 {
        return 0.0;
    }
    ((sd / n as f64 - 2.0 * noise * noise).max(0.0)) / (mean_sig * mean_sig)
}

/// Alle meetbare sterren in een vlak, helderste eerst, zonder dubbelen.
pub fn find_stars(p: &Plane, bg: f64, noise: f64, opts: &MetricOptions) -> Vec<StarMeasure> {
    let cands = candidates(p, bg, noise, opts.threshold);
    let mut stars: Vec<StarMeasure> = Vec::new();
    for (x, y, _, r) in cands {
        // binnen een al gemeten ster (of donut): overslaan. Samengevoegde paren zijn er al
        // uit (vulgraad), dus dit gooit geen losse sterren weg.
        if stars
            .iter()
            .any(|s| (s.x - x as f64).hypot(s.y - y as f64) < (1.6 * s.hfr).max(2.0))
        {
            continue;
        }
        if let Some(s) = measure_star_from(p, x as f64, y as f64, noise, opts, (2 * r + 1) as f64) {
            stars.push(s);
        }
    }
    // ronde sterren en donuts gaan voor (een samengevoegd paar is langgerekt), dan de flux
    let good = |s: &StarMeasure| s.donut || s.roundness >= 0.5;
    stars.sort_by(|a, b| good(b).cmp(&good(a)).then(b.flux.total_cmp(&a.flux)));
    let mut out: Vec<StarMeasure> = Vec::new();
    for s in stars {
        if out
            .iter()
            .all(|t| (t.x - s.x).hypot(t.y - s.y) > (1.5 * t.hfr.max(s.hfr)).max(2.0))
        {
            out.push(s);
        }
    }
    out
}

/// Kies uit gemeten sterren de bruikbare (onverzadigd, rond genoeg), de `max` helderste, en
/// gooi uitschieters in de HFR weg. Geeft (gebruikt, aantal weggegooid).
pub fn select(stars: &[StarMeasure], max: usize) -> (Vec<StarMeasure>, usize) {
    let mut ok: Vec<StarMeasure> = stars
        .iter()
        .filter(|s| !s.saturated && (s.donut || s.roundness >= 0.5))
        .copied()
        .collect();
    ok.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    ok.truncate(max.max(1));
    if ok.len() < 3 {
        return (ok, 0);
    }
    let hfrs: Vec<f64> = ok.iter().map(|s| s.hfr).collect();
    let (m, sd) = median_sigma(&hfrs);
    let lim = (3.0 * sd).max(0.05 * m);
    let before = ok.len();
    ok.retain(|s| (s.hfr - m).abs() <= lim);
    (ok.clone(), before - ok.len())
}

/// Vat gebruikte sterren samen tot [`FocusMetrics`].
fn summarise(
    p: &Plane,
    found: &[StarMeasure],
    used: Vec<StarMeasure>,
    rejected: usize,
    bg: f64,
    noise: f64,
) -> FocusMetrics {
    let peak_adu = p.data.iter().copied().fold(f32::MIN, f32::max) as f64;
    let mut m = FocusMetrics {
        stars_found: found.len(),
        stars_used: used.len(),
        rejected,
        saturated_stars: found.iter().filter(|s| s.saturated).count(),
        contrast: contrast(p, bg, noise),
        peak_adu,
        saturated: peak_adu >= (p.saturation * 0.98) as f64,
        background: bg,
        noise,
        scale: p.scale,
        ..FocusMetrics::default()
    };
    if !used.is_empty() {
        let hfrs: Vec<f64> = used.iter().map(|s| s.hfr).collect();
        let fwhms: Vec<f64> = used.iter().map(|s| s.fwhm).collect();
        let (hm, hs) = median_sigma(&hfrs);
        m.hfr = Some(hm * p.scale);
        m.hfr_spread = Some(hs * p.scale);
        let fw = median(&fwhms);
        m.fwhm = Some(fw * p.scale);
        m.donuts = used.iter().filter(|s| s.donut).count();
        m.donut = m.donuts * 2 > used.len();
        let obs: Vec<f64> = used.iter().filter_map(|s| s.obstruction).collect();
        if !obs.is_empty() {
            m.obstruction = Some(median(&obs));
        }
        m.undersampled = !m.donut && fw < 1.5;
    }
    m.stars = used;
    m
}

/// Meet een vlak: sterren zoeken, kiezen, samenvatten.
pub fn measure_plane(p: &Plane, opts: &MetricOptions) -> FocusMetrics {
    let (bg, noise) = background_noise(p);
    let found = find_stars(p, bg, noise, opts);
    let (used, rejected) = select(&found, opts.max_stars);
    summarise(p, &found, used, rejected, bg, noise)
}

/// Meet dezelfde sterren als eerder (vlakcoördinaten), voor een V-curve met steeds dezelfde
/// sterren. Een ster die niet meer te meten is, valt weg.
pub fn measure_at(p: &Plane, positions: &[(f64, f64)], opts: &MetricOptions) -> FocusMetrics {
    let (bg, noise) = background_noise(p);
    let mut found = Vec::new();
    for &(x, y) in positions {
        let m = [5.0, 15.0, 31.0]
            .iter()
            .find_map(|&a| measure_star_from(p, x, y, noise, opts, a));
        if let Some(s) = m {
            // niet naar een buurster weggelopen
            if (s.x - x).hypot(s.y - y) <= (2.0 * s.hfr).max(6.0) {
                found.push(s);
            }
        }
    }
    let n = found.len();
    let (used, rejected) = select(&found, n.max(1));
    summarise(p, &found, used, rejected, bg, noise)
}

/// Meet een opname: het middelste stuk (`region`), Bayer op volle resolutie.
pub fn measure_frame(
    f: &Frame,
    region: Option<Region>,
    max_adu: u32,
    opts: &MetricOptions,
) -> (Plane, FocusMetrics) {
    let p = plane_from_frame(f, region, max_adu, BayerMode::Equalise);
    let m = measure_plane(&p, opts);
    (p, m)
}

/// De ster die een hulp om scherp te stellen automatisch kiest: de helderste onverzadigde, niet
/// te dicht bij de rand (minstens 10 % van de kleinste zijde). Vlakcoördinaten.
pub fn auto_star(p: &Plane, opts: &MetricOptions) -> Option<StarMeasure> {
    let (bg, noise) = background_noise(p);
    let stars = find_stars(p, bg, noise, opts);
    let edge = 0.1 * p.width.min(p.height) as f64;
    stars
        .into_iter()
        .filter(|s| {
            !s.saturated
                && s.x > edge
                && s.y > edge
                && s.x < p.width as f64 - edge
                && s.y < p.height as f64 - edge
        })
        .max_by(|a, b| a.flux.total_cmp(&b.flux))
}

/// Doorsnede door (x, y): horizontaal en verticaal, `half` pixels naar elke kant, achtergrond
/// eraf.
pub fn cross_section(p: &Plane, x: f64, y: f64, half: usize, bg: f64) -> (Vec<f64>, Vec<f64>) {
    let (xi, yi) = (x.round() as isize, y.round() as isize);
    let get = |xx: isize, yy: isize| {
        if xx < 0 || yy < 0 || xx >= p.width as isize || yy >= p.height as isize {
            0.0
        } else {
            p.at(xx as usize, yy as usize) as f64 - bg
        }
    };
    let h: Vec<f64> = (-(half as isize)..=half as isize)
        .map(|d| get(xi + d, yi))
        .collect();
    let v: Vec<f64> = (-(half as isize)..=half as isize)
        .map(|d| get(xi, yi + d))
        .collect();
    (h, v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::synth;

    fn plane(w: usize, h: usize, stars: &[synth::SynthStar], noise: f64, seed: u64) -> Plane {
        Plane::new(
            w,
            h,
            synth::render(w, h, stars, 1000.0, noise, seed),
            16_000.0,
        )
    }

    #[test]
    fn gaussian_stars_give_known_hfr_and_fwhm() {
        // σ = 2 px: FWHM 4,71 px, Σ r·I/Σ I = σ·√(π/2) = 2,507 px
        let mut stars = Vec::new();
        for i in 0..5 {
            for j in 0..4 {
                stars.push(synth::SynthStar::gauss(
                    40.0 + 60.0 * i as f64 + 0.3 * j as f64,
                    40.0 + 60.0 * j as f64 + 0.17 * i as f64,
                    40_000.0 + 3000.0 * (i + j) as f64,
                    2.0,
                ));
            }
        }
        let p = plane(320, 260, &stars, 5.0, 1);
        let m = measure_plane(&p, &MetricOptions::default());
        assert!(m.stars_used >= 15, "{m:?}");
        let hfr = m.hfr.unwrap();
        let fwhm = m.fwhm.unwrap();
        assert!((hfr - 2.507).abs() < 0.15, "hfr {hfr}");
        assert!((fwhm - 4.71).abs() < 0.35, "fwhm {fwhm}");
        assert!(!m.donut && !m.undersampled);
    }

    #[test]
    fn hfr_grows_with_size_and_noise_does_not_break_it() {
        let mut last = 0.0;
        for sigma in [1.0, 1.6, 2.5, 4.0] {
            let stars: Vec<_> = (0..12)
                .map(|i| {
                    synth::SynthStar::gauss(
                        40.0 + 55.0 * (i % 4) as f64,
                        40.0 + 60.0 * (i / 4) as f64,
                        30_000.0,
                        sigma,
                    )
                })
                .collect();
            let p = plane(280, 220, &stars, 25.0, 7);
            let m = measure_plane(&p, &MetricOptions::default());
            let h = m.hfr.unwrap();
            assert!(h > last, "σ {sigma}: {h} na {last}");
            assert!(
                (h - sigma * 1.2533).abs() < 0.12 * sigma + 0.15,
                "σ {sigma}: {h}"
            );
            last = h;
        }
    }

    #[test]
    fn saturated_stars_are_skipped_and_flagged() {
        let mut stars: Vec<_> = (0..8)
            .map(|i| synth::SynthStar::gauss(40.0 + 50.0 * i as f64, 60.0, 20_000.0, 2.0))
            .collect();
        // één heel heldere: loopt vol en wordt breder afgekapt
        stars.push(synth::SynthStar::gauss(200.0, 150.0, 4_000_000.0, 2.0));
        let p = plane(440, 200, &stars, 5.0, 3);
        let m = measure_plane(&p, &MetricOptions::default());
        assert!(m.saturated);
        assert!(m.saturated_stars >= 1);
        assert!(m.stars.iter().all(|s| !s.saturated));
        assert!((m.hfr.unwrap() - 2.507).abs() < 0.2);
    }

    #[test]
    fn donuts_are_recognised_and_hfr_stays_valid() {
        // ring met buitenstraal 12 en obstructie 0,35: Σ r·I/Σ I = ⅔·R·(1−ε³)/(1−ε²)
        let (ro, eps) = (12.0, 0.35);
        let expect = 2.0 / 3.0 * ro * (1.0 - eps * eps * eps) / (1.0 - eps * eps);
        let stars: Vec<_> = (0..6)
            .map(|i| {
                synth::SynthStar::donut(
                    50.0 + 70.0 * (i % 3) as f64,
                    50.0 + 80.0 * (i / 3) as f64,
                    200_000.0,
                    ro,
                    eps,
                    0.8,
                )
            })
            .collect();
        let p = plane(260, 220, &stars, 8.0, 5);
        let m = measure_plane(&p, &MetricOptions::default());
        assert!(m.donut, "{m:?}");
        assert_eq!(m.stars_used, 6);
        let hfr = m.hfr.unwrap();
        assert!(
            (hfr - expect).abs() < 0.08 * expect,
            "hfr {hfr} verwacht {expect}"
        );
        let obs = m.obstruction.unwrap();
        assert!((obs - eps).abs() < 0.15, "obstructie {obs}");
        // HFR van donuts groeit recht evenredig met de straal
        let big: Vec<_> = stars
            .iter()
            .map(|s| synth::SynthStar {
                x: 2.0 * s.x,
                y: 2.0 * s.y,
                r_out: 2.0 * ro,
                ..*s
            })
            .collect();
        let p2 = plane(520, 440, &big, 8.0, 6);
        let m2 = measure_plane(&p2, &MetricOptions::default());
        let ratio = m2.hfr.unwrap() / hfr;
        assert!((ratio - 2.0).abs() < 0.15, "verhouding {ratio}");
    }

    #[test]
    fn undersampled_stars_are_flagged() {
        let stars: Vec<_> = (0..15)
            .map(|i| {
                synth::SynthStar::gauss(
                    30.0 + 37.3 * (i % 5) as f64,
                    30.0 + 41.7 * (i / 5) as f64,
                    8_000.0,
                    0.45,
                )
            })
            .collect();
        let p = plane(220, 160, &stars, 4.0, 2);
        let m = measure_plane(&p, &MetricOptions::default());
        assert!(m.stars_used >= 10, "{m:?}");
        assert!(m.undersampled);
    }

    #[test]
    fn contrast_drops_with_blur_without_stars() {
        // een "maan": schijf met kraters, steeds waziger
        let mk = |blur: f64| {
            let s = vec![synth::SynthStar::donut(64.0, 64.0, 5e6, 40.0, 0.0, blur)];
            plane(128, 128, &s, 3.0, 9)
        };
        let c: Vec<f64> = [0.6, 2.0, 5.0]
            .iter()
            .map(|b| {
                let p = mk(*b);
                let (bg, n) = background_noise(&p);
                contrast(&p, bg, n)
            })
            .collect();
        assert!(c[0] > c[1] && c[1] > c[2], "{c:?}");
    }

    #[test]
    fn same_star_measurement_follows_given_positions() {
        let stars: Vec<_> = (0..6)
            .map(|i| synth::SynthStar::gauss(40.0 + 40.0 * i as f64, 50.0, 30_000.0, 1.5))
            .collect();
        let p = plane(280, 100, &stars, 5.0, 4);
        let pos: Vec<(f64, f64)> = stars
            .iter()
            .take(3)
            .map(|s| (s.x + 0.6, s.y - 0.4))
            .collect();
        let m = measure_at(&p, &pos, &MetricOptions::default());
        assert_eq!(m.stars_used, 3);
        assert!((m.hfr.unwrap() - 1.5 * 1.2533).abs() < 0.15);
    }

    #[test]
    fn bayer_frames_keep_full_resolution() {
        use crate::{Frame, SensorType};
        // sterren met kleur: rood sterker dan blauw; op volle resolutie gemeten
        let (w, h) = (240usize, 180usize);
        let stars: Vec<_> = (0..12)
            .map(|i| {
                synth::SynthStar::gauss(
                    30.0 + 50.0 * (i % 4) as f64 + 0.25,
                    30.0 + 55.0 * (i / 4) as f64 + 0.4,
                    60_000.0,
                    1.6,
                )
            })
            .collect();
        let mono = synth::render(w, h, &stars, 0.0, 0.0, 1);
        let mut data = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                let k = match (y & 1, x & 1) {
                    (0, 0) => 1.4,
                    (1, 1) => 0.5,
                    _ => 1.0,
                };
                data[y * w + x] = (2048.0 + mono[y * w + x] as f64 * k).min(16_383.0) as u16;
            }
        }
        let f = Frame {
            width: w as u32,
            height: h as u32,
            channels: 1,
            data,
            sensor: SensorType::Rggb,
            bayer_offset: (0, 0),
            exposure_s: 1.0,
            start: chrono::Utc::now(),
            light: true,
            bin: 1,
            gain: None,
            offset: None,
            temperature_c: None,
            pixel_um: (6.54, 6.54),
            camera_name: "test".into(),
            raw_file: None,
        };
        let (pl, m) = measure_frame(&f, None, 16_383, &MetricOptions::default());
        assert_eq!(pl.scale, 1.0);
        assert!(m.stars_used >= 10, "{m:?}");
        assert!((m.hfr.unwrap() - 1.6 * 1.2533).abs() < 0.2, "{:?}", m.hfr);
        // superpixels: halve resolutie, HFR in camerapixels ongeveer gelijk maar grover
        let sp = plane_from_frame(&f, None, 16_383, BayerMode::SuperPixel);
        assert_eq!(sp.scale, 2.0);
        let ms = measure_plane(&sp, &MetricOptions::default());
        assert!(ms.hfr.unwrap() > 1.5);
    }
}
