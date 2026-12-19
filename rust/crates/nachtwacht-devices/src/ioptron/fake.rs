//! Een nagebootste iOptron-montering die het protocol byte voor byte volgt, voor tests en
//! later een demostand. Hij is een [`Transport`]: wat de driver schrijft wordt teken voor
//! teken ontleed, antwoorden komen in een leesbuffer. Een onbekende of verkeerd opgemaakte
//! opdracht krijgt geen antwoord, net als bij de echte montering, zodat time-outs getest
//! worden.
//!
//! De klok is in te stellen: [`FakeClock::Manual`] loopt alleen door met
//! [`FakeIoptron::advance`] (voor tests die precies willen zijn), [`FakeClock::Scaled`] loopt
//! mee met de echte tijd (voor tests via de hub). Lezen wacht nooit echt: wat er niet is,
//! komt niet (de driver ziet dan een time-out), dus tests blijven snel.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use nachtwacht_core::ephem::{last_deg, norm360, wrap180, Equatorial, Observer};

use super::protocol::{arrow_speed_deg_s, model_for, SIDEREAL_DEG_S};
use super::transport::Transport;
use crate::Result;

/// Hoe de klok van de nagebootste montering loopt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FakeClock {
    /// Alleen met [`FakeIoptron::advance`].
    Manual,
    /// Met de echte tijd mee, maal deze factor.
    Scaled(f64),
}

/// Een fout die de nagebootste montering op het eerstvolgende antwoord toepast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Onzin in plaats van het antwoord.
    Garbage,
    /// Alleen de eerste helft, zonder `#`.
    Truncated,
    /// Geen antwoord.
    Silence,
    /// Het antwoord komt pas na de time-out (vóór de volgende opdracht).
    Late,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    /// Naar een vaste hemelpositie, daarna volgen.
    Sky { ra: f64, dec: f64 },
    /// Naar de parkeerstand.
    Park,
    /// Naar de nulstand.
    Home,
}

/// De toestand van de nagebootste montering. Velden zijn openbaar zodat tests ze kunnen
/// klaarzetten en controleren (via [`FakeIoptron::state`]).
#[derive(Debug, Clone)]
pub struct FakeState {
    /// Antwoord op `:MountInfo#`.
    pub model: String,
    pub fw1: String,
    pub fw2: String,
    /// Baudrates waarop de montering antwoordt.
    pub bauds: Vec<u32>,
    /// Waarmee de poort nu open is.
    pub opened: Option<u32>,
    /// Alle geopende baudrates, in volgorde.
    pub open_log: Vec<u32>,
    /// Alle complete opdrachten zoals ontvangen, met `:` en `#`.
    pub log: Vec<String>,
    /// Fouten voor de volgende antwoorden.
    pub faults: VecDeque<Fault>,
    /// Snelheid van richten in graden per seconde.
    pub slew_speed_deg_s: f64,

    // klok (seconden sinds de start)
    pub clock: FakeClock,
    manual_s: f64,
    started: Instant,
    /// UTC van de montering bij tijd 0.
    pub utc0: DateTime<Utc>,
    pub utc_offset_min: i32,
    pub dst: bool,

    // plaats, in boogseconden zoals in het protocol
    pub lon_arcsec: i64,
    pub lat_arcsec: i64,
    pub north: bool,
    pub gps: u8,
    pub time_source: u8,

    // positie in graden (JNow)
    pub ra_deg: f64,
    pub dec_deg: f64,
    last_s: f64,
    pub target: (f64, f64),
    goal: Option<Goal>,
    /// Einde van een meridiaanwissel (seconden), zie [`FakeIoptron::begin_meridian_flip`].
    flip_until: Option<f64>,
    pub tracking: bool,
    pub tracking_rate: u8,
    pub custom_rate: u32,
    pub arrow_speed: u8,
    /// Pijlbeweging per as (RA, Dec): -1, 0 of 1.
    pub arrow: [i8; 2],
    pub parked: bool,
    pub at_home: bool,
    pub altitude_limit: i32,
    pub guide_rates: (u8, u8),
    pub meridian: (u8, u8),
    pub max_slew: u8,
    /// Ontvangen pulsen: (richting, ms).
    pub pulses: Vec<(char, u32)>,

    rx: Vec<u8>,
    out: VecDeque<u8>,
    late: Vec<u8>,
}

impl FakeState {
    fn now_s(&self) -> f64 {
        self.manual_s
            + match self.clock {
                FakeClock::Manual => 0.0,
                FakeClock::Scaled(k) => self.started.elapsed().as_secs_f64() * k,
            }
    }

    /// UTC volgens de klok van de montering.
    pub fn utc(&self) -> DateTime<Utc> {
        self.utc0 + chrono::Duration::microseconds((self.now_s() * 1e6) as i64)
    }

    fn local(&self) -> NaiveDateTime {
        let m = self.utc_offset_min as i64 + if self.dst { 60 } else { 0 };
        (self.utc() + chrono::Duration::minutes(m)).naive_utc()
    }

    fn set_local(&mut self, local: NaiveDateTime) {
        let m = self.utc_offset_min as i64 + if self.dst { 60 } else { 0 };
        let utc = (local - chrono::Duration::minutes(m)).and_utc();
        self.utc0 = utc - chrono::Duration::microseconds((self.now_s() * 1e6) as i64);
        self.time_source = 1;
    }

    pub fn lat_deg(&self) -> f64 {
        self.lat_arcsec as f64 / 3600.0
    }

    pub fn lon_deg(&self) -> f64 {
        self.lon_arcsec as f64 / 3600.0
    }

    /// Plaatselijke sterrentijd in graden.
    pub fn lst_deg(&self) -> f64 {
        last_deg(self.utc(), self.lon_deg())
    }

    fn observer(&self) -> Observer {
        Observer::new(self.lat_deg(), self.lon_deg(), 0.0)
    }

    fn alt_az(&self, ra: f64, dec: f64) -> (f64, f64) {
        let h = self.observer().horizontal(
            Equatorial {
                ra,
                dec,
                dist_km: 0.0,
            },
            self.utc(),
        );
        (h.alt, h.az)
    }

    /// Hemelpool van de eigen halfrond, op de meridiaan.
    fn pole(&self) -> (f64, f64) {
        let dec = if self.lat_arcsec >= 0 { 90.0 } else { -90.0 };
        (self.lst_deg(), dec)
    }

    pub fn slewing(&self) -> bool {
        self.goal.is_some()
    }

    fn flipping(&self) -> bool {
        self.flip_until.is_some_and(|t| self.now_s() < t)
    }

    /// Systeemstatus 0..7 zoals `:GLS#` hem meldt.
    pub fn system_status(&self) -> u8 {
        if self.flipping() {
            4
        } else if self.goal.is_some() {
            2
        } else if self.parked {
            6
        } else if self.at_home {
            7
        } else if self.tracking {
            1
        } else {
            0
        }
    }

    fn max_arrow(&self) -> f64 {
        model_for(&self.model).map_or(1440.0, |m| m.max_arrow)
    }

    /// Breng de positie bij tot nu.
    fn update(&mut self) {
        let now = self.now_s();
        let dt = (now - self.last_s).max(0.0);
        self.last_s = now;
        if dt == 0.0 {
            return;
        }
        if self.flip_until.is_some_and(|t| now >= t) {
            self.flip_until = None;
        }
        // niet volgen: de hemel draait onder de kijker door, RA loopt op
        if !self.tracking || self.goal.is_some() {
            self.ra_deg = norm360(self.ra_deg + SIDEREAL_DEG_S * dt);
        }
        if let Some(goal) = self.goal {
            let (gra, gdec) = match goal {
                Goal::Sky { ra, dec } => (ra, dec),
                Goal::Park | Goal::Home => self.pole(),
            };
            let step = self.slew_speed_deg_s * dt;
            let dra = wrap180(gra - self.ra_deg);
            let ddec = gdec - self.dec_deg;
            if dra.abs() <= step && ddec.abs() <= step {
                self.ra_deg = norm360(gra);
                self.dec_deg = gdec;
                self.goal = None;
                match goal {
                    Goal::Sky { .. } => self.tracking = true,
                    Goal::Park => {
                        self.parked = true;
                        self.tracking = false;
                    }
                    Goal::Home => {
                        self.at_home = true;
                        self.tracking = false;
                    }
                }
            } else {
                self.ra_deg = norm360(self.ra_deg + dra.clamp(-step, step));
                self.dec_deg += ddec.clamp(-step, step);
            }
        } else if self.arrow != [0, 0] {
            let v = arrow_speed_deg_s(self.arrow_speed, self.max_arrow()) * dt;
            self.ra_deg = norm360(self.ra_deg + self.arrow[0] as f64 * v);
            self.dec_deg = (self.dec_deg + self.arrow[1] as f64 * v).clamp(-90.0, 90.0);
        }
    }

    /// Een volledige opdracht (tussen `:` en `#`). `None`: geen antwoord.
    fn handle(&mut self, c: &str) -> Option<Vec<u8>> {
        self.update();
        let one = || Some(b"1".to_vec());
        let num = |s: &str, len: usize| -> Option<i64> {
            (s.len() == len && s.bytes().all(|b| b.is_ascii_digit()))
                .then(|| s.parse().ok())
                .flatten()
        };
        let snum = |s: &str, len: usize| -> Option<i64> {
            let (sg, rest) = s.split_at_checked(1)?;
            let v = num(rest, len)?;
            match sg {
                "+" => Some(v),
                "-" => Some(-v),
                _ => None,
            }
        };
        match c {
            "MountInfo" => return Some(self.model.clone().into_bytes()),
            "FW1" => return Some(format!("{}#", self.fw1).into_bytes()),
            "FW2" => return Some(format!("{}#", self.fw2).into_bytes()),
            "GLS" => {
                let lon = self.lon_arcsec;
                return Some(
                    format!(
                        "{}{:06}{:06}{}{}{}{}{}{}#",
                        if lon < 0 { '-' } else { '+' },
                        lon.abs(),
                        self.lat_arcsec + 324_000,
                        self.gps,
                        self.system_status(),
                        self.tracking_rate,
                        self.arrow_speed,
                        self.time_source,
                        u8::from(self.north)
                    )
                    .into_bytes(),
                );
            }
            "GLT" => {
                let l = self.local();
                let o = self.utc_offset_min;
                return Some(
                    format!(
                        "{}{:03}{}{}#",
                        if o < 0 { '-' } else { '+' },
                        o.abs(),
                        u8::from(self.dst),
                        l.format("%y%m%d%H%M%S")
                    )
                    .into_bytes(),
                );
            }
            "GEC" => {
                let dec = (self.dec_deg * 360_000.0).round() as i64;
                let ra = ((self.ra_deg / 15.0 * 3_600_000.0).round() as i64).rem_euclid(86_400_000);
                return Some(
                    format!(
                        "{}{:08}{:08}#",
                        if dec < 0 { '-' } else { '+' },
                        dec.abs(),
                        ra
                    )
                    .into_bytes(),
                );
            }
            "GAC" => {
                let (alt, az) = self.alt_az(self.ra_deg, self.dec_deg);
                let alt = (alt * 360_000.0).round() as i64;
                let az = ((az * 360_000.0).round() as i64).rem_euclid(129_600_000);
                return Some(
                    format!(
                        "{}{:08}{:09}#",
                        if alt < 0 { '-' } else { '+' },
                        alt.abs(),
                        az
                    )
                    .into_bytes(),
                );
            }
            "GSR" => return Some(format!("{}#", self.max_slew).into_bytes()),
            "GAL" => {
                let a = self.altitude_limit;
                return Some(
                    format!("{}{:02}#", if a < 0 { '-' } else { '+' }, a.abs()).into_bytes(),
                );
            }
            "AG" => {
                return Some(
                    format!("{:02}{:02}#", self.guide_rates.0, self.guide_rates.1).into_bytes(),
                )
            }
            "GMT" => {
                return Some(format!("{}{:02}#", self.meridian.0, self.meridian.1).into_bytes())
            }
            "MS" => {
                let (ra, dec) = self.target;
                let (alt, _) = self.alt_az(ra, dec);
                if self.parked || alt < self.altitude_limit as f64 {
                    return Some(b"0".to_vec());
                }
                self.goal = Some(Goal::Sky { ra, dec });
                self.at_home = false;
                self.arrow = [0, 0];
                return Some(b"1".to_vec());
            }
            "Q" => {
                self.goal = None;
                self.flip_until = None;
                return one();
            }
            "q" => {
                self.arrow = [0, 0];
                return one();
            }
            "qR" => {
                self.arrow[0] = 0;
                return one();
            }
            "qD" => {
                self.arrow[1] = 0;
                return one();
            }
            "CM" => {
                if self.goal.is_none() {
                    self.ra_deg = self.target.0;
                    self.dec_deg = self.target.1;
                }
                return one();
            }
            "MP1" => {
                if self.goal.is_some() {
                    return Some(b"0".to_vec());
                }
                if !self.parked {
                    self.goal = Some(Goal::Park);
                    self.at_home = false;
                    self.arrow = [0, 0];
                }
                return one();
            }
            "MP0" => {
                self.parked = false;
                return one();
            }
            "MH" => {
                self.goal = Some(Goal::Home);
                self.at_home = false;
                self.arrow = [0, 0];
                return one();
            }
            "SZP" => {
                self.at_home = true;
                return one();
            }
            "ST0" | "ST1" => {
                self.tracking = c == "ST1";
                if self.tracking {
                    self.at_home = false;
                }
                return one();
            }
            "mn" | "ms" | "me" | "mw" => {
                if !self.parked {
                    match c {
                        "mn" => self.arrow[1] = 1,
                        "ms" => self.arrow[1] = -1,
                        "me" => self.arrow[0] = 1,
                        _ => self.arrow[0] = -1,
                    }
                    self.at_home = false;
                }
                return None;
            }
            _ => {}
        }
        if let Some(rest) = c.strip_prefix("RT") {
            let n = num(rest, 1)?;
            if n > 4 {
                return None;
            }
            self.tracking_rate = n as u8;
            return one();
        }
        if let Some(rest) = c.strip_prefix("MSR") {
            let n = num(rest, 1)?;
            if !(7..=9).contains(&n) {
                return None;
            }
            self.max_slew = n as u8;
            return one();
        }
        if let Some(rest) = c.strip_prefix("SR") {
            let n = num(rest, 1)?;
            if !(1..=9).contains(&n) {
                return None;
            }
            self.arrow_speed = n as u8;
            return one();
        }
        if let Some(rest) = c.strip_prefix("SG") {
            self.utc_offset_min = snum(rest, 3)? as i32;
            return one();
        }
        if let Some(rest) = c.strip_prefix("SDS") {
            self.dst = match num(rest, 1)? {
                0 => false,
                1 => true,
                _ => return None,
            };
            return one();
        }
        if let Some(rest) = c.strip_prefix("SC") {
            num(rest, 6)?;
            let d = NaiveDate::parse_from_str(rest, "%y%m%d").ok()?;
            let local = self.local();
            self.set_local(d.and_time(local.time()));
            return one();
        }
        if let Some(rest) = c.strip_prefix("SL") {
            num(rest, 6)?;
            let t = NaiveTime::parse_from_str(rest, "%H%M%S").ok()?;
            let local = self.local();
            self.set_local(local.date().and_time(t));
            return one();
        }
        if let Some(rest) = c.strip_prefix("Sg") {
            let v = snum(rest, 6)?;
            if v.abs() > 648_000 {
                return None;
            }
            self.lon_arcsec = v;
            return one();
        }
        if let Some(rest) = c.strip_prefix("St") {
            let v = snum(rest, 6)?;
            if v.abs() > 324_000 {
                return None;
            }
            self.lat_arcsec = v;
            return one();
        }
        if let Some(rest) = c.strip_prefix("SHE") {
            self.north = match num(rest, 1)? {
                0 => false,
                1 => true,
                _ => return None,
            };
            return one();
        }
        if let Some(rest) = c.strip_prefix("SAL") {
            self.altitude_limit = snum(rest, 2)? as i32;
            return one();
        }
        if let Some(rest) = c.strip_prefix("RG") {
            num(rest, 4)?;
            self.guide_rates = (rest[..2].parse().ok()?, rest[2..].parse().ok()?);
            return one();
        }
        if let Some(rest) = c.strip_prefix("SMT") {
            num(rest, 3)?;
            let flip: u8 = rest[..1].parse().ok()?;
            if flip > 1 {
                return None;
            }
            self.meridian = (flip, rest[1..].parse().ok()?);
            return one();
        }
        if let Some(rest) = c.strip_prefix("Sr") {
            let ms = num(rest, 8)?;
            if ms > 86_400_000 {
                return None;
            }
            self.target.0 = ms as f64 / 3_600_000.0 * 15.0;
            return one();
        }
        if let Some(rest) = c.strip_prefix("Sd") {
            let v = snum(rest, 8)?;
            if v.abs() > 90 * 360_000 {
                return None;
            }
            self.target.1 = v as f64 / 360_000.0;
            return one();
        }
        if let Some(rest) = c.strip_prefix("RR") {
            self.custom_rate = num(rest, 5)? as u32;
            return one();
        }
        for (prefix, dir) in [("Mn", 'n'), ("Ms", 's'), ("Me", 'e'), ("Mw", 'w')] {
            if let Some(rest) = c.strip_prefix(prefix) {
                let ms = num(rest, 5)? as u32;
                let off =
                    self.guide_rates.0.max(1) as f64 / 100.0 * SIDEREAL_DEG_S * ms as f64 / 1000.0;
                match dir {
                    'n' => self.dec_deg = (self.dec_deg + off).min(90.0),
                    's' => self.dec_deg = (self.dec_deg - off).max(-90.0),
                    'e' => self.ra_deg = norm360(self.ra_deg + off),
                    _ => self.ra_deg = norm360(self.ra_deg - off),
                }
                self.pulses.push((dir, ms));
                return None;
            }
        }
        None
    }

    fn release_late(&mut self) {
        let late = std::mem::take(&mut self.late);
        self.out.extend(late);
    }

    fn receive(&mut self, data: &[u8]) {
        self.release_late();
        let answering = self.opened.is_some_and(|b| self.bauds.contains(&b));
        for &b in data {
            match b {
                b':' => {
                    self.rx.clear();
                    self.rx.push(b);
                }
                b'#' if !self.rx.is_empty() => {
                    let cmd = String::from_utf8_lossy(&self.rx[1..]).into_owned();
                    self.rx.clear();
                    self.log.push(format!(":{cmd}#"));
                    if !answering {
                        continue;
                    }
                    if let Some(ans) = self.handle(&cmd) {
                        self.emit(ans);
                    }
                }
                _ if !self.rx.is_empty() => {
                    self.rx.push(b);
                    if self.rx.len() > 64 {
                        self.rx.clear();
                    }
                }
                _ => {}
            }
        }
    }

    fn emit(&mut self, ans: Vec<u8>) {
        match self.faults.pop_front() {
            None => self.out.extend(ans),
            Some(Fault::Garbage) => {
                let n = ans.len().max(2);
                self.out.extend(std::iter::repeat_n(b'?', n - 1));
                self.out
                    .push_back(if ans.ends_with(b"#") { b'#' } else { b'x' });
            }
            Some(Fault::Truncated) => {
                let n = (ans.len() / 2).max(1).min(ans.len().saturating_sub(1));
                self.out.extend(&ans[..n]);
            }
            Some(Fault::Silence) => {}
            Some(Fault::Late) => self.late = ans,
        }
    }
}

/// De nagebootste montering. Klonen deelt dezelfde toestand: geef één kloon aan de driver en
/// houd er één om te sturen en te controleren.
#[derive(Clone)]
pub struct FakeIoptron {
    state: Arc<Mutex<FakeState>>,
}

impl Default for FakeIoptron {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeIoptron {
    /// Een CEM25P op 9600 baud in Amsterdam, in de nulstand, klok op de echte UTC, handmatige
    /// klok.
    pub fn new() -> Self {
        let lat_arcsec = (52.37 * 3600.0_f64).round() as i64;
        let lon_arcsec = (4.90 * 3600.0_f64).round() as i64;
        let utc0 = Utc::now();
        let mut s = FakeState {
            model: "0025".into(),
            fw1: "210105210105".into(),
            fw2: "210105210105".into(),
            bauds: vec![9600],
            opened: None,
            open_log: Vec::new(),
            log: Vec::new(),
            faults: VecDeque::new(),
            slew_speed_deg_s: 4.0,
            clock: FakeClock::Manual,
            manual_s: 0.0,
            started: Instant::now(),
            utc0,
            utc_offset_min: 60,
            dst: false,
            lon_arcsec,
            lat_arcsec,
            north: true,
            gps: 1,
            time_source: 2,
            ra_deg: 0.0,
            dec_deg: 90.0,
            last_s: 0.0,
            target: (0.0, 0.0),
            goal: None,
            flip_until: None,
            tracking: false,
            tracking_rate: 0,
            custom_rate: 10_000,
            arrow_speed: 9,
            arrow: [0, 0],
            parked: false,
            at_home: true,
            altitude_limit: 0,
            guide_rates: (50, 50),
            meridian: (0, 10),
            max_slew: 9,
            pulses: Vec::new(),
            rx: Vec::new(),
            out: VecDeque::new(),
            late: Vec::new(),
        };
        s.ra_deg = s.lst_deg();
        Self {
            state: Arc::new(Mutex::new(s)),
        }
    }

    /// Toegang tot de toestand (om klaar te zetten of te controleren). Brengt de positie
    /// eerst bij tot nu.
    pub fn state(&self) -> MutexGuard<'_, FakeState> {
        let mut g = self.state.lock().unwrap_or_else(|e| e.into_inner());
        g.update();
        g
    }

    /// Laat de handmatige klok doorlopen.
    pub fn advance(&self, d: Duration) {
        let mut g = self.state();
        g.manual_s += d.as_secs_f64();
        g.update();
    }

    pub fn set_clock(&self, clock: FakeClock) {
        let mut g = self.state();
        let now = g.now_s();
        g.manual_s = now;
        g.started = Instant::now();
        g.clock = clock;
        g.last_s = now;
    }

    /// Zet een fout klaar voor het volgende antwoord (meerdere: in volgorde).
    pub fn inject(&self, fault: Fault) {
        self.state().faults.push_back(fault);
    }

    /// Alle ontvangen opdrachten.
    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    pub fn clear_log(&self) {
        self.state().log.clear();
    }

    /// Begin een meridiaanwissel van deze duur: systeemstatus 4, daarna weer volgen.
    pub fn begin_meridian_flip(&self, d: Duration) {
        let mut g = self.state();
        let until = g.now_s() + d.as_secs_f64();
        g.flip_until = Some(until);
        g.tracking = true;
    }

    /// Zet de positie (graden, JNow), bv. om een test op een bepaalde uurhoek te beginnen.
    pub fn place(&self, ra_deg: f64, dec_deg: f64, tracking: bool) {
        let mut g = self.state();
        g.ra_deg = norm360(ra_deg);
        g.dec_deg = dec_deg;
        g.tracking = tracking;
        g.at_home = false;
        g.parked = false;
        g.goal = None;
    }
}

impl Transport for FakeIoptron {
    fn open(&mut self, baud: u32) -> Result<()> {
        let mut g = self.state();
        g.opened = Some(baud);
        g.open_log.push(baud);
        g.out.clear();
        g.late.clear();
        g.rx.clear();
        Ok(())
    }

    fn close(&mut self) {
        let mut g = self.state();
        g.opened = None;
        g.out.clear();
    }

    fn is_open(&self) -> bool {
        self.state().opened.is_some()
    }

    fn clear_input(&mut self) -> Result<()> {
        let mut g = self.state();
        g.release_late();
        g.out.clear();
        Ok(())
    }

    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.state().receive(data);
        Ok(())
    }

    fn read_until_hash(&mut self, max: usize, _timeout: Duration) -> Result<Vec<u8>> {
        let mut g = self.state();
        let mut v = Vec::new();
        while v.len() < max {
            let Some(b) = g.out.pop_front() else { break };
            v.push(b);
            if b == b'#' {
                break;
            }
        }
        Ok(v)
    }

    fn read_exact(&mut self, n: usize, _timeout: Duration) -> Result<Vec<u8>> {
        let mut g = self.state();
        let k = n.min(g.out.len());
        Ok(g.out.drain(..k).collect())
    }
}
