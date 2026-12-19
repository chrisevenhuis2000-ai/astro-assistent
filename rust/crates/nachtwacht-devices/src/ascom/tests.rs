//! Platformonafhankelijke tests: foutvertaling, datums, pixelvolgorde, de COM-thread en de
//! apparaatlogica tegen een nep-driver.

use super::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

// ───────────────────────────── Nep-driver ─────────────────────────────

type Log = Arc<Mutex<Vec<String>>>;

/// Een driver als tabel: `get` leest `props`, `put` schrijft erin, `call` zoekt eerst
/// `Naam(args)`, dan `Naam`, en geeft anders `Empty`. Een waarde `Str("!fout")` geeft een
/// `Invalid`-fout, `Str("!traag:<ms>")` laat de aanroep zo lang duren.
struct Fake {
    props: RefCell<HashMap<String, Value>>,
    items: Vec<Value>,
    image: Option<Pixels>,
    log: Log,
}

impl Fake {
    fn new(props: Vec<(&str, Value)>, log: Log) -> Fake {
        Fake {
            props: RefCell::new(props.into_iter().map(|(k, v)| (k.to_string(), v)).collect()),
            items: Vec::new(),
            image: None,
            log,
        }
    }

    fn object(props: Vec<(&str, Value)>) -> Value {
        Value::Object(Rc::new(Fake::new(props, Log::default())))
    }

    fn collection(items: Vec<Value>) -> Value {
        let mut f = Fake::new(vec![], Log::default());
        f.items = items;
        Value::Object(Rc::new(f))
    }

    fn note(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }

    fn answer(&self, v: Option<Value>, name: &str) -> Result<Value> {
        match v {
            Some(Value::Str(s)) if s == "!fout" => {
                Err(DeviceError::Invalid(format!("{name} geweigerd")))
            }
            Some(Value::Str(s)) if s.starts_with("!traag:") => {
                let ms: u64 = s[7..].parse().unwrap();
                std::thread::sleep(Duration::from_millis(ms));
                Ok(Value::Empty)
            }
            Some(v) => Ok(v),
            None => Err(DeviceError::NotSupported(format!("{name} bestaat niet"))),
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        if !self.props.borrow().is_empty() {
            self.note("drop".into());
        }
    }
}

fn args_text(args: &[Value]) -> String {
    args.iter()
        .map(|a| format!("{a:?}"))
        .collect::<Vec<_>>()
        .join(",")
}

impl Dispatch for Fake {
    fn get(&self, name: &str, args: &[Value]) -> Result<Value> {
        let key = if args.is_empty() {
            name.to_string()
        } else {
            format!("{name}({})", args_text(args))
        };
        let v = self.props.borrow().get(&key).cloned();
        self.answer(v, name)
    }

    fn put(&self, name: &str, value: &Value) -> Result<()> {
        self.note(format!("put {name}={value:?}"));
        let old = self.props.borrow().get(name).cloned();
        if let Some(Value::Str(s)) = &old {
            if s.starts_with('!') {
                return self.answer(old, name).map(|_| ());
            }
        }
        self.props
            .borrow_mut()
            .insert(name.to_string(), value.clone());
        Ok(())
    }

    fn call(&self, name: &str, args: &[Value]) -> Result<Value> {
        self.note(format!("call {name}({})", args_text(args)));
        let props = self.props.borrow();
        let v = props
            .get(&format!("{name}({})", args_text(args)))
            .or_else(|| props.get(name))
            .cloned()
            .unwrap_or(Value::Empty);
        drop(props);
        self.answer(Some(v), name)
    }

    fn items(&self) -> Result<Vec<Value>> {
        Ok(self.items.clone())
    }

    fn image(&self, _name: &str) -> Result<Pixels> {
        self.image
            .clone()
            .ok_or_else(|| DeviceError::NotSupported("geen beeld".into()))
    }
}

/// Een fabriek die op de COM-thread een nep-driver bouwt met de eigenschappen uit `build`.
fn factory(build: fn() -> Fake, log: Log) -> Factory {
    Box::new(move |_progid: &str| {
        let mut f = build();
        f.log = log.clone();
        Ok(Box::new(f) as Box<dyn Dispatch>)
    })
}

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

// ───────────────────────────── Fouten ─────────────────────────────

#[test]
fn ascom_error_codes_follow_the_alpaca_table() {
    let k = |code: u32| map_hresult(code as i32, "tekst van de driver", "Iets");
    assert!(matches!(k(0x8004_0400), DeviceError::NotSupported(m) if m == "tekst van de driver"));
    assert!(matches!(k(0x8004_040C), DeviceError::NotSupported(_)));
    for c in [
        0x8004_0401,
        0x8004_0402,
        0x8004_0408,
        0x8004_0409,
        0x8004_040B,
    ] {
        assert!(matches!(k(c), DeviceError::Invalid(_)), "{c:X}");
    }
    assert!(matches!(k(0x8004_0407), DeviceError::NotConnected(_)));
    assert_eq!(
        k(0x8004_0500),
        DeviceError::Driver {
            code: 0x500,
            message: "tekst van de driver".into()
        }
    );
    // DISP_E_MEMBERNOTFOUND, DISP_E_UNKNOWNNAME, E_NOTIMPL
    for c in [0x8002_0003, 0x8002_0006, 0x8000_4001] {
        assert!(matches!(k(c), DeviceError::NotSupported(_)), "{c:X}");
    }
    assert!(matches!(k(0x8007_0057), DeviceError::Invalid(_)));
    assert!(matches!(k(0x8001_0108), DeviceError::Io(_)));
    assert!(matches!(k(0x8001_010A), DeviceError::Timeout(_)));
    assert!(
        matches!(k(0x8000_4005), DeviceError::Driver { code, .. } if code == 0x8000_4005_u32 as i32)
    );
}

#[test]
fn error_without_description_names_code_and_member() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let e = map_hresult(0x8000_4005_u32 as i32, "  ", "Slewing");
    assert!(e.to_string().contains("0x80004005"), "{e}");
    assert!(e.to_string().contains("Slewing"), "{e}");
    let e = map_hresult(0x8002_0006_u32 as i32, "", "EquatorialSystem");
    assert!(matches!(&e, DeviceError::NotSupported(m) if m.contains("EquatorialSystem")));
}

#[test]
fn class_not_registered_explains_the_likely_cause() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    for code in [0x8004_0154_u32, 0x8004_01F3] {
        let e = create_error("ASCOM.Iets.Telescope", code as i32);
        let DeviceError::NotSupported(m) = e else {
            panic!("verkeerde soort")
        };
        assert!(m.contains("ASCOM.Iets.Telescope"));
        assert!(m.contains("32-bits"));
        assert!(m.contains("Alpaca"));
    }
    assert!(matches!(
        create_error("X", 0x8007_0005_u32 as i32),
        DeviceError::Io(_)
    ));
}

// ───────────────────────────── Datums ─────────────────────────────

fn utc(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

#[test]
fn ole_dates_convert_both_ways() {
    assert_eq!(ole_to_utc(0.0), Some(utc("1899-12-30T00:00:00Z")));
    assert_eq!(ole_to_utc(2.5), Some(utc("1900-01-01T12:00:00Z")));
    assert_eq!(ole_to_utc(25_569.0), Some(utc("1970-01-01T00:00:00Z")));
    // Negatief: de dag telt terug, het deel achter de komma vooruit.
    assert_eq!(ole_to_utc(-1.25), Some(utc("1899-12-29T06:00:00Z")));
    assert_eq!(utc_to_ole(utc("1899-12-29T06:00:00Z")), -1.25);
    assert_eq!(utc_to_ole(utc("1970-01-01T00:00:00Z")), 25_569.0);
    for s in [
        "2024-03-09T21:45:12.345Z",
        "2000-01-01T00:00:00Z",
        "1899-12-30T23:59:59.999Z",
        "1850-06-01T18:00:00Z",
    ] {
        let t = utc(s);
        assert_eq!(ole_to_utc(utc_to_ole(t)), Some(t), "{s}");
    }
    assert_eq!(ole_to_utc(f64::NAN), None);
}

#[test]
fn text_times_are_read_too() {
    let v = Value::Str("2024-03-09T21:45:12.5".into());
    assert_eq!(v.date("x").unwrap(), utc("2024-03-09T21:45:12.5Z"));
    assert!(Value::Bool(true).date("x").is_err());
}

// ───────────────────────────── Pixels ─────────────────────────────

#[test]
fn safearray_order_becomes_rows() {
    // [x][y] met de eerste index het snelst: in het geheugen staat rij 0, dan rij 1.
    let (w, h) = (3, 2);
    let mem: Vec<u16> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (10 * y + x) as u16))
        .collect();
    assert_eq!(safearray_index(w, h, 2, 1, 0), 5);
    let out = from_safearray(w, h, 1, |i| mem[i]);
    assert_eq!(out, vec![0, 1, 2, 10, 11, 12]);
    // Drie vlakken: vlak na vlak.
    let mem3: Vec<u16> = (0..3)
        .flat_map(|p| (0..h).flat_map(move |y| (0..w).map(move |x| (100 * p + 10 * y + x) as u16)))
        .collect();
    let out = from_safearray(w, h, 3, |i| mem3[i]);
    assert_eq!(&out[..6], &[0, 1, 2, 10, 11, 12]);
    assert_eq!(&out[12..], &[200, 201, 202, 210, 211, 212]);
}

#[test]
fn clamping_to_16_bits() {
    assert_eq!(clamp16(-5), 0);
    assert_eq!(clamp16(70_000), 65_535);
    assert_eq!(clamp16f(-0.4), 0);
    assert_eq!(clamp16f(12.6), 13);
    assert_eq!(clamp16f(1e9), 65_535);
    assert_eq!(clamp16f(f64::NAN), 0);
}

#[test]
fn swapped_image_is_turned_back() {
    // Het echte beeld is 3 breed en 2 hoog; de driver gaf het als [y][x].
    let wrong: Pixels = (2, 3, 1, vec![0, 10, 1, 11, 2, 12]);
    let (w, h, p, data) = fix_orientation(wrong, (3, 2));
    assert_eq!((w, h, p), (3, 2, 1));
    assert_eq!(data, vec![0, 1, 2, 10, 11, 12]);
    // Klopt al, of vierkant: niets doen.
    let right: Pixels = (3, 2, 1, vec![0, 1, 2, 10, 11, 12]);
    assert_eq!(fix_orientation(right.clone(), (3, 2)), right);
    let square: Pixels = (2, 2, 1, vec![1, 2, 3, 4]);
    assert_eq!(fix_orientation(square.clone(), (2, 2)), square);
}

// ───────────────────────────── Overig ─────────────────────────────

#[test]
fn driver_list_is_deduplicated_and_sorted() {
    let e = |p: &str, n: &str| AscomDriverEntry {
        progid: p.into(),
        name: n.into(),
    };
    let out = merge_entries(vec![
        e("ASCOM.Simulator.Telescope", "Telescope Simulator for .NET"),
        e("ASCOM.iOptron.Telescope", "iOptron Commander"),
        e("ascom.simulator.telescope", "dubbel"),
        e("ASCOM.Zonder.Naam", ""),
        e("", "leeg"),
    ]);
    let names: Vec<&str> = out.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "ASCOM.Zonder.Naam",
            "iOptron Commander",
            "Telescope Simulator for .NET"
        ]
    );
}

#[test]
fn value_accessors_convert_sensibly() {
    assert!(Value::Int(-1).bool("x").unwrap());
    assert!(!Value::Short(0).bool("x").unwrap());
    assert_eq!(Value::Float(2.6).int("x").unwrap(), 3);
    assert_eq!(Value::Short(-2).float("x").unwrap(), -2.0);
    assert_eq!(Value::Empty.string("x").unwrap(), "");
    assert!(Value::Int(1 << 40).i32("x").is_err());
    assert!(matches!(
        Value::Str("abc".into()).int("x"),
        Err(DeviceError::Invalid(_))
    ));
    let list = Fake::collection(vec![Value::Str("a".into())]);
    assert_eq!(list.list("x").unwrap().len(), 1);
}

#[cfg(not(windows))]
#[test]
fn outside_windows_everything_says_not_available() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    assert!(!available());
    assert!(list_drivers(DeviceKind::Mount).is_empty());
    assert_eq!(platform_version(), None);
    let mut m = AscomMount::new("ASCOM.Simulator.Telescope");
    assert_eq!(m.kind(), DeviceKind::Mount);
    assert_eq!(m.progid(), "ASCOM.Simulator.Telescope");
    let e = m.connect().unwrap_err();
    assert!(matches!(&e, DeviceError::NotSupported(t) if t.contains("alleen op Windows")));
    assert_eq!(e, not_available());
    assert_eq!(m.is_connected(), Ok(false));
    assert!(matches!(m.status(), Err(DeviceError::NotConnected(_))));
    assert!(matches!(
        AscomCamera::new("x").connect(),
        Err(DeviceError::NotSupported(_))
    ));
    assert!(matches!(
        setup_dialog("ASCOM.Simulator.Telescope"),
        Err(DeviceError::NotSupported(_))
    ));
}

// ───────────────────────────── COM-thread ─────────────────────────────

fn plain() -> Fake {
    Fake::new(
        vec![
            ("Connected", Value::Bool(false)),
            ("Name", Value::Str("Nep".into())),
            ("Traag", Value::Str("!traag:300".into())),
        ],
        Log::default(),
    )
}

#[test]
fn worker_runs_jobs_on_its_own_thread() {
    let log = Log::default();
    let w = Worker::spawn("Nep.Driver", factory(plain, log.clone()));
    let caller = std::thread::current().id();
    let other = w
        .run("t", QUICK, move |s| {
            s.ensure_object()?;
            Ok(std::thread::current().id() != caller)
        })
        .unwrap();
    assert!(other);
    // Vanaf een andere thread gebruiken (de beheerder verhuist apparaten).
    let w = std::thread::spawn(move || {
        assert_eq!(w.run("Name", QUICK, |s| s.string("Name")).unwrap(), "Nep");
        w
    })
    .join()
    .unwrap();
    drop(w);
}

#[test]
fn slow_job_times_out_and_stale_jobs_are_skipped() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let w = Worker::spawn("Nep.Driver", factory(plain, Log::default()));
    w.run("t", QUICK, |s| s.ensure_object()).unwrap();
    let short = Duration::from_millis(50);
    let e = w
        .run("Traag", short, |s| s.call("Traag", &[]).map(|_| ()))
        .unwrap_err();
    assert!(
        matches!(&e, DeviceError::Timeout(m) if m.contains("Traag")),
        "{e:?}"
    );
    // Deze komt pas na de trage aan de beurt, als de aanroeper al opgaf: niet uitvoeren.
    let ran = Arc::new(AtomicBool::new(false));
    let r2 = ran.clone();
    let e = w
        .run("later", short, move |_| {
            r2.store(true, Ordering::SeqCst);
            Ok(())
        })
        .unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)));
    // Afbreken wordt wel altijd nog uitgevoerd.
    let aborted = Arc::new(AtomicBool::new(false));
    let a2 = aborted.clone();
    let _ = w.run_always("AbortSlew", short, move |_| {
        a2.store(true, Ordering::SeqCst);
        Ok(())
    });
    // Wachten tot de trage klaar is en de rij leeg.
    w.run("sync", QUICK, |_| Ok(())).unwrap();
    assert!(!ran.load(Ordering::SeqCst));
    assert!(aborted.load(Ordering::SeqCst));
}

#[test]
fn a_panicking_job_does_not_kill_the_thread() {
    let w = Worker::spawn("Nep.Driver", factory(plain, Log::default()));
    let r: Result<()> = w.run("boem", QUICK, |_| panic!("test"));
    assert!(matches!(r, Err(DeviceError::Io(_))));
    assert_eq!(w.run("ok", QUICK, |_| Ok(5)).unwrap(), 5);
}

#[test]
fn drop_disconnects_releases_and_does_not_hang() {
    let log = Log::default();
    let mut f = AscomFocuser::with_factory("Nep.Focuser", factory(plain, log.clone()));
    assert_eq!(f.is_connected(), Ok(false));
    f.connect().unwrap();
    assert_eq!(f.is_connected(), Ok(true));
    let t = Instant::now();
    drop(f);
    assert!(t.elapsed() < Duration::from_secs(2));
    assert_eq!(
        logged(&log),
        vec![
            "put Connected=Bool(true)",
            "put Connected=Bool(false)",
            "drop"
        ]
    );
}

#[test]
fn disconnect_releases_the_object_and_connect_makes_a_new_one() {
    let log = Log::default();
    let mut f = AscomFilterWheel::with_factory("Nep.Wiel", factory(plain, log.clone()));
    f.connect().unwrap();
    f.disconnect().unwrap();
    assert_eq!(f.is_connected(), Ok(false));
    assert!(matches!(f.status(), Err(DeviceError::NotConnected(_))));
    f.connect().unwrap();
    assert_eq!(
        logged(&log),
        vec![
            "put Connected=Bool(true)",
            "put Connected=Bool(false)",
            "drop",
            "put Connected=Bool(true)"
        ]
    );
}

#[test]
fn failed_connect_is_reported_and_retried_fresh() {
    fn refusing() -> Fake {
        Fake::new(
            vec![("Connected", Value::Str("!fout".into()))],
            Log::default(),
        )
    }
    let log = Log::default();
    let mut m = AscomMount::with_factory("Nep.Weigert", factory(refusing, log.clone()));
    assert!(matches!(m.connect(), Err(DeviceError::Invalid(_))));
    assert!(matches!(m.connect(), Err(DeviceError::Invalid(_))));
    // Twee keer een nieuw object, het eerste is losgelaten.
    assert_eq!(
        logged(&log),
        vec![
            "put Connected=Bool(true)",
            "drop",
            "put Connected=Bool(true)",
            "drop"
        ]
    );
}

// ───────────────────────────── Montering ─────────────────────────────

fn mount() -> Fake {
    Fake::new(
        vec![
            ("Connected", Value::Bool(false)),
            ("Name", Value::Str("Nep-montering".into())),
            ("Description", Value::Str("voor tests".into())),
            ("InterfaceVersion", Value::Int(3)),
            ("RightAscension", Value::Float(5.5)),
            ("Declination", Value::Float(-12.25)),
            ("EquatorialSystem", Value::Int(2)),
            ("Azimuth", Value::Float(180.0)),
            ("SiderealTime", Value::Float(7.0)),
            ("Tracking", Value::Bool(true)),
            ("TrackingRate", Value::Int(1)),
            ("Slewing", Value::Bool(false)),
            ("AtPark", Value::Bool(false)),
            ("AtHome", Value::Bool(false)),
            ("SideOfPier", Value::Int(1)),
            ("UTCDate", Value::Date(25_569.5)),
            ("SiteLatitude", Value::Float(52.0)),
            ("SiteLongitude", Value::Float(5.0)),
            ("CanSlewAsync", Value::Bool(true)),
            ("CanSync", Value::Bool(true)),
            ("CanPark", Value::Bool(true)),
            ("CanPulseGuide", Value::Int(-1)),
            ("CanMoveAxis(Int(0))", Value::Bool(true)),
            ("CanMoveAxis(Int(1))", Value::Bool(false)),
            (
                "AxisRates(Int(0))",
                Fake::collection(vec![
                    Fake::object(vec![
                        ("Minimum", Value::Float(0.0)),
                        ("Maximum", Value::Float(4.0)),
                    ]),
                    Value::Int(7), // geen rate-object: overgeslagen
                ]),
            ),
            (
                "TrackingRates",
                Fake::collection(vec![Value::Int(0), Value::Int(2), Value::Int(9)]),
            ),
            (
                "DestinationSideOfPier(Float(1.0),Float(2.0))",
                Value::Int(0),
            ),
            ("Park", Value::Str("!traag:1500".into())),
            ("AbortSlew", Value::Str("!fout".into())),
        ],
        Log::default(),
    )
}

#[test]
fn mount_info_caps_and_status() {
    let log = Log::default();
    let mut m = AscomMount::with_factory("Nep.Telescope", factory(mount, log.clone()));
    assert!(matches!(m.caps(), Err(DeviceError::NotConnected(_))));
    m.connect().unwrap();
    let info = m.info().unwrap();
    assert_eq!(info.name, "Nep-montering");
    assert_eq!(info.description, "voor tests");
    assert_eq!(info.driver_info, "");
    assert_eq!(info.interface_version, Some(3));

    let caps = m.caps().unwrap();
    assert!(caps.can_slew && caps.can_sync && caps.can_park && caps.can_pulse_guide);
    assert!(!caps.can_unpark && !caps.can_find_home && !caps.can_set_tracking);
    assert!(caps.can_report_pier_side);
    assert_eq!(caps.axis_rates[0], vec![(0.0, 4.0)]);
    assert!(caps.axis_rates[1].is_empty());
    assert_eq!(
        caps.tracking_rates,
        vec![TrackingRate::Sidereal, TrackingRate::Solar]
    );

    let st = m.status().unwrap();
    assert_eq!((st.ra_h, st.dec_deg), (5.5, -12.25));
    assert_eq!(st.equinox, Equinox::J2000);
    assert_eq!(st.alt_deg, None);
    assert_eq!(st.az_deg, Some(180.0));
    assert!(st.tracking);
    assert_eq!(st.tracking_rate, TrackingRate::Lunar);
    assert_eq!(st.pier_side, PierSide::West);
    assert_eq!(st.utc, Some(utc("1970-01-01T12:00:00Z")));
    assert_eq!(
        (st.site_lat_deg, st.site_lon_deg, st.site_elevation_m),
        (Some(52.0), Some(5.0), None)
    );
    assert_eq!(m.destination_pier_side(1.0, 2.0).unwrap(), PierSide::East);
}

#[test]
fn mount_tracking_rates_fall_back_to_sidereal() {
    fn bare() -> Fake {
        Fake::new(vec![("Connected", Value::Bool(false))], Log::default())
    }
    let mut m = AscomMount::with_factory("Nep.Kaal", factory(bare, Log::default()));
    m.connect().unwrap();
    let caps = m.caps().unwrap();
    assert_eq!(caps.tracking_rates, vec![TrackingRate::Sidereal]);
    assert!(caps.axis_rates.iter().all(|r| r.is_empty()));
    assert!(!caps.can_report_pier_side);
    // Zonder RightAscension geen status.
    assert!(m.status().is_err());
}

#[test]
fn mount_commands_send_the_right_calls() {
    let log = Log::default();
    let mut m = AscomMount::with_factory("Nep.Telescope", factory(mount, log.clone()));
    m.connect().unwrap();
    log.lock().unwrap().clear();
    m.slew_to(3.5, 45.0).unwrap();
    m.sync_to(3.5, 45.0).unwrap();
    m.move_axis(Axis::Dec, -1.5).unwrap();
    m.pulse_guide(GuideDirection::West, 250).unwrap();
    m.set_tracking(false).unwrap();
    m.set_tracking_rate(TrackingRate::King).unwrap();
    // AbortSlew weigert (geparkeerd): geen fout.
    m.abort_slew().unwrap();
    m.set_site(52.1, 4.9, 3.0).unwrap();
    m.set_utc(utc("1970-01-02T00:00:00Z")).unwrap();
    assert_eq!(
        logged(&log),
        vec![
            "call SlewToCoordinatesAsync(Float(3.5),Float(45.0))",
            "call SyncToCoordinates(Float(3.5),Float(45.0))",
            "call MoveAxis(Int(1),Float(-1.5))",
            "call PulseGuide(Int(3),Int(250))",
            "put Tracking=Bool(false)",
            "put TrackingRate=Int(3)",
            "call MoveAxis(Int(0),Float(0.0))",
            "call MoveAxis(Int(1),Float(0.0))",
            "call AbortSlew()",
            "put SiteLatitude=Float(52.1)",
            "put SiteLongitude=Float(4.9)",
            "put SiteElevation=Float(3.0)",
            "put UTCDate=Date(25570.0)",
        ]
    );
}

#[test]
fn park_runs_in_the_background_and_status_stays_responsive() {
    let log = Log::default();
    let mut m = AscomMount::with_factory("Nep.Telescope", factory(mount, log.clone()));
    m.connect().unwrap();
    let before = m.status().unwrap();
    let t = Instant::now();
    m.park().unwrap();
    assert!(t.elapsed() < Duration::from_millis(500));
    // Park duurt 1,5 s; intussen de laatste waarden, met slewing = true, zonder te wachten.
    let during = m.status().unwrap();
    assert!(t.elapsed() < Duration::from_millis(1000));
    assert!(during.slewing);
    assert_eq!(during.ra_h, before.ra_h);
    // Daarna weer echte waarden.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let st = m.status().unwrap();
        if !st.slewing {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(logged(&log).contains(&"call Park()".to_string()));
}

#[test]
fn background_error_surfaces_on_next_status() {
    fn failing() -> Fake {
        let f = mount();
        f.props
            .borrow_mut()
            .insert("FindHome".into(), Value::Str("!fout".into()));
        f
    }
    let mut m = AscomMount::with_factory("Nep.Telescope", factory(failing, Log::default()));
    m.connect().unwrap();
    m.find_home().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let err = loop {
        match m.status() {
            Err(e) => break e,
            Ok(_) => {
                assert!(Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };
    assert!(matches!(err, DeviceError::Invalid(m) if m.contains("FindHome")));
    // Eén keer gemeld.
    assert!(m.status().is_ok());
}

// ───────────────────────────── Camera ─────────────────────────────

fn camera() -> Fake {
    let mut f = Fake::new(
        vec![
            ("Connected", Value::Bool(false)),
            ("Name", Value::Str("Nep-camera".into())),
            ("CameraXSize", Value::Int(4)),
            ("CameraYSize", Value::Int(2)),
            ("PixelSizeX", Value::Float(3.76)),
            ("PixelSizeY", Value::Float(3.76)),
            ("SensorType", Value::Int(2)),
            ("BayerOffsetX", Value::Int(1)),
            ("MaxBinX", Value::Short(4)),
            (
                "Gains",
                Fake::collection(vec![
                    Value::Str("ISO 100".into()),
                    Value::Str("ISO 800".into()),
                ]),
            ),
            ("OffsetMin", Value::Int(0)),
            ("OffsetMax", Value::Int(255)),
            ("CanAbortExposure", Value::Bool(true)),
            ("CameraState", Value::Int(2)),
            ("PercentCompleted", Value::Short(50)),
            ("ImageReady", Value::Bool(false)),
            ("CCDTemperature", Value::Float(-10.0)),
            ("Gain", Value::Short(1)),
            (
                "LastExposureStartTime",
                Value::Str("2024-03-09T21:45:12".into()),
            ),
            ("LastExposureDuration", Value::Float(2.0)),
        ],
        Log::default(),
    );
    // Gebind 2×2: 2 breed, 1 hoog.
    f.image = Some((2, 1, 1, vec![7, 9]));
    f
}

#[test]
fn camera_caps_status_exposure_and_download() {
    let log = Log::default();
    let mut c = AscomCamera::with_factory("Nep.Camera", factory(camera, log.clone()));
    c.connect().unwrap();
    let caps = c.caps().unwrap();
    assert_eq!((caps.width, caps.height), (4, 2));
    assert_eq!(caps.sensor, SensorType::Rggb);
    assert_eq!(caps.bayer_offset, (1, 0));
    assert_eq!(caps.max_bin, 4);
    assert_eq!(
        caps.gain,
        GainMode::List(vec!["ISO 100".into(), "ISO 800".into()])
    );
    assert_eq!(caps.offset_range, Some((0, 255)));
    assert!(caps.can_abort && !caps.can_stop);
    assert_eq!(caps.max_adu, 65_535);

    let st = c.status().unwrap();
    assert_eq!(st.state, CameraState::Exposing);
    assert_eq!(st.progress, Some(0.5));
    assert_eq!(st.gain, Some(1));
    assert_eq!(st.cooler_on, None);

    log.lock().unwrap().clear();
    c.start_exposure(&Exposure {
        seconds: 2.0,
        bin: 2,
        gain: Some(1),
        ..Exposure::default()
    })
    .unwrap();
    assert_eq!(
        logged(&log),
        vec![
            "put BinX=Short(2)",
            "put BinY=Short(2)",
            "put StartX=Int(0)",
            "put StartY=Int(0)",
            "put NumX=Int(2)",
            "put NumY=Int(1)",
            "put Gain=Short(1)",
            "call StartExposure(Float(2.0),Bool(true))",
        ]
    );
    let f = c.download().unwrap();
    assert_eq!((f.width, f.height, f.channels), (2, 1, 1));
    assert_eq!(f.data, vec![7, 9]);
    // Gebind Bayer-beeld: geen patroon meer.
    assert_eq!(f.sensor, SensorType::Mono);
    assert_eq!(f.bin, 2);
    assert_eq!(f.pixel_um, (7.52, 7.52));
    assert_eq!(f.start, utc("2024-03-09T21:45:12Z"));
    assert_eq!(f.exposure_s, 2.0);
    assert_eq!(f.temperature_c, Some(-10.0));
    assert_eq!(f.camera_name, "Nep-camera");
}

// ───────────────────────────── Focuser en filterwiel ─────────────────────────────

#[test]
fn focuser_caps_status_and_moves() {
    fn focuser() -> Fake {
        Fake::new(
            vec![
                ("Connected", Value::Bool(false)),
                ("Absolute", Value::Bool(true)),
                ("MaxStep", Value::Int(50_000)),
                ("Position", Value::Int(1234)),
                ("IsMoving", Value::Bool(true)),
                ("Temperature", Value::Float(8.5)),
            ],
            Log::default(),
        )
    }
    let log = Log::default();
    let mut f = AscomFocuser::with_factory("Nep.Focuser", factory(focuser, log.clone()));
    f.connect().unwrap();
    let caps = f.caps().unwrap();
    assert_eq!((caps.max_step, caps.max_increment), (50_000, 50_000));
    assert_eq!(caps.step_size_um, None);
    let st = f.status().unwrap();
    assert_eq!(st.position, 1234);
    assert!(st.moving);
    assert_eq!(st.temperature_c, Some(8.5));
    f.move_to(2000).unwrap();
    f.halt().unwrap();
    f.set_temp_comp(true).unwrap();
    assert_eq!(
        logged(&log)[1..],
        [
            "call Move(Int(2000))",
            "call Halt()",
            "put TempComp=Bool(true)"
        ]
    );
}

#[test]
fn filterwheel_names_offsets_and_moving() {
    fn wheel() -> Fake {
        Fake::new(
            vec![
                ("Connected", Value::Bool(false)),
                (
                    "Names",
                    Value::Array(vec![
                        Value::Str("L".into()),
                        Value::Str("R".into()),
                        Value::Str("Ha".into()),
                    ]),
                ),
                ("Position", Value::Short(-1)),
            ],
            Log::default(),
        )
    }
    let log = Log::default();
    let mut w = AscomFilterWheel::with_factory("Nep.Wiel", factory(wheel, log.clone()));
    w.connect().unwrap();
    let st = w.status().unwrap();
    assert_eq!(st.names, vec!["L", "R", "Ha"]);
    assert_eq!(st.focus_offsets, vec![0, 0, 0]);
    assert_eq!(st.position, None);
    w.set_position(2).unwrap();
    assert_eq!(w.status().unwrap().position, Some(2));
    assert_eq!(logged(&log)[1], "put Position=Short(2)");
    assert!(w.set_position(100_000).is_err());
}
