//! Scherm "Instellingen & updates".

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Shared, UpdatePhase};
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::par;
use serde_json::json;

/// Een sectie van de instellingen waar de ankerregel bovenaan naartoe springt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Anchor {
    Location,
    Equipment,
    Nina,
    Watch,
    Horizon,
    Updates,
    Red,
    Display,
    Language,
    Performance,
}

impl Anchor {
    /// In de volgorde van de ankerregel.
    const ALL: [Anchor; 10] = [
        Anchor::Location,
        Anchor::Equipment,
        Anchor::Nina,
        Anchor::Watch,
        Anchor::Horizon,
        Anchor::Updates,
        Anchor::Red,
        Anchor::Display,
        Anchor::Language,
        Anchor::Performance,
    ];

    fn label(self) -> &'static str {
        match self {
            Anchor::Location => tr!("Locatie"),
            Anchor::Equipment => tr!("Uitrusting"),
            Anchor::Nina => "NINA",
            Anchor::Watch => tr!("Bewaking en telefoon"),
            Anchor::Horizon => tr!("Horizon"),
            Anchor::Updates => tr!("Updates"),
            Anchor::Red => tr!("Rode modus"),
            Anchor::Display => tr!("Weergave"),
            Anchor::Language => tr!("Taal"),
            Anchor::Performance => tr!("Prestaties"),
        }
    }
}

/// Plek in het geheugen van egui voor het anker waar naartoe gesprongen moet worden.
fn anchor_id() -> egui::Id {
    egui::Id::unique("instellingen-anker")
}

/// Een kaart van de instellingen; springt ernaartoe als op zijn anker geklikt is.
fn anchored_card(ui: &mut Ui, p: &Palette, anchor: Anchor, add: impl FnOnce(&mut Ui)) {
    let r = card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
    let want: Option<Anchor> = ui.data(|d| d.get_temp(anchor_id()));
    if want == Some(anchor) {
        ui.data_mut(|d| d.remove::<Anchor>(anchor_id()));
        ui.scroll_to_rect(r.response.rect.expand(4.0), Some(egui::Align::TOP));
    }
}

/// Rij met ankers bovenaan: één klik en de pagina schuift naar die sectie.
fn anchor_row(ui: &mut Ui, p: &Palette) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
        ui.label(RichText::new(tr!("Ga naar")).size(12.5).color(p.muted));
        for a in Anchor::ALL {
            let b = egui::Button::new(RichText::new(a.label()).size(12.5).color(p.ink))
                .small()
                .min_size(egui::vec2(0.0, BTN_H_COMPACT))
                .corner_radius(egui::CornerRadius::same(RADIUS + 6))
                .fill(p.surface2)
                .stroke(egui::Stroke::new(1.0, p.border));
            if ui.add(b).clicked() {
                ui.data_mut(|d| d.insert_temp(anchor_id(), a));
            }
        }
    });
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    // kop: titel, waar het bewaard wordt (kort pad, het hele pad in de hover) en de ankers
    ui.label(
        RichText::new(tr!("Instellingen & updates"))
            .size(22.0)
            .family(crate::theme::semibold())
            .color(p.ink),
    );
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr!("Opgeslagen in"))
                .size(13.0)
                .color(p.muted),
        );
        path_label(ui, p, &sh.settings.path.display().to_string(), 56);
    });
    ui.add_space(10.0);
    anchor_row(ui, p);
    ui.add_space(12.0);
    let mut loc = sh.settings.location();
    let mut changed = false;
    let top = egui::Layout::top_down(egui::Align::Min);
    ui.columns(2, |cols| {
        let (l, r) = cols.split_at_mut(1);
        l[0].with_layout(top, |ui| {
            anchored_card(ui, p, Anchor::Location, |ui| {
                section(ui, p, tr!("LOCATIE"));
                egui::Grid::new("loc").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label(tr!("Naam"));
                    changed |= ui.text_edit_singleline(&mut loc.name).changed();
                    ui.end_row();
                    ui.label(tr!("Breedte (°N)"));
                    changed |= ui.add(egui::DragValue::new(&mut loc.lat).speed(0.01).range(-90.0..=90.0).max_decimals(4)).changed();
                    ui.end_row();
                    ui.label(tr!("Lengte (°O)"));
                    changed |= ui.add(egui::DragValue::new(&mut loc.lon).speed(0.01).range(-180.0..=180.0).max_decimals(4)).changed();
                    ui.end_row();
                    ui.label(tr!("Hoogte (m)"));
                    changed |= ui.add(egui::DragValue::new(&mut loc.elevation).speed(1.0)).changed();
                    ui.end_row();
                });
                ui.add_space(6.0);
                help_text(ui, p, tr!("Breedte en lengte in graden, bijvoorbeeld uit Google Maps (rechtsklik op je plek). Oost en noord zijn positief."));
            });
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Equipment, |ui| {
                if equipment_card(ui, p, sh) {
                    sh.recompute();
                }
            });
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Nina, |ui| nina_card(ui, p, sh));
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Watch, |ui| watch_card(ui, p, sh));
        });
        r[0].with_layout(top, |ui| {
            anchored_card(ui, p, Anchor::Horizon, |ui| {
                if horizon_card(ui, p, sh) {
                    sh.recompute();
                }
            });
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Updates, |ui| update_card(ui, p, sh));
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Red, |ui| {
                section(ui, p, tr!("RODE MODUS"));
                let mut pct = (sh.settings.data["ui"]["red_brightness"].as_f64().unwrap_or(1.0) * 100.0)
                    .round() as i32;
                let r = ui
                    .horizontal(|ui| {
                        ui.label(tr!("Helderheid"));
                        ui.spacing_mut().slider_width = (ui.available_width() - 90.0).clamp(80.0, 260.0);
                        ui.add(egui::Slider::new(&mut pct, 20..=100).suffix(" %"))
                    })
                    .inner;
                if r.changed() {
                    sh.settings.section_mut("ui")["red_brightness"] = json!(pct as f64 / 100.0);
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    let _ = sh.settings.save();
                }
                ui.add_space(6.0);
                help_text(ui, p, tr!("Hoe lager, hoe beter je ogen aan het donker gewend blijven. Zet de rode modus aan met Ctrl+R of onderaan de zijbalk."));
            });
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Display, |ui| display_card(ui, p, sh));
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Language, |ui| {
                section(ui, p, "TAAL · LANGUAGE");
                let mut cur = nachtwacht_i18n::lang();
                egui::ComboBox::from_id_salt("taal")
                    .selected_text(cur.name())
                    .show_ui(ui, |ui| {
                        for l in [nachtwacht_i18n::Lang::Nl, nachtwacht_i18n::Lang::En] {
                            ui.selectable_value(&mut cur, l, l.name());
                        }
                    });
                if cur != nachtwacht_i18n::lang() {
                    nachtwacht_i18n::set_lang(cur);
                    sh.settings.section_mut("ui")["lang"] = json!(cur.code());
                    let _ = sh.settings.save();
                    sh.recompute();
                }
                ui.add_space(6.0);
                help_text(ui, p, tr!("Geldt voor de hele app, direct. De opdrachtregel (nightgazer-cli) blijft Nederlands."));
            });
            ui.add_space(12.0);
            anchored_card(ui, p, Anchor::Performance, |ui| performance_card(ui, p, sh));
        });
    });
    if changed {
        sh.settings.section_mut("location").clone_from(&json!(loc));
        let _ = sh.settings.save();
        sh.recompute();
    }
}

/// Opstellingen: optiek, namen en apparatuur onder een naam bewaren en ertussen wisselen.
/// Geeft `true` als er gewisseld is (de rest van de app moet dan opnieuw rekenen).
fn profile_row(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    let names = sh.settings.profile_names();
    let active = sh.settings.active_profile();
    let busy = sh.seq.running();
    let name_id = egui::Id::unique("opstelling-naam");
    let mut typed: String = ui.data(|d| d.get_temp(name_id)).unwrap_or_default();
    let mut switched = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Opstelling")).strong());
        let mut pick = active.clone();
        ui.add_enabled_ui(!busy && !names.is_empty(), |ui| {
            egui::ComboBox::from_id_salt("opstelling")
                .selected_text(
                    active
                        .clone()
                        .unwrap_or_else(|| tr!("nog niet bewaard").into()),
                )
                .show_ui(ui, |ui| {
                    for n in &names {
                        ui.selectable_value(&mut pick, Some(n.clone()), n);
                    }
                });
        });
        if pick != active {
            if let Some(n) = pick {
                switched = sh.settings.switch_profile(&n);
            }
        }
        if let Some(a) = &active {
            if crate::widgets::compact(ui, tr!("Verwijderen"))
                .on_hover_text(tr!(
                    "Deze opstelling uit de lijst halen; de waarden hieronder blijven staan"
                ))
                .clicked()
            {
                sh.settings.delete_profile(a);
                let _ = sh.settings.save();
            }
        }
    });
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut typed)
                .hint_text(tr!("naam, bijvoorbeeld Mak-Newt + 6D"))
                .desired_width(220.0),
        );
        let name = typed.trim().to_string();
        let exists = names.contains(&name);
        let label = if exists {
            tr!("Overschrijven")
        } else {
            tr!("Bewaren als nieuwe opstelling")
        };
        if btn(ui, p, BtnKind::Normal, !name.is_empty(), label).clicked() {
            sh.settings.save_profile(&name);
            let _ = sh.settings.save();
            typed.clear();
        }
    });
    ui.data_mut(|d| d.insert_temp(name_id, typed));
    help_text(ui, p, tr!("Een opstelling onthoudt de optiek hieronder en de gekozen apparaten van het tabblad Apparatuur. Handig als je wisselt tussen telescoop en lens, of tussen twee camera's. Verbreek de verbinding met de apparatuur voordat je wisselt."));
    if switched {
        let _ = sh.settings.save();
    }
    switched
}

/// Melding op de opbouwschermen als de NINA-koppeling nog aan staat, met een knop om alles
/// in Nightgazer zelf te doen. Geeft `true` als de koppeling net is uitgezet.
pub fn nina_off_notice(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    if !sh.settings.nina_enabled() {
        return false;
    }
    let off = notice(
        ui,
        p,
        NoticeKind::Info,
        tr!("De NINA-koppeling staat aan. Wil je alles in Nightgazer zelf doen? Zet hem uit: camera, montering en PHD2 verbind je dan op het tabblad Apparatuur."),
        Some(tr!("NINA-koppeling uitzetten")),
    );
    if off {
        sh.settings.set_nina_enabled(false);
        let _ = sh.settings.save();
        sh.nina.status = None;
        sh.nina.error = None;
    }
    ui.add_space(8.0);
    off
}

/// De NINA-koppeling: aan of uit, adres en poort.
fn nina_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    section(ui, p, "NINA");
    let mut on = sh.settings.nina_enabled();
    let r = ui
        .horizontal(|ui| {
            let r = switch(ui, p, &mut on);
            ui.label(RichText::new(tr!("NINA-koppeling gebruiken")).color(p.ink));
            r
        })
        .inner;
    if r
        .on_hover_text(tr!("Uit: Nightgazer stuurt je apparatuur zelf aan en het tabblad NINA verdwijnt. Je instellingen hieronder blijven bewaard."))
        .changed()
    {
        sh.settings.set_nina_enabled(on);
        let _ = sh.settings.save();
        if !on {
            sh.nina.status = None;
            sh.nina.error = None;
        }
    }
    ui.add_space(6.0);
    help_text(ui, p, tr!("Nightgazer stuurt montering, camera en focuser zelf aan (tabbladen Apparatuur en Sequentie). NINA is alleen nodig als je liever met NINA opneemt; zet de koppeling dan aan. Bestaande installaties die NINA al gebruikten, houden hem aan."));
    ui.add_space(8.0);
    ui.add_enabled_ui(on, |ui| {
        let mut host = sh.settings.data["nina"]["host"]
            .as_str()
            .unwrap_or("localhost")
            .to_string();
        let mut port = sh.settings.data["nina"]["port"].as_u64().unwrap_or(1888) as u32;
        let mut nc = false;
        egui::Grid::new("nina")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr!("Adres"));
                nc |= ui.text_edit_singleline(&mut host).changed();
                ui.end_row();
                ui.label(tr!("Poort"));
                nc |= ui
                    .add(egui::DragValue::new(&mut port).range(1..=65535))
                    .changed();
                ui.end_row();
            });
        if nc {
            sh.settings.section_mut("nina")["host"] = json!(host.trim());
            sh.settings.section_mut("nina")["port"] = json!(port);
            let _ = sh.settings.save();
        }
        ui.add_space(6.0);
        help_text(
            ui,
            p,
            tr!("localhost als NINA op deze laptop draait, anders het IP-adres van de laptop."),
        );
    });
}

/// Updates: zoeken, downloaden (met voortgang), bijwerken en terug naar de vorige versie.
fn update_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    section(ui, p, tr!("UPDATES"));
    ui.label(tr!("Deze versie: {a}", a = nachtwacht_core::VERSION));
    ui.add_space(4.0);
    let mut auto = sh.settings.data["update"]["check_on_start"]
        .as_bool()
        .unwrap_or(true);
    ui.horizontal(|ui| {
        if switch(ui, p, &mut auto).changed() {
            sh.settings.section_mut("update")["check_on_start"] = json!(auto);
            let _ = sh.settings.save();
        }
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "Automatisch naar updates zoeken (bij het starten en elke 6 uur)"
                ))
                .color(p.ink),
            )
            .wrap(),
        );
    });
    ui.add_space(10.0);
    let phase = sh.update.phase.clone();
    let busy = matches!(phase, UpdatePhase::Checking | UpdatePhase::Downloading(_));
    ui.horizontal(|ui| {
        if let UpdatePhase::Available(info) = &phase {
            if primary(ui, p, tr!("Bijwerken en herstarten")).clicked() {
                sh.install_update(ui.ctx(), info.clone(), true);
            }
        }
        if btn(ui, p, BtnKind::Normal, !busy, tr!("Zoek naar update")).clicked() {
            sh.check_update(ui.ctx());
        }
        if normal(ui, p, tr!("Terug naar vorige versie"))
            .on_hover_text(tr!("Bij de volgende start draait de vorige versie weer"))
            .clicked()
        {
            let v = nachtwacht_update::Store::default_store().rollback();
            sh.update.phase = UpdatePhase::Message(match v {
                Some(v) => tr!("Bij de volgende start draait versie {v}.", v = v),
                None => tr!("Bij de volgende start draait de geïnstalleerde versie.").into(),
            });
        }
    });
    ui.add_space(8.0);
    match &phase {
        UpdatePhase::Idle => {}
        UpdatePhase::Checking => {
            ui.horizontal(|ui| {
                crate::fx::orbit_spinner(ui, p, 18.0);
                ui.label(RichText::new(phase.text()).color(p.muted));
            });
        }
        UpdatePhase::Downloading(f) => {
            crate::fx::progress_bar(ui, p, Some(*f), tr!("Update downloaden"));
        }
        UpdatePhase::UpToDate => {
            notice(ui, p, NoticeKind::Good, &phase.text(), None);
        }
        UpdatePhase::Available(_) | UpdatePhase::Installed(_) => {
            notice(ui, p, NoticeKind::Info, &phase.text(), None);
        }
        UpdatePhase::Message(m) => {
            help_text(ui, p, m);
        }
    }
    egui::CollapsingHeader::new(
        RichText::new(tr!("Bronnen en licenties"))
            .size(12.5)
            .color(p.accent),
    )
    .id_salt("bronnen-licenties")
    .show(ui, |ui| {
        help_text(
            ui,
            p,
            tr!("Weer: Open-Meteo. Hemelfoto's: DSS2 (STScI/NASA) via CDS Straatsburg. Objecten: OpenNGC © 2017 Mattia Verga (CC-BY-SA 4.0). Sterren voor plate solving: Big Sky © 2023 Steve Berardi (MIT). Heldere sterren en sterrenbeelden: d3-celestial, onder deze licentie:"),
        );
        ui.add_space(6.0);
        help_text(ui, p, nachtwacht_core::stars::LICENSE);
    });
}

/// Weergave: hoeveel er beweegt (animaties volledig, rustig of uit).
fn display_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    use crate::fx::Level;
    section(ui, p, tr!("WEERGAVE"));
    let cur = sh.settings.data["ui"]["animaties"]
        .as_str()
        .and_then(Level::from_key)
        .unwrap_or(Level::Full);
    let mut v = cur;
    ui.horizontal(|ui| {
        ui.label(tr!("Animaties"));
        segmented(
            ui,
            p,
            &mut v,
            &[
                (Level::Full, tr!("Volledig")),
                (Level::Calm, tr!("Rustig")),
                (Level::Off, tr!("Uit")),
            ],
        );
    });
    if v != cur {
        sh.settings.section_mut("ui")["animaties"] = json!(v.key());
        let _ = sh.settings.save();
    }
    help_text(
        ui,
        p,
        match v {
            Level::Full => tr!("Laadindicatoren, overgangen en een zachte sterrenhemel in lege schermen. Tijdens een opnamenacht staat het decor stil."),
            Level::Calm => tr!("Alleen laadindicatoren en overgangen, geen decor."),
            Level::Off => tr!("Niets beweegt: handig op een trage laptop of voor schermafbeeldingen."),
        },
    );
}

/// Telescoop, camera en montering. Geeft `true` als iets veranderde dat de planning raakt.
fn equipment_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    use nachtwacht_core::settings::CAMERAS;
    section(ui, p, tr!("UITRUSTING"));
    let switched = profile_row(ui, p, sh);
    ui.add_space(8.0);
    let mut eq = sh.settings.equipment();
    let mut o = sh.settings.optics();
    let (mut ch_eq, mut ch_o) = (false, false);
    let w = ui.available_width() - 150.0;
    egui::Grid::new("uitrusting")
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            ui.label(RichText::new(tr!("Telescoop")).strong());
            ch_eq |= ui
                .add(egui::TextEdit::singleline(&mut eq.telescope).desired_width(w))
                .changed();
            ui.end_row();
            ui.label(tr!("Brandpuntsafstand"));
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.focal_length_mm)
                        .speed(1.0)
                        .range(50.0..=5000.0)
                        .suffix(" mm"),
                )
                .on_hover_text(tr!("Met reducer of corrector: de afstand die eruit komt"))
                .changed();
            ui.end_row();
            ui.label(tr!("Opening"));
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.aperture_mm)
                        .speed(1.0)
                        .range(20.0..=1000.0)
                        .suffix(" mm"),
                )
                .changed();
            ui.end_row();
            ui.label(RichText::new(tr!("Camera")).strong());
            ui.horizontal(|ui| {
                ch_eq |= ui
                    .add(egui::TextEdit::singleline(&mut eq.camera).desired_width(w - 110.0))
                    .changed();
                egui::ComboBox::from_id_salt("camera-kies")
                    .selected_text(tr!("Kies…"))
                    .width(96.0)
                    .show_ui(ui, |ui| {
                        for c in CAMERAS {
                            if ui.selectable_label(eq.camera == c.name, c.name).clicked() {
                                eq.camera = c.name.to_string();
                                o.sensor_w_mm = c.sensor_w_mm;
                                o.sensor_h_mm = c.sensor_h_mm;
                                o.pixel_um = c.pixel_um;
                                ch_eq = true;
                                ch_o = true;
                            }
                        }
                    });
            });
            ui.end_row();
            ui.label(tr!("Sensor"));
            ui.horizontal(|ui| {
                ch_o |= ui
                    .add(
                        egui::DragValue::new(&mut o.sensor_w_mm)
                            .speed(0.1)
                            .range(1.0..=60.0)
                            .max_decimals(2)
                            .suffix(" mm"),
                    )
                    .changed();
                ui.label("×");
                ch_o |= ui
                    .add(
                        egui::DragValue::new(&mut o.sensor_h_mm)
                            .speed(0.1)
                            .range(1.0..=60.0)
                            .max_decimals(2)
                            .suffix(" mm"),
                    )
                    .changed();
            });
            ui.end_row();
            ui.label(tr!("Pixelgrootte"));
            ch_o |= ui
                .add(
                    egui::DragValue::new(&mut o.pixel_um)
                        .speed(0.01)
                        .range(0.5..=20.0)
                        .max_decimals(2)
                        .suffix(" µm"),
                )
                .changed();
            ui.end_row();
            ui.label(RichText::new(tr!("Montering")).strong());
            ch_eq |= ui
                .add(egui::TextEdit::singleline(&mut eq.mount).desired_width(w))
                .changed();
            ui.end_row();
        });
    let fov = nachtwacht_core::astro::fov_deg(&o);
    ui.add_space(6.0);
    ui.label(
        RichText::new(tr!(
            "f/{a} · beeldveld {a2}° × {a3}° · {a4}\"/pixel",
            a = format!("{:.1}", o.focal_length_mm / o.aperture_mm.max(1.0)),
            a2 = format!("{:.2}", fov.0),
            a3 = format!("{:.2}", fov.1),
            a4 = format!("{:.2}", nachtwacht_core::astro::pixel_scale(&o))
        ))
        .color(p.accent),
    );
    help_text(
        ui,
        p,
        tr!("Het beeldveld werkt door in Doelen (kader en \"In beeld\") en in de zijbalk."),
    );
    if ch_eq {
        sh.settings.section_mut("equipment").clone_from(&json!(eq));
    }
    if ch_o {
        sh.settings.section_mut("optics").clone_from(&json!(o));
    }
    if ch_eq || ch_o {
        let _ = sh.settings.save();
    }
    ch_o || switched
}

/// De horizon vanaf je plek. Geeft `true` als hij veranderde.
fn horizon_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    section(ui, p, tr!("HORIZON"));
    help_text(ui, p, tr!("Hoe hoog moet een doel staan om vrij te zijn van muren, daken en bomen? Klik of sleep in de grafiek per richting."));
    ui.add_space(4.0);
    let mut hz = sh.settings.horizon();
    let mut changed = horizon_editor(ui, p, &mut hz, 170.0);
    ui.horizontal(|ui| {
        let id = egui::Id::unique("horizon-alles");
        let mut all: f64 = ui.data(|d| d.get_temp(id)).unwrap_or(20.0);
        if normal(ui, p, tr!("Overal"))
            .on_hover_text(tr!("Zet alle richtingen op dezelfde hoogte"))
            .clicked()
        {
            hz = (0..16).map(|i| [i as f64 * 22.5, all]).collect();
            changed = true;
        }
        ui.add(egui::DragValue::new(&mut all).range(0.0..=60.0).suffix("°"));
        ui.data_mut(|d| d.insert_temp(id, all));
        if normal(ui, p, tr!("Importeer NINA-horizon…"))
            .on_hover_text(tr!("Een .hrz-bestand: per regel azimut en hoogte"))
            .clicked()
        {
            if let Some(f) = crate::files::pick_file("", tr!("NINA-horizon"), &["hrz", "txt"]) {
                match std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| nachtwacht_core::settings::parse_nina_horizon(&t))
                {
                    Ok(h) => {
                        hz = h;
                        changed = true;
                        ui.data_mut(|d| {
                            d.insert_temp(
                                egui::Id::unique("horizon-msg"),
                                tr!("{a} punten ingelezen.", a = hz.len()),
                            )
                        });
                    }
                    Err(e) => ui.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("horizon-msg"),
                            crate::files::friendly(tr!("Horizon inlezen"), &e),
                        );
                    }),
                }
            }
        }
    });
    if let Some(m) = ui.data(|d| d.get_temp::<String>(egui::Id::unique("horizon-msg"))) {
        help_text(ui, p, &m);
    }
    if changed {
        sh.settings.data["horizon"] = json!(hz);
        let _ = sh.settings.save();
    }
    changed
}

/// Grenzen voor de meldingen en de telefoonpagina.
fn watch_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    use nachtwacht_core::watch::Limits;
    section(ui, p, tr!("BEWAKING"));
    let mut l = Limits::from_json(&sh.settings.data["watch"]);
    let mut c = false;
    egui::Grid::new("bewaking")
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr!("Guiding-RMS hoger dan"));
            c |= ui
                .add(
                    egui::DragValue::new(&mut l.rms_max)
                        .speed(0.05)
                        .range(0.3..=5.0)
                        .suffix("\""),
                )
                .changed();
            ui.end_row();
            ui.label(tr!("Sterren dikker dan"));
            c |= ui
                .add(
                    egui::DragValue::new(&mut l.hfr_rise_pct)
                        .speed(1.0)
                        .range(5.0..=200.0)
                        .suffix(" %"),
                )
                .changed();
            ui.end_row();
            ui.label(tr!("Dauwmarge kleiner dan"));
            c |= ui
                .add(
                    egui::DragValue::new(&mut l.dew_margin)
                        .speed(0.1)
                        .range(0.0..=10.0)
                        .suffix(" °C"),
                )
                .changed();
            ui.end_row();
            ui.label(tr!("Bewolking meer dan"));
            c |= ui
                .add(
                    egui::DragValue::new(&mut l.cloud_max)
                        .speed(1.0)
                        .range(10.0..=100.0)
                        .suffix(" %"),
                )
                .changed();
            ui.end_row();
        });
    if c {
        let w = sh.settings.section_mut("watch");
        w["rms_max"] = json!(l.rms_max);
        w["hfr_rise_pct"] = json!(l.hfr_rise_pct);
        w["dew_margin"] = json!(l.dew_margin);
        w["cloud_max"] = json!(l.cloud_max);
        let _ = sh.settings.save();
    }
    let watch_text = if sh.settings.nina_enabled() {
        tr!("Bij een melding verschijnt bovenin een balk en knippert Nightgazer in de taakbalk. Bewaken loopt zolang \"Nacht bewaken\" op het tabblad NINA aan staat.")
    } else {
        tr!("Bij een melding verschijnt bovenin een balk en knippert Nightgazer in de taakbalk. De bewaking van opnames werkt via NINA; je eigen sequencer meldt zelf problemen op het tabblad Sequentie.")
    };
    ui.add_space(6.0);
    help_text(ui, p, watch_text);
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
    section(ui, p, tr!("TELEFOONPAGINA"));
    let mut on = sh.settings.data["phone"]["enabled"]
        .as_bool()
        .unwrap_or(false);
    let mut port = sh.settings.data["phone"]["port"].as_u64().unwrap_or(8642) as u32;
    let mut pc = ui
        .horizontal(|ui| {
            let c = switch(ui, p, &mut on).changed();
            ui.label(RichText::new(tr!("Status tonen op je telefoon (thuisnetwerk)")).color(p.ink));
            c
        })
        .inner;
    ui.horizontal(|ui| {
        ui.label(tr!("Poort"));
        pc |= ui
            .add(egui::DragValue::new(&mut port).range(1024..=65535))
            .changed();
    });
    if pc {
        sh.settings.section_mut("phone")["enabled"] = json!(on);
        sh.settings.section_mut("phone")["port"] = json!(port);
        let _ = sh.settings.save();
    }
    let ph = &sh.nina.phone;
    if let Some(e) = ph.error.clone() {
        ui.add_space(4.0);
        if notice(
            ui,
            p,
            NoticeKind::Warning,
            &e,
            Some(tr!("Opnieuw proberen")),
        ) {
            sh.nina.phone.error = None;
        }
    } else if let Some(url) = &ph.url {
        ui.horizontal(|ui| {
            ui.label(tr!("Open op je telefoon:"));
            ui.label(
                RichText::new(url)
                    .family(egui::FontFamily::Monospace)
                    .color(p.accent),
            );
            // korte bevestiging, zodat je ziet dat het kopiëren lukte
            let id = egui::Id::unique("telefoon-gekopieerd");
            let now = ui.input(|i| i.time);
            let at: Option<f64> = ui.data(|d| d.get_temp(id));
            if at.is_some_and(|t| now - t < 2.0) {
                ui.label(RichText::new(tr!("✓ Gekopieerd")).color(p.good_text));
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(250));
            } else if crate::widgets::compact(ui, tr!("Kopiëren")).clicked() {
                ui.ctx().copy_text(url.clone());
                ui.data_mut(|d| d.insert_temp(id, now));
            }
        });
    }
    ui.add_space(6.0);
    help_text(ui, p, tr!("Alleen lezen, zonder knoppen. Telefoon en laptop moeten op hetzelfde wifi zitten. Windows vraagt de eerste keer of Nightgazer het netwerk op mag: kies \"Particuliere netwerken\"."));
    ui.add_space(12.0);
    ui.separator();
    ui.add_space(8.0);
    push_card(ui, p, sh);
}

/// Meldingen op de telefoon via ntfy (zie `nachtwacht_core::push`).
fn push_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    use nachtwacht_core::push::{self, Event, PushConfig};
    section(ui, p, tr!("Meldingen op je telefoon"));
    let mut c = PushConfig::from_settings(&sh.settings.data["meldingen"]);
    let before = c.clone();
    ui.horizontal(|ui| {
        switch(ui, p, &mut c.enabled);
        ui.label(
            RichText::new(tr!("Een melding sturen als er 's nachts iets gebeurt")).color(p.ink),
        );
    });
    if c.enabled && c.topic.trim().is_empty() {
        c.topic = push::suggest_topic();
    }
    if c.enabled {
        let w = (ui.available_width() - 170.0).max(140.0);
        egui::Grid::new("meldingen")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(tr!("Onderwerp"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut c.topic).desired_width(w - 70.0));
                    if crate::widgets::compact(ui, tr!("Nieuw"))
                        .on_hover_text(tr!("Een nieuw willekeurig onderwerp verzinnen"))
                        .clicked()
                    {
                        c.topic = push::suggest_topic();
                    }
                });
                ui.end_row();
                ui.label(tr!("Server"));
                ui.add(egui::TextEdit::singleline(&mut c.server).desired_width(w));
                ui.end_row();
                ui.label(tr!("Toegangstoken"));
                ui.add(
                    egui::TextEdit::singleline(&mut c.token)
                        .password(true)
                        .hint_text(tr!("alleen voor een afgeschermd onderwerp"))
                        .desired_width(w),
                );
                ui.end_row();
            });
        ui.add_space(4.0);
        ui.label(RichText::new(tr!("Melden bij")).size(12.5).color(p.muted));
        egui::Grid::new("melding-soorten")
            .num_columns(3)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                for (i, e) in Event::ALL.into_iter().enumerate() {
                    let label = match e {
                        Event::Finished => tr!("nacht klaar"),
                        Event::Problem => tr!("probleem"),
                        Event::Question => tr!("vraag aan jou"),
                        Event::Clouds => tr!("wolken"),
                        Event::Target => tr!("volgend doel"),
                        Event::Flip => tr!("meridian flip"),
                    };
                    let mut on = !c.off.iter().any(|k| k == e.key());
                    if check(ui, p, &mut on, label).changed() {
                        c.set_wanted(e, on);
                    }
                    if i % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        ui.add_space(6.0);
        let id = egui::Id::unique("melding-proef");
        ui.horizontal(|ui| {
            if btn(
                ui,
                p,
                BtnKind::Normal,
                push::valid_topic(c.topic.trim()),
                tr!("Proefmelding sturen"),
            )
            .clicked()
            {
                let r = push::send_test(&c);
                ui.data_mut(|d| d.insert_temp(id, Some(r)));
            }
        });
        let last: Option<Result<(), String>> = ui.data(|d| d.get_temp(id)).flatten();
        match last {
            Some(Ok(())) => {
                notice(ui, p, NoticeKind::Good, tr!("Verstuurd. Komt hij niet aan, controleer dan of het onderwerp in de app precies hetzelfde is."), None);
            }
            Some(Err(e)) => {
                notice(ui, p, NoticeKind::Error, &e, None);
            }
            None => {}
        }
        ui.add_space(6.0);
        help_text(ui, p, tr!("Zet de gratis app ntfy op je telefoon (Android of iPhone), kies daar \"Abonneren op onderwerp\" en vul hetzelfde onderwerp in. Wie het onderwerp kent kan meelezen, dus houd de willekeurige naam. De berichten gaan via de server van ntfy; er staat alleen in wat er met de nacht gebeurt, geen locatie."));
    } else {
        ui.add_space(4.0);
        help_text(ui, p, tr!("Werkt ook buiten je wifi, anders dan de telefoonpagina: je krijgt een bericht bij wolken, een probleem, een vraag of als de nacht klaar is."));
    }
    if c != before {
        *sh.settings.section_mut("meldingen") = c.to_json();
        let _ = sh.settings.save();
    }
}

/// Instellingen uit "prestaties" toepassen (bij het starten en na een wijziging).
pub fn apply_performance(data: &serde_json::Value) {
    let v = &data["prestaties"];
    par::set_threads(v["kernen"].as_u64().unwrap_or(0) as usize);
    crate::edit::set_work_size(v["werkbeeld"].as_u64().unwrap_or(0) as usize);
}

/// Aantal kernen en grootte van het werkbeeld.
fn performance_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    section(ui, p, tr!("PRESTATIES"));
    let found = par::detected();
    let mut cores = sh.settings.data["prestaties"]["kernen"]
        .as_u64()
        .unwrap_or(0) as usize;
    let mut work = sh.settings.data["prestaties"]["werkbeeld"]
        .as_u64()
        .unwrap_or(0) as usize;
    let (old_cores, old_work) = (cores, work);
    let core_text = |n: usize| -> String {
        if n == 0 {
            tr!("Automatisch ({a})", a = found)
        } else {
            n.to_string()
        }
    };
    let work_text = |n: usize| -> String {
        if n == 0 {
            tr!("{a} px (standaard)", a = crate::edit::WORK)
        } else {
            format!("{n} px")
        }
    };
    egui::Grid::new("prestaties")
        .num_columns(2)
        .spacing([14.0, 8.0])
        .show(ui, |ui| {
            ui.label(tr!("Aantal kernen"));
            egui::ComboBox::from_id_salt("kernen")
                .selected_text(core_text(cores))
                .show_ui(ui, |ui| {
                    for n in std::iter::once(0).chain(1..=found.max(cores)) {
                        ui.selectable_value(&mut cores, n, core_text(n));
                    }
                });
            ui.end_row();
            ui.label(tr!("Werkbeeld"));
            egui::ComboBox::from_id_salt("werkbeeld")
                .selected_text(work_text(work))
                .show_ui(ui, |ui| {
                    for n in [800, 0, 1600, 2400] {
                        ui.selectable_value(&mut work, n, work_text(n));
                    }
                });
            ui.end_row();
        });
    if cores != old_cores || work != old_work {
        sh.settings.section_mut("prestaties")["kernen"] = json!(cores);
        sh.settings.section_mut("prestaties")["werkbeeld"] = json!(work);
        let _ = sh.settings.save();
        apply_performance(&sh.settings.data);
    }
    ui.add_space(4.0);
    ui.label(tr!(
        "Gevonden: {a} logische kernen · nu in gebruik: {b}",
        a = found,
        b = par::threads()
    ));
    ui.add_space(6.0);
    help_text(ui, p, tr!("Minder kernen houdt de laptop koeler en stiller naast de opname; rekenen duurt dan langer. De uitkomst is bij elk aantal kernen precies gelijk."));
    more_help(ui, p, "werkbeeld", tr!("Werkbeeld: de langste zijde van het verkleinde beeld waarop Bewerken elke stap meteen laat zien. Groter toont meer detail, maar elke stap duurt langer. Geldt vanaf het volgende geopende beeld; previews en opslaan rekenen altijd op volle resolutie."));
}
