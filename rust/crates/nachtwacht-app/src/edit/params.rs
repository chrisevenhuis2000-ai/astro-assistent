//! Instellingen van een stap (schuifjes, curve, histogram) en van het masker.

use crate::theme::Palette;
use crate::widgets::*;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::channels::{Equalize, Slot};
use nachtwacht_imaging::mask::{Mask, MaskKind, MaskType};
use nachtwacht_imaging::palette::Balance;
use nachtwacht_imaging::workflow::{
    CombineMode, DualbandOut, GradientMode, Kind, StarBlend, Step, StretchKind, WhiteRef,
};

// --- Bediening ------------------------------------------------------------------------------

pub fn slider(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    v: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    log: bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(104.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(104.0);
                ui.add(egui::Label::new(RichText::new(label).color(p.ink)).truncate());
            },
        );
        // schuif + getalvak precies in de resterende breedte, zodat smalle panelen niet overlopen
        ui.spacing_mut().slider_width = (ui.available_width() - 76.0).clamp(60.0, 260.0);
        let r = ui.add(
            egui::Slider::new(v, range)
                .logarithmic(log)
                .max_decimals(3)
                .smallest_positive(1e-3),
        );
        changed = r.changed() && (r.dragged() || r.has_focus() || r.lost_focus() || r.clicked());
    });
    changed
}

pub fn uslider(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    v: &mut usize,
    range: std::ops::RangeInclusive<usize>,
) -> bool {
    let mut f = *v as f32;
    let r = slider(
        ui,
        p,
        label,
        &mut f,
        *range.start() as f32..=*range.end() as f32,
        false,
    );
    if r {
        *v = f.round() as usize;
    }
    r
}

fn layer_label(j: usize) -> String {
    tr!("Laag {a} ({a2} px)", a = j + 1, a2 = 1usize << j)
}

/// Instellingen van een stap; `true` als er iets veranderde.
pub fn params_ui(ui: &mut Ui, p: &Palette, step: &mut Step, histo: Option<&Histo>) -> bool {
    let mut ch = false;
    match step {
        Step::Histogram { zwart, midden, wit } => {
            ch |= histogram_ui(ui, p, zwart, midden, wit, histo);
        }
        Step::Banding { lagen } => {
            let mut l = *lagen as usize;
            ch |= uslider(ui, p, tr!("Lagen"), &mut l, 5..=10);
            *lagen = l as u32;
            hint(
                ui,
                p,
                tr!("Haalt horizontale strepen van de 6D weg (lineair, vóór de stretch)."),
            );
        }
        Step::Achtergrond {
            graad,
            raster,
            tolerantie,
        } => {
            ch |= uslider(ui, p, tr!("Graad"), graad, 1..=4);
            ch |= uslider(ui, p, tr!("Raster"), raster, 8..=48);
            ch |= slider(ui, p, tr!("Tolerantie (σ)"), tolerantie, 0.3..=3.0, false);
            hint(
                ui,
                p,
                tr!("Graad 1 = helling; hoger = gebogen gradiënten (stadslicht, maan)."),
            );
        }
        Step::Kleurbalans {
            neutraal,
            rood,
            blauw,
            groen_weg,
        } => {
            ch |= check(
                ui,
                p,
                neutraal,
                RichText::new(tr!("Achtergrond neutraal")).color(p.ink),
            )
            .changed();
            ch |= slider(ui, p, tr!("Rood ×"), rood, 0.5..=2.0, false);
            ch |= slider(ui, p, tr!("Blauw ×"), blauw, 0.5..=2.0, false);
            ch |= slider(ui, p, tr!("Groen weg"), groen_weg, 0.0..=1.0, false);
            hint(
                ui,
                p,
                tr!("Fotometrisch met sterren: nightgazer-cli kleur (vraagt internet)."),
            );
        }
        Step::Ruis {
            drempels,
            sterkte,
            kleurruis,
        } => {
            for (j, t) in drempels.iter_mut().enumerate() {
                ch |= slider(ui, p, &layer_label(j), t, 0.0..=6.0, false);
            }
            ch |= slider(ui, p, tr!("Sterkte"), sterkte, 0.0..=1.0, false);
            ch |= check(
                ui,
                p,
                kleurruis,
                RichText::new(tr!("Ook kleurruis")).color(p.ink),
            )
            .changed();
            hint(ui, p, tr!("Drempel per laag in σ; 0 = laag ongemoeid."));
        }
        Step::Verscherpen { versterking } => {
            for (j, g) in versterking.iter_mut().enumerate() {
                ch |= slider(ui, p, &layer_label(j), g, 0.0..=1.0, false);
            }
            hint(
                ui,
                p,
                tr!("Alleen waar signaal is; de achtergrondruis blijft zoals hij is."),
            );
        }
        Step::Stretch(k) => {
            let mut sel = match k {
                StretchKind::Auto { .. } => 0,
                StretchKind::Masked { .. } => 1,
                StretchKind::Hdr { .. } => 2,
            };
            ui.horizontal(|ui| {
                for (i, name) in [tr!("Automatisch"), tr!("Masked"), "HDR"]
                    .iter()
                    .enumerate()
                {
                    if ui.selectable_value(&mut sel, i, *name).changed() {
                        ch = true;
                    }
                }
            });
            if ch {
                *k = match Kind::Stretch.presets()[sel].1.clone() {
                    Step::Stretch(s) => s,
                    _ => unreachable!(),
                };
            }
            match k {
                StretchKind::Auto { achtergrond } => {
                    ch |= slider(ui, p, tr!("Achtergrond"), achtergrond, 0.05..=0.4, false);
                    hint(
                        ui,
                        p,
                        tr!("Zoals de schermstretch, per kanaal (neutrale achtergrond)."),
                    );
                }
                StretchKind::Masked { iteraties, mediaan } => {
                    ch |= uslider(ui, p, tr!("Rondes"), iteraties, 5..=60);
                    ch |= slider(ui, p, tr!("Achtergrond"), mediaan, 0.05..=0.45, false);
                    hint(
                        ui,
                        p,
                        tr!("Sterren blijven klein en de kern van een nevel brandt niet door."),
                    );
                }
                StretchKind::Hdr {
                    iteraties,
                    mediaan,
                    clahe,
                    deringing,
                } => {
                    ch |= uslider(ui, p, tr!("Rondes"), iteraties, 5..=60);
                    ch |= slider(ui, p, tr!("Achtergrond"), mediaan, 0.05..=0.45, false);
                    ch |= slider(ui, p, tr!("CLAHE-limiet"), clahe, 1.0..=3.0, false);
                    ch |= slider(ui, p, tr!("Deringing"), deringing, 0.0..=0.4, false);
                    hint(
                        ui,
                        p,
                        tr!("Masked stretch plus nevelverloop, lokaal contrast en deringing."),
                    );
                }
            }
        }
        Step::LokaalContrast {
            straal,
            limiet,
            hoeveelheid,
        } => {
            ch |= uslider(ui, p, tr!("Straal (px)"), straal, 16..=256);
            ch |= slider(ui, p, tr!("Limiet"), limiet, 1.0..=4.0, false);
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=1.0, false);
            hint(ui, p, tr!("CLAHE op de helderheid; na de stretch."));
        }
        Step::Verzadiging { factor } => {
            ch |= slider(ui, p, tr!("Factor"), factor, 0.5..=2.5, false);
            hint(
                ui,
                p,
                tr!("In Lab; de donkere achtergrond krijgt geen extra kleur."),
            );
        }
        Step::Curven { kanaal, punten } => {
            ui.horizontal(|ui| {
                for (k, name) in [("rgb", "RGB"), ("r", "R"), ("g", "G"), ("b", "B")] {
                    if ui
                        .add(egui::Button::new(name).selected(kanaal == k))
                        .clicked()
                        && kanaal != k
                    {
                        *kanaal = k.to_string();
                        ch = true;
                    }
                }
                if crate::widgets::compact(ui, tr!("Recht")).clicked() {
                    *punten = vec![[0.0, 0.0], [1.0, 1.0]];
                    ch = true;
                }
            });
            ch |= curve_editor(ui, p, punten);
            hint(
                ui,
                p,
                tr!("Klik om een punt toe te voegen, sleep om te verschuiven, dubbelklik om weg te halen. Na de stretch."),
            );
        }
        Step::SterrenKleiner {
            hoeveelheid,
            iteraties,
        } => {
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=1.0, false);
            ch |= uslider(ui, p, tr!("Stappen"), iteraties, 1..=4);
            hint(
                ui,
                p,
                tr!(
                    "Sterren worden kleiner en minder overheersend; nevels blijven. Na de stretch."
                ),
            );
        }
        Step::Bijsnijden {
            links,
            boven,
            rechts,
            onder,
        } => {
            for (label, v) in [
                (tr!("Links"), links),
                (tr!("Boven"), boven),
                (tr!("Rechts"), rechts),
                (tr!("Onder"), onder),
            ] {
                let mut pct = *v * 100.0;
                if slider(ui, p, label, &mut pct, 0.0..=45.0, false) {
                    *v = pct / 100.0;
                    ch = true;
                }
            }
            hint(
                ui,
                p,
                tr!("In procenten van breedte en hoogte, zodat het ook op het volle beeld klopt. Handig tegen stapelranden."),
            );
        }
        Step::GradientPunten {
            automatisch,
            per_rij,
            tolerantie,
            vakgrootte,
            gladheid,
            modus,
            ..
        } => {
            ch |= check(
                ui,
                p,
                automatisch,
                RichText::new(tr!("Punten automatisch kiezen")).color(p.ink),
            )
            .on_hover_text(tr!(
                "Aan: elke keer opnieuw gekozen op het beeld zoals het dan is. Uit: de eigen punten hieronder (op het beeld)."
            ))
            .changed();
            ch |= uslider(ui, p, tr!("Punten per rij"), per_rij, 6..=40);
            ch |= slider(ui, p, tr!("Tolerantie (σ)"), tolerantie, 0.5..=5.0, false);
            let mut pct = *vakgrootte * 100.0;
            if slider(ui, p, tr!("Meetvak (%)"), &mut pct, 0.5..=6.0, false) {
                *vakgrootte = pct / 100.0;
                ch = true;
            }
            ch |= slider(ui, p, tr!("Gladheid"), gladheid, 0.0..=1.0, false);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Model")).color(p.ink));
                for (m, name, tip) in [
                    (
                        GradientMode::Aftrekken,
                        tr!("Aftrekken"),
                        tr!("Lichtvervuiling, maan, gradiënten"),
                    ),
                    (
                        GradientMode::Delen,
                        tr!("Delen"),
                        tr!("Vignettering (als er geen goede flats waren)"),
                    ),
                ] {
                    if ui
                        .add(egui::Button::new(name).selected(*modus == m))
                        .on_hover_text(tip)
                        .clicked()
                        && *modus != m
                    {
                        *modus = m;
                        ch = true;
                    }
                }
            });
            hint(
                ui,
                p,
                tr!("Een gladde spline door meetvakken op lege hemel; volgt ook gloed die geen veelterm is. Lineair, vóór de kleur en de stretch. Gladheid 0 = precies door de punten."),
            );
        }
        Step::Kleurkalibratie {
            wit,
            wit_bv,
            wit_rv,
            neutraal,
            ..
        } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Wit")).color(p.ink));
                for (w, name, tip) in [
                    (
                        WhiteRef::Zon,
                        tr!("Zon (G2V)"),
                        tr!("B−V 0,65, r'−V −0,17: een zonachtige ster wordt grijs"),
                    ),
                    (
                        WhiteRef::Eigen,
                        tr!("Eigen"),
                        tr!("Eigen kleurindices voor wit"),
                    ),
                ] {
                    if ui
                        .add(egui::Button::new(name).selected(*wit == w))
                        .on_hover_text(tip)
                        .clicked()
                        && *wit != w
                    {
                        *wit = w;
                        ch = true;
                    }
                }
            });
            if *wit == WhiteRef::Eigen {
                ch |= slider(ui, p, "B−V", wit_bv, -0.3..=1.6, false);
                ch |= slider(ui, p, "r'−V", wit_rv, -0.8..=0.4, false);
            }
            ch |= check(
                ui,
                p,
                neutraal,
                RichText::new(tr!("Achtergrond neutraal")).color(p.ink),
            )
            .changed();
            hint(
                ui,
                p,
                tr!("Witbalans uit de kleuren van echte sterren (APASS). Meten gebeurt één keer op het volle, lineaire beeld; daarna past de stap alleen de factoren toe. Een andere witreferentie geldt na opnieuw meten."),
            );
        }
        Step::Deconvolutie {
            psf_automatisch,
            fwhm,
            beta,
            iteraties,
            regularisatie,
            ruisdrempel,
            sterbescherming,
            hoeveelheid,
            per_kanaal,
        } => {
            ch |= check(
                ui,
                p,
                psf_automatisch,
                RichText::new(tr!("PSF meten aan de sterren")).color(p.ink),
            )
            .changed();
            if !*psf_automatisch {
                ch |= slider(ui, p, tr!("FWHM (px)"), fwhm, 1.0..=12.0, false);
                ch |= slider(ui, p, tr!("Moffat-β"), beta, 1.5..=10.0, false);
            }
            ch |= uslider(ui, p, tr!("Iteraties"), iteraties, 1..=100);
            ch |= slider(
                ui,
                p,
                tr!("Regularisatie"),
                regularisatie,
                0.0..=0.02,
                false,
            );
            ch |= slider(ui, p, tr!("Ruisdrempel (σ)"), ruisdrempel, 0.0..=5.0, false);
            ch |= slider(
                ui,
                p,
                tr!("Sterren sparen"),
                sterbescherming,
                0.0..=1.0,
                false,
            );
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=1.0, false);
            ch |= check(
                ui,
                p,
                per_kanaal,
                RichText::new(tr!("Elk kanaal apart")).color(p.ink),
            )
            .on_hover_text(tr!(
                "Standaard alleen de helderheid (kleur blijft); apart kan kleurranden geven"
            ))
            .changed();
            hint(
                ui,
                p,
                tr!("Richardson–Lucy: maakt sterren en detail scherper. Lineair, vóór ruisreductie en stretch. FWHM in pixels van het volle beeld."),
            );
        }
        Step::RuisNlm {
            helderheid,
            kleur,
            patch,
            zoekstraal,
            hoeveelheid,
            sterbescherming,
        } => {
            ch |= slider(ui, p, tr!("Helderheid"), helderheid, 0.0..=3.0, false);
            ch |= slider(ui, p, tr!("Kleurruis"), kleur, 0.0..=6.0, false);
            ch |= uslider(ui, p, tr!("Patch (straal)"), patch, 1..=3);
            ch |= uslider(ui, p, tr!("Zoekstraal (px)"), zoekstraal, 5..=12);
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=1.0, false);
            ch |= slider(
                ui,
                p,
                tr!("Sterren sparen"),
                sterbescherming,
                0.0..=1.0,
                false,
            );
            hint(
                ui,
                p,
                tr!("Non-local means: middelt pixels met gelijke omgeving, dus structuur blijft. Sterkte in × de gemeten ruis. Werkt lineair (dan eerst ruisstabilisatie) en gestretcht."),
            );
        }
        Step::SterrenWeg {
            drempel,
            groei,
            rand,
            max_grootte,
            ruis_vullen,
        } => {
            ch |= slider(ui, p, tr!("Drempel (σ)"), drempel, 3.0..=10.0, false);
            ch |= slider(ui, p, tr!("Groei"), groei, 1.0..=2.0, false);
            ch |= slider(ui, p, tr!("Rand (px)"), rand, 0.0..=8.0, false);
            ch |= slider(
                ui,
                p,
                tr!("Max. ster (px)"),
                max_grootte,
                16.0..=300.0,
                true,
            );
            ch |= check(
                ui,
                p,
                ruis_vullen,
                RichText::new(tr!("Ruis in de gaten")).color(p.ink),
            )
            .changed();
            hint(
                ui,
                p,
                tr!("Het beeld wordt sterloos; de sterren blijven apart tot \"Sterren terug\". Zo bewerk je de nevel zonder de sterren. Klassieke methode: in dichte Melkwegvelden minder goed dan neurale gereedschappen."),
            );
        }
        Step::SterrenTerug {
            hoeveelheid,
            menging,
        } => {
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=2.0, false);
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Menging")).color(p.ink));
                for (m, name, tip) in [
                    (
                        StarBlend::Automatisch,
                        tr!("Auto"),
                        tr!("Optellen als alles lineair is, anders screen"),
                    ),
                    (
                        StarBlend::Optellen,
                        tr!("Optellen"),
                        tr!("Voor lineaire data"),
                    ),
                    (
                        StarBlend::Screen,
                        "Screen",
                        tr!("Voor gestretchte data: brandt niet door"),
                    ),
                ] {
                    if ui
                        .add(egui::Button::new(name).selected(*menging == m))
                        .on_hover_text(tip)
                        .clicked()
                        && *menging != m
                    {
                        *menging = m;
                        ch = true;
                    }
                }
            });
            hint(
                ui,
                p,
                tr!("Zet de sterren van \"Sterren weg\" terug. Hoeveelheid onder 1 = rustiger sterrenveld."),
            );
        }
        Step::Combineren { .. } => ch |= combine_ui(ui, p, step),
        Step::Dualband {
            matrix,
            correctie,
            uitvoer,
            balans,
            formule,
            sterren,
        } => {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr!("Uitvoer")).color(p.ink));
                for o in [
                    DualbandOut::Hoo,
                    DualbandOut::Eigen,
                    DualbandOut::Ha,
                    DualbandOut::Oiii,
                ] {
                    if ui
                        .add(egui::Button::new(o.label()).selected(*uitvoer == o))
                        .clicked()
                        && *uitvoer != o
                    {
                        *uitvoer = o;
                        ch = true;
                    }
                }
            });
            ch |= check(
                ui,
                p,
                correctie,
                RichText::new(tr!("Overspraak corrigeren")).color(p.ink),
            )
            .changed();
            if *correctie {
                for (c, name) in ["R", "G", "B"].iter().enumerate() {
                    ch |= slider(
                        ui,
                        p,
                        &tr!("Hα in {a}", a = *name),
                        &mut matrix[c][0],
                        0.0..=1.5,
                        false,
                    );
                    ch |= slider(
                        ui,
                        p,
                        &tr!("OIII in {a}", a = *name),
                        &mut matrix[c][1],
                        0.0..=1.5,
                        false,
                    );
                }
                hint(
                    ui,
                    p,
                    tr!("Respons van elk kleurkanaal op Hα en OIII. De standaard is een ruwe benadering voor een gewone kleurensensor, geen fabriekswaarde: pas aan tot een gebied met alleen Hα geen OIII meer toont."),
                );
            }
            if matches!(uitvoer, DualbandOut::Hoo | DualbandOut::Eigen) {
                ch |= balance_ui(ui, p, balans);
                if *uitvoer == DualbandOut::Eigen {
                    ch |= formula_ui(ui, p, formule, 2);
                }
                ch |= check(
                    ui,
                    p,
                    sterren,
                    RichText::new(tr!("Sterren wit (apart van de nevel)")).color(p.ink),
                )
                .changed();
            }
            hint(
                ui,
                p,
                tr!("Voor een dualbandfilter (Hα + OIII) op een kleurencamera zoals de 6D: op de lineaire, gedebayerde stapel."),
            );
        }
        Step::Lrgb {
            l,
            gewicht,
            verzadiging,
            kleurruis,
            chroma_volgt,
        } => {
            ch |= path_row(ui, p, "L", l);
            ch |= slider(ui, p, tr!("Aandeel L"), gewicht, 0.0..=1.0, false);
            ch |= slider(ui, p, tr!("Verzadiging"), verzadiging, 0.0..=2.0, false);
            ch |= slider(ui, p, tr!("Kleurruis weg"), kleurruis, 0.0..=1.0, false);
            ch |= check(
                ui,
                p,
                chroma_volgt,
                RichText::new(tr!("Kleur volgt de helderheid")).color(p.ink),
            )
            .changed();
            hint(
                ui,
                p,
                tr!("Het beeld is de kleur (RGB), het bestand de luminantie (L); beide gestrekt en op elkaar. Lineaire invoer wordt eerst automatisch gestrekt."),
            );
        }
        Step::Orientatie {
            draai,
            spiegel_h,
            spiegel_v,
        } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Draaien")).color(p.ink));
                for (label, deg) in [("0°", 0u32), ("90°", 90), ("180°", 180), ("270°", 270)] {
                    if ui
                        .add(egui::Button::new(label).selected(*draai % 360 == deg))
                        .clicked()
                    {
                        *draai = deg;
                        ch = true;
                    }
                }
            });
            ch |= check(
                ui,
                p,
                spiegel_h,
                RichText::new(tr!("Spiegelen links-rechts")).color(p.ink),
            )
            .changed();
            ch |= check(
                ui,
                p,
                spiegel_v,
                RichText::new(tr!("Spiegelen boven-onder")).color(p.ink),
            )
            .changed();
            hint(
                ui,
                p,
                tr!("Draaien is met de klok mee, na het spiegelen. Er wordt niets herberekend: elke pixel blijft precies zichzelf. Zet deze stap het liefst vooraan; previews van daarvoor passen niet meer."),
            );
        }
        Step::Retoucheren { vlekken, zacht } => {
            let id = egui::Id::unique("bewerken-vlek");
            let mut pct = retouch_radius(ui.ctx()) * 100.0;
            if slider(ui, p, tr!("Grootte (%)"), &mut pct, 0.2..=8.0, false) {
                ui.ctx().data_mut(|d| d.insert_temp(id, pct / 100.0));
            }
            ch |= slider(ui, p, tr!("Zachte rand"), zacht, 0.0..=0.9, false);
            let mut remove = None;
            for (i, v) in vlekken.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{} {:.0},{:.0}", i + 1, v.x * 100.0, v.y * 100.0))
                            .monospace()
                            .size(12.0)
                            .color(p.ink),
                    );
                    let mut r = v.straal * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut r)
                                .range(0.2..=8.0)
                                .speed(0.02)
                                .fixed_decimals(1)
                                .suffix(" %"),
                        )
                        .changed()
                    {
                        v.straal = r / 100.0;
                        ch = true;
                    }
                    if v.bron.is_some() {
                        if ui
                            .small_button(tr!("klonen ↺"))
                            .on_hover_text(tr!("Weer opvullen uit de omgeving"))
                            .clicked()
                        {
                            v.bron = None;
                            ch = true;
                        }
                    } else {
                        ui.label(RichText::new(tr!("opvullen")).size(11.5).color(p.muted));
                    }
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                vlekken.remove(i);
                ch = true;
            }
            hint(
                ui,
                p,
                tr!("Klik op een vlek in het beeld om hem weg te werken: hij wordt opgevuld uit de omgeving. Shift+klik daarna op een schone plek om die plek erheen te kopiëren (klonen). Klik op een cirkel om hem weer weg te halen."),
            );
        }
        Step::AiModel {
            model,
            rol,
            tegel,
            overlap,
            bereik,
            rekken,
            hoeveelheid,
        } => {
            use nachtwacht_imaging::onnx::{self, Range};
            use nachtwacht_imaging::workflow::AiRol;
            hint(
                ui,
                p,
                tr!("Draait een AI-model dat je zelf hebt: een ONNX-bestand (.onnx), bijvoorbeeld voor ruis of om sterren weg te halen. Nightgazer levert geen model mee; let zelf op de licentie van het model dat je gebruikt."),
            );
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Model")).color(p.ink));
                let r = ui.add(
                    egui::TextEdit::singleline(model)
                        .hint_text(tr!("modelbestand (.onnx)"))
                        .desired_width((ui.available_width() - 40.0).max(60.0)),
                );
                ch |= r.lost_focus();
                if ui
                    .button("…")
                    .on_hover_text(tr!("Bestand kiezen"))
                    .clicked()
                {
                    if let Some(f) = crate::files::pick_file(model, tr!("ONNX-model"), &["onnx"]) {
                        *model = f;
                        ch = true;
                    }
                }
            });
            // wat het bestand over zichzelf zegt; één keer lezen per bestand
            let path = model.trim().to_string();
            let mut fixed = false;
            if !path.is_empty() {
                let id = egui::Id::unique("ai-model-info");
                let known: Option<(String, Result<onnx::ModelInfo, String>)> =
                    ui.data(|d| d.get_temp(id));
                let info = match known {
                    Some((k, v)) if k == path => v,
                    _ => {
                        let v = onnx::inspect(std::path::Path::new(&path));
                        ui.data_mut(|d| d.insert_temp(id, (path.clone(), v.clone())));
                        v
                    }
                };
                match info {
                    Ok(i) => {
                        fixed = i.fixed.is_some();
                        let kind = if i.channels == 1 {
                            tr!("mono (kleur gaat per kanaal)")
                        } else {
                            tr!("kleur")
                        };
                        let size = match i.fixed {
                            Some((h, w)) => tr!("vaste tegels van {a} × {a2}", a = w, a2 = h),
                            None => tr!("vrije tegelgrootte").to_string(),
                        };
                        hint(
                            ui,
                            p,
                            &tr!("Invoer {a}: {a2}, {a3}.", a = i.shape, a2 = kind, a3 = size),
                        );
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).size(12.0).color(p.critical));
                    }
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr!("Uitkomst is")).color(p.ink));
                for (label, v, tip) in [
                    (
                        tr!("het beeld"),
                        AiRol::Beeld,
                        tr!("Het model geeft het bewerkte beeld terug (minder ruis, scherper)"),
                    ),
                    (
                        tr!("het beeld zonder sterren"),
                        AiRol::Sterloos,
                        tr!("Het model geeft het beeld zonder sterren terug. De sterren gaan apart, zodat \"Sterren terug\" ze later terugzet."),
                    ),
                ] {
                    if ui
                        .add(egui::Button::new(label).selected(*rol == v))
                        .on_hover_text(tip)
                        .clicked()
                    {
                        *rol = v;
                        ch = true;
                    }
                }
            });
            ch |= slider(ui, p, tr!("Hoeveelheid"), hoeveelheid, 0.0..=1.0, false);
            ui.add_enabled_ui(!fixed, |ui| {
                ch |= uslider(
                    ui,
                    p,
                    tr!("Tegel (px)"),
                    tegel,
                    onnx::TILE_MIN..=onnx::TILE_MAX,
                );
            });
            ch |= uslider(ui, p, tr!("Overlap (px)"), overlap, 0..=128);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr!("Model rekent in")).color(p.ink));
                for (label, v) in [("0..1", Range::NulEen), ("-1..1", Range::MinEen)] {
                    if ui
                        .add(egui::Button::new(label).selected(*bereik == v))
                        .clicked()
                    {
                        *bereik = v;
                        ch = true;
                    }
                }
            });
            ch |= check(
                ui,
                p,
                rekken,
                RichText::new(tr!("Lineair beeld tijdelijk stretchen voor het model")).color(p.ink),
            )
            .on_hover_text(tr!("De meeste modellen zijn getraind op gestretchte beelden. Staat dit aan, dan wordt een lineair beeld voor het model gestretcht en daarna teruggerekend, zodat het lineair blijft."))
            .changed();
            hint(
                ui,
                p,
                tr!("Het model rekent op de processor, in tegels. Een groot beeld met een groot model kan minuten tot veel langer duren; probeer het eerst op een preview. Afbreken stopt na de tegels die bezig zijn."),
            );
        }
        Step::PixelMath {
            formule,
            r,
            g,
            b,
            apart,
            bronnen,
            bereik,
        } => {
            use nachtwacht_imaging::pixelmath::Range;
            ch |= check(
                ui,
                p,
                apart,
                RichText::new(tr!("Aparte formule voor rood, groen en blauw")).color(p.ink),
            )
            .changed();
            let field = |ui: &mut Ui, label: &str, text: &mut String| {
                let mut lost = false;
                ui.horizontal(|ui| {
                    if !label.is_empty() {
                        ui.label(RichText::new(label).monospace().color(p.ink));
                    }
                    let r = ui.add(
                        egui::TextEdit::multiline(text)
                            .font(egui::TextStyle::Monospace)
                            .desired_rows(if label.is_empty() { 3 } else { 1 })
                            .desired_width(f32::INFINITY),
                    );
                    lost = r.lost_focus();
                });
                lost
            };
            if *apart {
                ch |= field(ui, "R", r);
                ch |= field(ui, "G", g);
                ch |= field(ui, "B", b);
            } else {
                ch |= field(ui, "", formule);
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new(tr!("Andere beelden"))
                    .size(12.5)
                    .color(p.muted),
            );
            let mut remove = None;
            for (i, s) in bronnen.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s.naam)
                            .hint_text(tr!("naam"))
                            .font(egui::TextStyle::Monospace)
                            .desired_width(54.0),
                    );
                    ch |= r.lost_focus();
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut s.pad)
                            .hint_text(tr!("bestand"))
                            .desired_width((ui.available_width() - 62.0).max(60.0)),
                    );
                    ch |= r.lost_focus();
                    if ui
                        .button("…")
                        .on_hover_text(tr!("Bestand kiezen"))
                        .clicked()
                    {
                        if let Some(f) = crate::files::pick_file(
                            &s.pad,
                            tr!("Beelden"),
                            &["fits", "fit", "fts", "xisf"],
                        ) {
                            if s.naam.trim().is_empty() {
                                s.naam = ["a", "b", "c", "d", "e", "f"][i.min(5)].to_string();
                            }
                            s.pad = f;
                            ch = true;
                        }
                    }
                    if ui.small_button("×").clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                bronnen.remove(i);
                ch = true;
            }
            if ui.button(tr!("+ Beeld")).clicked() {
                bronnen.push(Default::default());
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr!("Buiten 0..1")).color(p.ink));
                for (label, v) in [
                    (tr!("afkappen"), Range::Afkappen),
                    (tr!("herschalen"), Range::Herschalen),
                    (tr!("laten staan"), Range::Vrij),
                ] {
                    if ui
                        .add(egui::Button::new(label).selected(*bereik == v))
                        .clicked()
                    {
                        *bereik = v;
                        ch = true;
                    }
                }
            });
            hint(
                ui,
                p,
                tr!("T is dit beeld, R, G en B zijn de kanalen; andere beelden heten zoals je ze hierboven noemt en moeten even groot en uitgelijnd zijn. Voorbeelden: T - med(T) · max(T, ha) · R + 0.4 * ha · iif(T > 0.8, 0.8, T) · T * (1 - 0.3 * r()^2)."),
            );
            egui::CollapsingHeader::new(RichText::new(tr!("Wat kan er in een formule")).size(12.0))
                .id_salt("pixelmath-hulp")
                .show(ui, |ui| {
                    hint(
                        ui,
                        p,
                        tr!("Rekenen: + - * / ^ en haakjes. Vergelijken: < <= > >= == != (geeft 1 of 0), && || !. ~x is 1 - x. Kanaal kiezen: naam[0], naam[1], naam[2]. Functies: min, max, abs, sqrt, exp, ln, log, pow, clamp(x) of clamp(x, laag, hoog), iif(voorwaarde, dan, anders), mtf(m, x), sin, cos, floor, round. Over een heel kanaal: mean(T), med(T), sdev(T), min(T), max(T). Plaats in het beeld: X() en Y() van 0 tot 1, r() de afstand tot het midden."),
                    );
                });
        }
    }
    ch
}

/// Pad met bladerknop; `huidig` = het beeld in Bewerken.
pub(crate) fn path_row(ui: &mut Ui, p: &Palette, label: &str, path: &mut String) -> bool {
    let mut ch = false;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(44.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(44.0);
                ui.label(RichText::new(label).color(p.ink));
            },
        );
        let r = ui.add(
            egui::TextEdit::singleline(path)
                .hint_text(tr!("bestand of \"huidig\""))
                .desired_width((ui.available_width() - 56.0).max(60.0)),
        );
        ch |= r.lost_focus();
        if ui
            .button("…")
            .on_hover_text(tr!("Bestand kiezen"))
            .clicked()
        {
            if let Some(f) = crate::files::pick_file(path, "FITS", &["fits", "fit", "fts"]) {
                *path = f;
                ch = true;
            }
        }
    });
    ch
}

pub(crate) fn balance_ui(ui: &mut Ui, p: &Palette, balans: &mut Balance) -> bool {
    let mut ch = false;
    // keuzeknoppen die doorlopen op een volgende regel: dit staat ook in het smalle
    // procespaneel van Bewerken
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tr!("Balans")).color(p.ink));
        for b in [Balance::Uit, Balance::Signaal, Balance::Stretch] {
            if ui
                .add(egui::Button::new(b.label()).selected(*balans == b))
                .clicked()
                && *balans != b
            {
                *balans = b;
                ch = true;
            }
        }
    });
    ch
}

/// Formule per uitvoerkanaal: `a·Hα + b·OIII (+ c·SII)`; `sources` = 2 of 3.
pub(crate) fn formula_ui(ui: &mut Ui, p: &Palette, f: &mut [[f32; 3]; 3], sources: usize) -> bool {
    let mut ch = false;
    for (c, out) in ["R", "G", "B"].iter().enumerate() {
        for (k, src) in ["Hα", "OIII", "SII"].iter().take(sources).enumerate() {
            ch |= slider(
                ui,
                p,
                &format!("{out} ← {src}"),
                &mut f[c][k],
                -1.0..=3.0,
                false,
            );
        }
    }
    ch
}

/// Instellingen van "Kanalen combineren".
fn combine_ui(ui: &mut Ui, p: &Palette, step: &mut Step) -> bool {
    let mut ch = false;
    let srcs: Vec<(Slot, String)> = {
        let all = step.combine_sources();
        Slot::ALL
            .into_iter()
            .map(|s| {
                (
                    s,
                    all.iter()
                        .find(|x| x.0 == s)
                        .map(|x| x.1.clone())
                        .unwrap_or_default(),
                )
            })
            .collect()
    };
    let Step::Combineren {
        modus,
        formule,
        gelijk,
        balans,
        gewichten,
        groen,
        goud,
        magenta,
        sterren,
        sterren_hoeveelheid,
        uitlijnen,
        ..
    } = step
    else {
        return false;
    };
    ui.horizontal_wrapped(|ui| {
        for m in CombineMode::ALL {
            if ui
                .add(egui::Button::new(m.label()).selected(*modus == m))
                .clicked()
                && *modus != m
            {
                *modus = m;
                ch = true;
            }
        }
    });
    let rgb = *modus == CombineMode::Rgb;
    let shown: Vec<Slot> = if rgb {
        vec![Slot::R, Slot::G, Slot::B]
    } else if *sterren {
        vec![Slot::Ha, Slot::Oiii, Slot::Sii, Slot::R, Slot::G, Slot::B]
    } else {
        vec![Slot::Ha, Slot::Oiii, Slot::Sii]
    };
    let mut new_paths: Vec<(Slot, String)> = vec![];
    for (s, path) in &srcs {
        if shown.contains(s) {
            let mut v = path.clone();
            if path_row(ui, p, s.label(), &mut v) {
                new_paths.push((*s, v));
            }
        }
    }
    ch |= check(
        ui,
        p,
        uitlijnen,
        RichText::new(tr!("Eerst op elkaar leggen")).color(p.ink),
    )
    .changed();
    if rgb {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr!("Gelijktrekken")).color(p.ink));
            for e in [Equalize::Uit, Equalize::Achtergrond, Equalize::LineaireFit] {
                if ui
                    .add(egui::Button::new(e.label()).selected(*gelijk == e))
                    .clicked()
                    && *gelijk != e
                {
                    *gelijk = e;
                    ch = true;
                }
            }
        });
        for (k, n) in ["R", "G", "B"].iter().enumerate() {
            ch |= slider(
                ui,
                p,
                &tr!("Gewicht {a}", a = *n),
                &mut gewichten[k],
                0.0..=3.0,
                false,
            );
        }
    } else {
        ch |= balance_ui(ui, p, balans);
        for (k, n) in ["Hα", "OIII", "SII"].iter().enumerate() {
            ch |= slider(
                ui,
                p,
                &tr!("Gewicht {a}", a = *n),
                &mut gewichten[k],
                0.0..=4.0,
                false,
            );
        }
        if *modus == CombineMode::Eigen {
            ch |= formula_ui(ui, p, formule, 3);
        }
        ch |= slider(ui, p, tr!("Groen minder"), groen, 0.0..=1.0, false);
        ch |= slider(ui, p, tr!("Groen → goud"), goud, 0.0..=1.0, false);
        ch |= slider(ui, p, tr!("Magenta minder"), magenta, 0.0..=1.0, false);
        ch |= check(
            ui,
            p,
            sterren,
            RichText::new(tr!("Natuurlijke sterkleuren")).color(p.ink),
        )
        .changed();
        if *sterren {
            ch |= slider(ui, p, tr!("Sterren"), sterren_hoeveelheid, 0.0..=2.0, false);
        }
    }
    hint(
        ui,
        p,
        tr!("Vervangt het beeld door de combinatie van de bestanden. \"huidig\" = het beeld dat nu open is. Uitgebreid (met voorbeeld per palet): tabblad Combineren."),
    );
    for (s, v) in new_paths {
        step.set_combine_source(s, v);
        ch = true;
    }
    ch
}

/// Curve tekenen en bewerken. Geeft `true` als de punten veranderden.
fn curve_editor(ui: &mut Ui, p: &Palette, pts: &mut Vec<[f32; 2]>) -> bool {
    let size = ui.available_width().min(260.0);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(4.0));
    painter.rect_filled(rect, 4, p.night);
    for i in 1..4 {
        let f = i as f32 / 4.0;
        let x = rect.left() + f * rect.width();
        let y = rect.bottom() - f * rect.height();
        let st = egui::Stroke::new(1.0, p.grid);
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            st,
        );
        painter.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            st,
        );
    }
    painter.line_segment(
        [rect.left_bottom(), rect.right_top()],
        egui::Stroke::new(1.0, p.faint),
    );
    let to_screen = |q: [f32; 2]| {
        egui::pos2(
            rect.left() + q[0] * rect.width(),
            rect.bottom() - q[1] * rect.height(),
        )
    };
    let to_curve = |s: egui::Pos2| {
        [
            ((s.x - rect.left()) / rect.width()).clamp(0.0, 1.0),
            ((rect.bottom() - s.y) / rect.height()).clamp(0.0, 1.0),
        ]
    };
    let nearest = |pts: &[[f32; 2]], s: egui::Pos2| {
        pts.iter()
            .enumerate()
            .map(|(i, q)| (i, to_screen(*q).distance(s)))
            .filter(|(_, d)| *d < 12.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    };
    let id = resp.id.with("punt");
    let mut changed = false;
    if resp.drag_started() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let i = nearest(pts, pos).unwrap_or_else(|| {
                pts.push(to_curve(pos));
                changed = true;
                pts.len() - 1
            });
            ui.data_mut(|d| d.insert_temp(id, i));
        }
    }
    if resp.dragged() {
        if let (Some(i), Some(pos)) = (
            ui.data(|d| d.get_temp::<usize>(id)),
            resp.interact_pointer_pos(),
        ) {
            if let Some(q) = pts.get_mut(i) {
                *q = to_curve(pos);
                changed = true;
            }
        }
    }
    if resp.drag_stopped() {
        ui.data_mut(|d| d.remove::<usize>(id));
    }
    if resp.double_clicked() {
        if let Some(i) = resp
            .interact_pointer_pos()
            .and_then(|pos| nearest(pts, pos))
        {
            if pts.len() > 2 {
                pts.remove(i);
                changed = true;
            }
        }
    } else if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            if nearest(pts, pos).is_none() {
                pts.push(to_curve(pos));
                changed = true;
            }
        }
    }
    if changed {
        pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
    let curve = nachtwacht_imaging::finish::Curve::new(pts);
    let line: Vec<egui::Pos2> = (0..=128)
        .map(|i| {
            let x = i as f32 / 128.0;
            to_screen([x, curve.eval(x)])
        })
        .collect();
    painter.add(egui::Shape::line(line, egui::Stroke::new(2.0, p.series1)));
    for q in pts.iter() {
        painter.circle(to_screen(*q), 4.5, p.surface, egui::Stroke::new(1.6, p.ink));
    }
    changed
}

pub fn hint(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(2.0);
    help_text(ui, p, text);
}

/// Histogram van een beeld: per kanaal 256 vakjes (genormaliseerd op het hoogste vakje).
pub struct Histo {
    pub bins: Vec<Vec<f32>>,
}

impl Histo {
    pub const N: usize = 256;

    pub fn of(img: &nachtwacht_imaging::Image) -> Self {
        let n = img.plane_len();
        // niet elk pixel nodig: elke k-de is ruim genoeg voor een vorm
        let step = (n / 400_000).max(1);
        let bins = (0..img.channels)
            .map(|c| {
                let mut b = vec![0f32; Self::N];
                for v in img.plane(c).iter().step_by(step) {
                    let i = (v.clamp(0.0, 1.0) * (Self::N - 1) as f32).round() as usize;
                    b[i] += 1.0;
                }
                // log-schaal, zodat de lange staart zichtbaar blijft
                let max = b.iter().cloned().fold(1.0f32, f32::max).ln_1p();
                b.iter().map(|v| v.ln_1p() / max).collect()
            })
            .collect();
        Histo { bins }
    }
}

/// Histogramtransformatie: per kanaal (of gekoppeld) zwart-, middentonen- en witpunt, met
/// het histogram van het huidige beeld en de overdrachtscurve erover.
fn histogram_ui(
    ui: &mut Ui,
    p: &Palette,
    zwart: &mut [f32; 3],
    midden: &mut [f32; 3],
    wit: &mut [f32; 3],
    histo: Option<&Histo>,
) -> bool {
    let mut ch = false;
    let id = egui::Id::unique("histogram-kanaal");
    let linked_now = (0..3).all(|c| {
        (zwart[c] - zwart[0]).abs() < 1e-6
            && (midden[c] - midden[0]).abs() < 1e-6
            && (wit[c] - wit[0]).abs() < 1e-6
    });
    // 0..2 = één kanaal, 3 = gekoppeld
    let mut sel: usize = ui
        .data(|d| d.get_temp(id))
        .unwrap_or(if linked_now { 3 } else { 0 });
    ui.horizontal(|ui| {
        for (i, name) in [(3usize, "RGB"), (0, "R"), (1, "G"), (2, "B")] {
            if ui.add(egui::Button::new(name).selected(sel == i)).clicked() {
                sel = i;
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(id, sel));
    // grafiek
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 110.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4, p.night);
    let colours = [p.critical, p.good, p.series1];
    if let Some(h) = histo {
        let chans: Vec<usize> = if sel == 3 {
            (0..h.bins.len()).collect()
        } else {
            vec![sel.min(h.bins.len() - 1)]
        };
        for c in chans {
            let col = if h.bins.len() == 1 {
                p.ink
            } else {
                colours[c.min(2)]
            };
            let pts: Vec<egui::Pos2> = h.bins[c]
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    egui::pos2(
                        rect.left() + i as f32 / (Histo::N - 1) as f32 * rect.width(),
                        rect.bottom() - v * (rect.height() - 6.0),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(
                pts,
                egui::Stroke::new(1.2, col.gamma_multiply(0.8)),
            ));
        }
    }
    let c0 = if sel == 3 { 0 } else { sel };
    // overdrachtscurve
    let curve: Vec<egui::Pos2> = (0..=96)
        .map(|i| {
            let x = i as f32 / 96.0;
            let range = (wit[c0] - zwart[c0]).max(1e-4);
            let y = nachtwacht_imaging::stretch::mtf(
                midden[c0],
                ((x - zwart[c0]) / range).clamp(0.0, 1.0),
            );
            egui::pos2(
                rect.left() + x * rect.width(),
                rect.bottom() - y * rect.height(),
            )
        })
        .collect();
    painter.add(egui::Shape::line(curve, egui::Stroke::new(1.6, p.ink)));
    for (x, col) in [(zwart[c0], p.muted), (wit[c0], p.muted)] {
        let sx = rect.left() + x * rect.width();
        painter.line_segment(
            [egui::pos2(sx, rect.top()), egui::pos2(sx, rect.bottom())],
            egui::Stroke::new(1.0, col),
        );
    }
    let (mut z, mut m, mut wt) = (zwart[c0], midden[c0], wit[c0]);
    let mut c = false;
    c |= slider(ui, p, tr!("Zwartpunt"), &mut z, 0.0..=0.5, false);
    c |= slider(ui, p, tr!("Middentonen"), &mut m, 0.001..=0.999, true);
    c |= slider(ui, p, tr!("Witpunt"), &mut wt, 0.5..=1.0, false);
    if c {
        let targets: Vec<usize> = if sel == 3 { vec![0, 1, 2] } else { vec![sel] };
        for k in targets {
            zwart[k] = z.min(wt - 1e-3);
            midden[k] = m;
            wit[k] = wt;
        }
        ch = true;
    }
    if !linked_now && sel == 3 {
        hint(
            ui,
            p,
            tr!("De kanalen hebben nu eigen waarden; schuiven hier zet ze allemaal gelijk."),
        );
    }
    hint(
        ui,
        p,
        tr!("Middentonen 0.5 = alleen knippen (blijft lineair). Met STF overnemen (in de werkbalk) vul je dit met de schermstretch."),
    );
    ch
}

/// Masker bij de stap: soort, instellingen, omkeren, sterkte. Geeft `true` bij een wijziging.
pub fn mask_ui(
    ui: &mut Ui,
    p: &Palette,
    mask: &mut Option<Mask>,
    enabled: &mut bool,
    show: &mut bool,
) -> bool {
    let mut ch = false;
    let cur = mask.as_ref().map(|m| m.kind());
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(egui::Button::new(tr!("Geen")).selected(cur.is_none()))
            .clicked()
            && cur.is_some()
        {
            *mask = None;
            ch = true;
        }
        for t in MaskType::ALL {
            if ui
                .add(egui::Button::new(t.label()).selected(cur == Some(t)))
                .clicked()
                && cur != Some(t)
            {
                let mut m = t.default_mask();
                if let Some(old) = mask.as_ref() {
                    m.omkeren = old.omkeren;
                    m.sterkte = old.sterkte;
                }
                *mask = Some(m);
                ch = true;
            }
        }
    });
    let Some(m) = mask.as_mut() else {
        hint(
            ui,
            p,
            tr!("Zonder masker werkt de stap op het hele beeld. Een masker beschermt delen: wit = volle stap, zwart = ongemoeid."),
        );
        return ch;
    };
    ui.horizontal(|ui| {
        if check(ui, p, enabled, RichText::new(tr!("Aan")).color(p.ink))
            .on_hover_text(tr!("Ctrl+Shift+M"))
            .changed()
        {
            ch = true;
        }
        if check(
            ui,
            p,
            &mut m.omkeren,
            RichText::new(tr!("Omkeren")).color(p.ink),
        )
        .on_hover_text(tr!("Ctrl+Shift+I"))
        .changed()
        {
            ch = true;
        }
        check(ui, p, show, RichText::new(tr!("Tonen")).color(p.ink)).on_hover_text(tr!("Alt+K"));
    });
    ch |= slider(ui, p, tr!("Sterkte"), &mut m.sterkte, 0.0..=1.0, false);
    match &mut m.soort {
        MaskKind::Helderheid {
            zwart,
            wit,
            middentonen,
            vervagen,
        } => {
            ch |= slider(ui, p, tr!("Zwartpunt"), zwart, 0.0..=0.9, false);
            ch |= slider(ui, p, tr!("Witpunt"), wit, 0.1..=1.0, false);
            ch |= slider(ui, p, tr!("Middentonen"), middentonen, 0.01..=0.99, false);
            ch |= slider(ui, p, tr!("Vervagen (px)"), vervagen, 0.0..=20.0, false);
            hint(ui, p, tr!("Heldere delen wit: de stap werkt vooral op nevel en sterren. Omkeren beschermt juist die en werkt op de achtergrond."));
        }
        MaskKind::Sterren {
            lagen,
            drempel,
            groei,
            vervagen,
        } => {
            ch |= uslider(ui, p, tr!("Lagen"), lagen, 1..=5);
            ch |= slider(ui, p, tr!("Drempel (σ)"), drempel, 1.0..=10.0, false);
            ch |= uslider(ui, p, tr!("Groei (px)"), groei, 0..=8);
            ch |= slider(ui, p, tr!("Vervagen (px)"), vervagen, 0.0..=8.0, false);
            hint(ui, p, tr!("Wit waar sterren zitten. Omgekeerd beschermt het de sterren, bijvoorbeeld bij verscherpen of verzadiging."));
        }
        MaskKind::Bereik {
            laag,
            hoog,
            zachtheid,
            vervagen,
        } => {
            ch |= slider(ui, p, tr!("Van"), laag, 0.0..=1.0, false);
            ch |= slider(ui, p, tr!("Tot"), hoog, 0.0..=1.0, false);
            ch |= slider(ui, p, tr!("Zachte rand"), zachtheid, 0.0..=0.5, false);
            ch |= slider(ui, p, tr!("Vervagen (px)"), vervagen, 0.0..=20.0, false);
            hint(
                ui,
                p,
                tr!("Wit voor helderheden tussen Van en Tot, met een zachte overgang."),
            );
        }
        MaskKind::Kleur {
            tint,
            breedte,
            zachtheid,
            min_verzadiging,
        } => {
            ch |= slider(ui, p, tr!("Tint (°)"), tint, 0.0..=360.0, false);
            ch |= slider(ui, p, tr!("Breedte (°)"), breedte, 5.0..=120.0, false);
            ch |= slider(ui, p, tr!("Zachte rand (°)"), zachtheid, 1.0..=60.0, false);
            ch |= slider(
                ui,
                p,
                tr!("Min. verzadiging"),
                min_verzadiging,
                0.0..=0.8,
                false,
            );
            hint(ui, p, tr!("Wit waar de kleur in de buurt van de tint ligt: 0° rood (H-alfa), 180° cyaan (OIII), 240° blauw."));
        }
        MaskKind::Getekend { streken, vervagen } => {
            let mut b = Brush::load(ui.ctx());
            ui.horizontal(|ui| {
                ui.add(egui::Button::new(tr!("Penseel")).selected(b.on && !b.erase))
                    .on_hover_text(tr!("Sleep over het beeld om het masker wit te maken"))
                    .clicked()
                    .then(|| {
                        b.on = !(b.on && !b.erase);
                        b.erase = false;
                    });
                ui.add(egui::Button::new(tr!("Gum")).selected(b.on && b.erase))
                    .on_hover_text(tr!("Sleep over het beeld om weer weg te halen"))
                    .clicked()
                    .then(|| {
                        b.on = !(b.on && b.erase);
                        b.erase = true;
                    });
                if ui
                    .add_enabled(!streken.is_empty(), egui::Button::new(tr!("Leegmaken")))
                    .clicked()
                {
                    streken.clear();
                    ch = true;
                }
            });
            let mut pct = b.radius * 100.0;
            if slider(ui, p, tr!("Grootte (%)"), &mut pct, 0.3..=15.0, false) {
                b.radius = pct / 100.0;
            }
            b.store(ui.ctx());
            ch |= slider(ui, p, tr!("Vervagen (px)"), vervagen, 0.0..=40.0, false);
            hint(
                ui,
                p,
                tr!("Kies Penseel en sleep over het beeld: waar je tekent werkt de stap. Zet Tonen aan om het masker te zien. Het masker ligt vast op het beeld, ook op volle resolutie en in previews."),
            );
            ui.label(
                RichText::new(tr!("{n} penseeltikken", n = streken.len()))
                    .size(11.5)
                    .color(p.muted),
            );
        }
    }
    ch
}

/// Penseel van het getekende masker (onthouden zolang de app draait).
#[derive(Debug, Clone, Copy)]
pub struct Brush {
    pub on: bool,
    pub erase: bool,
    /// Straal als deel van de beeldbreedte.
    pub radius: f32,
}

impl Brush {
    fn id() -> egui::Id {
        egui::Id::unique("bewerken-penseel")
    }

    pub fn load(ctx: &egui::Context) -> Self {
        ctx.data(|d| d.get_temp(Self::id())).unwrap_or(Brush {
            on: false,
            erase: false,
            radius: 0.03,
        })
    }

    pub fn store(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), self));
    }
}

/// Straal van een nieuwe retouchevlek, als deel van de beeldbreedte.
pub fn retouch_radius(ctx: &egui::Context) -> f32 {
    ctx.data(|d| d.get_temp(egui::Id::unique("bewerken-vlek")))
        .unwrap_or(0.012)
}
