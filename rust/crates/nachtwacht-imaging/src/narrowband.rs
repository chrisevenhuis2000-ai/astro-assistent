//! Smalband (Hα) en breedband (RGB) combineren.
//!
//! Werkwijze volgens Vicent Peris, tutorial *Narrowband and broadband combination*
//! (pixinsight.com, openbaar); eigen implementatie.
//!
//! 1. **Synthetisch rood.** Continuümkaart `C = B / N` (breedband-rood gedeeld door Hα),
//!    gladgestreken per structuur, dan `B' = N · C`. Zo krijgt het rood de sterkleuren
//!    en -helderheden van het breedbandbeeld maar de signaal-ruisverhouding van Hα.
//!    Gladstrijken met de multiscale median transform (drempel op de ruis), zodat sterren
//!    (hoge C) blijven en de ruizige C in de nevel glad wordt. Tegen delen door bijna nul
//!    krijgen beide eerst dezelfde achtergrond plus een sokkel.
//! 2. **Hα versterken met behoud van kleur.** `Ha(k)GB` (rood = k·Hα, op breedbandschaal)
//!    en `HaRGB` krijgen dezelfde stretch; de helderheid L* komt uit `Ha(k)GB`, de kleur
//!    (a*, b*) uit `HaRGB`. Lab-omrekening met lineaire RGB (gamma 1,0, sRGB-primairen,
//!    D65), zoals de tutorial vraagt.
//!
//! Voor de 6D met een dualbandfilter (bv. L-eXtreme): het rode kanaal van die opname is N,
//! het rode kanaal van een opname zonder filter is B.

use crate::image::Image;
use crate::mmt::{self, Layer};
use crate::stats;
use crate::stretch::{self, StfParams};

/// Achtergrond naar `pedestal` brengen: `v − mediaan + pedestal`.
fn rebase(p: &[f32], pedestal: f32) -> Vec<f32> {
    let med = stats::median(p);
    p.iter().map(|v| v - med + pedestal).collect()
}

fn smooth_ratio(c: &[f32], w: usize, h: usize) -> Vec<f32> {
    let layers: Vec<Layer> = [3.0, 3.0, 2.5, 2.0, 1.5]
        .iter()
        .map(|t| Layer {
            threshold: *t,
            amount: 1.0,
            bias: 0.0,
        })
        .collect();
    mmt::process_plane(c, w, h, &layers, None)
}

#[derive(Debug, Clone, Copy)]
pub struct SyntheticOptions {
    pub iterations: usize,
}

impl Default for SyntheticOptions {
    fn default() -> Self {
        Self { iterations: 2 }
    }
}

/// Synthetisch rood uit breedband `b` en smalband `n` (lineair, geregistreerd).
/// Geeft `B'` (achtergrond op 0) en de schaal van Hα naar breedband in de nevel.
pub fn synthetic_broadband(
    b: &[f32],
    n: &[f32],
    w: usize,
    h: usize,
    o: &SyntheticOptions,
) -> (Vec<f32>, f32) {
    let sb = stats::sigma_mad(b);
    let sn = stats::sigma_mad(n);
    // sokkel ruim boven de ruis, zodat C in de achtergrond rond 1 ligt
    let ped = 10.0 * sb.max(sn).max(1e-6);
    let bb = rebase(b, ped);
    let nn = rebase(n, ped);
    let mut cur = bb.clone();
    let mut c_smooth = vec![1.0; b.len()];
    for _ in 0..o.iterations.max(1) {
        let c: Vec<f32> = cur
            .iter()
            .zip(&nn)
            .map(|(x, y)| x / y.max(0.25 * ped))
            .collect();
        c_smooth = smooth_ratio(&c, w, h);
        cur = nn.iter().zip(&c_smooth).map(|(y, c)| y * c).collect();
    }
    // schaal: mediaan van C waar Hα duidelijk boven de achtergrond ligt
    let mut sig: Vec<f32> = nn
        .iter()
        .zip(&c_smooth)
        .filter(|(y, _)| **y > ped + 5.0 * sn)
        .map(|(_, c)| *c)
        .collect();
    let scale = if sig.len() > 50 {
        stats::median(&sig)
    } else {
        sig.clear();
        1.0
    };
    (cur.into_iter().map(|v| v - ped).collect(), scale)
}

// --- Lab met lineaire RGB (gamma 1,0) ---

const M: [[f32; 3]; 3] = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175],
    [0.019_333_9, 0.119_192, 0.950_304_1],
];
const WHITE: [f32; 3] = [0.950_47, 1.0, 1.088_83];

fn f_lab(t: f32) -> f32 {
    const D: f32 = 6.0 / 29.0;
    if t > D * D * D {
        t.cbrt()
    } else {
        t / (3.0 * D * D) + 4.0 / 29.0
    }
}

fn f_inv(t: f32) -> f32 {
    const D: f32 = 6.0 / 29.0;
    if t > D {
        t * t * t
    } else {
        3.0 * D * D * (t - 4.0 / 29.0)
    }
}

pub fn rgb_to_lab(rgb: [f32; 3]) -> [f32; 3] {
    let xyz: Vec<f32> = (0..3)
        .map(|i| (0..3).map(|j| M[i][j] * rgb[j]).sum::<f32>() / WHITE[i])
        .collect();
    let (fx, fy, fz) = (f_lab(xyz[0]), f_lab(xyz[1]), f_lab(xyz[2]));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

pub fn lab_to_rgb(lab: [f32; 3]) -> [f32; 3] {
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let xyz = [
        f_inv(fx) * WHITE[0],
        f_inv(fy) * WHITE[1],
        f_inv(fz) * WHITE[2],
    ];
    // inverse van M
    const MI: [[f32; 3]; 3] = [
        [3.240_454_2, -1.537_138_5, -0.498_531_4],
        [-0.969_266, 1.876_010_8, 0.041_556],
        [0.055_643_4, -0.204_025_9, 1.057_225_2],
    ];
    let mut out = [0.0; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (0..3).map(|j| MI[i][j] * xyz[j]).sum();
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct HaRgbOptions {
    pub synthetic: SyntheticOptions,
    /// Hα-versterking (1 = net zo sterk als in het breedband-rood).
    pub k: f32,
    /// Achtergrond na de stretch (gemeenschappelijke middentonen).
    pub target_bg: f32,
}

impl Default for HaRgbOptions {
    fn default() -> Self {
        Self {
            synthetic: SyntheticOptions::default(),
            k: 4.0,
            target_bg: 0.2,
        }
    }
}

pub struct HaRgbResult {
    /// Lineair, rood vervangen door het synthetische rood.
    pub harrgb: Image,
    /// Gestretcht eindresultaat.
    pub image: Image,
    pub scale: f32,
}

/// Hα + RGB. `rgb` en `ha` lineair, geregistreerd, zelfde grootte.
pub fn combine(rgb: &Image, ha: &[f32], o: &HaRgbOptions) -> Result<HaRgbResult, String> {
    if rgb.channels != 3 {
        return Err("Hα combineren vraagt een RGB-beeld".into());
    }
    if ha.len() != rgb.plane_len() {
        return Err("Hα en RGB zijn niet even groot (eerst registreren)".into());
    }
    let (w, h) = (rgb.width, rgb.height);
    let (bp, scale) = synthetic_broadband(rgb.plane(0), ha, w, h, &o.synthetic);
    // rood krijgt de achtergrond van het originele rood terug (de stretch heeft een
    // achtergrond met ruis nodig om zijn zwartpunt te vinden)
    let rmed = stats::median(rgb.plane(0));
    let mut harrgb = rgb.clone();
    for (d, v) in harrgb.plane_mut(0).iter_mut().zip(&bp) {
        *d = v + rmed;
    }
    let nmed = stats::median(ha);
    let mut hakgb = harrgb.clone();
    for (d, v) in hakgb.plane_mut(0).iter_mut().zip(ha) {
        *d = (v - nmed) * scale * o.k + rmed;
    }
    // dezelfde stretch voor beide; alleen terugschalen als k het bereik overschrijdt
    let hi = hakgb
        .data
        .iter()
        .chain(harrgb.data.iter())
        .fold(1f32, |a, b| a.max(*b));
    let norm = |im: &Image| {
        let mut x = im.clone();
        for v in &mut x.data {
            *v = (*v / hi).max(0.0);
        }
        x
    };
    let (mut a, mut b) = (norm(&harrgb), norm(&hakgb));
    let p: Vec<StfParams> = (0..3)
        .map(|c| stretch::auto_stf(a.plane(c), -2.8, o.target_bg))
        .collect();
    let lp = stretch::linked(&p);
    for c in 0..3 {
        stretch::apply_stf(a.plane_mut(c), lp);
        stretch::apply_stf(b.plane_mut(c), lp);
    }
    let mut out = Image::new(w, h, 3);
    for i in 0..rgb.plane_len() {
        let la = rgb_to_lab([
            a.data[i],
            a.data[a.plane_len() + i],
            a.data[2 * a.plane_len() + i],
        ]);
        let lb = rgb_to_lab([
            b.data[i],
            b.data[b.plane_len() + i],
            b.data[2 * b.plane_len() + i],
        ]);
        let rgb2 = lab_to_rgb([lb[0], la[1], la[2]]);
        for (c, v) in rgb2.iter().enumerate() {
            out.data[c * rgb.plane_len() + i] = v.clamp(0.0, 1.0);
        }
    }
    Ok(HaRgbResult {
        harrgb,
        image: out,
        scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    #[test]
    fn lab_roundtrip() {
        for rgb in [
            [0.2, 0.5, 0.8],
            [0.9, 0.1, 0.05],
            [0.001, 0.002, 0.0015],
            [1.0, 1.0, 1.0],
        ] {
            let back = lab_to_rgb(rgb_to_lab(rgb));
            for c in 0..3 {
                assert!((back[c] - rgb[c]).abs() < 1e-4, "{rgb:?} -> {back:?}");
            }
        }
        // wit heeft geen kleur
        let l = rgb_to_lab([0.5, 0.5, 0.5]);
        assert!(l[1].abs() < 0.05 && l[2].abs() < 0.05, "{l:?}");
    }

    /// B: sterren + zwakke nevel + veel ruis; N: sterren 10× verzwakt + sterke nevel + weinig ruis.
    /// (x, y, amplitude)
    type Stars = Vec<(f32, f32, f32)>;

    fn scene(n: usize) -> (Vec<f32>, Vec<f32>, Stars, Vec<f32>) {
        let mut b = vec![0f32; n * n];
        let mut na = vec![0f32; n * n];
        let mut neb = vec![0f32; n * n];
        for (i, v) in neb.iter_mut().enumerate() {
            let (x, y) = ((i % n) as f32, (i / n) as f32);
            let r2 = (x - n as f32 * 0.5).powi(2) + (y - n as f32 * 0.5).powi(2);
            *v = (-r2 / (2.0 * (n as f32 * 0.18).powi(2))).exp();
        }
        let stars: Vec<(f32, f32, f32)> = (0..25)
            .map(|k| {
                (
                    15.0 + ((k * 41) % (n - 30)) as f32,
                    15.0 + ((k * 67) % (n - 30)) as f32,
                    0.05 + 0.01 * (k % 7) as f32,
                )
            })
            .collect();
        for i in 0..n * n {
            b[i] = 0.1 + 0.01 * neb[i] + 0.004 * gauss(i, 1);
            na[i] = 0.02 + 0.05 * neb[i] + 0.0005 * gauss(i, 2);
        }
        for &(x, y, a) in &stars {
            add_gaussian(&mut b, n, n, x, y, a, 3.0);
            add_gaussian(&mut na, n, n, x, y, a * 0.1, 3.0);
        }
        (b, na, stars, neb)
    }

    #[test]
    fn synthetic_red_keeps_star_flux_and_gains_snr() {
        let n = 200;
        let (b, na, stars, neb) = scene(n);
        let (bp, scale) = synthetic_broadband(&b, &na, n, n, &SyntheticOptions::default());
        assert!(scale > 0.0);
        // sterhelderheid (piek boven de omgeving) ≈ breedband
        let mut ratios = vec![];
        for &(x, y, a) in &stars {
            let i = y.round() as usize * n + x.round() as usize;
            let around = (y.round() as usize + 8) * n + x.round() as usize;
            ratios.push((bp[i] - bp[around]) / a);
        }
        let r = stats::median(&ratios);
        assert!((r - 1.0).abs() < 0.2, "sterflux {r} (alle: {ratios:?})");
        // ruis in een vlak nevelstuk: veel lager dan in B
        let patch = |p: &[f32]| {
            let v: Vec<f32> = (0..20)
                .flat_map(|y| (0..20).map(move |x| (n / 2 + 25 + y) * n + n / 2 - 10 + x))
                .filter(|&i| neb[i] > 0.3)
                .map(|i| p[i])
                .collect();
            stats::sigma_mad(&v)
        };
        assert!(
            patch(&bp) < 0.4 * patch(&b),
            "{} vs {}",
            patch(&bp),
            patch(&b)
        );
    }

    #[test]
    fn combine_boosts_nebula_and_keeps_star_colour() {
        let n = 160;
        let (b, na, stars, _) = scene(n);
        let mut rgb = Image::new(n, n, 3);
        rgb.plane_mut(0).copy_from_slice(&b);
        for c in 1..3 {
            let mut p = vec![0f32; n * n];
            for (i, v) in p.iter_mut().enumerate() {
                *v = 0.1 + 0.003 * gauss(i, 10 + c as u64);
            }
            for &(x, y, a) in &stars {
                add_gaussian(&mut p, n, n, x, y, a, 3.0);
            }
            rgb.plane_mut(c).copy_from_slice(&p);
        }
        let o = HaRgbOptions::default();
        let r = combine(&rgb, &na, &o).unwrap();
        assert!(r.image.data.iter().all(|v| v.is_finite()));
        let pl = n * n;
        let centre = (n / 2) * n + n / 2 + 20;
        let corner = 5 * n + 5;
        // nevel roder dan de hoek
        let red = |i: usize| r.image.data[i] - r.image.data[pl + i];
        assert!(
            red(centre) > red(corner) + 0.02,
            "{} vs {}",
            red(centre),
            red(corner)
        );
        // sterren blijven neutraal (wit in, wit uit): a* en b* klein
        let (x, y, _) = stars[3];
        let i = y.round() as usize * n + x.round() as usize;
        let lab = rgb_to_lab([
            r.image.data[i],
            r.image.data[pl + i],
            r.image.data[2 * pl + i],
        ]);
        assert!(lab[1].abs() < 12.0 && lab[2].abs() < 12.0, "ster {lab:?}");
    }
}
