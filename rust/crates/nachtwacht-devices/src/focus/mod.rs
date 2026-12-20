//! Scherpstellen: de scherptemaat per opname ([`metrics`]), het Bahtinov-masker
//! ([`bahtinov`]), de V-curve ([`vcurve`]), de autofocus voor een motorfocuser
//! ([`autofocus`]), de instellingen met de geschiedenis en de temperatuurhelling
//! ([`settings`]) en synthetische testbeelden ([`synth`]).
//!
//! Waarom in `nachtwacht-devices`: de autofocus bestuurt de focuser en de camera via de
//! [`crate::manager::DeviceHub`], en de maat zelf gebruikt alleen `nachtwacht-imaging` (dat
//! devices al gebruikt). Zo kunnen de app, de CLI en de sequencer er allemaal bij zonder een
//! nieuwe crate of een kring in de afhankelijkheden.

pub mod autofocus;
pub mod bahtinov;
pub mod metrics;
pub mod settings;
pub mod synth;
pub mod vcurve;

pub use autofocus::{
    apply_temperature_shift, AfEvent, AfOutcome, AfPhase, AfPoint, AutofocusReport,
    AutofocusRequest,
};
pub use bahtinov::{BahtinovQuality, BahtinovResult};
pub use metrics::{FocusMetrics, MetricOptions, Plane, Region};
pub use settings::{
    critical_focus_zone_um, Approach, BacklashMethod, FocusHistory, FocusSettings, HistoryEntry,
    TempSlope,
};
pub use vcurve::{Fit, FitKind, FitMethod, VCurve, VPoint};

#[cfg(test)]
mod tests;
