//! Achtergrond (lichtvervuiling, gradiënten) wegwerken met een 2D-polynoom.
//!
//! Klassieke aanpak uit de literatuur over "background modelling": meet de achtergrond in een
//! raster van vakjes (robuuste mediaan), gooi vakjes met sterren/nevel weg (sigma-clipping
//! op hun mediaan en op het restant na een eerste fit), en pas met kleinste kwadraten een
//! polynoom van graad 1..4 aan. Dat model wordt afgetrokken; het gemiddelde niveau blijft
//! staan zodat er niets onder nul zakt.

use crate::image::Image;
use crate::stats;

#[derive(Debug, Clone, Copy)]
pub struct BackgroundOptions {
    /// Graad van het polynoom (1 = vlak met helling, 2..4 = gebogen gradiënten).
    pub degree: usize,
    /// Aantal vakjes langs de lange zijde.
    pub grid: usize,
    /// Vakjes waarvan de mediaan meer dan zoveel sigma boven het geheel ligt, tellen niet mee.
    pub tolerance: f32,
}

impl Default for BackgroundOptions {
    fn default() -> Self {
        Self {
            degree: 2,
            grid: 24,
            tolerance: 1.0,
        }
    }
}

fn terms(degree: usize) -> Vec<(i32, i32)> {
    let mut t = Vec::new();
    for total in 0..=degree as i32 {
        for i in 0..=total {
            t.push((total - i, i));
        }
    }
    t
}

fn eval(coef: &[f64], terms: &[(i32, i32)], u: f64, v: f64) -> f64 {
    coef.iter()
        .zip(terms)
        .map(|(c, &(px, py))| c * u.powi(px) * v.powi(py))
        .sum()
}

/// Kleinste kwadraten via de normaalvergelijkingen met Gauss-eliminatie (kleine stelsels).
#[allow(clippy::needless_range_loop)]
fn fit(samples: &[(f64, f64, f64)], terms: &[(i32, i32)]) -> Option<Vec<f64>> {
    let n = terms.len();
    if samples.len() < n {
        return None;
    }
    let mut a = vec![vec![0.0; n + 1]; n];
    for &(u, v, z) in samples {
        let row: Vec<f64> = terms
            .iter()
            .map(|&(px, py)| u.powi(px) * v.powi(py))
            .collect();
        for i in 0..n {
            for j in 0..n {
                a[i][j] += row[i] * row[j];
            }
            a[i][n] += row[i] * z;
        }
    }
    for col in 0..n {
        let piv = (col..n).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        for r in 0..n {
            if r != col {
                let f = a[r][col] / a[col][col];
                for k in col..=n {
                    a[r][k] -= f * a[col][k];
                }
            }
        }
    }
    Some((0..n).map(|i| a[i][n] / a[i][i]).collect())
}

/// Achtergrondmodel van één kanaal (zelfde afmetingen als het beeld).
pub fn model_plane(img: &Image, c: usize, opt: &BackgroundOptions) -> Vec<f32> {
    let (w, h) = (img.width, img.height);
    let cell = (w.max(h) / opt.grid.max(2)).max(4);
    let plane = img.plane(c);
    let to_uv = |x: f64, y: f64| {
        (
            2.0 * x / (w as f64 - 1.0).max(1.0) - 1.0,
            2.0 * y / (h as f64 - 1.0).max(1.0) - 1.0,
        )
    };

    // vakken rij voor rij (zelfde volgorde als voorheen), per rij parallel
    let (ny, nx) = (h / cell, w / cell);
    let cells: Vec<(f64, f64, f64)> = crate::par::map(ny, w * h, |j| {
        let y0 = j * cell;
        let mut buf = Vec::with_capacity(cell * cell);
        (0..nx)
            .map(|i| {
                let x0 = i * cell;
                buf.clear();
                for y in y0..y0 + cell {
                    buf.extend_from_slice(&plane[y * w + x0..y * w + x0 + cell]);
                }
                let (u, v) = to_uv(x0 as f64 + cell as f64 / 2.0, y0 as f64 + cell as f64 / 2.0);
                (u, v, stats::median(&buf) as f64)
            })
            .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect();
    let meds: Vec<f32> = cells.iter().map(|c| c.2 as f32).collect();
    let (gmed, gmad) = stats::median_mad(&meds);
    let limit = gmed as f64 + (opt.tolerance * 1.4826 * gmad.max(1e-6)) as f64 * 3.0;
    let mut samples: Vec<_> = cells.into_iter().filter(|s| s.2 <= limit).collect();

    let terms = terms(opt.degree);
    let mut coef = fit(&samples, &terms).unwrap_or_else(|| {
        let mut z = vec![0.0; terms.len()];
        z[0] = gmed as f64;
        z
    });
    // tweede ronde: vakjes die ver boven het model liggen (nevel) weglaten
    for _ in 0..2 {
        let res: Vec<f32> = samples
            .iter()
            .map(|&(u, v, z)| (z - eval(&coef, &terms, u, v)) as f32)
            .collect();
        let s = stats::sigma_mad(&res).max(1e-7) as f64;
        let keep: Vec<_> = samples
            .iter()
            .zip(&res)
            .filter(|(_, r)| (**r as f64) < 2.0 * s)
            .map(|(s, _)| *s)
            .collect();
        if keep.len() == samples.len() || keep.len() < terms.len() * 2 {
            break;
        }
        samples = keep;
        if let Some(c2) = fit(&samples, &terms) {
            coef = c2;
        }
    }
    let mut out = vec![0.0f32; w * h];
    crate::par::rows_mut(&mut out, w, crate::par::band_rows(w), |y0, band| {
        for (r, row) in band.chunks_mut(w).enumerate() {
            for (x, o) in row.iter_mut().enumerate() {
                let (u, v) = to_uv(x as f64, (y0 + r) as f64);
                *o = eval(&coef, &terms, u, v) as f32;
            }
        }
    });
    out
}

/// Trek de achtergrond af. Het gemiddelde achtergrondniveau van elk kanaal blijft staan.
pub fn subtract_background(img: &mut Image, opt: &BackgroundOptions) {
    for c in 0..img.channels {
        let model = model_plane(img, c, opt);
        // de som blijft in vaste volgorde (één thread), zodat het gemiddelde bit voor bit gelijk is
        let mean = model.iter().map(|v| *v as f64).sum::<f64>() / model.len() as f64;
        let mean = mean as f32;
        crate::par::chunks_mut(img.plane_mut(c), crate::par::CHUNK, |i0, part| {
            for (p, m) in part.iter_mut().zip(&model[i0..]) {
                *p = *p - m + mean;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_gradient_and_keeps_object() {
        // lichtvervuiling van links-onder naar rechts-boven + een "nevel" in het midden
        let (w, h) = (300, 200);
        let mut img = Image::from_fn(w, h, 1, |x, y, _| {
            let u = x as f32 / w as f32;
            let v = y as f32 / h as f32;
            let grad = 0.05 + 0.10 * u + 0.05 * v + 0.04 * u * u;
            let dx = x as f32 - 150.0;
            let dy = y as f32 - 100.0;
            let neb = 0.2 * (-(dx * dx + dy * dy) / (2.0 * 25.0 * 25.0)).exp();
            grad + neb
        });
        subtract_background(
            &mut img,
            &BackgroundOptions {
                degree: 2,
                grid: 24,
                tolerance: 1.0,
            },
        );
        let corners = [
            img.get(5, 5, 0),
            img.get(w - 6, 5, 0),
            img.get(5, h - 6, 0),
            img.get(w - 6, h - 6, 0),
        ];
        let spread = corners.iter().cloned().fold(f32::MIN, f32::max)
            - corners.iter().cloned().fold(f32::MAX, f32::min);
        assert!(spread < 0.005, "hoeken verschillen nog {spread}");
        let centre = img.get(150, 100, 0) - img.get(5, 5, 0);
        assert!((centre - 0.2).abs() < 0.02, "nevel is aangetast: {centre}");
    }
}
