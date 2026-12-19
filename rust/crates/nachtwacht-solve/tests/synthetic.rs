//! Oplossen van synthetische velden uit de simulatorcatalogus (geen download nodig).

mod common;

use std::time::Instant;

use common::{make_field, max_error_arcsec, FieldSpec, Rng};
use nachtwacht_solve::{
    solve, CancelToken, Hints, PositionHint, ScaleHint, SimCatalog, SolveError, SolveOptions,
    StarField,
};

fn hinted(spec: &FieldSpec, off_deg: f64, radius: f64, rng: &mut Rng) -> Hints {
    let pa = rng.f() * 360.0;
    let t = nachtwacht_solve::wcs::Tangent::new(spec.ra, spec.dec);
    let (ra, dec) = t.deproject(
        off_deg * pa.to_radians().sin(),
        off_deg * pa.to_radians().cos(),
    );
    Hints {
        position: Some(PositionHint {
            ra_deg: ra,
            dec_deg: dec,
            radius_deg: radius,
        }),
        scale: Some(ScaleHint::new(
            spec.scale * (1.0 + 0.03 * (rng.f() - 0.5)),
            0.05,
        )),
    }
}

#[test]
fn solves_a_clean_6d_field_near_the_hint() {
    let spec = FieldSpec::canon_6d(83.82, -5.39);
    let (field, truth) = make_field(&SimCatalog, &spec, 1);
    let mut rng = Rng(5);
    let hints = hinted(&spec, 2.0, 5.0, &mut rng);
    let t = Instant::now();
    let sol = solve(&field, &hints, &SimCatalog, &SolveOptions::default()).unwrap();
    let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
    eprintln!(
        "{:.2?}: {} sterren, rms {:.2}″, fout {:.2}″, vakken {}",
        t.elapsed(),
        sol.matched,
        sol.rms_arcsec,
        err,
        sol.patches
    );
    assert!(err < 1.0, "{err}");
    assert!((sol.scale_arcsec - spec.scale).abs() < 0.002);
    assert!(!sol.mirrored && !sol.blind);
    assert!(sol.rotation_deg < 0.05 || sol.rotation_deg > 359.95);
}

/// Veel velden met ontbrekende en valse sterren, willekeurige draaiing, spiegeling, schaal
/// en een geschatte positie die er tot 5° naast zit.
#[test]
fn statistics_over_many_random_fields() {
    let n = std::env::var("NACHTWACHT_SOLVE_N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let mut rng = Rng(2026);
    let (mut ok, mut worst_t, mut total_t) = (0, 0.0f64, 0.0f64);
    let mut fails = vec![];
    for i in 0..n {
        let ra = rng.f() * 360.0;
        let dec = (2.0 * rng.f() - 1.0).asin().to_degrees();
        let mut spec = FieldSpec::canon_6d(ra, dec);
        spec.rotation = rng.f() * 360.0;
        spec.mirrored = rng.f() < 0.3;
        spec.scale *= 0.9 + 0.2 * rng.f();
        spec.missing = 0.3 + 0.2 * rng.f();
        // diepte zo dat er 30 tot 150 echte sterren in het veld staan (vóór het wegvallen);
        // de simulatorhemel telt 60 sterren per vierkante graad tot magnitude 14, ×2,8 per
        // magnitude
        let area = 5.3 * (spec.scale / 1.845).powi(2);
        let want = 30.0 + 120.0 * rng.f();
        spec.mag_limit = 14.0 + (want / (60.0 * area)).log10() / 0.447;
        spec.false_stars = (rng.f() * 0.3 * want * (1.0 - spec.missing)) as usize;
        spec.distortion_px = 4.0 * (rng.f() - 0.5);
        spec.saturate_mag = if rng.f() < 0.5 { 8.0 + rng.f() } else { 0.0 };
        let (field, truth) = make_field(&SimCatalog, &spec, i as u64 + 1);
        let off = 5.0 * rng.f().sqrt();
        let hints = hinted(&spec, off, 5.5, &mut rng);
        if std::env::var("NACHTWACHT_SOLVE_ONLY").is_ok_and(|v| v != i.to_string()) {
            continue;
        }
        let opts = SolveOptions {
            blind_fallback: false,
            ..SolveOptions::default()
        };
        let t = Instant::now();
        let r = solve(&field, &hints, &SimCatalog, &opts);
        let dt = t.elapsed().as_secs_f64();
        worst_t = worst_t.max(dt);
        total_t += dt;
        match r {
            Ok(sol) => {
                let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
                if err < 5.0 + spec.distortion_px.abs() * spec.scale
                    && sol.mirrored == spec.mirrored
                {
                    ok += 1;
                } else {
                    fails.push(format!(
                        "{i}: fout {err:.1}″, schaal {:.4}, draai {:.2}, {} sterren, rms {:.2}, gespiegeld {} {spec:?}",
                        sol.scale_arcsec, sol.rotation_deg, sol.matched, sol.rms_arcsec, sol.mirrored
                    ));
                }
            }
            Err(e) => fails.push(format!(
                "{i}: {e:?} ({} sterren) {spec:?}",
                field.stars.len()
            )),
        }
    }
    eprintln!(
        "{ok}/{n} goed; gemiddeld {:.2} s, langzaamst {:.2} s",
        total_t / n as f64,
        worst_t
    );
    for f in fails.iter().take(10) {
        eprintln!("{f}");
    }
    assert!(ok as f64 >= 0.97 * n as f64, "{ok}/{n}");
}

#[test]
fn clean_errors_for_hopeless_input() {
    let few = StarField {
        stars: (0..4)
            .map(|i| nachtwacht_solve::ImageStar {
                x: 100.0 * i as f64,
                y: 50.0,
                flux: 1.0,
            })
            .collect(),
        width: 1000,
        height: 800,
    };
    let e = solve(
        &few,
        &Hints::default(),
        &SimCatalog,
        &SolveOptions::default(),
    )
    .unwrap_err();
    assert!(
        matches!(e, SolveError::TooFewStars { found: 4, .. }),
        "{e:?}"
    );
    assert!(e.to_string().contains("sterren") || e.to_string().contains("stars"));

    // ruis: willekeurige punten, niets te vinden
    let mut rng = Rng(3);
    let noise = StarField {
        stars: (0..80)
            .map(|_| nachtwacht_solve::ImageStar {
                x: rng.f() * 5471.0,
                y: rng.f() * 3647.0,
                flux: rng.f(),
            })
            .collect(),
        width: 5472,
        height: 3648,
    };
    let hints = Hints {
        position: Some(PositionHint {
            ra_deg: 10.0,
            dec_deg: 10.0,
            radius_deg: 3.0,
        }),
        scale: Some(ScaleHint::new(1.85, 0.05)),
    };
    let opts = SolveOptions {
        blind_fallback: false,
        ..SolveOptions::default()
    };
    let e = solve(&noise, &hints, &SimCatalog, &opts).unwrap_err();
    assert_eq!(e, SolveError::NoMatch);

    // afgebroken voordat hij begint
    let spec = FieldSpec::canon_6d(200.0, 40.0);
    let (field, _) = make_field(&SimCatalog, &spec, 9);
    let cancel = CancelToken::new();
    cancel.cancel();
    let opts = SolveOptions {
        cancel,
        ..SolveOptions::default()
    };
    let e = solve(&field, &Hints::default(), &SimCatalog, &opts).unwrap_err();
    assert_eq!(e, SolveError::Cancelled);

    // tijd op: blind zonder schaal kan niet in 1 ms
    let opts = SolveOptions {
        timeout: std::time::Duration::from_millis(1),
        ..SolveOptions::default()
    };
    let e = solve(&field, &Hints::default(), &SimCatalog, &opts).unwrap_err();
    assert!(matches!(e, SolveError::Timeout { .. }), "{e:?}");
}

/// Hoekvervorming van een snelle Newton (tot 15 pixels in de hoeken) en een geschatte
/// positie die er bijna 5° naast zit.
#[test]
fn tolerates_corner_distortion() {
    let mut rng = Rng(77);
    for (i, d) in [-15.0, -8.0, 8.0, 15.0].into_iter().enumerate() {
        let mut spec = FieldSpec::canon_6d(30.0 + 70.0 * i as f64, 50.0 - 30.0 * i as f64);
        spec.distortion_px = d;
        spec.rotation = 90.0 * i as f64 + 10.0;
        spec.missing = 0.3;
        spec.false_stars = 10;
        let (field, truth) = make_field(&SimCatalog, &spec, 100 + i as u64);
        let hints = hinted(&spec, 4.8, 5.0, &mut rng);
        let sol = solve(&field, &hints, &SimCatalog, &SolveOptions::default()).unwrap();
        // in het midden klopt hij goed, in de hoeken zit de vervorming
        let (ra, dec) = truth.pixel_to_sky(2735.5, 1823.5);
        let c = nachtwacht_solve::coords::separation_deg(ra, dec, sol.ra_deg, sol.dec_deg) * 3600.0;
        let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
        eprintln!(
            "vervorming {d} px: midden {c:.2}″, hoeken {err:.1}″, rms {:.2}″, {} sterren",
            sol.rms_arcsec, sol.matched
        );
        assert!(c < 3.0, "{c}");
        assert!(err < d.abs() * spec.scale * 1.5 + 3.0, "{err}");
    }
}

/// Zonder positie (blind, hele hemel) met bekende schaal, en met positie maar zonder schaal.
/// Een 6D met een 300 mm-lens (4,5″/px, 6,8° × 4,6°): minder vakken, dus ook snel genoeg
/// voor CI; de 6D op 731 mm staat in `blind_6d_timing` (`--ignored`).
#[test]
fn blind_and_unknown_scale() {
    let mut spec = FieldSpec::canon_6d(250.0, -35.0);
    spec.scale = 4.5;
    spec.mag_limit = 11.0;
    spec.rotation = 33.0;
    spec.missing = 0.3;
    let (field, truth) = make_field(&SimCatalog, &spec, 4242);
    let progress_calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let pc = progress_calls.clone();
    let opts = SolveOptions {
        progress: Some(std::sync::Arc::new(
            move |_p: &nachtwacht_solve::SolveProgress| {
                pc.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            },
        )),
        ..SolveOptions::default()
    };
    let hints = Hints {
        position: None,
        scale: Some(ScaleHint::new(4.4, 0.05)),
    };
    let t = Instant::now();
    let sol = solve(&field, &hints, &SimCatalog, &opts).unwrap();
    eprintln!("blind: {:.2?}, {} vakken", t.elapsed(), sol.patches);
    assert!(sol.blind);
    assert!(max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height) < 3.0);
    assert!(progress_calls.load(std::sync::atomic::Ordering::Relaxed) > 0);

    // positie bekend, schaal niet
    let hints = Hints {
        position: Some(PositionHint {
            ra_deg: 251.0,
            dec_deg: -34.0,
            radius_deg: 3.0,
        }),
        scale: None,
    };
    let t = Instant::now();
    let sol = solve(&field, &hints, &SimCatalog, &SolveOptions::default()).unwrap();
    eprintln!("zonder schaal: {:.2?}, {} vakken", t.elapsed(), sol.patches);
    assert!(!sol.blind);
    assert!(max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height) < 3.0);
}

/// Blind over de hele hemel met de 6D op 731 mm (traag: meet de tijd).
#[test]
#[ignore]
fn blind_6d_timing() {
    for (i, (ra, dec)) in [(250.0, -35.0), (10.0, 60.0), (120.0, 5.0)]
        .into_iter()
        .enumerate()
    {
        let mut spec = FieldSpec::canon_6d(ra, dec);
        spec.rotation = 33.0 + 100.0 * i as f64;
        spec.missing = 0.3;
        let (field, truth) = make_field(&SimCatalog, &spec, 4242 + i as u64);
        let hints = Hints {
            position: None,
            scale: Some(ScaleHint::new(1.85, 0.05)),
        };
        let t = Instant::now();
        let sol = solve(&field, &hints, &SimCatalog, &SolveOptions::default()).unwrap();
        eprintln!(
            "blind 6D ({ra}, {dec}): {:.2?}, {} vakken",
            t.elapsed(),
            sol.patches
        );
        assert!(max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height) < 3.0);
    }
}
