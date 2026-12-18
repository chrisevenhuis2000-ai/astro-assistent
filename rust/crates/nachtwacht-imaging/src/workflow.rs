//! Werkstroom: een reeks bewerkingsstappen met hun instellingen, zoals het tabblad
//! *Bewerken* die opbouwt. Bewaarbaar als JSON, zodat dezelfde stappen later op het volle
//! beeld of door de pipeline (`nachtwacht-cli werkstroom`) gedraaid kunnen worden.

use crate::image::Image;
use crate::mask::Mask;
use crate::{background, color, finish, hdr, lines, mmt, narrowband, stretch};
use nachtwacht_i18n::tr;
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
    /// Histogramtransformatie per kanaal (R, G, B): zwartpunt, middentonen (MTF) en witpunt.
    /// Met middentonen 0.5 alleen knippen; "STF overnemen" vult hem met de schermstretch.
    Histogram {
        zwart: [f32; 3],
        midden: [f32; 3],
        wit: [f32; 3],
    },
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
    Histogram,
    LokaalContrast,
    Verzadiging,
    Curven,
    SterrenKleiner,
    Bijsnijden,
}

impl Kind {
    pub const ALL: [Kind; 12] = [
        Kind::Banding,
        Kind::Achtergrond,
        Kind::Kleurbalans,
        Kind::Ruis,
        Kind::Verscherpen,
        Kind::Stretch,
        Kind::Histogram,
        Kind::LokaalContrast,
        Kind::Verzadiging,
        Kind::Curven,
        Kind::SterrenKleiner,
        Kind::Bijsnijden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Banding => tr!("Rijbanding"),
            Kind::Achtergrond => tr!("Achtergrond"),
            Kind::Kleurbalans => tr!("Kleurbalans"),
            Kind::Ruis => tr!("Ruis"),
            Kind::Verscherpen => tr!("Verscherpen"),
            Kind::Stretch => tr!("Stretch"),
            Kind::Histogram => tr!("Histogram"),
            Kind::LokaalContrast => tr!("Lokaal contrast"),
            Kind::Verzadiging => tr!("Verzadiging"),
            Kind::Curven => tr!("Curven"),
            Kind::SterrenKleiner => tr!("Sterren kleiner"),
            Kind::Bijsnijden => tr!("Bijsnijden"),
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
            Kind::Histogram => "histogram",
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
            Kind::Ruis | Kind::Verscherpen | Kind::Bijsnijden | Kind::Histogram => None,
        }
    }

    pub fn default_step(self) -> Step {
        self.presets()[0].1.clone()
    }

    /// Ingebouwde presets; de eerste is de standaard.
    pub fn presets(self) -> Vec<(&'static str, Step)> {
        match self {
            Kind::Banding => vec![(tr!("Standaard"), Step::Banding { lagen: 9 })],
            Kind::Achtergrond => vec![
                (
                    tr!("Standaard"),
                    Step::Achtergrond {
                        graad: 2,
                        raster: 24,
                        tolerantie: 1.0,
                    },
                ),
                (
                    tr!("Alleen helling"),
                    Step::Achtergrond {
                        graad: 1,
                        raster: 24,
                        tolerantie: 1.0,
                    },
                ),
                (
                    tr!("Sterke gradiënt (stad)"),
                    Step::Achtergrond {
                        graad: 4,
                        raster: 32,
                        tolerantie: 0.7,
                    },
                ),
            ],
            Kind::Kleurbalans => vec![(
                tr!("Standaard"),
                Step::Kleurbalans {
                    neutraal: true,
                    rood: 1.0,
                    blauw: 1.0,
                    groen_weg: 0.8,
                },
            )],
            Kind::Ruis => vec![
                (
                    tr!("Standaard"),
                    Step::Ruis {
                        drempels: vec![3.0, 2.5, 2.0, 1.5, 1.0],
                        sterkte: 0.95,
                        kleurruis: true,
                    },
                ),
                (
                    tr!("Licht"),
                    Step::Ruis {
                        drempels: vec![2.0, 1.5, 1.0, 0.5],
                        sterkte: 0.7,
                        kleurruis: true,
                    },
                ),
                (
                    tr!("Sterk"),
                    Step::Ruis {
                        drempels: vec![4.0, 3.5, 3.0, 2.0, 1.5],
                        sterkte: 1.0,
                        kleurruis: true,
                    },
                ),
            ],
            Kind::Verscherpen => vec![
                (
                    tr!("Standaard"),
                    Step::Verscherpen {
                        versterking: vec![0.0, 0.3, 0.2, 0.0],
                    },
                ),
                (
                    tr!("Fijn detail"),
                    Step::Verscherpen {
                        versterking: vec![0.2, 0.3, 0.0, 0.0],
                    },
                ),
                (
                    tr!("Nevelstructuur"),
                    Step::Verscherpen {
                        versterking: vec![0.0, 0.0, 0.3, 0.3],
                    },
                ),
            ],
            Kind::Stretch => vec![
                (
                    tr!("Automatisch"),
                    Step::Stretch(StretchKind::Auto { achtergrond: 0.2 }),
                ),
                (
                    tr!("Masked stretch"),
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
            Kind::Histogram => vec![
                (
                    tr!("Neutraal"),
                    Step::Histogram {
                        zwart: [0.0; 3],
                        midden: [0.5; 3],
                        wit: [1.0; 3],
                    },
                ),
                (
                    tr!("Zwartpunt iets omhoog"),
                    Step::Histogram {
                        zwart: [0.03; 3],
                        midden: [0.5; 3],
                        wit: [1.0; 3],
                    },
                ),
            ],
            Kind::LokaalContrast => vec![(
                tr!("Standaard"),
                Step::LokaalContrast {
                    straal: 64,
                    limiet: 1.7,
                    hoeveelheid: 0.5,
                },
            )],
            Kind::Verzadiging => vec![
                (tr!("Standaard"), Step::Verzadiging { factor: 1.4 }),
                (tr!("Licht"), Step::Verzadiging { factor: 1.2 }),
            ],
            Kind::Curven => vec![
                (
                    tr!("Meer contrast"),
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [0.25, 0.2], [0.75, 0.82], [1.0, 1.0]],
                    },
                ),
                (
                    tr!("Recht"),
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [1.0, 1.0]],
                    },
                ),
                (
                    tr!("Achtergrond donkerder"),
                    Step::Curven {
                        kanaal: "rgb".into(),
                        punten: vec![[0.0, 0.0], [0.15, 0.1], [1.0, 1.0]],
                    },
                ),
            ],
            Kind::SterrenKleiner => vec![
                (
                    tr!("Standaard"),
                    Step::SterrenKleiner {
                        hoeveelheid: 0.6,
                        iteraties: 1,
                    },
                ),
                (
                    tr!("Sterk"),
                    Step::SterrenKleiner {
                        hoeveelheid: 0.9,
                        iteraties: 2,
                    },
                ),
            ],
            Kind::Bijsnijden => vec![(
                tr!("Randen 3%"),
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
            Step::Histogram { .. } => Kind::Histogram,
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
            Step::Banding { lagen } => tr!("Rijbanding, {lagen} lagen", lagen = lagen),
            Step::Achtergrond { graad, .. } => tr!("Achtergrond, graad {graad}", graad = graad),
            Step::Kleurbalans {
                rood,
                blauw,
                groen_weg,
                ..
            } => tr!(
                "Kleurbalans R×{rood} B×{blauw} G−{groen_weg}",
                rood = format!("{:.2}", rood),
                blauw = format!("{:.2}", blauw),
                groen_weg = format!("{:.1}", groen_weg)
            ),
            Step::Ruis {
                drempels, sterkte, ..
            } => tr!(
                "Ruis {a} σ, {a2} %",
                a = list(drempels),
                a2 = format!("{:.0}", sterkte * 100.0)
            ),
            Step::Verscherpen { versterking } => tr!("Verscherpen {a}", a = list(versterking)),
            Step::Stretch(StretchKind::Auto { achtergrond }) => {
                tr!(
                    "Stretch automatisch ({achtergrond})",
                    achtergrond = format!("{:.2}", achtergrond)
                )
            }
            Step::Stretch(StretchKind::Masked { iteraties, mediaan }) => {
                tr!(
                    "Masked stretch {iteraties}× ({mediaan})",
                    iteraties = iteraties,
                    mediaan = format!("{:.2}", mediaan)
                )
            }
            Step::Stretch(StretchKind::Hdr { mediaan, .. }) => {
                tr!(
                    "HDR-stretch ({mediaan})",
                    mediaan = format!("{:.2}", mediaan)
                )
            }
            Step::Histogram { zwart, midden, wit } => {
                let same = |v: &[f32; 3]| (v[0] - v[1]).abs() < 1e-4 && (v[1] - v[2]).abs() < 1e-4;
                if same(zwart) && same(midden) && same(wit) {
                    tr!(
                        "Histogram {a} / {a2} / {a3}",
                        a = format!("{:.3}", zwart[0]),
                        a2 = format!("{:.3}", midden[0]),
                        a3 = format!("{:.3}", wit[0])
                    )
                } else {
                    tr!(
                        "Histogram per kanaal, middentonen {a}",
                        a = midden
                            .iter()
                            .map(|m| format!("{m:.3}"))
                            .collect::<Vec<_>>()
                            .join("/")
                    )
                }
            }
            Step::LokaalContrast {
                limiet,
                hoeveelheid,
                ..
            } => {
                tr!(
                    "Lokaal contrast {limiet}, {a} %",
                    limiet = format!("{:.1}", limiet),
                    a = format!("{:.0}", hoeveelheid * 100.0)
                )
            }
            Step::Verzadiging { factor } => {
                tr!("Verzadiging ×{factor}", factor = format!("{:.2}", factor))
            }
            Step::Curven { kanaal, punten } => {
                tr!(
                    "Curven {a}, {a2} punten",
                    a = kanaal.to_uppercase(),
                    a2 = punten.len()
                )
            }
            Step::SterrenKleiner {
                hoeveelheid,
                iteraties,
            } => tr!(
                "Sterren kleiner {a} %, {iteraties}×",
                a = format!("{:.0}", hoeveelheid * 100.0),
                iteraties = iteraties
            ),
            Step::Bijsnijden {
                links,
                boven,
                rechts,
                onder,
            } => tr!(
                "Bijsnijden {a}/{a2}/{a3}/{a4} %",
                a = format!("{:.0}", links * 100.0),
                a2 = format!("{:.0}", boven * 100.0),
                a3 = format!("{:.0}", rechts * 100.0),
                a4 = format!("{:.0}", onder * 100.0)
            ),
        }
    }

    /// Is het beeld na deze stap nog lineair, gegeven dat het ervoor `linear` was?
    pub fn linear_after(&self, linear: bool) -> bool {
        match self {
            Step::Stretch(_) => false,
            // alleen knippen houdt het beeld lineair; andere middentonen rekken het op
            Step::Histogram { midden, .. } => {
                linear && midden.iter().all(|m| (m - 0.5).abs() < 1e-4)
            }
            _ => linear,
        }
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
            Step::Histogram { zwart, midden, wit } => {
                for c in 0..out.channels {
                    let k = c.min(2);
                    let p = stretch::StfParams {
                        shadows: zwart[k].clamp(0.0, 1.0),
                        midtones: midden[k].clamp(1e-4, 1.0 - 1e-4),
                        highlights: wit[k].clamp(zwart[k] + 1e-4, 1.0),
                    };
                    stretch::apply_stf(out.plane_mut(c), p);
                }
            }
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
            return Err(tr!("{a}: ongeldige uitkomst", a = self.kind().label()));
        }
        Ok(out)
    }
}

impl Step {
    /// Histogramstap uit schermstretch-parameters (per kanaal), zoals "STF overnemen".
    pub fn histogram_from_stf(params: &[stretch::StfParams]) -> Step {
        let get = |c: usize| params[c.min(params.len().saturating_sub(1))];
        Step::Histogram {
            zwart: [0, 1, 2].map(|c| get(c).shadows),
            midden: [0, 1, 2].map(|c| get(c).midtones),
            wit: [0, 1, 2].map(|c| get(c).highlights),
        }
    }
}

/// Een stap in een werkstroom: de stap zelf plus eventueel een masker. In JSON staat het
/// masker als `"masker": {...}` naast de velden van de stap; oudere werkstromen zonder
/// masker blijven geldig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    #[serde(flatten)]
    pub step: Step,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub masker: Option<Mask>,
}

impl From<Step> for Task {
    fn from(step: Step) -> Self {
        Task { step, masker: None }
    }
}

impl Task {
    pub fn new(step: Step, masker: Option<Mask>) -> Self {
        Task { step, masker }
    }

    /// Voer de stap uit en meng met het masker (afgeleid uit het beeld vóór de stap).
    pub fn apply(&self, img: &Image, linear: bool, scale: f32) -> Result<Image, String> {
        let out = self.step.apply(img, scale)?;
        Ok(match &self.masker {
            Some(m) => {
                let mask = m.build(img, linear, scale);
                crate::mask::blend(img, &out, &mask)
            }
            None => out,
        })
    }

    /// Omschrijving, met het masker erbij.
    pub fn summary(&self) -> String {
        match &self.masker {
            Some(m) => tr!(
                "{a} · masker {a2}",
                a = self.step.summary(),
                a2 = m.summary()
            ),
            None => self.step.summary(),
        }
    }
}

/// Een bewaarde werkstroom.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Workflow {
    pub versie: u32,
    pub stappen: Vec<Task>,
}

impl Workflow {
    pub fn new(stappen: Vec<Task>) -> Self {
        Self { versie: 2, stappen }
    }

    pub fn from_steps(stappen: Vec<Step>) -> Self {
        Self::new(stappen.into_iter().map(Task::from).collect())
    }

    /// De standaardafwerking van de automatische nacht: achtergrond, kleurbalans,
    /// lichte ruisreductie, stretch (HDR-stretch na een HDR-samenvoeging, anders de
    /// automatische), iets meer kleur en de randen eraf.
    pub fn standard(hdr: bool) -> Self {
        let stretch = if hdr {
            Step::Stretch(StretchKind::Hdr {
                iteraties: 40,
                mediaan: 0.2,
                clahe: 1.7,
                deringing: 0.15,
            })
        } else {
            Step::Stretch(StretchKind::Auto { achtergrond: 0.2 })
        };
        Self::from_steps(vec![
            Kind::Achtergrond.default_step(),
            Kind::Kleurbalans.default_step(),
            Step::Ruis {
                drempels: vec![2.0, 1.5, 1.0, 0.5],
                sterkte: 0.7,
                kleurruis: true,
            },
            stretch,
            Step::Verzadiging { factor: 1.25 },
            Step::Bijsnijden {
                links: 0.02,
                boven: 0.02,
                rechts: 0.02,
                onder: 0.02,
            },
        ])
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| tr!("werkstroom: {e}", e = e))
    }

    /// Alle stappen op het volle beeld; `progress(i, n, stap)` voor elke stap.
    pub fn run(
        &self,
        img: &Image,
        progress: impl FnMut(usize, usize, &Task),
    ) -> Result<(Image, bool), String> {
        self.run_with(img, true, 1.0, None, progress)
    }

    /// Als `run`, maar met een begintoestand, schaal en een afbreekvlag die tussen de stappen
    /// gecontroleerd wordt.
    pub fn run_with(
        &self,
        img: &Image,
        mut linear: bool,
        scale: f32,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(usize, usize, &Task),
    ) -> Result<(Image, bool), String> {
        let mut cur = img.clone();
        for (i, s) in self.stappen.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(tr!("Afgebroken").into());
            }
            progress(i, self.stappen.len(), s);
            cur = s.apply(&cur, linear, scale)?;
            linear = s.step.linear_after(linear);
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
        let wf = Workflow::from_steps(steps.clone());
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
        let wf = Workflow::from_steps(vec![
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
        let j = Workflow::from_steps(vec![Kind::Stretch.default_step()]).to_json();
        assert!(j.contains("\"stap\": \"stretch\""), "{j}");
        assert!(j.contains("\"soort\": \"auto\""), "{j}");
    }

    #[test]
    fn old_json_without_mask_still_reads_and_mask_roundtrips() {
        let old = r#"{"versie":1,"stappen":[{"stap":"verzadiging","factor":1.4},{"stap":"stretch","soort":"auto","achtergrond":0.2}]}"#;
        let wf = Workflow::from_json(old).unwrap();
        assert_eq!(wf.stappen.len(), 2);
        assert!(wf.stappen.iter().all(|t| t.masker.is_none()));
        let t = Task::new(
            Kind::Ruis.default_step(),
            Some(crate::mask::MaskType::Helderheid.default_mask()),
        );
        let wf = Workflow::new(vec![t, Kind::Stretch.default_step().into()]);
        let back = Workflow::from_json(&wf.to_json()).unwrap();
        assert_eq!(back, wf);
        assert!(wf.to_json().contains("\"masker\""));
    }

    #[test]
    fn masked_step_leaves_masked_out_pixels_alone() {
        let img = sample();
        let mut m = crate::mask::MaskType::Bereik.default_mask();
        // alleen zeer heldere pixels (de ster) mogen veranderen
        if let crate::mask::MaskKind::Bereik {
            laag,
            zachtheid,
            vervagen,
            ..
        } = &mut m.soort
        {
            *laag = 0.95;
            *zachtheid = 0.01;
            *vervagen = 0.0;
        }
        let t = Task::new(Step::Verzadiging { factor: 1.0 }, None);
        let _ = t;
        let t = Task::new(
            Step::Histogram {
                zwart: [0.0; 3],
                midden: [0.2; 3],
                wit: [1.0; 3],
            },
            Some(m),
        );
        let out = t.apply(&img, true, 1.0).unwrap();
        // een achtergrondpixel blijft gelijk
        assert!((out.data[5] - img.data[5]).abs() < 1e-6);
    }

    #[test]
    fn histogram_from_stf_matches_screen_stretch() {
        let img = sample();
        let params: Vec<_> = (0..3)
            .map(|c| stretch::auto_stf(img.plane(c), -2.8, 0.25))
            .collect();
        let st = Step::histogram_from_stf(&params);
        assert!(!st.linear_after(true));
        let out = st.apply(&img, 1.0).unwrap();
        let mut want = img.plane(1).to_vec();
        stretch::apply_stf(&mut want, params[1]);
        assert!((out.plane(1)[100] - want[100]).abs() < 1e-5);
    }

    #[test]
    fn run_can_be_cancelled() {
        let wf = Workflow::from_steps(vec![Kind::Stretch.default_step()]);
        let c = std::sync::atomic::AtomicBool::new(true);
        assert!(wf
            .run_with(&sample(), true, 1.0, Some(&c), |_, _, _| {})
            .is_err());
    }
}
