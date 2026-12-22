//! Het opbouwen van een simulatorbeeld: welke sterren waar vallen (TAN-projectie met de
//! werkelijke richting, J2000 → JNow per ster), hoe helder en hoe scherp, plus achtergrond,
//! donkerstroom en hete pixels. Het tekenen zelf staat in [`super::render`].

use std::f64::consts::PI;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem::{self, Equatorial};

use super::render::{self, Disk, RenderJob, Spot};
use super::{scene, sky, stars_in_cone, ExpState, SimConfig, ARCSEC_PER_RAD, ISO, ZERO_POINT_E};
use crate::{Frame, SensorType};

pub(super) struct FrameMeta {
    pub(super) start: DateTime<Utc>,
    pub(super) cfg: SimConfig,
    pub(super) hot: Arc<Vec<(u32, u32, f32)>>,
}

pub(super) struct JobInput {
    pub(super) e: ExpState,
    pub(super) t_mid: DateTime<Utc>,
    pub(super) filter_name: Option<String>,
    pub(super) best_focus: f64,
    /// Helderheid van het flat-field midden in de belichting (zie [`super::SimFlat`]).
    pub(super) flat_e_per_s: Option<f64>,
}

/// Doorlaat van een filter per kleurkanaal (R, G, B).
pub(super) fn filter_rgb(name: Option<&str>) -> [f64; 3] {
    match name.map(|n| n.to_ascii_uppercase()).as_deref() {
        Some("R") | Some("RED") => [0.95, 0.06, 0.0],
        Some("G") | Some("GREEN") => [0.05, 0.95, 0.05],
        Some("B") | Some("BLUE") => [0.0, 0.06, 0.95],
        Some("HA") | Some("H-ALPHA") | Some("HALPHA") => [0.08, 0.0, 0.0],
        Some("OIII") | Some("O3") => [0.0, 0.05, 0.04],
        Some("SII") | Some("S2") => [0.07, 0.0, 0.0],
        _ => [1.0, 1.0, 1.0],
    }
}

/// Verdeling van het licht van een ster over R, G, B (som 1) uit de kleurindex.
pub(super) fn star_rgb(bv: f64) -> [f64; 3] {
    let t = bv.clamp(-0.3, 2.0) - 0.65;
    let r = (0.33 + 0.12 * t).max(0.02);
    let b = (0.33 - 0.14 * t).max(0.02);
    [r, (1.0 - r - b).max(0.02), b]
}

pub(super) fn weights(rgb: [f64; 3], filt: [f64; 3], bayer: bool) -> [f32; 3] {
    let w = [rgb[0] * filt[0], rgb[1] * filt[1], rgb[2] * filt[2]];
    if bayer {
        [w[0] as f32, w[1] as f32, w[2] as f32]
    } else {
        let m = (w[0] + w[1] + w[2]) as f32;
        [m; 3]
    }
}

/// Gnomonische (TAN) projectie: standaardcoördinaten van (ra, dec) rond het midden, gedraaid
/// naar beeldassen (rechts, boven) in radialen. `None` achter het raakvlak.
pub(crate) fn project(c_ra: f64, c_dec: f64, rot: f64, ra: f64, dec: f64) -> Option<(f64, f64)> {
    let (a0, d0, a, d) = (
        c_ra * PI / 180.0,
        c_dec * PI / 180.0,
        ra * PI / 180.0,
        dec * PI / 180.0,
    );
    let da = a - a0;
    let den = d.sin() * d0.sin() + d.cos() * d0.cos() * da.cos();
    if den <= 1e-6 {
        return None;
    }
    let xi = d.cos() * da.sin() / den;
    let eta = (d.sin() * d0.cos() - d.cos() * d0.sin() * da.cos()) / den;
    let (s, c) = (rot * PI / 180.0).sin_cos();
    // boven = (sin ρ, cos ρ), rechts = (−cos ρ, sin ρ) in (ξ oost, η noord)
    Some((-xi * c + eta * s, xi * s + eta * c))
}

pub(super) fn ang_sep(ra1: f64, dec1: f64, ra2: f64, dec2: f64) -> f64 {
    ephem::separation(
        Equatorial {
            ra: ra1,
            dec: dec1,
            dist_km: 0.0,
        },
        Equatorial {
            ra: ra2,
            dec: dec2,
            dist_km: 0.0,
        },
    )
}

/// ISO → (elektronen per ADU, uitleesruis in elektronen).
pub(super) fn iso_model(iso: u32) -> (f64, f64) {
    let f = 100.0 / iso as f64;
    (5.7 * f, 2.5 + 30.0 * f)
}

pub(super) fn build_frame(job: JobInput, meta: FrameMeta) -> Frame {
    let e = &job.e;
    let cfg = &meta.cfg;
    let b = e.bin;
    let (ox, oy, sw, sh) = e.subframe;
    let (w, h) = ((sw / b) as usize, (sh / b) as usize);
    let bayer = cfg.color && b == 1;
    let pix_rad = cfg.pixel_um / cfg.focal_length_mm * 1e-3;
    let pix_arcsec = pix_rad * ARCSEC_PER_RAD;
    let (cx, cy) = (
        (cfg.sensor_width as f64 - 1.0) / 2.0,
        (cfg.sensor_height as f64 - 1.0) / 2.0,
    );
    let bf = b as f64;
    let to_out = |u: f64, v: f64| {
        (
            (u - ox as f64 + 0.5) / bf - 0.5,
            (v - oy as f64 + 0.5) / bf - 0.5,
        )
    };
    let (gain_e, rn) = iso_model(ISO[e.gain]);
    let filt = filter_rgb(job.filter_name.as_deref());
    let area_cm2 = PI * (cfg.aperture_mm / 20.0).powi(2);
    let photons_mag0 = ZERO_POINT_E * area_cm2;
    let cloud = e.clouds.clamp(0.0, 1.0);

    let mut spots = Vec::new();
    let mut disks = Vec::new();
    let mut sky_e = [0.0; 3];
    let mut flat = None;
    let mut glow = None;
    // vignettering en stof zitten in de telescoop: in flats en in gewone opnames op dezelfde plek
    let shade = |vignetting: f64, n: usize, e: [f64; 3]| {
        let mut rng = sky::Rng::new(sky::mix(cfg.seed ^ 0xD057));
        let dust = (0..n)
            .map(|_| {
                let (x, y) = (
                    rng.f64() * cfg.sensor_width as f64,
                    rng.f64() * cfg.sensor_height as f64,
                );
                let r = 18.0 + 30.0 * rng.f64();
                let (ox, oy) = to_out(x, y);
                (ox, oy, r / bf, 0.45 * r / bf, 0.03 + 0.05 * rng.f64())
            })
            .collect();
        render::FlatJob {
            e,
            centre: to_out(cx, cy),
            radius: cx.hypot(cy) / bf,
            vignetting: vignetting.clamp(0.0, 0.95),
            dust,
        }
    };
    if let (true, Some(f), Some(rate)) = (e.light, cfg.flat.as_ref(), job.flat_e_per_s) {
        // een paneel (of T-shirt, of de schemerhemel) voor de opening: geen sterren
        let wv = weights(f.tint, filt, bayer);
        let k = rate * e.seconds * bf * bf;
        flat = Some(shade(
            f.vignetting,
            f.dust,
            [k * wv[0] as f64, k * wv[1] as f64, k * wv[2] as f64],
        ));
    } else if e.light {
        // hemelachtergrond: licht van lichtvervuiling, oranje getint; wolken kaatsen het terug
        let sky_px = photons_mag0
            * 10f64.powf(-0.4 * e.sky_mag)
            * pix_arcsec
            * pix_arcsec
            * e.seconds
            * bf
            * bf
            * (1.0 + 0.6 * cloud);
        let sw_ = weights([0.42, 0.36, 0.22], filt, bayer);
        sky_e = [
            sky_px * sw_[0] as f64,
            sky_px * sw_[1] as f64,
            sky_px * sw_[2] as f64,
        ];

        let c0 = e.track[0];
        let extent = e
            .track
            .iter()
            .map(|p| ang_sep(c0.ra, c0.dec, p.ra, p.dec))
            .fold(0.0, f64::max);
        let half_diag = (cx.hypot(cy) + 2.0) * pix_rad * 180.0 / PI;
        if extent < 10.0 {
            let (c_ra2000_h, c_dec2000) =
                crate::manager::jnow_to_j2000(c0.ra / 15.0, c0.dec, job.t_mid);
            let (c_ra2000, radius) = (c_ra2000_h * 15.0, half_diag + extent + 0.05);
            let stars = match &cfg.sky {
                Some(s) => s.0.stars(c_ra2000, c_dec2000, radius),
                None => stars_in_cone(c_ra2000, c_dec2000, radius),
            };
            if let Some(g) = cfg
                .sky
                .as_ref()
                .and_then(|s| s.0.glow(c_ra2000, c_dec2000, radius))
            {
                // elektronen per pixel bij de helderheid van GLOW_MAG
                let e1 = photons_mag0
                    * 10f64.powf(-0.4 * super::GLOW_MAG)
                    * (pix_arcsec * bf).powi(2)
                    * e.seconds
                    * (1.0 - cloud);
                let wg = weights([1.0 / 3.0; 3], filt, bayer);
                glow = scene::GlowJob::place(
                    g,
                    (c0.ra, c0.dec, c0.rot),
                    job.t_mid,
                    |r, up| to_out(cx + r / pix_rad, cy - up / pix_rad),
                    wg.map(|w| e1 as f32 * w),
                );
            }
            // verschuiving van het brandpunt (µm, met teken) en de vlek van de opening
            let shift_um = (e.focus_real - job.best_focus) * cfg.focus_step_um;
            let defocus_um = shift_um.abs() / (cfg.focal_length_mm / cfg.aperture_mm);
            let defocus_arcsec = defocus_um * 1e-3 / cfg.focal_length_mm * ARCSEC_PER_RAD;
            let fwhm = (e.seeing * e.seeing + defocus_arcsec * defocus_arcsec).sqrt();
            let sigma = fwhm / 2.3548 / pix_arcsec / bf;
            let seeing_sigma = e.seeing / 2.3548 / pix_arcsec / bf;
            let disk_r = defocus_um / 2.0 / (cfg.pixel_um * bf);
            let as_disk = cfg.realistic_defocus && disk_r > 0.75 * seeing_sigma;
            let margin = 30.0 + 4.0 * sigma.max(disk_r);
            let mut bright: Vec<(f64, f64, f64, [f32; 3])> = Vec::new();
            let mut path: Vec<(f64, f64)> = Vec::with_capacity(e.track.len());
            for s in stars {
                let ap = ephem::apparent_place(s.ra_deg, s.dec_deg, job.t_mid);
                path.clear();
                for p in &e.track {
                    if let Some((r, up)) = project(p.ra, p.dec, p.rot, ap.ra, ap.dec) {
                        let (x, y) = to_out(cx + r / pix_rad, cy - up / pix_rad);
                        path.push((x, y));
                    }
                }
                if path.is_empty()
                    || path.iter().all(|&(x, y)| {
                        x < -margin || y < -margin || x > w as f64 + margin || y > h as f64 + margin
                    })
                {
                    continue;
                }
                let flux = photons_mag0 * 10f64.powf(-0.4 * s.mag) * e.seconds * (1.0 - cloud);
                let wt = weights(star_rgb(s.bv), filt, bayer);
                let still = path
                    .windows(2)
                    .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
                    .sum::<f64>()
                    < 0.5;
                if as_disk && still {
                    disks.push(Disk {
                        x: path[0].0,
                        y: path[0].1,
                        flux,
                        r_out: disk_r,
                        r_in: disk_r * cfg.obstruction.clamp(0.0, 0.9),
                        sigma: seeing_sigma,
                        w: wt,
                    });
                } else {
                    push_path(
                        &mut spots,
                        &path,
                        flux,
                        if as_disk {
                            seeing_sigma.max(disk_r * 0.7)
                        } else {
                            sigma
                        },
                        wt,
                    );
                }
                let (x0, y0) = path[0];
                if still && x0 >= 0.0 && y0 >= 0.0 && x0 < w as f64 && y0 < h as f64 {
                    bright.push((x0, y0, flux, wt));
                }
            }
            if let Some(mask) = cfg.bahtinov {
                bright.sort_by(|a, b| b.2.total_cmp(&a.2));
                for &(x, y, flux, wt) in bright.iter().take(mask.stars) {
                    bahtinov_spikes(
                        &mut spots,
                        (x, y),
                        flux,
                        wt,
                        &mask,
                        shift_um,
                        cfg,
                        cfg.pixel_um * bf,
                        seeing_sigma.max(0.4),
                    );
                }
            }
        }
    }

    let dark_rate = 0.05 * 2f64.powf((e.temperature - 20.0) / 6.0);
    let hot_scale = e.seconds * 2f64.powf((e.temperature - 20.0) / 6.0);
    let hot = meta
        .hot
        .iter()
        .filter(|&&(x, y, _)| {
            x >= ox && y >= oy && x < ox + (w as u32) * b && y < oy + (h as u32) * b
        })
        .map(|&(x, y, r)| {
            (
                ((x - ox) / b) as usize,
                ((y - oy) / b) as usize,
                r as f64 * hot_scale,
            )
        })
        .collect();
    let job_r = RenderJob {
        width: w,
        height: h,
        spots,
        disks,
        sky_e,
        dark_e: dark_rate * e.seconds * bf * bf,
        hot,
        bias_adu: cfg.bias_adu as f64,
        gain_e_per_adu: gain_e,
        read_noise_e: rn,
        max_adu: cfg.max_adu,
        bayer: bayer.then_some(((ox & 1) as u8, (oy & 1) as u8)),
        seed: sky::mix(cfg.seed.wrapping_mul(0x1000_0000_01B3) ^ e.frame_no),
        shade: cfg
            .shading
            .filter(|_| flat.is_none() && e.light)
            .map(|(v, n)| shade(v, n, [0.0; 3])),
        flat,
        glow,
    };
    let data = render::render(&job_r);
    Frame {
        width: w as u32,
        height: h as u32,
        channels: 1,
        data,
        sensor: if bayer {
            SensorType::Rggb
        } else {
            SensorType::Mono
        },
        bayer_offset: if bayer {
            ((ox & 1) as u8, (oy & 1) as u8)
        } else {
            (0, 0)
        },
        exposure_s: e.seconds,
        start: meta.start,
        light: e.light,
        bin: b as u8,
        gain: Some(e.gain as i32),
        offset: None,
        temperature_c: Some(e.temperature),
        pixel_um: (cfg.pixel_um * bf, cfg.pixel_um * bf),
        camera_name: cfg.camera_name.clone(),
        raw_file: None,
    }
}

/// Een ster langs een pad (spoor) als reeks vlekjes; één punt is een gewone ster.
pub(super) fn push_path(
    spots: &mut Vec<Spot>,
    path: &[(f64, f64)],
    flux: f64,
    sigma: f64,
    w: [f32; 3],
) {
    let len: f64 = path
        .windows(2)
        .map(|p| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1))
        .sum();
    if len < 0.05 * sigma.max(0.3) {
        spots.push(Spot {
            x: path[0].0,
            y: path[0].1,
            flux,
            sigma,
            w,
        });
        return;
    }
    let n = ((len / (0.5 * sigma.max(0.3))).ceil() as usize).clamp(2, 400);
    let f = flux / n as f64;
    let step = len / (n - 1) as f64;
    let mut seg = 0;
    let mut seg_start = 0.0;
    for k in 0..n {
        let s = k as f64 * step;
        while seg + 2 < path.len() {
            let l = (path[seg + 1].0 - path[seg].0).hypot(path[seg + 1].1 - path[seg].1);
            if seg_start + l >= s {
                break;
            }
            seg_start += l;
            seg += 1;
        }
        let (a, bb) = (path[seg], path[(seg + 1).min(path.len() - 1)]);
        let l = (bb.0 - a.0).hypot(bb.1 - a.1);
        let fr = if l > 0.0 {
            ((s - seg_start) / l).clamp(0.0, 1.0)
        } else {
            0.0
        };
        spots.push(Spot {
            x: a.0 + (bb.0 - a.0) * fr,
            y: a.1 + (bb.1 - a.1) * fr,
            flux: f,
            sigma,
            w,
        });
    }
}

/// Diffractiestrepen van een Bahtinov-masker rond een ster op (x, y). Elk rooster geeft een
/// streep door het beeld van zijn deel van de opening: bij een verschuiving δ van het
/// brandpunt ligt dat op −c·δ/f (c = zwaartepunt van het deel in de opening). Middelste
/// rooster in de halve schijf (zwaartepunt 4R/(3π) van het midden), de schuine in de twee
/// kwarten van de andere helft (zwaartepunt (±4R/(3π), 4R/(3π))). Zie `focus::bahtinov`.
#[allow(clippy::too_many_arguments)]
fn bahtinov_spikes(
    spots: &mut Vec<Spot>,
    c: (f64, f64),
    flux: f64,
    w: [f32; 3],
    mask: &super::SimBahtinov,
    shift_um: f64,
    cfg: &SimConfig,
    pixel_um: f64,
    sigma: f64,
) {
    let rad = |d: f64| d.to_radians();
    let a_mm = 4.0 * (cfg.aperture_mm / 2.0) / (3.0 * PI);
    let th = rad(mask.angle_deg);
    let rot = rad(mask.rotation_deg);
    let (rs, rc) = rot.sin_cos();
    let turn = |v: (f64, f64)| (v.0 * rc - v.1 * rs, v.0 * rs + v.1 * rc);
    // (richting in het maskerstelsel, zwaartepunt van het roosterdeel in mm)
    let parts = [
        ((1.0, 0.0), (0.0, -a_mm)),
        ((th.cos(), th.sin()), (-a_mm, a_mm)),
        ((th.cos(), -th.sin()), (a_mm, a_mm)),
    ];
    let len = 140.0f64;
    let step = (0.5 * sigma).max(0.25);
    let n = (2.0 * len / step) as usize;
    // een masker houdt ongeveer de helft tegen; de eerste orden van de roosters dragen samen
    // een flink deel van de rest: elke streep ~8 % van de sterflux
    let per_line = flux * 0.08;
    for (dir, cen) in parts {
        let d = turn(dir);
        let cc = turn(cen);
        let nrm = (-d.1, d.0);
        // verschuiving loodrecht op de streep, µm in het brandvlak → pixels
        let off_um = -shift_um * (nrm.0 * cc.0 + nrm.1 * cc.1) / cfg.focal_length_mm;
        let off = off_um / pixel_um;
        let base = (c.0 + nrm.0 * off, c.1 + nrm.1 * off);
        let norm: f64 = (0..=n)
            .map(|i| (-(i as f64 * step - len).abs() / 35.0).exp())
            .sum();
        for i in 0..=n {
            let t = i as f64 * step - len;
            if t.abs() < 2.0 * sigma {
                continue;
            }
            spots.push(Spot {
                x: base.0 + d.0 * t,
                y: base.1 + d.1 * t,
                flux: per_line * (-t.abs() / 35.0).exp() / norm,
                sigma,
                w,
            });
        }
    }
}
