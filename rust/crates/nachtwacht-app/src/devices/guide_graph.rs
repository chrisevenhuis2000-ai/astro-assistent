//! De geleidegrafiek: afwijking in RA en Dec per geleidestap, met strepen voor dithers, een
//! verloren ster en het tot rust komen. Kleuren uit het thema (ook leesbaar in de rode modus:
//! RA is de dikkere lijn in de hoofdkleur met rondjes, Dec de lichtere tweede kleur met
//! blokjes).

use super::*;
use eframe::egui::{pos2, vec2, Align2, FontId, Rect, Sense, Shape, Stroke};
use nachtwacht_devices::phd2::{GuideSample, Marker, MarkerKind};

/// Keuzes onder de grafiek.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GraphOpts {
    /// Halve hoogte van de y-as (boogseconden, of pixels zonder pixelschaal).
    pub scale: f64,
    /// Aantal stappen in beeld.
    pub window: usize,
    /// In pixels in plaats van boogseconden.
    pub pixels: bool,
}

impl Default for GraphOpts {
    fn default() -> Self {
        Self {
            scale: 4.0,
            window: 100,
            pixels: false,
        }
    }
}

pub const SCALES: [f64; 6] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
pub const WINDOWS: [usize; 5] = [50, 100, 200, 400, 1000];

/// Kleuren van RA en Dec.
pub fn colors(p: &Palette) -> (Color32, Color32) {
    (p.series1, p.series3)
}

/// Teken de grafiek. `unit`: boogseconden per pixel (1 bij pixels) en de eenheid; `now_t`:
/// tijd van de laatste gebeurtenis (strepen daarna, zoals een verloren ster, komen rechts).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    ui: &mut Ui,
    p: &Palette,
    steps: &[GuideSample],
    markers: &[Marker],
    o: &GraphOpts,
    unit: (f64, &str),
    now_t: f64,
    height: f32,
) {
    let (unit_per_px, unit) = unit;
    let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter_at(outer);
    painter.rect_filled(outer, 4.0, p.surface2);
    let r = Rect::from_min_max(outer.min + vec2(46.0, 10.0), outer.max - vec2(10.0, 22.0));
    let (ra_c, dec_c) = colors(p);
    let n = steps.len().min(o.window.max(2));
    let w = &steps[steps.len() - n..];
    let top = o.scale.max(0.01);
    let y_of = |v: f64| {
        let f = (v / top).clamp(-1.0, 1.0) as f32;
        r.center().y - f * r.height() / 2.0
    };
    // raster en y-as
    for k in [-1.0, -0.5, 0.0, 0.5, 1.0] {
        let y = y_of(k * top);
        let col = if k == 0.0 { p.border } else { p.grid };
        painter.line_segment(
            [pos2(r.left(), y), pos2(r.right(), y)],
            Stroke::new(1.0, col),
        );
        let label = if k == 0.0 {
            "0".to_string()
        } else {
            let sign = if k > 0.0 { "+" } else { "−" };
            format!("{sign}{}{unit}", trim((k * top).abs()))
        };
        painter.text(
            pos2(r.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            label,
            FontId::monospace(10.0),
            p.muted,
        );
    }
    if w.len() < 2 {
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            tr!("Nog geen geleidestappen"),
            FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    // x volgt het stapnummer in het venster (zoals PHD2); strepen op hun tijd
    let x_of_i = |i: usize| r.left() + i as f32 / (o.window.max(2) - 1) as f32 * r.width();
    let offset = o.window.max(2) - w.len();
    let x_at = |i: usize| x_of_i(i + offset);
    let t0 = w[0].t;
    let t1 = w[w.len() - 1].t;
    let x_of_t = |t: f64| -> Option<f32> {
        if t < t0 - 0.001 || t > now_t.max(t1) + 0.001 {
            return None;
        }
        if t > t1 {
            // na de laatste stap (de ster is weg): tegen de rechterkant
            return Some(r.right() - 2.0);
        }
        // tussen de twee stappen eromheen
        let j = w.partition_point(|s| s.t < t);
        let j = j.min(w.len() - 1);
        if j == 0 {
            return Some(x_at(0));
        }
        let (a, b) = (&w[j - 1], &w[j]);
        let f = if b.t > a.t {
            ((t - a.t) / (b.t - a.t)) as f32
        } else {
            1.0
        };
        Some(x_at(j - 1) + f * (x_at(j) - x_at(j - 1)))
    };
    // stukken tijdens het tot rust komen licht achter de lijnen
    let mut i = 0;
    while i < w.len() {
        if w[i].settling {
            let start = i;
            while i < w.len() && w[i].settling {
                i += 1;
            }
            let a = x_at(start);
            let b = x_at((i - 1).max(start));
            painter.rect_filled(
                Rect::from_min_max(pos2(a, r.top()), pos2(b.max(a + 2.0), r.bottom())),
                0.0,
                p.accent_soft,
            );
        } else {
            i += 1;
        }
    }
    // strepen
    for m in markers {
        let Some(x) = x_of_t(m.t) else { continue };
        let (col, label, dashed) = match m.kind {
            MarkerKind::Dither => (p.accent, Some("D"), true),
            MarkerKind::StarLost => (p.critical, Some("×"), false),
            MarkerKind::Settled { ok: true } => (p.good_text, None, true),
            MarkerKind::Settled { ok: false } => (p.warning, Some("!"), true),
            MarkerKind::GuidingStarted
            | MarkerKind::Resumed
            | MarkerKind::GuidingStopped
            | MarkerKind::Paused
            | MarkerKind::CalibrationStarted => (p.faint, None, true),
        };
        let pts = [pos2(x, r.top()), pos2(x, r.bottom())];
        if dashed {
            painter.extend(Shape::dashed_line(&pts, Stroke::new(1.0, col), 4.0, 3.0));
        } else {
            painter.line_segment(pts, Stroke::new(1.5, col));
        }
        if let Some(l) = label {
            let (lx, al) = if x > r.right() - 14.0 {
                (x - 3.0, Align2::RIGHT_TOP)
            } else {
                (x + 3.0, Align2::LEFT_TOP)
            };
            painter.text(pos2(lx, r.top() + 1.0), al, l, FontId::monospace(10.0), col);
        }
    }
    // lijnen: Dec eerst (eronder), RA erboven
    let dec: Vec<_> = w
        .iter()
        .enumerate()
        .map(|(i, s)| pos2(x_at(i), y_of(s.dec_px * unit_per_px)))
        .collect();
    let ra: Vec<_> = w
        .iter()
        .enumerate()
        .map(|(i, s)| pos2(x_at(i), y_of(s.ra_px * unit_per_px)))
        .collect();
    painter.add(Shape::line(dec.clone(), Stroke::new(1.4, dec_c)));
    painter.add(Shape::line(ra.clone(), Stroke::new(1.8, ra_c)));
    if w.len() <= 120 {
        for q in &dec {
            painter.rect_filled(Rect::from_center_size(*q, vec2(3.0, 3.0)), 0.0, dec_c);
        }
        for q in &ra {
            painter.circle_filled(*q, 1.8, ra_c);
        }
    }
    // uiteinden buiten beeld aangeven
    for (pts, src, col) in [(&ra, 0, ra_c), (&dec, 1, dec_c)] {
        for (k, s) in w.iter().enumerate() {
            let v = if src == 0 { s.ra_px } else { s.dec_px } * unit_per_px;
            if v.abs() > top {
                let y = if v > 0.0 {
                    r.top() + 3.0
                } else {
                    r.bottom() - 3.0
                };
                painter.circle_stroke(pos2(pts[k].x, y), 2.5, Stroke::new(1.0, col));
            }
        }
    }
    // x-as: seconden terug
    let span = t1 - t0;
    for (x, txt, a) in [
        (x_at(0), format!("−{:.0} s", span), Align2::LEFT_TOP),
        (x_at(w.len() - 1), tr!("nu").to_string(), Align2::RIGHT_TOP),
    ] {
        painter.text(
            pos2(x, r.bottom() + 6.0),
            a,
            txt,
            FontId::monospace(10.0),
            p.muted,
        );
    }
    painter.text(
        pos2(r.center().x, r.bottom() + 6.0),
        Align2::CENTER_TOP,
        tr!("{n} stappen", n = w.len()),
        FontId::monospace(10.0),
        p.faint,
    );
    // legenda, op een eigen vlakje zodat lijnen en banen hem niet storen
    painter.rect_filled(
        Rect::from_min_size(pos2(r.left() + 2.0, r.top() + 1.0), vec2(88.0, 15.0)),
        3.0,
        p.surface2.gamma_multiply(0.92),
    );
    let mut x = r.left() + 8.0;
    for (name, col) in [("RA", ra_c), ("Dec", dec_c)] {
        painter.line_segment(
            [pos2(x, r.top() + 8.0), pos2(x + 14.0, r.top() + 8.0)],
            Stroke::new(2.0, col),
        );
        let g = painter.text(
            pos2(x + 18.0, r.top() + 8.0),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(11.0),
            p.ink,
        );
        x = g.right() + 12.0;
    }
    // aanwijzen
    if let Some(m) = resp.hover_pos() {
        if r.expand(4.0).contains(m) {
            let k = (0..w.len())
                .min_by(|a, b| (x_at(*a) - m.x).abs().total_cmp(&(x_at(*b) - m.x).abs()))
                .unwrap_or(0);
            let s = &w[k];
            painter.line_segment(
                [pos2(x_at(k), r.top()), pos2(x_at(k), r.bottom())],
                Stroke::new(1.0, p.faint),
            );
            painter.circle_stroke(ra[k], 4.0, Stroke::new(1.5, ra_c));
            painter.circle_stroke(dec[k], 4.0, Stroke::new(1.5, dec_c));
            resp.on_hover_text(format!(
                "{}\nRA {:+.2}{unit} · Dec {:+.2}{unit}\n{}",
                tr!("Stap {n}", n = s.frame),
                s.ra_px * unit_per_px,
                s.dec_px * unit_per_px,
                tr!(
                    "puls RA {ra} ms · Dec {dec} ms · SNR {snr}",
                    ra = format!("{:+.0}", s.ra_pulse_ms),
                    dec = format!("{:+.0}", s.dec_pulse_ms),
                    snr = format!("{:.1}", s.snr)
                )
            ));
        }
    }
}

fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}
