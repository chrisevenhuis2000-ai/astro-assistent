//! Pooluitlijning, het rekenwerk: een synthetische hemel met een bekende scheve uuras.
//! Opnames worden gemaakt zoals een montering met een poolfout ze maakt (richten en volgen om
//! de scheve as, camera gedraaid, oplosruis), omgerekend naar J2000 zoals de solver ze geeft,
//! en de fit moet de as terugvinden. Ook: de knoppen (welke kant op) op beide halfronden, de
//! refractie van de pool en het bijstellen.

use chrono::{DateTime, Duration, TimeZone, Utc};
use nachtwacht_core::ephem::{self, DEG};
use nachtwacht_solve::coords;
use nachtwacht_solve::polar::math::{
    self, cross, dot, eq_to_local, hadec_vec, local_to_eq, scale, unit, vec_hadec, V3,
};
use nachtwacht_solve::polar::{
    fit_axis, Attitude, LiveReference, PolarError, PolarFrame, PolarSite, Turn,
};

/// Eenvoudige vaste toevalsgenerator (geen extra crate).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    fn gauss(&mut self) -> f64 {
        let (u, v) = (self.next().max(1e-12), self.next());
        (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
    }
    fn range(&mut self, a: f64, b: f64) -> f64 {
        a + (b - a) * self.next()
    }
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 10, 3, 21, 30, 0).unwrap()
}

/// Een montering met een scheve as: (hoogtefout, oostfout) van het uiteinde naar de zichtbare
/// pool, in boogminuten. Geeft de transformatie van het stelsel van de montering naar lokaal
/// (fysieke richtingen) en de as zelf.
struct Mount {
    lat: f64,
    lat_m: f64,
    d_az: f64,
}

impl Mount {
    fn new(lat: f64, alt_err: f64, east_err: f64) -> Self {
        // de as kantelen: noordelijk halfrond = alsof de montering op breedte lat + alt staat
        // en de kop over east gedraaid is (oost = met de klok mee van boven gezien); zuidelijk
        // halfrond: het zuidelijke uiteinde wijst naar de pool, dus alles andersom
        let (lat_m, d_az) = if lat >= 0.0 {
            (lat + alt_err / 60.0, east_err / 60.0)
        } else {
            (lat - alt_err / 60.0, -east_err / 60.0)
        };
        Self { lat, lat_m, d_az }
    }

    fn to_local(&self, v: V3) -> V3 {
        let h = eq_to_local(v, self.lat_m);
        let (s, c) = (self.d_az * DEG).sin_cos();
        [h[0] * c - h[1] * s, h[0] * s + h[1] * c, h[2]]
    }

    /// De fysieke as, naar de zichtbare pool.
    fn axis(&self) -> V3 {
        let a = self.to_local([0.0, 0.0, 1.0]);
        if self.lat >= 0.0 {
            a
        } else {
            scale(a, -1.0)
        }
    }
}

/// Lokaal (fysiek) → J2000 op tijdstip t, zoals de solver het zou geven.
fn to_j2000(site: &PolarSite, h: V3, t: DateTime<Utc>) -> (f64, f64) {
    let h = match site.refraction {
        // de ster die daar te zien is, staat lager
        Some((p, tc)) => {
            let (alt, az) = math::alt_az(h);
            math::from_alt_az(ephem::true_altitude(alt, p, tc), az)
        }
        None => h,
    };
    let (ha, dec) = vec_hadec(local_to_eq(h, site.lat_deg));
    let ra = (ephem::last_deg(t, site.lon_deg) - ha).rem_euclid(360.0);
    coords::jnow_to_j2000(ra, dec, t)
}

struct Case {
    lat: f64,
    alt_err: f64,
    east_err: f64,
    ha0: f64,
    dec: f64,
    step: f64,
    west: bool,
    roll: f64,
    sigma_pos: f64,
    sigma_roll: f64,
    refraction: bool,
    frames: usize,
}

/// Maak de opnames van een geval; geeft de plek, de opnames en de echte as.
fn frames(c: &Case, rng: &mut Rng) -> (PolarSite, Vec<PolarFrame>, Mount) {
    let site = PolarSite {
        lat_deg: c.lat,
        lon_deg: 5.12,
        refraction: c.refraction.then_some(ephem::REFRACTION_STANDARD),
    };
    let m = Mount::new(c.lat, c.alt_err, c.east_err);
    let sign = if c.west { 1.0 } else { -1.0 };
    let mut out = vec![];
    for k in 0..c.frames {
        let dt = 40.0 * k as f64;
        let t = t0() + Duration::milliseconds((dt * 1000.0) as i64);
        // richten naar een uurhoek in het stelsel van de montering, daarna volgen
        let ha = c.ha0 + sign * c.step * k as f64 + math::SIDEREAL_DEG_S * dt;
        let v = hadec_vec(ha, c.dec);
        let (h, d) = (ha * DEG, c.dec * DEG);
        let north = [-d.sin() * h.cos(), -d.sin() * h.sin(), d.cos()];
        // camera gedraaid om de kijkrichting
        let east = cross(v, north);
        let (s, co) = (c.roll * DEG).sin_cos();
        let up_m = [
            north[0] * co + east[0] * s,
            north[1] * co + east[1] * s,
            north[2] * co + east[2] * s,
        ];
        let cl = m.to_local(v);
        let ul = m.to_local(up_m);
        // ruis: de plaats en de draaiing
        let e1 = unit(cross(cl, [0.0, 0.0, 1.0]));
        let e2 = cross(cl, e1);
        let (n1, n2) = (rng.gauss(), rng.gauss());
        let sp = c.sigma_pos / math::ARCSEC;
        let cl_n = unit([
            cl[0] + sp * (n1 * e1[0] + n2 * e2[0]),
            cl[1] + sp * (n1 * e1[1] + n2 * e2[1]),
            cl[2] + sp * (n1 * e1[2] + n2 * e2[2]),
        ]);
        let r = rng.gauss() * c.sigma_roll / math::ARCSEC;
        let side = cross(cl_n, ul);
        let ul_n = unit([
            ul[0] + r * side[0],
            ul[1] + r * side[1],
            ul[2] + r * side[2],
        ]);
        let eps = 0.01;
        let upt = unit([
            cl_n[0] + eps * ul_n[0],
            cl_n[1] + eps * ul_n[1],
            cl_n[2] + eps * ul_n[2],
        ]);
        out.push(PolarFrame {
            time: t,
            centre: to_j2000(&site, cl_n, t),
            up: to_j2000(&site, upt, t),
            sigma_pos_arcsec: c.sigma_pos.max(0.05),
            sigma_roll_arcsec: c.sigma_roll.max(0.5),
        });
    }
    (site, out, m)
}

/// Fout van de fit ten opzichte van de echte as, in boogminuten (hoogte, oost).
fn run_case(c: &Case, rng: &mut Rng) -> (f64, f64, PolarError, PolarError, f64) {
    let (site, fr, m) = frames(c, rng);
    let atts: Vec<Attitude> = fr.iter().map(|f| Attitude::from_frame(&site, f)).collect();
    let pole = site.target_pole();
    let fit = fit_axis(&atts, pole).expect("fit");
    let got = PolarError::between(fit.axis, pole, site.north());
    let want = PolarError::between(m.axis(), pole, site.north());
    (
        got.alt_arcmin - want.alt_arcmin,
        got.east_arcmin - want.east_arcmin,
        got,
        want,
        fit.sigma_arcmin,
    )
}

#[test]
fn exact_without_noise() {
    let mut rng = Rng(1);
    for lat in [52.37, -33.9] {
        let c = Case {
            lat,
            alt_err: 37.0,
            east_err: -52.0,
            ha0: 20.0,
            dec: 10.0,
            step: 15.0,
            west: true,
            roll: 33.0,
            sigma_pos: 0.0,
            sigma_roll: 0.0,
            refraction: true,
            frames: 3,
        };
        let (da, de, got, want, _) = run_case(&c, &mut rng);
        assert!(
            da.abs() < 0.01 && de.abs() < 0.01,
            "lat {lat}: {got:?} vs {want:?}"
        );
        // de fout is ongeveer wat er in de montering zit (37′ hoog, 52′ west, aan de hemel),
        // gemeten tegen de door refractie verhoogde pool (de as staat daardoor iets minder hoog)
        let site = PolarSite {
            lat_deg: lat,
            lon_deg: 0.0,
            refraction: Some(ephem::REFRACTION_STANDARD),
        };
        let lift = (math::alt_az(site.target_pole()).0 - lat.abs()) * 60.0;
        assert!(
            (want.alt_arcmin - (37.0 - lift)).abs() < 0.3,
            "{want:?} {lift}"
        );
        assert!(
            (want.east_arcmin + 52.0 * (lat.abs() * DEG).cos()).abs() < 1.0,
            "{want:?}"
        );
    }
}

/// Statistiek over veel gevallen: breedtes op beide halfronden, fouten tot 4°, verschillende
/// beginpunten, richtingen, stappen en camerahoeken, met oplosruis `sigma_pos` (plaats, ″) en
/// `sigma_roll` (draaiing, ″). Geeft per stap de rms-fout (′), het 95e percentiel (′), de
/// slechtste (′) en het 95e percentiel van fout / opgegeven onzekerheid.
fn statistics(seed: u64, sigma_pos: f64, sigma_roll: f64) -> Vec<(f64, f64, f64, f64, f64)> {
    let mut rng = Rng(seed);
    let mut errs = vec![];
    for i in 0..420 {
        let lat = [52.37, 35.0, 15.0, 65.0, -33.9, -45.0, -20.0][i % 7];
        let big = rng.next() < 0.3;
        let lim = if big { 240.0 } else { 60.0 };
        let west = rng.next() < 0.5;
        let ha0 = if west {
            rng.range(3.0, 30.0)
        } else {
            -rng.range(3.0, 30.0)
        };
        let step = [10.0, 15.0, 20.0][i % 3];
        let c = Case {
            lat,
            alt_err: rng.range(-lim, lim),
            east_err: rng.range(-lim, lim),
            ha0,
            dec: rng.range(-15.0, 60.0) * lat.signum(),
            step,
            west,
            roll: rng.range(0.0, 360.0),
            sigma_pos,
            sigma_roll,
            refraction: rng.next() < 0.7,
            frames: 3,
        };
        let (da, de, _, _, sigma) = run_case(&c, &mut rng);
        let e = da.hypot(de);
        errs.push((step, e, e / sigma));
    }
    let pct = |mut v: Vec<f64>, p: usize| {
        v.sort_by(f64::total_cmp);
        v[(v.len() * p / 100).min(v.len() - 1)]
    };
    [10.0, 15.0, 20.0]
        .iter()
        .map(|&s| {
            let v: Vec<f64> = errs.iter().filter(|e| e.0 == s).map(|e| e.1).collect();
            let z: Vec<f64> = errs.iter().filter(|e| e.0 == s).map(|e| e.2).collect();
            let rms = (v.iter().map(|e| e * e).sum::<f64>() / v.len() as f64).sqrt();
            let max = v.iter().cloned().fold(0.0, f64::max);
            (s, rms, pct(v, 95), max, pct(z, 95))
        })
        .collect()
}

/// De nauwkeurigheid bij een gewone oplossing op 731 mm (veel sterren: het midden op ≈ 0,3″,
/// de draaiing op ≈ 30″) en bij een slechte (1″ en 15″). De fout schaalt met de ruis en neemt
/// af met het kwadraat van de stap; de opgegeven onzekerheid klopt (fout / σ blijft klein).
/// Gemeten waarden staan in algoritmen.md.
#[test]
fn accuracy_over_many_cases() {
    for (seed, sp, sr, p95_15, max_20) in [(42, 0.3, 30.0, 0.45, 0.4), (43, 1.0, 15.0, 0.95, 0.9)] {
        let st = statistics(seed, sp, sr);
        for (s, rms, p95, max, z95) in &st {
            println!(
                "ruis {sp}″/{sr}″ stap {s}°: rms {rms:.3}′ 95% {p95:.3}′ max {max:.3}′ fout/σ 95% {z95:.2}"
            );
            // de onzekerheid die de fit opgeeft is eerlijk (95 % binnen 2,5σ)
            assert!(*z95 < 2.5, "stap {s}: fout/σ {z95}");
        }
        let p15 = st.iter().find(|x| x.0 == 15.0).unwrap();
        let p20 = st.iter().find(|x| x.0 == 20.0).unwrap();
        assert!(p15.2 < p95_15, "stap 15°: 95% {}′", p15.2);
        assert!(p20.3 < max_20, "stap 20°: max {}′", p20.3);
        // grotere stappen helpen
        assert!(p20.1 < p15.1 && p15.1 < st[0].1, "{st:?}");
    }
}

#[test]
fn more_frames_and_two_frames_work() {
    // twee opnames zijn precies genoeg (geen controle over), zonder ruis exact
    for (n, sp, sr, lim) in [
        (2, 0.0, 0.0, 0.01),
        (3, 1.0, 15.0, 1.0),
        (5, 1.0, 15.0, 1.0),
    ] {
        let c = Case {
            lat: 52.37,
            alt_err: -80.0,
            east_err: 25.0,
            ha0: -15.0,
            dec: 5.0,
            step: 15.0,
            west: false,
            roll: 110.0,
            sigma_pos: sp,
            sigma_roll: sr,
            refraction: true,
            frames: n,
        };
        let (da, de, ..) = run_case(&c, &mut Rng(7));
        assert!(da.hypot(de) < lim, "{n} opnames: {da} {de}");
    }
}

#[test]
fn too_little_rotation_is_refused() {
    let mut rng = Rng(3);
    let c = Case {
        lat: 52.37,
        alt_err: 10.0,
        east_err: 10.0,
        ha0: 20.0,
        dec: 10.0,
        step: 0.5,
        west: true,
        roll: 0.0,
        sigma_pos: 1.0,
        sigma_roll: 15.0,
        refraction: false,
        frames: 3,
    };
    let (site, fr, _) = frames(&c, &mut rng);
    let atts: Vec<Attitude> = fr.iter().map(|f| Attitude::from_frame(&site, f)).collect();
    assert!(fit_axis(&atts, site.target_pole()).is_err());
    assert!(fit_axis(&atts[..1], site.target_pole()).is_err());
}

/// Welke kant op: iemand achter de montering kijkt naar de pool. Noord: rechts is oost;
/// zuid: rechts is west. Een as die te ver naar rechts wijst moet naar links, een te hoge as
/// omlaag. Draait de gebruiker de as de aangegeven kant op, dan wordt de fout kleiner.
#[test]
fn bolt_directions_both_hemispheres() {
    for lat in [52.37, -33.9] {
        let site = PolarSite {
            lat_deg: lat,
            lon_deg: 0.0,
            refraction: None,
        };
        let pole = site.target_pole();
        let north = lat > 0.0;
        // oost in het horizonstelsel; "rechts" voor iemand die naar de pool kijkt
        let right: V3 = if north {
            [0.0, 1.0, 0.0]
        } else {
            [0.0, -1.0, 0.0]
        };
        // as 30′ te hoog en 20′ naar rechts
        let up_dir = unit(cross(cross(pole, [0.0, 0.0, 1.0]), pole));
        let up_dir = if dot(up_dir, [0.0, 0.0, 1.0]) < 0.0 {
            scale(up_dir, -1.0)
        } else {
            up_dir
        };
        let k = 1.0 / 60.0 * DEG;
        let axis = unit([
            pole[0] + 30.0 * k * up_dir[0] + 20.0 * k * right[0],
            pole[1] + 30.0 * k * up_dir[1] + 20.0 * k * right[1],
            pole[2] + 30.0 * k * up_dir[2] + 20.0 * k * right[2],
        ]);
        let e = PolarError::between(axis, pole, north);
        assert!((e.alt_arcmin - 30.0).abs() < 0.2, "{lat}: {e:?}");
        assert!((e.right_arcmin() - 20.0).abs() < 0.2, "{lat}: {e:?}");
        // oost: op het noordelijk halfrond is rechts oost, op het zuidelijk west
        assert_eq!(e.east_arcmin > 0.0, north, "{lat}: {e:?}");
        assert_eq!(e.alt_turn(), Turn::Down);
        assert_eq!(e.az_turn(), Turn::Left);
        // het advies opvolgen (een stukje omlaag en naar links) maakt de fout kleiner
        let moved = unit([
            axis[0] - 10.0 * k * up_dir[0] - 10.0 * k * right[0],
            axis[1] - 10.0 * k * up_dir[1] - 10.0 * k * right[1],
            axis[2] - 10.0 * k * up_dir[2] - 10.0 * k * right[2],
        ]);
        let e2 = PolarError::between(moved, pole, north);
        assert!(e2.total_arcmin < e.total_arcmin - 10.0, "{lat}: {e2:?}");
        // andersom: te laag en te ver naar links
        let low = unit([
            pole[0] - 5.0 * k * up_dir[0] - 5.0 * k * right[0],
            pole[1] - 5.0 * k * up_dir[1] - 5.0 * k * right[1],
            pole[2] - 5.0 * k * up_dir[2] - 5.0 * k * right[2],
        ]);
        let e3 = PolarError::between(low, pole, north);
        assert_eq!(e3.alt_turn(), Turn::Up);
        assert_eq!(e3.az_turn(), Turn::Right);
        assert!(!e3.within(1.0) && e3.within(10.0));
    }
}

/// De pool die we zoeken staat door refractie hoger dan de ware pool: op 52,37° N ongeveer
/// 45″ (de klassieke 58,3″ · tan(90° − 52,4°) ≈ 44,9″), op 20° N bijna 2,6′.
#[test]
fn refracted_pole_is_higher() {
    for (lat, want) in [(52.37, 44.9), (20.0, 158.0)] {
        let with = PolarSite {
            lat_deg: lat,
            lon_deg: 0.0,
            refraction: Some(ephem::REFRACTION_STANDARD),
        };
        let without = PolarSite {
            refraction: None,
            ..with
        };
        let (a1, z1) = math::alt_az(with.target_pole());
        let (a0, z0) = math::alt_az(without.target_pole());
        assert!((a0 - lat).abs() < 1e-9);
        assert!((z1 - z0).abs() < 1e-9 && z0.abs() < 1e-9);
        let d = (a1 - a0) * 3600.0;
        assert!((d - want).abs() < 3.0, "{lat}: {d}″");
    }
    // zuid: de zuidpool staat in het zuiden op hoogte |breedte|
    let s = PolarSite {
        lat_deg: -33.9,
        lon_deg: 0.0,
        refraction: None,
    };
    let (alt, az) = math::alt_az(s.target_pole());
    assert!((alt - 33.9).abs() < 1e-9 && (az - 180.0).abs() < 1e-9);
}

/// Bijstellen: de as is gemeten; daarna draait de gebruiker aan de knoppen. Uit de verschuiving
/// van het beeld op het laatste punt volgt de nieuwe stand van de as. Ook als de montering
/// intussen volgt.
#[test]
fn live_update_follows_turning() {
    let mut rng = Rng(11);
    for (lat, ha0, dec) in [
        (52.37, 25.0, 10.0),
        (-33.9, -20.0, -20.0),
        (52.37, -35.0, 50.0),
    ] {
        let c = Case {
            lat,
            alt_err: 50.0,
            east_err: -70.0,
            ha0,
            dec,
            step: 15.0,
            west: ha0 > 0.0,
            roll: 70.0,
            sigma_pos: 0.0,
            sigma_roll: 0.0,
            refraction: true,
            frames: 3,
        };
        let (site, fr, _) = frames(&c, &mut rng);
        let atts: Vec<Attitude> = fr.iter().map(|f| Attitude::from_frame(&site, f)).collect();
        let pole = site.target_pole();
        let fit = fit_axis(&atts, pole).unwrap();
        let live = LiveReference {
            axis: fit.axis,
            reference: *atts.last().unwrap(),
            tracking: true,
            north: site.north(),
        };
        // later, na bijdraaien naar (5′, −3′): een nieuwe opname bij dezelfde asstand
        let c2 = Case {
            alt_err: 5.0,
            east_err: -3.0,
            ..c
        };
        let (_, fr2, m2) = frames(&c2, &mut Rng(99));
        // de laatste opname van c2 hoort bij dezelfde asstanden (zelfde tijd en uurhoek); een
        // halve minuut later (de montering volgt)
        let mut f = fr2[2];
        let t = f.time + Duration::seconds(30);
        let shift = |p: (f64, f64)| {
            // dezelfde fysieke richting 30 s later: volgen om de nieuwe as
            let h = site.local_from_j2000(p.0, p.1, f.time);
            let ax = if site.north() {
                m2.axis()
            } else {
                scale(m2.axis(), -1.0)
            };
            let r = math::rot_vec(scale(ax, math::SIDEREAL_DEG_S * DEG * 30.0));
            to_j2000(&site, math::mat_vec(&r, h), t)
        };
        f.centre = shift(f.centre);
        f.up = shift(f.up);
        f.time = t;
        let u = live.update(&Attitude::from_frame(&site, &f));
        let got = PolarError::between(u.axis, pole, site.north());
        let want = PolarError::between(m2.axis(), pole, site.north());
        assert!(
            (got.alt_arcmin - want.alt_arcmin).abs() < 0.1
                && (got.east_arcmin - want.east_arcmin).abs() < 0.1,
            "lat {lat} ha {ha0}: {got:?} vs {want:?}"
        );
        assert!(u.conditioning > 0.05, "{}", u.conditioning);
    }
}

#[test]
fn hadec_round_trip() {
    let v = hadec_vec(33.0, -12.0);
    let (h, d) = vec_hadec(v);
    assert!((h - 33.0).abs() < 1e-9 && (d + 12.0).abs() < 1e-9);
    let l = eq_to_local(v, 40.0);
    let b = local_to_eq(l, 40.0);
    assert!((b[0] - v[0]).abs() < 1e-12 && (b[2] - v[2]).abs() < 1e-12);
    // een ster op de meridiaan op de evenaar staat op 90° − breedte in het zuiden
    let (alt, az) = math::alt_az(eq_to_local(hadec_vec(0.0, 0.0), 52.0));
    assert!((alt - 38.0).abs() < 1e-9 && (az - 180.0).abs() < 1e-9);
}
