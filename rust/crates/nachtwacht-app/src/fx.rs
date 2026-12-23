//! Animaties: het niveau (volledig, rustig, uit), de klok, het sterrenveld en de
//! laadindicatoren. Alles is goedkoop en houdt zichzelf in toom:
//!
//! - Decor (sterrenveld, illustraties, vallende sterren, pulserende bolletjes) loopt alleen op
//!   niveau "volledig", alleen als het venster de focus heeft, met hooguit ~15 beelden per
//!   seconde, en staat stil zodra er een nacht, stapeling of verwerking loopt
//!   ([`set_night_running`]) of als er [`DECOR_IDLE_S`] seconden geen invoer was.
//! - Laadindicatoren (spinner, schimmer, voortgangsbalk, radar) lopen op "volledig" en
//!   "rustig", met hooguit ~30 beelden per seconde, en alleen zolang ze getekend worden.
//! - Op "uit" is alles een stilstaande tekening.
//!
//! Niets hier blokkeert of vertraagt invoer: er wordt alleen getekend en hooguit om een
//! volgend beeld gevraagd. Wordt er niets geanimeerd, dan vraagt deze module ook niets.
//! Niet elk tabblad gebruikt al elke bouwsteen; daarom geen waarschuwing voor ongebruikte.
#![allow(dead_code)]

use crate::theme::{is_red, Palette};
use eframe::egui::{
    self, pos2, vec2, Color32, CornerRadius, Painter, Pos2, Rect, Sense, Stroke, Ui,
};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::OnceLock;

/// Hoeveel beweging de app laat zien (instelling `ui.animaties`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Alles: laadindicatoren, overgangen en decor.
    Full,
    /// Alleen laadindicatoren en overgangen, geen decor.
    Calm,
    /// Niets beweegt.
    Off,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Full, Level::Calm, Level::Off];

    /// Sleutel in de instellingen en in `NACHTWACHT_ANIM`.
    pub fn key(self) -> &'static str {
        match self {
            Level::Full => "volledig",
            Level::Calm => "rustig",
            Level::Off => "uit",
        }
    }

    pub fn from_key(k: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.key() == k.trim())
    }
}

/// Het niveau uit de instelling, tenzij de omgeving (`NACHTWACHT_ANIM`) iets anders zegt.
/// Onbekende waarden tellen niet; zonder iets geldig is het "volledig".
pub fn resolve_level(setting: Option<&str>, env: Option<&str>) -> Level {
    env.and_then(Level::from_key)
        .or_else(|| setting.and_then(Level::from_key))
        .unwrap_or(Level::Full)
}

static LEVEL: AtomicU8 = AtomicU8::new(0);
static NIGHT: AtomicBool = AtomicBool::new(false);
static FRAMES: AtomicU64 = AtomicU64::new(0);

fn env_level() -> Option<&'static str> {
    static E: OnceLock<Option<String>> = OnceLock::new();
    E.get_or_init(|| std::env::var("NACHTWACHT_ANIM").ok())
        .as_deref()
}

/// Staat de animatieklok stil (schermafbeeldingen)?
pub fn frozen() -> bool {
    frozen_time().is_some()
}

/// Vastgezette animatietijd (`NACHTWACHT_ANIM_T`, seconden) voor schermafbeeldingen.
fn frozen_time() -> Option<f64> {
    static T: OnceLock<Option<f64>> = OnceLock::new();
    *T.get_or_init(|| {
        std::env::var("NACHTWACHT_ANIM_T")
            .ok()
            .and_then(|s| s.trim().parse().ok())
    })
}

/// Niveau zetten vanuit de instellingen (elk beeld; de omgeving gaat voor).
pub fn set_level_from_setting(setting: Option<&str>) {
    let l = resolve_level(setting, env_level());
    let v = match l {
        Level::Full => 0,
        Level::Calm => 1,
        Level::Off => 2,
    };
    LEVEL.store(v, Ordering::Relaxed);
}

pub fn level() -> Level {
    match LEVEL.load(Ordering::Relaxed) {
        0 => Level::Full,
        1 => Level::Calm,
        _ => Level::Off,
    }
}

/// Loopt er een nacht, stapeling of verwerking? Dan staat al het decor stil.
pub fn set_night_running(on: bool) {
    NIGHT.store(on, Ordering::Relaxed);
}

pub fn night_running() -> bool {
    NIGHT.load(Ordering::Relaxed)
}

/// Animatieklok in seconden (vast bij `NACHTWACHT_ANIM_T`).
pub fn time(ctx: &egui::Context) -> f64 {
    frozen_time().unwrap_or_else(|| ctx.input(|i| i.time))
}

/// Na zoveel seconden zonder muis of toetsenbord staat het decor stil, tot de volgende invoer.
/// Zo tekent een venster dat de hele nacht open en in beeld staat niet steeds opnieuw.
pub const DECOR_IDLE_S: f64 = 30.0;

/// Klok van het decor: loopt alleen zolang het decor beweegt, zodat het na een pauze verder
/// gaat waar het stilstond in plaats van te verspringen.
struct DecorClock {
    /// Laatste invoer (egui-tijd).
    last_input: f64,
    /// Decor-tijd = egui-tijd − `offset`.
    offset: f64,
    /// Stilgezet wegens geen invoer, op deze decor-tijd.
    paused_at: Option<f64>,
}

static DECOR: std::sync::Mutex<DecorClock> = std::sync::Mutex::new(DecorClock {
    last_input: 0.0,
    offset: 0.0,
    paused_at: None,
});

fn decor_clock_state() -> std::sync::MutexGuard<'static, DecorClock> {
    DECOR.lock().unwrap_or_else(|e| e.into_inner())
}

/// Eén keer per beeld: onthoud of er invoer was (muis, toetsen, scrollen, focus).
pub fn note_input(ctx: &egui::Context) {
    let (now, active) = ctx.input(|i| (i.time, !i.events.is_empty() || i.pointer.is_moving()));
    let mut c = decor_clock_state();
    if active || c.last_input == 0.0 {
        c.last_input = now;
    }
}

/// Is het lang genoeg stil geweest om het decor stil te zetten?
fn input_idle(now: f64, last_input: f64) -> bool {
    now - last_input > DECOR_IDLE_S
}

/// Mag decor nu bewegen (los van invoer)?
fn decor_allowed(ctx: &egui::Context) -> bool {
    level() == Level::Full
        && !night_running()
        && frozen_time().is_none()
        && ctx.input(|i| i.focused)
}

/// Mag decor nu bewegen?
fn decor_moves(ctx: &egui::Context) -> bool {
    decor_allowed(ctx) && !input_idle(ctx.input(|i| i.time), decor_clock_state().last_input)
}

/// Mogen laadindicatoren en overgangen nu bewegen?
fn loaders_move() -> bool {
    level() != Level::Off && frozen_time().is_none()
}

/// Tijd voor decor: stil op 0 als het decor niet beweegt (maar wel met de vaste tijd). Staat
/// het alleen stil omdat er even geen invoer was, dan blijft het staan waar het was.
fn decor_time(ctx: &egui::Context) -> f32 {
    if let Some(t) = frozen_time() {
        if level() == Level::Full && !night_running() {
            return t as f32;
        }
    }
    if !decor_allowed(ctx) {
        return 0.0;
    }
    let now = ctx.input(|i| i.time);
    let mut c = decor_clock_state();
    if input_idle(now, c.last_input) {
        let off = c.offset;
        let t = *c.paused_at.get_or_insert(now - off);
        t as f32
    } else {
        if let Some(t) = c.paused_at.take() {
            c.offset = now - t;
        }
        (now - c.offset) as f32
    }
}

fn loader_time(ctx: &egui::Context) -> f32 {
    if level() == Level::Off {
        0.0
    } else {
        time(ctx) as f32
    }
}

/// Wachttijd tot het volgende beeld op een raster van `fps` beelden per seconde. Alle
/// animaties delen zo hetzelfde raster: twee spinners geven niet twee keer zoveel beelden.
pub fn frame_delay(now: f64, fps: f32) -> f64 {
    let period = 1.0 / fps.max(1.0) as f64;
    let left = period - now.rem_euclid(period);
    left.max(0.001)
}

fn repaint_at(ctx: &egui::Context, fps: f32) {
    let now = ctx.input(|i| i.time);
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(frame_delay(now, fps)));
}

/// Om een volgend beeld vragen voor decor (≤ 15 per seconde, in de rode modus ≤ 10).
fn decor_tick(ctx: &egui::Context, p: &Palette) {
    if decor_moves(ctx) {
        repaint_at(ctx, if is_red(p) { 10.0 } else { 15.0 });
    }
}

/// Om een volgend beeld vragen voor een laadindicator (≤ 30 per seconde).
fn loader_tick(ctx: &egui::Context) {
    if loaders_move() {
        let focused = ctx.input(|i| i.focused);
        repaint_at(ctx, if focused { 30.0 } else { 10.0 });
    }
}

/// Fase 0..1 van een herhalende beweging met periode `period` seconden.
pub fn phase(t: f32, period: f32) -> f32 {
    (t / period.max(1e-3)).rem_euclid(1.0)
}

pub fn ease_out_cubic(f: f32) -> f32 {
    let f = f.clamp(0.0, 1.0);
    1.0 - (1.0 - f).powi(3)
}

pub fn ease_in_out(f: f32) -> f32 {
    let f = f.clamp(0.0, 1.0);
    f * f * (3.0 - 2.0 * f)
}

/// Voortgang 0..1 van een overgang die op `start` begon.
pub fn fade_progress(now: f64, start: f64, dur: f32) -> f32 {
    (((now - start) / dur.max(1e-3) as f64) as f32).clamp(0.0, 1.0)
}

// ------------------------------------------------------------------------------------------
// Overgangen

/// Laat de inhoud van `ui` invagen vanaf tijdstip `start` (egui-tijd) in `dur` seconden.
/// Geeft de dekking terug. Invoer werkt meteen; er wordt alleen doorzichtiger getekend.
pub fn fade_from(ui: &mut Ui, start: f64, dur: f32) -> f32 {
    if !loaders_move() {
        return 1.0;
    }
    let now = ui.input(|i| i.time);
    let f = fade_progress(now, start, dur);
    if f < 1.0 {
        ui.ctx().request_repaint();
        let o = ease_out_cubic(f);
        ui.multiply_opacity(o);
        o
    } else {
        1.0
    }
}

/// Laat iets invagen als het (opnieuw) verschijnt: de eerste keer dat `id` getekend wordt,
/// of als het een beeld lang weg was. Zet dit bovenaan in de `ui` van een kaart.
pub fn fade_in(ui: &mut Ui, id: egui::Id) -> f32 {
    let now = ui.input(|i| i.time);
    let pass = ui.ctx().cumulative_pass_nr();
    let key = id.with("fx-fade");
    let start = ui.data_mut(|d| {
        let (start, last): (f64, u64) = d.get_temp(key).unwrap_or((now, pass));
        let start = if last + 1 < pass { now } else { start };
        d.insert_temp(key, (start, pass));
        start
    });
    fade_from(ui, start, 0.18)
}

/// Hoe ver iets in beeld is sinds het (opnieuw) verscheen: 0..1 over `dur` seconden, vloeiend
/// uitlopend. Voor lijnen die zich tekenen en ringen die vollopen. Eén aanroep per `id` per beeld.
pub fn appear(ctx: &egui::Context, id: egui::Id, dur: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let key = id.with("fx-appear");
    let start = ctx.data_mut(|d| {
        let (start, last): (f64, u64) = d.get_temp(key).unwrap_or((now, pass));
        let start = if last + 1 < pass { now } else { start };
        d.insert_temp(key, (start, pass));
        start
    });
    if !loaders_move() {
        return 1.0;
    }
    let f = fade_progress(now, start, dur);
    if f < 1.0 {
        ctx.request_repaint();
    }
    ease_out_cubic(f)
}

/// Mag er een korte aanloop spelen als een scherm voor het eerst opengaat?
/// Kijkt niet naar de focus: bij het starten krijgt het venster die pas na de eerste beelden.
pub fn intro_allowed() -> bool {
    level() == Level::Full && !night_running() && frozen_time().is_none()
}

/// Om een volgend beeld vragen terwijl iets wordt afgespeeld waar je zelf op klikte (≤ 30 per
/// seconde, op elk niveau).
pub fn play_tick(ctx: &egui::Context) {
    repaint_at(ctx, 30.0);
}

// ------------------------------------------------------------------------------------------
// Sterrenveld

/// Eén ster: plek (0..1), straal, helderheid, fase en tempo van het twinkelen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub base: f32,
    pub phase: f32,
    pub speed: f32,
}

/// Eenvoudige, vaste toevalsgenerator (splitmix64): dezelfde seed geeft dezelfde sterren.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// 0..1
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// `n` sterren met vaste plekken voor deze seed. De meeste zijn klein en zwak.
pub fn stars(seed: u64, n: usize) -> Vec<Star> {
    let mut g = Rng(seed ^ 0x005e_ed0f_57a7);
    (0..n)
        .map(|_| {
            let size = g.f();
            let size = size * size * size; // veel kleine, weinig grote
            Star {
                x: g.f(),
                y: g.f(),
                r: 0.45 + size * 1.15,
                base: 0.25 + 0.75 * g.f() * (0.4 + 0.6 * size),
                phase: g.f() * TAU,
                speed: 0.4 + g.f() * 1.1,
            }
        })
        .collect()
}

/// Een vallende ster in venster `k` (van `SHOOT_PERIOD` seconden): begintijd binnen het
/// venster, beginplek (0..1) en hoek. De meeste vensters hebben er geen.
fn shooting_star(seed: u64, k: i64) -> Option<(f32, Pos2, f32)> {
    let mut g = Rng(seed
        .wrapping_mul(31)
        .wrapping_add(k as u64)
        .wrapping_mul(0x2545_f491));
    if !g.next().is_multiple_of(3) {
        return None;
    }
    let at = g.f() * (SHOOT_PERIOD - SHOOT_LEN);
    let start = pos2(0.15 + g.f() * 0.7, 0.05 + g.f() * 0.4);
    let angle = (0.35 + g.f() * 0.35)
        * if g.next().is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
    Some((at, start, angle))
}

const SHOOT_PERIOD: f32 = 9.0;
const SHOOT_LEN: f32 = 0.8;

/// Zwak, langzaam twinkelend sterrenveld in `rect`, met af en toe een korte vallende ster.
/// Alleen als achtergrond van het welkom en van lege toestanden, niet achter werkschermen.
pub fn starfield(painter: &Painter, p: &Palette, rect: Rect, seed: u64) {
    starfield_in(painter, p, rect, seed, false);
}

/// Als [`starfield`], maar naar de randen toe uitdovend in een ovaal (voor lege toestanden).
pub fn starfield_oval(painter: &Painter, p: &Palette, rect: Rect, seed: u64) {
    starfield_in(painter, p, rect, seed, true);
}

fn starfield_in(painter: &Painter, p: &Palette, rect: Rect, seed: u64, oval: bool) {
    let ctx = painter.ctx().clone();
    let red = is_red(p);
    let t = decor_time(&ctx) * if red { 0.5 } else { 1.0 };
    let n = ((rect.area() / 900.0) as usize).clamp(40, 360);
    let dim = if red { 0.55 } else { 1.0 };
    for s in stars(seed, n) {
        let c = pos2(
            rect.left() + s.x * rect.width(),
            rect.top() + s.y * rect.height(),
        );
        let tw = 0.55 + 0.45 * (0.5 + 0.5 * (t * s.speed + s.phase).sin());
        let edge = if oval {
            let d = vec2(s.x - 0.5, s.y - 0.5) * 2.0;
            (1.0 - d.length_sq()).max(0.0)
        } else {
            1.0
        };
        if edge <= 0.0 {
            continue;
        }
        let a = (s.base * tw * 0.55 * dim * edge).clamp(0.0, 1.0);
        let col = if s.r > 1.1 { p.ink } else { p.muted };
        if s.r > 1.2 {
            painter.circle_filled(c, s.r * 2.6, col.gamma_multiply(a * 0.12));
        }
        painter.circle_filled(c, s.r, col.gamma_multiply(a));
    }
    // vallende ster: zeldzaam en kort, alleen als het decor beweegt
    if t > 0.0 && level() == Level::Full && !night_running() {
        let k = (t / SHOOT_PERIOD).floor() as i64;
        if let Some((at, start, angle)) = shooting_star(seed, k) {
            let local = t - k as f32 * SHOOT_PERIOD - at;
            if (0.0..SHOOT_LEN).contains(&local) {
                let f = local / SHOOT_LEN;
                let dir = vec2(angle.cos() * angle.signum(), angle.sin().abs());
                let len = rect.width().min(600.0) * 0.22;
                let head = pos2(
                    rect.left() + start.x * rect.width(),
                    rect.top() + start.y * rect.height(),
                ) + dir * len * ease_out_cubic(f);
                let fade = (1.0 - f) * (f * 6.0).min(1.0) * dim;
                let tail = 70.0 * (0.4 + 0.6 * f);
                let steps = 8;
                for i in 0..steps {
                    let a0 = i as f32 / steps as f32;
                    let a1 = (i + 1) as f32 / steps as f32;
                    painter.line_segment(
                        [head - dir * tail * a0, head - dir * tail * a1],
                        Stroke::new(
                            1.4 * (1.0 - a0),
                            p.ink.gamma_multiply(0.7 * fade * (1.0 - a0)),
                        ),
                    );
                }
            }
        }
    }
    decor_tick(&ctx, p);
}

// ------------------------------------------------------------------------------------------
// Laadindicatoren

/// De laadindicator van de app: een stip die rond een ring draait. Teken hem alleen zolang
/// er echt iets bezig is.
pub fn orbit_spinner(ui: &mut Ui, p: &Palette, size: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let c = rect.center();
        let r = size * 0.36;
        painter.circle_stroke(c, r, Stroke::new((size * 0.06).max(1.0), p.border));
        let t = loader_time(ui.ctx());
        let a = if loaders_move() {
            phase(t, 1.1) * TAU - TAU / 4.0
        } else {
            -TAU / 8.0
        };
        // korte staart achter de stip
        for i in 1..=4 {
            let b = a - i as f32 * 0.22;
            let q = c + vec2(b.cos(), b.sin()) * r;
            painter.circle_filled(
                q,
                size * 0.09 * (1.0 - i as f32 * 0.16),
                p.accent.gamma_multiply(0.45 - i as f32 * 0.1),
            );
        }
        painter.circle_filled(c + vec2(a.cos(), a.sin()) * r, size * 0.1, p.accent);
        loader_tick(ui.ctx());
    }
    resp
}

/// Zachte glans die over een plaatshouder schuift (voor een waarde die nog laadt).
pub fn shimmer(ui: &Ui, p: &Palette, rect: Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(4), p.surface3);
    if loaders_move() {
        let t = loader_time(ui.ctx());
        let bw = (rect.width() * 0.35).clamp(30.0, 160.0);
        let x = rect.left() - bw + phase(t, 1.5) * (rect.width() + 2.0 * bw);
        let strips = 10;
        for i in 0..strips {
            let f = (i as f32 + 0.5) / strips as f32;
            let a = (1.0 - (2.0 * f - 1.0).powi(2)) * 0.10;
            let x0 = x + bw * i as f32 / strips as f32;
            let r = Rect::from_x_y_ranges(x0..=x0 + bw / strips as f32 + 0.5, rect.y_range());
            painter.rect_filled(r, CornerRadius::ZERO, p.muted.gamma_multiply(a));
        }
        loader_tick(ui.ctx());
    }
}

/// Plaatshouder van een bepaalde grootte met [`shimmer`].
pub fn skeleton(ui: &mut Ui, p: &Palette, size: egui::Vec2) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    shimmer(ui, p, rect);
    resp
}

/// Afgeronde voortgangsbalk met een glans die meeloopt zolang hij bezig is. `fraction` is
/// 0..1, of `None` als niet bekend is hoe ver het is (een schuivend blok). `text` staat erboven,
/// met het percentage rechts (leeg = alleen de balk).
pub fn progress_bar(ui: &mut Ui, p: &Palette, fraction: Option<f32>, text: &str) -> egui::Response {
    let w = ui.available_width();
    ui.vertical(|ui| {
        ui.set_width(w);
        if !text.is_empty() {
            ui.horizontal(|ui| {
                if !text.is_empty() {
                    ui.label(egui::RichText::new(text).size(12.0).color(p.muted));
                }
                if let Some(f) = fraction {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{:.0}%", f.clamp(0.0, 1.0) * 100.0))
                                .size(12.0)
                                .family(egui::FontFamily::Monospace)
                                .color(p.ink),
                        );
                    });
                }
            });
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w, 8.0), Sense::hover());
        let painter = ui.painter_at(rect.expand(1.0));
        let r = CornerRadius::same(4);
        painter.rect_filled(rect, r, p.surface3);
        let t = loader_time(ui.ctx());
        let moving = loaders_move();
        let fill = match fraction {
            Some(f) => {
                let f = f.clamp(0.0, 1.0);
                Rect::from_min_size(rect.min, vec2((rect.width() * f).max(8.0), rect.height()))
            }
            None => {
                let seg = rect.width() * 0.3;
                let ph = if moving {
                    ease_in_out(tri(phase(t, 2.2)))
                } else {
                    0.35
                };
                let x = rect.left() + ph * (rect.width() - seg);
                Rect::from_min_size(pos2(x, rect.top()), vec2(seg, rect.height()))
            }
        };
        painter.rect_filled(fill, r, p.accent);
        let active = fraction.is_none_or(|f| f < 1.0);
        if active && moving {
            // glans die over het gevulde deel loopt
            let bw = 40.0f32.min(fill.width());
            let x = fill.left() - bw + phase(t, 1.6) * (fill.width() + bw);
            let sp = ui.painter_at(fill);
            for i in 0..8 {
                let f = (i as f32 + 0.5) / 8.0;
                let a = (1.0 - (2.0 * f - 1.0).powi(2)) * 0.22;
                let x0 = x + bw * i as f32 / 8.0;
                sp.rect_filled(
                    Rect::from_x_y_ranges(x0..=x0 + bw / 8.0 + 0.5, fill.y_range()),
                    CornerRadius::ZERO,
                    p.ink.gamma_multiply(a),
                );
            }
            loader_tick(ui.ctx());
        }
    })
    .response
}

/// Driehoeksgolf 0..1..0 over een fase 0..1.
fn tri(f: f32) -> f32 {
    1.0 - (2.0 * f - 1.0).abs()
}

/// Radarzwaai over een beeld terwijl plate solving loopt. Teken met een painter die op het
/// beeld geknipt is (`ui.painter_at(rect)`).
pub fn radar_sweep(painter: &Painter, p: &Palette, rect: Rect) {
    let ctx = painter.ctx().clone();
    let c = rect.center();
    let rad = rect.size().length() * 0.5;
    for k in 1..=3 {
        painter.circle_stroke(
            c,
            rad * k as f32 / 3.0 * 0.8,
            Stroke::new(1.0, p.accent.gamma_multiply(0.10)),
        );
    }
    let t = loader_time(&ctx);
    let a = if loaders_move() {
        phase(t, 2.4) * TAU
    } else {
        -TAU / 8.0
    };
    let span = 0.9f32;
    let n = 18;
    for i in 0..n {
        let a0 = a - span * (i + 1) as f32 / n as f32;
        let a1 = a - span * i as f32 / n as f32;
        let alpha = 0.20 * (1.0 - i as f32 / n as f32);
        painter.add(egui::Shape::convex_polygon(
            vec![
                c,
                c + vec2(a0.cos(), a0.sin()) * rad,
                c + vec2(a1.cos(), a1.sin()) * rad,
            ],
            p.accent.gamma_multiply(alpha),
            Stroke::NONE,
        ));
    }
    painter.line_segment(
        [c, c + vec2(a.cos(), a.sin()) * rad],
        Stroke::new(1.5, p.accent.gamma_multiply(0.7)),
    );
    loader_tick(&ctx);
}

/// Statusbolletje dat zacht pulseert (decor: stil op "rustig", "uit" en tijdens een nacht).
pub fn pulse_dot(ui: &mut Ui, p: &Palette, colour: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(10.0, 14.0), Sense::hover());
    paint_pulse_dot(ui.painter(), p, rect.center(), colour);
    resp
}

/// [`pulse_dot`] op een vaste plek.
pub fn paint_pulse_dot(painter: &Painter, p: &Palette, c: Pos2, colour: Color32) {
    let ctx = painter.ctx().clone();
    let t = decor_time(&ctx);
    if t > 0.0 {
        let f = phase(t, if is_red(p) { 2.6 } else { 1.8 });
        painter.circle_filled(c, 3.5 + 5.0 * f, colour.gamma_multiply(0.35 * (1.0 - f)));
    }
    painter.circle_filled(c, 3.5, colour);
    decor_tick(&ctx, p);
}

/// Decor-tijd voor de illustraties in `widgets` (0 als het decor stilstaat), en vraagt om
/// een volgend beeld als het beweegt.
pub fn decor_clock(ctx: &egui::Context, p: &Palette) -> f32 {
    let t = decor_time(ctx) * if is_red(p) { 0.5 } else { 1.0 };
    decor_tick(ctx, p);
    t
}

/// Loader-tijd voor eigen laadanimaties (bijvoorbeeld het pulseren van een stap), en vraagt
/// om een volgend beeld als hij beweegt.
pub fn loader_clock(ctx: &egui::Context) -> f32 {
    let t = loader_time(ctx);
    loader_tick(ctx);
    t
}

// ------------------------------------------------------------------------------------------
// Meten: hoeveel beelden tekent de app?

/// Tel een getekend beeld (één keer per beeld aanroepen).
pub fn count_frame() {
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

/// Met `NACHTWACHT_FPS_LOG` schrijft een draadje elke 2 s op stderr hoeveel beelden er
/// getekend zijn; zo is te zien dat een stil scherm ook echt stil is.
pub fn start_fps_log() {
    if std::env::var_os("NACHTWACHT_FPS_LOG").is_none() {
        return;
    }
    std::thread::spawn(|| {
        let mut last = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let n = FRAMES.load(Ordering::Relaxed);
            eprintln!("fx: {} beelden in 2 s", n - last);
            last = n;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Het decor staat stil na een halve minuut zonder invoer, gaat bij de volgende invoer
    /// verder waar het stond (zonder sprong) en vraagt in de stilte geen beelden meer.
    #[test]
    fn decor_pauses_without_input_and_resumes_smoothly() {
        fn frame(ctx: &egui::Context, t: f64, input: bool) -> (f32, bool) {
            let mut raw = egui::RawInput {
                time: Some(t),
                focused: true,
                ..Default::default()
            };
            if input {
                raw.events.push(egui::Event::PointerMoved(pos2(10.0, 10.0)));
            }
            let mut out = (0.0, false);
            let mut full = ctx.run_ui(raw, |ui| {
                note_input(ui.ctx());
                out = (decor_time(ui.ctx()), decor_moves(ui.ctx()));
            });
            full.textures_delta.clear();
            out
        }
        set_level_from_setting(Some("volledig"));
        set_night_running(false);
        let ctx = egui::Context::default();
        let (t0, m0) = frame(&ctx, 1.0, true);
        assert!(m0);
        let (t1, m1) = frame(&ctx, 20.0, false);
        assert!(m1 && t1 > t0);
        // 40 s na de laatste invoer: stil, en dat blijft zo
        let (t2, m2) = frame(&ctx, 41.0, false);
        assert!(!m2);
        let (t3, _) = frame(&ctx, 300.0, false);
        assert_eq!(t2, t3);
        // invoer: verder vanaf dezelfde stand
        let (t4, m4) = frame(&ctx, 301.0, true);
        assert!(m4);
        assert!((t4 - t3).abs() < 1e-3, "sprong van {t3} naar {t4}");
        let (t5, _) = frame(&ctx, 302.0, false);
        assert!((t5 - t4 - 1.0).abs() < 1e-3);
    }

    #[test]
    fn level_keys_and_env_override() {
        for l in Level::ALL {
            assert_eq!(Level::from_key(l.key()), Some(l));
        }
        assert_eq!(Level::from_key("snel"), None);
        assert_eq!(resolve_level(None, None), Level::Full);
        assert_eq!(resolve_level(Some("rustig"), None), Level::Calm);
        assert_eq!(resolve_level(Some("rustig"), Some("uit")), Level::Off);
        // een onbekende omgevingswaarde telt niet
        assert_eq!(resolve_level(Some("uit"), Some("??")), Level::Off);
        assert_eq!(resolve_level(Some("onzin"), None), Level::Full);
    }

    #[test]
    fn stars_are_deterministic_and_inside() {
        let a = stars(7, 200);
        let b = stars(7, 200);
        assert_eq!(a, b);
        assert_ne!(a, stars(8, 200));
        for s in &a {
            assert!((0.0..=1.0).contains(&s.x) && (0.0..=1.0).contains(&s.y));
            assert!(s.r > 0.0 && s.r < 2.0);
            assert!(s.base > 0.0 && s.base <= 1.0);
        }
        // de eerste sterren veranderen niet als er meer bijkomen
        assert_eq!(&stars(7, 300)[..200], &a[..]);
    }

    #[test]
    fn shooting_stars_are_rare() {
        let n = (0..300).filter(|k| shooting_star(3, *k).is_some()).count();
        assert!(n > 50 && n < 160, "{n}");
        assert_eq!(shooting_star(3, 12), shooting_star(3, 12));
    }

    #[test]
    fn easing_and_phase() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
        assert!((phase(2.5, 1.0) - 0.5).abs() < 1e-6);
        assert!((phase(-0.25, 1.0) - 0.75).abs() < 1e-6);
        assert_eq!(fade_progress(10.0, 10.0, 0.12), 0.0);
        assert_eq!(fade_progress(11.0, 10.0, 0.12), 1.0);
        assert!((fade_progress(10.06, 10.0, 0.12) - 0.5).abs() < 1e-3);
        assert_eq!(tri(0.5), 1.0);
    }

    #[test]
    fn frame_limiter_waits_for_the_next_slot() {
        // 15 fps: één beeld per 1/15 s, op een vast raster
        let d = frame_delay(0.0, 15.0);
        assert!((d - 1.0 / 15.0).abs() < 1e-9);
        let d = frame_delay(0.05, 15.0);
        assert!((d - (1.0 / 15.0 - 0.05)).abs() < 1e-9);
        // nooit nul, nooit langer dan één periode
        for i in 0..1000 {
            let d = frame_delay(i as f64 * 0.0137, 30.0);
            assert!(d > 0.0 && d <= 1.0 / 30.0 + 1e-9);
        }
        // twee animaties op hetzelfde moment komen op hetzelfde volgende beeld uit
        assert!((0.3 + frame_delay(0.3, 15.0) - (0.31 + frame_delay(0.31, 15.0))).abs() < 1e-9);
    }
}
