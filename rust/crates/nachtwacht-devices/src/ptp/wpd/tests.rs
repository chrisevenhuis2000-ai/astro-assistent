//! Platformonafhankelijke tests: USB-nummers, foutvertaling, blokrekenkunde en de eigen thread
//! met time-out en afbreken (met een nep-camera).

use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

// ───────────────────────────── USB-nummers ─────────────────────────────

#[test]
fn usb_ids_from_device_ids() {
    let cases: &[(&str, Option<u16>, Option<u16>)] = &[
        (
            r"\\?\usb#vid_04a9&pid_32d9#0123456789ab#{6ac27878-a6fa-4155-ba85-f98f491d4f33}",
            Some(0x04A9),
            Some(0x32D9),
        ),
        (
            r"\\?\USB#VID_04A9&PID_3218#5&2C6B4A0E&0&2#{6AC27878-A6FA-4155-BA85-F98F491D4F33}",
            Some(0x04A9),
            Some(0x3218),
        ),
        // Samengesteld apparaat (MI_00): de nummers staan er nog steeds in.
        (
            r"\\?\usb#vid_04b0&pid_0442&mi_00#7&1a2b3c4d&0&0000#{6ac27878-a6fa-4155-ba85-f98f491d4f33}",
            Some(0x04B0),
            Some(0x0442),
        ),
        // Geen USB (bv. een geheugenkaart via WPD-busenumerator).
        (
            r"\\?\swd#wpdbusenum#_??_usbstor#disk&ven_generic&prod_sd#{6ac27878-a6fa-4155-ba85-f98f491d4f33}",
            None,
            None,
        ),
        ("", None, None),
        ("vid_04a", None, None),
        ("vid_04a9x&pid_zzzz", Some(0x04A9), None),
        // Vijf cijfers is geen geldig nummer.
        ("vid_04a91&pid_00011", None, None),
        ("vid_ffff&pid_0000", Some(0xFFFF), Some(0)),
        // Niet-ASCII mag geen paniek geven.
        ("ünïcødé vid_é4a9", None, None),
    ];
    for (id, vid, pid) in cases {
        assert_eq!(usb_ids(id), (*vid, *pid), "{id}");
    }
}

#[test]
fn entry_uses_friendly_name_then_description_then_id() {
    let mut s = DeviceStrings {
        id: r"\\?\usb#vid_04a9&pid_32d9#1#{x}".into(),
        friendly_name: " Canon EOS 6D ".into(),
        manufacturer: "Canon Inc. ".into(),
        description: "Canon EOS 6D".into(),
    };
    let e = s.clone().into_entry();
    assert_eq!(e.name, "Canon EOS 6D");
    assert_eq!(e.manufacturer, "Canon Inc.");
    assert_eq!(e.vendor_id, Some(0x04A9));
    assert_eq!(e.product_id, Some(0x32D9));
    assert_eq!(e.id, s.id);
    s.friendly_name.clear();
    s.description = "Camera".into();
    assert_eq!(s.clone().into_entry().name, "Camera");
    s.description = "  ".into();
    assert_eq!(s.clone().into_entry().name, s.id);
}

// ───────────────────────────── Fouten ─────────────────────────────

#[test]
fn hresults_are_mapped() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let h = |u: u32| u as i32;
    let w = |code: u32| (0x8007_0000 | code) as i32;
    use win32_codes::*;
    // Toegang geweigerd: noemt de gebruikelijke verdachten.
    for hr in [h(0x8007_0005), w(ERROR_SHARING_VIOLATION)] {
        match map_hresult(hr, "0x1001") {
            DeviceError::Io(m) => {
                assert!(m.contains("EOS Utility"), "{m}");
                assert!(m.contains("Foto's"), "{m}");
            }
            e => panic!("{hr:X}: {e:?}"),
        }
    }
    assert!(matches!(
        map_hresult(w(ERROR_BUSY), "0x9116"),
        DeviceError::Timeout(m) if m.contains("bezig") && m.contains("0x9116")
    ));
    for code in [
        ERROR_DEVICE_NOT_CONNECTED,
        ERROR_GEN_FAILURE,
        ERROR_NOT_READY,
        ERROR_DEV_NOT_EXIST,
        ERROR_DEVICE_REMOVED,
        ERROR_NO_SUCH_DEVICE,
        ERROR_INVALID_HANDLE,
    ] {
        assert!(
            matches!(map_hresult(w(code), "x"), DeviceError::NotConnected(_)),
            "{code}"
        );
    }
    assert!(matches!(
        map_hresult(h(0x802A_0002), "x"),
        DeviceError::NotConnected(_)
    ));
    for code in [
        ERROR_FILE_NOT_FOUND,
        ERROR_PATH_NOT_FOUND,
        ERROR_NOT_FOUND,
        ERROR_INVALID_NAME,
    ] {
        assert!(
            matches!(map_hresult(w(code), "x"), DeviceError::NotConnected(m) if m.contains("niet gevonden")),
            "{code}"
        );
    }
    for hr in [
        w(ERROR_SEM_TIMEOUT),
        w(ERROR_TIMEOUT),
        w(WAIT_TIMEOUT),
        h(0x802A_0006),
    ] {
        assert!(
            matches!(map_hresult(hr, "x"), DeviceError::Timeout(_)),
            "{hr:X}"
        );
    }
    for code in [ERROR_CANCELLED, ERROR_OPERATION_ABORTED] {
        assert!(matches!(
            map_hresult(w(code), "x"),
            DeviceError::Cancelled(_)
        ));
    }
    for hr in [h(0x8000_4001), w(ERROR_NOT_SUPPORTED), h(0x8004_0154)] {
        assert!(
            matches!(map_hresult(hr, "x"), DeviceError::NotSupported(_)),
            "{hr:X}"
        );
    }
    assert!(matches!(
        map_hresult(h(0x8007_0057), "x"),
        DeviceError::Invalid(_)
    ));
    match map_hresult(h(0x8000_FFFF), "0x9128") {
        DeviceError::Driver { code, message } => {
            assert_eq!(code, h(0x8000_FFFF));
            assert!(message.contains("0x8000FFFF") && message.contains("0x9128"));
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(op_name(0x9116), "0x9116");
    assert_eq!(op_name(0x1001), "0x1001");
}

// ───────────────────────────── Blokken ─────────────────────────────

#[test]
fn chunk_size_is_clamped() {
    assert_eq!(chunk_size(None), DEFAULT_CHUNK);
    assert_eq!(chunk_size(Some(0)), DEFAULT_CHUNK);
    assert_eq!(chunk_size(Some(512)), MIN_CHUNK);
    assert_eq!(chunk_size(Some(512 << 10)), 512 << 10);
    assert_eq!(chunk_size(Some(u32::MAX)), MAX_CHUNK);
}

#[test]
fn next_read_and_read_more() {
    let c = 1000;
    assert_eq!(next_read(2500, 0, c), Some(1000));
    assert_eq!(next_read(2500, 2000, c), Some(500));
    assert_eq!(next_read(2500, 2500, c), None);
    assert_eq!(next_read(2500, 9999, c), None);
    assert_eq!(next_read(0, 0, c), None);
    // Onbekende grootte (en alles vanaf 4 GiB): blijven vragen.
    assert_eq!(next_read(UNKNOWN_SIZE, 123_456, c), Some(1000));
    assert_eq!(next_read(u64::MAX, u64::MAX - 1, c), Some(1000));
    // Blokgrootte 0 mag niet eindeloos lege verzoeken geven.
    assert_eq!(next_read(10, 0, 0), Some(1));
    // Een leeg blok stopt altijd; een kort blok alleen bij onbekende grootte.
    assert!(!read_more(2500, 1000, 0));
    assert!(read_more(2500, 1000, 400));
    assert!(read_more(UNKNOWN_SIZE, 1000, 1000));
    assert!(!read_more(UNKNOWN_SIZE, 1000, 999));
    assert_eq!(initial_capacity(25_000_000, c), 25_000_000);
    assert_eq!(initial_capacity(UNKNOWN_SIZE - 1, c), MAX_PREALLOC);
    assert_eq!(initial_capacity(UNKNOWN_SIZE, c), 1000);
}

/// Een nep-driver met `actual` bytes die als grootte `reported` opgeeft en per verzoek hooguit
/// `per_call` bytes levert.
fn fake_read(reported: u64, actual: usize, chunk: u32, per_call: usize) -> (Vec<u8>, usize) {
    let source: Vec<u8> = (0..actual).map(|i| (i % 251) as u8).collect();
    let mut pos = 0;
    let mut calls = 0;
    let out = read_loop(reported, chunk, "t", |n, out| {
        calls += 1;
        assert!(calls < 10_000, "eindeloze lus");
        let k = (n as usize).min(per_call).min(actual - pos);
        out.extend_from_slice(&source[pos..pos + k]);
        pos += k;
        Ok(k as u32)
    })
    .unwrap();
    assert_eq!(out[..], source[..out.len()]);
    (out, calls)
}

#[test]
fn read_loop_handles_sizes() {
    // Exacte grootte, veelvoud en rest.
    assert_eq!(fake_read(4000, 4000, 1000, usize::MAX), (vec_len(4000), 4));
    assert_eq!(fake_read(4500, 4500, 1000, usize::MAX).1, 5);
    // Grootte is een bovengrens: stopt bij het eerste lege blok.
    let (out, calls) = fake_read(10_000, 2500, 1000, usize::MAX);
    assert_eq!((out.len(), calls), (2500, 4));
    // Onbekende grootte: stopt bij het eerste korte blok.
    let (out, calls) = fake_read(UNKNOWN_SIZE, 2500, 1000, usize::MAX);
    assert_eq!((out.len(), calls), (2500, 3));
    // Onbekende grootte, precies een veelvoud: nog één leeg blok.
    let (out, calls) = fake_read(UNKNOWN_SIZE, 3000, 1000, usize::MAX);
    assert_eq!((out.len(), calls), (3000, 4));
    // Bekende grootte, driver levert kleinere stukken: gewoon doorgaan.
    let (out, calls) = fake_read(3000, 3000, 1000, 300);
    assert_eq!((out.len(), calls), (3000, 10));
    // Niets te lezen.
    assert_eq!(fake_read(0, 0, 1000, usize::MAX), (Vec::new(), 0));
    // Een CR2-achtige download in blokken van 1 MiB.
    let (out, calls) = fake_read(25_000_000, 25_000_000, DEFAULT_CHUNK, usize::MAX);
    assert_eq!((out.len(), calls), (25_000_000, 24));
}

fn vec_len(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

#[test]
fn read_loop_distrusts_the_driver_and_passes_errors() {
    // De driver zegt meer gelezen te hebben dan hij toevoegde of dan gevraagd.
    let out = read_loop(100, 40, "t", |n, out| {
        out.extend(std::iter::repeat_n(7u8, n as usize + 5));
        Ok(n + 1000)
    })
    .unwrap();
    assert_eq!(out.len(), 100);
    let mut calls = 0;
    let out = read_loop(100, 40, "t", |_, out| {
        calls += 1;
        out.push(1);
        Ok(40)
    })
    .unwrap();
    // Telkens maar 1 byte werkelijk erbij: bekende grootte, dus doorgaan tot 100.
    assert_eq!((out.len(), calls), (100, 100));
    let e = read_loop(100, 40, "t", |_, _| {
        Err(DeviceError::NotConnected("weg".into()))
    })
    .unwrap_err();
    assert_eq!(e, DeviceError::NotConnected("weg".into()));
}

#[test]
fn next_write_and_write_loop() {
    assert_eq!(next_write(2500, 0, 1000), Some(0..1000));
    assert_eq!(next_write(2500, 2000, 1000), Some(2000..2500));
    assert_eq!(next_write(2500, 2500, 1000), None);
    assert_eq!(next_write(0, 0, 1000), None);
    assert_eq!(next_write(3, 0, 0), Some(0..1));
    let data: Vec<u8> = (0..2500u32).map(|i| i as u8).collect();
    let mut got = Vec::new();
    write_loop(&data, 1000, "t", |b| {
        got.extend_from_slice(b);
        Ok(b.len())
    })
    .unwrap();
    assert_eq!(got, data);
    // De driver neemt per keer maar een deel aan: de rest gaat opnieuw.
    let mut got = Vec::new();
    write_loop(&data, 1000, "t", |b| {
        let k = b.len().min(300);
        got.extend_from_slice(&b[..k]);
        Ok(k)
    })
    .unwrap();
    assert_eq!(got, data);
    // Geen voortgang is een fout, geen eindeloze lus.
    assert!(matches!(
        write_loop(&data, 1000, "t", |_| Ok(0)),
        Err(DeviceError::Io(_))
    ));
    // Leeg: geen enkel blok.
    write_loop(&[], 1000, "t", |_| panic!("niets te schrijven")).unwrap();
}

// ───────────────────────────── Thread, time-out, afbreken ─────────────────────────────

/// Gedrag van de nep-camera.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Antwoordt meteen.
    Echo,
    /// Blijft hangen tot `Cancel` (zoals een lange download die afgebroken wordt).
    UntilCancel,
    /// Blijft hangen, ook na `Cancel`, tot de test hem loslaat.
    Stuck,
    /// Paniek in de driverlaag.
    Panic,
}

#[derive(Default)]
struct Shared {
    mode: Mutex<Option<Mode>>,
    cancelled: AtomicBool,
    released: AtomicBool,
    cancels: AtomicUsize,
    opened: AtomicUsize,
    closed: AtomicUsize,
}

impl Shared {
    fn set(&self, m: Mode) {
        *self.mode.lock().unwrap() = Some(m);
    }
}

struct FakeSession(Arc<Shared>);

impl Session for FakeSession {
    fn transact(&mut self, code: u16, params: &[u32], data: &Phase) -> Result<PtpResponse> {
        let mode = self.0.mode.lock().unwrap().unwrap_or(Mode::Echo);
        let wait = |stop: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !stop() && start.elapsed() < Duration::from_secs(20) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        match mode {
            Mode::Echo => {}
            Mode::UntilCancel => {
                wait(&|| self.0.cancelled.swap(false, Ordering::SeqCst));
                return Err(map_hresult((0x8007_0000u32 | 1223) as i32, "x"));
            }
            Mode::Stuck => wait(&|| self.0.released.load(Ordering::SeqCst)),
            Mode::Panic => panic!("nep-driver valt om"),
        }
        Ok(PtpResponse {
            code: 0x2001,
            params: params.iter().rev().copied().chain([code as u32]).collect(),
            data: match data {
                Phase::None => Vec::new(),
                Phase::In => vec![1, 2, 3],
                Phase::Out(b) => b.iter().rev().copied().collect(),
            },
        })
    }
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        self.0.closed.fetch_add(1, Ordering::SeqCst);
    }
}

struct FakeCancel(Arc<Shared>);

impl Canceller for FakeCancel {
    fn cancel(&self) {
        self.0.cancels.fetch_add(1, Ordering::SeqCst);
        self.0.cancelled.store(true, Ordering::SeqCst);
    }
}

fn fake(shared: &Arc<Shared>) -> WpdTransport {
    let s = shared.clone();
    WpdTransport::with_factory(
        "nep",
        Arc::new(move |id: &str| {
            assert_eq!(id, "nep");
            s.opened.fetch_add(1, Ordering::SeqCst);
            Ok((
                Box::new(FakeSession(s.clone())) as Box<dyn Session>,
                Box::new(FakeCancel(s.clone())) as Box<dyn Canceller>,
            ))
        }),
    )
}

const T: Duration = Duration::from_secs(5);

/// Wacht tot `f` waar is (hooguit een paar seconden).
fn eventually(mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn transact_runs_on_the_worker_thread() {
    let shared = Arc::new(Shared::default());
    let mut t = fake(&shared);
    assert!(t.manages_session());
    assert!(!t.is_open());
    assert!(matches!(
        t.transact(0x1001, &[], PtpData::None, T),
        Err(DeviceError::NotConnected(_))
    ));
    t.open().unwrap();
    t.open().unwrap();
    assert!(t.is_open());
    assert_eq!(shared.opened.load(Ordering::SeqCst), 1);
    let r = t.transact(0x9116, &[1, 2], PtpData::None, T).unwrap();
    assert_eq!(
        (r.code, r.params, r.data),
        (0x2001, vec![2, 1, 0x9116], vec![])
    );
    let r = t.transact(0x1009, &[7], PtpData::In, T).unwrap();
    assert_eq!(r.data, vec![1, 2, 3]);
    let r = t
        .transact(0x9110, &[], PtpData::Out(&[4, 5, 6]), T)
        .unwrap();
    assert_eq!(r.data, vec![6, 5, 4]);
    t.close();
    assert!(!t.is_open());
    assert!(eventually(|| shared.closed.load(Ordering::SeqCst) == 1));
    // Opnieuw openen geeft een verse verbinding.
    t.open().unwrap();
    assert_eq!(shared.opened.load(Ordering::SeqCst), 2);
    t.transact(0x1001, &[], PtpData::None, T).unwrap();
}

#[test]
fn open_errors_and_open_timeout() {
    let mut t = WpdTransport::with_factory(
        "x",
        Arc::new(|_: &str| Err(DeviceError::NotConnected("niet gevonden".into()))),
    );
    assert_eq!(
        t.open(),
        Err(DeviceError::NotConnected("niet gevonden".into()))
    );
    assert!(!t.is_open());
    // Een driver die bij het openen blijft hangen.
    let mut t = WpdTransport::with_factory(
        "x",
        Arc::new(|_: &str| {
            std::thread::sleep(Duration::from_millis(800));
            Err(DeviceError::Io("te laat".into()))
        }),
    );
    t.open_timeout = Duration::from_millis(100);
    let start = Instant::now();
    assert!(matches!(t.open(), Err(DeviceError::Timeout(_))));
    assert!(start.elapsed() < Duration::from_millis(700));
    assert!(!t.is_open());
}

#[test]
fn timeout_cancels_and_the_transport_recovers() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let shared = Arc::new(Shared::default());
    let mut t = fake(&shared);
    t.open().unwrap();
    shared.set(Mode::UntilCancel);
    let start = Instant::now();
    let e = t
        .transact(0x9116, &[], PtpData::In, Duration::from_millis(200))
        .unwrap_err();
    let took = start.elapsed();
    assert!(
        matches!(&e, DeviceError::Timeout(m) if m.contains("0x9116")),
        "{e:?}"
    );
    assert!(took < Duration::from_millis(200) + CANCEL_GRACE, "{took:?}");
    assert_eq!(shared.cancels.load(Ordering::SeqCst), 1);
    // De afgebroken opdracht kwam binnen de wachttijd terug: meteen weer bruikbaar.
    shared.set(Mode::Echo);
    assert!(t.is_open());
    t.transact(0x1001, &[], PtpData::None, T).unwrap();
}

#[test]
fn stuck_driver_reports_busy_without_blocking() {
    let shared = Arc::new(Shared::default());
    let mut t = fake(&shared);
    t.open().unwrap();
    shared.set(Mode::Stuck);
    let e = t
        .transact(0x9116, &[], PtpData::None, Duration::from_millis(100))
        .unwrap_err();
    assert!(matches!(e, DeviceError::Timeout(_)));
    assert!(shared.cancels.load(Ordering::SeqCst) >= 1);
    // Volgende opdracht: direct een duidelijke fout, geen nieuwe wachttijd.
    let start = Instant::now();
    let e = t.transact(0x1001, &[], PtpData::None, T).unwrap_err();
    assert!(start.elapsed() < Duration::from_millis(100));
    assert!(matches!(e, DeviceError::Timeout(m) if m.contains("opnieuw")));
    // De driver komt alsnog los: de verbinding is weer vrij.
    shared.set(Mode::Echo);
    shared.released.store(true, Ordering::SeqCst);
    assert!(eventually(|| t
        .transact(0x1001, &[], PtpData::None, T)
        .is_ok()));
}

#[test]
fn close_and_drop_do_not_hang_on_a_stuck_driver() {
    let shared = Arc::new(Shared::default());
    let mut t = fake(&shared);
    t.open().unwrap();
    shared.set(Mode::Stuck);
    let _ = t.transact(0x9116, &[], PtpData::None, Duration::from_millis(50));
    let start = Instant::now();
    t.close();
    assert!(!t.is_open());
    drop(t);
    assert!(start.elapsed() < CLOSE_WAIT + Duration::from_secs(1));
    // Loslaten: de thread ruimt de nep-camera alsnog op.
    shared.released.store(true, Ordering::SeqCst);
    assert!(eventually(|| shared.closed.load(Ordering::SeqCst) == 1));
}

#[test]
fn panic_in_the_driver_becomes_an_error() {
    let shared = Arc::new(Shared::default());
    let mut t = fake(&shared);
    t.open().unwrap();
    shared.set(Mode::Panic);
    assert!(matches!(
        t.transact(0x1001, &[], PtpData::None, T),
        Err(DeviceError::Io(_))
    ));
    shared.set(Mode::Echo);
    t.transact(0x1001, &[], PtpData::None, T).unwrap();
}

#[test]
fn transport_is_send() {
    fn is_send<T: Send>() {}
    is_send::<WpdTransport>();
}

#[cfg(not(windows))]
#[test]
fn stubs_outside_windows() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    assert!(list().is_empty());
    let mut t = WpdTransport::new(r"\\?\usb#vid_04a9&pid_32d9#1#{x}");
    assert_eq!(t.id(), r"\\?\usb#vid_04a9&pid_32d9#1#{x}");
    assert!(t.manages_session());
    match t.open() {
        Err(DeviceError::NotSupported(m)) => assert!(m.contains("Windows")),
        r => panic!("{r:?}"),
    }
    assert!(!t.is_open());
    assert!(matches!(
        t.transact(0x1001, &[], PtpData::None, T),
        Err(DeviceError::NotConnected(_))
    ));
}
