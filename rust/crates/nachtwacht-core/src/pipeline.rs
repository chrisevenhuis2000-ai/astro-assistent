//! Hulpjes voor het tabblad Pipeline (de bestaande Python-pipeline met Siril).

use std::path::{Path, PathBuf};

/// `work_dir` uit config.yaml halen zonder YAML-bibliotheek.
pub fn read_work_dir(pipeline_folder: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(pipeline_folder.join("config.yaml")).ok()?;
    for line in text.lines() {
        let l = line.trim_start();
        if let Some(rest) = l.strip_prefix("work_dir") {
            let rest = rest.trim_start();
            if let Some(v) = rest.strip_prefix(':') {
                let v = v
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_matches(['"', '\''])
                    .trim();
                if !v.is_empty() {
                    return Some(PathBuf::from(v));
                }
            }
        }
    }
    None
}

/// Nieuwste .jpg onder de werkmap (niet in `logs`).
pub fn latest_result(work_dir: &Path) -> Option<PathBuf> {
    fn walk(dir: &Path, best: &mut Option<(std::time::SystemTime, PathBuf)>, depth: usize) {
        if depth > 8 {
            return;
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n == "logs") {
                    continue;
                }
                walk(&p, best, depth + 1);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("jpg")) {
                if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                    if best.as_ref().is_none_or(|b| t > b.0) {
                        *best = Some((t, p));
                    }
                }
            }
        }
    }
    let mut best = None;
    walk(work_dir, &mut best, 0);
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_dir_and_latest() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("config.yaml"),
            "# test\nwork_dir: \"D:/Astro/werk\"  # map\nsiril: x\n",
        )
        .unwrap();
        assert_eq!(
            read_work_dir(d.path()),
            Some(PathBuf::from("D:/Astro/werk"))
        );
        let w = d.path().join("werk");
        std::fs::create_dir_all(w.join("sessies/a")).unwrap();
        std::fs::create_dir_all(w.join("logs")).unwrap();
        std::fs::write(w.join("logs/x.jpg"), b"").unwrap();
        std::fs::write(w.join("sessies/a/M42.jpg"), b"").unwrap();
        assert_eq!(latest_result(&w).unwrap().file_name().unwrap(), "M42.jpg");
        assert_eq!(read_work_dir(&w), None);
    }
}
