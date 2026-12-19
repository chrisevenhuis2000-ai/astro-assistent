# Gegevens

- `catalog.json`: de vaste lijst met doelen voor Nightgazer (eigen keuze en Nederlandse namen).
- `zoekcatalogus.json`: uittreksel uit **OpenNGC** © 2017 Mattia Verga
  (<https://github.com/mattiaverga/OpenNGC>), licentie **CC-BY-SA 4.0**
  (<https://creativecommons.org/licenses/by-sa/4.0/>). Gemaakt met
  `tools/make_search_catalog.py` (alleen namen, posities, maten en helderheid; sterren en
  dubbelingen weggelaten). Dit bestand valt onder dezelfde licentie; de rest van Nightgazer niet.

## Sterrencatalogus voor plate solving

- `nightgazer-sterren-1.ngsc` (≈ 26 MB, 2 557 501 sterren, magnitude −1,4 … 15,4, meest tot
  ≈ 12) staat **niet** in git: de app en `nachtwacht-cli catalogus download` halen hem bij de
  GitHub-release `sterrencatalogus-1` en controleren grootte en SHA-256 (zie
  `nachtwacht-solve/src/download.rs`).
- Gemaakt met `tools/make_star_catalog.py` uit **Big Sky** 0.4.1
  (`bigsky.0.4.1.stars.csv.gz`, <https://github.com/steveberardi/bigsky>), licentie **MIT**,
  © 2023 Steve Berardi. Big Sky voegt samen: de **Hipparcos**- en **Tycho-1**-catalogus
  (ESA 1997, ESA SP-1200) en **Tycho-2** (Høg e.a. 2000, A&A 355, L27). Overgenomen: positie
  (J2000/ICRS), V-magnitude en eigenbeweging; afgerond op ≈ 0,1″ en 0,01 mag.
- `nachtwacht-solve/tests/data/uittreksel.ngsc`: een klein uittreksel daaruit (vier kegels van
  2–2,5°, tot magnitude 11,5) voor de tests, onder dezelfde bronvermelding.
