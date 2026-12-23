//! Non-local means (NLM): structuurbehoudende ruisreductie, met variantiestabilisatie voor
//! lineaire data.
//!
//! **Bronnen** (alleen openbare literatuur):
//! * A. Buades, B. Coll & J.-M. Morel, "A non-local algorithm for image denoising", CVPR 2005;
//!   en dezelfde auteurs, "Non-Local Means Denoising", *Image Processing On Line* 1 (2011):
//!   elk pixel wordt het gewogen gemiddelde van pixels in een zoekvenster, met gewicht
//!   `exp(−max(d² − 2σ², 0) / h²)`, waarbij `d²` het gemiddelde kwadratische verschil tussen
//!   de twee patches is. Het pixel zelf telt mee met gewicht 1 (afstand 0, zoals in 2005).
//! * J. Darbon, A. Cunha, T. F. Chan, S. Osher & G. J. Jensen, "Fast nonlocal filtering
//!   applied to electron cryomicroscopy", ISBI 2008: per verschuiving één verschilbeeld,
//!   dat over de patch wordt opgeteld (boxfilter), zodat de kosten niet met de patchgrootte
//!   kwadratisch groeien. De symmetrie `d(p, p+o) = d(p+o, p)` halveert het aantal
//!   verschuivingen.
//! * F. J. Anscombe, "The transformation of Poisson, binomial and negative-binomial data",
//!   Biometrika 35 (1948), en de gegeneraliseerde Anscombe-transformatie voor Poisson–Gauss-ruis
//!   (J.-L. Starck, F. Murtagh & A. Bijaoui, *Image Processing and Data Analysis: The
//!   Multiscale Approach*, 1998): bij `var(x) = a + g·x` maakt
//!   `T(x) = (2/g)·√(g·x + ⅜g² + a)` de ruis ongeveer 1.
//! * Terugtransformatie: de algebraïsche inverse is vertekend; de asymptotisch zuivere
//!   inverse (Anscombe 1948; M. Mäkitalo & A. Foi, "Optimal inversion of the generalized
//!   Anscombe transformation for Poisson-Gaussian noise", IEEE TIP 22, 2013) gebruikt
//!   `E[T]² ≈ E[T²] − 1`.
//!
//! **Eigen keuzes:**
//! * Ruis σ per vlak uit de MAD van de fijnste schaal ([`crate::stack::fine_noise`]); de
//!   sterkte is `h / σ`.
//! * Kleur: helderheid (gemiddelde van de kanalen) en kleurverschil apart, zoals in
//!   [`crate::mmt`]. De helderheid gebruikt alleen helderheidspatches. De gewichten voor het
//!   kleurverschil komen uit helderheid én kleurverschil samen (elk gedeeld door zijn eigen
//!   σ²): een gekleurde ster of een kleurgrens wordt zo herkend, en de helderheid (met de
//!   beste signaal-ruisverhouding) stuurt mee. Kleurruis mag een veel grotere sterkte krijgen.
//! * Ruismodel voor lineaire data: per kanaal wordt `var(x) = a + g·x` geschat uit het beeld
//!   zelf (residu tegenover de vier buren, in klassen van het lokale niveau, robuuste
//!   MAD-σ per klasse, Theil–Sen-lijn). Groeit de ruis niet meetbaar met het signaal, dan
//!   valt het terug op constante ruis (alleen schalen met 1/σ); [`NlmReport`] zegt welke.
//! * De zuivere inverse krijgt per pixel de resterende variantie `v` van het gefilterde
//!   gemiddelde mee (`Σw²/(Σw)²`): `x = (g/4)(D² + 1 − v) − c/g`. Ongefilterd (`v = 1`) is dat
//!   precies de algebraïsche inverse, volledig uitgemiddeld (`v → 0`) de asymptotisch zuivere.
//! * Snelle `exp` (2^x met een veelterm, relatieve fout ≈ 10⁻⁴) voor de gewichten.
//! * Gewicht 1 voor het pixel zelf (niet het grootste burengewicht uit IPOL 2011): dat
//!   laatste vervlakte sterkernen, omdat dan de "minst slechte" buren half meetellen.
//! * Werk in tegels van 128 × 128 px over alle kernen (`crate::par`); per tegel
//!   alleen de omgeving met marge (enkele MB per thread). Daarnaast ≈ 3,5 × de beeldgrootte
//!   aan volle vlakken (helderheid/kleurverschil, gefilterd, restvariantie, uitvoer).
//! * Sterbescherming (optioneel): sterren uit [`crate::stars::detect`] krijgen binnen 1 FWHM
//!   het origineel terug, aflopend tot 0 op 2 FWHM.

use crate::image::Image;

/// Instellingen voor [`denoise`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NlmOptions {
    /// Sterkte voor de helderheid: `h` als veelvoud van de geschatte ruis σ (0 = uit).
    pub luminance_strength: f32,
    /// Sterkte voor het kleurverschil (0 = uit); mag veel hoger dan de helderheid.
    pub chrominance_strength: f32,
    /// Straal van de patch (1..3): 1 = 3×3, 2 = 5×5, 3 = 7×7.
    pub patch_radius: usize,
    /// Straal van het zoekvenster (5..12).
    pub search_radius: usize,
    /// Mengen met het origineel: 0 = origineel, 1 = volledig gefilterd.
    pub amount: f32,
    /// Lineaire (niet-gestrekte) data: ruis eerst stabiliseren (Anscombe).
    pub linear: bool,
    /// Sterbescherming: 0 = uit, 1 = sterkernen helemaal origineel.
    pub star_protection: f32,
}

impl Default for NlmOptions {
    fn default() -> Self {
        Self {
            luminance_strength: 0.8,
            chrominance_strength: 2.0,
            patch_radius: 2,
            search_radius: 8,
            amount: 1.0,
            linear: false,
            star_protection: 0.0,
        }
    }
}

/// Ruismodel `var(x) = var0 + gain·x` (in beeldeenheden 0..1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseModel {
    pub gain: f32,
    pub var0: f32,
}

/// Welke stabilisatie per kanaal is gebruikt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stabilisation {
    /// Niet gevraagd (gestrekte data): ruis wordt als constant behandeld.
    None,
    /// Lineair gevraagd, maar de ruis groeit niet meetbaar met het signaal: alleen schalen
    /// met 1/σ (constante ruis).
    ConstantNoise { sigma: f32 },
    /// Gegeneraliseerde Anscombe-transformatie met het geschatte model.
    GeneralizedAnscombe(NoiseModel),
}

/// Wat [`denoise_with_report`] gedaan heeft.
#[derive(Debug, Clone, PartialEq)]
pub struct NlmReport {
    /// Per kanaal.
    pub stabilisation: Vec<Stabilisation>,
    /// Geschatte ruis σ van de helderheid (in het gestabiliseerde domein als dat er is).
    pub sigma_luminance: f32,
    /// Geschatte ruis σ per kleurverschilvlak (leeg bij mono).
    pub sigma_chrominance: Vec<f32>,
    /// Aantal beschermde sterren.
    pub protected_stars: usize,
}

const TILE: usize = 128;

/// Ruisreductie met non-local means. Zie de moduledocumentatie.
pub fn denoise(img: &Image, o: &NlmOptions) -> Image {
    denoise_with_report(img, o).0
}

/// Ruis σ van één vlak uit de fijnste schaal (MAD).
pub fn noise_sigma(p: &[f32], w: usize, h: usize) -> f32 {
    crate::stack::fine_noise(p, w, h)
}

/// Spiegelen aan de rand (zonder het randpixel te herhalen), ook voor heel kleine beelden.
fn mirror(i: isize, n: usize) -> usize {
    if n <= 1 {
        return 0;
    }
    let period = 2 * (n as isize - 1);
    let k = i.rem_euclid(period);
    (if k >= n as isize { period - k } else { k }) as usize
}

/// Schat `var(x) = var0 + gain·x` uit het beeld zelf. `None` als de ruis niet meetbaar met
/// het signaal groeit (of er te weinig gegevens zijn).
pub fn fit_noise_model(p: &[f32], w: usize, h: usize) -> Option<NoiseModel> {
    if w < 8 || h < 8 {
        return None;
    }
    let step = (((w * h) as f64 / 500_000.0).sqrt().ceil() as usize).max(1);
    // (lokaal niveau, residu): het 3×3-gemiddelde en `p − ¼·buren` zijn bij witte ruis
    // ongecorreleerd, dus het niveau stuurt de klasse zonder het residu te vertekenen
    let mut samples: Vec<(f32, f32)> = Vec::new();
    for y in (1..h - 1).step_by(step) {
        for x in (1..w - 1).step_by(step) {
            let i = y * w + x;
            let n4 = p[i - 1] + p[i + 1] + p[i - w] + p[i + w];
            let n8 = n4 + p[i - w - 1] + p[i - w + 1] + p[i + w - 1] + p[i + w + 1];
            let m = (n8 + p[i]) / 9.0;
            let r = p[i] - 0.25 * n4;
            if m.is_finite() && r.is_finite() {
                samples.push((m, r));
            }
        }
    }
    if samples.len() < 1000 {
        return None;
    }
    samples.sort_by(|a, b| a.0.total_cmp(&b.0));
    let q = |f: f64| samples[((samples.len() - 1) as f64 * f) as usize].0;
    let (lo, hi) = (q(0.005), q(0.995));
    if hi - lo <= 1e-6 {
        return None;
    }
    const BINS: usize = 32;
    let width = (hi - lo) / BINS as f32;
    let mut points: Vec<(f32, f32)> = Vec::new();
    let mut start = samples.partition_point(|s| s.0 < lo);
    for k in 0..BINS {
        let edge = if k + 1 == BINS {
            hi + f32::EPSILON * hi.abs()
        } else {
            lo + width * (k + 1) as f32
        };
        let end = samples.partition_point(|s| s.0 < edge).max(start);
        let bin = &samples[start..end];
        start = end;
        if bin.len() < 50 {
            continue;
        }
        let level = bin[bin.len() / 2].0;
        let r: Vec<f32> = bin.iter().map(|s| s.1).collect();
        // residu tegenover vier buren heeft variantie 1,25 σ²
        let var = crate::stats::sigma_mad(&r).powi(2) / 1.25;
        points.push((level, var));
    }
    if points.len() < 4 {
        return None;
    }
    // Theil–Sen: mediaan van de paarsgewijze hellingen
    let mut slopes = Vec::new();
    for i in 0..points.len() {
        for j in i + 1..points.len() {
            let dl = points[j].0 - points[i].0;
            if dl > 0.5 * width {
                slopes.push((points[j].1 - points[i].1) / dl);
            }
        }
    }
    if slopes.is_empty() {
        return None;
    }
    let gain = crate::stats::median(&slopes);
    let resid: Vec<f32> = points.iter().map(|(l, v)| v - gain * l).collect();
    let var0 = crate::stats::median(&resid);
    let (l_lo, l_hi) = (points[0].0, points[points.len() - 1].0);
    let (v_lo, v_hi) = (var0 + gain * l_lo, var0 + gain * l_hi);
    // ruis moet echt groeien: minstens 25 % meer variantie over het bereik
    if !(gain > 0.0 && v_lo > 0.0 && v_hi > 1.25 * v_lo) {
        return None;
    }
    Some(NoiseModel { gain, var0 })
}

/// Transformatie naar een domein met (ongeveer) eenheidsruis, en terug.
#[derive(Debug, Clone, Copy)]
enum Transform {
    Identity,
    Scale(f64),
    /// `T = (2/g)·√(g·x + c)`, `c = ⅜g² + a`.
    Gat {
        g: f64,
        c: f64,
    },
}

impl Transform {
    fn forward(&self, x: f32) -> f32 {
        match *self {
            Transform::Identity => x,
            Transform::Scale(s) => (x as f64 / s) as f32,
            Transform::Gat { g, c } => ((2.0 / g) * (g * x as f64 + c).max(0.0).sqrt()) as f32,
        }
    }

    /// `v`: resterende variantie van het gefilterde gemiddelde (1 = ongefilterd).
    fn inverse(&self, t: f32, v: f32) -> f32 {
        match *self {
            Transform::Identity => t,
            Transform::Scale(s) => (t as f64 * s) as f32,
            Transform::Gat { g, c } => {
                let t = (t as f64).max(0.0);
                let v = (v as f64).clamp(0.0, 1.0);
                ((g / 4.0) * (t * t + 1.0 - v) - c / g) as f32
            }
        }
    }
}

/// `exp(−z)` voor `z ≥ 0`, snel (relatieve fout ≈ 1,5·10⁻⁴). De oorspronkelijke vorm, als
/// maatstaf voor [`exp_neg_fast`] in de tests.
#[cfg(test)]
fn exp_neg(z: f32) -> f32 {
    // 2^t met t = −z·log2(e) ≥ −115,5
    if z > 80.0 {
        return 0.0;
    }
    let t = -z * std::f32::consts::LOG2_E;
    let tt = t + 126.0;
    let k = tt as i32; // tt ≥ 0, dus afkappen = naar beneden afronden
    let f = tt - k as f32;
    let p = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * 0.001_333_4))));
    f32::from_bits(((k + 1) as u32) << 23) * p
}

/// Als [`exp_neg`] (bit voor bit dezelfde uitkomst), zonder sprong: zo kan een lus erover
/// gevectoriseerd worden.
#[inline(always)]
fn exp_neg_fast(z: f32) -> f32 {
    let zc = z.min(80.0);
    let t = -zc * std::f32::consts::LOG2_E;
    let tt = t + 126.0;
    let k = tt as i32;
    let f = tt - k as f32;
    let p = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_1 + f * (0.009_618_1 + f * 0.001_333_4))));
    let v = f32::from_bits(((k + 1) as u32) << 23) * p;
    if z > 80.0 {
        0.0
    } else {
        v
    }
}

/// Gefilterde vlakken van één tegel.
struct TileOut {
    planes: Vec<Vec<f32>>,
    var_lum: Vec<f32>,
    var_chroma: Vec<f32>,
}

/// Parameters van het filter op de vlakken `[Y, D₀, …]`.
struct Filter<'a> {
    planes: &'a [Vec<f32>],
    w: usize,
    h: usize,
    rp: usize,
    rs: usize,
    /// 1/σ² per vlak (voor de afstand).
    inv_var: Vec<f32>,
    /// 1/k² voor helderheid en kleur (0 = uit).
    inv_kl2: f32,
    inv_kc2: f32,
}

impl Filter<'_> {
    fn lum_on(&self) -> bool {
        self.inv_kl2 > 0.0
    }

    fn chroma_on(&self) -> bool {
        self.inv_kc2 > 0.0 && self.planes.len() > 1
    }

    fn tile(&self, x0: usize, y0: usize, tw: usize, th: usize) -> TileOut {
        let (w, h, rp, rs) = (self.w, self.h, self.rp, self.rs);
        let r = rs + rp;
        let (lw, lh) = (tw + 2 * r, th + 2 * r);
        let np = self.planes.len();
        let nd = np - 1;
        let (lum_on, chroma_on) = (self.lum_on(), self.chroma_on());
        // lokale kopie met marge r (gespiegeld aan de beeldrand)
        let xs: Vec<usize> = (0..lw)
            .map(|lx| mirror(x0 as isize + lx as isize - r as isize, w))
            .collect();
        let local: Vec<Vec<f32>> = self
            .planes
            .iter()
            .map(|p| {
                let mut l = Vec::with_capacity(lw * lh);
                for ly in 0..lh {
                    let gy = mirror(y0 as isize + ly as isize - r as isize, h);
                    let row = &p[gy * w..(gy + 1) * w];
                    l.extend(xs.iter().map(|&gx| row[gx]));
                }
                l
            })
            .collect();
        let n = tw * th;
        let mut l_sum = vec![0f32; n];
        let mut l_sq = vec![0f32; n];
        let mut l_acc = vec![0f32; n];
        let (mut c_sum, mut c_sq) = (vec![0f32; n], vec![0f32; n]);
        let mut c_acc = vec![vec![0f32; n]; if chroma_on { nd } else { 0 }];
        let mut e_y = vec![0f32; lw * lh];
        let mut e_c = vec![0f32; if chroma_on { lw * lh } else { 0 }];
        let mut v_y = vec![0f32; lw];
        let mut v_c = vec![0f32; lw];
        let mut w_l = vec![0f32; lw];
        let mut w_c = vec![0f32; lw];
        let mut d_y = vec![0f32; lw];
        let mut d_c = vec![0f32; lw];
        let patch = ((2 * rp + 1) * (2 * rp + 1)) as f32;
        let inv_p = 1.0 / patch;
        let inv_pc = 1.0 / (patch * np as f32);
        let ri = r as isize;
        let (twi, thi) = (tw as isize, th as isize);
        let rpi = rp as isize;
        // halve verzameling verschuivingen: dy > 0, of dy = 0 en dx > 0
        for dy in 0..=rs as isize {
            let dx_from = if dy == 0 { 1 } else { -(rs as isize) };
            for dx in dx_from..=rs as isize {
                // middelpunten p: rijen [−dy, th), kolommen [xa, xb)
                let (xa, xb) = (0.min(-dx), twi.max(twi - dx));
                let off = dy * lw as isize + dx;
                // verschilbeeld voor rijen [−dy − rp, th + rp), kolommen [xa − rp, xb + rp)
                let (ca, cb) = ((xa - rpi + ri) as usize, (xb + rpi + ri) as usize);
                for ey in (-dy - rpi)..(thi + rpi) {
                    let base = ((ey + ri) * lw as isize) as usize;
                    let (a, b) = (base + ca, base + cb);
                    let nb = (a as isize + off) as usize;
                    let iy = self.inv_var[0];
                    let (src, dst) = (&local[0][a..b], &local[0][nb..nb + (b - a)]);
                    for ((e, s), d) in e_y[a..b].iter_mut().zip(src).zip(dst) {
                        let t = s - d;
                        *e = t * t * iy;
                    }
                    if chroma_on {
                        let ec = &mut e_c[a..b];
                        ec.fill(0.0);
                        for k in 0..nd {
                            let ik = self.inv_var[k + 1];
                            let (src, dst) = (&local[k + 1][a..b], &local[k + 1][nb..nb + (b - a)]);
                            for ((e, s), d) in ec.iter_mut().zip(src).zip(dst) {
                                let t = s - d;
                                *e += t * t * ik;
                            }
                        }
                    }
                }
                let span = cb - ca;
                let wn = (xb - xa) as usize;
                for y in -dy..thi {
                    // verticaal optellen over de patch
                    let row0 = ((y - rpi + ri) * lw as isize) as usize + ca;
                    v_y[..span].copy_from_slice(&e_y[row0..row0 + span]);
                    for k in 1..=2 * rp {
                        let rk = row0 + k * lw;
                        for (v, e) in v_y[..span].iter_mut().zip(&e_y[rk..rk + span]) {
                            *v += e;
                        }
                    }
                    if chroma_on {
                        v_c[..span].copy_from_slice(&e_c[row0..row0 + span]);
                        for k in 1..=2 * rp {
                            let rk = row0 + k * lw;
                            for (v, e) in v_c[..span].iter_mut().zip(&e_c[rk..rk + span]) {
                                *v += e;
                            }
                        }
                    }
                    // horizontaal optellen en gewichten, in aparte lussen zonder sprongen
                    // zodat de compiler ze over i vectoriseert (zelfde volgorde per pixel)
                    let d = &mut d_y[..wn];
                    d.copy_from_slice(&v_y[..wn]);
                    for j in 1..=2 * rp {
                        for (o, v) in d.iter_mut().zip(&v_y[j..j + wn]) {
                            *o += v;
                        }
                    }
                    if lum_on {
                        let k = self.inv_kl2;
                        for (o, ds) in w_l[..wn].iter_mut().zip(d.iter()) {
                            *o = exp_neg_fast((ds * inv_p - 2.0).max(0.0) * k);
                        }
                    }
                    if chroma_on {
                        let c = &mut d_c[..wn];
                        c.copy_from_slice(d);
                        for j in 0..=2 * rp {
                            for (o, v) in c.iter_mut().zip(&v_c[j..j + wn]) {
                                *o += v;
                            }
                        }
                        let k = self.inv_kc2;
                        for (o, cs) in w_c[..wn].iter_mut().zip(c.iter()) {
                            *o = exp_neg_fast((cs * inv_pc - 2.0).max(0.0) * k);
                        }
                    }
                    // p in de tegel: buur q = p + o
                    if y >= 0 {
                        let a = y as usize * tw;
                        let wo = (-xa) as usize;
                        let nb = ((y + dy + ri) * lw as isize + dx + ri) as usize;
                        if lum_on {
                            accumulate(
                                &w_l[wo..wo + tw],
                                &local[0][nb..nb + tw],
                                &mut l_sum[a..a + tw],
                                &mut l_sq[a..a + tw],
                                &mut l_acc[a..a + tw],
                            );
                        }
                        if chroma_on {
                            accumulate_multi(
                                &w_c[wo..wo + tw],
                                &local[1..],
                                nb,
                                &mut c_sum[a..a + tw],
                                &mut c_sq[a..a + tw],
                                &mut c_acc,
                                a,
                            );
                        }
                    }
                    // q = p + o in de tegel: buur p
                    let qy = y + dy;
                    if qy < thi {
                        let a = qy as usize * tw;
                        let wo = (-dx - xa) as usize;
                        let nb = ((y + ri) * lw as isize + ri - dx) as usize;
                        if lum_on {
                            accumulate(
                                &w_l[wo..wo + tw],
                                &local[0][nb..nb + tw],
                                &mut l_sum[a..a + tw],
                                &mut l_sq[a..a + tw],
                                &mut l_acc[a..a + tw],
                            );
                        }
                        if chroma_on {
                            accumulate_multi(
                                &w_c[wo..wo + tw],
                                &local[1..],
                                nb,
                                &mut c_sum[a..a + tw],
                                &mut c_sq[a..a + tw],
                                &mut c_acc,
                                a,
                            );
                        }
                    }
                }
            }
        }
        // het pixel zelf telt mee met gewicht 1 (afstand 0). De variant uit IPOL 2011 (het
        // grootste gewicht van de buren) bleek sterkernen te vervlakken: als geen enkele
        // patch lijkt, worden dan toch de beste (slechte) buren half meegemiddeld.
        let centre = |k: usize, i: usize| local[k][(i / tw + r) * lw + i % tw + r];
        let mut planes = vec![vec![0f32; n]; np];
        let mut var_lum = vec![1f32; n];
        let mut var_chroma = vec![1f32; n];
        for i in 0..n {
            if lum_on {
                let s = l_sum[i] + 1.0;
                planes[0][i] = (l_acc[i] + centre(0, i)) / s;
                var_lum[i] = (l_sq[i] + 1.0) / (s * s);
            } else {
                planes[0][i] = centre(0, i);
            }
            for k in 1..np {
                if chroma_on {
                    let s = c_sum[i] + 1.0;
                    planes[k][i] = (c_acc[k - 1][i] + centre(k, i)) / s;
                    var_chroma[i] = (c_sq[i] + 1.0) / (s * s);
                } else {
                    planes[k][i] = centre(k, i);
                }
            }
        }
        TileOut {
            planes,
            var_lum,
            var_chroma,
        }
    }
}

#[inline(always)]
fn accumulate(wt: &[f32], val: &[f32], sum: &mut [f32], sq: &mut [f32], acc: &mut [f32]) {
    let n = wt.len();
    let (val, sum, sq, acc) = (&val[..n], &mut sum[..n], &mut sq[..n], &mut acc[..n]);
    for i in 0..n {
        let w = wt[i];
        sum[i] += w;
        sq[i] += w * w;
        acc[i] += w * val[i];
    }
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn accumulate_multi(
    wt: &[f32],
    planes: &[Vec<f32>],
    nb: usize,
    sum: &mut [f32],
    sq: &mut [f32],
    acc: &mut [Vec<f32>],
    a: usize,
) {
    let n = wt.len();
    let (sum, sq) = (&mut sum[..n], &mut sq[..n]);
    for i in 0..n {
        let w = wt[i];
        sum[i] += w;
        sq[i] += w * w;
    }
    for (p, ac) in planes.iter().zip(acc.iter_mut()) {
        let val = &p[nb..nb + n];
        for (o, (w, v)) in ac[a..a + n].iter_mut().zip(wt.iter().zip(val)) {
            *o += w * v;
        }
    }
}

/// Filtert de vlakken `[Y, D₀, …]`; geeft de gefilterde vlakken en de resterende variantie
/// (helderheid, kleur) per pixel terug.
fn run_filter(f: &Filter) -> (Vec<Vec<f32>>, Vec<f32>, Vec<f32>) {
    let (w, h) = (f.w, f.h);
    let np = f.planes.len();
    let mut out = vec![vec![0f32; w * h]; np];
    let mut var_l = vec![1f32; w * h];
    let mut var_c = vec![1f32; w * h];
    let tiles_x = w.div_ceil(TILE);
    // per band van tegelrijen: begrensd extra geheugen
    for y0 in (0..h).step_by(TILE) {
        let th = TILE.min(h - y0);
        let results: Vec<(usize, TileOut)> = crate::par::map(tiles_x, usize::MAX, |t| {
            let x0 = t * TILE;
            (x0, f.tile(x0, y0, TILE.min(w - x0), th))
        });
        for (x0, t) in results {
            let tw = TILE.min(w - x0);
            for yy in 0..th {
                let (src, dst) = (yy * tw, (y0 + yy) * w + x0);
                for (k, o) in out.iter_mut().enumerate() {
                    o[dst..dst + tw].copy_from_slice(&t.planes[k][src..src + tw]);
                }
                var_l[dst..dst + tw].copy_from_slice(&t.var_lum[src..src + tw]);
                var_c[dst..dst + tw].copy_from_slice(&t.var_chroma[src..src + tw]);
            }
        }
    }
    (out, var_l, var_c)
}

/// Masker 0..1 rond gevonden sterren: 1 binnen 1 FWHM, 0 vanaf 2 FWHM.
fn star_mask(lum: &[f32], w: usize, h: usize) -> (Vec<f32>, usize) {
    let opts = crate::stars::DetectOptions {
        threshold: 5.0,
        max_stars: 20_000,
        ..Default::default()
    };
    let stars = crate::stars::detect(lum, w, h, &opts);
    let mut m = vec![0f32; w * h];
    for s in &stars {
        let f = s.fwhm.clamp(1.0, 20.0);
        let rad = (2.0 * f).ceil() as isize;
        let (cx, cy) = (s.x.round() as isize, s.y.round() as isize);
        for y in (cy - rad).max(0)..=(cy + rad).min(h as isize - 1) {
            for x in (cx - rad).max(0)..=(cx + rad).min(w as isize - 1) {
                let d = ((x as f32 - s.x).powi(2) + (y as f32 - s.y).powi(2)).sqrt();
                let v = ((2.0 * f - d) / f).clamp(0.0, 1.0);
                let i = y as usize * w + x as usize;
                m[i] = m[i].max(v);
            }
        }
    }
    (m, stars.len())
}

/// Als [`denoise`], plus wat er gedaan is (ruismodel, σ, sterren).
pub fn denoise_with_report(img: &Image, o: &NlmOptions) -> (Image, NlmReport) {
    let (w, h, nc) = (img.width, img.height, img.channels);
    let n = w * h;
    let mut report = NlmReport {
        stabilisation: vec![Stabilisation::None; nc],
        sigma_luminance: 0.0,
        sigma_chrominance: vec![],
        protected_stars: 0,
    };
    let kl = o.luminance_strength.max(0.0);
    let kc = if nc > 1 {
        o.chrominance_strength.max(0.0)
    } else {
        0.0
    };
    let amount = o.amount.clamp(0.0, 1.0);
    if n == 0 || nc == 0 || amount == 0.0 || (kl == 0.0 && kc == 0.0) {
        return (img.clone(), report);
    }
    let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
    // 1. stabiliseren per kanaal
    let transforms: Vec<Transform> = (0..nc)
        .map(|c| {
            if !o.linear {
                return Transform::Identity;
            }
            let p = img.plane(c);
            match fit_noise_model(p, w, h) {
                Some(m) => {
                    report.stabilisation[c] = Stabilisation::GeneralizedAnscombe(m);
                    let (g, a) = (m.gain as f64, m.var0 as f64);
                    // geldig over het hele bereik: g·x + a ≥ kleine positieve variantie
                    let xmin = p
                        .iter()
                        .copied()
                        .filter(|v| v.is_finite())
                        .fold(f32::MAX, f32::min) as f64;
                    let floor = 0.05 * (a + g * xmin.max(0.0)).max(a + g * 0.01).max(1e-12);
                    let a_eff = a.max(floor - g * xmin);
                    Transform::Gat {
                        g,
                        c: 0.375 * g * g + a_eff,
                    }
                }
                None => {
                    let s = noise_sigma(p, w, h).max(1e-9);
                    report.stabilisation[c] = Stabilisation::ConstantNoise { sigma: s };
                    Transform::Scale(s as f64)
                }
            }
        })
        .collect();
    let mut t_planes: Vec<Vec<f32>> = (0..nc)
        .map(|c| {
            img.plane(c)
                .iter()
                .map(|&v| transforms[c].forward(clean(v)))
                .collect()
        })
        .collect();
    // 2. helderheid en kleurverschil, ter plekke (het laatste kleurverschil volgt uit de
    //    rest: Σ D = 0, dus dat vlak valt weg)
    let mut y = vec![0f32; n];
    for t in &t_planes {
        for (a, v) in y.iter_mut().zip(t) {
            *a += v / nc as f32;
        }
    }
    t_planes.truncate(nc - 1);
    for t in &mut t_planes {
        for (v, l) in t.iter_mut().zip(&y) {
            *v -= l;
        }
    }
    let mut planes = vec![y];
    planes.append(&mut t_planes);
    // 3. ruis per vlak
    let sigmas: Vec<f32> = planes
        .iter()
        .map(|p| noise_sigma(p, w, h).max(1e-9))
        .collect();
    report.sigma_luminance = sigmas[0];
    report.sigma_chrominance = sigmas[1..].to_vec();
    let filter = Filter {
        planes: &planes,
        w,
        h,
        rp: o.patch_radius.clamp(1, 3),
        rs: o.search_radius.clamp(1, 20),
        inv_var: sigmas.iter().map(|s| 1.0 / (s * s)).collect(),
        inv_kl2: if kl > 0.0 { 1.0 / (kl * kl) } else { 0.0 },
        inv_kc2: if kc > 0.0 { 1.0 / (kc * kc) } else { 0.0 },
    };
    let (filtered, var_l, var_c) = run_filter(&filter);
    drop(planes);
    // 4. terug naar kanalen en het oorspronkelijke domein
    let mask = (o.star_protection > 0.0).then(|| {
        let (m, count) = star_mask(&crate::stars::luminance(img), w, h);
        report.protected_stars = count;
        m
    });
    let protect = o.star_protection.clamp(0.0, 1.0);
    let mut out = img.clone();
    let inv_nc = 1.0 / nc as f32;
    for c in 0..nc {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for i in 0..n {
            let d = if nc == 1 {
                0.0
            } else if c + 1 < nc {
                filtered[c + 1][i]
            } else {
                -(1..nc).map(|k| filtered[k][i]).sum::<f32>()
            };
            let t = filtered[0][i] + d;
            // resterende variantie van T_c: helderheid draagt 1/n bij, kleurverschil 1 − 1/n
            let v = var_l[i] * inv_nc + var_c[i] * (1.0 - inv_nc);
            let x = transforms[c].inverse(t, if nc == 1 { var_l[i] } else { v });
            let orig = clean(src[i]);
            let mut a = amount;
            if let Some(m) = &mask {
                a *= 1.0 - protect * m[i];
            }
            let r = orig + a * (x - orig);
            dst[i] = if r.is_finite() {
                r.clamp(0.0, 1.0)
            } else {
                orig
            };
        }
    }
    (out, report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_neg_fast_equals_exp_neg() {
        let mut z = 0f32;
        while z < 90.0 {
            assert_eq!(exp_neg_fast(z).to_bits(), exp_neg(z).to_bits(), "z = {z}");
            z += 0.0007;
        }
        for z in [80.0f32, 80.000_01, 1e9, f32::INFINITY] {
            assert_eq!(exp_neg_fast(z).to_bits(), exp_neg(z).to_bits(), "z = {z}");
        }
    }
    use crate::stars::add_gaussian;
    use crate::stars::tests::gauss;

    fn rmse(a: &[f32], b: &[f32]) -> f32 {
        (a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
    }

    fn mean(a: &[f32]) -> f32 {
        a.iter().sum::<f32>() / a.len() as f32
    }

    fn sd(a: &[f32]) -> f32 {
        let m = mean(a);
        (a.iter().map(|v| (v - m).powi(2)).sum::<f32>() / a.len() as f32).sqrt()
    }

    fn mono(w: usize, h: usize, data: Vec<f32>) -> Image {
        Image {
            width: w,
            height: h,
            channels: 1,
            data,
        }
    }

    /// Gestructureerde scène: achtergrond, zwakke filamenten, scherpe rand, sterren.
    fn structured(w: usize, h: usize) -> Vec<f32> {
        let mut p: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let mut v = 0.1;
                // scherpe rand: rechthoek
                if (120.0..180.0).contains(&x) && (20.0..70.0).contains(&y) {
                    v += 0.05;
                }
                // zwakke filamenten (1,5 à 2 σ): gebogen lijnen, breedte ~1,5 px
                for (k, a) in [(0.0f32, 0.02f32), (25.0, 0.015)] {
                    let yc = 100.0 + k + 15.0 * (x / 30.0).sin();
                    v += a * (-(y - yc).powi(2) / 4.5).exp();
                }
                v
            })
            .collect();
        for (x, y, a) in [(30.5, 30.2, 0.4), (80.3, 50.7, 0.15), (160.0, 150.0, 0.05)] {
            add_gaussian(&mut p, w, h, x, y, a, 3.0);
        }
        p
    }

    /// Flux boven `bg` binnen straal `r` rond (x, y), en de waarde van het dichtstbijzijnde
    /// pixel boven `bg` (piek).
    fn photometry(p: &[f32], w: usize, x: f32, y: f32, r: f32, bg: f32) -> (f32, f32) {
        let mut flux = 0f32;
        let ri = r.ceil() as isize;
        let (cx, cy) = (x.round() as isize, y.round() as isize);
        for yy in cy - ri..=cy + ri {
            for xx in cx - ri..=cx + ri {
                if (xx as f32 - x).powi(2) + (yy as f32 - y).powi(2) <= r * r {
                    flux += p[yy as usize * w + xx as usize] - bg;
                }
            }
        }
        (flux, p[cy as usize * w + cx as usize] - bg)
    }

    #[test]
    fn flat_background_noise_drops_mean_kept() {
        let (w, h) = (128, 128);
        let sigma = 0.01;
        let noisy: Vec<f32> = (0..w * h).map(|i| 0.2 + sigma * gauss(i, 1)).collect();
        let img = mono(w, h, noisy.clone());
        let (d, rep) = denoise_with_report(&img, &NlmOptions::default());
        let factor = sd(&noisy) / sd(&d.data);
        let shift = (mean(&d.data) - mean(&noisy)).abs();
        println!(
            "vlak: σ̂ {} ruis /{factor:.2}, gemiddelde verschoven {shift:e}",
            rep.sigma_luminance
        );
        assert!((rep.sigma_luminance / sigma - 1.0).abs() < 0.1, "{rep:?}");
        assert!(factor >= 5.0, "ruis maar /{factor}");
        assert!(shift < 0.01 * sigma, "gemiddelde verschoven: {shift}");
        assert!(d
            .data
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        // lineair gevraagd, maar de ruis groeit niet met het signaal: terugval, en dat staat
        // in het verslag
        let lin = NlmOptions {
            linear: true,
            ..Default::default()
        };
        let (d2, rep2) = denoise_with_report(&img, &lin);
        assert!(
            matches!(rep2.stabilisation[0], Stabilisation::ConstantNoise { .. }),
            "{rep2:?}"
        );
        let shift2 = (mean(&d2.data) - mean(&noisy)).abs();
        let factor2 = sd(&noisy) / sd(&d2.data);
        println!("vlak lineair: ruis /{factor2:.2}, gemiddelde verschoven {shift2:e}");
        assert!(factor2 >= 5.0 && shift2 < 0.01 * sigma);
    }

    #[test]
    fn structured_scene_beats_noisy_and_mmt() {
        let (w, h) = (200, 180);
        let truth = structured(w, h);
        let noisy: Vec<f32> = truth
            .iter()
            .enumerate()
            .map(|(i, v)| v + 0.01 * gauss(i, 5))
            .collect();
        let img = mono(w, h, noisy.clone());
        let mm = crate::mmt::denoise(
            &img,
            &crate::mmt::default_luminance(),
            &crate::mmt::default_chrominance(),
            true,
        );
        let d = denoise(&img, &NlmOptions::default());
        // alleen de filamenten (rijen 85..145, weg van sterren en rand)
        let fil = |p: &[f32]| rmse(&p[85 * w..145 * w], &truth[85 * w..145 * w]);
        let (e_noisy, e_mmt, e_nlm) = (
            rmse(&noisy, &truth),
            rmse(&mm.data, &truth),
            rmse(&d.data, &truth),
        );
        println!(
            "RMSE ruis {e_noisy:.5} mmt {e_mmt:.5} nlm {e_nlm:.5}; filamenten {:.5} {:.5} {:.5}",
            fil(&noisy),
            fil(&mm.data),
            fil(&d.data)
        );
        assert!(e_nlm < 0.25 * e_noisy, "{e_noisy} -> {e_nlm}");
        assert!(
            e_nlm < 0.6 * e_mmt,
            "nlm {e_nlm} niet beter dan mmt {e_mmt}"
        );
        assert!(fil(&d.data) < 0.35 * fil(&noisy));
        assert!(fil(&d.data) < fil(&mm.data));
        // de scherpe rand blijft scherp: sprong over 3 px nog ≥ 95 % van 0,05
        let step = |p: &[f32]| {
            (30..60)
                .map(|y| p[y * w + 121] - p[y * w + 118])
                .sum::<f32>()
                / 30.0
        };
        println!("rand: waarheid {} nlm {}", step(&truth), step(&d.data));
        assert!(step(&d.data) > 0.95 * step(&truth));
    }

    #[test]
    fn stars_keep_peak_and_flux() {
        let (w, h) = (160, 120);
        let stars = [(40.3, 40.6, 0.4), (110.5, 50.2, 0.1), (70.7, 90.4, 0.03)];
        let mut truth = vec![0.1f32; w * h];
        for (x, y, a) in stars {
            add_gaussian(&mut truth, w, h, x, y, a, 3.0);
        }
        let noisy: Vec<f32> = truth
            .iter()
            .enumerate()
            .map(|(i, v)| v + 0.003 * gauss(i, 11))
            .collect();
        let img = mono(w, h, noisy.clone());
        for prot in [0.0, 1.0] {
            let o = NlmOptions {
                star_protection: prot,
                ..Default::default()
            };
            let (d, rep) = denoise_with_report(&img, &o);
            for (k, (x, y, a)) in stars.into_iter().enumerate() {
                let (ft, pt) = photometry(&truth, w, x, y, 6.0, 0.1);
                let (fnz, pnz) = photometry(&noisy, w, x, y, 6.0, 0.1);
                let (fd, pd) = photometry(&d.data, w, x, y, 6.0, 0.1);
                println!(
                    "bescherming {prot} ({} sterren), ster {a}: piek {pt:.4} ruis {pnz:.4} nlm {pd:.4}; \
                     flux {ft:.4} ruis {fnz:.4} nlm {fd:.4}",
                    rep.protected_stars
                );
                if k < 2 {
                    // heldere sterren: piek zoals de invoer (het filter vlakt niet af; de
                    // invoer zelf wijkt door de ruis tot 7 % af van de waarheid) en flux
                    // binnen 5 % van de waarheid
                    assert!((pd / pnz - 1.0).abs() < 0.02, "piek {a}: {pnz} -> {pd}");
                    assert!((pd / pt - 1.0).abs() < 0.08, "piek {a}: {pt} -> {pd}");
                    assert!((fd / ft - 1.0).abs() < 0.05, "flux {a}: {ft} -> {fd}");
                } else if prot > 0.0 {
                    // zwakke ster (10σ piek) beschermd: flux zoals de invoer
                    assert!((fd / fnz - 1.0).abs() < 0.02, "flux {a}: {fnz} -> {fd}");
                } else {
                    // onbeschermd: flux binnen 10 % van de waarheid (de invoer zelf zit er
                    // door de ruis 16 % naast)
                    assert!((fd / ft - 1.0).abs() < 0.10, "flux {a}: {ft} -> {fd}");
                }
            }
        }
    }

    #[test]
    fn linear_poisson_noise_is_stabilised() {
        let (w, h) = (200, 200);
        // var(x) = a + g·x: σ = 0,004 op de achtergrond (0,05), ≈ 0,0128 in de kern (0,45)
        let (g, a) = (3.66e-4f32, -2.3e-6f32);
        let mut truth: Vec<f32> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32 - 100.0, (i / w) as f32 - 100.0);
                0.05 + 0.4 * (-(x * x + y * y) / (2.0 * 35.0f32.powi(2))).exp()
            })
            .collect();
        for (x, y, amp) in [(40.0, 160.0, 0.3), (150.0, 60.0, 0.2), (95.0, 110.0, 0.2)] {
            add_gaussian(&mut truth, w, h, x, y, amp, 3.0);
        }
        let noisy: Vec<f32> = truth
            .iter()
            .enumerate()
            .map(|(i, v)| v + (a + g * v).sqrt() * gauss(i, 21))
            .collect();
        let img = mono(w, h, noisy.clone());
        // kern (zonder de ster op 95,110) en achtergrond (zonder sterren)
        let region = |inner: bool| -> Vec<usize> {
            (0..w * h)
                .filter(|&i| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    let r2 = (x - 100.0).powi(2) + (y - 100.0).powi(2);
                    let near = |sx: f32, sy: f32| (x - sx).powi(2) + (y - sy).powi(2) < 100.0;
                    if inner {
                        r2 < 625.0 && !near(95.0, 110.0)
                    } else {
                        r2 > 85.0f32.powi(2) && !near(40.0, 160.0) && !near(150.0, 60.0)
                    }
                })
                .collect()
        };
        let (core, bg) = (region(true), region(false));
        // (RMSE tegen de waarheid, gemiddelde verschuiving tegen de invoer: dat laatste
        // meet de bias van het filter zelf, zonder het toeval van de ruis)
        let err = |p: &[f32], r: &[usize]| {
            let e: Vec<f32> = r.iter().map(|&i| p[i] - truth[i]).collect();
            let s: Vec<f32> = r.iter().map(|&i| p[i] - noisy[i]).collect();
            (
                (e.iter().map(|v| v * v).sum::<f32>() / e.len() as f32).sqrt(),
                mean(&s),
            )
        };
        let (n_core, n_bg) = (err(&noisy, &core).0, err(&noisy, &bg).0);
        let mut core_gain = [0f32; 2];
        for linear in [false, true] {
            let o = NlmOptions {
                linear,
                ..Default::default()
            };
            let (d, rep) = denoise_with_report(&img, &o);
            let (e_core, b_core) = err(&d.data, &core);
            let (e_bg, b_bg) = err(&d.data, &bg);
            let (f_core, f_bg) = (n_core / e_core, n_bg / e_bg);
            core_gain[linear as usize] = f_core;
            println!(
                "lineair {linear}: {:?}; kern /{f_core:.2} (bias {b_core:+e}), \
                 achtergrond /{f_bg:.2} (bias {b_bg:+e})",
                rep.stabilisation
            );
            if linear {
                let Stabilisation::GeneralizedAnscombe(m) = rep.stabilisation[0] else {
                    panic!("geen ruismodel: {rep:?}");
                };
                assert!((m.gain / g - 1.0).abs() < 0.25, "{m:?}");
                // kern even goed ontruist als de achtergrond
                assert!(f_core >= 3.0 && f_core >= 0.75 * f_bg, "{f_core} {f_bg}");
                // zuiver: bias ≤ 2 % van de lokale σ (0,0128 resp. 0,004)
                assert!(b_core.abs() < 0.02 * 0.0128, "bias kern {b_core}");
                assert!(b_bg.abs() < 0.02 * 0.004, "bias achtergrond {b_bg}");
            }
        }
        // zonder stabilisatie blijft de heldere nevel bijna ongefilterd
        assert!(core_gain[1] > 3.0 * core_gain[0], "{core_gain:?}");
        // kleur: elk kanaal eigen model, helderheid + kleurverschil in het gestabiliseerde domein
        let scale = [1.0f32, 0.8, 0.6];
        let ct = Image::from_fn(w, h, 3, |x, y, c| truth[y * w + x] * scale[c]);
        let mut cn = ct.clone();
        for c in 0..3 {
            for (i, v) in cn.plane_mut(c).iter_mut().enumerate() {
                *v += (a + g * *v).max(1e-8).sqrt() * gauss(i, 60 + c as u64);
            }
        }
        let o = NlmOptions {
            linear: true,
            ..Default::default()
        };
        let (d, rep) = denoise_with_report(&cn, &o);
        for c in 0..3 {
            assert!(
                matches!(rep.stabilisation[c], Stabilisation::GeneralizedAnscombe(_)),
                "{rep:?}"
            );
            let sel = |p: &[f32], r: &[usize]| r.iter().map(|&i| p[i]).collect::<Vec<_>>();
            let (t, nz, dd) = (ct.plane(c), cn.plane(c), d.plane(c));
            let f_core =
                rmse(&sel(nz, &core), &sel(t, &core)) / rmse(&sel(dd, &core), &sel(t, &core));
            let f_bg = rmse(&sel(nz, &bg), &sel(t, &bg)) / rmse(&sel(dd, &bg), &sel(t, &bg));
            let bias = mean(&sel(dd, &core)) - mean(&sel(nz, &core));
            println!("kleur lineair kanaal {c}: kern /{f_core:.2} (bias {bias:+e}), achtergrond /{f_bg:.2}");
            assert!(f_core >= 3.0 && f_core >= 0.6 * f_bg, "{f_core} {f_bg}");
            assert!(bias.abs() < 0.02 * 0.0128, "{bias}");
        }
    }

    #[test]
    fn colour_noise_drops_more_and_star_keeps_colour() {
        let (w, h) = (128, 128);
        let bg = [0.1f32, 0.12, 0.15];
        let amp = [0.5f32, 0.3, 0.1];
        let mut truth = Image::new(w, h, 3);
        for c in 0..3 {
            let p = truth.plane_mut(c);
            p.fill(bg[c]);
            add_gaussian(p, w, h, 64.3, 63.6, amp[c], 3.0);
        }
        let mut img = truth.clone();
        for c in 0..3 {
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                *v += 0.005 * gauss(i, 30 + c as u64);
            }
        }
        let far: Vec<usize> = (0..w * h)
            .filter(|&i| ((i % w) as f32 - 64.0).powi(2) + ((i / w) as f32 - 64.0).powi(2) > 225.0)
            .collect();
        let lum_sd = |im: &Image| {
            sd(&far
                .iter()
                .map(|&i| (im.plane(0)[i] + im.plane(1)[i] + im.plane(2)[i]) / 3.0)
                .collect::<Vec<_>>())
        };
        let chroma_sd = |im: &Image| {
            sd(&far
                .iter()
                .map(|&i| im.plane(0)[i] - im.plane(2)[i])
                .collect::<Vec<_>>())
        };
        let ratio = |im: &Image| {
            photometry(im.plane(0), w, 64.3, 63.6, 6.0, bg[0]).0
                / photometry(im.plane(2), w, 64.3, 63.6, 6.0, bg[2]).0
        };
        for linear in [false, true] {
            let o = NlmOptions {
                linear,
                ..Default::default()
            };
            let (d, rep) = denoise_with_report(&img, &o);
            let lum_f = lum_sd(&img) / lum_sd(&d);
            let chroma_f = chroma_sd(&img) / chroma_sd(&d);
            println!(
                "kleur lineair {linear}: {:?}; helderheid /{lum_f:.2}, kleur /{chroma_f:.2}; \
                 R/B waarheid {:.3} ruis {:.3} nlm {:.3}",
                rep.stabilisation,
                ratio(&truth),
                ratio(&img),
                ratio(&d)
            );
            assert!(lum_f > 5.0, "{lum_f}");
            assert!(
                chroma_f > 1.2 * lum_f,
                "kleur /{chroma_f}, helderheid /{lum_f}"
            );
            assert!((ratio(&d) / ratio(&truth) - 1.0).abs() < 0.03);
            for c in 0..3 {
                let shift = mean(d.plane(c)) - mean(img.plane(c));
                assert!(shift.abs() < 1e-4, "kanaal {c}: {shift}");
            }
        }
    }

    #[test]
    fn zero_strength_or_amount_returns_input() {
        let (w, h) = (40, 30);
        let img = Image::from_fn(w, h, 3, |x, y, c| {
            0.2 + 0.01 * gauss(y * w + x, 50 + c as u64)
        });
        for o in [
            NlmOptions {
                amount: 0.0,
                ..Default::default()
            },
            NlmOptions {
                luminance_strength: 0.0,
                chrominance_strength: 0.0,
                linear: true,
                ..Default::default()
            },
        ] {
            assert_eq!(denoise(&img, &o), img);
        }
        let m = mono(w, h, img.plane(0).to_vec());
        let o = NlmOptions {
            luminance_strength: 0.0,
            ..Default::default()
        };
        assert_eq!(denoise(&m, &o), m);
        // klein en smal beeld (kleiner dan het zoekvenster): geen paniek, eindig, 0..1
        let tiny = mono(3, 2, vec![0.1, 0.5, 0.9, 0.2, 0.0, 1.0]);
        let d = denoise(&tiny, &NlmOptions::default());
        assert!(d
            .data
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }

    /// Snelheid op 20 MP (5472 × 3648 × 3), standaardinstellingen. Release:
    /// `cargo test --release -p nachtwacht-imaging nlm -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing_20mp() {
        let (w, h) = (5472, 3648);
        let mut img = Image::new(w, h, 3);
        for c in 0..3 {
            for (i, v) in img.plane_mut(c).iter_mut().enumerate() {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                *v = 0.1
                    + 0.05 * ((x / 300.0).sin() * (y / 200.0).cos()).abs()
                    + 0.01 * gauss(i, 40 + c as u64);
            }
        }
        for linear in [false, true] {
            let t = std::time::Instant::now();
            let o = NlmOptions {
                linear,
                ..Default::default()
            };
            let (d, rep) = denoise_with_report(&img, &o);
            println!(
                "20 MP, lineair {linear}: {:.1} s, {} threads, {:?}",
                t.elapsed().as_secs_f32(),
                crate::par::threads(),
                rep.stabilisation
            );
            assert!(d.data.iter().all(|v| v.is_finite()));
        }
        // piekgeheugen van het hele testproces (invoer + uitvoer + filter), alleen Linux
        if let Ok(st) = std::fs::read_to_string("/proc/self/status") {
            if let Some(l) = st.lines().find(|l| l.starts_with("VmHWM")) {
                println!("piekgeheugen: {l}");
            }
        }
    }
}
