//! Geleiden met PHD2 vanaf de opdrachtregel, met de instellingen van de app
//! (`settings.json` → `apparatuur.guiding`). PHD2 moet draaien met *Tools › Enable Server*.
//!
//! Elke opdracht verbindt, doet zijn ding, wacht tot PHD2 klaar is en verbreekt daarna weer;
//! PHD2 zelf blijft doen wat het deed (geleiden loopt dus door na `guiding start`).

use std::sync::Arc;
use std::time::Duration;

use nachtwacht_core::settings::Settings;
use nachtwacht_devices::manager::CancelToken;
use nachtwacht_devices::phd2::{AppState, Guider, GuiderStatus, GuidingSettings, Link};

/// Hulptekst, ingevoegd in de hulp van de apparaten.
pub const HELP: &str = "  Geleiden met PHD2 (PHD2 moet draaien met Tools › Enable Server):
  nightgazer-cli guiding               toestand, profiel, pixelschaal, ster en RMS
  nightgazer-cli guiding start         geleiden starten (zo nodig ster kiezen en kalibreren) en
                                       wachten tot het tot rust is
  nightgazer-cli guiding stop          geleiden en opnames van PHD2 stoppen
  nightgazer-cli guiding dither [PX]   ditheren (standaard uit de instellingen) en wachten
  nightgazer-cli guiding pauze | hervat  geleiden pauzeren of hervatten
  nightgazer-cli guiding profielen     profielen van PHD2 (* = gekozen)
  Opties: [--host NAAM] [--poort 4400 | --instantie N]; anders zoals in de app
";

/// Instellingen uit `settings.json` plus de opties; geeft ook de overige woorden.
pub fn settings_from<'a>(
    s: &Settings,
    args: &'a [String],
) -> Result<(GuidingSettings, Vec<&'a str>), String> {
    let mut g = GuidingSettings::from_json(&s.data["apparatuur"]["guiding"]);
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .map(String::as_str)
                .ok_or_else(|| format!("{name} zonder waarde"))
        };
        match a.as_str() {
            "--host" => g.host = value("--host")?.to_string(),
            "--poort" => {
                g.port = value("--poort")?
                    .parse()
                    .map_err(|_| "--poort: geen geldig poortnummer".to_string())?
            }
            "--instantie" => {
                let n: u32 = value("--instantie")?
                    .parse()
                    .map_err(|_| "--instantie: geen getal".to_string())?;
                if n == 0 {
                    return Err("--instantie begint bij 1".into());
                }
                g.set_instance(n);
            }
            other => rest.push(other),
        }
    }
    Ok((g, rest))
}

/// Verbinden en wachten tot we weten hoe PHD2 ervoor staat.
pub fn connect(set: &GuidingSettings) -> Result<Arc<Guider>, String> {
    let g = Guider::connect(set.clone());
    let basic = |s: &GuiderStatus| {
        s.connected() && s.state_known && s.equipment_connected.is_some() && s.profile.is_some()
    };
    // Kalibratie wordt als laatste gevraagd; wie die niet geeft (geen
    // montering) krijgt na de wachttijd toch de rest te zien.
    let _ = g
        .client()
        .wait_status(Duration::from_secs(6), &CancelToken::new(), |s| {
            matches!(s.link, Link::Lost { .. }) || (basic(s) && s.calibrated.is_some())
        });
    if !basic(&g.client().status()) {
        let st = g.client().status();
        return Err(match st.link {
            Link::Lost { error, .. } => error,
            _ => format!(
                "Geen antwoord van PHD2 op {}:{}. Draait PHD2, staat Tools › Enable Server aan?",
                set.host, set.port
            ),
        });
    }
    Ok(g)
}

fn state_word(s: AppState) -> &'static str {
    match s {
        AppState::Stopped => "gestopt",
        AppState::Selected => "ster gekozen",
        AppState::Calibrating => "kalibreert",
        AppState::Guiding => "geleidt",
        AppState::LostLock => "ster kwijt",
        AppState::Paused => "gepauzeerd",
        AppState::Looping => "lus",
        AppState::Unknown => "onbekend",
    }
}

/// De toestand als tekst.
pub fn status_text(st: &GuiderStatus, set: &GuidingSettings) -> String {
    let mut o = String::new();
    let yn = |b: Option<bool>, yes: &str, no: &str| match b {
        Some(true) => yes.to_string(),
        Some(false) => no.to_string(),
        None => "?".to_string(),
    };
    o += &format!(
        "PHD2 {} op {}:{} (instantie {})\n",
        st.phd2_version.as_deref().unwrap_or("?"),
        set.host,
        set.port,
        st.instance.unwrap_or_else(|| set.instance())
    );
    o += &format!("  toestand: {}\n", state_word(st.state));
    if let Some(p) = &st.profile {
        o += &format!("  profiel: {} (id {})\n", p.name, p.id);
    }
    o += &format!(
        "  apparatuur in PHD2: {}\n",
        yn(st.equipment_connected, "verbonden", "niet verbonden")
    );
    o += &format!(
        "  pixelschaal: {} · belichting: {} · kalibratie: {}\n",
        st.pixel_scale
            .map(|s| format!("{s:.2}″/px"))
            .unwrap_or_else(
                || "onbekend (vul brandpuntsafstand en pixelgrootte in PHD2 in)".into()
            ),
        st.exposure_ms
            .map(|ms| format!("{:.1} s", ms as f64 / 1000.0))
            .unwrap_or_else(|| "?".into()),
        yn(st.calibrated, "aanwezig", "nog niet")
    );
    if let (Some(snr), Some(hfd)) = (st.star_snr, st.star_hfd) {
        o += &format!("  ster: SNR {snr:.1} · HFD {hfd:.2} px\n");
    }
    if let Some(r) = st.rms_px(100) {
        let f = st.pixel_scale;
        let v = |px: f64| match f {
            Some(s) => format!("{:.2}″ ({px:.2} px)", px * s),
            None => format!("{px:.2} px"),
        };
        o += &format!(
            "  RMS over {} stappen: RA {} · Dec {} · totaal {}\n",
            r.n,
            v(r.ra),
            v(r.dec),
            v(r.total)
        );
    }
    if let Some(s) = &st.settling {
        o += &format!(
            "  komt tot rust: afstand {:.2} px, {:.0} van {:.0} s binnen de grens\n",
            s.distance, s.time_in_range, s.settle_time
        );
    }
    if let Some(a) = &st.last_alert {
        o += &format!("  laatste melding: {}\n", a.msg);
    }
    o
}

/// Wacht (kort) op een paar geleidestappen, voor de RMS.
fn collect_steps(g: &Guider) {
    let st = g.client().status();
    if st.state != AppState::Guiding {
        return;
    }
    let exp = st.exposure_ms.unwrap_or(2000).max(100) as u64;
    let wait = Duration::from_millis(exp * 6).min(Duration::from_secs(15));
    let _ = g
        .client()
        .wait_status(wait, &CancelToken::new(), |s| s.steps.len() >= 5);
}

/// Eén opdracht uitvoeren; geeft de tekst om te tonen.
pub fn execute(set: &GuidingSettings, words: &[&str]) -> Result<String, String> {
    let g = connect(set)?;
    let cancel = CancelToken::new();
    let e = |e: nachtwacht_devices::DeviceError| e.to_string();
    let out = match words.first().copied() {
        None | Some("status" | "toestand") => {
            collect_steps(&g);
            status_text(&g.client().status(), set)
        }
        Some("start") => {
            let r = g.start_with_settings(&cancel).map_err(e)?;
            format!(
                "Geleiden loopt, tot rust na {:.0} s ({} opnames).\n",
                r.elapsed.as_secs_f64(),
                r.total_frames
            )
        }
        Some("stop") => {
            g.stop_and_wait(Duration::from_secs(30), &cancel)
                .map_err(e)?;
            "Geleiden en opnames van PHD2 gestopt.\n".to_string()
        }
        Some("dither") => {
            let px = match words.get(1) {
                Some(v) => v
                    .replace(',', ".")
                    .parse::<f64>()
                    .ok()
                    .filter(|x| *x > 0.0)
                    .ok_or_else(|| format!("{v}: geen geldig aantal pixels"))?,
                None => set.dither_px,
            };
            let r = g
                .dither_and_wait(px, set.dither_ra_only, set.settle(), &cancel)
                .map_err(e)?;
            format!(
                "Geditherd ({px:.1} px{}), tot rust na {:.0} s.\n",
                if set.dither_ra_only {
                    ", alleen RA"
                } else {
                    ""
                },
                r.elapsed.as_secs_f64()
            )
        }
        Some("pauze" | "pauzeer") => {
            g.pause(false).map_err(e)?;
            "Geleiden gepauzeerd (de opnames van PHD2 lopen door).\n".to_string()
        }
        Some("hervat") => {
            g.resume().map_err(e)?;
            "Geleiden hervat.\n".to_string()
        }
        Some("profielen") => {
            let list = g.client().get_profiles().map_err(e)?;
            let cur = g.client().get_profile().map_err(e)?;
            let mut o = String::new();
            for p in list {
                let mark = if p.id == cur.id { "*" } else { " " };
                o += &format!("{mark} {:>3}  {}\n", p.id, p.name);
            }
            o
        }
        Some(other) => return Err(format!("onbekende opdracht: guiding {other}\n{HELP}")),
    };
    g.close();
    Ok(out)
}

pub fn run(args: &[String], s: &Settings) -> Result<(), String> {
    let (set, words) = settings_from(s, args)?;
    if words.first() == Some(&"start") {
        println!("Geleiden starten (kalibreren kan een paar minuten duren)…");
    }
    print!("{}", execute(&set, &words)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_devices::phd2::fake::{FakePhd2, FakeState};

    fn fake() -> FakePhd2 {
        let mut st = FakeState::default();
        st.exposure_ms = 1000;
        st.time_scale = 250.0;
        FakePhd2::start_on(0, st).unwrap()
    }

    #[test]
    fn options_override_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(dir.path().join("settings.json"));
        s.data["apparatuur"] = serde_json::json!({"guiding": {"host": "pc", "poort": 4402,
            "dither_pixels": 3.0}});
        let args: Vec<String> = ["dither", "--instantie", "2", "4"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        let (g, rest) = settings_from(&s, &args).unwrap();
        assert_eq!(g.host, "pc");
        assert_eq!(g.port, 4401);
        assert_eq!(g.dither_px, 3.0);
        assert_eq!(rest, vec!["dither", "4"]);
        let bad: Vec<String> = vec!["--poort".into(), "x".into()];
        assert!(settings_from(&s, &bad).is_err());
        let none: Vec<String> = vec!["--host".into()];
        assert!(settings_from(&s, &none).is_err());
        let zero: Vec<String> = vec!["--instantie".into(), "0".into()];
        assert!(settings_from(&s, &zero).is_err());
    }

    #[test]
    fn commands_against_the_fake_phd2() {
        let f = fake();
        let set = GuidingSettings {
            host: "127.0.0.1".into(),
            port: f.port(),
            settle_time_s: 2.0,
            settle_timeout_s: 30.0,
            ..Default::default()
        };
        let t = execute(&set, &[]).unwrap();
        assert!(t.starts_with("PHD2 2.6.13 op 127.0.0.1:"), "{t}");
        assert!(t.contains("toestand: gestopt"), "{t}");
        assert!(t.contains("profiel: CEM25P 731mm (id 2)"), "{t}");
        assert!(t.contains("apparatuur in PHD2: verbonden"), "{t}");
        assert!(t.contains("3.87″/px"), "{t}");
        let t = execute(&set, &["profielen"]).unwrap();
        assert!(t.contains("*   2  CEM25P 731mm"), "{t}");
        assert!(t.contains("    1  Simulator"), "{t}");
        let t = execute(&set, &["start"]).unwrap();
        assert!(t.starts_with("Geleiden loopt"), "{t}");
        let t = execute(&set, &["status"]).unwrap();
        assert!(t.contains("toestand: geleidt"), "{t}");
        assert!(t.contains("RMS over"), "{t}");
        assert!(t.contains("SNR"), "{t}");
        let t = execute(&set, &["dither", "3,5"]).unwrap();
        assert!(t.starts_with("Geditherd (3.5 px)"), "{t}");
        assert!(execute(&set, &["dither", "nul"]).is_err());
        assert!(execute(&set, &["pauze"]).unwrap().contains("gepauzeerd"));
        assert!(execute(&set, &["hervat"]).unwrap().contains("hervat"));
        assert!(execute(&set, &["stop"]).unwrap().contains("gestopt"));
        let e = execute(&set, &["vlieg"]).unwrap_err();
        assert!(e.contains("onbekende opdracht"), "{e}");
    }

    #[test]
    fn no_phd2_gives_a_clear_message() {
        let free = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let set = GuidingSettings {
            host: "127.0.0.1".into(),
            port: free,
            ..Default::default()
        };
        let e = execute(&set, &[]).unwrap_err();
        assert!(e.contains(&free.to_string()), "{e}");
    }
}
