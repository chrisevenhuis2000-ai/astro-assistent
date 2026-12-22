//! De route van een oefennacht: de stappen in de volgorde van een echte avond. Of een stap
//! klaar is, leest de app af aan de opstelling zelf (staat de camera scherp, klopt de poolas,
//! geleidt PHD2); er valt niets af te vinken. Elke stap kan ook worden voorgedaan.

use eframe::egui;
use nachtwacht_core::catalog::Target;
use nachtwacht_core::clock;
use nachtwacht_devices::phd2::AppState;
use nachtwacht_devices::sim::{SimFlat, World};
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use nachtwacht_sequence::flats::FlatPhase;
use nachtwacht_sequence::model::{
    CaptureSet, DarkSession, EndActions, NightPlan, Target as SeqTarget, TargetBlock,
};
use nachtwacht_sequence::Outcome;
use nachtwacht_sequence::ResumeMode;

use crate::devices::platesolve::CentreTarget;
use crate::{Page, Shared};

/// Zo goed (boogminuten) moet de poolas staan.
pub const POLAR_OK_ARCMIN: f64 = 5.0;
/// Hoogstens zo groot (micrometer) is de onscherpte van een scherp beeld.
const FOCUS_OK_UM: f64 = 14.0;
/// Zo dicht (graden) bij het doel is gecentreerd.
const CENTRE_OK_DEG: f64 = 0.12;
/// Zoveel beelden lang blijft de pagina bij de kaart van een stap.
const JUMP_FRAMES: u8 = 6;
/// Zoveel lights maken een sequentie.
const MIN_FRAMES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Connect,
    Unpark,
    Focus,
    Polar,
    Centre,
    Guide,
    Test,
    Sequence,
    Flats,
    Stack,
    Finish,
}

impl Step {
    pub const ALL: [Step; 11] = [
        Step::Connect,
        Step::Unpark,
        Step::Focus,
        Step::Polar,
        Step::Centre,
        Step::Guide,
        Step::Test,
        Step::Sequence,
        Step::Flats,
        Step::Stack,
        Step::Finish,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Step::Connect => tr!("Apparatuur verbinden"),
            Step::Unpark => tr!("Montering laten volgen"),
            Step::Focus => tr!("Scherpstellen"),
            Step::Polar => tr!("Poolas uitlijnen"),
            Step::Centre => tr!("Doel in beeld"),
            Step::Guide => tr!("Geleiden starten"),
            Step::Test => tr!("Proefopname"),
            Step::Sequence => tr!("De nacht laten lopen"),
            Step::Flats => tr!("Flats maken"),
            Step::Stack => tr!("Stapelen"),
            Step::Finish => tr!("Eindbeeld bewerken"),
        }
    }

    /// Waarom je dit doet.
    pub fn why(self) -> &'static str {
        match self {
            Step::Connect => tr!("Zonder verbinding kan de app niets aansturen."),
            Step::Unpark => tr!(
                "De hemel draait: alleen een montering die meedraait houdt sterren op hun plek."
            ),
            Step::Focus => tr!("Een beetje onscherpte kost je de zwakste sterren en alle details."),
            Step::Polar => tr!(
                "Staat de poolas scheef, dan draait het beeld langzaam weg en worden sterren streepjes."
            ),
            Step::Centre => tr!(
                "Richten zit er vaak een halve graad naast. Plate solving leest de sterren en corrigeert."
            ),
            Step::Guide => tr!(
                "De worm van de montering is nooit perfect. PHD2 volgt een ster en stuurt bij."
            ),
            Step::Test => tr!(
                "Eén opname laat zien of scherpte, kader en volgen kloppen voordat de nacht begint."
            ),
            Step::Sequence => tr!(
                "Veel opnames achter elkaar, met ditheren ertussen: zo komt het zwakke licht boven de ruis."
            ),
            Step::Flats => tr!(
                "Een foto van een egaal vlak legt stof en donkere hoeken vast, zodat ze eruit gerekend worden."
            ),
            Step::Stack => tr!(
                "Alle opnames samen, op de sterren uitgelijnd: de ruis daalt, het doel blijft."
            ),
            Step::Finish => tr!("Het gestapelde beeld is nog donker en vlak. Hier haal je het tevoorschijn."),
        }
    }

    /// Wat je ervoor doet, met de namen van de knoppen.
    pub fn how(self) -> &'static str {
        match self {
            Step::Connect => tr!(
                "Klik op het tabblad Apparatuur bij montering, camera en focuser op Verbinden."
            ),
            Step::Unpark => tr!(
                "Kies bij de montering Ontparkeren en zet Volgen aan."
            ),
            Step::Focus => tr!(
                "Start bij de camera de scherpstelhulp of de autofocus. Draaien kan ook met de hand, aan de virtuele telescoop."
            ),
            Step::Polar => tr!(
                "Zet bij Pooluitlijning het beginpunt op kies, want de telescoop wijst nu nog naar de pool, en start de meting. Draai daarna aan de knoppen van de virtuele telescoop tot de fout onder 5′ is, en klik op Klaar."
            ),
            Step::Centre => tr!(
                "Zoek het doel op bij de montering, onder Richten, en kies Richten en centreren."
            ),
            Step::Guide => tr!(
                "Verbind PHD2 in de kaart Geleiden en klik op Geleiden. Hij kiest een ster en kalibreert zelf."
            ),
            Step::Test => tr!("Neem bij de camera één opname van 30 seconden."),
            Step::Sequence => tr!(
                "In Sequentie staat een oefenplan klaar. Bekijk de controle, start de nacht en zet het tempo op 60×. Vraagt hij om af te dekken voor de darks, klik dan op Gedaan: de dop gaat er vanzelf op."
            ),
            Step::Flats => tr!(
                "Zet bij de virtuele telescoop het flatpaneel ervoor en start de flats-assistent bij Apparatuur."
            ),
            Step::Stack => tr!(
                "Kies in Stapelen de nachtmap, laat hem doorzoeken en start het stapelen."
            ),
            Step::Finish => tr!(
                "Open het resultaat in Bewerken en pas minstens één stap toe, bijvoorbeeld een stretch."
            ),
        }
    }

    pub fn page(self) -> Page {
        match self {
            Step::Polar => Page::Polar,
            Step::Sequence => Page::Sequence,
            Step::Stack => Page::Stack,
            Step::Finish => Page::Edit,
            _ => Page::Devices,
        }
    }

    pub fn page_label(self) -> &'static str {
        match self {
            Step::Polar => tr!("Naar Pooluitlijning"),
            Step::Sequence => tr!("Naar Sequentie"),
            Step::Stack => tr!("Naar Stapelen"),
            Step::Finish => tr!("Naar Bewerken"),
            _ => tr!("Naar Apparatuur"),
        }
    }
}

/// Een voorgedane stap in twee delen: dit wacht nog op het eerste deel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    /// PHD2 verbindt; daarna geleiden.
    Guide,
    /// PHD2 verbindt (als dat nog niet zo was); daarna de sequentie.
    Sequence,
    /// De nachtmap wordt doorzocht; daarna stapelen.
    Stack,
    /// Het beeld wordt geladen; daarna de standaardafwerking.
    Finish,
}

/// Het voorbeeldplan van een oefennacht: een doel, en darks aan het eind.
pub fn example_plan(t: &Target) -> NightPlan {
    let name = tr!("Oefennacht {a}", a = t.name.clone());
    let mut block = TargetBlock::new(SeqTarget::new(&t.name, t.ra_h, t.dec_d))
        .set(CaptureSet::lights(120.0, 16).iso(800));
    block.options.dither_every = Some(2);
    NightPlan::builder(&name)
        .block(block)
        .end(EndActions {
            darks: Some(DarkSession {
                per_combination: 8,
                bias: 8,
                ..DarkSession::default()
            }),
            ..EndActions::default()
        })
        .build()
}

/// Onscherpte nu, micrometer op de sensor.
pub fn blur_um(w: &World) -> f64 {
    let c = w.config();
    (w.focuser_real_position() - w.best_focus()).abs() * c.focus_step_um * c.aperture_mm
        / c.focal_length_mm.max(1.0)
}

/// Totale fout van de poolas, boogminuten.
pub fn polar_total(w: &World) -> f64 {
    let (alt, az) = w.polar_error_arcmin();
    alt.hypot(az * w.config().lat_deg.to_radians().cos())
}

impl Shared {
    fn mount_ready(&self) -> bool {
        self.devices
            .snap
            .mount
            .as_ref()
            .and_then(|m| m.status.as_ref())
            .is_some_and(|s| s.tracking && !s.parked)
    }

    fn on_target(&self, w: &World, t: &Target) -> bool {
        let p = w.true_pointing();
        nachtwacht_solve::coords::separation_deg(
            p.ra2000_deg,
            p.dec2000_deg,
            t.ra_h * 15.0,
            t.dec_d,
        ) < CENTRE_OK_DEG
    }

    /// Ga naar de pagina van een stap; op Apparatuur meteen naar de goede kaart.
    pub fn practice_goto(&mut self, s: Step) {
        if let Some(pr) = &mut self.practice {
            pr.jump = Some((s, JUMP_FRAMES));
        }
        self.goto = Some(s.page());
    }

    /// Boven een kaart: rol hierheen als de route om een van deze stappen vroeg.
    pub fn practice_jump(&mut self, ui: &egui::Ui, steps: &[Step]) {
        let Some(pr) = &mut self.practice else { return };
        // een paar beelden lang: de kaarten erboven krijgen pas na het eerste beeld hun hoogte
        let Some((step, left)) = pr.jump else { return };
        if steps.contains(&step) {
            pr.jump = (left > 1).then(|| (step, left - 1));
            ui.scroll_to_cursor_animation(
                Some(egui::Align::TOP),
                egui::style::ScrollAnimation::none(),
            );
            ui.ctx().request_repaint();
        }
    }

    /// Is deze stap nu gelukt?
    fn step_done(&self, s: Step) -> bool {
        let Some(pr) = &self.practice else {
            return false;
        };
        let d = &self.devices;
        let w = World::shared();
        let had = |x: Step| pr.done[x as usize];
        match s {
            Step::Connect => [DeviceKind::Mount, DeviceKind::Camera, DeviceKind::Focuser]
                .iter()
                .all(|k| d.connected(*k)),
            Step::Unpark => d.connected(DeviceKind::Mount) && self.mount_ready(),
            Step::Focus => {
                // wie langs het scherpe punt schuift, is er nog niet
                had(Step::Connect)
                    && !d.focus.af.running
                    && !d
                        .snap
                        .focuser
                        .as_ref()
                        .is_some_and(|f| f.status.as_ref().is_some_and(|s| s.moving))
                    && blur_um(&w) < FOCUS_OK_UM
            }
            Step::Polar => had(Step::Connect) && polar_total(&w) < POLAR_OK_ARCMIN,
            Step::Centre => {
                // elk doel uit de lijst telt: je mag ook je eigen doel kiezen
                self.mount_ready()
                    && !d.solve.busy()
                    && !d
                        .snap
                        .mount
                        .as_ref()
                        .is_some_and(|m| m.status.as_ref().is_some_and(|s| s.slewing))
                    && (self.on_target(&w, &pr.target)
                        || d.mount.target.as_ref().is_some_and(|t| {
                            let t = Target {
                                ra_h: t.ra_h,
                                dec_d: t.dec,
                                ..pr.target.clone()
                            };
                            self.on_target(&w, &t)
                        }))
            }
            Step::Guide => d.guide.connected() && d.guide.status.state == AppState::Guiding,
            Step::Test => {
                had(Step::Centre)
                    && d.cam
                        .processed
                        .as_ref()
                        .is_some_and(|p| p.light && p.exposure_s >= 10.0)
            }
            Step::Sequence => self.seq.run.as_ref().is_some_and(|r| {
                !r.is_demo()
                    && !r.running()
                    && r.snap.blocks.iter().map(|b| b.frames).sum::<usize>() >= MIN_FRAMES
                    && matches!(r.snap.outcome, Some(Outcome::Completed | Outcome::Stopped))
            }),
            Step::Flats => d
                .flats
                .snap
                .as_ref()
                .is_some_and(|f| f.phase == FlatPhase::Done),
            Step::Stack => {
                self.stack.outcome.is_some()
                    || self
                        .auto
                        .report
                        .as_ref()
                        .is_some_and(|r| !r.targets.is_empty())
            }
            Step::Finish => had(Step::Stack) && !self.edit.workflow().stappen.is_empty(),
        }
    }

    /// Vink af wat gelukt is.
    pub(super) fn practice_check(&mut self) {
        for s in Step::ALL {
            let done = self.practice.as_ref().is_some_and(|p| p.done[s as usize]);
            if done || !self.step_done(s) {
                continue;
            }
            match s {
                Step::Flats => World::shared().set_flat(None),
                // na de darks gaat de dop er weer af, en de tijd weer gewoon
                Step::Sequence => {
                    World::shared().set_lens_cap(false);
                    clock::set_rate(1.0);
                }
                _ => {}
            }
            if let Some(pr) = &mut self.practice {
                pr.done[s as usize] = true;
                pr.note(tr!("Klaar: {a}", a = s.title()));
            }
        }
    }

    /// Testhaak `vanzelf`: elke stap één keer voordoen, in volgorde.
    pub(super) fn practice_auto(&mut self, ctx: &egui::Context) {
        let Some(pr) = &self.practice else { return };
        let (Some(next), Some(cur)) = (pr.auto, pr.current()) else {
            return;
        };
        if cur as usize >= next && self.practice_can_show(cur).is_ok() {
            eprintln!(
                "oefenen: {} · {}",
                clock::now().format("%H:%M:%S"),
                cur.title()
            );
            if let Some(pr) = &mut self.practice {
                pr.auto = Some(cur as usize + 1);
            }
            self.practice_show(ctx, cur);
        }
    }

    /// Loopt er nu iets waar een stap op wacht?
    pub fn practice_working(&self) -> bool {
        self.busy_work().is_some()
            || self.devices.solve.busy()
            || self.practice.as_ref().is_some_and(|p| p.waiting())
    }

    /// Kan deze stap nu worden voorgedaan? Zo niet: waarom niet.
    pub fn practice_can_show(&self, s: Step) -> Result<(), &'static str> {
        let Some(pr) = &self.practice else {
            return Err("");
        };
        if s != Step::Connect && !pr.done[Step::Connect as usize] {
            return Err(tr!("Verbind eerst de apparatuur."));
        }
        if matches!(s, Step::Centre | Step::Guide | Step::Test | Step::Sequence)
            && !self.mount_ready()
        {
            return Err(tr!("Laat eerst de montering volgen."));
        }
        if matches!(s, Step::Centre | Step::Test | Step::Sequence) && !pr.done[Step::Focus as usize]
        {
            return Err(tr!("Stel eerst scherp."));
        }
        if s == Step::Stack && !pr.done[Step::Sequence as usize] {
            return Err(tr!("Laat eerst de nacht lopen."));
        }
        if s == Step::Finish && self.practice_result().is_none() {
            return Err(tr!("Stapel eerst de opnames."));
        }
        if self.practice_working() {
            return Err(tr!("Er loopt nog iets."));
        }
        Ok(())
    }

    /// Het gestapelde beeld van deze oefening.
    fn practice_result(&self) -> Option<std::path::PathBuf> {
        self.stack.result.clone().or_else(|| {
            let r = self.auto.report.as_ref()?;
            r.targets.first().map(|t| t.1.stack.clone())
        })
    }

    /// Doe een stap voor.
    pub fn practice_show(&mut self, ctx: &egui::Context, s: Step) {
        if self.practice_can_show(s).is_err() {
            return;
        }
        let w = World::shared();
        let Some(target) = self.practice.as_ref().map(|p| p.target.clone()) else {
            return;
        };
        let mut wait = None;
        match s {
            Step::Connect => {
                self.dev_ensure_loaded();
                for k in [DeviceKind::Mount, DeviceKind::Camera, DeviceKind::Focuser] {
                    self.dev_connect(k);
                }
            }
            Step::Unpark => {
                let hub = self.dev_hub();
                hub.unpark();
                hub.set_tracking(true);
            }
            Step::Focus => w.turn_focus(w.best_focus() - w.focuser_real_position()),
            Step::Polar => w.set_polar_error_arcmin(0.8, -0.6),
            Step::Centre => {
                self.devices
                    .mount
                    .set_target(target.name.clone(), target.ra_h, target.dec_d);
                self.solve_centre(
                    ctx,
                    CentreTarget {
                        name: target.name,
                        ra_h: target.ra_h,
                        dec: target.dec_d,
                    },
                );
            }
            Step::Guide => {
                self.guide_connect(ctx);
                wait = Some(Pending::Guide);
            }
            Step::Test => {
                let c = &mut self.devices.cam;
                c.seconds = 30.0;
                c.light = true;
                c.crop_pct = 100;
                c.bin = 1;
                if c.object.is_empty() {
                    c.object = target.name;
                }
                self.cam_expose();
            }
            Step::Sequence => {
                self.seq_load();
                self.guide_connect(ctx);
                wait = Some(Pending::Sequence);
                self.goto = Some(Page::Sequence);
            }
            Step::Flats => {
                w.set_lens_cap(false);
                w.set_flat(Some(SimFlat::default()));
                let mut o = self.flats_options();
                o.count = 12;
                o.calibration_count = 8;
                o.ask_cover = false;
                if o.target.is_empty() {
                    o.target = target.name;
                }
                self.flats_start(o);
            }
            Step::Stack => {
                self.stack.dir = self.flats_night_dir().display().to_string();
                self.stack_scan(ctx);
                wait = Some(Pending::Stack);
                self.goto = Some(Page::Stack);
            }
            Step::Finish => {
                if let Some(r) = self.practice_result() {
                    self.edit.path = r.display().to_string();
                    self.edit_open(ctx);
                    wait = Some(Pending::Finish);
                    self.goto = Some(Page::Edit);
                }
            }
        }
        if let Some(pr) = &mut self.practice {
            pr.pending = wait;
        }
    }

    /// Het tweede deel van een voorgedane stap, zodra het eerste klaar is.
    pub(super) fn practice_pending(&mut self, ctx: &egui::Context) {
        let Some(what) = self.practice.as_ref().and_then(|p| p.pending) else {
            return;
        };
        // Some(true): doen; Some(false): mislukt, laat maar; None: nog wachten
        let ready = match what {
            Pending::Guide | Pending::Sequence => {
                let g = &self.devices.guide;
                if g.setup.as_ref().is_some_and(|s| s.1) {
                    Some(false)
                } else {
                    (g.connected() && !g.setup_busy).then_some(true)
                }
            }
            Pending::Stack => {
                if self.stack.error.is_some() {
                    Some(false)
                } else {
                    (!self.stack.scanning && self.stack.plan.is_some()).then_some(true)
                }
            }
            Pending::Finish => {
                (!self.edit.busy && !self.edit.working()).then(|| self.edit.current().is_some())
            }
        };
        let Some(go) = ready else { return };
        if let Some(pr) = &mut self.practice {
            pr.pending = None;
        }
        if !go {
            return;
        }
        match what {
            Pending::Guide => self.guide_begin(ctx),
            Pending::Sequence => {
                clock::set_rate(60.0);
                self.seq_start(ctx, ResumeMode::Fresh);
            }
            Pending::Stack => self.stack_run(ctx),
            Pending::Finish => {
                self.edit_replay(ctx, nachtwacht_imaging::workflow::Workflow::standard(false))
            }
        }
    }

    /// Iets wat nu niet klopt aan de opstelling en dat je in het echt ook zou vergeten.
    pub fn practice_hint(&self) -> Option<&'static str> {
        self.practice.as_ref()?;
        let c = World::shared().config();
        let lights = self.seq.run.as_ref().is_some_and(|r| {
            r.running() && r.snap.state == nachtwacht_sequence::RunState::Exposing
                // bij darks en bias hoort de dop er juist op
                && r.snap.set.as_deref().is_some_and(|s| s.starts_with("LIGHT"))
        });
        if c.lens_cap && (lights || self.devices.solve.busy()) {
            Some(tr!("De dop zit nog op de telescoop: de camera ziet niets."))
        } else if c.flat.is_some() && (lights || self.devices.solve.busy()) {
            Some(tr!("Het flatpaneel staat nog voor de telescoop."))
        } else if c.bahtinov.is_some() && lights {
            Some(tr!("Het Bahtinov-masker zit er nog op."))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_devices::sim::SimConfig;

    #[test]
    fn every_step_has_its_place_and_text() {
        for (i, s) in Step::ALL.into_iter().enumerate() {
            assert_eq!(s as usize, i);
            assert!(!s.title().is_empty() && !s.why().is_empty() && !s.how().is_empty());
        }
    }

    #[test]
    fn example_plan_is_a_real_night() {
        let t = &nachtwacht_core::catalog::targets()[0];
        let p = example_plan(t);
        assert_eq!(p.blocks.len(), 1);
        assert!(p.blocks[0].options.guide && p.blocks[0].options.centre);
        assert!(p.end.darks.is_some() && !p.end.notify_mail && !p.end.process);
        // op dezelfde manier terug te lezen
        let j = serde_json::to_string(&p).unwrap();
        assert_eq!(serde_json::from_str::<NightPlan>(&j).unwrap(), p);
    }

    #[test]
    fn focus_and_polar_measures_follow_the_world() {
        let w = World::new(SimConfig {
            focuser_start: 24_000,
            polar_error_arcmin: (12.0, 0.0),
            ..SimConfig::default()
        });
        assert!(blur_um(&w) > 100.0 && polar_total(&w) > 10.0);
        w.turn_focus(w.best_focus() - w.focuser_real_position());
        w.set_polar_error_arcmin(0.8, -0.6);
        assert!(blur_um(&w) < 1.0 && polar_total(&w) < POLAR_OK_ARCMIN);
    }
}
