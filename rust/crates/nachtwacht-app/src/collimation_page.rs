//! Scherm "Collimatie": stappenplan voor de Mak-Newton plus meting van een onscherpe ster,
//! zoals `astroassist/ui/collimation.py`.

use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{
    self, pos2, vec2, Align2, ColorImage, CornerRadius, FontId, Rect, RichText, Stroke, Ui,
};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::collimation::{self as col, DonutResult, Gray};
use std::time::{Duration, Instant};

const NOTES: [&str; 9] = [
    "",
    nachtwacht_i18n::n_("Schroef 1 rechtsom"),
    nachtwacht_i18n::n_("Schroef 1 linksom"),
    nachtwacht_i18n::n_("Schroef 2 rechtsom"),
    nachtwacht_i18n::n_("Schroef 2 linksom"),
    nachtwacht_i18n::n_("Schroef 3 rechtsom"),
    nachtwacht_i18n::n_("Schroef 3 linksom"),
    nachtwacht_i18n::n_("Vangspiegel"),
    nachtwacht_i18n::n_("Alleen ster gecentreerd"),
];

const GUIDE: [(&str, &str, &str); 6] = [
    (
        nachtwacht_i18n::n_("Uitkoelen"),
        nachtwacht_i18n::n_("Minstens een uur buiten."),
        nachtwacht_i18n::n_("De dikke corrector koelt traag. Met een warme buis worden de donuts onrustig en klopt de meting niet."),
    ),
    (
        nachtwacht_i18n::n_("Grof met laser of Cheshire"),
        nachtwacht_i18n::n_("Binnen, telescoop horizontaal."),
        nachtwacht_i18n::n_("Laserpunt op het midden van de hoofdspiegel: regel je met de vangspiegel. Teruggekaatste punt in het gat van de laser: regel je met de hoofdspiegel. Kleine stapjes, borgschroeven daarna licht vast."),
    ),
    (
        nachtwacht_i18n::n_("Ster kiezen"),
        nachtwacht_i18n::n_("Helder, hoog, in het midden, onscherp."),
        nachtwacht_i18n::n_("Magnitude 2–3. Draai de focus uit tot je een ring met een donker gat ziet, ongeveer een tiende van de beeldhoogte."),
    ),
    (
        nachtwacht_i18n::n_("Meten"),
        nachtwacht_i18n::n_("Opname met je camera, of Live."),
        nachtwacht_i18n::n_("De app tekent de rand (blauw) en het gat (oranje) en toont hoe ver het gat uit het midden zit."),
    ),
    (
        nachtwacht_i18n::n_("Bijstellen"),
        nachtwacht_i18n::n_("Kwartslag aan één schroef, opnieuw meten."),
        nachtwacht_i18n::n_("Zet de ster terug in het midden en kies in de tabel welke schroef je draaide. Slechter? Draai dezelfde schroef de andere kant op."),
    ),
    (
        nachtwacht_i18n::n_("Klaar"),
        nachtwacht_i18n::n_("Afwijking onder 2–3%."),
        nachtwacht_i18n::n_("Controleer nog één keer scherp op een ster: die moet overal rond zijn."),
    ),
];

pub struct Row {
    pub time: String,
    pub frac: f64,
    pub dir: &'static str,
    pub note: String,
    pub effect: &'static str,
}

pub struct CollState {
    pub exposure: f64,
    pub busy: bool,
    pub live: bool,
    pub next: Option<Instant>,
    pub path: String,
    pub tex: Option<(egui::TextureHandle, egui::TextureHandle)>,
    /// schermbeeld-pixels per analysepixel
    pub disp_scale: f64,
    pub size: egui::Vec2,
    pub result: Option<DonutResult>,
    pub message: Option<(String, bool)>,
    pub history: Vec<Row>,
}

impl Default for CollState {
    fn default() -> Self {
        Self {
            exposure: 2.0,
            busy: false,
            live: false,
            next: None,
            path: String::new(),
            tex: None,
            disp_scale: 1.0,
            size: egui::Vec2::ZERO,
            result: None,
            message: None,
            history: vec![],
        }
    }
}

/// Uitkomst van de analyse op de achtergrond.
pub struct Analysed {
    pub color: ColorImage,
    pub red: ColorImage,
    pub disp_scale: f64,
    pub result: DonutResult,
}

/// Lees een beeld (FITS, JPG, PNG, TIFF…) als grijswaarden.
pub fn to_gray(bytes: &[u8]) -> Result<Gray, String> {
    if bytes.starts_with(b"SIMPLE  =") {
        return Gray::from_fits_bytes(bytes).map_err(|e| e.to_string());
    }
    let img = image::load_from_memory(bytes)
        .map_err(|_| tr!("Kan dit beeld niet lezen").to_string())?
        .to_rgb8();
    Ok(Gray::from_rgb8(
        img.width() as usize,
        img.height() as usize,
        img.as_raw(),
        3,
    ))
}

/// Analyseer en maak een schermbeeld (1%-99.8% uitgerekt, wortel), hoogstens ~2000 pixels breed.
pub fn analyse_bytes(bytes: &[u8]) -> Result<Analysed, String> {
    analyse_gray(to_gray(bytes)?)
}

/// Opname van de eigen camera als grijsbeeld; een kleurenmatrix wordt per 2×2 opgeteld,
/// zodat het matrixpatroon de ring niet verstoort.
pub fn frame_gray(f: &nachtwacht_devices::Frame) -> Gray {
    use nachtwacht_devices::SensorType;
    let (w, h) = (f.width as usize, f.height as usize);
    if f.channels == 3 && f.data.len() >= 3 * w * h {
        let n = w * h;
        let data = (0..n)
            .map(|i| (f.data[i] as f32 + f.data[n + i] as f32 + f.data[2 * n + i] as f32) / 3.0)
            .collect();
        return Gray::new(w, h, data);
    }
    if f.sensor == SensorType::Rggb && w >= 2 && h >= 2 {
        let (w2, h2) = (w / 2, h / 2);
        let px = |x: usize, y: usize| f.data[y * w + x] as f32;
        let data = (0..w2 * h2)
            .map(|i| {
                let (x, y) = (2 * (i % w2), 2 * (i / w2));
                px(x, y) + px(x + 1, y) + px(x, y + 1) + px(x + 1, y + 1)
            })
            .collect();
        return Gray::new(w2, h2, data);
    }
    Gray::new(w, h, f.data.iter().map(|v| *v as f32).collect())
}

/// Analyseer een grijsbeeld en maak het schermbeeld.
pub fn analyse_gray(g: Gray) -> Result<Analysed, String> {
    let result = col::analyse(&g, 900);
    let mut d = g;
    let mut disp_scale = 1.0;
    while d.width.max(d.height) > 2000 {
        d = d.bin2();
        disp_scale /= 2.0;
    }
    let mut sorted = d.data.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let pct = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
    let (lo, hi) = (pct(0.01), pct(0.998));
    let span = (hi - lo).max(1e-6);
    let v: Vec<u8> = d
        .data
        .iter()
        .map(|x| (((x - lo) / span).clamp(0.0, 1.0).sqrt() * 255.0) as u8)
        .collect();
    let size = [d.width, d.height];
    let color = ColorImage::from_rgba_unmultiplied(
        size,
        &v.iter().flat_map(|g| [*g, *g, *g, 255]).collect::<Vec<_>>(),
    );
    let red = ColorImage::from_rgba_unmultiplied(
        size,
        &v.iter().flat_map(|g| [*g, 0, 0, 255]).collect::<Vec<_>>(),
    );
    Ok(Analysed {
        color,
        red,
        disp_scale,
        result,
    })
}

impl Shared {
    fn analyse_job(
        &mut self,
        ctx: &egui::Context,
        fetch: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        self.coll.busy = true;
        self.spawn(ctx, move || {
            Msg::Donut(fetch().and_then(|b| analyse_bytes(&b)))
        });
    }

    pub fn coll_capture(&mut self, ctx: &egui::Context) {
        if self.coll.busy {
            return;
        }
        let secs = self.coll.exposure;
        if self.settings.nina_enabled() {
            self.coll.message = Some((tr!("Opname loopt…").into(), false));
            let cli = self.nina_client();
            self.analyse_job(ctx, move || cli.capture_jpg(secs, 90).map_err(|e| e.0));
            return;
        }
        // eigen aansturing: opname met de verbonden camera
        let hub = self
            .devices
            .hub()
            .filter(|_| {
                self.devices
                    .connected(nachtwacht_devices::DeviceKind::Camera)
            })
            .cloned();
        let Some(hub) = hub else {
            self.coll.message = Some((
                tr!("Verbind eerst je camera op het tabblad Apparatuur.").into(),
                true,
            ));
            self.coll.live = false;
            return;
        };
        self.coll.message = Some((tr!("Opname loopt…").into(), false));
        self.coll.busy = true;
        self.spawn(ctx, move || {
            let e = nachtwacht_devices::Exposure {
                seconds: secs,
                ..Default::default()
            };
            let cancel = nachtwacht_devices::manager::CancelToken::new();
            Msg::Donut(
                hub.expose_and_wait(e, &cancel)
                    .map_err(|e| e.to_string())
                    .and_then(|f| analyse_gray(frame_gray(&f))),
            )
        });
    }

    pub fn coll_done(&mut self, ctx: &egui::Context, res: Result<Analysed, String>) {
        let c = &mut self.coll;
        c.busy = false;
        if c.live {
            c.next = Some(Instant::now() + Duration::from_secs(2));
        }
        let a = match res {
            Ok(a) => a,
            Err(e) => {
                c.message = Some((e, true));
                c.live = false;
                return;
            }
        };
        let o = egui::TextureOptions::LINEAR;
        c.size = vec2(a.color.width() as f32, a.color.height() as f32);
        c.tex = Some((
            ctx.load_texture("donut", a.color, o),
            ctx.load_texture("donut-rood", a.red, o),
        ));
        c.disp_scale = a.disp_scale;
        let r = a.result;
        if !r.ok {
            c.message = Some((r.message.clone(), true));
            c.result = Some(r);
            return;
        }
        let effect = c
            .history
            .last()
            .map(|prev| col::effect(prev.frac, r.offset_frac))
            .unwrap_or("");
        c.history.push(Row {
            time: nachtwacht_core::clock::local()
                .format("%H:%M:%S")
                .to_string(),
            frac: r.offset_frac,
            dir: col::direction_word(r.angle_deg),
            note: String::new(),
            effect,
        });
        c.message = Some((r.message.clone(), false));
        c.result = Some(r);
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    // live: na elke meting opnieuw
    if sh.coll.live && !sh.coll.busy {
        match sh.coll.next {
            Some(t) if Instant::now() >= t => {
                sh.coll.next = None;
                sh.coll_capture(&ctx);
            }
            Some(t) => ctx.request_repaint_after(t - Instant::now()),
            None => sh.coll_capture(&ctx),
        }
    }
    // een bestand op het venster slepen werkt ook
    let dropped = ui.input(|i| i.raw.dropped_files.first().cloned());
    if let Some(f) = dropped {
        if !f.path().as_os_str().is_empty() {
            sh.coll.path = f.path().display().to_string();
            crate::files::remember(&mut sh.settings, "collimatie", &sh.coll.path.clone());
            open_path(sh, &ctx);
        } else {
            sh.analyse_job(&ctx, move || f.bytes());
        }
    }

    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            page_header(
                ui,
                p,
                tr!("Collimatie"),
                tr!("Meet een onscherpe ster en zie of elke schroefdraai helpt"),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let nina_on = sh.settings.nina_enabled();
            let label = if nina_on {
                tr!("Opname via NINA")
            } else {
                tr!("Opname")
            };
            if btn(ui, p, BtnKind::Primary, !sh.coll.busy, label)
                .on_disabled_hover_text(tr!("Er loopt al een opname of meting"))
                .clicked()
            {
                sh.coll_capture(&ctx);
            }
            let live = sh.coll.live;
            if ui
                .add(
                    egui::Button::new(if live { tr!("Live: aan") } else { tr!("Live") })
                        .selected(live)
                        .min_size(vec2(0.0, BTN_H))
                        .corner_radius(CornerRadius::same(RADIUS)),
                )
                .on_hover_text(tr!("Steeds opnieuw opnemen en meten, tot je hem uitzet"))
                .clicked()
            {
                sh.coll.live = !live;
                sh.coll.next = None;
            }
            if nina_on
                && btn(
                    ui,
                    p,
                    BtnKind::Normal,
                    !sh.coll.busy,
                    tr!("Laatste NINA-beeld"),
                )
                .clicked()
            {
                let cli = sh.nina_client();
                sh.coll.message = Some((tr!("Laatste beeld ophalen…").into(), false));
                sh.analyse_job(&ctx, move || cli.latest_image_jpg(90).map_err(|e| e.0));
            }
            ui.add(
                egui::DragValue::new(&mut sh.coll.exposure)
                    .range(0.1..=30.0)
                    .speed(0.1)
                    .suffix(tr!(" s belichting")),
            )
            .on_hover_text(tr!("Belichtingstijd van een opname; slepen of typen"));
            if sh.coll.busy {
                crate::fx::orbit_spinner(ui, p, 20.0).on_hover_text(tr!("Bezig…"));
            }
        });
    });
    crate::settings_page::nina_off_notice(ui, p, sh);

    let h = ui.available_height().max(560.0);
    ui.horizontal_top(|ui| {
        let w = ui.available_width();
        let td = egui::Layout::top_down(egui::Align::Min);
        ui.allocate_ui_with_layout(vec2(w * 0.34, h), td, |ui| {
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("STAPPEN"));
                ui.add_space(4.0);
                step_list(ui, p, "collimatie", &GUIDE);
                ui.add_space(4.0);
                help_text(ui, p, tr!("Mak-Newton: bijna altijd alleen de hoofdspiegel (schroeven achterop)."));
                more_help(ui, p, "collimatie-mak", tr!("De richting in beeld hangt af van de camerastand, daarom meten en vergelijken: draai een kwartslag aan één schroef, meet opnieuw en kijk in de tabel of het beter of slechter werd."));
                ui.add_space(12.0);
                section(ui, p, tr!("BEELD UIT EEN BESTAND"));
                ui.add_space(2.0);
                // het pad over de hele breedte; de knoppen (Bladeren, Recent, Openen) lopen door
                // op de regel eronder, zodat er bij een smal venster niets uitsteekt
                ui.horizontal_wrapped(|ui| {
                    let busy = sh.coll.busy;
                    let w = ui.available_width() - 8.0;
                    if crate::files::file_bar(ui, &mut sh.settings, "collimatie", &mut sh.coll.path, busy, tr!("pad naar .fits, .jpg, .png of .tif"), crate::files::IMAGES, w.max(80.0)) {
                        open_path(sh, &ctx);
                    }
                });
                help_text(ui, p, tr!("Of sleep een bestand op dit venster."));
            });
        });
        ui.allocate_ui_with_layout(vec2(ui.available_width(), h), td, |ui| {
            let r = sh.coll.result.clone();
            let last = sh.coll.history.last();
            ui.columns(3, |c| {
                match r.as_ref().filter(|r| r.ok) {
                    Some(r) => {
                        let tok = match r.quality() {
                            "Uitstekend" | "Goed" => p.good,
                            "Matig" => p.warning,
                            _ => p.critical,
                        };
                        kpi(&mut c[0], p, tr!("AFWIJKING"), &format!("{:.1}%", r.offset_frac * 100.0), &tr!("{a} · doel onder 2-3%", a = nachtwacht_i18n::t(r.quality())), Some(tok));
                        let d = col::direction_word(r.angle_deg);
                        let mut d = d.to_string();
                        d[..1].make_ascii_uppercase();
                        kpi(&mut c[1], p, tr!("RICHTING SCHADUW"), &d, &tr!("klokstand {a} uur in het beeld", a = r.clock_hour()), None);
                    }
                    None => {
                        kpi(&mut c[0], p, tr!("AFWIJKING"), "-", tr!("nog geen meting"), None);
                        kpi(&mut c[1], p, tr!("RICHTING SCHADUW"), "-", "", None);
                    }
                }
                match last.map(|l| l.effect).filter(|e| !e.is_empty()) {
                    Some(e) => {
                        let tok = match e { "beter" => p.good, "slechter" => p.critical, _ => p.warning };
                        let mut t = nachtwacht_i18n::t(e).to_string();
                        t[..1].make_ascii_uppercase();
                        kpi(&mut c[2], p, tr!("LAATSTE DRAAI"), &t, tr!("vergeleken met de vorige meting"), Some(tok));
                    }
                    None => kpi(&mut c[2], p, tr!("LAATSTE DRAAI"), "-", tr!("Draai een schroef en meet opnieuw"), None),
                }
            });
            ui.add_space(6.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let vh = (h - 330.0).max(300.0);
                donut_view(ui, p, &sh.coll, vh, sh.settings.nina_enabled());
                if let Some((m, warn)) = &sh.coll.message {
                    ui.add_space(8.0);
                    if *warn {
                        notice(ui, p, NoticeKind::Warning, m, None);
                    } else if sh.coll.busy {
                        ui.horizontal(|ui| {
                            crate::fx::orbit_spinner(ui, p, 16.0);
                            ui.label(RichText::new(m).color(p.muted));
                        });
                    } else {
                        help_text(ui, p, m);
                    }
                }
            });
            ui.add_space(6.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("METINGEN"));
                if sh.coll.history.is_empty() {
                    help_text(ui, p, tr!("Nog geen metingen. Elke meting komt hier, met wat je ervoor deed en of het hielp."));
                    return;
                }
                egui::Grid::new("metingen").num_columns(5).striped(true).spacing(vec2(18.0, 6.0)).show(ui, |ui| {
                    for t in [tr!("Tijd"), tr!("Afwijking"), tr!("Richting"), tr!("Wat deed je ervoor?"), tr!("Effect")] {
                        ui.label(RichText::new(t).size(11.5).strong().color(p.muted));
                    }
                    ui.end_row();
                    for (i, row) in sh.coll.history.iter_mut().enumerate() {
                        ui.label(&row.time);
                        ui.label(format!("{:.1}%", row.frac * 100.0));
                        ui.label(row.dir);
                        egui::ComboBox::from_id_salt(("noot", i))
                            .width(190.0)
                            .selected_text(if row.note.is_empty() { tr!("kies…") } else { nachtwacht_i18n::t_dyn(&row.note) })
                            .show_ui(ui, |ui| {
                                for n in NOTES {
                                    ui.selectable_value(&mut row.note, n.to_string(), if n.is_empty() { tr!("(niets)") } else { nachtwacht_i18n::t(n) });
                                }
                            });
                        ui.horizontal(|ui| {
                            if !row.effect.is_empty() {
                                dot(ui, match row.effect { "beter" => p.good, "slechter" => p.critical, _ => p.warning });
                            }
                            ui.label(nachtwacht_i18n::t(row.effect));
                        });
                        ui.end_row();
                    }
                });
            });
        });
    });
}

pub fn open_path(sh: &mut Shared, ctx: &egui::Context) {
    let path = sh.coll.path.trim().trim_matches('"').to_string();
    if path.is_empty() {
        return;
    }
    sh.coll.message = Some((tr!("Beeld inlezen…").into(), false));
    sh.analyse_job(ctx, move || {
        std::fs::read(&path).map_err(|e| format!("{path}: {e}"))
    });
}

fn donut_view(ui: &mut Ui, p: &Palette, c: &CollState, height: f32, sh_nina: bool) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(12), p.night);
    let Some((tex, red)) = &c.tex else {
        // lege toestand: een rustig sterrenveld met de telescoop, of de laadstip als er al
        // een opname loopt
        let art = Rect::from_center_size(
            rect.center() - vec2(0.0, 40.0),
            vec2(rect.width().min(420.0), 150.0),
        );
        if c.busy {
            ui.put(
                Rect::from_center_size(art.center(), vec2(36.0, 36.0)),
                |ui: &mut Ui| crate::fx::orbit_spinner(ui, p, 36.0),
            );
        } else {
            crate::fx::starfield_oval(&painter, p, art, 31);
            crate::widgets::illustration(
                &painter,
                p,
                art.center(),
                crate::widgets::Illustration::Telescope,
            );
        }
        painter.text(
            pos2(rect.center().x, art.bottom() + 14.0),
            Align2::CENTER_TOP,
            if c.busy {
                tr!("Opname loopt…")
            } else {
                tr!("Nog geen beeld")
            },
            FontId::new(16.0, crate::theme::semibold()),
            p.ink,
        );
        painter.text(
            pos2(rect.center().x, art.bottom() + 40.0),
            Align2::CENTER_TOP,
            if sh_nina {
                tr!("Zet een heldere ster in het midden, draai de focus uit en klik op Opname via NINA.")
            } else {
                tr!("Zet een heldere ster in het midden, draai de focus uit en klik op Opname.")
            },
            FontId::proportional(13.0),
            p.muted,
        );
        return;
    };
    let tex = if crate::theme::is_red(p) { red } else { tex };
    let ds = c.disp_scale as f32;
    let r = c.result.as_ref().filter(|r| r.outer_r > 0.0);
    // inzoomen op de ster als die gevonden is (coördinaten in schermbeeld-pixels)
    let src = match r {
        Some(r) => {
            let half = r.outer_r as f32 * 1.8 * ds;
            Rect::from_center_size(
                pos2(r.outer_xy.0 as f32 * ds, r.outer_xy.1 as f32 * ds),
                vec2(2.0 * half, 2.0 * half),
            )
        }
        None => Rect::from_min_size(pos2(0.0, 0.0), c.size),
    };
    let s = (rect.width() / src.width()).min(rect.height() / src.height());
    let dst = Rect::from_center_size(rect.center(), src.size() * s);
    let uv = Rect::from_min_max(
        pos2(src.min.x / c.size.x, src.min.y / c.size.y),
        pos2(src.max.x / c.size.x, src.max.y / c.size.y),
    );
    painter.image(tex.id(), dst, uv, egui::Color32::WHITE);
    let Some(r) = r else { return };
    let m = |x: f64, y: f64| dst.min + (vec2(x as f32 * ds, y as f32 * ds) - src.min.to_vec2()) * s;
    let k = ds * s;
    let o = m(r.outer_xy.0, r.outer_xy.1);
    // buitenrand = reeks 1 (blauw), gat = reeks 2 (oranje); namen erbij, zodat het niet
    // alleen aan de kleur hangt (de rode nachtmodus heeft maar één tint)
    let outer_c = p.series1;
    let inner_c = p.horizon;
    let ro = r.outer_r as f32 * k;
    let outer = Stroke::new(2.0, outer_c);
    painter.circle_stroke(o, ro, outer);
    painter.line_segment([o - vec2(6.0, 0.0), o + vec2(6.0, 0.0)], outer);
    painter.line_segment([o - vec2(0.0, 6.0), o + vec2(0.0, 6.0)], outer);
    let lab = o + vec2(ro * 0.72, -ro * 0.72);
    painter.line_segment([lab, lab + vec2(14.0, -10.0)], Stroke::new(1.0, p.muted));
    painter.text(
        lab + vec2(18.0, -10.0),
        Align2::LEFT_CENTER,
        tr!("buitenrand"),
        FontId::proportional(12.0),
        p.ink,
    );
    if r.ok {
        let i = m(r.inner_xy.0, r.inner_xy.1);
        let ri = r.inner_r as f32 * k;
        painter.circle_stroke(i, ri, Stroke::new(2.0, inner_c));
        painter.circle_filled(i, 4.0, inner_c);
        painter.line_segment([o, i], Stroke::new(1.5, p.muted));
        // label buiten de lichte ring, met een lijntje naar de rand van het gat
        let d = vec2(
            -std::f32::consts::FRAC_1_SQRT_2,
            std::f32::consts::FRAC_1_SQRT_2,
        );
        let to = o + d * (ro + 18.0);
        painter.line_segment([i + d * ri, to], Stroke::new(1.0, p.muted));
        painter.text(
            to + vec2(-4.0, 4.0),
            Align2::RIGHT_CENTER,
            tr!("gat"),
            FontId::proportional(12.0),
            p.ink,
        );
    }
}
