//! Het iOptron-protocol zelf: modellen, antwoorden ontleden en opdrachten opmaken.
//!
//! Alles hier is zuiver (geen poort, geen klok), zodat elk veld los te testen is. Bron: de
//! openbare "RS-232 Command Language 2014 V2.5" van iOptron.

use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, NaiveDateTime, Timelike};
use chrono::{TimeZone, Utc};
use nachtwacht_core::ephem::wrap180;

use crate::PierSide;

/// Siderische snelheid in graden per seconde (15,041″/s).
pub const SIDEREAL_DEG_S: f64 = 15.041_067 / 3600.0;

/// Pijlsnelheden 1..9 als veelvoud van siderisch; de laatste hangt van het model af.
pub const ARROW_MULTIPLIERS: [f64; 8] = [1.0, 2.0, 8.0, 16.0, 64.0, 128.0, 256.0, 512.0];

// ───────────────────────────── Modellen ─────────────────────────────

/// Een iOptron-model zoals `:MountInfo#` het meldt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Model {
    /// De vier cijfers van `:MountInfo#`.
    pub code: &'static str,
    pub name: &'static str,
    /// Equatoriaal (true) of alt-az (false). Alleen equatoriaal wordt ondersteund.
    pub equatorial: bool,
    /// Hoogste pijlsnelheid (stand 9) als veelvoud van siderisch.
    pub max_arrow: f64,
    /// Oudste ondersteunde firmware van het hoofdbord (JJMMDD), als bekend.
    pub min_firmware: Option<&'static str>,
}

const MODELS: [Model; 13] = [
    model("0010", "Cube II / Cube Pro (EQ)", true, 1440.0, None),
    model("0011", "SmartEQ Pro+", true, 1440.0, None),
    model("0025", "CEM25(/P)", true, 1440.0, Some("170106")),
    model("0026", "CEM25-EC", true, 1440.0, Some("170106")),
    model("0030", "iEQ30 Pro", true, 1440.0, None),
    model("0040", "CEM40", true, 1440.0, None),
    model("0041", "CEM40-EC", true, 1440.0, None),
    model("0045", "iEQ45 Pro (EQ)", true, 1440.0, None),
    model("0046", "iEQ45 Pro (AA)", false, 1440.0, None),
    model("0060", "CEM60", true, 840.0, None),
    model("0061", "CEM60-EC", true, 840.0, None),
    model("5010", "Cube II / Cube Pro (AA)", false, 1440.0, None),
    model("5035", "AZ Mount Pro", false, 1440.0, None),
];

const fn model(
    code: &'static str,
    name: &'static str,
    equatorial: bool,
    max_arrow: f64,
    min_firmware: Option<&'static str>,
) -> Model {
    Model {
        code,
        name,
        equatorial,
        max_arrow,
        min_firmware,
    }
}

/// Zoek een model op zijn code. Onbekende codes: `None`.
pub fn model_for(code: &str) -> Option<Model> {
    MODELS.iter().copied().find(|m| m.code == code)
}

/// Standaard baudrate van een model (CEM40-reeks 115200, de rest 9600).
pub fn default_baud(code: &str) -> u32 {
    if code.starts_with("004") && code != "0045" && code != "0046" {
        115_200
    } else {
        9600
    }
}

/// Pijlsnelheid n (1..9) in graden per seconde.
pub fn arrow_speed_deg_s(n: u8, max_arrow: f64) -> f64 {
    let mult = match n {
        1..=8 => ARROW_MULTIPLIERS[n as usize - 1],
        _ => max_arrow,
    };
    mult * SIDEREAL_DEG_S
}

/// De pijlstand (1..9) die het dichtst bij deze snelheid ligt (op logaritmische schaal).
pub fn nearest_arrow_speed(rate_deg_s: f64, max_arrow: f64) -> u8 {
    let want = rate_deg_s.abs().max(1e-9).ln();
    (1..=9u8)
        .min_by(|a, b| {
            let da = (arrow_speed_deg_s(*a, max_arrow).ln() - want).abs();
            let db = (arrow_speed_deg_s(*b, max_arrow).ln() - want).abs();
            da.total_cmp(&db)
        })
        .unwrap_or(1)
}

// ───────────────────────────── Velden ─────────────────────────────

fn digits(b: &[u8]) -> Option<i64> {
    if b.is_empty() || !b.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(b).ok()?.parse().ok()
}

fn signed(sign: u8, b: &[u8]) -> Option<i64> {
    let v = digits(b)?;
    match sign {
        b'+' => Some(v),
        b'-' => Some(-v),
        _ => None,
    }
}

/// Haal het `#` aan het eind af en controleer de lengte.
fn body(b: &[u8], len: usize) -> Option<&[u8]> {
    let b = b.strip_suffix(b"#").unwrap_or(b);
    (b.len() == len).then_some(b)
}

/// Toestand van het systeem uit `:GLS#`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemStatus {
    /// 0: stilgezet, niet in de nulstand.
    Stopped,
    /// 1: volgt, PEC uit.
    Tracking,
    /// 2: richt.
    Slewing,
    /// 3: geleidt (auto-guiding).
    Guiding,
    /// 4: meridiaanwissel.
    MeridianFlip,
    /// 5: volgt, PEC aan.
    TrackingPec,
    /// 6: geparkeerd.
    Parked,
    /// 7: stilgezet in de nulstand (thuisstand).
    Home,
}

impl SystemStatus {
    pub fn from_digit(d: u8) -> Option<Self> {
        Some(match d {
            0 => Self::Stopped,
            1 => Self::Tracking,
            2 => Self::Slewing,
            3 => Self::Guiding,
            4 => Self::MeridianFlip,
            5 => Self::TrackingPec,
            6 => Self::Parked,
            7 => Self::Home,
            _ => return None,
        })
    }

    pub fn digit(self) -> u8 {
        self as u8
    }

    /// Richten of meridiaanwissel.
    pub fn moving(self) -> bool {
        matches!(self, Self::Slewing | Self::MeridianFlip)
    }

    pub fn tracking(self) -> bool {
        matches!(
            self,
            Self::Tracking | Self::Guiding | Self::MeridianFlip | Self::TrackingPec
        )
    }
}

/// GPS-toestand uit `:GLS#`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpsStatus {
    /// 0: geen GPS of defect.
    None,
    /// 1: GPS aanwezig, nog geen geldige gegevens.
    NoFix,
    /// 2: geldige gegevens.
    Valid,
}

/// Waar de klok van de montering vandaan komt (`:GLS#`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeSource {
    /// 1: via de seriële poort of Ethernet (bv. door Nightgazer).
    Serial,
    /// 2: ingetikt op de handcontroller.
    HandController,
    /// 3: GPS.
    Gps,
    /// Ander getal.
    Unknown(u8),
}

/// Alles uit één `:GLS#`-antwoord.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gls {
    /// Oosterlengte positief, graden.
    pub lon_deg: f64,
    pub lat_deg: f64,
    /// Ruwe boogseconden zoals de montering ze geeft (lengte; breedte zonder +90°).
    pub lon_arcsec: i64,
    pub lat_arcsec: i64,
    pub gps: GpsStatus,
    pub system: SystemStatus,
    /// 0 siderisch, 1 maan, 2 zon, 3 King, 4 eigen snelheid.
    pub tracking_rate: u8,
    /// Pijlsnelheid 1..9.
    pub arrow_speed: u8,
    pub time_source: TimeSource,
    pub north: bool,
}

/// `:GLS#` → `sLLLLLLAAAAAAGSTAZH#`.
pub fn parse_gls(b: &[u8]) -> Option<Gls> {
    let b = body(b, 19)?;
    let lon = signed(b[0], &b[1..7])?;
    let lat90 = digits(&b[7..13])?;
    let d: Vec<u8> = b[13..19].iter().map(|c| c.wrapping_sub(b'0')).collect();
    if d.iter().any(|x| *x > 9) || lon.abs() > 648_000 || lat90 > 648_000 {
        return None;
    }
    let lat = lat90 - 324_000;
    Some(Gls {
        lon_deg: lon as f64 / 3600.0,
        lat_deg: lat as f64 / 3600.0,
        lon_arcsec: lon,
        lat_arcsec: lat,
        gps: match d[0] {
            0 => GpsStatus::None,
            1 => GpsStatus::NoFix,
            2 => GpsStatus::Valid,
            _ => return None,
        },
        system: SystemStatus::from_digit(d[1])?,
        tracking_rate: if d[2] <= 4 { d[2] } else { return None },
        arrow_speed: d[3],
        time_source: match d[4] {
            1 => TimeSource::Serial,
            2 => TimeSource::HandController,
            3 => TimeSource::Gps,
            x => TimeSource::Unknown(x),
        },
        north: match d[5] {
            0 => false,
            1 => true,
            _ => return None,
        },
    })
}

/// De klok van de montering uit `:GLT#`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MountClock {
    /// Verschil met UTC in minuten (zonder zomertijd).
    pub utc_offset_min: i32,
    pub dst: bool,
    /// Plaatselijke datum en tijd zoals de handcontroller hem toont.
    pub local: NaiveDateTime,
}

impl MountClock {
    /// Aangenomen: plaatselijk = UTC + verschil + (zomertijd ? 60 min : 0).
    pub fn utc(&self) -> DateTime<Utc> {
        let minutes = self.utc_offset_min as i64 + if self.dst { 60 } else { 0 };
        Utc.from_utc_datetime(&(self.local - ChronoDuration::minutes(minutes)))
    }
}

/// `:GLT#` → `sMMMDYYMMDDHHMMSS#`.
pub fn parse_glt(b: &[u8]) -> Option<MountClock> {
    let b = body(b, 17)?;
    let off = signed(b[0], &b[1..4])?;
    let dst = match b[4] {
        b'0' => false,
        b'1' => true,
        _ => return None,
    };
    let n = |r: std::ops::Range<usize>| digits(&b[r]).map(|v| v as u32);
    let date = NaiveDate::from_ymd_opt(2000 + n(5..7)? as i32, n(7..9)?, n(9..11)?)?;
    let local = date.and_hms_opt(n(11..13)?, n(13..15)?, n(15..17)?)?;
    Some(MountClock {
        utc_offset_min: off as i32,
        dst,
        local,
    })
}

/// `:GEC#` → `sDDDDDDDDRRRRRRRR#`: (RA in uren, Dec in graden).
pub fn parse_gec(b: &[u8]) -> Option<(f64, f64)> {
    let b = body(b, 17)?;
    let dec = signed(b[0], &b[1..9])?;
    let ra = digits(&b[9..17])?;
    if dec.abs() > 90 * 360_000 || ra > 86_400_000 {
        return None;
    }
    Some((
        (ra % 86_400_000) as f64 / 3_600_000.0,
        dec as f64 / 360_000.0,
    ))
}

/// `:GAC#` → `sTTTTTTTTZZZZZZZZZ#`: (hoogte, azimut) in graden.
pub fn parse_gac(b: &[u8]) -> Option<(f64, f64)> {
    let b = body(b, 18)?;
    let alt = signed(b[0], &b[1..9])?;
    let az = digits(&b[9..18])?;
    if alt.abs() > 90 * 360_000 || az > 360 * 360_000 {
        return None;
    }
    Some((alt as f64 / 360_000.0, az as f64 / 360_000.0))
}

/// `:FW1#`/`:FW2#` → `JJMMDDJJMMDD#`: twee datums als "JJMMDD".
pub fn parse_fw(b: &[u8]) -> Option<(String, String)> {
    let b = body(b, 12)?;
    let s = std::str::from_utf8(b).ok()?;
    if !s.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some((s[..6].to_string(), s[6..].to_string()))
}

/// "170106" → "2017-01-06"; iets anders blijft zoals het is.
pub fn fw_date(s: &str) -> String {
    if s.len() == 6 && s.bytes().all(|c| c.is_ascii_digit()) {
        format!("20{}-{}-{}", &s[..2], &s[2..4], &s[4..])
    } else {
        s.to_string()
    }
}

/// `:MountInfo#` → vier cijfers, zonder `#`.
pub fn parse_mount_info(b: &[u8]) -> Option<String> {
    (b.len() == 4 && b.iter().all(u8::is_ascii_digit))
        .then(|| String::from_utf8_lossy(b).into_owned())
}

/// `:GSR#` → `7#`, `8#` of `9#`.
pub fn parse_gsr(b: &[u8]) -> Option<u8> {
    let v = digits(body(b, 1)?)? as u8;
    (7..=9).contains(&v).then_some(v)
}

/// `:GAL#` → `snn#`: hoogtegrens in graden.
pub fn parse_gal(b: &[u8]) -> Option<i32> {
    let b = body(b, 3)?;
    signed(b[0], &b[1..3]).map(|v| v as i32)
}

/// `:AG#` → `nnnn#`: (RA, Dec) als veelvoud van siderisch (0,nn).
pub fn parse_ag(b: &[u8]) -> Option<(f64, f64)> {
    let b = body(b, 4)?;
    Some((
        digits(&b[0..2])? as f64 / 100.0,
        digits(&b[2..4])? as f64 / 100.0,
    ))
}

/// Gedrag bij de meridiaan (`:GMT#`, `:SMTnnn#`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MeridianBehaviour {
    /// `true`: wissel bij de grens; `false`: stop bij de grens.
    pub flip: bool,
    /// Hoeveel graden voorbij de meridiaan de grens ligt (0..99).
    pub degrees: u8,
}

/// `:GMT#` → `nnn#`.
pub fn parse_gmt(b: &[u8]) -> Option<MeridianBehaviour> {
    let b = body(b, 3)?;
    let flip = match b[0] {
        b'0' => false,
        b'1' => true,
        _ => return None,
    };
    Some(MeridianBehaviour {
        flip,
        degrees: digits(&b[1..3])? as u8,
    })
}

// ───────────────────────────── Opmaak ─────────────────────────────

/// `:SrXXXXXXXX#`: RA in milliseconden tijd (0..86 399 999).
pub fn cmd_target_ra(ra_h: f64) -> String {
    let ms = (ra_h * 3_600_000.0).round() as i64;
    format!(":Sr{:08}#", ms.rem_euclid(86_400_000))
}

/// `:SdsTTTTTTTT#`: Dec in 0,01″.
pub fn cmd_target_dec(dec_deg: f64) -> String {
    let v = (dec_deg.clamp(-90.0, 90.0) * 360_000.0).round() as i64;
    format!(":Sd{}{:08}#", sign(v), v.abs())
}

fn sign(v: i64) -> char {
    if v < 0 {
        '-'
    } else {
        '+'
    }
}

/// `:SgsSSSSSS#`: lengte in boogseconden, oost positief (-180..180°).
pub fn cmd_longitude(lon_deg: f64) -> String {
    let v = (wrap180(lon_deg) * 3600.0).round() as i64;
    let v = v.clamp(-648_000, 648_000);
    format!(":Sg{}{:06}#", sign(v), v.abs())
}

/// `:StsSSSSSS#`: breedte in boogseconden (±324 000).
pub fn cmd_latitude(lat_deg: f64) -> String {
    let v = (lat_deg * 3600.0).round() as i64;
    let v = v.clamp(-324_000, 324_000);
    format!(":St{}{:06}#", sign(v), v.abs())
}

/// `:SGsMMM#`: verschil met UTC in minuten.
pub fn cmd_utc_offset(minutes: i32) -> String {
    let v = minutes.clamp(-999, 999) as i64;
    format!(":SG{}{:03}#", sign(v), v.abs())
}

/// `:SCYYMMDD#`.
pub fn cmd_date(t: NaiveDateTime) -> String {
    format!(
        ":SC{:02}{:02}{:02}#",
        t.year().rem_euclid(100),
        t.month(),
        t.day()
    )
}

/// `:SLHHMMSS#`.
pub fn cmd_time(t: NaiveDateTime) -> String {
    format!(":SL{:02}{:02}{:02}#", t.hour(), t.minute(), t.second())
}

/// `:SALsnn#`.
pub fn cmd_altitude_limit(deg: i32) -> String {
    let v = deg.clamp(-89, 89) as i64;
    format!(":SAL{}{:02}#", sign(v), v.abs())
}

/// `:RGnnnn#`.
pub fn cmd_guide_rates(ra: f64, dec: f64) -> String {
    let n = |x: f64| (x * 100.0).round().clamp(1.0, 99.0) as u32;
    format!(":RG{:02}{:02}#", n(ra), n(dec))
}

/// `:SMTnnn#`.
pub fn cmd_meridian(m: MeridianBehaviour) -> String {
    format!(":SMT{}{:02}#", u8::from(m.flip), m.degrees.min(99))
}

/// `:RRnnnnn#`: eigen RA-volgsnelheid n,nnnn × siderisch.
pub fn cmd_custom_rate(mult: f64) -> String {
    format!(
        ":RR{:05}#",
        (mult * 10_000.0).round().clamp(0.0, 99_999.0) as u32
    )
}

/// `:MnXXXXX#` enz. Richting: `n`, `s`, `e`, `w`.
pub fn cmd_pulse(dir: char, ms: u32) -> String {
    format!(":M{dir}{:05}#", ms.min(99_999))
}

// ───────────────────────────── Pierzijde ─────────────────────────────

/// Kant van de pier na richten naar deze uurhoek (graden): oost bij uurhoek ≥ 0
/// (doel ten westen van de meridiaan), anders west.
pub fn side_for_ha(ha_deg: f64) -> PierSide {
    if wrap180(ha_deg) >= 0.0 {
        PierSide::East
    } else {
        PierSide::West
    }
}

/// Waarop de schatting van de pierzijde berust. Het protocol meldt de pierzijde niet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PierSideBasis {
    /// Nog niets bekend.
    #[default]
    Unknown,
    /// Afgeleid uit de uurhoek zonder een richtbeweging gezien te hebben (na verbinden): een gok.
    Guess,
    /// Afgeleid uit de uurhoek aan het eind van een richtbeweging die we zagen.
    Slew,
    /// Omgezet door een meridiaanwissel (systeemstatus 4).
    Flip,
}

/// Schatter voor de pierzijde (zie de moduledocumentatie).
#[derive(Debug, Clone, Copy, Default)]
pub struct PierEstimator {
    pub side: PierSide,
    pub basis: PierSideBasis,
    moving: bool,
    flipping: bool,
}

impl PierEstimator {
    /// Na verbinden: gok uit de uurhoek.
    pub fn guess(&mut self, ha_deg: f64) {
        self.side = side_for_ha(ha_deg);
        self.basis = PierSideBasis::Guess;
        self.moving = false;
        self.flipping = false;
    }

    /// Wij startten een richtbeweging naar een doel aan deze kant.
    pub fn slew_started(&mut self, dest: PierSide) {
        self.side = dest;
        self.basis = PierSideBasis::Slew;
        self.moving = true;
        self.flipping = false;
    }

    /// Verwerk een nieuwe systeemstatus met de huidige uurhoek (graden).
    pub fn update(&mut self, sys: SystemStatus, ha_deg: f64) {
        let flipping = sys == SystemStatus::MeridianFlip;
        if flipping && !self.flipping {
            self.side = match self.side {
                PierSide::East => PierSide::West,
                PierSide::West => PierSide::East,
                PierSide::Unknown => side_for_ha(ha_deg + 180.0),
            };
            self.basis = PierSideBasis::Flip;
        }
        let moving = sys.moving();
        if self.moving && !moving && !matches!(sys, SystemStatus::Parked | SystemStatus::Home) {
            self.side = side_for_ha(ha_deg);
            if !self.flipping {
                self.basis = PierSideBasis::Slew;
            }
        }
        self.moving = moving;
        self.flipping = flipping;
    }
}
