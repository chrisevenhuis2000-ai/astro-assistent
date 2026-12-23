//! Werkstroom: een reeks bewerkingsstappen met hun instellingen, zoals het tabblad
//! *Bewerken* die opbouwt. Bewaarbaar als JSON, zodat dezelfde stappen later op het volle
//! beeld of door de pipeline (`nightgazer-cli werkstroom`) gedraaid kunnen worden.

use crate::channels::{self, Equalize, LrgbOptions, RgbOptions, Slot, Sources};
use crate::dualband::{self, DualbandOptions};
use crate::image::Image;
use crate::mask::Mask;
use crate::palette::{self, Balance, HueOptions, Palette, PaletteOptions, StarColours};
use crate::{
    background, bgspline, color, deconv, finish, hdr, lines, mmt, narrowband, nlm, par, starless,
    stats, stretch,
};
use nachtwacht_i18n::tr;
use serde::{Deserialize, Serialize};

/// Hoe het gradiëntmodel (steunpunten) wordt toegepast.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GradientMode {
    /// Lichtvervuiling en gradiënten (additief).
    #[default]
    Aftrekken,
    /// Vignettering (vermenigvuldigend).
    Delen,
}

/// Witreferentie van de fotometrische kleurkalibratie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WhiteRef {
    /// De zon (G2V), zie [`crate::pcc::WHITE_SUN`].
    #[default]
    Zon,
    /// Eigen kleurindices `wit_bv` (B−V) en `wit_rv` (r'−V).
    Eigen,
}

/// Hoe "Sterren terug" de sterren terugzet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StarBlend {
    /// Optellen als beeld en sterren lineair zijn, anders screen.
    #[default]
    Automatisch,
    Optellen,
    Screen,
}

/// Wat de uitkomst van een AI-model voorstelt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AiRol {
    /// Het bewerkte beeld (ruis weg, scherper): het vervangt het beeld.
    #[default]
    Beeld,
    /// Het beeld zonder sterren: de sterren gaan apart, voor "Sterren terug".
    Sterloos,
}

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

/// Wat "Combineren" maakt: RGB uit R, G en B, of een smalbandpalet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CombineMode {
    Rgb,
    #[default]
    Sho,
    Hoo,
    Hso,
    Osh,
    /// Eigen formule (`formule`).
    Eigen,
}

impl CombineMode {
    pub const ALL: [CombineMode; 6] = [
        CombineMode::Rgb,
        CombineMode::Sho,
        CombineMode::Hoo,
        CombineMode::Hso,
        CombineMode::Osh,
        CombineMode::Eigen,
    ];

    /// Het palet (`None` = RGB).
    pub fn palette(self) -> Option<Palette> {
        match self {
            CombineMode::Rgb => None,
            CombineMode::Sho => Some(Palette::Sho),
            CombineMode::Hoo => Some(Palette::Hoo),
            CombineMode::Hso => Some(Palette::Hso),
            CombineMode::Osh => Some(Palette::Osh),
            CombineMode::Eigen => Some(Palette::Eigen),
        }
    }

    pub fn label(self) -> &'static str {
        match self.palette() {
            None => "RGB",
            Some(p) => p.label(),
        }
    }
}

/// Wat "Dualband" teruggeeft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DualbandOut {
    /// HOO-palet.
    #[default]
    Hoo,
    /// Eigen formule (de SII-kolom telt niet).
    Eigen,
    /// Alleen Hα (mono).
    Ha,
    /// Alleen OIII (mono).
    Oiii,
}

impl DualbandOut {
    pub fn label(self) -> &'static str {
        match self {
            DualbandOut::Hoo => "HOO",
            DualbandOut::Eigen => tr!("eigen formule"),
            DualbandOut::Ha => tr!("alleen Hα"),
            DualbandOut::Oiii => tr!("alleen OIII"),
        }
    }
}

/// Bestand voor "Combineren"/"LRGB": dit woord betekent het beeld in Bewerken zelf.
pub const CURRENT: &str = "huidig";

/// FITS-sleutel die zegt of een beeld nog lineair is (`T`/`F`). Nightgazer zet hem bij
/// gecombineerde resultaten (LRGB en gestretchte paletten zijn niet lineair); zonder sleutel
/// geldt lineair, zoals bij elke stapel.
pub const LINEAR_KEY: &str = "NGLINEAR";

/// Is het beeld met deze header lineair? (zonder [`LINEAR_KEY`]: ja)
pub fn header_linear(h: &crate::fits::Header) -> bool {
    h.get(LINEAR_KEY)
        .map(|v| !v.trim().trim_matches('\'').eq_ignore_ascii_case("F"))
        .unwrap_or(true)
}

fn default_formula() -> [[f32; 3]; 3] {
    Palette::Sho.matrix().expect("vast")
}

/// Een ander beeld in een PixelMath-formule.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MathSource {
    pub naam: String,
    pub pad: String,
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
    /// Draaien in kwartslagen (met de klok mee) en spiegelen ([`retouch::orient`]).
    Orientatie {
        /// 0, 90, 180 of 270 graden.
        draai: u32,
        #[serde(default)]
        spiegel_h: bool,
        #[serde(default)]
        spiegel_v: bool,
    },
    /// Vlekken wegwerken: klonen van een andere plek of opvullen uit de omgeving
    /// ([`retouch::retouch`]).
    Retoucheren {
        #[serde(default)]
        vlekken: Vec<crate::retouch::Spot>,
        /// Deel van de straal dat geleidelijk overloopt (0..1).
        zacht: f32,
    },
    /// Een formule per pixel, over dit beeld en andere beelden ([`pixelmath`]).
    PixelMath {
        /// Eén formule voor alle kanalen.
        formule: String,
        /// Aparte formules voor rood, groen en blauw (als `apart` aan staat).
        #[serde(default)]
        r: String,
        #[serde(default)]
        g: String,
        #[serde(default)]
        b: String,
        #[serde(default)]
        apart: bool,
        /// Andere beelden: de naam in de formule en het bestand.
        #[serde(default)]
        bronnen: Vec<MathSource>,
        #[serde(default)]
        bereik: crate::pixelmath::Range,
    },
    /// Een eigen AI-model (ONNX-bestand) over het beeld draaien ([`crate::onnx`]).
    AiModel {
        /// Het modelbestand (.onnx).
        #[serde(default)]
        model: String,
        #[serde(default)]
        rol: AiRol,
        /// Zijde van een tegel in pixels (als het model geen vaste grootte heeft).
        tegel: usize,
        /// Overlap tussen de tegels in pixels.
        overlap: usize,
        /// De waarden die het model verwacht.
        #[serde(default)]
        bereik: crate::onnx::Range,
        /// Een lineair beeld tijdelijk stretchen voor het model.
        rekken: bool,
        /// 0..1: hoeveel van de uitkomst gebruikt wordt.
        hoeveelheid: f32,
    },
    /// Gradiënt wegwerken met steunpunten en een thin-plate spline ([`bgspline`]).
    GradientPunten {
        /// Steunpunten (x, y) als deel van breedte en hoogte. Leeg = automatisch.
        #[serde(default)]
        punten: Vec<[f32; 2]>,
        /// Punten automatisch kiezen op het beeld zoals het op dat moment is.
        automatisch: bool,
        /// Punten per rij bij automatisch kiezen.
        per_rij: usize,
        /// Vakken die meer dan zoveel σ boven het model liggen vallen af (nevel, stelsels).
        tolerantie: f32,
        /// Zijde van een meetvak als deel van de beeldbreedte.
        vakgrootte: f32,
        /// 0 = precies door de punten, 1 = bijna een vlak.
        gladheid: f32,
        #[serde(default)]
        modus: GradientMode,
    },
    /// Fotometrische kleurkalibratie: de gemeten kanaalfactoren (meten gebeurt apart, met
    /// de sterrencatalogus); toepassen is alleen vermenigvuldigen, dus werkt het offline.
    Kleurkalibratie {
        /// Factoren voor R, G, B (1, 1, 1 = nog niet gemeten).
        factoren: [f32; 3],
        /// Gebruikte sterren (na uitschieters).
        #[serde(default)]
        sterren: usize,
        /// Gekoppelde sterren (catalogus ↔ beeld) vóór het weggooien van uitschieters.
        #[serde(default)]
        gekoppeld: usize,
        /// Spreiding (robuuste σ, magnitudes) rond de lijnen B−G en R−G.
        #[serde(default)]
        spreiding: [f32; 2],
        #[serde(default)]
        wit: WhiteRef,
        /// Eigen witreferentie B−V.
        #[serde(default = "sun_bv")]
        wit_bv: f32,
        /// Eigen witreferentie r'−V.
        #[serde(default = "sun_rv")]
        wit_rv: f32,
        /// Achtergrond per kanaal gelijktrekken (neutraal grijs).
        neutraal: bool,
    },
    /// Deconvolutie (Richardson–Lucy) met een gemeten of opgegeven PSF ([`deconv`]).
    Deconvolutie {
        /// PSF meten aan de sterren in het beeld.
        psf_automatisch: bool,
        /// Handmatige PSF: FWHM in pixels van het volle beeld.
        fwhm: f32,
        /// Handmatige PSF: Moffat-β.
        beta: f32,
        iteraties: usize,
        regularisatie: f32,
        /// Ruisdrempel in σ (demping volgens White).
        ruisdrempel: f32,
        /// Sterbescherming 0..1 tegen donkere ringen.
        sterbescherming: f32,
        /// Menging met het origineel 0..1.
        hoeveelheid: f32,
        /// Elk kanaal apart in plaats van de helderheid.
        per_kanaal: bool,
    },
    /// Non-local means ruisreductie ([`nlm`]).
    RuisNlm {
        /// Sterkte op de helderheid (× ruis σ).
        helderheid: f32,
        /// Sterkte op de kleurruis (× ruis σ).
        kleur: f32,
        /// Patchstraal 1..3 (volle beeld).
        patch: usize,
        /// Zoekstraal in pixels van het volle beeld.
        zoekstraal: usize,
        hoeveelheid: f32,
        sterbescherming: f32,
    },
    /// Sterren weghalen: het beeld wordt sterloos, de sterren blijven apart bewaard voor
    /// "Sterren terug" ([`starless`]).
    SterrenWeg {
        /// Detectiedrempel in σ.
        drempel: f32,
        /// Voetafdruk × deze factor.
        groei: f32,
        /// Zachte rand in pixels (volle beeld).
        rand: f32,
        /// Grootste ster met halo in pixels (volle beeld).
        max_grootte: f32,
        /// Ruis in de opgevulde gaten.
        ruis_vullen: bool,
    },
    /// De bewaarde sterren terugzetten.
    SterrenTerug {
        /// 0..2: 0 = geen sterren, 1 = zoals ze waren.
        hoeveelheid: f32,
        menging: StarBlend,
    },
    /// Mono-masters combineren tot kleur (RGB of een smalbandpalet, [`channels`],
    /// [`palette`]). De bronnen zijn bestanden; [`CURRENT`] ("huidig") is het beeld zelf.
    /// Het beeld wordt vervangen door de combinatie.
    Combineren {
        #[serde(default)]
        l: String,
        #[serde(default)]
        r: String,
        #[serde(default)]
        g: String,
        #[serde(default)]
        b: String,
        #[serde(default)]
        ha: String,
        #[serde(default)]
        oiii: String,
        #[serde(default)]
        sii: String,
        modus: CombineMode,
        /// Eigen formule: per kanaal (R, G, B) de gewichten van `[Hα, OIII, SII]`.
        #[serde(default = "default_formula")]
        formule: [[f32; 3]; 3],
        /// RGB: kanalen gelijktrekken.
        #[serde(default)]
        gelijk: Equalize,
        /// Palet: balans per bron.
        #[serde(default)]
        balans: Balance,
        /// Gewichten: R, G, B (RGB) of Hα, OIII, SII (palet).
        gewichten: [f32; 3],
        #[serde(default)]
        groen: f32,
        #[serde(default)]
        goud: f32,
        #[serde(default)]
        magenta: f32,
        /// Natuurlijke sterkleuren (palet; kleur uit R, G, B als die er zijn).
        #[serde(default)]
        sterren: bool,
        #[serde(default = "one")]
        sterren_hoeveelheid: f32,
        /// Eerst op elkaar leggen en bijsnijden.
        #[serde(default)]
        uitlijnen: bool,
    },
    /// Dualbandfilter op een kleurencamera: Hα en OIII uit R, G en B ([`dualband`]).
    Dualband {
        /// Respons van R, G, B op `[Hα, OIII]` (benadering, aanpasbaar).
        matrix: [[f32; 2]; 3],
        correctie: bool,
        uitvoer: DualbandOut,
        #[serde(default)]
        balans: Balance,
        #[serde(default = "default_formula")]
        formule: [[f32; 3]; 3],
        #[serde(default)]
        sterren: bool,
    },
    /// Helderheid uit een L-bestand, kleur uit het beeld (gestrekt, [`channels::lrgb`]).
    Lrgb {
        l: String,
        /// Aandeel van L in de helderheid 0..1.
        gewicht: f32,
        verzadiging: f32,
        /// Kleurruis verminderen 0..1.
        kleurruis: f32,
        #[serde(default = "yes")]
        chroma_volgt: bool,
    },
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

impl StarBlend {
    pub fn label(self) -> &'static str {
        match self {
            StarBlend::Automatisch => tr!("automatisch"),
            StarBlend::Optellen => tr!("optellen"),
            StarBlend::Screen => "screen",
        }
    }
}

impl GradientMode {
    fn mode(self) -> bgspline::Mode {
        match self {
            GradientMode::Aftrekken => bgspline::Mode::Subtract,
            GradientMode::Delen => bgspline::Mode::Divide,
        }
    }
}

/// De bewaarde sterren tussen "Sterren weg" en "Sterren terug".
#[derive(Debug, Clone, PartialEq)]
pub struct StarLayer {
    /// `beeld − sterloos` (lineair), of na een stretch de screen-laag die met het gestretchte
    /// sterloze beeld weer het gestretchte origineel geeft.
    pub image: Image,
    /// De laag is lineair (net als het beeld waaruit hij kwam).
    pub linear: bool,
    /// Waarom de laag niet meer terug kan (een stretch die niet per pixel werkt).
    pub blocked: Option<String>,
}

/// Wat een stap gemeten of gekozen heeft, om in het paneel te tonen.
#[derive(Debug, Clone, PartialEq)]
pub enum StepInfo {
    /// Steunpunten (genormaliseerd) en het achtergrondmodel.
    Gradient {
        samples: Vec<[f32; 2]>,
        model: Image,
        automatic: bool,
    },
    /// De gebruikte PSF. `fwhm` in pixels van dit beeld, `fwhm_full` van het volle beeld.
    Psf {
        fwhm: f32,
        fwhm_full: f32,
        beta: Option<f32>,
        stars: usize,
        roundness: f32,
        measured: bool,
        /// Te klein om iets te doen: beeld ongewijzigd doorgegeven.
        skipped: bool,
    },
    Nlm {
        sigma: f32,
        /// Ruis met het signaal meegegroeid (Anscombe gebruikt).
        stabilised: bool,
        protected: usize,
        search: usize,
        patch: usize,
    },
    Starless {
        count: usize,
    },
}

/// Toestand die van stap tot stap meegaat: is het beeld nog lineair, welke sterren zijn
/// apart gezet, en wat de laatste stap meldde.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowState {
    pub linear: bool,
    pub stars: Option<StarLayer>,
    /// Melding van de laatst uitgevoerde stap (niet van eerdere).
    pub info: Option<StepInfo>,
}

impl Default for FlowState {
    fn default() -> Self {
        Self::new(true)
    }
}

impl FlowState {
    pub fn new(linear: bool) -> Self {
        Self {
            linear,
            stars: None,
            info: None,
        }
    }

    /// Zonder de (soms grote) melding, om te bewaren.
    pub fn without_info(&self) -> Self {
        Self {
            linear: self.linear,
            stars: self.stars.clone(),
            info: None,
        }
    }
}

fn sun_bv() -> f32 {
    crate::pcc::WHITE_SUN.0 as f32
}

fn sun_rv() -> f32 {
    crate::pcc::WHITE_SUN.1 as f32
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
    GradientPunten,
    Kleurkalibratie,
    Deconvolutie,
    RuisNlm,
    SterrenWeg,
    SterrenTerug,
    Combineren,
    Dualband,
    Lrgb,
    Orientatie,
    Retoucheren,
    PixelMath,
    AiModel,
}

impl Kind {
    pub const ALL: [Kind; 25] = [
        Kind::Combineren,
        Kind::Dualband,
        Kind::PixelMath,
        Kind::Banding,
        Kind::Achtergrond,
        Kind::GradientPunten,
        Kind::Kleurbalans,
        Kind::Kleurkalibratie,
        Kind::Deconvolutie,
        Kind::Ruis,
        Kind::RuisNlm,
        Kind::Verscherpen,
        Kind::SterrenWeg,
        Kind::AiModel,
        Kind::Stretch,
        Kind::Histogram,
        Kind::LokaalContrast,
        Kind::Verzadiging,
        Kind::Curven,
        Kind::SterrenKleiner,
        Kind::SterrenTerug,
        Kind::Lrgb,
        Kind::Retoucheren,
        Kind::Orientatie,
        Kind::Bijsnijden,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Banding => tr!("Rijbanding"),
            Kind::Achtergrond => tr!("Achtergrond"),
            Kind::Kleurbalans => tr!("Kleurbalans"),
            Kind::Ruis => tr!("Ruis (MMT)"),
            Kind::Verscherpen => tr!("Verscherpen"),
            Kind::Stretch => tr!("Stretch"),
            Kind::Histogram => tr!("Histogram"),
            Kind::LokaalContrast => tr!("Lokaal contrast"),
            Kind::Verzadiging => tr!("Verzadiging"),
            Kind::Curven => tr!("Curven"),
            Kind::SterrenKleiner => tr!("Sterren kleiner"),
            Kind::Bijsnijden => tr!("Bijsnijden"),
            Kind::GradientPunten => tr!("Gradiënt (steunpunten)"),
            Kind::Kleurkalibratie => tr!("Kleurkalibratie (fotometrisch)"),
            Kind::Deconvolutie => tr!("Deconvolutie"),
            Kind::RuisNlm => tr!("Ruis (NLM)"),
            Kind::SterrenWeg => tr!("Sterren weg"),
            Kind::SterrenTerug => tr!("Sterren terug"),
            Kind::Combineren => tr!("Kanalen combineren"),
            Kind::Dualband => tr!("Dualband (Hα/OIII)"),
            Kind::Lrgb => "LRGB",
            Kind::Orientatie => tr!("Draaien en spiegelen"),
            Kind::Retoucheren => tr!("Retoucheren"),
            Kind::PixelMath => "PixelMath",
            Kind::AiModel => tr!("AI-model"),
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
            Kind::GradientPunten => "gradient-punten",
            Kind::Kleurkalibratie => "kleurkalibratie",
            Kind::Deconvolutie => "deconvolutie",
            Kind::RuisNlm => "ruis-nlm",
            Kind::SterrenWeg => "sterren-weg",
            Kind::SterrenTerug => "sterren-terug",
            Kind::Combineren => "combineren",
            Kind::Dualband => "dualband",
            Kind::Lrgb => "lrgb",
            Kind::Orientatie => "orientatie",
            Kind::Retoucheren => "retoucheren",
            Kind::PixelMath => "pixel-math",
            Kind::AiModel => "ai-model",
        }
    }

    /// Hoort deze stap op lineaire data (vóór de stretch)?
    pub fn wants_linear(self) -> Option<bool> {
        match self {
            Kind::Banding
            | Kind::Achtergrond
            | Kind::Kleurbalans
            | Kind::Stretch
            | Kind::GradientPunten
            | Kind::Kleurkalibratie
            | Kind::Deconvolutie
            | Kind::Combineren
            | Kind::Dualband => Some(true),
            Kind::LokaalContrast
            | Kind::Verzadiging
            | Kind::Curven
            | Kind::SterrenKleiner
            | Kind::Lrgb => Some(false),
            Kind::Ruis
            | Kind::Verscherpen
            | Kind::Bijsnijden
            | Kind::Histogram
            | Kind::RuisNlm
            | Kind::SterrenWeg
            | Kind::SterrenTerug
            | Kind::Orientatie
            | Kind::Retoucheren
            | Kind::PixelMath
            | Kind::AiModel => None,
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
            Kind::Orientatie => {
                let o = |draai, spiegel_h, spiegel_v| Step::Orientatie {
                    draai,
                    spiegel_h,
                    spiegel_v,
                };
                vec![
                    (tr!("Kwartslag rechtsom"), o(90, false, false)),
                    (tr!("Kwartslag linksom"), o(270, false, false)),
                    (tr!("Halve slag"), o(180, false, false)),
                    (tr!("Spiegelen links-rechts"), o(0, true, false)),
                    (tr!("Spiegelen boven-onder"), o(0, false, true)),
                ]
            }
            Kind::Retoucheren => vec![(
                tr!("Standaard"),
                Step::Retoucheren {
                    vlekken: vec![],
                    zacht: 0.4,
                },
            )],
            Kind::PixelMath => {
                let m = |formule: &str, bereik| Step::PixelMath {
                    formule: formule.to_string(),
                    r: "R".into(),
                    g: "G".into(),
                    b: "B".into(),
                    apart: false,
                    bronnen: vec![],
                    bereik,
                };
                use crate::pixelmath::Range;
                vec![
                    (tr!("Niets doen"), m("T", Range::Afkappen)),
                    (
                        tr!("Achtergrond aftrekken"),
                        m("T - med(T)", Range::Afkappen),
                    ),
                    (tr!("Omkeren"), m("~T", Range::Afkappen)),
                    (tr!("Naar 0..1 brengen"), m("T", Range::Herschalen)),
                    (
                        tr!("Vignet (donkere rand)"),
                        m("T * (1 - 0.3 * r()^2)", Range::Afkappen),
                    ),
                ]
            }
            Kind::AiModel => {
                let m = |rol, rekken| Step::AiModel {
                    model: String::new(),
                    rol,
                    tegel: 256,
                    overlap: 32,
                    bereik: crate::onnx::Range::NulEen,
                    rekken,
                    hoeveelheid: 1.0,
                };
                vec![
                    (
                        tr!("Ruis of scherpte (uitkomst vervangt het beeld)"),
                        m(AiRol::Beeld, true),
                    ),
                    (
                        tr!("Sterren weg (uitkomst is het beeld zonder sterren)"),
                        m(AiRol::Sterloos, true),
                    ),
                ]
            }
            Kind::Bijsnijden => vec![(
                tr!("Randen 3%"),
                Step::Bijsnijden {
                    links: 0.03,
                    boven: 0.03,
                    rechts: 0.03,
                    onder: 0.03,
                },
            )],
            Kind::GradientPunten => {
                let g = |per_rij, tolerantie, gladheid, modus| Step::GradientPunten {
                    punten: vec![],
                    automatisch: true,
                    per_rij,
                    tolerantie,
                    vakgrootte: 0.02,
                    gladheid,
                    modus,
                };
                vec![
                    (tr!("Standaard"), g(16, 2.0, 0.25, GradientMode::Aftrekken)),
                    (
                        tr!("Sterke gradiënt (stad)"),
                        g(24, 1.5, 0.15, GradientMode::Aftrekken),
                    ),
                    (
                        tr!("Grote nevel in beeld"),
                        g(12, 1.0, 0.5, GradientMode::Aftrekken),
                    ),
                    (
                        tr!("Vignettering (delen)"),
                        g(12, 2.0, 0.5, GradientMode::Delen),
                    ),
                ]
            }
            Kind::Kleurkalibratie => {
                let k = |neutraal| Step::Kleurkalibratie {
                    factoren: [1.0; 3],
                    sterren: 0,
                    gekoppeld: 0,
                    spreiding: [0.0; 2],
                    wit: WhiteRef::Zon,
                    wit_bv: sun_bv(),
                    wit_rv: sun_rv(),
                    neutraal,
                };
                vec![
                    (tr!("Standaard (zon, G2V)"), k(true)),
                    (tr!("Zonder achtergrond neutraal"), k(false)),
                ]
            }
            Kind::Deconvolutie => {
                let d = |auto, fwhm, iteraties, regularisatie, ruisdrempel| Step::Deconvolutie {
                    psf_automatisch: auto,
                    fwhm,
                    beta: 4.0,
                    iteraties,
                    regularisatie,
                    ruisdrempel,
                    sterbescherming: 1.0,
                    hoeveelheid: 1.0,
                    per_kanaal: false,
                };
                vec![
                    (tr!("Standaard"), d(true, 3.0, 20, 0.002, 2.0)),
                    (tr!("Voorzichtig"), d(true, 3.0, 10, 0.005, 3.0)),
                    (tr!("Sterk (goede seeing)"), d(true, 3.0, 40, 0.001, 1.5)),
                    (tr!("Handmatige PSF"), d(false, 3.0, 20, 0.002, 2.0)),
                ]
            }
            Kind::RuisNlm => {
                let n = |helderheid, kleur, patch, zoekstraal, sterbescherming| Step::RuisNlm {
                    helderheid,
                    kleur,
                    patch,
                    zoekstraal,
                    hoeveelheid: 1.0,
                    sterbescherming,
                };
                vec![
                    (tr!("Standaard"), n(0.8, 2.0, 2, 8, 0.5)),
                    (tr!("Licht"), n(0.5, 1.5, 1, 7, 0.5)),
                    (tr!("Sterk"), n(1.2, 3.0, 2, 10, 0.7)),
                ]
            }
            Kind::SterrenWeg => {
                let w = |drempel, groei, rand, max_grootte| Step::SterrenWeg {
                    drempel,
                    groei,
                    rand,
                    max_grootte,
                    ruis_vullen: true,
                };
                vec![
                    (tr!("Standaard"), w(5.0, 1.15, 2.0, 80.0)),
                    (tr!("Ook zwakke sterren"), w(3.5, 1.25, 2.0, 80.0)),
                    (tr!("Grote heldere sterren"), w(5.0, 1.3, 3.0, 200.0)),
                ]
            }
            Kind::SterrenTerug => vec![
                (
                    tr!("Standaard"),
                    Step::SterrenTerug {
                        hoeveelheid: 1.0,
                        menging: StarBlend::Automatisch,
                    },
                ),
                (
                    tr!("Sterren zachter"),
                    Step::SterrenTerug {
                        hoeveelheid: 0.7,
                        menging: StarBlend::Automatisch,
                    },
                ),
                (
                    tr!("Optellen (lineair)"),
                    Step::SterrenTerug {
                        hoeveelheid: 1.0,
                        menging: StarBlend::Optellen,
                    },
                ),
            ],
            Kind::Combineren => {
                let c = |modus: CombineMode, sterren: bool| Step::Combineren {
                    l: String::new(),
                    r: String::new(),
                    g: String::new(),
                    b: String::new(),
                    ha: String::new(),
                    oiii: String::new(),
                    sii: String::new(),
                    modus,
                    formule: default_formula(),
                    gelijk: Equalize::Achtergrond,
                    balans: Balance::Signaal,
                    gewichten: [1.0; 3],
                    groen: if modus == CombineMode::Sho { 0.5 } else { 0.0 },
                    goud: 0.0,
                    magenta: 0.0,
                    sterren,
                    sterren_hoeveelheid: 1.0,
                    uitlijnen: false,
                };
                vec![
                    ("SHO (Hubble)", c(CombineMode::Sho, false)),
                    ("HOO", c(CombineMode::Hoo, false)),
                    ("RGB", c(CombineMode::Rgb, false)),
                    (
                        tr!("SHO met natuurlijke sterren"),
                        c(CombineMode::Sho, true),
                    ),
                ]
            }
            Kind::Dualband => {
                let d = |uitvoer: DualbandOut, correctie: bool| Step::Dualband {
                    matrix: dualband::DEFAULT_MATRIX,
                    correctie,
                    uitvoer,
                    balans: Balance::Signaal,
                    formule: default_formula(),
                    sterren: false,
                };
                vec![
                    (tr!("HOO (standaard)"), d(DualbandOut::Hoo, true)),
                    (tr!("Alleen Hα"), d(DualbandOut::Ha, true)),
                    (tr!("Alleen OIII"), d(DualbandOut::Oiii, true)),
                    (tr!("HOO zonder correctie"), d(DualbandOut::Hoo, false)),
                ]
            }
            Kind::Lrgb => {
                let l = |kleurruis: f32, verzadiging: f32| Step::Lrgb {
                    l: String::new(),
                    gewicht: 1.0,
                    verzadiging,
                    kleurruis,
                    chroma_volgt: true,
                };
                vec![
                    (tr!("Standaard"), l(0.3, 1.0)),
                    (tr!("Kleurruis weg"), l(0.7, 1.0)),
                    (tr!("Kleurrijker"), l(0.4, 1.3)),
                ]
            }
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
            Step::GradientPunten { .. } => Kind::GradientPunten,
            Step::Kleurkalibratie { .. } => Kind::Kleurkalibratie,
            Step::Deconvolutie { .. } => Kind::Deconvolutie,
            Step::RuisNlm { .. } => Kind::RuisNlm,
            Step::SterrenWeg { .. } => Kind::SterrenWeg,
            Step::SterrenTerug { .. } => Kind::SterrenTerug,
            Step::Combineren { .. } => Kind::Combineren,
            Step::Dualband { .. } => Kind::Dualband,
            Step::Lrgb { .. } => Kind::Lrgb,
            Step::Orientatie { .. } => Kind::Orientatie,
            Step::Retoucheren { .. } => Kind::Retoucheren,
            Step::PixelMath { .. } => Kind::PixelMath,
            Step::AiModel { .. } => Kind::AiModel,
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
            Step::GradientPunten {
                punten,
                automatisch,
                gladheid,
                modus,
                ..
            } => {
                let base = if *automatisch || punten.is_empty() {
                    tr!(
                        "Gradiënt (steunpunten) automatisch, gladheid {a}",
                        a = format!("{:.2}", gladheid)
                    )
                } else {
                    tr!(
                        "Gradiënt (steunpunten) {n} punten, gladheid {a}",
                        n = punten.len(),
                        a = format!("{:.2}", gladheid)
                    )
                };
                match modus {
                    GradientMode::Aftrekken => base,
                    GradientMode::Delen => tr!("{a}, delen", a = base),
                }
            }
            Step::Kleurkalibratie {
                factoren, sterren, ..
            } => {
                if !self.is_measured() {
                    tr!("Kleurkalibratie: nog niet gemeten").into()
                } else {
                    tr!(
                        "Kleurkalibratie R×{r} G×{g} B×{b} ({n} sterren)",
                        r = format!("{:.3}", factoren[0]),
                        g = format!("{:.3}", factoren[1]),
                        b = format!("{:.3}", factoren[2]),
                        n = sterren
                    )
                }
            }
            Step::Deconvolutie {
                psf_automatisch,
                fwhm,
                iteraties,
                hoeveelheid,
                ..
            } => {
                if *psf_automatisch {
                    tr!(
                        "Deconvolutie {n}×, PSF automatisch, {a} %",
                        n = iteraties,
                        a = format!("{:.0}", hoeveelheid * 100.0)
                    )
                } else {
                    tr!(
                        "Deconvolutie {n}×, FWHM {f} px, {a} %",
                        n = iteraties,
                        f = format!("{:.1}", fwhm),
                        a = format!("{:.0}", hoeveelheid * 100.0)
                    )
                }
            }
            Step::RuisNlm {
                helderheid,
                kleur,
                hoeveelheid,
                ..
            } => tr!(
                "Ruis (NLM) {a}/{a2}, {a3} %",
                a = format!("{:.2}", helderheid),
                a2 = format!("{:.2}", kleur),
                a3 = format!("{:.0}", hoeveelheid * 100.0)
            ),
            Step::SterrenWeg { drempel, .. } => {
                tr!("Sterren weg (drempel {a} σ)", a = format!("{:.1}", drempel))
            }
            Step::SterrenTerug {
                hoeveelheid,
                menging,
            } => tr!(
                "Sterren terug {a} %, {m}",
                a = format!("{:.0}", hoeveelheid * 100.0),
                m = menging.label()
            ),
            Step::Combineren { modus, sterren, .. } => {
                let n = self.combine_sources().len();
                if *sterren && *modus != CombineMode::Rgb {
                    tr!(
                        "Combineren {a} uit {n} bronnen, natuurlijke sterren",
                        a = modus.label(),
                        n = n
                    )
                } else {
                    tr!("Combineren {a} uit {n} bronnen", a = modus.label(), n = n)
                }
            }
            Step::Dualband {
                uitvoer, correctie, ..
            } => {
                if *correctie {
                    tr!("Dualband → {a}", a = uitvoer.label())
                } else {
                    tr!("Dualband → {a}, zonder correctie", a = uitvoer.label())
                }
            }
            Step::Lrgb { gewicht, .. } => {
                tr!("LRGB, L {a} %", a = format!("{:.0}", gewicht * 100.0))
            }
            Step::Orientatie {
                draai,
                spiegel_h,
                spiegel_v,
            } => {
                let mut parts = vec![];
                if draai % 360 != 0 {
                    parts.push(tr!("draaien {a}°", a = draai % 360));
                }
                if *spiegel_h {
                    parts.push(tr!("spiegelen links-rechts").to_string());
                }
                if *spiegel_v {
                    parts.push(tr!("spiegelen boven-onder").to_string());
                }
                if parts.is_empty() {
                    tr!("Draaien en spiegelen: niets").to_string()
                } else {
                    let mut t = parts.join(", ");
                    if let Some(f) = t.get_mut(0..1) {
                        f.make_ascii_uppercase();
                    }
                    t
                }
            }
            Step::Retoucheren { vlekken, .. } => {
                tr!("Retoucheren, {n} vlek(ken)", n = vlekken.len())
            }
            Step::PixelMath {
                formule,
                r,
                g,
                b,
                apart,
                ..
            } => {
                let f = if *apart {
                    format!("R: {r} · G: {g} · B: {b}")
                } else {
                    formule.clone()
                };
                let short: String = f.chars().take(48).collect();
                if short.len() < f.len() {
                    format!("PixelMath: {short}…")
                } else {
                    format!("PixelMath: {f}")
                }
            }
            Step::AiModel { model, rol, .. } => {
                let name = std::path::Path::new(model.trim())
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match (name.is_empty(), rol) {
                    (true, _) => tr!("AI-model (geen bestand gekozen)").to_string(),
                    (false, AiRol::Beeld) => tr!("AI-model: {a}", a = name),
                    (false, AiRol::Sterloos) => tr!("AI-model: {a}, sterren weg", a = name),
                }
            }
        }
    }

    /// Stappen die alleen op het hele beeld kunnen: ze veranderen de vorm, of hun plaatsen
    /// en andere beelden gelden voor het hele beeld. Een preview slaat ze over.
    pub fn whole_image_only(&self) -> bool {
        matches!(
            self,
            Step::Bijsnijden { .. }
                | Step::Orientatie { .. }
                | Step::Retoucheren { .. }
                | Step::PixelMath { .. }
        )
    }

    /// De bronbestanden van "Combineren" (plek en pad), zonder lege.
    pub fn combine_sources(&self) -> Vec<(Slot, String)> {
        let Step::Combineren {
            l,
            r,
            g,
            b,
            ha,
            oiii,
            sii,
            ..
        } = self
        else {
            return vec![];
        };
        [
            (Slot::L, l),
            (Slot::R, r),
            (Slot::G, g),
            (Slot::B, b),
            (Slot::Ha, ha),
            (Slot::Oiii, oiii),
            (Slot::Sii, sii),
        ]
        .into_iter()
        .filter(|(_, p)| !p.trim().is_empty())
        .map(|(s, p)| (s, p.trim().to_string()))
        .collect()
    }

    /// Pad van een bron van "Combineren" veranderen.
    pub fn set_combine_source(&mut self, slot: Slot, path: String) {
        if let Step::Combineren {
            l,
            r,
            g,
            b,
            ha,
            oiii,
            sii,
            ..
        } = self
        {
            *match slot {
                Slot::L => l,
                Slot::R => r,
                Slot::G => g,
                Slot::B => b,
                Slot::Ha => ha,
                Slot::Oiii => oiii,
                Slot::Sii => sii,
            } = path;
        }
    }

    /// Kleurkalibratie: is er al gemeten (factoren niet 1, 1, 1)?
    pub fn is_measured(&self) -> bool {
        match self {
            Step::Kleurkalibratie {
                factoren, sterren, ..
            } => *sterren > 0 || factoren.iter().any(|f| (f - 1.0).abs() > 1e-6),
            _ => true,
        }
    }

    /// Bij een preset van dezelfde stap: gemeten waarden (kleurkalibratie, handmatige
    /// steunpunten) uit `old` houden, zodat een preset een meting niet weggooit.
    pub fn keep_measurement(&mut self, old: &Step) {
        match (self, old) {
            (
                Step::Kleurkalibratie {
                    factoren,
                    sterren,
                    gekoppeld,
                    spreiding,
                    ..
                },
                Step::Kleurkalibratie {
                    factoren: f,
                    sterren: s,
                    gekoppeld: g,
                    spreiding: sp,
                    ..
                },
            ) => {
                *factoren = *f;
                *sterren = *s;
                *gekoppeld = *g;
                *spreiding = *sp;
            }
            (
                Step::GradientPunten {
                    punten,
                    automatisch,
                    ..
                },
                Step::GradientPunten {
                    punten: p,
                    automatisch: a,
                    ..
                },
            ) if !p.is_empty() => {
                *punten = p.clone();
                *automatisch = *a;
            }
            _ => {}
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
            Step::Combineren { modus, balans, .. } => {
                *modus == CombineMode::Rgb || *balans != Balance::Stretch
            }
            Step::Dualband {
                uitvoer, balans, ..
            } => {
                linear
                    && (matches!(uitvoer, DualbandOut::Ha | DualbandOut::Oiii)
                        || *balans != Balance::Stretch)
            }
            Step::Lrgb { .. } => false,
            _ => linear,
        }
    }

    /// Voer de stap uit. `scale` = pixels van het volle beeld per pixel van dit beeld
    /// (bij een verkleind voorbeeld > 1); schaalgevoelige stappen passen zich aan. `st` gaat
    /// mee van stap tot stap: of het beeld lineair is, en de apart gezette sterren. Die
    /// sterren volgen het bijsnijden, en bij de overgang naar gestretcht dezelfde stretch als
    /// die per pixel werkt (anders kan "Sterren terug" niet meer, met uitleg).
    pub fn apply(&self, img: &Image, st: &mut FlowState, scale: f32) -> Result<Image, String> {
        st.info = None;
        let was_linear = st.linear;
        let out = self.apply_core(img, st, scale)?;
        if let (Step::Bijsnijden { .. } | Step::Orientatie { .. }, Some(layer)) =
            (self, st.stars.as_mut())
        {
            if (layer.image.width, layer.image.height) == (img.width, img.height) {
                layer.image = self.apply_core(&layer.image, &mut FlowState::new(false), 1.0)?;
            }
        }
        let now_linear = self.linear_after(was_linear);
        if was_linear && !now_linear {
            if let Some(layer) = st
                .stars
                .as_mut()
                .filter(|l| l.linear && l.blocked.is_none())
            {
                match self.pointwise_stf(img) {
                    Some(params) if layer.image.channels == img.channels => {
                        layer.image = stretched_star_layer(img, &layer.image, &params);
                        layer.linear = false;
                    }
                    _ => {
                        layer.blocked = Some(tr!(
                            "Sterren terug kan niet: de sterren zijn uit lineaire data gehaald en daarna kwam \"{a}\", die niet per pixel werkt en dus niet op de sterrenlaag kan. Haal de sterren weg ná de stretch, of gebruik de automatische stretch of Histogram.",
                            a = self.summary()
                        ));
                    }
                }
            }
        }
        st.linear = now_linear;
        Ok(out)
    }

    /// Stretch als functie per pixel (per kanaal), als dat kan: de automatische stretch (met
    /// de statistiek van `img`) en Histogram. Masked en HDR werken niet per pixel.
    pub fn pointwise_stf(&self, img: &Image) -> Option<Vec<stretch::StfParams>> {
        match self {
            Step::Stretch(StretchKind::Auto { achtergrond }) => Some(
                (0..img.channels)
                    .map(|c| stretch::auto_stf(img.plane(c), -2.8, *achtergrond))
                    .collect(),
            ),
            Step::Histogram { zwart, midden, wit } => Some(
                (0..img.channels)
                    .map(|c| hist_params(zwart, midden, wit, c.min(2)))
                    .collect(),
            ),
            _ => None,
        }
    }

    fn apply_core(&self, img: &Image, st: &mut FlowState, scale: f32) -> Result<Image, String> {
        // pas een kopie maken als de stap ter plekke werkt (de andere maken zelf een nieuw beeld)
        let mut out: Image;
        // een laag minder per factor 2 verkleining, minimaal 1
        let drop = scale.max(1.0).log2().floor() as usize;
        let fewer = |n: usize| -> usize { n.saturating_sub(drop).max(1) };
        match self {
            Step::Banding { lagen } => {
                out = img.clone();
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
                out = img.clone();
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
                out = img.clone();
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
                    out = img.clone();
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
                out = img.clone();
                for c in 0..out.channels {
                    let p = hist_params(zwart, midden, wit, c.min(2));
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
                out = img.clone();
                if img.channels == 3 {
                    let n = img.plane_len();
                    let factor = *factor;
                    let (r, rest) = out.data.split_at_mut(n);
                    let (g, b) = rest.split_at_mut(n);
                    let bands: Vec<_> = r
                        .chunks_mut(par::CHUNK)
                        .zip(g.chunks_mut(par::CHUNK))
                        .zip(b.chunks_mut(par::CHUNK))
                        .collect();
                    par::for_each_owned(bands, |k, ((r, g), b)| {
                        let i0 = k * par::CHUNK;
                        for j in 0..r.len() {
                            let i = i0 + j;
                            let rgb = [img.data[i], img.data[n + i], img.data[2 * n + i]];
                            let mut lab = narrowband::rgb_to_lab(rgb);
                            // donkere achtergrond (ruis) niet opkleuren
                            let w = ((lab[0] - 15.0) / 25.0).clamp(0.0, 1.0);
                            let f = 1.0 + (factor - 1.0) * w;
                            lab[1] *= f;
                            lab[2] *= f;
                            let back = narrowband::lab_to_rgb(lab);
                            r[j] = back[0].clamp(0.0, 1.0);
                            g[j] = back[1].clamp(0.0, 1.0);
                            b[j] = back[2].clamp(0.0, 1.0);
                        }
                    });
                }
            }
            Step::Curven { kanaal, punten } => {
                out = img.clone();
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
            Step::GradientPunten {
                punten,
                automatisch,
                per_rij,
                tolerantie,
                vakgrootte,
                gladheid,
                modus,
            } => {
                let (res, info) = gradient_correct(
                    img,
                    punten,
                    *automatisch,
                    *per_rij,
                    *tolerantie,
                    *vakgrootte,
                    *gladheid,
                    *modus,
                )?;
                out = res;
                st.info = Some(info);
            }
            Step::Kleurkalibratie {
                factoren, neutraal, ..
            } => {
                out = img.clone();
                scale_channels(&mut out, factoren);
                if *neutraal && out.channels >= 3 {
                    let meds: Vec<f32> = (0..3).map(|c| stats::median(out.plane(c))).collect();
                    neutralize_to_green(&mut out, &meds);
                }
                out.clamp01();
            }
            Step::Deconvolutie {
                psf_automatisch,
                fwhm,
                beta,
                iteraties,
                regularisatie,
                ruisdrempel,
                sterbescherming,
                hoeveelheid,
                per_kanaal,
            } => {
                let psf = if *psf_automatisch {
                    deconv::measure_psf(img)
                } else {
                    Some(deconv::Psf::moffat(
                        (fwhm / scale.max(1.0)).max(0.3),
                        beta.clamp(0.6, 50.0),
                    ))
                };
                let Some(psf) = psf else {
                    if scale > 1.01 {
                        st.info = Some(StepInfo::Psf {
                            fwhm: 0.0,
                            fwhm_full: 0.0,
                            beta: None,
                            stars: 0,
                            roundness: 0.0,
                            measured: true,
                            skipped: true,
                        });
                        return Ok(img.clone());
                    }
                    return Err(tr!(
                        "Deconvolutie: PSF meten mislukt, te weinig geschikte (ronde, onverzadigde, losse) sterren. Kies een handmatige PSF."
                    )
                    .into());
                };
                let skipped = psf.fwhm() < MIN_DECONV_FWHM;
                st.info = Some(StepInfo::Psf {
                    fwhm: psf.fwhm(),
                    fwhm_full: psf.fwhm() * scale.max(1.0),
                    beta: psf.beta(),
                    stars: psf.stars_used(),
                    roundness: psf.roundness(),
                    measured: *psf_automatisch,
                    skipped,
                });
                if skipped {
                    out = img.clone();
                } else {
                    out = deconv::deconvolve(
                        img,
                        &psf,
                        &deconv::DeconvOptions {
                            iterations: *iteraties,
                            regularization: *regularisatie,
                            noise_threshold: *ruisdrempel,
                            star_protection: sterbescherming.clamp(0.0, 1.0),
                            amount: hoeveelheid.clamp(0.0, 1.0),
                            per_channel: *per_kanaal,
                        },
                    )?;
                    out.clamp01();
                }
            }
            Step::RuisNlm {
                helderheid,
                kleur,
                patch,
                zoekstraal,
                hoeveelheid,
                sterbescherming,
            } => {
                let s = scale.max(1.0);
                let patch = ((*patch as f32 / s).round() as usize).clamp(1, 3);
                let search = ((*zoekstraal as f32 / s).round() as usize).clamp(2, 20);
                let (res, report) = nlm::denoise_with_report(
                    img,
                    &nlm::NlmOptions {
                        luminance_strength: helderheid.max(0.0),
                        chrominance_strength: kleur.max(0.0),
                        patch_radius: patch,
                        search_radius: search,
                        amount: hoeveelheid.clamp(0.0, 1.0),
                        linear: st.linear,
                        star_protection: sterbescherming.clamp(0.0, 1.0),
                    },
                );
                out = res;
                st.info = Some(StepInfo::Nlm {
                    sigma: report.sigma_luminance,
                    stabilised: report
                        .stabilisation
                        .iter()
                        .any(|s| matches!(s, nlm::Stabilisation::GeneralizedAnscombe(_))),
                    protected: report.protected_stars,
                    search,
                    patch,
                });
            }
            Step::SterrenWeg {
                drempel,
                groei,
                rand,
                max_grootte,
                ruis_vullen,
            } => {
                let s = scale.max(1.0);
                let sep = starless::separate(
                    img,
                    &starless::StarlessOptions {
                        threshold: drempel.clamp(2.0, 20.0),
                        growth: groei.clamp(0.5, 3.0),
                        feather: (rand / s).clamp(0.0, 16.0),
                        max_star_size: (max_grootte / s).max(6.0),
                        linear: st.linear,
                        noise_fill: *ruis_vullen,
                    },
                );
                out = sep.starless;
                st.stars = Some(StarLayer {
                    image: sep.stars,
                    linear: st.linear,
                    blocked: None,
                });
                st.info = Some(StepInfo::Starless { count: sep.count });
            }
            Step::SterrenTerug {
                hoeveelheid,
                menging,
            } => {
                let Some(layer) = st.stars.take() else {
                    return Err(tr!(
                        "Sterren terug: er zijn geen sterren apart gezet. Zet eerder in de werkstroom een stap \"Sterren weg\"."
                    )
                    .into());
                };
                if let Some(why) = layer.blocked {
                    return Err(why);
                }
                if (layer.image.width, layer.image.height, layer.image.channels)
                    != (img.width, img.height, img.channels)
                {
                    return Err(tr!(
                        "Sterren terug: de sterrenlaag ({a}) past niet bij het beeld ({a2}).",
                        a = format!(
                            "{}×{}×{}",
                            layer.image.width, layer.image.height, layer.image.channels
                        ),
                        a2 = format!("{}×{}×{}", img.width, img.height, img.channels)
                    ));
                }
                if layer.linear && !st.linear {
                    return Err(tr!(
                        "Sterren terug kan niet: de sterren zijn lineair, het beeld is gestretcht. Haal de sterren weg ná de stretch."
                    )
                    .into());
                }
                let mode = match menging {
                    StarBlend::Optellen => starless::BlendMode::Add,
                    StarBlend::Screen => starless::BlendMode::Screen,
                    StarBlend::Automatisch if layer.linear && st.linear => starless::BlendMode::Add,
                    StarBlend::Automatisch => starless::BlendMode::Screen,
                };
                out = starless::recombine(img, &layer.image, hoeveelheid.clamp(0.0, 2.0), mode);
            }
            Step::Combineren {
                modus,
                formule,
                gelijk,
                balans,
                gewichten,
                groen,
                goud,
                magenta,
                sterren,
                sterren_hoeveelheid,
                uitlijnen,
                ..
            } => {
                let mut src = Sources::default();
                for (slot, path) in self.combine_sources() {
                    src.set(slot, load_source(&path, img)?);
                }
                if *uitlijnen {
                    src.align()?;
                } else {
                    src.size()?;
                }
                out = match modus.palette() {
                    None => {
                        let need = |s: Slot| {
                            src.get(s).ok_or_else(|| {
                                tr!("RGB heeft {a} nodig", a = s.label()).to_string()
                            })
                        };
                        let o = RgbOptions {
                            weights: *gewichten,
                            equalize: *gelijk,
                            reference: 1,
                        };
                        channels::combine_rgb(need(Slot::R)?, need(Slot::G)?, need(Slot::B)?, &o)?.0
                    }
                    Some(p) => {
                        let mut o = PaletteOptions::with_palette(p);
                        if p == Palette::Eigen {
                            o.matrix = *formule;
                        }
                        o.balance = *balans;
                        o.weights = *gewichten;
                        o.hue = HueOptions {
                            green: *groen,
                            gold: *goud,
                            magenta: *magenta,
                        };
                        o.stars = StarColours {
                            enabled: *sterren,
                            amount: *sterren_hoeveelheid,
                            ..Default::default()
                        };
                        let rgb = match (src.get(Slot::R), src.get(Slot::G), src.get(Slot::B)) {
                            (Some(r), Some(g), Some(b)) if *sterren => {
                                Some(channels::combine_rgb(r, g, b, &RgbOptions::default())?.0)
                            }
                            _ => None,
                        };
                        palette::combine(
                            src.get(Slot::Ha),
                            src.get(Slot::Oiii),
                            src.get(Slot::Sii),
                            rgb.as_ref(),
                            &o,
                        )?
                        .image
                    }
                };
                st.stars = None;
            }
            Step::Dualband {
                matrix,
                correctie,
                uitvoer,
                balans,
                formule,
                sterren,
            } => {
                let o = DualbandOptions {
                    matrix: *matrix,
                    correct: *correctie,
                    noise_weights: true,
                };
                let ex = dualband::extract(img, &o)?;
                out = match uitvoer {
                    DualbandOut::Ha => ex.ha,
                    DualbandOut::Oiii => ex.oiii,
                    DualbandOut::Hoo | DualbandOut::Eigen => {
                        let mut po = if *uitvoer == DualbandOut::Hoo {
                            PaletteOptions::with_palette(Palette::Hoo)
                        } else {
                            let mut x = PaletteOptions::with_palette(Palette::Eigen);
                            x.matrix = *formule;
                            for row in &mut x.matrix {
                                row[2] = 0.0;
                            }
                            x
                        };
                        po.balance = *balans;
                        po.stars.enabled = *sterren;
                        palette::combine(Some(&ex.ha), Some(&ex.oiii), None, None, &po)?.image
                    }
                };
                st.stars = None;
            }
            Step::Lrgb {
                l,
                gewicht,
                verzadiging,
                kleurruis,
                chroma_volgt,
            } => {
                if l.trim().is_empty() {
                    return Err(tr!("LRGB: kies een L-bestand").into());
                }
                let lum = load_source(l.trim(), img)?;
                let o = LrgbOptions {
                    lum_weight: *gewicht,
                    saturation: *verzadiging,
                    chroma_noise: *kleurruis,
                    chroma_follows_l: *chroma_volgt,
                    stretch_linear: true,
                };
                let rgb = if img.channels >= 3 {
                    img.clone()
                } else {
                    return Err(tr!("LRGB: het beeld moet een kleurbeeld (RGB) zijn").into());
                };
                out = channels::lrgb(&lum, &rgb, &o)?.image;
                st.stars = None;
            }
            Step::Orientatie {
                draai,
                spiegel_h,
                spiegel_v,
            } => {
                if draai % 90 != 0 {
                    return Err(tr!("Draaien kan in stappen van 90 graden").into());
                }
                out = crate::retouch::orient(img, draai / 90, *spiegel_h, *spiegel_v);
            }
            Step::Retoucheren { vlekken, zacht } => {
                out = crate::retouch::retouch(img, vlekken, *zacht);
            }
            Step::PixelMath {
                formule,
                r,
                g,
                b,
                apart,
                bronnen,
                bereik,
            } => {
                let mut sources = vec![];
                for s in bronnen {
                    let name = s.naam.trim();
                    if name.is_empty() && s.pad.trim().is_empty() {
                        continue;
                    }
                    if !crate::pixelmath::valid_name(name) {
                        return Err(tr!(
                            "PixelMath: {a} kan geen naam van een beeld zijn (letters, cijfers en _, niet T, R, G of B)",
                            a = name
                        ));
                    }
                    if s.pad.trim().is_empty() {
                        return Err(tr!("PixelMath: kies een bestand voor {a}", a = name));
                    }
                    sources.push((name.to_string(), load_source(s.pad.trim(), img)?));
                }
                let formulas = if *apart {
                    vec![r.clone(), g.clone(), b.clone()]
                } else {
                    vec![formule.clone()]
                };
                out = crate::pixelmath::run(img, &sources, &formulas, *bereik)
                    .map_err(|e| format!("PixelMath: {e}"))?;
                // de formule kan alles zijn: de apart gezette sterren passen er niet meer bij
                if out.channels != img.channels {
                    st.stars = None;
                }
            }
            Step::AiModel {
                model,
                rol,
                tegel,
                overlap,
                bereik,
                rekken,
                hoeveelheid,
            } => {
                if model.trim().is_empty() {
                    return Err(tr!(
                        "AI-model: kies eerst een modelbestand (.onnx). Nightgazer levert geen model mee."
                    )
                    .into());
                }
                let result = crate::onnx::run(
                    img,
                    std::path::Path::new(model.trim()),
                    &crate::onnx::Options {
                        tile: *tegel,
                        overlap: *overlap,
                        range: *bereik,
                        stretch: *rekken && st.linear,
                    },
                )?;
                let k = hoeveelheid.clamp(0.0, 1.0);
                out = img.clone();
                for (o, r) in out.data.iter_mut().zip(&result.data) {
                    *o += k * (r - *o);
                }
                if *rol == AiRol::Sterloos {
                    // wat het model weghaalde zijn de sterren; nooit donkerder dan sterloos
                    let mut stars = img.clone();
                    for (s, o) in stars.data.iter_mut().zip(out.data.iter_mut()) {
                        *o = o.min(*s);
                        let d = (*s - *o).max(0.0);
                        *s = if st.linear {
                            d
                        } else {
                            // screen-laag: sterloos + laag·(1 − sterloos) = origineel
                            let room = 1.0 - o.clamp(0.0, 1.0);
                            if room > 1e-6 {
                                (d / room).clamp(0.0, 1.0)
                            } else {
                                0.0
                            }
                        };
                    }
                    st.stars = Some(StarLayer {
                        image: stars,
                        linear: st.linear,
                        blocked: None,
                    });
                    st.info = None;
                }
            }
        }
        if !all_finite(&out.data) {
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

/// Kleinste FWHM (pixels van het beeld dat bewerkt wordt) waarbij deconvolutie zin heeft.
pub const MIN_DECONV_FWHM: f32 = 1.5;

fn hist_params(
    zwart: &[f32; 3],
    midden: &[f32; 3],
    wit: &[f32; 3],
    k: usize,
) -> stretch::StfParams {
    stretch::StfParams {
        shadows: zwart[k].clamp(0.0, 1.0),
        midtones: midden[k].clamp(1e-4, 1.0 - 1e-4),
        highlights: wit[k].clamp(zwart[k] + 1e-4, 1.0),
    }
}

/// De sterrenlaag na een stretch `f` (per pixel): de laag `L` waarmee screen van het
/// gestretchte sterloze beeld precies het gestretchte origineel geeft,
/// `f(S) + L·(1 − f(S)) = f(S + T)`.
fn stretched_star_layer(starless: &Image, stars: &Image, params: &[stretch::StfParams]) -> Image {
    let mut out = stars.clone();
    for c in 0..stars.channels {
        let p = params[c.min(params.len() - 1)];
        let mut a = starless.plane(c).to_vec();
        let mut b: Vec<f32> = a.iter().zip(stars.plane(c)).map(|(s, t)| s + t).collect();
        stretch::apply_stf(&mut a, p);
        stretch::apply_stf(&mut b, p);
        for ((o, a), b) in out.plane_mut(c).iter_mut().zip(&a).zip(&b) {
            *o = if *a < 1.0 - 1e-6 {
                ((b - a) / (1.0 - a)).clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
    }
    out
}

/// Vermenigvuldig de kanalen met de kleurfactoren.
/// Een bronbestand voor "Combineren"/"LRGB" laden: [`CURRENT`] = het beeld zelf; een
/// Bayer-mozaïek wordt gedebayerd (MHC). Op een verkleind voorbeeld (Bewerken) wordt het
/// bestand naar de grootte van het beeld gebracht als de verhouding klopt.
/// Zijn alle waarden eindig? (Parallel, in vaste stukken.)
pub fn all_finite(v: &[f32]) -> bool {
    par::map_ranges(v.len(), par::CHUNK, |r| v[r].iter().all(|x| x.is_finite()))
        .into_iter()
        .all(|b| b)
}

pub fn load_source(path: &str, current: &Image) -> Result<Image, String> {
    if path.trim().eq_ignore_ascii_case(CURRENT) {
        return Ok(current.clone());
    }
    let (img, hdr) = crate::fits::read(path.trim()).map_err(|e| format!("{path}: {e}"))?;
    let img = match (img.channels == 1)
        .then(|| crate::debayer::Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => crate::debayer::debayer(
            &img.data,
            img.width,
            img.height,
            b,
            crate::debayer::Method::Mhc,
        ),
        None => img,
    };
    let (w, h) = (current.width, current.height);
    if (img.width, img.height) == (w, h) || img.width < w {
        return Ok(img);
    }
    // even grote verhouding: verkleinen (vakgemiddelde) naar het voorbeeld
    let fx = img.width as f32 / w as f32;
    let fy = img.height as f32 / h as f32;
    if (fx / fy - 1.0).abs() > 0.02 {
        return Ok(img);
    }
    Ok(channels::resize(&img, w, h))
}

pub fn scale_channels(img: &mut Image, factors: &[f32; 3]) {
    for (c, &k) in factors.iter().enumerate().take(img.channels.min(3)) {
        img.plane_mut(c).iter_mut().for_each(|v| *v *= k);
    }
}

/// Trek de achtergrond (mediaan `meds`) van rood en blauw gelijk met die van groen.
pub fn neutralize_to_green(img: &mut Image, meds: &[f32]) {
    if img.channels < 3 || meds.len() < 3 {
        return;
    }
    for c in [0, 2] {
        let d = meds[1] - meds[c];
        img.plane_mut(c).iter_mut().for_each(|v| *v += d);
    }
}

/// Steunpunten voor de gradiëntstap: de opgegeven punten, of automatisch op `img`.
#[allow(clippy::too_many_arguments)]
pub fn gradient_samples(
    img: &Image,
    punten: &[[f32; 2]],
    automatisch: bool,
    per_rij: usize,
    tolerantie: f32,
    vakgrootte: f32,
) -> Vec<bgspline::Sample> {
    if automatisch || punten.is_empty() {
        bgspline::auto_samples(
            img,
            &bgspline::SampleOptions {
                per_row: per_rij.clamp(4, 40),
                box_size: vakgrootte.clamp(0.003, 0.1),
                tolerance: tolerantie.max(0.1),
                ..Default::default()
            },
        )
    } else {
        punten
            .iter()
            .map(|p| bgspline::Sample {
                x: p[0].clamp(0.0, 1.0),
                y: p[1].clamp(0.0, 1.0),
            })
            .collect()
    }
}

/// Gradiënt met steunpunten: gecorrigeerd beeld (0..1) en de melding met punten en model.
#[allow(clippy::too_many_arguments)]
fn gradient_correct(
    img: &Image,
    punten: &[[f32; 2]],
    automatisch: bool,
    per_rij: usize,
    tolerantie: f32,
    vakgrootte: f32,
    gladheid: f32,
    modus: GradientMode,
) -> Result<(Image, StepInfo), String> {
    let samples = gradient_samples(img, punten, automatisch, per_rij, tolerantie, vakgrootte);
    let (mut out, model) = bgspline::correct(
        img,
        &samples,
        &bgspline::SplineOptions {
            smoothing: gladheid.clamp(0.0, 1.0),
            mode: modus.mode(),
            box_size: vakgrootte.clamp(0.003, 0.1),
        },
    )?;
    out.clamp01();
    Ok((
        out,
        StepInfo::Gradient {
            samples: samples.iter().map(|s| [s.x, s.y]).collect(),
            model,
            automatic: automatisch || punten.is_empty(),
        },
    ))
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
    pub fn apply(&self, img: &Image, st: &mut FlowState, scale: f32) -> Result<Image, String> {
        let linear = st.linear;
        self.apply_masked(img, st, scale, |m| m.build(img, linear, scale))
    }

    /// Als [`Task::apply`], met een eigen maskerbouwer (voor previews). Met een masker op
    /// "Sterren weg" gaan alleen de sterren waar het masker wit is naar de sterrenlaag (de
    /// rest blijft in het beeld); een tweede "Sterren weg" telt zijn sterren bij de laag op.
    /// Met een masker op "Sterren terug" komen de sterren alleen terug waar het masker wit is.
    pub fn apply_masked(
        &self,
        img: &Image,
        st: &mut FlowState,
        scale: f32,
        build: impl FnOnce(&Mask) -> Vec<f32>,
    ) -> Result<Image, String> {
        let removing = matches!(self.step, Step::SterrenWeg { .. });
        let old = if removing { st.stars.take() } else { None };
        let out = self.step.apply(img, st, scale)?;
        let out = match &self.masker {
            Some(m) => {
                let mask = build(m);
                if removing {
                    if let Some(layer) = st.stars.as_mut() {
                        for c in 0..layer.image.channels {
                            for (v, k) in layer.image.plane_mut(c).iter_mut().zip(&mask) {
                                *v *= k.clamp(0.0, 1.0);
                            }
                        }
                    }
                }
                crate::mask::blend_into(img, out, &mask)
            }
            None => out,
        };
        if let (Some(old), Some(new)) = (old, st.stars.as_mut()) {
            let same = (old.image.width, old.image.height, old.image.channels)
                == (new.image.width, new.image.height, new.image.channels);
            if same && old.linear == new.linear && old.blocked.is_none() {
                for (n, o) in new.image.data.iter_mut().zip(&old.image.data) {
                    *n += o;
                }
            }
        }
        Ok(out)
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

    /// Alle stappen op het volle (lineaire) beeld; `progress(i, n, stap)` voor elke stap.
    /// Geeft het beeld en de eindtoestand (lineair of niet, sterren die nog apart staan).
    pub fn run(
        &self,
        img: &Image,
        progress: impl FnMut(usize, usize, &Task),
    ) -> Result<(Image, FlowState), String> {
        self.run_with(img, FlowState::new(true), 1.0, None, progress)
    }

    /// Als `run`, maar met een begintoestand, schaal en een afbreekvlag die tussen de stappen
    /// gecontroleerd wordt.
    pub fn run_with(
        &self,
        img: &Image,
        mut st: FlowState,
        scale: f32,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        mut progress: impl FnMut(usize, usize, &Task),
    ) -> Result<(Image, FlowState), String> {
        let mut cur = img.clone();
        for (i, s) in self.stappen.iter().enumerate() {
            if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed)) {
                return Err(tr!("Afgebroken").into());
            }
            progress(i, self.stappen.len(), s);
            cur = s.apply(&cur, &mut st, scale).map_err(|e| {
                tr!(
                    "Stap {a} ({a2}): {e}",
                    a = i + 1,
                    a2 = s.step.kind().label(),
                    e = e
                )
            })?;
        }
        st.info = None;
        Ok((cur, st))
    }

    /// Voorbeeldwerkstromen (ingebouwd, naast de bewaarde).
    pub fn examples() -> Vec<(&'static str, Workflow)> {
        vec![(
            tr!("Voorbeeld: nevel apart bewerken"),
            Self::from_steps(vec![
                Kind::GradientPunten.default_step(),
                Kind::Deconvolutie.default_step(),
                // sterren eerst weg: NLM op het sterloze beeld, en de sterrendetectie
                // ziet geen gladgestreken ruisvlekjes voor zwakke sterren aan
                Kind::SterrenWeg.default_step(),
                Kind::RuisNlm.default_step(),
                Kind::Stretch.default_step(),
                Step::LokaalContrast {
                    straal: 64,
                    limiet: 1.7,
                    hoeveelheid: 0.4,
                },
                Step::Verzadiging { factor: 1.4 },
                Step::Curven {
                    kanaal: "rgb".into(),
                    punten: vec![[0.0, 0.0], [0.15, 0.1], [1.0, 1.0]],
                },
                Step::SterrenTerug {
                    hoeveelheid: 0.9,
                    menging: StarBlend::Automatisch,
                },
            ]),
        )]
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

    /// Lineair sterrenveld met een gradiënt die geen veelterm is (gloed vanaf één hoek), een
    /// nevel en een paar tientallen sterren.
    fn field() -> Image {
        let n = 160;
        let mut img = Image::new(n, n, 3);
        let mut rng = 12345u64;
        let mut next = || {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (rng >> 33) as f32 / (1u64 << 31) as f32
        };
        let stars: Vec<(f32, f32, f32)> = (0..40)
            .map(|_| {
                (
                    8.0 + next() * (n as f32 - 16.0),
                    8.0 + next() * (n as f32 - 16.0),
                    0.02 + 0.3 * next().powi(2),
                )
            })
            .collect();
        for c in 0..3 {
            let p = img.plane_mut(c);
            for (i, v) in p.iter_mut().enumerate() {
                let (x, y) = ((i % n) as f32 / n as f32, (i / n) as f32 / n as f32);
                let glow = 0.03 * (-(x * x + y * y) * 3.0).exp();
                let neb = 0.02 * (-((x - 0.6).powi(2) + (y - 0.55).powi(2)) / 0.01).exp();
                *v = 0.02 + 0.002 * c as f32 + glow + neb + 0.0008 * gauss(i, c as u64);
            }
            for (x, y, a) in &stars {
                add_gaussian(p, n, n, *x, *y, *a * (1.0 + 0.1 * c as f32), 2.6);
            }
        }
        img
    }

    fn run(steps: &[Step], img: &Image) -> Result<(Image, FlowState), String> {
        Workflow::from_steps(steps.to_vec()).run(img, |_, _, _| {})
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
        let img = field();
        for s in &steps {
            // combineren en LRGB: bronnen = het beeld zelf
            let mut s = s.clone();
            for slot in Slot::ALL {
                s.set_combine_source(slot, CURRENT.into());
            }
            if let Step::Lrgb { l, .. } = &mut s {
                *l = CURRENT.into();
            }
            // AI-model: een proefmodel uit de testgegevens
            if let Step::AiModel { model, .. } = &mut s {
                *model = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/blur_nchw.onnx").into();
            }
            let s = &s;
            let mut st = FlowState::new(s.kind().wants_linear().unwrap_or(true));
            if s.kind() == Kind::SterrenTerug {
                Kind::SterrenWeg
                    .default_step()
                    .apply(&img, &mut st, 2.0)
                    .unwrap();
            }
            let out = s
                .apply(&img, &mut st, 2.0)
                .unwrap_or_else(|e| panic!("{}: {e}", s.summary()));
            let mono = matches!(
                s,
                Step::Dualband {
                    uitvoer: DualbandOut::Ha | DualbandOut::Oiii,
                    ..
                }
            );
            if s.kind() != Kind::Bijsnijden && !mono {
                assert_eq!(out.data.len(), img.data.len(), "{}", s.summary());
            }
        }
    }

    #[test]
    fn combine_steps_read_files_and_report_errors() {
        let tmp = tempfile::tempdir().unwrap();
        let (w, h) = (240, 120);
        let ([ha, oiii, sii], c) = crate::palette::tests::emission_scene(w, h);
        let write = |name: &str, img: &Image| {
            let p = tmp.path().join(name);
            crate::fits::write(&p, img, None).unwrap();
            p.display().to_string()
        };
        let (po, ps) = (write("oiii.fits", &oiii), write("sii.fits", &sii));
        // Hα is het beeld in Bewerken, OIII en SII komen uit bestanden
        let mut step = Kind::Combineren.default_step();
        step.set_combine_source(Slot::Ha, CURRENT.into());
        step.set_combine_source(Slot::Oiii, po.clone());
        step.set_combine_source(Slot::Sii, ps);
        let mut st = FlowState::new(true);
        let out = step.apply(&ha, &mut st, 1.0).unwrap();
        assert_eq!(out.channels, 3);
        assert!(st.linear);
        // SHO: het Hα-gebied is groen
        let v: Vec<f32> = (0..3).map(|k| out.get(c[0].0, c[0].1, k)).collect();
        assert!(v[1] > v[0] && v[1] > v[2], "{v:?}");
        // op een verkleind voorbeeld (half formaat) worden de bestanden mee verkleind
        let small = channels::resize(&ha, w / 2, h / 2);
        let out = step.apply(&small, &mut FlowState::new(true), 2.0).unwrap();
        assert_eq!((out.width, out.height), (w / 2, h / 2));
        // SII weg: fout die zegt wat er mist
        step.set_combine_source(Slot::Sii, String::new());
        let e = step.apply(&ha, &mut FlowState::new(true), 1.0).unwrap_err();
        assert!(e.contains("SII"), "{e}");
        // ander formaat zonder uitlijnen: fout
        let other = write("klein.fits", &channels::resize(&oiii, w / 2, h / 2));
        let mut s2 = Kind::Combineren.default_step();
        s2.set_combine_source(Slot::Ha, CURRENT.into());
        s2.set_combine_source(Slot::Oiii, other);
        s2.set_combine_source(Slot::Sii, po);
        assert!(s2.apply(&ha, &mut FlowState::new(true), 1.0).is_err());
        // JSON heen en terug
        let wf = Workflow::from_steps(vec![step.clone(), Kind::Dualband.default_step()]);
        assert_eq!(Workflow::from_json(&wf.to_json()).unwrap(), wf);
        // LRGB op een mono-beeld: fout; zonder L-bestand: fout
        let mut l = Kind::Lrgb.default_step();
        assert!(l.apply(&field(), &mut FlowState::new(false), 1.0).is_err());
        if let Step::Lrgb { l: path, .. } = &mut l {
            *path = CURRENT.into();
        }
        assert!(l.apply(&ha, &mut FlowState::new(false), 1.0).is_err());
        let mut st = FlowState::new(true);
        l.apply(&field(), &mut st, 1.0).unwrap();
        assert!(!st.linear);
    }

    #[test]
    fn every_kind_has_a_unique_key_and_a_default_first() {
        let mut keys: Vec<_> = Kind::ALL.iter().map(|k| k.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), Kind::ALL.len());
        for k in Kind::ALL {
            assert_eq!(k.default_step().kind(), k);
            let j = serde_json::to_value(k.default_step()).unwrap();
            assert_eq!(j["stap"], k.key(), "{k:?}");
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
        let (out, st) = wf.run(&sample(), |_, _, _| {}).unwrap();
        assert!(!st.linear);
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
    fn old_mmt_noise_key_still_loads_and_new_steps_accept_missing_optionals() {
        // "ruis" blijft de MMT-stap, ook al heet hij nu "Ruis (MMT)"
        let old = r#"{"versie":2,"stappen":[{"stap":"ruis","drempels":[3,2],"sterkte":0.9,"kleurruis":true}]}"#;
        let wf = Workflow::from_json(old).unwrap();
        assert_eq!(wf.stappen[0].step.kind(), Kind::Ruis);
        let j = r#"{"versie":2,"stappen":[
            {"stap":"gradient-punten","automatisch":true,"per_rij":16,"tolerantie":2,"vakgrootte":0.02,"gladheid":0.25},
            {"stap":"kleurkalibratie","factoren":[1.1,1,0.9],"neutraal":true},
            {"stap":"sterren-terug","hoeveelheid":1,"menging":"screen"}]}"#;
        let wf = Workflow::from_json(j).unwrap();
        match &wf.stappen[0].step {
            Step::GradientPunten { punten, modus, .. } => {
                assert!(punten.is_empty());
                assert_eq!(*modus, GradientMode::Aftrekken);
            }
            s => panic!("{s:?}"),
        }
        match &wf.stappen[1].step {
            Step::Kleurkalibratie { wit, wit_bv, .. } => {
                assert_eq!(*wit, WhiteRef::Zon);
                assert!((wit_bv - 0.65).abs() < 1e-6);
            }
            s => panic!("{s:?}"),
        }
        assert!(wf.stappen[1].step.is_measured());
        assert!(!Kind::Kleurkalibratie.default_step().is_measured());
        assert!(Kind::Kleurkalibratie
            .default_step()
            .summary()
            .contains("nog niet gemeten"));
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
        let t = Task::new(
            Step::Histogram {
                zwart: [0.0; 3],
                midden: [0.2; 3],
                wit: [1.0; 3],
            },
            Some(m),
        );
        let out = t.apply(&img, &mut FlowState::new(true), 1.0).unwrap();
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
        let out = st.apply(&img, &mut FlowState::new(true), 1.0).unwrap();
        let mut want = img.plane(1).to_vec();
        stretch::apply_stf(&mut want, params[1]);
        assert!((out.plane(1)[100] - want[100]).abs() < 1e-5);
    }

    #[test]
    fn run_can_be_cancelled() {
        let wf = Workflow::from_steps(vec![Kind::Stretch.default_step()]);
        let c = std::sync::atomic::AtomicBool::new(true);
        assert!(wf
            .run_with(&sample(), FlowState::new(true), 1.0, Some(&c), |_, _, _| {})
            .is_err());
    }

    fn max_diff(a: &Image, b: &Image) -> f32 {
        a.data
            .iter()
            .zip(&b.data)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn stars_out_and_back_in_linear_is_exact() {
        let img = field();
        let (out, st) = run(
            &[
                Kind::SterrenWeg.default_step(),
                Step::SterrenTerug {
                    hoeveelheid: 1.0,
                    menging: StarBlend::Automatisch,
                },
            ],
            &img,
        )
        .unwrap();
        assert!(st.stars.is_none() && st.linear);
        assert!(max_diff(&out, &img) < 1e-5, "{}", max_diff(&out, &img));
        // het sterloze beeld heeft echt minder sterren
        let mut st = FlowState::new(true);
        let starless = Kind::SterrenWeg
            .default_step()
            .apply(&img, &mut st, 1.0)
            .unwrap();
        assert!(matches!(st.info, Some(StepInfo::Starless { count }) if count >= 20));
        let peak = |im: &Image| im.plane(1).iter().cloned().fold(0.0, f32::max);
        assert!(peak(&starless) < 0.5 * peak(&img));
    }

    #[test]
    fn stars_follow_an_auto_stretch_and_edits_stay_on_the_nebula() {
        let img = field();
        // weg → stretch → curve (alleen op de nevel) → terug
        let mut st = FlowState::new(true);
        let s = Kind::SterrenWeg
            .default_step()
            .apply(&img, &mut st, 1.0)
            .unwrap();
        let stretch = Kind::Stretch.default_step();
        let params = stretch.pointwise_stf(&s).unwrap();
        let s2 = stretch.apply(&s, &mut st, 1.0).unwrap();
        assert!(!st.linear);
        let layer = st.stars.as_ref().unwrap();
        assert!(!layer.linear && layer.blocked.is_none());
        let back = Kind::SterrenTerug
            .default_step()
            .apply(&s2, &mut st.clone(), 1.0)
            .unwrap();
        // zonder bewerking ertussen: gelijk aan dezelfde stretch op het origineel
        let mut want = img.clone();
        for (c, p) in params.iter().enumerate() {
            stretch::apply_stf(want.plane_mut(c), *p);
        }
        assert!(max_diff(&back, &want) < 1e-4, "{}", max_diff(&back, &want));
        // met een curve ertussen blijven de sterren even helder, de achtergrond wordt donkerder
        let curve = Step::Curven {
            kanaal: "rgb".into(),
            punten: vec![[0.0, 0.0], [0.3, 0.1], [1.0, 1.0]],
        };
        let s3 = curve.apply(&s2, &mut st, 1.0).unwrap();
        let edited = Kind::SterrenTerug
            .default_step()
            .apply(&s3, &mut st, 1.0)
            .unwrap();
        let star_px = want
            .plane(1)
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        assert!((edited.plane(1)[star_px] - want.plane(1)[star_px]).abs() < 0.05);
        assert!(stats::median(edited.plane(1)) < stats::median(want.plane(1)) - 0.02);
    }

    #[test]
    fn masked_stretch_after_linear_star_removal_gives_a_clear_error() {
        let img = field();
        let err = run(
            &[
                Kind::SterrenWeg.default_step(),
                Kind::Stretch.presets()[1].1.clone(),
                Kind::SterrenTerug.default_step(),
            ],
            &img,
        )
        .unwrap_err();
        assert!(err.contains("Sterren terug kan niet"), "{err}");
        assert!(err.contains("Masked"), "{err}");
        // zonder eerdere "Sterren weg"
        let err = run(&[Kind::SterrenTerug.default_step()], &img).unwrap_err();
        assert!(err.contains("geen sterren apart"), "{err}");
    }

    #[test]
    fn crop_between_removal_and_restore_crops_the_stars_too() {
        let img = field();
        let crop = Step::Bijsnijden {
            links: 0.1,
            boven: 0.05,
            rechts: 0.0,
            onder: 0.2,
        };
        let (out, _) = run(
            &[
                Kind::SterrenWeg.default_step(),
                crop.clone(),
                Kind::SterrenTerug.default_step(),
            ],
            &img,
        )
        .unwrap();
        let want = crop.apply(&img, &mut FlowState::new(true), 1.0).unwrap();
        assert_eq!((out.width, out.height), (want.width, want.height));
        assert!(max_diff(&out, &want) < 1e-5);
    }

    #[test]
    fn mask_on_star_removal_keeps_masked_stars_in_the_image() {
        let img = field();
        let mut m = crate::mask::MaskType::Bereik.default_mask();
        // een bereik dat niets raakt: masker overal zwart
        if let crate::mask::MaskKind::Bereik {
            laag,
            hoog,
            zachtheid,
            vervagen,
        } = &mut m.soort
        {
            *laag = 0.99;
            *hoog = 1.0;
            *zachtheid = 0.0;
            *vervagen = 0.0;
        }
        let t = Task::new(Kind::SterrenWeg.default_step(), Some(m));
        let mut st = FlowState::new(true);
        let out = t.apply(&img, &mut st, 1.0).unwrap();
        assert!(max_diff(&out, &img) < 1e-6);
        let layer = &st.stars.as_ref().unwrap().image;
        assert!(layer.data.iter().all(|v| v.abs() < 1e-6));
    }

    #[test]
    fn deconvolution_passes_through_when_the_preview_psf_is_too_small() {
        let img = field();
        let manual = Kind::Deconvolutie.presets()[3].1.clone();
        let mut st = FlowState::new(true);
        let out = manual.apply(&img, &mut st, 4.0).unwrap();
        assert_eq!(out, img);
        assert!(matches!(st.info, Some(StepInfo::Psf { skipped: true, .. })));
        let mut st = FlowState::new(true);
        let out = manual.apply(&img, &mut st, 1.0).unwrap();
        assert!(matches!(
            st.info,
            Some(StepInfo::Psf { skipped: false, .. })
        ));
        assert!(max_diff(&out, &img) > 1e-3);
        // automatisch: de PSF wordt aan de sterren gemeten
        let mut st = FlowState::new(true);
        Kind::Deconvolutie
            .default_step()
            .apply(&img, &mut st, 1.0)
            .unwrap();
        match st.info {
            Some(StepInfo::Psf {
                fwhm,
                stars,
                measured,
                ..
            }) => {
                assert!(measured && stars >= 3, "{stars}");
                assert!((fwhm - 2.6).abs() < 0.6, "{fwhm}");
            }
            i => panic!("{i:?}"),
        }
    }

    #[test]
    fn nlm_scales_its_search_window_and_follows_the_linear_state() {
        let img = field();
        let step = Kind::RuisNlm.default_step();
        let mut st = FlowState::new(true);
        let a = step.apply(&img, &mut st, 1.0).unwrap();
        assert!(matches!(st.info, Some(StepInfo::Nlm { search: 8, .. })));
        let mut st = FlowState::new(true);
        step.apply(&img, &mut st, 4.0).unwrap();
        assert!(matches!(
            st.info,
            Some(StepInfo::Nlm {
                search: 2,
                patch: 1,
                ..
            })
        ));
        let mut st = FlowState::new(false);
        let b = step.apply(&img, &mut st, 1.0).unwrap();
        assert!(max_diff(&a, &b) > 0.0);
    }

    #[test]
    fn colour_calibration_multiplies_and_neutralises() {
        let img = field();
        let step = Step::Kleurkalibratie {
            factoren: [1.2, 1.0, 0.8],
            sterren: 30,
            gekoppeld: 35,
            spreiding: [0.03, 0.02],
            wit: WhiteRef::Zon,
            wit_bv: 0.65,
            wit_rv: -0.17,
            neutraal: true,
        };
        let out = step.apply(&img, &mut FlowState::new(true), 1.0).unwrap();
        let med: Vec<f32> = (0..3).map(|c| stats::median(out.plane(c))).collect();
        assert!((med[0] - med[1]).abs() < 1e-4 && (med[2] - med[1]).abs() < 1e-4);
        // sterren: verhouding volgt de factoren
        let i = img
            .plane(1)
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        let ratio = (out.plane(0)[i] - med[0]) / (img.plane(0)[i] - stats::median(img.plane(0)));
        assert!((ratio - 1.2).abs() < 0.02, "{ratio}");
        // ongemeten en zonder neutraal: verandert niets
        let k = Step::Kleurkalibratie {
            factoren: [1.0; 3],
            sterren: 0,
            gekoppeld: 0,
            spreiding: [0.0; 2],
            wit: WhiteRef::Zon,
            wit_bv: 0.65,
            wit_rv: -0.17,
            neutraal: false,
        };
        let out = k.apply(&img, &mut FlowState::new(true), 1.0).unwrap();
        assert!(max_diff(&out, &img) < 1e-6);
    }

    #[test]
    fn gradient_with_sample_points_flattens_a_corner_glow() {
        let img = field();
        let flat = |im: &Image| {
            // verschil tussen de achtergrond linksboven en rechtsonder
            let n = im.width;
            let p = im.plane(1);
            let box_med = |x0: usize, y0: usize| {
                let mut v = vec![];
                for y in y0..y0 + 12 {
                    for x in x0..x0 + 12 {
                        v.push(p[y * n + x]);
                    }
                }
                stats::median(&v)
            };
            (box_med(2, 2) - box_med(n - 14, n - 14)).abs()
        };
        let mut st = FlowState::new(true);
        let out = Kind::GradientPunten
            .default_step()
            .apply(&img, &mut st, 1.0)
            .unwrap();
        assert!(
            flat(&out) < 0.3 * flat(&img),
            "{} {}",
            flat(&out),
            flat(&img)
        );
        let Some(StepInfo::Gradient {
            samples,
            model,
            automatic,
        }) = st.info
        else {
            panic!()
        };
        assert!(automatic && samples.len() > 20);
        assert_eq!((model.width, model.height), (img.width, img.height));
        // handmatige punten: precies die worden gebruikt
        let pick: Vec<[f32; 2]> = samples
            .iter()
            .step_by((samples.len() / 12).max(1))
            .take(12)
            .copied()
            .collect();
        let manual = Step::GradientPunten {
            punten: pick,
            automatisch: false,
            per_rij: 16,
            tolerantie: 2.0,
            vakgrootte: 0.02,
            gladheid: 0.25,
            modus: GradientMode::Aftrekken,
        };
        let mut st = FlowState::new(true);
        manual.apply(&img, &mut st, 1.0).unwrap();
        assert!(
            matches!(st.info, Some(StepInfo::Gradient { ref samples, automatic: false, .. }) if samples.len() == 12)
        );
        assert!(manual.summary().contains("12"));
    }

    #[test]
    fn example_workflow_runs_and_restores_the_stars() {
        let img = field();
        for (name, wf) in Workflow::examples() {
            let (out, st) = wf
                .run(&img, |_, _, _| {})
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(!st.linear && st.stars.is_none(), "{name}");
            assert_eq!(out.data.len(), img.data.len());
        }
    }
}
