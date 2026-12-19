# Algoritmen en bronnen

Nightgazer bevat geen code van PixInsight en geen code van Siril (GPL). Elke stap is zelf
geschreven op basis van gepubliceerde artikelen, boeken of openbare tutorials. Waar een
PixInsight-tutorial de werkwijze beschrijft, volgt Nightgazer die werkwijze met een eigen
implementatie; de naam van PixInsight-processen wordt alleen genoemd om te laten zien welke
werkwijze bedoeld is. Het uiterlijk van PixInsight wordt niet nagebootst.

| Stap | Module | Methode en bron |
|---|---|---|
| Zon, maan, schemering, hoogte | `core::ephem` | J. Meeus, *Astronomical Algorithms* (2e druk, 1998). Getest tegen PyEphem. |
| FITS lezen en schrijven | `imaging::fits` | IAU FITS Working Group, *Definition of the FITS Standard* 4.0 (2016). |
| Canon CR2 lezen | `imaging::cr2` | Adobe, *TIFF 6.0* (1992); ITU-T T.81 (ISO/IEC 10918-1), annex H (lossless JPEG); L. Clévy, *Understanding what is stored in a Canon RAW .CR2 file* (2016) voor de slices en SensorInfo. Geen code van dcraw, LibRaw of rawloader gebruikt. |
| Nacht sorteren en masterbibliotheek | `imaging::session` | Eigen werk: soort uit `IMAGETYP` (NINA) of de naam, groeperen op ISO, belichting en formaat. |
| Robuuste statistiek | `imaging::stats`, `pcc` | Mediaan, MAD en Qn (P. Rousseeuw & C. Croux, *Alternatives to the median absolute deviation*, JASA 1993). |
| Masters, Winsorized sigma-clipping | `imaging::calibrate`, `integrate` | V. Peris, *Master Calibration Frames* (PixInsight-tutorial); winsorisatie naar P. Huber, *Robust Statistics* (1981). |
| Dark-optimalisatie | `imaging::calibrate` | Eigen schatter: schaalfactor k met kleinste kwadraten op de fijnste schaal (pixel min het gemiddelde van zijn buren van dezelfde kleur), zodat de fijne ruis minimaal is. |
| Debayeren | `imaging::debayer` | H. Malvar, L. He, R. Cutler, *High-quality linear interpolation for demosaicing of Bayer-patterned color images* (ICASSP 2004); bilineair; superpixel. |
| Defecte lijnen en banding | `imaging::lines` | Naar de beschrijving van V. Peris' LinearDefectDetection en LinearPatternSubtraction; eigen implementatie. |
| Sterren vinden | `imaging::stars` | Zwaartepunt en tweede momenten zoals gangbaar sinds P. Stetson, *DAOPHOT* (PASP 99, 1987) en E. Bertin & S. Arnouts, *SExtractor* (A&AS 117, 1996). Een detectie waarvan het Gaussische venster niet convergeert (uitgebreide nevel- of sterrenstelselkern) telt niet als ster. |
| HDR-samenvoeging | `imaging::compose` | Klassieke samenvoeging van belichtingsreeksen (P. Debevec & J. Malik, *Recovering High Dynamic Range Radiance Maps from Photographs*, SIGGRAPH 1997), op lineaire sensordata zonder responscurve: verhouding uit de mediaan van (L − achtergrond)/(K − achtergrond) in niet-verzadigde pixels, gewicht met een smoothstep tussen 60 en 90 % van de verzadiging, verbreed en vervaagd tegen naden. Eigen implementatie. |
| Automatische nacht | `imaging::night`, `core::mail` | Eigen werk: nieuwste nachtmap kiezen, per object stapelen en afwerken, merkbestand tegen dubbel werk. E-mail via SMTP (RFC 5321) met STARTTLS of TLS (crate `lettre`); wachtwoord op Windows met DPAPI (`CryptProtectData`). |
| Registratie | `imaging::register` | Vierhoek-descriptoren naar J. Conejero's StarAlignment-tutorial en D. Lang e.a., *Astrometry.net* (AJ 139, 2010), met RANSAC (Fischler & Bolles 1981) en een affiene kleinste-kwadratenfit. |
| Stapelen | `imaging::stack`, `integrate` | Additieve normalisatie, gewicht 1/σ², Winsorized sigma-clipping; bicubische interpolatie (Keys 1981). |
| Cosmetische correctie | `imaging::cosmetic` | Defecte pixels uit master dark en flat zoals beschreven in S. B. Howell, *Handbook of CCD Astronomy* (2e druk, 2006); residu ten opzichte van de mediaan van gelijkkleurige buren, σ uit de MAD (Rousseeuw & Croux 1993). Sterrentoets op de directe buren en vervangen door de mediaan zijn eigen ontwerp (zie de moduledocumentatie). |
| Lokale normalisatie | `imaging::localnorm` | Ruimtelijk variërend verband tussen beeld en referentie, `ref ≈ a(x,y)·beeld + b(x,y)`, met een glad verlopende achtergrond zoals bij beeldaftrekking in C. Alard & R. H. Lupton, *A Method for Optimal Image Subtraction* (ApJ 503, 1998). Per vak asymmetrisch geclipt verschil met een vlakfit; schaal uit de apertuurflux van losse sterren met een lokaal lineaire, gewogen fit (W. S. Cleveland, JASA 74, 1979); bicubisch (Keys 1981) geïnterpoleerd. |
| Drizzle | `imaging::drizzle` | A. S. Fruchter & R. N. Hook, *Drizzle: A Method for the Linear Reconstruction of Undersampled Images* (PASP 114, 2002); afwijzen via "blot" en de driz_cr-drempel uit A. M. Koekemoer e.a., *MultiDrizzle* (HST Calibration Workshop 2002). Overlap van druppel en pixel met Sutherland–Hodgman-knippen (CACM 17, 1974) en de schoenveterformule. Bayer-drizzle: dezelfde formule per filterkleur. |
| Achtergrondmodel | `imaging::background` | Raster van robuuste medianen, sterren en nevel weggeclipt, 2D-polynoom (graad 1 tot 4) met kleinste kwadraten. |
| Gradiëntcorrectie | `imaging::gradient` | V. Peris, *Multiscale Gradient Correction* (2020). |
| Ruis en verscherpen | `imaging::mmt` | J.-L. Starck, F. Murtagh, J. Fadili, *Sparse Image and Signal Processing* (2010): multiscale median transform; werkwijze uit de MMT-tutorials van A. Conejero. |
| Fotometrische kleurkalibratie | `imaging::pcc`, `core::apass` | Werkwijze uit V. Peris & J. Conejero, PCC-tutorial; APASS DR9 (Henden e.a. 2016) via VizieR (CDS). Witreferentie: de zon (G2V) of een eigen B−V en r′−V. Een "gemiddeld spiraalstelsel" is weggelaten omdat we er geen controleerbare gepubliceerde waarde voor vonden. In Bewerken wordt één keer gemeten en bewaart de stap alleen de factoren. |
| Gradiënt met steunpunten | `imaging::bgspline` | Thin-plate spline: J. Duchon, *Splines minimizing rotation-invariant semi-norms in Sobolev spaces* (1977); gladmakende variant: G. Wahba, *Spline Models for Observational Data* (1990), hfst. 2. Meetvakken met asymmetrische sigma-clipping, automatische keuze van lege hemel en het rooster met bilineaire interpolatie zijn eigen keuzes (zie de moduledocumentatie). |
| Deconvolutie | `imaging::deconv` | PSF: elliptisch Moffatprofiel (A. F. J. Moffat, A&A 3, 1969) gepast met Levenberg–Marquardt (Levenberg 1944; Marquardt 1963). Richardson–Lucy (W. H. Richardson, JOSA 62, 1972; L. B. Lucy, AJ 79, 1974) met ruisdemping naar R. L. White (SPIE 2198, 1994) en totale-variatieregularisatie naar N. Dey e.a. (Microsc. Res. Tech. 69, 2006). Sterbescherming en kleurverdeling zijn eigen ontwerp. |
| Ruis (NLM) | `imaging::nlm` | Non-local means: A. Buades, B. Coll & J.-M. Morel (CVPR 2005; IPOL 2011); snelle berekening per verschuiving: J. Darbon e.a. (ISBI 2008). Ruisstabilisatie: F. J. Anscombe (Biometrika 35, 1948), gegeneraliseerd voor Poisson–Gauss (Starck, Murtagh & Bijaoui 1998), zuivere inverse naar M. Mäkitalo & A. Foi (IEEE TIP 22, 2013). |
| Sterren weg en terug | `imaging::starless`, `imaging::workflow` | Sterren vinden zoals bij *Sterren vinden*; zwakke sterren uit de fijne à-trous-waveletlagen (Starck & Murtagh, *Astronomical Image and Data Analysis*, 2006); gaten vullen met harmonische interpolatie (diffusie-idee van M. Bertalmío e.a., SIGGRAPH 2000) op een pull/push-piramide (S. J. Gortler e.a., *The Lumigraph*, SIGGRAPH 1996). Terugzetten: optellen (lineair) of screen `1 − (1−a)(1−b)`. Na een stretch f per pixel wordt de laag `(f(S+T) − f(S)) / (1 − f(S))`, zodat screen precies `f(S+T)` teruggeeft: eigen afleiding. Geen neuraal netwerk. |
| Automatische stretch | `imaging::stretch` | Midtones transfer function `MTF(m,x) = (m−1)x / ((2m−1)x − m)`, zwartpunt een paar MAD onder de mediaan, achtergrond naar een vast doel. |
| Generalized hyperbolic stretch | `imaging::stretch` | Formules zoals gepubliceerd door M. Cranfield en D. Payne (ghsastro.co.uk). |
| Masked stretch, HDR, deringing | `imaging::hdr` | Werkwijze uit V. Peris' NGC 7023-tutorial; CLAHE naar K. Zuiderveld, *Graphics Gems IV* (1994). |
| Hα + RGB | `imaging::narrowband` | Werkwijze uit V. Peris' narrowband-tutorial; CIE L\*a\*b\* (D65). |
| Zoekcatalogus | `core::catalog` | OpenNGC © 2017 Mattia Verga, CC-BY-SA 4.0 (github.com/mattiaverga/OpenNGC), via het pakket pyongc; uittreksel gemaakt met `tools/make_search_catalog.py`. Het bestand `data/zoekcatalogus.json` valt onder dezelfde licentie. Online namen opzoeken: CDS Sesame (Simbad, NED, VizieR). |
| Score en nachtplan | `core::plan` | Eigen weging (zie *Doelen* in tabbladen.md); verdeling: eerst wie het eerst ondergaat, met een eerlijk deel per doel. |
| Curven, sterren kleiner, bijsnijden | `imaging::finish` | Monotone kubische interpolatie: F. N. Fritsch & R. E. Carlson, SIAM J. Numer. Anal. 17 (1980). Sterren kleiner: grijswaarden-erosie (J. Serra, *Image Analysis and Mathematical Morphology*, 1982) onder een sterrenmasker uit de fijne MMT-lagen. |
| Collimatiemeting | `imaging::collimation` | Eigen methode: verschil tussen het midden van de buitenrand van de donut en het midden van de schaduw. |

Heb je een bron die beter of preciezer is, of zie je een fout in een formule, open dan een
issue.
