//! Sterren met kleur uit de APASS-catalogus (DR9, VizieR `II/336/apass9`), voor de
//! fotometrische kleurkalibratie. Opgehaald via de openbare ASU-TSV-interface van VizieR
//! (CDS Straatsburg) en bewaard in de gewone beeldcache, zodat een veld maar één keer
//! gedownload wordt.

use crate::skyimages::{agent, cached, get_bytes, quote_plus};
use nachtwacht_i18n::tr;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApassStar {
    pub ra: f64,
    pub dec: f64,
    pub v: f64,
    pub b: f64,
    /// Sloan r'
    pub r: f64,
}

const HOSTS: [&str; 2] = [
    "https://vizier.cds.unistra.fr",
    "https://vizier.cfa.harvard.edu",
];

/// Adres van de zoekvraag: cirkel met straal `radius` (graden) rond ra/dec (graden).
pub fn query_url(host: &str, ra: f64, dec: f64, radius: f64, max_v: f64) -> String {
    let params = [
        ("-source", "II/336/apass9".to_string()),
        ("-c", format!("{ra:.5} {dec:+.5}")),
        ("-c.rd", format!("{radius:.4}")),
        ("-out", "RAJ2000,DEJ2000,Vmag,Bmag,r'mag".to_string()),
        ("-out.max", "5000".to_string()),
        ("-sort", "Vmag".to_string()),
        ("Vmag", format!("<{max_v:.1}")),
        ("-oc.form", "d".to_string()),
    ];
    let qs: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{k}={}", quote_plus(v)))
        .collect();
    format!("{host}/viz-bin/asu-tsv?{}", qs.join("&"))
}

/// Lees het TSV-antwoord: commentaar (`#`), kolomnamen, eenheden, een streepjesregel, en
/// daarna de sterren. Regels met een lege magnitude vallen af.
pub fn parse_tsv(text: &str) -> Vec<ApassStar> {
    let mut lines = text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty());
    let Some(header) = lines.next() else {
        return vec![];
    };
    let cols: Vec<&str> = header.split('\t').map(str::trim).collect();
    let idx = |name: &str| cols.iter().position(|c| *c == name);
    let (Some(ira), Some(ide), Some(iv), Some(ib), Some(ir)) = (
        idx("RAJ2000"),
        idx("DEJ2000"),
        idx("Vmag"),
        idx("Bmag"),
        idx("r'mag"),
    ) else {
        return vec![];
    };
    lines
        .filter(|l| !l.starts_with('-'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').map(str::trim).collect();
            let g = |i: usize| f.get(i).and_then(|s| s.parse::<f64>().ok());
            Some(ApassStar {
                ra: g(ira)?,
                dec: g(ide)?,
                v: g(iv)?,
                b: g(ib)?,
                r: g(ir)?,
            })
        })
        .collect()
}

/// APASS-sterren in een cirkel (uit de cache of van VizieR). Testhaak:
/// `NACHTWACHT_APASS_FILE` = een VizieR-TSV die in plaats van het netwerk gebruikt wordt
/// (voor tests en schermafbeeldingen zonder internet).
pub fn fetch(ra: f64, dec: f64, radius: f64, max_v: f64) -> Result<Vec<ApassStar>, String> {
    if let Some(f) = std::env::var_os("NACHTWACHT_APASS_FILE") {
        let t = std::fs::read_to_string(&f)
            .map_err(|e| format!("{}: {e}", std::path::Path::new(&f).display()))?;
        return Ok(parse_tsv(&t));
    }
    let key = format!("apass9:{ra:.3}:{dec:.3}:{radius:.3}:{max_v:.1}");
    let data = cached(&key, || {
        if std::env::var_os("NACHTWACHT_OFFLINE").is_some() {
            return Err("offline (NACHTWACHT_OFFLINE)".into());
        }
        let a = agent(120);
        let mut last = String::new();
        for host in HOSTS {
            match get_bytes(&a, &query_url(host, ra, dec, radius, max_v), false) {
                Ok(b) if !parse_tsv(&String::from_utf8_lossy(&b)).is_empty() => return Ok(b),
                Ok(_) => last = tr!("{host}: geen sterren in het antwoord", host = host),
                Err(e) => last = format!("{host}: {e}"),
            }
        }
        Err(tr!("APASS ophalen mislukt ({last})", last = last))
    })?;
    Ok(parse_tsv(&String::from_utf8_lossy(&data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_query_and_parses_answer() {
        let u = query_url(HOSTS[0], 83.82208, -5.39111, 0.6, 14.0);
        assert!(u.starts_with(
            "https://vizier.cds.unistra.fr/viz-bin/asu-tsv?-source=II%2F336%2Fapass9"
        ));
        assert!(u.contains("-c=83.82208+-5.39111"));
        assert!(u.contains("Vmag=%3C14.0"));
        assert!(u.contains("r%27mag"));
        // opbouw zoals VizieR ASU-TSV antwoordt (commentaar, namen, eenheden, streepjes)
        let tsv = "#\n#   VizieR Astronomical Server\n#Coosys\tJ2000:\teq_FK5 J2000\n\
RAJ2000\tDEJ2000\tVmag\tBmag\tr'mag\n\
deg\tdeg\tmag\tmag\tmag\n\
----------\t----------\t------\t------\t------\n\
83.818660\t-5.389680\t6.736\t6.709\t6.890\n\
83.900000\t-5.400000\t12.100\t\t11.950\n\
83.700001\t-5.300000\t13.002\t13.900\t12.701\n";
        let s = parse_tsv(tsv);
        assert_eq!(s.len(), 2);
        assert!((s[0].ra - 83.81866).abs() < 1e-9 && (s[1].b - 13.9).abs() < 1e-9);
    }
}
