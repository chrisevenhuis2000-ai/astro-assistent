//! Bahtinov-masker: de drie diffractiestrepen van een heldere ster vinden en de afstand van de
//! middelste streep tot het kruispunt van de buitenste twee omrekenen naar een focusfout in
//! micrometer. De afleiding van de formule staat in `docs/nightgazer/algoritmen.md`.
//!
//! Werkwijze (eigen implementatie, een Radon-transformatie over het gebied rond de ster):
//!
//! 1. Achtergrond en ruis van de uitsnede; de kern van de ster (tot waar de mediaan van een
//!    ring rond de ster onder 3σ zakt, plus 2 px) telt niet mee.
//! 2. Elke pixel (achtergrond eraf, begrensd op −5σ … 100σ zodat een verzadigde kern of een
//!    hete pixel niet alles bepaalt) wordt voor elke hoek φ (stap 0,5°) in een bak gelegd op
//!    zijn afstand ρ = n·(p − c) tot de lijn door het midden, met n = (−sin φ, cos φ). Een
//!    streep is bij zijn eigen hoek één smalle, hoge bak. Geen drempel: een zwakke streep
//!    bestaat uit veel pixels net boven de ruis. Andere sterren in de uitsnede worden
//!    weggemaskeerd, en alleen bakken dicht bij de ster tellen (een streep gaat door de ster).
//! 3. De drie sterkste pieken in "hoogste bak per hoek" (minstens 3° uit elkaar) zijn de
//!    strepen; de middelste is die waarvan de andere twee aan weerskanten liggen.
//! 4. Per streep wordt de hoek verfijnd (stappen van 0,05°) en de afstand als zwaartepunt per
//!    pixel loodrecht op de streep (venster ±3 px, een paar keer opnieuw gecentreerd; vlak bij
//!    de kern, waar de strepen elkaar raken, telt niet mee).
//! 5. Kruispunt X van de buitenste twee lijnen; de fout is ε = ρ_m − n_m·X: hoe ver de
//!    middelste lijn naast het kruispunt ligt, gemeten langs zijn normaal.
//!
//! Het teken van ε hangt af van hoe de normaal van de middelste lijn wijst. Die ligt vast door
//! de hoek (0..180°); geef bij een reeks metingen de normaal van de vorige mee
//! ([`BahtinovOptions::prev_normal`]), dan springt het teken niet om als de streep bijna
//! horizontaal staat. Welke kant "naar binnen draaien" is, weet alleen de gebruiker: de app
//! vraagt het één keer (kalibreren).

use super::metrics::{background_noise, find_stars, median, MetricOptions, Plane};

/// Hoe goed de strepen gevonden zijn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BahtinovQuality {
    /// Drie duidelijke strepen, de buitenste symmetrisch om de middelste.
    Good,
    /// Gevonden, maar zwak of scheef: het getal is onzeker.
    Weak,
    /// Geen drie strepen gevonden (geen masker, ster te zwak, of verzadigde vlek).
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BahtinovOptions {
    /// Straal (px) rond de ster die niet meetelt; `None` = zelf bepalen.
    pub core_radius: Option<f64>,
    /// Normaal van de middelste streep bij de vorige meting.
    pub prev_normal: Option<(f64, f64)>,
    /// Stap van de grove hoekzoektocht (graden).
    pub angle_step_deg: f64,
}

impl Default for BahtinovOptions {
    fn default() -> Self {
        Self {
            core_radius: None,
            prev_normal: None,
            angle_step_deg: 0.5,
        }
    }
}

/// Eén gevonden streep: richting (graden, 0..180, y omlaag), afstand tot het midden van de ster
/// langs de normaal (−sin φ, cos φ), sterkte en signaal-ruis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spike {
    pub angle_deg: f64,
    pub offset_px: f64,
    pub strength: f64,
    pub snr: f64,
}

impl Spike {
    pub fn normal(&self) -> (f64, f64) {
        let a = self.angle_deg.to_radians();
        (-a.sin(), a.cos())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BahtinovResult {
    pub quality: BahtinovQuality,
    /// Midden van de ster (vlakcoördinaten).
    pub centre: (f64, f64),
    /// Buitenste, middelste, buitenste (als gevonden).
    pub spikes: Vec<Spike>,
    /// Kruispunt van de buitenste strepen (vlakcoördinaten).
    pub crossing: Option<(f64, f64)>,
    /// Afstand van de middelste streep tot het kruispunt, langs `normal` (px van het vlak).
    pub error_px: Option<f64>,
    /// Hoek tussen een buitenste en de middelste streep (gemiddelde van beide kanten).
    pub half_angle_deg: Option<f64>,
    /// Normaal van de middelste streep (voor de volgende meting).
    pub normal: Option<(f64, f64)>,
    /// Straal van de kern die niet meetelde.
    pub core_radius: f64,
    pub message: String,
}

/// Focusfout in micrometer (verschuiving van het brandpunt langs de as) uit de afstand ε (px)
/// tussen middelste streep en kruispunt:
///
/// δ = ε · p · (f / D) · 3π / (2 · (2 + tan θ))
///
/// met p de pixelgrootte (µm), f de brandpuntsafstand, D de opening en θ de hoek tussen een
/// buitenste en de middelste streep. Afleiding (geometrische optiek, masker met de middelste
/// rooster in de ene helft en de twee schuine roosters in de kwarten van de andere helft):
/// het licht door een deel van de opening met zwaartepunt c valt bij een verschuiving δ van de
/// sensor op −c·δ/f; een streep gaat door dat punt. Het zwaartepunt van een halve schijf ligt
/// 4R/(3π) van het midden, dat van een kwart op (4R/(3π), 4R/(3π)). Uitwerken geeft
/// ε = δ · (D/f) · (2/(3π)) · (2 + tan θ). Zie `docs/nightgazer/algoritmen.md`.
pub fn focus_error_um(
    error_px: f64,
    pixel_um: f64,
    focal_mm: f64,
    aperture_mm: f64,
    half_angle_deg: f64,
) -> f64 {
    let n = focal_mm / aperture_mm.max(1e-6);
    let t = half_angle_deg.to_radians().tan();
    error_px * pixel_um * n * 3.0 * std::f64::consts::PI / (2.0 * (2.0 + t))
}

/// Welke kant op draaien.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// Binnen de tolerantie: scherp.
    InFocus,
    /// De focuser naar binnen (korter).
    Inward,
    /// De focuser naar buiten (langer).
    Outward,
}

impl Turn {
    pub fn label(self) -> &'static str {
        match self {
            Turn::InFocus => nachtwacht_i18n::tr!("scherp"),
            Turn::Inward => nachtwacht_i18n::tr!("draai naar binnen"),
            Turn::Outward => nachtwacht_i18n::tr!("draai naar buiten"),
        }
    }
}

/// Advies uit de fout (pixels) en de geijkte richting (`sign`, zie [`calibrate_sign`]).
/// Zonder ijking is de richting onbekend (`None`): welke kant de middelste streep opschuift,
/// hangt af van hoe het masker op de buis zit en of er een diagonaalspiegel in zit.
pub fn advice(error_px: f64, sign: Option<i8>, tolerance_px: f64) -> Option<Turn> {
    if error_px.abs() <= tolerance_px {
        return Some(Turn::InFocus);
    }
    let s = sign.filter(|s| *s != 0)? as f64;
    Some(if error_px * s > 0.0 {
        Turn::Outward
    } else {
        Turn::Inward
    })
}

/// IJken: de fout vóór en na een klein stukje naar buiten draaien. Werd de fout groter
/// (positiever) door naar buiten te draaien, dan betekent een positieve fout "te ver naar
/// buiten" en moet je naar binnen: teken −1. `None` als het verschil te klein is om te zeggen.
pub fn calibrate_sign(before_px: f64, after_outward_px: f64, min_change_px: f64) -> Option<i8> {
    let d = after_outward_px - before_px;
    if d.abs() < min_change_px.max(1e-6) {
        return None;
    }
    Some(if d > 0.0 { -1 } else { 1 })
}

fn wrap90(d: f64) -> f64 {
    let x = (d + 90.0).rem_euclid(180.0) - 90.0;
    if x == -90.0 {
        90.0
    } else {
        x
    }
}

struct Pix {
    dx: f64,
    dy: f64,
    v: f64,
}

/// Zwaartepunt van een streep loodrecht op de richting: per pixel (geen bakken, dus geen
/// rasterpatroon), in een venster van ±`half` px dat een paar keer opnieuw wordt gecentreerd.
/// Pixels dichter dan `min_t` langs de streep bij het midden blijven weg (daar liggen de
/// andere strepen te dichtbij).
fn refine_offset(px: &[Pix], ang_deg: f64, rho0: f64, half: f64, min_t: f64) -> f64 {
    let a = ang_deg.to_radians();
    let (nx, ny) = (-a.sin(), a.cos());
    let (tx, ty) = (a.cos(), a.sin());
    let mut rho = rho0;
    for _ in 0..5 {
        let (mut s0, mut s1) = (0f64, 0f64);
        for p in px {
            let r = nx * p.dx + ny * p.dy;
            if (r - rho).abs() > half || (tx * p.dx + ty * p.dy).abs() < min_t {
                continue;
            }
            s0 += p.v;
            s1 += p.v * r;
        }
        if s0 <= 0.0 {
            break;
        }
        let next = s1 / s0;
        let done = (next - rho).abs() < 1e-4;
        rho = next;
        if done {
            break;
        }
    }
    rho
}

/// Hoogste bak en zijn plek voor één hoek.
fn profile_peak(px: &[Pix], ang_deg: f64, rmax: f64, bin: f64) -> (f64, f64, Vec<f64>) {
    let a = ang_deg.to_radians();
    let (nx, ny) = (-a.sin(), a.cos());
    let nb = (2.0 * rmax / bin).ceil() as usize + 1;
    let mut bins = vec![0f64; nb];
    for p in px {
        let rho = nx * p.dx + ny * p.dy;
        let i = ((rho + rmax) / bin).floor();
        if i >= 0.0 && (i as usize) < nb {
            bins[i as usize] += p.v;
        }
    }
    let (imax, vmax) =
        bins.iter().enumerate().fold(
            (0, f64::MIN),
            |a, (i, v)| if *v > a.1 { (i, *v) } else { a },
        );
    let rho = (imax as f64 + 0.5) * bin - rmax;
    (vmax, rho, bins)
}

/// Zoek de strepen rond `centre` (vlakcoördinaten). Geef een uitsnede rond één heldere ster.
pub fn analyse(p: &Plane, centre: (f64, f64), opts: &BahtinovOptions) -> BahtinovResult {
    let (bg, noise) = background_noise(p);
    let (w, h) = (p.width as f64, p.height as f64);
    let rmax = (centre
        .0
        .min(centre.1)
        .min(w - 1.0 - centre.0)
        .min(h - 1.0 - centre.1))
    .max(4.0);
    // kern: tot waar de mediaan van een ring onder 3σ zakt
    let core = opts.core_radius.unwrap_or_else(|| {
        let mut r = 2.0;
        while r < rmax * 0.6 {
            let mut ring = Vec::new();
            let n = (2.0 * std::f64::consts::PI * r).ceil() as usize * 2;
            for k in 0..n {
                let t = k as f64 / n as f64 * std::f64::consts::TAU;
                let (x, y) = (centre.0 + r * t.cos(), centre.1 + r * t.sin());
                if x >= 0.0 && y >= 0.0 && x < w - 1.0 && y < h - 1.0 {
                    ring.push(p.at(x.round() as usize, y.round() as usize) as f64 - bg);
                }
            }
            if median(&ring) < 3.0 * noise {
                break;
            }
            r += 1.0;
        }
        (r + 2.0).max(4.0)
    });
    let mut result = BahtinovResult {
        quality: BahtinovQuality::NotFound,
        centre,
        spikes: Vec::new(),
        crossing: None,
        error_px: None,
        half_angle_deg: None,
        normal: None,
        core_radius: core,
        message: String::new(),
    };
    let rmax = rmax - 1.0;
    if rmax < core + 8.0 {
        result.message = nachtwacht_i18n::tr!("Uitsnede te klein voor de strepen").to_string();
        return result;
    }
    // andere sterren in de uitsnede afdekken: een rijtje sterren lijkt anders op een streep
    let masks: Vec<(f64, f64, f64)> = find_stars(p, bg, noise, &MetricOptions::default())
        .into_iter()
        .filter(|s| {
            // alleen kleine, ronde sterren: een stuk streep of het kruispunt is dat niet
            s.roundness >= 0.7 && s.hfr < 6.0 && (s.x - centre.0).hypot(s.y - centre.1) > core + 3.0
        })
        .map(|s| (s.x, s.y, (2.5 * s.hfr + 2.0).max(3.0)))
        .collect();
    let mut px = Vec::new();
    let (x0, x1) = (
        (centre.0 - rmax).floor().max(0.0) as usize,
        (centre.0 + rmax).ceil() as usize,
    );
    let (y0, y1) = (
        (centre.1 - rmax).floor().max(0.0) as usize,
        (centre.1 + rmax).ceil() as usize,
    );
    for y in y0..=y1.min(p.height - 1) {
        for x in x0..=x1.min(p.width - 1) {
            let (dx, dy) = (x as f64 - centre.0, y as f64 - centre.1);
            let r = dx.hypot(dy);
            if r < core || r > rmax {
                continue;
            }
            // geen drempel: een zwakke streep is per pixel nauwelijks boven de ruis, maar
            // over zijn hele lengte opgeteld wel; heldere buursterren afkappen
            if masks
                .iter()
                .any(|m| (x as f64 - m.0).hypot(y as f64 - m.1) < m.2)
            {
                continue;
            }
            let v = (p.at(x, y) as f64 - bg).clamp(-5.0 * noise, 100.0 * noise);
            px.push(Pix { dx, dy, v });
        }
    }
    if px.len() < 20 {
        result.message = nachtwacht_i18n::tr!("Geen strepen rond de ster").to_string();
        return result;
    }
    // alleen strepen die vlak langs deze ster lopen (die van een buurster niet)
    let rho_lim = (2.0 * core).max(15.0).min(rmax);
    // grof: hoogste bak per hoek
    let step = opts.angle_step_deg.clamp(0.1, 2.0);
    let na = (180.0 / step).round() as usize;
    let score: Vec<f64> = (0..na)
        .map(|i| profile_peak(&px, i as f64 * step, rho_lim, 1.0).0)
        .collect();
    let sm: Vec<f64> = (0..na)
        .map(|i| (score[(i + na - 1) % na] + 2.0 * score[i] + score[(i + 1) % na]) / 4.0)
        .collect();
    let base = median(&sm).max(1e-9);
    let spread = {
        let d: Vec<f64> = sm.iter().map(|v| (v - base).abs()).collect();
        (1.4826 * median(&d)).max(base * 0.05)
    };
    let mut peaks: Vec<(usize, f64)> = (0..na)
        .filter(|&i| sm[i] >= sm[(i + na - 1) % na] && sm[i] > sm[(i + 1) % na])
        .map(|i| (i, sm[i]))
        .collect();
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    let min_sep = (3.0 / step).ceil() as usize;
    let mut chosen: Vec<(usize, f64)> = Vec::new();
    for pk in peaks {
        let far = chosen.iter().all(|c| {
            let d = (pk.0 as isize - c.0 as isize).unsigned_abs();
            d.min(na - d) >= min_sep
        });
        if far {
            chosen.push(pk);
        }
        if chosen.len() == 3 {
            break;
        }
    }
    if chosen.len() < 3 || (chosen[2].1 - base) < 4.0 * spread {
        result.message = nachtwacht_i18n::tr!("Geen drie strepen gevonden").to_string();
        return result;
    }
    // verfijnen
    let mut spikes: Vec<Spike> = chosen
        .iter()
        .map(|&(i, s)| {
            let a0 = i as f64 * step;
            let mut best = (f64::MIN, a0);
            let mut a = a0 - 1.0;
            while a <= a0 + 1.0 {
                let (v, _, _) = profile_peak(&px, a, rho_lim, 0.25);
                if v > best.0 {
                    best = (v, a);
                }
                a += 0.05;
            }
            // -1e-15 wordt met rem_euclid precies 180: dan nog eens terug naar 0
            let ang = match best.1.rem_euclid(180.0) {
                a if a >= 180.0 => a - 180.0,
                a => a,
            };
            let (_, rho0, _) = profile_peak(&px, ang, rho_lim, 0.25);
            // de andere strepen liggen dichter dan het venster bij deze als |t| klein is
            let near = chosen
                .iter()
                .filter(|o| o.0 != i)
                .map(|o| {
                    let d = (o.0 as isize - i as isize).unsigned_abs();
                    d.min(na - d) as f64 * step
                })
                .fold(90.0f64, f64::min)
                .to_radians()
                .sin()
                .max(0.02);
            let rho = refine_offset(&px, ang, rho0, 3.0, 2.0 * 3.0 / near);
            Spike {
                angle_deg: ang,
                offset_px: rho,
                strength: s,
                snr: (s - base) / spread,
            }
        })
        .collect();
    // de middelste: de andere twee liggen aan weerskanten
    let mut mid = None;
    for m in 0..3 {
        let (a, b) = ((m + 1) % 3, (m + 2) % 3);
        let d1 = wrap90(spikes[a].angle_deg - spikes[m].angle_deg);
        let d2 = wrap90(spikes[b].angle_deg - spikes[m].angle_deg);
        if d1 * d2 < 0.0 && d1.abs() < 60.0 && d2.abs() < 60.0 {
            mid = Some((m, a, b, d1, d2));
            break;
        }
    }
    let Some((m, a, b, d1, d2)) = mid else {
        result.message =
            nachtwacht_i18n::tr!("De strepen passen niet bij een Bahtinov-masker").to_string();
        result.spikes = spikes;
        return result;
    };
    let (sa, mut sm_, sb) = if d1 < 0.0 {
        (spikes[a], spikes[m], spikes[b])
    } else {
        (spikes[b], spikes[m], spikes[a])
    };
    let half = (d1.abs() + d2.abs()) / 2.0;
    // kruispunt van de buitenste lijnen (relatief tot het midden)
    let (na_, nb_) = (sa.normal(), sb.normal());
    let det = na_.0 * nb_.1 - na_.1 * nb_.0;
    if det.abs() < 1e-6 {
        result.message = nachtwacht_i18n::tr!("De buitenste strepen lopen evenwijdig").to_string();
        return result;
    }
    let xr = (sa.offset_px * nb_.1 - sb.offset_px * na_.1) / det;
    let yr = (na_.0 * sb.offset_px - nb_.0 * sa.offset_px) / det;
    // normaal van de middelste vasthouden
    let mut nm = sm_.normal();
    if let Some(prev) = opts.prev_normal {
        if nm.0 * prev.0 + nm.1 * prev.1 < 0.0 {
            nm = (-nm.0, -nm.1);
            sm_.offset_px = -sm_.offset_px;
        }
    }
    let err = sm_.offset_px - (nm.0 * xr + nm.1 * yr);
    spikes = vec![sa, sm_, sb];
    let weakest = spikes.iter().map(|s| s.snr).fold(f64::MAX, f64::min);
    let asym = (d1.abs() - d2.abs()).abs();
    result.quality = if weakest >= 6.0 && asym < 3.0 && (5.0..=45.0).contains(&half) {
        BahtinovQuality::Good
    } else {
        BahtinovQuality::Weak
    };
    result.message = match result.quality {
        BahtinovQuality::Good => String::new(),
        _ => nachtwacht_i18n::tr!("Strepen zwak of scheef: het getal is onzeker").to_string(),
    };
    result.spikes = spikes;
    result.crossing = Some((centre.0 + xr, centre.1 + yr));
    result.error_px = Some(err);
    result.half_angle_deg = Some(half);
    result.normal = Some(nm);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::synth::{self, SynthStar};

    fn pattern(
        phi0: f64,
        half: f64,
        err: f64,
        crossing: (f64, f64),
        noise: f64,
        seed: u64,
    ) -> Plane {
        let (w, h) = (220usize, 220usize);
        let (cx, cy) = (110.3, 108.7);
        let mut buf = synth::render(
            w,
            h,
            &[SynthStar::gauss(cx, cy, 3_000_000.0, 3.0)],
            1000.0,
            noise,
            seed,
        );
        let lines = synth::bahtinov_lines(phi0, half, err, crossing, 400.0, 1.3, 60.0);
        synth::add_lines(&mut buf, w, h, cx, cy, &lines);
        Plane::new(w, h, buf, 1e9)
    }

    #[test]
    fn finds_known_offset_with_sign() {
        for (phi0, half, err) in [
            (30.0, 20.0, 1.5),
            (30.0, 20.0, -1.5),
            (95.0, 15.0, 0.6),
            (150.0, 25.0, -2.4),
            (2.0, 20.0, 0.0),
        ] {
            let p = pattern(phi0, half, err, (0.4, -0.3), 8.0, 3);
            let r = analyse(&p, (110.3, 108.7), &BahtinovOptions::default());
            assert_eq!(
                r.quality,
                BahtinovQuality::Good,
                "{phi0} {half} {err}: {r:?}"
            );
            // teken volgens de canonieke normaal van de middelste lijn (0..180°)
            let got = r.error_px.unwrap();
            assert!((got - err).abs() < 0.15, "{phi0} {half} {err}: {got}");
            assert!((r.half_angle_deg.unwrap() - half).abs() < 0.5);
        }
    }

    #[test]
    fn sign_is_kept_with_previous_normal() {
        // middelste streep bijna horizontaal: canoniek springt de hoek tussen 179,9° en 0,1°
        let p = pattern(179.8, 20.0, 1.0, (0.0, 0.0), 6.0, 4);
        let first = analyse(&p, (110.3, 108.7), &BahtinovOptions::default());
        let n = first.normal.unwrap();
        // zelfde fout, maar de canonieke normaal bij 0,3° wijst de andere kant op
        let p2 = pattern(0.3, 20.0, -1.0, (0.0, 0.0), 6.0, 5);
        let second = analyse(
            &p2,
            (110.3, 108.7),
            &BahtinovOptions {
                prev_normal: Some(n),
                ..BahtinovOptions::default()
            },
        );
        let (e1, e2) = (first.error_px.unwrap(), second.error_px.unwrap());
        assert!(
            e1.signum() == e2.signum() && (e1 - e2).abs() < 0.3,
            "{e1} {e2}"
        );
    }

    #[test]
    fn calibration_gives_the_turn_direction() {
        // naar buiten draaien maakte de fout groter: een positieve fout = te ver naar buiten
        let sign = calibrate_sign(0.5, 1.4, 0.2);
        assert_eq!(sign, Some(-1));
        assert_eq!(advice(1.0, sign, 0.1), Some(Turn::Inward));
        assert_eq!(advice(-1.0, sign, 0.1), Some(Turn::Outward));
        assert_eq!(advice(0.05, sign, 0.1), Some(Turn::InFocus));
        // de andere kant op
        let sign = calibrate_sign(0.5, -0.6, 0.2);
        assert_eq!(advice(1.0, sign, 0.1), Some(Turn::Outward));
        // te weinig veranderd: geen ijking, geen richting
        assert_eq!(calibrate_sign(0.5, 0.55, 0.2), None);
        assert_eq!(advice(1.0, None, 0.1), None);
    }

    #[test]
    fn no_mask_gives_not_found() {
        let (w, h) = (200usize, 200usize);
        let buf = synth::render(
            w,
            h,
            &[SynthStar::gauss(100.0, 100.0, 2_000_000.0, 3.0)],
            1000.0,
            8.0,
            9,
        );
        let r = analyse(
            &Plane::new(w, h, buf, 1e9),
            (100.0, 100.0),
            &BahtinovOptions::default(),
        );
        assert_eq!(r.quality, BahtinovQuality::NotFound);
        assert!(r.error_px.is_none());
    }

    #[test]
    fn micron_conversion() {
        // 731 mm f/4,8, pixels 6,54 µm, θ = 20°: 1 px ≈ 62,7 µm
        let d = focus_error_um(1.0, 6.54, 731.0, 152.0, 20.0);
        let n = 731.0 / 152.0;
        let expect =
            6.54 * n * 3.0 * std::f64::consts::PI / (2.0 * (2.0 + 20f64.to_radians().tan()));
        assert!((d - expect).abs() < 1e-9);
        assert!((d - 62.7).abs() < 0.2, "{d}");
        assert!(focus_error_um(-0.5, 6.54, 731.0, 152.0, 20.0) < 0.0);
        // terug: de afleiding ε = δ·(D/f)·(2/(3π))·(2 + tan θ)
        let delta = 100.0;
        let eps_um = delta * (152.0 / 731.0) * 2.0 / (3.0 * std::f64::consts::PI)
            * (2.0 + 20f64.to_radians().tan());
        let back = focus_error_um(eps_um / 6.54, 6.54, 731.0, 152.0, 20.0);
        assert!((back - delta).abs() < 1e-9);
    }
}
