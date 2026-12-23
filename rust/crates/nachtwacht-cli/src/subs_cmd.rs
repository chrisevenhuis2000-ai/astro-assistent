//! `keur`: subs meten, beoordelen en afgekeurde opzijzetten; scherpte over het veld.

use std::path::PathBuf;

use nachtwacht_imaging::subframes::{self, Measure, GRID};

pub const COMMANDS: [&str; 1] = ["keur"];

pub const HELP: &str =
    "  Subs keuren (FWHM, rondheid, sterren, achtergrond, ruis) vóór het stapelen:
  nightgazer-cli keur MAP|BESTAND...   meet elke sub en zeg welke afvallen en waarom
      [--keur standaard|streng|uit]    regels; daarna per grens bij te stellen (`uit` = geen grens):
      [--max-fwhm 1.6]                 FWHM hoogstens zoveel keer de mediaan
      [--max-ecc 0.7]                  excentriciteit van de sterren hoogstens (0 = rond)
      [--min-sterren 0.5]              minstens dit deel van het mediane aantal sterren
      [--max-achtergrond 2.0]          achtergrond hoogstens zoveel keer de mediaan
      [--max-ruis uit]                 ruis hoogstens zoveel keer de mediaan
      [--opzij]                        afgekeurde subs naar de map `afgekeurd` ernaast verplaatsen
      [--veld]                         scherpte over het veld: tilt en veldkromming
";

const EXT: [&str; 5] = ["fits", "fit", "fts", "cr2", "CR2"];

pub fn files(args: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut out = vec![];
    for a in args {
        let p = PathBuf::from(a);
        if p.is_dir() {
            let mut v: Vec<PathBuf> = std::fs::read_dir(&p)
                .map_err(|e| format!("{}: {e}", p.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| EXT.contains(&e.to_lowercase().as_str()))
                })
                .collect();
            v.sort();
            out.extend(v);
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

pub fn run(pos: &[String], fl: &super::Flags) -> Result<(), String> {
    let rules = super::select_flags(fl, subframes::Rules::default())?;
    let paths = files(pos)?;
    if paths.is_empty() {
        return Err(format!("geen opnamen gevonden\n{HELP}"));
    }
    let mut ms: Vec<Measure> = vec![];
    for (i, p) in paths.iter().enumerate() {
        eprint!("\rmeten {}/{}", i + 1, paths.len());
        match subframes::measure(p) {
            Ok(m) => ms.push(m),
            Err(e) => eprintln!("\r{}: {e}", p.display()),
        }
    }
    eprintln!();
    if ms.is_empty() {
        return Err("geen enkele opname was te lezen".into());
    }
    let q: Vec<_> = ms.iter().map(|m| m.quality).collect();
    let verdicts = subframes::judge(&q, &rules);
    let med = subframes::medians(&q);
    println!(
        "{:<32} {:>7} {:>6} {:>5} {:>9} {:>9}  oordeel",
        "sub", "sterren", "FWHM", "ecc", "achtergr.", "ruis"
    );
    for (m, v) in ms.iter().zip(&verdicts) {
        let name = m
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let q = &m.quality;
        println!(
            "{:<32} {:>7} {:>6.2} {:>5.2} {:>9.5} {:>9.5}  {}",
            name.chars().take(32).collect::<String>(),
            q.stars,
            q.fwhm,
            q.eccentricity,
            q.background,
            q.noise,
            v.as_deref().unwrap_or("goed")
        );
    }
    println!(
        "{:<32} {:>7.0} {:>6.2} {:>5.2} {:>9.5} {:>9.5}",
        "mediaan", med.stars, med.fwhm, med.eccentricity, med.background, med.noise
    );
    let bad = verdicts.iter().filter(|v| v.is_some()).count();
    println!("{} van {} subs afgekeurd", bad, ms.len());
    if fl.contains_key("veld") {
        field(&ms);
    }
    if fl.contains_key("opzij") {
        for (m, v) in ms.iter().zip(&verdicts) {
            if v.is_some() {
                match subframes::set_aside(&m.path, true) {
                    Ok(t) => println!("opzij: {}", t.display()),
                    Err(e) => eprintln!("{}: {e}", m.path.display()),
                }
            }
        }
    }
    Ok(())
}

/// Scherpte over het veld: het vak-voor-vak gemiddelde over alle subs met genoeg sterren.
fn field(ms: &[Measure]) {
    let maps: Vec<_> = ms.iter().filter_map(|m| m.field.as_ref()).collect();
    let Some(avg) = subframes::FieldMap::average(&maps) else {
        println!("veld: te weinig sterren voor een kaart (minstens 40 per sub)");
        return;
    };
    println!(
        "\nscherpte over het veld (FWHM in pixels, gemiddeld over {} subs):",
        maps.len()
    );
    for row in avg.cells.chunks(GRID) {
        let line: Vec<String> = row
            .iter()
            .map(|c| c.map_or("    –".to_string(), |v| format!("{v:5.2}")))
            .collect();
        println!("  {}", line.join(" "));
    }
    println!(
        "midden {:.2} px, tilt {:.0}% richting {:.0}°, hoeken {:+.0}% t.o.v. het midden",
        avg.centre,
        avg.tilt * 100.0,
        // geen "-0"
        avg.tilt_angle_deg.round() + 0.0,
        avg.curvature * 100.0
    );
    println!("{}", avg.verdict());
}
