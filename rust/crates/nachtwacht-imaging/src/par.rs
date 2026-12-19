//! Eén gedeelde hulp om parallel te rekenen, zonder externe crate.
//!
//! Regels (zie ook `docs/nightgazer/ontwikkelen.md`):
//!
//! * De verdeling in stukken (rijen, banden, blokken) hangt **nooit** af van het aantal
//!   threads: de aanroeper kiest een vaste stukgrootte. Zo is de uitkomst met 1 thread
//!   bit voor bit gelijk aan die met N threads, ook bij sommen (tel per stuk op en voeg de
//!   stukken daarna in vaste volgorde samen).
//! * Het aantal threads komt uit [`threads`]: de instelling *Aantal kernen* (via
//!   [`set_threads`]), anders `NACHTWACHT_THREADS`, anders `available_parallelism`.
//! * Wordt een helper aangeroepen vanuit een thread die zelf al van een helper is, dan
//!   draait hij gewoon in die thread (geen threads in threads).
//! * Kleine klussen (minder dan [`MIN_PAR`] elementen) draaien zonder threads.

use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Onder dit aantal elementen loont het opstarten van threads niet.
pub const MIN_PAR: usize = 32 * 1024;

/// 0 = automatisch.
static THREADS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Zet het aantal threads (0 = automatisch). Geldt voor alle volgende berekeningen.
pub fn set_threads(n: usize) {
    THREADS.store(n, Ordering::Relaxed);
}

/// Aantal logische kernen dat het besturingssysteem meldt.
pub fn detected() -> usize {
    std::thread::available_parallelism().map_or(4, |n| n.get())
}

/// Aantal threads voor parallel werk (minstens 1).
pub fn threads() -> usize {
    match THREADS.load(Ordering::Relaxed) {
        0 => std::env::var("NACHTWACHT_THREADS")
            .ok()
            .and_then(|v| v.trim().parse::<usize>().ok())
            .filter(|n| *n > 0)
            .unwrap_or_else(detected),
        n => n,
    }
    .clamp(1, 256)
}

/// Draait de huidige thread al binnen een parallelle helper?
fn nested() -> bool {
    INSIDE.with(|c| c.get())
}

/// Voer `jobs` taken uit met hoogstens `threads()` threads; elke thread pakt de volgende
/// vrije taak. `run(i)` moet zelf zorgen dat elke taak zijn eigen uitvoer schrijft.
fn run_jobs(jobs: usize, work: usize, run: &(dyn Fn(usize) + Sync)) {
    let t = threads().min(jobs);
    if t <= 1 || work < MIN_PAR || nested() {
        for i in 0..jobs {
            run(i);
        }
        return;
    }
    let next = AtomicUsize::new(0);
    let worker = || {
        INSIDE.with(|c| c.set(true));
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            if i >= jobs {
                break;
            }
            run(i);
        }
        INSIDE.with(|c| c.set(false));
    };
    std::thread::scope(|sc| {
        for _ in 1..t {
            sc.spawn(worker);
        }
        // de aanroepende thread werkt mee
        worker();
    });
}

/// `f(eerste_index, stuk)` op opeenvolgende stukken van `chunk` elementen van `data`.
pub fn chunks_mut<T: Send>(data: &mut [T], chunk: usize, f: impl Fn(usize, &mut [T]) + Sync) {
    let n = data.len();
    chunks_mut_work(data, chunk, n, f)
}

/// Als [`chunks_mut`], met een eigen schatting van het werk (in "elementen"): voor weinig
/// maar zware elementen (bv. meetvakken), geef dan `usize::MAX`.
pub fn chunks_mut_work<T: Send>(
    data: &mut [T],
    chunk: usize,
    work: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    let chunk = chunk.max(1);
    let n = data.len();
    let jobs = n.div_ceil(chunk);
    let parts: Vec<Mutex<Option<&mut [T]>>> = data
        .chunks_mut(chunk)
        .map(|c| Mutex::new(Some(c)))
        .collect();
    run_jobs(jobs, work, &|i| {
        let part = parts[i].lock().unwrap().take();
        if let Some(part) = part {
            f(i * chunk, part);
        }
    });
}

/// Als [`chunks_mut`], en elk stuk geeft een uitkomst terug (in volgorde van de stukken).
pub fn chunks_mut_map<T: Send, R: Send>(
    data: &mut [T],
    chunk: usize,
    f: impl Fn(usize, &mut [T]) -> R + Sync,
) -> Vec<R> {
    let chunk = chunk.max(1);
    let n = data.len();
    let jobs = n.div_ceil(chunk);
    let parts: Vec<Mutex<Option<&mut [T]>>> = data
        .chunks_mut(chunk)
        .map(|c| Mutex::new(Some(c)))
        .collect();
    let slots: Vec<Mutex<Option<R>>> = (0..jobs).map(|_| Mutex::new(None)).collect();
    run_jobs(jobs, n, &|i| {
        let part = parts[i].lock().unwrap().take();
        if let Some(part) = part {
            let r = f(i * chunk, part);
            *slots[i].lock().unwrap() = Some(r);
        }
    });
    slots
        .into_iter()
        .map(|m| m.into_inner().unwrap().expect("stuk niet uitgevoerd"))
        .collect()
}

/// `f(i, item)` voor elk item (dat eigendom wordt van de taak), altijd parallel.
pub fn for_each_owned<T: Send>(items: Vec<T>, f: impl Fn(usize, T) + Sync) {
    let n = items.len();
    let slots: Vec<Mutex<Option<T>>> = items.into_iter().map(|t| Mutex::new(Some(t))).collect();
    run_jobs(n, usize::MAX, &|i| {
        let item = slots[i].lock().unwrap().take();
        if let Some(item) = item {
            f(i, item);
        }
    });
}

/// `f(eerste_rij, rijen)` op banden van `rows` rijen van `width` elementen.
pub fn rows_mut<T: Send>(
    data: &mut [T],
    width: usize,
    rows: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    let width = width.max(1);
    let rows = rows.max(1);
    chunks_mut(data, width * rows, |i, part| f(i / width, part));
}

/// Twee even lange buffers samen per stuk: `f(eerste_index, a, b)`.
pub fn chunks_mut2<A: Send, B: Send>(
    a: &mut [A],
    b: &mut [B],
    chunk: usize,
    f: impl Fn(usize, &mut [A], &mut [B]) + Sync,
) {
    assert_eq!(a.len(), b.len());
    let chunk = chunk.max(1);
    let n = a.len();
    let jobs = n.div_ceil(chunk);
    type Pair<'a, A, B> = Mutex<Option<(&'a mut [A], &'a mut [B])>>;
    let parts: Vec<Pair<A, B>> = a
        .chunks_mut(chunk)
        .zip(b.chunks_mut(chunk))
        .map(|p| Mutex::new(Some(p)))
        .collect();
    run_jobs(jobs, n, &|i| {
        let part = parts[i].lock().unwrap().take();
        if let Some((pa, pb)) = part {
            f(i * chunk, pa, pb);
        }
    });
}

/// `f(i)` voor `i` in `0..n`, uitkomsten in volgorde. `work` = geschatte hoeveelheid werk
/// in elementen (bepaalt of threads lonen).
pub fn map<R: Send>(n: usize, work: usize, f: impl Fn(usize) -> R + Sync) -> Vec<R> {
    let slots: Vec<Mutex<Option<R>>> = (0..n).map(|_| Mutex::new(None)).collect();
    run_jobs(n, work, &|i| {
        let r = f(i);
        *slots[i].lock().unwrap() = Some(r);
    });
    slots
        .into_iter()
        .map(|m| m.into_inner().unwrap().expect("taak niet uitgevoerd"))
        .collect()
}

/// `f(bereik)` voor vaste stukken van `chunk` uit `0..n`, uitkomsten in volgorde (voor
/// sommen en histogrammen: voeg de stukken daarna in deze volgorde samen).
pub fn map_ranges<R: Send>(n: usize, chunk: usize, f: impl Fn(Range<usize>) -> R + Sync) -> Vec<R> {
    let chunk = chunk.max(1);
    let jobs = n.div_ceil(chunk);
    map(jobs, n, |i| f(i * chunk..((i + 1) * chunk).min(n)))
}

/// Nieuwe buffer van `n` elementen, per stuk gevuld door `f(eerste_index, stuk)`.
pub fn fill<T: Send + Clone + Default>(
    n: usize,
    chunk: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) -> Vec<T> {
    let mut out = vec![T::default(); n];
    chunks_mut(&mut out, chunk, f);
    out
}

/// Elementgewijs `out[i] = f(a[i])` (per stuk van 64k elementen).
pub fn map_slice<A: Sync, T: Send + Clone + Default>(
    a: &[A],
    f: impl Fn(&A) -> T + Sync,
) -> Vec<T> {
    fill(a.len(), CHUNK, |i0, part: &mut [T]| {
        for (o, v) in part.iter_mut().zip(&a[i0..]) {
            *o = f(v);
        }
    })
}

/// Elementgewijs ter plekke: `f(&mut x)`.
pub fn for_each_mut<T: Send>(data: &mut [T], f: impl Fn(&mut T) + Sync) {
    chunks_mut(data, CHUNK, |_, part| part.iter_mut().for_each(&f));
}

/// Standaard stukgrootte voor werk per element.
pub const CHUNK: usize = 64 * 1024;

/// Rijen per band zodat een band ongeveer [`CHUNK`] elementen heeft (minstens 1 rij).
pub fn band_rows(width: usize) -> usize {
    (CHUNK / width.max(1)).max(1)
}

/// Voor tests: voer `f` uit met een vast aantal threads en zet het daarna terug.
#[doc(hidden)]
pub fn with_threads<R>(n: usize, f: impl FnOnce() -> R) -> R {
    static LOCK: Mutex<()> = Mutex::new(());
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old = THREADS.load(Ordering::Relaxed);
    set_threads(n);
    let r = f();
    set_threads(old);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_keeps_order_and_covers_all() {
        let v = with_threads(4, || map(1000, 1 << 20, |i| i * 2));
        assert_eq!(v, (0..1000).map(|i| i * 2).collect::<Vec<_>>());
    }

    #[test]
    fn chunked_sum_independent_of_threads() {
        let data: Vec<f32> = (0..300_000u64)
            .map(|i| ((i * 7919) % 1000) as f32 * 1e-3)
            .collect();
        let sum = || {
            map_ranges(data.len(), CHUNK, |r| data[r].iter().sum::<f32>())
                .into_iter()
                .sum::<f32>()
        };
        let a = with_threads(1, sum);
        let b = with_threads(4, sum);
        let c = with_threads(3, sum);
        assert_eq!(a.to_bits(), b.to_bits());
        assert_eq!(a.to_bits(), c.to_bits());
    }

    #[test]
    fn rows_mut_gives_first_row() {
        let (w, h) = (300, 700);
        let mut img = vec![0usize; w * h];
        with_threads(4, || {
            rows_mut(&mut img, w, 7, |y0, band| {
                for (i, v) in band.iter_mut().enumerate() {
                    *v = y0 + i / w;
                }
            })
        });
        for y in 0..h {
            assert!(img[y * w..(y + 1) * w].iter().all(|v| *v == y));
        }
    }

    #[test]
    fn nested_runs_inline() {
        let v = with_threads(4, || {
            map(8, 1 << 20, |i| {
                map(4, 1 << 20, |j| i * 10 + j).iter().sum::<usize>()
            })
        });
        assert_eq!(v[1], 10 * 4 + 6);
    }
}
