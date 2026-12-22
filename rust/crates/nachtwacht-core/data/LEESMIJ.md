# Gegevens

- `catalog.json`: de vaste lijst met doelen voor Nightgazer (eigen keuze en Nederlandse namen).
- `zoekcatalogus.json`: uittreksel uit **OpenNGC** © 2017 Mattia Verga
  (<https://github.com/mattiaverga/OpenNGC>), licentie **CC-BY-SA 4.0**
  (<https://creativecommons.org/licenses/by-sa/4.0/>). Gemaakt met
  `tools/make_search_catalog.py` (alleen namen, posities, maten en helderheid; sterren en
  dubbelingen weggelaten). Dit bestand valt onder dezelfde licentie; de rest van Nightgazer niet.

## Sterrencatalogus voor plate solving

- `nightgazer-sterren-1.ngsc` (≈ 26 MB, 2 557 501 sterren, magnitude −1,4 … 15,4, meest tot
  ≈ 12) staat **niet** in git: de app en `nightgazer-cli catalogus download` halen hem bij de
  GitHub-release `sterrencatalogus-1` en controleren grootte en SHA-256 (zie
  `nachtwacht-solve/src/download.rs`).
- Gemaakt met `tools/make_star_catalog.py` uit **Big Sky** 0.4.1
  (`bigsky.0.4.1.stars.csv.gz`, <https://github.com/steveberardi/bigsky>), licentie **MIT**,
  © 2023 Steve Berardi. Big Sky voegt samen: de **Hipparcos**- en **Tycho-1**-catalogus
  (ESA 1997, ESA SP-1200) en **Tycho-2** (Høg e.a. 2000, A&A 355, L27). Overgenomen: positie
  (J2000/ICRS), V-magnitude en eigenbeweging; afgerond op ≈ 0,1″ en 0,01 mag.
- `nachtwacht-solve/tests/data/uittreksel.ngsc`: een klein uittreksel daaruit (vier kegels van
  2–2,5°, tot magnitude 11,5) voor de tests, onder dezelfde bronvermelding.

## Heldere sterren en sterrenbeelden

- `heldere-sterren.csv` (tot magnitude 5,0) en `sterrenbeelden.csv` (lijnfiguren) komen uit
  **d3-celestial** (<https://github.com/ofrohn/d3-celestial>), gemaakt met
  `tools/make_bright_stars.py`. Ze tekenen de hemelkoepel op *Vannacht* en de sterrenvelden op
  het welkom en op lege schermen. Licentie BSD-3-Clause:

  > Copyright (c) 2015, Olaf Frohn
  > All rights reserved.
  > 
  > Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:
  > 
  > 1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
  > 
  > 2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.
  > 
  > 3. Neither the name of the copyright holder nor the names of its contributors may be used to endorse or promote products derived from this software without specific prior written permission.
  > 
  > THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
