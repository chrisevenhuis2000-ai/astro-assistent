# De eerste nacht met eigen aansturing

Een hele nacht met Nightgazer zonder NINA, met de opstelling waarvoor de app gemaakt is: de
**Explore Scientific 152 Mak-Newton** (731 mm, f/4,8), de **Canon EOS 6D** over USB, de
**iOptron CEM25P** over de seriële poort en **PHD2** met een kleine zoeker-geleider, op het
balkon.

Alles in deze volgorde is tegen de simulator gebouwd en getest; aan deze echte opstelling is het
nog niet samen gebruikt. Doe daarom eerst de proeven binnen (deel 1), dan de nacht (deel 2), en
stuur daarna op wat er staat bij [Wat je terugstuurt](#wat-je-terugstuurt).

## Deel 1. Binnen, de dagen ervoor

Elke proef heeft een deel *binnen* dat zonder telescoop kan. Doe ze in deze volgorde; elk
duurt tien minuten tot een kwartier.

1. [Eerste proef met de CEM25P](proef-cem25p.md): verbinden, tijd en plaats, kleine
   bewegingen, stoppen, parkeren.
2. [Eerste proef met de Canon 6D](proef-6d.md): verbinden over USB, bulb, opslag, CR2-kleuren,
   live view.
3. [Proef met PHD2](proef-phd2.md): verbinden, profiel, geleiden en ditheren met de simulators
   van PHD2.
4. [Proef met plate solving](proef-platesolve.md), deel binnen: de sterrencatalogus
   downloaden (≈ 26 MB, eenmalig) en een eigen 6D-opname oplossen.
5. [Proef met de pooluitlijning](proef-pooluitlijning.md), deel A: de stappen met de
   simulator.
6. [Proef met scherpstellen](proef-scherpstellen.md), deel A.
7. [Proef met de sequencer](proef-sequentie.md), deel A: een plan maken, controleren,
   proefdraaien.
8. [Proef met de flats-assistent](proef-flats.md), deel A.

Zet daarna in *Instellingen*: locatie, de horizon van het balkon, de uitrusting (731 mm, 152
mm, Canon EOS 6D, iOptron CEM25P). Bij *Automatisch*: de map met opnames (de opnamemap van de
sequencer), *Elke nacht vanzelf verwerken* aan, start *Zodra de sequencer klaar is, anders op
de vaste tijd*, en de mail (met *Testmail sturen*).

## Deel 2. De nacht

Volg de *Checklist* in de app; die loopt dezelfde volgorde af. Per stap staat hier wat je
controleert.

### 1. Overdag

- Accu van de 6D vol (of de dummy-accu op netstroom), laptop geladen, genoeg schijfruimte.
- **Vannacht**: is het helder genoeg? **Doelen**: kies één doel dat de hele nacht hoog staat
  boven je balkonhorizon (voor de eerste keer: één doel, geen flip-gevoelige kant).
- **Sequentie**: maak het plan (*+ Doel*, sets lights met ISO en belichting, bijvoorbeeld 120 s
  ISO 800; flip aan; eindacties parkeren en verwerken). **Controle** moet groen zijn;
  *Proefdraaien* laat de tijdlijn zien.

### 2. Opbouw

- Statief waterpas, montering, contragewicht, telescoop in balans (RA en Dec), uitkoelen
  (minstens een uur), dauwband.
- Kabels vast met speling voor de meridian flip; de 6D op **M**, RAW, stabilisatie en
  ruisonderdrukking lange sluitertijd **uit**.

### 3. Apparatuur

Tabblad **Apparatuur**: montering (*iOptron*, COM-poort), camera (*Canon EOS*), PHD2
(*Verbinden*). Montering *Ontparkeren*, volgen aan. **Controleer:** de kaart van de montering
toont tijd en plaats goed; een proefopname van 2 s komt binnen.

### 4. Pooluitlijning

Tabblad **Pooluitlijning**: eerst grof met de poolzoeker (handmatige hulp onderaan de pagina:
de klokstand van Polaris), dan fijn met de meethulp: *Meten starten*, de knoppen volgen tot
binnen 1′, vastzetten, *Opnieuw drie punten meten, zonder bijstellen*. Doe daarbij
[proef-pooluitlijning](proef-pooluitlijning.md) deel B en C. **Controleer:** de controle na
het vastzetten is ook onder 1′ (onder 2′ is prima).

### 5. Scherpstellen

*Apparatuur › Scherpstellen*: op een heldere ster tot de HFR het laagst is, of met het
Bahtinov-masker. Doe [proef-scherpstellen](proef-scherpstellen.md) deel B (en C als je een
masker hebt). **Controleer:** de beste HFR (noteer hem; de sequencer kan later waarschuwen als
de sterren dikker worden).

### 6. Kadreren

Tabblad **Kadreren** of *Doelen › Richten en centreren…*: richten op het doel en centreren met
plate solving. Doe [proef-platesolve](proef-platesolve.md) deel *aan de telescoop*.
**Controleer:** de afwijking na centreren (binnen de tolerantie, standaard 30″).

### 7. Geleiden

PHD2: kalibreren en geleiden (via *Apparatuur › Geleiden · PHD2* of in PHD2 zelf). Zie
[proef-phd2](proef-phd2.md). **Controleer:** RMS onder 1″ na een paar minuten.

### 8. Sequentie

Tabblad **Sequentie**: het plan laden en *Nacht starten*. Doe de eerste twintig minuten
[proef-sequentie](proef-sequentie.md) deel B; laat hem daarna lopen. **Controleer:** de eerste
opname in *Nacht* (histogram niet tegen links, sterren rond), dithering tussen de opnames, de
chip bovenin met het aantal opnames. Met de telefoonpagina aan (*Instellingen › Bewaking*) kun
je binnen meekijken. Komt de meridian flip in de nacht: [proef-sequentie](proef-sequentie.md)
deel C.

### 9. Einde en flats

- De sequencer parkeert de montering aan het eind (eindactie). **Automatisch** start daarna
  vanzelf (of de eindactie *verwerken* doet het): stapelen, afwerken, mailen.
- **Flats** meteen na de nacht, met dezelfde focus en camerastand: *Apparatuur › Flats*,
  lichtpaneel of T-shirt, ISO zoals de lights, *Daarna bias*. Doe daarbij
  [proef-flats](proef-flats.md) deel B. Staan de flats in dezelfde nachtmap, dan gebruikt een
  nieuwe verwerking ze (*Automatisch › Opnieuw*).
- Telescoop afgedekt binnen laten opwarmen.

## Wat je terugstuurt

Stuur na de nacht één bericht (of een
[GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)) met:

1. De **versie** van Nightgazer (linksonder in het venster).
2. Het **logboek van Apparatuur** (*Bewaren…* onderaan op *Apparatuur*) en het **logboek van de
   nacht** (*Sequentie › Nacht › logboek*, *Bewaren…*).
3. Je aantekeningen bij elke **→ noteer** uit de proeven die je deed, in de volgorde hierboven.
4. Uit de gegevensmap: `pooluitlijning-historie.json`, `scherpstellen-historie.json` en
   `sequentie-voortgang.json` uit de nachtmap.
5. Schermafbeeldingen van: de uitkomst van de pooluitlijning, de kaart *Flats* na de controle,
   en *Nacht* halverwege de nacht.
6. Eén light, één flat en één bias (FITS), en de mail van *Automatisch*.
7. Wat er misging of onduidelijk was, ook als je het zelf oploste.

Bij een probleem onderweg: kijk eerst in [Vragen en problemen](problemen.md).
