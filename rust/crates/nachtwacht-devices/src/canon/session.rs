//! Een PTP-sessie bovenop een [`PtpTransport`]: openen en sluiten, DeviceInfo, en elke
//! opdracht met afhandeling van "camera bezig" (0x2019: opnieuw proberen met oplopende
//! pauzes) en vertaling van antwoordcodes naar [`DeviceError`] met Nederlandse tekst.

use std::sync::Arc;
use std::time::Duration;

use nachtwacht_i18n::tr;

use super::clock::Clock;
use super::codes::*;
use super::pack::PtpDeviceInfo;
use crate::ptp::{PtpData, PtpResponse, PtpTransport};
use crate::{DeviceError, Result};

/// Gewone wachttijd op een antwoord.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// Voor ontspannen en scherpstellen (een lens die zoekt, de spiegel).
pub const TIMEOUT_RELEASE: Duration = Duration::from_secs(15);
/// Voor één blok van een download.
pub const TIMEOUT_DATA: Duration = Duration::from_secs(30);

/// Pauzes tussen pogingen bij "bezig": samen ruim 3 s.
const BUSY_BACKOFF_MS: [u64; 8] = [20, 40, 80, 160, 300, 500, 800, 1200];

/// Tekst bij een antwoordcode.
pub fn response_text(code: u16) -> String {
    match code {
        RC_GENERAL_ERROR => tr!("Algemene fout in de camera").to_string(),
        RC_SESSION_NOT_OPEN => tr!("Geen sessie met de camera open").to_string(),
        RC_OPERATION_NOT_SUPPORTED => tr!("De camera kent deze opdracht niet").to_string(),
        RC_PARAMETER_NOT_SUPPORTED | RC_INVALID_PARAMETER => {
            tr!("De camera weigert deze waarde").to_string()
        }
        RC_INVALID_OBJECT_HANDLE => tr!("Het beeld staat niet (meer) in de camera").to_string(),
        RC_DEVICE_PROP_NOT_SUPPORTED => {
            tr!("De camera kent deze instelling niet").to_string()
        }
        RC_STORE_FULL => tr!("De geheugenkaart of het geheugen van de camera is vol").to_string(),
        RC_STORE_NOT_AVAILABLE => tr!("Geen geheugenkaart in de camera").to_string(),
        RC_DEVICE_BUSY => tr!("De camera is bezig").to_string(),
        RC_INVALID_DEVICE_PROP_FORMAT | RC_INVALID_DEVICE_PROP_VALUE => {
            tr!("De camera weigert deze instelling").to_string()
        }
        RC_TRANSACTION_CANCELLED => tr!("Opdracht afgebroken").to_string(),
        RC_EOS_OPERATION_REFUSED => tr!(
            "De camera weigert dit nu (staat de modusknop goed, is er een menu open of is hij bezig?)"
        )
        .to_string(),
        RC_EOS_LOW_BATTERY => tr!("De batterij van de camera is te leeg").to_string(),
        RC_EOS_NOT_READY => tr!("De camera is nog niet klaar").to_string(),
        c => tr!("Onbekende fout {code} van de camera", code = format!("{c:#06x}")),
    }
}

/// Antwoordcode naar fout.
pub fn response_error(code: u16, op: u16) -> DeviceError {
    let text = response_text(code);
    match code {
        RC_OPERATION_NOT_SUPPORTED | RC_DEVICE_PROP_NOT_SUPPORTED => {
            DeviceError::NotSupported(text)
        }
        RC_PARAMETER_NOT_SUPPORTED
        | RC_INVALID_PARAMETER
        | RC_INVALID_DEVICE_PROP_FORMAT
        | RC_INVALID_DEVICE_PROP_VALUE => DeviceError::Invalid(text),
        RC_SESSION_NOT_OPEN => DeviceError::NotConnected(text),
        RC_TRANSACTION_CANCELLED => DeviceError::Cancelled(text),
        _ => DeviceError::Driver {
            code: code as i32,
            message: tr!(
                "{text} (opdracht {op})",
                text = text,
                op = format!("{op:#06x}")
            ),
        },
    }
}

/// De verbinding met één camera.
pub struct Session {
    transport: Box<dyn PtpTransport>,
    clock: Arc<dyn Clock>,
    /// Sessie open (door ons of door het transport).
    open: bool,
    /// Het transport gaf een I/O-fout; opnieuw verbinden is nodig.
    broken: bool,
    pub info: PtpDeviceInfo,
    /// Pogingen bij "bezig" (aantal pauzes uit [`BUSY_BACKOFF_MS`]).
    pub busy_retries: usize,
}

impl Session {
    pub fn new(transport: Box<dyn PtpTransport>, clock: Arc<dyn Clock>) -> Self {
        Self {
            transport,
            clock,
            open: false,
            broken: false,
            info: PtpDeviceInfo::default(),
            busy_retries: BUSY_BACKOFF_MS.len(),
        }
    }

    pub fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    pub fn is_open(&self) -> bool {
        self.open && !self.broken && self.transport.is_open()
    }

    pub fn supports(&self, op: u16) -> bool {
        self.info.supports(op)
    }

    /// Transport openen, DeviceInfo lezen en (als het transport dat niet zelf doet) een sessie
    /// openen. Een sessie die al open was (0x201E) is goed.
    pub fn open(&mut self) -> Result<()> {
        self.close();
        self.broken = false;
        self.transport.open()?;
        let r = self.raw(OC_GET_DEVICE_INFO, &[], PtpData::In, TIMEOUT)?;
        if r.code != RC_OK {
            self.transport.close();
            return Err(response_error(r.code, OC_GET_DEVICE_INFO));
        }
        self.info = PtpDeviceInfo::parse(&r.data)?;
        if !self.transport.manages_session() {
            let r = self.raw(OC_OPEN_SESSION, &[1], PtpData::None, TIMEOUT)?;
            match r.code {
                RC_OK | RC_SESSION_ALREADY_OPEN => {}
                c => {
                    self.transport.close();
                    return Err(response_error(c, OC_OPEN_SESSION));
                }
            }
        }
        self.open = true;
        Ok(())
    }

    /// Sessie sluiten (fouten genegeerd) en het transport dicht.
    pub fn close(&mut self) {
        if self.open && !self.broken && !self.transport.manages_session() {
            let _ = self
                .transport
                .transact(OC_CLOSE_SESSION, &[], PtpData::None, TIMEOUT);
        }
        self.open = false;
        self.transport.close();
    }

    /// Eén opdracht zonder herhaling of codecontrole. Een fout van het transport markeert de
    /// verbinding als stuk.
    pub fn raw(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        match self.transport.transact(code, params, data, timeout) {
            Ok(r) => Ok(r),
            Err(e) => {
                if matches!(
                    e,
                    DeviceError::Io(_) | DeviceError::NotConnected(_) | DeviceError::Timeout(_)
                ) {
                    self.broken = true;
                }
                Err(e)
            }
        }
    }

    /// Opdracht met herhaling bij "bezig"; geeft elk antwoord terug (ook foutcodes).
    pub fn call_any(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        if !self.open || self.broken {
            return Err(DeviceError::NotConnected(
                tr!("De camera is niet verbonden").to_string(),
            ));
        }
        let mut attempt = 0;
        loop {
            let r = self.raw(code, params, data, timeout)?;
            if r.code != RC_DEVICE_BUSY || attempt >= self.busy_retries {
                return Ok(r);
            }
            self.clock
                .sleep(Duration::from_millis(BUSY_BACKOFF_MS[attempt]));
            attempt += 1;
        }
    }

    /// Opdracht die OK moet opleveren.
    pub fn call(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        let r = self.call_any(code, params, data, timeout)?;
        if r.code == RC_OK {
            Ok(r)
        } else {
            Err(response_error(r.code, code))
        }
    }

    /// Kortweg: opdracht zonder data met de gewone wachttijd.
    pub fn simple(&mut self, code: u16, params: &[u32]) -> Result<()> {
        self.call(code, params, PtpData::None, TIMEOUT).map(|_| ())
    }
}
