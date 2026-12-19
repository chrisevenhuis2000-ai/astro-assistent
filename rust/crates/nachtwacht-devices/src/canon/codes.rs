//! Nummers uit PTP (ISO 15740) en de Canon EOS-uitbreiding.
//!
//! De standaardcodes staan in ISO 15740 / PIMA 15740. De Canon-codes zijn niet door Canon
//! gepubliceerd; het zijn openbaar bekende feiten (gedocumenteerd door het gPhoto-project en
//! anderen). Alleen de getallen zijn overgenomen, geen code. Per groep staat hoe zeker ze zijn;
//! de volledige tabel staat in het verslag bij de driver.

// ───────────────────────────── Standaardopdrachten (ISO 15740) ─────────────────────────────

pub const OC_GET_DEVICE_INFO: u16 = 0x1001;
pub const OC_OPEN_SESSION: u16 = 0x1002;
pub const OC_CLOSE_SESSION: u16 = 0x1003;
pub const OC_GET_STORAGE_IDS: u16 = 0x1004;
pub const OC_GET_OBJECT_INFO: u16 = 0x1008;
pub const OC_GET_OBJECT: u16 = 0x1009;
pub const OC_GET_PARTIAL_OBJECT: u16 = 0x101B;

// ───────────────────────────── Canon EOS-opdrachten ─────────────────────────────
// Nagekeken tegen de openbare lijst van gPhoto (ptp.h).

pub const OC_EOS_GET_OBJECT: u16 = 0x9104;
pub const OC_EOS_GET_PARTIAL_OBJECT: u16 = 0x9107;
pub const OC_EOS_REMOTE_RELEASE: u16 = 0x910F;
pub const OC_EOS_SET_DEVICE_PROP_VALUE_EX: u16 = 0x9110;
pub const OC_EOS_SET_REMOTE_MODE: u16 = 0x9114;
pub const OC_EOS_SET_EVENT_MODE: u16 = 0x9115;
pub const OC_EOS_GET_EVENT: u16 = 0x9116;
pub const OC_EOS_TRANSFER_COMPLETE: u16 = 0x9117;
pub const OC_EOS_PC_HDD_CAPACITY: u16 = 0x911A;
pub const OC_EOS_SET_UI_LOCK: u16 = 0x911B;
pub const OC_EOS_RESET_UI_LOCK: u16 = 0x911C;
pub const OC_EOS_KEEP_DEVICE_ON: u16 = 0x911D;
pub const OC_EOS_BULB_START: u16 = 0x9125;
pub const OC_EOS_BULB_END: u16 = 0x9126;
pub const OC_EOS_RESET_MIRROR_LOCKUP: u16 = 0x9130;
pub const OC_EOS_REMOTE_RELEASE_ON: u16 = 0x9128;
pub const OC_EOS_REMOTE_RELEASE_OFF: u16 = 0x9129;
pub const OC_EOS_GET_VIEWFINDER_DATA: u16 = 0x9153;
pub const OC_EOS_ZOOM: u16 = 0x9158;
pub const OC_EOS_ZOOM_POSITION: u16 = 0x9159;

/// Argument van RemoteReleaseOn/Off: half indrukken (scherpstellen en meten).
pub const RELEASE_HALF: u32 = 1;
/// Helemaal indrukken (ontspannen).
pub const RELEASE_FULL: u32 = 2;
/// Tweede argument van RemoteReleaseOn: 1 = zonder autofocus.
pub const RELEASE_NO_AF: u32 = 1;

/// Eerste argument van GetViewFinderData (uit openbare protocolsporen).
pub const VIEWFINDER_ARG: u32 = 0x0020_0000;

/// PCHDDCapacity: "er is ruimte op de computer" (vrije clusters, clustergrootte, vlag).
pub const PC_HDD_CAPACITY_ARGS: [u32; 3] = [0x0FFF_FFFF, 0x0000_1000, 0x0000_0001];

// ───────────────────────────── Antwoordcodes ─────────────────────────────

pub const RC_OK: u16 = 0x2001;
pub const RC_GENERAL_ERROR: u16 = 0x2002;
pub const RC_SESSION_NOT_OPEN: u16 = 0x2003;
pub const RC_OPERATION_NOT_SUPPORTED: u16 = 0x2005;
pub const RC_PARAMETER_NOT_SUPPORTED: u16 = 0x2006;
pub const RC_INVALID_OBJECT_HANDLE: u16 = 0x2009;
pub const RC_DEVICE_PROP_NOT_SUPPORTED: u16 = 0x200A;
pub const RC_STORE_FULL: u16 = 0x200C;
pub const RC_STORE_NOT_AVAILABLE: u16 = 0x2013;
pub const RC_DEVICE_BUSY: u16 = 0x2019;
pub const RC_INVALID_DEVICE_PROP_FORMAT: u16 = 0x201B;
pub const RC_INVALID_DEVICE_PROP_VALUE: u16 = 0x201C;
pub const RC_INVALID_PARAMETER: u16 = 0x201D;
pub const RC_SESSION_ALREADY_OPEN: u16 = 0x201E;
pub const RC_TRANSACTION_CANCELLED: u16 = 0x201F;
/// Canon: opdracht geweigerd (bv. verkeerde stand, menu open).
pub const RC_EOS_OPERATION_REFUSED: u16 = 0xA005;
/// Canon: batterij te leeg.
pub const RC_EOS_LOW_BATTERY: u16 = 0xA101;
/// Canon: nog niet klaar (zoekerbeeld nog niet beschikbaar).
pub const RC_EOS_NOT_READY: u16 = 0xA102;

// ───────────────────────────── Eigenschappen (Canon EOS) ─────────────────────────────

pub const DP_APERTURE: u32 = 0xD101;
pub const DP_SHUTTER_SPEED: u32 = 0xD102;
pub const DP_ISO: u32 = 0xD103;
pub const DP_AUTO_EXPOSURE_MODE: u32 = 0xD105;
pub const DP_DRIVE_MODE: u32 = 0xD106;
pub const DP_FOCUS_MODE: u32 = 0xD108;
pub const DP_BATTERY_POWER: u32 = 0xD111;
pub const DP_CAMERA_TIME: u32 = 0xD113;
pub const DP_AUTO_POWER_OFF: u32 = 0xD114;
pub const DP_AVAILABLE_SHOTS: u32 = 0xD11B;
pub const DP_CAPTURE_DESTINATION: u32 = 0xD11C;
pub const DP_IMAGE_FORMAT: u32 = 0xD120;
pub const DP_IMAGE_FORMAT_CF: u32 = 0xD121;
pub const DP_IMAGE_FORMAT_SD: u32 = 0xD122;
pub const DP_AE_MODE_DIAL: u32 = 0xD138;
pub const DP_MIRROR_UP_SETTING: u32 = 0xD13A;
pub const DP_UTC_TIME: u32 = 0xD17C;
pub const DP_EVF_OUTPUT_DEVICE: u32 = 0xD1B0;
pub const DP_EVF_MODE: u32 = 0xD1B1;
pub const DP_MIRROR_LOCKUP_STATE: u32 = 0xD1BF;
pub const DP_LENS_NAME: u32 = 0xD1D8;

/// Eigenschappen waarvan de waarde een tekst is.
pub const STRING_PROPS: [u32; 1] = [DP_LENS_NAME];

/// Opslagbestemming "computer" (het werkgeheugen van de camera, dat wij leeghalen).
pub const DEST_HOST: u32 = 4;
/// Gebruikelijke waarde voor "kaart" (de camera noemt de juiste in zijn keuzelijst).
pub const DEST_CARD: u32 = 2;
/// Kaart én computer. Herinnerd, niet nagekeken: alleen gebruikt als de camera hem aanbiedt.
pub const DEST_BOTH: u32 = 6;

/// EVF-uitvoer: bit 0 = scherm achterop, bit 1 = computer.
pub const EVF_OUT_TFT: u32 = 1;
pub const EVF_OUT_PC: u32 = 2;

// ───────────────────────────── Gebeurtenissen (GetEvent-records) ─────────────────────────────

pub const EC_REQUEST_GET_EVENT: u32 = 0xC101;
pub const EC_OBJECT_ADDED: u32 = 0xC181;
pub const EC_OBJECT_REMOVED: u32 = 0xC182;
pub const EC_STORAGE_STATUS_CHANGED: u32 = 0xC184;
pub const EC_REQUEST_OBJECT_TRANSFER: u32 = 0xC186;
pub const EC_PROP_VALUE_CHANGED: u32 = 0xC189;
pub const EC_AVAIL_LIST_CHANGED: u32 = 0xC18A;
pub const EC_CAMERA_STATUS_CHANGED: u32 = 0xC18B;
pub const EC_WILL_SOON_SHUTDOWN: u32 = 0xC18D;
pub const EC_SHUTDOWN_TIMER_UPDATED: u32 = 0xC18E;
pub const EC_BULB_EXPOSURE_TIME: u32 = 0xC194;
pub const EC_OBJECT_ADDED_64: u32 = 0xC1A7;
pub const EC_REQUEST_OBJECT_TRANSFER_64: u32 = 0xC1A9;

// ───────────────────────────── Objectformaten ─────────────────────────────

pub const OFC_EXIF_JPEG: u16 = 0x3801;
/// Canon RAW (CR2), bij gPhoto "CRW3".
pub const OFC_CANON_CR2: u16 = 0xB103;
pub const OFC_CANON_CR3: u16 = 0xB108;

/// USB-fabrikantnummer van Canon.
pub const CANON_USB_VENDOR: u16 = 0x04A9;
/// PTP-uitbreidingsnummer van Canon in DeviceInfo.
pub const VENDOR_EXT_CANON: u32 = 0x0000_000B;
