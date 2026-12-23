//! Flats vanaf de opdrachtregel: de flats-assistent (belichting zoeken, N flats, bias of
//! dark-flats, controle) met de camera uit de app of de simulator.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use chrono::{NaiveDate, Utc};
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::DeviceKind;
use nachtwacht_sequence::flats::{
    exposure_text, lights_settings, FlatCalibration, FlatOptions, FlatPhase, FlatRun, FlatSource,
};
use nachtwacht_sequence::{NightTimes, Site, StartOptions};

use crate::devices_cmd::Rig;

pub const COMMANDS: [&str; 1] = ["flats"];

pub const HELP: &str = "  Flats (zoals Apparatuur › Flats):
  nightgazer-cli flats                 zoekt de belichting (helderste kleurkanaal op ≈ 45 %,
                                       niets afgekapt; bij een DSLR alleen sluitertijden uit
                                       de tabel), maakt de flats en daarna bias, en controleert
                                       ze. Bewaart in <nachtmap>/<doel>/FLAT_auto_ISO…
      [--bron paneel|tshirt|hemel]     lichtbron (standaard paneel; hemel = schemerflats,
                                       de belichting wordt per opname bijgestuurd)
      [--aantal N]                     aantal flats (standaard 25)
      [--iso N]                        ISO (standaard die van de lights van vannacht, anders 800)
      [--filter NAAM] [--doel NAAM]    filter en doel (map en OBJECT; standaard 'flats')
      [--kalibratie bias|darkflats|geen]  wat erna komt (standaard bias)
      [--kalibratie-aantal N]          aantal bias of dark-flats (standaard 25)
      [--niveau PCT]                   doelniveau in procent (standaard 45)
      [--paneel PCT | --geen-paneel]   helderheid van een verbonden flatpaneel (standaard 50),
                                       of het paneel met rust laten
      [--map MAP] [--nacht JJJJ-MM-DD] waar de nachtmap staat (standaard die van Automatisch)
      [--sim]                          met de ingebouwde simulator (een lichtpaneel)
";

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

fn num(args: &[String], name: &str) -> Result<Option<f64>, String> {
    flag(args, name)
        .map(|v| {
            v.replace(',', ".")
                .parse::<f64>()
                .map_err(|_| format!("{name}: geen getal: {v}"))
        })
        .transpose()
}

/// De opties uit de argumenten en de instellingen.
pub fn options(args: &[String], s: &Settings) -> Result<FlatOptions, String> {
    let source = match flag(args, "--bron") {
        Some(v) => FlatSource::from_key(v)
            .ok_or_else(|| format!("--bron: kies paneel, tshirt of hemel (niet {v})"))?,
        None => FlatSource::Panel,
    };
    let calibration = match flag(args, "--kalibratie") {
        Some(v) => FlatCalibration::from_key(v)
            .ok_or_else(|| format!("--kalibratie: kies bias, darkflats of geen (niet {v})"))?,
        None => FlatCalibration::Bias,
    };
    let root = flag(args, "--map")
        .map(PathBuf::from)
        .unwrap_or_else(|| StartOptions::from_settings(s).output_root);
    let date = match flag(args, "--nacht") {
        Some(v) => NaiveDate::parse_from_str(v, "%Y-%m-%d")
            .map_err(|_| format!("--nacht: verwacht JJJJ-MM-DD, kreeg {v}"))?,
        None => NightTimes::date_for(&Site::from_settings(s), Utc::now()),
    };
    let night_dir = root.join(date.format("%Y-%m-%d").to_string());
    let target = flag(args, "--doel").unwrap_or("").to_string();
    let from_lights = lights_settings(&night_dir, (!target.is_empty()).then_some(target.as_str()));
    let iso = match num(args, "--iso")? {
        Some(v) => v as u32,
        None => from_lights.as_ref().map_or(800, |l| l.0 as u32),
    };
    let filter = flag(args, "--filter")
        .map(str::to_string)
        .or_else(|| from_lights.and_then(|l| l.1));
    let d = FlatOptions::default();
    Ok(FlatOptions {
        source,
        count: num(args, "--aantal")?.map_or(d.count, |v| v.max(1.0) as u32),
        iso: Some(iso),
        filter,
        target,
        night_dir,
        target_level: num(args, "--niveau")?
            .map_or(d.target_level, |v| (v / 100.0).clamp(0.1, 0.8)),
        calibration,
        calibration_count: num(args, "--kalibratie-aantal")?
            .map_or(d.calibration_count, |v| v.max(1.0) as u32),
        use_panel: !args.iter().any(|a| a == "--geen-paneel"),
        panel_pct: num(args, "--paneel")?.map_or(d.panel_pct, |v| v.clamp(1.0, 100.0) as u32),
        ..d
    })
}

pub fn run(_cmd: &str, args: &[String], s: &Settings) -> Result<(), String> {
    let sim = args.iter().any(|a| a == "--sim");
    let mut o = options(args, s)?;
    let rig = Rig::new(s, sim);
    if sim {
        let w = nachtwacht_devices::sim::World::shared();
        w.set_flat(Some(nachtwacht_devices::sim::SimFlat::default()));
        w.set_time_scale(60.0);
        o.ask_cover = false;
    }
    rig.open(DeviceKind::Camera)?;
    let stdin = std::io::stdin();
    let mut answer = || {
        let mut line = String::new();
        let _ = stdin.lock().read_line(&mut line);
        !line.trim().eq_ignore_ascii_case("n")
    };
    let mut out = std::io::stdout();
    flats(&rig.hub, o, &mut out, &mut answer)
}

/// De assistent draaien en meeschrijven naar `out`; `answer` beantwoordt de vraag om af te
/// dekken.
pub fn flats(
    hub: &Arc<nachtwacht_devices::manager::DeviceHub>,
    o: FlatOptions,
    out: &mut dyn Write,
    answer: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    let w = |out: &mut dyn Write, t: String| {
        let _ = writeln!(out, "{t}");
    };
    w(
        out,
        format!(
            "Flats ({}, {} stuks, ISO {}) naar {}",
            o.source.label(),
            o.count,
            o.iso.unwrap_or(0),
            o.flat_dir().display()
        ),
    );
    let run = FlatRun::start(hub.clone(), o);
    let mut seen = 0;
    loop {
        let s = run.snapshot();
        for l in &s.log[seen.min(s.log.len())..] {
            w(out, l.text.clone());
        }
        seen = s.log.len();
        if let Some(p) = &s.prompt {
            w(out, format!("{p} [Enter = ja, n = overslaan]"));
            let a = answer();
            run.answer(a);
            while run.snapshot().prompt.is_some() && !run.is_finished() {
                std::thread::sleep(Duration::from_millis(20));
            }
            continue;
        }
        if s.phase.finished() {
            run.wait(Duration::from_secs(5));
            if let Some(q) = &s.quality {
                w(
                    out,
                    format!(
                        "Controle: {} · hoeken {:.0} % van het midden · scheef {:.1} % · stof {} · {}",
                        q.levels.text(),
                        q.corner_ratio * 100.0,
                        q.asymmetry * 100.0,
                        q.dust_spots,
                        if q.ok { "goed" } else { "niet goed" }
                    ),
                );
            }
            if let Some(t) = s.exposure_s {
                w(out, format!("Belichting: {}", exposure_text(t)));
            }
            return match s.phase {
                FlatPhase::Done => Ok(()),
                FlatPhase::Cancelled => Err("afgebroken".into()),
                FlatPhase::Failed(e) => Err(e),
                _ => Ok(()),
            };
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_devices::manager::{DeviceHub, HubOptions};
    use nachtwacht_devices::sim::{SimCamera, SimClock, SimConfig, SimFlat, World};

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_from_dutch_flags() {
        let dir = tempfile::tempdir().unwrap();
        let s = Settings::load(dir.path().join("settings.json"));
        let o = options(
            &args(&[
                "--bron",
                "hemel",
                "--aantal",
                "30",
                "--iso",
                "1600",
                "--kalibratie",
                "darkflats",
                "--map",
                dir.path().to_str().unwrap(),
                "--nacht",
                "2026-10-03",
                "--doel",
                "M31",
                "--niveau",
                "40",
            ]),
            &s,
        )
        .unwrap();
        assert_eq!(o.source, FlatSource::Sky);
        assert_eq!(o.count, 30);
        assert_eq!(o.iso, Some(1600));
        assert_eq!(o.calibration, FlatCalibration::DarkFlats);
        assert!((o.target_level - 0.40).abs() < 1e-9);
        assert_eq!(o.night_dir, dir.path().join("2026-10-03"));
        assert!(o.flat_dir().ends_with("M31/FLAT_auto_ISO1600"));
        assert!(options(&args(&["--bron", "zaklamp"]), &s).is_err());
        assert!(options(&args(&["--nacht", "gisteren"]), &s).is_err());
        // standaard: paneel, 25, ISO 800 (geen lights), bias
        let d = options(&args(&["--map", dir.path().to_str().unwrap()]), &s).unwrap();
        assert_eq!(
            (d.source, d.count, d.iso, d.calibration),
            (FlatSource::Panel, 25, Some(800), FlatCalibration::Bias)
        );
    }

    #[test]
    fn flats_with_the_simulator_print_progress_and_save() {
        let dir = tempfile::tempdir().unwrap();
        let w = World::new(SimConfig {
            clock: SimClock::running_from(
                chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 10, 3, 18, 0, 0).unwrap(),
            ),
            sensor_width: 400,
            sensor_height: 300,
            time_scale: 60.0,
            flat: Some(SimFlat::default()),
            ..SimConfig::default()
        });
        let hub = DeviceHub::with_options(HubOptions {
            poll_idle: Duration::from_millis(30),
            poll_busy: Duration::from_millis(15),
            poll_exposing: Duration::from_millis(10),
            clock: {
                let w = w.clone();
                Arc::new(move || w.now())
            },
            ..HubOptions::default()
        });
        hub.attach_camera(Box::new(SimCamera::new(w.clone())));
        hub.connect_and_wait(DeviceKind::Camera, Duration::from_secs(20))
            .unwrap();
        while hub.snapshot().camera.and_then(|c| c.caps).is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let hub = Arc::new(hub);
        let o = FlatOptions {
            count: 3,
            calibration_count: 2,
            night_dir: dir.path().join("2026-10-03"),
            ..FlatOptions::default()
        };
        let mut out = Vec::new();
        let mut asked = 0;
        let mut yes = || {
            asked += 1;
            true
        };
        flats(&hub, o, &mut out, &mut yes).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("Belichting gevonden"), "{text}");
        assert!(text.contains("Flat 3/3"), "{text}");
        assert!(text.contains("Dek de telescoop af"), "{text}");
        assert!(text.contains("Controle:"), "{text}");
        assert_eq!(asked, 1);
        let flats = dir.path().join("2026-10-03/flats/FLAT_auto_ISO800");
        assert_eq!(std::fs::read_dir(flats).unwrap().count(), 3);
        let bias = dir.path().join("2026-10-03/bias/BIAS_0s_ISO800");
        assert_eq!(std::fs::read_dir(bias).unwrap().count(), 2);
    }
}
