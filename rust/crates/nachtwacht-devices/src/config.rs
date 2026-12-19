//! Welke driver bij welk apparaat hoort, zoals bewaard in `settings.json` onder `apparatuur`.

use serde::{Deserialize, Serialize};

/// Keuze van de driver voor één apparaat.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(tag = "driver", rename_all = "lowercase")]
pub enum DriverChoice {
    /// Geen apparaat van deze soort.
    #[default]
    Geen,
    /// De ingebouwde simulator.
    Sim,
    /// Een Alpaca-apparaat op het netwerk (of op deze computer).
    Alpaca {
        host: String,
        poort: u16,
        /// Apparaatnummer bij de Alpaca-server (meestal 0).
        #[serde(default)]
        nummer: u32,
    },
    /// Een iOptron-montering rechtstreeks over de seriële poort (bv. `COM3`).
    Ioptron {
        poort: String,
        /// Snelheid van de poort; 0 = zelf zoeken (9600, daarna 115200).
        #[serde(default)]
        baud: u32,
    },
    /// Een ASCOM-driver op deze Windows-computer (bv. `ASCOM.iOptron2017.Telescope`).
    Ascom { progid: String },
}

impl DriverChoice {
    /// Is er een apparaat gekozen.
    pub fn is_set(&self) -> bool {
        !matches!(self, DriverChoice::Geen)
    }
}

/// Maak het apparaat dat bij deze keuze hoort (nog niet verbonden). `None` bij "geen".
pub fn open_mount(c: &DriverChoice) -> Option<Box<dyn crate::Mount>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Sim => Box::new(crate::sim::SimMount::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaMount::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomMount::new(progid)),
        DriverChoice::Ioptron { poort, baud } => {
            Box::new(crate::ioptron::IoptronMount::new(poort, *baud))
        }
    })
}

pub fn open_camera(c: &DriverChoice) -> Option<Box<dyn crate::Camera>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Sim => Box::new(crate::sim::SimCamera::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaCamera::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomCamera::new(progid)),
        DriverChoice::Ioptron { .. } => return None,
    })
}

pub fn open_focuser(c: &DriverChoice) -> Option<Box<dyn crate::Focuser>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Sim => Box::new(crate::sim::SimFocuser::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaFocuser::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomFocuser::new(progid)),
        DriverChoice::Ioptron { .. } => return None,
    })
}

pub fn open_filter_wheel(c: &DriverChoice) -> Option<Box<dyn crate::FilterWheel>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Sim => Box::new(crate::sim::SimFilterWheel::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaFilterWheel::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomFilterWheel::new(progid)),
        DriverChoice::Ioptron { .. } => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choice_round_trips_as_settings_json() {
        let a = DriverChoice::Alpaca {
            host: "127.0.0.1".into(),
            poort: 32323,
            nummer: 1,
        };
        let j = serde_json::to_value(&a).unwrap();
        assert_eq!(j["driver"], "alpaca");
        assert_eq!(serde_json::from_value::<DriverChoice>(j).unwrap(), a);
        let s: DriverChoice = serde_json::from_str(r#"{"driver":"sim"}"#).unwrap();
        assert_eq!(s, DriverChoice::Sim);
        assert!(open_mount(&s).is_some());
        assert!(open_camera(&DriverChoice::Geen).is_none());
    }
}
