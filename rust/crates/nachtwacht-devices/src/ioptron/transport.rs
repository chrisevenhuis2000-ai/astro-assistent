//! De verbinding met de montering: een kleine [`Transport`]-trait (zodat tests een nagebootste
//! montering kunnen gebruiken), de echte seriële poort en [`Link`], die één opdracht met
//! antwoord als geheel afhandelt (leegmaken, sturen, lezen, zo nodig één keer opnieuw).

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use nachtwacht_i18n::tr;

use crate::{DeviceError, Result};

/// Hoe lang we op een antwoord wachten. De montering antwoordt binnen ~100 ms.
pub const ANSWER_TIMEOUT: Duration = Duration::from_millis(1500);

/// Langste antwoord dat we lezen voordat we het onzin noemen.
const MAX_ANSWER: usize = 40;

/// Een bytekanaal naar de montering. Lezen geeft wat er binnen de tijd kwam; een te kort of
/// leeg resultaat betekent dat de tijd om was. `Err` alleen bij een echte poortfout.
pub trait Transport: Send {
    /// Open met deze baudrate (8N1, geen flow control). Opnieuw openen sluit eerst.
    fn open(&mut self, baud: u32) -> Result<()>;
    fn close(&mut self);
    fn is_open(&self) -> bool;
    /// Gooi alles weg wat al ontvangen maar nog niet gelezen is.
    fn clear_input(&mut self) -> Result<()>;
    fn write_all(&mut self, data: &[u8]) -> Result<()>;
    /// Lees tot en met `#`, hoogstens `max` bytes, of tot de tijd om is.
    fn read_until_hash(&mut self, max: usize, timeout: Duration) -> Result<Vec<u8>>;
    /// Lees precies `n` bytes, of minder als de tijd om is.
    fn read_exact(&mut self, n: usize, timeout: Duration) -> Result<Vec<u8>>;
}

// ───────────────────────────── Seriële poort ─────────────────────────────

/// De echte seriële poort (USB-serieel of RS-232).
pub struct SerialTransport {
    name: String,
    port: Option<Box<dyn serialport::SerialPort>>,
}

impl SerialTransport {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            port: None,
        }
    }

    fn port(&mut self) -> Result<&mut Box<dyn serialport::SerialPort>> {
        let name = self.name.clone();
        self.port.as_mut().ok_or_else(|| not_open(&name))
    }

    fn io(&self, e: impl std::fmt::Display) -> DeviceError {
        DeviceError::Io(tr!("Fout op poort {port}: {e}", port = self.name, e = e))
    }

    /// Lees bytes tot `done` zegt dat het genoeg is of de tijd om is.
    fn read_while(
        &mut self,
        timeout: Duration,
        mut done: impl FnMut(&[u8]) -> bool,
    ) -> Result<Vec<u8>> {
        let end = Instant::now() + timeout;
        let mut out = Vec::new();
        let mut byte = [0u8; 1];
        while !done(&out) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let port = self.port()?;
            port.set_timeout(left.min(Duration::from_millis(100)))
                .map_err(|e| self.io(e))?;
            let port = self.port()?;
            match port.read(&mut byte) {
                Ok(1) => out.push(byte[0]),
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {}
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(self.io(e)),
            }
        }
        Ok(out)
    }
}

fn not_open(port: &str) -> DeviceError {
    DeviceError::NotConnected(tr!("Poort {port} is niet open", port = port))
}

impl Transport for SerialTransport {
    fn open(&mut self, baud: u32) -> Result<()> {
        self.close();
        let mut port = serialport::new(&self.name, baud)
            .data_bits(serialport::DataBits::Eight)
            .parity(serialport::Parity::None)
            .stop_bits(serialport::StopBits::One)
            .flow_control(serialport::FlowControl::None)
            .timeout(Duration::from_millis(100))
            .open()
            .map_err(|e| {
                DeviceError::Io(tr!(
                    "Kan poort {port} niet openen: {e}",
                    port = self.name,
                    e = e
                ))
            })?;
        // DTR aan zoals een gewoon terminalprogramma; RTS laten we zoals de driver hem zet.
        // Sommige adapters kennen dit niet: dat is geen fout.
        let _ = port.write_data_terminal_ready(true);
        let _ = port.clear(serialport::ClearBuffer::All);
        self.port = Some(port);
        Ok(())
    }

    fn close(&mut self) {
        if let Some(p) = self.port.take() {
            let _ = p.clear(serialport::ClearBuffer::All);
        }
    }

    fn is_open(&self) -> bool {
        self.port.is_some()
    }

    fn clear_input(&mut self) -> Result<()> {
        let r = self.port()?.clear(serialport::ClearBuffer::Input);
        r.map_err(|e| self.io(e))
    }

    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        let port = self.port()?;
        let r = port.write_all(data).and_then(|_| port.flush());
        r.map_err(|e| self.io(e))
    }

    fn read_until_hash(&mut self, max: usize, timeout: Duration) -> Result<Vec<u8>> {
        self.read_while(timeout, |b| b.last() == Some(&b'#') || b.len() >= max)
    }

    fn read_exact(&mut self, n: usize, timeout: Duration) -> Result<Vec<u8>> {
        self.read_while(timeout, |b| b.len() >= n)
    }
}

/// Een seriële poort op deze computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    /// Naam om te openen: `COM3`, `/dev/ttyUSB0`.
    pub name: String,
    /// Omschrijving voor de keuzelijst (fabrikant en product bij USB, als bekend).
    pub description: String,
}

/// Alle seriële poorten. Leeg als het systeem ze niet kan opsommen; nooit een paniek.
pub fn list_ports() -> Vec<PortInfo> {
    let ports = std::panic::catch_unwind(serialport::available_ports)
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    let mut out: Vec<PortInfo> = ports
        .into_iter()
        .map(|p| {
            let description = match p.port_type {
                serialport::SerialPortType::UsbPort(u) => {
                    let text = [u.manufacturer, u.product]
                        .into_iter()
                        .flatten()
                        .filter(|s| !s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    if text.is_empty() {
                        format!("USB {:04x}:{:04x}", u.vid, u.pid)
                    } else {
                        format!("{text} (USB {:04x}:{:04x})", u.vid, u.pid)
                    }
                }
                serialport::SerialPortType::PciPort => tr!("Seriële poort (PCI)").to_string(),
                serialport::SerialPortType::BluetoothPort => tr!("Bluetooth").to_string(),
                serialport::SerialPortType::Unknown => String::new(),
            };
            PortInfo {
                name: p.port_name,
                description,
            }
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

// ───────────────────────────── Opdracht en antwoord ─────────────────────────────

/// Wat voor antwoord een opdracht geeft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Geen antwoord (pulsgeleiden, pijlbewegingen).
    None,
    /// Precies zoveel bytes zonder `#` (`1`, `:MountInfo#`).
    Fixed(usize),
    /// Afgesloten met `#`.
    Hash,
}

/// De verbinding met één montering. Eén `exchange` is ondeelbaar: wie de `Link` heeft (via
/// een mutex), stuurt en leest zonder dat iemand ertussen komt.
pub struct Link {
    transport: Box<dyn Transport>,
    pub(crate) port_name: String,
    pub(crate) timeout: Duration,
}

impl Link {
    pub fn new(transport: Box<dyn Transport>, port_name: &str) -> Self {
        Self {
            transport,
            port_name: port_name.to_string(),
            timeout: ANSWER_TIMEOUT,
        }
    }

    pub fn open(&mut self, baud: u32) -> Result<()> {
        self.transport.open(baud)
    }

    pub fn close(&mut self) {
        self.transport.close()
    }

    pub fn is_open(&self) -> bool {
        self.transport.is_open()
    }

    fn ensure_open(&self) -> Result<()> {
        if self.transport.is_open() {
            Ok(())
        } else {
            Err(DeviceError::NotConnected(
                tr!("De iOptron-montering is niet verbonden").to_string(),
            ))
        }
    }

    fn send_and_read(&mut self, cmd: &str, answer: Answer) -> Result<Vec<u8>> {
        // Een laat antwoord op een vorige opdracht mag dit antwoord niet vervuilen.
        self.transport.clear_input()?;
        self.transport.write_all(cmd.as_bytes())?;
        match answer {
            Answer::None => Ok(Vec::new()),
            Answer::Fixed(n) => self.transport.read_exact(n, self.timeout),
            Answer::Hash => self.transport.read_until_hash(MAX_ANSWER, self.timeout),
        }
    }

    /// Stuur een opdracht en ontleed het antwoord. Een onleesbaar of afgebroken antwoord: de
    /// invoer leegmaken en één keer opnieuw. Helemaal geen antwoord: [`DeviceError::Timeout`].
    pub fn exchange<T>(
        &mut self,
        cmd: &str,
        answer: Answer,
        parse: impl Fn(&[u8]) -> Option<T>,
    ) -> Result<T> {
        self.ensure_open()?;
        let mut last = Vec::new();
        for _ in 0..2 {
            let got = self.send_and_read(cmd, answer)?;
            if let Some(v) = parse(&got) {
                return Ok(v);
            }
            if got.is_empty() {
                return Err(DeviceError::Timeout(tr!(
                    "De montering op {port} antwoordt niet op {cmd}",
                    port = self.port_name,
                    cmd = cmd
                )));
            }
            last = got;
        }
        let _ = self.transport.clear_input();
        Err(DeviceError::Io(tr!(
            "Onleesbaar antwoord van de montering op {cmd}: {got}",
            cmd = cmd,
            got = String::from_utf8_lossy(&last).escape_debug()
        )))
    }

    /// Opdracht zonder antwoord.
    pub fn send(&mut self, cmd: &str) -> Result<()> {
        self.ensure_open()?;
        self.send_and_read(cmd, Answer::None).map(|_| ())
    }

    /// Opdracht die met één `1` bevestigt.
    pub fn command(&mut self, cmd: &str) -> Result<()> {
        self.exchange(cmd, Answer::Fixed(1), |b| (b == b"1").then_some(()))
    }

    /// Opdracht die met `1` (gelukt) of `0` (geweigerd) antwoordt.
    pub fn accepted(&mut self, cmd: &str) -> Result<bool> {
        self.exchange(cmd, Answer::Fixed(1), |b| match b {
            b"1" => Some(true),
            b"0" => Some(false),
            _ => None,
        })
    }

    /// Vraag met een antwoord dat op `#` eindigt.
    pub fn query<T>(&mut self, cmd: &str, parse: impl Fn(&[u8]) -> Option<T>) -> Result<T> {
        self.exchange(cmd, Answer::Hash, parse)
    }
}
