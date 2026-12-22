//! Wat er aan de hemel te zien is. Zonder [`SimSky`] tekent de simulator zijn eigen verzonnen
//! sterren ([`super::stars_in_cone`]); met een `SimSky` komen de sterren uit een echte
//! catalogus en staan er ook nevels en melkwegstelsels in beeld. De implementatie met de
//! sterrencatalogus en de hemelfoto's staat in `nachtwacht-solve` (die crate kent beide).

use std::sync::Arc;

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem;

use super::frame::project;
use super::SimStar;

/// Magnitude waar de helderheden van een [`Glow`] op genormaliseerd zijn: waarde 1 is een
/// oppervlaktehelderheid van magnitude 22 per boogseconde².
pub const GLOW_MAG: f64 = 22.0;

/// Een stukje hemel met zijn nevels: vierkant, in TAN-projectie, noorden boven, oosten links.
#[derive(Clone)]
pub struct Glow {
    /// Midden, J2000 in graden.
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Pixels per zijde.
    pub size: usize,
    pub deg_per_px: f64,
    /// Lineaire helderheid per kanaal (R, G, B), zie [`GLOW_MAG`]; rij 0 is het noorden.
    pub rgb: Vec<[f32; 3]>,
}

/// Bron van de hemel voor de simulatorcamera.
pub trait SimSky: Send + Sync {
    /// Sterren binnen `radius_deg` van een plek (J2000, graden), van helder naar zwak.
    fn stars(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Vec<SimStar>;
    /// Nevels rond een plek, minstens `radius_deg` ver; `None` als er niets te zien is.
    fn glow(&self, ra_deg: f64, dec_deg: f64, radius_deg: f64) -> Option<Arc<Glow>>;
}

/// Een gedeelde [`SimSky`] in de instellingen van de simulator.
#[derive(Clone)]
pub struct SkySource(pub Arc<dyn SimSky>);

impl std::fmt::Debug for SkySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SkySource")
    }
}

/// Een [`Glow`] zoals hij in het beeld ligt, klaar om te tekenen.
#[derive(Clone)]
pub(crate) struct GlowJob {
    glow: Arc<Glow>,
    /// Van uitvoerpixel naar pixel van de `Glow`: `u = m0·x + m1·y + m2`, `v = m3·x + m4·y + m5`.
    m: [f64; 6],
    /// Elektronen per pixel bij waarde 1, per kanaal.
    pub scale: [f32; 3],
}

impl std::fmt::Debug for GlowJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GlowJob({:?})", self.m)
    }
}

impl GlowJob {
    /// Leg `glow` in een beeld met het midden op (`c_ra`, `c_dec`) (JNow, graden) en draaiing
    /// `rot`. `to_out` rekent standaardcoördinaten (rechts, boven, in radialen) om naar
    /// uitvoerpixels. Over een beeldveld van een paar graden is dat op een fractie van een
    /// pixel een affiene afbeelding.
    pub fn place(
        glow: Arc<Glow>,
        (c_ra, c_dec, rot): (f64, f64, f64),
        t: DateTime<Utc>,
        to_out: impl Fn(f64, f64) -> (f64, f64),
        scale: [f32; 3],
    ) -> Option<GlowJob> {
        let half = glow.size as f64 / 2.0;
        // drie punten van de Glow: midden, een stuk naar het oosten en een stuk naar het noorden
        let d = half / 2.0;
        let at = |east_px: f64, north_px: f64| {
            let k = glow.deg_per_px;
            let (ra, dec) = nachtwacht_core::sky::deproject(
                glow.ra_deg,
                glow.dec_deg,
                east_px * k,
                north_px * k,
            );
            let a = ephem::apparent_place(ra, dec, t);
            project(c_ra, c_dec, rot, a.ra, a.dec).map(|(r, up)| to_out(r, up))
        };
        let (o, e, n) = (at(0.0, 0.0)?, at(d, 0.0)?, at(0.0, d)?);
        // uitvoer = o + a·(oost/d) + b·(noord/d); omkeren
        let (ax, ay) = ((e.0 - o.0) / d, (e.1 - o.1) / d);
        let (bx, by) = ((n.0 - o.0) / d, (n.1 - o.1) / d);
        let det = ax * by - bx * ay;
        if det.abs() < 1e-12 {
            return None;
        }
        let (ex, ey) = (by / det, -bx / det);
        let (nx, ny) = (-ay / det, ax / det);
        // oost loopt naar links (kleinere kolom), noord naar boven (kleinere rij)
        let mid = half - 0.5;
        let m = [
            -ex,
            -ey,
            mid + ex * o.0 + ey * o.1,
            -nx,
            -ny,
            mid + nx * o.0 + ny * o.1,
        ];
        Some(GlowJob { glow, m, scale })
    }

    /// Tel de nevels op bij één rij van het beeld (`y`); `channel(x)` is het kleurkanaal.
    pub fn add_row(&self, y: usize, row: &mut [f32], channel: impl Fn(usize) -> usize) {
        let g = &*self.glow;
        let n = g.size;
        let max = n as f64 - 1.001;
        let (mut u, mut v) = (
            self.m[1] * y as f64 + self.m[2],
            self.m[4] * y as f64 + self.m[5],
        );
        for (x, o) in row.iter_mut().enumerate() {
            if u >= 0.0 && v >= 0.0 && u < max && v < max {
                let (iu, iv) = (u as usize, v as usize);
                let (fu, fv) = ((u - iu as f64) as f32, (v - iv as f64) as f32);
                let c = channel(x);
                let i = iv * n + iu;
                let top = g.rgb[i][c] * (1.0 - fu) + g.rgb[i + 1][c] * fu;
                let bot = g.rgb[i + n][c] * (1.0 - fu) + g.rgb[i + n + 1][c] * fu;
                *o += (top * (1.0 - fv) + bot * fv) * self.scale[c];
            }
            u += self.m[0];
            v += self.m[3];
        }
    }
}
