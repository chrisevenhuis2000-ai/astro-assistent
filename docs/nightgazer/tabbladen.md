# De app, tabblad voor tabblad

Links in de zijbalk staan de tabbladen, gegroepeerd in de volgorde van een avond: *Plannen*
(Vannacht, Doelen), *Opbouwen* (Checklist, Pooluitlijning, Collimatie), *Opnemen* (NINA) en
*Verwerken* (Pipeline, Beeld, Bewerken). *Instellingen* staat onderaan. Onderaan zet je de rode modus aan (`Ctrl+R`): alles
wordt dan rood op zwart, zodat je ogen aan het donker gewend blijven. Hoe fel het rood is, stel
je in bij *Instellingen*. Nightgazer onthoudt de grootte van het venster en het laatste tabblad.

Bovenin staat een balk zoals in een browser:

- Links het **Nightgazer-logo**, boven de zijbalk. Klikken gaat naar *Vannacht*.
- **‹ ›** gaan terug en vooruit door de tabbladen die je bekeek (ook `Alt+←` en `Alt+→`); de
  draaiende pijl haalt het weer en de NINA-status opnieuw op.
- De **adresbalk** laat zien waar je bent (*Plannen › Vannacht*). Klik erin of druk `Ctrl+K`
  (of `Ctrl+L`) en typ een tabblad of een doel: `M42`, `Rozetnevel`, `Instellingen`. Enter
  opent het eerste resultaat; een doel opent in *Doelen*.
- **Chips** rechts: NINA (groen = verbonden), de score van vannacht en de maan. Klik erop om naar
  dat tabblad te gaan. Het halve rondje zet de rode modus aan.
- Daarnaast minimaliseren, maximaliseren en sluiten. Slepen in de balk verplaatst het venster,
  dubbelklikken maximaliseert; aan de randen maak je het venster groter of kleiner.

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
- **De hemel vannacht**: een koepel in 3D met je balkonhorizon (oranje), de baan van de maan en
  van de twee beste doelen (of de doelen uit je nachtplan). Sleep om hem te draaien,
  dubbelklik om terug te gaan. Met de schuif eronder kies je een tijdstip; de maan en de doelen
  staan dan op hun plek van dat moment.
- **Bewolking per uur**: staafjes per uur, met eronder de score (groen, oranje, rood).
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

**Zoeken**: typ in het zoekveld een naam (M101, NGC 7000, IC 1396, C49 voor Caldwell,
Sh2-155) of een bijnaam (Rozetnevel, Crescent). De tabel toont je eigen doelen die passen;
daaronder staan treffers uit een catalogus van ruim 4000 objecten (OpenNGC), met *Toevoegen*.
Staat het er niet bij, dan zoekt *Online opzoeken…* de naam op bij CDS (Simbad, NED, VizieR);
daarvoor is internet nodig.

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

## Checklist

Opbouw, uitlijnen, sequence en afbouw om af te vinken. Per nacht bewaard; *Alles uitvinken*
begint opnieuw. Elke groep toont hoeveel er af is; een groep die helemaal af is klapt dicht.

## Pooluitlijning

- **Stap 1, grof met de poolzoeker**: waar Polaris in de poolzoeker van de CEM25P moet staan,
  als live klokstand, met de echte sterren eromheen (omgekeerd, zoals door de zoeker).
- **Zoekkaart voor het blote oog**: Grote Beer en Cassiopeia, om de pool te vinden.
- **Stap 2, fijn met NINA (TPPA)**: de stappen voor Three Point Polar Alignment.
- **Stap 3, controleren.**

Links staan de stappen kort onder elkaar. Klik op een stap voor de uitleg; *Volgende stap* gaat
door.

## Collimatie

Voor de Mak-Newton. Eerst grof met laser of Cheshire, dan de sterrentest:

1. Zet een heldere ster in het midden en zet de focus flink uit (een "donut").
2. *Opname via NINA* (of open een bestand, of sleep het op het venster).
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
2. Onder **Gevonden** zie je per soort het aantal, de belichting, de ISO en het formaat. Onder
   **Plan** staat wat er gaat gebeuren: welke masters hij maakt en wat hij uit de bibliotheek
   haalt. Lights met een afwijkende belichting of ISO laat hij weg (*overgeslagen* toont welke).
3. **Stapelen**: masters maken, kalibreren, debayeren, uitlijnen en stapelen (subs met een veel
   slechtere FWHM vallen af). Alles komt in `<nacht>\nightgazer\`, het eindbeeld als
   `<object>_stapel.fits`. Met *Bewerken* ga je er meteen mee verder.

**Masterbibliotheek.** Master darks en bias worden bewaard per ISO, belichting en formaat (in de
gegevensmap, onder `masters`). Heeft een nacht geen eigen darks of bias, dan pakt Nightgazer de
passende master uit de bibliotheek. Met *Darks en bias importeren…* zet je losse darks en bias
uit een oude map (FITS of CR2) er in één keer in.

Over CR2: Nightgazer leest het ruwe sensorbeeld zelf (alleen het actieve deel), met belichting,
ISO en tijdstip uit de EXIF. Dit is nieuw en nog niet op veel camera's getest; meld het als een
bestand niet opent.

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

- **Links: de processen**, in de volgorde waarin je ze meestal doet:
  - *Lineair*: rijbanding, achtergrond, kleurbalans, ruis.
  - *Detail*: verscherpen.
  - *Stretch*: automatisch, masked, of HDR.
  - *Na de stretch*: lokaal contrast, verzadiging, **curven** (RGB of één kanaal; klik om een
    punt toe te voegen, sleep, dubbelklik om weg te halen) en **sterren kleiner** (alleen waar
    sterren zitten; nevels blijven).
  - *Afwerken*: **bijsnijden** in procenten per rand, bijvoorbeeld tegen stapelranden.

  Kies je een stap op het verkeerde moment (bijvoorbeeld ruis op een al gestretcht beeld), dan
  zie je een waarschuwing.
- **Midden: voor en na.** Versleep de scheidingslijn om te vergelijken. Met het muiswiel zoom
  je in (beide kanten tegelijk), slepen buiten de lijn verschuift, dubbelklik = passend. Het voorbeeld wordt een
  kwart seconde na je laatste schuifbeweging opnieuw berekend, op een verkleinde kopie (max.
  1200 pixels).
- **Rechts: de instellingen** van de gekozen stap, met **presets** (ingebouwd en je eigen,
  met *Bewaren*).
- **Historie**: elke toegepaste stap. *Ongedaan maken* (`Ctrl+Z`), *Opnieuw* (`Ctrl+Y`), of
  klik op een eerdere stap om terug te springen.
- **Werkstroom**: bewaar de stappen onder een naam en pas ze later toe op een ander beeld.
- **Opslaan op volle resolutie** draait alle stappen op het hele beeld en schrijft vier
  bestanden naast het origineel: `.bewerkt.fits`, `.bewerkt.png` (16 bit), `.bewerkt.jpg`
  (om te delen of te mailen) en `.werkstroom.json`. Die JSON kun je ook zonder venster draaien met
  `nachtwacht-cli werkstroom` (zie [cli.md](cli.md)).

Meer over wat elke stap doet: [beeldverwerking.md](beeldverwerking.md).

## NINA

Live status via de Advanced API-plugin: camera, montering, guiding en focuser, elke 5 seconden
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
elke 15 seconden en toont de meldingen, guiding, HFR, tijd tot de flip, de laatste opname, de
apparatuur en het weer. Er zitten geen knoppen op: alleen kijken. Met *Rood* rechtsboven wordt de
pagina rood (onthouden op de telefoon). Windows vraagt de eerste keer om netwerktoegang: kies
*Particuliere netwerken*. Voor eigen koppelingen staat dezelfde informatie als JSON op
`/status.json`.

## Pipeline

De oudere automatische pipeline (Python en Siril, met e-mail). Om alleen te stapelen heb je
die niet meer nodig: gebruik *Stapelen*.

Start de bestaande automatische pipeline (sorteren, kalibreren, stapelen met Siril en het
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
- **NINA**: adres van de laptop met NINA (`localhost` als het dezelfde is).
- **Bewaking**: grenzen voor de meldingen (guiding-RMS, dikkere sterren, dauwmarge, bewolking)
  en de telefoonpagina met poort (standaard 8642).
- **Rode modus**: helderheid van 20 tot 100%.
- **Taal · Language**: Nederlands of English, voor de hele app en de telefoonpagina. De wissel
  werkt direct; `nachtwacht-cli` blijft Nederlands.
- **Updates**: zie [installeren.md](installeren.md#bijwerken).
