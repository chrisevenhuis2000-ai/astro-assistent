//! Pooluitlijning met plate solving, ook zonder zicht op de pool: drie opnames op
//! verschillende standen van de uuras geven de werkelijke draaias van de montering; die wordt
//! vergeleken met de (schijnbare) hemelpool. Daarna volgen doorlopende opnames het bijdraaien
//! aan de hoogte- en azimutknoppen.
//!
//! - [`math`]: het rekenwerk (as passen, fout, knoppen, bijstellen), zonder apparaten;
//! - [`run`]: de run met de apparatuur ([`PolarRun`]), met plannen en controleren van de
//!   meetpunten ([`plan_points`]);
//! - [`history`]: de geschiedenis (`pooluitlijning-historie.json`).
//!
//! Werkwijze, afleiding en bronnen: `docs/nightgazer/algoritmen.md#pooluitlijning`.

pub mod history;
pub mod math;
pub mod run;

pub use history::{PolarHistory, PolarHistoryEntry};
pub use math::{
    fit_axis, Attitude, AxisFit, FitError, LiveReference, LiveUpdate, PolarError, PolarFrame,
    PolarSite, Turn,
};
pub use run::{
    plan_points, Phase, PlannedPoint, PointState, PolarLog, PolarOptions, PolarRun, PolarSnapshot,
    Purpose, RaDirection, StartPoint, DEFAULT_STEP_DEG, DEFAULT_TOLERANCE_ARCMIN, POINTS,
};
