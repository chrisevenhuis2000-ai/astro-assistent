# De app, tabblad voor tabblad

Links in de zijbalk staan de tabbladen, gegroepeerd in de volgorde van een avond: *Plannen*
(Vannacht, Doelen), *Opbouwen* (Checklist, Pooluitlijning, Collimatie), *Opnemen* (Apparatuur, Kadreren, Sequentie, en NINA
als de NINA-koppeling aan staat) en *Verwerken* (Stapelen, Projecten, Mozaïek, Combineren, Beeld, Bewerken, Automatisch). *Instellingen* staat onderaan. Onderaan zet je de rode modus aan (`Ctrl+R`): alles
wordt dan rood op zwart, zodat je ogen aan het donker gewend blijven. Hoe fel het rood is, stel
je in bij *Instellingen*. Nightgazer onthoudt de grootte van het venster en het laatste tabblad.

Bovenin staat een balk zoals in een browser:

- Links het **Nightgazer-logo**, boven de zijbalk. Klikken gaat naar *Vannacht*.
- **‹ ›** gaan terug en vooruit door de tabbladen die je bekeek (ook `Alt+←` en `Alt+→`); de
  draaiende pijl haalt het weer (en met de NINA-koppeling de NINA-status) opnieuw op.
- De **adresbalk** laat zien waar je bent (*Plannen › Vannacht*). Klik erin of druk `Ctrl+K`
  (of `Ctrl+L`) en typ een tabblad of een doel: `M42`, `Rozetnevel`, `Instellingen`. Enter
  opent het eerste resultaat; een doel opent in *Doelen*.
- **Chips** rechts: NINA (groen = verbonden; alleen met de NINA-koppeling aan), de score van
  vannacht en de maan. Klik erop om naar dat tabblad te gaan. Loopt er een sequentie (of is hij
  net klaar), dan staat links daarvan een chip met het doel en de opname (`M42 12/40`, oranje bij een vraag of pauze, turquoise
  tijdens een flip); klikken gaat naar *Sequentie*. Het halve rondje zet de rode modus aan.
- Daarnaast minimaliseren, maximaliseren en sluiten. Slepen in de balk verplaatst het venster,
  dubbelklikken maximaliseert; aan de randen maak je het venster groter of kleiner.

**Eigen aansturing is de standaard.** Nightgazer stuurt montering, camera, focuser, filterwiel
en PHD2 zelf aan (*Apparatuur*, *Sequentie*). Een nacht gaat dan zo: *Apparatuur* (verbinden) →
*Pooluitlijning* → *Scherpstellen* (op *Apparatuur*) → *Kadreren* → *Sequentie* →
*Automatisch*. Het welkomstvenster en de *Checklist* volgen dezelfde volgorde. Werk je liever met
NINA, zet dan bij *Instellingen › NINA* de **NINA-koppeling** aan: dan verschijnen het tabblad
*NINA*, de NINA-chip, de knoppen *Zet in NINA-sequence* en *Plan naar NINA* op *Doelen* en de
NINA-start bij *Automatisch*. Installaties van vóór deze versie die al een NINA-adres hadden,
houden de koppeling aan; nieuwe installaties beginnen zonder.

Waar je een bestand opent, kun je het pad typen, op *Bladeren…* klikken, het op het venster
slepen of het kiezen uit *Recent* (de laatste acht).

## Vannacht

Is het vannacht (of morgen, overmorgen) de moeite om op te bouwen?

- **Oordeel**: *Goede nacht*, *Wisselend* of *Geen goede nacht*, met een score uit bewolking,
  maan, dauw en wind.
- **Echt donker**: van het einde tot het begin van de astronomische schemering. In de zomer
  wordt het in Nederland soms niet helemaal donker; dat staat er dan bij.
- **Maan**: fase, op- en ondergang.
- **Dauw**: waarschuwt als de temperatuur binnen 3° van het dauwpunt komt (dauwband aan).
- **Wind**: gemiddeld en in vlagen.
- **De hemel vannacht**: een koepel in 3D met de echte hemel boven jouw plek: de heldere sterren
  in hun eigen kleur, de sterrenbeelden (wijs er een aan voor de naam), de Melkweg als er geen
  maan is, de schemering in het westen en oosten, de maan en de bewolking uit de verwachting.
  Oranje is je balkonhorizon, de lijnen zijn de banen van de maan en van de twee beste doelen (of
  de doelen uit je nachtplan). Sleep om te draaien, dubbelklik om terug te gaan.
- **De nachtklok**: met de schuif onder de koepel kies je een tijdstip, met de knop ernaast speel
  je de nacht af. Alle grafieken op het tabblad lopen met een lijn mee; klikken of slepen in een
  grafiek zet de klok ook.
- **De ring om de score**: één streepje per uur van de nacht, gekleurd naar hoe goed dat uur is.
- **Bewolking per uur**: een vlak door de nacht, met eronder de score (groen, oranje, rood).
- **Temperatuur en dauwpunt**: twee lijnen; waar ze binnen 3° van elkaar komen kleurt de ruimte
  ertussen rood.
- **Donker en maan**: tijdlijn met zon onder, echt donker, maan op en het beste venster.
- **Weer per uur** (inklapbaar): bewolking laag, midden en hoog, temperatuur, dauwpunt, neerslag,
  wind.

Het weer komt van [Open-Meteo](https://open-meteo.com). *Vernieuwen* haalt het opnieuw op. De
laatste verwachting wordt bewaard: zonder internet zie je die, met erbij van wanneer hij is.

## Doelen

Een lijst van mooie objecten (plus je eigen doelen), gesorteerd op **score**: 0 tot 100 voor
hoe goed het doel vannacht bij jouw opstelling past. In de score tellen mee: bruikbare uren in
het donker boven je horizon (tot 45 punten, vol bij 6 uur), hoogste stand (tot 20, vol vanaf
65°), de maan (tot 15, minder als hij vol is en dichtbij staat) en hoe het in je beeld past (tot
20, het best tussen 20% en 90% van het beeldveld). Klik op een kolomkop om anders te sorteren.
De kolom *Hoogte* tekent de hoogte van elk doel door de nacht, met de bruikbare uren gevuld; in een
smal venster valt die kolom weg.

**Zoeken**: typ in het zoekveld een naam (M101, NGC 7000, IC 1396, C49 voor Caldwell,
Sh2-155) of een bijnaam (Rozetnevel, Crescent). De tabel toont je eigen doelen die passen;
daaronder staan treffers uit een catalogus van ruim 4000 objecten (OpenNGC), met *Toevoegen*.
Staat het er niet bij, dan zoekt *Online opzoeken…* de naam op bij CDS (Simbad, NED, VizieR);
daarvoor is internet nodig.

Rechtsboven staan, naast *Zet in NINA-sequence*, twee knoppen voor het gekozen doel:
*Richten en centreren…* (als montering en camera verbonden zijn; zie
[Plate solving](#plate-solving)) en *Kadreren* (het beeldveld op de sterrenkaart, zie
[Kadreren](#kadreren)).

**Eigen doel…**: voer zelf een naam, RA en Dec (J2000, bijvoorbeeld `21:11:48` en
`+59:59:00`, of in graden) en de grootte in. Een eigen doel krijgt het label *eigen* en kun je
weer verwijderen.

**Nachtplan**: vink in de kolom *Plan* twee of meer doelen aan. Nightgazer verdeelt de donkere
tijd: wie het eerst ondergaat gaat eerst, en elk doel krijgt een eerlijk deel zolang een ander
nog tijd nodig heeft. De tijdlijn toont per doel wanneer het bruikbaar is (dun) en wanneer het
aan de beurt is (blok). *Plan naar NINA* zet doel 1 in de eerste target-container van de
geladen sequence, doel 2 in de tweede, enzovoort; de wisseltijden stel je in NINA in.

Kies een doel en je ziet:

- **Hoogte door de nacht**: de hoogtecurve met je balkonhorizon, de maan en het moment van de
  meridian flip.
- **In beeld**: een echte survey-opname (DSS2 of Pan-STARRS) met het kader van je camera erop,
  of de foto uit het Wikipedia-artikel. Versleep het kader en draai het met het muiswiel.
  *Midden* zet het terug op het object. Die uitsnede wordt per doel onthouden.
- **Zet in NINA-sequence**: stuurt het doel met jouw uitsnede (coördinaten en draaiing) naar
  NINA, in de eerste target-container van de geladen sequence. Je bevestigt eerst, want wat
  daar stond wordt vervangen.

De beelden worden één keer gedownload en daarna uit de cache gehaald, dus ze werken ook
zonder internet.

## Oefenen

Een hele nacht nadoen zonder apparatuur, met een nagebootste telescoop, camera en PHD2 onder de echte
sterrenhemel. Kies wanneer de nacht begint en hoe lastig hij is, en volg de route van elf stappen; elke
stap kun je zelf doen of laten voordoen. De gewone tabbladen werken dan op de oefenopstelling, met
bovenaan een strook met de klok, het tempo (1×, 10×, 60×), de *Telescoop* en *Stoppen*. Je eigen
instellingen en opnames blijven ongemoeid. Zie [Oefenen zonder telescoop](oefenmodus.md).

## Checklist

Opbouw, uitlijnen, sequence en afbouw om af te vinken. Per nacht bewaard; *Alles uitvinken*
begint opnieuw. Elke groep toont hoeveel er af is; een groep die helemaal af is klapt dicht.
Zonder NINA-koppeling volgt de lijst de eigen aansturing (Apparatuur → Pooluitlijning →
Scherpstellen → Kadreren → Sequentie → Automatisch, met flats via *Apparatuur › Flats*); met de
koppeling aan staat de oude NINA-lijst (met TPPA) er.

## Pooluitlijning

Bovenaan staat de **meethulp met plate solving**: Nightgazer meet de werkelijke as van de
montering uit drie opgeloste opnames en laat zien welke kant de knoppen op moeten. Een
stappenbalk volgt de vijf stappen: *Apparatuur controleren → Drie punten → Uitkomst → Bijstellen
→ Klaar*.

1. **Apparatuur controleren.** Groen/rood: camera verbonden, montering verbonden en niet
   geparkeerd (of *Uuras met de hand draaien* aangevinkt), sterrencatalogus aanwezig.
   Instellingen (bewaard): **stap tussen de punten** (standaard 15°; 20° is ongeveer twee keer
   zo nauwkeurig maar vraagt meer vrije hemel), **richting** (naar het westen of oosten),
   **beginpunt** (*waar hij nu staat* of *kies* met uurhoek en declinatie), **belichting**,
   **tolerantie** (standaard 1′; 1′ is ruim genoeg op 731 mm met guiding), **refractie**
   (standaard aan, met luchtdruk uit je hoogte en 10 °C, of zelf in te vullen) en
   **uuras met de hand draaien**. Onder de knoppen staan de drie punten vooraf, met de hoogte
   van elk punt tegen de grens daar (je balkonhorizon of de minimumhoogte van de montering);
   een punt achter de meridiaan, voorbij ±6 uur of onder de horizon wordt vooraf geweigerd,
   zonder dat de montering beweegt.
2. **Drie punten.** *Meten starten* richt (of vraagt je de uuras te draaien), belicht en lost
   op; per punt staat de stand (*richten…*, *belichten 40 %*, *oplossen…*, *opgelost*). Lukt
   een punt niet (wolken), dan probeert hij het nog twee keer en slaat het dan over; met twee
   punten komt er een uitkomst met een waarschuwing, met minder stopt hij netjes.
3. **Uitkomst.** Rechts een roos (doel) met de fout als stip, de getallen groot (*HOOGTE*,
   *AZIMUT*, totaal en onzekerheid) en per as de richting, **gezien van achter de montering,
   kijkend naar de pool**: *hoogteknop zo draaien dat de as omhoog/omlaag gaat* en *met de
   azimutknoppen de kop naar links/rechts draaien*. Voor de CEM25P staat eronder welke knop dat
   is. Kies *Bijstellen* of *Klaar zonder bijstellen*.
4. **Bijstellen.** Nightgazer blijft op het derde punt opnames maken (elke paar seconden) en
   rekent de fout opnieuw uit terwijl je draait; de stip laat een spoor achter. Binnen de
   tolerantie wordt alles groen: zet de knoppen vast en klik *Klaar*.
5. **Klaar.** *Van 12,3′ naar 0,6′*. Het volgen staat weer zoals het was. *Opnieuw drie punten
   meten, zonder bijstellen* is de controle dat er niets verschoven is bij het vastzetten
   (driftvrij); *Alleen controleren* doet hetzelfde zonder eerst bij te stellen.

*Afbreken* kan altijd: de belichting en beweging stoppen en het volgen gaat terug. Onderaan
staat het **logboek** van de meting en de **geschiedenis** (datum, fout, onzekerheid, controle of
meting). De telefoonpagina toont tijdens het meten en bijstellen de roos en de getallen
(alleen kijken). Hoe het rekenen werkt staat in [algoritmen](algoritmen.md#pooluitlijning).

Daaronder, ingeklapt, staat de **handmatige hulp**:

- **Stap 1, grof met de poolzoeker**: waar Polaris in de poolzoeker van de CEM25P moet staan,
  als live klokstand, met de echte sterren eromheen (omgekeerd, zoals door de zoeker).
- **Zoekkaart voor het blote oog**: Grote Beer en Cassiopeia, om de pool te vinden.
- **Stap 2, fijn met plate solving** (de meethulp hierboven; met NINA kan TPPA ook).
- **Stap 3, controleren.**

## Collimatie

Voor de Mak-Newton. Eerst grof met laser of Cheshire, dan de sterrentest:

1. Zet een heldere ster in het midden en zet de focus flink uit (een "donut").
2. *Opname* met de camera die op *Apparatuur* verbonden is, of open een bestand, of sleep het
   op het venster. (Staat de NINA-koppeling nog aan, dan heet de knop *Opname via NINA* en
   staat bovenaan een melding met de knop *NINA-koppeling uitzetten*; die melding staat ook op
   *Checklist* en *Pooluitlijning*.)
3. Nightgazer meet hoe ver de schaduw van de vangspiegel uit het midden zit en in welke
   richting.
4. Geef aan wat je deed (*Schroef 1 linksom*, enzovoort) en meet opnieuw. De lijst *Metingen*
   laat zien of elke draai hielp.

Met *Live* neemt hij steeds opnieuw op en meet, tot je het uitzet. Links staan de stappen kort
onder elkaar; klik op een stap voor de uitleg.

## Stapelen

Van de subs van een nacht naar één gestapeld beeld, zonder opdrachtregel.

1. Kies de map van de nacht (*Bladeren…*). Nightgazer zoekt tot drie mappen diep naar FITS- en
   Canon **CR2**-bestanden en herkent lights, darks, flats en bias aan de header van NINA
   (`IMAGETYP`) of aan namen als `darks` of `flat_001.cr2`.
2. Onder **Gevonden** zie je per soort en object het aantal, de belichting, de ISO en het
   formaat. Onder **Plan** staat wat er gaat gebeuren: welke masters hij maakt en wat hij uit de
   bibliotheek haalt. Hij stapelt het object met de meeste subs; lights van een ander object of
   met een andere ISO laat hij weg (*overgeslagen* toont welke). Wil je alle objecten van een
   nacht in één keer, gebruik dan *Automatisch*.
3. **HDR**: heb je van hetzelfde object ook kortere (of langere) subs geschoten, bijvoorbeeld
   120 s voor de nevel en 10 s voor de kern van M42, dan stapelt Nightgazer elke belichting apart,
   met de passende darks, en voegt ze daarna samen. Waar de lange stapel verzadigd is, komt het
   beeld uit de korte, geschaald op de gemeten helderheidsverhouding en met een zachte overgang.
   Het resultaat is `<object>_hdr.fits`; de losse stapels staan ernaast.
4. **Stapelen**: masters maken, kalibreren, debayeren, uitlijnen en stapelen (subs met een veel
   slechtere FWHM vallen af). Alles komt in `<nacht>\nightgazer\`, het eindbeeld als
   `<object>_stapel.fits` (of `_hdr.fits`). Met *Bewerken* ga je er meteen mee verder.
5. **Meerdere filters** (monocamera met filterwiel, smalband): staan er lights met verschillende
   `FILTER` in de map, dan toont *Gevonden* het filter bij elke groep (*Lights · Hα*,
   *Flats · OIII*) en *Plan* een tabel per filter: aantal lights, belichting en integratietijd,
   flat (aantal frames, *bibliotheek*, of oranje *geen flat*) en darks. Flats tellen alleen voor
   lights met hetzelfde filter; darks en bias voor alle filters. Na het stapelen staat er een
   kaart **Per filter**: per filter de gebruikte subs, integratie, of er een flat was en de
   uitlijning op de referentie (*referentie*, of het aantal gekoppelde sterren, de restfout en
   de draaiing). Daaronder het gemeenschappelijke deel na bijsnijden en het eerste kleurbeeld.
   **Combineren…** zet de uitgelijnde masters in het tabblad *Combineren*. Uitleg en
   bestandsnamen: [beeldverwerking.md](beeldverwerking.md#mono-smalband-en-dualband).
6. **Kwaliteit per sub**: na het stapelen zie je per sub de belichting, de FWHM, het gewicht in
   de stapel, de verschuiving ten opzichte van de referentie (*dx, dy*: zo zie je of het
   ditheren werkte), het aantal door de cosmetische correctie vervangen pixels (*Pixels*) en
   waarom een sub is overgeslagen (onscherp of niet uit te lijnen). Het aantal sterren en de
   ruis staan in de tooltip van de naam. Een FWHM ver boven de
   mediaan kleurt oranje. Erboven staan de samenvatting van de cosmetische correctie, de lokale
   normalisatie, de gemeten dithering en bij drizzle de dekking (minimum en mediaan) en het
   aantal gaten; waarschuwingen in oranje.

**Stapelopties** (onder *Plan*; worden meteen bewaard en gelden ook voor *Automatisch*):

| Optie | Standaard | Wat het doet |
|---|---|---|
| Cosmetische correctie | aan | Hete pixels uit de master dark (drempel 3 tot 10σ, standaard 5) en dode pixels uit de flat vervangen, vóór het debayeren. Werkt alleen als er een master dark is, tenzij *ook per frame zoeken* aan staat. |
| … ook per frame zoeken | uit | Hete en koude pixels in elke sub zelf zoeken (drempel 4 tot 12σ, standaard 6); voor een warme nacht of zonder darks. Sterkernen worden overgeslagen. |
| Lokale normalisatie | uit | De achtergrond van elke sub per vak (64 tot 512 px, standaard 128) gelijk aan de referentie; *ook de schaal* trekt ook de helderheid gelijk aan de hand van sterren. |
| Drizzle | uit | *Bayer 1×*: kleur rechtstreeks uit het mozaïek. *2×* en *2× Bayer*: fijner rooster voor onderbemonsterde sterren. *pixfrac* 0,3 tot 1 (standaard 0,8; Bayer 1× gebruikt 1). |

Bij drizzle staat eronder een advies met een stip (groen, oranje, rood) op basis van het aantal
subs in de map en de laatst gemeten dithering en FWHM. Drizzle vraagt dithering en tientallen
subs; met minder dan 15 subs of zonder dithering slaat Nightgazer drizzle over en blijft de
gewone stapel het resultaat, met een opmerking in het verslag. Het drizzle-beeld heet
`<object>_drizzle_2x.fits` (of `_bayer`, `_2x_bayer`), met `…_dekking.fits` ernaast; zonder HDR
is het drizzle-beeld het resultaat, met HDR blijft de HDR-samenvoeging (uit de gewone stapels)
het resultaat. Zie [beeldverwerking.md](beeldverwerking.md) voor uitleg.

Tijdens het stapelen stopt **Afbreken** na het frame of de strook waar hij mee bezig is.

**Masterbibliotheek.** Master darks en bias worden bewaard per ISO, belichting en formaat (in de
gegevensmap, onder `masters`). Heeft een nacht geen eigen darks of bias, dan pakt Nightgazer de
passende master uit de bibliotheek. Met *Darks en bias importeren…* zet je losse darks en bias
uit een oude map (FITS of CR2) er in één keer in.

Over CR2: Nightgazer leest het ruwe sensorbeeld zelf (alleen het actieve deel), met belichting,
ISO en tijdstip uit de EXIF. Dit is nieuw en nog niet op veel camera's getest; meld het als een
bestand niet opent.

**Verwerping en keuren** (onderaan de kaart *Stapelopties*). Bij *Verwerping* kies je hoe
uitschieters per pixel worden weggehaald: *Winsorized sigma* (standaard, goed vanaf ongeveer 10
subs), *Sigma clipping*, *Lineaire fit* (vanaf 20 subs, en als de hemel in de loop van de nacht
lichter of donkerder werd), de *ESD-toets* (vanaf 25 subs; bepaalt zelf hoeveel waarden
uitschieters zijn), *Percentiel* (minder dan 8 subs), *Min/max* (gooit altijd de laagste en
hoogste weg) of *Geen*. Bij *Subs keuren vóór het stapelen* stel je in welke subs afvallen;
dat zijn dezelfde regels als in het tabblad *Subs keuren* hieronder.

## Subs keuren

Hier bekijk en beoordeel je de losse opnamen van een nacht voordat je stapelt. Kies de map van
de nacht en druk op **Meten**. Nightgazer leest alle lights (FITS of CR2; ruwe opnamen van de
6D worden per vier pixels samengenomen) en meet van elke sub:

| Kolom | Wat het is | Wat een afwijking betekent |
|---|---|---|
| Sterren | aantal gevonden sterren | veel minder dan de rest: wolk of dauw |
| FWHM | dikte van de sterren in pixels (mediaan) | hoger: seeing, wolk, uit focus |
| Ecc. | eccentriciteit, 0 = rond | boven ongeveer 0,5: wind, volgfout, een stoot |
| Hemel | achtergrond ten opzichte van de mediaan van de nacht | hoger: maan, schemering, een lamp |

Waarden die opvallen zijn geel. De stip vooraan is groen (doet mee), rood (afgekeurd) of grijs
(opzij gezet); wijs het oordeel aan voor de reden.

**Regels.** *Standaard* keurt alleen duidelijk wazige subs af (FWHM boven 1,6 × de mediaan),
zoals het stapelen altijd al deed. *Streng* is voor wie genoeg subs heeft: FWHM boven 1,3 ×,
eccentriciteit boven 0,6, minder dan 0,6 × het aantal sterren, hemel boven 1,5 ×. Met de
vinkjes en schuiven maak je je eigen regels. De regels worden bewaard en **gelden ook bij het
stapelen** (in *Stapelen*, *Projecten* en *Automatisch*): wat hier afvalt, doet daar niet mee.

**Blink.** Rechts zie je de gekozen sub. Met de pijltjestoetsen of ◀ ▶ blader je, met
*Afspelen* (spatie) lopen ze als een filmpje achter elkaar, 1 tot 10 per seconde. Alle subs
hebben dezelfde stretch, zodat een wolk, dauw of een lichtere hemel meteen opvalt. Met
*Afkeuren* of *Toch houden* (toets X) gaat je eigen oordeel voor de regels.

**Opzijzetten.** *Afgekeurde opzijzetten* verplaatst de afgekeurde subs naar een map
`afgekeurd` naast de opnamen. Er wordt niets weggegooid, en het stapelen slaat die map over.
Dat is ook de manier om een sub die je zelf hebt afgekeurd buiten de stapel te houden. Met
*Alles terugzetten* staan ze weer op hun plek.

**Scherpte over het veld.** De kaart linksonder verdeelt het beeld in 5 × 5 vakken met de
FWHM per vak, voor de hele nacht (gemiddeld, betrouwbaarder) of voor de gekozen sub. Daaronder
staat het oordeel:

- **Tilt**: de sterren worden naar één kant dikker; de pijl wijst naar die kant. De sensor
  staat dan scheef ten opzichte van het beeldvlak: een scheve adapter of T-ring, of een
  focuser die doorzakt onder het gewicht van de camera. Onder 5% is niets aan de hand, boven
  10% is het de moeite waard om er iets aan te doen.
- **Hoeken dikker dan het midden**: veldkromming of coma. Bij de Mak-Newt hoort dat klein te
  zijn; anders is de collimatie of de afstand tot de sensor niet goed.
- **Midden dikker dan de hoeken**: er is op de rand scherpgesteld in plaats van op het midden.

Er zijn minstens 40 sterren per sub nodig. Een nevel die een deel van het veld vult kan de
kaart vertekenen; kijk dan naar een nacht op een sterrenveld.

**Belichtingsadvies.** Staan er in de map van de nacht ook minstens twee bias-opnamen met
dezelfde ISO als de lights, dan komt er rechts een kaart *Belichtingsadvies*. Nightgazer meet
de uitleesruis uit het verschil van de twee bias-opnamen en de ruis van de hemelachtergrond
uit een light, en rekent daaruit uit vanaf welke sublengte de uitleesruis er niet meer toe
doet. Je krijgt één advies (5% verlies ten opzichte van oneindig lange subs), de ondergrens
(10%) en de lengte waarboven langer niets meer oplevert (2%), met een tabel van het verlies
bij 30 s tot 10 min. Het advies geldt voor deze ISO en deze hemel: bij een donkerdere hemel
of een smalbandfilter horen langere subs. Twee bias-opnamen maak je in een paar seconden met
de kortste sluitertijd; de flats-assistent en de sequencer doen dat al als je bias aanzet.

## Projecten

Een doel over meerdere nachten. In Nederland haal je zelden genoeg uren in één nacht; hier zie
je per doel hoeveel je al hebt en maak je van alle nachten samen één stapel.

Er valt niets aan te maken: een **project** is een doel (`OBJECT` in de header) met alle nachten
waarin er lights van zijn. Bovenaan staat de **map met de nachten**: de map waarin elke nacht
een eigen map heeft (`…\2026-01-15\`), standaard die van *Automatisch* of van de sequencer.
*Vernieuwen* doorzoekt hem opnieuw; alleen nieuwe of gewijzigde nachten worden gelezen (de
inhoud van een nacht staat in `<nacht>\nightgazer\inhoud.json`). Namen als `M 42`, `m42` en
`M-42` tellen als hetzelfde doel.

- **Doelen** (links): per doel de opgenomen belichting, het aantal nachten en lights, en of er
  al samen gestapeld is. Oranje betekent dat er werk ligt: *nog niet samen gestapeld* of *nieuwe
  opnames sinds de laatste stapel*. Met een doel in uren staat er een voortgangsbalk onder.
- **Doel** (rechts): vink *Doel* aan en vul in hoeveel uur belichting je wilt. De balk en *nog
  3,5 u* laten zien hoe ver je bent. Dit doel is voor je eigen overzicht; de sequencer stopt
  pas vanzelf als je daar bij het doel de stopvoorwaarde *Totaal over alle nachten* aanzet
  (zie [Sequentie](#sequentie)).
- **Nachten**: per nacht de lights, de belichting en hoeveel flats, darks en bias er in die
  nacht zitten. *geen* bij Flats (oranje) betekent dat de subs van die nacht zonder flat de
  stapel in gaan; een streepje bij Darks of Bias dat de bibliotheek wordt gebruikt als die een
  passende master heeft. Met het vinkje zet je een nacht uit (bijvoorbeeld een nacht met
  sluierbewolking); hij telt dan ook niet mee in het totaal. Na het stapelen staat in de
  laatste kolom hoeveel subs van die nacht zijn gebruikt en de mediaan van hun FWHM.
- **Alle nachten samen stapelen**: elke nacht wordt met zijn **eigen** bias, darks en flat
  gekalibreerd; daarna gaan alle subs samen door het uitlijnen, wegen en stapelen. Dat is beter
  dan de stapels per nacht middelen: het wegwerken van satellieten en vliegtuigen werkt beter
  met meer subs tegelijk, en een heldere nacht telt vanzelf zwaarder dan een nacht met maan.
  De stapelopties van *Stapelen* (cosmetische correctie, lokale normalisatie, drizzle) gelden
  ook hier. Korte en lange belichtingen blijven aparte groepen (HDR) en filters aparte
  masters, net als bij één nacht. *Afbreken* stopt na het frame waar hij mee bezig is.
- **Laatste stapel**: het resultaat met *Bewerken* en *Bekijken*, en bij meerdere filters
  *Combineren…*. Het staat in `<map>\nightgazer\projecten\<doel>\`; de masters van een
  nacht staan in `<nacht>\nightgazer\`. Daaronder de kwaliteit per sub.

Staat bij *Automatisch* **Ook alle nachten van hetzelfde doel samen stapelen** aan (standaard),
dan gebeurt dit vanzelf na elke nacht waarin een doel voorkomt dat je al eerder opnam, en zit
het beeld van alle nachten samen ook in de mail.

Let op: lokale normalisatie is bij meerdere nachten vaak de moeite waard (elke nacht heeft een
andere hemelachtergrond), en een nacht met een ander beeldformaat (andere camera of uitsnede)
doet niet mee. Nachten met een andere ISO mogen wel; de subs worden op elkaar genormaliseerd.

## Mozaïek

Een doel dat niet in één beeldveld past, neem je op als mozaïek: in *Kadreren* kies je
kolommen, rijen en overlap, en de sequencer neemt de panelen een voor een op. Stapel elk paneel
apart (bij *Stapelen*, of per paneel als eigen doel bij *Projecten*). Op dit tabblad voeg je
de gestapelde panelen samen tot één beeld.

1. **Panelen toevoegen…**: kies de gestapelde FITS-beelden, nog lineair (vóór de stretch).
   De volgorde maakt niet uit.
2. Kies zo nodig de instellingen (hieronder) en de naam bij *Bewaren als*.
3. **Mozaïek maken.** Daarna kun je het resultaat meteen openen in *Bewerken* of *Beeld*.

Wat er gebeurt:

- **Plek aan de hemel.** Staat er al een plek (WCS) in het bestand, dan geldt die. Anders lost
  Nightgazer elk paneel op met de eigen plate solver; daarvoor is de sterrencatalogus nodig
  (*Apparatuur* > *Plate solving*).
- **Fijn uitlijnen op sterren.** In de overlap worden de sterren van het ene paneel precies
  op die van het andere gelegd, bovenop de plek uit plate solving.
- **Helderheid gelijktrekken.** Elk paneel heeft zijn eigen hemelachtergrond en doorzicht.
  Nightgazer vergelijkt de panelen in hun overlap en trekt ze gelijk aan het middelste paneel.
- **Vloeiende overgang.** In de overlap loopt het ene paneel geleidelijk over in het andere,
  over de breedte bij *Overgang* (in procenten van een paneel). Houd die kleiner dan de
  overlap waarmee je hebt opgenomen; met 20% overlap is de standaard van 8% goed.

Instellingen:

- **Grootte**: 100% is even scherp als de panelen. Een mozaïek van 2 × 2 velden van de 6D is
  dan ongeveer 70 megapixel en vraagt een paar GB geheugen; kies 50% als dat te veel is.
- **Altijd opnieuw oplossen**: negeert een plek die al in het bestand staat.
- **Ook een versie met de namen van de objecten**: bewaart naast het mozaïek
  `<naam>_annotatie.jpg` met een cirkel en de naam bij elk object uit de catalogus (Messier,
  NGC, IC) en een kompas met noord en oost.

In de tabel onder *Resultaat* zie je per paneel waar de plek vandaan kwam, op hoeveel sterren
fijn is uitgelijnd (met de restfout in pixels), wat er aan de helderheid is gedaan en welk deel
van het mozaïek het vult. Een waarschuwing verschijnt als een paneel met geen enkel ander
overlapt of te weinig gezamenlijke sterren heeft.

Grenzen: de panelen moeten gestapelde beelden zijn (geen losse subs); gradiënten binnen een
paneel haal je er het beste eerst uit (stap *Gradiënt* in *Bewerken*), anders zie je ze terug
als vlakken; het resultaat is rechthoekig met lege hoeken waar geen paneel lag, snijd dat bij
in *Bewerken*.

## Combineren

Masters per filter (mono of smalband), of één dualbandopname van een kleurcamera, tot een
kleurbeeld. Links de bronnen en instellingen, rechts een **voorbeeld** dat bij elke schuif
meteen meeloopt (op een verkleinde kopie van hooguit 900 pixels; lineaire resultaten worden
voor het bekijken gekoppeld gestretcht).

Waarom een eigen tabblad: *Bewerken* werkt op één beeld met één historie; combineren begint met
meerdere bestanden. Het resultaat gaat daarna als één beeld naar *Bewerken*. Dezelfde
berekeningen bestaan ook als stappen in *Bewerken* (groep *Kanalen*), voor werkstromen en
scripts.

**Soort** (knoppen bovenaan): *RGB*, *LRGB*, *Smalband (palet)* of *Dualband (één
kleurenopname)*.

**Bronnen.** Een vak per bron (L, R, G, B, Hα, OIII, SII), met een tekstveld en **…** om een
bestand te kiezen. Welke vakken je ziet hangt van de soort af; bij een palet met *Natuurlijke
sterkleuren* komen R, G en B erbij. Ingevulde vakken die bij deze soort niet zichtbaar zijn,
worden wel geladen (*Ook geladen: …*). Na een stapel met meerdere filters staan de uitgelijnde
masters er vanzelf in (ook na een herstart: de laatste stapel wordt onthouden).

- **Eerst op elkaar leggen**: legt de bronnen op één referentie (L, anders Hα, anders de beste
  sterren) en snijdt bij. Niet nodig voor masters uit één stapel van *Stapelen*. Uit staat en de
  bronnen zijn even groot maar verschoven? Dan staat er een oranje waarschuwing (*G ligt 5,1 px
  naast R*). Verschillende maten geven een fout met dezelfde tip.
- **Uit map…**: vult de vakken uit een map met `…_uitgelijnd.fits` (of anders `…_stapel.fits`),
  op het filter in de header.
- **Laatste stapel**: de masters van de laatste keer stapelen in deze sessie.
- **Laden**: opnieuw inlezen (na het typen van een pad gebeurt dat ook bij Enter).
- Bij *Dualband*: één vak **Kleur** voor de (lineaire) stapel van de kleurcamera, gedebayerd of
  nog als Bayer-mozaïek.

Onder de knoppen: waar de bronnen vandaan komen, de grootte, en bij uitlijnen per bron de
gekoppelde sterren, restfout, verschuiving en draaiing.

**Instellingen bij RGB en LRGB.**

| Instelling | Bereik | Standaard | Wat |
|---|---|---|---|
| Gelijktrekken | uit / achtergrond gelijk / lineaire fit | achtergrond gelijk | hemelachtergrond van de kanalen gelijk; *lineaire fit* past ook de schaal aan |
| Naar kanaal | R / G / B | G | bij lineaire fit: het kanaal waar de andere naartoe gaan |
| Gewicht R, G, B | 0..3 | 1 | eerste witbalans |
| Aandeel L (LRGB) | 0..1 | 1 | 1 = helderheid alleen uit L, 0 = alleen uit RGB |
| Verzadiging (LRGB) | 0..2,5 | 1 | schaalt de kleur (a\*, b\*) |
| Kleurruis (LRGB) | 0..1 | 0,3 | vervaagt alleen de kleur |
| Kleur volgt de helderheid (LRGB) | aan/uit | aan | verzadiging gelijk houden waar L afwijkt van RGB |

**Instellingen bij een palet.**

| Instelling | Bereik | Standaard | Wat |
|---|---|---|---|
| Palet | SHO, HOO, HSO, OSH, eigen formule | SHO (HOO zonder SII) | welke bron welke kleur wordt; de formule staat eronder (*R = SII G = Hα B = OIII*) |
| Formule (eigen) | per uitgang R, G, B: Hα, OIII, SII elk −1..3 | het laatst gekozen palet | vrije gewogen som; negatief mag (aftrekken) |
| Balans | uit / signaal gelijk (lineair) / elke bron apart strekken | signaal gelijk | zwakke OIII en SII op gelijke hoogte met Hα |
| Gewicht Hα, OIII, SII | 0..4 | 1 | na de balans |
| Groen minder | 0..1 | 0 | ontzadigt alleen groene tinten |
| Groen → goud | 0..1 | 0 | draait groen naar geel-oranje |
| Magenta minder | 0..1 | 0 | ontzadigt alleen magenta |
| Natuurlijke sterkleuren | aan/uit | uit | sterren apart, terug met kleur uit R, G, B (of wit) |
| Sterren | 0..2 | 1 | helderheid van de teruggezette sterren |

**Instellingen bij dualband.**

| Instelling | Bereik | Standaard | Wat |
|---|---|---|---|
| Overspraak corrigeren | aan/uit | aan | Hα en OIII uit alle drie de kanalen oplossen; uit = Hα = R, OIII = (G+B)/2 |
| Respons van de sensor (inklapbaar) | zes schuiven 0..1,5 (*Hα in R/G/B*, *OIII in R/G/B*) | 1,00/0,08/0,03 en 0,06/0,70/0,55 | benadering, geen fabriekswaarde; *Standaard* zet ze terug |
| Resultaat uit het mozaïek | aan/uit | uit | alleen bij een Bayer-mozaïek: halve resolutie zonder debayer-menging (het voorbeeld is altijd superpixel) |
| Palet | HOO / eigen formule (Hα, OIII) | HOO | |
| Balans, gewichten | zoals bij een palet | | |
| Sterren wit | aan/uit | uit | sterren apart van de nevel, wit terug |

**Resultaat.**

- **Openen in Bewerken**: maakt de combinatie op volle resolutie, bewaart hem als FITS naast de
  eerste bron (`<object>_SHO.fits`, `_HOO`, `_RGB`, `_LRGB`, of `<naam>_dualband_HOO.fits`) en
  opent hem in *Bewerken*. Of het beeld lineair is staat in de header (`NGLINEAR`); *Bewerken*
  neemt dat over, zodat bijvoorbeeld een LRGB niet nog eens als lineair wordt gestretcht.
- **Opslaan als…**: FITS, 16-bit TIFF, PNG of JPG. Lineaire beelden worden voor TIFF, PNG en JPG
  automatisch (gekoppeld) gestretcht; FITS blijft zoals hij is.

Het volle resultaat kan iets afwijken van het voorbeeld: ruis en signaal (voor de balans) worden
op het verkleinde beeld gemeten.

## Beeld

Een FITS-bestand bekijken zonder het te veranderen (*schermstretch*). Open een bestand of sleep
het op het venster.

- **Zoomen**: muiswiel (of knijpen op een touchpad) zoomt in rond de muis, slepen verschuift,
  dubbelklik toont weer het hele beeld.
- *Auto* rekt het beeld automatisch op; *Per kanaal* maakt de achtergrond neutraal grijs.
- Sliders voor **zwartpunt**, **middentonen** en **witpunt**, met een histogram en de
  stretchcurve.
- De FWHM van de sterren in het midden van het beeld.
- *Opslaan als PNG (16 bit, met deze stretch)*.

## Bewerken

Hier maak je van een gestapeld beeld een eindbeeld, stap voor stap, met direct een voorbeeld.
Het scherm heeft drie kolommen met de procesconsole eronder. Alles wat je ziet kun je ook
typen of als script draaien.

### Meerdere beelden

Zodra er een beeld open is, staat boven het pad een rij **tabjes**: één per open beeld, met
achter de naam het aantal stappen in de historie. *+ Beeld* opent een leeg tabje waarin je een
ander beeld of project opent; `×` sluit het actieve beeld (de bestanden blijven staan). Elk
beeld houdt zijn eigen historie, masker, previews, console en weergave; iconen en de
STF-keuze gaan mee naar een nieuw tabje. Wisselen kan zodra het rekenwerk van het actieve
beeld klaar is. In de console doet `erbij <pad>` hetzelfde als *+ Beeld* en openen.

De andere open beelden kun je in **PixelMath** met één klik als beeld in de formule
gebruiken (zie hieronder).

### Werkbalk

- **Zoom**: `−`, `+`, *Passend* (`Ctrl+0`), *1:1* (`Ctrl+1`, één beeldpixel per schermpixel);
  ook `Ctrl+Plus` en `Ctrl+Min`. Muiswiel zoomt, **spatie of middelste muisknop + slepen** verschuift.
- **STF** (schermstretch, verandert de gegevens niet): *Auto* per kanaal, *Gekoppeld* (zelfde
  stretch voor alle kanalen, echte kleurverhouding) of *Uit*. `F12` zet hem aan en uit.
  **STF → histogram** zet de schermstretch klaar als echte stap *Histogram*.
- **Vergelijk**: *Voor | na* met versleepbare lijn, alleen *Voor* of alleen *Na*
  (`Ctrl+Shift+Z` wisselt).
- **Preview tekenen** (`Alt+N`) en **Masker tonen** (`Alt+K`).

### Links: procesverkenner en iconen

- Alle processen per groep (*Kanalen* met onder meer *PixelMath*, *Lineair*, *Detail*, *Sterren*, *Stretch*, *Na de
  stretch*, *Afwerken*), met
  een zoekveld. Met het sterretje zet je een proces bij je **favorieten** bovenaan.
  Kies je een stap op het verkeerde moment (bijvoorbeeld ruis op een al gestretcht beeld), dan
  zie je een waarschuwing.
- **Iconen**: sleep **◆ Instantie** uit het procespaneel naar het vak *Iconen* om de
  instellingen te bewaren. Een icoon sleep je weer op het beeld om de stap meteen toe te passen;
  dubbelklik laadt hem in het paneel, rechtsklik hernoemt of verwijdert. Iconen blijven bewaard
  en gaan mee in een project.

### Midden: beeld en previews

- Tabbladen boven het beeld: het hoofdbeeld (verkleinde werkkopie, standaard max. 1200 pixels;
  in te stellen onder *Instellingen › Prestaties*) en je
  **previews**. Een preview is een rechthoek die je op het hoofdbeeld tekent; dat stuk wordt op
  **volle resolutie** doorgerekend, zodat je ruis en verscherpen op ware grootte beoordeelt.
  De rechthoeken staan met naam op het hoofdbeeld (klik = openen), rechtsklik op een tabblad
  hernoemt of verwijdert. Wat je toepast, wordt ook op alle previews bijgewerkt. Een preview
  rekent alleen zijn eigen stuk plus een rand die elke stap nodig heeft (bij ruisreductie
  bijvoorbeeld 32 pixels), zodat de rand van de preview er net zo uitziet als op het hele beeld.
  Stappen die het hele beeld meten (automatische stretch, achtergrond, gradiënt, neutrale
  kleurbalans) krijgen die meting van het werkbeeld mee. Zit er een stap bij die in de
  uitsnede zelf meet en daardoor kan afwijken (masked of HDR-stretch, banding, deconvolutie,
  sterren weg, dualband), dan staat in de regel boven het beeld *een stap meet in de
  uitsnede zelf: kan iets afwijken*. Zoomen en verschuiven rekenen niets opnieuw.
- Het voorbeeld wordt een kwart seconde na je laatste schuifbeweging opnieuw berekend.
- Een instantie of icoon kun je op het beeld neerzetten: dan wordt de stap direct toegepast.

### Rechts: proces, masker, historie, werkstroom

- **Procespaneel**: de instellingen van de gekozen stap, met **presets** (ingebouwd en je eigen,
  met *Bewaren*). *Toepassen* (`F5`) zet de stap in de historie, *Standaard* zet alles terug.
- **Histogram**: zwartpunt, middentonen en witpunt per kanaal (RGB of R, G, B apart), met het
  histogram en de overdrachtscurve. Middentonen 0,5 = alleen knippen, het beeld blijft lineair.
- **Masker** (uitklapbaar onder elk proces): bepaalt waar een stap werkt. Wit = volle werking,
  zwart = beschermd. Soorten:
  - *Helderheid*: zwartpunt, witpunt en middentonen van de helderheid (nevel, niet de achtergrond);
  - *Sterren*: sterren gevonden met de wavelets, met groeien en vervagen;
  - *Bereik*: een helderheidsband met zachte randen;
  - *Kleur*: een tint met breedte, bijvoorbeeld rood voor Hα-gebieden;
  - *Getekend*: je tekent hem zelf. Kies **Penseel** en sleep over het beeld: waar je tekent
    werkt de stap. Met **Gum** haal je weer weg, *Leegmaken* begint opnieuw. *Grootte* is de
    straal van het penseel in procenten van de beeldbreedte, *Vervagen* maakt de rand zacht.
    Zet *Tonen* aan om te zien wat je tekent. Het masker ligt vast op het beeld (niet op het
    scherm), dus het klopt ook op volle resolutie, in previews en na inzoomen. Na
    *Bijsnijden* of *Draaien en spiegelen* past een eerder getekend masker niet meer: teken
    daarna opnieuw.

  Met *Omkeren* (`Ctrl+Shift+I`) beschermt hij juist het andere deel, *Sterkte* maakt hem zwakker.
  *Masker aan* (`Ctrl+Shift+M`) schakelt hem tijdelijk uit, *Masker tonen* (`Alt+K`) legt een
  rode waas over de beschermde delen. Het masker wordt bij elke stap opnieuw gemaakt uit het
  beeld van dat moment en gaat mee in de historie, de werkstroom en het project.
- **Historie**: elke toegepaste stap met zijn duur. *Ongedaan maken* (`Ctrl+Z`), *Opnieuw*
  (`Ctrl+Y`), klik op een eerdere stap om terug te springen, rechtsklik om de instellingen van die
  stap opnieuw in het paneel te laden.
- **Werkstroom**: bewaar de stappen onder een naam en pas ze later toe op een ander beeld.
- **Opslaan op volle resolutie** draait alle stappen op het hele beeld en schrijft naast het
  origineel `.bewerkt.fits`, `.bewerkt.png` (16 bit), `.bewerkt.jpg` en `.werkstroom.json`.
  Vink bij de formaten **XISF** aan voor ook een `.bewerkt.xisf` (het open formaat van
  PixInsight, met dezelfde 32-bits gegevens als de FITS). PNG en JPG krijgen het
  **sRGB-kleurprofiel** mee, zodat andere programma's de kleuren hetzelfde tonen.
  Die JSON kun je ook zonder venster draaien met `nightgazer-cli werkstroom` (zie [cli.md](cli.md)).

### Gradiënt, kleur, deconvolutie, ruis en sterren

Elke stap heeft presets (de eerste is *Standaard*), een korte uitleg onder de schuifjes en, waar
dat helpt, een regel met wat hij gemeten of gedaan heeft.

- **Gradiënt (steunpunten)** (*Lineair*): een gladde spline door meetvakken op lege hemel, ook
  voor gloed die geen nette helling is (stadslicht vanaf één rand, vignettering). *Punten
  automatisch kiezen* legt een raster (*Punten per rij*) en gooit vakken weg die op sterren of
  nevel liggen (*Tolerantie*, in σ). *Meetvak* is de grootte van een vak in procenten van de
  beeldbreedte, *Gladheid* 0 gaat precies door de punten. *Aftrekken* is voor lichtvervuiling,
  *Delen* voor vignettering. De punten staan op het beeld: grijs = automatisch, blauw = eigen.
  **Klik** op het beeld zet een punt, klik op een punt haalt het weg (de automatische punten
  worden dan je eigen punten). *Automatisch plaatsen* vult de lijst opnieuw, *Wissen* maakt
  hem leeg. *Achtergrondmodel tonen* laat het model zelf zien in plaats van het resultaat.
  De bestaande stap *Achtergrond* (polynoom) blijft er gewoon naast staan.
- **Kleurkalibratie (fotometrisch)** (*Lineair*): wit uit de kleur van echte sterren. Onder
  *Meten* staan het beeldmidden (RA/Dec, uit de FITS-header of zelf in te vullen; RA in graden
  of als `uu mm ss`) en brandpuntsafstand en pixelgrootte (uit de header, anders uit
  *Instellingen*). **Meten** draait op de achtergrond op het hele beeld, op het punt in de
  historie waar je staat: sterren zoeken, de APASS-catalogus ophalen (één keer internet nodig),
  plate solve en de kleuren vergelijken. Daarna zie je de factoren, hoeveel sterren gebruikt
  zijn, de spreiding en twee grafieken (B−G tegen B−V en R−G tegen r′−V) met de gepaste lijn
  en de witreferentie als streep; wijs een punt aan voor de waarden. De stap zelf vermenigvuldigt
  alleen met de gemeten factoren en zet de achtergrond desgewenst neutraal, dus hij is snel en
  werkt in werkstromen en batch zonder internet. Een stap die nog niet gemeten is doet niets en
  zegt dat in de historie. *Wit*: de zon (G2V) of *Eigen* (B−V en r′−V); na een andere
  witreferentie opnieuw meten. Foutmeldingen zeggen wat er mis is: geen internet, geen positie,
  te weinig sterren of een plate solve die niet lukt (meestal een verkeerde pixelschaal).
- **Deconvolutie** (*Detail*): Richardson–Lucy, maakt sterren en fijn detail scherper. Lineair,
  vóór ruisreductie. *PSF meten aan de sterren* meet de vorm van de sterren in het beeld;
  zonder vinkje stel je *FWHM* (pixels van het volle beeld) en *Moffat-β* zelf in. **PSF meten
  op het hele beeld** meet één keer op volle resolutie en zet die waarden vast in de stap; dan
  gebruiken previews en opslaan precies dezelfde PSF. *Iteraties*, *Regularisatie* (tegen
  ruis-"korrels"), *Ruisdrempel* (waar beeld en model binnen de ruis overeenkomen, stopt hij), *Sterren
  sparen* (geen donkere ringen rond heldere sterren), *Hoeveelheid* en *Elk kanaal apart*. In
  het paneel staat de gemeten PSF (FWHM, β, rondheid, aantal sterren). Op het verkleinde
  werkbeeld zijn sterren te klein om te deconvolueren: het voorbeeld blijft dan ongewijzigd en
  het paneel zegt dat je een **preview** moet tekenen om het effect te zien.
- **Ruis (NLM)** (*Detail*): non-local means, naast de bestaande **Ruis (MMT)**. Middelt pixels
  met een gelijke omgeving, dus randen en filamenten blijven. *Helderheid* en *Kleurruis* zijn
  de sterkte (× de gemeten ruis), *Patch* en *Zoekstraal* bepalen hoe ver hij zoekt, *Sterren
  sparen* houdt sterkernen scherp. Op lineaire data stabiliseert hij eerst de ruis (die groeit
  met het signaal); het paneel zegt of dat gebeurde. In voor/na krijgt *na* bij ruis en
  deconvolutie dezelfde schermstretch als *voor*, zodat je eerlijk vergelijkt.
- **AI-model** (*Detail*): draait een AI-model dat je zelf hebt, als ONNX-bestand (`.onnx`).
  Nightgazer levert geen model mee; de bekende modellen voor sterren weg en ruis hebben een
  eigen licentie (vaak alleen voor niet-commercieel gebruik), dus haal ze zelf op en lees die
  licentie. Kies het bestand bij *Model*; eronder staat wat het model verwacht. *Uitkomst is*
  *het beeld* voor een model dat het beeld verbetert (ruis, scherpte), of *het beeld zonder
  sterren*: dan gaan de sterren apart en zet *Sterren terug* ze later terug. *Hoeveelheid*
  mengt de uitkomst met het origineel. *Tegel* en *Overlap* bepalen de stukken waarin het
  beeld door het model gaat (een model met een vaste grootte kiest de tegel zelf); meer
  overlap geeft minder kans op naden en kost tijd. *Model rekent in* is 0..1 voor de meeste
  modellen. *Lineair beeld tijdelijk stretchen* laat je aan staan voor een lineair beeld: de
  meeste modellen zijn getraind op gestretchte beelden. Het model rekent op de processor;
  probeer het eerst op een preview, want een heel beeld kan lang duren. Werkt een model niet,
  dan zegt de melding waarom (geen ONNX, een invoer die geen beeld is, een uitkomst van een
  andere grootte, of een laag die niet ondersteund wordt).
- **Sterren weg** (*Sterren*): splitst het beeld in een sterloos beeld en een sterrenlaag die
  apart wordt bewaard. *Drempel* (σ), *Groei* van de voetafdruk, *Rand* (zachte rand in
  pixels), *Max. ster* (grootste ster met halo) en *Ruis in de gaten*. Daarna bewerk je de nevel
  zonder dat de sterren meedoen (stretch, lokaal contrast, verzadiging, curven).
  *Sterrenlaag tonen* laat de apart gezette sterren zien.
- **Sterren terug** (*Sterren*): zet de sterren terug. *Hoeveelheid* 0..2 (onder 1 = rustiger
  sterrenveld), *Menging*: *Auto* (optellen als alles nog lineair is, anders screen),
  *Optellen* of *Screen*. Tussen weg en terug volgen de sterren bijsnijden en de stretches die
  per pixel werken (de automatische stretch en *Histogram*). Na een *masked* of *HDR*-stretch,
  of als er geen sterren apart staan, geeft *Sterren terug* een duidelijke melding. Een masker
  op *Sterren weg* laat de gemaskeerde sterren gewoon in het beeld staan.

### Kanalen: combineren, dualband en LRGB

Dezelfde berekeningen als het tabblad *Combineren*, maar als stap, zodat ze in een werkstroom,
script of batch passen. In de vakken staat een pad of `huidig` (het beeld dat nu open is). Een
mozaïek wordt eerst gedebayerd; een bron met dezelfde verhouding maar een andere grootte (het
verkleinde werkbeeld) wordt passend gemaakt.

- **Kanalen combineren**: soort *RGB*, *SHO*, *HOO*, *HSO*, *OSH* of *Eigen formule*; de vakken
  R, G, B of Hα, OIII, SII (met *Natuurlijke sterkleuren* ook R, G, B); *Eerst op elkaar
  leggen*; bij RGB *Gelijktrekken* en gewichten; bij een palet *Balans*, gewichten, de formule,
  *Groen minder*, *Groen → goud*, *Magenta minder*, *Natuurlijke sterkleuren* en *Sterren*.
  Presets: *SHO (Hubble)* (met groen 0,5), *HOO*, *RGB*, *SHO met natuurlijke sterren*.
- **Dualband (Hα/OIII)**: op het open beeld (een kleurstapel). *Uitvoer*: *HOO*, *eigen formule*,
  *alleen Hα* of *alleen OIII* (de laatste twee geven een monobeeld). *Overspraak corrigeren* met
  de zes responsschuiven, *Balans*, formule en *Sterren wit*. Presets: *HOO (standaard)*,
  *Alleen Hα*, *Alleen OIII*, *HOO zonder correctie*.
- **LRGB** (na de stretch): het open beeld is de kleur, het bestand in *L* de luminantie.
  *Aandeel L*, *Verzadiging*, *Kleurruis*, *Kleur volgt de helderheid*. Presets: *Standaard*
  (kleurruis 0,3), *Kleurruis weg*, *Kleurrijker*.

In de console: `proces combineren`, `zet ha D:\pad\Ha.fits`, `zet modus hoo`,
`zet formule 0.3 0 0.7; 0.6 0.4 0; 0 1 0` (rijen R; G; B, getallen met spaties),
`zet gewichten 1/2/1`, `zet matrix 1 0.06; 0.08 0.7; 0.03 0.55` (dualband).

Onder *Werkstroom* staat het voorbeeld **Voorbeeld: nevel apart bewerken** (gradiënt,
deconvolutie, sterren weg, NLM, stretch, lokaal contrast, verzadiging, curven, sterren terug).

### PixelMath, retoucheren en draaien

**PixelMath** (groep *Kanalen*) rekent elke pixel uit met een formule die je zelf typt.

- `T` is het beeld zelf (per kanaal), `R`, `G` en `B` zijn de kanalen. Andere beelden zet je
  onder *Andere beelden* met een eigen naam en een bestand (FITS of XISF); ze moeten even
  groot en uitgelijnd zijn. Onder *Open beelden* staan de andere tabjes klaar om toe te voegen.
- Eén formule voor alle kanalen, of met *Aparte formule voor rood, groen en blauw* drie.
- Rekenen met `+ - * / ^` en haakjes; vergelijken met `< <= > >= == !=` (geeft 1 of 0) en
  `&& || !`; `~x` is `1 - x`; `naam[0]` kiest een kanaal.
- Functies: `min`, `max`, `abs`, `sqrt`, `exp`, `ln`, `log`, `pow`, `clamp`, `iif(voorwaarde,
  dan, anders)`, `mtf(m, x)` (de middentonenfunctie van de stretch), `sin`, `cos`, `floor`,
  `round`. Over een heel kanaal: `mean(T)`, `med(T)`, `sdev(T)`, `min(T)`, `max(T)`. Plaats in
  het beeld: `X()` en `Y()` van 0 tot 1 en `r()`, de afstand tot het midden.
- *Buiten 0..1*: *afkappen*, *herschalen* (het hele bereik terug naar 0..1) of *laten staan*.

Voorbeelden: `T - med(T)` (achtergrond naar nul), `max(T, ha)` (Hα erbij waar die helderder
is), `R + 0.4 * ha` als formule voor rood, `iif(T > 0.8, 0.8, T)` (kernen begrenzen),
`T * (1 - 0.3 * r()^2)` (een vignet). Een fout in de formule staat in rood onder het beeld,
met wat er ontbreekt.

**Retoucheren** (groep *Afwerken*): klik op een vlek in het beeld en er komt een cirkel
omheen; de vlek wordt opgevuld uit de ring eromheen, met ruis die bij de omgeving past.
**Shift+klik** daarna op een schone plek en die plek wordt erheen gekopieerd (klonen); een
lijntje wijst van de bron naar de vlek. Klik op een cirkel om hem weer weg te halen. In het
paneel stel je per vlek de grootte bij; *Zachte rand* bepaalt hoe geleidelijk de vulling
overgaat in het beeld. Bedoeld voor kleine dingen: een rest van een satellietspoor, een hete
pixel, een stofkring. Het is geen manier om sterren weg te halen (daarvoor is *Sterren weg*).

**Draaien en spiegelen** (groep *Afwerken*): kwartslagen met de klok mee en spiegelen
links-rechts of boven-onder. Er wordt niets herberekend, elke pixel blijft precies zichzelf.
Zet de stap het liefst vooraan: previews en een getekend masker van daarvoor passen niet meer.

PixelMath, retoucheren, draaien en bijsnijden hebben het hele beeld nodig. Een preview op
volle resolutie slaat ze over; je ziet ze op het hoofdbeeld en in het opgeslagen resultaat.

### Scripts en batch

Onder *Werkstroom* staan je **scripts** (bewaarde werkstromen). *Bewerken* opent een editor met
de JSON, een controle terwijl je typt en een lijst van de stappen; *Exporteren* en *Importeren*
wisselen bestanden uit. **Batch op een map…** draait een script op alle FITS in een map (eventueel
met submappen) en schrijft FITS, PNG en/of JPG in een uitvoermap; een voortgangsbalk en
*Afbreken* staan in het venster.

### Projecten

Onder **Project** in de bestandsregel: *Openen* (`Ctrl+J`), *Opslaan* (`Ctrl+Shift+J`),
*Opslaan als*, recente projecten, auteur en beschrijving. Een project (`.ngproj`, JSON) bewaart
het bronbeeld (ook als relatief pad), de historie, de previews, de iconen, het proces dat open
stond met zijn masker en de weergave (zoom, STF, scheiding). Bij openen worden de stappen opnieuw
op het bronbeeld gerekend. Een `.ngproj` kun je ook op het venster slepen.

### Procesconsole

Onderaan staat een logboek van alles wat er gebeurt, met tijd en duur. *Afbreken* (of `Esc`)
stopt lopend werk, *Kopiëren* zet het logboek op het klembord. In de invoerregel typ je
opdrachten (pijltje omhoog haalt eerdere terug), bijvoorbeeld:

```
proces ruis
zet sterkte 0.8
masker sterren
masker omkeren
toepassen
preview 0.3 0.25 0.6 0.6
project opslaan m42.ngproj
batch D:\astro\m42 mijn-werkstroom
proces kleurkalibratie
meten
toon sterren
```

`meten` doet hetzelfde als de knop *Meten* bij de kleurkalibratie (en bij *Deconvolutie*:
*PSF meten op het hele beeld*); `toon model`, `toon sterren` en `toon uit` wisselen wat het beeld
laat zien. Steunpunten zet je met `zet punten 0.1 0.1; 0.9 0.1` (of `geen`).
`help` toont de hele lijst. Engelse namen werken ook (`process`, `set`, `apply`, `undo`).

Meer over wat elke stap doet: [beeldverwerking.md](beeldverwerking.md).

## Apparatuur

Hier bedien je montering, camera, focuser en filterwiel rechtstreeks vanuit Nightgazer, zonder
NINA. Bovenaan staat hoeveel apparaten verbonden zijn, met *Alles verbinden*, *Alles verbreken*
en de rode knop *Alles stoppen* (geleiden stoppen, richten en bewegen stoppen, belichting
afbreken, focuser stoppen). Die knop is er altijd zodra er iets verbonden is, ook als alleen PHD2
verbonden is.

**Links: de apparaten.** Per apparaat een kaart met de *Verbinding* (een keuzelijst: *Geen*,
*Simulator*, *Alpaca (netwerk)*, *ASCOM (Windows)*, voor de montering ook *iOptron (seriële
poort)* en voor de camera ook *Canon (USB)*), de velden die bij die verbinding horen, de
toestand (niet verbonden, verbinden, verbonden, fout) en *Verbinden* of *Verbreken*. Zolang een
apparaat verbonden is, liggen de verbinding en (bij iOptron, ASCOM en Canon) de poort, driver of
camera vast; verbreek eerst om iets anders te kiezen. Op Linux staat ASCOM
grijs in de lijst (ASCOM bestaat alleen op Windows). Raakt een apparaat de verbinding kwijt, dan probeert Nightgazer het zelf opnieuw;
de kaart telt af tot de volgende poging. Onder *Details* staat wat het apparaat kan (richten,
parkeren, binning, versterking, temperatuurcompensatie, filters …). Onder de apparaten staan de
kaarten *Simulator* (als er een simulator gekozen is) en *Veiligheid*.

**Montering.**

- *Positie*: RA/Dec zoals de montering het meldt (JNow of J2000) en omgerekend naar J2000,
  hoogte en azimut (met de grens in die richting), sterrentijd, uurhoek, tijd tot of sinds de
  meridiaan, pierzijde en volgen (aan/uit en de volgsnelheid). Meldt de montering zijn
  pierzijde niet zelf (iOptron), dan staat er *(geschat)* achter: Nightgazer leidt hem af uit de
  uurhoek na elke richtbeweging en meridiaanwissel. Tijdens pulsgeleiden staat er *Geleidt*
  bovenaan.
- *Richten*: zoek een doel in de catalogus, kies een doel uit je nachtplan, of typ RA en Dec
  (J2000; `05 35 17`, `05:35:17` of `5.588h`, en `-05 23 28` of `-5.39`). Voor je richt zie je
  hoe hoog het doel nu staat, de grens daar en aan welke kant van de pier de telescoop
  uitkomt; gaat hij naar de andere kant (meridian flip), dan staat dat erbij. *Sync…* vertelt
  de montering dat hij precies op het doel staat.
- *Handbediening*: houd een pijl (N, O, W, Z) ingedrukt om te bewegen. Loslaten, het venster
  verlaten of een ander tabblad kiezen stopt de beweging altijd. Kies de snelheid als
  veelvoud van siderisch (0,5×, 16×, 64×, 256× of de hoogste).
- *Parkeren en thuisstand*: parkeren, ontparkeren, naar de thuisstand.
- *Tijd en plaats*: het verschil tussen de klok en de plaats van de montering en die van de
  laptop en Instellingen. Bij meer dan 2 seconden of 0,01° zie je een waarschuwing; de knop
  *Tijd en plaats naar montering* zet het goed.

**Camera.** Belichtingstijd (snelkeuzes of vrij), ISO of gain, offset, binning, light of dark
(sluiter dicht; bij een Canon staat er dan een herinnering om de telescoop en de zoeker af te
dekken, want een DSLR houdt voor een dark geen sluiter dicht), een deelbeeld uit het midden (100, 50, 25 of 10 %), de naam van het doel voor de
header, en *Opname*, *Continu* (steeds opnieuw tot je stopt) of *Afbreken*. Tijdens belichten
zie je hoeveel seconden er nog over zijn. De laatste opname staat eronder: gedebayerd en
automatisch gestretcht (alleen voor het scherm), met zoom, en ernaast min/mediaan/max,
gemiddelde, percentage verzadigde pixels, aantal sterren en FWHM en HFR (in pixels en
boogseconden; gemeten in het midden van het beeld, op een aparte thread). Met *Opnames bewaren*
komt elke opname als 16-bit FITS in de gekozen map (standaard `<gegevensmap>/opnames`), met een
volledige header: soort, belichting, ISO/gain, temperatuur, doel en coördinaten, pierzijde,
focuserstand, filter, telescoop en plaats. Namen zoals `M42_2026-12-19_22-15-03_30s_ISO800.fits`
(darks `dark_…`); een bestaand bestand wordt nooit overschreven. Deze bestanden kun je zo in
*Stapelen* en *Automatisch* gebruiken. Heeft de camera koeling, dan zet je die hier aan. Bij een
Canon kies je naast *Opnames bewaren als* wat er bewaard wordt: *Alleen CR2 (origineel)* (de
standaard: het bestand van de camera, byte voor byte, met dezelfde naam maar `.cr2`), *Alleen
FITS (16-bit)* of *CR2 en FITS* (allebei met dezelfde naam). Het CR2 heeft de EXIF van de camera
maar niet de header van Nightgazer (doel, RA/Dec, focus, filter); wil je die ook, kies dan
beide. Tijdens het ophalen van een Canon-beeld zie je hoeveel MB er al binnen is.

**Focuser.** Stand (groot), doelstand met *Ga*, stappen naar binnen of buiten (10, 100, 1000),
*Stop* en temperatuurcompensatie, en onderaan *Autofocus* (zie [Scherpstellen](#scherpstellen)). **Filterwiel.** Een knop per filter, met de focusverschillen
eronder.

**INDI.** Staan je apparaten aan een Raspberry Pi of een Linux-computer met `indiserver`, kies
dan bij *Verbinding* **INDI (netwerk)**. Typ bij *Server* de naam of het IP-adres van die
computer (met `:poort` erachter als dat niet 7624 is), klik *Zoek* en kies bij *Apparaat* het
apparaat van die soort. Eén server kan alle zes de soorten leveren. De camera moet FITS sturen
(de standaard van INDI); compressie zet Nightgazer zelf uit. Wat INDI niet kent, meldt
Nightgazer als "kan deze driver niet": de thuisstand zoeken, de klep halverwege stoppen en
temperatuurcompensatie van de focuser. De handsnelheden van een INDI-montering hebben alleen
namen; Nightgazer toont er een geschatte snelheid bij.

**Rotator.** De stand in graden, een doelhoek met *Draai*, *Stop*, en *Gelijkzetten*: daarmee zeg
je dat de huidige stand de ingevulde hoek is (bijvoorbeeld de camerahoek uit plate solving),
zonder dat er iets draait. De sequencer gebruikt de rotator voor de camerahoek van een
kadrering. **Flatpaneel.** Helderheid met *Lamp aan* en *Lamp uit*, en *Klep open* en *Klep
dicht* als het paneel een klep heeft. Bij flats zet de sequencer de lamp zelf aan en uit, en met
een klep maakt hij darks zonder dat je hoeft af te dekken (zie
[sequencer](sequencer.md#flatpaneel-en-rotator)).

**Logboek.** Elke opdracht, elk resultaat, elke fout en elke veiligheidsactie, nieuwste
bovenaan; ook wat PHD2 meldt (bron *Geleiden*). Filter op waarschuwingen of fouten, kopieer, of bewaar als tekstbestand.

**Veiligheid.**

- Nightgazer richt nooit naar een doel onder de *minimale hoogte* (standaard 10°) of onder je
  balkonhorizon uit Instellingen (als *Balkonhorizon gebruiken* aan staat). Zakt de montering
  tijdens volgen of handbediening onder die grens, dan stopt Nightgazer hem.
- Richten, sync, parkeren en de thuisstand vragen altijd eerst om bevestiging.
- Handbediening beweegt alleen zolang je de knop ingedrukt houdt.
- Sluit je Nightgazer terwijl de montering beweegt, dan stopt die eerst. Een update herstart
  Nightgazer niet zolang de camera nog opneemt.

**Eerst proberen met de simulator.** Zolang er niets gekozen is, staat er *Probeer met de
simulator*. Dat zet alle vier de apparaten op de simulator en verbindt ze: een montering, een
Canon 6D-achtige camera (5472 × 3648, RGGB) met echte sterren uit de catalogus, een focuser en
een filterwiel met zeven filters. Op de kaart *Simulator* stel je bewolking, seeing,
temperatuur, wijsfout en tempo in (bewegingen en belichtingen tot zoveel keer sneller).

**Een Alpaca-apparaat koppelen.** Alpaca is de netwerkvariant van ASCOM. Echte apparatuur
(of de ASCOM-simulators) bereik je zo:

1. Installeer de *ASCOM Platform* met de *Alpaca-simulators* (OmniSim), of zet *ASCOM Remote*
   aan op de laptop waar de ASCOM-drivers van je montering en camera draaien.
2. Kies bij het apparaat *Alpaca* en klik op *Zoeken*. Nightgazer zoekt Alpaca-servers op je
   netwerk (UDP-poort 32227) en op deze computer, en toont welke apparaten van die soort ze
   hebben. Klik er een aan.
3. Wordt niets gevonden (de firewall laat UDP niet door), vul dan zelf het adres en de poort in
   (OmniSim: `localhost`, `32323`; ASCOM Remote: standaard `11111`) en het apparaatnummer
   (meestal 0).
4. Klik op *Verbinden*. De keuze wordt bewaard (`settings.json`, onder `apparatuur`).

**Een iOptron-montering rechtstreeks (bijvoorbeeld de CEM25P).** Nightgazer praat dan zelf het
iOptron-protocol over de seriële poort, zonder ASCOM, iOptron Commander of NINA ertussen. Dat
werkt voor de CEM25(/P), CEM25-EC, CEM40(-EC), CEM60(-EC), iEQ30 Pro, iEQ45 Pro, SmartEQ Pro+
en Cube II in equatoriale stand.

1. *Kabel.* Verbind de computer met de seriële poort van de montering of van de handcontroller:
   met een USB-kabel als je montering of handcontroller een USB-aansluiting heeft, of met de
   seriële kabel van iOptron (RS-232) en zo nodig een USB-serieelverloopje. Op de computer
   verschijnt dat als een COM-poort (`COM3`, `COM4` …; onder Linux `/dev/ttyUSB0`). Zie je geen
   poort, dan mist de driver voor de USB-serieelchip (Prolific, FTDI, CH340, CP210x …): installeer
   die van de fabrikant van de kabel; in *Apparaatbeheer* staat de poort dan onder *Poorten (COM
   & LPT)*.
2. *Aanzetten.* Zet de montering aan terwijl hij in de **nulstand** staat (contragewicht recht
   omlaag, telescoop recht naar de pool). De montering rekent vanaf die stand; staat hij er bij
   het aanzetten niet, dan richt hij overal naast.
3. Kies bij *Montering* de verbinding *iOptron (seriële poort)*. De lijst *Poort* toont de
   gevonden poorten met hun omschrijving (de knop met het pijltje zoekt opnieuw, bijvoorbeeld na
   het insteken van de kabel); staat de jouwe er niet bij, kies dan *Zelf invullen…* en typ de
   naam. *Baudrate*: *Automatisch* probeert eerst 9600 (CEM25, iEQ30/45, CEM60) en daarna
   115200 (CEM40-reeks); kies een vaste waarde als je die weet.
4. Klik op *Verbinden*. De kaart toont daarna het model, de poort en baudrate en de
   firmwaredatums van hoofdbord, handcontroller en motoren. Is de firmware te oud, dan staat er
   een waarschuwing (werk de montering dan bij met de iOptron Upgrade Utility).
5. Klik onder *Tijd en plaats* op *Tijd en plaats naar montering*. Nightgazer zet de klok in
   UTC (verschil 0, geen zomertijd); de handcontroller toont daarna UTC als plaatselijke tijd.
   Dat is zo bedoeld en verandert niets aan het richten.

Onder het montering-paneel staat dan **iOptron-instellingen**: wat de montering zelf onthoudt.
Elke instelling heeft een eigen *Toepassen*; daarna leest Nightgazer de waarde terug en toont
wat de montering nu meldt (of de fout). *Opnieuw lezen* haalt alles opnieuw op.

- *Geleidesnelheid* (RA en Dec, als deel van siderisch, 0,01–0,99): hoe snel correcties bij
  pulsgeleiden (PHD2) gaan. 0,50× is een goede start.
- *Hoogtegrens van de montering*: onder deze hoogte weigert de montering zelf te richten en
  stopt hij met volgen. Nightgazer controleert daarnaast al vóór het richten zijn eigen grens
  (*Veiligheid*: minimale hoogte en balkonhorizon); zet de grens van de montering gelijk aan of
  iets lager dan die van Nightgazer, anders weigert de montering doelen die Nightgazer goedkeurt.
- *Gedrag bij de meridiaan*: *Stoppen* of *Omslaan* zodra de montering tijdens het volgen zoveel
  graden (0–99) voorbij de meridiaan is.
- *Hoogste richtsnelheid*: 7, 8 of 9 (met de snelheid in graden per seconde erbij). Lager is
  rustiger voor een zware opstelling en de kabels.
- Alleen lezen: *GPS* (geen, nog geen ontvangst, geldig), *Tijdbron* (via de computer, de
  handcontroller of GPS), firmware en halfrond.
- *Huidige stand als nulpositie instellen…*: alleen als de nulstand verlopen is (na *Thuisstand*
  staat de montering niet meer recht). Zet hem eerst met de pijlen precies in de nulstand en
  bevestig dan. Een verkeerde nulstand laat de montering naast elk doel richten.

De pierzijde meldt het iOptron-protocol niet; Nightgazer schat hem (zie *Positie*). Direct na
verbinden is dat een gok uit de uurhoek; na de eerste richtbeweging klopt hij weer, tenzij de
montering zelf voorbij de meridiaan is doorgevolgd. Wil je de montering voor het eerst
proberen, volg dan [de proef met de CEM25P](proef-cem25p.md).

**Een Canon EOS rechtstreeks via USB (bijvoorbeeld de 6D).** Nightgazer praat dan zelf PTP met
de camera, zonder EOS Utility, de Canon-SDK, ASCOM of NINA ertussen. Gemaakt voor de EOS 6D
(Mark I); andere EOS-camera's uit dezelfde tijd werken naar verwachting ook.

1. *Camera.* Zet de modusknop op **M** (of **B**), de lens of camera op handmatig scherpstellen,
   en zet in het menu *Ruisonderdrukking lange sluitertijd* uit (zie
   [Problemen oplossen](problemen.md#canon-eos-over-usb)). Sluit de camera met de USB-kabel
   rechtstreeks aan (liefst niet via een hub) en zet hem aan.
2. *Op de computer.* Onder Windows is geen Canon-driver nodig: de camera gebruikt de
   standaarddriver van Windows. Sluit **EOS Utility** en een importvenster van *Foto's* of
   *Verkenner* dat bij het insteken opengaat; zolang een ander programma de camera heeft, vindt
   Nightgazer hem niet. Onder Linux: koppel de camera los in bestandsbeheer (gvfs) en zorg dat je
   het USB-apparaat mag openen.
3. Kies bij *Camera* de verbinding *Canon (USB)*. De lijst *Camera* toont de aangesloten
   Canon-camera's (de knop met het pijltje zoekt opnieuw), plus *Eerste Canon die gevonden wordt*:
   handig met één camera, omdat een USB-adres na opnieuw insteken kan veranderen. Wordt er niets
   gevonden, dan staat eronder wat je kunt nakijken.
4. Klik op *Verbinden*. Nightgazer zet het beeldformaat op RAW en de opslag op *computer* (zie
   hieronder) en toont het model en de driver op de kaart.

Onder de camerakaart staat dan **Canon EOS-instellingen**. Elke wijziging gaat meteen naar de
camera; daarna leest Nightgazer de stand terug en toont wat de camera nu meldt (✓) of de fout
(✕). De keuzes van Nightgazer zelf worden bewaard (`settings.json`, `apparatuur.canon`).

- *Kop en stand* (alleen lezen): model, batterij, modusknop, ISO en sluitertijd, beeldformaat,
  opslag, opnames die nog op de kaart passen, lens (*geen* op een telescoop), hoe bulb gestart
  wordt, serienummer en firmware. Staat de modusknop niet op M of B, dan staat er bovenaan een
  oranje balk: in andere standen kiest de camera zelf de belichting en weigert Nightgazer te
  belichten.
- *Belichting*: *ISO* en *Sluitertijd* uit de lijsten die de camera nu toestaat (de ISO-keuze
  geldt ook voor de camerakaart). Bij een opname kiest Nightgazer de sluitertijd zelf uit de
  belichtingstijd: tot 30 s met de sluitertijd van de camera, langer als bulb (met de modusknop
  op B is elke opname bulb). *Bulb starten*: *Automatisch* (RemoteReleaseOn/Off als de camera dat
  kent, anders BulbStart/BulbEnd), of een van beide vast.
- *Opslaan*: *Beeldformaat* RAW of RAW + JPEG (de JPEG wordt opgehaald en weggegooid) en
  *Opslaan op*: *Computer* (standaard: het beeld gaat alleen naar de laptop, de kaart blijft
  leeg en kan niet vollopen), *Kaart* (de camera bewaart het ook op de kaart, Nightgazer haalt het
  daar op) of *Beide* (alleen als de camera dat aanbiedt). Bij het verbreken zet Nightgazer de
  camera terug op de kaart.
- *Spiegelvergrendeling*: aan of uit (bij de 6D ook in het menu, C.Fn) en de *wachttijd* tussen
  spiegel omhoog en sluiter open (standaard 2 s).
- *Klok en transport*: *Klok van de camera gelijkzetten* zet datum en tijd op die van de
  computer (die komen in de EXIF van elk CR2). Staat de transportstand niet op enkel beeld
  (zelfontspanner, continu), dan zet *Enkel beeld* hem goed.
- *Live view*: *Live view starten* toont het zoekerbeeld (een paar beelden per seconde).
  *Vergroting* 1×, 5× of 10×; klik in het beeld om het vergrote deel daar te zetten (bij 1×
  zie je het kader dat 5× laat zien). Handig om scherp te stellen op een heldere ster. Een
  opname zet live view uit.
- *Geavanceerd*: korte belichtingen (vanaf 1 s) ook als bulb, de knoppen van de camera
  vergrendelen tijdens een belichting, en hoe lang na het sluiten op het beeld gewacht wordt
  (standaard 60 s plus de belichtingstijd).
- Tijdens het ophalen van een beeld staat er een voortgangsbalk.

Wil je de camera voor het eerst proberen, volg dan [de proef met de 6D](proef-6d.md).

**Via ASCOM (Windows).** Heeft je apparaat een ASCOM-driver (bijna elke camera, focuser,
filterwiel en montering), dan kan Nightgazer die op Windows rechtstreeks gebruiken.

1. Installeer het *ASCOM Platform* (ascom-standards.org) en daarna de ASCOM-driver van de
   fabrikant (bij een iOptron-montering bijvoorbeeld de *iOptron ASCOM Driver*; voor een camera
   die van de camera).
2. Kies bij het apparaat de verbinding *ASCOM (Windows)* en in de lijst *Driver* de driver.
   Nightgazer leest de geïnstalleerde drivers uit het ASCOM-profiel; de knop met het pijltje zoekt
   opnieuw na een installatie. Staat er dat het ASCOM Platform niet geïnstalleerd is, of dat er
   geen driver voor deze soort is, installeer dan wat ontbreekt.
3. *Instellingen van de driver…* opent het eigen venster van de driver (poort, model, locatie
   …). Nightgazer wacht tot je het sluit; zolang het open is staat er een draaiend rondje. Doe
   dit vóór het verbinden: terwijl het apparaat verbonden is, staat de knop uit, omdat veel
   drivers hun instellingen dan niet toestaan.
4. Klik op *Verbinden*.

Nightgazer is een 64-bits programma. Een oude 32-bits driver die alleen als DLL bestaat, kan hij
niet laden (de foutmelding zegt dat). Gebruik zo'n driver via *ASCOM Remote* en kies dan
*Alpaca*.

### Scherpstellen

De kaart *Scherpstellen* staat onder de camera zodra er een camera verbonden is. Hij helpt
bij handmatig scherpstellen (zoals met de 6D op een gewone focuser) en werkt ook met een
motorfocuser.

**Bron.** *Opnames* (korte belichtingen, standaard 1 s) of, bij een Canon, *Live view*: het
zoekerbeeld uit het paneel *Canon EOS* (start daar *Live view*; met 5× of 10× op een heldere
ster). Live view maakt geen opnames en is sneller, maar het beeld is een JPEG van de camera:
de getallen zijn dan in pixels van het zoekerbeeld en alleen onderling te vergelijken.
*Start* maakt eerst een overzicht van het hele beeld en kiest de helderste ster die niet
overbelicht is; daarna wordt alleen een uitsnede rond die ster opgehaald (standaard 160 px,
sneller dan het hele beeld). Klik in het *Overzicht* op een andere ster, of *Helderste ster*
en *Nieuw overzicht*. Schuift de ster door het volgen, dan schuift de uitsnede mee.

**Wat je ziet.** De HFR (groot), de FWHM in pixels en boogseconden, de beste HFR van deze
sessie (groen), een trend (stippellijn: beste) en *beter* of *slechter* zodra het verschil
met de vorige drie metingen groter is dan 3 % (anders niets: seeing laat de HFR een paar
procent dansen). Daarnaast de ster vergroot, een doorsnede door de ster en het aantal
sterren in de uitsnede. Een rode waarschuwing als de ster overbelicht is (een verzadigde
ster meet te groot én te plat: korter belichten of een andere ster), *donut: ver van scherp*
als de ster een ring is, en *Zwakke ster* als de piek te laag is.

**Bahtinov-masker.** Vink het aan als het masker op de telescoop zit. Nightgazer zoekt de drie
strepen, tekent ze over de vergrote ster (de middelste in oranje) en geeft de fout: hoe ver de
middelste streep naast het kruispunt van de buitenste ligt, omgerekend naar micrometer
focusfout (zie [algoritmen](algoritmen.md#scherpstellen)). Bij nul is de ster scherp. Welke
kant je op moet draaien hangt van de opstelling af: klik één keer *IJken*, draai de focuser een
klein stukje naar buiten (de buis langer) en klik *Klaar*. Daarna staat er bijvoorbeeld
*+11 µm · draai naar binnen*. Binnen de kritieke focuszone wordt het groen. De ijking wordt
bewaard. Zonder brandpuntsafstand en opening (bij *Instellingen*) blijft de fout in
pixels.

**Groot.** Alleen de grote cijfers, leesbaar van een paar meter afstand terwijl je aan de
focuser draait. *→ terug* gaat terug. Staat de telefoonpagina aan (zie
[Telefoonpagina](#telefoonpagina)), dan staat de HFR of de Bahtinov-fout daar ook groot, en
ververst die pagina elke 3 seconden zolang er gemeten wordt.

Zolang de kaart meet, gebruikt hij de camera: de camerakaart maakt dan zelf geen opnames.
*Stop* geeft de camera terug.

**Autofocus.** Met een motorfocuser met een absolute stand staat onder in de focuserkaart
*Autofocus*. De run maakt eerst een opname op de huidige stand; zijn er geen of alleen
donutsterren, dan zoekt hij grof (steeds grotere stappen om de beginstand heen). Daarna meet hij
een V-curve: standaard 9 standen rond de beste stand, met een stapgrootte uit de kritieke
focuszone van je optiek (bij 731 mm f/4,8 ongeveer 126 stappen van 1 µm), steeds van dezelfde
kant benaderd (tegen speling). Ligt het laagste punt aan de rand, dan meet hij verder door.
Door de punten gaat een hyperbool (of parabool), en de focuser gaat naar het minimum. Een
controleopname daar moet minstens zo goed zijn als bij het begin (10 % marge), anders gaat de
focuser terug naar de beginstand. *Autofocus stoppen* breekt af en zet de focuser terug.

De kaart *Autofocus* (onder de focuser) toont de V-curve live, de passing met het minimum, de
stappen van de run, en na afloop: de nieuwe en oude stand, HFR voor en na, R², stapgrootte,
temperatuur, filter en duur. Onder *Geschiedenis* staan de laatste runs (alle runs, ook die
van de sequencer en de CLI, staan in `scherpstellen-historie.json` in de gegevensmap) en een
grafiek *Stand tegen temperatuur*. Vanaf 3 geslaagde runs over minstens 1,5 °C staat er de
helling (stappen per °C), die de temperatuurcompensatie gebruikt.

Onder *Instellingen*: belichting, binning, aantal punten, stapgrootte (automatisch uit de
kritieke focuszone, of vast), µm per stap (als de focuser het niet meldt), speling (methode
*overschieten*, *vaste correctie* of *geen*, en het aantal stappen; standaard 100 stappen
overschieten), naderrichting, opnames per punt, minimum aantal sterren, deelbeeld (standaard
het middelste 60 %, minder last van kromming en coma aan de rand), passing en minimum R²,
grof zoeken, controle, temperatuurcompensatie (drempel en eigen of geleerde helling) en het
referentiefilter. Ze staan in `apparatuur.scherpstellen` en gelden ook voor de sequencer en
de CLI.

### Plate solving

De kaart *Plate solving* staat onder de camera zodra er een camera of montering verbonden is.
Nightgazer lost zelf op, zonder ASTAP of astrometry.net en zonder internet: hij zoekt de sterren
in de opname, vergelijkt hun onderlinge patronen met de eigen sterrencatalogus en berekent
waar het beeld precies staat. Bovenaan staat de toestand (*Klaar*, *Lost op*, *Centreert*,
*Opgelost*, *Niet opgelost*) en tegen welke hemel hij oplost: de eigen catalogus, of
*Simulatorhemel* bij de simulatorcamera.

**Sterrencatalogus.** Eén keer ≈ 26 MB van GitHub (2,6 miljoen sterren uit Hipparcos en
Tycho-2). De regel toont of hij er is (*nog niet gedownload*, *onderbroken download*, het aantal
sterren), het pad en het magnitudebereik. *Downloaden* (of *Verder downloaden* na een
onderbreking) toont een voortgangsbalk en kan gestopt worden; *Controleren* rekent het
controlegetal (SHA-256) na. Met `NACHTWACHT_STERRENCATALOGUS` wijs je een ander bestand aan;
dan downloadt de app niets. Zonder catalogus kun je met de simulatorcamera toch oplossen.

**Oplossen.**

- *Opname maken en oplossen* belicht met de tijd en binning uit de instellingen (standaard 5 s,
  bin 1) en lost de opname daarna op.
- *Los laatste opname op* neemt de laatste opname van de camerakaart.

De positie van de montering (omgerekend van JNow naar J2000) is het startpunt van het zoeken;
de schaal komt uit de optiek in *Instellingen › Uitrusting* (brandpuntsafstand en
pixelgrootte). Vindt hij niets in de buurt, dan zoekt hij de hele hemel af (*Blind zoeken*,
trager). Zonder montering zoekt hij meteen de hele hemel af. Alles gebeurt buiten het scherm
om en *Afbreken* stopt het meteen.

**Resultaat.** Het midden in J2000 en van de dag, de *draaiing* (de positiehoek van boven in
het beeld, van noord via oost; *gespiegeld* als het beeld gespiegeld is), het beeldveld, de
schaal met de brandpuntsafstand die daarbij hoort, het aantal gekoppelde sterren met de
restfout (rms), de rekentijd en *Montering ernaast*: hoe ver het echte midden van de positie
van de montering ligt (in totaal en per as). Wijkt de gemeten brandpuntsafstand meer dan 2% af
van de instelling, dan staat er een waarschuwing: pas hem aan in de instellingen, dan kloppen
ook de beeldvelden in *Doelen* en *Kadreren*. *Geschiedenis* toont de laatste opgeloste
opnames.

**Overlay.** Op de opname van de camerakaart tekent Nightgazer de catalogussterren die hij
terugvond (rondjes), de deep-sky-objecten in beeld (cirkels met naam) en pijlen naar noord en
oost. Elk van de drie is aan en uit te zetten met de vinkjes onder het resultaat.

**WCS in het bestand.** Lost hij een bewaarde FITS-opname op, dan zet Nightgazer de oplossing
(een TAN-WCS) in de header van dat bestand. Hij schrijft eerst een kopie en vervangt het
origineel pas als dat gelukt is. Bij een CR2 doet hij niets: het origineel blijft onaangeroerd.

**Synchroniseer montering…** vertelt de montering dat hij op het opgeloste midden staat. Dat
mag alleen als het veilig is; anders zegt de knop waarom niet:

- de montering is geparkeerd, kan niet synchroniseren of beweegt nog;
- PHD2 is aan het geleiden (een sync verschuift dan de geleidester; stop het geleiden eerst);
- de montering is na de opname meer dan 2′ bewogen (de oplossing geldt niet meer);
- het opgeloste midden ligt verder dan de *sync-grens* (standaard 5°) van de montering. Dan
  vraagt Nightgazer *Toch synchroniseren?*, omdat dat meestal op een verkeerde tijd, datum of
  plaats in de montering wijst, of op een verkeerde oplossing.

**Centreren.** *Centreer op …* (of *Richten en centreren…* bij Montering › Richten, in
*Doelen* en in *Kadreren*) richt naar het doel, wacht tot de montering stil staat, maakt een
opname, lost die op en stuurt bij, tot het doel binnen de tolerantie in het midden staat of het
aantal pogingen op is. Geleidt PHD2, dan stopt Nightgazer het geleiden eerst (start het daarna
zelf opnieuw op de kaart *Geleiden*). Tijdens het centreren zie je per opname een balk met de
afstand tot het doel (met een streepje bij de tolerantie) en een logboek van elke stap: richten,
wachten, belichten, opgelost (afstand, oost/noord, draaiing), sync, opnieuw richten. Dezelfde
regels staan in het *Logboek* onderaan.

**Instellingen voor oplossen en centreren** (uitklappen):

| Instelling | Standaard | Wat |
|---|---|---|
| Zoekstraal | 5° | zo ver van de positie van de montering wordt gezocht |
| Tijdslimiet | 60 s | daarna stoppen zonder oplossing |
| Schaaltolerantie | 10% | zoveel mag de pixelschaal afwijken van de optiek in de instellingen |
| Verkleinen | automatisch | beeld verkleinen voor het zoeken van sterren (lange zijde ≈ 3000 pixels) |
| Blind zoeken | als terugval | niets gevonden rond de montering: de hele hemel afzoeken |
| Oplosopname | 5 s, bin 1 | voor *Opname maken en oplossen* en voor centreren |
| Tolerantie | 30″ | centreren is klaar binnen deze afstand (16 pixels op de 6D bij 731 mm) |
| Pogingen | 5 | hoogstens zoveel opnames |
| Methode | sync | *Sync en opnieuw richten*, of *Verschoven richten, zonder sync* |
| Wachttijd | 2 s | na elke beweging wachten tot de montering stil staat |
| Sync-grens | 5° | verder dan dit van de montering: bevestiging vragen (centreren stopt) |

*Sync* is de standaard, zoals in NINA: de montering leert zijn fout, zodat ook de volgende
richtbewegingen beter uitkomen. *Verschuiven* laat het model van de montering onaangeroerd en
richt naar het doel plus de gemeten afwijking; handig als je een opgebouwd uitlijnmodel niet
wilt verstoren. Kan de montering niet synchroniseren, dan verschuift Nightgazer vanzelf.

### Geleiden met PHD2

PHD2 blijft het geleiden doen. Nightgazer bestuurt het via de server van PHD2 (in PHD2:
Tools › *Enable Server*, standaard aan): geleiden starten en stoppen, ditheren tussen opnames,
pauzeren (bijvoorbeeld rond een meridiaanwissel) en herstellen als de ster wegraakt. De kaart
*Geleiden · PHD2* staat rechts, onder de camera. De guiderstatus in het tabblad *NINA* blijft
zoals hij was; die gaat over NINA's eigen verbinding met PHD2.

**Niet verbonden.** De kaart legt uit wat hij doet en toont het adres (standaard
`localhost:4400`), de instantie, of Nightgazer PHD2 zelf mag starten en welk profiel hij kiest.
*Verbinden* maakt de verbinding; lukt dat niet, dan staat de reden erbij (bijvoorbeeld "PHD2
luistert niet op localhost:4400") en probeert Nightgazer het steeds opnieuw, met een
aftelling. Valt de verbinding later weg, dan gebeurt hetzelfde; PHD2 zelf geleidt gewoon door.

**Verbonden.** Bovenaan de toestand als gekleurd label (*Gestopt*, *Lus*, *Ster gekozen*,
*Kalibreert*, *Geleidt*, *Ster kwijt*, *Gepauzeerd*), met *Komt tot rust* tijdens een settle en
*Herstel* terwijl Nightgazer een verloren ster probeert terug te krijgen, en de versie van PHD2.
Daaronder:

- *Profiel*: het profiel van PHD2; kiezen wisselt het profiel in PHD2 (dat kan alleen zolang de
  apparatuur in PHD2 niet verbonden is; PHD2 zegt anders waarom niet).
- *Apparatuur in PHD2*: verbonden of niet, met een knop om de camera en montering in PHD2 te
  verbinden of te verbreken.
- *Pixelschaal* (″/px van de geleidecamera, of "onbekend" als PHD2 de brandpuntsafstand of
  pixelgrootte niet kent), *Belichting* van de geleidecamera, *Kalibratie* (aanwezig of niet),
  *Lock-positie*, *Ster* (SNR, HFD en massa; oranje als de ster weg is) en de *Instantie* met
  adres.
- Knoppen: *Lus* (opnames zonder geleiden), *Ster kiezen* (PHD2 kiest zelf een ster),
  *Geleiden* (zo nodig lus en ster kiezen, kalibreren als dat moet, en wachten tot het tot rust
  is), *Stop*, *Pauzeren* / *Hervatten*, *Nu ditheren* (met de waarden uit de instellingen) en
  *Kalibratie omdraaien…* (vraagt eerst om bevestiging; alleen nodig na een meridiaanwissel als
  PHD2 de pierzijde niet zelf van de montering hoort). Terwijl iets loopt, draait er een rondje
  met wat er gebeurt en een knop *Afbreken*; het resultaat (✓ of ✕ met de reden) blijft eronder
  staan.
- Voortgang: de kalibratiestap, de settle als balk met afstand, grens en tijd binnen de grens,
  hoe de vorige settle afliep, wat het herstel doet (wachten met aftelling, opnieuw starten
  poging *n* van *m*, gelukt of opgegeven) en de laatste melding van PHD2 (zoals "Star lost").

**Geleidegrafiek.** RA (blauw, rondjes) en Dec (groen, vierkantjes) per stap, in boogseconden of
met *in pixels* in pixels van de geleidecamera; schaal ±0,5″ tot ±16″ en een venster van 50 tot
1000 stappen. Lichte banen zijn settles; *D* en een stippellijn markeren een dither, een rode
lijn met × een verloren ster, een groene stippellijn het moment van tot rust komen (oranje "!"
als het niet lukte). Waarden buiten de schaal staan als pijltje aan de rand. Wijs met de muis
een stap aan voor de precieze waarden. Eronder RMS RA, RMS Dec, RMS totaal (zoals PHD2 ze rekent:
de spreiding per as over de stappen in beeld) en de piek, telkens ook in pixels. In rode modus
zijn RA en Dec fel en zacht rood.

**Instellingen** (de knop rechtsboven; bewaard in `settings.json` onder
`apparatuur.guiding`):

- *Verbinding*: computer (standaard `localhost`), instantie (de poort wordt 4400 + instantie −
  1), profiel (*zoals in PHD2* of een vast profiel dat Nightgazer bij het verbinden kiest), de
  apparatuur in PHD2 meteen verbinden (standaard aan), en *PHD2 starten als hij nog niet draait*
  (standaard uit; alleen op deze computer, met een eigen pad als PHD2 niet op de gewone plek
  staat). Nightgazer start PHD2 hooguit; afsluiten doet hij nooit.
- *Herstel als de ster wegraakt* (standaard aan): eerst 30 s wachten of PHD2 de ster zelf
  terugvindt, daarna opnieuw starten (lus, ster kiezen, geleiden), hooguit 3 pogingen.
  Nightgazer herstelt alleen als hij het geleiden zelf gestart heeft.
- *Tot rust komen (settle)*: binnen 1,5 px, gedurende 10 s, hoogstens 60 s; kalibreren mag
  hoogstens 300 s duren.
- *Ditheren*: 5 px (van de geleidecamera), na elke opname, niet alleen in RA.

De standaardwaarden passen bij 731 mm met een DSLR: met een kleine zoeker-geleider (zo'n 4″/px)
is 5 px ongeveer 20″, ruim 10 pixels op de 6D, genoeg om kleurruis en warme pixels van een
ongekoelde camera uit te middelen.

### Flats

Onder de camera (als die verbonden is) staat de kaart **Flats**: de flats-assistent. Maak flats
met dezelfde focus en camerastand als de lights, het liefst meteen na de nacht.

- **Licht**: *lichtpaneel* (paneel recht op de tubus, vaste helderheid), *T-shirt* (wit, twee
  lagen, strak over de opening, tegen een egaal lichte hemel of lamp, niet in de zon) of
  *schemerhemel* (telescoop hoog, weg van de zon, volgen uit; de belichting wordt per opname
  bijgestuurd terwijl het licht verandert).
- **Aantal** (standaard 25), **ISO** (standaard dezelfde als je lights van vannacht: de kaart
  leest de ISO en het filter uit de nachtmap en zegt dat erbij), filter en doel (de map).
- **Daarna** (kalibratie): *bias* (aanbevolen bij een Canon), *dark-flats* of *geen*, met het
  aantal.
  Bias is aanbevolen: flats van een Canon duren een fractie van een seconde, dus donkerstroom
  speelt geen rol, en de verwerking van Nightgazer kalibreert flats met de master-bias.
  Dark-flats (zelfde tijd, afgedekt) komen in een verborgen map `.darkflats` die het stapelen
  overslaat, voor wie een ander stapelprogramma gebruikt.

**Belichting zoeken.** Nightgazer maakt korte proefopnames en zoekt de sluitertijd uit de tabel
van de camera (stand M; bij een Canon de vaste stappen 1/4000 … 30 s) waarbij het helderste
kleurkanaal op ongeveer 45 % van het bereik komt (tussen 40 en 50 %), zonder afgekapte pixels.
Per proef staat het niveau per kanaal als balkjes, met de band 40–50 % erin. Te veel licht
(zelfs bij de kortste tijd) of te weinig (bij 30 s) geeft een duidelijke uitleg wat je kunt doen.

**Opnemen.** Daarna de flats, met een voortgangsbalk; elke flat wordt gecontroleerd en een flat
buiten 30–62 % wordt afgekeurd (bij schemer wordt de tijd bijgestuurd). Dan vraagt hij om de
telescoop af te dekken (*Afgedekt, verder*) voor de bias of dark-flats.

**Klaar.** Aantal, tijd en de map, met de **controle** van de laatste flat: *Hoeken t.o.v.
midden* (vignettering), *Scheef licht* (verschil tussen tegenoverliggende randen), *Stofvlekken*
en *Afgekapt*, met een opmerking als iets opvalt. De flats komen in `<nachtmap>/<doel>/FLAT_auto_ISO800`
en de bias in `<nachtmap>/bias/BIAS_0s_ISO800`, zodat *Stapelen* en *Automatisch* ze vanzelf
vinden (zelfde nachtmap als de lights).

Dezelfde assistent zit in de sequencer (vinkje bij een flat-set, zie [Sequentie](#plan)) en op de
opdrachtregel (`nightgazer-cli flats`, zie [cli](cli.md#flats)). Hoe het zoeken werkt staat in
[algoritmen](algoritmen.md#flats).

## Kadreren

Het beeldveld van je camera op de sterrenkaart, om een opname te plannen: waar komt het doel in
beeld, hoe draai je de camera, en hoeveel panelen heeft een mozaïek nodig.

**De hemelfoto.** Onder de kaart ligt een echte foto van de hemel: de Digitized Sky Survey
(DSS2) in kleur, de fotografische atlas van de hele hemel van de Palomar- en UK Schmidt-
telescopen, in tegels (HiPS) van CDS Straatsburg. Net als in Stellarium, KStars of Aladin
wordt het beeld scherper naarmate je inzoomt, tot ongeveer 1″ per pixel: bij een passende
kaart zie je de vorm van de nevel of het stelsel, ingezoomd de spiraalarmen en stofbanen.
Eerst verschijnt wat al op de computer staat (eventueel grover), daarna worden de ontbrekende
tegels opgehaald; onderaan de kaart staat hoeveel nog. Tegels die je eenmaal zag, blijven
bewaard in `<gegevensmap>/hemelfotos`, dus een doel dat je thuis bekeek werkt buiten ook zonder
internet. De heldere kernen (zoals die van M42) zijn op de DSS-platen overbelicht; dat is de
bron, niet je eigen opname.

**De kaart.** Noord boven, oost links, zoals aan de hemel. Op de foto liggen
deep-sky-objecten als ellips
(met de echte positiehoek voor bekende grote stelsels zoals M31, M33, M81, M101, NGC 891,
anders als cirkel van de gemiddelde maat), een RA/Dec-net met labels, een kompas en een
schaalstreep. Het kader is het beeldveld van de camera en brandpuntsafstand uit
*Instellingen › Uitrusting*.

- **Slepen** verschuift altijd de kaart, ook binnen het kader. Het kader verplaats je aan de
  **greep in het midden** (het rondje met vier pijltjes), of door **Shift** ingedrukt te houden
  en in het kader te slepen. **Slepen aan het bolletje** draait het kader. Het muiswiel zoomt,
  dubbelklikken zet het kader in het midden.
- **Laatste opname**: het veld van de laatst opgeloste opname (Apparatuur › Plate solving) als
  stippellijn.

**Rechts:**

- *Doel*: zoek een doel (catalogus of je eigen doelen). *Kaart passend* zoomt zo dat kader of
  mozaïek past. *Neem over van laatste opname* zet het kader op het midden, de draaiing en het
  beeldveld van de laatst opgeloste opname.
- *Camerahoek*: de hoek als positiehoek van boven in het beeld (van noord via oost, zoals de
  solver hem meet), met −90°, +90° en 0°. Is er een opgeloste opname, dan zegt Nightgazer hoe
  ver je de camera moet draaien om de gekozen hoek te krijgen, en welke kant op. Een kader dat
  180° gedraaid is, is hetzelfde kader; het advies is dus nooit meer dan 90°.
- *Mozaïek*: kolommen × rijen (tot 8 × 8) en overlap (standaard 20%). De totale grootte en een
  lijst van panelen met hun midden (J2000) staan eronder; klik op een paneel om het te kiezen.
  Panelen zijn genummerd zoals je het beeld ziet: rij voor rij van boven naar beneden, elke rij
  van links naar rechts.
- *Weergave*: hemelfoto, sterpunten (de sterren uit de eigen sterrencatalogus als punten naar
  helderheid; standaard uit zolang de hemelfoto aan staat), objecten, namen, RA/Dec-net en
  laatste opname aan of uit, en de helderheid van de foto. In de rode modus is de foto rood.
- *Hemelfoto*: *Ontbrekende stukken van internet halen* (uit: alleen wat al op de computer
  staat). *Bewaar … voor buiten (offline)* haalt vooraf alle tegels rond het kader op, tot vier
  keer verder ingezoomd dan de passende kaart (bij aanwijzen staat hoeveel tegels en megabytes;
  voor M33 met de 6D op 731 mm ongeveer 250 tegels, 15 MB). Eronder hoeveel er bewaard is, met
  *Wissen*.
- *Hele hemel*: alles in één keer, op drie niveaus: *Overzicht* (tot orde 4, ongeveer 150 MB,
  26″ per pixel, voor grote velden), *Standaard* (tot orde 5, ongeveer 0,9 GB, 13″) en *Scherp*
  (tot orde 6, ongeveer 4 GB, 6″, scherp bij de passende kaart van de 6D op 731 mm). Met
  *Alleen wat vanaf … boven de horizon komt* (standaard aan) slaat hij de hemel over die je
  vanaf je plek nooit ziet; vanuit Nederland scheelt dat ongeveer een vijfde. De download loopt
  op de achtergrond met voortgang en resterende tijd, slaat over wat al op schijf staat, en gaat
  na het sluiten van de app bij de volgende start vanzelf verder. *Stoppen* stopt hem tot je
  opnieuw klikt. Inzoomen voorbij het gekozen niveau haalt de rest per doel van internet. Het
  welkomstscherm van de eerste start heeft hiervoor een vinkje (*Standaard*).
- *Acties*: *Richt hierheen en centreer* (bij een mozaïek: *Richt op paneel n en centreer*)
  opent de bevestiging voor richten en centreren op het tabblad *Apparatuur*. *Bewaar als
  doel…* bewaart het kader (midden, camerahoek en mozaïek) als eigen doel; het staat daarna bij
  *Doelen* en opent in *Kadreren* weer met dezelfde hoek en panelen.

## Sequentie

Een hele nacht onbemand opnemen met de ingebouwde sequencer: richten, centreren, geleiden,
ditheren, de meridian flip, darks en aan het eind parkeren en verwerken. Het plan is een
`.ngseq`-bestand; wat erin kan staat in [Sequencer: het nachtplan](sequencer.md). De
sequencer gebruikt wat er bij *Apparatuur* verbonden is: de montering en camera, PHD2 en de
plate solver. Bovenaan kies je een van de drie delen: **Plan**, **Controle en tijdlijn** en
**Nacht**. Rechts daarvan staat of het plan in orde is (of, als de nacht loopt, wat hij doet).

### Plan

**Links de plannen.** Alle plannen uit `<gegevensmap>/sequenties/`. *Nieuw*, *Dupliceren*,
*Hernoemen*, *Verwijderen…* (met bevestiging; opnames en voortgang van eerdere nachten
blijven staan), *Importeren…* (een `.ngseq` van elders in de lijst zetten) en *Exporteren…*.
Wijzigingen worden vanzelf bewaard, een halve seconde nadat je stopt met typen. Het
*Overzicht* eronder telt de doelen, de gevraagde lights en de belichting, hoe er bewaard wordt,
de darks en de verwerking, en zegt of de controle iets vond.

**Rechts het plan zelf**, van boven naar beneden:

- **Naam en notitie.** *Niet beginnen voor* en *Einde van de nacht* zijn een moment van de
  nacht (zonsondergang, schemering, dageraad, een kloktijd) met minuten erbij of eraf. Na het
  einde begint er geen nieuwe light meer. Onder *Wachten op het begin* staat hoe lang de
  sequencer mag wachten als je het plan eerder start.
- **Doelen, in volgorde.** Elk doel is een kaart met een nummer, de naam en coördinaten, *aan*
  (uit: de sequencer slaat het over zonder het te wissen), ↑ en ↓ (eerder of later in de
  nacht), *kopie* en × (met bevestiging). *Doel toevoegen* en *Ander doel…* openen de
  doelkiezer met vier tabbladen: *Zoeken* in de catalogus, *Vannacht* (je nachtplan uit
  *Doelen* en wat vannacht het langst bruikbaar is), *Kadreringen* (een bewaarde kadrering
  met camerahoek en mozaïekpanelen; de sequencer neemt de panelen een voor een) en
  *Coördinaten*. *Voorgestelde volgorde* zet de doelen zo dat wat het eerst ondergaat, eerst
  gaat.
- **Opnamesets** per doel als tabel: soort, belichting, ISO (of gain), aantal, opslaan en het
  totaal. Onder *…* staan binning, filter, offset en de mapnaam; bij een flat-set ook
  *Belichting automatisch zoeken (flats-assistent)*: dan zoekt de sequencer na de vraag om het
  flatpaneel zelf de belichting (zoals de kaart *Flats*) en staat er *automatisch* in plaats van
  de belichting. Uit is het oude gedrag: vragen en dan de vaste belichting. *+ Opnameset* voegt
  een set toe. Meer sets (bijvoorbeeld kort en lang voor HDR) gaan set na set of om de beurt.
- **Voorwaarden.** Een regel zegt wanneer het doel begint (*Start: alles moet gelden*:
  hoogte, horizon, vanaf, maan, uurhoek) en stopt (*Stop: zodra één niet meer geldt*: tot,
  integratie, hoogte). *Voorwaarden aanpassen* klapt de velden open. Met de stopvoorwaarde
  **Totaal over alle nachten** stopt het doel zodra het over alle nachten samen zoveel uur
  belichting heeft (de eerdere nachten in de opnamemap tellen mee) en slaat de sequencer het
  over als dat totaal al gehaald is; zo kun je hetzelfde plan elke heldere nacht starten tot
  het doel vol is. Zie [Projecten](#projecten).
- **Opties** per doel: richten, centreren, geleiden, ditheren, de driftcontrole, herhalen en
  wat er met slechte opnames gebeurt; ook weer eerst als één regel, met *Opties aanpassen*.
- **Einde van de nacht**: geleiden stoppen, parkeren, de camera, darks (per belichting en ISO
  van vannacht, eerst vragen om de telescoop af te dekken) en *Automatisch verwerken*, en een
  korte mail.
- **Opties van het plan**, ingeklapt met de standaard ingevuld: *Algemeen* (minimale hoogte,
  uitvoermap, tijdzone, onbemand), *Meridian flip*, *Veiligheid* (schijfruimte, accu, een
  apparaat kwijt), *Als een stap mislukt* en *Scherpstellen* (wanneer: bij het begin van
  een doel, na de flip, elke zoveel opnames of minuten, bij een temperatuurverandering of een
  stijgende HFR; zie [sequencer](sequencer.md#algemene-opties-opties)).

Meldingen van de controle die bij een doel horen, staan op de kaart van dat doel.

**Opslaan bij een Canon.** Een nieuwe set bewaart bij een Canon *FITS + CR2*: het FITS met
het doel erin in de map van de set (dat gebruikt de verwerking) en het onbewerkte CR2 in de
submap `.origineel`, als reserve en voor andere programma's. Alleen CR2 kan ook (kleiner),
maar in een CR2 staat geen doel: met meer doelen en *verwerken* waarschuwt de controle dan.
Andere camera's bewaren standaard FITS.

### Controle en tijdlijn

Voor een nacht naar keuze (◀ ▶, *Vannacht*) rekent Nightgazer het plan door, in de achtergrond
en opnieuw na elke wijziging.

- **Kerncijfers**: fouten en waarschuwingen, het begin en einde van de nacht en hoe lang het
  echt donker is, de belichting die naar verwachting lukt tegen wat je vroeg, de meridian
  flips en de schijfruimte (lights en darks samen).
- **De nacht** als tijdlijn: de schemering als banden (hoe donkerder, hoe dieper de nacht),
  de hoogte van elk doel met dikker het stuk dat gepland is, onder elk doel een stippellijn
  voor de grens (balkonhorizon, minimale hoogte), de maan als stippellijn met de fase, en
  verticaal het begin en einde. Onderaan per doel een baan met het venster (licht), het
  geplande blok, de doorgang (streepje) en de flip (ruit). Na het proefdraaien staat onder
  elk blok ook wat de proefnacht echt deed. Met de muis zie je per tijdstip alle hoogtes.
- **Controle**: alle meldingen, fouten eerst. Een fout (bijvoorbeeld te weinig schijfruimte)
  houdt het starten tegen.
- **Per doel**: venster, gepland, doorgang met de hoogste hoogte, flip, lights (verwacht van
  gevraagd), belichting en schijfruimte, met het totaal.
- **Proefdraaien**: de hele nacht tegen de simulator, in een paar seconden. Er wordt niets
  bewaard en je apparatuur doet niets. Een balk toont hoe ver de proefnacht is; daarna staat
  er of de nacht klaar kwam, per doel hoeveel lights en waarom het stopte, en het verloop in
  hoofdlijnen (opeenvolgende opnames van dezelfde set als één regel).

### Nacht

**Voor het starten** staat de controle vooraf: montering, camera, PHD2 en de sterrencatalogus,
elk met ✓ of wat er ontbreekt, en of het plan fouten heeft. Een ontbrekende camera, of een
ontbrekende montering bij een plan dat richt, houdt het starten tegen; zonder PHD2 wordt
ongeleid opgenomen en zonder catalogus niet gecentreerd (een waarschuwing). *Onbemand* slaat
vragen (telescoop afdekken voor de darks) over in plaats van erop te wachten. Is deze nacht
voor dit plan al begonnen (er staat een voortgangsbestand in de nachtmap), dan biedt
Nightgazer *Hervatten* aan, of *Opnieuw beginnen…* (de opnames blijven staan, maar tellen niet
mee). *Nacht starten* begint; de sequencer wacht zelf tot het begin van de nacht en tot elk
doel hoog genoeg staat.

**Tijdens de nacht:**

- **Nu**: de toestand (belichten, richten, centreren, ditheren, meridian flip, wacht op jou…),
  het doel, de set en de opname (*opname 12 van 40*), de voortgang van de belichting, wanneer
  het doel en de nacht klaar zijn, de flip, en wat er hierna gebeurt (*meridian flip om
  23:26 · dither over 1 opname*).
- **Bediening**: *Pauzeren na deze opname* (geleiden blijft aan) en *Hervatten*, *Doel
  overslaan…*, *Stoppen na deze opname* (daarna alle eindacties) en *Nu stoppen…*: de
  lopende opname wordt afgebroken en alleen de veilige eindacties volgen (geleiden stoppen,
  parkeren zoals het plan zegt); darks en verwerken worden overgeslagen. Hervatten kan later.
- **Autofocus** (als het plan scherpstelt): tijdens een run de V-curve live en waarom hij
  scherpstelt (*begin van het doel*, *na de meridian flip*, *8 opnames sinds de vorige keer*,
  *temperatuur 9.8 → 8.6 °C*, *HFR 2.10 → 2.48 px (+18 %)*…), daarna het laatste resultaat en de
  lijst van runs van deze nacht. Zonder motorfocuser wordt elke trigger een vraag: stel scherp
  met *Apparatuur › Scherpstellen* en klik *Gedaan, ga door*.
- **Laatste opname**: een voorbeeld (in de rode modus rood), met HFR, sterren, achtergrond en
  de geleidings-RMS, en het pad.
- **Verloop van de lights**: HFR, sterren, geleidings-RMS en achtergrond per opname.
- **Per doel**: lights (gedaan van gevraagd), belichting en de stand (bezig, klaar, waarom
  gestopt).
- **Logboek**: alles, alleen waarschuwingen of alleen fouten, met zoeken; *Kopiëren*,
  *Bewaren…* en *Map openen*. Het volledige logboek staat ook in de nachtmap
  (`sequentie-logboek.txt`).

Vraagt de sequencer iets (bijvoorbeeld de telescoop afdekken voor de darks), dan verschijnt
op elk tabblad een venster met *Gedaan, ga door* en *Overslaan*, en hoe lang hij nog wacht.
Zonder antwoord slaat hij het over; darks met licht erin zijn erger dan geen darks.

De nacht loopt door als je naar een ander tabblad gaat; bovenin staat dan de statuschip.
Zolang de sequencer de camera gebruikt, bewaart *Apparatuur* zelf geen opnames en start hij
geen belichting. Een update wacht met herstarten tot de nacht klaar is.

**Afsluiten terwijl de nacht loopt** vraagt eerst: *Doorgaan met de nacht* of *Stoppen en
afsluiten*. Stoppen breekt de lopende opname af, stopt het geleiden en parkeert (als het plan
parkeert); pas daarna sluit het venster. Duurt dat langer dan twee minuten, dan kun je *Toch
afsluiten* (controleer dan zelf of de montering geparkeerd is). Het voortgangsbestand blijft
staan, dus de volgende keer kun je hervatten.

**Na de nacht** staat bovenaan hoe het afliep, hoeveel opnames en belichting, de nachtmap en
*Map openen*, *Naar Automatisch (verwerken)* als het plan verwerkt, en *Sluiten* (terug naar de
controle vooraf). Het verwerken loopt via dezelfde weg als het tabblad *Automatisch*, dat het
logboek en het resultaat ook toont en zegt dat de nacht van de sequencer kwam.

**Live stapel.** Boven het beeld in *Nacht* kies je tussen *Laatste opname* en *Live stapel*.
De live stapel legt elke goede light meteen op de eerste: sterren zoeken, uitlijnen (verschuiven
en draaien, dus ook na een dither of de meridiaanflip) en middelen. Onder het beeld staat
hoeveel opnames erin zitten, hoeveel minuten dat is en hoeveel de ruis ongeveer gezakt is.
Het is bedoeld om te zien of het doel goed in beeld staat en of de nacht iets oplevert: er
is geen kalibratie, geen verwerping van satellieten en het rekent op halve resolutie. Het
echte stapelen gebeurt na de nacht in *Stapelen* of *Automatisch*. Een opname die niet uit te
lijnen is (wolk, te weinig sterren) wordt overgeslagen en geteld. Bij een nieuw doel, een
nieuw veld van een mozaïek of een andere opnameset begint de stapel opnieuw.

**Wachten bij wolken.** In *Plan › Opties van het plan › Algemeen* staat de regel *Wolken* (standaard aan).
De sequencer onthoudt per doel hoeveel sterren een gewone opname heeft. Zakt een opname onder
40% daarvan, dan gaat hij naar de map `.afgekeurd` (hij telt niet mee voor het aantal), de
stand wordt *wachten op helder weer* en elke twee minuten volgt een proefopname met dezelfde
belichting. Zijn de sterren terug, dan gaat de nacht verder waar hij was. Na een uur wachten
wordt het doel opgegeven en gaat het plan door met het volgende. De grens, de tussentijd en
het opgeven stel je in dezelfde regel in. De wacht begint pas vanaf de vierde opname van een
set en alleen bij een veld met minstens 25 sterren, zodat een dun sterrenveld geen vals alarm
geeft. Geleiden en de montering blijven gewoon doorlopen.

## NINA

Alleen zichtbaar met de NINA-koppeling aan (*Instellingen › NINA*). Live status via de Advanced API-plugin: camera, montering, guiding en focuser, elke 5 seconden
ververst. Bediening: sequence starten en stoppen, montering parkeren, guiding aan en uit. De
knoppen werken alleen als NINA verbonden is. Zolang dat niet zo is, staat eronder hoe je de
plugin eenmalig instelt.

### Nachtbewaking

Zolang **Nacht bewaken** aan staat, haalt Nightgazer elke 5 seconden de status op, ook als je op
een ander tabblad zit. Op het tabblad NINA zie je dan:

- kerncijfers: camerastand, guiding-RMS (met RA en Dec), tijd tot de meridian flip en het aantal
  opnames met de laatste HFR;
- grafieken van de guiding-RMS (laatste 3 uur) en de HFR per opname, met je grens als stippellijn;
- de laatste opname (via NINA, wordt opgehaald zodra er een nieuwe is);
- bewolking en dauwmarge van de komende uren.

**Meldingen** verschijnen als balk boven elk scherm en laten Nightgazer knipperen in de taakbalk:

| Melding | Wanneer |
|---|---|
| Guiding loopt niet meer | de camera neemt op maar PHD2 guidet niet |
| Guiding onrustig | mediaan van de RMS over 2 minuten boven je grens |
| Sterren worden dikker | HFR van de laatste 3 lichtframes ligt meer dan x% boven de mediaan van de nacht (vanaf 8 frames) |
| Dauwkans / Wolken op komst | in het komende uur, volgens het weerbericht |
| Camera stil | de camera maakt al 5 minuten geen opnames meer |
| Sequence klaar | de montering is geparkeerd |
| NINA antwoordt niet | langer dan 30 seconden geen antwoord na een verbinding |

*Negeren* verbergt een melding tot hij vanzelf verdwijnt. De grenzen stel je in bij
*Instellingen > Bewaking*. De beeldgeschiedenis komt uit `/image-history` van de Advanced API;
oudere versies van de plugin zonder HFR geven gewoon geen HFR-melding.

### Telefoonpagina

Zet in *Instellingen > Bewaking* **Status tonen op je telefoon** aan. Nightgazer toont dan een
adres als `http://192.168.1.20:8642`; open dat op je telefoon (zelfde wifi). De pagina ververst
elke 15 seconden (elke 3 seconden zolang *Scherpstellen* of de autofocus meet) en toont de meldingen, de scherpstelling, guiding, HFR, tijd tot de flip, de laatste opname, de
apparatuur en het weer. Er zitten geen knoppen op: alleen kijken. Met *Rood* rechtsboven wordt de
pagina rood (onthouden op de telefoon). Windows vraagt de eerste keer om netwerktoegang: kies
*Particuliere netwerken*. Voor eigen koppelingen staat dezelfde informatie als JSON op
`/status.json`.

### Meldingen op je telefoon

De telefoonpagina werkt alleen op je eigen wifi en je moet er zelf naar kijken. Met
*Instellingen › Meldingen op je telefoon* stuurt Nightgazer je een bericht, waar je ook bent:

1. Zet de gratis app **ntfy** op je telefoon (Android of iPhone).
2. Zet in Nightgazer *Een melding sturen als er 's nachts iets gebeurt* aan. Er staat al een
   willekeurig onderwerp klaar, zoals `nightgazer-k3v9x2pq7mhw4t`; *Nieuw* verzint een ander.
3. Kies in de app *Abonneren op onderwerp* en vul precies hetzelfde onderwerp in.
4. Klik *Proefmelding sturen*.

Per soort kies je of je een melding wilt: *nacht klaar*, *probleem*, *vraag aan jou* en
*wolken* staan aan, *volgend doel* en *meridian flip* staan uit. Een probleem en een vraag
komen met hoge prioriteit binnen (ze gaan ook door een stille telefoon heen als je dat in de
app toestaat).

Goed om te weten: de berichten gaan via de openbare server `ntfy.sh`. Wie het onderwerp kent
kan meelezen, daarom de willekeurige naam. Er staat alleen in wat er met de nacht gebeurt
(doel, aantal opnames, de foutmelding), geen locatie. Wil je dat niet, vul dan bij *Server*
het adres van een eigen ntfy-server in, eventueel met een toegangstoken. De meldingen komen
van de sequencer; mail na afloop blijft werken zoals het was.

## Automatisch

Na de nacht vanzelf stapelen, afwerken en mailen, helemaal in Nightgazer (geen Python of Siril
nodig). 's Ochtends staat het eindbeeld in je mail.

**Meerdere nachten.** Met *Ook alle nachten van hetzelfde doel samen stapelen* (standaard aan)
maakt Nightgazer na de nacht ook één stapel van alle nachten waarin dat doel in dezelfde map
voorkomt, werkt die af en mailt hem mee. De mail zegt per nacht hoeveel subs zijn gebruikt en,
als je bij *Projecten* een doel in uren hebt ingevuld, hoe ver je bent. Zie
[Projecten](#projecten).

**Automatische nacht.** Vink *Elke nacht vanzelf verwerken* aan en kies de map met je opnames
(de opnamemap van de sequencer, of de map waarin NINA de opnames bewaart). Nightgazer pakt daarin
de submap met de nieuwste opnames (een map per datum) en laat zien of die al verwerkt is. Kies
wanneer hij start:

- *Zodra de sequencer klaar is, anders op de vaste tijd* (standaard): start als een echte nacht
  van het tabblad *Sequentie* afgelopen is (geen demo, en zonder de eindactie *verwerken*: die
  verwerkt dan al zelf); anders op de vaste tijd. Met de NINA-koppeling aan telt ook het moment
  dat NINA de montering parkeert (*Zodra NINA of de sequencer klaar is…*); zet dan *Park Scope*
  aan het eind van je NINA-sequence. Nightgazer vraagt NINA elke halve minuut naar de status.
- *Alleen zodra de sequencer (of NINA) klaar is* of *Alleen op de vaste tijd*. Een vaste tijd
  wordt tot vier uur later ingehaald, bijvoorbeeld als de laptop sliep.

Een nacht wordt één keer verwerkt (Nightgazer zet een merk `nightgazer\nacht.json` in de map).
Met **Nu verwerken** start je hem met de hand, met **Opnieuw** ook als hij al verwerkt is.

**Van de sequencer.** Heeft het tabblad *Sequentie* de nacht opgenomen en staat *Automatisch
verwerken* in de eindacties, dan start de verwerking aan het eind van die nacht vanzelf, met
dezelfde instellingen als hier; het logboek en het resultaat verschijnen op dit tabblad (*▶ …
· na de sequencer*). Een nachtmap van de sequencer (er staat `sequentie-voortgang.json` in)
staat op de kaart als *van de sequencer (plan …)*. Kies hier dan dezelfde map als de
uitvoermap van de sequencer (standaard is dat ook zo).

**Ook als Nightgazer dicht is.** *Taak aanmaken* zet een taak in de Windows Taakplanner die op de
vaste tijd `nightgazer-cli nacht` draait, met dezelfde instellingen. De taak gebruikt de
opdrachtregel in de installatiemap; die voert de opdracht zelf uit met de nieuwste update, dus de
taak blijft na updates werken. Een nacht die de app al deed, slaat de taak over; draaien ze
tegelijk, dan wacht de een op de ander niet maar stopt meteen.

**Per object.** Staan er meerdere objecten in de nacht (OBJECT in de header van NINA), dan wordt
elk object apart gestapeld en afgewerkt. Kortere subs van hetzelfde object worden HDR
samengevoegd, zoals in *Stapelen*. De **stapelopties** (cosmetische correctie, lokale
normalisatie, drizzle) zijn dezelfde als in *Stapelen*; de kaart *Stapelen* op dit tabblad laat
zien wat er aan staat, met *Aanpassen* ga je erheen. Lukt drizzle of lokale normalisatie niet,
dan gaat de nacht gewoon door met de gewone stapel en staat de reden in de mail.

**Afwerken.** De *Standaardafwerking* doet achtergrond, kleurbalans, lichte ruisreductie, stretch
(HDR-stretch na een HDR-samenvoeging), iets meer kleur en 2% van de randen eraf. Liever je eigen
stappen? Bewaar een werkstroom in *Bewerken > Scripts* (bijvoorbeeld met rijbanding voor de 6D)
en kies hem hier. Het resultaat komt als JPG (om te delen) en 16-bit TIFF (om verder te bewerken)
in `<nacht>\nightgazer\`, met de datum in de naam.

**E-mail.** Kies bij *Dienst* je provider (Gmail, Outlook, KPN, Ziggo, iCloud) om server en poort
in te vullen, en vul gebruiker, wachtwoord en *Naar* in. Bij Gmail heb je een
[app-wachtwoord](https://myaccount.google.com/apppasswords) nodig, niet je gewone wachtwoord. Op
Windows wordt het wachtwoord versleuteld bewaard (DPAPI): alleen jouw Windows-account kan het
lezen. Laat je het leeg, dan geldt de omgevingsvariabele `ASTRO_SMTP_PASSWORD`, net als bij de
oude pipeline. *Testmail sturen* controleert de instellingen meteen. De mail bevat per object
hoeveel subs er gebruikt zijn, de totale belichting, de FWHM en de afwerking, met de JPG als
bijlage (boven 15 MB een verkleinde versie).

**Meerdere filters.** Een nacht van een monocamera met filters wordt per filter gestapeld en op
één referentie gelegd, net als in *Stapelen*; het eerste kleurbeeld (RGB, of SHO/HOO) wordt
afgewerkt en gemaild. De mail en *Laatste resultaat* tonen per filter de subs, integratie, flat
en uitlijning.

**Laatste resultaat.** Na afloop zie je het eindbeeld, per object de gebruikte subs en of de mail
verstuurd is, en de kwaliteitstabel per sub. Bij meerdere filters staat er per filter een regel
en een knop **Combineren** die de masters in het tabblad *Combineren* zet.

### astro-pipeline (Python + Siril)

Bovenaan het tabblad kun je terug naar de oude pipeline uit oktober. Start de bestaande automatische pipeline (sorteren, kalibreren, stapelen met Siril en het
resultaat mailen), volg het logboek live en bekijk het laatste resultaat. Opties: *Alleen
sorteren*, *Geen e-mail sturen*, *Testmail*. Vul eenmalig de map in waar `config.yaml` van de
pipeline staat (*Bladeren…* opent een mapkiezer).

## Instellingen

- **Locatie**: breedte, lengte, hoogte.
- **Uitrusting**: telescoop (brandpuntsafstand, opening), camera (kies er een uit de lijst of vul
  sensormaat en pixelgrootte zelf in) en montering. Daaruit volgen f-getal, beeldveld en
  boogseconden per pixel, die doorwerken in *Doelen* en in de zijbalk.
- **Horizon**: klik of sleep in de grafiek om per richting (elke 22,5°) in te stellen vanaf welke
  hoogte de lucht vrij is. *Overal op* zet alles op één hoogte; *Importeer NINA-horizon…* leest
  een `.hrz`-bestand (per regel azimut en hoogte).
- **NINA**: *NINA-koppeling gebruiken* (zie boven; standaard uit bij een nieuwe installatie,
  aan als je instellingen al een NINA-adres hadden) en het adres van de laptop met NINA
  (`localhost` als het dezelfde is). Uitzetten wist niets: adres en poort blijven bewaard.
- **Bewaking**: grenzen voor de meldingen (guiding-RMS, dikkere sterren, dauwmarge, bewolking)
  en de telefoonpagina met poort (standaard 8642).
  Daaronder **Meldingen op je telefoon**: zie [hierboven](#meldingen-op-je-telefoon).
- **Opstelling** (bovenaan de kaart *Uitrusting*): bewaar de optiek en de gekozen apparaten
  van het tabblad *Apparatuur* onder een naam (*Bewaren als nieuwe opstelling*) en wissel
  daarna met de keuzelijst, bijvoorbeeld tussen de Mak-Newt en een telelens of tussen twee
  camera's. Wat je daarna wijzigt hoort bij de actieve opstelling zodra je *Overschrijven*
  kiest. Verbreek eerst de verbinding met de apparatuur. Horizon, locatie en de overige
  instellingen zijn voor alle opstellingen gelijk.
- **Rode modus**: helderheid van 20 tot 100%.
- **Taal · Language**: Nederlands of English, voor de hele app en de telefoonpagina. De wissel
  werkt direct; `nightgazer-cli` blijft Nederlands.
- **Prestaties**: *Aantal kernen* (automatisch, of 1 tot het aantal dat je computer heeft;
  het gevonden aantal en wat nu in gebruik is staan eronder). Minder kernen houdt de laptop
  koeler en stiller naast de opname; de uitkomst is bij elk aantal precies gelijk, alleen de
  tijd verschilt. *Werkbeeld*: de langste zijde van de verkleinde kopie waarop *Bewerken*
  elke stap meteen laat zien (800, 1200, 1600 of 2400 pixels; standaard 1200). Groter toont
  meer detail maar elke stap duurt langer; het geldt vanaf het volgende beeld dat je opent.
  Previews en opslaan rekenen altijd op volle resolutie.
- **Updates**: zie [installeren.md](installeren.md#bijwerken).
