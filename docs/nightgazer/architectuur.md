# Architectuur

Nightgazer is een Cargo-werkruimte in `rust/` met zes crates:

```
nachtwacht-app ──┬── nachtwacht-core      (astronomie, weer, NINA, instellingen)
                 ├── nachtwacht-imaging   (FITS en alle beeldstappen)
                 └── nachtwacht-update    (GitHub Releases, installeren, terugvallen)
nachtwacht-cli ──┴── core + imaging
nachtwacht-i18n       (taal: Nederlands → Engels; gebruikt door app, core en imaging)
```

## nachtwacht-core

Alles zonder venster of beeld:

- `ephem`, `astro`: eigen efemeriden naar Meeus (zon, maan, schemering, hoogte en azimut,
  meridian flip, Polaris-uurhoek). Getest tegen PyEphem-waarden.
- `catalog`, `sky`, `skyimages`: de doelencatalogus, beeldveld van de camera en het ophalen
  en cachen van hemelbeelden (CDS hips2fits, Wikipedia).
- `weather`: Open-Meteo per uur en het oordeel voor de nacht.
- `nina`: client voor de Advanced API van NINA (REST, poort 1888).
- `apass`: sterkleuren uit APASS DR9 via VizieR, gecachet.
- `settings`: `settings.json` in de gegevensmap, gedeeld met de Python-app. Onbekende sleutels
  blijven bewaard, zodat beide apps naast elkaar kunnen bestaan.
- `checklist`, `pipeline`, `version`.

## nachtwacht-i18n

De taal van de app. De bron is Nederlands: elke tekst die op het scherm komt staat in de code
als `tr!("…")` (of `n_("…")` in een `const`, vertaald waar hij getoond wordt). Bij Engels zoekt
`tr!` de tekst op in `en.tsv`; benoemde plekken (`{a}`, `{name}`) worden daarna ingevuld. De
gekozen taal staat in `settings.json` onder `ui.lang`. Zie
[ontwikkelen.md](ontwikkelen.md#teksten-en-vertalen).

## nachtwacht-imaging

Eén beeldtype (`Image`: f32-waarden, meestal tussen 0 en 1, met 1 of 3 kanalen als losse vlakken) en per stap een module:
`fits`, `stats`, `calibrate`, `cosmetic`, `debayer`, `stars`, `register`, `localnorm`,
`stack`/`integrate`, `drizzle`,
`background`, `gradient`, `lines`, `color`, `pcc`, `mmt` (ruis en verscherpen), `stretch`,
`hdr`, `narrowband`, `channels` (filters, uitlijnen tussen filters, RGB en LRGB), `palette`
(smalbandpaletten), `dualband`, `collimation`, `mask`, `region` en `workflow`.

`session` maakt per nacht een `Plan`; bij lights met verschillende `FILTER` heeft het plan per
filter een eigen deelplan (`Plan::filters`), en `run_with` stapelt die na elkaar, deelt de
master darks en bias (`MasterCache`) en legt de masters daarna met `channels::align_images` op
één referentie.

Grote stappen rekenen parallel via `par`, een eigen hulp op `std::thread::scope` (geen
rayon) met vaste stukken, zodat de uitkomst bij elk aantal threads bit voor bit gelijk is; de
regels staan in [ontwikkelen.md](ontwikkelen.md#parallel-rekenen). Het aantal threads komt
uit *Instellingen › Prestaties*, `NACHTWACHT_THREADS` of het aantal kernen. `display` zet een
beeld met de schermstretch om naar 8 bit (parallel, met een tabel per kanaal die exact
dezelfde bytes geeft als de rekenformule), `bench` is de meting achter `nachtwacht-cli
snelheid`. Stapelen leest
subs in stroken, zodat vijftig subs van 20 MP in het geheugen passen; ook met lokale
normalisatie (alleen een grof rooster per sub in het geheugen). Drizzle houdt het hele
uitvoerbeeld met gewichten in het geheugen (≈ 2,5 GB voor 2× van 20 MP in RGB) en weigert
boven 4 GB.

`workflow` beschrijft de stappen van het tabblad Bewerken als JSON (serde, `"stap": "ruis"`,
enzovoort). Dezelfde JSON draait in de app (op een verkleinde kopie voor het voorbeeld) en in
`nachtwacht-cli werkstroom` (op het volle beeld). Elke stap is een `Task`: de `Step` plus een
optioneel `masker`. `mask` bouwt een masker (helderheid, sterren, bereik, kleur) uit het beeld
van dat moment en mengt voor en na (`blend`). `region` rekent de previews op volle resolutie, en
alleen hun venster: `region::window` loopt de stappen van achter naar voren en legt om de
regio de marge die elke stap nodig heeft (`footprint`: ruis en verscherpen 2^lagen pixels,
sterren kleiner, NLM, deconvolutie, sterren weg, maskers met vervaging; lokaal contrast op het
tegelraster van het hele beeld). `region::run` rekent de stappen op dat venster en
`Window::view` geeft het zichtbare stuk. Stappen die statistiek van het hele beeld nodig
hebben (automatische stretch, achtergrond, gradiënt, neutrale kleurbalans en kleurkalibratie,
de schermstretch van maskers) krijgen die van het werkbeeld mee. Ruis, verscherpen, NLM en
sterren kleiner meten het ruisniveau in het venster; masked/HDR-stretch, banding,
deconvolutie, sterren weg en dualband meten meer over het beeld en krijgen de melding *kan
iets afwijken*. De tests vergelijken per soort stap de preview met hetzelfde stuk van het hele
beeld (per pixel en lokaal contrast: exact gelijk).

## nachtwacht-update

1. `check()` vraagt de GitHub-releases op en kiest de nieuwste `rust-v*` met een asset voor dit
   platform.
2. `download_and_install()` downloadt de zip, controleert de SHA-256 en pakt hem uit in
   `<gegevensmap>/rust/versions/<versie>/`. Het geïnstalleerde programma wordt nooit
   overschreven.
3. Bij elke start roept de app `launch_newer_if_any()` aan. Staat er een nieuwere versie klaar,
   dan start die (met `NACHTWACHT_LAUNCHED_BY` gezet, zodat die zelf niet verder springt) en
   stopt het geïnstalleerde programma.
4. Draait het venster goed, dan markeert de app de versie als goed (`mark_boot_ok`). Na drie
   starts zonder dat merkteken gaat de versie op de zwarte lijst en start de vorige.

5. Na het installeren kan de app zichzelf herstarten: het venster sluit en `on_exit` roept
   `restart()` aan. Die start het geïnstalleerde programma opnieuw (het pad staat in
   `NACHTWACHT_LAUNCHER`, anders het eigen programma), zonder `NACHTWACHT_LAUNCHED_BY`, zodat
   stap 3 de nieuwste versie kiest.

De toestand staat in `<gegevensmap>/rust/state.json`.

## nachtwacht-app

egui/eframe 0.38. `main.rs` bevat de zijbalk, de berichtenlus en de tabbladen; elk tabblad is
een eigen module (`tonight`, `targets`, `edit`, ...). `edit/` is opgedeeld in `mod.rs` (toestand en werk in threads), `view.rs` (scherm en sneltoetsen), `params.rs` (instellingen, histogram, masker), `project.rs` (`.ngproj`), `console.rs` (logboek en opdrachten) en `scripts.rs` (editor en batch). Werk dat langer duurt dan een frame
(netwerk, beeldstappen) draait in een thread en meldt zich terug via een `Msg` op een kanaal.

Uiterlijk: `theme.rs` bevat de kleuren (uit de huisstijl van nightgazer.space), de rode modus,
de lettertypen (Inter, JetBrains Mono) en de vormen; `widgets.rs` de gedeelde onderdelen
(kaart, sectiekop, KPI, scorering). UI-wijzigingen gaan langs een designkeuring: kleuren door
`validate_palette.js` van de dataviz-skill, statuskleuren niet voor identiteit, tekst in
tekstkleuren, legenda of directe labels, geen overlap, en schermafbeeldingen in normale en
rode modus.

## nachtwacht-cli

Eén `main.rs` die de argumenten leest en de functies uit core en imaging aanroept. Geen
venster, dus ook bruikbaar op een server of vanuit NINA's *External Script*.
