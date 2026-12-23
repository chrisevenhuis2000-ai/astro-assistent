//! De sequencer van Nightgazer: een hele nacht onbemand opnemen.
//!
//! - [`model`]: het nachtplan ([`NightPlan`]) met doelblokken, opnamesets, voorwaarden,
//!   eindacties en opties; JSON in `*.ngseq`, met versie en migratie; [`NightPlan::builder`].
//! - [`sky`]: de momenten van de nacht (zonsondergang, schemering, dageraad), hoogte, uurhoek,
//!   maan, flipmoment en het toetsen van voorwaarden.
//! - [`planner`]: vensters, volgorde, flipvoorspelling, schijfruimte en de controle met
//!   Nederlandse meldingen.
//! - [`engine`]: de uitvoering op een eigen thread ([`Engine`]): toestand ([`Snapshot`]),
//!   gebeurtenissen ([`SeqEvent`]), pauzeren, stoppen, overslaan, bevestigen.
//! - [`checkpoint`]: voortgang die een crash overleeft (atomair geschreven).
//! - [`clock`]: de klok van de engine (echt of gesimuleerd) en vrije schijfruimte.
//! - [`hooks`]: de automatische verwerking en de meldingsmail aan het eind.
//! - [`simulate`]: proefdraaien tegen de simulator.
//! - [`flats`]: de flats-assistent (belichting zoeken, flats, bias of dark-flats, controle).
//!
//! # Voorbeeld
//!
//! ```no_run
//! use nachtwacht_sequence::model::*;
//! use nachtwacht_sequence::{Engine, Rig, StartOptions};
//! # fn demo(hub: std::sync::Arc<nachtwacht_devices::manager::DeviceHub>,
//! #         settings: &nachtwacht_core::settings::Settings) {
//! let plan = NightPlan::builder("M42 en M45")
//!     .block(TargetBlock::new(Target::new("M42", 5.588, -5.39))
//!         .set(CaptureSet::lights(120.0, 40).iso(800)))
//!     .end(EndActions { process: true, ..EndActions::default() })
//!     .build();
//! let engine = Engine::start(plan, Rig::new(hub).with_settings(settings),
//!                            StartOptions::from_settings(settings));
//! let snap = engine.snapshot();
//! println!("{:?} {:?}", snap.state, snap.frame);
//! # }
//! ```

pub mod checkpoint;
pub mod clock;
pub mod engine;
pub mod flats;
pub mod hooks;
pub mod model;
pub mod planner;
pub mod simulate;
pub mod sky;

pub use checkpoint::Checkpoint;
pub use clock::{NightClock, SimNightClock, SystemClock};
pub use engine::{
    find_filter, night_dir, AfLive, Engine, EventKind, FrameRecord, Level, Outcome, Prompt,
    ResumeMode, Rig, RunState, SeqEvent, Snapshot, StartOptions, Step,
};
pub use hooks::{EndHooks, RecordingHooks, SettingsHooks};
pub use model::NightPlan;
pub use planner::{analyse, Equipment, Issue, IssueLevel, PlanReport};
pub use simulate::{dry_run, SimOptions, SimReport, SimRig};
pub use sky::{NightTimes, Site};
