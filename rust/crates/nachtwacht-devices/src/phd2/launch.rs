//! PHD2 starten als hij nog niet draait. Klein en voorzichtig: we zoeken het programma op de
//! gewone plekken (of het pad uit de instellingen), starten het los van Nightgazer en houden
//! het daarna niet vast. Nightgazer sluit of stopt PHD2 nooit, ook niet een PHD2 die het zelf
//! gestart heeft.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use nachtwacht_i18n::tr;

use crate::{DeviceError, Result};

/// Luistert er iets op dit adres (dan draait PHD2 met de server aan, of iets anders).
pub fn is_listening(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(addrs) = (host, port).to_socket_addrs() else {
        return false;
    };
    addrs
        .into_iter()
        .any(|a| TcpStream::connect_timeout(&a, timeout).is_ok())
}

/// Plekken waar PHD2 gewoonlijk staat, in volgorde.
pub fn candidate_paths() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles(x86)", "ProgramFiles", "ProgramW6432"] {
            if let Some(d) = std::env::var_os(var) {
                v.push(PathBuf::from(d).join("PHDGuiding2").join("phd2.exe"));
            }
        }
        v.push(PathBuf::from(
            r"C:\Program Files (x86)\PHDGuiding2\phd2.exe",
        ));
        v.push(PathBuf::from(r"C:\Program Files\PHDGuiding2\phd2.exe"));
    } else if cfg!(target_os = "macos") {
        v.push(PathBuf::from("/Applications/PHD2.app/Contents/MacOS/PHD2"));
    } else {
        if let Some(path) = std::env::var_os("PATH") {
            for d in std::env::split_paths(&path) {
                v.push(d.join("phd2"));
            }
        }
        v.push(PathBuf::from("/usr/bin/phd2"));
        v.push(PathBuf::from("/usr/local/bin/phd2"));
    }
    v.dedup();
    v
}

/// Het programma: het eigen pad als dat bestaat, anders de eerste gewone plek die bestaat.
pub fn find_phd2(custom: &str) -> Option<PathBuf> {
    let custom = custom.trim().trim_matches('"');
    if !custom.is_empty() {
        let p = Path::new(custom);
        return p.is_file().then(|| p.to_path_buf());
    }
    candidate_paths().into_iter().find(|p| p.is_file())
}

/// Start PHD2 (instantie `instance`, `-i n` vanaf 2) en keer direct terug. PHD2 draait los
/// verder; de client verbindt vanzelf zodra de server luistert.
pub fn start_phd2(path: &Path, instance: u32) -> Result<()> {
    let mut cmd = std::process::Command::new(path);
    if instance > 1 {
        cmd.arg("-i").arg(instance.to_string());
    }
    if let Some(dir) = path.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    match cmd.spawn() {
        // het kind niet vasthouden: PHD2 is van de gebruiker
        Ok(child) => {
            drop(child);
            Ok(())
        }
        Err(e) => Err(DeviceError::Io(tr!(
            "PHD2 starten mislukt ({p}): {e}",
            p = path.display(),
            e = e
        ))),
    }
}

/// Wat [`ensure_running`] deed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchOutcome {
    /// Er luisterde al iets op de poort.
    AlreadyRunning,
    /// Gestart vanaf dit pad.
    Started(PathBuf),
}

/// Start PHD2 alleen als er op `host:port` niets luistert en het adres deze computer is.
pub fn ensure_running(host: &str, port: u16, custom_path: &str) -> Result<LaunchOutcome> {
    if is_listening(host, port, Duration::from_millis(700)) {
        return Ok(LaunchOutcome::AlreadyRunning);
    }
    if !is_local(host) {
        return Err(DeviceError::Invalid(tr!(
            "PHD2 kan alleen op deze computer gestart worden, niet op {h}",
            h = host
        )));
    }
    let Some(path) = find_phd2(custom_path) else {
        return Err(DeviceError::NotSupported(
            if custom_path.trim().is_empty() {
                tr!("PHD2 niet gevonden. Installeer PHD2 of vul het pad naar phd2 in bij de instellingen.")
                .to_string()
            } else {
                tr!("PHD2 niet gevonden op {p}", p = custom_path.trim())
            },
        ));
    };
    let inst = super::protocol::instance_for_port(port).unwrap_or(1);
    start_phd2(&path, inst)?;
    Ok(LaunchOutcome::Started(path))
}

/// Is dit adres deze computer.
pub fn is_local(host: &str) -> bool {
    let h = host.trim();
    h.is_empty()
        || h.eq_ignore_ascii_case("localhost")
        || h.starts_with("127.")
        || h == "::1"
        || h == "0.0.0.0"
}
