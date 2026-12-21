//! Plate solving met de eigen solver (`nachtwacht-solve`) en de sterrencatalogus.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nachtwacht_core::settings::Settings;
use nachtwacht_devices::manager::{fmt_dec, fmt_ra};
use nachtwacht_imaging::{fits, pcc};
use nachtwacht_solve::download::{self, Status};
use nachtwacht_solve::{
    solve_image, CancelToken, CatalogFile, Hints, PositionHint, ScaleHint, SimCatalog,
    SolveOptions, SolveProgress, StarCatalog,
};

/// De opdrachten van deze module (eerste woord op de regel).
pub const COMMANDS: [&str; 3] = ["oplossen", "catalogus", "centreer"];

/// Hulptekst, ingevoegd in de algemene hulp.
pub const HELP: &str =
    "  Plate solving (eigen solver, sterrencatalogus van ≈ 26 MB; zie `catalogus`):
  nightgazer-cli oplossen BESTAND      FITS of Canon .CR2: waar aan de hemel is dit?
      [ra=05:35:17 dec=-05:23:28]      geschatte positie (J2000); anders uit de header
      [straal=5]                       zo ver (graden) mag het echte midden ernaast liggen
      [schaal=1.85] [tolerantie=0.05]  boogsec/px; anders uit FOCALLEN/XPIXSZ of de app
      [blind]                          geen positie gebruiken: de hele hemel afzoeken
      [geen-blind]                     niet terugvallen op de hele hemel
      [tijd=60]                        hoogstens zoveel seconden
      [uit=KOPIE.fits]                 kopie met de WCS in de header (CR2: als 16-bit FITS)
      [sim]                            de hemel van de simulator in plaats van de catalogus
  nightgazer-cli catalogus             waar de sterrencatalogus staat en of hij compleet is
  nightgazer-cli catalogus download    downloaden (hervat een onderbroken download)
  nightgazer-cli catalogus controleer  het controlegetal (SHA-256) nagaan
  nightgazer-cli catalogus pad         alleen het pad
  nightgazer-cli centreer DOEL | ra=… dec=…  richten, opname, oplossen en bijsturen tot het doel
                                       in het midden staat (montering en camera uit de app)
      [tolerantie=30]                  klaar binnen zoveel boogseconden
      [pogingen=5]                     hoogstens zoveel opnames
      [belichting=5] [bin=1]           oplosopname (seconden)
      [methode=sync|verschuiven]       sync en opnieuw richten (standaard), of verschoven
                                       richten zonder sync
      [wachttijd=2]                    seconden wachten na richten
      [--sim]                          de ingebouwde simulator (met wijsfout) en zijn hemel
";

pub fn run(cmd: &str, args: &[String], s: &Settings) -> Result<(), String> {
    match cmd {
        "oplossen" => solve_cmd(args, s),
        "catalogus" => catalog_cmd(args),
        "centreer" => centre_cmd(args, s),
        _ => Err(HELP.into()),
    }
}

fn catalog_cmd(args: &[String]) -> Result<(), String> {
    let path = download::active_path();
    let src = download::Source::official();
    match args.first().map(String::as_str) {
        None => {
            println!("Sterrencatalogus: {}", path.display());
            match download::status(&path, &src) {
                Status::Missing => println!(
                    "Nog niet gedownload ({:.1} MB). Gebruik: nightgazer-cli catalogus download",
                    src.size as f64 / 1e6
                ),
                Status::Partial { bytes } => println!(
                    "Onderbroken download: {:.1} van {:.1} MB. Gebruik: nightgazer-cli catalogus download",
                    bytes as f64 / 1e6,
                    src.size as f64 / 1e6
                ),
                Status::Present { .. } | Status::Other { .. } => match CatalogFile::open(&path) {
                    Ok(c) => {
                        let (lo, hi) = c.mag_range();
                        println!(
                            "{} sterren, magnitude {lo:.1} tot {hi:.1}, epoche J{:.1}",
                            c.star_count(),
                            c.epoch()
                        );
                    }
                    Err(e) => println!("{e}"),
                },
            }
            println!(
                "Bron: Big Sky Catalog 0.4.1 (Hipparcos, Tycho-1, Tycho-2), MIT-licentie\nDownload: {}",
                src.url
            );
            Ok(())
        }
        Some("pad") => {
            println!("{}", path.display());
            Ok(())
        }
        Some("download") => {
            if std::env::var_os(download::ENV_CATALOG).is_some_and(|v| !v.is_empty()) {
                return Err(format!(
                    "{} wijst naar een eigen catalogus; niets te downloaden",
                    download::ENV_CATALOG
                ));
            }
            if matches!(download::status(&path, &src), Status::Present { .. })
                && download::verify(&path, &src).map_err(|e| e.to_string())?
            {
                println!("De catalogus is er al en is compleet: {}", path.display());
                return Ok(());
            }
            println!("Downloaden: {}", src.url);
            let t0 = Instant::now();
            let mut last = 0;
            let r = download::download(
                &src,
                &path,
                &mut |a, b| {
                    let pct = (a * 100).checked_div(b).unwrap_or(0);
                    if pct != last {
                        last = pct;
                        eprint!("\r{pct:>3}% ({:.1} MB)", a as f64 / 1e6);
                        let _ = std::io::stderr().flush();
                    }
                },
                &CancelToken::new(),
            );
            eprintln!();
            r.map_err(|e| e.to_string())?;
            println!(
                "Klaar in {:.0} s: {}",
                t0.elapsed().as_secs_f64(),
                path.display()
            );
            Ok(())
        }
        Some("controleer") => {
            let ok = download::verify(&path, &src).map_err(|e| e.to_string())?;
            if ok {
                println!("In orde (SHA-256 klopt): {}", path.display());
                Ok(())
            } else {
                Err(format!(
                    "{}: het controlegetal klopt niet. Verwijder het bestand en download opnieuw.",
                    path.display()
                ))
            }
        }
        Some(o) => Err(format!("onbekend: catalogus {o}\n{HELP}")),
    }
}

fn number(v: &str, what: &str) -> Result<f64, String> {
    v.replace(',', ".")
        .parse()
        .map_err(|_| format!("{what}={v}: geen getal"))
}

fn solve_cmd(args: &[String], s: &Settings) -> Result<(), String> {
    let usage = || format!("gebruik:\n{HELP}");
    let file = args.first().ok_or_else(usage)?;
    let (mut ra, mut dec, mut radius) = (None, None, 5.0);
    let (mut scale, mut tol) = (None, 0.05);
    let (mut blind, mut no_blind, mut sim) = (false, false, false);
    let (mut timeout, mut out) = (60.0, None::<PathBuf>);
    for a in &args[1..] {
        match a.split_once('=') {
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
            Some(("straal", v)) => radius = number(v, "straal")?,
            Some(("schaal", v)) => scale = Some(number(v, "schaal")?),
            Some(("tolerantie", v)) => tol = number(v, "tolerantie")?,
            Some(("tijd", v)) => timeout = number(v, "tijd")?,
            Some(("uit", v)) => out = Some(PathBuf::from(v)),
            None if a == "blind" => blind = true,
            None if a == "geen-blind" => no_blind = true,
            None if a == "sim" || a == "--sim" => sim = true,
            _ => return Err(format!("onbekende optie {a}\n{}", usage())),
        }
    }
    if let Some(dst) = out.as_ref().filter(|d| d.exists()) {
        return Err(format!("{} bestaat al", dst.display()));
    }
    let path = Path::new(file);
    let (img, hdr) = fits::read(path).map_err(|e| format!("{file}: {e}"))?;
    // positie: opgegeven, anders uit de header
    let position = if blind {
        None
    } else {
        match (ra, dec) {
            (Some(r), Some(d)) => Some((r, d)),
            (None, None) => pcc::header_center(&hdr),
            _ => return Err("geef ra= en dec= allebei op".into()),
        }
        .map(|(r, d)| PositionHint {
            ra_deg: r,
            dec_deg: d,
            radius_deg: radius,
        })
    };
    // schaal: opgegeven, anders uit de header, anders uit de app (optiek)
    let scale = scale
        .or_else(|| match pcc::header_optics(&hdr) {
            (Some(f), Some(p)) => Some(pcc::pixel_scale(f, p)),
            _ => None,
        })
        .or_else(|| {
            let o = s.optics();
            (o.focal_length_mm > 0.0 && o.pixel_um > 0.0)
                .then(|| pcc::pixel_scale(o.focal_length_mm, o.pixel_um))
        })
        .map(|v| ScaleHint::new(v, tol));
    let hints = Hints { position, scale };
    let cat: Box<dyn StarCatalog> = if sim {
        Box::new(SimCatalog)
    } else {
        Box::new(
            download::open_default()
                .map_err(|e| format!("{e}\nDownloaden: nightgazer-cli catalogus download"))?,
        )
    };
    match position {
        Some(p) => println!(
            "Geschatte positie {} {} (straal {:.1}°)",
            fmt_ra(p.ra_deg / 15.0),
            fmt_dec(p.dec_deg),
            p.radius_deg
        ),
        None => println!("Geen positie: de hele hemel afzoeken (kan even duren)"),
    }
    if let Some(sc) = scale {
        println!(
            "Schaal {:.3}″/px ± {:.0}%",
            sc.arcsec_per_px,
            sc.tolerance * 100.0
        );
    } else {
        println!("Schaal onbekend: alle schalen proberen (traag)");
    }
    let last = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let l2 = last.clone();
    let opts = SolveOptions {
        timeout: Duration::from_secs_f64(timeout.max(1.0)),
        blind_fallback: !no_blind,
        progress: Some(Arc::new(move |p: &SolveProgress| {
            let pct = (p.fraction * 100.0) as u64;
            if p.blind && pct > l2.swap(pct, std::sync::atomic::Ordering::Relaxed) {
                eprint!("\rBlind zoeken: {pct}% ({} van {} vakken)", p.done, p.total);
                let _ = std::io::stderr().flush();
            }
        })),
        ..SolveOptions::default()
    };
    let r = solve_image(&img, Some(&hdr), &hints, cat.as_ref(), &opts);
    if last.load(std::sync::atomic::Ordering::Relaxed) > 0 {
        eprintln!();
    }
    let sol = r.map_err(|e| e.to_string())?;
    println!(
        "Midden    {} {}  (J2000; {:.5}° {:+.5}°)",
        fmt_ra(sol.ra_deg / 15.0),
        fmt_dec(sol.dec_deg),
        sol.ra_deg,
        sol.dec_deg
    );
    println!(
        "Schaal    {:.4}″/px · veld {:.2}° × {:.2}°",
        sol.scale_arcsec, sol.field_width_deg, sol.field_height_deg
    );
    println!(
        "Draaiing  {:.2}° (boven, van noord via oost){}",
        sol.rotation_deg,
        if sol.mirrored { " · gespiegeld" } else { "" }
    );
    println!(
        "Sterren   {} gekoppeld, rms {:.2}″ · {:.2} s, {} vak(ken){}",
        sol.matched,
        sol.rms_arcsec,
        sol.elapsed.as_secs_f64(),
        sol.patches,
        if sol.blind { ", blind gevonden" } else { "" }
    );
    if let Some(p) = position {
        let o = sol.offset_to(p.ra_deg, p.dec_deg);
        println!(
            "Afstand tot de geschatte positie {:.1}′ (richting {:.0}°)",
            o.separation_arcsec / 60.0,
            o.position_angle_deg
        );
    }
    if let Some(dst) = out {
        let cards = sol.fits_cards();
        if nachtwacht_imaging::cr2::is_cr2(path) {
            // ruw mozaïek als 16-bit FITS
            let data: Vec<u16> = img
                .data
                .iter()
                .map(|v| (v * 65535.0).round().clamp(0.0, 65535.0) as u16)
                .collect();
            let mut h = hdr.clone();
            sol.wcs.write_to(&mut h);
            fits::write_u16(&dst, (img.width, img.height, img.channels), &data, Some(&h))
                .map_err(|e| format!("{}: {e}", dst.display()))?;
        } else {
            nachtwacht_solve::wcs::copy_fits_with_cards(path, &dst, &cards)
                .map_err(|e| format!("{}: {e}", dst.display()))?;
        }
        println!("WCS geschreven: {}", dst.display());
    }
    Ok(())
}

/// `centreer`: richten en centreren met montering en camera uit de app (of `--sim`).
fn centre_cmd(args: &[String], s: &Settings) -> Result<(), String> {
    use nachtwacht_devices::DeviceKind;
    use nachtwacht_solve::{
        centre_on_target_and_wait, CentreMethod, CentreOptions, OpticsHint, SolveService,
        SolveSettings,
    };
    let sim = args.iter().any(|a| a == "--sim" || a == "sim");
    let mut set = SolveSettings::from_json(&s.data["apparatuur"]["platesolve"]);
    let (mut ra, mut dec) = (None, None);
    let mut words: Vec<&str> = Vec::new();
    for a in args {
        if a == "--sim" || a == "sim" {
            continue;
        }
        match a.split_once('=') {
            Some(("ra", v)) => {
                ra = Some(
                    nachtwacht_core::catalog::parse_ra(v)
                        .ok_or_else(|| format!("ra={v}: niet te lezen"))?,
                )
            }
            Some(("dec", v)) => {
                dec = Some(
                    nachtwacht_core::catalog::parse_dec(v)
                        .ok_or_else(|| format!("dec={v}: niet te lezen"))?,
                )
            }
            Some(("tolerantie", v)) => set.centre_tolerance_arcsec = number(v, "tolerantie")?,
            Some(("pogingen", v)) => set.centre_attempts = number(v, "pogingen")?.max(1.0) as u32,
            Some(("belichting", v)) => set.exposure_s = number(v, "belichting")?,
            Some(("bin", v)) => set.bin = number(v, "bin")?.clamp(1.0, 4.0) as u8,
            Some(("wachttijd", v)) => set.settle_s = number(v, "wachttijd")?.max(0.0),
            Some(("methode", v)) => {
                set.centre_method = CentreMethod::from_key(v)
                    .ok_or_else(|| format!("methode={v}: kies sync of verschuiven"))?
            }
            Some((k, _)) => return Err(format!("onbekende optie {k}=\n{HELP}")),
            None => words.push(a.as_str()),
        }
    }
    let (name, ra_h, dec) = match (ra, dec) {
        (Some(r), Some(d)) => (String::new(), r, d),
        (None, None) => crate::devices_cmd::target(&words)?,
        _ => return Err("geef ra= en dec= allebei op".into()),
    };
    let cat: Arc<dyn StarCatalog> = if sim {
        Arc::new(SimCatalog)
    } else {
        Arc::new(
            download::open_default()
                .map_err(|e| format!("{e}\nDownloaden: nightgazer-cli catalogus download"))?,
        )
    };
    let label = if name.is_empty() {
        "deze coördinaten".to_string()
    } else {
        name
    };
    println!(
        "Centreren op {label}: RA {} Dec {} (J2000), tolerantie {:.0}″, hoogstens {} opnames van {} s, {}",
        fmt_ra(ra_h),
        fmt_dec(dec),
        set.centre_tolerance_arcsec,
        set.centre_attempts,
        set.exposure_s,
        set.centre_method.label().to_lowercase()
    );
    let r = crate::devices_cmd::Rig::new(s, sim);
    r.open(DeviceKind::Mount)?;
    r.open(DeviceKind::Camera)?;
    if r.sim {
        r.hub.unpark();
        r.idle(DeviceKind::Mount, 120)?;
        r.hub.set_tracking(true);
        r.idle(DeviceKind::Mount, 30)?;
    }
    let mut opts = CentreOptions::new(set, OpticsHint::from_settings(s));
    if r.sim {
        // de simulator heeft zijn eigen optiek (die uit de instellingen)
        let c = nachtwacht_devices::sim::World::shared().config();
        opts.optics = OpticsHint {
            focal_mm: c.focal_length_mm,
            pixel_um: c.pixel_um,
        };
    }
    opts.on_step = Some(Arc::new(|st: &nachtwacht_solve::CentreStep| {
        if st.attempt > 0 {
            println!("  [{}] {}", st.attempt, st.text);
        } else {
            println!("  {}", st.text);
        }
    }));
    let service = SolveService::new(cat);
    let report = centre_on_target_and_wait(
        &r.hub,
        &service,
        (ra_h * 15.0, dec),
        &opts,
        &CancelToken::new(),
    );
    if report.ok() {
        Ok(())
    } else {
        Err(report.summary())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Een opname van de simulator als FITS, opgelost met de simulatorhemel; de kopie met
    /// WCS klopt met de oplossing.
    #[test]
    fn solves_a_simulator_fits_and_writes_wcs() {
        use chrono::TimeZone;
        use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimMount, World};
        use nachtwacht_devices::{Camera, Device, Exposure, Mount};
        let cfg = SimConfig {
            clock: SimClock::manual(chrono::Utc.with_ymd_and_hms(2026, 3, 1, 21, 0, 0).unwrap()),
            sensor_width: 1368,
            sensor_height: 912,
            pixel_um: 26.16,
            pointing_error_arcmin: (10.0, 5.0),
            ..SimConfig::default()
        };
        let world = World::new(cfg);
        let mut mount = SimMount::new(world.clone());
        let mut cam = SimCamera::new(world.clone());
        mount.connect().unwrap();
        cam.connect().unwrap();
        mount.unpark().unwrap();
        let lst = mount.status().unwrap().sidereal_time_h.unwrap();
        mount.slew_to((lst - 1.0).rem_euclid(24.0), 40.0).unwrap();
        while mount.status().unwrap().slewing {
            world.advance(0.5);
        }
        cam.start_exposure(&Exposure {
            seconds: 20.0,
            ..Exposure::default()
        })
        .unwrap();
        world.advance(20.1);
        let f = cam.download().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("sim.fits");
        let mut h = fits::Header::default();
        h.set("BAYERPAT", "RGGB");
        fits::write_u16(
            &src,
            (f.width as usize, f.height as usize, 1),
            &f.data,
            Some(&h),
        )
        .unwrap();
        let tp = world.true_pointing();
        let dst = dir.path().join("wcs.fits");
        let args: Vec<String> = [
            src.to_str().unwrap(),
            &format!("ra={}°", tp.ra2000_deg + 0.5),
            &format!("dec={}", tp.dec2000_deg - 0.3),
            "schaal=7.38",
            "sim",
            &format!("uit={}", dst.display()),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let set = Settings::load(dir.path().join("settings.json"));
        solve_cmd(&args, &set).unwrap();
        let (_, hb) = fits::read(&dst).unwrap();
        let w = nachtwacht_solve::Wcs::from_header(&hb).unwrap();
        let (ra, dec) = w.center(f.width as usize, f.height as usize);
        let d = nachtwacht_solve::coords::separation_deg(ra, dec, tp.ra2000_deg, tp.dec2000_deg);
        assert!(d * 3600.0 < 10.0, "{}″", d * 3600.0);
        // tweede keer: het doel bestaat al
        assert!(solve_cmd(&args, &set).is_err());
    }
}
