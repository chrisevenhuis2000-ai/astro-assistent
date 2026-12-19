# Eerste proef met de CEM25P

Een proef van ongeveer tien minuten, binnen en zonder telescoop, om te zien of Nightgazer de
CEM25P rechtstreeks goed aanstuurt (verbinding *iOptron (seriële poort)*). Een paar dingen uit
het protocol konden niet zonder echte montering gecontroleerd worden; die staan onderaan bij
[Wat we precies willen weten](#wat-we-precies-willen-weten) en komen in de stappen terug met
**→ noteer**.

Houd pen en papier (of een tekstbestand) bij de hand. Schrijf bij elke **→ noteer** op wat je
ziet, ook als het klopt.

## Voorbereiding

1. Zet de montering op het statief, **zonder telescoop en zonder contragewicht**, met vrije
   ruimte rondom. Kabels mogen nergens achter blijven haken.
2. Zet de montering in de **nulstand**: contragewichtas recht omlaag, zadel recht naar de pool
   (zoals voor het aanzetten altijd moet).
3. Sluit de kabel aan tussen de laptop en de montering (of de handcontroller): USB, of de
   seriële kabel met een USB-serieelverloopje. Laat de handcontroller aangesloten, zodat je hem
   kunt aflezen.
4. Zet de montering aan. Wacht tot de handcontroller klaar is met opstarten.
5. Sluit andere programma's die de poort kunnen gebruiken (iOptron Commander, de ASCOM-driver,
   NINA). Een poort kan maar door één programma tegelijk gebruikt worden.
6. Houd tijdens de hele proef één hand bij de aan-uitschakelaar van de montering. In Nightgazer
   stopt de rode knop *Alles stoppen* (rechtsboven) ook alles.

## Verbinden

1. Open Nightgazer, tabblad *Apparatuur*.
2. Kies bij *Montering* de verbinding *iOptron (seriële poort)*.
3. Open de lijst *Poort* en kies de poort van de montering. Weet je niet welke het is: trek de
   kabel eruit, klik op het pijltje naast de lijst, steek hem er weer in en klik nog eens; de
   poort die erbij komt is de goede. **→ noteer** de naam en de omschrijving (bv. `COM4 ·
   Prolific …`).
4. Laat *Baudrate* op *Automatisch* staan en klik op *Verbinden*.
5. **→ noteer**: hoe lang verbinden duurde, of het de eerste keer lukte of pas bij een tweede
   klik op *Verbinden* (of *Opnieuw verbinden*), en een eventuele foutmelding letterlijk.
6. Na het verbinden toont de kaart het model (verwacht: *iOptron CEM25(/P)*), de poort met de
   baudrate en de firmwaredatums. **→ noteer** model, baudrate en de vier datums (hoofdbord,
   handcontroller, RA-motor, Dec-motor), en een waarschuwing als die er staat.
7. Kijk bovenaan het paneel *Montering*: verwacht is de chip *Thuisstand* en *Volgt niet*.
   **→ noteer** welke chips er staan.

## Tijd en plaats

1. Onder *Tijd en plaats* staat het verschil tussen de klok van de montering en die van de
   laptop, en de plaats in de montering. **→ noteer** beide.
2. Klik op *Tijd en plaats naar montering*. Na een paar seconden moet het klokverschil onder de
   2 seconden zijn en de plaats overeenkomen met *Instellingen*. **→ noteer** het nieuwe verschil.
3. Kijk op de handcontroller naar de tijd. Die toont nu de UTC-tijd (in de winter een uur, in de
   zomer twee uur vroeger dan je klok). Dat is zo bedoeld: Nightgazer zet de klok in UTC met
   verschil 0. **→ noteer** wat de handcontroller toont.
4. Kijk in het paneel *iOptron-instellingen* bij *Tijdbron*: verwacht is *via de computer
   (poort)*. **→ noteer** de tijdbron en wat er bij *GPS* staat.

## Kleine bewegingen met de pijlen

Kies eerst een doel weg van de pool, zodat de pijlen duidelijk te volgen zijn:

1. Typ bij *Richten* in het zoekveld de naam van een hoog doel (bijvoorbeeld een ster of nevel
   die nu hoog in het zuiden staat), kies het en klik op *Richten…* en dan *Ja, richten*. De
   montering draait. **→ noteer** of hij vloeiend draait, of de chip *Richt* verschijnt en weer
   verdwijnt, en of daarna *Volgt* staat.
2. Zet de *Snelheid* bij *Handbediening* op 16×.
3. Houd elke pijl ongeveer drie seconden ingedrukt en laat los. Kijk tijdens het bewegen naar
   *RA / Dec (JNow)* onder *Positie* en naar de montering zelf:

   | Pijl | Verwacht in Nightgazer | Verwacht aan de montering |
   |---|---|---|
   | **N** | Dec wordt groter | telescoop beweegt richting de hemelpool |
   | **Z** | Dec wordt kleiner | telescoop beweegt van de pool af |
   | **O** | RA wordt groter, uurhoek kleiner | telescoop beweegt naar het oosten |
   | **W** | RA wordt kleiner, uurhoek groter | telescoop beweegt naar het westen |

   **→ noteer** per pijl wat RA en Dec deden en welke kant de montering op ging. Vooral bij
   **O**: werd RA groter?
4. **→ noteer** na het loslaten van elke pijl of de chip *Volgt* er nog staat.

## Stoppen

1. Kies een doel ver weg aan de andere kant van de hemel en klik op *Richten…* en *Ja,
   richten*.
2. Klik na twee seconden op *Stop montering* (rechtsboven in het paneel).
3. De montering moet direct stoppen. **→ noteer** of hij stopte, hoe snel, en of daarna *Volgt*
   of *Volgt niet* staat.

## Parkeren, ontparkeren en thuisstand

1. Klik op *Parkeren…* en *Ja, parkeren*. **→ noteer** naar welke stand hij draait en of de chip
   *Geparkeerd* verschijnt.
2. Klik op *Ontparkeren*. **→ noteer** welke chips er direct daarna staan (*Volgt*, *Volgt
   niet*, *Thuisstand* …) en of de montering zelf iets doet.
3. Klik op *Thuisstand…* en *Ja, naar de thuisstand*. **→ noteer** of hij naar de nulstand
   draait (contragewichtas recht omlaag), welke weg hij neemt, of de chip *Thuisstand* verschijnt
   en of hij daarna stilstaat (*Volgt niet*).

## Instellingen van de montering

1. Vergelijk in het paneel *iOptron-instellingen* de geleidesnelheid, hoogtegrens, het gedrag
   bij de meridiaan en de hoogste richtsnelheid met wat de handcontroller toont (in het menu van
   de handcontroller). **→ noteer** verschillen.
2. Verander de geleidesnelheid RA van 0,50 naar 0,40 en klik op *Toepassen*. Er moet *Toegepast ·
   de montering meldt nu RA 0,40×* verschijnen. Zet hem daarna terug op de oude waarde.
   **→ noteer** of dat lukte.
3. Gebruik *Huidige stand als nulpositie instellen* bij deze proef **niet**.

## Afsluiten en insturen

1. Klik op *Parkeren…* of zet de montering met *Thuisstand…* terug in de nulstand, en klik op
   *Verbreken*.
2. Open *Logboek* (onderaan rechts), klik op *Bewaren…* en bewaar het als tekstbestand.
3. Stuur dat bestand samen met je aantekeningen op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)). Vermeld de
   versie van Nightgazer (linksonder in het venster).

Ging er iets mis (de montering bewoog de verkeerde kant op, stopte niet, of er kwam een fout),
stop dan met *Alles stoppen* of de schakelaar en stuur op wat je tot dan toe hebt.

## Wat we precies willen weten

Deze punten konden zonder echte montering niet gecontroleerd worden:

1. **Richting van pijl O.** Nightgazer stuurt bij **O** de opdracht `:me#` en gaat ervan uit dat
   de montering dan naar het oosten beweegt (RA wordt groter). Klopt dat, of is het omgekeerd?
2. **Volgen na de pijlen en na stoppen.** Blijft de montering volgen na het loslaten van een
   pijl, en na *Stop montering* (`:Q#`)?
3. **Toestand na ontparkeren.** Wat meldt de montering direct na *Ontparkeren*: stilstaan,
   volgen, of nog iets anders?
4. **Thuisstand (`:MH#`).** Draait hij echt naar de nulstand, en staat hij daarna stil met de
   chip *Thuisstand*?
5. **Eerste opdracht na het openen van de poort.** Sommige USB-verloopjes herstarten de
   montering of de handcontroller als de poort opengaat. Lukte het verbinden de eerste keer, of
   pas bij de tweede poging?
6. **Klok op de handcontroller.** Na *Tijd en plaats naar montering* hoort de handcontroller UTC
   als plaatselijke tijd te tonen. Dat is zo bedoeld; noteer alleen of het zo is.
