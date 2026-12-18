# Vragen en problemen

**Windows zegt "Windows heeft uw pc beschermd".**
De installer is nog niet digitaal ondertekend. Klik *Meer info* en dan *Toch uitvoeren*.

**Mijn virusscanner houdt de installer of een update vast.**
Scanners met cloudanalyse (zoals ESET LiveGuard) houden een nieuw `.exe` een paar minuten
vast. Wacht tot de analyse klaar is en probeer opnieuw. Elke update is een nieuw `.exe`, dus dit
kan bij updates ook gebeuren.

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

**Waar meld ik een fout?**
Op [GitHub Issues](https://github.com/chrisevenhuis2000-ai/astro-assistent/issues). Vermeld de
versie (*Instellingen* > *Updates*), je Windows-versie en wat je deed.
