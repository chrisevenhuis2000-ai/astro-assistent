//! iOptron-monteringen over de seriële poort, zonder ASCOM.
//!
//! Geschreven vanaf de openbare "RS-232 Command Language 2014 V2.5" van iOptron (eigen werk,
//! niets overgenomen uit INDI, ASCOM-drivers of andere programma's). Geldt voor CEM25(/P)
//! (firmware vanaf 2017-01-06), CEM25-EC, iEQ30 Pro, iEQ45 Pro, CEM60(-EC), CEM40(-EC),
//! SmartEQ Pro+ en Cube II/Pro, alleen in equatoriale stand. Poort: 9600 baud (115200 voor de
//! CEM40-reeks), 8N1, geen flow control. Opdrachten beginnen met `:` en eindigen op `#`.
//!
//! Opbouw:
//! - [`protocol`]: modellen, ontleden en opmaken van elk veld (zuiver, los getest).
//! - [`transport`]: de [`Transport`]-trait, de echte seriële poort en [`Link`]: één opdracht
//!   met antwoord als ondeelbaar geheel, met time-out en één nieuwe poging na een onleesbaar
//!   antwoord.
//! - [`testing`]: [`FakeIoptron`], een nagebootste montering die het protocol byte voor byte
//!   volgt (voor tests en een latere demostand).
//!
//! # Afspraken
//!
//! **Coördinaten** zijn JNow (van de dag), zoals de montering ze geeft.
//!
//! **Tijd zetten** ([`Mount::set_utc`]): we zetten het UTC-verschil op 0 en zomertijd uit, en
//! daarna datum en tijd in UTC. Dat is eenduidig (geen aanname over hoe de montering zomertijd
//! en verschil optelt), maar de handcontroller toont daarna UTC als plaatselijke tijd.
//!
//! **Plaats zetten** ([`Mount::set_site`]): breedte, lengte (oost positief) en halfrond. De
//! hoogte kent het protocol niet; die wordt genegeerd.
//!
//! **Handmatig bewegen** ([`Mount::move_axis`]): de montering kent alleen de negen
//! pijlsnelheden van de handcontroller (1×, 2×, 8×, 16×, 64×, 128×, 256×, 512×, max =
//! 1440× of 840× bij de CEM60). We kiezen de dichtstbijzijnde. Die snelheid geldt voor beide
//! assen tegelijk. Teken, gelijk aan de simulator en `DeviceHub::nudge`: positieve RA-snelheid
//! = RA omhoog = naar het oosten (`:me#`, pijl RECHTS), negatief `:mw#`; positieve
//! Dec-snelheid = naar het noorden (`:mn#`, pijl OMHOOG), negatief `:ms#`. Snelheid 0 stopt
//! die as (`:qR#`, `:qD#`).
//!
//! **Pierzijde**: het protocol meldt hem niet, dus we schatten:
//! - Aan het eind van een richtbeweging: oost (telescoop oost van de pier, kijkt west) als de
//!   uurhoek ≥ 0 is, anders west. Bij het starten van het richten nemen we al de kant van het
//!   doel aan.
//! - Tijdens volgen zonder nieuw richten blijft de kant staan (een montering die voorbij de
//!   meridiaan volgt, blijft aan zijn kant tot hij wisselt).
//! - Systeemstatus 4 (meridiaanwissel) zet de kant om.
//! - Direct na verbinden leiden we hem af uit de uurhoek: een gok
//!   ([`IoptronMount::pier_side_is_estimate`] geeft dan `true`).
//! - [`Mount::destination_pier_side`] volgt uit de uurhoek van het doel op de sterrentijd van
//!   de montering.
//!
//! **Statusvragen**: per keer `:GLS#`, `:GEC#` en `:GAC#` (bij 9600 baud samen ~100 ms); de
//! klok (`:GLT#`) lezen we eens per halve minuut en rekenen we daartussen door. De
//! sterrentijd berekenen we uit die klok en de lengte van de montering.
//!
//! **Extra's** voor een instellingenpaneel (geleidesnelheid, hoogtegrens, meridiaangedrag,
//! hoogste richtsnelheid, GPS, tijdbron, nulstand) staan op [`IoptronControl`]. Haal er met
//! [`IoptronMount::control`] een kloon van vóór je de montering aan de hub geeft: hij deelt
//! dezelfde poort, en elke opdracht blijft ondeelbaar.

pub mod protocol;
#[cfg(test)]
mod tests;
pub mod transport;

#[doc(hidden)]
pub mod fake;

/// Hulpmiddelen voor tests en de demostand.
pub mod testing {
    pub use super::fake::{FakeClock, FakeIoptron, FakeState, Fault};
}

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem::last_deg;
use nachtwacht_i18n::tr;

pub use protocol::{GpsStatus, MeridianBehaviour, Model, PierSideBasis, SystemStatus, TimeSource};
pub use testing::FakeIoptron;
pub use transport::{list_ports, PortInfo, SerialTransport, Transport};

use protocol::*;
use transport::{Answer, Link};

use crate::{
    Axis, Device, DeviceError, DeviceInfo, DeviceKind, Equinox, GuideDirection, Mount, MountCaps,
    MountStatus, PierSide, Result, TrackingRate,
};

/// Verborgen poortnamen voor de demostand (een testhaak, zie `docs/nightgazer/ontwikkelen.md`):
/// op zo'n "poort" praat de driver met de ingebouwde [`FakeIoptron`] in plaats van een echte
/// seriële poort, zodat de hele iOptron-weg zonder montering te proberen is.
pub const DEMO_PORTS: [&str; 2] = ["nep", "sim"];

/// Is dit een van de [`DEMO_PORTS`] (hoofdletters maken niet uit)?
pub fn is_demo_port(port: &str) -> bool {
    DEMO_PORTS
        .iter()
        .any(|p| port.trim().eq_ignore_ascii_case(p))
}

/// De nagebootste montering van de demostand, één per proces (opnieuw verbinden vindt hem
/// terug zoals hij stond). Zijn klok loopt met de echte tijd mee.
pub fn demo_fake() -> FakeIoptron {
    static FAKE: OnceLock<FakeIoptron> = OnceLock::new();
    FAKE.get_or_init(|| {
        let f = FakeIoptron::new();
        f.set_clock(testing::FakeClock::Scaled(1.0));
        f
    })
    .clone()
}

/// Hoe vaak we de klok van de montering opnieuw lezen.
const CLOCK_REFRESH: Duration = Duration::from_secs(30);

/// Firmwaredatums ("JJJJ-MM-DD") zoals `:FW1#` en `:FW2#` ze melden.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Firmware {
    pub mainboard: Option<String>,
    pub hand_controller: Option<String>,
    pub ra_motor: Option<String>,
    pub dec_motor: Option<String>,
}

/// Alles wat een instellingenpaneel kan tonen.
#[derive(Debug, Clone, PartialEq)]
pub struct IoptronExtras {
    pub model_code: String,
    pub model_name: String,
    pub firmware: Firmware,
    /// Geleidesnelheid (RA, Dec) als veelvoud van siderisch (0,01..0,99).
    pub guide_rates: (f64, f64),
    /// Hoogtegrens van de montering zelf, in graden.
    pub altitude_limit_deg: i32,
    pub meridian: MeridianBehaviour,
    /// Hoogste richtsnelheid: 7, 8 of 9.
    pub max_slew_speed: u8,
    pub gps: GpsStatus,
    pub time_source: TimeSource,
    /// Huidige pijlsnelheid 1..9.
    pub arrow_speed: u8,
    pub north: bool,
    /// Poort en baudrate waarop de montering antwoordt.
    pub port: String,
    pub baud: u32,
    /// Waarschuwing van het verbinden (oude firmware, onbekend model), als die er is.
    pub warning: Option<String>,
}

struct Shared {
    link: Link,
    model: Option<Model>,
    model_code: Option<String>,
    firmware: Firmware,
    baud: u32,
    warning: Option<String>,
}

/// Gedeelde toegang tot de poort van één iOptron-montering, voor de instellingen die niet in
/// de [`Mount`]-trait staan. Klonen deelt dezelfde poort.
#[derive(Clone)]
pub struct IoptronControl {
    shared: Arc<Mutex<Shared>>,
}

fn invalid(s: impl Into<String>) -> DeviceError {
    DeviceError::Invalid(s.into())
}

impl IoptronControl {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Voer een reeks opdrachten uit zonder dat een andere draad ertussen komt.
    fn with_link<T>(&self, f: impl FnOnce(&mut Link) -> Result<T>) -> Result<T> {
        f(&mut self.lock().link)
    }

    /// Het gevonden model, na verbinden.
    pub fn model(&self) -> Option<Model> {
        self.lock().model
    }

    /// De ruwe modelcode van `:MountInfo#`, na verbinden.
    pub fn model_code(&self) -> Option<String> {
        self.lock().model_code.clone()
    }

    pub fn firmware(&self) -> Firmware {
        self.lock().firmware.clone()
    }

    /// De baudrate waarop de montering antwoordde (0: nog niet verbonden).
    pub fn baud(&self) -> u32 {
        self.lock().baud
    }

    fn max_arrow(&self) -> f64 {
        self.model().map_or(1440.0, |m| m.max_arrow)
    }

    /// Lees alle instellingen voor een paneel (vijf vragen).
    pub fn read_extras(&self) -> Result<IoptronExtras> {
        let (gls, guide, alt, mer, gsr) = self.with_link(|l| {
            Ok((
                l.query(":GLS#", parse_gls)?,
                l.query(":AG#", parse_ag)?,
                l.query(":GAL#", parse_gal)?,
                l.query(":GMT#", parse_gmt)?,
                l.query(":GSR#", parse_gsr)?,
            ))
        })?;
        let (code, port, baud, warning) = {
            let sh = self.lock();
            (
                sh.model_code.clone().unwrap_or_default(),
                sh.link.port_name.clone(),
                sh.baud,
                sh.warning.clone(),
            )
        };
        Ok(IoptronExtras {
            model_name: model_name(&code),
            model_code: code,
            firmware: self.firmware(),
            guide_rates: guide,
            altitude_limit_deg: alt,
            meridian: mer,
            max_slew_speed: gsr,
            gps: gls.gps,
            time_source: gls.time_source,
            arrow_speed: gls.arrow_speed,
            north: gls.north,
            port,
            baud,
            warning,
        })
    }

    /// Geleidesnelheid (RA, Dec) als veelvoud van siderisch.
    pub fn guide_rates(&self) -> Result<(f64, f64)> {
        self.with_link(|l| l.query(":AG#", parse_ag))
    }

    /// Zet de geleidesnelheid (RA, Dec), elk 0,01..0,99 × siderisch.
    pub fn set_guide_rates(&self, ra: f64, dec: f64) -> Result<()> {
        for v in [ra, dec] {
            if !(0.01..=0.99).contains(&v) {
                return Err(invalid(tr!(
                    "Geleidesnelheid {v} kan niet: kies tussen 0,01 en 0,99 × siderisch",
                    v = format!("{v:.2}")
                )));
            }
        }
        self.with_link(|l| l.command(&cmd_guide_rates(ra, dec)))
    }

    /// Hoogtegrens van de montering (graden). Onder deze hoogte weigert hij te richten.
    pub fn altitude_limit(&self) -> Result<i32> {
        self.with_link(|l| l.query(":GAL#", parse_gal))
    }

    pub fn set_altitude_limit(&self, deg: i32) -> Result<()> {
        if !(-89..=89).contains(&deg) {
            return Err(invalid(tr!(
                "Hoogtegrens {v}° kan niet: kies tussen -89 en 89",
                v = deg
            )));
        }
        self.with_link(|l| l.command(&cmd_altitude_limit(deg)))
    }

    /// Wat de montering doet bij de meridiaan.
    pub fn meridian_behaviour(&self) -> Result<MeridianBehaviour> {
        self.with_link(|l| l.query(":GMT#", parse_gmt))
    }

    pub fn set_meridian_behaviour(&self, m: MeridianBehaviour) -> Result<()> {
        if m.degrees > 99 {
            return Err(invalid(tr!(
                "Meridiaangrens {v}° kan niet: kies tussen 0 en 99",
                v = m.degrees
            )));
        }
        self.with_link(|l| l.command(&cmd_meridian(m)))
    }

    /// Hoogste richtsnelheid: 7, 8 of 9.
    pub fn max_slew_speed(&self) -> Result<u8> {
        self.with_link(|l| l.query(":GSR#", parse_gsr))
    }

    pub fn set_max_slew_speed(&self, n: u8) -> Result<()> {
        if !(7..=9).contains(&n) {
            return Err(invalid(tr!(
                "Richtsnelheid {v} kan niet: kies 7, 8 of 9",
                v = n
            )));
        }
        self.with_link(|l| l.command(&format!(":MSR{n}#")))
    }

    pub fn gps_status(&self) -> Result<GpsStatus> {
        self.with_link(|l| l.query(":GLS#", parse_gls))
            .map(|g| g.gps)
    }

    pub fn time_source(&self) -> Result<TimeSource> {
        self.with_link(|l| l.query(":GLS#", parse_gls))
            .map(|g| g.time_source)
    }

    /// Maak de huidige stand de nulstand (thuisstand) van de montering.
    pub fn set_zero_position(&self) -> Result<()> {
        self.with_link(|l| l.command(":SZP#"))
    }

    /// Eigen RA-volgsnelheid (0,1..1,9 × siderisch); zet ook de volgsoort op "eigen".
    pub fn set_custom_tracking_rate(&self, mult: f64) -> Result<()> {
        if !(0.1..=1.9).contains(&mult) {
            return Err(invalid(tr!(
                "Volgsnelheid {v} kan niet: kies tussen 0,1 en 1,9 × siderisch",
                v = format!("{mult:.4}")
            )));
        }
        self.with_link(|l| {
            l.command(":RT4#")?;
            l.command(&cmd_custom_rate(mult))
        })
    }
}

fn model_name(code: &str) -> String {
    match model_for(code) {
        Some(m) => format!("iOptron {}", m.name),
        None if code.is_empty() => "iOptron".to_string(),
        None => tr!("iOptron (onbekend model {code})", code = code),
    }
}

/// Driver voor een iOptron-montering op een seriële poort.
pub struct IoptronMount {
    ctl: IoptronControl,
    requested_baud: u32,
    pier: PierEstimator,
    /// UTC van de montering en wanneer we die lazen.
    clock: Option<(DateTime<Utc>, Instant)>,
    pub(crate) clock_refresh: Duration,
    /// Lengte van de montering (graden, oost positief), uit de laatste `:GLS#`.
    lon_deg: Option<f64>,
    last_sys: Option<SystemStatus>,
    /// Gaat de montering na de huidige beweging volgen (richten wel, parkeren en thuis niet).
    slew_tracks: bool,
    warning: Option<String>,
}

impl std::ops::Deref for IoptronMount {
    type Target = IoptronControl;
    fn deref(&self) -> &IoptronControl {
        &self.ctl
    }
}

impl IoptronMount {
    /// Montering op deze poort (`COM3`, `/dev/ttyUSB0`). `baud` 0: eerst 9600, zonder
    /// antwoord daarna 115200.
    pub fn new(port: &str, baud: u32) -> Self {
        Self::with_transport(Box::new(SerialTransport::new(port)), port, baud)
    }

    /// Als [`IoptronMount::new`], maar op een van de [`DEMO_PORTS`] met de nagebootste
    /// montering van [`demo_fake`]. Dit gebruiken de app en de opdrachtregel.
    pub fn open(port: &str, baud: u32) -> Self {
        if is_demo_port(port) {
            Self::with_transport(Box::new(demo_fake()), port.trim(), baud)
        } else {
            Self::new(port.trim(), baud)
        }
    }

    /// Montering op een eigen [`Transport`] (tests, demostand).
    pub fn with_transport(transport: Box<dyn Transport>, port_name: &str, baud: u32) -> Self {
        Self {
            ctl: IoptronControl {
                shared: Arc::new(Mutex::new(Shared {
                    link: Link::new(transport, port_name),
                    model: None,
                    model_code: None,
                    firmware: Firmware::default(),
                    baud: 0,
                    warning: None,
                })),
            },
            requested_baud: baud,
            pier: PierEstimator::default(),
            clock: None,
            clock_refresh: CLOCK_REFRESH,
            lon_deg: None,
            last_sys: None,
            slew_tracks: true,
            warning: None,
        }
    }

    /// Een kloon van de gedeelde toegang, voor de iOptron-instellingen.
    pub fn control(&self) -> IoptronControl {
        self.ctl.clone()
    }

    /// `true` zolang de pierzijde alleen uit de uurhoek bij het verbinden is afgeleid (een
    /// gok). Na een richtbeweging of meridiaanwissel die we zagen: `false`. Let op: ook dan is
    /// de pierzijde een schatting, want het protocol meldt hem niet.
    pub fn pier_side_is_estimate(&self) -> bool {
        matches!(
            self.pier.basis,
            PierSideBasis::Guess | PierSideBasis::Unknown
        )
    }

    /// Waarop de huidige schatting van de pierzijde berust.
    pub fn pier_side_basis(&self) -> PierSideBasis {
        self.pier.basis
    }

    /// UTC volgens de montering, doorgerekend sinds de laatste keer lezen.
    fn mount_utc(&self) -> Option<DateTime<Utc>> {
        self.clock.map(|(t, at)| {
            t + chrono::Duration::from_std(at.elapsed())
                .unwrap_or_else(|_| chrono::Duration::zero())
        })
    }

    /// Plaatselijke sterrentijd in graden, als klok en lengte bekend zijn.
    fn lst_deg(&self) -> Option<f64> {
        Some(last_deg(self.mount_utc()?, self.lon_deg?))
    }

    fn parked(&self) -> bool {
        self.last_sys == Some(SystemStatus::Parked)
    }

    fn refuse_parked(&self) -> Result<()> {
        if self.parked() {
            return Err(invalid(tr!("De montering is geparkeerd")));
        }
        Ok(())
    }

    /// Zoek de montering: open, `:MountInfo#`, zo nodig op de tweede baudrate.
    fn find_mount(&self) -> Result<(String, u32)> {
        let bauds: Vec<u32> = match self.requested_baud {
            0 => vec![9600, 115_200],
            b => vec![b],
        };
        let mut sh = self.ctl.lock();
        for &b in &bauds {
            sh.link.open(b)?;
            match sh
                .link
                .exchange(":MountInfo#", Answer::Fixed(4), parse_mount_info)
            {
                Ok(code) => return Ok((code, b)),
                Err(DeviceError::Timeout(_) | DeviceError::Io(_)) => sh.link.close(),
                Err(e) => {
                    sh.link.close();
                    return Err(e);
                }
            }
        }
        let tried = bauds
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        Err(DeviceError::Timeout(tr!(
            "Geen antwoord van een iOptron-montering op {port} (geprobeerd: {bauds} baud). Staat de montering aan en is dit de goede poort?",
            port = sh.link.port_name,
            bauds = tried
        )))
    }

    fn connect_inner(&mut self) -> Result<()> {
        let (code, baud) = self.find_mount()?;
        let model = model_for(&code);
        if model.is_some_and(|m| !m.equatorial) || code.starts_with('5') {
            return Err(DeviceError::NotSupported(tr!(
                "{model} staat in alt-az-stand of is een alt-az-montering. Nightgazer stuurt iOptron-monteringen alleen equatoriaal aan; zet de montering in de EQ-stand.",
                model = model_name(&code)
            )));
        }
        let (fw1, fw2) = self.ctl.with_link(|l| {
            Ok((
                l.query(":FW1#", parse_fw).ok(),
                l.query(":FW2#", parse_fw).ok(),
            ))
        })?;
        let firmware = Firmware {
            mainboard: fw1.as_ref().map(|f| fw_date(&f.0)),
            hand_controller: fw1.as_ref().map(|f| fw_date(&f.1)),
            ra_motor: fw2.as_ref().map(|f| fw_date(&f.0)),
            dec_motor: fw2.as_ref().map(|f| fw_date(&f.1)),
        };
        self.warning = match (model.and_then(|m| m.min_firmware), &fw1) {
            (Some(min), Some((main, _))) if main.as_str() < min => Some(tr!(
                "Let op: firmware van het hoofdbord ({fw}) is ouder dan {min}. Werk de montering bij; oudere firmware kent niet alle opdrachten.",
                fw = fw_date(main),
                min = fw_date(min)
            )),
            (_, None) => Some(tr!("Firmwareversie niet te lezen").to_string()),
            _ => None,
        };
        if model.is_none() {
            let w = tr!(
                "Onbekend iOptron-model {code}; behandeld als equatoriale montering.",
                code = code
            );
            self.warning = Some(match self.warning.take() {
                Some(x) => format!("{w} {x}"),
                None => w,
            });
        }
        {
            let mut sh = self.ctl.lock();
            sh.model = model;
            sh.model_code = Some(code);
            sh.firmware = firmware;
            sh.baud = baud;
            sh.warning = self.warning.clone();
        }
        self.pier = PierEstimator::default();
        self.clock = None;
        self.last_sys = None;
        self.slew_tracks = true;
        self.status()?;
        Ok(())
    }

    fn rate_from_digit(d: u8) -> TrackingRate {
        match d {
            1 => TrackingRate::Lunar,
            2 => TrackingRate::Solar,
            3 => TrackingRate::King,
            // 4 (eigen snelheid) kent de trait niet
            _ => TrackingRate::Sidereal,
        }
    }
}

impl Device for IoptronMount {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Mount
    }

    fn connect(&mut self) -> Result<()> {
        let r = self.connect_inner();
        if r.is_err() {
            self.ctl.lock().link.close();
        }
        r
    }

    fn disconnect(&mut self) -> Result<()> {
        let mut sh = self.ctl.lock();
        sh.link.close();
        sh.baud = 0;
        Ok(())
    }

    fn is_connected(&mut self) -> Result<bool> {
        Ok(self.ctl.lock().link.is_open())
    }

    fn info(&mut self) -> Result<DeviceInfo> {
        let sh = self.ctl.lock();
        let code = sh.model_code.clone().unwrap_or_default();
        let mut parts = vec![tr!(
            "Poort {port}, {baud} baud",
            port = sh.link.port_name,
            baud = if sh.baud == 0 {
                self.requested_baud
            } else {
                sh.baud
            }
        )];
        let fw = &sh.firmware;
        if fw.mainboard.is_some() || fw.ra_motor.is_some() {
            let d = |o: &Option<String>| o.clone().unwrap_or_else(|| "?".into());
            parts.push(tr!(
                "firmware hoofdbord {main}, handcontroller {hc}, RA-motor {ra}, Dec-motor {dec}",
                main = d(&fw.mainboard),
                hc = d(&fw.hand_controller),
                ra = d(&fw.ra_motor),
                dec = d(&fw.dec_motor)
            ));
        }
        if let Some(w) = &self.warning {
            parts.push(w.clone());
        }
        Ok(DeviceInfo {
            name: model_name(&code),
            description: parts.join(" · "),
            driver_info: tr!("Nightgazer iOptron-driver (serieel)").to_string(),
            driver_version: env!("CARGO_PKG_VERSION").into(),
            interface_version: None,
        })
    }
}

fn check_radec(ra_h: f64, dec_deg: f64) -> Result<()> {
    if !ra_h.is_finite() || !dec_deg.is_finite() || dec_deg.abs() > 90.0 {
        return Err(invalid(tr!(
            "Ongeldige positie (RA {ra} u, Dec {dec}°)",
            ra = format!("{ra_h:.3}"),
            dec = format!("{dec_deg:.2}")
        )));
    }
    Ok(())
}

impl Mount for IoptronMount {
    fn caps(&mut self) -> Result<MountCaps> {
        let max = self.max_arrow();
        let rates: Vec<(f64, f64)> = (1..=9u8)
            .map(|n| {
                let v = arrow_speed_deg_s(n, max);
                (v, v)
            })
            .collect();
        Ok(MountCaps {
            can_slew: true,
            can_sync: true,
            can_park: true,
            can_unpark: true,
            can_find_home: true,
            can_set_tracking: true,
            can_pulse_guide: true,
            can_report_pier_side: true,
            axis_rates: [rates.clone(), rates],
            tracking_rates: vec![
                TrackingRate::Sidereal,
                TrackingRate::Lunar,
                TrackingRate::Solar,
                TrackingRate::King,
            ],
        })
    }

    fn status(&mut self) -> Result<MountStatus> {
        let need_clock = self
            .clock
            .is_none_or(|(_, at)| at.elapsed() >= self.clock_refresh);
        let (gls, (ra_h, dec_deg), (alt, az), clock) = self.ctl.with_link(|l| {
            let gls = l.query(":GLS#", parse_gls)?;
            let eq = l.query(":GEC#", parse_gec)?;
            let hz = l.query(":GAC#", parse_gac)?;
            let clock = if need_clock {
                Some(l.query(":GLT#", parse_glt)?)
            } else {
                None
            };
            Ok((gls, eq, hz, clock))
        })?;
        if let Some(c) = clock {
            self.clock = Some((c.utc(), Instant::now()));
        }
        self.lon_deg = Some(gls.lon_deg);
        let sys = gls.system;
        let lst = self.lst_deg();
        if let Some(lst) = lst {
            let ha = lst - ra_h * 15.0;
            if self.pier.basis == PierSideBasis::Unknown {
                self.pier.guess(ha);
            }
            self.pier.update(sys, ha);
        }
        self.last_sys = Some(sys);
        Ok(MountStatus {
            ra_h,
            dec_deg,
            equinox: Equinox::JNow,
            alt_deg: Some(alt),
            az_deg: Some(az),
            sidereal_time_h: lst.map(|d| d / 15.0),
            tracking: if sys == SystemStatus::Slewing {
                self.slew_tracks
            } else {
                sys.tracking()
            },
            tracking_rate: Self::rate_from_digit(gls.tracking_rate),
            slewing: sys.moving(),
            parked: sys == SystemStatus::Parked,
            at_home: sys == SystemStatus::Home,
            pier_side: self.pier.side,
            // het protocol meldt de pierzijde niet: altijd een schatting
            pier_side_estimated: true,
            pulse_guiding: sys == SystemStatus::Guiding,
            utc: self.mount_utc(),
            site_lat_deg: Some(gls.lat_deg),
            site_lon_deg: Some(gls.lon_deg),
            site_elevation_m: None,
        })
    }

    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        check_radec(ra_h, dec_deg)?;
        let gls = self.ctl.with_link(|l| l.query(":GLS#", parse_gls))?;
        self.lon_deg = Some(gls.lon_deg);
        self.last_sys = Some(gls.system);
        if gls.system == SystemStatus::Parked {
            return Err(invalid(tr!(
                "Richten kan niet: de montering is geparkeerd. Ontparkeer eerst."
            )));
        }
        let accepted = self.ctl.with_link(|l| {
            l.command(&cmd_target_ra(ra_h))?;
            l.command(&cmd_target_dec(dec_deg))?;
            l.accepted(":MS#")
        })?;
        if !accepted {
            return Err(invalid(tr!(
                "De montering weigert dit doel. Waarschijnlijk staat het onder de hoogtegrens van de montering of voorbij een mechanische grens."
            )));
        }
        let dest = self.destination_pier_side(ra_h, dec_deg)?;
        self.pier.slew_started(dest);
        self.slew_tracks = true;
        Ok(())
    }

    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        check_radec(ra_h, dec_deg)?;
        self.refuse_parked()?;
        self.ctl.with_link(|l| {
            l.command(&cmd_target_ra(ra_h))?;
            l.command(&cmd_target_dec(dec_deg))?;
            l.command(":CM#")
        })
    }

    fn abort_slew(&mut self) -> Result<()> {
        self.ctl.with_link(|l| {
            let r1 = l.command(":Q#");
            let r2 = l.command(":q#");
            r1.and(r2)
        })
    }

    fn set_tracking(&mut self, on: bool) -> Result<()> {
        if on {
            self.refuse_parked()?;
        }
        self.ctl
            .with_link(|l| l.command(if on { ":ST1#" } else { ":ST0#" }))
    }

    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        let n = match rate {
            TrackingRate::Sidereal => 0,
            TrackingRate::Lunar => 1,
            TrackingRate::Solar => 2,
            TrackingRate::King => 3,
        };
        self.ctl.with_link(|l| l.command(&format!(":RT{n}#")))
    }

    fn park(&mut self) -> Result<()> {
        if !self.ctl.with_link(|l| l.accepted(":MP1#"))? {
            return Err(invalid(tr!(
                "De montering weigert te parkeren (bezig met richten?)"
            )));
        }
        self.slew_tracks = false;
        Ok(())
    }

    fn unpark(&mut self) -> Result<()> {
        self.ctl.with_link(|l| l.command(":MP0#"))?;
        if self.parked() {
            self.last_sys = Some(SystemStatus::Stopped);
        }
        Ok(())
    }

    fn find_home(&mut self) -> Result<()> {
        self.refuse_parked()?;
        self.ctl.with_link(|l| l.command(":MH#"))?;
        self.slew_tracks = false;
        Ok(())
    }

    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        if !rate_deg_s.is_finite() {
            return Err(invalid(tr!("Ongeldige snelheid")));
        }
        if rate_deg_s == 0.0 {
            let cmd = match axis {
                Axis::Ra => ":qR#",
                Axis::Dec => ":qD#",
            };
            return self.ctl.with_link(|l| l.command(cmd));
        }
        self.refuse_parked()?;
        let n = nearest_arrow_speed(rate_deg_s, self.max_arrow());
        let dir = match (axis, rate_deg_s > 0.0) {
            (Axis::Ra, true) => ":me#",
            (Axis::Ra, false) => ":mw#",
            (Axis::Dec, true) => ":mn#",
            (Axis::Dec, false) => ":ms#",
        };
        self.ctl.with_link(|l| {
            l.command(&format!(":SR{n}#"))?;
            l.send(dir)
        })
    }

    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        if ms == 0 {
            return Ok(());
        }
        let d = match dir {
            GuideDirection::North => 'n',
            GuideDirection::South => 's',
            GuideDirection::East => 'e',
            GuideDirection::West => 'w',
        };
        self.ctl.with_link(|l| l.send(&cmd_pulse(d, ms)))
    }

    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide> {
        check_radec(ra_h, dec_deg)?;
        if self.lst_deg().is_none() {
            self.status()?;
        }
        let lst = self
            .lst_deg()
            .unwrap_or_else(|| last_deg(Utc::now(), self.lon_deg.unwrap_or(0.0)));
        Ok(side_for_ha(lst - ra_h * 15.0))
    }

    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, _elevation_m: f64) -> Result<()> {
        if !lat_deg.is_finite() || !lon_deg.is_finite() || lat_deg.abs() > 90.0 {
            return Err(invalid(tr!(
                "Ongeldige plaats (breedte {lat}°, lengte {lon}°)",
                lat = format!("{lat_deg:.4}"),
                lon = format!("{lon_deg:.4}")
            )));
        }
        self.ctl.with_link(|l| {
            l.command(&cmd_longitude(lon_deg))?;
            l.command(&cmd_latitude(lat_deg))?;
            l.command(if lat_deg >= 0.0 { ":SHE1#" } else { ":SHE0#" })
        })?;
        self.lon_deg = Some(nachtwacht_core::ephem::wrap180(lon_deg));
        Ok(())
    }

    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        let local = t.naive_utc();
        self.ctl.with_link(|l| {
            l.command(&cmd_utc_offset(0))?;
            l.command(":SDS0#")?;
            l.command(&cmd_date(local))?;
            l.command(&cmd_time(local))
        })?;
        // bij de volgende statusvraag opnieuw lezen
        self.clock = None;
        Ok(())
    }
}
