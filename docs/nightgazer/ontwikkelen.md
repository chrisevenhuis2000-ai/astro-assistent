# Bouwen, testen en uitbrengen

## Benodigd

- [Rust](https://rustup.rs) (stable, 2021-editie).
- Linux: de ontwikkelpakketten voor een venster, bijvoorbeeld op Ubuntu
  `sudo apt install libxkbcommon-dev libxkbcommon-x11-0 libgl1-mesa-dev libwayland-dev`.
- Windows: Visual Studio Build Tools (C++). Voor de installer: [Inno Setup 6](https://jrsoftware.org/isinfo.php).

## Bouwen en starten

```bash
cd rust
cargo run -p nachtwacht-app            # het venster
cargo run -p nachtwacht-cli -- --help  # de opdrachtregel
cargo build --release -p nachtwacht-app -p nachtwacht-cli
```

De programma's komen in `rust/target/release/` als `nachtwacht(.exe)` en `nachtwacht-cli(.exe)`.

## Testen

```bash
cd rust
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

De rekenkern wordt getest tegen referentiewaarden uit de Python-app
(`tools/rust_parity_fixtures.py`). De beeldstappen worden getest op synthetische beelden met
een bekende uitkomst (sterren op bekende plekken, een bekende gradiënt, bekende kleurfactoren).

### Schermafbeeldingen zonder scherm

Onder Linux kan het venster in Xvfb draaien. Omgevingsvariabelen sturen de app naar een
toestand zonder klikken:

| Variabele | Effect |
|---|---|
| `NACHTWACHT_PAGE` | open op een ander tabblad dan Vannacht: `doelen`, `checklist`, `pool`, `collimatie`, `beeld`, `bewerken`, `apparatuur`, `nina`, `stapelen`, `pipeline` (= *Automatisch*), `instellingen` |
| `NACHTWACHT_RED=1` | rode modus |
| `NACHTWACHT_OFFLINE=1` | geen netwerk gebruiken (geen updatecontrole, geen weer ophalen; het bewaarde weer uit `weer-cache.json` wordt wel getoond) |
| `NACHTWACHT_UPDATE_DEMO=<versie>` | doe alsof die update klaarstaat (melding bovenaan); met `NACHTWACHT_UPDATE_DEMO_PHASE=downloading` of `installed` een latere stap |
| `NACHTWACHT_WEATHER_FILE` | weer uit een Open-Meteo-JSON in plaats van online |
| `NACHTWACHT_IMAGE_FILE` | open dit FITS in *Beeld* |
| `NACHTWACHT_EDIT_FILE`, `_STEPS`, `_KIND` | open in *Bewerken*, speel een werkstroom-JSON af, kies een stap |
| `NACHTWACHT_EDIT_MASK=<soort>` | zet een masker klaar (`helderheid`, `sterren`, `bereik`, `kleur`) en toon het |
| `NACHTWACHT_EDIT_CMDS` | consoleopdrachten, gescheiden door `;`, die na het laden draaien (bv. `proces ruis; preview 0.3 0.3 0.6 0.6`) |
| `NACHTWACHT_APASS_FILE` | lees de APASS-sterren uit dit VizieR-TSV-bestand in plaats van ze te downloaden (voor tests en schermafbeeldingen van *Kleurkalibratie*, ook met `NACHTWACHT_OFFLINE=1`). Geldt voor de app en `nachtwacht-cli kleur`. |
| `NACHTWACHT_EDIT_PROJECT` | open dit `.ngproj` in *Bewerken* |
| `NACHTWACHT_DONUT_FILE` | meet dit beeld in *Collimatie* |
| `NACHTWACHT_POLAR_FINDER=1` | toon de zoekkaart in *Pooluitlijning* |
| `NACHTWACHT_WELCOME=1` | toon het welkom van de eerste start |
| `NACHTWACHT_STACK_DIR` | doorzoek deze nachtmap in *Stapelen* |
| `NACHTWACHT_AUTO_RUN=1` | start in *Automatisch* meteen een verwerking (ook als de nacht al verwerkt is) |
| `NACHTWACHT_DEVICES_DEMO=1` | *Apparatuur* met alle vier de apparaten op de simulator (20× sneller, zonder wijsfout): ontparkeren, focus naar de beste stand, richten op M42 (of het beste doel boven de grens) en een opname van 30 s. Niets wordt bewaard, ook de driverkeuze niet. |
| `NACHTWACHT_DEVICES_DIALOG` | met `NACHTWACHT_DEVICES_DEMO=1`: `richten` toont daarna de bevestiging voor richten; `zoeken` zet de camera op Alpaca `127.0.0.1:11111` en start *Zoeken* |
| `NACHTWACHT_LANG` | `en` of `nl`, gaat voor de taal uit de instellingen |
| `ASTROASSIST_HOME` | andere gegevensmap (laat je echte instellingen ongemoeid) |

Zonder telescoop de nachtbewaking testen: start `python tools/nep_nina.py` (of `... bad` voor
slechte guiding). Dat is een nep-Advanced-API op poort 1888 met status, beeldgeschiedenis en een
laatste opname.

```bash
Xvfb :99 -screen 0 1320x860x24 &
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=bewerken \
  NACHTWACHT_EDIT_FILE=stack.fits ./target/release/nachtwacht
```

Handige consoleopdrachten in `NACHTWACHT_EDIT_CMDS` voor de stappen van 0.19 (in steunpunten
mag `|` in plaats van `;`, want `;` scheidt hier de opdrachten):

```bash
NACHTWACHT_EDIT_KIND=gradient-punten \
  NACHTWACHT_EDIT_CMDS="zet automatisch nee; zet punten 0.1 0.1|0.9 0.1|0.5 0.9; toon model"
NACHTWACHT_EDIT_KIND=kleurkalibratie NACHTWACHT_APASS_FILE=apass.tsv NACHTWACHT_EDIT_CMDS=meten
NACHTWACHT_EDIT_KIND=deconvolutie NACHTWACHT_EDIT_CMDS="meten; preview 0.45 0.6 0.6 0.75"
NACHTWACHT_EDIT_STEPS=met-sterren-weg.json NACHTWACHT_EDIT_CMDS="toon sterren"
```

Het venster is 1320×860; zonder windowmanager kun je het groter maken met
`xdotool search --pid <pid>` en `windowsize`.

## Teksten en vertalen

De app is Nederlands van bron en heeft een Engelse vertaling in
`rust/crates/nachtwacht-i18n/en.tsv` (per regel: Nederlands, tab, Engels; `\n` is een nieuwe
regel).

- Een tekst op het scherm schrijf je als `tr!("Nieuwe tekst")`. Met waarden:
  `tr!("Nog {n} minuten", n = 5)`; de plekken heten in beide talen hetzelfde. Getallen
  opmaken doe je vooraf: `tr!("{a} km/u", a = format!("{:.0}", v))`.
- In een `const` (bijvoorbeeld een lijst met tabbladen of checklistpunten) zet je
  `nachtwacht_i18n::n_("…")` en vertaal je waar hij getoond wordt met `nachtwacht_i18n::t(…)`.
  Wat bewaard wordt (checklistvinkjes, soort van een eigen doel) blijft zo Nederlands, ongeacht
  de taal.
- Teksten die van buiten komen (namen en soorten uit de catalogus) vertaal je bij het tonen met
  `nachtwacht_i18n::t_dyn(…)`.
- Geen `tr!` voor sleutels, bestandsnamen, JSON-velden van NINA of FITS-headers.
- `cargo test -p nachtwacht-i18n` zoekt alle `tr!`/`n_` in de broncode en faalt als er een
  tekst niet in `en.tsv` staat, of als de plekken in een regel niet kloppen. Voeg de regel toe
  en de test is weer groen.

## Continue integratie

`.github/workflows/rust.yml` draait bij elke push en pull request die `rust/` of `packaging/`
raakt:

- `test` op Ubuntu en Windows: fmt, clippy, tests, release-build van de CLI.
- `installer` op Windows: bouwt de Setup-wizard, installeert hem stil, controleert de bestanden
  en de snelkoppeling, verwijdert hem en controleert dat alles weg is. De installer staat als
  artifact *Nightgazer-Setup* bij de run.

## Een nieuwe versie uitbrengen

1. Verhoog `version` onder `[workspace.package]` in `rust/Cargo.toml`.
2. Merge naar `main`.
3. `.github/workflows/rust-release.yml` test, bouwt Windows en Linux en publiceert pre-release
   `rust-v<versie>` met:
   - `nachtwacht-rs-<versie>-windows-x64.zip` en `-linux-x64.zip`, elk met `.sha256` (voor de
     updater);
   - `Nightgazer-Setup-<versie>.exe` (de wizard).

Bestaat de tag al, dan doet de workflow niets. De release is een pre-release en nooit
*latest*, zodat de updater van de Python-app hem niet oppakt.

## De installer

`packaging/nightgazer-setup.iss` (Inno Setup). Lokaal bouwen op Windows, na de release-build:

```powershell
iscc /DAppVersion=0.13.1 packaging\nightgazer-setup.iss   # -> dist\Nightgazer-Setup-0.13.1.exe
```

De wizardafbeeldingen in `packaging/wizard/` maak je opnieuw met
`python tools/make_installer_images.py` (Pillow), uit het logo in
`rust/crates/nachtwacht-app/assets/`.

De AppId van de installer mag nooit veranderen: daaraan herkent Windows een bestaande
installatie bij een upgrade.

## Namen die niet mogen veranderen

De app heet Nightgazer, maar een paar interne namen blijven zoals ze waren, anders breken
updates of instellingen van bestaande gebruikers:

- programmanamen `nachtwacht(.exe)` en `nachtwacht-cli(.exe)`;
- release-assets `nachtwacht-rs-<versie>-<platform>.zip` en tags `rust-v<versie>`;
- gegevensmap `AstroAssistent` / `astro-assistent` en `settings.json`;
- crate-namen `nachtwacht-*`.
