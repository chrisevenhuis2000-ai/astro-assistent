//! `belichting`, `live`, `melding` en `opstelling`: hulp tijdens en rond de nacht.

use std::path::PathBuf;

use nachtwacht_core::push::{self, PushConfig};
use nachtwacht_core::settings::Settings;
use nachtwacht_imaging::livestack::LiveStack;
use nachtwacht_imaging::{exposure, fits, subframes};

pub const COMMANDS: [&str; 4] = ["belichting", "live", "melding", "opstelling"];

pub const HELP: &str = "  Rond de nacht:
  nightgazer-cli belichting BIAS1 BIAS2 PROEF   advies voor de lengte van een sub, uit twee
                                       bias-opnamen en een proefopname (ruw, zelfde ISO)
      [--seconden T]                   belichting van de proefopname als die niet in de header staat
  nightgazer-cli live UIT.fits MAP|OPNAMEN...   snelle stapel zonder kalibratie (zoals de live
                                       stapel in het tabblad Sequentie), opname voor opname
  nightgazer-cli melding [TEKST]       proefmelding naar je telefoon (Instellingen > Meldingen)
  nightgazer-cli opstelling            de bewaarde opstellingen; * is de actieve
  nightgazer-cli opstelling kies NAAM | bewaar NAAM | verwijder NAAM
";

pub fn run(cmd: &str, pos: &[String], fl: &super::Flags, s: &mut Settings) -> Result<(), String> {
    match cmd {
        "belichting" => exposure_cmd(pos, fl),
        "live" => live_cmd(pos),
        "melding" => push_cmd(pos, s),
        "opstelling" => profile_cmd(pos, s),
        _ => Err(HELP.into()),
    }
}

fn exposure_cmd(pos: &[String], fl: &super::Flags) -> Result<(), String> {
    let [b1, b2, light] = pos else {
        return Err(format!("geef twee bias-opnamen en een proefopname\n{HELP}"));
    };
    let read = |p: &String| fits::read(p).map_err(|e| format!("{p}: {e}"));
    let ((a, _), (b, _), (l, hdr)) = (read(b1)?, read(b2)?, read(light)?);
    let seconds = match super::fnum(fl, "seconden")? {
        Some(t) => t,
        None => hdr
            .get_f64("EXPTIME")
            .or(hdr.get_f64("EXPOSURE"))
            .ok_or("de belichting staat niet in de header; geef --seconden T")?
            as f32,
    };
    let adv = exposure::advise(&a, &b, &l, seconds)?;
    println!(
        "uitleesruis {:.2} ADU · ruis van de achtergrond in de proefopname {:.2} ADU (16-bits schaal)",
        adv.read_noise * 65535.0,
        adv.background_noise * 65535.0
    );
    for line in adv.lines() {
        println!("{line}");
    }
    println!("\n  sub (s)   verlies t.o.v. oneindig lange subs");
    for t in [15.0f32, 30.0, 60.0, 120.0, 180.0, 300.0, 600.0] {
        println!("  {t:>6.0}    {:>4.1}%", adv.loss_at(t) * 100.0);
    }
    Ok(())
}

fn live_cmd(pos: &[String]) -> Result<(), String> {
    let (out, rest) = pos.split_first().ok_or_else(|| HELP.to_string())?;
    let out = PathBuf::from(out);
    if out.exists() {
        return Err(format!("{} bestaat al", out.display()));
    }
    let paths = super::subs_cmd::files(rest)?;
    if paths.is_empty() {
        return Err("geen opnamen gevonden".into());
    }
    let mut ls = LiveStack::new();
    for p in &paths {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        let exp = fits::read_header(p)
            .ok()
            .and_then(|h| h.get_f64("EXPTIME").or(h.get_f64("EXPOSURE")))
            .unwrap_or(0.0);
        match subframes::load(p)
            .map_err(|e| e.to_string())
            .and_then(|l| ls.add(&l, exp))
        {
            Ok(a) if ls.frames == 1 => println!("{name}: referentie, {} sterren", a.stars),
            Ok(a) => println!(
                "{name}: {} sterren gekoppeld, {:.2} px, verschoven {:+.1},{:+.1}",
                a.matched, a.rms, a.shift.0, a.shift.1
            ),
            Err(e) => println!("{name}: overgeslagen ({e})"),
        }
    }
    if ls.is_empty() {
        return Err("geen enkele opname was te stapelen".into());
    }
    fits::write(&out, &ls.image(), None).map_err(|e| format!("{}: {e}", out.display()))?;
    println!(
        "Klaar: {} ({} opnames, {} overgeslagen, {:.0} min, ruis ongeveer {:.1}× lager dan één opname)",
        out.display(),
        ls.frames,
        ls.skipped,
        ls.exposure_s / 60.0,
        (ls.frames as f32).sqrt()
    );
    Ok(())
}

fn push_cmd(pos: &[String], s: &Settings) -> Result<(), String> {
    let cfg = PushConfig::from_settings(&s.data["meldingen"]);
    if cfg.topic.trim().is_empty() {
        return Err(
            "nog geen onderwerp ingesteld: zet de meldingen aan in Instellingen > Meldingen op je telefoon"
                .into(),
        );
    }
    if pos.is_empty() {
        push::send_test(&cfg)?;
    } else {
        push::send(&cfg, push::Event::Finished, "Nightgazer", &pos.join(" "))?;
    }
    println!("Verstuurd naar onderwerp {} op {}", cfg.topic, cfg.server);
    Ok(())
}

fn profile_cmd(pos: &[String], s: &mut Settings) -> Result<(), String> {
    let name = || -> Result<String, String> {
        let n = pos[1..].join(" ");
        if n.trim().is_empty() {
            Err("geef de naam van de opstelling".to_string())
        } else {
            Ok(n.trim().to_string())
        }
    };
    match pos.first().map(String::as_str) {
        None | Some("lijst") => {
            let active = s.active_profile();
            let names = s.profile_names();
            if names.is_empty() {
                println!("Nog geen opstellingen bewaard (nightgazer-cli opstelling bewaar NAAM).");
            }
            for n in names {
                let mark = if active.as_deref() == Some(n.as_str()) {
                    "*"
                } else {
                    " "
                };
                println!("{mark} {n}");
            }
            return Ok(());
        }
        Some("kies") => {
            let n = name()?;
            if !s.switch_profile(&n) {
                return Err(format!("geen opstelling met de naam {n}"));
            }
            let o = s.optics();
            println!(
                "Opstelling {n}: {} · {:.0} mm f/{:.1} · {}",
                s.equipment().telescope,
                o.focal_length_mm,
                o.focal_length_mm / o.aperture_mm.max(1.0),
                s.equipment().camera
            );
        }
        Some("bewaar") => {
            let n = name()?;
            s.save_profile(&n);
            println!("Opstelling {n} bewaard en actief.");
        }
        Some("verwijder") => {
            let n = name()?;
            s.delete_profile(&n);
            println!("Opstelling {n} verwijderd.");
        }
        Some(x) => return Err(format!("onbekend: opstelling {x}\n{HELP}")),
    }
    s.save().map_err(|e| e.to_string())
}
