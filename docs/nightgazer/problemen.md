# Vragen en problemen

**Windows zegt "Windows heeft uw pc beschermd".**
De installer is nog niet digitaal ondertekend. Klik *Meer info* en dan *Toch uitvoeren*.

**Mijn virusscanner houdt de installer of een update vast.**
Scanners met cloudanalyse (zoals ESET LiveGuard) houden een nieuw `.exe` een paar minuten
vast. Wacht tot de analyse klaar is en probeer opnieuw. Elke update is een nieuw `.exe`, dus dit
kan bij updates ook gebeuren.

**Waar is het tabblad NINA (en de NINA-chip)?**
Sinds Nightgazer zelf montering, camera en focuser aanstuurt, is de NINA-koppeling optioneel.
Een nieuwe installatie begint zonder; een installatie die al een NINA-adres had, houdt hem aan.
Zet hem aan of uit bij *Instellingen* > *NINA* > *NINA-koppeling gebruiken*. Uitzetten wist
niets: adres en poort blijven bewaard.

**"Geen status. Draait NINA met de Advanced API aan?"**
Controleer in NINA dat de plugin Advanced API geïnstalleerd is en *API enabled* aan staat
(poort 1888). Draait NINA op een andere computer, vul dan in *Instellingen* > *NINA* het
IP-adres in en laat poort 1888 door de Windows-firewall op die computer.

**Zoek naar update vindt niets.**
Nightgazer kijkt naar de releases met tag `rust-v<versie>` op GitHub. Staat de nieuwe versie
op de releasepagina maar ziet de app hem niet, controleer dan of de laptop github.com kan
bereiken. Een release verschijnt een paar minuten nadat hij gebouwd is.

**Na een update start Nightgazer niet meer.**
Start hem gewoon opnieuw: na drie mislukte starts valt hij bij de volgende start vanzelf terug op de vorige versie.
Of draai de nieuwste Setup-wizard opnieuw.

**Er komen geen hemelbeelden of weerbericht.**
Die worden online opgehaald (CDS, Wikipedia, Open-Meteo). Zonder internet zie je alleen wat al
in de cache staat; bij een doel zonder opgeslagen beeld zie je dan "Geen beeld" met de reden.

**Kleurkalibratie (`kleur`) mislukt met "te weinig sterren".**
Controleer de positie en schaal: staan RA/DEC en FOCALLEN/XPIXSZ niet in de FITS-header, geef ze
dan mee met `--ra`, `--dec` en `--schaal`. Werkt hij op een stapel, niet op één sub.

**De automatische nacht start niet.**
Staat *Elke nacht vanzelf verwerken* aan en is de map met opnames ingevuld? *Zodra de sequencer
klaar is* start alleen na een echte nacht van het tabblad *Sequentie* (geen demo) waarvan de
eindactie *verwerken* uit staat; staat die aan, dan verwerkt de sequencer zelf. Met de
NINA-koppeling aan moet een NINA-sequence eindigen met *Park Scope* en moet de Advanced API van
NINA bereikbaar zijn. Anders start hij op de vaste tijd. Is Nightgazer 's ochtends dicht, zet dan de taak in de
Taakplanner (*Automatisch* > *Taak aanmaken*). Een nacht die al verwerkt is, wordt overgeslagen;
kies *Opnieuw* om hem toch te draaien.

**De mail komt niet aan.**
Druk op *Testmail sturen* en lees de melding. "Weigert de inlog": bij Gmail heb je een
app-wachtwoord nodig (en tweestapsverificatie aan). "Geen antwoord": controleer server, poort
(587 met STARTTLS of 465 met SSL/TLS) en of een firewall of virusscanner uitgaande mail
blokkeert. Kijk ook in je spammap.

**Apparatuur: bij iOptron staan geen COM-poorten in de lijst.**
Zit de kabel erin en staat de montering aan? Klik op het pijltje naast *Poort* om opnieuw te
zoeken. Een USB-kabel of USB-serieelverloopje heeft een driver voor zijn chip nodig (Prolific,
FTDI, CH340, CP210x …); kijk in *Apparaatbeheer* onder *Poorten (COM & LPT)*. Staat de poort
daar met een geel uitroepteken, installeer dan de driver van de fabrikant van de kabel. Een poort
die niet in de lijst staat, kun je met *Zelf invullen…* intikken. `nightgazer-cli apparaten
poorten` toont dezelfde lijst.

**Apparatuur: de iOptron-montering antwoordt niet.**
"Geen antwoord van een iOptron-montering op COM…": controleer of het de goede poort is (trek de
kabel eruit en kijk welke poort verdwijnt), of de montering aan staat en of geen ander programma
(iOptron Commander, ASCOM-driver, NINA) de poort al open heeft; een poort kan maar door één
programma tegelijk gebruikt worden. Zet de baudrate op *Automatisch*, of op 115200 bij een
CEM40. Bij sommige USB-verloopjes mislukt de allereerste poging na het openen: klik dan nog eens
op *Verbinden*. Meldt de kaart een alt-az-stand, zet de montering dan in de equatoriale stand.

**Apparatuur: mijn ASCOM-driver staat niet in de lijst of laadt niet.**
ASCOM bestaat alleen op Windows. Staat er dat het ASCOM Platform ontbreekt, installeer het dan
van ascom-standards.org; installeer daarna de ASCOM-driver van de fabrikant en klik op het
pijltje naast *Driver*. Een driver staat alleen in de lijst van zijn eigen soort (een
camera-driver niet bij de montering). Zegt Nightgazer bij *Verbinden* dat de driver niet te laden
is of 32-bits is: Nightgazer is 64-bits en kan een 32-bits driver die alleen als DLL bestaat niet
laden. Installeer een nieuwere (64-bits) versie, of gebruik de driver via *ASCOM Remote* en kies
in Nightgazer *Alpaca*.

## Sequentie

Eerst proberen zonder echte apparatuur? Volg [Proef met de sequencer](proef-sequentie.md).

**De nacht start niet.**
Kijk op *Sequentie* › *Nacht* bij de controle vooraf. *Nacht starten* is grijs zolang de camera
niet verbonden is, de montering niet verbonden is terwijl het plan wil richten, of de controle
een fout vond (rood, bijvoorbeeld te weinig schijfruimte). Start hij wel maar staat er *wachten
op het begin van de nacht*, dan is het nog voor *Niet beginnen voor*; *wachten tot het doel
kan* betekent dat het doel nog te laag staat, achter je horizon zit of de maan te dichtbij is
(de tijdlijn bij *Controle en tijdlijn* laat zien wanneer het wel kan). Stopt hij meteen met
*het begin is pas over … minuten*, dan start je het plan langer dan *max. wachten* (standaard
twaalf uur) van tevoren.

**De meridian flip mislukte.**
Standaard parkeert de sequencer dan en stopt hij de nacht: liever geen opnames dan een
telescoop tegen de pier. Kijk in het logboek wat er misging: *niet geflipt* (de montering meldt
dezelfde pierzijde als ervoor), een fout bij het richten, of centreren dat niet lukte. Stopt je
montering met volgen voor de sequencer flipt (hij volgt minder ver door dan de *grens
montering*, standaard 15 minuten), zet de grens dan lager en *flippen na* ruim daarbinnen. Na de flip moet PHD2 de
kalibratie omdraaien; de sequencer vraagt het daarom zelf, tenzij *PHD2 draait de kalibratie
zelf om* aan staat.

**Het geleiden viel weg.**
De sequencer wacht even tot PHD2 de ster terug heeft, start het geleiden opnieuw en doet de
opname die tijdens het wegvallen liep over (de slechte gaat naar `.afgekeurd`). Lukt dat na
het aantal pogingen van het foutbeleid niet, dan slaat hij het doel over (of neemt ongeleid op
als je *doorgaan* koos). Wolken zijn de meest voorkomende oorzaak; de geleidings-RMS staat in
de grafiek bij *Nacht*.

**Hervatten.**
Na een crash, stroomstoring of *Nu stoppen* staat in de nachtmap `sequentie-voortgang.json`.
Open hetzelfde plan op dezelfde nacht en ga naar *Nacht*: er staat *Deze nacht is al
begonnen…* met *Hervatten*. Opnames die al op schijf staan tellen mee, ook als het
voortgangsbestand ze nog niet kende. Wijzig je de doelen of sets van het plan (namen,
posities, set-labels), dan hoort het voortgangsbestand er niet meer bij en begint hij opnieuw;
aantallen en opties mag je wel aanpassen. *Opnieuw beginnen…* laat de opnames staan maar
telt ze niet mee.

**Ik wil Nightgazer sluiten terwijl de nacht loopt.**
Dan vraagt hij eerst. *Stoppen en afsluiten* breekt de lopende opname af, stopt het geleiden,
parkeert (als het plan parkeert) en sluit pas dan. Hervatten kan de volgende keer.

## Scherpstellen en autofocus

**Scherpstellen vindt geen ster, of springt naar een andere.**
De hulp kiest de helderste ster die niet overbelicht is. Klik in het *Overzicht* zelf op een
ster van gemiddelde helderheid, en maak de belichting langer als er *Zwakke ster* staat. Een
ster midden in het beeld meet beter dan een aan de rand (kromming, coma).

**De HFR springt heen en weer terwijl ik niets doe.**
Dat is seeing; bij korte belichtingen een paar procent, soms meer. Kijk naar de trend, niet
naar één getal; een belichting van 2 tot 4 s middelt meer uit. *Beter* en *slechter* staan er
pas bij een duidelijk verschil.

**"De ster is verzadigd".**
Een overbelichte ster heeft een platte top; de HFR klopt dan niet. Kortere belichting, lagere
ISO of een zwakkere ster (klik er een aan in het overzicht).

**Bahtinov: "Geen strepen rond de ster" of "Geen drie strepen gevonden".**
De ster is te zwak voor strepen (neem een heldere ster, 1e tot 3e magnitude, en een langere
belichting tot de strepen duidelijk zijn), het masker zit er niet op, of je bent zo ver van
scherp dat de strepen in een vlek opgaan: eerst grof scherpstellen op een kleine ster, dan het
masker. Een grotere uitsnede helpt bij lange strepen.

**Bahtinov: de richting klopt niet, of "richting nog niet geijkt".**
Welke kant *naar binnen* is, hangt af van de opstelling (spiegels, diagonaal, focuser). Klik
*IJken*, draai een klein stukje naar buiten en klik *Klaar*. Zegt hij dat de streep te weinig
verschoof, draai dan iets verder. Na een andere opstelling (diagonaal erbij, andere camera)
opnieuw ijken.

**Bahtinov: de fout in µm wijkt af van wat de focuser zegt.**
De omrekening gebruikt de brandpuntsafstand, de opening en de pixelgrootte uit de
instellingen, en een maskerhoek van 20° (de gebruikelijke). Een masker met een andere hoek of
een verkeerde opening geeft een andere schaal; de nul (scherp) klopt dan nog steeds. Zie
[algoritmen](algoritmen.md#scherpstellen).

**Autofocus: "geen sterren en geen contrast te zien (wolken, dop erop?)".**
De eerste opname had geen sterren en het grof zoeken vond ook niets. Controleer de dop, de
wolken en de belichting (bij *Instellingen* onder de autofocus: 3 s is genoeg voor de meeste
velden, bij een smalbandfilter langer). Een veld met weinig sterren: maak het deelbeeld groter.

**Autofocus: "geen goede passing" of een vlakke curve.**
De HFR veranderde te weinig over de gemeten standen (stap te klein), of de punten springen
(wolken, wind, seeing). Zet de stapgrootte op een vaste, grotere waarde of de factor hoger,
neem 2 opnames per punt, of wacht op rustiger lucht. Een minimum R² van 0,8 is al ruim.

**Autofocus: het laagste punt ligt steeds aan de rand.**
Hij meet zelf door aan die kant; komt hij niet uit, dan begon de run te ver van scherp. Stel
eerst grof scherp met *Scherpstellen* of laat *grof zoeken* aan.

**Autofocus: na de run is het slechter dan ervoor.**
Dat vangt de controle af: de focuser gaat terug naar de beginstand. Gebeurt het vaak, dan
heeft de focuser waarschijnlijk meer speling dan ingesteld. Meet de speling (beweeg 200 stappen
naar binnen en terug, en kijk of de ster terugkomt) en zet *Speling* hoger; de naderrichting
*naar buiten* duwt bij een omhoog kijkende telescoop tegen de zwaartekracht in.

**De temperatuurhelling ontbreekt of is vreemd.**
Er zijn minstens 3 geslaagde runs nodig over minstens 1,5 °C. Runs met een ander filter worden
met de focusverschillen van het filterwiel teruggerekend naar het referentiefilter; kloppen die
verschillen niet, dan is de helling ruis. Een vaste helling kan ook bij de instellingen.

## Plate solving en centreren

Proberen met een echte opname, binnen of aan de telescoop: [Proef met plate solving](proef-platesolve.md).

**"Te weinig sterren gevonden om het beeld te herkennen".**
De solver heeft minstens een stuk of tien duidelijke sterren nodig. Oorzaken: te kort belicht
(bij 731 mm is 5 s meestal genoeg, met een filter of bij een heldere hemel soms 10 à 15 s),
niet scherp (dikke donuts worden niet als ster herkend), wolken of dauw op de lens, de
lenskap of het dak in beeld, of een dark/bias in plaats van een light. Bekijk de opname op de
camerakaart: zie je zelf geen sterren, dan vindt de solver ze ook niet.

**"het sterpatroon is niet in de catalogus gevonden".**
Er zijn sterren, maar hun patroon past nergens. Meestal klopt de schaal niet: controleer
brandpuntsafstand en pixelgrootte in *Instellingen › Uitrusting* (voor de 6D 6,54 µm; met een
reducer of flattener verandert de brandpuntsafstand). Met *binning* 2 verdubbelt de schaal;
Nightgazer rekent dat zelf mee. Mag de schaal meer afwijken, verhoog dan de *Schaaltolerantie*.
Daarnaast: staat de montering ver naast het doel (verkeerde tijd, datum of plaats, of na een
verkeerde sync), dan zoekt de solver op de verkeerde plek; zet *Blind zoeken* aan of vergroot
de *Zoekstraal*. Zeer korte brandpuntsafstanden (onder ≈ 100 mm) en zeer kleine velden (onder
≈ 0,2°) zijn lastiger: dan zijn er te veel of te weinig catalogussterren.

**"Plate solve gestopt na 60 s zonder oplossing".**
Hetzelfde als hierboven, maar dan na de *Tijdslimiet*. Blind zoeken over de hele hemel duurt
langer dan zoeken rond de montering; geef de juiste positie (montering verbonden, tijd en plaats
goed) en het gaat in een paar tellen.

**"De sterrencatalogus ontbreekt" of "is beschadigd".**
Download hem op de kaart *Plate solving* (≈ 26 MB, één keer) of met
`nightgazer-cli catalogus download`. Een onderbroken download gaat de volgende keer verder;
*Controleren* rekent het controlegetal na. Zonder internet aan de telescoop: download hem thuis.

**Sync weigert: "De opgeloste positie ligt … van waar de montering denkt te staan".**
Meer dan de *sync-grens* (standaard 5°) wijst bijna altijd op een verkeerde tijd, datum, tijdzone
of plaats in de montering. Zet die goed (*Apparatuur › Montering › Tijd en plaats naar
montering*) en los opnieuw op. Weet je zeker dat het klopt (bijvoorbeeld de eerste avond na een
verkeerde thuisstand), kies dan *Ja, toch sync*. Centreren stopt in dit geval altijd.

**Sync weigert om een andere reden.**
De knop zegt waarom: de montering is geparkeerd of beweegt nog, PHD2 is aan het geleiden (stop
het geleiden; een sync verschuift anders de geleidester), of de montering is na de opname
bewogen (maak een nieuwe opname).

**Centreren komt niet binnen de tolerantie.**
Na elke opname staat in het logboek hoe ver het doel nog weg is. Wordt het niet kleiner, dan
richt de montering niet nauwkeurig genoeg (speling, onbalans, een te korte *Wachttijd* zodat
de opname nog beweegt): verhoog de wachttijd naar 5 s, balanceer iets oost-zwaar, of verhoog de
*Tolerantie*. Een tolerantie van 30″ is 16 pixels op de 6D bij 731 mm; voor het kadreren is
1′ ook prima.

## Geleiden met PHD2

Wil je dit met de simulators van PHD2 zelf uitproberen, volg dan [Proef met PHD2](proef-phd2.md).

**"PHD2 luistert niet op localhost:4400".**
Draait PHD2? Staat in PHD2 het menu *Tools* › *Enable Server* aangevinkt (standaard aan, maar
het blijft uit als je het ooit uitzette)? Klopt de instantie: de eerste PHD2 luistert op 4400,
een tweede (gestart met `phd2 -i 2`) op 4401, enzovoort. Nightgazer probeert het vanzelf steeds
opnieuw; zodra PHD2 luistert, verbindt hij.

**PHD2 draait op een andere computer.**
Vul bij *Geleiden* → *Instellingen* → *Computer* de naam of het IP-adres in. Laat de
Windows-firewall op die computer poort 4400 (TCP) door voor PHD2; Windows vraagt dat meestal
de eerste keer dat PHD2 de server start, en wie dan *Annuleren* koos, moet het alsnog toestaan
(*Windows Defender Firewall* → *Een app toestaan*). *PHD2 starten als hij nog niet draait*
werkt alleen op deze computer.

**Nightgazer praat met de verkeerde PHD2.**
Draaien er twee (bijvoorbeeld een tweede voor een andere opstelling), kies dan de goede
*Instantie*. De kaart toont de instantie en het adres waarmee hij verbonden is.

**"Apparatuur in PHD2: niet verbonden" of geleiden start niet.**
Nightgazer verbindt de camera en montering in PHD2 bij het verbinden (instelbaar), met het
profiel dat in PHD2 gekozen is of dat je bij *Profiel* vastlegt. Mislukt dat, open dan in PHD2
het venster *Connect Equipment* (het USB-stekkertje): daar staat welk apparaat weigert. Een
ander profiel kiezen kan alleen zolang de apparatuur in PHD2 niet verbonden is.

**"geen kalibratie" of de kalibratie mislukt.**
*Geleiden* kalibreert vanzelf als PHD2 nog geen kalibratie heeft; dat duurt een paar minuten.
Mislukt het (PHD2 noemt de reden, bijvoorbeeld "star did not move enough"), controleer dan of
de montering echt beweegt (kabel, guide rate in de montering, minstens 0,5× siderisch) en of de
ster niet tegen de rand loopt. Kalibreer in de buurt van de evenaar (Dec ±20°) en het
zuiden. Duurt het langer dan *Kalibratie hoogstens* (300 s), dan stopt Nightgazer met wachten.

**Na een meridiaanwissel geleidt PHD2 de verkeerde kant op.**
Als PHD2 de montering via ASCOM aanstuurt, hoort hij de pierzijde en draait hij de kalibratie
zelf om; dan niets doen. Alleen als PHD2 de pierzijde niet kent (ST-4-kabel, *On-camera*), kies
dan direct na de wissel *Kalibratie omdraaien…*. Twijfel je, wis dan de kalibratie in PHD2 en laat
hem opnieuw kalibreren.

**De ster raakt steeds weg.**
Wolken, dauw op de zoeker of een te zwakke ster. Nightgazer wacht eerst (standaard 30 s) of
PHD2 de ster zelf terugvindt en start daarna opnieuw (lus, ster kiezen, geleiden), hooguit drie
keer; staat er "opgegeven", kijk dan in PHD2. Dit herstel gebeurt alleen als Nightgazer het
geleiden zelf startte, nooit als jij of NINA het in PHD2 startte.

**De CEM25P: PHD2 en Nightgazer willen allebei de seriële poort.**
Stuurt Nightgazer de montering rechtstreeks aan (*iOptron (seriële poort)*), dan heeft hij de
COM-poort open, en een seriële poort kan maar door één programma tegelijk gebruikt worden. Kiest
PHD2 dan ook de iOptron ASCOM-driver als montering, dan krijgt een van de twee de poort niet.
Twee manieren die wel werken:

1. **Allebei via ASCOM.** Kies in Nightgazer bij *Montering* *ASCOM (Windows)* met de iOptron
   ASCOM-driver, en in PHD2 dezelfde driver. De ASCOM-driver van iOptron deelt de poort met
   meerdere programma's (hij draait als één lokale server). PHD2 kent zo ook de pierzijde en de
   declinatie.
2. **ST-4-kabel.** Verbind de geleidecamera met een ST-4-kabel met de guide-poort van de
   CEM25P en kies in PHD2 als montering *On-camera*. Nightgazer houdt de seriële poort; PHD2
   geleidt via de kabel. PHD2 weet dan de pierzijde niet: draai na een meridiaanwissel de
   kalibratie om of kalibreer opnieuw.

Dit is nog niet op de echte opstelling nagekeken; meld wat werkt.

## Canon EOS over USB

**Apparatuur: de Canon staat niet in de lijst ("Geen Canon-camera gevonden").**
Staat de camera aan en niet in slaapstand? Druk de ontspanknop half in om hem wakker te maken en
klik op het pijltje naast *Camera*. Gebruik een goede USB-kabel, liefst rechtstreeks in de
laptop en niet via een hub. Onder Windows is geen Canon-driver nodig (de camera gebruikt de
standaarddriver van Windows; in *Apparaatbeheer* staat hij onder *Draagbare apparaten*). Staat
hij daar met een geel uitroepteken of als *libusb*/*WinUSB*-apparaat (omdat een ander programma
de driver verving), zet dan via *Stuurprogramma bijwerken* de standaarddriver (MTP/PTP) terug.
`nightgazer-cli apparaten camera's` toont dezelfde lijst.

**Apparatuur: de Canon wordt gevonden maar verbinden mislukt, of hij is "in gebruik".**
Een camera kan maar door één programma tegelijk bediend worden. Sluit **EOS Utility** (ook het
pictogram in het systeemvak: EOS Utility start vaak vanzelf als je de camera insteekt), het
importvenster van *Foto's* of *Verkenner*, NINA, BackyardEOS en digiCamControl, en klik op
*Opnieuw verbinden*. Zet in EOS Utility eventueel uit dat hij bij het aansluiten vanzelf start.

**Apparatuur (Linux): de Canon wordt niet gevonden of is niet te openen.**
Het bureaublad koppelt een camera vaak zelf als map (gvfs / *gphoto2-volume-monitor*); dan kan
Nightgazer hem niet openen. Koppel de camera los in bestandsbeheer (*Ontkoppelen*), of zet de
automatische koppeling uit. Mag je het USB-apparaat niet openen ("geen toegang"), voeg dan een
udev-regel toe, bijvoorbeeld `/etc/udev/rules.d/60-canon.rules` met
`SUBSYSTEM=="usb", ATTR{idVendor}=="04a9", MODE="0660", TAG+="uaccess"`, voer
`sudo udevadm control --reload` uit en steek de camera opnieuw in.

**Apparatuur: de Canon valt tijdens een lange pauze weg.**
De camera schakelt zichzelf uit na de tijd bij *Automatisch uitschakelen* in het menu. Nightgazer
stuurt tijdens een verbinding geregeld "blijf aan", maar zet die menu-instelling voor een nacht
toch op *Uit* (en gebruik een netadapter of batterijgrip: de batterij gaat bij live view en
lange belichtingen snel leeg). Valt hij toch weg, dan verbindt Nightgazer zelf opnieuw zodra de
camera weer aan is.

**Apparatuur: "Geen beeld van de camera ontvangen na de belichting".**
Staat *Ruisonderdrukking lange sluitertijd* (in het menu) aan, dan maakt de camera na elke opname
een even lange dark en komt het beeld pas daarna: een opname van 300 s duurt dan 600 s. Nightgazer
wacht na het sluiten de belichtingstijd plus 60 s (instelbaar onder *Canon EOS-instellingen* →
*Geavanceerd* → *Wachten op beeld*); dat is bij ruisonderdrukking te kort. Zet die
ruisonderdrukking uit en maak zelf darks (beter voor het stapelen), of verhoog de wachttijd. Een
volle of beveiligde kaart (bij opslag op *Kaart* of *Beide*) geeft ook geen beeld; kies dan
*Computer*.

**Apparatuur: "Zet de modusknop van de camera op M of B".**
In P, Av, Tv en de automatische standen kiest de camera zelf de belichting; Nightgazer weigert
dan. Zet de knop op M (tot 30 s regelt de camera de tijd, langer wordt bulb) of op B (alles bulb).
"Geen scherpstelling?" bij het ontspannen: zet de lens of camera op handmatig scherpstellen (MF).

**Waar meld ik een fout?**
Op [GitHub Issues](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues). Vermeld de
versie (*Instellingen* > *Updates*), je Windows-versie en wat je deed.

## Pooluitlijning

**"Plate solving kan nog niet".**
De meethulp lost op met de sterrencatalogus van *Apparatuur › Plate solving*. Download die eerst
(eenmalig ≈ 26 MB).

**"Punt 2 komt over de meridiaan" / "voorbij uurhoek ±6 uur" / "staat te laag".**
De drie punten worden vooraf gecontroleerd en er beweegt niets. Kies de andere richting (*naar
het westen* in plaats van oosten, of andersom), een kleinere stap, of een ander beginpunt
(*kies*: een uurhoek tussen −3 en +3 uur en een declinatie rond 0 tot +30° werkt op de meeste
balkons). Ligt je vrije hemel aan één kant, begin dan aan die kant en draai naar de meridiaan
toe.

**"De telescoop staat te dicht bij de pool".**
Bij een declinatie boven 60° verschuift het beeld nauwelijks als de uuras draait, dus is de as
niet te meten. Begin lager.

**Een punt wordt overgeslagen of "Te weinig punten opgelost".**
Wolken, of de opname is te kort of onscherp. Verleng de belichting (de 6D op ISO 1600: 2 tot
4 s), stel eerst scherp, en wacht op een opening. Met twee punten komt er een uitkomst zonder
controle.

**De getallen springen tijdens het bijstellen.**
Draai rustig en wacht na elke draai één opname: een opname die tijdens het draaien begon, is
uitgesmeerd of lukt niet. Staat er dat hoogte en azimut slecht uit elkaar te houden zijn, meet
dan opnieuw met een beginpunt dichter bij de meridiaan. Seeing en wind geven ook wat spreiding;
kijk naar het gemiddelde van een paar metingen.

**Na het vastzetten is de fout weer groter.**
Borgschroeven trekken de kop vaak een fractie mee. Draai ze om en om een beetje aan, en meet
dan met *Opnieuw drie punten meten, zonder bijstellen*.

**Links en rechts lijken verkeerd om.**
Links en rechts zijn gezien van **achter** de montering, kijkend naar de pool (op het
noordelijk halfrond is rechts oost). Welke kant een knop op moet om de kop te laten draaien,
verschilt per montering; kijk na een kleine draai of de stip naar het midden loopt.

## Flats

**"Te veel licht" of "Te weinig licht".**
De 6D kan niet korter dan 1/4000 s en voor flats zoekt de assistent niet langer dan 30 s. Te veel
licht: dim het paneel, leg er wit papier of een tweede laag T-shirt over, of wacht (schemer).
Te weinig: paneel feller of een hogere ISO (wel dezelfde als de lights is het mooist).

**Het zoeken springt heen en weer.**
De sluitertijden van de camera gaan in 1/3-stops; valt 45 % ertussen, dan kiest de assistent de
beste stand binnen 30–62 % en gaat door. Blijft het niveau veranderen (een flikkerend paneel,
een wolk bij schemerflats), dan stopt hij na tien pogingen met een melding.

**Veel flats afgekeurd.**
Het licht verandert te snel (schemer) of flikkert. Bij een paneel: kijk of het op batterij of
netstroom anders doet. Bij schemer: begin wat eerder, als de lucht nog licht is.

**"Scheef licht".**
Het paneel ligt niet vlak of de hemel is niet egaal (bij schemer: te dicht bij de zon). Leg het
paneel recht op de tubus, of richt hoger en verder van de zon.

**Stapelen vindt de flats niet.**
Flats en bias moeten in dezelfde nachtmap staan als de lights (de kaart *Flats* schrijft naar
`<nachtmap>/<doel>/FLAT_auto_ISO…` en `<nachtmap>/bias/…`). Dark-flats staan in de verborgen map
`.darkflats` en worden door Nightgazer niet gebruikt.

