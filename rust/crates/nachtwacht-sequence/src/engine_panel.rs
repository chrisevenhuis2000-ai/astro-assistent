//! Het flatpaneel tijdens de nacht: bij flats gaat de lamp vanzelf aan (en de klep dicht),
//! bij darks en bias gaat de klep dicht met de lamp uit. Zo hoeft er niemand bij te zijn.
//! Zonder paneel (of zonder lamp of klep) blijft het bij de vraag aan de gebruiker.

use nachtwacht_devices::{CoverState, FlatPanelStatus, LightState};
use nachtwacht_i18n::tr;

use super::{Flow, Runner, Step};

/// Wat het paneel nu voor de sequencer doet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum PanelMode {
    /// Niets: klep open, lamp uit (of geen paneel).
    #[default]
    Free,
    /// Lamp aan voor flats.
    Flat,
    /// Klep dicht, lamp uit, voor darks en bias.
    Dark,
}

impl Runner<'_> {
    fn panel_status(&self) -> Option<FlatPanelStatus> {
        self.rig
            .hub
            .snapshot()
            .flat_panel
            .and_then(|v| v.status)
            .filter(|_| {
                self.rig.hub.snapshot().flat_panel.is_some_and(|v| {
                    v.state.conn == nachtwacht_devices::manager::ConnState::Connected
                })
            })
    }

    /// Eén opdracht aan het paneel, met wachten. `false` = mislukt (staat in het logboek).
    fn panel_do(
        &mut self,
        what: String,
        f: impl FnOnce(
                &nachtwacht_devices::manager::DeviceHub,
                std::time::Duration,
                &nachtwacht_devices::manager::CancelToken,
            ) -> nachtwacht_devices::Result<()>
            + Send,
    ) -> Flow<bool> {
        let hub = self.rig.hub.clone();
        let timeout = self.rig.move_timeout;
        let r = self.blocking(|_| 1.0, move |c| f(&hub, timeout, c));
        self.control(false)?;
        match r {
            Ok(()) => Ok(true),
            Err(e) => {
                self.failed(
                    Step::FlatPanel,
                    tr!("doorgaan").as_ref(),
                    tr!("{w} mislukt: {e}", w = what, e = e.to_string()),
                );
                Ok(false)
            }
        }
    }

    /// Zet het paneel klaar voor flats: klep dicht (als die er is) en de lamp aan.
    /// `Ok(true)` = het paneel brandt; `Ok(false)` = geen paneel met lamp (of het lukte niet):
    /// dan vraagt de sequencer het zoals vroeger aan de gebruiker.
    pub(super) fn panel_for_flats(&mut self) -> Flow<bool> {
        if self.panel_mode == PanelMode::Flat {
            return Ok(true);
        }
        let Some(st) = self.panel_status() else {
            return Ok(false);
        };
        if st.light == LightState::NotPresent {
            return Ok(false);
        }
        self.started(
            Step::FlatPanel,
            tr!("Flatpaneel klaarzetten voor de flats").to_string(),
        );
        if st.cover != CoverState::NotPresent
            && st.cover != CoverState::Closed
            && !self.panel_do(tr!("Klep sluiten").to_string(), |h, t, c| {
                h.panel_cover_and_wait(false, t, c)
            })?
        {
            return Ok(false);
        }
        let pct = self.plan.options.flat_panel_pct.clamp(1, 100) as i32;
        let level = (st.max_brightness.max(1) * pct + 50) / 100;
        if !self.panel_do(tr!("Lamp aanzetten").to_string(), move |h, t, c| {
            h.panel_light_and_wait(Some(level.max(1)), t, c)
        })? {
            return Ok(false);
        }
        self.panel_mode = PanelMode::Flat;
        self.finished(
            Step::FlatPanel,
            tr!(
                "Flatpaneel aan op {p}% ({b} van {m})",
                p = pct,
                b = level.max(1),
                m = st.max_brightness
            ),
        );
        Ok(true)
    }

    /// Maak het donker voor darks en bias: lamp uit, klep dicht. `Ok(false)` = geen klep.
    pub(super) fn panel_for_darks(&mut self) -> Flow<bool> {
        if self.panel_mode == PanelMode::Dark {
            return Ok(true);
        }
        let Some(st) = self.panel_status() else {
            return Ok(false);
        };
        if st.cover == CoverState::NotPresent {
            return Ok(false);
        }
        self.started(Step::FlatPanel, tr!("Klep dicht voor de darks").to_string());
        if st.brightness > 0
            && !self.panel_do(tr!("Lamp uitzetten").to_string(), |h, t, c| {
                h.panel_light_and_wait(None, t, c)
            })?
        {
            return Ok(false);
        }
        if st.cover != CoverState::Closed
            && !self.panel_do(tr!("Klep sluiten").to_string(), |h, t, c| {
                h.panel_cover_and_wait(false, t, c)
            })?
        {
            return Ok(false);
        }
        self.panel_mode = PanelMode::Dark;
        self.finished(Step::FlatPanel, tr!("Klep dicht, lamp uit").to_string());
        Ok(true)
    }

    /// Geef de telescoop weer vrij: lamp uit en klep open. Doet niets als de sequencer het
    /// paneel niet zelf heeft gezet.
    pub(super) fn panel_release(&mut self) -> Flow {
        if self.panel_mode == PanelMode::Free {
            return Ok(());
        }
        self.panel_mode = PanelMode::Free;
        let Some(st) = self.panel_status() else {
            return Ok(());
        };
        if st.brightness > 0 || matches!(st.light, LightState::Ready | LightState::NotReady) {
            self.panel_do(tr!("Lamp uitzetten").to_string(), |h, t, c| {
                h.panel_light_and_wait(None, t, c)
            })?;
        }
        if st.cover != CoverState::NotPresent && st.cover != CoverState::Open {
            self.panel_do(tr!("Klep openen").to_string(), |h, t, c| {
                h.panel_cover_and_wait(true, t, c)
            })?;
        }
        self.info(tr!("Flatpaneel uit, klep open").to_string());
        Ok(())
    }

    /// Na de nacht: de lamp uit, maar de klep blijft dicht als hij dicht is (stof en dauw).
    pub(super) fn panel_off_at_end(&mut self) {
        if self.panel_mode != PanelMode::Flat {
            return;
        }
        self.panel_mode = PanelMode::Dark;
        let hub = self.rig.hub.clone();
        let timeout = self.rig.move_timeout;
        let r = self.blocking(|_| 1.0, move |c| hub.panel_light_and_wait(None, timeout, c));
        match r {
            Ok(()) => self.info(tr!("Flatpaneel uit").to_string()),
            Err(e) => self.warn(tr!(
                "Het flatpaneel ging niet uit: {e}. Zet het zelf uit.",
                e = e.to_string()
            )),
        }
    }
}
