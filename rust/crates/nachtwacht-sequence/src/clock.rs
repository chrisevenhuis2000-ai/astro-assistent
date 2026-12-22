//! De klok van de sequencer, de vrije schijfruimte en de haakjes voor de eindacties.
//!
//! De engine wacht nooit met een losse `sleep`: elk wachten loopt via [`NightClock::tick`].
//! Met de echte klok is dat een korte slaap; met de simulator ([`SimNightClock`]) springt de
//! gesimuleerde wereld vooruit, zodat een hele nacht in seconden voorbij is (proefdraaien en
//! tests) terwijl alle logica hetzelfde blijft.

use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Utc};
use nachtwacht_devices::sim::World;

/// Tijd en wachten voor de engine.
pub trait NightClock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
    /// Wacht even: hoogstens `max_s` seconden nachttijd. Een gesimuleerde klok mag die tijd
    /// overslaan; de echte klok slaapt (hoogstens een kwart seconde per keer).
    fn tick(&self, max_s: f64);
    /// Gesimuleerd (proefdraaien)?
    fn simulated(&self) -> bool {
        false
    }
}

/// De systeemklok.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl NightClock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        nachtwacht_core::clock::now()
    }

    fn tick(&self, max_s: f64) {
        // in de oefenmodus loopt de klok van de app sneller: even vaak kijken, in nachttijd
        let s = (max_s / nachtwacht_core::clock::rate()).clamp(0.005, 0.25);
        std::thread::sleep(Duration::from_secs_f64(s));
    }
}

/// De klok van een gesimuleerde wereld. Bij wachten springt de wereld `jump_s` seconden
/// (hoogstens tot het eind van het wachten) en slaapt de thread `pause`, zodat de werkthreads
/// van de hub bij kunnen blijven.
#[derive(Debug, Clone)]
pub struct SimNightClock {
    pub world: World,
    pub jump_s: f64,
    pub pause: Duration,
    /// De temperatuur verandert zoveel graden per uur (afkoelen: negatief), vanaf het begin
    /// van de klok: de focus verschuift mee (autofocus en temperatuurcorrectie proberen).
    pub temp_drift_c_per_h: f64,
    /// Begin van de klok en de temperatuur toen.
    pub temp_start: (DateTime<Utc>, f64),
}

impl SimNightClock {
    pub fn new(world: World) -> Self {
        let start = (world.now(), world.config().temperature_c);
        Self {
            world,
            jump_s: 20.0,
            pause: Duration::from_millis(2),
            temp_drift_c_per_h: 0.0,
            temp_start: start,
        }
    }
}

impl NightClock for SimNightClock {
    fn now(&self) -> DateTime<Utc> {
        self.world.now()
    }

    fn tick(&self, max_s: f64) {
        std::thread::sleep(self.pause);
        let j = self.jump_s.min(max_s);
        if j > 0.0 {
            self.world.advance(j);
        }
        if self.temp_drift_c_per_h != 0.0 {
            let h = (self.world.now() - self.temp_start.0).num_milliseconds() as f64 / 3.6e6;
            self.world
                .set_temperature(self.temp_start.1 + self.temp_drift_c_per_h * h);
        }
    }

    fn simulated(&self) -> bool {
        true
    }
}

/// Vrije ruimte (bytes) op de schijf waar `path` staat (of het dichtstbijzijnde bestaande
/// pad erboven). `None` als het niet te bepalen is.
pub fn free_bytes(path: &Path) -> Option<u64> {
    let mut p = path.to_path_buf();
    while !p.exists() {
        p = p.parent()?.to_path_buf();
    }
    free_bytes_at(&p)
}

#[cfg(unix)]
fn free_bytes_at(p: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is een geldige C-tekst, `st` een geldige uitvoerstructuur.
    let r = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    if r != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

#[cfg(windows)]
fn free_bytes_at(p: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = p.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut avail: u64 = 0;
    // SAFETY: `wide` eindigt op 0; de uitvoer is een geldige u64, de rest mag null zijn.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(avail)
}

#[cfg(not(any(unix, windows)))]
fn free_bytes_at(_p: &Path) -> Option<u64> {
    None
}
