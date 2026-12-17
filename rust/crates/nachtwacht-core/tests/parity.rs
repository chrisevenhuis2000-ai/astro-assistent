//! Vergelijkt de Rust-berekeningen met referentiewaarden uit de Python-app (PyEphem).
//! Opnieuw maken: `python tools/rust_parity_fixtures.py` (vanuit de hoofdmap).

use chrono::{DateTime, Utc};
use nachtwacht_core::astro::{night_for, plan_target, polaris_position};
use nachtwacht_core::catalog::by_name;
use nachtwacht_core::ephem::{apparent_place, Observer};
use nachtwacht_core::settings::{Optics, Settings};
use serde_json::Value;

fn fixture() -> Value {
    serde_json::from_str(include_str!("fixtures/parity.json")).unwrap()
}

fn t(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str().map(|s| s.parse().unwrap())
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[track_caller]
fn same_time(what: &str, got: Option<DateTime<Utc>>, want: &Value, tol_s: f64, worst: &mut f64) {
    match (got, t(want)) {
        (None, None) => {}
        (Some(g), Some(w)) => {
            let d = (g - w).num_milliseconds().abs() as f64 / 1000.0;
            *worst = worst.max(d);
            assert!(d <= tol_s, "{what}: {g} vs {w} ({d:.0} s)");
        }
        (g, w) => panic!("{what}: {g:?} vs {w:?}"),
    }
}

#[test]
fn nights_match_python() {
    let fx = fixture();
    let (mut sun_w, mut moon_w, mut alt_w) = (0.0f64, 0.0f64, 0.0f64);
    for n in fx["nights"].as_array().unwrap() {
        let tag = format!("{} {}", n["place"], n["noon"]);
        let r = night_for(
            f(&n["lat"]),
            f(&n["lon"]),
            f(&n["elevation"]),
            t(&n["noon"]).unwrap(),
        );
        same_time(
            &format!("{tag} sunset"),
            Some(r.sunset),
            &n["sunset"],
            30.0,
            &mut sun_w,
        );
        same_time(
            &format!("{tag} sunrise"),
            Some(r.sunrise),
            &n["sunrise"],
            30.0,
            &mut sun_w,
        );
        same_time(
            &format!("{tag} dark_start"),
            r.dark_start,
            &n["dark_start"],
            30.0,
            &mut sun_w,
        );
        same_time(
            &format!("{tag} dark_end"),
            r.dark_end,
            &n["dark_end"],
            30.0,
            &mut sun_w,
        );
        same_time(
            &format!("{tag} moonrise"),
            r.moonrise,
            &n["moonrise"],
            60.0,
            &mut moon_w,
        );
        same_time(
            &format!("{tag} moonset"),
            r.moonset,
            &n["moonset"],
            60.0,
            &mut moon_w,
        );
        assert!(
            (r.moon_illum - f(&n["moon_illum"])).abs() < 0.3,
            "{tag} illum {}",
            r.moon_illum
        );
        assert_eq!(
            r.moon_waxing,
            n["moon_waxing"].as_bool().unwrap(),
            "{tag} waxing"
        );
        assert!(
            (r.dark_hours - f(&n["dark_hours"])).abs() < 0.02,
            "{tag} dark_hours"
        );
        assert!(
            (r.moonless_dark_hours - f(&n["moonless_dark_hours"])).abs() <= 10.0 / 60.0 + 1e-9,
            "{tag} moonless {} vs {}",
            r.moonless_dark_hours,
            n["moonless_dark_hours"]
        );
        let o =
            nachtwacht_core::ephem::Observer::new(f(&n["lat"]), f(&n["lon"]), f(&n["elevation"]));
        for s in n["moon_alt"].as_array().unwrap() {
            let d = (o.moon(t(&s[0]).unwrap()).alt - f(&s[1])).abs();
            alt_w = alt_w.max(d);
            assert!(d < 0.03, "{tag} maanhoogte {d}");
        }
    }
    eprintln!("grootste verschil: zon {sun_w:.1} s, maan {moon_w:.1} s, maanhoogte {alt_w:.4}°");
}

#[test]
fn targets_match_python() {
    let fx = fixture();
    let s = Settings::load("/dev/null/bestaat-niet.json");
    let horizon = s.horizon();
    let optics = Optics::default();
    let (mut tr_w, mut alt_w, mut sep_w) = (0.0f64, 0.0f64, 0.0f64);
    for p in fx["targets"].as_array().unwrap() {
        let tag = format!("{} {}", p["name"], p["noon"]);
        let target = by_name(p["name"].as_str().unwrap()).unwrap();
        let night = night_for(52.09, 5.12, 10.0, t(&p["noon"]).unwrap());
        let r = plan_target(target, 52.09, 5.12, 10.0, &night, &horizon, &optics);
        same_time(
            &format!("{tag} transit"),
            r.transit,
            &p["transit"],
            20.0,
            &mut tr_w,
        );
        assert!((r.transit_alt - f(&p["transit_alt"])).abs() < 1e-9);
        assert!((r.max_alt - f(&p["max_alt"])).abs() < 0.02, "{tag} max_alt");
        assert!(
            (r.usable_hours - f(&p["usable_hours"])).abs() <= 10.0 / 60.0 + 1e-9,
            "{tag} usable"
        );
        assert!((r.fov_fill - f(&p["fov_fill"])).abs() < 1e-9);
        let d = (r.moon_sep - f(&p["moon_sep"])).abs();
        sep_w = sep_w.max(d);
        assert!(
            d < 0.05,
            "{tag} moon_sep {} vs {}",
            r.moon_sep,
            p["moon_sep"]
        );
        let o = Observer::new(52.09, 5.12, 10.0);
        for c in p["curve"].as_array().unwrap() {
            let when = t(&c[0]).unwrap();
            let h = o.horizontal(apparent_place(target.ra_h * 15.0, target.dec_d, when), when);
            let da = (h.alt - f(&c[1])).abs();
            let daz = nachtwacht_core::ephem::wrap180(h.az - f(&c[2])).abs();
            alt_w = alt_w.max(da);
            assert!(
                da < 0.01 && (daz < 0.02 || h.alt > 89.0),
                "{tag} curve {da} {daz}"
            );
        }
    }
    eprintln!(
        "grootste verschil: transit {tr_w:.1} s, hoogte {alt_w:.4}°, maanafstand {sep_w:.4}°"
    );
}

#[test]
fn polaris_matches_python() {
    for p in fixture()["polaris"].as_array().unwrap() {
        let r = polaris_position(f(&p["lat"]), f(&p["lon"]), t(&p["when"]).unwrap());
        let dclock = ((r.clock_sky - f(&p["clock_sky"]) + 6.0).rem_euclid(12.0) - 6.0).abs() * 60.0;
        assert!(dclock < 0.5, "{} klok {dclock:.2} min", p["when"]);
        assert!((r.lst_h - f(&p["lst_h"])).abs() * 3600.0 < 1.0, "lst");
        assert!(
            (r.distance_deg - f(&p["distance_deg"])).abs() < 0.001,
            "afstand {}",
            r.distance_deg
        );
    }
}
