# Versies

De Rust-versie van Nightgazer verschijnt als pre-release met tag `rust-v<versie>`.

| Versie | Wat er bij kwam |
|---|---|
| 0.25.0 | **Canon rechtstreeks over USB.** In *Apparatuur* kies je bij de camera nu ook **Canon (USB)**: Nightgazer praat zelf met de Canon EOS over de USB-kabel (PTP), zonder EOS Utility, NINA of extra driver. Op Windows via de driver die Windows zelf al heeft, op Linux rechtstreeks over USB. De camera kiezen uit een lijst, ISO en sluitertijd instellen, belichten tot 30 s met de sluitertijd van de camera en langer als **bulb** (stand B, of M als de camera dat kan), het **originele CR2** rechtstreeks naar de computer halen met voortgangsbalk (de kaart blijft leeg), en bewaren als CR2, FITS of beide. Nieuw paneel *Canon EOS-instellingen*: modusknop met waarschuwing als die niet op M of B staat, batterij, beeldformaat (RAW of RAW + JPEG), opslaan op computer, kaart of beide, spiegelvergrendeling met wachttijd, klok van de camera gelijkzetten, en **live view** met 5× en 10× vergroting om scherp te stellen. Nightgazer houdt de camera wakker tijdens de nacht. Bij darks een herinnering om telescoop en zoeker af te dekken. Opdrachtregel: `apparaten camera's` en `belicht … bewaar=cr2\|fits\|beide`. Nieuwe handleiding: [eerste proef met de 6D](proef-6d.md). Nog niet op een echte camera getest. |
| 0.24.0 | **Montering rechtstreeks.** In *Apparatuur* kies je de verbinding nu uit een lijst: Simulator, Alpaca, **iOptron (seriële poort)** en **ASCOM (Windows)**. **iOptron**: eigen driver voor de CEM25(P) en verwante monteringen (iEQ30 Pro, iEQ45 Pro, CEM40, CEM60, SmartEQ Pro+) over de COM-poort, zonder extra programma: poort kiezen uit de lijst, baudrate automatisch, model en firmware in beeld, richten, sync, volgen, parkeren, nulstand, handbediening en pulsgeleiden. Nieuw paneel *iOptron-instellingen*: geleidesnelheid, hoogtegrens van de montering, gedrag bij de meridiaan (stoppen of omklappen), hoogste richtsnelheid, GPS en tijdbron, en de huidige stand als nulpositie vastleggen. De pierzijde is bij iOptron een schatting en staat zo aangegeven. **ASCOM**: de drivers die op de laptop geïnstalleerd zijn rechtstreeks gebruiken voor montering, camera, focuser en filterwiel, met de knop *Instellingen van de driver…*. Opdrachtregel: `apparaten poorten`, `apparaten ascom`. Een stopopdracht vlak voor het afsluiten komt nu altijd nog bij de montering aan. Nieuwe handleiding: [eerste proef met de CEM25P](proef-cem25p.md). Nog niet op de echte montering getest. |
| 0.23.0 | **Apparatuur**: Nightgazer stuurt voor het eerst zelf apparaten aan, zonder NINA. Nieuw tabblad *Apparatuur* (onder Opnemen) voor montering, camera, focuser en filterwiel: verbinden via **Alpaca** (met *Zoeken* op het netwerk) of met de **ingebouwde simulator**, live status, richten naar een doel of coördinaten met bevestiging, handbediening met snelheidskeuze, volgen, parkeren en thuispositie, tijd en plaats naar de montering, testopnames met voorbeeld en statistiek (verzadiging, sterren, FWHM, HFR), continu belichten, opnames bewaren als 16-bit FITS met volledige header, focuser en filterwiel bedienen, en een logboek. **Veiligheid**: de knop *Alles stoppen* is altijd bereikbaar, richten onder de minimale hoogte of je balkonhorizon wordt geweigerd en de montering stopt als hij er tijdens het volgen onder zakt. De simulator tekent een sterrenveld op de plek waar de montering naar wijst, met instelbare bewolking, seeing, temperatuur en wijsfout. Opdrachtregel: `apparaten`, `apparaten zoek`, `richt`, `belicht`, `parkeer`, `unpark`, `focus`, `filter` (met `--sim`). De koppeling met NINA blijft ongewijzigd bestaan. Nog niet op echte apparatuur getest. |
| 0.22.0 | **Sneller op grote beelden, met precies dezelfde uitkomst.** Alle rekenwerk loopt via één eigen parallelle hulp met vaste blokken, zodat de uitkomst bij elk aantal kernen bit voor bit gelijk is; stappen die nog in één thread liepen (achtergrond, banding, kleurbalans, verzadiging, curven, maskers, debayeren, kalibreren, sterren zoeken, FITS, paletten, dualband) rekenen nu op alle kernen, en de mediaan van de ruisreductie (MMT) is herschreven. Een 20 MP-beeld door alle stappen: samen 108 s → 66 s op een Linux-machine met 4 kernen; de werkstroom achtergrond, ruis, stretch, lokaal contrast en verzadiging op het volle beeld 31 → 16 s. **Previews** rekenen alleen hun eigen stuk plus de rand die elke stap nodig heeft, zodat de rand van een preview er net zo uitziet als op het hele beeld (vroeger week een rand van een paar tot tientallen pixels af). **Schermbeeld** parallel met een tabel per kanaal; het *voor*-beeld wordt alleen opnieuw gemaakt als er echt iets veranderde. Minder geheugen: FITS lezen en schrijven zonder kopie van het hele bestand (ruim 200 MB minder per keer bij 20 MP), stappen maken alleen nog een kopie als ze ter plekke werken. **Instellingen › Prestaties**: aantal kernen (automatisch of zelf kiezen, bv. minder tijdens een opname) en de grootte van het werkbeeld. Opdrachtregel: nieuw commando `snelheid` (tijd en geheugen van elke stap op synthetische beelden). Zie [hieronder](#0220-voor-en-na) voor alle metingen. |
| 0.21.0 | **Mono, smalband en dualband.** **Sessie per filter**: lights en flats worden gegroepeerd op `FILTER` uit de header (schrijfwijzen als `Lum`, `H-alpha 7nm`, `O3` worden gelijkgetrokken); per filter een eigen master met alle stapelopties, flats alleen bij hun eigen filter (anders een waarschuwing en geen flat), darks en bias gedeeld; daarna alle masters op één referentie (L, anders Hα) gelegd en bijgesneden (`<object>_<filter>_uitgelijnd.fits`), plus een eerste kleurbeeld (RGB, of SHO/HOO). Een monoframe wordt niet gedebayerd. Een gewone nacht met één filter werkt als voorheen. **Nieuw tabblad Combineren** met live voorbeeld: **RGB** (achtergrond gelijk of lineaire fit met Deming-regressie), **LRGB** in CIE L\*a\*b\* (aandeel L, verzadiging, kleurruis; lineaire invoer wordt eerst gestretcht), **smalbandpaletten** SHO, HOO, HSO, OSH en een eigen formule, met **signaalbalans** zodat zwakke OIII/SII zichtbaar blijven, kleurtoon-selectief **groen minder / groen → goud / magenta minder** en **natuurlijke sterkleuren** uit RGB (of witte sterren), en **dualband** uit één kleurenopname (Hα en OIII met overspraakcorrectie via een instelbare responsmatrix; standaard een benadering). Resultaat naar *Bewerken* of als FITS/TIFF/PNG/JPG. *Stapelen* en *Automatisch* tonen plan en uitkomst per filter. In *Bewerken* de groep *Kanalen* met de stappen *Kanalen combineren*, *Dualband (Hα/OIII)* en *LRGB*; *Bewerken* leest of een beeld lineair is uit de header (`NGLINEAR`). Opdrachtregel: `sessie --filter`, nieuwe commando's `kanalen`, `palet`, `lrgb` en `dualband`; console: `zet formule` en `zet matrix`. **Gewijzigd:** een kleurennacht waarin lights met verschillende `FILTER`-namen staan, wordt nu per filter gestapeld (vroeger: alles samen). Foraxx zit er bewust niet in (formule niet met zekerheid vast te stellen). |
| 0.20.0 | **Stapelen op PixInsight-niveau**, met drie nieuwe stappen en een kaart *Stapelopties*. **Cosmetische correctie**: hete pixels uit de master dark en dode pixels uit de flat worden vóór het debayeren vervangen door de mediaan van gelijkkleurige buren; optioneel ook per frame zoeken (heet en koud) met een sterrentoets. **Let op: dit staat standaard aan zodra er een master dark is, dus een stapel met darks wordt iets anders (schoner) dan in 0.19.** **Lokale normalisatie** (standaard uit): de achtergrond van elke sub per vak gelijk aan de referentie, ook de schaal als je wilt; beter bij gradiënten die per sub verschillen. **Drizzle** (standaard uit): *Bayer 1×* zonder debayeren of *2×* (ook *2× Bayer*) met instelbare pixfrac, gewichts- en dekkingskaart, afwijzen via de gewone stapel, gaten gevuld en gemeld; advies op basis van het aantal subs en de gemeten dithering. Het verslag toont per sub de verschuiving en de vervangen pixels, en de dithering, lokale normalisatie en dekking. *Afbreken* tijdens het stapelen. *Automatisch* gebruikt dezelfde opties. Opdrachtregel: stapelopties bij `sessie`, `nacht` en `stapel`, nieuw commando `cosmetisch`. Opgelost: een header-waarde met een niet-ASCII-teken (bv. `×` of een objectnaam met accent) gaf een onleesbaar FITS-bestand. |
| 0.19.0 | **Bewerken op PixInsight-niveau**, met zes nieuwe stappen. **Gradiënt (steunpunten)**: een gladde spline door meetvakken op lege hemel, ook voor gloed die geen polynoom is; punten automatisch of met de hand (klik op het beeld), *Aftrekken* of *Delen*, en het achtergrondmodel tonen. **Kleurkalibratie (fotometrisch)** in Bewerken: *Meten* op het hele beeld (positie uit de header of zelf invullen, APASS-sterren), met factoren, spreiding en grafieken van beide kleurrelaties; de stap bewaart de meting en werkt daarna zonder internet. **Deconvolutie** (Richardson–Lucy) met PSF gemeten aan de sterren of zelf ingesteld, *PSF meten op het hele beeld*, ruisdrempel, regularisatie en sterbescherming. **Ruis (NLM)** naast de bestaande ruisreductie, die nu **Ruis (MMT)** heet (oude werkstromen blijven werken). **Sterren weg** en **Sterren terug**: de nevel apart bewerken, met een sterrenlaag die meegaat met bijsnijden en de automatische stretch, *Sterrenlaag tonen* en het voorbeeld *Nevel apart bewerken*. Lange stappen blokkeren het venster niet. Voor/na bij ruis en deconvolutie met dezelfde schermstretch. Opdrachtregel: `gradient-punten`, `deconvolutie`, `ruis-nlm`, `sterren-weg`, `sterren-terug`; console: `meten`, `toon`. Opgelost: `zet` in de console schreef gehele getallen als kommagetal (`30.0`), zodat instellingen die een geheel getal vragen (zoals aantallen iteraties) niet te zetten waren. |
| 0.18.0 | **Automatisch** (was *Pipeline*): de hele nacht vanzelf, zonder Python of Siril. Start zodra NINA de montering parkeert of op een vaste tijd, kiest de nieuwste nachtmap, stapelt en werkt **elk object apart** af (standaardafwerking of je eigen werkstroom), bewaart JPG en 16-bit TIFF en **mailt** het eindbeeld (SMTP met STARTTLS/TLS, keuzelijst voor Gmail, Outlook, KPN, Ziggo en iCloud, testmail; wachtwoord op Windows versleuteld). *Taak aanmaken* zet hetzelfde in de Windows Taakplanner voor als de app dicht is. **HDR in Stapelen**: kortere subs van hetzelfde object (bv. 10 s naast 120 s voor de kern van M42) worden apart gestapeld en samengevoegd. **Kwaliteit per sub** na het stapelen (sterren, FWHM, ruis, gewicht, reden van overslaan); kolom *Object* bij *Gevonden*. Opdrachtregel: `nacht`, `testmail`, kwaliteitstabel bij `sessie`. Opgelost: de kern van een heldere nevel of sterrenstelsel werd als honderden "sterren" gezien (FWHM 23,5 px), waardoor subs soms niet uit te lijnen waren en de referentie slecht gekozen werd. |
| 0.17.0 | **Bewerken uitgebreid**: maskers (helderheid, sterren, bereik, kleur; omkeren, sterkte, tonen, aan/uit) per stap; **previews** op volle resolutie die je op het beeld tekent; **projecten** (`.ngproj`) met historie, previews, iconen en weergave; **procesconsole** met logboek, opdrachten en *Afbreken*; procesverkenner met zoeken en favorieten; **iconen** die je op het beeld sleept; script-editor en **batch** op een map; nieuwe stap **Histogram** en *STF → histogram*; STF *Auto*, *Gekoppeld* of *Uit* (`F12`); sneltoetsen voor zoom (`Ctrl+0`, `Ctrl+1`, `Ctrl+Plus/Min`), verschuiven met spatie of middelste knop, en voor masker, voor/na en projecten. Werkstroom-JSON kan nu een masker per stap bevatten; oude bestanden blijven werken. |
| 0.16.1 | **Bovenbalk opnieuw uitgewerkt**: het volledige Nightgazer-woordmerk staat links in een eigen vlak dat even breed is als de zijbalk; de zoekbalk is strak (30 px hoog, rechte hoeken met kleine afronding), het vergrootglas en de tekst staan op één lijn, het adres toont groep en tabblad in twee tinten en `Ctrl K` staat als toetsje rechts. Nieuw vernieuw-icoon. |
| 0.16.0 | **Automatisch bijwerken**: Nightgazer zoekt bij het starten en daarna elke 6 uur naar een nieuwe versie en meldt die bovenaan elk scherm. **Bijwerken en herstarten** downloadt, installeert en start Nightgazer meteen opnieuw in de nieuwe versie. Loopt er nog werk (stapelen, pijplijn, bewerking), dan wacht de herstart op jouw klik. |
| 0.15.0 | **Engels**: de hele app (alle tabbladen, meldingen, welkom en de telefoonpagina) is nu ook in het Engels. Kies de taal bij het welkom van de eerste start of in *Instellingen > Taal · Language*; de wissel werkt direct. De opdrachtregel blijft Nederlands. **Bovenbalk zoals in een browser** (terug/vooruit, adresbalk met zoeken via `Ctrl+K`, status van NINA, weer en maan, eigen vensterknoppen). **Vannacht** opnieuw ingedeeld met een draaibare 3D-hemelkoepel (horizon, maan en doelen met tijdschuif) en losse grafieken voor bewolking, temperatuur/dauwpunt en donker/maan. Collimatie en pooluitlijning als korte stappen die je één voor één opent; checklist in twee kolommen met voortgang per groep. Kleine animaties (tabbladovergang, hover, score). De kopieerknop van de telefoonpagina werkt (klembord stond uit). |
| 0.14.0 | **Bewerken**: curven, sterren kleiner, bijsnijden en een JPG bij het opslaan. **Doelen**: score per doel, zoeken in ruim 4000 objecten (OpenNGC) en online via CDS, eigen doelen, nachtplan met meerdere doelen en *Plan naar NINA*; `nachtwacht zoek`. **Nachtbewaking** op het tabblad NINA (guiding- en HFR-grafiek, laatste opname, tijd tot de flip, weer van de komende uren), **meldingen** bovenin bij slechte guiding, dikkere sterren, dauw, wolken, stilstaande camera of einde van de sequence, en een **telefoonpagina** op het thuisnetwerk. Tabblad **Stapelen**: een hele nacht in één keer (herkennen, masters, kalibreren, debayeren, stapelen), masterbibliotheek voor darks en bias, Canon **CR2** lezen; `sessie` en `bibliotheek` op de opdrachtregel. Uitrusting (telescoop, camera met keuzelijst, montering) en horizon (tekenen of NINA-`.hrz` importeren) in *Instellingen*; welkom bij de eerste start; zijbalk toont jouw uitrusting en is gegroepeerd (Plannen, Opbouwen, Opnemen, Verwerken); zoomen en verschuiven in *Beeld* en *Bewerken*, beeld vult de vensterhoogte. Kleine verbeteringen uit de UX-analyse: *Bladeren…* en *Recent* bij Beeld, Bewerken en Collimatie, mapkiezer bij Pipeline; duidelijke vinkjes; NINA-knoppen alleen actief met verbinding; *Zet in NINA-sequence* werkt weer, met bevestiging; het laatste weer wordt bewaard en getoond als er geen internet is; foutmeldingen in gewone taal; vensterstand en laatste tabblad onthouden; helderheid van de rode modus instelbaar. |
| 0.13.1 | Installatie met Setup-wizard voor Windows (Start-menu, bureaublad, verwijderen); deze documentatie. |
| 0.13.0 | Nieuwe naam **Nightgazer**, logo en huisstijl van nightgazer.space, lettertypen Inter en JetBrains Mono. |
| 0.12.0 | Tabblad **Bewerken**: processen, voor/na, presets, historie met ongedaan maken, werkstromen; `werkstroom` op de opdrachtregel. |
| 0.11.0 | Dynamisch bereik (masked stretch, CLAHE, deringing; `hdr`) en Hα + RGB (`ha`). |
| 0.10.0 | Fotometrische kleurkalibratie met APASS-sterren (`kleur`). |
| 0.9.0 | Ruisonderdrukking en verscherpen met de multiscale median transform (`ruis`, `verscherp`). |
| 0.8.0 | Tabblad **Beeld**: FITS bekijken met stretch-sliders en histogram. |
| 0.7.0 | Uitlijnen en stapelen (`stapel`). |
| 0.6.0 | Masters, kalibreren en debayeren (`master`, `kalibreer`, `debayer`). |
| 0.5.0 | Defecte lijnen en rij-banding van de 6D (`lijnen`, `banding`). |
| 0.4.0 | Collimatie en hemelbeelden bij de doelen; alle tabbladen van de Python-app overgezet. |
| 0.3.0 | NINA-bediening, pooluitlijning, checklist, pipeline; Multiscale Gradient Correction. |
| 0.2.0 | Eerste venster (Vannacht, Doelen, Instellingen) en automatische updates. |
| 0.1.0 | Rekenkern en eerste beeldstappen, opdrachtregel. |

## 0.22.0: voor en na

Gemeten met `nachtwacht-cli snelheid` (20 MP, 5472×3648, drie kanalen; stapelen met 6
frames van 5 MP) op een Linux-machine met 4 kernen, zonder GPU, release-build. *0.21* is de
code van vóór deze versie met hetzelfde meetcommando, *0.22* deze versie; beide met alle 4
kernen, beste tijd van twee runs per meting. *Piek* is het extra geheugen op het hoogtepunt
van de stap (Linux, VmHWM). Alle uitkomsten zijn bit voor bit gelijk (de `controle` in de
JSON); de tijden schommelen van run tot run met zo'n 10 %, dus verschillen onder de 0,05 s
zeggen niets. Bij de schermregels is *0.21* de rekenwijze van de app tot en met 0.21
(`scherm:…-oud`).

| Meting | 0.21 (s) | 0.22 (s) | Sneller | Piek 0.21 (MB) | Piek 0.22 (MB) |
|---|---:|---:|---:|---:|---:|
| `stap:combineren` | 6,20 | 2,22 | 2,8× | 1363 | 1191 |
| `stap:dualband` | 3,60 | 1,46 | 2,5× | 1066 | 830 |
| `stap:banding` | 8,89 | 3,18 | 2,8× | 712 | 1097 |
| `stap:achtergrond` | 2,27 | 0,70 | 3,2× | 304 | 306 |
| `stap:gradient-punten` | 0,60 | 0,44 | 1,4× | 686 | 471 |
| `stap:kleurbalans` | 0,24 | 0,19 | 1,3× | 228 | 240 |
| `stap:kleurkalibratie` | 0,24 | 0,27 | 0,9× | 228 | 228 |
| `stap:deconvolutie` | 10,08 | 9,56 | 1,1× | 1524 | 1116 |
| `stap:ruis` | 24,73 | 12,87 | 1,9× | 1302 | 1073 |
| `stap:ruis-nlm` | 16,97 | 16,55 | 1,0× | 950 | 696 |
| `stap:verscherpen` | 4,82 | 2,55 | 1,9× | 837 | 609 |
| `stap:sterren-weg` | 3,57 | 2,61 | 1,4× | 915 | 649 |
| `stap:stretch` | 0,28 | 0,20 | 1,4× | 228 | 260 |
| `stap:histogram` | 0,21 | 0,14 | 1,6× | 228 | 228 |
| `stap:lokaal-contrast` | 0,61 | 0,32 | 1,9× | 612 | 381 |
| `stap:verzadiging` | 0,79 | 0,28 | 2,8× | 228 | 228 |
| `stap:curven` | 0,37 | 0,18 | 2,1× | 228 | 228 |
| `stap:sterren-kleiner` | 4,17 | 1,87 | 2,2× | 913 | 609 |
| `stap:sterren-terug` | 0,38 | 0,16 | 2,3× | 456 | 228 |
| `stap:lrgb` | 2,62 | 1,56 | 1,7× | 1294 | 1066 |
| `stap:bijsnijden` | 0,25 | 0,11 | 2,3× | 430 | 202 |
| `masker:helderheid` | 0,64 | 0,19 | 3,4× | 228 | 228 |
| `masker:sterren` | 3,19 | 1,52 | 2,1× | 533 | 533 |
| `masker:bereik` | 0,71 | 0,20 | 3,5× | 228 | 228 |
| `masker:kleur` | 0,55 | 0,40 | 1,4× | 304 | 304 |
| `masker:mengen` | 0,18 | 0,12 | 1,5× | 228 | 228 |
| `fits:schrijven` | 0,19 | 0,11 | 1,8× | 228 | 16 |
| `fits:lezen` | 0,35 | 0,12 | 2,8× | 457 | 228 |
| `cr2:decoderen` | 0,39 | 0,40 | 1,0× | 155 | 154 |
| `debayer:mhc` | 0,26 | 0,10 | 2,5× | 228 | 228 |
| `debayer:bilineair` | 0,21 | 0,089 | 2,3× | 228 | 228 |
| `debayer:superpixel` | 0,042 | 0,017 | 2,4× | 57 | 57 |
| `kalibreren` | 0,74 | 0,49 | 1,5× | 304 | 304 |
| `sterren:zoeken` | 0,61 | 0,22 | 2,8× | 228 | 152 |
| `uitlijnen` | 0,001 | 0,001 | 0,9× | 0 | 0 |
| `stapelen` | 7,93 | 4,14 | 1,9× | 193 | 155 |
| `scherm:stf-8bit-vol` | 0,27 | 0,20 | 1,4× | 76 | 87 |
| `scherm:stf-8bit-werkbeeld` | 0,019 | 0,014 | 1,4× | 0 | 0 |
| `scherm:rgb8` | 0,099 | 0,035 | 2,8× | 57 | 57 |

Een preview op volle resolutie van 1094×730 pixels door ruis, stretch, lokaal contrast en
curven (`preview:venster`, venster met rand 1472×1216) kost 1,5 s; dezelfde vier stappen op het
hele beeld ruim 13 s. Niet sneller geworden: NLM en deconvolutie (rekenden al parallel),
CR2 uitpakken (Huffman-decodering is serieel), kleurkalibratie en uitlijnen (al snel). Banding
gebruikt nu meer geheugen (drie kanalen tegelijk: 712 → 1097 MB extra), maar blijft onder de
zwaarste stap (deconvolutie, ruis en combineren rond 1,1–1,2 GB).

Een bewerksessie in de app met een 20 MP-beeld, vijf stappen in de historie en één preview
gebruikt ongeveer 0,7 GB (0.21 en 0.22 gelijk). De werkstroom met vijf stappen op het volle
beeld via `nachtwacht-cli werkstroom`: 31,4 s en 1,76 GB piek (0.21), 16,5 s en 1,54 GB (0.22),
met byte voor byte hetzelfde FITS-bestand.

