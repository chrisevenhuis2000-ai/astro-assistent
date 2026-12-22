//! Scherm "Combineren": masters per filter (mono of smalband) of één dualbandopname met een
//! kleurencamera tot een kleurbeeld, met een live voorbeeld.
//!
//! Waarom een eigen tabblad en niet alleen een stap in Bewerken: Bewerken werkt op één beeld
//! en één historie, combineren begint met meerdere bestanden. Hier staan de bronnen naast
//! elkaar, met een voorbeeld dat bij elke schuif meteen meeloopt (op een verkleinde kopie).
//! Het resultaat gaat daarna als één beeld naar Bewerken. Dezelfde rekenstappen bestaan ook
//! als werkstroomstap (*Kanalen combineren*, *Dualband*, *LRGB*), zodat een werkstroom of
//! script ze kan herhalen.
//!
//! Voorbeeld en volle resolutie gebruiken dezelfde functies; alleen de ruis- en
//! signaalmetingen (balans) zijn op het verkleinde beeld iets anders, dus het volle resultaat
//! kan een fractie afwijken.

use crate::edit::params::{balance_ui, formula_ui, hint, path_row, slider};
use crate::theme::Palette;
use crate::widgets::*;
use crate::{Msg, Shared};
use eframe::egui::{self, ColorImage, RichText, Ui};
use nachtwacht_i18n::tr;
use nachtwacht_imaging::channels::{self, Equalize, LrgbOptions, RgbOptions, Slot, Sources};
use nachtwacht_imaging::debayer::{self, Bayer};
use nachtwacht_imaging::dualband::{self, DualbandOptions};
use nachtwacht_imaging::palette::{self, Balance, Palette as Pal, PaletteOptions};
use nachtwacht_imaging::{fits, session, workflow, Image};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Langste zijde van het voorbeeld (px).
const PREVIEW: usize = 900;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    Rgb,
    Lrgb,
    #[default]
    Palet,
    Dualband,
}

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Rgb, Mode::Lrgb, Mode::Palet, Mode::Dualband];

    pub fn key(self) -> &'static str {
        match self {
            Mode::Rgb => "rgb",
            Mode::Lrgb => "lrgb",
            Mode::Palet => "palet",
            Mode::Dualband => "dualband",
        }
    }

    pub fn from_key(k: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Mode::Rgb => "RGB",
            Mode::Lrgb => "LRGB",
            Mode::Palet => tr!("Smalband (palet)"),
            Mode::Dualband => tr!("Dualband (één kleurenopname)"),
        }
    }

    /// Welke vakken dit soort combinatie toont.
    fn slots(self, stars: bool) -> Vec<Slot> {
        match self {
            Mode::Rgb => vec![Slot::R, Slot::G, Slot::B],
            Mode::Lrgb => vec![Slot::L, Slot::R, Slot::G, Slot::B],
            Mode::Palet if stars => {
                vec![Slot::Ha, Slot::Oiii, Slot::Sii, Slot::R, Slot::G, Slot::B]
            }
            Mode::Palet => vec![Slot::Ha, Slot::Oiii, Slot::Sii],
            Mode::Dualband => vec![],
        }
    }
}

/// Alle instellingen van de combinatie (het voorbeeld loopt opnieuw als ze veranderen).
#[derive(Debug, Clone, PartialEq)]
pub struct Opts {
    pub mode: Mode,
    pub rgb: RgbOptions,
    pub lrgb: LrgbOptions,
    pub pal: PaletteOptions,
    pub db: DualbandOptions,
    pub db_pal: PaletteOptions,
    /// Dualband op volle resolutie uit het mozaïek (superpixel) in plaats van gedebayerd.
    pub db_cfa: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            mode: Mode::Palet,
            rgb: RgbOptions::default(),
            lrgb: LrgbOptions::default(),
            pal: PaletteOptions::with_palette(Pal::Sho),
            db: DualbandOptions::default(),
            db_pal: PaletteOptions::with_palette(Pal::Hoo),
            db_cfa: false,
        }
    }
}

/// Geladen bronnen: vol en verkleind voor het voorbeeld.
pub struct Inputs {
    key: String,
    full: Sources,
    preview: Sources,
    /// Dualband: het bestand zoals gelezen (mozaïek of RGB) met het Bayer-patroon.
    osc: Option<(Image, Option<Bayer>)>,
    /// Dualband: RGB op voorbeeldgrootte.
    osc_preview: Option<Image>,
    notes: Vec<String>,
    size: (usize, usize),
}

pub enum CombineMsg {
    Loaded(u64, Result<Arc<Inputs>, String>),
    Preview(Box<Opts>, Result<Shown, String>),
    Done(Result<(String, bool), String>),
}

pub struct Shown {
    image: ColorImage,
    linear: bool,
    notes: Vec<String>,
}

#[derive(Default)]
pub struct CombineState {
    pub paths: [String; 7],
    pub osc: String,
    pub align: bool,
    pub opts: Opts,
    inputs: Option<Arc<Inputs>>,
    loading: bool,
    load_gen: u64,
    pub want_load: bool,
    preview: Option<egui::TextureHandle>,
    preview_notes: Vec<String>,
    preview_linear: bool,
    preview_for: Option<Opts>,
    preview_busy: bool,
    pub error: Option<String>,
    busy_full: bool,
    message: Option<(String, bool)>,
    /// Waar de bronnen vandaan komen (bv. "NGC 6888, laatste stapel").
    pub origin: Option<String>,
    initialised: bool,
}

impl CombineState {
    fn path(&self, s: Slot) -> &str {
        &self.paths[s.index()]
    }

    fn load_key(&self) -> String {
        if self.opts.mode == Mode::Dualband {
            format!("osc|{}", self.osc.trim())
        } else {
            format!("{}|{}", self.paths.join("|"), self.align)
        }
    }

    /// Vakken vullen uit `(vak, pad)`; de modus volgt uit wat er is.
    pub fn fill(&mut self, found: &[(Slot, String)], origin: Option<String>) {
        if found.is_empty() {
            return;
        }
        self.paths = Default::default();
        for (s, p) in found {
            self.paths[s.index()] = p.clone();
        }
        let has = |s: Slot| !self.paths[s.index()].is_empty();
        self.opts.mode = if has(Slot::Ha) || has(Slot::Oiii) || has(Slot::Sii) {
            let p = if has(Slot::Sii) && has(Slot::Oiii) {
                Pal::Sho
            } else {
                Pal::Hoo
            };
            set_palette(&mut self.opts.pal, p);
            Mode::Palet
        } else if has(Slot::L) && has(Slot::R) && has(Slot::G) && has(Slot::B) {
            Mode::Lrgb
        } else {
            Mode::Rgb
        };
        self.origin = origin;
        self.want_load = true;
    }
}

fn set_palette(o: &mut PaletteOptions, p: Pal) {
    o.palette = p;
    if let Some(m) = p.matrix() {
        o.matrix = m;
    }
}

/// De masters per filter in een map (`*_uitgelijnd.fits`, anders `*_stapel.fits`), op filter
/// uit de header.
pub fn scan_dir(dir: &Path) -> Vec<(Slot, String)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    files.sort();
    for suffix in ["_uitgelijnd.fits", "_stapel.fits"] {
        let mut out: Vec<(Slot, String)> = vec![];
        for f in files
            .iter()
            .filter(|f| f.to_string_lossy().ends_with(suffix))
        {
            let Ok(h) = fits::read_header(f) else {
                continue;
            };
            let slot = h
                .get("FILTER")
                .and_then(|v| channels::normalize_filter(v.trim().trim_matches('\'').trim()))
                .and_then(|n| Slot::from_filter(&n));
            if let Some(s) = slot {
                if !out.iter().any(|x| x.0 == s) {
                    out.push((s, f.display().to_string()));
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    vec![]
}

/// De masters uit een stapeluitkomst (bij voorkeur de uitgelijnde).
pub fn from_outcome(o: &session::Outcome) -> (Vec<(Slot, String)>, bool) {
    let mut all_aligned = true;
    let found = o
        .filters
        .iter()
        .filter_map(|f| {
            let s = f.filter.as_deref().and_then(Slot::from_filter)?;
            let p = match &f.aligned {
                Some(a) => a.clone(),
                None => {
                    all_aligned = false;
                    f.stack.clone()
                }
            };
            Some((s, p.display().to_string()))
        })
        .collect();
    (found, all_aligned)
}

/// Een bron als mono-beeld (een mozaïek wordt eerst gedebayerd).
fn read_mono(path: &str) -> Result<Image, String> {
    let (img, hdr) = fits::read(path).map_err(|e| format!("{path}: {e}"))?;
    let img = match (img.channels == 1)
        .then(|| Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc),
        None => img,
    };
    Ok(channels::to_mono(&img))
}

fn preview_size(w: usize, h: usize) -> (usize, usize) {
    let f = (w.max(h) as f32 / PREVIEW as f32).max(1.0);
    (
        ((w as f32 / f).round() as usize).max(1),
        ((h as f32 / f).round() as usize).max(1),
    )
}

fn load_inputs(
    key: String,
    paths: [String; 7],
    osc: String,
    dual: bool,
    align: bool,
) -> Result<Inputs, String> {
    let mut notes = vec![];
    if dual {
        let p = crate::files::clean(&osc);
        if p.is_empty() {
            return Err(tr!("Kies een kleurenopname (dualband).").into());
        }
        let (img, hdr) = fits::read(&p).map_err(|e| format!("{p}: {e}"))?;
        let bayer = (img.channels == 1)
            .then(|| Bayer::from_header(&hdr))
            .flatten();
        let rgb = match bayer {
            Some(b) => debayer::debayer(
                &img.data,
                img.width,
                img.height,
                b,
                debayer::Method::SuperPixel,
            ),
            None => img.clone(),
        };
        if rgb.channels != 3 {
            return Err(tr!(
                "Dit is geen kleurenopname: een RGB-stapel of een Bayer-mozaïek nodig."
            )
            .into());
        }
        let (w, h) = preview_size(rgb.width, rgb.height);
        let size = (img.width, img.height);
        if bayer.is_some() {
            notes.push(tr!("Bayer-mozaïek: voor het voorbeeld superpixel, voor het resultaat gedebayerd (of uit het mozaïek)").into());
        }
        return Ok(Inputs {
            key,
            full: Sources::default(),
            preview: Sources::default(),
            osc_preview: Some(channels::resize(&rgb, w, h)),
            osc: Some((img, bayer)),
            notes,
            size,
        });
    }
    let mut src = Sources::default();
    for s in Slot::ALL {
        let p = crate::files::clean(&paths[s.index()]);
        if !p.is_empty() {
            src.set(s, read_mono(&p)?);
        }
    }
    if src.present().is_empty() {
        return Err(tr!("Kies minstens één bronbestand.").into());
    }
    if align {
        let (c, reps) = src.align()?;
        for (s, r) in reps {
            if r.reference {
                notes.push(tr!("{a}: referentie", a = s.label()));
            } else {
                notes.push(tr!(
                    "{a}: {b} sterren, rest {c} px, verschuiving {d} px, draaiing {e}°",
                    a = s.label(),
                    b = r.matched,
                    c = format!("{:.2}", r.rms),
                    d = format!("{:.1}", (r.shift.0.powi(2) + r.shift.1.powi(2)).sqrt()),
                    e = format!("{:+.2}", r.rotation)
                ));
            }
        }
        notes.push(tr!(
            "Gemeenschappelijk deel: {w} × {h} px (vanaf {x}, {y})",
            w = c.width,
            h = c.height,
            x = c.x,
            y = c.y
        ));
    } else {
        src.size()
            .map_err(|e| format!("{e} {}", tr!("Zet \"Eerst op elkaar leggen\" aan.")))?;
        let first = src.present()[0];
        for (s, d) in src.misalignment() {
            match d {
                Some(d) if d > 0.5 => notes.push(tr!(
                    "⚠ {a} ligt {b} px naast {c}: zet \"Eerst op elkaar leggen\" aan",
                    a = s.label(),
                    b = format!("{d:.1}"),
                    c = first.label()
                )),
                None => notes.push(tr!(
                    "⚠ {a} is niet met {c} te vergelijken (te weinig gemeenschappelijke sterren)",
                    a = s.label(),
                    c = first.label()
                )),
                _ => {}
            }
        }
    }
    let size = src.size()?;
    let (w, h) = preview_size(size.0, size.1);
    let mut preview = Sources::default();
    for s in src.present() {
        preview.set(s, channels::resize(src.get(s).expect("aanwezig"), w, h));
    }
    Ok(Inputs {
        key,
        full: src,
        preview,
        osc: None,
        osc_preview: None,
        notes,
        size,
    })
}

fn need(src: &Sources, s: Slot) -> Result<&Image, String> {
    src.get(s)
        .ok_or_else(|| tr!("{a} ontbreekt: kies een bestand", a = s.label()).to_string())
}

/// De combinatie zelf: beeld, lineair?, opmerkingen. `osc` = dualband-RGB.
fn compute(
    src: &Sources,
    osc: Option<&Image>,
    o: &Opts,
) -> Result<(Image, bool, Vec<String>), String> {
    let rgb_of = |src: &Sources, opts: &RgbOptions| -> Result<Image, String> {
        Ok(channels::combine_rgb(
            need(src, Slot::R)?,
            need(src, Slot::G)?,
            need(src, Slot::B)?,
            opts,
        )?
        .0)
    };
    match o.mode {
        Mode::Rgb => Ok((rgb_of(src, &o.rgb)?, true, vec![])),
        Mode::Lrgb => {
            let rgb = rgb_of(src, &o.rgb)?;
            let r = channels::lrgb(need(src, Slot::L)?, &rgb, &o.lrgb)?;
            Ok((r.image, false, r.notes))
        }
        Mode::Palet => {
            let rgb = if o.pal.stars.enabled
                && [Slot::R, Slot::G, Slot::B]
                    .iter()
                    .all(|s| src.get(*s).is_some())
            {
                Some(rgb_of(src, &RgbOptions::default())?)
            } else {
                None
            };
            let r = palette::combine(
                src.get(Slot::Ha),
                src.get(Slot::Oiii),
                src.get(Slot::Sii),
                rgb.as_ref(),
                &o.pal,
            )?;
            Ok((r.image, r.linear, r.notes))
        }
        Mode::Dualband => {
            let rgb = osc.ok_or_else(|| tr!("Kies een kleurenopname (dualband).").to_string())?;
            let ex = dualband::extract(rgb, &o.db)?;
            let r = palette::combine(Some(&ex.ha), Some(&ex.oiii), None, None, &o.db_pal)?;
            Ok((r.image, r.linear, r.notes))
        }
    }
}

/// Volle resolutie: als [`compute`], met dualband eventueel uit het mozaïek.
fn compute_full(inp: &Inputs, o: &Opts) -> Result<(Image, bool, Vec<String>), String> {
    if o.mode != Mode::Dualband {
        return compute(&inp.full, None, o);
    }
    let (img, bayer) = inp
        .osc
        .as_ref()
        .ok_or_else(|| tr!("Kies een kleurenopname (dualband).").to_string())?;
    let ex = match bayer {
        Some(b) if o.db_cfa => dualband::extract_cfa(img, *b, &o.db)?,
        Some(b) => {
            let rgb = debayer::debayer(&img.data, img.width, img.height, *b, debayer::Method::Mhc);
            dualband::extract(&rgb, &o.db)?
        }
        None => dualband::extract(img, &o.db)?,
    };
    let r = palette::combine(Some(&ex.ha), Some(&ex.oiii), None, None, &o.db_pal)?;
    Ok((r.image, r.linear, r.notes))
}

/// Korte naam van de combinatie (voor bestandsnaam en FILTER-sleutel).
fn what(o: &Opts) -> String {
    match o.mode {
        Mode::Rgb => "RGB".into(),
        Mode::Lrgb => "LRGB".into(),
        Mode::Palet => o.pal.palette.key().to_uppercase(),
        Mode::Dualband => format!("dualband_{}", o.db_pal.palette.key().to_uppercase()),
    }
}

/// Standaard uitvoerbestand: naast de eerste bron, `<object>_<combinatie>.fits`.
fn default_out(st: &CombineState) -> PathBuf {
    let first = if st.opts.mode == Mode::Dualband {
        st.osc.clone()
    } else {
        st.paths
            .iter()
            .find(|p| !p.trim().is_empty())
            .cloned()
            .unwrap_or_default()
    };
    let p = PathBuf::from(crate::files::clean(&first));
    let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // NGC_6888_Ha_uitgelijnd → NGC_6888
    let object = match stem
        .strip_suffix("_uitgelijnd")
        .or(stem.strip_suffix("_stapel"))
    {
        Some(s) => s
            .rsplit_once('_')
            .map(|x| x.0.to_string())
            .unwrap_or_default(),
        None if st.opts.mode == Mode::Dualband => stem.clone(),
        None => String::new(),
    };
    let name = if object.is_empty() {
        format!("combinatie_{}.fits", what(&st.opts))
    } else {
        format!("{object}_{}.fits", what(&st.opts))
    };
    dir.join(name)
}

/// Resultaat schrijven; het formaat volgt uit de extensie (FITS, TIFF, PNG of JPG).
/// Lineaire beelden worden voor TIFF/PNG/JPG eerst automatisch gestretcht (gekoppeld).
fn write_out(path: &Path, img: &Image, linear: bool, o: &Opts) -> Result<(), String> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if matches!(ext.as_str(), "fits" | "fit" | "fts") {
        let mut h = fits::Header::default();
        h.set("FILTER", what(o));
        h.set(workflow::LINEAR_KEY, if linear { "T" } else { "F" });
        return fits::write(path, img, Some(&h)).map_err(|e| e.to_string());
    }
    let mut out = img.clone();
    if linear {
        nachtwacht_imaging::stretch::auto_stretch(&mut out, true, 0.2);
    }
    match ext.as_str() {
        "tif" | "tiff" => nachtwacht_imaging::night::write_tiff16(&out, path),
        "jpg" | "jpeg" => nachtwacht_imaging::night::write_jpeg(&out, path, 92, None),
        "png" => {
            let rgb = image::RgbImage::from_raw(
                out.width as u32,
                out.height as u32,
                nachtwacht_imaging::display::to_rgb8(&out),
            )
            .ok_or(tr!("kan het beeld niet maken"))?;
            rgb.save(path).map_err(|e| e.to_string())
        }
        e => Err(tr!(
            "onbekend formaat .{a}: kies fits, tif, png of jpg",
            a = e
        )),
    }
}

impl Shared {
    /// De masters van een stapeluitkomst in de vakken zetten (en onthouden).
    pub fn combine_from_outcome(&mut self, _ctx: &egui::Context, o: &session::Outcome) {
        let (found, aligned) = from_outcome(o);
        remember(&mut self.settings, &found);
        self.combine
            .fill(&found, Some(tr!("laatste stapel").into()));
        self.combine.align = !aligned;
    }

    fn combine_load(&mut self, ctx: &egui::Context) {
        let st = &mut self.combine;
        st.want_load = false;
        st.loading = true;
        st.error = None;
        st.load_gen += 1;
        let (key, paths, osc) = (st.load_key(), st.paths.clone(), st.osc.clone());
        let (dual, align, g) = (st.opts.mode == Mode::Dualband, st.align, st.load_gen);
        self.spawn(ctx, move || {
            Msg::Combine(Box::new(CombineMsg::Loaded(
                g,
                load_inputs(key, paths, osc, dual, align).map(Arc::new),
            )))
        });
    }

    fn combine_preview(&mut self, ctx: &egui::Context) {
        let Some(inp) = self.combine.inputs.clone() else {
            return;
        };
        let o = self.combine.opts.clone();
        self.combine.preview_busy = true;
        self.combine.preview_for = Some(o.clone());
        self.spawn(ctx, move || {
            let res =
                compute(&inp.preview, inp.osc_preview.as_ref(), &o).map(|(img, linear, notes)| {
                    Shown {
                        image: crate::edit::render(&img, linear, crate::edit::Stf::Linked, false),
                        linear,
                        notes,
                    }
                });
            Msg::Combine(Box::new(CombineMsg::Preview(Box::new(o), res)))
        });
    }

    /// Volle resolutie maken en schrijven; `edit` = daarna openen in Bewerken.
    fn combine_full(&mut self, ctx: &egui::Context, out: PathBuf, edit: bool) {
        let Some(inp) = self.combine.inputs.clone() else {
            return;
        };
        let o = self.combine.opts.clone();
        self.combine.busy_full = true;
        self.combine.message = Some((tr!("Volle resolutie: bezig…").into(), false));
        self.spawn(ctx, move || {
            let res = compute_full(&inp, &o).and_then(|(img, linear, _)| {
                write_out(&out, &img, linear, &o)?;
                Ok((out.display().to_string(), edit))
            });
            Msg::Combine(Box::new(CombineMsg::Done(res)))
        });
    }

    pub fn combine_msg(&mut self, ctx: &egui::Context, m: CombineMsg) {
        let st = &mut self.combine;
        match m {
            CombineMsg::Loaded(g, res) => {
                if g != st.load_gen {
                    return;
                }
                st.loading = false;
                st.preview_for = None;
                match res {
                    Ok(i) => st.inputs = Some(i),
                    Err(e) => {
                        st.inputs = None;
                        st.preview = None;
                        st.error = Some(e);
                    }
                }
            }
            CombineMsg::Preview(o, res) => {
                st.preview_busy = false;
                if st.preview_for.as_ref() != Some(&o) {
                    return; // intussen andere instellingen of bronnen
                }
                match res {
                    Ok(s) => {
                        st.preview = Some(ctx.load_texture(
                            "combineren",
                            s.image,
                            egui::TextureOptions::LINEAR,
                        ));
                        st.preview_linear = s.linear;
                        st.preview_notes = s.notes;
                        st.error = None;
                    }
                    Err(e) => {
                        st.preview = None;
                        st.preview_notes.clear();
                        st.error = Some(e);
                    }
                }
            }
            CombineMsg::Done(res) => {
                st.busy_full = false;
                match res {
                    Ok((path, edit)) => {
                        st.message = Some((tr!("Opgeslagen: {p}", p = path), false));
                        if edit {
                            self.edit.path = path.clone();
                            crate::files::remember(&mut self.settings, "bewerken", &path);
                            self.edit_open(ctx);
                            self.goto = Some(crate::Page::Edit);
                        }
                    }
                    Err(e) => st.message = Some((e, true)),
                }
            }
        }
    }
}

/// Masters van de laatste stapel per filter onthouden (voor de volgende start).
pub fn remember(settings: &mut nachtwacht_core::settings::Settings, found: &[(Slot, String)]) {
    if found.is_empty() {
        return;
    }
    let map: serde_json::Map<String, serde_json::Value> = found
        .iter()
        .map(|(s, p)| (s.key().to_string(), serde_json::json!(p)))
        .collect();
    settings.section_mut("combineren")["laatste"] = serde_json::Value::Object(map);
    let _ = settings.save();
}

fn remembered(settings: &nachtwacht_core::settings::Settings) -> Vec<(Slot, String)> {
    let v = &settings.data["combineren"]["laatste"];
    Slot::ALL
        .into_iter()
        .filter_map(|s| {
            let p = v[s.key()].as_str()?;
            Path::new(p).is_file().then(|| (s, p.to_string()))
        })
        .collect()
}

/// Testhaken voor schermafbeeldingen (zie docs/nightgazer/ontwikkelen.md).
pub fn env_hooks(sh: &mut Shared) {
    let st = &mut sh.combine;
    if let Ok(d) = std::env::var("NACHTWACHT_COMBINE_DIR") {
        let found = scan_dir(Path::new(&d));
        st.fill(&found, Some(d));
        st.initialised = true;
    }
    if let Ok(f) = std::env::var("NACHTWACHT_COMBINE_OSC") {
        st.osc = f;
        st.opts.mode = Mode::Dualband;
        st.want_load = true;
        st.initialised = true;
    }
    if let Some(m) = std::env::var("NACHTWACHT_COMBINE_MODE")
        .ok()
        .and_then(|m| Mode::from_key(&m))
    {
        st.opts.mode = m;
        st.want_load = true;
    }
    if let Some(p) = std::env::var("NACHTWACHT_COMBINE_PALETTE")
        .ok()
        .and_then(|p| Pal::from_key(&p))
    {
        set_palette(&mut st.opts.pal, p);
    }
    if std::env::var_os("NACHTWACHT_COMBINE_STARS").is_some() {
        st.opts.pal.stars.enabled = true;
    }
    if let Some(g) = std::env::var("NACHTWACHT_COMBINE_GREEN")
        .ok()
        .and_then(|g| g.parse::<f32>().ok())
    {
        st.opts.pal.hue.green = g.clamp(0.0, 1.0);
    }
}

fn mode_buttons(ui: &mut Ui, p: &Palette, st: &mut CombineState) {
    let options: Vec<(Mode, &str)> = Mode::ALL.into_iter().map(|m| (m, m.label())).collect();
    let mut m = st.opts.mode;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Soort")).size(12.5).color(p.muted));
        segmented(ui, p, &mut m, &options);
    });
    if m != st.opts.mode {
        let dual_change = (m == Mode::Dualband) != (st.opts.mode == Mode::Dualband);
        st.opts.mode = m;
        if dual_change {
            st.want_load = true;
            st.inputs = None;
            st.preview = None;
        }
    }
}

/// Masters per filter uit een gekozen map in de vakken zetten.
fn pick_masters_dir(sh: &mut Shared) {
    let st = &mut sh.combine;
    let start = st
        .paths
        .iter()
        .find(|x| !x.is_empty())
        .cloned()
        .unwrap_or_default();
    if let Some(d) = crate::files::pick_folder(&start) {
        let found = scan_dir(Path::new(&d));
        if found.is_empty() {
            st.error = Some(tr!("Geen masters per filter in deze map.").into());
        } else {
            st.error = None;
            st.fill(&found, Some(d));
        }
    }
}

fn sources_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("BRONNEN"));
        let st = &mut sh.combine;
        if st.opts.mode == Mode::Dualband {
            if path_row(ui, p, tr!("Kleur"), &mut st.osc) {
                st.want_load = true;
            }
            hint(
                ui,
                p,
                tr!("Eén lineaire stapel van een kleurencamera met dualbandfilter (Hα + OIII), gedebayerd of nog als Bayer-mozaïek."),
            );
        } else {
            let shown = st.opts.mode.slots(st.opts.pal.stars.enabled);
            for s in shown {
                if path_row(ui, p, s.label(), &mut st.paths[s.index()]) {
                    st.want_load = true;
                }
            }
            let hidden: Vec<&str> = Slot::ALL
                .into_iter()
                .filter(|s| {
                    !st.opts.mode.slots(st.opts.pal.stars.enabled).contains(s)
                        && !st.path(*s).is_empty()
                })
                .map(|s| s.label())
                .collect();
            if !hidden.is_empty() {
                hint(ui, p, &tr!("Ook geladen: {a}", a = hidden.join(", ")));
            }
            if check(
                ui,
                p,
                &mut st.align,
                RichText::new(tr!("Eerst op elkaar leggen")).color(p.ink),
            )
            .on_hover_text(tr!("Nodig als de masters niet al op één referentie liggen (Stapelen doet dat zelf bij meerdere filters)"))
            .changed()
            {
                st.want_load = true;
            }
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if sh.combine.opts.mode != Mode::Dualband
                && normal(ui, p, tr!("Uit map…"))
                .on_hover_text(tr!("Masters per filter uit een map (…_uitgelijnd.fits of …_stapel.fits, filter uit de header)"))
                .clicked()
            {
                pick_masters_dir(sh);
            }
            if let Some(o) = sh.stack.outcome.clone().filter(|o| !o.filters.is_empty()) {
                if normal(ui, p, tr!("Laatste stapel"))
                    .on_hover_text(tr!("De masters per filter van de laatste keer stapelen"))
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    sh.combine_from_outcome(&ctx, &o);
                }
            }
            let st = &mut sh.combine;
            if btn(ui, p, BtnKind::Normal, !st.loading, tr!("Laden")).clicked() {
                st.want_load = true;
            }
            if st.loading {
                crate::fx::orbit_spinner(ui, p, 18.0);
                ui.label(RichText::new(tr!("Bronnen laden…")).size(12.5).color(p.muted));
            }
        });
        let st = &sh.combine;
        if let Some(o) = &st.origin {
            ui.add_space(4.0);
            ui.label(RichText::new(tr!("Uit: {a}", a = short_path(o, 64))).size(12.0).color(p.muted))
                .on_hover_text(o.as_str());
        }
        if let Some(i) = &st.inputs {
            ui.label(
                RichText::new(tr!(
                    "Geladen: {w} × {h} px",
                    w = i.size.0,
                    h = i.size.1
                ))
                .size(11.5)
                .color(p.muted),
            );
            for n in &i.notes {
                let warn = n.starts_with('⚠');
                ui.label(
                    RichText::new(n)
                        .size(11.5)
                        .color(if warn { p.warning } else { p.muted }),
                );
            }
        }
    });
}

fn palette_controls(
    ui: &mut Ui,
    p: &Palette,
    o: &mut PaletteOptions,
    sources: usize,
    choices: &[Pal],
) {
    let mut pal = o.palette;
    let options: Vec<(Pal, &str)> = choices.iter().map(|c| (*c, c.label())).collect();
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr!("Palet")).color(p.ink));
        segmented(ui, p, &mut pal, &options);
    });
    if pal != o.palette {
        set_palette(o, pal);
    }
    if o.palette == Pal::Eigen {
        formula_ui(ui, p, &mut o.matrix, sources);
    } else {
        let m = o.effective_matrix();
        let names = ["Hα", "OIII", "SII"];
        let line = ["R", "G", "B"]
            .iter()
            .enumerate()
            .map(|(c, out)| {
                let terms: Vec<String> = (0..sources)
                    .filter(|k| m[c][*k].abs() > 1e-6)
                    .map(|k| {
                        if (m[c][k] - 1.0).abs() < 1e-6 {
                            names[k].to_string()
                        } else {
                            format!("{:.2}·{}", m[c][k], names[k])
                        }
                    })
                    .collect();
                format!("{out} = {}", terms.join(" + "))
            })
            .collect::<Vec<_>>()
            .join("   ");
        ui.label(RichText::new(line).size(12.0).color(p.muted));
    }
    balance_ui(ui, p, &mut o.balance);
    hint(
        ui,
        p,
        match o.balance {
            Balance::Uit => tr!("Bronnen zoals ze zijn: een zwakke OIII of SII verdwijnt naast Hα."),
            Balance::Signaal => tr!("Elke bron geschaald op zijn eigen nevelsignaal (95e percentiel boven 3σ, zonder sterren): zwakke OIII/SII worden even zichtbaar als Hα. Blijft lineair."),
            Balance::Stretch => tr!("Elke bron apart automatisch gestretcht en dan gemengd: krachtig, maar het resultaat is niet meer lineair."),
        },
    );
    for (k, n) in ["Hα", "OIII", "SII"].iter().enumerate().take(sources) {
        slider(
            ui,
            p,
            &tr!("Gewicht {a}", a = *n),
            &mut o.weights[k],
            0.0..=4.0,
            false,
        );
    }
}

fn options_card(ui: &mut Ui, p: &Palette, st: &mut CombineState) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("INSTELLINGEN"));
        let o = &mut st.opts;
        match o.mode {
            Mode::Rgb | Mode::Lrgb => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr!("Gelijktrekken")).color(p.ink));
                    let opts: Vec<(Equalize, &str)> =
                        [Equalize::Uit, Equalize::Achtergrond, Equalize::LineaireFit]
                            .into_iter()
                            .map(|e| (e, e.label()))
                            .collect();
                    segmented(ui, p, &mut o.rgb.equalize, &opts);
                });
                if o.rgb.equalize == Equalize::LineaireFit {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr!("Naar kanaal")).color(p.ink));
                        segmented(ui, p, &mut o.rgb.reference, &[(0, "R"), (1, "G"), (2, "B")]);
                    });
                }
                ui.add_space(4.0);
                for (k, n) in ["R", "G", "B"].iter().enumerate() {
                    slider(ui, p, &tr!("Gewicht {a}", a = *n), &mut o.rgb.weights[k], 0.0..=3.0, false);
                }
                if o.mode == Mode::Lrgb {
                    ui.add_space(4.0);
                    slider(ui, p, tr!("Aandeel L"), &mut o.lrgb.lum_weight, 0.0..=1.0, false);
                    slider(ui, p, tr!("Verzadiging"), &mut o.lrgb.saturation, 0.0..=2.5, false);
                    slider(ui, p, tr!("Kleurruis"), &mut o.lrgb.chroma_noise, 0.0..=1.0, false);
                    check(
                        ui,
                        p,
                        &mut o.lrgb.chroma_follows_l,
                        RichText::new(tr!("Kleur volgt de helderheid")).color(p.ink),
                    );
                    hint(
                        ui,
                        p,
                        tr!("LRGB in CIE L*a*b*: helderheid uit L, kleur (a*, b*) uit RGB. Lineaire bronnen worden eerst automatisch gestretcht; het resultaat is niet lineair."),
                    );
                }
            }
            Mode::Palet => {
                palette_controls(ui, p, &mut o.pal, 3, &Pal::ALL);
                ui.add_space(4.0);
                slider(ui, p, tr!("Groen minder"), &mut o.pal.hue.green, 0.0..=1.0, false);
                slider(ui, p, tr!("Groen → goud"), &mut o.pal.hue.gold, 0.0..=1.0, false);
                slider(ui, p, tr!("Magenta minder"), &mut o.pal.hue.magenta, 0.0..=1.0, false);
                hint(
                    ui,
                    p,
                    tr!("Kleurtoon-selectief in CIE LCh: alleen tinten rond groen (≈136°) of magenta (≈328°) worden minder verzadigd of naar goud gedraaid."),
                );
                ui.add_space(4.0);
                check(
                    ui,
                    p,
                    &mut o.pal.stars.enabled,
                    RichText::new(tr!("Natuurlijke sterkleuren")).color(p.ink),
                );
                if o.pal.stars.enabled {
                    slider(ui, p, tr!("Sterren"), &mut o.pal.stars.amount, 0.0..=2.0, false);
                    hint(
                        ui,
                        p,
                        tr!("Sterren gaan uit elke smalbandbron en komen terug met de kleur uit R, G en B (vul die vakken in); zonder RGB worden ze wit. Werkt voor sterren die in RGB niet verzadigd zijn."),
                    );
                }
            }
            Mode::Dualband => {
                check(
                    ui,
                    p,
                    &mut o.db.correct,
                    RichText::new(tr!("Overspraak corrigeren")).color(p.ink),
                );
                if o.db.correct {
                    egui::CollapsingHeader::new(RichText::new(tr!("Respons van de sensor")).color(p.ink))
                        .default_open(false)
                        .show(ui, |ui| {
                            for (c, name) in ["R", "G", "B"].iter().enumerate() {
                                slider(ui, p, &tr!("Hα in {a}", a = *name), &mut o.db.matrix[c][0], 0.0..=1.5, false);
                                slider(ui, p, &tr!("OIII in {a}", a = *name), &mut o.db.matrix[c][1], 0.0..=1.5, false);
                            }
                            if compact(ui, tr!("Standaard")).clicked() {
                                o.db.matrix = dualband::DEFAULT_MATRIX;
                            }
                        });
                    hint(
                        ui,
                        p,
                        tr!("Respons van elk kleurkanaal op Hα en OIII. De standaard is een ruwe benadering voor een gewone kleurensensor, geen fabriekswaarde: pas aan tot een gebied met alleen Hα geen OIII meer toont."),
                    );
                } else {
                    hint(ui, p, tr!("Zonder correctie: Hα = R, OIII = (G + B) / 2."));
                }
                check(
                    ui,
                    p,
                    &mut o.db_cfa,
                    RichText::new(tr!("Resultaat uit het mozaïek (halve resolutie)")).color(p.ink),
                )
                .on_hover_text(tr!("Alleen bij een Bayer-mozaïek: elk 2×2-blok is één pixel, zonder debayer-interpolatie die Hα en OIII mengt"));
                ui.add_space(4.0);
                palette_controls(ui, p, &mut o.db_pal, 2, &[Pal::Hoo, Pal::Eigen]);
                check(
                    ui,
                    p,
                    &mut o.db_pal.stars.enabled,
                    RichText::new(tr!("Sterren wit (apart van de nevel)")).color(p.ink),
                );
            }
        }
    });
}

pub fn show(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    if !sh.combine.initialised {
        sh.combine.initialised = true;
        if sh.combine.paths.iter().all(String::is_empty) {
            let found = remembered(&sh.settings);
            sh.combine.fill(&found, Some(tr!("laatste stapel").into()));
        }
    }
    page_header(
        ui,
        p,
        tr!("Combineren"),
        tr!("Masters per filter of één dualbandopname tot een kleurbeeld: RGB, LRGB en smalbandpaletten"),
    );
    if sh.combine.want_load && !sh.combine.loading {
        sh.combine_load(&ctx);
    }
    // voorbeeld bijwerken als instellingen of bronnen veranderden
    {
        let st = &sh.combine;
        let stale = st.preview_for.as_ref() != Some(&st.opts);
        let key_ok = st.inputs.as_ref().is_some_and(|i| i.key == st.load_key());
        if stale && key_ok && !st.preview_busy && !st.loading {
            sh.combine_preview(&ctx);
        }
    }
    mode_buttons(ui, p, &mut sh.combine);
    ui.add_space(12.0);
    let top = egui::Layout::top_down(egui::Align::Min);
    let mut pick = false;
    // links minstens 460 px: smaller passen de paletten en schuiven niet op hun regel
    let full = ui.available_width();
    let gap = 16.0;
    let left_w = ((full - gap) * 0.5)
        .max(460.0)
        .min(full - gap - 280.0)
        .floor();
    let right_w = (full - gap - left_w).max(0.0);
    ui.horizontal_top(|ui| {
        let spacing = std::mem::take(&mut ui.spacing_mut().item_spacing.x);
        ui.allocate_ui_with_layout(egui::vec2(left_w, 0.0), top, |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(left_w);
            sources_card(ui, p, sh);
            ui.add_space(12.0);
            options_card(ui, p, &mut sh.combine);
        });
        ui.add_space(gap);
        ui.allocate_ui_with_layout(egui::vec2(right_w, 0.0), top, |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            ui.set_width(right_w);
            pick = preview_card(ui, p, sh);
            ui.add_space(12.0);
            result_card(ui, p, sh, &ctx);
        });
    });
    if pick {
        pick_masters_dir(sh);
    }
}

/// Nog niets gekozen: geen bronnen, niets aan het laden.
fn nothing_chosen(st: &CombineState) -> bool {
    st.inputs.is_none()
        && !st.loading
        && st.paths.iter().all(String::is_empty)
        && st.osc.trim().is_empty()
}

/// Het voorbeeld. Geeft `true` als op "Map kiezen…" van de lege toestand geklikt is.
fn preview_card(ui: &mut Ui, p: &Palette, sh: &mut Shared) -> bool {
    let mut pick = false;
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let st = &sh.combine;
        let busy = st.preview_busy || st.loading;
        ui.horizontal(|ui| {
            section(ui, p, tr!("VOORBEELD"));
            if busy && st.preview.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(tr!("bijwerken…")).size(12.0).color(p.muted));
                    crate::fx::orbit_spinner(ui, p, 16.0);
                });
            }
        });
        if let Some(e) = &st.error {
            ui.add_space(4.0);
            notice(ui, p, NoticeKind::Error, e, None);
            ui.add_space(4.0);
        }
        match &st.preview {
            Some(t) => {
                let size = t.resolution_vec2();
                let w = ui.available_width();
                let scale = (w / size.x).min(560.0 / size.y);
                crate::fx::fade_in(ui, egui::Id::unique(("combineren-voorbeeld", t.id())));
                ui.add(
                    egui::Image::new(t)
                        .fit_to_exact_size(size * scale)
                        .corner_radius(4.0),
                );
                ui.add_space(4.0);
                help_text(
                    ui,
                    p,
                    if st.preview_linear {
                        tr!("Lineair resultaat, hier automatisch gestretcht (gekoppeld) om te bekijken.")
                    } else {
                        tr!("Niet-lineair resultaat (gestretcht).")
                    },
                );
                for n in &st.preview_notes {
                    help_text(ui, p, n);
                }
            }
            None if busy => {
                // laden of het eerste voorbeeld berekenen: plaatshouder met laadindicator
                let w = ui.available_width();
                let h = (w * 0.62).min(420.0);
                let (rect, _) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
                crate::fx::shimmer(ui, p, rect);
                let c = rect.center();
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_center_size(c, egui::vec2(260.0, 60.0)))
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                crate::fx::orbit_spinner(&mut child, p, 26.0);
                child.label(
                    RichText::new(if st.loading {
                        tr!("Bronnen laden…")
                    } else {
                        tr!("Voorbeeld berekenen…")
                    })
                    .color(p.muted),
                );
            }
            None if nothing_chosen(st) && st.opts.mode != Mode::Dualband => {
                pick = empty_state(
                    ui,
                    p,
                    Illustration::Galaxy,
                    tr!("Kies de masters per filter"),
                    tr!("Kies een map met masters per filter, of stapel eerst een nacht met meerdere filters: de masters komen hier dan vanzelf."),
                    Some(tr!("Map kiezen…")),
                );
            }
            None if nothing_chosen(st) => {
                empty_state(
                    ui,
                    p,
                    Illustration::Frames,
                    tr!("Kies een dualbandopname"),
                    tr!("Eén lineaire stapel van een kleurencamera met dualbandfilter: vul links het pad in."),
                    None,
                );
            }
            None => {
                help_text(
                    ui,
                    p,
                    tr!("Kies de bronnen links, of stapel eerst een nacht met meerdere filters: de masters per filter komen hier dan vanzelf."),
                );
            }
        }
    });
    pick
}

/// Op volle resolutie maken en bewaren, of openen in Bewerken.
fn result_card(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        section(ui, p, tr!("RESULTAAT"));
        let busy_full = sh.combine.busy_full;
        let ready = sh.combine.inputs.is_some() && !busy_full;
        let why = if busy_full {
            tr!("Bezig met de volle resolutie")
        } else {
            tr!("Kies en laad eerst de bronnen")
        };
        let out = default_out(&sh.combine);
        ui.horizontal(|ui| {
            if btn(ui, p, BtnKind::Primary, ready, tr!("Openen in Bewerken"))
                .on_hover_text(tr!("Op volle resolutie maken, als FITS naast de bronnen bewaren en openen in Bewerken"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                sh.combine_full(ctx, out.clone(), true);
            }
            if btn(ui, p, BtnKind::Normal, ready, tr!("Opslaan als…"))
                .on_disabled_hover_text(why)
                .clicked()
            {
                let mut d = rfd::FileDialog::new()
                    .add_filter("FITS", &["fits"])
                    .add_filter("TIFF (16 bit)", &["tif"])
                    .add_filter("PNG", &["png"])
                    .add_filter("JPG", &["jpg"])
                    .set_file_name(out.file_name().unwrap_or_default().to_string_lossy());
                if let Some(dir) = out.parent().filter(|d| d.is_dir()) {
                    d = d.set_directory(dir);
                }
                if let Some(f) = d.save_file() {
                    sh.combine_full(ctx, f, false);
                }
            }
        });
        if busy_full {
            ui.add_space(8.0);
            crate::fx::progress_bar(ui, p, None, tr!("Op volle resolutie combineren…"));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(tr!("Bewaard als")).size(12.0).color(p.muted));
            path_label(ui, p, &out.display().to_string(), 64);
        });
        if let Some((m, err)) = sh.combine.message.clone() {
            ui.add_space(4.0);
            let kind = if err {
                NoticeKind::Error
            } else {
                NoticeKind::Good
            };
            notice(ui, p, kind, &m, None);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_output_name_uses_object_and_palette() {
        let mut st = CombineState::default();
        st.paths[Slot::Ha.index()] = "/n/nightgazer/NGC_6888_Ha_uitgelijnd.fits".into();
        set_palette(&mut st.opts.pal, Pal::Hoo);
        let p = default_out(&st);
        assert_eq!(p, PathBuf::from("/n/nightgazer/NGC_6888_HOO.fits"));
        st.opts.mode = Mode::Dualband;
        st.osc = "/x/m27.fits".into();
        assert_eq!(default_out(&st), PathBuf::from("/x/m27_dualband_HOO.fits"));
    }

    #[test]
    fn fill_picks_mode_from_filters() {
        let mut st = CombineState::default();
        st.fill(
            &[
                (Slot::Ha, "a".into()),
                (Slot::Oiii, "b".into()),
                (Slot::Sii, "c".into()),
            ],
            None,
        );
        assert_eq!(st.opts.mode, Mode::Palet);
        assert_eq!(st.opts.pal.palette, Pal::Sho);
        st.fill(&[(Slot::Ha, "a".into()), (Slot::Oiii, "b".into())], None);
        assert_eq!(st.opts.pal.palette, Pal::Hoo);
        st.fill(
            &[
                (Slot::L, "l".into()),
                (Slot::R, "r".into()),
                (Slot::G, "g".into()),
                (Slot::B, "b".into()),
            ],
            None,
        );
        assert_eq!(st.opts.mode, Mode::Lrgb);
        assert!(st.want_load);
    }
}
