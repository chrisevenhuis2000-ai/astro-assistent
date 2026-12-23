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

De programma's komen in `rust/target/release/` als `nachtwacht(.exe)` en `nightgazer-cli(.exe)`.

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
Het geleiden met PHD2 wordt getest tegen `FakePhd2` (`nachtwacht-devices/src/phd2/fake.rs`), een
nagebootste PHD2-server op een vrije poort die het protocol van de echte server volgt (zelfde
methodes, events en foutcodes) en zijn tijd tot honderden keren sneller laat lopen
(`FakeState::time_scale`; `0` = alleen stappen met `run_frames`). Zo duren ook de tests met
kalibreren, settle, herstel en opnieuw verbinden samen ruim een seconde.

Plate solving en centreren worden getest tegen de simulator: `SimCatalog` is de hemel waar de
simulatorcamera zijn sterren uit tekent, dus een gesimuleerde opname is op te lossen zonder het
echte catalogusbestand (de tests draaien ook op CI zonder download). `nachtwacht-solve/tests/centre.rs`
centreert met sync en met verschuiven vanaf een wijsfout, stopt een geleidende `FakePhd2` eerst,
breekt af, weigert een te verre of onveilige sync en meldt wolken; de simulator loopt daar 60
tot 250 keer sneller dan echt.

De pooluitlijning heeft twee lagen tests. `nachtwacht-solve/tests/polar_math.rs` rekent zonder
beelden: standen van een synthetische hemel met een bekende poolfout (breedte 52° N, 30° N,
5° N en 35° Z, fouten tot enkele graden, beginpunt oost en west, stap 10°, 15° en 20°) met
gauss-ruis uit een vaste seed op de oplossingen; de tests eisen grenzen aan de rms en het 95e
percentiel van de fout en dat de gemelde onzekerheid klopt. `polar_run.rs` draait de hele keten
tegen de simulator (renderen, sterren, oplossen, richten) met een klok die op een vast tijdstip
begint (`SimClock::running_from`) en 60× sneller loopt: meten, bijstellen terwijl de test de
poolfout van de simulator verandert, wolken, afbreken, geparkeerd, te laag, met de hand draaien.
De flats-assistent wordt getest in `nachtwacht-sequence/tests/flats.rs` (paneel, dark-flats,
schemer met een versnelde klok, te veel licht, afbreken) en `flats_engine.rs` (een flat-set met
`automatisch` in een nacht). Geen van deze tests wacht op de wandklok: ze kijken naar de
toestand van de run, met ruime grenzen, zodat ze ook op een drukke CI-machine slagen.

### Snelheid meten

Meet vóór en na elke optimalisatie, in release en met niets anders dat rekent:

```bash
cd rust
cargo build --release -p nachtwacht-cli
./target/release/nightgazer-cli snelheid --json na.json          # 20 MP, alle metingen
./target/release/nightgazer-cli snelheid --mp 2 --stappen stap:ruis
```

Voor een vergelijking met de vorige versie: bouw die in een aparte worktree
(`git worktree add /tmp/oud <commit>`) en draai daar hetzelfde commando. Leg de twee JSON-
bestanden naast elkaar: de seconden moeten dalen en de kolom `controle` (FNV-1a over de bits van
de uitkomst) moet per meting gelijk blijven. De tijden schommelen van run tot run met zo'n
10 %; trek geen conclusies uit verschillen onder de 0,05 s. Op Linux geeft `piek_mb` het extra
geheugen op het hoogtepunt van een stap (VmHWM, teruggezet via `/proc/self/clear_refs`). Wat
`snelheid` meet en hoe het te lezen is: [cli.md](cli.md#snelheid-meten).

### Parallel rekenen

Alle parallelle code gaat via `nachtwacht_imaging::par` (eigen hulp op `std::thread::scope`,
geen rayon: geen extra crates, kleiner programma, korter bouwen, en het aantal threads is
eenvoudig vanuit de instellingen te zetten). Regels:

- **Vaste stukken.** De verdeling in rijen, banden of blokken hangt nooit af van het aantal
  threads (`par::CHUNK`, `par::band_rows`, of een eigen vaste maat). Dan is de uitkomst met 1
  thread bit voor bit gelijk aan die met 8. Elke parallelle functie heeft een test die 1 en 4
  threads vergelijkt (`par::with_threads`); de test `bench::tests` doet dat voor alle metingen
  van `snelheid` samen.
- **Per pixel dezelfde rekenvolgorde.** Een som over een omgeving telt in dezelfde volgorde op
  als de oude lus. Sommen over het hele beeld die de uitkomst sturen (f64-gemiddelden, de
  dark-schaal) blijven in één thread, of worden per vast stuk opgeteld en daarna in vaste
  volgorde samengevoegd. Maximum en tellingen mogen gewoon parallel.
- **Eén keer schrijven.** Tel niet met `+=` vanuit meerdere threads op in een vers
  toegewezen (nog niet aangeraakte) buffer: op Linux geeft dat zoveel paginafouten dat het
  met vier threads trager werd dan met één. Tel per rij op in een eigen buffer en schrijf die
  één keer weg (zie `mask::gaussian_blur`).
- **Geen threads in threads.** Een helper die vanuit een helper wordt aangeroepen, draait
  gewoon in die thread; kleine klussen (onder `par::MIN_PAR` elementen) zonder threads.
- **Aantal threads**: *Instellingen › Prestaties › Aantal kernen* (`par::set_threads`), anders
  `NACHTWACHT_THREADS`, anders het aantal logische kernen. `nightgazer-cli snelheid --kernen N`
  zet het voor een meting.

**Schermstretch op de GPU: bewust niet.** Een fragment-shader voor de schermstretch zou
binnen eframe/glow kunnen (een `PaintCallback` met `egui_glow`), met de CPU-weg als terugval.
Gemeten loont het niet: *Bewerken* toont een werkbeeld van hoogstens 1200 pixels en een
preview-uitsnede, en die gaan op de CPU in ongeveer 15 ms van f32 naar 8 bit
(`scherm:stf-8bit-werkbeeld`); bij een volledig 20 MP-beeld zit de meeste tijd in het meten
van de stretch (mediaan per kanaal), wat een shader ook niet wegneemt. Daar staat tegenover een
tweede weergaveweg die op elke GPU en driver (ook software-GL onder Windows op afstand) gelijk
moet blijven aan de CPU-weg. Daarom is er geen GPU-weg gebouwd of getest; wordt het werkbeeld
veel groter, meet dan eerst opnieuw.

Previews in *Bewerken* rekenen alleen hun venster (`region::window` en `region::run`): de regio
plus een marge per stap (`region::footprint`). Krijgt een stap een grotere voetafdruk, pas
dan `footprint` aan; `region::tests::region_equals_full_per_step_kind` vergelijkt elke soort
stap met hetzelfde stuk van het hele beeld.

### Schermafbeeldingen zonder scherm

Onder Linux kan het venster in Xvfb draaien. Omgevingsvariabelen sturen de app naar een
toestand zonder klikken:

| Variabele | Effect |
|---|---|
| `NACHTWACHT_PAGE` | open op een ander tabblad dan Vannacht: `doelen`, `checklist`, `pool`, `collimatie`, `beeld`, `bewerken`, `apparatuur`, `nina`, `stapelen`, `subs`, `projecten`, `mozaiek`, `combineren`, `pipeline` (= *Automatisch*), `instellingen`, `kadreren`, `sequentie` |
| `NACHTWACHT_RED=1` | rode modus |
| `NACHTWACHT_OFFLINE=1` | geen netwerk gebruiken (geen updatecontrole, geen weer ophalen; het bewaarde weer uit `weer-cache.json` wordt wel getoond) |
| `NACHTWACHT_UPDATE_DEMO=<versie>` | doe alsof die update klaarstaat (melding bovenaan); met `NACHTWACHT_UPDATE_DEMO_PHASE=downloading` of `installed` een latere stap |
| `NACHTWACHT_WEATHER_FILE` | weer uit een Open-Meteo-JSON in plaats van online |
| `NACHTWACHT_IMAGE_FILE` | open dit FITS in *Beeld* |
| `NACHTWACHT_EDIT_FILE`, `_STEPS`, `_KIND` | open in *Bewerken*, speel een werkstroom-JSON af, kies een stap |
| `NACHTWACHT_EDIT_MASK=<soort>` | zet een masker klaar (`helderheid`, `sterren`, `bereik`, `kleur`, `getekend`) en toon het |
| `NACHTWACHT_EDIT_CMDS` | consoleopdrachten, gescheiden door `;`, die na het laden draaien (bv. `proces ruis; preview 0.3 0.3 0.6 0.6`) |
| `NACHTWACHT_APASS_FILE` | lees de APASS-sterren uit dit VizieR-TSV-bestand in plaats van ze te downloaden (voor tests en schermafbeeldingen van *Kleurkalibratie*, ook met `NACHTWACHT_OFFLINE=1`). Geldt voor de app en `nightgazer-cli kleur`. |
| `NACHTWACHT_EDIT_PROJECT` | open dit `.ngproj` in *Bewerken* |
| `NACHTWACHT_DONUT_FILE` | meet dit beeld in *Collimatie* |
| `NACHTWACHT_POLAR_FINDER=1` | toon de zoekkaart in *Pooluitlijning* |
| `NACHTWACHT_WELCOME=1` | toon het welkom van de eerste start |
| `NACHTWACHT_STACK_DIR` | doorzoek deze nachtmap in *Stapelen* |
| `NACHTWACHT_STACK_RUN=1` | stapel die nachtmap daarna meteen, met de stapelopties uit de instellingen |
| `NACHTWACHT_COMBINE_DIR` | vul *Combineren* met de masters per filter uit deze map (`…_uitgelijnd.fits`, anders `…_stapel.fits`) |
| `NACHTWACHT_COMBINE_OSC` | open *Combineren* in de soort *Dualband* met deze kleurenopname |
| `NACHTWACHT_COMBINE_MODE` | `rgb`, `lrgb`, `palet` of `dualband` |
| `NACHTWACHT_COMBINE_PALETTE` | `sho`, `hoo`, `hso`, `osh` of `eigen` |
| `NACHTWACHT_COMBINE_STARS=1` | *Natuurlijke sterkleuren* aan |
| `NACHTWACHT_COMBINE_GREEN` | *Groen minder* (0..1) |
| `NACHTWACHT_AUTO_RUN=1` | start in *Automatisch* meteen een verwerking (ook als de nacht al verwerkt is) |
| `NACHTWACHT_DEVICES_DEMO=1` | *Apparatuur* met alle vier de apparaten op de simulator (20× sneller, zonder wijsfout): ontparkeren, focus naar de beste stand, richten op M42 (of het beste doel boven de grens) en een opname van 30 s. Niets wordt bewaard, ook de driverkeuze niet. |
| `NACHTWACHT_DEVICES_DIALOG` | met `NACHTWACHT_DEVICES_DEMO=1`: `richten` toont daarna de bevestiging voor richten; `zoeken` zet de camera op Alpaca `127.0.0.1:11111` en start *Zoeken*. Met `NACHTWACHT_IOPTRON_DEMO=1`: `nulstand` toont de bevestiging voor *Huidige stand als nulpositie instellen* |
| `NACHTWACHT_IOPTRON_DEMO` | *Apparatuur* met de montering op de iOptron-driver over de nagebootste montering (`FakeIoptron`, een CEM25P in Amsterdam die in echte tijd loopt): verbinden, tijd en plaats sturen en naar M42 (of het beste doel) richten, met het paneel *iOptron-instellingen*. `kaart`: alleen de iOptron-keuze, niet verbonden (voor de poortenlijst). Niets wordt bewaard |
| poort `nep` of `sim` | verborgen poortnamen van de iOptron-driver (`ioptron::DEMO_PORTS`): in de app (*Poort* › *Zelf invullen…*) en in `settings.json` (`"montering": {"driver": "ioptron", "poort": "nep"}`, ook voor `nightgazer-cli apparaten`, `richt`, `parkeer`) praat de driver dan met één gedeelde `FakeIoptron` per proces in plaats van een seriële poort. Zo is de hele iOptron-weg zonder montering te proberen. Niet voor gebruikers gedocumenteerd |
| `NACHTWACHT_PORTS_DEMO` | extra seriële poorten in de iOptron-poortenlijst, als `COM3=Omschrijving;COM4=…` (alleen voor schermafbeeldingen; verbinden met zo'n poort mislukt) |
| `NACHTWACHT_CANON_DEMO` | *Apparatuur* met de camera op de Canon-driver over de nagebootste 6D (`FakeEos`, id `nep`, echte tijd), met een zoekerbeeld vol sterren; de cameralijst in de app en `nightgazer-cli apparaten camera's` tonen ook *Canon EOS 6D (demo)*. `1`: verbinden (paneel *Canon EOS-instellingen*); `kaart`: alleen kiezen, niet verbonden (voor de cameralijst); `knop`: de modusknop staat op Av (de waarschuwing); `live`: live view aan met een kader voor 5×; `ophalen`: een opname van 2 s die langzaam binnenkomt (voortgangsbalk) en als CR2 in `<ASTROASSIST_HOME>/opnames` komt. Niets van de keuzes wordt bewaard |
| `NACHTWACHT_PHD2_DEMO` | *Apparatuur* met de kaart *Geleiden · PHD2* verbonden met de nagebootste PHD2 (`phd2::fake::FakePhd2`: profielen, lus, ster kiezen, kalibreren, geleiden met ruis, dither en settle, ster kwijt, meldingen; luistert op `127.0.0.1:4400`, of een vrije poort als 4400 bezet is). `1`: geleiden met een volle grafiek (de eerste 90 stappen meteen, daarna in echte tijd); `uit`: niet verbonden; `instellingen`: niet verbonden met de instellingen open; `dither`: steeds een dither met een lange settle (40 s), zodat de voortgang in beeld is; `kwijt`: na 6 s raakt de ster weg (melding van PHD2, herstel wacht en start opnieuw); `omdraaien`: de vraag *Kalibratie omdraaien?*. Gaat voor de andere demo's. Niets wordt bewaard |
| `NACHTWACHT_SOLVE_DEMO` | *Apparatuur* met alle vier de apparaten op de simulator (20× sneller), een wijsfout van 25′ × −15′ en de camera 12° gedraaid, richten op M42 (of het beste doel). `1`: een opname van 10 s en die oplossen (resultaat, overlay, WCS); `catalogus`: daarna niets (de kaart *Plate solving* met de status van de catalogus; met een verse `ASTROASSIST_HOME` en zonder `NACHTWACHT_STERRENCATALOGUS` is dat *nog niet gedownload*); `centreren`: centreren op het doel, tien keer trager (tempo 2×, 3 s wachttijd), zodat de stappen in beeld komen; `sync`: oplossen en dan *Synchroniseer montering* met een sync-grens van 0,2°, zodat de vraag *Toch synchroniseren?* verschijnt. Gaat na `NACHTWACHT_PHD2_DEMO` en voor de andere demo's. Niets wordt bewaard |
| `NACHTWACHT_SUBS_DEMO` | *Subs keuren*: een map met lights die meteen gemeten wordt. Combineer met `NACHTWACHT_PAGE=subs` |
| `NACHTWACHT_PRACTICE` | begin meteen met oefenen: begin (`schemer`, `donker`, `midden`) en niveau (`rustig`, `echt`, `pech`), bijvoorbeeld `donker,echt`. Met `vanzelf` erbij doet de app elke stap zelf voor, tot en met het eindbeeld, en schrijft per stap een regel naar stderr: zo loop je de hele keten in een paar minuten na. Combineer met `NACHTWACHT_PAGE=oefenen` |
| `NACHTWACHT_MOSAIC_DEMO` | *Mozaïek*: een map; alle `.fits` daarin worden de panelen en het mozaïek wordt meteen gemaakt (als `mozaiek.fits` in die map). Combineer met `NACHTWACHT_PAGE=mozaiek` |
| `NACHTWACHT_FRAMING_DEMO` | *Kadreren* op een doel: `M31`, met `,mozaiek=2x2` (kolommen × rijen) en `,hoek=125` (camerahoek in graden), bijvoorbeeld `NACHTWACHT_FRAMING_DEMO=M31,mozaiek=2x2,hoek=125`. Combineer met `NACHTWACHT_PAGE=kadreren` |
| `NACHTWACHT_FOCUS_DEMO` | *Apparatuur* met alle vier de apparaten op de simulator, realistische defocus (donuts), richten op M42 (of het beste doel), en dan scherpstellen. `handmatig`: de kaart *Scherpstellen* meet opnames van 0,5 s terwijl de focuser in 13 stappen van ver buiten naar scherp draait, alsof iemand aan de knop zit (trend, beter/slechter); `bahtinov`: hetzelfde met het Bahtinov-masker van de simulator, opnames van 4 s, de richting alvast geijkt (fout in µm, strepen over de ster); `autofocus`: een autofocusrun vanaf 380 stappen naast scherp (V-curve live, daarna het resultaat), de kaart *Autofocus* in beeld; `historie`: idem, met een verzonnen geschiedenis van 16 runs (3 … 13 °C, −8 stappen per °C) en de helling. Niets wordt bewaard, ook de run niet in de geschiedenis. Gaat voor alle andere apparatuurdemo's |
| `NACHTWACHT_FOCUS_SCROLL` | met `NACHTWACHT_FOCUS_DEMO`: `nee` scrolt niet zelf naar de kaart (dan kun je zelf scrollen, bijvoorbeeld met `xdotool`); `focuser` scrolt naar de focuser in plaats van naar *Scherpstellen* (standaard bij `autofocus` en `historie`) |
| `NACHTWACHT_SEQ_DEMO` | *Sequentie* met een demoplan (*Winter: Orion en Rozet*: M42 kort en lang, daarna de Rozetnevel tot drie uur, darks, verwerken) en een nep-lijstje plannen; de controle rekent met een camera en montering op de simulator en een ruime schijf. `plan`: het deel *Plan*; `controle`: *Controle en tijdlijn*; `proef`: daar meteen *Proefdraaien*; `loopt`: een nacht tegen de simulator (eerst snel tot de grafieken vol zijn, dan rustig); `flip`: begint 40 minuten voor de meridiaan van M42 en vertraagt tijdens de flip; `prompt`: een paar korte opnames en dan de vraag voor de darks (die blijft staan); `klaar`: een korte nacht die meteen afloopt (samenvatting). `autofocus`: een nacht met een motorfocuser, autofocus elke 8 opnames en temperatuurcompensatie, terwijl de simulator 1,5 °C per uur afkoelt; de nacht blijft even op elke run staan, zodat de V-curve in *Nacht* in beeld komt; `scherpstellen`: het deel *Plan* met de opties *Scherpstellen* open. Combineer met `NACHTWACHT_PAGE=sequentie`. Niets wordt bewaard; de opnames van de demo komen in `<tmp>/nightgazer-demo-<pid>` |
| `NACHTWACHT_SEQ_LIVE` | Met `NACHTWACHT_SEQ_DEMO=loopt`: toont in *Nacht* de kaart *Live stapel* in plaats van de laatste opname. Met een map als waarde gaan de FITS-bestanden uit die map naar de live stapel in plaats van de kleine beelden van de simulator |
| `NACHTWACHT_POLAR_DEMO` | *Pooluitlijning* tegen de simulator (montering en camera, de simulatorhemel als catalogus) met een poolfout van 38′ × −24′ en refractie aan, beginpunt uurhoek −1,5 u en declinatie +20°, 15° naar het oosten, opnames van 4 s. `meten`: in echte tijd (tempo 1×), zodat de drie punten één voor één in beeld komen (na ≈ 25 s staat punt 1); de andere waarden lopen 20× sneller. `resultaat`: na het meten wacht hij op *Bijstellen* (na ≈ 45 s de uitkomst met de knoprichtingen); `bijstellen`: meteen bijstellen en de fout in de simulator per twee opnames kleiner maken (×0,75 hoogte, ×0,8 azimut), zodat de stip met een spoor naar het midden loopt (na ≈ 27 s halverwege, na ≈ 40 s binnen de tolerantie); `klaar`: hetzelfde en daarna *Klaar* (na ≈ 75 s). Een opname die begon terwijl de demo "aan de knoppen draaide" kan mislukken (*niet opgelost*), net als aan de echte knoppen. Combineer met `NACHTWACHT_PAGE=pool`. Niets komt in de geschiedenis |
| `NACHTWACHT_FLATS_DEMO` | *Apparatuur* met de camera op de simulator in flat-stand (een lichtpaneel met kleur, vignettering en vier stofvlekken) en de kaart *Flats* bovenaan in beeld. `zoeken`: weinig licht en een trage klok (0,05×), zodat de zoektocht naar de belichting te zien is (na ≈ 13 s de eerste proef); `klaar`: tien flats en vijf bias, daarna de controle (na ≈ 40 s); `schemer`: twintig schemerflats terwijl de simulatorhemel donkerder wordt. Opnames in `<tmp>/nightgazer-flats-demo-<pid>/2026-10-03/`. `NACHTWACHT_FLATS_SCROLL=nee` laat het scrollen achterwege. Combineer met `NACHTWACHT_PAGE=apparatuur` |
| `NACHTWACHT_HIPS_DIR` | map voor de tegels van de hemelfoto in *Kadreren* (DSS2 kleur) in plaats van `<gegevensmap>/hemelfotos`; met `NACHTWACHT_OFFLINE=1` haalt de kaart geen tegels op en toont alleen wat in die map staat |
| `NACHTWACHT_STERRENCATALOGUS` | pad naar een eigen sterrencatalogus (`.ngsc`) in plaats van die in de gegevensmap; de app downloadt dan niets. Handig voor schermafbeeldingen van *Kadreren* met een kopie van de echte catalogus (ook `nightgazer-cli oplossen` en `centreer`) |
| camera-id `nep` of `sim` | verborgen id's van de Canon-driver (`canon::DEMO_IDS`): in `settings.json` (`"camera": {"driver": "canon", "id": "nep"}`, ook voor `nightgazer-cli apparaten` en `belicht`) praat de driver met één gedeelde `FakeEos` per proces in plaats van een camera. Niet voor gebruikers gedocumenteerd |
| `NACHTWACHT_INDI_LIVE` | alleen voor `cargo test -p nachtwacht-devices indi`: `host:poort` van een draaiende `indiserver` met de simulators van INDI (`indiserver indi_simulator_telescope indi_simulator_ccd indi_simulator_focus indi_simulator_wheel indi_simulator_rotator indi_simulator_lightpanel`, pakket `indi-bin`). Dan draaien ook de `live_…`-tests; zonder deze variabele worden ze overgeslagen en test alleen de nagebootste server |
| `NACHTWACHT_ASCOM_DEMO` | doe alsof dit Windows met het ASCOM Platform 7.0 is en zet alle vier de kaarten op ASCOM met voorbeelddrivers (de lijst komt uit de app, niet uit het register; verbinden mislukt buiten Windows). `venster`: het instellingenvenster van de montering-driver staat 20 s "open"; `leeg`: platform zonder drivers; `geen`: platform niet geïnstalleerd. Niets wordt bewaard |
| `NACHTWACHT_LANG` | `en` of `nl`, gaat voor de taal uit de instellingen |
| `ASTROASSIST_HOME` | andere gegevensmap (laat je echte instellingen ongemoeid) |
| `NACHTWACHT_THREADS` | aantal threads voor het rekenwerk, als *Instellingen › Prestaties* op automatisch staat (ook voor `nightgazer-cli`) |

Zonder telescoop de nachtbewaking testen: start `python tools/nep_nina.py` (of `... bad` voor
slechte guiding). Dat is een nep-Advanced-API op poort 1888 met status, beeldgeschiedenis en een
laatste opname.

```bash
Xvfb :99 -screen 0 1320x860x24 &
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=bewerken \
  NACHTWACHT_EDIT_FILE=stack.fits ./target/release/nightgazer
```

Schermafbeeldingen van het scherpstellen (wacht na de start ongeveer: `handmatig` 45 s,
`bahtinov` 70 s, `autofocus` 40 s voor een halve V-curve en 75 s voor het resultaat). Laat de
muis niet boven een beeld staan: scrollen boven het vergrote beeld zoomt in plaats van de
pagina te verschuiven.

```bash
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=apparatuur \
  NACHTWACHT_FOCUS_DEMO=bahtinov ./target/release/nightgazer &
sleep 70; DISPLAY=:99 xdotool mousemove 5 855; DISPLAY=:99 import -window root bahtinov.png
```

Handige consoleopdrachten in `NACHTWACHT_EDIT_CMDS` voor de stappen van 0.19 (in steunpunten
mag `|` in plaats van `;`, want `;` scheidt hier de opdrachten):

```bash
NACHTWACHT_EDIT_KIND=gradient-punten \
  NACHTWACHT_EDIT_CMDS="zet automatisch nee; zet punten 0.1 0.1|0.9 0.1|0.5 0.9; toon model"
NACHTWACHT_EDIT_KIND=kleurkalibratie NACHTWACHT_APASS_FILE=apass.tsv NACHTWACHT_EDIT_CMDS=meten
NACHTWACHT_EDIT_KIND=deconvolutie NACHTWACHT_EDIT_CMDS="meten; preview 0.45 0.6 0.6 0.75"
NACHTWACHT_EDIT_STEPS=met-sterren-weg.json NACHTWACHT_EDIT_CMDS="toon sterren"
# 0.43: PixelMath met een tweede beeld, retouchevlekken (x y straal [bronx brony]), een tweede tabje
NACHTWACHT_EDIT_KIND=pixel-math NACHTWACHT_EDIT_CMDS="zet bronnen ha=ha.fits; zet formule max(T, ha)"
NACHTWACHT_EDIT_KIND=retoucheren NACHTWACHT_EDIT_CMDS="zet vlekken 0.3 0.4 0.03|0.6 0.55 0.04 0.7 0.6"
NACHTWACHT_EDIT_CMDS="erbij ander.xisf; proces pixel-math"
```

Demogegevens voor *Stapelen* en *Combineren* (een mononacht L, R, G, B, Hα, OIII, SII met een
schilnevel, flats behalve voor SII, darks, en een dualbandopname als Bayer-mozaïek):

```bash
NACHTWACHT_DEMO_DIR=/tmp/demo cargo test -p nachtwacht-imaging --lib demo_data -- --ignored
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=stapelen \
  NACHTWACHT_STACK_DIR=/tmp/demo/mono NACHTWACHT_STACK_RUN=1 ./target/release/nightgazer
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=combineren \
  NACHTWACHT_COMBINE_DIR=/tmp/demo/mono/nightgazer NACHTWACHT_COMBINE_STARS=1 ./target/release/nightgazer
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=combineren \
  NACHTWACHT_COMBINE_OSC=/tmp/demo/dualband_osc.fits ./target/release/nightgazer
```

Pooluitlijning en flats (de wachttijden gelden voor een debug-build op een rustige machine;
een release-build is sneller, kijk dus naar het beeld):

```bash
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=pool \
  NACHTWACHT_POLAR_DEMO=resultaat ./target/debug/nightgazer &
sleep 45; DISPLAY=:99 xdotool mousemove 5 855; DISPLAY=:99 import -window root pool.png
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=apparatuur \
  NACHTWACHT_FLATS_DEMO=klaar ./target/debug/nightgazer &
sleep 40; DISPLAY=:99 import -window root flats.png
```

Een verse `ASTROASSIST_HOME` heeft de NINA-koppeling uit (zo zie je de zijbalk zonder NINA); zet
in `settings.json` `"nina": {"enabled": true}` voor de schermen met NINA.

Het venster is 1320×860; zonder windowmanager kun je het groter maken met
`xdotool search --pid <pid>` en `windowsize`.

De kaart *Plate solving* staat onder de camera; scrol ernaartoe met `xdotool mousemove 400 900`
en een paar keer `xdotool click 5` (boven de linkerkolom: boven de opname zoomt het muiswiel in
plaats van te scrollen). Voorbeeld voor het resultaat met overlay (na een paar tellen klaar):

```bash
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=apparatuur \
  NACHTWACHT_SOLVE_DEMO=1 ./target/release/nightgazer
DISPLAY=:99 ASTROASSIST_HOME=/tmp/ng NACHTWACHT_OFFLINE=1 NACHTWACHT_PAGE=kadreren \
  NACHTWACHT_STERRENCATALOGUS=/tmp/sterren.ngsc NACHTWACHT_FRAMING_DEMO=M31,mozaiek=2x2,hoek=125 \
  ./target/release/nightgazer
```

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

- programmanamen `nachtwacht(.exe)` en `nightgazer-cli(.exe)`;
- release-assets `nachtwacht-rs-<versie>-<platform>.zip` en tags `rust-v<versie>`;
- gegevensmap `AstroAssistent` / `astro-assistent` en `settings.json`;
- crate-namen `nachtwacht-*`.

## Animaties en opmaak controleren

- `NACHTWACHT_ANIM=volledig|rustig|uit` gaat voor op de instelling `ui.animaties`.
- `NACHTWACHT_ANIM_T=<seconden>` zet de animatieklok stil, voor schermafbeeldingen die elke keer gelijk zijn.
- `NACHTWACHT_FPS_LOG=1` schrijft elke 2 seconden naar stderr hoeveel beelden er getekend zijn. Een scherm waarop niets beweegt hoort op 0 te staan; decor mag hooguit 15 beelden per seconde vragen, laadanimaties 30.
- Decor (twinkelende sterren, tekeningen op lege schermen, pulserende bolletjes) loopt alleen zolang het venster de focus heeft en er in de laatste 30 s (`fx::DECOR_IDLE_S`) muis- of toetsenbordinvoer was. Daarna staat het stil tot de volgende invoer en gaat het zonder sprong verder. Zo tekent een venster dat de hele nacht open staat niet onnodig. Meten: start onder Xvfb, geef het venster de focus (`xdotool windowfocus --sync`) en kijk na 40 s met `NACHTWACHT_FPS_LOG=1`: elk tabblad hoort dan op 0 te staan.
- Een debug-build meldt op stderr `opmaak: pagina <sleutel> is N px te breed` als een tabblad breder is dan het venster.
- De bouwstenen staan in `fx.rs` (animaties), `icons.rs` (iconen) en `widgets.rs` (knoppen, meldingen, lege schermen, stappenbalk). Gebruik die in plaats van eigen knoppen of kleuren.
- `sky_art.rs` tekent alles wat hemel is: sterren met hun kleur, Melkweg, wolken, het sterrenveld en het stelsel op lege schermen. `dome.rs` bevat de koepel en de nachtklok (`tick`, `playhead`, `pick`).
- Bewegen bij een verandering gaat met `widgets::glide` (een waarde die naar zijn nieuwe plek schuift) of `fx::appear` (eenmalig inlopen). Allebei staan stil bij *Uit*.
- Controleer elk tabblad ook op 1060 × 700, de kleinste breedte van het venster.
- De sterren en sterrenbeelden (`heldere-sterren.csv`, `sterrenbeelden.csv`) maak je opnieuw met `tools/make_bright_stars.py`.
