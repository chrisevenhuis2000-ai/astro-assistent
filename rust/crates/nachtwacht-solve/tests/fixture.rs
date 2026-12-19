//! Oplossen met het echte bestandsformaat: het kleine uittreksel uit de catalogus
//! (`tests/data/uittreksel.ngsc`, vier velden tot magnitude 11,5).

mod common;

use common::{make_field, max_error_arcsec, FieldSpec};
use nachtwacht_solve::{
    solve, CatalogFile, Hints, PositionHint, ScaleHint, SolveError, SolveOptions,
};

fn fixture() -> CatalogFile {
    CatalogFile::open(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/uittreksel.ngsc"),
    )
    .unwrap()
}

/// Galactische noordpool (het leegste stuk hemel) en de hemelpool, met de 6D.
#[test]
fn solves_fields_from_the_catalog_file() {
    let cat = fixture();
    for (ra, dec, rot, mirrored) in [
        (192.86, 27.13, 15.0, false),
        (193.3, 26.9, 250.0, true),
        (0.5, 89.4, 120.0, false),
        (83.8, -5.4, 300.0, false),
    ] {
        let mut spec = FieldSpec::canon_6d(ra, dec);
        spec.rotation = rot;
        spec.mirrored = mirrored;
        spec.mag_limit = 11.5;
        spec.missing = 0.35;
        spec.false_stars = 10;
        spec.saturate_mag = 7.5;
        let (field, truth) = make_field(&cat, &spec, 21);
        let hints = Hints {
            position: Some(PositionHint {
                ra_deg: ra + 0.5,
                dec_deg: dec - 0.3,
                radius_deg: 2.0,
            }),
            scale: Some(ScaleHint::from_optics(731.0, 6.54, 1)),
        };
        let opts = SolveOptions {
            blind_fallback: false,
            ..SolveOptions::default()
        };
        let sol = solve(&field, &hints, &cat, &opts).unwrap();
        let err = max_error_arcsec(&sol.wcs, &truth, spec.width, spec.height);
        assert!(err < 2.0, "({ra}, {dec}): {err}″");
        assert_eq!(sol.mirrored, mirrored);
        let drot = (sol.rotation_deg - rot + 540.0).rem_euclid(360.0) - 180.0;
        assert!(drot.abs() < 0.02, "{drot}");
        // WCS in een FITS-header en terug
        let mut h = nachtwacht_imaging::fits::Header::default();
        sol.wcs.write_to(&mut h);
        let back = nachtwacht_solve::Wcs::from_header(&h).unwrap();
        assert!(max_error_arcsec(&back, &sol.wcs, spec.width, spec.height) < 1e-6);
    }
}

/// Een veld buiten het uittreksel: geen sterren, dus netjes "niet gevonden".
#[test]
fn field_outside_the_excerpt_is_not_found() {
    let cat = fixture();
    let spec = FieldSpec::canon_6d(192.86, 27.13);
    let (field, _) = make_field(&cat, &spec, 1);
    let hints = Hints {
        position: Some(PositionHint {
            ra_deg: 300.0,
            dec_deg: -40.0,
            radius_deg: 3.0,
        }),
        scale: Some(ScaleHint::new(1.85, 0.05)),
    };
    let opts = SolveOptions {
        blind_fallback: false,
        ..SolveOptions::default()
    };
    assert_eq!(
        solve(&field, &hints, &cat, &opts).unwrap_err(),
        SolveError::NoMatch
    );
}
