//! Robuuste statistiek: mediaan, MAD en sigma-clipping.
//!
//! De MAD (median absolute deviation) maal 1.4826 schat de standaardafwijking van een
//! normale verdeling (Rousseeuw & Croux 1993, "Alternatives to the median absolute deviation").

/// Grootste aantal waarden dat voor mediaan/MAD gebruikt wordt; grotere beelden worden
/// regelmatig bemonsterd. Voor een 20 MP-opname is de fout daardoor verwaarloosbaar.
const MAX_SAMPLES: usize = 2_000_000;

pub(crate) fn sample(values: &[f32]) -> Vec<f32> {
    let step = values.len().div_ceil(MAX_SAMPLES).max(1);
    values
        .iter()
        .step_by(step)
        .copied()
        .filter(|v| v.is_finite())
        .collect()
}

fn median_in_place(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    let (_, m, _) = v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
    let m = *m;
    if v.len().is_multiple_of(2) {
        let lower = v[..mid].iter().copied().fold(f32::MIN, f32::max);
        (lower + m) / 2.0
    } else {
        m
    }
}

pub fn median(values: &[f32]) -> f32 {
    median_in_place(&mut sample(values))
}

/// Mediaan en MAD (niet geschaald).
pub fn median_mad(values: &[f32]) -> (f32, f32) {
    let mut s = sample(values);
    let med = median_in_place(&mut s);
    for v in &mut s {
        *v = (*v - med).abs();
    }
    (med, median_in_place(&mut s))
}

/// Schatting van de ruis (sigma) via de MAD.
pub fn sigma_mad(values: &[f32]) -> f32 {
    1.4826 * median_mad(values).1
}

/// Gemiddelde na kappa-sigma-clipping (iteratief), bv. voor het stapelen van pixels.
pub fn sigma_clipped_mean(
    values: &mut Vec<f32>,
    kappa_low: f32,
    kappa_high: f32,
    iterations: usize,
) -> f32 {
    for _ in 0..iterations {
        if values.len() < 3 {
            break;
        }
        let n = values.len() as f32;
        let mean = values.iter().sum::<f32>() / n;
        let sd = (values.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt();
        if sd == 0.0 {
            break;
        }
        let before = values.len();
        values.retain(|v| *v >= mean - kappa_low * sd && *v <= mean + kappa_high * sd);
        if values.len() == before {
            break;
        }
    }
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f32>() / values.len() as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_mad() {
        let v = [1.0, 2.0, 3.0, 4.0, 100.0];
        assert_eq!(median(&v), 3.0);
        assert_eq!(median_mad(&v), (3.0, 1.0));
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), 2.5);
    }

    #[test]
    fn clipping_rejects_outlier() {
        let mut v = vec![1.0, 1.1, 0.9, 1.0, 1.05, 0.95, 1.0, 50.0];
        let m = sigma_clipped_mean(&mut v, 2.0, 2.0, 5);
        assert!((m - 1.0).abs() < 0.01, "{m}");
    }
}
