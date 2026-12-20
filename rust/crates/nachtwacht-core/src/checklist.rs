//! Checklist voor de avond: opbouw tot afbouw, per nacht afgevinkt (zelfde opslag als de
//! Python-app: `settings["checklist"][<nacht>][<regel>] = true`).
//!
//! Twee lijsten: [`OWN_ITEMS`] voor de eigen besturing van Nightgazer (Apparatuur →
//! Pooluitlijning → Scherpstellen → Kadreren → Sequentie → Automatisch, de standaard) en
//! [`ITEMS`] voor wie met NINA werkt (de oude lijst, ongewijzigd). [`items`] kiest.

use chrono::{DateTime, Duration, Local, Timelike};

pub const ITEMS: [(&str, &[&str]); 5] = [
    (
        nachtwacht_i18n::n_("Overdag"),
        &[
            nachtwacht_i18n::n_("Accu's van de 6D geladen (of dummy-accu op netstroom)"),
            nachtwacht_i18n::n_("Laptop geladen, NINA en PHD2 bijgewerkt"),
            nachtwacht_i18n::n_("Genoeg vrije schijfruimte (> 30 GB)"),
            nachtwacht_i18n::n_("Weer en doel gekozen in de app"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Opbouw"),
        &[
            nachtwacht_i18n::n_("Statief op de vaste punten, waterpas"),
            nachtwacht_i18n::n_("Montering op en contragewicht erop"),
            nachtwacht_i18n::n_("Telescoop erop en in balans (RA en Dec)"),
            nachtwacht_i18n::n_("Telescoop buiten laten uitkoelen (minstens 1 uur)"),
            nachtwacht_i18n::n_("Dauwband om de corrector, aangesloten"),
            nachtwacht_i18n::n_("Kabels vastgezet, ruimte voor de meridian flip"),
            nachtwacht_i18n::n_("Camera: RAW, handmatig, beeldstabilisatie en lange-sluitertijd-ruisonderdrukking UIT"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Uitlijnen"),
        &[
            nachtwacht_i18n::n_("Pooluitlijning grof (poolzoeker) en fijn (TPPA < 2′)"),
            nachtwacht_i18n::n_("Collimatie gecontroleerd met een onscherpe ster"),
            nachtwacht_i18n::n_("Scherpgesteld (Bahtinov-masker of NINA-autofocus)"),
            nachtwacht_i18n::n_("PHD2 gekalibreerd en guiding loopt (RMS < 1\")"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Sequence"),
        &[
            nachtwacht_i18n::n_("Doel ingevuld in NINA (via het tabblad Doelen)"),
            nachtwacht_i18n::n_("ISO en belichting goed, dithering aan"),
            nachtwacht_i18n::n_("Meridian flip aan in NINA"),
            nachtwacht_i18n::n_("Einde: montering parkeren + run_pipeline.bat"),
            nachtwacht_i18n::n_("Proefopname bekeken (histogram niet tegen links)"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Afbouw / ochtend"),
        &[
            nachtwacht_i18n::n_("Flats gemaakt met dezelfde focus en camerastand"),
            nachtwacht_i18n::n_("Darks bij dezelfde temperatuur (eventueel overdag in de koelkast niet nodig: bibliotheek)"),
            nachtwacht_i18n::n_("Telescoop afgedekt binnen laten opwarmen (voorkomt condens)"),
            nachtwacht_i18n::n_("Resultaat in de mail gecontroleerd"),
        ],
    ),
];

/// De lijst voor de eigen besturing (zonder NINA).
pub const OWN_ITEMS: [(&str, &[&str]); 5] = [
    (
        nachtwacht_i18n::n_("Overdag"),
        &[
            nachtwacht_i18n::n_("Accu's van de 6D geladen (of dummy-accu op netstroom)"),
            nachtwacht_i18n::n_("Laptop geladen, Nightgazer en PHD2 bijgewerkt"),
            nachtwacht_i18n::n_("Genoeg vrije schijfruimte (> 30 GB)"),
            nachtwacht_i18n::n_("Weer en doel gekozen in de app"),
            nachtwacht_i18n::n_("Nachtplan gemaakt op Sequentie (en proefgedraaid)"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Opbouw"),
        &[
            nachtwacht_i18n::n_("Statief op de vaste punten, waterpas"),
            nachtwacht_i18n::n_("Montering op en contragewicht erop"),
            nachtwacht_i18n::n_("Telescoop erop en in balans (RA en Dec)"),
            nachtwacht_i18n::n_("Telescoop buiten laten uitkoelen (minstens 1 uur)"),
            nachtwacht_i18n::n_("Dauwband om de corrector, aangesloten"),
            nachtwacht_i18n::n_("Kabels vastgezet, ruimte voor de meridian flip"),
            nachtwacht_i18n::n_("Camera: RAW, handmatig, beeldstabilisatie en lange-sluitertijd-ruisonderdrukking UIT"),
            nachtwacht_i18n::n_("Apparatuur: montering, camera en PHD2 verbonden, montering ontparkeerd"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Uitlijnen"),
        &[
            nachtwacht_i18n::n_("Pooluitlijning grof (poolzoeker) en fijn (tabblad Pooluitlijning, < 1′)"),
            nachtwacht_i18n::n_("Collimatie gecontroleerd met een onscherpe ster"),
            nachtwacht_i18n::n_("Scherpgesteld (tabblad Scherpstellen of Bahtinov-masker)"),
            nachtwacht_i18n::n_("Kadreren: doel gecentreerd met plate solving"),
            nachtwacht_i18n::n_("PHD2 gekalibreerd en guiding loopt (RMS < 1\")"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Sequentie"),
        &[
            nachtwacht_i18n::n_("Nachtplan geladen, ISO en belichting goed, dithering aan"),
            nachtwacht_i18n::n_("Meridian flip aan in het plan"),
            nachtwacht_i18n::n_("Einde: montering parkeren en automatisch verwerken"),
            nachtwacht_i18n::n_("Proefopname bekeken (histogram niet tegen links)"),
            nachtwacht_i18n::n_("Sequentie gestart; Automatisch staat aan"),
        ],
    ),
    (
        nachtwacht_i18n::n_("Afbouw / ochtend"),
        &[
            nachtwacht_i18n::n_("Flats gemaakt met dezelfde focus en camerastand (Apparatuur → Flats)"),
            nachtwacht_i18n::n_("Darks bij dezelfde temperatuur (eventueel overdag in de koelkast niet nodig: bibliotheek)"),
            nachtwacht_i18n::n_("Telescoop afgedekt binnen laten opwarmen (voorkomt condens)"),
            nachtwacht_i18n::n_("Resultaat in de mail gecontroleerd"),
        ],
    ),
];

/// De lijst voor deze manier van werken.
pub fn items(nina: bool) -> &'static [(&'static str, &'static [&'static str])] {
    if nina {
        &ITEMS
    } else {
        &OWN_ITEMS
    }
}

/// Aantal regels van de NINA-lijst.
pub fn total() -> usize {
    total_for(true)
}

/// Aantal regels van de lijst voor deze manier van werken.
pub fn total_for(nina: bool) -> usize {
    items(nina).iter().map(|g| g.1.len()).sum()
}

/// Sleutel van de nacht: vóór 12 uur 's middags hoort het nog bij de nacht van gisteren.
pub fn night_key(now: DateTime<Local>) -> String {
    let d = if now.hour() >= 12 {
        now
    } else {
        now - Duration::days(1)
    };
    d.format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn key_switches_at_noon() {
        let morning = Local.with_ymd_and_hms(2026, 12, 17, 3, 0, 0).unwrap();
        let evening = Local.with_ymd_and_hms(2026, 12, 17, 21, 0, 0).unwrap();
        assert_eq!(night_key(morning), "2026-12-16");
        assert_eq!(night_key(evening), "2026-12-17");
        assert_eq!(total(), 24);
        assert_eq!(total_for(false), 27);
    }

    #[test]
    fn own_list_does_not_mention_nina() {
        for (g, rows) in items(false) {
            assert!(!g.contains("NINA"));
            for r in *rows {
                assert!(!r.contains("NINA") && !r.contains("TPPA"), "{r}");
            }
        }
        assert!(items(true)
            .iter()
            .any(|(_, rows)| rows.iter().any(|r| r.contains("NINA"))));
    }
}
