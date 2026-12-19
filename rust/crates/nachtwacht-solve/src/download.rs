//! De sterrencatalogus bij het eerste gebruik downloaden.
//!
//! Het bestand staat niet in git maar als bijlage bij een release van deze repository
//! ([`CATALOG_URL`]). Downloaden gaat naar `<naam>.part` naast het doel; een afgebroken
//! download gaat de volgende keer verder (HTTP Range). Pas als de lengte en de SHA-256
//! kloppen, wordt het bestand in één keer op zijn plek gezet (hernoemen), zodat er nooit een
//! half bestand als catalogus staat.
//!
//! Testhaak: de omgevingsvariabele `NACHTWACHT_STERRENCATALOGUS` wijst naar een eigen
//! catalogusbestand; [`open_default`] gebruikt dan dat bestand.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::catfile::CatalogFile;
use crate::{CancelToken, SolveError};

/// Naam van het catalogusbestand (ook de naam van de releasebijlage).
pub const CATALOG_FILE_NAME: &str = "nightgazer-sterren-1.ngsc";
/// Tag van de release waar het bestand bij hoort.
pub const CATALOG_RELEASE_TAG: &str = "sterrencatalogus-1";
/// Waar het bestand vandaan komt.
pub const CATALOG_URL: &str = "https://github.com/chrisevenhuis2000-ai/astro-assistent/releases/download/sterrencatalogus-1/nightgazer-sterren-1.ngsc";
/// SHA-256 van het bestand (zie `tools/make_star_catalog.py`).
pub const CATALOG_SHA256: &str = "1f123bcfd9f8f958ee3e0b2d0ddff39a38c45383655c0ebe6dac9a05729aa85a";
/// Grootte in bytes.
pub const CATALOG_SIZE: u64 = 25_741_178;
/// Omgevingsvariabele met een eigen catalogusbestand.
pub const ENV_CATALOG: &str = "NACHTWACHT_STERRENCATALOGUS";

/// Wat er gedownload moet worden.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    /// Kleine letters, hexadecimaal.
    pub sha256: String,
    pub size: u64,
}

impl Source {
    /// De catalogus van Nightgazer.
    pub fn official() -> Self {
        Self {
            url: CATALOG_URL.into(),
            sha256: CATALOG_SHA256.into(),
            size: CATALOG_SIZE,
        }
    }
}

/// Standaardplek: `<gegevensmap>/catalogus/nightgazer-sterren-1.ngsc`.
pub fn default_path() -> PathBuf {
    nachtwacht_core::settings::data_dir()
        .join("catalogus")
        .join(CATALOG_FILE_NAME)
}

/// Het bestand dat [`open_default`] opent: [`ENV_CATALOG`] als die gezet is, anders
/// [`default_path`].
pub fn active_path() -> PathBuf {
    std::env::var_os(ENV_CATALOG)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default_path)
}

fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Toestand van de catalogus op schijf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Niet aanwezig.
    Missing,
    /// Een onderbroken download van zoveel bytes (gaat verder bij de volgende download).
    Partial { bytes: u64 },
    /// Aanwezig met de verwachte grootte (het controlegetal controleert [`verify`]).
    Present { bytes: u64 },
    /// Aanwezig, maar met een andere grootte (een eigen of oudere catalogus).
    Other { bytes: u64 },
}

/// Kijk wat er op schijf staat (snel: alleen de grootte).
pub fn status(dest: &Path, src: &Source) -> Status {
    match fs::metadata(dest) {
        Ok(m) if m.len() == src.size => Status::Present { bytes: m.len() },
        Ok(m) => Status::Other { bytes: m.len() },
        Err(_) => match fs::metadata(part_path(dest)) {
            Ok(m) => Status::Partial { bytes: m.len() },
            Err(_) => Status::Missing,
        },
    }
}

/// SHA-256 van een bestand (kleine letters).
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Klopt het controlegetal van het bestand?
pub fn verify(dest: &Path, src: &Source) -> Result<bool, SolveError> {
    match sha256_file(dest) {
        Ok(s) => Ok(s.eq_ignore_ascii_case(&src.sha256)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(SolveError::CatalogMissing {
            path: dest.to_path_buf(),
        }),
        Err(e) => Err(SolveError::Download {
            detail: e.to_string(),
        }),
    }
}

/// Open de catalogus op [`active_path`]. Geeft [`SolveError::CatalogMissing`] als hij er
/// (nog) niet is.
pub fn open_default() -> Result<CatalogFile, SolveError> {
    CatalogFile::open(active_path())
}

/// Open de catalogus op [`default_path`] en download hem eerst als hij ontbreekt of een
/// download onderbroken was. `progress(bytes, totaal)`.
pub fn ensure_catalog(
    progress: &mut dyn FnMut(u64, u64),
    cancel: &CancelToken,
) -> Result<CatalogFile, SolveError> {
    if std::env::var_os(ENV_CATALOG).is_some_and(|v| !v.is_empty()) {
        return open_default();
    }
    let dest = default_path();
    let src = Source::official();
    if !matches!(
        status(&dest, &src),
        Status::Present { .. } | Status::Other { .. }
    ) {
        download(&src, &dest, progress, cancel)?;
    }
    CatalogFile::open(&dest)
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .user_agent(concat!("Nightgazer/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn net_error(e: ureq::Error) -> SolveError {
    match e {
        ureq::Error::StatusCode(c) => SolveError::Download {
            detail: format!("HTTP {c}"),
        },
        e => SolveError::Offline {
            detail: e.to_string(),
        },
    }
}

/// Download `src` naar `dest` (hervat een eerdere `.part`), controleer grootte en SHA-256 en
/// zet het bestand dan atomair op zijn plek. `progress(bytes, totaal)` na elk stuk. Bij
/// afbreken blijft het halve bestand staan voor de volgende keer.
pub fn download(
    src: &Source,
    dest: &Path,
    progress: &mut dyn FnMut(u64, u64),
    cancel: &CancelToken,
) -> Result<(), SolveError> {
    let io = |e: std::io::Error| SolveError::Download {
        detail: e.to_string(),
    };
    if let Some(dir) = dest.parent() {
        fs::create_dir_all(dir).map_err(io)?;
    }
    let part = part_path(dest);
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > src.size {
        fs::remove_file(&part).map_err(io)?;
        have = 0;
    }
    let mut retried = false;
    while have < src.size {
        if cancel.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let mut req = agent().get(&src.url);
        if have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::StatusCode(416)) if !retried => {
                // de server kent dit stuk niet (ander bestand?): opnieuw beginnen
                fs::remove_file(&part).map_err(io)?;
                have = 0;
                retried = true;
                continue;
            }
            Err(e) => return Err(net_error(e)),
        };
        let partial = resp.status().as_u16() == 206;
        let mut out = if partial && have > 0 {
            OpenOptions::new().append(true).open(&part).map_err(io)?
        } else {
            // volledig antwoord: van voren af aan
            have = 0;
            File::create(&part).map_err(io)?
        };
        progress(have, src.size);
        let mut reader = resp
            .into_body()
            .into_with_config()
            .limit(src.size.saturating_mul(2).max(1 << 20))
            .reader();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            if cancel.is_cancelled() {
                let _ = out.flush();
                return Err(SolveError::Cancelled);
            }
            let n = match reader.read(&mut buf) {
                Ok(n) => n,
                Err(e) => {
                    let _ = out.flush();
                    return Err(SolveError::Offline {
                        detail: e.to_string(),
                    });
                }
            };
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(io)?;
            have += n as u64;
            progress(have.min(src.size), src.size);
            if have > src.size {
                break;
            }
        }
        out.flush().map_err(io)?;
        drop(out);
        if have < src.size {
            return Err(SolveError::Offline {
                detail: tr_incomplete(have, src.size),
            });
        }
    }
    let size = fs::metadata(&part).map_err(io)?.len();
    let sha = sha256_file(&part).map_err(io)?;
    if size != src.size || !sha.eq_ignore_ascii_case(&src.sha256) {
        let _ = fs::remove_file(&part);
        return Err(SolveError::Download {
            detail: nachtwacht_i18n::tr!(
                "het controlegetal klopt niet (bestand weggegooid, probeer opnieuw)"
            )
            .to_string(),
        });
    }
    fs::rename(&part, dest).map_err(io)?;
    Ok(())
}

fn tr_incomplete(have: u64, size: u64) -> String {
    nachtwacht_i18n::tr!(
        "verbinding verbroken na {a} van {b} MB; de volgende keer gaat hij verder",
        a = format!("{:.1}", have as f64 / 1e6),
        b = format!("{:.1}", size as f64 / 1e6)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Kleine HTTP-server voor de tests: Range-ondersteuning en, als `cut` > 0, de eerste
    /// verbinding afbreken na zoveel bytes.
    fn serve(data: Vec<u8>, cut: usize, ranges: bool) -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/cat.ngsc", l.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for (k, s) in l.incoming().enumerate() {
                let Ok(mut s) = s else { break };
                h.fetch_add(1, Ordering::SeqCst);
                let mut r = std::io::BufReader::new(s.try_clone().unwrap());
                let mut start = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    let low = line.to_ascii_lowercase();
                    if let Some(v) = low.strip_prefix("range: bytes=") {
                        start = v.trim().trim_end_matches('-').parse().unwrap_or(0);
                    }
                }
                let (code, body) = if ranges && start > 0 {
                    if start >= data.len() {
                        let _ = s.write_all(
                            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    }
                    ("206 Partial Content", &data[start..])
                } else {
                    ("200 OK", &data[..])
                };
                let head = format!(
                    "HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let send = if k == 0 && cut > 0 {
                    &body[..cut]
                } else {
                    body
                };
                let _ = s.write_all(send);
                let _ = s.flush();
            }
        });
        (url, hits)
    }

    fn src_for(url: String, data: &[u8]) -> Source {
        Source {
            url,
            sha256: Sha256::digest(data)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            size: data.len() as u64,
        }
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 31 % 251) as u8).collect()
    }

    #[test]
    fn downloads_verifies_and_moves_into_place() {
        let d = data(300_000);
        let (url, _) = serve(d.clone(), 0, true);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("sub").join("cat.ngsc");
        let src = src_for(url, &d);
        assert_eq!(status(&dest, &src), Status::Missing);
        let mut last = (0, 0);
        download(&src, &dest, &mut |a, b| last = (a, b), &CancelToken::new()).unwrap();
        assert_eq!(last, (300_000, 300_000));
        assert_eq!(std::fs::read(&dest).unwrap(), d);
        assert!(!part_path(&dest).exists());
        assert_eq!(status(&dest, &src), Status::Present { bytes: 300_000 });
        assert!(verify(&dest, &src).unwrap());
    }

    #[test]
    fn resumes_after_a_broken_connection() {
        let d = data(400_000);
        let (url, hits) = serve(d.clone(), 150_000, true);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("cat.ngsc");
        let src = src_for(url, &d);
        let e = download(&src, &dest, &mut |_, _| {}, &CancelToken::new()).unwrap_err();
        assert!(matches!(e, SolveError::Offline { .. }), "{e:?}");
        assert_eq!(status(&dest, &src), Status::Partial { bytes: 150_000 });
        download(&src, &dest, &mut |_, _| {}, &CancelToken::new()).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), d);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn server_without_ranges_restarts_and_bad_checksum_is_rejected() {
        let d = data(100_000);
        let (url, _) = serve(d.clone(), 0, false);
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("cat.ngsc");
        std::fs::write(part_path(&dest), &d[..5000]).unwrap();
        let src = src_for(url.clone(), &d);
        download(&src, &dest, &mut |_, _| {}, &CancelToken::new()).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), d);
        // verkeerd controlegetal: niets op zijn plek, deel weg
        let dest2 = dir.path().join("cat2.ngsc");
        let mut bad = src_for(url, &d);
        bad.sha256 = "00".repeat(32);
        let e = download(&bad, &dest2, &mut |_, _| {}, &CancelToken::new()).unwrap_err();
        assert!(matches!(e, SolveError::Download { .. }), "{e:?}");
        assert!(!dest2.exists() && !part_path(&dest2).exists());
    }

    #[test]
    fn offline_and_cancelled_give_clean_errors() {
        // een poort waar niemand luistert
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let src = Source {
            url: format!("http://127.0.0.1:{port}/cat.ngsc"),
            sha256: "00".repeat(32),
            size: 10,
        };
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("cat.ngsc");
        let e = download(&src, &dest, &mut |_, _| {}, &CancelToken::new()).unwrap_err();
        assert!(matches!(e, SolveError::Offline { .. }), "{e:?}");
        assert!(e.to_string().contains("verbinding") || e.to_string().contains("connection"));
        let c = CancelToken::new();
        c.cancel();
        let e = download(&src, &dest, &mut |_, _| {}, &c).unwrap_err();
        assert_eq!(e, SolveError::Cancelled);
        assert!(matches!(
            CatalogFile::open(&dest),
            Err(SolveError::CatalogMissing { .. })
        ));
    }
}
