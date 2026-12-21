//! Een doel over meerdere nachten: bijhouden hoeveel er al is opgenomen en alle nachten samen
//! stapelen.
//!
//! Een *project* is één object (OBJECT in de header) met alle nachten waarin er lights van
//! zijn. De nachten staan als mappen naast elkaar onder één hoofdmap (de map van *Automatisch*
//! of van de sequencer: `<map>/2026-01-15/…`). Er hoeft niets aangemaakt te worden: wie twee
//! nachten hetzelfde doel opneemt, heeft een project.
//!
//! - [`discover`] doorzoekt de hoofdmap en telt per object en per nacht de lights en de
//!   belichting. De inhoud van een nacht wordt bewaard in `<nacht>/nightgazer/inhoud.json`,
//!   zodat een volgende keer alleen nieuwe nachten gelezen worden.
//! - [`run`] stapelt alle nachten samen met [`session::run_nights`]: elke nacht met zijn eigen
//!   bias, darks en flat gekalibreerd, daarna samen uitgelijnd, gewogen en gestapeld. Het
//!   resultaat komt in `<map>/nightgazer/projecten/<object>/`.
//! - [`State`] bewaart per project het doel in uren, de nachten die je uitzet en de laatste
//!   stapel (`<map>/nightgazer/projecten.json`).
//!
//! Waarom alle subs samen en niet de stapels per nacht middelen: het verwerpen van
//! uitschieters (satellieten, vliegtuigen, hete pixels) werkt beter met meer subs tegelijk, en
//! elke sub krijgt een gewicht naar zijn eigen ruis, zodat een heldere nacht zwaarder telt
//! dan een nacht met maanlicht. Dat is ook de werkwijze die voor gewogen middelen met
//! verwerping wordt aangeraden (zie [`crate::integrate`] en [`crate::stack`]).

use crate::night::newest_frame;
use crate::session::{self, FrameKind, FrameMeta, Library, Options, Outcome, Plan, OUT_DIR};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

const CONTENT: &str = "inhoud.json";
const STATES: &str = "projecten.json";

/// Sleutel om namen van objecten te vergelijken: kleine letters, alleen letters en cijfers
/// ("M 42", "m42" en "M-42" zijn hetzelfde doel).
pub fn object_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Wat er van één filter in een nacht is.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterShare {
    pub filter: Option<String>,
    pub lights: usize,
    pub seconds: f64,
}

/// Eén nacht van een project.
#[derive(Debug, Clone, PartialEq)]
pub struct NightInfo {
    pub dir: PathBuf,
    /// Naam van de nachtmap (meestal de datum).
    pub name: String,
    /// Lights van dit object en hun belichting samen.
    pub lights: usize,
    pub seconds: f64,
    /// Kalibratieframes in deze nacht (van alle objecten samen).
    pub flats: usize,
    pub darks: usize,
    pub bias: usize,
    pub filters: Vec<FilterShare>,
}

/// Een object met de nachten waarin het is opgenomen (oudste eerst).
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    pub key: String,
    /// De naam zoals hij het vaakst in de headers staat.
    pub object: String,
    pub nights: Vec<NightInfo>,
}

impl Project {
    pub fn lights(&self) -> usize {
        self.nights.iter().map(|n| n.lights).sum()
    }

    /// Opgenomen belichting in seconden (alle lights, ook die het stapelen later afkeurt).
    pub fn seconds(&self) -> f64 {
        self.nights.iter().map(|n| n.seconds).sum()
    }

    /// Per filter over alle nachten.
    pub fn filters(&self) -> Vec<FilterShare> {
        let mut v: Vec<FilterShare> = vec![];
        for f in self.nights.iter().flat_map(|n| n.filters.iter()) {
            match v.iter_mut().find(|x| x.filter == f.filter) {
                Some(x) => {
                    x.lights += f.lights;
                    x.seconds += f.seconds;
                }
                None => v.push(f.clone()),
            }
        }
        v
    }

    /// De nachten die meedoen (zonder de uitgezette).
    pub fn active<'a>(&'a self, state: &'a State) -> impl Iterator<Item = &'a NightInfo> {
        self.nights
            .iter()
            .filter(|n| !state.excluded.contains(&n.name))
    }
}

// ---------------------------------------------------------------- inhoud van een nacht

#[derive(Serialize, Deserialize)]
struct CachedFrame {
    p: String,
    k: Option<String>,
    e: Option<f64>,
    i: Option<i64>,
    t: Option<f64>,
    o: Option<String>,
    s: Option<(usize, usize)>,
    f: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    versie: u32,
    aantal: usize,
    nieuwste: u64,
    frames: Vec<CachedFrame>,
}

fn kind_tag(k: FrameKind) -> &'static str {
    k.single()
}

fn kind_from(s: &str) -> Option<FrameKind> {
    FrameKind::ALL.into_iter().find(|k| k.single() == s)
}

/// De frames van een nacht, uit `inhoud.json` als er sindsdien niets bij is gekomen, anders
/// opnieuw gelezen ([`session::scan`]) en bewaard.
pub fn scan_cached(dir: &Path) -> Vec<FrameMeta> {
    let (newest, count) = newest_frame(dir);
    let stamp = newest
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file = dir.join(OUT_DIR).join(CONTENT);
    if let Some(c) = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| serde_json::from_str::<Cached>(&s).ok())
    {
        if c.versie == 1 && c.aantal == count && c.nieuwste == stamp {
            return c
                .frames
                .into_iter()
                .map(|f| FrameMeta {
                    path: dir.join(f.p),
                    kind: f.k.as_deref().and_then(kind_from),
                    exposure: f.e,
                    iso: f.i,
                    temp: f.t,
                    object: f.o,
                    size: f.s,
                    filter: f.f,
                })
                .collect();
        }
    }
    let frames = session::scan(dir);
    if count > 0 {
        let c = Cached {
            versie: 1,
            aantal: count,
            nieuwste: stamp,
            frames: frames
                .iter()
                .map(|f| CachedFrame {
                    p: f.path
                        .strip_prefix(dir)
                        .unwrap_or(&f.path)
                        .to_string_lossy()
                        .into_owned(),
                    k: f.kind.map(|k| kind_tag(k).to_string()),
                    e: f.exposure,
                    i: f.iso,
                    t: f.temp,
                    o: f.object.clone(),
                    s: f.size,
                    f: f.filter.clone(),
                })
                .collect(),
        };
        if std::fs::create_dir_all(dir.join(OUT_DIR)).is_ok() {
            let _ = std::fs::write(&file, serde_json::to_string(&c).unwrap_or_default());
        }
    }
    frames
}

/// De nachtmappen onder `root`: elke submap met opnames (zonder de uitvoermap en mappen die
/// met een punt beginnen), op naam gesorteerd. Staan de opnames direct in `root` (of in
/// mappen als LIGHT en DARK), dan is `root` zelf de enige nacht.
pub fn night_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return vec![];
    };
    let kind_dir = |name: &str| {
        let n = name.to_lowercase();
        ["light", "dark", "flat", "bias", "offset", "snapshot"]
            .iter()
            .any(|k| n.starts_with(k))
    };
    let mut dirs = vec![];
    let mut direct = false;
    for e in rd.flatten() {
        let p = e.path();
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        if p.is_dir() {
            if name.eq_ignore_ascii_case(OUT_DIR) || name.starts_with('.') {
                continue;
            }
            if kind_dir(&name) {
                direct = true;
            } else if newest_frame(&p).1 > 0 {
                dirs.push(p);
            }
        } else if matches!(
            p.extension()
                .and_then(|x| x.to_str())
                .map(|x| x.to_ascii_lowercase())
                .as_deref(),
            Some("fits" | "fit" | "fts" | "cr2")
        ) {
            direct = true;
        }
    }
    if direct {
        return vec![root.to_path_buf()];
    }
    dirs.sort();
    dirs
}

fn night_name(dir: &Path) -> String {
    dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "nacht".into())
}

/// Alle projecten onder `root`: per object de nachten met lights. Gesorteerd op opgenomen
/// belichting, de meeste eerst.
pub fn discover(root: &Path) -> Vec<Project> {
    let mut map: BTreeMap<String, (BTreeMap<String, usize>, Vec<NightInfo>)> = BTreeMap::new();
    for dir in night_dirs(root) {
        let frames = scan_cached(&dir);
        let count = |k: FrameKind| frames.iter().filter(|f| f.kind == Some(k)).count();
        let (flats, darks, bias) = (
            count(FrameKind::Flat),
            count(FrameKind::Dark),
            count(FrameKind::Bias),
        );
        let mut here: BTreeMap<String, NightInfo> = BTreeMap::new();
        for f in frames.iter().filter(|f| f.kind == Some(FrameKind::Light)) {
            let Some(obj) = f.object.as_deref().filter(|o| !object_key(o).is_empty()) else {
                continue;
            };
            let key = object_key(obj);
            *map.entry(key.clone())
                .or_default()
                .0
                .entry(obj.to_string())
                .or_default() += 1;
            let n = here.entry(key).or_insert_with(|| NightInfo {
                dir: dir.clone(),
                name: night_name(&dir),
                lights: 0,
                seconds: 0.0,
                flats,
                darks,
                bias,
                filters: vec![],
            });
            let e = f.exposure.unwrap_or(0.0);
            n.lights += 1;
            n.seconds += e;
            match n.filters.iter_mut().find(|x| x.filter == f.filter) {
                Some(x) => {
                    x.lights += 1;
                    x.seconds += e;
                }
                None => n.filters.push(FilterShare {
                    filter: f.filter.clone(),
                    lights: 1,
                    seconds: e,
                }),
            }
        }
        for (key, n) in here {
            map.entry(key).or_default().1.push(n);
        }
    }
    let mut v: Vec<Project> = map
        .into_iter()
        .map(|(key, (names, nights))| Project {
            object: names
                .iter()
                .max_by_key(|(_, c)| **c)
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| key.clone()),
            key,
            nights,
        })
        .collect();
    v.sort_by(|a, b| b.seconds().total_cmp(&a.seconds()));
    v
}

/// Het project van één object onder `root` (`None` als er geen lights van zijn).
pub fn find(root: &Path, object: &str) -> Option<Project> {
    let key = object_key(object);
    discover(root).into_iter().find(|p| p.key == key)
}

/// Opgenomen belichting (seconden) van `object` in de nachten onder `root`, zonder de nacht
/// `except` (de nacht die nu loopt). Voor de sequencer, die tot een totaal doorgaat.
pub fn collected_seconds(root: &Path, object: &str, except: Option<&Path>) -> f64 {
    let Some(p) = find(root, object) else {
        return 0.0;
    };
    let states = load_states(root);
    let st = states.get(&p.key).cloned().unwrap_or_default();
    p.active(&st)
        .filter(|n| except.is_none_or(|e| n.dir != e))
        .map(|n| n.seconds)
        .sum()
}

// ---------------------------------------------------------------- toestand

/// De laatste keer dat een project gestapeld is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastStack {
    /// Datum (JJJJ-MM-DD).
    #[serde(rename = "datum")]
    pub date: String,
    #[serde(rename = "beeld")]
    pub stack: String,
    #[serde(rename = "gebruikt")]
    pub used: usize,
    #[serde(rename = "totaal")]
    pub total: usize,
    /// Belichting van de gebruikte subs in seconden.
    #[serde(rename = "integratie_s")]
    pub integration: f64,
    #[serde(rename = "nachten")]
    pub nights: Vec<String>,
    /// Lights in het project toen er gestapeld werd (om te zien of er nieuwe bij zijn).
    #[serde(rename = "lights")]
    pub lights: usize,
    /// Per nacht wat er in de stapel zit.
    #[serde(rename = "per_nacht")]
    pub shares: Vec<Share>,
}

/// Het aandeel van één nacht in de laatste stapel.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Share {
    #[serde(rename = "nacht")]
    pub name: String,
    #[serde(rename = "gebruikt")]
    pub used: usize,
    #[serde(rename = "totaal")]
    pub total: usize,
    /// Mediaan van de FWHM van de gebruikte subs in pixels (0 = onbekend).
    pub fwhm: f32,
}

/// Wat je over een project hebt ingesteld en wat er het laatst mee gedaan is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Hoeveel uur belichting je in totaal wilt.
    #[serde(rename = "doel_uren", skip_serializing_if = "Option::is_none")]
    pub goal_hours: Option<f64>,
    /// Nachten (mapnamen) die niet meedoen.
    #[serde(rename = "uit", skip_serializing_if = "Vec::is_empty")]
    pub excluded: Vec<String>,
    #[serde(rename = "laatste", skip_serializing_if = "Option::is_none")]
    pub last: Option<LastStack>,
}

impl State {
    /// Deel van het doel dat is opgenomen (0..1), als er een doel is.
    pub fn progress(&self, p: &Project) -> Option<f64> {
        let goal = self.goal_hours.filter(|g| *g > 0.0)?;
        let secs: f64 = p.active(self).map(|n| n.seconds).sum();
        Some((secs / (goal * 3600.0)).min(1.0))
    }

    /// Zijn er lights bijgekomen (of nachten aan- of uitgezet) sinds de laatste stapel?
    pub fn stale(&self, p: &Project) -> bool {
        match &self.last {
            None => true,
            Some(l) => {
                let names: Vec<String> = p.active(self).map(|n| n.name.clone()).collect();
                let lights: usize = p.active(self).map(|n| n.lights).sum();
                l.lights != lights || l.nights != names
            }
        }
    }
}

fn states_file(root: &Path) -> PathBuf {
    root.join(OUT_DIR).join(STATES)
}

/// De toestand van alle projecten onder `root` (sleutel = [`object_key`]).
pub fn load_states(root: &Path) -> BTreeMap<String, State> {
    std::fs::read_to_string(states_file(root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// De toestand van één project bewaren.
pub fn save_state(root: &Path, key: &str, state: &State) -> std::io::Result<()> {
    let mut all = load_states(root);
    all.insert(key.to_string(), state.clone());
    std::fs::create_dir_all(root.join(OUT_DIR))?;
    let tmp = states_file(root).with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default())?;
    std::fs::rename(tmp, states_file(root))
}

// ---------------------------------------------------------------- stapelen

/// De uitvoermap van een project.
pub fn out_dir(root: &Path, object: &str) -> PathBuf {
    root.join(OUT_DIR)
        .join("projecten")
        .join(session::safe_name(object))
}

/// Per nacht die meedoet een plan voor de lights van dit object, met de kalibratieframes en
/// de bibliotheek van die nacht. Nachten met minder dan één light vallen af.
pub fn plans(project: &Project, state: &State, lib: &Library) -> Vec<Plan> {
    project
        .active(state)
        .filter_map(|n| {
            let frames: Vec<FrameMeta> = scan_cached(&n.dir)
                .into_iter()
                .filter(|f| {
                    f.kind != Some(FrameKind::Light)
                        || f.object.as_deref().map(object_key).as_deref() == Some(&project.key)
                })
                .collect();
            let p = session::plan(&n.dir, &frames, lib);
            (!p.lights.is_empty()).then_some(p)
        })
        .collect()
}

/// Alle nachten van een project samen stapelen en de uitkomst bij de toestand bewaren.
pub fn run(
    root: &Path,
    project: &Project,
    lib: &mut Library,
    opts: &Options,
    cancel: Option<Arc<AtomicBool>>,
    mut progress: impl FnMut(&str),
) -> Result<Outcome, crate::fits::FitsError> {
    let mut state = load_states(root)
        .get(&project.key)
        .cloned()
        .unwrap_or_default();
    let plans = plans(project, &state, lib);
    if plans.is_empty() {
        return Err(crate::fits::FitsError::Invalid(
            tr!("geen nachten om te stapelen").into(),
        ));
    }
    progress(&tr!(
        "Project {a}: {n} nachten",
        a = project.object.clone(),
        n = plans.len()
    ));
    for p in &plans {
        for w in &p.warnings {
            progress(&format!("⚠ {}: {w}", night_name(&p.dir)));
        }
    }
    let out = out_dir(root, &project.object);
    let outcome = session::run_nights(&plans, &out, lib, opts, cancel, &mut progress)?;
    state.last = Some(LastStack {
        date: session::today(),
        stack: outcome.stack.display().to_string(),
        used: outcome.used,
        total: outcome.total,
        integration: outcome.integration,
        nights: project.active(&state).map(|n| n.name.clone()).collect(),
        lights: project.active(&state).map(|n| n.lights).sum(),
        shares: outcome
            .nights
            .iter()
            .map(|n| Share {
                name: n.name.clone(),
                used: n.used,
                total: n.total,
                fwhm: n.fwhm,
            })
            .collect(),
    });
    let _ = save_state(root, &project.key, &state);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::tests::{write_frame, write_frame_object};

    /// Twee nachten M42 (de eerste met darks, de tweede met een eigen dark-set en een ander
    /// object erbij) en een derde nacht met alleen een ander object.
    fn three_nights(root: &Path) {
        let n1 = root.join("2026-01-10");
        let n2 = root.join("2026-01-12");
        let n3 = root.join("2026-01-13");
        for d in [&n1, &n2, &n3] {
            std::fs::create_dir_all(d.join("lights")).unwrap();
        }
        std::fs::create_dir_all(n1.join("darks")).unwrap();
        std::fs::create_dir_all(n2.join("darks")).unwrap();
        for i in 0..4 {
            write_frame(
                &n1.join("lights"),
                &format!("a{i}.fits"),
                "LIGHT",
                120.0,
                0.1,
                true,
            );
        }
        for i in 0..3 {
            write_frame(
                &n2.join("lights"),
                &format!("b{i}.fits"),
                "LIGHT",
                120.0,
                0.12,
                true,
            );
            write_frame(
                &n1.join("darks"),
                &format!("d{i}.fits"),
                "DARK",
                120.0,
                0.05,
                false,
            );
            write_frame(
                &n2.join("darks"),
                &format!("e{i}.fits"),
                "DARK",
                120.0,
                0.06,
                false,
            );
        }
        write_frame_object(&n2.join("lights"), "x0.fits", "NGC 7000");
        write_frame_object(&n3.join("lights"), "y0.fits", "NGC 7000");
        write_frame_object(&n3.join("lights"), "y1.fits", "ngc7000");
    }

    #[test]
    fn keys_ignore_spacing_and_case() {
        assert_eq!(object_key("M 42"), "m42");
        assert_eq!(object_key("m-42"), object_key("M42"));
        assert_ne!(object_key("M42"), object_key("M43"));
    }

    #[test]
    fn discover_counts_per_object_and_night() {
        let tmp = tempfile::tempdir().unwrap();
        three_nights(tmp.path());
        let ps = discover(tmp.path());
        assert_eq!(ps.len(), 2);
        let m42 = &ps[0];
        assert_eq!(m42.object, "M42");
        assert_eq!(m42.nights.len(), 2);
        assert_eq!(m42.lights(), 7);
        assert!((m42.seconds() - 840.0).abs() < 1e-6);
        assert_eq!(m42.nights[0].name, "2026-01-10");
        assert_eq!(m42.nights[0].darks, 3);
        let ngc = &ps[1];
        assert_eq!(ngc.key, "ngc7000");
        assert_eq!(ngc.object, "NGC 7000");
        assert_eq!(ngc.nights.len(), 2);
        assert_eq!(ngc.lights(), 3);
        // de inhoud is bewaard en een tweede keer geeft hetzelfde
        assert!(tmp
            .path()
            .join("2026-01-10")
            .join(OUT_DIR)
            .join(CONTENT)
            .exists());
        assert_eq!(discover(tmp.path()), ps);
        // de sequencer telt de lopende nacht niet mee
        let n2 = tmp.path().join("2026-01-12");
        assert!((collected_seconds(tmp.path(), "m 42", Some(&n2)) - 480.0).abs() < 1e-6);
        assert_eq!(collected_seconds(tmp.path(), "M31", None), 0.0);
    }

    #[test]
    fn stack_all_nights_with_their_own_darks() {
        let tmp = tempfile::tempdir().unwrap();
        three_nights(tmp.path());
        let root = tmp.path();
        let p = find(root, "M42").unwrap();
        let mut lib = Library::open(root.join("bib"));
        let mut log = vec![];
        let out = run(root, &p, &mut lib, &Options::default(), None, |m| {
            log.push(m.to_string())
        })
        .unwrap();
        assert_eq!(out.total, 7, "{log:?}");
        assert!(out.used >= 6, "{log:?}");
        assert!(out.stack.starts_with(out_dir(root, "M42")));
        assert!(out.stack.exists());
        assert_eq!(out.nights.len(), 2);
        assert_eq!(out.nights[0].name, "2026-01-10");
        assert_eq!(out.nights[0].total, 4);
        assert_eq!(out.nights[1].total, 3);
        assert!(out.subs.iter().all(|s| s.night.is_some()));
        // elke nacht zijn eigen master dark, in zijn eigen map
        for n in ["2026-01-10", "2026-01-12"] {
            assert!(
                root.join(n)
                    .join(OUT_DIR)
                    .join("master_dark_120s.fits")
                    .exists(),
                "{n}"
            );
        }
        // de gekalibreerde subs staan per nacht in de projectmap
        assert!(out_dir(root, "M42")
            .join("gekalibreerd")
            .join("2026-01-12")
            .join("b0_c.fits")
            .exists());
        // toestand: gestapeld en niet verouderd; een nieuwe light maakt hem verouderd
        let st = load_states(root)[&p.key].clone();
        let last = st.last.clone().unwrap();
        assert_eq!(last.total, 7);
        assert_eq!(last.nights.len(), 2);
        assert_eq!(last.shares.len(), 2);
        assert_eq!(last.shares[1].total, 3);
        assert!(!st.stale(&p));
        write_frame(
            &root.join("2026-01-12").join("lights"),
            "b9.fits",
            "LIGHT",
            120.0,
            0.12,
            true,
        );
        let p2 = find(root, "M42").unwrap();
        assert_eq!(p2.lights(), 8);
        assert!(st.stale(&p2));
    }

    #[test]
    fn excluded_night_and_goal() {
        let tmp = tempfile::tempdir().unwrap();
        three_nights(tmp.path());
        let root = tmp.path();
        let p = find(root, "M42").unwrap();
        let st = State {
            goal_hours: Some(0.5),
            excluded: vec!["2026-01-10".into()],
            last: None,
        };
        save_state(root, &p.key, &st).unwrap();
        assert_eq!(load_states(root)[&p.key], st);
        // 360 s van 1800 s
        assert!((st.progress(&p).unwrap() - 0.2).abs() < 1e-9);
        assert!((collected_seconds(root, "M42", None) - 360.0).abs() < 1e-6);
        let lib = Library::open(root.join("bib"));
        let pl = plans(&p, &st, &lib);
        assert_eq!(pl.len(), 1);
        assert_eq!(pl[0].lights.len(), 3);
    }
}
