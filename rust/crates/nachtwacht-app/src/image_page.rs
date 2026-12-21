//! Scherm "Beeld": een FITS-bestand bekijken met een schermstretch (STF). De data zelf
//! verandert niet; alleen de weergave. Opslaan als 16-bit PNG past dezelfde stretch toe op
//! het volle beeld.

use crate::theme::{is_red, Palette};
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, pos2, vec2, Align2, ColorImage, FontId, Rect, RichText, Stroke, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::debayer::{self, Bayer};
use nachtwacht_imaging::par;
use nachtwacht_imaging::stars::{self, DetectOptions};
use nachtwacht_imaging::stretch::{auto_stf, linked, mtf, StfLut, StfParams};
use nachtwacht_imaging::{fits, Image};

/// Langste zijde van het schermbeeld.
const PREVIEW: usize = 2400;
/// Staven in het histogram.
const BINS: usize = 160;

/// Geladen beeld, klaar voor de weergave.
pub struct Loaded {
    pub path: String,
    pub full_size: (usize, usize, usize),
    /// Was het een Bayer-mozaïek (dan superpixel voor de weergave)?
    pub bayer: Option<String>,
    /// Verkleind beeld, lineair.
    pub preview: Image,
    /// Factor volle pixels per schermpixel.
    pub scale: f32,
    pub medians: Vec<f32>,
    pub auto: Vec<StfParams>,
    /// Histogram van de helderheid over [0, hist_max], per staaf het aantal.
    pub hist: Vec<u32>,
    pub hist_min: f32,
    pub hist_max: f32,
    pub stars: usize,
    /// In pixels van het volle beeld.
    pub fwhm: f32,
}

pub struct ImageState {
    pub path: String,
    pub busy: bool,
    pub message: Option<(String, bool)>,
    pub loaded: Option<Loaded>,
    pub params: StfParams,
    /// Per kanaal (alleen bij "Auto" met ontkoppelde kanalen).
    pub per_channel: Option<Vec<StfParams>>,
    pub unlinked: bool,
    pub tex: Option<egui::TextureHandle>,
    pub dirty: bool,
    pub red_drawn: bool,
    pub zoom: Zoom,
}

impl Default for ImageState {
    fn default() -> Self {
        Self {
            path: String::new(),
            busy: false,
            message: None,
            loaded: None,
            params: StfParams {
                shadows: 0.0,
                midtones: 0.5,
                highlights: 1.0,
            },
            per_channel: None,
            unlinked: true,
            tex: None,
            dirty: false,
            red_drawn: false,
            zoom: Zoom::default(),
        }
    }
}

/// Verkleinen met gemiddelden over blokken van `f × f`.
pub(crate) fn shrink(img: &Image, f: usize) -> Image {
    if f <= 1 {
        return img.clone();
    }
    let (w, h) = (img.width / f, img.height / f);
    let mut out = Image::new(w, h, img.channels);
    let n = (f * f) as f32;
    for c in 0..img.channels {
        let src = img.plane(c);
        let dst = out.plane_mut(c);
        for y in 0..h {
            for x in 0..w {
                let mut s = 0f32;
                for yy in y * f..(y + 1) * f {
                    s += src[yy * img.width + x * f..yy * img.width + (x + 1) * f]
                        .iter()
                        .sum::<f32>();
                }
                dst[y * w + x] = s / n;
            }
        }
    }
    out
}

pub fn load(path: &str) -> Result<Loaded, String> {
    let (img, hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let full_size = (img.width, img.height, img.channels);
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
    let f = img.width.max(img.height).div_ceil(PREVIEW).max(1);
    let preview = shrink(&img, f);
    scale *= f as f32;
    let medians = (0..preview.channels)
        .map(|c| nachtwacht_imaging::stats::median(preview.plane(c)))
        .collect();
    let auto = (0..preview.channels)
        .map(|c| auto_stf(preview.plane(c), -2.8, 0.25))
        .collect();
    let lum = stars::luminance(&preview);
    // bereik rond de achtergrond: daar zit bijna alle lineaire data
    let (med, mad) = nachtwacht_imaging::stats::median_mad(&lum);
    let sigma = (1.4826 * mad).max(1e-5);
    let hist_min = (med - 10.0 * sigma).max(0.0);
    let hist_max = (med + 30.0 * sigma).min(1.0).max(hist_min + 1e-4);
    let mut hist = vec![0u32; BINS];
    for v in &lum {
        let b = ((v - hist_min) / (hist_max - hist_min) * BINS as f32) as isize;
        if (0..BINS as isize).contains(&b) {
            hist[b as usize] += 1;
        }
    }
    // sterren op volle resolutie in het midden (verkleind zijn ze te klein om te meten)
    let crop = 1024.min(img.width).min(img.height);
    let (x0, y0) = ((img.width - crop) / 2, (img.height - crop) / 2);
    let full_lum = stars::luminance(&img);
    let mid: Vec<f32> = (0..crop * crop)
        .map(|i| full_lum[(y0 + i / crop) * img.width + x0 + i % crop])
        .collect();
    let s = stars::detect(&mid, crop, crop, &DetectOptions::default());
    let star_scale = if bayer.is_some() { 2.0 } else { 1.0 };
    Ok(Loaded {
        path: path.to_string(),
        full_size,
        bayer: bayer.map(|b| b.name()),
        preview,
        scale,
        medians,
        auto,
        hist,
        hist_min,
        hist_max,
        stars: s.len(),
        fwhm: stars::median_fwhm(&s) * star_scale,
    })
}

/// Schermbeeld met de huidige stretch; in de rode modus alleen het rode kanaal (helderheid).
fn render(l: &Loaded, params: &[StfParams], red: bool) -> ColorImage {
    let img = &l.preview;
    let luts: Vec<StfLut> = (0..img.channels)
        .map(|c| StfLut::new(params[c.min(params.len() - 1)]))
        .collect();
    let n = img.plane_len();
    // parallel in vaste blokken; per pixel dezelfde berekening als voorheen
    let mut rgba = vec![0u8; n * 4];
    par::chunks_mut(&mut rgba, par::CHUNK * 4, |i0, part| {
        for (k, px) in part.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = i0 / 4 + k;
            let v: [f32; 3] = if img.channels >= 3 {
                [0, 1, 2].map(|c| luts[c].get(img.plane(c)[i]))
            } else {
                [luts[0].get(img.data[i]); 3]
            };
            let to8 = |x: f32| (x * 255.0 + 0.5) as u8;
            if red {
                let y = (v[0] + v[1] + v[2]) / 3.0;
                px.copy_from_slice(&[to8(y), 0, 0, 255]);
            } else {
                px.copy_from_slice(&[to8(v[0]), to8(v[1]), to8(v[2]), 255]);
            }
        }
    });
    ColorImage::from_rgba_unmultiplied([img.width, img.height], &rgba)
}

/// Volle beeld met deze stretch als 16-bit PNG.
fn export_png(path: &str, params: Vec<StfParams>) -> Result<String, String> {
    let (img, hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let img = match (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc),
        None => img,
    };
    let luts: Vec<StfLut> = (0..img.channels)
        .map(|c| StfLut::new(params[c.min(params.len() - 1)]))
        .collect();
    let n = img.plane_len();
    let mut buf = vec![0u16; n * 3];
    par::chunks_mut(&mut buf, par::CHUNK * 3, |i0, part| {
        for (k, px) in part.as_chunks_mut::<3>().0.iter_mut().enumerate() {
            let i = i0 / 3 + k;
            for (c, o) in px.iter_mut().enumerate() {
                let ch = c.min(img.channels - 1);
                *o = (luts[ch].get(img.plane(ch)[i]) * 65535.0 + 0.5) as u16;
            }
        }
    });
    let out = std::path::Path::new(path).with_extension("stretch.png");
    let ib = image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(
        img.width as u32,
        img.height as u32,
        buf,
    )
    .ok_or(tr!("kan het beeld niet maken"))?;
    ib.save(&out).map_err(|e| e.to_string())?;
    Ok(out.display().to_string())
}

impl Shared {
    pub fn image_open(&mut self, ctx: &egui::Context) {
        let path = self.image.path.trim().to_string();
        if path.is_empty() || self.image.busy {
            return;
        }
        self.image.busy = true;
        self.image.message = Some((tr!("Laden…").into(), false));
        self.spawn(ctx, move || Msg::ImageLoaded(load(&path)));
    }

    pub fn image_loaded(&mut self, res: Result<Loaded, String>) {
        let s = &mut self.image;
        s.busy = false;
        match res {
            Ok(l) => {
                s.message = None;
                s.per_channel = Some(l.auto.clone());
                s.unlinked = true;
                s.params = linked(&l.auto);
                s.loaded = Some(l);
                s.dirty = true;
                s.zoom = Zoom::default();
            }
            Err(e) => s.message = Some((e, true)),
        }
    }

    fn image_export(&mut self, ctx: &egui::Context) {
        let Some(l) = &self.image.loaded else { return };
        let path = l.path.clone();
        let params = self.image.current();
        self.image.busy = true;
        self.image.message = Some((tr!("Opslaan…").into(), false));
        self.spawn(ctx, move || Msg::ImageSaved(export_png(&path, params)));
    }
}

impl ImageState {
    fn current(&self) -> Vec<StfParams> {
        match (&self.per_channel, self.unlinked) {
            (Some(v), true) => v.clone(),
            _ => vec![self.params],
        }
    }
}

/// Histogram (helderheid, lineair) met de stretchcurve en de clippunten.
fn histogram(ui: &mut Ui, p: &Palette, l: &Loaded, params: &StfParams, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let plot = Rect::from_min_max(rect.min + vec2(0.0, 18.0), rect.max - vec2(0.0, 16.0));
    painter.line_segment(
        [plot.left_bottom(), plot.right_bottom()],
        Stroke::new(1.0, p.grid),
    );
    // rode nachtmodus: alles rood, dus verschil in helderheid en vorm (staven tegen lijn)
    let (bar_col, curve_col) = if is_red(p) {
        (egui::Color32::from_rgb(0x7a, 0x1c, 0x1c), p.ink)
    } else {
        (p.series1, p.horizon)
    };
    let maxc = l.hist.iter().copied().max().unwrap_or(1).max(1) as f32;
    let bw = plot.width() / BINS as f32;
    for (i, c) in l.hist.iter().enumerate() {
        if *c == 0 {
            continue;
        }
        // log-schaal: de achtergrondpiek overstemt anders alles
        let hgt = ((*c as f32).ln_1p() / maxc.ln_1p()) * plot.height();
        let x0 = plot.left() + i as f32 * bw;
        painter.rect_filled(
            Rect::from_min_max(
                pos2(x0, plot.bottom() - hgt),
                pos2(x0 + (bw - 1.0).max(1.0), plot.bottom()),
            ),
            egui::CornerRadius::ZERO,
            bar_col,
        );
    }
    let span = l.hist_max - l.hist_min;
    let xof = |v: f32| plot.left() + ((v - l.hist_min) / span).clamp(0.0, 1.0) * plot.width();
    // stretchcurve (uitvoer 0..1 over de hoogte)
    let range = (params.highlights - params.shadows).max(1e-6);
    let pts: Vec<egui::Pos2> = (0..=200)
        .map(|k| {
            let v = l.hist_min + span * k as f32 / 200.0;
            let y = mtf(
                params.midtones,
                ((v - params.shadows) / range).clamp(0.0, 1.0),
            );
            pos2(xof(v), plot.bottom() - y * plot.height())
        })
        .collect();
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, curve_col)));
    // zwartpunt en middentonen; labels in tekstkleuren, binnen het vak en zonder overlap
    let font = FontId::proportional(11.0);
    let label = |x: f32, y: f32, text: &str| {
        let galley = painter.layout_no_wrap(text.to_string(), font.clone(), p.muted);
        let wdt = galley.size().x;
        let left = if x + 3.0 + wdt <= rect.right() {
            x + 3.0
        } else {
            x - 3.0 - wdt
        };
        let r = Rect::from_min_size(pos2(left, y), galley.size());
        painter.galley(r.min, galley, p.muted);
        r
    };
    let c0x = xof(params.shadows);
    painter.line_segment(
        [pos2(c0x, plot.top()), pos2(c0x, plot.bottom())],
        Stroke::new(1.0, p.muted),
    );
    let r0 = label(c0x, rect.top(), "zwartpunt");
    // waar de curve 0,5 haalt
    let mid = params.shadows + params.midtones * range;
    if mid > l.hist_min && mid < l.hist_max {
        let mx = xof(mid);
        painter.line_segment(
            [pos2(mx, plot.top()), pos2(mx, plot.bottom())],
            Stroke::new(1.0, p.faint),
        );
        // tweede regel als de labels elkaar zouden raken
        let probe = Rect::from_min_size(pos2(mx - 80.0, rect.top()), vec2(160.0, 12.0));
        let y = if probe.intersects(r0) {
            rect.top() + 12.0
        } else {
            rect.top()
        };
        label(mx, y, "middentonen");
    }
    painter.text(
        plot.left_bottom() + vec2(0.0, 3.0),
        Align2::LEFT_TOP,
        format!("{:.4}", l.hist_min),
        font.clone(),
        p.muted,
    );
    painter.text(
        plot.right_bottom() + vec2(0.0, 3.0),
        Align2::RIGHT_TOP,
        tr!("{a} (lineair)", a = format!("{:.4}", l.hist_max)),
        font,
        p.muted,
    );
}

/// Legenda onder het histogram: kleur plus naam (tekst in tekstkleur).
fn legend(ui: &mut Ui, p: &Palette) {
    let (bar_col, curve_col) = if is_red(p) {
        (egui::Color32::from_rgb(0x7a, 0x1c, 0x1c), p.ink)
    } else {
        (p.series1, p.horizon)
    };
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(10.0, 12.0), egui::Sense::hover());
        ui.painter().rect_filled(
            Rect::from_center_size(r.center(), vec2(8.0, 10.0)),
            egui::CornerRadius::same(1),
            bar_col,
        );
        ui.label(
            RichText::new(tr!("Histogram (log)"))
                .size(11.0)
                .color(p.muted),
        );
        ui.add_space(10.0);
        let (r, _) = ui.allocate_exact_size(vec2(16.0, 12.0), egui::Sense::hover());
        ui.painter().line_segment(
            [r.left_center(), r.right_center()],
            Stroke::new(2.0, curve_col),
        );
        ui.label(RichText::new(tr!("Stretchcurve")).size(11.0).color(p.muted));
    });
}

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
            egui::vec2(96.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(96.0);
                ui.add(egui::Label::new(RichText::new(label).color(p.ink)));
            },
        );
        let s = egui::Slider::new(v, range)
            .logarithmic(log)
            .max_decimals(5)
            .smallest_positive(1e-5);
        let r = ui.add(s);
        // alleen echte bediening telt (afronden bij het tekenen niet)
        changed = r.changed() && (r.dragged() || r.has_focus() || r.lost_focus() || r.clicked());
    });
    changed
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let dropped = ui.input(|i| i.raw.dropped_files.first().cloned());
    if let Some(f) = dropped {
        if !f.path().as_os_str().is_empty() {
            sh.image.path = f.path().display().to_string();
            crate::files::remember(&mut sh.settings, "beeld", &sh.image.path.clone());
            sh.image_open(&ctx);
        }
    }
    page_header(
        ui,
        p,
        tr!("Beeld"),
        tr!("Bekijk een FITS-bestand met een schermstretch; de data zelf verandert niet"),
    );
    ui.horizontal(|ui| {
        let busy = sh.image.busy;
        if crate::files::file_bar(
            ui,
            &mut sh.settings,
            "beeld",
            &mut sh.image.path,
            busy,
            tr!("Pad naar een .fits-bestand (of sleep het op het venster)"),
            crate::files::FITS,
            460.0,
        ) {
            sh.image_open(&ctx);
        }
        if sh.image.busy && sh.image.loaded.is_some() {
            // opslaan of een ander beeld laden terwijl er al een open is
            crate::fx::orbit_spinner(ui, p, 18.0);
        }
        if let Some((m, false)) = &sh.image.message {
            ui.add(egui::Label::new(RichText::new(m).color(p.muted)).truncate());
        }
    });
    if let Some((m, true)) = sh.image.message.clone() {
        ui.add_space(6.0);
        notice(ui, p, NoticeKind::Error, &m, None);
    }
    ui.add_space(8.0);
    let red = is_red(p);
    if let (Some(l), true) = (
        &sh.image.loaded,
        sh.image.dirty || sh.image.red_drawn != red,
    ) {
        let params = sh.image.current();
        let ci = render(l, &params, red);
        sh.image.tex = Some(ctx.load_texture("beeld", ci, egui::TextureOptions::LINEAR));
        sh.image.dirty = false;
        sh.image.red_drawn = red;
    }
    if sh.image.loaded.is_none() {
        let mut pick = false;
        card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if sh.image.busy {
                // beeld wordt gelezen: laadindicator op de plek van het beeld
                ui.vertical_centered(|ui| {
                    ui.add_space(48.0);
                    crate::fx::orbit_spinner(ui, p, 34.0);
                    ui.add_space(8.0);
                    ui.label(RichText::new(tr!("Beeld laden…")).size(15.0).color(p.ink));
                    let name = std::path::Path::new(sh.image.path.trim())
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    ui.label(RichText::new(name).size(12.5).color(p.muted));
                    ui.add_space(12.0);
                    let w = ui.available_width().min(420.0);
                    for f in [1.0, 0.8, 0.9] {
                        crate::fx::skeleton(ui, p, vec2(w * f, 10.0));
                    }
                    ui.add_space(48.0);
                });
                return;
            }
            pick = empty_state(
                ui,
                p,
                Illustration::Telescope,
                tr!("Nog geen beeld geopend"),
                tr!(
                    "Een gestapeld resultaat (nachtwacht-cli stapel) of een losse sub. \
                     Een Bayer-mozaïek wordt voor de weergave samengevoegd per 2×2."
                ),
                Some(tr!("Beeld openen…")),
            );
        });
        if pick {
            if let Some(f) =
                crate::files::pick_file(&sh.image.path, tr!("Beelden"), crate::files::FITS)
            {
                sh.image.path = f;
                crate::files::remember(&mut sh.settings, "beeld", &sh.image.path.clone());
                sh.image_open(&ctx);
            }
        }
        return;
    }
    let owned = sh.image.loaded.take().unwrap();
    let l = &owned;
    let mut export = false;
    let side = 320.0;
    // beeld + ruimte + zijkolom, met de tussenruimte van de rij (twee keer)
    let avail = ui.available_width() - side - 16.0 - 2.0 * ui.spacing().item_spacing.x - 2.0;
    ui.horizontal_top(|ui| {
        // beeld
        if let Some(tex) = &sh.image.tex {
            let s = tex.resolution_vec2();
            let max_h = remaining_height(ui, 34.0, 420.0);
            let k = (avail / s.x).min(max_h / s.y);
            ui.vertical(|ui| {
                let (rect, resp) = ui.allocate_exact_size(s * k, egui::Sense::click_and_drag());
                sh.image.zoom.handle(ui, &resp, rect, true);
                if sh.image.zoom.level > 1.0 && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                ui.painter_at(rect)
                    .image(tex.id(), rect, sh.image.zoom.uv(), egui::Color32::WHITE);
                ui.label(
                    RichText::new(sh.image.zoom.status())
                        .size(11.5)
                        .color(p.muted),
                );
            });
        }
        ui.add_space(16.0);
        ui.vertical(|ui| {
            // zijkolom vult de rest tot de rechterrand (minstens `side`)
            ui.set_width(ui.available_width().max(side) - 2.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("BEELD"));
                let (w, h, c) = l.full_size;
                let name = std::path::Path::new(&l.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                ui.add(egui::Label::new(RichText::new(name).strong().color(p.ink)).truncate());
                let kind = match (&l.bayer, c) {
                    (Some(b), _) => tr!("mozaïek {b}", b = b),
                    (None, 1) => "mono".into(),
                    (None, n) => tr!("{n} kanalen", n = n),
                };
                ui.label(RichText::new(format!("{w} × {h}, {kind}")).color(p.muted));
                let meds: Vec<String> = l.medians.iter().map(|m| format!("{m:.4}")).collect();
                ui.label(
                    RichText::new(tr!("Achtergrond (mediaan): {a}", a = meds.join(" / ")))
                        .color(p.muted),
                );
                if l.stars > 0 {
                    ui.label(
                        RichText::new(tr!(
                            "FWHM ≈ {a} px ({a2} sterren in het midden)",
                            a = format!("{:.1}", l.fwhm),
                            a2 = l.stars
                        ))
                        .color(p.muted),
                    );
                }
            });
            ui.add_space(10.0);
            card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                section(ui, p, tr!("SCHERMSTRETCH"));
                let params = sh.image.params;
                histogram(ui, p, l, &params, 120.0);
                legend(ui, p);
                ui.spacing_mut().slider_width = (ui.available_width() - 96.0 - 96.0).max(60.0);
                ui.add_space(6.0);
                let st = &mut sh.image;
                let mut changed = false;
                let mut prm = st.params;
                changed |= slider(ui, p, tr!("Zwartpunt"), &mut prm.shadows, 0.0..=0.5, true);
                changed |= slider(
                    ui,
                    p,
                    tr!("Middentonen"),
                    &mut prm.midtones,
                    0.00001..=0.5,
                    true,
                );
                changed |= slider(
                    ui,
                    p,
                    tr!("Witpunt"),
                    &mut prm.highlights,
                    0.05..=1.0,
                    false,
                );
                if changed {
                    prm.highlights = prm.highlights.max(prm.shadows + 1e-4);
                    st.params = prm;
                    // met de hand schuiven = alle kanalen gelijk
                    st.unlinked = false;
                    st.dirty = true;
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if normal(ui, p, tr!("Auto"))
                        .on_hover_text(tr!("Automatische schermstretch"))
                        .clicked()
                    {
                        st.per_channel = Some(l.auto.clone());
                        st.params = linked(&l.auto);
                        st.dirty = true;
                    }
                    if normal(ui, p, tr!("Lineair")).clicked() {
                        st.params = StfParams {
                            shadows: 0.0,
                            midtones: 0.5,
                            highlights: 1.0,
                        };
                        st.unlinked = false;
                        st.dirty = true;
                    }
                    if l.preview.channels > 1
                        && check(ui, p, &mut st.unlinked, tr!("Per kanaal"))
                            .on_hover_text(tr!(
                                "Auto per kleurkanaal: maakt de achtergrond neutraal grijs"
                            ))
                            .changed()
                    {
                        if st.per_channel.is_none() {
                            st.per_channel = Some(l.auto.clone());
                        }
                        st.dirty = true;
                    }
                });
            });
            ui.add_space(10.0);
            let busy = sh.image.busy;
            if btn(
                ui,
                p,
                BtnKind::Normal,
                !busy,
                tr!("Opslaan als PNG (16 bit, met deze stretch)"),
            )
            .on_disabled_hover_text(tr!("Even wachten: er loopt nog iets"))
            .clicked()
            {
                export = true;
            }
            if busy {
                ui.add_space(6.0);
                crate::fx::progress_bar(ui, p, None, tr!("Bezig…"));
            }
        });
    });
    sh.image.loaded = Some(owned);
    if export {
        sh.image_export(&ctx);
    }
}
