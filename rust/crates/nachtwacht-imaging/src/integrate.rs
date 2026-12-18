//! Frames per pixel samenvoegen (integreren) met uitschieters weggooien.
//!
//! Bronnen (openbare beschrijvingen, eigen implementatie):
//! * **Sigma-clipping**: klassiek; rond de mediaan, iteratief.
//! * **Winsorized sigma-clipping**: de sigma wordt robuust geschat door de waarden eerst te
//!   "winsoriseren" (alles buiten mediaan ± 1,5σ op die grens zetten) en de spreiding
//!   daarvan met 1,134 te vermenigvuldigen, herhaald tot ze stabiel is (Huber, *Robust
//!   Statistics*, 1981). Daarna gewone afwijzing met die sigma.
//! * **Percentile clipping**: een pixel valt af als hij meer dan een vast deel van de mediaan
//!   onder of boven die mediaan ligt. Goed bij weinig frames en bij sky-flats met sterren
//!   (Peris, tutorial *Master Calibration Frames*: bovengrens meestal < 0,02).
//!
//! Gegevens worden in stroken van rijen gelezen ([`crate::fits::RowReader`]), zodat ook
//! vijftig frames van 20 MP niet tegelijk in het geheugen hoeven.

use crate::fits::{FitsError, RowReader};
use crate::image::Image;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Rejection {
    /// Gewoon gemiddelde.
    None,
    /// Iteratieve sigma-clipping rond de mediaan.
    Sigma { low: f32, high: f32 },
    /// Winsorized sigma-clipping (aanrader bij ≥ 10 frames).
    Winsorized { low: f32, high: f32 },
    /// Percentile clipping, grenzen als fractie van de mediaan (bv. 0,1 en 0,02).
    Percentile { low: f32, high: f32 },
}

/// Resultaat van één pixel: waarde en aantal afgewezen frames onder/boven.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Combined {
    pub value: f32,
    pub low: u32,
    pub high: u32,
}

fn median_sorted(v: &[f32]) -> f32 {
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Gemiddelde en steekproef-standaardafwijking (delen door n − 1).
fn mean_sd(v: &[f32]) -> (f32, f32) {
    let n = v.len() as f32;
    let m = v.iter().sum::<f32>() / n;
    let var = v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / (n - 1.0).max(1.0);
    (m, var.sqrt())
}

/// Robuuste sigma via winsoriseren (Huber): grens mediaan ± 1,5σ, correctie 1,134.
fn winsorized_sigma(sorted: &[f32], m: f32) -> f32 {
    let (_, mut s) = mean_sd(sorted);
    let mut w = sorted.to_vec();
    for _ in 0..20 {
        if s <= 0.0 {
            break;
        }
        let (lo, hi) = (m - 1.5 * s, m + 1.5 * s);
        for (wi, v) in w.iter_mut().zip(sorted) {
            *wi = v.clamp(lo, hi);
        }
        let s_new = 1.134 * mean_sd(&w).1;
        let done = (s_new - s).abs() <= 5e-4 * s;
        s = s_new;
        if done {
            break;
        }
    }
    s
}

/// Voeg de waarden van één pixel samen. `v` wordt gesorteerd (werkgeheugen).
pub fn combine(v: &mut [f32], rej: Rejection) -> Combined {
    let mut pairs: Vec<(f32, f32)> = v.iter().map(|x| (*x, 1.0)).collect();
    combine_weighted(&mut pairs, rej)
}

/// Als [`combine`], met een gewicht per waarde: (waarde, gewicht). NaN telt niet mee
/// (bijvoorbeeld buiten de rand van een uitgelijnd frame).
pub fn combine_weighted(v: &mut [(f32, f32)], rej: Rejection) -> Combined {
    v.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    // NaN sorteert achteraan (total_cmp): afknippen
    let n = v.iter().take_while(|p| !p.0.is_nan()).count();
    let v = &v[..n];
    let wmean = |s: &[(f32, f32)]| {
        let (num, den) = s.iter().fold((0f64, 0f64), |a, p| {
            (a.0 + (p.0 * p.1) as f64, a.1 + p.1 as f64)
        });
        if den > 0.0 {
            (num / den) as f32
        } else {
            s.iter().map(|p| p.0).sum::<f32>() / s.len().max(1) as f32
        }
    };
    if n == 0 {
        return Combined {
            value: f32::NAN,
            low: 0,
            high: 0,
        };
    }
    if n < 3 || rej == Rejection::None {
        return Combined {
            value: wmean(v),
            low: 0,
            high: 0,
        };
    }
    let vals: Vec<f32> = v.iter().map(|p| p.0).collect();
    // `vals` is gesorteerd; we houden het venster [a, b) over
    let (mut a, mut b) = (0usize, n);
    match rej {
        Rejection::None => {}
        Rejection::Percentile { low, high } => {
            let m = median_sorted(&vals);
            let base = m.abs().max(1e-12);
            while a < b && (m - vals[a]) > low * base {
                a += 1;
            }
            while b > a && (vals[b - 1] - m) > high * base {
                b -= 1;
            }
        }
        Rejection::Sigma { low, high } | Rejection::Winsorized { low, high } => {
            let winsor = matches!(rej, Rejection::Winsorized { .. });
            loop {
                let w = &vals[a..b];
                if w.len() < 3 {
                    break;
                }
                let m = median_sorted(w);
                let s = if winsor {
                    winsorized_sigma(w, m)
                } else {
                    mean_sd(w).1
                };
                if s <= 0.0 {
                    break;
                }
                let (na, nb) = (a, b);
                while a < b && vals[a] < m - low * s {
                    a += 1;
                }
                while b > a && vals[b - 1] > m + high * s {
                    b -= 1;
                }
                if (a, b) == (na, nb) {
                    break;
                }
            }
        }
    }
    let value = if a < b {
        wmean(&v[a..b])
    } else {
        median_sorted(&vals)
    };
    Combined {
        value,
        low: a as u32,
        high: (n - b) as u32,
    }
}

/// Uitkomst van [`integrate_files`].
#[derive(Debug, Clone)]
pub struct Integration {
    pub image: Image,
    /// Fractie afgewezen pixels onder en boven (0..1).
    pub rejected_low: f64,
    pub rejected_high: f64,
    /// Per frame: fractie van zijn (geldige) waarden die is afgewezen.
    pub frame_rejected: Vec<f64>,
}

/// Voorbewerking per strook: `(frame, kanaal, eerste rij, rijen)`; mag de waarden aanpassen.
pub type Prep<'a> = dyn Fn(usize, usize, usize, &mut [f32]) + Sync + 'a;

/// Integreer bestanden per pixel. Elk frame wordt eerst door `prep` gehaald en dan met
/// `scale[i]` vermenigvuldigd (1 = geen normalisatie).
pub fn integrate_files(
    paths: &[PathBuf],
    rej: Rejection,
    scale: &[f32],
    prep: &Prep,
    progress: impl FnMut(usize, usize),
) -> Result<Integration, FitsError> {
    if paths.is_empty() {
        return Err(FitsError::Invalid("geen frames".into()));
    }
    let mut readers = paths
        .iter()
        .map(RowReader::open)
        .collect::<Result<Vec<_>, _>>()?;
    let (w, h, c) = (
        readers[0].width(),
        readers[0].height(),
        readers[0].channels(),
    );
    if readers
        .iter()
        .any(|r| (r.width(), r.height(), r.channels()) != (w, h, c))
    {
        return Err(FitsError::Invalid(
            "frames hebben niet allemaal hetzelfde formaat".into(),
        ));
    }
    let n = readers.len();
    let mut fetch = |i: usize, ch: usize, y0: usize, rows: usize| {
        let mut d = readers[i].rows(ch, y0, rows)?;
        prep(i, ch, y0, &mut d);
        let s = scale.get(i).copied().unwrap_or(1.0);
        if s != 1.0 {
            d.iter_mut().for_each(|v| *v *= s);
        }
        Ok(d)
    };
    integrate_with(n, (w, h, c), &mut fetch, rej, &[], progress)
}

/// Haalt rijen van een frame op: `(frame, kanaal, eerste rij, rijen)`.
pub type Fetch<'a> = dyn FnMut(usize, usize, usize, usize) -> Result<Vec<f32>, FitsError> + 'a;

/// De kern van het integreren: `n` frames van `(w, h, kanalen)`, per strook opgehaald via
/// `fetch`, per pixel samengevoegd met `rej` en `weights` (leeg = allemaal 1).
pub fn integrate_with(
    n: usize,
    (w, h, c): (usize, usize, usize),
    fetch: &mut Fetch,
    rej: Rejection,
    weights: &[f32],
    mut progress: impl FnMut(usize, usize),
) -> Result<Integration, FitsError> {
    let mut out = Image::new(w, h, c);
    let (mut lo, mut hi, mut tot) = (0u64, 0u64, 0u64);
    let mut per_frame = vec![(0u64, 0u64); n];
    // strook van ±32 MB aan invoer
    let strip = ((8 << 20) / (w * n).max(1)).clamp(1, h);
    let threads = std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4);
    let total = c * h.div_ceil(strip);
    let mut done = 0;
    for ch in 0..c {
        let mut y0 = 0;
        while y0 < h {
            let rows = strip.min(h - y0);
            let mut data = Vec::with_capacity(n);
            for i in 0..n {
                data.push(fetch(i, ch, y0, rows)?);
            }
            let dst = &mut out.plane_mut(ch)[y0 * w..(y0 + rows) * w];
            let per = dst.len().div_ceil(threads).max(1);
            type Counts = (u64, u64, u64, Vec<(u64, u64)>);
            let counts: Vec<Counts> = std::thread::scope(|sc| {
                let handles: Vec<_> = dst
                    .chunks_mut(per)
                    .enumerate()
                    .map(|(t, part)| {
                        let data = &data;
                        sc.spawn(move || {
                            let mut buf = vec![(0f32, 1f32); n];
                            let (mut l, mut hh, mut used) = (0u64, 0u64, 0u64);
                            // per frame: (afgewezen, geldig)
                            let mut pf = vec![(0u64, 0u64); n];
                            for (j, o) in part.iter_mut().enumerate() {
                                let idx = t * per + j;
                                for (k, (b, d)) in buf.iter_mut().zip(data).enumerate() {
                                    *b = (d[idx], weights.get(k).copied().unwrap_or(1.0));
                                }
                                let r = combine_weighted(&mut buf, rej);
                                *o = if r.value.is_nan() { 0.0 } else { r.value };
                                l += r.low as u64;
                                hh += r.high as u64;
                                let valid = buf.iter().filter(|p| !p.0.is_nan()).count();
                                used += valid as u64;
                                // welke frames vielen af: buiten [laagste, hoogste behouden]
                                let (a, b) = (r.low as usize, valid - r.high as usize);
                                let (lo, hi) = if a < b {
                                    (buf[a].0, buf[b - 1].0)
                                } else {
                                    (f32::INFINITY, f32::NEG_INFINITY)
                                };
                                for (k, d) in data.iter().enumerate() {
                                    let v = d[idx];
                                    if v.is_nan() {
                                        continue;
                                    }
                                    pf[k].1 += 1;
                                    if (r.low > 0 && v < lo) || (r.high > 0 && v > hi) {
                                        pf[k].0 += 1;
                                    }
                                }
                            }
                            (l, hh, used, pf)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            for (l, hh, u, pf) in counts {
                lo += l;
                hi += hh;
                tot += u;
                for (acc, p) in per_frame.iter_mut().zip(pf) {
                    acc.0 += p.0;
                    acc.1 += p.1;
                }
            }
            y0 += rows;
            done += 1;
            progress(done, total);
        }
    }
    let tot = tot.max(1) as f64;
    Ok(Integration {
        image: out,
        rejected_low: lo as f64 / tot,
        rejected_high: hi as f64 / tot,
        frame_rejected: per_frame
            .iter()
            .map(|(r, v)| *r as f64 / (*v).max(1) as f64)
            .collect(),
    })
}

/// Bestanden uit argumenten: een map wordt vervangen door zijn FITS-bestanden (gesorteerd).
pub fn expand_paths(args: &[String]) -> std::io::Result<Vec<PathBuf>> {
    let mut out = vec![];
    for a in args {
        let p = PathBuf::from(a);
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ["fits", "fit", "fts"].contains(&e.to_lowercase().as_str())
                    })
                })
                .collect();
            v.sort();
            out.extend(v);
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fits;

    #[test]
    fn combine_rejects_outliers() {
        let base = [1.0, 1.02, 0.98, 1.01, 0.99, 1.0, 1.03, 0.97, 1.0, 1.01];
        let mut v: Vec<f32> = base.iter().copied().chain([5.0, -3.0]).collect();
        let r = combine(
            &mut v,
            Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
        );
        assert!((r.value - 1.001).abs() < 0.01, "{r:?}");
        assert_eq!((r.low, r.high), (1, 1));
        let mut v: Vec<f32> = base.iter().copied().chain([5.0]).collect();
        let r = combine(
            &mut v,
            Rejection::Sigma {
                low: 3.0,
                high: 3.0,
            },
        );
        assert_eq!(r.high, 1);
        // percentile: ster in een sky-flat (5 % boven de mediaan) eruit, 1 % erin
        let mut v = vec![1.0, 1.0, 1.01, 0.995, 1.05];
        let r = combine(
            &mut v,
            Rejection::Percentile {
                low: 0.1,
                high: 0.02,
            },
        );
        assert_eq!((r.low, r.high), (0, 1));
        let mut v = vec![2.0, 4.0];
        assert_eq!(
            combine(
                &mut v,
                Rejection::Winsorized {
                    low: 3.0,
                    high: 3.0
                }
            )
            .value,
            3.0
        );
    }

    #[test]
    fn integrates_files_in_strips() {
        let dir = tempfile::tempdir().unwrap();
        let mut paths = vec![];
        for i in 0..7 {
            let img = Image::from_fn(13, 11, 1, |x, y, _| {
                let hot = i == 3 && x == 5 && y == 4;
                if hot {
                    1.0
                } else {
                    0.1 + 0.001 * (x + y) as f32 + 0.002 * ((i * 7 + x * 3 + y) % 5) as f32
                }
            });
            let p = dir.path().join(format!("f{i}.fits"));
            fits::write(&p, &img, None).unwrap();
            paths.push(p);
        }
        let r = integrate_files(
            &paths,
            Rejection::Winsorized {
                low: 3.0,
                high: 3.0,
            },
            &[],
            &|_, _, _, _| {},
            |_, _| {},
        )
        .unwrap();
        let v = r.image.get(5, 4, 0);
        assert!((v - 0.109 - 0.004).abs() < 0.003, "{v}");
        assert!(r.rejected_high > 0.0);
        // het hete pixel zit in frame 3
        assert!(r.frame_rejected[3] > 0.0);
        assert!(r.frame_rejected[3] >= r.frame_rejected[0]);
        // prep en schaal worden toegepast
        let r = integrate_files(
            &paths,
            Rejection::None,
            &[2.0; 7],
            &|_, _, _, d| d.iter_mut().for_each(|v| *v = 0.25),
            |_, _| {},
        )
        .unwrap();
        assert!(r.image.data.iter().all(|v| (*v - 0.5).abs() < 1e-6));
    }
}
