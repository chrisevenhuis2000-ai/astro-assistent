//! Updates voor Nightgazer (de Rust-app), via GitHub Releases.
//!
//! Zelfde opzet als de Python-app, maar met een programma in plaats van een codepakket:
//!
//! 1. Elke release heeft per platform `nachtwacht-rs-<versie>-<platform>.zip` met het
//!    programma erin, plus `<zelfde naam>.sha256`. Het programma heet `Nightgazer.exe`
//!    (Linux: `nightgazer`). Tot en met 0.32 heette het `nachtwacht.exe`; oudere versies zoeken
//!    nog die naam in het pakket, dus daar zit ook een klein doorstartprogramma onder die naam
//!    in (zie [`migrate`]). De naam van het pakket blijft om dezelfde reden `nachtwacht-rs-`.
//! 2. Een update wordt gedownload, gecontroleerd en uitgepakt in
//!    `<datamap>/rust/versions/<versie>/`. Het geïnstalleerde programma wordt niet overschreven.
//! 3. Bij de start kijkt het geïnstalleerde programma (dat dan als launcher werkt) of er een
//!    nieuwere, goede versie klaarstaat en start die. Meldt die versie zich niet binnen drie
//!    pogingen als "goed opgestart", dan valt hij terug op de vorige versie.
//!
//! Zolang de Rust-app in aanbouw is, worden zijn releases als *pre-release* gepubliceerd
//! (tag `rust-v<versie>`). De updater van de Python-app kijkt alleen naar de laatste gewone
//! release en merkt er dus niets van.

use nachtwacht_core::settings::data_dir;
use nachtwacht_core::version::{is_newer, vtuple};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const MAX_BOOT_ATTEMPTS: u32 = 3;
/// Zet het geïnstalleerde programma bij het starten van een update, zodat die niet opnieuw
/// gaat zoeken naar een nog nieuwere versie (en er geen lus ontstaat).
pub const ENV_LAUNCHED: &str = "NACHTWACHT_LAUNCHED_BY";
/// Pad van het geïnstalleerde programma (de "starter") dat een update heeft gestart. Bij
/// herstarten na een update wordt dat programma opnieuw gestart, zodat het de nieuwste versie
/// kiest.
pub const ENV_LAUNCHER: &str = "NACHTWACHT_LAUNCHER";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("Geen verbinding met GitHub ({0})")]
    Net(String),
    #[error("{0}")]
    Bad(String),
    #[error("Bestandsfout: {0}")]
    Io(#[from] std::io::Error),
}

pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows-x64"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux-x64"
    }
}

/// Bestandsnaam van het programma.
pub fn exe_name() -> &'static str {
    if cfg!(windows) {
        "Nightgazer.exe"
    } else {
        "nightgazer"
    }
}

/// Oude bestandsnaam (tot en met 0.32). Staat nog als doorstarter naast [`exe_name`], zodat
/// oudere versies, snelkoppelingen en taken die deze naam gebruiken blijven werken.
pub fn legacy_exe_name() -> &'static str {
    if cfg!(windows) {
        "nachtwacht.exe"
    } else {
        "nachtwacht"
    }
}

/// Bestandsnaam van de opdrachtregel.
pub fn cli_exe_name() -> &'static str {
    if cfg!(windows) {
        "nightgazer-cli.exe"
    } else {
        "nightgazer-cli"
    }
}

/// Oude naam van de opdrachtregel (tot en met 0.34), nu een doorstarter.
pub fn legacy_cli_exe_name() -> &'static str {
    if cfg!(windows) {
        "nachtwacht-cli.exe"
    } else {
        "nachtwacht-cli"
    }
}

pub mod migrate;

#[derive(Debug, Clone, PartialEq)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: String,
    pub zip_url: String,
    pub sha_url: Option<String>,
    pub page_url: String,
    pub size: u64,
    pub prerelease: bool,
}

/// Kies de nieuwste release met een pakket voor dit platform uit de lijst van de
/// GitHub-API (`/repos/{repo}/releases`).
pub fn select_release(releases: &serde_json::Value, platform: &str) -> Option<ReleaseInfo> {
    let prefix = "nachtwacht-rs-";
    let suffix = format!("-{platform}.zip");
    let mut best: Option<ReleaseInfo> = None;
    for rel in releases.as_array()? {
        if rel["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let assets = rel["assets"].as_array().cloned().unwrap_or_default();
        for a in &assets {
            let name = a["name"].as_str().unwrap_or("");
            let Some(version) = name
                .strip_prefix(prefix)
                .and_then(|r| r.strip_suffix(&suffix))
            else {
                continue;
            };
            let sha_name = format!("{name}.sha256");
            let sha_url = assets
                .iter()
                .find(|b| b["name"].as_str() == Some(sha_name.as_str()))
                .and_then(|b| b["browser_download_url"].as_str())
                .map(String::from);
            let info = ReleaseInfo {
                version: version.to_string(),
                notes: rel["body"].as_str().unwrap_or("").to_string(),
                zip_url: a["browser_download_url"].as_str().unwrap_or("").to_string(),
                sha_url,
                page_url: rel["html_url"].as_str().unwrap_or("").to_string(),
                size: a["size"].as_u64().unwrap_or(0),
                prerelease: rel["prerelease"].as_bool().unwrap_or(false),
            };
            if best
                .as_ref()
                .is_none_or(|b| vtuple(&info.version) > vtuple(&b.version))
            {
                best = Some(info);
            }
        }
    }
    best
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent(concat!("Nightgazer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Nieuwste release ophalen. `None` als er (nog) geen Rust-release voor dit platform is.
pub fn check(repo: &str) -> Result<Option<ReleaseInfo>, UpdateError> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page=30");
    let mut resp = agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => UpdateError::Bad(format!(
                "Geen releases gevonden voor {repo} (bestaat de repo en is hij publiek?)"
            )),
            ureq::Error::StatusCode(c) => UpdateError::Bad(format!("GitHub gaf fout {c}")),
            e => UpdateError::Net(e.to_string()),
        })?;
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| UpdateError::Net(e.to_string()))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| UpdateError::Bad(format!("Onverwacht antwoord van GitHub ({e})")))?;
    Ok(select_release(&json, platform()))
}

pub fn is_update(info: &ReleaseInfo, current: &str) -> bool {
    is_newer(&info.version, current)
}

fn get_bytes(url: &str, progress: &mut dyn FnMut(u64, u64)) -> Result<Vec<u8>, UpdateError> {
    let resp = agent()
        .get(url)
        .call()
        .map_err(|e| UpdateError::Net(e.to_string()))?;
    let total = resp
        .headers()
        .get("Content-Length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut reader = resp
        .into_body()
        .into_with_config()
        .limit(500 * 1024 * 1024)
        .reader();
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| UpdateError::Net(e.to_string()))?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        progress(out.len() as u64, total);
    }
    Ok(out)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Download en installeer; geeft de geïnstalleerde versie terug.
pub fn download_and_install(
    info: &ReleaseInfo,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, UpdateError> {
    let sha_url = info.sha_url.as_deref().ok_or_else(|| {
        UpdateError::Bad(
            "Release heeft geen .sha256-bestand; update niet veilig te controleren".into(),
        )
    })?;
    let bytes = get_bytes(&info.zip_url, progress)?;
    let sha = String::from_utf8_lossy(&get_bytes(sha_url, &mut |_, _| {})?).to_string();
    let store = Store::new(data_dir().join("rust"));
    store.install(&bytes, &sha, &info.version)?;
    Ok(info.version.clone())
}

// --- Geïnstalleerde versies -------------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Boot {
    pub version: String,
    pub ok: bool,
    pub attempts: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub current: Option<String>,
    pub previous: Option<String>,
    pub boot: Option<Boot>,
    #[serde(default)]
    pub bad: Vec<String>,
}

/// De map met updates (`<datamap>/rust`).
#[derive(Debug, Clone)]
pub struct Store {
    pub root: PathBuf,
}

/// Wat het geïnstalleerde programma bij de start moet doen.
#[derive(Debug, Clone, PartialEq)]
pub enum Launch {
    /// Zelf draaien (geen nieuwere goede update).
    Here,
    /// Deze update starten.
    Update { exe: PathBuf, version: String },
}

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn default_store() -> Self {
        Self::new(data_dir().join("rust"))
    }

    fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }

    /// Het programma van een gedownloade versie. Versies van vóór de naamswijziging hebben
    /// alleen de oude naam.
    pub fn exe_of(&self, version: &str) -> PathBuf {
        let dir = self.versions().join(version);
        let new = dir.join(exe_name());
        let old = dir.join(legacy_exe_name());
        if !new.is_file() && old.is_file() {
            old
        } else {
            new
        }
    }

    /// De opdrachtregel van een gedownloade versie (nieuwe naam, anders de oude).
    pub fn cli_of(&self, version: &str) -> Option<PathBuf> {
        let dir = self.versions().join(version);
        [cli_exe_name(), legacy_cli_exe_name()]
            .into_iter()
            .map(|n| dir.join(n))
            .find(|p| p.is_file())
    }

    /// Nieuwere, niet afgekeurde update met een opdrachtregel, als die er is. Telt geen
    /// startpogingen (dat doet alleen het venster).
    pub fn newer_cli(&self, own_version: &str) -> Option<PathBuf> {
        let st = self.load();
        let cur = st.current?;
        if st.bad.contains(&cur) || !is_newer(&cur, own_version) {
            return None;
        }
        self.cli_of(&cur)
    }

    /// Ligt `exe` in de map met gedownloade versies (draait dit programma als update)?
    pub fn contains(&self, exe: &Path) -> bool {
        exe.starts_with(self.versions())
    }

    pub fn load(&self) -> State {
        std::fs::read_to_string(self.root.join("state.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, s: &State) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        let tmp = self.root.join("state.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
        std::fs::rename(tmp, self.root.join("state.json"))
    }

    /// Controleer en pak een pakket uit, en zet het klaar voor de volgende start.
    pub fn install(
        &self,
        zip_bytes: &[u8],
        sha_text: &str,
        expected_version: &str,
    ) -> Result<(), UpdateError> {
        let expected = sha_text
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_lowercase();
        if sha256_hex(zip_bytes) != expected {
            return Err(UpdateError::Bad(
                "Controlegetal klopt niet: download beschadigd. Probeer het opnieuw.".into(),
            ));
        }
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
            .map_err(|e| UpdateError::Bad(format!("Update is geen geldig zip-bestand ({e})")))?;
        let tmp = self.versions().join(format!("{expected_version}.tmp"));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp)?;
        let mut found = false;
        for i in 0..zip.len() {
            let mut f = zip
                .by_index(i)
                .map_err(|e| UpdateError::Bad(e.to_string()))?;
            let Some(rel) = f.enclosed_name() else {
                return Err(UpdateError::Bad(format!(
                    "Ongeldig bestand in update: {:?}",
                    f.name()
                )));
            };
            let out = tmp.join(&rel);
            if f.is_dir() {
                std::fs::create_dir_all(&out)?;
                continue;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut data = Vec::new();
            f.read_to_end(&mut data)?;
            std::fs::write(&out, data)?;
            let is_new = rel == Path::new(exe_name());
            if is_new || rel == Path::new(legacy_exe_name()) {
                found |= is_new;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o755))?;
                }
            }
        }
        if !found {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(UpdateError::Bad(format!(
                "Update bevat geen {}",
                exe_name()
            )));
        }
        let target = self.versions().join(expected_version);
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(&tmp, &target)?;

        let mut st = self.load();
        let prev = st.current.clone();
        st.previous = if prev.as_deref() != Some(expected_version) {
            prev
        } else {
            st.previous.clone()
        };
        st.current = Some(expected_version.to_string());
        st.boot = Some(Boot {
            version: expected_version.to_string(),
            ok: false,
            attempts: 0,
        });
        st.bad.retain(|b| b != expected_version);
        self.save(&st)?;
        self.cleanup(&st);
        Ok(())
    }

    fn cleanup(&self, st: &State) {
        let keep = [st.current.as_deref(), st.previous.as_deref()];
        if let Ok(rd) = std::fs::read_dir(self.versions()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !keep.contains(&Some(name.as_str())) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    }

    /// Welke versie moet starten? `own_version` is de versie van het geïnstalleerde programma.
    pub fn choose(&self, own_version: &str) -> Launch {
        let mut st = self.load();
        let Some(cur) = st.current.clone() else {
            return Launch::Here;
        };
        if st.bad.contains(&cur) || !is_newer(&cur, own_version) {
            return Launch::Here;
        }
        let exe = self.exe_of(&cur);
        if !exe.is_file() {
            return Launch::Here;
        }
        let mut boot = st.boot.clone().unwrap_or_default();
        if boot.version == cur && !boot.ok {
            if boot.attempts >= MAX_BOOT_ATTEMPTS {
                st.bad.push(cur.clone());
                st.current = st.previous.take();
                st.boot = st.current.clone().map(|v| Boot {
                    version: v,
                    ok: true,
                    attempts: 0,
                });
                let _ = self.save(&st);
                return self.choose(own_version);
            }
            boot.attempts += 1;
            st.boot = Some(boot);
            let _ = self.save(&st);
        }
        Launch::Update { exe, version: cur }
    }

    /// Door de app aangeroepen zodra het venster goed draait.
    pub fn mark_boot_ok(&self, version: &str) {
        let mut st = self.load();
        if let Some(b) = st.boot.as_mut() {
            if b.version == version && !b.ok {
                b.ok = true;
                let _ = self.save(&st);
            }
        }
    }

    /// Terug naar de vorige versie (of naar de geïnstalleerde).
    pub fn rollback(&self) -> Option<String> {
        let mut st = self.load();
        if let Some(cur) = st.current.take() {
            st.bad.push(cur);
        }
        st.current = st.previous.take().filter(|p| self.exe_of(p).is_file());
        st.boot = st.current.clone().map(|v| Boot {
            version: v,
            ok: true,
            attempts: 0,
        });
        let _ = self.save(&st);
        st.current
    }
}

/// Bij de start aanroepen, vóór het venster opengaat. Start zo nodig de nieuwere update en
/// geeft dan `true` terug (het huidige proces moet dan stoppen).
pub fn launch_newer_if_any(own_version: &str) -> bool {
    if std::env::var_os(ENV_LAUNCHED).is_some() {
        return false;
    }
    let store = Store::default_store();
    loop {
        match store.choose(own_version) {
            Launch::Here => return false,
            Launch::Update { exe, version } => {
                let args: Vec<String> = std::env::args().skip(1).collect();
                match std::process::Command::new(&exe)
                    .args(&args)
                    .env(ENV_LAUNCHED, own_version)
                    .env(ENV_LAUNCHER, launcher_exe())
                    .spawn()
                {
                    Ok(_) => return true,
                    Err(_) => {
                        // start niet: markeren als kapot en opnieuw kiezen
                        let mut st = store.load();
                        st.bad.push(version);
                        st.current = st.previous.take();
                        let _ = store.save(&st);
                    }
                }
            }
        }
    }
}

/// Voor de opdrachtregel, bij de start: staat er een nieuwere update klaar, voer de opdracht
/// dan daarmee uit (zelfde argumenten, invoer en uitvoer) en geef de afsluitcode terug. Zo
/// draait een taak in de Taakplanner die naar de geïnstalleerde opdrachtregel wijst altijd de
/// nieuwste versie.
pub fn run_newer_cli_if_any(own_version: &str) -> Option<i32> {
    if std::env::var_os(ENV_LAUNCHED).is_some() {
        return None;
    }
    let store = Store::default_store();
    let this = std::env::current_exe().ok()?;
    if store.contains(&this) {
        return None;
    }
    let exe = store.newer_cli(own_version)?;
    let status = std::process::Command::new(&exe)
        .args(std::env::args_os().skip(1))
        .env(ENV_LAUNCHED, own_version)
        .status()
        .ok()?;
    Some(status.code().unwrap_or(1))
}

/// Het programma dat bij een herstart gestart moet worden: de starter die deze versie
/// startte, anders dit programma zelf.
pub fn launcher_exe() -> PathBuf {
    std::env::var_os(ENV_LAUNCHER)
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| std::env::current_exe().ok())
        .unwrap_or_else(|| PathBuf::from(exe_name()))
}

/// Start Nightgazer opnieuw (bijvoorbeeld na het installeren van een update). Start de
/// starter met dezelfde argumenten, zonder de markering van een eerdere start, zodat die de
/// nieuwste geïnstalleerde versie kiest. Het huidige proces moet daarna afsluiten.
pub fn restart() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::Command::new(launcher_exe())
        .args(&args)
        .env_remove(ENV_LAUNCHED)
        .env_remove(ENV_LAUNCHER)
        .spawn()
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn make_zip(with_exe: bool) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut z = zip::ZipWriter::new(&mut buf);
            let opt = zip::write::SimpleFileOptions::default();
            let name = if with_exe { exe_name() } else { "leesmij.txt" };
            z.start_file(name, opt).unwrap();
            z.write_all(b"#!/bin/sh\necho hoi\n").unwrap();
            z.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn select_picks_newest_for_platform() {
        let rel = serde_json::json!([
            {"tag_name": "v0.5.0", "prerelease": false, "draft": false, "assets": [
                {"name": "astroassist-0.5.0.zip", "browser_download_url": "x"}]},
            {"tag_name": "rust-v0.2.0", "prerelease": true, "draft": false, "html_url": "p2", "body": "nieuw", "assets": [
                {"name": "nachtwacht-rs-0.2.0-windows-x64.zip", "browser_download_url": "w2", "size": 10},
                {"name": "nachtwacht-rs-0.2.0-windows-x64.zip.sha256", "browser_download_url": "w2s"},
                {"name": "nachtwacht-rs-0.2.0-linux-x64.zip", "browser_download_url": "l2"}]},
            {"tag_name": "rust-v0.10.0", "prerelease": true, "draft": true, "assets": [
                {"name": "nachtwacht-rs-0.10.0-windows-x64.zip", "browser_download_url": "concept"}]},
            {"tag_name": "rust-v0.1.0", "prerelease": true, "draft": false, "assets": [
                {"name": "nachtwacht-rs-0.1.0-windows-x64.zip", "browser_download_url": "w1"}]}
        ]);
        let w = select_release(&rel, "windows-x64").unwrap();
        assert_eq!(
            (w.version.as_str(), w.zip_url.as_str(), w.sha_url.as_deref()),
            ("0.2.0", "w2", Some("w2s"))
        );
        assert!(w.prerelease);
        assert_eq!(select_release(&rel, "linux-x64").unwrap().sha_url, None);
        assert!(select_release(&rel, "macos").is_none());
    }

    #[test]
    fn install_choose_and_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let zip = make_zip(true);
        let sha = format!("{}  pakket.zip\n", sha256_hex(&zip));
        assert!(
            store.install(&zip, "0000", "0.2.0").is_err(),
            "fout controlegetal"
        );
        assert!(store
            .install(&make_zip(false), &sha256_hex(&make_zip(false)), "0.2.0")
            .is_err());

        store.install(&zip, &sha, "0.2.0").unwrap();
        assert_eq!(
            store.choose("0.3.0"),
            Launch::Here,
            "geïnstalleerde versie is nieuwer"
        );
        match store.choose("0.1.0") {
            Launch::Update { version, exe } => {
                assert_eq!(version, "0.2.0");
                assert!(exe.is_file());
            }
            l => panic!("{l:?}"),
        }
        store.mark_boot_ok("0.2.0");
        store.install(&zip, &sha, "0.3.0").unwrap();
        assert_eq!(store.load().previous.as_deref(), Some("0.2.0"));
        // 0.3.0 start drie keer niet goed op: terug naar 0.2.0
        for _ in 0..3 {
            assert!(
                matches!(store.choose("0.1.0"), Launch::Update { ref version, .. } if version == "0.3.0")
            );
        }
        assert!(
            matches!(store.choose("0.1.0"), Launch::Update { ref version, .. } if version == "0.2.0")
        );
        assert!(store.load().bad.contains(&"0.3.0".to_string()));
        assert_eq!(store.rollback(), None);
        assert_eq!(store.choose("0.1.0"), Launch::Here);
    }

    #[test]
    fn old_downloads_keep_working_under_old_name() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let v = dir.path().join("versions/0.32.0");
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(legacy_exe_name()), b"x").unwrap();
        assert_eq!(store.exe_of("0.32.0"), v.join(legacy_exe_name()));
        std::fs::write(v.join(exe_name()), b"x").unwrap();
        assert_eq!(store.exe_of("0.32.0"), v.join(exe_name()));
        assert!(store.contains(&v.join(exe_name())));
        assert!(!store.contains(Path::new("/elders/Nightgazer.exe")));
    }

    #[test]
    fn newer_cli_only_from_newer_good_update() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        assert_eq!(store.newer_cli("0.1.0"), None);
        let v = dir.path().join("versions/0.35.0");
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join(legacy_cli_exe_name()), b"x").unwrap();
        store
            .save(&State {
                current: Some("0.35.0".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            store.newer_cli("0.34.0"),
            Some(v.join(legacy_cli_exe_name()))
        );
        std::fs::write(v.join(cli_exe_name()), b"x").unwrap();
        assert_eq!(store.newer_cli("0.34.0"), Some(v.join(cli_exe_name())));
        assert_eq!(store.newer_cli("0.35.0"), None, "niet nieuwer");
        let mut st = store.load();
        st.bad.push("0.35.0".into());
        store.save(&st).unwrap();
        assert_eq!(store.newer_cli("0.34.0"), None, "afgekeurd");
    }

    #[test]
    fn restart_uses_existing_launcher_or_self() {
        // zonder starter (of met een pad dat niet bestaat): dit programma zelf
        std::env::remove_var(ENV_LAUNCHER);
        assert_eq!(launcher_exe(), std::env::current_exe().unwrap());
        std::env::set_var(ENV_LAUNCHER, "/bestaat/niet/nachtwacht");
        assert_eq!(launcher_exe(), std::env::current_exe().unwrap());
        let tmp = std::env::temp_dir().join("nw-starter-test");
        std::fs::write(&tmp, b"x").unwrap();
        std::env::set_var(ENV_LAUNCHER, &tmp);
        assert_eq!(launcher_exe(), tmp);
        std::env::remove_var(ENV_LAUNCHER);
        let _ = std::fs::remove_file(tmp);
    }
}
