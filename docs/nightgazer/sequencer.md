# Sequencer: het nachtplan (`.ngseq`)

Ontwerpnotitie bij de crate `nachtwacht-sequence` (zie [architectuur.md](architectuur.md#nachtwacht-sequence)).
Hier staat de indeling van een nachtplan, wat elke sleutel doet, de standaardwaarden en
waarom die zo gekozen zijn. Bedienen vanaf de opdrachtregel: [cli.md](cli.md#een-hele-nacht-met-de-sequencer).

## Uitgangspunten

- **Eén bestand per plan, gewone JSON.** Te lezen en te wijzigen met een teksteditor, te
  delen, in git te zetten. Sleutels in het Nederlands, zoals in `settings.json`.
- **Alles heeft een standaard.** Een plan met alleen een doel en een opnameset is geldig;
  wat ontbreekt, krijgt de waarde uit de tabellen hieronder. Bewaren schrijft het hele plan
  uit (behalve lege optionele velden), zodat je ziet wat er geldt.
- **Versie in het bestand.** `versie` zegt welke indeling het is. Een oudere indeling wordt
  bij het lezen omgezet (`migrate`); een nieuwere weigert Nightgazer met de vraag om bij te
  werken, in plaats van velden stilletjes te negeren.
- **Plan en voortgang los.** Het plan zegt wat er moet gebeuren; wat er vannacht al gedaan is,
  staat in `sequentie-voortgang.json` in de nachtmap. Hetzelfde plan kun je dus elke nacht
  opnieuw draaien.

Plannen staan standaard in `<gegevensmap>/sequenties/*.ngseq`.

## Voorbeeld

```json
{
  "versie": 1,
  "naam": "Winter",
  "notitie": "M42 kort en lang, daarna de Rozet als het hoog genoeg staat",
  "start": {
    "niet_voor": { "ten_opzichte_van": "astronomische_schemering" },
    "einde_nacht": { "ten_opzichte_van": "astronomische_dageraad", "minuten": -15 },
    "max_wachten_min": 720
  },
  "blokken": [
    {
      "doel": { "naam": "M42", "ra_uur": 5.588, "dec_graden": -5.39 },
      "start": { "min_hoogte": 25, "boven_horizon": true },
      "stop": { "tot": { "ten_opzichte_van": "klok", "klok": "23:30" }, "boven_horizon": true },
      "sets": [
        { "soort": "light", "belichting_s": 180, "iso": 800, "aantal": 30 },
        { "soort": "light", "belichting_s": 10, "iso": 800, "aantal": 20 }
      ],
      "opties": { "dither_elke": 2, "volgorde": "om_de_beurt" }
    },
    {
      "doel": { "naam": "NGC 2244", "ra_uur": 6.53, "dec_graden": 4.95, "kadrering": "NGC 2244", "camerahoek": 90 },
      "start": { "uurhoek": { "van_uur": -3, "tot_uur": 4 }, "maan": { "regel": "afstand", "min_graden": 40 } },
      "stop": { "max_integratie_min": 150 },
      "sets": [ { "soort": "light", "belichting_s": 300, "iso": 1600, "aantal": 40 } ],
      "opties": { "herhalen": true, "drift": { "elke_opnames": 10, "max_boogsec": 60 } }
    }
  ],
  "einde": {
    "geleiden_stoppen": true,
    "parkeren": true,
    "darks": { "per_combinatie": 20, "bias": 30 },
    "verwerken": true,
    "melding_mailen": true
  },
  "opties": {
    "onbemand": false,
    "utc_verschil_min": 60,
    "meridian_flip": { "minuten_na_meridiaan": 5 }
  }
}
```

## Tijdstippen

Een tijdstip (`niet_voor`, `einde_nacht`, `vanaf`, `tot`) is een object:

| Sleutel | Waarde |
|---|---|
| `ten_opzichte_van` | `klok`, `zonsondergang`, `burgerlijke_schemering`, `nautische_schemering`, `astronomische_schemering`, `astronomische_dageraad`, `nautische_dageraad`, `burgerlijke_dageraad`, `zonsopkomst` |
| `klok` | `"UU:MM"` bij `klok`; plaatselijke tijd (`utc_verschil_min`, anders de klok van de computer). Voor 12:00 = de ochtend na de avond van het plan |
| `minuten` | erbij (negatief = ervoor) |

Komt een schemering vannacht niet (zomer: nooit astronomisch donker), dan geldt de
dichtstbijzijnde die wel komt, anders zonsondergang of -opkomst. `controleer` waarschuwt.

## Start (`start`)

| Sleutel | Standaard | |
|---|---|---|
| `niet_voor` | astronomische schemering | eerder beginnen kan (bijvoorbeeld flats of een heldere planeet) |
| `einde_nacht` | astronomische dageraad | daarna geen nieuwe lights; een opname die erover zou gaan, begint niet meer |
| `max_wachten_min` | 720 | start je het plan 's middags, dan wacht hij tot het begin; langer dan dit: niet starten |

## Blokken (`blokken`)

Elk blok is één doel met zijn opnamesets, voorwaarden en opties. De blokken lopen in
volgorde. Een blok dat (nog) niet kan, wacht; kan het vannacht niet meer, dan is het klaar en
komt het volgende. `aan: false` slaat een blok over zonder het te wissen.

**Doel (`doel`).** `naam`, `ra_uur` en `dec_graden` (J2000, het midden). Optioneel `kadrering`
(naam van een kadrering uit de app, ter informatie), `camerahoek` (zonder rotator meldt de
sequencer na het centreren hoeveel je zou moeten draaien) en `panelen` (een mozaïek: lijst
`{naam, ra_uur, dec_graden}`; elk paneel krijgt alle sets, in volgorde).

**Opnamesets (`sets`).**

| Sleutel | Standaard | |
|---|---|---|
| `soort` | `light` | `light`, `dark`, `bias`, `flat`. Bij flats vraagt hij eerst om het flatpaneel, tenzij er een flatpaneel verbonden is: zie [Flatpaneel en rotator](#flatpaneel-en-rotator) |
| `belichting_s` | 120 | langer dan 30 s op een Canon: bulb (`controleer` herinnert aan de modusknop) |
| `automatisch` | false | alleen bij `flat`: na de vraag om het flatpaneel zoekt de flats-assistent zelf de belichting (helderste kanaal ≈ 45 %); de gevonden tijd geldt voor de rest van de nacht voor deze set. De map heet dan `FLAT_auto_ISO800`. Uit (of weggelaten): de vaste `belichting_s`, zoals vroeger |
| `iso` / `gain` / `offset` | ISO 800 | ISO wordt de juiste stand van de camera; `gain` voor astrocamera's |
| `aantal` | 20 | per ronde |
| `binning` | 1 | |
| `filter` | – | naam van het filter. Met een verbonden filterwiel draait de sequencer het filter voor de camera en stelt hij de focus bij met het verschil in focusoffset; zonder wiel gaat alleen de naam de header en de mapnaam in. `H-alpha` en `Ha` zijn hetzelfde filter. Zit het filter niet in het wiel, dan wordt alleen die set overgeslagen |
| `opslaan` | `fits` | `fits`, `cr2` of `beide`. FITS omdat alleen daarin het doel (`OBJECT`) staat en de automatische verwerking per doel stapelt. Bij `beide` staat het FITS in de map van de set en het originele CR2 in de submap `.origineel/` (die slaat het stapelen over, zodat elke opname één keer telt). Een nieuwe set in de app of met `sequentie nieuw` krijgt bij een Canon `beide`, anders `fits`; alleen `cr2` geeft bij meer doelen met *verwerken* een waarschuwing in de controle |
| `aan` | true | |

De map van een set is `<nachtmap>/<doel>/<label>/`, bijvoorbeeld
`2026-01-15/M42/LIGHT_180s_ISO800/`.

**Voorwaarden (`start` en `stop`).** Dezelfde velden; als startvoorwaarde moeten ze allemaal
gelden voor het blok begint, als stopvoorwaarde stopt het blok zodra één niet meer geldt. Een
stopvoorwaarde wordt ook getoetst voor het *eind* van de volgende opname: een opname die
achter de muur zou eindigen, begint niet.

| Sleutel | |
|---|---|
| `vanaf`, `tot` | tijdstippen (zie boven) |
| `min_hoogte` | graden; anders `opties.min_hoogte` (20°). De veiligheidsgrens van de montering geldt altijd |
| `boven_horizon` | standaard `true`: de balkonhorizon uit de instellingen telt mee |
| `uurhoek` | `{van_uur, tot_uur}`, negatief = oost van de meridiaan |
| `maan` | `{"regel": "onder"}`, `{"regel": "op"}` of `{"regel": "afstand", "min_graden": 40}` |
| `max_rondes`, `max_integratie_min` | tellers (vooral als stopvoorwaarde) |
| `project_uren` | stopvoorwaarde: stoppen zodra dit doel **over alle nachten samen** zoveel uur belichting heeft. De lights van eerdere nachten in de uitvoermap (zelfde `OBJECT`, bij een mozaïek alle panelen samen) tellen mee; nachten die je bij *Projecten* hebt uitgezet niet. Is het totaal al gehaald, dan wordt het blok overgeslagen. De controle meldt hoeveel er al is en hoeveel er vannacht nog bij kan |
| `tot_volgend_doel` | stoppen zodra het volgende blok kan beginnen |

**Opties (`opties`).**

| Sleutel | Standaard | Waarom |
|---|---|---|
| `richten`, `centreren`, `geleiden` | aan | de gewone werkwijze; centreren vraagt de sterrencatalogus, geleiden PHD2 |
| `dither_elke` | leeg = zoals bij *Apparatuur › Geleiden* (`dither_elke`, standaard 1) | één plek om het in te stellen; 0 = nooit |
| `centreren_na_flip` | aan | na een flip staat het doel zelden precies goed |
| `drift` | uit | `{elke_opnames, max_boogsec}`: plate solve van de laatste opname, opnieuw centreren als hij te ver verschoven is |
| `slechte_opnames_overdoen` | aan | geleiden weggevallen, niet tot rust na een dither of RMS boven `max_rms_boogsec`: opnieuw. De slechte gaat naar `.afgekeurd/` (de stapelaar slaat mappen met een punt over) |
| `max_overdoen` | 5 | een blok dat blijft mislukken mag de nacht niet opeten |
| `volgorde` | `na_elkaar` | `om_de_beurt`: één opname per set (HDR, filters) |
| `herhalen` | uit | aan: de sets blijven rondgaan tot een stopvoorwaarde geldt |

## Eindacties (`einde`)

| Sleutel | Standaard | |
|---|---|---|
| `geleiden_stoppen` | aan | ook altijd bij afbreken |
| `parkeren` | aan | ook altijd bij afbreken (veiligheid) |
| `camera` | `{"actie": "niets"}` | `opwarmen`: koeling uit (gekoelde camera) |
| `darks` | geen | zie hieronder |
| `verwerken` | uit | de automatische verwerking zoals *Automatisch* (stapelen per doel, afwerken, mailen) |
| `melding_mailen` | uit | een korte mail met hoe de nacht ging |

Geleiden stoppen, parkeren en de camera gebeuren elke keer dat de nacht eindigt, ook na
hervatten. Darks, verwerken en de melding gebeuren hoogstens één keer per nacht.

**Darks (`darks`).** Voor een ongekoelde DSLR zijn darks bij dezelfde temperatuur als de
lights het beste, dus direct na de lights.

| Sleutel | Standaard | |
|---|---|---|
| `zelfde_als_lights` | aan | per combinatie belichting + ISO van de lights van vannacht |
| `per_combinatie` | 20 | |
| `bias` | 0 | per ISO, kortste sluitertijd |
| `extra` | – | eigen sets |
| `afdekken_vragen` | aan | eerst bevestigen dat de telescoop afgedekt is |
| `onbemand` | `overslaan` | of `toch_maken` (een dop die vanzelf dichtgaat). Darks met licht erin zijn erger dan geen darks |
| `max_wachten_min` | 30 | zonder antwoord: overslaan |

## Algemene opties (`opties`)

| Sleutel | Standaard | Waarom |
|---|---|---|
| `uitvoermap` | leeg = de map van *Automatisch*, anders `<gegevensmap>/opnames` | dan vindt de automatische verwerking de nacht vanzelf |
| `onbemand` | uit | aan: vragen (afdekken, flatpaneel) worden overgeslagen |
| `utc_verschil_min` | leeg = klok van de computer | |
| `min_hoogte` | 20 | onder 20° is de lucht te dik en te licht voor diepe opnames |
| `max_rms_boogsec` | leeg | grens voor "slechte opname" op de RMS van PHD2 |

**Meridian flip (`meridian_flip`).**

| Sleutel | Standaard | Waarom |
|---|---|---|
| `aan` | aan | Duitse montering |
| `minuten_na_meridiaan` | 5 | net voorbij de meridiaan, zodat de montering zeker aan de andere kant uitkomt; ruim binnen de grens |
| `grens_montering_min` | 15 | voorzichtig gekozen: hoe ver een montering na de meridiaan doorvolgt, verschilt per montering en instelling (de simulator volgt een uur door). Zet hier wat jouw montering doet; `controleer` weigert een flip op of na die grens |
| `max_wachten_min` | 10 | liever kort wachten dan een opname afbreken; is een opname langer, dan wacht hij langer (en zegt dat) |
| `phd2_draait_zelf` | uit | of PHD2 de kalibratie zelf omdraait, hangt af van de driver (die moet de pierzijde aan PHD2 melden); uit = de sequencer vraagt PHD2 er na de flip om, wat ook goed gaat als PHD2 het al deed |
| `centreren` | aan | |
| `pierzijde_controleren` | aan | als de montering de pierzijde meldt: niet geflipt is een fout |
| `wachten_na_flip_s` | 5 | trillingen uitdempen |
| `bij_mislukken` | `parkeren_en_stoppen` | veilig: geen montering die tegen de pier loopt; of `doel_overslaan` |

**Veiligheid (`veiligheid`).** Acties: `melden`, `pauzeren`, `stoppen` (stoppen = eindacties,
dus parkeren).

| Sleutel | Standaard | Waarom |
|---|---|---|
| `min_vrij_gb`, `schijf_vol` | 5, `stoppen` | ruimte voor ruim honderd 16-bit FITS-opnames van een 6D, en voor de verwerking daarna; liever netjes stoppen dan halve bestanden |
| `accu_waarschuwen_pct` | 30 | tijd genoeg om de accu te wisselen voor het misgaat (kou haalt een accu snel leeg) |
| `accu_stoppen_pct`, `accu_leeg` | 15, `stoppen` | nog genoeg voor de lopende opname en parkeren |
| `volgen_gestopt` | `stoppen` | eerst zet de sequencer het volgen één keer zelf weer aan |
| `apparaat_wachten_min`, `apparaat_kwijt` | 5, `stoppen` | de hub verbindt zelf opnieuw; een losse USB-stekker is meestal binnen een minuut terug |

**Foutbeleid (`fouten`).** Per soort stap `{opnieuw: N, daarna: doorgaan|doel_overslaan|nacht_stoppen}`:

| Stap | Standaard | Waarom |
|---|---|---|
| `richten` | 2, `doel_overslaan` | zonder richten heeft het doel geen zin |
| `centreren` | 1, `doorgaan` | een paar boogminuten ernaast is beter dan geen opnames |
| `geleiden` | 2, `doel_overslaan` | lange opnames zonder geleiden geven op de meeste lichte monteringen strepen; `doorgaan` neemt ongeleid op |
| `belichten` | 3, `doel_overslaan` | een camera die blijft weigeren |
| `opslaan` | 1, `nacht_stoppen` | opslaan mislukt bijna altijd door een volle of losgekoppelde schijf |
| `ditheren` | 1, `doorgaan` | een gemiste dither kost weinig |

**Scherpstellen (`scherpstellen`).** Wanneer de sequencer opnieuw scherpstelt. De manier
van scherpstellen (stapgrootte, aantal punten, belichting, speling) staat niet in het plan
maar bij *Apparatuur › Focuser › Autofocus-instellingen* (`apparatuur.scherpstellen` in de
instellingen), zodat een run vanuit de sequencer precies zo werkt als met de knop.

| Sleutel | Standaard | Waarom |
|---|---|---|
| `aan` | uit | eerst zelf een keer met de knop proberen |
| `bij_begin_doel` | aan | na richten en centreren, vóór het geleiden: een ander deel van de hemel, vaak een andere temperatuur |
| `na_flip` | aan | de buis hangt na de flip andersom; bij refractors met een losse focuser kan de stand verschuiven |
| `elke_opnames` | leeg | |
| `elke_minuten` | leeg | |
| `temperatuur_verschil_c` | 1,0 | de buis krimpt als het afkoelt; bij een 731 mm-refractor is 1 °C vaak al een merkbaar deel van de kritische focuszone (zie [algoritmen](algoritmen.md#scherpstellen)). Werkt alleen als de focuser een temperatuur meldt |
| `hfr_stijging_pct` | 15 | de mediaan van de laatste lights ligt zoveel procent boven de beste mediaan sinds de vorige run. 15 % is ruim boven de ruis van seeing |
| `hfr_mediaan_van` | 3 | één wazige opname door een windvlaag of een wolk doet niets |
| `bij_filterwissel` | uit | voor later: de sequencer wisselt zelf nog geen filters (`controleer` meldt het) |
| `geleiden_pauzeren` | uit | PHD2 kan gewoon doorgeleiden: de ster verschuift niet door scherpstellen, alleen de vorm verandert. Aan als je geleidt via een off-axis guider (die ziet de wazige ster) |
| `temperatuurcompensatie` | uit | tussen opnames de focuser bijschuiven met de helling uit de geschiedenis (stappen per °C), of de vaste helling bij de instellingen. Pas zinvol na een paar nachten met runs bij verschillende temperaturen |
| `bij_mislukken` | `doorgaan` | een mislukte run zet de focuser terug op de beginstand; doorgaan met die stand is meestal beter dan stoppen. Of `doel_overslaan`, `nacht_stoppen` |
| `handmatig_wachten_min` | 10 | zonder motorfocuser: hoe lang de vraag blijft staan |

### Wolken (`opties.wolken`)

| Sleutel | Standaard | Waarom |
|---|---|---|
| `aan` | aan | bewolkte opnamen kosten alleen maar schijfruimte en bederven het gemiddelde |
| `sterren_deel` | 0,4 | bewolkt als een opname minder dan dit deel van het gewone aantal sterren heeft. Het gewone aantal is het hoogste van de set tot nu toe, dat langzaam zakt (2% per opname) zodat een doel dat naar de horizon zakt geen alarm geeft |
| `proef_elke_s` | 120 | tijdens het wachten om de zoveel seconden een proefopname met de belichting van de set |
| `opgeven_na_min` | 60 | daarna gaat het plan door met het volgende doel; leeg = wachten tot het doel of de nacht voorbij is |

De wacht werkt vanaf de vierde opname van een set en alleen als het gewone aantal sterren
minstens 25 is. Een bewolkte opname gaat naar `.afgekeurd` en telt niet mee. In de voortgang
staat de stand *wachten op helder weer*; met meldingen aan krijg je een bericht bij het begin
en bij het opklaren.

Met een motorfocuser met absolute stand doet een trigger een autofocusrun (stand *Autofocus*
in de voortgang, met de V-curve live in *Sequentie › Nacht*). Elke run komt in de
scherpstelgeschiedenis (`scherpstellen-historie.json` in de gegevensmap), ook die van de
sequencer. **Zonder** motorfocuser (handmatig scherpstellen, zoals met de 6D en een gewone
focuser) wordt dezelfde trigger een vraag: de nacht pauzeert, je stelt scherp met
*Apparatuur › Scherpstellen* en bevestigt. Onbemand worden de vragen alleen gemeld. De
triggers tellen per veld; na een run (of een bevestiging) beginnen ze opnieuw.

## Flatpaneel en rotator

**Flatpaneel.** Is er bij *Apparatuur* een flatpaneel verbonden (Alpaca of ASCOM
*CoverCalibrator*, of de simulator), dan regelt de sequencer het licht zelf:

- vóór een set **flats**: klep dicht (als het paneel een klep heeft) en de lamp aan op
  `opties.flatpaneel_pct` procent van de hoogste helderheid (standaard 50). De vraag "Leg het
  flatpaneel op de telescoop" vervalt; met `automatisch` zoekt de flats-assistent daarna de
  belichting;
- vóór **darks en bias** (een set in een blok, of de darks aan het eind): lamp uit en klep
  dicht. De vraag om de telescoop af te dekken vervalt, ook onbemand. Heeft het paneel geen
  klep, dan blijft die vraag;
- vóór **lights**: lamp uit en klep weer open;
- aan het eind van de nacht gaat de lamp uit; een dichte klep blijft dicht (stof en dauw).

Lukt een opdracht aan het paneel niet, dan staat dat in het logboek en valt de sequencer terug
op de vraag aan jou.

**Rotator.** Heeft een doel een `camerahoek` (uit *Kadreren*) en staat centreren aan, dan
draait de rotator na het centreren naar die hoek. De rotator krijgt eerst de gemeten hoek van de
plate solve als stand, draait het verschil, en een nieuwe plate solve (met opnieuw centreren)
controleert het; hooguit drie keer, tot binnen 1°. Een kader op 180° verder is hetzelfde kader,
dus de draai is nooit meer dan 90°. Blijft de hoek fout, dan gaat de nacht door met een melding;
meestal draait de rotator dan de andere kant op en moet in zijn driver *omkeren* aan. Zonder
rotator meldt de sequencer alleen het verschil.

## Voortgang en hervatten

`sequentie-voortgang.json` in de nachtmap: per blok, veld en set het aantal gedane opnames,
de bestanden en de overgedane, de darks en welke eindacties gedaan zijn. Na elke opname
atomisch herschreven (tijdelijk bestand, naar schijf, hernoemen): na een stroomstoring is het
het oude of het nieuwe bestand, nooit een half. Het checkpoint hoort bij een plan via de
*vingerafdruk* (namen, posities, panelen en set-labels van de blokken; aantallen en opties
mogen wijzigen) en bij één nacht. Opnames die al op schijf stonden maar nog niet in het
checkpoint, tellen mee. Ook na *afbreken* (lege accu, kabel los) blijft de nacht te hervatten:
verhelp de oorzaak en kies *Hervatten*.

## Indelingen

| `versie` | |
|---|---|
| geen (0) | proefindeling: `doelen` in plaats van `blokken`, `opnames` in plaats van `sets`. Wordt bij het lezen omgezet |
| 1 | huidige indeling |
