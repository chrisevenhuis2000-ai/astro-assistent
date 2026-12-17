//! Catalogus van mooie doelen voor 731 mm met een full-frame camera.
//!
//! RA in uren (J2000), Dec in graden, grootte in boogminuten (lange x korte as).
//! De lijst staat in `data/catalog.json` (gemaakt uit de Python-catalogus).

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub common: String,
    pub kind: String,
    pub ra_h: f64,
    pub dec_d: f64,
    pub size_w: f64,
    pub size_h: f64,
    pub mag: f64,
}

impl Target {
    pub fn label(&self) -> String {
        if self.common.is_empty() {
            self.name.clone()
        } else {
            format!("{} – {}", self.name, self.common)
        }
    }
}

pub fn targets() -> &'static [Target] {
    static CAT: OnceLock<Vec<Target>> = OnceLock::new();
    CAT.get_or_init(|| {
        serde_json::from_str(include_str!("../data/catalog.json")).expect("catalog.json is geldig")
    })
}

pub fn by_name(name: &str) -> Option<&'static Target> {
    targets().iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    #[test]
    fn catalog_loads() {
        let t = super::by_name("M42").unwrap();
        assert_eq!(t.label(), "M42 – Orionnevel");
        assert!(super::targets().len() >= 40);
        assert_eq!(super::by_name("M106").unwrap().label(), "M106");
    }
}
