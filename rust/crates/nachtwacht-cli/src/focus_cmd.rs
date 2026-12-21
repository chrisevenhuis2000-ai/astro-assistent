//! Scherpstellen vanaf de opdrachtregel: de scherptemaat van een opname (HFR, FWHM, sterren,
//! donuts, Bahtinov) en een autofocusrun met de focuser uit de app of de simulator.

use std::path::Path;
use std::sync::Arc;

use chrono::Utc;
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::focus::autofocus::{self, AfEvent, AutofocusReport, AutofocusRequest};
use nachtwacht_devices::focus::bahtinov::{self, BahtinovOptions, BahtinovQuality};
use nachtwacht_devices::focus::metrics::{self, FocusMetrics, MetricOptions, Plane, Region};
use nachtwacht_devices::focus::{FocusHistory, FocusSettings};
use nachtwacht_devices::manager::CancelToken;
use nachtwacht_devices::{DeviceKind, Frame, SensorType};
use nachtwacht_imaging::{cr2, fits};

use crate::devices_cmd::Rig;

/// De opdrachten van deze module.
pub const COMMANDS: [&str; 2] = ["scherpte", "autofocus"];

pub const HELP: &str = "  Scherpstellen (zoals Apparatuur › Scherpstellen):
  nightgazer-cli scherpte BESTAND      HFR, FWHM, sterren, donuts en contrast van een opname
                                       (FITS of Canon CR2; Bayer op volle resolutie)
      [--deel PCT]                     alleen het middelste deel (standaard 60 %; 100 = alles)
      [bahtinov]                       ook het Bahtinov-masker: fout van de middelste streep
                                       in pixels en micrometer (de helderste ster, of --ster X,Y)
      [--hoek GRADEN]                  hoek tussen de strepen (standaard uit de app, 20)
  nightgazer-cli autofocus             een autofocusrun met de focuser en camera uit de app
                                       (V-curve, passing, controle; terug naar het begin als
                                       het mislukt). Instellingen: apparatuur.scherpstellen
      [--sim]                          met de ingebouwde simulator
";

pub fn run(cmd: &str, args: &[String], s: &Settings) -> Result<(), String> {
    match cmd {
        "scherpte" => {
            let path = args
                .iter()
                .find(|a| !a.starts_with("--") && *a != "bahtinov" && !is_value(args, a))
                .ok_or_else(|| HELP.to_string())?;
            let o = SharpnessArgs::parse(args, s)?;
            print!("{}", sharpness_text(Path::new(path), &o, s)?);
            Ok(())
        }
        "autofocus" => autofocus_cmd(s, args.iter().any(|a| a == "--sim")),
        _ => Err(HELP.into()),
    }
}

/// Is `a` de waarde van een `--optie`?
fn is_value(args: &[String], a: &str) -> bool {
    args.windows(2)
        .any(|w| w[1] == a && matches!(w[0].as_str(), "--deel" | "--hoek" | "--ster"))
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

/// Opties van `scherpte`.
#[derive(Debug, Clone)]
pub struct SharpnessArgs {
    pub region_pct: u32,
    pub bahtinov: bool,
    pub angle_deg: f64,
    pub star: Option<(f64, f64)>,
}

impl SharpnessArgs {
    fn parse(args: &[String], s: &Settings) -> Result<Self, String> {
        let fs = FocusSettings::from_settings(s);
        let num = |n: &str| -> Result<Option<f64>, String> {
            flag(args, n)
                .map(|v| {
                    v.replace(',', ".")
                        .parse::<f64>()
                        .map_err(|_| format!("{n}: geen getal: {v}"))
                })
                .transpose()
        };
        let star = match flag(args, "--ster") {
            Some(v) => {
                let p: Vec<f64> = v
                    .split([',', ';'])
                    .filter_map(|x| x.trim().parse().ok())
                    .collect();
                if p.len() != 2 {
                    return Err(format!("--ster: verwacht X,Y, kreeg {v}"));
                }
                Some((p[0], p[1]))
            }
            None => None,
        };
        Ok(Self {
            region_pct: num("--deel")?
                .map(|v| v.clamp(5.0, 100.0) as u32)
                .unwrap_or(60),
            bahtinov: args.iter().any(|a| a == "bahtinov"),
            angle_deg: num("--hoek")?.unwrap_or(fs.manual.bahtinov_angle_deg),
            star,
        })
    }
}

/// Lees een FITS of CR2 als [`Frame`] (Bayer uit de header of het CR2).
pub fn read_frame(path: &Path) -> Result<(Frame, Option<f64>, Option<f64>), String> {
    let (img, hdr) = if cr2::is_cr2(path) {
        cr2::read(path).map_err(|e| format!("{}: {e}", path.display()))?
    } else {
        fits::read(path).map_err(|e| format!("{}: {e}", path.display()))?
    };
    let (w, h) = (img.width, img.height);
    let ch = img.channels.clamp(1, 3);
    let data: Vec<u16> = img
        .data
        .iter()
        .take(w * h * ch)
        .map(|v| (v * 65535.0).round().clamp(0.0, 65535.0) as u16)
        .collect();
    let pat = hdr
        .get("BAYERPAT")
        .map(|p| p.trim().trim_matches('\'').trim().to_uppercase());
    let (sensor, off) = match (ch, pat.as_deref()) {
        (1, Some("RGGB")) => (SensorType::Rggb, (0, 0)),
        (1, Some("GRBG")) => (SensorType::Rggb, (1, 0)),
        (1, Some("GBRG")) => (SensorType::Rggb, (0, 1)),
        (1, Some("BGGR")) => (SensorType::Rggb, (1, 1)),
        (3, _) => (SensorType::Color, (0, 0)),
        _ => (SensorType::Mono, (0, 0)),
    };
    let pixel = hdr.get_f64("XPIXSZ");
    let focal = hdr.get_f64("FOCALLEN");
    let f = Frame {
        width: w as u32,
        height: h as u32,
        channels: ch as u8,
        data,
        sensor,
        bayer_offset: off,
        exposure_s: hdr.get_f64("EXPTIME").unwrap_or(0.0),
        start: Utc::now(),
        light: true,
        bin: 1,
        gain: None,
        offset: None,
        temperature_c: None,
        pixel_um: (pixel.unwrap_or(0.0), pixel.unwrap_or(0.0)),
        camera_name: hdr
            .get("INSTRUME")
            .unwrap_or("")
            .trim_matches('\'')
            .trim()
            .to_string(),
        raw_file: None,
    };
    Ok((f, pixel, focal))
}

fn f2(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.2}")).unwrap_or_else(|| "–".into())
}

/// De tekst van `scherpte` (ook voor de tests).
pub fn sharpness_text(path: &Path, o: &SharpnessArgs, s: &Settings) -> Result<String, String> {
    let (f, pixel, focal) = read_frame(path)?;
    let optics = s.optics();
    let pixel = pixel.unwrap_or(optics.pixel_um);
    let focal = focal.unwrap_or(optics.focal_length_mm);
    let region = (o.region_pct < 100).then(|| Region::centre(f.width, f.height, o.region_pct));
    let (_, m) = metrics::measure_frame(&f, region, 65535, &MetricOptions::default());
    let mut t = String::new();
    t += &format!(
        "{}: {} × {} ({}), {} % van het midden\n",
        path.display(),
        f.width,
        f.height,
        match f.sensor {
            SensorType::Rggb => "Bayer, volle resolutie",
            SensorType::Color => "kleur",
            _ => "mono",
        },
        o.region_pct
    );
    t += &metrics_text(&m, pixel, focal);
    if o.bahtinov {
        let p = metrics::plane_from_frame(&f, None, 65535, metrics::BayerMode::Equalise);
        t += &bahtinov_text(&p, o, s, pixel, focal);
    }
    Ok(t)
}

/// Regels voor een meting.
pub fn metrics_text(m: &FocusMetrics, pixel_um: f64, focal_mm: f64) -> String {
    let mut t = String::new();
    t += &format!(
        "Sterren: {} gevonden, {} gebruikt ({} weggegooid als uitschieter, {} verzadigd)\n",
        m.stars_found, m.stars_used, m.rejected, m.saturated_stars
    );
    let scale = if pixel_um > 0.0 && focal_mm > 0.0 {
        Some(206.265 * pixel_um / focal_mm)
    } else {
        None
    };
    let arcsec = |v: Option<f64>| match (v, scale) {
        (Some(v), Some(sc)) => format!(" ({:.1}\")", v * sc),
        _ => String::new(),
    };
    t += &format!(
        "HFR {} px{} ± {} · FWHM {} px{}\n",
        f2(m.hfr),
        arcsec(m.hfr),
        f2(m.hfr_spread),
        f2(m.fwhm),
        arcsec(m.fwhm)
    );
    t += &format!(
        "Contrast {:.1} · achtergrond {:.0} ADU, ruis {:.1} · hoogste pixel {:.0}{}\n",
        m.contrast,
        m.background,
        m.noise,
        m.peak_adu,
        if m.saturated { " (verzadigd!)" } else { "" }
    );
    if m.donut {
        t += &format!(
            "Donuts: ver uit focus ({} van {}), obstructie {} — de HFR blijft bruikbaar (gemiddelde straal van de ring)\n",
            m.donuts,
            m.stars_used,
            m.obstruction
                .map(|o| format!("{:.0} %", o * 100.0))
                .unwrap_or_else(|| "–".into())
        );
    }
    if m.undersampled {
        t += "Onderbemonsterd: sterren kleiner dan 1,5 px FWHM; de HFR verandert dicht bij focus weinig\n";
    }
    if m.stars_used == 0 {
        t += "Geen bruikbare sterren: te kort belicht, wolken, of zo ver uit focus dat er niets te zien is\n";
    }
    t
}

fn bahtinov_text(p: &Plane, o: &SharpnessArgs, s: &Settings, pixel: f64, focal: f64) -> String {
    let opts = MetricOptions::default();
    let centre = match o.star {
        Some((x, y)) => Some(p.from_camera(x, y)),
        None => {
            let (bg, noise) = metrics::background_noise(p);
            let w = p.width as f64;
            let h = p.height as f64;
            metrics::find_stars(p, bg, noise, &opts)
                .into_iter()
                .filter(|st| st.x > 60.0 && st.y > 60.0 && st.x < w - 60.0 && st.y < h - 60.0)
                .max_by(|a, b| a.flux.total_cmp(&b.flux))
                .map(|st| (st.x, st.y))
        }
    };
    let Some(c) = centre else {
        return "Bahtinov: geen heldere ster gevonden\n".into();
    };
    let crop = p.crop_around(c.0, c.1, 400);
    let cam = p.to_camera(c.0, c.1);
    let r = bahtinov::analyse(
        &crop,
        crop.from_camera(cam.0, cam.1),
        &BahtinovOptions::default(),
    );
    let mut t = format!("Bahtinov rond ({:.0}, {:.0}): ", cam.0, cam.1);
    let Some(e) = r.error_px else {
        t += &format!("{}\n", r.message);
        return t;
    };
    let aperture = s.optics().aperture_mm;
    let um = bahtinov::focus_error_um(e, pixel, focal, aperture, o.angle_deg);
    t += &format!(
        "fout {e:+.2} px = {um:+.0} µm in het brandvlak (f {focal:.0} mm, D {aperture:.0} mm, {pixel:.2} µm, hoek {:.0}°){}\n",
        o.angle_deg,
        match r.quality {
            BahtinovQuality::Good => "",
            _ => " — onzeker",
        }
    );
    if let Some(h) = r.half_angle_deg {
        t += &format!(
            "Gemeten hoek tussen de strepen {h:.1}° (ingesteld {:.0}°)\n",
            o.angle_deg
        );
    }
    let sign = FocusSettings::from_settings(s).manual.bahtinov_sign;
    match bahtinov::advice(e, sign, 0.1) {
        Some(turn) => t += &format!("Advies: {}\n", turn.label()),
        None => {
            t +=
                "Richting onbekend: ijk hem één keer in de app (Scherpstellen › Bahtinov › IJken)\n"
        }
    }
    if !r.message.is_empty() {
        t += &format!("{}\n", r.message);
    }
    t
}

/// Een regel per gemeten punt.
fn point_line(e: &AfEvent) -> Option<String> {
    match e {
        AfEvent::Phase(p) => Some(format!("— {}", p.label())),
        AfEvent::Point(p) => Some(format!(
            "  stand {:>6}  HFR {:>5}  sterren {:>3}{}{}",
            p.position,
            f2(p.hfr),
            p.stars,
            if p.coarse { "  (los punt)" } else { "" },
            if p.donut { "  donut" } else { "" }
        )),
        AfEvent::Fit(c) => Some(match &c.chosen {
            Some(f) => format!(
                "  passing {}: beste stand {:.0}, HFR {:.2}, R² {:.3}",
                f.kind.label(),
                f.best_x,
                f.min_y,
                f.r2
            ),
            None => format!("  geen passing: {}", c.reason),
        }),
        AfEvent::Log(_) => None,
    }
}

/// De slotregels van een run.
pub fn report_text(r: &AutofocusReport) -> String {
    let mut t = r.summary();
    t.push('\n');
    if let Some(c) = r.curve.as_ref() {
        for f in [&c.hyperbola, &c.parabola, &c.trend].into_iter().flatten() {
            t += &format!(
                "  {}: beste {:.0}, R² {:.3}{}\n",
                f.kind.label(),
                f.best_x,
                f.r2,
                if c.chosen.as_ref().is_some_and(|x| x.kind == f.kind) {
                    "  ← gekozen"
                } else {
                    ""
                }
            );
        }
    }
    if let Some(tc) = r.temperature_c {
        t += &format!("Temperatuur {tc:.1} °C\n");
    }
    t += &format!(
        "Stap {} · {} punten · speling {} ({} stappen)\n",
        r.step,
        r.points.iter().filter(|p| !p.coarse).count(),
        r.backlash.method.label(),
        r.backlash.steps
    );
    t
}

fn autofocus_cmd(s: &Settings, sim: bool) -> Result<(), String> {
    let rig = Rig::new(s, sim);
    let mut settings = FocusSettings::from_settings(s);
    if sim {
        // de gedeelde simulator: echte donuts, en een kleiner beeld (bin 2) voor de snelheid
        let w = nachtwacht_devices::sim::World::shared();
        w.set_realistic_defocus(true, 0.25);
        w.set_time_scale(40.0);
        settings.bin = settings.bin.max(2);
    }
    rig.open(DeviceKind::Camera)?;
    rig.open(DeviceKind::Focuser)?;
    if sim {
        // de simulator kijkt anders naar de pool met een geparkeerde montering: richten
        rig.open(DeviceKind::Mount)?;
        rig.hub.unpark();
        rig.idle(DeviceKind::Mount, 60)?;
        rig.hub.set_tracking(true);
    }
    let o = s.optics();
    let req = AutofocusRequest {
        settings,
        focal_mm: o.focal_length_mm,
        aperture_mm: o.aperture_mm,
        source: "cli".into(),
    };
    let cancel = CancelToken::new();
    let hub = Arc::clone(&rig.hub);
    let on = |e: &AfEvent| {
        if let Some(l) = point_line(e) {
            println!("{l}");
        }
    };
    let rep = autofocus::run(&hub, &req, &cancel, &on);
    print!("{}", report_text(&rep));
    if !sim {
        match FocusHistory::append(&FocusHistory::default_path(), rep.history_entry()) {
            Ok(h) => {
                if let Some(sl) = h.slope() {
                    println!(
                        "Temperatuurhelling uit {} runs: {:+.1} stappen per °C",
                        sl.n, sl.steps_per_c
                    );
                }
            }
            Err(e) => println!("Geschiedenis niet bewaard: {e}"),
        }
    }
    if rep.success() {
        Ok(())
    } else {
        Err("autofocus niet gelukt".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_devices::focus::synth::{self, SynthStar};

    fn write_fits(path: &Path, w: usize, h: usize, data: &[f32], extra: &[(&str, &str)]) {
        let raw: Vec<u16> = data
            .iter()
            .map(|v| v.round().clamp(0.0, 65535.0) as u16)
            .collect();
        let mut hdr = fits::Header::default();
        for (k, v) in extra {
            hdr.set(k, v.to_string());
        }
        fits::write_u16(path, (w, h, 1), &raw, Some(&hdr)).unwrap();
    }

    fn settings(dir: &Path) -> Settings {
        Settings::load(dir.join("settings.json"))
    }

    #[test]
    fn sharpness_of_a_fits_gives_hfr_fwhm_and_arcseconds() {
        let dir = tempfile::tempdir().unwrap();
        let stars: Vec<_> = (0..20)
            .map(|i| {
                SynthStar::gauss(
                    40.0 + 50.0 * (i % 5) as f64,
                    40.0 + 50.0 * (i / 5) as f64,
                    60_000.0,
                    2.0,
                )
            })
            .collect();
        let data = synth::render(300, 260, &stars, 1000.0, 5.0, 3);
        let p = dir.path().join("ster.fits");
        write_fits(
            &p,
            300,
            260,
            &data,
            &[("XPIXSZ", "6.54"), ("FOCALLEN", "731")],
        );
        let s = settings(dir.path());
        let o = SharpnessArgs::parse(&["--deel".into(), "100".into()], &s).unwrap();
        let t = sharpness_text(&p, &o, &s).unwrap();
        assert!(t.contains("300 × 260 (mono)"), "{t}");
        assert!(t.contains("20 gevonden"), "{t}");
        // σ = 2: HFR 2,51 px, FWHM 4,71 px; 1,845"/px
        assert!(t.contains("HFR 2.5"), "{t}");
        assert!(t.contains("FWHM 4.7"), "{t}");
        assert!(
            t.contains("HFR 2.53 px (4.7\")") || t.contains("HFR 2.52 px (4.6\")"),
            "{t}"
        );
        assert!(!t.contains("Donuts"), "{t}");
    }

    #[test]
    fn sharpness_with_bahtinov_reports_microns_and_asks_for_calibration() {
        let dir = tempfile::tempdir().unwrap();
        let (w, h) = (420usize, 420usize);
        let mut data = synth::render(
            w,
            h,
            &[SynthStar::gauss(210.3, 205.6, 3_000_000.0, 2.5)],
            1000.0,
            6.0,
            5,
        );
        let lines = synth::bahtinov_lines(40.0, 20.0, 1.0, (0.0, 0.0), 400.0, 1.3, 70.0);
        synth::add_lines(&mut data, w, h, 210.3, 205.6, &lines);
        let p = dir.path().join("bahtinov.fits");
        write_fits(&p, w, h, &data, &[("XPIXSZ", "6.54"), ("FOCALLEN", "731")]);
        let s = settings(dir.path());
        let o = SharpnessArgs::parse(&["bahtinov".into()], &s).unwrap();
        let t = sharpness_text(&p, &o, &s).unwrap();
        // 1 px ≈ 62,7 µm met 731/152, 6,54 µm, 20°
        assert!(t.contains("+1.0") && t.contains("µm"), "{t}");
        assert!(
            t.contains("+63 µm") || t.contains("+62 µm") || t.contains("+64 µm"),
            "{t}"
        );
        assert!(t.contains("Richting onbekend"), "{t}");
    }

    #[test]
    fn report_text_lists_the_fits_and_the_outcome() {
        let rep = AutofocusReport {
            started: Utc::now(),
            finished: Utc::now(),
            outcome: autofocus::AfOutcome::Failed("geen sterren".into()),
            start_position: 1000,
            final_position: 1000,
            best_position: None,
            hfr_before: None,
            hfr_after: None,
            points: Vec::new(),
            curve: None,
            step: 40,
            temperature_c: Some(7.25),
            filter: None,
            filter_offset: 0,
            reference_position: None,
            backlash: Default::default(),
            approach: Default::default(),
            exposure_s: 3.0,
            source: "cli".into(),
            log: Vec::new(),
        };
        let t = report_text(&rep);
        assert!(
            t.starts_with("Autofocus mislukt: geen sterren; focuser op 1000"),
            "{t}"
        );
        assert!(
            t.contains("Temperatuur 7.2 °C") || t.contains("Temperatuur 7.3 °C"),
            "{t}"
        );
        assert!(t.contains("Stap 40 · 0 punten"), "{t}");
    }
}
