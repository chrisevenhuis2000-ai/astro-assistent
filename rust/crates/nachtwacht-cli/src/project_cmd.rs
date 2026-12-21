//! Projecten vanaf de opdrachtregel: een doel over meerdere nachten (zoals het tabblad
//! Projecten). Lijst per doel, alle nachten samen stapelen, doel en nachten instellen.

use nachtwacht_core::settings::Settings;
use nachtwacht_imaging::project::{self, Project, State};
use nachtwacht_imaging::session;
use std::path::{Path, PathBuf};

pub const COMMANDS: [&str; 1] = ["project"];

pub const HELP: &str =
    "  Projecten: een doel over meerdere nachten (zoals het tabblad Projecten). MAP is de map
  met een map per nacht (standaard die van Automatisch, anders van de sequencer):
  nightgazer-cli project [--map MAP]       per doel de nachten, lights en uren, en het doel
  nightgazer-cli project toon DOEL         de nachten van één doel (lights, belichting, flats)
  nightgazer-cli project stapel DOEL       alle nachten samen stapelen: elke nacht met zijn eigen
                                       bias, darks en flat, daarna alle subs in één stapel.
                                       Resultaat in MAP/nightgazer/projecten/<doel>/
      [--afwerken]                     daarna afwerken (JPG + TIFF) zoals Automatisch
      (de stapelopties van `sessie` gelden ook hier)
  nightgazer-cli project doel DOEL UREN    doel in uren belichting (0 = geen doel)
  nightgazer-cli project nacht DOEL NACHT aan|uit   een nacht wel of niet mee laten doen
";

fn root(fl: &crate::Flags, s: &Settings) -> PathBuf {
    fl.get("map")
        .map(PathBuf::from)
        .unwrap_or_else(|| nachtwacht_sequence::StartOptions::from_settings(s).output_root)
}

fn find(root: &Path, name: &str) -> Result<Project, String> {
    project::find(root, name).ok_or_else(|| {
        format!(
            "geen lights van {name} gevonden onder {} (zie `nightgazer-cli project`)",
            root.display()
        )
    })
}

fn state(root: &Path, p: &Project) -> State {
    project::load_states(root)
        .get(&p.key)
        .cloned()
        .unwrap_or_default()
}

fn hours(secs: f64) -> String {
    format!("{:.1} u", secs / 3600.0)
}

fn show(root: &Path, p: &Project) {
    let st = state(root, p);
    println!("{} ({} nachten)", p.object, p.nights.len());
    for n in &p.nights {
        let off = st.excluded.contains(&n.name);
        let filters: Vec<String> = n
            .filters
            .iter()
            .filter(|f| f.filter.is_some())
            .map(|f| {
                format!(
                    "{} {}",
                    session::filter_label(f.filter.as_deref()),
                    session::integration_label(f.seconds)
                )
            })
            .collect();
        println!(
            "  {} {:<14} {:>4} lights  {:>10}  flats {:<3} darks {:<3} bias {:<3} {}",
            if off { "-" } else { "+" },
            n.name,
            n.lights,
            session::integration_label(n.seconds),
            n.flats,
            n.darks,
            n.bias,
            filters.join(", ")
        );
    }
    let secs: f64 = p.active(&st).map(|n| n.seconds).sum();
    match st.goal_hours {
        Some(g) if g > 0.0 => println!(
            "  Totaal {} van {g:.1} u ({:.0} %)",
            hours(secs),
            secs / 3600.0 / g * 100.0
        ),
        _ => println!("  Totaal {}", hours(secs)),
    }
    match &st.last {
        Some(l) => println!(
            "  Laatste stapel {}: {} van {} subs, {}{}\n  {}",
            l.date,
            l.used,
            l.total,
            session::integration_label(l.integration),
            if st.stale(p) {
                " (er zijn sindsdien opnames bijgekomen)"
            } else {
                ""
            },
            l.stack
        ),
        None if p.nights.len() > 1 => println!("  Nog niet samen gestapeld."),
        None => {}
    }
}

pub fn run(args: &[String], s: &Settings) -> Result<(), String> {
    let (pos, fl) = crate::split_flags(
        args,
        &["afwerken", crate::STACK_BARE[0], crate::STACK_BARE[1]],
        &[],
    )?;
    let root = root(&fl, s);
    if !root.is_dir() {
        return Err(format!(
            "de map {} bestaat niet (geef --map MAP of stel de map in op het tabblad Automatisch)",
            root.display()
        ));
    }
    let arg = |i: usize, what: &str| {
        pos.get(i)
            .cloned()
            .ok_or_else(|| format!("geef {what} (zie `nachtwacht help`)"))
    };
    match pos.first().map(String::as_str) {
        None => {
            let all = project::discover(&root);
            if all.is_empty() {
                println!("Geen nachten met lights gevonden onder {}.", root.display());
                return Ok(());
            }
            let states = project::load_states(&root);
            println!(
                "{:<22} {:>7} {:>7} {:>9}  doel",
                "doel", "nachten", "lights", "uren"
            );
            for p in &all {
                let st = states.get(&p.key).cloned().unwrap_or_default();
                let secs: f64 = p.active(&st).map(|n| n.seconds).sum();
                let goal = match st.goal_hours {
                    Some(g) if g > 0.0 => {
                        format!("{g:.1} u ({:.0} %)", secs / 3600.0 / g * 100.0)
                    }
                    _ => "–".into(),
                };
                let mark = if p.nights.len() > 1 && st.stale(p) {
                    "  (opnieuw stapelen)"
                } else {
                    ""
                };
                println!(
                    "{:<22} {:>7} {:>7} {:>9}  {goal}{mark}",
                    p.object,
                    p.active(&st).count(),
                    p.active(&st).map(|n| n.lights).sum::<usize>(),
                    format!("{:.1}", secs / 3600.0),
                );
            }
            Ok(())
        }
        Some("toon") => {
            show(&root, &find(&root, &arg(1, "een DOEL")?)?);
            Ok(())
        }
        Some("doel") => {
            let p = find(&root, &arg(1, "een DOEL")?)?;
            let h: f64 = arg(2, "het aantal UREN")?
                .replace(',', ".")
                .parse()
                .map_err(|_| "UREN moet een getal zijn".to_string())?;
            let mut st = state(&root, &p);
            st.goal_hours = (h > 0.0).then_some(h);
            project::save_state(&root, &p.key, &st).map_err(|e| e.to_string())?;
            show(&root, &p);
            Ok(())
        }
        Some("nacht") => {
            let p = find(&root, &arg(1, "een DOEL")?)?;
            let night = arg(2, "een NACHT (de naam van de map)")?;
            if !p.nights.iter().any(|n| n.name == night) {
                return Err(format!("{} heeft geen nacht {night}", p.object));
            }
            let on = match arg(3, "aan of uit")?.as_str() {
                "aan" => true,
                "uit" => false,
                _ => return Err("kies aan of uit".into()),
            };
            let mut st = state(&root, &p);
            st.excluded.retain(|x| *x != night);
            if !on {
                st.excluded.push(night);
            }
            project::save_state(&root, &p.key, &st).map_err(|e| e.to_string())?;
            show(&root, &p);
            Ok(())
        }
        Some("stapel") => {
            let p = find(&root, &arg(1, "een DOEL")?)?;
            let opts =
                crate::session_options(&fl, session::Options::from_json(s.data.get("stapelen")))?;
            let mut lib = session::Library::open(crate::library_dir(&fl));
            let out = project::run(&root, &p, &mut lib, &opts, None, |m| println!("{m}"))
                .map_err(|e| e.to_string())?;
            crate::print_extras(&out);
            println!();
            for n in &out.nights {
                println!(
                    "  {:<14} {} van {} subs, {}{}{}",
                    n.name,
                    n.used,
                    n.total,
                    session::integration_label(n.integration),
                    if n.fwhm > 0.0 {
                        format!(", FWHM {:.2} px", n.fwhm)
                    } else {
                        String::new()
                    },
                    if n.flat { "" } else { ", zonder flat" }
                );
            }
            println!(
                "Samen: {} van {} subs, {} belichting\n{}",
                out.used,
                out.total,
                session::integration_label(out.integration),
                out.stack.display()
            );
            if fl.contains_key("afwerken") {
                use nachtwacht_imaging::{night, workflow::Workflow};
                let cfg = night::NightConfig::from_settings(&s.data["nacht"]);
                let wf = cfg
                    .workflow(&s.data["bewerken"])
                    .unwrap_or_else(|| Workflow::standard(out.hdr));
                let name = format!("{}_project", session::safe_name(&p.object));
                let (jpg, tif, _, _) = night::finish(&out.stack, &wf, &name, |m| println!("{m}"))?;
                println!("{}\n{}", jpg.display(), tif.display());
            }
            Ok(())
        }
        Some(other) => Err(format!(
            "onbekende opdracht `project {other}` (toon, stapel, doel of nacht)"
        )),
    }
}
