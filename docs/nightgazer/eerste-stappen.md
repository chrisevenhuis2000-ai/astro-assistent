# Eerste stappen

## 1. Je locatie, uitrusting en horizon

Bij de eerste start vraagt Nightgazer je deze drie dingen te controleren; je vindt ze altijd
onder *Instellingen*.

- **Locatie**: breedte (°N), lengte (°O) en hoogte. Daarmee rekent Nightgazer de duisternis, de
  maan, de hoogte van je doelen en het weerbericht uit.
- **Uitrusting**: telescoop, camera en montering. Kies je camera uit de lijst, dan worden
  sensormaat en pixelgrootte ingevuld. Standaard staat de Explore Scientific 152 Mak-Newton
  (731 mm) met de Canon 6D en de iOptron CEM25P erin.
- **Horizon**: klik in de grafiek per richting hoe hoog muren, daken en bomen komen. Heb je al
  een horizon in NINA, importeer dan het `.hrz`-bestand.

## 2. NINA koppelen (eenmalig)

Nightgazer bestuurt NINA via de plugin **Advanced API**.

1. NINA > *Plugins* > *Available* > **Advanced API** installeren en NINA herstarten.
2. *Plugins* > *Installed* > *Advanced API*: zet **API enabled** aan (poort 1888).
3. Draait Nightgazer op dezelfde laptop als NINA, dan laat je in *Instellingen* > *NINA*
   `localhost` staan. Anders vul je het IP-adres van de laptop in.

Op het tabblad **NINA** zie je meteen of de verbinding werkt.

## 3. Een avond met Nightgazer

1. **Vannacht**: is het de moeite? De meter combineert bewolking, maan, dauw en wind tot
   *Goede nacht*, *Wisselend* of *Geen goede nacht*.
2. **Doelen**: kies wat vannacht het langst hoog genoeg boven je horizon staat. Bekijk het
   beeldveld van je camera op een echte opname, versleep en draai het kader, en stuur het doel
   met één knop naar NINA.
3. **Checklist**: loop opbouw, uitlijnen en sequence af. Wordt per nacht bewaard.
4. **Pooluitlijning**: zet Polaris op de juiste klokstand in de poolzoeker, daarna verfijnen
   met TPPA in NINA.
5. **Collimatie** (als het nodig is): meet een onscherpe ster en draai tot de schaduw in het
   midden zit.
6. **NINA**: start de sequence en volg camera, montering en guiding.
7. De volgende ochtend: **Beeld** en **Bewerken** voor je opnames, of laat **Automatisch** het
   doen: stapelen, afwerken en het eindbeeld mailen zodra NINA klaar is.

`Ctrl+R` zet de rode nachtmodus aan en uit, zodat je ogen aan het donker gewend blijven.
