//! Tests van de COM-laag op Windows, tegen objecten die op elke Windows-installatie bestaan
//! (`Scripting.Dictionary`, `Scripting.FileSystemObject`). Een ASCOM Platform is niet nodig.

use super::com::{test_array, Apartment, Object, Variant};
use super::*;
use windows_sys::Win32::System::Variant::{VT_I4, VT_R8, VT_VARIANT};

fn text(v: &Value) -> String {
    format!("{v:?}")
}

fn s(x: &str) -> Value {
    Value::Str(x.into())
}

#[test]
fn dictionary_methods_and_properties() {
    let _apartment = Apartment::enter().unwrap();
    let d = Object::create("Scripting.Dictionary").unwrap();
    // Property put zonder index (benoemd argument DISPID_PROPERTYPUT).
    d.put("CompareMode", &Value::Int(1)).unwrap();
    assert_eq!(d.get("CompareMode", &[]).unwrap().int("").unwrap(), 1);
    // Methode met twee argumenten (volgorde omgekeerd in DISPPARAMS).
    let values = [
        ("tekst", s("hallo wereld ✓")),
        ("bool", Value::Bool(true)),
        ("int", Value::Int(-123_456)),
        ("short", Value::Short(-7)),
        ("float", Value::Float(2.75)),
        ("date", Value::Date(45_000.25)),
    ];
    for (k, v) in &values {
        d.call("Add", &[s(k), v.clone()]).unwrap();
    }
    assert_eq!(d.get("Count", &[]).unwrap().int("").unwrap(), 6);
    // Property get met argument; CompareMode 1 vergelijkt zonder hoofdletters.
    let got = |k: &str| text(&d.get("Item", &[s(k)]).unwrap());
    assert_eq!(got("TEKST"), "Str(\"hallo wereld ✓\")");
    assert_eq!(got("bool"), "Bool(true)");
    assert_eq!(got("int"), "Int(-123456)");
    assert_eq!(got("short"), "Int(-7)");
    assert_eq!(got("float"), "Float(2.75)");
    assert_eq!(got("date"), "Date(45000.25)");
    assert!(!d.call("Exists", &[s("nee")]).unwrap().bool("").unwrap());
    // Property put met index.
    d.put_with("Item", &[s("int")], &Value::Int(5)).unwrap();
    assert_eq!(got("int"), "Int(5)");
    // SAFEARRAY van VARIANT.
    let keys = d.call("Keys", &[]).unwrap();
    let Value::Array(keys) = keys else {
        panic!("geen array: {keys:?}")
    };
    assert_eq!(
        keys.iter().map(text).collect::<Vec<_>>(),
        values.iter().map(|(k, _)| text(&s(k))).collect::<Vec<_>>()
    );
    // _NewEnum van een Dictionary geeft de sleutels.
    assert_eq!(d.items().unwrap().len(), 6);
}

#[test]
fn errors_from_com_are_mapped() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let _apartment = Apartment::enter().unwrap();
    let d = Object::create("Scripting.Dictionary").unwrap();
    for _ in 0..2 {
        // De tweede keer uit de DISPID-buffer.
        assert!(matches!(
            d.get("BestaatNiet", &[]),
            Err(DeviceError::NotSupported(m)) if m.contains("BestaatNiet")
        ));
    }
    d.call("Add", &[s("a"), Value::Int(1)]).unwrap();
    // Dubbele sleutel: DISP_E_EXCEPTION met een omschrijving in EXCEPINFO.
    match d.call("Add", &[s("a"), Value::Int(2)]) {
        Err(DeviceError::Driver { message, .. }) => assert!(!message.trim().is_empty()),
        other => panic!("{other:?}"),
    }
    let e = Object::create("Nightgazer.BestaatNiet.Telescope")
        .err()
        .unwrap();
    assert!(
        matches!(&e, DeviceError::NotSupported(m) if m.contains("Nightgazer.BestaatNiet.Telescope")),
        "{e:?}"
    );
}

#[test]
fn file_system_object_returns_objects_and_collections() {
    let _apartment = Apartment::enter().unwrap();
    let fso = Object::create("Scripting.FileSystemObject").unwrap();
    let p = fso
        .call("BuildPath", &[s("C:\\map"), s("bestand.txt")])
        .unwrap();
    assert_eq!(p.string("").unwrap(), "C:\\map\\bestand.txt");
    assert!(fso
        .call("GetTempName", &[])
        .unwrap()
        .string("")
        .unwrap()
        .ends_with(".tmp"));
    // Methode die een object geeft; eigenschap van dat object.
    let Value::Object(folder) = fso.call("GetSpecialFolder", &[Value::Int(0)]).unwrap() else {
        panic!("geen object")
    };
    let path = folder.get("Path", &[]).unwrap().string("").unwrap();
    assert!(fso
        .call("FolderExists", &[s(&path)])
        .unwrap()
        .bool("")
        .unwrap());
    // Verzameling van objecten via _NewEnum.
    let drives = fso.get("Drives", &[]).unwrap().list("Drives").unwrap();
    assert!(!drives.is_empty());
    assert!(drives.iter().all(|d| matches!(d, Value::Object(_))));
}

#[test]
fn variants_round_trip() {
    let _apartment = Apartment::enter().unwrap();
    for v in [
        Value::Empty,
        Value::Bool(false),
        Value::Bool(true),
        Value::Int(i32::MIN as i64),
        Value::Short(i16::MAX),
        Value::Float(-0.125),
        Value::Date(-1.25),
        s(""),
        s("ñ ✓ 星"),
    ] {
        let back = Variant::from_value(&v).unwrap().to_value().unwrap();
        let expect = match &v {
            Value::Short(n) => Value::Int(*n as i64),
            x => x.clone(),
        };
        assert_eq!(text(&back), text(&expect));
    }
    // Past niet in 32 bits: als double.
    let big = Variant::from_value(&Value::Int(1 << 40))
        .unwrap()
        .to_value()
        .unwrap();
    assert_eq!(text(&big), text(&Value::Float((1u64 << 40) as f64)));
}

#[test]
fn image_arrays_become_rows() {
    let _apartment = Apartment::enter().unwrap();
    // [x][y], 3 breed en 2 hoog, waarde 10·y + x.
    let a = test_array(VT_I4, &[3, 2], 0, |i| (10 * i[1] + i[0]) as f64);
    assert_eq!(a.to_pixels().unwrap(), (3, 2, 1, vec![0, 1, 2, 10, 11, 12]));
    // Ondergrens 1 (VB-stijl) mag ook.
    let a = test_array(VT_I4, &[3, 2], 1, |i| (10 * i[1] + i[0]) as f64);
    assert_eq!(a.to_pixels().unwrap(), (3, 2, 1, vec![0, 1, 2, 10, 11, 12]));
    // Kleur: [x][y][vlak], vlak na vlak.
    let a = test_array(VT_I4, &[2, 2, 3], 0, |i| {
        (100 * i[2] + 10 * i[1] + i[0]) as f64
    });
    let (w, h, p, data) = a.to_pixels().unwrap();
    assert_eq!((w, h, p), (2, 2, 3));
    assert_eq!(
        data,
        vec![0, 1, 10, 11, 100, 101, 110, 111, 200, 201, 210, 211]
    );
    // Doubles worden afgerond en begrensd.
    let a = test_array(
        VT_R8,
        &[2, 1],
        0,
        |i| if i[0] == 0 { -3.0 } else { 70_000.4 },
    );
    assert_eq!(a.to_pixels().unwrap(), (2, 1, 1, vec![0, 65_535]));
    // Elementen als VARIANT.
    let a = test_array(VT_VARIANT, &[2, 2], 0, |i| (10 * i[1] + i[0]) as f64);
    assert_eq!(a.to_pixels().unwrap(), (2, 2, 1, vec![0, 1, 10, 11]));
    // Een 1-D array is geen beeld.
    let a = test_array(VT_I4, &[4], 0, |i| i[0] as f64);
    assert!(a.to_pixels().is_err());
}

#[test]
fn worker_thread_creates_and_uses_the_object() {
    let w = Worker::spawn("Scripting.Dictionary", platform_factory());
    let n = w
        .run("Add", QUICK, |s| {
            s.ensure_object()?;
            s.call("Add", &[Value::Str("k".into()), Value::Int(1)])?;
            s.int("Count")
        })
        .unwrap();
    assert_eq!(n, 1);
    // Vanaf een andere thread; elke opdracht wekt de COM-thread direct (geen 100 ms wachten).
    let w = std::thread::spawn(move || {
        let t = Instant::now();
        for _ in 0..50 {
            assert_eq!(w.run("Count", QUICK, |s| s.int("Count")).unwrap(), 1);
        }
        assert!(
            t.elapsed() < Duration::from_millis(2500),
            "{:?}",
            t.elapsed()
        );
        w
    })
    .join()
    .unwrap();
    let t = Instant::now();
    drop(w);
    assert!(t.elapsed() < Duration::from_secs(3));
}

#[test]
fn devices_report_clear_errors_without_ascom() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    assert!(available());
    // Geen ASCOM-driver: geen Connected-eigenschap.
    let mut f = AscomFocuser::new("Scripting.Dictionary");
    assert!(matches!(f.connect(), Err(DeviceError::NotSupported(_))));
    assert_eq!(f.is_connected(), Ok(false));
    let mut m = AscomMount::new("Nightgazer.BestaatNiet.Telescope");
    assert!(matches!(m.connect(), Err(DeviceError::NotSupported(t)) if t.contains("32-bits")));
    assert!(matches!(m.status(), Err(DeviceError::NotConnected(_))));
    assert!(matches!(
        setup_dialog("Nightgazer.BestaatNiet.Telescope"),
        Err(DeviceError::NotSupported(_))
    ));
    let t = Instant::now();
    drop((f, m));
    assert!(t.elapsed() < Duration::from_secs(3));
}

#[test]
fn driver_list_without_platform_is_empty() {
    let version = platform_version();
    for k in DeviceKind::ALL {
        let list = list_drivers(k);
        if version.is_none() {
            assert!(list.is_empty(), "{k:?}: {list:?}");
        }
        assert!(list
            .iter()
            .all(|e| !e.progid.is_empty() && !e.name.is_empty()));
    }
}
