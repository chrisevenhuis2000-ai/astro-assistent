use super::frame::{ang_sep, project};
use super::*;
use crate::{
    Axis, Camera, CameraState, Device, Exposure, FilterWheel, Focuser, Frame, GainMode,
    GuideDirection, Mount, SensorType,
};
use chrono::TimeZone;
use std::f64::consts::PI;

fn start_time() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()
}

/// Kleine mono-sensor met korte brandpuntsafstand (genoeg sterren in beeld), handmatige klok.
fn test_cfg() -> SimConfig {
    SimConfig {
        sensor_width: 640,
        sensor_height: 480,
        focal_length_mm: 250.0,
        aperture_mm: 50.0,
        color: false,
        clock: SimClock::manual(start_time()),
        pointing_error_arcmin: (0.0, 0.0),
        seeing_arcsec: 8.0,
        sky_mag_arcsec2: 20.0,
        // scherp: werkelijke stand = motor − speling = beste focus
        focuser_start: 25_080,
        ..SimConfig::default()
    }
}

struct Rig {
    world: World,
    mount: SimMount,
    cam: SimCamera,
    foc: SimFocuser,
    fw: SimFilterWheel,
}

fn rig(cfg: SimConfig) -> Rig {
    let world = World::new(cfg);
    let mut r = Rig {
        mount: SimMount::new(world.clone()),
        cam: SimCamera::new(world.clone()),
        foc: SimFocuser::new(world.clone()),
        fw: SimFilterWheel::new(world.clone()),
        world,
    };
    r.mount.connect().unwrap();
    r.cam.connect().unwrap();
    r.foc.connect().unwrap();
    r.fw.connect().unwrap();
    r
}

/// RA (uren) van een plek met deze uurhoek (uren) volgens de montering.
fn ra_at_ha(m: &mut SimMount, ha_h: f64) -> f64 {
    let lst = m.status().unwrap().sidereal_time_h.unwrap();
    (lst - ha_h).rem_euclid(24.0)
}

/// Laat de klok lopen tot de montering stilstaat; geeft de verstreken tijd.
fn settle(r: &mut Rig, step: f64, max: f64) -> f64 {
    let mut t = 0.0;
    while r.mount.status().unwrap().slewing {
        r.world.advance(step);
        t += step;
        assert!(t <= max, "montering kwam niet aan binnen {max} s");
    }
    t
}

fn sep_deg(ra1_h: f64, dec1: f64, ra2_h: f64, dec2: f64) -> f64 {
    ang_sep(ra1_h * 15.0, dec1, ra2_h * 15.0, dec2)
}

fn shoot(r: &mut Rig, e: &Exposure) -> Frame {
    r.cam.start_exposure(e).unwrap();
    let ts = r.world.config().time_scale;
    r.world.advance(e.seconds / ts * 0.5);
    let st = r.cam.status().unwrap();
    assert_eq!(st.state, CameraState::Exposing);
    assert!(!st.image_ready);
    r.world.advance(e.seconds / ts * 0.5 + 0.001);
    assert!(r.cam.status().unwrap().image_ready);
    r.cam.download().unwrap()
}

fn unpark_and_point(r: &mut Rig, ha_h: f64, dec: f64) -> (f64, f64) {
    r.mount.unpark().unwrap();
    let ra = ra_at_ha(&mut r.mount, ha_h);
    r.mount.slew_to(ra, dec).unwrap();
    settle(r, 0.5, 200.0);
    (ra, dec)
}

// ───────────── montering ─────────────

#[test]
fn starts_parked_and_refuses_motion() {
    let mut r = rig(test_cfg());
    let st = r.mount.status().unwrap();
    assert!(st.parked && st.at_home && !st.tracking);
    assert!(matches!(
        r.mount.slew_to(3.0, 20.0),
        Err(DeviceError::Invalid(_))
    ));
    assert!(matches!(
        r.mount.move_axis(Axis::Ra, 1.0),
        Err(DeviceError::Invalid(_))
    ));
    assert!(matches!(
        r.mount.set_tracking(true),
        Err(DeviceError::Invalid(_))
    ));
    let mut other = SimMount::new(r.world.clone());
    assert!(matches!(other.status(), Err(DeviceError::NotConnected(_))));
    r.world.set_offline(DeviceKind::Mount, true);
    assert!(matches!(r.mount.status(), Err(DeviceError::Io(_))));
    r.world.set_offline(DeviceKind::Mount, false);
    assert!(r.mount.status().is_ok());
}

#[test]
fn slew_takes_finite_time_and_arrives() {
    let mut r = rig(test_cfg());
    r.mount.unpark().unwrap();
    // van de pool (theta 90, delta 90) naar uurhoek +2 u (30°), dec 20: de dec-as moet 70°
    // draaien, bij 4°/s is dat 17,5 s
    let ra = ra_at_ha(&mut r.mount, 2.0);
    assert_eq!(
        r.mount.destination_pier_side(ra, 20.0).unwrap(),
        PierSide::East
    );
    r.mount.slew_to(ra, 20.0).unwrap();
    r.world.advance(10.0);
    let st = r.mount.status().unwrap();
    assert!(st.slewing && !st.at_home);
    let t = 10.0 + settle(&mut r, 0.25, 60.0);
    assert!((17.25..=18.0).contains(&t), "aankomst na {t} s");
    let st = r.mount.status().unwrap();
    assert!(sep_deg(st.ra_h, st.dec_deg, ra, 20.0) < 1.0 / 3600.0);
    assert!(st.tracking);
    assert_eq!(st.pier_side, PierSide::East);
    // volgen houdt hem op het doel
    r.world.advance(600.0);
    let st = r.mount.status().unwrap();
    assert!(sep_deg(st.ra_h, st.dec_deg, ra, 20.0) < 1.0 / 3600.0);
}

#[test]
fn time_scale_speeds_up_slews() {
    let mut r = rig(SimConfig {
        time_scale: 10.0,
        ..test_cfg()
    });
    r.mount.unpark().unwrap();
    let ra = ra_at_ha(&mut r.mount, 2.0);
    r.mount.slew_to(ra, 20.0).unwrap();
    let t = settle(&mut r, 0.05, 10.0);
    assert!((1.7..=1.85).contains(&t), "aankomst na {t} s");
}

#[test]
fn tracking_off_lets_the_sky_drift() {
    let mut r = rig(test_cfg());
    let (ra, dec) = unpark_and_point(&mut r, 1.0, 40.0);
    r.mount.set_tracking(false).unwrap();
    let ha0 = r.mount.status().unwrap().sidereal_time_h.unwrap() - r.mount.status().unwrap().ra_h;
    r.world.advance(600.0);
    let st = r.mount.status().unwrap();
    let ha1 = st.sidereal_time_h.unwrap() - st.ra_h;
    assert!(((ha1 - ha0).rem_euclid(24.0)).min((ha0 - ha1).rem_euclid(24.0)) < 1e-6);
    let dra_deg = ((st.ra_h - ra).rem_euclid(24.0)) * 15.0;
    assert!(
        (dra_deg - 600.0 * SIDEREAL_DEG_S).abs() < 1e-3,
        "drift {dra_deg}°"
    );
    assert!((st.dec_deg - dec).abs() < 1e-9);
    assert!(!st.slewing);
}

#[test]
fn meridian_flip_model() {
    let mut r = rig(SimConfig {
        meridian_limit_deg: 15.0,
        ..test_cfg()
    });
    // net oost van de meridiaan: westkant van de pier (kijkt naar het oosten)
    let (ra, dec) = unpark_and_point(&mut r, -0.5, 30.0);
    assert_eq!(r.mount.status().unwrap().pier_side, PierSide::West);
    let rot0 = r.world.true_pointing().image_rotation_deg;
    // 45 min later: voorbij de meridiaan, nog steeds westkant en volgen
    r.world.advance(45.0 * 60.0);
    let st = r.mount.status().unwrap();
    assert!(st.tracking);
    assert_eq!(st.pier_side, PierSide::West);
    assert_eq!(
        r.mount.destination_pier_side(ra, dec).unwrap(),
        PierSide::East
    );
    assert_eq!(r.world.meridian_limit_stops(), 0);
    // na 0,5 u + 1 u (de grens van 15°) stopt het volgen
    r.world.advance(60.0 * 60.0);
    let st = r.mount.status().unwrap();
    assert!(!st.tracking, "volgt nog na de grens");
    assert_eq!(r.world.meridian_limit_stops(), 1);
    let ha = (st.sidereal_time_h.unwrap() - st.ra_h).rem_euclid(24.0);
    assert!((ha - 1.0).abs() < 0.01, "gestopt op uurhoek {ha} u");
    // opnieuw richten naar hetzelfde doel: flip naar de oostkant, beeld 180° gedraaid
    r.mount.slew_to(ra, dec).unwrap();
    settle(&mut r, 0.5, 200.0);
    let st = r.mount.status().unwrap();
    assert_eq!(st.pier_side, PierSide::East);
    assert!(sep_deg(st.ra_h, st.dec_deg, ra, dec) < 1.0 / 3600.0);
    let rot1 = r.world.true_pointing().image_rotation_deg;
    assert!((wrap180(rot1 - rot0).abs() - 180.0).abs() < 1e-9);
}

#[test]
fn park_and_home() {
    let mut r = rig(test_cfg());
    unpark_and_point(&mut r, 1.0, 10.0);
    r.mount.park().unwrap();
    assert!(!r.mount.status().unwrap().parked);
    settle(&mut r, 0.5, 100.0);
    let st = r.mount.status().unwrap();
    assert!(st.parked && !st.tracking);
    // geparkeerd: naar de pool, ra = lst - 6 u
    assert!((st.dec_deg - 90.0).abs() < 1e-9);
    r.mount.unpark().unwrap();
    r.mount.move_axis(Axis::Dec, -2.0).unwrap();
    r.world.advance(5.0);
    r.mount.abort_slew().unwrap();
    assert!((r.mount.status().unwrap().dec_deg - 80.0).abs() < 1e-6);
    r.mount.find_home().unwrap();
    settle(&mut r, 0.5, 100.0);
    assert!(r.mount.status().unwrap().at_home);
}

#[test]
fn sync_removes_pointing_error() {
    let mut r = rig(SimConfig {
        pointing_error_arcmin: (30.0, -20.0),
        ..test_cfg()
    });
    let (ra, dec) = unpark_and_point(&mut r, 1.5, 45.0);
    let tp = r.world.true_pointing();
    let err = sep_deg(tp.ra_deg / 15.0, tp.dec_deg, ra, dec) * 60.0;
    assert!(err > 20.0 && err < 40.0, "wijsfout {err}′");
    // de montering denkt dat hij goed staat
    let st = r.mount.status().unwrap();
    assert!(sep_deg(st.ra_h, st.dec_deg, ra, dec) < 1.0 / 3600.0);
    // "plate solve": sync op de werkelijke positie
    r.mount.sync_to(tp.ra_deg / 15.0, tp.dec_deg).unwrap();
    let st = r.mount.status().unwrap();
    assert!(sep_deg(st.ra_h, st.dec_deg, tp.ra_deg / 15.0, tp.dec_deg) < 1.0 / 3600.0);
    // nu klopt een nieuwe richtopdracht (zelfde pierzijde)
    let ra2 = ra_at_ha(&mut r.mount, 2.0);
    r.mount.slew_to(ra2, 50.0).unwrap();
    settle(&mut r, 0.5, 100.0);
    let tp = r.world.true_pointing();
    let err = sep_deg(tp.ra_deg / 15.0, tp.dec_deg, ra2, 50.0) * 3600.0;
    assert!(err < 2.0, "na sync nog {err}″ ernaast");
}

#[test]
fn pulse_guide_and_site() {
    let mut r = rig(test_cfg());
    unpark_and_point(&mut r, 1.0, 20.0);
    let d0 = r.mount.status().unwrap().dec_deg;
    r.mount.pulse_guide(GuideDirection::North, 1000).unwrap();
    let d1 = r.mount.status().unwrap().dec_deg;
    assert!(
        ((d1 - d0) * 3600.0 - 7.52).abs() < 0.05,
        "{}″",
        (d1 - d0) * 3600.0
    );
    r.mount.set_site(40.0, -3.0, 600.0).unwrap();
    let st = r.mount.status().unwrap();
    assert_eq!(st.site_lat_deg, Some(40.0));
    let t = start_time() + Duration::hours(1);
    r.mount.set_utc(t).unwrap();
    let st = r.mount.status().unwrap();
    assert!((st.utc.unwrap() - t).num_milliseconds().abs() < 1000);
}

// ───────────── catalogus ─────────────

#[test]
fn catalogue_is_deterministic_and_uniform() {
    let a = stars_in_cone(83.8, -5.4, 1.5);
    let b = stars_in_cone(83.8, -5.4, 1.5);
    assert_eq!(a, b);
    assert!(a.windows(2).all(|w| w[0].mag <= w[1].mag));
    // dichtheid: zelfde verwachting op de evenaar, middenbreedte en bij de pool
    let expected = STARS_PER_SQ_DEG * PI * 4.0; // straal 2°
    for (ra, dec) in [
        (10.0, 0.0),
        (200.0, 45.0),
        (300.0, -70.0),
        (0.0, 89.5),
        (123.0, -89.9),
    ] {
        let n = stars_in_cone(ra, dec, 2.0).len() as f64;
        assert!(
            (n / expected - 1.0).abs() < 0.12,
            "{n} sterren bij ({ra}, {dec}), verwacht {expected}"
        );
        for s in stars_in_cone(ra, dec, 2.0) {
            assert!(sep_deg(s.ra_deg / 15.0, s.dec_deg, ra / 15.0, dec) <= 2.0 + 1e-9);
        }
    }
    // beeldveld van een 6D op 731 mm: 2,8° × 1,9°, honderden sterren
    let n_field = stars_in_cone(150.0, 30.0, 3.4 / 2.0)
        .iter()
        .filter(|s| {
            let (x, y) = project(150.0, 30.0, 0.0, s.ra_deg, s.dec_deg).unwrap();
            x.abs().to_degrees() <= 1.4 && y.abs().to_degrees() <= 0.95
        })
        .count();
    assert!(
        (150..=450).contains(&n_field),
        "{n_field} sterren in het veld"
    );
    // ongeveer 2,8× zoveel sterren per magnitude
    let big = stars_in_cone(40.0, 20.0, 8.0);
    let n12 = big.iter().filter(|s| s.mag < 12.0).count() as f64;
    let n13 = big.iter().filter(|s| s.mag < 13.0).count() as f64;
    assert!((n13 / n12 - 2.8).abs() < 0.3, "verhouding {}", n13 / n12);
    // dezelfde sterren in een overlappende vraag
    let small = stars_in_cone(83.9, -5.3, 0.3);
    assert!(small.iter().all(|s| a.contains(s)));
}

// ───────────── camera ─────────────

/// Sterren in een beeld: (x, y, flux boven achtergrond), helderste eerst.
fn detect(f: &Frame, nsigma: f64) -> Vec<(f64, f64, f64)> {
    let (w, h) = (f.width as usize, f.height as usize);
    let mut v: Vec<u16> = f.data.iter().step_by(7).copied().collect();
    v.sort_unstable();
    let bg = v[v.len() / 2] as f64;
    let mut dev: Vec<f64> = v.iter().map(|&x| (x as f64 - bg).abs()).collect();
    dev.sort_by(|a, b| a.total_cmp(b));
    let sigma = dev[dev.len() / 2] * 1.4826;
    let px = |x: usize, y: usize| f.data[y * w + x] as f64 - bg;
    let mut out = Vec::new();
    for y in 4..h - 4 {
        for x in 4..w - 4 {
            let p = px(x, y);
            if p < nsigma * sigma {
                continue;
            }
            let mut is_max = true;
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    if (dx, dy) != (0, 0) {
                        let q = px((x as i32 + dx) as usize, (y as i32 + dy) as usize);
                        if q > p || (q == p && (dy < 0 || (dy == 0 && dx < 0))) {
                            is_max = false;
                        }
                    }
                }
            }
            // hete pixels zijn alleen: buren moeten ook licht hebben
            let neighbours = px(x + 1, y) + px(x - 1, y) + px(x, y + 1) + px(x, y - 1);
            if !is_max || neighbours < (2.0 * sigma).max(0.3 * p) {
                continue;
            }
            let (mut sx, mut sy, mut s) = (0.0, 0.0, 0.0);
            for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    let q = px((x as i32 + dx) as usize, (y as i32 + dy) as usize).max(0.0);
                    sx += q * dx as f64;
                    sy += q * dy as f64;
                    s += q;
                }
            }
            out.push((x as f64 + sx / s, y as f64 + sy / s, s));
        }
    }
    out.sort_by(|a, b| b.2.total_cmp(&a.2));
    out
}

/// Tweede moment (σ in pixels) rond een ster, achtergrond eraf.
fn width(f: &Frame, x: f64, y: f64, r: i32) -> f64 {
    let w = f.width as usize;
    let mut v: Vec<u16> = f.data.iter().step_by(7).copied().collect();
    v.sort_unstable();
    let bg = v[v.len() / 2] as f64;
    let (xi, yi) = (x.round() as i32, y.round() as i32);
    let (mut s, mut m2) = (0.0, 0.0);
    for dy in -r..=r {
        for dx in -r..=r {
            let (px, py) = (xi + dx, yi + dy);
            if px < 0 || py < 0 || px >= f.width as i32 || py >= f.height as i32 {
                continue;
            }
            let q = (f.data[py as usize * w + px as usize] as f64 - bg).max(0.0);
            let (ddx, ddy) = (px as f64 - x, py as f64 - y);
            s += q;
            m2 += q * (ddx * ddx + ddy * ddy);
        }
    }
    (m2 / s / 2.0).sqrt()
}

/// Onafhankelijke voorspelling van de pixelpositie (TAN-projectie) van een J2000-ster in een
/// 640×480-beeld bij deze werkelijke richting.
fn predict(tp: &TruePointing, ra2000: f64, dec2000: f64, t: DateTime<Utc>) -> (f64, f64) {
    let scale = tp.scale_arcsec / 3600.0 * PI / 180.0;
    let (cx, cy) = (319.5, 239.5);
    let rho = tp.image_rotation_deg.to_radians();
    let ap = ephem::apparent_place(ra2000, dec2000, t);
    let (a0, d0) = (tp.ra_deg.to_radians(), tp.dec_deg.to_radians());
    let (a, d) = (ap.ra.to_radians(), ap.dec.to_radians());
    let den = d.sin() * d0.sin() + d.cos() * d0.cos() * (a - a0).cos();
    let xi = d.cos() * (a - a0).sin() / den;
    let eta = (d.sin() * d0.cos() - d.cos() * d0.sin() * (a - a0).cos()) / den;
    let right = -xi * rho.cos() + eta * rho.sin();
    let up = xi * rho.sin() + eta * rho.cos();
    (cx + right / scale, cy - up / scale)
}

#[test]
fn stars_land_where_the_projection_says() {
    let mut r = rig(SimConfig {
        rotation_deg: 30.0,
        pointing_error_arcmin: (10.0, 5.0),
        ..test_cfg()
    });
    unpark_and_point(&mut r, 1.0, 35.0);
    let tp = r.world.true_pointing();
    let e = Exposure {
        seconds: 10.0,
        ..Exposure::default()
    };
    let t_mid = r.world.now() + Duration::seconds(5);
    let f = shoot(&mut r, &e);
    assert_eq!((f.width, f.height), (640, 480));
    let found = detect(&f, 8.0);
    assert!(found.len() >= 12, "maar {} sterren gevonden", found.len());

    let predicted: Vec<(f64, f64, f64)> = stars_in_cone(tp.ra2000_deg, tp.dec2000_deg, 1.0)
        .into_iter()
        .filter_map(|s| {
            let (x, y) = predict(&tp, s.ra_deg, s.dec_deg, t_mid);
            (x > 0.0 && y > 0.0 && x < 640.0 && y < 480.0).then_some((x, y, s.mag))
        })
        .collect();
    let mut checked = 0;
    for &(x, y, _) in found.iter().take(20) {
        let (best, d) = predicted
            .iter()
            .map(|p| (p, (p.0 - x).hypot(p.1 - y)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        // alleen sterren zonder buurman (anders schuift het zwaartepunt)
        let crowded = predicted
            .iter()
            .any(|p| p != best && (p.0 - best.0).hypot(p.1 - best.1) < 8.0 && p.2 < best.2 + 2.5);
        if crowded {
            continue;
        }
        assert!(
            d < 1.0,
            "ster op ({x:.2}, {y:.2}) {d:.2} px van de voorspelling"
        );
        checked += 1;
    }
    assert!(checked >= 10, "maar {checked} sterren vergeleken");
}

#[test]
fn north_is_up_without_rotation() {
    // controle van de afspraak: rotatie 0 aan de oostkant = noord boven, oost links
    let (x, up) = project(100.0, 20.0, 0.0, 100.0, 20.1).unwrap();
    assert!(x.abs() < 1e-12 && up > 0.0);
    let (right, _) = project(100.0, 20.0, 0.0, 100.1, 20.0).unwrap();
    assert!(right < 0.0, "oost moet links staan");
}

#[test]
fn defocus_widens_stars_with_minimum_at_best_focus() {
    let mut r = rig(test_cfg());
    unpark_and_point(&mut r, 1.0, 50.0);
    let best = r.world.best_focus();
    let b = r.world.config().backlash_steps as f64;
    // eerst ver naar binnen, dan steeds naar buiten (speling constant: echt = motor − speling)
    r.foc.move_to((best - 2000.0) as i32).unwrap();
    r.world.advance(30.0);
    let e = Exposure {
        seconds: 20.0,
        ..Exposure::default()
    };
    let mut widths = Vec::new();
    for d in [-120.0, -60.0, 0.0, 60.0, 120.0] {
        r.foc.move_to((best + b + d) as i32).unwrap();
        r.world.advance(5.0);
        assert!(!r.foc.status().unwrap().moving);
        assert!((r.world.focuser_real_position() - (best + d)).abs() < 1.0);
        let f = shoot(&mut r, &e);
        let w = f.width as usize;
        let stars: Vec<_> = detect(&f, 6.0)
            .into_iter()
            .filter(|s| {
                // geen verzadigde sterren
                let (x, y) = (s.0.round() as usize, s.1.round() as usize);
                (y - 1..=y + 1).all(|yy| (x - 1..=x + 1).all(|xx| f.data[yy * w + xx] < 12_000))
            })
            .take(5)
            .collect();
        assert!(stars.len() >= 3, "geen sterren bij {d}");
        let mean: f64 =
            stars.iter().map(|s| width(&f, s.0, s.1, 10)).sum::<f64>() / stars.len() as f64;
        widths.push(mean);
    }
    assert!(widths[0] > widths[1] && widths[1] > widths[2], "{widths:?}");
    assert!(widths[4] > widths[3] && widths[3] > widths[2], "{widths:?}");
}

#[test]
fn focuser_backlash_loses_steps_on_reversal() {
    let mut r = rig(SimConfig {
        backlash_steps: 80,
        focuser_start: 1000,
        ..test_cfg()
    });
    let b = 80.0;
    r.foc.move_to(2000).unwrap();
    r.world.advance(0.5);
    assert!(r.foc.status().unwrap().moving);
    r.world.advance(5.0);
    let st = r.foc.status().unwrap();
    assert_eq!(st.position, 2000);
    assert!(!st.moving);
    assert_eq!(r.world.focuser_real_position(), 2000.0 - b);
    // omkeren: eerst 80 stappen speling
    r.foc.move_to(1950).unwrap();
    r.world.advance(5.0);
    assert_eq!(r.world.focuser_real_position(), 1920.0);
    r.foc.move_to(1500).unwrap();
    r.world.advance(5.0);
    assert_eq!(r.world.focuser_real_position(), 1500.0);
    r.foc.move_to(1600).unwrap();
    r.world.advance(5.0);
    assert_eq!(r.world.focuser_real_position(), 1520.0);
    // halt stopt halverwege
    r.foc.move_to(5000).unwrap();
    r.world.advance(1.0);
    r.foc.halt().unwrap();
    let p = r.foc.status().unwrap().position;
    r.world.advance(5.0);
    assert_eq!(r.foc.status().unwrap().position, p);
    assert!(p > 1600 && p < 5000);
    assert!(r.foc.move_to(60_000).is_err());
}

#[test]
fn temperature_moves_best_focus_and_temp_comp_follows() {
    let mut r = rig(test_cfg());
    let b0 = r.world.best_focus();
    r.world.set_temperature(0.0);
    let b1 = r.world.best_focus();
    assert!((b0 - b1 - 80.0).abs() < 1e-9);
    r.foc.set_temp_comp(true).unwrap();
    let p0 = r.foc.status().unwrap().position;
    r.world.set_temperature(-5.0);
    r.world.advance(2.0);
    assert_eq!(r.foc.status().unwrap().position, p0 - 40);
}

#[test]
fn dark_frame_has_no_stars_but_hot_pixels() {
    let mut r = rig(SimConfig {
        hot_pixels_per_mpx: 500.0,
        ..test_cfg()
    });
    unpark_and_point(&mut r, 1.0, 40.0);
    let light = shoot(
        &mut r,
        &Exposure {
            seconds: 10.0,
            ..Exposure::default()
        },
    );
    let dark = shoot(
        &mut r,
        &Exposure {
            seconds: 10.0,
            light: false,
            ..Exposure::default()
        },
    );
    assert!(!dark.light);
    assert!(detect(&light, 8.0).len() > 10);
    let bias = r.world.config().bias_adu as f64;
    let mean = dark.data.iter().map(|&v| v as f64).sum::<f64>() / dark.data.len() as f64;
    assert!((mean - bias).abs() < 10.0, "gemiddelde {mean}");
    // hete pixels: op dezelfde plek in elk donkerbeeld
    let hot = |f: &Frame| -> Vec<usize> {
        f.data
            .iter()
            .enumerate()
            .filter(|(_, &v)| v as f64 > bias + 60.0)
            .map(|(i, _)| i)
            .collect()
    };
    let dark2 = shoot(
        &mut r,
        &Exposure {
            seconds: 10.0,
            light: false,
            ..Exposure::default()
        },
    );
    let (h1, h2) = (hot(&dark), hot(&dark2));
    assert!(h1.len() > 20, "{} hete pixels", h1.len());
    let common = h1.iter().filter(|i| h2.contains(i)).count();
    assert!(common as f64 > 0.8 * h1.len() as f64);
    // geen sterren: buiten de hete pixels (en hun buren) niets boven de ruis
    let w = dark.width as usize;
    let near_hot = |i: usize| {
        h1.iter()
            .chain(h2.iter())
            .any(|&j| (i % w).abs_diff(j % w) <= 1 && (i / w).abs_diff(j / w) <= 1)
    };
    let rn_adu = 6.25 / 0.71;
    let bright: Vec<usize> = dark
        .data
        .iter()
        .enumerate()
        .filter(|(i, &v)| v as f64 > bias + 6.0 * rn_adu && !near_hot(*i))
        .map(|(i, _)| i)
        .collect();
    assert!(
        bright.len() < 5,
        "{} heldere pixels in een donkerbeeld",
        bright.len()
    );
}

#[test]
fn bayer_pattern_and_saturation() {
    let mut r = rig(SimConfig {
        color: true,
        ..test_cfg()
    });
    unpark_and_point(&mut r, 1.0, 40.0);
    let caps = r.cam.caps().unwrap();
    assert_eq!(caps.sensor, SensorType::Rggb);
    assert!(matches!(caps.gain, GainMode::List(ref l) if l.len() == 7 && l[0] == "ISO 100"));
    r.world.set_sky_brightness(17.0);
    let f = shoot(
        &mut r,
        &Exposure {
            seconds: 30.0,
            ..Exposure::default()
        },
    );
    assert_eq!(f.sensor, SensorType::Rggb);
    let bias = r.world.config().bias_adu as f64;
    let (w, h) = (f.width as usize, f.height as usize);
    let mut sum = [0.0f64; 4];
    let mut n = [0.0f64; 4];
    for y in 0..h {
        for x in 0..w {
            let k = (y & 1) * 2 + (x & 1);
            sum[k] += f.data[y * w + x] as f64 - bias;
            n[k] += 1.0;
        }
    }
    let m: Vec<f64> = (0..4).map(|k| sum[k] / n[k]).collect();
    // lichtvervuiling is oranje: R > G > B, de twee G's gelijk
    assert!(m[0] > m[1] * 1.1 && m[1] > m[3] * 1.3, "{m:?}");
    assert!((m[1] / m[2] - 1.0).abs() < 0.03, "{m:?}");
    // deelbeeld op oneven x: patroon verschuift
    let sub = shoot(
        &mut r,
        &Exposure {
            seconds: 1.0,
            subframe: Some((101, 50, 200, 100)),
            ..Exposure::default()
        },
    );
    assert_eq!(
        (sub.width, sub.height, sub.bayer_offset),
        (200, 100, (1, 0))
    );
    // binning: mono-achtig, halve maat
    let binned = shoot(
        &mut r,
        &Exposure {
            seconds: 1.0,
            bin: 2,
            ..Exposure::default()
        },
    );
    assert_eq!(
        (binned.width, binned.height, binned.sensor),
        (320, 240, SensorType::Mono)
    );
    // verzadiging: heldere hemel en lang belichten
    r.world.set_sky_brightness(12.0);
    let f = shoot(
        &mut r,
        &Exposure {
            seconds: 120.0,
            gain: Some(6),
            ..Exposure::default()
        },
    );
    let max = *f.data.iter().max().unwrap();
    assert_eq!(max as u32, caps.max_adu);
    assert!(f.data.iter().filter(|&&v| v as u32 == caps.max_adu).count() > f.data.len() / 2);
}

#[test]
fn trails_when_not_tracking_and_clouds_dim() {
    let mut r = rig(test_cfg());
    unpark_and_point(&mut r, 1.0, 20.0);
    let e = Exposure {
        seconds: 5.0,
        ..Exposure::default()
    };
    let sharp = shoot(&mut r, &e);
    let flux_clear: f64 = detect(&sharp, 8.0).iter().take(5).map(|s| s.2).sum();
    r.mount.set_tracking(false).unwrap();
    let tp0 = r.world.true_pointing();
    let t0 = r.world.now();
    let trailed = shoot(
        &mut r,
        &Exposure {
            seconds: 60.0,
            ..Exposure::default()
        },
    );
    let tp1 = r.world.true_pointing();
    // 60 s × 15″/s × cos 20° ≈ 850″ ≈ 157 px lang spoor, van waar de ster begon tot waar hij eindigde
    let star = stars_in_cone(tp0.ra2000_deg, tp0.dec2000_deg, 1.0)
        .into_iter()
        .find(|s| {
            let (a, b) = (
                predict(&tp0, s.ra_deg, s.dec_deg, t0),
                predict(&tp1, s.ra_deg, s.dec_deg, t0),
            );
            [a, b]
                .iter()
                .all(|p| p.0 > 10.0 && p.1 > 10.0 && p.0 < 630.0 && p.1 < 470.0)
        })
        .expect("heldere ster in beeld");
    let p0 = predict(&tp0, star.ra_deg, star.dec_deg, t0);
    let p1 = predict(&tp1, star.ra_deg, star.dec_deg, t0);
    let len = (p1.0 - p0.0).hypot(p1.1 - p0.1);
    assert!((len - 157.0).abs() < 3.0, "spoor {len} px");
    let w = trailed.width as usize;
    let mut v: Vec<u16> = trailed.data.clone();
    v.sort_unstable();
    let bg = v[v.len() / 2] as f64;
    let along = |dy: f64| -> f64 {
        (10..=90)
            .map(|k| {
                let f = k as f64 / 100.0;
                let (x, y) = (p0.0 + (p1.0 - p0.0) * f, p0.1 + (p1.1 - p0.1) * f + dy);
                (-1..=1)
                    .map(|d| {
                        trailed.data[(y.round() as i64 + d) as usize * w + x.round() as usize]
                            as f64
                            - bg
                    })
                    .sum::<f64>()
            })
            .sum::<f64>()
            / 81.0
    };
    let (on, off) = (along(0.0), along(8.0));
    assert!(
        on > 30.0 && off.abs() < 0.25 * on,
        "op het spoor {on}, ernaast {off}"
    );
    r.mount.set_tracking(true).unwrap();
    r.world.set_clouds(0.8);
    let cloudy = shoot(&mut r, &e);
    let flux_cloud: f64 = detect(&cloudy, 8.0).iter().take(5).map(|s| s.2).sum();
    assert!(
        flux_cloud < 0.4 * flux_clear,
        "{flux_cloud} vs {flux_clear}"
    );
}

#[test]
fn frames_are_deterministic() {
    let take = || {
        let mut r = rig(test_cfg());
        unpark_and_point(&mut r, 1.0, 40.0);
        shoot(
            &mut r,
            &Exposure {
                seconds: 2.0,
                ..Exposure::default()
            },
        )
    };
    assert_eq!(take().data, take().data);
}

#[test]
fn exposure_validation_abort_and_stop() {
    let mut r = rig(test_cfg());
    assert!(r.cam.download().is_err());
    assert!(r
        .cam
        .start_exposure(&Exposure {
            seconds: -1.0,
            ..Exposure::default()
        })
        .is_err());
    assert!(r
        .cam
        .start_exposure(&Exposure {
            bin: 5,
            ..Exposure::default()
        })
        .is_err());
    assert!(r
        .cam
        .start_exposure(&Exposure {
            subframe: Some((600, 0, 100, 10)),
            ..Exposure::default()
        })
        .is_err());
    assert!(r
        .cam
        .start_exposure(&Exposure {
            gain: Some(9),
            ..Exposure::default()
        })
        .is_err());
    r.cam
        .start_exposure(&Exposure {
            seconds: 10.0,
            ..Exposure::default()
        })
        .unwrap();
    assert!(r.cam.start_exposure(&Exposure::default()).is_err());
    r.world.advance(5.0);
    assert!((r.cam.status().unwrap().progress.unwrap() - 0.5).abs() < 1e-6);
    r.cam.abort_exposure().unwrap();
    assert_eq!(r.cam.status().unwrap().state, CameraState::Idle);
    assert!(r.cam.download().is_err());
    r.cam
        .start_exposure(&Exposure {
            seconds: 10.0,
            ..Exposure::default()
        })
        .unwrap();
    r.world.advance(3.0);
    r.cam.stop_exposure().unwrap();
    assert!(r.cam.status().unwrap().image_ready);
    let f = r.cam.download().unwrap();
    assert!((f.exposure_s - 3.0).abs() < 1e-6);
    assert!(matches!(
        r.cam.set_cooler(true, Some(-10.0)),
        Err(DeviceError::NotSupported(_))
    ));
}

#[test]
fn filter_wheel_takes_time_and_shifts_focus() {
    let mut r = rig(test_cfg());
    let st = r.fw.status().unwrap();
    assert_eq!(st.names, ["L", "R", "G", "B", "Ha", "OIII", "SII"]);
    assert_eq!(st.position, Some(0));
    let b0 = r.world.best_focus();
    r.fw.set_position(4).unwrap();
    r.world.advance(0.5);
    assert_eq!(r.fw.status().unwrap().position, None);
    r.world.advance(0.6);
    assert_eq!(r.fw.status().unwrap().position, Some(4));
    assert!((r.world.best_focus() - b0 - 40.0).abs() < 1e-9);
    assert!(r.fw.set_position(7).is_err());
}

/// Rendertijd van een volledig 6D-beeld; draai met
/// `cargo test --release -p nachtwacht-devices -- --ignored --nocapture full_frame`.
#[test]
#[ignore]
fn full_frame_render_time() {
    let cfg = SimConfig {
        clock: SimClock::manual(start_time()),
        ..SimConfig::default()
    };
    let mut r = rig(cfg);
    unpark_and_point(&mut r, 1.0, 30.0);
    for _ in 0..3 {
        r.cam
            .start_exposure(&Exposure {
                seconds: 60.0,
                ..Exposure::default()
            })
            .unwrap();
        r.world.advance(61.0);
        let t = std::time::Instant::now();
        let f = r.cam.download().unwrap();
        println!(
            "{}×{} in {:.0} ms",
            f.width,
            f.height,
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
}

#[test]
fn running_clock_starts_at_a_fixed_time_and_keeps_going() {
    let c = SimClock::running_from(start_time());
    let t0 = c.now();
    assert!(t0 >= start_time() && t0 - start_time() < Duration::seconds(1));
    // niet te verzetten, wel doorlopend
    c.advance(3600.0);
    c.set(start_time() + Duration::days(3));
    std::thread::sleep(std::time::Duration::from_millis(20));
    let t1 = c.now();
    assert!(t1 > t0 && t1 - start_time() < Duration::seconds(1), "{t1}");
    // een wereld op deze klok begint op dat tijdstip
    let w = World::new(SimConfig {
        clock: c,
        ..test_cfg()
    });
    assert!(w.now() - start_time() < Duration::seconds(1));
}

// ───────────────────────────── Oefenmodus: wereld en geleiden ─────────────────────────────

/// Een wereld met een handmatige klok, ontparkeerd en volgend op een ster in het zuidoosten.
fn practice_world(cfg: SimConfig) -> (World, SimMount) {
    let start = Utc.with_ymd_and_hms(2026, 1, 15, 21, 0, 0).unwrap();
    let w = World::new(SimConfig {
        clock: SimClock::manual(start),
        pointing_error_arcmin: (0.0, 0.0),
        sensor_width: 300,
        sensor_height: 200,
        ..cfg
    });
    let mut m = SimMount::new(w.clone());
    m.connect().unwrap();
    m.unpark().unwrap();
    m.slew_to(5.5, 10.0).unwrap();
    for _ in 0..200 {
        w.advance(1.0);
    }
    assert!(!m.status().unwrap().slewing);
    (w, m)
}

fn sep_arcsec(a: TruePointing, b: TruePointing) -> f64 {
    frame::ang_sep(a.ra_deg, a.dec_deg, b.ra_deg, b.dec_deg) * 3600.0
}

#[test]
fn guiding_removes_the_periodic_error_and_follows_dithers() {
    let (w, _m) = practice_world(SimConfig {
        periodic_error: (15.0, 600.0),
        polar_error_arcmin: (10.0, 10.0),
        ..SimConfig::default()
    });
    let spread = |w: &World| {
        let a = w.true_pointing();
        let mut worst = 0.0f64;
        for _ in 0..30 {
            w.advance(20.0);
            worst = worst.max(sep_arcsec(a, w.true_pointing()));
        }
        worst
    };
    let free = spread(&w);
    assert!(free > 10.0, "zonder geleiden loopt de ster weg: {free}″");
    w.set_guiding(Some(((0.0, 0.0), 0.5)));
    w.advance(1.0);
    let guided = spread(&w);
    assert!(guided < 0.5, "met geleiden staat hij stil: {guided}″");
    // dither van 12″ in declinatie
    let a = w.true_pointing();
    w.set_guiding(Some(((0.0, 12.0), 0.5)));
    w.advance(2.0);
    let b = w.true_pointing();
    assert!(((b.dec_deg - a.dec_deg) * 3600.0 - 12.0).abs() < 0.3);
    // na het stoppen springt er niets
    w.set_guiding(None);
    assert!(sep_arcsec(b, w.true_pointing()) < 0.5);
}

#[test]
fn slewing_moves_the_lock_position() {
    let (w, mut m) = practice_world(SimConfig::default());
    w.set_guiding(Some(((0.0, 0.0), 0.5)));
    w.advance(1.0);
    m.slew_to(6.5, 30.0).unwrap();
    for _ in 0..120 {
        w.advance(1.0);
    }
    let st = m.status().unwrap();
    assert!(!st.slewing);
    assert!((st.dec_deg - 30.0).abs() < 0.01, "{}", st.dec_deg);
}

#[test]
fn lens_cap_clouds_and_cooling() {
    let (w, _m) = practice_world(SimConfig::default());
    let mut c = SimCamera::new(w.clone());
    c.connect().unwrap();
    let mean = |c: &mut SimCamera| {
        c.start_exposure(&Exposure {
            seconds: 30.0,
            ..Exposure::default()
        })
        .unwrap();
        w.advance(31.0);
        let f = c.download().unwrap();
        f.data.iter().map(|v| *v as f64).sum::<f64>() / f.data.len() as f64
    };
    assert!(w.guide_star_visible());
    let open = mean(&mut c);
    w.set_lens_cap(true);
    assert!(!w.guide_star_visible());
    let capped = mean(&mut c);
    assert!(open > capped + 25.0, "{open} {capped}");
    assert!((capped - 2048.0).abs() < 20.0, "alleen bias: {capped}");
    w.set_lens_cap(false);
    // een wolkenband: helder, dicht, weer helder
    w.pass_clouds(0.9, 20.0);
    w.advance(600.0);
    assert!(w.clouds_now() > 0.85);
    assert!(!w.guide_star_visible());
    w.advance(700.0);
    assert_eq!(w.clouds_now(), 0.0);
    assert!(w.guide_star_visible());
    // afkoelen verschuift de beste focus
    let best = w.best_focus();
    w.set_temp_drift(-2.0);
    w.advance(3600.0);
    assert!((w.config().temperature_c - 8.0).abs() < 0.05);
    assert!((best - w.best_focus() - 16.0).abs() < 1.0);
}

#[test]
fn reset_starts_over_for_devices_that_are_already_connected() {
    let (w, mut m) = practice_world(SimConfig::default());
    let cfg = w.config();
    w.set_offline(DeviceKind::Camera, true);
    w.reset(SimConfig {
        polar_error_arcmin: (20.0, -10.0),
        ..cfg
    });
    assert!(m.status().unwrap().parked);
    assert_eq!(w.polar_error_arcmin(), (20.0, -10.0));
    assert!(!w.is_offline(DeviceKind::Camera));
}

/// Een hemel met één ster en een heldere vlek naar het noordoosten.
struct OneBlob;

impl SimSky for OneBlob {
    fn stars(&self, ra: f64, dec: f64, _r: f64) -> Vec<SimStar> {
        vec![SimStar {
            ra_deg: ra,
            dec_deg: dec,
            mag: 9.0,
            bv: 0.6,
        }]
    }
    fn glow(&self, ra: f64, dec: f64, r: f64) -> Option<std::sync::Arc<Glow>> {
        let size = 200usize;
        let deg_per_px = 2.0 * r / size as f64;
        // 0,1° naar het noorden en 0,1° naar het oosten
        let off = 0.1 / deg_per_px;
        let (u0, v0) = (99.5 - off, 99.5 - off);
        let rgb = (0..size * size)
            .map(|i| {
                let (u, v) = ((i % size) as f64, (i / size) as f64);
                [if (u - u0).hypot(v - v0) < 0.03 / deg_per_px {
                    40.0
                } else {
                    0.0
                }; 3]
            })
            .collect();
        Some(std::sync::Arc::new(Glow {
            ra_deg: ra,
            dec_deg: dec,
            size,
            deg_per_px,
            rgb,
        }))
    }
}

#[test]
fn glow_lands_where_the_sky_says_it_is() {
    for rotation in [0.0, 90.0] {
        let (w, _m) = practice_world(SimConfig {
            pixel_um: 40.0, // 11,3″ per pixel: 0,94° × 0,63°
            color: false,
            rotation_deg: rotation,
            sky: Some(SkySource(std::sync::Arc::new(OneBlob))),
            ..SimConfig::default()
        });
        let mut c = SimCamera::new(w.clone());
        c.connect().unwrap();
        c.start_exposure(&Exposure {
            seconds: 10.0,
            ..Exposure::default()
        })
        .unwrap();
        w.advance(11.0);
        let f = c.download().unwrap();
        let tp = w.true_pointing();
        // zwaartepunt van wat ver boven de achtergrond ligt, zonder de ster in het midden
        let back = f.data[0] as f64;
        let (mut sx, mut sy, mut s) = (0.0, 0.0, 0.0);
        for (i, v) in f.data.iter().enumerate() {
            let (x, y) = ((i % 300) as f64, (i / 300) as f64);
            let d = *v as f64 - back;
            if d > 400.0 && (x - 149.5).hypot(y - 99.5) > 12.0 {
                sx += x;
                sy += y;
                s += 1.0;
            }
        }
        assert!(s > 100.0, "vlek niet gevonden ({s} pixels)");
        let (ra, dec) = nachtwacht_core::sky::deproject(tp.ra2000_deg, tp.dec2000_deg, 0.1, 0.1);
        let a = nachtwacht_core::ephem::apparent_place(ra, dec, w.now());
        let (r, up) =
            frame::project(tp.ra_deg, tp.dec_deg, tp.image_rotation_deg, a.ra, a.dec).unwrap();
        let k = 206_264.806 / tp.scale_arcsec;
        let want = (149.5 + r * k, 99.5 - up * k);
        let got = (sx / s, sy / s);
        assert!(
            (want.0 - got.0).hypot(want.1 - got.1) < 1.0,
            "draaiing {rotation}: verwacht {want:?}, gemeten {got:?}"
        );
    }
}

#[test]
fn guide_link_loses_the_star_behind_clouds_and_finds_it_again() {
    let start = Utc.with_ymd_and_hms(2026, 1, 15, 21, 0, 0).unwrap();
    let w = World::new(SimConfig {
        clock: SimClock::scaled(start, 1.0),
        ..SimConfig::default()
    });
    let mut m = SimMount::new(w.clone());
    m.connect().unwrap();
    m.unpark().unwrap();
    m.set_tracking(true).unwrap();
    let link = guide::GuideLink::start(w.clone(), 3.9).unwrap();
    let settle = |f: &dyn Fn(&crate::phd2::fake::FakeState) -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < end {
            // korte opnames: de klok van de nep-PHD2 loopt hier op gewone snelheid
            if link.phd2().with(|s| {
                s.exposure_ms = 10;
                f(s)
            }) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    };
    use crate::phd2::{Guider, GuidingSettings, Phd2Client, Phd2Options};
    let client = std::sync::Arc::new(Phd2Client::connect(Phd2Options {
        host: "127.0.0.1".into(),
        port: link.port(),
        ..Phd2Options::default()
    }));
    let g = Guider::new(
        client.clone(),
        GuidingSettings {
            settle_time_s: 0.0,
            ..GuidingSettings::default()
        },
    );
    let c = Default::default();
    client
        .wait_status(std::time::Duration::from_secs(10), &c, |s| {
            s.connected() && s.state_known
        })
        .unwrap();
    assert!(settle(&|s| s.find_star_ok));
    g.start_with_settings(&c).unwrap();
    assert!(settle(&|s| s.app == AppStateOf::Guiding));
    w.set_clouds(1.0);
    assert!(settle(&|s| s.app == AppStateOf::LostLock && !s.find_star_ok));
    w.set_clouds(0.0);
    assert!(settle(&|s| s.app == AppStateOf::Guiding));
    g.close();
}

use crate::phd2::AppState as AppStateOf;
