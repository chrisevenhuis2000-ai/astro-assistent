//! Cosmetische correctie: hete, koude en dode pixels vervangen, op gekalibreerde frames vóór
//! het debayeren (Bayer-mozaïek) of op mono-/RGB-frames.
//!
//! **Bronnen** (openbaar, eigen implementatie):
//! * Het algemene idee (defecte pixels uit een master dark en een master flat halen en per
//!   frame vervangen door hun buren, vóór het debayeren) is gangbaar in de literatuur over
//!   CCD-reductie, bv. S. B. Howell, *Handbook of CCD Astronomy* (2e druk, 2006), hfst. 4
//!   (hot pixels in darks, dode pixels in flats, vervangen door interpolatie uit de buren).
//! * Robuuste σ uit de MAD (Rousseeuw & Croux 1993), zoals in [`crate::stats`].
//!
//! **Eigen keuzes:**
//! * *Buren van dezelfde kleur.* Op een Bayer-mozaïek heeft een rood of blauw pixel zijn acht
//!   naaste gelijkkleurige buren op (±2, 0), (0, ±2) en (±2, ±2); een groen pixel op de vier
//!   diagonalen (±1, ±1) en op (±2, 0), (0, ±2). Mono: de acht directe buren.
//! * *Residu* `r = v − mediaan(8 buren van dezelfde kleur)`; σ per kleur is de MAD-σ van `r`
//!   over het hele vlak (gemeten op een deel van de rijen).
//! * *Master dark:* heet als `r > k·σ` (standaard k = 5). De dark heeft geen sterren, dus geen
//!   sterrentoets. Een lokale mediaan in plaats van één mediaan per beeld maakt de drempel
//!   ongevoelig voor ampglow en andere gladde structuur in de dark.
//! * *Master flat:* dood als de waarde onder een fractie (standaard 0,5) van de mediaan van de
//!   gelijkkleurige buren ligt.
//! * *Automatisch per frame* (zonder dark): kandidaat als `r > k_heet·σ` (of `r < −k_koud·σ`).
//!   **Sterrentoets:** een ster is over meerdere pixels verspreid, een heet pixel niet. Voor
//!   elke kandidaat wordt per kleur een lokale achtergrond genomen (mediaan van die kleur in
//!   de ring 7×7 zonder de binnenste 3×3). De vier directe buren (andere kleur op een mozaïek)
//!   krijgen elk hun overschot `eₙ` boven die achtergrond. Een kandidaat met overschot `E`
//!   is een **ster** (en blijft staan) als
//!   `Σeₙ > max(2,5·σ_Σ, 0,15·E)` én het op één na grootste `eₙ > max(σₙ, 0,03·E)`.
//!   σ_Σ is de ruis van de som (√Σσₙ²). Ook geen heet pixel als een van de acht buren (elke
//!   kleur) zelf boven `max(3σ, 0,25·E)` uitsteekt: dan hoort het bij een structuur (de flank
//!   naast een sterkern, een zwakke scherpe ster). Onderbouwing: een Gaussische ster met FWHM 1,2 px
//!   heeft op 1 px nog 15 % van zijn top (bij FWHM 2 px 50 %); ook een rode ster (groen half
//!   zo sterk) haalt dan ruim 0,15·E. Een heet pixel heeft buren op ruisniveau. De tweede
//!   voorwaarde zorgt dat twee hete pixels naast elkaar niet als ster tellen.
//!   Koud: alleen als het pixel ook `k·σ` onder de op één na laagste gelijkkleurige buur ligt
//!   (op de flank van een ster ligt een pixel wel onder de mediaan van zijn buren, maar niet
//!   onder de buren aan de buitenkant) en de directe buren niet óók duidelijk laag liggen
//!   (`Σeₙ > −max(2,5·σ_Σ, 0,15·|E|)`), zodat een donkere stofbaan niet "gerepareerd" wordt.
//! * *Vervangen* door de mediaan van de gelijkkleurige buren die zelf niet defect zijn; alle
//!   nieuwe waarden worden eerst berekend en dan pas geschreven.
//! * Pixels binnen 2 px van de rand (3 px voor de automatische toets) worden niet automatisch
//!   getoetst; uit een kaart worden ze wel vervangen, met de buren die er zijn.
//!
//! **Grenzen:** een zwakke, heel scherpe ster (top < ± 8σ, FWHM < 1,3 px) is statistisch niet
//! van een heet pixel te onderscheiden en kan bij de automatische toets verdwijnen; die toets
//! staat daarom standaard uit. Clusters van meer dan twee hete pixels worden als "ster" gezien
//! en blijven staan (het afwijzen bij het stapelen ruimt ze bij dithering op).

use crate::debayer::Bayer;
use crate::image::Image;
use serde::{Deserialize, Serialize};

/// Instellingen. Elke soort kan uit (`None`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CosmeticOptions {
    /// Hete pixels uit de master dark boven k·σ (3..20, standaard 5).
    pub dark_sigma: Option<f32>,
    /// Dode pixels uit de master flat: onder deze fractie van de buren (0,1..0,9; standaard 0,5).
    pub flat_dead: Option<f32>,
    /// Automatisch per frame: hete pixels boven k·σ (4..20; standaard uit, voorstel 6).
    pub auto_hot: Option<f32>,
    /// Automatisch per frame: koude pixels onder −k·σ (4..20; standaard uit, voorstel 6).
    pub auto_cold: Option<f32>,
}

impl Default for CosmeticOptions {
    fn default() -> Self {
        Self {
            dark_sigma: Some(5.0),
            flat_dead: Some(0.5),
            auto_hot: None,
            auto_cold: None,
        }
    }
}

impl CosmeticOptions {
    /// Alles uit.
    pub const OFF: Self = Self {
        dark_sigma: None,
        flat_dead: None,
        auto_hot: None,
        auto_cold: None,
    };

    pub fn is_off(&self) -> bool {
        *self == Self::OFF
    }

    /// Doet er per frame iets (kaart of automatisch)?
    pub fn uses_auto(&self) -> bool {
        self.auto_hot.is_some() || self.auto_cold.is_some()
    }
}

/// Defecte pixels als index `y·w + x` in een vlak van `width × height`, gesorteerd.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DefectMap {
    pub width: usize,
    pub height: usize,
    pub hot: Vec<u32>,
    pub dead: Vec<u32>,
}

impl DefectMap {
    pub fn len(&self) -> usize {
        self.hot.len() + self.dead.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Wat er in één frame vervangen is.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CosmeticReport {
    /// Uit de kaart (dark/flat).
    pub from_map: usize,
    /// Automatisch gevonden hete pixels (die niet al op de kaart stonden).
    pub auto_hot: usize,
    /// Automatisch gevonden koude pixels.
    pub auto_cold: usize,
}

impl CosmeticReport {
    pub fn total(&self) -> usize {
        self.from_map + self.auto_hot + self.auto_cold
    }
}

const GREEN: [(isize, isize); 8] = [
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
    (-2, 0),
    (2, 0),
    (0, -2),
    (0, 2),
];
const RED_BLUE: [(isize, isize); 8] = [
    (-2, -2),
    (0, -2),
    (2, -2),
    (-2, 0),
    (2, 0),
    (-2, 2),
    (0, 2),
    (2, 2),
];
const MONO: [(isize, isize); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// Kleurklasse van een pixel: 0 = R, 1 = G, 2 = B; mono altijd 0.
#[inline]
fn class(bayer: Option<Bayer>, x: usize, y: usize) -> usize {
    bayer.map_or(0, |b| b.color(x, y) as usize)
}

#[inline]
fn offsets(bayer: Option<Bayer>, x: usize, y: usize) -> &'static [(isize, isize); 8] {
    match bayer {
        None => &MONO,
        Some(b) if b.color(x, y) == 1 => &GREEN,
        Some(_) => &RED_BLUE,
    }
}

/// Mediaan van acht waarden (gemiddelde van de middelste twee).
#[inline]
fn median8(mut v: [f32; 8]) -> f32 {
    // insertion sort: acht waarden, sneller dan algemene sorteerroutines
    for i in 1..8 {
        let x = v[i];
        let mut j = i;
        while j > 0 && v[j - 1] > x {
            v[j] = v[j - 1];
            j -= 1;
        }
        v[j] = x;
    }
    0.5 * (v[3] + v[4])
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4)
}

/// Residu `v − mediaan(gelijkkleurige buren)`; 0 binnen 2 px van de rand.
fn residual(p: &[f32], w: usize, h: usize, bayer: Option<Bayer>) -> Vec<f32> {
    let mut r = vec![0f32; w * h];
    if w < 5 || h < 5 {
        return r;
    }
    let rows = h.div_ceil(threads()).max(1);
    std::thread::scope(|sc| {
        for (k, part) in r.chunks_mut(rows * w).enumerate() {
            sc.spawn(move || {
                for (j, row) in part.chunks_mut(w).enumerate() {
                    let y = k * rows + j;
                    if y < 2 || y + 2 >= h {
                        continue;
                    }
                    for (x, o) in row.iter_mut().enumerate().take(w - 2).skip(2) {
                        let mut n = [0f32; 8];
                        for (m, (dx, dy)) in offsets(bayer, x, y).iter().enumerate() {
                            n[m] = p[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
                        }
                        *o = p[y * w + x] - median8(n);
                    }
                }
            });
        }
    });
    r
}

/// Robuuste σ van het residu per kleurklasse (gemeten op elke derde rij).
fn class_sigma(r: &[f32], w: usize, h: usize, bayer: Option<Bayer>) -> [f32; 3] {
    let mut v: [Vec<f32>; 3] = [vec![], vec![], vec![]];
    for y in (2..h.saturating_sub(2)).step_by(3) {
        for x in 2..w.saturating_sub(2) {
            v[class(bayer, x, y)].push(r[y * w + x]);
        }
    }
    let mut out = [0f32; 3];
    for c in 0..3 {
        out[c] = if v[c].is_empty() {
            0.0
        } else {
            crate::stats::sigma_mad(&v[c]).max(1e-12)
        };
    }
    if bayer.is_none() {
        out = [out[0]; 3];
    }
    out
}

/// Kaart van defecte pixels uit de masters. Dark en flat moeten hetzelfde formaat hebben
/// als de lights (mozaïek: één vlak). Vlakken van een RGB-master worden samengenomen.
pub fn defects_from_masters(
    dark: Option<&Image>,
    flat: Option<&Image>,
    bayer: Option<Bayer>,
    o: &CosmeticOptions,
) -> DefectMap {
    let mut map = DefectMap::default();
    if let (Some(d), Some(k)) = (dark, o.dark_sigma) {
        map.width = d.width;
        map.height = d.height;
        for c in 0..d.channels {
            let (w, h) = (d.width, d.height);
            let r = residual(d.plane(c), w, h, bayer);
            let s = class_sigma(&r, w, h, bayer);
            for y in 2..h.saturating_sub(2) {
                for x in 2..w.saturating_sub(2) {
                    let i = y * w + x;
                    if r[i] > k * s[class(bayer, x, y)] {
                        map.hot.push(i as u32);
                    }
                }
            }
        }
    }
    if let (Some(f), Some(frac)) = (flat, o.flat_dead) {
        if map.width == 0 {
            map.width = f.width;
            map.height = f.height;
        }
        if (f.width, f.height) == (map.width, map.height) {
            let (w, h) = (f.width, f.height);
            for c in 0..f.channels {
                let p = f.plane(c);
                for y in 2..h.saturating_sub(2) {
                    for x in 2..w.saturating_sub(2) {
                        let mut n = [0f32; 8];
                        for (m, (dx, dy)) in offsets(bayer, x, y).iter().enumerate() {
                            n[m] = p[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
                        }
                        let med = median8(n);
                        if med > 0.0 && p[y * w + x] < frac * med {
                            map.dead.push((y * w + x) as u32);
                        }
                    }
                }
            }
        }
    }
    for v in [&mut map.hot, &mut map.dead] {
        v.sort_unstable();
        v.dedup();
    }
    // een pixel dat zowel heet als dood lijkt, telt één keer (als heet)
    let hot = map.hot.clone();
    map.dead.retain(|i| hot.binary_search(i).is_err());
    map
}

/// Lokale achtergrond per kleur: mediaan van die kleur in de ring 7×7 zonder de binnenste 3×3.
fn ring_background(p: &[f32], w: usize, x: usize, y: usize, bayer: Option<Bayer>) -> [f32; 3] {
    let mut v: [Vec<f32>; 3] = [
        Vec::with_capacity(40),
        Vec::with_capacity(20),
        Vec::with_capacity(12),
    ];
    for dy in -3isize..=3 {
        for dx in -3isize..=3 {
            if dx.abs() <= 1 && dy.abs() <= 1 {
                continue;
            }
            let (xx, yy) = ((x as isize + dx) as usize, (y as isize + dy) as usize);
            v[class(bayer, xx, yy)].push(p[yy * w + xx]);
        }
    }
    let mut out = [0f32; 3];
    for c in 0..3 {
        if !v[c].is_empty() {
            let m = v[c].len() / 2;
            v[c].select_nth_unstable_by(m, f32::total_cmp);
            out[c] = v[c][m];
        }
    }
    if bayer.is_none() {
        out = [out[0]; 3];
    }
    out
}

/// Soort uitslag van de automatische toets.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Found {
    Hot,
    Cold,
}

/// Automatische toets op één vlak; geeft (index, soort).
fn auto_detect(
    p: &[f32],
    w: usize,
    h: usize,
    bayer: Option<Bayer>,
    hot: Option<f32>,
    cold: Option<f32>,
) -> Vec<(u32, Found)> {
    if w < 8 || h < 8 {
        return vec![];
    }
    let r = residual(p, w, h, bayer);
    let s = class_sigma(&r, w, h, bayer);
    let rows = h.div_ceil(threads()).max(1);
    let parts: Vec<Vec<(u32, Found)>> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..h.div_ceil(rows))
            .map(|k| {
                let r = &r;
                sc.spawn(move || {
                    let mut out = vec![];
                    let y_end = ((k + 1) * rows).min(h - 3);
                    for y in (k * rows).max(3)..y_end {
                        for x in 3..w - 3 {
                            let i = y * w + x;
                            let c = class(bayer, x, y);
                            let is_hot = hot.is_some_and(|k| r[i] > k * s[c]);
                            let is_cold = cold.is_some_and(|k| r[i] < -k * s[c]);
                            if !is_hot && !is_cold {
                                continue;
                            }
                            let bg = ring_background(p, w, x, y, bayer);
                            let e = p[i] - bg[c];
                            let mut en = [0f32; 4];
                            let mut var = 0f32;
                            let mut smean = 0f32;
                            for (m, (dx, dy)) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)]
                                .iter()
                                .enumerate()
                            {
                                let (xx, yy) =
                                    ((x as isize + dx) as usize, (y as isize + dy) as usize);
                                let cn = class(bayer, xx, yy);
                                en[m] = p[yy * w + xx] - bg[cn];
                                var += s[cn] * s[cn];
                                smean += s[cn] / 4.0;
                            }
                            let sum: f32 = en.iter().sum();
                            let s_sum = var.sqrt();
                            if is_hot {
                                if e <= hot.unwrap_or(0.0) * s[c] {
                                    continue;
                                }
                                en.sort_by(|a, b| b.total_cmp(a));
                                let star = sum > (2.5 * s_sum).max(0.15 * e)
                                    && en[1] > smean.max(0.03 * e);
                                // deel van een structuur: een van de acht buren (elke kleur)
                                // steekt zelf duidelijk boven zijn achtergrond uit (de kern
                                // naast een pixel op de flank, of een zwakke scherpe ster)
                                let mut near = false;
                                for dy in -1isize..=1 {
                                    for dx in -1isize..=1 {
                                        if dx == 0 && dy == 0 {
                                            continue;
                                        }
                                        let (xx, yy) = (
                                            (x as isize + dx) as usize,
                                            (y as isize + dy) as usize,
                                        );
                                        let cn = class(bayer, xx, yy);
                                        let en = p[yy * w + xx] - bg[cn];
                                        near |= en > (3.0 * s[cn]).max(0.25 * e);
                                    }
                                }
                                if !star && !near {
                                    out.push((i as u32, Found::Hot));
                                }
                            } else {
                                let k = cold.unwrap_or(0.0) * s[c];
                                if e >= -k {
                                    continue;
                                }
                                // ook onder de op één na laagste buur van dezelfde kleur: op
                                // de flank van een ster ligt een pixel wél onder de mediaan
                                // (de buren aan de sterkant), maar niet onder de buren aan
                                // de buitenkant
                                let mut n = [0f32; 8];
                                for (m, (dx, dy)) in offsets(bayer, x, y).iter().enumerate() {
                                    n[m] = p[(y as isize + dy) as usize * w
                                        + (x as isize + dx) as usize];
                                }
                                n.sort_by(f32::total_cmp);
                                if p[i] - n[1] >= -k {
                                    continue;
                                }
                                let structure = sum < -(2.5 * s_sum).max(0.15 * e.abs());
                                if !structure {
                                    out.push((i as u32, Found::Cold));
                                }
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    parts.into_iter().flatten().collect()
}

/// Vervang de pixels in `bad` (gesorteerd) door de mediaan van hun gelijkkleurige buren die
/// zelf niet in `bad` staan.
fn replace(p: &mut [f32], w: usize, h: usize, bayer: Option<Bayer>, bad: &[u32]) {
    let is_bad = |i: usize| bad.binary_search(&(i as u32)).is_ok();
    let mut new = Vec::with_capacity(bad.len());
    for &i in bad {
        let i = i as usize;
        let (x, y) = (i % w, i / w);
        let mut n: Vec<f32> = Vec::with_capacity(8);
        for (dx, dy) in offsets(bayer, x, y) {
            let (xx, yy) = (x as isize + dx, y as isize + dy);
            if xx < 0 || yy < 0 || xx >= w as isize || yy >= h as isize {
                continue;
            }
            let j = yy as usize * w + xx as usize;
            if !is_bad(j) {
                n.push(p[j]);
            }
        }
        if n.is_empty() {
            new.push(p[i]);
            continue;
        }
        n.sort_by(f32::total_cmp);
        let m = n.len();
        new.push(if m % 2 == 1 {
            n[m / 2]
        } else {
            0.5 * (n[m / 2 - 1] + n[m / 2])
        });
    }
    for (&i, v) in bad.iter().zip(new) {
        p[i as usize] = v;
    }
}

/// Corrigeer een frame. `bayer` = het patroon als het frame nog een mozaïek is (één vlak);
/// `None` voor mono en voor al gedebayerde RGB-frames (per vlak). Een kaart met een ander
/// formaat dan het frame wordt genegeerd.
pub fn correct(
    img: &mut Image,
    bayer: Option<Bayer>,
    map: Option<&DefectMap>,
    o: &CosmeticOptions,
) -> CosmeticReport {
    let (w, h) = (img.width, img.height);
    let bayer = if img.channels == 1 { bayer } else { None };
    let map = map.filter(|m| (m.width, m.height) == (w, h) && !m.is_empty());
    let mut rep = CosmeticReport::default();
    for c in 0..img.channels {
        let mut bad: Vec<u32> = vec![];
        if let Some(m) = map {
            bad.extend(&m.hot);
            bad.extend(&m.dead);
            bad.sort_unstable();
            bad.dedup();
            rep.from_map += bad.len();
        }
        if o.uses_auto() {
            let found = auto_detect(img.plane(c), w, h, bayer, o.auto_hot, o.auto_cold);
            let from_map = bad.clone();
            for (i, kind) in found {
                if from_map.binary_search(&i).is_ok() {
                    continue;
                }
                match kind {
                    Found::Hot => rep.auto_hot += 1,
                    Found::Cold => rep.auto_cold += 1,
                }
                bad.push(i);
            }
            bad.sort_unstable();
        }
        if !bad.is_empty() {
            replace(img.plane_mut(c), w, h, bayer, &bad);
        }
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::gauss;

    struct Rng(u64);
    impl Rng {
        fn f(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % 1_000_000) as f32 / 1e6
        }
    }

    /// (x, y, fwhm, piek per kleur)
    type TestStar = (f32, f32, f32, [f32; 3]);

    fn add_star(p: &mut [f32], w: usize, h: usize, bayer: Option<Bayer>, s: &TestStar) {
        let s2 = 2.0 * (s.2 / 2.3548).powi(2);
        let r = (3.0 * s.2).ceil() as isize;
        for yy in (s.1 as isize - r).max(0)..=(s.1 as isize + r).min(h as isize - 1) {
            for xx in (s.0 as isize - r).max(0)..=(s.0 as isize + r).min(w as isize - 1) {
                let d = (xx as f32 - s.0).powi(2) + (yy as f32 - s.1).powi(2);
                let c = class(bayer, xx as usize, yy as usize);
                p[yy as usize * w + xx as usize] += s.3[c] * (-d / s2).exp();
            }
        }
    }

    /// Sterrenveld met hete en koude pixels: (vervuild, schoon, sterren, heet, koud).
    #[allow(clippy::type_complexity)]
    fn scene(
        w: usize,
        h: usize,
        bayer: Option<Bayer>,
        noise: f32,
        seed: u64,
    ) -> (Vec<f32>, Vec<f32>, Vec<TestStar>, Vec<usize>, Vec<usize>) {
        let bg = [0.06f32, 0.10, 0.05];
        let mut rng = Rng(seed);
        let mut clean: Vec<f32> = (0..w * h)
            .map(|i| bg[class(bayer, i % w, i / w)] + noise * gauss(i, seed))
            .collect();
        let mut stars: Vec<TestStar> = vec![];
        for _ in 0..220 {
            let fwhm = 1.2 + 1.8 * rng.f();
            // piek 15σ..300σ (log-uniform), kleur 0,4..1 per kanaal
            let amp = noise * 15.0 * 20f32.powf(rng.f());
            let col = [
                0.4 + 0.6 * rng.f(),
                0.4 + 0.6 * rng.f(),
                0.4 + 0.6 * rng.f(),
            ];
            let s = (
                8.0 + rng.f() * (w as f32 - 16.0),
                8.0 + rng.f() * (h as f32 - 16.0),
                fwhm,
                [amp * col[0], amp * col[1], amp * col[2]],
            );
            add_star(&mut clean, w, h, bayer, &s);
            stars.push(s);
        }
        let far = |x: usize, y: usize, taken: &[usize]| {
            stars.iter().all(|s| {
                (x as f32 - s.0).powi(2) + (y as f32 - s.1).powi(2) > (3.0 * s.2 + 2.0).powi(2)
            }) && taken.iter().all(|&j| {
                let (xj, yj) = (j % w, j / w);
                xj.abs_diff(x) > 3 || yj.abs_diff(y) > 3
            })
        };
        let mut dirty = clean.clone();
        let (mut hot, mut cold) = (vec![], vec![]);
        while hot.len() < 400 {
            let (x, y) = (
                4 + (rng.f() * (w - 8) as f32) as usize,
                4 + (rng.f() * (h - 8) as f32) as usize,
            );
            let all: Vec<usize> = hot.iter().chain(&cold).copied().collect();
            if far(x, y, &all) {
                dirty[y * w + x] += noise * 15.0 + rng.f() * 0.5;
                hot.push(y * w + x);
            }
        }
        while cold.len() < 100 {
            let (x, y) = (
                4 + (rng.f() * (w - 8) as f32) as usize,
                4 + (rng.f() * (h - 8) as f32) as usize,
            );
            let all: Vec<usize> = hot.iter().chain(&cold).copied().collect();
            if far(x, y, &all) {
                dirty[y * w + x] *= 0.2;
                cold.push(y * w + x);
            }
        }
        (dirty, clean, stars, hot, cold)
    }

    fn check_auto(bayer: Option<Bayer>) {
        let (w, h, noise) = (480, 360, 0.002);
        let (dirty, clean, stars, hot, cold) = scene(w, h, bayer, noise, 11);
        let mut img = Image {
            width: w,
            height: h,
            channels: 1,
            data: dirty.clone(),
        };
        let o = CosmeticOptions {
            auto_hot: Some(6.0),
            auto_cold: Some(6.0),
            ..CosmeticOptions::OFF
        };
        let rep = correct(&mut img, bayer, None, &o);
        let fixed = |i: usize| (img.data[i] - clean[i]).abs() < 6.0 * noise;
        let hot_found = hot.iter().filter(|&&i| fixed(i)).count() as f32 / hot.len() as f32;
        let cold_found = cold.iter().filter(|&&i| fixed(i)).count() as f32 / cold.len() as f32;
        assert!(hot_found >= 0.98, "heet gevonden {hot_found} ({rep:?})");
        assert!(cold_found >= 0.98, "koud gevonden {cold_found} ({rep:?})");
        // sterkernen: geen enkel pixel binnen 2 px van een stermidden aangeraakt
        let changed: Vec<usize> = (0..w * h)
            .filter(|&i| (img.data[i] - dirty[i]).abs() > 1e-7)
            .collect();
        let near_star = |i: usize, r: f32| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            stars
                .iter()
                .any(|s| (x - s.0).powi(2) + (y - s.1).powi(2) <= r * r)
        };
        let core_hits = changed.iter().filter(|&&i| near_star(i, 2.0)).count();
        assert_eq!(core_hits, 0, "sterkernen aangetast");
        // vals alarm elders (niet geplant, niet in een ster)
        let false_bg = changed
            .iter()
            .filter(|i| !hot.contains(i) && !cold.contains(i) && !near_star(**i, 6.0))
            .count();
        assert!(
            false_bg <= 2,
            "{false_bg} valse meldingen in de achtergrond"
        );
        eprintln!(
            "cosmetisch {:?}: heet {:.1}%, koud {:.1}%, sterkernen {core_hits}, vals {false_bg}",
            bayer.map(|b| b.name()),
            100.0 * hot_found,
            100.0 * cold_found
        );
        // sterflux binnen 1 %
        for s in &stars {
            let r = 3.0 * s.2;
            let (mut d, mut f) = (0f64, 0f64);
            for y in (s.1 - r).max(0.0) as usize..((s.1 + r) as usize).min(h - 1) {
                for x in (s.0 - r).max(0.0) as usize..((s.0 + r) as usize).min(w - 1) {
                    if (x as f32 - s.0).powi(2) + (y as f32 - s.1).powi(2) > r * r {
                        continue;
                    }
                    let i = y * w + x;
                    let bgc = [0.06f32, 0.10, 0.05][class(bayer, x, y)];
                    d += (img.data[i] - clean[i]) as f64;
                    f += (clean[i] - bgc) as f64;
                }
            }
            if d.abs() >= 0.01 * f {
                for &i in &changed {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    if (x - s.0).powi(2) + (y - s.1).powi(2) <= r * r {
                        eprintln!(
                            "{x},{y}: {} -> {} (schoon {})",
                            dirty[i], img.data[i], clean[i]
                        );
                    }
                }
            }
            assert!(d.abs() < 0.01 * f, "ster {s:?}: flux {f}, verschil {d}");
        }
    }

    #[test]
    fn auto_finds_defects_and_spares_stars_on_a_mosaic() {
        check_auto(Bayer::parse("RGGB"));
    }

    #[test]
    fn auto_works_on_mono() {
        check_auto(None);
    }

    #[test]
    fn defect_map_from_dark_and_flat() {
        let (w, h) = (256, 192);
        let bayer = Bayer::parse("RGGB");
        let mut rng = Rng(5);
        let mut dark = Image::from_fn(w, h, 1, |x, y, _| {
            // pedestal + zwakke ampglow rechtsboven + ruis
            0.03 + 0.002 * (x as f32 / w as f32).powi(3) + 0.0005 * gauss(y * w + x, 9)
        });
        let mut hot = vec![];
        while hot.len() < 300 {
            let i = (2 * w + 2) + (rng.f() * ((h - 4) * w - 4) as f32) as usize;
            if i % w < 2 || i % w >= w - 2 || hot.iter().any(|&j: &usize| j.abs_diff(i) < 3) {
                continue;
            }
            dark.data[i] += 0.005 + 0.2 * rng.f();
            hot.push(i);
        }
        hot.sort_unstable();
        let mut flat = Image::from_fn(w, h, 1, |x, y, _| {
            let (dx, dy) = (x as f32 - 128.0, y as f32 - 96.0);
            (1.0 - (dx * dx + dy * dy) / 80_000.0) * (1.0 + 0.003 * gauss(y * w + x, 4))
        });
        let mut dead = vec![];
        for k in 0..20 {
            let i = (10 + 8 * k) * w + 20 + 9 * k;
            flat.data[i] *= 0.1;
            dead.push(i);
        }
        let map =
            defects_from_masters(Some(&dark), Some(&flat), bayer, &CosmeticOptions::default());
        let found = hot
            .iter()
            .filter(|&&i| map.hot.binary_search(&(i as u32)).is_ok())
            .count();
        assert!(found as f32 >= 0.99 * hot.len() as f32, "{found} van 300");
        assert!(
            map.hot.len() <= hot.len() + 3,
            "vals alarm: {}",
            map.hot.len()
        );
        // dood (of al als heet op de kaart)
        assert!(dead.iter().all(|&i| {
            map.dead.binary_search(&(i as u32)).is_ok()
                || map.hot.binary_search(&(i as u32)).is_ok()
        }));
        assert!(map.dead.len() <= 20);
        // light met restanten op de hete plekken: na de kaart weer schoon
        let (_, clean, stars, _, _) = scene(w, h, bayer, 0.002, 3);
        let mut light = Image {
            width: w,
            height: h,
            channels: 1,
            data: clean.clone(),
        };
        let away = |i: usize| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            stars
                .iter()
                .all(|s| (x - s.0).powi(2) + (y - s.1).powi(2) > (3.0 * s.2).powi(2))
        };
        for &i in &hot {
            if away(i) {
                light.data[i] += 0.05;
            }
        }
        for &i in &dead {
            light.data[i] *= 0.1;
        }
        let rep = correct(&mut light, bayer, Some(&map), &CosmeticOptions::default());
        assert_eq!(rep.from_map, map.len());
        for &i in hot.iter().chain(&dead) {
            if away(i) {
                assert!((light.data[i] - clean[i]).abs() < 0.012, "pixel {i}");
            }
        }
        // een kaart met een ander formaat doet niets
        let mut other = Image::new(10, 10, 1);
        assert_eq!(
            correct(&mut other, bayer, Some(&map), &CosmeticOptions::default()).total(),
            0
        );
    }
}
