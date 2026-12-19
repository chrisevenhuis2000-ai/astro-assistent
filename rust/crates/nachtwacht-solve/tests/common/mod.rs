//! Synthetische sterrenvelden voor de tests: catalogussterren door een bekende WCS naar
//! pixels, met ruis, ontbrekende en valse sterren.
#![allow(dead_code)]

use nachtwacht_solve::{ImageStar, StarCatalog, StarField, Wcs};

/// Kleine deterministische toevalsgenerator.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn f(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn gauss(&mut self) -> f64 {
        let u = 1.0 - self.f();
        let v = self.f();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FieldSpec {
    pub ra: f64,
    pub dec: f64,
    pub width: usize,
    pub height: usize,
    pub scale: f64,
    pub rotation: f64,
    pub mirrored: bool,
    /// Zwakste magnitude die het beeld ziet.
    pub mag_limit: f64,
    /// Kans dat een ster ontbreekt.
    pub missing: f64,
    /// Aantal valse sterren (hete pixels e.d.), verspreid over het hele beeld.
    pub false_stars: usize,
    /// Ruis op de positie (σ, pixels).
    pub noise_px: f64,
    /// Radiale vervorming: verschuiving in de hoeken in pixels (tonvormig als negatief).
    pub distortion_px: f64,
    /// Sterren helderder dan dit zijn verzadigd en ontbreken (0 = geen).
    pub saturate_mag: f64,
}

impl FieldSpec {
    /// Canon 6D op 731 mm, Bayer-superpixels (2736 × 1824 op 3,69″/px; in volle pixels
    /// 5472 × 3648 op 1,85″/px).
    pub fn canon_6d(ra: f64, dec: f64) -> Self {
        Self {
            ra,
            dec,
            width: 5472,
            height: 3648,
            scale: 1.845,
            rotation: 0.0,
            mirrored: false,
            mag_limit: 12.5,
            missing: 0.0,
            false_stars: 0,
            noise_px: 0.3,
            distortion_px: 0.0,
            saturate_mag: 0.0,
        }
    }

    pub fn wcs(&self) -> Wcs {
        let s = self.scale / 3600.0;
        let (sn, cs) = self.rotation.to_radians().sin_cos();
        let m = if self.mirrored { -1.0 } else { 1.0 };
        Wcs {
            crval: (self.ra, self.dec),
            crpix: (
                (self.width as f64 - 1.0) / 2.0,
                (self.height as f64 - 1.0) / 2.0,
            ),
            cd: [[-cs * s * m, -sn * s], [sn * s * m, -cs * s]],
        }
    }
}

/// Het sterveld en de ware WCS.
pub fn make_field(cat: &dyn StarCatalog, spec: &FieldSpec, seed: u64) -> (StarField, Wcs) {
    let mut rng = Rng(seed);
    let wcs = spec.wcs();
    let half_diag = 0.5 * (spec.width as f64).hypot(spec.height as f64) * spec.scale / 3600.0;
    let stars = cat
        .stars_in_cone(spec.ra, spec.dec, half_diag * 1.05, spec.mag_limit)
        .unwrap();
    let (cx, cy) = (
        (spec.width as f64 - 1.0) / 2.0,
        (spec.height as f64 - 1.0) / 2.0,
    );
    let rmax = cx.hypot(cy);
    let mut out = Vec::new();
    for s in &stars {
        let Some((x, y)) = wcs.sky_to_pixel(s.ra_deg, s.dec_deg) else {
            continue;
        };
        // radiale vervorming ∝ r³
        let (dx, dy) = (x - cx, y - cy);
        let r = dx.hypot(dy) / rmax;
        let k = 1.0 + spec.distortion_px / rmax * r * r;
        let (x, y) = (cx + dx * k, cy + dy * k);
        if x < 2.0 || y < 2.0 || x > spec.width as f64 - 3.0 || y > spec.height as f64 - 3.0 {
            continue;
        }
        if rng.f() < spec.missing {
            continue;
        }
        if spec.saturate_mag > 0.0 && (s.mag as f64) < spec.saturate_mag {
            continue;
        }
        let flux = 10f64.powf(-0.4 * s.mag as f64) * (1.0 + 0.15 * rng.gauss()).max(0.2);
        out.push(ImageStar {
            x: x + spec.noise_px * rng.gauss(),
            y: y + spec.noise_px * rng.gauss(),
            flux,
        });
    }
    // valse sterren met helderheden zoals echte sterren
    let fl: Vec<f64> = out.iter().map(|s| s.flux).collect();
    for _ in 0..spec.false_stars {
        let flux = if fl.is_empty() {
            1.0
        } else {
            fl[(rng.f() * fl.len() as f64) as usize]
        };
        out.push(ImageStar {
            x: rng.f() * (spec.width as f64 - 1.0),
            y: rng.f() * (spec.height as f64 - 1.0),
            flux,
        });
    }
    (
        StarField {
            stars: out,
            width: spec.width,
            height: spec.height,
        },
        wcs,
    )
}

/// Grootste afwijking (boogseconden) tussen twee WCS'en over het beeld.
pub fn max_error_arcsec(a: &Wcs, b: &Wcs, w: usize, h: usize) -> f64 {
    let mut worst: f64 = 0.0;
    for &(x, y) in &[
        (0.0, 0.0),
        (w as f64 - 1.0, 0.0),
        (0.0, h as f64 - 1.0),
        (w as f64 - 1.0, h as f64 - 1.0),
        (w as f64 / 2.0, h as f64 / 2.0),
    ] {
        let (r1, d1) = a.pixel_to_sky(x, y);
        let (r2, d2) = b.pixel_to_sky(x, y);
        worst = worst.max(nachtwacht_solve::coords::separation_deg(r1, d1, r2, d2) * 3600.0);
    }
    worst
}
