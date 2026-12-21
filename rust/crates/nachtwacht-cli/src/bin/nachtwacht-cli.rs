//! Doorstarter onder de oude naam `nachtwacht-cli(.exe)`. De opdrachtregel heet sinds 0.35.0
//! `nightgazer-cli`; dit kleine programma voert dezelfde opdracht uit met `nightgazer-cli`
//! ernaast (zelfde argumenten, invoer en uitvoer) en geeft de afsluitcode door. Zo blijven
//! oude taken in de Taakplanner, scripts en snelkoppelingen werken.
use std::process::ExitCode;

fn main() -> ExitCode {
    let target = if cfg!(windows) {
        "nightgazer-cli.exe"
    } else {
        "nightgazer-cli"
    };
    let Some(exe) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(target)))
    else {
        return ExitCode::FAILURE;
    };
    match std::process::Command::new(&exe)
        .args(std::env::args_os().skip(1))
        .status()
    {
        Ok(s) => ExitCode::from(s.code().unwrap_or(1).clamp(0, 255) as u8),
        Err(e) => {
            eprintln!("{} start niet: {e}", exe.display());
            ExitCode::FAILURE
        }
    }
}
