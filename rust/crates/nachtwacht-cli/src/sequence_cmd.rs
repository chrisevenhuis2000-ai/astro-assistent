//! `nightgazer-cli sequentie`: nachtplannen (`.ngseq`) maken, tonen, controleren, proefdraaien
//! tegen de simulator en echt draaien (of hervatten na een onderbreking).

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{NaiveDate, Utc};
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::manager::DeviceHub;
use nachtwacht_devices::DeviceKind;
use nachtwacht_sequence::model::*;
use nachtwacht_sequence::planner::{self, Equipment};
use nachtwacht_sequence::{
    dry_run, engine, Checkpoint, Engine, EventKind, Level, NightTimes, Outcome, ResumeMode, Rig,
    SeqEvent, SimOptions, SimRig, Site, StartOptions,
};
use nachtwacht_solve::{download, SolveService};

pub const HELP: &str =
    "  Sequencer (een hele nacht onbemand; plannen in <gegevensmap>/sequenties of een eigen pad):
  nightgazer-cli sequentie nieuw PLAN --doel NAAM [--doel NAAM ...]
                                       nieuw plan: per doel een blok lights (naam uit de
                                       catalogus of een bewaarde kadrering)
      [--belichting 180] [--aantal 40] [--iso 800] [--dither 1] [--min-hoogte 30]
      [--darks N] (N darks per combinatie aan het eind) [--onbemand] [--verwerken] [--mailen]
  nightgazer-cli sequentie toon [PLAN]  de plannen, of wat een plan doet
  nightgazer-cli sequentie controleer PLAN vensters, opnames die passen, flip, schijfruimte,
                                       weer (advies) en fouten in het plan
      [--datum JJJJ-MM-DD] [--volgorde] (doelen op volgorde van ondergaan zetten en bewaren)
  nightgazer-cli sequentie proef PLAN  de hele nacht versneld tegen de simulator (tijdlijn);
                                       met --flatpaneel en --rotator doet de simulator die erbij
      [--datum JJJJ-MM-DD] [--uit MAP] (standaard een tijdelijke map)
  nightgazer-cli sequentie start PLAN  echt draaien met de apparatuur uit de app
      [--sim] (de simulator, versneld) [--opnieuw] (niet hervatten) [--onbemand]
      [--uit MAP] (standaard de map van Automatisch)
      Tijdens het draaien (letter + Enter): p pauze, h hervat, s stop na deze opname,
      n nu stoppen, o doel overslaan, j / nee antwoord op een vraag.
  nightgazer-cli sequentie hervat PLAN  een onderbroken nacht verder (zelfde opties als start)
";

/// Pad van een plan: een bestaand pad, of een naam in de plannenmap (`.ngseq` erbij).
fn plan_path(arg: &str) -> PathBuf {
    let p = PathBuf::from(arg);
    if p.exists() {
        return p;
    }
    let with_ext = if p.extension().is_some_and(|e| e == PLAN_EXTENSION) {
        p.clone()
    } else {
        PathBuf::from(format!("{arg}.{PLAN_EXTENSION}"))
    };
    if p.components().count() > 1 || p.is_absolute() {
        with_ext
    } else {
        plans_dir().join(with_ext)
    }
}

struct Args<'a> {
    words: Vec<&'a str>,
    flags: Vec<&'a str>,
    values: Vec<(&'a str, &'a str)>,
}

const WITH_VALUE: [&str; 11] = [
    "--doel",
    "--belichting",
    "--aantal",
    "--iso",
    "--dither",
    "--min-hoogte",
    "--darks",
    "--datum",
    "--uit",
    "--wachten",
    "--snelheid",
];

fn parse(args: &[String]) -> Result<Args<'_>, String> {
    let mut a = Args {
        words: Vec::new(),
        flags: Vec::new(),
        values: Vec::new(),
    };
    let mut it = args.iter();
    while let Some(x) = it.next() {
        if WITH_VALUE.contains(&x.as_str()) {
            let v = it.next().ok_or_else(|| format!("{x} zonder waarde"))?;
            a.values.push((x.as_str(), v.as_str()));
        } else if x.starts_with("--") {
            a.flags.push(x.as_str());
        } else {
            a.words.push(x.as_str());
        }
    }
    Ok(a)
}

impl Args<'_> {
    fn flag(&self, f: &str) -> bool {
        self.flags.contains(&f)
    }

    fn value(&self, k: &str) -> Option<&str> {
        self.values.iter().rev().find(|v| v.0 == k).map(|v| v.1)
    }

    fn all(&self, k: &str) -> Vec<&str> {
        self.values
            .iter()
            .filter(|v| v.0 == k)
            .map(|v| v.1)
            .collect()
    }

    fn num<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.value(k)
            .map(|v| {
                v.replace(',', ".")
                    .parse::<T>()
                    .map_err(|_| format!("{k}: geen getal: {v}"))
            })
            .transpose()
    }

    fn date(&self) -> Result<Option<NaiveDate>, String> {
        self.value("--datum")
            .map(|v| {
                NaiveDate::parse_from_str(v, "%Y-%m-%d")
                    .map_err(|_| format!("ongeldige datum: {v}"))
            })
            .transpose()
    }

    fn plan_arg(&self) -> Result<PathBuf, String> {
        self.words
            .first()
            .map(|w| plan_path(w))
            .ok_or_else(|| format!("geef een plan op\n{HELP}"))
    }
}

pub fn run(args: &[String], s: &Settings) -> Result<(), String> {
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err(HELP.into());
    };
    let a = parse(&args[1..])?;
    match cmd {
        "nieuw" => new_plan(&a, s),
        "toon" => show(&a),
        "controleer" => check(&a, s),
        "proef" => proef(&a, s),
        "start" => start(&a, s, false),
        "hervat" => start(&a, s, true),
        _ => Err(HELP.into()),
    }
}

fn load(path: &Path) -> Result<NightPlan, String> {
    NightPlan::load(path).map_err(|e| format!("{}: {e}", path.display()))
}

// ───────────────────────────── nieuw ─────────────────────────────

fn new_plan(a: &Args, s: &Settings) -> Result<(), String> {
    let path = a.plan_arg()?;
    if path.exists() && !a.flag("--overschrijf") {
        return Err(format!(
            "{} bestaat al (gebruik --overschrijf om te vervangen)",
            path.display()
        ));
    }
    let names = a.all("--doel");
    if names.is_empty() {
        return Err(
            "geef minstens één doel op met --doel NAAM (bv. --doel M42 --doel \"NGC 7000\")".into(),
        );
    }
    let exposure = a.num::<f64>("--belichting")?.unwrap_or(180.0);
    let count = a.num::<u32>("--aantal")?.unwrap_or(40);
    let iso = a.num::<u32>("--iso")?.unwrap_or(800);
    let dither = a.num::<u32>("--dither")?;
    let min_alt = a.num::<f64>("--min-hoogte")?;
    let stem = path
        .file_stem()
        .map(|x| x.to_string_lossy().to_string())
        .unwrap_or_else(|| "nacht".into());
    let mut b = NightPlan::builder(&stem);
    // Canon: FITS (met het doel, voor de verwerking) en het CR2 in `.origineel`
    let save = Equipment::from_settings(s).default_save();
    for n in &names {
        let target = match target_from_framing(s, n) {
            Some(t) => t,
            None => {
                let (name, ra, dec) = crate::devices_cmd::target(&[*n])?;
                Target::new(if name.is_empty() { n } else { &name }, ra, dec)
            }
        };
        let mut block = TargetBlock::new(target)
            .set(CaptureSet::lights(exposure, count).iso(iso).save(save))
            .options(TargetOptions {
                dither_every: dither,
                ..TargetOptions::default()
            });
        block.start.min_altitude_deg = min_alt;
        b = b.block(block);
    }
    let mut end = EndActions {
        process: a.flag("--verwerken"),
        notify_mail: a.flag("--mailen"),
        ..EndActions::default()
    };
    if let Some(n) = a.num::<u32>("--darks")? {
        end.darks = Some(DarkSession {
            per_combination: n,
            ..DarkSession::default()
        });
    }
    let mut plan = b.end(end).unattended(a.flag("--onbemand")).build();
    if plan.blocks.len() > 1 {
        // op volgorde van ondergaan; elk blok wijkt voor het volgende
        let site = Site::from_settings(s);
        let date = NightTimes::date_for(&site, Utc::now());
        plan = planner::apply_suggestion(&plan, &site, date);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    plan.save(&path).map_err(|e| e.to_string())?;
    println!("Plan bewaard: {}", path.display());
    print!("{}", describe_plan(&plan));
    println!(
        "Controleren: nightgazer-cli sequentie controleer {}",
        path.display()
    );
    Ok(())
}

// ───────────────────────────── toon ─────────────────────────────

fn show(a: &Args) -> Result<(), String> {
    if a.words.is_empty() {
        let dir = plans_dir();
        let plans = list_plans(&dir);
        if plans.is_empty() {
            println!(
                "Nog geen plannen in {}. Maak er een met: nightgazer-cli sequentie nieuw NAAM --doel M42",
                dir.display()
            );
        }
        for p in plans {
            match NightPlan::load(&p) {
                Ok(plan) => println!(
                    "{:<28} {} doel(en)  {}",
                    p.file_stem().unwrap_or_default().to_string_lossy(),
                    plan.active_blocks().count(),
                    plan.note
                ),
                Err(e) => println!(
                    "{:<28} onleesbaar: {e}",
                    p.file_stem().unwrap_or_default().to_string_lossy()
                ),
            }
        }
        return Ok(());
    }
    let path = a.plan_arg()?;
    let plan = load(&path)?;
    println!("{}", path.display());
    print!("{}", describe_plan(&plan));
    Ok(())
}

fn cond_text(c: &Conditions) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(p) = &c.after {
        v.push(format!("vanaf {}", p.describe()));
    }
    if let Some(p) = &c.until {
        v.push(format!("tot {}", p.describe()));
    }
    if let Some(h) = c.min_altitude_deg {
        v.push(format!("hoogte ≥ {h:.0}°"));
    }
    if !c.above_horizon {
        v.push("balkonhorizon telt niet".into());
    }
    if let Some(w) = c.hour_angle {
        v.push(format!("uurhoek {:+.1} … {:+.1} u", w.from_h, w.to_h));
    }
    match &c.moon {
        Some(MoonRule::Down) => v.push("maan onder".into()),
        Some(MoonRule::Up) => v.push("maan op".into()),
        Some(MoonRule::MinSeparation { min_deg }) => v.push(format!("≥ {min_deg:.0}° van de maan")),
        None => {}
    }
    if let Some(n) = c.max_loops {
        v.push(format!("hoogstens {n} rondes"));
    }
    if let Some(m) = c.max_integration_min {
        v.push(format!("hoogstens {m:.0} min belichting"));
    }
    if let Some(h) = c.project_hours {
        v.push(format!("tot {h:.1} uur over alle nachten"));
    }
    if c.until_next_target {
        v.push("tot het volgende doel kan".into());
    }
    v
}

fn describe_plan(p: &NightPlan) -> String {
    let mut s = format!("Plan \"{}\" (indeling {})\n", p.name, p.version);
    if !p.note.is_empty() {
        s.push_str(&format!("  {}\n", p.note));
    }
    let tp = |t: &Option<TimePoint>| t.as_ref().map(|x| x.describe()).unwrap_or("-".into());
    s.push_str(&format!(
        "  Begin: niet voor {}; einde van de nacht: {}\n",
        tp(&p.start.not_before),
        tp(&p.start.night_end)
    ));
    for (i, b) in p.blocks.iter().enumerate() {
        let t = &b.target;
        s.push_str(&format!(
            "  {}. {}{}  RA {:.3} h  Dec {:+.2}°{}\n",
            i + 1,
            t.name,
            if b.enabled { "" } else { " (uit)" },
            t.ra_h,
            t.dec_deg,
            if t.panels.is_empty() {
                String::new()
            } else {
                format!("  mozaïek van {} panelen", t.panels.len())
            }
        ));
        for set in &b.sets {
            s.push_str(&format!(
                "       {} × {}{}\n",
                set.count,
                set.label(),
                if set.enabled { "" } else { " (uit)" }
            ));
        }
        let st = cond_text(&b.start);
        if !st.is_empty() {
            s.push_str(&format!("       start: {}\n", st.join(", ")));
        }
        let sp = cond_text(&b.stop);
        if !sp.is_empty() {
            s.push_str(&format!("       stop: {}\n", sp.join(", ")));
        }
        let o = &b.options;
        let mut opts = Vec::new();
        if o.centre {
            opts.push("centreren".to_string());
        }
        if o.guide {
            opts.push(match o.dither_every {
                Some(0) => "geleiden, niet ditheren".to_string(),
                Some(n) => format!("geleiden, dither elke {n}"),
                None => "geleiden, dither zoals in de app".to_string(),
            });
        }
        if o.repeat {
            opts.push("herhalen".into());
        }
        if !opts.is_empty() {
            s.push_str(&format!("       {}\n", opts.join(", ")));
        }
    }
    let e = &p.end;
    let mut end = Vec::new();
    if e.stop_guiding {
        end.push("geleiden stoppen".to_string());
    }
    if e.park {
        end.push("parkeren".into());
    }
    if let Some(d) = &e.darks {
        end.push(format!("darks ({} per combinatie)", d.per_combination));
    }
    if e.camera == CameraEnd::WarmUp {
        end.push("camera opwarmen".into());
    }
    if e.process {
        end.push("verwerken".into());
    }
    if e.notify_mail {
        end.push("mail".into());
    }
    s.push_str(&format!(
        "  Aan het eind: {}\n",
        if end.is_empty() {
            "niets".to_string()
        } else {
            end.join(", ")
        }
    ));
    let f = &p.options.flip;
    s.push_str(&format!(
        "  Meridian flip: {}; {}\n",
        if f.enabled {
            format!("{:.0} min na de meridiaan", f.minutes_past)
        } else {
            "uit".to_string()
        },
        if p.options.unattended {
            "onbemand"
        } else {
            "bemand"
        }
    ));
    s
}

// ───────────────────────────── controleer ─────────────────────────────

fn output_root(a: &Args, s: &Settings) -> PathBuf {
    a.value("--uit")
        .map(PathBuf::from)
        .unwrap_or_else(|| StartOptions::from_settings(s).output_root)
}

fn check(a: &Args, s: &Settings) -> Result<(), String> {
    let path = a.plan_arg()?;
    let mut plan = load(&path)?;
    let site = Site::from_settings(s);
    let date = a
        .date()?
        .unwrap_or_else(|| NightTimes::date_for(&site, Utc::now()));
    if a.flag("--volgorde") {
        plan = planner::apply_suggestion(&plan, &site, date);
        plan.save(&path).map_err(|e| e.to_string())?;
        let names: Vec<&str> = plan.blocks.iter().map(|b| b.target.name.as_str()).collect();
        println!("Nieuwe volgorde bewaard: {}", names.join(" → "));
    }
    let mut equip = Equipment::from_settings(s);
    equip.has_solver = download::active_path().is_file();
    let root = output_root(a, s);
    let probe = existing_parent(&root);
    let free = nachtwacht_sequence::clock::free_bytes(&probe);
    let forecast = planner::cached_forecast(&site);
    let night_dir = nachtwacht_sequence::night_dir(&plan, &StartOptions::new(root.clone()), date);
    let earlier = planner::earlier_integration(&plan, &night_dir);
    let r = planner::analyse_with(
        &plan,
        &site,
        date,
        &equip,
        free,
        forecast.as_deref(),
        &earlier,
    );
    print!("{}", planner::describe(&r));
    let order = planner::suggest_order(&plan, &site, date);
    if order.iter().enumerate().any(|(i, &k)| i != k) {
        let names: Vec<&str> = order
            .iter()
            .map(|&i| plan.blocks[i].target.name.as_str())
            .collect();
        println!(
            "Tip: de volgorde {} past beter (eerst wat het eerst ondergaat); --volgorde zet hem zo.",
            names.join(" → ")
        );
    }
    if r.ok() {
        println!("Het plan is in orde.");
        Ok(())
    } else {
        Err(format!(
            "Het plan heeft {} fout(en); zie hierboven.",
            r.errors().count()
        ))
    }
}

fn existing_parent(p: &Path) -> PathBuf {
    let mut q = p.to_path_buf();
    while !q.exists() {
        match q.parent() {
            Some(x) => q = x.to_path_buf(),
            None => return PathBuf::from("."),
        }
    }
    q
}

// ───────────────────────────── proef ─────────────────────────────

fn print_event(e: &SeqEvent, offset_min: i32) {
    if matches!(e.kind, EventKind::State(_)) {
        return;
    }
    let tz = chrono::FixedOffset::east_opt(offset_min * 60)
        .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).unwrap());
    let mark = match e.level {
        Level::Info => " ",
        Level::Warn => "!",
        Level::Error => "✗",
    };
    println!(
        "{} {mark} {}",
        e.time.with_timezone(&tz).format("%H:%M:%S"),
        e.text
    );
}

fn offset_for(plan: &NightPlan, site: &Site, date: NaiveDate) -> i32 {
    NightTimes::compute(site, date, plan.options.utc_offset_min).utc_offset_min
}

fn summary(snap: &nachtwacht_sequence::Snapshot) {
    println!();
    for b in &snap.blocks {
        println!(
            "  {:<24} {:>4} opnames  {:>6.0} min{}",
            b.name,
            b.frames,
            b.integration_s / 60.0,
            b.reason
                .as_ref()
                .map(|r| format!("  ({r})"))
                .unwrap_or_default()
        );
    }
    if snap.frames_retaken > 0 {
        println!("  {} opname(s) overgedaan", snap.frames_retaken);
    }
    if let Some(d) = &snap.night_dir {
        println!("  Map: {}", d.display());
    }
}

fn proef(a: &Args, s: &Settings) -> Result<(), String> {
    let path = a.plan_arg()?;
    let plan = load(&path)?;
    let site = Site::from_settings(s);
    let date = a
        .date()?
        .unwrap_or_else(|| NightTimes::date_for(&site, Utc::now()));
    let offset = offset_for(&plan, &site, date);
    let o = SimOptions {
        site,
        night: Some(date),
        output_root: a.value("--uit").map(PathBuf::from),
        flat_panel: a.flag("--flatpaneel"),
        rotator: a.flag("--rotator"),
        ..SimOptions::default()
    };
    println!("Proefnacht van {date} tegen de simulator (versneld)…");
    let r = dry_run(&plan, &o, |e| print_event(e, offset))?;
    summary(&r.snapshot);
    println!("  Echte duur: {:.1} s", r.wall.as_secs_f64());
    match r.outcome {
        Some(Outcome::Completed) | Some(Outcome::Stopped) => Ok(()),
        Some(o) => Err(o.describe()),
        None => Err("De proefnacht liep niet af binnen de tijd.".into()),
    }
}

// ───────────────────────────── start / hervat ─────────────────────────────

/// Bediening via de terminal: één letter per regel.
fn console(engine: Arc<Engine>) {
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let w = line.trim().to_lowercase();
            let prompt = engine.snapshot().prompt;
            match w.as_str() {
                "p" | "pauze" => engine.pause(),
                "h" | "hervat" => engine.resume(),
                "s" | "stop" => engine.stop_after_frame(),
                "n" | "nu" => engine.stop_now(),
                "o" | "overslaan" => engine.skip_target(),
                "j" | "ja" => match prompt {
                    Some(p) => engine.confirm(p.id, true),
                    None => println!("(er staat geen vraag open)"),
                },
                "nee" => match prompt {
                    Some(p) => engine.confirm(p.id, false),
                    None => println!("(er staat geen vraag open)"),
                },
                "" => {}
                _ => println!("p pauze · h hervat · s stop na deze opname · n nu stoppen · o doel overslaan · j/nee antwoord"),
            }
            if engine.is_finished() {
                break;
            }
        }
    });
}

fn follow(engine: &Arc<Engine>, offset: i32) -> Option<Outcome> {
    let mut seen = 0;
    let mut asked = None;
    loop {
        for e in engine.events_since(seen) {
            seen = e.seq;
            print_event(&e, offset);
        }
        let snap = engine.snapshot();
        if let Some(p) = &snap.prompt {
            if asked != Some(p.id) {
                asked = Some(p.id);
                println!(">> {}  (j = gedaan, nee = overslaan)", p.text);
            }
        }
        if engine.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    for e in engine.events_since(seen) {
        print_event(&e, offset);
    }
    let out = engine.wait(Duration::from_secs(5));
    summary(&engine.snapshot());
    out
}

fn wants(plan: &NightPlan, f: impl Fn(&TargetOptions) -> bool) -> bool {
    plan.active_blocks().any(|(_, b)| f(&b.options))
}

fn start(a: &Args, s: &Settings, resume: bool) -> Result<(), String> {
    let path = a.plan_arg()?;
    let plan = load(&path)?;
    let sim = a.flag("--sim");
    let site = Site::from_settings(s);
    let date = NightTimes::date_for(&site, Utc::now());
    let offset = offset_for(&plan, &site, date);
    let mut opts = StartOptions {
        output_root: output_root(a, s),
        night: Some(date),
        resume: if a.flag("--opnieuw") {
            ResumeMode::Fresh
        } else {
            ResumeMode::Auto
        },
        unattended: a.flag("--onbemand").then_some(true),
    };
    let dir = engine::night_dir(&plan, &opts, date);
    let found = Checkpoint::load_for(&plan, date, &dir);
    if resume {
        if found.is_none() {
            return Err(format!(
                "Geen onderbroken nacht voor dit plan in {}. Start hem met: nightgazer-cli sequentie start {}",
                dir.display(),
                path.display()
            ));
        }
        opts.resume = ResumeMode::Auto;
    } else if found.is_some() && opts.resume == ResumeMode::Auto {
        println!("Er is al een onderbroken nacht voor dit plan: die gaat verder (--opnieuw om opnieuw te beginnen).");
    }
    let _sim_rig;
    let _hub;
    let rig = if sim {
        let o = SimOptions {
            site: site.clone(),
            night: Some(date),
            ..SimOptions::default()
        };
        let start =
            nachtwacht_sequence::simulate::default_start(&plan, &site, date).max(Utc::now());
        let r = SimRig::new(&o, start)?;
        let rig = r.rig.clone();
        _sim_rig = r;
        println!("Met de simulator (versneld).");
        rig
    } else {
        let devices = crate::devices_cmd::Rig::new(s, false);
        devices.open(DeviceKind::Mount)?;
        devices.open(DeviceKind::Camera)?;
        let hub: Arc<DeviceHub> = devices.hub.clone();
        _hub = devices;
        let mut rig = Rig::new(hub).with_settings(s);
        if wants(&plan, |o| o.guide) {
            let (set, _) = crate::guiding_cmd::settings_from(s, &[])?;
            match crate::guiding_cmd::connect(&set) {
                Ok(g) => rig.guider = Some(g),
                Err(e) => println!("! PHD2: {e} — er wordt ongeleid opgenomen."),
            }
        }
        if wants(&plan, |o| o.centre) {
            match download::open_default() {
                Ok(cat) => rig.solver = Some(Arc::new(SolveService::new(Arc::new(cat)))),
                Err(e) => println!(
                    "! Sterrencatalogus: {e} — er wordt niet gecentreerd (nachtwacht catalogus download)."
                ),
            }
        }
        rig
    };
    println!(
        "Plan {} · nacht van {date} · map {}",
        plan.name,
        dir.display()
    );
    println!("Bediening: p pauze · h hervat · s stop na deze opname · n nu stoppen · o doel overslaan · j/nee antwoord");
    let engine = Arc::new(Engine::start(plan, rig, opts));
    console(engine.clone());
    match follow(&engine, offset) {
        Some(Outcome::Completed) | Some(Outcome::Stopped) => Ok(()),
        Some(o) => Err(o.describe()),
        None => Err("De sequencer liep niet netjes af.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn plan_names_go_to_the_plans_folder() {
        let p = plan_path("winter");
        assert!(p.ends_with("sequenties/winter.ngseq"), "{}", p.display());
        let q = plan_path("mijn/map/plan.ngseq");
        assert_eq!(q, PathBuf::from("mijn/map/plan.ngseq"));
        let r = plan_path("mijn/map/plan");
        assert_eq!(r, PathBuf::from("mijn/map/plan.ngseq"));
    }

    #[test]
    fn options_are_parsed() {
        let v = strings(&[
            "plan",
            "--doel",
            "M42",
            "--doel",
            "NGC 7000",
            "--iso",
            "1600",
            "--onbemand",
        ]);
        let a = parse(&v).unwrap();
        assert_eq!(a.words, ["plan"]);
        assert_eq!(a.all("--doel"), ["M42", "NGC 7000"]);
        assert_eq!(a.num::<u32>("--iso").unwrap(), Some(1600));
        assert!(a.flag("--onbemand"));
        assert!(parse(&strings(&["--doel"])).is_err());
        let w = strings(&["--belichting", "2,5"]);
        let b = parse(&w).unwrap();
        assert_eq!(b.num::<f64>("--belichting").unwrap(), Some(2.5));
    }

    #[test]
    fn new_show_check_and_dry_run_a_plan() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(dir.path().join("settings.json"));
        let plan = dir.path().join("proef.ngseq");
        let p = plan.to_string_lossy().to_string();
        run(
            &strings(&[
                "nieuw",
                &p,
                "--doel",
                "M42",
                "--doel",
                "M31",
                "--belichting",
                "120",
                "--aantal",
                "3",
                "--darks",
                "2",
            ]),
            &s,
        )
        .unwrap();
        let loaded = NightPlan::load(&plan).unwrap();
        assert_eq!(loaded.blocks.len(), 2);
        assert_eq!(loaded.blocks[0].sets[0].count, 3);
        assert_eq!(loaded.end.darks.as_ref().unwrap().per_combination, 2);
        // nog een keer: bestaat al
        assert!(run(&strings(&["nieuw", &p, "--doel", "M42"]), &s).is_err());
        run(&strings(&["toon", &p]), &s).unwrap();
        let text = describe_plan(&loaded);
        assert!(text.contains("3 × LIGHT_120s_ISO800"), "{text}");
        assert!(text.contains("darks (2 per combinatie)"), "{text}");
        // controleren zonder camera of montering in de instellingen: fouten → Err
        let err = run(&strings(&["controleer", &p, "--datum", "2026-01-15"]), &s).unwrap_err();
        assert!(err.contains("fout"), "{err}");
        assert!(run(&strings(&["onzin"]), &s).is_err());
        assert!(run(
            &strings(&[
                "hervat",
                &p,
                "--sim",
                "--uit",
                &dir.path().to_string_lossy()
            ]),
            &s
        )
        .unwrap_err()
        .contains("Geen onderbroken nacht"));
    }
}
