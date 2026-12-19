//! Catalogus van mooie doelen voor 731 mm met een full-frame camera.
//!
//! RA in uren (J2000), Dec in graden, grootte in boogminuten (lange x korte as).
//! De lijst staat in `data/catalog.json` (gemaakt uit de Python-catalogus).

use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Target {
    pub name: String,
    pub common: String,
    pub kind: String,
    pub ra_h: f64,
    pub dec_d: f64,
    pub size_w: f64,
    pub size_h: f64,
    pub mag: f64,
}

impl Target {
    pub fn label(&self) -> String {
        if self.common.is_empty() {
            self.name.clone()
        } else {
            format!("{} – {}", self.name, nachtwacht_i18n::t_dyn(&self.common))
        }
    }
}

pub fn targets() -> &'static [Target] {
    static CAT: OnceLock<Vec<Target>> = OnceLock::new();
    CAT.get_or_init(|| {
        serde_json::from_str(include_str!("../data/catalog.json")).expect("catalog.json is geldig")
    })
}

pub fn by_name(name: &str) -> Option<&'static Target> {
    targets().iter().find(|t| t.name == name)
}

// --- Zoeken -------------------------------------------------------------------------------

/// Eén regel uit de zoekcatalogus (OpenNGC, zie `tools/make_search_catalog.py`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
struct Row(
    String,
    String,
    String,
    String,
    f64,
    f64,
    f64,
    f64,
    Option<f64>,
);

#[derive(Deserialize)]
struct SearchFile {
    objects: Vec<Row>,
}

/// Bron van de zoekcatalogus, voor de vermelding in de app.
pub const SEARCH_SOURCE: &str =
    "OpenNGC © 2017 Mattia Verga, CC-BY-SA 4.0 (github.com/mattiaverga/OpenNGC)";

/// Een object uit de zoekcatalogus, met de andere namen (M, Caldwell, Sh2, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub target: Target,
    pub aliases: Vec<String>,
}

fn search_rows() -> &'static [Found] {
    static CAT: OnceLock<Vec<Found>> = OnceLock::new();
    CAT.get_or_init(|| {
        let f: SearchFile = serde_json::from_str(include_str!("../data/zoekcatalogus.json"))
            .expect("zoekcatalogus.json is geldig");
        f.objects
            .into_iter()
            .map(|r| {
                let aliases: Vec<String> =
                    r.1.split(';')
                        .filter(|a| !a.is_empty())
                        .map(String::from)
                        .collect();
                // Messier-nummer als naam, net als in de eigen lijst ("M42")
                let (name, mut aliases) = match aliases.first() {
                    Some(m) if m.starts_with('M') && m[1..].chars().all(|c| c.is_ascii_digit()) => {
                        let mut rest = aliases.clone();
                        rest[0] = r.0.clone();
                        (m.clone(), rest)
                    }
                    _ => (r.0.clone(), aliases),
                };
                aliases.retain(|a| *a != name);
                Found {
                    target: Target {
                        name,
                        common: r.2,
                        kind: r.3,
                        ra_h: r.4,
                        dec_d: r.5,
                        size_w: r.6,
                        size_h: r.7,
                        mag: r.8.unwrap_or(99.0),
                    },
                    aliases,
                }
            })
            .collect()
    })
}

/// Alle objecten uit de zoekcatalogus (OpenNGC), bijvoorbeeld om ze op een kaart te tekenen.
/// Maten in boogminuten; 99 = geen helderheid bekend.
pub fn search_objects() -> &'static [Found] {
    search_rows()
}

/// Vergelijkbare vorm: kleine letters zonder spaties, streepjes en voorloopnullen
/// ("NGC 0891", "ngc891" en "NGC-891" worden allemaal "ngc891").
pub fn norm(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    // voorloopnullen in het nummer weg
    let split = s.find(|c: char| c.is_ascii_digit()).unwrap_or(s.len());
    let (pre, num) = s.split_at(split);
    let num = num.trim_start_matches('0');
    let num = if num.is_empty() && split < s.len() {
        "0"
    } else {
        num
    };
    format!("{pre}{num}")
}

/// Zoek in de eigen lijst en in de zoekcatalogus op naam, andere naam of bijnaam.
/// Exacte namen eerst, dan namen die zo beginnen, dan bijnamen. Hoogstens `max` treffers.
pub fn search(query: &str, max: usize) -> Vec<Found> {
    let q = norm(query);
    if q.is_empty() {
        return Vec::new();
    }
    let ql = query.trim().to_lowercase();
    let mut hits: Vec<(u8, f64, &Found)> = Vec::new();
    for e in index() {
        let rank = if e.norms.contains(&q) {
            0
        } else if e.norms.iter().any(|n| n.starts_with(&q)) {
            1
        } else if ql.len() >= 3 && e.texts.iter().any(|c| c.contains(&ql)) {
            2
        } else {
            continue;
        };
        hits.push((rank, e.found.target.mag, &e.found));
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    hits.into_iter().take(max).map(|h| h.2.clone()).collect()
}

/// Zoekindex: de eigen lijst (met de andere namen uit OpenNGC erbij) en daarna de rest van
/// OpenNGC zonder wat al in de eigen lijst staat. Eén keer opgebouwd.
struct Entry {
    found: Found,
    norms: Vec<String>,
    texts: Vec<String>,
}

fn index() -> &'static [Entry] {
    static IDX: OnceLock<Vec<Entry>> = OnceLock::new();
    IDX.get_or_init(|| {
        let rows = search_rows();
        let row_norms: Vec<Vec<String>> = rows
            .iter()
            .map(|f| {
                std::iter::once(&f.target.name)
                    .chain(f.aliases.iter())
                    .map(|n| norm(n))
                    .collect()
            })
            .collect();
        let curated: std::collections::HashSet<String> =
            targets().iter().map(|t| norm(&t.name)).collect();
        let entry = |found: Found| {
            let norms = std::iter::once(&found.target.name)
                .chain(found.aliases.iter())
                .map(|n| norm(n))
                .collect();
            let texts = std::iter::once(&found.target.common)
                .chain(found.aliases.iter())
                .map(|c| c.to_lowercase())
                .collect();
            Entry {
                found,
                norms,
                texts,
            }
        };
        let mut out: Vec<Entry> = targets()
            .iter()
            .map(|t| {
                let key = norm(&t.name);
                let aliases = rows
                    .iter()
                    .zip(&row_norms)
                    .find(|(_, n)| n.contains(&key))
                    .map(|(f, _)| {
                        let mut a = f.aliases.clone();
                        a.push(f.target.name.clone());
                        a.push(f.target.common.clone());
                        a
                    })
                    .unwrap_or_default();
                entry(Found {
                    target: t.clone(),
                    aliases,
                })
            })
            .collect();
        out.extend(
            rows.iter()
                .zip(&row_norms)
                .filter(|(_, n)| !n.iter().any(|x| curated.contains(x)))
                .map(|(f, _)| entry(f.clone())),
        );
        out
    })
}

// --- Coördinaten invoeren -----------------------------------------------------------------

fn sexagesimal(s: &str) -> Option<(f64, bool)> {
    let t = s.trim();
    let neg = t.starts_with('-') || t.starts_with('−');
    let parts: Vec<f64> = t
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .filter(|p| !p.is_empty())
        .map(|p| p.replace(',', ".").parse::<f64>())
        .collect::<Result<_, _>>()
        .ok()?;
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let v = parts
        .iter()
        .zip([1.0, 60.0, 3600.0])
        .map(|(x, d)| x / d)
        .sum::<f64>();
    Some((v, neg))
}

/// Rechte klimming in uren: "05:35:17", "5h35m17s", "5 35 17.3", "5.588" of "83.82°" (graden).
pub fn parse_ra(s: &str) -> Option<f64> {
    let t = s.trim().to_lowercase();
    let (v, neg) = sexagesimal(&t)?;
    if neg {
        return None;
    }
    let h = if t.ends_with('°') || t.ends_with('d') || t.contains("deg") {
        v / 15.0
    } else {
        v
    };
    (0.0..24.0).contains(&h).then_some(h)
}

/// Declinatie in graden: "-05:23:28", "-5°23'28\"", "+41 16", "-5.39".
pub fn parse_dec(s: &str) -> Option<f64> {
    let (v, neg) = sexagesimal(s)?;
    let d = if neg { -v } else { v };
    (-90.0..=90.0).contains(&d).then_some(d)
}

// --- Online opzoeken (CDS Sesame) ---------------------------------------------------------

/// Adres van de naamzoeker van CDS (Simbad, NED, VizieR) voor namen die niet in de
/// catalogus staan, zoals "Sh2-129" of "LDN 1235".
pub fn sesame_url(name: &str) -> String {
    let enc: String = name
        .trim()
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    format!("https://cds.unistra.fr/cgi-bin/nph-sesame/-oxp/SNV?{enc}")
}

/// Haal RA (uren) en Dec (graden) uit het XML-antwoord van Sesame.
pub fn parse_sesame(xml: &str) -> Option<(f64, f64)> {
    let tag = |t: &str| -> Option<f64> {
        let open = format!("<{t}>");
        let i = xml.find(&open)? + open.len();
        let j = xml[i..].find('<')? + i;
        xml[i..j].trim().parse().ok()
    };
    let (ra, dec) = (tag("jradeg")?, tag("jdedeg")?);
    Some((ra / 15.0, dec))
}

/// Zoek een naam online op. Werkt alleen met internet.
pub fn resolve_online(name: &str) -> Result<(f64, f64), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let text = agent
        .get(sesame_url(name))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    parse_sesame(&text).ok_or_else(|| tr!("\"{a}\" niet gevonden", a = name.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_by_any_name() {
        let first = |q: &str| search(q, 5).first().map(|f| f.target.name.clone());
        assert_eq!(first("m42").as_deref(), Some("M42"));
        // de eigen lijst wint: Nederlandse bijnaam
        assert_eq!(search("M42", 1)[0].target.common, "Orionnevel");
        assert_eq!(first("NGC 0891").as_deref(), Some("NGC 891"));
        assert_eq!(first("ngc-6888").as_deref(), Some("NGC 6888"));
        // Caldwell en Engelse bijnaam
        assert_eq!(first("C20").as_deref(), Some("NGC 7000"));
        // geen dubbele: C9 is de eigen Sh2-155
        assert_eq!(first("C9").as_deref(), Some("Sh2-155"));
        assert_eq!(search("Sh2-155", 5).len(), 1);
        let pin = search("pinwheel", 5);
        assert!(pin.iter().any(|f| f.target.name == "M99"), "{pin:?}");
        // Engelse naam vindt het eigen doel met de Nederlandse naam
        assert_eq!(search("triangulum", 1)[0].target.common, "Driehoeknevel");
        assert!(search("", 5).is_empty());
        assert!(search("zzzzqq", 5).is_empty());
        // alle Messier-objecten die OpenNGC kent
        let m = search_rows()
            .iter()
            .filter(|f| f.target.name.starts_with('M') && !f.target.name.starts_with("Mel"))
            .count();
        assert!(m >= 105, "{m}");
    }

    #[test]
    fn coordinates() {
        let close = |a: Option<f64>, b: f64| assert!((a.unwrap() - b).abs() < 1e-4, "{a:?} {b}");
        close(parse_ra("05:35:17"), 5.0 + 35.0 / 60.0 + 17.0 / 3600.0);
        close(parse_ra("5h35m17s"), 5.0 + 35.0 / 60.0 + 17.0 / 3600.0);
        close(parse_ra("83.82°"), 83.82 / 15.0);
        close(parse_ra("20.5"), 20.5);
        assert!(parse_ra("25:00").is_none());
        assert!(parse_ra("-1").is_none());
        close(parse_dec("-05:23:28"), -(5.0 + 23.0 / 60.0 + 28.0 / 3600.0));
        close(parse_dec("-0°30'"), -0.5);
        close(parse_dec("+41 16"), 41.0 + 16.0 / 60.0);
        close(parse_dec("44,5"), 44.5);
        assert!(parse_dec("91").is_none());
        assert!(parse_dec("abc").is_none());
    }

    #[test]
    fn sesame() {
        assert_eq!(
            sesame_url("Sh2 129"),
            "https://cds.unistra.fr/cgi-bin/nph-sesame/-oxp/SNV?Sh2%20129"
        );
        let xml = "<Sesame><Target><Resolver name=\"S=Simbad\"><jpos>21:11:48.0 +59:59:00</jpos>\
                   <jradeg>317.95</jradeg><jdedeg>+59.983</jdedeg></Resolver></Target></Sesame>";
        let (ra, dec) = parse_sesame(xml).unwrap();
        assert!((ra - 317.95 / 15.0).abs() < 1e-9 && (dec - 59.983).abs() < 1e-9);
        assert!(parse_sesame("<Sesame><INFO>nothing found</INFO></Sesame>").is_none());
    }

    #[test]
    fn catalog_loads() {
        let t = super::by_name("M42").unwrap();
        assert_eq!(t.label(), "M42 – Orionnevel");
        assert!(super::targets().len() >= 40);
        assert_eq!(super::by_name("M106").unwrap().label(), "M106");
    }
}
