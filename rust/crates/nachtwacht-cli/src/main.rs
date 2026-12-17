//! `nachtwacht` op de commandoregel: om de Rust-kern op je eigen laptop te proberen
//! naast de gewone app. Leest dezelfde instellingen als de app.

use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use nachtwacht_core::astro::{clock_str, night_for, plan_target, polaris_position};
use nachtwacht_core::{catalog, settings::Settings};
use nachtwacht_imaging::{background, collimation, color, fits, gradient, stretch};
use std::process::ExitCode;

const HELP: &str = "Nachtwacht (Rust-voorproef)

Gebruik:
  nachtwacht vannacht [JJJJ-MM-DD]     duisternis en maan voor vannacht
  nachtwacht doelen [JJJJ-MM-DD]       beste doelen boven je balkonhorizon
  nachtwacht polaris                   klokstand van Polaris in de poolzoeker
  nachtwacht bewerk IN.fits UIT.fits   achtergrond weg, kleur, groen weg, automatische stretch
      [--ghs D,b,SP]                   GHS in plaats van de automatische stretch
      [--graad N]                      graad van het achtergrondmodel (1..4, standaard 2)
  nachtwacht gradient T1.fits T2.fits UIT.fits
                                       Multiscale Gradient Correction (Vicent Peris): T2 is een
                                       groothoekopname van hetzelfde veld, lineair en al op T1
                                       uitgelijnd. Schrijft ook UIT-model.fits.
      [--k 0.2 | --k R,G,B]            schaal van T2 (zoek de beste waarde door te proberen)
      [--lagen N]                      schaal 2^N pixels (standaard 8)
  nachtwacht collimatie BEELD.fits     meet de schaduw in een onscherpe ster (donut)
";

fn local(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

fn opt(t: Option<DateTime<Utc>>) -> String {
    t.map(local).unwrap_or_else(|| "-".into())
}

fn noon_of(arg: Option<&String>) -> Result<DateTime<Utc>, String> {
    let day = match arg {
        Some(s) => {
            NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("ongeldige datum: {s}"))?
        }
        None => Local::now().date_naive(),
    };
    let noon = day.and_hms_opt(12, 0, 0).unwrap();
    Ok(Local
        .from_local_datetime(&noon)
        .earliest()
        .unwrap()
        .with_timezone(&Utc))
}

fn run(args: &[String]) -> Result<(), String> {
    let s = Settings::load_default();
    let loc = s.location();
    match args.first().map(String::as_str) {
        Some("vannacht") => {
            let n = night_for(loc.lat, loc.lon, loc.elevation, noon_of(args.get(1))?);
            println!("{} ({:.2}, {:.2})", loc.name, loc.lat, loc.lon);
            println!("Zon onder {}  op {}", local(n.sunset), local(n.sunrise));
            match (n.dark_start, n.dark_end) {
                (Some(a), Some(b)) => println!(
                    "Echt donker {} - {} ({:.1} uur)",
                    local(a),
                    local(b),
                    n.dark_hours
                ),
                _ => println!("Het wordt niet echt donker (zon blijft boven -18°)"),
            }
            println!(
                "Maan {:.0}% {}, op {}  onder {}; donker zonder maan {:.1} uur",
                n.moon_illum,
                if n.moon_waxing { "wassend" } else { "afnemend" },
                opt(n.moonrise),
                opt(n.moonset),
                n.moonless_dark_hours
            );
        }
        Some("doelen") => {
            let n = night_for(loc.lat, loc.lon, loc.elevation, noon_of(args.get(1))?);
            let (hz, optics) = (s.horizon(), s.optics());
            let mut plans: Vec<_> = catalog::targets()
                .iter()
                .map(|t| plan_target(t, loc.lat, loc.lon, loc.elevation, &n, &hz, &optics))
                .filter(|p| p.usable_hours > 0.0)
                .collect();
            plans.sort_by(|a, b| b.usable_hours.total_cmp(&a.usable_hours));
            println!(
                "{:<34} {:>5} {:>6} {:>6} {:>6}",
                "Doel", "uren", "flip", "max°", "maan°"
            );
            for p in plans.iter().take(15) {
                println!(
                    "{:<34} {:>5.1} {:>6} {:>6.0} {:>6.0}",
                    p.target.label(),
                    p.usable_hours,
                    opt(p.transit),
                    p.max_alt,
                    p.moon_sep
                );
            }
        }
        Some("polaris") => {
            let p = polaris_position(loc.lat, loc.lon, Utc::now());
            println!(
                "Polaris in de poolzoeker: {} uur (blote oog: {} uur)",
                clock_str(p.clock_scope),
                clock_str(p.clock_sky)
            );
            println!(
                "Uurhoek {:.2} h, afstand tot de pool {:.3}°",
                p.hour_angle_h, p.distance_deg
            );
        }
        Some("bewerk") => {
            let (inp, out) = match (args.get(1), args.get(2)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(HELP.into()),
            };
            let mut degree = 2;
            let mut ghs = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--graad" => {
                        degree = args
                            .get(i + 1)
                            .and_then(|v| v.parse().ok())
                            .ok_or("--graad N")?
                    }
                    "--ghs" => {
                        let v: Vec<f64> = args
                            .get(i + 1)
                            .ok_or("--ghs D,b,SP")?
                            .split(',')
                            .filter_map(|x| x.parse().ok())
                            .collect();
                        if v.len() != 3 {
                            return Err("--ghs verwacht D,b,SP, bv. 6,2,0.05".into());
                        }
                        ghs = Some(stretch::Ghs {
                            d: v[0],
                            b: v[1],
                            sp: v[2],
                            lp: 0.0,
                            hp: 1.0,
                        });
                    }
                    o => return Err(format!("onbekende optie {o}")),
                }
                i += 2;
            }
            let (mut img, header) = fits::read(inp).map_err(|e| e.to_string())?;
            background::subtract_background(
                &mut img,
                &background::BackgroundOptions {
                    degree,
                    ..Default::default()
                },
            );
            color::neutralize_background(&mut img);
            img.clamp01();
            match ghs {
                Some(g) => g.apply(&mut img),
                None => stretch::auto_stretch(&mut img, false, 0.25),
            }
            color::remove_green(&mut img, 1.0);
            img.clamp01();
            fits::write(out, &img, Some(&header)).map_err(|e| e.to_string())?;
            println!(
                "Klaar: {out} ({}x{}, {} kanalen)",
                img.width, img.height, img.channels
            );
        }
        Some("gradient") => {
            let (t1p, t2p, out) = match (args.get(1), args.get(2), args.get(3)) {
                (Some(a), Some(b), Some(c)) => (a, b, c),
                _ => return Err(HELP.into()),
            };
            let mut opt = gradient::MgcOptions::default();
            let mut i = 4;
            while i < args.len() {
                let v = args
                    .get(i + 1)
                    .ok_or(format!("waarde ontbreekt na {}", args[i]))?;
                match args[i].as_str() {
                    "--k" => {
                        let ks: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                        opt.k = match ks.as_slice() {
                            [k] => [*k; 3],
                            [r, g, b] => [*r, *g, *b],
                            _ => return Err("--k verwacht één getal of R,G,B".into()),
                        };
                    }
                    "--lagen" => opt.layers = v.parse().map_err(|_| "--lagen N")?,
                    o => return Err(format!("onbekende optie {o}")),
                }
                i += 2;
            }
            let (t1, header) = fits::read(t1p).map_err(|e| e.to_string())?;
            let (t2, _) = fits::read(t2p).map_err(|e| e.to_string())?;
            let (img, model) = gradient::correct(&t1, &t2, &opt)?;
            fits::write(out, &img, Some(&header)).map_err(|e| e.to_string())?;
            let model_path = out
                .trim_end_matches(".fits")
                .trim_end_matches(".fit")
                .to_string()
                + "-model.fits";
            fits::write(&model_path, &model, None).map_err(|e| e.to_string())?;
            println!(
                "Klaar: {out} (model: {model_path}, k = {:?}, lagen = {})",
                opt.k, opt.layers
            );
        }
        Some("collimatie") => {
            let path = args.get(1).ok_or_else(|| HELP.to_string())?;
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let g = collimation::Gray::from_fits_bytes(&bytes).map_err(|e| e.to_string())?;
            let r = collimation::analyse(&g, 900);
            if r.ok {
                println!(
                    "Buitenrand ({:.2}, {:.2}) r {:.2} · gat ({:.2}, {:.2}) r {:.2}",
                    r.outer_xy.0, r.outer_xy.1, r.outer_r, r.inner_xy.0, r.inner_xy.1, r.inner_r
                );
                println!(
                    "Afwijking {:.2}% ({}) · richting {} ({:.1}°)",
                    r.offset_frac * 100.0,
                    r.quality(),
                    collimation::direction_word(r.angle_deg),
                    r.angle_deg
                );
            }
            println!("{}", r.message);
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
