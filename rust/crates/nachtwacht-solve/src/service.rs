//! Oplossen vanuit de apparatuur: de dienst die het tabblad Apparatuur, de CLI en (straks) de
//! sequencer gebruiken.
//!
//! - [`SolveSettings`]: de instellingen (`settings.json` → `apparatuur.platesolve`), met de
//!   standaardwaarden en de redenen ervoor.
//! - [`SolveService`]: lost een opname op met hints uit de montering (JNow → J2000) en de
//!   optiek (schaal), houdt een geschiedenis bij en maakt de gegevens voor de overlay
//!   (gekoppelde sterren).
//! - [`check_sync`] en [`sync_to`]: de bewaking rond "Synchroniseer montering".
//!
//! Waarom hier en niet in `nachtwacht-devices`: de solver hangt al af van de apparatuur
//! (`Frame`, `DeviceHub`, de simulatorhemel). Een dienst in `nachtwacht-devices` die de solver
//! aanroept zou een kringafhankelijkheid geven; zo blijft de richting één kant op:
//! `devices ← solve ← app/cli`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use nachtwacht_devices::manager::{Activity, DeviceHub, HubSnapshot};
use nachtwacht_devices::{Equinox, Frame, MountStatus};
use nachtwacht_i18n::tr;
use serde_json::{json, Value};

use crate::coords::{self, Offset};
use crate::prepare::{field_from_frame, PrepareOptions};
use crate::solver::{solve, Hints, PositionHint, ScaleHint, Solution, SolveOptions, StarField};
use crate::{CancelToken, ProgressFn, SolveError, StarCatalog};

/// Zoveel oplossingen bewaart de geschiedenis.
pub const HISTORY_LEN: usize = 50;

/// Hoe centreren de afwijking wegwerkt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CentreMethod {
    /// Sync op de opgeloste positie en opnieuw naar het doel richten (zoals NINA standaard
    /// doet). Verbetert ook het richten naar het volgende doel in de buurt.
    #[default]
    Sync,
    /// Naar een verschoven positie richten zonder sync: het model van de montering blijft
    /// onaangeroerd.
    Offset,
}

impl CentreMethod {
    pub fn key(self) -> &'static str {
        match self {
            CentreMethod::Sync => "sync",
            CentreMethod::Offset => "verschuiven",
        }
    }

    pub fn from_key(s: &str) -> Option<Self> {
        match s {
            "sync" => Some(CentreMethod::Sync),
            "verschuiven" | "offset" => Some(CentreMethod::Offset),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CentreMethod::Sync => tr!("Sync en opnieuw richten"),
            CentreMethod::Offset => tr!("Verschoven richten, zonder sync"),
        }
    }
}

/// Instellingen voor oplossen, sync en centreren.
#[derive(Debug, Clone, PartialEq)]
pub struct SolveSettings {
    /// Zo ver (graden) mag het echte midden van de positie van de montering liggen. 5°: ruim
    /// voor een slecht uitgelijnde montering, klein genoeg om snel te zijn.
    pub radius_deg: f64,
    /// Langste zoektijd in seconden.
    pub timeout_s: f64,
    /// Na een vergeefse zoektocht rond de montering de hele hemel afzoeken.
    pub blind_fallback: bool,
    /// Beeld verkleinen voor het zoeken van sterren (0 = automatisch).
    pub downsample: usize,
    /// Hoe ver de pixelschaal van de optiek uit de instellingen mag afwijken (0,1 = 10 %).
    pub scale_tolerance: f64,
    /// Belichtingstijd voor een oplosopname (s). 5 s: genoeg sterren bij 731 mm en f/4,8,
    /// kort genoeg om centreren vlot te houden.
    pub exposure_s: f64,
    pub bin: u8,
    /// Centreren is klaar binnen deze afstand (″). 30″ is 16 pixels bij 1,85″/px: onzichtbaar
    /// voor de kadrering en haalbaar voor een gewone montering zonder dat hij achter speling
    /// en periodieke fout aan gaat jagen.
    pub centre_tolerance_arcsec: f64,
    /// Hoogstens zoveel opnames (pogingen) bij centreren.
    pub centre_attempts: u32,
    pub centre_method: CentreMethod,
    /// Wachten na richten voordat de oplosopname begint (s): trillingen uitdempen.
    pub settle_s: f64,
    /// Sync weigeren (of om bevestiging vragen) als de opgeloste positie verder dan dit van
    /// de montering ligt (graden).
    pub sync_limit_deg: f64,
}

impl Default for SolveSettings {
    fn default() -> Self {
        Self {
            radius_deg: 5.0,
            timeout_s: 60.0,
            blind_fallback: true,
            downsample: 0,
            scale_tolerance: 0.10,
            exposure_s: 5.0,
            bin: 1,
            centre_tolerance_arcsec: 30.0,
            centre_attempts: 5,
            centre_method: CentreMethod::Sync,
            settle_s: 2.0,
            sync_limit_deg: 5.0,
        }
    }
}

impl SolveSettings {
    /// Uit `apparatuur.platesolve`; ontbrekende of rare waarden worden de standaard.
    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let f = |k: &str, def: f64, lo: f64, hi: f64| {
            v[k].as_f64()
                .filter(|x| x.is_finite())
                .map(|x| x.clamp(lo, hi))
                .unwrap_or(def)
        };
        Self {
            radius_deg: f("zoekstraal", d.radius_deg, 0.5, 90.0),
            timeout_s: f("tijdslimiet", d.timeout_s, 5.0, 600.0),
            blind_fallback: v["blind"].as_bool().unwrap_or(d.blind_fallback),
            downsample: f("verkleinen", 0.0, 0.0, 8.0) as usize,
            scale_tolerance: f("schaaltolerantie", d.scale_tolerance, 0.01, 0.5),
            exposure_s: f("belichting", d.exposure_s, 0.1, 120.0),
            bin: f("bin", 1.0, 1.0, 4.0) as u8,
            centre_tolerance_arcsec: f(
                "centreren_tolerantie",
                d.centre_tolerance_arcsec,
                2.0,
                3600.0,
            ),
            centre_attempts: f("centreren_pogingen", d.centre_attempts as f64, 1.0, 20.0) as u32,
            centre_method: v["centreren_methode"]
                .as_str()
                .and_then(CentreMethod::from_key)
                .unwrap_or(d.centre_method),
            settle_s: f("wachttijd", d.settle_s, 0.0, 60.0),
            sync_limit_deg: f("sync_grens", d.sync_limit_deg, 0.1, 180.0),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "zoekstraal": self.radius_deg,
            "tijdslimiet": self.timeout_s,
            "blind": self.blind_fallback,
            "verkleinen": self.downsample,
            "schaaltolerantie": self.scale_tolerance,
            "belichting": self.exposure_s,
            "bin": self.bin,
            "centreren_tolerantie": self.centre_tolerance_arcsec,
            "centreren_pogingen": self.centre_attempts,
            "centreren_methode": self.centre_method.key(),
            "wachttijd": self.settle_s,
            "sync_grens": self.sync_limit_deg,
        })
    }

    /// Opties voor de solver met deze instellingen.
    pub fn solve_options(
        &self,
        cancel: &CancelToken,
        progress: Option<ProgressFn>,
    ) -> SolveOptions {
        SolveOptions {
            timeout: Duration::from_secs_f64(self.timeout_s.max(1.0)),
            blind_fallback: self.blind_fallback,
            downsample: self.downsample,
            cancel: cancel.clone(),
            progress,
            ..SolveOptions::default()
        }
    }
}

/// Brandpuntsafstand en pixelgrootte uit de instellingen (0 = onbekend).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OpticsHint {
    pub focal_mm: f64,
    pub pixel_um: f64,
}

impl OpticsHint {
    pub fn from_settings(s: &nachtwacht_core::settings::Settings) -> Self {
        let o = s.optics();
        Self {
            focal_mm: o.focal_length_mm,
            pixel_um: o.pixel_um,
        }
    }

    /// Pixelgrootte: wat de camera meldt, anders de instellingen.
    pub fn pixel_for(&self, frame: &Frame) -> f64 {
        if frame.pixel_um.0 > 0.0 {
            frame.pixel_um.0
        } else {
            self.pixel_um
        }
    }

    /// Schaalhint voor dit beeld (met binning), als brandpunt en pixel bekend zijn.
    pub fn scale_hint(&self, frame: &Frame, tolerance: f64) -> Option<ScaleHint> {
        let px = self.pixel_for(frame);
        (self.focal_mm > 0.0 && px > 0.0).then(|| {
            ScaleHint::from_optics(self.focal_mm, px, frame.bin.max(1) as u32)
                .with_tolerance(tolerance)
        })
    }

    /// Brandpuntsafstand die bij een gemeten schaal hoort (mm), met de pixel van dit beeld.
    pub fn implied_focal_mm(&self, frame: &Frame, scale_arcsec: f64) -> Option<f64> {
        let px = self.pixel_for(frame) * frame.bin.max(1) as f64;
        (px > 0.0 && scale_arcsec > 0.0).then(|| 206.264_806 * px / scale_arcsec)
    }
}

/// Positie van de montering in J2000 (graden) op tijdstip `t`: van de dag (JNow) omgerekend,
/// of zoals hij is als de montering J2000 meldt.
pub fn mount_j2000(status: &MountStatus, t: DateTime<Utc>) -> (f64, f64) {
    if status.equinox == Equinox::J2000 {
        (status.ra_h * 15.0, status.dec_deg)
    } else {
        coords::jnow_to_j2000(status.ra_h * 15.0, status.dec_deg, t)
    }
}

/// Eén ster voor de overlay, in pixels van het volle beeld.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayStar {
    pub x: f64,
    pub y: f64,
    /// Gekoppeld aan een catalogusster.
    pub matched: bool,
    /// Magnitude van de gekoppelde catalogusster.
    pub mag: Option<f32>,
}

/// Een geslaagde oplossing met alles wat de interface en de sequencer erover willen weten.
#[derive(Debug, Clone)]
pub struct SolveRecord {
    /// Begin van de opname.
    pub time: DateTime<Utc>,
    pub solution: Solution,
    /// Waar de montering stond (J2000, graden), als die bekend was.
    pub mount: Option<(f64, f64)>,
    /// Van de montering naar het opgeloste midden.
    pub mount_offset: Option<Offset>,
    /// Hele duur: sterren zoeken plus oplossen.
    pub duration: Duration,
    /// Brandpuntsafstand die bij de gemeten schaal hoort, en die uit de instellingen.
    pub focal_implied_mm: Option<f64>,
    pub focal_setting_mm: f64,
    /// Sterren in het beeld (helderste eerst) voor de overlay.
    pub stars: Vec<OverlayStar>,
    /// Naam van de catalogus ("simulator", bestandsnaam).
    pub catalog: String,
    /// Beeldgrootte in pixels.
    pub size: (u32, u32),
    /// Waar het beeld is bewaard, als dat bekend is (om de WCS erin te zetten).
    pub saved: Option<std::path::PathBuf>,
}

impl SolveRecord {
    /// Midden als schijnbare plaats van de dag (op het tijdstip van de opname), graden.
    pub fn centre_jnow(&self) -> (f64, f64) {
        self.solution.center_jnow(self.time)
    }

    /// Verschil tussen gemeten en ingestelde brandpuntsafstand, als fractie (0,03 = 3 %).
    pub fn focal_mismatch(&self) -> Option<f64> {
        let f = self.focal_implied_mm?;
        (self.focal_setting_mm > 0.0).then(|| f / self.focal_setting_mm - 1.0)
    }

    /// Aantal gekoppelde sterren in de overlay.
    pub fn matched_overlay(&self) -> usize {
        self.stars.iter().filter(|s| s.matched).count()
    }
}

/// Een regel in de geschiedenis: gelukt of niet.
#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub time: DateTime<Utc>,
    pub duration: Duration,
    pub result: Result<Arc<SolveRecord>, String>,
}

/// Lost opnames op tegen één catalogus en onthoudt de uitkomsten. `Send + Sync`: deel hem
/// met een `Arc` tussen interface, werkthreads en sequencer.
pub struct SolveService {
    catalog: Arc<dyn StarCatalog>,
    history: Mutex<VecDeque<HistoryEntry>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl SolveService {
    pub fn new(catalog: Arc<dyn StarCatalog>) -> Self {
        Self {
            catalog,
            history: Mutex::new(VecDeque::new()),
        }
    }

    pub fn catalog(&self) -> &Arc<dyn StarCatalog> {
        &self.catalog
    }

    /// Alle bewaarde uitkomsten, oudste eerst.
    pub fn history(&self) -> Vec<HistoryEntry> {
        lock(&self.history).iter().cloned().collect()
    }

    /// De laatste geslaagde oplossing.
    pub fn last(&self) -> Option<Arc<SolveRecord>> {
        lock(&self.history)
            .iter()
            .rev()
            .find_map(|e| e.result.as_ref().ok().cloned())
    }

    fn remember(&self, e: HistoryEntry) {
        let mut h = lock(&self.history);
        h.push_back(e);
        while h.len() > HISTORY_LEN {
            h.pop_front();
        }
    }

    /// Los een opname op. `mount`: waar de montering stond (J2000, graden), voor de
    /// positiehint en de afwijking; zonder positie (of met `radius_deg` ≥ 90) wordt blind
    /// gezocht.
    pub fn solve_frame(
        &self,
        frame: &Frame,
        mount: Option<(f64, f64)>,
        optics: &OpticsHint,
        settings: &SolveSettings,
        opts: &SolveOptions,
    ) -> Result<Arc<SolveRecord>, SolveError> {
        let t0 = Instant::now();
        let r = self.solve_inner(frame, mount, optics, settings, opts, t0);
        let entry = HistoryEntry {
            time: frame.start,
            duration: t0.elapsed(),
            result: r.as_ref().map(|r| r.clone()).map_err(|e| e.to_string()),
        };
        // afbreken is geen uitkomst om te onthouden
        if !matches!(r, Err(SolveError::Cancelled)) {
            self.remember(entry);
        }
        r
    }

    fn solve_inner(
        &self,
        frame: &Frame,
        mount: Option<(f64, f64)>,
        optics: &OpticsHint,
        settings: &SolveSettings,
        opts: &SolveOptions,
        t0: Instant,
    ) -> Result<Arc<SolveRecord>, SolveError> {
        let field = field_from_frame(
            frame,
            &PrepareOptions {
                downsample: opts.downsample,
                max_stars: opts.max_stars,
                ..PrepareOptions::default()
            },
        )?;
        let hints = Hints {
            position: mount.map(|(ra, dec)| PositionHint {
                ra_deg: ra,
                dec_deg: dec,
                radius_deg: settings.radius_deg,
            }),
            scale: optics.scale_hint(frame, settings.scale_tolerance),
        };
        let mut o = opts.clone();
        if o.epoch_year.is_none() {
            o.epoch_year = Some(coords::julian_year(frame.start));
        }
        let sol = solve(&field, &hints, self.catalog.as_ref(), &o)?;
        let stars = overlay_stars(&field, &sol, self.catalog.as_ref(), o.epoch_year);
        Ok(Arc::new(SolveRecord {
            time: frame.start,
            mount_offset: mount.map(|m| coords::offset(m, (sol.ra_deg, sol.dec_deg))),
            mount,
            duration: t0.elapsed(),
            focal_implied_mm: optics.implied_focal_mm(frame, sol.scale_arcsec),
            focal_setting_mm: optics.focal_mm,
            stars,
            catalog: self.catalog.name(),
            size: (frame.width, frame.height),
            saved: None,
            solution: sol,
        }))
    }

    /// Los de opname op met de positie van de montering uit de hub als hint (JNow → J2000
    /// op het tijdstip van de opname).
    pub fn solve_current(
        &self,
        hub: &DeviceHub,
        frame: &Frame,
        optics: &OpticsHint,
        settings: &SolveSettings,
        opts: &SolveOptions,
    ) -> Result<Arc<SolveRecord>, SolveError> {
        let snap = hub.snapshot();
        let mount = snap
            .mount
            .as_ref()
            .and_then(|m| m.status.as_ref())
            .map(|st| mount_j2000(st, frame.start));
        self.solve_frame(frame, mount, optics, settings, opts)
    }

    /// Zet een bewaard pad bij de laatste oplossing (voor de WCS in het bestand).
    pub fn set_saved(&self, time: DateTime<Utc>, path: std::path::PathBuf) {
        let mut h = lock(&self.history);
        if let Some(e) = h.iter_mut().rev().find(|e| e.time == time) {
            if let Ok(r) = &mut e.result {
                let mut r2 = (**r).clone();
                r2.saved = Some(path);
                *r = Arc::new(r2);
            }
        }
    }
}

/// Sterren uit het beeld met een vlag "gekoppeld": een catalogusster ligt binnen een paar
/// pixels van waar de oplossing hem verwacht.
fn overlay_stars(
    field: &StarField,
    sol: &Solution,
    cat: &dyn StarCatalog,
    epoch: Option<f64>,
) -> Vec<OverlayStar> {
    let (w, h) = (field.width as f64, field.height as f64);
    let radius = (w.hypot(h) / 2.0) * sol.scale_arcsec / 3600.0 * 1.02;
    let limit = cat.faintest_mag().min(14.0);
    let stars = cat
        .stars_in_cone_at(
            sol.ra_deg,
            sol.dec_deg,
            radius,
            limit,
            epoch.unwrap_or(crate::J2000_YEAR),
        )
        .unwrap_or_default();
    let proj: Vec<(f64, f64, f32)> = stars
        .iter()
        .filter_map(|s| {
            sol.sky_to_pixel(s.ra_deg, s.dec_deg)
                .filter(|(x, y)| *x > -5.0 && *y > -5.0 && *x < w + 5.0 && *y < h + 5.0)
                .map(|(x, y)| (x, y, s.mag))
        })
        .collect();
    let tol = (2.5 * sol.rms_arcsec / sol.scale_arcsec.max(1e-6)).clamp(2.0, 6.0);
    let mut list: Vec<_> = field.stars.iter().collect();
    list.sort_by(|a, b| b.flux.total_cmp(&a.flux));
    list.into_iter()
        .take(200)
        .map(|s| {
            let best = proj
                .iter()
                .map(|p| ((p.0 - s.x).hypot(p.1 - s.y), p.2))
                .filter(|(d, _)| *d <= tol)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            OverlayStar {
                x: s.x,
                y: s.y,
                matched: best.is_some(),
                mag: best.map(|b| b.1),
            }
        })
        .collect()
}

// ───────────────────────────── Sync ─────────────────────────────

/// Waarom een sync niet (zonder meer) mag.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncRefusal {
    NoMount,
    Parked,
    CannotSync,
    Slewing,
    Guiding,
    /// De montering is sinds de opname bewogen (″).
    MovedSinceExposure {
        arcsec: f64,
    },
    /// Verder weg dan de grens: alleen na bevestiging.
    TooFar {
        offset_deg: f64,
        limit_deg: f64,
    },
}

impl SyncRefusal {
    /// Mag de gebruiker hem toch doorzetten (na bevestiging)?
    pub fn confirmable(&self) -> bool {
        matches!(self, SyncRefusal::TooFar { .. })
    }
}

impl std::fmt::Display for SyncRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            SyncRefusal::NoMount => tr!("Geen montering verbonden.").to_string(),
            SyncRefusal::Parked => {
                tr!("De montering is geparkeerd; sync heeft dan geen zin.").to_string()
            }
            SyncRefusal::CannotSync => tr!("Deze montering kan niet synchroniseren.").to_string(),
            SyncRefusal::Slewing => {
                tr!("De montering beweegt nog; sync pas als hij stilstaat.").to_string()
            }
            SyncRefusal::Guiding => tr!(
                "PHD2 is aan het geleiden. Stop het geleiden eerst: een sync tijdens het geleiden verschuift de geleidester."
            )
            .to_string(),
            SyncRefusal::MovedSinceExposure { arcsec } => tr!(
                "De montering is sinds de opname {a}′ bewogen; de oplossing geldt niet meer. Maak een nieuwe opname.",
                a = format!("{:.1}", arcsec / 60.0)
            ),
            SyncRefusal::TooFar {
                offset_deg,
                limit_deg,
            } => tr!(
                "De opgeloste positie ligt {a}° van waar de montering denkt te staan (grens {b}°). Klopt de tijd en plaats in de montering?",
                a = format!("{offset_deg:.1}"),
                b = format!("{limit_deg:.1}")
            ),
        };
        f.write_str(&s)
    }
}

/// Mag de montering nu gesynchroniseerd worden op deze oplossing? `guiding`: PHD2 geleidt
/// (of kalibreert). Geeft de afstand van montering tot oplossing.
pub fn check_sync(
    snap: &HubSnapshot,
    rec: &SolveRecord,
    limit_deg: f64,
    guiding: bool,
) -> Result<Offset, SyncRefusal> {
    let Some(m) = snap.mount.as_ref() else {
        return Err(SyncRefusal::NoMount);
    };
    let Some(st) = m.status.as_ref() else {
        return Err(SyncRefusal::NoMount);
    };
    if st.parked {
        return Err(SyncRefusal::Parked);
    }
    if m.caps.as_ref().is_some_and(|c| !c.can_sync) {
        return Err(SyncRefusal::CannotSync);
    }
    if st.slewing
        || matches!(
            m.state.activity,
            Activity::Slewing { .. } | Activity::MovingAxis
        )
    {
        return Err(SyncRefusal::Slewing);
    }
    if guiding {
        return Err(SyncRefusal::Guiding);
    }
    // omrekenen naar J2000 op het tijdstip van de opname, net als `rec.mount`: zo meet het
    // verschil alleen beweging (de precessie sinds de opname is verwaarloosbaar) en hangt het
    // niet af van de systeemklok (de simulator kan op een andere tijd lopen)
    let now = mount_j2000(st, rec.time);
    if let Some(then) = rec.mount {
        let moved = coords::separation_deg(then.0, then.1, now.0, now.1) * 3600.0;
        // de montering volgt: J2000 blijft gelijk; meer dan 2′ is echt bewogen
        if moved > 120.0 {
            return Err(SyncRefusal::MovedSinceExposure { arcsec: moved });
        }
    }
    let off = coords::offset(now, (rec.solution.ra_deg, rec.solution.dec_deg));
    let deg = off.separation_arcsec / 3600.0;
    if deg > limit_deg {
        return Err(SyncRefusal::TooFar {
            offset_deg: deg,
            limit_deg,
        });
    }
    Ok(off)
}

/// Synchroniseer de montering op het opgeloste midden (J2000; de hub rekent om naar het
/// stelsel van de montering). Met `force` mag een [`SyncRefusal::TooFar`] toch (na
/// bevestiging door de gebruiker); andere weigeringen nooit.
pub fn sync_to(
    hub: &DeviceHub,
    rec: &SolveRecord,
    limit_deg: f64,
    guiding: bool,
    force: bool,
) -> Result<Offset, String> {
    let snap = hub.snapshot();
    let off = match check_sync(&snap, rec, limit_deg, guiding) {
        Ok(o) => o,
        Err(e) if force && e.confirmable() => {
            let st = snap
                .mount
                .and_then(|m| m.status)
                .ok_or_else(|| e.to_string())?;
            coords::offset(
                mount_j2000(&st, rec.time),
                (rec.solution.ra_deg, rec.solution.dec_deg),
            )
        }
        Err(e) => return Err(e.to_string()),
    };
    hub.sync_and_wait(
        rec.solution.ra_deg / 15.0,
        rec.solution.dec_deg,
        Duration::from_secs(30),
    )
    .map_err(|e| e.to_string())?;
    Ok(off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_json_and_clamp_nonsense() {
        let s = SolveSettings {
            radius_deg: 12.0,
            centre_tolerance_arcsec: 45.0,
            centre_method: CentreMethod::Offset,
            sync_limit_deg: 2.5,
            ..Default::default()
        };
        let back = SolveSettings::from_json(&s.to_json());
        assert_eq!(back.radius_deg, 12.0);
        assert_eq!(back.centre_tolerance_arcsec, 45.0);
        assert_eq!(back.centre_method, CentreMethod::Offset);
        assert_eq!(back.sync_limit_deg, 2.5);
        // onzin en ontbrekende sleutels: standaard of binnen de grenzen
        let odd = SolveSettings::from_json(&json!({"zoekstraal": -3, "centreren_methode": "x"}));
        assert!(odd.radius_deg > 0.0);
        assert_eq!(odd.centre_method, CentreMethod::Sync);
        assert_eq!(odd.timeout_s, SolveSettings::default().timeout_s);
    }
}
