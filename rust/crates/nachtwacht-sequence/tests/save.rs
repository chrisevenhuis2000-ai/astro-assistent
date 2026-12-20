//! Opslaan van opnames en de keuze van het formaat bij een Canon: de automatische verwerking
//! moet elke opname één keer zien, met het doel erin, ook als ook het CR2 bewaard wordt.

use std::path::Path;

use chrono::{TimeZone, Utc};
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::capture::CaptureInfo;
use nachtwacht_devices::{Frame, RawFile, SensorType};
use nachtwacht_imaging::session;
use nachtwacht_sequence::engine::{save_frame, ORIGINALS_DIR};
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::planner::{analyse, Equipment, IssueLevel};
use nachtwacht_sequence::sky::Site;

/// Een klein Bayer-beeld met een (nep-)CR2 als origineel.
fn frame(with_raw: bool, second: u32) -> Frame {
    let (w, h) = (16u32, 12u32);
    Frame {
        width: w,
        height: h,
        channels: 1,
        data: (0..w * h).map(|i| (i * 37 % 4000) as u16 + 500).collect(),
        sensor: SensorType::Rggb,
        bayer_offset: (0, 0),
        exposure_s: 180.0,
        start: Utc.with_ymd_and_hms(2026, 1, 15, 21, 0, second).unwrap(),
        light: true,
        bin: 1,
        gain: Some(3),
        offset: None,
        temperature_c: None,
        pixel_um: (6.54, 6.54),
        camera_name: "Canon EOS 6D".into(),
        raw_file: with_raw.then(|| RawFile {
            extension: "CR2".into(),
            bytes: std::sync::Arc::new(b"II*\0\x10\0\0\0CR\x02\0nep-cr2".to_vec()),
        }),
    }
}

fn info(object: &str) -> CaptureInfo {
    CaptureInfo {
        object: Some(object.to_string()),
        ..CaptureInfo::default()
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().to_lowercase())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn ext_count(names: &[String], ext: &str) -> usize {
    names.iter().filter(|n| n.ends_with(ext)).count()
}

#[test]
fn both_keeps_the_original_apart_so_processing_sees_each_frame_once() {
    let tmp = tempfile::tempdir().unwrap();
    let night = tmp.path().join("2026-01-15");
    for (target, n) in [("M42", 3u32), ("NGC 2244", 2)] {
        let dir = night
            .join(safe_name(target))
            .join(CaptureSet::lights(180.0, 3).iso(800).label());
        for i in 0..n {
            let paths = save_frame(
                &frame(true, i),
                &info(target),
                &dir,
                SaveFormat::Both,
                FrameKind::Light,
            )
            .unwrap();
            assert_eq!(paths.len(), 2);
            assert!(paths[0].extension().unwrap() == "fits", "{paths:?}");
            assert!(paths[1].starts_with(dir.join(ORIGINALS_DIR)), "{paths:?}");
        }
        let top = files(&dir);
        assert_eq!(ext_count(&top, ".fits"), n as usize, "{top:?}");
        assert_eq!(ext_count(&top, ".cr2"), 0, "{top:?}");
        let orig = files(&dir.join(ORIGINALS_DIR));
        assert_eq!(ext_count(&orig, ".cr2"), n as usize, "{orig:?}");
    }
    // zoals de automatische verwerking de nacht leest: per doel, elke opname één keer
    let frames = session::scan(&night);
    let lights: Vec<_> = frames
        .iter()
        .filter(|f| f.kind == Some(session::FrameKind::Light))
        .collect();
    assert_eq!(lights.len(), 5, "{frames:?}");
    let mut objects = session::objects(&frames);
    objects.sort();
    assert_eq!(
        objects,
        vec![
            (Some("M42".to_string()), 3),
            (Some("NGC 2244".to_string()), 2)
        ]
    );
}

#[test]
fn raw_and_fits_alone_and_a_camera_without_original() {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let raw = save_frame(
        &frame(true, 1),
        &info("M42"),
        &d.join("raw"),
        SaveFormat::Raw,
        FrameKind::Light,
    )
    .unwrap();
    assert_eq!(raw.len(), 1);
    assert_eq!(files(&d.join("raw")).len(), 1);
    assert!(files(&d.join("raw"))[0].ends_with(".cr2"));
    let fits = save_frame(
        &frame(true, 1),
        &info("M42"),
        &d.join("fits"),
        SaveFormat::Fits,
        FrameKind::Light,
    )
    .unwrap();
    assert_eq!(fits.len(), 1);
    assert!(files(&d.join("fits"))[0].ends_with(".fits"));
    // geen origineel (simulator, astrocamera): altijd één FITS, geen lege submap
    let none = save_frame(
        &frame(false, 1),
        &info("M42"),
        &d.join("geen"),
        SaveFormat::Both,
        FrameKind::Light,
    )
    .unwrap();
    assert_eq!(none.len(), 1);
    assert!(!d.join("geen").join(ORIGINALS_DIR).exists());
    // dezelfde begintijd twee keer: nieuwe naam, niets overschreven (ook niet in .origineel)
    let a = save_frame(
        &frame(true, 9),
        &info("M42"),
        &d.join("twee"),
        SaveFormat::Both,
        FrameKind::Flat,
    )
    .unwrap();
    let b = save_frame(
        &frame(true, 9),
        &info("M42"),
        &d.join("twee"),
        SaveFormat::Both,
        FrameKind::Flat,
    )
    .unwrap();
    assert_ne!(a[0], b[0]);
    assert_ne!(a[1], b[1]);
    assert!(a[0]
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("flat_"));
    let h = nachtwacht_imaging::fits::read_header(&a[0]).unwrap();
    assert_eq!(h.get("IMAGETYP"), Some("FLAT"));
}

fn settings_with(apparatuur: serde_json::Value) -> Settings {
    let tmp = std::env::temp_dir().join(format!("ng-seq-save-{}.json", std::process::id()));
    let mut s = Settings::load(&tmp);
    s.data["apparatuur"] = apparatuur;
    s
}

#[test]
fn equipment_reads_the_driver_choice_as_the_app_saves_it() {
    // zo bewaart Apparatuur de keuze (DriverChoice met de sleutel "driver")
    let s = settings_with(serde_json::json!({
        "montering": {"driver": "ioptron", "poort": "COM3", "baud": 0},
        "camera": {"driver": "canon", "id": ""},
    }));
    let e = Equipment::from_settings(&s);
    assert!(e.has_camera && e.has_mount && e.dslr, "{e:?}");
    assert_eq!(e.default_save(), SaveFormat::Both);
    let none = Equipment::from_settings(&settings_with(serde_json::json!({
        "montering": {"driver": "geen"},
        "camera": {"driver": "geen"},
    })));
    assert!(!none.has_camera && !none.has_mount);
    // een astrocamera (Alpaca) zonder origineel bestand: FITS
    let mut s = settings_with(serde_json::json!({
        "camera": {"driver": "alpaca", "host": "localhost", "poort": 11111, "nummer": 0},
    }));
    s.data["equipment"]["camera"] = serde_json::json!("ZWO ASI2600MC Pro");
    let astro = Equipment::from_settings(&s);
    assert!(astro.has_camera && !astro.dslr);
    assert_eq!(astro.default_save(), SaveFormat::Fits);
}

#[test]
fn the_check_warns_when_cr2_alone_would_mix_targets_in_processing() {
    let site = Site::default();
    let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
    let plan = |fmt: SaveFormat| {
        NightPlan::builder("twee")
            .utc_offset_min(60)
            .block(
                TargetBlock::new(Target::new("M42", 5.588, -5.39))
                    .set(CaptureSet::lights(120.0, 10).iso(800).save(fmt)),
            )
            .block(
                TargetBlock::new(Target::new("NGC 2244", 6.53, 4.95))
                    .set(CaptureSet::lights(120.0, 10).iso(800).save(fmt)),
            )
            .end(EndActions {
                process: true,
                ..EndActions::default()
            })
            .build()
    };
    let eq = Equipment::simulator();
    let warn = |fmt| {
        analyse(&plan(fmt), &site, date, &eq, None, None)
            .issues
            .iter()
            .any(|i| i.level == IssueLevel::Warning && i.text.contains("alleen CR2"))
    };
    assert!(warn(SaveFormat::Raw));
    assert!(!warn(SaveFormat::Both));
    assert!(!warn(SaveFormat::Fits));
}
