//! Mozaïek: gestapelde velden op hun plek aan de hemel leggen en samenvoegen.
//!
//! Het beeldwerk (helderheid gelijktrekken, vloeiend mengen) zit in
//! [`nachtwacht_imaging::mosaic`]; hier wordt bepaald wáár elk paneel ligt:
//!
//! 1. **Plate solving per paneel.** Staat er al een WCS in de header, dan geldt die; anders
//!    wordt het paneel opgelost met de eigen solver.
//! 2. **Eén raakvlak voor het geheel.** Het mozaïek krijgt een eigen TAN-projectie
//!    (gnomonisch, zoals de FITS-WCS van Calabretta & Greisen, A&A 395, 1077, 2002) met het
//!    raakpunt in het midden van alle panelen en de oriëntatie en schaal van het
//!    referentiepaneel. Elk paneel wordt via de hemel naar dat vlak omgerekend, dus de
//!    kromming van de projectie over meerdere graden zit er goed in.
//! 3. **Fijn uitlijnen op sterren.** De WCS van een paneel is op een fractie van een pixel
//!    na goed, maar in de overlap moeten sterren precies samenvallen. Daarom worden, vanaf
//!    het referentiepaneel naar buiten, de sterren van elk volgend paneel gekoppeld aan die
//!    van de al geplaatste panelen en volgt daaruit een kleine gelijkvormige correctie
//!    (verschuiven, draaien, schaal). Gelijkvormig en niet vrijer, omdat de overlap maar een
//!    smalle strook is en een vrijer model daarbuiten zou gaan zwabberen.

use std::path::{Path, PathBuf};

use nachtwacht_i18n::tr;
use nachtwacht_imaging::fits::{self, Header};
use nachtwacht_imaging::image::Image;
use nachtwacht_imaging::mosaic::{self as blend, MapGrid, MosaicOptions, MosaicResult, Panel};
use nachtwacht_imaging::pcc;
use nachtwacht_imaging::register::Affine;
use nachtwacht_imaging::stars::{self, DetectOptions};

use crate::solver::{Hints, PositionHint, ScaleHint, SolveOptions};
use crate::wcs::{radec, unit, Wcs};
use crate::{solve_image, StarCatalog};

/// Grootste mozaïek in pixels (breedte × hoogte); daarboven vragen we om te verkleinen.
pub const MAX_PIXELS: usize = 260_000_000;

#[derive(Debug, Clone)]
pub struct Options {
    /// Schaal van het mozaïek ten opzichte van de panelen (1 = even scherp, 0,5 = half).
    pub scale: f64,
    /// Fijn uitlijnen op sterren in de overlap.
    pub refine: bool,
    /// Een WCS in de header negeren en altijd opnieuw oplossen.
    pub resolve: bool,
    pub blend: MosaicOptions,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            scale: 1.0,
            refine: true,
            resolve: false,
            blend: MosaicOptions::default(),
        }
    }
}

/// Een paneel met zijn plek aan de hemel.
#[derive(Debug, Clone)]
pub struct Placed {
    pub name: String,
    pub path: PathBuf,
    pub wcs: Wcs,
    pub size: (usize, usize),
    /// De WCS kwam uit de header (anders: nu opgelost).
    pub from_header: bool,
    /// Correctie op de WCS-voorspelling in paneelpixels (voorspeld → echt).
    pub refine: Affine,
    /// Sterren waarmee fijn is uitgelijnd (0 = niet gedaan) en hun restfout in pixels.
    pub matched: usize,
    pub rms: f64,
    /// Sterren in mozaïekpixels (voor het uitlijnen van de buren).
    stars: Vec<(f64, f64)>,
}

/// Het raakvlak van het mozaïek.
#[derive(Debug, Clone, Copy)]
pub struct Layout {
    pub wcs: Wcs,
    pub size: (usize, usize),
}

/// Kies raakpunt, oriëntatie, schaal en afmeting voor panelen `(wcs, (breedte, hoogte))`.
pub fn layout(
    panels: &[(Wcs, (usize, usize))],
    reference: usize,
    scale: f64,
) -> Result<Layout, String> {
    if panels.is_empty() {
        return Err(tr!("geen panelen").into());
    }
    let scale = scale.clamp(0.05, 2.0);
    // raakpunt: het gemiddelde van de paneelmiddens op de bol
    let mut v = [0f64; 3];
    for (w, (pw, ph)) in panels {
        let (ra, dec) = w.pixel_to_sky(*pw as f64 / 2.0, *ph as f64 / 2.0);
        let u = unit(ra, dec);
        for k in 0..3 {
            v[k] += u[k];
        }
    }
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if n < 1e-9 {
        return Err(tr!("de panelen liggen over de hele hemel verspreid").into());
    }
    let crval = radec([v[0] / n, v[1] / n, v[2] / n]);
    // oriëntatie en schaal van het referentiepaneel, opnieuw gemeten rond het raakpunt (bij
    // de pool draait het noorden tussen panelen)
    let r = &panels[reference.min(panels.len() - 1)].0;
    let Some((cx, cy)) = r.sky_to_pixel(crval.0, crval.1) else {
        return Err(tr!("het midden van het mozaïek ligt buiten het referentiepaneel").into());
    };
    let probe = Wcs {
        crval,
        crpix: (0.0, 0.0),
        cd: [[1.0, 0.0], [0.0, 1.0]],
    };
    let plane = |x: f64, y: f64| {
        let (ra, dec) = r.pixel_to_sky(x, y);
        probe.sky_to_pixel(ra, dec)
    };
    let (Some(o), Some(px), Some(py)) = (plane(cx, cy), plane(cx + 1.0, cy), plane(cx, cy + 1.0))
    else {
        return Err(tr!("de projectie van het mozaïek lukt niet").into());
    };
    let cd = [
        [(px.0 - o.0) / scale, (py.0 - o.0) / scale],
        [(px.1 - o.1) / scale, (py.1 - o.1) / scale],
    ];
    let mut wcs = Wcs {
        crval,
        crpix: (0.0, 0.0),
        cd,
    };
    // afmeting: alle paneelranden
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for (w, (pw, ph)) in panels {
        for k in 0..=8 {
            let t = k as f64 / 8.0;
            let (fw, fh) = (*pw as f64 - 1.0, *ph as f64 - 1.0);
            for (x, y) in [(t * fw, 0.0), (t * fw, fh), (0.0, t * fh), (fw, t * fh)] {
                let (ra, dec) = w.pixel_to_sky(x, y);
                let Some((mx, my)) = wcs.sky_to_pixel(ra, dec) else {
                    return Err(tr!("de panelen liggen te ver uit elkaar voor één vlak").into());
                };
                x0 = x0.min(mx);
                y0 = y0.min(my);
                x1 = x1.max(mx);
                y1 = y1.max(my);
            }
        }
    }
    wcs.crpix = (-x0.floor(), -y0.floor());
    let size = (
        (x1.ceil() - x0.floor()) as usize + 1,
        (y1.ceil() - y0.floor()) as usize + 1,
    );
    if size.0 * size.1 > MAX_PIXELS {
        return Err(tr!(
            "het mozaïek wordt {a} × {b} pixels; kies een kleinere schaal (bijvoorbeeld 0,5)",
            a = size.0,
            b = size.1
        ));
    }
    Ok(Layout { wcs, size })
}

impl Layout {
    /// Mozaïekpixel → pixel van een paneel volgens zijn WCS.
    fn to_panel(&self, wcs: &Wcs, x: f64, y: f64) -> Option<(f64, f64)> {
        let (ra, dec) = self.wcs.pixel_to_sky(x, y);
        wcs.sky_to_pixel(ra, dec)
    }

    /// Rooster met de afbeelding mozaïek → paneel, met de fijne correctie.
    pub fn map(&self, p: &Placed) -> MapGrid {
        let (wcs, fine) = (p.wcs, p.refine);
        let this = *self;
        MapGrid::from_fn(self.size.0, self.size.1, 32, move |x, y| {
            this.to_panel(&wcs, x, y).map(|(u, v)| fine.apply(u, v))
        })
    }
}

/// Gelijkvormige transformatie (verschuiven, draaien, schaal) met kleinste kwadraten.
fn fit_similar(pairs: &[((f64, f64), (f64, f64))]) -> Option<Affine> {
    if pairs.len() < 2 {
        return None;
    }
    let n = pairs.len() as f64;
    let (mut pc, mut qc) = ((0.0, 0.0), (0.0, 0.0));
    for (p, q) in pairs {
        pc = (pc.0 + p.0 / n, pc.1 + p.1 / n);
        qc = (qc.0 + q.0 / n, qc.1 + q.1 / n);
    }
    let (mut re, mut im, mut den) = (0.0, 0.0, 0.0);
    for (p, q) in pairs {
        let (px, py) = (p.0 - pc.0, p.1 - pc.1);
        let (qx, qy) = (q.0 - qc.0, q.1 - qc.1);
        // conj(p) · q
        re += px * qx + py * qy;
        im += px * qy - py * qx;
        den += px * px + py * py;
    }
    if den < 1e-9 {
        return None;
    }
    let (ar, ai) = (re / den, im / den);
    Some(Affine {
        a: ar,
        b: -ai,
        c: qc.0 - (ar * pc.0 - ai * pc.1),
        d: ai,
        e: ar,
        f: qc.1 - (ai * pc.0 + ar * pc.1),
    })
}

/// Koppel voorspelde posities aan gemeten sterren (dichtstbijzijnde binnen `radius`, elke
/// ster één keer).
fn nearest(
    predicted: &[(f64, f64)],
    measured: &[(f64, f64)],
    model: &Affine,
    radius: f64,
) -> Vec<((f64, f64), (f64, f64))> {
    let mut cand = vec![];
    for (i, p) in predicted.iter().enumerate() {
        let (x, y) = model.apply(p.0, p.1);
        let best = measured
            .iter()
            .enumerate()
            .map(|(k, m)| ((m.0 - x).powi(2) + (m.1 - y).powi(2), k))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, k)) = best.filter(|b| b.0 < radius * radius) {
            cand.push((d, i, k));
        }
    }
    cand.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut used = vec![false; measured.len()];
    let mut out = vec![];
    for (_, i, k) in cand {
        if !used[k] {
            used[k] = true;
            out.push((predicted[i], measured[k]));
        }
    }
    out
}

fn detect(img: &Image) -> Vec<(f64, f64)> {
    let lum = stars::luminance(img);
    let o = DetectOptions {
        max_stars: 1500,
        ..DetectOptions::default()
    };
    stars::detect(&lum, img.width, img.height, &o)
        .iter()
        .map(|s| (s.x as f64, s.y as f64))
        .collect()
}

/// Lijn paneel `k` fijn uit op de sterren (in mozaïekpixels) van de al geplaatste panelen.
fn refine_panel(lay: &Layout, p: &mut Placed, own: &[(f64, f64)], placed: &[(f64, f64)]) {
    let (pw, ph) = (p.size.0 as f64, p.size.1 as f64);
    let predicted: Vec<(f64, f64)> = placed
        .iter()
        .filter_map(|m| lay.to_panel(&p.wcs, m.0, m.1))
        .filter(|q| q.0 > 4.0 && q.1 > 4.0 && q.0 < pw - 4.0 && q.1 < ph - 4.0)
        .collect();
    let mut model = Affine::IDENTITY;
    let mut best: Option<(Affine, usize, f64)> = None;
    for radius in [8.0, 4.0, 2.5] {
        let pairs = nearest(&predicted, own, &model, radius);
        if pairs.len() < 8 {
            break;
        }
        let Some(m) = fit_similar(&pairs) else { break };
        // een correctie van meer dan een paar pixels of procenten is geen fijn uitlijnen meer
        if (m.scale() - 1.0).abs() > 0.02 || m.rotation_deg().abs() > 1.0 {
            break;
        }
        let rms = (pairs
            .iter()
            .map(|(a, b)| {
                let (x, y) = m.apply(a.0, a.1);
                (x - b.0).powi(2) + (y - b.1).powi(2)
            })
            .sum::<f64>()
            / pairs.len() as f64)
            .sqrt();
        model = m;
        best = Some((m, pairs.len(), rms));
    }
    if let Some((m, n, rms)) = best {
        p.refine = m;
        p.matched = n;
        p.rms = rms;
    }
}

/// Sterren van een paneel in mozaïekpixels (via de omgekeerde correctie en de hemel).
fn to_mosaic(lay: &Layout, p: &Placed, own: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let inv = p.refine.inverse().unwrap_or(Affine::IDENTITY);
    own.iter()
        .filter_map(|s| {
            let (u, v) = inv.apply(s.0, s.1);
            let (ra, dec) = p.wcs.pixel_to_sky(u, v);
            lay.wcs.sky_to_pixel(ra, dec)
        })
        .collect()
}

/// Overlappen twee panelen (ruwweg: ligt een rand- of middelpunt van de een in de ander)?
fn overlaps(a: &Placed, b: &Placed) -> bool {
    let inside = |p: &Placed, q: &Placed| {
        let (w, h) = (p.size.0 as f64, p.size.1 as f64);
        (0..=4).any(|i| {
            (0..=4).any(|j| {
                let (ra, dec) = p.wcs.pixel_to_sky(w * i as f64 / 4.0, h * j as f64 / 4.0);
                q.wcs.sky_to_pixel(ra, dec).is_some_and(|(x, y)| {
                    x >= 0.0 && y >= 0.0 && x < q.size.0 as f64 && y < q.size.1 as f64
                })
            })
        })
    };
    inside(a, b) || inside(b, a)
}

/// Uitkomst van [`run`].
#[derive(Debug)]
pub struct Outcome {
    pub result: MosaicResult,
    pub layout: Layout,
    pub panels: Vec<Placed>,
    /// Header voor het resultaat: die van het referentiepaneel met de WCS van het mozaïek.
    pub header: Header,
}

/// Wat [`run`] van de solver nodig heeft.
pub struct Solver<'a> {
    pub catalog: &'a dyn StarCatalog,
    pub hints: Hints,
    pub options: SolveOptions,
}

fn panel_name(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Plaats de panelen (WCS uit de header of nu oplossen), lijn fijn uit en voeg samen.
/// Zonder `solver` moeten alle panelen al een WCS in de header hebben.
pub fn run(
    paths: &[PathBuf],
    solver: Option<&Solver>,
    o: &Options,
    mut progress: impl FnMut(&str),
) -> Result<Outcome, String> {
    if paths.len() < 2 {
        return Err(tr!("minstens twee panelen nodig").into());
    }
    let cancelled = |o: &Options| {
        nachtwacht_imaging::stack::check_cancel(&o.blend.cancel).map_err(|e| e.to_string())
    };
    let mut placed: Vec<Placed> = vec![];
    let mut own_stars: Vec<Vec<(f64, f64)>> = vec![];
    let mut headers = vec![];
    let mut known: Option<(f64, f64, f64)> = None; // ra, dec, schaal van een eerder paneel
    for (k, path) in paths.iter().enumerate() {
        cancelled(o)?;
        let name = panel_name(path);
        progress(&tr!(
            "paneel {a}/{b} ({c}): plek aan de hemel zoeken",
            a = k + 1,
            b = paths.len(),
            c = name
        ));
        let (img, hdr) = fits::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if img.channels == 1 && hdr.get("BAYERPAT").is_some() {
            return Err(tr!(
                "{a} is nog een Bayer-mozaïek; gebruik de gestapelde beelden",
                a = name
            ));
        }
        let header_wcs = if o.resolve {
            None
        } else {
            Wcs::from_header(&hdr)
        };
        let (wcs, from_header) = match header_wcs {
            Some(w) => (w, true),
            None => {
                let Some(s) = solver else {
                    return Err(tr!(
                        "{a} heeft geen WCS in de header en er is geen sterrencatalogus om het op te lossen",
                        a = name
                    ));
                };
                let mut hints = s.hints;
                if let Some((ra, dec)) = pcc::header_center(&hdr) {
                    hints.position = Some(PositionHint {
                        ra_deg: ra,
                        dec_deg: dec,
                        radius_deg: 5.0,
                    });
                } else if let (None, Some((ra, dec, _))) = (hints.position, known) {
                    hints.position = Some(PositionHint {
                        ra_deg: ra,
                        dec_deg: dec,
                        radius_deg: 10.0,
                    });
                }
                if let (Some(f), Some(p)) = pcc::header_optics(&hdr) {
                    hints.scale = Some(ScaleHint::new(pcc::pixel_scale(f, p), 0.05));
                } else if let Some((_, _, sc)) = known {
                    hints.scale = Some(ScaleHint::new(sc, 0.03));
                }
                let sol = solve_image(&img, Some(&hdr), &hints, s.catalog, &s.options)
                    .map_err(|e| tr!("{a}: oplossen lukte niet ({e})", a = name, e = e))?;
                (sol.wcs, false)
            }
        };
        let (ra, dec) = wcs.pixel_to_sky(img.width as f64 / 2.0, img.height as f64 / 2.0);
        known = Some((ra, dec, wcs.scale_arcsec()));
        own_stars.push(if o.refine { detect(&img) } else { vec![] });
        placed.push(Placed {
            name,
            path: path.clone(),
            wcs,
            size: (img.width, img.height),
            from_header,
            refine: Affine::IDENTITY,
            matched: 0,
            rms: 0.0,
            stars: vec![],
        });
        headers.push(hdr);
    }
    // referentie: gevraagd, anders het paneel het dichtst bij het midden van alle panelen
    let all: Vec<_> = placed.iter().map(|p| (p.wcs, p.size)).collect();
    let first = layout(&all, 0, o.scale)?;
    let reference = o
        .blend
        .reference
        .filter(|r| *r < placed.len())
        .unwrap_or_else(|| {
            let (cx, cy) = (first.size.0 as f64 / 2.0, first.size.1 as f64 / 2.0);
            let dist = |p: &Placed| {
                first
                    .to_panel(&p.wcs, cx, cy)
                    .map(|(x, y)| (x - p.size.0 as f64 / 2.0).hypot(y - p.size.1 as f64 / 2.0))
                    .unwrap_or(f64::MAX)
            };
            (0..placed.len())
                .min_by(|a, b| dist(&placed[*a]).total_cmp(&dist(&placed[*b])))
                .unwrap_or(0)
        });
    let lay = layout(&all, reference, o.scale)?;
    // fijn uitlijnen, van de referentie naar buiten
    if o.refine {
        let mut done = vec![false; placed.len()];
        let mut queue = std::collections::VecDeque::from([reference]);
        done[reference] = true;
        placed[reference].stars = to_mosaic(&lay, &placed[reference], &own_stars[reference]);
        while let Some(k) = queue.pop_front() {
            for j in 0..placed.len() {
                if done[j] || !overlaps(&placed[k], &placed[j]) {
                    continue;
                }
                cancelled(o)?;
                progress(&tr!("{a}: fijn uitlijnen op sterren", a = placed[j].name));
                let pool: Vec<(f64, f64)> = placed
                    .iter()
                    .zip(&done)
                    .filter(|(_, d)| **d)
                    .flat_map(|(p, _)| p.stars.iter().copied())
                    .collect();
                let mut p = placed[j].clone();
                refine_panel(&lay, &mut p, &own_stars[j], &pool);
                p.stars = to_mosaic(&lay, &p, &own_stars[j]);
                placed[j] = p;
                done[j] = true;
                queue.push_back(j);
            }
        }
    }
    let panels: Vec<Panel> = placed
        .iter()
        .map(|p| Panel {
            name: p.name.clone(),
            source: blend::Source::File(p.path.clone()),
            map: lay.map(p),
        })
        .collect();
    let mut bo = o.blend.clone();
    bo.reference = Some(reference);
    let mut result =
        blend::build(&panels, lay.size, &bo, &mut progress).map_err(|e| e.to_string())?;
    if o.refine {
        for p in placed
            .iter()
            .enumerate()
            .filter(|(k, p)| *k != reference && p.matched == 0)
        {
            result.notes.push(tr!(
                "{a}: te weinig gezamenlijke sterren om fijn uit te lijnen; geplaatst op de plate solve alleen",
                a = p.1.name
            ));
        }
    }
    let mut header = headers.swap_remove(reference);
    lay.wcs.write_to(&mut header);
    header.set("IMAGETYP", "Mosaic");
    header.set("NPANELS", placed.len().to_string());
    Ok(Outcome {
        result,
        layout: lay,
        panels: placed,
        header,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sterren en een nevel, vastgelegd aan de hemel.
    fn scene() -> Vec<(f64, f64, f32)> {
        let mut x = 88172645463325252u64;
        let mut rnd = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x % 1_000_000) as f64 / 1e6
        };
        (0..900)
            .map(|_| {
                (
                    83.0 + (rnd() - 0.5) * 3.2,
                    22.0 + (rnd() - 0.5) * 2.4,
                    0.15 + 0.8 * rnd() as f32,
                )
            })
            .collect()
    }

    fn render(wcs: &Wcs, (w, h): (usize, usize), gain: f32, sky: f32) -> Image {
        let mut img = Image::from_fn(w, h, 1, |x, y, _| {
            let (ra, dec) = wcs.pixel_to_sky(x as f64, y as f64);
            // nevel: aan de hemel vast
            let d2 = ((ra - 83.0) * 22f64.to_radians().cos()).powi(2) + (dec - 22.0).powi(2);
            (0.2 * (-d2 / 0.18).exp()) as f32
        });
        for (ra, dec, amp) in scene() {
            if let Some((x, y)) = wcs.sky_to_pixel(ra, dec) {
                if x > 3.0 && y > 3.0 && x < w as f64 - 4.0 && y < h as f64 - 4.0 {
                    stars::add_gaussian(img.plane_mut(0), w, h, x as f32, y as f32, amp, 2.6);
                }
            }
        }
        for v in img.data.iter_mut() {
            *v = *v * gain + sky;
        }
        img
    }

    fn panel_wcs(ra: f64, dec: f64, rot_deg: f64, (w, h): (usize, usize)) -> Wcs {
        let s = 6.0 / 3600.0; // 6″ per pixel
        let (sn, cs) = rot_deg.to_radians().sin_cos();
        Wcs {
            crval: (ra, dec),
            crpix: (w as f64 / 2.0, h as f64 / 2.0),
            cd: [[-s * cs, s * sn], [-s * sn, -s * cs]],
        }
    }

    #[test]
    fn panels_with_header_wcs_are_placed_refined_and_blended() {
        let dir = tempfile::tempdir().unwrap();
        let size = (640usize, 480usize);
        let centres = [
            (82.55, 22.3, 0.5),
            (83.45, 22.32, -0.8),
            (82.57, 21.68, 0.2),
            (83.47, 21.7, 1.1),
        ];
        let mut paths = vec![];
        let mut truth = vec![];
        for (k, (ra, dec, rot)) in centres.iter().enumerate() {
            let wcs = panel_wcs(*ra, *dec, *rot, size);
            let img = render(&wcs, size, 1.0 - 0.07 * k as f32, 0.05 + 0.01 * k as f32);
            // paneel 2 krijgt een WCS die 3 px naast de waarheid ligt: fijn uitlijnen lost dat op
            let mut written = wcs;
            if k == 1 {
                written.crpix = (written.crpix.0 + 3.0, written.crpix.1 - 2.0);
            }
            let mut h = Header::default();
            written.write_to(&mut h);
            let p = dir.path().join(format!("paneel{}.fits", k + 1));
            fits::write(&p, &img, Some(&h)).unwrap();
            paths.push(p);
            truth.push(wcs);
        }
        let o = Options {
            blend: MosaicOptions {
                reference: Some(0),
                ..Default::default()
            },
            ..Default::default()
        };
        let out = run(&paths, None, &o, |_| {}).unwrap();
        let (w, h) = out.layout.size;
        assert!(w > 1000 && h > 700 && w < 1400 && h < 1000, "{w}×{h}");
        assert!(out.result.coverage > 0.85);
        // paneel 2: de WCS voorspelt 3 px te ver naar rechts en 2 px te hoog; de correctie
        // haalt dat terug
        let p = &out.panels[1];
        assert!(p.matched >= 8, "{p:?}");
        assert!(
            (p.refine.c + 3.0).abs() < 0.4 && (p.refine.f - 2.0).abs() < 0.4,
            "{:?}",
            p.refine
        );
        assert!(p.rms < 0.5);
        // sterren staan waar de hemel ze heeft, ook in de overlap: vergelijk met een
        // rechtstreeks getekend mozaïek in de helderheid van het referentiepaneel
        let direct = render(&out.layout.wcs, (w, h), 1.0, 0.05);
        let (mut err, mut cnt) = (0f64, 0usize);
        for y in (8..h - 8).step_by(3) {
            for x in (8..w - 8).step_by(3) {
                let v = out.result.image.get(x, y, 0);
                if v != 0.0 {
                    err += (v - direct.get(x, y, 0)).abs() as f64;
                    cnt += 1;
                }
            }
        }
        assert!(cnt > 50_000);
        assert!(
            err / (cnt as f64) < 0.006,
            "gemiddelde afwijking {}",
            err / cnt as f64
        );
        // de header van het resultaat draagt de WCS van het mozaïek
        let back = Wcs::from_header(&out.header).unwrap();
        let (ra, dec) = back.pixel_to_sky(w as f64 / 2.0, h as f64 / 2.0);
        assert!(
            (ra - 83.0).abs() < 0.2 && (dec - 22.0).abs() < 0.2,
            "{ra} {dec}"
        );
        // zonder WCS en zonder solver: een duidelijke fout
        let bare = dir.path().join("kaal.fits");
        fits::write(&bare, &Image::new(64, 64, 1), None).unwrap();
        let e = run(&[paths[0].clone(), bare], None, &o, |_| {}).unwrap_err();
        assert!(e.contains("WCS"), "{e}");
    }

    #[test]
    fn similarity_fit_recovers_shift_rotation_and_scale() {
        let (s, c) = 0.3f64.to_radians().sin_cos();
        let t = Affine {
            a: 1.002 * c,
            b: -1.002 * s,
            c: 2.5,
            d: 1.002 * s,
            e: 1.002 * c,
            f: -1.5,
        };
        let pairs: Vec<_> = [(10.0, 20.0), (400.0, 50.0), (120.0, 300.0), (380.0, 280.0)]
            .iter()
            .map(|p| (*p, t.apply(p.0, p.1)))
            .collect();
        let f = fit_similar(&pairs).unwrap();
        assert!((f.a - t.a).abs() < 1e-9 && (f.d - t.d).abs() < 1e-9);
        assert!((f.c - t.c).abs() < 1e-6 && (f.f - t.f).abs() < 1e-6);
    }
}
