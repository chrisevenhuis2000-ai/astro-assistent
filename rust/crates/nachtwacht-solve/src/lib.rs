//! Eigen plate solver van Nightgazer: uit de sterren in een opname de plek aan de hemel
//! (WCS) bepalen, zonder ASTAP, astrometry.net of internet tijdens het oplossen.
//!
//! Onderdelen:
//! - [`catalog`]: de [`StarCatalog`]-trait met de simulatorcatalogus ([`SimCatalog`]) en een
//!   lijst in het geheugen ([`MemoryCatalog`]);
//! - [`catfile`]: het eigen binaire catalogusbestand (`.ngsc`, Tycho-2-diepte, ≈ 26 MB) met
//!   een index op declinatiebanden en RA-cellen; leest alleen de cellen die nodig zijn;
//! - [`download`]: het catalogusbestand bij het eerste gebruik downloaden (hervatbaar,
//!   SHA-256, atomair op zijn plek);
//! - [`solver`]: het oplossen zelf (vierhoek-codes, hypothesen toetsen, kleinste kwadraten);
//! - [`prepare`]: van een [`Frame`](nachtwacht_devices::Frame) of beeld naar een sterlijst
//!   (Bayer-superpixels, verkleinen, ook verzadigde sterren);
//! - [`wcs`]: TAN-projectie, pixel ↔ hemel en de FITS-sleutels;
//! - [`coords`]: J2000 ↔ "van de dag" (JNow) en afstanden en richtingen aan de hemel;
//! - [`service`]: oplossen vanuit de apparatuur (hints uit montering en optiek,
//!   geschiedenis, overlay) en de bewaking rond sync;
//! - [`centre`]: centreren op een doel (richten, opname, oplossen, bijsturen) met een
//!   rapport, voor het tabblad Apparatuur, de CLI en de sequencer;
//! - [`framing`]: rekenwerk voor de kadreerhulp (veld, mozaïek, slepen, draaien);
//! - [`polar`]: pooluitlijning met plate solving (drie punten, bijstellen, geschiedenis);
//! - [`practice`]: de hemel van de oefenmodus (echte sterren en nevels voor de simulator);
//! - [`hips`]: hemelfoto's (DSS2 kleur) uit HiPS-tegels voor de kadreerhulp, met cache.
//!
//! De werkwijze en de bronnen staan in `docs/nightgazer/algoritmen.md`.
//!
//! # Voorbeeld
//!
//! ```no_run
//! use nachtwacht_solve::{
//!     download, solve_frame, Hints, PositionHint, ScaleHint, SolveOptions, StarCatalog,
//! };
//! # fn demo(frame: &nachtwacht_devices::Frame) -> Result<(), nachtwacht_solve::SolveError> {
//! // catalogus openen (eerst `download::ensure_catalog` als hij er nog niet is)
//! let cat = download::open_default()?;
//! let hints = Hints {
//!     // waar de montering denkt te staan (J2000), en hoe ver dat ernaast mag zitten
//!     position: Some(PositionHint { ra_deg: 83.82, dec_deg: -5.39, radius_deg: 5.0 }),
//!     // 731 mm en 6,54 µm: 1,85″/px, tot 10 % ernaast
//!     scale: Some(ScaleHint::from_optics(731.0, 6.54, 1).with_tolerance(0.1)),
//! };
//! let sol = solve_frame(frame, &hints, &cat, &SolveOptions::default())?;
//! println!(
//!     "midden {:.4} {:+.4}, {:.3}″/px, draaiing {:.1}°, {} sterren, rms {:.2}″",
//!     sol.ra_deg, sol.dec_deg, sol.scale_arcsec, sol.rotation_deg, sol.matched, sol.rms_arcsec
//! );
//! // hoever staat het midden van het doel af?
//! let off = sol.offset_to(83.82, -5.39);
//! println!("{:.1}″ oost, {:.1}″ noord", off.east_arcsec, off.north_arcsec);
//! # let _ = cat.name();
//! # Ok(())
//! # }
//! ```

pub mod annotate;
pub mod catalog;
pub mod catfile;
pub mod centre;
pub mod coords;
pub mod download;
pub mod framing;
pub mod hips;
pub mod mosaic;
pub mod polar;
pub mod practice;
pub mod prepare;
mod quad;
pub mod service;
pub mod solver;
pub mod wcs;

pub use catalog::{CatalogStar, MemoryCatalog, SimCatalog, StarCatalog, J2000_YEAR};
pub use catfile::CatalogFile;
pub use centre::{
    centre_on_target_and_wait, CentreAttempt, CentreOptions, CentreOutcome, CentreReport,
    CentreStep, StepKind,
};
pub use coords::Offset;
pub use nachtwacht_devices::manager::CancelToken;
pub use prepare::{solve_frame, solve_image, PrepareOptions};
pub use service::{
    check_sync, sync_to, CentreMethod, HistoryEntry, OpticsHint, OverlayStar, SolveRecord,
    SolveService, SolveSettings, SyncRefusal,
};
pub use solver::{
    solve, Hints, ImageStar, PositionHint, ProgressFn, ScaleHint, Solution, SolveOptions,
    SolveProgress, StarField,
};
pub use wcs::Wcs;

use nachtwacht_i18n::tr;
use std::fmt;
use std::path::PathBuf;

/// Wat er mis kan gaan. De tekst (`Display`) is voor de gebruiker, in de gekozen taal.
#[derive(Debug, Clone, PartialEq)]
pub enum SolveError {
    /// Te weinig sterren in het beeld om iets te herkennen.
    TooFewStars { found: usize, needed: usize },
    /// Alles geprobeerd, niets gevonden.
    NoMatch,
    /// Opgegeven tijd verstreken.
    Timeout { seconds: f64 },
    /// Afgebroken met het [`CancelToken`].
    Cancelled,
    /// Het catalogusbestand ontbreekt (nog niet gedownload).
    CatalogMissing { path: PathBuf },
    /// Het catalogusbestand is onleesbaar of beschadigd.
    CatalogInvalid { path: PathBuf, detail: String },
    /// Geen verbinding bij het downloaden.
    Offline { detail: String },
    /// Downloaden mislukt om een andere reden (server, schijf, controlegetal).
    Download { detail: String },
    /// Het beeld is niet te gebruiken.
    Image { detail: String },
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            SolveError::TooFewStars { found, needed } => tr!(
                "Te weinig sterren gevonden om het beeld te herkennen ({found}, minstens {needed} nodig). Belicht langer of controleer de focus.",
                found = found,
                needed = needed
            ),
            SolveError::NoMatch => tr!(
                "Plate solve mislukt: het sterpatroon is niet in de catalogus gevonden. Controleer de pixelschaal en de geschatte positie, of probeer het blind."
            )
            .to_string(),
            SolveError::Timeout { seconds } => tr!(
                "Plate solve gestopt na {s} s zonder oplossing.",
                s = format!("{seconds:.0}")
            ),
            SolveError::Cancelled => tr!("Plate solve afgebroken.").to_string(),
            SolveError::CatalogMissing { path } => tr!(
                "De sterrencatalogus ontbreekt ({path}). Download hem eerst (ongeveer 26 MB, één keer).",
                path = path.display()
            ),
            SolveError::CatalogInvalid { path, detail } => tr!(
                "De sterrencatalogus {path} is beschadigd of onbekend ({detail}). Download hem opnieuw.",
                path = path.display(),
                detail = detail
            ),
            SolveError::Offline { detail } => tr!(
                "Geen verbinding om de sterrencatalogus te downloaden. Controleer de internetverbinding en probeer opnieuw. ({detail})",
                detail = detail
            ),
            SolveError::Download { detail } => tr!(
                "Downloaden van de sterrencatalogus mislukt: {detail}",
                detail = detail
            ),
            SolveError::Image { detail } => tr!(
                "Beeld niet te gebruiken voor plate solving: {detail}",
                detail = detail
            ),
        };
        f.write_str(&s)
    }
}

impl std::error::Error for SolveError {}
