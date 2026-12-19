# Opdrachtregel: nachtwacht-cli

Naast het venster (`nachtwacht.exe`) installeert Nightgazer `nachtwacht-cli.exe`. Daarmee draai
je dezelfde berekeningen en beeldstappen zonder venster: handig voor grote batches, scripts,
de automatische pipeline of een taak die 's nachts na de sequence start.

In de hulptekst heet het programma kortweg `nachtwacht`; het bestand heet `nachtwacht-cli`.

```
nachtwacht-cli --help
```

Na installatie met de wizard staat het in `%LOCALAPPDATA%\Programs\Nightgazer`. Start het vanuit
PowerShell met het volle pad, of zet die map in je `PATH`:

```powershell
& "$env:LOCALAPPDATA\Programs\Nightgazer\nachtwacht-cli.exe" vannacht
```

Alle beeldcommando's lezen FITS met BITPIX 8, 16, 32, -32 en -64 (mono of RGB) en schrijven 32-bit float.
Waar een lijst frames gevraagd wordt, mag je ook een map opgeven.

## Een complete avond, van subs tot eindbeeld

Het kortst: laat Nightgazer de map zelf uitzoeken (FITS of CR2; zie *Stapelen* in
[tabbladen.md](tabbladen.md)).

```powershell
nachtwacht-cli sessie D:\Astro\2026-12-17 --alleen-plan   # eerst kijken wat hij gaat doen
nachtwacht-cli sessie D:\Astro\2026-12-17                 # -> D:\Astro\2026-12-17\nightgazer\M42_stapel.fits
nachtwacht-cli bibliotheek importeer D:\Astro\oude-darks   # losse darks/bias als masters bewaren
```

Dit kun je ook aan het eind van een NINA-sequence laten draaien (*External Script*).

Of in één keer tot en met de mail, met de instellingen van het tabblad *Automatisch* (zo draait
de taak in de Windows Taakplanner ook):

```powershell
nachtwacht-cli testmail                      # controleer de mailinstellingen
nachtwacht-cli nacht                         # nieuwste nacht in de map van NINA: stapelen, afwerken, mailen
nachtwacht-cli nacht D:\Astro\NINA --geen-mail --werkstroom mijn-m42
nachtwacht-cli nacht --opnieuw               # ook als de nacht al verwerkt is
```

Stap voor stap, met alles zelf in de hand:

```powershell
# 1. Masters (één keer per sessie of uit je bibliotheek)
nachtwacht-cli master bias  masters\bias.fits  ruw\bias
nachtwacht-cli master dark  masters\dark.fits  ruw\darks
nachtwacht-cli master flat  masters\flat.fits  ruw\flats --bias masters\bias.fits

# 2. (6D) rij-banding vinden en wegwerken: zie "Defecte kolommen/rijen" hieronder

# 3. Kalibreren en meteen debayeren
nachtwacht-cli kalibreer gekal ruw\lights --bias masters\bias.fits --dark masters\dark.fits --flat masters\flat.fits --debayer

# 4. Uitlijnen en stapelen, slechte subs eruit
nachtwacht-cli stapel stapel.fits gekal --max-fwhm 1.5

# 5. Kleurkalibratie met sterkleuren (positie uit de NINA-header)
nachtwacht-cli kleur stapel.fits kleur.fits

# 6. Ruis eraf, nog lineair
nachtwacht-cli ruis kleur.fits ruis.fits

# 7. Stretch met behoud van heldere kernen
nachtwacht-cli hdr ruis.fits eind.fits

# Of: dezelfde stappen als je in het tabblad Bewerken bewaarde
nachtwacht-cli werkstroom kleur.fits eind.fits mijn-werkstroom.json
```

De geavanceerde stappen uit *Bewerken* bestaan ook los, bijvoorbeeld om de nevel zonder sterren
te bewerken:

```powershell
nachtwacht-cli gradient-punten stapel.fits vlak.fits --model model.fits   # gradiënt weg (spline)
nachtwacht-cli kleur vlak.fits kleur.fits                                  # kleur met APASS-sterren
nachtwacht-cli deconvolutie kleur.fits scherp.fits                         # PSF gemeten aan de sterren
nachtwacht-cli sterren-weg scherp.fits sterloos.fits sterren.fits         # lineair scheiden
nachtwacht-cli ruis-nlm sterloos.fits sterloos-nlm.fits                    # ruis op de nevel alleen
nachtwacht-cli sterren-terug sterloos-nlm.fits sterren.fits terug.fits     # lineair: optellen
```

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
nachtwacht-cli apparaten                    # wat is er, wat kan het, waar staat het
nachtwacht-cli apparaten zoek               # Alpaca-servers op het netwerk
nachtwacht-cli unpark
nachtwacht-cli richt M42                    # of: richt 05:35:17 -05:23:28 (J2000)
nachtwacht-cli focus +100                   # of een vaste stand: focus 25000
nachtwacht-cli filter Ha                    # of een nummer vanaf 1
nachtwacht-cli belicht 30 iso=800           # bewaard in de opnamemap uit de app
nachtwacht-cli belicht 30 iso=800 dark uit=D:\darks
nachtwacht-cli parkeer
nachtwacht-cli richt M42 --sim              # alles ook met de simulator
```

`richt` weigert een doel onder de minimale hoogte of de balkonhorizon (zoals ingesteld in
*Apparatuur* → *Veiligheid*). `belicht` bewaart een 16-bit FITS met volledige header (nooit over
een bestaand bestand heen; `uit=` mag een bestand of een map zijn) en toont min/mediaan/max,
verzadiging, het aantal sterren en FWHM/HFR.

## Alle commando's

Dit is de hulptekst van versie 0.19.0 (`nachtwacht-cli --help`):

```
Nightgazer

Gebruik:
  nachtwacht vannacht [JJJJ-MM-DD]     duisternis en maan voor vannacht
  nachtwacht doelen [JJJJ-MM-DD]       beste doelen (op score) boven je balkonhorizon
  nachtwacht zoek NAAM                 zoek in ruim 4000 objecten (M, NGC, IC, Caldwell, bijnaam)
  nachtwacht polaris                   klokstand van Polaris in de poolzoeker
  nachtwacht bewerk IN.fits UIT.fits   achtergrond weg, kleur, groen weg, automatische stretch
      [--ghs D,b,SP]                   GHS in plaats van de automatische stretch
      [--graad N]                      graad van het achtergrondmodel (1..4, standaard 2)
  nachtwacht gradient T1.fits T2.fits UIT.fits
                                       Multiscale Gradient Correction (Vicent Peris): T2 is een
                                       groothoekopname van hetzelfde veld, lineair en al op T1
                                       uitgelijnd. Schrijft ook UIT-model.fits.
      [--k 0.2 | --k R,G,B]            schaal van T2 (zoek de beste waarde door te proberen)
      [--lagen N]                      schaal 2^N pixels (standaard 8)
  nachtwacht collimatie BEELD.fits     meet de schaduw in een onscherpe ster (donut)

  Defecte kolommen/rijen en banding (methode van Vicent Peris):
  nachtwacht lijnen referentie REF.fits SUB1.fits SUB2.fits ...
                                       gemiddelde van NIET uitgelijnde subframes
  nachtwacht lijnen zoek REF.fits TABEL.txt
                                       defecte lijnen zoeken; tabel zoals CosmeticCorrection
      [--deels N]                      ook deels defecte lijnen, verschuiving N pixels (50..100)
      [--drempel S] [--deels-drempel S] drempel in sigma (standaard 4 en 4)
  nachtwacht lijnen corrigeer IN.fits UIT.fits
      [--tabel TABEL.txt]              alleen deze lijnstukken
      [--alles]                        alle lijnen (bv. banding); met --tabel per stuk
      [--globaal S | --globaal uit]    heldere nevels weggooien boven S sigma (standaard 5)
  nachtwacht banding IN.fits UIT.fits  kort voor: lijnen corrigeer --rijen --alles
  Gemeenschappelijk: [--rijen] (rijen in plaats van kolommen) [--lagen N] (standaard 9)
      [--afwijzen S] (sterren per lijn boven S sigma, standaard 2)

  Kalibratie (methode van Vicent Peris, Master Calibration Frames):
  nachtwacht master bias|dark|flat UIT.fits FRAMES... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] voor flats: bias en geschaalde dark eraf
      [--afwijzen winsor|sigma|percentiel|geen] [--laag L] [--hoog H]
                                       standaard winsor 3/3; flats < 15 stuks percentiel 0.1/0.02
  nachtwacht kalibreer UITMAP LIGHTS... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] [--flat MF.fits]
      [--geen-optimalisatie]           dark niet schalen (k = 1)
      [--debayer [mhc|bilineair|superpixel]] meteen naar RGB (standaard mhc)
  nachtwacht debayer IN.fits UIT.fits [--methode mhc|bilineair|superpixel] [--patroon RGGB]

  Een hele nacht in één keer (lights, darks, flats, bias herkennen; FITS of Canon .CR2):
  nachtwacht sessie MAP                masters maken of uit de bibliotheek, kalibreren,
                                       debayeren en stapelen; uitvoer in MAP/nightgazer/
      [--bibliotheek MAP]              masterbibliotheek (standaard <gegevensmap>/masters)
      [--alleen-plan]                  laten zien wat er zou gebeuren, niets doen
      Andere belichtingen van hetzelfde object (bv. 10 s naast 120 s) worden apart gestapeld en
      samengevoegd (HDR), zodat een heldere kern niet uitbrandt.
  nachtwacht bibliotheek               masters in de bibliotheek tonen
  nachtwacht bibliotheek importeer MAP darks en bias uit MAP als masters toevoegen

  De automatische nacht (zoals in het tabblad Automatisch; ook voor Windows Taakplanner):
  nachtwacht nacht [MAP]               nieuwste nacht in MAP (standaard de map uit de app)
                                       per object stapelen, afwerken, JPG + TIFF, mailen
      [--werkstroom NAAM|BESTAND.json] eigen afwerking (standaard die uit de app, anders de
                                       ingebouwde standaardafwerking)
      [--geen-afwerking] [--geen-mail] [--opnieuw] (ook als de nacht al verwerkt is)
  nachtwacht testmail                  testbericht met de mailinstellingen uit de app

  Stapelen:
  nachtwacht stapel UIT.fits LIGHTS... (gekalibreerd en gedebayerd; bestanden of een map)
      [--referentie N]                 dit frame (vanaf 1) als referentie; anders automatisch
      [--gewicht ruis|fwhm|geen]       standaard ruis (schonere subs tellen zwaarder)
      [--max-fwhm K]                   subs met FWHM > K × mediaan overslaan (bv. 1.5)
      [--afwijzen winsor|sigma|percentiel|geen] [--laag L] [--hoog H]

  Ruis en scherpte (multiscale median transform, lineair of gestretcht):
  nachtwacht ruis IN.fits UIT.fits     helderheid en kleurruis apart
      [--drempels 3,2.5,2,1.5,1]       per laag in σ (laag 1 = fijnste)
      [--kleur 5,4,3.5,3,2.5 | --kleur uit]
      [--sterkte 0.95]                 1 = ruis helemaal weg
      [--geen-bescherming]             ook sterren en nevelkern volle sterkte
  nachtwacht verscherp IN.fits UIT.fits [--versterking 0,0.3,0.2,0]
                                       per laag; alleen waar signaal is

  Kleur (fotometrische kleurkalibratie met APASS-sterren, lineair beeld):
  nachtwacht kleur IN.fits UIT.fits    beeldmidden en schaal uit de NINA-header
      [--ra GRADEN --dec GRADEN]       als de header ze niet heeft
      [--schaal BOOGSEC/PX]            standaard uit FOCALLEN/XPIXSZ, anders 1,845 (731 mm, 6D)
      [--catalogus apass.tsv]          eigen VizieR-TSV in plaats van downloaden
      [--wit zon | B-V,r-V]            witreferentie (standaard de zon, G2V)
      [--verzadiging 0.9]              sterren met hogere piek tellen niet mee

  Dynamisch bereik (lineair in, gestretcht uit):
  nachtwacht hdr IN.fits UIT.fits      masked stretch + kleine schalen, CLAHE, deringing
      [--iteraties 40] [--mediaan 0.25] [--herhalingen 5]
      [--clahe 1.7 | --clahe uit] [--straal 64] [--hoeveelheid 0.5]
      [--deringing 0.15]

  Hα + RGB (lineair, geregistreerd; Hα mag het rode kanaal van een dualbandopname zijn):
  nachtwacht ha RGB.fits HA.fits UIT.fits
      [--k 4]                          Hα-versterking (1 = zoals breedband-rood)
      [--iteraties 2]                  rondes voor het synthetische rood
      [--achtergrond 0.2]              gezamenlijke stretch
      [--lineair HARGB.fits]           ook het lineaire HaRGB opslaan

  Gradiënt met steunpunten (thin-plate spline; lineair):
  nachtwacht gradient-punten IN.fits UIT.fits
      [--punten x,y;x,y;...]           eigen steunpunten (0..1 van breedte en hoogte);
                                       zonder: automatisch gekozen
      [--per-rij 16] [--tolerantie 2] [--vak 0.02] [--gladheid 0.25]
      [--delen]                        delen door het model (vignettering) i.p.v. aftrekken
      [--model MODEL.fits]             het achtergrondmodel ook opslaan

  Deconvolutie (Richardson-Lucy; lineair):
  nachtwacht deconvolutie IN.fits UIT.fits
                                       PSF gemeten aan de sterren in het beeld
      [--fwhm PX [--beta 4]]           eigen PSF (Moffat) in plaats van meten
      [--iteraties 20] [--regularisatie 0.002] [--ruisdrempel 2]
      [--sterbescherming 1] [--hoeveelheid 1] [--per-kanaal]

  Ruis met non-local means (naast `ruis`, de MMT-ruisreductie):
  nachtwacht ruis-nlm IN.fits UIT.fits [--helderheid 0.8] [--kleur 2] [--patch 2]
      [--zoekstraal 8] [--hoeveelheid 1] [--sterbescherming 0.5]
      [--gestretcht]                   het beeld is al gestretcht (standaard: lineair)

  Sterren apart (klassiek, zonder neuraal netwerk):
  nachtwacht sterren-weg IN.fits STERLOOS.fits STERREN.fits
      [--drempel 5] [--groei 1.15] [--rand 2] [--max 80] [--geen-ruis] [--gestretcht]
  nachtwacht sterren-terug STERLOOS.fits STERREN.fits UIT.fits
      [--hoeveelheid 1] [--menging automatisch|optellen|screen]
      [--gestretcht]                   beide bestanden gestretcht (automatisch = screen)

  Werkstroom (bewaard in het tabblad Bewerken):
  nachtwacht werkstroom IN.fits UIT.fits STAPPEN.json
                                       dezelfde stappen op het volle beeld; ook een PNG.
                                       Haalt hij sterren weg zonder ze terug te zetten, dan
                                       komt de sterrenlaag in UIT.sterren.fits.

  Apparaten (eigen aansturing zoals het tabblad Apparatuur; drivers uit de app):
  nachtwacht apparaten                 verbinden en per apparaat info, mogelijkheden en status
  nachtwacht apparaten zoek            Alpaca-servers en hun apparaten op het netwerk zoeken
  nachtwacht richt DOEL | RA DEC       richten (M42, NGC 7000 of 05:35:17 -05:23:28, J2000) en
                                       wachten tot hij er staat; weigert onder de veiligheidsgrens
  nachtwacht belicht SECONDEN [iso=800 | gain=100] [bin=2] [dark] [uit=BESTAND.fits|MAP]
                                       opname maken, bewaren als 16-bit FITS, cijfers tonen
                                       (zonder uit=: in de opnamemap uit de app)
  nachtwacht parkeer | unpark          montering parkeren of ontparkeren
  nachtwacht focus STAND | +N | -N     focuser naar een stand, of N stappen naar buiten/binnen
  nachtwacht filter NAAM | NUMMER      filter kiezen (nummer vanaf 1)
  Gemeenschappelijk: [--sim] de ingebouwde simulator in plaats van de drivers uit de app
```
