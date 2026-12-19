//! Tests van de WPD-laag op Windows, zonder camera: de COM-objecten bestaan, opdrachten en
//! clientinformatie worden opgebouwd en teruggelezen (fout GUID, verkeerde pid of verkeerd
//! varianttype vallen hier op), resultaten worden goed uitgelezen, en zoeken, openen en
//! loslaten blijven binnen hun tijd.
//!
//! Ontbreekt WPD op deze Windows-installatie (sommige serverversies), dan melden de tests dat
//! en slaan ze zichzelf over.

use super::com::*;
use super::*;
use std::time::Instant;
use windows::core::GUID;
use windows::Win32::Devices::PortableDevices::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Variant::{
    VT_CLSID, VT_LPWSTR, VT_UI1, VT_UI4, VT_UI8, VT_UNKNOWN, VT_VECTOR,
};

/// COM in het MTA, en WPD aanwezig. `None`: WPD ontbreekt, test overslaan.
fn wpd() -> Option<Apartment> {
    let a = Apartment::enter().expect("COM start niet");
    match Values::new() {
        Ok(_) => Some(a),
        Err(DeviceError::NotSupported(m)) => {
            eprintln!("Windows Portable Devices ontbreekt hier; test overgeslagen ({m})");
            None
        }
        Err(e) => panic!("PortableDeviceValues: {e:?}"),
    }
}

const CATEGORY: GUID = GUID::from_u128(0x4d545058_1a2e_4106_a357_771e0819fc56);

fn key(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY {
        fmtid: CATEGORY,
        pid,
    }
}

#[test]
fn constants_match_the_sdk_headers() {
    // Waarden uit WpdMtpExtensions.h en PortableDevice.h (Windows SDK 10.0.16299).
    assert_eq!(WPD_CATEGORY_MTP_EXT_VENDOR_OPERATIONS, CATEGORY);
    let commands = [
        (WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITHOUT_DATA_PHASE, 12),
        (WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ, 13),
        (WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_WRITE, 14),
        (WPD_COMMAND_MTP_EXT_READ_DATA, 15),
        (WPD_COMMAND_MTP_EXT_WRITE_DATA, 16),
        (WPD_COMMAND_MTP_EXT_END_DATA_TRANSFER, 17),
    ];
    for (k, pid) in commands {
        assert_eq!(k, key(pid));
    }
    let props = [
        (WPD_PROPERTY_MTP_EXT_OPERATION_CODE, 1001),
        (WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS, 1002),
        (WPD_PROPERTY_MTP_EXT_RESPONSE_CODE, 1003),
        (WPD_PROPERTY_MTP_EXT_RESPONSE_PARAMS, 1004),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, 1006),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE, 1007),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ, 1008),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ, 1009),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_WRITE, 1010),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_WRITTEN, 1011),
        (WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, 1012),
        (WPD_PROPERTY_MTP_EXT_OPTIMAL_TRANSFER_BUFFER_SIZE, 1013),
    ];
    for (k, pid) in props {
        assert_eq!(k, key(pid));
    }
    let common = GUID::from_u128(0xf0422a9c_5dc8_4440_b5bd_5df28835658a);
    assert_eq!(
        WPD_PROPERTY_COMMON_COMMAND_CATEGORY,
        PROPERTYKEY {
            fmtid: common,
            pid: 1001
        }
    );
    assert_eq!(
        WPD_PROPERTY_COMMON_COMMAND_ID,
        PROPERTYKEY {
            fmtid: common,
            pid: 1002
        }
    );
    assert_eq!(
        WPD_PROPERTY_COMMON_HRESULT,
        PROPERTYKEY {
            fmtid: common,
            pid: 1003
        }
    );
    let client = GUID::from_u128(0x204d9f0c_2292_4080_9f42_40664e70f859);
    for (k, pid) in [
        (WPD_CLIENT_NAME, 2),
        (WPD_CLIENT_MAJOR_VERSION, 3),
        (WPD_CLIENT_MINOR_VERSION, 4),
        (WPD_CLIENT_REVISION, 5),
        (WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE, 8),
        (WPD_CLIENT_DESIRED_ACCESS, 9),
    ] {
        assert_eq!(k, PROPERTYKEY { fmtid: client, pid });
    }
    // CLSID's uit PortableDeviceApi.h / PortableDeviceTypes.h.
    assert_eq!(
        PortableDevice,
        GUID::from_u128(0x728a21c5_3d9e_48d7_9810_864848f0f404)
    );
    assert_eq!(
        PortableDeviceFTM,
        GUID::from_u128(0xf7c0039a_4762_488a_b4b3_760ef9a1ba9b)
    );
    assert_eq!(
        PortableDeviceManager,
        GUID::from_u128(0x0af10cec_2ecd_4b92_9581_34f6ae0637f3)
    );
    assert_eq!(
        PortableDeviceValues,
        GUID::from_u128(0x0c15d503_d017_47ce_9016_7b3f978721cc)
    );
    assert_eq!(
        PortableDevicePropVariantCollection,
        GUID::from_u128(0x08a99e2f_6d6d_4b80_af5a_baf2bcbe4cb9)
    );
    // Eigen constanten tegen windows-sys.
    use windows_sys::Win32::Foundation as F;
    assert_eq!(GENERIC_READ_WRITE, F::GENERIC_READ | F::GENERIC_WRITE);
    use win32_codes::*;
    let pairs = [
        (ERROR_FILE_NOT_FOUND, F::ERROR_FILE_NOT_FOUND),
        (ERROR_PATH_NOT_FOUND, F::ERROR_PATH_NOT_FOUND),
        (ERROR_INVALID_HANDLE, F::ERROR_INVALID_HANDLE),
        (ERROR_NOT_READY, F::ERROR_NOT_READY),
        (ERROR_GEN_FAILURE, F::ERROR_GEN_FAILURE),
        (ERROR_SHARING_VIOLATION, F::ERROR_SHARING_VIOLATION),
        (ERROR_NOT_SUPPORTED, F::ERROR_NOT_SUPPORTED),
        (ERROR_DEV_NOT_EXIST, F::ERROR_DEV_NOT_EXIST),
        (ERROR_SEM_TIMEOUT, F::ERROR_SEM_TIMEOUT),
        (ERROR_INVALID_NAME, F::ERROR_INVALID_NAME),
        (ERROR_BUSY, F::ERROR_BUSY),
        (WAIT_TIMEOUT, F::WAIT_TIMEOUT),
        (ERROR_NO_SUCH_DEVICE, F::ERROR_NO_SUCH_DEVICE),
        (ERROR_OPERATION_ABORTED, F::ERROR_OPERATION_ABORTED),
        (ERROR_DEVICE_NOT_CONNECTED, F::ERROR_DEVICE_NOT_CONNECTED),
        (ERROR_NOT_FOUND, F::ERROR_NOT_FOUND),
        (ERROR_CANCELLED, F::ERROR_CANCELLED),
        (ERROR_TIMEOUT, F::ERROR_TIMEOUT),
        (ERROR_DEVICE_REMOVED, F::ERROR_DEVICE_REMOVED),
    ];
    for (ours, sdk) in pairs {
        assert_eq!(ours, sdk);
    }
    assert!(matches!(
        map_hresult(F::E_ACCESSDENIED, "x"),
        DeviceError::Io(_)
    ));
    assert!(matches!(
        map_hresult(F::E_NOTIMPL, "x"),
        DeviceError::NotSupported(_)
    ));
    assert!(matches!(
        map_hresult(F::E_INVALIDARG, "x"),
        DeviceError::Invalid(_)
    ));
    assert!(matches!(
        map_hresult(windows_sys::Win32::Foundation::REGDB_E_CLASSNOTREG, "x"),
        DeviceError::NotSupported(_)
    ));
}

#[test]
fn com_objects_can_be_created() {
    let Some(_a) = wpd() else { return };
    Values::new().unwrap();
    new_collection().unwrap();
    create::<IPortableDeviceManager>(&PortableDeviceManager, "PortableDeviceManager").unwrap();
    create::<IPortableDevice>(&PortableDeviceFTM, "PortableDeviceFTM").unwrap();
    create::<IPortableDevice>(&PortableDevice, "PortableDevice").unwrap();
    create_device().unwrap();
}

#[test]
fn client_info_reads_back() {
    let Some(_a) = wpd() else { return };
    let v = client_info().unwrap();
    let name = v.get_wide(&WPD_CLIENT_NAME).unwrap();
    assert_eq!(
        String::from_utf16_lossy(&name[..name.len() - 1]),
        "Nightgazer"
    );
    assert_eq!(v.get(&WPD_CLIENT_NAME).unwrap().vt(), VT_LPWSTR);
    for k in [
        WPD_CLIENT_MAJOR_VERSION,
        WPD_CLIENT_MINOR_VERSION,
        WPD_CLIENT_REVISION,
        WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE,
        WPD_CLIENT_DESIRED_ACCESS,
    ] {
        assert_eq!(v.get(&k).unwrap().vt(), VT_UI4);
    }
    let major: u32 = env!("CARGO_PKG_VERSION")
        .split('.')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(v.get_u32(&WPD_CLIENT_MAJOR_VERSION), Some(major));
    assert_eq!(
        v.get_u32(&WPD_CLIENT_SECURITY_QUALITY_OF_SERVICE),
        Some(0x0002_0000)
    );
    assert_eq!(v.get_u32(&WPD_CLIENT_DESIRED_ACCESS), Some(0xC000_0000));
}

#[test]
fn operation_params_read_back() {
    let Some(_a) = wpd() else { return };
    for cmd in [
        WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITHOUT_DATA_PHASE,
        WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_READ,
        WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_WRITE,
    ] {
        for params in [&[][..], &[1, 0xFFFF_FFFF, 0, 7, 0x8000_0000][..]] {
            let v = operation_params(&cmd, 0x9116, params).unwrap();
            assert_eq!(
                v.get_guid(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY),
                Some(CATEGORY)
            );
            assert_eq!(
                v.get(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY).unwrap().vt(),
                VT_CLSID
            );
            assert_eq!(v.get_u32(&WPD_PROPERTY_COMMON_COMMAND_ID), Some(cmd.pid));
            assert_eq!(v.get(&WPD_PROPERTY_COMMON_COMMAND_ID).unwrap().vt(), VT_UI4);
            assert_eq!(
                v.get(&WPD_PROPERTY_MTP_EXT_OPERATION_CODE).unwrap().vt(),
                VT_UI4
            );
            assert_eq!(
                v.get_u32(&WPD_PROPERTY_MTP_EXT_OPERATION_CODE),
                Some(0x9116)
            );
            assert_eq!(
                v.get(&WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS).unwrap().vt(),
                VT_UNKNOWN
            );
            assert_eq!(
                v.get_u32_list(&WPD_PROPERTY_MTP_EXT_OPERATION_PARAMS),
                Some(params.to_vec())
            );
        }
    }
    let v = operation_params(
        &WPD_COMMAND_MTP_EXT_EXECUTE_COMMAND_WITH_DATA_TO_WRITE,
        0x9110,
        &[],
    )
    .unwrap();
    v.set_u64(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE, 25_000_000)
        .unwrap();
    assert_eq!(
        v.get(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE)
            .unwrap()
            .vt(),
        VT_UI8
    );
    assert_eq!(
        v.get_u64(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE),
        Some(25_000_000)
    );
}

#[test]
fn transfer_params_read_back() {
    let Some(_a) = wpd() else { return };
    let context: Vec<u16> = "{1234-context}".encode_utf16().chain([0]).collect();
    let zeros = vec![0u8; 4096];
    let v = read_params(&context, 1000, &zeros).unwrap();
    assert_eq!(v.get_u32(&WPD_PROPERTY_COMMON_COMMAND_ID), Some(15));
    assert_eq!(
        v.get_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT),
        Some(context.clone())
    );
    assert_eq!(
        v.get(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT).unwrap().vt(),
        VT_LPWSTR
    );
    assert_eq!(
        v.get(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ)
            .unwrap()
            .vt(),
        VT_UI4
    );
    assert_eq!(
        v.get_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_READ),
        Some(1000)
    );
    assert_eq!(
        v.get(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA).unwrap().vt(),
        VT_VECTOR | VT_UI1
    );
    let mut out = Vec::new();
    assert_eq!(
        v.append_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, usize::MAX, &mut out)
            .unwrap(),
        1000
    );
    assert_eq!(out, vec![0u8; 1000]);

    let block: Vec<u8> = (0..=255).collect();
    for ctx in [Some(context.as_slice()), None] {
        let v = write_params(ctx, &block).unwrap();
        assert_eq!(v.get_u32(&WPD_PROPERTY_COMMON_COMMAND_ID), Some(16));
        assert_eq!(
            v.get_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT)
                .as_deref(),
            ctx
        );
        assert_eq!(
            v.get(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_WRITE)
                .unwrap()
                .vt(),
            VT_UI4
        );
        assert_eq!(
            v.get_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_TO_WRITE),
            Some(256)
        );
        let mut out = vec![9u8];
        // Hooguit `max` bytes, achter wat er al stond.
        assert_eq!(
            v.append_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, 100, &mut out)
                .unwrap(),
            100
        );
        assert_eq!(out[0], 9);
        assert_eq!(&out[1..], &block[..100]);
        let v = end_params(ctx).unwrap();
        assert_eq!(v.get_u32(&WPD_PROPERTY_COMMON_COMMAND_ID), Some(17));
        assert_eq!(
            v.get_guid(&WPD_PROPERTY_COMMON_COMMAND_CATEGORY),
            Some(CATEGORY)
        );
    }
    // Lege buffers en teksten zonder NUL weigeren we zelf.
    assert!(write_params(None, &[]).is_err());
    let v = Values::new().unwrap();
    assert!(v.set_wide(&WPD_CLIENT_NAME, &[65, 66]).is_err());
}

/// Zet een fout-HRESULT in een values-object, zoals de driver dat in de resultaten doet.
fn set_error(v: &Values, hr: i32) {
    // SAFETY: geldige interface en sleutel; een HRESULT gaat per waarde mee.
    unsafe {
        v.0.SetErrorValue(&WPD_PROPERTY_COMMON_HRESULT, windows::core::HRESULT(hr))
    }
    .unwrap();
}

#[test]
fn results_are_parsed() {
    nachtwacht_i18n::set_lang(nachtwacht_i18n::Lang::Nl);
    let Some(_a) = wpd() else { return };
    // Antwoord met code en parameters.
    let r = Values::new().unwrap();
    r.set_u32(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE, 0x2001)
        .unwrap();
    let c = new_collection().unwrap();
    for p in [5, 0xFFFF_FFFF] {
        collection_add_u32(&c, p).unwrap();
    }
    r.set_collection(&WPD_PROPERTY_MTP_EXT_RESPONSE_PARAMS, &c)
        .unwrap();
    let resp = parse_response(&r, "0x1001").unwrap();
    assert_eq!(
        (resp.code, resp.params, resp.data),
        (0x2001, vec![5, 0xFFFF_FFFF], vec![])
    );
    // Zonder parameters.
    let r = Values::new().unwrap();
    r.set_u32(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE, 0x2019)
        .unwrap();
    assert_eq!(parse_response(&r, "x").unwrap().params, Vec::<u32>::new());
    // Zonder of met een onmogelijke code.
    assert!(matches!(
        parse_response(&Values::new().unwrap(), "x"),
        Err(DeviceError::Invalid(_))
    ));
    r.set_u32(&WPD_PROPERTY_MTP_EXT_RESPONSE_CODE, 0x1_0000)
        .unwrap();
    assert!(matches!(
        parse_response(&r, "x"),
        Err(DeviceError::Invalid(_))
    ));

    // Tweede foutniveau: de HRESULT in de resultaten.
    let r = Values::new().unwrap();
    check_results(&r, "x").unwrap();
    set_error(&r, 0);
    check_results(&r, "x").unwrap();
    set_error(&r, 0x8007_0005_u32 as i32);
    match check_results(&r, "x") {
        Err(DeviceError::Io(m)) => assert!(m.contains("EOS Utility")),
        other => panic!("{other:?}"),
    }
    set_error(&r, 0x8007_048F_u32 as i32);
    assert!(matches!(
        check_results(&r, "x"),
        Err(DeviceError::NotConnected(_))
    ));

    // Begin van een datafase: UI8 zoals gedocumenteerd, UI4 ook goed, ontbrekend = onbekend.
    let r = Values::new().unwrap();
    let context: Vec<u16> = "ctx".encode_utf16().chain([0]).collect();
    r.set_wide(&WPD_PROPERTY_MTP_EXT_TRANSFER_CONTEXT, &context)
        .unwrap();
    r.set_u64(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE, 25_000_000)
        .unwrap();
    r.set_u32(
        &WPD_PROPERTY_MTP_EXT_OPTIMAL_TRANSFER_BUFFER_SIZE,
        512 << 10,
    )
    .unwrap();
    let t = parse_transfer(&r);
    assert_eq!(t.context.as_deref(), Some(context.as_slice()));
    assert_eq!((t.total, t.chunk), (25_000_000, 512 << 10));
    r.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_TOTAL_DATA_SIZE, 1234)
        .unwrap();
    assert_eq!(parse_transfer(&r).total, 1234);
    let t = parse_transfer(&Values::new().unwrap());
    assert_eq!(
        (t.context, t.total, t.chunk),
        (None, UNKNOWN_SIZE, DEFAULT_CHUNK)
    );

    // Eén READ_DATA-resultaat.
    let r = Values::new().unwrap();
    let data: Vec<u8> = (0..200u8).collect();
    r.set_buffer(&WPD_PROPERTY_MTP_EXT_TRANSFER_DATA, &data)
        .unwrap();
    r.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ, 150)
        .unwrap();
    let mut out = Vec::new();
    assert_eq!(take_read(&r, 1000, &mut out).unwrap(), 150);
    assert_eq!(out, data[..150]);
    // Gevraagd minder dan de driver zegt: nooit meer dan gevraagd.
    let mut out = Vec::new();
    assert_eq!(take_read(&r, 100, &mut out).unwrap(), 100);
    // De driver zegt meer gelezen te hebben dan er in de buffer staat.
    r.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ, 999)
        .unwrap();
    let mut out = Vec::new();
    assert_eq!(take_read(&r, 1000, &mut out).unwrap(), 200);
    // Nul gelezen: de buffer wordt niet opgevraagd.
    let r = Values::new().unwrap();
    r.set_u32(&WPD_PROPERTY_MTP_EXT_TRANSFER_NUM_BYTES_READ, 0)
        .unwrap();
    assert_eq!(take_read(&r, 1000, &mut Vec::new()).unwrap(), 0);
}

#[test]
fn listing_devices_is_quick() {
    let start = Instant::now();
    match com::list_devices() {
        Ok(found) => eprintln!("{} WPD-apparaat/apparaten gevonden", found.len()),
        Err(DeviceError::NotSupported(m)) => eprintln!("WPD ontbreekt hier: {m}"),
        Err(e) => panic!("{e:?}"),
    }
    let found = list();
    for e in &found {
        eprintln!("{e:?}");
    }
    assert!(start.elapsed() < LIST_TIMEOUT * 2 + Duration::from_secs(2));
}

#[test]
fn opening_a_missing_device_fails_cleanly() {
    let id = r"\\?\usb#vid_0000&pid_0000#nightgazer-test#{6ac27878-a6fa-4155-ba85-f98f491d4f33}";
    let mut t = WpdTransport::new(id);
    let start = Instant::now();
    match t.open() {
        Err(e) => {
            eprintln!("openen mislukt zoals verwacht: {e:?}");
            assert!(!t.is_open());
        }
        // Mocht Windows het openen uitstellen, dan moet de eerste opdracht falen.
        Ok(()) => {
            let r = t.transact(0x1001, &[], PtpData::In, Duration::from_secs(5));
            assert!(r.is_err(), "{r:?}");
        }
    }
    assert!(start.elapsed() < OPEN_TIMEOUT + Duration::from_secs(10));
    let start = Instant::now();
    drop(t);
    assert!(start.elapsed() < CLOSE_WAIT + Duration::from_secs(1));
}

#[test]
fn cancel_without_an_operation_is_harmless() {
    let Some(_a) = wpd() else { return };
    let device = create_device().unwrap();
    let c = device_canceller(device);
    let start = Instant::now();
    std::thread::spawn(move || {
        let _a = Apartment::enter().unwrap();
        c.cancel();
        drop(c);
    })
    .join()
    .unwrap();
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[test]
fn drop_without_open_is_quick() {
    let start = Instant::now();
    let mut t = WpdTransport::new("bestaat-niet");
    t.close();
    drop(t);
    assert!(start.elapsed() < Duration::from_millis(100));
}
