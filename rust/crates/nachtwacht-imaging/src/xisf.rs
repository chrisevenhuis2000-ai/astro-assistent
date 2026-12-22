//! XISF lezen en schrijven: het open beeldformaat van PixInsight (Extensible Image
//! Serialization Format, versie 1.0; de specificatie staat op pixinsight.com/xisf en mag
//! vrij geïmplementeerd worden).
//!
//! Een monolithisch bestand begint met `XISF0100`, de lengte van de XML-header (32 bits,
//! little-endian), vier gereserveerde bytes en dan de header zelf. De pixels staan als
//! blok verderop in het bestand (`location="attachment:positie:lengte"`), eventueel
//! gecomprimeerd (`compression="zlib+sh:lengte:itemgrootte"`).
//!
//! Gelezen wordt het eerste beeld: UInt8, UInt16, UInt32, Float32 en Float64, planair of
//! per pixel, little- of big-endian, ongecomprimeerd of met zlib, lz4 of lz4hc (ook met
//! byte shuffling), en blokken in de header zelf (`inline:base64`, `embedded`). Zstandard
//! en losse blokbestanden niet. Geschreven wordt Float32, planair, ongecomprimeerd, met de
//! FITS-sleutels erbij; dat leest PixInsight direct.

use std::io::Read;
use std::path::Path;

use nachtwacht_i18n::tr;

use crate::fits::Header;
use crate::image::Image;

const SIGNATURE: &[u8; 8] = b"XISF0100";

/// Is dit een XISF-bestand (naar de naam)?
pub fn is_xisf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xisf"))
}

/// Eén XML-element: naam, attributen en waar het in de tekst staat.
struct Element<'a> {
    name: &'a str,
    attrs: Vec<(&'a str, String)>,
    /// Positie direct na de begintag.
    end: usize,
    /// `<naam ... />`
    empty: bool,
}

impl Element<'_> {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.0 == key)
            .map(|a| a.1.as_str())
    }
}

fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(j) = rest.find(';') else { break };
        let ent = &rest[1..j];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=j]),
        }
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    out
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// De volgende begintag vanaf `from` (commentaar, declaraties en eindtags overgeslagen).
fn next_element(xml: &str, mut from: usize) -> Option<Element<'_>> {
    loop {
        let lt = from + xml.get(from..)?.find('<')?;
        let rest = &xml[lt..];
        if rest.starts_with("<!--") {
            from = lt + rest.find("-->")? + 3;
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") || rest.starts_with("</") {
            from = lt + rest.find('>')? + 1;
            continue;
        }
        // einde van de tag: de eerste '>' buiten aanhalingstekens
        let mut quote = None;
        let mut gt = None;
        for (i, c) in rest.char_indices() {
            match (quote, c) {
                (None, '"') | (None, '\'') => quote = Some(c),
                (Some(q), c) if c == q => quote = None,
                (None, '>') => {
                    gt = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let gt = gt?;
        let inner = rest[1..gt].trim_end();
        let empty = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
        let name = &inner[..name_end];
        let mut attrs = vec![];
        let mut a = inner[name_end..].trim_start();
        while let Some(eq) = a.find('=') {
            let key = a[..eq].trim();
            let v = a[eq + 1..].trim_start();
            let Some(q) = v.chars().next().filter(|c| *c == '"' || *c == '\'') else {
                break;
            };
            let Some(close) = v[1..].find(q) else { break };
            attrs.push((key, unescape(&v[1..1 + close])));
            a = v[close + 2..].trim_start();
        }
        return Some(Element {
            name,
            attrs,
            end: lt + gt + 1,
            empty,
        });
    }
}

fn invalid(msg: impl Into<String>) -> String {
    msg.into()
}

fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for b in text.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err(invalid(tr!("ongeldige Base64 in de XISF-header"))),
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

/// Byte shuffling terugdraaien: in het blok staan eerst alle eerste bytes van elk getal,
/// dan alle tweede, enzovoort; de bytes die geen heel getal meer vormen staan achteraan.
fn unshuffle(data: &[u8], item: usize) -> Vec<u8> {
    if item < 2 {
        return data.to_vec();
    }
    let n = data.len() / item;
    let mut out = vec![0u8; data.len()];
    for j in 0..item {
        let src = &data[j * n..(j + 1) * n];
        for (i, b) in src.iter().enumerate() {
            out[i * item + j] = *b;
        }
    }
    out[n * item..].copy_from_slice(&data[n * item..]);
    out
}

/// LZ4-blok uitpakken (de blokindeling van LZ4, zoals lz4 en lz4hc die schrijven).
fn lz4_block(src: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let bad = || invalid(tr!("beschadigd LZ4-blok in het XISF-bestand"));
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut i = 0;
    while i < src.len() {
        let token = src[i];
        i += 1;
        let mut lit = (token >> 4) as usize;
        if lit == 15 {
            loop {
                let b = *src.get(i).ok_or_else(bad)?;
                i += 1;
                lit += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        out.extend_from_slice(src.get(i..i + lit).ok_or_else(bad)?);
        i += lit;
        if i >= src.len() {
            break;
        }
        let off = u16::from_le_bytes([src[i], *src.get(i + 1).ok_or_else(bad)?]) as usize;
        i += 2;
        let mut len = (token & 15) as usize + 4;
        if token & 15 == 15 {
            loop {
                let b = *src.get(i).ok_or_else(bad)?;
                i += 1;
                len += b as usize;
                if b != 255 {
                    break;
                }
            }
        }
        if off == 0 || off > out.len() {
            return Err(bad());
        }
        let start = out.len() - off;
        for k in 0..len {
            let b = out[start + k];
            out.push(b);
        }
    }
    Ok(out)
}

/// De ruwe bytes van het pixelblok: ophalen en uitpakken.
fn block(
    f: &mut std::fs::File,
    xml: &str,
    el: &Element,
    file_len: u64,
) -> Result<Vec<u8>, String> {
    use std::io::{Seek, SeekFrom};
    let location = el
        .attr("location")
        .ok_or_else(|| invalid(tr!("het beeld in het XISF-bestand heeft geen pixelblok")))?;
    let parts: Vec<&str> = location.split(':').collect();
    let raw = match parts.as_slice() {
        ["attachment" | "attached", pos, size] => {
            let pos: u64 = pos.parse().map_err(|_| invalid(location))?;
            let size: u64 = size.parse().map_err(|_| invalid(location))?;
            if pos.checked_add(size).is_none_or(|e| e > file_len) {
                return Err(invalid(tr!(
                    "het XISF-bestand is afgebroken: het pixelblok past er niet in"
                )));
            }
            let mut buf = vec![0u8; size as usize];
            f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
            f.read_exact(&mut buf).map_err(|e| e.to_string())?;
            buf
        }
        ["inline", "base64"] if !el.empty => {
            let rest = &xml[el.end..];
            let close = rest.find('<').unwrap_or(rest.len());
            base64(&rest[..close])?
        }
        ["embedded"] if !el.empty => {
            let rest = &xml[el.end..];
            let stop = rest.find("</Image").unwrap_or(rest.len());
            let d = rest[..stop]
                .find("<Data")
                .and_then(|i| next_element(rest, i))
                .ok_or_else(|| invalid(tr!("het ingesloten pixelblok ontbreekt")))?;
            let body = &rest[d.end..];
            base64(&body[..body.find('<').unwrap_or(body.len())])?
        }
        _ => {
            return Err(invalid(tr!(
                "deze plaats van het pixelblok wordt niet gelezen: {a}",
                a = location
            )))
        }
    };
    let Some(comp) = el.attr("compression") else {
        return Ok(raw);
    };
    if el.attr("subblocks").is_some() {
        return Err(invalid(tr!(
            "een XISF-bestand met een in stukken gecomprimeerd blok wordt niet gelezen"
        )));
    }
    let c: Vec<&str> = comp.split(':').collect();
    let codec = c.first().copied().unwrap_or("");
    let size: usize = c
        .get(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| invalid(comp))?;
    let (name, shuffled) = match codec.strip_suffix("+sh") {
        Some(n) => (n, true),
        None => (codec, false),
    };
    let data = match name {
        "zlib" => {
            let mut out = Vec::with_capacity(size);
            flate2::read::ZlibDecoder::new(raw.as_slice())
                .read_to_end(&mut out)
                .map_err(|e| e.to_string())?;
            out
        }
        "lz4" | "lz4hc" => lz4_block(&raw, size)?,
        other => {
            return Err(invalid(tr!(
                "de compressie {a} van dit XISF-bestand wordt niet gelezen; bewaar het zonder compressie of met zlib of lz4",
                a = other
            )))
        }
    };
    if data.len() != size {
        return Err(invalid(tr!(
            "het pixelblok in het XISF-bestand heeft niet de aangegeven lengte"
        )));
    }
    Ok(if shuffled {
        let item = c.get(2).and_then(|s| s.parse().ok()).unwrap_or(1);
        unshuffle(&data, item)
    } else {
        data
    })
}

struct Opened {
    file: std::fs::File,
    len: u64,
    xml: String,
}

fn open(path: &Path) -> Result<Opened, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut head = [0u8; 16];
    file.read_exact(&mut head)
        .map_err(|_| invalid(tr!("geen XISF-bestand")))?;
    if &head[..8] != SIGNATURE {
        return Err(invalid(tr!("geen XISF-bestand")));
    }
    let n = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as u64;
    if n == 0 || 16 + n > len {
        return Err(invalid(tr!("het XISF-bestand is afgebroken")));
    }
    let mut xml = vec![0u8; n as usize];
    file.read_exact(&mut xml).map_err(|e| e.to_string())?;
    let xml = String::from_utf8_lossy(&xml).into_owned();
    Ok(Opened { file, len, xml })
}

/// Het eerste `<Image>` met de FITS-sleutels die erin staan.
fn image_element(xml: &str) -> Result<(Element<'_>, Header), String> {
    let mut at = 0;
    let el = loop {
        let e = next_element(xml, at)
            .ok_or_else(|| invalid(tr!("er staat geen beeld in het XISF-bestand")))?;
        at = e.end;
        if e.name == "Image" {
            break e;
        }
    };
    let mut hdr = Header::default();
    if !el.empty {
        let stop = xml[el.end..]
            .find("</Image")
            .map(|i| el.end + i)
            .unwrap_or(xml.len());
        let mut at = el.end;
        while let Some(k) = next_element(xml, at).filter(|k| k.end <= stop) {
            at = k.end;
            if k.name != "FITSKeyword" {
                continue;
            }
            let name = k.attr("name").unwrap_or("").trim().to_string();
            if name.is_empty() || name == "COMMENT" || name == "HISTORY" {
                continue;
            }
            let v = k.attr("value").unwrap_or("").trim();
            // tekst staat zoals in FITS tussen enkele aanhalingstekens
            let v = v
                .strip_prefix('\'')
                .map(|s| s.strip_suffix('\'').unwrap_or(s).trim_end())
                .unwrap_or(v)
                .replace("''", "'");
            hdr.cards
                .push((name, v, k.attr("comment").unwrap_or("").trim().to_string()));
        }
    }
    Ok((el, hdr))
}

/// Alleen de FITS-sleutels (voor het sorteren van opnamen).
pub fn read_header(path: impl AsRef<Path>) -> Result<Header, String> {
    let o = open(path.as_ref())?;
    image_element(&o.xml).map(|x| x.1)
}

/// Lees het eerste beeld. Gehele getallen worden naar 0..1 geschaald, drijvende komma met
/// de opgegeven grenzen (`bounds`).
pub fn read(path: impl AsRef<Path>) -> Result<(Image, Header), String> {
    let mut o = open(path.as_ref())?;
    let (el, mut hdr) = image_element(&o.xml)?;
    let geometry = el.attr("geometry").unwrap_or("");
    let dims: Vec<usize> = geometry.split(':').filter_map(|s| s.parse().ok()).collect();
    let [w, h, c] = dims[..] else {
        return Err(invalid(tr!(
            "alleen tweedimensionale beelden worden gelezen (geometry {a})",
            a = geometry
        )));
    };
    if w == 0 || h == 0 || c == 0 {
        return Err(invalid(tr!("het beeld in het XISF-bestand is leeg")));
    }
    let format = el.attr("sampleFormat").unwrap_or("");
    let size = match format {
        "UInt8" => 1,
        "UInt16" => 2,
        "UInt32" | "Float32" => 4,
        "Float64" => 8,
        other => {
            return Err(invalid(tr!(
                "het getalformaat {a} van dit XISF-bestand wordt niet gelezen",
                a = other
            )))
        }
    };
    let big = el.attr("byteOrder") == Some("big");
    let normal = el.attr("pixelStorage") == Some("Normal");
    let (lo, hi) = el
        .attr("bounds")
        .and_then(|b| b.split_once(':'))
        .and_then(|(a, b)| Some((a.parse::<f64>().ok()?, b.parse::<f64>().ok()?)))
        .filter(|(a, b)| b > a)
        .unwrap_or((0.0, 1.0));
    let data = block(&mut o.file, &o.xml, &el, o.len)?;
    let n = w * h;
    if data.len() < n * c * size {
        return Err(invalid(tr!(
            "het pixelblok in het XISF-bestand is te kort voor {w} × {h} × {c}",
            w = w,
            h = h,
            c = c
        )));
    }
    let scale = (1.0 / (hi - lo)) as f32;
    let value = |b: &[u8]| -> f32 {
        match format {
            "UInt8" => b[0] as f32 / 255.0,
            "UInt16" => {
                let v = if big {
                    u16::from_be_bytes([b[0], b[1]])
                } else {
                    u16::from_le_bytes([b[0], b[1]])
                };
                v as f32 / 65535.0
            }
            "UInt32" => {
                let a = [b[0], b[1], b[2], b[3]];
                let v = if big {
                    u32::from_be_bytes(a)
                } else {
                    u32::from_le_bytes(a)
                };
                (v as f64 / 4_294_967_295.0) as f32
            }
            "Float32" => {
                let a = [b[0], b[1], b[2], b[3]];
                let v = if big {
                    f32::from_be_bytes(a)
                } else {
                    f32::from_le_bytes(a)
                };
                (v - lo as f32) * scale
            }
            _ => {
                let a = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
                let v = if big {
                    f64::from_be_bytes(a)
                } else {
                    f64::from_le_bytes(a)
                };
                ((v - lo) / (hi - lo)) as f32
            }
        }
    };
    let mut img = Image::new(w, h, c);
    crate::par::chunks_mut(&mut img.data, crate::par::CHUNK, |start, out| {
        for (k, o) in out.iter_mut().enumerate() {
            let i = start + k;
            // planair: kanaal na kanaal; normaal: per pixel alle kanalen
            let at = if normal {
                let (ch, px) = (i / n, i % n);
                px * c + ch
            } else {
                i
            };
            let v = value(&data[at * size..(at + 1) * size]);
            *o = if v.is_finite() { v } else { 0.0 };
        }
    });
    if hdr.get("NAXIS1").is_none() {
        hdr.set("NAXIS1", w.to_string());
        hdr.set("NAXIS2", h.to_string());
    }
    Ok((img, hdr))
}

/// Dagen sinds 1970 naar jaar, maand, dag (algoritme van Howard Hinnant, *chrono-Compatible
/// Low-Level Date Algorithms*).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn now_iso() -> String {
    let s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (y, m, d) = civil(s.div_euclid(86_400));
    let t = s.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        t / 3600,
        t / 60 % 60,
        t % 60
    )
}

/// FITS-sleutels die de vorm van het bestand beschrijven horen niet in XISF: die staat in
/// `geometry` en `sampleFormat`.
fn structural(key: &str) -> bool {
    matches!(
        key,
        "SIMPLE" | "BITPIX" | "NAXIS" | "EXTEND" | "BZERO" | "BSCALE" | "END"
    ) || key.starts_with("NAXIS")
}

fn fits_value(v: &str) -> String {
    let t = v.trim();
    let plain = t == "T" || t == "F" || t.replace('D', "E").parse::<f64>().is_ok();
    if plain {
        t.to_string()
    } else {
        format!("'{}'", t.replace('\'', "''"))
    }
}

/// Schrijf als XISF: Float32, planair, zonder compressie, met de FITS-sleutels uit `header`.
pub fn write(path: impl AsRef<Path>, img: &Image, header: Option<&Header>) -> Result<(), String> {
    use std::io::Write;
    let bytes = img.data.len() * 4;
    let mut keys = String::new();
    for (k, v, c) in header.map(|h| h.cards.as_slice()).unwrap_or(&[]) {
        if structural(k) {
            continue;
        }
        keys.push_str(&format!(
            "<FITSKeyword name=\"{}\" value=\"{}\" comment=\"{}\"/>",
            escape(k),
            escape(&fits_value(v)),
            escape(c)
        ));
    }
    let xml = |pos: usize| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <xisf version=\"1.0\" xmlns=\"http://www.pixinsight.com/xisf\" \
             xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
             xsi:schemaLocation=\"http://www.pixinsight.com/xisf http://pixinsight.com/xisf/xisf-1.0.xsd\">\
             <Image geometry=\"{}:{}:{}\" sampleFormat=\"Float32\" bounds=\"0:1\" colorSpace=\"{}\" \
             pixelStorage=\"Planar\" location=\"attachment:{pos}:{bytes}\">{keys}</Image>\
             <Metadata><Property id=\"XISF:CreationTime\" type=\"TimePoint\" value=\"{}\"/>\
             <Property id=\"XISF:CreatorApplication\" type=\"String\">Nightgazer</Property></Metadata>\
             </xisf>\n",
            img.width,
            img.height,
            img.channels,
            if img.channels >= 3 { "RGB" } else { "Gray" },
            now_iso(),
        )
    };
    // het blok begint op een veelvoud van 4096 na de header; de positie staat zelf in de
    // header, dus eerst de lengte bepalen met een positie van dezelfde lengte
    let mut pos = 4096;
    let mut text = xml(pos);
    while 16 + text.len() > pos {
        pos = (16 + text.len()).div_ceil(4096) * 4096;
        text = xml(pos);
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut w = std::io::BufWriter::new(file);
    let io = |e: std::io::Error| e.to_string();
    w.write_all(SIGNATURE).map_err(io)?;
    w.write_all(&(text.len() as u32).to_le_bytes()).map_err(io)?;
    w.write_all(&[0u8; 4]).map_err(io)?;
    w.write_all(text.as_bytes()).map_err(io)?;
    w.write_all(&vec![0u8; pos - 16 - text.len()]).map_err(io)?;
    let mut buf = Vec::with_capacity(1 << 16);
    for chunk in img.data.chunks(1 << 14) {
        buf.clear();
        for v in chunk {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        w.write_all(&buf).map_err(io)?;
    }
    w.flush().map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(c: usize) -> Image {
        Image::from_fn(7, 5, c, |x, y, k| {
            (x as f32 * 0.1 + y as f32 * 0.03 + k as f32 * 0.2).min(1.0)
        })
    }

    #[test]
    fn round_trip_keeps_pixels_and_keywords() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.xisf");
        let img = sample(3);
        let mut h = Header::default();
        h.set("OBJECT", "M 42 <Orion's>");
        h.set("EXPTIME", "180.5");
        h.set("NAXIS1", "7");
        write(&p, &img, Some(&h)).unwrap();
        let (back, hb) = read(&p).unwrap();
        assert_eq!(back, img);
        assert_eq!(hb.get("OBJECT"), Some("M 42 <Orion's>"));
        assert_eq!(hb.get_f64("EXPTIME"), Some(180.5));
        assert_eq!(read_header(&p).unwrap().get("OBJECT"), hb.get("OBJECT"));
        // het blok staat op een veelvoud van 4096
        let raw = std::fs::read(&p).unwrap();
        assert_eq!(raw.len(), 4096 + 7 * 5 * 3 * 4);
    }

    /// Een bestand zoals een ander programma het schrijft: UInt16, per pixel opgeslagen,
    /// zlib met byte shuffling.
    fn foreign(codec: &str, pack: impl Fn(&[u8]) -> Vec<u8>) -> (tempfile::TempDir, Image) {
        let (w, h, c) = (4usize, 3usize, 3usize);
        let img = Image::from_fn(w, h, c, |x, y, k| {
            ((x + 10 * y + 100 * k) as f32 * 257.0) / 65535.0
        });
        // normaal: per pixel de kanalen achter elkaar
        let mut raw = vec![];
        for i in 0..w * h {
            for k in 0..c {
                let v = (img.plane(k)[i] * 65535.0).round() as u16;
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        // byte shuffling: eerst alle lage bytes, dan alle hoge
        let n = raw.len() / 2;
        let mut sh = vec![0u8; raw.len()];
        for i in 0..n {
            sh[i] = raw[2 * i];
            sh[n + i] = raw[2 * i + 1];
        }
        let packed = pack(&sh);
        let xml = |pos: usize| {
            format!(
                "<?xml version=\"1.0\"?><!-- test --><xisf version=\"1.0\"><Image geometry=\"{w}:{h}:{c}\" \
                 sampleFormat=\"UInt16\" colorSpace=\"RGB\" pixelStorage=\"Normal\" \
                 compression=\"{codec}+sh:{}:2\" location=\"attachment:{pos}:{}\">\
                 <FITSKeyword name=\"FILTER\" value=\"'Ha &amp; OIII'\" comment=\"\"/></Image></xisf>",
                raw.len(),
                packed.len()
            )
        };
        let text = xml(1000);
        let mut file = SIGNATURE.to_vec();
        file.extend_from_slice(&(text.len() as u32).to_le_bytes());
        file.extend_from_slice(&[0; 4]);
        file.extend_from_slice(text.as_bytes());
        file.resize(1000, 0);
        file.extend_from_slice(&packed);
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.xisf"), file).unwrap();
        (dir, img)
    }

    #[test]
    fn reads_shuffled_zlib_in_pixel_order() {
        let (dir, img) = foreign("zlib", |d| {
            use std::io::Write;
            let mut e =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(d).unwrap();
            e.finish().unwrap()
        });
        let (back, h) = read(dir.path().join("b.xisf")).unwrap();
        assert_eq!((back.width, back.height, back.channels), (4, 3, 3));
        for (a, b) in back.data.iter().zip(&img.data) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(h.get("FILTER"), Some("Ha & OIII"));
    }

    #[test]
    fn reads_lz4_blocks() {
        // LZ4 met alleen letterlijke bytes: token 0xF0 + lengtebytes, dan de data
        let (dir, img) = foreign("lz4", |d| {
            let mut out = vec![0xF0];
            let mut rest = d.len() - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(rest as u8);
            out.extend_from_slice(d);
            out
        });
        let (back, _) = read(dir.path().join("b.xisf")).unwrap();
        for (a, b) in back.data.iter().zip(&img.data) {
            assert!((a - b).abs() < 1e-6);
        }
        // en een blok met een herhaling: "abcabcabcabc" als 3 letterlijke + kopie van 9
        let packed = [0x35, b'a', b'b', b'c', 3, 0];
        assert_eq!(lz4_block(&packed, 12).unwrap(), b"abcabcabcabc");
    }

    #[test]
    fn refuses_what_is_not_xisf() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.xisf");
        std::fs::write(&p, b"SIMPLE  =                    T").unwrap();
        assert!(read(&p).is_err());
        assert!(is_xisf(&p));
        assert!(!is_xisf(Path::new("a.fits")));
    }

    #[test]
    fn dates_are_right() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
    }
}
