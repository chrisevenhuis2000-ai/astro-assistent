//! Voortgang die een crash of stroomstoring overleeft.
//!
//! Na elke opname schrijft de engine een [`Checkpoint`] (welke opnames van welke set klaar
//! zijn, met bestandsnamen, en welke eindacties gedaan zijn) naar
//! `<nachtmap>/sequentie-voortgang.json`. Schrijven is atomair ([`write_atomic`]): eerst een
//! tijdelijk bestand, op schijf zetten, dan in één keer hernoemen. Er staat dus altijd een
//! heel bestand: het oude of het nieuwe.
//!
//! Bij hervatten ([`Checkpoint::load_for`]) neemt de engine de tellers over. Valt de stroom
//! precies tussen het bewaren van een opname en het checkpoint, dan staat er een bestand dat
//! het checkpoint nog niet kent; [`Checkpoint::adopt_untracked`] telt dat alsnog mee, zodat
//! geen opname dubbel gemaakt wordt.

use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::model::{NightPlan, TargetBlock};

/// Bestandsnaam van het checkpoint in de nachtmap.
pub const CHECKPOINT_FILE: &str = "sequentie-voortgang.json";
/// Huidige indeling.
pub const CHECKPOINT_VERSION: u32 = 1;

/// Schrijf `bytes` atomair naar `path`: `.<naam>.tmp` ernaast, `sync_all`, hernoemen.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "bestand".into());
    let tmp = dir.join(format!(".{name}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
    // de map zelf ook op schijf (Unix: anders kan de hernoeming na stroomuitval weg zijn)
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    Ok(())
}

/// Voortgang van één set in één veld.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SetProgress {
    /// Label van de set (`LIGHT_300s_ISO800`), om te controleren dat het dezelfde is.
    #[serde(rename = "label")]
    pub label: String,
    /// Opnames in de huidige ronde.
    #[serde(rename = "gedaan")]
    pub done: u32,
    /// Bewaarde opnames (paden, het origineel eerst bij CR2 + FITS), alle rondes.
    #[serde(rename = "bestanden")]
    pub files: Vec<String>,
    /// Opnames die overgedaan zijn (gemarkeerd; het bestand blijft).
    #[serde(rename = "overgedaan")]
    pub retaken: Vec<String>,
}

/// Voortgang van één veld (het doel of een paneel).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldProgress {
    #[serde(rename = "sets")]
    pub sets: Vec<SetProgress>,
}

/// Voortgang van één blok.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockProgress {
    #[serde(rename = "velden")]
    pub fields: Vec<FieldProgress>,
    /// Afgemaakte rondes.
    #[serde(rename = "rondes")]
    pub loops: u32,
    /// Belichte lights in dit blok (seconden).
    #[serde(rename = "integratie_s")]
    pub integration_s: f64,
    #[serde(rename = "overgedaan")]
    pub retakes: u32,
    /// Klaar (of overgeslagen, met de reden).
    #[serde(rename = "klaar")]
    pub finished: bool,
    #[serde(rename = "reden", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl BlockProgress {
    /// Lege voortgang voor dit blok.
    pub fn for_block(b: &TargetBlock) -> Self {
        let fields = b
            .target
            .fields()
            .iter()
            .map(|_| FieldProgress {
                sets: b
                    .sets
                    .iter()
                    .map(|s| SetProgress {
                        label: s.label(),
                        ..SetProgress::default()
                    })
                    .collect(),
            })
            .collect();
        Self {
            fields,
            ..Self::default()
        }
    }

    /// Alle bewaarde opnames van dit blok.
    pub fn frames(&self) -> usize {
        self.fields
            .iter()
            .flat_map(|f| &f.sets)
            .map(|s| s.files.len())
            .sum()
    }
}

/// Alles wat nodig is om een onderbroken nacht zonder dubbele opnames te hervatten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checkpoint {
    #[serde(rename = "versie")]
    pub version: u32,
    #[serde(rename = "plan")]
    pub plan_name: String,
    /// [`NightPlan::fingerprint`]: hetzelfde plan?
    #[serde(rename = "vingerafdruk")]
    pub fingerprint: String,
    /// Datum van de avond.
    #[serde(rename = "nacht")]
    pub night: Option<NaiveDate>,
    #[serde(rename = "gestart")]
    pub started: Option<DateTime<Utc>>,
    #[serde(rename = "bijgewerkt")]
    pub updated: Option<DateTime<Utc>>,
    #[serde(rename = "blokken")]
    pub blocks: Vec<BlockProgress>,
    /// Darks en bias van het eind, per label.
    #[serde(rename = "darks")]
    pub darks: Vec<SetProgress>,
    /// Gedane eindacties (sleutels, zie [`crate::engine::EndStep::key`]).
    #[serde(rename = "eindacties")]
    pub end_done: Vec<String>,
    /// De nacht is helemaal klaar (ook de eindacties).
    #[serde(rename = "klaar")]
    pub complete: bool,
    /// Hoe vaak deze nacht gestart of hervat is.
    #[serde(rename = "starts")]
    pub starts: u32,
}

impl Default for Checkpoint {
    fn default() -> Self {
        Self {
            version: CHECKPOINT_VERSION,
            plan_name: String::new(),
            fingerprint: String::new(),
            night: None,
            started: None,
            updated: None,
            blocks: Vec::new(),
            darks: Vec::new(),
            end_done: Vec::new(),
            complete: false,
            starts: 0,
        }
    }
}

impl Checkpoint {
    /// Nieuw, leeg checkpoint voor dit plan en deze nacht.
    pub fn new(plan: &NightPlan, night: NaiveDate, now: DateTime<Utc>) -> Self {
        Self {
            plan_name: plan.name.clone(),
            fingerprint: plan.fingerprint(),
            night: Some(night),
            started: Some(now),
            updated: Some(now),
            blocks: plan.blocks.iter().map(BlockProgress::for_block).collect(),
            ..Self::default()
        }
    }

    pub fn path_in(night_dir: &Path) -> PathBuf {
        night_dir.join(CHECKPOINT_FILE)
    }

    pub fn save(&self, night_dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&Self::path_in(night_dir), text.as_bytes())
    }

    pub fn load(night_dir: &Path) -> Option<Checkpoint> {
        let text = std::fs::read_to_string(Self::path_in(night_dir)).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Het checkpoint in deze nachtmap, als het bij dit plan en deze nacht hoort en de nacht
    /// nog niet klaar is: dan kan er hervat worden.
    pub fn load_for(plan: &NightPlan, night: NaiveDate, night_dir: &Path) -> Option<Checkpoint> {
        let c = Self::load(night_dir)?;
        (c.fingerprint == plan.fingerprint() && c.night == Some(night) && !c.complete).then_some(c)
    }

    /// Past het checkpoint bij het plan (zelfde aantal blokken, velden en sets met dezelfde
    /// labels)? Zo niet, dan wordt de voortgang per blok opnieuw opgebouwd waar hij niet past.
    pub fn align_with(&mut self, plan: &NightPlan) {
        let mut blocks = Vec::with_capacity(plan.blocks.len());
        for (i, b) in plan.blocks.iter().enumerate() {
            let fresh = BlockProgress::for_block(b);
            let keep = self.blocks.get(i).filter(|old| {
                old.fields.len() == fresh.fields.len()
                    && old.fields.iter().zip(&fresh.fields).all(|(o, f)| {
                        o.sets.len() == f.sets.len()
                            && o.sets.iter().zip(&f.sets).all(|(a, b)| a.label == b.label)
                    })
            });
            blocks.push(keep.cloned().unwrap_or(fresh));
        }
        self.blocks = blocks;
    }

    /// Bestanden in de map van een set die het checkpoint (nog) niet kent, meetellen: de
    /// stroom viel tussen bewaren en checkpoint. Geeft het aantal overgenomen bestanden.
    pub fn adopt_untracked(sp: &mut SetProgress, set_dir: &Path, per_loop: u32) -> usize {
        let Ok(rd) = std::fs::read_dir(set_dir) else {
            return 0;
        };
        let known: std::collections::HashSet<String> = sp
            .files
            .iter()
            .chain(&sp.retaken)
            .filter_map(|f| {
                Path::new(f)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .collect();
        let mut stems: Vec<(String, PathBuf)> = Vec::new();
        for e in rd.flatten() {
            let p = e.path();
            let ext = p
                .extension()
                .map(|x| x.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "fits" | "fit" | "cr2" | "cr3" | "nef" | "arw") {
                continue;
            }
            if e.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
                continue;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if known.contains(&stem) || stems.iter().any(|(s, _)| *s == stem) {
                continue;
            }
            stems.push((stem, p));
        }
        stems.sort();
        let n = stems.len();
        for (_, p) in stems {
            sp.files.push(p.display().to_string());
            sp.done = (sp.done + 1).min(per_loop.max(1));
        }
        n
    }
}
