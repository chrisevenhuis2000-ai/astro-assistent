//! Platformonafhankelijke hulpstukken van het WPD-transport: foutvertaling, apparaatnamen en
//! blokrekenkunde voor grote datafasen. Buiten Windows gebruiken alleen de tests ze.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::ptp::PtpDeviceEntry;
use crate::{DeviceError, Result};
use nachtwacht_i18n::tr;

/// Blokgrootte als de driver geen voorkeur opgeeft.
pub(crate) const DEFAULT_CHUNK: u32 = 1 << 20;
/// Grenzen voor de blokgrootte die de driver voorstelt (`OPTIMAL_TRANSFER_BUFFER_SIZE`).
pub(crate) const MIN_CHUNK: u32 = 256 << 10;
pub(crate) const MAX_CHUNK: u32 = 4 << 20;
/// Grootte die "onbekend" betekent (MTP: 0xFFFFFFFF); groter telt ook als onbekend.
pub(crate) const UNKNOWN_SIZE: u64 = 0xFFFF_FFFF;
/// Hooguit zoveel vooraf reserveren, wat de camera ook als grootte opgeeft.
pub(crate) const MAX_PREALLOC: usize = 64 << 20;
/// Een datafase groter dan dit is een kapotte driver (een CR2 is zo'n 25 MB).
pub(crate) const MAX_DATA: usize = 1 << 31;

// ───────────────────────────── Fouten ─────────────────────────────

/// Naam van een PTP-opdracht in foutmeldingen.
pub(crate) fn op_name(code: u16) -> String {
    format!("0x{code:04X}")
}

// HRESULT's (Win32-fouten als HRESULT_FROM_WIN32 = 0x8007xxxx). Nagekeken tegen de
// windows-sys-0.61-constanten en de SDK-header PortableDevice.h (E_WPD_*).
const E_NOTIMPL: u32 = 0x8000_4001;
const E_ACCESSDENIED: u32 = 0x8007_0005;
const E_INVALIDARG: u32 = 0x8007_0057;
const REGDB_E_CLASSNOTREG: u32 = 0x8004_0154;
const E_WPD_DEVICE_NOT_OPEN: u32 = 0x802A_0002;
const E_WPD_DEVICE_IS_HUNG: u32 = 0x802A_0006;

const fn win32(code: u32) -> u32 {
    0x8007_0000 | (code & 0xFFFF)
}

/// Win32-foutnummers die we apart behandelen.
pub(crate) mod win32_codes {
    pub const ERROR_FILE_NOT_FOUND: u32 = 2;
    pub const ERROR_PATH_NOT_FOUND: u32 = 3;
    pub const ERROR_INVALID_HANDLE: u32 = 6;
    pub const ERROR_NOT_READY: u32 = 21;
    pub const ERROR_GEN_FAILURE: u32 = 31;
    pub const ERROR_SHARING_VIOLATION: u32 = 32;
    pub const ERROR_NOT_SUPPORTED: u32 = 50;
    pub const ERROR_DEV_NOT_EXIST: u32 = 55;
    pub const ERROR_SEM_TIMEOUT: u32 = 121;
    pub const ERROR_INVALID_NAME: u32 = 123;
    pub const ERROR_BUSY: u32 = 170;
    pub const WAIT_TIMEOUT: u32 = 258;
    pub const ERROR_NO_SUCH_DEVICE: u32 = 433;
    pub const ERROR_OPERATION_ABORTED: u32 = 995;
    pub const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
    pub const ERROR_NOT_FOUND: u32 = 1168;
    pub const ERROR_CANCELLED: u32 = 1223;
    pub const ERROR_TIMEOUT: u32 = 1460;
    pub const ERROR_DEVICE_REMOVED: u32 = 1617;
}

/// Vertaal een HRESULT (van de aanroep zelf of uit `WPD_PROPERTY_COMMON_HRESULT`) naar onze
/// foutsoorten. `what` zegt waarbij het misging (bv. de opdrachtcode).
pub(crate) fn map_hresult(hr: i32, what: &str) -> DeviceError {
    use win32_codes::*;
    let u = hr as u32;
    match u {
        x if x == E_ACCESSDENIED || x == win32(ERROR_SHARING_VIOLATION) => {
            DeviceError::Io(
                tr!(
                    "Windows geeft Nightgazer geen toegang tot de camera. Meestal houdt een ander \
                     programma hem vast: EOS Utility, het importeren in de Foto's-app of een ander \
                     opnameprogramma. Sluit dat programma en probeer het opnieuw."
                )
                .to_string(),
            )
        }
        x if x == win32(ERROR_BUSY) => {
            DeviceError::Timeout(tr!("De camera is bezig ({what}); probeer het zo opnieuw", what = what))
        }
        x if x == win32(ERROR_DEVICE_NOT_CONNECTED)
            || x == win32(ERROR_GEN_FAILURE)
            || x == win32(ERROR_NOT_READY)
            || x == win32(ERROR_DEV_NOT_EXIST)
            || x == win32(ERROR_DEVICE_REMOVED)
            || x == win32(ERROR_NO_SUCH_DEVICE)
            || x == win32(ERROR_INVALID_HANDLE)
            || x == E_WPD_DEVICE_NOT_OPEN =>
        {
            DeviceError::NotConnected(tr!(
                "De camera is niet meer bereikbaar ({what}): losgekoppeld, uitgeschakeld of in \
                 slaap gevallen",
                what = what
            ))
        }
        x if x == win32(ERROR_FILE_NOT_FOUND)
            || x == win32(ERROR_PATH_NOT_FOUND)
            || x == win32(ERROR_NOT_FOUND)
            || x == win32(ERROR_INVALID_NAME) =>
        {
            DeviceError::NotConnected(
                tr!("Camera niet gevonden. Controleer de USB-kabel en of de camera aan staat.")
                    .to_string(),
            )
        }
        x if x == win32(ERROR_SEM_TIMEOUT)
            || x == win32(ERROR_TIMEOUT)
            || x == win32(WAIT_TIMEOUT)
            || x == E_WPD_DEVICE_IS_HUNG =>
        {
            DeviceError::Timeout(tr!("De camera antwoordt niet op tijd ({what})", what = what))
        }
        x if x == win32(ERROR_CANCELLED) || x == win32(ERROR_OPERATION_ABORTED) => {
            DeviceError::Cancelled(tr!("Afgebroken ({what})", what = what))
        }
        x if x == E_NOTIMPL || x == win32(ERROR_NOT_SUPPORTED) => DeviceError::NotSupported(tr!(
            "Het Windows-stuurprogramma van de camera kan dit niet ({what})",
            what = what
        )),
        REGDB_E_CLASSNOTREG => DeviceError::NotSupported(
            tr!("Windows Portable Devices ontbreekt op deze computer; camera's via USB werken hier niet")
                .to_string(),
        ),
        E_INVALIDARG => DeviceError::Invalid(tr!(
            "Ongeldige opdracht voor de camera ({what})",
            what = what
        )),
        _ => DeviceError::Driver {
            code: hr,
            message: tr!(
                "Windows meldt fout {code} bij {what}",
                code = format!("0x{u:08X}"),
                what = what
            ),
        },
    }
}

/// Onvolledig of onverwacht antwoord van de WPD-driver.
pub(crate) fn bad_reply(what: &str) -> DeviceError {
    DeviceError::Invalid(tr!(
        "Onvolledig antwoord van het camerastuurprogramma ({what})",
        what = what
    ))
}

// ───────────────────────────── Apparaatlijst ─────────────────────────────

/// Wat de WPD-beheerder over één apparaat weet.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct DeviceStrings {
    pub id: String,
    pub friendly_name: String,
    pub manufacturer: String,
    pub description: String,
}

impl DeviceStrings {
    pub(crate) fn into_entry(self) -> PtpDeviceEntry {
        let (vendor_id, product_id) = usb_ids(&self.id);
        let name = [&self.friendly_name, &self.description, &self.id]
            .into_iter()
            .map(|s| s.trim())
            .find(|s| !s.is_empty())
            .unwrap_or_default()
            .to_string();
        PtpDeviceEntry {
            name,
            manufacturer: self.manufacturer.trim().to_string(),
            id: self.id,
            vendor_id,
            product_id,
        }
    }
}

/// USB-nummers uit een apparaat-id als `\\?\usb#vid_04a9&pid_32d9#…#{…}` (hoofdletters maken
/// niet uit). `None` als ze er niet (goed) in staan.
pub(crate) fn usb_ids(id: &str) -> (Option<u16>, Option<u16>) {
    let lower = id.to_ascii_lowercase();
    (hex4_after(&lower, "vid_"), hex4_after(&lower, "pid_"))
}

/// Precies vier hexadecimale cijfers direct na `tag`.
fn hex4_after(s: &str, tag: &str) -> Option<u16> {
    let start = s.find(tag)? + tag.len();
    let digits = s.get(start..start + 4)?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if s.as_bytes()
        .get(start + 4)
        .is_some_and(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

// ───────────────────────────── Blokken ─────────────────────────────

/// Blokgrootte voor READ_DATA/WRITE_DATA: wat de driver voorstelt (binnen grenzen), anders 1 MiB.
pub(crate) fn chunk_size(optimal: Option<u32>) -> u32 {
    match optimal {
        Some(n) if n > 0 => n.clamp(MIN_CHUNK, MAX_CHUNK),
        _ => DEFAULT_CHUNK,
    }
}

fn size_known(total: u64) -> bool {
    total < UNKNOWN_SIZE
}

/// Hoeveel bytes de volgende READ_DATA vraagt; `None` als alles binnen is.
pub(crate) fn next_read(total: u64, done: u64, chunk: u32) -> Option<u32> {
    let chunk = chunk.max(1);
    if !size_known(total) {
        return Some(chunk);
    }
    let rest = total.saturating_sub(done);
    (rest > 0).then(|| rest.min(u64::from(chunk)) as u32)
}

/// Verder lezen na een blok van `got` bytes, waar `asked` gevraagd was? Een leeg blok stopt
/// altijd (de opgegeven grootte kan een bovengrens zijn); bij onbekende grootte stopt ook een
/// kort blok (zo beschrijft Microsoft het einde bij grootte 0xFFFFFFFF).
pub(crate) fn read_more(total: u64, asked: u32, got: u32) -> bool {
    got > 0 && (size_known(total) || got >= asked)
}

/// Hoeveel we vooraf reserveren voor een datafase van `total` bytes.
pub(crate) fn initial_capacity(total: u64, chunk: u32) -> usize {
    if size_known(total) {
        (total as usize).min(MAX_PREALLOC)
    } else {
        chunk as usize
    }
}

/// Lees een datafase in blokken. `read(n, out)` vraagt hooguit `n` bytes, zet ze achter `out`
/// en geeft terug hoeveel het er waren. Groeit lineair (geen kwadratisch kopiëren): elk blok
/// wordt één keer achteraan toegevoegd.
pub(crate) fn read_loop(
    total: u64,
    chunk: u32,
    what: &str,
    mut read: impl FnMut(u32, &mut Vec<u8>) -> Result<u32>,
) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(initial_capacity(total, chunk));
    while let Some(n) = next_read(total, out.len() as u64, chunk) {
        let before = out.len();
        let got = read(n, &mut out)?;
        // Nooit meer aannemen dan gevraagd of dan er werkelijk bij kwam.
        let got = got.min(n).min((out.len() - before) as u32);
        out.truncate(before + got as usize);
        if out.len() > MAX_DATA {
            return Err(DeviceError::Invalid(tr!(
                "De camera stuurt meer data dan verwacht ({what})",
                what = what
            )));
        }
        if !read_more(total, n, got) {
            break;
        }
    }
    Ok(out)
}

/// Het volgende stuk om te schrijven; `None` als alles verstuurd is.
pub(crate) fn next_write(len: usize, done: usize, chunk: u32) -> Option<std::ops::Range<usize>> {
    (done < len).then(|| done..len.min(done + chunk.max(1) as usize))
}

/// Schrijf `data` in blokken. `write(blok)` geeft terug hoeveel bytes de driver aannam.
pub(crate) fn write_loop(
    data: &[u8],
    chunk: u32,
    what: &str,
    mut write: impl FnMut(&[u8]) -> Result<usize>,
) -> Result<()> {
    let mut done = 0;
    while let Some(range) = next_write(data.len(), done, chunk) {
        let asked = range.len();
        let n = write(&data[range])?;
        if n == 0 {
            return Err(DeviceError::Io(tr!(
                "De camera neemt geen data meer aan ({what})",
                what = what
            )));
        }
        done += n.min(asked);
    }
    Ok(())
}
