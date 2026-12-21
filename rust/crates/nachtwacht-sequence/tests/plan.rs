//! Het plan zelf: bestandsindeling, migratie, checkpoint, hemelvoorwaarden (tegen PyEphem)
//! en de controle van een plan. Geen engine, dus snel.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use nachtwacht_core::catalog::by_name;
use nachtwacht_sequence::checkpoint::{write_atomic, Checkpoint, CHECKPOINT_FILE};
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::planner::{self, analyse, Equipment, IssueLevel, PlanReport};
use nachtwacht_sequence::sky::{self, NightTimes, Site, Verdict};
use serde_json::Value;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn date() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 1, 15).unwrap()
}

/// Utrecht, zoals in de referentiewaarden van de Python-app.
fn utrecht() -> Site {
    Site {
        lat_deg: 52.09,
        lon_deg: 5.12,
        elevation_m: 10.0,
        horizon: Vec::new(),
        min_altitude_deg: 10.0,
    }
}

fn fixture() -> Value {
    serde_json::from_str(include_str!(
        "../../nachtwacht-core/tests/fixtures/parity.json"
    ))
    .unwrap()
}

#[track_caller]
fn near(what: &str, got: DateTime<Utc>, want: DateTime<Utc>, tol_s: i64) {
    let d = (got - want).num_seconds().abs();
    assert!(d <= tol_s, "{what}: {got} vs {want} ({d} s)");
}

fn m31() -> (f64, f64) {
    let m = by_name("M31").unwrap();
    (m.ra_h, m.dec_d)
}

fn m42() -> (f64, f64) {
    let m = by_name("M42").unwrap();
    (m.ra_h, m.dec_d)
}

fn sample_plan() -> NightPlan {
    let (ra, dec) = m31();
    NightPlan::builder("Andromeda en Orion")
        .utc_offset_min(60)
        .block(
            TargetBlock::new(Target::new("M31", ra, dec))
                .set(CaptureSet::lights(120.0, 30).iso(800))
                .set(
                    CaptureSet::lights(30.0, 10)
                        .iso(1600)
                        .save(SaveFormat::Both),
                )
                .start(Conditions {
                    min_altitude_deg: Some(30.0),
                    moon: Some(MoonRule::MinSeparation { min_deg: 40.0 }),
                    ..Conditions::default()
                })
                .stop(Conditions {
                    until: Some(TimePoint::clock("23:30")),
                    hour_angle: Some(HourAngleWindow {
                        from_h: -6.0,
                        to_h: 4.0,
                    }),
                    max_integration_min: Some(90.0),
                    ..Conditions::default()
                }),
        )
        .block(
            TargetBlock::new(Target::new("M42", m42().0, m42().1))
                .set(CaptureSet::lights(60.0, 40).iso(800))
                .options(TargetOptions {
                    dither_every: Some(3),
                    ..TargetOptions::default()
                }),
        )
        .build()
}

// ───────────────────────────── bestandsindeling ─────────────────────────────

#[test]
fn plan_round_trips_with_dutch_keys() {
    let plan = sample_plan();
    let text = plan.to_json();
    let v: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(v["versie"], PLAN_VERSION);
    assert_eq!(v["naam"], "Andromeda en Orion");
    let b = &v["blokken"][0];
    assert_eq!(b["doel"]["naam"], "M31");
    assert!(b["doel"]["ra_uur"].is_f64());
    assert_eq!(b["sets"][0]["soort"], "light");
    assert_eq!(b["sets"][0]["belichting_s"], 120.0);
    assert_eq!(b["sets"][0]["aantal"], 30);
    assert_eq!(b["sets"][1]["opslaan"], "beide");
    assert_eq!(b["start"]["min_hoogte"], 30.0);
    assert_eq!(b["start"]["maan"]["regel"], "afstand");
    assert_eq!(b["stop"]["tot"]["klok"], "23:30");
    assert_eq!(b["stop"]["uurhoek"]["tot_uur"], 4.0);
    assert!(v["einde"]["parkeren"].as_bool().unwrap());
    assert!(v["opties"]["meridian_flip"].is_object());
    // geen Engelse veldnamen in het bestand
    for k in ["\"blocks\"", "\"target\"", "\"exposure", "\"count\""] {
        assert!(!text.contains(k), "Engelse sleutel {k} in:\n{text}");
    }
    assert_eq!(NightPlan::from_json(&text).unwrap(), plan);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("andromeda.{PLAN_EXTENSION}"));
    plan.save(&path).unwrap();
    assert_eq!(NightPlan::load(&path).unwrap(), plan);
    assert_eq!(list_plans(dir.path()), vec![path]);
}

#[test]
fn a_minimal_hand_written_plan_gets_the_defaults() {
    let plan = NightPlan::from_json(
        r#"{"versie": 1, "naam": "kort", "blokken": [
            {"doel": {"naam": "M42", "ra_uur": 5.59, "dec_graden": -5.39},
             "sets": [{"belichting_s": 60, "aantal": 10}]}]}"#,
    )
    .unwrap();
    let b = &plan.blocks[0];
    assert!(b.enabled);
    assert!(b.start.above_horizon);
    assert_eq!(b.sets[0].kind, FrameKind::Light);
    assert_eq!(b.sets[0].iso, Some(800));
    assert_eq!(b.sets[0].save, SaveFormat::Fits);
    assert_eq!(
        plan.start.not_before,
        Some(TimePoint::at(TimeRef::AstronomicalDusk))
    );
    assert!(plan.end.park);
    assert_eq!(plan.options.flip.minutes_past, 5.0);
    assert_eq!(plan.options.flip.mount_limit_min, 15.0);
}

#[test]
fn old_plans_are_migrated_and_newer_ones_refused() {
    let v0 = r#"{"naam": "proef", "doelen": [
        {"doel": {"naam": "M42", "ra_uur": 5.59, "dec_graden": -5.39},
         "opnames": [{"soort": "light", "belichting_s": 90, "aantal": 12}]}]}"#;
    let plan = NightPlan::from_json(v0).unwrap();
    assert_eq!(plan.version, PLAN_VERSION);
    assert_eq!(plan.blocks.len(), 1);
    assert_eq!(plan.blocks[0].sets[0].exposure_s, 90.0);
    assert_eq!(plan.blocks[0].sets[0].count, 12);
    // opnieuw bewaren geeft de nieuwe indeling
    let again: Value = serde_json::from_str(&plan.to_json()).unwrap();
    assert!(again.get("doelen").is_none());
    assert!(again["blokken"][0].get("opnames").is_none());

    let err = NightPlan::from_json(r#"{"versie": 99, "naam": "toekomst"}"#).unwrap_err();
    assert!(err.0.contains("nieuwere Nightgazer"), "{err}");
    assert!(err.0.contains("99"), "{err}");
    assert!(NightPlan::from_json("[1, 2]").is_err());
    assert!(NightPlan::from_json("{kapot").is_err());
}

#[test]
fn fingerprint_follows_the_shape_not_the_settings() {
    let a = sample_plan();
    let mut b = a.clone();
    b.note = "andere notitie".into();
    b.options.flip.minutes_past = 8.0;
    b.blocks[0].stop.max_integration_min = None;
    assert_eq!(a.fingerprint(), b.fingerprint());
    let mut c = a.clone();
    c.blocks[0].sets[0].exposure_s = 180.0;
    assert_ne!(a.fingerprint(), c.fingerprint());
    let mut d = a.clone();
    d.blocks.swap(0, 1);
    assert_ne!(a.fingerprint(), d.fingerprint());
    assert_eq!(a.fingerprint().len(), 16);
}

#[test]
fn set_labels_and_safe_names() {
    assert_eq!(
        CaptureSet::lights(300.0, 5).iso(800).label(),
        "LIGHT_300s_ISO800"
    );
    assert_eq!(
        safe_name(" NGC 7000 / Noord-Amerika "),
        "NGC_7000___Noord-Amerika"
    );
    assert_eq!(safe_name("///"), "doel");
}

// ───────────────────────────── checkpoint ─────────────────────────────

#[test]
fn checkpoint_writes_are_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let plan = sample_plan();
    let mut cp = Checkpoint::new(&plan, date(), t("2026-01-15T18:00:00Z"));
    cp.save(dir.path()).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    let reads = std::thread::scope(|s| {
        let reader = s.spawn(|| {
            let mut n = 0u32;
            let path = Checkpoint::path_in(dir.path());
            while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                // Windows kan het openen heel even weigeren terwijl het bestand vervangen
                // wordt; wat gelezen wordt, is altijd een heel checkpoint
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let c: Checkpoint = serde_json::from_str(&text).expect("halfgeschreven checkpoint");
                assert_eq!(c.plan_name, plan.name);
                n += 1;
            }
            n
        });
        for i in 0..300u32 {
            cp.blocks[0].fields[0].sets[0].done = i;
            cp.blocks[0].fields[0].sets[0]
                .files
                .push(format!("light_{i:04}.fits"));
            // Windows: een lezer die het bestand net open heeft, kan het vervangen heel even
            // tegenhouden; dan opnieuw (de oude inhoud blijft intussen heel)
            let mut tries = 0;
            while let Err(e) = cp.save(dir.path()) {
                tries += 1;
                assert!(tries < 50, "bewaren lukt niet: {e}");
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        reader.join().unwrap()
    });
    assert!(reads > 0);
    let last = Checkpoint::load(dir.path()).unwrap();
    assert_eq!(last.blocks[0].fields[0].sets[0].done, 299);
    assert_eq!(last.blocks[0].fields[0].sets[0].files.len(), 300);
    // geen tijdelijke bestanden achtergebleven
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names, vec![CHECKPOINT_FILE.to_string()]);

    write_atomic(&dir.path().join("los.txt"), b"hallo").unwrap();
    assert_eq!(std::fs::read(dir.path().join("los.txt")).unwrap(), b"hallo");
}

#[test]
fn checkpoint_only_resumes_the_same_plan_and_night() {
    let dir = tempfile::tempdir().unwrap();
    let plan = sample_plan();
    let cp = Checkpoint::new(&plan, date(), t("2026-01-15T18:00:00Z"));
    cp.save(dir.path()).unwrap();
    assert!(Checkpoint::load_for(&plan, date(), dir.path()).is_some());
    assert!(Checkpoint::load_for(&plan, date().succ_opt().unwrap(), dir.path()).is_none());
    let mut other = plan.clone();
    other.blocks[1].sets[0].count = 41; // aantal hoort niet bij de vorm: zelfde plan
    assert!(Checkpoint::load_for(&other, date(), dir.path()).is_some());
    other.blocks[1].sets[0].exposure_s = 90.0;
    assert!(Checkpoint::load_for(&other, date(), dir.path()).is_none());
    let mut done = cp.clone();
    done.complete = true;
    done.save(dir.path()).unwrap();
    assert!(Checkpoint::load_for(&plan, date(), dir.path()).is_none());
}

// ───────────────────────────── hemel (tegen PyEphem) ─────────────────────────────

#[test]
fn night_times_match_pyephem() {
    let fx = fixture();
    let n0 = &fx["nights"][0];
    assert_eq!(n0["noon"], "2026-01-15T12:00:00Z");
    let night = NightTimes::compute(&utrecht(), date(), Some(60));
    let s = |k: &str| t(n0[k].as_str().unwrap());
    near("zonsondergang", night.sunset, s("sunset"), 60);
    near("zonsopkomst", night.sunrise, s("sunrise"), 60);
    near(
        "astronomisch donker",
        night.astro_dusk.unwrap(),
        s("dark_start"),
        60,
    );
    near(
        "astronomische dageraad",
        night.astro_dawn.unwrap(),
        s("dark_end"),
        60,
    );
    let dark = n0["dark_hours"].as_f64().unwrap();
    assert!(
        (night.dark_hours() - dark).abs() < 2.0 / 60.0,
        "{}",
        night.dark_hours()
    );
    // volgorde van de schemeringen
    let order = [
        night.sunset,
        night.civil_dusk.unwrap(),
        night.nautical_dusk.unwrap(),
        night.astro_dusk.unwrap(),
        night.astro_dawn.unwrap(),
        night.nautical_dawn.unwrap(),
        night.civil_dawn.unwrap(),
        night.sunrise,
    ];
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    // een moment midden in de nacht hoort bij de avond ervoor
    assert_eq!(
        NightTimes::date_for(&utrecht(), t("2026-01-16T03:00:00Z")),
        date()
    );
    assert_eq!(
        NightTimes::date_for(&utrecht(), t("2026-01-15T19:00:00Z")),
        date()
    );
}

#[test]
fn m31_altitude_and_transit_match_pyephem() {
    let fx = fixture();
    let p = fx["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "M31" && p["noon"] == "2026-01-15T12:00:00Z")
        .unwrap();
    let site = utrecht();
    let (ra, dec) = m31();
    let transit = site.next_meridian(ra, dec, t("2026-01-15T12:00:00Z"));
    near(
        "doorgang M31",
        transit,
        t(p["transit"].as_str().unwrap()),
        30,
    );
    for c in p["curve"].as_array().unwrap() {
        let when = t(c[0].as_str().unwrap());
        let (alt, _) = site.alt_az(ra, dec, when);
        let want = c[1].as_f64().unwrap();
        assert!((alt - want).abs() < 0.05, "{when}: {alt} vs {want}");
    }
    // uurhoek: bij de doorgang 0, een uur later +1
    assert!(site.hour_angle_h(ra, dec, transit).abs() < 0.01);
    let ha = site.hour_angle_h(ra, dec, transit + Duration::hours(1));
    assert!((ha - 1.0027).abs() < 0.01, "{ha}");
    assert!(sky::before_meridian(
        &site,
        ra,
        dec,
        transit - Duration::minutes(10)
    ));
    assert!(!sky::before_meridian(
        &site,
        ra,
        dec,
        transit + Duration::minutes(10)
    ));
    let flip = sky::flip_time(&site, ra, dec, transit + Duration::minutes(2), 5.0);
    near("flip", flip, transit + Duration::minutes(5), 5);
}

#[test]
fn conditions_use_altitude_moon_hour_angle_and_clock() {
    let site = utrecht();
    let night = NightTimes::compute(&site, date(), Some(60));
    let (ra, dec) = m31();
    let dusk = night.astro_dusk.unwrap();
    let dawn = night.astro_dawn.unwrap();
    let above30 = Conditions {
        min_altitude_deg: Some(30.0),
        ..Conditions::default()
    };
    // om 18:00 UTC staat M31 op ~73°: meteen goed
    assert_eq!(
        sky::first_ok(&above30, &site, &night, (ra, dec), (dusk, dawn), 20.0),
        Some(dusk)
    );
    // PyEphem: 37,7° om 21:57 en 29,4° om 22:57 → onder 30° rond 22:53 UTC
    let set = sky::last_ok(&above30, &site, &night, (ra, dec), (dusk, dawn), 20.0);
    assert!(
        set > t("2026-01-15T22:45:00Z") && set <= t("2026-01-15T23:00:00Z"),
        "{set}"
    );
    let low = sky::check(
        &above30,
        &site,
        &night,
        ra,
        dec,
        t("2026-01-16T01:00:00Z"),
        20.0,
    );
    assert!(matches!(low, Verdict::Over { .. }), "{low:?}");
    assert!(low.reason().unwrap().contains("30"), "{low:?}");

    // de maan staat de hele avond onder (PyEphem: −29° tot −66°)
    for rule in [MoonRule::Down, MoonRule::MinSeparation { min_deg: 60.0 }] {
        let c = Conditions {
            moon: Some(rule),
            ..Conditions::default()
        };
        assert!(sky::check(&c, &site, &night, ra, dec, t("2026-01-15T20:00:00Z"), 20.0).is_ok());
    }
    let up = Conditions {
        moon: Some(MoonRule::Up),
        ..Conditions::default()
    };
    assert!(!sky::check(&up, &site, &night, ra, dec, t("2026-01-15T20:00:00Z"), 20.0).is_ok());
    let (moon_alt, _) = site.moon(ra, dec, t("2026-01-15T20:57:13Z"));
    assert!((moon_alt - -65.96).abs() < 0.5, "{moon_alt}");

    // uurhoek tussen −1 en +1 uur: rond 20:00 UTC staat M31 al ruim 3 uur west
    let near_meridian = Conditions {
        hour_angle: Some(HourAngleWindow {
            from_h: -1.0,
            to_h: 1.0,
        }),
        ..Conditions::default()
    };
    assert!(!sky::check(
        &near_meridian,
        &site,
        &night,
        ra,
        dec,
        t("2026-01-15T20:00:00Z"),
        20.0
    )
    .is_ok());
    assert!(sky::check(
        &near_meridian,
        &site,
        &night,
        ra,
        dec,
        t("2026-01-15T17:00:00Z"),
        20.0
    )
    .is_ok());

    // kloktijden in plaatselijke tijd (UTC+1); voor 12:00 = de ochtend erna
    let at = |p: TimePoint| night.resolve(&p).unwrap();
    assert_eq!(at(TimePoint::clock("23:30")), t("2026-01-15T22:30:00Z"));
    assert_eq!(at(TimePoint::clock("02:15")), t("2026-01-16T01:15:00Z"));
    assert_eq!(
        at(TimePoint::at(TimeRef::AstronomicalDusk).offset(30.0)),
        dusk + Duration::minutes(30)
    );
    assert_eq!(
        at(TimePoint::at(TimeRef::AstronomicalDawn).offset(-45.0)),
        dawn - Duration::minutes(45)
    );
    assert!(night.resolve(&TimePoint::clock("25:99")).is_none());
    assert_eq!(night.local_hm(t("2026-01-15T22:30:00Z")), "23:30");
    let until = Conditions {
        until: Some(TimePoint::clock("23:30")),
        ..Conditions::default()
    };
    assert!(sky::check(
        &until,
        &site,
        &night,
        ra,
        dec,
        t("2026-01-15T22:29:00Z"),
        0.0
    )
    .is_ok());
    assert!(!sky::check(
        &until,
        &site,
        &night,
        ra,
        dec,
        t("2026-01-15T22:31:00Z"),
        0.0
    )
    .is_ok());
}

#[test]
fn the_balcony_horizon_counts() {
    let mut site = utrecht();
    let (ra, dec) = m31();
    let when = t("2026-01-15T22:57:13Z"); // ~29° in het noordwesten (az ~301°)
    let c = Conditions::default();
    let night = NightTimes::compute(&site, date(), Some(60));
    assert!(sky::check(&c, &site, &night, ra, dec, when, 20.0).is_ok());
    site.horizon = vec![
        [0.0, 10.0],
        [250.0, 10.0],
        [260.0, 40.0],
        [340.0, 40.0],
        [350.0, 10.0],
    ];
    assert!(!sky::check(&c, &site, &night, ra, dec, when, 20.0).is_ok());
    let ignore = Conditions {
        above_horizon: false,
        ..Conditions::default()
    };
    assert!(sky::check(&ignore, &site, &night, ra, dec, when, 20.0).is_ok());
}

// ───────────────────────────── controle ─────────────────────────────

fn report(plan: &NightPlan, equip: &Equipment, free: Option<u64>) -> PlanReport {
    analyse(plan, &utrecht(), date(), equip, free, None)
}

fn has(r: &PlanReport, level: IssueLevel, text: &str) -> bool {
    r.issues
        .iter()
        .any(|i| i.level == level && i.text.contains(text))
}

#[track_caller]
fn expect(r: &PlanReport, level: IssueLevel, text: &str) {
    assert!(
        has(r, level, text),
        "verwacht {level:?} met \"{text}\", kreeg:\n{}",
        planner::describe(r)
    );
}

#[test]
fn a_sensible_plan_passes_the_check() {
    let plan = sample_plan();
    let r = report(&plan, &Equipment::simulator(), Some(500_000_000_000));
    assert!(r.ok(), "{}", planner::describe(&r));
    assert_eq!(r.blocks.len(), 2);
    assert!(r.dark_hours > 11.0);
    assert!(r.disk_bytes > 0);
    let text = planner::describe(&r);
    assert!(text.contains("M31") && text.contains("M42"), "{text}");
}

#[test]
fn the_check_explains_what_is_wrong_in_dutch() {
    let sim = Equipment::simulator();
    // geen camera, geen montering
    let r = report(&sample_plan(), &Equipment::default(), None);
    expect(&r, IssueLevel::Error, "Geen camera ingesteld");
    expect(&r, IssueLevel::Error, "Geen montering ingesteld");

    // geen doelen
    let empty = NightPlan::builder("leeg").utc_offset_min(60).build();
    expect(
        &report(&empty, &sim, None),
        IssueLevel::Error,
        "geen (ingeschakelde) doelen",
    );

    // komt nooit op
    let south = NightPlan::builder("zuid")
        .utc_offset_min(60)
        .block(
            TargetBlock::new(Target::new("Omega Centauri", 13.45, -47.48))
                .set(CaptureSet::lights(60.0, 10).iso(800)),
        )
        .build();
    expect(
        &report(&south, &sim, None),
        IssueLevel::Error,
        "komt vannacht niet boven de grens",
    );

    // venster te kort
    let (ra, dec) = m31();
    let short = NightPlan::builder("kort")
        .utc_offset_min(60)
        .block(
            TargetBlock::new(Target::new("M31", ra, dec))
                .set(CaptureSet::lights(600.0, 5).iso(800))
                .stop(Conditions {
                    until: Some(TimePoint::at(TimeRef::AstronomicalDusk).offset(5.0)),
                    ..Conditions::default()
                }),
        )
        .build();
    expect(
        &report(&short, &sim, None),
        IssueLevel::Error,
        "te kort voor één opname",
    );

    // te veel opnames voor het venster
    let many = NightPlan::builder("veel")
        .utc_offset_min(60)
        .block(
            TargetBlock::new(Target::new("M31", ra, dec))
                .set(CaptureSet::lights(300.0, 500).iso(800)),
        )
        .build();
    expect(
        &report(&many, &sim, None),
        IssueLevel::Warning,
        "passen niet in het venster",
    );

    // bulb bij een DSLR
    let r = report(&sample_plan(), &sim, None);
    expect(&r, IssueLevel::Warning, "Zet de modusknop op B (bulb)");

    // flip na de grens van de montering
    let mut late = sample_plan();
    late.options.flip.minutes_past = 20.0;
    expect(
        &report(&late, &sim, None),
        IssueLevel::Error,
        "grens van de montering",
    );
    late.options.flip.enabled = false;
    expect(
        &report(&late, &sim, None),
        IssueLevel::Warning,
        "meridian flip staat uit",
    );

    // schijf
    let r = report(&sample_plan(), &sim, Some(2_000_000_000));
    expect(&r, IssueLevel::Error, "Te weinig schijfruimte");
    assert!(!r.ok());

    // onbemand: darks overgeslagen
    let mut alone = sample_plan();
    alone.options.unattended = true;
    alone.end.darks = Some(DarkSession::default());
    expect(
        &report(&alone, &sim, None),
        IssueLevel::Info,
        "darks aan het eind",
    );

    // onleesbare kloktijd
    let mut bad = sample_plan();
    bad.blocks[0].stop.until = Some(TimePoint::clock("half twaalf"));
    expect(
        &report(&bad, &sim, None),
        IssueLevel::Error,
        "geen geldige kloktijd",
    );
}

#[test]
fn suggested_order_puts_the_first_to_set_first() {
    let (ra, dec) = m31();
    let (ra2, dec2) = m42();
    let plan = NightPlan::builder("volgorde")
        .utc_offset_min(60)
        .block(TargetBlock::new(Target::new("M42", ra2, dec2)).set(CaptureSet::lights(60.0, 10)))
        .block(
            TargetBlock::new(Target::new("nooit", 13.45, -47.48)).set(CaptureSet::lights(60.0, 10)),
        )
        .block(TargetBlock::new(Target::new("M31", ra, dec)).set(CaptureSet::lights(60.0, 10)))
        .build();
    let order = planner::suggest_order(&plan, &utrecht(), date());
    assert_eq!(order, vec![2, 0, 1]);
    let p = planner::apply_suggestion(&plan, &utrecht(), date());
    let names: Vec<&str> = p.blocks.iter().map(|b| b.target.name.as_str()).collect();
    assert_eq!(names, ["M31", "M42", "nooit"]);
    // de stopvoorwaarden blijven zoals ze waren
    assert!(p.blocks.iter().all(|b| !b.stop.until_next_target));
}

// ───────────────────────────── totaal over meerdere nachten ─────────────────────────────

fn project_plan(hours: f64) -> NightPlan {
    NightPlan::builder("Orion over meerdere nachten")
        .utc_offset_min(60)
        .block(
            TargetBlock::new(Target::new("M42", m42().0, m42().1))
                .set(CaptureSet::lights(120.0, 200).iso(800))
                .stop(Conditions {
                    project_hours: Some(hours),
                    ..Conditions::default()
                }),
        )
        .build()
}

#[test]
fn project_total_limits_tonight_and_skips_when_reached() {
    let plan = project_plan(2.0);
    // de sleutel staat in het bestand en komt terug
    let v: Value = serde_json::from_str(&plan.to_json()).unwrap();
    assert_eq!(v["blokken"][0]["stop"]["project_uren"], 2.0);
    assert_eq!(NightPlan::from_json(&plan.to_json()).unwrap(), plan);
    let eq = Equipment::simulator();
    let run = |earlier: f64| {
        planner::analyse_with(&plan, &utrecht(), date(), &eq, None, None, &[earlier])
    };
    // nog niets: hoogstens twee uur
    let r = run(0.0);
    assert!(r.blocks[0].integration_s <= 2.0 * 3600.0 + 1.0);
    assert!(r.blocks[0].integration_s > 1.5 * 3600.0, "{r:?}");
    // anderhalf uur gedaan: nog een half uur
    let r = run(1.5 * 3600.0);
    assert!(r.blocks[0].integration_s <= 1800.0 + 1.0, "{r:?}");
    assert!(r.blocks[0].integration_s > 1200.0, "{r:?}");
    assert!(has(&r, IssueLevel::Info, "1.5 van 2.0 uur"));
    // klaar: overslaan zonder fout
    let r = run(2.5 * 3600.0);
    assert_eq!(r.blocks[0].frames, 0);
    assert!(has(&r, IssueLevel::Info, "al gehaald"));
    assert!(
        !r.issues.iter().any(|i| i.level == IssueLevel::Error),
        "{r:?}"
    );
}

#[test]
fn earlier_nights_are_counted_from_the_output_folder() {
    use nachtwacht_imaging::fits::{self, Header};
    use nachtwacht_imaging::Image;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let write = |night: &str, name: &str, object: &str, exp: f64| {
        let d = root.join(night).join(object).join("LIGHT_120s_ISO800");
        std::fs::create_dir_all(&d).unwrap();
        let mut h = Header::default();
        h.set("SIMPLE", "T");
        h.set("IMAGETYP", "LIGHT");
        h.set("EXPTIME", format!("{exp}"));
        h.set("OBJECT", object);
        fits::write(d.join(name), &Image::new(8, 8, 1), Some(&h)).unwrap();
    };
    for i in 0..5 {
        write("2026-01-10", &format!("a{i}.fits"), "M42", 120.0);
        write("2026-01-12", &format!("b{i}.fits"), "M42", 120.0);
        write("2026-01-12", &format!("c{i}.fits"), "M31", 120.0);
    }
    let plan = project_plan(2.0);
    // vannacht (de 12e) telt niet mee: die houdt de sequencer zelf bij
    let e = planner::earlier_integration(&plan, &root.join("2026-01-12"));
    assert_eq!(e, vec![600.0]);
    let e = planner::earlier_integration(&plan, &root.join("2026-01-15"));
    assert_eq!(e, vec![1200.0]);
    // zonder `project_uren` wordt er niet gezocht
    let mut plain = plan.clone();
    plain.blocks[0].stop.project_hours = None;
    assert_eq!(
        planner::earlier_integration(&plain, &root.join("2026-01-15")),
        vec![0.0]
    );
}
