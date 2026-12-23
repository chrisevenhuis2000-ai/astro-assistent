//! Procesconsole van *Bewerken*: een logboek van alles wat er gebeurt (laden, elke stap met
//! zijn instellingen en duur, opslaan, fouten) plus een opdrachtregel. Opdrachten zijn
//! Nederlands, met Engelse namen als alias.

use crate::theme::Palette;
use eframe::egui::{self, RichText, Ui};
use nachtwacht_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Ok,
    Warn,
    Error,
    /// Een opdracht die je zelf typte.
    Input,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub time: String,
    pub level: Level,
    pub text: String,
}

/// Standaard dicht tot er een beeld open is (zie `opened_image`) of je hem zelf opent.
#[derive(Default)]
pub struct Console {
    pub lines: Vec<Line>,
    pub input: String,
    pub open: bool,
    /// Zelf open- of dichtgeklapt: dan klapt hij niet meer vanzelf open.
    pub touched: bool,
    /// Eerder getypte opdrachten (pijltje omhoog).
    pub history: Vec<String>,
    pub hist_pos: Option<usize>,
}

impl Console {
    pub const MAX: usize = 2000;

    pub fn log(&mut self, level: Level, text: impl Into<String>) {
        let text = text.into();
        for (i, part) in text.lines().enumerate() {
            self.lines.push(Line {
                time: if i == 0 {
                    chrono::Local::now().format("%H:%M:%S").to_string()
                } else {
                    String::new()
                },
                level,
                text: part.to_string(),
            });
        }
        if self.lines.len() > Self::MAX {
            let cut = self.lines.len() - Self::MAX;
            self.lines.drain(..cut);
        }
    }

    /// Er is een beeld geopend: de console openklappen, tenzij je hem zelf al open of dicht
    /// had gezet.
    pub fn opened_image(&mut self) {
        if !self.touched {
            self.open = true;
        }
    }

    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|l| format!("{} {}", l.time, l.text))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Een opdracht uit de opdrachtregel.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Help,
    Clear,
    Open(String),
    /// Een beeld erbij openen, in een nieuw tabje.
    OpenTab(String),
    Apply,
    Undo,
    Redo,
    /// Kies een proces (naam of sleutel, bv. "ruis").
    Process(String),
    /// Zet een instelling van het open proces: `zet sterkte 0.8`.
    Set(String, String),
    Preset(String),
    /// masker helderheid|sterren|bereik|kleur|uit|omkeren|tonen|aan
    Mask(String),
    Workflow(String),
    SaveFull,
    ProjectSave(Option<String>),
    ProjectOpen(String),
    Zoom(String),
    Stf(String),
    /// Preview als x0 y0 x1 y1 (0..1), of zonder getallen: tekenmodus.
    Preview(Option<[f32; 4]>),
    Batch(String, String),
    Abort,
    Status,
    /// Kleurkalibratie meten (zoals de knop Meten), of bij Deconvolutie de PSF.
    Measure,
    /// Laag over het beeld: model, sterren of uit.
    Show(String),
}

/// Lijst voor `help`: opdracht en uitleg.
pub fn help() -> Vec<(&'static str, &'static str)> {
    vec![
        ("help", tr!("deze lijst")),
        ("wis", tr!("console leegmaken (clear)")),
        ("open <pad>", tr!("een FITS-beeld openen")),
        (
            "erbij <pad>",
            tr!("een beeld erbij openen, in een nieuw tabje"),
        ),
        ("proces <naam>", tr!("proces kiezen, bv. proces ruis")),
        (
            "zet <instelling> <waarde>",
            tr!("instelling van het open proces, bv. zet sterkte 0.8"),
        ),
        ("preset <naam>", tr!("preset van het open proces laden")),
        (
            "masker <soort|uit|omkeren|tonen|aan>",
            tr!("masker kiezen of schakelen"),
        ),
        ("toepassen", tr!("open proces toepassen (F5)")),
        ("ongedaan / opnieuw", tr!("historie terug of vooruit")),
        ("werkstroom <naam>", tr!("bewaarde werkstroom toepassen")),
        (
            "opslaan",
            tr!("op volle resolutie opslaan (FITS, PNG, JPG)"),
        ),
        (
            "project opslaan [pad] / project open <pad>",
            tr!("project bewaren of openen"),
        ),
        ("zoom <passend|1:1|getal>", tr!("zoomniveau")),
        ("stf <auto|gekoppeld|uit>", tr!("schermstretch")),
        (
            "preview [x0 y0 x1 y1]",
            tr!("preview maken (zonder getallen: tekenen)"),
        ),
        (
            "batch <map> <werkstroom>",
            tr!("werkstroom op alle FITS in een map"),
        ),
        (
            "meten",
            tr!("kleurkalibratie meten, of bij Deconvolutie de PSF op het hele beeld"),
        ),
        (
            "toon <model|sterren|uit>",
            tr!("achtergrondmodel of sterrenlaag over het beeld tonen"),
        ),
        ("afbreken", tr!("lopend werk stoppen")),
        ("status", tr!("wat er open staat")),
    ]
}

/// Lees een opdrachtregel. Aanhalingstekens houden een pad met spaties bij elkaar.
pub fn parse(line: &str) -> Result<Command, String> {
    let words = split(line);
    let Some(first) = words.first() else {
        return Err(tr!("Lege opdracht").into());
    };
    let rest = |i: usize| words[i..].join(" ");
    let need = |i: usize, what: &str| -> Result<String, String> {
        words
            .get(i)
            .map(|_| rest(i))
            .ok_or_else(|| tr!("{a} ontbreekt", a = what))
    };
    let cmd = first.to_lowercase();
    Ok(match cmd.as_str() {
        "help" | "hulp" | "?" => Command::Help,
        "wis" | "clear" | "cls" => Command::Clear,
        "open" | "openen" => Command::Open(need(1, tr!("Pad"))?),
        "erbij" | "tab" => Command::OpenTab(need(1, tr!("Pad"))?),
        "toepassen" | "apply" | "f5" => Command::Apply,
        "ongedaan" | "undo" => Command::Undo,
        "opnieuw" | "redo" => Command::Redo,
        "proces" | "process" => Command::Process(need(1, tr!("Naam"))?),
        "zet" | "set" => {
            let key = words.get(1).ok_or(tr!("Instelling ontbreekt"))?;
            let val = need(2, tr!("Waarde"))?;
            Command::Set(key.clone(), val)
        }
        "preset" => Command::Preset(need(1, tr!("Naam"))?),
        "masker" | "mask" => Command::Mask(need(1, tr!("Soort"))?.to_lowercase()),
        "werkstroom" | "workflow" | "script" => Command::Workflow(need(1, tr!("Naam"))?),
        "opslaan" | "save" => Command::SaveFull,
        "project" => match words.get(1).map(|w| w.to_lowercase()).as_deref() {
            Some("opslaan") | Some("save") => Command::ProjectSave(words.get(2).map(|_| rest(2))),
            Some("open") | Some("openen") | Some("load") => {
                Command::ProjectOpen(need(2, tr!("Pad"))?)
            }
            _ => return Err(tr!("Gebruik: project opslaan [pad] of project open <pad>").into()),
        },
        "zoom" => Command::Zoom(need(1, tr!("Niveau"))?.to_lowercase()),
        "stf" => Command::Stf(need(1, tr!("Stand"))?.to_lowercase()),
        "preview" => {
            if words.len() == 1 {
                Command::Preview(None)
            } else if words.len() == 5 {
                let mut r = [0f32; 4];
                for (i, w) in words[1..].iter().enumerate() {
                    r[i] = w
                        .replace(',', ".")
                        .parse::<f32>()
                        .map_err(|_| tr!("Geen getal: {a}", a = w))?;
                    if !(0.0..=1.0).contains(&r[i]) {
                        return Err(tr!("Getallen tussen 0 en 1").into());
                    }
                }
                Command::Preview(Some(r))
            } else {
                return Err(tr!("Gebruik: preview of preview x0 y0 x1 y1").into());
            }
        }
        "batch" => {
            let dir = words.get(1).ok_or(tr!("Map ontbreekt"))?.clone();
            Command::Batch(dir, need(2, tr!("Werkstroom"))?)
        }
        "afbreken" | "abort" | "stop" => Command::Abort,
        "status" => Command::Status,
        "meten" | "measure" => Command::Measure,
        "toon" | "show" => {
            Command::Show(need(1, tr!("Laag (model, sterren of uit)"))?.to_lowercase())
        }
        _ => return Err(tr!("Onbekende opdracht: {a} (typ help)", a = first)),
    })
}

fn split(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.trim().chars() {
        match ch {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Zet een instelling van een stap via zijn JSON-naam: getal, true/false of lijst "1,2,3".
pub fn set_param(
    step: &nachtwacht_imaging::workflow::Step,
    key: &str,
    value: &str,
) -> Result<nachtwacht_imaging::workflow::Step, String> {
    let mut v = serde_json::to_value(step).map_err(|e| e.to_string())?;
    let obj = v
        .as_object_mut()
        .ok_or(tr!("Deze stap heeft geen instellingen"))?;
    let key = key.replace('-', "_");
    let Some(old) = obj.get(&key).cloned() else {
        let names: Vec<_> = obj
            .keys()
            .filter(|k| *k != "stap" && *k != "soort")
            .cloned()
            .collect();
        return Err(tr!(
            "Onbekende instelling {a}. Mogelijk: {a2}",
            a = key,
            a2 = names.join(", ")
        ));
    };
    let num = |s: &str| s.trim().replace(',', ".").parse::<f64>();
    let new = match old {
        serde_json::Value::Bool(_) => match value.to_lowercase().as_str() {
            "true" | "ja" | "aan" | "1" => serde_json::Value::Bool(true),
            "false" | "nee" | "uit" | "0" => serde_json::Value::Bool(false),
            _ => return Err(tr!("Verwacht ja of nee").into()),
        },
        serde_json::Value::Number(n) if n.is_u64() || n.is_i64() => {
            // gehele instelling (iteraties, raster…): geen 30.0 maar 30
            let v = num(value).map_err(|_| tr!("Verwacht een getal"))?;
            if v.fract() != 0.0 || v < 0.0 {
                return Err(tr!("Verwacht een geheel getal").into());
            }
            serde_json::json!(v as u64)
        }
        serde_json::Value::Number(_) => {
            serde_json::json!(num(value).map_err(|_| tr!("Verwacht een getal"))?)
        }
        // retouchevlekken: "x y straal" of "x y straal bronx brony", gescheiden door | of ;
        serde_json::Value::Array(_) if key == "vlekken" => {
            let v = value.trim().to_lowercase();
            if v == "geen" || v == "leeg" {
                serde_json::json!([])
            } else {
                let spots: Result<Vec<serde_json::Value>, String> = value
                    .split([';', '|'])
                    .filter(|s| !s.trim().is_empty())
                    .map(|one| {
                        let n: Vec<f64> = one
                            .split_whitespace()
                            .map(num)
                            .collect::<Result<_, _>>()
                            .map_err(|_| {
                                tr!("Verwacht vlekken als x y straal (0..1)").to_string()
                            })?;
                        match n.as_slice() {
                            [x, y, r] => Ok(serde_json::json!({"x": x, "y": y, "straal": r})),
                            [x, y, r, bx, by] => Ok(
                                serde_json::json!({"x": x, "y": y, "straal": r, "bron": [bx, by]}),
                            ),
                            _ => Err(tr!("Verwacht vlekken als x y straal (0..1)").into()),
                        }
                    })
                    .collect();
                serde_json::json!(spots?)
            }
        }
        // beelden voor PixelMath: naam=bestand, gescheiden door ;
        serde_json::Value::Array(_) if key == "bronnen" => {
            let list: Result<Vec<serde_json::Value>, String> = value
                .split(';')
                .filter(|s| !s.trim().is_empty())
                .map(|one| {
                    one.split_once('=')
                        .map(|(n, f)| serde_json::json!({"naam": n.trim(), "pad": f.trim()}))
                        .ok_or_else(|| tr!("Verwacht beelden als naam=bestand").to_string())
                })
                .collect();
            serde_json::json!(list?)
        }
        // matrix (formule van een palet, dualbandrespons): rijen R; G; B, getallen met spaties
        serde_json::Value::Array(a) if key == "formule" || key == "matrix" => {
            let cols = a
                .first()
                .and_then(|r| r.as_array())
                .map(|r| r.len())
                .unwrap_or(0);
            let rows: Vec<Vec<f64>> = value
                .split([';', '|'])
                .filter(|s| !s.trim().is_empty())
                .map(|r| {
                    r.split_whitespace()
                        .map(num)
                        .collect::<Result<Vec<f64>, _>>()
                })
                .collect::<Result<_, _>>()
                .map_err(|_| {
                    tr!("Verwacht een matrix: rijen R; G; B met getallen, bv. 1 0 0; 0 1 0; 0 0 1")
                })?;
            if rows.len() != a.len() || rows.iter().any(|r| r.len() != cols) {
                return Err(tr!(
                    "Verwacht {a} rijen van {b} getallen, gescheiden door ;",
                    a = a.len(),
                    b = cols
                ));
            }
            serde_json::json!(rows)
        }
        // lijst van punten (steunpunten): "x y; x y; …" (of met |), of "geen"
        serde_json::Value::Array(a)
            if a.first().is_some_and(|v| v.is_array()) || key == "punten" =>
        {
            let v = value.trim().to_lowercase();
            if v == "geen" || v == "leeg" || v == "none" {
                serde_json::json!([])
            } else {
                let pts: Result<Vec<[f64; 2]>, String> = value
                    .split([';', '|'])
                    .filter(|s| !s.trim().is_empty())
                    .map(|pair| {
                        let xy: Vec<f64> = pair
                            .split_whitespace()
                            .map(num)
                            .collect::<Result<_, _>>()
                            .map_err(|_| tr!("Verwacht punten als x y; x y (0..1)").to_string())?;
                        match xy.as_slice() {
                            [x, y] if (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y) => {
                                Ok([*x, *y])
                            }
                            _ => Err(tr!("Verwacht punten als x y; x y (0..1)").into()),
                        }
                    })
                    .collect();
                serde_json::json!(pts?)
            }
        }
        serde_json::Value::Array(_) => {
            let list: Result<Vec<f64>, _> = value
                .split(['/', ';', ' '])
                .filter(|s| !s.is_empty())
                .map(num)
                .collect();
            serde_json::json!(list.map_err(|_| tr!("Verwacht een lijst getallen, bv. 3/2.5/2"))?)
        }
        serde_json::Value::String(_) => serde_json::Value::String(value.to_string()),
        _ => return Err(tr!("Deze instelling kan hier niet").into()),
    };
    obj.insert(key, new);
    serde_json::from_value(v).map_err(|e| e.to_string())
}

/// Console tekenen. Geeft een ingevoerde opdracht terug, en of op Afbreken is geklikt.
pub fn show(ui: &mut Ui, p: &Palette, c: &mut Console, busy: bool) -> (Option<String>, bool) {
    let mut entered = None;
    let mut abort = false;
    ui.horizontal(|ui| {
        let arrow = if c.open { "▾" } else { "▸" };
        if ui
            .add(
                egui::Button::new(
                    RichText::new(format!("{arrow}  {}", tr!("PROCESCONSOLE")))
                        .size(11.0)
                        .family(egui::FontFamily::Monospace)
                        .color(p.muted),
                )
                .frame(false),
            )
            .clicked()
        {
            c.open = !c.open;
            c.touched = true;
        }
        ui.label(
            RichText::new(tr!("{a} regels", a = c.lines.len()))
                .size(11.0)
                .color(p.faint),
        );
        // knoppen alleen als de console open is of er iets loopt: ingeklapt blijft het rustig
        if !c.open && !busy {
            return;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::widgets::compact(ui, tr!("Wissen")).clicked() {
                c.lines.clear();
            }
            if crate::widgets::compact(ui, tr!("Kopiëren")).clicked() {
                ui.ctx().copy_text(c.text());
            }
            // Afbreken: rood zolang er iets loopt, anders rustig grijs
            let b = if busy {
                egui::Button::new(RichText::new(tr!("Afbreken")).color(p.critical))
                    .fill(p.critical.gamma_multiply(0.14))
                    .stroke(egui::Stroke::new(1.0, p.critical.gamma_multiply(0.65)))
            } else {
                egui::Button::new(RichText::new(tr!("Afbreken")).color(p.faint))
            }
            .small()
            .min_size(egui::vec2(24.0, 24.0))
            .corner_radius(egui::CornerRadius::same(crate::widgets::RADIUS));
            if ui
                .add_enabled(busy, b)
                .on_hover_text(tr!("Stopt het lopende werk na de huidige stap (Esc)"))
                .clicked()
            {
                abort = true;
            }
            if busy {
                crate::fx::orbit_spinner(ui, p, 16.0);
            }
        });
    });
    if !c.open {
        return (None, abort);
    }
    let mono = egui::FontId::monospace(11.5);
    egui::Frame::new()
        .fill(p.night)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let sa = egui::ScrollArea::vertical()
                .id_salt("procesconsole")
                .max_height(150.0)
                .auto_shrink([false, true])
                .stick_to_bottom(true);
            sa.show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.spacing_mut().interact_size.y = 14.0;
                if c.lines.is_empty() {
                    ui.label(
                        RichText::new(tr!("Hier komt elke stap met zijn instellingen en duur. Typ help voor de opdrachten."))
                            .font(mono.clone())
                            .color(p.faint),
                    );
                }
                for l in &c.lines {
                    let (mark, col) = match l.level {
                        Level::Info => ("·", p.ink),
                        Level::Ok => ("✓", p.good),
                        Level::Warn => ("!", p.warning),
                        Level::Error => ("×", p.critical),
                        Level::Input => ("›", p.accent),
                    };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(RichText::new(format!("{:8}", l.time)).font(mono.clone()).color(p.faint));
                        ui.label(RichText::new(mark).font(mono.clone()).color(col));
                        ui.add(
                            egui::Label::new(RichText::new(&l.text).font(mono.clone()).color(
                                if l.level == Level::Info { p.ink } else { col.lerp_to_gamma(p.ink, 0.35) },
                            ))
                            .wrap(),
                        );
                    });
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("›").font(mono.clone()).color(p.accent));
                let id = egui::Id::unique("console-invoer");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut c.input)
                        .id(id)
                        .font(mono.clone())
                        .frame(egui::Frame::NONE)
                        .hint_text(tr!("opdracht, bv. proces ruis · zet sterkte 0.8 · toepassen · help"))
                        .desired_width(ui.available_width()),
                );
                if r.has_focus() {
                    let up = ui.input(|i| i.key_pressed(egui::Key::ArrowUp));
                    let down = ui.input(|i| i.key_pressed(egui::Key::ArrowDown));
                    if (up || down) && !c.history.is_empty() {
                        let n = c.history.len();
                        let pos = match (c.hist_pos, up) {
                            (None, true) => n - 1,
                            (Some(i), true) => i.saturating_sub(1),
                            (Some(i), false) => (i + 1).min(n - 1),
                            (None, false) => n - 1,
                        };
                        c.hist_pos = Some(pos);
                        c.input = c.history[pos].clone();
                    }
                }
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    let line = c.input.trim().to_string();
                    if !line.is_empty() {
                        c.history.push(line.clone());
                        c.hist_pos = None;
                        entered = Some(line);
                    }
                    c.input.clear();
                    ui.memory_mut(|m| m.request_focus(id));
                }
            });
        });
    (entered, abort)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nachtwacht_imaging::workflow::{Kind, Step};

    #[test]
    fn parses_commands() {
        assert_eq!(parse("help").unwrap(), Command::Help);
        assert_eq!(
            parse("  proces   ruis ").unwrap(),
            Command::Process("ruis".into())
        );
        assert_eq!(
            parse("zet sterkte 0,8").unwrap(),
            Command::Set("sterkte".into(), "0,8".into())
        );
        assert_eq!(
            parse("open \"C:/Mijn beelden/m42.fits\"").unwrap(),
            Command::Open("C:/Mijn beelden/m42.fits".into())
        );
        assert_eq!(
            parse("project opslaan").unwrap(),
            Command::ProjectSave(None)
        );
        assert_eq!(
            parse("preview 0.1 0.2 0.3 0.4").unwrap(),
            Command::Preview(Some([0.1, 0.2, 0.3, 0.4]))
        );
        assert_eq!(parse("preview").unwrap(), Command::Preview(None));
        assert_eq!(
            parse("batch /nacht basis").unwrap(),
            Command::Batch("/nacht".into(), "basis".into())
        );
        assert!(parse("preview 2 0 0 0").is_err());
        assert!(parse("vlieg").is_err());
        assert!(parse("zet sterkte").is_err());
        assert_eq!(parse("undo").unwrap(), Command::Undo);
        assert_eq!(parse("meten").unwrap(), Command::Measure);
        assert_eq!(
            parse("toon Sterren").unwrap(),
            Command::Show("sterren".into())
        );
        assert!(parse("toon").is_err());
    }

    #[test]
    fn set_param_handles_combine_steps() {
        let s = Kind::Combineren.default_step();
        let s = set_param(&s, "ha", "/data/Ha.fits").unwrap();
        let s = set_param(&s, "modus", "eigen").unwrap();
        let s = set_param(&s, "formule", "0.2 0 0.8; 0,7 0.3 0; 0 1 0").unwrap();
        let s = set_param(&s, "gewichten", "1/2/1").unwrap();
        let Step::Combineren {
            ha,
            formule,
            gewichten,
            ..
        } = &s
        else {
            panic!("{s:?}")
        };
        assert_eq!(ha, "/data/Ha.fits");
        assert_eq!(formule[1], [0.7, 0.3, 0.0]);
        assert_eq!(gewichten, &[1.0, 2.0, 1.0]);
        assert!(set_param(&s, "formule", "1 0; 0 1").is_err());
        assert!(set_param(&s, "modus", "regenboog").is_err());
        let d = Kind::Dualband.default_step();
        let d = set_param(&d, "matrix", "1 0.1; 0.1 0.6; 0 0.5").unwrap();
        let Step::Dualband { matrix, .. } = d else {
            panic!()
        };
        assert_eq!(matrix[2], [0.0, 0.5]);
    }

    #[test]
    fn set_param_changes_numbers_bools_and_lists() {
        let s = Kind::Ruis.default_step();
        let s = set_param(&s, "sterkte", "0,5").unwrap();
        let s = set_param(&s, "kleurruis", "nee").unwrap();
        let s = set_param(&s, "drempels", "3/2/1").unwrap();
        assert_eq!(
            s,
            Step::Ruis {
                drempels: vec![3.0, 2.0, 1.0],
                sterkte: 0.5,
                kleurruis: false
            }
        );
        assert!(set_param(&s, "vliegen", "1").is_err());
        assert!(set_param(&s, "sterkte", "veel").is_err());
    }

    #[test]
    fn set_param_handles_the_new_steps() {
        let g = Kind::GradientPunten.default_step();
        let g = set_param(&g, "punten", "0.1 0.2; 0,5 0,9").unwrap();
        let g = set_param(&g, "automatisch", "nee").unwrap();
        let g = set_param(&g, "modus", "delen").unwrap();
        match &g {
            Step::GradientPunten {
                punten,
                automatisch,
                modus,
                ..
            } => {
                assert_eq!(punten.len(), 2);
                assert!((punten[1][0] - 0.5).abs() < 1e-6);
                assert!(!automatisch);
                assert_eq!(*modus, nachtwacht_imaging::workflow::GradientMode::Delen);
            }
            s => panic!("{s:?}"),
        }
        assert!(set_param(&g, "punten", "2 2").is_err());
        assert!(set_param(&g, "modus", "vermenigvuldigen").is_err());
        // | mag ook (NACHTWACHT_EDIT_CMDS splitst zelf al op ;)
        let g3 = set_param(&g, "punten", "0.1 0.1|0.9 0.1|0.5 0.9").unwrap();
        assert!(matches!(g3, Step::GradientPunten { ref punten, .. } if punten.len() == 3));
        let g = set_param(&g, "punten", "geen").unwrap();
        assert!(matches!(g, Step::GradientPunten { ref punten, .. } if punten.is_empty()));
        let k = set_param(
            &Kind::Kleurkalibratie.default_step(),
            "factoren",
            "1.1/1/0.9",
        )
        .unwrap();
        assert!(k.is_measured());
        let t = set_param(&Kind::SterrenTerug.default_step(), "menging", "screen").unwrap();
        assert!(t.summary().contains("screen"));
        let d = set_param(&Kind::Deconvolutie.default_step(), "iteraties", "30").unwrap();
        assert!(d.summary().contains("30"));
    }

    #[test]
    fn log_keeps_a_limit() {
        let mut c = Console::default();
        for i in 0..(Console::MAX + 10) {
            c.log(Level::Info, format!("{i}"));
        }
        assert_eq!(c.lines.len(), Console::MAX);
        assert_eq!(
            c.lines.last().unwrap().text,
            format!("{}", Console::MAX + 9)
        );
    }
}
