//! Met de echte sterrencatalogus (niet in CI): zet `NACHTWACHT_STERRENCATALOGUS` op het
//! bestand en draai `cargo test --release -p nachtwacht-solve --test real_catalog --
//! --ignored --nocapture`.

mod common;

use std::time::Instant;

use common::{make_field, max_error_arcsec, FieldSpec, Rng};
use nachtwacht_solve::{
    download, solve, Hints, PositionHint, ScaleHint, SolveOptions, StarCatalog,
};

/// Plekken die lastig zijn: galactische polen (weinig sterren), het melkwegvlak (veel),
/// de hemelpolen en de overgang van RA 0h.
const PLACES: [(&str, f64, f64); 10] = [
    ("galactische noordpool", 192.86, 27.13),
    ("galactische zuidpool", 12.86, -27.13),
    ("melkweg Cygnus", 305.0, 40.0),
    ("melkweg Sagittarius", 270.5, -24.5),
    ("noordpool", 37.95, 89.26),
    ("zuidpool", 0.0, -89.9),
    ("RA 0h noord", 0.05, 20.0),
    ("RA 0h zuid", 359.95, -20.0),
    ("Orion", 83.82, -5.39),
    ("Lynx (leeg)", 120.0, 45.0),
];

#[test]
#[ignore]
fn sky_coverage_with_the_real_catalog() {
    let Ok(cat) = download::open_default() else {
        eprintln!("geen catalogus: zet NACHTWACHT_STERRENCATALOGUS");
        return;
    };
    let mut rng = Rng(11);
    let mut bad = vec![];
    for (name, ra, dec) in PLACES {
        // aantal sterren in een veld van 2,8° × 1,9° (kegel met dezelfde oppervlakte)
        let r_eq = (2.8f64 * 1.9 / std::f64::consts::PI).sqrt();
        let counts: Vec<usize> = [10.5, 11.0, 12.0]
            .iter()
            .map(|&m| cat.stars_in_cone(ra, dec, r_eq, m).unwrap().len())
            .collect();
        for rot in [0.0, 137.0] {
            for mirrored in [false, true] {
                let mut spec = FieldSpec::canon_6d(ra, dec);
                spec.rotation = rot;
                spec.mirrored = mirrored;
                spec.mag_limit = 11.5;
                spec.missing = 0.4;
                spec.false_stars = 15;
                spec.saturate_mag = 8.0;
                let (field, truth) = make_field(&cat, &spec, 7);
                let pa = rng.f() * std::f64::consts::TAU;
                let t = nachtwacht_solve::wcs::Tangent::new(ra, dec);
                let (hra, hdec) = t.deproject(4.0 * pa.sin(), 4.0 * pa.cos());
                let hints = Hints {
                    position: Some(PositionHint {
                        ra_deg: hra,
                        dec_deg: hdec,
                        radius_deg: 5.0,
                    }),
                    scale: Some(ScaleHint::new(1.85, 0.05)),
                };
                let opts = SolveOptions {
                    blind_fallback: false,
                    epoch_year: Some(2000.0),
                    ..SolveOptions::default()
                };
                let t0 = Instant::now();
                let r = solve(&field, &hints, &cat, &opts);
                let dt = t0.elapsed();
                match r {
                    Ok(sol) => {
                        let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
                        eprintln!(
                            "{name:<24} rot {rot:>5} sp {mirrored:<5} sterren ≤10,5/11/12: {counts:?}, beeld {}: {:.0?}, {} gekoppeld, rms {:.2}″, fout {err:.2}″, vakken {}",
                            field.stars.len(),
                            dt,
                            sol.matched,
                            sol.rms_arcsec,
                            sol.patches
                        );
                        if err > 3.0 || sol.mirrored != mirrored {
                            bad.push(name);
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "{name:<24} rot {rot} MISLUKT ({} sterren): {e}",
                            field.stars.len()
                        );
                        bad.push(name);
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// Blind (hele hemel, schaal bekend) met de echte catalogus: meet de tijd.
#[test]
#[ignore]
fn blind_with_the_real_catalog() {
    let Ok(cat) = download::open_default() else {
        eprintln!("geen catalogus: zet NACHTWACHT_STERRENCATALOGUS");
        return;
    };
    for (name, ra, dec) in [PLACES[0], PLACES[3], PLACES[8]] {
        let mut spec = FieldSpec::canon_6d(ra, dec);
        spec.rotation = 77.0;
        spec.mag_limit = 11.5;
        spec.missing = 0.3;
        spec.saturate_mag = 8.0;
        let (field, truth) = make_field(&cat, &spec, 3);
        let hints = Hints {
            position: None,
            scale: Some(ScaleHint::new(1.85, 0.05)),
        };
        let opts = SolveOptions {
            timeout: std::time::Duration::from_secs(300),
            epoch_year: Some(2000.0),
            ..SolveOptions::default()
        };
        let t0 = Instant::now();
        let sol = solve(&field, &hints, &cat, &opts).unwrap();
        let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
        eprintln!(
            "blind {name}: {:.1?}, {} vakken, fout {err:.2}″",
            t0.elapsed(),
            sol.patches
        );
        assert!(err < 3.0);
    }
}
