# Proef met PHD2

Een proef van ongeveer twintig minuten, binnen en zonder telescoop, met de simulators die in
PHD2 zelf zitten. Zo zie je of Nightgazer PHD2 goed bestuurt (kaart *Geleiden · PHD2* in het
tabblad *Apparatuur*) voordat het er 's nachts toe doet. Nightgazer is gebouwd en getest tegen
een nagebootste PHD2 die het protocol van de echte server volgt; een paar dingen kon die niet
uitwijzen. Die staan onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten)
en komen in de stappen terug met **→ noteer**.

Houd pen en papier (of een tekstbestand) bij de hand. Schrijf bij elke **→ noteer** op wat je
ziet, ook als het klopt.

## Voorbereiding

1. Installeer PHD2 als dat nog niet gedaan is (openphdguiding.org). Start het.
2. Maak een profiel voor de proef: *Connect Equipment* (het USB-stekkertje) → *Manage
   Profiles* → *New using Connect Equipment wizard*, of een nieuw leeg profiel. Noem het
   bijvoorbeeld *Proef simulator*. Kies als camera **Simulator** en als montering
   **On-camera** (de simulatorcamera heeft een eigen nagebootste montering). Vul een
   brandpuntsafstand in (bijvoorbeeld 200 mm), zodat PHD2 een pixelschaal kent.
3. Kijk in het menu *Tools* of **Enable Server** aangevinkt is. Laat het nog even zo.
4. Sluit in PHD2 de apparatuur nog **niet** aan (Nightgazer doet dat zo).
5. Open Nightgazer, tabblad *Apparatuur*. De kaart *Geleiden · PHD2* staat rechts.

## Verbinden

1. Klik op *Instellingen* op de kaart. Laat *Computer* op `localhost` en *Instantie* op 1. Kies
   bij *Profiel* het proefprofiel (staat de lijst nog leeg, dan vult hij zich na het verbinden;
   kies het dan en verbind opnieuw). Laat *Bij verbinden de apparatuur in PHD2 verbinden* aan.
2. Klik op *Verbinden*. Binnen een paar seconden hoort het label *Gestopt* te tonen, met de
   versie van PHD2, het profiel, *Apparatuur in PHD2: verbonden*, de pixelschaal en de
   belichting. **→ noteer** wat er staat, en of in PHD2 zelf de camera en montering nu
   verbonden zijn.
3. Kies bij *Profiel* op de kaart een ander profiel terwijl de apparatuur verbonden is.
   **→ noteer** de melding (PHD2 hoort dit te weigeren zolang de apparatuur verbonden is).
   Kies daarna weer het proefprofiel.

## Geleiden en de grafiek

1. Klik op *Lus*. PHD2 begint opnames te maken; het label wordt *Lus*.
2. Klik op *Ster kiezen*. **→ noteer** of PHD2 een ster kiest en wat het label daarna toont.
3. Klik op *Geleiden*. Er draait een rondje; PHD2 kalibreert eerst (een paar minuten; de kaart
   toont de stappen) en gaat dan geleiden. Daarna komt de settle: *Komt tot rust* met een balk.
   Het rondje verdwijnt met *✓* en de tijd tot rust. **→ noteer** hoe lang het duurde en of er
   een fout kwam.
4. Kijk naar de grafiek: RA en Dec per stap, en eronder de RMS. Vergelijk de RMS met wat PHD2
   onderaan zijn eigen venster toont (*RA*, *Dec*, *Tot* in boogseconden, over hetzelfde aantal
   stappen: zet de grafiek in Nightgazer op 50 of 100 stappen en die van PHD2 op hetzelfde
   aantal). **→ noteer** beide.

## Ditheren

1. Klik op *Nu ditheren*. Er komt een *D* in de grafiek, het label *Komt tot rust* en een balk.
   **→ noteer** of PHD2 echt verspringt (in PHD2 zie je het vizier verschuiven) en hoe lang het
   tot rust komen duurt.
2. Zet bij *Instellingen* → *Tot rust komen* de waarde *Hoogstens* op 5 s en dither nog eens.
   Dat lukt waarschijnlijk niet op tijd. **→ noteer** de melding. Zet het daarna terug op 60 s.

## Pauzeren en de ster kwijt

1. Klik op *Pauzeren*, wacht tien seconden en klik op *Hervatten*. **→ noteer** wat het label
   tussendoor en daarna toont.
2. Laat de ster verdwijnen. In PHD2: *Connect Equipment* → het tandwiel naast de camera
   (*Simulator*) kan wolken nabootsen; of bedek in de simulator op een andere manier de ster.
   Lukt dat niet, sla deze stap dan over en **→ noteer** dat. Lukt het wel: het label wordt
   *Ster kwijt*, er komt een × in de grafiek en *Herstel* wacht eerst 30 s. Haal de wolken na
   tien seconden weg. **→ noteer** of PHD2 de ster zelf terugvindt en wat de kaart dan zegt.
3. Laat de wolken nog eens staan, nu langer dan 30 s. Nightgazer stopt PHD2 dan en start opnieuw
   (lus, ster kiezen, geleiden). **→ noteer** wat er gebeurt.

## Omdraaien en stoppen

1. Klik op *Kalibratie omdraaien…* en lees de vraag. Klik op *Annuleren*. (Omdraaien zelf is
   bij deze proef niet nodig.)
2. Klik op *Stop*. **→ noteer** het label daarna (*Gestopt* of *Ster gekozen*).
3. Klik op *Geleiden* en dan rechtsboven op **Alles stoppen**. Het geleiden hoort meteen te
   stoppen.

## Verbinding kwijt en verkeerde instantie

1. Zet in PHD2 *Tools* → *Enable Server* uit. De kaart hoort binnen een paar seconden te melden
   dat de verbinding weg is en af te tellen naar een nieuwe poging. Zet het weer aan; Nightgazer
   verbindt vanzelf opnieuw. **→ noteer** hoe lang dat duurde.
2. *Verbreken*, zet bij *Instellingen* de *Instantie* op 2 en klik op *Verbinden*. De melding
   hoort te zeggen dat PHD2 niet luistert op poort 4401. Zet de instantie terug op 1.
3. (Optioneel) Sluit PHD2, zet *PHD2 starten als hij nog niet draait* aan en klik op
   *Verbinden*. **→ noteer** of Nightgazer PHD2 vindt en start, en waar PHD2 op je computer
   staat (bijvoorbeeld `C:\Program Files (x86)\PHDGuiding2\phd2.exe`). Nightgazer sluit PHD2
   nooit af; dat doe je zelf.

Hetzelfde kan ook vanaf de opdrachtregel: `nightgazer-cli guiding`, `guiding start`,
`guiding dither`, `guiding stop` (zie [cli](cli.md#geleiden-met-phd2)).

## Afsluiten en insturen

1. Klik op *Stop* en *Verbreken*. Sluit in PHD2 de apparatuur af als je wilt.
2. Open het *Logboek* (onderaan rechts in *Apparatuur*), klik op *Bewaren…* en bewaar het als
   tekstbestand. De regels van PHD2 staan erin met de bron *Geleiden*.
3. Stuur dat bestand samen met je aantekeningen op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)). Vermeld de
   versie van Nightgazer (linksonder in het venster) en van PHD2 (*Help* → *About*). Het
   logbestand van PHD2 zelf (*Help* → *Open Log Folder*, het `PHD2_DebugLog_…`-bestand van
   vandaag) helpt ook.

## Wat we precies willen weten

Deze punten konden zonder echte PHD2 niet gecontroleerd worden:

1. **Toestand na Stop.** Na *Stop* met een gekozen ster gaat Nightgazer uit van *Ster gekozen*
   of *Gestopt* (allebei goed). Welke toont PHD2?
2. **Melding bij profiel wisselen** terwijl de apparatuur verbonden is: wat is de precieze tekst?
3. **Twee opdrachten tegelijk.** Wat zegt PHD2 bij ditheren tijdens het kalibreren, of bij
   *Geleiden* terwijl hij al geleidt? (Nightgazer laat dat zelf niet toe, maar NINA kan
   tegelijk aan PHD2 trekken.)
4. **Settle na kalibreren.** Telt *Hoogstens* (60 s) pas na het kalibreren, zoals Nightgazer
   aanneemt? Nightgazer wacht in totaal hoogstens kalibratie + settle + 15 s.
5. **Pauzeren en hervatten.** Meldt PHD2 na *Hervatten* meteen weer *Geleidt*?
6. **Ster kwijt tijdens de lus.** Wat meldt PHD2 als de ster wegvalt terwijl hij alleen een lus
   maakt?
7. **Pixelschaal onbekend.** Zonder brandpuntsafstand in het profiel hoort de kaart
   "onbekend" te tonen en de grafiek in pixels te rekenen. Klopt dat?
8. **Waar PHD2 staat** (voor *PHD2 zelf starten*): het pad en de naam van het programma op
   Windows.
9. **Omdraaien met ASCOM.** Op de echte opstelling: draait PHD2 de kalibratie na een
   meridiaanwissel zelf om als de montering via ASCOM verbonden is (dan is *Kalibratie
   omdraaien* niet nodig)? Zie ook [problemen](problemen.md#geleiden-met-phd2) over de seriële
   poort van de CEM25P.
