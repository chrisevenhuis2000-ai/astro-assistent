//! De oefenmodus: de hele app op een nagebootste opstelling, van verbinden tot eindbeeld.
//!
//! De app zelf verandert niet: alle tabbladen werken zoals altijd. Wat er anders is:
//! - de vier apparaten zijn de simulator, met een echte sterrenhemel
//!   ([`nachtwacht_solve::practice`]), en PHD2 is nagebootst ([`GuideLink`]);
//! - de klok van de app ([`nachtwacht_core::clock`]) begint aan het begin van een nacht en
//!   kan sneller lopen;
//! - alles van de gebruiker (instellingen, plannen, opnames, masters) staat in een eigen map
//!   (`settings::user_dir`), zodat oefenen niets verandert aan de echte opstelling.
//!
//! Bij het begin zet het venster de gewone [`Shared`] opzij en maakt een nieuwe met de
//! oefeninstellingen; bij het stoppen komt de gewone precies zo terug.
//!
//! - `route.rs`: de stappen van een nacht: herkennen dat er een klaar is, en hem voordoen.
//! - `page.rs`: het tabblad Oefenen en de strook boven elk scherm.
//! - `scope.rs`: de virtuele telescoop (tekening en knoppen).

pub mod page;
pub mod route;
pub mod scope;

use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use nachtwacht_core::astro::{night_for, Night};
use nachtwacht_core::catalog::Target;
use nachtwacht_core::clock;
use nachtwacht_core::settings::{self, Settings};
use nachtwacht_core::weather::Hour;
use nachtwacht_devices::sim::guide::GuideLink;
use nachtwacht_devices::sim::{SimClock, SimConfig, SkySource, World};
use nachtwacht_i18n::tr;
use nachtwacht_solve::hips::{TileCache, DSS2_COLOR};
use nachtwacht_solve::practice::{InventedCatalog, PracticeSky};
use nachtwacht_solve::{download, StarCatalog};
use serde_json::json;

use crate::Shared;
use route::{Pending, Step};

/// Breedte van een oefenopname: grotere sensoren worden gebind tot hieronder (sneller, en
/// kleinere bestanden).
const MAX_WIDTH: f64 = 3000.0;
/// Beeldschaal van de nagebootste geleidecamera, boogseconden per pixel.
const GUIDE_SCALE: f64 = 3.2;
/// Zo donker moet een oefennacht minstens zijn (uren); anders wordt een latere nacht gekozen.
const MIN_DARK_H: f64 = 5.0;

/// Waar de nacht begint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// Kort voor het donker: opbouwen in de schemer.
    Dusk,
    /// Het is net helemaal donker.
    Dark,
    /// Midden in de nacht.
    Midnight,
}

/// Hoe weerbarstig de opstelling en de nacht zijn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Kleine fouten, een rustige nacht.
    Easy,
    /// Een gewone balkonnacht: flinke poolfout, periodieke fout, afkoeling.
    Real,
    /// Een gewone nacht met pech: wolken, een geleidester die wegvalt, een lege accu.
    Trouble,
}

impl Level {
    fn key(self) -> &'static str {
        match self {
            Level::Easy => "rustig",
            Level::Real => "echt",
            Level::Trouble => "pech",
        }
    }

    fn from_key(k: &str) -> Option<Self> {
        [Level::Easy, Level::Real, Level::Trouble]
            .into_iter()
            .find(|l| l.key() == k)
    }
}

/// De keuzes op het beginscherm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StartOpts {
    pub moment: Moment,
    pub level: Level,
    /// Testhaak: de app doet alle stappen zelf voor.
    pub auto: bool,
}

impl StartOpts {
    pub fn from_settings(s: &Settings) -> Self {
        let o = &s.data["oefenen"];
        Self {
            moment: match o["begin"].as_str() {
                Some("donker") => Moment::Dark,
                Some("midden") => Moment::Midnight,
                _ => Moment::Dusk,
            },
            level: o["niveau"]
                .as_str()
                .and_then(Level::from_key)
                .unwrap_or(Level::Easy),
            auto: false,
        }
    }

    /// Uit de testhaak `NACHTWACHT_PRACTICE`: begin en niveau, bv. `donker,echt`;
    /// met `vanzelf` doet de app elke stap voor.
    pub fn from_hook(v: &str) -> Self {
        let mut o = Self {
            moment: Moment::Dusk,
            level: Level::Easy,
            auto: false,
        };
        for w in v.split(',') {
            match w.trim() {
                "donker" => o.moment = Moment::Dark,
                "midden" => o.moment = Moment::Midnight,
                "vanzelf" => o.auto = true,
                w => o.level = Level::from_key(w).unwrap_or(o.level),
            }
        }
        o
    }

    pub fn store(&self, s: &mut Settings) {
        let begin = match self.moment {
            Moment::Dusk => "schemer",
            Moment::Dark => "donker",
            Moment::Midnight => "midden",
        };
        *s.section_mut("oefenen") = json!({"begin": begin, "niveau": self.level.key()});
    }
}

/// Verzoek van een scherm aan het venster, dat de [`Shared`] omwisselt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ask {
    Start(StartOpts),
    Stop,
}

/// Iets dat vanzelf misgaat in een nacht met pech.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mishap {
    Clouds,
    LostStar,
    Battery,
}

/// Alles van een lopende oefening.
pub struct Practice {
    pub sky: Arc<PracticeSky>,
    /// De echte sterrencatalogus is geïnstalleerd (anders verzonnen sterren).
    pub real_stars: bool,
    link: GuideLink,
    pub night: Night,
    pub level: Level,
    /// Het doel waarmee de route oefent.
    pub target: Target,
    pub done: [bool; Step::ALL.len()],
    /// Een voorgedane stap die nog op iets wacht.
    pending: Option<Pending>,
    /// Testhaak: tot en met deze stap is alles vanzelf voorgedaan.
    auto: Option<usize>,
    /// Pech die nog komt, in tijd sinds het begin van de sequentie.
    mishaps: Vec<(Duration, Mishap)>,
    /// Sinds wanneer de sequentie loopt.
    running_since: Option<DateTime<Utc>>,
    was_running: bool,
    /// Het tempo van voor een vraag van de sequencer.
    resume_rate: Option<f64>,
    /// Wat er in de nacht gebeurde, voor het tabblad Oefenen.
    pub journal: Vec<(DateTime<Utc>, String)>,
    /// Het venster Virtuele telescoop staat open.
    pub scope_open: bool,
    /// Naar de kaart van deze stap rollen, zodra die getekend wordt.
    pub jump: Option<(Step, u8)>,
    /// Kijkrichting van de tekening (graden).
    pub view_az: f32,
    /// Stoppen gevraagd; het lopende werk wordt nog afgerond (sinds).
    pub leaving: Option<std::time::Instant>,
}

impl Practice {
    pub fn note(&mut self, text: impl Into<String>) {
        self.journal.push((clock::now(), text.into()));
    }

    pub fn link(&self) -> &GuideLink {
        &self.link
    }

    /// Eerste stap die nog niet klaar is.
    pub fn current(&self) -> Option<Step> {
        Step::ALL.into_iter().find(|s| !self.done[*s as usize])
    }

    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }
}

/// Map met de opnames van alle oefeningen.
pub fn captures_root() -> PathBuf {
    settings::data_dir()
        .join(settings::PRACTICE_DIR)
        .join("opnames")
}

/// De nacht om in te oefenen: vannacht, of de eerste nacht daarna die lang genoeg donker is
/// (in de zomer wordt het in Nederland niet echt donker).
fn pick_night(lat: f64, lon: f64, elevation: f64, noon: DateTime<Utc>) -> Night {
    let mut n = night_for(lat, lon, elevation, noon);
    for week in 1..=30 {
        if n.dark_start.is_some() && n.dark_end.is_some() && n.dark_hours >= MIN_DARK_H {
            break;
        }
        n = night_for(lat, lon, elevation, noon + Duration::weeks(week));
    }
    n
}

/// Begintijd van de klok.
fn start_time(n: &Night, m: Moment) -> DateTime<Utc> {
    let dark = n.dark_start.unwrap_or(n.sunset + Duration::hours(2));
    let end = n.dark_end.unwrap_or(n.sunrise - Duration::hours(2));
    match m {
        Moment::Dusk => dark - Duration::minutes(30),
        Moment::Dark => dark + Duration::minutes(5),
        Moment::Midnight => dark + (end - dark) / 2,
    }
}

/// Een heldere verwachting voor de oefennacht, op elk heel uur.
pub fn weather(n: &Night, level: Level) -> Vec<Hour> {
    let from = n.sunset - Duration::hours(8);
    let first = from.timestamp() / 3600 * 3600;
    (0..48)
        .filter_map(|i| DateTime::from_timestamp(first + i * 3600, 0))
        .map(|time| {
            let h = (time - n.sunset).num_minutes() as f64 / 60.0;
            let temp = 9.0 - 0.6 * h.clamp(-4.0, 12.0);
            let low = if level == Level::Trouble { 25.0 } else { 3.0 };
            Hour {
                time,
                cloud: low + 4.0,
                low,
                mid: 2.0,
                high: 5.0,
                temp,
                dew: temp - 4.5,
                rh: 72.0,
                wind: 6.0,
                gust: 11.0,
                rain: 0.0,
            }
        })
        .collect()
}

/// De instellingen van de oefenmodus: een kopie van de echte, met alles wat naar buiten gaat
/// of echte apparatuur aanstuurt uit. `captures` is de map voor de opnames van deze keer.
pub fn practice_settings(real: &Settings, captures: &std::path::Path, port: u16) -> Settings {
    let mut s = Settings {
        path: settings::user_dir().join("settings.json"),
        data: real.data.clone(),
    };
    s.set_nina_enabled(false);
    s.section_mut("phone")["enabled"] = json!(false);
    s.section_mut("update")["check_on_start"] = json!(false);
    // niets mailen of melden, en geen automatische nacht op de klok
    *s.section_mut("mail") = json!({});
    if s.data["meldingen"].is_object() {
        *s.section_mut("meldingen") = json!({});
    }
    let dir = captures.display().to_string();
    let n = s.section_mut("nacht");
    if !n.is_object() {
        *n = json!({});
    }
    n["aan"] = json!(false);
    n["mailen"] = json!(false);
    n["map"] = json!(dir);
    *s.section_mut("projecten") = json!({});
    // de sensor in oefengrootte
    let o = real.optics();
    if o.pixel_um > 0.0 {
        let bin = (o.sensor_w_mm * 1000.0 / o.pixel_um / MAX_WIDTH)
            .ceil()
            .max(1.0);
        s.section_mut("optics")["pixel_um"] = json!(o.pixel_um * bin);
    }
    let a = s.section_mut("apparatuur");
    if !a.is_object() {
        *a = json!({});
    }
    for k in ["montering", "camera", "focuser"] {
        a[k] = json!({"driver": "sim"});
    }
    a["filterwiel"] = serde_json::Value::Null;
    if !a["guiding"].is_object() {
        a["guiding"] = json!({});
    }
    let g = &mut a["guiding"];
    g["host"] = json!("127.0.0.1");
    g["poort"] = json!(port);
    g["phd2_starten"] = json!(false);
    g["phd2_pad"] = json!("");
    g["profiel"] = json!("");
    a["opnames_bewaren"] = json!(false);
    a["opslaan_map"] = json!(dir);
    a["belichting"] = json!({"seconden": 4.0});
    s
}

/// De gesimuleerde opstelling bij deze instellingen.
fn world_config(s: &Settings, level: Level, sky: Arc<PracticeSky>) -> SimConfig {
    let base = SimConfig::from_settings(s);
    let easy = level == Level::Easy;
    SimConfig {
        // even maten: het kleurpatroon van de sensor is 2 × 2
        sensor_width: base.sensor_width & !1,
        sensor_height: base.sensor_height & !1,
        camera_name: tr!("{a} (simulator)", a = s.equipment().camera),
        clock: SimClock::System,
        sky: Some(SkySource(sky)),
        pointing_error_arcmin: if easy { (14.0, -9.0) } else { (38.0, -27.0) },
        polar_error_arcmin: if easy { (14.0, -11.0) } else { (42.0, 31.0) },
        refraction: true,
        periodic_error: if easy { (6.0, 600.0) } else { (14.0, 600.0) },
        focuser_start: base.best_focus - if easy { 500 } else { 1100 },
        temp_drift_c_per_h: if easy { 0.0 } else { -0.8 },
        seeing_arcsec: if easy { 2.2 } else { 2.9 },
        shading: Some((0.3, 4)),
        realistic_defocus: true,
        obstruction: 0.3,
        rotation_deg: 8.0,
        ..base
    }
}

/// Een bekend, helder doel dat in de eerste uren goed staat; anders wat er het langst staat.
fn pick_target(sh: &Shared, from: DateTime<Utc>) -> Target {
    const KNOWN: [&str; 14] = [
        "M42", "M31", "M45", "M51", "M81", "M33", "M101", "NGC 7000", "M27", "M13", "M8", "M16",
        "M57", "M104",
    ];
    let until = from + Duration::minutes(150);
    let ok = |p: &nachtwacht_core::astro::TargetPlan| {
        p.curve
            .iter()
            .filter(|c| c.0 >= from && c.0 <= until)
            .all(|c| c.1 > 32.0)
    };
    KNOWN
        .iter()
        .filter_map(|n| sh.plans.iter().find(|p| p.target.name == *n))
        .find(|p| ok(p))
        .or_else(|| {
            sh.plans
                .iter()
                .max_by(|a, b| a.usable_hours.total_cmp(&b.usable_hours))
        })
        .map(|p| p.target.clone())
        .unwrap_or_else(|| nachtwacht_core::catalog::targets()[0].clone())
}

/// Begin een oefening: klok, map, wereld en instellingen. `make` bouwt de nieuwe [`Shared`].
pub fn begin(
    real: &Settings,
    o: StartOpts,
    make: impl FnOnce(Settings) -> Shared,
) -> Result<Shared, String> {
    let loc = real.location();
    let night = pick_night(loc.lat, loc.lon, loc.elevation, crate::night_noon(0));
    let start = start_time(&night, o.moment);
    let (catalog, real_stars): (Arc<dyn StarCatalog>, bool) = match download::open_default() {
        Ok(c) => (Arc::new(c), true),
        Err(_) => (Arc::new(InventedCatalog), false),
    };
    let online = std::env::var_os("NACHTWACHT_OFFLINE").is_none();
    let tiles = Arc::new(TileCache::new(DSS2_COLOR, &TileCache::default_root()));
    let sky = Arc::new(PracticeSky::new(catalog, Some(tiles), online));
    let world = World::shared();
    // eerst de geleiding (die kan mislukken), dan pas alles omzetten
    let link = GuideLink::start(world.clone(), GUIDE_SCALE).map_err(|e| e.to_string())?;
    let captures = captures_root().join(chrono::Local::now().format("%Y%m%d-%H%M%S").to_string());
    std::fs::create_dir_all(&captures).map_err(|e| e.to_string())?;
    settings::set_practice(true);
    clock::simulate(start, 1.0);
    let s = practice_settings(real, &captures, link.port());
    let _ = s.save();
    world.reset(world_config(&s, o.level, sky.clone()));
    let mut sh = make(s);
    sh.weather.hours = weather(&night, o.level);
    sh.weather.fetched = Some(Utc::now());
    let target = pick_target(&sh, start.max(night.dark_start.unwrap_or(start)));
    let mishaps = if o.level == Level::Trouble {
        vec![
            (Duration::minutes(6), Mishap::LostStar),
            (Duration::minutes(15), Mishap::Clouds),
            (Duration::minutes(26), Mishap::Battery),
        ]
    } else {
        vec![]
    };
    let mut pr = Practice {
        sky,
        real_stars,
        link,
        night,
        level: o.level,
        target,
        done: Default::default(),
        pending: None,
        auto: o.auto.then_some(0),
        mishaps,
        running_since: None,
        was_running: false,
        resume_rate: None,
        journal: vec![],
        scope_open: false,
        jump: None,
        view_az: 200.0,
        leaving: None,
    };
    pr.note(tr!("De oefening begint"));
    sh.practice = Some(pr);
    sh.practice_plan();
    Ok(sh)
}

/// Klaar met oefenen: de klok, de map en de simulator weer zoals gewoon. Eerst moet de
/// oefen-[`Shared`] zijn opgeruimd.
pub fn end() {
    settings::set_practice(false);
    clock::use_system();
    World::shared().reset(SimConfig::default());
}

impl Shared {
    /// Zet het voorbeeldplan voor deze oefening klaar in Sequentie.
    fn practice_plan(&mut self) {
        let Some(pr) = &self.practice else { return };
        let plan = route::example_plan(&pr.target);
        let path = self.seq.store.path_for(&plan.name);
        // hetzelfde plan van een vorige oefening blijft, met wat je eraan veranderde
        let saved = if path.is_file() {
            Ok(())
        } else {
            std::fs::create_dir_all(&self.seq.store.dir)
                .map_err(|e| e.to_string())
                .and_then(|_| plan.save(&path).map_err(|e| e.to_string()))
        };
        match saved {
            Ok(()) => {
                self.seq.prefs.plan = path
                    .file_name()
                    .map(|f| f.to_string_lossy().to_string())
                    .unwrap_or_default();
                let prefs = self.seq.prefs.clone();
                prefs.store(&mut self.settings);
                let _ = self.settings.save();
            }
            Err(e) => self.seq.message = Some((e, true)),
        }
    }

    /// Elk beeld in de oefenmodus: pech op zijn tijd, stappen afvinken, voordoen afmaken.
    pub fn practice_tick(&mut self, ctx: &eframe::egui::Context) {
        if self.practice.is_none() {
            return;
        }
        self.flats_tick(ctx);
        let now = clock::now();
        let running = self
            .seq
            .run
            .as_ref()
            .is_some_and(|r| r.running() && !r.is_demo());
        if let Some(pr) = &mut self.practice {
            if running && pr.running_since.is_none() {
                pr.running_since = Some(now);
            }
            // de sequentie hield op: de tijd weer gewoon
            if pr.was_running && !running {
                clock::set_rate(1.0);
            }
            pr.was_running = running;
            let ran = match pr.running_since {
                Some(t) if running => now - t,
                _ => Duration::zero(),
            };
            while let Some(i) = pr.mishaps.iter().position(|m| m.0 <= ran) {
                let (_, m) = pr.mishaps.remove(i);
                let w = World::shared();
                match m {
                    Mishap::Clouds => {
                        w.pass_clouds(0.95, 25.0);
                        pr.note(tr!("Er trekt een wolkenband over"));
                    }
                    Mishap::LostStar => {
                        pr.link.lose_star(40);
                        pr.note(tr!("PHD2 raakt de geleidester kwijt"));
                    }
                    Mishap::Battery => {
                        w.set_battery_pct(Some(12));
                        pr.note(tr!("De accu van de camera is bijna leeg: zet bij Telescoop een volle in, kies dan Hervatten bij Sequentie"));
                    }
                }
            }
        }
        // vraagt de sequencer iets, dan staat de nacht even op gewone snelheid
        let asks = self
            .seq
            .run
            .as_ref()
            .and_then(|r| r.snap.prompt.as_ref().map(|q| (q.id, r.engine.clone())));
        if let Some((id, engine)) = asks {
            if self.practice.as_ref().is_some_and(|p| p.auto.is_some()) {
                World::shared().set_lens_cap(true);
                engine.confirm(id, true);
            } else if clock::rate() > 1.0 {
                if let Some(pr) = &mut self.practice {
                    pr.resume_rate = Some(clock::rate());
                }
                clock::set_rate(1.0);
            }
        } else if let Some(rate) = self.practice.as_mut().and_then(|p| p.resume_rate.take()) {
            // beantwoord: weer verder in het oude tempo
            if running {
                clock::set_rate(rate);
            }
        }
        self.practice_battery(ctx, running);
        self.practice_check();
        self.practice_auto(ctx);
        self.practice_pending(ctx);
        // de klok in de strook loopt mee
        let ms = if clock::rate() > 1.0 { 200 } else { 500 };
        ctx.request_repaint_after(std::time::Duration::from_millis(ms));
    }

    /// Testhaak `vanzelf`: na een lege accu een volle erin en hervatten.
    fn practice_battery(&mut self, ctx: &eframe::egui::Context, running: bool) {
        let w = World::shared();
        let auto = self.practice.as_ref().is_some_and(|p| p.auto.is_some());
        if !auto || running || w.battery_pct().is_none_or(|b| b >= 20) {
            return;
        }
        w.set_battery_pct(Some(100));
        clock::set_rate(60.0);
        self.seq_start(ctx, nachtwacht_sequence::ResumeMode::Auto);
    }

    /// Vraag alles wat loopt om te stoppen. Geeft `true` zodra er niets meer loopt.
    pub fn practice_wind_down(&mut self) -> bool {
        let first = match &mut self.practice {
            Some(pr) if pr.leaving.is_none() => {
                pr.leaving = Some(std::time::Instant::now());
                pr.pending = None;
                true
            }
            _ => false,
        };
        if first {
            if let Some(r) = &self.seq.run {
                r.engine.stop_now();
            }
            if let Some(c) = &self.stack.cancel {
                c.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            if let Some(r) = &self.devices.flats.run {
                r.cancel();
            }
            self.devices.cam.looping = false;
            self.devices.focus.stop();
            self.solve_cancel();
            if let Some(h) = self.devices.hub() {
                h.stop_all();
            }
        }
        let waited = self
            .practice
            .as_ref()
            .and_then(|p| p.leaving)
            .map_or(0.0, |t| t.elapsed().as_secs_f32());
        // op lang rekenwerk (stapelen) wachten we; op apparaten hoogstens even
        let working = self.stack.running || self.auto.running;
        !working && (self.busy_work().is_none() || waited > 15.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real() -> Settings {
        let mut s = Settings::load("/bestaat-niet/settings.json");
        s.set_nina_enabled(true);
        *s.section_mut("mail") = json!({"server": "smtp.example.org", "aan": "a@example.org"});
        *s.section_mut("nacht") = json!({"aan": true, "mailen": true, "map": "/echt"});
        s.section_mut("phone")["enabled"] = json!(true);
        *s.section_mut("apparatuur") = json!({
            "montering": {"driver": "ioptron", "poort": "COM3", "baud": 0},
            "camera": {"driver": "canon", "id": "x"},
            "guiding": {"host": "laptop", "poort": 4400, "phd2_starten": true, "dither_px": 7.0},
        });
        s
    }

    #[test]
    fn practice_settings_never_reach_outside() {
        let s = practice_settings(&real(), std::path::Path::new("/oefen/x"), 4567);
        assert!(!s.nina_enabled());
        assert!(nachtwacht_core::mail::MailConfig::from_settings(&s.data["mail"]).is_none());
        assert_eq!(s.data["nacht"]["aan"], json!(false));
        assert_eq!(s.data["nacht"]["mailen"], json!(false));
        assert_eq!(s.data["nacht"]["map"], json!("/oefen/x"));
        assert_eq!(s.data["phone"]["enabled"], json!(false));
        let a = &s.data["apparatuur"];
        for k in ["montering", "camera", "focuser"] {
            assert_eq!(a[k]["driver"], json!("sim"), "{k}");
        }
        assert_eq!(a["guiding"]["host"], json!("127.0.0.1"));
        assert_eq!(a["guiding"]["poort"], json!(4567));
        assert_eq!(a["guiding"]["phd2_starten"], json!(false));
        // eigen voorkeuren blijven
        assert_eq!(a["guiding"]["dither_px"], json!(7.0));
    }

    #[test]
    fn sensor_keeps_its_field_with_fewer_pixels() {
        let r = real();
        let s = practice_settings(&r, std::path::Path::new("/x"), 1);
        let c = SimConfig::from_settings(&s);
        assert!(c.sensor_width as f64 <= MAX_WIDTH && c.sensor_width > 1500);
        let mm = c.sensor_width as f64 * c.pixel_um / 1000.0;
        assert!((mm - r.optics().sensor_w_mm).abs() < 0.05, "{mm}");
    }

    #[test]
    fn there_is_always_a_dark_night() {
        // midzomer in Nederland: geen astronomische nacht, dus een latere
        let noon = "2026-06-21T10:00:00Z".parse().unwrap();
        let n = pick_night(52.1, 5.1, 10.0, noon);
        assert!(n.dark_hours >= MIN_DARK_H);
        assert!(n.sunset > noon + Duration::weeks(3));
        // en in de winter gewoon vannacht
        let noon = "2026-12-21T11:00:00Z".parse().unwrap();
        let n = pick_night(52.1, 5.1, 10.0, noon);
        assert!(n.sunset - noon < Duration::hours(12));
        let (a, b, c) = (
            start_time(&n, Moment::Dusk),
            start_time(&n, Moment::Dark),
            start_time(&n, Moment::Midnight),
        );
        assert!(n.sunset < a && a < b && b < c && c < n.sunrise);
    }

    #[test]
    fn weather_covers_the_whole_night() {
        let noon = "2026-12-21T11:00:00Z".parse().unwrap();
        let n = pick_night(52.1, 5.1, 10.0, noon);
        let w = weather(&n, Level::Easy);
        assert!(w.first().unwrap().time < n.sunset && w.last().unwrap().time > n.sunrise);
        assert!(w.iter().all(|h| h.score() > 60 && h.dew_margin() > 2.0));
    }
}
