//! Versienummers vergelijken zoals de Python-updater (`vtuple`).

/// De eerste drie getallen uit een versietekst, bv. `v0.10.2-beta` → `[0, 10, 2]`.
pub fn vtuple(v: &str) -> Vec<u64> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in v.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() {
            cur.push(ch);
        } else if !cur.is_empty() {
            out.push(cur.parse().unwrap_or(0));
            cur.clear();
            if out.len() == 3 {
                break;
            }
        }
    }
    if out.is_empty() {
        out.push(0);
    }
    out
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    vtuple(candidate) > vtuple(current)
}

#[cfg(test)]
mod tests {
    #[test]
    fn compare() {
        assert!(super::is_newer("0.10.0", "0.9.9"));
        assert!(super::is_newer("v1.0.0", "0.5.0"));
        assert!(!super::is_newer("0.5.0", "0.5.0"));
        assert_eq!(super::vtuple("geen"), vec![0]);
    }
}
