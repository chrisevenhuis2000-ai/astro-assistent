# Proef met scherpstellen

Proeven met de kaart *Scherpstellen* (zie [De app, tabblad voor tabblad](tabbladen.md#scherpstellen))
aan de telescoop, met de Canon 6D en een gewone (handmatige) focuser:

- **A. Binnen met de simulator** (tien minuten, overdag kan): de kaart leren kennen.
- **B. Aan de telescoop, op een ster** (een halfuur): scherpstellen met de HFR, vergelijken met
  de 10×-loep van live view, en met een opname achteraf.
- **C. Met een Bahtinov-masker** (een kwartier, als je er een hebt).
- **D. Live view als bron** (tien minuten).

De hulp is gebouwd en getest tegen de simulator (met echte donuts en een nagebootst
Bahtinov-masker) en de nagebootste 6D. Aan een echte telescoop is hij nog nooit gebruikt. Wat
daardoor nog niet vaststaat, staat onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten)
en komt in de stappen terug met **→ noteer**. Schrijf bij elke **→ noteer** op wat je ziet, ook
als het klopt.

## A. Binnen met de simulator

1. Open *Apparatuur* en kies voor camera, focuser en montering *Simulator*. Verbind ze en klik
   bij de montering op *Ontparkeren*.
2. Zet de focuser met *Naar buiten +1000* flink uit focus.
3. Ga naar de kaart *Scherpstellen* (onder de camera) en klik *Start*. Er komt een overzicht
   met een rood rondje om de gekozen ster, en daarna de ster vergroot met de HFR groot.
4. Draai met *Naar binnen −100* terug, een paar keer, met een paar seconden ertussen. De trend
   daalt, er staat *beter*; voorbij het scherpe punt stijgt hij weer (*slechter*). De beste
   HFR staat groen.
5. Klik in het overzicht op een andere ster: de uitsnede springt erheen.
6. Klik *Groot* en daarna *→ terug*.
7. Klik *Stop*.

## B. Aan de telescoop, op een ster

**Voorbereiding.** Telescoop met de 6D (op **M**, **MF**) en de focuser; montering volgt. Vul
bij *Instellingen* de brandpuntsafstand (731 mm) en de opening (152 mm) in, als dat nog niet
zo is. Richt op een ster van ongeveer de 2e tot 4e magnitude, zo hoog mogelijk (minder
seeing). Stel eerst grof scherp met live view of de zoeker tot je sterren ziet.

1. **Start.** *Scherpstellen* › bron *Opnames*, belichting 1 s, ISO van de camerakaart (begin
   met ISO 1600). Klik *Start*. **→ noteer** hoe lang het duurt tot het eerste overzicht er
   is, en daarna hoeveel metingen per minuut er komen (staat onder de cijfers: *… metingen*).
2. **Ster.** **→ noteer** welke ster hij kiest (helder, midden?) en of er een waarschuwing
   *De ster is verzadigd* staat. Zo ja: kortere belichting, lagere ISO, of klik een
   zwakkere ster aan.
3. **Zonder iets te doen.** Laat hem een minuut meten zonder aan de focuser te komen.
   **→ noteer** hoeveel de HFR heen en weer gaat (laagste en hoogste getal) en of *beter* of
   *slechter* er toch soms bij staat.
4. **Scherpstellen.** Draai langzaam, steeds een klein stukje, en wacht telkens twee
   metingen. Ga voorbij het scherpste punt tot het duidelijk slechter wordt, en dan terug tot
   de HFR weer bij de beste (groen) is. **→ noteer** de beste HFR en FWHM (″), en of de trend
   en *beter*/*slechter* je hielpen of in de weg zaten.
5. **Vergelijken met live view.** Klik *Stop*, zet in het paneel *Canon EOS* live view aan met
   **10×** op dezelfde ster. **→ noteer** of de ster in de loep er scherp uitziet, en of je met
   de loep nog beter kunt draaien. Zo ja, doe dat en ga terug naar stap 1: **→ noteer** de HFR
   daarna (beter, slechter of gelijk?).
6. **Een opname achteraf.** Maak met de camerakaart een opname van 30 s en bewaar hem. Meet
   hem met `nachtwacht-cli scherpte BESTAND` (zie [cli](cli.md#scherpstellen)). **→ noteer**
   de HFR van de opname tegen die in de kaart (ze hoeven niet gelijk te zijn: meer sterren,
   langere belichting).
7. **Groot.** Klik *Groot*, ga bij de telescoop staan. **→ noteer** of je de cijfers vanaf de
   focuser kunt lezen. Heb je de telefoonpagina aan (*Instellingen › Bewaking*), kijk dan ook
   op je telefoon: **→ noteer** of de HFR daar staat en hoe vertraagd.

## C. Met een Bahtinov-masker

1. Zet het masker op de telescoop. Richt op een heldere ster (1e tot 2e magnitude).
2. *Scherpstellen* › vink *Bahtinov-masker* aan, belichting 2 tot 4 s (de strepen moeten
   duidelijk zichtbaar zijn), uitsnede 220 px. Klik *Start*. **→ noteer** of er
   *strepen gevonden* staat en of de drie getekende lijnen op de strepen in het beeld liggen.
3. **Ijken.** Klik *IJken*, draai de focuser een klein stukje **naar buiten** (de buis
   langer; een achtste slag is genoeg) en klik *Klaar*. **→ noteer** wat er komt (*richting
   geijkt* of *De streep verschoof te weinig*).
4. **Scherpstellen.** Volg het advies (*draai naar binnen* of *naar buiten*) tot het groen
   wordt en de fout rond 0 schommelt. **→ noteer** of het advies de goede kant op wijst, en
   hoeveel de fout schommelt als je niets doet (in µm).
5. **Schaal.** Draai vanaf scherp een bekend stukje (bijvoorbeeld een kwart slag; weet je
   hoeveel µm dat is, noteer het). **→ noteer** de fout die Nightgazer dan geeft. Daaruit
   volgt of de omrekening naar µm klopt (zie [algoritmen](algoritmen.md#scherpstellen)).
6. Haal het masker eraf, zet *Bahtinov-masker* uit en meet met *Start* de HFR. **→ noteer** of
   die gelijk is aan de beste HFR uit proef B.

## D. Live view als bron

1. Zet live view aan in het paneel *Canon EOS*, met 5× op een heldere ster.
2. *Scherpstellen* › bron *Live view* › *Start*. **→ noteer** of er metingen komen, hoe vaak,
   en of de HFR (in pixels van het zoekerbeeld) daalt als je scherper draait.
3. Probeer hetzelfde bij 10× en met het Bahtinov-masker. **→ noteer** wat werkt en wat niet.

## Afsluiten en insturen

1. Bewaar het logboek van *Apparatuur* (onderaan, *Bewaren…*).
2. Stuur het logboek met je aantekeningen op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)), met de
   versie van Nightgazer (linksonder in het venster). De opname van B6 en een schermafbeelding
   van de kaart met de Bahtinov-strepen helpen ook.

## Wat we precies willen weten

Deze punten konden zonder echte telescoop niet gecontroleerd worden:

1. **Seeing.** Hoeveel springt de HFR bij 1 s belichting op het balkon? De drempel voor
   *beter*/*slechter* is 3 % tegen het gemiddelde van de vorige drie metingen; is dat te
   gevoelig of te traag?
2. **Snelheid.** Hoe lang duurt één meting met de 6D over USB (een uitsnede wordt uit het hele
   beeld geknipt: de 6D kan geen deelbeeld uitlezen)? Is live view merkbaar sneller?
3. **Scherpste punt.** Komt de beste HFR overeen met wat je in de 10×-loep het scherpst
   vindt, en met de scherpste opname achteraf?
4. **Bahtinov-strepen van een echt masker.** Vindt hij de drie strepen bij een echte ster
   (met de spikes van de eigen optiek, seeing en een iets gedraaid masker)?
5. **Bahtinov-schaal.** Klopt de fout in µm? De formule is afgeleid voor een masker met 20°
   tussen de strepen; de factor (2 + tan θ) in de noemer is niet tegen een tweede bron of een
   echte meting gecontroleerd. De nul (scherp) klopt hoe dan ook.
6. **Richting.** Wijst *draai naar binnen* na het ijken de goede kant op, en blijft dat zo
   na de meridian flip?
7. **Verzadiging.** Herkent hij een overbelichte ster bij de 6D (14 bit, bij ISO 1600 al bij
   heldere sterren in 1 s)?
