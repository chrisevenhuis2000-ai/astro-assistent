# Nightgazer: documentatie

Nightgazer is een desktop-app voor de hele astrofoto-avond: de nacht plannen, de opstelling
uitlijnen, montering, camera, focuser en PHD2 zelf aansturen (een hele nacht onbemand, NINA is
optioneel) en de opnames verwerken tot een eindbeeld. De app draait op Windows en
Linux, is geschreven in Rust en werkt zichzelf bij via GitHub Releases.

Nightgazer is de opvolger van de Python-app *Nachtwacht* in dezelfde repository. Zolang de
Rust-versie nog als voorproef wordt uitgebracht, blijft de Python-app de standaard-app.

## Voor gebruikers

| Document | Waarover |
|---|---|
| [Installeren en bijwerken](installeren.md) | Setup-wizard, updates, terugzetten, verwijderen, waar je gegevens staan |
| [Eerste stappen](eerste-stappen.md) | Locatie instellen, apparatuur verbinden, je eerste avond, en NINA koppelen als je dat liever gebruikt |
| [Oefenen zonder telescoop](oefenmodus.md) | Een hele nacht nadoen met een nagebootste telescoop, camera en PHD2: de route in elf stappen, de virtuele telescoop, weer en pech, wat echt is en wat niet |
| [De eerste nacht](eerste-nacht.md) | De hele nacht met de 152 Mak-Newton, 6D, CEM25P en PHD2: de proeven binnen in volgorde, dan Apparatuur → Pooluitlijning → Scherpstellen → Kadreren → Sequentie → Automatisch en flats, en wat je terugstuurt |
| [De app, tabblad voor tabblad](tabbladen.md) | Vannacht, Doelen, Checklist, Pooluitlijning (meten met plate solving en bijstellen), Collimatie, Stapelen, Subs keuren (blink, afkeuren, tilt), Projecten (een doel over meerdere nachten), Mozaïek (velden samenvoegen, namen op het beeld), Combineren, Beeld, Bewerken, Apparatuur (met plate solving, centreren, scherpstellen, autofocus en flats), Kadreren, Sequentie (een hele nacht onbemand), NINA (optioneel), Automatisch, Instellingen |
| [Beeldverwerking](beeldverwerking.md) | Van ruwe subs naar eindbeeld: kalibreren, cosmetische correctie, stapelen (lokale normalisatie, drizzle), mono en smalband per filter, RGB/LRGB, paletten, dualband, gradiënt, kleur, deconvolutie, ruis, sterren apart, stretch |
| [Opdrachtregel (nightgazer-cli)](cli.md) | Alle commando's met voorbeelden, ook oplossen, centreren, scherpte meten en autofocus |
| [Sequencer: het nachtplan](sequencer.md) | Een hele nacht onbemand: de indeling van een `.ngseq`-plan, voorwaarden, flip, veiligheid, foutbeleid, autofocus tijdens de nacht, hervatten |
| [Eerste proef met de CEM25P](proef-cem25p.md) | Tien minuten binnen, zonder telescoop: verbinden, kleine bewegingen, stoppen, parkeren, logboek insturen |
| [Eerste proef met de Canon 6D](proef-6d.md) | Een kwartier binnen: verbinden over USB, bulb, opslag op de computer, beeldformaat, spiegelvergrendeling, kleuren van het CR2, live view, klok, logboek insturen |
| [Proef met plate solving](proef-platesolve.md) | Binnen met een eigen 6D-opname (CR2 en FITS, opdrachtregel en app) en aan de telescoop: oplossen, overlay, sync, centreren, mozaïek, logboek insturen |
| [Proef met PHD2](proef-phd2.md) | Binnen, met de simulators van PHD2 zelf: verbinden, profiel, geleiden, ditheren, ster kwijt, pauzeren, stoppen, logboek insturen |
| [Proef met de sequencer](proef-sequentie.md) | Binnen met de simulator (plan, controle, proefdraaien, een korte nacht, afsluiten en hervatten), twintig minuten aan de telescoop en de meridian flip, logboek insturen |
| [Proef met scherpstellen](proef-scherpstellen.md) | Binnen met de simulator en aan de telescoop met de 6D en een gewone focuser: HFR en trend, vergelijken met de 10×-loep, Bahtinov-masker ijken, live view, logboek insturen |
| [Proef met de pooluitlijning](proef-pooluitlijning.md) | Binnen met de simulator en aan de telescoop met de CEM25P en de 6D: drie punten meten, herhalen, bijstellen tot binnen 1′, vastzetten en controleren, met de hand draaien, logboek insturen |
| [Proef met de flats-assistent](proef-flats.md) | Binnen met de simulator, met een lichtpaneel of T-shirt, schemerflats en in de sequencer: belichting zoeken, flats en bias, de controle, stapelen, logboek insturen |
| [Vragen en problemen](problemen.md) | SmartScreen, virusscanner, waar NINA gebleven is, NINA niet bereikbaar, update mislukt, plate solving lukt niet, PHD2 niet bereikbaar, de seriële poort van de CEM25P delen, de sequentie start niet, flip mislukt, geleiden weggevallen, hervatten, scherpstellen en autofocus, pooluitlijning, flats |
| [Privacybeleid](../../PRIVACY.md) | Welke diensten Nightgazer gebruikt en hoe je dat uitzet |
| [Code signing policy](ondertekening.md) | Hoe Windows-releases worden ondertekend |

## Voor ontwikkelaars

| Document | Waarover |
|---|---|
| [Bouwen, testen en uitbrengen](ontwikkelen.md) | Rust installeren, tests, snelheid meten, parallel rekenen, CI, release en installer |
| [Architectuur](architectuur.md) | Crates, gegevensmap, updater, threads, testhaken |
| [Algoritmen en bronnen](algoritmen.md) | Welke gepubliceerde methode achter elke stap zit (clean-room) |
| [Versies](versies.md) | Wat er per versie bij kwam |
| [Bijdragen](../../CONTRIBUTING.md) | Spelregels voor bijdragen |

## Uitgangspunten

- **Eén programma, geen afhankelijkheden.** Geen Python, Qt of Siril nodig: alles zit in
  `Nightgazer.exe` (venster) en `nightgazer-cli.exe` (opdrachtregel).
- **Clean-room beeldverwerking.** De verwerkingsstappen zijn zelf geschreven op basis van
  gepubliceerde artikelen, boeken en openbare tutorials. Er zit geen code van PixInsight of
  van Siril (GPL) in, en de app kopieert het uiterlijk van PixInsight niet. Zie
  [algoritmen.md](algoritmen.md).
- **Je gegevens blijven van jou.** Alles staat lokaal in je gebruikersmap. De app maakt alleen
  verbinding met het weerbericht, de hemelbeeld-diensten, de sterrencatalogus voor
  kleurkalibratie, GitHub (updates en eenmalig de sterrencatalogus voor plate solving), je eigen
  apparatuur (Alpaca, seriële poort, USB), en PHD2 en (met de NINA-koppeling aan) NINA op je
  eigen netwerk.
- **Licentie:** MIT (zie [LICENSE](../../LICENSE)). Lettertypen Inter en JetBrains Mono onder de
  SIL Open Font License (meegeleverd in `licenties\`).
