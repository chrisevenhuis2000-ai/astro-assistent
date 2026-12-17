# Nachtwacht in Rust: plan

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
2. **Het venster.** Zijbalk, thema en rode nachtmodus, uil-logo; tabbladen Vannacht (Open-Meteo
   en de GO-meter) en Doelen (hoogtecurves, beeldveld, sortering).
3. **Bediening.** NINA (status, sequence, parkeren, guiding, doel met uitsnede), Pooluitlijning
   met sterkaart, Collimatie met de donutmeting, hemelbeelden (hips2fits + cache), Checklist,
   Pipeline-tab.
4. **Beeldbewerking compleet.** Master bias/dark/flat, debayeren (RGGB van de 6D), sterren
   vinden, registratie (driehoeken + affiene transformatie), stapelen (sigma-clipping,
   gewicht op FWHM/ruis), kleurkalibratie, ruisonderdrukking (wavelets). Daarna kan de
   pipeline zonder Siril (Siril blijft als terugval).
5. **Updates en overstap.** De Rust-app werkt zichzelf bij via dezelfde GitHub-releases
   (zip + sha256, vorige versie bewaard, terugvallen bij een mislukte start). De laatste
   Python-versie meldt dat er een nieuwe installer is. Let op: elke Rust-update is een nieuw
   `.exe`, dus ESET LiveGuard kan die net als de installer even vasthouden voor analyse.
6. **Pariteit.** Als alles in de Rust-app zit en op de laptop getest is, gaat de Python-app
   met pensioen.

## Proberen

```
cd rust
cargo test --workspace
cargo run -p nachtwacht-cli -- vannacht
cargo run -p nachtwacht-cli -- doelen
cargo run -p nachtwacht-cli -- polaris
cargo run -p nachtwacht-cli -- bewerk stack.fits uit.fits --ghs 6,2,0.05
```

Of download `nachtwacht.exe` bij de laatste run van de workflow *Rust* op GitHub (Actions).
