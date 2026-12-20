//! Synthetische sterren en Bahtinov-patronen met bekende maten, voor de tests van
//! [`super::metrics`], [`super::bahtinov`] en de demo's. Niets hiervan gaat naar een echte
//! opname.

/// Een ster: Gauss (`r_out == 0`) of een donut (schijf met buitenstraal `r_out` en een gat van
/// `eps × r_out`, uitgesmeerd met `sigma`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthStar {
    pub x: f64,
    pub y: f64,
    pub flux: f64,
    pub sigma: f64,
    pub r_out: f64,
    pub eps: f64,
}

impl SynthStar {
    pub fn gauss(x: f64, y: f64, flux: f64, sigma: f64) -> Self {
        Self {
            x,
            y,
            flux,
            sigma,
            r_out: 0.0,
            eps: 0.0,
        }
    }

    pub fn donut(x: f64, y: f64, flux: f64, r_out: f64, eps: f64, sigma: f64) -> Self {
        Self {
            x,
            y,
            flux,
            sigma,
            r_out,
            eps,
        }
    }
}

/// Eenvoudige toevalsreeks (xorshift64*), vast zaad.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn gauss(&mut self) -> f64 {
        let u = self.f64().max(1e-12);
        let v = self.f64();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }
}

/// Normale verdelingsfunctie (Abramowitz & Stegun 7.1.26 voor erf, fout < 1,5·10⁻⁷).
pub fn phi(z: f64) -> f64 {
    let x = z / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-x * x).exp();
    0.5 * (1.0 + y.copysign(x))
}

fn add_star(buf: &mut [f64], w: usize, h: usize, s: &SynthStar) {
    let sig = s.sigma.max(0.2);
    let reach = if s.r_out > 0.0 {
        s.r_out + 5.0 * sig
    } else {
        6.0 * sig + 1.0
    };
    let (xa, xb) = (
        (s.x - reach).floor().max(0.0) as usize,
        ((s.x + reach).ceil() as usize).min(w.saturating_sub(1)),
    );
    let (ya, yb) = (
        (s.y - reach).floor().max(0.0) as usize,
        ((s.y + reach).ceil() as usize).min(h.saturating_sub(1)),
    );
    if xa > xb || ya > yb {
        return;
    }
    let mut local = vec![0f64; (xb - xa + 1) * (yb - ya + 1)];
    let lw = xb - xa + 1;
    const SUB: usize = 4;
    for yy in ya..=yb {
        for xx in xa..=xb {
            let mut v = 0.0;
            for sj in 0..SUB {
                for si in 0..SUB {
                    let px = xx as f64 - 0.5 + (si as f64 + 0.5) / SUB as f64;
                    let py = yy as f64 - 0.5 + (sj as f64 + 0.5) / SUB as f64;
                    let r = (px - s.x).hypot(py - s.y);
                    v += if s.r_out > 0.0 {
                        phi((s.r_out - r) / sig) - phi((s.eps * s.r_out - r) / sig)
                    } else {
                        (-r * r / (2.0 * sig * sig)).exp()
                    };
                }
            }
            local[(yy - ya) * lw + xx - xa] = v;
        }
    }
    let sum: f64 = local.iter().sum();
    if sum <= 0.0 {
        return;
    }
    let k = s.flux / sum;
    for yy in ya..=yb {
        for xx in xa..=xb {
            buf[yy * w + xx] += local[(yy - ya) * lw + xx - xa] * k;
        }
    }
}

/// Teken sterren op een achtergrond met Gaussische ruis (σ = `noise`). Waarden als f32.
pub fn render(
    w: usize,
    h: usize,
    stars: &[SynthStar],
    background: f64,
    noise: f64,
    seed: u64,
) -> Vec<f32> {
    let mut buf = vec![background; w * h];
    for s in stars {
        add_star(&mut buf, w, h, s);
    }
    let mut rng = Rng::new(seed);
    buf.iter()
        .map(|v| (v + noise * rng.gauss()) as f32)
        .collect()
}

/// Een Bahtinov-lijn: richting (graden, 0..180, beeldassen met y omlaag), loodrechte afstand
/// tot het midden van de ster langs de normaal (−sin φ, cos φ), helderheid en breedte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SynthLine {
    pub angle_deg: f64,
    pub offset: f64,
    pub amplitude: f64,
    pub width: f64,
    /// Lengte van elke helft (px); de helderheid zakt exponentieel met deze schaal.
    pub length: f64,
}

/// Een Bahtinov-patroon rond (cx, cy): een ster (Gauss, `sigma`) plus drie lijnen. `phi0` is de
/// richting van de middelste lijn, `half_angle` de hoek tussen elke buitenste lijn en de
/// middelste, `error_px` de verschuiving van de middelste lijn ten opzichte van het kruispunt
/// van de buitenste (langs de normaal van de middelste lijn). De buitenste lijnen gaan door
/// `crossing` (relatief tot het midden van de ster).
#[allow(clippy::too_many_arguments)]
pub fn bahtinov_lines(
    phi0: f64,
    half_angle: f64,
    error_px: f64,
    crossing: (f64, f64),
    amplitude: f64,
    width: f64,
    length: f64,
) -> [SynthLine; 3] {
    let line_through = |ang: f64, p: (f64, f64), off: f64| {
        let ang = ang.rem_euclid(180.0);
        let a = ang.to_radians();
        let n = (-a.sin(), a.cos());
        SynthLine {
            angle_deg: ang,
            offset: n.0 * p.0 + n.1 * p.1 + off,
            amplitude,
            width,
            length,
        }
    };
    [
        line_through(phi0 - half_angle, crossing, 0.0),
        line_through(phi0, crossing, error_px),
        line_through(phi0 + half_angle, crossing, 0.0),
    ]
}

/// Teken lijnen (rond (cx, cy)) erbij.
pub fn add_lines(buf: &mut [f32], w: usize, h: usize, cx: f64, cy: f64, lines: &[SynthLine]) {
    for l in lines {
        let a = l.angle_deg.to_radians();
        let (dx, dy) = (a.cos(), a.sin());
        let (nx, ny) = (-dy, dx);
        for y in 0..h {
            for x in 0..w {
                let (px, py) = (x as f64 - cx, y as f64 - cy);
                let d = nx * px + ny * py - l.offset;
                if d.abs() > 4.0 * l.width {
                    continue;
                }
                let t = (dx * px + dy * py).abs();
                if t > 3.0 * l.length {
                    continue;
                }
                let v = l.amplitude
                    * (-d * d / (2.0 * l.width * l.width)).exp()
                    * (-t / l.length).exp();
                buf[y * w + x] += v as f32;
            }
        }
    }
}
