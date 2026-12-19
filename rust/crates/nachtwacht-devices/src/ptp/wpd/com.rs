//! Windows Portable Devices via COM: de enige plek met `unsafe` in het WPD-transport.
//!
//! De interfaces (`IPortableDevice`, `IPortableDeviceManager`, `IPortableDeviceValues`,
//! `IPortableDevicePropVariantCollection`) komen uit de `windows`-crate. Die genereert de vtables
//! uit de officiële Win32-metadata; een zelf geschreven vtable met één methode op de verkeerde
//! plek zou stil geheugen beschadigen. Ter controle is de volgorde vergeleken met de C-vtables in
//! de SDK-headers PortableDeviceApi.h en PortableDeviceTypes.h (Windows SDK 10.0.16299):
//! `IPortableDevice`: Open, SendCommand, Content, Capabilities, Cancel, Close, Advise, Unadvise,
//! GetPnPDeviceID; `IPortableDeviceManager`: GetDevices, RefreshDeviceList,
//! GetDeviceFriendlyName, GetDeviceDescription, GetDeviceManufacturer, GetDeviceProperty,
//! GetPrivateDevices; `IPortableDevicePropVariantCollection`: GetCount, GetAt, Add, GetType,
//! ChangeType, Clear, RemoveAt.
//!
//! Eigendomsregels (WPD-documentatie), hier per type in RAII gevat:
//! - Interfaces: de `windows`-typen doen AddRef bij `clone` en Release bij `drop`.
//! - [`PropVar`] bezit een PROPVARIANT en ruimt op met `PropVariantClear` (ook wat `GetValue`
//!   en `IPortableDevicePropVariantCollection::GetAt` teruggeven is van de aanroeper).
//! - [`CoTaskMem`] bezit geheugen dat WPD voor ons maakte (`GetStringValue`, `GetBufferValue`,
//!   `GetDevices`) en geeft het vrij met `CoTaskMemFree`.
//! - `SetBufferValue`/`SetStringValue`/`Add` kopiëren wat ze krijgen; onze buffers blijven van ons.
//!
//! Threads: alles draait in het multithreaded appartement (MTA). Zie [`DeviceCancel`] voor
//! waarom `Cancel` vanaf een andere thread mag.

use super::{
    bad_reply, chunk_size, map_hresult, op_name, read_loop, write_loop, Canceller, DeviceStrings,
    Opened, Phase, Session, UNKNOWN_SIZE,
};
use crate::ptp::PtpResponse;
use crate::{DeviceError, Result};
use nachtwacht_i18n::tr;
use std::ffi::c_void;
use std::marker::PhantomData;
use windows::core::{Interface, GUID, PCWSTR, PWSTR};
use windows::Win32::Devices::PortableDevices::{
    IPortableDevice, IPortableDeviceManager, IPortableDevicePropVariantCollection,
    IPortableDeviceValues, PortableDevice, PortableDeviceFTM, PortableDeviceManager,
    PortableDevicePropVariantCollection, PortableDeviceValues, WPD_CLIENT_DESIRED_ACCESS,
    WPD_CLIENT_MAJOR_VERSION, WPD_CLIENT_MINOR_VERSION, WPD_CLIENT_NAME, WPD_CLIENT_REVISION,
    WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, WPD_COMMAND_MTP_EXT_END_DATA_TRANSFER,
    WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITHOUT_DATA_PHASE,
    WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ,
    WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_WRITE, WPD_COMMAND_MTP_EXT_READ_DATA,
    WPD_COMMAND_MTP_EXT_WRITE_DATA, WPD_PROPERTY_COMMON_COMMAND_CATEGORY,
    WPD_PROPERTY_COMMON_COMMAND_ID, WPD_PROPERTY_COMMON_HRESULT,
    WPD_PROPERTY_MTP_EXT_OPERATION_CODE, WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS,
    WPD_PROPERTY_MTP_EXT_OPTIMAL_TRANSFER_BUFFER_SIZE, WPD_PROPERTY_MTP_EXT_RESPONSE_CODE,
    WPD_PROPERTY_MTP_EXT_RESPONSE_PARAMS, WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT,
    WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ,
    WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ,
    WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_WRITE,
    WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_WRITTEN, WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Variant::{VARENUM, VT_I4, VT_I8, VT_UI1, VT_UI2, VT_UI4, VT_UI8};

/// `GENERIC_READ | GENERIC_WRITE` (winnt.h; nagekeken tegen windows-sys 0.61).
pub(super) const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
/// `SECURITY_IMPERSONATION` = `SECURITY_IMPERSONATION_LEVEL(SecurityImpersonation)` =
/// `2 << 16` (winbase.h; windows-sys 0.61 `Storage::FileSystem::SECURITY_IMPERSONATION` = 131072).
/// Microsoft raadt deze waarde aan voor `WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE`.
pub(super) const SECURITY_IMPERSONATION: u32 = 0x0002_0000;
/// Grens voor lijsten van de driver: een kapotte driver mag ons niet eindeloos laten lezen.
const MAX_ITEMS: u32 = 1024;
/// Grens voor teksten van de apparaatbeheerder (in tekens).
const MAX_TEXT: u32 = 4096;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn win_err(e: windows::core::Error, what: &str) -> DeviceError {
    map_hresult(e.code().0, what)
}

// ───────────────────────────── Appartement ─────────────────────────────

/// COM op deze thread, in het multithreaded appartement. Bij `drop`: `CoUninitialize`. Niet
/// `Send`: hoort bij één thread.
pub(super) struct Apartment(PhantomData<*const ()>);

impl Apartment {
    pub(super) fn enter() -> Result<Apartment> {
        // SAFETY: geen pointers (de gereserveerde parameter is NULL); elke geslaagde
        // CoInitializeEx (ook S_FALSE) wordt door precies één CoUninitialize in `drop` gevolgd.
        // Mislukt hij (bv. RPC_E_CHANGED_MODE), dan maken we geen Apartment en volgt er niets.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            return Err(DeviceError::Io(tr!(
                "COM kon op deze thread niet starten (fout {code})",
                code = format!("0x{:08X}", hr.0 as u32)
            )));
        }
        Ok(Apartment(PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: hoort bij de geslaagde CoInitializeEx in `enter`; het type is niet `Send`, dus
        // dit draait op dezelfde thread.
        unsafe { CoUninitialize() };
    }
}

/// Maak een in-proces COM-object en vraag interface `T`.
pub(super) fn create<T: Interface>(clsid: &GUID, what: &str) -> Result<T> {
    // SAFETY: `clsid` is een geldige GUID; de `windows`-crate vraagt `T::IID` en neemt de
    // referentie die CoCreateInstance teruggeeft over in `T` (Release bij drop). COM is op
    // deze thread gestart door de aanroeper (een Apartment leeft zolang het object).
    unsafe { CoCreateInstance::<_, T>(clsid, None, CLSCTX_INPROC_SERVER) }
        .map_err(|e| win_err(e, what))
}

// ───────────────────────────── PROPVARIANT en CoTaskMem ─────────────────────────────

/// Een PROPVARIANT die wij bezitten.
#[repr(transparent)]
pub(super) struct PropVar(pub(super) PROPVARIANT);

impl PropVar {
    pub(super) fn empty() -> PropVar {
        // Allemaal nullen is VT_EMPTY.
        PropVar(PROPVARIANT::default())
    }

    pub(super) fn from_u32(v: u32) -> PropVar {
        let mut p = PropVar::empty();
        // SAFETY: we schrijven het VT_UI4-veld en het type in een lege PROPVARIANT; er wordt
        // niets overschreven dat opgeruimd moest worden. `Anonymous.Anonymous` is het gewone
        // (niet-DECIMAL) deel van de unie, dat bij alle nullen geldig is.
        unsafe {
            let inner = &mut *p.0.Anonymous.Anonymous;
            inner.Anonymous.ulVal = v;
            inner.vt = VT_UI4;
        }
        p
    }

    pub(super) fn vt(&self) -> VARENUM {
        // SAFETY: `vt` staat in elke PROPVARIANT op dezelfde plek en is altijd geïnitialiseerd.
        unsafe { self.0.Anonymous.Anonymous.vt }
    }

    /// Een niet-negatief geheel getal, ongeacht de breedte waarin de driver het zet.
    pub(super) fn as_u64(&self) -> Option<u64> {
        let vt = self.vt();
        // SAFETY: we lezen alleen het unieveld dat bij `vt` hoort; het zijn gewone getallen.
        unsafe {
            let u = &self.0.Anonymous.Anonymous.Anonymous;
            match vt {
                VT_UI1 => Some(u64::from(u.bVal)),
                VT_UI2 => Some(u64::from(u.uiVal)),
                VT_UI4 => Some(u64::from(u.ulVal)),
                VT_UI8 => Some(u.uhVal),
                VT_I4 => u64::try_from(u.lVal).ok(),
                VT_I8 => u64::try_from(u.hVal).ok(),
                _ => None,
            }
        }
    }
}

impl Drop for PropVar {
    fn drop(&mut self) {
        // SAFETY: de PROPVARIANT is geïnitialiseerd (nullen, door ons gevuld met een getal, of
        // door WPD gevuld en aan ons gegeven); PropVariantClear geeft de inhoud vrij en zet hem
        // op VT_EMPTY.
        let _ = unsafe { PropVariantClear(&mut self.0) };
    }
}

/// Geheugen dat WPD met CoTaskMemAlloc voor ons maakte.
struct CoTaskMem(*mut c_void);

impl Drop for CoTaskMem {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: de pointer komt van een WPD-methode die zegt dat de aanroeper hem met
            // CoTaskMemFree vrijgeeft, en hij wordt maar één keer vrijgegeven (alleen hier).
            unsafe { CoTaskMemFree(Some(self.0 as *const c_void)) };
        }
    }
}

/// Lees een NUL-afgesloten tekst die WPD voor ons maakte en geef hem vrij.
///
/// # Safety
/// `p` is NULL of een NUL-afgesloten UTF-16-tekst uit CoTaskMemAlloc die van ons is.
unsafe fn take_wide(p: PWSTR) -> Vec<u16> {
    let owner = CoTaskMem(p.0 as *mut c_void);
    if owner.0.is_null() {
        return Vec::new();
    }
    // SAFETY: volgens de aanroeper NUL-afgesloten en geldig tot `owner` hem vrijgeeft (na deze
    // regel, want `to_vec` kopieert).
    unsafe { p.as_wide() }.to_vec()
}

// ───────────────────────────── IPortableDeviceValues ─────────────────────────────

fn set_err(e: windows::core::Error, key: &str) -> DeviceError {
    win_err(e, key)
}

/// Kleine veilige laag over `IPortableDeviceValues`.
pub(super) struct Values(pub(super) IPortableDeviceValues);

impl Values {
    pub(super) fn new() -> Result<Values> {
        create::<IPortableDeviceValues>(&PortableDeviceValues, "PortableDeviceValues").map(Values)
    }

    pub(super) fn set_u32(&self, key: &PROPERTYKEY, v: u32) -> Result<()> {
        // SAFETY: `key` is een geldige PROPERTYKEY die de aanroep overleeft; de waarde gaat
        // per waarde mee.
        unsafe { self.0.SetUnsignedIntegerValue(key, v) }.map_err(|e| set_err(e, "UI4"))
    }

    pub(super) fn set_u64(&self, key: &PROPERTYKEY, v: u64) -> Result<()> {
        // SAFETY: zie `set_u32`.
        unsafe { self.0.SetUnsignedLargeIntegerValue(key, v) }.map_err(|e| set_err(e, "UI8"))
    }

    pub(super) fn set_guid(&self, key: &PROPERTYKEY, v: &GUID) -> Result<()> {
        // SAFETY: beide pointers wijzen naar waarden die de aanroep overleven; WPD kopieert.
        unsafe { self.0.SetGuidValue(key, v) }.map_err(|e| set_err(e, "CLSID"))
    }

    /// `s` moet NUL-afgesloten zijn (zie [`wide`]).
    pub(super) fn set_wide(&self, key: &PROPERTYKEY, s: &[u16]) -> Result<()> {
        if s.last() != Some(&0) {
            return Err(bad_reply("LPWSTR"));
        }
        // SAFETY: `s` eindigt op NUL (net gecontroleerd) en leeft tot na de aanroep; WPD
        // kopieert de tekst.
        unsafe { self.0.SetStringValue(key, PCWSTR(s.as_ptr())) }.map_err(|e| set_err(e, "LPWSTR"))
    }

    pub(super) fn set_buffer(&self, key: &PROPERTYKEY, data: &[u8]) -> Result<()> {
        // Een lege buffer zetten kan niet (WPD-documentatie van SetBufferValue).
        if data.is_empty() || u32::try_from(data.len()).is_err() {
            return Err(bad_reply("VT_VECTOR|VT_UI1"));
        }
        // SAFETY: `data` is geldig voor `data.len()` bytes (past in een u32, net gecontroleerd)
        // tijdens de aanroep; WPD kopieert de bytes.
        unsafe { self.0.SetBufferValue(key, data) }.map_err(|e| set_err(e, "VT_VECTOR|VT_UI1"))
    }

    pub(super) fn set_collection(
        &self,
        key: &PROPERTYKEY,
        c: &IPortableDevicePropVariantCollection,
    ) -> Result<()> {
        // SAFETY: geldige interface; WPD neemt zelf een referentie als het hem bewaart.
        unsafe { self.0.SetIPortableDevicePropVariantCollectionValue(key, c) }
            .map_err(|e| set_err(e, "VT_UNKNOWN"))
    }

    /// De waarde als PROPVARIANT (van ons), of `None` als de sleutel ontbreekt.
    pub(super) fn get(&self, key: &PROPERTYKEY) -> Option<PropVar> {
        // SAFETY: geldige sleutel; de teruggegeven PROPVARIANT is van de aanroeper en gaat
        // meteen in een PropVar (PropVariantClear bij drop).
        unsafe { self.0.GetValue(key) }.ok().map(PropVar)
    }

    pub(super) fn get_u64(&self, key: &PROPERTYKEY) -> Option<u64> {
        self.get(key)?.as_u64()
    }

    pub(super) fn get_u32(&self, key: &PROPERTYKEY) -> Option<u32> {
        u32::try_from(self.get_u64(key)?).ok()
    }

    /// Tekst als NUL-afgesloten UTF-16 (zo gaat hij ook weer terug naar de driver).
    pub(super) fn get_wide(&self, key: &PROPERTYKEY) -> Option<Vec<u16>> {
        // SAFETY: geldige sleutel; bij succes is de tekst van ons (CoTaskMemFree), wat
        // `take_wide` regelt.
        let p = unsafe { self.0.GetStringValue(key) }.ok()?;
        // SAFETY: `p` komt net van GetStringValue: NUL-afgesloten, CoTaskMem, van ons.
        let mut w = unsafe { take_wide(p) };
        w.push(0);
        Some(w)
    }

    #[cfg(test)]
    pub(super) fn get_guid(&self, key: &PROPERTYKEY) -> Option<GUID> {
        // SAFETY: geldige sleutel; een GUID gaat per waarde terug.
        unsafe { self.0.GetGuidValue(key) }.ok()
    }

    /// `WPD_PROPERTY_COMMON_HRESULT`, of `None` als hij ontbreekt.
    pub(super) fn get_hresult(&self, key: &PROPERTYKEY) -> Option<i32> {
        // SAFETY: geldige sleutel; een HRESULT gaat per waarde terug.
        unsafe { self.0.GetErrorValue(key) }.ok().map(|h| h.0)
    }

    /// Hang de bytes onder `key` (VT_VECTOR|VT_UI1), hooguit `max`, achter `out`. Geeft het
    /// aantal toegevoegde bytes.
    pub(super) fn append_buffer(
        &self,
        key: &PROPERTYKEY,
        max: usize,
        out: &mut Vec<u8>,
    ) -> Result<usize> {
        let mut p: *mut u8 = std::ptr::null_mut();
        let mut len = 0u32;
        // SAFETY: twee geldige plekken om in te schrijven; bij succes is de buffer van ons
        // (CoTaskMemFree, geregeld door `owner`).
        let r = unsafe { self.0.GetBufferValue(key, &mut p, &mut len) };
        let owner = CoTaskMem(p as *mut c_void);
        r.map_err(|e| win_err(e, "VT_VECTOR|VT_UI1"))?;
        if owner.0.is_null() || len == 0 {
            return Ok(0);
        }
        let n = (len as usize).min(max);
        // SAFETY: WPD gaf een buffer van `len` bytes die leeft tot `owner` hem vrijgeeft (na
        // het kopiëren); we lezen er hooguit `n <= len` van.
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
        drop(owner);
        Ok(n)
    }

    /// Lijst van getallen (een IPortableDevicePropVariantCollection van VT_UI4) onder `key`.
    pub(super) fn get_u32_list(&self, key: &PROPERTYKEY) -> Option<Vec<u32>> {
        // SAFETY: geldige sleutel; de interface is van ons (Release bij drop).
        let c = unsafe { self.0.GetIPortableDevicePropVariantCollectionValue(key) }.ok()?;
        Some(collection_u32s(&c))
    }
}

/// Nieuwe lege lijst.
pub(super) fn new_collection() -> Result<IPortableDevicePropVariantCollection> {
    create(
        &PortableDevicePropVariantCollection,
        "PortableDevicePropVariantCollection",
    )
}

pub(super) fn collection_add_u32(c: &IPortableDevicePropVariantCollection, v: u32) -> Result<()> {
    let pv = PropVar::from_u32(v);
    // SAFETY: `pv` is een geldige VT_UI4-PROPVARIANT die de aanroep overleeft; Add kopieert
    // hem (PropVariantCopy), dus `pv` blijft van ons en wordt bij drop opgeruimd.
    unsafe { c.Add(&pv.0) }.map_err(|e| win_err(e, "Add"))
}

pub(super) fn collection_u32s(c: &IPortableDevicePropVariantCollection) -> Vec<u32> {
    let mut n = 0u32;
    // SAFETY: GetCount schrijft het aantal in `n` (de metadata noemt de pointer `const`, maar
    // het is een uitvoerparameter; hij komt van een `&mut`).
    if unsafe { c.GetCount(std::ptr::addr_of_mut!(n).cast_const()) }.is_err() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n.min(MAX_ITEMS) as usize);
    for i in 0..n.min(MAX_ITEMS) {
        let mut pv = PropVar::empty();
        // SAFETY: `pv` is leeg (er lekt niets bij overschrijven); GetAt vult hem met een kopie
        // die van ons is (PropVariantClear via `pv`). Uitvoerparameter ondanks `const` in de
        // metadata, zie GetCount.
        let r = unsafe { c.GetAt(i, std::ptr::addr_of_mut!(pv.0).cast_const()) };
        if r.is_ok() {
            if let Some(v) = pv.as_u64().and_then(|v| u32::try_from(v).ok()) {
                out.push(v);
            }
        }
    }
    out
}

// ───────────────────────────── Opdrachten opbouwen ─────────────────────────────

/// Parameters met alleen de opdracht zelf (categorie = fmtid, id = pid van de opdrachtsleutel).
pub(super) fn command_params(cmd: &PROPERTYKEY) -> Result<Values> {
    let v = Values::new()?;
    v.set_guid(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY, &cmd.fmtid)?;
    v.set_u32(&WPD_PROPERTY_COMMON_COMMAND_ID, cmd.pid)?;
    Ok(v)
}

/// Parameters voor één van de drie EXECUTE_COMMAND-opdrachten: PTP-code en -parameters.
pub(super) fn operation_params(cmd: &PROPERTYKEY, code: u16, params: &[u32]) -> Result<Values> {
    let v = command_params(cmd)?;
    v.set_u32(&WPD_PROPERTY_MTP_EXT_OPERATION_CODE, u32::from(code))?;
    let c = new_collection()?;
    for p in params {
        collection_add_u32(&c, *p)?;
    }
    v.set_collection(&WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS, &c)?;
    Ok(v)
}

/// READ_DATA: hooguit `n` bytes lezen in de context. WPD wil de buffer in het verzoek zien
/// (`zeros` heeft minstens `n` bytes).
pub(super) fn read_params(context: &[u16], n: u32, zeros: &[u8]) -> Result<Values> {
    let v = command_params(&WPD_COMMAND_MTP_EXT_READ_DATA)?;
    v.set_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, context)?;
    v.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ, n)?;
    v.set_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &zeros[..n as usize])?;
    Ok(v)
}

/// WRITE_DATA: dit blok schrijven in de context.
pub(super) fn write_params(context: Option<&[u16]>, block: &[u8]) -> Result<Values> {
    let v = command_params(&WPD_COMMAND_MTP_EXT_WRITE_DATA)?;
    if let Some(c) = context {
        v.set_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, c)?;
    }
    let n = u32::try_from(block.len()).map_err(|_| bad_reply("NUM_BYTES_TO_WRITE"))?;
    v.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_WRITE, n)?;
    v.set_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, block)?;
    Ok(v)
}

/// END_DATA_TRANSFER voor deze context.
pub(super) fn end_params(context: Option<&[u16]>) -> Result<Values> {
    let v = command_params(&WPD_COMMAND_MTP_EXT_END_DATA_TRANSFER)?;
    if let Some(c) = context {
        v.set_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, c)?;
    }
    Ok(v)
}

/// De fout ín de resultaten (`WPD_PROPERTY_COMMON_HRESULT`), het tweede foutniveau van
/// `SendCommand`.
pub(super) fn check_results(results: &Values, what: &str) -> Result<()> {
    match results.get_hresult(&WPD_PROPERTY_COMMON_HRESULT) {
        Some(hr) if hr < 0 => Err(map_hresult(hr, what)),
        _ => Ok(()),
    }
}

/// Antwoordcode en -parameters uit de resultaten.
pub(super) fn parse_response(results: &Values, what: &str) -> Result<PtpResponse> {
    let code = results
        .get_u32(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE)
        .and_then(|c| u16::try_from(c).ok())
        .ok_or_else(|| bad_reply(what))?;
    let params = results
        .get_u32_list(&WPD_PROPERTY_MTP_EXT_RESPONSE_PARAMS)
        .unwrap_or_default();
    Ok(PtpResponse {
        code,
        params,
        data: Vec::new(),
    })
}

/// Begin van een datafase: transfercontext, totale grootte, blokgrootte.
pub(super) struct Transfer {
    pub(super) context: Option<Vec<u16>>,
    pub(super) total: u64,
    pub(super) chunk: u32,
}

pub(super) fn parse_transfer(results: &Values) -> Transfer {
    Transfer {
        context: results.get_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT),
        total: results
            .get_u64(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE)
            .unwrap_or(UNKNOWN_SIZE),
        chunk: chunk_size(results.get_u32(&WPD_PROPERTY_MTP_EXT_OPTIMAL_TRANSFER_BUFFER_SIZE)),
    }
}

/// Resultaten van één READ_DATA: hang de gelezen bytes (hooguit `asked`) achter `out`.
pub(super) fn take_read(results: &Values, asked: u32, out: &mut Vec<u8>) -> Result<u32> {
    let got = results
        .get_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ)
        .unwrap_or(0)
        .min(asked);
    if got == 0 {
        // Een lege buffer ophalen kan niet (GetBufferValue-documentatie).
        return Ok(0);
    }
    let n = results.append_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, got as usize, out)?;
    Ok(n as u32)
}

// ───────────────────────────── De camera ─────────────────────────────

/// Clientinformatie voor `IPortableDevice::Open`, zoals Microsofts voorbeeld bij Open: naam,
/// versie, SECURITY_IMPERSONATION en lees- én schrijfrechten (eigen PTP-opdrachten schrijven).
pub(super) fn client_info() -> Result<Values> {
    let v = Values::new()?;
    let version = |i: usize| {
        env!("CARGO_PKG_VERSION")
            .split('.')
            .nth(i)
            .and_then(|x| x.parse::<u32>().ok())
            .unwrap_or(0)
    };
    v.set_wide(&WPD_CLIENT_NAME, &wide("Nightgazer"))?;
    v.set_u32(&WPD_CLIENT_MAJOR_VERSION, version(0))?;
    v.set_u32(&WPD_CLIENT_MINOR_VERSION, version(1))?;
    v.set_u32(&WPD_CLIENT_REVISION, version(2))?;
    v.set_u32(
        &WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE,
        SECURITY_IMPERSONATION,
    )?;
    v.set_u32(&WPD_CLIENT_DESIRED_ACCESS, GENERIC_READ_WRITE)?;
    Ok(v)
}

/// Maak het camera-object: de variant met free-threaded marshaler als die er is.
pub(super) fn create_device() -> Result<IPortableDevice> {
    create::<IPortableDevice>(&PortableDeviceFTM, "PortableDeviceFTM")
        .or_else(|_| create::<IPortableDevice>(&PortableDevice, "PortableDevice"))
}

/// Open de camera met dit apparaat-id. Draait op de eigen thread van de verbinding.
pub(super) fn open_device(id: &str) -> Result<Opened> {
    let apartment = Apartment::enter()?;
    let info = client_info()?;
    let device = create_device()?;
    let wid = wide(id);
    let what = tr!("verbinden");
    // SAFETY: `wid` is NUL-afgesloten en leeft tot na de aanroep; `info` is een geldige
    // IPortableDeviceValues. Open bewaart geen van beide pointers na terugkeer (de tekst wordt
    // gekopieerd, de interface krijgt zo nodig een eigen referentie).
    unsafe { device.Open(PCWSTR(wid.as_ptr()), &info.0) }.map_err(|e| win_err(e, what))?;
    let cancel = DeviceCancel(device.clone());
    Ok((
        Box::new(WpdSession {
            device,
            _apartment: apartment,
        }),
        Box::new(cancel),
    ))
}

/// Een geopende camera. Velden worden in deze volgorde opgeruimd: eerst de camera (Close en
/// Release), dan pas het appartement (CoUninitialize).
struct WpdSession {
    device: IPortableDevice,
    _apartment: Apartment,
}

impl WpdSession {
    /// `SendCommand` met beide foutniveaus: de HRESULT van de aanroep en die in de resultaten.
    fn send(&self, params: &Values, what: &str) -> Result<Values> {
        // SAFETY: `device` is een geopende IPortableDevice; `params` een geldige
        // IPortableDeviceValues die de aanroep overleeft. De resultaten zijn van ons (Release
        // bij drop van `Values`).
        let results = unsafe { self.device.SendCommand(0, &params.0) }
            .map(Values)
            .map_err(|e| win_err(e, what))?;
        check_results(&results, what)?;
        Ok(results)
    }

    fn end(&self, context: Option<&[u16]>, what: &str) -> Result<PtpResponse> {
        let r = self.send(&end_params(context)?, what)?;
        parse_response(&r, what)
    }

    fn read(&self, code: u16, params: &[u32], what: &str) -> Result<PtpResponse> {
        let p = operation_params(
            &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ,
            code,
            params,
        )?;
        let t = parse_transfer(&self.send(&p, what)?);
        let context = t.context.ok_or_else(|| bad_reply(what))?;
        // Eén nulbuffer voor alle verzoeken; SetBufferValue kopieert hem.
        let zeros = vec![0u8; t.chunk as usize];
        let data = read_loop(t.total, t.chunk, what, |n, out| {
            let r = self.send(&read_params(&context, n, &zeros)?, what)?;
            take_read(&r, n, out)
        });
        // Ook na een fout de overdracht afsluiten, anders blijft de driver erin hangen.
        let end = self.end(Some(context.as_slice()), what);
        let data = data?;
        let mut resp = end?;
        resp.data = data;
        Ok(resp)
    }

    fn write(&self, code: u16, params: &[u32], bytes: &[u8], what: &str) -> Result<PtpResponse> {
        let p = operation_params(
            &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_WRITE,
            code,
            params,
        )?;
        p.set_u64(
            &WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE,
            bytes.len() as u64,
        )?;
        let t = parse_transfer(&self.send(&p, what)?);
        let context = t.context.as_deref();
        let sent = write_loop(bytes, t.chunk, what, |block| {
            let r = self.send(&write_params(context, block)?, what)?;
            Ok(r.get_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_WRITTEN)
                .map_or(block.len(), |n| n as usize))
        });
        let end = self.end(context, what);
        sent?;
        end
    }
}

impl Session for WpdSession {
    fn transact(&mut self, code: u16, params: &[u32], data: &Phase) -> Result<PtpResponse> {
        let what = op_name(code);
        match data {
            Phase::None => {
                let p = operation_params(
                    &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITHOUT_DATA_PHASE,
                    code,
                    params,
                )?;
                let r = self.send(&p, &what)?;
                parse_response(&r, &what)
            }
            Phase::In => self.read(code, params, &what),
            Phase::Out(bytes) => self.write(code, params, bytes, &what),
        }
    }
}

impl Drop for WpdSession {
    fn drop(&mut self) {
        // SAFETY: geldige interface; Close mag ook als de camera al weg is (geeft dan een fout
        // die we negeren). Release volgt bij het opruimen van het veld.
        let _ = unsafe { self.device.Close() };
    }
}

/// Een extra referentie op de camera, alleen om `Cancel` aan te roepen vanaf een hulpthread.
///
/// De `windows`-typen zijn niet `Send`, omdat een COM-pointer in het algemeen bij één
/// appartement hoort. Hier mag het wel:
/// - de verbindingsthread en de hulpthread zitten allebei in het MTA (de hulpthread roept zelf
///   `CoInitializeEx(COINIT_MULTITHREADED)` aan vóór hij de pointer gebruikt), en binnen het MTA
///   is een interfacepointer op elke thread geldig zonder marshaling;
/// - bovendien maken we de camera bij voorkeur als `CLSID_PortableDeviceFTM`, die de
///   free-threaded marshaler gebruikt: dan is de pointer zelfs over appartementen heen geldig;
/// - `IPortableDevice::Cancel` is bedoeld om vanaf een andere thread een lopende `SendCommand`
///   af te breken (documentatie van SendCommand: "attempt to cancel the command by calling
///   IPortableDevice::Cancel from a separate thread");
/// - AddRef/Release zijn thread-safe; de verbindingsthread geeft deze referentie terug (via het
///   slot in `Worker`) vóór hij de camera sluit en COM afsluit, zodat er nooit een Release na
///   CoUninitialize komt.
struct DeviceCancel(IPortableDevice);

// SAFETY: zie hierboven: de pointer wordt alleen gebruikt op threads in het MTA (of via de
// FTM), en alleen voor Cancel, AddRef en Release, die daarvoor bedoeld zijn.
unsafe impl Send for DeviceCancel {}

impl Canceller for DeviceCancel {
    fn cancel(&self) {
        let Ok(_apartment) = Apartment::enter() else {
            return;
        };
        // SAFETY: geldige interface (we houden een referentie vast); deze thread zit nu in het
        // MTA, zie de uitleg bij DeviceCancel.
        let _ = unsafe { self.0.Cancel() };
    }
}

/// Voor de tests: een afbreker voor een (niet geopende) camera.
#[cfg(test)]
pub(super) fn device_canceller(device: IPortableDevice) -> Box<dyn Canceller> {
    Box::new(DeviceCancel(device))
}

// ───────────────────────────── Apparaatlijst ─────────────────────────────

/// Tekst van de apparaatbeheerder volgens het tweestappenpatroon: eerst de lengte (in tekens,
/// met de NUL), dan de tekst.
fn manager_text(get: impl Fn(PWSTR, *mut u32) -> windows::core::Result<()>) -> String {
    let mut len = 0u32;
    if get(PWSTR::null(), &mut len).is_err() || len == 0 {
        return String::new();
    }
    let len = len.min(MAX_TEXT);
    let mut buf = vec![0u16; len as usize];
    let mut n = len;
    if get(PWSTR(buf.as_mut_ptr()), &mut n).is_err() {
        return String::new();
    }
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Alle WPD-apparaten met naam, fabrikant en omschrijving. Draait in een eigen appartement.
pub(super) fn list_devices() -> Result<Vec<DeviceStrings>> {
    let _apartment = Apartment::enter()?;
    let mgr = create::<IPortableDeviceManager>(&PortableDeviceManager, "PortableDeviceManager")?;
    let what = "GetDevices";
    let mut count = 0u32;
    // SAFETY: eerst alleen het aantal vragen: NULL-lijst en een plek voor het aantal.
    unsafe { mgr.GetDevices(std::ptr::null_mut(), &mut count) }.map_err(|e| win_err(e, what))?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let cap = count.min(MAX_ITEMS);
    let mut ids = vec![PWSTR::null(); cap as usize];
    let mut got = cap;
    // SAFETY: `ids` biedt `got` plekken; WPD zet in elk ervan een tekst uit CoTaskMemAlloc die
    // van ons is. Ook bij een fout (te kleine lijst) kan een deel gevuld zijn; daarom ruimen we
    // hieronder elke niet-NULL plek op, wat de uitkomst ook is.
    let r = unsafe { mgr.GetDevices(ids.as_mut_ptr(), &mut got) };
    let texts: Vec<Vec<u16>> = ids
        .iter()
        .filter(|p| !p.is_null())
        // SAFETY: elke niet-NULL plek is een tekst die GetDevices net voor ons maakte; we geven
        // hem precies één keer vrij.
        .map(|p| unsafe { take_wide(*p) })
        .collect();
    if let Err(e) = r {
        if texts.is_empty() {
            return Err(win_err(e, what));
        }
    }
    let mut out = Vec::with_capacity(texts.len());
    for t in texts.iter().take(got.min(cap) as usize) {
        let mut w = t.clone();
        w.push(0);
        let id = PCWSTR(w.as_ptr());
        // SAFETY: (geldt voor alle drie) `id` is NUL-afgesloten en leeft tot na de aanroep; de buffer is
        // NULL (alleen de lengte vragen) of biedt `*len` tekens.
        let friendly = manager_text(|b, n| unsafe { mgr.GetDeviceFriendlyName(id, b, n) });
        // SAFETY: zie hierboven.
        let manufacturer = manager_text(|b, n| unsafe { mgr.GetDeviceManufacturer(id, b, n) });
        // SAFETY: zie hierboven.
        let description = manager_text(|b, n| unsafe { mgr.GetDeviceDescription(id, b, n) });
        out.push(DeviceStrings {
            id: String::from_utf16_lossy(t),
            friendly_name: friendly,
            manufacturer,
            description,
        });
    }
    Ok(out)
}
