//! Projecten: de hele toestand van *Bewerken* bewaren en later verdergaan. Een project is één
//! JSON-bestand (`.ngproj`) met het bronbeeld, alle stappen in de historie (ook ongedaan
//! gemaakte), waar je in de historie stond, previews, iconen, het proces dat open stond en de
//! weergave. Beelden zelf staan er niet in: bij het openen worden de stappen opnieuw
//! uitgerekend vanaf het bronbeeld, zodat een project klein blijft.

use nachtwacht_i18n::tr;
use nachtwacht_imaging::mask::Mask;
use nachtwacht_imaging::region::Region;
use nachtwacht_imaging::workflow::{Step, Task};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const EXT: &str = "ngproj";

/// Een bewaarde instelling (zoals een procesicoon): naam plus stap en masker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Icon {
    pub naam: String,
    #[serde(flatten)]
    pub task: Task,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewSpec {
    pub naam: String,
    pub regio: Region,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ViewSpec {
    pub zoom: f32,
    pub midden: [f32; 2],
    pub scheiding: f32,
    /// "auto", "gekoppeld" of "uit"
    pub stf: String,
    /// Index van de actieve preview (0 = hoofdbeeld, 1.. = preview).
    pub actief: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub versie: u32,
    /// Bronbeeld, zoals het bij opslaan heette.
    pub bron: String,
    /// Bronbeeld ten opzichte van de projectmap (als het project verhuist).
    #[serde(default)]
    pub bron_relatief: Option<String>,
    #[serde(default)]
    pub auteur: String,
    #[serde(default)]
    pub beschrijving: String,
    #[serde(default)]
    pub opgeslagen: String,
    /// Alle stappen, ook de ongedaan gemaakte.
    pub stappen: Vec<Task>,
    /// Aantal actieve stappen.
    pub cursor: usize,
    #[serde(default)]
    pub previews: Vec<PreviewSpec>,
    #[serde(default)]
    pub iconen: Vec<Icon>,
    /// Het proces dat open stond, met zijn instellingen en masker.
    #[serde(default)]
    pub concept: Option<Step>,
    #[serde(default)]
    pub masker: Option<Mask>,
    #[serde(default)]
    pub weergave: ViewSpec,
}

impl Project {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| tr!("project: {e}", e = e))
    }

    /// Schrijf naar `path` (krijgt de extensie `.ngproj`). Geeft het echte pad terug.
    pub fn save(&mut self, path: &str) -> Result<String, String> {
        let mut p = PathBuf::from(path);
        if p.extension().and_then(|e| e.to_str()) != Some(EXT) {
            p.set_extension(EXT);
        }
        self.bron_relatief = p
            .parent()
            .and_then(|dir| relative(Path::new(&self.bron), dir));
        self.opgeslagen = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        std::fs::write(&p, self.to_json()).map_err(|e| e.to_string())?;
        Ok(p.display().to_string())
    }

    /// Lees een project. Staat het bronbeeld niet meer op de oude plek, maar wel naast het
    /// project (relatief pad), dan wordt dat gebruikt.
    pub fn load(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut p = Self::from_json(&text)?;
        if !Path::new(&p.bron).exists() {
            if let (Some(rel), Some(dir)) = (&p.bron_relatief, Path::new(path).parent()) {
                let alt = dir.join(rel);
                if alt.exists() {
                    p.bron = alt.display().to_string();
                }
            }
        }
        if !Path::new(&p.bron).exists() {
            return Err(tr!(
                "Bronbeeld van het project niet gevonden: {a}",
                a = p.bron
            ));
        }
        p.cursor = p.cursor.min(p.stappen.len());
        Ok(p)
    }
}

/// Pad van `target` ten opzichte van map `base` (alleen als `target` daaronder ligt of een
/// gewone ../-sprong is binnen dezelfde schijf).
fn relative(target: &Path, base: &Path) -> Option<String> {
    let t: Vec<_> = target.components().collect();
    let b: Vec<_> = base.components().collect();
    let common = t.iter().zip(&b).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in &t[common..] {
        out.push(c.as_os_str());
    }
    Some(out.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_imaging::mask::MaskType;
    use nachtwacht_imaging::workflow::Kind;

    fn sample(bron: &str) -> Project {
        Project {
            versie: 1,
            bron: bron.into(),
            bron_relatief: None,
            auteur: "Crix".into(),
            beschrijving: "M42".into(),
            opgeslagen: String::new(),
            stappen: vec![
                Kind::Achtergrond.default_step().into(),
                Task::new(
                    Kind::Ruis.default_step(),
                    Some(MaskType::Helderheid.default_mask()),
                ),
            ],
            cursor: 1,
            previews: vec![PreviewSpec {
                naam: "Kern".into(),
                regio: [0.4, 0.4, 0.6, 0.6],
            }],
            iconen: vec![Icon {
                naam: "Mijn ruis".into(),
                task: Kind::Ruis.default_step().into(),
            }],
            concept: Some(Kind::Curven.default_step()),
            masker: None,
            weergave: ViewSpec {
                zoom: 2.0,
                midden: [0.5, 0.5],
                scheiding: 0.5,
                stf: "auto".into(),
                actief: 1,
            },
        }
    }

    #[test]
    fn roundtrip_and_relative_source() {
        let dir = std::env::temp_dir().join("ng-project-test");
        let _ = std::fs::create_dir_all(dir.join("beelden"));
        let bron = dir.join("beelden").join("m42.fits");
        std::fs::write(&bron, b"x").unwrap();
        let mut p = sample(&bron.display().to_string());
        let saved = p.save(&dir.join("m42").display().to_string()).unwrap();
        assert!(saved.ends_with(".ngproj"));
        let back = Project::load(&saved).unwrap();
        assert_eq!(back.stappen, p.stappen);
        assert_eq!(back.previews, p.previews);
        assert_eq!(back.iconen, p.iconen);
        assert_eq!(
            back.bron_relatief.as_deref(),
            Some(Path::new("beelden").join("m42.fits").to_str().unwrap())
        );
        // bron verhuisd: het relatieve pad wordt gebruikt
        let mut moved = back.clone();
        moved.bron = "/bestaat/niet/m42.fits".into();
        std::fs::write(dir.join("verhuisd.ngproj"), moved.to_json()).unwrap();
        let again = Project::load(&dir.join("verhuisd.ngproj").display().to_string()).unwrap();
        assert_eq!(Path::new(&again.bron), bron.as_path());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_source_is_an_error() {
        let p = sample("/bestaat/niet.fits");
        let f = std::env::temp_dir().join("ng-project-kapot.ngproj");
        std::fs::write(&f, p.to_json()).unwrap();
        assert!(Project::load(&f.display().to_string()).is_err());
        let _ = std::fs::remove_file(f);
    }
}
