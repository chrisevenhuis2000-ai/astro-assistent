//! PTP rechtstreeks over USB (Linux en macOS), met de pure-Rust `nusb`.
//!
//! PTP over USB (de "Still Image Capture Device"-klasse, interface 6/1/1) gebruikt twee
//! bulk-eindpunten. Elke fase is een container: u32 lengte (inclusief kop), u16 soort
//! (1 opdracht, 2 data, 3 antwoord, 4 gebeurtenis), u16 code, u32 transactienummer, dan
//! parameters (u32) of data. Een fase langer dan één pakket loopt over meerdere pakketten;
//! is de lengte precies een veelvoud van de pakketgrootte, dan volgt een pakket van lengte 0.
//! OpenSession heeft transactienummer 0; daarna tellen we vanaf 1.
//!
//! Het inpakken staat los van USB ([`BulkPipe`]), zodat het zonder camera te testen is. Op
//! Windows bestaat deze module als stub (daar praat `ptp::wpd` met de driver van Windows).

use std::time::Duration;

use nachtwacht_i18n::tr;

use super::{PtpData, PtpDeviceEntry, PtpResponse, PtpTransport};
use crate::{DeviceError, Result};

pub const CONTAINER_COMMAND: u16 = 1;
pub const CONTAINER_DATA: u16 = 2;
pub const CONTAINER_RESPONSE: u16 = 3;
pub const CONTAINER_EVENT: u16 = 4;
const HEADER: usize = 12;

/// Grootte van één leesopdracht op het bulk-IN-eindpunt (veelvoud van elke pakketgrootte).
pub const READ_CHUNK: usize = 512 * 1024;

/// Fout van een eindpunt.
#[derive(Debug, Clone, PartialEq)]
pub enum PipeError {
    /// Het eindpunt staat stil (STALL): de camera weigerde of de fase liep fout.
    Stall,
    Timeout,
    Disconnected,
    Other(String),
}

/// De twee bulk-eindpunten van een PTP-interface.
pub trait BulkPipe {
    fn max_packet(&self) -> usize;
    /// Eén schrijfopdracht (de laag eronder deelt in pakketten).
    fn write(&mut self, data: &[u8], timeout: Duration) -> std::result::Result<(), PipeError>;
    /// Eén leesopdracht van hoogstens `max` bytes (een veelvoud van de pakketgrootte); klaar
    /// bij een kort pakket of als `max` vol is. Leeg = een pakket van lengte 0.
    fn read(&mut self, max: usize, timeout: Duration) -> std::result::Result<Vec<u8>, PipeError>;
    /// Stilstand opheffen op beide eindpunten.
    fn clear_halt(&mut self);
    /// Klasseverzoek "Cancel" voor deze transactie (goedkoop herstel na een time-out).
    fn cancel(&mut self, transaction: u32);
}

fn pipe_err(e: PipeError) -> DeviceError {
    match e {
        PipeError::Timeout => {
            DeviceError::Timeout(tr!("De camera antwoordt niet op tijd over USB").to_string())
        }
        PipeError::Disconnected => {
            DeviceError::Io(tr!("Verbinding met de camera verbroken").to_string())
        }
        PipeError::Stall => DeviceError::Io(
            tr!("De camera weigerde de USB-overdracht (eindpunt geblokkeerd)").to_string(),
        ),
        PipeError::Other(m) => DeviceError::Io(tr!("USB-fout: {e}", e = m)),
    }
}

fn bad(what: &str) -> DeviceError {
    DeviceError::Io(tr!(
        "Onverwacht USB-antwoord van de camera ({what})",
        what = what
    ))
}

/// Container-kop plus inhoud.
pub fn container(kind: u16, code: u16, tx: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(HEADER + payload.len());
    v.extend_from_slice(&((HEADER + payload.len()) as u32).to_le_bytes());
    v.extend_from_slice(&kind.to_le_bytes());
    v.extend_from_slice(&code.to_le_bytes());
    v.extend_from_slice(&tx.to_le_bytes());
    v.extend_from_slice(payload);
    v
}

/// Een ontvangen container.
#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub kind: u16,
    pub code: u16,
    pub tx: u32,
    pub payload: Vec<u8>,
}

/// Het inpakken van transacties op een [`BulkPipe`].
pub struct Framer<P: BulkPipe> {
    pub pipe: P,
    next_tx: u32,
    session: bool,
    /// Bytes die al binnen waren maar bij de volgende container horen (een camera die het
    /// nulpakket weglaat).
    carry: Vec<u8>,
    /// De camera is weg (kabel eruit); deze verbinding is niet meer te gebruiken.
    pub disconnected: bool,
}

impl<P: BulkPipe> Framer<P> {
    pub fn new(pipe: P) -> Self {
        Self {
            pipe,
            next_tx: 1,
            session: false,
            carry: Vec::new(),
            disconnected: false,
        }
    }

    fn note(&mut self, e: PipeError) -> DeviceError {
        if e == PipeError::Disconnected {
            self.disconnected = true;
        }
        pipe_err(e)
    }

    /// Schrijf één fase; met een nulpakket erachter als de lengte precies op een
    /// pakketgrens valt.
    fn send(&mut self, bytes: &[u8], timeout: Duration) -> Result<()> {
        self.pipe.write(bytes, timeout).map_err(|e| self.note(e))?;
        let mps = self.pipe.max_packet().max(1);
        if bytes.len().is_multiple_of(mps) {
            self.pipe.write(&[], timeout).map_err(|e| self.note(e))?;
        }
        Ok(())
    }

    /// Lees één container (kop plus inhoud over zoveel pakketten als nodig).
    fn receive(&mut self, timeout: Duration) -> Result<Container> {
        let mut first = std::mem::take(&mut self.carry);
        // een los nulpakket (afsluiter van de vorige fase) overslaan
        for _ in 0..3 {
            if !first.is_empty() {
                break;
            }
            first = self
                .pipe
                .read(READ_CHUNK, timeout)
                .map_err(|e| self.note(e))?;
        }
        if first.len() < HEADER {
            return Err(bad("korte kop"));
        }
        let len = u32::from_le_bytes([first[0], first[1], first[2], first[3]]) as usize;
        let kind = u16::from_le_bytes([first[4], first[5]]);
        let code = u16::from_le_bytes([first[6], first[7]]);
        let tx = u32::from_le_bytes([first[8], first[9], first[10], first[11]]);
        let mut buf = first;
        // 0xFFFFFFFF: langer dan 4 GB, lezen tot een kort pakket
        let unknown_len = len == u32::MAX as usize;
        if !unknown_len && len < HEADER {
            return Err(bad("lengte"));
        }
        let mps = self.pipe.max_packet().max(1);
        loop {
            if !unknown_len && buf.len() >= len {
                break;
            }
            let want = if unknown_len {
                READ_CHUNK
            } else {
                (len - buf.len()).div_ceil(mps) * mps
            }
            .min(READ_CHUNK);
            let more = self.pipe.read(want, timeout).map_err(|e| self.note(e))?;
            let short = more.len() < want;
            buf.extend_from_slice(&more);
            if more.is_empty() || (unknown_len && short) {
                break;
            }
        }
        if !unknown_len {
            if buf.len() < len {
                return Err(bad("afgebroken data"));
            }
            self.carry = buf.split_off(len);
        }
        buf.drain(..HEADER);
        Ok(Container {
            kind,
            code,
            tx,
            payload: buf,
        })
    }

    /// Eén transactie: opdracht, eventueel data, antwoord.
    pub fn transact(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        // OpenSession, en alles buiten een sessie, met nummer 0
        let tx = if code == 0x1002 || !self.session {
            0
        } else {
            self.next_tx
        };
        let r = self.run(tx, code, params, data, timeout);
        if r.is_err() {
            self.carry.clear();
        }
        match (code, &r) {
            (0x1002, Ok(resp)) if resp.code == 0x2001 || resp.code == 0x201E => {
                self.session = true;
                self.next_tx = 1;
            }
            (0x1003, _) => self.session = false,
            _ if tx != 0 => self.next_tx = self.next_tx.wrapping_add(1).max(1),
            _ => {}
        }
        if let Err(DeviceError::Timeout(_)) = &r {
            self.pipe.cancel(tx);
            self.pipe.clear_halt();
        } else if let Err(DeviceError::Io(_)) = &r {
            self.pipe.clear_halt();
        }
        r
    }

    fn run(
        &mut self,
        tx: u32,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        let mut p = Vec::with_capacity(params.len() * 4);
        for v in params.iter().take(5) {
            p.extend_from_slice(&v.to_le_bytes());
        }
        self.send(&container(CONTAINER_COMMAND, code, tx, &p), timeout)?;
        if let PtpData::Out(d) = data {
            // kop en het begin van de data in één overdracht (sommige camera's eisen dat)
            self.send(&container(CONTAINER_DATA, code, tx, d), timeout)?;
        }
        let mut received = Vec::new();
        loop {
            let c = self.receive(timeout)?;
            match c.kind {
                CONTAINER_DATA => {
                    received = c.payload;
                }
                CONTAINER_RESPONSE => {
                    if c.tx != tx {
                        return Err(bad("transactienummer"));
                    }
                    let params = c
                        .payload
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| u32::from_le_bytes(*b))
                        .collect();
                    return Ok(PtpResponse {
                        code: c.code,
                        params,
                        data: if matches!(data, PtpData::In) {
                            received
                        } else {
                            Vec::new()
                        },
                    });
                }
                // gebeurtenissen horen op het interrupt-eindpunt; hier negeren
                CONTAINER_EVENT => {}
                _ => return Err(bad("soort container")),
            }
        }
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn usb_error(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(tr!("USB-fout: {e}", e = e))
}

fn not_open() -> DeviceError {
    DeviceError::NotConnected(tr!("De camera is niet verbonden").to_string())
}

// ───────────────────────────── nusb (niet-Windows) ─────────────────────────────

#[cfg(not(windows))]
mod imp {
    use std::time::Duration;

    use nusb::descriptors::TransferType;
    use nusb::transfer::{
        Buffer, Bulk, ControlOut, ControlType, In, Out, Recipient, TransferError,
    };
    use nusb::{Endpoint, Interface, MaybeFuture};

    use super::*;

    pub(super) struct NusbPipe {
        iface: Interface,
        ep_in: Endpoint<Bulk, In>,
        ep_out: Endpoint<Bulk, Out>,
        mps: usize,
    }

    fn map(e: TransferError) -> PipeError {
        match e {
            TransferError::Stall => PipeError::Stall,
            TransferError::Cancelled => PipeError::Timeout,
            TransferError::Disconnected => PipeError::Disconnected,
            e => PipeError::Other(e.to_string()),
        }
    }

    impl BulkPipe for NusbPipe {
        fn max_packet(&self) -> usize {
            self.mps
        }

        fn write(&mut self, data: &[u8], timeout: Duration) -> std::result::Result<(), PipeError> {
            let mut b = Buffer::new(data.len());
            b.extend_from_slice(data);
            self.ep_out
                .transfer_blocking(b, timeout)
                .status
                .map_err(map)
        }

        fn read(
            &mut self,
            max: usize,
            timeout: Duration,
        ) -> std::result::Result<Vec<u8>, PipeError> {
            let n = max.div_ceil(self.mps).max(1) * self.mps;
            let c = self.ep_in.transfer_blocking(Buffer::new(n), timeout);
            c.status.map_err(map)?;
            let mut v = c.buffer.into_vec();
            v.truncate(c.actual_len);
            Ok(v)
        }

        fn clear_halt(&mut self) {
            let _ = self.ep_in.clear_halt().wait();
            let _ = self.ep_out.clear_halt().wait();
        }

        fn cancel(&mut self, transaction: u32) {
            // klasseverzoek 0x64: annuleringscode 0x4001 plus transactienummer
            let mut d = vec![0x01, 0x40];
            d.extend_from_slice(&transaction.to_le_bytes());
            let _ = self
                .iface
                .control_out(
                    ControlOut {
                        control_type: ControlType::Class,
                        recipient: Recipient::Interface,
                        request: 0x64,
                        value: 0,
                        index: self.iface.interface_number() as u16,
                        data: &d,
                    },
                    Duration::from_millis(500),
                )
                .wait();
        }
    }

    /// Zoek de PTP-interface (klasse 6/1/1) en zijn bulk-eindpunten.
    fn open_pipe(info: &nusb::DeviceInfo) -> Result<NusbPipe> {
        let dev = info.open().wait().map_err(open_error)?;
        let cfg = dev.active_configuration().map_err(usb_error)?;
        let mut found = None;
        for alt in cfg.interface_alt_settings() {
            if alt.class() == 6 && alt.subclass() == 1 {
                let mut bin = None;
                let mut bout = None;
                for ep in alt.endpoints() {
                    if ep.transfer_type() == TransferType::Bulk {
                        if ep.address() & 0x80 != 0 {
                            bin = Some((ep.address(), ep.max_packet_size()));
                        } else {
                            bout = Some(ep.address());
                        }
                    }
                }
                if let (Some(i), Some(o)) = (bin, bout) {
                    found = Some((alt.interface_number(), i, o));
                    break;
                }
            }
        }
        let Some((n, (ein, mps), eout)) = found else {
            return Err(DeviceError::NotSupported(
                tr!("Dit USB-apparaat heeft geen PTP-camera-interface").to_string(),
            ));
        };
        let iface = dev
            .detach_and_claim_interface(n)
            .wait()
            .map_err(open_error)?;
        let ep_in = iface.endpoint::<Bulk, In>(ein).map_err(open_error)?;
        let ep_out = iface.endpoint::<Bulk, Out>(eout).map_err(open_error)?;
        Ok(NusbPipe {
            iface,
            ep_in,
            ep_out,
            mps: mps.max(64),
        })
    }

    fn open_error(e: nusb::Error) -> DeviceError {
        match e.kind() {
            nusb::ErrorKind::PermissionDenied => DeviceError::Io(tr!(
                "Geen toegang tot de camera via USB. Linux: voeg een udev-regel toe voor Canon (idVendor 04a9, bijvoorbeeld MODE=\"0666\" of de groep plugdev) en sluit de camera opnieuw aan."
            ).to_string()),
            nusb::ErrorKind::Busy => DeviceError::Io(tr!(
                "De camera is in gebruik door een ander programma, vaak de foto-importeur van het bureaublad (gvfs, Shotwell, Foto's). Ontkoppel de camera in de bestandsbeheerder of sluit dat programma."
            ).to_string()),
            nusb::ErrorKind::Disconnected | nusb::ErrorKind::NotFound => DeviceError::Io(
                tr!("Camera niet gevonden; staat hij aan en zit de kabel erin?").to_string(),
            ),
            _ => usb_error(e),
        }
    }

    pub(super) fn id_of(d: &nusb::DeviceInfo) -> String {
        format!("usb:{}:{}", d.bus_id(), d.device_address())
    }

    fn is_ptp(d: &nusb::DeviceInfo) -> bool {
        d.interfaces().any(|i| i.class() == 6 && i.subclass() == 1)
            || d.vendor_id() == crate::canon::codes::CANON_USB_VENDOR
    }

    pub fn list() -> Vec<PtpDeviceEntry> {
        let Ok(devs) = nusb::list_devices().wait() else {
            return Vec::new();
        };
        devs.filter(is_ptp)
            .map(|d| PtpDeviceEntry {
                id: id_of(&d),
                name: d.product_string().unwrap_or("PTP-camera").to_string(),
                manufacturer: d.manufacturer_string().unwrap_or_default().to_string(),
                vendor_id: Some(d.vendor_id()),
                product_id: Some(d.product_id()),
            })
            .collect()
    }

    /// Zoek het apparaat bij een id: "usb:bus:adres", "vvvv:pppp" of het serienummer; leeg =
    /// de eerste Canon.
    pub(super) fn find(id: &str) -> Result<nusb::DeviceInfo> {
        let devs: Vec<_> = nusb::list_devices().wait().map_err(usb_error)?.collect();
        let id = id.trim();
        let hit = devs.into_iter().find(|d| {
            if id.is_empty() {
                return d.vendor_id() == crate::canon::codes::CANON_USB_VENDOR && is_ptp(d);
            }
            if id_of(d) == id {
                return true;
            }
            if d.serial_number() == Some(id) {
                return true;
            }
            let vp = format!("{:04x}:{:04x}", d.vendor_id(), d.product_id());
            vp.eq_ignore_ascii_case(id)
        });
        hit.ok_or_else(|| {
            DeviceError::Io(
                tr!("Camera niet gevonden; staat hij aan en zit de kabel erin?").to_string(),
            )
        })
    }

    pub(super) fn open(id: &str) -> Result<NusbPipe> {
        open_pipe(&find(id)?)
    }
}

#[cfg(not(windows))]
pub use imp::list;

/// Lijst van PTP-camera's (op Windows leeg: gebruik `ptp::wpd`).
#[cfg(windows)]
pub fn list() -> Vec<PtpDeviceEntry> {
    Vec::new()
}

/// PTP over USB naar één camera.
pub struct UsbTransport {
    id: String,
    #[cfg(not(windows))]
    framer: Option<Framer<imp::NusbPipe>>,
}

impl UsbTransport {
    /// `id` uit [`list`] ("usb:bus:adres"), "vvvv:pppp", een serienummer, of leeg voor de
    /// eerste Canon.
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            #[cfg(not(windows))]
            framer: None,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

impl PtpTransport for UsbTransport {
    #[cfg(not(windows))]
    fn open(&mut self) -> Result<()> {
        self.framer = None;
        self.framer = Some(Framer::new(imp::open(&self.id)?));
        Ok(())
    }

    #[cfg(windows)]
    fn open(&mut self) -> Result<()> {
        Err(DeviceError::NotSupported(
            tr!("Rechtstreeks USB is op Windows niet beschikbaar; gebruik de Windows-camera-aansluiting").to_string(),
        ))
    }

    fn close(&mut self) {
        #[cfg(not(windows))]
        {
            self.framer = None;
        }
    }

    fn is_open(&self) -> bool {
        #[cfg(not(windows))]
        {
            self.framer.is_some()
        }
        #[cfg(windows)]
        {
            false
        }
    }

    fn manages_session(&self) -> bool {
        false
    }

    #[allow(unused_variables)]
    fn transact(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        #[cfg(not(windows))]
        {
            let f = self.framer.as_mut().ok_or_else(not_open)?;
            let r = f.transact(code, params, data, timeout);
            if f.disconnected {
                // na een losgetrokken kabel is deze verbinding niet meer te gebruiken
                self.framer = None;
            }
            r
        }
        #[cfg(windows)]
        {
            Err(not_open())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Een eindpunt in het geheugen: schrijven wordt bewaard en in pakketten geknipt,
    /// lezen komt uit een vooraf gevulde stroom van pakketten.
    struct MemPipe {
        mps: usize,
        written: Vec<Vec<u8>>,
        /// Pakketten van de camera; een leesopdracht pakt pakketten tot een kort pakket of
        /// tot `max` vol is (zoals USB).
        incoming: VecDeque<Vec<u8>>,
        stall_next_read: bool,
        cancels: Vec<u32>,
        halts: u32,
    }

    impl MemPipe {
        fn new(mps: usize) -> Self {
            Self {
                mps,
                written: Vec::new(),
                incoming: VecDeque::new(),
                stall_next_read: false,
                cancels: Vec::new(),
                halts: 0,
            }
        }

        /// Zet een fase van de camera klaar als pakketten (met nulpakket op een grens).
        fn queue(&mut self, bytes: &[u8]) {
            for c in bytes.chunks(self.mps) {
                self.incoming.push_back(c.to_vec());
            }
            if bytes.len().is_multiple_of(self.mps) {
                self.incoming.push_back(Vec::new());
            }
        }
    }

    impl BulkPipe for MemPipe {
        fn max_packet(&self) -> usize {
            self.mps
        }

        fn write(&mut self, data: &[u8], _t: Duration) -> std::result::Result<(), PipeError> {
            self.written.push(data.to_vec());
            Ok(())
        }

        fn read(&mut self, max: usize, _t: Duration) -> std::result::Result<Vec<u8>, PipeError> {
            assert!(
                max.is_multiple_of(self.mps),
                "leesgrootte {max} geen veelvoud"
            );
            if self.stall_next_read {
                self.stall_next_read = false;
                return Err(PipeError::Stall);
            }
            let mut out = Vec::new();
            while out.len() < max {
                let Some(p) = self.incoming.pop_front() else {
                    if out.is_empty() {
                        return Err(PipeError::Timeout);
                    }
                    break;
                };
                let short = p.len() < self.mps;
                out.extend_from_slice(&p);
                if short {
                    break;
                }
            }
            Ok(out)
        }

        fn clear_halt(&mut self) {
            self.halts += 1;
        }

        fn cancel(&mut self, tx: u32) {
            self.cancels.push(tx);
        }
    }

    const T: Duration = Duration::from_secs(1);

    /// Een framer met open sessie (de volgende transactie heeft nummer 1).
    fn session(mps: usize) -> Framer<MemPipe> {
        let mut f = Framer::new(MemPipe::new(mps));
        f.pipe.queue(&response(0x2001, 0, &[]));
        f.transact(0x1002, &[1], PtpData::None, T).unwrap();
        f.pipe.written.clear();
        f
    }

    fn response(code: u16, tx: u32, params: &[u32]) -> Vec<u8> {
        let p: Vec<u8> = params.iter().flat_map(|v| v.to_le_bytes()).collect();
        container(CONTAINER_RESPONSE, code, tx, &p)
    }

    #[test]
    fn command_container_layout() {
        let c = container(CONTAINER_COMMAND, 0x9116, 7, &[1, 0, 0, 0]);
        assert_eq!(
            c,
            vec![16, 0, 0, 0, 1, 0, 0x16, 0x91, 7, 0, 0, 0, 1, 0, 0, 0]
        );
    }

    #[test]
    fn open_session_uses_transaction_zero_then_counts_from_one() {
        let mut f = Framer::new(MemPipe::new(512));
        f.pipe.queue(&response(0x2001, 0, &[]));
        f.transact(0x1002, &[1], PtpData::None, T).unwrap();
        assert_eq!(
            f.pipe.written[0],
            container(CONTAINER_COMMAND, 0x1002, 0, &1u32.to_le_bytes())
        );
        f.pipe.queue(&response(0x2001, 1, &[]));
        f.transact(0x9114, &[1], PtpData::None, T).unwrap();
        f.pipe.queue(&response(0x2001, 2, &[]));
        f.transact(0x9115, &[1], PtpData::None, T).unwrap();
        let txs: Vec<u32> = f
            .pipe
            .written
            .iter()
            .map(|w| u32::from_le_bytes([w[8], w[9], w[10], w[11]]))
            .collect();
        assert_eq!(txs, vec![0, 1, 2]);
    }

    #[test]
    fn data_in_over_many_packets() {
        let mut f = session(64);
        let payload: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        f.pipe
            .queue(&container(CONTAINER_DATA, 0x101B, 1, &payload));
        f.pipe.queue(&response(0x2001, 1, &[1000]));
        let r = f.transact(0x101B, &[5, 0, 1000], PtpData::In, T).unwrap();
        assert_eq!(r.code, 0x2001);
        assert_eq!(r.params, vec![1000]);
        assert_eq!(r.data, payload);
    }

    #[test]
    fn data_in_exactly_on_packet_boundary_with_zero_length_packet() {
        let mut f = session(64);
        // 12 kop + 116 = 128 = 2 pakketten precies, dan een nulpakket
        let payload = vec![0xAB; 116];
        f.pipe
            .queue(&container(CONTAINER_DATA, 0x9116, 1, &payload));
        f.pipe.queue(&response(0x2001, 1, &[]));
        let r = f.transact(0x9116, &[], PtpData::In, T).unwrap();
        assert_eq!(r.data, payload);
        assert!(f.pipe.incoming.is_empty());
    }

    #[test]
    fn data_out_sends_header_with_data_and_zero_length_packet_on_boundary() {
        let mut f = session(16);
        f.pipe.queue(&response(0x2001, 1, &[]));
        // 12 + 4 = 16: precies één pakket, dus een nulpakket erachter
        f.transact(0x9110, &[], PtpData::Out(&[1, 2, 3, 4]), T)
            .unwrap();
        // opdracht (12 bytes, geen grens), data (16 = grens), nulpakket
        assert_eq!(f.pipe.written.len(), 3);
        assert_eq!(f.pipe.written[0].len(), 12);
        assert_eq!(
            f.pipe.written[1],
            container(CONTAINER_DATA, 0x9110, 1, &[1, 2, 3, 4])
        );
        assert!(f.pipe.written[2].is_empty());
    }

    #[test]
    fn response_glued_to_data_without_zero_length_packet_is_kept() {
        let mut f = session(64);
        // 12 + 52 = 64: op een grens, maar de camera stuurt geen nulpakket
        let payload = vec![7u8; 52];
        let mut stream = container(CONTAINER_DATA, 0x9116, 1, &payload);
        stream.extend(response(0x2001, 1, &[]));
        for c in stream.chunks(64) {
            f.pipe.incoming.push_back(c.to_vec());
        }
        let r = f.transact(0x9116, &[], PtpData::In, T).unwrap();
        assert_eq!(r.code, 0x2001);
        assert_eq!(r.data, payload);
    }

    #[test]
    fn response_with_wrong_transaction_is_an_error() {
        let mut f = session(512);
        f.pipe.queue(&response(0x2001, 9, &[]));
        assert!(matches!(
            f.transact(0x9116, &[], PtpData::None, T),
            Err(DeviceError::Io(_))
        ));
    }

    #[test]
    fn stall_clears_halt_and_timeout_cancels() {
        let mut f = session(512);
        f.pipe.stall_next_read = true;
        assert!(matches!(
            f.transact(0x9116, &[], PtpData::In, T),
            Err(DeviceError::Io(_))
        ));
        assert_eq!(f.pipe.halts, 1);
        // niets in de rij: time-out → annuleren
        assert!(matches!(
            f.transact(0x9116, &[], PtpData::In, T),
            Err(DeviceError::Timeout(_))
        ));
        assert_eq!(f.pipe.cancels, vec![2]);
        assert_eq!(f.pipe.halts, 2);
    }

    #[test]
    fn event_container_on_bulk_is_skipped() {
        let mut f = session(512);
        f.pipe
            .queue(&container(CONTAINER_EVENT, 0x4002, 0, &[0, 0, 0, 0]));
        f.pipe.queue(&response(0x2019, 1, &[]));
        let r = f.transact(0x9116, &[], PtpData::None, T).unwrap();
        assert_eq!(r.code, 0x2019);
    }
}
