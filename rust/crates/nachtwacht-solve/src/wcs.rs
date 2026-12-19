//! Wereldcoördinaten (WCS) met de gnomonische projectie (TAN), zoals in de FITS-standaard
//! (Greisen & Calabretta 2002, *A&A* 395, 1061; Calabretta & Greisen 2002, *A&A* 395, 1077).
//!
//! Pixelcoördinaten zijn hier die van de rest van Nightgazer: `(0, 0)` is het midden van de
//! eerste pixel, x naar rechts, y naar beneden (rij 0 bovenaan, zoals een [`Frame`] en een
//! FITS met `ROWORDER = 'TOP-DOWN'`). In de FITS-sleutels komt er 1 bij (`CRPIX` telt vanaf 1).
//!
//! [`Frame`]: nachtwacht_devices::Frame

use nachtwacht_imaging::fits::Header;

/// Eenheidsvector bij (RA, Dec) in graden.
pub fn unit(ra_deg: f64, dec_deg: f64) -> [f64; 3] {
    let (a, d) = (ra_deg.to_radians(), dec_deg.to_radians());
    [d.cos() * a.cos(), d.cos() * a.sin(), d.sin()]
}

/// (RA, Dec) in graden bij een (niet per se genormaliseerde) vector; RA in 0..360.
pub fn radec(v: [f64; 3]) -> (f64, f64) {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-300);
    let ra = v[1].atan2(v[0]).to_degrees().rem_euclid(360.0);
    let dec = (v[2] / n).clamp(-1.0, 1.0).asin().to_degrees();
    (ra, dec)
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Raakvlak in een punt: middelpunt `c` en de richtingen oost `e` en noord `n`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tangent {
    pub ra_deg: f64,
    pub dec_deg: f64,
    c: [f64; 3],
    e: [f64; 3],
    n: [f64; 3],
}

impl Tangent {
    pub fn new(ra_deg: f64, dec_deg: f64) -> Self {
        let (a, d) = (ra_deg.to_radians(), dec_deg.to_radians());
        Self {
            ra_deg,
            dec_deg,
            c: unit(ra_deg, dec_deg),
            e: [-a.sin(), a.cos(), 0.0],
            n: [-d.sin() * a.cos(), -d.sin() * a.sin(), d.cos()],
        }
    }

    /// Standaardcoördinaten (ξ oost, η noord) in radialen van een eenheidsvector; `None` als
    /// het punt 90° of verder weg ligt.
    #[inline]
    pub fn project_vec(&self, v: [f64; 3]) -> Option<(f64, f64)> {
        let w = dot(v, self.c);
        if w <= 1e-9 {
            return None;
        }
        Some((dot(v, self.e) / w, dot(v, self.n) / w))
    }

    /// Standaardcoördinaten (ξ, η) in graden.
    pub fn project(&self, ra_deg: f64, dec_deg: f64) -> Option<(f64, f64)> {
        self.project_vec(unit(ra_deg, dec_deg))
            .map(|(x, y)| (x.to_degrees(), y.to_degrees()))
    }

    /// Terug van (ξ, η) in radialen naar een eenheidsvector.
    #[inline]
    pub fn deproject_vec(&self, xi: f64, eta: f64) -> [f64; 3] {
        let v = [
            self.c[0] + xi * self.e[0] + eta * self.n[0],
            self.c[1] + xi * self.e[1] + eta * self.n[1],
            self.c[2] + xi * self.e[2] + eta * self.n[2],
        ];
        let l = dot(v, v).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    }

    /// Stereografische projectie (hoekgetrouw: kleine figuren houden hun vorm, ook ver van
    /// het raakpunt), in radialen bij het raakpunt; `None` voor het tegenpunt.
    #[inline]
    pub fn stereo_vec(&self, v: [f64; 3]) -> Option<(f64, f64)> {
        let w = 1.0 + dot(v, self.c);
        if w <= 1e-9 {
            return None;
        }
        Some((2.0 * dot(v, self.e) / w, 2.0 * dot(v, self.n) / w))
    }

    /// Terug van stereografische coördinaten (radialen) naar een eenheidsvector.
    #[inline]
    pub fn stereo_inverse(&self, x: f64, y: f64) -> [f64; 3] {
        let r2 = x * x + y * y;
        let k = 1.0 / (4.0 + r2);
        let a = (4.0 - r2) * k;
        let b = 4.0 * k;
        [
            a * self.c[0] + b * (x * self.e[0] + y * self.n[0]),
            a * self.c[1] + b * (x * self.e[1] + y * self.n[1]),
            a * self.c[2] + b * (x * self.e[2] + y * self.n[2]),
        ]
    }

    /// Terug van (ξ, η) in graden naar (RA, Dec) in graden.
    pub fn deproject(&self, xi_deg: f64, eta_deg: f64) -> (f64, f64) {
        radec(self.deproject_vec(xi_deg.to_radians(), eta_deg.to_radians()))
    }
}

/// TAN-wereldcoördinaten: `(ξ, η) = CD · (x − crpix)`, daarna gnomonisch rond `crval`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wcs {
    /// Raakpunt (CRVAL1, CRVAL2): RA en Dec in graden, J2000 (ICRS).
    pub crval: (f64, f64),
    /// Referentiepixel, 0-gebaseerd (FITS: `CRPIX = crpix + 1`).
    pub crpix: (f64, f64),
    /// CD-matrix in graden per pixel: `[[CD1_1, CD1_2], [CD2_1, CD2_2]]`.
    pub cd: [[f64; 2]; 2],
}

impl Wcs {
    fn tangent(&self) -> Tangent {
        Tangent::new(self.crval.0, self.crval.1)
    }

    pub fn det(&self) -> f64 {
        self.cd[0][0] * self.cd[1][1] - self.cd[0][1] * self.cd[1][0]
    }

    /// Pixel → (RA, Dec) in graden.
    pub fn pixel_to_sky(&self, x: f64, y: f64) -> (f64, f64) {
        let (dx, dy) = (x - self.crpix.0, y - self.crpix.1);
        let xi = self.cd[0][0] * dx + self.cd[0][1] * dy;
        let eta = self.cd[1][0] * dx + self.cd[1][1] * dy;
        self.tangent().deproject(xi, eta)
    }

    /// (RA, Dec) in graden → pixel; `None` als het punt achter het raakvlak ligt of de
    /// matrix ontaard is.
    pub fn sky_to_pixel(&self, ra_deg: f64, dec_deg: f64) -> Option<(f64, f64)> {
        let (xi, eta) = self.tangent().project(ra_deg, dec_deg)?;
        self.plane_to_pixel(xi, eta)
    }

    /// Standaardcoördinaten (graden) → pixel.
    pub fn plane_to_pixel(&self, xi: f64, eta: f64) -> Option<(f64, f64)> {
        let d = self.det();
        if d.abs() < 1e-30 {
            return None;
        }
        let dx = (self.cd[1][1] * xi - self.cd[0][1] * eta) / d;
        let dy = (-self.cd[1][0] * xi + self.cd[0][0] * eta) / d;
        Some((dx + self.crpix.0, dy + self.crpix.1))
    }

    /// Pixelschaal in boogseconden per pixel (meetkundig gemiddelde van de twee assen).
    pub fn scale_arcsec(&self) -> f64 {
        self.det().abs().sqrt() * 3600.0
    }

    /// Gespiegeld ten opzichte van de hemel zoals je hem ziet (rij 0 boven): bij een gewoon
    /// beeld met noord boven staat oost links.
    pub fn mirrored(&self) -> bool {
        self.det() < 0.0
    }

    /// Positiehoek van "boven" in het beeld (naar rij 0), van noord via oost, 0..360°.
    pub fn rotation_deg(&self) -> f64 {
        // richting (0, −1) in pixels
        let (xi, eta) = (-self.cd[0][1], -self.cd[1][1]);
        xi.atan2(eta).to_degrees().rem_euclid(360.0)
    }

    /// Hemelpositie van het midden van een beeld van `w × h` pixels.
    pub fn center(&self, w: usize, h: usize) -> (f64, f64) {
        self.pixel_to_sky((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0)
    }

    /// Zelfde afbeelding, met het raakpunt verplaatst naar het midden van het beeld.
    pub fn recentered(&self, w: usize, h: usize) -> Wcs {
        let (cx, cy) = ((w as f64 - 1.0) / 2.0, (h as f64 - 1.0) / 2.0);
        let crval = self.pixel_to_sky(cx, cy);
        let t = Tangent::new(crval.0, crval.1);
        // CD uit de afgeleiden rond het midden (eindige verschillen)
        let h_ = 10.0;
        let p = |x: f64, y: f64| {
            let (ra, dec) = self.pixel_to_sky(x, y);
            t.project(ra, dec).unwrap_or((0.0, 0.0))
        };
        let (xp, xm) = (p(cx + h_, cy), p(cx - h_, cy));
        let (yp, ym) = (p(cx, cy + h_), p(cx, cy - h_));
        Wcs {
            crval,
            crpix: (cx, cy),
            cd: [
                [(xp.0 - xm.0) / (2.0 * h_), (yp.0 - ym.0) / (2.0 * h_)],
                [(xp.1 - xm.1) / (2.0 * h_), (yp.1 - ym.1) / (2.0 * h_)],
            ],
        }
    }

    /// De FITS-sleutels (sleutel, waarde, commentaar) voor deze WCS.
    pub fn fits_cards(&self) -> Vec<(String, String, String)> {
        let f = |v: f64| format!("{v:.12E}");
        let c = |k: &str, v: String, com: &str| (k.to_string(), v, com.to_string());
        vec![
            c("WCSAXES", "2".into(), "number of WCS axes"),
            c("CTYPE1", "RA---TAN".into(), "gnomonic projection"),
            c("CTYPE2", "DEC--TAN".into(), "gnomonic projection"),
            c("CUNIT1", "deg".into(), ""),
            c("CUNIT2", "deg".into(), ""),
            c("EQUINOX", "2000.0".into(), "J2000"),
            c("RADESYS", "ICRS".into(), ""),
            c("CRVAL1", f(self.crval.0), "RA of reference point (deg)"),
            c("CRVAL2", f(self.crval.1), "Dec of reference point (deg)"),
            c("CRPIX1", f(self.crpix.0 + 1.0), "reference pixel (1-based)"),
            c("CRPIX2", f(self.crpix.1 + 1.0), "reference pixel (1-based)"),
            c("CD1_1", f(self.cd[0][0]), "deg/pixel"),
            c("CD1_2", f(self.cd[0][1]), "deg/pixel"),
            c("CD2_1", f(self.cd[1][0]), "deg/pixel"),
            c("CD2_2", f(self.cd[1][1]), "deg/pixel"),
        ]
    }

    /// Zet de WCS in een header (bestaande WCS-sleutels worden overschreven).
    pub fn write_to(&self, h: &mut Header) {
        for k in [
            "PC1_1", "PC1_2", "PC2_1", "PC2_2", "CDELT1", "CDELT2", "CROTA1", "CROTA2",
        ] {
            h.cards.retain(|c| c.0 != k);
        }
        for (k, v, _) in self.fits_cards() {
            h.set(&k, v);
        }
    }

    /// WCS uit een header lezen (TAN met CD, of PC met CDELT, of CDELT met CROTA2); rij-
    /// volgorde zoals in het bestand.
    pub fn from_header(h: &Header) -> Option<Wcs> {
        let t1 = h.get("CTYPE1")?;
        let t2 = h.get("CTYPE2")?;
        if !t1.starts_with("RA---TAN") || !t2.starts_with("DEC--TAN") {
            return None;
        }
        let crval = (h.get_f64("CRVAL1")?, h.get_f64("CRVAL2")?);
        let crpix = (h.get_f64("CRPIX1")? - 1.0, h.get_f64("CRPIX2")? - 1.0);
        let cd = if let Some(a) = h.get_f64("CD1_1") {
            [
                [a, h.get_f64("CD1_2").unwrap_or(0.0)],
                [h.get_f64("CD2_1").unwrap_or(0.0), h.get_f64("CD2_2")?],
            ]
        } else {
            let (d1, d2) = (h.get_f64("CDELT1")?, h.get_f64("CDELT2")?);
            if h.get_f64("PC1_1").is_some() {
                let pc = |k: &str, d: f64| h.get_f64(k).unwrap_or(d);
                [
                    [d1 * pc("PC1_1", 1.0), d1 * pc("PC1_2", 0.0)],
                    [d2 * pc("PC2_1", 0.0), d2 * pc("PC2_2", 1.0)],
                ]
            } else {
                let r = h.get_f64("CROTA2").unwrap_or(0.0).to_radians();
                [[d1 * r.cos(), -d2 * r.sin()], [d1 * r.sin(), d2 * r.cos()]]
            }
        };
        let w = Wcs { crval, crpix, cd };
        (w.det().abs() > 0.0).then_some(w)
    }
}

/// Eén FITS-kaart van 80 tekens. Getallen en T/F rechts uitgelijnd, tekst tussen
/// aanhalingstekens.
pub fn fits_card(key: &str, value: &str, comment: &str) -> String {
    let is_num = value.parse::<f64>().is_ok() || value == "T" || value == "F";
    let v = if is_num {
        format!("{value:>20}")
    } else {
        format!("{:<20}", format!("'{:<8}'", value.replace('\'', "''")))
    };
    let mut c = format!("{:<8}= {v}", key.to_ascii_uppercase());
    if !comment.is_empty() {
        c.push_str(" / ");
        c.push_str(comment);
    }
    let c: String = c
        .chars()
        .map(|ch| {
            if ch.is_ascii() && !ch.is_ascii_control() {
                ch
            } else {
                '?'
            }
        })
        .take(80)
        .collect();
    format!("{c:<80}")
}

/// Kopie van een FITS-bestand met deze kaarten in de header (bestaande WCS-sleutels gaan
/// eruit); de beeldgegevens blijven byte voor byte gelijk.
pub fn copy_fits_with_cards(
    src: &std::path::Path,
    dst: &std::path::Path,
    cards: &[(String, String, String)],
) -> std::io::Result<()> {
    let bytes = std::fs::read(src)?;
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "geen FITS-header");
    if !bytes.starts_with(b"SIMPLE  =") {
        return Err(bad());
    }
    let mut end = None;
    let mut i = 0;
    while i + 80 <= bytes.len() {
        if &bytes[i..i + 3] == b"END" && bytes[i + 3..i + 80].iter().all(|&b| b == b' ') {
            end = Some(i);
            break;
        }
        i += 80;
    }
    let end = end.ok_or_else(bad)?;
    let data_start = (end / 2880 + 1) * 2880;
    const WCS_KEYS: [&str; 26] = [
        "WCSAXES", "CTYPE1", "CTYPE2", "CUNIT1", "CUNIT2", "CRVAL1", "CRVAL2", "CRPIX1", "CRPIX2",
        "CD1_1", "CD1_2", "CD2_1", "CD2_2", "PC1_1", "PC1_2", "PC2_1", "PC2_2", "CDELT1", "CDELT2",
        "CROTA1", "CROTA2", "EQUINOX", "RADESYS", "LONPOLE", "LATPOLE", "PLTSOLVD",
    ];
    let mut out = Vec::with_capacity(bytes.len() + 2880);
    for card in bytes[..end].chunks(80) {
        let key = String::from_utf8_lossy(&card[..8]).trim().to_string();
        if WCS_KEYS.contains(&key.as_str()) || cards.iter().any(|c| c.0 == key) {
            continue;
        }
        out.extend_from_slice(card);
    }
    for (k, v, c) in cards {
        out.extend_from_slice(fits_card(k, v, c).as_bytes());
    }
    out.extend_from_slice(format!("{:<80}", "END").as_bytes());
    out.resize(out.len().div_ceil(2880) * 2880, b' ');
    out.extend_from_slice(bytes.get(data_start..).unwrap_or_default());
    // eerst naast het doel, dan in één keer op zijn plek
    let tmp = dst.with_extension("tmp-wcs");
    std::fs::write(&tmp, &out)?;
    std::fs::rename(&tmp, dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_copy_keeps_data_and_adds_wcs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.fits");
        let mut h = Header::default();
        h.set("OBJECT", "M 42");
        h.set("CROTA2", "12.5");
        let data: Vec<u16> = (0..64 * 40).map(|i| (i * 13 % 65000) as u16).collect();
        nachtwacht_imaging::fits::write_u16(&src, (64, 40, 1), &data, Some(&h)).unwrap();
        let w = wcs(10.0, false);
        let dst = dir.path().join("b.fits");
        copy_fits_with_cards(&src, &dst, &w.fits_cards()).unwrap();
        let (img_a, _) = nachtwacht_imaging::fits::read(&src).unwrap();
        let (img_b, hb) = nachtwacht_imaging::fits::read(&dst).unwrap();
        assert_eq!(img_a.data, img_b.data);
        assert_eq!(hb.get("OBJECT"), Some("M 42"));
        assert!(hb.get("CROTA2").is_none());
        let back = Wcs::from_header(&hb).unwrap();
        assert!((back.cd[0][1] - w.cd[0][1]).abs() < 1e-15);
        assert!((back.crpix.0 - w.crpix.0).abs() < 1e-9);
        assert_eq!(fits_card("A", "x'y", "").len(), 80);
        assert!(copy_fits_with_cards(&dir.path().join("weg"), &dst, &[]).is_err());
    }

    fn wcs(rot_deg: f64, mirror: bool) -> Wcs {
        // gewoon beeld, noord boven: x naar rechts = west (ξ kleiner), y naar beneden = zuid
        let s = 1.85 / 3600.0;
        let (sn, cs) = rot_deg.to_radians().sin_cos();
        let m = if mirror { -1.0 } else { 1.0 };
        // boven (0, −1) moet naar (sin ρ, cos ρ) wijzen; rechts (1, 0) naar (−cos ρ, sin ρ)·m
        Wcs {
            crval: (83.82, -5.39),
            crpix: (2735.5, 1823.5),
            cd: [[-cs * s * m, -sn * s], [sn * s * m, -cs * s]],
        }
    }

    #[test]
    fn tangent_round_trip_everywhere() {
        for &(ra0, dec0) in &[(0.0, 0.0), (359.9, 89.99), (180.0, -89.5), (83.8, -5.4)] {
            let t = Tangent::new(ra0, dec0);
            for &(dx, dy) in &[(0.0, 0.0), (1.5, -0.7), (-2.0, 2.0), (10.0, 5.0)] {
                let (ra, dec) = t.deproject(dx, dy);
                let (x, y) = t.project(ra, dec).unwrap();
                assert!(
                    (x - dx).abs() < 1e-9 && (y - dy).abs() < 1e-9,
                    "{ra0} {dec0}"
                );
            }
        }
        assert!(Tangent::new(0.0, 0.0).project(180.0, 0.0).is_none());
        let t = Tangent::new(40.0, -70.0);
        for &(ra, dec) in &[(40.0, -70.0), (50.0, -60.0), (200.0, 10.0)] {
            let (x, y) = t.stereo_vec(unit(ra, dec)).unwrap();
            let (r2, d2) = radec(t.stereo_inverse(x, y));
            assert!((r2 - ra).abs() < 1e-9 && (d2 - dec).abs() < 1e-9);
        }
    }

    #[test]
    fn pixel_sky_round_trip_rotation_and_mirror() {
        for rot in [0.0, 37.0, 90.0, 181.5, 300.0] {
            for mirror in [false, true] {
                let w = wcs(rot, mirror);
                assert!((w.scale_arcsec() - 1.85).abs() < 1e-9);
                assert!((w.rotation_deg() - rot).abs() < 1e-6, "{rot}");
                assert_eq!(w.mirrored(), mirror);
                for &(x, y) in &[(0.0, 0.0), (5471.0, 3647.0), (100.5, 3000.25)] {
                    let (ra, dec) = w.pixel_to_sky(x, y);
                    let (x2, y2) = w.sky_to_pixel(ra, dec).unwrap();
                    assert!((x - x2).abs() < 1e-6 && (y - y2).abs() < 1e-6);
                }
                // noord boven, geen spiegeling: een ster ten oosten van het midden staat links
                if rot == 0.0 && !mirror {
                    let (x, _) = w.sky_to_pixel(83.9, -5.39).unwrap();
                    assert!(x < 2735.5);
                    let (_, y) = w.sky_to_pixel(83.82, -5.3).unwrap();
                    assert!(y < 1823.5);
                }
                let r = w.recentered(5472, 3648);
                let (ra, dec) = w.pixel_to_sky(10.0, 20.0);
                let (x, y) = r.sky_to_pixel(ra, dec).unwrap();
                assert!((x - 10.0).abs() < 1e-3 && (y - 20.0).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn header_round_trip() {
        let w = wcs(123.0, true);
        let mut h = Header::default();
        h.set("CROTA2", "5");
        w.write_to(&mut h);
        assert!(h.get("CROTA2").is_none());
        let back = Wcs::from_header(&h).unwrap();
        assert!((back.crval.0 - w.crval.0).abs() < 1e-9);
        assert!((back.crpix.1 - w.crpix.1).abs() < 1e-9);
        for i in 0..2 {
            for j in 0..2 {
                assert!((back.cd[i][j] - w.cd[i][j]).abs() < 1e-15);
            }
        }
        // CDELT/CROTA2-variant
        let mut h = Header::default();
        for (k, v) in [
            ("CTYPE1", "RA---TAN"),
            ("CTYPE2", "DEC--TAN"),
            ("CRVAL1", "10"),
            ("CRVAL2", "20"),
            ("CRPIX1", "1"),
            ("CRPIX2", "1"),
            ("CDELT1", "-0.001"),
            ("CDELT2", "0.001"),
            ("CROTA2", "0"),
        ] {
            h.set(k, v);
        }
        let w = Wcs::from_header(&h).unwrap();
        assert_eq!(w.crpix, (0.0, 0.0));
        assert!((w.scale_arcsec() - 3.6).abs() < 1e-9);
    }
}
