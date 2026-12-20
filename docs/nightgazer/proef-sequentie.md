# Proef met de sequencer

Drie proeven met het tabblad *Sequentie* (zie [De app, tabblad voor tabblad](tabbladen.md#sequentie)
en [Sequencer: het nachtplan](sequencer.md)):

- **A. Binnen met de simulator** (een halfuur, overdag kan): een plan maken, controleren,
  proefdraaien en een korte nacht tegen de simulator van *Apparatuur*.
- **B. Twintig minuten aan de telescoop**: één doel met de echte montering, camera en PHD2,
  stoppen en hervatten, darks en de verwerking.
- **C. De meridian flip**: een doel dat tijdens de proef door de meridiaan gaat.

De sequencer is gebouwd en getest tegen de simulator en tegen nagebootste apparaten (een
nagebootste CEM25P, Canon 6D en PHD2). Echte apparatuur heeft hij nog nooit bestuurd. Wat
daardoor nog niet vaststaat, staat onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten)
en komt in de stappen terug met **→ noteer**. Schrijf bij elke **→ noteer** op wat je ziet, ook
als het klopt.

## A. Binnen met de simulator

**Voorbereiding.** Open *Apparatuur* en kies voor de camera en de montering *Simulator*.
Verbind ze. PHD2 is niet nodig (met PHD2 en zijn simulators erbij, zie
[Proef met PHD2](proef-phd2.md), wordt het completer). Met de simulatorcamera lost de plate
solver op zonder sterrencatalogus.

1. **Plan maken.** Ga naar *Sequentie* › *Plan* en klik op *Nieuw*. Noem het *Proef binnen*.
2. **Doel.** Klik op *Doel toevoegen*, tabblad *Zoeken*, en kies *NGC 188* (een sterrenhoop
   vlak bij de Poolster; in Nederland staat hij altijd hoog). Klik bij het doel op
   *Voorwaarden aanpassen* en zet *Boven de balkonhorizon* uit als je horizon in het noorden
   hoog is.
3. **Opnames.** Zet de set op 10 s en aantal 5. Voeg met *+ Opnameset* een tweede set toe:
   20 s, aantal 3. **→ noteer** wat er bij *Opslaan* staat (verwacht bij de simulator:
   *FITS*).
4. **Tijd.** Overdag: zet *Niet beginnen voor* op *kloktijd* met de tijd van nu, en *Einde van
   de nacht* op *kloktijd* een halfuur later. 's Avonds na het donker kun je ze laten staan.
5. **Einde van de nacht.** Laat *Geleiden stoppen* en *Montering parkeren* aan, zet *Darks
   maken* aan met 2 per combinatie en laat *eerst vragen om de telescoop af te dekken* aan.
   Zet *Automatisch verwerken* en de mail uit.
6. **Controle.** Ga naar *Controle en tijdlijn*. **→ noteer** de meldingen en of de tijdlijn
   klopt met wat je verwacht (het doel als een lijn hoog in de grafiek, je begin en einde als
   verticale lijnen).
7. **Proefdraaien.** Klik op *Proefdraaien*. Binnen een paar seconden staat er *De nacht is
   klaar* met het verloop. **→ noteer** of iets je vreemd lijkt.
8. **Echt starten tegen de simulator.** Ga naar *Nacht*. In de controle vooraf staan montering
   en camera op ✓. Klik op *Nacht starten*. **→ noteer** of hij richt, centreert en belicht, en
   of het voorbeeld van de laatste opname en de grafieken verschijnen.
9. **Andere tabbladen.** Ga naar *Vannacht* en terug. Bovenin staat een chip met het doel en de
   opname; klikken brengt je terug.
10. **Pauze en overslaan.** Klik op *Pauzeren na deze opname*; na de opname staat er
    *gepauzeerd*. Klik op *Hervatten*. Klik daarna op *Doel overslaan…* en bevestig.
11. **De vraag voor de darks.** Na de lights verschijnt (op elk tabblad) *Dek de telescoop af
    voor de darks en bevestig*. Klik op *Gedaan, ga door*. **→ noteer** of de darks komen en
    in welke map (`DARK/…` in de nachtmap).
12. **Afgelopen.** Na het parkeren staat *De nacht is klaar*. Klik op *Map openen*: per doel en
    set een map met FITS-bestanden, en `sequentie-logboek.txt` en `sequentie-voortgang.json`.
13. **Afsluiten tijdens de nacht.** Start de nacht nog een keer (*Hervatten* of *Opnieuw
    beginnen…*) en sluit Nightgazer met het kruisje terwijl hij belicht. Er komt een vraag;
    kies *Stoppen en afsluiten*. **→ noteer** hoe lang het duurt voor het venster sluit en of
    het logboek eindigt met *Montering geparkeerd* en *Gestopt door de gebruiker*.
14. **Hervatten.** Open Nightgazer opnieuw, *Sequentie* › *Nacht*. Er staat *Deze nacht is al
    begonnen…* met *Hervatten*. Klik erop. **→ noteer** of hij verdergaat waar hij stopte
    (geen opnames dubbel).

## B. Twintig minuten aan de telescoop

Een echte nacht, kort. Opstelling uitgelijnd, de 6D aan de telescoop over USB, de CEM25P
verbonden in *Apparatuur*, PHD2 verbonden (kaart *Geleiden · PHD2*) en gekalibreerd, en de
sterrencatalogus gedownload (*Apparatuur* › *Plate solving*). Blijf bij de montering.

1. **Plan.** Maak *Proef 20 min* met één doel dat nu hoog staat en nog minstens een uur van
   de meridiaan af is (in *Controle en tijdlijn* › *Per doel* staat de doorgang). Eén set:
   60 s, ISO 800, aantal 8, *Opslaan* zoals voorgesteld (*FITS + CR2*). Dither elke 2.
   Darks 3 per combinatie, met de vraag. *Automatisch verwerken* aan, mail naar keuze.
2. **Controle.** Geen fouten? De waarschuwing over bulb hoort erbij als de belichting langer
   dan 30 s is: zet de modusknop van de 6D op **B**.
3. **Start.** *Nacht* › *Nacht starten*. **→ noteer** per stap hoe lang het duurt: richten,
   centreren (hoeveel pogingen, hoe ver ernaast), geleiden starten, de eerste opname.
4. **Opnames.** **→ noteer** of een belichting van 60 s ook ongeveer 60 s duurt (de
   voortgangsbalk en de tijd in het logboek), en hoe lang het binnenhalen duurt.
5. **Bestanden.** Open de map (*Map openen*). In de map van de set horen FITS-bestanden te
   staan, en in de submap `.origineel` de CR2's. **→ noteer** of dat zo is en of de FITS in
   *Beeld* het doel, de belichting en ISO in de header hebben.
6. **Stoppen en hervatten.** Na een paar opnames: *Stoppen na deze opname*. De eindacties
   lopen (geleiden stoppen, parkeren, darks met de vraag). Beantwoord de vraag met
   *Overslaan*. Start dan opnieuw met *Hervatten*. **→ noteer** of hij weer richt, centreert
   en verdergaat met de goede telling.
7. **Einde.** Laat het plan uitlopen, met de darks (dop erop, *Gedaan, ga door*).
   **→ noteer** of daarna op *Automatisch* de verwerking start (*▶ … · na de sequencer*) en
   wat eruit komt.

## C. De meridian flip

Kies een doel dat over ongeveer twintig minuten door de meridiaan gaat (*Controle en
tijdlijn* › *Per doel* › *Doorgang*). Blijf bij de montering met de hand bij de stroom: als de
telescoop tegen de pier dreigt te lopen, zet je hem uit.

1. **Instellingen.** *Plan* › *Opties van het plan* › *Meridian flip*: laat *flippen na* op
   5 minuten en de *grens montering* op 15 minuten, tenzij je weet hoe ver jouw CEM25P na de
   meridiaan doorvolgt. *PHD2 draait de kalibratie zelf om* uit.
2. **Controle.** In de tijdlijn staat een ruit op het flipmoment. **→ noteer** de tijd.
3. **Plan.** Lights van 120 s, aantal 20, geleid, met *na de flip centreren*. Start.
4. **Voor de flip.** Kort voor het flipmoment staat er *Hierna: meridian flip om …*. Begint
   een opname niet meer omdat hij over het flipmoment zou gaan, dan staat er *wachten op de
   meridian flip*.
5. **De flip.** **→ noteer**: draait de montering naar de andere kant, hoe lang duurt het,
   welke pierzijde meldt de montering ervoor en erna (logboek), lukt het centreren daarna,
   en start PHD2 weer met geleiden (en draait de kalibratie om, zie het logboek van PHD2)?
6. **Na de flip.** **→ noteer** of de opnames na de flip goed geleid zijn (RMS in de grafiek)
   en het doel op dezelfde plek staat.

## Afsluiten en insturen

1. Klik in *Sequentie* › *Nacht* › *Logboek* op *Bewaren…* en bewaar het als tekstbestand.
   Pak ook `sequentie-logboek.txt` en `sequentie-voortgang.json` uit de nachtmap (*Map
   openen*).
2. Bewaar het logboek van *Apparatuur* (onderaan rechts, *Bewaren…*); daar staan de regels van
   de montering, de camera en PHD2.
3. Stuur die bestanden samen met je aantekeningen op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)). Vermeld de
   versie van Nightgazer (linksonder in het venster). Het logbestand van PHD2 zelf (*Help* →
   *Open Log Folder*, het `PHD2_DebugLog_…`-bestand van vandaag) helpt ook.

## Wat we precies willen weten

Deze punten konden zonder echte apparatuur niet gecontroleerd worden:

1. **Echte apparatuur.** De sequencer heeft nog nooit een echte montering, camera of PHD2
   bestuurd. Elke stap (richten, centreren, geleiden starten, ditheren, parkeren) is alleen
   tegen de simulator en de nagebootste apparaten gezien.
2. **Grens van de CEM25P.** Hoe ver volgt jouw CEM25P na de meridiaan door voor hij stopt?
   De sequencer gaat uit van 15 minuten. En klopt de pierzijde die Nightgazer voor de iOptron
   schat (de montering meldt hem niet rechtstreeks)?
3. **PHD2 na de flip.** Draait PHD2 de kalibratie om op het verzoek van de sequencer, en
   geleidt hij daarna goed? Of deed PHD2 het al zelf?
4. **Bulb op de 6D.** Duurt een belichting van 60 s of 120 s ook zo lang, en hoeveel tijd zit
   er tussen twee opnames (binnenhalen over USB)?
5. **Verwerken aan het eind.** Start de verwerking van *Automatisch* vanzelf na de nacht, met
   de FITS van de sequencer, en worden de CR2's in `.origineel` overgeslagen (elke opname één
   keer)?
6. **Darks bij de 6D.** De darks komen na de lights met de dop erop. Hoe dicht ligt de
   temperatuur van de darks bij die van de lights (de 6D meet zijn sensor niet precies)?
7. **Afsluiten op Windows.** Komt de vraag bij het kruisje van Nightgazer, bij `Alt+F4` en bij
   *Venster sluiten* op de taakbalk? (Alleen onder Linux geprobeerd.)
8. **Hervatten na een echte onderbreking**, bijvoorbeeld een losgetrokken USB-kabel of een
   laptop die in slaap viel.
