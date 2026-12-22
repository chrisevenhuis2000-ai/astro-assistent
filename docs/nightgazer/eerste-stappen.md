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

Heb je nog geen telescoop, of wil je eerst weten hoe het gaat? Loop dan een nacht door in de
[oefenmodus](oefenmodus.md).

## 2. Je apparatuur verbinden

Nightgazer stuurt je montering, camera, focuser en PHD2 zelf aan, zonder NINA. Kies op het
tabblad **Apparatuur** per apparaat een driver (de CEM25P via *iOptron* en de seriële poort, de
6D via *Canon EOS* over USB, of ASCOM/Alpaca) en klik *Verbinden*. Probeer het eerst binnen met
de *Simulator*. De volledige eerste nacht met deze opstelling staat in
[De eerste nacht](eerste-nacht.md).

## 3. Een avond met Nightgazer

1. **Vannacht**: is het de moeite? De meter combineert bewolking, maan, dauw en wind tot
   *Goede nacht*, *Wisselend* of *Geen goede nacht*.
2. **Doelen**: kies wat vannacht het langst hoog genoeg boven je horizon staat en bekijk het
   beeldveld van je camera op een echte opname.
3. **Checklist**: loop opbouw, uitlijnen en sequentie af. Wordt per nacht bewaard.
4. **Apparatuur**: montering, camera (en focuser, PHD2) verbinden, montering ontparkeren.
5. **Pooluitlijning**: grof met Polaris in de poolzoeker, dan fijn met de meethulp (drie
   opgeloste opnames, bijstellen tot onder 1′).
6. **Scherpstellen** (op *Apparatuur*): met de HFR of een Bahtinov-masker.
7. **Kadreren**: het doel in beeld zetten en centreren met plate solving.
8. **Sequentie**: het nachtplan maken, controleren en starten.
9. **Automatisch**: stapelen, afwerken en het eindbeeld mailen zodra de sequencer klaar is.
   Flats maak je na de nacht met *Apparatuur › Flats*.

`Ctrl+R` zet de rode nachtmodus aan en uit, zodat je ogen aan het donker gewend blijven.

## Liever met NINA?

Wil je opnemen met NINA, zet dan bij *Instellingen* > *NINA* de **NINA-koppeling** aan. Dan
verschijnen het tabblad *NINA*, de NINA-chip bovenin, de knoppen om doelen naar NINA te sturen
en de start *Zodra NINA klaar is* bij *Automatisch*. Nightgazer bestuurt NINA via de plugin
**Advanced API**:

1. NINA > *Plugins* > *Available* > **Advanced API** installeren en NINA herstarten.
2. *Plugins* > *Installed* > *Advanced API*: zet **API enabled** aan (poort 1888).
3. Draait Nightgazer op dezelfde laptop als NINA, dan laat je in *Instellingen* > *NINA*
   `localhost` staan. Anders vul je het IP-adres van de laptop in.

Op het tabblad **NINA** zie je meteen of de verbinding werkt. De fijne pooluitlijning kan dan
ook met TPPA in NINA.
