# Nachtwacht in Rust: plan

> **Naam en stijl (v0.13.0):** de Rust-app heet nu **Nightgazer**, met het logo en de huisstijl van nightgazer.space (kleuren, Inter en JetBrains Mono, strakkere vormen). Bestandsnamen, release-assets (`nachtwacht-rs-*`), crate-namen en de gegevensmap blijven gelijk, zodat updates en instellingen gewoon doorlopen.

De hele app wordt stap voor stap opnieuw gebouwd in Rust, in `rust/` naast de Python-app.
De Python-app blijft gewoon werken en updates krijgen tot de Rust-versie alles kan.

## Uitgangspunten

- **Zelfde functies:** Vannacht, Doelen (met beeldveld 731 mm + 6D, hemelbeelden, uitsnede),
  Checklist, Pooluitlijning, Collimatie, NINA-bediening (Advanced API), Pipeline, rode
  nachtmodus, uil-logo met nachtblauw en amber.
- **Zelfde gegevens:** dezelfde gebruikersmap (`%LOCALAPPDATA%\AstroAssistent`,
  `~/.local/share/astro-assistent`) en hetzelfde `settings.json`. Onbekende sleutels blijven
  bewaard, dus heen en weer wisselen tussen de twee apps kan.
- **Zelfde uitkomsten:** de rekenkern wordt getest tegen referentiewaarden uit de Python-app
  (`tools/rust_parity_fixtures.py`). Nu: zon op 15 s, maan op 5 s, hoogtes op 0,01°.
- **Geen PixInsight-kopie:** een 1-op-1 nabouw van PixInsight kan niet en mag niet (licentie
  verbiedt reverse engineering, en het is twintig jaar werk). Wel bouwen we de stappen die je
  in PixInsight doet zelf, clean-room, uit openbare artikelen en boeken: kalibratie,
  registratie, stapelen, achtergrond, kleur, groen weg, stretch (STF en GHS) en ruis. Geen
  code van PixInsight en geen GPL-code van Siril.
- **Vensterbibliotheek:** egui (eframe). Puur Rust, één los programma voor Windows en
  Linux, makkelijk in eigen kleuren te zetten, snel genoeg voor grafieken en beelden.

## Mijlpalen

1. **Kern en eerste beeldstappen (klaar in deze stap).**
   Cargo-werkruimte met `nachtwacht-core` (eigen efemeriden naar Meeus, nachtplanning,
   doelen, meridian flip, Polaris, instellingen, catalogus), `nachtwacht-imaging` (FITS,
   robuuste statistiek, automatische stretch, GHS, achtergrondmodel, achtergrond neutraal,
   groen weg) en een klein commandoregelprogramma `nachtwacht` om het naast de app te proberen.
   CI test op Linux en Windows.
2. **Het venster en automatische updates (klaar in deze stap).** egui-venster met zijbalk,
   uil-logo, nachtblauw/amber en rode nachtmodus (Ctrl+R); tabbladen Vannacht (Open-Meteo,
   GO-meter, dauw, wind, de nacht in één grafiek, weer per uur), Doelen (sorteerbare lijst,
   hoogtecurve met balkonhorizon, maan en flip, schematisch beeldveld) en Instellingen
   (locatie, updates). Updates via GitHub Releases: zie hieronder.
3. **Bediening (klaar).** NINA (live status, sequence, parkeren, guiding, doel met uitsnede
   vanuit Doelen), Pooluitlijning (klokstand Polaris, echte sterren in de poolzoeker,
   zoekkaart voor het blote oog), Checklist, Pipeline-tab, Collimatie (donutmeting via NINA,
   uit een bestand of live; zelfde uitkomst als de Python-versie tot op 0,01 pixel) en de
   hemelbeelden (CDS hips2fits en Wikipedia, cache gedeeld met de Python-app in
   `<datadir>/cache/sky`, 6D-kader verslepen en draaien, bewaard in `framing`).
4. **Beeldbewerking compleet.** Master bias/dark/flat, debayeren (RGGB van de 6D), sterren
   vinden, registratie (driehoeken + affiene transformatie), stapelen (sigma-clipping,
   gewicht op FWHM/ruis), kleurkalibratie, ruisonderdrukking (wavelets). Daarna kan de
   pipeline zonder Siril (Siril blijft als terugval).
   Al klaar: **Multiscale Gradient Correction** naar de methode van Vicent Peris (2020):
   een groothoekopname van hetzelfde veld (bv. de 6D met een gewoon objectief) als
   referentie voor de gradiënten, ook achter grote nevels waar een polynoommodel faalt
   (`nachtwacht-cli gradient T1.fits T2.fits uit.fits --k 0.2 --lagen 8`). T2 moet nu nog
   vooraf op T1 uitgelijnd zijn; de registratie uit deze stap maakt dat automatisch.
   Ook klaar: **defecte kolommen en rijen** naar het idee van Peris' LinearDefectDetection
   en LinearPatternSubtraction (eigen implementatie, geen PixInsight-code). Uit een
   gemiddelde van ruwe subframes (`nachtwacht-cli lijnen referentie`) zoekt
   `lijnen zoek ref.fits tabel.txt --deels 150` hele en deels defecte lijnen en schrijft
   een defectentabel (`Col x y0 y1`, CosmeticCorrection-formaat). `lijnen corrigeer` haalt
   die lijnen per subframe weg, elk stuk ten opzichte van de buurlijnen, zodat sterren en
   nevels blijven staan. Voor de 6D gaat het vooral om **rij-banding**:
   `nachtwacht-cli banding sub.fits uit.fits` corrigeert alle rijen (op 6D-formaat
   een paar seconden per frame; in de test zakt de rijspreiding van 0,0032 naar 0,0006).
   Bij een drempel van 4σ zijn er op 5472 kolommen een paar valse lijnen; die kosten niets,
   want de correctie trekt alleen het verschil met de buren af.

   Volgorde van de rest (op basis van Crix' PixInsight-specs, gekozen 17-12-2026):
   1. **Kalibratie en debayeren** (klaar, v0.6.0): master bias/dark/flat zoals in Peris'
      *Master Calibration Frames* (Winsorized sigma-clipping zonder normalisatie, zodat het
      pedestal blijft; flats multiplicatief met percentile clipping tegen sterren in
      sky-flats; master flat per Bayer-positie op 1). De dark wordt per frame geschaald
      (k met kleinste kwadraten op de fijnste schaal), handig voor de ongekoelde 6D.
      Debayeren met Malvar-He-Cutler (standaard), bilineair of superpixel. Frames worden in
      stroken gelezen, dus ook vijftig subs van 20 MP passen in het geheugen.
      `nachtwacht-cli master bias|dark|flat`, `kalibreer`, `debayer`.
   2. **Registratie en stapelen** (klaar, v0.7.0): sterren vinden (zwaartepunt met
      Gaussisch venster, FWHM, rondheid; hete pixels en strepen vallen af), koppelen met
      vierhoek-descriptoren (zoals de polygonen van StarAlignment en de quads van
      astrometry.net) plus RANSAC, dan een affiene fit op alle sterren. Ook een meridian
      flip (180°) gaat goed. Stapelen leest per strook en interpoleert bicubisch tijdens het
      integreren, dus er komen geen uitgelijnde tussenbestanden op schijf. Achtergrond
      additief gelijkgetrokken, gewicht 1/ruis², Winsorized sigma-clipping (satellietsporen
      weg), optioneel subs met te hoge FWHM overslaan.
      `nachtwacht-cli stapel UIT.fits LIGHTS...` (op 6D-formaat 5 subs in 13 s).
      Nog niet: distorsiecorrectie met splines (alleen nodig voor mozaïeken).
   3. **Preview met stretch-sliders** (klaar, v0.8.0): nieuw tabblad *Beeld*. FITS openen
      (pad of slepen; een mozaïek wordt voor de weergave per 2×2 samengevoegd), automatische
      STF per kanaal of gekoppeld, sliders voor zwartpunt, middentonen en witpunt, een
      histogram rond de achtergrond met de stretchcurve, FWHM in het midden van het beeld,
      en opslaan als 16-bit PNG met dezelfde stretch. De opzoektabel is niet-uniform
      (index over √x, 65 537 punten) zodat er ook bij een heel sterke stretch geen
      bandvorming is (fout < ½ grijswaarde), zonder de 16 MB van een 24-bit tabel.
      Designkeuring: series1 + horizon gevalideerd op de kaartkleur, legenda en labels in
      tekstkleuren, geen overlap; in de rode modus verschillen staven en lijn in
      helderheid en vorm.
   4. **Ruisreductie en verscherpen** (klaar, v0.9.0): multiscale median transform
      (Starck, Murtagh & Fadili 2010; Conejero's MMT-tutorials) met schijfvormige
      mediaanfilters. Ruis per laag uit een eenmalige simulatie met witte ruis (de lagen
      hebben zware staarten, dus MAD per laag onderschat de ruis), drempel met zachte
      overgang, helderheid en kleurruis apart, heldere delen beschermd. Verscherpen
      versterkt middelste lagen alleen waar signaal is; bij kleine details minder dan
      half zoveel donkere ring als unsharp mask. Getest op de testbeelden uit
      Conejero's vergelijking (dubbele gradiënt, nevel met sterren).
      `nachtwacht-cli ruis` (20 MP RGB: ~23 s) en `verscherp` (~4 s).
   5. **Fotometrische kleurkalibratie** (klaar, v0.10.0): werkwijze uit Peris & Conejero's
      PCC-tutorial, eigen implementatie. Plate solve met de benaderde positie uit de
      NINA-header (RA/DEC of OBJCTRA/OBJCTDEC) en de schaal uit FOCALLEN/XPIXSZ (anders
      731 mm + 6D = 1,845"/px), via dezelfde vierhoek-koppeling als het stapelen, met
      draaiing en spiegeling. Sterkleuren uit APASS DR9 via VizieR (gecachet), apertuur-
      fotometrie met ringachtergrond, uitschieters weg met Qn op 3σ, robuuste lijnen
      B−G/B−V en R−G/r'−V, wit = de zon (G2V). `nachtwacht-cli kleur IN UIT`
      (`--catalogus` voor een eigen TSV). Synthetisch getest; VizieR is vanuit de
      cloudomgeving niet bereikbaar, dus de download moet op de laptop getest worden.
   6. **Extra's** (klaar, v0.11.0):
      - *Dynamisch bereik* (Peris, NGC 7023-tutorial, stappen 2–5 en 7): masked stretch
        (bisectie op de middentonen per ronde, op een verkleinde kopie), sterrandmasker,
        kleine schalen uit de masked stretch en grote uit de gewone stretch (MMT-residu),
        CLAHE (Zuiderveld 1994) met sterren beschermd, en deringing die alleen donkere
        ringen opvult tot de lokale achtergrond. Achtergrond eerst neutraal per kanaal.
        Op een testnevel: 1721 → 4 verzadigde pixels, sterren compact, kern niet
        uitgebeten. `nachtwacht-cli hdr IN UIT` (20 MP: ~45 s). Stap 1 (HDR-wavelets) en
        8 (gradiëntdomein) nog niet.
      - *Hα + RGB* (Peris, narrowband-tutorial): synthetisch rood `B' = N·glad(B/N)`
        (MMT-drempel, sterren blijven), dan L* uit `Ha(k)GB` en a*b* uit `HaRGB` met
        lineaire Lab (gamma 1,0). Voor de 6D met dualbandfilter: het rode kanaal van die
        opname is Hα. `nachtwacht-cli ha RGB HA UIT [--k 4]`.
   7. **Tabblad Bewerken** (klaar, v0.12.0): een PixInsight-achtige werkwijze in
      Nachtwachts eigen stijl (niet hun uiterlijk). Links de processen (rijbanding,
      achtergrond, kleurbalans, ruis, verscherpen, stretch automatisch/masked/HDR, lokaal
      contrast, verzadiging), in het midden voor/na met een versleepbare scheiding, rechts
      de instellingen met presets, de historie (ongedaan maken/opnieuw, Ctrl+Z/Ctrl+Y,
      terugspringen naar elke stap) en werkstromen. Het voorbeeld rekent op een werkbeeld
      van max. 1200 px, 250 ms na de laatste schuifbeweging; schaalgevoelige stappen laten
      daar de fijnste lagen weg. "Opslaan op volle resolutie" draait de stappen op het hele
      beeld en schrijft `.bewerkt.fits`, `.bewerkt.png` (16 bit) en `.werkstroom.json`.
      Diezelfde JSON draait zonder venster met `nachtwacht-cli werkstroom IN UIT JSON`
      (bv. vanuit de pipeline). Presets en werkstromen staan in de instellingen onder
      `bewerken`. Designkeuring: tekst in tekstkleuren, waarschuwing met bolletje plus
      tekst, "Voor"/"Na" verdwijnen bij de rand zodat ze niet botsen; geen nieuwe
      datakleuren (de scheidingslijn is de accentkleur, contrast ≥ 3:1).
5. **Overstap.** Een installer voor de Rust-app, en de laatste Python-versie meldt dat die er
   is. Let op: elke Rust-update is een nieuw `.exe`, dus ESET LiveGuard kan die net als de
   installer even vasthouden voor analyse.
6. **Pariteit.** Als alles in de Rust-app zit en op de laptop getest is, gaat de Python-app
   met pensioen.

## Automatische updates

- Gaat de versie in `rust/Cargo.toml` omhoog op main, dan bouwt de workflow *Rust-release*
  `nachtwacht-rs-<versie>-windows-x64.zip` en `-linux-x64.zip` (met `.sha256`) en zet ze in
  een **pre-release** met tag `rust-v<versie>`. De updater van de Python-app kijkt alleen naar
  de laatste gewone release en merkt er niets van.
- De app zoekt bij het starten (uit te zetten in Instellingen) naar zo'n release. *Downloaden
  en installeren* controleert het controlegetal en pakt de update uit in
  `<datamap>/rust/versions/<versie>/`; het programma zelf wordt niet overschreven.
- Bij de volgende start start het geïnstalleerde programma de nieuwste goede versie. Meldt die
  zich drie keer niet als goed opgestart, dan valt hij terug op de vorige. *Terug naar vorige
  versie* kan ook met de hand.

## Proberen

```
cd rust
cargo test --workspace
cargo run -p nachtwacht-app                  # het venster
cargo run -p nachtwacht-cli -- vannacht
cargo run -p nachtwacht-cli -- doelen
cargo run -p nachtwacht-cli -- polaris
cargo run -p nachtwacht-cli -- bewerk stack.fits uit.fits --ghs 6,2,0.05
```

Of download de zip van de laatste *Rust-voorproef* op de releasepagina, pak hem uit en start
`Nightgazer.exe` (Linux: `nightgazer`).

## Installatie op Windows (v0.13.1)

Elke Rust-release bevat naast de zip ook `Nightgazer-Setup-<versie>.exe`, gebouwd met Inno Setup
uit `packaging/nightgazer-setup.iss`. De wizard installeert zonder beheerdersrechten in
`%LOCALAPPDATA%\Programs\Nightgazer`, zet Nightgazer in het Start-menu (en desgewenst op het
bureaublad) en registreert een verwijderprogramma in Windows-instellingen. Updates uit de app
blijven werken zoals voorheen: ze komen in de datamap en de geïnstalleerde `Nightgazer.exe` (tot en met
0.32: `nachtwacht.exe`) start de nieuwste goede versie. De wizardafbeeldingen maak je opnieuw met
`python tools/make_installer_images.py`.
