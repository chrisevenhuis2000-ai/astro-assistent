# Proef met de flats-assistent

Proeven met de kaart *Flats* (zie [De app, tabblad voor tabblad](tabbladen.md#flats)) met de
Canon 6D:

- **A. Binnen met de simulator** (tien minuten): de kaart leren kennen.
- **B. Met een lichtpaneel of T-shirt** (een kwartier, na een nacht of overdag binnen): de
  belichting zoeken, flats en bias, de controle, en of *Stapelen* ze vindt.
- **C. Schemerflats** (een halfuur rond zonsondergang, als je wilt).
- **D. In de sequencer** (tien minuten).

De assistent is gebouwd en getest tegen de simulator (een paneel met kleur, vignettering en
stof, en een donker wordende hemel). Aan de echte 6D is hij nog nooit gebruikt. Wat daardoor
nog niet vaststaat, staat onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten)
en komt in de stappen terug met **→ noteer**.

## A. Binnen met de simulator

1. *Apparatuur*: kies voor de camera *Simulator* en verbind hem. Onder de camera staat de kaart
   *Flats*.
2. Licht *lichtpaneel*, aantal 5, *Daarna* *bias* met 3. Klik *Belichting zoeken*. Er komen
   proefopnames met per kleurkanaal een balkje (de groene band is 40–50 %), dan de flats en
   de vraag om af te dekken (*Afgedekt, verder*), dan de bias.
3. **→ noteer** wat er bij *Controle* staat en in welke map de flats komen.
4. Of op de opdrachtregel: `nightgazer-cli flats --sim --aantal 5` (zie [cli](cli.md#flats)).

## B. Met een lichtpaneel of T-shirt

Heb je een flatpaneel dat Nightgazer kan bedienen (verbonden op *Apparatuur*, via ASCOM, Alpaca
of INDI), dan staat er bij *Licht: lichtpaneel* een regel **Flatpaneel** met *Zelf bedienen* en
de helderheid. De assistent zet dan zelf de lamp aan, dimt hem als het op de kortste sluitertijd
nog te licht is, doet hem uit en sluit de klep voor de bias of dark-flats (de vraag om af te
dekken vervalt bij een paneel met klep) en zet de lamp en de klep na afloop terug. Dit is alleen
tegen de simulator getest.

**Voorbereiding.** Het liefst na de nacht, met dezelfde focus en camerastand als de lights
(niets aan de camera of focuser veranderen). 6D op **M**, verbonden op *Apparatuur*. Kies bij
*Doel* hetzelfde doel als de lights, zodat de flats in dezelfde nachtmap komen.

1. **Instellingen.** Licht *lichtpaneel* (of *T-shirt*), aantal 25, ISO: de kaart zegt welke
   ISO de lights van vannacht hadden (*lights van vannacht: ISO …*). *Daarna* *bias*, 25.
2. **Zoeken.** Klik *Belichting zoeken*. **→ noteer** elke proef (tijd en de drie percentages,
   staan rechts onder *BELICHTING ZOEKEN*) en de gevonden belichting. Hoe lang duurde het?
3. **Flats.** **→ noteer** of er flats afgekeurd worden (*… opnames afgekeurd*) en hoe lang 25
   flats duren.
4. **Bias.** Dop erop, paneel uit, *Afgedekt, verder*. **→ noteer** hoe lang 25 bias duren
   (de kortste sluitertijd van de 6D).
5. **Controle.** **→ noteer** *Hoeken t.o.v. midden*, *Scheef licht*, *Stofvlekken* en
   *Afgekapt*, en de opmerkingen eronder. Maak een schermafbeelding.
6. **Vergelijken.** Open een flat in *Beeld* en kijk of het histogram rond 40–50 % staat en
   of de stofvlekken die de kaart telt ook in het beeld te zien zijn. **→ noteer** wat je ziet.
7. **Stapelen.** Open *Stapelen* met de nachtmap. **→ noteer** of de flats en de bias bij
   *Plan* gevonden worden (geen oranje *geen flat*).

## C. Schemerflats

1. Rond zonsondergang (zon net onder): telescoop hoog aan de hemel, weg van de zon, volgen uit.
2. Licht *schemerhemel*, aantal 20, *Daarna* *geen* of *bias*. Klik *Belichting zoeken*.
   **→ noteer** of hij eerst wacht (*Nog te licht*), welke tijden hij per flat kiest (die
   moeten langer worden), hoeveel er afgekeurd worden en wanneer hij stopt (*Te donker
   geworden*).

## D. In de sequencer

1. *Sequentie*: voeg bij een doel een set *Flat* toe. Onder *…* staat *Belichting automatisch
   zoeken (flats-assistent)*; zet dat aan. In de kolom *Belichting* staat dan *automatisch*.
2. Draai het plan (met de simulator, of met de 6D en het paneel). Bij de set vraagt de
   sequencer om het flatpaneel; na bevestigen zoekt hij de belichting. **→ noteer** wat er in
   het logboek staat (*Flats voor …: belichting zoeken…*, *Belichting gevonden: …*).
3. Zet het vinkje uit en draai opnieuw: dan vraagt hij om het paneel en neemt hij de vaste
   belichting, zoals vroeger.

## Afsluiten en insturen

1. Bewaar het logboek van *Apparatuur* (onderaan, *Bewaren…*).
2. Stuur het logboek met je aantekeningen, de schermafbeelding van de controle en één flat en
   één bias (FITS) op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)), met de
   versie van Nightgazer.

## Wat we precies willen weten

1. **Zwartniveau.** De assistent rekent met een zwartniveau van 2048 ADU voor een 14-bits
   Canon. Dat is de gangbare waarde, maar niet aan de eigen 6D gemeten. Een bias laat het zien
   (de mediaan van een bias hoort rond 2048 te liggen).
2. **Bereik.** Het niveau is (mediaan − zwart) / (max − zwart). Waar de 6D verzadigt bij
   ISO 800 en 1600 is niet gemeten; daarom is het doel 45 % en niet hoger.
3. **Sluitertijden.** De assistent kiest alleen standen uit de tabel van de camera
   (1/4000 … 30 s). Klopt de werkelijke belichting bij heel korte tijden (1/1000 en korter) met
   de tabel, of geeft het paneel dan streepvorming (sluiterspleet)?
4. **Kleur.** Bij een wit paneel krijgt blauw bij de 6D vaak het minst licht. Waarschuwt de
   assistent terecht (*Eén kleurkanaal krijgt erg weinig licht*)?
5. **Stof en scheef licht.** Komen de getallen overeen met wat je in de flat ziet?
6. **Bias of dark-flats.** De assistent raadt bias aan (flats duren een fractie van een
   seconde). Laat het stapelen met bias een schone achtergrond zien, zonder ringen of een te
   donkere rand?
