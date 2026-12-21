# Proef met plate solving

Nightgazer heeft een eigen plate solver: hij herkent aan de sterren op een opname welk stuk
hemel erop staat, zonder ASTAP, astrometry.net of internet. Daarop bouwen *Synchroniseer
montering*, *Richten en centreren* en het tabblad *Kadreren*. Alles is getest tegen de hemel van
de ingebouwde simulator; een echte opname van de echte hemel heeft de solver nog niet gezien.
Die punten staan onderaan bij [Wat we precies willen weten](#wat-we-precies-willen-weten) en
komen in de stappen terug met **→ noteer**.

De proef heeft twee delen: binnen, met een opname die je al hebt (een kwartier), en aan de
telescoop (een half uur, op een heldere avond). Houd pen en papier (of een tekstbestand) bij de
hand en schrijf bij elke **→ noteer** op wat je ziet, ook als het klopt.

## Voorbereiding

1. Download de sterrencatalogus één keer, thuis met internet: tabblad *Apparatuur*, kaart
   *Plate solving*, *Downloaden* (≈ 26 MB). De kaart verschijnt zodra er een camera of
   montering verbonden is; verbind desnoods de simulatorcamera. Of op de opdrachtregel:

   ```powershell
   nightgazer-cli catalogus download
   nightgazer-cli catalogus controleer
   ```

   **→ noteer** hoe lang het downloaden duurde en wat *Controleren* zegt.
2. Kijk in *Instellingen › Uitrusting* of brandpuntsafstand (731 mm) en camera (Canon 6D,
   6,54 µm) kloppen. Daarop rekent de solver zijn schaal: 1,85″ per pixel.
3. Zoek twee of drie light frames van de 6D op die je al hebt, het liefst één als CR2 en één als
   FITS (bijvoorbeeld uit NINA), van een doel waarvan je de positie weet. Neem gewone subs (een
   paar minuten belicht), geen darks of flats.

## Binnen: een opname die je al hebt

### Met de opdrachtregel

Open PowerShell in de map met de opnames. Vervang de naam en de positie door die van jouw doel
(RA en Dec in J2000, zoals in *Doelen*):

```powershell
nightgazer-cli oplossen IMG_0123.CR2 ra=05:35:17 dec=-05:23:28
nightgazer-cli oplossen M42_Light_001.fits
```

Een FITS uit NINA heeft de positie en de optiek al in de header; bij een CR2 geef je de positie
zelf (anders zoekt hij de hele hemel af, wat langer duurt). Het antwoord noemt het midden
(J2000), de schaal, het beeldveld, de draaiing, het aantal gekoppelde sterren met de restfout
en hoe ver het echte midden van de opgegeven positie lag.

1. **→ noteer** voor elke opname de hele uitvoer (kopiëren en plakken is het makkelijkst), en
   hoe lang het duurde.
2. Klopt de schaal (≈ 1,85″/px)? Klopt het midden ongeveer met waar je het doel in beeld had?
3. Lukt het niet, probeer dan met een ruimere zoekstraal of blind, en **→ noteer** de melding
   en wat wel werkte:

   ```powershell
   nightgazer-cli oplossen IMG_0123.CR2 ra=05:35:17 dec=-05:23:28 straal=15
   nightgazer-cli oplossen IMG_0123.CR2 blind tijd=300
   ```

4. Schrijf een kopie met de oplossing erin en open die in een ander programma dat WCS leest
   (bijvoorbeeld ASTAP of Siril):

   ```powershell
   nightgazer-cli oplossen IMG_0123.CR2 ra=05:35:17 dec=-05:23:28 uit=IMG_0123-wcs.fits
   ```

   **→ noteer** of dat programma de coördinaten van een paar sterren in de hoeken goed
   aanwijst (vergelijk met Stellarium of Aladin). Het origineel blijft onaangeroerd.

### Met de app

1. Kies in *Kadreren* het doel van je opname. **→ noteer** of het kader (het beeldveld van de 6D
   op 731 mm) even groot is als wat er op je opname staat, en of de ellips van het doel klopt.
2. Zet het kader op de camerahoek die je opname had (de *draaiing* uit de opdrachtregel).
   **→ noteer** of het kader nu op je opname lijkt: zelfde sterren in de hoeken?

## Aan de telescoop

Op een heldere avond, met de montering uitgelijnd, tijd en plaats goed (*Apparatuur ›
Montering › Tijd en plaats naar montering*) en de 6D scherpgesteld.

### Oplossen

1. Richt op een doel (bijvoorbeeld M42 of M31) met *Richten…*.
2. Klik op de kaart *Plate solving* op *Opname maken en oplossen* (standaard 5 s, bin 1).
   **→ noteer** het resultaat: *Montering ernaast*, de draaiing, de schaal (en of er een
   waarschuwing over de brandpuntsafstand kwam), de rekentijd en het aantal sterren.
3. Kijk naar de overlay op de opname: liggen de rondjes op sterren, ook in de vier hoeken? Staat
   de naam van het doel op de goede plek, en wijzen N en O de goede kant op? **→ noteer** het,
   en maak een schermafbeelding.
4. Zet *Opnames bewaren* aan, maak een gewone opname (*Opname*) en klik op *Los laatste opname
   op*. **→ noteer** of er *WCS in de header gezet* komt (alleen bij FITS; bij een CR2 hoort
   er niets te gebeuren).

### Synchroniseren

1. Klik op *Synchroniseer montering…*. **→ noteer** wat de melding zegt (hoeveel boogminuten de
   montering verschoof).
2. Maak nog een opname en los die op. *Montering ernaast* hoort nu bijna 0 te zijn.
   **→ noteer** de waarde.
3. Start PHD2 met geleiden en probeer *Synchroniseer montering…* nog eens. Dat hoort geweigerd
   te worden. **→ noteer** de tekst. Stop daarna het geleiden.

### Centreren

1. Kies een tweede doel aan de andere kant van de hemel en klik bij *Montering › Richten* op
   *Richten en centreren…*. Lees de bevestiging en klik op *Ja, richten en centreren*.
2. Volg de stappen op de kaart *Plate solving*: richten, wachten, belichten, opgelost (afstand),
   sync, opnieuw richten. **→ noteer** hoeveel opnames het kostte, de afstand na elke opname en
   de totale tijd.
3. Doe het nog eens met *Methode: Verschuiven* (*Instellingen voor oplossen en centreren*).
   **→ noteer** het verschil.
4. Laat PHD2 geleiden en start *Richten en centreren…* nog eens. **→ noteer** of het geleiden
   eerst gestopt werd (het logboek zegt het).
5. Kies in *Kadreren* een mozaïek van 2 × 1 en klik op *Richt op paneel 2 en centreer*.
   **→ noteer** of het tweede paneel op de opname komt waar het kader het voorspelde.

## Afsluiten en insturen

1. Open *Logboek* (onderaan rechts in *Apparatuur*), klik op *Bewaren…* en bewaar het als
   tekstbestand. De stappen van het centreren staan erin met *Centreren:* ervoor.
2. Stuur dat bestand samen met je aantekeningen, de uitvoer van de opdrachtregel en de
   schermafbeeldingen op (in je bericht, of als bijlage bij een
   [GitHub-issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues)). Vermeld de
   versie van Nightgazer (linksonder in het venster). Stuur ook één CR2 en één FITS mee die wel
   of niet oplosten, als dat kan.

## Wat we precies willen weten

Deze punten konden zonder echte hemel niet gecontroleerd worden:

1. **Echte hemel.** Lost de solver echte 6D-opnames op, hoe snel, en met hoeveel gekoppelde
   sterren? De simulator tekent precies de sterren uit de catalogus; aan de echte hemel zijn er
   ook sterren die er niet in staan, en mist de catalogus soms een ster.
2. **Vervorming in de hoeken.** De oplossing is een vlak (TAN) model zonder correctie voor
   vervorming van de optiek. Liggen de overlay-rondjes en de WCS in de hoeken nog op de sterren
   (binnen een paar pixels)?
3. **CR2.** Het CR2 van de 6D gaat als Bayer-beeld (superpixels) de solver in. Lukt dat net zo
   goed als met een FITS uit NINA?
4. **Draaiing en spiegeling.** Klopt de draaiing met wat NINA of ASTAP voor dezelfde opname
   zegt (Nightgazer meet de positiehoek van boven in het beeld, van noord via oost)? Is het
   beeld van de 6D niet gespiegeld?
5. **Sync bij de CEM25P.** Verschuift een sync het model van de montering zoals verwacht, ook
   na een meridiaanwissel?
6. **Centreren in de praktijk.** Is 2 s wachttijd genoeg voor de CEM25P, en komt hij binnen
   30″ in twee à drie opnames?
