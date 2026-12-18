//! Extra's in het procespaneel van de stappen die meer nodig hebben dan schuifjes: meten
//! bij de fotometrische kleurkalibratie (met de grafiek van instrument- tegen
//! cataloguskleur), steunpunten bij de gradiënt, de gemeten PSF bij deconvolutie, wat NLM
//! deed, en de sterrenlaag bij sterren weg/terug.

use super::console::Level;
use super::params::hint;
use super::{load_full, EditMsg, Overlay};
use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, pos2, vec2, Align2, FontId, Rect, RichText, Stroke, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::pcc;
use nachtwacht_imaging::workflow::{
    gradient_samples, FlowState, Kind, Step, StepInfo, WhiteRef, Workflow, MIN_DECONV_FWHM,
};
use std::sync::atomic::Ordering;

/// Invoer en uitkomst van "Meten" (kleurkalibratie).
#[derive(Default)]
pub struct PccPanel {
    pub ra: String,
    pub dec: String,
    pub focal: String,
    pub pixel: String,
    /// Velden zijn al gevuld (header of instellingen).
    pub prefilled: bool,
    /// Waar de velden vandaan kwamen (om te tonen).
    pub pos_source: String,
    pub optics_source: String,
    pub running: bool,
    pub result: Option<PccMeasurement>,
    pub error: Option<String>,
}

/// Een gedane meting, met de gegevens voor de grafiek.
#[derive(Debug, Clone)]
pub struct PccMeasurement {
    pub factors: [f32; 3],
    pub used: usize,
    pub points: Vec<pcc::ColorPoint>,
    pub fit_b: (f64, f64),
    pub fit_r: (f64, f64),
    pub scatter: [f32; 2],
    pub white: (f64, f64),
    pub solved: usize,
    pub arcsec_px: f64,
    pub rotation: f64,
    pub rms_px: f64,
    pub catalogue: usize,
}

/// Getal met punt of komma.
fn num(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok()
}

/// RA in graden, of als uren "uu mm ss" / "uu:mm:ss".
fn parse_ra(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.contains([' ', ':', 'h']) {
        pcc::sexagesimal(t).map(|h| h * 15.0)
    } else {
        num(t)
    }
}

fn parse_dec(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.contains([' ', ':', 'd', '°']) {
        pcc::sexagesimal(t)
    } else {
        num(t)
    }
}

/// Witreferentie (B−V, r'−V) van een kleurkalibratiestap.
fn white_of(step: &Step) -> (f64, f64) {
    match step {
        Step::Kleurkalibratie {
            wit: WhiteRef::Eigen,
            wit_bv,
            wit_rv,
            ..
        } => (*wit_bv as f64, *wit_rv as f64),
        _ => pcc::WHITE_SUN,
    }
}

impl Shared {
    /// Vul de meetvelden één keer: positie en optiek uit de header, anders uit Instellingen.
    pub fn edit_pcc_prefill(&mut self) {
        if !self.edit.pcc.prefilled {
            if let Some(src) = &self.edit.src {
                let optics = self.settings.optics();
                let pc = &mut self.edit.pcc;
                pc.prefilled = true;
                match src.center {
                    Some((ra, dec)) => {
                        pc.ra = format!("{ra:.4}");
                        pc.dec = format!("{dec:+.4}");
                        pc.pos_source = tr!("uit de FITS-header").into();
                    }
                    None => pc.pos_source = tr!("niet in de header: vul in").into(),
                }
                let (f, px) = src.optics;
                pc.focal = format!("{:.0}", f.unwrap_or(optics.focal_length_mm));
                pc.pixel = format!("{:.2}", px.unwrap_or(optics.pixel_um));
                pc.optics_source = if f.is_some() && px.is_some() {
                    tr!("uit de FITS-header").into()
                } else {
                    tr!("uit Instellingen (uitrusting)").into()
                };
            }
        }
    }

    /// Start de fotometrische meting op het volle beeld, op de huidige plek in de historie.
    pub fn edit_pcc_measure(&mut self, ctx: &egui::Context) {
        self.edit_pcc_prefill();
        let s = &mut self.edit;
        let Some(src) = &s.src else { return };
        if s.pcc.running {
            return;
        }
        let fail = |s: &mut super::EditState, e: String| {
            s.console.log(Level::Error, e.clone());
            s.pcc.error = Some(e);
        };
        let (Some(ra), Some(dec)) = (parse_ra(&s.pcc.ra), parse_dec(&s.pcc.dec)) else {
            let e = tr!("Geen beeldpositie: de FITS-header heeft geen RA/Dec. Vul het beeldmidden in (RA in graden of uu mm ss, Dec in graden).").to_string();
            fail(s, e);
            return;
        };
        let (Some(focal), Some(pixel)) = (num(&s.pcc.focal), num(&s.pcc.pixel)) else {
            let e = tr!("Vul brandpuntsafstand (mm) en pixelgrootte (µm) in voor de pixelschaal.")
                .to_string();
            fail(s, e);
            return;
        };
        if focal <= 0.0 || pixel <= 0.0 || !(0.0..360.0).contains(&ra) || dec.abs() > 90.0 {
            fail(s, tr!("Ongeldige positie of optiek.").to_string());
            return;
        }
        let path = src.path.clone();
        let full = s.full.clone();
        let tasks = Workflow::new(s.hist[..s.cursor].iter().map(|e| e.task.clone()).collect());
        let white = white_of(&s.draft);
        let field = pcc::Field {
            ra,
            dec,
            scale: pcc::pixel_scale(focal, pixel),
        };
        s.pcc.running = true;
        s.pcc.error = None;
        s.cancel.store(false, Ordering::Relaxed);
        s.console.log(
            Level::Info,
            tr!(
                "Kleurkalibratie meten: RA {a}°, Dec {a2}°, {a3}″/px…",
                a = format!("{ra:.4}"),
                a2 = format!("{dec:+.4}"),
                a3 = format!("{:.2}", field.scale)
            ),
        );
        let cancel = s.cancel.clone();
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        self.edit_spawn(ctx, move || {
            let say = |m: String| {
                let _ = tx.send(Msg::Edit(EditMsg::Progress(m.clone())));
                let _ = tx.send(Msg::Edit(EditMsg::Log(Level::Info, m)));
                c2.request_repaint();
            };
            EditMsg::PccMeasured(measure(path, full, tasks, field, white, &cancel, say))
        });
    }

    pub fn edit_pcc_measured(&mut self, res: Result<PccMeasurement, String>) {
        let s = &mut self.edit;
        s.pcc.running = false;
        s.message = None;
        match res {
            Ok(m) => {
                if let Step::Kleurkalibratie {
                    factoren,
                    sterren,
                    gekoppeld,
                    spreiding,
                    ..
                } = &mut s.draft
                {
                    *factoren = m.factors;
                    *sterren = m.used;
                    *gekoppeld = m.points.len();
                    *spreiding = m.scatter;
                }
                s.console.log(
                    Level::Ok,
                    tr!(
                        "Kleurkalibratie gemeten: R×{r} G×{g} B×{b}, {n} van {n2} sterren",
                        r = format!("{:.3}", m.factors[0]),
                        g = format!("{:.3}", m.factors[1]),
                        b = format!("{:.3}", m.factors[2]),
                        n = m.used,
                        n2 = m.points.len()
                    ),
                );
                s.pcc.result = Some(m);
                s.pcc.error = None;
                s.touch();
            }
            Err(e) => {
                s.console.log(Level::Error, e.clone());
                s.pcc.error = Some(e);
            }
        }
    }

    /// Meet de PSF op het hele beeld (volle resolutie, op de huidige plek in de historie) en
    /// zet de uitkomst als handmatige PSF in de stap. Zo gebruikt een preview dezelfde PSF
    /// als het opslaan, ook als er in het previewstukje weinig sterren staan.
    pub fn edit_psf_measure(&mut self, ctx: &egui::Context) {
        let s = &mut self.edit;
        let Some(src) = &s.src else { return };
        if s.psf_running {
            return;
        }
        let path = src.path.clone();
        let full = s.full.clone();
        let tasks = Workflow::new(s.hist[..s.cursor].iter().map(|e| e.task.clone()).collect());
        s.psf_running = true;
        s.cancel.store(false, Ordering::Relaxed);
        s.console
            .log(Level::Info, tr!("PSF meten op het hele beeld…"));
        let cancel = s.cancel.clone();
        self.edit_spawn(ctx, move || {
            let run = || -> Result<(f32, Option<f32>, usize), String> {
                let img = match full {
                    Some(a) => (*a).clone(),
                    None => load_full(&path)?,
                };
                let img = if tasks.stappen.is_empty() {
                    img
                } else {
                    tasks
                        .run_with(&img, FlowState::new(true), 1.0, Some(&cancel), |_, _, _| {})?
                        .0
                };
                let psf = nachtwacht_imaging::deconv::measure_psf(&img).ok_or_else(|| {
                    tr!("PSF meten mislukt: te weinig geschikte (ronde, onverzadigde, losse) sterren in het beeld.").to_string()
                })?;
                Ok((psf.fwhm(), psf.beta(), psf.stars_used()))
            };
            EditMsg::PsfMeasured(run())
        });
    }

    pub fn edit_psf_measured(&mut self, res: Result<(f32, Option<f32>, usize), String>) {
        let s = &mut self.edit;
        s.psf_running = false;
        match res {
            Ok((f, b, n)) => {
                if let Step::Deconvolutie {
                    psf_automatisch,
                    fwhm,
                    beta,
                    ..
                } = &mut s.draft
                {
                    *psf_automatisch = false;
                    *fwhm = (f * 100.0).round() / 100.0;
                    if let Some(b) = b {
                        *beta = (b * 100.0).round() / 100.0;
                    }
                }
                s.console.log(
                    Level::Ok,
                    tr!(
                        "PSF gemeten aan {n} sterren: FWHM {a} px{a2}; ingevuld als handmatige PSF",
                        n = n,
                        a = format!("{f:.2}"),
                        a2 = b.map(|b| format!(", β {b:.2}")).unwrap_or_default()
                    ),
                );
                s.touch();
            }
            Err(e) => {
                s.console.log(Level::Error, e.clone());
                s.message = Some((e, true));
            }
        }
    }

    /// Kies steunpunten automatisch op het huidige beeld (in de achtergrond).
    pub fn edit_auto_samples(&mut self, ctx: &egui::Context) {
        let s = &self.edit;
        let (
            Some((cur, _)),
            Step::GradientPunten {
                per_rij,
                tolerantie,
                vakgrootte,
                ..
            },
        ) = (s.current(), &s.draft)
        else {
            return;
        };
        let (img, per_rij, tolerantie, vakgrootte) =
            (cur.clone(), *per_rij, *tolerantie, *vakgrootte);
        self.edit_spawn(ctx, move || {
            let pts = gradient_samples(&img, &[], true, per_rij, tolerantie, vakgrootte);
            EditMsg::Samples(Ok(pts.iter().map(|p| [p.x, p.y]).collect()))
        });
    }

    pub fn edit_samples(&mut self, res: Result<Vec<[f32; 2]>, String>) {
        let s = &mut self.edit;
        match res {
            Ok(v) => {
                if let Step::GradientPunten {
                    punten,
                    automatisch,
                    ..
                } = &mut s.draft
                {
                    s.console.log(
                        Level::Ok,
                        tr!(
                            "{a} steunpunten geplaatst; klik om te wijzigen",
                            a = v.len()
                        ),
                    );
                    *punten = v;
                    *automatisch = false;
                    s.touch();
                }
            }
            Err(e) => s.console.log(Level::Error, e),
        }
    }
}

/// De meting zelf (achtergronddraad): volle beeld laden, de stappen tot hier, catalogus,
/// plate solve en kleur.
fn measure(
    path: String,
    full: Option<std::sync::Arc<nachtwacht_imaging::Image>>,
    tasks: Workflow,
    field: pcc::Field,
    white: (f64, f64),
    cancel: &std::sync::atomic::AtomicBool,
    say: impl Fn(String),
) -> Result<PccMeasurement, String> {
    say(tr!("Kleurkalibratie: volle resolutie laden…").into());
    let img = match full {
        Some(a) => (*a).clone(),
        None => load_full(&path)?,
    };
    let (img, st) = if tasks.stappen.is_empty() {
        (img, FlowState::new(true))
    } else {
        tasks.run_with(&img, FlowState::new(true), 1.0, Some(cancel), |i, n, t| {
            say(tr!(
                "Kleurkalibratie: stap {a} van {n} op volle resolutie, {a2}…",
                a = i + 1,
                n = n,
                a2 = t.summary()
            ))
        })?
    };
    if !st.linear {
        return Err(tr!("Kleurkalibratie hoort op lineaire data: het beeld is op dit punt al gestretcht. Zet de stap vóór de stretch (klik eerder in de historie).").into());
    }
    if img.channels != 3 {
        return Err(tr!("Kleurkalibratie vraagt een kleurenbeeld (RGB).").into());
    }
    let diag = ((img.width.pow(2) + img.height.pow(2)) as f64).sqrt();
    let radius = diag / 2.0 * field.scale / 3600.0 * 1.2;
    say(tr!(
        "Kleurkalibratie: APASS-sterren ophalen (straal {a}°)…",
        a = format!("{radius:.2}")
    ));
    let apass = nachtwacht_core::apass::fetch(field.ra, field.dec, radius, 15.0).map_err(|e| {
        if std::env::var_os("NACHTWACHT_OFFLINE").is_some() {
            tr!("Offline (NACHTWACHT_OFFLINE): de sterrencatalogus kan niet worden opgehaald. Meten vraagt één keer internet; daarna werkt de stap offline.").to_string()
        } else {
            tr!(
                "Geen verbinding met de sterrencatalogus (APASS via VizieR). Controleer de internetverbinding en probeer opnieuw. ({e})",
                e = e
            )
        }
    })?;
    let cat: Vec<pcc::CatStar> = apass
        .iter()
        .map(|s| pcc::CatStar {
            ra: s.ra,
            dec: s.dec,
            v: s.v,
            bv: s.b - s.v,
            rv: s.r - s.v,
        })
        .collect();
    if cat.len() < 10 {
        return Err(tr!(
            "Te weinig catalogussterren rond deze positie ({a}). Klopt het beeldmidden?",
            a = cat.len()
        ));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(tr!("Afgebroken").into());
    }
    say(tr!("Kleurkalibratie: plate solve en fotometrie…").into());
    let c = pcc::calibrate(
        &img,
        &cat,
        &field,
        &pcc::PccOptions {
            white,
            ..Default::default()
        },
    )?;
    let res_b: Vec<f64> = c
        .points
        .iter()
        .map(|p| p.bg - c.fit_b.0 * p.bv - c.fit_b.1)
        .collect();
    let res_r: Vec<f64> = c
        .points
        .iter()
        .map(|p| p.rg - c.fit_r.0 * p.rv - c.fit_r.1)
        .collect();
    Ok(PccMeasurement {
        factors: c.factors,
        used: c.used,
        scatter: [pcc::qn(&res_b) as f32, pcc::qn(&res_r) as f32],
        points: c.points,
        fit_b: c.fit_b,
        fit_r: c.fit_r,
        white,
        solved: c.solution.matched,
        arcsec_px: c.solution.scale,
        rotation: c.solution.rotation,
        rms_px: c.solution.rms_px,
        catalogue: cat.len(),
    })
}

fn info_line(ui: &mut Ui, p: &Palette, text: String) {
    ui.label(RichText::new(text).size(11.5).color(p.ink));
}

fn warn_line(ui: &mut Ui, p: &Palette, text: &str) {
    ui.horizontal_wrapped(|ui| {
        dot(ui, p.warning);
        ui.label(RichText::new(text).size(11.5).color(p.ink));
    });
}

/// Het deel van het procespaneel onder de schuifjes, per stap.
pub fn extras_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    match sh.edit.kind {
        Kind::GradientPunten => gradient_ui(ui, p, sh, &ctx),
        Kind::Kleurkalibratie => pcc_ui(ui, p, sh, &ctx),
        Kind::Deconvolutie => deconv_ui(ui, p, sh, &ctx),
        Kind::RuisNlm => {
            if let Some(StepInfo::Nlm {
                stabilised,
                search,
                patch,
                protected,
                ..
            }) = sh.edit.trial_info()
            {
                info_line(
                    ui,
                    p,
                    tr!(
                        "{a}. In dit voorbeeld: patch {a2}, zoekstraal {a3} px, {a4} sterren beschermd.",
                        a = if *stabilised {
                            tr!("Ruis groeit met het signaal (Anscombe-stabilisatie)")
                        } else {
                            tr!("Ruis gelijk over het beeld")
                        },
                        a2 = patch,
                        a3 = search,
                        a4 = protected
                    ),
                );
            }
        }
        Kind::SterrenWeg | Kind::SterrenTerug => stars_ui(ui, p, sh),
        _ => {}
    }
}

fn gradient_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let s = &mut sh.edit;
    let (n, auto) = match &s.draft {
        Step::GradientPunten {
            punten,
            automatisch,
            ..
        } => (punten.len(), *automatisch || punten.is_empty()),
        _ => return,
    };
    let mut place = false;
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(tr!("Automatisch plaatsen"))
            .on_hover_text(tr!(
                "Kies punten op het huidige beeld en zet ze in de lijst, zodat je ze daarna kunt aanpassen"
            ))
            .clicked()
        {
            place = true;
        }
        if ui
            .add_enabled(n > 0, egui::Button::new(tr!("Wissen")))
            .on_hover_text(tr!("Alle eigen punten weg (dan weer automatisch)"))
            .clicked()
        {
            if let Step::GradientPunten {
                punten,
                automatisch,
                ..
            } = &mut s.draft
            {
                punten.clear();
                *automatisch = true;
            }
            s.touch();
        }
    });
    let mut show = s.overlay == Overlay::Model;
    if check(
        ui,
        p,
        &mut show,
        RichText::new(tr!("Achtergrondmodel tonen")).color(p.ink),
    )
    .changed()
    {
        s.overlay = if show { Overlay::Model } else { Overlay::None };
        s.dirty = true;
    }
    let used = match s.trial_info() {
        Some(StepInfo::Gradient { samples, .. }) => Some(samples.len()),
        _ => None,
    };
    let text = match (auto, used) {
        (true, Some(u)) => tr!("{a} punten automatisch gekozen (grijs).", a = u),
        (true, None) => tr!("Punten worden automatisch gekozen.").into(),
        (false, _) => tr!("{a} eigen punten.", a = n),
    };
    info_line(ui, p, text);
    hint(
        ui,
        p,
        tr!("Klik op het beeld om een punt toe te voegen, op een punt om het weg te halen. Zet punten op lege hemel, niet op nevel of sterren."),
    );
    if place {
        sh.edit_auto_samples(ctx);
    }
}

fn pcc_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    sh.edit_pcc_prefill();
    let linear = sh.edit.is_linear();
    let s = &mut sh.edit;
    let measured = s.draft.is_measured();
    if let Step::Kleurkalibratie {
        factoren,
        sterren,
        gekoppeld,
        spreiding,
        ..
    } = &s.draft
    {
        if measured {
            info_line(
                ui,
                p,
                tr!(
                    "Factoren R {r} · G {g} · B {b}",
                    r = format!("{:.3}", factoren[0]),
                    g = format!("{:.3}", factoren[1]),
                    b = format!("{:.3}", factoren[2])
                ),
            );
            info_line(
                ui,
                p,
                tr!(
                    "{n} van {n2} sterren gebruikt; spreiding B−G {a} mag, R−G {a2} mag",
                    n = sterren,
                    n2 = gekoppeld,
                    a = format!("{:.3}", spreiding[0]),
                    a2 = format!("{:.3}", spreiding[1])
                ),
            );
        } else {
            warn_line(
                ui,
                p,
                tr!("Nog niet gemeten: de stap doet nu niets aan de kleur. Klik op Meten."),
            );
        }
    }
    ui.add_space(4.0);
    section(ui, p, tr!("METEN"));
    let pc = &mut s.pcc;
    egui::Grid::new("pcc-invoer")
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            let field = |ui: &mut Ui, label: &str, v: &mut String| {
                ui.label(RichText::new(label).size(11.5).color(p.muted));
                ui.add(egui::TextEdit::singleline(v).desired_width(140.0));
                ui.end_row();
            };
            field(ui, tr!("RA (graden of uu mm ss)"), &mut pc.ra);
            field(ui, tr!("Dec (graden)"), &mut pc.dec);
            field(ui, tr!("Brandpunt mm"), &mut pc.focal);
            field(ui, tr!("Pixel µm"), &mut pc.pixel);
        });
    ui.label(
        RichText::new(tr!(
            "Positie {a}; optiek {a2}.",
            a = pc.pos_source,
            a2 = pc.optics_source
        ))
        .size(11.0)
        .color(p.faint),
    );
    let mut go = false;
    ui.horizontal(|ui| {
        let b = egui::Button::new(RichText::new(tr!("Meten")).strong());
        if ui
            .add_enabled(!pc.running && linear, b)
            .on_hover_text(tr!(
                "Op het volle beeld: sterren zoeken, op de APASS-catalogus leggen en hun kleur vergelijken (vraagt één keer internet)"
            ))
            .on_disabled_hover_text(tr!("Alleen op lineaire data (vóór de stretch)"))
            .clicked()
        {
            go = true;
        }
        if pc.running {
            ui.add(egui::Spinner::new().size(14.0));
            ui.label(RichText::new(tr!("bezig…")).size(11.5).color(p.muted));
        }
    });
    if let Some(e) = &pc.error {
        ui.horizontal_wrapped(|ui| {
            dot(ui, p.critical);
            ui.label(RichText::new(e).size(11.5).color(p.ink));
        });
    }
    if let Some(m) = &pc.result {
        info_line(
            ui,
            p,
            tr!(
                "Plate solve: {n} sterren, {a}″/px, draaiing {a2}°, rest {a3} px",
                n = m.solved,
                a = format!("{:.2}", m.arcsec_px),
                a2 = format!("{:.1}", m.rotation),
                a3 = format!("{:.2}", m.rms_px)
            ),
        );
        info_line(
            ui,
            p,
            tr!(
                "{n} catalogussterren, {n2} gekoppeld, {n3} gebruikt",
                n = m.catalogue,
                n2 = m.points.len(),
                n3 = m.used
            ),
        );
        let w = (ui.available_width() - 8.0) / 2.0;
        ui.horizontal(|ui| {
            color_plot(
                ui,
                p,
                "B−V",
                "B−G",
                m.points.iter().map(|q| [q.bv, q.bg]).collect(),
                m.fit_b,
                m.white.0,
                w,
            );
            color_plot(
                ui,
                p,
                "r'−V",
                "R−G",
                m.points.iter().map(|q| [q.rv, q.rg]).collect(),
                m.fit_r,
                m.white.1,
                w,
            );
        });
        hint(
            ui,
            p,
            tr!("Punten: sterren (instrumentkleur tegen cataloguskleur), lijn: robuuste fit, streep: witreferentie."),
        );
    }
    if go {
        sh.edit_pcc_measure(ctx);
    }
}

/// Spreidingsdiagram instrumentkleur (y) tegen cataloguskleur (x), met de lijn en de
/// witreferentie.
#[allow(clippy::too_many_arguments)]
fn color_plot(
    ui: &mut Ui,
    p: &Palette,
    xlabel: &str,
    ylabel: &str,
    pts: Vec<[f64; 2]>,
    fit: (f64, f64),
    white_x: f64,
    w: f32,
) {
    let h = 118.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4, p.night);
    if pts.is_empty() {
        return;
    }
    let plot = Rect::from_min_max(rect.min + vec2(24.0, 14.0), rect.max - vec2(6.0, 16.0));
    let (mut x0, mut x1) = (white_x, white_x);
    for q in &pts {
        x0 = x0.min(q[0]);
        x1 = x1.max(q[0]);
    }
    // y-bereik zonder de verste uitschieters (die komen op de rand), anders wordt de fit plat
    let mut ys: Vec<f64> = pts.iter().map(|q| q[1]).collect();
    ys.sort_by(f64::total_cmp);
    let at = |f: f64| ys[((ys.len() - 1) as f64 * f).round() as usize];
    let (mut y0, mut y1) = (at(0.03), at(0.97));
    for x in [x0, x1] {
        let y = fit.0 * x + fit.1;
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let pad = |a: f64, b: f64| ((b - a) * 0.08).max(0.02);
    let (px, py) = (pad(x0, x1), pad(y0, y1));
    let (x0, x1, y0, y1) = (x0 - px, x1 + px, y0 - py, y1 + py);
    let to = |x: f64, y: f64| {
        pos2(
            plot.left() + ((x - x0) / (x1 - x0)) as f32 * plot.width(),
            plot.bottom() - ((y - y0) / (y1 - y0)).clamp(0.0, 1.0) as f32 * plot.height(),
        )
    };
    // witreferentie
    let wx = to(white_x, y0).x;
    painter.add(egui::Shape::dashed_line(
        &[pos2(wx, plot.top()), pos2(wx, plot.bottom())],
        Stroke::new(1.0, p.faint),
        3.0,
        3.0,
    ));
    for q in &pts {
        painter.circle_filled(to(q[0], q[1]), 2.2, p.series1.gamma_multiply(0.8));
    }
    painter.line_segment(
        [to(x0, fit.0 * x0 + fit.1), to(x1, fit.0 * x1 + fit.1)],
        Stroke::new(2.0, p.ink),
    );
    let font = FontId::proportional(10.0);
    painter.text(
        pos2(rect.center().x, rect.bottom() - 2.0),
        Align2::CENTER_BOTTOM,
        format!("{xlabel}  {x0:.1} … {x1:.1}"),
        font.clone(),
        p.muted,
    );
    painter.text(
        rect.left_top() + vec2(4.0, 2.0),
        Align2::LEFT_TOP,
        format!("{ylabel}  {y0:.1} … {y1:.1}"),
        font,
        p.muted,
    );
    if let Some(h) = resp.hover_pos() {
        if let Some(q) = pts
            .iter()
            .min_by(|a, b| {
                to(a[0], a[1])
                    .distance(h)
                    .total_cmp(&to(b[0], b[1]).distance(h))
            })
            .filter(|q| to(q[0], q[1]).distance(h) < 10.0)
        {
            resp.on_hover_text(format!(
                "{xlabel} {:.3}\n{ylabel} {:.3}\n{} {:+.3}",
                q[0],
                q[1],
                tr!("afwijking"),
                q[1] - fit.0 * q[0] - fit.1
            ));
        }
    }
}

fn deconv_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let mut go = false;
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                !sh.edit.psf_running,
                egui::Button::new(tr!("PSF meten op het hele beeld")),
            )
            .on_hover_text(tr!(
                "Meet de sterren op volle resolutie en zet FWHM en β vast in de stap; dan gebruiken previews en opslaan dezelfde PSF"
            ))
            .clicked()
        {
            go = true;
        }
        if sh.edit.psf_running {
            ui.add(egui::Spinner::new().size(14.0));
        }
    });
    if go {
        sh.edit_psf_measure(ctx);
    }
    let s = &sh.edit;
    let preview = s.active_preview().is_some();
    let scale = s.src.as_ref().map(|x| x.scale).unwrap_or(1.0);
    match s.trial_info() {
        Some(StepInfo::Psf {
            fwhm,
            fwhm_full,
            beta,
            stars,
            roundness,
            measured,
            skipped,
        }) => {
            if *fwhm > 0.0 {
                info_line(
                    ui,
                    p,
                    tr!(
                        "PSF: FWHM {a} px (volle beeld){a2}, rondheid {a3}{a4}",
                        a = format!("{fwhm_full:.2}"),
                        a2 = beta.map(|b| format!(", β {b:.2}")).unwrap_or_default(),
                        a3 = format!("{roundness:.2}"),
                        a4 = if *measured {
                            tr!(", gemeten aan {n} sterren", n = stars)
                        } else {
                            String::new()
                        }
                    ),
                );
            }
            if *skipped {
                let text = if preview {
                    tr!(
                        "De PSF is hier {a} px: te klein om te deconvolueren. Het beeld blijft ongewijzigd.",
                        a = format!("{fwhm:.2}")
                    )
                } else {
                    tr!(
                        "Het werkbeeld is {a}× verkleind; de sterren zijn daarin te klein (FWHM onder {a2} px) om te deconvolueren, dus het voorbeeld blijft ongewijzigd. Teken een preview (Preview tekenen) om het effect op volle resolutie te zien. Opslaan op volle resolutie deconvolueert wel.",
                        a = format!("{scale:.1}"),
                        a2 = format!("{MIN_DECONV_FWHM:.1}")
                    )
                };
                warn_line(ui, p, &text);
            }
        }
        _ => {
            if preview
                && matches!(
                    s.draft,
                    Step::Deconvolutie {
                        psf_automatisch: true,
                        ..
                    }
                )
            {
                hint(
                    ui,
                    p,
                    tr!("In een preview meet de automatische PSF alleen de sterren in dat stukje. Te weinig? Gebruik PSF meten op het hele beeld."),
                );
            }
            if !preview && scale > 1.5 {
                hint(
                    ui,
                    p,
                    tr!("Tip: het effect is alleen op volle resolutie te zien; teken een preview."),
                );
            }
        }
    }
}

fn stars_ui(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let s = &mut sh.edit;
    if let Some(StepInfo::Starless { count }) = s.trial_info() {
        info_line(
            ui,
            p,
            tr!("{a} sterren en kleine bronnen weggehaald.", a = count),
        );
    }
    let held = s.current_state().stars;
    match (&held, s.kind) {
        (Some(l), _) => {
            if let Some(why) = &l.blocked {
                warn_line(ui, p, why);
            } else {
                info_line(
                    ui,
                    p,
                    if l.linear {
                        tr!("Sterren staan apart (lineair; terug met optellen).").into()
                    } else {
                        tr!("Sterren staan apart (gestretcht; terug met screen).").into()
                    },
                );
            }
        }
        (None, Kind::SterrenTerug) => warn_line(
            ui,
            p,
            tr!("Er staan geen sterren apart: zet eerst \"Sterren weg\" in de historie."),
        ),
        _ => {}
    }
    let has_layer = held.is_some() || s.trial_state().is_some_and(|t| t.stars.is_some());
    let mut show = s.overlay == Overlay::Stars;
    ui.add_enabled_ui(has_layer, |ui| {
        if check(
            ui,
            p,
            &mut show,
            RichText::new(tr!("Sterrenlaag tonen")).color(p.ink),
        )
        .changed()
        {
            s.overlay = if show { Overlay::Stars } else { Overlay::None };
            s.dirty = true;
        }
    });
}
