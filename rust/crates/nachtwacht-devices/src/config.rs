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
    /// Een Canon EOS-camera rechtstreeks over USB. `id` leeg = de eerste Canon die gevonden wordt.
    Canon {
        #[serde(default)]
        id: String,
    },
    /// Een apparaat van een INDI-server (`indiserver`, standaard poort 7624).
    Indi {
        host: String,
        poort: u16,
        /// Naam van het apparaat bij de server (bv. `Telescope Simulator`).
        #[serde(default)]
        apparaat: String,
    },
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
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiMount::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimMount::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaMount::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomMount::new(progid)),
        DriverChoice::Ioptron { poort, baud } => {
            Box::new(crate::ioptron::IoptronMount::open(poort, *baud))
        }
        DriverChoice::Canon { .. } => return None,
    })
}

/// Als [`open_mount`], plus de bediening van de iOptron-instellingen als het een
/// iOptron-montering is. De hub krijgt de montering; de bediening deelt dezelfde poort.
pub fn open_mount_with_control(
    c: &DriverChoice,
) -> Option<(
    Box<dyn crate::Mount>,
    Option<crate::ioptron::IoptronControl>,
)> {
    match c {
        DriverChoice::Ioptron { poort, baud } => {
            let m = crate::ioptron::IoptronMount::open(poort, *baud);
            let ctl = m.control();
            Some((Box::new(m), Some(ctl)))
        }
        other => open_mount(other).map(|m| (m, None)),
    }
}

/// Als [`open_camera`], plus de bediening van de Canon-instellingen als het een Canon is.
pub fn open_camera_with_control(
    c: &DriverChoice,
) -> Option<(Box<dyn crate::Camera>, Option<crate::canon::CanonControl>)> {
    match c {
        DriverChoice::Canon { id } => {
            let cam = crate::canon::CanonCamera::open(id);
            let ctl = cam.control();
            Some((Box::new(cam), Some(ctl)))
        }
        other => open_camera(other).map(|m| (m, None)),
    }
}

pub fn open_camera(c: &DriverChoice) -> Option<Box<dyn crate::Camera>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiCamera::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimCamera::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaCamera::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomCamera::new(progid)),
        DriverChoice::Ioptron { .. } => return None,
        DriverChoice::Canon { id } => Box::new(crate::canon::CanonCamera::open(id)),
    })
}

pub fn open_focuser(c: &DriverChoice) -> Option<Box<dyn crate::Focuser>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiFocuser::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimFocuser::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaFocuser::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomFocuser::new(progid)),
        DriverChoice::Ioptron { .. } | DriverChoice::Canon { .. } => return None,
    })
}

pub fn open_filter_wheel(c: &DriverChoice) -> Option<Box<dyn crate::FilterWheel>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiFilterWheel::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimFilterWheel::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaFilterWheel::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomFilterWheel::new(progid)),
        DriverChoice::Ioptron { .. } | DriverChoice::Canon { .. } => return None,
    })
}

pub fn open_rotator(c: &DriverChoice) -> Option<Box<dyn crate::Rotator>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiRotator::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimRotator::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaRotator::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomRotator::new(progid)),
        DriverChoice::Ioptron { .. } | DriverChoice::Canon { .. } => return None,
    })
}

pub fn open_flat_panel(c: &DriverChoice) -> Option<Box<dyn crate::FlatPanel>> {
    Some(match c {
        DriverChoice::Geen => return None,
        DriverChoice::Indi {
            host,
            poort,
            apparaat,
        } => Box::new(crate::indi::IndiFlatPanel::new(host, *poort, apparaat)),
        DriverChoice::Sim => Box::new(crate::sim::SimFlatPanel::new(crate::sim::World::shared())),
        DriverChoice::Alpaca {
            host,
            poort,
            nummer,
        } => Box::new(crate::alpaca::AlpacaFlatPanel::new(host, *poort, *nummer)),
        DriverChoice::Ascom { progid } => Box::new(crate::ascom::AscomFlatPanel::new(progid)),
        DriverChoice::Ioptron { .. } | DriverChoice::Canon { .. } => return None,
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

    #[test]
    fn new_drivers_round_trip_and_old_files_still_load() {
        for c in [
            DriverChoice::Ioptron {
                poort: "COM3".into(),
                baud: 9600,
            },
            DriverChoice::Ascom {
                progid: "ASCOM.iOptron2017.Telescope".into(),
            },
        ] {
            let j = serde_json::to_value(&c).unwrap();
            assert_eq!(serde_json::from_value::<DriverChoice>(j).unwrap(), c);
        }
        // zonder baud: automatisch
        let c: DriverChoice =
            serde_json::from_str(r#"{"driver":"ioptron","poort":"COM4"}"#).unwrap();
        assert_eq!(
            c,
            DriverChoice::Ioptron {
                poort: "COM4".into(),
                baud: 0
            }
        );
        // bestanden van voor deze drivers
        let old: DriverChoice =
            serde_json::from_str(r#"{"driver":"alpaca","host":"h","poort":1}"#).unwrap();
        assert!(matches!(old, DriverChoice::Alpaca { nummer: 0, .. }));
        // de iOptron-keuze geeft montering en bediening, alleen voor een montering
        let (_, ctl) = open_mount_with_control(&DriverChoice::Ioptron {
            poort: "nep".into(),
            baud: 0,
        })
        .unwrap();
        assert!(ctl.is_some());
        let (_, ctl) = open_mount_with_control(&DriverChoice::Sim).unwrap();
        assert!(ctl.is_none());
        assert!(open_camera(&DriverChoice::Ioptron {
            poort: "COM3".into(),
            baud: 0
        })
        .is_none());
    }

    #[test]
    fn demo_port_drives_the_fake_mount() {
        assert!(crate::ioptron::is_demo_port(" NEP "));
        assert!(!crate::ioptron::is_demo_port("COM3"));
        let (mut m, ctl) = open_mount_with_control(&DriverChoice::Ioptron {
            poort: "nep".into(),
            baud: 0,
        })
        .unwrap();
        m.connect().unwrap();
        let info = m.info().unwrap();
        assert!(info.name.contains("CEM25"), "{}", info.name);
        let st = m.status().unwrap();
        assert!(st.pier_side_estimated);
        let x = ctl.unwrap().read_extras().unwrap();
        assert_eq!(x.port, "nep");
        assert_eq!(x.baud, 9600);
        m.disconnect().unwrap();
    }
}
