//! Doorstarter onder de oude naam `nachtwacht(.exe)`. Het programma heet sinds 0.33.0
//! `Nightgazer.exe` (Linux: `nightgazer`); dit kleine programma start dat ernaast, met dezelfde
//! argumenten en omgeving, en stopt dan. Zo blijven oudere versies van de updater (die in een
//! update naar `nachtwacht.exe` zoeken), oude snelkoppelingen en vastgezette taakbalkknoppen
//! werken.
#![windows_subsystem = "windows"]

fn main() {
    let target = if cfg!(windows) {
        "Nightgazer.exe"
    } else {
        "nightgazer"
    };
    let Some(exe) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(target)))
    else {
        std::process::exit(1);
    };
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    match std::process::Command::new(&exe).args(args).spawn() {
        Ok(_) => {}
        Err(e) => {
            eprintln!("{} start niet: {e}", exe.display());
            std::process::exit(1);
        }
    }
}
