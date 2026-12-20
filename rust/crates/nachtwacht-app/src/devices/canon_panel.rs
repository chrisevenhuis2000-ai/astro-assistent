//! Instellingen en live view van een Canon EOS die rechtstreeks over USB verbonden is: model,
//! batterij en modusknop, ISO en sluitertijd, bulb, beeldformaat, opslagbestemming,
//! spiegelvergrendeling, klok, transportstand, de voortgang van het ophalen en live view met
//! vergroting.
//!
//! Alles gaat via de [`CanonControl`] die bij het koppelen van de camera bewaard is (hij deelt
//! de sessie met de hub). Elke opdracht, ook het lezen van de toestand, loopt in een
//! werkthread: een camera die even bezig is houdt het scherm nooit op. Na elke wijziging lezen
//! we de toestand terug, zodat je ziet wat de camera nu echt heeft.
//!
//! De keuzes voor de driver (opslagbestemming, beeldformaat, bulb, wachttijden) en hoe een
//! opname bewaard wordt staan in `settings.json` → `apparatuur.canon` ([`CanonPrefs`]).

use super::*;
use crate::theme::is_red;
use eframe::egui::{ColorImage, TextureHandle};
use nachtwacht_devices::canon::props::{
    drive_mode_label, iso_label, iso_value, shutter_label, DRIVE_SINGLE,
};
use nachtwacht_devices::canon::{
    BulbMethod, CanonControl, CanonOptions, CanonState, Destination, FormatPolicy, LiveViewZoom,
    ModeDial, Release,
};
use nachtwacht_devices::capture::SaveFormat;

// ───────────────────────────── Keuzes (settings.json) ─────────────────────────────

/// Wat de gebruiker voor een Canon kiest, zoals bewaard onder `apparatuur.canon`.
#[derive(Debug, Clone, PartialEq)]
pub struct CanonPrefs {
    pub destination: Destination,
    pub format: FormatPolicy,
    pub bulb_method: BulbMethod,
    pub always_bulb: bool,
    /// Wachttijd na het opklappen van de spiegel (s).
    pub mirror_settle_s: f64,
    /// Knoppen van de camera vergrendelen tijdens een belichting.
    pub ui_lock: bool,
    /// Hoe lang na het sluiten op het beeld gewacht wordt, bovenop de belichtingstijd (s).
    pub object_timeout_s: f64,
    /// Hoe een opname met CR2 bewaard wordt.
    pub save: SaveFormat,
}

impl Default for CanonPrefs {
    fn default() -> Self {
        let o = CanonOptions::default();
        Self {
            destination: o.destination,
            format: o.format,
            bulb_method: o.bulb_method,
            always_bulb: o.always_bulb,
            mirror_settle_s: o.mirror_settle.as_secs_f64(),
            ui_lock: o.ui_lock,
            object_timeout_s: o.object_timeout.as_secs_f64(),
            save: SaveFormat::default(),
        }
    }
}

fn dest_key(d: Destination) -> &'static str {
    match d {
        Destination::Computer => "computer",
        Destination::Card => "kaart",
        Destination::Both => "beide",
    }
}

fn format_key(f: FormatPolicy) -> &'static str {
    match f {
        FormatPolicy::Raw => "raw",
        FormatPolicy::RawPlusJpeg => "raw+jpeg",
    }
}

fn bulb_key(b: BulbMethod) -> &'static str {
    match b {
        BulbMethod::Auto => "auto",
        BulbMethod::RemoteRelease => "remoterelease",
        BulbMethod::BulbStartEnd => "bulbstart",
    }
}

impl CanonPrefs {
    /// Uit `apparatuur.canon`; ontbrekende of onbekende waarden worden de standaard.
    pub fn from_json(v: &serde_json::Value) -> Self {
        let d = Self::default();
        let s = |k: &str| v[k].as_str().unwrap_or_default();
        Self {
            destination: match s("bestemming") {
                "kaart" => Destination::Card,
                "beide" => Destination::Both,
                "computer" => Destination::Computer,
                _ => d.destination,
            },
            format: match s("formaat") {
                "raw+jpeg" => FormatPolicy::RawPlusJpeg,
                "raw" => FormatPolicy::Raw,
                _ => d.format,
            },
            bulb_method: match s("bulb") {
                "remoterelease" => BulbMethod::RemoteRelease,
                "bulbstart" => BulbMethod::BulbStartEnd,
                "auto" => BulbMethod::Auto,
                _ => d.bulb_method,
            },
            always_bulb: v["altijd_bulb"].as_bool().unwrap_or(d.always_bulb),
            mirror_settle_s: v["spiegel_wacht_s"]
                .as_f64()
                .unwrap_or(d.mirror_settle_s)
                .clamp(0.0, 30.0),
            ui_lock: v["knoppen_vergrendelen"].as_bool().unwrap_or(d.ui_lock),
            object_timeout_s: v["wachttijd_beeld_s"]
                .as_f64()
                .unwrap_or(d.object_timeout_s)
                .clamp(10.0, 1800.0),
            save: SaveFormat::from_key(s("bewaren")).unwrap_or(d.save),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        json!({
            "bestemming": dest_key(self.destination),
            "formaat": format_key(self.format),
            "bulb": bulb_key(self.bulb_method),
            "altijd_bulb": self.always_bulb,
            "spiegel_wacht_s": self.mirror_settle_s,
            "knoppen_vergrendelen": self.ui_lock,
            "wachttijd_beeld_s": self.object_timeout_s,
            "bewaren": self.save.key(),
        })
    }

    /// Deze keuzes op de opties van de driver (de rest blijft zoals hij was).
    pub fn apply_to(&self, o: &mut CanonOptions) {
        o.destination = self.destination;
        o.format = self.format;
        o.bulb_method = self.bulb_method;
        o.always_bulb = self.always_bulb;
        o.mirror_settle = Duration::from_secs_f64(self.mirror_settle_s.clamp(0.0, 30.0));
        o.ui_lock = self.ui_lock;
        o.object_timeout = Duration::from_secs_f64(self.object_timeout_s.clamp(10.0, 1800.0));
    }

    pub fn options(&self) -> CanonOptions {
        let mut o = CanonOptions::default();
        self.apply_to(&mut o);
        o
    }
}

// ───────────────────────────── Live view: vergroting plaatsen ─────────────────────────────

/// Hoeveel keer een vergroting is.
pub fn zoom_factor(z: LiveViewZoom) -> u32 {
    match z {
        LiveViewZoom::X1 => 1,
        LiveViewZoom::X5 => 5,
        LiveViewZoom::X10 => 10,
    }
}

/// Linkerbovenhoek (sensorpixels) van het vergrote deel na een klik op `uv` (0..1) in het
/// zoekerbeeld. `view` is wat het zoekerbeeld nu toont: de linkerbovenhoek en de vergroting
/// (1 = de hele sensor). Het kader is een `box_factor`-de van de sensor (bij 1× het kader dat 5×
/// straks laat zien) en blijft binnen de sensor; de klik wordt het midden.
pub fn place_zoom(
    sensor: (u32, u32),
    view: ((u32, u32), u32),
    box_factor: u32,
    uv: (f32, f32),
) -> (u32, u32) {
    let (w, h) = (sensor.0.max(1) as f64, sensor.1.max(1) as f64);
    let k = view.1.max(1) as f64;
    let cx = view.0 .0 as f64 + uv.0.clamp(0.0, 1.0) as f64 * w / k;
    let cy = view.0 .1 as f64 + uv.1.clamp(0.0, 1.0) as f64 * h / k;
    let f = box_factor.max(1) as f64;
    let (bw, bh) = (w / f, h / f);
    let x = (cx - bw / 2.0).clamp(0.0, w - bw);
    let y = (cy - bh / 2.0).clamp(0.0, h - bh);
    (x.round() as u32, y.round() as u32)
}

/// Linkerbovenhoek van een kader in het midden van de sensor.
fn centred(sensor: (u32, u32), factor: u32) -> (u32, u32) {
    place_zoom(sensor, ((0, 0), 1), factor, (0.5, 0.5))
}

// ───────────────────────────── Toestand van het paneel ─────────────────────────────

/// De onderdelen met een eigen uitkomst.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Iso = 0,
    Shutter = 1,
    Bulb = 2,
    Format = 3,
    Destination = 4,
    Mirror = 5,
    Clock = 6,
    Drive = 7,
    LiveView = 8,
    Advanced = 9,
}

const ROWS: usize = 10;

/// Bericht van een werkthread.
pub enum CanonMsg {
    /// Toestand gelezen.
    State(Result<Box<CanonState>, String>),
    /// Iets toegepast en daarna de toestand teruggelezen.
    Applied(Row, Result<Box<CanonState>, String>),
    /// Een zoekerbeeld, klaar om te tonen.
    LiveFrame(Result<ColorImage, String>),
    /// Demostand: live view aanzetten.
    DemoLive,
}

#[derive(Default)]
pub struct CanonUi {
    /// Bediening van de gekoppelde Canon (`None` bij een andere driver).
    pub control: Option<CanonControl>,
    /// Keuzes uit de instellingen (blijven bij een andere camera staan).
    pub prefs: CanonPrefs,
    pub state: Option<CanonState>,
    reading: bool,
    /// Gevraagd met *Opnieuw lezen* (of na verbinden), niet het gewone bijhouden.
    manual: bool,
    last_read: Option<Instant>,
    read_error: Option<String>,
    busy: [bool; ROWS],
    result: [Option<(String, bool)>; ROWS],
    was_connected: bool,
    /// Rode modus (voor het zoekerbeeld; gezet door het paneel).
    red: bool,
    // live view
    pub lv_on: bool,
    lv_busy: bool,
    lv_last: Option<Instant>,
    lv_tex: Option<TextureHandle>,
    lv_errors: u32,
    lv_error: Option<String>,
    lv_frames: u64,
    lv_started: Option<Instant>,
    pub lv_zoom: LiveViewZoom,
    /// Linkerbovenhoek van het vergrote deel (sensorpixels), als de gebruiker het koos.
    pub lv_box: Option<(u32, u32)>,
    /// Live view ging uit omdat er een opname begon.
    lv_stopped_for_exposure: bool,
    /// Demostand: live view aanzetten zodra de camera verbonden is.
    demo_live: bool,
}

impl CanonUi {
    /// Nieuwe camera gekoppeld (of geen Canon meer): alles vergeten behalve de keuzes.
    pub fn reset(&mut self, control: Option<CanonControl>) {
        let prefs = std::mem::take(&mut self.prefs);
        let demo_live = self.demo_live;
        *self = CanonUi {
            control,
            prefs,
            demo_live,
            ..Default::default()
        };
    }

    /// Lopende download: (gehad, totaal) in bytes.
    pub fn download(&self) -> Option<(u64, u64)> {
        self.state.as_ref().and_then(|s| s.download)
    }

    fn handle(&mut self, ctx: &egui::Context, m: CanonMsg) {
        match m {
            CanonMsg::State(r) => {
                self.reading = false;
                self.manual = false;
                self.last_read = Some(Instant::now());
                match r {
                    Ok(s) => {
                        self.sync_live(&s);
                        self.state = Some(*s);
                        self.read_error = None;
                    }
                    Err(e) => self.read_error = Some(e),
                }
            }
            CanonMsg::Applied(row, r) => {
                self.busy[row as usize] = false;
                self.result[row as usize] = Some(match r {
                    Ok(s) => {
                        let text = applied_text(row, &s);
                        if row == Row::LiveView {
                            self.lv_on = s.live_view;
                            if s.live_view {
                                self.lv_started = Some(Instant::now());
                                self.lv_frames = 0;
                                self.lv_errors = 0;
                                self.lv_error = None;
                            } else {
                                self.lv_tex = None;
                            }
                        }
                        self.state = Some(*s);
                        (text, false)
                    }
                    Err(e) => (e, true),
                });
            }
            CanonMsg::LiveFrame(r) => {
                self.lv_busy = false;
                self.lv_last = Some(Instant::now());
                match r {
                    Ok(img) if self.lv_on => {
                        self.lv_errors = 0;
                        self.lv_error = None;
                        self.lv_frames += 1;
                        let opts = egui::TextureOptions::LINEAR;
                        match &mut self.lv_tex {
                            Some(t) if t.resolution() == img.resolution() => t.set(img, opts),
                            _ => self.lv_tex = Some(ctx.load_texture("canon-liveview", img, opts)),
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        self.lv_errors += 1;
                        self.lv_error = Some(e);
                        // de camera geeft al een tijdje niets: niet blijven vragen
                        if self.lv_errors >= 5 {
                            self.lv_on = false;
                        }
                    }
                }
            }
            CanonMsg::DemoLive => self.demo_live = true,
        }
    }

    /// Live view volgens de camera (gaat bv. uit als een opname begint).
    fn sync_live(&mut self, s: &CanonState) {
        if self.lv_on && !s.live_view && !self.busy[Row::LiveView as usize] {
            self.lv_on = false;
            self.lv_tex = None;
        }
    }
}

/// "Toegepast" met wat de camera daarna meldt.
fn applied_text(row: Row, s: &CanonState) -> String {
    let now = match row {
        Row::Iso => s.iso_label.clone().unwrap_or_else(|| "?".into()),
        Row::Shutter => s.shutter_label.clone().unwrap_or_else(|| "?".into()),
        Row::Format => s
            .quality
            .as_ref()
            .map(|q| q.label())
            .unwrap_or_else(|| "?".into()),
        Row::Destination => s
            .destination
            .map(|d| d.label())
            .unwrap_or_else(|| "?".into()),
        Row::Mirror => match s.mirror_lockup {
            Some(true) => tr!("spiegelvergrendeling aan").to_string(),
            Some(false) => tr!("spiegelvergrendeling uit").to_string(),
            None => "?".into(),
        },
        Row::Drive => s
            .drive_mode
            .map(drive_mode_label)
            .unwrap_or_else(|| "?".into()),
        Row::Clock => return tr!("Klok van de camera gelijkgezet").to_string(),
        Row::LiveView => {
            return if s.live_view {
                tr!("Live view aan").to_string()
            } else {
                tr!("Live view uit").to_string()
            }
        }
        Row::Bulb | Row::Advanced => {
            return tr!("Opgeslagen en doorgegeven aan de driver").to_string()
        }
    };
    tr!("Toegepast · de camera meldt nu {v}", v = now)
}

fn release_text(r: Release) -> &'static str {
    match r {
        Release::Pair => tr!("RemoteReleaseOn/Off"),
        Release::BulbOps => tr!("BulbStart/BulbEnd"),
        Release::Legacy => tr!("RemoteRelease (zonder bulb)"),
    }
}

fn bulb_name(b: BulbMethod) -> &'static str {
    match b {
        BulbMethod::Auto => tr!("Automatisch"),
        BulbMethod::RemoteRelease => tr!("RemoteReleaseOn/Off"),
        BulbMethod::BulbStartEnd => tr!("BulbStart/BulbEnd"),
    }
}

fn format_name(f: FormatPolicy) -> &'static str {
    match f {
        FormatPolicy::Raw => tr!("RAW"),
        FormatPolicy::RawPlusJpeg => tr!("RAW + JPEG"),
    }
}

fn dest_name(d: Destination) -> &'static str {
    match d {
        Destination::Computer => tr!("Computer"),
        Destination::Card => tr!("Kaart"),
        Destination::Both => tr!("Beide"),
    }
}

/// "12,3 MB" (of "12.3 MB" in het Engels).
pub fn mb(bytes: u64) -> String {
    let s = format!("{:.1}", bytes as f64 / 1_000_000.0);
    if matches!(nachtwacht_i18n::lang(), nachtwacht_i18n::Lang::En) {
        s
    } else {
        s.replace('.', ",")
    }
}

// ───────────────────────────── Werkthreads ─────────────────────────────

/// Een zoekerbeeld (JPEG) naar een beeld voor het scherm; in de rode modus alleen rood.
fn decode_jpeg(bytes: &[u8], red: bool) -> Result<ColorImage, String> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .map_err(|e| tr!("Zoekerbeeld onleesbaar: {e}", e = e))?
        .to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    let mut px = img.into_raw();
    if red {
        for c in px.as_chunks_mut::<4>().0 {
            let v = ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8;
            c[0] = v;
            c[1] = 0;
            c[2] = 0;
        }
    }
    Ok(ColorImage::from_rgba_unmultiplied([w, h], &px))
}

/// Demostand: een zoekerbeeld (JPEG, 960 × 640) met een sterrenveld, zoals een 6D het door
/// een telescoop ongeveer laat zien.
pub fn demo_liveview_jpeg() -> Option<Vec<u8>> {
    let (w, h) = (960usize, 640usize);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    };
    // achtergrond met een zacht verloop en wat ruis
    let mut px = vec![0f32; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let g = 14.0 + 10.0 * (y as f32 / h as f32) + 4.0 * (x as f32 / w as f32);
            let i = (y * w + x) * 3;
            let n = rnd() * 6.0;
            px[i] = g + n + 2.0;
            px[i + 1] = g + n;
            px[i + 2] = g + n + 5.0;
        }
    }
    let mut star = |cx: f32, cy: f32, peak: f32, sigma: f32, tint: [f32; 3]| {
        let r = (sigma * 4.0).ceil() as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let (x, y) = (cx as i32 + dx, cy as i32 + dy);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let d2 = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
                let v = peak * (-d2 / (2.0 * sigma * sigma)).exp();
                let i = (y as usize * w + x as usize) * 3;
                for c in 0..3 {
                    px[i + c] += v * tint[c];
                }
            }
        }
    };
    for _ in 0..420 {
        let (x, y) = (rnd() * w as f32, rnd() * h as f32);
        let m = rnd().powi(4);
        let t = rnd();
        let tint = [0.9 + 0.2 * t, 0.95, 1.1 - 0.2 * t];
        star(x, y, 40.0 + 500.0 * m, 0.9 + 1.6 * m, tint);
    }
    // een paar heldere sterren om op scherp te stellen
    star(346.0, 268.0, 1600.0, 3.2, [1.0, 0.96, 0.9]);
    star(700.0, 150.0, 900.0, 2.4, [0.9, 0.95, 1.1]);
    star(190.0, 520.0, 700.0, 2.2, [1.1, 0.95, 0.85]);
    let rgb: Vec<u8> = px.iter().map(|v| v.clamp(0.0, 255.0) as u8).collect();
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
    image::ImageEncoder::write_image(
        enc,
        &rgb,
        w as u32,
        h as u32,
        image::ExtendedColorType::Rgb8,
    )
    .ok()?;
    Some(out)
}

fn state_of(c: &CanonControl) -> Result<Box<CanonState>, String> {
    Ok(Box::new(c.state()))
}

impl Shared {
    /// Lees de toestand van de camera (werkthread). `fresh`: eerst nieuwe gebeurtenissen
    /// ophalen (bij verbinden en *Opnieuw lezen*).
    pub fn canon_read(&mut self, ctx: &egui::Context, fresh: bool) {
        let Some(c) = self.devices.canon.control.clone() else {
            return;
        };
        if self.devices.canon.reading {
            return;
        }
        self.devices.canon.reading = true;
        self.devices.canon.manual = fresh;
        self.dev_spawn(ctx, move || {
            let r = if fresh {
                c.refresh()
                    .map_err(|e| e.to_string())
                    .and_then(|_| state_of(&c))
            } else {
                state_of(&c)
            };
            DevMsg::Canon(CanonMsg::State(r))
        });
    }

    /// Pas iets toe en lees daarna de toestand terug (werkthread).
    fn canon_apply(
        &mut self,
        ctx: &egui::Context,
        row: Row,
        f: impl FnOnce(&CanonControl) -> nachtwacht_devices::Result<()> + Send + 'static,
    ) {
        let Some(c) = self.devices.canon.control.clone() else {
            return;
        };
        let u = &mut self.devices.canon;
        u.busy[row as usize] = true;
        u.result[row as usize] = None;
        let hub = self.devices.hub.clone();
        let what = row_title(row);
        self.dev_spawn(ctx, move || {
            let r = f(&c)
                .and_then(|_| c.refresh())
                .map_err(|e| e.to_string())
                .and_then(|_| state_of(&c));
            if let (Err(e), Some(h)) = (&r, hub) {
                h.log(
                    Some(DeviceKind::Camera),
                    nachtwacht_devices::manager::EventLevel::Error,
                    tr!("Canon: {what} mislukt: {e}", what = what, e = e),
                );
            }
            DevMsg::Canon(CanonMsg::Applied(row, r))
        });
    }

    /// Keuzes gewijzigd: bewaren en aan de driver doorgeven.
    fn canon_apply_prefs(&mut self, ctx: &egui::Context, row: Row) {
        self.dev_save();
        let prefs = self.devices.canon.prefs.clone();
        self.canon_apply(ctx, row, move |c| {
            let mut o = c.options();
            prefs.apply_to(&mut o);
            c.set_options(o)
        });
    }

    fn canon_live(&mut self, ctx: &egui::Context, on: bool) {
        if on {
            self.devices.canon.lv_stopped_for_exposure = false;
            self.canon_apply(ctx, Row::LiveView, |c| c.live_view_start());
        } else {
            self.devices.canon.lv_on = false;
            self.canon_apply(ctx, Row::LiveView, |c| c.live_view_stop());
        }
    }

    fn canon_zoom(&mut self, ctx: &egui::Context, z: LiveViewZoom, pos: Option<(u32, u32)>) {
        self.devices.canon.lv_zoom = z;
        self.canon_apply(ctx, Row::LiveView, move |c| {
            if let Some((x, y)) = pos {
                c.live_view_zoom_position(x, y)?;
            }
            c.live_view_zoom(z)
        });
    }

    /// Een bericht van een van de werkthreads hierboven.
    pub fn canon_msg(&mut self, ctx: &egui::Context, m: CanonMsg) {
        // het zoekerbeeld ook naar de hulp bij scherpstellen
        if let CanonMsg::LiveFrame(Ok(img)) = &m {
            if self.devices.canon.lv_on {
                self.aid_live_frame(ctx, img);
            }
        }
        self.devices.canon.handle(ctx, m);
    }

    /// Elk beeld: na (opnieuw) verbinden de toestand lezen, daarna geregeld; live view
    /// bijhouden.
    pub fn canon_tick(&mut self, ctx: &egui::Context) {
        let connected = self.devices.connected(DeviceKind::Camera);
        let activity = self
            .devices
            .snap
            .camera
            .as_ref()
            .map(|c| c.state.activity.clone())
            .unwrap_or(Activity::Idle);
        let exposing = self.devices.cam.busy()
            || matches!(activity, Activity::Exposing { .. } | Activity::Downloading);
        let u = &mut self.devices.canon;
        if u.control.is_none() {
            return;
        }
        if connected && !u.was_connected {
            let c = u.control.take();
            u.reset(c);
            u.was_connected = true;
            self.canon_read(ctx, true);
            return;
        }
        if !connected {
            if u.was_connected {
                u.was_connected = false;
                u.lv_on = false;
                u.lv_tex = None;
            }
            return;
        }
        // een opname zet live view in de camera uit
        if u.lv_on && exposing {
            u.lv_on = false;
            u.lv_tex = None;
            u.lv_stopped_for_exposure = true;
        }
        let every = if activity != Activity::Idle || u.download().is_some() {
            250
        } else {
            1000
        };
        let due = elapsed_s(u.last_read) * 1000.0 >= every as f32;
        if due && !u.reading {
            self.canon_read(ctx, false);
        }
        let u = &mut self.devices.canon;
        if u.demo_live && u.state.is_some() && !exposing {
            u.demo_live = false;
            let sensor = (5472, 3648);
            u.lv_box = Some(place_zoom(sensor, ((0, 0), 1), 5, (0.36, 0.42)));
            self.canon_live(ctx, true);
            return;
        }
        let u = &mut self.devices.canon;
        if u.lv_on && !u.lv_busy && elapsed_s(u.lv_last) >= 0.33 && !exposing {
            let Some(c) = u.control.clone() else { return };
            u.lv_busy = true;
            let red = u.red;
            self.dev_spawn(ctx, move || {
                let r = c
                    .live_view_frame()
                    .map_err(|e| e.to_string())
                    .and_then(|jpg| decode_jpeg(&jpg, red));
                DevMsg::Canon(CanonMsg::LiveFrame(r))
            });
        }
        if self.devices.canon.lv_on {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

fn row_title(row: Row) -> &'static str {
    match row {
        Row::Iso => tr!("ISO"),
        Row::Shutter => tr!("Sluitertijd"),
        Row::Bulb => tr!("Bulb"),
        Row::Format => tr!("Beeldformaat"),
        Row::Destination => tr!("Opslaan op"),
        Row::Mirror => tr!("Spiegelvergrendeling"),
        Row::Clock => tr!("Klok van de camera"),
        Row::Drive => tr!("Transportstand"),
        Row::LiveView => tr!("Live view"),
        Row::Advanced => tr!("Geavanceerd"),
    }
}

// ───────────────────────────── Het paneel ─────────────────────────────

/// Kleine regel tekst die netjes afbreekt.
fn note(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text.into()).size(11.5).color(color)).wrap());
}

/// Uitkomst van een onderdeel (bezig, ✓ of ✕).
fn outcome(ui: &mut Ui, p: &Palette, sh: &Shared, row: Row) {
    let u = &sh.devices.canon;
    if u.busy[row as usize] {
        ui.horizontal(|ui| {
            crate::fx::orbit_spinner(ui, p, 18.0);
            ui.label(RichText::new(tr!("Bezig…")).size(11.5).color(p.accent));
        });
    } else if let Some((t, err)) = &u.result[row as usize] {
        let (mark, col) = if *err {
            ("✕", p.critical)
        } else {
            ("✓", p.good_text)
        };
        note(ui, format!("{mark} {t}"), col);
    }
}

/// Een regel "label  bediening" in een blok; alle labels even breed.
fn row_line(ui: &mut Ui, p: &Palette, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = 96.0;
        let h = ui.spacing().interact_size.y;
        ui.allocate_ui_with_layout(
            egui::vec2(w, h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(w);
                ui.label(RichText::new(label).color(p.muted));
            },
        );
        add(ui);
    });
}

/// Een balk met een waarschuwing over de hele breedte.
fn banner(ui: &mut Ui, p: &Palette, title: &str, body: &str) {
    egui::Frame::new()
        .fill(p.warning.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, p.warning.gamma_multiply(0.7)))
        .corner_radius(4)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).strong().color(p.warning));
            ui.add(egui::Label::new(RichText::new(body).size(12.0).color(p.ink)).wrap());
        });
}

/// De voortgang van het ophalen van een beeld (balk en "x van y MB").
pub fn download_bar(ui: &mut Ui, p: &Palette, done: u64, total: u64) {
    let f = if total > 0 {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ui.add(egui::ProgressBar::new(f).desired_height(8.0).fill(p.accent));
    ui.label(
        RichText::new(tr!(
            "Beeld ophalen: {a} van {b} MB ({c}%)",
            a = mb(done),
            b = mb(total),
            c = format!("{:.0}", f * 100.0)
        ))
        .size(12.0)
        .color(p.muted),
    );
}

pub fn panel(ui: &mut Ui, p: &Palette, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    sh.devices.canon.red = is_red(p);
    let st = sh.devices.canon.state.clone();
    let sensor = sh
        .devices
        .snap
        .camera
        .as_ref()
        .and_then(|c| c.caps.as_ref())
        .map(|c| (c.width, c.height))
        .filter(|s| s.0 > 0 && s.1 > 0)
        .unwrap_or((5472, 3648));
    card(p).show(ui, |ui| {
        ui.set_width(ui.available_width());
        // kop
        // smal venster: de statuschips op een eigen regel onder de kop
        let narrow = ui.available_width() < 640.0;
        let chips = |ui: &mut Ui| {
            if let Some(s) = &st {
                if let Some(b) = s.battery_pct {
                    let col = if b <= 25 { p.warning } else { p.good_text };
                    chip(ui, p, &tr!("Batterij {b}%", b = b), col);
                }
                match s.mode_dial {
                    Some(d @ (ModeDial::Manual | ModeDial::Bulb)) => {
                        chip(ui, p, &tr!("Modusknop {m}", m = d.label()), p.good_text);
                    }
                    Some(d) => {
                        chip(ui, p, &tr!("Modusknop {m}", m = d.label()), p.warning);
                    }
                    None => {}
                }
            }
        };
        ui.horizontal(|ui| {
            section(ui, p, tr!("Canon EOS-instellingen"));
            if let Some(s) = &st {
                ui.label(RichText::new(&s.model).size(12.0).strong().color(p.ink));
            }
            if !narrow {
                chips(ui);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let manual = sh.devices.canon.manual;
                if btn(ui, p, BtnKind::Normal, !manual, tr!("Opnieuw lezen"))
                    .on_hover_text(tr!("Lees alle instellingen opnieuw uit de camera"))
                    .clicked()
                {
                    sh.canon_read(&ctx, true);
                }
                if manual {
                    crate::fx::orbit_spinner(ui, p, 18.0);
                }
            });
        });
        if narrow {
            ui.horizontal_wrapped(chips);
        }
        if let Some(e) = sh.devices.canon.read_error.clone() {
            note(ui, tr!("Lezen mislukt: {e}", e = e), p.critical);
        }
        let Some(s) = st else {
            ui.horizontal(|ui| {
                crate::fx::orbit_spinner(ui, p, 18.0);
                ui.label(RichText::new(tr!("Camera uitlezen…")).color(p.muted));
            });
            return;
        };
        ui.add_space(4.0);
        // modusknop
        match s.mode_dial {
            Some(ModeDial::Manual | ModeDial::Bulb) => {}
            Some(d) => banner(
                ui,
                p,
                &tr!("Modusknop staat op {m}", m = d.label()),
                tr!(
                    "Zet de modusknop bovenop de camera op M (handmatig) of B (bulb). In M regelt \
                     de camera belichtingen tot 30 s zelf en wordt alles daarboven bulb; in B is \
                     elke opname bulb. In andere standen weigert Nightgazer te belichten, omdat \
                     de camera dan zelf de belichting kiest."
                ),
            ),
            None => note(
                ui,
                tr!("De camera meldt de stand van de modusknop niet; zet hem op M of B."),
                p.warning,
            ),
        }
        // stand van de camera (alleen lezen)
        let q = s
            .quality
            .as_ref()
            .map(|q| q.label())
            .unwrap_or_else(|| "–".into());
        let mut quality = Pair::new(tr!("Beeldformaat"), q);
        if s.quality.as_ref().is_some_and(|q| !q.has_raw()) {
            quality.color = Some(p.warning);
            quality.hover = Some(tr!("Zonder RAW kan Nightgazer het beeld niet gebruiken").into());
        }
        let shots = match (s.available_shots, s.destination) {
            (_, Some(Destination::Computer)) => tr!("n.v.t. (alleen computer)").to_string(),
            (Some(n), _) => n.to_string(),
            (None, _) => "–".into(),
        };
        let mut dial = Pair::new(
            tr!("Modusknop"),
            s.mode_dial.map(|d| d.label()).unwrap_or_else(|| "–".into()),
        );
        dial.color = Some(match s.mode_dial {
            Some(ModeDial::Manual | ModeDial::Bulb) => p.good_text,
            _ => p.warning,
        });
        let mut batt = Pair::new(
            tr!("Batterij"),
            s.battery_pct
                .map(|b| format!("{b}%"))
                .unwrap_or_else(|| "–".into()),
        );
        if s.battery_pct.is_some_and(|b| b <= 25) {
            batt.color = Some(p.warning);
        }
        let items = [
            dial,
            batt,
            Pair::new(
                tr!("ISO · sluitertijd"),
                format!(
                    "{} · {}",
                    s.iso_label.clone().unwrap_or_else(|| "–".into()),
                    s.shutter_label.clone().unwrap_or_else(|| "–".into())
                ),
            ),
            quality,
            Pair::new(
                tr!("Opslaan op"),
                s.destination
                    .map(|d| d.label())
                    .unwrap_or_else(|| "–".into()),
            ),
            Pair::new(tr!("Opnames op kaart"), shots),
            Pair::new(
                tr!("Lens"),
                s.lens
                    .clone()
                    .unwrap_or_else(|| tr!("geen (telescoop)").to_string()),
            ),
            Pair::new(
                tr!("Bulb via"),
                s.bulb_release
                    .map(release_text)
                    .unwrap_or(tr!("niet beschikbaar")),
            ),
            Pair::new(tr!("Serienummer"), s.serial.clone()),
            Pair::new(tr!("Firmware"), s.firmware.clone()),
        ];
        pairs_grid(ui, p, "canon-stand", &items);
        if let Some(w) = &s.warning {
            note(ui, w.clone(), p.warning);
        }
        if let Some((d, t)) = s.download {
            ui.add_space(4.0);
            download_bar(ui, p, d, t);
        }
        ui.add_space(6.0);
        ui.separator();
        ui.add_space(4.0);
        super::ioptron_panel::columns(
            ui,
            sh,
            |ui, sh| exposure_block(ui, p, sh, &s, &ctx),
            |ui, sh| storage_block(ui, p, sh, &s, &ctx),
        );
        ui.separator();
        ui.add_space(4.0);
        super::ioptron_panel::columns(
            ui,
            sh,
            |ui, sh| mirror_block(ui, p, sh, &s, &ctx),
            |ui, sh| clock_block(ui, p, sh, &s, &ctx),
        );
        ui.separator();
        ui.add_space(4.0);
        live_view(ui, p, sh, &s, sensor, &ctx);
        ui.add_space(6.0);
        egui::CollapsingHeader::new(RichText::new(tr!("Geavanceerd")).color(p.muted))
            .id_salt("canon-geavanceerd")
            .show(ui, |ui| advanced(ui, p, sh, &ctx));
    });
}

fn exposure_block(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &CanonState, ctx: &egui::Context) {
    section(ui, p, tr!("Belichting"));
    let busy = sh.devices.cam.busy();
    // ISO
    let mut iso_pick = None;
    row_line(ui, p, tr!("ISO"), |ui| {
        ui.add_enabled_ui(!busy && !sh.devices.canon.busy[Row::Iso as usize], |ui| {
            egui::ComboBox::from_id_salt("canon-iso")
                .selected_text(s.iso_label.clone().unwrap_or_else(|| "–".into()))
                .width(110.0)
                .height(320.0)
                .show_ui(ui, |ui| {
                    for (i, code) in s.iso_allowed.iter().enumerate() {
                        if ui
                            .add(egui::Button::selectable(
                                s.iso == Some(*code),
                                iso_label(*code),
                            ))
                            .clicked()
                        {
                            iso_pick = Some((i, *code));
                        }
                    }
                });
        });
    });
    if let Some((i, code)) = iso_pick {
        // ook de keuze op de camerakaart, anders zet de volgende opname hem terug
        sh.devices.cam.gain = Some(i as i32);
        sh.dev_save();
        let iso = iso_value(code);
        sh.canon_apply(ctx, Row::Iso, move |c| c.set_iso(iso));
    }
    outcome(ui, p, sh, Row::Iso);
    // sluitertijd
    let mut sh_pick = None;
    row_line(ui, p, tr!("Sluitertijd"), |ui| {
        ui.add_enabled_ui(
            !busy && !sh.devices.canon.busy[Row::Shutter as usize] && !s.shutter_allowed.is_empty(),
            |ui| {
                egui::ComboBox::from_id_salt("canon-sluiter")
                    .selected_text(s.shutter_label.clone().unwrap_or_else(|| "–".into()))
                    .width(110.0)
                    .height(320.0)
                    .show_ui(ui, |ui| {
                        for code in &s.shutter_allowed {
                            if ui
                                .add(egui::Button::selectable(
                                    s.shutter == Some(*code),
                                    shutter_label(*code),
                                ))
                                .clicked()
                            {
                                sh_pick = Some(*code);
                            }
                        }
                    });
            },
        );
    });
    if let Some(code) = sh_pick {
        sh.canon_apply(ctx, Row::Shutter, move |c| c.set_shutter(code));
    }
    outcome(ui, p, sh, Row::Shutter);
    note(
        ui,
        tr!(
            "Bij een opname kiest Nightgazer de sluitertijd zelf uit de belichtingstijd op de \
             camerakaart: tot 30 s met de sluitertijd van de camera, langer als bulb. De keuze \
             hier geldt voor live view en de camera zelf."
        ),
        p.faint,
    );
    ui.add_space(4.0);
    // bulb
    let before = sh.devices.canon.prefs.bulb_method;
    let mut pick = before;
    row_line(ui, p, tr!("Bulb starten"), |ui| {
        egui::ComboBox::from_id_salt("canon-bulb")
            .selected_text(bulb_name(pick))
            .width(170.0)
            .show_ui(ui, |ui| {
                for b in [
                    BulbMethod::Auto,
                    BulbMethod::RemoteRelease,
                    BulbMethod::BulbStartEnd,
                ] {
                    ui.selectable_value(&mut pick, b, bulb_name(b));
                }
            });
    });
    if pick != before {
        sh.devices.canon.prefs.bulb_method = pick;
        sh.canon_apply_prefs(ctx, Row::Bulb);
    }
    outcome(ui, p, sh, Row::Bulb);
    note(
        ui,
        tr!(
            "Automatisch kiest RemoteReleaseOn/Off (half en dan helemaal indrukken, zonder \
             autofocus) als de camera dat kent, anders BulbStart/BulbEnd. Nightgazer houdt de \
             tijd zelf bij en laat de sluiter op tijd los."
        ),
        p.faint,
    );
    ui.add_space(8.0);
}

fn storage_block(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &CanonState, ctx: &egui::Context) {
    section(ui, p, tr!("Opslaan"));
    let busy = sh.devices.cam.busy();
    // beeldformaat
    let before = sh.devices.canon.prefs.format;
    let mut f = before;
    row_line(ui, p, tr!("Beeldformaat"), |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            for x in [FormatPolicy::Raw, FormatPolicy::RawPlusJpeg] {
                ui.selectable_value(&mut f, x, format_name(x));
            }
        });
    });
    if f != before {
        sh.devices.canon.prefs.format = f;
        sh.canon_apply_prefs(ctx, Row::Format);
    }
    outcome(ui, p, sh, Row::Format);
    note(
        ui,
        tr!(
            "RAW is wat de stapelaar gebruikt. Met RAW + JPEG maakt de camera er ook een JPEG \
             bij; Nightgazer haalt die op en gooit hem weg (zo blijft de camera niet wachten)."
        ),
        p.faint,
    );
    ui.add_space(4.0);
    // bestemming
    let before = sh.devices.canon.prefs.destination;
    let mut d = before;
    row_line(ui, p, tr!("Opslaan op"), |ui| {
        ui.add_enabled_ui(!busy, |ui| {
            for x in [Destination::Computer, Destination::Card, Destination::Both] {
                ui.selectable_value(&mut d, x, dest_name(x));
            }
        });
    });
    if d != before {
        sh.devices.canon.prefs.destination = d;
        sh.canon_apply_prefs(ctx, Row::Destination);
    }
    outcome(ui, p, sh, Row::Destination);
    let now = s
        .destination
        .map(|d| d.label())
        .unwrap_or_else(|| "?".into());
    note(
        ui,
        tr!(
            "Computer: het beeld gaat alleen naar deze computer en de kaart blijft leeg (hij \
             kan niet vollopen). Kaart: de camera bewaart het ook op de kaart en Nightgazer haalt \
             het daar op. Beide: alleen als de camera dat aanbiedt. Nu: {d}.",
            d = now
        ),
        p.faint,
    );
    note(
        ui,
        tr!("Hoe Nightgazer de opname op deze computer bewaart (CR2, FITS of beide) kies je op de camerakaart."),
        p.faint,
    );
    ui.add_space(8.0);
}

fn mirror_block(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &CanonState, ctx: &egui::Context) {
    section(ui, p, tr!("Spiegelvergrendeling"));
    let busy = sh.devices.cam.busy();
    match s.mirror_lockup {
        Some(on) => {
            let mut v = on;
            let en = !busy && !sh.devices.canon.busy[Row::Mirror as usize];
            let r = ui.add_enabled_ui(en, |ui| {
                check(ui, p, &mut v, tr!("Spiegel eerst opklappen"))
            });
            if r.inner.changed() {
                sh.canon_apply(ctx, Row::Mirror, move |c| c.set_mirror_lockup(v));
            }
        }
        None => note(
            ui,
            tr!("De camera meldt deze instelling niet over USB; zet hem zo nodig in het menu van de camera."),
            p.warning,
        ),
    }
    outcome(ui, p, sh, Row::Mirror);
    let before = sh.devices.canon.prefs.mirror_settle_s;
    let mut v = before;
    row_line(ui, p, tr!("Wachten"), |ui| {
        ui.add(
            egui::DragValue::new(&mut v)
                .range(0.0..=30.0)
                .speed(0.1)
                .fixed_decimals(1)
                .suffix(" s"),
        )
        .on_hover_text(tr!(
            "Tijd tussen het opklappen van de spiegel en het openen van de sluiter"
        ));
    });
    if (v - before).abs() > 1e-9 {
        sh.devices.canon.prefs.mirror_settle_s = v;
        sh.canon_apply_prefs(ctx, Row::Mirror);
    }
    note(
        ui,
        tr!(
            "Klapt bij elke opname eerst de spiegel op en opent de sluiter pas na de wachttijd, \
             zodat de tik van de spiegel is uitgedempt. Vooral nuttig bij korte belichtingen en \
             een lange brandpuntsafstand. Bij de 6D staat dit ook in het menu (C.Fn)."
        ),
        p.faint,
    );
    ui.add_space(8.0);
}

fn clock_block(ui: &mut Ui, p: &Palette, sh: &mut Shared, s: &CanonState, ctx: &egui::Context) {
    section(ui, p, tr!("Klok en transport"));
    let busy = sh.devices.cam.busy();
    let r = ui
        .add_enabled(
            !busy && !sh.devices.canon.busy[Row::Clock as usize],
            egui::Button::new(tr!("Klok van de camera gelijkzetten")),
        )
        .on_hover_text(tr!(
            "Zet datum en tijd van de camera op die van deze computer"
        ));
    if r.clicked() {
        sh.canon_apply(ctx, Row::Clock, |c| c.set_datetime(chrono::Utc::now()));
    }
    outcome(ui, p, sh, Row::Clock);
    note(
        ui,
        tr!("De tijd van de camera komt in de EXIF van elk CR2; de stapelaar sorteert er de nacht mee."),
        p.faint,
    );
    ui.add_space(6.0);
    let drive = s.drive_mode;
    row_line(ui, p, tr!("Transport"), |ui| {
        let single = drive == Some(DRIVE_SINGLE);
        ui.label(
            RichText::new(drive.map(drive_mode_label).unwrap_or_else(|| "–".into()))
                .family(egui::FontFamily::Monospace)
                .color(if single || drive.is_none() {
                    p.ink
                } else {
                    p.warning
                }),
        );
        if drive.is_some() && !single {
            let en = !busy && !sh.devices.canon.busy[Row::Drive as usize];
            if btn(ui, p, BtnKind::Normal, en, tr!("Enkel beeld"))
                .on_hover_text(tr!("Zet de transportstand op enkel beeld"))
                .clicked()
            {
                sh.canon_apply(ctx, Row::Drive, |c| c.set_drive_mode(DRIVE_SINGLE));
            }
        }
    });
    outcome(ui, p, sh, Row::Drive);
    note(
        ui,
        tr!("Gebruik enkel beeld: met de zelfontspanner begint elke opname later, en continu kan er twee maken."),
        p.faint,
    );
    ui.add_space(8.0);
}

fn live_view(
    ui: &mut Ui,
    p: &Palette,
    sh: &mut Shared,
    s: &CanonState,
    sensor: (u32, u32),
    ctx: &egui::Context,
) {
    let busy = sh.devices.cam.busy();
    let u = &sh.devices.canon;
    let on = u.lv_on;
    let pending = u.busy[Row::LiveView as usize];
    let mut toggle = false;
    let mut zoom_pick = None;
    // Loopt om in een smal venster.
    ui.horizontal_wrapped(|ui| {
        section(ui, p, tr!("Live view"));
        ui.add_space(6.0);
        let label = if on {
            tr!("Live view stoppen")
        } else {
            tr!("Live view starten")
        };
        let kind = if on {
            BtnKind::Normal
        } else {
            BtnKind::Primary
        };
        let r = btn(ui, p, kind, !busy && !pending, label);
        let r = if busy {
            r.on_disabled_hover_text(tr!("Niet tijdens een opname"))
        } else {
            r
        };
        if r.clicked() {
            toggle = true;
        }
        ui.add_space(8.0);
        ui.label(RichText::new(tr!("Vergroting")).color(p.muted));
        ui.add_enabled_ui(on && !pending, |ui| {
            for z in [LiveViewZoom::X1, LiveViewZoom::X5, LiveViewZoom::X10] {
                if ui
                    .selectable_label(u.lv_zoom == z, format!("{}×", zoom_factor(z)))
                    .clicked()
                    && u.lv_zoom != z
                {
                    zoom_pick = Some(z);
                }
            }
        });
        if pending {
            crate::fx::orbit_spinner(ui, p, 18.0);
        }
        if on {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let secs = elapsed_s(u.lv_started).max(0.1);
                let fps = if secs < 1e6 {
                    u.lv_frames as f32 / secs
                } else {
                    0.0
                };
                ui.label(
                    RichText::new(tr!(
                        "{n} beelden · {f} per s",
                        n = u.lv_frames,
                        f = format!("{fps:.1}")
                    ))
                    .size(11.5)
                    .color(p.faint),
                );
            });
        }
    });
    if toggle {
        sh.canon_live(ctx, !on);
    }
    if let Some(z) = zoom_pick {
        // naar 5× of 10×: het gekozen kader (of het midden); terug naar 1×: alleen zoom
        let pos = (z != LiveViewZoom::X1).then(|| {
            sh.devices
                .canon
                .lv_box
                .unwrap_or_else(|| centred(sensor, zoom_factor(z)))
        });
        sh.canon_zoom(ctx, z, pos);
    }
    outcome(ui, p, sh, Row::LiveView);
    let u = &sh.devices.canon;
    if let Some(e) = &u.lv_error {
        note(ui, tr!("Zoekerbeeld: {e}", e = e), p.warning);
    }
    let w = ui.available_width();
    let Some(tex) = u.lv_tex.clone().filter(|_| u.lv_on) else {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 150.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 4.0, p.surface2);
        let text = if u.lv_on {
            tr!("Zoekerbeeld laden…")
        } else if u.lv_stopped_for_exposure {
            tr!("Live view is uitgezet voor de opname. Start hem opnieuw als de opname klaar is.")
        } else if s.live_view {
            tr!("Live view staat aan in de camera.")
        } else {
            tr!("Live view staat uit. Handig om scherp te stellen: start hem, kies 10× en klik op een heldere ster.")
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(12.5),
            p.muted,
        );
        return;
    };
    let size = tex.resolution_vec2();
    let k = (w / size.x).min(420.0 / size.y).max(0.01);
    let (rect, resp) = ui.allocate_exact_size(size * k, egui::Sense::click());
    ui.painter().image(
        tex.id(),
        rect,
        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, p.border),
        egui::StrokeKind::Outside,
    );
    let zoom = u.lv_zoom;
    let f = zoom_factor(zoom);
    // het kader dat 5× straks laat zien
    if zoom == LiveViewZoom::X1 {
        if let Some((x, y)) = u.lv_box {
            let (sw, sh_) = (sensor.0 as f32, sensor.1 as f32);
            let min =
                rect.min + egui::vec2(x as f32 / sw * rect.width(), y as f32 / sh_ * rect.height());
            let r = egui::Rect::from_min_size(min, rect.size() / 5.0);
            ui.painter().rect_stroke(
                r,
                0.0,
                egui::Stroke::new(1.5, p.accent),
                egui::StrokeKind::Middle,
            );
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    let resp = resp.on_hover_text(tr!("Klik om het vergrote deel daar te zetten"));
    let click = resp
        .clicked()
        .then(|| resp.interact_pointer_pos())
        .flatten();
    ui.label(
        RichText::new(if zoom == LiveViewZoom::X1 {
            tr!("Klik in het beeld om het kader voor 5× en 10× te kiezen.").to_string()
        } else {
            tr!(
                "{z}× vergroot · klik om het vergrote deel te verschuiven",
                z = f
            )
        })
        .size(11.0)
        .color(p.faint),
    );
    if let Some(pos) = click {
        let uv = (
            (pos.x - rect.min.x) / rect.width(),
            (pos.y - rect.min.y) / rect.height(),
        );
        let u = &sh.devices.canon;
        let view = if f == 1 {
            ((0, 0), 1)
        } else {
            (u.lv_box.unwrap_or_else(|| centred(sensor, f)), f)
        };
        let target = if f == 1 { 5 } else { f };
        let b = place_zoom(sensor, view, target, uv);
        sh.devices.canon.lv_box = Some(b);
        sh.canon_apply(ctx, Row::LiveView, move |c| {
            c.live_view_zoom_position(b.0, b.1)
        });
    }
}

fn advanced(ui: &mut Ui, p: &Palette, sh: &mut Shared, ctx: &egui::Context) {
    let mut changed = false;
    let u = &mut sh.devices.canon.prefs;
    changed |= check(
        ui,
        p,
        &mut u.always_bulb,
        tr!("Ook korte belichtingen (vanaf 1 s) als bulb"),
    )
    .on_hover_text(tr!(
        "Nightgazer houdt de tijd dan altijd zelf bij, ook onder 30 s. Nodig als de modusknop \
         op B staat; in M is het meestal niet nodig."
    ))
    .changed();
    changed |= check(
        ui,
        p,
        &mut u.ui_lock,
        tr!("Knoppen van de camera vergrendelen tijdens een belichting"),
    )
    .changed();
    let before = u.object_timeout_s;
    let mut v = before;
    row_line(ui, p, tr!("Wachten op beeld"), |ui| {
        ui.add(
            egui::DragValue::new(&mut v)
                .range(10.0..=1800.0)
                .speed(1.0)
                .fixed_decimals(0)
                .suffix(" s"),
        );
        ui.label(RichText::new(tr!("na het sluiten, plus de belichtingstijd")).color(p.muted));
    });
    if (v - before).abs() > 1e-9 {
        sh.devices.canon.prefs.object_timeout_s = v;
        changed = true;
    }
    note(
        ui,
        tr!(
            "Staat ruisonderdrukking bij lange belichting aan in de camera, dan maakt hij na \
             elke opname een even lange dark en komt het beeld pas daarna: de wachttijd moet dan \
             langer zijn dan de belichting. Beter: zet die ruisonderdrukking uit in het menu en \
             maak zelf darks."
        ),
        p.faint,
    );
    outcome(ui, p, sh, Row::Advanced);
    if changed {
        sh.canon_apply_prefs(ctx, Row::Advanced);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_through_settings_json() {
        let p = CanonPrefs {
            destination: Destination::Both,
            format: FormatPolicy::RawPlusJpeg,
            bulb_method: BulbMethod::BulbStartEnd,
            always_bulb: true,
            mirror_settle_s: 3.5,
            ui_lock: false,
            object_timeout_s: 240.0,
            save: SaveFormat::Both,
        };
        let j = p.to_json();
        assert_eq!(j["bestemming"], "beide");
        assert_eq!(j["bewaren"], "beide");
        assert_eq!(CanonPrefs::from_json(&j), p);
        // via tekst, zoals in settings.json
        let back: serde_json::Value = serde_json::from_str(&j.to_string()).unwrap();
        assert_eq!(CanonPrefs::from_json(&back), p);
        let o = p.options();
        assert_eq!(o.destination, Destination::Both);
        assert_eq!(o.format, FormatPolicy::RawPlusJpeg);
        assert_eq!(o.mirror_settle, Duration::from_millis(3500));
        assert_eq!(o.object_timeout, Duration::from_secs(240));
        assert!(o.always_bulb && !o.ui_lock);
        // de rest van de opties blijft zoals de driver hem kiest
        assert_eq!(o.chunk_size, CanonOptions::default().chunk_size);
    }

    #[test]
    fn missing_or_odd_settings_give_the_defaults() {
        let d = CanonPrefs::from_json(&serde_json::Value::Null);
        assert_eq!(d, CanonPrefs::default());
        assert_eq!(
            d.save,
            SaveFormat::Raw,
            "CR2 is de standaard voor een Canon"
        );
        assert_eq!(d.destination, Destination::Computer);
        assert_eq!(d.format, FormatPolicy::Raw);
        let odd = CanonPrefs::from_json(&json!({
            "bestemming": "zolder",
            "spiegel_wacht_s": 999.0,
            "wachttijd_beeld_s": 1.0,
            "bewaren": "jpg"
        }));
        assert_eq!(odd.destination, Destination::Computer);
        assert_eq!(odd.mirror_settle_s, 30.0);
        assert_eq!(odd.object_timeout_s, 10.0);
        assert_eq!(odd.save, SaveFormat::Raw);
    }

    #[test]
    fn zoom_box_follows_the_click_and_stays_on_the_sensor() {
        let s = (5472, 3648);
        // 1×: klik in het midden → kader van een vijfde in het midden
        assert_eq!(place_zoom(s, ((0, 0), 1), 5, (0.5, 0.5)), (2189, 1459));
        assert_eq!(centred(s, 5), place_zoom(s, ((0, 0), 1), 5, (0.5, 0.5)));
        // in een hoek: niet buiten de sensor
        assert_eq!(place_zoom(s, ((0, 0), 1), 5, (0.0, 0.0)), (0, 0));
        let (x, y) = place_zoom(s, ((0, 0), 1), 10, (1.0, 1.0));
        assert_eq!((x, y), (5472 - 547, 3648 - 365));
        // 5×: midden van het huidige beeld laat het kader staan
        let b = (2000, 1500);
        assert_eq!(place_zoom(s, (b, 5), 5, (0.5, 0.5)), b);
        // rechts klikken schuift een halve kaderbreedte op
        let (x2, _) = place_zoom(s, (b, 5), 5, (1.0, 0.5));
        assert_eq!(x2, 2000 + 547);
        assert_eq!(zoom_factor(LiveViewZoom::X10), 10);
    }

    #[test]
    fn demo_viewfinder_image_decodes_and_red_mode_keeps_only_red() {
        let jpg = demo_liveview_jpeg().unwrap();
        let img = decode_jpeg(&jpg, false).unwrap();
        assert_eq!(img.resolution(), [960, 640]);
        let red = decode_jpeg(&jpg, true).unwrap();
        assert!(red.pixels().iter().all(|c| c.g() == 0 && c.b() == 0));
        assert!(red.pixels().iter().any(|c| c.r() > 200), "heldere ster");
        assert!(decode_jpeg(b"geen jpeg", false).is_err());
    }

    #[test]
    fn megabytes_are_short() {
        assert!(mb(25_100_000).starts_with("25"));
        assert!(mb(0).starts_with('0'));
    }
}
