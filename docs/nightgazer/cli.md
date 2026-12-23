# Opdrachtregel: nightgazer-cli

Naast het venster (`Nightgazer.exe`) installeert Nightgazer `nightgazer-cli.exe`. Daarmee draai
je dezelfde berekeningen en beeldstappen zonder venster: handig voor grote batches, scripts,
de automatische pipeline of een taak die 's nachts na de sequence start.

Het bestand heet `nightgazer-cli` (Windows: `nightgazer-cli.exe`). Tot en met 0.34 heette het `nachtwacht-cli`; die naam werkt nog als doorstarter.

```
nightgazer-cli --help
```

Na installatie met de wizard staat het in `%LOCALAPPDATA%\Programs\Nightgazer`. Start het vanuit
PowerShell met het volle pad, of zet die map in je `PATH`:

```powershell
& "$env:LOCALAPPDATA\Programs\Nightgazer\nightgazer-cli.exe" vannacht
```

Alle beeldcommando's lezen FITS met BITPIX 8, 16, 32, -32 en -64 (mono of RGB) en schrijven 32-bit float.
Waar een lijst frames gevraagd wordt, mag je ook een map opgeven.

## Een complete avond, van subs tot eindbeeld

Het kortst: laat Nightgazer de map zelf uitzoeken (FITS of CR2; zie *Stapelen* in
[tabbladen.md](tabbladen.md)).

```powershell
nightgazer-cli sessie D:\Astro\2026-12-17 --alleen-plan   # eerst kijken wat hij gaat doen
nightgazer-cli sessie D:\Astro\2026-12-17                 # -> D:\Astro\2026-12-17\nightgazer\M42_stapel.fits
nightgazer-cli bibliotheek importeer D:\Astro\oude-darks   # losse darks/bias als masters bewaren
```

Cosmetische correctie (hete pixels uit de dark) staat standaard aan als er darks zijn. Lokale
normalisatie en drizzle zet je er zelf bij (zie [beeldverwerking.md](beeldverwerking.md)):

```powershell
nightgazer-cli sessie D:\Astro\2026-12-17 --lokaal 128                 # wisselende gradiënt (maan, lantaarnpaal)
nightgazer-cli sessie D:\Astro\2026-12-17 --drizzle bayer              # kleur uit het mozaïek, zonder debayeren
nightgazer-cli sessie D:\Astro\2026-12-17 --drizzle 2 --pixfrac 0.7    # 2× bij onderbemonsterde sterren (dithering!)
nightgazer-cli sessie D:\Astro\2026-12-17 --auto-heet 6 --auto-koud 6  # ook per sub hete/koude pixels zoeken
nightgazer-cli cosmetisch gekal-cfa ruw\lights --dark masters\dark.fits # losse frames (mozaïek, vóór het debayeren)
```

Een doel over meerdere nachten (zie *Projecten* in [tabbladen.md](tabbladen.md)); de map is
die met een map per nacht, standaard de map van *Automatisch*:

```powershell
nightgazer-cli project                              # per doel: nachten, lights, uren, doel
nightgazer-cli project toon M42                     # de nachten van M42 met flats, darks en bias
nightgazer-cli project doel M42 10                  # doel: 10 uur belichting (0 = geen doel)
nightgazer-cli project nacht M42 2026-01-12 uit     # een nacht niet mee laten doen
nightgazer-cli project stapel M42                   # alle nachten samen -> ...\nightgazer\projecten\M42\M42_stapel.fits
nightgazer-cli project stapel M42 --lokaal 128 --afwerken --map D:\Astro\opnames
```

Subs keuren vóór het stapelen (zie *Subs keuren* in [tabbladen.md](tabbladen.md)):

```powershell
nightgazer-cli keur D:\Astro\2026-12-17\lights                 # tabel met sterren, FWHM, eccentriciteit, hemel, ruis en oordeel
nightgazer-cli keur D:\Astro\2026-12-17\lights --keur streng   # strengere regels
nightgazer-cli keur lights --max-fwhm 1.4 --max-ecc 0.55 --opzij  # eigen grenzen; afgekeurde subs naar lights\afgekeurd
nightgazer-cli keur lights --veld                                 # scherpte over het veld: tilt en veldkromming
nightgazer-cli sessie D:\Astro\2026-12-17 --keur streng --afwijzen esd   # stapelen met strenge regels en de ESD-toets
```

Beelden omzetten en doorrekenen zonder venster. FITS en XISF lees je door elkaar; de uitvoer
volgt de extensie (`.fits`, `.xisf`, `.png` of `.jpg`, de laatste twee met het sRGB-profiel).
Een bestaand bestand wordt niet overschreven.

```
nightgazer-cli omzetten stapel.xisf stapel.fits               # XISF van PixInsight naar FITS, of andersom
nightgazer-cli draai stapel.fits rechtop.fits 90              # kwartslag met de klok mee (90, 180 of 270)
nightgazer-cli draai stapel.fits gespiegeld.fits 0 --spiegel h   # alleen spiegelen: h, v of hv
nightgazer-cli pixelmath rgb.fits uit.fits "T - med(T)"       # één formule voor alle kanalen
nightgazer-cli pixelmath rgb.fits uit.xisf --r "max(R, ha)" --g G --b B ha=ha_uitgelijnd.fits
nightgazer-cli pixelmath a.fits uit.fits "(T + b) / 2" b=b.fits --bereik vrij
```

Bij `pixelmath` geef je andere beelden als `naam=BESTAND`; ze moeten even groot zijn als het
eerste. `--bereik` is `afkappen` (standaard), `herschalen` of `vrij`. De schrijfwijze van de
formule staat bij *PixelMath* in [tabbladen.md](tabbladen.md). Een PNG of JPG van een lineair
beeld is donker: bewerk het eerst (`werkstroom`).

Rond de nacht: belichtingsadvies, een snelle stapel, een proefmelding en wisselen van opstelling:

```
nightgazer-cli belichting bias1.fits bias2.fits proef.fits    # hoe lang moet een sub zijn? (ruwe opnamen, zelfde ISO)
nightgazer-cli belichting bias1.fits bias2.fits proef.fits --seconden 30   # als de belichting niet in de header staat
nightgazer-cli live snel.fits D:\Astro\2026-12-17\lights      # snelle stapel zonder kalibratie, zoals de live stapel
nightgazer-cli melding                                        # proefmelding naar je telefoon
nightgazer-cli melding "Dak is dicht"                         # eigen tekst
nightgazer-cli opstelling                                     # bewaarde opstellingen; * is de actieve
nightgazer-cli opstelling bewaar "Mak-Newt + 6D"
nightgazer-cli opstelling kies "Samyang 135 + 6D"
nightgazer-cli stapel uit.fits gekal --afwijzen lineair --laag 5 --hoog 3.5
```

`--afwijzen` kent `winsor` (standaard), `sigma`, `lineair`, `esd`, `percentiel`, `minmax` en
`geen`; `--laag` en `--hoog` zijn de grenzen (bij `esd`: het hoogste deel uitschieters en de
significantie, standaard 0.3 en 0.05; bij `minmax`: hoeveel waarden er onder en boven af gaan).

Een mozaïek van gestapelde panelen, en de namen van de objecten op een beeld (zie *Mozaïek* in
[tabbladen.md](tabbladen.md)):

```powershell
nightgazer-cli mozaiek m31.fits paneel1.fits paneel2.fits paneel3.fits paneel4.fits
nightgazer-cli mozaiek m31.fits paneel*.fits schaal=0.5 --annoteer     # half zo groot, met m31_annotatie.jpg
nightgazer-cli mozaiek m31.fits paneel*.fits overgang=5 referentie=2   # smallere overgang; paneel 2 blijft ongewijzigd
nightgazer-cli annoteer m31.fits                                       # m31_annotatie.jpg met namen en kompas
nightgazer-cli annoteer stapel.fits uit.jpg max=20 ra=00:42:44 dec=+41:16:09
```

Panelen en beelden zonder plek aan de hemel (WCS) in de header worden eerst opgelost; daarvoor
is de sterrencatalogus nodig (`nightgazer-cli catalogus download`).

`project stapel` kalibreert elke nacht met zijn eigen bias, darks en flat en stapelt daarna
alle subs in één keer; de stapelopties van `sessie` gelden ook hier. `nacht` doet dit vanzelf
voor doelen die al in eerdere nachten staan (uit te zetten met `--geen-project`).

Na het stapelen toont `sessie` per sub de verschuiving (`dx,dy`, dus of het ditheren werkte) en
de vervangen pixels, met daaronder de samenvatting van cosmetisch, lokale normalisatie,
dithering en drizzle.

### Mono, smalband en dualband

Heeft de nacht lights met verschillende `FILTER` in de header (een monocamera met filterwiel),
dan maakt `sessie` per filter een eigen master en legt hij alle masters op één referentie
(L, anders Hα). Zie [beeldverwerking.md](beeldverwerking.md#mono-smalband-en-dualband).

```powershell
nightgazer-cli sessie D:\Astro\2026-12-17 --alleen-plan                  # plan per filter
nightgazer-cli sessie D:\Astro\2026-12-17                                # alle filters
nightgazer-cli sessie D:\Astro\2026-12-17 --filter Ha,OIII,SII           # alleen deze filters
```

Uitvoer in `nightgazer\`: `<object>_<filter>_stapel.fits` (per filter, op zijn eigen
referentieframe), `<object>_<filter>_uitgelijnd.fits` (op de gemeenschappelijke referentie en
bijgesneden, klaar om te combineren) en `<object>_kleur.fits` (een eerste RGB, of SHO/HOO met
signaalbalans). Daarna combineer je zelf:

```powershell
cd D:\Astro\2026-12-17\nightgazer
nightgazer-cli kanalen rgb.fits --r NGC_6888_R_uitgelijnd.fits --g NGC_6888_G_uitgelijnd.fits --b NGC_6888_B_uitgelijnd.fits
nightgazer-cli lrgb NGC_6888_L_uitgelijnd.fits rgb.fits lrgb.fits --kleurruis 0.4
nightgazer-cli palet sho.fits sho --ha NGC_6888_Ha_uitgelijnd.fits --oiii NGC_6888_OIII_uitgelijnd.fits --sii NGC_6888_SII_uitgelijnd.fits --groen 0.5
nightgazer-cli palet eigen.fits eigen --ha HA.fits --oiii O3.fits --sii S2.fits --formule "0.3,0,0.7;0.6,0.4,0;0,1,0"
nightgazer-cli palet sho-sterren.fits sho --ha HA.fits --oiii O3.fits --sii S2.fits --sterren --r R.fits --g G.fits --b B.fits
```

Bronnen die niet op elkaar liggen (bijvoorbeeld losse stapels van verschillende nachten): voeg
`--uitlijnen` toe. Zijn ze even groot maar verschoven, dan waarschuwt het commando
(*"G ligt 5.1 px naast R"*).

Dualband met de 6D (één kleurenopname door een Hα/OIII-filter):

```powershell
nightgazer-cli sessie D:\Astro\2026-12-17                              # gewone kleurstapel
nightgazer-cli dualband nightgazer\NGC_7000_stapel.fits ngc7000         # -> ngc7000-ha.fits, -oiii.fits, -hoo.fits
nightgazer-cli dualband mozaiek.fits ngc7000 --cfa                      # een nog niet gedebayerd beeld (BAYERPAT), halve resolutie
nightgazer-cli dualband stapel.fits ngc7000 --matrix "1,0.05;0.10,0.75;0.02,0.6"   # eigen sensorrespons
```

Uitvoer van `kanalen` (zonder L) en `palet` met de standaardbalans is lineair; `lrgb`, `kanalen`
met `--l` en `palet --balans stretch` zijn gestretcht. Dat staat in de header (`NGLINEAR`), zodat
*Bewerken* het weet.

Dit kun je ook aan het eind van een NINA-sequence laten draaien (*External Script*).

Of in één keer tot en met de mail, met de instellingen van het tabblad *Automatisch* (zo draait
de taak in de Windows Taakplanner ook):

```powershell
nightgazer-cli testmail                      # controleer de mailinstellingen
nightgazer-cli nacht                         # nieuwste nacht in de map van NINA: stapelen, afwerken, mailen
nightgazer-cli nacht D:\Astro\NINA --geen-mail --werkstroom mijn-m42
nightgazer-cli nacht --opnieuw               # ook als de nacht al verwerkt is
```

Stap voor stap, met alles zelf in de hand:

```powershell
# 1. Masters (één keer per sessie of uit je bibliotheek)
nightgazer-cli master bias  masters\bias.fits  ruw\bias
nightgazer-cli master dark  masters\dark.fits  ruw\darks
nightgazer-cli master flat  masters\flat.fits  ruw\flats --bias masters\bias.fits

# 2. (6D) rij-banding vinden en wegwerken: zie "Defecte kolommen/rijen" hieronder

# 3. Kalibreren en meteen debayeren
nightgazer-cli kalibreer gekal ruw\lights --bias masters\bias.fits --dark masters\dark.fits --flat masters\flat.fits --debayer

# 4. Uitlijnen en stapelen, slechte subs eruit
nightgazer-cli stapel stapel.fits gekal --max-fwhm 1.5

# 5. Kleurkalibratie met sterkleuren (positie uit de NINA-header)
nightgazer-cli kleur stapel.fits kleur.fits

# 6. Ruis eraf, nog lineair
nightgazer-cli ruis kleur.fits ruis.fits

# 7. Stretch met behoud van heldere kernen
nightgazer-cli hdr ruis.fits eind.fits

# Of: dezelfde stappen als je in het tabblad Bewerken bewaarde
nightgazer-cli werkstroom kleur.fits eind.fits mijn-werkstroom.json
```

De geavanceerde stappen uit *Bewerken* bestaan ook los, bijvoorbeeld om de nevel zonder sterren
te bewerken:

```powershell
nightgazer-cli gradient-punten stapel.fits vlak.fits --model model.fits   # gradiënt weg (spline)
nightgazer-cli kleur vlak.fits kleur.fits                                  # kleur met APASS-sterren
nightgazer-cli deconvolutie kleur.fits scherp.fits                         # PSF gemeten aan de sterren
nightgazer-cli sterren-weg scherp.fits sterloos.fits sterren.fits         # lineair scheiden
nightgazer-cli ruis-nlm sterloos.fits sterloos-nlm.fits                    # ruis op de nevel alleen
nightgazer-cli sterren-terug sterloos-nlm.fits sterren.fits terug.fits     # lineair: optellen
```

Met een eigen AI-model (een ONNX-bestand dat je zelf hebt; Nightgazer levert er geen mee):

```bash
nightgazer-cli ai-model info model.onnx                                    # wat verwacht het model
nightgazer-cli ai-model stapel.fits schoon.fits --model ruis.onnx          # uitkomst vervangt het beeld
nightgazer-cli ai-model stapel.fits sterloos.fits --model sterren.onnx --sterren sterren.fits
```

Opties: `--tegel 256`, `--overlap 32`, `--bereik 0..1` of `-1..1`, `--hoeveelheid 1`,
`--niet-rekken` (een lineair beeld niet tijdelijk stretchen) en `--gestretcht`.

Wil je tussen *sterren-weg* en *sterren-terug* stretchen, doe dat dan in één werkstroom
(`werkstroom`), zodat de sterrenlaag precies dezelfde stretch krijgt. Met losse commando's
moet je beide bestanden zelf op dezelfde manier stretchen en `--gestretcht` meegeven.

Wat elke stap doet en waarom: [beeldverwerking.md](beeldverwerking.md).

## Apparatuur bedienen

Dezelfde apparaten als in het tabblad *Apparatuur* (de driverkeuze uit de app, of met `--sim`
de ingebouwde simulator). Elk commando verbindt alleen wat het nodig heeft, wacht tot het
klaar is en verbreekt dan weer. Breek je `richt` af met Ctrl+C, dan richt de montering gewoon
door naar het doel; stilzetten doe je in de app (*Alles stoppen*) of met de handcontroller.
Met `--sim` begint elk commando met een verse simulator (geparkeerd; `richt --sim` ontparkeert
zelf), dus de stand van focuser of montering blijft niet bewaard tussen twee commando's.

```powershell
nightgazer-cli apparaten                    # wat is er, wat kan het, waar staat het
nightgazer-cli apparaten zoek               # Alpaca-servers op het netwerk
nightgazer-cli apparaten poorten            # seriële poorten (voor een iOptron-montering)
nightgazer-cli apparaten ascom              # geïnstalleerde ASCOM-drivers per soort (Windows)
nightgazer-cli apparaten indi pi.local      # de apparaten van een INDI-server (poort 7624)
nightgazer-cli apparaten camera's           # aangesloten Canon-camera's (USB)
nightgazer-cli unpark
nightgazer-cli richt M42                    # of: richt 05:35:17 -05:23:28 (J2000)
nightgazer-cli focus +100                   # of een vaste stand: focus 25000
nightgazer-cli filter Ha                    # of een nummer vanaf 1
nightgazer-cli belicht 30 iso=800           # bewaard in de opnamemap uit de app
nightgazer-cli belicht 30 iso=800 dark uit=D:\darks
nightgazer-cli belicht 120 iso=1600 bewaar=beide   # Canon: CR2 én FITS
nightgazer-cli parkeer
nightgazer-cli richt M42 --sim              # alles ook met de simulator
```

`apparaten` toont per apparaat de driver, naam en mogelijkheden en de status; bij een
iOptron-montering ook de poort en baudrate, de firmwaredatums (hoofdbord, handcontroller,
motoren) en een waarschuwing bij te oude firmware, en de pierzijde met *(geschat)*. De driver en
poort kies je in de app; `apparaten poorten` helpt de goede COM-poort te vinden en
`apparaten ascom` laat zien welke ASCOM-drivers het ASCOM Platform kent (buiten Windows zegt hij
dat ASCOM daar niet bestaat). `apparaten camera's` (ook `cameras`; in PowerShell en bash met
aanhalingstekens: `"camera's"`) toont de aangesloten Canon-camera's met hun id, naam en
USB-nummers, of wat je kunt nakijken als er geen gevonden wordt. Het id gaat in `settings.json`
als `"camera": {"driver": "canon", "id": "…"}`; zonder id neemt Nightgazer de eerste Canon. Bij
een Canon toont `apparaten` ook de batterijstand.

`richt` weigert een doel onder de minimale hoogte of de balkonhorizon (zoals ingesteld in
*Apparatuur* → *Veiligheid*). `belicht` bewaart een 16-bit FITS met volledige header (nooit over
een bestaand bestand heen; `uit=` mag een bestand of een map zijn) en toont min/mediaan/max,
verzadiging, het aantal sterren en FWHM/HFR. Bij een Canon bewaart `belicht` het originele CR2
(dezelfde naam, `.cr2`); `bewaar=fits` geeft alleen de FITS en `bewaar=beide` allebei. Zonder
`bewaar=` geldt de keuze uit de app (*Opnames bewaren als*), anders CR2. Met `uit=BESTAND` krijgt
het CR2 de naam van dat bestand met `.cr2` erachter (`uit=m42.fits bewaar=beide` geeft `m42.cr2`
en `m42.fits`). `iso=` kiest de ISO, net als bij de simulator.

## Geleiden met PHD2

PHD2 blijft het geleiden doen; `guiding` praat met de server van PHD2 (Tools › *Enable Server*,
standaard aan) op poort 4400, of 4400 + N − 1 voor instantie N. Adres, instantie, settle- en
ditherwaarden komen uit de app (*Apparatuur* → *Geleiden* → *Instellingen*); `--host`, `--poort`
en `--instantie` gaan daar voor dit ene commando overheen. Elk commando verbindt, doet zijn werk,
wacht waar nodig tot PHD2 *tot rust* is gekomen (de settle uit de instellingen) en verbreekt dan
weer. PHD2 zelf blijft gewoon draaien en geleiden.

```powershell
nightgazer-cli guiding                      # toestand, profiel, pixelschaal, kalibratie, ster, RMS
nightgazer-cli guiding profielen            # profielen in PHD2, * = het gekozen profiel
nightgazer-cli guiding start                # lus, ster kiezen, zo nodig kalibreren, geleiden
nightgazer-cli guiding dither               # ditheren met de waarde uit de app (5 px)
nightgazer-cli guiding dither 3             # of met 3 pixels (van de geleidecamera)
nightgazer-cli guiding pauze                # pauzeren, bijvoorbeeld rond een meridiaanwissel
nightgazer-cli guiding hervat
nightgazer-cli guiding stop                 # geleiden en de opnames van PHD2 stoppen
nightgazer-cli guiding --instantie 2        # een tweede PHD2 (phd2 -i 2, poort 4401)
```

Zonder opdracht (of met `status`) wacht `guiding` even op een paar geleidestappen en toont dan
ook de RMS per as in boogseconden en pixels. Lukt `start` niet (geen ster, kalibratie mislukt,
niet tot rust binnen de tijd), dan zegt hij waarom en is de exit-code 1. Luistert PHD2 niet, dan
noemt de fout het adres en wat je kunt nakijken; zie ook [problemen](problemen.md#geleiden-met-phd2).

## Plate solving

Nightgazer heeft een eigen plate solver: hij zoekt uit welk stuk hemel er op een opname staat,
zonder ASTAP of astrometry.net. Daarvoor is eenmalig de sterrencatalogus nodig (≈ 26 MB, 2,6
miljoen sterren tot magnitude ≈ 12, uit Hipparcos en Tycho-2; bron en licentie in
`rust/crates/nachtwacht-core/data/LEESMIJ.md`). Hij komt in de gegevensmap van Nightgazer
(`…\catalogus\nightgazer-sterren-1.ngsc`); met de omgevingsvariabele `NACHTWACHT_STERRENCATALOGUS`
wijs je een ander bestand aan.

```powershell
nightgazer-cli catalogus                    # waar hij staat, of hij compleet is
nightgazer-cli catalogus download           # downloaden; een onderbroken download gaat verder
nightgazer-cli catalogus controleer         # het controlegetal (SHA-256) nagaan

nightgazer-cli oplossen m42.fits            # positie en schaal uit de header (RA/DEC, FOCALLEN, XPIXSZ)
nightgazer-cli oplossen m42.fits ra=05:35:17 dec=-05:23:28 straal=5 schaal=1.85
nightgazer-cli oplossen IMG_0001.CR2 uit=IMG_0001-wcs.fits   # kopie als FITS met de WCS erin
nightgazer-cli oplossen onbekend.fits blind # geen positie: de hele hemel afzoeken
```

Zonder `schaal=` neemt hij de schaal uit de header of uit de optiek in de app; klopt die niet,
dan probeert hij een ruime reeks schalen (trager). Lukt het binnen de geschatte positie niet,
dan zoekt hij de hele hemel af (uit te zetten met `geen-blind`); `tijd=` begrenst het geheel.
De uitvoer noemt het midden (J2000), de schaal, het beeldveld, de rotatie (oosten van noord),
of het beeld gespiegeld is, het aantal gekoppelde sterren en de restfout, en hoe ver het echte
midden van de opgegeven positie lag. `uit=` schrijft een kopie met een TAN-WCS in de header; het
origineel blijft onaangeroerd. `sim` lost op tegen de hemel van de simulator, voor beelden van de
gesimuleerde camera. Hoe het werkt staat in [algoritmen](algoritmen.md#plate-solving).

### Centreren

`centreer` doet wat *Richten en centreren…* in de app doet: richten, een opname maken, die
oplossen en bijsturen tot het doel binnen de tolerantie in het midden staat. Montering en camera
komen uit de app (of de simulator met `--sim`); de instellingen uit *Apparatuur › Plate solving ›
Instellingen voor oplossen en centreren*, met de opties hieronder als uitzondering voor dit ene
commando.

```powershell
nightgazer-cli centreer M42                         # doel uit de catalogus of je eigen doelen
nightgazer-cli centreer ra=05:35:17 dec=-05:23:28   # of een positie (J2000)
nightgazer-cli centreer M31 tolerantie=20 pogingen=6 belichting=8 bin=2
nightgazer-cli centreer M42 methode=verschuiven     # zonder sync: verschoven richten
nightgazer-cli centreer M42 wachttijd=5             # 5 s wachten na elke beweging
nightgazer-cli centreer M42 --sim                   # alles met de simulator
```

Elke stap komt op een eigen regel, met het nummer van de poging ervoor:

```
Centreren op M42: RA 05u35m17s Dec -05°23′28″ (J2000), tolerantie 30″, hoogstens 5 opnames van 5 s, sync en opnieuw richten
  [1] richten naar RA 05u35m17s, Dec -05°23′28″ (J2000).
  [1] 2 s wachten tot de montering stil staat.
  [1] opname 1 van 5: 5 s belichten.
  [1] opgelost in 0.1 s: 26.3′ van het doel (+25.1′ oost, -7.9′ noord), draaiing 179.9°.
  [1] sync op de opgeloste positie (26.3′ van de montering).
  [2] opnieuw richten naar RA 05u35m17s, Dec -05°23′28″.
  [2] 2 s wachten tot de montering stil staat.
  [2] opname 2 van 5: 5 s belichten.
  [2] opgelost in 0.1 s: 0.1″ van het doel (+0.1″ oost, +0.0″ noord), draaiing 179.8°.
  [2] Gecentreerd na 2 opname(s): 0.1″ van het doel.
```

`methode=sync` (standaard) vertelt de montering na elke opname waar hij werkelijk staat en richt
opnieuw; `methode=verschuiven` laat het model van de montering met rust en richt naar het doel
plus de gemeten afwijking. Kan de montering niet synchroniseren, dan kiest hij vanzelf
verschuiven. Ligt de opgeloste positie verder dan de *sync-grens* (standaard 5°) van waar de
montering denkt te staan, dan stopt hij: dat wijst op een verkeerde tijd, datum of plaats in de
montering, of een verkeerde oplossing. Geleidt PHD2, dan stopt `centreer` het geleiden eerst
(start het daarna zelf opnieuw). Lukt het niet binnen de pogingen, of lost een opname niet op,
dan is de exit-code 1 en zegt de laatste regel waarom; zie ook
[problemen](problemen.md#plate-solving-en-centreren).

## Scherpstellen

`scherpte` meet hoe scherp een opname is, zoals de kaart *Scherpstellen* in de app: HFR en
FWHM (mediaan over de sterren in het middelste deel, standaard 60 %), hoeveel sterren er
gevonden en gebruikt zijn, of het donuts zijn, en het contrast. Een FITS of een Canon-CR2; een
Bayer-beeld wordt op volle resolutie gemeten. Met `bahtinov` meet hij ook het Bahtinov-masker op de helderste ster (of `--ster X,Y`):
de fout van de middelste streep in pixels en, met de optiek uit de app, in micrometer, met de
kwaliteit van de meting en een advies (*draai naar binnen* of *naar buiten*) als de richting in
de app geijkt is.

```powershell
nightgazer-cli scherpte D:\opnames\M42_001.fits
nightgazer-cli scherpte test.cr2 --deel 100
nightgazer-cli scherpte bahtinov.fits bahtinov --ster 2730,1810
```

```text
s.fits: 5472 × 3648 (Bayer, volle resolutie), 60 % van het midden
Sterren: 6 gevonden, 5 gebruikt (1 weggegooid als uitschieter, 0 verzadigd)
HFR 4.87 px (9.0") ± 0.16 · FWHM 9.63 px (17.8")
Contrast 0.0 · achtergrond 2054 ADU, ruis 9.5 · hoogste pixel 2342
```

`autofocus` doet een autofocusrun met de focuser en de camera uit de app (of `--sim`), met de
instellingen van *Apparatuur › Autofocus* (`apparatuur.scherpstellen`). Elk gemeten punt komt
op een eigen regel; een *los punt* (de eerste opname, het grove zoeken en de controle) telt
niet mee in de passing. Mislukt de run, dan gaat de focuser terug naar de beginstand en is de
exit-code 1. Een echte run komt in de scherpstelgeschiedenis (`scherpstellen-historie.json`),
een run met `--sim` niet.

```text
— begint
  stand  24850  HFR  1.82  sterren  30  (los punt)
— V-curve meten
  stand  24346  HFR  4.77  sterren   5  donut
  …
  stand  25102  HFR  0.71  sterren  29
  stand  25228  HFR  1.09  sterren  29
  stand  25354  HFR  2.03  sterren  29
— passen
  passing hyperbool: beste stand 25078, HFR 0.67, R² 0.996
— naar de beste stand
— controleren
  stand  25078  HFR  0.68  sterren  27  (los punt)
— klaar
Autofocus: stand 25078 (was 24850), HFR 1.82 → 0.68, R² 1.00
  hyperbool: beste 25078, R² 0.996  ← gekozen
  parabool: beste 25072, R² 0.992
  trendlijnen: beste 25103, R² 0.986
Temperatuur 10.0 °C
Stap 126 · 9 punten · speling overschieten (100 stappen)
```

De simulator staat op stand 24850; zijn beste stand is 25080. Hoe het meten en passen werkt:
[algoritmen](algoritmen.md#scherpstellen).

## Een hele nacht met de sequencer

`sequentie` draait een *nachtplan*: een lijst doelen met hun opnames en voorwaarden, van de
schemering tot de dageraad, zonder dat je erbij hoeft te blijven. Richten, centreren, geleiden
met PHD2, ditheren, de meridian flip, opnieuw opnemen van slechte opnames, darks aan het eind,
parkeren en de automatische verwerking doet hij zelf. Een plan is een `.ngseq`-bestand (JSON,
Nederlandse sleutels; de indeling staat in [sequencer.md](sequencer.md)). Een plan zonder pad
staat in `<gegevensmap>/sequenties`.

```powershell
nightgazer-cli sequentie nieuw winter --doel M42 --doel "NGC 2244" --belichting 180 --aantal 40 --darks 20 --verwerken
nightgazer-cli sequentie toon                    # alle plannen
nightgazer-cli sequentie toon winter             # wat dit plan doet
nightgazer-cli sequentie controleer winter       # vensters, wat past, flip, schijf, weer, fouten
nightgazer-cli sequentie controleer winter --volgorde   # doelen op volgorde van ondergaan
nightgazer-cli sequentie proef winter            # de hele nacht versneld tegen de simulator
nightgazer-cli sequentie proef winter --flatpaneel --rotator   # met die apparaten erbij
nightgazer-cli sequentie start winter            # echt, met de apparatuur uit de app
nightgazer-cli sequentie hervat winter           # na een crash of stroomstoring verder
```

`nieuw` maakt per doel een blok lights; de naam komt uit de catalogus of uit een kadrering die
je in de app bewaard hebt (dan met camerahoek en de panelen van een mozaïek). Meer doelen
worden meteen op volgorde van ondergaan gezet. Daarna kun je het bestand met een teksteditor
verder aanpassen (voorwaarden, maan, uurhoek, foutbeleid); `controleer` zegt in gewone taal wat
er niet klopt, bijvoorbeeld:

```
Nacht van 2026-01-15: 17:59–05:38, 11.6 uur echt donker
  M31: venster 17:59–00:14, gepland 17:59–18:11, hoogst 73°, 4/4 lights (8 min)
  M42: venster 18:29–00:44, gepland 18:29–18:41, hoogst 33°, 4/4 lights (8 min), meridiaan 21:34
Schijfruimte nodig: ongeveer 0.4 GB
! M31: belichting van 120 s is langer dan 30 s: de Canon belicht dan met bulb. Zet de modusknop op B (bulb).
✗ Geen montering ingesteld, maar het plan wil richten. Kies er een bij Apparatuur.
```

Met fouten (✗) eindigt `controleer` met exit-code 1. Waarschuwingen (!) en informatie (·)
houden niets tegen.

`proef` draait het plan tegen de simulator met een versnelde klok: een hele nacht duurt een
paar seconden, met de tijdlijn zoals hij zou lopen (wachten op het doel, richten, centreren,
geleiden, dithers, flip, darks). De opnames komen in een tijdelijke map, of in `--uit MAP`.
Vragen (telescoop afdekken voor de darks) worden in de proef meteen met "gedaan" beantwoord.

`start` gebruikt montering en camera uit de app, PHD2 (als een blok wil geleiden; is PHD2 er
niet, dan gaat hij ongeleid verder) en de sterrencatalogus (als een blok wil centreren). Met
`--sim` draait hij tegen de simulator, met het checkpoint en logboek in de echte uitvoermap.
De opnames komen in `<map van Automatisch>/<datum>/<doel>/<set>/`, met
`sequentie-logboek.txt` en `sequentie-voortgang.json` in de nachtmap. Tijdens het draaien
stuur je hem met een letter en Enter: `p` pauze (na de lopende opname), `h` hervat, `s` stop
na deze opname, `n` nu stoppen (de lopende stap wordt afgebroken; daarna geleiden stoppen en
parkeren), `o` het lopende doel overslaan, `j` of `nee` als antwoord op een vraag (zoals "Dek
de telescoop af"). Zonder antwoord binnen 30 minuten (voor de darks: `max_wachten_min` in het plan) slaat hij de vraag over.

Valt de stroom of de computer uit, dan gaat `hervat` (of `start` met hetzelfde plan, dezelfde
nacht) verder waar hij was: wat al opgenomen is, wordt niet opnieuw gedaan. `--opnieuw` begint
de nacht van voren af aan (de bestanden blijven staan). Exit-code 0 als de nacht klaar is of
door jou gestopt; 1 als hij is afgebroken (bijvoorbeeld de accu leeg of de schijf vol) of
mislukte.

## Snelheid meten

`snelheid` meet hoe lang elke stap duurt op een synthetisch testbeeld (standaard 20 MP,
5472×3648, drie kanalen, zoals een Canon 6D) en een kleine nacht van synthetische frames. Je
hebt er geen eigen opnames voor nodig; hetzelfde commando geeft op elke computer dezelfde
beelden, dus de cijfers zijn te vergelijken tussen versies en laptops.

```bash
nightgazer-cli snelheid                           # alles, 20 MP (ongeveer 1 à 2 minuten)
nightgazer-cli snelheid --mp 5 --stappen stap:ruis,masker,scherm
nightgazer-cli snelheid --kernen 1 --json een-kern.json
```

Per meting komen de seconden, de megapixels per seconde en (alleen op Linux) het extra
geheugen op het hoogtepunt van die stap. Gemeten worden alle stappen van *Bewerken* met hun
standaardinstellingen (`stap:…`), de vier maskers en mengen (`masker:…`), een preview op volle
resolutie (`preview:venster`), het schermbeeld (`scherm:…`, met `-oud` de manier van vóór 0.22
ter vergelijking), FITS lezen en schrijven, een CR2 uitpakken, debayeren, kalibreren, sterren
zoeken, uitlijnen en stapelen. De kolom *controle* in de JSON is een vingerafdruk van de
uitkomst: die moet na een optimalisatie gelijk blijven, en is ook gelijk met `--kernen 1` en
`--kernen 8`.

## Flats

`flats` is de flats-assistent van *Apparatuur › Flats* op de opdrachtregel: met de camera uit
de app (of `--sim`) zoekt hij de belichting (helderste kleurkanaal op ≈ 45 %, niets afgekapt;
bij een DSLR alleen sluitertijden uit de tabel van de camera), maakt de flats met controle, en
daarna bias (standaard) of dark-flats. Een vraag (paneel aan, telescoop afdekken) beantwoord je
met Enter. De ISO is standaard die van de lights van vannacht in de nachtmap (anders 800). De
exit-code is 1 als het niet lukt (te veel of te weinig licht, gestopt).

```text
  nightgazer-cli flats                 zoekt de belichting (helderste kleurkanaal op ≈ 45 %,
                                       niets afgekapt; bij een DSLR alleen sluitertijden uit
                                       de tabel), maakt de flats en daarna bias, en controleert
                                       ze. Bewaart in <nachtmap>/<doel>/FLAT_auto_ISO…
      [--bron paneel|tshirt|hemel]     lichtbron (standaard paneel; hemel = schemerflats,
                                       de belichting wordt per opname bijgestuurd)
      [--aantal N]                     aantal flats (standaard 25)
      [--iso N]                        ISO (standaard die van de lights van vannacht, anders 800)
      [--filter NAAM] [--doel NAAM]    filter en doel (map en OBJECT; standaard 'flats')
      [--kalibratie bias|darkflats|geen]  wat erna komt (standaard bias)
      [--kalibratie-aantal N]          aantal bias of dark-flats (standaard 25)
      [--niveau PCT]                   doelniveau in procent (standaard 45)
      [--paneel PCT | --geen-paneel]   helderheid van een verbonden flatpaneel (standaard 50),
                                       of het paneel met rust laten
      [--map MAP] [--nacht JJJJ-MM-DD] waar de nachtmap staat (standaard die van Automatisch)
      [--sim]                          met de ingebouwde simulator (een lichtpaneel)
```

```powershell
nightgazer-cli flats --sim --aantal 5 --kalibratie-aantal 3 --map D:\Astro --nacht 2026-12-20 --doel M42
```

```text
Flats (lichtpaneel, 5 stuks, ISO 800) naar D:\Astro\2026-12-20\M42\FLAT_auto_ISO800
5 flats met lichtpaneel, doel 45 % van het bereik in het helderste kanaal.
Proef 1/10 s: R 40 % · G 54 % · B 32 %
Proef 1/13 s: R 31 % · G 41 % · B 25 %
Belichting gevonden: 1/13 s (R 31 % · G 41 % · B 25 %).
Flat 1/5 (1/13 s): R 31 % · G 41 % · B 25 % → flat_M42_2026-12-20_06-17-07_0.077s_ISO800.fits
…
4 stofvlek(ken) gezien: de flat haalt ze weg, zolang er tussen lights en flats niets verschuift.
3 bias bewaard in D:\Astro\2026-12-20\bias\BIAS_0s_ISO800.
Klaar: 5 flats in D:\Astro\2026-12-20\M42\FLAT_auto_ISO800.
Controle: R 31 % · G 41 % · B 25 % · hoeken 77 % van het midden · scheef 0.3 % · stof 4 · goed
Belichting: 1/13 s
```

In de simulator springt de zoektocht tussen 1/10 s (54 %, te hoog) en 1/13 s (41 %): de tabel
van de camera heeft niets ertussen, dus kiest hij de beste die in de band past. Stapelen en
`sessie` vinden flats en bias vanzelf (zelfde nachtmap als de lights). Hoe het zoeken werkt:
[algoritmen](algoritmen.md#flats).

## Alle commando's

Dit is de hulptekst van versie 0.28.0 (`nightgazer-cli --help`):

```
Nightgazer

Gebruik:
  nightgazer-cli vannacht [JJJJ-MM-DD]  duisternis en maan voor vannacht
  nightgazer-cli doelen [JJJJ-MM-DD]   beste doelen (op score) boven je balkonhorizon
  nightgazer-cli zoek NAAM             zoek in ruim 4000 objecten (M, NGC, IC, Caldwell, bijnaam)
  nightgazer-cli polaris               klokstand van Polaris in de poolzoeker
  nightgazer-cli bewerk IN.fits UIT.fits  achtergrond weg, kleur, groen weg, automatische stretch
      [--ghs D,b,SP]                   GHS in plaats van de automatische stretch
      [--graad N]                      graad van het achtergrondmodel (1..4, standaard 2)
  nightgazer-cli gradient T1.fits T2.fits UIT.fits
                                       Multiscale Gradient Correction (Vicent Peris): T2 is een
                                       groothoekopname van hetzelfde veld, lineair en al op T1
                                       uitgelijnd. Schrijft ook UIT-model.fits.
      [--k 0.2 | --k R,G,B]            schaal van T2 (zoek de beste waarde door te proberen)
      [--lagen N]                      schaal 2^N pixels (standaard 8)
  nightgazer-cli collimatie BEELD.fits  meet de schaduw in een onscherpe ster (donut)

  Defecte kolommen/rijen en banding (methode van Vicent Peris):
  nightgazer-cli lijnen referentie REF.fits SUB1.fits SUB2.fits ...
                                       gemiddelde van NIET uitgelijnde subframes
  nightgazer-cli lijnen zoek REF.fits TABEL.txt
                                       defecte lijnen zoeken; tabel zoals CosmeticCorrection
      [--deels N]                      ook deels defecte lijnen, verschuiving N pixels (50..100)
      [--drempel S] [--deels-drempel S] drempel in sigma (standaard 4 en 4)
  nightgazer-cli lijnen corrigeer IN.fits UIT.fits
      [--tabel TABEL.txt]              alleen deze lijnstukken
      [--alles]                        alle lijnen (bv. banding); met --tabel per stuk
      [--globaal S | --globaal uit]    heldere nevels weggooien boven S sigma (standaard 5)
  nightgazer-cli banding IN.fits UIT.fits  kort voor: lijnen corrigeer --rijen --alles
  Gemeenschappelijk: [--rijen] (rijen in plaats van kolommen) [--lagen N] (standaard 9)
      [--afwijzen S] (sterren per lijn boven S sigma, standaard 2)

  Kalibratie (methode van Vicent Peris, Master Calibration Frames):
  nightgazer-cli master bias|dark|flat UIT.fits FRAMES... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] voor flats: bias en geschaalde dark eraf
      [--afwijzen winsor|sigma|lineair|esd|percentiel|minmax|geen] [--laag L] [--hoog H]
                                       standaard winsor 3/3; flats < 15 stuks percentiel 0.1/0.02
  nightgazer-cli kalibreer UITMAP LIGHTS... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] [--flat MF.fits]
      [--geen-optimalisatie]           dark niet schalen (k = 1)
      [--debayer [mhc|bilineair|superpixel]] meteen naar RGB (standaard mhc)
  nightgazer-cli debayer IN.fits UIT.fits [--methode mhc|bilineair|superpixel] [--patroon RGGB]

  Een hele nacht in één keer (lights, darks, flats, bias herkennen; FITS of Canon .CR2):
  nightgazer-cli sessie MAP            masters maken of uit de bibliotheek, kalibreren,
                                       debayeren en stapelen; uitvoer in MAP/nightgazer/
      [--bibliotheek MAP]              masterbibliotheek (standaard <gegevensmap>/masters)
      [--alleen-plan]                  laten zien wat er zou gebeuren, niets doen
      [--filter L,R,G,B | Ha,OIII,...] alleen deze filters (namen zoals in de FITS-header of
                                       kort: L, R, G, B, Ha, OIII, SII; geen = zonder filter)
      Mono of smalband: lights en flats per FILTER (uit de header); per filter een master
      (MAP/nightgazer/<object>_<filter>_stapel.fits), alle masters op één referentie (L, anders
      Hα) gelegd en bijgesneden (<object>_<filter>_uitgelijnd.fits) en een eerste kleurbeeld
      (<object>_kleur.fits: RGB, anders SHO of HOO). Darks en bias gelden voor alle filters.
      Stapelopties (ook bij `nacht`, daar bovenop die uit het tabblad Stapelen):
      [--geen-cosmetisch]              geen cosmetische correctie (standaard aan met een dark)
      [--dark-sigma S | uit]           hete pixels uit de master dark boven S σ (standaard 5)
      [--flat-dood F | uit]            dode pixels: flat < F × omgeving (standaard 0.5)
      [--auto-heet S] [--auto-koud S]  ook per frame zoeken (standaard uit; bv. 6 en 6)
      [--lokaal PX | uit]              lokale normalisatie, rooster PX (64..512, bv. 128)
      [--lokaal-schaal]                ook de schaal lokaal (sterflux), niet alleen het niveau
      [--drizzle bayer|2|2-bayer|3|uit] drizzle van de hoofdgroep (vraagt dithering en
                                       tientallen subs); [--pixfrac F] (standaard 0.8; bayer 1)
      Andere belichtingen van hetzelfde object (bv. 10 s naast 120 s) worden apart gestapeld en
      samengevoegd (HDR), zodat een heldere kern niet uitbrandt.
  nightgazer-cli bibliotheek           masters in de bibliotheek tonen
  nightgazer-cli bibliotheek importeer MAP darks en bias uit MAP als masters toevoegen

  De automatische nacht (zoals in het tabblad Automatisch; ook voor Windows Taakplanner):
  nightgazer-cli nacht [MAP]           nieuwste nacht in MAP (standaard de map uit de app)
                                       per object stapelen, afwerken, JPG + TIFF, mailen
      [--werkstroom NAAM|BESTAND.json] eigen afwerking (standaard die uit de app, anders de
                                       ingebouwde standaardafwerking)
      [--geen-afwerking] [--geen-mail] [--opnieuw] (ook als de nacht al verwerkt is)
      [--geen-project]                 niet ook alle nachten van hetzelfde doel samen stapelen
  nightgazer-cli testmail              testbericht met de mailinstellingen uit de app

  Stapelen:
  nightgazer-cli stapel UIT.fits LIGHTS... (gekalibreerd en gedebayerd; bestanden of een map)
      [--referentie N]                 dit frame (vanaf 1) als referentie; anders automatisch
      [--gewicht ruis|fwhm|geen]       standaard ruis (schonere subs tellen zwaarder)
      [--max-fwhm K]                   subs met FWHM > K × mediaan overslaan (bv. 1.5)
      [--afwijzen winsor|sigma|lineair|esd|percentiel|minmax|geen] [--laag L] [--hoog H]
      [--lokaal PX] [--lokaal-schaal]  lokale normalisatie (rooster PX, 64..512)
      [--drizzle 2|3] [--pixfrac F]    ook UIT-drizzle.fits en UIT-dekking.fits (gedebayerde
                                       frames; Bayer-drizzle kan alleen via `sessie`)
  nightgazer-cli cosmetisch UITMAP FRAMES... gekalibreerde frames (mozaïek of mono, vóór het
                                       debayeren): hete, koude en dode pixels vervangen
      [--dark MD.fits] [--flat MF.fits] kaart uit de masters (--dark-sigma, --flat-dood)
      [--auto-heet S] [--auto-koud S]  per frame zoeken (zonder masters standaard 6 en 6)
      [--patroon RGGB]                 als de header geen BAYERPAT heeft

  Ruis en scherpte (multiscale median transform, lineair of gestretcht):
  nightgazer-cli ruis IN.fits UIT.fits  helderheid en kleurruis apart
      [--drempels 3,2.5,2,1.5,1]       per laag in σ (laag 1 = fijnste)
      [--kleur 5,4,3.5,3,2.5 | --kleur uit]
      [--sterkte 0.95]                 1 = ruis helemaal weg
      [--geen-bescherming]             ook sterren en nevelkern volle sterkte
  nightgazer-cli verscherp IN.fits UIT.fits [--versterking 0,0.3,0.2,0]
                                       per laag; alleen waar signaal is

  Kleur (fotometrische kleurkalibratie met APASS-sterren, lineair beeld):
  nightgazer-cli kleur IN.fits UIT.fits  beeldmidden en schaal uit de NINA-header
      [--ra GRADEN --dec GRADEN]       als de header ze niet heeft
      [--schaal BOOGSEC/PX]            standaard uit FOCALLEN/XPIXSZ, anders 1,845 (731 mm, 6D)
      [--catalogus apass.tsv]          eigen VizieR-TSV in plaats van downloaden
      [--wit zon | B-V,r-V]            witreferentie (standaard de zon, G2V)
      [--verzadiging 0.9]              sterren met hogere piek tellen niet mee

  Dynamisch bereik (lineair in, gestretcht uit):
  nightgazer-cli hdr IN.fits UIT.fits  masked stretch + kleine schalen, CLAHE, deringing
      [--iteraties 40] [--mediaan 0.25] [--herhalingen 5]
      [--clahe 1.7 | --clahe uit] [--straal 64] [--hoeveelheid 0.5]
      [--deringing 0.15]

  Hα + RGB (lineair, geregistreerd; Hα mag het rode kanaal van een dualbandopname zijn):
  nightgazer-cli ha RGB.fits HA.fits UIT.fits
      [--k 4]                          Hα-versterking (1 = zoals breedband-rood)
      [--iteraties 2]                  rondes voor het synthetische rood
      [--achtergrond 0.2]              gezamenlijke stretch
      [--lineair HARGB.fits]           ook het lineaire HaRGB opslaan

  Gradiënt met steunpunten (thin-plate spline; lineair):
  nightgazer-cli gradient-punten IN.fits UIT.fits
      [--punten x,y;x,y;...]           eigen steunpunten (0..1 van breedte en hoogte);
                                       zonder: automatisch gekozen
      [--per-rij 16] [--tolerantie 2] [--vak 0.02] [--gladheid 0.25]
      [--delen]                        delen door het model (vignettering) i.p.v. aftrekken
      [--model MODEL.fits]             het achtergrondmodel ook opslaan

  Deconvolutie (Richardson-Lucy; lineair):
  nightgazer-cli deconvolutie IN.fits UIT.fits
                                       PSF gemeten aan de sterren in het beeld
      [--fwhm PX [--beta 4]]           eigen PSF (Moffat) in plaats van meten
      [--iteraties 20] [--regularisatie 0.002] [--ruisdrempel 2]
      [--sterbescherming 1] [--hoeveelheid 1] [--per-kanaal]

  Ruis met non-local means (naast `ruis`, de MMT-ruisreductie):
  nightgazer-cli ruis-nlm IN.fits UIT.fits [--helderheid 0.8] [--kleur 2] [--patch 2]
      [--zoekstraal 8] [--hoeveelheid 1] [--sterbescherming 0.5]
      [--gestretcht]                   het beeld is al gestretcht (standaard: lineair)

  Sterren apart (klassiek, zonder neuraal netwerk):
  nightgazer-cli sterren-weg IN.fits STERLOOS.fits STERREN.fits
      [--drempel 5] [--groei 1.15] [--rand 2] [--max 80] [--geen-ruis] [--gestretcht]

  Een eigen AI-model draaien (ONNX-bestand; Nightgazer levert geen model mee):
  nightgazer-cli ai-model info MODEL.onnx         wat het model als invoer verwacht
  nightgazer-cli ai-model IN.fits UIT.fits --model MODEL.onnx
      [--sterren STERREN.fits]         het model geeft het beeld zonder sterren; bewaar de sterren
      [--tegel 256] [--overlap 32] [--bereik 0..1|-1..1] [--hoeveelheid 1]
      [--niet-rekken]                  lineair beeld niet tijdelijk stretchen voor het model
      [--gestretcht]                   het beeld is al gestretcht (standaard: lineair)
  nightgazer-cli sterren-terug STERLOOS.fits STERREN.fits UIT.fits
      [--hoeveelheid 1] [--menging automatisch|optellen|screen]
      [--gestretcht]                   beide bestanden gestretcht (automatisch = screen)

  Kanalen combineren (mono en smalband; lineaire masters, even groot of met --uitlijnen):
  nightgazer-cli kanalen UIT.fits --r R.fits --g G.fits --b B.fits [--l L.fits]
      [--gelijk uit|achtergrond|fit]   achtergronden gelijk (standaard) of lineaire fit
      [--referentie r|g|b]             kanaal waar de fit naartoe gaat (standaard g)
      [--gewichten 1,1,1]              per kanaal
      [--uitlijnen]                    eerst op elkaar leggen (L, anders Hα, anders de beste)
      Met --l: daarna LRGB (zie hieronder); de uitvoer is dan gestretcht.
  nightgazer-cli palet UIT.fits sho|hoo|hso|osh|eigen --ha HA.fits --oiii OIII.fits [--sii SII.fits]
      [--formule 'R;G;B']              eigen formule: per uitgang Hα,OIII,SII, bv.
                                       '0.2,0,0.8;0.7,0.3,0;0,1,0'
      [--balans uit|signaal|stretch]   zwakke OIII/SII op gelijke hoogte (standaard signaal)
      [--gewichten 1,1,1]              Hα, OIII, SII na de balans
      [--groen 0.5] [--goud 0.5] [--magenta 0.5] kleurtoon-selectief (0..1)
      [--sterren [--r R --g G --b B] [--sterren-hoeveelheid 1]]
                                       natuurlijke sterkleuren uit RGB, anders witte sterren
      [--uitlijnen]
  nightgazer-cli lrgb L.fits RGB.fits UIT.fits
      [--gewicht 1]                    aandeel van L in de helderheid (0..1)
      [--verzadiging 1] [--kleurruis 0.3] (0..1) [--kleur-vast] [--uitlijnen]
      [--niet-strekken]                weigeren in plaats van lineaire invoer te strekken
  nightgazer-cli dualband IN.fits UIT  Hα en OIII uit een kleurenopname met dualbandfilter;
                                       schrijft UIT-ha.fits, UIT-oiii.fits en UIT-hoo.fits
      [--matrix '1,0.06;0.08,0.70;0.03,0.55'] respons R;G;B op Hα,OIII (benadering!)
      [--geen-correctie]               eenvoudig: Hα = R, OIII = (G+B)/2
      [--geen-ruisweging]              alle kanalen even zwaar
      [--cfa [--patroon RGGB]]         uit het mozaïek (halve resolutie, geen interpolatie)
      [--palet hoo|eigen|geen] [--formule ...] [--balans ...] [--sterren]

  Werkstroom (bewaard in het tabblad Bewerken):
  nightgazer-cli werkstroom IN.fits UIT.fits STAPPEN.json
                                       dezelfde stappen op het volle beeld; ook een PNG.
                                       Haalt hij sterren weg zonder ze terug te zetten, dan
                                       komt de sterrenlaag in UIT.sterren.fits.

  Snelheid meten (synthetische beelden, niets van jou nodig):
  nightgazer-cli snelheid              tijd van elke stap op een testbeeld van 20 MP
      [--mp 20]                        grootte van het testbeeld in megapixels
      [--stappen stap:ruis,scherm,...] alleen metingen die zo beginnen
      [--frames 6]                     frames voor de kleine stapel (van mp/4 elk)
      [--kernen N]                     aantal threads (standaard alle kernen)
      [--json UIT.json]                ook als JSON opslaan
  Per meting: seconden, megapixels per seconde en (Linux) het extra geheugen op het
  hoogtepunt van die stap.

  Apparaten (eigen aansturing zoals het tabblad Apparatuur; drivers uit de app):
  nightgazer-cli apparaten             verbinden en per apparaat info, mogelijkheden en status
  nightgazer-cli apparaten zoek        Alpaca-servers en hun apparaten op het netwerk zoeken
  nightgazer-cli apparaten poorten     seriële poorten (COM3, /dev/ttyUSB0) voor een iOptron-montering
  nightgazer-cli apparaten ascom       geïnstalleerde ASCOM-drivers per soort (alleen Windows)
  nightgazer-cli apparaten indi [HOST[:POORT]]
                                       de apparaten van een INDI-server (standaard localhost:7624)
  nightgazer-cli apparaten camera's    aangesloten Canon-camera's (USB) voor de driver Canon
  nightgazer-cli richt DOEL | RA DEC   richten (M42, NGC 7000 of 05:35:17 -05:23:28, J2000) en
                                       wachten tot hij er staat; weigert onder de veiligheidsgrens
  nightgazer-cli belicht SECONDEN [iso=800 | gain=100] [bin=2] [dark] [uit=BESTAND|MAP]
                    [bewaar=cr2|fits|beide]
                                       opname maken, bewaren als 16-bit FITS (Canon: het CR2,
                                       als FITS of allebei; standaard zoals in de app, anders
                                       cr2), cijfers tonen (zonder uit=: in de opnamemap)
  nightgazer-cli parkeer | unpark      montering parkeren of ontparkeren
  nightgazer-cli focus STAND | +N | -N  focuser naar een stand, of N stappen naar buiten/binnen
  nightgazer-cli filter NAAM | NUMMER  filter kiezen (nummer vanaf 1)
  Gemeenschappelijk: [--sim] de ingebouwde simulator in plaats van de drivers uit de app
  Scherpstellen (zoals Apparatuur › Scherpstellen):
  nightgazer-cli scherpte BESTAND      HFR, FWHM, sterren, donuts en contrast van een opname
                                       (FITS of Canon CR2; Bayer op volle resolutie)
      [--deel PCT]                     alleen het middelste deel (standaard 60 %; 100 = alles)
      [bahtinov]                       ook het Bahtinov-masker: fout van de middelste streep
                                       in pixels en micrometer (de helderste ster, of --ster X,Y)
      [--hoek GRADEN]                  hoek tussen de strepen (standaard uit de app, 20)
  nightgazer-cli autofocus             een autofocusrun met de focuser en camera uit de app
                                       (V-curve, passing, controle; terug naar het begin als
                                       het mislukt). Instellingen: apparatuur.scherpstellen
      [--sim]                          met de ingebouwde simulator
  Flats (zoals Apparatuur › Flats):
  nightgazer-cli flats                 zoekt de belichting (helderste kleurkanaal op ≈ 45 %,
                                       niets afgekapt; bij een DSLR alleen sluitertijden uit
                                       de tabel), maakt de flats en daarna bias, en controleert
                                       ze. Bewaart in <nachtmap>/<doel>/FLAT_auto_ISO…
      [--bron paneel|tshirt|hemel]     lichtbron (standaard paneel; hemel = schemerflats,
                                       de belichting wordt per opname bijgestuurd)
      [--aantal N]                     aantal flats (standaard 25)
      [--iso N]                        ISO (standaard die van de lights van vannacht, anders 800)
      [--filter NAAM] [--doel NAAM]    filter en doel (map en OBJECT; standaard 'flats')
      [--kalibratie bias|darkflats|geen]  wat erna komt (standaard bias)
      [--kalibratie-aantal N]          aantal bias of dark-flats (standaard 25)
      [--niveau PCT]                   doelniveau in procent (standaard 45)
      [--paneel PCT | --geen-paneel]   helderheid van een verbonden flatpaneel (standaard 50),
                                       of het paneel met rust laten
      [--map MAP] [--nacht JJJJ-MM-DD] waar de nachtmap staat (standaard die van Automatisch)
      [--sim]                          met de ingebouwde simulator (een lichtpaneel)
  Geleiden met PHD2 (PHD2 moet draaien met Tools › Enable Server):
  nightgazer-cli guiding               toestand, profiel, pixelschaal, ster en RMS
  nightgazer-cli guiding start         geleiden starten (zo nodig ster kiezen en kalibreren) en
                                       wachten tot het tot rust is
  nightgazer-cli guiding stop          geleiden en opnames van PHD2 stoppen
  nightgazer-cli guiding dither [PX]   ditheren (standaard uit de instellingen) en wachten
  nightgazer-cli guiding pauze | hervat  geleiden pauzeren of hervatten
  nightgazer-cli guiding profielen     profielen van PHD2 (* = gekozen)
  Opties: [--host NAAM] [--poort 4400 | --instantie N]; anders zoals in de app
  Plate solving (eigen solver, sterrencatalogus van ≈ 26 MB; zie `catalogus`):
  nightgazer-cli oplossen BESTAND      FITS of Canon .CR2: waar aan de hemel is dit?
      [ra=05:35:17 dec=-05:23:28]      geschatte positie (J2000); anders uit de header
      [straal=5]                       zo ver (graden) mag het echte midden ernaast liggen
      [schaal=1.85] [tolerantie=0.05]  boogsec/px; anders uit FOCALLEN/XPIXSZ of de app
      [blind]                          geen positie gebruiken: de hele hemel afzoeken
      [geen-blind]                     niet terugvallen op de hele hemel
      [tijd=60]                        hoogstens zoveel seconden
      [uit=KOPIE.fits]                 kopie met de WCS in de header (CR2: als 16-bit FITS)
      [sim]                            de hemel van de simulator in plaats van de catalogus
  nightgazer-cli catalogus             waar de sterrencatalogus staat en of hij compleet is
  nightgazer-cli catalogus download    downloaden (hervat een onderbroken download)
  nightgazer-cli catalogus controleer  het controlegetal (SHA-256) nagaan
  nightgazer-cli catalogus pad         alleen het pad
  nightgazer-cli centreer DOEL | ra=… dec=…  richten, opname, oplossen en bijsturen tot het doel
                                       in het midden staat (montering en camera uit de app)
      [tolerantie=30]                  klaar binnen zoveel boogseconden
      [pogingen=5]                     hoogstens zoveel opnames
      [belichting=5] [bin=1]           oplosopname (seconden)
      [methode=sync|verschuiven]       sync en opnieuw richten (standaard), of verschoven
                                       richten zonder sync
      [wachttijd=2]                    seconden wachten na richten
      [--sim]                          de ingebouwde simulator (met wijsfout) en zijn hemel
  Sequencer (een hele nacht onbemand; plannen in <gegevensmap>/sequenties of een eigen pad):
  nightgazer-cli sequentie nieuw PLAN --doel NAAM [--doel NAAM ...]
                                       nieuw plan: per doel een blok lights (naam uit de
                                       catalogus of een bewaarde kadrering)
      [--belichting 180] [--aantal 40] [--iso 800] [--dither 1] [--min-hoogte 30]
      [--darks N] (N darks per combinatie aan het eind) [--onbemand] [--verwerken] [--mailen]
  nightgazer-cli sequentie toon [PLAN]  de plannen, of wat een plan doet
  nightgazer-cli sequentie controleer PLAN vensters, opnames die passen, flip, schijfruimte,
                                       weer (advies) en fouten in het plan
      [--datum JJJJ-MM-DD] [--volgorde] (doelen op volgorde van ondergaan zetten en bewaren)
  nightgazer-cli sequentie proef PLAN  de hele nacht versneld tegen de simulator (tijdlijn);
                                       met --flatpaneel en --rotator doet de simulator die erbij
      [--datum JJJJ-MM-DD] [--uit MAP] (standaard een tijdelijke map)
  nightgazer-cli sequentie start PLAN  echt draaien met de apparatuur uit de app
      [--sim] (de simulator, versneld) [--opnieuw] (niet hervatten) [--onbemand]
      [--uit MAP] (standaard de map van Automatisch)
      Tijdens het draaien (letter + Enter): p pauze, h hervat, s stop na deze opname,
      n nu stoppen, o doel overslaan, j / nee antwoord op een vraag.
  nightgazer-cli sequentie hervat PLAN  een onderbroken nacht verder (zelfde opties als start)
```
