//! Annotatie: de namen van de objecten in een opgelost beeld erop tekenen.
//!
//! De objecten komen uit de zoekcatalogus van de app (OpenNGC, zie
//! [`nachtwacht_core::catalog::SEARCH_SOURCE`]); hun plek in het beeld volgt uit de WCS. Om
//! elk object komt een cirkel ter grootte van het object, met de naam ernaast, en in de hoek
//! een kompas (noord en oost). De letters komen uit een eigen puntmatrix van 5 × 7, zodat de
//! opdrachtregel geen lettertype nodig heeft.

use std::path::Path;

use nachtwacht_core::catalog;
use nachtwacht_imaging::image::Image;

use crate::wcs::Wcs;

/// Een object in het beeld.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub name: String,
    pub common: String,
    pub kind: String,
    /// Plek in pixels.
    pub x: f64,
    pub y: f64,
    /// Straal in pixels (halve grootste maat; 0 = onbekend).
    pub radius: f64,
    pub mag: f64,
}

impl Label {
    /// De tekst bij het object: de naam, met de gewone naam erachter als die er is.
    pub fn text(&self) -> String {
        if self.common.is_empty() {
            self.name.clone()
        } else {
            format!("{} {}", self.name, self.common)
        }
    }
}

fn is_messier(name: &str) -> bool {
    name.len() > 1 && name.starts_with('M') && name[1..].chars().all(|c| c.is_ascii_digit())
}

/// De objecten uit de catalogus die in een beeld van `w` × `h` liggen, de belangrijkste
/// eerst (Messier, dan met een eigen naam, dan op helderheid), hooguit `max`.
pub fn labels(wcs: &Wcs, (w, h): (usize, usize), max: usize) -> Vec<Label> {
    let scale = wcs.scale_arcsec().max(1e-6);
    let (cra, cdec) = wcs.pixel_to_sky(w as f64 / 2.0, h as f64 / 2.0);
    // alles buiten de omgeschreven cirkel (plus een graad voor grote objecten) valt af
    let reach = (w as f64).hypot(h as f64) / 2.0 * scale / 3600.0 + 1.0;
    let c = crate::wcs::unit(cra, cdec);
    let mut out: Vec<Label> = catalog::search_objects()
        .iter()
        .filter_map(|f| {
            let t = &f.target;
            let (ra, dec) = (t.ra_h * 15.0, t.dec_d);
            let u = crate::wcs::unit(ra, dec);
            let cosd = c[0] * u[0] + c[1] * u[1] + c[2] * u[2];
            if cosd < reach.to_radians().cos() {
                return None;
            }
            let (x, y) = wcs.sky_to_pixel(ra, dec)?;
            let radius = t.size_w.max(t.size_h).max(0.0) * 60.0 / 2.0 / scale;
            // het midden in beeld, of een groot object dat er voor een flink deel in steekt
            let m = (radius * 0.5).min(w.min(h) as f64 / 4.0);
            (x >= -m && y >= -m && x < w as f64 + m && y < h as f64 + m).then(|| Label {
                name: t.name.clone(),
                common: t.common.clone(),
                kind: t.kind.clone(),
                x,
                y,
                radius,
                mag: t.mag,
            })
        })
        .collect();
    let rank = |l: &Label| {
        if is_messier(&l.name) {
            0
        } else if !l.common.is_empty() {
            1
        } else {
            2
        }
    };
    out.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then(a.mag.total_cmp(&b.mag))
            .then(b.radius.total_cmp(&a.radius))
    });
    out.truncate(max);
    out
}

/// Puntmatrix 5 × 7: per teken zeven rijen, bit 4 is de linkerkolom.
fn glyph(c: char) -> [u8; 7] {
    let rows: [&str; 7] = match c.to_ascii_uppercase() {
        'A' => [
            ".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'B' => [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
        'C' => [
            ".###.", "#...#", "#....", "#....", "#....", "#...#", ".###.",
        ],
        'D' => [
            "####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####.",
        ],
        'E' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
        'F' => [
            "#####", "#....", "#....", "####.", "#....", "#....", "#....",
        ],
        'G' => [
            ".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".###.",
        ],
        'H' => [
            "#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#",
        ],
        'I' => [
            ".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        'J' => [
            "..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##..",
        ],
        'K' => [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
        'L' => [
            "#....", "#....", "#....", "#....", "#....", "#....", "#####",
        ],
        'M' => [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
        'N' => [
            "#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#",
        ],
        'O' => [
            ".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'P' => [
            "####.", "#...#", "#...#", "####.", "#....", "#....", "#....",
        ],
        'Q' => [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
        'R' => [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
        'S' => [
            ".####", "#....", "#....", ".###.", "....#", "....#", "####.",
        ],
        'T' => [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
        'U' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###.",
        ],
        'V' => [
            "#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#..",
        ],
        'W' => [
            "#...#", "#...#", "#...#", "#.#.#", "#.#.#", "##.##", "#...#",
        ],
        'X' => [
            "#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#",
        ],
        'Y' => [
            "#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#..",
        ],
        'Z' => [
            "#####", "....#", "...#.", "..#..", ".#...", "#....", "#####",
        ],
        '0' => [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
        '1' => [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
        '2' => [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
        '3' => [
            "####.", "....#", "....#", ".###.", "....#", "....#", "####.",
        ],
        '4' => [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
        '5' => [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
        '6' => [
            ".###.", "#....", "#....", "####.", "#...#", "#...#", ".###.",
        ],
        '7' => [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
        '8' => [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
        '9' => [
            ".###.", "#...#", "#...#", ".####", "....#", "....#", ".###.",
        ],
        '-' => [
            ".....", ".....", ".....", "#####", ".....", ".....", ".....",
        ],
        '+' => [
            ".....", "..#..", "..#..", "#####", "..#..", "..#..", ".....",
        ],
        '.' => [
            ".....", ".....", ".....", ".....", ".....", ".....", "..#..",
        ],
        ',' => [
            ".....", ".....", ".....", ".....", ".....", "..#..", ".#...",
        ],
        '\'' => [
            "..#..", "..#..", ".....", ".....", ".....", ".....", ".....",
        ],
        '/' => [
            "....#", "....#", "...#.", "..#..", ".#...", "#....", "#....",
        ],
        '(' => [
            "...#.", "..#..", ".#...", ".#...", ".#...", "..#..", "...#.",
        ],
        ')' => [
            ".#...", "..#..", "...#.", "...#.", "...#.", "..#..", ".#...",
        ],
        ':' => [
            ".....", "..#..", ".....", ".....", ".....", "..#..", ".....",
        ],
        '°' => [
            ".##..", "#..#.", "#..#.", ".##..", ".....", ".....", ".....",
        ],
        ' ' => [
            ".....", ".....", ".....", ".....", ".....", ".....", ".....",
        ],
        _ => [
            ".###.", "#...#", "....#", "...#.", "..#..", ".....", "..#..",
        ],
    };
    let mut g = [0u8; 7];
    for (r, row) in rows.iter().enumerate() {
        for (k, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                g[r] |= 1 << (4 - k);
            }
        }
    }
    g
}

/// Letters met een accent naar de kale letter (de puntmatrix kent alleen ASCII).
fn plain(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Ä' | 'Å' => 'A',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ë' => 'E',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ï' => 'I',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ö' | 'Ø' => 'O',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ü' => 'U',
        'ç' | 'Ç' => 'C',
        'ñ' | 'Ñ' => 'N',
        '’' | '‘' => '\'',
        '–' | '—' => '-',
        c => c,
    }
}

/// Een RGB-beeld van 8 bits om op te tekenen.
struct Canvas<'a> {
    rgb: &'a mut [u8],
    w: usize,
    h: usize,
}

impl Canvas<'_> {
    #[inline]
    fn put(&mut self, x: i64, y: i64, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let i = (y as usize * self.w + x as usize) * 3;
            self.rgb[i..i + 3].copy_from_slice(&c);
        }
    }

    fn dot(&mut self, x: f64, y: f64, t: i64, c: [u8; 3]) {
        let (x, y) = (x.round() as i64 - t / 2, y.round() as i64 - t / 2);
        for dy in 0..t.max(1) {
            for dx in 0..t.max(1) {
                self.put(x + dx, y + dy, c);
            }
        }
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64), t: i64, c: [u8; 3]) {
        let n = (b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil().max(1.0) as usize;
        for k in 0..=n {
            let f = k as f64 / n as f64;
            self.dot(a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f, t, c);
        }
    }

    fn circle(&mut self, (cx, cy): (f64, f64), r: f64, t: i64, c: [u8; 3]) {
        let n = ((2.0 * std::f64::consts::PI * r).ceil() as usize).clamp(24, 20_000);
        for k in 0..n {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            self.dot(cx + r * a.cos(), cy + r * a.sin(), t, c);
        }
    }

    /// Tekst met de linkerbovenhoek op `(x, y)`, `s` beeldpixels per punt, met een donkere
    /// rand zodat hij op elke achtergrond leesbaar is.
    fn text(&mut self, x: i64, y: i64, text: &str, s: i64, c: [u8; 3]) {
        for pass in 0..2 {
            for (k, ch) in text.chars().map(plain).enumerate() {
                let g = glyph(ch);
                let gx = x + k as i64 * 6 * s;
                for (r, bits) in g.iter().enumerate() {
                    for col in 0..5 {
                        if bits & (1 << (4 - col)) == 0 {
                            continue;
                        }
                        let (px, py) = (gx + col * s, y + r as i64 * s);
                        let (grow, colour) = if pass == 0 { (1, [0, 0, 0]) } else { (0, c) };
                        for dy in -grow..s + grow {
                            for dx in -grow..s + grow {
                                self.put(px + dx, py + dy, colour);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Breedte en hoogte van een tekst in beeldpixels.
fn text_size(text: &str, s: i64) -> (i64, i64) {
    (text.chars().count() as i64 * 6 * s - s, 7 * s)
}

#[derive(Debug, Clone, Copy)]
pub struct DrawOptions {
    pub colour: [u8; 3],
    /// Kompas (noord en oost) in de hoek.
    pub compass: bool,
    /// Beeldpixels per punt van de letters; 0 = passend bij de beeldgrootte.
    pub text_scale: usize,
}

impl Default for DrawOptions {
    fn default() -> Self {
        Self {
            colour: [120, 220, 255],
            compass: true,
            text_scale: 0,
        }
    }
}

/// Teken cirkels en namen in een RGB-beeld van 8 bits (`w` × `h`). Geeft terug hoeveel namen
/// een plek kregen (namen die een andere zouden overlappen, vallen af; de cirkel blijft).
pub fn draw(
    rgb: &mut [u8],
    (w, h): (usize, usize),
    wcs: &Wcs,
    labels: &[Label],
    o: &DrawOptions,
) -> usize {
    let s = if o.text_scale > 0 {
        o.text_scale as i64
    } else {
        ((w.max(h) as f64 / 700.0).round() as i64).max(1)
    };
    let t = (s + 1) / 2;
    let mut cv = Canvas { rgb, w, h };
    let mut boxes: Vec<[i64; 4]> = vec![];
    let mut placed = 0;
    for l in labels {
        let mut r = l.radius.max(6.0 * s as f64);
        if r > 0.45 * w.min(h) as f64 {
            // groter dan het beeld: een kruisje op het midden in plaats van een cirkel
            r = 6.0 * s as f64;
            for (dx, dy) in [(1.0, 0.0), (0.0, 1.0)] {
                let (a, b) = (
                    (l.x - dx * 2.0 * r, l.y - dy * 2.0 * r),
                    (l.x + dx * 2.0 * r, l.y + dy * 2.0 * r),
                );
                cv.line(a, b, t + 2, [0, 0, 0]);
                cv.line(a, b, t, o.colour);
            }
        } else {
            cv.circle((l.x, l.y), r + 1.0, t + 2, [0, 0, 0]);
            cv.circle((l.x, l.y), r + 1.0, t, o.colour);
        }
        let text = l.text();
        let (tw, th) = text_size(&text, s);
        let d = r * std::f64::consts::FRAC_1_SQRT_2 + 2.0 * s as f64;
        let (cx, cy) = (l.x.round() as i64, l.y.round() as i64);
        let d = d.round() as i64;
        // rechtsonder, rechtsboven, linksonder, linksboven
        let spots = [
            (cx + d, cy + d),
            (cx + d, cy - d - th),
            (cx - d - tw, cy + d),
            (cx - d - tw, cy - d - th),
        ];
        let free = spots.iter().find(|(x, y)| {
            let b = [*x - s, *y - s, *x + tw + s, *y + th + s];
            b[0] >= 0
                && b[1] >= 0
                && b[2] < w as i64
                && b[3] < h as i64
                && !boxes
                    .iter()
                    .any(|o| b[0] < o[2] && o[0] < b[2] && b[1] < o[3] && o[1] < b[3])
        });
        if let Some((x, y)) = free {
            cv.text(*x, *y, &text, s, o.colour);
            boxes.push([*x - s, *y - s, *x + tw + s, *y + th + s]);
            placed += 1;
        }
    }
    if o.compass {
        let (cra, cdec) = wcs.pixel_to_sky(w as f64 / 2.0, h as f64 / 2.0);
        let step = 0.01;
        let dir = |ra: f64, dec: f64| {
            let (x, y) = wcs.sky_to_pixel(ra, dec)?;
            let (dx, dy) = (x - w as f64 / 2.0, y - h as f64 / 2.0);
            let n = dx.hypot(dy);
            (n > 1e-9).then_some((dx / n, dy / n))
        };
        let north = dir(cra, (cdec + step).min(89.999));
        let east = dir(cra + step / cdec.to_radians().cos().max(0.01), cdec);
        let len = 28.0 * s as f64;
        let origin = (w as f64 - len - 16.0 * s as f64, len + 16.0 * s as f64);
        for (d, name) in [(north, "N"), (east, "E")] {
            let Some((dx, dy)) = d else { continue };
            let tip = (origin.0 + dx * len, origin.1 + dy * len);
            cv.line(origin, tip, t + 2, [0, 0, 0]);
            cv.line(origin, tip, t, o.colour);
            let (tw, th) = text_size(name, s);
            cv.text(
                (tip.0 + dx * 6.0 * s as f64) as i64 - tw / 2,
                (tip.1 + dy * 6.0 * s as f64) as i64 - th / 2,
                name,
                s,
                o.colour,
            );
        }
    }
    placed
}

/// Maak van een (lineair of al bewerkt) beeld een RGB-beeld van 8 bits; een lineair beeld
/// krijgt eerst een automatische stretch.
pub fn to_rgb8(img: &Image, linear: bool) -> Vec<u8> {
    let mut im = img.clone();
    if linear {
        nachtwacht_imaging::stretch::auto_stretch(&mut im, true, 0.2);
    }
    im.clamp01();
    let n = im.plane_len();
    let mut rgb = vec![0u8; n * 3];
    for i in 0..n {
        for c in 0..3 {
            let v = im.data[c.min(im.channels - 1) * n + i];
            rgb[i * 3 + c] = (v * 255.0).round() as u8;
        }
    }
    rgb
}

/// Is dit beeld nog lineair (donker, de meeste pixels dicht bij nul)?
pub fn looks_linear(img: &Image) -> bool {
    nachtwacht_imaging::stats::median(img.plane(0)) < 0.08
}

/// Annoteer `img` en bewaar het als JPG. Geeft de objecten terug en hoeveel namen getekend
/// zijn.
pub fn save_jpg(
    img: &Image,
    wcs: &Wcs,
    dst: &Path,
    max: usize,
    o: &DrawOptions,
) -> Result<(Vec<Label>, usize), String> {
    let (w, h) = (img.width, img.height);
    let ls = labels(wcs, (w, h), max);
    let mut rgb = to_rgb8(img, looks_linear(img));
    let placed = draw(&mut rgb, (w, h), wcs, &ls, o);
    let buf = image::RgbImage::from_raw(w as u32, h as u32, rgb)
        .ok_or_else(|| "beeld te groot".to_string())?;
    let file = std::fs::File::create(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut enc =
        image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92);
    enc.encode_image(&buf)
        .map_err(|e| format!("{}: {e}", dst.display()))?;
    Ok((ls, placed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wcs_at(ra: f64, dec: f64, arcsec: f64, (w, h): (usize, usize)) -> Wcs {
        let s = arcsec / 3600.0;
        Wcs {
            crval: (ra, dec),
            crpix: (w as f64 / 2.0, h as f64 / 2.0),
            cd: [[-s, 0.0], [0.0, -s]],
        }
    }

    #[test]
    fn finds_m31_and_its_companions_and_draws_them() {
        let size = (1200usize, 800usize);
        // M31: 00h42m44s +41°16′; 10″ per pixel geeft een veld van 3,3° × 2,2°
        let wcs = wcs_at(10.6847, 41.269, 10.0, size);
        let ls = labels(&wcs, size, 30);
        let names: Vec<&str> = ls.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names[0], "M31", "{names:?}");
        assert!(
            names.contains(&"M32") && names.contains(&"M110"),
            "{names:?}"
        );
        let m31 = &ls[0];
        assert!(
            (m31.x - 600.0).abs() < 8.0 && (m31.y - 400.0).abs() < 8.0,
            "{m31:?}"
        );
        assert!(m31.radius > 200.0, "{m31:?}");
        let mut rgb = vec![10u8; size.0 * size.1 * 3];
        let placed = draw(&mut rgb, size, &wcs, &ls, &DrawOptions::default());
        assert!(placed >= 3, "{placed}");
        let drawn = rgb.chunks(3).filter(|p| *p == [120, 220, 255]).count();
        assert!(drawn > 2000, "{drawn}");
        // een leeg stuk hemel: niets te tekenen, maar ook geen fout
        let empty = labels(&wcs_at(200.0, 85.0, 1.0, (200, 200)), (200, 200), 30);
        assert!(empty.len() < 3);
    }

    #[test]
    fn every_glyph_has_ink_and_text_fits_its_box() {
        for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-+.,'/():°?".chars() {
            assert!(glyph(c).iter().any(|r| *r != 0), "{c}");
        }
        assert_eq!(glyph('a'), glyph('A'));
        assert_eq!(text_size("M31", 2), (34, 14));
        assert_eq!(plain('é'), 'E');
    }
}
