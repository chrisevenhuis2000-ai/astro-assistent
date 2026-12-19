//! Debayeren: van een kleurmozaïek (CFA) naar een RGB-beeld.
//!
//! * **Bayer-patroon** uit de FITS-header: `BAYERPAT` (bv. `RGGB` voor de Canon 6D) en de
//!   verschuivingen `XBAYROFF`/`YBAYROFF`, zoals NINA en Siril die schrijven. Het patroon
//!   geldt voor de rijvolgorde van het bestand.
//! * **Superpixel**: elk 2×2-blok wordt één RGB-pixel (half formaat, geen interpolatie).
//! * **Bilineair**: ontbrekende kleuren als gemiddelde van de buren met die kleur.
//! * **Malvar-He-Cutler** (standaard): bilineair plus een correctie met de gradiënt van het
//!   eigen kanaal, met de 5×5-filters uit H. S. Malvar, L. He en R. Cutler, *High-quality
//!   linear interpolation for demosaicing of Bayer-patterned color images*, ICASSP 2004.
//!   Scherper dan bilineair, zonder iteraties.

use crate::fits::Header;
use crate::image::Image;

/// Kleur (0 = R, 1 = G, 2 = B) per positie in het 2×2-blok: `[(0,0), (1,0), (0,1), (1,1)]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bayer(pub [u8; 4]);

impl Bayer {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_uppercase();
        if s.len() != 4 {
            return None;
        }
        let mut p = [0u8; 4];
        for (i, ch) in s.chars().enumerate() {
            p[i] = match ch {
                'R' => 0,
                'G' => 1,
                'B' => 2,
                _ => return None,
            };
        }
        let count = |c| p.iter().filter(|v| **v == c).count();
        (count(0) == 1 && count(1) == 2 && count(2) == 1).then_some(Self(p))
    }

    /// Uit de header, met `XBAYROFF`/`YBAYROFF` verwerkt.
    pub fn from_header(h: &Header) -> Option<Self> {
        let b = Self::parse(h.get("BAYERPAT")?)?;
        let dx = h.get_f64("XBAYROFF").unwrap_or(0.0) as i64;
        let dy = h.get_f64("YBAYROFF").unwrap_or(0.0) as i64;
        Some(b.shifted(dx.rem_euclid(2) as usize, dy.rem_euclid(2) as usize))
    }

    /// Patroon gezien vanaf pixel (dx, dy).
    pub fn shifted(self, dx: usize, dy: usize) -> Self {
        let mut p = [0u8; 4];
        for y in 0..2 {
            for x in 0..2 {
                p[y * 2 + x] = self.0[((y + dy) % 2) * 2 + (x + dx) % 2];
            }
        }
        Self(p)
    }

    #[inline]
    pub fn color(&self, x: usize, y: usize) -> u8 {
        self.0[(y & 1) * 2 + (x & 1)]
    }

    pub fn name(&self) -> String {
        self.0
            .iter()
            .map(|c| ['R', 'G', 'B'][*c as usize])
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    SuperPixel,
    Bilinear,
    Mhc,
}

impl Method {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "superpixel" => Some(Self::SuperPixel),
            "bilineair" | "bilinear" => Some(Self::Bilinear),
            "mhc" | "malvar" => Some(Self::Mhc),
            _ => None,
        }
    }
}

/// Debayer een mozaïek (`w × h`, één vlak) naar RGB.
pub fn debayer(cfa: &[f32], w: usize, h: usize, bayer: Bayer, method: Method) -> Image {
    match method {
        Method::SuperPixel => superpixel(cfa, w, h, bayer),
        Method::Bilinear => interpolate(cfa, w, h, bayer, false),
        Method::Mhc => interpolate(cfa, w, h, bayer, true),
    }
}

fn superpixel(cfa: &[f32], w: usize, h: usize, b: Bayer) -> Image {
    let (ow, oh) = (w / 2, h / 2);
    let mut out = Image::new(ow, oh, 3);
    let n = ow * oh;
    let bands = three_bands(&mut out.data, n, ow);
    crate::par::for_each_owned(bands, |_, (i0, planes)| {
        for k in 0..planes[0].len() {
            let i = i0 + k;
            let (x, y) = (i % ow, i / ow);
            let mut acc = [0f32; 3];
            for (j, c) in b.0.iter().enumerate() {
                acc[*c as usize] += cfa[(2 * y + j / 2) * w + 2 * x + j % 2];
            }
            acc[1] *= 0.5;
            for (c, v) in acc.iter().enumerate() {
                planes[c][k] = *v;
            }
        }
    });
    out
}

/// De drie vlakken van een RGB-beeld (`n` per vlak) in gelijke banden van rijen (breedte
/// `w`): (eerste index, [R, G, B]).
type Bands<'a> = Vec<(usize, [&'a mut [f32]; 3])>;

fn three_bands(data: &mut [f32], n: usize, w: usize) -> Bands<'_> {
    let chunk = crate::par::band_rows(w) * w.max(1);
    let (r, rest) = data.split_at_mut(n);
    let (g, b) = rest.split_at_mut(n);
    r.chunks_mut(chunk)
        .zip(g.chunks_mut(chunk))
        .zip(b.chunks_mut(chunk))
        .enumerate()
        .map(|(k, ((r, g), b))| (k * chunk, [r, g, b]))
        .collect()
}

#[inline]
fn mirror(i: isize, n: usize) -> usize {
    // spiegelen met stap 2 houdt de kleur van de rand gelijk
    let n = n as isize;
    let mut i = i;
    if i < 0 {
        i = -i;
    }
    if i >= n {
        i = 2 * (n - 1) - i;
    }
    i.clamp(0, n - 1) as usize
}

fn interpolate(cfa: &[f32], w: usize, h: usize, b: Bayer, mhc: bool) -> Image {
    let mut out = Image::new(w, h, 3);
    let at = |x: isize, y: isize| cfa[mirror(y, h) * w + mirror(x, w)];
    let bands = three_bands(&mut out.data, w * h, w);
    crate::par::for_each_owned(bands, |_, (i0, planes)| {
        let y0 = i0 / w;
        let rows = planes[0].len() / w;
        for y in y0..y0 + rows {
            for x in 0..w {
                let (xi, yi) = (x as isize, y as isize);
                let own = b.color(x, y);
                let v = at(xi, yi);
                let i = (y - y0) * w + x;
                planes[own as usize][i] = v;
                let cross =
                    0.25 * (at(xi - 1, yi) + at(xi + 1, yi) + at(xi, yi - 1) + at(xi, yi + 1));
                let diag = 0.25
                    * (at(xi - 1, yi - 1)
                        + at(xi + 1, yi - 1)
                        + at(xi - 1, yi + 1)
                        + at(xi + 1, yi + 1));
                let hor = 0.5 * (at(xi - 1, yi) + at(xi + 1, yi));
                let ver = 0.5 * (at(xi, yi - 1) + at(xi, yi + 1));
                // MHC-correcties: gradiënt van het eigen kanaal (Malvar e.a. 2004, de α, β, γ)
                let (lap_cross, lap_diag5, lap_h, lap_v) = if mhc {
                    let c4 = at(xi - 2, yi) + at(xi + 2, yi) + at(xi, yi - 2) + at(xi, yi + 2);
                    let h2 = at(xi - 2, yi) + at(xi + 2, yi);
                    let v2 = at(xi, yi - 2) + at(xi, yi + 2);
                    (
                        // G op R/B: (4v − som van ±2) / 8
                        (4.0 * v - c4) / 8.0,
                        // R op B of B op R: (6v − 1,5·som van ±2) / 8
                        (6.0 * v - 1.5 * c4) / 8.0,
                        // R/B op G, buren horizontaal: 5v − horizontaal ±2 − diagonaal + ½ verticaal ±2
                        (5.0 * v - h2 - 4.0 * diag + 0.5 * v2) / 8.0,
                        (5.0 * v - v2 - 4.0 * diag + 0.5 * h2) / 8.0,
                    )
                } else {
                    (0.0, 0.0, 0.0, 0.0)
                };
                if own == 1 {
                    // groen: rood en blauw zitten horizontaal of verticaal
                    let hcol = b.color(x + 1, y);
                    let vcol = b.color(x, y + 1);
                    planes[hcol as usize][i] = hor + lap_h;
                    planes[vcol as usize][i] = ver + lap_v;
                } else {
                    planes[1][i] = cross + lap_cross;
                    let other = 2 - own;
                    planes[other as usize][i] = diag + lap_diag5;
                }
            }
        }
    });
    out
}

/// Header na debayeren: geen mozaïek meer.
pub fn strip_bayer_keys(h: &mut Header) {
    h.cards
        .retain(|c| !["BAYERPAT", "XBAYROFF", "YBAYROFF"].contains(&c.0.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mosaic(img: &Image, b: Bayer) -> Vec<f32> {
        let (w, h) = (img.width, img.height);
        (0..w * h)
            .map(|i| img.get(i % w, i / w, b.color(i % w, i / w) as usize))
            .collect()
    }

    #[test]
    fn parses_patterns_and_offsets() {
        let b = Bayer::parse("rggb").unwrap();
        assert_eq!(b.0, [0, 1, 1, 2]);
        assert_eq!(b.shifted(1, 0).name(), "GRBG");
        assert_eq!(b.shifted(0, 1).name(), "GBRG");
        assert_eq!(b.shifted(1, 1).name(), "BGGR");
        assert!(Bayer::parse("RGBB").is_none());
        let mut h = Header::default();
        h.set("BAYERPAT", "RGGB");
        h.set("YBAYROFF", "1");
        assert_eq!(Bayer::from_header(&h).unwrap().name(), "GBRG");
    }

    #[test]
    fn flat_colour_is_exact_and_mhc_beats_bilinear_on_edges() {
        let b = Bayer::parse("RGGB").unwrap();
        // effen kleur: elke methode geeft precies die kleur
        let flat = Image::from_fn(16, 12, 3, |_, _, c| [0.6, 0.4, 0.2][c]);
        for m in [Method::Bilinear, Method::Mhc] {
            let o = debayer(&mosaic(&flat, b), 16, 12, b, m);
            assert!(
                o.data
                    .iter()
                    .zip(&flat.data)
                    .all(|(a, e)| (a - e).abs() < 1e-5),
                "{m:?}"
            );
        }
        let sp = debayer(&mosaic(&flat, b), 16, 12, b, Method::SuperPixel);
        assert_eq!((sp.width, sp.height), (8, 6));
        assert!((sp.get(3, 3, 0) - 0.6).abs() < 1e-6 && (sp.get(3, 3, 2) - 0.2).abs() < 1e-6);
        // grijze, zachte structuur: MHC zit dichter bij het origineel dan bilineair
        let scene = Image::from_fn(48, 48, 3, |x, y, _| {
            let (dx, dy) = (x as f32 - 24.0, y as f32 - 24.0);
            0.2 + 0.6 * (-(dx * dx + dy * dy) / 30.0).exp()
        });
        let err = |m| {
            let o = debayer(&mosaic(&scene, b), 48, 48, b, m);
            o.data
                .iter()
                .zip(&scene.data)
                .map(|(a, e)| (a - e).powi(2))
                .sum::<f32>()
        };
        let (bl, mhc) = (err(Method::Bilinear), err(Method::Mhc));
        assert!(mhc < 0.6 * bl, "mhc {mhc} bilineair {bl}");
    }
}
