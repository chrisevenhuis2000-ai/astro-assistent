//! Telefoonpagina: een kleine webpagina op het thuisnetwerk met de status van de nacht,
//! zodat je vanaf de bank of uit bed kunt kijken of alles nog loopt. Alleen lezen, geen
//! knoppen, en alleen aan als je hem in Instellingen aanzet.
//!
//! Gewone `std::net`, geen webserver-bibliotheek: drie adressen (`/`, `/status.json`,
//! `/laatste.jpg`) is alles wat nodig is.

use nachtwacht_core::watch::Level;
use nachtwacht_i18n::tr;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Wat de pagina laat zien; de app vult dit na elke statusronde.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub updated: String,
    pub connected: bool,
    pub rows: Vec<(String, String, bool)>,
    pub alerts: Vec<(Level, String)>,
    pub frames: usize,
    pub hfr: Option<f64>,
    pub rms: Option<f64>,
    pub flip: Option<String>,
    /// (uur, bewolking %, temperatuur min dauwpunt)
    pub weather: Vec<(String, f64, f64)>,
    pub jpg: Option<Arc<Vec<u8>>>,
    /// Scherpstellen (hulp of autofocus) loopt: de cijfers om van een afstand te lezen.
    pub focus: Option<FocusView>,
    /// Pooluitlijning loopt: de fout en de richting van de knoppen.
    pub polar: Option<PolarView>,
    /// De NINA-koppeling staat aan (anders geen NINA-meldingen op de pagina).
    pub nina: bool,
}

/// Wat de telefoonpagina over de pooluitlijning toont (alleen lezen).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PolarView {
    pub phase: String,
    pub total: Option<f64>,
    pub alt: Option<f64>,
    /// Links-rechts gezien van achter de montering (positief = te ver naar rechts).
    pub right: Option<f64>,
    pub alt_advice: String,
    pub az_advice: String,
    pub tolerance: f64,
    /// Vorige standen (rechts, hoogte), boogminuten.
    pub trail: Vec<(f64, f64)>,
}

impl PolarView {
    /// De roos als SVG: midden = de pool, de stip = waar de as nu wijst.
    pub fn svg(&self) -> String {
        let max = self
            .trail
            .iter()
            .map(|(x, y)| x.hypot(*y))
            .chain(self.total)
            .fold(self.tolerance * 4.0, f64::max)
            * 1.1;
        let k = |m: f64| (m / max).sqrt().min(1.0) * 120.0;
        let to = |x: f64, y: f64| {
            let m = x.hypot(y);
            if m < 1e-9 {
                return (150.0, 150.0);
            }
            (150.0 + x / m * k(m), 150.0 - y / m * k(m))
        };
        let mut s = String::from(
            r#"<svg viewBox="0 0 300 300" width="100%" style="max-width:340px;display:block;margin:auto">"#,
        );
        s.push_str(r#"<rect width="300" height="300" rx="12" fill="var(--g)"/>"#);
        s.push_str(r#"<line x1="30" y1="150" x2="270" y2="150" stroke="var(--r)"/><line x1="150" y1="30" x2="150" y2="270" stroke="var(--r)"/>"#);
        s.push_str(&format!(
            r#"<circle cx="150" cy="150" r="{:.1}" fill="none" stroke="var(--ok)" stroke-width="2"/>"#,
            k(self.tolerance)
        ));
        for f in [2.0, 5.0, 10.0, 20.0, 50.0, 100.0] {
            if self.tolerance * f < max {
                s.push_str(&format!(
                    r#"<circle cx="150" cy="150" r="{:.1}" fill="none" stroke="var(--r)"/>"#,
                    k(self.tolerance * f)
                ));
            }
        }
        let mut pts: Vec<(f64, f64)> = self.trail.iter().map(|(x, y)| to(*x, *y)).collect();
        if let (Some(r), Some(a)) = (self.right, self.alt) {
            pts.push(to(r, a));
        }
        if pts.len() > 1 {
            let d: Vec<String> = pts.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect();
            s.push_str(&format!(
                r#"<polyline points="{}" fill="none" stroke="var(--a)" stroke-opacity=".5" stroke-width="2"/>"#,
                d.join(" ")
            ));
        }
        if let Some((x, y)) = pts.last().filter(|_| self.right.is_some()) {
            let ok = self.total.is_some_and(|t| t <= self.tolerance);
            s.push_str(&format!(
                r#"<circle cx="{x:.1}" cy="{y:.1}" r="9" fill="var(--{})"/>"#,
                if ok { "ok" } else { "a" }
            ));
        }
        s.push_str("</svg>");
        s
    }
}

/// Wat de telefoonpagina over het scherpstellen toont (alleen lezen).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocusView {
    pub title: String,
    pub hfr: Option<f64>,
    pub best: Option<f64>,
    /// "beter", "slechter", of de fase van de autofocus.
    pub trend: String,
    /// Fout en advies van het Bahtinov-masker.
    pub bahtinov: Option<String>,
}

#[derive(Default)]
pub struct Phone {
    pub view: Arc<Mutex<View>>,
    stop: Option<Arc<AtomicBool>>,
    pub port: u16,
    pub url: Option<String>,
    pub error: Option<String>,
}

impl Phone {
    pub fn running(&self) -> bool {
        self.stop.is_some()
    }

    /// Zet de server aan of uit zodat hij klopt met de instellingen.
    pub fn sync(&mut self, enabled: bool, port: u16) {
        if self.running() && (!enabled || port != self.port) {
            self.stop_server();
        }
        if enabled && !self.running() && self.error.is_none() {
            self.start(port);
        }
        if !enabled {
            self.error = None;
        }
    }

    fn start(&mut self, port: u16) {
        self.port = port;
        let listener = match TcpListener::bind(("0.0.0.0", port)) {
            Ok(l) => l,
            Err(e) => {
                self.error = Some(tr!(
                    "Poort {port} is niet vrij ({e}). Kies een andere poort.",
                    port = port,
                    e = e
                ));
                return;
            }
        };
        let _ = listener.set_nonblocking(true);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let view = self.view.clone();
        std::thread::spawn(move || {
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let v = view.clone();
                        std::thread::spawn(move || {
                            let _ = handle(s, &v);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(150)),
                }
            }
        });
        self.stop = Some(stop);
        self.url = Some(format!("http://{}:{port}", local_ip()));
        self.error = None;
    }

    pub fn stop_server(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
        self.url = None;
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.stop_server();
    }
}

/// Het adres van deze computer op het thuisnetwerk. Een UDP-"verbinding" stuurt niets
/// weg, maar laat het systeem wel de netwerkkaart kiezen.
pub fn local_ip() -> String {
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.0.2.1:9")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "localhost".into())
}

fn handle(mut s: TcpStream, view: &Mutex<View>) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(&s).read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("/");
    let path = path.split('?').next().unwrap_or("/");
    let v = view.lock().map(|v| v.clone()).unwrap_or_default();
    let (status, ctype, body): (&str, &str, Vec<u8>) = match path {
        "/" | "/index.html" => ("200 OK", "text/html; charset=utf-8", page(&v).into_bytes()),
        "/status.json" => ("200 OK", "application/json", json(&v).into_bytes()),
        "/laatste.jpg" => match &v.jpg {
            Some(j) => ("200 OK", "image/jpeg", j.to_vec()),
            None => ("404 Not Found", "text/plain", b"nog geen beeld".to_vec()),
        },
        _ => ("404 Not Found", "text/plain", b"niet gevonden".to_vec()),
    };
    write!(
        s,
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    s.write_all(&body)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json(v: &View) -> String {
    serde_json::json!({
        "updated": v.updated,
        "connected": v.connected,
        "devices": v.rows.iter().map(|(n, t, ok)| serde_json::json!({"name": n, "text": t, "ok": ok})).collect::<Vec<_>>(),
        "alerts": v.alerts.iter().map(|(l, t)| serde_json::json!({"level": format!("{l:?}").to_lowercase(), "text": t})).collect::<Vec<_>>(),
        "frames": v.frames,
        "hfr": v.hfr,
        "rms": v.rms,
        "flip": v.flip,
        "focus": v.focus.as_ref().map(|f| serde_json::json!({
            "title": f.title,
            "hfr": f.hfr,
            "best": f.best,
            "trend": f.trend,
            "bahtinov": f.bahtinov,
        })),
        "polar": v.polar.as_ref().map(|p| serde_json::json!({
            "phase": p.phase,
            "total": p.total,
            "alt": p.alt,
            "right": p.right,
            "alt_advice": p.alt_advice,
            "az_advice": p.az_advice,
            "tolerance": p.tolerance,
        })),
    })
    .to_string()
}

/// De pagina zelf: huisstijl van nightgazer.space, rood als het donker moet blijven
/// (knop rechtsboven, onthouden in de browser). Ververst elke 15 s.
pub fn page(v: &View) -> String {
    let mut h = String::new();
    h.push_str(r#"<!DOCTYPE html><html lang=""#);
    h.push_str(nachtwacht_i18n::lang().code());
    h.push_str(r#""><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="refresh" content="REFRESH"><title>Nightgazer</title><style>
:root{--g:#0e1022;--p:#15182f;--r:#272c50;--i:#eef2fb;--m:#9aa6c8;--a:#378add;--ok:#4fd39b;--w:#e5a93c;--c:#e0685a}
html.red{--g:#000;--p:#0a0000;--r:#2a0808;--i:#ff4a4a;--m:#b02a2a;--a:#ff3b3b;--ok:#ff5c5c;--w:#e03a2a;--c:#ff2020}
body{margin:0;background:var(--g);color:var(--i);font:15px/1.45 Inter,system-ui,sans-serif;padding:16px;max-width:560px;margin:auto}
h1{font-size:18px;margin:0}.top{display:flex;justify-content:space-between;align-items:center;margin-bottom:12px}
.sub,.lbl{color:var(--m);font-size:12px}.lbl{font-family:"JetBrains Mono",ui-monospace,monospace;letter-spacing:.06em;margin:16px 0 6px}
.card{background:var(--p);border:1px solid var(--r);border-radius:10px;padding:12px 14px;margin:8px 0}
.row{display:flex;gap:10px;padding:4px 0}.dot{width:8px;height:8px;border-radius:4px;margin-top:7px;flex:none}
.kpis{display:grid;grid-template-columns:repeat(3,1fr);gap:8px}.kpi b{display:block;font-size:20px;font-family:"JetBrains Mono",ui-monospace,monospace}
.al{border-left:3px solid var(--w)}.al.critical{border-left-color:var(--c)}.al.info{border-left-color:var(--a)}
img{width:100%;border-radius:8px;display:block}button{background:none;border:1px solid var(--r);color:var(--m);border-radius:6px;padding:4px 8px}
table{width:100%;border-collapse:collapse;font-size:13px}td{padding:3px 0;color:var(--m)}td:first-child{color:var(--i)}
html.red img{filter:grayscale(1) sepia(1) hue-rotate(-50deg) saturate(4) brightness(.6)}
.focus b{font-size:56px;line-height:1.1}
</style><script>if(localStorage.red==='1')document.documentElement.classList.add('red')</script></head><body>
<div class="top"><div><h1>Nightgazer</h1>"#);
    // tijdens het scherpstellen vaker verversen
    let fast = v.focus.is_some() || v.polar.is_some();
    let h = h.replace("REFRESH", if fast { "3" } else { "15" });
    let mut h = h;
    h.push_str(&format!(
        r#"<div class="sub">{}</div></div><button onclick="localStorage.red=localStorage.red==='1'?'0':'1';location.reload()">{}</button></div>"#,
        if v.connected || !v.nina {
            tr!("Bijgewerkt {a}", a = esc(&v.updated))
        } else {
            tr!("NINA niet verbonden").into()
        },
        tr!("Rood")
    ));
    for (l, t) in &v.alerts {
        let cls = match l {
            Level::Critical => "critical",
            Level::Warning => "warning",
            Level::Info => "info",
        };
        h.push_str(&format!(r#"<div class="card al {cls}">{}</div>"#, esc(t)));
    }
    let f = |x: Option<f64>, d: usize, unit: &str| {
        x.map(|x| format!("{x:.d$}{unit}"))
            .unwrap_or_else(|| "–".into())
    };
    if let Some(pv) = &v.polar {
        h.push_str(&format!(
            r#"<div class="card kpi focus"><span class="sub">{} · {}</span><b>{}</b>{}<div style="font-size:20px;margin-top:6px">{}<br>{}</div></div>"#,
            tr!("Pooluitlijning"),
            esc(&pv.phase),
            f(pv.total, 1, "′"),
            pv.svg(),
            esc(&pv.alt_advice),
            esc(&pv.az_advice)
        ));
    }
    if let Some(fc) = &v.focus {
        h.push_str(&format!(
            r#"<div class="card kpi focus"><span class="sub">{} · HFR</span><b>{}</b><span class="sub">{}</span>"#,
            esc(&fc.title),
            f(fc.hfr, 2, ""),
            esc(&tr!("beste {a} {b}", a = f(fc.best, 2, ""), b = fc.trend))
        ));
        if let Some(b) = &fc.bahtinov {
            h.push_str(&format!(
                r#"<div style="font-size:24px;margin-top:6px">{}</div>"#,
                esc(b)
            ));
        }
        h.push_str("</div>");
    }
    h.push_str(&format!(
        r#"<div class="kpis"><div class="card kpi"><span class="sub">Guiding</span><b>{}</b></div><div class="card kpi"><span class="sub">HFR</span><b>{}</b></div><div class="card kpi"><span class="sub">{}</span><b>{}</b></div></div>"#,
        f(v.rms, 2, "\""),
        f(v.hfr, 2, ""),
        tr!("Flip over"),
        esc(v.flip.as_deref().unwrap_or("–"))
    ));
    if v.jpg.is_some() {
        h.push_str(&format!(
            r#"<div class="lbl">{}</div><img src="/laatste.jpg?{}" alt="{}">"#,
            tr!("LAATSTE OPNAME · {n} DEZE NACHT", n = v.frames),
            esc(&v.updated),
            tr!("Laatste opname")
        ));
    }
    h.push_str(&format!(
        r#"<div class="lbl">{}</div><div class="card">"#,
        tr!("APPARATUUR")
    ));
    if v.rows.is_empty() {
        h.push_str(&format!(
            r#"<span class="sub">{}</span>"#,
            if v.nina {
                tr!("Geen status van NINA.")
            } else {
                tr!("Geen apparaatstatus.")
            }
        ));
    }
    for (n, t, ok) in &v.rows {
        h.push_str(&format!(
            r#"<div class="row"><span class="dot" style="background:var(--{})"></span><div><b>{}</b><br><span class="sub">{}</span></div></div>"#,
            if *ok { "ok" } else { "c" },
            esc(n),
            esc(t)
        ));
    }
    h.push_str("</div>");
    if !v.weather.is_empty() {
        h.push_str(&format!(
            r#"<div class="lbl">{}</div><div class="card"><table>"#,
            tr!("KOMENDE UREN")
        ));
        for (t, c, d) in &v.weather {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(t),
                tr!("wolken {c}%", c = format!("{c:.0}")),
                tr!("dauwmarge {d}°", d = format!("{d:.1}"))
            ));
        }
        h.push_str("</table></div>");
    }
    h.push_str("</body></html>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn page_escapes_and_shows_alerts() {
        let v = View {
            connected: true,
            updated: "23:10".into(),
            rows: vec![("Camera".into(), "6D <Exposing>".into(), true)],
            alerts: vec![(Level::Critical, "Guiding weg".into())],
            rms: Some(0.734),
            ..Default::default()
        };
        let h = page(&v);
        assert!(h.contains("6D &lt;Exposing&gt;"));
        assert!(h.contains(r#"al critical">Guiding weg"#));
        assert!(h.contains("0.73\""));
        assert!(!h.contains("/laatste.jpg"));
        assert!(h.contains(r#"content="15""#));
        let mut v2 = v.clone();
        v2.focus = Some(FocusView {
            title: "Scherpstellen".into(),
            hfr: Some(2.345),
            best: Some(2.1),
            trend: "beter".into(),
            bahtinov: Some("+12 µm · draai naar binnen".into()),
        });
        let h2 = page(&v2);
        assert!(h2.contains("2.35") && h2.contains("draai naar binnen"));
        assert!(h2.contains(r#"content="3""#));
        let mut v3 = v.clone();
        v3.polar = Some(PolarView {
            phase: "Bijstellen".into(),
            total: Some(3.25),
            alt: Some(3.0),
            right: Some(-1.25),
            alt_advice: "3,0′ te hoog".into(),
            az_advice: "1,3′ te ver naar links".into(),
            tolerance: 1.0,
            trail: vec![(-10.0, 20.0), (-5.0, 8.0)],
        });
        let h3 = page(&v3);
        assert!(h3.contains("3.2′") || h3.contains("3.3′"), "{h3}");
        assert!(h3.contains("<svg") && h3.contains("polyline") && h3.contains("te ver naar links"));
        assert!(h3.contains(r#"content="3""#));
        let j3: serde_json::Value = serde_json::from_str(&json(&v3)).unwrap();
        assert_eq!(j3["polar"]["tolerance"], 1.0);
        let j2: serde_json::Value = serde_json::from_str(&json(&v2)).unwrap();
        assert_eq!(j2["focus"]["best"], 2.1);
        let j: serde_json::Value = serde_json::from_str(&json(&v)).unwrap();
        assert_eq!(j["alerts"][0]["level"], "critical");
    }

    #[test]
    fn serves_on_the_network() {
        // poort 0 kan niet: zoek zelf een vrije poort
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut ph = Phone::default();
        ph.view.lock().unwrap().jpg = Some(Arc::new(vec![0xFF, 0xD8, 0xFF]));
        ph.sync(true, port);
        assert!(ph.running(), "{:?}", ph.error);
        let get = |path: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut out = Vec::new();
            s.read_to_end(&mut out).unwrap();
            out
        };
        let home = String::from_utf8(get("/")).unwrap();
        assert!(home.starts_with("HTTP/1.1 200"));
        assert!(home.contains("Nightgazer"));
        assert!(get("/laatste.jpg?1").ends_with(&[0xFF, 0xD8, 0xFF]));
        assert!(String::from_utf8(get("/x")).unwrap().contains("404"));
        ph.sync(false, port);
        assert!(!ph.running());
    }
}
