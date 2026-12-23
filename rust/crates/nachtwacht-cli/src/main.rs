//! `nachtwacht` op de commandoregel: om de Rust-kern op je eigen laptop te proberen
//! naast de gewone app. Leest dezelfde instellingen als de app.

use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use nachtwacht_core::astro::{clock_str, night_for, plan_target, polaris_position};
use nachtwacht_core::{catalog, settings::Settings};
use nachtwacht_imaging::{
    background, calibrate, channels, collimation, color, cosmetic, debayer, drizzle, dualband,
    fits, gradient, hdr, integrate, lines, localnorm, mmt, narrowband, palette, pcc, stack,
    stretch, workflow,
};
use std::process::ExitCode;

mod devices_cmd;
mod extra_cmd;
mod flats_cmd;
mod focus_cmd;
mod guiding_cmd;
mod project_cmd;
mod sequence_cmd;
mod sky_cmd;
mod solve_cmd;
mod subs_cmd;

const HELP: &str = "Nightgazer

Gebruik:
  nightgazer-cli vannacht [JJJJ-MM-DD]  duisternis en maan voor vannacht
  nightgazer-cli doelen [JJJJ-MM-DD]   beste doelen (op score) boven je balkonhorizon
  nightgazer-cli zoek NAAM             zoek in ruim 4000 objecten (M, NGC, IC, Caldwell, bijnaam)
  nightgazer-cli polaris               klokstand van Polaris in de poolzoeker
  nightgazer-cli bewerk IN.fits UIT.fits  achtergrond weg, kleur, groen weg, automatische stretch
      [--ghs D,b,SP]                   GHS in plaats van de automatische stretch
      [--graad N]                      graad van het achtergrondmodel (1..4, standaard 2)
  nightgazer-cli gradient T1.fits T2.fits UIT.fits
                                       Multiscale Gradient Correction (Vicent Peris): T2 is een
                                       groothoekopname van hetzelfde veld, lineair en al op T1
                                       uitgelijnd. Schrijft ook UIT-model.fits.
      [--k 0.2 | --k R,G,B]            schaal van T2 (zoek de beste waarde door te proberen)
      [--lagen N]                      schaal 2^N pixels (standaard 8)
  nightgazer-cli collimatie BEELD.fits  meet de schaduw in een onscherpe ster (donut)

  Defecte kolommen/rijen en banding (methode van Vicent Peris):
  nightgazer-cli lijnen referentie REF.fits SUB1.fits SUB2.fits ...
                                       gemiddelde van NIET uitgelijnde subframes
  nightgazer-cli lijnen zoek REF.fits TABEL.txt
                                       defecte lijnen zoeken; tabel zoals CosmeticCorrection
      [--deels N]                      ook deels defecte lijnen, verschuiving N pixels (50..100)
      [--drempel S] [--deels-drempel S] drempel in sigma (standaard 4 en 4)
  nightgazer-cli lijnen corrigeer IN.fits UIT.fits
      [--tabel TABEL.txt]              alleen deze lijnstukken
      [--alles]                        alle lijnen (bv. banding); met --tabel per stuk
      [--globaal S | --globaal uit]    heldere nevels weggooien boven S sigma (standaard 5)
  nightgazer-cli banding IN.fits UIT.fits  kort voor: lijnen corrigeer --rijen --alles
  Gemeenschappelijk: [--rijen] (rijen in plaats van kolommen) [--lagen N] (standaard 9)
      [--afwijzen S] (sterren per lijn boven S sigma, standaard 2)

  Kalibratie (methode van Vicent Peris, Master Calibration Frames):
  nightgazer-cli master bias|dark|flat UIT.fits FRAMES... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] voor flats: bias en geschaalde dark eraf
      [--afwijzen winsor|sigma|lineair|esd|percentiel|minmax|geen] [--laag L] [--hoog H]
                                       standaard winsor 3/3; flats < 15 stuks percentiel 0.1/0.02
  nightgazer-cli kalibreer UITMAP LIGHTS... (bestanden of een map)
      [--bias MB.fits] [--dark MD.fits] [--flat MF.fits]
      [--geen-optimalisatie]           dark niet schalen (k = 1)
      [--debayer [mhc|bilineair|superpixel]] meteen naar RGB (standaard mhc)
  nightgazer-cli debayer IN.fits UIT.fits [--methode mhc|bilineair|superpixel] [--patroon RGGB]

  Een hele nacht in één keer (lights, darks, flats, bias herkennen; FITS of Canon .CR2):
  nightgazer-cli sessie MAP            masters maken of uit de bibliotheek, kalibreren,
                                       debayeren en stapelen; uitvoer in MAP/nightgazer/
      [--bibliotheek MAP]              masterbibliotheek (standaard <gegevensmap>/masters)
      [--alleen-plan]                  laten zien wat er zou gebeuren, niets doen
      [--filter L,R,G,B | Ha,OIII,...] alleen deze filters (namen zoals in de FITS-header of
                                       kort: L, R, G, B, Ha, OIII, SII; geen = zonder filter)
      Mono of smalband: lights en flats per FILTER (uit de header); per filter een master
      (MAP/nightgazer/<object>_<filter>_stapel.fits), alle masters op één referentie (L, anders
      Hα) gelegd en bijgesneden (<object>_<filter>_uitgelijnd.fits) en een eerste kleurbeeld
      (<object>_kleur.fits: RGB, anders SHO of HOO). Darks en bias gelden voor alle filters.
      Stapelopties (ook bij `nacht`, daar bovenop die uit het tabblad Stapelen):
      [--geen-cosmetisch]              geen cosmetische correctie (standaard aan met een dark)
      [--dark-sigma S | uit]           hete pixels uit de master dark boven S σ (standaard 5)
      [--flat-dood F | uit]            dode pixels: flat < F × omgeving (standaard 0.5)
      [--auto-heet S] [--auto-koud S]  ook per frame zoeken (standaard uit; bv. 6 en 6)
      [--lokaal PX | uit]              lokale normalisatie, rooster PX (64..512, bv. 128)
      [--lokaal-schaal]                ook de schaal lokaal (sterflux), niet alleen het niveau
      [--drizzle bayer|2|2-bayer|3|uit] drizzle van de hoofdgroep (vraagt dithering en
                                       tientallen subs); [--pixfrac F] (standaard 0.8; bayer 1)
      Andere belichtingen van hetzelfde object (bv. 10 s naast 120 s) worden apart gestapeld en
      samengevoegd (HDR), zodat een heldere kern niet uitbrandt.
  nightgazer-cli bibliotheek           masters in de bibliotheek tonen
  nightgazer-cli bibliotheek importeer MAP darks en bias uit MAP als masters toevoegen

  De automatische nacht (zoals in het tabblad Automatisch; ook voor Windows Taakplanner):
  nightgazer-cli nacht [MAP]           nieuwste nacht in MAP (standaard de map uit de app)
                                       per object stapelen, afwerken, JPG + TIFF, mailen
      [--werkstroom NAAM|BESTAND.json] eigen afwerking (standaard die uit de app, anders de
                                       ingebouwde standaardafwerking)
      [--geen-afwerking] [--geen-mail] [--opnieuw] (ook als de nacht al verwerkt is)
      [--geen-project]                 niet ook alle nachten van hetzelfde doel samen stapelen
  nightgazer-cli testmail              testbericht met de mailinstellingen uit de app

  Stapelen:
  nightgazer-cli stapel UIT.fits LIGHTS... (gekalibreerd en gedebayerd; bestanden of een map)
      [--referentie N]                 dit frame (vanaf 1) als referentie; anders automatisch
      [--gewicht ruis|fwhm|geen]       standaard ruis (schonere subs tellen zwaarder)
      [--max-fwhm K]                   subs met FWHM > K × mediaan overslaan (bv. 1.5)
      [--afwijzen winsor|sigma|lineair|esd|percentiel|minmax|geen] [--laag L] [--hoog H]
      [--lokaal PX] [--lokaal-schaal]  lokale normalisatie (rooster PX, 64..512)
      [--drizzle 2|3] [--pixfrac F]    ook UIT-drizzle.fits en UIT-dekking.fits (gedebayerde
                                       frames; Bayer-drizzle kan alleen via `sessie`)
  nightgazer-cli cosmetisch UITMAP FRAMES... gekalibreerde frames (mozaïek of mono, vóór het
                                       debayeren): hete, koude en dode pixels vervangen
      [--dark MD.fits] [--flat MF.fits] kaart uit de masters (--dark-sigma, --flat-dood)
      [--auto-heet S] [--auto-koud S]  per frame zoeken (zonder masters standaard 6 en 6)
      [--patroon RGGB]                 als de header geen BAYERPAT heeft

  Ruis en scherpte (multiscale median transform, lineair of gestretcht):
  nightgazer-cli ruis IN.fits UIT.fits  helderheid en kleurruis apart
      [--drempels 3,2.5,2,1.5,1]       per laag in σ (laag 1 = fijnste)
      [--kleur 5,4,3.5,3,2.5 | --kleur uit]
      [--sterkte 0.95]                 1 = ruis helemaal weg
      [--geen-bescherming]             ook sterren en nevelkern volle sterkte
  nightgazer-cli verscherp IN.fits UIT.fits [--versterking 0,0.3,0.2,0]
                                       per laag; alleen waar signaal is

  Kleur (fotometrische kleurkalibratie met APASS-sterren, lineair beeld):
  nightgazer-cli kleur IN.fits UIT.fits  beeldmidden en schaal uit de NINA-header
      [--ra GRADEN --dec GRADEN]       als de header ze niet heeft
      [--schaal BOOGSEC/PX]            standaard uit FOCALLEN/XPIXSZ, anders 1,845 (731 mm, 6D)
      [--catalogus apass.tsv]          eigen VizieR-TSV in plaats van downloaden
      [--wit zon | B-V,r-V]            witreferentie (standaard de zon, G2V)
      [--verzadiging 0.9]              sterren met hogere piek tellen niet mee

  Dynamisch bereik (lineair in, gestretcht uit):
  nightgazer-cli hdr IN.fits UIT.fits  masked stretch + kleine schalen, CLAHE, deringing
      [--iteraties 40] [--mediaan 0.25] [--herhalingen 5]
      [--clahe 1.7 | --clahe uit] [--straal 64] [--hoeveelheid 0.5]
      [--deringing 0.15]

  Hα + RGB (lineair, geregistreerd; Hα mag het rode kanaal van een dualbandopname zijn):
  nightgazer-cli ha RGB.fits HA.fits UIT.fits
      [--k 4]                          Hα-versterking (1 = zoals breedband-rood)
      [--iteraties 2]                  rondes voor het synthetische rood
      [--achtergrond 0.2]              gezamenlijke stretch
      [--lineair HARGB.fits]           ook het lineaire HaRGB opslaan

  Gradiënt met steunpunten (thin-plate spline; lineair):
  nightgazer-cli gradient-punten IN.fits UIT.fits
      [--punten x,y;x,y;...]           eigen steunpunten (0..1 van breedte en hoogte);
                                       zonder: automatisch gekozen
      [--per-rij 16] [--tolerantie 2] [--vak 0.02] [--gladheid 0.25]
      [--delen]                        delen door het model (vignettering) i.p.v. aftrekken
      [--model MODEL.fits]             het achtergrondmodel ook opslaan

  Deconvolutie (Richardson-Lucy; lineair):
  nightgazer-cli deconvolutie IN.fits UIT.fits
                                       PSF gemeten aan de sterren in het beeld
      [--fwhm PX [--beta 4]]           eigen PSF (Moffat) in plaats van meten
      [--iteraties 20] [--regularisatie 0.002] [--ruisdrempel 2]
      [--sterbescherming 1] [--hoeveelheid 1] [--per-kanaal]

  Ruis met non-local means (naast `ruis`, de MMT-ruisreductie):
  nightgazer-cli ruis-nlm IN.fits UIT.fits [--helderheid 0.8] [--kleur 2] [--patch 2]
      [--zoekstraal 8] [--hoeveelheid 1] [--sterbescherming 0.5]
      [--gestretcht]                   het beeld is al gestretcht (standaard: lineair)

  Sterren apart (klassiek, zonder neuraal netwerk):
  nightgazer-cli sterren-weg IN.fits STERLOOS.fits STERREN.fits
      [--drempel 5] [--groei 1.15] [--rand 2] [--max 80] [--geen-ruis] [--gestretcht]

  Een eigen AI-model draaien (ONNX-bestand; Nightgazer levert geen model mee):
  nightgazer-cli ai-model info MODEL.onnx         wat het model als invoer verwacht
  nightgazer-cli ai-model IN.fits UIT.fits --model MODEL.onnx
      [--sterren STERREN.fits]         het model geeft het beeld zonder sterren; bewaar de sterren
      [--tegel 256] [--overlap 32] [--bereik 0..1|-1..1] [--hoeveelheid 1]
      [--niet-rekken]                  lineair beeld niet tijdelijk stretchen voor het model
      [--gestretcht]                   het beeld is al gestretcht (standaard: lineair)
  nightgazer-cli sterren-terug STERLOOS.fits STERREN.fits UIT.fits
      [--hoeveelheid 1] [--menging automatisch|optellen|screen]
      [--gestretcht]                   beide bestanden gestretcht (automatisch = screen)

  Kanalen combineren (mono en smalband; lineaire masters, even groot of met --uitlijnen):
  nightgazer-cli kanalen UIT.fits --r R.fits --g G.fits --b B.fits [--l L.fits]
      [--gelijk uit|achtergrond|fit]   achtergronden gelijk (standaard) of lineaire fit
      [--referentie r|g|b]             kanaal waar de fit naartoe gaat (standaard g)
      [--gewichten 1,1,1]              per kanaal
      [--uitlijnen]                    eerst op elkaar leggen (L, anders Hα, anders de beste)
      Met --l: daarna LRGB (zie hieronder); de uitvoer is dan gestretcht.
  nightgazer-cli palet UIT.fits sho|hoo|hso|osh|eigen --ha HA.fits --oiii OIII.fits [--sii SII.fits]
      [--formule 'R;G;B']              eigen formule: per uitgang Hα,OIII,SII, bv.
                                       '0.2,0,0.8;0.7,0.3,0;0,1,0'
      [--balans uit|signaal|stretch]   zwakke OIII/SII op gelijke hoogte (standaard signaal)
      [--gewichten 1,1,1]              Hα, OIII, SII na de balans
      [--groen 0.5] [--goud 0.5] [--magenta 0.5] kleurtoon-selectief (0..1)
      [--sterren [--r R --g G --b B] [--sterren-hoeveelheid 1]]
                                       natuurlijke sterkleuren uit RGB, anders witte sterren
      [--uitlijnen]
  nightgazer-cli lrgb L.fits RGB.fits UIT.fits
      [--gewicht 1]                    aandeel van L in de helderheid (0..1)
      [--verzadiging 1] [--kleurruis 0.3] (0..1) [--kleur-vast] [--uitlijnen]
      [--niet-strekken]                weigeren in plaats van lineaire invoer te strekken
  nightgazer-cli dualband IN.fits UIT  Hα en OIII uit een kleurenopname met dualbandfilter;
                                       schrijft UIT-ha.fits, UIT-oiii.fits en UIT-hoo.fits
      [--matrix '1,0.06;0.08,0.70;0.03,0.55'] respons R;G;B op Hα,OIII (benadering!)
      [--geen-correctie]               eenvoudig: Hα = R, OIII = (G+B)/2
      [--geen-ruisweging]              alle kanalen even zwaar
      [--cfa [--patroon RGGB]]         uit het mozaïek (halve resolutie, geen interpolatie)
      [--palet hoo|eigen|geen] [--formule ...] [--balans ...] [--sterren]

  Werkstroom (bewaard in het tabblad Bewerken):
  nightgazer-cli werkstroom IN.fits UIT.fits STAPPEN.json
                                       dezelfde stappen op het volle beeld; ook een PNG.
                                       Haalt hij sterren weg zonder ze terug te zetten, dan
                                       komt de sterrenlaag in UIT.sterren.fits.

  Snelheid meten (synthetische beelden, niets van jou nodig):
  nightgazer-cli snelheid              tijd van elke stap op een testbeeld van 20 MP
      [--mp 20]                        grootte van het testbeeld in megapixels
      [--stappen stap:ruis,scherm,...] alleen metingen die zo beginnen
      [--frames 6]                     frames voor de kleine stapel (van mp/4 elk)
      [--kernen N]                     aantal threads (standaard alle kernen)
      [--json UIT.json]                ook als JSON opslaan
  Per meting: seconden, megapixels per seconde en (Linux) het extra geheugen op het
  hoogtepunt van die stap.
";

fn local(t: DateTime<Utc>) -> String {
    t.with_timezone(&Local).format("%H:%M").to_string()
}

fn opt(t: Option<DateTime<Utc>>) -> String {
    t.map(local).unwrap_or_else(|| "-".into())
}

fn noon_of(arg: Option<&String>) -> Result<DateTime<Utc>, String> {
    let day = match arg {
        Some(s) => {
            NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| format!("ongeldige datum: {s}"))?
        }
        None => Local::now().date_naive(),
    };
    let noon = day.and_hms_opt(12, 0, 0).unwrap();
    Ok(Local
        .from_local_datetime(&noon)
        .earliest()
        .unwrap()
        .with_timezone(&Utc))
}

fn run(args: &[String]) -> Result<(), String> {
    let s = Settings::load_default();
    let loc = s.location();
    match args.first().map(String::as_str) {
        Some("vannacht") => {
            let n = night_for(loc.lat, loc.lon, loc.elevation, noon_of(args.get(1))?);
            println!("{} ({:.2}, {:.2})", loc.name, loc.lat, loc.lon);
            println!("Zon onder {}  op {}", local(n.sunset), local(n.sunrise));
            match (n.dark_start, n.dark_end) {
                (Some(a), Some(b)) => println!(
                    "Echt donker {} - {} ({:.1} uur)",
                    local(a),
                    local(b),
                    n.dark_hours
                ),
                _ => println!("Het wordt niet echt donker (zon blijft boven -18°)"),
            }
            println!(
                "Maan {:.0}% {}, op {}  onder {}; donker zonder maan {:.1} uur",
                n.moon_illum,
                if n.moon_waxing { "wassend" } else { "afnemend" },
                opt(n.moonrise),
                opt(n.moonset),
                n.moonless_dark_hours
            );
        }
        Some("doelen") => {
            let n = night_for(loc.lat, loc.lon, loc.elevation, noon_of(args.get(1))?);
            let (hz, optics) = (s.horizon(), s.optics());
            let own = s.own_targets();
            let mut plans: Vec<_> = catalog::targets()
                .iter()
                .chain(own.iter())
                .map(|t| plan_target(t, loc.lat, loc.lon, loc.elevation, &n, &hz, &optics))
                .filter(|p| p.usable_hours > 0.0)
                .collect();
            let score =
                |p: &nachtwacht_core::astro::TargetPlan| nachtwacht_core::plan::score(p, &n);
            plans.sort_by(|a, b| score(b).total_cmp(&score(a)));
            println!(
                "{:<34} {:>5} {:>5} {:>6} {:>6} {:>6}",
                "Doel", "score", "uren", "flip", "max°", "maan°"
            );
            for p in plans.iter().take(15) {
                println!(
                    "{:<34} {:>5.0} {:>5.1} {:>6} {:>6.0} {:>6.0}",
                    p.target.label(),
                    score(p),
                    p.usable_hours,
                    opt(p.transit),
                    p.max_alt,
                    p.moon_sep
                );
            }
        }
        Some("zoek") => {
            let q = args[1..].join(" ");
            if q.trim().is_empty() {
                return Err(
                    "gebruik: nightgazer-cli zoek NAAM (bijv. M101, NGC 7000, Rozetnevel)".into(),
                );
            }
            for f in catalog::search(&q, 15) {
                let t = &f.target;
                println!(
                    "{:<34} {:<18} RA {:>8.4} h  Dec {:>+8.3}°  {:<12} {}",
                    t.label(),
                    t.kind,
                    t.ra_h,
                    t.dec_d,
                    format!("{:.0}' × {:.0}'", t.size_w, t.size_h),
                    f.aliases
                        .iter()
                        .take(2)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
        }
        Some("polaris") => {
            let p = polaris_position(loc.lat, loc.lon, Utc::now());
            println!(
                "Polaris in de poolzoeker: {} uur (blote oog: {} uur)",
                clock_str(p.clock_scope),
                clock_str(p.clock_sky)
            );
            println!(
                "Uurhoek {:.2} h, afstand tot de pool {:.3}°",
                p.hour_angle_h, p.distance_deg
            );
        }
        Some("bewerk") => {
            let (inp, out) = match (args.get(1), args.get(2)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(HELP.into()),
            };
            let mut degree = 2;
            let mut ghs = None;
            let mut i = 3;
            while i < args.len() {
                match args[i].as_str() {
                    "--graad" => {
                        degree = args
                            .get(i + 1)
                            .and_then(|v| v.parse().ok())
                            .ok_or("--graad N")?
                    }
                    "--ghs" => {
                        let v: Vec<f64> = args
                            .get(i + 1)
                            .ok_or("--ghs D,b,SP")?
                            .split(',')
                            .filter_map(|x| x.parse().ok())
                            .collect();
                        if v.len() != 3 {
                            return Err("--ghs verwacht D,b,SP, bv. 6,2,0.05".into());
                        }
                        ghs = Some(stretch::Ghs {
                            d: v[0],
                            b: v[1],
                            sp: v[2],
                            lp: 0.0,
                            hp: 1.0,
                        });
                    }
                    o => return Err(format!("onbekende optie {o}")),
                }
                i += 2;
            }
            let (mut img, header) = fits::read(inp).map_err(|e| e.to_string())?;
            background::subtract_background(
                &mut img,
                &background::BackgroundOptions {
                    degree,
                    ..Default::default()
                },
            );
            color::neutralize_background(&mut img);
            img.clamp01();
            match ghs {
                Some(g) => g.apply(&mut img),
                None => stretch::auto_stretch(&mut img, false, 0.25),
            }
            color::remove_green(&mut img, 1.0);
            img.clamp01();
            fits::write(out, &img, Some(&header)).map_err(|e| e.to_string())?;
            println!(
                "Klaar: {out} ({}x{}, {} kanalen)",
                img.width, img.height, img.channels
            );
        }
        Some("gradient") => {
            let (t1p, t2p, out) = match (args.get(1), args.get(2), args.get(3)) {
                (Some(a), Some(b), Some(c)) => (a, b, c),
                _ => return Err(HELP.into()),
            };
            let mut opt = gradient::MgcOptions::default();
            let mut i = 4;
            while i < args.len() {
                let v = args
                    .get(i + 1)
                    .ok_or(format!("waarde ontbreekt na {}", args[i]))?;
                match args[i].as_str() {
                    "--k" => {
                        let ks: Vec<f32> = v.split(',').filter_map(|x| x.parse().ok()).collect();
                        opt.k = match ks.as_slice() {
                            [k] => [*k; 3],
                            [r, g, b] => [*r, *g, *b],
                            _ => return Err("--k verwacht één getal of R,G,B".into()),
                        };
                    }
                    "--lagen" => opt.layers = v.parse().map_err(|_| "--lagen N")?,
                    o => return Err(format!("onbekende optie {o}")),
                }
                i += 2;
            }
            let (t1, header) = fits::read(t1p).map_err(|e| e.to_string())?;
            let (t2, _) = fits::read(t2p).map_err(|e| e.to_string())?;
            let (img, model) = gradient::correct(&t1, &t2, &opt)?;
            fits::write(out, &img, Some(&header)).map_err(|e| e.to_string())?;
            let model_path = out
                .trim_end_matches(".fits")
                .trim_end_matches(".fit")
                .to_string()
                + "-model.fits";
            fits::write(&model_path, &model, None).map_err(|e| e.to_string())?;
            println!(
                "Klaar: {out} (model: {model_path}, k = {:?}, lagen = {})",
                opt.k, opt.layers
            );
        }
        Some("lijnen") => lines_cmd(&args[1..])?,
        Some("master") => master_cmd(&args[1..])?,
        Some("kalibreer") => calibrate_cmd(&args[1..])?,
        Some("debayer") => debayer_cmd(&args[1..])?,
        Some("stapel") => stack_cmd(&args[1..])?,
        Some("cosmetisch") => cosmetic_cmd(&args[1..])?,
        Some("sessie") => session_cmd(&args[1..])?,
        Some("nacht") => night_cmd(&args[1..])?,
        Some("testmail") => testmail_cmd()?,
        Some("bibliotheek") => library_cmd(&args[1..])?,
        Some("ruis") => denoise_cmd(&args[1..])?,
        Some("verscherp") => sharpen_cmd(&args[1..])?,
        Some("kleur") => pcc_cmd(&args[1..])?,
        Some("hdr") => hdr_cmd(&args[1..])?,
        Some("ha") => ha_cmd(&args[1..])?,
        Some("werkstroom") => workflow_cmd(&args[1..])?,
        Some("gradient-punten") => gradient_points_cmd(&args[1..])?,
        Some("deconvolutie") => deconv_cmd(&args[1..])?,
        Some("ruis-nlm") => nlm_cmd(&args[1..])?,
        Some("sterren-weg") => stars_out_cmd(&args[1..])?,
        Some("ai-model") => ai_model_cmd(&args[1..])?,
        Some("sterren-terug") => stars_back_cmd(&args[1..])?,
        Some("kanalen") => channels_cmd(&args[1..])?,
        Some("palet") => palette_cmd(&args[1..])?,
        Some("lrgb") => lrgb_cmd(&args[1..])?,
        Some("dualband") => dualband_cmd(&args[1..])?,
        Some("snelheid") => speed_cmd(&args[1..])?,
        Some("banding") => {
            let mut a: Vec<String> = vec!["corrigeer".into()];
            a.extend(args[1..].iter().cloned());
            a.extend(["--rijen".into(), "--alles".into()]);
            lines_cmd(&a)?
        }
        Some("collimatie") => {
            let path = args.get(1).ok_or_else(|| HELP.to_string())?;
            let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
            let g = collimation::Gray::from_fits_bytes(&bytes).map_err(|e| e.to_string())?;
            let r = collimation::analyse(&g, 900);
            if r.ok {
                println!(
                    "Buitenrand ({:.2}, {:.2}) r {:.2} · gat ({:.2}, {:.2}) r {:.2}",
                    r.outer_xy.0, r.outer_xy.1, r.outer_r, r.inner_xy.0, r.inner_xy.1, r.inner_r
                );
                println!(
                    "Afwijking {:.2}% ({}) · richting {} ({:.1}°)",
                    r.offset_frac * 100.0,
                    r.quality(),
                    collimation::direction_word(r.angle_deg),
                    r.angle_deg
                );
            }
            println!("{}", r.message);
        }
        Some("guiding") => guiding_cmd::run(&args[1..], &s)?,
        Some("sequentie") => sequence_cmd::run(&args[1..], &s)?,
        Some(c) if devices_cmd::COMMANDS.contains(&c) => devices_cmd::run(c, &args[1..], &s)?,
        Some(c) if focus_cmd::COMMANDS.contains(&c) => focus_cmd::run(c, &args[1..], &s)?,
        Some(c) if solve_cmd::COMMANDS.contains(&c) => solve_cmd::run(c, &args[1..], &s)?,
        Some(c) if flats_cmd::COMMANDS.contains(&c) => flats_cmd::run(c, &args[1..], &s)?,
        Some(c) if project_cmd::COMMANDS.contains(&c) => project_cmd::run(&args[1..], &s)?,
        Some(c) if sky_cmd::COMMANDS.contains(&c) => sky_cmd::run(c, &args[1..], &s)?,
        Some(c) if extra_cmd::COMMANDS.contains(&c) => {
            let (pos, fl) = split_flags(&args[1..], &[], &[])?;
            let mut s = s;
            extra_cmd::run(c, &pos, &fl, &mut s)?
        }
        Some(c) if subs_cmd::COMMANDS.contains(&c) => {
            let (pos, fl) = split_flags(&args[1..], &["opzij", "veld"], &[])?;
            subs_cmd::run(&pos, &fl)?
        }
        _ => {
            return Err(format!(
                "{HELP}\n{}{}{}{}{}{}{}{}{}{}",
                devices_cmd::HELP,
                focus_cmd::HELP,
                flats_cmd::HELP,
                project_cmd::HELP,
                guiding_cmd::HELP,
                solve_cmd::HELP,
                sky_cmd::HELP,
                subs_cmd::HELP,
                extra_cmd::HELP,
                sequence_cmd::HELP
            ))
        }
    }
    Ok(())
}

fn stem(path: &str) -> String {
    let p = std::path::Path::new(path);
    match p.extension() {
        Some(_) => p.with_extension("").to_string_lossy().into_owned(),
        None => path.to_string(),
    }
}

/// `nightgazer-cli lijnen ...`: referentie, zoek, corrigeer.
fn lines_cmd(args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str);
    if sub == Some("referentie") {
        let out = args.get(1).ok_or_else(|| HELP.to_string())?;
        let ins = &args[2..];
        if ins.len() < 2 {
            return Err("geef minstens twee subframes".into());
        }
        let mut frames = vec![];
        let mut header = None;
        for f in ins {
            let (img, h) = fits::read(f).map_err(|e| format!("{f}: {e}"))?;
            header.get_or_insert(h);
            frames.push(img);
        }
        let reff = lines::integrate_mean(&frames)?;
        fits::write(out, &reff, header.as_ref()).map_err(|e| e.to_string())?;
        println!("Referentie van {} subframes: {out}", frames.len());
        return Ok(());
    }
    let (a, b) = match (args.get(1), args.get(2)) {
        (Some(a), Some(b)) => (a, b),
        _ => return Err(HELP.into()),
    };
    let mut o = lines::Options::default();
    let (mut thr, mut pthr, mut shift, mut table_path, mut all) =
        (4.0f32, 4.0f32, None, None, false);
    let mut i = 3;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--rijen" => {
                o.axis = lines::Axis::Rows;
                i += 1;
                continue;
            }
            "--alles" => {
                all = true;
                i += 1;
                continue;
            }
            _ => {}
        }
        let v = args
            .get(i + 1)
            .ok_or(format!("waarde ontbreekt na {flag}"))?;
        let num = |v: &str| v.parse::<f32>().map_err(|_| format!("{flag}: geen getal"));
        match flag {
            "--lagen" => o.layers = v.parse().map_err(|_| "--lagen N")?,
            "--afwijzen" => o.reject = num(v)?,
            "--globaal" => o.global_reject = if v == "uit" { None } else { Some(num(v)?) },
            "--drempel" => thr = num(v)?,
            "--deels-drempel" => pthr = num(v)?,
            "--deels" => shift = Some(v.parse::<usize>().map_err(|_| "--deels N")?),
            "--tabel" => table_path = Some(v.clone()),
            _ => return Err(format!("onbekende optie {flag}")),
        }
        i += 2;
    }
    match sub {
        Some("zoek") => {
            let (img, _) = fits::read(a).map_err(|e| e.to_string())?;
            // kleurbeeld: op de som van de kanalen zoeken
            let mut plane = vec![0.0f32; img.plane_len()];
            for c in 0..img.channels {
                for (p, v) in plane.iter_mut().zip(img.plane(c)) {
                    *p += *v;
                }
            }
            let (w, h) = (img.width, img.height);
            let e = lines::detect_entire(&plane, w, h, &o, thr);
            let pd = shift.map(|s| lines::detect_partial(&plane, w, h, &o, s, pthr));
            let len = if o.axis == lines::Axis::Rows { w } else { h };
            let table = lines::defect_table(&e, pd.as_ref(), &o, len);
            std::fs::write(b, lines::format_table(&table)).map_err(|e| e.to_string())?;
            // lijnmodel als beeld: elke lijn zijn mediaan
            let mut model = nachtwacht_imaging::Image::new(w, h, 1);
            for y in 0..h {
                for x in 0..w {
                    let k = if o.axis == lines::Axis::Rows { y } else { x };
                    model.data[y * w + x] = e.line_median[k];
                }
            }
            let mp = stem(b) + "-lijnmodel.fits";
            fits::write(&mp, &model, None).map_err(|e| e.to_string())?;
            println!(
                "{} defecte lijnstukken ({} hele lijnen{}) -> {b} (lijnmodel: {mp})",
                table.len(),
                e.defects.len(),
                pd.map(|p| format!(", {} begin/eindpunten", p.origins.len()))
                    .unwrap_or_default()
            );
        }
        Some("corrigeer") => {
            let table = match &table_path {
                Some(t) => lines::parse_table(
                    &std::fs::read_to_string(t).map_err(|e| format!("{t}: {e}"))?,
                ),
                None => vec![],
            };
            if table.is_empty() && !all {
                return Err("geef --tabel of --alles".into());
            }
            let (mut img, header) = fits::read(a).map_err(|e| e.to_string())?;
            let before = lines::line_noise(img.plane(0), img.width, img.height, o.axis);
            let pattern = lines::correct(&mut img, &o, &table, all);
            let after = lines::line_noise(img.plane(0), img.width, img.height, o.axis);
            fits::write(b, &img, Some(&header)).map_err(|e| e.to_string())?;
            let pp = stem(b) + "-patroon.fits";
            fits::write(&pp, &pattern, None).map_err(|e| e.to_string())?;
            println!(
                "Klaar: {b} (patroon: {pp}); spreiding van de lijnen {before:.6} -> {after:.6}"
            );
        }
        _ => return Err(HELP.into()),
    }
    Ok(())
}

/// Losse argumenten en `--vlag waarde` scheiden. `flags` zonder waarde staan in `bare`.
fn split_flags(
    args: &[String],
    bare: &[&str],
    optional_value: &[&str],
) -> Result<(Vec<String>, std::collections::HashMap<String, String>), String> {
    let mut pos = vec![];
    let mut fl = std::collections::HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(name) = a.strip_prefix("--") {
            let next = args.get(i + 1).filter(|v| !v.starts_with("--"));
            if bare.contains(&name) {
                fl.insert(name.to_string(), String::new());
            } else if optional_value.contains(&name) {
                match next {
                    Some(v) if debayer::Method::parse(v).is_some() => {
                        fl.insert(name.to_string(), v.clone());
                        i += 1;
                    }
                    _ => {
                        fl.insert(name.to_string(), String::new());
                    }
                }
            } else {
                let v = next.ok_or_else(|| format!("--{name} mist een waarde"))?;
                fl.insert(name.to_string(), v.clone());
                i += 1;
            }
        } else {
            pos.push(a.clone());
        }
        i += 1;
    }
    Ok((pos, fl))
}

fn fnum(fl: &std::collections::HashMap<String, String>, k: &str) -> Result<Option<f32>, String> {
    fl.get(k)
        .map(|v| {
            v.parse::<f32>()
                .map_err(|_| format!("--{k}: geen getal: {v}"))
        })
        .transpose()
}

type Flags = std::collections::HashMap<String, String>;

/// Getal of "uit" (= `None`).
fn num_or_off(fl: &Flags, k: &str, cur: Option<f32>) -> Result<Option<f32>, String> {
    match fl.get(k).map(String::as_str) {
        None => Ok(cur),
        Some("uit") => Ok(None),
        Some(v) => v
            .parse::<f32>()
            .map(Some)
            .map_err(|_| format!("--{k}: geen getal: {v}")),
    }
}

/// De vlaggen voor cosmetische correctie.
fn cosmetic_flags(
    fl: &Flags,
    mut c: cosmetic::CosmeticOptions,
) -> Result<cosmetic::CosmeticOptions, String> {
    if fl.contains_key("geen-cosmetisch") {
        return Ok(cosmetic::CosmeticOptions::OFF);
    }
    c.dark_sigma = num_or_off(fl, "dark-sigma", c.dark_sigma)?;
    c.flat_dead = num_or_off(fl, "flat-dood", c.flat_dead)?;
    c.auto_hot = num_or_off(fl, "auto-heet", c.auto_hot)?;
    c.auto_cold = num_or_off(fl, "auto-koud", c.auto_cold)?;
    Ok(c)
}

/// `--lokaal PX|uit` en `--lokaal-schaal`.
fn local_norm_flags(
    fl: &Flags,
    cur: Option<localnorm::LocalNormOptions>,
) -> Result<Option<localnorm::LocalNormOptions>, String> {
    let mut ln = match fl.get("lokaal").map(String::as_str) {
        None => cur,
        Some("uit") => None,
        Some(v) => Some(localnorm::LocalNormOptions {
            grid: v
                .parse::<usize>()
                .ok()
                .filter(|g| (64..=512).contains(g))
                .ok_or("--lokaal: rooster in pixels, 64..512")?,
            ..cur.unwrap_or_default()
        }),
    };
    if fl.contains_key("lokaal-schaal") {
        ln.get_or_insert_with(Default::default).scale = true;
    }
    Ok(ln)
}

/// `--drizzle bayer|2|2-bayer|3|uit` en `--pixfrac F`.
fn drizzle_flags(
    fl: &Flags,
    cur: Option<drizzle::DrizzleOptions>,
) -> Result<Option<drizzle::DrizzleOptions>, String> {
    let mut d = match fl.get("drizzle").map(String::as_str) {
        None => cur,
        Some("uit") => None,
        Some("bayer") => Some(drizzle::DrizzleOptions::bayer_1x()),
        Some(v) => {
            let (n, bayer) = match v.strip_suffix("-bayer") {
                Some(n) => (n, true),
                None => (v, false),
            };
            let scale = n
                .parse::<u32>()
                .ok()
                .filter(|s| (1..=3).contains(s))
                .ok_or("--drizzle: bayer, 2, 2-bayer, 3 of uit")?;
            Some(drizzle::DrizzleOptions {
                scale,
                bayer,
                ..Default::default()
            })
        }
    };
    if let Some(pf) = fnum(fl, "pixfrac")? {
        if !(0.1..=1.0).contains(&pf) {
            return Err("--pixfrac: 0.1..1".into());
        }
        match d.as_mut() {
            Some(d) => d.pixfrac = pf,
            None => return Err("--pixfrac hoort bij --drizzle".into()),
        }
    }
    Ok(d)
}

const STACK_BARE: [&str; 2] = ["geen-cosmetisch", "lokaal-schaal"];

/// Stapelinstellingen uit de vlaggen, bovenop `base`.
fn session_options(
    fl: &Flags,
    base: nachtwacht_imaging::session::Options,
) -> Result<nachtwacht_imaging::session::Options, String> {
    Ok(nachtwacht_imaging::session::Options {
        cosmetic: cosmetic_flags(fl, base.cosmetic)?,
        local_norm: local_norm_flags(fl, base.local_norm)?,
        drizzle: drizzle_flags(fl, base.drizzle)?,
        rejection: if ["afwijzen", "laag", "hoog"]
            .iter()
            .any(|k| fl.contains_key(*k))
        {
            Some(rejection_from(
                fl,
                base.rejection
                    .unwrap_or(nachtwacht_imaging::stack::StackOptions::default().rejection),
            )?)
        } else {
            base.rejection
        },
        select: select_flags(fl, base.select)?,
    })
}

/// `--keur standaard|streng|uit` en de losse grenzen (`uit` zet een grens uit).
fn select_flags(
    fl: &Flags,
    base: nachtwacht_imaging::subframes::Rules,
) -> Result<nachtwacht_imaging::subframes::Rules, String> {
    use nachtwacht_imaging::subframes::Rules;
    let mut r = match fl.get("keur").map(String::as_str) {
        None => base,
        Some("standaard") => Rules::default(),
        Some("streng") => Rules::strict(),
        Some("uit") => Rules::NONE,
        Some(x) => return Err(format!("--keur: standaard, streng of uit (niet {x})")),
    };
    r.max_fwhm_ratio = num_or_off(fl, "max-fwhm", r.max_fwhm_ratio)?;
    r.max_eccentricity = num_or_off(fl, "max-ecc", r.max_eccentricity)?;
    r.min_stars_ratio = num_or_off(fl, "min-sterren", r.min_stars_ratio)?;
    r.max_background_ratio = num_or_off(fl, "max-achtergrond", r.max_background_ratio)?;
    r.max_noise_ratio = num_or_off(fl, "max-ruis", r.max_noise_ratio)?;
    Ok(r)
}

/// Samenvatting van de nieuwe stapelstappen voor `sessie` en `nacht`.
fn print_extras(out: &nachtwacht_imaging::session::Outcome) {
    for l in out.filter_lines() {
        println!("{l}");
    }
    if let Some(c) = &out.cosmetic {
        println!(
            "Cosmetisch: kaart {} heet + {} dood; per frame gemiddeld {:.0}, hoogst {} vervangen{}",
            c.map_hot,
            c.map_dead,
            c.mean,
            c.max,
            if c.auto > 0 {
                format!(" ({} automatisch gevonden)", c.auto)
            } else {
                String::new()
            }
        );
    } else {
        println!("Cosmetisch: niet gedaan (geen master dark en geen automatisch zoeken)");
    }
    if out.options.local_norm.is_some() {
        println!("Lokale normalisatie: {} frames", out.local_norm);
    }
    if let Some(d) = &out.dither {
        println!(
            "Dithering: spreiding {:.1} px, subpixelfasen {:.0}%, Bayer-fasen {:.0}%",
            d.spread,
            100.0 * d.phase_cover,
            100.0 * d.bayer_cover
        );
    }
    if let Some(r) = &out.drizzle {
        println!(
            "Drizzle {}: pixfrac {:.2}, {} frames, dekking min {:.1} / mediaan {:.1}, gaten {} ({:.3}%), afgewezen {:.2}%",
            drizzle::DrizzleOptions { scale: r.scale, bayer: r.bayer, ..Default::default() }.label(),
            r.pixfrac,
            r.frames,
            r.coverage_min,
            r.coverage_median,
            r.holes,
            100.0 * r.hole_fraction,
            100.0 * r.rejected
        );
    }
    for n in &out.notes {
        println!("Let op: {n}");
    }
}

/// `nightgazer-cli cosmetisch UITMAP FRAMES...`
fn cosmetic_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let dir = std::path::PathBuf::from(pos.first().ok_or("UITMAP ontbreekt")?);
    let paths = integrate::expand_paths(&pos[1..]).map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Err("geen frames opgegeven".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let rd = |k: &str| -> Result<Option<nachtwacht_imaging::Image>, String> {
        fl.get(k)
            .map(|p| fits::read(p).map(|x| x.0).map_err(|e| format!("{p}: {e}")))
            .transpose()
    };
    let (dark, flat) = (rd("dark")?, rd("flat")?);
    let mut base = cosmetic::CosmeticOptions::default();
    if dark.is_none() && flat.is_none() {
        base.auto_hot = Some(6.0);
        base.auto_cold = Some(6.0);
    }
    let o = cosmetic_flags(&fl, base)?;
    if o.is_off() {
        return Err("alles staat uit".into());
    }
    let pattern = fl
        .get("patroon")
        .map(|p| debayer::Bayer::parse(p).ok_or(format!("ongeldig patroon {p}")))
        .transpose()?;
    let mut map: Option<cosmetic::DefectMap> = None;
    let mut total = 0usize;
    for p in &paths {
        let (mut img, mut hdr) = fits::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if img.channels != 1 {
            return Err(format!(
                "{}: al gedebayerd; cosmetische correctie hoort vóór het debayeren",
                p.display()
            ));
        }
        let bayer = pattern.or_else(|| debayer::Bayer::from_header(&hdr));
        if map.is_none() && (dark.is_some() || flat.is_some()) {
            let m = cosmetic::defects_from_masters(dark.as_ref(), flat.as_ref(), bayer, &o);
            if (m.width, m.height) != (img.width, img.height) {
                return Err("masters en frames hebben een ander formaat".into());
            }
            println!(
                "Kaart: {} hete en {} dode pixels",
                m.hot.len(),
                m.dead.len()
            );
            map = Some(m);
        }
        let r = cosmetic::correct(&mut img, bayer, map.as_ref(), &o);
        total += r.total();
        hdr.set("COSMETIC", r.total().to_string());
        let name = p.file_stem().unwrap_or_default().to_string_lossy();
        let out = dir.join(format!("{name}_cos.fits"));
        fits::write(&out, &img, Some(&hdr)).map_err(|e| e.to_string())?;
        println!(
            "{}: {} vervangen (kaart {}, heet {}, koud {})",
            out.display(),
            r.total(),
            r.from_map,
            r.auto_hot,
            r.auto_cold
        );
    }
    println!(
        "Klaar: {} frames, gemiddeld {:.0} pixels per frame",
        paths.len(),
        total as f64 / paths.len() as f64
    );
    Ok(())
}

/// `nightgazer-cli master bias|dark|flat UIT.fits FRAMES...`
fn master_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let kind = match pos.first().map(String::as_str) {
        Some("bias") => calibrate::Kind::Bias,
        Some("dark") => calibrate::Kind::Dark,
        Some("flat") => calibrate::Kind::Flat,
        _ => return Err("gebruik: master bias|dark|flat UIT.fits FRAMES...".into()),
    };
    let out = pos.get(1).ok_or("UIT.fits ontbreekt")?;
    let paths = integrate::expand_paths(&pos[2..]).map_err(|e| e.to_string())?;
    if paths.len() < 2 {
        return Err("minstens twee frames nodig".into());
    }
    let rej = rejection_from(&fl, calibrate::default_rejection(kind, paths.len()))?;
    let masters = calibrate::Masters::load(
        fl.get("bias").map(String::as_str),
        fl.get("dark").map(String::as_str),
        None,
        true,
    )
    .map_err(|e| e.to_string())?;
    if kind != calibrate::Kind::Flat && (masters.bias.is_some() || masters.dark.is_some()) {
        return Err(
            "--bias/--dark horen alleen bij flats; bias en dark blijven met pedestal".into(),
        );
    }
    println!("{} frames, afwijzing {rej:?}", paths.len());
    let (res, header, ks) =
        calibrate::make_master(kind, &paths, rej, &masters, |m| eprint!("\r{m:<40}"))
            .map_err(|e| e.to_string())?;
    eprintln!();
    fits::write(out, &res.image, Some(&header)).map_err(|e| e.to_string())?;
    if kind == calibrate::Kind::Flat && masters.dark.is_some() {
        let ks: Vec<String> = ks.iter().map(|k| format!("{k:.4}")).collect();
        println!("dark-schaling per flat: {}", ks.join(" "));
    }
    let (m, mad) = nachtwacht_imaging::stats::median_mad(&res.image.data);
    println!(
        "Klaar: {out}; mediaan {m:.5}, ruis {:.5}; afgewezen {:.2}% laag, {:.2}% hoog",
        1.4826 * mad,
        100.0 * res.rejected_low,
        100.0 * res.rejected_high
    );
    Ok(())
}

/// `nightgazer-cli kalibreer UITMAP LIGHTS...`
fn calibrate_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["geen-optimalisatie"], &["debayer"])?;
    let dir = std::path::PathBuf::from(pos.first().ok_or("UITMAP ontbreekt")?);
    let paths = integrate::expand_paths(&pos[1..]).map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Err("geen lights opgegeven".into());
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let masters = calibrate::Masters::load(
        fl.get("bias").map(String::as_str),
        fl.get("dark").map(String::as_str),
        fl.get("flat").map(String::as_str),
        !fl.contains_key("geen-optimalisatie"),
    )
    .map_err(|e| e.to_string())?;
    let method = match fl.get("debayer").map(String::as_str) {
        None => None,
        Some("") => Some(debayer::Method::Mhc),
        Some(m) => Some(debayer::Method::parse(m).ok_or(format!("onbekende methode {m}"))?),
    };
    for p in &paths {
        let (mut img, mut hdr) = fits::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let ks = masters
            .calibrate(&mut img)
            .map_err(|e| format!("{}: {e}", p.display()))?;
        if let Some(m) = method {
            let b = debayer::Bayer::from_header(&hdr)
                .ok_or(format!("{}: geen BAYERPAT in de header", p.display()))?;
            img = debayer::debayer(&img.data, img.width, img.height, b, m);
            debayer::strip_bayer_keys(&mut hdr);
        }
        hdr.set("CALSTAT", "BDF");
        let name = p.file_stem().unwrap_or_default().to_string_lossy();
        let out = dir.join(format!("{name}_c.fits"));
        fits::write(&out, &img, Some(&hdr)).map_err(|e| e.to_string())?;
        let ks: Vec<String> = ks.iter().map(|k| format!("{k:.3}")).collect();
        println!("{} (dark k = {})", out.display(), ks.join(","));
    }
    Ok(())
}

/// Afwijzing uit `--afwijzen`, `--laag`, `--hoog`.
fn rejection_from(
    fl: &std::collections::HashMap<String, String>,
    default: integrate::Rejection,
) -> Result<integrate::Rejection, String> {
    let mut rej = default;
    if let Some(a) = fl.get("afwijzen") {
        rej = integrate::Rejection::from_name(a).ok_or_else(|| {
            format!(
                "onbekende afwijzing: {a} (kies uit {})",
                integrate::Rejection::NAMES.join(", ")
            )
        })?;
    }
    Ok(rej.with_limits(fnum(fl, "laag")?, fnum(fl, "hoog")?))
}

fn library_dir(fl: &std::collections::HashMap<String, String>) -> std::path::PathBuf {
    fl.get("bibliotheek")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| nachtwacht_core::settings::data_dir().join("masters"))
}

/// `nightgazer-cli sessie MAP`
fn session_cmd(args: &[String]) -> Result<(), String> {
    use nachtwacht_imaging::session;
    let (pos, fl) = split_flags(args, &["alleen-plan", STACK_BARE[0], STACK_BARE[1]], &[])?;
    let opts = session_options(&fl, session::Options::default())?;
    let dir = std::path::PathBuf::from(pos.first().ok_or("MAP ontbreekt")?);
    let mut lib = session::Library::open(library_dir(&fl));
    let frames = session::scan(&dir);
    if frames.is_empty() {
        return Err(format!("geen FITS- of CR2-bestanden in {}", dir.display()));
    }
    let mut plan = session::plan(&dir, &frames, &lib);
    if let Some(f) = fl.get("filter") {
        let wanted: Vec<&str> = f.split(',').map(str::trim).collect();
        let names: Vec<String> = plan.all().iter().map(|p| p.filter_label()).collect();
        plan = plan.keep_filters(&wanted).ok_or_else(|| {
            format!(
                "geen lights met filter {f}; deze nacht heeft: {}",
                names.join(", ")
            )
        })?;
    }
    let lines = plan.filter_summary();
    if lines.is_empty() {
        if plan.filter.is_some() {
            println!("Filter: {}", plan.filter_label());
        }
        println!("Lights: {}", plan.lights.len());
    } else {
        println!("Per filter een eigen master (op één referentie gelegd en bijgesneden):");
        for l in &lines {
            println!("  {l}");
        }
    }
    for (k, src) in [
        (session::FrameKind::Bias, &plan.bias),
        (session::FrameKind::Dark, &plan.dark),
        (session::FrameKind::Flat, &plan.flat),
    ] {
        if k == session::FrameKind::Flat && plan.multi_filter() {
            continue; // per filter hierboven
        }
        println!("{}", src.describe(k));
    }
    for (p, why) in &plan.skipped {
        println!("Overgeslagen: {} ({why})", p.display());
    }
    for w in &plan.warnings {
        println!("Let op: {w}");
    }
    for g in &plan.hdr {
        println!(
            "HDR: ook {} lights van {} (apart gestapeld en samengevoegd)",
            g.lights.len(),
            session::exposure_label(g.exposure())
        );
    }
    if fl.contains_key("alleen-plan") {
        return Ok(());
    }
    let out = session::run_with(&plan, &mut lib, &opts, None, |m| println!("{m}"))
        .map_err(|e| e.to_string())?;
    println!(
        "\n{:>3}  {:<28} {:>7} {:>6} {:>9} {:>7} {:>11} {:>6}  status",
        "#", "sub", "sterren", "FWHM", "ruis", "gewicht", "dx,dy", "cosm."
    );
    for (i, q) in out.subs.iter().enumerate() {
        println!(
            "{:>3}  {:<28} {:>7} {:>6.2} {:>9.6} {:>7.2} {:>11} {:>6}  {}",
            i + 1,
            q.name,
            q.stars,
            q.fwhm,
            q.noise,
            q.weight,
            q.shift
                .map(|(x, y)| format!("{x:.1},{y:.1}"))
                .unwrap_or_default(),
            q.cosmetic.map(|c| c.to_string()).unwrap_or_default(),
            q.skipped.as_deref().unwrap_or("ok")
        );
    }
    print_extras(&out);
    println!("Resultaat: {}", out.stack.display());
    Ok(())
}

/// `nightgazer-cli nacht [MAP]`
fn night_cmd(args: &[String]) -> Result<(), String> {
    use nachtwacht_core::mail;
    use nachtwacht_imaging::{night, session, workflow::Workflow};
    let (pos, fl) = split_flags(
        args,
        &[
            "geen-mail",
            "geen-afwerking",
            "geen-project",
            "opnieuw",
            STACK_BARE[0],
            STACK_BARE[1],
        ],
        &[],
    )?;
    let s = Settings::load_default();
    let stack_opts = session_options(&fl, session::Options::from_json(s.data.get("stapelen")))?;
    let cfg = night::NightConfig::from_settings(&s.data["nacht"]);
    let root = pos.first().cloned().unwrap_or(cfg.folder.clone());
    if root.is_empty() {
        return Err("geef een MAP of stel de map in op het tabblad Automatisch".into());
    }
    let dir = night::pick_folder(std::path::Path::new(&root))
        .ok_or_else(|| format!("geen opnames gevonden in {root}"))?;
    let wf = match fl.get("werkstroom") {
        Some(w) if std::path::Path::new(w).is_file() => Some(Workflow::from_json(
            &std::fs::read_to_string(w).map_err(|e| e.to_string())?,
        )?),
        Some(w) => Some(
            serde_json_value_workflow(&s.data["bewerken"], w)
                .ok_or_else(|| format!("werkstroom {w} niet gevonden"))?,
        ),
        None => cfg.workflow(&s.data["bewerken"]),
    };
    let o = night::NightOptions {
        workflow: wf,
        finish: !fl.contains_key("geen-afwerking") && cfg.finish,
        force: fl.contains_key("opnieuw"),
        stack: stack_opts,
        cancel: None,
        project_root: cfg
            .project_root()
            .filter(|_| !fl.contains_key("geen-project")),
    };
    let mut lib = session::Library::open(library_dir(&fl));
    let res = night::run(&dir, &mut lib, &o, |m| println!("{m}"))?;
    for t in &res.targets {
        print_extras(&t.outcome);
    }
    let (subject, body) = night::summary(&res);
    println!("\n{body}");
    if fl.contains_key("geen-mail") || !cfg.mail {
        return Ok(());
    }
    let Some(mc) = mail::MailConfig::from_settings(&s.data["mail"]) else {
        println!("Geen mail: stel eerst de mailserver en ontvanger in (tabblad Automatisch).");
        return Ok(());
    };
    let mut att = vec![];
    for p in &res.mail_images() {
        match mail::Attach::file(p) {
            Ok(a) if (a.data.len() as u64) < mail::MAX_ATTACHMENT => att.push(a),
            Ok(_) => println!("{} is te groot voor de mail", p.display()),
            Err(e) => println!("{}: {e}", p.display()),
        }
    }
    mail::send(&mc, &subject, &body, att)?;
    println!("Mail verstuurd naar {}", mc.to.join(", "));
    Ok(())
}

fn serde_json_value_workflow(
    bewerken: &serde_json::Value,
    name: &str,
) -> Option<nachtwacht_imaging::workflow::Workflow> {
    serde_json::from_value(bewerken["werkstromen"][name].clone()).ok()
}

/// `nightgazer-cli testmail`
fn testmail_cmd() -> Result<(), String> {
    use nachtwacht_core::mail;
    let s = Settings::load_default();
    let mc = mail::MailConfig::from_settings(&s.data["mail"])
        .ok_or("stel eerst de mailserver en ontvanger in (tabblad Automatisch)")?;
    mail::send_test(&mc)?;
    println!("Testmail verstuurd naar {}", mc.to.join(", "));
    Ok(())
}

/// `nightgazer-cli bibliotheek [importeer MAP]`
fn library_cmd(args: &[String]) -> Result<(), String> {
    use nachtwacht_imaging::session;
    let (pos, fl) = split_flags(args, &[], &[])?;
    let mut lib = session::Library::open(library_dir(&fl));
    match pos.first().map(String::as_str) {
        None => {
            if lib.entries.is_empty() {
                println!("De bibliotheek in {} is leeg.", lib.dir.display());
            }
            for e in &lib.entries {
                println!("{}  ({})", e.describe(), e.file);
            }
        }
        Some("importeer") => {
            let dir = pos.get(1).ok_or("MAP ontbreekt")?;
            let added = session::import_to_library(std::path::Path::new(dir), &mut lib, |m| {
                println!("{m}")
            })
            .map_err(|e| e.to_string())?;
            if added.is_empty() {
                println!("Geen groepen van minstens twee darks of bias gevonden.");
            }
        }
        Some(x) => return Err(format!("onbekend: bibliotheek {x}")),
    }
    Ok(())
}

/// `nightgazer-cli stapel UIT.fits LIGHTS...`
fn stack_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["lokaal-schaal"], &[])?;
    let out = pos.first().ok_or("UIT.fits ontbreekt")?;
    let paths = integrate::expand_paths(&pos[1..]).map_err(|e| e.to_string())?;
    let mut o = stack::StackOptions::default();
    o.rejection = rejection_from(&fl, o.rejection)?;
    o.weighting = match fl.get("gewicht").map(String::as_str) {
        None | Some("ruis") => stack::Weighting::Noise,
        Some("fwhm") => stack::Weighting::Fwhm,
        Some("geen") => stack::Weighting::None,
        Some(x) => return Err(format!("onbekende weging: {x}")),
    };
    o.reference = match fl.get("referentie") {
        Some(v) => Some(
            v.parse::<usize>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or("--referentie: frame vanaf 1")?
                - 1,
        ),
        None => None,
    };
    o.max_fwhm_ratio = fnum(&fl, "max-fwhm")?;
    o.local_norm = local_norm_flags(&fl, None)?;
    let driz = drizzle_flags(&fl, None)?;
    if driz.is_some_and(|d| d.bayer) {
        return Err("Bayer-drizzle kan alleen via `sessie` (die bewaart de mozaïekframes)".into());
    }
    let started = std::time::Instant::now();
    let r = stack::stack(&paths, &o, |m| eprint!("\r{m:<40}")).map_err(|e| e.to_string())?;
    eprintln!();
    println!(
        "{:>3}  {:<28} {:>6} {:>6} {:>8} {:>7} {:>8} {:>6}",
        "#", "frame", "sterren", "FWHM", "dx,dy", "draai", "rest px", "gewicht"
    );
    for (k, f) in r.frames.iter().enumerate() {
        let name = f.path.file_name().unwrap_or_default().to_string_lossy();
        let mark = if k == r.reference { "*" } else { " " };
        match (&f.registration, &f.skipped) {
            (_, Some(why)) => println!(
                "{:>2}{mark}  {name:<28} {:>6} {:>6.2}  overgeslagen: {why}",
                k + 1,
                f.stars,
                f.fwhm
            ),
            (Some(reg), None) => {
                let t = reg.transform;
                println!(
                    "{:>2}{mark}  {name:<28} {:>6} {:>6.2} {:>4.0},{:<4.0} {:>6.2}° {:>8.2} {:>6.2}",
                    k + 1, f.stars, f.fwhm, t.c, t.f, t.rotation_deg(), reg.rms, f.weight
                );
            }
            (None, None) => {}
        }
    }
    fits::write(out, &r.integration.image, Some(&r.header)).map_err(|e| e.to_string())?;
    let used = r.frames.iter().filter(|f| f.skipped.is_none()).count();
    println!(
        "Klaar: {out}; {used} van {} frames, referentie {} (*); afgewezen {:.2}% laag, {:.2}% hoog; {:.0} s",
        r.frames.len(),
        r.reference + 1,
        100.0 * r.integration.rejected_low,
        100.0 * r.integration.rejected_high,
        started.elapsed().as_secs_f32()
    );
    for n in &r.notes {
        println!("Let op: {n}");
    }
    if o.local_norm.is_some() {
        println!(
            "Lokale normalisatie: {} van {} frames",
            r.local_norm,
            r.aligned.len()
        );
    }
    let ts: Vec<_> = r.aligned.iter().map(|a| a.to_frame).collect();
    let (w, h) = (r.integration.image.width, r.integration.image.height);
    let ds = drizzle::dither_stats(&ts, (w, h));
    println!(
        "Dithering: spreiding {:.1} px, subpixelfasen {:.0}%",
        ds.spread,
        100.0 * ds.phase_cover
    );
    if let Some(d) = driz {
        let (v, why) = drizzle::advice(r.aligned.len(), Some(&ds), None, &d);
        if v != drizzle::Verdict::Good {
            println!("Let op: {why}");
        }
        let frames: Vec<drizzle::DrizzleFrame> = r
            .aligned
            .iter()
            .map(|a| drizzle::DrizzleFrame {
                path: a.path.clone(),
                to_frame: a.to_frame,
                weight: a.weight,
                norm: a.norm.clone(),
            })
            .collect();
        let t0 = std::time::Instant::now();
        let res = drizzle::drizzle(&frames, &r.integration.image, &d, &None, |m| {
            eprint!("\r{m:<40}")
        })
        .map_err(|e| e.to_string())?;
        eprintln!();
        let base = out.strip_suffix(".fits").unwrap_or(out);
        let mut hd = r.header.clone();
        hd.set("DRIZZLE", d.label());
        hd.set("DRZPFRAC", format!("{:.2}", d.pixfrac));
        let p = format!("{base}-drizzle.fits");
        fits::write(&p, &res.image, Some(&hd)).map_err(|e| e.to_string())?;
        fits::write(format!("{base}-dekking.fits"), &res.coverage, None)
            .map_err(|e| e.to_string())?;
        let rp = &res.report;
        println!(
            "Drizzle {}: {p} ({}×{}); dekking min {:.1} / mediaan {:.1}; gaten {}; afgewezen {:.2}%; {:.0} s",
            d.label(),
            res.image.width,
            res.image.height,
            rp.coverage_min,
            rp.coverage_median,
            rp.holes,
            100.0 * rp.rejected,
            t0.elapsed().as_secs_f32()
        );
        for w in &rp.warnings {
            println!("Let op: {w}");
        }
    }
    Ok(())
}

fn list(v: &str) -> Result<Vec<f32>, String> {
    v.split(',')
        .map(|x| {
            x.trim()
                .parse::<f32>()
                .map_err(|_| format!("geen getal: {x}"))
        })
        .collect()
}

/// `nightgazer-cli ruis IN.fits UIT.fits`
fn denoise_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["geen-bescherming"], &[])?;
    let (inp, out) = match pos.as_slice() {
        [a, b] => (a, b),
        _ => return Err("gebruik: ruis IN.fits UIT.fits".into()),
    };
    let amount = fnum(&fl, "sterkte")?.unwrap_or(0.95);
    let mut lum = mmt::default_luminance();
    if let Some(v) = fl.get("drempels") {
        lum = list(v)?
            .into_iter()
            .map(|t| mmt::Layer {
                threshold: t,
                amount,
                bias: 0.0,
            })
            .collect();
    }
    lum.iter_mut().for_each(|l| l.amount = amount);
    let chroma = match fl.get("kleur").map(String::as_str) {
        Some("uit") => vec![],
        Some(v) => list(v)?
            .into_iter()
            .map(|t| mmt::Layer {
                threshold: t,
                amount: 1.0,
                bias: 0.0,
            })
            .collect(),
        None => mmt::default_chrominance(),
    };
    let (img, hdr) = fits::read(inp).map_err(|e| e.to_string())?;
    let t = std::time::Instant::now();
    let den = mmt::denoise(&img, &lum, &chroma, !fl.contains_key("geen-bescherming"));
    let noise = |im: &nachtwacht_imaging::Image| {
        stack::fine_noise(
            &nachtwacht_imaging::stars::luminance(im),
            im.width,
            im.height,
        )
    };
    fits::write(out, &den, Some(&hdr)).map_err(|e| e.to_string())?;
    println!(
        "Klaar: {out}; ruis {:.6} -> {:.6} ({:.1} s)",
        noise(&img),
        noise(&den),
        t.elapsed().as_secs_f32()
    );
    Ok(())
}

/// `nightgazer-cli verscherp IN.fits UIT.fits`
fn sharpen_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (inp, out) = match pos.as_slice() {
        [a, b] => (a, b),
        _ => return Err("gebruik: verscherp IN.fits UIT.fits".into()),
    };
    let gains = match fl.get("versterking") {
        Some(v) => list(v)?,
        None => vec![0.0, 0.3, 0.2, 0.0],
    };
    let (img, hdr) = fits::read(inp).map_err(|e| e.to_string())?;
    let t = std::time::Instant::now();
    let sharp = mmt::sharpen(&img, &gains);
    fits::write(out, &sharp, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out} ({:.1} s)", t.elapsed().as_secs_f32());
    Ok(())
}

use pcc::header_center;

/// Pixelschaal in boogseconden uit de header; zonder FOCALLEN/XPIXSZ de 6D op 731 mm.
fn header_scale(hdr: &fits::Header) -> f64 {
    let (focal, pix) = pcc::header_optics(hdr);
    // de 6D-standaard (6,54 µm) is nog zonder binning
    let pix =
        pix.unwrap_or_else(|| 6.54 * hdr.get_f64("XBINNING").filter(|b| *b >= 1.0).unwrap_or(1.0));
    pcc::pixel_scale(focal.unwrap_or(731.0), pix)
}

/// `nightgazer-cli kleur IN.fits UIT.fits`
fn pcc_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (inp, out) = match pos.as_slice() {
        [a, b] => (a, b),
        _ => return Err("gebruik: kleur IN.fits UIT.fits".into()),
    };
    let (mut img, mut hdr) = fits::read(inp).map_err(|e| e.to_string())?;
    let (ra, dec) = match (fnum(&fl, "ra")?, fnum(&fl, "dec")?) {
        (Some(r), Some(d)) => (r as f64, d as f64),
        _ => header_center(&hdr).ok_or("geen RA/DEC in de header; geef --ra en --dec in graden")?,
    };
    let scale = fnum(&fl, "schaal")?
        .map(|s| s as f64)
        .unwrap_or_else(|| header_scale(&hdr));
    let mut o = pcc::PccOptions::default();
    if let Some(s) = fnum(&fl, "verzadiging")? {
        o.saturation = s;
    }
    match fl.get("wit").map(String::as_str) {
        None | Some("zon") => {}
        Some(v) => {
            let w = list(v)?;
            if w.len() != 2 {
                return Err("--wit: geef B-V,r-V (twee getallen) of zon".into());
            }
            o.white = (w[0] as f64, w[1] as f64);
        }
    }
    let diag = ((img.width.pow(2) + img.height.pow(2)) as f64).sqrt();
    let radius = diag / 2.0 * scale / 3600.0 * 1.2;
    let apass = match fl.get("catalogus") {
        Some(p) => {
            let t = std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?;
            nachtwacht_core::apass::parse_tsv(&t)
        }
        None => {
            println!("APASS-sterren ophalen rond {ra:.3}°, {dec:.3}° (straal {radius:.2}°)...");
            nachtwacht_core::apass::fetch(ra, dec, radius, 15.0)?
        }
    };
    let cat: Vec<pcc::CatStar> = apass
        .iter()
        .map(|s| pcc::CatStar {
            ra: s.ra,
            dec: s.dec,
            v: s.v,
            bv: s.b - s.v,
            rv: s.r - s.v,
        })
        .collect();
    if cat.len() < 10 {
        return Err(format!("te weinig catalogussterren ({})", cat.len()));
    }
    let t = std::time::Instant::now();
    let field = pcc::Field { ra, dec, scale };
    let c = pcc::calibrate(&img, &cat, &field, &o)?;
    let s = &c.solution;
    println!(
        "Plate solve: {} sterren, {:.2}\"/px, draaiing {:.1}°{}, rms {:.2} px",
        s.matched,
        s.scale,
        s.rotation,
        if s.mirrored { ", gespiegeld" } else { "" },
        s.rms_px
    );
    println!(
        "Kleur: {} van {} sterren gebruikt; B−G = {:.3}·(B−V) {:+.3}, R−G = {:.3}·(r'−V) {:+.3}",
        c.used,
        c.points.len(),
        c.fit_b.0,
        c.fit_b.1,
        c.fit_r.0,
        c.fit_r.1
    );
    println!(
        "Factoren R {:.3}  G {:.3}  B {:.3}",
        c.factors[0], c.factors[1], c.factors[2]
    );
    pcc::apply(&mut img, c.factors);
    for (k, f) in ["PCC_R", "PCC_G", "PCC_B"].iter().zip(c.factors) {
        hdr.set(k, format!("{f:.5}"));
    }
    fits::write(out, &img, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out} ({:.1} s)", t.elapsed().as_secs_f32());
    Ok(())
}

/// `nightgazer-cli hdr IN.fits UIT.fits`
fn hdr_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (inp, out) = match pos.as_slice() {
        [a, b] => (a, b),
        _ => return Err("gebruik: hdr IN.fits UIT.fits".into()),
    };
    let mut o = hdr::HdrOptions::default();
    if let Some(v) = fnum(&fl, "iteraties")? {
        o.stretch.iterations = v.max(1.0) as usize;
    }
    if let Some(v) = fnum(&fl, "mediaan")? {
        o.stretch.target = v.clamp(0.02, 0.6);
    }
    if let Some(v) = fnum(&fl, "herhalingen")? {
        o.repeats = v.max(1.0) as usize;
    }
    if let Some(v) = fnum(&fl, "deringing")? {
        o.dering = v.max(0.0);
    }
    if fl.get("clahe").map(String::as_str) == Some("uit") {
        o.clahe = None;
    } else if let Some(c) = o.clahe.as_mut() {
        if let Some(v) = fnum(&fl, "clahe")? {
            c.clip = v.max(1.0);
        }
        if let Some(v) = fnum(&fl, "straal")? {
            c.radius = v.max(4.0) as usize;
        }
        if let Some(v) = fnum(&fl, "hoeveelheid")? {
            c.amount = v.clamp(0.0, 1.0);
        }
    }
    let (img, hdr_) = fits::read(inp).map_err(|e| e.to_string())?;
    let t = std::time::Instant::now();
    let r = hdr::hdr(&img, &o);
    fits::write(out, &r.image, Some(&hdr_)).map_err(|e| e.to_string())?;
    println!(
        "Klaar: {out}; middentonen per ronde {:.5}, sterrandmasker gemiddeld {:.3} ({:.1} s)",
        r.midtones,
        r.mask_mean,
        t.elapsed().as_secs_f32()
    );
    Ok(())
}

/// `nightgazer-cli ha RGB.fits HA.fits UIT.fits`
fn ha_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (rgb_p, ha_p, out) = match pos.as_slice() {
        [a, b, c] => (a, b, c),
        _ => return Err("gebruik: ha RGB.fits HA.fits UIT.fits".into()),
    };
    let mut o = narrowband::HaRgbOptions::default();
    if let Some(v) = fnum(&fl, "k")? {
        o.k = v.max(0.0);
    }
    if let Some(v) = fnum(&fl, "iteraties")? {
        o.synthetic.iterations = v.max(1.0) as usize;
    }
    if let Some(v) = fnum(&fl, "achtergrond")? {
        o.target_bg = v.clamp(0.02, 0.6);
    }
    let (rgb, hdr_) = fits::read(rgb_p).map_err(|e| e.to_string())?;
    let (ha, _) = fits::read(ha_p).map_err(|e| e.to_string())?;
    if (ha.width, ha.height) != (rgb.width, rgb.height) {
        return Err(format!(
            "Hα is {}×{}, RGB {}×{}: eerst samen registreren (stapel met dezelfde referentie)",
            ha.width, ha.height, rgb.width, rgb.height
        ));
    }
    // dualbandopname in kleur: het rode kanaal is Hα
    let n = ha.plane(0).to_vec();
    let t = std::time::Instant::now();
    let r = narrowband::combine(&rgb, &n, &o)?;
    if let Some(p) = fl.get("lineair") {
        fits::write(p, &r.harrgb, Some(&hdr_)).map_err(|e| e.to_string())?;
    }
    fits::write(out, &r.image, Some(&hdr_)).map_err(|e| e.to_string())?;
    println!(
        "Klaar: {out}; Hα→rood-schaal {:.3}, k = {} ({:.1} s)",
        r.scale,
        o.k,
        t.elapsed().as_secs_f32()
    );
    Ok(())
}

/// `nightgazer-cli werkstroom IN.fits UIT.fits STAPPEN.json`
fn workflow_cmd(args: &[String]) -> Result<(), String> {
    let (inp, out, steps) = match args {
        [a, b, c] => (a, b, c),
        _ => return Err("gebruik: werkstroom IN.fits UIT.fits STAPPEN.json".into()),
    };
    let text = std::fs::read_to_string(steps).map_err(|e| format!("{steps}: {e}"))?;
    let wf = workflow::Workflow::from_json(&text)?;
    let (img, mut hdr) = fits::read(inp).map_err(|e| e.to_string())?;
    let img = match (img.channels == 1)
        .then(|| debayer::Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => {
            debayer::strip_bayer_keys(&mut hdr);
            debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc)
        }
        None => img,
    };
    let t = std::time::Instant::now();
    let (res, end) = wf.run(&img, |i, n, s| {
        println!("[{}/{}] {}", i + 1, n, s.summary());
    })?;
    let linear = end.linear;
    fits::write(out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    if let Some(layer) = &end.stars {
        // sterren weggehaald maar niet teruggezet: dan apart bewaren
        let p = std::path::Path::new(out).with_extension("sterren.fits");
        fits::write(&p, &layer.image, Some(&hdr)).map_err(|e| e.to_string())?;
        println!(
            "Let op: de werkstroom zet de sterren niet terug; sterrenlaag in {}",
            p.display()
        );
    }
    let mut png = res.clone();
    if linear {
        stretch::auto_stretch(&mut png, false, 0.2);
    }
    let png_path = std::path::Path::new(out).with_extension("png");
    write_png16(&png, &png_path)?;
    println!(
        "Klaar: {out} en {} ({:.1} s{})",
        png_path.display(),
        t.elapsed().as_secs_f32(),
        if linear {
            ", nog lineair: PNG automatisch gestretcht"
        } else {
            ""
        }
    );
    Ok(())
}

/// Lees een (lineair) beeld; mozaïek wordt eerst gedebayerd (MHC), zoals in `werkstroom`.
fn read_rgb(path: &str) -> Result<(nachtwacht_imaging::Image, fits::Header), String> {
    let (img, mut hdr) = fits::read(path).map_err(|e| e.to_string())?;
    let img = match (img.channels == 1)
        .then(|| debayer::Bayer::from_header(&hdr))
        .flatten()
    {
        Some(b) => {
            debayer::strip_bayer_keys(&mut hdr);
            debayer::debayer(&img.data, img.width, img.height, b, debayer::Method::Mhc)
        }
        None => img,
    };
    Ok((img, hdr))
}

/// Eén werkstroomstap op een bestand; `linear` = beginstand.
fn run_step(
    step: &workflow::Step,
    img: &nachtwacht_imaging::Image,
    st: &mut workflow::FlowState,
) -> Result<nachtwacht_imaging::Image, String> {
    let t = std::time::Instant::now();
    let out = step.apply(img, st, 1.0)?;
    println!("{} ({:.1} s)", step.summary(), t.elapsed().as_secs_f32());
    Ok(out)
}

fn two_paths(pos: &[String], usage: &str) -> Result<(String, String), String> {
    match pos {
        [a, b] => Ok((a.clone(), b.clone())),
        _ => Err(format!("gebruik: {usage}")),
    }
}

fn usize_flag(
    fl: &std::collections::HashMap<String, String>,
    k: &str,
) -> Result<Option<usize>, String> {
    fl.get(k)
        .map(|v| {
            v.parse::<usize>()
                .map_err(|_| format!("--{k}: geen geheel getal: {v}"))
        })
        .transpose()
}

/// `nightgazer-cli gradient-punten IN.fits UIT.fits`
fn gradient_points_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["delen"], &[])?;
    let (inp, out) = two_paths(&pos, "gradient-punten IN.fits UIT.fits")?;
    let mut punten = vec![];
    if let Some(v) = fl.get("punten") {
        for pair in v.split(';').filter(|p| !p.trim().is_empty()) {
            let xy = list(pair)?;
            if xy.len() != 2 || xy.iter().any(|q| !(0.0..=1.0).contains(q)) {
                return Err(format!(
                    "--punten: per punt x,y tussen 0 en 1, gescheiden door ; (fout bij {pair})"
                ));
            }
            punten.push([xy[0], xy[1]]);
        }
    }
    let step = workflow::Step::GradientPunten {
        automatisch: punten.is_empty(),
        punten,
        per_rij: usize_flag(&fl, "per-rij")?.unwrap_or(16),
        tolerantie: fnum(&fl, "tolerantie")?.unwrap_or(2.0),
        vakgrootte: fnum(&fl, "vak")?.unwrap_or(0.02),
        gladheid: fnum(&fl, "gladheid")?.unwrap_or(0.25),
        modus: if fl.contains_key("delen") {
            workflow::GradientMode::Delen
        } else {
            workflow::GradientMode::Aftrekken
        },
    };
    let (img, hdr) = read_rgb(&inp)?;
    let mut st = workflow::FlowState::new(true);
    let res = run_step(&step, &img, &mut st)?;
    fits::write(&out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    if let Some(workflow::StepInfo::Gradient { samples, model, .. }) = &st.info {
        println!("{} steunpunten", samples.len());
        if let Some(m) = fl.get("model") {
            fits::write(m, model, None).map_err(|e| e.to_string())?;
            println!("Model: {m}");
        }
    }
    println!("Klaar: {out}");
    Ok(())
}

/// `nightgazer-cli deconvolutie IN.fits UIT.fits`
fn deconv_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["per-kanaal"], &[])?;
    let (inp, out) = two_paths(&pos, "deconvolutie IN.fits UIT.fits")?;
    let fwhm = fnum(&fl, "fwhm")?;
    let step = workflow::Step::Deconvolutie {
        psf_automatisch: fwhm.is_none(),
        fwhm: fwhm.unwrap_or(3.0),
        beta: fnum(&fl, "beta")?.unwrap_or(4.0),
        iteraties: usize_flag(&fl, "iteraties")?.unwrap_or(20),
        regularisatie: fnum(&fl, "regularisatie")?.unwrap_or(0.002),
        ruisdrempel: fnum(&fl, "ruisdrempel")?.unwrap_or(2.0),
        sterbescherming: fnum(&fl, "sterbescherming")?.unwrap_or(1.0),
        hoeveelheid: fnum(&fl, "hoeveelheid")?.unwrap_or(1.0),
        per_kanaal: fl.contains_key("per-kanaal"),
    };
    let (img, hdr) = read_rgb(&inp)?;
    let mut st = workflow::FlowState::new(true);
    let res = run_step(&step, &img, &mut st)?;
    if let Some(workflow::StepInfo::Psf {
        fwhm,
        beta,
        stars,
        roundness,
        measured,
        skipped,
        ..
    }) = st.info
    {
        println!(
            "PSF: FWHM {fwhm:.2} px{}{}, rondheid {roundness:.2}{}",
            beta.map(|b| format!(", β {b:.2}")).unwrap_or_default(),
            if measured {
                format!(", gemeten aan {stars} sterren")
            } else {
                String::new()
            },
            if skipped {
                " — te klein, beeld ongewijzigd"
            } else {
                ""
            }
        );
    }
    fits::write(&out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out}");
    Ok(())
}

/// `nightgazer-cli ruis-nlm IN.fits UIT.fits`
fn nlm_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["gestretcht"], &[])?;
    let (inp, out) = two_paths(&pos, "ruis-nlm IN.fits UIT.fits")?;
    let step = workflow::Step::RuisNlm {
        helderheid: fnum(&fl, "helderheid")?.unwrap_or(0.8),
        kleur: fnum(&fl, "kleur")?.unwrap_or(2.0),
        patch: usize_flag(&fl, "patch")?.unwrap_or(2),
        zoekstraal: usize_flag(&fl, "zoekstraal")?.unwrap_or(8),
        hoeveelheid: fnum(&fl, "hoeveelheid")?.unwrap_or(1.0),
        sterbescherming: fnum(&fl, "sterbescherming")?.unwrap_or(0.5),
    };
    let (img, hdr) = read_rgb(&inp)?;
    let mut st = workflow::FlowState::new(!fl.contains_key("gestretcht"));
    let res = run_step(&step, &img, &mut st)?;
    if let Some(workflow::StepInfo::Nlm { stabilised, .. }) = st.info {
        println!(
            "{}",
            if stabilised {
                "Ruis groeit met het signaal: Anscombe-stabilisatie gebruikt"
            } else {
                "Ruis gelijk over het beeld"
            }
        );
    }
    fits::write(&out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out}");
    Ok(())
}

/// `nightgazer-cli ai-model IN.fits UIT.fits --model MODEL.onnx` en `ai-model info MODEL.onnx`
fn ai_model_cmd(args: &[String]) -> Result<(), String> {
    use nachtwacht_imaging::onnx;
    if let [cmd, model] = args {
        if cmd == "info" {
            let i = onnx::inspect(std::path::Path::new(model))?;
            println!("Invoer: {}", i.shape);
            println!(
                "Assen: {}",
                match i.layout {
                    onnx::Layout::Nchw => "1 × kanalen × hoogte × breedte",
                    onnx::Layout::Nhwc => "1 × hoogte × breedte × kanalen",
                }
            );
            println!(
                "Kanalen: {}",
                if i.channels == 1 {
                    "1 (een kleurenbeeld gaat per kanaal)"
                } else {
                    "3"
                }
            );
            match i.fixed {
                Some((h, w)) => println!("Tegels: vast, {w} × {h} px"),
                None => println!("Tegels: vrij te kiezen met --tegel"),
            }
            return Ok(());
        }
    }
    let (pos, fl) = split_flags(args, &["niet-rekken", "gestretcht"], &[])?;
    let usage = "ai-model IN.fits UIT.fits --model MODEL.onnx";
    let (inp, out) = two_paths(&pos, usage)?;
    let model = fl
        .get("model")
        .cloned()
        .ok_or_else(|| format!("gebruik: {usage}"))?;
    let bereik = match fl.get("bereik").map(|s| s.as_str()) {
        None | Some("0..1") => onnx::Range::NulEen,
        Some("-1..1") => onnx::Range::MinEen,
        Some(o) => return Err(format!("--bereik {o}: kies 0..1 of -1..1")),
    };
    let stars = fl.get("sterren");
    let step = workflow::Step::AiModel {
        model,
        rol: if stars.is_some() {
            workflow::AiRol::Sterloos
        } else {
            workflow::AiRol::Beeld
        },
        tegel: usize_flag(&fl, "tegel")?.unwrap_or(256),
        overlap: usize_flag(&fl, "overlap")?.unwrap_or(32),
        bereik,
        rekken: !fl.contains_key("niet-rekken"),
        hoeveelheid: fnum(&fl, "hoeveelheid")?.unwrap_or(1.0),
    };
    let (img, hdr) = read_rgb(&inp)?;
    let mut st = workflow::FlowState::new(!fl.contains_key("gestretcht"));
    let res = run_step(&step, &img, &mut st)?;
    fits::write(&out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    if let Some(path) = stars {
        let layer = st.stars.ok_or("geen sterrenlaag")?;
        fits::write(path, &layer.image, Some(&hdr)).map_err(|e| e.to_string())?;
        println!("Klaar: {out} (sterloos) en {path} (sterren)");
    } else {
        println!("Klaar: {out}");
    }
    Ok(())
}

/// `nightgazer-cli sterren-weg IN.fits STERLOOS.fits STERREN.fits`
fn stars_out_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["geen-ruis", "gestretcht"], &[])?;
    let (inp, out, stars) = match pos.as_slice() {
        [a, b, c] => (a, b, c),
        _ => return Err("gebruik: sterren-weg IN.fits STERLOOS.fits STERREN.fits".into()),
    };
    let step = workflow::Step::SterrenWeg {
        drempel: fnum(&fl, "drempel")?.unwrap_or(5.0),
        groei: fnum(&fl, "groei")?.unwrap_or(1.15),
        rand: fnum(&fl, "rand")?.unwrap_or(2.0),
        max_grootte: fnum(&fl, "max")?.unwrap_or(80.0),
        ruis_vullen: !fl.contains_key("geen-ruis"),
    };
    let (img, hdr) = read_rgb(inp)?;
    let mut st = workflow::FlowState::new(!fl.contains_key("gestretcht"));
    let res = run_step(&step, &img, &mut st)?;
    if let Some(workflow::StepInfo::Starless { count }) = st.info {
        println!("{count} sterren en kleine bronnen weggehaald");
    }
    fits::write(out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    let layer = st.stars.ok_or("geen sterrenlaag")?;
    fits::write(stars, &layer.image, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out} (sterloos) en {stars} (sterren)");
    Ok(())
}

/// `nightgazer-cli sterren-terug STERLOOS.fits STERREN.fits UIT.fits`
fn stars_back_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (base, stars, out) = match pos.as_slice() {
        [a, b, c] => (a, b, c),
        _ => return Err("gebruik: sterren-terug STERLOOS.fits STERREN.fits UIT.fits".into()),
    };
    let menging = match fl.get("menging").map(String::as_str) {
        None | Some("automatisch") => workflow::StarBlend::Automatisch,
        Some("optellen") => workflow::StarBlend::Optellen,
        Some("screen") => workflow::StarBlend::Screen,
        Some(m) => {
            return Err(format!(
                "--menging: optellen, screen of automatisch, niet {m}"
            ))
        }
    };
    // zonder keuze: optellen voor lineaire bestanden, screen met --gestretcht
    let linear = !fl.contains_key("gestretcht");
    let step = workflow::Step::SterrenTerug {
        hoeveelheid: fnum(&fl, "hoeveelheid")?.unwrap_or(1.0),
        menging,
    };
    let (img, hdr) = read_rgb(base)?;
    let (layer, _) = fits::read(stars).map_err(|e| e.to_string())?;
    let mut st = workflow::FlowState::new(linear);
    st.stars = Some(workflow::StarLayer {
        image: layer,
        linear,
        blocked: None,
    });
    let res = run_step(&step, &img, &mut st)?;
    fits::write(out, &res, Some(&hdr)).map_err(|e| e.to_string())?;
    println!("Klaar: {out}");
    Ok(())
}

/// `nightgazer-cli debayer IN.fits UIT.fits`
fn debayer_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &[], &[])?;
    let (inp, out) = match pos.as_slice() {
        [a, b] => (a, b),
        _ => return Err("gebruik: debayer IN.fits UIT.fits".into()),
    };
    let (img, mut hdr) = fits::read(inp).map_err(|e| e.to_string())?;
    if img.channels != 1 {
        return Err("dit beeld heeft al kleur".into());
    }
    let b = match fl.get("patroon") {
        Some(p) => debayer::Bayer::parse(p).ok_or(format!("ongeldig patroon {p}"))?,
        None => debayer::Bayer::from_header(&hdr)
            .ok_or("geen BAYERPAT in de header; geef --patroon RGGB")?,
    };
    let m = match fl.get("methode") {
        Some(m) => debayer::Method::parse(m).ok_or(format!("onbekende methode {m}"))?,
        None => debayer::Method::Mhc,
    };
    let rgb = debayer::debayer(&img.data, img.width, img.height, b, m);
    debayer::strip_bayer_keys(&mut hdr);
    fits::write(out, &rgb, Some(&hdr)).map_err(|e| e.to_string())?;
    println!(
        "Klaar: {out} ({}, {m:?}, {}×{})",
        b.name(),
        rgb.width,
        rgb.height
    );
    Ok(())
}

fn main() -> ExitCode {
    // staat er een nieuwere update klaar, dan die de opdracht laten doen
    if let Some(code) = nachtwacht_update::run_newer_cli_if_any(nachtwacht_core::VERSION) {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// 16-bit PNG (RGB; mono wordt grijs).
fn write_png16(img: &nachtwacht_imaging::Image, path: &std::path::Path) -> Result<(), String> {
    let n = img.plane_len();
    let mut buf: Vec<u16> = Vec::with_capacity(n * 3);
    for i in 0..n {
        for c in 0..3 {
            let ch = c.min(img.channels - 1);
            buf.push((img.plane(ch)[i].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
        }
    }
    image::ImageBuffer::<image::Rgb<u16>, _>::from_raw(img.width as u32, img.height as u32, buf)
        .ok_or("kan het beeld niet maken")?
        .save(path)
        .map_err(|e| format!("{}: {e}", path.display()))
}

// ------------------------------------------------------------ kanalen, palet, lrgb, dualband

/// Een bronbestand als mono-beeld (kleur wordt het gemiddelde van de kanalen).
fn read_mono(path: &str) -> Result<nachtwacht_imaging::Image, String> {
    let (img, _) = fits::read(path).map_err(|e| format!("{path}: {e}"))?;
    Ok(channels::to_mono(&img))
}

/// De bronnen uit `--l --r --g --b --ha --oiii --sii`; met `--uitlijnen` op elkaar gelegd.
fn read_sources(fl: &Flags, slots: &[channels::Slot]) -> Result<channels::Sources, String> {
    let mut src = channels::Sources::default();
    for s in slots {
        if let Some(p) = fl.get(&s.key().to_lowercase()) {
            src.set(*s, read_mono(p)?);
        }
    }
    if src.present().is_empty() {
        return Err("geen bronbestanden opgegeven".into());
    }
    if fl.contains_key("uitlijnen") {
        let (c, reps) = src.align()?;
        for (s, r) in reps {
            println!(
                "{}: {} sterren gekoppeld, rest {:.2} px, verschuiving {:.1},{:.1} px, draaiing {:.2}°{}",
                s.label(),
                r.matched,
                r.rms,
                r.shift.0,
                r.shift.1,
                r.rotation,
                if r.reference { " (referentie)" } else { "" }
            );
        }
        println!(
            "Gemeenschappelijk deel: {} × {} px (vanaf {}, {})",
            c.width, c.height, c.x, c.y
        );
    } else if let Err(e) = src.size() {
        return Err(format!(
            "{e}\nTip: voeg --uitlijnen toe om de bronnen eerst op elkaar te leggen."
        ));
    } else {
        for (s, d) in src.misalignment() {
            match d {
                Some(d) if d > 0.5 => println!(
                    "Let op: {} ligt {d:.1} px naast {}; voeg --uitlijnen toe",
                    s.label(),
                    src.present()[0].label()
                ),
                None => println!(
                    "Let op: {} is niet met {} te vergelijken (te weinig gemeenschappelijke sterren)",
                    s.label(),
                    src.present()[0].label()
                ),
                _ => {}
            }
        }
    }
    Ok(src)
}

/// "a,b,c" → drie getallen.
fn three(fl: &Flags, k: &str, def: [f32; 3]) -> Result<[f32; 3], String> {
    let Some(v) = fl.get(k) else { return Ok(def) };
    let n: Vec<f32> = v
        .split(',')
        .map(|x| x.trim().parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| format!("--{k}: drie getallen zoals 1,1,1, niet {v}"))?;
    n.try_into()
        .map_err(|_| format!("--{k}: drie getallen zoals 1,1,1, niet {v}"))
}

/// "a,b,c;d,e,f;g,h,i" → 3×N-matrix (rijen R, G, B).
fn matrix<const N: usize>(v: &str, what: &str) -> Result<[[f32; N]; 3], String> {
    let err = || format!("--{what}: drie rijen van {N} getallen, gescheiden door ';', niet {v}");
    let rows: Vec<[f32; N]> = v
        .split(';')
        .map(|r| {
            let n: Vec<f32> = r
                .split(',')
                .map(|x| x.trim().parse::<f32>())
                .collect::<Result<_, _>>()
                .map_err(|_| err())?;
            n.try_into().map_err(|_| err())
        })
        .collect::<Result<_, _>>()?;
    rows.try_into().map_err(|_| err())
}

fn equalize_flag(fl: &Flags) -> Result<channels::Equalize, String> {
    Ok(match fl.get("gelijk").map(String::as_str) {
        None | Some("achtergrond") => channels::Equalize::Achtergrond,
        Some("uit") => channels::Equalize::Uit,
        Some("fit") => channels::Equalize::LineaireFit,
        Some(v) => return Err(format!("--gelijk: uit, achtergrond of fit, niet {v}")),
    })
}

fn balance_flag(fl: &Flags) -> Result<palette::Balance, String> {
    Ok(match fl.get("balans").map(String::as_str) {
        None | Some("signaal") => palette::Balance::Signaal,
        Some("uit") => palette::Balance::Uit,
        Some("stretch") => palette::Balance::Stretch,
        Some(v) => return Err(format!("--balans: uit, signaal of stretch, niet {v}")),
    })
}

fn lrgb_options(fl: &Flags) -> Result<channels::LrgbOptions, String> {
    let d = channels::LrgbOptions::default();
    Ok(channels::LrgbOptions {
        lum_weight: fnum(fl, "gewicht")?.unwrap_or(d.lum_weight).clamp(0.0, 1.0),
        saturation: fnum(fl, "verzadiging")?.unwrap_or(d.saturation),
        chroma_noise: fnum(fl, "kleurruis")?
            .unwrap_or(d.chroma_noise)
            .clamp(0.0, 1.0),
        chroma_follows_l: !fl.contains_key("kleur-vast"),
        stretch_linear: !fl.contains_key("niet-strekken"),
    })
}

fn write_result(
    out: &str,
    img: &nachtwacht_imaging::Image,
    filter: &str,
    linear: bool,
) -> Result<(), String> {
    let mut h = fits::Header::default();
    h.set("FILTER", filter);
    h.set("NGLINEAR", if linear { "T" } else { "F" });
    fits::write(out, img, Some(&h)).map_err(|e| e.to_string())?;
    println!(
        "Klaar: {out} ({}, {})",
        filter,
        if linear { "lineair" } else { "gestretcht" }
    );
    Ok(())
}

/// `nightgazer-cli kanalen UIT.fits --r R --g G --b B [--l L]`
fn channels_cmd(args: &[String]) -> Result<(), String> {
    use channels::Slot;
    let (pos, fl) = split_flags(args, &["uitlijnen", "niet-strekken", "kleur-vast"], &[])?;
    let [out] = pos.as_slice() else {
        return Err(
            "gebruik: kanalen UIT.fits --r R.fits --g G.fits --b B.fits [--l L.fits]".into(),
        );
    };
    let src = read_sources(&fl, &[Slot::L, Slot::R, Slot::G, Slot::B])?;
    let get = |s: Slot| {
        src.get(s)
            .ok_or_else(|| format!("--{} ontbreekt", s.key().to_lowercase()))
    };
    let o = channels::RgbOptions {
        weights: three(&fl, "gewichten", [1.0; 3])?,
        equalize: equalize_flag(&fl)?,
        reference: match fl.get("referentie").map(String::as_str) {
            None | Some("g") | Some("G") => 1,
            Some("r") | Some("R") => 0,
            Some("b") | Some("B") => 2,
            Some(v) => return Err(format!("--referentie: r, g of b, niet {v}")),
        },
    };
    let (rgb, rep) = channels::combine_rgb(get(Slot::R)?, get(Slot::G)?, get(Slot::B)?, &o)?;
    for (i, c) in ["R", "G", "B"].iter().enumerate() {
        println!(
            "{c}: achtergrond {:.5}, ruis {:.6}, a {:+.5}, b {:.4}",
            rep.background[i], rep.noise[i], rep.fits[i].offset, rep.fits[i].slope
        );
    }
    println!(
        "Gemeenschappelijke achtergrond {:.5}",
        rep.common_background
    );
    match src.get(Slot::L) {
        None => write_result(out, &rgb, "RGB", true),
        Some(l) => {
            let r = channels::lrgb(l, &rgb, &lrgb_options(&fl)?)?;
            for n in &r.notes {
                println!("{n}");
            }
            write_result(out, &r.image, "LRGB", false)
        }
    }
}

/// `nightgazer-cli palet UIT.fits sho|hoo|hso|osh|eigen --ha HA --oiii O3 [--sii S2]`
fn palette_cmd(args: &[String]) -> Result<(), String> {
    use channels::Slot;
    let (pos, fl) = split_flags(args, &["uitlijnen", "sterren"], &[])?;
    let (out, name) = match pos.as_slice() {
        [o] => (o, "sho"),
        [o, p] => (o, p.as_str()),
        _ => return Err("gebruik: palet UIT.fits [sho|hoo|hso|osh|eigen] --ha HA.fits --oiii OIII.fits [--sii SII.fits]".into()),
    };
    let pal = palette::Palette::from_key(name)
        .ok_or_else(|| format!("onbekend palet {name}: sho, hoo, hso, osh of eigen"))?;
    let mut o = palette::PaletteOptions::with_palette(pal);
    if let Some(f) = fl.get("formule") {
        o.matrix = matrix::<3>(f, "formule")?;
        o.palette = palette::Palette::Eigen;
    } else if pal == palette::Palette::Eigen {
        return Err("palet eigen vraagt --formule \"R_ha,R_oiii,R_sii;G_…;B_…\"".into());
    }
    o.balance = balance_flag(&fl)?;
    o.weights = three(&fl, "gewichten", [1.0; 3])?;
    o.hue = palette::HueOptions {
        green: fnum(&fl, "groen")?.unwrap_or(0.0).clamp(0.0, 1.0),
        gold: fnum(&fl, "goud")?.unwrap_or(0.0).clamp(0.0, 1.0),
        magenta: fnum(&fl, "magenta")?.unwrap_or(0.0).clamp(0.0, 1.0),
    };
    o.stars.enabled = fl.contains_key("sterren");
    o.stars.amount = fnum(&fl, "sterren-hoeveelheid")?.unwrap_or(1.0);
    let src = read_sources(
        &fl,
        &[Slot::Ha, Slot::Oiii, Slot::Sii, Slot::R, Slot::G, Slot::B],
    )?;
    let rgb = match (src.get(Slot::R), src.get(Slot::G), src.get(Slot::B)) {
        (Some(r), Some(g), Some(b)) => {
            Some(channels::combine_rgb(r, g, b, &channels::RgbOptions::default())?.0)
        }
        _ => None,
    };
    let res = palette::combine(
        src.get(Slot::Ha),
        src.get(Slot::Oiii),
        src.get(Slot::Sii),
        rgb.as_ref(),
        &o,
    )?;
    for (k, l) in res.levels.iter().enumerate() {
        if let Some(l) = l {
            println!(
                "{}: achtergrond {:.5}, ruis {:.6}, signaal {:.5} ({:.0} σ)",
                palette::SOURCES[k],
                l.background,
                l.noise,
                l.signal,
                l.signal / l.noise.max(1e-12)
            );
        }
    }
    for n in &res.notes {
        println!("{n}");
    }
    write_result(out, &res.image, &o.palette.key().to_uppercase(), res.linear)
}

/// `nightgazer-cli lrgb L.fits RGB.fits UIT.fits`
fn lrgb_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(args, &["niet-strekken", "kleur-vast", "uitlijnen"], &[])?;
    let [l, rgb, out] = pos.as_slice() else {
        return Err("gebruik: lrgb L.fits RGB.fits UIT.fits".into());
    };
    let lum = read_mono(l)?;
    let (mut col, _) = read_rgb(rgb)?;
    if col.channels != 3 {
        return Err(format!("{rgb} is geen kleurbeeld (RGB)"));
    }
    let mut lum = lum;
    if fl.contains_key("uitlijnen") {
        let (mut v, c, _) = channels::align_images(&[&lum, &col], 0)?;
        col = v.pop().expect("twee");
        lum = v.pop().expect("twee");
        println!("Gemeenschappelijk deel: {} × {} px", c.width, c.height);
    } else if (lum.width, lum.height) != (col.width, col.height) {
        return Err(format!(
            "L is {} × {}, RGB {} × {}: voeg --uitlijnen toe",
            lum.width, lum.height, col.width, col.height
        ));
    }
    let r = channels::lrgb(&lum, &col, &lrgb_options(&fl)?)?;
    for n in &r.notes {
        println!("{n}");
    }
    write_result(out, &r.image, "LRGB", false)
}

/// `nightgazer-cli dualband IN.fits UIT`
fn dualband_cmd(args: &[String]) -> Result<(), String> {
    let (pos, fl) = split_flags(
        args,
        &["geen-correctie", "cfa", "geen-ruisweging", "sterren"],
        &[],
    )?;
    let [inp, out] = pos.as_slice() else {
        return Err(
            "gebruik: dualband IN.fits UIT (schrijft UIT-ha.fits, UIT-oiii.fits, UIT-hoo.fits)"
                .into(),
        );
    };
    let o = dualband::DualbandOptions {
        matrix: match fl.get("matrix") {
            Some(m) => matrix::<2>(m, "matrix")?,
            None => dualband::DEFAULT_MATRIX,
        },
        correct: !fl.contains_key("geen-correctie"),
        noise_weights: !fl.contains_key("geen-ruisweging"),
    };
    let ex = if fl.contains_key("cfa") {
        let (img, hdr) = fits::read(inp).map_err(|e| e.to_string())?;
        if img.channels != 1 {
            return Err(format!("{inp} is al gedebayerd; laat --cfa weg"));
        }
        let b = match fl.get("patroon") {
            Some(p) => debayer::Bayer::parse(p)
                .ok_or_else(|| format!("--patroon: onbekend patroon {p}"))?,
            None => debayer::Bayer::from_header(&hdr)
                .ok_or("geen BAYERPAT in de header: geef --patroon RGGB")?,
        };
        println!("Uit het mozaïek (superpixel, halve resolutie)");
        dualband::extract_cfa(&img, b, &o)?
    } else {
        let (img, _) = read_rgb(inp)?;
        dualband::extract(&img, &o)?
    };
    for (i, c) in ["R", "G", "B"].iter().enumerate() {
        println!(
            "{c}: achtergrond {:.5}, ruis {:.6}",
            ex.background[i], ex.noise[i]
        );
    }
    let base = stem(out);
    write_result(&format!("{base}-ha.fits"), &ex.ha, "Ha", true)?;
    write_result(&format!("{base}-oiii.fits"), &ex.oiii, "OIII", true)?;
    let pal = match fl.get("palet").map(String::as_str) {
        Some("geen") => return Ok(()),
        None => palette::Palette::Hoo,
        Some(p) => palette::Palette::from_key(p)
            .ok_or_else(|| format!("onbekend palet {p}: hoo, eigen of geen"))?,
    };
    let mut po = palette::PaletteOptions::with_palette(pal);
    if let Some(f) = fl.get("formule") {
        po.matrix = matrix::<3>(f, "formule")?;
        po.palette = palette::Palette::Eigen;
    }
    po.balance = balance_flag(&fl)?;
    po.stars.enabled = fl.contains_key("sterren");
    let res = palette::combine(Some(&ex.ha), Some(&ex.oiii), None, None, &po)?;
    for n in &res.notes {
        println!("{n}");
    }
    write_result(
        &format!("{base}-{}.fits", po.palette.key().to_lowercase()),
        &res.image,
        &po.palette.key().to_uppercase(),
        res.linear,
    )
}

/// `snelheid`: meet elke stap op synthetische beelden.
fn speed_cmd(args: &[String]) -> Result<(), String> {
    use nachtwacht_imaging::{bench, par};
    let (pos, fl) = split_flags(args, &[], &[])?;
    if let Some(p) = pos.first() {
        return Err(format!("onbekend argument: {p}"));
    }
    let mp = fnum(&fl, "mp")?.unwrap_or(20.0) as f64;
    if !(0.05..=200.0).contains(&mp) {
        return Err("--mp tussen 0.05 en 200".into());
    }
    if let Some(n) = fl.get("kernen") {
        par::set_threads(
            n.parse()
                .map_err(|_| format!("--kernen: geen getal: {n}"))?,
        );
    }
    let frames = match fl.get("frames") {
        Some(v) => v
            .parse()
            .map_err(|_| format!("--frames: geen getal: {v}"))?,
        None => 6,
    };
    let only: Vec<String> = fl
        .get("stappen")
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("nachtwacht-snelheid-{}", std::process::id()));
    let (w, h) = bench::size_for(mp);
    println!(
        "Nightgazer {} · {} threads (van {} kernen) · testbeeld {w}×{h}",
        env!("CARGO_PKG_VERSION"),
        par::threads(),
        par::detected()
    );
    println!(
        "{:<34} {:>9} {:>9} {:>8}  opmerking",
        "meting", "seconden", "MP/s", "piek MB"
    );
    let o = bench::Options {
        mp,
        only,
        dir: dir.clone(),
        frames,
    };
    let res = bench::run(
        &o,
        |m| {
            println!(
                "{:<34} {:>9.3} {:>9.1} {:>8}  {}",
                m.name,
                m.seconds,
                m.mp_per_s(),
                m.peak_mb.map_or("-".into(), |p| format!("{p:.0}")),
                m.note
            )
        },
        |s| eprintln!("  {s}"),
    );
    let _ = std::fs::remove_dir_all(&dir);
    let res = res?;

    if let Some(path) = fl.get("json") {
        let rows: Vec<serde_json::Value> = res
            .iter()
            .map(|m| {
                serde_json::json!({
                    "meting": m.name,
                    "seconden": (m.seconds * 1e4).round() / 1e4,
                    "megapixels": (m.megapixels * 1e3).round() / 1e3,
                    "mp_per_s": (m.mp_per_s() * 10.0).round() / 10.0,
                    "opmerking": m.note,
                    "controle": m.hash.map(|h| format!("{h:016x}")),
                    "piek_mb": m.peak_mb.map(|p| p.round()),
                })
            })
            .collect();
        let doc = serde_json::json!({
            "versie": env!("CARGO_PKG_VERSION"),
            "threads": par::threads(),
            "kernen": par::detected(),
            "breedte": w,
            "hoogte": h,
            "os": std::env::consts::OS,
            "metingen": rows,
        });
        std::fs::write(path, serde_json::to_string_pretty(&doc).unwrap_or_default())
            .map_err(|e| format!("{path}: {e}"))?;
        println!("JSON: {path}");
    }
    Ok(())
}
