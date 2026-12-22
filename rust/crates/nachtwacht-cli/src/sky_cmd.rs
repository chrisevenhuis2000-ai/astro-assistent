//! `mozaiek` en `annoteer`: werk met beelden die een plek aan de hemel hebben.

use std::path::{Path, PathBuf};
use std::time::Duration;

use nachtwacht_core::settings::Settings;
use nachtwacht_imaging::{fits, pcc};
use nachtwacht_solve::annotate::{self, DrawOptions};
use nachtwacht_solve::mosaic::{self, Options, Solver};
use nachtwacht_solve::{
    download, solve_image, Hints, PositionHint, ScaleHint, SimCatalog, SolveOptions, StarCatalog,
    Wcs,
};

pub const COMMANDS: [&str; 2] = ["mozaiek", "annoteer"];

pub const HELP: &str =
    "  Mozaïek en annotatie (plek aan de hemel uit de WCS in de header, anders plate solving):
  nightgazer-cli mozaiek UIT.fits PANEEL.fits PANEEL.fits...   gestapelde velden samenvoegen
      [schaal=1]                       grootte t.o.v. de panelen (0.5 = half zo groot)
      [overgang=8]                     overgangsbreedte in procenten van een paneel
      [referentie=N]                   dit paneel (vanaf 1) blijft ongewijzigd; anders het middelste
      [--geen-helderheid]              achtergrond en schaal niet gelijktrekken
      [--geen-uitlijnen]               niet fijn uitlijnen op sterren in de overlap
      [--opnieuw-oplossen]             een WCS in de header negeren
      [--annoteer]                     ook UIT_annotatie.jpg met de namen van de objecten
      [sim]                            de hemel van de simulator in plaats van de catalogus
  nightgazer-cli annoteer BEELD.fits [UIT.jpg]   namen van de objecten op het beeld
      [max=40]                         hoogstens zoveel objecten
      [ra=… dec=…] [schaal=1.85]       hulp voor het oplossen als er geen WCS in de header staat
      [--geen-kompas] [sim]
";

pub fn run(cmd: &str, args: &[String], s: &Settings) -> Result<(), String> {
    match cmd {
        "mozaiek" => mosaic_cmd(args, s),
        "annoteer" => annotate_cmd(args, s),
        _ => Err(HELP.into()),
    }
}

fn number(v: &str, what: &str) -> Result<f64, String> {
    v.replace(',', ".")
        .parse()
        .map_err(|_| format!("{what}={v}: geen getal"))
}

fn catalog(sim: bool) -> Result<Box<dyn StarCatalog>, String> {
    Ok(if sim {
        Box::new(SimCatalog)
    } else {
        Box::new(
            download::open_default()
                .map_err(|e| format!("{e}\nDownloaden: nightgazer-cli catalogus download"))?,
        )
    })
}

/// Schaal uit de optiek van de app, als die is ingevuld.
fn app_scale(s: &Settings) -> Option<ScaleHint> {
    let o = s.optics();
    (o.focal_length_mm > 0.0 && o.pixel_um > 0.0)
        .then(|| ScaleHint::new(pcc::pixel_scale(o.focal_length_mm, o.pixel_um), 0.05))
}

fn mosaic_cmd(args: &[String], s: &Settings) -> Result<(), String> {
    let usage = || format!("gebruik:\n{HELP}");
    let mut files = vec![];
    let mut o = Options::default();
    let (mut sim, mut annot) = (false, false);
    for a in args {
        match a.split_once('=') {
            Some(("schaal", v)) => o.scale = number(v, "schaal")?.clamp(0.05, 2.0),
            Some(("overgang", v)) => o.blend.feather = number(v, "overgang")? / 100.0,
            Some(("referentie", v)) => {
                let n = number(v, "referentie")? as usize;
                o.blend.reference = Some(n.max(1) - 1);
            }
            None if a == "--geen-helderheid" => {
                o.blend.match_background = false;
                o.blend.match_scale = false;
            }
            None if a == "--geen-uitlijnen" => o.refine = false,
            None if a == "--opnieuw-oplossen" => o.resolve = true,
            None if a == "--annoteer" => annot = true,
            None if a == "sim" || a == "--sim" => sim = true,
            None if !a.starts_with("--") => files.push(PathBuf::from(a)),
            _ => return Err(format!("onbekende optie {a}\n{}", usage())),
        }
    }
    if files.len() < 3 {
        return Err(usage());
    }
    let out = files.remove(0);
    if out.exists() {
        return Err(format!("{} bestaat al", out.display()));
    }
    // de catalogus is alleen nodig als een paneel nog geen WCS heeft
    let needs_solve = o.resolve
        || files.iter().any(|p| {
            fits::read_header(p)
                .map(|h| Wcs::from_header(&h).is_none())
                .unwrap_or(true)
        });
    let cat = if needs_solve {
        Some(catalog(sim)?)
    } else {
        None
    };
    let solver = cat.as_deref().map(|c| Solver {
        catalog: c,
        hints: Hints {
            position: None,
            scale: app_scale(s),
        },
        options: SolveOptions {
            timeout: Duration::from_secs(90),
            ..SolveOptions::default()
        },
    });
    let res = mosaic::run(&files, solver.as_ref(), &o, |m| println!("  {m}"))?;
    let (w, h) = res.layout.size;
    for (p, rep) in res.panels.iter().zip(&res.result.panels) {
        let fine = if p.matched > 0 {
            format!(
                "fijn uitgelijnd op {} sterren (rms {:.2} px, {:+.1} {:+.1} px)",
                p.matched, p.rms, p.refine.c, p.refine.f
            )
        } else {
            "niet fijn uitgelijnd".to_string()
        };
        println!(
            "{:<24} {} · {} · helderheid ×{:.3} {:+.4} · {:.0}% van het mozaïek",
            p.name,
            if p.from_header {
                "WCS uit de header"
            } else {
                "opgelost"
            },
            fine,
            rep.gain[0],
            rep.offset[0],
            rep.share * 100.0
        );
    }
    for n in &res.result.notes {
        println!("⚠ {n}");
    }
    fits::write(&out, &res.result.image, Some(&res.header))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "Mozaïek {} × {} px ({:.2}″/px), {:.0}% gevuld, grootste verschil in een overlap {:.4}",
        w,
        h,
        res.layout.wcs.scale_arcsec(),
        res.result.coverage * 100.0,
        res.result.seam
    );
    println!("{}", out.display());
    if annot {
        let jpg = annotation_path(&out);
        let (ls, placed) = annotate::save_jpg(
            &res.result.image,
            &res.layout.wcs,
            &jpg,
            40,
            &DrawOptions::default(),
        )?;
        println!(
            "{} objecten, {} met naam: {}",
            ls.len(),
            placed,
            jpg.display()
        );
    }
    Ok(())
}

fn annotation_path(src: &Path) -> PathBuf {
    let stem = src.file_stem().unwrap_or_default().to_string_lossy();
    src.with_file_name(format!("{stem}_annotatie.jpg"))
}

fn annotate_cmd(args: &[String], s: &Settings) -> Result<(), String> {
    let usage = || format!("gebruik:\n{HELP}");
    let mut files = vec![];
    let (mut ra, mut dec, mut scale) = (None, None, None);
    let (mut max, mut sim) = (40usize, false);
    let mut draw = DrawOptions::default();
    for a in args {
        match a.split_once('=') {
            Some(("max", v)) => max = number(v, "max")?.max(1.0) as usize,
            Some(("ra", v)) => {
                ra = Some(
                    nachtwacht_core::catalog::parse_ra(v)
                        .ok_or_else(|| format!("ra={v}: niet te lezen"))?
                        * 15.0,
                )
            }
            Some(("dec", v)) => {
                dec = Some(
                    nachtwacht_core::catalog::parse_dec(v)
                        .ok_or_else(|| format!("dec={v}: niet te lezen"))?,
                )
            }
            Some(("schaal", v)) => scale = Some(number(v, "schaal")?),
            None if a == "--geen-kompas" => draw.compass = false,
            None if a == "sim" || a == "--sim" => sim = true,
            None if !a.starts_with("--") => files.push(PathBuf::from(a)),
            _ => return Err(format!("onbekende optie {a}\n{}", usage())),
        }
    }
    let src = files.first().ok_or_else(usage)?;
    let dst = files
        .get(1)
        .cloned()
        .unwrap_or_else(|| annotation_path(src));
    let (img, hdr) = fits::read(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let wcs = match Wcs::from_header(&hdr) {
        Some(w) => w,
        None => {
            println!("Geen WCS in de header: eerst oplossen…");
            let cat = catalog(sim)?;
            let position = match (ra, dec) {
                (Some(r), Some(d)) => Some((r, d)),
                _ => pcc::header_center(&hdr),
            }
            .map(|(r, d)| PositionHint {
                ra_deg: r,
                dec_deg: d,
                radius_deg: 5.0,
            });
            let scale = scale
                .map(|v| ScaleHint::new(v, 0.05))
                .or_else(|| match pcc::header_optics(&hdr) {
                    (Some(f), Some(p)) => Some(ScaleHint::new(pcc::pixel_scale(f, p), 0.05)),
                    _ => None,
                })
                .or_else(|| app_scale(s));
            let opts = SolveOptions {
                timeout: Duration::from_secs(90),
                ..SolveOptions::default()
            };
            solve_image(
                &img,
                Some(&hdr),
                &Hints { position, scale },
                cat.as_ref(),
                &opts,
            )
            .map_err(|e| e.to_string())?
            .wcs
        }
    };
    let (ls, placed) = annotate::save_jpg(&img, &wcs, &dst, max, &draw)?;
    for l in &ls {
        println!(
            "{:<12} {:<28} {:<22} x {:>7.1}  y {:>7.1}{}",
            l.name,
            l.common,
            l.kind,
            l.x,
            l.y,
            if l.mag < 90.0 {
                format!("  mag {:.1}", l.mag)
            } else {
                String::new()
            }
        );
    }
    println!(
        "{} objecten in beeld, {} met naam getekend: {}",
        ls.len(),
        placed,
        dst.display()
    );
    Ok(())
}
