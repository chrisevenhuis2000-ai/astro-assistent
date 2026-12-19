//! Instellingen die alleen een iOptron-montering heeft: geleidesnelheid, eigen hoogtegrens,
//! gedrag bij de meridiaan, hoogste richtsnelheid, GPS en tijdbron, en de nulpositie.
//!
//! Alles gaat via de [`IoptronControl`] die bij het koppelen van de montering bewaard is (hij
//! deelt de poort met de hub). Lezen en toepassen gebeurt in een werkthread; na elk toepassen
//! lezen we de waarde terug, zodat je ziet wat de montering nu echt heeft.

use super::*;
use nachtwacht_devices::ioptron::protocol::{arrow_speed_deg_s, model_for};
use nachtwacht_devices::ioptron::{
    GpsStatus, IoptronControl, IoptronExtras, MeridianBehaviour, TimeSource,
};

/// De instellingen met een eigen *Toepassen*.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Guide = 0,
    AltLimit = 1,
    Meridian = 2,
    MaxSlew = 3,
    Zero = 4,
}

const ROWS: usize = 5;

/// Bericht van de werkthread.
pub enum IoptMsg {
    /// Alles gelezen (na verbinden of *Opnieuw lezen*).
    Read(Result<Box<IoptronExtras>, String>),
    /// Eén instelling toegepast en daarna alles teruggelezen.
    Applied(Row, Result<Box<IoptronExtras>, String>),
}

#[derive(Default)]
pub struct IoptronUi {
    /// Bediening van de gekoppelde iOptron-montering (`None` bij een andere driver).
    pub control: Option<IoptronControl>,
    pub extras: Option<IoptronExtras>,
    pub reading: bool,
    pub read_error: Option<String>,
    busy: [bool; ROWS],
    /// Uitkomst per instelling: tekst, is fout.
    result: [Option<(String, bool)>; ROWS],
    // velden
    guide_ra: f64,
    guide_dec: f64,
    alt_limit: i32,
    mer_flip: bool,
    mer_deg: u8,
    max_slew: u8,
    pub confirm_zero: bool,
    was_connected: bool,
}

impl IoptronUi {
    /// Nieuwe montering gekoppeld (of geen iOptron meer): alles vergeten.
    pub fn reset(&mut self, control: Option<IoptronControl>) {
        *self = IoptronUi {
            control,
            ..Default::default()
        };
    }

    fn load_row(&mut self, x: &IoptronExtras, row: Row) {
        match row {
            Row::Guide => (self.guide_ra, self.guide_dec) = x.guide_rates,
            Row::AltLimit => self.alt_limit = x.altitude_limit_deg,
            Row::Meridian => {
                self.mer_flip = x.meridian.flip;
                self.mer_deg = x.meridian.degrees;
            }
            Row::MaxSlew => self.max_slew = x.max_slew_speed,
            Row::Zero => {}
        }
    }

    fn load_all(&mut self, x: &IoptronExtras) {
        for r in [Row::Guide, Row::AltLimit, Row::Meridian, Row::MaxSlew] {
            self.load_row(x, r);
        }
    }

    /// Verwerk een bericht van de werkthread.
    pub fn handle(&mut self, m: IoptMsg) {
        match m {
            IoptMsg::Read(r) => {
                self.reading = false;
                match r {
                    Ok(x) => {
                        self.load_all(&x);
                        self.extras = Some(*x);
                        self.read_error = None;
                    }
                    Err(e) => self.read_error = Some(e),
                }
            }
            IoptMsg::Applied(row, r) => {
                self.busy[row as usize] = false;
                self.result[row as usize] = Some(match r {
                    Ok(x) => {
                        self.load_row(&x, row);
                        let text = applied_text(row, &x);
                        self.extras = Some(*x);
                        (text, false)
                    }
                    Err(e) => (e, true),
                });
            }
        }
    }
}

/// "Toegepast" met de waarde die de montering daarna meldt.
fn applied_text(row: Row, x: &IoptronExtras) -> String {
    let now = match row {
        Row::Guide => tr!(
            "RA {ra}×, Dec {dec}×",
            ra = format!("{:.2}", x.guide_rates.0),
            dec = format!("{:.2}", x.guide_rates.1)
        ),
        Row::AltLimit => format!("{}°", x.altitude_limit_deg),
        Row::Meridian => meridian_text(x.meridian),
        Row::MaxSlew => speed_label(
            x.max_slew_speed,
            model_for(&x.model_code).map_or(1440.0, |m| m.max_arrow),
        ),
        Row::Zero => return tr!("Nulpositie ingesteld").to_string(),
    };
    tr!("Toegepast · de montering meldt nu {v}", v = now)
}

fn meridian_text(m: MeridianBehaviour) -> String {
    if m.flip {
        tr!("omslaan {d}° voorbij de meridiaan", d = m.degrees)
    } else {
        tr!("stoppen {d}° voorbij de meridiaan", d = m.degrees)
    }
}

fn gps_text(g: GpsStatus) -> (&'static str, bool) {
    match g {
        GpsStatus::None => (tr!("geen GPS (of defect)"), false),
        GpsStatus::NoFix => (tr!("aanwezig, nog geen ontvangst"), false),
        GpsStatus::Valid => (tr!("geldige tijd en plaats"), true),
    }
}

fn time_source_text(t: TimeSource) -> String {
    match t {
        TimeSource::Serial => tr!("via de computer (poort)").to_string(),
        TimeSource::HandController => tr!("ingetikt op de handcontroller").to_string(),
        TimeSource::Gps => tr!("GPS").to_string(),
        TimeSource::Unknown(n) => tr!("onbekend ({n})", n = n),
    }
}

/// Snelheid n (7..9) als "256× · 1,07°/s".
fn speed_label(n: u8, max_arrow: f64) -> String {
    let deg_s = arrow_speed_deg_s(n, max_arrow);
    let mult = deg_s / arrow_speed_deg_s(1, max_arrow);
    format!("{n} · {mult:.0}× · {deg_s:.2}°/s")
}

impl Shared {
    /// Lees alle iOptron-instellingen (werkthread).
    pub fn iopt_read(&mut self, ctx: &egui::Context) {
        let Some(c) = self.devices.iopt.control.clone() else {
            return;
        };
        if self.devices.iopt.reading {
            return;
        }
        self.devices.iopt.reading = true;
        self.dev_spawn(ctx, move || {
            DevMsg::Ioptron(IoptMsg::Read(
                c.read_extras().map(Box::new).map_err(|e| e.to_string()),
            ))
        });
    }

    /// Pas één instelling toe en lees daarna alles terug (werkthread).
    fn iopt_apply(
        &mut self,
        ctx: &egui::Context,
        row: Row,
        f: impl FnOnce(&IoptronControl) -> nachtwacht_devices::Result<()> + Send + 'static,
    ) {
        let Some(c) = self.devices.iopt.control.clone() else {
            return;
        };
        let u = &mut self.devices.iopt;
        u.busy[row as usize] = true;
        u.result[row as usize] = None;
        let what = row_title(row);
        if let Some(h) = &self.devices.hub {
            h.log(
                Some(DeviceKind::Mount),
                nachtwacht_devices::manager::EventLevel::Info,
                tr!("iOptron: {what} toepassen", what = what),
            );
        }
        let hub = self.devices.hub.clone();
        self.dev_spawn(ctx, move || {
            let r = f(&c)
                .and_then(|_| c.read_extras())
                .map(Box::new)
                .map_err(|e| e.to_string());
            if let (Err(e), Some(h)) = (&r, hub) {
                h.log(
                    Some(DeviceKind::Mount),
                    nachtwacht_devices::manager::EventLevel::Error,
                    tr!("iOptron: {what} mislukt: {e}", what = what, e = e),
                );
            }
            DevMsg::Ioptron(IoptMsg::Applied(row, r))
        });
    }

    /// Elk beeld: na (opnieuw) verbinden de instellingen lezen.
    pub fn iopt_tick(&mut self, ctx: &egui::Context) {
        let connected = self.devices.connected(DeviceKind::Mount);
        let u = &mut self.devices.iopt;
        if u.control.is_none() {
            return;
        }
        if connected && !u.was_connected {
            let (c, zero) = (u.control.take(), u.confirm_zero);
            u.reset(c);
            u.confirm_zero = zero;
            u.was_connected = true;
            self.iopt_read(ctx);
        } else if !connected {
            u.was_connected = false;
        }
    }
}

fn row_title(row: Row) -> &'static str {
    match row {
        Row::Guide => tr!("Geleidesnelheid"),
        Row::AltLimit => tr!("Hoogtegrens van de montering"),
        Row::Meridian => tr!("Gedrag bij de meridiaan"),
        Row::MaxSlew => tr!("Hoogste richtsnelheid"),
        Row::Zero => tr!("Nulpositie"),
    }
}

/// Kop, uitleg en daaronder de bediening van één instelling, met de uitkomst eronder.
fn block(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    row: Row,
    help: &str,
    body: impl FnOnce(&mut Ui, &mut Shared, bool),
) {
    section(ui, p, row_title(row));
    let enabled = sh.devices.iopt.extras.is_some() && !sh.devices.iopt.busy[row as usize];
    ui.horizontal_wrapped(|ui| body(ui, sh, enabled));
    if sh.devices.iopt.busy[row as usize] {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tr!("Bezig…")).size(11.5).color(p.accent));
        });
    } else if let Some((t, err)) = &sh.devices.iopt.result[row as usize] {
        let (mark, col) = if *err {
            ("✕", p.critical)
        } else {
            ("✓", p.good_text)
        };
        ui.add(egui::Label::new(RichText::new(format!("{mark} {t}")).size(11.5).color(col)).wrap());
    }
    ui.add(egui::Label::new(RichText::new(help).size(11.5).color(p.faint)).wrap());
    ui.add_space(8.0);
}

fn apply_button(ui: &mut Ui, p: &Palette, enabled: bool, dirty: bool) -> bool {
    let b = if dirty {
        primary(p, tr!("Toepassen"))
    } else {
        egui::Button::new(tr!("Toepassen"))
    };
    ui.add_enabled(enabled, b).clicked()
}

/// Twee kolommen als er ruimte is, anders onder elkaar.
pub(super) fn columns(
    ui: &mut Ui,
    sh: &mut Shared,
    left: impl FnOnce(&mut Ui, &mut Shared),
    right: impl FnOnce(&mut Ui, &mut Shared),
) {
    let w = ui.available_width();
    if w > 620.0 {
        let col = (w - 24.0) / 2.0;
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(col);
                left(ui, sh);
            });
            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.set_width(col);
                right(ui, sh);
            });
        });
    } else {
        left(ui, sh);
        right(ui, sh);
    }
}

pub fn panel(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let x = sh.devices.iopt.extras.clone();
    let min_alt = sh.devices.min_alt;
    let slewing = sh
        .devices
        .snap
        .mount
        .as_ref()
        .and_then(|m| m.status.as_ref())
        .is_some_and(|s| s.slewing);
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // kop
        ui.horizontal(|ui| {
            section(ui, p, tr!("iOptron-instellingen"));
            if let Some(x) = &x {
                ui.label(
                    RichText::new(&x.model_name)
                        .size(12.0)
                        .strong()
                        .color(p.ink),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let reading = sh.devices.iopt.reading;
                if ui
                    .add_enabled(!reading, egui::Button::new(tr!("Opnieuw lezen")))
                    .on_hover_text(tr!("Lees alle instellingen opnieuw uit de montering"))
                    .clicked()
                {
                    sh.iopt_read(&ctx);
                }
                if reading {
                    ui.spinner();
                }
            });
        });
        if let Some(e) = sh.devices.iopt.read_error.clone() {
            ui.label(
                RichText::new(tr!("Lezen mislukt: {e}", e = e))
                    .size(12.0)
                    .color(p.critical),
            );
        }
        let Some(x) = x else {
            ui.label(RichText::new(tr!("Instellingen lezen…")).color(p.muted));
            return;
        };
        // stand van de montering (alleen lezen)
        ui.add_space(4.0);
        let (gps, gps_ok) = gps_text(x.gps);
        let mut g = Pair::new(tr!("GPS"), gps);
        if gps_ok {
            g.color = Some(p.good_text);
        }
        let fw = |o: &Option<String>| o.clone().unwrap_or_else(|| "?".into());
        let mut fwp = Pair::new(
            tr!("Firmware"),
            tr!(
                "hoofdbord {main} · handcontroller {hc}",
                main = fw(&x.firmware.mainboard),
                hc = fw(&x.firmware.hand_controller)
            ),
        );
        if x.warning.is_some() {
            fwp.color = Some(p.warning);
            fwp.hover = x.warning.clone();
        }
        let items = [
            g,
            Pair::new(tr!("Tijdbron"), time_source_text(x.time_source)),
            fwp,
            Pair::new(
                tr!("Halfrond"),
                if x.north { tr!("noord") } else { tr!("zuid") },
            ),
        ];
        pairs_grid(ui, p, "iopt-stand", &items);
        if let Some(w) = &x.warning {
            ui.add(egui::Label::new(RichText::new(w).size(12.0).color(p.warning)).wrap());
        }
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "Tijdbron \"via de computer\" na Tijd en plaats naar montering. Nightgazer zet \
                     de klok in UTC (verschil 0, geen zomertijd): de handcontroller toont dan UTC \
                     als plaatselijke tijd. Dat is zo bedoeld."
                ))
                .size(11.5)
                .color(p.faint),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        let max_arrow = model_for(&x.model_code).map_or(1440.0, |m| m.max_arrow);
        columns(
            ui,
            sh,
            |ui, sh| {
                // geleidesnelheid
                block(
                    ui,
                    p,
                    sh,
                    Row::Guide,
                    tr!(
                        "Snelheid van de correcties bij pulsgeleiden (PHD2), als deel van de \
                         siderische snelheid. 0,50× is een goede start; lager bij korte \
                         brandpuntsafstand en rustige seeing."
                    ),
                    |ui, sh, en| {
                        let u = &mut sh.devices.iopt;
                        let dirty = (u.guide_ra, u.guide_dec) != x.guide_rates;
                        ui.add_enabled_ui(en, |ui| {
                            ui.label(RichText::new("RA").color(p.muted));
                            ui.add(
                                egui::DragValue::new(&mut u.guide_ra)
                                    .range(0.01..=0.99)
                                    .speed(0.01)
                                    .fixed_decimals(2)
                                    .suffix("×"),
                            );
                            ui.label(RichText::new("Dec").color(p.muted));
                            ui.add(
                                egui::DragValue::new(&mut u.guide_dec)
                                    .range(0.01..=0.99)
                                    .speed(0.01)
                                    .fixed_decimals(2)
                                    .suffix("×"),
                            );
                        });
                        let (ra, dec) = (u.guide_ra, u.guide_dec);
                        if apply_button(ui, p, en, dirty) {
                            sh.iopt_apply(&ctx, Row::Guide, move |c| c.set_guide_rates(ra, dec));
                        }
                    },
                );
                // hoogtegrens
                block(
                    ui,
                    p,
                    sh,
                    Row::AltLimit,
                    &tr!(
                        "Onder deze hoogte weigert de montering zelf te richten en stopt hij met \
                         volgen. Nightgazer houdt daarnaast zijn eigen grens aan ({a}° en je \
                         balkonhorizon, zie Veiligheid) en controleert die al vóór het richten; \
                         zet de grens van de montering daarom gelijk aan of iets lager dan die \
                         van Nightgazer.",
                        a = format!("{min_alt:.0}")
                    ),
                    |ui, sh, en| {
                        let u = &mut sh.devices.iopt;
                        let dirty = u.alt_limit != x.altitude_limit_deg;
                        ui.add_enabled_ui(en, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut u.alt_limit)
                                    .range(-89..=89)
                                    .suffix("°"),
                            );
                        });
                        let v = u.alt_limit;
                        if apply_button(ui, p, en, dirty) {
                            sh.iopt_apply(&ctx, Row::AltLimit, move |c| c.set_altitude_limit(v));
                        }
                        if v > min_alt.round() as i32 {
                            ui.label(
                                RichText::new(tr!("hoger dan de grens van Nightgazer"))
                                    .size(11.5)
                                    .color(p.warning),
                            );
                        }
                    },
                );
            },
            |ui, sh| {
                // meridiaan
                block(
                    ui,
                    p,
                    sh,
                    Row::Meridian,
                    tr!(
                        "Wat de montering doet als hij tijdens het volgen zoveel graden voorbij \
                         de meridiaan komt: stoppen met volgen, of zelf naar de andere kant van \
                         de pier omslaan en verder volgen."
                    ),
                    |ui, sh, en| {
                        let u = &mut sh.devices.iopt;
                        let dirty =
                            u.mer_flip != x.meridian.flip || u.mer_deg != x.meridian.degrees;
                        ui.add_enabled_ui(en, |ui| {
                            egui::ComboBox::from_id_salt("iopt-meridiaan")
                                .selected_text(if u.mer_flip {
                                    tr!("Omslaan")
                                } else {
                                    tr!("Stoppen")
                                })
                                .width(100.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut u.mer_flip, false, tr!("Stoppen"));
                                    ui.selectable_value(&mut u.mer_flip, true, tr!("Omslaan"));
                                });
                            ui.add(
                                egui::DragValue::new(&mut u.mer_deg)
                                    .range(0..=99)
                                    .suffix("°"),
                            );
                            ui.label(RichText::new(tr!("voorbij")).color(p.muted));
                        });
                        let m = MeridianBehaviour {
                            flip: u.mer_flip,
                            degrees: u.mer_deg,
                        };
                        if apply_button(ui, p, en, dirty) {
                            sh.iopt_apply(&ctx, Row::Meridian, move |c| {
                                c.set_meridian_behaviour(m)
                            });
                        }
                    },
                );
                // hoogste richtsnelheid
                block(
                    ui,
                    p,
                    sh,
                    Row::MaxSlew,
                    tr!(
                        "Lager is rustiger voor een zware opstelling en de kabels; richten duurt \
                         dan langer. Geldt voor richten, parkeren en de thuisstand."
                    ),
                    |ui, sh, en| {
                        let u = &mut sh.devices.iopt;
                        let dirty = u.max_slew != x.max_slew_speed;
                        ui.add_enabled_ui(en, |ui| {
                            egui::ComboBox::from_id_salt("iopt-richtsnelheid")
                                .selected_text(speed_label(u.max_slew, max_arrow))
                                .width(170.0)
                                .show_ui(ui, |ui| {
                                    for n in 7..=9u8 {
                                        ui.selectable_value(
                                            &mut u.max_slew,
                                            n,
                                            speed_label(n, max_arrow),
                                        );
                                    }
                                });
                        });
                        let n = u.max_slew;
                        if apply_button(ui, p, en, dirty) {
                            sh.iopt_apply(&ctx, Row::MaxSlew, move |c| c.set_max_slew_speed(n));
                        }
                    },
                );
            },
        );
        ui.separator();
        ui.add_space(4.0);
        block(
            ui,
            p,
            sh,
            Row::Zero,
            tr!(
                "Alleen als de nulstand verlopen is: zet de montering eerst met de pijlen precies \
                 in de nulstand (contragewicht recht omlaag, telescoop recht naar de pool) en \
                 leg die stand dan hier vast. Bij het aanzetten moet de montering altijd in de \
                 nulstand staan."
            ),
            |ui, sh, en| {
                let r = ui
                    .add_enabled(
                        en && !slewing,
                        egui::Button::new(tr!("Huidige stand als nulpositie instellen…")),
                    )
                    .on_disabled_hover_text(tr!("Niet terwijl de montering beweegt"));
                if r.clicked() {
                    sh.devices.iopt.confirm_zero = true;
                }
            },
        );
    });
    zero_dialog(ui, p, sh, &ctx);
}

fn zero_dialog(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    if !sh.devices.iopt.confirm_zero {
        return;
    }
    let mut go = false;
    let mut cancel = false;
    let r = egui::Modal::new(egui::Id::unique("iopt-nulpositie")).show(ui.ctx(), |ui| {
        ui.set_width(440.0);
        ui.label(
            RichText::new(tr!("Huidige stand als nulpositie instellen?"))
                .size(18.0)
                .family(crate::theme::semibold())
                .color(p.ink),
        );
        ui.add_space(6.0);
        ui.label(
            RichText::new(tr!(
                "De montering onthoudt de stand waarin hij nu staat als nulstand: het \
                 contragewicht recht omlaag en de telescoop recht naar de hemelpool. De \
                 thuisstand, het parkeren en de grenzen van de montering rekenen daarna vanaf \
                 deze stand."
            ))
            .color(p.ink),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(tr!(
                "Gebruik dit alleen als de nulstand verlopen is (de montering staat na \
                 Thuisstand niet meer recht) en je hem met de pijlen precies hebt rechtgezet. \
                 Een verkeerde nulstand laat de montering naast elk doel richten en kan hem \
                 tegen zijn grenzen laten lopen."
            ))
            .color(p.warning),
        );
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add(primary(p, tr!("Ja, dit is de nulpositie")).min_size(egui::vec2(180.0, 32.0)))
                .clicked()
            {
                go = true;
            }
            if ui.button(tr!("Annuleren")).clicked() {
                cancel = true;
            }
        });
    });
    if r.should_close() {
        cancel = true;
    }
    if go {
        sh.devices.iopt.confirm_zero = false;
        sh.iopt_apply(ctx, Row::Zero, |c| c.set_zero_position());
    } else if cancel || !sh.devices.connected(DeviceKind::Mount) {
        sh.devices.iopt.confirm_zero = false;
    }
}
