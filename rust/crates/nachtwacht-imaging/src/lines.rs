//! Defecte kolommen en rijen (en banding) vinden en wegwerken.
//!
//! Bron: Vicent Peris, "Correcting Defective Lines in PixInsight" (pixinsight.com), de
//! beschrijving van de scripts LinearDefectDetection en LinearPatternSubtraction. Alleen de
//! gepubliceerde stappen zijn gevolgd; er is geen scriptcode bekeken of overgenomen.
//!
//! Werkwijze:
//! 1. **Referentiebeeld**: alle subframes *zonder* uitlijnen middelen ([`integrate_mean`]); het
//!    lijnpatroon zit dan op dezelfde plek en komt boven de ruis uit.
//! 2. **Hele lijnen** ([`detect_entire`]): grote structuren weg, per lijn de mediaan na het
//!    wegwerpen van heldere pixels (sterren), de spreiding (MAD) van die medianen als maat,
//!    lijnen die meer dan `drempel` sigma afwijken zijn defect.
//! 3. **Deels defecte lijnen** ([`detect_partial`]): grote structuren weg, en het beeld met
//!    een stuk verschoven kopie van zichzelf vergelijken: waar een defect begint of eindigt,
//!    springt het niveau. Zie de functie voor waar we van Peris afwijken.
//! 4. **Correctie per subframe** ([`correct`]): per defect lijnstuk de mediaan van de kleine
//!    schalen (met twee keer heldere pixels weggooien) en die van het subframe aftrekken. De
//!    pixels zelf blijven dus echte meetwaarden, ze worden niet "overgeschilderd".
//!
//! Voor de Canon 6D is vooral de rij-variant nuttig: banding (horizontale strepen) is een
//! rijpatroon dat per opname anders is, dus [`correct`] met `hele beeld` op rijen.
//!
//! Intern werkt alles op kolommen; rijen worden eerst gespiegeld (getransponeerd).

use crate::gradient::large_scale;
use crate::stats::median_mad;
use crate::Image;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Columns,
    Rows,
}

/// Eén defect lijnstuk, zoals in een CosmeticCorrection-tabel: `Col x y0 y1` of `Row y x0 x1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Defect {
    pub axis_rows: bool,
    pub index: usize,
    pub start: usize,
    pub end: usize,
}

impl fmt::Display for Defect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let k = if self.axis_rows { "Row" } else { "Col" };
        write!(f, "{k} {} {} {}", self.index, self.start, self.end)
    }
}

/// Lees een defectentabel (regels `Col x y0 y1` / `Row y x0 x1`; andere regels worden overgeslagen).
pub fn parse_table(text: &str) -> Vec<Defect> {
    text.lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            let axis_rows = match p.first().map(|s| s.to_ascii_lowercase()) {
                Some(s) if s == "col" => false,
                Some(s) if s == "row" => true,
                _ => return None,
            };
            let n = |i: usize| p.get(i).and_then(|s| s.parse::<usize>().ok());
            Some(Defect {
                axis_rows,
                index: n(1)?,
                start: n(2)?,
                end: n(3)?,
            })
        })
        .collect()
}

pub fn format_table(defects: &[Defect]) -> String {
    defects.iter().map(|d| format!("{d}\n")).collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub axis: Axis,
    /// Grote structuren tot ongeveer 2^lagen pixels weghalen (Peris: 9 = 256 pixels).
    pub layers: u32,
    /// Heldere pixels per lijn weggooien boven dit aantal sigma (sterren).
    pub reject: f32,
    /// Optioneel: pixels van het oorspronkelijke beeld boven dit aantal sigma weggooien
    /// (grote heldere nevels en sterrenstelsels).
    pub global_reject: Option<f32>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            axis: Axis::Columns,
            layers: 9,
            reject: 2.0,
            global_reject: Some(5.0),
        }
    }
}

// --- Hulpfuncties ---------------------------------------------------------------------------

fn transpose(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0; w * h];
    for y in 0..h {
        for x in 0..w {
            out[x * h + y] = p[y * w + x];
        }
    }
    out
}

/// (vlak, breedte, hoogte) zo gedraaid dat de te behandelen lijnen kolommen zijn.
fn as_columns(p: &[f32], w: usize, h: usize, axis: Axis) -> (Vec<f32>, usize, usize) {
    match axis {
        Axis::Columns => (p.to_vec(), w, h),
        Axis::Rows => (transpose(p, w, h), h, w),
    }
}

fn from_columns(p: &[f32], w: usize, h: usize, axis: Axis) -> Vec<f32> {
    match axis {
        Axis::Columns => p.to_vec(),
        Axis::Rows => transpose(p, w, h), // w, h zijn hier de gedraaide maten
    }
}

fn median_of(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    *m
}

/// De kleine schalen: het vlak min de grote structuren. Eerst een mediaan over 9 pixels
/// dwars op de lijnen, zodat lijnen van één pixel breed niet in het grote-schaalmodel lekken.
pub fn small_scale(p: &[f32], w: usize, h: usize, layers: u32) -> Vec<f32> {
    let mut across = vec![0.0f32; w * h];
    crate::par::rows_mut(&mut across, w, crate::par::band_rows(w), |y0, band| {
        let mut win = [0.0f32; 9];
        for (r, arow) in band.chunks_mut(w).enumerate() {
            let y = y0 + r;
            let row = &p[y * w..(y + 1) * w];
            for (x, o) in arow.iter_mut().enumerate() {
                for (i, d) in (-4i64..=4).enumerate() {
                    win[i] = row[(x as i64 + d).clamp(0, w as i64 - 1) as usize];
                }
                *o = median_of(&mut win);
            }
        }
    });
    let ls = large_scale(&across, w, h, layers);
    p.iter().zip(&ls).map(|(a, b)| a - b).collect()
}

/// Welke pixels meetellen voor het hele beeld: optioneel het oorspronkelijke beeld onder
/// mediaan + `global`·σ (grote heldere nevels en sterrenstelsels eruit).
struct Rejection {
    keep: Vec<bool>,
    /// ruis (σ) van de kleine schalen
    sigma: f32,
    reject: f32,
}

fn rejection(orig: &[f32], ss: &[f32], o: &Options) -> Rejection {
    let lim_g = o.global_reject.map(|g| {
        let (m, mad) = median_mad(orig);
        m + g * 1.4826 * mad.max(1e-12)
    });
    Rejection {
        keep: orig.iter().map(|a| lim_g.is_none_or(|l| *a <= l)).collect(),
        sigma: 1.4826 * median_mad(ss).1.max(1e-12),
        reject: o.reject,
    }
}

/// Mediaan van kolom `x` over rijen `y0..=y1`, zonder heldere pixels: eerst de globale
/// afwijzing, dan binnen de lijn alles boven de eigen mediaan + `reject`·σ (sterren).
fn column_median(ss: &[f32], r: &Rejection, w: usize, x: usize, y0: usize, y1: usize) -> f32 {
    let mut v: Vec<f32> = (y0..=y1)
        .map(|y| y * w + x)
        .filter(|i| r.keep[*i])
        .map(|i| ss[i])
        .collect();
    let m = median_of(&mut v.clone());
    v.retain(|a| *a <= m + r.reject * r.sigma);
    if v.is_empty() {
        return m;
    }
    median_of(&mut v)
}

// --- Detectie -------------------------------------------------------------------------------

/// Halve breedte van de buurt waartegen een lijn vergeleken wordt.
const K: i64 = 8;

/// Waarde van elke lijn min de mediaan van zijn buren (±`K`, zonder zichzelf). Zo telt alleen
/// wat van lijn tot lijn verschilt, en niet wat er van de grote structuren is blijven hangen.
fn minus_neighbours(v: &[f32]) -> Vec<f32> {
    let n = v.len() as i64;
    (0..n)
        .map(|x| {
            let mut nb: Vec<f32> = (-K..=K)
                .filter(|d| *d != 0 && (0..n).contains(&(x + d)))
                .map(|d| v[(x + d) as usize])
                .collect();
            v[x as usize]
                - if nb.is_empty() {
                    0.0
                } else {
                    median_of(&mut nb)
                }
        })
        .collect()
}

/// Per pixel: waarde min de mediaan van dezelfde rij over ±2 kolommen (dwars op de lijnen).
fn highpass_across(p: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0; w * h];
    let mut win = [0.0f32; 5];
    for y in 0..h {
        let row = &p[y * w..(y + 1) * w];
        for x in 0..w {
            for (i, d) in (-2i64..=2).enumerate() {
                win[i] = row[(x as i64 + d).clamp(0, w as i64 - 1) as usize];
            }
            out[y * w + x] = row[x] - median_of(&mut win);
        }
    }
    out
}

/// Uitkomst van [`detect_entire`] voor één vlak.
#[derive(Debug, Clone)]
pub struct EntireDetection {
    /// Mediaan van elke lijn (kleine schalen).
    pub line_median: Vec<f32>,
    /// Afwijking van elke lijn in sigma (|mediaan − mediaan van alle lijnen| / σ).
    pub sigmas: Vec<f32>,
    pub defects: Vec<Defect>,
}

/// Hele defecte lijnen in één vlak.
pub fn detect_entire(
    plane: &[f32],
    w: usize,
    h: usize,
    o: &Options,
    threshold: f32,
) -> EntireDetection {
    let (p, cw, ch) = as_columns(plane, w, h, o.axis);
    let ss = small_scale(&p, cw, ch, o.layers);
    let rej = rejection(&p, &ss, o);
    let meds: Vec<f32> = (0..cw)
        .map(|x| column_median(&ss, &rej, cw, x, 0, ch - 1))
        .collect();
    let rel = minus_neighbours(&meds);
    let (m, mad) = median_mad(&rel);
    let sigma = 1.4826 * mad.max(1e-12);
    let sigmas: Vec<f32> = rel.iter().map(|v| (v - m).abs() / sigma).collect();
    let defects = sigmas
        .iter()
        .enumerate()
        .filter(|(_, s)| **s >= threshold)
        .map(|(x, _)| Defect {
            axis_rows: o.axis == Axis::Rows,
            index: x,
            start: 0,
            end: ch - 1,
        })
        .collect();
    EntireDetection {
        line_median: meds,
        sigmas,
        defects,
    }
}

/// Uitkomst van [`detect_partial`]: waar deels defecte lijnen beginnen of eindigen.
#[derive(Debug, Clone)]
pub struct PartialDetection {
    /// (lijn, positie langs de lijn) van elk begin of einde van een defect.
    pub origins: Vec<(usize, usize)>,
    /// Waar de sprong boven de drempel uitkwam (zelfde vorm als het invoervlak).
    pub detection: Vec<bool>,
}

/// Begin- en eindpunten van deels defecte lijnen. `shift` = verschuiving in pixels (Peris:
/// 50 à 100); defecten korter dan de halve verschuiving worden niet gevonden.
///
/// Zelfde idee als bij Peris (het beeld met zichzelf vergelijken, `shift` pixels verschoven
/// langs de lijn, zodat het begin van een defect oplicht), met twee eigen keuzes:
/// in plaats van een morfologische mediaan gebruiken we een afgekapt gemiddelde over het
/// venster (sterren worden eerst op ±3σ afgekapt), en de drempel geldt voor de sprong zelf,
/// gedeeld door zijn eigen ruis. Dan betekent "4 sigma" ook echt 4 sigma, ook bij 20 MP.
/// Een gevonden punt telt alleen als de afwijking tot de rand doorloopt (het hele stuk vóór
/// tegen het hele stuk ná), zodat lokale ruis of een nevelrand geen defect wordt.
pub fn detect_partial(
    plane: &[f32],
    w: usize,
    h: usize,
    o: &Options,
    shift: usize,
    threshold: f32,
) -> PartialDetection {
    let (p, cw, ch) = as_columns(plane, w, h, o.axis);
    let shift = shift.clamp(4, (ch / 3).max(4));
    // 1. grote structuren weg, en alles wat over meerdere kolommen gelijk loopt (nevels,
    //    gradiënten, banding): lijnen van één pixel blijven over
    let hp = highpass_across(&small_scale(&p, cw, ch, o.layers), cw, ch);
    // 2. sterren en andere uitschieters afkappen op ±3σ
    let (m, mad) = median_mad(&hp);
    let sigma = 1.4826 * mad.max(1e-12);
    let clip: Vec<f32> = hp
        .iter()
        .map(|v| (v - m).clamp(-3.0 * sigma, 3.0 * sigma))
        .collect();
    let sd = (clip.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / clip.len() as f64).sqrt();
    // ruis van (gemiddelde na − gemiddelde voor) over twee vensters van `shift`
    let noise = sd * (2.0 / shift as f64).sqrt();
    let mut detection = vec![false; cw * ch];
    let mut origins = vec![];
    let mut cum = vec![0.0f64; ch + 1];
    for x in 0..cw {
        for y in 0..ch {
            cum[y + 1] = cum[y] + clip[y * cw + x] as f64;
        }
        // 3. sprong op elke positie: gemiddelde [y, y+shift) min [y−shift, y)
        let mut peaks: Vec<(usize, f64)> = vec![];
        let mut best: Option<(usize, f64)> = None;
        for y in shift..=ch - shift {
            let after = (cum[y + shift] - cum[y]) / shift as f64;
            let before = (cum[y] - cum[y - shift]) / shift as f64;
            let t = ((after - before) / noise).abs();
            let hit = t >= threshold as f64;
            detection[y * cw + x] = hit;
            // 4. per aaneengesloten stuk boven de drempel: de piek is het begin/einde
            match (&mut best, hit) {
                (Some((by, bt)), true) => {
                    if t > *bt {
                        *by = y;
                        *bt = t;
                    }
                }
                (None, true) => best = Some((y, t)),
                (Some(b), false) => {
                    peaks.push(*b);
                    best = None;
                }
                (None, false) => {}
            }
        }
        peaks.extend(best);
        // 5. pieken dichter dan `shift` bij elkaar horen bij dezelfde sprong (ruis kan één
        //    stuk boven de drempel in tweeën breken): alleen de sterkste telt
        peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut kept: Vec<usize> = vec![];
        for (y, _) in peaks {
            if kept.iter().all(|k| k.abs_diff(y) >= shift) && persists(&cum, y, sd, threshold) {
                kept.push(y);
            }
        }
        kept.sort_unstable();
        origins.extend(kept.into_iter().map(|y| (x, y)));
    }
    let detection = from_columns(
        &detection
            .iter()
            .map(|b| *b as u8 as f32)
            .collect::<Vec<_>>(),
        cw,
        ch,
        o.axis,
    )
    .iter()
    .map(|v| *v > 0.5)
    .collect();
    PartialDetection { origins, detection }
}

/// Een echte deels defecte lijn blijft afwijken tot de rand: de sprong moet ook gelden tussen
/// het hele stuk vóór en het hele stuk ná het punt (lokale ruis of een nevelrand niet).
fn persists(cum: &[f64], y: usize, sd: f64, threshold: f32) -> bool {
    let n = cum.len() - 1;
    let (a, b) = (y as f64, (n - y) as f64);
    let before = cum[y] / a;
    let after = (cum[n] - cum[y]) / b;
    let noise = sd * (1.0 / a + 1.0 / b).sqrt();
    ((after - before) / noise).abs() >= threshold as f64
}

/// Hele en deels defecte lijnen samen als defectentabel. Een lijn met een begin- of eindpunt
/// wordt op die punten in stukken geknipt (zoals `Col 619 0 1049` en `Col 619 1050 2047`).
pub fn defect_table(
    entire: &EntireDetection,
    partial: Option<&PartialDetection>,
    o: &Options,
    line_len: usize,
) -> Vec<Defect> {
    let rows = o.axis == Axis::Rows;
    let mut out: Vec<Defect> = entire.defects.clone();
    if let Some(p) = partial {
        let mut by_line: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
        for (x, y) in &p.origins {
            by_line.entry(*x).or_default().push(*y);
        }
        for (x, mut cuts) in by_line {
            // een lijn met een begin- of eindpunt wordt in stukken gecorrigeerd, ook als hij
            // als geheel al opviel
            out.retain(|d| d.index != x);
            cuts.sort_unstable();
            cuts.dedup();
            let mut s = 0;
            for c in cuts.into_iter().chain([line_len]) {
                if c > s {
                    out.push(Defect {
                        axis_rows: rows,
                        index: x,
                        start: s,
                        end: c - 1,
                    });
                }
                s = c;
            }
        }
    }
    out.sort();
    out
}

// --- Correctie ------------------------------------------------------------------------------

/// Trek het lijnpatroon van één vlak af. Met `defects` alleen die lijnstukken; met
/// `entire_image` alle lijnen (lijnen die in de tabel staan dan per stuk). Geeft het
/// afgetrokken patroon terug.
pub fn correct_plane(
    plane: &mut [f32],
    w: usize,
    h: usize,
    o: &Options,
    defects: &[Defect],
    entire_image: bool,
) -> Vec<f32> {
    let rows = o.axis == Axis::Rows;
    let (mut p, cw, ch) = as_columns(plane, w, h, o.axis);
    let ss = small_scale(&p, cw, ch, o.layers);
    let rej = rejection(&p, &ss, o);
    let mut segments: Vec<(usize, usize, usize)> = defects
        .iter()
        .filter(|d| d.axis_rows == rows && d.index < cw)
        .map(|d| (d.index, d.start.min(ch - 1), d.end.min(ch - 1)))
        .collect();
    if entire_image {
        for x in 0..cw {
            if !segments.iter().any(|s| s.0 == x) {
                segments.push((x, 0, ch - 1));
            }
        }
    }
    // Alleen het verschil met de buurlijnen aftrekken (mediaan van ±8 lijnen, zonder lijnen
    // uit de tabel): zo blijft wat op grote schaal in de kleine schalen achterbleef (randen,
    // gradiënten) staan, en verdwijnt alleen het lijnpatroon.
    let listed: std::collections::HashSet<usize> = defects
        .iter()
        .filter(|d| d.axis_rows == rows)
        .map(|d| d.index)
        .collect();
    let full: Vec<f32> =
        crate::par::map(cw, cw * ch, |x| column_median(&ss, &rej, cw, x, 0, ch - 1));
    let line_median = |x: usize, y0: usize, y1: usize| {
        if y0 == 0 && y1 == ch - 1 {
            full[x]
        } else {
            column_median(&ss, &rej, cw, x, y0, y1)
        }
    };
    let mut pattern = vec![0.0f32; cw * ch];
    for (x, y0, y1) in segments {
        if y1 < y0 {
            continue;
        }
        let mut nb: Vec<f32> = (-K..=K)
            .filter(|d| *d != 0)
            .map(|d| x as i64 + d)
            .filter(|xx| (0..cw as i64).contains(xx))
            .map(|xx| xx as usize)
            .filter(|xx| entire_image || !listed.contains(xx))
            .map(|xx| line_median(xx, y0, y1))
            .collect();
        let base = if nb.is_empty() {
            0.0
        } else {
            median_of(&mut nb)
        };
        let m = line_median(x, y0, y1) - base;
        for y in y0..=y1 {
            pattern[y * cw + x] = m;
            p[y * cw + x] -= m;
        }
    }
    plane.copy_from_slice(&from_columns(&p, cw, ch, o.axis));
    from_columns(&pattern, cw, ch, o.axis)
}

/// [`correct_plane`] voor alle kanalen. Geeft het patroon als beeld terug.
pub fn correct(img: &mut Image, o: &Options, defects: &[Defect], entire_image: bool) -> Image {
    let (w, h) = (img.width, img.height);
    let mut pattern = Image::new(w, h, img.channels);
    // de kanalen zijn onafhankelijk: tegelijk
    let n = img.plane_len().max(1);
    let jobs: Vec<_> = img
        .data
        .chunks_mut(n)
        .zip(pattern.data.chunks_mut(n))
        .collect();
    crate::par::for_each_owned(jobs, |_, (plane, pat)| {
        pat.copy_from_slice(&correct_plane(plane, w, h, o, defects, entire_image));
    });
    pattern
}

/// Referentiebeeld: het gemiddelde van niet-uitgelijnde subframes.
pub fn integrate_mean(frames: &[Image]) -> Result<Image, String> {
    let first = frames.first().ok_or("geen beelden")?;
    let mut out = Image::new(first.width, first.height, first.channels);
    for f in frames {
        if (f.width, f.height, f.channels) != (first.width, first.height, first.channels) {
            return Err("niet alle beelden zijn even groot".into());
        }
        for (o, v) in out.data.iter_mut().zip(&f.data) {
            *o += *v;
        }
    }
    let n = frames.len() as f32;
    out.data.iter_mut().for_each(|v| *v /= n);
    Ok(out)
}

/// Spreiding van lijn tot lijn (mediaan per lijn min die van de buren, σ via MAD):
/// de maat voor hoe sterk het lijnpatroon is, los van nevels en gradiënten.
pub fn line_noise(plane: &[f32], w: usize, h: usize, axis: Axis) -> f32 {
    let (p, cw, ch) = as_columns(plane, w, h, axis);
    let meds: Vec<f32> = (0..cw)
        .map(|x| {
            let mut v: Vec<f32> = (0..ch).map(|y| p[y * cw + x]).collect();
            median_of(&mut v)
        })
        .collect();
    1.4826 * median_mad(&minus_neighbours(&meds)).1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Testbeeld: ruis, een grote "nevel", sterren, hele en deels defecte kolommen.
    fn synthetic(w: usize, h: usize, noise: f32) -> (Vec<f32>, Vec<usize>, Vec<(usize, usize)>) {
        let mut state: u64 = 0x2545_F491_4F6C_DD1D;
        let mut rnd = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f32 / (1u64 << 53) as f32
        };
        let entire = vec![37, 90, 91, 150];
        let partial = vec![(60, 120), (200, 150)]; // (kolom, beginrij): defect vanaf daar omlaag
        let mut p = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                let n = (rnd() + rnd() + rnd() - 1.5) * 2.0 * noise;
                let (dx, dy) = (x as f32 - 130.0, y as f32 - 100.0);
                let neb = 0.3 * (-(dx * dx + dy * dy) / (2.0 * 45.0f32.powi(2))).exp();
                p[y * w + x] = 0.1 + neb + n;
            }
        }
        for (sx, sy) in [(20, 30), (100, 170), (170, 60), (230, 200), (61, 200)] {
            for y in sy - 3..=sy + 3 {
                for x in sx - 3..=sx + 3 {
                    let d2 =
                        ((x as f32 - sx as f32).powi(2) + (y as f32 - sy as f32).powi(2)) / 2.0;
                    p[y * w + x] += 0.6 * (-d2).exp();
                }
            }
        }
        for &x in &entire {
            for y in 0..h {
                p[y * w + x] += 0.012;
            }
        }
        for &(x, y0) in &partial {
            for y in y0..h {
                p[y * w + x] -= 0.015;
            }
        }
        (p, entire, partial)
    }

    #[test]
    fn table_roundtrip() {
        let t = "Col 570 1559 2047\nRow 12 0 5471\n# commentaar\nCol 580 0 2047\n";
        let d = parse_table(t);
        assert_eq!(d.len(), 3);
        assert_eq!(
            d[1],
            Defect {
                axis_rows: true,
                index: 12,
                start: 0,
                end: 5471
            }
        );
        assert_eq!(
            format_table(&d),
            "Col 570 1559 2047\nRow 12 0 5471\nCol 580 0 2047\n"
        );
    }

    #[test]
    fn finds_entire_and_partial_columns() {
        let (w, h) = (256, 240);
        // referentie: gemiddelde van ~16 subframes, dus weinig ruis
        let (p, entire, partial) = synthetic(w, h, 0.003);
        let o = Options {
            layers: 4,
            ..Default::default()
        };
        let e = detect_entire(&p, w, h, &o, 4.0);
        let found: Vec<usize> = e.defects.iter().map(|d| d.index).collect();
        // de deels defecte kolommen 60 en 200 mogen hier ook opvallen
        let strict: Vec<usize> = found
            .iter()
            .copied()
            .filter(|x| *x != 60 && *x != 200)
            .collect();
        assert_eq!(strict, entire, "sigmas {:?}", &e.sigmas[85..95]);
        let pd = detect_partial(&p, w, h, &o, 50, 4.0);
        for &(x, y0) in &partial {
            assert!(
                pd.origins
                    .iter()
                    .any(|(ox, oy)| *ox == x && oy.abs_diff(y0) <= 3),
                "kolom {x} vanaf {y0} niet gevonden: {:?}",
                pd.origins
            );
        }
        // geen valse begin-punten in gezonde kolommen
        let bad: Vec<_> = pd
            .origins
            .iter()
            .filter(|(x, _)| !partial.iter().any(|(px, _)| px == x) && !entire.contains(x))
            .collect();
        assert!(bad.is_empty(), "vals: {bad:?}");
        let table = defect_table(&e, Some(&pd), &o, h);
        assert!(table.contains(&Defect {
            axis_rows: false,
            index: 37,
            start: 0,
            end: h - 1
        }));
        assert!(table
            .iter()
            .any(|d| d.index == 60 && d.end == h - 1 && d.start.abs_diff(120) <= 3));
        assert!(table.iter().any(|d| d.index == 60 && d.start == 0));
        assert!(!table
            .iter()
            .any(|d| d.index == 60 && d.start == 0 && d.end == h - 1));
    }

    #[test]
    fn correction_removes_columns_but_keeps_stars_and_nebula() {
        let (w, h) = (256, 240);
        // detecteren op de referentie, corrigeren op één (ruiziger) subframe
        let (reference, _, _) = synthetic(w, h, 0.003);
        let (p, _, _) = synthetic(w, h, 0.012);
        let o = Options {
            layers: 4,
            ..Default::default()
        };
        let e = detect_entire(&reference, w, h, &o, 4.0);
        let pd = detect_partial(&reference, w, h, &o, 50, 4.0);
        let table = defect_table(&e, Some(&pd), &o, h);
        let mut img = Image {
            width: w,
            height: h,
            channels: 1,
            data: p.clone(),
        };
        let before = line_noise(&p, w, h, Axis::Columns);
        let col37 =
            |d: &[f32]| (0..h).map(|y| d[y * w + 37] - d[y * w + 36]).sum::<f32>() / h as f32;
        assert!(col37(&p) > 0.009);
        let pat = correct(&mut img, &o, &table, false);
        assert!(col37(&img.data).abs() < 0.003, "{}", col37(&img.data));
        assert_eq!(pat.data[100 * w + 36], 0.0); // gezonde kolommen blijven onaangeroerd
                                                 // deel van kolom 60 onder rij 120 is ook goed (mediaan: de ster op (61, 200) telt niet mee)
        let mut d: Vec<f32> = (140..h)
            .map(|y| img.data[y * w + 60] - img.data[y * w + 59])
            .collect();
        let part = median_of(&mut d);
        assert!(part.abs() < 0.004, "{part}");
        // ster en nevel blijven staan
        assert!(img.data[170 * w + 100] > 0.6);
        assert!((img.data[100 * w + 130] - p[100 * w + 130]).abs() < 0.01);
        let after = line_noise(&img.data, w, h, Axis::Columns);
        assert!(after <= before, "{before} -> {after}");
    }

    #[test]
    fn row_banding_like_canon() {
        // 6D-achtige banding: elke rij een eigen kleine verschuiving
        let (w, h) = (256, 240);
        let (clean, _, _) = synthetic(w, h, 0.012);
        let mut p = clean.clone();
        let mut s: u32 = 7;
        for y in 0..h {
            s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let off = ((s >> 16) % 100) as f32 / 100.0 * 0.01 - 0.005;
            for x in 0..w {
                p[y * w + x] += off;
            }
        }
        let o = Options {
            axis: Axis::Rows,
            layers: 4,
            ..Default::default()
        };
        let diff = |d: &[f32]| d.iter().zip(&clean).map(|(a, b)| a - b).collect::<Vec<_>>();
        let before = line_noise(&diff(&p), w, h, Axis::Rows);
        let mut img = Image {
            width: w,
            height: h,
            channels: 1,
            data: p,
        };
        let pattern = correct(&mut img, &o, &[], true);
        let after = line_noise(&diff(&img.data), w, h, Axis::Rows);
        assert!(after < before * 0.5, "{before} -> {after}");
        assert_eq!(pattern.data.len(), w * h);
    }

    #[test]
    fn reference_is_mean() {
        let a = Image {
            width: 2,
            height: 1,
            channels: 1,
            data: vec![1.0, 3.0],
        };
        let b = Image {
            width: 2,
            height: 1,
            channels: 1,
            data: vec![3.0, 5.0],
        };
        assert_eq!(integrate_mean(&[a, b]).unwrap().data, vec![2.0, 4.0]);
    }
}
