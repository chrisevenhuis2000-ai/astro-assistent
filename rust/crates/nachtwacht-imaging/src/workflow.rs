//! Werkstroom: een reeks bewerkingsstappen met hun instellingen, zoals het tabblad
//! *Bewerken* die opbouwt. Bewaarbaar als JSON, zodat dezelfde stappen later op het volle
//! beeld of door de pipeline (`nachtwacht-cli werkstroom`) gedraaid kunnen worden.

use crate::image::Image;
use crate::{background, color, finish, hdr, lines, mmt, narrowband, stretch};
use serde::{Deserialize, Serialize};

/// Soort stretch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "soort", rename_all = "kebab-case")]
pub enum StretchKind {
    /// Automatische schermstretch per kanaal (achtergrond neutraal).
    Auto { achtergrond: f32 },
    /// Masked stretch: sterren blijven klein.
    Masked { iteraties: usize, mediaan: f32 },
    /// Masked stretch + kleine/grote schalen + CLAHE + deringing.
    Hdr {
        iteraties: usize,
        mediaan: f32,
        clahe: f32,
        deringing: f32,
    },
}

/// Eén stap met zijn instellingen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "stap", rename_all = "kebab-case")]
pub enum Step {
    /// Rijbanding van de 6D (Peris' lijncorrectie over het hele beeld, rijen).
    Banding {
        lagen: u32,
    },
    /// Achtergrond- en gradiëntmodel aftrekken.
    Achtergrond {
        graad: usize,
        raster: usize,
        tolerantie: f32,
    },
    /// Achtergrond neutraal, witbalans en groen weg.
    Kleurbalans {
        neutraal: bool,
        rood: f32,
        blauw: f32,
        groen_weg: f32,
    },
    /// MMT-ruisreductie.
    Ruis {
        drempels: Vec<f32>,
        sterkte: f32,
        kleurruis: bool,
    },
    /// MMT-verscherpen.
    Verscherpen {
        versterking: Vec<f32>,
    },
    Stretch(StretchKind),
    /// CLAHE op de helderheid (na de stretch).
    LokaalContrast {
        straal: usize,
        limiet: f32,
        hoeveelheid: f32,
    },
    /// Kleurverzadiging in Lab (na de stretch); de donkere achtergrond doet niet mee.
    Verzadiging {
        factor: f32,
    },
    /// Curve op alle kanalen of één kanaal (na de stretch).
    Curven {
        /// "rgb", "r", "g" of "b"
        kanaal: String,
        punten: Vec<[f32; 2]>,
    },
    /// Sterren kleiner maken (na de stretch).
    SterrenKleiner {
        hoeveelheid: f32,
        iteraties: usize,
    },
    /// Randen wegsnijden, als deel van breedte en hoogte.
    Bijsnijden {
        links: f32,
        boven: f32,
        rechts: f32,
        onder: f32,
    },
}

/// Welke soort stap (voor menu's en presets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Banding,
    Achtergrond,
    Kleurbalans,
    Ruis,
    Verscherpen,
    Stretch,
    LokaalContrast,
    Verzadiging,
    Curven,
    SterrenKleiner,
    Bijsnijden,
}

impl Kind {
    pub const ALL: [Kind; 11] = [
        Kind::Banding,
        Kind::Achtergrond,
        Kind::Kleurbalans,
        Kind::Ruis,
        Kind::Verscherpen,
        Kind::Stretch,
        Kind::LokaalContrast,
        Kind::Verzadiging,
        Kind::Curven,
        Kind::SterrenKleiner,
        Kind::Bijsnijden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Banding => "Rijbanding",
            Kind::Achtergrond => "Achtergrond",
            Kind::Kleurbalans => "Kleurbalans",
            Kind::Ruis => "Ruis",
            Kind::Verscherpen => "Verscherpen",
            Kind::Stretch => "Stretch",
            Kind::LokaalContrast => "Lokaal contrast",
            Kind::Verzadiging => "Verzadiging",
            Kind::Curven => "Curven",
            Kind::SterrenKleiner => "Sterren kleiner",
            Kind::Bijsnijden => "Bijsnijden",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Kind::Banding => "banding",
            Kind::Achtergrond => "achtergrond",
            Kind::Kleurbalans => "kleurbalans",
            Kind::Ruis => "ruis",
            Kind::Verscherpen => "verscherpen",
            Kind::Stretch => "stretch",
            Kind::LokaalContrast => "lokaal-contrast",
            Kind::Verzadiging => "verzadiging",
            Kind::Curven => "curven",
            Kind::SterrenKleiner => "sterren-kleiner",
            Kind::Bijsnijden => "bijsnijden",
        }
    }

    /// Hoort deze stap op lineaire data (vóór de stretch)?
    pub fn wants_linear(self) -> Option<bool> {
        match self {
            Kind::Banding | Kind::Achtergrond | Kind::Kleurbalans | Kind::Stretch => Some(true),
            Kind::LokaalContrast | Kind::Verzadiging | Kind::Curven | Kind::SterrenKleiner => {
                Some(false)
            }
            Kind::Ruis | Kind::Verscherpen | Kind::Bijsnijden => None,
        }
    }

    pub fn default_step(self) -> Step {
        self.presets()[0].1.clone()
    }

    /// Ingebouwde presets; de eerste is de standaard.
    pub fn presets(self) -> Vec<(&'static str, Step)> {
        match self {
            Kind::Banding => vec![("Standaard", Step::Banding { lagen: 9 })],
            Kind::Achtergrond => vec![
                (
                    "Standaard",
                    Step::Achtergrond {
                        graad: 2,
                        raster: 24,
                        tolerantie: 1.0,
                    },
                ),
                (
                    "Alleen helling",
                    Step::Achtergrond {
                        graad: 1,
                        raster: 24,
                        tolerantie: 1.0,
                    },
                ),
                (
                    "Sterke gradiënt (stad)",
                    Step::Achtergrond {
                        graad: 4,
                        raster: 32,
                        tolerantie: 0.7,
                    },
                ),
            ],
            Kind::Kleurbalans => vec![(
                "Standaard",
                Step::Kleurbalans {
                    neutraal: true,
                    rood: 1.0,
                    blauw: 1.0,
                    groen_weg: 0.8,
                },
            )],
            Kind::Ruis => vec![
                (
                    "Standaard",
                    Step::Ruis {
                        drempels: vec![3.0, 2.5, 2.0, 1.5, 1.0],
                        sterkte: 0.95,
                        kleurruis: true,
                    },
                ),
                (
                    "Licht",
                    Step::Ruis {
                        drempels: vec![2.0, 1.5, 1.0, 0.5],
                        sterkte: 0.7,
                        kleurruis: true,
                    },
                ),
                (
                    "Sterk",
                    Step::Ruis {
                        drempels: vec![4.0, 3.5, 3.0, 2.0, 1.5],
                        sterkte: 1.0,
                        kleurruis: true,
                    },
                ),
            ],
            Kind::Verscherpen => vec![
                (
                    "Standaard",
                    Step::Verscherpen {
                        versterking: vec![0.0, 0.3, 0.2, 0.0],
                    },
                ),
                (
                    "Fijn detail",
                    Step::Verscherpen {
                        versterking: vec![0.2, 0.3, 0.0, 0.0],
                    },
                ),
                (
                    "Nevelstructuur",
                    Step::Verscherpen {
                        versterking: vec![0.0, 0.0, 0.3, 0.3],
                    },
                ),
            ],
            Kind::Stretch => vec![
                (
                    "Automatisch",
                    Step::Stretch(StretchKind::Auto { achtergrond: 0.2 }),
                ),
                (
                    "Masked stretch",
                    Step::Stretch(StretchKind::Masked {
                        iteraties: 40,
                        mediaan: 0.2,
                    }),
                ),
                (
                    "HDR",
                    Step::Stretch(StretchKind::Hdr {
                        iteraties: 40,
                        mediaan: 0.2,
                        clahe: 1.7,
                        deringing: 0.15,
                    }),
                ),
            ],
            Kind::LokaalContrast => vec![(
                "Standaard",
                Step::LokaalContrast {
                    straal: 64,
                    limiet: 1.7,
                    hoeveelheid: 0.5,
                },
            )],
            Kind::Verzadiging => vec![
                ("Standaard", Step::Verzadiging { factor: 1.4 }),
                ("Licht", Step::Verzadiging { factor: 1.2 }),
            ],
            Kind::Curven => vec![
                (
                    "Meer contrast",
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [0.25, 0.2], [0.75, 0.82], [1.0, 1.0]],
                    },
                ),
                (
                    "Recht",
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [1.0, 1.0]],
                    },
                ),
                (
                    "Achtergrond donkerder",
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [0.15, 0.1], [1.0, 1.0]],
                    },
                ),
            ],
            Kind::SterrenKleiner => vec![
                (
                    "Standaard",
                    Step::SterrenKleiner {
                        hoeveelheid: 0.6,
                        iteraties: 1,
                    },
                ),
                (
                    "Sterk",
                    Step::SterrenKleiner {
                        hoeveelheid: 0.9,
                        iteraties: 2,
                    },
                ),
            ],
            Kind::Bijsnijden => vec![(
                "Randen 3%",
                Step::Bijsnijden {
                    links: 0.03,
                    boven: 0.03,
                    rechts: 0.03,
                    onder: 0.03,
                },
            )],
        }
    }
}

impl Step {
    pub fn kind(&self) -> Kind {
        match self {
            Step::Banding { .. } => Kind::Banding,
            Step::Achtergrond { .. } => Kind::Achtergrond,
            Step::Kleurbalans { .. } => Kind::Kleurbalans,
            Step::Ruis { .. } => Kind::Ruis,
            Step::Verscherpen { .. } => Kind::Verscherpen,
            Step::Stretch(_) => Kind::Stretch,
            Step::LokaalContrast { .. } => Kind::LokaalContrast,
            Step::Verzadiging { .. } => Kind::Verzadiging,
            Step::Curven { .. } => Kind::Curven,
            Step::SterrenKleiner { .. } => Kind::SterrenKleiner,
            Step::Bijsnijden { .. } => Kind::Bijsnijden,
        }
    }

    /// Korte omschrijving voor de historie.
    pub fn summary(&self) -> String {
        let list = |v: &[f32]| {
            v.iter()
                .map(|x| format!("{x}"))
                .collect::<Vec<_>>()
                .join("/")
        };
        match self {
            Step::Banding { lagen } => format!("Rijbanding, {lagen} lagen"),
            Step::Achtergrond { graad, .. } => format!("Achtergrond, graad {graad}"),
            Step::Kleurbalans {
                rood,
                blauw,
                groen_weg,
                ..
            } => format!("Kleurbalans R×{rood:.2} B×{blauw:.2} G−{groen_weg:.1}"),
            Step::Ruis {
                drempels, sterkte, ..
            } => format!("Ruis {} σ, {:.0} %", list(drempels), sterkte * 100.0),
            Step::Verscherpen { versterking } => format!("Verscherpen {}", list(versterking)),
            Step::Stretch(StretchKind::Auto { achtergrond }) => {
                format!("Stretch automatisch ({achtergrond:.2})")
            }
            Step::Stretch(StretchKind::Masked { iteraties, mediaan }) => {
                format!("Masked stretch {iteraties}× ({mediaan:.2})")
            }
            Step::Stretch(StretchKind::Hdr { mediaan, .. }) => {
                format!("HDR-stretch ({mediaan:.2})")
            }
            Step::LokaalContrast {
                limiet,
                hoeveelheid,
                ..
            } => {
                format!("Lokaal contrast {limiet:.1}, {:.0} %", hoeveelheid * 100.0)
            }
            Step::Verzadiging { factor } => format!("Verzadiging ×{factor:.2}"),
            Step::Curven { kanaal, punten } => {
                format!("Curven {}, {} punten", kanaal.to_uppercase(), punten.len())
            }
            Step::SterrenKleiner {
                hoeveelheid,
                iteraties,
            } => format!("Sterren kleiner {:.0} %, {iteraties}×", hoeveelheid * 100.0),
            Step::Bijsnijden {
                links,
                boven,
                rechts,
                onder,
            } => format!(
                "Bijsnijden {:.0}/{:.0}/{:.0}/{:.0} %",
                links * 100.0,
                boven * 100.0,
                rechts * 100.0,
                onder * 100.0
            ),
        }
    }

    /// Is het beeld na deze stap nog lineair, gegeven dat het ervoor `linear` was?
    pub fn linear_after(&self, linear: bool) -> bool {
        linear && !matches!(self, Step::Stretch(_))
    }

    /// Voer de stap uit. `scale` = pixels van het volle beeld per pixel van dit beeld
    /// (bij een verkleind voorbeeld > 1); schaalgevoelige stappen passen zich aan.
    pub fn apply(&self, img: &Image, scale: f32) -> Result<Image, String> {
        let mut out = img.clone();
        // een laag minder per factor 2 verkleining, minimaal 1
        let drop = scale.max(1.0).log2().floor() as usize;
        let fewer = |n: usize| -> usize { n.saturating_sub(drop).max(1) };
        match self {
            Step::Banding { lagen } => {
                let o = lines::Options {
                    axis: lines::Axis::Rows,
                    layers: lagen.saturating_sub(drop as u32).max(3),
                    ..Default::default()
                };
                lines::correct(&mut out, &o, &[], true);
            }
            Step::Achtergrond {
                graad,
                raster,
                tolerantie,
            } => {
                background::subtract_background(
                    &mut out,
                    &background::BackgroundOptions {
                        degree: (*graad).clamp(1, 4),
                        grid: (*raster).clamp(4, 64),
                        tolerance: *tolerantie,
                    },
                );
            }
            Step::Kleurbalans {
                neutraal,
                rood,
                blauw,
                groen_weg,
            } => {
                if *neutraal {
                    color::neutralize_background(&mut out);
                }
                color::white_balance(&mut out, [*rood, 1.0, *blauw]);
                color::remove_green(&mut out, *groen_weg);
            }
            Step::Ruis {
                drempels,
                sterkte,
                kleurruis,
            } => {
                let n = fewer(drempels.len());
                let lum: Vec<mmt::Layer> = drempels[..n]
                    .iter()
                    .map(|t| mmt::Layer {
                        threshold: *t,
                        amount: *sterkte,
                        bias: 0.0,
                    })
                    .collect();
                let chroma = if *kleurruis {
                    let mut c = mmt::default_chrominance();
                    c.truncate(fewer(c.len()));
                    c
                } else {
                    vec![]
                };
                out = mmt::denoise(img, &lum, &chroma, true);
            }
            Step::Verscherpen { versterking } => {
                // fijnste lagen vallen weg in een verkleind voorbeeld
                let drop = versterking.len() - fewer(versterking.len());
                out = mmt::sharpen(img, &versterking[drop..]);
            }
            Step::Stretch(k) => match k {
                StretchKind::Auto { achtergrond } => {
                    stretch::auto_stretch(&mut out, false, *achtergrond);
                }
                StretchKind::Masked { iteraties, mediaan } => {
                    let norm = hdr::normalize_linear(img);
                    out = hdr::masked_stretch(
                        &norm,
                        &hdr::MaskedStretchOptions {
                            iterations: *iteraties,
                            target: *mediaan,
                        },
                    )
                    .0;
                }
                StretchKind::Hdr {
                    iteraties,
                    mediaan,
                    clahe,
                    deringing,
                } => {
                    let o = hdr::HdrOptions {
                        stretch: hdr::MaskedStretchOptions {
                            iterations: *iteraties,
                            target: *mediaan,
                        },
                        layers: fewer(5),
                        clahe: (*clahe > 1.0).then(|| hdr::ClaheOptions {
                            clip: *clahe,
                            radius: ((64.0 / scale) as usize).max(8),
                            ..Default::default()
                        }),
                        dering: *deringing,
                        ..Default::default()
                    };
                    out = hdr::hdr(img, &o).image;
                }
            },
            Step::LokaalContrast {
                straal,
                limiet,
                hoeveelheid,
            } => {
                out = hdr::local_contrast(
                    img,
                    &hdr::ClaheOptions {
                        radius: ((*straal as f32 / scale) as usize).max(8),
                        clip: *limiet,
                        amount: *hoeveelheid,
                    },
                    None,
                );
            }
            Step::Verzadiging { factor } => {
                if img.channels == 3 {
                    let n = img.plane_len();
                    for i in 0..n {
                        let rgb = [img.data[i], img.data[n + i], img.data[2 * n + i]];
                        let mut lab = narrowband::rgb_to_lab(rgb);
                        // donkere achtergrond (ruis) niet opkleuren
                        let w = ((lab[0] - 15.0) / 25.0).clamp(0.0, 1.0);
                        let f = 1.0 + (factor - 1.0) * w;
                        lab[1] *= f;
                        lab[2] *= f;
                        let back = narrowband::lab_to_rgb(lab);
                        for (c, v) in back.iter().enumerate() {
                            out.data[c * n + i] = v.clamp(0.0, 1.0);
                        }
                    }
                }
            }
            Step::Curven { kanaal, punten } => {
                let ch = match kanaal.as_str() {
                    "r" => Some(0),
                    "g" => Some(1),
                    "b" => Some(2),
                    _ => None,
                }
                .filter(|c| *c < img.channels);
                finish::apply_curve(&mut out, punten, ch);
            }
            Step::SterrenKleiner {
                hoeveelheid,
                iteraties,
            } => {
                // in een verkleind voorbeeld is één pixel al groter: minder hard
                let it = ((*iteraties as f32) / scale).round().max(1.0) as usize;
                let amt = hoeveelheid * (*iteraties as f32 / scale).min(1.0);
                out = finish::reduce_stars(img, amt, it);
            }
            Step::Bijsnijden {
                links,
                boven,
                rechts,
                onder,
            } => {
                out = finish::crop(img, [*links, *boven, *rechts, *onder]);
            }
        }
        if out.data.iter().any(|v| !v.is_finite()) {
            return Err(format!("{}: ongeldige uitkomst", self.kind().label()));
        }
        Ok(out)
    }
}

/// Een bewaarde werkstroom.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub versie: u32,
    pub stappen: Vec<Step>,
}

impl Workflow {
    pub fn new(stappen: Vec<Step>) -> Self {
        Self { versie: 1, stappen }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| format!("werkstroom: {e}"))
    }

    /// Alle stappen op het volle beeld; `progress(i, n, stap)` voor elke stap.
    pub fn run(
        &self,
        img: &Image,
        mut progress: impl FnMut(usize, usize, &Step),
    ) -> Result<(Image, bool), String> {
        let mut cur = img.clone();
        let mut linear = true;
        for (i, s) in self.stappen.iter().enumerate() {
            progress(i, self.stappen.len(), s);
            cur = s.apply(&cur, 1.0)?;
            linear = s.linear_after(linear);
        }
        Ok((cur, linear))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stars::{add_gaussian, tests::gauss};

    fn sample() -> Image {
        let n = 128;
        let mut img = Image::new(n, n, 3);
        for c in 0..3 {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                *v = 0.02
                    + 0.001 * c as f32
                    + 0.00002 * (i % n) as f32
                    + 0.0005 * gauss(i, c as u64);
            }
            add_gaussian(p, n, n, 64.0, 64.0, 0.3, 3.0);
            add_gaussian(p, n, n, 30.0, 90.0, 0.05, 3.0);
        }
        img
    }

    #[test]
    fn json_roundtrip_and_all_presets_run() {
        let steps: Vec<Step> = Kind::ALL
            .iter()
            .flat_map(|k| k.presets().into_iter().map(|(_, s)| s))
            .collect();
        let wf = Workflow::new(steps.clone());
        let back = Workflow::from_json(&wf.to_json()).unwrap();
        assert_eq!(back, wf);
        let img = sample();
        for s in &steps {
            let out = s.apply(&img, 2.0).unwrap_or_else(|e| panic!("{e}"));
            if s.kind() != Kind::Bijsnijden {
                assert_eq!(out.data.len(), img.data.len(), "{}", s.summary());
            }
        }
    }

    #[test]
    fn typical_workflow_ends_stretched() {
        let wf = Workflow::new(vec![
            Kind::Achtergrond.default_step(),
            Kind::Kleurbalans.default_step(),
            Kind::Stretch.default_step(),
            Kind::Verzadiging.default_step(),
        ]);
        let (out, linear) = wf.run(&sample(), |_, _, _| {}).unwrap();
        assert!(!linear);
        let med = crate::stats::median(out.plane(1));
        assert!(med > 0.1 && med < 0.4, "{med}");
    }

    #[test]
    fn json_is_readable() {
        let j = Workflow::new(vec![Kind::Stretch.default_step()]).to_json();
        assert!(j.contains("\"stap\": \"stretch\""), "{j}");
        assert!(j.contains("\"soort\": \"auto\""), "{j}");
    }
}
