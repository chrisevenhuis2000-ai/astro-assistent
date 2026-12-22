//! INDI op een apparaatkaart: het adres van de server, *Zoek* en de keuze uit de apparaten
//! die de server meldt. Eén server geldt voor alle soorten apparaat; het zoeken loopt in een
//! eigen thread.

use std::sync::{Arc, Mutex};

use super::*;
use nachtwacht_devices::indi;

/// Wat de server meldde.
#[derive(Debug, Clone, Default)]
pub struct IndiList {
    pub busy: bool,
    pub done: bool,
    pub devices: Vec<(String, Vec<DeviceKind>)>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct IndiEdit {
    /// Adres zoals getypt: `host` of `host:poort`.
    pub address: String,
    /// Laatst gekozen apparaat per soort.
    pub last: [String; 6],
    pub list: Arc<Mutex<IndiList>>,
}

impl Default for IndiEdit {
    fn default() -> Self {
        Self {
            address: "localhost".into(),
            last: Default::default(),
            list: Default::default(),
        }
    }
}

/// `host` of `host:poort` naar host en poort (standaard 7624).
pub fn parse_address(s: &str) -> (String, u16) {
    let s = s.trim();
    match s.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !h.contains(':') => match p.trim().parse::<u16>() {
            Ok(p) if p > 0 => (h.trim().to_string(), p),
            _ => (h.trim().to_string(), indi::DEFAULT_PORT),
        },
        _ => (
            if s.is_empty() { "localhost" } else { s }.to_string(),
            indi::DEFAULT_PORT,
        ),
    }
}

pub fn format_address(host: &str, port: u16) -> String {
    if port == indi::DEFAULT_PORT {
        host.to_string()
    } else {
        format!("{host}:{port}")
    }
}

fn scan(edit: &IndiEdit, ctx: &egui::Context) {
    let (host, port) = parse_address(&edit.address);
    let list = edit.list.clone();
    {
        let mut l = list.lock().unwrap_or_else(|e| e.into_inner());
        if l.busy {
            return;
        }
        l.busy = true;
        l.error = None;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = indi::list_devices(&host, port);
        let mut l = list.lock().unwrap_or_else(|e| e.into_inner());
        l.busy = false;
        l.done = true;
        match r {
            Ok(d) => l.devices = d,
            Err(e) => {
                l.devices.clear();
                l.error = Some(e.to_string());
            }
        }
        drop(l);
        ctx.request_repaint();
    });
}

pub fn indi_fields(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    kind: DeviceKind,
    ctx: &egui::Context,
    connected: bool,
) {
    let i = idx(kind);
    let cur = match &sh.devices.choices[i] {
        DriverChoice::Indi { apparaat, .. } => apparaat.clone(),
        _ => String::new(),
    };
    let list = sh
        .devices
        .indi
        .list
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut changed = false;
    let mut pick: Option<String> = None;
    ui.add_enabled_ui(!connected, |ui| {
        native::field_row(ui, p, tr!("Server"), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let w = (ui.available_width() - 62.0).max(90.0);
            let r = ui
                .add(
                    egui::TextEdit::singleline(&mut sh.devices.indi.address)
                        .desired_width(w)
                        .hint_text("raspberrypi.local"),
                )
                .on_hover_text(tr!(
                    "Naam of IP-adres van de computer waar indiserver draait, met :poort erachter als dat niet 7624 is"
                ));
            changed |= r.lost_focus() && r.changed() || r.changed();
            if list.busy {
                crate::fx::orbit_spinner(ui, p, 18.0);
            } else if crate::widgets::compact(ui, tr!("Zoek"))
                .on_hover_text(tr!("Vraag de INDI-server welke apparaten hij heeft"))
                .clicked()
            {
                scan(&sh.devices.indi, ctx);
            }
        });
        // de apparaten van deze soort; meldt de server geen soort, dan allemaal
        let mine: Vec<&String> = list
            .devices
            .iter()
            .filter(|d| d.1.is_empty() || d.1.contains(&kind))
            .map(|d| &d.0)
            .collect();
        native::field_row(ui, p, tr!("Apparaat"), |ui| {
            let shown = if cur.is_empty() {
                tr!("Kies een apparaat").to_string()
            } else {
                cur.clone()
            };
            egui::ComboBox::from_id_salt(("indi-apparaat", i))
                .selected_text(shown)
                .width(ui.available_width())
                .truncate()
                .show_ui(ui, |ui| {
                    for d in &mine {
                        if ui
                            .add(egui::Button::selectable(**d == cur, d.as_str()))
                            .clicked()
                        {
                            pick = Some((*d).clone());
                        }
                    }
                    if mine.is_empty() {
                        ui.label(
                            RichText::new(if list.done {
                                tr!("De server heeft geen apparaat van deze soort")
                            } else {
                                tr!("Klik eerst op Zoek")
                            })
                            .size(12.0)
                            .color(p.muted),
                        );
                    }
                });
        });
    });
    if let Some(e) = &list.error {
        ui.add(egui::Label::new(RichText::new(e).size(11.5).color(p.warning)).wrap());
    }
    if let Some(d) = pick {
        sh.devices.indi.last[i] = d;
        changed = true;
    }
    if changed {
        let (host, poort) = parse_address(&sh.devices.indi.address);
        let c = DriverChoice::Indi {
            host,
            poort,
            apparaat: sh.devices.indi.last[i].clone(),
        };
        if sh.devices.choices[i] != c {
            sh.devices.choices[i] = c;
            sh.dev_choice_changed(kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_with_and_without_port() {
        assert_eq!(parse_address("pi.local"), ("pi.local".into(), 7624));
        assert_eq!(
            parse_address(" 192.168.1.20:7625 "),
            ("192.168.1.20".into(), 7625)
        );
        assert_eq!(parse_address(""), ("localhost".into(), 7624));
        assert_eq!(parse_address("pi:abc"), ("pi".into(), 7624));
        assert_eq!(format_address("pi", 7624), "pi");
        assert_eq!(format_address("pi", 7000), "pi:7000");
    }
}
