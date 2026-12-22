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
| Filters per nacht | `imaging::session`, `imaging::channels` | Eigen werk: `FILTER` uit de header, schrijfwijzen gelijkgetrokken (kleine letters, leestekens en bandbreedte weg, synoniemen); lights en flats per filter gegroepeerd, darks en bias gedeeld. Masters per filter op één referentie met dezelfde registratie als bij het stapelen; referentie L, anders Hα, anders de hoogste sterscore (aantal / FWHM²). Gemeenschappelijk deel: gretig de rand met het grootste aandeel ongeldige pixels weghalen. |
| Plate solving | `solve::solver`, `solve::quad` | Eigen ontwerp, zie *Plate solving* hieronder. Vierhoek-codes naar D. Lang, D. W. Hogg, K. Mierle, M. Blanton & S. Roweis, *Astrometry.net: Blind astrometric calibration of arbitrary astronomical images* (AJ 139, 1782, 2010); geometrische hashing naar Y. Lamdan & H. J. Wolfson (ICCV 1988); toetsen van hypothesen met een Poissonkans; kleinste kwadraten. Geen code van astrometry.net, ASTAP, PlateSolve of NINA gebruikt of bekeken. |
| WCS en projecties | `solve::wcs` | E. W. Greisen & M. R. Calabretta, *Representations of world coordinates in FITS* (A&A 395, 1061, 2002); M. R. Calabretta & E. W. Greisen, *Representations of celestial coordinates in FITS* (A&A 395, 1077, 2002): TAN-projectie, CD-matrix. Stereografische projectie (hoekgetrouw) voor de vakken: J. P. Snyder, *Map Projections — A Working Manual* (USGS 1395, 1987). |
| J2000 ↔ JNow | `solve::coords`, `core::ephem` | Precessie IAU 1976 en nutatie (4 grootste termen) en jaarlijkse aberratie naar Meeus hfst. 21–23; getest tegen Meeus' voorbeelden 21.b en 23.a. Omgekeerd iteratief. |
| Sterrencatalogus | `solve::catfile`, `tools/make_star_catalog.py` | Big Sky Catalog 0.4.1 (S. Berardi, MIT) uit Hipparcos/Tycho-1 (ESA 1997) en Tycho-2 (E. Høg e.a., A&A 355, L27, 2000). Eigen binair formaat met declinatiebanden en RA-cellen van ≈ 1°; eigenbeweging lineair naar de epoche van de opname. |
| Hemelachtergrond voor combineren | `imaging::channels::sky_level` | Eigen schatter: alleen de onderste helft van de hemelverdeling (nevel en sterren tellen alleen op). Start bij het 5e percentiel en herhaal `m ← gemiddelde van [m − 3σ, m] + 0,7912·σ`, met σ de pixelruis op de fijnste schaal; 0,7912 is minus het gemiddelde van een standaardnormale verdeling afgekapt op [−3, 0] (formule voor de afgekapte normale verdeling, zie N. L. Johnson, S. Kotz & N. Balakrishnan, *Continuous Univariate Distributions*, deel 1, 2e druk 1994, hfst. 13). |
| Kanalen combineren (RGB) | `imaging::channels` | Achtergrond gelijk: verschuiven naar de achtergrond van het referentiekanaal. Lineaire fit: Deming-regressie (W. E. Deming, *Statistical Adjustment of Data*, 1943), die ruis in beide kanalen meeneemt, met δ = σ²(ref) / σ²(kanaal) uit de fijne ruis; twee rondes 3σ-clipping van de residuen, sterkernen boven een drempel weggelaten. |
| LRGB | `imaging::channels` | CIE L\*a\*b\* (CIE 15:2004, D65, lineaire sRGB-primairen): L\* uit Y = L, a\*/b\* uit RGB; kleurruis: Gaussisch vervagen van alleen a\* en b\* (σ = 0,5 + 4·sterkte px); chroma geschaald met L\*nieuw / L\*oud (begrensd 0,5..2). Lineaire invoer eerst automatisch gestretcht (MTF zoals bij *Automatische stretch*). |
| Smalbandpaletten | `imaging::palette` | SHO-toewijzing zoals bij de Hubble-opname van de Adelaarsnevel (J. Hester & P. Scowen, NASA/STScI 1995); HOO, HSO en OSH zijn permutaties. Signaalbalans (eigen keuze): per bron het 95e percentiel van de pixels boven 3σ buiten een sterrenmasker (straal max(4, 3·FWHM)), daarop geschaald; sokkel 0,02 + 5σ van de ruisigste genormaliseerde bron, en delen door het maximum als dat boven 1 komt. Geen Foraxx: de gepubliceerde formule kon niet met zekerheid worden vastgesteld. |
| Groen en magenta | `imaging::palette::adjust_hues` | Kleurtoon in CIE LCh(ab) (CIE 15:2004): h = atan2(b\*, a\*), C = √(a\*² + b\*²). Venster cos² rond 136° (groen) en 328° (magenta) met een halve breedte van 50°; *groen minder* en *magenta minder* schalen C, *groen → goud* draait h tot 50° richting geel. Het venster en de hoeken zijn eigen keuzes. |
| Natuurlijke sterkleuren | `imaging::palette` | Sterren uit elke bron met *Sterren weg* (`imaging::starless`); palet op de sterloze bronnen; sterhelderheid = gemiddelde van de sterrenlagen; kleur uit de RGB-sterrenlaag (σ = 1 px vervaagd, alleen boven 3× de ruis, verhouding begrensd 0,2..3), anders wit; terug met optellen (lineair) of screen. Eigen ontwerp. |
| Dualband op een kleurencamera | `imaging::dualband` | Lineair mengmodel `[R, G, B] = M · [Hα, OIII] + achtergrond`, per pixel opgelost met gewogen kleinste kwadraten, W = diag(1/σ²) per kanaal (zie bv. C. L. Lawson & R. J. Hanson, *Solving Least Squares Problems*, 1974). De standaardmatrix is een benadering voor een gewone kleurensensor, geen gemeten waarde. Mozaïekpad: superpixel (elk 2×2-blok één pixel, G gemiddeld). |
| Veldvervorming bij uitlijnen | `imaging::register::Distortion` | Polynoom van de derde graad (10 termen per as) op de restfout van de affiene transformatie, in genormaliseerde coördinaten, kleinste kwadraten met één ronde 3σ-verwerping; de gebruikelijke vorm voor optische vervorming (vgl. de SIP-conventie: D. L. Shupe e.a., ASP Conf. Ser. 347, 491, 2005). Eigen aannameregel: alleen gebruiken bij ≥ 30 sterren en als de restfout ≥ 20% en ≥ 0,05 px daalt. |
| Verwerping: lineaire fit | `imaging::integrate` | Per pixel een rechte door de gesorteerde waarden tegen hun rangnummer (kleinste kwadraten); afkappen op `laag`/`hoog` × de gemiddelde absolute afwijking van die lijn, herhaald tot er niets meer afvalt. Het idee (gesorteerde waarden volgen bij goede data een lijn) is algemeen bekend uit de orde-statistiek; de uitwerking is eigen. |
| Verwerping: ESD-toets | `imaging::integrate` | Generalized ESD: B. Rosner, *Percentage Points for a Generalized ESD Many-Outlier Procedure*, Technometrics 25 (2), 165, 1983. Kritieke waarden `λᵢ` uit de t-verdeling; kwantielen van t met de reeks van Cornish en Fisher (M. Abramowitz & I. A. Stegun, *Handbook of Mathematical Functions*, 26.7.5) en van de normale verdeling met de benadering van P. J. Acklam (2003). De `λᵢ` worden per aantal subs één keer berekend en bewaard. |
| Subs keuren | `imaging::subframes` | FWHM en rondheid uit de tweede momenten van elke ster (`imaging::stars`), eccentriciteit `√(1 − (b/a)²)`; ruis uit de mediaan van absolute afwijkingen. Regels als verhouding tot de mediaan van de nacht (eigen keuze van grenzen). |
| Tilt en veldkromming | `imaging::subframes` | Model `FWHM = a + b·x + c·y + d·r²` door de sterren met kleinste kwadraten, één keer afkappen op 3 σ en opnieuw passen; tilt = helling × beeldmaat / FWHM in het midden, kromming = `d` / FWHM in het midden (r² = 1 in de hoek). Eigen uitwerking. |
| Belichtingsadvies | `imaging::exposure` | Uitleesruis uit het verschil van twee bias-opnamen (`σ_r = σ(B1 − B2)/√2`, robuust via de MAD). Ruis van de hemel uit een light: `σ_L² = σ_r² + S·t`, dus `S = (σ_L² − σ_r²)/t` per seconde. Het verlies aan signaal/ruis bij sublengte `t` tegenover oneindig lange subs is `√(1 + σ_r²/(S·t)) − 1`; voor een toegestaan verlies `ε` volgt `t = σ_r²/(S·((1+ε)² − 1))` (5%, 10% en 2%). Alles in dezelfde eenheid (ADU), de gain is niet nodig. Vast patroon in de light telt mee als hemel, wat het advies iets te kort kan maken. Bronnen: R. Glover, *Deep Sky Astrophotography with CMOS Cameras* (lezing, 2019); C. Buil, *CCD Astronomy* (Willmann-Bell, 1991), hoofdstuk over ruis. |
| Live stapel | `imaging::livestack` | Elke opname op halve resolutie (superpixel bij Bayer), sterren zoeken, uitlijnen op de eerste met `imaging::register` (gelijkvormigheid), bilineair hermonsteren, achtergrond gelijkgetrokken met de eerste en lopend gemiddelde. Geen verwerping. |
| Wolkenwacht | `sequence::engine` | Aantal sterren per opname tegen een lopend maximum dat per opname 2% zakt; bewolkt onder een instelbaar deel (standaard 40%). Eigen ontwerp. |
| Meldingen | `core::push` | ntfy, *Publish as JSON*: `POST` naar de server met `topic`, `title`, `message`, `priority` (1 tot 5) en `tags`; zie docs.ntfy.sh/publish. |
| PixelMath | `imaging::pixelmath` | Eigen ontleder (recursieve afdaling met voorrangsniveaus, `^` rechts-associatief) naar een boom die in blokken parallel wordt uitgerekend; beeldstatistiek (`mean`, `med`, `sdev`, `min`, `max`) één keer vooraf per kanaal. `mtf` is de middentonenfunctie van *Automatische stretch*. Eigen ontwerp; de schrijfwijze volgt wat in rekenbladen en beeldrekenaars gangbaar is. |
| Retoucheren | `imaging::retouch` | Opvullen: monsters op een ring net buiten de vlek (de mediaan van een klein vakje per monster), naar binnen geïnterpoleerd met gewichten 1/afstand² (D. Shepard, *A two-dimensional interpolation function for irregularly-spaced data*, Proc. ACM 1968), plus ruis met de spreiding van de ring (MAD van de verschillen tussen buurpixels, gedeeld door √2), zodat de vulling niet gladder is dan de omgeving; de ruis ligt per pixel vast, dus elke keer dezelfde uitkomst. Klonen: de bronplek verschoven naar de vlek. Zachte rand met smoothstep. Eigen ontwerp. |
| Draaien en spiegelen | `imaging::retouch::orient` | Verwisselen van pixels, zonder interpolatie. |
| Getekend masker | `imaging::mask` | Penseeltikken in genormaliseerde beeldcoördinaten (0..1, straal als deel van de breedte), in volgorde getekend: penseel = maximum, gum = minimum, rand met smoothstep; daarna Gaussisch vervagen. Daardoor hetzelfde masker op elke resolutie en in elke uitsnede. Eigen ontwerp. |
| XISF | `imaging::xisf` | *XISF Version 1.0 Specification* (Pleiades Astrophoto, pixinsight.com/doc/docs/XISF-1.0-spec): monolithisch bestand, signatuur `XISF0100`, XML-header, `Image` met `geometry`, `sampleFormat`, `colorSpace`, `location`. Gelezen: UInt8/16/32 en Float32/64, planar en normal, blokken `attachment`, `inline` (base64) en `embedded`, compressie zlib (RFC 1950), LZ4 en LZ4HC (lz4.org, blokformaat, eigen uitpakker) met of zonder byte-shuffle. Geschreven: Float32, planar, zonder compressie, FITS-sleutelwoorden als `FITSKeyword`. Eigen code uit de openbare specificatie. |
| sRGB-profiel | `imaging::icc` | Zelf opgebouwd matrixprofiel volgens ICC.1:2001-04 (versie 2.1): primairen en witpunt van sRGB (IEC 61966-2-1:1999), chromatisch aangepast naar D50 met Bradford, toonkromme als tabel van de sRGB-functie. In PNG als `iCCP`, in JPG als `APP2`. |
| Mozaïek: plaatsen | `solve::mosaic` | Eén TAN-raakvlak voor het geheel (M. R. Calabretta & E. W. Greisen, A&A 395, 1077, 2002), raakpunt = gemiddelde van de paneelmiddens op de bol, oriëntatie en schaal van het referentiepaneel. Fijn uitlijnen: sterren in de overlap koppelen (dichtstbijzijnde binnen 8, 4 en 2,5 px) en een gelijkvormige transformatie met kleinste kwadraten, vanaf de referentie naar buiten (breedte-eerst). |
| Mozaïek: helderheid en mengen | `imaging::mosaic` | Globale achtergrondvereffening zoals bij Montage (G. B. Berriman e.a., ASP Conf. Ser. 314, 593, 2004): per paar een verhouding en een verschil uit blokmedianen in de overlap, alle paren samen met gewogen kleinste kwadraten, referentie vast. De verhouding telt alleen bij correlatie > 0,9 (er is signaal), als meetkundig gemiddelde van de twee regressies. Mengen: gewicht uit een afstandstransformatie in twee gangen (G. Borgefors, CVGIP 34, 344, 1986) met smoothstep, gewogen gemiddelde. |
| Annotatie | `solve::annotate` | Objecten uit de zoekcatalogus (OpenNGC) via de WCS naar pixels; eigen puntmatrix van 5 × 7 voor de letters; namen krijgen de eerste vrije van vier plekken rond de cirkel. |
| Zoekcatalogus | `core::catalog` | OpenNGC © 2017 Mattia Verga, CC-BY-SA 4.0 (github.com/mattiaverga/OpenNGC), via het pakket pyongc; uittreksel gemaakt met `tools/make_search_catalog.py`. Het bestand `data/zoekcatalogus.json` valt onder dezelfde licentie. Online namen opzoeken: CDS Sesame (Simbad, NED, VizieR). |
| Hemelkoepel | `core::stars`, `app::sky_art` | Heldere sterren en sterrenbeeldlijnen uit d3-celestial © 2015 Olaf Frohn (BSD-3-Clause; licentietekst in `data/LEESMIJ.md`), gemaakt met `tools/make_bright_stars.py`. De Melkweg is een eigen schets: een gladde helderheid langs de galactische evenaar, geen meting. |
| Score en nachtplan | `core::plan` | Eigen weging (zie *Doelen* in tabbladen.md); verdeling: eerst wie het eerst ondergaat, met een eerlijk deel per doel. |
| Curven, sterren kleiner, bijsnijden | `imaging::finish` | Monotone kubische interpolatie: F. N. Fritsch & R. E. Carlson, SIAM J. Numer. Anal. 17 (1980). Sterren kleiner: grijswaarden-erosie (J. Serra, *Image Analysis and Mathematical Morphology*, 1982) onder een sterrenmasker uit de fijne MMT-lagen. |
| Collimatiemeting | `imaging::collimation` | Eigen methode: verschil tussen het midden van de buitenrand van de donut en het midden van de schaduw. |
| Scherptemaat (HFR, FWHM) | `devices::focus::metrics` | HFR = Σ r·I / Σ I naar L. Weber & S. Brady, *Fast auto-focus method and software for CCD-based telescopes* (Minor Planet Amateur/Professional Workshop 2001); FWHM uit de tweede momenten (Gauss-equivalent). Donuts, robuuste mediaan en de contrastmaat (Brenner-gradiënt, J. F. Brenner e.a., J. Histochem. Cytochem. 24, 1976) zijn eigen uitwerking; zie *Scherpstellen* hieronder. |
| V-curve en autofocus | `devices::focus::vcurve`, `autofocus` | Hyperbool HFR(x) = a·√(1 + ((x−c)/b)²) (de vorm van een lineair groeiende onscherpte opgeteld bij de seeing); trendlijnen naar Weber & Brady (2001); Nelder–Mead (J. A. Nelder & R. Mead, Comput. J. 7, 1965); Huber-gewichten (P. Huber, *Robust Statistics*, 1981). Volgorde van de run, speling en grof zoeken: eigen ontwerp. |
| Kritieke focuszone | `devices::focus::settings` | CFZ = 4,88 · λ · N² (de gangbare vuistregel uit het kwartgolfcriterium van Rayleigh: ±2,44 λN² rond focus; zie M. Born & E. Wolf, *Principles of Optics*, §8.8). |
| Bahtinov-masker | `devices::focus::bahtinov` | Masker van P. Bahtinov (2005). Strepen vinden met een Radon-transformatie (J. Radon, 1917; als lijnzoeker bekend van de Hough-transformatie, R. O. Duda & P. E. Hart, CACM 15, 1972). De omrekening naar micrometer is een eigen afleiding met geometrische optiek, zie hieronder. Geen code of formule van andere Bahtinov-programma's gebruikt. |
| Temperatuurhelling | `devices::focus::settings` | Theil–Sen-schatter (H. Theil 1950; P. K. Sen, JASA 63, 1968): mediaan van de paarhellingen. |
| Pooluitlijning (drie punten) | `solve::polar::math`, `solve::polar::run` | Eigen afleiding uit de meetkunde van starre rotaties, zie *Pooluitlijning* hieronder. Rodrigues-formule (O. Rodrigues, 1840) en Gauss–Newton met demping (Levenberg 1944; Marquardt 1963); onzekerheid uit (JᵀJ)⁻¹. Geen code, formule of werkwijze-detail van NINA (TPPA), SharpCap, PHD2 of andere uitlijnprogramma's gebruikt of bekeken; alleen het algemene idee "drie opnames om de uuras" is gangbaar. |
| Refractie | `core::ephem` | G. G. Bennett, *The calculation of astronomical refraction in marine navigation* (J. Navigation 35, 1982) bij een schijnbare hoogte, met de verbetering en de druk- en temperatuurfactor uit Meeus hfst. 16; waar → schijnbaar door vaste-puntiteratie. Druk op hoogte: barometrische formule met een schaalhoogte van ≈ 8,4 km (gemiddelde, geen weerdata). Getest tegen de tabelwaarden in Meeus. |
| Flats-assistent | `sequence::flats` | Eigen ontwerp, zie *Flats* hieronder. Mediaan per Bayer-kanaal; stofvlekken met een mediaanfilter (zoals in Howell, *Handbook of CCD Astronomy*, hfst. 4 over flat-fielding); sluitertijden uit de vaste reeks van de camera (1/3-stops). |

Heb je een bron die beter of preciezer is, of zie je een fout in een formule, open dan een
issue.

## Plate solving

Module `nachtwacht-solve` (eigen ontwerp; de bronnen staan in de tabel hierboven).

1. **Sterren uit het beeld.** Een Bayer-mozaïek wordt eerst samengevoegd tot superpixels van
   2 × 2 (helderheid zonder kleurpatroon) en zo nodig verkleind tot een lange zijde van
   ≈ 3000 pixels. Sterren zoeken zoals bij *Sterren vinden*; verzadigde kernen (aaneengesloten
   pixels op het maximum) komen er als helderste sterren bij, omdat juist de heldere sterren
   het patroon maken. Ontdubbelen binnen 1,5 pixel, hoogstens 300 sterren.
2. **Gelijkmatige keuze.** Een ster telt mee als er binnen een vaste straal hoogstens één
   helderdere ster staat (straal zo gekozen dat er ≈ 40 sterren overblijven). Die regel hangt
   niet af van draaiing of spiegeling, dus met straal × pixelschaal kiest de catalogus
   grotendeels dezelfde sterren, ook als er in het beeld sterren ontbreken.
3. **Vierhoeken.** Paren A, B op een afstand tussen 12 en 80 % van de korte zijde, en daarbinnen
   paren C, D uit de negen helderste sterren in de cirkel met middellijn AB. De posities van C
   en D na de gelijkvormigheid A → (0, 0), B → (1, 0) zijn de code (vier getallen; volgorde
   x_C + x_D ≤ 1 en x_C ≤ x_D). Spiegelen geeft de complex toegevoegde code; van het beeld gaan
   beide in de index, en bij codes op de rand van de volgorde alle varianten binnen de
   tolerantie. De index is een op cel gesorteerde lijst (cel = 2 × tolerantie), zodat opzoeken
   één binaire zoektocht is.
4. **Vakken.** De hemel is bedekt met vakken rond de punten van een Fibonacci-rooster (afstand
   1,35 × de dekkingsstraal; een test controleert dat elk punt van de hemel binnen de
   dekkingsstraal van een vak ligt). Per vak worden de catalogussterren stereografisch
   geprojecteerd (hoekgetrouw, dus vierhoeken aan de rand van een vak houden hun vorm; de
   tolerantie houdt rekening met het schaalverloop) en op dezelfde manier gekozen. Met een
   geschatte positie: eerst het vak rond die positie, daarna alle vakken binnen straal +
   dekking op volgorde van afstand. Zonder positie, of als dat niets geeft: de hele hemel
   (≈ 3200 vakken voor de 6D op 731 mm), met voortgang en afbreken. Vakken worden over de
   kernen verdeeld; van de gevonden oplossingen telt die van het eerste vak in de volgorde,
   zodat de uitkomst niet van het aantal threads afhangt.
5. **Schaal.** Een bekende schaal (± tolerantie) beperkt zowel de afstanden AB in de catalogus
   als de schaal van elke hypothese. Zonder schaal: banden van × 1,25 voor velden van 0,6° tot
   12° diagonaal, de gangbare (≈ 2,5°) eerst.
6. **Toetsen.** Elke code-overeenkomst geeft een gelijkvormigheid (kleinste kwadraten op de vier
   sterren). De helderste catalogussterren binnen het beeld worden teruggerekend naar pixels en
   aan de 150 helderste beeldsterren gekoppeld (straal 0,4 % van de diagonaal). Het aantal
   treffers wordt vergeleken met wat toeval geeft (Poisson met λ = sterren × sterren × oppervlak
   van de straal / beeldoppervlak); de kans moet onder 10⁻⁶ liggen.
7. **Verfijnen.** Met alle gekoppelde sterren een gelijkvormigheid, daarna herhaaldelijk
   koppelen (één catalogusster per beeldster, de dichtstbijzijnde) en passen op het raakvlak
   rond het beeldmidden: eerst gelijkvormig, affien zodra er ≥ 20 goed verspreide sterren
   zijn; uitschieters boven 3σ eruit; de straal krimpt naar 4 × de spreiding (minstens 1,5
   pixel). Geaccepteerd als ≥ 8 sterren, kans op toeval onder 10⁻¹⁰, sterren verspreid over het
   beeld (σ ≥ 12 % van de zijde), schaal binnen de opgegeven grenzen en de spreiding klein ten
   opzichte van de koppelstraal (een bijna-goede oplossing met de verkeerde schaal blijft op een
   grote spreiding hangen). Het resultaat is een TAN-WCS (CRVAL, CRPIX, CD).

Wat erin zit en wat niet: veldvervorming wordt niet gemodelleerd (geen SIP-termen); de
lineaire oplossing klopt in het midden op een fractie van een boogseconde en in de hoeken op
de vervorming na (tests met tot 15 pixels in de hoeken). De oplossing geldt voor J2000 (ICRS);
een montering die JNow meldt, krijgt de positie via `coords::j2000_to_jnow`.

## Scherpstellen

Module `nachtwacht-devices::focus` (eigen ontwerp; bronnen in de tabel hierboven).

**Scherptemaat per opname** (`metrics`).

1. Een Bayer-opname blijft op volle resolutie: per plek in het 2×2-patroon gaat de eigen
   achtergrond eraf en wordt het signaal naar groen geschaald. Superpixels zouden de
   bemonstering halveren; bij een 6D op 731 mm (1,85″/px) is een scherpe ster dan kleiner dan
   één pixel. Alleen het overzicht om een ster te kiezen gebruikt superpixels.
2. Sterren zoeken op vier schalen (kastgemiddelde met straal 1, 3, 7 en 15 px): een kleine
   ster valt op de kleine schaal op, een grote donut met een donker midden op de grote. Een
   achtergrondkaart (medianen in vakken van 64 px, bilineair) haalt een verloop weg.
3. Per ster: achtergrond uit een ring, zwaartepunt, en HFR = Σ r·I / Σ I binnen een opening
   die met de ster meegroeit. Valse sterren (ruis, een buurster in de ring) vallen af doordat
   de opening niet mag weglopen en minstens een kwart van de pixels binnen 1,5 × HFR boven 2σ
   moet liggen.
4. De N helderste onverzadigde, ronde sterren (standaard 30); uitschieters (meer dan 3 × de
   MAD van de mediaan) weg; de mediaan is de HFR van de opname.
5. **Donuts.** Bij een centrale obstructie is een ver onscherpe ster een ring. Het zwaartepunt
   ligt door de symmetrie toch in het midden, en Σ r·I / Σ I is de gemiddelde straal van de
   ring. Voor een egaal verlichte ring met buitenstraal R en binnenstraal εR:

   ⟨r⟩ = ∫ r · r dr / ∫ r dr (van εR tot R) = ⅔ · R · (1 − ε³) / (1 − ε²).

   Die groeit recht evenredig met R, en R groeit recht evenredig met de afstand tot focus. De
   HFR is dus ook voor donuts een geldige maat voor de V-curve; alleen de FWHM uit de momenten
   zegt dan weinig. Een ster telt als donut als het midden (r < ¼ HFR) minder dan 70 % van het
   helderste punt van het radiaalprofiel haalt, dat helderste punt minstens 0,3 × HFR van het
   midden ligt en de HFR boven 2,5 px ligt.
6. **Onderbemonsterd**: een vlag als de FWHM onder 1,5 px ligt; de HFR is dan vooral pixel
   en reageert minder op de focus.
7. **Contrast** voor beelden zonder sterren (ver onscherp, wolken): Brenner-gradiënt min de
   ruis, gedeeld door het kwadraat van het signaal. Alleen om binnen een reeks te vergelijken;
   de autofocus gebruikt hem bij het grof zoeken.

**V-curve** (`vcurve`). Als de onscherpte lineair groeit met de afstand tot focus (|x − c| ·
D/f) en kwadratisch optelt bij een vaste seeingschijf, is HFR(x) = a·√(1 + ((x − c)/b)²): ver weg
twee rechte lijnen met helling ±a/b, in het midden een ronde bodem op hoogte a. Gepast met
gewogen kleinste kwadraten (voor vaste c en b is a lineair; c en ln b met Nelder–Mead vanuit een
raster), iteratief herwogen met Huber-gewichten, daarna punten met een residu boven 3,5 × de
robuuste spreiding weg (hoogstens een kwart). Ook een parabool (alleen de punten rond het
minimum) en trendlijnen (links en rechts een rechte, het snijpunt). *Automatisch* kiest de
hyperbool als R² boven de grens ligt, anders de parabool, anders de trendlijnen. Afgewezen: R²
onder de grens, minimum meer dan een halve stap buiten het gemeten bereik, of de verkeerde vorm.

**Autofocus** (`autofocus`). Stapgrootte automatisch: max(CFZ, 2 · N · pixel · binning) ×
factor, gedeeld door de micrometer per stap (de tweede term is de afstand tot focus waarbij de
onscherpe schijf twee pixels breed is). Volgorde: beginopname; bij geen sterren of alleen
donuts grof zoeken (stappen van 4 × de stap, afwisselend links en rechts, steeds verder, tot
iets beter is dan het begin, daarna die kant op); de V-curve altijd in de naderrichting
gemeten; ligt het laagste punt aan de rand, dan aan die kant bijmeten (hoogstens twee keer);
passen; naar het minimum; een controleopname. Slechter dan het begin (meer dan de marge) of iets
mislukt: terug naar de beginstand.

Speling: *overschieten* gaat bij elke beweging tegen de naderrichting in eerst `stappen`
verder en komt dan in de naderrichting aan, zodat de speling altijd aan dezelfde kant zit;
*vaste correctie* telt bij elke omkering van richting de speling erbij op. Het focusverschil
van een filter (uit het filterwiel) gaat eraf voor de geschiedenis, zodat runs met verschillende
filters op één lijn liggen.

**Temperatuurhelling.** Per run worden tijd, temperatuur van de focuser, beste stand (voor het
referentiefilter), HFR en R² bewaard in `scherpstellen-historie.json`. De helling is de mediaan
van alle paarhellingen (stand₂ − stand₁)/(T₂ − T₁) met minstens 0,5 °C verschil, over de laatste
40 geslaagde runs; nodig zijn minstens drie runs over 1,5 °C. Theil–Sen is ongevoelig voor een
mislukte run die toch "gelukt" leek.

**Bahtinov-masker: de fout in micrometer.** Het masker heeft drie roosters. De ene helft van de
opening (een halve schijf) heeft het middelste rooster, de andere helft is in twee kwarten
verdeeld met roosters die ±θ gedraaid staan. Elk rooster geeft een diffractiestreep loodrecht
op zijn spleten.

1. Een lichtstraal door het punt **a** van de opening (vanaf het midden) komt in het
   brandpunt samen met de rest. Staat de sensor een afstand δ achter het brandpunt, dan ligt
   die straal daar op −**a** · δ/f van het midden van de ster (gelijkvormige driehoeken).
2. Het licht van één rooster komt dus binnen een vlekje rond −**c** · δ/f, met **c** het
   zwaartepunt van dat stuk van de opening, en de streep van dat rooster gaat door dat punt.
3. Zwaartepunten (straal R = D/2, k = 4R/(3π)): de halve schijf ligt op afstand k van het
   midden, loodrecht op de deellijn; een kwart ligt op (k, k).
4. Neem de middelste streep horizontaal. De halve schijf ligt onder (zwaartepunt (0, −k)), de
   kwarten boven ((−k, k) en (k, k)). Met s = k · δ/f gaat de middelste streep door (0, s) en de
   buitenste door (s, −s) en (−s, −s), onder een hoek ±θ. Ze zijn elkaars spiegelbeeld, dus ze
   snijden op x = 0, bij y = −s − s · tan θ (of −s + s · tan θ als de kwarten andersom
   gedraaid staan).
5. De afstand van de middelste streep tot het kruispunt, langs zijn normaal:

   ε = s − (−s − s · tan θ) = s · (2 + tan θ) = δ · (D/f) · (2/(3π)) · (2 + tan θ).

   Omgekeerd, met ε in pixels van grootte p:

   **δ = ε · p · (f/D) · 3π / (2 · (2 + tan θ))**.

   Voorbeeld: 6D (p = 6,54 µm) op 731/152 mm met θ = 20°: 1 px fout is ≈ 63 µm, en de
   kritieke focuszone is ≈ 62 µm. Een fout van een paar tiende pixel is dus al scherp genoeg.

Wat niet geverifieerd is: welke van de twee indelingen (2 + tan θ of 2 − tan θ) bij een
bepaald masker hoort; het verschil is bij θ = 20° ongeveer 45 %. De simulator gebruikt 2 + tan θ.
De richting (naar binnen of naar buiten) hangt af van hoe het masker op de buis zit en van een
diagonaalspiegel; daarom ijk je die één keer in de app (*IJken*). Het teken blijft bij een reeks
metingen gelijk doordat de normaal van de vorige meting wordt meegegeven.

**Kwaliteit.** *Goed*: alle drie de strepen minstens 6 × boven de ruis, de buitenste symmetrisch
om de middelste (verschil van de hoeken onder 3°) en de hoek tussen 5° en 45°. Anders *zwak*:
het getal staat er dan wel, maar is onzeker.

## Pooluitlijning

**Wat er gemeten wordt.** De montering draait om de uuras; die moet naar de pool wijzen. Wijkt de
as af, dan draait een opname bij het draaien van de uuras niet om de pool maar om de as. Drie
opgeloste opnames, telkens na een draai van de uuras (standaard 15°), leggen die as vast.

**Stelsels.** Alles is een eenheidsvector. *Equatoriaal van de plek*: x naar uurhoek 0 en
declinatie 0, y naar uurhoek 90° (west), z naar de ware noordpool van de datum. *Lokaal*:
noord, oost, zenit; daarin liggen de knoppen (azimut om het zenit, hoogte om een horizontale
as) en de refractie. Een J2000-positie uit de oplossing wordt met precessie, nutatie en
aberratie naar de datum gebracht (`solve::coords`), met de plaatselijke sterrentijd naar
uurhoek en dan naar lokaal; met refractie aan wordt de hoogte daarna verhoogd tot de schijnbare
hoogte (Bennett, met de druk- en temperatuurfactor).

**Een opname als stand.** Van elke oplossing gebruiken we niet alleen het midden *c* maar ook
een punt recht "boven" in het beeld; samen geven ze een stand F = [c, u, c×u] (drie
vrijheidsgraden: twee voor de plaats, één voor de draaiing van het veld). De oplossing is op
het moment van de opname omgezet, dus de draaiing van de hemel tussen de opnames zit er niet
meer in: wat overblijft is alleen de draaiing van de montering.

**Passen.** Draaien om de uuras *a* over hoek θ is een starre rotatie R(a, θ) (Rodrigues).
Dus moet gelden Fᵢ = R(a, θᵢ)·F₀ voor elke opname i. Onbekenden: de as (2 hoeken), F₀ (3) en
de hoeken θᵢ (n − 1, de eerste is 0). Waarnemingen: per opname twee plaatscomponenten en de
draaiing om de kijkrichting, elk gedeeld door de onzekerheid van de oplossing (plaats ≈ 0,3–1″,
veldhoek ≈ 15–30″ voor een 6D op 731 mm). Met drie opnames zijn er 9 waarnemingen voor 7
onbekenden; met twee is het precies bepaald (dan geen controle; Nightgazer zegt dat). Opgelost
met Gauss–Newton met een kleine demping (Levenberg–Marquardt), beginnend bij de som van de
draaivectoren log(Fⱼ·Fᵢᵀ) tussen alle paren, gericht naar de pool. De onzekerheid van de as
volgt uit (JᵀJ)⁻¹, de rest (in boogseconden) zegt of de opnames bij elkaar passen.

Waarom de veldhoek erbij: met alleen de drie middens ligt de as vast via de cirkel door drie
punten; bij een kleine stap (15°) is die cirkel kort en de as slecht bepaald in de richting
langs de boog. De veldhoek (de draaiing van het beeld) geeft precies daar extra informatie.
De nauwkeurigheid wordt bepaald door de meetkunde: de fout schaalt ruwweg met
σ / stap² en met de ruis van de oplossing, niet met de rekenmethode.

**De fout.** Doel is de ware pool van de datum (lokaal: hoogte = breedte, azimut 0 of 180°),
met refractie aan op de plek waar hij te zien is: de pool staat door de lucht een fractie
hoger (op 52° ongeveer 0,75′; met de luchtdruk uit je hoogte via de standaardatmosfeer en 10 °C,
of zelf ingevuld). De as van een gewone montering wijst naar die *schijnbare* pool omdat de
sterren die je volgt ook door de lucht gezien worden; zonder refractie wijst hij naar de ware
pool en is het verschil op deze brandpuntsafstand verwaarloosbaar (het is een keuze, geen
fout). Fout in hoogte = hoogte(as) − hoogte(pool); fout in azimut = de hoek aan de hemel langs
oost (dus al met cos(hoogte)). Links en rechts zijn **gezien van achter de montering, kijkend
naar de pool**: op het noordelijk halfrond is rechts oost, op het zuidelijk west. *Te hoog* →
hoogteknop omlaag; *te ver naar rechts* → de kop met de azimutknoppen naar links. Welke
draairichting van een knop dat is, verschilt per montering; alleen voor de CEM25P staat er een
aanwijzing bij (grote knop achter onder de kop; twee azimutknoppen tegen het pennetje).

**Bijstellen.** Na de meting blijft de montering op het derde punt staan en volgt. Zonder
ingrijpen staat het referentiebeeld op tijdstip t op R(a, ω·Δt)·F₃ (ω = siderische snelheid,
om de gemeten as). Draait iemand aan de knoppen, dan draait de hele kop (as én telescoop) mee:
Q = Rz(β)·R_h(α), met R_h een draaiing om de as van de hoogteknop (horizontaal, loodrecht op de
uuras; hij zit op het azimutblok en draait mee) en Rz om het zenit. Elke nieuwe opname geeft
F = Q·R(a, ω·Δt)·F₃; daaruit volgen α en β met dezelfde gewogen kleinste kwadraten (2
onbekenden, 3 waarnemingen), en de nieuwe as is Q·a. De *conditie* zegt hoe goed α en β in
deze opname uit elkaar te houden zijn: vlak bij het oost-westvlak kijken beide knoppen bijna
dezelfde kant op (Nightgazer waarschuwt dan en raadt een punt dichter bij de meridiaan aan).

**Veiligheid.** Vooraf berekent Nightgazer de drie punten (uurhoek en declinatie) en weigert
een plan met een punt over de meridiaan (de montering zou omslaan), voorbij ±6 uur
(contragewicht boven), te dicht bij de pool (|declinatie| > 60°: draaien om de uuras
verplaatst het beeld dan nauwelijks) of onder de horizon of minimumhoogte van de montering. Dan
beweegt er niets. Afbreken stopt belichting en beweging; het volgen gaat terug naar hoe het was.

**Gemeten nauwkeurigheid** (synthetische hemel, `solve/tests/polar_math.rs`: 420 gevallen per
stap: breedte 52° N, 30° N, 5° N en 35° Z, fouten tot enkele graden, beginpunten oost en west,
volgen aan; ruis per oplossing zoals aangegeven):

| ruis (plaats / veldhoek) | stap | rms | 95 % | max |
|---|---|---|---|---|
| 0,3″ / 30″ | 10° | 0,37′ | 0,73′ | 0,93′ |
| 0,3″ / 30″ | 15° | 0,20′ | 0,35′ | 0,52′ |
| 0,3″ / 30″ | 20° | 0,10′ | 0,23′ | 0,27′ |
| 1″ / 15″ | 10° | 0,76′ | 1,57′ | 1,96′ |
| 1″ / 15″ | 15° | 0,40′ | 0,72′ | 1,07′ |
| 1″ / 15″ | 20° | 0,27′ | 0,55′ | 0,70′ |

De opgegeven onzekerheid klopt: 95 % van de fouten ligt binnen 1,7–2,2 keer de gemelde σ. In de
simulator met de hele keten (renderen, sterren vinden, oplossen, richten) meet Nightgazer een
fout van 39,3′ hoogte en −18,0′ azimut tegen ingesteld 39,26′ en −18,32′ (`polar_run.rs`).
Een echte 6D-opname kan meer ruis hebben (seeing, wind); dat is nog niet aan de telescoop
gecontroleerd (zie [proef-pooluitlijning](proef-pooluitlijning.md)).

**Waarom 1′ genoeg is.** Met guiding is de declinatiedrift door een poolfout δ ongeveer
δ · ω · cos(…) ≈ δ × 0,26″ per minuut per boogminuut fout; bij 1′ dus hooguit ≈ 0,26″/min,
ruim binnen wat PHD2 bijstuurt. Veldrotatie aan de rand van een 6D-beeld op 731 mm na een uur
bij 1′ is ver onder een pixel (7,5 µm ≈ 2,1″). Onder 2′ is dus ook prima; 5′ is voor korte
belichtingen met guiding nog bruikbaar.

## Flats

**Niveau.** Een proefopname wordt per kleurkanaal (R, G, B van de Bayer-matrix, of L bij mono)
gemeten met de mediaan over het hele beeld (bij grote beelden een regelmatige steekproef van
≈ 1 miljoen pixels in hele 2×2-blokken). Niveau = (mediaan − zwart) / (max − zwart), met *zwart* het
zwartniveau van de camera (bij een 14-bits Canon 2048 ADU, 12-bits 256, anders 0: een
aanname: 2048 is de gangbare waarde bij 14-bits Canons, niet aan de eigen 6D gemeten) en *max* het bereik.
Doel: het helderste kanaal op 45 % (band 40–50 %), zodat geen kanaal in het niet-lineaire deel
van de sensor komt en de zwakste kanalen toch genoeg signaal hebben. Afgekapt = aandeel pixels
op ≥ 98 % van het bereik.

**Zoeken.** De sensor is lineair: bij niveau L op tijd t is de nieuwe tijd t·0,45/L (met
het zwartniveau eraf), begrensd tot een factor 8 per stap, en dan naar de dichtstbijzijnde
stand uit de sluitertijdentabel van de camera (Canon: 1/4000 … 30 s in 1/3-stops; langer is
bulb en niet nodig voor flats). Springt de zoektocht tussen twee buren van de tabel heen en
weer (het doel valt ertussen), dan wordt de beste gekozen binnen de bruikbare band (30–62 %).
Te veel licht bij de kortste tijd of te weinig bij 30 s geeft een uitleg in plaats van
eindeloos zoeken.

**Schemerflats.** De hemel wordt na zonsondergang ongeveer exponentieel donkerder. Uit de
laatste opnames (tijd van de hubklok, dus ook in de simulator) volgt de helling van
ln(helderheid) per seconde; de volgende belichting wordt daarmee voorspeld voor het moment dat
hij start. Te licht → wachten (tot de ingestelde maximale wachttijd), te donker → stoppen met
wat er is.

**Controle** (op de laatste flat, in blokjes van ≈ 1/64 van de breedte): de mediaan van de
donkerste hoek gedeeld door die van het midden (vignettering), het grootste verschil tussen
tegenoverliggende randen gedeeld door het midden (scheef licht), stofvlekken als groepjes
blokjes die meer dan 1,5 % donkerder zijn dan de mediaan van hun omgeving (9×9 blokjes), en
het afgekapte deel. Een flat buiten
30–62 % wordt afgekeurd.

**Bias of dark-flats.** De verwerking van Nightgazer trekt van flats de master-bias af. Bij een
Canon duren flats een fractie van een seconde: de donkerstroom (bij kamertemperatuur grofweg
0,1 e⁻/s per pixel) is dan te verwaarlozen tegen het bias-niveau, dus bias is genoeg. Dark-flats
(zelfde tijd en ISO, afgedekt) worden alleen voor een ander stapelprogramma gemaakt en staan
in de verborgen map `.darkflats`, die het sorteren van de nacht overslaat (anders zouden ze als
darks voor de lights tellen).
