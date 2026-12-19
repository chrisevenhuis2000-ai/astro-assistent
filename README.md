# Nachtwacht

_Waakt over je nacht, van planning tot foto._

Eén app voor de hele astrofoto-avond met de Canon 6D, de Explore Scientific 152 Mak-Newton en de
iOptron CEM25P. Werkt op Windows en Linux en werkt zichzelf bij zonder opnieuw te installeren.

| Tabblad | Wat het doet |
|---|---|
| **Vannacht** | Bewolking (laag/midden/hoog), temperatuur, dauwpunt en wind per uur (Open-Meteo), wanneer het echt donker is, de maan, en een GO / Misschien / Nee. |
| **Doelen** | Alle mooie doelen gesorteerd op bruikbare uren boven je balkonhorizon, met hoogtecurve, tijd van de meridian flip, afstand tot de maan en hoe groot het in je beeld staat. Bij elk doel een echte opname (DSS2 of Pan-STARRS) met het kader van je 6D erop, of de foto van Wikipedia. Het kader kun je verslepen en draaien (muiswiel); die uitsnede gaat met de knop ook zo naar NINA en wordt per doel onthouden. Met één knop als doel in je NINA-sequence. |
| **Checklist** | Opbouw, uitlijnen, sequence en afbouw. Wordt per nacht bewaard. |
| **Pooluitlijning** | Waar Polaris in de poolzoeker moet staan (live klokstand) met de echte sterren eromheen, een zoekkaart voor het blote oog (Grote Beer, Cassiopeia), plus de stappen voor TPPA in NINA. |
| **Collimatie** | Stappenplan voor de Mak-Newton en een meting van een onscherpe ster: de app maakt een opname via NINA, meet hoe ver de schaduw van de vangspiegel uit het midden zit en houdt bij of je schroefdraai het beter of slechter maakte. Ook in een live-lus. |
| **NINA** | Live status van camera, montering, guiding en focuser; sequence starten/stoppen, parkeren, guiding aan/uit. |
| **Pipeline** | De bestaande astro-pipeline starten, het logboek live volgen en het laatste resultaat bekijken. |
| **Instellingen & updates** | Locatie, balkonhorizon, optiek, NINA-adres en de updateknop. |

`Ctrl+R` zet de rode nachtmodus aan.

## Nightgazer (Rust-versie)

In `rust/` wordt de app opnieuw gebouwd in Rust onder de naam **Nightgazer**, met
beeldverwerking erbij (kalibreren, cosmetische correctie, stapelen met lokale normalisatie en
drizzle, mono- en smalbandnachten per filter, RGB/LRGB, smalbandpaletten en dualband,
kleurkalibratie, gradiënten met steunpunten,
deconvolutie, ruis, sterren apart bewerken, stretch en een tabblad *Bewerken*). Windows-gebruikers installeren hem met `Nightgazer-Setup-<versie>.exe` van de
[releasepagina](https://github.com/chrisevenhuis2000-ai/astro-assistent/releases).

Documentatie: **[docs/nightgazer](docs/nightgazer/README.md)** (handleiding, opdrachtregel,
bouwen, architectuur, bronnen). Bijdragen: [CONTRIBUTING.md](CONTRIBUTING.md). [Privacybeleid](PRIVACY.md) · [Code signing policy](docs/nightgazer/ondertekening.md). Het bouwplan
staat in [docs/rust-herbouw.md](docs/rust-herbouw.md).

De Python-app hieronder (*Nachtwacht*) blijft de gewone app tot de Rust-versie alles kan.

## Installeren

**Windows:** download `Nachtwacht-Setup-<versie>.exe` van de
[releasepagina](https://github.com/chrisevenhuis2000-ai/astro-assistent/releases/latest) en start hem.
Er zijn geen beheerdersrechten nodig. Windows SmartScreen kan waarschuwen omdat de app niet
ondertekend is: kies *Meer info > Toch uitvoeren*.

**Linux:** download `Nachtwacht-linux-<versie>.tar.gz`, uitpakken en `Nachtwacht/Nachtwacht`
starten. Of vanuit de broncode:

```
python3 -m venv .venv && . .venv/bin/activate
pip install -r requirements.txt
python launcher.py
```

### NINA koppelen (eenmalig)

1. NINA > *Plugins* > *Available* > **Advanced API** installeren en NINA herstarten.
2. *Plugins* > *Installed* > *Advanced API*: zet **API enabled** aan (poort 1888).
3. Draait de app op dezelfde laptop als NINA, dan is er niets meer te doen. Anders vul je in
   *Instellingen* het IP-adres van de laptop in.

## Hoe de updates werken

De installer zet een kleine **launcher** neer met Python, Qt en alle bibliotheken. De app zelf
(map `astroassist/`) is een los pakket van een paar honderd kB.

1. *Zoek naar update* kijkt bij de nieuwste GitHub-release naar `astroassist-<versie>.zip`.
2. *Downloaden en installeren* haalt dat pakket op, controleert het met het `.sha256`-bestand en
   pakt het uit in je gebruikersmap (`%LOCALAPPDATA%\AstroAssistent\app\versions\<versie>`,
   op Linux `~/.local/share/astro-assistent/...`).
3. Na een herstart laadt de launcher de nieuwste versie. Start die niet goed op, dan valt de
   launcher automatisch terug op de vorige versie. Met *Terug naar vorige versie* kan dat ook met de hand.

Alleen als een nieuwe versie een extra bibliotheek nodig heeft (dan staat `MIN_LAUNCHER` hoger),
zegt de app dat er een nieuwe installer nodig is.

## Een nieuwe versie uitbrengen

1. Verhoog `__version__` in `astroassist/__init__.py`.
2. Commit en push naar `main`.
3. GitHub Actions ziet het nieuwe versienummer, test alles, bouwt het update-pakket, de
   Windows-installer en de Linux-versie en maakt de tag en release `v<versie>` aan.
   De app ziet de update daarna vanzelf.

## Ontwikkelen

```
pip install -r requirements.txt pytest
python -m pytest -q tests
QT_QPA_PLATFORM=offscreen python tools/screenshots.py /tmp/shot   # schermafbeeldingen van alle tabbladen
```

## Hemelbeelden en bronnen

De app haalt beelden één keer online op en bewaart ze (`cache/sky` in de datamap), zodat ze daarna
ook zonder internet werken. De doelen van vannacht worden alvast op de achtergrond opgehaald.

- Survey-opnames via [CDS hips2fits](https://alasky.cds.unistra.fr/hips-image-services/hips2fits):
  Digitized Sky Survey (STScI/NASA, Caltech/Palomar, AAO), Pan-STARRS1 (STScI/IfA) en het
  Milky Way Panorama van Axel Mellinger. Vrij voor niet-commercieel gebruik met bronvermelding;
  de bron staat onder elk beeld.
- Foto's uit Wikipedia-artikelen (Wikimedia Commons). Maker en licentie staan op de bestandspagina,
  waar de link onder de foto naartoe gaat.
