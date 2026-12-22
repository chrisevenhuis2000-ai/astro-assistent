//! Beeldbewerking voor Nachtwacht.
//!
//! **Clean-room.** Alles hier is zelf geschreven op basis van gepubliceerde, openbare
//! beschrijvingen van de algoritmen (boeken, artikelen, documentatie). Er is geen code van
//! PixInsight (of andere gesloten software) bekeken, gedecompileerd of overgenomen. Ook is er
//! geen GPL-code (zoals Siril) gekopieerd, zodat de licentie van deze crate vrij blijft. Per
//! module staat welke bron gebruikt is.

pub mod background;
pub mod bench;
pub mod bgspline;
pub mod calibrate;
pub mod channels;
pub mod collimation;
pub mod color;
pub mod compose;
pub mod cosmetic;
pub mod cr2;
pub mod debayer;
pub mod deconv;
pub mod display;
pub mod drizzle;
pub mod dualband;
pub mod exposure;
pub mod finish;
pub mod fits;
pub mod gradient;
pub mod hdr;
pub mod icc;
pub mod image;
pub mod integrate;
pub mod lines;
pub mod livestack;
pub mod localnorm;
pub mod mask;
pub mod mmt;
pub mod mosaic;
pub mod narrowband;
pub mod night;
pub mod nlm;
pub mod onnx;
pub mod palette;
pub mod par;
pub mod pcc;
pub mod pixelmath;
pub mod project;
pub mod region;
pub mod register;
pub mod retouch;
pub mod session;
pub mod stack;
pub mod starless;
pub mod stars;
pub mod stats;
pub mod stretch;
pub mod subframes;
pub mod workflow;
pub mod xisf;

pub use image::Image;
