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
`nachtwacht.exe`. Updates werken ook zo.

## Linux

Download `nachtwacht-rs-<versie>-linux-x64.zip`, pak hem uit en start `./nachtwacht`.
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
(`rust\versions\<versie>`). De geïnstalleerde `nachtwacht.exe` kijkt bij elke start of daar een
nieuwere, goedgekeurde versie staat en start die. Start een nieuwe versie drie keer niet goed
op, dan valt Nightgazer vanzelf terug op de vorige. Met **Terug naar vorige versie** doe je dat
met de hand.

Een nieuwere Setup-wizard over een oudere installatie heen draaien mag altijd. Je instellingen
blijven bewaard.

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
