//! Overgang van `nachtwacht.exe` naar `Nightgazer.exe` in een bestaande installatie.
//!
//! Tot en met 0.32 heette het programma `nachtwacht.exe`. Een installatie van toen krijgt de
//! nieuwe versie binnen via de updater: de oude `nachtwacht.exe` in de installatiemap start dan
//! `<datamap>/rust/versions/<versie>/nachtwacht.exe`, en dat is in nieuwe pakketten een klein
//! doorstartprogramma dat `Nightgazer.exe` ernaast start.
//!
//! Zodra die nieuwe versie goed is opgestart, zet [`after_boot`] de installatiemap om:
//!
//! 1. `Nightgazer.exe` komt in de installatiemap (een kopie van het draaiende programma);
//! 2. de oude, volledige `nachtwacht.exe` wordt vervangen door het doorstartprogramma, zodat
//!    alles wat die naam nog gebruikt (een vastgezette taakbalkknop, een eigen snelkoppeling)
//!    gewoon Nightgazer start;
//! 3. snelkoppelingen in het Start-menu, op het bureaublad, in de taakbalk en bij Opstarten
//!    die naar `nachtwacht.exe` wezen, wijzen voortaan naar `Nightgazer.exe`, en het icoon bij
//!    Windows-instellingen > Apps ook.
//!
//! Alles is herhaalbaar: lukt een stap niet (bestand nog in gebruik), dan volgt hij bij een
//! volgende start. Een nieuwe installatiewizard doet hetzelfde in één keer.

use crate::{exe_name, launcher_exe, legacy_exe_name, Store};
use std::io;
use std::path::{Path, PathBuf};

/// Het doorstartprogramma is klein; het echte programma is vele megabytes. Zo is te zien of
/// `nachtwacht.exe` in de installatiemap al vervangen is.
pub const SHIM_MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Wat [`migrate_dir`] gedaan heeft.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    /// `Nightgazer.exe` in de installatiemap gezet.
    pub copied: bool,
    /// De oude `nachtwacht.exe` vervangen door het doorstartprogramma.
    pub shimmed: bool,
    /// Iets kon nog niet (bestand in gebruik); volgende start opnieuw.
    pub pending: bool,
}

fn size(p: &Path) -> Option<u64> {
    std::fs::metadata(p)
        .ok()
        .filter(|m| m.is_file())
        .map(|m| m.len())
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Zet installatiemap `dir` om naar de nieuwe naam. `this_exe` is het draaiende programma
/// (nieuwe naam) en `shim` het doorstartprogramma dat erbij hoort, als dat er is.
pub fn migrate_dir(dir: &Path, this_exe: &Path, shim: Option<&Path>) -> io::Result<Report> {
    let mut r = Report::default();
    let new = dir.join(exe_name());
    let old = dir.join(legacy_exe_name());
    let parked = with_suffix(&old, ".oud");
    // restje van een eerdere keer
    if parked.exists() && std::fs::remove_file(&parked).is_err() {
        r.pending = true;
    }

    if !new.is_file() {
        let tmp = with_suffix(&new, ".nieuw");
        std::fs::copy(this_exe, &tmp)?;
        std::fs::rename(&tmp, &new)?;
        r.copied = true;
    }

    let shim = shim.filter(|s| size(s).is_some_and(|n| n <= SHIM_MAX_BYTES));
    if let (Some(shim), Some(n)) = (shim, size(&old)) {
        if n > SHIM_MAX_BYTES {
            // Een draaiend programma kan op Windows wel hernoemd worden, niet overschreven.
            if parked.exists() || std::fs::rename(&old, &parked).is_err() {
                r.pending = true;
                return Ok(r);
            }
            if let Err(e) = std::fs::copy(shim, &old) {
                // terugzetten, zodat de oude naam blijft werken
                let _ = std::fs::rename(&parked, &old);
                return Err(e);
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755));
            }
            r.shimmed = true;
            if std::fs::remove_file(&parked).is_err() {
                r.pending = true;
            }
        }
    }
    Ok(r)
}

/// Is `dir` een installatie van de wizard (Inno Setup)?
fn is_installed(dir: &Path) -> bool {
    dir.join("unins000.exe").is_file()
}

/// Na een goede start aanroepen (in een eigen draad). Doet alleen iets op Windows, in een map
/// die de installatiewizard heeft gemaakt.
pub fn after_boot() {
    if !cfg!(windows) {
        return;
    }
    let Ok(this) = std::env::current_exe() else {
        return;
    };
    let launcher = launcher_exe();
    let Some(dir) = launcher.parent().map(Path::to_path_buf) else {
        return;
    };
    if !is_installed(&dir) {
        return;
    }
    let shim = this.parent().map(|d| d.join(legacy_exe_name()));
    // Alleen kopiëren als dit programma een update is (anders staat het al in de map).
    let from_update = Store::default_store().contains(&this) || !dir.join(exe_name()).is_file();
    if !from_update && size(&dir.join(legacy_exe_name())).is_none_or(|n| n <= SHIM_MAX_BYTES) {
        return;
    }
    match migrate_dir(&dir, &this, shim.as_deref()) {
        Ok(r) => {
            if r.copied || r.shimmed {
                let log = fix_shortcuts(&dir.join(legacy_exe_name()), &dir.join(exe_name()));
                eprintln!("overgang naar {}: {r:?}\n{log}", exe_name());
            }
        }
        Err(e) => eprintln!("overgang naar {} mislukt: {e}", exe_name()),
    }
}

/// Snelkoppelingen en het icoon in Windows-instellingen > Apps naar de nieuwe naam laten wijzen.
/// Gaat via PowerShell (WScript.Shell); mislukt dat, dan werkt de oude naam via het
/// doorstartprogramma nog steeds.
/// Geeft de uitvoer van PowerShell terug (voor de test en het logboek).
pub fn fix_shortcuts(old: &Path, new: &Path) -> String {
    const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$old = $env:NG_OLD; $old2 = $env:NG_OLD_LONG; $new = $env:NG_NEW
$sh = New-Object -ComObject WScript.Shell
$dirs = @([Environment]::GetFolderPath('Programs'), [Environment]::GetFolderPath('Desktop'),
          [Environment]::GetFolderPath('Startup'),
          (Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar'))
foreach ($d in $dirs) {
  if (-not $d -or -not (Test-Path $d)) { continue }
  Get-ChildItem -LiteralPath $d -Filter *.lnk -Recurse | ForEach-Object {
    $l = $sh.CreateShortcut($_.FullName)
    if ($l.TargetPath -ieq $old -or $l.TargetPath -ieq $old2) {
      $l.TargetPath = $new
      if ($l.IconLocation -like "$old*" -or $l.IconLocation -like "$old2*") { $l.IconLocation = "$new,0" }
      $l.Save()
      "omgezet: $($_.FullName)"
    }
  }
}
$k = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{FBAE76EC-E57D-41FC-80F0-5821F82C9C9C}_is1'
if (Test-Path $k) {
  $v = (Get-ItemProperty -LiteralPath $k).DisplayIcon
  if ($v -and ($v -ieq $old -or $v -ieq $old2)) { Set-ItemProperty -LiteralPath $k -Name DisplayIcon -Value $new }
}
foreach ($e in $Error) { "fout: $e" }
"#;
    // Als -EncodedCommand (UTF-16LE, base64): aanhalingstekens en regeleinden in een gewoon
    // -Command-argument komen niet heel aan bij PowerShell 5.1.
    let mut c = std::process::Command::new("powershell");
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-EncodedCommand",
        &encode_command(SCRIPT),
    ])
    .env("NG_OLD", old)
    .env("NG_OLD_LONG", long_path(old))
    .env("NG_NEW", long_path(new))
    .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // geen consolevenster
    }
    match c.output() {
        Ok(o) => {
            String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)
        }
        Err(e) => format!("powershell start niet: {e}"),
    }
}

/// Volledig pad zonder korte 8.3-namen (`RUNNER~1`) en zonder `\\?\`-voorvoegsel, zodat het
/// te vergelijken is met het doel van een snelkoppeling.
fn long_path(p: &Path) -> PathBuf {
    match std::fs::canonicalize(p) {
        Ok(c) => {
            let s = c.to_string_lossy();
            PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
        }
        Err(_) => p.to_path_buf(),
    }
}

/// Script voor `powershell -EncodedCommand`: UTF-16LE, daarna base64.
fn encode_command(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for ch in bytes.chunks(3) {
        let n = (u32::from(ch[0]) << 16)
            | (u32::from(*ch.get(1).unwrap_or(&0)) << 8)
            | u32::from(*ch.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= ch.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, n: usize) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![7u8; n]).unwrap();
    }

    #[test]
    fn migrates_old_install_once() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Programs/Nightgazer");
        let upd = t.path().join("versions/0.33.0");
        let big = SHIM_MAX_BYTES as usize + 10;
        write(&dir.join(legacy_exe_name()), big); // oude, volledige nachtwacht.exe
        write(&upd.join(exe_name()), big + 5); // nieuwe versie
        write(&upd.join(legacy_exe_name()), 1000); // doorstarter

        let r = migrate_dir(
            &dir,
            &upd.join(exe_name()),
            Some(&upd.join(legacy_exe_name())),
        )
        .unwrap();
        assert_eq!(
            r,
            Report {
                copied: true,
                shimmed: true,
                pending: false
            }
        );
        assert_eq!(size(&dir.join(exe_name())), Some(big as u64 + 5));
        assert_eq!(size(&dir.join(legacy_exe_name())), Some(1000));
        assert!(!with_suffix(&dir.join(legacy_exe_name()), ".oud").exists());

        // tweede keer: niets meer te doen
        let r = migrate_dir(
            &dir,
            &upd.join(exe_name()),
            Some(&upd.join(legacy_exe_name())),
        )
        .unwrap();
        assert_eq!(r, Report::default());
    }

    #[test]
    fn without_shim_keeps_old_program() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("app");
        let big = SHIM_MAX_BYTES as usize + 10;
        write(&dir.join(legacy_exe_name()), big);
        write(&t.path().join("new"), big);
        // een "doorstarter" die te groot is, telt niet
        write(&t.path().join("fake-shim"), big);
        let r = migrate_dir(
            &dir,
            &t.path().join("new"),
            Some(&t.path().join("fake-shim")),
        )
        .unwrap();
        assert!(r.copied && !r.shimmed);
        assert_eq!(size(&dir.join(legacy_exe_name())), Some(big as u64));
    }

    /// Echte snelkoppeling via WScript.Shell (alleen op Windows, in CI).
    #[cfg(windows)]
    #[test]
    fn shortcut_is_repointed() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("nachtwacht.exe");
        let new = t.path().join("Nightgazer.exe");
        write(&old, 10);
        write(&new, 10);
        let desktop = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "[Environment]::GetFolderPath('Desktop')",
            ])
            .output()
            .unwrap();
        let desktop = PathBuf::from(String::from_utf8_lossy(&desktop.stdout).trim());
        std::fs::create_dir_all(&desktop).unwrap();
        let lnk = desktop.join("nightgazer-overgang-test.lnk");
        let run = |script: &str| {
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", script])
                .env("NG_LNK", &lnk)
                .env("NG_T", &old)
                .output()
                .unwrap()
        };
        run("$l=(New-Object -ComObject WScript.Shell).CreateShortcut($env:NG_LNK); $l.TargetPath=$env:NG_T; $l.Save()");
        let log = fix_shortcuts(&old, &new);
        let out =
            run("(New-Object -ComObject WScript.Shell).CreateShortcut($env:NG_LNK).TargetPath");
        let _ = std::fs::remove_file(&lnk);
        let target = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(
            long_path(Path::new(&target))
                .to_string_lossy()
                .eq_ignore_ascii_case(&long_path(&new).to_string_lossy()),
            "{target}\nsnelkoppeling {}\nuitvoer: {log}",
            lnk.display()
        );
    }

    #[test]
    fn encoded_command_is_utf16le_base64() {
        // "ab" = 61 00 62 00; "a" = 61 00
        assert_eq!(encode_command("ab"), "YQBiAA==");
        assert_eq!(encode_command("a"), "YQA=");
        assert_eq!(encode_command("abc"), "YQBiAGMA");
    }

    #[test]
    fn cleans_up_parked_leftover() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("app");
        write(&dir.join(exe_name()), 10);
        write(&with_suffix(&dir.join(legacy_exe_name()), ".oud"), 10);
        let r = migrate_dir(&dir, &dir.join(exe_name()), None).unwrap();
        assert_eq!(r, Report::default());
        assert!(!with_suffix(&dir.join(legacy_exe_name()), ".oud").exists());
    }
}
