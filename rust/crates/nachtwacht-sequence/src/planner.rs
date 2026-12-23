//! De planningshulp: per doel het venster van vannacht, de meridiaandoorgang en het
//! flipmoment, hoeveel opnames passen en hoeveel schijfruimte dat kost; een voorgestelde
//! volgorde; en de controle van een plan met duidelijke Nederlandse meldingen.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use nachtwacht_core::settings::Settings;
use nachtwacht_core::weather::{self, Hour, Verdict as WeatherVerdict};
use nachtwacht_i18n::tr;
use serde::Serialize;

use crate::model::{FrameKind, NightPlan, TargetBlock, TimeRef};
use crate::sky::{self, secs, NightTimes, Site};
use nachtwacht_devices::capture::SaveFormat;

/// Hoe erg een melding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum IssueLevel {
    Info,
    Warning,
    /// Zo kan het plan niet starten.
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    pub level: IssueLevel,
    /// Het blok (index in het plan), als de melding over één doel gaat.
    pub block: Option<usize>,
    pub text: String,
}

impl Issue {
    fn new(level: IssueLevel, block: Option<usize>, text: String) -> Self {
        Self { level, block, text }
    }
}

/// Wat de controle over de uitrusting moet weten.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Equipment {
    /// Naam van de camera ("Canon EOS 6D"); leeg = geen camera ingesteld.
    pub camera: String,
    pub has_camera: bool,
    pub has_mount: bool,
    /// Een DSLR met de sluitertijd van de camera tot 30 s; langer is bulb (modusknop B).
    pub dslr: bool,
    /// Sensor in pixels (voor de schijfruimte).
    pub sensor_px: (u32, u32),
    pub has_guider: bool,
    pub has_solver: bool,
    /// Duitse equatoriale montering (meridian flip nodig).
    pub german_mount: bool,
    /// Een focuser met motor bij Apparatuur (anders handmatig scherpstellen).
    pub motor_focuser: bool,
    /// Er is een filterwiel ingesteld bij Apparatuur.
    pub filter_wheel: bool,
    /// De filters in het verbonden wiel, als die bekend zijn (leeg = niet verbonden of onbekend).
    pub filter_names: Vec<String>,
    /// Er is een rotator ingesteld bij Apparatuur.
    pub rotator: bool,
    /// Er is een flatpaneel ingesteld bij Apparatuur.
    pub flat_panel: bool,
}

impl Equipment {
    /// Uit de instellingen: camera en montering bij Apparatuur, de sensor uit de optiek.
    pub fn from_settings(s: &Settings) -> Self {
        let a = &s.data["apparatuur"];
        // `DriverChoice` bewaart de keuze als {"driver": "canon", …}; `soort` en een losse
        // tekst zijn oudere schrijfwijzen
        let driver = |k: &str| {
            a[k]["driver"]
                .as_str()
                .or_else(|| a[k]["soort"].as_str())
                .or_else(|| a[k].as_str())
                .unwrap_or("")
                .to_string()
        };
        let set = |k: &str| {
            let v = driver(k);
            !v.is_empty() && v != "geen"
        };
        let cam = s.equipment().camera;
        let o = s.optics();
        let w = (o.sensor_w_mm * 1000.0 / o.pixel_um.max(0.1)).round() as u32;
        let h = (o.sensor_h_mm * 1000.0 / o.pixel_um.max(0.1)).round() as u32;
        let lower = cam.to_lowercase();
        let canon_driver = driver("camera") == "canon";
        Self {
            dslr: canon_driver
                || ["canon", "nikon", "eos", "sony", "pentax"]
                    .iter()
                    .any(|b| lower.contains(b)),
            camera: cam,
            has_camera: set("camera"),
            has_mount: set("montering"),
            sensor_px: (w, h),
            has_guider: true,
            has_solver: true,
            german_mount: true,
            motor_focuser: set("focuser"),
            filter_wheel: set("filterwiel"),
            filter_names: vec![],
            rotator: set("rotator"),
            flat_panel: set("flatpaneel"),
        }
    }

    /// De simulator (6D-achtig, Duitse montering, PHD2 en plate solving).
    pub fn simulator() -> Self {
        Self {
            camera: "Sim Canon EOS 6D".into(),
            has_camera: true,
            has_mount: true,
            dslr: true,
            sensor_px: (5472, 3648),
            has_guider: true,
            has_solver: true,
            german_mount: true,
            motor_focuser: true,
            filter_wheel: false,
            filter_names: vec![],
            rotator: false,
            flat_panel: false,
        }
    }

    /// Standaard opslagformaat voor een nieuwe opnameset met deze camera.
    ///
    /// Een DSLR (Canon): [`SaveFormat::Both`]. De FITS draagt het doel (`OBJECT`) en de soort
    /// (`IMAGETYP`), zodat de automatische verwerking per doel stapelt; het originele CR2 komt
    /// onaangeroerd in de submap `.origineel` (die slaat de stapelaar over, zie
    /// [`crate::engine::ORIGINALS_DIR`]). Zo blijft het origineel bewaard voor andere software
    /// en als vangnet, zonder dat de verwerking elke opname dubbel ziet. Andere camera's:
    /// FITS (er is geen origineel).
    pub fn default_save(&self) -> SaveFormat {
        if self.dslr {
            SaveFormat::Both
        } else {
            SaveFormat::Fits
        }
    }

    /// Bytes van één opname in dit formaat (FITS 16 bit; CR2 ≈ 1,25 byte per pixel, zoals
    /// een 6D: 20 MP ≈ 25 MB).
    pub fn frame_bytes(&self, fmt: SaveFormat, bin: u8) -> u64 {
        let b = bin.max(1) as u64;
        let px = self.sensor_px.0 as u64 * self.sensor_px.1 as u64 / (b * b);
        let fits = px * 2 + 2880 * 3;
        let raw = px * 5 / 4;
        match fmt {
            SaveFormat::Fits => fits,
            SaveFormat::Raw if self.dslr => raw,
            SaveFormat::Raw => fits,
            SaveFormat::Both if self.dslr => raw + fits,
            SaveFormat::Both => fits,
        }
    }
}

/// De verwachting voor één blok.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockForecast {
    pub index: usize,
    pub name: String,
    /// Wanneer het doel vannacht kan (start- en stopvoorwaarden, donker, horizon).
    pub window: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Wanneer de sequencer er (in deze volgorde) naar verwachting mee bezig is.
    pub planned: Option<(DateTime<Utc>, DateTime<Utc>)>,
    pub transit: Option<DateTime<Utc>>,
    pub max_alt_deg: f64,
    /// Voorspelde meridian flip tijdens het blok.
    pub flip_at: Option<DateTime<Utc>>,
    /// Lights die naar verwachting lukken.
    pub frames: u32,
    /// Gevraagde lights (zonder herhalen).
    pub frames_requested: u32,
    pub integration_s: f64,
    pub bytes: u64,
}

/// Alles over een plan voor vannacht.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanReport {
    pub date: NaiveDate,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub dark_hours: f64,
    pub blocks: Vec<BlockForecast>,
    /// Lights plus darks aan het eind.
    pub disk_bytes: u64,
    pub issues: Vec<Issue>,
    /// Plaatselijke tijd = UTC + zoveel minuten.
    pub utc_offset_min: i32,
}

impl PlanReport {
    pub fn errors(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|i| i.level == IssueLevel::Error)
    }

    pub fn ok(&self) -> bool {
        self.errors().next().is_none()
    }
}

/// Geschatte tijd per opname naast de belichting (ophalen, bewaren, dither), seconden.
pub const OVERHEAD_S: f64 = 20.0;
/// Geschatte tijd om een doel te beginnen (richten, centreren, geleiden starten).
pub const ACQUIRE_S: f64 = 180.0;
/// Geschatte duur van een meridian flip (richten, centreren, geleiden).
pub const FLIP_S: f64 = 240.0;

fn block_pos(b: &TargetBlock) -> (f64, f64) {
    let f = &b.target.fields()[0];
    (f.ra_h, f.dec_deg)
}

/// Controleer en voorspel een plan voor de nacht van `date`.
///
/// `free_bytes`: vrije ruimte in de uitvoermap (als bekend); `forecast`: de uurlijkse
/// weersverwachting van *Vannacht* (alleen een advies bij het begin: er is geen weerdienst
/// die tijdens de nacht meekijkt).
pub fn analyse(
    plan: &NightPlan,
    site: &Site,
    date: NaiveDate,
    equip: &Equipment,
    free_bytes: Option<u64>,
    forecast: Option<&[Hour]>,
) -> PlanReport {
    analyse_with(plan, site, date, equip, free_bytes, forecast, &[])
}

/// Per blok de belichting (seconden) die er van dat doel al is uit eerdere nachten: de
/// nachtmappen naast `night_dir`, zonder `night_dir` zelf. Alleen voor blokken met
/// `project_uren`; de andere krijgen 0. Bij een mozaïek tellen de panelen samen.
pub fn earlier_integration(plan: &NightPlan, night_dir: &std::path::Path) -> Vec<f64> {
    use nachtwacht_imaging::project;
    let Some(root) = night_dir.parent() else {
        return vec![0.0; plan.blocks.len()];
    };
    let mut found: Option<Vec<project::Project>> = None;
    plan.blocks
        .iter()
        .map(|b| {
            if b.stop.project_hours.is_none() {
                return 0.0;
            }
            let all = found.get_or_insert_with(|| project::discover(root));
            let states = project::load_states(root);
            let mut keys: Vec<String> = b
                .target
                .fields()
                .iter()
                .map(|f| project::object_key(&field_label(&b.target.name, &f.name)))
                .collect();
            keys.dedup();
            all.iter()
                .filter(|p| keys.contains(&p.key))
                .map(|p| {
                    let st = states.get(&p.key).cloned().unwrap_or_default();
                    p.active(&st)
                        .filter(|n| n.dir != night_dir)
                        .map(|n| n.seconds)
                        .sum::<f64>()
                })
                .sum()
        })
        .collect()
}

/// De naam van een veld zoals hij in `OBJECT` komt: het doel, met het paneel erachter bij een
/// mozaïek.
pub fn field_label(target: &str, panel: &str) -> String {
    if panel.is_empty() {
        target.to_string()
    } else {
        format!("{target} {panel}")
    }
}

/// Zoals [`analyse`], met per blok de belichting uit eerdere nachten
/// ([`earlier_integration`]) voor blokken met `project_uren`.
pub fn analyse_with(
    plan: &NightPlan,
    site: &Site,
    date: NaiveDate,
    equip: &Equipment,
    free_bytes: Option<u64>,
    forecast: Option<&[Hour]>,
    earlier: &[f64],
) -> PlanReport {
    let night = NightTimes::compute(site, date, plan.options.utc_offset_min);
    let mut issues = Vec::new();
    let start = plan
        .start
        .not_before
        .as_ref()
        .map(|p| {
            night.resolve(p).unwrap_or_else(|| {
                issues.push(Issue::new(
                    IssueLevel::Error,
                    None,
                    tr!(
                        "De begintijd {t} is geen geldige kloktijd (gebruik UU:MM).",
                        t = p.describe()
                    ),
                ));
                night.sunset
            })
        })
        .unwrap_or(night.sunset);
    let end = plan
        .start
        .night_end
        .as_ref()
        .and_then(|p| night.resolve(p))
        .unwrap_or_else(|| night.moment(TimeRef::AstronomicalDawn));
    if end <= start {
        issues.push(Issue::new(
            IssueLevel::Error,
            None,
            tr!(
                "Het einde van de nacht ({e}) ligt voor het begin ({s}).",
                e = night.local_hm(end),
                s = night.local_hm(start)
            ),
        ));
    }
    if night.dark_hours() <= 0.0 {
        issues.push(Issue::new(
            IssueLevel::Warning,
            None,
            tr!("Het wordt vannacht niet astronomisch donker; de schemering geldt als donker.")
                .to_string(),
        ));
    }
    if !equip.has_camera {
        issues.push(Issue::new(
            IssueLevel::Error,
            None,
            tr!("Geen camera ingesteld. Kies er een bij Apparatuur, of proefdraai met de simulator.").to_string(),
        ));
    }
    let any_slew = plan.active_blocks().any(|(_, b)| {
        b.options.slew
            && b.sets
                .iter()
                .any(|s| s.enabled && s.kind == FrameKind::Light)
    });
    if any_slew && !equip.has_mount {
        issues.push(Issue::new(
            IssueLevel::Error,
            None,
            tr!("Geen montering ingesteld, maar het plan wil richten. Kies er een bij Apparatuur.")
                .to_string(),
        ));
    }
    if plan.active_blocks().next().is_none() {
        issues.push(Issue::new(
            IssueLevel::Error,
            None,
            tr!("Het plan heeft geen (ingeschakelde) doelen.").to_string(),
        ));
    }
    // meridian flip
    let fl = &plan.options.flip;
    if fl.enabled && equip.german_mount {
        if fl.minutes_past >= fl.mount_limit_min {
            issues.push(Issue::new(
                IssueLevel::Error,
                None,
                tr!(
                    "De flip na {a} min ligt op of na de grens van de montering ({b} min na de meridiaan): de montering stopt dan eerder met volgen.",
                    a = format!("{:.0}", fl.minutes_past),
                    b = format!("{:.0}", fl.mount_limit_min)
                ),
            ));
        }
        if fl.minutes_past < 0.0 {
            issues.push(Issue::new(
                IssueLevel::Error,
                None,
                tr!("De flip moet na de meridiaan (minuten na de meridiaan ≥ 0).").to_string(),
            ));
        }
    } else if equip.german_mount && plan.active_blocks().any(|(_, b)| b.options.slew) {
        issues.push(Issue::new(
            IssueLevel::Warning,
            None,
            tr!("De meridian flip staat uit: een doel dat de meridiaan passeert, stopt bij de grens van de montering.").to_string(),
        ));
    }
    // scherpstellen
    let af = &plan.options.autofocus;
    if af.enabled {
        if !af.any_trigger() {
            issues.push(Issue::new(
                IssueLevel::Warning,
                None,
                tr!("Autofocus staat aan, maar geen enkele trigger: er wordt nooit scherpgesteld.")
                    .to_string(),
            ));
        } else if !equip.motor_focuser {
            issues.push(Issue::new(
                if plan.options.unattended {
                    IssueLevel::Warning
                } else {
                    IssueLevel::Info
                },
                None,
                if plan.options.unattended {
                    tr!("Autofocus staat aan, maar er is geen motorfocuser: onbemand kan niemand scherpstellen; de vragen worden alleen gemeld.").to_string()
                } else {
                    tr!("Autofocus staat aan, maar er is geen motorfocuser: de nacht pauzeert bij elke trigger en vraagt je handmatig scherp te stellen.").to_string()
                },
            ));
        }
        if af.on_filter_change {
            issues.push(Issue::new(
                IssueLevel::Info,
                None,
                tr!("Autofocus bij een filterwissel werkt nog niet: de sequentie wisselt zelf nog geen filters.").to_string(),
            ));
        }
        if af.temp_delta_c.is_some() && equip.motor_focuser {
            issues.push(Issue::new(
                IssueLevel::Info,
                None,
                tr!("De temperatuurtrigger werkt alleen als de focuser een temperatuur meldt.")
                    .to_string(),
            ));
        }
    }
    if af.temp_compensation && !equip.motor_focuser {
        issues.push(Issue::new(
            IssueLevel::Warning,
            None,
            tr!("Temperatuurcorrectie van de focus staat aan, maar er is geen motorfocuser.")
                .to_string(),
        ));
    }
    if plan.options.unattended {
        if let Some(d) = &plan.end.darks {
            if d.prompt_cover
                && !equip.flat_panel
                && d.unattended == crate::model::UnattendedDarks::Skip
            {
                issues.push(Issue::new(
                    IssueLevel::Info,
                    None,
                    tr!("Onbemand: de darks aan het eind worden overgeslagen (niemand om de telescoop af te dekken).").to_string(),
                ));
            }
        }
    }
    let def = plan.options.min_altitude_deg;
    let mut blocks = Vec::new();
    let mut cursor = start;
    let mut disk: u64 = 0;
    let mut light_combos: Vec<CaptureKey> = Vec::new();
    for (i, b) in plan.blocks.iter().enumerate() {
        let name = b.target.name.clone();
        let label = if name.is_empty() {
            tr!("Doel {n}", n = i + 1)
        } else {
            name.clone()
        };
        if !b.enabled {
            continue;
        }
        let pos = block_pos(b);
        // de hoogste stand en meridiaandoorgang tussen begin en eind
        let mut max_alt: f64 = -90.0;
        let mut t = start;
        while t <= end {
            max_alt = max_alt.max(site.alt_az(pos.0, pos.1, t).0);
            t += Duration::minutes(10);
        }
        let transit = Some(site.next_meridian(pos.0, pos.1, start - Duration::hours(12)))
            .map(|tr| {
                if tr < start - Duration::hours(1) {
                    site.next_meridian(pos.0, pos.1, start - Duration::hours(1))
                } else {
                    tr
                }
            })
            .filter(|tr| *tr >= start - Duration::hours(1) && *tr <= end);
        let sets: Vec<_> = b.sets.iter().filter(|s| s.enabled).collect();
        if sets.is_empty() {
            issues.push(Issue::new(
                IssueLevel::Error,
                Some(i),
                tr!("{t}: geen opnamesets.", t = label.clone()),
            ));
        }
        // de camerahoek van een kadrering: de rotator draait alleen na een plate solve
        if equip.rotator && b.target.camera_angle_deg.is_some() && !b.options.centre {
            issues.push(Issue::new(
                IssueLevel::Warning,
                Some(i),
                tr!(
                    "{t}: er is een camerahoek gevraagd, maar centreren staat uit. De rotator draait alleen na het centreren (met plate solving).",
                    t = label.clone()
                ),
            ));
        }
        // flats onbemand: alleen met een flatpaneel
        if plan.options.unattended
            && !equip.flat_panel
            && sets.iter().any(|s| s.kind == crate::model::FrameKind::Flat)
        {
            issues.push(Issue::new(
                IssueLevel::Warning,
                Some(i),
                tr!(
                    "{t}: onbemand worden de flats overgeslagen, want er is geen flatpaneel ingesteld.",
                    t = label.clone()
                ),
            ));
        }
        // filters: zitten ze in het wiel, en is er wel een wiel?
        let mut wanted: Vec<&str> = sets
            .iter()
            .filter_map(|s| s.filter.as_deref().map(str::trim).filter(|f| !f.is_empty()))
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        if !wanted.is_empty() {
            if !equip.filter_wheel {
                if wanted.len() > 1 {
                    issues.push(Issue::new(
                        IssueLevel::Warning,
                        Some(i),
                        tr!(
                            "{t}: de sets vragen {n} filters ({f}), maar er is geen filterwiel ingesteld. Je wisselt zelf; onbemand blijft het eerste filter zitten.",
                            t = label.clone(),
                            n = wanted.len(),
                            f = wanted.join(", ")
                        ),
                    ));
                }
            } else if !equip.filter_names.is_empty() {
                for f in &wanted {
                    if crate::engine::find_filter(&equip.filter_names, f).is_none() {
                        issues.push(Issue::new(
                            IssueLevel::Error,
                            Some(i),
                            tr!(
                                "{t}: filter {f} zit niet in het filterwiel ({n}).",
                                t = label.clone(),
                                f = *f,
                                n = equip.filter_names.join(", ")
                            ),
                        ));
                    }
                }
            }
        }
        for s in &sets {
            if s.count == 0 {
                issues.push(Issue::new(
                    IssueLevel::Warning,
                    Some(i),
                    tr!(
                        "{t}: set {s} heeft 0 opnames.",
                        t = label.clone(),
                        s = s.label()
                    ),
                ));
            }
            if s.kind != FrameKind::Bias && s.exposure_s <= 0.0 {
                issues.push(Issue::new(
                    IssueLevel::Error,
                    Some(i),
                    tr!(
                        "{t}: set {s} heeft geen belichtingstijd.",
                        t = label.clone(),
                        s = s.label()
                    ),
                ));
            }
            if equip.dslr && s.exposure_s > 30.0 && s.kind != FrameKind::Bias {
                issues.push(Issue::new(
                    IssueLevel::Warning,
                    Some(i),
                    tr!(
                        "{t}: belichting van {s} s is langer dan 30 s: de Canon belicht dan met bulb. Zet de modusknop op B (bulb).",
                        t = label.clone(),
                        s = format!("{:.0}", s.exposure_s)
                    ),
                ));
            }
            if equip.dslr && s.iso.is_none() && s.gain.is_none() {
                issues.push(Issue::new(
                    IssueLevel::Info,
                    Some(i),
                    tr!(
                        "{t}: geen ISO bij {s}; de camera gebruikt de ISO die nu is ingesteld.",
                        t = label.clone(),
                        s = s.label()
                    ),
                ));
            }
            if fl.enabled
                && equip.german_mount
                && s.kind == FrameKind::Light
                && s.exposure_s / 60.0 > fl.max_wait_min
            {
                issues.push(Issue::new(
                    IssueLevel::Info,
                    Some(i),
                    tr!(
                        "{t}: opnames van {s} min zijn langer dan de maximale wachttijd voor de flip ({w} min); voor de flip kan er langer gewacht worden.",
                        t = label.clone(),
                        s = format!("{:.1}", s.exposure_s / 60.0),
                        w = format!("{:.0}", fl.max_wait_min)
                    ),
                ));
            }
            for p in [&b.start.after, &b.start.until, &b.stop.after, &b.stop.until]
                .into_iter()
                .flatten()
            {
                if night.resolve(p).is_none() {
                    issues.push(Issue::new(
                        IssueLevel::Error,
                        Some(i),
                        tr!(
                            "{t}: tijd {p} is geen geldige kloktijd (gebruik UU:MM).",
                            t = label.clone(),
                            p = p.describe()
                        ),
                    ));
                }
            }
        }
        let lights: Vec<_> = sets.iter().filter(|s| s.kind == FrameKind::Light).collect();
        if plan.end.process
            && equip.dslr
            && lights.iter().any(|s| s.save == SaveFormat::Raw)
            && plan.active_blocks().count() > 1
        {
            issues.push(Issue::new(
                IssueLevel::Warning,
                Some(i),
                tr!(
                    "{t}: alleen CR2 bewaren. In een CR2 staat geen doel, dus de automatische verwerking kan de doelen van vannacht niet uit elkaar houden. Kies FITS of CR2 en FITS.",
                    t = label.clone()
                ),
            ));
        }
        let fields = b.target.fields().len() as u32;
        let requested: u32 = lights.iter().map(|s| s.count).sum::<u32>() * fields;
        // het venster
        let w0 = if lights.is_empty() {
            Some(cursor)
        } else {
            sky::first_ok(&b.start, site, &night, pos, (start, end), def)
        };
        let lim_at_transit = {
            let (_, az) = site.alt_az(pos.0, pos.1, transit.unwrap_or(start));
            site.limit_at(
                az,
                Some(b.start.min_altitude_deg.unwrap_or(def)),
                b.start.above_horizon,
            )
        };
        if !lights.is_empty() && w0.is_none() {
            let reason = if max_alt < lim_at_transit {
                tr!(
                    "{t} komt vannacht niet boven de grens ({l}°; hoogstens {m}° tussen begin en eind van de nacht).",
                    t = label.clone(),
                    l = format!("{lim_at_transit:.0}"),
                    m = format!("{max_alt:.0}")
                )
            } else {
                tr!(
                    "{t} voldoet vannacht nergens aan de startvoorwaarden.",
                    t = label.clone()
                )
            };
            issues.push(Issue::new(IssueLevel::Error, Some(i), reason));
        }
        let window = w0.map(|a| {
            let z = if lights.is_empty() {
                end
            } else {
                sky::last_ok(&b.stop, site, &night, pos, (a, end), def)
            };
            (a, z.max(a))
        });
        // per opname
        let per: Vec<(f64, u32)> = lights
            .iter()
            .map(|s| (s.exposure_s + OVERHEAD_S, s.count))
            .collect();
        let need_s: f64 = per.iter().map(|(t, n)| t * *n as f64).sum::<f64>() * fields as f64;
        let mut planned = None;
        let mut frames = 0;
        let mut integration = 0.0;
        let mut flip_at = None;
        if let Some((a, z)) = window {
            let begin = a.max(cursor);
            if begin >= z {
                if !lights.is_empty() {
                    issues.push(Issue::new(
                        IssueLevel::Warning,
                        Some(i),
                        tr!(
                            "{t}: het venster ({a}–{z}) is al voorbij als de doelen ervoor klaar zijn.",
                            t = label.clone(),
                            a = night.local_hm(a),
                            z = night.local_hm(z)
                        ),
                    ));
                }
            } else {
                let mut goal_reached = false;
                let mut avail = (z - begin).num_seconds() as f64 - ACQUIRE_S;
                // flip voorspellen
                if let Some(tr) = transit {
                    let fa = tr + secs(fl.minutes_past * 60.0);
                    let pre = site.hour_angle_h(pos.0, pos.1, begin) < 0.0;
                    if fl.enabled
                        && equip.german_mount
                        && pre
                        && fa > begin
                        && fa < z
                        && b.options.slew
                    {
                        let used = if b.options.repeat {
                            avail
                        } else {
                            need_s.min(avail)
                        };
                        if begin + secs(used + ACQUIRE_S) > fa {
                            flip_at = Some(fa);
                            avail -= FLIP_S;
                        }
                    }
                }
                let dur = if b.options.repeat || b.stop.max_loops.is_some() {
                    let loops = b.stop.max_loops.map(|m| m as f64).unwrap_or(f64::INFINITY);
                    (need_s * loops).min(avail.max(0.0))
                } else {
                    need_s.min(avail.max(0.0))
                };
                // klokseconden per seconde belichting
                let ratio = if need_s > 0.0 {
                    let int: f64 = lights
                        .iter()
                        .map(|s| s.exposure_s * s.count as f64)
                        .sum::<f64>()
                        * fields as f64;
                    if int > 0.0 {
                        need_s / int
                    } else {
                        1.0
                    }
                } else {
                    1.0
                };
                let dur = match b.stop.max_integration_min {
                    Some(m) => dur.min(m * 60.0 * ratio),
                    None => dur,
                };
                let dur = match b.stop.project_hours {
                    Some(h) => {
                        let had = earlier.get(i).copied().unwrap_or(0.0);
                        let left = (h * 3600.0 - had).max(0.0);
                        if left <= 0.0 {
                            goal_reached = true;
                            issues.push(Issue::new(
                                IssueLevel::Info,
                                Some(i),
                                tr!(
                                    "{t}: het totaal van {h} uur over alle nachten is al gehaald ({a} uur); dit blok wordt overgeslagen.",
                                    t = label.clone(),
                                    h = format!("{h:.1}"),
                                    a = format!("{:.1}", had / 3600.0)
                                ),
                            ));
                        } else {
                            issues.push(Issue::new(
                                IssueLevel::Info,
                                Some(i),
                                tr!(
                                    "{t}: {a} van {h} uur opgenomen in eerdere nachten; vannacht nog hoogstens {l} uur.",
                                    t = label.clone(),
                                    a = format!("{:.1}", had / 3600.0),
                                    h = format!("{h:.1}"),
                                    l = format!("{:.1}", left / 3600.0)
                                ),
                            ));
                        }
                        dur.min(left * ratio)
                    }
                    None => dur,
                };
                // hoeveel passen er (in de verhouding van de sets)
                if need_s > 0.0 {
                    let rounds = dur / need_s;
                    for s in &lights {
                        let n = (rounds * s.count as f64 * fields as f64).floor() as u32;
                        frames += n;
                        integration += n as f64 * s.exposure_s;
                        disk += n as u64 * equip.frame_bytes(s.save, s.bin);
                        let key = CaptureKey::of(s);
                        if n > 0 && !light_combos.contains(&key) {
                            light_combos.push(key);
                        }
                    }
                }
                if goal_reached {
                    // niets te doen vannacht; geen fout
                } else if !lights.is_empty() && frames == 0 {
                    let shortest = lights
                        .iter()
                        .map(|s| s.exposure_s)
                        .fold(f64::INFINITY, f64::min);
                    issues.push(Issue::new(
                        IssueLevel::Error,
                        Some(i),
                        tr!(
                            "{t}: het venster van {m} min is te kort voor één opname van {s} s.",
                            t = label.clone(),
                            m = format!("{:.0}", (z - begin).num_seconds() as f64 / 60.0),
                            s = format!("{shortest:.0}")
                        ),
                    ));
                } else if !b.options.repeat && frames < requested {
                    issues.push(Issue::new(
                        IssueLevel::Warning,
                        Some(i),
                        tr!(
                            "{t}: {n} opnames passen niet in het venster ({a}–{z}); ongeveer {k} passen.",
                            t = label.clone(),
                            n = requested,
                            a = night.local_hm(begin),
                            z = night.local_hm(z),
                            k = frames
                        ),
                    ));
                }
                let stop =
                    begin + secs(dur + ACQUIRE_S + if flip_at.is_some() { FLIP_S } else { 0.0 });
                planned = Some((begin, stop.min(z)));
                if !lights.is_empty() {
                    cursor = stop.min(z);
                }
            }
        }
        // andere sets (darks, bias, flats in het blok)
        for s in sets.iter().filter(|s| s.kind != FrameKind::Light) {
            disk += s.count as u64 * fields as u64 * equip.frame_bytes(s.save, s.bin);
        }
        if b.options.guide && !equip.has_guider {
            issues.push(Issue::new(
                IssueLevel::Warning,
                Some(i),
                tr!("{t}: geleiden staat aan, maar PHD2 is niet bereikbaar; er wordt ongeleid opgenomen.", t = label.clone()),
            ));
        }
        if b.options.centre && !equip.has_solver {
            issues.push(Issue::new(
                IssueLevel::Warning,
                Some(i),
                tr!("{t}: centreren staat aan, maar de sterrencatalogus ontbreekt (nachtwacht catalogus download).", t = label.clone()),
            ));
        }
        blocks.push(BlockForecast {
            index: i,
            name: label,
            window,
            planned,
            transit,
            max_alt_deg: max_alt,
            flip_at,
            frames,
            frames_requested: requested,
            integration_s: integration,
            bytes: 0,
        });
        if let Some(bf) = blocks.last_mut() {
            bf.bytes = frames as u64
                * lights
                    .first()
                    .map_or(0, |s| equip.frame_bytes(s.save, s.bin));
        }
    }
    // darks aan het eind
    if let Some(d) = &plan.end.darks {
        let n = if d.match_lights {
            light_combos.len() as u64 * d.per_combination as u64
        } else {
            0
        };
        disk += n * equip.frame_bytes(SaveFormat::Fits, 1);
        for s in &d.extra {
            disk += s.count as u64 * equip.frame_bytes(s.save, s.bin);
        }
    }
    if let Some(free) = free_bytes {
        let margin = (plan.options.safety.min_free_gb * 1e9) as u64;
        if disk + margin > free {
            issues.push(Issue::new(
                IssueLevel::Error,
                None,
                tr!(
                    "Te weinig schijfruimte: nodig ongeveer {n} GB plus {m} GB marge, vrij {f} GB.",
                    n = format!("{:.1}", disk as f64 / 1e9),
                    m = format!("{:.1}", margin as f64 / 1e9),
                    f = format!("{:.1}", free as f64 / 1e9)
                ),
            ));
        }
    }
    if let Some(hours) = forecast {
        if let Some(i) = weather_advice(hours, start, end) {
            issues.push(i);
        }
    }
    issues.sort_by_key(|a| std::cmp::Reverse(a.level));
    PlanReport {
        date,
        start,
        end,
        dark_hours: night.dark_hours(),
        blocks,
        disk_bytes: disk,
        issues,
        utc_offset_min: night.utc_offset_min,
    }
}

#[derive(Debug, Clone, PartialEq)]
struct CaptureKey(String);

impl CaptureKey {
    fn of(s: &crate::model::CaptureSet) -> Self {
        CaptureKey(format!(
            "{}|{:?}|{:?}|{}",
            s.exposure_s, s.iso, s.gain, s.bin
        ))
    }
}

/// Een advies uit de weersverwachting voor de uren tussen `start` en `end`.
pub fn weather_advice(hours: &[Hour], start: DateTime<Utc>, end: DateTime<Utc>) -> Option<Issue> {
    let h: Vec<Hour> = hours
        .iter()
        .filter(|h| h.time >= start - Duration::minutes(30) && h.time <= end)
        .cloned()
        .collect();
    if h.is_empty() {
        return None;
    }
    let (v, text) = weather::verdict(&h);
    let level = match v {
        WeatherVerdict::Go => IssueLevel::Info,
        WeatherVerdict::Maybe | WeatherVerdict::Unknown => IssueLevel::Warning,
        WeatherVerdict::No => IssueLevel::Warning,
    };
    Some(Issue::new(
        level,
        None,
        tr!(
            "Weersverwachting (alleen advies): {v}. {t}",
            v = v.title(),
            t = text
        ),
    ))
}

/// De bewaarde verwachting van *Vannacht* (`weer-cache.json` in de gegevensmap), als die voor
/// deze plek is en niet ouder dan drie dagen.
pub fn cached_forecast(site: &Site) -> Option<Vec<Hour>> {
    let text =
        std::fs::read_to_string(nachtwacht_core::settings::data_dir().join("weer-cache.json"))
            .ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let near = |a: &serde_json::Value, b: f64| a.as_f64().is_some_and(|a| (a - b).abs() < 0.05);
    if !near(&v["lat"], site.lat_deg) || !near(&v["lon"], site.lon_deg) {
        return None;
    }
    let fetched = DateTime::parse_from_rfc3339(v["fetched"].as_str()?)
        .ok()?
        .with_timezone(&Utc);
    if Utc::now() - fetched > Duration::days(3) {
        return None;
    }
    weather::parse(&v["data"]).ok()
}

/// Voorgestelde volgorde: wie het eerst ondergaat (einde van het venster), gaat eerst; bij
/// gelijk de vroegste meridiaandoorgang. Doelen die vannacht niet kunnen, achteraan.
pub fn suggest_order(plan: &NightPlan, site: &Site, date: NaiveDate) -> Vec<usize> {
    let night = NightTimes::compute(site, date, plan.options.utc_offset_min);
    let start = plan
        .start
        .not_before
        .as_ref()
        .and_then(|p| night.resolve(p))
        .unwrap_or(night.sunset);
    let end = plan
        .start
        .night_end
        .as_ref()
        .and_then(|p| night.resolve(p))
        .unwrap_or_else(|| night.moment(TimeRef::AstronomicalDawn));
    let def = plan.options.min_altitude_deg;
    let mut keyed: Vec<(usize, i64, i64)> = plan
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let pos = block_pos(b);
            match sky::first_ok(&b.start, site, &night, pos, (start, end), def) {
                Some(a) => {
                    let z = sky::last_ok(&b.stop, site, &night, pos, (a, end), def);
                    let tr = site.next_meridian(pos.0, pos.1, start - Duration::hours(6));
                    (i, z.timestamp(), tr.timestamp())
                }
                None => (i, i64::MAX, i64::MAX),
            }
        })
        .collect();
    keyed.sort_by_key(|k| (k.1, k.2));
    keyed.into_iter().map(|k| k.0).collect()
}

/// Het plan in de voorgestelde volgorde. De stopvoorwaarden blijven zoals ze zijn: elk blok
/// loopt tot het klaar is of zijn eigen venster sluit (te laag, achter de horizon), en dan
/// komt het volgende. (Bewust niet "tot het volgende doel kan": dan zou een doel dat het
/// eerst ondergaat, wijken voor een doel dat nog uren te gaan heeft.)
pub fn apply_suggestion(plan: &NightPlan, site: &Site, date: NaiveDate) -> NightPlan {
    let order = suggest_order(plan, site, date);
    let mut p = plan.clone();
    p.blocks = order.iter().map(|&i| plan.blocks[i].clone()).collect();
    p
}

/// Kort overzicht als tekst (CLI en logboek).
pub fn describe(r: &PlanReport) -> String {
    let tz = chrono::FixedOffset::east_opt(r.utc_offset_min * 60)
        .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("0"));
    let hm = |t: DateTime<Utc>| t.with_timezone(&tz).format("%H:%M").to_string();
    let mut s = tr!(
        "Nacht van {d}: {a}–{b}, {h} uur echt donker\n",
        d = r.date.format("%Y-%m-%d").to_string(),
        a = hm(r.start),
        b = hm(r.end),
        h = format!("{:.1}", r.dark_hours)
    );
    for b in &r.blocks {
        let w = b
            .window
            .map(|(a, z)| format!("{}–{}", hm(a), hm(z)))
            .unwrap_or_else(|| tr!("geen venster").to_string());
        let p = b
            .planned
            .map(|(a, z)| format!("{}–{}", hm(a), hm(z)))
            .unwrap_or_else(|| "—".to_string());
        s.push_str(&tr!(
            "  {n}: venster {w}, gepland {p}, hoogst {m}°, {f}/{q} lights ({i} min)",
            n = b.name.clone(),
            w = w,
            p = p,
            m = format!("{:.0}", b.max_alt_deg),
            f = b.frames,
            q = b.frames_requested,
            i = format!("{:.0}", b.integration_s / 60.0)
        ));
        if let Some(t) = b.transit {
            s.push_str(&tr!(", meridiaan {t}", t = hm(t)));
        }
        if let Some(t) = b.flip_at {
            s.push_str(&tr!(", flip {t}", t = hm(t)));
        }
        s.push('\n');
    }
    s.push_str(&tr!(
        "Schijfruimte nodig: ongeveer {g} GB\n",
        g = format!("{:.1}", r.disk_bytes as f64 / 1e9)
    ));
    for i in &r.issues {
        let mark = match i.level {
            IssueLevel::Error => "✗",
            IssueLevel::Warning => "!",
            IssueLevel::Info => "·",
        };
        s.push_str(&format!("{mark} {}\n", i.text));
    }
    s
}
