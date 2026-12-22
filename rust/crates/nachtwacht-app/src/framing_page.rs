//! Tabblad "Kadreren": het beeldveld van de camera op een kaart rond een doel, getekend uit
//! de sterrencatalogus (sterren naar helderheid) en de zoekcatalogus (OpenNGC: nevels,
//! stelsels en hopen met hun maat), met een RA/Dec-net. Het kader is te verslepen en te
//! draaien (de camerahoek is een advies: er is geen rotator, dus de app zegt hoe ver je de
//! camera moet draaien ten opzichte van de laatst opgeloste opname), optioneel als mozaïek
//! met overlap. Onder de kaart ligt een echte hemelfoto (DSS2 in kleur, HiPS-tegels; zie
//! `framing_photo`): hoe verder je inzoomt, hoe scherper. Tegels die je eenmaal zag (of
//! vooraf ophaalde) staan op schijf, dus buiten werkt het ook zonder internet.
//!
//! Het rekenwerk (veld, panelen, slepen, draaien) staat in `nachtwacht_solve::framing` en is
//! daar getest; dit scherm tekent en verwerkt de muis. Sterren laden gebeurt in een
//! werkthread.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui,
};
use nachtwacht_core::catalog;
use nachtwacht_devices::manager::fmt_dec;
use nachtwacht_devices::DeviceKind;
use nachtwacht_i18n::tr;
use nachtwacht_solve::catalog::CatalogStar;
use nachtwacht_solve::framing::{self, drag_frame, rotate_frame, rotation_advice, Framing, View};
use nachtwacht_solve::{CatalogFile, StarCatalog};
use serde_json::json;

use crate::devices::{pairs_grid, ra_fmt, Pair};
use crate::theme::{is_red, Palette};
use crate::widgets::*;
use crate::Shared;

/// Sterren voor een stuk hemel: midden, straal, magnitudegrens en de lijst.
struct StarSet {
    ra: f64,
    dec: f64,
    radius: f64,
    mag: f64,
    stars: Arc<Vec<CatalogStar>>,
}

enum CatMsg {
    Opened(Result<Arc<CatalogFile>, String>),
    Stars(StarSet),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Frame,
    Rotate,
    Pan,
}

pub struct FramingState {
    loaded: bool,
    pub view: View,
    pub frame: Framing,
    pub name: String,
    pub kind: String,
    pub query: String,
    pub mosaic: bool,
    pub selected: usize,
    pub show_stars: bool,
    pub show_dso: bool,
    pub show_names: bool,
    pub show_grid: bool,
    pub show_last: bool,
    pub photo: crate::framing_photo::PhotoState,
    pub save_name: Option<String>,
    pub message: Option<(String, bool)>,
    catalog: Option<Arc<CatalogFile>>,
    cat_error: Option<String>,
    opening: bool,
    stars: Option<StarSet>,
    loading: bool,
    drag: Option<DragMode>,
    tx: Sender<CatMsg>,
    rx: Receiver<CatMsg>,
}

impl Default for FramingState {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            loaded: false,
            view: View::new(83.82, -5.39, 160.0),
            frame: Framing::single(83.82, -5.39, 0.0, (2.8, 1.87)),
            name: "M42".into(),
            kind: String::new(),
            query: String::new(),
            mosaic: false,
            selected: 0,
            show_stars: false,
            show_dso: true,
            show_names: true,
            show_grid: true,
            show_last: true,
            photo: Default::default(),
            save_name: None,
            message: None,
            catalog: None,
            cat_error: None,
            opening: false,
            stars: None,
            loading: false,
            drag: None,
            tx,
            rx,
        }
    }
}

/// Grootste magnitude die bij een kaartschaal getekend wordt (meer is alleen ruis).
fn mag_limit(px_per_deg: f64) -> f64 {
    (7.0 + 2.2 * (px_per_deg / 40.0).max(1.0).log2()).clamp(7.0, 13.5)
}

/// Kleur per soort object.
fn dso_color(p: &Palette, kind: &str) -> Color32 {
    let k = kind.to_lowercase();
    if k.contains("stelsel") {
        p.series3
    } else if k.contains("hoop") {
        p.warning
    } else {
        p.critical.lerp_to_gamma(p.accent, 0.35)
    }
}

impl Shared {
    fn framing_load(&mut self) {
        if self.framing.loaded {
            return;
        }
        self.framing.loaded = true;
        let fov = nachtwacht_core::astro::fov_deg(&self.settings.optics());
        self.framing.frame.fov_deg = fov;
        let v = &self.settings.data["kadreren"];
        if let Some(b) = v["hemelfoto"].as_bool() {
            self.framing.photo.enabled = b;
        }
        if let Some(b) = v["hemelfoto_online"].as_bool() {
            self.framing.photo.online = b;
        }
        if let Some(d) = v["hemelfoto_helderheid"].as_f64() {
            self.framing.photo.dim = d.clamp(0.2, 1.0) as f32;
        }
        // zonder foto blijven de catalogussterren de kaart
        self.framing.show_stars = v["sterren"]
            .as_bool()
            .unwrap_or(!self.framing.photo.enabled);
        self.framing.photo.refresh_disk();
        if let Some(n) = v["doel"].as_str() {
            if let Some(f) = catalog::search(n, 1).into_iter().next() {
                self.framing_set_target(
                    f.target.name.clone(),
                    &f.target.kind,
                    f.target.ra_h,
                    f.target.dec_d,
                );
            }
        }
        self.framing_fit();
    }

    /// De hele hemel tot en met `order` gaan downloaden en dat onthouden, zodat het na een
    /// herstart vanzelf verdergaat.
    pub fn framing_sky_start(&mut self, ctx: &egui::Context, order: u8) {
        let k = self.settings.section_mut("kadreren");
        k["hele_hemel"] = json!(order);
        let _ = self.settings.save();
        let lat = self.framing_sky_lat();
        self.framing.photo.download_sky(ctx, order, lat);
    }

    /// Breedte waarvoor de onzichtbare hemel wordt overgeslagen (`None`: de hele bol).
    fn framing_sky_lat(&self) -> Option<f64> {
        let only_visible = self.settings.data["kadreren"]["hele_hemel_zichtbaar"]
            .as_bool()
            .unwrap_or(true);
        only_visible.then(|| self.settings.location().lat)
    }

    /// Bij het starten: een onafgemaakte download van de hele hemel weer oppakken.
    pub fn framing_sky_resume(&mut self, ctx: &egui::Context) {
        let order = self.settings.data["kadreren"]["hele_hemel"]
            .as_u64()
            .unwrap_or(0) as u8;
        let online = self.settings.data["kadreren"]["hemelfoto_online"]
            .as_bool()
            .unwrap_or(true);
        if order >= nachtwacht_solve::hips::MIN_ORDER
            && online
            && std::env::var_os("NACHTWACHT_OFFLINE").is_none()
        {
            let lat = self.framing_sky_lat();
            self.framing.photo.download_sky(ctx, order, lat);
        }
    }

    /// Kaart passend rond het kader.
    pub fn framing_fit(&mut self) {
        let f = &mut self.framing;
        let (w, h) = f.frame.total_size();
        f.view = View {
            ra_deg: f.frame.ra_deg,
            dec_deg: f.frame.dec_deg,
            px_per_deg: (560.0 / w.max(h * 1.4).max(0.05)).clamp(20.0, 4000.0),
            flipped: false,
        };
    }

    /// Nieuw doel: kader en kaart erheen; een bewaarde kadrering (hoek, mozaïek) erbij.
    pub fn framing_set_target(&mut self, name: String, kind: &str, ra_h: f64, dec: f64) {
        let saved = self.settings.data["kadreringen"][name.as_str()].clone();
        let f = &mut self.framing;
        f.frame.ra_deg = ra_h * 15.0;
        f.frame.dec_deg = dec;
        f.kind = kind.to_string();
        f.selected = 0;
        if saved.is_object() {
            f.frame.rotation_deg = saved["rotatie"].as_f64().unwrap_or(0.0);
            f.frame.cols = saved["kolommen"].as_u64().unwrap_or(1).clamp(1, 8) as u32;
            f.frame.rows = saved["rijen"].as_u64().unwrap_or(1).clamp(1, 8) as u32;
            f.frame.overlap = saved["overlap"].as_f64().unwrap_or(0.2);
            if let (Some(r), Some(d)) = (saved["ra"].as_f64(), saved["dec"].as_f64()) {
                f.frame.ra_deg = r;
                f.frame.dec_deg = d;
            }
            f.mosaic = f.frame.cols * f.frame.rows > 1;
        }
        f.name = name;
        self.framing_fit();
    }

    /// Het kader van de laatst opgeloste opname overnemen (midden en draaiing).
    pub fn framing_from_last(&mut self) -> bool {
        let Some(r) = self.devices.solve.last.clone() else {
            return false;
        };
        let f = &mut self.framing;
        f.frame.ra_deg = r.solution.ra_deg;
        f.frame.dec_deg = r.solution.dec_deg;
        f.frame.rotation_deg = r.solution.rotation_deg;
        f.frame.fov_deg = (r.solution.field_width_deg, r.solution.field_height_deg);
        f.name = tr!("Laatste opname").into();
        self.framing_fit();
        true
    }

    fn framing_tick(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.framing.rx.try_recv() {
            match m {
                CatMsg::Opened(Ok(c)) => {
                    self.framing.opening = false;
                    self.framing.catalog = Some(c);
                    self.framing.cat_error = None;
                }
                CatMsg::Opened(Err(e)) => {
                    self.framing.opening = false;
                    self.framing.cat_error = Some(e);
                }
                CatMsg::Stars(s) => {
                    self.framing.loading = false;
                    self.framing.stars = Some(s);
                }
            }
        }
        let f = &mut self.framing;
        if f.catalog.is_none() && !f.opening && f.cat_error.is_none() {
            f.opening = true;
            let tx = f.tx.clone();
            let ctx2 = ctx.clone();
            std::thread::spawn(move || {
                let r = nachtwacht_solve::download::open_default()
                    .map(Arc::new)
                    .map_err(|e| e.to_string());
                let _ = tx.send(CatMsg::Opened(r));
                ctx2.request_repaint();
            });
        }
    }

    /// Sterren laden als de kaart buiten het geladen stuk komt of dieper moet.
    fn framing_need_stars(&mut self, ctx: &egui::Context, radius: f64) {
        let f = &mut self.framing;
        let Some(cat) = f.catalog.clone() else { return };
        if f.loading {
            return;
        }
        let mag = mag_limit(f.view.px_per_deg);
        let ok = f.stars.as_ref().is_some_and(|s| {
            let d = nachtwacht_solve::coords::separation_deg(
                s.ra,
                s.dec,
                f.view.ra_deg,
                f.view.dec_deg,
            );
            d + radius <= s.radius && (s.mag - mag).abs() < 0.6
        });
        if ok {
            return;
        }
        f.loading = true;
        let (ra, dec) = (f.view.ra_deg, f.view.dec_deg);
        let r = (radius * 1.4).min(60.0);
        let tx = f.tx.clone();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let stars = cat.stars_in_cone(ra, dec, r, mag).unwrap_or_default();
            let _ = tx.send(CatMsg::Stars(StarSet {
                ra,
                dec,
                radius: r,
                mag,
                stars: Arc::new(stars),
            }));
            ctx2.request_repaint();
        });
    }

    /// Bewaar het kader als eigen doel (Doelen) met hoek en mozaïek in `kadreringen`.
    fn framing_save(&mut self, name: &str) {
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        let f = &self.framing;
        let (w, h) = f.frame.total_size();
        let kind = if f.kind.is_empty() {
            "Komeet of ander".to_string()
        } else {
            f.kind.clone()
        };
        let t = catalog::Target {
            name: name.clone(),
            common: String::new(),
            kind,
            ra_h: f.frame.ra_deg / 15.0,
            dec_d: f.frame.dec_deg,
            size_w: w * 60.0,
            size_h: h * 60.0,
            mag: 99.0,
        };
        let mut own = self.settings.own_targets();
        own.retain(|o| o.name != name);
        own.push(t);
        self.settings.set_own_targets(&own);
        let v = json!({
            "ra": f.frame.ra_deg,
            "dec": f.frame.dec_deg,
            "rotatie": f.frame.rotation_deg,
            "kolommen": if f.mosaic { f.frame.cols } else { 1 },
            "rijen": if f.mosaic { f.frame.rows } else { 1 },
            "overlap": f.frame.overlap,
        });
        let all = self.settings.section_mut("kadreringen");
        if !all.is_object() {
            *all = json!({});
        }
        all[name.as_str()] = v;
        let _ = self.settings.save();
        self.recompute();
        self.framing.message = Some((
            tr!(
                "Bewaard als doel {n} (camerahoek {r}°); staat bij Doelen onder je eigen doelen.",
                n = name,
                r = format!("{:.1}", self.framing.frame.rotation_deg)
            ),
            false,
        ));
    }

    /// Kadreerhulp openen op een doel (bijvoorbeeld vanuit Doelen).
    pub fn framing_open(&mut self, name: &str) {
        self.framing_load();
        if let Some(pl) = self.plans.iter().find(|p| p.target.name == name) {
            let t = pl.target.clone();
            self.framing_set_target(t.name, &t.kind, t.ra_h, t.dec_d);
        }
        self.goto = Some(crate::Page::Framing);
    }

    /// Testhaak `NACHTWACHT_FRAMING_DEMO=<doel>[,mozaiek=2x2][,hoek=30]`.
    pub fn framing_env_hook(&mut self) {
        let Ok(v) = std::env::var("NACHTWACHT_FRAMING_DEMO") else {
            return;
        };
        self.framing_load();
        let mut parts = v.split(',');
        let name = parts.next().unwrap_or("M42").trim().to_string();
        if let Some(f) = catalog::search(&name, 1).into_iter().next() {
            self.framing_set_target(
                f.target.name.clone(),
                &f.target.kind,
                f.target.ra_h,
                f.target.dec_d,
            );
        }
        for p in parts {
            match p.split_once('=') {
                Some(("mozaiek", m)) => {
                    if let Some((c, r)) = m.split_once('x') {
                        self.framing.frame.cols = c.parse().unwrap_or(2);
                        self.framing.frame.rows = r.parse().unwrap_or(2);
                        self.framing.mosaic = true;
                    }
                }
                Some(("hoek", a)) => {
                    self.framing.frame.rotation_deg = a.parse().unwrap_or(0.0);
                }
                _ => {}
            }
        }
        self.framing_fit();
    }
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    sh.framing_load();
    let ctx = ui.ctx().clone();
    sh.framing_tick(&ctx);
    let optics = sh.settings.optics();
    let f = &sh.framing.frame;
    let sub = tr!(
        "Beeldveld {a}° × {b}° bij {c} mm · sleep de kaart, verplaats het kader aan de greep in het midden, draai aan het bolletje, muiswiel = zoomen",
        a = format!("{:.2}", f.fov_deg.0),
        b = format!("{:.2}", f.fov_deg.1),
        c = format!("{:.0}", optics.focal_length_mm)
    );
    page_header(ui, p, tr!("Kadreren"), &sub);
    let full = ui.available_width();
    let side = 330.0_f32.min(full * 0.36);
    ui.horizontal_top(|ui| {
        // tussenruimte van egui (twee keer rond de 16 px) meetellen
        let canvas_w = (full - side - 16.0 - 2.0 * ui.spacing().item_spacing.x).max(320.0);
        ui.vertical(|ui| {
            ui.set_width(canvas_w);
            canvas(ui, p, sh, canvas_w);
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            ui.set_width(side);
            controls(ui, p, sh);
        });
    });
}

// ───────────────────────────── kaart ─────────────────────────────

fn canvas(ui: &mut Ui, p: &Palette, sh: &mut Shared, w: f32) {
    let h = remaining_height(ui, 30.0, 420.0).min(w * 0.78);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click_and_drag());
    let c = rect.center();
    let red = is_red(p);
    let bg = if red {
        Color32::BLACK
    } else {
        Color32::from_rgb(6, 7, 17)
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, bg);
    let half_diag = (w.hypot(h) / 2.0) as f64;
    let radius = half_diag / sh.framing.view.px_per_deg;
    let ctx = ui.ctx().clone();
    sh.framing_need_stars(&ctx, radius);
    let view_now = sh.framing.view;
    sh.framing.photo.tick(&ctx, &view_now, rect.size());
    // muis
    let ptr = resp.interact_pointer_pos().or(resp.hover_pos());
    let rel = |q: Pos2| ((q.x - c.x) as f64, (q.y - c.y) as f64);
    {
        let f = &mut sh.framing;
        let handle =
            handle_pos(&f.view, &f.frame).map(|(x, y)| pos2(c.x + x as f32, c.y + y as f32));
        // het kader verplaats je aan de greep in het midden (of met Shift ingedrukt);
        // gewoon slepen verschuift altijd de kaart, ook binnen het kader
        let grip = f
            .view
            .to_screen(f.frame.ra_deg, f.frame.dec_deg)
            .map(|(x, y)| pos2(c.x + x as f32, c.y + y as f32));
        let shift = ui.input(|i| i.modifiers.shift);
        let on_grip = |q: Pos2| grip.is_some_and(|g| g.distance(q) < GRIP_R + 4.0);
        let on_handle = |q: Pos2| handle.is_some_and(|hp| hp.distance(q) < 14.0);
        if resp.drag_started() {
            // waar de knop werd ingedrukt, niet waar de muis is als het slepen begint
            // (dat is al een paar pixels verder, soms buiten de greep)
            let start = ui.input(|i| i.pointer.press_origin()).or(ptr);
            if let Some(q) = start {
                let (x, y) = rel(q);
                let (ra, dec) = f.view.to_sky(x, y);
                f.drag = Some(if on_handle(q) {
                    DragMode::Rotate
                } else if on_grip(q) || (shift && f.frame.contains(ra, dec)) {
                    DragMode::Frame
                } else {
                    DragMode::Pan
                });
            }
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            match (f.drag, ptr) {
                (Some(DragMode::Frame), _) => {
                    f.frame = drag_frame(&f.view, &f.frame, d.x as f64, d.y as f64);
                }
                (Some(DragMode::Rotate), Some(q)) => {
                    let (x, y) = rel(q);
                    f.frame =
                        rotate_frame(&f.view, &f.frame, (x - d.x as f64, y - d.y as f64), (x, y));
                }
                (Some(DragMode::Pan), _) => {
                    f.view = f.view.panned(d.x as f64, d.y as f64);
                }
                _ => {}
            }
        }
        if resp.drag_stopped() {
            f.drag = None;
        }
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 400.0);
            if dy.abs() > 0.0 {
                f.view.px_per_deg =
                    (f.view.px_per_deg * (dy as f64 * 0.003).exp()).clamp(15.0, 5000.0);
                ui.ctx()
                    .input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
            }
            let cursor = match f.drag {
                Some(DragMode::Pan) => egui::CursorIcon::Grabbing,
                Some(DragMode::Frame) => egui::CursorIcon::Move,
                Some(DragMode::Rotate) => egui::CursorIcon::Alias,
                None => match ptr {
                    Some(q) if on_handle(q) => egui::CursorIcon::Alias,
                    Some(q) if on_grip(q) => egui::CursorIcon::Move,
                    Some(q)
                        if shift && {
                            let (x, y) = rel(q);
                            let (ra, dec) = f.view.to_sky(x, y);
                            f.frame.contains(ra, dec)
                        } =>
                    {
                        egui::CursorIcon::Move
                    }
                    Some(_) => egui::CursorIcon::Grab,
                    None => egui::CursorIcon::Default,
                },
            };
            ui.ctx().set_cursor_icon(cursor);
        }
        if resp.double_clicked() {
            f.view.ra_deg = f.frame.ra_deg;
            f.view.dec_deg = f.frame.dec_deg;
        }
    }
    let f = &sh.framing;
    let view = f.view;
    let to = |ra: f64, dec: f64| {
        view.to_screen(ra, dec)
            .map(|(x, y)| pos2(c.x + x as f32, c.y + y as f32))
    };
    let inside = rect.expand(40.0);
    // hemelfoto
    f.photo.draw(&painter, c, &view, red);
    // RA/Dec-net
    if f.show_grid {
        grid(&painter, p, &view, rect, radius);
    }
    // sterren
    let lim = mag_limit(view.px_per_deg);
    if f.show_stars {
        if let Some(s) = &f.stars {
            let star_col = if red {
                p.ink
            } else {
                Color32::from_rgb(235, 240, 255)
            };
            for st in s.stars.iter() {
                let m = st.mag as f64;
                if m > lim {
                    break;
                }
                let Some(q) = to(st.ra_deg, st.dec_deg) else {
                    continue;
                };
                if !inside.contains(q) {
                    continue;
                }
                let k = (lim - m).max(0.0);
                let r = (0.55 + 0.42 * k).min(6.0) as f32;
                let a = (0.35 + 0.1 * k).min(1.0) as f32;
                if m < 4.5 {
                    painter.circle_filled(q, r * 2.2, star_col.gamma_multiply(0.08));
                }
                painter.circle_filled(q, r, star_col.gamma_multiply(a));
            }
        }
    }
    // deep-sky
    if f.show_dso {
        dso_layer(&painter, p, &view, c, rect, radius, f.show_names);
    }
    // laatste opname
    if f.show_last {
        if let Some(r) = &sh.devices.solve.last {
            let s = &r.solution;
            let last = Framing::single(
                s.ra_deg,
                s.dec_deg,
                s.rotation_deg,
                (s.field_width_deg, s.field_height_deg),
            );
            let k = last.panel_corners((s.ra_deg, s.dec_deg));
            let pts: Vec<Pos2> = k.iter().filter_map(|q| to(q.0, q.1)).collect();
            if pts.len() == 4 {
                let mut ring = pts.clone();
                ring.push(pts[0]);
                for sh in egui::Shape::dashed_line(&ring, Stroke::new(1.2, p.good_text), 6.0, 4.0) {
                    painter.add(sh);
                }
                painter.text(
                    pts[3] + vec2(4.0, -4.0),
                    Align2::LEFT_BOTTOM,
                    tr!("laatste opname"),
                    FontId::proportional(11.5),
                    p.good_text,
                );
            }
        }
    }
    // het kader (of de panelen)
    let fr = if f.mosaic {
        f.frame
    } else {
        Framing {
            cols: 1,
            rows: 1,
            ..f.frame
        }
    };
    let centres = fr.panel_centres();
    for (i, pc) in centres.iter().enumerate() {
        let k = fr.panel_corners(*pc);
        let pts: Vec<Pos2> = k.iter().filter_map(|q| to(q.0, q.1)).collect();
        if pts.len() != 4 {
            continue;
        }
        let sel = f.mosaic && i == f.selected;
        let (fill, stroke) = if !f.mosaic {
            (p.accent.gamma_multiply(0.06), Stroke::new(1.6, p.accent))
        } else if sel {
            (p.accent.gamma_multiply(0.14), Stroke::new(2.2, p.accent))
        } else {
            (
                Color32::TRANSPARENT,
                Stroke::new(1.0, p.accent.gamma_multiply(0.75)),
            )
        };
        painter.add(egui::Shape::convex_polygon(pts.clone(), fill, stroke));
    }
    // paneelnummers in het midden van elk paneel (na de randen, dus altijd leesbaar)
    if f.mosaic {
        for (i, pc) in centres.iter().enumerate() {
            let Some(m) = to(pc.0, pc.1) else {
                continue;
            };
            let sel = i == f.selected;
            painter.circle_filled(m, 10.0, if sel { p.accent } else { bg });
            painter.circle_stroke(m, 10.0, Stroke::new(1.2, p.accent));
            painter.text(
                m,
                Align2::CENTER_CENTER,
                format!("{}", i + 1),
                FontId::monospace(12.0),
                if sel { bg } else { p.accent },
            );
        }
    }
    // midden, boven en het draaibolletje
    if let Some(m) = to(f.frame.ra_deg, f.frame.dec_deg) {
        // greep om het kader te verplaatsen: rondje met vier pijltjes
        let hot =
            f.drag == Some(DragMode::Frame) || ptr.is_some_and(|q| q.distance(m) < GRIP_R + 4.0);
        let r = if hot { GRIP_R + 1.5 } else { GRIP_R };
        painter.circle_filled(
            m,
            r,
            if hot {
                p.accent
            } else {
                bg.gamma_multiply(0.85)
            },
        );
        painter.circle_stroke(m, r, Stroke::new(1.5, p.accent));
        let ink = if hot { bg } else { p.accent };
        let s = Stroke::new(1.3, ink);
        let a = r - 3.5;
        for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            let d = vec2(dx, dy);
            let tip = m + d * a;
            let side = vec2(-dy, dx) * 2.6;
            painter.line_segment([m + d * 2.0, tip], s);
            painter.line_segment([tip, tip - d * 2.6 + side], s);
            painter.line_segment([tip, tip - d * 2.6 - side], s);
        }
    }
    if let Some((hx, hy)) = handle_pos(&view, &f.frame) {
        let hp = pos2(c.x + hx as f32, c.y + hy as f32);
        let (ux, uy) = view.pa_to_screen(f.frame.ra_deg, f.frame.dec_deg, f.frame.rotation_deg);
        let top = hp - vec2(ux as f32, uy as f32) * 16.0;
        painter.line_segment([top, hp], Stroke::new(1.2, p.accent));
        let hot = f.drag == Some(DragMode::Rotate) || ptr.is_some_and(|q| q.distance(hp) < 14.0);
        painter.circle_filled(hp, if hot { 7.0 } else { 5.5 }, p.accent);
        painter.circle_stroke(hp, if hot { 7.0 } else { 5.5 }, Stroke::new(1.5, bg));
    }
    // kompas en schaal
    compass(&painter, p, &view, rect);
    scale_bar(&painter, p, &view, rect);
    // kopregel
    let head = format!(
        "{} · {}  {} · {:.1}°",
        if f.name.is_empty() {
            tr!("Eigen positie")
        } else {
            f.name.as_str()
        },
        ra_fmt(f.frame.ra_deg / 15.0),
        fmt_dec(f.frame.dec_deg),
        f.frame.rotation_deg
    );
    let note = if f.photo.enabled && !f.show_stars {
        f.photo.status().unwrap_or_else(|| {
            tr!("Hemelfoto DSS2 in kleur · zoom in voor meer detail").to_string()
        })
    } else if f.catalog.is_none() {
        if f.cat_error.is_some() {
            tr!("Sterrencatalogus niet gedownload: alleen deep-sky-objecten").to_string()
        } else {
            tr!("Sterrencatalogus openen…").to_string()
        }
    } else if f.loading {
        tr!("Sterren laden…").to_string()
    } else {
        tr!(
            "{n} sterren tot magnitude {m}",
            n = f
                .stars
                .as_ref()
                .map(|s| s.stars.iter().take_while(|x| (x.mag as f64) <= lim).count())
                .unwrap_or(0),
            m = format!("{lim:.1}")
        )
    };
    // Statustekst linksboven met een donkere ondergrond, zodat de gradenlabels van het
    // raster er niet doorheen lopen.
    let g_head = painter.layout_no_wrap(head, FontId::proportional(13.5), p.ink);
    let g_note = painter.layout_no_wrap(note, FontId::proportional(11.5), p.muted);
    let pos_head = rect.left_top() + vec2(12.0, 10.0);
    let pos_note = rect.left_top() + vec2(12.0, 30.0);
    let back = Rect::from_min_size(
        rect.left_top() + vec2(4.0, 4.0),
        vec2(
            g_head.size().x.max(g_note.size().x) + 16.0,
            26.0 + g_note.size().y + 6.0,
        ),
    );
    painter.rect(
        back,
        5.0,
        bg.gamma_multiply(0.88),
        Stroke::new(1.0, p.border.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
    painter.galley(pos_head, g_head, p.ink);
    painter.galley(pos_note, g_note, p.muted);
    // bron van de foto en hoe ver hij is
    if f.photo.enabled && f.photo.has_image() {
        let mut t = format!("{} · {}", tr!("Hemelfoto"), f.photo.credit());
        if let (Some(s), true) = (f.photo.status(), f.show_stars) {
            t = format!("{s}  ·  {t}");
        }
        let g = painter.layout_no_wrap(t, FontId::proportional(10.5), p.muted);
        let at = pos2(
            rect.center().x - g.size().x / 2.0,
            rect.bottom() - g.size().y - 8.0,
        );
        painter.rect_filled(
            Rect::from_min_size(at - vec2(6.0, 3.0), g.size() + vec2(12.0, 6.0)),
            4.0,
            bg.gamma_multiply(0.75),
        );
        painter.galley(at, g, p.muted);
    } else if let Some(s) = f.photo.status() {
        let g = painter.layout_no_wrap(s, FontId::proportional(10.5), p.muted);
        let at = pos2(
            rect.center().x - g.size().x / 2.0,
            rect.bottom() - g.size().y - 8.0,
        );
        painter.galley(at, g, p.muted);
    }
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, p.border),
        egui::StrokeKind::Inside,
    );
    // hemelpositie onder de muis
    if let Some(q) = resp.hover_pos() {
        let (x, y) = rel(q);
        let (ra, dec) = view.to_sky(x, y);
        ui.label(
            RichText::new(format!("{}  {}", ra_fmt(ra / 15.0), fmt_dec(dec)))
                .size(11.5)
                .family(egui::FontFamily::Monospace)
                .color(p.faint),
        );
    } else {
        ui.label(
            RichText::new(tr!(
                "Slepen = kaart verschuiven · greep in het midden (of Shift + slepen) = kader verplaatsen · dubbelklik = kader in het midden"
            ))
            .size(11.5)
            .color(p.faint),
        );
    }
}

/// Straal van de greep in het midden van het kader.
const GRIP_R: f32 = 9.0;

/// Plek van het draaibolletje: boven het midden van de bovenrand, iets erbuiten.
fn handle_pos(view: &View, f: &Framing) -> Option<(f64, f64)> {
    let fr = Framing {
        cols: 1,
        rows: 1,
        ..*f
    };
    let (_, th) = f.total_size();
    let top = fr.at(0.0, th / 2.0);
    let (x, y) = view.to_screen(top.0, top.1)?;
    let (ux, uy) = view.pa_to_screen(top.0, top.1, f.rotation_deg);
    Some((x + ux * 22.0, y + uy * 22.0))
}

fn grid(painter: &egui::Painter, p: &Palette, view: &View, rect: Rect, radius: f64) {
    let c = rect.center();
    let col = p.muted.gamma_multiply(0.28);
    let stroke = Stroke::new(1.0, col);
    let lab = p.muted.gamma_multiply(0.8);
    let to = |ra: f64, dec: f64| {
        view.to_screen(ra, dec)
            .map(|(x, y)| pos2(c.x + x as f32, c.y + y as f32))
    };
    let step = framing::grid_step_deg(radius * 2.0 * 0.75);
    let dec0 = (view.dec_deg - radius).max(-90.0);
    let dec1 = (view.dec_deg + radius).min(90.0);
    let pole = dec1 >= 89.99 || dec0 <= -89.99;
    // declinatielijnen
    let mut d = (dec0 / step).ceil() * step;
    while d <= dec1 {
        if d.abs() < 89.999 {
            let span = if pole {
                180.0
            } else {
                (radius / d.to_radians().cos().max(0.02)).min(180.0)
            };
            let n = 160;
            let mut line: Vec<Pos2> = Vec::new();
            let mut label: Option<Pos2> = None;
            for i in 0..=n {
                let ra = view.ra_deg - span + 2.0 * span * i as f64 / n as f64;
                match to(ra, d).filter(|q| rect.expand(60.0).contains(*q)) {
                    Some(q) => {
                        if rect.contains(q) && label.is_none_or(|l| q.x < l.x) {
                            label = Some(q);
                        }
                        line.push(q);
                    }
                    None => {
                        if line.len() > 1 {
                            painter.add(egui::Shape::line(std::mem::take(&mut line), stroke));
                        }
                        line.clear();
                    }
                }
            }
            if line.len() > 1 {
                painter.add(egui::Shape::line(line, stroke));
            }
            if let Some(l) = label {
                painter.text(
                    pos2(rect.left() + 4.0, l.y - 2.0),
                    Align2::LEFT_BOTTOM,
                    dec_label(d, step),
                    FontId::monospace(10.5),
                    lab,
                );
            }
        }
        d += step;
    }
    // RA-lijnen: stap in tijdminuten
    let cosd = view.dec_deg.to_radians().cos().abs().max(0.05);
    let want = step / cosd;
    const RA_STEPS: [f64; 9] = [0.25, 0.5, 1.25, 2.5, 3.75, 7.5, 15.0, 30.0, 45.0];
    let rs = RA_STEPS
        .iter()
        .copied()
        .find(|s| *s >= want)
        .unwrap_or(45.0);
    let span = if pole {
        180.0
    } else {
        (radius / cosd).min(180.0)
    };
    let mut ra = ((view.ra_deg - span) / rs).floor() * rs;
    while ra <= view.ra_deg + span + 1e-9 {
        let n = 120;
        let mut line: Vec<Pos2> = Vec::new();
        let mut label: Option<Pos2> = None;
        for i in 0..=n {
            let dd = dec0 + (dec1 - dec0) * i as f64 / n as f64;
            match to(ra, dd).filter(|q| rect.expand(60.0).contains(*q)) {
                Some(q) => {
                    if rect.contains(q) && label.is_none_or(|l| q.y > l.y) {
                        label = Some(q);
                    }
                    line.push(q);
                }
                None => {
                    if line.len() > 1 {
                        painter.add(egui::Shape::line(std::mem::take(&mut line), stroke));
                    }
                    line.clear();
                }
            }
        }
        if line.len() > 1 {
            painter.add(egui::Shape::line(line, stroke));
        }
        if let Some(l) = label {
            painter.text(
                pos2(l.x + 3.0, rect.bottom() - 4.0),
                Align2::LEFT_BOTTOM,
                ra_label(ra, rs),
                FontId::monospace(10.5),
                lab,
            );
        }
        ra += rs;
    }
}

fn dec_label(d: f64, step: f64) -> String {
    let sign = if d < 0.0 { "−" } else { "+" };
    let a = d.abs();
    if step >= 1.0 {
        format!("{sign}{a:.0}°")
    } else {
        let m = (a * 60.0).round() as i64;
        format!("{sign}{}°{:02}′", m / 60, m % 60)
    }
}

fn ra_label(ra: f64, step: f64) -> String {
    let m = (ra.rem_euclid(360.0) * 4.0).round() as i64; // tijdminuten
    let h = if matches!(nachtwacht_i18n::lang(), nachtwacht_i18n::Lang::En) {
        "h"
    } else {
        "u"
    };
    if step >= 15.0 {
        format!("{}{h}", m / 60 % 24)
    } else {
        format!("{}{h}{:02}m", m / 60 % 24, m % 60)
    }
}

fn dso_layer(
    painter: &egui::Painter,
    p: &Palette,
    view: &View,
    c: Pos2,
    rect: Rect,
    radius: f64,
    names: bool,
) {
    let ppd = view.px_per_deg;
    let mut labels: Vec<Rect> = Vec::new();
    for found in catalog::search_objects() {
        let t = &found.target;
        let size = t.size_w.max(t.size_h) / 60.0;
        let d = nachtwacht_solve::coords::separation_deg(
            view.ra_deg,
            view.dec_deg,
            t.ra_h * 15.0,
            t.dec_d,
        );
        if d > radius + size {
            continue;
        }
        let Some((x, y)) = view.to_screen(t.ra_h * 15.0, t.dec_d) else {
            continue;
        };
        let q = pos2(c.x + x as f32, c.y + y as f32);
        let a = (t.size_w / 120.0 * ppd) as f32; // halve lange as in pixels
        let b = (t.size_h / 120.0 * ppd) as f32;
        // te klein of te zwak voor dit zoomniveau
        let messier = t.name.starts_with('M') && t.name[1..].chars().all(|ch| ch.is_ascii_digit());
        if a < 2.0 && !messier && t.mag > 10.0 {
            continue;
        }
        if a < 4.0 && !messier && ppd < 120.0 {
            continue;
        }
        let col = dso_color(p, &t.kind);
        let stroke = Stroke::new(1.3, col.gamma_multiply(0.9));
        if a < 4.0 {
            painter.circle_stroke(q, 4.0, stroke);
        } else {
            let pa = framing::known_position_angle(&t.name);
            let (ra_ax, rb_ax, (ux, uy)) = match pa {
                Some(pa) => (a, b, view.pa_to_screen(t.ra_h * 15.0, t.dec_d, pa)),
                // geen positiehoek bekend: een cirkel van de gemiddelde maat
                None => ((a + b) / 2.0, (a + b) / 2.0, (0.0, -1.0)),
            };
            let (ux, uy) = (ux as f32, uy as f32);
            let (vx, vy) = (-uy, ux);
            let pts: Vec<Pos2> = (0..64)
                .map(|i| {
                    let th = i as f32 / 64.0 * std::f32::consts::TAU;
                    let (s, co) = th.sin_cos();
                    q + vec2(
                        ux * ra_ax * co + vx * rb_ax * s,
                        uy * ra_ax * co + vy * rb_ax * s,
                    )
                })
                .collect();
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        if names && (messier || a > 18.0 || t.mag < 9.0) {
            let text = if !t.common.is_empty() && a > 30.0 {
                format!("{} · {}", t.name, nachtwacht_i18n::t_dyn(&t.common))
            } else {
                t.name.clone()
            };
            let at = q + vec2(a.max(4.0) * 0.72 + 3.0, -a.max(4.0) * 0.72 - 1.0);
            let font = FontId::proportional(if messier { 12.5 } else { 11.5 });
            let galley = painter.layout_no_wrap(text, font, col);
            let r = Rect::from_min_size(at - vec2(0.0, galley.size().y), galley.size());
            if !rect.contains_rect(r) || labels.iter().any(|o| o.intersects(r)) {
                continue;
            }
            labels.push(r);
            painter.galley(r.min, galley, col);
        }
    }
}

fn compass(painter: &egui::Painter, p: &Palette, view: &View, rect: Rect) {
    let o = rect.left_bottom() + vec2(40.0, -40.0);
    let (ra, dec) = view.to_sky(
        (o.x - rect.center().x) as f64,
        (o.y - rect.center().y) as f64,
    );
    for (pa, name) in [(0.0, tr!("N")), (90.0, tr!("O"))] {
        let (x, y) = view.pa_to_screen(ra, dec, pa);
        let d = vec2(x as f32, y as f32);
        painter.arrow(o, d * 26.0, Stroke::new(1.4, p.muted));
        painter.text(
            o + d * 35.0,
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.0),
            p.muted,
        );
    }
}

fn scale_bar(painter: &egui::Painter, p: &Palette, view: &View, rect: Rect) {
    let target_px = 120.0;
    let deg = target_px / view.px_per_deg;
    const NICE: [f64; 10] = [
        1.0 / 60.0,
        5.0 / 60.0,
        10.0 / 60.0,
        0.25,
        0.5,
        1.0,
        2.0,
        5.0,
        10.0,
        20.0,
    ];
    let d = NICE
        .iter()
        .copied()
        .rev()
        .find(|n| *n <= deg)
        .unwrap_or(1.0 / 60.0);
    let len = (d * view.px_per_deg) as f32;
    let y = rect.bottom() - 22.0;
    let x1 = rect.right() - 16.0;
    let x0 = x1 - len;
    let s = Stroke::new(1.5, p.muted);
    painter.line_segment([pos2(x0, y), pos2(x1, y)], s);
    painter.line_segment([pos2(x0, y - 4.0), pos2(x0, y + 4.0)], s);
    painter.line_segment([pos2(x1, y - 4.0), pos2(x1, y + 4.0)], s);
    let text = if d >= 1.0 {
        format!("{d:.0}°")
    } else {
        format!("{:.0}′", d * 60.0)
    };
    painter.text(
        pos2((x0 + x1) / 2.0, y - 6.0),
        Align2::CENTER_BOTTOM,
        text,
        FontId::proportional(11.5),
        p.muted,
    );
}

// ───────────────────────────── bediening ─────────────────────────────

fn controls(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let pa_note =
        tr!("Positiehoek van boven in het beeld, van noord via oost (zoals de solver hem meet).");
    let solve_first =
        tr!("Los een opname op (Apparatuur) om te zien hoe ver de camera moet draaien.");
    let no_rotator = tr!(
        "Geen rotator: draai de camera met de hand en controleer met een nieuwe opname. Een kader 180° gedraaid is hetzelfde kader."
    );
    let mosaic_note = tr!(
        "Meerdere opnames naast elkaar voor een groot doel, met overlap om ze aan elkaar te zetten."
    );
    let sources = tr!(
        "Sterren: Big Sky (Hipparcos, Tycho). Objecten: OpenNGC; ellipsen met positiehoek alleen voor bekende grote stelsels, anders een cirkel van de gemiddelde maat."
    );
    let pa_larger = tr!("positiehoek groter: op de kaart tegen de klok in");
    let pa_smaller = tr!("positiehoek kleiner: op de kaart met de klok mee");
    // doel
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("DOEL"));
        ui.add(
            egui::TextEdit::singleline(&mut sh.framing.query)
                .hint_text(tr!("Zoek een doel: M31, NGC 7000, Rozetnevel"))
                .desired_width(ui.available_width()),
        );
        let q = sh.framing.query.trim().to_string();
        if !q.is_empty() {
            let mut chosen = None;
            for f in catalog::search(&q, 6) {
                let t = &f.target;
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!(
                                "{}   {}  {}",
                                t.label(),
                                ra_fmt(t.ra_h),
                                fmt_dec(t.dec_d)
                            ))
                            .size(12.0),
                        )
                        .frame(false)
                        .truncate(),
                    )
                    .clicked()
                {
                    chosen = Some(t.clone());
                }
            }
            if let Some(t) = chosen {
                sh.framing.query.clear();
                sh.framing_set_target(t.name.clone(), &t.kind, t.ra_h, t.dec_d);
                let v = sh.settings.section_mut("kadreren");
                if !v.is_object() {
                    *v = json!({});
                }
                v["doel"] = json!(t.name);
                let _ = sh.settings.save();
            }
        }
        let f = &sh.framing.frame;
        let items = [
            Pair::new(
                tr!("Midden (J2000)"),
                format!("{}  {}", ra_fmt(f.ra_deg / 15.0), fmt_dec(f.dec_deg)),
            ),
            Pair::new(tr!("Camerahoek"), format!("{:.1}°", f.rotation_deg)),
        ];
        pairs_grid(ui, p, "kader-doel", &items);
        ui.horizontal_wrapped(|ui| {
            if normal(ui, p, tr!("Kaart passend")).clicked() {
                sh.framing_fit();
            }
            let has_last = sh.devices.solve.last.is_some();
            if btn(
                ui,
                p,
                BtnKind::Normal,
                has_last,
                tr!("Neem over van laatste opname"),
            )
            .on_hover_text(tr!(
                "Midden, draaiing en veld van de laatst opgeloste opname"
            ))
            .on_disabled_hover_text(tr!(
                "Nog geen opgeloste opname (Apparatuur › Plate solving)"
            ))
            .clicked()
            {
                sh.framing_from_last();
            }
        });
    });
    ui.add_space(10.0);
    // kader en camerahoek
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("CAMERAHOEK"));
        let eq = sh.settings.equipment();
        let f = &mut sh.framing.frame;
        ui.label(
            RichText::new(format!(
                "{} · {:.0} mm · {:.2}° × {:.2}°",
                if eq.camera.trim().is_empty() {
                    tr!("Camera")
                } else {
                    eq.camera.as_str()
                },
                sh.settings.optics().focal_length_mm,
                f.fov_deg.0,
                f.fov_deg.1
            ))
            .size(12.0)
            .color(p.muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr!("Hoek")).color(p.muted));
            ui.add(
                egui::DragValue::new(&mut f.rotation_deg)
                    .range(0.0..=359.9)
                    .speed(0.5)
                    .suffix("°")
                    .max_decimals(1),
            );
            for (txt, d) in [("−90°", -90.0), ("+90°", 90.0), ("0°", f64::NAN)] {
                if crate::widgets::compact(ui, txt).clicked() {
                    f.rotation_deg = if d.is_nan() {
                        0.0
                    } else {
                        (f.rotation_deg + d).rem_euclid(360.0)
                    };
                }
            }
        });
        ui.label(RichText::new(pa_note).size(11.0).color(p.faint));
        let want = f.rotation_deg;
        if let Some(r) = &sh.devices.solve.last {
            let now = r.solution.rotation_deg;
            let adv = rotation_advice(want, now);
            ui.add_space(4.0);
            let (text, col) = if adv.abs() < 1.0 {
                (
                    tr!(
                        "Laatste opname {a}°: de camera staat goed.",
                        a = format!("{now:.1}")
                    ),
                    p.good_text,
                )
            } else {
                (
                    tr!(
                        "Laatste opname {a}°: draai de camera {b}° ({c}).",
                        a = format!("{now:.1}"),
                        b = format!("{:.1}", adv.abs()),
                        c = if adv > 0.0 { pa_larger } else { pa_smaller }
                    ),
                    p.warning,
                )
            };
            if col == p.warning {
                notice(ui, p, NoticeKind::Warning, &text, None);
            } else {
                ui.add(egui::Label::new(RichText::new(text).size(12.5).color(col)).wrap());
            }
            ui.label(RichText::new(no_rotator).size(11.0).color(p.faint));
        } else {
            ui.label(RichText::new(solve_first).size(11.5).color(p.muted));
        }
    });
    ui.add_space(10.0);
    // mozaïek
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let fs = &mut sh.framing;
        ui.horizontal(|ui| {
            section(ui, p, tr!("MOZAÏEK"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                check(ui, p, &mut fs.mosaic, tr!("aan"));
            });
        });
        if fs.mosaic {
            if fs.frame.cols * fs.frame.rows <= 1 {
                fs.frame.cols = 2;
                fs.frame.rows = 2;
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut fs.frame.cols)
                        .range(1..=8)
                        .suffix(tr!(" kolommen")),
                );
                ui.label("×");
                ui.add(
                    egui::DragValue::new(&mut fs.frame.rows)
                        .range(1..=8)
                        .suffix(tr!(" rijen")),
                );
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new(tr!("Overlap")).color(p.muted));
                let mut pct = fs.frame.overlap * 100.0;
                if ui
                    .add(
                        egui::DragValue::new(&mut pct)
                            .range(0.0..=60.0)
                            .speed(0.5)
                            .suffix(" %"),
                    )
                    .changed()
                {
                    fs.frame.overlap = pct / 100.0;
                }
            });
            let (w, h) = fs.frame.total_size();
            ui.label(
                RichText::new(tr!(
                    "Samen {a}° × {b}°",
                    a = format!("{w:.2}"),
                    b = format!("{h:.2}")
                ))
                .size(12.0)
                .color(p.muted),
            );
            let centres = fs.frame.panel_centres();
            fs.selected = fs.selected.min(centres.len().saturating_sub(1));
            egui::Grid::new("mozaiek-panelen")
                .num_columns(3)
                .spacing([10.0, 2.0])
                .striped(true)
                .show(ui, |ui| {
                    for (i, c) in centres.iter().enumerate() {
                        let sel = i == fs.selected;
                        if ui
                            .selectable_label(
                                sel,
                                RichText::new(format!("{}", i + 1))
                                    .family(egui::FontFamily::Monospace),
                            )
                            .clicked()
                        {
                            fs.selected = i;
                        }
                        ui.label(
                            RichText::new(ra_fmt(c.0 / 15.0))
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(p.ink),
                        );
                        ui.label(
                            RichText::new(fmt_dec(c.1))
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(p.ink),
                        );
                        ui.end_row();
                    }
                });
        } else {
            ui.label(RichText::new(mosaic_note).size(11.5).color(p.faint));
        }
    });
    ui.add_space(10.0);
    // weergave en acties
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("WEERGAVE"));
        let fs = &mut sh.framing;
        let mut changed = false;
        egui::Grid::new("kadreren-weergave")
            .num_columns(2)
            .spacing([18.0, 4.0])
            .show(ui, |ui| {
                changed |= check(ui, p, &mut fs.photo.enabled, tr!("Hemelfoto"))
                    .on_hover_text(tr!(
                        "Echte opname van de hemel (DSS2 in kleur) onder de kaart"
                    ))
                    .changed();
                check(ui, p, &mut fs.show_names, tr!("Namen"));
                ui.end_row();
                changed |= check(ui, p, &mut fs.show_stars, tr!("Sterpunten"))
                    .on_hover_text(tr!("Sterren uit de catalogus als punten, naar helderheid"))
                    .changed();
                check(ui, p, &mut fs.show_grid, tr!("RA/Dec-net"));
                ui.end_row();
                check(ui, p, &mut fs.show_dso, tr!("Objecten"));
                check(ui, p, &mut fs.show_last, tr!("Laatste opname"));
                ui.end_row();
            });
        if fs.photo.enabled {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr!("Helderheid foto"))
                        .size(12.0)
                        .color(p.muted),
                );
                changed |= ui
                    .add(egui::Slider::new(&mut fs.photo.dim, 0.2..=1.0).show_value(false))
                    .changed();
            });
        }
        if changed {
            if !fs.photo.enabled {
                fs.photo.reset();
            }
            let (on, stars, dim) = (fs.photo.enabled, fs.show_stars, fs.photo.dim);
            let k = sh.settings.section_mut("kadreren");
            k["hemelfoto"] = json!(on);
            k["sterren"] = json!(stars);
            k["hemelfoto_helderheid"] = json!((dim * 100.0).round() / 100.0);
            let _ = sh.settings.save();
        }
        let fs = &mut sh.framing;
        if fs.cat_error.is_some() && fs.show_stars {
            // geen lang pad in oranje meer: een melding met de weg naar de download
            ui.add_space(4.0);
            // de kolom is smal: de actie onder de melding in plaats van ernaast
            notice(
                ui,
                p,
                NoticeKind::Warning,
                tr!("Sterrencatalogus niet gevonden: de kaart toont alleen deep-sky-objecten."),
                None,
            );
            let path = nachtwacht_solve::download::active_path();
            path_label(ui, p, &path.to_string_lossy(), 40);
            let go = normal(ui, p, tr!("Naar Plate solving om te downloaden")).clicked();
            if go {
                sh.goto = Some(crate::Page::Devices);
                sh.framing.cat_error = None;
            }
        }
        ui.add_space(6.0);
        section(ui, p, tr!("ACTIES"));
        let fs = &sh.framing;
        let target = if fs.mosaic {
            let c = fs.frame.panel_centres();
            c.get(fs.selected)
                .copied()
                .unwrap_or((fs.frame.ra_deg, fs.frame.dec_deg))
        } else {
            (fs.frame.ra_deg, fs.frame.dec_deg)
        };
        let ready =
            sh.devices.connected(DeviceKind::Mount) && sh.devices.connected(DeviceKind::Camera);
        let label = if fs.mosaic {
            tr!("Richt op paneel {n} en centreer", n = fs.selected + 1)
        } else {
            tr!("Richt hierheen en centreer").to_string()
        };
        let on = ready && !sh.devices.solve.busy();
        let r = ui
            .add_enabled(
                on,
                button_of(ui, p, BtnKind::Primary, on, &label)
                    .min_size(vec2(ui.available_width(), 0.0)),
            )
            .on_disabled_hover_text(tr!("Verbind montering en camera op het tabblad Apparatuur"));
        if r.clicked() {
            let name = if fs.mosaic {
                format!("{} {}", fs.name, fs.selected + 1)
            } else {
                fs.name.clone()
            };
            sh.devices
                .mount
                .set_target(name.clone(), target.0 / 15.0, target.1);
            sh.devices.mount.confirm = Some(crate::devices::confirm_centre(
                name,
                target.0 / 15.0,
                target.1,
            ));
            sh.goto = Some(crate::Page::Devices);
        }
        let fs = &mut sh.framing;
        match fs.save_name.take() {
            None => {
                if ui
                    .add(
                        egui::Button::new(tr!("Bewaar als doel…"))
                            .min_size(vec2(ui.available_width(), 28.0)),
                    )
                    .clicked()
                {
                    fs.save_name = Some(if fs.name.is_empty() {
                        tr!("Mijn kader").to_string()
                    } else {
                        tr!("{n} kader", n = fs.name)
                    });
                }
            }
            Some(mut n) => {
                let mut keep = true;
                let mut save = false;
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut n).desired_width(170.0));
                    if primary(ui, p, tr!("Bewaar")).clicked() {
                        save = true;
                    }
                    if crate::widgets::compact(ui, tr!("Annuleren")).clicked() {
                        keep = false;
                    }
                });
                if save {
                    sh.framing_save(&n);
                } else if keep {
                    sh.framing.save_name = Some(n);
                }
            }
        }
        if let Some((m, err)) = &sh.framing.message {
            ui.add(
                egui::Label::new(RichText::new(m).size(12.0).color(if *err {
                    p.warning
                } else {
                    p.good_text
                }))
                .wrap(),
            );
        }
        ui.label(RichText::new(sources).size(10.5).color(p.faint));
    });
    ui.add_space(10.0);
    photo_card(ui, p, sh);
}

/// Kaartje HEMELFOTO: online aan/uit, het doel vooraf bewaren voor buiten, de cache.
fn photo_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("HEMELFOTO"));
        ui.add(
            egui::Label::new(
                RichText::new(tr!(
                    "DSS2 in kleur, de fotografische atlas van de hele hemel (Palomar en UK Schmidt). Zoom in voor meer detail; tot ongeveer 1″ per pixel."
                ))
                .size(11.5)
                .color(p.muted),
            )
            .wrap(),
        );
        let fs = &mut sh.framing;
        if check(ui, p, &mut fs.photo.online, tr!("Ontbrekende stukken van internet halen"))
            .on_hover_text(tr!(
                "Uit: alleen wat al op deze computer staat (handig zonder wifi buiten)"
            ))
            .changed()
        {
            let on = fs.photo.online;
            fs.photo.reset();
            sh.settings.section_mut("kadreren")["hemelfoto_online"] = json!(on);
            let _ = sh.settings.save();
        }
        let fs = &mut sh.framing;
        // vooraf bewaren: het kader met marge, diep genoeg om 4× verder in te zoomen
        let (w, h) = fs.frame.total_size();
        let radius = (w.hypot(h) * 0.9).max(0.3);
        let deg_per_px = w.max(h * 1.4).max(0.05) / 560.0 / 4.0;
        let (ra, dec) = (fs.frame.ra_deg, fs.frame.dec_deg);
        ui.add_space(4.0);
        if let Some((d, t)) = fs.photo.prefetch_progress {
            ui.horizontal(|ui| {
                ui.add(
                    egui::ProgressBar::new(d as f32 / t.max(1) as f32)
                        .desired_width(ui.available_width() - 90.0)
                        .text(format!("{d} / {t}")),
                );
                if crate::widgets::compact(ui, tr!("Stoppen")).clicked() {
                    fs.photo.stop_prefetch();
                }
            });
        } else {
            let name = if fs.name.is_empty() {
                tr!("dit kader").to_string()
            } else {
                fs.name.clone()
            };
            let r = ui
                .add(
                    egui::Button::new(tr!("Bewaar {n} voor buiten (offline)", n = name))
                        .min_size(vec2(ui.available_width(), 28.0)),
                )
                .on_hover_text(tr!(
                    "Haalt alle tegels rond het kader op, tot 4× verder ingezoomd, zodat de kaart zonder internet werkt"
                ));
            if r.hovered() && fs.photo.prefetch_msg.is_none() {
                let (n, mb) = fs.photo.prefetch_estimate(ra, dec, radius, deg_per_px);
                fs.photo.prefetch_msg = Some((
                    if n == 0 {
                        tr!("Alles voor dit doel staat al op schijf.").to_string()
                    } else {
                        tr!("Nog {n} tegels, ongeveer {mb} MB.", n = n, mb = mb.max(1))
                    },
                    false,
                ));
            }
            if r.clicked() {
                fs.photo.prefetch(&ctx, ra, dec, radius, deg_per_px);
            }
        }
        if let Some((m, err)) = &fs.photo.prefetch_msg {
            ui.add(
                egui::Label::new(RichText::new(m).size(11.5).color(if *err {
                    p.warning
                } else {
                    p.muted
                }))
                .wrap(),
            );
        }
        sky_section(ui, p, &ctx, sh);
        let fs = &mut sh.framing;
        ui.horizontal(|ui| {
            let size = match fs.photo.disk {
                Some(b) => format!("{:.1} MB", b as f64 / 1_048_576.0),
                None => "…".into(),
            };
            ui.label(
                RichText::new(tr!("Bewaard: {s}", s = size))
                    .size(11.5)
                    .color(p.faint),
            )
            .on_hover_text(fs.photo.cache_dir().to_string_lossy());
            if !fs.photo.prefetching() && crate::widgets::compact(ui, tr!("Wissen")).clicked() {
                let _ = fs.photo.clear_cache();
                fs.photo.prefetch_msg = None;
            }
        });
        ui.label(
            RichText::new(tr!(
                "Bron: Digitized Sky Survey, STScI/NASA; HiPS van CDS Straatsburg (ODbL)."
            ))
            .size(10.5)
            .color(p.faint),
        );
    });
}

/// Keuze en voortgang voor de hele hemel in één keer.
fn sky_section(ui: &mut Ui, p: &Palette, ctx: &egui::Context, sh: &mut Shared) {
    use nachtwacht_solve::hips;
    ui.add_space(8.0);
    section(ui, p, tr!("HELE HEMEL"));
    let k = &sh.settings.data["kadreren"];
    let mut order = k["hele_hemel_keuze"]
        .as_u64()
        .or(k["hele_hemel"].as_u64())
        .filter(|o| (4..=6).contains(o))
        .unwrap_or(5) as u8;
    let mut visible = k["hele_hemel_zichtbaar"].as_bool().unwrap_or(true);
    let busy = sh.framing.photo.sky_downloading();
    let mut changed = false;
    ui.add_enabled_ui(!busy, |ui| {
        let opts = [
            (4u8, tr!("Overzicht")),
            (5u8, tr!("Standaard")),
            (6u8, tr!("Scherp")),
        ];
        changed |= segmented(ui, p, &mut order, &opts);
        let loc = sh.settings.location();
        changed |= check(
            ui,
            p,
            &mut visible,
            tr!(
                "Alleen wat vanaf {plek} boven de horizon komt",
                plek = loc.name
            ),
        )
        .changed();
    });
    if changed {
        let k = sh.settings.section_mut("kadreren");
        k["hele_hemel_keuze"] = json!(order);
        k["hele_hemel_zichtbaar"] = json!(visible);
        let _ = sh.settings.save();
    }
    let lat = visible.then(|| sh.settings.location().lat);
    let (n, mb) = hips::allsky_estimate(order, lat);
    let arcsec = hips::tile_pixel_deg(order, 512) * 3600.0;
    let size = if mb >= 1000.0 {
        format!("{} GB", dec1(mb / 1024.0))
    } else {
        format!("{:.0} MB", (mb / 50.0).round() * 50.0)
    };
    let what = match order {
        4 => tr!("grof, goed voor grote velden en mozaïeken"),
        5 => tr!("bij de passende kaart net iets zacht"),
        _ => tr!("scherp bij de passende kaart van je camera"),
    };
    ui.add(
        egui::Label::new(
            RichText::new(tr!(
                "{n} tegels, ongeveer {s}; {a}″ per pixel, {w}. Inzoomen voorbij dit niveau haalt de rest per doel van internet.",
                n = n,
                s = size,
                a = format!("{arcsec:.0}"),
                w = what
            ))
            .size(11.5)
            .color(p.muted),
        )
        .wrap(),
    );
    let mut stop = false;
    let ph = &mut sh.framing.photo;
    if busy {
        match ph.sky_progress {
            Some((d, t, _, started)) if t > 0 => {
                let el = started.elapsed().as_secs_f64();
                let eta = if d > 20 && el > 5.0 {
                    let left = (t - d) as f64 * el / d as f64;
                    if left > 5400.0 {
                        tr!("nog ongeveer {u} uur", u = dec1(left / 3600.0))
                    } else {
                        tr!(
                            "nog ongeveer {m} min",
                            m = format!("{:.0}", (left / 60.0).ceil())
                        )
                    }
                } else {
                    tr!("tijd schatten…").to_string()
                };
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(d as f32 / t as f32)
                            .desired_width(ui.available_width() - 90.0)
                            .text(format!("{d} / {t}")),
                    );
                    if crate::widgets::compact(ui, tr!("Stoppen")).clicked() {
                        stop = true;
                    }
                });
                ui.label(RichText::new(eta).size(11.5).color(p.muted));
            }
            _ => {
                ui.horizontal(|ui| {
                    crate::fx::orbit_spinner(ui, p, 16.0);
                    ui.label(
                        RichText::new(tr!("Kijken wat er al op schijf staat…"))
                            .size(11.5)
                            .color(p.muted),
                    );
                });
            }
        }
        ui.label(
            RichText::new(tr!(
                "Loopt op de achtergrond, ook als je naar een ander tabblad gaat. Sluit je de app, dan gaat hij bij de volgende start verder."
            ))
            .size(11.0)
            .color(p.faint),
        );
    } else {
        let r = ui
            .add(
                egui::Button::new(tr!("Download de hele hemel ({s})", s = size))
                    .min_size(vec2(ui.available_width(), 28.0)),
            )
            .on_hover_text(tr!(
                "Wat al op schijf staat, wordt overgeslagen. Stoppen kan altijd; daarna gaat hij verder waar hij was."
            ));
        if r.clicked() {
            sh.framing_sky_start(ctx, order);
        }
    }
    if stop {
        sh.framing.photo.stop_sky();
        // bewust gestopt: niet bij de volgende start vanzelf verder
        sh.settings.section_mut("kadreren")["hele_hemel"] = json!(0);
        let _ = sh.settings.save();
    }
    if let Some((m, err)) = &sh.framing.photo.sky_msg {
        ui.add(
            egui::Label::new(RichText::new(m).size(11.5).color(if *err {
                p.warning
            } else {
                p.good_text
            }))
            .wrap(),
        );
    }
}

/// Getal met één decimaal, met een komma in het Nederlands.
pub fn dec1(v: f64) -> String {
    let t = format!("{v:.1}");
    if nachtwacht_i18n::lang() == nachtwacht_i18n::Lang::Nl {
        t.replace('.', ",")
    } else {
        t
    }
}
