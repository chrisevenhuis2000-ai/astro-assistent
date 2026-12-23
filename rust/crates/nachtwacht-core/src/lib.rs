//! Kern van Nachtwacht in Rust: alles zonder venster, zodat het te testen is en de
//! uitkomsten gelijk blijven aan de Python-app.

pub mod apass;
pub mod astro;
pub mod catalog;
pub mod checklist;
pub mod clock;
pub mod ephem;
pub mod mail;
pub mod nina;
pub mod pipeline;
pub mod plan;
pub mod push;
pub mod settings;
pub mod sky;
pub mod skyimages;
pub mod stars;
pub mod version;
pub mod watch;
pub mod weather;

pub const APP_NAME: &str = "Nightgazer";
pub const TAGLINE: &str = "Waakt over je nacht, van planning tot foto";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
