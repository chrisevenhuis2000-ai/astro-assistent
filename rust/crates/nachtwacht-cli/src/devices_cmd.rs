//! Apparaten bedienen vanaf de opdrachtregel, met dezelfde drivers als het tabblad Apparatuur
//! (`settings.json` → `apparatuur`) of met `--sim` de ingebouwde simulator.
//!
//! Elke opdracht koppelt alleen wat hij nodig heeft, wacht tot het klaar is en ontkoppelt bij
//! het afsluiten zonder iets te bewegen.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use chrono::Utc;
use nachtwacht_core::catalog;
use nachtwacht_core::settings::Settings;
use nachtwacht_devices::capture::{self, CaptureInfo};
use nachtwacht_devices::config::{self, DriverChoice};
use nachtwacht_devices::manager::{
    fmt_dec, fmt_ra, j2000_to_jnow, kind_label, CancelToken, DeviceHub, SafetyLimits,
};
use nachtwacht_devices::{alpaca, ascom, ioptron, DeviceKind, Exposure, GainMode, SensorType};

/// De opdrachten van deze module (eerste woord op de regel).
pub const COMMANDS: [&str; 8] = [
    "apparaten",
    "richt",
    "belicht",
    "parkeer",
    "unpark",
    "ontparkeer",
    "focus",
    "filter",
];

/// Hulptekst, ingevoegd in de algemene hulp.
pub const HELP: &str =
    "  Apparaten (eigen aansturing zoals het tabblad Apparatuur; drivers uit de app):
  nachtwacht apparaten                 verbinden en per apparaat info, mogelijkheden en status
  nachtwacht apparaten zoek            Alpaca-servers en hun apparaten op het netwerk zoeken
  nachtwacht apparaten poorten         seriële poorten (COM3, /dev/ttyUSB0) voor een iOptron-montering
  nachtwacht apparaten ascom           geïnstalleerde ASCOM-drivers per soort (alleen Windows)
  nachtwacht richt DOEL | RA DEC       richten (M42, NGC 7000 of 05:35:17 -05:23:28, J2000) en
                                       wachten tot hij er staat; weigert onder de veiligheidsgrens
  nachtwacht belicht SECONDEN [iso=800 | gain=100] [bin=2] [dark] [uit=BESTAND.fits|MAP]
                                       opname maken, bewaren als 16-bit FITS, cijfers tonen
                                       (zonder uit=: in de opnamemap uit de app)
  nachtwacht parkeer | unpark          montering parkeren of ontparkeren
  nachtwacht focus STAND | +N | -N     focuser naar een stand, of N stappen naar buiten/binnen
  nachtwacht filter NAAM | NUMMER      filter kiezen (nummer vanaf 1)
  Gemeenschappelijk: [--sim] de ingebouwde simulator in plaats van de drivers uit de app
";

const KEYS: [(DeviceKind, &str); 4] = [
    (DeviceKind::Mount, "montering"),
    (DeviceKind::Camera, "camera"),
    (DeviceKind::Focuser, "focuser"),
    (DeviceKind::FilterWheel, "filterwiel"),
];

fn key(kind: DeviceKind) -> &'static str {
    KEYS.iter().find(|k| k.0 == kind).map(|k| k.1).unwrap_or("")
}

struct Rig<'a> {
    s: &'a Settings,
    sim: bool,
    hub: DeviceHub,
}

impl<'a> Rig<'a> {
    fn new(s: &'a Settings, sim: bool) -> Self {
        let hub = DeviceHub::new();
        let a = &s.data["apparatuur"];
        let mut lim = SafetyLimits::from_settings(s);
        lim.min_altitude_deg = a["min_hoogte"].as_f64().unwrap_or(10.0);
        if !a["horizon_gebruiken"].as_bool().unwrap_or(true) {
            lim.horizon.clear();
        }
        hub.set_safety_limits(lim);
        if sim {
            // de simulator wat sneller, zodat richten en belichten niet echt lang duren
            nachtwacht_devices::sim::World::shared().set_time_scale(10.0);
        }
        Self { s, sim, hub }
    }

    fn choice(&self, kind: DeviceKind) -> DriverChoice {
        if self.sim {
            return DriverChoice::Sim;
        }
        serde_json::from_value(self.s.data["apparatuur"][key(kind)].clone()).unwrap_or_default()
    }

    /// Koppelen, verbinden en wachten op de eerste status.
    fn open(&self, kind: DeviceKind) -> Result<(), String> {
        let c = self.choice(kind);
        let name = kind_label(kind);
        let none = || {
            format!(
                "{name}: geen apparaat ingesteld. Kies er een in het tabblad Apparatuur, of gebruik --sim."
            )
        };
        let ok = match kind {
            DeviceKind::Mount => config::open_mount(&c).map(|d| self.hub.attach_mount(d)),
            DeviceKind::Camera => config::open_camera(&c).map(|d| self.hub.attach_camera(d)),
            DeviceKind::Focuser => config::open_focuser(&c).map(|d| self.hub.attach_focuser(d)),
            DeviceKind::FilterWheel => {
                config::open_filter_wheel(&c).map(|d| self.hub.attach_filter_wheel(d))
            }
        };
        ok.ok_or_else(none)?;
        self.hub
            .connect_and_wait(kind, Duration::from_secs(20))
            .map_err(|e| format!("{name}: {e}"))?;
        if kind == DeviceKind::Mount && self.sim {
            let l = self.s.location();
            self.hub
                .sync_time_and_site(Utc::now(), l.lat, l.lon, l.elevation);
        }
        // eerste status afwachten
        let end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < end {
            let snap = self.hub.snapshot();
            let have = match kind {
                DeviceKind::Mount => snap.mount.as_ref().is_some_and(|v| v.status.is_some()),
                DeviceKind::Camera => snap.camera.as_ref().is_some_and(|v| v.status.is_some()),
                DeviceKind::Focuser => snap.focuser.as_ref().is_some_and(|v| v.status.is_some()),
                DeviceKind::FilterWheel => snap
                    .filter_wheel
                    .as_ref()
                    .is_some_and(|v| v.status.is_some()),
            };
            if have {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn idle(&self, kind: DeviceKind, secs: u64) -> Result<(), String> {
        self.hub
            .wait_idle(kind, Duration::from_secs(secs), &CancelToken::new())
            .map_err(|e| e.to_string())
    }
}

pub fn run(cmd: &str, args: &[String], s: &Settings) -> Result<(), String> {
    let sim = args.iter().any(|a| a == "--sim");
    let pos: Vec<&str> = args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--sim")
        .collect();
    match cmd {
        "apparaten" if pos.first() == Some(&"zoek") => search(),
        "apparaten" if pos.first() == Some(&"poorten") => ports(),
        "apparaten" if pos.first() == Some(&"ascom") => ascom_drivers(),
        "apparaten" => status(&Rig::new(s, sim)),
        "richt" => slew(&Rig::new(s, sim), &pos),
        "belicht" => expose(&Rig::new(s, sim), &pos),
        "parkeer" => {
            let r = Rig::new(s, sim);
            r.open(DeviceKind::Mount)?;
            println!("Parkeren…");
            r.hub
                .park_and_wait(Duration::from_secs(600), &CancelToken::new())
                .map_err(|e| e.to_string())?;
            println!("Montering geparkeerd.");
            Ok(())
        }
        "unpark" | "ontparkeer" => {
            let r = Rig::new(s, sim);
            r.open(DeviceKind::Mount)?;
            r.hub.unpark();
            r.idle(DeviceKind::Mount, 120)?;
            println!("Montering ontparkeerd.");
            Ok(())
        }
        "focus" => focus(&Rig::new(s, sim), &pos),
        "filter" => filter(&Rig::new(s, sim), &pos),
        _ => Err(HELP.into()),
    }
}

fn yes(b: bool) -> &'static str {
    if b {
        "ja"
    } else {
        "nee"
    }
}

fn status(r: &Rig) -> Result<(), String> {
    for (kind, _) in KEYS {
        let name = kind_label(kind);
        let c = r.choice(kind);
        let how = match &c {
            DriverChoice::Geen => {
                println!("{name}: geen apparaat ingesteld");
                continue;
            }
            DriverChoice::Ioptron { poort, baud: 0 } => {
                format!("iOptron op {poort}, baudrate automatisch")
            }
            DriverChoice::Ioptron { poort, baud } => format!("iOptron op {poort}, {baud} baud"),
            DriverChoice::Ascom { progid } => format!("ASCOM {progid}"),
            DriverChoice::Sim => "simulator".to_string(),
            DriverChoice::Canon { id } if id.is_empty() => "Canon over USB".to_string(),
            DriverChoice::Canon { id } => format!("Canon over USB, {id}"),
            DriverChoice::Alpaca {
                host,
                poort,
                nummer,
            } => format!("Alpaca {host}:{poort} #{nummer}"),
        };
        println!("\n{name} ({how})");
        if let Err(e) = r.open(kind) {
            println!("  niet verbonden: {e}");
            continue;
        }
        let snap = r.hub.snapshot();
        if let Some(i) = snap.state(kind).and_then(|s| s.info.as_ref()) {
            println!("  {} · {} {}", i.name, i.driver_info, i.driver_version);
            // iOptron: poort, firmware en een eventuele waarschuwing; ASCOM: de beschrijving
            // van de driver
            if matches!(c, DriverChoice::Ioptron { .. } | DriverChoice::Ascom { .. }) {
                for part in i.description.split(" · ").filter(|p| !p.trim().is_empty()) {
                    println!("  {part}");
                }
            }
        }
        match kind {
            DeviceKind::Mount => {
                let v = snap.mount.as_ref();
                if let Some(c) = v.and_then(|v| v.caps.as_ref()) {
                    println!(
                        "  kan: richten {}, sync {}, parkeren {}, thuisstand {}, volgen {}, pulsgeleiden {}",
                        yes(c.can_slew),
                        yes(c.can_sync),
                        yes(c.can_park),
                        yes(c.can_find_home),
                        yes(c.can_set_tracking),
                        yes(c.can_pulse_guide)
                    );
                }
                if let Some(st) = v.and_then(|v| v.status.as_ref()) {
                    println!(
                        "  RA {}  Dec {}  hoogte {}  az {}",
                        fmt_ra(st.ra_h),
                        fmt_dec(st.dec_deg),
                        st.alt_deg.map(|a| format!("{a:.1}°")).unwrap_or("-".into()),
                        st.az_deg.map(|a| format!("{a:.1}°")).unwrap_or("-".into())
                    );
                    println!(
                        "  volgt {}, geparkeerd {}, thuis {}, pierzijde {:?}{}",
                        yes(st.tracking),
                        yes(st.parked),
                        yes(st.at_home),
                        st.pier_side,
                        if st.pier_side_estimated {
                            " (geschat)"
                        } else {
                            ""
                        }
                    );
                }
            }
            DeviceKind::Camera => {
                let v = snap.camera.as_ref();
                if let Some(c) = v.and_then(|v| v.caps.as_ref()) {
                    let sensor = match c.sensor {
                        SensorType::Mono => "mono",
                        SensorType::Rggb => "kleur (RGGB)",
                        SensorType::Color => "kleur",
                        SensorType::Other => "ander patroon",
                    };
                    let gain = match &c.gain {
                        GainMode::None => "niet instelbaar".to_string(),
                        GainMode::Range { min, max } => format!("{min}..{max}"),
                        GainMode::List(l) => l.join(", "),
                    };
                    println!(
                        "  {} × {} px, {:.2} µm, {sensor}, bin tot {}, belichting {}..{} s",
                        c.width,
                        c.height,
                        c.pixel_um.0,
                        c.max_bin,
                        c.exposure_min_s,
                        c.exposure_max_s
                    );
                    println!("  versterking: {gain}; koeling {}", yes(c.can_cool));
                }
                if let Some(st) = v.and_then(|v| v.status.as_ref()) {
                    println!(
                        "  toestand {:?}, sensor {}",
                        st.state,
                        st.temperature_c
                            .map(|t| format!("{t:.1} °C"))
                            .unwrap_or("-".into())
                    );
                }
            }
            DeviceKind::Focuser => {
                let v = snap.focuser.as_ref();
                if let Some(c) = v.and_then(|v| v.caps.as_ref()) {
                    println!(
                        "  absoluut {}, hoogste stand {}, temperatuurcompensatie {}",
                        yes(c.absolute),
                        c.max_step,
                        yes(c.temp_comp_available)
                    );
                }
                if let Some(st) = v.and_then(|v| v.status.as_ref()) {
                    println!(
                        "  stand {}, temperatuur {}",
                        st.position,
                        st.temperature_c
                            .map(|t| format!("{t:.1} °C"))
                            .unwrap_or("-".into())
                    );
                }
            }
            DeviceKind::FilterWheel => {
                if let Some(st) = snap.filter_wheel.as_ref().and_then(|v| v.status.as_ref()) {
                    let list: Vec<String> = st
                        .names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| {
                            let off = st.focus_offsets.get(i).copied().unwrap_or(0);
                            let mark = if st.position == Some(i) { "*" } else { "" };
                            format!("{}:{n}{mark} ({off:+})", i + 1)
                        })
                        .collect();
                    println!("  filters: {}", list.join("  "));
                }
            }
        }
    }
    Ok(())
}

fn search() -> Result<(), String> {
    println!("Zoeken naar Alpaca-servers (2 s)…");
    let found = alpaca::discover(Duration::from_secs(2));
    if found.is_empty() {
        println!(
            "Niets gevonden. Staat de Alpaca-server aan (ASCOM Remote, de Alpaca-simulators) en laat de firewall UDP-poort 32227 door?"
        );
        return Ok(());
    }
    for (host, port) in found {
        let name = alpaca::server_info(&host, port)
            .map(|s| format!("{} ({} {})", s.server_name, s.manufacturer, s.version))
            .unwrap_or_default();
        println!("\n{host}:{port}  {name}");
        match alpaca::configured_devices(&host, port) {
            Ok(list) if list.is_empty() => println!("  geen apparaten die Nightgazer kent"),
            Ok(list) => {
                for d in list {
                    println!("  {:<11} #{}  {}", kind_label(d.kind), d.number, d.name);
                }
            }
            Err(e) => println!("  apparaten opvragen mislukt: {e}"),
        }
    }
    Ok(())
}

fn ports() -> Result<(), String> {
    let list = ioptron::list_ports();
    if list.is_empty() {
        println!(
            "Geen seriële poorten gevonden. Zit de kabel erin en staat de montering aan? Een \
             USB-serieelkabel of de USB-poort van de montering heeft een driver voor de chip nodig \
             (Prolific, FTDI, CH340 of CP210x); in Apparaatbeheer staat de poort dan onder \
             Poorten (COM & LPT)."
        );
        return Ok(());
    }
    for p in list {
        println!("{:<14} {}", p.name, p.description);
    }
    println!(
        "\nKies de poort in het tabblad Apparatuur (montering → iOptron), of zet hem in \
         settings.json onder apparatuur.montering."
    );
    Ok(())
}

fn ascom_drivers() -> Result<(), String> {
    if !ascom::available() {
        println!(
            "ASCOM-drivers bestaan alleen op Windows. Gebruik op dit systeem Alpaca \
             (`nachtwacht apparaten zoek`), bijvoorbeeld via ASCOM Remote op de Windows-laptop."
        );
        return Ok(());
    }
    let Some(v) = ascom::platform_version() else {
        println!(
            "Het ASCOM Platform is niet geïnstalleerd. Installeer het van ascom-standards.org en \
             daarna de ASCOM-driver van je apparaat."
        );
        return Ok(());
    };
    println!("ASCOM Platform {v}");
    for (kind, _) in KEYS {
        println!("\n{}", kind_label(kind));
        let list = ascom::list_drivers(kind);
        if list.is_empty() {
            println!("  geen drivers geïnstalleerd");
        }
        for d in list {
            println!("  {:<40} {}", d.progid, d.name);
        }
    }
    println!(
        "\nLet op: 32-bits drivers die alleen als DLL bestaan kan Nightgazer (64-bits) niet laden; \
         gebruik die via ASCOM Remote als Alpaca-apparaat."
    );
    Ok(())
}

/// Doel uit de argumenten: een naam uit de catalogus of RA en Dec (J2000).
fn target(pos: &[&str]) -> Result<(String, f64, f64), String> {
    if pos.is_empty() {
        return Err(
            "gebruik: nachtwacht richt DOEL | RA DEC (bv. M42 of 05:35:17 -05:23:28)".into(),
        );
    }
    if pos.len() == 2 {
        if let (Some(ra), Some(dec)) = (catalog::parse_ra(pos[0]), catalog::parse_dec(pos[1])) {
            return Ok((String::new(), ra, dec));
        }
    }
    let q = pos.join(" ");
    let hits = catalog::search(&q, 1);
    let f = hits
        .first()
        .ok_or_else(|| format!("{q} niet gevonden in de catalogus; typ anders RA en Dec"))?;
    Ok((f.target.name.clone(), f.target.ra_h, f.target.dec_d))
}

fn slew(r: &Rig, pos: &[&str]) -> Result<(), String> {
    let (name, ra, dec) = target(pos)?;
    let label = if name.is_empty() {
        "deze coördinaten".to_string()
    } else {
        name.clone()
    };
    let lim = r.hub.safety_limits();
    let now = Utc::now();
    let (ra_now, dec_now) = j2000_to_jnow(ra, dec, now);
    let (alt, az) = lim.alt_az(ra_now, dec_now, now);
    let limit = lim.limit_at(az);
    println!(
        "{label}: RA {} Dec {} (J2000), nu op {alt:.1}° hoogte, azimut {az:.0}°; grens daar {limit:.0}°",
        fmt_ra(ra),
        fmt_dec(dec)
    );
    if alt < limit {
        return Err(format!(
            "Richten geweigerd: {label} staat onder de veiligheidsgrens ({alt:.1}° < {limit:.0}°)."
        ));
    }
    r.open(DeviceKind::Mount)?;
    if r.sim {
        r.hub.unpark();
        r.idle(DeviceKind::Mount, 120)?;
    }
    if r.hub
        .snapshot()
        .mount
        .and_then(|m| m.status)
        .is_some_and(|s| s.parked)
    {
        return Err("De montering is geparkeerd. Ontparkeer eerst: nachtwacht unpark".into());
    }
    println!("Richten…");
    let hub = &r.hub;
    let res = std::thread::scope(|sc| {
        let h =
            sc.spawn(|| hub.slew_and_wait(ra, dec, Duration::from_secs(600), &CancelToken::new()));
        let mut last = Instant::now();
        while !h.is_finished() {
            std::thread::sleep(Duration::from_millis(100));
            if last.elapsed() >= Duration::from_secs(2) {
                last = Instant::now();
                if let Some((ra, dec)) = hub.snapshot().mount_j2000 {
                    println!("  nu RA {}  Dec {}", fmt_ra(ra), fmt_dec(dec));
                }
            }
        }
        h.join()
            .unwrap_or_else(|_| Err(nachtwacht_devices::DeviceError::Cancelled("".into())))
    });
    res.map_err(|e| e.to_string())?;
    match hub.snapshot().mount_j2000 {
        Some((ra, dec)) => println!(
            "Montering staat op {label}: RA {}  Dec {}",
            fmt_ra(ra),
            fmt_dec(dec)
        ),
        None => println!("Montering staat op {label}."),
    }
    Ok(())
}

fn expose(r: &Rig, pos: &[&str]) -> Result<(), String> {
    let usage = "gebruik: nachtwacht belicht SECONDEN [iso=800 | gain=100] [bin=2] [dark] [uit=BESTAND.fits|MAP]";
    let seconds: f64 = pos
        .first()
        .and_then(|v| v.replace(',', ".").parse().ok())
        .filter(|v: &f64| *v >= 0.0)
        .ok_or(usage)?;
    let (mut iso, mut gain, mut bin, mut dark, mut out) = (None, None, 1u8, false, None);
    for a in &pos[1..] {
        match a.split_once('=') {
            Some(("iso", v)) => iso = Some(v.parse::<i64>().map_err(|_| usage)?),
            Some(("gain", v)) => gain = Some(v.parse::<i32>().map_err(|_| usage)?),
            Some(("bin", v)) => bin = v.parse().map_err(|_| usage)?,
            Some(("uit", v)) => out = Some(PathBuf::from(v)),
            None if *a == "dark" => dark = true,
            _ => return Err(format!("onbekende optie {a}\n{usage}")),
        }
    }
    if let Some(p) = out.as_ref().filter(|p| p.exists() && !p.is_dir()) {
        return Err(format!(
            "{} bestaat al; Nightgazer overschrijft geen opnames",
            p.display()
        ));
    }
    r.open(DeviceKind::Camera)?;
    // de rest alleen voor de header; niet ingesteld of niet bereikbaar is geen probleem
    for k in [
        DeviceKind::Mount,
        DeviceKind::Focuser,
        DeviceKind::FilterWheel,
    ] {
        if r.choice(k).is_set() {
            if let Err(e) = r.open(k) {
                eprintln!("(zonder {}: {e})", kind_label(k).to_lowercase());
            }
        }
    }
    let snap = r.hub.snapshot();
    let caps = snap
        .camera
        .as_ref()
        .and_then(|c| c.caps.clone())
        .ok_or("geen gegevens van de camera")?;
    let gain = match (&caps.gain, iso, gain) {
        (GainMode::List(l), Some(iso), _) => Some(
            l.iter()
                .position(|n| {
                    n.chars().filter(char::is_ascii_digit).collect::<String>() == iso.to_string()
                })
                .ok_or_else(|| format!("ISO {iso} kan niet; kies uit: {}", l.join(", ")))?
                as i32,
        ),
        (GainMode::List(l), None, Some(g)) if (g as usize) < l.len() => Some(g),
        (GainMode::Range { min, max }, _, Some(g)) if (*min..=*max).contains(&g) => Some(g),
        (GainMode::Range { min, max }, _, Some(g)) => {
            return Err(format!("gain {g} kan niet; bereik {min}..{max}"))
        }
        (_, Some(_), _) => return Err("deze camera kent geen ISO-keuze; gebruik gain=".into()),
        (GainMode::None, _, Some(_)) => {
            return Err("de versterking van deze camera is niet in te stellen".into())
        }
        _ => None,
    };
    let info = CaptureInfo::from_snapshot(&snap).with_settings(r.s);
    let e = Exposure {
        seconds: seconds.clamp(
            caps.exposure_min_s,
            caps.exposure_max_s.max(caps.exposure_min_s),
        ),
        light: !dark,
        bin: bin.clamp(1, caps.max_bin.max(1)),
        gain,
        offset: None,
        subframe: None,
    };
    println!(
        "Belichten: {} s{}{}…",
        e.seconds,
        if dark { " (dark)" } else { "" },
        info_gain(&caps.gain, gain)
    );
    let f = r
        .hub
        .expose_and_wait(e, &CancelToken::new())
        .map_err(|e| e.to_string())?;
    let path = match out {
        Some(p) if p.is_dir() => capture::save(&f, &info, &p)?,
        Some(p) => {
            if p.exists() {
                return Err(format!(
                    "{} bestaat al; Nightgazer overschrijft geen opnames",
                    p.display()
                ));
            }
            capture::write(&p, &f, &info)?;
            p
        }
        None => {
            let dir = r.s.data["apparatuur"]["opslaan_map"]
                .as_str()
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| nachtwacht_core::settings::data_dir().join("opnames"));
            capture::save(&f, &info, &dir)?
        }
    };
    println!("Bewaard: {}", path.display());
    let st = capture::stats(&f, caps.max_adu);
    println!(
        "{} × {} px · min {} · mediaan {} · max {} · gemiddeld {:.1} ADU · verzadigd {:.3}%",
        f.width, f.height, st.min, st.median, st.max, st.mean, st.saturated_pct
    );
    let scale = capture::arcsec_per_px(&f, info.focal_length_mm);
    let arc = |px: f64| {
        scale
            .map(|s| format!(" ({:.1}″)", px * s))
            .unwrap_or_default()
    };
    match (st.fwhm_px, st.hfr_px) {
        (Some(fw), Some(h)) => println!(
            "{} sterren · FWHM {fw:.2} px{} · HFR {h:.2} px{}",
            st.stars,
            arc(fw),
            arc(h)
        ),
        _ => println!("{} sterren", st.stars),
    }
    Ok(())
}

fn info_gain(mode: &GainMode, g: Option<i32>) -> String {
    match (mode, g) {
        (GainMode::List(l), Some(i)) => l
            .get(i as usize)
            .map(|n| format!(", {n}"))
            .unwrap_or_default(),
        (_, Some(g)) => format!(", gain {g}"),
        _ => String::new(),
    }
}

fn focus(r: &Rig, pos: &[&str]) -> Result<(), String> {
    let usage = "gebruik: nachtwacht focus STAND | +N | -N";
    let arg = *pos.first().ok_or(usage)?;
    let n: i32 = arg.parse().map_err(|_| usage)?;
    r.open(DeviceKind::Focuser)?;
    let cur = r
        .hub
        .snapshot()
        .focuser
        .and_then(|f| f.status)
        .map(|s| s.position)
        .ok_or("geen stand van de focuser")?;
    let to = if arg.starts_with('+') || arg.starts_with('-') {
        cur + n
    } else {
        n
    };
    println!("Focuser van {cur} naar {to}…");
    r.hub
        .focus_move_and_wait(to, Duration::from_secs(300), &CancelToken::new())
        .map_err(|e| e.to_string())?;
    let now = r
        .hub
        .snapshot()
        .focuser
        .and_then(|f| f.status)
        .map(|s| s.position)
        .unwrap_or(to);
    println!("Focuser staat op {now}.");
    Ok(())
}

fn filter(r: &Rig, pos: &[&str]) -> Result<(), String> {
    let usage = "gebruik: nachtwacht filter NAAM | NUMMER";
    let want = pos.join(" ");
    if want.trim().is_empty() {
        return Err(usage.into());
    }
    r.open(DeviceKind::FilterWheel)?;
    let names = r
        .hub
        .snapshot()
        .filter_wheel
        .and_then(|f| f.status)
        .map(|s| s.names)
        .unwrap_or_default();
    let idx = names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(want.trim()))
        .or_else(|| {
            want.trim()
                .parse::<usize>()
                .ok()
                .filter(|i| (1..=names.len()).contains(i))
                .map(|i| i - 1)
        })
        .ok_or_else(|| format!("filter {want} bestaat niet; kies uit: {}", names.join(", ")))?;
    println!("Filter {} kiezen…", names[idx]);
    r.hub
        .set_filter_and_wait(idx, Duration::from_secs(60), &CancelToken::new())
        .map_err(|e| e.to_string())?;
    println!("Filter {} staat ervoor.", names[idx]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_from_names_or_coordinates() {
        let (n, ra, _) = target(&["M42"]).unwrap();
        assert_eq!(n, "M42");
        assert!((ra - 5.588).abs() < 0.01);
        let (n, ra, dec) = target(&["05:35:17", "-05:23:28"]).unwrap();
        assert!(n.is_empty());
        assert!((ra - 5.588).abs() < 0.001 && (dec + 5.391).abs() < 0.001);
        assert!(target(&[]).is_err());
    }

    #[test]
    fn ioptron_demo_port_works_from_the_command_line() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(dir.path().join("settings.json"));
        s.data["apparatuur"] = serde_json::json!({
            "montering": {"driver": "ioptron", "poort": "nep"},
            "min_hoogte": -90.0,
            "horizon_gebruiken": false
        });
        let r = Rig::new(&s, false);
        r.open(DeviceKind::Mount).unwrap();
        let snap = r.hub.snapshot();
        let info = snap.state(DeviceKind::Mount).unwrap().info.clone().unwrap();
        assert!(info.name.contains("CEM25"), "{}", info.name);
        assert!(
            info.description.contains("firmware"),
            "{}",
            info.description
        );
        assert!(snap.mount.unwrap().status.unwrap().pier_side_estimated);
        assert!(ascom_drivers().is_ok());
        assert!(ports().is_ok());
    }

    #[test]
    fn simulator_exposure_saves_a_fits() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("t.fits");
        let s = Settings::load(dir.path().join("settings.json"));
        let r = Rig::new(&s, true);
        let arg = format!("uit={}", out.display());
        expose(&r, &["0.01", "iso=800", "bin=4", arg.as_str()]).unwrap();
        let m = nachtwacht_imaging::session::read_meta(&out).unwrap();
        assert_eq!(m.iso, Some(800));
        assert!(
            expose(&r, &["0.01", arg.as_str()]).is_err(),
            "nooit overschrijven"
        );
        assert!(expose(&r, &["0.01", "iso=123"]).is_err());
    }
}
