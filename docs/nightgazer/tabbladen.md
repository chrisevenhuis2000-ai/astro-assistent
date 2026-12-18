# De app, tabblad voor tabblad

Links in de zijbalk staan de tabbladen, gegroepeerd in de volgorde van een avond: *Plannen*
(Vannacht, Doelen), *Opbouwen* (Checklist, Pooluitlijning, Collimatie), *Opnemen* (NINA) en
*Verwerken* (Pipeline, Beeld, Bewerken). *Instellingen* staat onderaan. Onderaan zet je de rode modus aan (`Ctrl+R`): alles
wordt dan rood op zwart, zodat je ogen aan het donker gewend blijven. Hoe fel het rood is, stel
je in bij *Instellingen*. Nightgazer onthoudt de grootte van het venster en het laatste tabblad.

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
- **De nacht in één oogopslag**: één grafiek met schemering, maan en bewolking.
- **Weer per uur**: bewolking laag, midden en hoog, temperatuur, dauwpunt, neerslag, wind.

Het weer komt van [Open-Meteo](https://open-meteo.com). *Vernieuwen* haalt het opnieuw op. De
laatste verwachting wordt bewaard: zonder internet zie je die, met erbij van wanneer hij is.

## Doelen

Een lijst van mooie objecten, gesorteerd op hoe lang ze vannacht in het donker boven jouw
horizon staan. Klik op een kolomkop om anders te sorteren (bruikbare tijd, maximale hoogte,
afstand tot de maan, hoe groot het in je beeld staat).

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
begint opnieuw.

## Pooluitlijning

- **Stap 1, grof met de poolzoeker**: waar Polaris in de poolzoeker van de CEM25P moet staan,
  als live klokstand, met de echte sterren eromheen (omgekeerd, zoals door de zoeker).
- **Zoekkaart voor het blote oog**: Grote Beer en Cassiopeia, om de pool te vinden.
- **Stap 2, fijn met NINA (TPPA)**: de stappen voor Three Point Polar Alignment.
- **Stap 3, controleren.**

## Collimatie

Voor de Mak-Newton. Eerst grof met laser of Cheshire, dan de sterrentest:

1. Zet een heldere ster in het midden en zet de focus flink uit (een "donut").
2. *Opname via NINA* (of open een bestand, of sleep het op het venster).
3. Nightgazer meet hoe ver de schaduw van de vangspiegel uit het midden zit en in welke
   richting.
4. Geef aan wat je deed (*Schroef 1 linksom*, enzovoort) en meet opnieuw. De lijst *Metingen*
   laat zien of elke draai hielp.

Met *Live* neemt hij steeds opnieuw op en meet, tot je het uitzet.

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
  - *Na de stretch*: lokaal contrast, verzadiging.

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
- **Opslaan op volle resolutie** draait alle stappen op het hele beeld en schrijft drie
  bestanden naast het origineel: `.bewerkt.fits`, `.bewerkt.png` (16 bit) en
  `.werkstroom.json`. Die JSON kun je ook zonder venster draaien met
  `nachtwacht-cli werkstroom` (zie [cli.md](cli.md)).

Meer over wat elke stap doet: [beeldverwerking.md](beeldverwerking.md).

## NINA

Live status via de Advanced API-plugin: camera, montering, guiding en focuser, elke 5 seconden
ververst. Bediening: sequence starten en stoppen, montering parkeren, guiding aan en uit. De
knoppen werken alleen als NINA verbonden is. Zolang dat niet zo is, staat eronder hoe je de
plugin eenmalig instelt.

## Pipeline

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
- **Rode modus**: helderheid van 20 tot 100%.
- **Updates**: zie [installeren.md](installeren.md#bijwerken).
