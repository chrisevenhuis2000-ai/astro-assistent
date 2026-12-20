//! Rekenwerk aan de hemel voor de sequencer: de momenten van de nacht, hoogte en uurhoek van
//! een doel, de maan, het flipmoment en het evalueren van [`Conditions`].
//!
//! Alles met de efemeriden van `nachtwacht-core` (Meeus), dezelfde als *Vannacht* en *Doelen*.

use chrono::{DateTime, Duration, FixedOffset, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use nachtwacht_core::astro::{horizon_alt, next_transit, night_for, sun_center_event};
use nachtwacht_core::ephem::{self, apparent_place, separation, Equatorial, Observer};
use nachtwacht_i18n::tr;

use crate::model::{Conditions, MoonRule, TimePoint, TimeRef};

/// Waarnemer en balkonhorizon.
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub lat_deg: f64,
    pub lon_deg: f64,
    pub elevation_m: f64,
    /// (azimut, hoogte)-paren zoals in de instellingen; leeg = geen.
    pub horizon: Vec<[f64; 2]>,
    /// Veiligheidsgrens van de montering (graden); geldt altijd.
    pub min_altitude_deg: f64,
}

impl Default for Site {
    fn default() -> Self {
        Self {
            lat_deg: 52.37,
            lon_deg: 4.90,
            elevation_m: 0.0,
            horizon: Vec::new(),
            min_altitude_deg: 10.0,
        }
    }
}

impl Site {
    /// Plaats en horizon uit de instellingen; de minimale hoogte zoals bij Apparatuur
    /// (`apparatuur.min_hoogte`, standaard 10°).
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        let l = s.location();
        let a = &s.data["apparatuur"];
        let horizon = if a["horizon_gebruiken"].as_bool().unwrap_or(true) {
            s.horizon()
        } else {
            Vec::new()
        };
        Self {
            lat_deg: l.lat,
            lon_deg: l.lon,
            elevation_m: l.elevation,
            horizon,
            min_altitude_deg: a["min_hoogte"].as_f64().unwrap_or(10.0),
        }
    }

    pub fn observer(&self) -> Observer {
        Observer::new(self.lat_deg, self.lon_deg, self.elevation_m)
    }

    /// Hoogte van de balkonhorizon in deze richting (0 zonder profiel).
    pub fn horizon_at(&self, az_deg: f64) -> f64 {
        horizon_alt(&self.horizon, az_deg)
    }

    /// Hoogte en azimut (graden) van een J2000-positie (uren, graden).
    pub fn alt_az(&self, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
        let h = self
            .observer()
            .horizontal(apparent_place(ra_h * 15.0, dec_deg, t), t);
        (h.alt, h.az)
    }

    /// Uurhoek (uren, −12..12; negatief = oost, nog voor de meridiaan) van een J2000-positie.
    pub fn hour_angle_h(&self, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> f64 {
        let eq = apparent_place(ra_h * 15.0, dec_deg, t);
        ephem::wrap180(ephem::last_deg(t, self.lon_deg) - eq.ra) / 15.0
    }

    /// Volgende doorgang door de meridiaan na `t` (of de laatste, als die minder dan 12 uur
    /// geleden was en `t` erna ligt: zie [`Site::meridian_near`]).
    pub fn next_meridian(&self, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> DateTime<Utc> {
        next_transit(&self.observer(), ra_h * 15.0, dec_deg, t)
    }

    /// De meridiaandoorgang die bij de uurhoek van nu hoort: al voorbij (uurhoek > 0) of nog
    /// te komen.
    pub fn meridian_near(&self, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> DateTime<Utc> {
        let ha = self.hour_angle_h(ra_h, dec_deg, t);
        t - secs(ha * 3600.0 / 1.002_737_909_35)
    }

    /// Hoogte van de maan (graden, middelpunt) en hoekafstand tot de positie.
    pub fn moon(&self, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> (f64, f64) {
        let o = self.observer();
        let m = o.moon_topocentric(t);
        let alt = o.horizontal(m, t).alt;
        let star = apparent_place(ra_h * 15.0, dec_deg, t);
        let sep = separation(star, Equatorial { dist_km: 0.0, ..m });
        (alt, sep)
    }

    /// Laagst toegestane hoogte in een richting: veiligheidsgrens, eigen grens en horizon.
    pub fn limit_at(&self, az_deg: f64, own_min: Option<f64>, use_horizon: bool) -> f64 {
        let mut l = self.min_altitude_deg;
        if let Some(m) = own_min {
            l = l.max(m);
        }
        if use_horizon && !self.horizon.is_empty() {
            l = l.max(self.horizon_at(az_deg));
        }
        l
    }
}

pub(crate) fn secs(s: f64) -> Duration {
    Duration::milliseconds((s * 1000.0).round() as i64)
}

/// De momenten van één nacht.
#[derive(Debug, Clone, PartialEq)]
pub struct NightTimes {
    /// Datum van de avond.
    pub date: NaiveDate,
    pub sunset: DateTime<Utc>,
    pub civil_dusk: Option<DateTime<Utc>>,
    pub nautical_dusk: Option<DateTime<Utc>>,
    pub astro_dusk: Option<DateTime<Utc>>,
    pub astro_dawn: Option<DateTime<Utc>>,
    pub nautical_dawn: Option<DateTime<Utc>>,
    pub civil_dawn: Option<DateTime<Utc>>,
    pub sunrise: DateTime<Utc>,
    /// Plaatselijke tijd = UTC + zoveel minuten (voor kloktijden).
    pub utc_offset_min: i32,
}

impl NightTimes {
    /// De nacht die begint op de avond van `date`, op deze plek. `utc_offset_min`: `None` = de
    /// tijdzone van deze computer (op die avond).
    pub fn compute(site: &Site, date: NaiveDate, utc_offset_min: Option<i32>) -> NightTimes {
        // plaatselijk middaguur (zonnetijd) in UTC
        let noon = Utc.from_utc_datetime(&date.and_hms_opt(12, 0, 0).expect("12:00"))
            - secs(site.lon_deg / 15.0 * 3600.0);
        let n = night_for(site.lat_deg, site.lon_deg, site.elevation_m, noon);
        let o = site.observer();
        let ev = |alt: f64, start: DateTime<Utc>, rising: bool| {
            sun_center_event(&o, alt, start, rising).filter(|t| {
                if rising {
                    *t <= n.sunrise + Duration::hours(1)
                } else {
                    *t >= n.sunset - Duration::hours(1) && *t < n.sunrise
                }
            })
        };
        let civil_dusk = ev(-6.0, noon, false);
        let nautical_dusk = ev(-12.0, noon, false);
        let astro_dusk = ev(-18.0, noon, false);
        let astro_dawn = astro_dusk.and_then(|d| ev(-18.0, d, true));
        let nautical_dawn = nautical_dusk.and_then(|d| ev(-12.0, d, true));
        let civil_dawn = civil_dusk.and_then(|d| ev(-6.0, d, true));
        let offset = utc_offset_min.unwrap_or_else(|| {
            Local
                .from_utc_datetime(&(n.sunset).naive_utc())
                .offset()
                .local_minus_utc()
                / 60
        });
        NightTimes {
            date,
            sunset: n.sunset,
            civil_dusk,
            nautical_dusk,
            astro_dusk,
            astro_dawn,
            nautical_dawn,
            civil_dawn,
            sunrise: n.sunrise,
            utc_offset_min: offset,
        }
    }

    /// De nacht waar `t` in valt: voor 12:00 plaatselijke zonnetijd hoort `t` bij de avond
    /// ervoor.
    pub fn date_for(site: &Site, t: DateTime<Utc>) -> NaiveDate {
        let solar = t + secs(site.lon_deg / 15.0 * 3600.0);
        let d = solar.date_naive();
        if solar.time() < NaiveTime::from_hms_opt(12, 0, 0).expect("12:00") {
            d.pred_opt().unwrap_or(d)
        } else {
            d
        }
    }

    /// Het moment van een referentie. Schemering die vannacht niet komt (zomer: nooit
    /// astronomisch donker) valt terug op de dichtstbijzijnde die wel komt, en anders op
    /// zonsondergang of -opkomst.
    pub fn moment(&self, r: TimeRef) -> DateTime<Utc> {
        match r {
            TimeRef::Clock => self.sunset,
            TimeRef::Sunset => self.sunset,
            TimeRef::CivilDusk => self.civil_dusk.unwrap_or(self.sunset),
            TimeRef::NauticalDusk => self
                .nautical_dusk
                .or(self.civil_dusk)
                .unwrap_or(self.sunset),
            TimeRef::AstronomicalDusk => self
                .astro_dusk
                .or(self.nautical_dusk)
                .or(self.civil_dusk)
                .unwrap_or(self.sunset),
            TimeRef::AstronomicalDawn => self
                .astro_dawn
                .or(self.nautical_dawn)
                .or(self.civil_dawn)
                .unwrap_or(self.sunrise),
            TimeRef::NauticalDawn => self
                .nautical_dawn
                .or(self.civil_dawn)
                .unwrap_or(self.sunrise),
            TimeRef::CivilDawn => self.civil_dawn.unwrap_or(self.sunrise),
            TimeRef::Sunrise => self.sunrise,
        }
    }

    /// Een tijdstip uit het plan als UTC. Kloktijden voor 12:00 horen bij de ochtend.
    /// `None` als een kloktijd onleesbaar is.
    pub fn resolve(&self, p: &TimePoint) -> Option<DateTime<Utc>> {
        let base = match p.reference {
            TimeRef::Clock => {
                let (h, m) = nachtwacht_imaging::night::parse_hm(p.clock.as_deref()?)?;
                let day = if h < 12 {
                    self.date.succ_opt()?
                } else {
                    self.date
                };
                let tz = FixedOffset::east_opt(self.utc_offset_min * 60)?;
                tz.from_local_datetime(&day.and_hms_opt(h, m, 0)?)
                    .single()?
                    .with_timezone(&Utc)
            }
            r => self.moment(r),
        };
        Some(base + secs(p.offset_min * 60.0))
    }

    /// Een UTC-moment als plaatselijke kloktijd "HH:MM".
    pub fn local_hm(&self, t: DateTime<Utc>) -> String {
        let tz = FixedOffset::east_opt(self.utc_offset_min * 60)
            .unwrap_or_else(|| FixedOffset::east_opt(0).expect("0"));
        t.with_timezone(&tz).format("%H:%M").to_string()
    }

    /// Uren echt donker (astronomisch), 0 als het niet donker wordt.
    pub fn dark_hours(&self) -> f64 {
        match (self.astro_dusk, self.astro_dawn) {
            (Some(a), Some(b)) => (b - a).num_seconds() as f64 / 3600.0,
            _ => 0.0,
        }
    }
}

/// Uitkomst van het toetsen van voorwaarden op één moment.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Alles klopt.
    Ok,
    /// Nu niet, maar mogelijk later (met de reden en, als bekend, wanneer wel).
    NotYet {
        reason: String,
        from: Option<DateTime<Utc>>,
    },
    /// Vannacht niet meer.
    Over { reason: String },
}

impl Verdict {
    pub fn is_ok(&self) -> bool {
        matches!(self, Verdict::Ok)
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Verdict::Ok => None,
            Verdict::NotYet { reason, .. } | Verdict::Over { reason } => Some(reason),
        }
    }
}

/// Toets de hemelvoorwaarden (tijd, hoogte, horizon, uurhoek, maan) van `c` voor een veld op
/// tijdstip `t`. Tellers (rondes, integratie, volgend doel) toetst de engine zelf.
/// `default_min_alt` geldt als het blok geen eigen minimale hoogte heeft.
pub fn check(
    c: &Conditions,
    site: &Site,
    night: &NightTimes,
    ra_h: f64,
    dec_deg: f64,
    t: DateTime<Utc>,
    default_min_alt: f64,
) -> Verdict {
    if let Some(after) = c.after.as_ref().and_then(|p| night.resolve(p)) {
        if t < after {
            return Verdict::NotYet {
                reason: tr!("pas vanaf {t}", t = night.local_hm(after)),
                from: Some(after),
            };
        }
    }
    if let Some(until) = c.until.as_ref().and_then(|p| night.resolve(p)) {
        if t >= until {
            return Verdict::Over {
                reason: tr!("na {t}", t = night.local_hm(until)),
            };
        }
    }
    let (alt, az) = site.alt_az(ra_h, dec_deg, t);
    let lim = site.limit_at(
        az,
        Some(c.min_altitude_deg.unwrap_or(default_min_alt)),
        c.above_horizon,
    );
    if alt < lim {
        // komt het vannacht nog boven de grens?
        let from = rises_above(
            c,
            site,
            (ra_h, dec_deg),
            (t, night.moment(TimeRef::Sunrise)),
            default_min_alt,
        );
        let reason = tr!(
            "staat op {a}° (grens {l}°)",
            a = format!("{alt:.1}"),
            l = format!("{lim:.1}")
        );
        return if from.is_some() {
            Verdict::NotYet { reason, from }
        } else {
            Verdict::Over { reason }
        };
    }
    if let Some(w) = c.hour_angle {
        let ha = site.hour_angle_h(ra_h, dec_deg, t);
        if ha < w.from_h {
            let wait = (w.from_h - ha) * 3600.0 / 1.002_737_909_35;
            return Verdict::NotYet {
                reason: tr!(
                    "uurhoek {h} u, pas vanaf {f} u",
                    h = format!("{ha:+.2}"),
                    f = format!("{:+.2}", w.from_h)
                ),
                from: Some(t + secs(wait)),
            };
        }
        if ha > w.to_h {
            return Verdict::Over {
                reason: tr!(
                    "uurhoek {h} u, voorbij {e} u",
                    h = format!("{ha:+.2}"),
                    e = format!("{:+.2}", w.to_h)
                ),
            };
        }
    }
    if let Some(rule) = &c.moon {
        let (malt, sep) = site.moon(ra_h, dec_deg, t);
        let up = malt > -0.5;
        let bad = match rule {
            MoonRule::Down => up.then(|| tr!("de maan is op").to_string()),
            MoonRule::Up => (!up).then(|| tr!("de maan is onder").to_string()),
            MoonRule::MinSeparation { min_deg } => (up && sep < *min_deg).then(|| {
                tr!(
                    "de maan staat {s}° van het doel (minstens {m}°)",
                    s = format!("{sep:.0}"),
                    m = format!("{min_deg:.0}")
                )
            }),
        };
        if let Some(reason) = bad {
            return Verdict::NotYet { reason, from: None };
        }
    }
    Verdict::Ok
}

/// Eerste moment (stappen van 5 minuten, tot `until`) waarop de hoogte boven de grens komt.
fn rises_above(
    c: &Conditions,
    site: &Site,
    (ra_h, dec_deg): (f64, f64),
    (t, until): (DateTime<Utc>, DateTime<Utc>),
    default_min_alt: f64,
) -> Option<DateTime<Utc>> {
    let mut u = t + Duration::minutes(5);
    while u <= until {
        let (alt, az) = site.alt_az(ra_h, dec_deg, u);
        let lim = site.limit_at(
            az,
            Some(c.min_altitude_deg.unwrap_or(default_min_alt)),
            c.above_horizon,
        );
        if alt >= lim {
            return Some(u);
        }
        u += Duration::minutes(5);
    }
    None
}

/// Het eerste moment vanaf `from` (stappen van `step`, tot `until`) waarop de voorwaarden
/// gelden; `None` als dat vannacht niet gebeurt.
pub fn first_ok(
    c: &Conditions,
    site: &Site,
    night: &NightTimes,
    (ra_h, dec_deg): (f64, f64),
    (from, until): (DateTime<Utc>, DateTime<Utc>),
    default_min_alt: f64,
) -> Option<DateTime<Utc>> {
    let mut t = from;
    while t <= until {
        match check(c, site, night, ra_h, dec_deg, t, default_min_alt) {
            Verdict::Ok => return Some(t),
            Verdict::Over { .. } => return None,
            Verdict::NotYet { from: Some(f), .. } if f > t => {
                t = f.min(until.max(t + Duration::minutes(1)));
                if t > until {
                    return None;
                }
                continue;
            }
            Verdict::NotYet { .. } => {}
        }
        t += Duration::minutes(5);
    }
    None
}

/// Het eerste moment na `from` waarop de voorwaarden niet meer gelden (stappen van 5
/// minuten), begrensd op `until`.
pub fn last_ok(
    c: &Conditions,
    site: &Site,
    night: &NightTimes,
    (ra_h, dec_deg): (f64, f64),
    (from, until): (DateTime<Utc>, DateTime<Utc>),
    default_min_alt: f64,
) -> DateTime<Utc> {
    let mut t = from;
    while t < until {
        if !check(c, site, night, ra_h, dec_deg, t, default_min_alt).is_ok() {
            return t;
        }
        t += Duration::minutes(5);
    }
    until
}

/// Het flipmoment voor een doel: de meridiaandoorgang die bij `t` hoort (uurhoek tussen −12
/// en +12 uur) plus de minuten van de instelling.
pub fn flip_time(
    site: &Site,
    ra_h: f64,
    dec_deg: f64,
    t: DateTime<Utc>,
    minutes_past: f64,
) -> DateTime<Utc> {
    site.meridian_near(ra_h, dec_deg, t) + secs(minutes_past * 60.0)
}

/// Is het nu, vanuit de stand van de uurhoek, de oostkant (voor de meridiaan)? Dan komt er
/// nog een flip.
pub fn before_meridian(site: &Site, ra_h: f64, dec_deg: f64, t: DateTime<Utc>) -> bool {
    site.hour_angle_h(ra_h, dec_deg, t) < 0.0
}
