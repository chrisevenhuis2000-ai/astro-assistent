//! Geleiden met PHD2: Nightgazer bestuurt PHD2 via zijn server (TCP-poort 4400, instantie n
//! op 4400 + n − 1); PHD2 blijft het geleiden zelf doen.
//!
//! Geschreven vanaf de openbare beschrijving: de wiki-pagina *EventMonitoring* van
//! OpenPHDGuiding/phd2 en de bron `src/event_server.cpp` (namen van methoden, parameters,
//! gebeurtenissen en velden). Eigen werk; niets overgenomen uit NINA of andere clients.
//!
//! Opbouw:
//! - [`protocol`]: regels lezen en schrijven, gebeurtenissen, de toestanden van PHD2 en hoe ze
//!   op elkaar volgen (zuiver, los getest).
//! - [`status`]: [`GuiderStatus`] (wat we weten, als momentopname), de geleidestappen voor de
//!   grafiek en het RMS-rekenwerk.
//! - [`client`]: [`Phd2Client`], de verbinding: leesthread, aanroepen met id en time-out,
//!   opnieuw verbinden met oplopende pauze, en af en toe toestand en profiel opvragen.
//! - [`guider`]: [`Guider`] met de instellingen ([`GuidingSettings`], `apparatuur.guiding`),
//!   handelingen die wachten tot PHD2 klaar is en het herstel bij een verloren ster.
//! - [`launch`]: PHD2 starten als hij nog niet draait (nooit stoppen).
//! - [`fake`]: [`fake::FakePhd2`], een nagebootste server voor tests en de demostand.
//!
//! # Afspraken
//!
//! - Afstanden van PHD2 zijn in pixels van de geleidecamera; boogseconden = pixels ×
//!   `get_pixel_scale` (die kan ontbreken als PHD2 brandpuntsafstand of pixelgrootte niet kent).
//! - `guide` en `dither` keren direct terug; PHD2 meldt het einde met `SettleDone`. Wie
//!   wachten wil, gebruikt [`Guider`].
//! - `shutdown` is er wel ([`Phd2Client::shutdown`]), maar Nightgazer roept hem nooit vanzelf
//!   aan.

pub mod client;
pub mod fake;
pub mod guider;
pub mod launch;
pub mod protocol;
pub mod status;
#[cfg(test)]
mod tests;

pub use client::{Phd2Client, Phd2Options, StarImage, Which};
pub use guider::{
    should_dither, Guider, GuiderOp, GuidingSettings, RecoveryOutcome, RecoveryPhase,
    RecoverySettings, SettleResult,
};
pub use protocol::{AlertKind, AppState, Phd2Event, Settle};
pub use status::{GuideSample, GuiderStatus, Link, Marker, MarkerKind, Profile, Rms};

/// Waar de demostand (`NACHTWACHT_PHD2_DEMO`) zijn nagebootste PHD2 vindt.
pub const DEMO_HOST: &str = "127.0.0.1";
