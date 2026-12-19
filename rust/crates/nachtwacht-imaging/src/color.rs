//! Kleur: achtergrond neutraal maken en groene ruis weghalen.
//!
//! * **Achtergrondneutralisatie:** elk kanaal zo verschuiven dat de achtergrond (mediaan)
//!   gelijk wordt, de standaardstap vóór kleurkalibratie.
//! * **Groene ruis (SCNR "average neutral"):** `G' = min(G, (R + B) / 2)`, gemengd met de
//!   sterkte. Een algemeen bekende techniek, oorspronkelijk beschreven door Rogelio Bernal
//!   Andreo en in veel programma's (Siril, Photoshop-acties) gebruikt.

use crate::image::Image;
use crate::stats;

#[allow(clippy::needless_range_loop)]
pub fn neutralize_background(img: &mut Image) {
    if img.channels < 3 {
        return;
    }
    let meds: Vec<f32> = crate::par::map(3, img.data.len(), |c| stats::median(img.plane(c)));
    let target = meds.iter().cloned().fold(f32::MAX, f32::min);
    for c in 0..3 {
        let shift = meds[c] - target;
        crate::par::for_each_mut(img.plane_mut(c), |v| *v -= shift);
    }
}

/// Witbalans: vermenigvuldig elk kanaal zodat een referentie (bv. het gemiddelde van
/// sterren van type G2V, of de hele melkweg) grijs wordt.
pub fn white_balance(img: &mut Image, factors: [f32; 3]) {
    if img.channels < 3 {
        return;
    }
    for (c, f) in factors.iter().enumerate() {
        crate::par::for_each_mut(img.plane_mut(c), |v| *v *= f);
    }
}

pub fn remove_green(img: &mut Image, amount: f32) {
    if img.channels < 3 {
        return;
    }
    let n = img.plane_len();
    let amount = amount.clamp(0.0, 1.0);
    let (r, rest) = img.data.split_at_mut(n);
    let (g, b) = rest.split_at_mut(n);
    let (r, b) = (&*r, &b[..n]);
    crate::par::chunks_mut(g, crate::par::CHUNK, |i0, part| {
        for (k, g) in part.iter_mut().enumerate() {
            let (rv, bv) = (r[i0 + k], b[i0 + k]);
            let neutral = g.min((rv + bv) / 2.0);
            *g = *g * (1.0 - amount) + neutral * amount;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn green_cast_removed() {
        let mut img = Image::from_fn(2, 1, 3, |x, _, c| match (x, c) {
            (_, 1) => 0.5,
            (0, _) => 0.2,
            _ => 0.8,
        });
        remove_green(&mut img, 1.0);
        assert!((img.get(0, 0, 1) - 0.2).abs() < 1e-6);
        assert!((img.get(1, 0, 1) - 0.5).abs() < 1e-6); // groen niet te sterk: blijft
    }

    #[test]
    fn background_equalised() {
        let mut img = Image::from_fn(10, 10, 3, |_, _, c| [0.10, 0.14, 0.12][c]);
        neutralize_background(&mut img);
        for c in 0..3 {
            assert!((stats::median(img.plane(c)) - 0.10).abs() < 1e-6);
        }
    }
}
