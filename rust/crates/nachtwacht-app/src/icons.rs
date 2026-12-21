//! Lijniconen, zelf getekend met de painter (geen icoonlettertype, geen emoji). Elk icoon is
//! ontworpen op een raster van 16 × 16 met lijnen van 1,5 px en wordt geschaald naar de
//! gevraagde grootte. Kleur komt altijd van de aanroeper (uit het palet).
//! Niet elk icoon is al in gebruik; daarom geen waarschuwing voor ongebruikte.
#![allow(dead_code)]

use eframe::egui::{self, pos2, vec2, Color32, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui};
use std::f32::consts::PI;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    // tabbladen
    Moon,
    Target,
    Checklist,
    Polar,
    Collimation,
    Devices,
    Framing,
    Sequence,
    Monitor,
    Stack,
    Projects,
    Mosaic,
    Blink,
    Combine,
    Image,
    Sliders,
    Auto,
    Settings,
    Eye,
    // meldingen
    Info,
    Warning,
    Error,
    Good,
    // knoppen
    Plus,
    Close,
    More,
    Copy,
    Folder,
    Up,
    Down,
    Play,
    Stop,
    Refresh,
    Trash,
    Check,
}

impl Icon {
    pub const ALL: [Icon; 35] = [
        Icon::Moon,
        Icon::Target,
        Icon::Checklist,
        Icon::Polar,
        Icon::Collimation,
        Icon::Devices,
        Icon::Framing,
        Icon::Sequence,
        Icon::Monitor,
        Icon::Stack,
        Icon::Projects,
        Icon::Mosaic,
        Icon::Blink,
        Icon::Combine,
        Icon::Image,
        Icon::Sliders,
        Icon::Auto,
        Icon::Settings,
        Icon::Eye,
        Icon::Info,
        Icon::Warning,
        Icon::Error,
        Icon::Good,
        Icon::Plus,
        Icon::Close,
        Icon::More,
        Icon::Copy,
        Icon::Folder,
        Icon::Up,
        Icon::Down,
        Icon::Play,
        Icon::Stop,
        Icon::Refresh,
        Icon::Trash,
        Icon::Check,
    ];
}

/// Bouwsteen van een icoon, in rastercoördinaten 0..16.
#[derive(Debug, Clone, PartialEq)]
enum Prim {
    /// Open lijn door de punten.
    Line(Vec<[f32; 2]>),
    /// Gesloten lijn.
    Closed(Vec<[f32; 2]>),
    /// Cirkelrand: midden en straal.
    Ring([f32; 2], f32),
    /// Gevulde stip: midden en straal.
    Dot([f32; 2], f32),
}

use Prim::*;

/// Punten op een cirkelboog (graden, met de klok mee vanaf rechts; y naar beneden).
fn arc(c: [f32; 2], r: f32, a0: f32, a1: f32) -> Vec<[f32; 2]> {
    let n = (((a1 - a0).abs() / 12.0).ceil() as usize).max(2);
    (0..=n)
        .map(|i| {
            let a = (a0 + (a1 - a0) * i as f32 / n as f32) * PI / 180.0;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

/// Pijlpunt aan het eind van een boog (punt `tip`, richting `deg`).
fn arrow_head(tip: [f32; 2], deg: f32) -> Prim {
    let a = deg * PI / 180.0;
    let back = |da: f32| {
        let b = a + PI + da;
        [tip[0] + 3.0 * b.cos(), tip[1] + 3.0 * b.sin()]
    };
    Line(vec![back(-0.6), tip, back(0.6)])
}

fn prims(icon: Icon) -> Vec<Prim> {
    match icon {
        Icon::Moon => {
            // sikkel: buitenboog van cirkel A, binnenboog van cirkel B
            let (ca, ra) = ([8.0, 8.0], 6.0);
            let (cb, rb) = ([11.0, 5.5], 5.0);
            let (p1, p2) = circle_cross(ca, ra, cb, rb);
            let ang = |c: [f32; 2], q: [f32; 2]| (q[1] - c[1]).atan2(q[0] - c[0]) * 180.0 / PI;
            let (a1, a2) = (ang(ca, p1), ang(ca, p2));
            // grote boog over de kant van A die van B af ligt
            let (s, mut e) = (a1, a2);
            if e < s {
                e += 360.0;
            }
            let mid = (s + e) / 2.0 * PI / 180.0;
            let probe = [ca[0] + ra * mid.cos(), ca[1] + ra * mid.sin()];
            let outer = if dist(probe, cb) > rb {
                arc(ca, ra, s, e)
            } else {
                arc(ca, ra, e, s + 360.0)
            };
            let (b1, b2) = (ang(cb, *outer.last().unwrap()), ang(cb, outer[0]));
            let (s2, mut e2) = (b1, b2);
            if e2 < s2 {
                e2 += 360.0;
            }
            let mid2 = (s2 + e2) / 2.0 * PI / 180.0;
            let probe2 = [cb[0] + rb * mid2.cos(), cb[1] + rb * mid2.sin()];
            let inner = if dist(probe2, ca) < ra {
                arc(cb, rb, s2, e2)
            } else {
                arc(cb, rb, s2, e2 - 360.0)
            };
            let mut pts = outer;
            pts.extend(inner);
            vec![Closed(pts)]
        }
        Icon::Target => vec![
            Ring([8.0, 8.0], 6.0),
            Ring([8.0, 8.0], 2.8),
            Dot([8.0, 8.0], 0.9),
        ],
        Icon::Checklist => {
            let mut v = Vec::new();
            for y in [4.0, 8.0, 12.0] {
                v.push(Line(vec![[1.8, y], [3.2, y + 1.3], [5.6, y - 1.4]]));
                v.push(Line(vec![[8.0, y], [14.5, y]]));
            }
            v
        }
        Icon::Polar => {
            let mut v = vec![Line(arc([8.0, 8.0], 6.2, 200.0, 470.0))];
            let end = 470.0f32 * PI / 180.0;
            let tip = [8.0 + 6.2 * end.cos(), 8.0 + 6.2 * end.sin()];
            v.push(arrow_head(tip, 470.0 + 90.0));
            // poolster: kleine vierpuntige ster in het midden
            v.push(Closed(
                (0..8)
                    .map(|i| {
                        let a = i as f32 * PI / 4.0 - PI / 2.0;
                        let r = if i % 2 == 0 { 3.0 } else { 1.0 };
                        [8.0 + r * a.cos(), 8.0 + r * a.sin()]
                    })
                    .collect(),
            ));
            v
        }
        Icon::Collimation => vec![
            Ring([8.0, 8.0], 6.0),
            Ring([8.0, 8.0], 2.2),
            Line(vec![[8.0, 0.8], [8.0, 3.2]]),
            Line(vec![[8.0, 12.8], [8.0, 15.2]]),
            Line(vec![[0.8, 8.0], [3.2, 8.0]]),
            Line(vec![[12.8, 8.0], [15.2, 8.0]]),
        ],
        Icon::Devices => vec![
            Closed(rounded(4.5, 5.5, 11.5, 10.5, 1.5)),
            Line(vec![[6.3, 2.0], [6.3, 5.5]]),
            Line(vec![[9.7, 2.0], [9.7, 5.5]]),
            Line(vec![[8.0, 10.5], [8.0, 12.5], [10.0, 14.5]]),
        ],
        Icon::Framing => vec![
            Line(vec![[1.5, 5.0], [1.5, 1.5], [5.0, 1.5]]),
            Line(vec![[11.0, 1.5], [14.5, 1.5], [14.5, 5.0]]),
            Line(vec![[14.5, 11.0], [14.5, 14.5], [11.0, 14.5]]),
            Line(vec![[5.0, 14.5], [1.5, 14.5], [1.5, 11.0]]),
            Line(vec![[8.0, 6.0], [8.0, 10.0]]),
            Line(vec![[6.0, 8.0], [10.0, 8.0]]),
        ],
        Icon::Sequence => vec![
            Line(vec![[1.5, 3.5], [8.0, 3.5]]),
            Line(vec![[1.5, 8.0], [6.0, 8.0]]),
            Line(vec![[1.5, 12.5], [8.0, 12.5]]),
            Closed(vec![[9.5, 4.5], [14.8, 8.0], [9.5, 11.5]]),
        ],
        Icon::Monitor => vec![
            Closed(rounded(1.5, 2.5, 14.5, 11.0, 1.5)),
            Line(vec![[8.0, 11.0], [8.0, 14.0]]),
            Line(vec![[5.0, 14.0], [11.0, 14.0]]),
        ],
        Icon::Stack => vec![
            Closed(vec![[8.0, 1.8], [14.5, 5.0], [8.0, 8.2], [1.5, 5.0]]),
            Line(vec![[1.5, 8.2], [8.0, 11.4], [14.5, 8.2]]),
            Line(vec![[1.5, 11.4], [8.0, 14.6], [14.5, 11.4]]),
        ],
        // kalender: meerdere nachten
        Icon::Projects => vec![
            Closed(rounded(1.8, 3.2, 14.2, 14.2, 1.5)),
            Line(vec![[1.8, 6.6], [14.2, 6.6]]),
            Line(vec![[5.0, 1.6], [5.0, 4.4]]),
            Line(vec![[11.0, 1.6], [11.0, 4.4]]),
            Line(vec![[4.6, 9.4], [6.2, 9.4]]),
            Line(vec![[7.2, 9.4], [8.8, 9.4]]),
            Line(vec![[9.8, 9.4], [11.4, 9.4]]),
            Line(vec![[4.6, 11.8], [6.2, 11.8]]),
            Line(vec![[7.2, 11.8], [8.8, 11.8]]),
        ],
        // vier velden die elkaar overlappen
        Icon::Mosaic => vec![
            Closed(rounded(1.6, 1.6, 9.0, 8.2, 1.2)),
            Closed(rounded(7.0, 2.6, 14.4, 9.2, 1.2)),
            Closed(rounded(1.6, 7.0, 9.0, 13.6, 1.2)),
            Closed(rounded(7.0, 8.0, 14.4, 14.6, 1.2)),
        ],
        // twee opnamen achter elkaar met een vinkje: vergelijken en keuren
        Icon::Blink => vec![
            Closed(rounded(4.4, 1.8, 14.4, 9.6, 1.2)),
            Closed(rounded(1.6, 5.2, 11.6, 14.2, 1.2)),
            Line(vec![[4.2, 9.8], [6.0, 11.6], [9.2, 7.8]]),
        ],
        Icon::Combine => vec![Ring([5.8, 8.0], 4.4), Ring([10.2, 8.0], 4.4)],
        Icon::Image => vec![
            Closed(rounded(1.5, 2.5, 14.5, 13.5, 1.5)),
            Line(vec![
                [1.8, 12.0],
                [6.0, 7.8],
                [9.0, 10.8],
                [11.0, 8.8],
                [14.2, 12.0],
            ]),
            Ring([11.0, 5.8], 1.2),
        ],
        Icon::Sliders => {
            let mut v = Vec::new();
            for (y, x) in [(3.5, 10.5), (8.0, 5.0), (12.5, 9.5)] {
                v.push(Line(vec![[1.5, y], [x - 1.8, y]]));
                v.push(Line(vec![[x + 1.8, y], [14.5, y]]));
                v.push(Ring([x, y], 1.6));
            }
            v
        }
        Icon::Auto => {
            let a = arc([8.0, 8.0], 5.8, 200.0, 340.0);
            let b = arc([8.0, 8.0], 5.8, 20.0, 160.0);
            let ta = *a.last().unwrap();
            let tb = *b.last().unwrap();
            vec![
                Line(a),
                arrow_head(ta, 340.0 + 90.0),
                Line(b),
                arrow_head(tb, 160.0 + 90.0),
            ]
        }
        Icon::Settings => {
            let mut v = vec![Ring([8.0, 8.0], 2.2), Ring([8.0, 8.0], 4.8)];
            for i in 0..8 {
                let a = i as f32 * PI / 4.0;
                v.push(Line(vec![
                    [8.0 + 4.8 * a.cos(), 8.0 + 4.8 * a.sin()],
                    [8.0 + 6.8 * a.cos(), 8.0 + 6.8 * a.sin()],
                ]));
            }
            v
        }
        Icon::Eye => {
            let bez = |cy: f32| -> Vec<[f32; 2]> {
                (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        let x = (1.0 - t).powi(2) * 1.2 + 2.0 * (1.0 - t) * t * 8.0 + t * t * 14.8;
                        let y = (1.0 - t).powi(2) * 8.0 + 2.0 * (1.0 - t) * t * cy + t * t * 8.0;
                        [x, y]
                    })
                    .collect()
            };
            vec![Line(bez(1.6)), Line(bez(14.4)), Ring([8.0, 8.0], 2.3)]
        }
        Icon::Info => vec![
            Ring([8.0, 8.0], 6.5),
            Line(vec![[8.0, 7.2], [8.0, 11.5]]),
            Dot([8.0, 4.9], 0.95),
        ],
        Icon::Warning => vec![
            Closed(vec![[8.0, 1.8], [14.8, 13.8], [1.2, 13.8]]),
            Line(vec![[8.0, 6.2], [8.0, 9.6]]),
            Dot([8.0, 11.7], 0.95),
        ],
        Icon::Error => vec![
            Ring([8.0, 8.0], 6.5),
            Line(vec![[5.6, 5.6], [10.4, 10.4]]),
            Line(vec![[10.4, 5.6], [5.6, 10.4]]),
        ],
        Icon::Good => vec![
            Ring([8.0, 8.0], 6.5),
            Line(vec![[5.0, 8.2], [7.2, 10.4], [11.2, 5.8]]),
        ],
        Icon::Plus => vec![
            Line(vec![[8.0, 2.5], [8.0, 13.5]]),
            Line(vec![[2.5, 8.0], [13.5, 8.0]]),
        ],
        Icon::Close => vec![
            Line(vec![[3.5, 3.5], [12.5, 12.5]]),
            Line(vec![[12.5, 3.5], [3.5, 12.5]]),
        ],
        Icon::More => vec![
            Dot([3.5, 8.0], 1.2),
            Dot([8.0, 8.0], 1.2),
            Dot([12.5, 8.0], 1.2),
        ],
        Icon::Copy => vec![
            Closed(rounded(5.5, 5.5, 14.5, 14.5, 1.5)),
            Line(vec![
                [10.5, 5.5],
                [10.5, 1.5],
                [1.5, 1.5],
                [1.5, 10.5],
                [5.5, 10.5],
            ]),
        ],
        Icon::Folder => vec![Closed(vec![
            [1.5, 3.0],
            [6.0, 3.0],
            [7.5, 4.8],
            [14.5, 4.8],
            [14.5, 13.5],
            [1.5, 13.5],
        ])],
        Icon::Up => vec![Line(vec![[3.0, 10.5], [8.0, 5.5], [13.0, 10.5]])],
        Icon::Down => vec![Line(vec![[3.0, 5.5], [8.0, 10.5], [13.0, 5.5]])],
        Icon::Play => vec![Closed(vec![[4.5, 2.5], [13.5, 8.0], [4.5, 13.5]])],
        Icon::Stop => vec![Closed(rounded(3.0, 3.0, 13.0, 13.0, 1.5))],
        Icon::Refresh => {
            let a = arc([8.0, 8.0], 5.6, -60.0, 230.0);
            let tip = *a.first().unwrap();
            vec![Line(a), arrow_head(tip, -60.0 - 90.0)]
        }
        Icon::Trash => vec![
            Line(vec![[2.0, 4.0], [14.0, 4.0]]),
            Line(vec![[6.0, 4.0], [6.5, 2.0], [9.5, 2.0], [10.0, 4.0]]),
            Line(vec![[3.5, 4.0], [4.5, 14.5], [11.5, 14.5], [12.5, 4.0]]),
            Line(vec![[6.8, 7.0], [6.8, 11.5]]),
            Line(vec![[9.2, 7.0], [9.2, 11.5]]),
        ],
        Icon::Check => vec![Line(vec![[2.5, 8.5], [6.2, 12.0], [13.5, 4.0]])],
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

/// Snijpunten van twee cirkels (die elkaar snijden).
fn circle_cross(c0: [f32; 2], r0: f32, c1: [f32; 2], r1: f32) -> ([f32; 2], [f32; 2]) {
    let d = dist(c0, c1);
    let a = (r0 * r0 - r1 * r1 + d * d) / (2.0 * d);
    let h = (r0 * r0 - a * a).max(0.0).sqrt();
    let (ux, uy) = ((c1[0] - c0[0]) / d, (c1[1] - c0[1]) / d);
    let m = [c0[0] + a * ux, c0[1] + a * uy];
    (
        [m[0] - h * uy, m[1] + h * ux],
        [m[0] + h * uy, m[1] - h * ux],
    )
}

/// Rechthoek met afgeronde hoeken als gesloten lijn.
fn rounded(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<[f32; 2]> {
    let mut v = Vec::new();
    v.extend(arc([x1 - r, y0 + r], r, -90.0, 0.0));
    v.extend(arc([x1 - r, y1 - r], r, 0.0, 90.0));
    v.extend(arc([x0 + r, y1 - r], r, 90.0, 180.0));
    v.extend(arc([x0 + r, y0 + r], r, 180.0, 270.0));
    v
}

/// Teken `icon` in `rect` (vierkant; het raster van 16 wordt geschaald).
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, colour: Color32) {
    let s = rect.width().min(rect.height()) / 16.0;
    let o = rect.center() - vec2(8.0, 8.0) * s;
    let at = |q: [f32; 2]| -> Pos2 { pos2(o.x + q[0] * s, o.y + q[1] * s) };
    let stroke = Stroke::new((1.5 * s).max(1.0), colour);
    for prim in prims(icon) {
        match prim {
            Line(pts) => {
                painter.add(Shape::line(pts.into_iter().map(at).collect(), stroke));
            }
            Closed(pts) => {
                painter.add(Shape::closed_line(
                    pts.into_iter().map(at).collect(),
                    stroke,
                ));
            }
            Ring(c, r) => {
                painter.circle_stroke(at(c), r * s, stroke);
            }
            Dot(c, r) => {
                painter.circle_filled(at(c), r * s, colour);
            }
        }
    }
}

/// Icoon als los element van `size` px.
pub fn icon(ui: &mut Ui, icon: Icon, size: f32, colour: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint(ui.painter(), rect, icon, colour);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_stays_on_its_grid() {
        for i in Icon::ALL {
            let ps = prims(i);
            assert!(!ps.is_empty(), "{i:?}");
            let inside =
                |q: &[f32; 2]| (-0.5..=16.5).contains(&q[0]) && (-0.5..=16.5).contains(&q[1]);
            for p in &ps {
                match p {
                    Line(v) | Closed(v) => {
                        assert!(v.len() >= 2, "{i:?}");
                        assert!(v.iter().all(inside), "{i:?}: {v:?}");
                    }
                    Ring(c, r) | Dot(c, r) => {
                        assert!(c[0] - r >= -0.5 && c[0] + r <= 16.5, "{i:?}");
                        assert!(c[1] - r >= -0.5 && c[1] + r <= 16.5, "{i:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn circles_cross_where_expected() {
        let (a, b) = circle_cross([0.0, 0.0], 5.0, [6.0, 0.0], 5.0);
        for q in [a, b] {
            assert!((dist(q, [0.0, 0.0]) - 5.0).abs() < 1e-4);
            assert!((dist(q, [6.0, 0.0]) - 5.0).abs() < 1e-4);
        }
        assert!((a[1] + b[1]).abs() < 1e-4);
    }
}
