//! De verbinding met de PHD2-server: een eigen leesthread die regels ontleedt, antwoorden bij
//! hun aanroep bezorgt en gebeurtenissen in de [`GuiderStatus`] verwerkt; opnieuw verbinden
//! met een oplopende pauze als PHD2 weggaat; en een tweede thread die af en toe de toestand,
//! het profiel, de pixelschaal en de belichting opvraagt.
//!
//! Elke aanroep blokkeert alleen tot het antwoord (meestal milliseconden; hoogstens de
//! time-out). Lange handelingen (`guide`, `dither`) starten alleen: PHD2 antwoordt meteen en
//! meldt het einde met `SettleDone`. Wachten daarop doet [`super::Guider`].

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nachtwacht_i18n::tr;
use serde_json::{json, Value};

use super::protocol::{
    base64_decode, parse_line, request_line, AppState, EventMsg, Incoming, Phd2Event, RpcError,
    Settle, METHOD_NOT_FOUND,
};
use super::status::{CalibrationData, GuiderStatus, Link, Profile};
use crate::manager::CancelToken;
use crate::{DeviceError, Result};

/// Instellingen van de verbinding. `Default` is goed voor echt gebruik.
#[derive(Debug, Clone)]
pub struct Phd2Options {
    pub host: String,
    pub port: u16,
    pub connect_timeout: Duration,
    /// Gewone aanroepen.
    pub call_timeout: Duration,
    /// `set_connected` en `set_profile` (apparatuur verbinden kan even duren).
    pub slow_call_timeout: Duration,
    /// Eerste pauze voor opnieuw verbinden; verdubbelt tot `reconnect_max`.
    pub reconnect_min: Duration,
    pub reconnect_max: Duration,
    /// Zo vaak vragen we toestand, profiel, pixelschaal en belichting op.
    pub poll_interval: Duration,
    /// Zoveel gebeurtenissen bewaren we om op te wachten.
    pub event_log: usize,
}

impl Default for Phd2Options {
    fn default() -> Self {
        Self {
            host: "localhost".into(),
            port: 4400,
            connect_timeout: Duration::from_secs(2),
            call_timeout: Duration::from_secs(10),
            slow_call_timeout: Duration::from_secs(90),
            reconnect_min: Duration::from_secs(1),
            reconnect_max: Duration::from_secs(30),
            poll_interval: Duration::from_secs(5),
            event_log: 1000,
        }
    }
}

/// Welke kalibratie (`clear_calibration`, `get_calibration_data`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Mount,
    Ao,
    Both,
}

impl Which {
    fn wire(self) -> &'static str {
        match self {
            Which::Mount => "mount",
            Which::Ao => "ao",
            Which::Both => "both",
        }
    }
}

/// Het sterretje rond de geleidester (`get_star_image`).
#[derive(Debug, Clone, PartialEq)]
pub struct StarImage {
    pub frame: u64,
    pub width: u32,
    pub height: u32,
    /// Plaats van de ster in dit uitsnede (pixels).
    pub star_pos: (f64, f64),
    /// 16 bit per pixel, rij voor rij.
    pub pixels: Vec<u16>,
}

type Reply = mpsc::Sender<std::result::Result<Value, RpcError>>;

struct Tracker {
    status: GuiderStatus,
    log: VecDeque<(u64, EventMsg)>,
    seq: u64,
    /// Telt verbroken verbindingen (wachtende functies zien zo dat de lijn weg was).
    drops: u64,
}

struct Inner {
    opts: Phd2Options,
    stop: AtomicBool,
    writer: Mutex<Option<TcpStream>>,
    pending: Mutex<HashMap<u64, Reply>>,
    next_id: AtomicU64,
    tracker: Mutex<Tracker>,
    changed: Condvar,
    /// Wekt de vraagthread (na verbinden en na gebeurtenissen die de toestand onzeker maken).
    wake: Mutex<Option<mpsc::Sender<bool>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Verbinding met één PHD2-instantie. Verbindt en blijft opnieuw verbinden tot hij
/// weggegooid wordt. `Send + Sync`: deel hem met een `Arc`.
pub struct Phd2Client {
    inner: Arc<Inner>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Phd2Client {
    /// Start de verbinding (keert direct terug; volg [`Phd2Client::status`]).
    pub fn connect(opts: Phd2Options) -> Phd2Client {
        let status = GuiderStatus {
            host: opts.host.clone(),
            port: opts.port,
            link: Link::Connecting,
            ..Default::default()
        };
        let (wtx, wrx) = mpsc::channel();
        let inner = Arc::new(Inner {
            opts,
            stop: AtomicBool::new(false),
            writer: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            tracker: Mutex::new(Tracker {
                status,
                log: VecDeque::new(),
                seq: 0,
                drops: 0,
            }),
            changed: Condvar::new(),
            wake: Mutex::new(Some(wtx)),
        });
        let a = inner.clone();
        let reader = std::thread::Builder::new()
            .name("phd2-lezen".into())
            .spawn(move || connection_loop(&a))
            .expect("thread");
        let b = inner.clone();
        let poller = std::thread::Builder::new()
            .name("phd2-vragen".into())
            .spawn(move || poll_loop(&b, wrx))
            .expect("thread");
        Phd2Client {
            inner,
            threads: Mutex::new(vec![reader, poller]),
        }
    }

    pub fn options(&self) -> &Phd2Options {
        &self.inner.opts
    }

    /// Momentopname van alles wat we weten.
    pub fn status(&self) -> GuiderStatus {
        lock(&self.inner.tracker).status.clone()
    }

    /// Alleen de toestand (goedkoop).
    pub fn state(&self) -> AppState {
        lock(&self.inner.tracker).status.state
    }

    pub fn is_connected(&self) -> bool {
        lock(&self.inner.tracker).status.link == Link::Connected
    }

    /// Volgnummer van de laatste gebeurtenis (om daarna op iets te wachten).
    pub fn last_seq(&self) -> u64 {
        lock(&self.inner.tracker).seq
    }

    /// Aantal keren dat de verbinding verbroken is.
    pub fn drops(&self) -> u64 {
        lock(&self.inner.tracker).drops
    }

    /// Gebeurtenissen na volgnummer `seq` (zolang ze nog bewaard zijn).
    pub fn events_since(&self, seq: u64) -> Vec<(u64, EventMsg)> {
        lock(&self.inner.tracker)
            .log
            .iter()
            .filter(|(n, _)| *n > seq)
            .cloned()
            .collect()
    }

    /// Wacht op de eerste gebeurtenis na `seq` waarvoor `pick` iets geeft. Stopt bij
    /// afbreken, time-out of als de verbinding wegvalt.
    pub fn wait_event<T>(
        &self,
        seq: u64,
        timeout: Duration,
        cancel: &CancelToken,
        mut pick: impl FnMut(&Phd2Event) -> Option<T>,
    ) -> Result<T> {
        let end = Instant::now() + timeout;
        let mut g = lock(&self.inner.tracker);
        let drops0 = g.drops;
        let mut seen = seq;
        loop {
            for (n, m) in g.log.iter() {
                if *n > seen {
                    seen = *n;
                    if let Some(v) = pick(&m.event) {
                        return Ok(v);
                    }
                }
            }
            if g.drops != drops0 {
                return Err(lost_connection());
            }
            if cancel.is_cancelled() {
                return Err(DeviceError::Cancelled(tr!("Afgebroken").to_string()));
            }
            let now = Instant::now();
            if now >= end {
                return Err(DeviceError::Timeout(
                    tr!("PHD2: geen antwoord binnen de tijd").to_string(),
                ));
            }
            let slice = (end - now).min(Duration::from_millis(50));
            g = self
                .inner
                .changed
                .wait_timeout(g, slice)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Wacht tot `test` waar is voor de status (na elke gebeurtenis of vraag opnieuw).
    pub fn wait_status(
        &self,
        timeout: Duration,
        cancel: &CancelToken,
        mut test: impl FnMut(&GuiderStatus) -> bool,
    ) -> Result<()> {
        let end = Instant::now() + timeout;
        let mut g = lock(&self.inner.tracker);
        loop {
            if test(&g.status) {
                return Ok(());
            }
            if cancel.is_cancelled() {
                return Err(DeviceError::Cancelled(tr!("Afgebroken").to_string()));
            }
            let now = Instant::now();
            if now >= end {
                return Err(DeviceError::Timeout(
                    tr!("PHD2: geen antwoord binnen de tijd").to_string(),
                ));
            }
            let slice = (end - now).min(Duration::from_millis(50));
            g = self
                .inner
                .changed
                .wait_timeout(g, slice)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Vraag de toestand, het profiel enzovoort nu op (in de vraagthread).
    pub fn refresh(&self) {
        wake(&self.inner, false);
    }

    // ── aanroepen ──

    /// Eén JSON-RPC-aanroep met de gewone time-out.
    pub fn call(&self, method: &str, params: Value) -> Result<Value> {
        call(&self.inner, method, params, self.inner.opts.call_timeout)
    }

    pub fn call_with_timeout(&self, method: &str, params: Value, t: Duration) -> Result<Value> {
        call(&self.inner, method, params, t)
    }

    pub fn get_app_state(&self) -> Result<AppState> {
        let v = self.call("get_app_state", Value::Null)?;
        let st = AppState::parse(v.as_str().unwrap_or_default());
        self.update(|s| {
            s.state = st;
            s.state_known = true;
        });
        Ok(st)
    }

    /// Is alle apparatuur in PHD2 verbonden.
    pub fn get_connected(&self) -> Result<bool> {
        let b = as_bool(self.call("get_connected", Value::Null)?)?;
        self.update(|s| s.equipment_connected = Some(b));
        Ok(b)
    }

    /// Alle apparatuur van het profiel verbinden of verbreken.
    pub fn set_connected(&self, on: bool) -> Result<()> {
        self.slow("set_connected", json!([on]))?;
        self.update(|s| s.equipment_connected = Some(on));
        self.refresh();
        Ok(())
    }

    pub fn get_profiles(&self) -> Result<Vec<Profile>> {
        let v = self.call("get_profiles", Value::Null)?;
        let list: Vec<Profile> = v
            .as_array()
            .map(|a| a.iter().filter_map(profile_of).collect())
            .unwrap_or_default();
        let l2 = list.clone();
        self.update(|s| s.profiles = l2);
        Ok(list)
    }

    pub fn get_profile(&self) -> Result<Profile> {
        let v = self.call("get_profile", Value::Null)?;
        let p = profile_of(&v).ok_or_else(|| bad_answer("get_profile"))?;
        let p2 = p.clone();
        self.update(|s| s.profile = Some(p2));
        Ok(p)
    }

    /// Ander profiel kiezen. PHD2 eist dat de apparatuur dan verbroken is.
    pub fn set_profile(&self, id: i64) -> Result<()> {
        self.slow("set_profile", json!([id]))?;
        self.refresh();
        Ok(())
    }

    /// Boogseconden per pixel van de geleidecamera; `None` als PHD2 het niet weet
    /// (brandpuntsafstand of pixelgrootte niet ingevuld).
    pub fn get_pixel_scale(&self) -> Result<Option<f64>> {
        let v = self.call("get_pixel_scale", Value::Null)?;
        let scale = v.as_f64().filter(|x| *x > 0.0);
        self.update(|s| s.pixel_scale = scale);
        Ok(scale)
    }

    /// Belichtingstijd van de geleidecamera in ms.
    pub fn get_exposure(&self) -> Result<u32> {
        let v = self.call("get_exposure", Value::Null)?;
        let ms = v.as_u64().ok_or_else(|| bad_answer("get_exposure"))? as u32;
        self.update(|s| s.exposure_ms = Some(ms));
        Ok(ms)
    }

    pub fn set_exposure(&self, ms: u32) -> Result<()> {
        self.call("set_exposure", json!([ms]))?;
        self.update(|s| s.exposure_ms = Some(ms));
        Ok(())
    }

    /// De belichtingstijden (ms) die PHD2 kent.
    pub fn get_exposure_durations(&self) -> Result<Vec<u32>> {
        let v = self.call("get_exposure_durations", Value::Null)?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_u64())
                    .map(|x| x as u32)
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Opnames in een lus starten (stopt geleiden als het liep, de lus gaat door).
    pub fn loop_exposures(&self) -> Result<()> {
        self.call("loop", Value::Null).map(|_| ())
    }

    /// Automatisch een ster kiezen; geeft de lock-positie.
    pub fn find_star(&self, roi: Option<[i32; 4]>) -> Result<(f64, f64)> {
        let params = match roi {
            Some(r) => json!({"roi": r}),
            None => Value::Null,
        };
        let v = self.call("find_star", params)?;
        let xy = v
            .as_array()
            .filter(|a| a.len() >= 2)
            .and_then(|a| Some((a[0].as_f64()?, a[1].as_f64()?)))
            .ok_or_else(|| bad_answer("find_star"))?;
        self.update(|s| s.lock_position = Some(xy));
        Ok(xy)
    }

    /// Start geleiden (zo nodig lus, ster kiezen en kalibreren). Keert direct terug; het
    /// einde komt als `SettleDone`.
    pub fn guide(&self, settle: &Settle, recalibrate: bool, roi: Option<[i32; 4]>) -> Result<()> {
        let mut p = json!({"settle": settle.to_json(), "recalibrate": recalibrate});
        if let Some(r) = roi {
            p["roi"] = json!(r);
        }
        self.call("guide", p).map(|_| ())
    }

    /// Lock-positie willekeurig verschuiven met hoogstens `amount_px` per as. Keert direct
    /// terug; het einde komt als `SettleDone`.
    pub fn dither(&self, amount_px: f64, ra_only: bool, settle: &Settle) -> Result<()> {
        self.call(
            "dither",
            json!({"amount": amount_px, "raOnly": ra_only, "settle": settle.to_json()}),
        )
        .map(|_| ())
    }

    /// Opnames en geleiden stoppen.
    pub fn stop_capture(&self) -> Result<()> {
        self.call("stop_capture", Value::Null).map(|_| ())
    }

    /// Pauzeren (`full`: ook de opnames) of hervatten.
    pub fn set_paused(&self, paused: bool, full: bool) -> Result<()> {
        let p = if paused && full {
            json!([true, "full"])
        } else {
            json!([paused])
        };
        self.call("set_paused", p).map(|_| ())
    }

    pub fn get_paused(&self) -> Result<bool> {
        as_bool(self.call("get_paused", Value::Null)?)
    }

    pub fn get_calibrated(&self) -> Result<bool> {
        let b = as_bool(self.call("get_calibrated", Value::Null)?)?;
        self.update(|s| s.calibrated = Some(b));
        Ok(b)
    }

    /// Kalibratie wissen: de volgende keer geleiden kalibreert PHD2 opnieuw.
    pub fn clear_calibration(&self, which: Which) -> Result<()> {
        self.call("clear_calibration", json!([which.wire()]))?;
        self.update(|s| s.calibrated = Some(false));
        Ok(())
    }

    /// Kalibratie omdraaien na een meridiaanwissel.
    pub fn flip_calibration(&self) -> Result<()> {
        self.call("flip_calibration", Value::Null).map(|_| ())
    }

    pub fn get_calibration_data(&self, which: Which) -> Result<CalibrationData> {
        let w = if which == Which::Ao { "AO" } else { "Mount" };
        let v = self.call("get_calibration_data", json!([w]))?;
        let f = |k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
        let s = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Ok(CalibrationData {
            calibrated: v
                .get("calibrated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            x_angle: f("xAngle"),
            x_rate: f("xRate"),
            x_parity: s("xParity"),
            y_angle: f("yAngle"),
            y_rate: f("yRate"),
            y_parity: s("yParity"),
            declination: v.get("declination").and_then(Value::as_f64),
        })
    }

    /// Uitsnede rond de geleidester (zijde ≥ 15 pixels; PHD2 geeft hoogstens 63).
    pub fn get_star_image(&self, size: u32) -> Result<StarImage> {
        let v = self.call("get_star_image", json!([size.max(15)]))?;
        let w = v.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
        let h = v.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
        let bytes = v
            .get("pixels")
            .and_then(Value::as_str)
            .and_then(base64_decode)
            .ok_or_else(|| bad_answer("get_star_image"))?;
        let pixels: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        if pixels.len() != (w * h) as usize {
            return Err(bad_answer("get_star_image"));
        }
        let pos = v.get("star_pos").cloned().unwrap_or(Value::Null);
        Ok(StarImage {
            frame: v.get("frame").and_then(Value::as_u64).unwrap_or(0),
            width: w,
            height: h,
            star_pos: (
                pos.get("X").and_then(Value::as_f64).unwrap_or(0.0),
                pos.get("Y").and_then(Value::as_f64).unwrap_or(0.0),
            ),
            pixels,
        })
    }

    /// De apparaten van het profiel met naam en verbonden ja/nee.
    pub fn get_current_equipment(&self) -> Result<Value> {
        self.call("get_current_equipment", Value::Null)
    }

    /// PHD2 afsluiten. Nightgazer roept dit nooit vanzelf aan; alleen op uitdrukkelijk
    /// verzoek van de gebruiker.
    pub fn shutdown(&self) -> Result<()> {
        self.call("shutdown", Value::Null).map(|_| ())
    }

    fn slow(&self, method: &str, params: Value) -> Result<Value> {
        call(
            &self.inner,
            method,
            params,
            self.inner.opts.slow_call_timeout,
        )
    }

    fn update(&self, f: impl FnOnce(&mut GuiderStatus)) {
        let mut g = lock(&self.inner.tracker);
        f(&mut g.status);
        drop(g);
        self.inner.changed.notify_all();
    }
}

impl Drop for Phd2Client {
    fn drop(&mut self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        if let Some(w) = lock(&self.inner.writer).take() {
            let _ = w.shutdown(Shutdown::Both);
        }
        lock(&self.inner.wake).take();
        for t in lock(&self.threads).drain(..) {
            let _ = t.join();
        }
    }
}

fn profile_of(v: &Value) -> Option<Profile> {
    Some(Profile {
        id: v.get("id")?.as_i64()?,
        name: v.get("name")?.as_str()?.to_string(),
    })
}

fn as_bool(v: Value) -> Result<bool> {
    v.as_bool().ok_or_else(|| bad_answer("bool"))
}

fn bad_answer(what: &str) -> DeviceError {
    DeviceError::Io(tr!("PHD2 gaf een onverwacht antwoord op {m}", m = what))
}

fn lost_connection() -> DeviceError {
    DeviceError::Io(tr!("Verbinding met PHD2 verbroken").to_string())
}

fn not_connected() -> DeviceError {
    DeviceError::NotConnected(tr!("Niet verbonden met PHD2").to_string())
}

/// Een fout van PHD2 als [`DeviceError`].
pub fn rpc_error(method: &str, e: RpcError) -> DeviceError {
    if e.code == METHOD_NOT_FOUND {
        return DeviceError::NotSupported(tr!(
            "Deze PHD2 kent de opdracht {m} niet (te oude versie?)",
            m = method
        ));
    }
    DeviceError::Driver {
        code: e.code as i32,
        message: tr!("PHD2: {e}", e = e.message),
    }
}

fn wake(inner: &Inner, new_connection: bool) {
    if let Some(tx) = lock(&inner.wake).as_ref() {
        let _ = tx.send(new_connection);
    }
}

fn call(inner: &Inner, method: &str, params: Value, timeout: Duration) -> Result<Value> {
    let id = inner.next_id.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel();
    {
        let mut w = lock(&inner.writer);
        let Some(stream) = w.as_mut() else {
            return Err(not_connected());
        };
        lock(&inner.pending).insert(id, tx);
        let line = request_line(id, method, &params) + "\r\n";
        if let Err(e) = stream.write_all(line.as_bytes()) {
            lock(&inner.pending).remove(&id);
            return Err(DeviceError::Io(tr!("PHD2: versturen mislukt: {e}", e = e)));
        }
    }
    match rx.recv_timeout(timeout) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(rpc_error(method, e)),
        Err(mpsc::RecvTimeoutError::Timeout) => {
            lock(&inner.pending).remove(&id);
            Err(DeviceError::Timeout(tr!(
                "PHD2 antwoordde niet op tijd op {m}",
                m = method
            )))
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(lost_connection()),
    }
}

fn sleep_unless_stopped(inner: &Inner, d: Duration) {
    let end = Instant::now() + d;
    while !inner.stop.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20).min(end - Instant::now()));
    }
}

fn set_link(inner: &Inner, link: Link) {
    let mut g = lock(&inner.tracker);
    if matches!(link, Link::Connected) {
        g.status.reset_session();
    }
    if matches!(link, Link::Lost { .. }) && g.status.link == Link::Connected {
        g.drops += 1;
    }
    g.status.link = link;
    drop(g);
    inner.changed.notify_all();
}

fn open(opts: &Phd2Options) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::new(
        std::io::ErrorKind::NotFound,
        tr!("adres niet gevonden").to_string(),
    );
    for a in (opts.host.as_str(), opts.port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&a, opts.connect_timeout) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn connection_loop(inner: &Arc<Inner>) {
    let mut backoff = inner.opts.reconnect_min;
    while !inner.stop.load(Ordering::SeqCst) {
        set_link(inner, Link::Connecting);
        let err = match open(&inner.opts) {
            Ok(stream) => {
                backoff = inner.opts.reconnect_min;
                let e = serve(inner, stream);
                // alle wachtende aanroepen laten weten dat de lijn weg is
                lock(&inner.pending).clear();
                e
            }
            Err(e) => connect_error_text(&inner.opts, &e),
        };
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        set_link(
            inner,
            Link::Lost {
                error: err,
                retry_in_s: backoff.as_secs_f64(),
            },
        );
        sleep_unless_stopped(inner, backoff);
        backoff = (backoff * 2).min(inner.opts.reconnect_max);
    }
    set_link(inner, Link::Idle);
}

fn connect_error_text(o: &Phd2Options, e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::ConnectionRefused => tr!(
            "PHD2 luistert niet op {h}:{p} (draait PHD2, staat Tools › Enable Server aan, klopt de instantie?)",
            h = o.host,
            p = o.port
        ),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => tr!(
            "Geen antwoord van {h}:{p} (computer aan, firewall?)",
            h = o.host,
            p = o.port
        ),
        _ => tr!("{h}:{p}: {e}", h = o.host, p = o.port, e = e),
    }
}

/// Lees regels tot de verbinding wegvalt; geeft de reden.
fn serve(inner: &Arc<Inner>, stream: TcpStream) -> String {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    match stream.try_clone() {
        Ok(w) => *lock(&inner.writer) = Some(w),
        Err(e) => return e.to_string(),
    }
    set_link(inner, Link::Connected);
    wake(inner, true);
    let mut stream = stream;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let reason = loop {
        if inner.stop.load(Ordering::SeqCst) {
            break String::new();
        }
        match stream.read(&mut chunk) {
            Ok(0) => break tr!("PHD2 heeft de verbinding gesloten").to_string(),
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                while let Some(i) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=i).collect();
                    let text = String::from_utf8_lossy(&line);
                    if !text.trim().is_empty() {
                        handle_line(inner, &text);
                    }
                }
                if buf.len() > 4 << 20 {
                    break tr!("PHD2 stuurde een te lange regel").to_string();
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock
                        | std::io::ErrorKind::TimedOut
                        | std::io::ErrorKind::Interrupted
                ) =>
            {
                continue
            }
            Err(e) => break tr!("Verbinding met PHD2 verbroken: {e}", e = e),
        }
    };
    if let Some(w) = lock(&inner.writer).take() {
        let _ = w.shutdown(Shutdown::Both);
    }
    reason
}

fn handle_line(inner: &Arc<Inner>, text: &str) {
    match parse_line(text) {
        Incoming::Response { id, result } => {
            if let Some(tx) = lock(&inner.pending).remove(&id) {
                let _ = tx.send(result);
            }
        }
        Incoming::Event(m) => {
            let resync = AppState::needs_resync(&m.event);
            {
                let mut g = lock(&inner.tracker);
                g.status.apply(&m);
                g.seq += 1;
                let n = g.seq;
                g.log.push_back((n, m));
                while g.log.len() > inner.opts.event_log {
                    g.log.pop_front();
                }
            }
            inner.changed.notify_all();
            if resync {
                wake(inner, false);
            }
        }
        Incoming::Invalid(_) => {}
    }
}

/// Vraagt bij verbinden en daarna af en toe (en na een wekker) wat niet uit gebeurtenissen
/// volgt. Fouten zijn hier niet erg: de volgende ronde probeert het opnieuw.
fn poll_loop(inner: &Arc<Inner>, wake_rx: mpsc::Receiver<bool>) {
    let mut fresh = false;
    loop {
        match wake_rx.recv_timeout(inner.opts.poll_interval) {
            Ok(new) => fresh |= new,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        // wekkers die tegelijk kwamen samen afhandelen
        while let Ok(new) = wake_rx.try_recv() {
            fresh |= new;
        }
        if inner.stop.load(Ordering::SeqCst) {
            return;
        }
        if lock(&inner.writer).is_none() {
            continue;
        }
        let t = inner.opts.call_timeout;
        let set = |f: &dyn Fn(&mut GuiderStatus)| {
            let mut g = lock(&inner.tracker);
            f(&mut g.status);
            drop(g);
            inner.changed.notify_all();
        };
        if let Ok(v) = call(inner, "get_app_state", Value::Null, t) {
            let st = AppState::parse(v.as_str().unwrap_or_default());
            set(&|s| {
                s.state = st;
                s.state_known = true;
            });
        }
        if let Ok(b) = call(inner, "get_connected", Value::Null, t) {
            let b = b.as_bool();
            set(&|s| s.equipment_connected = b);
        }
        if let Ok(v) = call(inner, "get_profile", Value::Null, t) {
            let p = profile_of(&v);
            set(&|s| s.profile = p.clone());
        }
        if let Ok(v) = call(inner, "get_pixel_scale", Value::Null, t) {
            let sc = v.as_f64().filter(|x| *x > 0.0);
            set(&|s| s.pixel_scale = sc);
        }
        if let Ok(v) = call(inner, "get_exposure", Value::Null, t) {
            let ms = v.as_u64().map(|x| x as u32);
            set(&|s| s.exposure_ms = ms);
        }
        if let Ok(v) = call(inner, "get_calibrated", Value::Null, t) {
            let b = v.as_bool();
            set(&|s| s.calibrated = b);
        }
        if fresh {
            if let Ok(v) = call(inner, "get_profiles", Value::Null, t) {
                let list: Vec<Profile> = v
                    .as_array()
                    .map(|a| a.iter().filter_map(profile_of).collect())
                    .unwrap_or_default();
                set(&|s| s.profiles = list.clone());
                fresh = false;
            }
        }
    }
}
