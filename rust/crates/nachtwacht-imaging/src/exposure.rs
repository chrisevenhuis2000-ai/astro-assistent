//! Belichtingsadvies: hoe lang moet één sub zijn?
//!
//! Elke sub krijgt bij het uitlezen één keer uitleesruis mee. Belicht je kort, dan stapel je
//! veel subs en dus veel uitleesruis; belicht je lang genoeg, dan valt de uitleesruis weg
//! tegen de ruis van de hemelachtergrond en maakt de lengte van de sub niet meer uit. Voor
//! een vaste totale tijd is de ruis ten opzichte van één oneindig lange opname
//!
//! `√(1 + R² / (S·t))`
//!
//! met `R` de uitleesruis, `S` de variantie die de hemel per seconde toevoegt en `t` de
//! lengte van een sub (zie o.a. R. Glover, *Deep Sky Astrophotography with CMOS Cameras*,
//! Practical Astronomy Show 2019, en C. Buil, *CCD Astronomy*, 1991, hoofdstuk over
//! signaal/ruis). Voor een verlies van hoogstens `ε` volgt `t = R² / (S·((1+ε)² − 1))`.
//!
//! Alles is uit de eigen opnamen te meten, zonder de versterking (e⁻/ADU) te kennen: `R` uit
//! het verschil van twee bias-opnamen, en `R² + S·t₀` uit de ruis van de achtergrond in een
//! proefopname van `t₀` seconden. Donkerstroom telt mee als hemel: die groeit ook met de tijd.
//! Een vast patroon van de sensor (banding) in de proefopname telt ook mee; dat maakt het
//! advies hoogstens iets te kort.

use crate::{stats, Image};
use nachtwacht_i18n::tr;

/// Verlies aan signaal/ruis waar het advies op mikt: 5% is nauwelijks te zien, en korter
/// belichten spaart sterren en volgfouten.
pub const TARGET_LOSS: f32 = 0.05;

/// Uitleesruis (σ, in beeldeenheden) uit twee bias-opnamen: het verschil haalt het vaste
/// patroon weg, de mediaan van de absolute afwijking negeert hete pixels.
pub fn read_noise(a: &Image, b: &Image) -> Option<f32> {
    if a.width != b.width || a.height != b.height || a.channels != b.channels {
        return None;
    }
    let d: Vec<f32> = a
        .plane(0)
        .iter()
        .zip(b.plane(0))
        .map(|(x, y)| x - y)
        .collect();
    let s = stats::sigma_mad(&d) / std::f32::consts::SQRT_2;
    (s > 0.0).then_some(s)
}

/// Ruis van de achtergrond (σ) in één opname: het verschil tussen buren van dezelfde kleur
/// (twee pixels uit elkaar, zodat het ook op een Bayer-mozaïek klopt). Sterren en nevel zijn
/// uitschieters in dat verschil en tellen in de mediaan niet mee.
pub fn background_noise(img: &Image) -> f32 {
    let (w, h) = (img.width, img.height);
    let p = img.plane(0);
    if w < 8 || h < 4 {
        return 0.0;
    }
    // elke derde rij is ruim genoeg
    let mut d = Vec::with_capacity((w / 2) * (h / 3 + 1));
    for y in (0..h).step_by(3) {
        let row = &p[y * w..(y + 1) * w];
        for x in (0..w - 2).step_by(4) {
            d.push(row[x] - row[x + 2]);
        }
    }
    stats::sigma_mad(&d) / std::f32::consts::SQRT_2
}

/// Deel van de pixels dat (bijna) vol zit.
pub fn clipped_fraction(img: &Image) -> f32 {
    let p = img.plane(0);
    let max = p.iter().copied().fold(0f32, f32::max);
    if max <= 0.0 {
        return 0.0;
    }
    // alleen als het beeld echt tegen een plafond zit: veel pixels op precies de hoogste waarde
    let top = p.iter().filter(|v| **v >= max * 0.995).count();
    if top < 4 {
        return 0.0;
    }
    top as f32 / p.len() as f32
}

#[derive(Debug, Clone, PartialEq)]
pub struct Advice {
    /// Uitleesruis en ruis van de achtergrond in de proefopname (σ, beeldeenheden 0..1).
    pub read_noise: f32,
    pub background_noise: f32,
    /// Belichting van de proefopname.
    pub test_seconds: f32,
    /// Hemelvariantie gedeeld door de uitleesvariantie in de proefopname ("swamp factor").
    pub swamp: f32,
    /// Sublengte voor hoogstens 10%, 5% en 2% verlies.
    pub minimal_s: f32,
    pub good_s: f32,
    pub ideal_s: f32,
    /// Achtergrond (mediaan boven de bias) per seconde, en de mediaan van de bias.
    pub sky_rate: f32,
    pub bias_level: f32,
    /// Deel verzadigde pixels in de proefopname.
    pub clipped: f32,
}

/// Lengte van een sub voor hoogstens `loss` verlies, bij `s` hemelvariantie per seconde.
fn seconds_for(read_noise: f32, s: f32, loss: f32) -> f32 {
    read_noise * read_noise / (s * ((1.0 + loss).powi(2) - 1.0))
}

impl Advice {
    /// Verlies aan signaal/ruis (0.05 = 5%) bij subs van `t` seconden, ten opzichte van
    /// dezelfde totale tijd in één opname.
    pub fn loss_at(&self, t: f32) -> f32 {
        let s = self.swamp / self.test_seconds.max(1e-6);
        (1.0 + 1.0 / (s * t.max(1e-6))).sqrt() - 1.0
    }

    /// Niveau van de achtergrond (0..1) bij subs van `t` seconden.
    pub fn background_at(&self, t: f32) -> f32 {
        self.bias_level + self.sky_rate * t
    }

    /// Het advies in gewone woorden.
    pub fn lines(&self) -> Vec<String> {
        let sec = |t: f32| {
            if t >= 100.0 {
                format!("{:.0}", (t / 10.0).round() * 10.0)
            } else if t >= 20.0 {
                format!("{:.0}", (t / 5.0).round() * 5.0)
            } else {
                format!("{t:.0}")
            }
        };
        let mut v = vec![tr!(
            "Advies: subs van ongeveer {a} s. Daarmee verlies je 5% ten opzichte van oneindig lange subs; vanaf {b} s is het verlies al onder de 10%, en langer dan {c} s levert vrijwel niets meer op (2%).",
            a = sec(self.good_s),
            b = sec(self.minimal_s),
            c = sec(self.ideal_s)
        )];
        let now = self.loss_at(self.test_seconds);
        v.push(tr!(
            "De proefopname van {t} s: de hemel geeft {k} keer de uitleesruis (als variantie), verlies {p}%.",
            t = format!("{:.0}", self.test_seconds),
            k = format!("{:.1}", self.swamp),
            p = format!("{:.0}", now * 100.0)
        ));
        if self.background_at(self.good_s) > 0.5 {
            v.push(tr!(
                "Bij die sublengte komt de hemel boven de helft van het bereik van de camera: kies een lagere ISO of kortere subs, anders lopen sterren en de kern van heldere objecten vol."
            ).into());
        }
        if self.clipped > 0.001 {
            v.push(tr!(
                "In de proefopname zit al {p}% van de pixels vol. Voor een helder object zijn extra korte subs voor de kern nuttig (HDR).",
                p = format!("{:.2}", self.clipped * 100.0)
            ));
        }
        if self.good_s < 10.0 {
            v.push(tr!(
                "De hemel is hier zo licht dat de uitleesruis er nauwelijks toe doet: belicht zo lang als het volgen en de verzadiging toelaten."
            ).into());
        }
        v
    }
}

/// Reken het advies uit twee bias-opnamen en een proefopname van `test_seconds`, alle drie
/// ruw (niet gekalibreerd, niet gedebayerd) en met dezelfde ISO of gain.
pub fn advise(
    bias_a: &Image,
    bias_b: &Image,
    light: &Image,
    test_seconds: f32,
) -> Result<Advice, String> {
    if light.channels != 1 || bias_a.channels != 1 {
        return Err(tr!(
            "Het advies heeft ruwe opnamen nodig (niet gedebayerd): in een kleurenbeeld is de ruis al uitgesmeerd."
        )
        .to_string());
    }
    if test_seconds <= 0.0 {
        return Err(tr!("De belichting van de proefopname is onbekend.").to_string());
    }
    let r = read_noise(bias_a, bias_b).ok_or_else(|| {
        tr!("De twee bias-opnamen hebben niet hetzelfde formaat of zijn identiek.").to_string()
    })?;
    let n = background_noise(light);
    let sky_var = n * n - r * r;
    if sky_var <= 0.1 * r * r {
        return Err(tr!(
            "De proefopname is niet ruiziger dan een bias: hij is te kort (of afgedekt) om de hemel te meten. Neem een proefopname van minstens 30 s met dezelfde ISO."
        )
        .to_string());
    }
    let s = sky_var / test_seconds;
    let bias_level = stats::median(bias_a.plane(0));
    Ok(Advice {
        read_noise: r,
        background_noise: n,
        test_seconds,
        swamp: sky_var / (r * r),
        minimal_s: seconds_for(r, s, 0.10),
        good_s: seconds_for(r, s, TARGET_LOSS),
        ideal_s: seconds_for(r, s, 0.02),
        sky_rate: ((stats::median(light.plane(0)) - bias_level) / test_seconds).max(0.0),
        bias_level,
        clipped: clipped_fraction(light),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reproduceerbare normale ruis (Box-Muller op een eenvoudige generator).
    struct Rng(u64);
    impl Rng {
        fn uniform(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 40) as f32 + 0.5) / (1u64 << 24) as f32
        }
        fn normal(&mut self) -> f32 {
            let (a, b) = (self.uniform(), self.uniform());
            (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
        }
    }

    fn noise_frame(rng: &mut Rng, level: f32, sigma: f32) -> Image {
        let mut img = Image::new(400, 300, 1);
        for (i, v) in img.data.iter_mut().enumerate() {
            // vast patroon (banding) dat in het verschil van twee bias-opnamen wegvalt
            let pattern = 0.0001 * ((i % 400) % 7) as f32;
            *v = level + pattern + sigma * rng.normal();
        }
        img
    }

    #[test]
    fn recovers_read_noise_and_the_right_sub_length() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let r = 0.002f32;
        let (b1, b2) = (
            noise_frame(&mut rng, 0.03, r),
            noise_frame(&mut rng, 0.03, r),
        );
        // hemel: variantie 4e-7 per seconde, proef van 30 s
        let (s, t0) = (4.0e-7f32, 30.0f32);
        let mut light = noise_frame(&mut rng, 0.03 + 0.001 * t0, (r * r + s * t0).sqrt());
        // een paar "sterren" mogen de meting niet verstoren
        for k in 0..200 {
            light.data[k * 577 + 13] = 0.9;
        }
        let a = advise(&b1, &b2, &light, t0).unwrap();
        assert!((a.read_noise - r).abs() < 0.05 * r, "{}", a.read_noise);
        let want = r * r / (s * (1.05f32.powi(2) - 1.0));
        assert!(
            (a.good_s - want).abs() < 0.12 * want,
            "{} vs {want}",
            a.good_s
        );
        assert!(a.minimal_s < a.good_s && a.good_s < a.ideal_s);
        // het verlies bij de geadviseerde lengte is de 5% waar op gemikt wordt
        assert!((a.loss_at(a.good_s) - 0.05).abs() < 1e-3);
        assert!(a.loss_at(a.good_s * 4.0) < a.loss_at(a.good_s));
        assert!((a.sky_rate - 0.001).abs() < 1e-4);
        assert!(!a.lines().is_empty());
    }

    #[test]
    fn refuses_a_covered_test_frame_and_debayered_input() {
        let mut rng = Rng(42);
        let (b1, b2) = (
            noise_frame(&mut rng, 0.03, 0.002),
            noise_frame(&mut rng, 0.03, 0.002),
        );
        let dark = noise_frame(&mut rng, 0.03, 0.002);
        assert!(advise(&b1, &b2, &dark, 30.0).is_err());
        let colour = Image::new(400, 300, 3);
        assert!(advise(&b1, &b2, &colour, 30.0).is_err());
        assert!(advise(&b1, &b1, &dark, 30.0).is_err(), "identieke bias");
        let small = Image::new(10, 10, 1);
        assert!(read_noise(&b1, &small).is_none());
    }
}
