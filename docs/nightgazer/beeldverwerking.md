# Beeldverwerking: van subs naar eindbeeld

Dit is de werkvolgorde die Nightgazer volgt, met per stap wat het doet en wanneer je hem
gebruikt. Alles kan via de opdrachtregel ([cli.md](cli.md)); de stappen vanaf
*achtergrond* ook in het tabblad **Bewerken**.

Twee begrippen vooraf:

- **Lineair** betekent dat de pixelwaarden nog evenredig zijn met het licht. Een lineair beeld
  ziet er bijna zwart uit. Kalibreren, stapelen, achtergrond, kleur en ruis horen in deze fase.
- **Gestretcht** betekent dat het beeld is opgerekt om het zichtbaar te maken. Daarna doe je
  alleen nog contrast en verzadiging.

## 1. Masters maken

Een **master** is het gemiddelde van veel kalibratieframes, met uitschieters (kosmische
straling, satellieten) eruit.

| Master | Opnemen | Waarvoor |
|---|---|---|
| Bias | kortste sluitertijd, dop erop | het vaste offset van de sensor |
| Dark | zelfde sluitertijd en ISO als je lights, dop erop | warme pixels en donkerstroom |
| Flat | egaal licht (lichtpaneel of schemerhemel) | vignettering en stof |

Nightgazer stapelt bias en darks met Winsorized sigma-clipping zonder normalisatie, zodat het
offset behouden blijft. Flats worden eerst ontdaan van bias en dark en per Bayer-kleur op 1
gezet. Bij minder dan 15 flats valt hij terug op percentile clipping.

## 2. Lijnen en banding (vooral de 6D)

De 6D heeft soms horizontale banding en een enkele defecte kolom. `nachtwacht-cli banding`
haalt rij-banding per sub weg zonder sterren of nevels aan te tasten: elke rij wordt vergeleken
met zijn buren. Voor vaste defecte lijnen maak je eerst een referentie van niet-uitgelijnde subs
(`lijnen referentie`), zoek je de lijnen (`lijnen zoek`) en corrigeer je ze per sub
(`lijnen corrigeer --tabel`).

## 3. Kalibreren en debayeren

`kalibreer` trekt bias en dark af en deelt door de flat. De dark wordt per frame geschaald
(dark-optimalisatie), handig voor een ongekoelde camera waarvan de temperatuur 's nachts
verandert. Met `--debayer` wordt het beeld meteen kleur; standaard met de methode van
Malvar, He en Cutler (scherp, weinig kleurranden).

## 4. Uitlijnen en stapelen

`stapel` vindt in elke sub de sterren, koppelt ze aan de referentie (ook na een meridian flip)
en integreert. Schonere subs tellen zwaarder (gewicht naar ruis of FWHM), uitschieters zoals
satellietsporen worden weggeclipt. Met `--max-fwhm 1.5` vallen subs met wazige sterren weg.

## 5. Achtergrond en gradiënten

Lichtvervuiling en maanlicht geven een helling over het beeld. **Achtergrond** past een glad
model aan het beeld (polynoom, graad 1 tot 4) en trekt het af. Bij een groot object dat het
hele beeld vult werkt dat slecht; dan kan **gradient** (Multiscale Gradient Correction) een
groothoekopname van hetzelfde veld als referentie gebruiken.

## 6. Kleur

- **Kleurbalans** (Bewerken): achtergrond neutraal en groen weg.
- **Fotometrische kleurkalibratie** (`kleur`): Nightgazer zoekt uit waar het beeld aan de hemel
  staat (plate solve), meet de helderheid van honderden sterren en vergelijkt die met hun echte
  kleur uit de APASS-catalogus. Zo wordt wit echt wit (standaard: de kleur van de zon). Heeft
  de laptop geen internet, geef dan een catalogusbestand mee met `--catalogus`.

## 7. Ruis en scherpte

Beide werken met de *multiscale median transform*: het beeld wordt opgesplitst in lagen van
fijn naar grof detail. **Ruis** dempt in elke laag wat onder de drempel blijft, helderheid en
kleurruis apart, en spaart sterren en heldere delen. **Verscherpen** versterkt de middelste
lagen, alleen waar echt signaal is, met veel minder donkere ringen dan een unsharp mask.

## 8. Stretch

| Soort | Wanneer |
|---|---|
| Automatisch | snel en goed voor de meeste beelden |
| Masked | heldere kernen (M42, M31) branden niet door, sterren blijven klein |
| HDR | masked stretch plus lokaal contrast (CLAHE) en deringing: het meeste detail in nevels met een groot helderheidsbereik |

## 9. Na de stretch

**Lokaal contrast** (CLAHE) haalt structuur in nevels naar voren. **Verzadiging** werkt in
Lab-kleur, zodat de donkere achtergrond geen extra kleurruis krijgt.

## 10. Afwerken

- **Curven**: fijn regelen van helderheid en contrast, of één kleurkanaal bijsturen. De curve
  is monotoon (Fritsch–Carlson), dus hij keert nooit om en schiet niet over.
- **Sterren kleiner**: een minimumfilter van 3×3 pixels, alleen waar het sterrenmasker zit
  (fijne, heldere structuren uit de mediaantransformatie). Eén stap is meestal genoeg; met 731 mm
  en de pixels van de 6D zijn sterren een paar pixels groot.
- **Bijsnijden**: haal de randen weg waar na het uitlijnen niet alle subs overlappen.

## Hα en RGB combineren

Heb je een opname door een Hα- of dualbandfilter, dan voegt `ha` die toe aan je RGB-beeld.
Eerst maakt Nightgazer uit rood en Hα een synthetisch breedband-rood, zodat sterren hun kleur
houden. Daarna komt de helderheid uit het met Hα versterkte beeld en de kleur uit de
HaRGB-combinatie. `--k` bepaalt hoe sterk het Hα meedoet. Bij een 6D met dualbandfilter is het
rode kanaal van die opname je Hα.

## Een werkstroom hergebruiken

In **Bewerken** bewaar je de stappen als werkstroom. Bij *Opslaan op volle resolutie* komt er
een `.werkstroom.json` naast het beeld. Dezelfde stappen pas je met
`nachtwacht-cli werkstroom IN UIT JSON` toe op een volgend beeld, bijvoorbeeld automatisch
aan het einde van de pipeline.
