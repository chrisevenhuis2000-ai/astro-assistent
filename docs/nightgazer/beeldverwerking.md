# Beeldverwerking: van subs naar eindbeeld

Dit is de werkvolgorde die Nightgazer volgt, met per stap wat het doet en wanneer je hem
gebruikt. Alles kan via de opdrachtregel ([cli.md](cli.md)); de stappen vanaf
*achtergrond* ook in het tabblad **Bewerken**.

Twee begrippen vooraf:

- **Lineair** betekent dat de pixelwaarden nog evenredig zijn met het licht. Een lineair beeld
  ziet er bijna zwart uit. Kalibreren, stapelen, achtergrond, kleur en ruis horen in deze fase.
- **Gestretcht** betekent dat het beeld is opgerekt om het zichtbaar te maken. Daarna doe je
  alleen nog contrast en verzadiging.

## 1. Masters maken

Een **master** is het gemiddelde van veel kalibratieframes, met uitschieters (kosmische
straling, satellieten) eruit.

| Master | Opnemen | Waarvoor |
|---|---|---|
| Bias | kortste sluitertijd, dop erop | het vaste offset van de sensor |
| Dark | zelfde sluitertijd en ISO als je lights, dop erop | warme pixels en donkerstroom |
| Flat | egaal licht (lichtpaneel of schemerhemel) | vignettering en stof |

Nightgazer stapelt bias en darks met Winsorized sigma-clipping zonder normalisatie, zodat het
offset behouden blijft. Flats worden eerst ontdaan van bias en dark en per Bayer-kleur op 1
gezet. Bij minder dan 15 flats valt hij terug op percentile clipping.

## 2. Lijnen en banding (vooral de 6D)

De 6D heeft soms horizontale banding en een enkele defecte kolom. `nachtwacht-cli banding`
haalt rij-banding per sub weg zonder sterren of nevels aan te tasten: elke rij wordt vergeleken
met zijn buren. Voor vaste defecte lijnen maak je eerst een referentie van niet-uitgelijnde subs
(`lijnen referentie`), zoek je de lijnen (`lijnen zoek`) en corrigeer je ze per sub
(`lijnen corrigeer --tabel`).

## 3. Kalibreren en debayeren

`kalibreer` trekt bias en dark af en deelt door de flat. De dark wordt per frame geschaald
(dark-optimalisatie), handig voor een ongekoelde camera waarvan de temperatuur 's nachts
verandert. Met `--debayer` wordt het beeld meteen kleur; standaard met de methode van
Malvar, He en Cutler (scherp, weinig kleurranden).

## 4. Uitlijnen en stapelen

`stapel` vindt in elke sub de sterren, koppelt ze aan de referentie (ook na een meridian flip)
en integreert. Schonere subs tellen zwaarder (gewicht naar ruis of FWHM), uitschieters zoals
satellietsporen worden weggeclipt. Met `--max-fwhm 1.5` vallen subs met wazige sterren weg.

## 5. Achtergrond en gradiënten

Lichtvervuiling en maanlicht geven een helling over het beeld. **Achtergrond** past een glad
model aan het beeld (polynoom, graad 1 tot 4) en trekt het af. Dat is snel en goed bij een
nette helling. **Gradiënt (steunpunten)** (`gradient-punten`) legt een gladde spline door
meetvakken op lege hemel en volgt daardoor ook gloed die geen polynoom is: stadslicht dat vanaf
één rand wegzakt, een gloed in een hoek, vignettering (dan *Delen* in plaats van *Aftrekken*).
De punten kiest hij zelf (vakken op sterren of nevel vallen af) of je zet ze met de hand. Kijk
na afloop naar het achtergrondmodel: zit er nevel in, haal dan de punten daar weg of verlaag
de *Tolerantie*. Bij een groot object dat het hele beeld vult werken beide slecht; dan kan
**gradient** (Multiscale Gradient Correction) een groothoekopname van hetzelfde veld als
referentie gebruiken.

## 6. Kleur

- **Kleurbalans** (Bewerken): achtergrond neutraal en groen weg.
- **Fotometrische kleurkalibratie** (`kleur`, en in Bewerken *Kleurkalibratie
  (fotometrisch)*): Nightgazer zoekt uit waar het beeld aan de hemel staat (plate solve), meet
  de helderheid van honderden sterren en vergelijkt die met hun echte kleur uit de
  APASS-catalogus. Zo wordt wit echt wit (standaard: de kleur van de zon, G2V; of een eigen
  B−V en r′−V). Heeft de laptop geen internet, geef dan een catalogusbestand mee met
  `--catalogus`. In Bewerken meet je één keer (knop *Meten*); de stap bewaart de factoren, dus
  een werkstroom of batch heeft daarna geen internet meer nodig. Een witreferentie "gemiddeld
  spiraalstelsel" zit er bewust niet in: we vonden geen gepubliceerde B−V en r′−V die we konden
  controleren. Kies *Eigen* als je zelf een waarde hebt.

## 7. Deconvolutie, ruis en scherpte

**Deconvolutie** (`deconvolutie`) draait het vervagen door seeing en optiek deels terug
(Richardson–Lucy). Doe het lineair en vóór de ruisreductie, want ruisreductie verandert de
vorm van de sterren. De PSF (de vorm van een ster) meet Nightgazer aan ronde, losse,
onverzadigde sterren; in Bewerken meet je die het best één keer op het hele beeld. Begin met
de preset *Voorzichtig* bij matige seeing: te veel iteraties geven korrels in de achtergrond en
ringen rond sterren, ook met de bescherming. Het effect zie je alleen op volle resolutie, dus
in een preview.

**Ruis (MMT)** en **Verscherpen** werken met de *multiscale median transform*: het beeld wordt
opgesplitst in lagen van fijn naar grof detail. *Ruis* dempt in elke laag wat onder de drempel
blijft, helderheid en kleurruis apart, en spaart sterren en heldere delen. *Verscherpen*
versterkt de middelste lagen, alleen waar echt signaal is, met veel minder donkere ringen dan
een unsharp mask.

**Ruis (NLM)** (`ruis-nlm`) is non-local means: elk pixel wordt het gemiddelde van pixels
waarvan de omgeving erop lijkt. Randen, filamenten en sterren blijven daardoor scherper dan bij
gewoon vervagen. Op lineaire data maakt hij de ruis eerst overal even groot (Anscombe), omdat
die met het signaal groeit. Kies MMT als de ruis grofkorrelig is, NLM als je fijne structuur
wilt houden; samen gebruiken is zelden nodig.

## 7a. Sterren apart (nevel los bewerken)

**Sterren weg** splitst het beeld in een sterloos beeld en een sterrenlaag; **Sterren terug**
zet ze er weer in. Daartussen bewerk je alleen de nevel: stretch, lokaal contrast, verzadiging
en curven trekken de sterren dan niet mee, zodat ze klein en wit blijven. Een goede volgorde:

1. gradiënt weg, kleurkalibratie, deconvolutie (alles lineair, met sterren);
2. **Sterren weg** (nog lineair);
3. ruis op het sterloze beeld (zonder sterren vindt NLM of MMT ze ook niet als structuur);
4. stretch (automatisch of *Histogram*), lokaal contrast, verzadiging, curven;
5. **Sterren terug** (*Auto* = screen na de stretch), eventueel met *Hoeveelheid* onder 1.

Zie het voorbeeld *Voorbeeld: nevel apart bewerken* onder *Werkstroom*. De sterrenlaag gaat mee
met bijsnijden en met stretches die per pixel werken (automatisch, *Histogram*): hij krijgt
dan precies dezelfde stretch. Na een *masked* of *HDR*-stretch kan dat niet; haal de sterren
dan pas ná die stretch weg. Lokaal contrast, verzadiging en curven raken de sterrenlaag niet.

**Eerlijke grenzen.** Dit is de klassieke methode (sterren vinden, uitsnijden en het gat
opvullen), zonder neuraal netwerk. In een gewoon veld werkt dat goed, maar in een dicht
Melkwegveld of in heldere nevel met veel kleine sterren is hij duidelijk minder goed dan
neurale programma's: zwakke sterren blijven staan, sterren op een heldere rand laten een
zachte vlek achter en een gat wordt soms iets te glad. Doe **eerst Sterren weg en dan pas
ruisreductie**: na sterke ruisreductie vindt hij in de gladde achtergrond duizenden "bronnen"
die geen ster zijn (op ons testbeeld 16 000 in plaats van ongeveer 250).

De presets van de nieuwe stappen (gradiënt, deconvolutie, NLM, sterren) zijn alleen afgesteld
op **synthetische** testbeelden (een gegenereerd veld met gradiënt, nevel en een paar honderd
sterren), nog niet op echte opnamen. Begin met *Standaard* en kijk in een preview.

## 8. Stretch

| Soort | Wanneer |
|---|---|
| Automatisch | snel en goed voor de meeste beelden |
| Masked | heldere kernen (M42, M31) branden niet door, sterren blijven klein |
| HDR | masked stretch plus lokaal contrast (CLAHE) en deringing: het meeste detail in nevels met een groot helderheidsbereik |

## 9. Na de stretch

**Lokaal contrast** (CLAHE) haalt structuur in nevels naar voren. **Verzadiging** werkt in
Lab-kleur, zodat de donkere achtergrond geen extra kleurruis krijgt.

## 10. Afwerken

- **Curven**: fijn regelen van helderheid en contrast, of één kleurkanaal bijsturen. De curve
  is monotoon (Fritsch–Carlson), dus hij keert nooit om en schiet niet over.
- **Sterren kleiner**: een minimumfilter van 3×3 pixels, alleen waar het sterrenmasker zit
  (fijne, heldere structuren uit de mediaantransformatie). Eén stap is meestal genoeg; met 731 mm
  en de pixels van de 6D zijn sterren een paar pixels groot.
- **Bijsnijden**: haal de randen weg waar na het uitlijnen niet alle subs overlappen.

## Hα en RGB combineren

Heb je een opname door een Hα- of dualbandfilter, dan voegt `ha` die toe aan je RGB-beeld.
Eerst maakt Nightgazer uit rood en Hα een synthetisch breedband-rood, zodat sterren hun kleur
houden. Daarna komt de helderheid uit het met Hα versterkte beeld en de kleur uit de
HaRGB-combinatie. `--k` bepaalt hoe sterk het Hα meedoet. Bij een 6D met dualbandfilter is het
rode kanaal van die opname je Hα.

## Een werkstroom hergebruiken

In **Bewerken** bewaar je de stappen als werkstroom. Bij *Opslaan op volle resolutie* komt er
een `.werkstroom.json` naast het beeld. Dezelfde stappen pas je met
`nachtwacht-cli werkstroom IN UIT JSON` toe op een volgend beeld, bijvoorbeeld automatisch
aan het einde van de pipeline.
