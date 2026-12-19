//! Sterrencatalogi voor de solver: de trait [`StarCatalog`] en twee eenvoudige bronnen. Het
//! echte catalogusbestand staat in [`crate::catfile`].

use crate::wcs::{dot, unit};
use crate::SolveError;

/// Juliaans jaar van de standaardepoche J2000.0.
pub const J2000_YEAR: f64 = 2000.0;

/// Een ster uit een catalogus: positie J2000 (ICRS) in graden, op de gevraagde epoche, en
/// de visuele magnitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CatalogStar {
    pub ra_deg: f64,
    pub dec_deg: f64,
    pub mag: f32,
}

/// Een bron van sterposities. Moet vanuit meerdere threads tegelijk te gebruiken zijn.
pub trait StarCatalog: Send + Sync {
    /// Alle sterren tot magnitude `mag_limit` binnen `radius_deg` van (`ra_deg`, `dec_deg`),
    /// met de eigenbeweging toegepast tot het Juliaanse jaar `epoch_year` (als de bron die
    /// heeft), gesorteerd van helder naar zwak.
    fn stars_in_cone_at(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
        epoch_year: f64,
    ) -> Result<Vec<CatalogStar>, SolveError>;

    /// Als [`StarCatalog::stars_in_cone_at`] op epoche J2000.0.
    fn stars_in_cone(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
    ) -> Result<Vec<CatalogStar>, SolveError> {
        self.stars_in_cone_at(ra_deg, dec_deg, radius_deg, mag_limit, J2000_YEAR)
    }

    /// Zwakste magnitude in de catalogus (hoe diep hij gaat).
    fn faintest_mag(&self) -> f64;

    /// Korte naam voor meldingen.
    fn name(&self) -> String;
}

/// De synthetische hemel van de simulator ([`nachtwacht_devices::sim::stars_in_cone`]): zo
/// lossen tests en de simulator beelden op zonder catalogusbestand. Geen eigenbeweging.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimCatalog;

impl StarCatalog for SimCatalog {
    fn stars_in_cone_at(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
        _epoch_year: f64,
    ) -> Result<Vec<CatalogStar>, SolveError> {
        Ok(
            nachtwacht_devices::sim::stars_in_cone(ra_deg, dec_deg, radius_deg)
                .into_iter()
                .filter(|s| s.mag <= mag_limit)
                .map(|s| CatalogStar {
                    ra_deg: s.ra_deg,
                    dec_deg: s.dec_deg,
                    mag: s.mag as f32,
                })
                .collect(),
        )
    }

    fn faintest_mag(&self) -> f64 {
        nachtwacht_devices::sim::FAINTEST_MAG
    }

    fn name(&self) -> String {
        "simulator".into()
    }
}

/// Een lijst sterren in het geheugen (zonder eigenbeweging); zoekt door de hele lijst, dus
/// alleen voor kleine lijsten en tests.
#[derive(Debug, Clone, Default)]
pub struct MemoryCatalog {
    stars: Vec<CatalogStar>,
}

impl MemoryCatalog {
    pub fn new(mut stars: Vec<CatalogStar>) -> Self {
        stars.sort_by(|a, b| a.mag.total_cmp(&b.mag));
        Self { stars }
    }

    pub fn len(&self) -> usize {
        self.stars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stars.is_empty()
    }
}

impl StarCatalog for MemoryCatalog {
    fn stars_in_cone_at(
        &self,
        ra_deg: f64,
        dec_deg: f64,
        radius_deg: f64,
        mag_limit: f64,
        _epoch_year: f64,
    ) -> Result<Vec<CatalogStar>, SolveError> {
        let c = unit(ra_deg, dec_deg);
        let cr = radius_deg.clamp(0.0, 180.0).to_radians().cos();
        Ok(self
            .stars
            .iter()
            .filter(|s| (s.mag as f64) <= mag_limit && dot(unit(s.ra_deg, s.dec_deg), c) >= cr)
            .copied()
            .collect())
    }

    fn faintest_mag(&self) -> f64 {
        self.stars.last().map_or(0.0, |s| s.mag as f64)
    }

    fn name(&self) -> String {
        "geheugen".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_and_memory_catalogs_agree() {
        let sim = SimCatalog.stars_in_cone(150.0, 30.0, 3.0, 12.0).unwrap();
        assert!(sim.len() > 200, "{}", sim.len());
        assert!(sim.windows(2).all(|w| w[0].mag <= w[1].mag));
        assert!(sim.iter().all(|s| s.mag <= 12.0));
        let mem = MemoryCatalog::new(sim.clone());
        let small = mem.stars_in_cone(150.0, 30.0, 1.0, 10.0).unwrap();
        let direct: Vec<_> = SimCatalog.stars_in_cone(150.0, 30.0, 1.0, 10.0).unwrap();
        assert_eq!(small, direct);
        assert!(mem.faintest_mag() <= 12.0);
    }
}
