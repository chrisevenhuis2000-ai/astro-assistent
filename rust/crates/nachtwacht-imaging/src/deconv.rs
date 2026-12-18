//! Deconvolutie: de PSF meten aan sterren en Richardson–Lucy met regularisatie.
//!
//! **PSF meten** ([`estimate_psf`], [`measure_psf`]). Uit de gevonden sterren
//! ([`crate::stars::detect`]) worden geïsoleerde, onverzadigde, ronde sterren met een goede
//! S/R gekozen (top ≥ 15σ, geen buur van ≥ 5 % van de top binnen stempel + 3·FWHM, geen
//! afgeplatte top, FWHM binnen 0,6–1,6× de mediaan). Per ster (hoogstens 60) wordt een
//! elliptisch Moffatprofiel (A. F. J. Moffat, A&A 3, 455, 1969)
//! `B + A·(1 + a·dx² + 2b·dx·dy + c·dy²)^(−β)` gepast met Levenberg–Marquardt
//! (Levenberg 1944; Marquardt 1963) met analytische afgeleiden. Per ster wordt de
//! halve-maximum-ellips `M = [[a, b], [b, c]] / (2^(1/β) − 1)` bewaard (onafhankelijk van β);
//! het resultaat is de mediaan van de elementen van M en van β. Daaruit volgen de FWHM van
//! beide assen en de hoek. Profielen worden in de pixelmiddens bemonsterd (geen integratie
//! over de pixel), zowel bij het passen als in de kern, zodat die twee consistent zijn.
//!
//! **Deconvolutie** ([`deconvolve`]): Richardson–Lucy (W. H. Richardson, JOSA 62, 55, 1972;
//! L. B. Lucy, AJ 79, 745, 1974), `x ← x · Hᵀ(y / Hx)`, met:
//! * **Ruisdemping** volgens R. L. White (1994, "Image restoration using the damped
//!   Richardson–Lucy method", SPIE 2198): de verhouding `y/Hx − 1` wordt vermenigvuldigd met
//!   `U^(N−1)·(N − (N−1)·U)`, N = 10, `U = min(1, χ²/T²)`. Eigen keuze: in plaats van White's
//!   Poisson-uitdrukking gebruiken we de Gaussische `χ² = (y − Hx)²/σ²`, gemiddeld over 3×3
//!   pixels (zodat één ruispiek de demping niet opheft); σ is de ruis op de fijnste schaal
//!   ([`crate::stack::fine_noise`]), één waarde voor het hele beeld.
//! * **Regularisatie** met totale variatie volgens N. Dey et al. (2006, "Richardson–Lucy
//!   algorithm with total variation regularization for 3D confocal microscope
//!   deconvolution", Microsc. Res. Tech. 69, 260): `x ← x·Hᵀ(…) / (1 − λ·div(∇x/|∇x|))`.
//!   Eigen keuzes: |∇x| met ε = σ gladgemaakt, de noemer begrensd op 0,5..2, en λ per pixel
//!   vermenigvuldigd met de dempingsfactor hierboven, zodat TV alleen werkt waar RL werkt
//!   (anders zou TV de onaangeroerde achtergrondruis wegpoetsen).
//! * **Sterbescherming** (eigen ontwerp): (1) verzadigde pixels (per kanaal een plateau op
//!   het maximum) tellen als ontbrekende data (verhouding 1); (2) rond heldere sterren (top
//!   boven 20σ, straal `(2 + log₂(top/20σ))·FWHM`) en verzadigde sterren mag de schatting niet
//!   onder `min(origineel, achtergrondmodel)` zakken — een ondergrens als projectie na elke
//!   iteratie, zoals de gebruikelijke positiviteitsbeperking, zodat er geen donkere ringen
//!   ontstaan maar de kern wel scherper wordt; (3) rond verzadigde sterren wordt het origineel
//!   zacht teruggemengd (straal 1,5·r_ster + 2·FWHM).
//! * **Flux**: na de iteraties wordt het resultaat geschaald zodat de som (buiten verzadigde
//!   sterren) gelijk is aan die van de invoer; daarna `amount` als menging met het origineel.
//! * **Kleur**: standaard wordt alleen de helderheid (gemiddelde van de kanalen)
//!   gedeconvolueerd. De verandering ΔL gaat naar de kanalen in verhouding tot de kleur van
//!   het signaal boven de achtergrond (kanaal − achtergrondmodel, vervaagd over één FWHM);
//!   bij weinig signaal wordt dat geleidelijk een neutrale verdeling. Zo houdt een ster met
//!   halo zijn kleur. Boven 1 worden de kanalen samen teruggeschaald (tint blijft). Optie:
//!   elk kanaal apart (geen garantie op kleurbehoud, vooral niet waar een kanaal afkapt).
//!
//! **Snelheid** (eigen keuze uit standaardtechnieken): de kern (afgekapt waar het profiel
//! < 10⁻⁵ van de top is, straal ≤ 128 px, daarna genormaliseerd) wordt via FFT toegepast op
//! overlappende tegels ("overlap-save"): elke tegel van n×n (macht van 2, gekozen op de
//! laagste rekentijd) heeft een rand van de kernstraal, dus de uitkomst is op
//! afrondingsfouten na (< 10⁻⁵, zie test) gelijk aan directe convolutie met spiegelende rand.
//! De FFT is een eigen radix-2 (Cooley & Tukey 1965); twee reële tegels delen één complexe
//! FFT, wat kan omdat een puntsymmetrische kern een reëel spectrum heeft (daardoor ook
//! Hᵀ = H). Tegelstroken en pixelbewerkingen lopen parallel met `std::thread::scope`.
//! Gemeten: PSF meten + 20 iteraties op 5472×3648×3 in ongeveer 13 s (release, 4 threads).
//!
//! Beperkingen: de PSF is overal in het beeld gelijk; de ruis σ is één getal (geen
//! Poissonterm), dus in heldere nevels dempt de drempel relatief minder; sterren die na
//! deconvolutie boven 1 uitkomen worden afgekapt (dan klopt de flux daar niet meer).

use crate::image::Image;
use crate::stars::{self, DetectOptions, Star};
use nachtwacht_i18n::tr;
use std::sync::Mutex;

/// Kern wordt afgekapt waar het profiel onder deze fractie van de top zakt.
const KERNEL_EPS: f32 = 1e-5;
/// Grootste kernstraal in pixels (tegels van hoogstens 1024 px blijven dan zinvol).
const MAX_KERNEL_RADIUS: usize = 128;

fn threads() -> usize {
    std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(4)
}

// ---------------------------------------------------------------------------------------
// PSF
// ---------------------------------------------------------------------------------------

/// Vorm van het sterprofiel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Profile {
    /// Moffat (1969): `I(r) = (1 + (r/α)²)^(−β)`; grote β nadert een Gauss.
    Moffat {
        beta: f32,
    },
    Gaussian,
}

/// Puntspreidingsfunctie (PSF): elliptisch Moffat- of Gaussprofiel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Psf {
    profile: Profile,
    fwhm_major: f32,
    fwhm_minor: f32,
    /// Hoek van de lange as t.o.v. de x-as, in radialen.
    angle: f32,
    stars: usize,
}

impl Psf {
    /// Rond Moffatprofiel.
    pub fn moffat(fwhm: f32, beta: f32) -> Self {
        Self::elliptical(Profile::Moffat { beta }, fwhm, fwhm, 0.0)
    }

    /// Rond Gaussprofiel.
    pub fn gaussian(fwhm: f32) -> Self {
        Self::elliptical(Profile::Gaussian, fwhm, fwhm, 0.0)
    }

    /// Elliptisch profiel; `angle` (radialen) is de richting van de lange as.
    pub fn elliptical(profile: Profile, fwhm_major: f32, fwhm_minor: f32, angle: f32) -> Self {
        let (fwhm_major, fwhm_minor, angle) = if fwhm_minor > fwhm_major {
            (fwhm_minor, fwhm_major, angle + std::f32::consts::FRAC_PI_2)
        } else {
            (fwhm_major, fwhm_minor, angle)
        };
        Self {
            profile,
            fwhm_major,
            fwhm_minor,
            angle,
            stars: 0,
        }
    }

    /// Gemiddelde FWHM (meetkundig gemiddelde van beide assen), in pixels.
    pub fn fwhm(&self) -> f32 {
        (self.fwhm_major * self.fwhm_minor).sqrt()
    }

    pub fn fwhm_major(&self) -> f32 {
        self.fwhm_major
    }

    pub fn fwhm_minor(&self) -> f32 {
        self.fwhm_minor
    }

    /// Richting van de lange as in radialen.
    pub fn angle(&self) -> f32 {
        self.angle
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    /// Moffat-β, of `None` bij een Gaussprofiel.
    pub fn beta(&self) -> Option<f32> {
        match self.profile {
            Profile::Moffat { beta } => Some(beta),
            Profile::Gaussian => None,
        }
    }

    /// Aantal sterren waarop de meting berust (0 bij een handmatige PSF).
    pub fn stars_used(&self) -> usize {
        self.stars
    }

    /// Korte as / lange as (1 = rond).
    pub fn roundness(&self) -> f32 {
        if self.fwhm_major > 0.0 {
            self.fwhm_minor / self.fwhm_major
        } else {
            0.0
        }
    }

    /// Profielwaarde (top = 1) op afstand (dx, dy) van het midden.
    pub fn value(&self, dx: f32, dy: f32) -> f32 {
        let (s, c) = self.angle.sin_cos();
        let u = (dx * c + dy * s) / self.fwhm_major;
        let v = (-dx * s + dy * c) / self.fwhm_minor;
        let q = u * u + v * v;
        match self.profile {
            Profile::Moffat { beta } => {
                let k = 2f32.powf(1.0 / beta) - 1.0;
                (1.0 + 4.0 * k * q).powf(-beta)
            }
            Profile::Gaussian => (-4.0 * std::f32::consts::LN_2 * q).exp(),
        }
    }

    /// Straal waarbuiten het profiel onder 10⁻⁵ van de top ligt (hoogstens 128 px).
    pub fn support_radius(&self) -> usize {
        let r = match self.profile {
            Profile::Moffat { beta } => {
                let k = 2f32.powf(1.0 / beta) - 1.0;
                let alpha = self.fwhm_major / (2.0 * k.sqrt());
                alpha * (KERNEL_EPS.powf(-1.0 / beta) - 1.0).max(0.0).sqrt()
            }
            Profile::Gaussian => self.fwhm_major / 2.3548 * (2.0 * (1.0 / KERNEL_EPS).ln()).sqrt(),
        };
        if r.is_finite() {
            (r.ceil() as usize).clamp(1, MAX_KERNEL_RADIUS)
        } else {
            MAX_KERNEL_RADIUS
        }
    }

    /// Genormaliseerde kern (som 1) van `(2·radius + 1)²` waarden, rij voor rij, bemonsterd
    /// in de pixelmiddens.
    pub fn kernel(&self, radius: usize) -> Vec<f32> {
        let r = radius as isize;
        let mut k: Vec<f32> = (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| (dx as f32, dy as f32)))
            .map(|(dx, dy)| self.value(dx, dy))
            .collect();
        let s: f64 = k.iter().map(|&v| v as f64).sum();
        if s > 0.0 {
            for v in &mut k {
                *v = (*v as f64 / s) as f32;
            }
        }
        k
    }

    fn validate(&self) -> Result<(), String> {
        let ok_f = |f: f32| f.is_finite() && (0.3..=60.0).contains(&f);
        if !ok_f(self.fwhm_major) || !ok_f(self.fwhm_minor) || !self.angle.is_finite() {
            return Err(tr!("Ongeldige PSF: FWHM moet tussen 0,3 en 60 pixels liggen").to_string());
        }
        if let Profile::Moffat { beta } = self.profile {
            if !(beta.is_finite() && (0.5..=50.0).contains(&beta)) {
                return Err(tr!("Ongeldige PSF: Moffat-β moet tussen 0,5 en 50 liggen").to_string());
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------
// FFT en convolutie in overlappende tegels
// ---------------------------------------------------------------------------------------

/// Radix-2 FFT (Cooley & Tukey 1965), iteratief, met reëel en imaginair deel apart.
struct Fft {
    n: usize,
    rev: Vec<u32>,
    /// Draaifactoren per trap: trap met halve lengte `h` staat op `h−1 .. 2h−1`.
    tw_re: Vec<f32>,
    tw_im: Vec<f32>,
}

impl Fft {
    fn new(n: usize) -> Self {
        debug_assert!(n.is_power_of_two() && n >= 2);
        let bits = n.trailing_zeros();
        let rev = (0..n as u32)
            .map(|i| i.reverse_bits() >> (32 - bits))
            .collect();
        let mut tw_re = vec![0f32; n - 1];
        let mut tw_im = vec![0f32; n - 1];
        let mut half = 1;
        while half < n {
            for k in 0..half {
                let a = -std::f64::consts::PI * k as f64 / half as f64;
                tw_re[half - 1 + k] = a.cos() as f32;
                tw_im[half - 1 + k] = a.sin() as f32;
            }
            half *= 2;
        }
        Self {
            n,
            rev,
            tw_re,
            tw_im,
        }
    }

    /// Voorwaartse transformatie, ter plekke. De inverse (maal n) krijg je door `re` en
    /// `im` verwisseld door te geven.
    fn run(&self, re: &mut [f32], im: &mut [f32]) {
        for (i, &j) in self.rev.iter().enumerate() {
            let j = j as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut half = 1;
        while half < self.n {
            let wr = &self.tw_re[half - 1..2 * half - 1];
            let wi = &self.tw_im[half - 1..2 * half - 1];
            for (cr, ci) in re
                .chunks_exact_mut(2 * half)
                .zip(im.chunks_exact_mut(2 * half))
            {
                let (ar, br) = cr.split_at_mut(half);
                let (ai, bi) = ci.split_at_mut(half);
                // gewone lus: ook zonder optimalisatie (tests) snel genoeg
                let mut k = 0;
                while k < half {
                    let (xr, xi) = (br[k], bi[k]);
                    let tr = xr * wr[k] - xi * wi[k];
                    let ti = xr * wi[k] + xi * wr[k];
                    br[k] = ar[k] - tr;
                    bi[k] = ai[k] - ti;
                    ar[k] += tr;
                    ai[k] += ti;
                    k += 1;
                }
            }
            half *= 2;
        }
    }
}

/// Vierkante matrix `n × n` ter plekke transponeren, in blokken (cachevriendelijk).
fn transpose(m: &mut [f32], n: usize) {
    const B: usize = 32;
    for bi in (0..n).step_by(B) {
        for bj in (bi..n).step_by(B) {
            for i in bi..(bi + B).min(n) {
                let j0 = if bi == bj { i + 1 } else { bj };
                for j in j0..(bj + B).min(n) {
                    m.swap(i * n + j, j * n + i);
                }
            }
        }
    }
}

/// Spiegelen aan de rand (zonder de randpixel te herhalen).
fn mirror(i: isize, n: usize) -> usize {
    if n == 1 {
        return 0;
    }
    let p = 2 * (n as isize - 1);
    let mut i = i.rem_euclid(p);
    if i >= n as isize {
        i = p - i;
    }
    i as usize
}

/// Convolutie met een vaste, puntsymmetrische kern via FFT op overlappende tegels
/// ("overlap-save"). Twee reële tegels gaan samen in één complexe FFT (reëel en imaginair
/// deel); omdat de kern puntsymmetrisch is, is zijn spectrum reëel en blijven ze gescheiden.
struct ConvPlan {
    n: usize,
    r: usize,
    core: usize,
    fft: Fft,
    /// Reëel spectrum van de kern, gedeeld door n², in de (getransponeerde) volgorde van
    /// [`ConvPlan::forward`].
    spec: Vec<f32>,
}

impl ConvPlan {
    fn new(kernel: &[f32], r: usize, w: usize, h: usize) -> Self {
        // tegelgrootte met de laagste geschatte rekentijd
        let mut best = (f64::MAX, 8usize);
        let mut n = 8usize;
        while n <= 4096 {
            if n >= 2 * r + 8 {
                let core = n - 2 * r;
                let tiles = w.div_ceil(core) * h.div_ceil(core);
                let cost = tiles as f64 * (n * n) as f64 * (n.trailing_zeros() as f64 + 2.0);
                if cost < best.0 {
                    best = (cost, n);
                }
            }
            n *= 2;
        }
        let n = best.1;
        let fft = Fft::new(n);
        let mut re = vec![0f32; n * n];
        let mut im = vec![0f32; n * n];
        let side = 2 * r + 1;
        for (j, row) in kernel.chunks_exact(side).enumerate() {
            let yy = (j as isize - r as isize).rem_euclid(n as isize) as usize;
            for (i, &v) in row.iter().enumerate() {
                let xx = (i as isize - r as isize).rem_euclid(n as isize) as usize;
                re[yy * n + xx] += v;
            }
        }
        let mut plan = Self {
            n,
            r,
            core: n - 2 * r,
            fft,
            spec: vec![],
        };
        plan.forward(&mut re, &mut im);
        let scale = 1.0 / (n * n) as f32;
        plan.spec = re.iter().map(|v| v * scale).collect();
        plan
    }

    fn forward(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for (r, i) in re.chunks_exact_mut(n).zip(im.chunks_exact_mut(n)) {
            self.fft.run(r, i);
        }
        transpose(re, n);
        transpose(im, n);
        for (r, i) in re.chunks_exact_mut(n).zip(im.chunks_exact_mut(n)) {
            self.fft.run(r, i);
        }
    }

    fn inverse(&self, re: &mut [f32], im: &mut [f32]) {
        let n = self.n;
        for (r, i) in re.chunks_exact_mut(n).zip(im.chunks_exact_mut(n)) {
            self.fft.run(i, r);
        }
        transpose(re, n);
        transpose(im, n);
        for (r, i) in re.chunks_exact_mut(n).zip(im.chunks_exact_mut(n)) {
            self.fft.run(i, r);
        }
    }

    /// Tegel met linkerbovenhoek (kern) `(x0, y0)` inclusief rand `r` in `buf` zetten.
    fn fill(&self, buf: &mut [f32], src: &[f32], w: usize, h: usize, x0: usize, y0: usize) {
        let (n, r) = (self.n, self.r as isize);
        let xs: Vec<usize> = (0..n)
            .map(|i| mirror(x0 as isize + i as isize - r, w))
            .collect();
        for (j, row) in buf.chunks_exact_mut(n).enumerate() {
            let sy = mirror(y0 as isize + j as isize - r, h);
            let srow = &src[sy * w..(sy + 1) * w];
            for (b, &sx) in row.iter_mut().zip(&xs) {
                *b = srow[sx];
            }
        }
    }

    /// `dst = kern ⊛ src` (spiegelende rand), verdeeld over threads per strook tegels.
    fn convolve(&self, src: &[f32], dst: &mut [f32], w: usize, h: usize) {
        let (n, core) = (self.n, self.core);
        let jobs: Vec<(usize, &mut [f32])> = dst.chunks_mut(core * w).enumerate().collect();
        let njobs = jobs.len();
        let jobs = Mutex::new(jobs);
        std::thread::scope(|sc| {
            for _ in 0..threads().min(njobs) {
                let jobs = &jobs;
                sc.spawn(move || {
                    let mut re = vec![0f32; n * n];
                    let mut im = vec![0f32; n * n];
                    loop {
                        let job = jobs.lock().map(|mut j| j.pop()).unwrap_or(None);
                        let Some((b, band)) = job else { break };
                        let y0 = b * core;
                        let bh = band.len() / w;
                        let xs: Vec<usize> = (0..w).step_by(core).collect();
                        for pair in xs.chunks(2) {
                            self.fill(&mut re, src, w, h, pair[0], y0);
                            if let Some(&x1) = pair.get(1) {
                                self.fill(&mut im, src, w, h, x1, y0);
                            } else {
                                im.fill(0.0);
                            }
                            self.forward(&mut re, &mut im);
                            for ((a, b), k) in re.iter_mut().zip(im.iter_mut()).zip(&self.spec) {
                                *a *= k;
                                *b *= k;
                            }
                            self.inverse(&mut re, &mut im);
                            for (t, &x0) in pair.iter().enumerate() {
                                let buf = if t == 0 { &re } else { &im };
                                let cw = core.min(w - x0);
                                for j in 0..bh {
                                    let s = (j + self.r) * n + self.r;
                                    band[j * w + x0..j * w + x0 + cw]
                                        .copy_from_slice(&buf[s..s + cw]);
                                }
                            }
                        }
                    }
                });
            }
        });
    }
}

/// Bewerking per rijenblok over alle threads; `f(beginindex, blok)`.
fn par_rows<F>(out: &mut [f32], w: usize, f: F)
where
    F: Fn(usize, &mut [f32]) + Sync,
{
    let h = out.len() / w.max(1);
    let rows = h.div_ceil(threads()).max(1);
    std::thread::scope(|sc| {
        for (k, chunk) in out.chunks_mut(rows * w).enumerate() {
            let f = &f;
            sc.spawn(move || f(k * rows * w, chunk));
        }
    });
}

/// Als [`par_rows`], met twee uitvoerbuffers van gelijke lengte.
fn par_rows2<T, U, F>(a: &mut [T], b: &mut [U], w: usize, f: F)
where
    T: Send,
    U: Send,
    F: Fn(usize, &mut [T], &mut [U]) + Sync,
{
    let h = a.len() / w.max(1);
    let rows = h.div_ceil(threads()).max(1);
    std::thread::scope(|sc| {
        for (k, (ca, cb)) in a
            .chunks_mut(rows * w)
            .zip(b.chunks_mut(rows * w))
            .enumerate()
        {
            let f = &f;
            sc.spawn(move || f(k * rows * w, ca, cb));
        }
    });
}

// ---------------------------------------------------------------------------------------
// PSF meten: Moffat-fit per ster (Levenberg–Marquardt)
// ---------------------------------------------------------------------------------------

/// Parameters: achtergrond, amplitude, x₀, y₀, a, b, c, β met
/// `I = B + A·(1 + a·dx² + 2b·dx·dy + c·dy²)^(−β)`.
const NP: usize = 8;

fn moffat_eval(p: &[f64; NP], dx: f64, dy: f64, jac: Option<&mut [f64; NP]>) -> f64 {
    let (x, y) = (dx - p[2], dy - p[3]);
    let q = (p[4] * x * x + 2.0 * p[5] * x * y + p[6] * y * y).max(-0.999);
    let l = (1.0 + q).ln();
    let u = (-p[7] * l).exp();
    if let Some(j) = jac {
        let g = -p[1] * p[7] * u / (1.0 + q);
        j[0] = 1.0;
        j[1] = u;
        j[2] = g * (-2.0 * p[4] * x - 2.0 * p[5] * y);
        j[3] = g * (-2.0 * p[5] * x - 2.0 * p[6] * y);
        j[4] = g * x * x;
        j[5] = g * 2.0 * x * y;
        j[6] = g * y * y;
        j[7] = -p[1] * u * l;
    }
    p[0] + p[1] * u
}

/// Los `A·x = b` op (Gauss-eliminatie met spilkeuze); `None` als `A` singulier is.
fn solve(mut a: [[f64; NP]; NP], mut b: [f64; NP]) -> Option<[f64; NP]> {
    for col in 0..NP {
        let piv = (col..NP).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for row in col + 1..NP {
            let f = a[row][col] / a[col][col];
            let pivot_row = a[col];
            for (v, pv) in a[row].iter_mut().zip(pivot_row).skip(col) {
                *v -= f * pv;
            }
            b[row] -= f * b[col];
        }
    }
    let mut x = [0f64; NP];
    for row in (0..NP).rev() {
        let s: f64 = (row + 1..NP).map(|k| a[row][k] * x[k]).sum();
        x[row] = (b[row] - s) / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

fn params_ok(p: &[f64; NP], size: f64) -> bool {
    p.iter().all(|v| v.is_finite())
        && p[1] > 0.0
        && p[4] > 0.0
        && p[6] > 0.0
        && p[4] * p[6] > p[5] * p[5]
        && (0.6..=25.0).contains(&p[7])
        && p[2] > 0.0
        && p[3] > 0.0
        && p[2] < size
        && p[3] < size
}

/// Moffat-fit op een stempel (`size × size`, rij voor rij). Geeft de parameters terug.
fn fit_moffat(stamp: &[f32], size: usize, p0: [f64; NP]) -> Option<[f64; NP]> {
    let cost_of = |p: &[f64; NP]| -> f64 {
        let mut c = 0.0;
        for (i, &v) in stamp.iter().enumerate() {
            let d = v as f64 - moffat_eval(p, (i % size) as f64, (i / size) as f64, None);
            c += d * d;
        }
        c
    };
    let mut p = p0;
    let mut cost = cost_of(&p);
    let mut lambda = 1e-3;
    for _ in 0..80 {
        let mut jtj = [[0f64; NP]; NP];
        let mut jtr = [0f64; NP];
        let mut j = [0f64; NP];
        for (i, &v) in stamp.iter().enumerate() {
            let m = moffat_eval(&p, (i % size) as f64, (i / size) as f64, Some(&mut j));
            let r = v as f64 - m;
            for ((row, t), ja) in jtj.iter_mut().zip(jtr.iter_mut()).zip(j) {
                *t += ja * r;
                for (v, jb) in row.iter_mut().zip(j) {
                    *v += ja * jb;
                }
            }
        }
        let mut accepted = false;
        for _ in 0..12 {
            let mut m = jtj;
            for (a, row) in m.iter_mut().enumerate() {
                row[a] += lambda * jtj[a][a].max(1e-12);
            }
            if let Some(d) = solve(m, jtr) {
                let mut q = p;
                for (v, dv) in q.iter_mut().zip(d) {
                    *v += dv;
                }
                if params_ok(&q, size as f64) {
                    let c = cost_of(&q);
                    if c < cost {
                        let gain = (cost - c) / cost.max(1e-300);
                        p = q;
                        cost = c;
                        lambda = (lambda / 3.0).max(1e-9);
                        accepted = true;
                        if gain < 1e-9 {
                            return Some(p);
                        }
                        break;
                    }
                }
            }
            lambda *= 4.0;
        }
        if !accepted {
            break;
        }
    }
    Some(p)
}

/// Resultaat van één ster: elementen van de halve-maximum-ellips `xᵀMx = 1` en β.
#[derive(Debug, Clone, Copy)]
struct StarFit {
    m: [f64; 3],
    beta: f64,
}

/// Ellips-elementen naar (FWHM lange as, FWHM korte as, hoek lange as).
fn ellipse_axes(m: [f64; 3]) -> Option<(f64, f64, f64)> {
    let (p, q, r) = (m[0], m[1], m[2]);
    let tr = p + r;
    let det = ((p - r) * (p - r) / 4.0 + q * q).sqrt();
    let (l1, l2) = (tr / 2.0 + det, tr / 2.0 - det);
    if l2 <= 0.0 || !l1.is_finite() {
        return None;
    }
    // eigenvector van de grootste eigenwaarde ligt op ½·atan2(2q, p−r); de lange as
    // (kleinste eigenwaarde) staat daar loodrecht op
    let angle = 0.5 * (2.0 * q).atan2(p - r) + std::f64::consts::FRAC_PI_2;
    Some((2.0 / l2.sqrt(), 2.0 / l1.sqrt(), angle))
}

/// Meet de PSF in een helderheidsvlak aan de hand van gevonden sterren.
///
/// Kiest geïsoleerde, onverzadigde, ronde sterren met goede S/R, past per ster een
/// elliptisch Moffatprofiel (Levenberg–Marquardt) en neemt per grootheid de mediaan.
/// `None` als minder dan drie sterren een bruikbare fit geven.
pub fn estimate_psf(p: &[f32], w: usize, h: usize, stars: &[Star]) -> Option<Psf> {
    if p.len() != w * h || stars.len() < 3 || w < 16 || h < 16 {
        return None;
    }
    let sigma = crate::stack::fine_noise(p, w, h).max(1e-9);
    let fwhm_med = stars::median_fwhm(stars).max(1.0);
    let rounds: Vec<f32> = stars.iter().map(|s| s.roundness).collect();
    let round_med = crate::stats::median(&rounds);
    let half = (2.5 * fwhm_med).ceil().clamp(6.0, 25.0) as usize;
    let size = 2 * half + 1;
    let iso = half as f32 + 3.0 * fwhm_med;

    let mut fits = vec![];
    let mut stamp = vec![0f32; size * size];
    for s in stars {
        if fits.len() >= 60 {
            break;
        }
        if s.peak < 15.0 * sigma
            || s.roundness < (round_med - 0.15).max(0.5)
            || s.fwhm < 0.6 * fwhm_med
            || s.fwhm > 1.6 * fwhm_med
        {
            continue;
        }
        let (cx, cy) = (s.x.round() as isize, s.y.round() as isize);
        let hh = half as isize;
        if cx - hh < 0 || cy - hh < 0 || cx + hh >= w as isize || cy + hh >= h as isize {
            continue;
        }
        // geïsoleerd: geen noemenswaardige buur binnen de stempel plus marge
        let crowded = stars.iter().any(|t| {
            let d2 = (t.x - s.x).powi(2) + (t.y - s.y).powi(2);
            d2 > 0.25 && d2 < iso * iso && t.peak > 0.05 * s.peak
        });
        if crowded {
            continue;
        }
        for (j, row) in stamp.chunks_exact_mut(size).enumerate() {
            let y = (cy - hh) as usize + j;
            let x0 = (cx - hh) as usize;
            row.copy_from_slice(&p[y * w + x0..y * w + x0 + size]);
        }
        // verzadigd: afgevlakte top (meerdere pixels precies op het maximum) of ≥ 0,98
        let top = stamp.iter().copied().fold(f32::MIN, f32::max);
        let plateau = stamp.iter().filter(|&&v| v >= top * (1.0 - 1e-5)).count();
        if top >= 0.98 || (plateau >= 2 && top > 0.0) || !top.is_finite() {
            continue;
        }
        let mut border: Vec<f32> = stamp
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let (x, y) = (i % size, i / size);
                x == 0 || y == 0 || x == size - 1 || y == size - 1
            })
            .map(|(_, &v)| v)
            .collect();
        let bg = crate::stats::median(&border) as f64;
        border.clear();
        let beta0 = 3.0f64;
        let k0 = 2f64.powf(1.0 / beta0) - 1.0;
        let a0 = 4.0 * k0 / (s.fwhm as f64).powi(2);
        let p0 = [
            bg,
            (top as f64 - bg).max(1e-6),
            s.x as f64 - (cx - hh) as f64,
            s.y as f64 - (cy - hh) as f64,
            a0,
            0.0,
            a0,
            beta0,
        ];
        let Some(f) = fit_moffat(&stamp, size, p0) else {
            continue;
        };
        if (f[2] - p0[2]).abs() > 2.0 || (f[3] - p0[3]).abs() > 2.0 || f[1] < 10.0 * sigma as f64 {
            continue;
        }
        let k = 2f64.powf(1.0 / f[7]) - 1.0;
        let m = [f[4] / k, f[5] / k, f[6] / k];
        let Some((fmaj, fmin, _)) = ellipse_axes(m) else {
            continue;
        };
        let fw = (fmaj * fmin).sqrt();
        if !(0.4 * fwhm_med as f64..=3.0 * fwhm_med as f64).contains(&fw) || fmin / fmaj < 0.3 {
            continue;
        }
        fits.push(StarFit { m, beta: f[7] });
    }
    if fits.len() < 3 {
        return None;
    }
    let med = |f: &dyn Fn(&StarFit) -> f64| {
        let v: Vec<f32> = fits.iter().map(|s| f(s) as f32).collect();
        crate::stats::median(&v) as f64
    };
    let m = [med(&|s| s.m[0]), med(&|s| s.m[1]), med(&|s| s.m[2])];
    let beta = med(&|s| s.beta);
    let (fmaj, fmin, angle) = ellipse_axes(m)?;
    let mut psf = Psf::elliptical(
        Profile::Moffat { beta: beta as f32 },
        fmaj as f32,
        fmin as f32,
        angle as f32,
    );
    psf.stars = fits.len();
    psf.validate().ok()?;
    Some(psf)
}

/// Sterren zoeken in de helderheid van `img` en daaruit de PSF meten.
pub fn measure_psf(img: &Image) -> Option<Psf> {
    let lum = stars::luminance(img);
    let opts = DetectOptions {
        threshold: 5.0,
        max_stars: 1000,
    };
    let found = stars::detect(&lum, img.width, img.height, &opts);
    estimate_psf(&lum, img.width, img.height, &found)
}

// ---------------------------------------------------------------------------------------
// Deconvolutie
// ---------------------------------------------------------------------------------------

/// Instellingen voor [`deconvolve`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeconvOptions {
    /// Aantal Richardson–Lucy-iteraties (0 = niets doen).
    pub iterations: usize,
    /// Sterkte λ van de totale-variatieregularisatie (Dey et al. 2006); 0 = uit.
    pub regularization: f32,
    /// Drempel in σ van de ruis: waar het model binnen deze afwijking van de data ligt,
    /// wordt de update gedempt (White 1994); 0 = geen demping.
    pub noise_threshold: f32,
    /// Sterbescherming 0..1 tegen donkere ringen rond heldere en verzadigde sterren.
    pub star_protection: f32,
    /// Menging met het origineel: 0 = origineel, 1 = volledig resultaat.
    pub amount: f32,
    /// Elk kleurkanaal apart deconvolueren in plaats van alleen de helderheid.
    pub per_channel: bool,
}

impl Default for DeconvOptions {
    fn default() -> Self {
        Self {
            iterations: 20,
            regularization: 0.002,
            noise_threshold: 2.0,
            star_protection: 1.0,
            amount: 1.0,
            per_channel: false,
        }
    }
}

/// Verzadigde pixels en hun samenhangende gebieden (x, y, oppervlak).
struct Saturation {
    mask: Vec<bool>,
    blobs: Vec<(f32, f32, f32)>,
}

/// Verzadigde pixels: per kanaal een plateau van minstens drie pixels op het maximum.
fn saturated_pixels(img: &Image) -> Vec<bool> {
    let n = img.plane_len();
    let mut sat = vec![false; n];
    for c in 0..img.channels {
        let p = img.plane(c);
        let m = p
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(f32::MIN, f32::max);
        if m <= 0.0 {
            continue;
        }
        let level = m * (1.0 - 1e-4);
        if p.iter().filter(|&&v| v >= level).count() < 3 {
            continue;
        }
        for (s, &v) in sat.iter_mut().zip(p) {
            *s |= v >= level;
        }
    }
    sat
}

/// Samenhangende gebieden (4-buren) van verzadigde pixels: (x, y, oppervlak).
fn blobs(sat: &[bool], w: usize, h: usize) -> Vec<(f32, f32, f32)> {
    let mut seen = vec![false; sat.len()];
    let mut out = vec![];
    let mut stack = vec![];
    for start in 0..sat.len() {
        if !sat[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        stack.push(start);
        let (mut sx, mut sy, mut n) = (0f64, 0f64, 0usize);
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            sx += x as f64;
            sy += y as f64;
            n += 1;
            let mut push = |j: usize| {
                if sat[j] && !seen[j] {
                    seen[j] = true;
                    stack.push(j);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < w {
                push(i + 1);
            }
            if y > 0 {
                push(i - w);
            }
            if y + 1 < h {
                push(i + w);
            }
        }
        out.push(((sx / n as f64) as f32, (sy / n as f64) as f32, n as f32));
    }
    out
}

/// Zachte schijf (straal `r`, overgang `soft`) met maximum in `m` zetten.
fn paint_disk(m: &mut [f32], w: usize, h: usize, cx: f32, cy: f32, r: f32, soft: f32) {
    let ext = (r + soft).ceil() as isize;
    let (x0, y0) = (cx.round() as isize, cy.round() as isize);
    for y in (y0 - ext).max(0)..=(y0 + ext).min(h as isize - 1) {
        for x in (x0 - ext).max(0)..=(x0 + ext).min(w as isize - 1) {
            let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
            let v = ((r - d) / soft + 0.5).clamp(0.0, 1.0);
            let o = &mut m[y as usize * w + x as usize];
            *o = o.max(v);
        }
    }
}

/// Beschermingsmaskers: ondergrens per pixel (−∞ = geen) en mengmasker voor verzadigde
/// sterren (1 = origineel terug).
fn protection(
    y: &[f32],
    w: usize,
    h: usize,
    fwhm: f32,
    sigma: f32,
    sat_blobs: &[(f32, f32, f32)],
    strength: f32,
) -> (Vec<f32>, Vec<f32>) {
    let n = w * h;
    let bright = 20.0 * sigma;
    let mut mb = vec![0f32; n];
    let mut ms = vec![0f32; n];
    if w >= 16 && h >= 16 {
        let opts = DetectOptions {
            threshold: 5.0,
            max_stars: 5000,
        };
        for s in stars::detect(y, w, h, &opts) {
            if s.peak > bright {
                let r = fwhm * (2.0 + (s.peak / bright).log2().min(6.0));
                paint_disk(&mut mb, w, h, s.x, s.y, r, fwhm);
            }
        }
    }
    for &(x, yy, area) in sat_blobs {
        let rb = (area / std::f32::consts::PI).sqrt();
        paint_disk(&mut mb, w, h, x, yy, 3.0 * rb + 8.0 * fwhm, fwhm);
        paint_disk(&mut ms, w, h, x, yy, 1.5 * rb + 2.0 * fwhm, fwhm);
    }
    let bg = if mb.iter().any(|&v| v > 0.0) {
        stars::background(y, w, h, 64)
    } else {
        vec![]
    };
    let floor = mb
        .iter()
        .enumerate()
        .map(|(i, &m)| {
            if m > 0.0 {
                y[i].min(bg[i]) - (1.0 - strength * m) * 10.0 * sigma
            } else {
                f32::NEG_INFINITY
            }
        })
        .collect();
    for v in &mut ms {
        *v *= strength;
    }
    (floor, ms)
}

/// Gemiddelde over 3×3 (rand: alleen de pixels binnen het beeld).
#[inline]
fn box3(p: &[f32], w: usize, h: usize, i: usize) -> f32 {
    let (x, y) = (i % w, i / w);
    let (xa, xb) = (x.saturating_sub(1), (x + 1).min(w - 1));
    let (ya, yb) = (y.saturating_sub(1), (y + 1).min(h - 1));
    let mut s = 0.0;
    for yy in ya..=yb {
        s += p[yy * w + xa..=yy * w + xb].iter().sum::<f32>();
    }
    s / ((xb - xa + 1) * (yb - ya + 1)) as f32
}

/// Divergentie van ∇x/|∇x| (voorwaartse verschillen, achterwaartse divergentie).
#[inline]
fn tv_div(x: &[f32], w: usize, h: usize, i: usize, eps2: f32) -> f32 {
    let unit = |i: usize| -> (f32, f32) {
        let (px, py) = (i % w, i / w);
        let gx = if px + 1 < w { x[i + 1] - x[i] } else { 0.0 };
        let gy = if py + 1 < h { x[i + w] - x[i] } else { 0.0 };
        let m = (gx * gx + gy * gy + eps2).sqrt();
        (gx / m, gy / m)
    };
    let (px, py) = (i % w, i / w);
    let (nx, ny) = unit(i);
    let left = if px > 0 { unit(i - 1).0 } else { 0.0 };
    let up = if py > 0 { unit(i - w).1 } else { 0.0 };
    nx - left + ny - up
}

/// Eén vlak deconvolueren. Geeft het resultaat (zonder `amount`) en de ruis σ.
fn deconvolve_plane(
    y_in: &[f32],
    w: usize,
    h: usize,
    plan: &ConvPlan,
    psf: &Psf,
    o: &DeconvOptions,
    sat: &Saturation,
) -> (Vec<f32>, f32) {
    let sat_blobs = &sat.blobs;
    let sat = &sat.mask;
    let n = w * h;
    let y: Vec<f32> = y_in
        .iter()
        .map(|&v| if v.is_finite() { v.max(0.0) } else { 0.0 })
        .collect();
    let sigma = crate::stack::fine_noise(&y, w, h).max(1e-6);
    let strength = o.star_protection.clamp(0.0, 1.0);
    let (floor, ms) = if strength > 0.0 {
        let (f, m) = protection(&y, w, h, psf.fwhm(), sigma, sat_blobs, strength);
        (Some(f), Some(m))
    } else {
        (None, None)
    };
    // verzadigde pixels tellen als ontbrekende data (alleen met sterbescherming)
    let use_sat = strength > 0.0 && sat.iter().any(|&s| s);
    let t2 = o.noise_threshold.max(0.0).powi(2);
    let inv_s2 = 1.0 / (sigma * sigma);
    let lambda = o.regularization.max(0.0);
    let eps2 = sigma * sigma;

    let mut x: Vec<f32> = y.iter().map(|&v| v.max(1e-7)).collect();
    let mut a = vec![0f32; n];
    let mut b = vec![0f32; n];
    let mut dw = vec![255u8; n];
    for _ in 0..o.iterations {
        // a = H·x (model)
        plan.convolve(&x, &mut a, w, h);
        if t2 > 0.0 {
            let a_ref = &a;
            par_rows(&mut b, w, |off, chunk| {
                for (k, v) in chunk.iter_mut().enumerate() {
                    let d = y[off + k] - a_ref[off + k];
                    *v = d * d * inv_s2;
                }
            });
        }
        // a = (gedempte) verhouding data/model; dw = dempingsfactor (255 = geen demping)
        {
            let b_ref = &b;
            par_rows2(&mut a, &mut dw, w, |off, chunk, dchunk| {
                for (k, (m, dv)) in chunk.iter_mut().zip(dchunk.iter_mut()).enumerate() {
                    let i = off + k;
                    if use_sat && sat[i] {
                        *m = 1.0;
                        *dv = 255;
                        continue;
                    }
                    let ratio = y[i] / m.max(1e-9);
                    let damp = if t2 > 0.0 {
                        let u = (box3(b_ref, w, h, i) / t2).min(1.0);
                        // White (1994): U^(N−1)·(N − (N−1)·U) met N = 10
                        u.powi(9) * (10.0 - 9.0 * u)
                    } else {
                        1.0
                    };
                    *m = 1.0 + damp * (ratio - 1.0);
                    *dv = (damp * 255.0 + 0.5) as u8;
                }
            });
        }
        // b = Hᵀ·verhouding (kern puntsymmetrisch, dus Hᵀ = H)
        plan.convolve(&a, &mut b, w, h);
        if lambda > 0.0 {
            let (x_ref, dw_ref) = (&x, &dw);
            par_rows(&mut a, w, |off, chunk| {
                for (k, v) in chunk.iter_mut().enumerate() {
                    let i = off + k;
                    // TV alleen waar Richardson–Lucy ook werkt (eigen keuze)
                    let l = lambda * dw_ref[i] as f32 / 255.0;
                    *v = (1.0 - l * tv_div(x_ref, w, h, i, eps2)).clamp(0.5, 2.0);
                }
            });
        }
        let (a_ref, b_ref) = (&a, &b);
        let floor_ref = floor.as_deref();
        par_rows(&mut x, w, |off, chunk| {
            for (k, xv) in chunk.iter_mut().enumerate() {
                let i = off + k;
                let mut v = *xv * b_ref[i];
                if lambda > 0.0 {
                    v /= a_ref[i];
                }
                if let Some(f) = floor_ref {
                    v = v.max(f[i]);
                }
                *xv = if v.is_finite() {
                    v.max(1e-9)
                } else {
                    y[i].max(1e-9)
                };
            }
        });
    }
    // flux behouden (buiten de verzadigde sterren, waar de data niet klopt)
    let (mut sy, mut sx) = (0f64, 0f64);
    for i in 0..n {
        let wgt = 1.0 - ms.as_ref().map_or(0.0, |m| m[i]) as f64;
        sy += wgt * y[i] as f64;
        sx += wgt * x[i] as f64;
    }
    let scale = if sx > 0.0 { (sy / sx) as f32 } else { 1.0 };
    for (i, v) in x.iter_mut().enumerate() {
        *v *= scale;
        if let Some(m) = &ms {
            *v += m[i] * (y[i] - *v);
        }
    }
    (x, sigma)
}

/// Deconvolutie van lineaire data met de gegeven PSF (geregulariseerde Richardson–Lucy).
///
/// Kleurbeelden: standaard wordt alleen de helderheid (gemiddelde van de kanalen)
/// gedeconvolueerd en wordt elk kanaal met dezelfde factor vermenigvuldigd, zodat de
/// kleurverhoudingen gelijk blijven; met `per_channel` elk kanaal apart.
pub fn deconvolve(img: &Image, psf: &Psf, o: &DeconvOptions) -> Result<Image, String> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || img.channels == 0 {
        return Err(tr!("Leeg beeld").to_string());
    }
    if img.data.len() != w * h * img.channels {
        return Err(tr!("Beeldgegevens kloppen niet met de afmetingen").to_string());
    }
    psf.validate()?;
    if o.iterations > 500 {
        return Err(tr!("Te veel iteraties (hoogstens 500)").to_string());
    }
    let finite = [
        o.regularization,
        o.noise_threshold,
        o.star_protection,
        o.amount,
    ];
    if finite.iter().any(|v| !v.is_finite() || *v < 0.0) {
        return Err(tr!("Ongeldige instelling voor deconvolutie").to_string());
    }
    if o.regularization > 0.1 {
        return Err(tr!("Regularisatie te sterk (hoogstens 0,1)").to_string());
    }
    let amount = o.amount.min(1.0);
    if o.iterations == 0 || amount <= 0.0 {
        return Ok(img.clone());
    }
    let r = psf.support_radius();
    let plan = ConvPlan::new(&psf.kernel(r), r, w, h);
    let mask = saturated_pixels(img);
    let sat = Saturation {
        blobs: blobs(&mask, w, h),
        mask,
    };
    let mut out = img.clone();
    let run = |p: &[f32]| deconvolve_plane(p, w, h, &plan, psf, o, &sat);
    if img.channels == 1 || o.per_channel {
        for c in 0..img.channels {
            let (x, _) = run(img.plane(c));
            for (v, d) in out.plane_mut(c).iter_mut().zip(x) {
                *v += amount * (d - *v);
            }
        }
    } else {
        let lum = stars::luminance(img);
        let (x, sigma) = run(&lum);
        let np = img.plane_len();
        let nc = img.channels;
        // kleur van het signaal: (kanaal − achtergrond), vervaagd over ongeveer één FWHM
        let sb = psf.fwhm().max(1.0);
        let chroma: Vec<Vec<f32>> = std::thread::scope(|sc| {
            let handles: Vec<_> = (0..nc)
                .map(|c| {
                    sc.spawn(move || {
                        let p = img.plane(c);
                        let bg = stars::background(p, w, h, 64);
                        let d: Vec<f32> = p.iter().zip(&bg).map(|(v, b)| v - b).collect();
                        let mut s = crate::mask::gaussian_blur(&d, w, h, sb);
                        for v in &mut s {
                            *v = v.max(0.0);
                        }
                        s
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|t| t.join().unwrap_or_default())
                .collect()
        });
        if chroma.iter().any(|c| c.len() != np) {
            return Err(tr!("Kleurverwerking mislukt").to_string());
        }
        // De verandering van de helderheid ΔL wordt over de kanalen verdeeld naar die kleur
        // (gewichten met gemiddelde 1), zodat een ster met halo één kleur houdt; waar
        // nauwelijks signaal is gaat het geleidelijk over in een neutrale verdeling.
        let eps = 3.0 * sigma / (2.0 * std::f32::consts::PI.sqrt() * sb);
        let mut sig = vec![0f32; nc];
        for i in 0..np {
            let dl = amount * (x[i] - lum[i].max(0.0));
            let mut sl = 0.0;
            for (sv, ch) in sig.iter_mut().zip(&chroma) {
                *sv = ch[i];
                sl += *sv / nc as f32;
            }
            let mut top = 0f32;
            for (c, &sv) in sig.iter().enumerate() {
                let wc = (sv + eps) / (sl + eps);
                let nv = img.data[c * np + i].max(0.0) + dl * wc;
                out.data[c * np + i] = nv;
                top = top.max(nv);
            }
            // samen terugschalen boven 1, zodat de tint behouden blijft
            if top > 1.0 {
                for c in 0..nc {
                    out.data[c * np + i] /= top;
                }
            }
        }
    }
    out.clamp01();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::tests::gauss;

    const BG: f32 = 0.05;
    const NOISE: f32 = 0.002;

    /// Ster met totale flux `flux` (PSF genormaliseerd) bij (x, y) optellen.
    fn add_star(p: &mut [f32], w: usize, h: usize, psf: &Psf, x: f32, y: f32, flux: f32) {
        let r = psf.support_radius() as isize;
        // normalisatie over het volle (afgekapte) profiel
        let mut norm = 0.0;
        for dy in -r..=r {
            for dx in -r..=r {
                norm += psf.value(dx as f32, dy as f32);
            }
        }
        let (cx, cy) = (x.round() as isize, y.round() as isize);
        for yy in (cy - r).max(0)..=(cy + r).min(h as isize - 1) {
            for xx in (cx - r).max(0)..=(cx + r).min(w as isize - 1) {
                p[yy as usize * w + xx as usize] +=
                    flux * psf.value(xx as f32 - x, yy as f32 - y) / norm;
            }
        }
    }

    fn convolve(p: &[f32], w: usize, h: usize, psf: &Psf) -> Vec<f32> {
        let r = psf.support_radius();
        let plan = ConvPlan::new(&psf.kernel(r), r, w, h);
        let mut out = vec![0f32; w * h];
        plan.convolve(p, &mut out, w, h);
        out
    }

    fn add_noise(p: &mut [f32], seed: u64) {
        for (i, v) in p.iter_mut().enumerate() {
            *v += NOISE * gauss(i, seed);
        }
    }

    fn mono(p: Vec<f32>, w: usize, h: usize) -> Image {
        Image {
            width: w,
            height: h,
            channels: 1,
            data: p,
        }
    }

    fn rms(a: &[f32], b: &[f32]) -> f32 {
        let s: f64 = a.iter().zip(b).map(|(x, y)| ((x - y) as f64).powi(2)).sum();
        (s / a.len() as f64).sqrt() as f32
    }

    #[test]
    fn fft_convolution_matches_direct() {
        let (w, h) = (53, 41);
        let p: Vec<f32> = (0..w * h).map(|i| 0.5 + 0.3 * gauss(i, 7)).collect();
        let psf = Psf::elliptical(Profile::Moffat { beta: 2.5 }, 4.0, 2.5, 0.6);
        let r = 9;
        let k = psf.kernel(r);
        assert!((k.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        let plan = ConvPlan::new(&k, r, w, h);
        let mut fast = vec![0f32; w * h];
        plan.convolve(&p, &mut fast, w, h);
        let side = 2 * r + 1;
        let mut worst = 0f32;
        for y in 0..h {
            for x in 0..w {
                let mut s = 0.0;
                for j in 0..side {
                    for i in 0..side {
                        let sy = mirror(y as isize + j as isize - r as isize, h);
                        let sx = mirror(x as isize + i as isize - r as isize, w);
                        s += k[j * side + i] * p[sy * w + sx];
                    }
                }
                worst = worst.max((s - fast[y * w + x]).abs());
            }
        }
        assert!(worst < 1e-5, "max fout {worst}");
    }

    /// Sterrenveld met bekende PSF voor de PSF-meting.
    fn star_field(psf: &Psf, w: usize, h: usize, seed: u64) -> Vec<f32> {
        let mut p = vec![BG; w * h];
        let mut k = 0;
        for gy in 0..6 {
            for gx in 0..6 {
                k += 1;
                let x = 24.0 + gx as f32 * 41.0 + 3.0 * gauss(k, 11);
                let y = 24.0 + gy as f32 * 41.0 + 3.0 * gauss(k, 12);
                let flux = 2.0 + 10.0 * ((k * 37) % 17) as f32 / 17.0;
                add_star(&mut p, w, h, psf, x, y, flux);
            }
        }
        add_noise(&mut p, seed);
        p
    }

    #[test]
    fn estimates_moffat_psf() {
        let (w, h) = (256, 256);
        let truth = Psf::moffat(4.0, 3.0);
        let p = star_field(&truth, w, h, 1);
        let found = stars::detect(&p, w, h, &DetectOptions::default());
        let psf = estimate_psf(&p, w, h, &found).expect("PSF");
        let beta = psf.beta().unwrap();
        eprintln!(
            "rond: fwhm {:.3} (as {:.3}/{:.3}), β {:.3}, sterren {}",
            psf.fwhm(),
            psf.fwhm_major(),
            psf.fwhm_minor(),
            beta,
            psf.stars_used()
        );
        assert!((psf.fwhm() - 4.0).abs() < 0.2, "{psf:?}");
        assert!((beta - 3.0).abs() < 0.6, "{psf:?}");
        assert!(psf.roundness() > 0.93, "{psf:?}");
        assert!(psf.stars_used() >= 10);

        // elliptisch, schuin
        let truth = Psf::elliptical(Profile::Moffat { beta: 2.5 }, 5.0, 3.5, 0.5);
        let p = star_field(&truth, w, h, 2);
        let img = mono(p, w, h);
        let psf = measure_psf(&img).expect("PSF");
        eprintln!(
            "elliptisch: {:.3}/{:.3} hoek {:.3} β {:.3}",
            psf.fwhm_major(),
            psf.fwhm_minor(),
            psf.angle(),
            psf.beta().unwrap()
        );
        assert!((psf.fwhm_major() - 5.0).abs() < 0.25, "{psf:?}");
        assert!((psf.fwhm_minor() - 3.5).abs() < 0.2, "{psf:?}");
        let da = (psf.angle() - 0.5).rem_euclid(std::f32::consts::PI);
        assert!(da.min(std::f32::consts::PI - da) < 0.05, "{psf:?}");
        assert!((psf.beta().unwrap() - 2.5).abs() < 0.5, "{psf:?}");
    }

    /// Scherpe waarheid: nevel met filament en scherpe rand, plus (bijna) puntsterren.
    fn truth_scene(w: usize, h: usize) -> (Vec<f32>, Vec<(f32, f32)>) {
        let mut t = vec![BG; w * h];
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32, y as f32);
                let r2 = (fx - 96.0).powi(2) + (fy - 100.0).powi(2);
                let mut v = 0.04 * (-r2 / (2.0 * 45f32.powi(2))).exp();
                // filament: lijn y = 0,5·x + 40, Gaussisch profiel σ = 0,8 px
                if (30..160).contains(&x) {
                    let d = (fy - (0.5 * fx + 40.0)) / 1.118;
                    v += 0.05 * (-d * d / (2.0 * 0.64)).exp();
                }
                // scherpe rand: schijf met straal 25
                if (fx - 135.0).powi(2) + (fy - 55.0).powi(2) < 625.0 {
                    v += 0.03;
                }
                t[y * w + x] += v;
            }
        }
        let pin = Psf::gaussian(1.2);
        let mut pos = vec![];
        for k in 0..24 {
            let x = 12.0 + ((k * 53) % 167) as f32 + 0.3 * gauss(k, 21);
            let y = 12.0 + ((k * 89) % 167) as f32 + 0.3 * gauss(k, 22);
            let flux = 1.0 + 8.0 * ((k * 29) % 13) as f32 / 13.0;
            add_star(&mut t, w, h, &pin, x, y, flux);
            pos.push((x, y));
        }
        (t, pos)
    }

    #[test]
    fn sharpens_and_conserves_flux() {
        let (w, h) = (192, 192);
        let psf = Psf::moffat(4.0, 3.0);
        let (truth, pos) = truth_scene(w, h);
        let mut obs = convolve(&truth, w, h, &psf);
        add_noise(&mut obs, 5);
        let img = mono(obs.clone(), w, h);
        let out = deconvolve(&img, &psf, &DeconvOptions::default()).unwrap();
        assert!(out
            .data
            .iter()
            .all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
        let det = DetectOptions::default();
        let f0 = stars::median_fwhm(&stars::detect(&obs, w, h, &det));
        let f1 = stars::median_fwhm(&stars::detect(&out.data, w, h, &det));
        let (e0, e1) = (rms(&obs, &truth), rms(&out.data, &truth));
        // alleen de nevel (filament en rand): pixels ver van sterren
        let far: Vec<usize> = (0..w * h)
            .filter(|&i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                pos.iter()
                    .all(|&(sx, sy)| (sx - x).powi(2) + (sy - y).powi(2) > 15f32.powi(2))
            })
            .collect();
        let sub = |d: &[f32]| -> Vec<f32> { far.iter().map(|&i| d[i]).collect() };
        let (n0, n1) = (
            rms(&sub(&obs), &sub(&truth)),
            rms(&sub(&out.data), &sub(&truth)),
        );
        let s0: f64 = obs.iter().map(|&v| v as f64).sum();
        let s1: f64 = out.data.iter().map(|&v| v as f64).sum();
        let flux = (s1 / s0 - 1.0).abs();
        eprintln!(
            "FWHM {f0:.3} -> {f1:.3} ({:.1}%), RMSE {e0:.5} -> {e1:.5}, nevel {n0:.5} -> {n1:.5}, \
             flux {:.4}%",
            100.0 * (f1 / f0 - 1.0),
            100.0 * flux
        );
        assert!(f1 < 0.75 * f0, "FWHM {f0} -> {f1}");
        assert!(e1 < 0.9 * e0, "RMSE {e0} -> {e1}");
        assert!(n1 < n0, "nevel {n0} -> {n1}");
        assert!(flux < 0.01, "flux {flux}");
    }

    #[test]
    fn nothing_to_do_returns_input() {
        let (w, h) = (64, 48);
        let mut p = vec![BG; w * h];
        add_star(&mut p, w, h, &Psf::moffat(3.0, 3.0), 30.0, 20.0, 5.0);
        add_noise(&mut p, 3);
        let img = mono(p, w, h);
        let psf = Psf::moffat(3.0, 3.0);
        let o = DeconvOptions {
            amount: 0.0,
            ..Default::default()
        };
        assert_eq!(deconvolve(&img, &psf, &o).unwrap(), img);
        let o = DeconvOptions {
            iterations: 0,
            ..Default::default()
        };
        assert_eq!(deconvolve(&img, &psf, &o).unwrap(), img);
        // foute invoer geeft een foutmelding, geen paniek
        assert!(deconvolve(&img, &Psf::moffat(0.0, 3.0), &DeconvOptions::default()).is_err());
        assert!(deconvolve(&img, &Psf::moffat(3.0, f32::NAN), &DeconvOptions::default()).is_err());
        let o = DeconvOptions {
            iterations: 10_000,
            ..Default::default()
        };
        assert!(deconvolve(&img, &psf, &o).is_err());
        // half: precies tussen origineel en volledig resultaat
        let full = deconvolve(&img, &psf, &DeconvOptions::default()).unwrap();
        let o = DeconvOptions {
            amount: 0.5,
            ..Default::default()
        };
        let half = deconvolve(&img, &psf, &o).unwrap();
        for ((a, b), c) in img.data.iter().zip(&full.data).zip(&half.data) {
            if *b < 1.0 {
                assert!((0.5 * (a + b) - c).abs() < 1e-5);
            }
        }
    }

    /// Tijdmeting op 20 MP (release): `cargo test --release -p nachtwacht-imaging deconv --
    /// --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing_20mp() {
        let (w, h) = (5472, 3648);
        let psf = Psf::moffat(3.5, 2.8);
        let mut lum = vec![BG; w * h];
        for k in 0..3000 {
            let x = 20.0 + ((k * 7919) % (w - 40)) as f32 + 0.5 * gauss(k, 1);
            let y = 20.0 + ((k * 6271) % (h - 40)) as f32 + 0.5 * gauss(k, 2);
            add_star(
                &mut lum,
                w,
                h,
                &psf,
                x,
                y,
                0.5 + 20.0 * ((k * 13) % 31) as f32 / 31.0,
            );
        }
        let mut img = Image::new(w, h, 3);
        let n = w * h;
        for (c, f) in [1.0, 0.8, 0.6].into_iter().enumerate() {
            for (i, &l) in lum.iter().enumerate() {
                img.data[c * n + i] = (f * l + NOISE * gauss(i, 10 + c as u64)).clamp(0.0, 1.0);
            }
        }
        let t0 = std::time::Instant::now();
        let est = measure_psf(&img).expect("PSF");
        let t1 = t0.elapsed();
        let out = deconvolve(&img, &est, &DeconvOptions::default()).unwrap();
        let t2 = t0.elapsed();
        eprintln!(
            "PSF {:.2}/{:.2} ({} sterren) in {:.2?}; PSF + 20 iteraties: {:.2?} ({} threads)",
            est.fwhm(),
            est.beta().unwrap_or(0.0),
            est.stars_used(),
            t1,
            t2,
            threads()
        );
        assert!(out.data.iter().all(|v| v.is_finite()));
    }

    /// Laagste azimutaal gemiddelde (ringen van 1 px) tussen `r0` en `r1` rond (cx, cy).
    fn min_annulus(p: &[f32], w: usize, cx: f32, cy: f32, r0: f32, r1: f32) -> f32 {
        let nb = (r1 - r0).ceil() as usize;
        let mut sum = vec![0f64; nb];
        let mut cnt = vec![0usize; nb];
        for (i, &v) in p.iter().enumerate() {
            let d = ((((i % w) as f32 - cx).powi(2) + ((i / w) as f32 - cy).powi(2)).sqrt() - r0)
                .floor();
            if d >= 0.0 && (d as usize) < nb {
                sum[d as usize] += v as f64;
                cnt[d as usize] += 1;
            }
        }
        sum.iter()
            .zip(&cnt)
            .map(|(s, &c)| (s / c.max(1) as f64) as f32)
            .fold(f32::MAX, f32::min)
    }

    /// Vlak veld met een heldere en een verzadigde ster.
    fn bright_scene(w: usize, h: usize) -> (Vec<f32>, [(f32, f32); 2]) {
        let psf = Psf::moffat(4.0, 3.0);
        let mut t = vec![BG; w * h];
        let stars = [(60.3, 64.6), (130.5, 120.2)];
        let mut sharp = vec![0f32; w * h];
        add_star(
            &mut sharp,
            w,
            h,
            &Psf::gaussian(1.2),
            stars[0].0,
            stars[0].1,
            18.0,
        );
        add_star(
            &mut sharp,
            w,
            h,
            &Psf::gaussian(1.2),
            stars[1].0,
            stars[1].1,
            120.0,
        );
        let blurred = convolve(&sharp, w, h, &psf);
        for (v, b) in t.iter_mut().zip(blurred) {
            *v += b;
        }
        add_noise(&mut t, 9);
        for v in &mut t {
            *v = v.clamp(0.0, 1.0);
        }
        (t, stars)
    }

    #[test]
    fn no_dark_rings() {
        let (w, h) = (192, 192);
        let psf = Psf::moffat(4.0, 3.0);
        let (obs, stars) = bright_scene(w, h);
        let img = mono(obs.clone(), w, h);
        assert!(
            obs.iter().filter(|&&v| v >= 1.0).count() >= 10,
            "geen verzadigde ster"
        );
        let run = |prot: f32| {
            let o = DeconvOptions {
                star_protection: prot,
                ..Default::default()
            };
            let out = deconvolve(&img, &psf, &o).unwrap();
            let dips: Vec<f32> = stars
                .iter()
                .map(|&(x, y)| (min_annulus(&out.data, w, x, y, 4.0, 40.0) - BG) / NOISE)
                .collect();
            (out, dips)
        };
        let (prot, dp) = run(1.0);
        let (_, du) = run(0.0);
        let d0: Vec<f32> = stars
            .iter()
            .map(|&(x, y)| (min_annulus(&obs, w, x, y, 4.0, 40.0) - BG) / NOISE)
            .collect();
        eprintln!("laagste ring (σ): origineel {d0:?}, beschermd {dp:?}, onbeschermd {du:?}");
        for (&p, &u) in dp.iter().zip(&du) {
            assert!(p > -0.5, "donkere ring {p}σ");
            assert!(
                u < -3.0,
                "zonder bescherming hoort er een ring te zijn: {u}σ"
            );
        }
        // de heldere, onverzadigde ster wordt toch scherper (hogere top)
        let (x, y) = (stars[0].0.round() as usize, stars[0].1.round() as usize);
        let top = |d: &[f32]| {
            (y - 2..=y + 2)
                .flat_map(|yy| (x - 2..=x + 2).map(move |xx| d[yy * w + xx]))
                .fold(0.0, f32::max)
        };
        let (t0, t1) = (top(&obs), top(&prot.data));
        eprintln!("top heldere ster {t0:.3} -> {t1:.3}");
        assert!(t1 > 1.2 * t0);
    }

    fn sd(v: &[f32]) -> f32 {
        let m = v.iter().sum::<f32>() / v.len() as f32;
        (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn background_noise_not_amplified() {
        let (w, h) = (160, 160);
        let psf = Psf::moffat(4.0, 3.0);
        let mut p = vec![BG; w * h];
        for (k, (x, y)) in [(70.0, 70.0), (90.0, 85.0), (80.0, 100.0), (100.0, 60.0)]
            .into_iter()
            .enumerate()
        {
            add_star(&mut p, w, h, &psf, x, y, 2.0 + 3.0 * k as f32);
        }
        add_noise(&mut p, 4);
        let img = mono(p.clone(), w, h);
        let corner = |d: &[f32]| -> Vec<f32> {
            (0..w * h)
                .filter(|i| (i % w < 40 || i % w >= 120) && (i / w < 40 || i / w >= 120))
                .map(|i| d[i])
                .collect()
        };
        let s0 = sd(&corner(&p));
        let noise_after = |t: f32, reg: f32| {
            let o = DeconvOptions {
                noise_threshold: t,
                regularization: reg,
                ..Default::default()
            };
            sd(&corner(&deconvolve(&img, &psf, &o).unwrap().data)) / s0
        };
        let def = noise_after(2.0, 0.002);
        let bare = noise_after(0.0, 0.0);
        eprintln!("ruisfactor: standaard {def:.3}, zonder demping/regularisatie {bare:.3}");
        assert!(def < 1.05 && def > 0.9, "{def}");
        assert!(bare > 1.2, "{bare}");
    }

    #[test]
    fn colour_ratios_preserved() {
        let (w, h) = (128, 128);
        let psf = Psf::moffat(4.0, 3.0);
        let mut lum = vec![0f32; w * h];
        add_star(&mut lum, w, h, &psf, 64.3, 60.7, 12.0);
        add_star(&mut lum, w, h, &psf, 30.0, 90.0, 4.0);
        let col = [1.0f32, 0.6, 0.3];
        let mut img = Image::new(w, h, 3);
        let n = w * h;
        for (c, &f) in col.iter().enumerate() {
            for (i, &l) in lum.iter().enumerate() {
                img.data[c * n + i] = BG + f * l + NOISE * gauss(i, 30 + c as u64);
            }
        }
        let out = deconvolve(&img, &psf, &DeconvOptions::default()).unwrap();
        // apertuurflux boven de achtergrond per kanaal
        let ap_at = |im: &Image, c: usize, cx: usize, cy: usize| -> f32 {
            let mut s = 0.0;
            for y in cy - 16..cy + 16 {
                for x in cx - 16..cx + 16 {
                    s += im.get(x, y, c) - BG;
                }
            }
            s
        };
        let ap = |im: &Image, c: usize| ap_at(im, c, 64, 61);
        let (r0, g0, b0) = (ap(&img, 0), ap(&img, 1), ap(&img, 2));
        let (r1, g1, b1) = (ap(&out, 0), ap(&out, 1), ap(&out, 2));
        let peak = |im: &Image, c: usize| im.get(64, 61, c) - BG;
        eprintln!(
            "apertuur g/r {:.4} -> {:.4}, b/r {:.4} -> {:.4}; top {:.3} -> {:.3}",
            g0 / r0,
            g1 / r1,
            b0 / r0,
            b1 / r1,
            peak(&img, 0),
            peak(&out, 0)
        );
        assert!(((g1 / r1) / (g0 / r0) - 1.0).abs() < 0.02);
        assert!(((b1 / r1) / (b0 / r0) - 1.0).abs() < 0.02);
        assert!(peak(&out, 0) > 1.3 * peak(&img, 0), "ster niet scherper");
        let pr = |im: &Image| peak(im, 1) / peak(im, 0);
        assert!((pr(&out) / pr(&img) - 1.0).abs() < 0.02);
        // Per kanaal: geen garantie op kleurbehoud. Bij de zwakkere ster (niets afgekapt)
        // blijft het binnen enkele procenten; bij de heldere ster kapt rood af op 1.
        let o = DeconvOptions {
            per_channel: true,
            ..Default::default()
        };
        let pc = deconvolve(&img, &psf, &o).unwrap();
        let gr = |im: &Image, x, y| ap_at(im, 1, x, y) / ap_at(im, 0, x, y);
        eprintln!(
            "per kanaal g/r helder {:.4} -> {:.4}, zwak {:.4} -> {:.4} (helderheid: {:.4})",
            gr(&img, 64, 61),
            gr(&pc, 64, 61),
            gr(&img, 30, 90),
            gr(&pc, 30, 90),
            gr(&out, 30, 90)
        );
        assert!((gr(&pc, 30, 90) / gr(&img, 30, 90) - 1.0).abs() < 0.05);
        assert!((gr(&out, 30, 90) / gr(&img, 30, 90) - 1.0).abs() < 0.03);
    }
}
