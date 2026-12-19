//! PTP (Picture Transfer Protocol, ISO 15740): het standaardprotocol waarmee camera's over USB
//! worden aangestuurd. Dit bestand legt alleen de laag tussen protocol en kabel vast; de
//! transporten staan in `ptp/usb.rs` (rechtstreeks over USB, Linux en macOS) en `ptp/wpd.rs`
//! (Windows, via de camera-driver die Windows zelf meelevert).

use crate::Result;
use std::time::Duration;

pub mod usb;
pub mod wpd;

/// Datafase van een PTP-opdracht.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PtpData<'a> {
    /// Geen data, alleen opdracht en antwoord.
    None,
    /// De camera stuurt data terug.
    In,
    /// Wij sturen deze data mee.
    Out(&'a [u8]),
}

/// Antwoord op een PTP-opdracht.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PtpResponse {
    /// Antwoordcode (0x2001 = OK).
    pub code: u16,
    pub params: Vec<u32>,
    /// Ontvangen data bij [`PtpData::In`], anders leeg.
    pub data: Vec<u8>,
}

/// Een camera die gevonden is op deze computer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PtpDeviceEntry {
    /// Waarmee het transport hem weer opent (USB: bus en adres; Windows: het apparaat-id).
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    /// USB-nummers, als het transport ze kent (Canon = 0x04A9).
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
}

/// De verbinding met één camera. Een transport regelt zelf het inpakken van opdrachten
/// (containers, transactienummers).
pub trait PtpTransport: Send {
    fn open(&mut self) -> Result<()>;
    fn close(&mut self);
    fn is_open(&self) -> bool;
    /// `true` als het transport de PTP-sessie zelf al opent en sluit (Windows). De laag erboven
    /// stuurt dan geen OpenSession en CloseSession.
    fn manages_session(&self) -> bool;
    /// Voer één opdracht uit: opdracht, eventuele datafase, antwoord.
    fn transact(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse>;
}
