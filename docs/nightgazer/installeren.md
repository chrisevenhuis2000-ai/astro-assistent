# Installeren en bijwerken

## Windows (aanbevolen: de Setup-wizard)

1. Ga naar de [releasepagina](https://github.com/chrisevenhuis2000-ai/astro-assistent/releases)
   en open de nieuwste release met de naam **Nightgazer &lt;versie&gt; (Rust-voorproef)**.
2. Download `Nightgazer-Setup-<versie>.exe` en start hem.
3. Volg de wizard. Je kiest of er een snelkoppeling op het bureaublad komt; in het Start-menu
   komt Nightgazer altijd.
4. Klaar: start Nightgazer vanuit het Start-menu.

Goed om te weten:

- Er zijn **geen beheerdersrechten** nodig. Nightgazer komt in
  `%LOCALAPPDATA%\Programs\Nightgazer`, alleen voor jouw Windows-account.
- De Python-app *Nachtwacht* blijft gewoon naast Nightgazer staan. Ze delen dezelfde
  instellingen.
- De installer is (nog) niet digitaal ondertekend. Windows SmartScreen kan daarom waarschuwen:
  kies *Meer info* en dan *Toch uitvoeren*. Een virusscanner met cloudanalyse (zoals ESET
  LiveGuard) kan het bestand eerst een paar minuten vasthouden.
- Draait Nightgazer nog tijdens de installatie, dan vraagt de wizard om hem te sluiten.

### Zonder installatie (draagbaar)

Download `nachtwacht-rs-<versie>-windows-x64.zip`, pak hem uit waar je wilt en start
`Nightgazer.exe`. Updates werken ook zo.

## Linux

Download `nachtwacht-rs-<versie>-linux-x64.zip`, pak hem uit en start `./nightgazer`.
De Linux-versie wordt gebouwd op Ubuntu 22.04 en werkt op distributies van die leeftijd of nieuwer.

## Bijwerken

Nightgazer werkt zichzelf bij, zonder opnieuw te installeren:

1. Nightgazer zoekt vanzelf naar updates: bij het starten en daarna elke 6 uur zolang de app
   openstaat (uit te zetten in *Instellingen* > *Updates*). Met **Zoek naar update** kan het
   ook met de hand.
2. Is er een nieuwe versie, dan verschijnt bovenaan elk scherm een melding
   *Nightgazer <versie> staat klaar*. **Later** verbergt de melding; in de zijbalk blijft dan
   een kleine herinnering staan.
3. **Bijwerken en herstarten** haalt de nieuwe versie op, controleert hem met het
   `.sha256`-controlegetal, sluit Nightgazer en start hem meteen opnieuw in de nieuwe versie.
   Ben je nog aan het stapelen, draait de pijplijn of loopt er een bewerking, dan wacht
   Nightgazer met herstarten tot jij op **Nu herstarten** klikt.

Wat er achter de schermen gebeurt: de update komt in je gegevensmap
(`rust\versions\<versie>`). De geïnstalleerde `Nightgazer.exe` kijkt bij elke start of daar een
nieuwere, goedgekeurde versie staat en start die. Start een nieuwe versie drie keer niet goed
op, dan valt Nightgazer vanzelf terug op de vorige. Met **Terug naar vorige versie** doe je dat
met de hand.

Een nieuwere Setup-wizard over een oudere installatie heen draaien mag altijd. Je instellingen
blijven bewaard.

### Van `nachtwacht.exe` naar `Nightgazer.exe` (0.33.0)

Tot en met 0.32 heette het programma in de installatiemap nog `nachtwacht.exe`. Vanaf 0.33.0
heet het `Nightgazer.exe`. Je hoeft daar niets voor te doen:

- Werk je bij vanuit de app, dan zet Nightgazer na de eerste goede start van de nieuwe versie
  `Nightgazer.exe` in de installatiemap en laten de snelkoppelingen in het Start-menu, op het
  bureaublad, in de taakbalk en bij Opstarten voortaan daarnaar wijzen, net als het icoon bij
  Windows-instellingen > *Apps*.
- Installeer je met de nieuwe Setup-wizard, dan gebeurt hetzelfde tijdens de installatie.
- `nachtwacht.exe` blijft als heel klein doorstartprogramma staan. Wat die naam nog gebruikt
  (een eigen snelkoppeling, een oudere versie die een update binnenhaalt) start daarmee gewoon
  `Nightgazer.exe`.

Een taakbalkknop die je zelf had vastgezet, kan na de overgang nog even het oude icoon tonen
totdat Windows Verkenner opnieuw start.

### Van `nachtwacht-cli.exe` naar `nightgazer-cli.exe` (0.35.0)

De opdrachtregel heet vanaf 0.35.0 `nightgazer-cli.exe`. Ook hier hoef je niets te doen: na de
update zet Nightgazer `nightgazer-cli.exe` in de installatiemap, en `nachtwacht-cli.exe` wordt een
klein doorstartprogramma dat dezelfde opdracht met `nightgazer-cli.exe` uitvoert.

Had je in *Automatisch* een taak in de Taakplanner gezet, dan wees die tot en met 0.34 naar de
opdrachtregel in de map van de update die toen draaide (`rust\versions\<versie>`). Die map wordt
na twee updates opgeruimd, waarna de taak niets meer deed. Nightgazer laat de taak bij de eerste
start van 0.35.0 naar `nightgazer-cli.exe` in de installatiemap wijzen. Die voert de opdracht zelf
met de nieuwste update uit, zodat de taak voortaan na elke update blijft werken.

## Verwijderen

Windows-instellingen > *Apps* > *Geïnstalleerde apps* > **Nightgazer** > *Verwijderen*.
Dat haalt het programma, de snelkoppelingen en de via de app gedownloade updates weg. Je
instellingen, presets, werkstromen en de hemelbeeld-cache blijven staan (die deelt Nightgazer
met de Python-app). Wil je ook die kwijt, verwijder dan de gegevensmap hieronder.

## Waar je gegevens staan

| | Windows | Linux |
|---|---|---|
| Programma (wizard) | `%LOCALAPPDATA%\Programs\Nightgazer` | waar je de zip uitpakte |
| Gegevensmap | `%LOCALAPPDATA%\AstroAssistent` | `~/.local/share/astro-assistent` |
| Instellingen | `settings.json` in de gegevensmap | idem |
| Hemelbeelden en catalogi | `cache\` in de gegevensmap | idem |
| Updates van Nightgazer | `rust\versions\` in de gegevensmap | idem |

De mapnamen heten nog naar de oude app; dat is bewust, zodat instellingen en updates
ongestoord doorlopen. Met de omgevingsvariabele `ASTROASSIST_HOME` kies je een andere
gegevensmap (handig om te testen).
