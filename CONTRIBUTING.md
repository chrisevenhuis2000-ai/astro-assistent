# Bijdragen aan Nightgazer

Fijn dat je wilt helpen. Nightgazer is een hobbyproject voor astrofotografen; bijdragen zijn
welkom als ze in deze spelregels passen.

## Meldingen

Open een [issue](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues) met de versie
(*Instellingen* > *Updates*), je besturingssysteem, je camera en telescoop als het om
beeldverwerking gaat, en wat je deed. Een klein FITS-voorbeeld helpt enorm.

## Code

1. Lees [docs/nightgazer/ontwikkelen.md](docs/nightgazer/ontwikkelen.md) en
   [architectuur.md](docs/nightgazer/architectuur.md).
2. Maak een branch en een pull request naar `main`. CI moet groen zijn: `cargo fmt`,
   `cargo clippy -D warnings`, `cargo test`, en de installer-test op Windows.
3. Nieuwe beeldstappen krijgen een test op een synthetisch beeld met een bekende uitkomst.
4. Teksten in de app zijn Nederlands, kort en in gewone woorden.

## Clean-room: wat wel en niet mag

- **Wel:** implementaties op basis van gepubliceerde artikelen, boeken en openbare tutorials.
  Zet de bron in de module-documentatie (`//!`) en in [algoritmen.md](docs/nightgazer/algoritmen.md).
- **Niet:** code overnemen uit PixInsight, uit Siril of uit ander GPL-werk, of PixInsight
  decompileren of nabouwen. Ook het uiterlijk van PixInsight kopiëren we niet.

## Uiterlijk

Kleuren en vormen komen uit `rust/crates/nachtwacht-app/src/theme.rs` (huisstijl van
nightgazer.space). Nieuwe grafiekkleuren gaan door de kleurenvalidator, statuskleuren
(goed, waarschuwing, kritiek) worden niet gebruikt om series te onderscheiden, en elke
wijziging wordt bekeken in normale en rode modus.

## Licentie

Door bij te dragen ga je ermee akkoord dat je bijdrage onder de MIT-licentie van dit project
valt.
