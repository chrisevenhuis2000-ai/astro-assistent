//! Rekenwerk voor de kadreerhulp: het beeldveld van de camera aan de hemel, mozaïekpanelen,
//! slepen en draaien, en het advies hoe ver de camera gedraaid moet worden. Geen venster;
//! alles in graden, J2000.
//!
//! Hoeken: de camerahoek is, net als [`crate::Solution::rotation_deg`], de positiehoek van
//! "boven" in het beeld, van noord via oost. Een kader op θ en op θ + 180° dekt hetzelfde stuk
//! hemel (alleen ondersteboven).

use crate::wcs::{radec, unit, Tangent};

/// Richting op de hemel met positiehoek `pa` (graden) in het raakvlak: (oost, noord).
fn dir(pa_deg: f64) -> (f64, f64) {
    let a = pa_deg.to_radians();
    (a.sin(), a.cos())
}

/// Een kader: midden, camerahoek, veldgrootte en eventueel een mozaïek.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    /// Midden (J2000, graden).
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Positiehoek van "boven" in het beeld (graden, 0..360).
    pub rotation_deg: f64,
    /// Veld van één opname (breedte, hoogte) in graden.
    pub fov_deg: (f64, f64),
    /// Mozaïek: kolommen × rijen (1 × 1 = één opname).
    pub cols: u32,
    pub rows: u32,
    /// Overlap tussen panelen (0..0,9).
    pub overlap: f64,
}

impl Framing {
    pub fn single(ra_deg: f64, dec_deg: f64, rotation_deg: f64, fov_deg: (f64, f64)) -> Self {
        Self {
            ra_deg,
            dec_deg,
            rotation_deg,
            fov_deg,
            cols: 1,
            rows: 1,
            overlap: 0.2,
        }
    }

    fn tangent(&self) -> Tangent {
        Tangent::new(self.ra_deg, self.dec_deg)
    }

    /// Eenheden in het raakvlak (graden) langs "rechts" en "boven" in het beeld (niet
    /// gespiegeld: met noord boven staat oost links).
    fn axes(&self) -> ((f64, f64), (f64, f64)) {
        let up = dir(self.rotation_deg);
        let right = dir(self.rotation_deg - 90.0);
        (right, up)
    }

    /// Stap tussen panelen (graden) langs rechts en boven.
    fn step(&self) -> (f64, f64) {
        let k = 1.0 - self.overlap.clamp(0.0, 0.9);
        (self.fov_deg.0 * k, self.fov_deg.1 * k)
    }

    /// Hemelpositie van een punt (rechts, boven) in graden in het raakvlak rond het midden.
    pub fn at(&self, right: f64, up: f64) -> (f64, f64) {
        let ((rx, ry), (ux, uy)) = self.axes();
        let xi = right * rx + up * ux;
        let eta = right * ry + up * uy;
        self.tangent().deproject(xi, eta)
    }

    /// Middens van de panelen (J2000), rij voor rij van boven naar beneden, elke rij van links
    /// naar rechts (zoals je het beeld ziet). Eén paneel: het midden zelf.
    pub fn panel_centres(&self) -> Vec<(f64, f64)> {
        let (sx, sy) = self.step();
        let (c, r) = (self.cols.max(1), self.rows.max(1));
        let mut out = Vec::with_capacity((c * r) as usize);
        for j in 0..r {
            for i in 0..c {
                let dx = (i as f64 - (c as f64 - 1.0) / 2.0) * sx;
                let dy = ((r as f64 - 1.0) / 2.0 - j as f64) * sy;
                out.push(self.at(dx, dy));
            }
        }
        out
    }

    /// Hoeken van een paneel met dit midden (linksboven, rechtsboven, rechtsonder,
    /// linksonder), J2000.
    pub fn panel_corners(&self, centre: (f64, f64)) -> [(f64, f64); 4] {
        let p = Framing {
            ra_deg: centre.0,
            dec_deg: centre.1,
            cols: 1,
            rows: 1,
            ..*self
        };
        let (w, h) = (self.fov_deg.0 / 2.0, self.fov_deg.1 / 2.0);
        [p.at(-w, h), p.at(w, h), p.at(w, -h), p.at(-w, -h)]
    }

    /// Totale grootte van het mozaïek (graden).
    pub fn total_size(&self) -> (f64, f64) {
        let (sx, sy) = self.step();
        let (c, r) = (self.cols.max(1) as f64, self.rows.max(1) as f64);
        (
            self.fov_deg.0 + (c - 1.0) * sx,
            self.fov_deg.1 + (r - 1.0) * sy,
        )
    }

    /// Ligt een hemelpositie binnen het hele mozaïek?
    pub fn contains(&self, ra_deg: f64, dec_deg: f64) -> bool {
        let Some((xi, eta)) = self.tangent().project(ra_deg, dec_deg) else {
            return false;
        };
        let ((rx, ry), (ux, uy)) = self.axes();
        let right = xi * rx + eta * ry;
        let up = xi * ux + eta * uy;
        let (w, h) = self.total_size();
        right.abs() <= w / 2.0 && up.abs() <= h / 2.0
    }
}

/// Een kaartbeeld rond een middelpunt met noord boven en oost links (zoals de hemel aan het
/// oog), in schermpixels. Stereografisch: vormen blijven ook aan de rand goed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub ra_deg: f64,
    pub dec_deg: f64,
    /// Pixels per graad in het midden.
    pub px_per_deg: f64,
    /// Kaartbeeld in spiegelbeeld (oost rechts), zoals sommige zoekkaarten.
    pub flipped: bool,
}

impl View {
    pub fn new(ra_deg: f64, dec_deg: f64, px_per_deg: f64) -> Self {
        Self {
            ra_deg,
            dec_deg,
            px_per_deg,
            flipped: false,
        }
    }

    fn tangent(&self) -> Tangent {
        Tangent::new(self.ra_deg, self.dec_deg)
    }

    fn k(&self) -> f64 {
        // stereografisch: 2 tan(θ/2); in het midden 1 rad = 1 rad
        self.px_per_deg * 180.0 / std::f64::consts::PI
    }

    /// Hemel → scherm (pixels ten opzichte van het midden; x rechts, y omlaag). `None` voor
    /// het tegenpunt.
    pub fn to_screen(&self, ra_deg: f64, dec_deg: f64) -> Option<(f64, f64)> {
        let (x, y) = self.tangent().stereo_vec(unit(ra_deg, dec_deg))?;
        let sx = if self.flipped { x } else { -x };
        Some((sx * self.k(), -y * self.k()))
    }

    /// Scherm → hemel.
    pub fn to_sky(&self, sx: f64, sy: f64) -> (f64, f64) {
        let x = if self.flipped { sx } else { -sx } / self.k();
        let y = -sy / self.k();
        radec(self.tangent().stereo_inverse(x, y))
    }

    /// Positiehoek (graden) van een richting op het scherm, gemeten in het midden.
    pub fn screen_angle_to_pa(&self, dx: f64, dy: f64) -> f64 {
        let east = if self.flipped { dx } else { -dx };
        let north = -dy;
        east.atan2(north).to_degrees().rem_euclid(360.0)
    }

    /// Richting op het scherm (eenheidsvector) van positiehoek `pa` op deze hemelpositie.
    /// Zo staat een kader ook ver van het kaartmidden goed gedraaid.
    pub fn pa_to_screen(&self, ra_deg: f64, dec_deg: f64, pa_deg: f64) -> (f64, f64) {
        let t = Tangent::new(ra_deg, dec_deg);
        let (e, n) = dir(pa_deg);
        let step = 0.01;
        let p = t.deproject(e * step, n * step);
        match (self.to_screen(ra_deg, dec_deg), self.to_screen(p.0, p.1)) {
            (Some(a), Some(b)) => {
                let (dx, dy) = (b.0 - a.0, b.1 - a.1);
                let l = dx.hypot(dy).max(1e-12);
                (dx / l, dy / l)
            }
            _ => (0.0, -1.0),
        }
    }

    /// Het kaartmidden verschuiven alsof de hemel met de muis `(dx, dy)` pixels versleept
    /// wordt (de hemel gaat mee met de muis).
    pub fn panned(&self, dx: f64, dy: f64) -> View {
        let (ra, dec) = self.to_sky(-dx, -dy);
        View {
            ra_deg: ra,
            dec_deg: dec,
            ..*self
        }
    }
}

/// Een kader slepen: het midden verplaatst zich met de muis (`dx`, `dy` schermpixels).
pub fn drag_frame(view: &View, frame: &Framing, dx: f64, dy: f64) -> Framing {
    let Some((x, y)) = view.to_screen(frame.ra_deg, frame.dec_deg) else {
        return *frame;
    };
    let (ra, dec) = view.to_sky(x + dx, y + dy);
    Framing {
        ra_deg: ra,
        dec_deg: dec,
        ..*frame
    }
}

/// Een kader draaien door aan een hoek te trekken: de nieuwe camerahoek is de oude plus de
/// draaiing van de muis om het midden (schermpunten ten opzichte van het kaartmidden).
pub fn rotate_frame(view: &View, frame: &Framing, from: (f64, f64), to: (f64, f64)) -> Framing {
    let Some(c) = view.to_screen(frame.ra_deg, frame.dec_deg) else {
        return *frame;
    };
    let a0 = view.screen_angle_to_pa(from.0 - c.0, from.1 - c.1);
    let a1 = view.screen_angle_to_pa(to.0 - c.0, to.1 - c.1);
    Framing {
        rotation_deg: (frame.rotation_deg + (a1 - a0)).rem_euclid(360.0),
        ..*frame
    }
}

/// Hoeveel (graden, −90..90) de camera moet draaien van de gemeten hoek naar de gewenste.
/// Een kader op θ + 180° is hetzelfde kader, dus nooit meer dan 90°. Positief: de
/// positiehoek neemt toe (het kader draait op de kaart tegen de klok in, van noord naar oost).
pub fn rotation_advice(desired_deg: f64, solved_deg: f64) -> f64 {
    (desired_deg - solved_deg + 90.0).rem_euclid(180.0) - 90.0
}

/// Hoek met de wijzers mee teruggebracht tot 0..360.
pub fn norm360(a: f64) -> f64 {
    a.rem_euclid(360.0)
}

/// Netlijnen voor RA en Dec: een "mooie" stap in graden bij dit kaartbereik (graden over de
/// breedte).
pub fn grid_step_deg(span_deg: f64) -> f64 {
    let target = span_deg / 6.0;
    const STEPS: [f64; 12] = [
        1.0 / 60.0,
        2.0 / 60.0,
        5.0 / 60.0,
        10.0 / 60.0,
        0.25,
        0.5,
        1.0,
        2.0,
        5.0,
        10.0,
        15.0,
        30.0,
    ];
    STEPS.iter().copied().find(|s| *s >= target).unwrap_or(30.0)
}

/// Positiehoek-ellipsen voor bekende grote stelsels (OpenNGC in Nightgazer heeft geen
/// positiehoek). Waarden uit de standaardliteratuur (RC3), afgerond.
pub fn known_position_angle(name: &str) -> Option<f64> {
    Some(match name {
        "M31" => 35.0,
        "M32" => 170.0,
        "M110" => 170.0,
        "M33" => 23.0,
        "M81" => 157.0,
        "M82" => 65.0,
        "M101" => 39.0,
        "M104" => 89.0,
        "M51" => 163.0,
        "M63" => 104.0,
        "M64" => 115.0,
        "M106" => 150.0,
        "NGC253" | "NGC 253" | "C65" => 52.0,
        "NGC891" | "NGC 891" | "C23" => 22.0,
        "NGC4565" | "NGC 4565" | "C38" => 136.0,
        "NGC7331" | "NGC 7331" | "C30" => 171.0,
        _ => return None,
    })
}

/// Hulp voor tests en de kaart: vector naar (RA, Dec).
pub fn unit_radec(v: [f64; 3]) -> (f64, f64) {
    radec(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coords::{position_angle_deg, separation_deg};

    const FOV: (f64, f64) = (2.80, 1.87);

    #[test]
    fn single_panel_is_the_centre_and_corners_are_half_a_field_away() {
        let f = Framing::single(10.68, 41.27, 0.0, FOV);
        let c = f.panel_centres();
        assert_eq!(c.len(), 1);
        assert!(separation_deg(c[0].0, c[0].1, 10.68, 41.27) < 1e-9);
        let k = f.panel_corners(c[0]);
        let half_diag = (FOV.0 / 2.0).hypot(FOV.1 / 2.0);
        for p in k {
            let d = separation_deg(p.0, p.1, 10.68, 41.27);
            assert!((d - half_diag).abs() < 0.01, "{d}");
        }
        // noord boven, oost links: linksboven ligt ten oosten en ten noorden van het midden
        let (lb, rb) = (k[0], k[1]);
        assert!(lb.1 > 41.27 && lb.0 > 10.68 && rb.0 < 10.68);
    }

    #[test]
    fn mosaic_2x2_panels_step_by_field_minus_overlap() {
        let f = Framing {
            cols: 2,
            rows: 2,
            overlap: 0.2,
            ..Framing::single(83.82, -5.39, 0.0, FOV)
        };
        let c = f.panel_centres();
        assert_eq!(c.len(), 4);
        // naburige panelen: 0,8 veld uit elkaar; diagonaal: beide
        let d01 = separation_deg(c[0].0, c[0].1, c[1].0, c[1].1);
        let d02 = separation_deg(c[0].0, c[0].1, c[2].0, c[2].1);
        assert!((d01 - 0.8 * FOV.0).abs() < 0.005, "{d01}");
        assert!((d02 - 0.8 * FOV.1).abs() < 0.005, "{d02}");
        // rij 0 boven (noord), kolom 0 links (oost)
        assert!(c[0].1 > c[2].1 && c[0].0 > c[1].0);
        // symmetrisch rond het midden
        let mid = crate::wcs::radec({
            let s: Vec<[f64; 3]> = c.iter().map(|p| unit(p.0, p.1)).collect();
            [
                s.iter().map(|v| v[0]).sum(),
                s.iter().map(|v| v[1]).sum(),
                s.iter().map(|v| v[2]).sum(),
            ]
        });
        assert!(separation_deg(mid.0, mid.1, 83.82, -5.39) * 3600.0 < 1.0);
        let (tw, th) = f.total_size();
        assert!((tw - 1.8 * FOV.0).abs() < 1e-9 && (th - 1.8 * FOV.1).abs() < 1e-9);
        // 3 × 1 met 10 % overlap, 90° gedraaid: panelen langs de declinatie
        let g = Framing {
            cols: 3,
            rows: 1,
            overlap: 0.1,
            rotation_deg: 90.0,
            ..f
        };
        let c = g.panel_centres();
        assert_eq!(c.len(), 3);
        // boven = oost, dus rechts = noord: van zuid naar noord
        assert!(c[0].1 < c[1].1 && c[1].1 < c[2].1);
        assert!((c[0].0 - c[2].0).abs() < 0.01);
    }

    #[test]
    fn rotated_frame_has_up_at_the_position_angle() {
        for rot in [0.0, 30.0, 135.0, 270.0] {
            let f = Framing::single(150.0, 30.0, rot, FOV);
            let up = f.at(0.0, 0.5);
            let pa = position_angle_deg(150.0, 30.0, up.0, up.1);
            let d = (pa - rot + 540.0).rem_euclid(360.0) - 180.0;
            assert!(d.abs() < 0.01, "{rot}: {pa}");
            assert!(f.contains(150.0, 30.0));
            assert!(f.contains(up.0, up.1));
            assert!(!f.contains(150.0, 33.0));
        }
    }

    #[test]
    fn view_round_trip_and_orientation() {
        let v = View::new(83.82, -5.39, 200.0);
        let (x, y) = v.to_screen(83.82, -5.39).unwrap();
        assert!(x.abs() < 1e-9 && y.abs() < 1e-9);
        // noord omhoog (y kleiner), oost links (x kleiner)
        let n = v.to_screen(83.82, -4.39).unwrap();
        let e = v.to_screen(84.82, -5.39).unwrap();
        assert!(n.1 < -150.0 && n.0.abs() < 1.0, "{n:?}");
        assert!(e.0 < -150.0, "{e:?}");
        for (sx, sy) in [(13.0, -40.0), (-300.0, 250.0)] {
            let (ra, dec) = v.to_sky(sx, sy);
            let (bx, by) = v.to_screen(ra, dec).unwrap();
            assert!((bx - sx).abs() < 1e-6 && (by - sy).abs() < 1e-6);
        }
        assert!((v.screen_angle_to_pa(-1.0, 0.0) - 90.0).abs() < 1e-9);
        assert!((v.screen_angle_to_pa(0.0, -1.0)).abs() < 1e-9);
    }

    #[test]
    fn drag_moves_the_frame_with_the_mouse_across_ra_zero() {
        // vlak bij RA 0: naar het westen (rechts) slepen gaat door 0 heen naar 359,…
        let v = View::new(0.3, 20.0, 100.0);
        let f = Framing::single(0.2, 20.0, 10.0, FOV);
        let g = drag_frame(&v, &f, 100.0, 0.0);
        assert!(g.ra_deg > 359.0 && g.ra_deg < 360.0, "{}", g.ra_deg);
        assert!((g.dec_deg - 20.0).abs() < 0.05, "{}", g.dec_deg);
        assert_eq!(g.rotation_deg, f.rotation_deg);
        let back = drag_frame(&v, &g, -100.0, 0.0);
        assert!(separation_deg(back.ra_deg, back.dec_deg, 0.2, 20.0) * 3600.0 < 0.01);
        // de kaart pannen: de hemel gaat mee met de muis
        let p = v.panned(0.0, 100.0);
        assert!((p.dec_deg - 21.0).abs() < 0.01, "{}", p.dec_deg);
    }

    #[test]
    fn drag_over_the_pole_stays_valid() {
        let v = View::new(0.0, 89.5, 100.0);
        let f = Framing::single(0.0, 89.5, 0.0, FOV);
        // 1,5° naar boven: over de pool heen
        let g = drag_frame(&v, &f, 0.0, -150.0);
        assert!(g.dec_deg <= 90.0 && g.dec_deg > 88.5, "{}", g.dec_deg);
        assert!((0.0..360.0).contains(&g.ra_deg));
        let d = separation_deg(f.ra_deg, f.dec_deg, g.ra_deg, g.dec_deg);
        assert!((d - 1.5).abs() < 0.01, "{d}");
        // een mozaïek rond de pool heeft geldige panelen
        let m = Framing {
            cols: 2,
            rows: 2,
            ..Framing::single(0.0, 89.9, 0.0, FOV)
        };
        for c in m.panel_centres() {
            assert!(
                c.1 <= 90.0 && c.1 > 87.0 && (0.0..360.0).contains(&c.0),
                "{c:?}"
            );
        }
    }

    #[test]
    fn rotating_by_dragging_a_corner() {
        let v = View::new(10.0, 40.0, 100.0);
        let f = Framing::single(10.0, 40.0, 0.0, FOV);
        // van recht boven naar links (oost): +90°
        let g = rotate_frame(&v, &f, (0.0, -100.0), (-100.0, 0.0));
        assert!((g.rotation_deg - 90.0).abs() < 1e-6, "{}", g.rotation_deg);
        let h = rotate_frame(&v, &g, (-100.0, 0.0), (0.0, 100.0));
        assert!((h.rotation_deg - 180.0).abs() < 1e-6);
        let k = rotate_frame(&v, &h, (0.0, 100.0), (0.0, -100.0));
        assert!(k.rotation_deg.abs() < 1e-6 || (k.rotation_deg - 360.0).abs() < 1e-6);
    }

    #[test]
    fn rotation_advice_uses_the_shortest_turn() {
        assert!((rotation_advice(30.0, 10.0) - 20.0).abs() < 1e-9);
        assert!((rotation_advice(10.0, 30.0) + 20.0).abs() < 1e-9);
        // 350 → 10: 20° de andere kant op, niet 340°
        assert!((rotation_advice(10.0, 350.0) - 20.0).abs() < 1e-9);
        // 180° verschil is hetzelfde kader
        assert!(rotation_advice(200.0, 20.0).abs() < 1e-9);
        // 100° draaien = −80° (kader op +180 hetzelfde)
        assert!((rotation_advice(110.0, 10.0) + 80.0).abs() < 1e-9);
    }

    #[test]
    fn pa_to_screen_points_north_up_east_left() {
        let v = View::new(200.0, 50.0, 100.0);
        let (x, y) = v.pa_to_screen(200.0, 50.0, 0.0);
        assert!(x.abs() < 1e-6 && (y + 1.0).abs() < 1e-6);
        let (x, y) = v.pa_to_screen(200.0, 50.0, 90.0);
        assert!((x + 1.0).abs() < 1e-6 && y.abs() < 1e-6);
    }

    #[test]
    fn grid_steps_are_round() {
        assert_eq!(grid_step_deg(6.0), 1.0);
        assert_eq!(grid_step_deg(1.0), 10.0 / 60.0);
        assert_eq!(grid_step_deg(200.0), 30.0);
    }
}
