# Proef met de pooluitlijning

Proeven met de meethulp op het tabblad *Pooluitlijning* (zie
[De app, tabblad voor tabblad](tabbladen.md#pooluitlijning)) met de CEM25P en de Canon 6D op
731 mm:

- **A. Binnen met de simulator** (tien minuten, overdag kan): de stappen leren kennen.
- **B. Aan de telescoop: meten** (een kwartier): drie punten, de uitkomst, vergelijken met de
  poolzoeker.
- **C. Aan de telescoop: bijstellen** (een kwartier tot een halfuur): de knoppen volgen tot
  binnen 1′, en controleren.
- **D. Met de hand draaien** (tien minuten, als je wilt).

De meethulp is gebouwd en getest op een synthetische hemel en tegen de simulator (met een
bekende poolfout en refractie). Aan een echte montering is hij nog nooit gebruikt. Wat daardoor
nog niet vaststaat, staat onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten)
en komt in de stappen terug met **→ noteer**. Schrijf bij elke **→ noteer** op wat je ziet, ook
als het klopt.

## A. Binnen met de simulator

1. *Apparatuur*: kies voor montering en camera *Simulator*, verbind ze en klik *Ontparkeren*.
2. *Pooluitlijning*: bovenaan staan de vijf stappen. Bij *Apparatuur controleren* moeten camera,
   montering en sterrencatalogus groen zijn (de simulator lost op tegen zijn eigen hemel).
3. Zet het beginpunt op *kies*, uurhoek −1,5 u, declinatie +20°, richting *naar het oosten*.
   Onder de knoppen staan de drie punten met hun hoogte. Zet de uurhoek op +0,5 u: er staat
   dat punt 2 over de meridiaan komt, en er beweegt niets.
4. Terug naar −1,5 u, klik *Meten starten*. Per punt: *richten…*, *belichten*, *oplossen…*,
   *opgelost*. Daarna de uitkomst (de simulator heeft standaard geen poolfout, dus bijna 0′).
5. Klik *Bijstellen*, wacht een paar metingen, klik *Klaar*. Daarna *Opnieuw drie punten
   meten, zonder bijstellen*, en halverwege *Afbreken*: **→ noteer** of de montering stopt en
   of *Het volgen staat weer zoals het was* in het logboek staat.

## B. Aan de telescoop: meten

**Voorbereiding.** Montering waterpas en grof uitgelijnd met de poolzoeker (stap 1 van de
handmatige hulp onderaan de pagina). 6D op **M**, scherpgesteld (zie
[proef-scherpstellen](proef-scherpstellen.md)); sterrencatalogus gedownload (*Apparatuur ›
Plate solving*). Montering en camera verbonden, ontparkeerd, volgen aan. Noteer de klokstand
van Polaris die je in de poolzoeker instelde.

1. **Instellingen.** Stap 15°, belichting 2 s (ISO van de camerakaart, 1600 is een goed
   begin), tolerantie 1′, refractie aan. Kies het beginpunt zo dat alle drie de punten groen
   zijn (hoogte boven je balkonhorizon). **→ noteer** het beginpunt en de richting.
2. **Meten.** Klik *Meten starten*. **→ noteer** hoe lang elk punt duurt (richten, belichten,
   oplossen) en of er een punt mislukt.
3. **Uitkomst.** **→ noteer** de hoogte- en azimutfout, de onzekerheid (± na *GEMETEN FOUT*) en
   de rest (in het logboek, *rest …″*). Maak een schermafbeelding.
4. **Herhalen.** Klik *Klaar zonder bijstellen* en meet nog een keer met *Alleen controleren*
   (zelfde instellingen). **→ noteer** het verschil tussen de twee metingen (dat zegt hoeveel
   de meting schommelt).
5. **Andere stap.** Meet nog een keer met stap 20° (als de punten passen). **→ noteer** of de
   uitkomst gelijk blijft binnen de onzekerheid.

## C. Aan de telescoop: bijstellen

1. Meet zoals in B en klik *Bijstellen*. Ga achter de montering staan, kijkend naar de pool.
2. **Hoogte.** Draai een klein stukje aan de hoogteknop in de richting die er staat (*as
   omhoog* of *omlaag*). Wacht één opname. **→ noteer** of de stip de goede kant op gaat en
   hoeveel boogminuten een kwartslag van de knop is.
3. **Azimut.** Zet de ene azimutknop een fractie los en draai de andere aan, in de richting
   *kop naar links* of *naar rechts*. **→ noteer** of de stip de goede kant op gaat en of
   *links* en *rechts* kloppen met wat je achter de montering ziet. Wijst een pijl de verkeerde
   kant op, schrijf dan precies op welke knop je hoe draaide.
4. Ga door tot alles groen is (binnen 1′). **→ noteer** hoeveel opnames er *niet opgelost* zijn
   en of er een waarschuwing over *hoogte en azimut slecht uit elkaar te houden* stond.
5. **Vastzetten.** Zet de borgschroeven vast terwijl hij blijft meten. **→ noteer** hoeveel de
   fout verandert door het vastzetten.
6. Klik *Klaar*, dan *Opnieuw drie punten meten, zonder bijstellen*. **→ noteer** de fout van
   deze controle tegen de laatste live-waarde.
7. **Guiding.** Start PHD2 en laat het tien minuten geleiden. **→ noteer** de declinatiedrift
   die PHD2 aangeeft (bijvoorbeeld met *Drift Align* of de grafiek: hoeveel declinatiecorrecties
   steeds dezelfde kant op).

## D. Met de hand draaien

1. Vink *Uuras met de hand draaien* aan (de montering hoeft dan niet verbonden; de 6D wel).
2. Klik *Meten starten*. Bij elk punt vraagt hij de uuras ongeveer 15° te draaien (koppeling
   los, declinatie niet aanraken, koppeling vast) en op *Verder* te klikken. **→ noteer** of de
   vraag duidelijk is en of *Het beeld is maar …° verschoven* verschijnt als je te weinig draait.

## Afsluiten en insturen

1. Bewaar het logboek van *Apparatuur* (onderaan, *Bewaren…*). De geschiedenis van de
   pooluitlijning staat in `pooluitlijning-historie.json` in de gegevensmap.
2. Stuur het logboek met je aantekeningen en de schermafbeeldingen op (in je bericht, of als
   bijlage bij een [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)),
   met de versie van Nightgazer (linksonder in het venster) en `pooluitlijning-historie.json`.

## Wat we precies willen weten

Deze punten konden zonder echte montering niet gecontroleerd worden:

1. **Richting van de knoppen.** *Omhoog/omlaag* en *naar links/rechts* (gezien van achter de
   montering) volgen uit de meetkunde. Welke draairichting van de CEM25P-knoppen daarbij hoort,
   is niet aan een echte CEM25P gecontroleerd; de app noemt daarom alleen de richting van de
   as en welke knop het is.
2. **Nauwkeurigheid met echte opnames.** Op de synthetische hemel is de fout bij stap 15° en
   een oplossing van ≈ 1″ ongeveer 0,4′ rms (zie [algoritmen](algoritmen.md#pooluitlijning)).
   Hoeveel ruis hebben echte oplossingen van de 6D op het balkon (seeing, wind), en klopt de
   gemelde onzekerheid?
3. **Veldhoek.** De passing gebruikt ook de draaiing van het beeld (veldhoek uit de oplossing).
   Als de solver die bij echte opnames slechter meet dan aangenomen (15–30″), wordt de as
   minder goed bepaald. De *rest* in het logboek zegt dat.
4. **Speling en doorbuiging.** De meting neemt aan dat alleen de uuras draait. Speling in de
   declinatie, doorbuiging van de tubus of een kabel die trekt, geven een fout die de app niet
   kan zien. Het verschil tussen B4 en B5 zegt er iets over.
5. **Refractie.** Met refractie aan wijst de as naar de schijnbare pool (op 52° ≈ 0,75′ hoger).
   Geeft PHD2 met refractie aan minder declinatiedrift dan zonder?
6. **Bijstellen.** Hoe snel komen de live-metingen met de 6D over USB, en mislukken er veel
   omdat de opname tijdens het draaien begon?
