//! Scherm "Bewerken": een beeld stap voor stap bewerken, met per proces een paneel,
//! direct een voor/na-voorbeeld, een historie met ongedaan maken en presets.
//!
//! Alles gebeurt op een verkleind werkbeeld (snel); "Opslaan op volle resolutie" draait
//! dezelfde stappen (de werkstroom) op het hele beeld. Schaalgevoelige stappen (ruis,
//! verscherpen, lokaal contrast) laten op het verkleinde beeld de fijnste lagen weg, zodat
//! het voorbeeld lijkt op wat het volle beeld krijgt.

use crate::theme::{is_red, Palette};
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, ColorImage, FontId, Rect, RichText, Stroke, Ui,
};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::debayer::{self, Bayer};
use nachtwacht_imaging::stretch::{auto_stf, mtf};
use nachtwacht_imaging::workflow::{Kind, Step, StretchKind, Workflow};
use nachtwacht_imaging::{fits, Image};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Langste zijde van het werkbeeld.
const WORK: usize = 1200;
/// Wachttijd na de laatste schuifbeweging voordat het voorbeeld rekent.
const DEBOUNCE: Duration = Duration::from_millis(250);

pub struct Source {
    pub path: String,
    pub full: (usize, usize, usize),
    pub bayer: Option<String>,
    pub work: Image,
    /// Volle pixels per werkpixel.
    pub scale: f32,
}

#[derive(Clone)]
pub struct Entry {
    pub step: Step,
    pub img: Image,
    pub linear: bool,
    pub ms: u128,
}

pub struct EditState {
    pub path: String,
    pub busy: bool,
    pub message: Option<(String, bool)>,
    pub src: Option<Source>,
    pub hist: Vec<Entry>,
    /// Aantal actieve stappen (ongedaan maken schuift deze terug).
    pub cursor: usize,
    pub kind: Kind,
    pub draft: Step,
    /// Voorbeeld van `draft` op het huidige beeld: (id, beeld, lineair, ms).
    pub trial: Option<(u64, Image, bool, u128)>,
    pub trial_id: u64,
    pub running: Option<u64>,
    pub pending: Option<Instant>,
    pub trial_err: Option<String>,
    /// Plaats van de voor/na-scheiding (0..1).
    pub split: f32,
    pub zoom: Zoom,
    pub tex_before: Option<egui::TextureHandle>,
    pub tex_after: Option<egui::TextureHandle>,
    pub dirty: bool,
    pub red_drawn: bool,
    pub preset_name: String,
    pub flow_name: String,
    /// Na het laden meteen deze werkstroom toepassen (testhaak NACHTWACHT_EDIT_STEPS).
    pub auto_replay: Option<Workflow>,
}

impl Default for EditState {
    fn default() -> Self {
        Self {
            path: String::new(),
            busy: false,
            message: None,
            src: None,
            hist: vec![],
            cursor: 0,
            kind: Kind::Achtergrond,
            draft: Kind::Achtergrond.default_step(),
            trial: None,
            trial_id: 0,
            running: None,
            pending: None,
            trial_err: None,
            split: 0.5,
            zoom: Zoom::default(),
            tex_before: None,
            tex_after: None,
            dirty: false,
            red_drawn: false,
            preset_name: String::new(),
            flow_name: String::new(),
            auto_replay: None,
        }
    }
}

impl EditState {
    /// Het huidige beeld en of het nog lineair is.
    pub fn current(&self) -> Option<(&Image, bool)> {
        match self.cursor {
            0 => self.src.as_ref().map(|s| (&s.work, true)),
            n => self.hist.get(n - 1).map(|e| (&e.img, e.linear)),
        }
    }

    fn invalidate(&mut self) {
        self.trial = None;
        self.trial_err = None;
        self.pending = Some(Instant::now() - DEBOUNCE);
        self.dirty = true;
    }

    fn touch(&mut self) {
        self.trial_err = None;
        self.pending = Some(Instant::now());
    }

    fn select(&mut self, k: Kind) {
        if self.kind != k {
            self.kind = k;
            self.draft = k.default_step();
            self.invalidate();
        }
    }

    fn undo(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.invalidate();
        }
    }

    fn redo(&mut self) {
        if self.cursor < self.hist.len() {
            self.cursor += 1;
            self.invalidate();
        }
    }

    fn workflow(&self) -> Workflow {
        Workflow::new(
            self.hist[..self.cursor]
                .iter()
                .map(|e| e.step.clone())
                .collect(),
        )
    }
}

fn load(path: &str) -> Result<Source, String> {
    let (img, hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let full = (img.width, img.height, img.channels);
    let bayer = (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten();
    let (img, mut scale) = match bayer {
        Some(b) => (
            debayer::debayer(
                &img.data,
                img.width,
                img.height,
                b,
                debayer::Method::SuperPixel,
            ),
            2.0,
        ),
        None => (img, 1.0),
    };
    let f = img.width.max(img.height).div_ceil(WORK).max(1);
    let work = crate::image_page::shrink(&img, f);
    scale *= f as f32;
    Ok(Source {
        path: path.to_string(),
        full,
        bayer: bayer.map(|b| b.name()),
        work,
        scale,
    })
}

/// Volle beeld door de werkstroom; FITS, 16-bit PNG en JPG naast het origineel.
fn save_full(path: &str, wf: Workflow, progress: impl Fn(String)) -> Result<String, String> {
    let (img, mut hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let img = match (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => {
            debayer::strip_bayer_keys(&mut hdr);
            debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc)
        }
        None => img,
    };
    let (res, linear) = wf.run(&img, |i, n, s| {
        progress(tr!(
            "Volle resolutie: stap {a} van {n}, {a2}…",
            a = i + 1,
            n = n,
            a2 = s.summary()
        ))
    })?;
    let base = std::path::Path::new(path);
    let fits_out = base.with_extension("bewerkt.fits");
    fits::write(&fits_out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    std::fs::write(base.with_extension("werkstroom.json"), wf.to_json())
        .map_err(|e| e.to_string())?;
    let mut png = res;
    if linear {
        nachtwacht_imaging::stretch::auto_stretch(&mut png, false, 0.2);
    }
    let n = png.plane_len();
    let mut buf: Vec<u16> = Vec::with_capacity(n * 3);
    for i in 0..n {
        for c in 0..3 {
            let ch = c.min(png.channels - 1);
            buf.push((png.plane(ch)[i].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
        }
    }
    let png_out = base.with_extension("bewerkt.png");
    let rgb16 = image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(
        png.width as u32,
        png.height as u32,
        buf,
    )
    .ok_or(tr!("kan het beeld niet maken"))?;
    rgb16.save(&png_out).map_err(|e| e.to_string())?;
    // JPG om te delen of te mailen (8 bit, kwaliteit 92)
    let rgb8 = image::DynamicImage::ImageRgb16(rgb16).to_rgb8();
    let jpg_out = base.with_extension("bewerkt.jpg");
    let file = std::fs::File::create(&jpg_out).map_err(|e| e.to_string())?;
    image::codecs::jpeg::JpegEncoder::new_with_quality(std::io::BufWriter::new(file), 92)
        .encode_image(&rgb8)
        .map_err(|e| e.to_string())?;
    Ok(tr!("{a} (ook .png en .jpg)", a = fits_out.display()))
}

/// Schermbeeld: lineair met een automatische schermstretch, anders zoals het is.
fn render(img: &Image, linear: bool, red: bool) -> ColorImage {
    let n = img.plane_len();
    let params: Vec<_> = (0..img.channels)
        .map(|c| auto_stf(img.plane(c), -2.8, 0.2))
        .collect();
    let mut rgba = Vec::with_capacity(n * 4);
    let show = |c: usize, v: f32| {
        if linear {
            let p = params[c];
            mtf(
                p.midtones,
                ((v - p.shadows) / (1.0 - p.shadows).max(1e-6)).clamp(0.0, 1.0),
            )
        } else {
            v.clamp(0.0, 1.0)
        }
    };
    for i in 0..n {
        let v: [f32; 3] = [0, 1, 2].map(|c| {
            let ch = c.min(img.channels - 1);
            show(ch, img.plane(ch)[i])
        });
        let to8 = |x: f32| (x * 255.0 + 0.5) as u8;
        if red {
            rgba.extend([to8((v[0] + v[1] + v[2]) / 3.0), 0, 0, 255]);
        } else {
            rgba.extend([to8(v[0]), to8(v[1]), to8(v[2]), 255]);
        }
    }
    ColorImage::from_rgba_unmultiplied([img.width, img.height], &rgba)
}

impl Shared {
    pub fn edit_open(&mut self, ctx: &egui::Context) {
        let path = self.edit.path.trim().to_string();
        if path.is_empty() || self.edit.busy {
            return;
        }
        self.edit.busy = true;
        self.edit.message = Some((tr!("Laden…").into(), false));
        self.spawn(ctx, move || Msg::EditLoaded(load(&path)));
    }

    pub fn edit_loaded(&mut self, ctx: &egui::Context, res: Result<Source, String>) {
        let s = &mut self.edit;
        s.busy = false;
        match res {
            Ok(src) => {
                s.message = None;
                s.src = Some(src);
                s.hist.clear();
                s.cursor = 0;
                s.zoom = Zoom::default();
                s.invalidate();
                if let Some(wf) = s.auto_replay.take() {
                    self.edit_replay(ctx, wf);
                }
            }
            Err(e) => s.message = Some((e, true)),
        }
    }

    pub fn edit_trial(&mut self, id: u64, res: Result<Image, String>, ms: u128) {
        let s = &mut self.edit;
        if s.running == Some(id) {
            s.running = None;
        }
        if id != s.trial_id {
            return; // verouderd
        }
        let linear = s.current().map(|c| c.1).unwrap_or(true);
        match res {
            Ok(img) => {
                let lin = s.draft.linear_after(linear);
                s.trial = Some((id, img, lin, ms));
                s.dirty = true;
            }
            Err(e) => s.trial_err = Some(e),
        }
    }

    pub fn edit_replayed(&mut self, res: Result<Vec<Entry>, String>) {
        let s = &mut self.edit;
        s.busy = false;
        match res {
            Ok(v) => {
                s.message = Some((
                    tr!("Werkstroom toegepast ({a} stappen)", a = v.len()),
                    false,
                ));
                s.cursor = v.len();
                s.hist = v;
                s.invalidate();
            }
            Err(e) => s.message = Some((e, true)),
        }
    }

    /// Start het voorbeeld als de schuifjes even stil staan en er niets loopt.
    fn edit_tick(&mut self, ctx: &egui::Context) {
        let s = &mut self.edit;
        let Some(t) = s.pending else { return };
        if s.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
            return;
        }
        let wait = DEBOUNCE.saturating_sub(t.elapsed());
        if !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        let (Some((cur, _)), Some(src)) = (s.current(), s.src.as_ref()) else {
            return;
        };
        let (img, scale, step) = (cur.clone(), src.scale, s.draft.clone());
        s.pending = None;
        s.trial_id += 1;
        let id = s.trial_id;
        s.running = Some(id);
        self.spawn(ctx, move || {
            let t0 = Instant::now();
            let r = step.apply(&img, scale);
            Msg::EditTrial(id, r, t0.elapsed().as_millis())
        });
    }

    fn edit_apply(&mut self) {
        let s = &mut self.edit;
        let Some((id, img, linear, ms)) = s.trial.take() else {
            return;
        };
        if id != s.trial_id || s.pending.is_some() {
            s.trial = Some((id, img, linear, ms));
            return;
        }
        s.hist.truncate(s.cursor);
        s.hist.push(Entry {
            step: s.draft.clone(),
            img,
            linear,
            ms,
        });
        s.cursor = s.hist.len();
        s.dirty = true;
    }

    fn edit_save_full(&mut self, ctx: &egui::Context) {
        let Some(src) = &self.edit.src else { return };
        let path = src.path.clone();
        let wf = self.edit.workflow();
        self.edit.busy = true;
        self.edit.message = Some((tr!("Volle resolutie: bezig…").into(), false));
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        self.spawn(ctx, move || {
            Msg::EditSaved(save_full(&path, wf, |m| {
                let _ = tx.send(Msg::EditProgress(m));
                c2.request_repaint();
            }))
        });
    }

    fn edit_replay(&mut self, ctx: &egui::Context, wf: Workflow) {
        let Some(src) = &self.edit.src else { return };
        let (img, scale) = (src.work.clone(), src.scale);
        self.edit.busy = true;
        self.edit.message = Some((tr!("Werkstroom toepassen…").into(), false));
        self.spawn(ctx, move || {
            let mut cur = img;
            let mut linear = true;
            let mut out = vec![];
            for st in wf.stappen {
                let t0 = Instant::now();
                match st.apply(&cur, scale) {
                    Ok(next) => {
                        linear = st.linear_after(linear);
                        cur = next;
                        out.push(Entry {
                            step: st,
                            img: cur.clone(),
                            linear,
                            ms: t0.elapsed().as_millis(),
                        });
                    }
                    Err(e) => return Msg::EditReplayed(Err(e)),
                }
            }
            Msg::EditReplayed(Ok(out))
        });
    }

    fn presets_value(&self) -> &Value {
        &self.settings.data["bewerken"]
    }

    fn save_user(&mut self, group: &str, name: &str, v: Value) {
        let root = &mut self.settings.data;
        if !root["bewerken"].is_object() {
            root["bewerken"] = json!({});
        }
        if !root["bewerken"][group].is_object() {
            root["bewerken"][group] = json!({});
        }
        if !name.is_empty() {
            root["bewerken"][group][name] = v;
            let _ = self.settings.save();
        }
    }
}

// --- Bediening ------------------------------------------------------------------------------

fn slider(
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

fn uslider(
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
fn params_ui(ui: &mut Ui, p: &Palette, step: &mut Step) -> bool {
    let mut ch = false;
    match step {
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
                tr!("Fotometrisch met sterren: nachtwacht-cli kleur (vraagt internet)."),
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
                if ui.small_button(tr!("Recht")).clicked() {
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

fn hint(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(text).size(11.5).color(p.muted));
}

/// Voor/na met een versleepbare scheiding.
fn compare(ui: &mut Ui, p: &Palette, s: &mut EditState, max: egui::Vec2) {
    let (Some(after), Some(before)) = (&s.tex_after, &s.tex_before) else {
        return;
    };
    let res = after.resolution_vec2();
    let k = (max.x / res.x).min(max.y / res.y);
    let size = res * k;
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let sx = rect.left() + s.split * rect.width();
    // ingezoomd: slepen verschuift, behalve vlak bij de scheiding
    let id = egui::Id::unique("bewerken-scheiding");
    if resp.drag_started() {
        let near = resp
            .interact_pointer_pos()
            .is_some_and(|p| (p.x - sx).abs() < 14.0);
        ui.data_mut(|d| d.insert_temp(id, near || s.zoom.level <= 1.0));
    }
    let moving_split: bool = ui.data(|d| d.get_temp(id)).unwrap_or(false);
    s.zoom.handle(ui, &resp, rect, !moving_split);
    let uv = s.zoom.uv();
    painter.image(after.id(), rect, uv, Color32::WHITE);
    // andere maat (bijsnijden): voor en na passen niet over elkaar, dus alleen "na"
    if before.resolution() != after.resolution() {
        let g = painter.layout_no_wrap(
            tr!("Na het bijsnijden").into(),
            FontId::proportional(12.0),
            p.ink,
        );
        let r = Rect::from_min_size(rect.left_top() + vec2(8.0, 8.0), g.size() + vec2(14.0, 6.0));
        painter.rect_filled(
            r,
            egui::CornerRadius::same(6),
            p.surface.gamma_multiply(0.85),
        );
        painter.galley(r.min + vec2(7.0, 3.0), g, p.ink);
        return;
    }
    let left = Rect::from_min_max(rect.min, pos2(sx, rect.bottom()));
    painter.image(
        before.id(),
        left,
        Rect::from_min_max(uv.min, pos2(uv.min.x + s.split * uv.width(), uv.max.y)),
        Color32::WHITE,
    );
    painter.line_segment(
        [pos2(sx, rect.top()), pos2(sx, rect.bottom())],
        Stroke::new(2.0, p.accent),
    );
    painter.circle_filled(pos2(sx, rect.center().y), 7.0, p.accent);
    if let Some(pos) = resp.interact_pointer_pos() {
        let click_moves = resp.clicked() && s.zoom.level <= 1.0;
        if (resp.dragged() && moving_split) || click_moves {
            s.split = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        }
    }
    if let Some(h) = resp.hover_pos() {
        let icon = if (h.x - sx).abs() < 14.0 || s.zoom.level <= 1.0 {
            egui::CursorIcon::ResizeHorizontal
        } else {
            egui::CursorIcon::Grab
        };
        ui.ctx().set_cursor_icon(icon);
    }
    // labels op een kaartkleur, tekst in tekstkleur; niet over elkaar
    let font = FontId::proportional(12.0);
    let chip = |x: f32, align: Align2, text: &str| {
        let g = painter.layout_no_wrap(text.to_string(), font.clone(), p.ink);
        let sz = g.size() + vec2(14.0, 6.0);
        let min = match align {
            Align2::LEFT_TOP => pos2(x, rect.top() + 8.0),
            _ => pos2(x - sz.x, rect.top() + 8.0),
        };
        let r = Rect::from_min_size(min, sz);
        painter.rect_filled(
            r,
            egui::CornerRadius::same(6),
            p.surface.gamma_multiply(0.85),
        );
        painter.galley(r.min + vec2(7.0, 3.0), g, p.ink);
    };
    if s.split > 0.12 {
        chip(rect.left() + 8.0, Align2::LEFT_TOP, tr!("Voor"));
    }
    if s.split < 0.88 {
        chip(rect.right() - 8.0, Align2::RIGHT_TOP, "Na");
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let dropped = ui.input(|i| i.raw.dropped_files.first().cloned());
    if let Some(f) = dropped {
        if !f.path().as_os_str().is_empty() {
            sh.edit.path = f.path().display().to_string();
            crate::files::remember(&mut sh.settings, "bewerken", &sh.edit.path.clone());
            sh.edit_open(&ctx);
        }
    }
    // Ctrl+Z / Ctrl+Y als er geen tekstveld actief is
    if !ctx.egui_wants_keyboard_input() {
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            sh.edit.undo();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)) {
            sh.edit.redo();
        }
    }
    sh.edit_tick(&ctx);
    page_header(
        ui,
        p,
        tr!("Bewerken"),
        tr!("Stap voor stap bewerken met een direct voor/na-voorbeeld; opslaan draait dezelfde stappen op het volle beeld"),
    );
    ui.horizontal(|ui| {
        let busy = sh.edit.busy;
        if crate::files::file_bar(
            ui,
            &mut sh.settings,
            "bewerken",
            &mut sh.edit.path,
            busy,
            tr!("Pad naar een gestapeld .fits-bestand (of sleep het op het venster)"),
            crate::files::FITS,
            460.0,
        ) {
            sh.edit_open(&ctx);
        }
        if let Some((m, err)) = &sh.edit.message {
            ui.add(
                egui::Label::new(RichText::new(m).color(if *err { p.critical } else { p.muted }))
                    .truncate(),
            );
        }
    });
    ui.add_space(8.0);
    if sh.edit.src.is_none() {
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(tr!("Nog geen beeld geopend.")).color(p.ink));
            ui.label(
                RichText::new(tr!(
                    "Open een gestapeld, lineair beeld (nachtwacht-cli stapel). Kies links \
                     een proces, schuif rechts aan de instellingen en vergelijk voor en na; \
                     met Toepassen komt de stap in de historie."
                ))
                .color(p.muted),
            );
        });
        return;
    }
    // texturen bijwerken
    let red = is_red(p);
    if sh.edit.dirty || sh.edit.red_drawn != red {
        let s = &mut sh.edit;
        if let Some((cur, lin)) = s.current() {
            let before = render(cur, lin, red);
            let after = match &s.trial {
                Some((id, img, l, _)) if *id == s.trial_id => render(img, *l, red),
                _ => before.clone(),
            };
            s.tex_before =
                Some(ctx.load_texture("bewerken-voor", before, egui::TextureOptions::LINEAR));
            s.tex_after =
                Some(ctx.load_texture("bewerken-na", after, egui::TextureOptions::LINEAR));
        }
        s.dirty = false;
        s.red_drawn = red;
    }

    let left_w = 168.0;
    let right_w = 312.0;
    let gap = 14.0;
    // ruimte voor de kaartmarges en de tussenruimte van egui zelf
    let spacing = ui.spacing().item_spacing.x;
    let img_w =
        (ui.available_width() - left_w - right_w - 2.0 * gap - 4.0 * spacing - 4.0).max(240.0);
    let mut apply = false;
    let mut save_full = false;
    let mut replay: Option<Workflow> = None;
    let mut save_preset = false;
    let mut save_flow = false;
    ui.horizontal_top(|ui| {
        // processen
        ui.vertical(|ui| {
            ui.set_width(left_w);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let linear = sh.edit.current().map(|c| c.1).unwrap_or(true);
                let groups: [(&str, &[Kind]); 5] = [
                    (
                        tr!("LINEAIR"),
                        &[Kind::Banding, Kind::Achtergrond, Kind::Kleurbalans],
                    ),
                    (tr!("DETAIL"), &[Kind::Ruis, Kind::Verscherpen]),
                    (tr!("STRETCH"), &[Kind::Stretch]),
                    (
                        tr!("NA DE STRETCH"),
                        &[
                            Kind::LokaalContrast,
                            Kind::Verzadiging,
                            Kind::Curven,
                            Kind::SterrenKleiner,
                        ],
                    ),
                    (tr!("AFWERKEN"), &[Kind::Bijsnijden]),
                ];
                for (gi, (title, kinds)) in groups.iter().enumerate() {
                    if gi > 0 {
                        ui.add_space(6.0);
                    }
                    section(ui, p, title);
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        for k in kinds.iter() {
                            let fits_state = k.wants_linear().is_none_or(|w| w == linear);
                            let text = RichText::new(k.label()).color(if fits_state {
                                p.ink
                            } else {
                                p.faint
                            });
                            let r = ui.add(egui::Button::selectable(sh.edit.kind == *k, text));
                            if r.clicked() {
                                sh.edit.select(*k);
                            }
                        }
                    });
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if linear {
                        tr!("Beeld: lineair")
                    } else {
                        tr!("Beeld: gestretcht")
                    })
                    .size(11.5)
                    .color(p.muted),
                );
            });
        });
        ui.add_space(gap);
        // voor/na
        ui.vertical(|ui| {
            ui.set_width(img_w);
            let max_h = remaining_height(ui, 34.0, 380.0);
            compare(ui, p, &mut sh.edit, vec2(img_w, max_h));
            ui.add_space(4.0);
            let s = &sh.edit;
            let status = if s.running.is_some() || s.pending.is_some() {
                tr!("Voorbeeld berekenen…").to_string()
            } else if let Some(e) = &s.trial_err {
                e.clone()
            } else if let Some((_, _, _, ms)) = &s.trial {
                tr!(
                    "Voorbeeld klaar ({ms} ms). Sleep de scheiding om te vergelijken. {a}.",
                    ms = ms,
                    a = s.zoom.status()
                )
            } else {
                tr!("Verander een instelling voor een voorbeeld.").into()
            };
            ui.label(
                RichText::new(status)
                    .size(11.5)
                    .color(if s.trial_err.is_some() {
                        p.critical
                    } else {
                        p.muted
                    }),
            );
        });
        ui.add_space(gap);
        // instellingen, historie, opslaan
        ui.vertical(|ui| {
            ui.set_width(right_w);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().slider_width = (ui.available_width() - 104.0 - 64.0).max(60.0);
                let kind = sh.edit.kind;
                ui.label(RichText::new(kind.label()).size(16.0).strong().color(p.ink));
                let linear = sh.edit.current().map(|c| c.1).unwrap_or(true);
                if let Some(w) = kind.wants_linear() {
                    if w != linear {
                        ui.horizontal(|ui| {
                            dot(ui, p.warning);
                            ui.label(
                                RichText::new(if w {
                                    tr!("Hoort vóór de stretch (beeld is al gestretcht)")
                                } else {
                                    tr!("Hoort na de stretch (beeld is nog lineair)")
                                })
                                .size(11.5)
                                .color(p.ink),
                            );
                        });
                    }
                }
                // presets
                let mut chosen: Option<Step> = None;
                let user = sh.presets_value()["presets"][kind.key()].clone();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Preset")).color(p.muted));
                    egui::ComboBox::from_id_salt("preset")
                        .selected_text(tr!("kiezen…"))
                        .width(ui.available_width() - 8.0)
                        .show_ui(ui, |ui| {
                            for (name, st) in kind.presets() {
                                if ui.selectable_label(false, name).clicked() {
                                    chosen = Some(st);
                                }
                            }
                            if let Some(map) = user.as_object() {
                                if !map.is_empty() {
                                    ui.separator();
                                }
                                for (name, v) in map {
                                    if let Ok(st) = serde_json::from_value::<Step>(v.clone()) {
                                        if ui.selectable_label(false, name).clicked() {
                                            chosen = Some(st);
                                        }
                                    }
                                }
                            }
                        });
                });
                ui.add_space(4.0);
                let s = &mut sh.edit;
                if let Some(st) = chosen {
                    s.draft = st;
                    s.touch();
                }
                if params_ui(ui, p, &mut s.draft) {
                    s.touch();
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ready = matches!(&s.trial, Some((id, ..)) if *id == s.trial_id)
                        && s.pending.is_none()
                        && s.running.is_none();
                    let b =
                        egui::Button::new(RichText::new(tr!("Toepassen")).strong().color(p.page))
                            .fill(p.accent);
                    if ui.add_enabled(ready, b).clicked() {
                        apply = true;
                    }
                    if ui.button(tr!("Standaard")).clicked() {
                        s.draft = kind.default_step();
                        s.touch();
                    }
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut s.preset_name)
                            .hint_text(tr!("naam van preset"))
                            .desired_width(ui.available_width() - 84.0),
                    );
                    if ui
                        .add_enabled(
                            !s.preset_name.trim().is_empty(),
                            egui::Button::new(tr!("Bewaren")),
                        )
                        .clicked()
                    {
                        save_preset = true;
                    }
                });
            });
            ui.add_space(10.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("HISTORIE"));
                let s = &mut sh.edit;
                let mut jump = None;
                let row = |ui: &mut Ui,
                           i: usize,
                           text: String,
                           ms: Option<u128>,
                           active: bool,
                           undone: bool| {
                    let col = if undone { p.muted } else { p.ink };
                    let mut t = format!("{i}  {text}");
                    if let Some(ms) = ms {
                        t.push_str(&format!("  ({ms} ms)"));
                    }
                    ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                        ui.add(egui::Button::selectable(
                            active,
                            RichText::new(t).size(12.0).color(col),
                        ))
                        .clicked()
                    })
                    .inner
                };
                if row(ui, 0, tr!("Origineel").into(), None, s.cursor == 0, false) {
                    jump = Some(0);
                }
                for (i, e) in s.hist.iter().enumerate() {
                    if row(
                        ui,
                        i + 1,
                        e.step.summary(),
                        Some(e.ms),
                        s.cursor == i + 1,
                        i + 1 > s.cursor,
                    ) {
                        jump = Some(i + 1);
                    }
                }
                if let Some(j) = jump {
                    if j != s.cursor {
                        s.cursor = j;
                        s.invalidate();
                    }
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(s.cursor > 0, egui::Button::new(tr!("Ongedaan maken")))
                        .on_hover_text(tr!("Ctrl+Z"))
                        .clicked()
                    {
                        s.undo();
                    }
                    if ui
                        .add_enabled(s.cursor < s.hist.len(), egui::Button::new(tr!("Opnieuw")))
                        .on_hover_text(tr!("Ctrl+Y"))
                        .clicked()
                    {
                        s.redo();
                    }
                });
            });
            ui.add_space(10.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("WERKSTROOM"));
                let flows = sh.presets_value()["werkstromen"].clone();
                let busy = sh.edit.busy;
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("werkstroom")
                        .selected_text(tr!("Werkstroom toepassen…"))
                        .width(ui.available_width() - 40.0)
                        .show_ui(ui, |ui| {
                            let mut any = false;
                            if let Some(map) = flows.as_object() {
                                for (name, v) in map {
                                    if let Ok(wf) = serde_json::from_value::<Workflow>(v.clone()) {
                                        any = true;
                                        if ui.selectable_label(false, name).clicked() && !busy {
                                            replay = Some(wf);
                                        }
                                    }
                                }
                            }
                            if !any {
                                ui.label(
                                    RichText::new(tr!("Nog geen bewaarde werkstromen"))
                                        .color(p.muted),
                                );
                            }
                        });
                });
                let s = &mut sh.edit;
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut s.flow_name)
                            .hint_text(tr!("naam van werkstroom"))
                            .desired_width(ui.available_width() - 84.0),
                    );
                    if ui
                        .add_enabled(
                            s.cursor > 0 && !s.flow_name.trim().is_empty(),
                            egui::Button::new(tr!("Bewaren")),
                        )
                        .clicked()
                    {
                        save_flow = true;
                    }
                });
                ui.add_space(4.0);
                if ui
                    .add_enabled(
                        !busy && s.cursor > 0,
                        egui::Button::new(tr!("Opslaan op volle resolutie (FITS, PNG, JPG)")),
                    )
                    .clicked()
                {
                    save_full = true;
                }
                if let Some(src) = &s.src {
                    let (w, h, _) = src.full;
                    ui.label(
                        RichText::new(tr!(
                            "Voorbeeld op {a}×{a2} (volle beeld {w}×{h}{a3}).",
                            a = src.work.width,
                            a2 = src.work.height,
                            w = w,
                            h = h,
                            a3 = src
                                .bayer
                                .as_ref()
                                .map(|b| tr!(", mozaïek {b}", b = b))
                                .unwrap_or_default()
                        ))
                        .size(11.5)
                        .color(p.muted),
                    );
                }
            });
        });
    });
    if apply {
        sh.edit_apply();
    }
    if save_preset {
        let name = sh.edit.preset_name.trim().to_string();
        let v = serde_json::to_value(&sh.edit.draft).unwrap_or(Value::Null);
        let key = sh.edit.kind.key();
        let mut group = sh.presets_value()["presets"][key].clone();
        if !group.is_object() {
            group = json!({});
        }
        group[&name] = v;
        let mut all = sh.presets_value()["presets"].clone();
        if !all.is_object() {
            all = json!({});
        }
        all[key] = group;
        sh.save_user("presets", "", Value::Null);
        sh.settings.data["bewerken"]["presets"] = all;
        let _ = sh.settings.save();
        sh.edit.message = Some((tr!("Preset “{name}” bewaard", name = name), false));
        sh.edit.preset_name.clear();
    }
    if save_flow {
        let name = sh.edit.flow_name.trim().to_string();
        let v = serde_json::to_value(sh.edit.workflow()).unwrap_or(Value::Null);
        sh.save_user("werkstromen", &name, v);
        sh.edit.message = Some((tr!("Werkstroom “{name}” bewaard", name = name), false));
        sh.edit.flow_name.clear();
    }
    if let Some(wf) = replay {
        sh.edit_replay(&ctx, wf);
    }
    if save_full {
        sh.edit_save_full(&ctx);
    }
}
