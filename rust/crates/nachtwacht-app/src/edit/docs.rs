//! Meerdere beelden tegelijk open in *Bewerken*: elk beeld heeft zijn eigen historie,
//! masker, previews en console. Eén beeld is actief (`Shared::edit`); de andere staan
//! geparkeerd en wisselen ermee van plaats zodra je hun tabje kiest.

use super::EditState;
use crate::theme::Palette;
use crate::Shared;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;

/// De geparkeerde beelden en de plaats van het actieve beeld in de rij tabjes.
#[derive(Default)]
pub struct Docs {
    pub parked: Vec<EditState>,
    /// Plaats van het actieve beeld (0 = links).
    pub slot: usize,
}

impl Docs {
    pub fn count(&self) -> usize {
        self.parked.len() + 1
    }

    /// Het geparkeerde beeld op plaats `pos` van de rij.
    fn parked_index(&self, pos: usize) -> usize {
        if pos < self.slot {
            pos
        } else {
            pos - 1
        }
    }
}

/// Naam op het tabje: de bestandsnaam, of "nieuw" zolang er niets geopend is.
pub fn title(s: &EditState) -> String {
    let path = s.src.as_ref().map(|x| x.path.as_str()).unwrap_or("");
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| tr!("nieuw").to_string())
}

impl Shared {
    /// Wissel naar het beeld op plaats `pos`. Niet terwijl het actieve beeld rekent: de
    /// uitkomst zou bij het verkeerde beeld aankomen.
    pub fn edit_doc_switch(&mut self, pos: usize) -> bool {
        if pos == self.edit_docs.slot || pos >= self.edit_docs.count() || self.edit.working() {
            return false;
        }
        let j = self.edit_docs.parked_index(pos);
        std::mem::swap(&mut self.edit, &mut self.edit_docs.parked[j]);
        // het oude actieve beeld staat nu op j; terug naar zijn eigen plaats in de rij
        let old = self.edit_docs.parked.remove(j);
        let slot = self.edit_docs.slot;
        let at = if slot < pos { slot } else { slot - 1 };
        self.edit_docs.parked.insert(at, old);
        self.edit_docs.slot = pos;
        self.edit.dirty = true;
        true
    }

    /// Een leeg tabje erbij, rechts, en dat actief maken.
    pub fn edit_doc_new(&mut self) -> bool {
        if self.edit.working() {
            return false;
        }
        let fresh = EditState {
            icons: self.edit.icons.clone(),
            stf: self.edit.stf,
            ..Default::default()
        };
        let old = std::mem::replace(&mut self.edit, fresh);
        let slot = self.edit_docs.slot;
        self.edit_docs.parked.insert(slot, old);
        self.edit_docs.slot = self.edit_docs.count() - 1;
        true
    }

    /// Sluit het actieve beeld; het beeld ernaast wordt actief.
    pub fn edit_doc_close(&mut self) -> bool {
        if self.edit.working() {
            return false;
        }
        let d = &mut self.edit_docs;
        if d.parked.is_empty() {
            let icons = std::mem::take(&mut self.edit.icons);
            self.edit = EditState::default();
            self.edit.icons = icons;
            return true;
        }
        let next = if d.slot < d.parked.len() {
            d.parked.remove(d.slot)
        } else {
            d.slot -= 1;
            d.parked.remove(d.slot)
        };
        self.edit = next;
        self.edit.dirty = true;
        true
    }

    /// De bestanden van de andere open beelden (voor PixelMath en Combineren).
    pub fn edit_other_paths(&self) -> Vec<String> {
        self.edit_docs
            .parked
            .iter()
            .filter_map(|s| s.src.as_ref().map(|x| x.path.clone()))
            .collect()
    }
}

/// De rij tabjes boven het beeld. Alleen zichtbaar zodra er een beeld open is.
pub fn strip(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    if sh.edit.src.is_none() && sh.edit_docs.parked.is_empty() {
        return;
    }
    let busy = sh.edit.working();
    let n = sh.edit_docs.count();
    let slot = sh.edit_docs.slot;
    let mut go = None;
    let mut close = false;
    let mut new = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for pos in 0..n {
            let active = pos == slot;
            let s = if active {
                &sh.edit
            } else {
                &sh.edit_docs.parked[sh.edit_docs.parked_index(pos)]
            };
            let name = title(s);
            let short: String = if name.chars().count() > 28 {
                format!("{}…", name.chars().take(27).collect::<String>())
            } else {
                name.clone()
            };
            let steps = s.cursor;
            let text = if steps > 0 {
                format!("{short}  ·  {steps}")
            } else {
                short
            };
            let r = ui
                .add_enabled(
                    active || !busy,
                    egui::Button::new(RichText::new(text).size(12.5).color(if active {
                        p.ink
                    } else {
                        p.muted
                    }))
                    .selected(active),
                )
                .on_hover_text(match s.src.as_ref() {
                    Some(x) => format!(
                        "{}\n{}",
                        x.path,
                        tr!("{n} stap(pen) in de historie", n = steps)
                    ),
                    None => tr!("Nog geen beeld geopend").to_string(),
                })
                .on_disabled_hover_text(tr!(
                    "Wisselen kan zodra het rekenwerk van dit beeld klaar is"
                ));
            if r.clicked() && !active {
                go = Some(pos);
            }
            if active
                && ui
                    .add_enabled(!busy, egui::Button::new("×").small())
                    .on_hover_text(tr!("Dit beeld sluiten (de bestanden blijven staan)"))
                    .clicked()
            {
                close = true;
            }
        }
        if ui
            .add_enabled(!busy, egui::Button::new(tr!("+ Beeld")).small())
            .on_hover_text(tr!(
                "Nog een beeld openen naast dit; elk beeld houdt zijn eigen historie"
            ))
            .clicked()
        {
            new = true;
        }
    });
    if let Some(pos) = go {
        sh.edit_doc_switch(pos);
    }
    if close {
        sh.edit_doc_close();
    }
    if new {
        sh.edit_doc_new();
    }
    ui.add_space(6.0);
}
