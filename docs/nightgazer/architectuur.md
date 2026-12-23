# Architectuur

Nightgazer is een Cargo-werkruimte in `rust/` met negen crates:

```
nachtwacht-app ──┬── nachtwacht-core      (astronomie, weer, NINA, instellingen)
                 ├── nachtwacht-imaging   (FITS en alle beeldstappen)
                 ├── nachtwacht-devices   (montering, camera, focuser, filterwiel, PHD2; gebruikt core + imaging)
                 ├── nachtwacht-solve     (plate solver, sterrencatalogus, oplosdienst, centreren, kadreren;
                 │                         gebruikt core + imaging + devices)
                 ├── nachtwacht-sequence  (sequencer: een hele nacht onbemand; nachtplannen .ngseq;
                 │                         gebruikt core + imaging + devices + solve)
                 └── nachtwacht-update    (GitHub Releases, installeren, terugvallen)
nightgazer-cli ──┴── core + imaging + devices + solve + sequence
nachtwacht-i18n       (taal: Nederlands → Engels; gebruikt door app, core, imaging, devices, solve en sequence)
```

## nachtwacht-core

Alles zonder venster of beeld:

- `ephem`, `astro`: eigen efemeriden naar Meeus (zon, maan, schemering, hoogte en azimut,
  meridian flip, Polaris-uurhoek). Getest tegen PyEphem-waarden.
- `catalog`, `sky`, `skyimages`: de doelencatalogus, beeldveld van de camera en het ophalen
  en cachen van hemelbeelden (CDS hips2fits, Wikipedia).
- `stars`: de sterren tot magnitude 5 met kleur en de lijnen van de sterrenbeelden, en de
  omrekening tussen RA/Dec, hoogte/azimut en galactische coördinaten.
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

`run_nights` is hetzelfde voor meerdere nachten van één object: een `Plan` per nacht, elk met
zijn eigen masters (in `<nacht>/nightgazer/`); de gekalibreerde subs van alle nachten gaan per
belichtingsgroep en per filter samen `stack::stack` in. `run_with` is `run_nights` met één
plan. `project` zoekt de nachten per object onder een hoofdmap (`discover`, met de inhoud van
een nacht bewaard in `nightgazer/inhoud.json`), bewaart doel, uitgezette nachten en de
laatste stapel in `<hoofdmap>/nightgazer/projecten.json` en schrijft het resultaat in
`<hoofdmap>/nightgazer/projecten/<object>/`. `night::run` roept het aan na een nacht
(`NightOptions::project_root`), en `nachtwacht_sequence::planner::earlier_integration` telt er
de eerdere nachten mee voor de stopvoorwaarde `project_uren`.

`register::register` geeft naast de affiene transformatie een optionele `Distortion` (polynoom
van de derde graad); `stack` bemonstert ermee via `register::map`. `imaging::mosaic` voegt
panelen samen waarvan de plek als `MapGrid` (mozaïek → paneel, grof rooster) is gegeven:
helderheid gelijktrekken en mengen. `solve::mosaic` bepaalt die plekken (WCS of plate solving,
gezamenlijk raakvlak, fijn uitlijnen op sterren) en roept `imaging::mosaic::build` aan;
`solve::annotate` tekent de objecten uit `core::catalog` op een beeld met WCS. In de app:
`mosaic_page.rs`; op de opdrachtregel: `sky_cmd.rs` (`mozaiek`, `annoteer`).

`imaging::subframes` meet losse subs (`Quality`: sterren, FWHM, eccentriciteit, ruis,
achtergrond), keurt ze met `Rules` (`judge`) en legt de scherpte over het veld vast
(`FieldMap`: tilt en kromming). `stack::StackOptions::rules` gebruikt dezelfde `judge` bij het
stapelen; `session::Options` (instellingen onder `stapelen`) heeft er `select` (de regels) en
`rejection` (de verwerping, `integrate::Rejection`) bij. `session::scan` slaat de map
`afgekeurd` over. In de app: `subs_page.rs` (tabel, blink, veldkaart); op de opdrachtregel:
`subs_cmd.rs` (`keur`).

Rond de nacht (0.39): `core::push` stuurt meldingen via ntfy (`PushConfig` uit de instellingen
onder `meldingen`, `Event` bepaalt prioriteit en of hij aan staat); de sequencer roept
`EndHooks::push` aan, de app en de opdrachtregel vullen dat in met `SettingsHooks`.
`core::settings` bewaart opstellingen onder `profielen` (`PROFILE_SECTIONS`: de secties
`optics`, `equipment` en `apparatuur`). `imaging::exposure` rekent het belichtingsadvies uit
twee bias-opnamen en een light. `imaging::livestack` is de snelle stapel; in de app draait
hij op een eigen thread (`sequence/live.rs`) en krijgt hij de lights van `seq_follow`. De
wolkenwacht zit in `sequence::engine` (`CloudTrack`, `wait_for_sky`, opties
`model::CloudGuard`). Opdrachtregel: `extra_cmd.rs` (`belichting`, `live`, `melding`,
`opstelling`).

Werkruimte in Bewerken (0.43): `imaging::pixelmath` (ontleder en uitrekenen), `imaging::retouch`
(vlekken, draaien en spiegelen), `imaging::xisf` (lezen en schrijven; `fits::read` en
`fits::read_header` sturen een `.xisf` daarheen, dus elk scherm dat een FITS opent leest ook
XISF), `imaging::icc` (sRGB-profiel, `save_png16`, `save_jpg`). `workflow::Step` heeft de
stappen `Orientatie`, `Retoucheren` en `PixelMath`; `Step::whole_image_only()` zegt welke
stappen een preview overslaat. `mask::MaskKind::Getekend` bewaart penseeltikken in
beeldcoördinaten. In de app houdt `edit/docs.rs` de open beelden bij: één `EditState` is
actief (`Shared::edit`), de rest staat geparkeerd in `Shared::edit_docs` en wisselt van plaats.
Opdrachtregel: `extra_cmd.rs` (`omzetten`, `draai`, `pixelmath`).

Eigen AI-model (0.45): `imaging::onnx` leest een ONNX-bestand met `tract-onnx` (zuiver Rust,
MIT/Apache-2.0, geen losse bibliotheek nodig), bepaalt uit de invoervorm de volgorde van de
assen en het aantal kanalen, en draait het model in overlappende tegels (`run`); het laatst
geladen model blijft in het geheugen. `workflow::Step::AiModel` gebruikt dat, met
`AiRol::Sterloos` voor de sterrenlaag van *Sterren terug*. De proefmodellen in
`crates/nachtwacht-imaging/tests/data` komen uit `tools/make_test_onnx.py`. Er zit bewust
geen model en geen download in de app.

Grote stappen rekenen parallel via `par`, een eigen hulp op `std::thread::scope` (geen
rayon) met vaste stukken, zodat de uitkomst bij elk aantal threads bit voor bit gelijk is; de
regels staan in [ontwikkelen.md](ontwikkelen.md#parallel-rekenen). Het aantal threads komt
uit *Instellingen › Prestaties*, `NACHTWACHT_THREADS` of het aantal kernen. `display` zet een
beeld met de schermstretch om naar 8 bit (parallel, met een tabel per kanaal die exact
dezelfde bytes geeft als de rekenformule), `bench` is de meting achter `nightgazer-cli
snelheid`. Stapelen leest
subs in stroken, zodat vijftig subs van 20 MP in het geheugen passen; ook met lokale
normalisatie (alleen een grof rooster per sub in het geheugen). Drizzle houdt het hele
uitvoerbeeld met gewichten in het geheugen (≈ 2,5 GB voor 2× van 20 MP in RGB) en weigert
boven 4 GB.

`workflow` beschrijft de stappen van het tabblad Bewerken als JSON (serde, `"stap": "ruis"`,
enzovoort). Dezelfde JSON draait in de app (op een verkleinde kopie voor het voorbeeld) en in
`nightgazer-cli werkstroom` (op het volle beeld). Elke stap is een `Task`: de `Step` plus een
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

## nachtwacht-devices

Eigen aansturing van de apparatuur, zonder NINA (tabblad *Apparatuur* en de CLI-commando's
`apparaten`, `richt`, `belicht`, `parkeer`, `unpark`, `focus`, `filter`).

- `lib.rs`: de traits `Device`, `Mount`, `Camera`, `Focuser`, `FilterWheel`, `Rotator` en
  `FlatPanel` (ASCOM *CoverCalibrator*), met de betekenis
  van de openbare ASCOM-interfaces, plus de gedeelde typen (`DeviceError`, `MountStatus`,
  `Exposure`, `Frame`, `CameraCaps`, ...). Hoeken: RA in uren, de rest in graden.
- `sim` (met `sky`, `render`, `frame`, `devices`): de simulator. Eén gedeelde `World` waarin
  montering, camera, focuser en filterwiel op elkaar reageren; de camera tekent echte sterren
  uit de catalogus op de plek waar de montering werkelijk heen wijst.
- `indi` (met `xml`, `devices`): een eigen client voor het INDI-protocol (XML over TCP, één
  gedeelde verbinding per server met een leesthread die alle eigenschappen bijhoudt) en de zes
  soorten apparaat op de standaardeigenschappen van INDI. `indi/fake.rs` is een nagebootste
  server voor de tests; met `NACHTWACHT_INDI_LIVE=host:poort` draaien de `live_…`-tests
  tegen een echte `indiserver` met de simulators van INDI.
- `alpaca`: de Alpaca-driver (HTTP/JSON via `ureq`, beelden als *ImageBytes*) en het zoeken
  naar servers (UDP-broadcast op poort 32227, `/management/v1/...`).
- `ioptron` (met `protocol`, `transport`, `fake`): iOptron-monteringen rechtstreeks over de
  seriële poort ("RS-232 Command Language 2014"). `protocol` is zuiver (modellen, elk veld
  ontleden en opmaken, de schatter voor de pierzijde). `transport` heeft de trait `Transport`
  (openen op een baudrate, schrijven, lezen tot `#` of een vast aantal tekens, met time-out), de
  echte `SerialTransport` (crate `serialport`), `list_ports` en `Link`: één opdracht met antwoord
  als ondeelbaar geheel. `fake` is `FakeIoptron`, een nagebootste CEM25P die het protocol byte
  voor byte volgt (ook fouten: onzin, half antwoord, stilte, te laat). Tests en de demostand
  gebruiken hem via `IoptronMount::with_transport`. Instellingen buiten de `Mount`-trait
  (geleidesnelheid, hoogtegrens, meridiaan, richtsnelheid, GPS, tijdbron, nulstand) staan op
  `IoptronControl`, een kloon die dezelfde poort deelt; de app bewaart er een bij het koppelen.
- `ascom` (met `com`, `devices`): ASCOM-drivers op Windows via COM (late binding over
  `IDispatch`). Alleen `com` (alleen op Windows gebouwd) bevat `unsafe`; de apparaatlogica in
  `devices` praat met een `Dispatch`-trait en wordt op Linux met een nep-driver getest. Elk
  `Ascom*`-apparaat heeft een eigen COM-thread (STA, met berichtenlus) die het driverobject maakt
  en opdrachten via een kanaal uitvoert; `Park` en `FindHome` lopen daar op de achtergrond.
  `list_drivers` en `platform_version` lezen het ASCOM-profiel in het register, `setup_dialog`
  opent het venster van de driver op een eigen thread en blokkeert tot het sluit (dus nooit op
  de UI-thread). Buiten Windows compileert alles en meldt `available()` `false`.
- `ptp` (met `usb` en `wpd`): PTP (Picture Transfer Protocol, ISO 15740), de taal waarin
  camera's over USB praten. `ptp.rs` legt alleen de laag tussen protocol en kabel vast: de trait
  `PtpTransport` (openen, sluiten, één opdracht met optionele datafase en antwoord, met
  time-out) en `PtpDeviceEntry` voor een gevonden camera. Twee transporten:
  - `ptp::wpd` (Windows): via *Windows Portable Devices*, met de camera-driver die Windows zelf
    meelevert; eigen PTP-opdrachten gaan met `IPortableDevice::SendCommand` en de
    MTP-uitbreidingen voor leveranciersopdrachten. Geen Canon-driver, geen libusb, geen
    vervangen driver. WPD opent de PTP-sessie zelf. Alleen `wpd/com.rs` (COM, PROPVARIANT,
    CoTaskMem) bevat `unsafe`; foutvertaling, blokrekenwerk en de eigen MTA-thread per verbinding
    (met time-out en `Cancel`) zijn platformonafhankelijk en worden op Linux getest.
  - `ptp::usb` (Linux en macOS): rechtstreeks over USB met de pure-Rust crate `nusb` (bulk-in en
    bulk-out, containers met transactienummers). Het inpakken staat los van USB (`BulkPipe`), zodat
    het zonder camera getest wordt. Op Windows is dit een stub.
- `canon` (met `pack`, `session`, `events`, `props`, `liveview`, `clock`, `codes`, `fake`):
  Canon EOS-camera's over PTP, geschreven vanaf de PTP-norm en openbaar bekende feiten over
  Canons EOS-uitbreiding (zonder SDK en zonder code van anderen). `pack` leest en schrijft
  little-endian, PTP-teksten en DeviceInfo; `session` de sessie met opnieuw proberen bij
  "bezig"; `events` de GetEvent-stroom en de eigenschappentabel; `props` ISO, sluitertijd,
  modusknop, beeldformaat, opslagbestemming en modellen; `liveview` het zoekerbeeld. Verbinden:
  sessie, `SetRemoteMode`, `SetEventMode`, alle eigenschappen ophalen, dan beeldformaat (RAW) en
  opslag (computer) zetten. Belichten met de sluitertijd van de camera (M, tot 30 s) of als bulb
  met eigen timing (RemoteReleaseOn/Off of BulbStart/BulbEnd, gekozen op wat DeviceInfo meldt;
  een eigen thread sluit op tijd), met spiegelvergrendeling als die aan staat. Daarna wachten op
  "object toegevoegd" of "verzoek tot overdracht", het CR2 in blokken ophalen (met voortgang) en
  ontcijferen met `nachtwacht_imaging::cr2`; het originele bestand gaat mee in
  `Frame::raw_file`. `CanonCamera` implementeert `Camera`; instellingen en live view buiten de
  trait staan op `CanonControl`, een kloon die dezelfde sessie deelt (elke opdracht onder één
  slot). `FakeEos` is een nagebootste 6D die het protocol volgt (eigenschappen, gebeurtenissen,
  bulb, overdracht, live view, kabel eruit); tests en de demostand gebruiken hem via de
  verborgen camera-id's `nep` en `sim` (`canon::DEMO_IDS`).
- `config`: `DriverChoice` (`geen`, `sim`, `alpaca {host, poort, nummer}`, `ioptron {poort,
  baud}`, `ascom {progid}`, `canon {id}`) zoals bewaard in `settings.json` onder `apparatuur`, en
  `open_mount`/`open_camera`/... die er een apparaat van maken. `open_mount_with_control` geeft
  bij iOptron ook de `IoptronControl` terug, `open_camera_with_control` bij een Canon de
  `CanonControl`. Een lege Canon-`id` betekent: de eerste Canon die gevonden wordt.
- `manager`: de `DeviceHub`. Elk gekoppeld apparaat draait op een eigen werkthread (`worker`):
  een trage camera-download houdt een stopopdracht voor de montering niet op. Opdrachten van de
  hub zetten alleen iets in een wachtrij en keren meteen terug; `stop` en `stop_all` gaan voor.
  Bij ontkoppelen of opruimen vervalt de wachtrij, behalve stops: die gaan nog naar het apparaat.
  De toestand lees je als goedkope kopie met `snapshot()`, het logboek met `events_since()` en
  de laatste opname met `take_frame()`. De werkthread vraagt ongeveer elke seconde de status
  (sneller tijdens bewegen en belichten), bewaakt de veiligheidsgrens (`SafetyLimits`: richten
  onder de grens geweigerd, stoppen als de montering eronder zakt) en verbindt zelf opnieuw na
  een fout, met steeds langere pauzes. Voor de CLI en later de sequencer zijn er wachtende
  varianten (`connect_and_wait`, `slew_and_wait`, `expose_and_wait`, ...) met een `CancelToken`.
- `phd2` (met `protocol`, `status`, `client`, `guider`, `launch`, `fake`): geleiden met PHD2 via
  de server van PHD2 (TCP 4400 + instantie − 1, JSON-regels met `\r\n`: JSON-RPC 2.0 voor
  opdrachten, events voor alles wat PHD2 uit zichzelf meldt). Dit is geen apparaat in de hub:
  PHD2 blijft de guider en heeft zijn eigen camera en montering. `protocol` kent alle methodes,
  events en foutcodes uit `event_server.cpp` van PHD2, de toestandsnamen en de settle-parameters.
  `status` bouwt uit de events een `GuiderStatus` (toestand, geleidestappen met RA/Dec in pixels,
  markeringen voor dither, ster kwijt en tot rust, settle-voortgang, ster, kalibratie, laatste
  melding) en rekent de RMS zoals PHD2 (spreiding per as, totaal = √(RA² + Dec²)). `client`
  (`Phd2Client`) heeft een leesthread die events verwerkt en antwoorden bij hun id terugzet, en
  een vraagthread die elke paar seconden de toestand, apparatuur, profiel, pixelschaal,
  belichting en kalibratie opvraagt (direct na verbinden en na events die de toestand
  veranderen); valt de verbinding weg, dan verbindt hij zelf opnieuw met steeds langere pauzes.
  Elke aanroep heeft een time-out; wachten op een event kan met een `CancelToken`. `guider`
  (`Guider`) zit erboven met wat een sequence nodig heeft: `start_guiding_and_wait`,
  `dither_and_wait`, `stop_and_wait`, pauzeren en hervatten, `should_dither(opnames, elke)`, en
  herstel na een verloren ster (eerst wachten of PHD2 hem zelf terugvindt, dan stoppen, lus, ster
  kiezen en opnieuw geleiden, een paar keer), alleen als Nightgazer het geleiden zelf startte.
  `GuidingSettings` is het blok `apparatuur.guiding` in `settings.json`. `launch` zoekt en start
  PHD2 op deze computer als dat gevraagd is (nooit afsluiten). `fake` (`FakePhd2`) is een
  nagebootste PHD2-server met lus, kalibratie, geleiden met ruis, dither en settle, ster kwijt
  en meldingen, met een instelbaar tempo; de tests en de demostand (`NACHTWACHT_PHD2_DEMO`)
  gebruiken hem.
- `capture`: een `Frame` als 16-bit FITS (`fits::write_u16` uit imaging) met een volledige
  header die *Stapelen* en de kleurkalibratie lezen, bestandsnamen die nooit overschrijven, een
  kleine voorvertoning en snelle statistiek (min/mediaan/max, verzadiging, sterren, FWHM, HFR).
  Heeft het frame een origineel camerabestand (`raw_file`, het CR2 van een Canon), dan bewaart
  `save_as` naar keuze (`SaveFormat`: `cr2`, `fits`, `beide`) het origineel ongewijzigd, de FITS,
  of allebei onder dezelfde naam (`raw_file_name`, `unique_stem`).

In de app (`nachtwacht-app/src/devices/`) is er één `Arc<DeviceHub>` in `Shared`, pas gemaakt
als hij nodig is. Elk beeld leest de interface alleen de snapshot; zoeken op het netwerk,
verwerken en bewaren van opnames gebeurt op een eigen thread en meldt zich via een kanaal
terug. De interface tekent alleen opnieuw als er iets verbonden is (vaker tijdens bewegen of
belichten). `mod.rs` heeft de toestand en de kop, `connect.rs` de apparaatkaarten en het
zoeken, `native.rs` de velden voor iOptron (poorten zoeken), ASCOM (drivers zoeken, het venster
van de driver) en Canon (camera's zoeken), `mount.rs`, `ioptron_panel.rs`, `camera.rs`,
`canon_panel.rs` (instellingen en live view van een Canon; keuzes in `CanonPrefs`, bewaard onder
`apparatuur.canon`) en `other.rs` (focuser, filterwiel, rotator, flatpaneel, veiligheid, simulator, logboek) de
bediening. Poorten en camera's opsommen, het register lezen, het venster van een ASCOM-driver
en elke `IoptronControl`- en `CanonControl`-aanroep (ook het lezen van de toestand en elk
zoekerbeeld, dat in de werkthread ook als JPEG ontcijferd wordt) lopen in een werkthread.
`guiding.rs` heeft de kaart *Geleiden · PHD2* (`GuidingUi` in `DevicesState`, met een eigen
`Arc<Guider>` naast de hub) en `guide_graph.rs` de geleidegrafiek. Elke PHD2-aanroep loopt op een
eigen thread en meldt zich via `DevMsg::Guide` terug; de kaart leest elk beeld alleen
`GuiderStatus`, de toestand van herstel en de lopende opdracht. Wat PHD2 meldt, komt in hetzelfde
logboek als de apparaten (bron *Geleiden*). *Alles stoppen* stopt ook het geleiden, en bij het
afsluiten van Nightgazer wordt de verbinding met PHD2 netjes verbroken (PHD2 geleidt door).

**Scherpstellen** (`focus`, met `metrics`, `bahtinov`, `vcurve`, `autofocus`, `settings` en
`synth`): de scherptemaat per opname (HFR, FWHM, donuts, contrast), het Bahtinov-masker, de
V-curve met drie passingen, de autofocusrun (`autofocus::run(hub, verzoek, afbreken,
voortgang)`, blokkerend, alleen via de openbare API van de hub), de instellingen
(`apparatuur.scherpstellen`) en de geschiedenis met de temperatuurhelling
(`<gegevensmap>/scherpstellen-historie.json`; een eigen bestand omdat de app `settings.json` als
geheel bewaart). Het staat in devices omdat de autofocus de focuser en de camera bestuurt en de
maat alleen imaging nodig heeft; zo kunnen app, CLI en sequencer erbij zonder een nieuwe crate.
`synth` tekent testbeelden (Gauss, donut, Bahtinov-strepen) voor de tests. De simulator kan
onscherpe sterren als donut tekenen (`realistic_defocus`, met obstructie), met speling in de
focuser en een temperatuurafhankelijke beste stand, en strepen van een Bahtinov-masker op de
helderste stilstaande sterren (`SimConfig::bahtinov`). Uitleg en bronnen: zie
[algoritmen.md](algoritmen.md#scherpstellen).

**Een driver toevoegen** (zoals de Canon-driver gedaan is):

1. Maak een module met een type per apparaat dat `Device` en de trait van die soort
   implementeert. Houd je aan de afspraken bovenaan `lib.rs`: elke aanroep blokkeert kort,
   `slew_to`, `start_exposure` en dergelijke starten alleen, voortgang komt uit `status()`, en
   fouten worden een `DeviceError` met een tekst voor de gebruiker.
2. Voeg een variant toe aan `DriverChoice` en een tak aan `open_*` in `config.rs`. De hub, de
   veiligheid, het logboek en het opnieuw verbinden werken dan vanzelf.
3. Zet de keuze in de interface (`Driver` en de velden in `devices/connect.rs`, eigen velden
   zoals in `devices/native.rs`) en in `nachtwacht-cli/src/devices_cmd.rs`.
4. Test tegen de simulator of een nep-server, zoals `alpaca/tests.rs` doet.

## nachtwacht-solve

De eigen plate solver (werkwijze en bronnen: [algoritmen.md](algoritmen.md#plate-solving)),
met daarbovenop de oplosdienst, het centreren en de meetkunde van het kadreren.

**Waarom hier en niet in devices.** `nachtwacht-solve` gebruikt `nachtwacht-devices` al
(`Frame`, `CancelToken`, `DeviceHub`); een dienst in devices die de solver aanroept zou een
kring maken. De richting is dus `devices ← solve ← app/cli`: devices weet niets van oplossen,
solve bestuurt apparaten alleen via de openbare API van `DeviceHub` (`slew_and_wait`,
`sync_and_wait`, `expose_and_wait`, `snapshot`, `log`), net als de app en de CLI.

- `solver`: `solve(&StarField, &Hints, &dyn StarCatalog, &SolveOptions) -> Result<Solution,
  SolveError>`. `StarField` is een lijst `ImageStar { x, y, flux }` (pixels, y omlaag) met de
  beeldmaat; `Hints` heeft een optionele `PositionHint { ra_deg, dec_deg, radius_deg }` (J2000)
  en `ScaleHint { arcsec_per_px, tolerance }` (`ScaleHint::from_optics(mm, µm, binning)`).
  `SolveOptions`: `max_stars`, `timeout`, `blind_fallback`, `downsample`, `epoch_year`,
  `threads`, `cancel: CancelToken` (die van `devices::manager`) en `progress`. `Solution` geeft
  de `Wcs`, het midden (J2000), schaal, draaiing (positiehoek van "boven", van noord via oost),
  `mirrored`, veldgrootte, gekoppelde sterren, rms in boogseconden, tijd, `blind` en het aantal
  vakken; plus `offset_to(ra, dec)`, `center_jnow(t)` en `fits_cards()`.
- `prepare`: `solve_frame(&Frame, …)` en `solve_image(&Image, Option<&Header>, …)`: Bayer als
  superpixels, verkleinen, sterren zoeken (ook verzadigde), epoche uit de opname.
- `catalog`: de trait `StarCatalog` (`stars_in_cone(_at)`, `faintest_mag`, `name`), met
  `SimCatalog` (de hemel van de simulator, voor tests en de demostand) en `MemoryCatalog`.
- `catfile`: het binaire catalogusbestand (`.ngsc`, indeling in de moduledocumentatie): `CatalogFile::open`
  leest de index en daarna per vraag alleen de cellen die hij nodig heeft (kleine cache, veilig
  vanuit meerdere threads); `write_catalog` voor tests.
- `download`: het bestand staat niet in git maar bij de release `sterrencatalogus-1` van deze
  repository (`CATALOG_URL`, `CATALOG_SHA256`, `CATALOG_SIZE`). `ensure_catalog(progress,
  cancel)` downloadt naar `<gegevensmap>/catalogus/nightgazer-sterren-1.ngsc`: eerst naar
  `.part` (een onderbroken download gaat verder met HTTP Range), dan grootte en SHA-256
  controleren en in één keer hernoemen. `NACHTWACHT_STERRENCATALOGUS` wijst naar een eigen
  bestand (tests, ontwikkelen).
- `wcs`: `Wcs` (TAN; `pixel_to_sky`, `sky_to_pixel`, `scale_arcsec`, `rotation_deg`,
  `mirrored`, `from_header`, `write_to`), `Tangent` (gnomonisch en stereografisch) en
  `copy_fits_with_cards` (kopie van een FITS met nieuwe WCS, beeldgegevens ongewijzigd).
- `coords`: `j2000_to_jnow`, `jnow_to_j2000`, `precess_mean`, `separation_deg`,
  `position_angle_deg` en `offset` (oost/noord in boogseconden).

- `service`: `SolveService` (één per catalogus, `Arc<dyn StarCatalog>`) met `solve_frame` en
  `solve_current(hub, frame, optics, settings, opts)`. Die neemt de positie van de montering
  op het moment van de opname (`mount_j2000`: JNow → J2000) als zoekhint en de schaal uit
  `OpticsHint` (brandpuntsafstand uit de instellingen, pixelgrootte van de camera of de
  instellingen, binning uit het beeld). Het resultaat is een `SolveRecord` (oplossing, positie
  van de montering, afwijking, gemeten en ingestelde brandpuntsafstand, sterren voor de overlay,
  bewaard bestand) en komt in de geschiedenis (laatste 50). `SolveSettings` (zoekstraal,
  tijdslimiet, blind, verkleinen, schaaltolerantie, oplosopname, tolerantie, pogingen,
  methode, wachttijd, sync-grens) staat in `settings.json` onder `apparatuur.platesolve`.
  `check_sync` / `sync_to` bewaken een sync: `SyncRefusal` (geen montering, geparkeerd, kan
  niet, beweegt, PHD2 geleidt, bewogen sinds de opname, te ver; alleen *te ver* is te
  bevestigen).
- `centre`: `centre_on_target_and_wait(hub, service, (ra, dec), CentreOptions, cancel) ->
  CentreReport`. Stopt PHD2 (als `CentreOptions::guider` geleidt), richt, en herhaalt wachten →
  belichten → oplossen → bijsturen (`CentreMethod::Sync`: sync en opnieuw richten;
  `Offset`: richten naar doel + afwijking, `offset_aim`) tot binnen de tolerantie of de
  pogingen op zijn. Elke stap gaat als `CentreStep` naar `on_step` en naar het logboek van de
  hub; het rapport heeft de uitkomst, alle pogingen (afstand, draaiing, rekentijd) en stappen.
  Afbreken via de `CancelToken` stopt ook de lopende belichting en beweging.
- `framing`: `Framing` (midden, draaiing, beeldveld, kolommen × rijen, overlap) met
  `panel_centres`, `panel_corners`, `total_size` en `contains`; `View` (stereografische kaart,
  noord boven, oost links) met `to_screen`/`to_sky`; `drag_frame`, `rotate_frame`,
  `rotation_advice` (kortste draaiing, 180° is hetzelfde kader) en `known_position_angle`
  (positiehoeken van een handvol grote stelsels; OpenNGC heeft die niet).
- `polar`: de pooluitlijning in drie punten. `math` is het rekenwerk zonder apparaten
  (`PolarSite` met de refractie, `PolarFrame`/`Attitude` voor een opgeloste opname als stand,
  `fit_axis` met onzekerheid, `PolarError` met `alt_turn`/`az_turn`, `LiveRef::update` voor het
  bijstellen, de stelsels en de passing); `run` heeft `plan_points` (de drie punten vooraf, met de veiligheidscontrole) en `PolarRun::start(hub, service,
  PolarOptions)`, één thread met de fasen *controleren → richten/vragen → belichten → oplossen*
  (per punt), *meten*, (met `pause_after_measure` wachten op *Bijstellen* of *Klaar*), *bijstellen*
  en *klaar*; `snapshot()`, `answer()`, `adjust()`, `finish()`, `cancel()`. Afbreken stopt
  belichting en beweging en zet het volgen terug. `history` bewaart de uitkomsten in
  `<gegevensmap>/pooluitlijning-historie.json` (laatste 200). Tests: `tests/polar_math.rs` (synthetische
  hemel, nauwkeurigheid) en `tests/polar_run.rs` (hele keten tegen de simulator met een vaste
  klok). De simulator kan een poolfout en refractie nabootsen (`World::set_polar_error_arcmin`,
  `set_refraction`).

Foutmeldingen (`SolveError`) zijn Nederlands met `tr!`. De crate wordt in de dev-build met
`opt-level = 2` gebouwd (zie `rust/Cargo.toml`), anders duren de tests minuten.

## nachtwacht-sequence

De sequencer: draait een nachtplan (`.ngseq`) van schemering tot dageraad zonder dat er
iemand bij hoeft. Het bestandsformaat staat in [sequencer.md](sequencer.md).

**Plaats in de werkruimte.** `nachtwacht-sequence` gebruikt `devices` (hub, PHD2, opslaan),
`solve` (centreren, driftcontrole), `imaging` (automatische verwerking, framestatistiek) en
`core` (efemeriden, instellingen, weer, mail). Het bestuurt apparaten alleen via de openbare
API van `DeviceHub` en `Guider`, net als de app en de CLI. Niets in devices of solve weet van
de sequencer. De app (later) en de CLI zijn de enige gebruikers.

- `model`: het plan (`NightPlan` met `StartConditions`, `TargetBlock`s en `EndActions`, plus
  `PlanOptions` voor meridian flip, veiligheid en foutbeleid), JSON met Nederlandse sleutels,
  `versie` en `migrate`. `NightPlan::builder` voor code, `load`/`save` (atomisch),
  `fingerprint` (de vorm van het plan, voor het checkpoint), `plans_dir`, `list_plans`,
  `target_from_framing` (een bewaarde kadrering met panelen als doel).
- `sky`: `Site` (plaats, balkonhorizon, veiligheidsgrens), `NightTimes` (zonsondergang, alle
  schemeringen, zonsopkomst, kloktijden in plaatselijke tijd), `check`/`first_ok`/`last_ok`
  (voorwaarden: tijd, hoogte, horizon, uurhoek, maan) en `flip_time`. Rekent met de
  efemeriden uit core; getest tegen de PyEphem-waarden van `core/tests/fixtures/parity.json`.
- `planner`: `analyse` geeft per blok het venster, wat er gepland past, de meridiaan en de
  flip, schijfruimte en `Issue`s (fout, waarschuwing, info; Nederlands). `suggest_order` en
  `apply_suggestion` zetten de doelen op volgorde van ondergaan; `describe` maakt er tekst
  van.
- `engine`: `Engine::start(plan, Rig, StartOptions)` start één thread met de toestandsmachine
  (hieronder). De interface leest `snapshot()` (goedkoop, onder één slot) en
  `events_since(seq)`, en bedient met `pause`, `resume`, `stop_after_frame`, `stop_now`,
  `skip_target` en `confirm(prompt, ja/nee)`. Alles gaat ook naar het logboek
  `sequentie-logboek.txt` in de nachtmap.
- `checkpoint`: `sequentie-voortgang.json` in de nachtmap, na elke opname atomisch herschreven
  (tijdelijk bestand, `sync_all`, hernoemen). Na een crash of stroomstoring gaat `start` met
  hetzelfde plan verder waar hij was; bestanden die al op schijf stonden maar nog niet in het
  checkpoint (stroom weg tussen bewaren en checkpoint) tellen mee.
- `clock`: `NightClock` (`SystemClock`, en `SimNightClock` die de simulatorwereld laat
  springen) en `free_bytes` (statvfs / `GetDiskFreeSpaceExW`).
- `hooks`: `EndHooks` voor de automatische verwerking en de mail (`SettingsHooks` zoals
  *Automatisch*; `RecordingHooks` voor tests en proefdraaien).
- `engine_panel.rs`: het flatpaneel in de nacht (lamp aan voor flats, klep dicht voor darks en
  bias, weer vrij voor lights); het draaien naar de camerahoek met de rotator staat bij het
  centreren in `engine.rs` (`rotate_camera`).
- `engine_af.rs`: scherpstellen in de nacht (`PlanOptions::autofocus`, sleutel
  `scherpstellen`): de triggers (begin van een doel, na een flip, elke N lights of minuten,
  temperatuur, stijgende HFR), de run zelf via `focus::autofocus::run` (met live V-curve in
  `Snapshot::autofocus`, de runs van de nacht in `autofocus_runs`), de geschiedenis, het
  foutbeleid, en bijstellen voor de temperatuur tussen opnames. Zonder motorfocuser een vraag
  aan de gebruiker (bemand) of een melding (onbemand).
- `simulate`: `SimRig` (simulatorwereld met versnelde klok, nagebootste PHD2, simulatorhemel
  om te centreren) en `dry_run(plan, opties, bij_elke_gebeurtenis)`: een hele nacht in een
  paar seconden.

**Toestandsmachine.** Eén thread; elke stap kan afgebroken worden (een `CancelToken` die
`stop_now` en `skip_target` afbreken) en tussen twee opnames wordt gekeken of er gepauzeerd
of gestopt moet worden.

```
Starting ──> WaitingForStart ──(begin van de nacht)──> per blok, per veld (paneel):
   WaitingForTarget (startvoorwaarden; kan vannacht niet meer → blok klaar)
   ──> Slewing (ontparkeren, richten) ──> Centring ──> (Autofocus) ──> StartingGuiding
   ──> lus:  tussen opnames: bediening (pauze → Paused, stop, overslaan)
             · veiligheid (schijf, accu, verbinding kwijt → wachten, volgen gestopt)
             · einde van de nacht, stopvoorwaarden (nu en aan het eind van de volgende
               opname), max. integratie, volgend doel kan
             · flip nodig? → WaitingForFlip ──> Flipping (geleiden stoppen, richten,
               pierzijde controleren, centreren, kalibratie omdraaien, geleiden starten)
             · geleiden kwijt? → Recovering
             · dither nodig? → Dithering        · driftcontrole? → DriftCheck
             · autofocus nodig? → Autofocus     · temperatuur → focus bijstellen
             ──> Exposing ──> opslaan, meten (HFR, sterren, achtergrond, RMS uit PHD2)
                  slecht (geleiden weg, niet tot rust, RMS te hoog) → naar .afgekeurd en over
             ──> checkpoint
   blok klaar (aantal gehaald, venster dicht, overgeslagen) ──> volgend blok
──> EndActions: geleiden stoppen, parkeren, darks (vraag om af te dekken → WaitingForUser),
    camera opwarmen, verwerken, melding mailen ──> Finished(Completed | Stopped | Aborted | Failed)
```

Een mislukte stap volgt het foutbeleid van het plan: zo vaak opnieuw, daarna doorgaan, doel
overslaan of de nacht stoppen (parkeren). Na `stop_now` alleen de veilige eindacties
(geleiden stoppen, parkeren, camera); nog een `stop_now` breekt ook die af.

**Testen.** De tests in `tests/` draaien hele nachten tegen de simulator met een versnelde,
springende klok (een nacht in een paar seconden): flip, dither, geleiden kwijt, horizon,
dageraad, pauze/stoppen, hervatten na een crash, accu, schijfruimte en het foutbeleid.
`tests/plan.rs` test het bestand, de migratie, het checkpoint en de hemelberekeningen.

**Flats-assistent** (`flats.rs`): `find_exposure(hub, opts, start, cancel, on_try)` zoekt de
belichting (niveau per kanaal, sluitertijdentabel van de camera); `FlatRun::start(hub,
FlatOptions)` is de hele reeks in één thread (zoeken, flats met controle, vraag om af te
dekken, bias of dark-flats) met `snapshot()`, `answer()`, `cancel()`. De app (kaart *Flats*),
de CLI (`flats`) en de engine (een flat-set met `automatisch`) gebruiken hem; de engine bewaart
de gevonden tijd per set voor de rest van de nacht. De simulator heeft een flat-veld
(`SimFlat`: helderheid, kleur, vignettering, stof, verandering per seconde voor de schemering).
Tests: `tests/flats.rs` en `tests/flats_engine.rs`.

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

Plate solving zit in `devices/platesolve.rs` (de kaart, de overlay op de camerakaart, de
demostand); het werk draait via `dev_spawn` in een thread en komt terug als
`DevMsg::Solve(SolveMsg)`. Het tabblad *Kadreren* is `framing_page.rs`: de sterren voor de kaart
worden in een thread uit het catalogusbestand gelezen (`CatalogFile`, alleen het stuk hemel en
de magnitude die bij de zoom passen); de kaart zelf tekent egui.

Scherpstellen zit in `devices/focus.rs`: de kaart *Scherpstellen* (de hulp: een werkthread
met `expose_and_wait` op een uitsnede rond de ster, of het zoekerbeeld van een Canon dat
`canon_msg` doorgeeft; wat de thread leest staat in een `Arc<Mutex<AidCfg>>` zodat een klik op
een andere ster direct meetelt), de knop in de focuserkaart en de kaart *Autofocus* (een thread
met `focus::autofocus::run`; voortgang als `DevMsg::Focus(FocusMsg::Af)`). Zolang de hulp of
de autofocus de camera gebruikt, bewaart de camerakaart geen opnames en start hij geen eigen
belichting. `vcurve_plot` wordt ook door de nachtweergave van de sequentie gebruikt. Wat er
gemeten wordt, gaat ook naar de telefoonpagina (`phone::FocusView`).

Het tabblad *Pooluitlijning* is `polar_page.rs` (de stappen, de roos, de geschiedenis en de
handmatige hulp); de meting draait als `PolarRun` uit `nachtwacht-solve` en `polar_tick` leest
elke frame de `snapshot()`. De kaart *Flats* is `devices/flats.rs` (een `FlatRun` uit
`nachtwacht-sequence`). De NINA-koppeling is optioneel: `Settings::nina_enabled()` (sleutel
`nina.enabled`; bij een bestaand `settings.json` met een `nina`-sectie zonder die sleutel wordt
hij bij het laden op `true` gezet, anders standaard `false`) verbergt het tabblad, de chip, de
knoppen op *Doelen* en het bevragen van NINA.

Het tabblad *Sequentie* is `sequence/`: `mod.rs` (toestand, de engine starten en volgen via
`snapshot()` en `events_since`, plannen laden en bewaren, de demo's), `editor.rs` (het plan:
doelen, sets, voorwaarden, eindacties en de opties, ook *Scherpstellen*), `check.rs` (controle,
tijdlijn en proefdraaien in een thread) en `run.rs` (de nacht: status, bediening, laatste opname,
grafieken, autofocus met V-curve, per doel, logboek en de afsluitvragen).

Uiterlijk: `theme.rs` bevat de kleuren (uit de huisstijl van nightgazer.space), de rode modus,
de lettertypen (Inter, JetBrains Mono) en de vormen; `widgets.rs` de gedeelde onderdelen
(kaart, sectiekop, KPI, nachtring, grafieken); `sky_art.rs` de getekende hemel en `dome.rs` de
koepel met de nachtklok. UI-wijzigingen gaan langs een designkeuring: kleuren door
`validate_palette.js` van de dataviz-skill, statuskleuren niet voor identiteit, tekst in
tekstkleuren, legenda of directe labels, geen overlap, en schermafbeeldingen in normale en
rode modus.

### Oefenmodus

De oefenmodus is de gewone app op een andere wereld, geen apart scherm met nepknoppen. Vier dingen
wisselen:

- **Klok** (`core::clock`): alles vraagt de tijd aan `clock::now()`. In de oefenmodus begint die op een
  gekozen moment en loopt 1×, 10× of 60×. Gebruik in app, devices, solve en sequence nooit `Utc::now()`
  voor de nacht zelf.
- **Map** (`core::settings::user_dir`): instellingen, plannen en geschiedenis staan in
  `<gegevensmap>/oefenen`. `data_dir` blijft de echte map, voor wat gedeeld mag worden (sterrencatalogus,
  hemelfoto).
- **Hemel** (`solve::practice::PracticeSky`): vult de simulator met sterren uit de catalogus en nevels uit
  de DSS2-tegels (de sterren eruit gefilterd), of met getekende objecten zonder internet.
- **`Shared`** (`app::practice`): `begin` bewaart de echte `Shared` en maakt een nieuwe met
  oefeninstellingen; `end` zet de echte terug en de wereld op nul. Drivers buiten de simulator worden
  geweigerd.

`practice/route.rs` leidt uit de toestand van de opstelling af of een stap klaar is, `practice/page.rs`
tekent het tabblad en de strook, `practice/scope.rs` de virtuele telescoop. PHD2 is `FakePhd2` op een vrije
poort, via `sim::guide::GuideLink` gekoppeld aan de poolfout en de periodieke fout van de simulator.

## nightgazer-cli

Eén `main.rs` die de argumenten leest en de functies uit core en imaging aanroept (de apparaatcommando's staan in `devices_cmd.rs`, het geleiden met PHD2 in `guiding_cmd.rs`, plate solving en de sterrencatalogus in `solve_cmd.rs`, de sequencer in `sequence_cmd.rs`, scherpte meten en autofocus in `focus_cmd.rs`, de flats-assistent in `flats_cmd.rs`). Geen
venster, dus ook bruikbaar op een server of vanuit NINA's *External Script*.
