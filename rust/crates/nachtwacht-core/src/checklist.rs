//! Checklist voor de avond: opbouw tot afbouw, per nacht afgevinkt (zelfde lijst en opslag als de
//! Python-app: `settings["checklist"][<nacht>][<regel>] = true`).

use chrono::{DateTime, Duration, Local, Timelike};

pub const ITEMS: [(&str, &[&str]); 5] = [
    (
        "Overdag",
        &[
            "Accu's van de 6D geladen (of dummy-accu op netstroom)",
            "Laptop geladen, NINA en PHD2 bijgewerkt",
            "Genoeg vrije schijfruimte (> 30 GB)",
            "Weer en doel gekozen in de app",
        ],
    ),
    (
        "Opbouw",
        &[
            "Statief op de vaste punten, waterpas",
            "Montering op en contragewicht erop",
            "Telescoop erop en in balans (RA en Dec)",
            "Telescoop buiten laten uitkoelen (minstens 1 uur)",
            "Dauwband om de corrector, aangesloten",
            "Kabels vastgezet, ruimte voor de meridian flip",
            "Camera: RAW, handmatig, beeldstabilisatie en lange-sluitertijd-ruisonderdrukking UIT",
        ],
    ),
    (
        "Uitlijnen",
        &[
            "Pooluitlijning grof (poolzoeker) en fijn (TPPA < 2′)",
            "Collimatie gecontroleerd met een onscherpe ster",
            "Scherpgesteld (Bahtinov-masker of NINA-autofocus)",
            "PHD2 gekalibreerd en guiding loopt (RMS < 1\")",
        ],
    ),
    (
        "Sequence",
        &[
            "Doel ingevuld in NINA (via het tabblad Doelen)",
            "ISO en belichting goed, dithering aan",
            "Meridian flip aan in NINA",
            "Einde: montering parkeren + run_pipeline.bat",
            "Proefopname bekeken (histogram niet tegen links)",
        ],
    ),
    (
        "Afbouw / ochtend",
        &[
            "Flats gemaakt met dezelfde focus en camerastand",
            "Darks bij dezelfde temperatuur (eventueel overdag in de koelkast niet nodig: bibliotheek)",
            "Telescoop afgedekt binnen laten opwarmen (voorkomt condens)",
            "Resultaat in de mail gecontroleerd",
        ],
    ),
];

pub fn total() -> usize {
    ITEMS.iter().map(|g| g.1.len()).sum()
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
    }
}
