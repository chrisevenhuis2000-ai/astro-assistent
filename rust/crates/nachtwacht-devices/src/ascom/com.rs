//! COM op Windows: de enige plek met `unsafe` in de ASCOM-driver.
//!
//! Late binding via `IDispatch` (zoals VBScript het doet): `CLSIDFromProgID` →
//! `CoCreateInstance` → `GetIDsOfNames` → `Invoke`. De interfaces (`IUnknown`, `IDispatch`,
//! `IEnumVARIANT`) beschrijven we zelf als vtables; `windows-sys` levert alleen de functies en
//! C-structuren.
//!
//! Eigendomsregels (OLE Automation), hier per type in RAII gevat:
//! - [`Variant`] bezit wat erin zit (BSTR, SAFEARRAY, interface) en ruimt op met `VariantClear`.
//! - Argumenten van `Invoke` blijven van de aanroeper; het resultaat en de BSTR's in EXCEPINFO
//!   worden van de aanroeper (opgeruimd door [`Variant`] en [`ExcepInfo`]).
//! - [`Unknown`] bezit één referentie en roept bij `drop` `Release` aan.
//! - Een SAFEARRAY lezen we alleen tussen `SafeArrayAccessData`/`SafeArrayUnaccessData`
//!   ([`ArrayLock`]); hij blijft van de VARIANT waar hij in zit.

use super::{clamp16, clamp16f, create_error, from_safearray, map_hresult, AscomDriverEntry};
use super::{Dispatch, Pixels, Value};
use crate::{DeviceError, Result};
use nachtwacht_i18n::tr;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};
use std::rc::Rc;
use std::time::Duration;
use windows_sys::core::{BSTR, GUID, HRESULT, PCWSTR};
use windows_sys::Win32::Foundation::{
    SysAllocStringLen, SysFreeString, SysStringLen, DISP_E_EXCEPTION, ERROR_SUCCESS, S_FALSE,
};
use windows_sys::Win32::System::Com::{
    CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, DISPATCH_METHOD,
    DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, SAFEARRAY,
};
use windows_sys::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayGetDim, SafeArrayGetElemsize, SafeArrayGetLBound,
    SafeArrayGetUBound, SafeArrayUnaccessData, DISPID_NEWENUM, DISPID_PROPERTYPUT,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::System::Variant::{
    VariantChangeType, VariantClear, VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_BYREF, VT_CY, VT_DATE,
    VT_DECIMAL, VT_DISPATCH, VT_EMPTY, VT_ERROR, VT_I1, VT_I2, VT_I4, VT_I8, VT_INT, VT_NULL,
    VT_R4, VT_R8, VT_TYPEMASK, VT_UI1, VT_UI2, VT_UI4, VT_UI8, VT_UINT, VT_UNKNOWN, VT_VARIANT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, PostThreadMessageW,
    TranslateMessage, MSG, MWMO_INPUTAVAILABLE, PM_NOREMOVE, PM_REMOVE, QS_ALLINPUT, WM_APP,
};

const IID_NULL: GUID = GUID::from_u128(0);
const IID_IDISPATCH: GUID = GUID::from_u128(0x00020400_0000_0000_c000_000000000046);
const IID_IENUMVARIANT: GUID = GUID::from_u128(0x00020404_0000_0000_c000_000000000046);
const LOCALE_USER_DEFAULT: u32 = 0x0400;
/// Grens voor verzamelingen: een kapotte enumerator mag ons niet eindeloos laten lezen.
const MAX_ITEMS: usize = 100_000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ───────────────────────────── Appartement en berichten ─────────────────────────────

/// COM op deze thread (STA). Bij `drop`: `CoUninitialize`. Niet `Send`: hoort bij één thread.
pub(super) struct Apartment(std::marker::PhantomData<*const ()>);

impl Apartment {
    pub(super) fn enter() -> Result<Apartment> {
        // SAFETY: geen pointers behalve de verplichte NULL; elke geslaagde CoInitializeEx (ook
        // S_FALSE) wordt door precies één CoUninitialize in `drop` gevolgd.
        let hr = unsafe {
            CoInitializeEx(
                null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        if hr < 0 {
            return Err(DeviceError::Io(tr!(
                "COM kon op deze thread niet starten (fout {code})",
                code = format!("0x{:08X}", hr as u32)
            )));
        }
        // Zorg dat de thread een berichtenwachtrij heeft voordat iemand hem een wekbericht
        // stuurt (PostThreadMessage faalt anders).
        // SAFETY: `msg` is een geldige, beschrijfbare MSG; PM_NOREMOVE haalt niets weg.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        }
        Ok(Apartment(std::marker::PhantomData))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: hoort bij de geslaagde CoInitializeEx in `enter`; het type is niet `Send`,
        // dus dit draait op dezelfde thread.
        unsafe { CoUninitialize() };
    }
}

pub(super) fn current_thread_id() -> u32 {
    // SAFETY: geen argumenten, geen voorwaarden.
    unsafe { GetCurrentThreadId() }
}

/// Wek de COM-thread uit zijn wachten (er staat een opdracht in het kanaal).
pub(super) fn wake_thread(thread_id: u32) {
    if thread_id != 0 {
        // SAFETY: alleen getallen; een ongeldig thread-id geeft een fout, geen ongedefinieerd
        // gedrag. Het bericht zelf doet niets (DispatchMessage negeert threadberichten).
        unsafe { PostThreadMessageW(thread_id, WM_APP, 0, 0) };
    }
}

/// Wacht hooguit `timeout` op een Windows-bericht en verwerk alle berichten die er zijn.
pub(super) fn pump_messages(timeout: Duration) {
    let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
    // SAFETY: nul handles (de pointer wordt dan niet gelezen); `msg` is een geldige MSG die
    // PeekMessage vult voordat Translate/Dispatch hem lezen.
    unsafe {
        MsgWaitForMultipleObjectsEx(0, null(), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

// ───────────────────────────── BSTR ─────────────────────────────

/// Een BSTR die wij bezitten.
struct Bstr(BSTR);

impl Bstr {
    fn new(s: &str) -> Result<Bstr> {
        let w: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: `w` is geldig voor `w.len()` tekens; SysAllocStringLen kopieert ze.
        let b = unsafe { SysAllocStringLen(w.as_ptr(), w.len() as u32) };
        if b.is_null() {
            return Err(DeviceError::Io(tr!("Te weinig geheugen").to_string()));
        }
        Ok(Bstr(b))
    }

    /// Geef het eigendom door (aan een VARIANT).
    fn into_raw(self) -> BSTR {
        let b = self.0;
        std::mem::forget(self);
        b
    }
}

impl Drop for Bstr {
    fn drop(&mut self) {
        // SAFETY: wij bezitten deze BSTR (uit SysAllocStringLen); NULL mag ook.
        unsafe { SysFreeString(self.0) };
    }
}

/// Lees een BSTR die van iemand anders blijft.
///
/// # Safety
/// `b` is NULL of een geldige BSTR die tijdens de aanroep blijft bestaan.
unsafe fn bstr_text(b: BSTR) -> String {
    if b.is_null() {
        return String::new();
    }
    // SAFETY: volgens de aanroeper een geldige BSTR; SysStringLen geeft het aantal tekens dat
    // er achter de pointer staat.
    let n = unsafe { SysStringLen(b) } as usize;
    // SAFETY: zie hierboven; we lezen precies die `n` tekens.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(b, n) })
}

// ───────────────────────────── Interfaces ─────────────────────────────

type Fn0 = *const c_void;

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IDispatchVtbl {
    base: IUnknownVtbl,
    get_type_info_count: Fn0,
    get_type_info: Fn0,
    get_ids_of_names: unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        *const PCWSTR,
        u32,
        u32,
        *mut i32,
    ) -> HRESULT,
    #[allow(clippy::type_complexity)]
    invoke: unsafe extern "system" fn(
        *mut c_void,
        i32,
        *const GUID,
        u32,
        u16,
        *mut DISPPARAMS,
        *mut VARIANT,
        *mut EXCEPINFO,
        *mut u32,
    ) -> HRESULT,
}

#[repr(C)]
struct IEnumVariantVtbl {
    base: IUnknownVtbl,
    next: unsafe extern "system" fn(*mut c_void, u32, *mut VARIANT, *mut u32) -> HRESULT,
    skip: Fn0,
    reset: Fn0,
    clone: Fn0,
}

/// Eén referentie op een COM-interface. De vtable hangt af van welk IID we vroegen; dat weet de
/// gebruiker van dit type.
struct Unknown(NonNull<c_void>);

impl Unknown {
    /// Neem een referentie over die al van ons is (uit CoCreateInstance/QueryInterface).
    ///
    /// # Safety
    /// `p` is NULL of een geldige interfacepointer waarvan wij één referentie bezitten.
    unsafe fn owned(p: *mut c_void) -> Option<Unknown> {
        NonNull::new(p).map(Unknown)
    }

    /// Een pointer die van iemand anders blijft: zelf een referentie nemen.
    ///
    /// # Safety
    /// `p` is NULL of een geldige interfacepointer.
    unsafe fn borrowed(p: *mut c_void) -> Option<Unknown> {
        let u = NonNull::new(p)?;
        // SAFETY: geldige interface volgens de aanroeper; AddRef staat in elke vtable vooraan.
        unsafe { (Self::vtbl_of::<IUnknownVtbl>(u).add_ref)(u.as_ptr()) };
        Some(Unknown(u))
    }

    /// # Safety
    /// `p` is een geldige interface waarvan de vtable met `T` begint.
    unsafe fn vtbl_of<'a, T>(p: NonNull<c_void>) -> &'a T {
        // SAFETY: een COM-interfacepointer wijst naar een pointer naar de vtable.
        unsafe { &**(p.as_ptr() as *const *const T) }
    }

    /// # Safety
    /// Deze interface hoort een vtable te hebben die met `T` begint.
    unsafe fn vtbl<T>(&self) -> &T {
        // SAFETY: zie de voorwaarde van deze functie.
        unsafe { Self::vtbl_of::<T>(self.0) }
    }

    fn ptr(&self) -> *mut c_void {
        self.0.as_ptr()
    }

    fn query(&self, iid: &GUID) -> Option<Unknown> {
        let mut out: *mut c_void = null_mut();
        // SAFETY: elke interface begint met IUnknown; `out` krijgt bij succes een referentie
        // die van ons is (en die `owned` overneemt).
        unsafe {
            let hr = (self.vtbl::<IUnknownVtbl>().query_interface)(self.ptr(), iid, &mut out);
            if hr < 0 {
                return None;
            }
            Unknown::owned(out)
        }
    }
}

impl Drop for Unknown {
    fn drop(&mut self) {
        // SAFETY: wij bezitten precies één referentie; Release geeft die terug.
        unsafe { (self.vtbl::<IUnknownVtbl>().release)(self.ptr()) };
    }
}

// ───────────────────────────── VARIANT ─────────────────────────────

/// Een VARIANT die wij bezitten. Zelfde geheugenindeling als `VARIANT`, zodat een
/// `Vec<Variant>` als `VARIANT`-array aan Invoke mee kan.
#[repr(transparent)]
pub(super) struct Variant(VARIANT);

impl Drop for Variant {
    fn drop(&mut self) {
        // SAFETY: de VARIANT is geïnitialiseerd (nullen = VT_EMPTY, of gevuld door ons of door
        // de driver); VariantClear geeft de inhoud vrij.
        unsafe { VariantClear(&mut self.0) };
    }
}

impl Variant {
    fn empty() -> Variant {
        // Allemaal nullen is VT_EMPTY.
        Variant(VARIANT::default())
    }

    fn vt(&self) -> u16 {
        // SAFETY: `vt` staat in elke VARIANT op dezelfde plek en is altijd geldig.
        unsafe { self.0.Anonymous.Anonymous.vt }
    }

    fn with(vt: u16, fill: impl FnOnce(&mut VARIANT)) -> Variant {
        let mut v = Variant::empty();
        fill(&mut v.0);
        // Het type pas zetten als de waarde erin staat.
        v.0.Anonymous.Anonymous.vt = vt;
        v
    }

    pub(super) fn from_value(v: &Value) -> Result<Variant> {
        Ok(match v {
            Value::Empty => Variant::empty(),
            Value::Bool(b) => Variant::with(VT_BOOL, |x| {
                x.Anonymous.Anonymous.Anonymous.boolVal = if *b { -1 } else { 0 }
            }),
            Value::Short(n) => Variant::with(VT_I2, |x| x.Anonymous.Anonymous.Anonymous.iVal = *n),
            Value::Int(n) => match i32::try_from(*n) {
                Ok(n) => Variant::with(VT_I4, |x| x.Anonymous.Anonymous.Anonymous.lVal = n),
                Err(_) => Variant::with(VT_R8, |x| {
                    x.Anonymous.Anonymous.Anonymous.dblVal = *n as f64
                }),
            },
            Value::Float(f) => {
                Variant::with(VT_R8, |x| x.Anonymous.Anonymous.Anonymous.dblVal = *f)
            }
            Value::Date(d) => Variant::with(VT_DATE, |x| x.Anonymous.Anonymous.Anonymous.date = *d),
            Value::Str(s) => {
                let b = Bstr::new(s)?.into_raw();
                // Vanaf hier bezit de VARIANT de BSTR (VariantClear geeft hem vrij).
                Variant::with(VT_BSTR, |x| x.Anonymous.Anonymous.Anonymous.bstrVal = b)
            }
            Value::Array(_) | Value::Object(_) => {
                return Err(DeviceError::Invalid(
                    tr!("Deze waarde kan niet naar een ASCOM-driver").to_string(),
                ))
            }
        })
    }

    /// Lees de inhoud als [`Value`]. De VARIANT blijft van ons.
    pub(super) fn to_value(&self) -> Result<Value> {
        let vt = self.vt();
        // SAFETY: we lezen steeds alleen het unieveld dat bij `vt` hoort; pointers in de
        // VARIANT zijn geldig zolang de VARIANT bestaat (wij bezitten hem en lenen hem hier).
        unsafe {
            let u = &self.0.Anonymous.Anonymous.Anonymous;
            if vt & VT_BYREF != 0 {
                if vt == VT_BYREF | VT_VARIANT && !u.pvarVal.is_null() {
                    // SAFETY: Variant is repr(transparent) over VARIANT; we lenen alleen.
                    return (*(u.pvarVal as *const Variant)).to_value();
                }
                return Err(unsupported(vt));
            }
            if vt & VT_ARRAY != 0 {
                return array_values(u.parray, vt & VT_TYPEMASK).map(Value::Array);
            }
            Ok(match vt {
                VT_EMPTY | VT_NULL | VT_ERROR => Value::Empty,
                VT_BOOL => Value::Bool(u.boolVal != 0),
                VT_I1 => Value::Int(u.cVal as i64),
                VT_UI1 => Value::Int(u.bVal as i64),
                VT_I2 => Value::Int(u.iVal as i64),
                VT_UI2 => Value::Int(u.uiVal as i64),
                VT_I4 | VT_INT => Value::Int(u.lVal as i64),
                VT_UI4 | VT_UINT => Value::Int(u.ulVal as i64),
                VT_I8 => Value::Int(u.llVal),
                VT_UI8 => Value::Int(i64::try_from(u.ullVal).unwrap_or(i64::MAX)),
                VT_R4 => Value::Float(u.fltVal as f64),
                VT_R8 => Value::Float(u.dblVal),
                VT_DATE => Value::Date(u.date),
                VT_BSTR => Value::Str(bstr_text(u.bstrVal)),
                VT_DISPATCH => match Unknown::borrowed(u.pdispVal) {
                    Some(d) => Value::Object(Rc::new(Object::from_unknown(d))),
                    None => Value::Empty,
                },
                VT_UNKNOWN => {
                    match Unknown::borrowed(u.punkVal).and_then(|x| x.query(&IID_IDISPATCH)) {
                        Some(d) => Value::Object(Rc::new(Object::from_unknown(d))),
                        None => Value::Empty,
                    }
                }
                VT_CY | VT_DECIMAL => {
                    let mut r = Variant::empty();
                    // SAFETY: bron en doel zijn geldige VARIANTs; het doel is leeg en wordt
                    // door `r` opgeruimd.
                    let hr = VariantChangeType(&mut r.0, &self.0, 0, VT_R8);
                    if hr < 0 || r.vt() != VT_R8 {
                        return Err(unsupported(vt));
                    }
                    Value::Float(r.0.Anonymous.Anonymous.Anonymous.dblVal)
                }
                _ => return Err(unsupported(vt)),
            })
        }
    }

    /// De interface in een VT_UNKNOWN of VT_DISPATCH, met een eigen referentie.
    fn interface(&self) -> Option<Unknown> {
        let vt = self.vt();
        // SAFETY: we lezen het unieveld dat bij `vt` hoort; `borrowed` neemt een eigen referentie.
        unsafe {
            match vt {
                VT_UNKNOWN => Unknown::borrowed(self.0.Anonymous.Anonymous.Anonymous.punkVal),
                VT_DISPATCH => Unknown::borrowed(self.0.Anonymous.Anonymous.Anonymous.pdispVal),
                _ => None,
            }
        }
    }

    /// Een beeld (`ImageArray`): 2-D of 3-D SAFEARRAY, elementen `[x][y]` of `[x][y][vlak]`.
    pub(super) fn to_pixels(&self) -> Result<Pixels> {
        let bad = || {
            DeviceError::Invalid(tr!(
                "Onverwacht antwoord van de ASCOM-driver ({what})",
                what = "ImageArray"
            ))
        };
        let vt = self.vt();
        if vt == VT_BYREF | VT_VARIANT {
            // SAFETY: bij VT_BYREF|VT_VARIANT is `pvarVal` het actieve veld; we lenen alleen.
            let inner = unsafe { self.0.Anonymous.Anonymous.Anonymous.pvarVal };
            if inner.is_null() {
                return Err(bad());
            }
            // SAFETY: niet-NULL pointer naar een geldige VARIANT die zo lang leeft als `self`.
            return unsafe { (*(inner as *const Variant)).to_pixels() };
        }
        if vt & VT_ARRAY == 0 || vt & VT_BYREF != 0 {
            return Err(bad());
        }
        // SAFETY: bij VT_ARRAY is `parray` het actieve veld.
        let psa = unsafe { self.0.Anonymous.Anonymous.Anonymous.parray };
        let dims = array_dims(psa)?;
        let (w, h, planes) = match dims.as_slice() {
            [w, h] => (*w, *h, 1),
            [w, h, p] => (*w, *h, *p),
            _ => return Err(bad()),
        };
        let n = w * h * planes;
        if w == 0 || h == 0 || !(1..=4).contains(&planes) {
            return Err(bad());
        }
        let elem = vt & VT_TYPEMASK;
        let lock = ArrayLock::new(psa)?;
        let data = match elem {
            VT_I4 | VT_INT => from_safearray(w, h, planes, {
                let s = lock.slice::<i32>(n)?;
                move |i| clamp16(s[i] as i64)
            }),
            VT_UI2 => from_safearray(w, h, planes, {
                let s = lock.slice::<u16>(n)?;
                move |i| s[i]
            }),
            VT_I2 => from_safearray(w, h, planes, {
                let s = lock.slice::<i16>(n)?;
                move |i| clamp16(s[i] as i64)
            }),
            VT_UI4 | VT_UINT => from_safearray(w, h, planes, {
                let s = lock.slice::<u32>(n)?;
                move |i| clamp16(s[i] as i64)
            }),
            VT_UI1 => from_safearray(w, h, planes, {
                let s = lock.slice::<u8>(n)?;
                move |i| s[i] as u16
            }),
            VT_R4 => from_safearray(w, h, planes, {
                let s = lock.slice::<f32>(n)?;
                move |i| clamp16f(s[i] as f64)
            }),
            VT_R8 => from_safearray(w, h, planes, {
                let s = lock.slice::<f64>(n)?;
                move |i| clamp16f(s[i])
            }),
            VT_VARIANT => {
                // Langzaam pad: één VARIANT per pixel.
                let s = lock.slice::<Variant>(n)?;
                let flat: Vec<u16> = s
                    .iter()
                    .map(|v| {
                        v.to_value()
                            .and_then(|x| x.float("ImageArray"))
                            .map(clamp16f)
                    })
                    .collect::<Result<_>>()?;
                from_safearray(w, h, planes, |i| flat[i])
            }
            _ => return Err(bad()),
        };
        drop(lock);
        Ok((w, h, planes, data))
    }
}

fn unsupported(vt: u16) -> DeviceError {
    DeviceError::Invalid(tr!(
        "De ASCOM-driver geeft een waarde van een onbekend type ({vt})",
        vt = format!("0x{vt:04X}")
    ))
}

// ───────────────────────────── SAFEARRAY ─────────────────────────────

/// Afmetingen per dimensie, de eerste (snelst lopende) eerst.
fn array_dims(psa: *mut SAFEARRAY) -> Result<Vec<usize>> {
    if psa.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: `psa` is een geldige SAFEARRAY (van een VARIANT die wij vasthouden);
    // de functies lezen alleen.
    unsafe {
        let n = SafeArrayGetDim(psa);
        let mut out = Vec::with_capacity(n as usize);
        for d in 1..=n {
            let (mut lo, mut hi) = (0i32, 0i32);
            if SafeArrayGetLBound(psa, d, &mut lo) < 0 || SafeArrayGetUBound(psa, d, &mut hi) < 0 {
                return Err(unsupported(VT_ARRAY));
            }
            out.push((hi as i64 - lo as i64 + 1).max(0) as usize);
        }
        Ok(out)
    }
}

/// Een vergrendelde SAFEARRAY: de data blijft op zijn plek tot `drop`.
struct ArrayLock {
    psa: *mut SAFEARRAY,
    data: *const c_void,
}

impl ArrayLock {
    fn new(psa: *mut SAFEARRAY) -> Result<ArrayLock> {
        let mut data: *mut c_void = null_mut();
        // SAFETY: `psa` is niet NULL (zie de aanroepers) en geldig; bij succes moet er precies
        // één SafeArrayUnaccessData volgen, dat doet `drop`.
        let hr = unsafe { SafeArrayAccessData(psa, &mut data) };
        if hr < 0 || data.is_null() {
            return Err(unsupported(VT_ARRAY));
        }
        Ok(ArrayLock { psa, data })
    }

    /// De eerste `n` elementen als `T`, na controle van de elementgrootte.
    fn slice<T>(&self, n: usize) -> Result<&[T]> {
        // SAFETY: `psa` is geldig zolang deze lock bestaat.
        let size = unsafe { SafeArrayGetElemsize(self.psa) } as usize;
        if size != std::mem::size_of::<T>() || !(self.data as *const T).is_aligned() {
            return Err(unsupported(VT_ARRAY));
        }
        // SAFETY: de array is vergrendeld, heeft (volgens array_dims) minstens `n` elementen van
        // precies `size_of::<T>()` bytes, en is goed uitgelijnd. Het slice leeft niet langer
        // dan de lock (`&self`). We lezen alleen; niets wordt vrijgegeven via dit slice.
        Ok(unsafe { std::slice::from_raw_parts(self.data as *const T, n) })
    }
}

impl Drop for ArrayLock {
    fn drop(&mut self) {
        // SAFETY: hoort bij de geslaagde SafeArrayAccessData in `new`.
        unsafe { SafeArrayUnaccessData(self.psa) };
    }
}

/// Een (meestal 1-D) array als lijst, in geheugenvolgorde.
fn array_values(psa: *mut SAFEARRAY, elem: u16) -> Result<Vec<Value>> {
    if psa.is_null() {
        return Ok(Vec::new());
    }
    let n: usize = array_dims(psa)?.iter().product();
    if n == 0 {
        return Ok(Vec::new());
    }
    let lock = ArrayLock::new(psa)?;
    let ints = |v: Vec<i64>| v.into_iter().map(Value::Int).collect::<Vec<_>>();
    Ok(match elem {
        VT_I2 => ints(lock.slice::<i16>(n)?.iter().map(|x| *x as i64).collect()),
        VT_UI2 => ints(lock.slice::<u16>(n)?.iter().map(|x| *x as i64).collect()),
        VT_I4 | VT_INT => ints(lock.slice::<i32>(n)?.iter().map(|x| *x as i64).collect()),
        VT_UI4 | VT_UINT => ints(lock.slice::<u32>(n)?.iter().map(|x| *x as i64).collect()),
        VT_I1 => ints(lock.slice::<i8>(n)?.iter().map(|x| *x as i64).collect()),
        VT_UI1 => ints(lock.slice::<u8>(n)?.iter().map(|x| *x as i64).collect()),
        VT_I8 => ints(lock.slice::<i64>(n)?.to_vec()),
        VT_R4 => lock
            .slice::<f32>(n)?
            .iter()
            .map(|x| Value::Float(*x as f64))
            .collect(),
        VT_R8 => lock
            .slice::<f64>(n)?
            .iter()
            .map(|x| Value::Float(*x))
            .collect(),
        VT_DATE => lock
            .slice::<f64>(n)?
            .iter()
            .map(|x| Value::Date(*x))
            .collect(),
        VT_BOOL => lock
            .slice::<i16>(n)?
            .iter()
            .map(|x| Value::Bool(*x != 0))
            .collect(),
        VT_BSTR => lock
            .slice::<BSTR>(n)?
            .iter()
            // SAFETY: elk element van een BSTR-array is NULL of een geldige BSTR die van de
            // array blijft; we kopiëren alleen de tekst.
            .map(|b| Value::Str(unsafe { bstr_text(*b) }))
            .collect(),
        VT_VARIANT => lock
            .slice::<Variant>(n)?
            .iter()
            .map(|v| v.to_value())
            .collect::<Result<_>>()?,
        _ => return Err(unsupported(VT_ARRAY | elem)),
    })
}

// ───────────────────────────── EXCEPINFO ─────────────────────────────

struct ExcepInfo(EXCEPINFO);

impl ExcepInfo {
    fn new() -> ExcepInfo {
        ExcepInfo(EXCEPINFO::default())
    }

    /// (foutcode, omschrijving) na DISP_E_EXCEPTION.
    fn read(&mut self) -> (i32, String) {
        if let Some(fill) = self.0.pfnDeferredFillIn {
            // SAFETY: de driver vraagt ons via deze functie de rest van EXCEPINFO in te vullen.
            unsafe { fill(&mut self.0) };
            self.0.pfnDeferredFillIn = None;
        }
        let code = if self.0.scode != 0 {
            self.0.scode
        } else if self.0.wCode != 0 {
            self.0.wCode as i32
        } else {
            DISP_E_EXCEPTION
        };
        // SAFETY: NULL of een BSTR die de driver ons gaf; hij blijft tot `drop` van ons.
        let desc = unsafe { bstr_text(self.0.bstrDescription) };
        (code, desc)
    }
}

impl Drop for ExcepInfo {
    fn drop(&mut self) {
        // SAFETY: de BSTR's in EXCEPINFO zijn na Invoke van de aanroeper (of NULL).
        unsafe {
            SysFreeString(self.0.bstrSource);
            SysFreeString(self.0.bstrDescription);
            SysFreeString(self.0.bstrHelpFile);
        }
    }
}

// ───────────────────────────── Object ─────────────────────────────

/// Een COM-object via `IDispatch`. Alleen te gebruiken op de thread die het maakte.
pub(super) struct Object {
    disp: Unknown,
    /// Naam (kleine letters) → DISPID; `None` als de driver de naam niet kent.
    ids: RefCell<HashMap<String, Option<i32>>>,
}

impl Object {
    fn from_unknown(disp: Unknown) -> Object {
        Object {
            disp,
            ids: RefCell::new(HashMap::new()),
        }
    }

    /// Maak het object bij deze ProgID (in dit proces of als los programma).
    pub(super) fn create(progid: &str) -> Result<Object> {
        let w = wide(progid);
        let mut clsid = IID_NULL;
        // SAFETY: `w` is een NUL-afgesloten tekst, `clsid` een geldige GUID om in te schrijven.
        let hr = unsafe { CLSIDFromProgID(w.as_ptr(), &mut clsid) };
        if hr < 0 {
            return Err(create_error(progid, hr));
        }
        let mut p: *mut c_void = null_mut();
        // SAFETY: geldige CLSID en IID; bij succes staat in `p` een IDispatch met één referentie
        // voor ons (overgenomen door `owned`).
        let hr = unsafe {
            CoCreateInstance(
                &clsid,
                null_mut(),
                CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
                &IID_IDISPATCH,
                &mut p,
            )
        };
        if hr < 0 {
            return Err(create_error(progid, hr));
        }
        // SAFETY: zie hierboven.
        unsafe { Unknown::owned(p) }
            .map(Object::from_unknown)
            .ok_or_else(|| create_error(progid, hr))
    }

    fn dispid(&self, name: &str) -> Result<i32> {
        let key = name.to_ascii_lowercase();
        if let Some(found) = self.ids.borrow().get(&key) {
            return found.ok_or_else(|| map_hresult(0x8002_0006_u32 as i32, "", name));
        }
        let w = wide(name);
        let names: [PCWSTR; 1] = [w.as_ptr()];
        let mut id = 0i32;
        // SAFETY: `disp` is een IDispatch; één naam (NUL-afgesloten, leeft tot na de aanroep)
        // en één plek voor het DISPID.
        let hr = unsafe {
            (self.disp.vtbl::<IDispatchVtbl>().get_ids_of_names)(
                self.disp.ptr(),
                &IID_NULL,
                names.as_ptr(),
                1,
                LOCALE_USER_DEFAULT,
                &mut id,
            )
        };
        if hr < 0 {
            let e = map_hresult(hr, "", name);
            if matches!(e, DeviceError::NotSupported(_)) {
                self.ids.borrow_mut().insert(key, None);
            }
            return Err(e);
        }
        self.ids.borrow_mut().insert(key, Some(id));
        Ok(id)
    }

    /// `IDispatch::Invoke`. `args` in de gewone volgorde; `put` is de nieuwe waarde bij
    /// DISPATCH_PROPERTYPUT.
    fn invoke(
        &self,
        id: i32,
        name: &str,
        flags: u16,
        args: &[Value],
        put: Option<&Value>,
    ) -> Result<Variant> {
        // DISPPARAMS wil de argumenten van achter naar voren; een benoemd argument (de nieuwe
        // waarde, DISPID_PROPERTYPUT) staat vooraan.
        let mut vargs: Vec<Variant> = Vec::with_capacity(args.len() + 1);
        if let Some(v) = put {
            vargs.push(Variant::from_value(v)?);
        }
        for a in args.iter().rev() {
            vargs.push(Variant::from_value(a)?);
        }
        let mut named = DISPID_PROPERTYPUT;
        let mut params = DISPPARAMS {
            rgvarg: if vargs.is_empty() {
                null_mut()
            } else {
                // Variant is repr(transparent) over VARIANT.
                vargs.as_mut_ptr() as *mut VARIANT
            },
            rgdispidNamedArgs: if put.is_some() {
                &mut named
            } else {
                null_mut()
            },
            cArgs: vargs.len() as u32,
            cNamedArgs: put.is_some() as u32,
        };
        let mut result = Variant::empty();
        let mut excep = ExcepInfo::new();
        let mut arg_err = 0u32;
        // SAFETY: `disp` is een IDispatch. Alle pointers wijzen naar lokale waarden die de
        // aanroep overleven. De argumenten blijven van ons (opgeruimd met `vargs`); het
        // resultaat en de BSTR's in EXCEPINFO worden van ons (opgeruimd door `result` en
        // `excep`). Bij een property put vragen we geen resultaat.
        let hr = unsafe {
            (self.disp.vtbl::<IDispatchVtbl>().invoke)(
                self.disp.ptr(),
                id,
                &IID_NULL,
                LOCALE_USER_DEFAULT,
                flags,
                &mut params,
                if put.is_some() {
                    null_mut()
                } else {
                    &mut result.0
                },
                &mut excep.0,
                &mut arg_err,
            )
        };
        drop(vargs);
        if hr < 0 {
            return Err(if hr == DISP_E_EXCEPTION {
                let (code, desc) = excep.read();
                map_hresult(code, &desc, name)
            } else {
                map_hresult(hr, "", name)
            });
        }
        Ok(result)
    }

    fn get_raw(&self, name: &str, args: &[Value]) -> Result<Variant> {
        let id = self.dispid(name)?;
        self.invoke(id, name, DISPATCH_PROPERTYGET, args, None)
    }

    /// Eigenschap met index zetten (`Item(sleutel) = waarde`).
    pub(super) fn put_with(&self, name: &str, args: &[Value], value: &Value) -> Result<()> {
        let id = self.dispid(name)?;
        self.invoke(id, name, DISPATCH_PROPERTYPUT, args, Some(value))
            .map(|_| ())
    }

    /// Doorloop de verzameling via `_NewEnum` en `IEnumVARIANT`.
    fn enumerate(&self) -> Result<Vec<Value>> {
        let v = self.invoke(
            DISPID_NEWENUM,
            "_NewEnum",
            DISPATCH_METHOD | DISPATCH_PROPERTYGET,
            &[],
            None,
        )?;
        let en = v
            .interface()
            .and_then(|u| u.query(&IID_IENUMVARIANT))
            .ok_or_else(|| map_hresult(0x8000_4001_u32 as i32, "", "_NewEnum"))?;
        let mut out = Vec::new();
        loop {
            let mut item = Variant::empty();
            let mut fetched = 0u32;
            // SAFETY: `en` is een IEnumVARIANT; we vragen één element in een lege VARIANT die
            // daarna van ons is (opgeruimd door `item`).
            let hr = unsafe {
                (en.vtbl::<IEnumVariantVtbl>().next)(en.ptr(), 1, &mut item.0, &mut fetched)
            };
            if hr < 0 {
                return Err(map_hresult(hr, "", "_NewEnum"));
            }
            if fetched == 0 {
                break;
            }
            out.push(item.to_value()?);
            if hr == S_FALSE || out.len() >= MAX_ITEMS {
                break;
            }
        }
        Ok(out)
    }

    /// Terugval: `Count` en `Item(i)`, eerst vanaf 1 (ASCOM-verzamelingen), anders vanaf 0
    /// (.NET-lijsten).
    fn by_index(&self) -> Result<Vec<Value>> {
        let count = self
            .get("Count", &[])?
            .int("Count")?
            .clamp(0, MAX_ITEMS as i64);
        let read = |range: std::ops::Range<i64>| -> Result<Vec<Value>> {
            range.map(|i| self.get("Item", &[Value::Int(i)])).collect()
        };
        read(1..count + 1).or_else(|_| read(0..count))
    }
}

impl Dispatch for Object {
    fn get(&self, name: &str, args: &[Value]) -> Result<Value> {
        self.get_raw(name, args)?.to_value()
    }

    fn put(&self, name: &str, value: &Value) -> Result<()> {
        self.put_with(name, &[], value)
    }

    fn call(&self, name: &str, args: &[Value]) -> Result<Value> {
        let id = self.dispid(name)?;
        self.invoke(id, name, DISPATCH_METHOD | DISPATCH_PROPERTYGET, args, None)?
            .to_value()
    }

    fn items(&self) -> Result<Vec<Value>> {
        match self.enumerate() {
            Ok(v) => Ok(v),
            Err(e @ (DeviceError::Io(_) | DeviceError::Timeout(_))) => Err(e),
            Err(_) => self.by_index(),
        }
    }

    fn image(&self, name: &str) -> Result<Pixels> {
        self.get_raw(name, &[])?.to_pixels()
    }
}

// ───────────────────────────── Register ─────────────────────────────

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: een sleutel die RegOpenKeyExW voor ons opende.
        unsafe { RegCloseKey(self.0) };
    }
}

fn open_key(path: &str, view: u32) -> Option<Key> {
    let w = wide(path);
    let mut h: HKEY = null_mut();
    // SAFETY: NUL-afgesloten pad, geldige plek voor de handle; bij succes sluit `Key` hem.
    let r = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, w.as_ptr(), 0, KEY_READ | view, &mut h) };
    (r == ERROR_SUCCESS && !h.is_null()).then_some(Key(h))
}

fn subkeys(k: &Key) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..10_000u32 {
        let mut buf = [0u16; 256];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` biedt `len` tekens; de overige pointers mogen NULL zijn.
        let r = unsafe {
            RegEnumKeyExW(
                k.0,
                i,
                buf.as_mut_ptr(),
                &mut len,
                null(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if r != ERROR_SUCCESS {
            break;
        }
        out.push(String::from_utf16_lossy(
            &buf[..(len as usize).min(buf.len())],
        ));
    }
    out
}

/// Tekstwaarde `value` (`None`: de standaardwaarde) van `sub` onder `k`.
fn string_value(k: &Key, sub: &str, value: Option<&str>) -> Option<String> {
    let sub_w = wide(sub);
    let value_w = value.map(wide);
    let value_p = value_w.as_ref().map_or(null(), |v| v.as_ptr());
    let mut size = 0u32;
    // SAFETY: eerst alleen de grootte vragen (geen buffer); teksten zijn NUL-afgesloten.
    let r = unsafe {
        RegGetValueW(
            k.0,
            sub_w.as_ptr(),
            value_p,
            RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &mut size,
        )
    };
    if r != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut buf = vec![0u16; size as usize / 2 + 1];
    let mut bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` biedt `bytes` bytes.
    let r = unsafe {
        RegGetValueW(
            k.0,
            sub_w.as_ptr(),
            value_p,
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut bytes,
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim().to_string())
}

/// Drivers in `HKLM\SOFTWARE\ASCOM\<soort> Drivers`, in de 32- en de 64-bitsweergave.
pub(super) fn registered_drivers(kind: &str) -> Vec<AscomDriverEntry> {
    let path = format!("SOFTWARE\\ASCOM\\{kind} Drivers");
    let mut out = Vec::new();
    for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        let Some(k) = open_key(&path, view) else {
            continue;
        };
        for progid in subkeys(&k) {
            let name = string_value(&k, &progid, None).unwrap_or_default();
            out.push(AscomDriverEntry { progid, name });
        }
    }
    out
}

/// `Platform Version` uit `HKLM\SOFTWARE\ASCOM\Platform`.
pub(super) fn platform_version() -> Option<String> {
    for view in [KEY_WOW64_32KEY, KEY_WOW64_64KEY] {
        if let Some(k) = open_key("SOFTWARE\\ASCOM", view) {
            if let Some(v) = string_value(&k, "Platform", Some("Platform Version")) {
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

// ───────────────────────────── Voor de tests ─────────────────────────────

/// Bouw een SAFEARRAY van `elem` (VT_I4, VT_R8 of VT_VARIANT) met deze afmetingen (eerste index
/// eerst) en ondergrens `lbound`, gevuld via `SafeArrayPutElement` met `value(indexen)`, zoals
/// een driver dat doet.
#[cfg(test)]
pub(super) fn test_array(
    elem: u16,
    dims: &[usize],
    lbound: i32,
    value: impl Fn(&[usize]) -> f64,
) -> Variant {
    use windows_sys::Win32::System::Com::SAFEARRAYBOUND;
    use windows_sys::Win32::System::Ole::{SafeArrayCreate, SafeArrayPutElement};
    let bounds: Vec<SAFEARRAYBOUND> = dims
        .iter()
        .map(|d| SAFEARRAYBOUND {
            cElements: *d as u32,
            lLbound: lbound,
        })
        .collect();
    // SAFETY: `bounds` heeft `dims.len()` geldige grenzen; de nieuwe array is van ons tot hij
    // hieronder in de VARIANT gaat.
    let psa = unsafe { SafeArrayCreate(elem, dims.len() as u32, bounds.as_ptr()) };
    assert!(!psa.is_null());
    let total: usize = dims.iter().product();
    for flat in 0..total {
        // Indexen met de eerste dimensie het snelst.
        let mut rest = flat;
        let idx: Vec<usize> = dims
            .iter()
            .map(|d| {
                let i = rest % d;
                rest /= d;
                i
            })
            .collect();
        let raw: Vec<i32> = idx.iter().map(|i| *i as i32 + lbound).collect();
        let v = value(&idx);
        // SAFETY: `raw` heeft één index per dimensie; `pv` wijst naar een waarde van het
        // elementtype, die SafeArrayPutElement kopieert.
        let hr = unsafe {
            match elem {
                VT_I4 => {
                    let x = v as i32;
                    SafeArrayPutElement(psa, raw.as_ptr(), &x as *const i32 as *const c_void)
                }
                VT_R8 => SafeArrayPutElement(psa, raw.as_ptr(), &v as *const f64 as *const c_void),
                _ => {
                    let x = Variant::from_value(&Value::Int(v as i64)).unwrap();
                    SafeArrayPutElement(psa, raw.as_ptr(), &x.0 as *const VARIANT as *const c_void)
                }
            }
        };
        assert!(hr >= 0, "SafeArrayPutElement {hr:X}");
    }
    // Vanaf hier bezit de VARIANT de array (VariantClear vernietigt hem).
    Variant::with(VT_ARRAY | elem, |x| {
        x.Anonymous.Anonymous.Anonymous.parray = psa
    })
}
