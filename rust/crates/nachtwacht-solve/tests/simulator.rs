//! Van begin tot eind: de simulatorcamera maakt een opname (Bayer, ruis, hete pixels,
//! wijsfout en camerahoek) en de solver vindt waar de telescoop werkelijk staat.

use std::time::Instant;

use chrono::{TimeZone, Utc};
use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimMount, World};
use nachtwacht_devices::{Camera, Device, Exposure, Mount};
use nachtwacht_solve::coords::{jnow_to_j2000, separation_deg};
use nachtwacht_solve::{solve_frame, Hints, PositionHint, ScaleHint, SimCatalog, SolveOptions};

struct Shot {
    frame: nachtwacht_devices::Frame,
    truth: nachtwacht_devices::sim::TruePointing,
    /// Wat de montering meldt (JNow, graden).
    reported: (f64, f64),
    when: chrono::DateTime<Utc>,
}

fn shoot(cfg: SimConfig, ha_h: f64, dec: f64, seconds: f64) -> Shot {
    let world = World::new(cfg);
    let mut mount = SimMount::new(world.clone());
    let mut cam = SimCamera::new(world.clone());
    mount.connect().unwrap();
    cam.connect().unwrap();
    mount.unpark().unwrap();
    let lst = mount.status().unwrap().sidereal_time_h.unwrap();
    mount.slew_to((lst - ha_h).rem_euclid(24.0), dec).unwrap();
    let mut t = 0.0;
    while mount.status().unwrap().slewing {
        world.advance(0.5);
        t += 0.5;
        assert!(t < 300.0);
    }
    world.advance(2.0);
    let st = mount.status().unwrap();
    let reported = (st.ra_h * 15.0, st.dec_deg);
    let truth = world.true_pointing();
    let when = world.now();
    cam.start_exposure(&Exposure {
        seconds,
        ..Exposure::default()
    })
    .unwrap();
    world.advance(seconds + 0.01);
    let frame = cam.download().unwrap();
    Shot {
        frame,
        truth,
        reported,
        when,
    }
}

fn check(shot: &Shot, hint_radius: f64) -> f64 {
    check_with(shot, hint_radius, &SolveOptions::default())
}

fn check_with(shot: &Shot, hint_radius: f64, opts: &SolveOptions) -> f64 {
    let cfg_scale = shot.truth.scale_arcsec * shot.frame.bin as f64;
    // de montering denkt JNow; de solver werkt in J2000
    let (ra, dec) = jnow_to_j2000(shot.reported.0, shot.reported.1, shot.when);
    let hints = Hints {
        position: Some(PositionHint {
            ra_deg: ra,
            dec_deg: dec,
            radius_deg: hint_radius,
        }),
        scale: Some(ScaleHint::new(cfg_scale * 1.02, 0.05)),
    };
    let t0 = Instant::now();
    let sol = solve_frame(&shot.frame, &hints, &SimCatalog, opts).unwrap();
    let dt = t0.elapsed().as_secs_f64();
    let err = separation_deg(
        sol.ra_deg,
        sol.dec_deg,
        shot.truth.ra2000_deg,
        shot.truth.dec2000_deg,
    ) * 3600.0;
    // de beeldhoek van de simulator geldt in JNow: een punt 0,1° "boven" het midden naar
    // J2000 omrekenen en daar de positiehoek meten
    let up = nachtwacht_solve::wcs::Tangent::new(shot.truth.ra_deg, shot.truth.dec_deg).deproject(
        0.1 * shot.truth.image_rotation_deg.to_radians().sin(),
        0.1 * shot.truth.image_rotation_deg.to_radians().cos(),
    );
    let up2000 = jnow_to_j2000(up.0, up.1, shot.when);
    let rot2000 = nachtwacht_solve::coords::position_angle_deg(
        shot.truth.ra2000_deg,
        shot.truth.dec2000_deg,
        up2000.0,
        up2000.1,
    );
    let drot = (sol.rotation_deg - rot2000 + 540.0).rem_euclid(360.0) - 180.0;
    eprintln!(
        "{}×{}: {dt:.2} s, midden {err:.2}″ van de waarheid, draaiing {:.3}° (waar {rot2000:.3}°), schaal {:.3}″/px, {} sterren, rms {:.2}″",
        shot.frame.width,
        shot.frame.height,
        sol.rotation_deg,
        sol.scale_arcsec,
        sol.matched,
        sol.rms_arcsec
    );
    assert!(err < 2.0 * cfg_scale, "{err}″");
    assert!(drot.abs() < 0.03, "{drot}°");
    assert!((sol.scale_arcsec / cfg_scale - 1.0).abs() < 0.002);
    assert!(!sol.mirrored);
    dt
}

/// Een 6D-veld (zelfde veld en schaal), maar met de helft van de pixels zodat het in debug
/// snel genoeg tekent: Bayer-mozaïek, 30 s, wijsfout 25′, camera 25° gedraaid.
#[test]
fn solves_a_simulator_frame() {
    let cfg = SimConfig {
        clock: SimClock::manual(Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()),
        sensor_width: 2736,
        sensor_height: 1824,
        pixel_um: 13.08,
        pointing_error_arcmin: (25.0, -15.0),
        rotation_deg: 25.0,
        ..SimConfig::default()
    };
    let shot = shoot(cfg, 1.5, 35.0, 30.0);
    check(&shot, 3.0);
    // ook met extra verkleinen (sterren zoeken op 1368 × 912)
    let opts = SolveOptions {
        downsample: 2,
        ..SolveOptions::default()
    };
    check_with(&shot, 3.0, &opts);
}

/// De echte 6D-opname (5472 × 3648, 20 MP, Bayer) met de positie 4° ernaast: meet de tijd
/// van sterren zoeken plus oplossen.
#[test]
#[ignore]
fn full_6d_frame_timing() {
    for (i, (ha, dec, rot)) in [(1.5, 35.0, 25.0), (-2.0, 70.0, 200.0), (0.5, -10.0, 95.0)]
        .into_iter()
        .enumerate()
    {
        let cfg = SimConfig {
            clock: SimClock::manual(Utc.with_ymd_and_hms(2026, 1, 15, 22, 0, 0).unwrap()),
            pointing_error_arcmin: (180.0, -170.0),
            rotation_deg: rot,
            seed: i as u64 + 3,
            ..SimConfig::default()
        };
        let shot = shoot(cfg, ha, dec, 60.0);
        let dt = check(&shot, 5.0);
        assert!(dt < 5.0, "{dt} s");
    }
}

/// De oefenhemel zonder sterrencatalogus en zonder internet: ook dan moet een opname op te
/// lossen zijn, met een getekend stelsel midden in beeld.
#[test]
fn practice_sky_without_a_star_catalogue_is_solvable() {
    use nachtwacht_devices::sim::SkySource;
    use nachtwacht_solve::practice::{InventedCatalog, PracticeSky};
    use nachtwacht_solve::service::{OpticsHint, SolveService, SolveSettings};
    use std::sync::Arc;
    // bij deze uurhoek hoort een RA; M31 staat op +41, de lege hemel ernaast op +20
    for (name, ra_h, dec) in [("M31", 0.712, 41.27), ("leeg", 2.9, 20.0)] {
        let base = SimConfig::default();
        let pixel_um = base.pixel_um * base.sensor_width as f64 / 2736.0;
        let cfg = SimConfig {
            clock: SimClock::manual(Utc.with_ymd_and_hms(2026, 12, 21, 17, 40, 0).unwrap()),
            sensor_width: 2736,
            sensor_height: 1826,
            pixel_um,
            sky: Some(SkySource(Arc::new(PracticeSky::new(
                Arc::new(InventedCatalog),
                None,
                false,
            )))),
            pointing_error_arcmin: (14.0, -9.0),
            seeing_arcsec: 2.2,
            shading: Some((0.3, 4)),
            polar_error_arcmin: (0.8, -0.6),
            refraction: true,
            periodic_error: (6.0, 600.0),
            realistic_defocus: true,
            obstruction: 0.3,
            rotation_deg: 8.0,
            focuser_start: base.best_focus,
            ..base.clone()
        };
        let lst = {
            let w = World::new(cfg.clone());
            let mut m = SimMount::new(w);
            m.connect().unwrap();
            m.status().unwrap().sidereal_time_h.unwrap()
        };
        let shot = shoot(cfg, lst - ra_h, dec, 5.0);
        // zoals de app het doet, met de standaardinstellingen
        let set = SolveSettings::default();
        let rec = SolveService::new(Arc::new(InventedCatalog))
            .solve_frame(
                &shot.frame,
                Some(jnow_to_j2000(shot.reported.0, shot.reported.1, shot.when)),
                &OpticsHint {
                    focal_mm: base.focal_length_mm,
                    pixel_um,
                },
                &set,
                &set.solve_options(&Default::default(), None),
            )
            .unwrap();
        assert!(!rec.solution.blind, "{name}");
        let off = separation_deg(
            rec.solution.ra_deg,
            rec.solution.dec_deg,
            shot.truth.ra2000_deg,
            shot.truth.dec2000_deg,
        );
        assert!(off * 3600.0 < 8.0, "{name}: {off}");
        assert!(
            rec.solution.matched > 100,
            "{name}: {}",
            rec.solution.matched
        );
    }
}
