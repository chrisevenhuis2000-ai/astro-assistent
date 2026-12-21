Privacybeleid van Nightgazer
============================

Laatst bijgewerkt: 21 december 2026. (English below.)

Nightgazer verzamelt geen gegevens over jou en stuurt niets naar de makers. Er is geen
account, geen telemetrie, geen advertenties en geen tracking. Alles wat je instelt
(locatie, NINA-adres, presets, werkstromen) blijft op je eigen computer in de gegevensmap.

Voor een paar functies haalt Nightgazer gegevens op bij openbare diensten. Daarbij ziet zo'n
dienst, zoals bij elke website, je IP-adres en wat er opgevraagd wordt:

| Dienst | Wanneer | Wat er wordt meegestuurd |
|---|---|---|
| Open-Meteo (api.open-meteo.com) | tabblad Vannacht | de breedte en lengte van je locatie |
| CDS hips2fits (alasky.cds.unistra.fr) | hemelbeeld bij een doel | de hemelcoördinaten van het doel |
| DSS2-tegels (alasky.cds.unistra.fr, spiegels cdn.skies.esac.esa.int en irsa.ipac.caltech.edu) | hemelfoto in Kadreren | welke hemeltegels nodig zijn (dus ongeveer waar je kaart staat) |
| Wikipedia en Wikimedia Commons | foto bij een doel | de naam van het object |
| VizieR (vizier.cds.unistra.fr, vizier.cfa.harvard.edu) | kleurkalibratie | de hemelcoördinaten van je opname |
| GitHub (api.github.com, github.com) | zoeken naar en downloaden van updates | het versienummer van Nightgazer (in de user agent) |
| NINA | tabbladen NINA, Doelen, Collimatie | opdrachten aan NINA op je eigen netwerk; dit gaat niet het internet op |

Zo zet je het uit:

- Automatisch zoeken naar updates: Instellingen > Updates > "Bij het starten naar updates
  zoeken" uitvinken. Daarna zoekt Nightgazer alleen als je zelf op "Zoek naar update" klikt.
- De andere diensten worden alleen gebruikt als je de bijbehorende functie opent. Hemelbeelden,
  hemelfoto-tegels en sterrencatalogi worden na de eerste keer uit de cache gehaald. In
  Kadreren zet *Ontbrekende stukken van internet halen* het ophalen van tegels uit.
- Met de omgevingsvariabele NACHTWACHT_OFFLINE=1 maakt Nightgazer geen verbinding met
  hemelbeeld- en catalogusdiensten en zoekt hij bij het starten niet naar updates.

De privacyverklaringen van deze diensten staan op hun eigen websites. De installer verandert
niets aan je systeem behalve de installatiemap, de snelkoppelingen en de registratie van het
verwijderprogramma.

Vragen: https://github.com/chrisevenhuis2000-ai/astro-assistent/issues

---

Nightgazer privacy policy (English)
-----------------------------------

Nightgazer does not collect any data about you and sends nothing to its authors: no account,
no telemetry, no ads, no tracking. Your settings stay on your computer.

Some features fetch data from public services, which see your IP address and the request:
Open-Meteo (your location's latitude and longitude, for the weather forecast), CDS hips2fits
(target coordinates, for sky images), DSS2 sky tiles from CDS or its ESA/IRSA mirrors (which part of the sky the Framing chart shows), Wikipedia and Wikimedia Commons (object name, for
photos), VizieR (image coordinates, for photometric colour calibration) and GitHub (the
Nightgazer version, for update checks). NINA is controlled on your local network only.

Automatic update checks can be switched off under Settings > Updates. The other services are
only contacted when you use the matching feature; setting NACHTWACHT_OFFLINE=1 disables sky
image and catalogue requests and the update check at start-up.
