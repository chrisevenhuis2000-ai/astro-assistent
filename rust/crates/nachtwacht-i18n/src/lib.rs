//! Taal van Nightgazer. De bron is Nederlands; de Engelse teksten staan in `en.tsv`
//! (per regel: Nederlands, tab, Engels). `tr!("tekst")` geeft de tekst in de gekozen taal,
//! `tr!("Nog {n} minuten", n = 5)` vult daarna de benoemde plekken in.
//!
//! Een tekst die niet in de tabel staat, blijft Nederlands; `tests::every_marked_text_is_translated`
//! controleert dat er geen ontbreken.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Nl,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Nl => "nl",
            Lang::En => "en",
        }
    }

    pub fn from_code(c: &str) -> Lang {
        if c.eq_ignore_ascii_case("en") {
            Lang::En
        } else {
            Lang::Nl
        }
    }

    /// Naam van de taal in die taal zelf.
    pub fn name(self) -> &'static str {
        match self {
            Lang::Nl => "Nederlands",
            Lang::En => "English",
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(l: Lang) {
    LANG.store(matches!(l, Lang::En) as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 {
        Lang::En
    } else {
        Lang::Nl
    }
}

/// De Engelse tabel: Nederlands → Engels.
pub fn table() -> &'static HashMap<&'static str, &'static str> {
    static T: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    T.get_or_init(|| {
        include_str!("../en.tsv")
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split_once('\t'))
            .collect()
    })
}

/// Vertaal één vaste tekst. `\n` in de tabel staat voor een nieuwe regel.
pub fn t(s: &'static str) -> &'static str {
    match lang() {
        Lang::Nl => s,
        Lang::En => lookup(s).unwrap_or(s),
    }
}

fn lookup(s: &'static str) -> Option<&'static str> {
    static ESC: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    // sleutels en waarden met een echte nieuwe regel staan in de tabel als "\n"
    let esc = ESC.get_or_init(|| {
        table()
            .iter()
            .map(|(k, v)| {
                let k: &'static str = Box::leak(k.replace("\\n", "\n").into_boxed_str());
                let v: &'static str = Box::leak(v.replace("\\n", "\n").into_boxed_str());
                (k, v)
            })
            .collect()
    });
    esc.get(s).copied()
}

/// Vertaal een tekst die niet vast in de code staat (bijvoorbeeld een bewaarde keuze).
pub fn t_dyn(s: &str) -> &str {
    match lang() {
        Lang::Nl => s,
        Lang::En => table_dyn(s).unwrap_or(s),
    }
}

fn table_dyn(s: &str) -> Option<&'static str> {
    table().get(s).copied()
}

/// Vul `{naam}` in een vertaalde tekst.
pub fn fill(template: &str, args: &[(&str, String)]) -> String {
    let mut out = template.to_string();
    for (k, v) in args {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// Markeer een vaste tekst (in een `const`) voor vertaling; vertaal hem waar hij getoond
/// wordt met [`t`].
pub const fn n_(s: &'static str) -> &'static str {
    s
}

#[macro_export]
macro_rules! tr {
    ($s:literal) => {
        $crate::t($s)
    };
    ($s:literal, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::fill($crate::t($s), &[$((stringify!($k), ($v).to_string())),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dutch_is_the_source_and_english_is_looked_up() {
        set_lang(Lang::Nl);
        assert_eq!(tr!("Instellingen"), "Instellingen");
        set_lang(Lang::En);
        assert_eq!(tr!("Instellingen"), "Settings");
        assert_eq!(tr!("bestaat niet in de tabel"), "bestaat niet in de tabel");
        assert_eq!(tr!("Versie {a}", a = "0.15.0"), "Version 0.15.0");
        set_lang(Lang::Nl);
        assert_eq!(tr!("Versie {a}", a = 1), "Versie 1");
    }

    #[test]
    fn table_has_no_duplicates_or_broken_placeholders() {
        let text = include_str!("../en.tsv");
        let mut seen = std::collections::HashSet::new();
        for (n, l) in text.lines().enumerate() {
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let (nl, en) = l
                .split_once('\t')
                .unwrap_or_else(|| panic!("regel {}: geen tab", n + 1));
            assert!(seen.insert(nl), "regel {}: dubbel: {nl}", n + 1);
            assert!(!en.trim().is_empty(), "regel {}: leeg", n + 1);
            let holes = |s: &str| {
                let mut v: Vec<String> = s
                    .split('{')
                    .skip(1)
                    .filter_map(|x| x.split_once('}').map(|y| y.0.to_string()))
                    .collect();
                v.sort();
                v
            };
            assert_eq!(holes(nl), holes(en), "regel {}: andere plekken", n + 1);
        }
    }

    /// Zoekt in de broncode van alle crates naar `tr!("…")` en `n_("…")` en eist dat elke
    /// tekst in `en.tsv` staat.
    #[test]
    fn every_marked_text_is_translated() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut missing = Vec::new();
        let mut found = 0;
        let mut stack = vec![crates];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if !p.ends_with("target") {
                        stack.push(p);
                    }
                } else if p.extension().is_some_and(|x| x == "rs") {
                    let src = std::fs::read_to_string(&p).unwrap();
                    let code: String = without_tests(&src)
                        .lines()
                        .filter(|l| !l.trim_start().starts_with("//"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    for key in marked(&code) {
                        found += 1;
                        if !table().contains_key(key.as_str()) {
                            missing.push(format!("{}: {key}", p.display()));
                        }
                    }
                }
            }
        }
        assert!(found > 500, "maar {found} teksten gevonden");
        assert!(missing.is_empty(), "niet vertaald:\n{}", missing.join("\n"));
    }

    /// Namen en soorten uit de catalogi worden met `t_dyn` vertaald; die moeten er ook in.
    #[test]
    fn catalog_names_and_kinds_are_translated() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../nachtwacht-core/data");
        let mut missing = Vec::new();
        let cat = std::fs::read_to_string(data.join("catalog.json")).unwrap();
        for field in ["\"common\": \"", "\"kind\": \""] {
            for part in cat.split(field).skip(1) {
                let v = part.split('"').next().unwrap();
                // "Black Eye" is in beide talen hetzelfde
                if !v.is_empty() && v != "Black Eye" && !table().contains_key(v) {
                    missing.push(v.to_string());
                }
            }
        }
        let search = std::fs::read_to_string(data.join("zoekcatalogus.json")).unwrap();
        for kind in [
            "Bolhoop",
            "Donkere nevel",
            "Emissienevel",
            "Nevel",
            "Open sterrenhoop",
            "Planetaire nevel",
            "Reflectienevel",
            "Sterrenstelsel",
            "Sterrenstelsels",
            "Supernovarest",
        ] {
            assert!(
                search.contains(&format!("\"{kind}\""))
                    || kind == "Nevel"
                    || kind == "Sterrenstelsels"
            );
            if !table().contains_key(kind) {
                missing.push(kind.to_string());
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "niet vertaald: {missing:?}");
    }

    /// Broncode zonder `#[cfg(test)]`-blokken (die mogen Nederlands blijven), ook als er
    /// daarna nog gewone code staat.
    fn without_tests(src: &str) -> String {
        let mut out = String::new();
        let mut rest = src;
        while let Some(i) = rest.find("#[cfg(test)]") {
            out.push_str(&rest[..i]);
            let after = &rest[i..];
            let Some(open) = after.find('{') else {
                return out;
            };
            let mut depth = 0;
            let mut end = after.len();
            for (j, c) in after[open..].char_indices() {
                match c {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + j + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            rest = &after[end..];
        }
        out.push_str(rest);
        out
    }

    /// Letterlijke teksten na `tr!(` of `n_(`; `\"` wordt `"`, `\n` blijft zoals in de tabel
    /// en een `\` aan het eind van een regel slaat de nieuwe regel en de inspringing over.
    fn marked(line: &str) -> Vec<String> {
        let mut out = Vec::new();
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if !line.is_char_boundary(i) {
                i += 1;
                continue;
            }
            let rest = &line[i..];
            let word_start = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
            let tag = if rest.starts_with("tr!(") && word_start {
                4
            } else if rest.starts_with("n_(") && word_start {
                3
            } else {
                i += 1;
                continue;
            };
            let mut j = i + tag;
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < b.len() && b[j] == b'"' {
                let mut s = String::new();
                let mut chars = line[j + 1..].chars().peekable();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            Some('"') => s.push('"'),
                            Some('\\') => s.push('\\'),
                            Some('\n') => {
                                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                                    chars.next();
                                }
                            }
                            Some(o) => {
                                s.push('\\');
                                s.push(o);
                            }
                            None => {}
                        },
                        c => s.push(c),
                    }
                }
                out.push(s);
            }
            i = j.max(i + 1);
        }
        out
    }
}
