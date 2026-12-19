//! Het catalogusbestand van Nightgazer (`.ngsc`): compact, met een ruimtelijke index, en
//! zo gelezen dat een vraag alleen de cellen ophaalt die hij nodig heeft.
//!
//! Indeling (little endian; maken met `tools/make_star_catalog.py` of [`write_catalog`]):
//!
//! | deel | inhoud |
//! |------|--------|
//! | kop, 64 bytes | `NGSTARS1`, versie (u32 = 1), aantal banden B, cellen C, sterren N (u32), epoche (f32), helderste en zwakste magnitude (i16, honderdsten) |
//! | u32 × (B + 1) | eerste cel van elke declinatieband |
//! | u32 × (C + 1) | eerste ster van elke cel |
//! | N × 10 bytes | per cel van helder naar zwak: RA in de cel (u16), Dec in de band (u16), magnitude (i16, honderdsten), μα·cos δ en μδ (i16, mas/jaar) |
//!
//! Band b loopt van −90 + b·h tot −90 + (b+1)·h graden (h = 180/B) en heeft
//! `max(1, ⌈360·cos(midden)/h⌉)` cellen van gelijke breedte in RA vanaf 0; zo is elke cel
//! ongeveer h × h graden. Met B = 180 zijn dat 41 344 cellen van ≈ 1 vierkante graad. De
//! posities zijn op ≈ 0,1″ nauwkeurig (16 bits per as binnen een cel).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::catalog::{CatalogStar, StarCatalog};
use crate::wcs::{dot, unit};
use crate::SolveError;

pub const MAGIC: &[u8; 8] = b"NGSTARS1";
pub const VERSION: u32 = 1;
const HEADER: usize = 64;
const RECORD: usize = 10;
/// Zoveel cellen blijven in het geheugen (≈ de hele hemel tot magnitude 12,5 kost 60 MB;
/// dit is ruim genoeg voor een blinde zoektocht met een paar duizend vakken tegelijk).
const CACHE_CELLS: usize = 8192;

/// Een ster zoals hij in het bestand staat (epoche van het bestand).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FileStar {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub mag: f32,
    /// Eigenbeweging μα·cos δ in mas/jaar.
    pub pm_ra_mas: f32,
    /// Eigenbeweging μδ in mas/jaar.
    pub pm_dec_mas: f32,
}

/// Indeling van de hemel in banden en cellen.
#[derive(Debug, Clone, PartialEq)]
struct Grid {
    bands: u32,
    /// Eerste cel per band (B + 1 waarden).
    band_first: Vec<u32>,
}

impl Grid {
    fn new(bands: u32) -> Self {
        let h = 180.0 / bands as f64;
        let mut band_first = vec![0u32];
        for b in 0..bands {
            let mid = -90.0 + (b as f64 + 0.5) * h;
            let n = ((360.0 * mid.to_radians().cos() / h - 1e-9).ceil() as u32).max(1);
            band_first.push(band_first[b as usize] + n);
        }
        Self { bands, band_first }
    }

    fn height(&self) -> f64 {
        180.0 / self.bands as f64
    }

    fn cells(&self) -> u32 {
        self.band_first[self.bands as usize]
    }

    fn cells_in(&self, b: u32) -> u32 {
        self.band_first[b as usize + 1] - self.band_first[b as usize]
    }

    fn band_of(&self, dec: f64) -> u32 {
        (((dec + 90.0) / self.height()).floor().max(0.0) as u32).min(self.bands - 1)
    }

    fn cell_of(&self, ra: f64, dec: f64) -> (u32, u32) {
        let b = self.band_of(dec);
        let n = self.cells_in(b);
        let w = 360.0 / n as f64;
        let c = ((ra.rem_euclid(360.0) / w).floor() as u32).min(n - 1);
        (b, c)
    }

    /// Cellen die een kegel kunnen raken (globaal nummer).
    fn cells_for_cone(&self, ra: f64, dec: f64, r: f64) -> Vec<u32> {
        let b0 = self.band_of((dec - r).max(-90.0));
        let b1 = self.band_of((dec + r).min(90.0));
        // halve breedte in RA van de hele kegel; pool binnen de kegel: alles
        let half = if dec.abs() + r >= 89.999 {
            180.0
        } else {
            let s = r.to_radians().sin() / dec.to_radians().cos();
            if s >= 1.0 {
                180.0
            } else {
                s.asin().to_degrees()
            }
        };
        let mut out = Vec::new();
        for b in b0..=b1 {
            let n = self.cells_in(b);
            let w = 360.0 / n as f64;
            let first = self.band_first[b as usize];
            if half >= 179.0 || 2.0 * half + 2.0 * w >= 360.0 {
                out.extend(first..first + n);
                continue;
            }
            let c0 = ((ra - half) / w).floor() as i64;
            let c1 = ((ra + half) / w).floor() as i64;
            let mut v: Vec<u32> = (c0..=c1)
                .map(|c| first + c.rem_euclid(n as i64) as u32)
                .collect();
            v.sort_unstable();
            v.dedup();
            out.extend(v);
        }
        out
    }
}

/// Ster na het inlezen van een cel (epoche van het bestand).
#[derive(Debug, Clone, Copy)]
struct Decoded {
    ra: f64,
    dec: f64,
    mag: f32,
    pm_ra: f32,
    pm_dec: f32,
}

/// Een geopend catalogusbestand. Leest de index bij het openen en daarna alleen de cellen
/// die een vraag raakt (met een kleine cache). Veilig vanuit meerdere threads.
pub struct CatalogFile {
    path: PathBuf,
    grid: Grid,
    cell_start: Vec<u32>,
    data_offset: u64,
    stars: u32,
    epoch: f64,
    mag_range: (f32, f32),
    file: Mutex<File>,
    cache: Mutex<HashMap<u32, Arc<Vec<Decoded>>>>,
}

impl std::fmt::Debug for CatalogFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CatalogFile")
            .field("path", &self.path)
            .field("stars", &self.stars)
            .field("cells", &self.grid.cells())
            .finish()
    }
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

impl CatalogFile {
    /// Open en controleer de opbouw (niet het controlegetal: dat doet
    /// [`crate::download::verify`]).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, SolveError> {
        let path = path.as_ref().to_path_buf();
        let bad = |d: &str| SolveError::CatalogInvalid {
            path: path.clone(),
            detail: d.to_string(),
        };
        let mut f = match File::open(&path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(SolveError::CatalogMissing { path })
            }
            Err(e) => return Err(bad(&e.to_string())),
        };
        let len = f.metadata().map_err(|e| bad(&e.to_string()))?.len();
        let mut head = [0u8; HEADER];
        f.read_exact(&mut head).map_err(|_| bad("te kort"))?;
        if &head[..8] != MAGIC {
            return Err(bad("geen Nightgazer-catalogus"));
        }
        if u32_at(&head, 8) != VERSION {
            return Err(bad("onbekende versie"));
        }
        let bands = u32_at(&head, 12);
        let cells = u32_at(&head, 16);
        let stars = u32_at(&head, 20);
        let epoch = f32::from_le_bytes([head[24], head[25], head[26], head[27]]) as f64;
        let lo = i16::from_le_bytes([head[28], head[29]]) as f32 / 100.0;
        let hi = i16::from_le_bytes([head[30], head[31]]) as f32 / 100.0;
        if bands == 0 || bands > 3600 {
            return Err(bad("ongeldig aantal banden"));
        }
        let grid = Grid::new(bands);
        if grid.cells() != cells {
            return Err(bad("index klopt niet"));
        }
        let tables = 4 * (bands as u64 + 1) + 4 * (cells as u64 + 1);
        let data_offset = HEADER as u64 + tables;
        if len != data_offset + RECORD as u64 * stars as u64 {
            return Err(bad("lengte klopt niet (onvolledig gedownload?)"));
        }
        let mut t = vec![0u8; tables as usize];
        f.read_exact(&mut t).map_err(|_| bad("te kort"))?;
        let band_first: Vec<u32> = (0..=bands as usize).map(|i| u32_at(&t, 4 * i)).collect();
        if band_first != grid.band_first {
            return Err(bad("index klopt niet"));
        }
        let off = 4 * (bands as usize + 1);
        let cell_start: Vec<u32> = (0..=cells as usize)
            .map(|i| u32_at(&t, off + 4 * i))
            .collect();
        if cell_start[0] != 0
            || cell_start[cells as usize] != stars
            || cell_start.windows(2).any(|w| w[0] > w[1])
        {
            return Err(bad("index klopt niet"));
        }
        Ok(Self {
            path,
            grid,
            cell_start,
            data_offset,
            stars,
            epoch,
            mag_range: (lo, hi),
            file: Mutex::new(f),
            cache: Mutex::new(HashMap::new()),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn star_count(&self) -> usize {
        self.stars as usize
    }

    /// Epoche van de posities in het bestand (Juliaans jaar).
    pub fn epoch(&self) -> f64 {
        self.epoch
    }

    /// Helderste en zwakste magnitude.
    pub fn mag_range(&self) -> (f32, f32) {
        self.mag_range
    }

    fn cell(&self, cell: u32) -> Result<Arc<Vec<Decoded>>, SolveError> {
        if let Some(c) = lock(&self.cache).get(&cell) {
            return Ok(c.clone());
        }
        let (s0, s1) = (
            self.cell_start[cell as usize],
            self.cell_start[cell as usize + 1],
        );
        let n = (s1 - s0) as usize;
        let mut buf = vec![0u8; n * RECORD];
        if n > 0 {
            let mut f = lock(&self.file);
            f.seek(SeekFrom::Start(
                self.data_offset + s0 as u64 * RECORD as u64,
            ))
            .and_then(|_| f.read_exact(&mut buf))
            .map_err(|e| SolveError::CatalogInvalid {
                path: self.path.clone(),
                detail: e.to_string(),
            })?;
        }
        // welke band en welk vak is dit?
        let b = self.grid.band_first.partition_point(|&f| f <= cell) as u32 - 1;
        let k = cell - self.grid.band_first[b as usize];
        let h = self.grid.height();
        let w = 360.0 / self.grid.cells_in(b) as f64;
        let (ra0, dec0) = (k as f64 * w, -90.0 + b as f64 * h);
        let out: Vec<Decoded> = buf
            .as_chunks::<RECORD>()
            .0
            .iter()
            .map(|r| {
                let u = |i: usize| u16::from_le_bytes([r[i], r[i + 1]]);
                let s = |i: usize| i16::from_le_bytes([r[i], r[i + 1]]);
                Decoded {
                    ra: ra0 + u(0) as f64 / 65536.0 * w,
                    dec: (dec0 + u(2) as f64 / 65536.0 * h).min(90.0),
                    mag: s(4) as f32 / 100.0,
                    pm_ra: s(6) as f32,
                    pm_dec: s(8) as f32,
                }
            })
            .collect();
        let out = Arc::new(out);
        let mut cache = lock(&self.cache);
        if cache.len() >= CACHE_CELLS {
            cache.clear();
        }
        cache.insert(cell, out.clone());
        Ok(out)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl StarCatalog for CatalogFile {
    fn stars_in_cone_at(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
        epoch_year: f64,
    ) -> Result<Vec<CatalogStar>, SolveError> {
        let r = radius_deg.clamp(0.0, 180.0);
        let dt = epoch_year - self.epoch;
        // eigenbeweging tot 10″/jaar: de cellen iets ruimer nemen
        let margin = (dt.abs() * 10.5 / 3600.0).min(1.0);
        let c = unit(ra_deg, dec_deg);
        let cos_r = r.to_radians().cos();
        let mut out = Vec::new();
        for cell in self
            .grid
            .cells_for_cone(ra_deg, dec_deg.clamp(-90.0, 90.0), r + margin)
        {
            for s in self.cell(cell)?.iter() {
                if s.mag as f64 > mag_limit {
                    break; // van helder naar zwak
                }
                let (mut ra, mut dec) = (s.ra, s.dec);
                if dt != 0.0 && (s.pm_ra != 0.0 || s.pm_dec != 0.0) {
                    let cd = dec.to_radians().cos().max(1e-6);
                    ra += s.pm_ra as f64 * dt / 3.6e6 / cd;
                    dec += s.pm_dec as f64 * dt / 3.6e6;
                    if dec.abs() > 90.0 {
                        dec = dec.signum() * 180.0 - dec;
                        ra += 180.0;
                    }
                    ra = ra.rem_euclid(360.0);
                }
                if dot(unit(ra, dec), c) >= cos_r {
                    out.push(CatalogStar {
                        ra_deg: ra,
                        dec_deg: dec,
                        mag: s.mag,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.mag.total_cmp(&b.mag));
        Ok(out)
    }

    fn faintest_mag(&self) -> f64 {
        self.mag_range.1 as f64
    }

    fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

/// Een ster zoals hij weggeschreven wordt: magnitude, RA en Dec in de cel, eigenbeweging.
type Record = (i16, u16, u16, i16, i16);

/// Schrijf een catalogusbestand met `bands` declinatiebanden (180 = cellen van 1°). Zelfde
/// uitkomst als `tools/make_star_catalog.py` voor dezelfde sterren.
pub fn write_catalog(
    path: impl AsRef<Path>,
    stars: &[FileStar],
    bands: u32,
) -> std::io::Result<()> {
    let grid = Grid::new(bands.clamp(1, 3600));
    let h = grid.height();
    let mut per_cell: Vec<Vec<Record>> = vec![Vec::new(); grid.cells() as usize];
    let q16 = |v: f64| v.round().clamp(-32767.0, 32767.0) as i16;
    for s in stars {
        let ra = s.ra_deg.rem_euclid(360.0);
        let dec = s.dec_deg.clamp(-90.0, 90.0);
        let (b, c) = grid.cell_of(ra, dec);
        let w = 360.0 / grid.cells_in(b) as f64;
        let fra = ((ra - c as f64 * w) / w * 65536.0).round().min(65535.0) as u16;
        let fdec = ((dec - (-90.0 + b as f64 * h)) / h * 65536.0)
            .round()
            .min(65535.0) as u16;
        per_cell[(grid.band_first[b as usize] + c) as usize].push((
            q16(s.mag as f64 * 100.0),
            fra,
            fdec,
            q16(s.pm_ra_mas as f64),
            q16(s.pm_dec_mas as f64),
        ));
    }
    let mut start = vec![0u32];
    let mut body = Vec::with_capacity(stars.len() * RECORD);
    let (mut lo, mut hi) = (i16::MAX, i16::MIN);
    for cell in &mut per_cell {
        cell.sort();
        for &(m, fra, fdec, pa, pd) in cell.iter() {
            body.extend_from_slice(&fra.to_le_bytes());
            body.extend_from_slice(&fdec.to_le_bytes());
            body.extend_from_slice(&m.to_le_bytes());
            body.extend_from_slice(&pa.to_le_bytes());
            body.extend_from_slice(&pd.to_le_bytes());
            lo = lo.min(m);
            hi = hi.max(m);
        }
        start.push(start.last().unwrap() + cell.len() as u32);
    }
    if stars.is_empty() {
        (lo, hi) = (0, 0);
    }
    let mut head = Vec::with_capacity(HEADER);
    head.extend_from_slice(MAGIC);
    for v in [VERSION, grid.bands, grid.cells(), stars.len() as u32] {
        head.extend_from_slice(&v.to_le_bytes());
    }
    head.extend_from_slice(&2000f32.to_le_bytes());
    head.extend_from_slice(&lo.to_le_bytes());
    head.extend_from_slice(&hi.to_le_bytes());
    head.resize(HEADER, 0);
    let mut f = std::io::BufWriter::new(File::create(path)?);
    f.write_all(&head)?;
    for v in grid.band_first.iter().chain(start.iter()) {
        f.write_all(&v.to_le_bytes())?;
    }
    f.write_all(&body)?;
    f.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::MemoryCatalog;

    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/uittreksel.ngsc")
    }

    #[test]
    fn grid_has_square_degree_cells() {
        let g = Grid::new(180);
        assert_eq!(g.cells(), 41_344);
        assert_eq!(g.cells_in(0), 4);
        assert_eq!(g.cells_in(90), 360);
        assert_eq!(g.cell_of(359.9999, 89.9999), (179, 3));
        assert_eq!(g.cell_of(0.0, -90.0), (0, 0));
        // kegel over RA 0 en over de pool
        let c = g.cells_for_cone(359.5, 0.0, 1.0);
        assert!(c.contains(&(g.band_first[90])) && c.contains(&(g.band_first[91] - 1)));
        assert_eq!(
            g.cells_for_cone(0.0, 89.5, 1.0).len() as u32,
            g.cells() - g.band_first[178]
        );
    }

    #[test]
    fn write_and_read_back_with_proper_motion() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.ngsc");
        let mut stars = vec![];
        let mut x = 12345u64;
        let mut rnd = || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (x >> 11) as f64 / (1u64 << 53) as f64
        };
        for _ in 0..5000 {
            let ra = rnd() * 360.0;
            let dec = (rnd() * 2.0 - 1.0).asin().to_degrees();
            stars.push(FileStar {
                ra_deg: ra,
                dec_deg: dec,
                mag: (2.0 + rnd() * 10.0) as f32,
                pm_ra_mas: 0.0,
                pm_dec_mas: 0.0,
            });
        }
        // een ster met flinke eigenbeweging (Barnards ster)
        stars.push(FileStar {
            ra_deg: 269.452,
            dec_deg: 4.6933,
            mag: 9.5,
            pm_ra_mas: -798.6,
            pm_dec_mas: 10328.1,
        });
        write_catalog(&p, &stars, 90).unwrap();
        let cat = CatalogFile::open(&p).unwrap();
        assert_eq!(cat.star_count(), stars.len());
        let mem = MemoryCatalog::new(
            stars
                .iter()
                .map(|s| CatalogStar {
                    ra_deg: s.ra_deg,
                    dec_deg: s.dec_deg,
                    mag: s.mag,
                })
                .collect(),
        );
        for &(ra, dec, r) in &[
            (10.0, 20.0, 15.0),
            (359.0, -1.0, 8.0),
            (0.0, 88.0, 5.0),
            (200.0, -85.0, 20.0),
        ] {
            let a = cat.stars_in_cone(ra, dec, r, 9.0).unwrap();
            let b = mem.stars_in_cone(ra, dec, r, 9.0).unwrap();
            assert!(
                (a.len() as i64 - b.len() as i64).abs() <= 1,
                "{ra} {dec}: {} {}",
                a.len(),
                b.len()
            );
            for s in &b {
                let m = a.iter().find(|t| {
                    crate::coords::separation_deg(t.ra_deg, t.dec_deg, s.ra_deg, s.dec_deg)
                        < 0.5 / 3600.0
                });
                if crate::coords::separation_deg(ra, dec, s.ra_deg, s.dec_deg) < r - 0.01 {
                    let m = m.unwrap_or_else(|| panic!("{s:?} ontbreekt"));
                    assert!((m.mag - s.mag).abs() <= 0.006);
                }
            }
        }
        // eigenbeweging: in 2050 ruim 8,6′ naar het noorden
        let b0 = cat
            .stars_in_cone_at(269.452, 4.6933, 0.01, 10.0, 2000.0)
            .unwrap();
        assert_eq!(b0.len(), 1);
        let b1 = cat
            .stars_in_cone_at(269.441, 4.6933 + 0.1434, 0.01, 10.0, 2050.0)
            .unwrap();
        assert_eq!(b1.len(), 1, "{b1:?}");
        assert!((b1[0].dec_deg - (4.6933 + 10328.1 * 50.0 / 3.6e6)).abs() < 1e-4);
    }

    #[test]
    fn broken_and_missing_files_give_clean_errors() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("weg.ngsc");
        assert!(matches!(
            CatalogFile::open(&missing),
            Err(SolveError::CatalogMissing { .. })
        ));
        let p = dir.path().join("kapot.ngsc");
        std::fs::write(&p, b"NGSTARS1 maar verder niets").unwrap();
        assert!(matches!(
            CatalogFile::open(&p),
            Err(SolveError::CatalogInvalid { .. })
        ));
        // afgekapt bestand
        let full = std::fs::read(fixture()).unwrap();
        std::fs::write(&p, &full[..full.len() - 7]).unwrap();
        let e = CatalogFile::open(&p).unwrap_err();
        assert!(matches!(e, SolveError::CatalogInvalid { .. }), "{e:?}");
        assert!(!e.to_string().is_empty());
    }

    /// Het meegeleverde uittreksel (gemaakt met tools/make_star_catalog.py uit Big Sky
    /// 0.4.1) is leesbaar en klopt met bekende sterren.
    #[test]
    fn fixture_from_the_python_tool_reads() {
        let cat = CatalogFile::open(fixture()).unwrap();
        assert!(cat.star_count() > 1000);
        // ι Ori (Hatysa): 83.8583, −5.9099, V 2,77
        let near = cat.stars_in_cone(83.8583, -5.9099, 0.01, 4.0).unwrap();
        assert_eq!(near.len(), 1, "{near:?}");
        assert!((near[0].mag - 2.77).abs() < 0.1, "{near:?}");
        // rond de noordpool: cellen over de pool heen
        let pole = cat.stars_in_cone(0.0, 90.0, 1.0, 11.5).unwrap();
        assert!(pole.len() > 10, "{}", pole.len());
        assert!(pole.iter().all(|s| s.dec_deg >= 89.0 - 1e-9));
        // galactische noordpool (Coma): minstens 15 sterren in een veld van 2,8° × 1,9°
        let gnp = cat.stars_in_cone(192.86, 27.13, 0.95, 11.5).unwrap();
        assert!(gnp.len() >= 15, "{}", gnp.len());
    }
}
