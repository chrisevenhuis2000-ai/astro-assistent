# Beeldverwerking: van subs naar eindbeeld

Dit is de werkvolgorde die Nightgazer volgt, met per stap wat het doet en wanneer je hem
gebruikt. Alles kan via de opdrachtregel ([cli.md](cli.md)); de stappen vanaf
*achtergrond* ook in het tabblad **Bewerken**. Een monocamera met filters, smalband en
dualband staan in [Mono, smalband en dualband](#mono-smalband-en-dualband).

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

De 6D heeft soms horizontale banding en een enkele defecte kolom. `nightgazer-cli banding`
haalt rij-banding per sub weg zonder sterren of nevels aan te tasten: elke rij wordt vergeleken
met zijn buren. Voor vaste defecte lijnen maak je eerst een referentie van niet-uitgelijnde subs
(`lijnen referentie`), zoek je de lijnen (`lijnen zoek`) en corrigeer je ze per sub
(`lijnen corrigeer --tabel`).

## 3. Kalibreren en debayeren

`kalibreer` trekt bias en dark af en deelt door de flat. De dark wordt per frame geschaald
(dark-optimalisatie), handig voor een ongekoelde camera waarvan de temperatuur 's nachts
verandert. Met `--debayer` wordt het beeld meteen kleur; standaard met de methode van
Malvar, He en Cutler (scherp, weinig kleurranden).

### Cosmetische correctie (hete, koude en dode pixels)

Een ongekoelde DSLR als de 6D heeft duizenden **hete pixels**: pixels die in elke sub te
helder zijn. Dark aftrekken haalt het grootste deel weg, maar door ruis en temperatuurverschil
blijft er vaak een rest over, en na het debayeren wordt één heet pixel een gekleurd kruisje.
Daarom vervangt Nightgazer ze **vóór het debayeren**, op het gekalibreerde mozaïek:

- **Uit de master dark**: een pixel dat meer dan 5σ (instelbaar) boven de mediaan van zijn acht
  buren van dezelfde kleur ligt, is heet. De dark heeft geen sterren, dus geen vergissingen.
- **Uit de master flat**: een pixel dat minder dan de helft van zijn buren meet, is dood.
- **Per frame zoeken** (standaard uit): voor pixels die alleen in sommige subs heet zijn (een
  warme nacht) of als je geen darks hebt. Een ster is over meerdere pixels verspreid, een heet
  pixel niet; kandidaten waarvan de directe buren ook boven de achtergrond liggen, blijven
  staan. Een heel zwakke, heel scherpe ster (top onder ± 8σ, FWHM onder 1,3 px) is niet van
  een heet pixel te onderscheiden en kan dan toch verdwijnen; daarom staat dit standaard uit.

Een gevonden pixel krijgt de mediaan van zijn buren van dezelfde kleur. In het verslag staat
hoeveel pixels per sub vervangen zijn. Standaard staat de correctie aan als er een master dark
is (uit de nacht of uit de bibliotheek). Losse frames: `cosmetisch`.

## 4. Uitlijnen en stapelen

`stapel` vindt in elke sub de sterren, koppelt ze aan de referentie (ook na een meridian flip)
en integreert. Schonere subs tellen zwaarder (gewicht naar ruis of FWHM), uitschieters zoals
satellietsporen worden weggeclipt. Met `--max-fwhm 1.5` vallen subs met wazige sterren weg.

### Subs keuren

Niet elke sub is het stapelen waard. Een wolk, een windvlaag of een lamp die aangaat maakt een
opname slechter dan de rest, en zo'n sub haalt de stapel omlaag in plaats van omhoog. Het
tabblad *Subs keuren* (of `nightgazer-cli keur`) meet daarom van elke sub het aantal sterren,
de FWHM, de eccentriciteit van de sterren, de achtergrond en de ruis, en zet die af tegen de
mediaan van de nacht. Regels bepalen wat afvalt; standaard alleen subs met een FWHM boven
1,6 × de mediaan. Dezelfde regels gelden bij het stapelen. Vuistregels:

- Heb je weinig subs (minder dan 20), wees dan mild: elke sub telt, en het wegen op ruis
  dempt slechte subs al.
- Heb je er veel, kies dan *streng*: 10 tot 20% weggooien levert scherpere sterren op en kost
  nauwelijks ruis.
- Blader altijd even met **Blink** door de nacht. Een vliegtuig of satelliet hoeft niet weg
  (dat doet de verwerping), een wolk wel.

De eccentriciteit is `e = √(1 − (b/a)²)` met `a` en `b` de lange en korte as van de ster
(uit de tweede momenten). 0 is rond; tot ongeveer 0,4 zie je er met het oog niets van.

### Tilt en veldkromming

Dezelfde meting geeft per sub de FWHM van elke ster met zijn plek in het beeld. Daar legt
Nightgazer het model `FWHM = a + b·x + c·y + d·r²` doorheen (kleinste kwadraten, met het
afkappen van uitschieters). `b` en `c` zijn de tilt: het verschil in scherpte van de ene rand
naar de andere, uitgedrukt als percentage van de FWHM in het midden. `d` is het verschil
tussen de hoeken en het midden: veldkromming of coma. Eén sub is ruizig; het gemiddelde over
de nacht is betrouwbaar. Zie [tabbladen.md](tabbladen.md#subs-keuren) voor wat je eraan doet.

### Uitschieters verwerpen

Per pixel van de stapel heeft Nightgazer een rijtje waarden, één per sub. Een satelliet,
vliegtuig of kosmisch deeltje geeft in één sub een veel te hoge waarde; die moet eruit voordat
het gemiddelde wordt genomen.

| Methode | Hoe | Wanneer |
|---|---|---|
| Winsorized sigma (standaard) | waarden buiten de grenzen worden eerst naar de grens getrokken, zodat de spreiding niet door de uitschieter zelf wordt opgeblazen; daarna afkappen op 3 σ | vanaf ongeveer 10 subs, bijna altijd goed |
| Sigma clipping | afkappen op n × de spreiding rond de mediaan, herhaald | vanaf ongeveer 10 subs |
| Lineaire fit | de gesorteerde waarden liggen ongeveer op een rechte lijn; wat te ver van die lijn ligt valt af | vanaf 20 subs; beter als de hemel tijdens de nacht van helderheid veranderde |
| ESD-toets | *generalized extreme Studentized deviate*: een statistische toets die zelf bepaalt hoeveel waarden uitschieters zijn, tot een maximum (standaard 30%) | vanaf 25 subs; het meest trefzeker bij veel subs |
| Percentiel | afkappen op een vast deel boven en onder de mediaan | minder dan 8 subs |
| Min/max | altijd de laagste en hoogste n weg | als niets anders werkt; kost signaal |

In het verslag staat hoeveel procent er laag en hoog is verworpen. Een paar tienden van een
procent tot ongeveer 2% is gewoon; veel meer betekent dat de grenzen te krap staan of dat de
subs onderling te veel verschillen (kijk dan eerst bij *Subs keuren*).

### Meerdere nachten

Een doel dat je over meerdere nachten opneemt, stapel je in *Projecten* (of met
`nightgazer-cli project stapel`). De volgorde is: elke nacht kalibreren met zijn **eigen**
masters, en pas daarna alles samen uitlijnen en stapelen.

- **Waarom eigen flats per nacht.** Stof verschuift en de camera zit na het opbouwen nooit
  precies hetzelfde gedraaid; een flat van een andere nacht laat donuts achter of maakt nieuwe.
  Heeft een nacht geen flats, dan gaan die subs zonder flat mee (met een waarschuwing).
- **Waarom alle subs in één stapel.** Het verwerpen van uitschieters heeft per pixel zoveel
  mogelijk waarden nodig; 3 × 30 subs samen werkt beter dan drie stapels van 30 die je daarna
  middelt. Elke sub krijgt een gewicht naar zijn ruis, zodat een heldere nacht zwaarder telt
  dan een nacht met maanlicht.
- **Darks en bias** komen uit de nacht zelf, anders uit de bibliotheek (zelfde ISO, belichting
  en formaat).
- **Achtergrond.** De hemel is elke nacht anders. De gewone normalisatie trekt het niveau
  gelijk; met *Lokale normalisatie* aan worden ook de verschillen in gradiënt tussen de
  nachten weggewerkt vóór het verwerpen.
- **Belichtingen en filters.** Subs met (bijna) dezelfde belichting uit verschillende nachten
  vormen één groep; ver uiteenliggende belichtingen blijven aparte groepen en worden als HDR
  samengevoegd; elk filter krijgt zijn eigen master over alle nachten.

De gekalibreerde subs staan per nacht in `…\nightgazer\projecten\<doel>\gekalibreerd\<nacht>\`.
Die map mag je weggooien als de stapel klaar is; bij opnieuw stapelen wordt hij weer gemaakt.

### Veldvervorming

Uitlijnen gebeurt met een affiene transformatie (verschuiven, draaien, schaal, scheefstand).
Dat is precies genoeg zolang elke sub hetzelfde stuk hemel op bijna dezelfde plek van de sensor
heeft. Ligt het veld in een andere nacht gedraaid of flink verschoven, dan valt een ster op een
ander deel van de optiek en zorgt de veldvervorming ervoor dat de hoeken niet meer passen: de
sterren worden daar in de stapel langwerpig.

Daarom probeert Nightgazer bij elke sub ook een vervormingsmodel: een polynoom van de derde
graad bovenop de affiene transformatie, bepaald uit alle gekoppelde sterren. Het model wordt
alleen gebruikt als het de restfout aantoonbaar kleiner maakt (minstens 20% en 0,05 pixel);
anders blijft de uitlijning zuiver affien en verandert er niets. In het verslag staat dan
*Veldvervorming meegenomen bij … frames (tot … px in de hoeken)*.

Grenzen: er zijn minstens 30 gekoppelde sterren nodig; drizzle en lokale normalisatie rekenen
nog met de affiene transformatie (bij drizzle staat er een waarschuwing in het verslag).

### Mozaïek

`mozaiek` (tabblad *Mozaïek*) voegt gestapelde panelen samen. Elk paneel krijgt een plek aan de
hemel (WCS uit de header, anders plate solving) en wordt via de hemel omgerekend naar één
gezamenlijk raakvlak, zodat de kromming van de projectie over meerdere graden klopt. Daarna
worden de sterren in de overlap op elkaar gelegd (een kleine gelijkvormige correctie per
paneel), wordt de helderheid per paneel en per kanaal gelijkgetrokken (een factor en een
optelterm, uit blokmedianen in de overlap, voor alle panelen tegelijk opgelost) en loopt in de
overlap het ene paneel geleidelijk over in het andere. Zie [tabbladen.md](tabbladen.md#mozaïek)
voor de instellingen en [algoritmen.md](algoritmen.md) voor de bronnen.

### Lokale normalisatie

Voor het clippen moeten alle subs dezelfde achtergrond hebben. Standaard krijgt elke sub één
verschuiving per kleur (het verschil van de medianen). Verandert de **gradiënt** tijdens de
nacht (de maan komt op, een lantaarnpaal gaat aan, de ochtendschemering), dan klopt één getal
niet meer: in de ene hoek is de sub te licht, in de andere te donker. Het clippen gooit dan
goede pixels weg (meer ruis) en laat satellietsporen soms staan.

**Lokale normalisatie** vergelijkt elke sub per vak (standaard 128 × 128 px, instelbaar van 64
tot 512) met de referentie: sterren, satellietsporen en andere uitschieters tellen niet mee,
en per vak wordt een vlak door het verschil gelegd. Die vakwaarden worden glad gemaakt en
vloeiend (bicubisch) over het beeld verdeeld, zodat de achtergrond van elke sub overal gelijk
ligt aan die van de referentie. Nevel en sterren veranderen niet: ze zitten in beide beelden
en vallen in het verschil weg. Met *ook de schaal* wordt ook de helderheid per gebied
gelijkgetrokken, gemeten aan de flux van losse sterren (handig bij wisselende doorzicht of
dunne bewolking); zonder genoeg sterren valt het terug op alleen het niveau. Op een proefreeks
met per sub verschillende gradiënten bleef de restgradiënt na stapelen 20× kleiner dan met
één verschuiving, en het aandeel weggeclipte goede pixels daalde van 6,8 % naar 1,5 %.

Kies een kleiner vak bij een snel veranderende gradiënt, een groter vak als er een groot
nevelgebied in beeld staat. Lukt het voor een sub niet, dan krijgt die sub de gewone
normalisatie en staat dat in het verslag.

### Drizzle

Bij 731 mm en de pixels van de 6D (6,54 µm) is één pixel 1,85″. Bij een seeing van 3″ is een
ster dan maar 1,6 px breed: **onderbemonsterd**. **Drizzle** (Fruchter & Hook, 2002) legt elke
sub als kleine "druppels" (*pixfrac* × de pixel) op een fijner rooster, op de plek die het
uitlijnen gaf. Omdat elke sub door het **ditheren** iets anders valt, vullen de druppels samen
het fijne rooster. Er is geen interpolatie nodig.

- **Bayer 1×**: rechtstreeks uit het mozaïek, zonder debayeren. Elk pixel telt alleen in zijn
  eigen kleur. Geen kleurranden en geen zachtheid van het debayeren; zelfde formaat.
- **2×** (of **2× Bayer**): een rooster van tweemaal zoveel pixels per as. Details kleiner dan
  een pixel, zoals een nauwe dubbelster, worden zichtbaar. Het bestand wordt 4× zo groot.

Drizzle maakt een ster niet "dunner" dan de echte PSF: de waarde van een pixel is al over de
hele pixel opgeteld en de druppel en het nieuwe pixel tellen ook mee. Wat 2× wel doet, is de
vorm beter bemonsteren. In de proef met sterren van 1,3 px scheidde 2× drizzle alle negen
dubbelsterren op 1,7 px, de gewone stapel geen enkele; de flux bleef binnen 0,2 %.

Drizzle vraagt **dithering** (in PHD2/NINA elke 1 à 3 subs, een paar pixels) en **tientallen
subs** (minstens 20, liefst 40 of meer voor 2×). Nightgazer meet de dithering bij het stapelen
en geeft advies. Uitschieters worden eerst met een gewone stapel gezocht (die wordt terug op
elke sub gelegd en vergeleken), dus satellietsporen verdwijnen ook. Een **dekkingskaart**
(`_dekking.fits`) laat zien hoeveel subs elk pixel echt kreeg; pixels zonder enige druppel
(**gaten**) worden uit de gewone stapel gevuld en gemeld. Kleinere *pixfrac* is scherper maar
ruiziger en geeft eerder gaten. De gewone stapel wordt altijd ook bewaard. 2× van een 20 MP-
beeld vraagt ongeveer 2,5 GB geheugen; 3× past niet onder 4 GB en wordt dan geweigerd.

**Hoe lang duurt het?** Gemeten op een laptop-achtige machine met 4 kernen, een synthetische
nacht van 20 lights van 5472 × 3648 (6D-formaat) met 8 darks en 8 flats:

| Wat | Tijd | Geheugen (piek) |
|---|---|---|
| Hele sessie, standaard (masters, kalibreren, cosmetisch, debayeren, stapelen) | 66 s | 0,9 GB |
| Alleen stapelen van de 20 gekalibreerde subs | 47 s | 0,7 GB |
| … met lokale normalisatie | 75 s | 0,7 GB |
| … met drizzle 2× (uit de gedebayerde subs) | 92 s | 2,5 GB |
| Hele sessie met Bayer-drizzle 1× | 83 s | 1,0 GB |
| Hele sessie met drizzle 2× Bayer | 90 s | 2,5 GB |
| Cosmetische correctie van één sub (lezen, kaart, vervangen, schrijven) | 1 à 2 s | 0,3 GB |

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
- **Draaien en spiegelen**: zet het beeld rechtop (noorden boven) of gelijk aan een eerdere
  opname. Kwartslagen en spiegelen kosten geen scherpte, omdat er niets herberekend wordt.
- **Retoucheren**: werk een laatste vlek weg (rest van een satellietspoor, hete pixel,
  stofkring die de flat niet wegkreeg). Doe dit zo laat mogelijk en zo weinig mogelijk: wat
  je hier invult is geen gemeten hemel meer.

### Bewaren: FITS, XISF, PNG en JPG

Het eindbeeld gaat naar `.bewerkt.fits` (32 bit, om later verder te bewerken), `.bewerkt.png`
(16 bit) en `.bewerkt.jpg`; op verzoek ook `.bewerkt.xisf` voor wie in PixInsight verder wil.
PNG en JPG krijgen het **sRGB-profiel** mee. De stretch van Nightgazer levert al waarden die
bedoeld zijn om zo op een scherm te staan; het profiel zegt dat er ook bij, zodat een browser,
telefoon of afdrukdienst niet hoeft te raden. Een FITS of XISF heeft geen profiel nodig: dat
zijn meetgegevens.

## PixelMath: zelf rekenen met beelden

Voor alles waar geen kant-en-klare stap voor is: twee beelden mengen, een kanaal vervangen,
een eigen masker als beeld maken, een vignet of een proefbewerking. Zie *PixelMath* in
[tabbladen.md](tabbladen.md) voor de schrijfwijze. Een paar gangbare recepten:

| Doel | Formule |
|---|---|
| Hα in het rode kanaal mengen | rood: `max(R, ha)` of `R + 0.4 * (ha - med(ha))`; groen `G`; blauw `B` |
| Achtergrond op nul | `T - med(T)` |
| Twee stapels middelen | `(T + b) / 2` |
| Heldere kern begrenzen | `iif(T > 0.8, 0.8, T)` |
| Synthetisch groen bij HOO | groen: `0.5 * R + 0.5 * B` |
| Negatief | `~T` |

De andere beelden moeten even groot en uitgelijnd zijn; gebruik daarvoor de uitgelijnde
masters uit *Stapelen* of *Combineren*. Statistiek als `med(T)` wordt op het hele kanaal
gemeten. Een preview op volle resolutie slaat PixelMath over (de stap heeft het hele beeld
nodig); je ziet hem op het werkbeeld.

## Hα en RGB combineren

Heb je een opname door een Hα- of dualbandfilter, dan voegt `ha` die toe aan je RGB-beeld.
Eerst maakt Nightgazer uit rood en Hα een synthetisch breedband-rood, zodat sterren hun kleur
houden. Daarna komt de helderheid uit het met Hα versterkte beeld en de kleur uit de
HaRGB-combinatie. `--k` bepaalt hoe sterk het Hα meedoet. Bij een 6D met dualbandfilter is het
rode kanaal van die opname je Hα.

## Mono, smalband en dualband

Tot 0.20 ging Nightgazer uit van één kleurcamera zonder filterwissel. Vanaf 0.21 kan een nacht
ook bestaan uit lights door verschillende filters (een monocamera met filterwiel), en kun je
een dualbandopname van een kleurcamera (zoals de 6D) splitsen in Hα en OIII.

### Filters herkennen

Het filter komt uit de FITS-sleutel `FILTER` (NINA schrijft die). Gangbare schrijfwijzen worden
gelijkgetrokken: `Lum`, `Luminance`, `Clear` → **L**; `Red`/`Rood` → **R**; `Green` → **G**;
`Blue` → **B**; `H-alpha`, `Ha 7nm`, `Hα` → **Hα**; `O3`, `OIII 6.5nm` → **OIII**; `S2`,
`SII` → **SII**. Een bandbreedte in nm wordt genegeerd. Een lege sleutel of `None`/`geen` geldt
als *geen filter*. Een onbekende naam blijft zoals hij is en krijgt een eigen master (bv.
`L-eXtreme`).

### Een mononacht stapelen

1. Zet alle lights, flats, darks en bias van de nacht in één map, zoals altijd.
2. *Stapelen* (of `sessie`) laat per filter zien hoeveel lights er zijn, de belichting en of er
   flats zijn. **Flats horen bij een filter**: een flat wordt alleen gebruikt voor lights met
   hetzelfde filter (stof en vignettering verschillen per filter). Is er voor een filter geen
   flat, dan stapelt Nightgazer dat filter zonder flat en zegt hij dat erbij (*[OIII] Geen
   flats…*). Flats van een filter zonder lights worden overgeslagen. **Darks en bias gelden
   voor alle filters** (ze hangen niet van het filter af) en worden één keer gemaakt.
3. Elk filter krijgt een eigen master met alle stapelopties (cosmetisch, lokale normalisatie,
   drizzle, HDR met andere belichtingen van hetzelfde filter). Een monoframe wordt niet
   gedebayerd.
4. Daarna legt Nightgazer alle masters op **één referentie**: L als die er is, anders Hα, anders
   het filter met de beste sterren (aantal / FWHM²). Uitlijnen gaat op de sterren, met
   subpixelnauwkeurigheid (bicubisch), ook bij een kleine draaiing tussen de filters. Alles
   wordt bijgesneden tot het deel dat in elk filter aanwezig is.
5. Als er R, G en B zijn, maakt hij meteen een eerste RGB-beeld; anders, bij Hα en OIII, een
   SHO- of HOO-beeld met signaalbalans. Dat is het resultaat van de stapel (en wat
   *Automatisch* afwerkt). Het echte combineren doe je daarna in **Combineren**.

**Bestandsnamen** (in `<nacht>/nightgazer/`):

| Bestand | Wat |
|---|---|
| `<object>_<filter>_stapel.fits` | master van één filter, op zijn eigen referentieframe (met HDR: `<object>_<filter>_hdr.fits`, met drizzle het drizzlebeeld) |
| `<object>_<filter>_uitgelijnd.fits` | dezelfde master op de gemeenschappelijke referentie, bijgesneden (header `ALIGNREF`, `CROPX`, `CROPY`, `FILTER`) |
| `master_flat_<filter>.fits` | flat per filter |
| `gekalibreerd/<filter>/` | gekalibreerde subs per filter |
| `<object>_kleur.fits` | eerste kleurbeeld (`FILTER` = RGB, SHO of HOO) |

`<filter>` is de korte naam: `L`, `R`, `G`, `B`, `Ha`, `OIII`, `SII`. Een gewone nacht met één
filter (of zonder) werkt precies als vroeger: dezelfde namen (`<object>_stapel.fits`), geen
uitlijnstap. HDR werkt per filter: korte en lange subs van hetzelfde filter worden samengevoegd
voordat de filters op elkaar gelegd worden.

### RGB en LRGB

In **Combineren** (of met `kanalen` en `lrgb`) zet je R, G en B in hun vak.

- **Gelijktrekken**: *achtergrond gelijk* (standaard) verschuift elk kanaal zodat de
  hemelachtergrond overal even hoog is; *lineaire fit* past ook de schaal aan een
  referentiekanaal aan (Deming-regressie, die rekening houdt met ruis in beide kanalen); *uit*
  laat de kanalen zoals ze zijn. De achtergrond wordt geschat op het donkerste veel voorkomende
  niveau, niet met de gewone mediaan: een grote nevel zou de mediaan van één kanaal omhoog
  trekken en een kleurzweem geven.
- **Gewicht** per kanaal: een eerste witbalans. Voor een echte witbalans doe je daarna in
  Bewerken *Kleurkalibratie (fotometrisch)*.
- **LRGB**: helderheid uit L, kleur uit RGB, in CIE L\*a\*b\*. *Aandeel L* mengt L met de
  helderheid van RGB (1 = alleen L). *Kleurruis* vervaagt alleen de kleur (a\*, b\*), niet de
  helderheid; dat mag ruim, want het oog ziet detail vooral in helderheid. *Kleur volgt de
  helderheid* houdt de verzadiging gelijk waar L helderder of donkerder is dan RGB.
  *Verzadiging* schaalt a\* en b\*. LRGB werkt op gestretchte beelden: geef je lineaire
  bronnen, dan stretcht Nightgazer ze eerst automatisch (L apart, RGB gekoppeld) en zegt dat.
  Het resultaat is niet meer lineair.

### Smalband: paletten

Zet Hα, OIII en (eventueel) SII in hun vak. Een **palet** bepaalt welke bron welke kleur wordt:

| Palet | R | G | B |
|---|---|---|---|
| SHO (Hubble) | SII | Hα | OIII |
| HOO | Hα | OIII | OIII |
| HSO | Hα | SII | OIII |
| OSH | OIII | SII | Hα |
| Eigen formule | per uitgang een gewogen som van Hα, OIII en SII (−1..3) | | |

- **Balans** (standaard *signaal gelijk*): OIII en SII zijn vaak tien keer zwakker dan Hα en
  zouden in de mix verdwijnen. Nightgazer meet per bron het nevelsignaal (95e percentiel van
  de pixels boven 3σ, met de sterren gemaskeerd) en schaalt elke bron zodat dat signaal even
  hoog wordt. Blijft lineair. *Elke bron apart strekken* rekt elke bron eerst zelf op en mengt
  dan; krachtiger, maar niet meer lineair. *Uit*: de bronnen zoals ze zijn.
- **Gewicht** per bron, ná de balans.
- **Groen minder**, **Groen → goud**, **Magenta minder**: SHO wordt vaak erg groen (Hα in het
  groene kanaal), en sterren en OIII-randen magenta. Deze schuiven werken alleen op die
  kleurtonen (in CIE LCh: rond 136° voor groen en 328° voor magenta), zodat de rest van het
  beeld blijft zoals het is. *Groen → goud* draait groen naar geel-oranje, de bekende
  "Hubble-look".
- **Natuurlijke sterkleuren**: in smalband krijgen sterren een onnatuurlijke kleur (magenta in
  SHO). Met dit vinkje haalt Nightgazer de sterren uit elke smalbandbron (zoals *Sterren weg*),
  maakt het palet van de sterloze bronnen en zet de sterren terug: met hun kleur uit R, G en B
  als je die vakken invult, anders wit. *Sterren* regelt hoe helder ze terugkomen.

Grenzen: sterren die in RGB verzadigd zijn krijgen geen goede kleur (wit kern). Zwakke sterren
die de sterzoeker niet vindt houden hun paletkleur. Sterren op een heldere nevel worden soms
niet helemaal gescheiden. De RGB-bronnen moeten op dezelfde referentie liggen als de
smalbandbronnen (bij een stapel van één mononacht vanzelf).

Er is geen *Foraxx*-palet: we konden de gepubliceerde formule niet met zekerheid vaststellen,
en een gok zou een palet met een bekende naam maar een andere uitkomst geven. Met *Eigen
formule* kun je zelf een dynamische menging benaderen.

### Dualband met de 6D, stap voor stap

Een dualbandfilter (bijvoorbeeld een Hα/OIII-filter van 7 nm) op een kleurcamera laat alleen
Hα (656 nm) en OIII (501 nm) door. Hα valt vooral op de rode pixels, OIII op de groene en
blauwe. Maar de kleurfilters op de sensor overlappen: een beetje Hα komt ook in groen en
blauw, en een beetje OIII in rood. Daardoor is "rood = Hα" niet helemaal waar.

1. Stapel de nacht zoals altijd (*Stapelen* of `sessie`). Gebruik flats die met hetzelfde
   dualbandfilter zijn gemaakt.
2. Ga naar **Combineren**, kies *Dualband (één kleurenopname)* en kies de stapel
   (`<object>_stapel.fits`).
3. Met **Overspraak corrigeren** (standaard aan) lost Nightgazer per pixel op hoeveel Hα en
   OIII er is, uit alle drie de kanalen tegelijk, gewogen naar de ruis van elk kanaal. Daarvoor
   gebruikt hij een **responsmatrix**: hoe sterk elk kleurkanaal op Hα en op OIII reageert. De
   standaard (R: 1,00 Hα + 0,06 OIII; G: 0,08 Hα + 0,70 OIII; B: 0,03 Hα + 0,55 OIII) is **een
   ruwe benadering voor een gewone kleurensensor, geen gemeten waarde voor de 6D**. Onder
   *Respons van de sensor* zet je hem bij: zoek een gebied met (bijna) alleen Hα en verlaag
   *Hα in G* en *Hα in B* tot dat gebied in OIII leeg is; omgekeerd voor OIII in R.
4. Zonder correctie geldt de eenvoudige regel Hα = R, OIII = (G + B) / 2.
5. Kies het palet: **HOO** (standaard) of een eigen formule met Hα en OIII. Balans, gewichten
   en *Sterren wit* werken zoals hierboven. In *Bewerken* bestaat dezelfde stap als
   *Dualband (Hα/OIII)*, met als uitvoer ook alleen Hα of alleen OIII (mono), zodat je die
   als bron in een ander palet kunt gebruiken.
6. **Openen in Bewerken** maakt het op volle resolutie en gaat verder in *Bewerken*.

Waarom standaard op de gedebayerde stapel en niet uit het mozaïek? Debayeren mengt naburige
pixels en dus een beetje Hα en OIII; uit het mozaïek (*Resultaat uit het mozaïek*, `--cfa`)
is dat er niet, maar je verliest de helft van de resolutie, en de normale stapel van
Nightgazer is al gedebayerd (uitlijnen en stapelen gebeuren op RGB). Het mozaïekpad werkt dus
alleen op een beeld dat nog een Bayer-mozaïek is (`BAYERPAT` in de header). De overspraak
door de kleurfilters zelf blijft in beide gevallen; die haalt de responsmatrix weg.

### Eerlijke grenzen

- De responsmatrix voor dualband is een benadering. Een verkeerde matrix laat een beetje Hα in
  OIII lekken (of andersom); dat zie je als een vage kopie van de Hα-structuur in het
  OIII-beeld.
- Signaalbalans maakt zwakke bronnen zichtbaar, maar ook hun ruis. Een OIII-master met weinig
  signaal wordt in het palet korrelig; meer belichting helpt, ruisreductie in Bewerken ook.
- Uitlijnen tussen filters vraagt genoeg gemeenschappelijke sterren (minstens 8 en een kwart
  van de sterren). Lukt het niet, dan staan de masters per filter er wel, en zegt het verslag
  welk filter niet lukte.
- Kleurstapels met verschillende `FILTER`-namen (bv. een 6D-nacht met en zonder dualbandfilter)
  worden nu als twee filters behandeld, elk met een eigen master. Wil je er maar één, kies dan
  het filter in *Combineren* of met `sessie --filter`.
- Mono en kleur door elkaar (bv. een monocamera naast de 6D in dezelfde map) wordt niet
  samengevoegd: Nightgazer stapelt de lights van het meest voorkomende formaat.

## Een werkstroom hergebruiken

In **Bewerken** bewaar je de stappen als werkstroom. Bij *Opslaan op volle resolutie* komt er
een `.werkstroom.json` naast het beeld. Dezelfde stappen pas je met
`nightgazer-cli werkstroom IN UIT JSON` toe op een volgend beeld, bijvoorbeeld automatisch
aan het einde van de pipeline.
