//! INDI: apparaten achter een INDI-server (`indiserver`, vaak op een Raspberry Pi of een
//! Linux-computer bij de telescoop). Eigen client voor het openbare INDI-protocol (XML over
//! TCP, standaard poort 7624) en de standaardeigenschappen van montering, camera, focuser,
//! filterwiel, rotator en flatpaneel.
//!
//! Eén verbinding per server wordt gedeeld door alle apparaten van die server. Een
//! leesthread houdt alle eigenschappen bij; de apparaten lezen daaruit en sturen
//! `new…Vector`-berichten. Na een opdracht staat de eigenschap op *Busy* tot de driver
//! antwoordt, zoals het protocol voorschrijft.

pub mod devices;
#[cfg(test)]
pub mod fake;
#[cfg(test)]
mod tests;
pub mod xml;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

use nachtwacht_i18n::tr;

pub use devices::{
    IndiCamera, IndiFilterWheel, IndiFlatPanel, IndiFocuser, IndiMount, IndiRotator,
};

use crate::{DeviceError, DeviceKind, Result};

/// De standaardpoort van `indiserver`.
pub const DEFAULT_PORT: u16 = 7624;

/// Toestand van een eigenschap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropState {
    #[default]
    Idle,
    Ok,
    Busy,
    Alert,
}

impl PropState {
    fn parse(s: &str) -> Self {
        match s {
            "Ok" => PropState::Ok,
            "Busy" => PropState::Busy,
            "Alert" => PropState::Alert,
            _ => PropState::Idle,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Number(f64),
    Switch(bool),
    Text(String),
    Light(PropState),
}

/// Eén onderdeel van een eigenschap.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub name: String,
    pub label: String,
    pub value: Value,
    /// Grenzen van een getal.
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropKind {
    Number,
    Switch,
    Text,
    Light,
    Blob,
}

/// Een eigenschap (vector) van een apparaat.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub kind: PropKind,
    pub state: PropState,
    /// Alleen lezen ("ro"), schrijven ("wo") of beide ("rw").
    pub perm: String,
    pub members: Vec<Member>,
}

impl Property {
    pub fn number(&self, member: &str) -> Option<f64> {
        self.members
            .iter()
            .find(|m| m.name == member)
            .and_then(|m| match m.value {
                Value::Number(v) => Some(v),
                _ => None,
            })
    }

    pub fn on(&self, member: &str) -> Option<bool> {
        self.members
            .iter()
            .find(|m| m.name == member)
            .and_then(|m| match m.value {
                Value::Switch(v) => Some(v),
                _ => None,
            })
    }

    pub fn text(&self, member: &str) -> Option<&str> {
        self.members
            .iter()
            .find(|m| m.name == member)
            .and_then(|m| match &m.value {
                Value::Text(v) => Some(v.as_str()),
                _ => None,
            })
    }

    pub fn member(&self, member: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == member)
    }

    pub fn has(&self, member: &str) -> bool {
        self.member(member).is_some()
    }

    /// Het onderdeel dat aan staat (bij een keuzelijst).
    pub fn selected(&self) -> Option<usize> {
        self.members
            .iter()
            .position(|m| m.value == Value::Switch(true))
    }

    pub fn writable(&self) -> bool {
        self.perm != "ro"
    }
}

/// Een binnengekomen beeld.
#[derive(Clone)]
pub struct Blob {
    /// Extensie zoals de driver hem geeft (".fits").
    pub format: String,
    pub bytes: Arc<Vec<u8>>,
    /// Volgnummer: elk nieuw beeld krijgt een hoger nummer.
    pub seq: u64,
}

#[derive(Default)]
struct Inner {
    props: HashMap<(String, String), Property>,
    blobs: HashMap<String, Blob>,
    /// Laatste bericht per apparaat (voor foutmeldingen).
    messages: HashMap<String, String>,
    blob_seq: u64,
    closed: Option<String>,
}

/// Een verbinding met een INDI-server.
pub struct IndiClient {
    addr: String,
    inner: Arc<(Mutex<Inner>, Condvar)>,
    writer: Mutex<TcpStream>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn io_err(addr: &str, e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(tr!("INDI-server {a}: {e}", a = addr, e = e.to_string()).to_string())
}

fn registry() -> &'static Mutex<HashMap<String, Weak<IndiClient>>> {
    static R: OnceLock<Mutex<HashMap<String, Weak<IndiClient>>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

impl IndiClient {
    /// De gedeelde verbinding met deze server; maakt hem als hij er niet (meer) is.
    pub fn shared(host: &str, port: u16) -> Result<Arc<IndiClient>> {
        let addr = format!("{}:{}", host.trim(), port);
        let mut reg = lock(registry());
        if let Some(c) = reg.get(&addr).and_then(Weak::upgrade) {
            if c.alive() {
                return Ok(c);
            }
        }
        let c = Arc::new(Self::connect(&addr, Duration::from_secs(5))?);
        reg.insert(addr, Arc::downgrade(&c));
        Ok(c)
    }

    /// Verbind en vraag alle eigenschappen op.
    pub fn connect(addr: &str, timeout: Duration) -> Result<IndiClient> {
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| io_err(addr, e))?
            .next()
            .ok_or_else(|| io_err(addr, tr!("adres niet gevonden")))?;
        let stream = TcpStream::connect_timeout(&sock, timeout).map_err(|e| {
            DeviceError::Io(
                tr!(
                    "Geen INDI-server op {a} ({e}). Draait indiserver daar, en klopt het adres?",
                    a = addr,
                    e = e.to_string()
                )
                .to_string(),
            )
        })?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let reader = stream.try_clone().map_err(|e| io_err(addr, e))?;
        let inner: Arc<(Mutex<Inner>, Condvar)> = Arc::default();
        let c = IndiClient {
            addr: addr.to_string(),
            inner: inner.clone(),
            writer: Mutex::new(stream),
        };
        let name = addr.to_string();
        std::thread::Builder::new()
            .name("indi-lezen".into())
            .spawn(move || read_loop(reader, inner, name))
            .map_err(|e| io_err(addr, e))?;
        c.send("<getProperties version=\"1.7\"/>\n")?;
        Ok(c)
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }

    pub fn alive(&self) -> bool {
        lock(&self.inner.0).closed.is_none()
    }

    fn send(&self, xml: &str) -> Result<()> {
        if let Some(why) = lock(&self.inner.0).closed.clone() {
            return Err(io_err(&self.addr, why));
        }
        let mut w = lock(&self.writer);
        w.write_all(xml.as_bytes())
            .and_then(|_| w.flush())
            .map_err(|e| {
                let mut g = lock(&self.inner.0);
                g.closed.get_or_insert_with(|| e.to_string());
                self.inner.1.notify_all();
                io_err(&self.addr, e)
            })
    }

    /// De apparaten van de server, met hun soorten volgens `DRIVER_INFO`.
    pub fn devices(&self) -> Vec<(String, Vec<DeviceKind>)> {
        let g = lock(&self.inner.0);
        let mut names: Vec<&String> = g.props.keys().map(|k| &k.0).collect();
        names.sort();
        names.dedup();
        names
            .into_iter()
            .map(|d| {
                let mask = g
                    .props
                    .get(&(d.clone(), "DRIVER_INFO".to_string()))
                    .and_then(|p| p.text("DRIVER_INTERFACE"))
                    .and_then(|t| t.trim().parse::<u32>().ok())
                    .unwrap_or(0);
                (d.clone(), kinds_of(mask))
            })
            .collect()
    }

    pub fn prop(&self, device: &str, name: &str) -> Option<Property> {
        lock(&self.inner.0)
            .props
            .get(&(device.to_string(), name.to_string()))
            .cloned()
    }

    pub fn number(&self, device: &str, name: &str, member: &str) -> Option<f64> {
        lock(&self.inner.0)
            .props
            .get(&(device.to_string(), name.to_string()))
            .and_then(|p| p.number(member))
    }

    pub fn on(&self, device: &str, name: &str, member: &str) -> Option<bool> {
        lock(&self.inner.0)
            .props
            .get(&(device.to_string(), name.to_string()))
            .and_then(|p| p.on(member))
    }

    pub fn state(&self, device: &str, name: &str) -> Option<PropState> {
        lock(&self.inner.0)
            .props
            .get(&(device.to_string(), name.to_string()))
            .map(|p| p.state)
    }

    pub fn last_message(&self, device: &str) -> Option<String> {
        lock(&self.inner.0).messages.get(device).cloned()
    }

    /// Wacht tot `done` waar is (bekeken na elk bericht van de server).
    pub fn wait_until(
        &self,
        timeout: Duration,
        mut done: impl FnMut(&HashMap<(String, String), Property>) -> bool,
    ) -> Result<bool> {
        let end = Instant::now() + timeout;
        let mut g = lock(&self.inner.0);
        loop {
            if done(&g.props) {
                return Ok(true);
            }
            if let Some(why) = &g.closed {
                return Err(io_err(&self.addr, why));
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            g = self
                .inner
                .1
                .wait_timeout(g, left.min(Duration::from_millis(250)))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }

    /// Wacht tot het apparaat deze eigenschap heeft.
    pub fn wait_prop(&self, device: &str, name: &str, timeout: Duration) -> Result<bool> {
        let key = (device.to_string(), name.to_string());
        self.wait_until(timeout, |p| p.contains_key(&key))
    }

    fn mark_busy(&self, device: &str, name: &str) {
        if let Some(p) = lock(&self.inner.0)
            .props
            .get_mut(&(device.to_string(), name.to_string()))
        {
            p.state = PropState::Busy;
        }
    }

    pub fn send_numbers(&self, device: &str, name: &str, values: &[(&str, f64)]) -> Result<()> {
        let mut x = format!(
            "<newNumberVector device=\"{}\" name=\"{}\">",
            xml::escape(device),
            xml::escape(name)
        );
        for (m, v) in values {
            x += &format!("<oneNumber name=\"{}\">{}</oneNumber>", xml::escape(m), v);
        }
        x += "</newNumberVector>\n";
        self.mark_busy(device, name);
        self.send(&x)
    }

    pub fn send_switches(&self, device: &str, name: &str, values: &[(&str, bool)]) -> Result<()> {
        let mut x = format!(
            "<newSwitchVector device=\"{}\" name=\"{}\">",
            xml::escape(device),
            xml::escape(name)
        );
        for (m, v) in values {
            x += &format!(
                "<oneSwitch name=\"{}\">{}</oneSwitch>",
                xml::escape(m),
                if *v { "On" } else { "Off" }
            );
        }
        x += "</newSwitchVector>\n";
        self.mark_busy(device, name);
        self.send(&x)
    }

    pub fn send_texts(&self, device: &str, name: &str, values: &[(&str, &str)]) -> Result<()> {
        let mut x = format!(
            "<newTextVector device=\"{}\" name=\"{}\">",
            xml::escape(device),
            xml::escape(name)
        );
        for (m, v) in values {
            x += &format!(
                "<oneText name=\"{}\">{}</oneText>",
                xml::escape(m),
                xml::escape(v)
            );
        }
        x += "</newTextVector>\n";
        self.mark_busy(device, name);
        self.send(&x)
    }

    /// Vraag de server ook de beelden van dit apparaat te sturen.
    pub fn enable_blob(&self, device: &str) -> Result<()> {
        self.send(&format!(
            "<enableBLOB device=\"{}\">Also</enableBLOB>\n",
            xml::escape(device)
        ))
    }

    /// Volgnummer van het laatste beeld van dit apparaat (0 = nog geen).
    pub fn blob_seq(&self, device: &str) -> u64 {
        lock(&self.inner.0).blobs.get(device).map_or(0, |b| b.seq)
    }

    pub fn blob(&self, device: &str) -> Option<Blob> {
        lock(&self.inner.0).blobs.get(device).cloned()
    }

    /// Het beeld loslaten (geheugen vrijgeven) nadat het is opgehaald.
    pub fn drop_blob(&self, device: &str, seq: u64) {
        let mut g = lock(&self.inner.0);
        if let Some(b) = g.blobs.get_mut(device) {
            if b.seq == seq {
                b.bytes = Arc::new(Vec::new());
            }
        }
    }
}

impl Drop for IndiClient {
    fn drop(&mut self) {
        let _ = lock(&self.writer).shutdown(std::net::Shutdown::Both);
    }
}

/// De soorten apparaat in het `DRIVER_INTERFACE`-masker van INDI.
pub fn kinds_of(mask: u32) -> Vec<DeviceKind> {
    let mut k = Vec::new();
    if mask & 1 != 0 {
        k.push(DeviceKind::Mount);
    }
    if mask & 2 != 0 {
        k.push(DeviceKind::Camera);
    }
    if mask & 8 != 0 {
        k.push(DeviceKind::Focuser);
    }
    if mask & 16 != 0 {
        k.push(DeviceKind::FilterWheel);
    }
    if mask & (1 << 12) != 0 {
        k.push(DeviceKind::Rotator);
    }
    // stofkap (512) en lichtbak (1024)
    if mask & (512 | 1024) != 0 {
        k.push(DeviceKind::FlatPanel);
    }
    k
}

/// De apparaten van een INDI-server, voor de keuzelijst. Wacht kort tot de server ze meldt.
pub fn list_devices(host: &str, port: u16) -> Result<Vec<(String, Vec<DeviceKind>)>> {
    let c = IndiClient::shared(host, port)?;
    // de server meldt de eigenschappen kort na het verbinden; wacht tot het even stil is
    let mut last = usize::MAX;
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(150));
        let n = lock(&c.inner.0).props.len();
        if n == last && n > 0 {
            break;
        }
        last = n;
    }
    Ok(c.devices())
}

fn read_loop(mut stream: TcpStream, inner: Arc<(Mutex<Inner>, Condvar)>, addr: String) {
    let mut reader = xml::Reader::default();
    let mut buf = vec![0u8; 256 * 1024];
    let why = loop {
        match stream.read(&mut buf) {
            Ok(0) => break tr!("de server heeft de verbinding gesloten").to_string(),
            Ok(n) => {
                reader.feed(&buf[..n]);
                loop {
                    match reader.next() {
                        Ok(Some(el)) => {
                            let mut g = lock(&inner.0);
                            apply(&mut g, el);
                            drop(g);
                            inner.1.notify_all();
                        }
                        Ok(None) => break,
                        Err(e) => {
                            // onleesbaar bericht: de stroom is niet meer te volgen
                            let mut g = lock(&inner.0);
                            g.closed = Some(format!("{addr}: {e}"));
                            drop(g);
                            inner.1.notify_all();
                            return;
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => break e.to_string(),
        }
    };
    let mut g = lock(&inner.0);
    g.closed.get_or_insert(why);
    drop(g);
    inner.1.notify_all();
}

fn apply(g: &mut Inner, el: xml::Element) {
    let device = el.attr("device").unwrap_or("").to_string();
    if let Some(m) = el.attr("message") {
        if !m.is_empty() {
            g.messages.insert(device.clone(), m.to_string());
        }
    }
    let name = el.attr("name").unwrap_or("").to_string();
    let kind = match el.name.as_str() {
        "defNumberVector" | "setNumberVector" => PropKind::Number,
        "defSwitchVector" | "setSwitchVector" => PropKind::Switch,
        "defTextVector" | "setTextVector" => PropKind::Text,
        "defLightVector" | "setLightVector" => PropKind::Light,
        "defBLOBVector" => PropKind::Blob,
        "setBLOBVector" => {
            for c in &el.children {
                if c.name != "oneBLOB" {
                    continue;
                }
                if let Ok(bytes) = xml::base64_decode(&c.text) {
                    g.blob_seq += 1;
                    g.blobs.insert(
                        device.clone(),
                        Blob {
                            format: c.attr("format").unwrap_or("").to_string(),
                            bytes: Arc::new(bytes),
                            seq: g.blob_seq,
                        },
                    );
                }
            }
            if let Some(p) = g.props.get_mut(&(device, name)) {
                if let Some(s) = el.attr("state") {
                    p.state = PropState::parse(s);
                }
            }
            return;
        }
        "delProperty" => {
            if name.is_empty() {
                g.props.retain(|k, _| k.0 != device);
            } else {
                g.props.remove(&(device, name));
            }
            return;
        }
        _ => return,
    };
    let value = |c: &xml::Element| match kind {
        PropKind::Number => Value::Number(parse_number(&c.text)),
        PropKind::Switch => Value::Switch(c.text.trim() == "On"),
        PropKind::Text => Value::Text(c.text.clone()),
        PropKind::Light => Value::Light(PropState::parse(c.text.trim())),
        PropKind::Blob => Value::Text(String::new()),
    };
    let key = (device, name);
    if el.name.starts_with("def") {
        let members = el
            .children
            .iter()
            .filter(|c| c.name.starts_with("def"))
            .map(|c| Member {
                name: c.attr("name").unwrap_or("").to_string(),
                label: c.attr("label").unwrap_or("").to_string(),
                value: value(c),
                min: c.attr("min").map_or(f64::NEG_INFINITY, parse_number),
                max: c.attr("max").map_or(f64::INFINITY, parse_number),
            })
            .collect();
        g.props.insert(
            key,
            Property {
                kind,
                state: PropState::parse(el.attr("state").unwrap_or("")),
                perm: el.attr("perm").unwrap_or("rw").to_string(),
                members,
            },
        );
    } else if let Some(p) = g.props.get_mut(&key) {
        if let Some(s) = el.attr("state") {
            p.state = PropState::parse(s);
        }
        for c in &el.children {
            let n = c.attr("name").unwrap_or("");
            if let Some(m) = p.members.iter_mut().find(|m| m.name == n) {
                m.value = value(c);
                if let Some(v) = c.attr("min") {
                    m.min = parse_number(v);
                }
                if let Some(v) = c.attr("max") {
                    m.max = parse_number(v);
                }
            }
        }
    }
}

/// Een INDI-getal: gewoon decimaal, of sexagesimaal ("12:30:00" of "12 30 00").
pub fn parse_number(s: &str) -> f64 {
    let s = s.trim();
    if let Ok(v) = s.parse::<f64>() {
        return v;
    }
    let neg = s.starts_with('-');
    let mut parts = s
        .trim_start_matches(['-', '+'])
        .split([':', ' ', ';'])
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<f64>().unwrap_or(0.0));
    let v = parts.next().unwrap_or(0.0)
        + parts.next().unwrap_or(0.0) / 60.0
        + parts.next().unwrap_or(0.0) / 3600.0;
    if neg {
        -v
    } else {
        v
    }
}
