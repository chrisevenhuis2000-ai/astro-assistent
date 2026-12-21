//! Rekenwerk van de pooluitlijning, zonder apparaten: van opgeloste opnames naar de werkelijke
//! draaias van de montering, de fout ten opzichte van de (schijnbare) pool en het bijhouden
//! van die fout terwijl iemand aan de knoppen draait. Afleiding en bronnen: zie
//! `docs/nightgazer/algoritmen.md#pooluitlijning`.
//!
//! Stelsels (alle vectoren eenheidsvectoren):
//! - **equatoriaal van de plek**: x naar (uurhoek 0, declinatie 0), y naar het westen (uurhoek
//!   90°), z naar de ware noordpool van de datum. Vast aan de aarde: een ster draait er met de
//!   siderische snelheid om z.
//! - **lokaal** (noord, oost, zenit): dezelfde ruimte gezien vanaf de plek; hierin liggen de
//!   knoppen (azimut om het zenit, hoogte om de oost-westlijn) en de refractie.

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem::{self, DEG};

use crate::coords;

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];

/// Boogseconden per radiaal.
pub const ARCSEC: f64 = 206_264.806;
/// Draaisnelheid van de hemel (graden per seconde zonnetijd).
pub const SIDEREAL_DEG_S: f64 = 360.985_647_366_29 / 86_400.0;

// ───────────────────────────── vectoren ─────────────────────────────

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n > 0.0 {
        scale(a, 1.0 / n)
    } else {
        a
    }
}

/// Hoek tussen twee vectoren in radialen (nauwkeurig bij kleine hoeken).
pub fn angle(a: V3, b: V3) -> f64 {
    norm(cross(a, b)).atan2(dot(a, b))
}

pub fn mat_vec(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

pub fn mat_mul(a: &M3, b: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, x) in row.iter_mut().enumerate() {
            *x = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

pub fn transpose(a: &M3) -> M3 {
    let mut r = [[0.0; 3]; 3];
    for (i, row) in a.iter().enumerate() {
        for (j, x) in row.iter().enumerate() {
            r[j][i] = *x;
        }
    }
    r
}

/// Draaiing over de hoek |w| (radialen) om de as w (Rodrigues).
pub fn rot_vec(w: V3) -> M3 {
    let th = norm(w);
    if th < 1e-15 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let k = scale(w, 1.0 / th);
    let (s, c) = th.sin_cos();
    let t = 1.0 - c;
    [
        [
            c + k[0] * k[0] * t,
            k[0] * k[1] * t - k[2] * s,
            k[0] * k[2] * t + k[1] * s,
        ],
        [
            k[1] * k[0] * t + k[2] * s,
            c + k[1] * k[1] * t,
            k[1] * k[2] * t - k[0] * s,
        ],
        [
            k[2] * k[0] * t - k[1] * s,
            k[2] * k[1] * t + k[0] * s,
            c + k[2] * k[2] * t,
        ],
    ]
}

/// De draaivector van een rotatiematrix (as × hoek), voor hoeken tot bijna 180°.
pub fn log_rot(m: &M3) -> V3 {
    let v = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1]];
    let s = norm(v) / 2.0;
    let c = ((m[0][0] + m[1][1] + m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0);
    let th = s.atan2(c);
    if s < 1e-12 {
        return scale(v, 0.5);
    }
    scale(v, th / (2.0 * s))
}

// ───────────────────────────── stelsels ─────────────────────────────

/// (uurhoek, declinatie) in graden → vector in het equatoriale stelsel van de plek.
pub fn hadec_vec(ha_deg: f64, dec_deg: f64) -> V3 {
    let (h, d) = (ha_deg * DEG, dec_deg * DEG);
    [d.cos() * h.cos(), d.cos() * h.sin(), d.sin()]
}

/// Vector → (uurhoek, declinatie) in graden.
pub fn vec_hadec(v: V3) -> (f64, f64) {
    let n = norm(v);
    (
        v[1].atan2(v[0]) / DEG,
        (v[2] / n).clamp(-1.0, 1.0).asin() / DEG,
    )
}

/// Equatoriaal (van de plek) → lokaal (noord, oost, zenit) op breedte `lat`.
pub fn eq_to_local(v: V3, lat_deg: f64) -> V3 {
    let (s, c) = (lat_deg * DEG).sin_cos();
    [-s * v[0] + c * v[2], -v[1], c * v[0] + s * v[2]]
}

/// Lokaal → equatoriaal (de matrix is zijn eigen inverse).
pub fn local_to_eq(h: V3, lat_deg: f64) -> V3 {
    eq_to_local(h, lat_deg)
}

/// Lokaal → (hoogte, azimut) in graden; azimut van noord via oost.
pub fn alt_az(h: V3) -> (f64, f64) {
    let n = norm(h);
    (
        (h[2] / n).clamp(-1.0, 1.0).asin() / DEG,
        h[1].atan2(h[0]).rem_euclid(std::f64::consts::TAU) / DEG,
    )
}

/// (hoogte, azimut) in graden → lokaal.
pub fn from_alt_az(alt_deg: f64, az_deg: f64) -> V3 {
    let (a, z) = (alt_deg * DEG, az_deg * DEG);
    [a.cos() * z.cos(), a.cos() * z.sin(), a.sin()]
}

/// Lokaal oost.
pub const EAST: V3 = [0.0, 1.0, 0.0];
/// Lokaal zenit.
pub const ZENITH: V3 = [0.0, 0.0, 1.0];

// ───────────────────────────── plek en lucht ─────────────────────────────

/// Waar de montering staat, en of de refractie meetelt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolarSite {
    pub lat_deg: f64,
    pub lon_deg: f64,
    /// (luchtdruk hPa, temperatuur °C) om met refractie te rekenen; `None` = zonder.
    pub refraction: Option<(f64, f64)>,
}

impl PolarSite {
    /// Noordelijk halfrond (dan is de zichtbare pool de noordpool).
    pub fn north(&self) -> bool {
        self.lat_deg >= 0.0
    }

    /// Van een ware richting (lokaal) naar waar hij te zien is (refractie erbij).
    pub fn apparent(&self, h: V3) -> V3 {
        match self.refraction {
            None => h,
            Some((p, t)) => {
                let (alt, az) = alt_az(h);
                from_alt_az(ephem::apparent_altitude(alt, p, t), az)
            }
        }
    }

    /// Ware noordpool van de datum (lokaal): op hoogte = breedte, recht naar het noorden.
    pub fn true_north_pole(&self) -> V3 {
        eq_to_local([0.0, 0.0, 1.0], self.lat_deg)
    }

    /// De pool waar de uuras naartoe moet wijzen: de zichtbare (ware) pool van de datum, met
    /// refractie op de plek waar hij te zien is.
    pub fn target_pole(&self) -> V3 {
        let p = self.true_north_pole();
        let p = if self.north() { p } else { scale(p, -1.0) };
        self.apparent(p)
    }

    /// Een J2000-positie op tijdstip `t` als schijnbare richting (lokaal, met refractie als
    /// die aan staat).
    pub fn local_from_j2000(&self, ra_deg: f64, dec_deg: f64, t: DateTime<Utc>) -> V3 {
        let (ra, dec) = coords::j2000_to_jnow(ra_deg, dec_deg, t);
        let ha = ephem::last_deg(t, self.lon_deg) - ra;
        self.apparent(eq_to_local(hadec_vec(ha, dec), self.lat_deg))
    }
}

// ───────────────────────────── waarnemingen ─────────────────────────────

/// Eén opgeloste opname: het midden en een punt recht "boven" in het beeld (J2000), met hoe
/// nauwkeurig de oplossing is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolarFrame {
    /// Midden van de belichting.
    pub time: DateTime<Utc>,
    pub centre: (f64, f64),
    pub up: (f64, f64),
    /// Onzekerheid van de plaats van het midden (boogseconden).
    pub sigma_pos_arcsec: f64,
    /// Onzekerheid van de draaiing van het beeld om de kijkrichting (boogseconden hoek).
    pub sigma_roll_arcsec: f64,
}

impl PolarFrame {
    /// Uit een oplossing: midden, een punt een kwart beeldhoogte boven het midden, en de
    /// onzekerheden uit de restafwijking en het aantal gekoppelde sterren.
    pub fn from_solution(sol: &crate::Solution, time: DateTime<Utc>) -> Self {
        let (cx, cy) = (sol.width as f64 / 2.0, sol.height as f64 / 2.0);
        let dy = (sol.height as f64 / 4.0).max(10.0);
        let centre = sol.pixel_to_sky(cx, cy);
        let up = sol.pixel_to_sky(cx, cy - dy);
        let n = (sol.matched.max(3)) as f64;
        let pos = (sol.rms_arcsec.max(0.3) / n.sqrt()).max(0.15);
        // hefboom: de helft van de kortste beeldzijde
        let half = 0.5 * sol.field_width_deg.min(sol.field_height_deg).max(0.05) * DEG;
        Self {
            time,
            centre,
            up,
            sigma_pos_arcsec: pos,
            sigma_roll_arcsec: (pos / half).max(1.0),
        }
    }
}

/// Een opname in het lokale stelsel: kijkrichting en "boven" (loodrecht erop).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Attitude {
    pub time: DateTime<Utc>,
    pub c: V3,
    pub up: V3,
    pub sig_pos: f64,
    pub sig_roll: f64,
}

impl Attitude {
    pub fn from_frame(site: &PolarSite, f: &PolarFrame) -> Self {
        let c = site.local_from_j2000(f.centre.0, f.centre.1, f.time);
        let u = site.local_from_j2000(f.up.0, f.up.1, f.time);
        let up = unit(sub(u, scale(c, dot(u, c))));
        Self {
            time: f.time,
            c,
            up,
            sig_pos: f.sigma_pos_arcsec.max(0.05) / ARCSEC,
            sig_roll: f.sigma_roll_arcsec.max(0.5) / ARCSEC,
        }
    }

    /// De stand als matrix met kolommen (kijkrichting, boven, rechts).
    pub fn matrix(&self) -> M3 {
        frame_matrix(self.c, self.up)
    }

    /// Dezelfde opname, gedraaid.
    pub fn rotated(&self, r: &M3) -> Attitude {
        Attitude {
            c: mat_vec(r, self.c),
            up: mat_vec(r, self.up),
            ..*self
        }
    }
}

fn frame_matrix(c: V3, up: V3) -> M3 {
    let r = cross(c, up);
    [
        [c[0], up[0], r[0]],
        [c[1], up[1], r[1]],
        [c[2], up[2], r[2]],
    ]
}

/// Afwijking tussen een voorspelde en een gemeten stand, gewogen: (twee plaatscomponenten
/// en de draaiing om de kijkrichting), in eenheden van de onzekerheid.
fn residual(pred: &M3, obs: &Attitude) -> [f64; 3] {
    let e = mat_mul(&obs.matrix(), &transpose(pred));
    let w = log_rot(&e);
    let roll = dot(w, obs.c);
    let r = cross(obs.c, obs.up);
    [
        dot(w, obs.up) / obs.sig_pos,
        dot(w, r) / obs.sig_pos,
        roll / obs.sig_roll,
    ]
}

/// Twee vectoren loodrecht op `a` (en op elkaar).
fn tangent_basis(a: V3) -> (V3, V3) {
    let helper = if a[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let e1 = unit(cross(helper, a));
    let e2 = cross(a, e1);
    (e1, e2)
}

/// Kleinste-kwadraten: los (JᵀJ + λ·diag) δ = −Jᵀr op (Gauss met spilkeuze).
fn solve_normal(jac: &[Vec<f64>], res: &[f64], n: usize, lambda: f64) -> Option<Vec<f64>> {
    let mut a = vec![vec![0.0; n + 1]; n];
    for (row, r) in jac.iter().zip(res) {
        for i in 0..n {
            for j in 0..n {
                a[i][j] += row[i] * row[j];
            }
            a[i][n] -= row[i] * r;
        }
    }
    for (i, row) in a.iter_mut().enumerate() {
        row[i] *= 1.0 + lambda;
        row[i] += 1e-18;
    }
    gauss(a, n)
}

fn gauss(mut a: Vec<Vec<f64>>, n: usize) -> Option<Vec<f64>> {
    for col in 0..n {
        let piv = (col..n).max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))?;
        if a[piv][col].abs() < 1e-30 {
            return None;
        }
        a.swap(col, piv);
        let pivot = a[col].clone();
        for row in a.iter_mut().take(n).skip(col + 1) {
            let f = row[col] / pivot[col];
            for (x, p) in row[col..=n].iter_mut().zip(&pivot[col..=n]) {
                *x -= f * p;
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[i][k] * x[k]).sum();
        x[i] = (a[i][n] - s) / a[i][i];
    }
    Some(x)
}

/// Inverse van JᵀJ (voor de onzekerheid), via n keer oplossen.
fn covariance(jac: &[Vec<f64>], n: usize) -> Option<Vec<Vec<f64>>> {
    let mut ata = vec![vec![0.0; n]; n];
    for row in jac {
        for i in 0..n {
            for j in 0..n {
                ata[i][j] += row[i] * row[j];
            }
        }
    }
    let mut inv = vec![vec![0.0; n]; n];
    for k in 0..n {
        let mut a: Vec<Vec<f64>> = ata
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r = r.clone();
                r.push(if i == k { 1.0 } else { 0.0 });
                r
            })
            .collect();
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += 1e-24;
        }
        let x = gauss(a, n)?;
        for (row, xi) in inv.iter_mut().zip(x) {
            row[k] = xi;
        }
    }
    Some(inv)
}

// ───────────────────────────── de as uit drie (of meer) opnames ─────────────────────────────

/// Uitkomst van het passen van de draaias.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisFit {
    /// De werkelijke uuras (lokaal), naar de zichtbare pool gericht.
    pub axis: V3,
    /// Gemeten draaiing van elke opname ten opzichte van de eerste (graden).
    pub angles_deg: Vec<f64>,
    /// Restafwijking van de plaatsen (boogseconden, rms).
    pub rms_arcsec: f64,
    /// Geschatte onzekerheid van de as (boogminuten, 1σ).
    pub sigma_arcmin: f64,
    pub frames: usize,
}

/// Waarom passen niet lukt.
#[derive(Debug, Clone, PartialEq)]
pub enum FitError {
    TooFewFrames,
    /// De opnames liggen te dicht bij elkaar (graden draaiing).
    TooLittleRotation(f64),
    NoConvergence,
}

impl std::fmt::Display for FitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use nachtwacht_i18n::tr;
        match self {
            FitError::TooFewFrames => f.write_str(tr!("Minstens twee opgeloste opnames nodig")),
            FitError::TooLittleRotation(d) => f.write_str(&tr!(
                "De opnames liggen maar {a}° uit elkaar; draai de RA-as verder",
                a = format!("{d:.1}")
            )),
            FitError::NoConvergence => f.write_str(tr!("De draaias is niet te bepalen")),
        }
    }
}

/// Signed hoek (radialen) waarover `a` om `axis` naar `b` draait.
fn angle_about(axis: V3, a: V3, b: V3) -> f64 {
    let pa = sub(a, scale(axis, dot(a, axis)));
    let pb = sub(b, scale(axis, dot(b, axis)));
    dot(cross(pa, pb), axis).atan2(dot(pa, pb))
}

/// Draaias als beginschatting: de som van de draaivectoren tussen alle paren (elk gewogen met
/// de sinus van zijn hoek), gericht naar `hint`.
fn axis_guess(obs: &[Attitude], hint: V3) -> V3 {
    let mut s = [0.0; 3];
    for i in 0..obs.len() {
        for j in i + 1..obs.len() {
            let r = mat_mul(&obs[j].matrix(), &transpose(&obs[i].matrix()));
            let w = log_rot(&r);
            let w = if dot(w, hint) < 0.0 {
                scale(w, -1.0)
            } else {
                w
            };
            let th = norm(w);
            if th > 1e-9 {
                s = add(s, scale(w, th.sin() / th));
            }
        }
    }
    if norm(s) < 1e-12 {
        hint
    } else {
        unit(s)
    }
}

/// Pas de draaias door twee of meer opnames die alleen om de uuras gedraaid zijn: elke stand
/// is `R(as, θᵢ) · F₀`. Onbekenden: de as (2), de beginstand F₀ (3) en de hoeken θᵢ (n − 1);
/// waarnemingen: per opname twee plaatscomponenten en de draaiing om de kijkrichting, gewogen
/// met hun onzekerheid (Gauss-Newton met een kleine demping).
pub fn fit_axis(obs: &[Attitude], pole_hint: V3) -> Result<AxisFit, FitError> {
    let n = obs.len();
    if n < 2 {
        return Err(FitError::TooFewFrames);
    }
    let mut a = axis_guess(obs, pole_hint);
    let max_rot = obs
        .iter()
        .map(|o| angle_about(a, obs[0].c, o.c).abs())
        .fold(0.0, f64::max)
        / DEG;
    if max_rot < 2.0 {
        return Err(FitError::TooLittleRotation(max_rot));
    }
    let mut f0 = obs[0].matrix();
    let mut th: Vec<f64> = obs.iter().map(|o| angle_about(a, obs[0].c, o.c)).collect();
    let np = 2 + 3 + (n - 1);
    // residuen bij een stap `d` vanaf de huidige schatting
    let eval = |a: V3, f0: &M3, th: &[f64], d: &[f64]| -> Vec<f64> {
        let (e1, e2) = tangent_basis(a);
        let aa = unit(add(a, add(scale(e1, d[0]), scale(e2, d[1]))));
        let f = mat_mul(&rot_vec([d[2], d[3], d[4]]), f0);
        let mut out = Vec::with_capacity(3 * n);
        for (i, o) in obs.iter().enumerate() {
            let t = if i == 0 { th[0] } else { th[i] + d[4 + i] };
            let pred = mat_mul(&rot_vec(scale(aa, t)), &f);
            out.extend_from_slice(&residual(&pred, o));
        }
        out
    };
    let apply = |a: &mut V3, f0: &mut M3, th: &mut [f64], d: &[f64]| {
        let (e1, e2) = tangent_basis(*a);
        *a = unit(add(*a, add(scale(e1, d[0]), scale(e2, d[1]))));
        *f0 = mat_mul(&rot_vec([d[2], d[3], d[4]]), f0);
        for i in 1..n {
            th[i] += d[4 + i];
        }
    };
    th[0] = 0.0;
    let jacobian = |a: V3, f0: &M3, th: &[f64]| -> Vec<Vec<f64>> {
        let h = 1e-7;
        let mut cols = vec![];
        for k in 0..np {
            let mut dp = vec![0.0; np];
            dp[k] = h;
            let rp = eval(a, f0, th, &dp);
            dp[k] = -h;
            let rm = eval(a, f0, th, &dp);
            cols.push(
                rp.iter()
                    .zip(&rm)
                    .map(|(p, m)| (p - m) / (2.0 * h))
                    .collect::<Vec<_>>(),
            );
        }
        // rijen = waarnemingen
        (0..3 * n)
            .map(|r| cols.iter().map(|c| c[r]).collect())
            .collect()
    };
    let cost = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();
    let zero = vec![0.0; np];
    let mut r = eval(a, &f0, &th, &zero);
    let mut c = cost(&r);
    let mut lambda = 1e-6;
    let mut converged = false;
    for _ in 0..60 {
        let j = jacobian(a, &f0, &th);
        let Some(d) = solve_normal(&j, &r, np, lambda) else {
            return Err(FitError::NoConvergence);
        };
        let (mut a2, mut f2, mut t2) = (a, f0, th.clone());
        apply(&mut a2, &mut f2, &mut t2, &d);
        let r2 = eval(a2, &f2, &t2, &zero);
        let c2 = cost(&r2);
        if c2 <= c {
            let step = norm([d[0], d[1], 0.0]);
            a = a2;
            f0 = f2;
            th = t2;
            r = r2;
            let small = (c - c2).abs() <= 1e-12 * c.max(1e-30) || step < 1e-13;
            c = c2;
            lambda = (lambda * 0.3).max(1e-12);
            if small {
                converged = true;
                break;
            }
        } else {
            lambda *= 10.0;
            if lambda > 1e6 {
                converged = true;
                break;
            }
        }
    }
    if !converged && c.is_nan() {
        return Err(FitError::NoConvergence);
    }
    // naar de zichtbare pool richten
    if dot(a, pole_hint) < 0.0 {
        a = scale(a, -1.0);
        for t in th.iter_mut() {
            *t = -*t;
        }
    }
    let j = jacobian(a, &f0, &th);
    let sigma = covariance(&j, np)
        .map(|cv| (cv[0][0].max(0.0) + cv[1][1].max(0.0)).sqrt())
        .unwrap_or(f64::NAN);
    // restafwijking van de plaatsen in boogseconden
    let mut s2 = 0.0;
    for (i, o) in obs.iter().enumerate() {
        s2 += (r[3 * i].powi(2) + r[3 * i + 1].powi(2)) * (o.sig_pos * ARCSEC).powi(2);
    }
    Ok(AxisFit {
        axis: a,
        angles_deg: th.iter().map(|t| t / DEG).collect(),
        rms_arcsec: (s2 / n as f64).sqrt(),
        sigma_arcmin: sigma * ARCSEC / 60.0,
        frames: n,
    })
}

// ───────────────────────────── de fout en de knoppen ─────────────────────────────

/// Hoe ver de uuras van de pool af wijst.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PolarError {
    /// Hoogte: positief = de as wijst te hoog (boogminuten).
    pub alt_arcmin: f64,
    /// Azimut aan de hemel: positief = de as wijst ten oosten van de pool (boogminuten, als
    /// hoek aan de hemel, dus al met cos(hoogte)).
    pub east_arcmin: f64,
    /// Totale hoek tussen as en pool (boogminuten).
    pub total_arcmin: f64,
    /// Noordelijk halfrond.
    pub north: bool,
    /// Hoogte en azimut van de as en van de pool (graden).
    pub axis_alt_az: (f64, f64),
    pub pole_alt_az: (f64, f64),
}

/// Welke kant een knop op moet, gezien door iemand die achter de montering staat en naar de
/// pool kijkt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Up,
    Down,
    Left,
    Right,
}

impl Turn {
    pub fn label(self) -> &'static str {
        use nachtwacht_i18n::tr;
        match self {
            Turn::Up => tr!("omhoog"),
            Turn::Down => tr!("omlaag"),
            Turn::Left => tr!("naar links"),
            Turn::Right => tr!("naar rechts"),
        }
    }

    /// Pijl voor op het scherm.
    pub fn arrow(self) -> &'static str {
        match self {
            Turn::Up => "↑",
            Turn::Down => "↓",
            Turn::Left => "←",
            Turn::Right => "→",
        }
    }
}

impl PolarError {
    /// Fout van as `axis` ten opzichte van pool `pole` (beide lokaal).
    pub fn between(axis: V3, pole: V3, north: bool) -> Self {
        let (alt_a, az_a) = alt_az(axis);
        let (alt_p, az_p) = alt_az(pole);
        // oost staat loodrecht op een pool recht in het noorden of zuiden
        let east = dot(unit(axis), EAST).clamp(-1.0, 1.0).asin() - dot(unit(pole), EAST).asin();
        Self {
            alt_arcmin: (alt_a - alt_p) * 60.0,
            east_arcmin: east * ARCSEC / 60.0,
            total_arcmin: angle(axis, pole) * ARCSEC / 60.0,
            north,
            axis_alt_az: (alt_a, az_a),
            pole_alt_az: (alt_p, az_p),
        }
    }

    /// Links-rechts zoals iemand achter de montering het ziet (positief = de as wijst te ver
    /// naar rechts). Op het noordelijk halfrond kijk je naar het noorden en is rechts oost, op
    /// het zuidelijk halfrond is rechts west.
    pub fn right_arcmin(&self) -> f64 {
        if self.north {
            self.east_arcmin
        } else {
            -self.east_arcmin
        }
    }

    /// Wat er aan de hoogteknop moet gebeuren.
    pub fn alt_turn(&self) -> Turn {
        if self.alt_arcmin > 0.0 {
            Turn::Down
        } else {
            Turn::Up
        }
    }

    /// Wat er aan de azimutknoppen moet gebeuren.
    pub fn az_turn(&self) -> Turn {
        if self.right_arcmin() > 0.0 {
            Turn::Left
        } else {
            Turn::Right
        }
    }

    /// Binnen de tolerantie (totale fout, boogminuten)?
    pub fn within(&self, tol_arcmin: f64) -> bool {
        self.total_arcmin <= tol_arcmin
    }
}

// ───────────────────────────── bijstellen ─────────────────────────────

/// Het referentiebeeld voor het bijstellen: de laatste opname van de meting en de gemeten as.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveReference {
    pub axis: V3,
    pub reference: Attitude,
    /// De montering volgt (dan draait de kijkrichting met de hemel mee om de as).
    pub tracking: bool,
    pub north: bool,
}

/// Uitkomst van één opname tijdens het bijstellen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveUpdate {
    /// De nieuwe stand van de as (lokaal).
    pub axis: V3,
    /// Draaiing van de kop sinds de meting: om de as van de hoogteknop en om het zenit
    /// (azimutknoppen), boogminuten. Het teken zegt niets over omhoog of omlaag; kijk daarvoor
    /// naar de fout.
    pub turned_alt_arcmin: f64,
    pub turned_az_arcmin: f64,
    /// Hoe goed hoogte en azimut uit elkaar te houden zijn (0 = niet, 1 = perfect).
    pub conditioning: f64,
    /// Restafwijking na de passing (boogseconden).
    pub residual_arcsec: f64,
}

impl LiveReference {
    /// De as van de hoogteknop: horizontaal en loodrecht op de richting van de uuras (de
    /// hoogteknop zit op het azimutblok en draait mee). Samen met het zenit (azimutknoppen)
    /// beschrijft `Rz(β)·R_hoogte(α)` elke stand van de kop precies.
    pub fn alt_axis(&self) -> V3 {
        let h = cross(ZENITH, self.axis);
        if norm(h) < 1e-9 {
            EAST
        } else {
            unit(h)
        }
    }

    /// Waar het referentiebeeld op tijdstip `t` zou staan als niemand iets deed.
    pub fn predicted(&self, t: DateTime<Utc>) -> Attitude {
        if !self.tracking {
            return self.reference;
        }
        let dt = (t - self.reference.time).num_microseconds().unwrap_or(0) as f64 * 1e-6;
        // volgen draait om de as, met de hemel mee (om de noordpool: uurhoek neemt toe)
        let north_axis = if self.north {
            self.axis
        } else {
            scale(self.axis, -1.0)
        };
        let r = rot_vec(scale(north_axis, SIDEREAL_DEG_S * DEG * dt));
        self.reference.rotated(&r)
    }

    /// Een nieuwe opname: welke draaiing van de kop (om oost-west en om het zenit) verklaart
    /// waar het beeld nu staat, en waar staat de as dan.
    pub fn update(&self, obs: &Attitude) -> LiveUpdate {
        let pred = self.predicted(obs.time);
        let p = pred.matrix();
        let alt_axis = self.alt_axis();
        let q_of = |x: &[f64]| {
            mat_mul(
                &rot_vec(scale(ZENITH, x[1])),
                &rot_vec(scale(alt_axis, x[0])),
            )
        };
        let eval = |x: &[f64]| -> Vec<f64> { residual(&mat_mul(&q_of(x), &p), obs).to_vec() };
        let mut x = [0.0, 0.0];
        let mut r = eval(&x);
        for _ in 0..12 {
            let h = 1e-7;
            let mut cols = vec![];
            for k in 0..2 {
                let mut a = x;
                a[k] += h;
                let mut b = x;
                b[k] -= h;
                let (ra, rb) = (eval(&a), eval(&b));
                cols.push(
                    ra.iter()
                        .zip(&rb)
                        .map(|(p, m)| (p - m) / (2.0 * h))
                        .collect::<Vec<_>>(),
                );
            }
            let j: Vec<Vec<f64>> = (0..3).map(|i| vec![cols[0][i], cols[1][i]]).collect();
            let Some(d) = solve_normal(&j, &r, 2, 0.0) else {
                break;
            };
            x[0] += d[0];
            x[1] += d[1];
            r = eval(&x);
            if d[0].abs() + d[1].abs() < 1e-12 {
                break;
            }
        }
        // conditie: hoe onafhankelijk de twee knoppen in deze opname te zien zijn
        let cond = {
            let a = mat_mul(&rot_vec(scale(alt_axis, 1e-6)), &p);
            let b = mat_mul(&rot_vec(scale(ZENITH, 1e-6)), &p);
            let r0 = residual(&p, &pred);
            let ra = residual(&a, &pred);
            let rb = residual(&b, &pred);
            let va: Vec<f64> = ra.iter().zip(&r0).map(|(x, y)| x - y).collect();
            let vb: Vec<f64> = rb.iter().zip(&r0).map(|(x, y)| x - y).collect();
            let (aa, bb, ab) = (
                va.iter().map(|x| x * x).sum::<f64>(),
                vb.iter().map(|x| x * x).sum::<f64>(),
                va.iter().zip(&vb).map(|(x, y)| x * y).sum::<f64>(),
            );
            let tr = aa + bb;
            let det = aa * bb - ab * ab;
            let disc = ((tr * tr / 4.0) - det).max(0.0).sqrt();
            let (l1, l2) = (tr / 2.0 + disc, (tr / 2.0 - disc).max(0.0));
            if l1 > 0.0 {
                (l2 / l1).sqrt()
            } else {
                0.0
            }
        };
        let q = q_of(&x);
        let axis = unit(mat_vec(&q, self.axis));
        let rp = (r[0].powi(2) + r[1].powi(2)).sqrt() * obs.sig_pos * ARCSEC;
        LiveUpdate {
            axis,
            turned_alt_arcmin: x[0] * ARCSEC / 60.0,
            turned_az_arcmin: x[1] * ARCSEC / 60.0,
            conditioning: cond,
            residual_arcsec: rp,
        }
    }
}

/// Waar het midden van een opname (lokaal) als uurhoek en declinatie van de datum staat
/// (zonder refractie terug te rekenen; voor het kiezen van de meetpunten).
pub fn local_to_hadec(site: &PolarSite, h: V3) -> (f64, f64) {
    vec_hadec(local_to_eq(h, site.lat_deg))
}
