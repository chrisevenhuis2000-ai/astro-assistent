//! Het kleine stukje XML dat INDI gebruikt: een stroom van losse elementen zonder
//! omhullend document, met attributen, tekst en één laag kinderen. Eigen lezer, zodat een
//! groot beeld (base64 in een `oneBLOB`) niet telkens opnieuw doorzocht wordt.

/// Eén element met zijn attributen, tekst en kinderen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<Element>,
}

impl Element {
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

/// Leest elementen uit binnenkomende bytes.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
    /// Tot hier is al gezocht naar het einde van het huidige element.
    scanned: usize,
}

/// Groter dan dit mag één element niet worden (een beeld van 100 MP in base64 past ruim).
const MAX_ELEMENT: usize = 600 * 1024 * 1024;

impl Reader {
    pub fn feed(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Het volgende volledige element, `Ok(None)` als er nog bytes ontbreken.
    pub fn next(&mut self) -> Result<Option<Element>, String> {
        loop {
            // rommel voor het eerste '<' (witruimte tussen elementen) overslaan
            let start = match self.buf.iter().position(|b| *b == b'<') {
                Some(i) => i,
                None => {
                    self.buf.clear();
                    self.scanned = 0;
                    return Ok(None);
                }
            };
            if start > 0 {
                self.buf.drain(..start);
                self.scanned = 0;
            }
            // <?xml …?> en <!-- … --> overslaan
            if self.buf.starts_with(b"<?") || self.buf.starts_with(b"<!") {
                let close: &[u8] = if self.buf.starts_with(b"<!--") {
                    b"-->"
                } else {
                    b">"
                };
                match find(&self.buf, close, 0) {
                    Some(i) => {
                        self.buf.drain(..i + close.len());
                        self.scanned = 0;
                        continue;
                    }
                    None => return Ok(None),
                }
            }
            // het eind van de openingstag
            let Some(gt) = find(&self.buf, b">", 0) else {
                if self.buf.len() > 1 << 20 {
                    return Err("openingstag zonder einde".into());
                }
                return Ok(None);
            };
            let end = if self.buf[gt - 1] == b'/' {
                gt + 1
            } else {
                let name_end = self.buf[1..gt]
                    .iter()
                    .position(|b| b.is_ascii_whitespace())
                    .map_or(gt, |i| i + 1);
                let mut close = Vec::with_capacity(name_end + 2);
                close.extend_from_slice(b"</");
                close.extend_from_slice(&self.buf[1..name_end]);
                close.push(b'>');
                let from = self.scanned.max(gt + 1).saturating_sub(close.len());
                match find(&self.buf, &close, from.max(gt + 1).min(self.buf.len())) {
                    Some(i) => i + close.len(),
                    None => {
                        if self.buf.len() > MAX_ELEMENT {
                            return Err("element te groot".into());
                        }
                        self.scanned = self.buf.len();
                        return Ok(None);
                    }
                }
            };
            let el = {
                let mut p = Parser {
                    s: &self.buf[..end],
                    i: 0,
                };
                p.element()?
            };
            self.buf.drain(..end);
            self.scanned = 0;
            return Ok(Some(el));
        }
    }
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() || from > hay.len() - needle.len() {
        return None;
    }
    let first = needle[0];
    let mut i = from;
    let last = hay.len() - needle.len();
    while i <= last {
        match hay[i..=last].iter().position(|b| *b == first) {
            Some(d) => {
                i += d;
                if &hay[i..i + needle.len()] == needle {
                    return Some(i);
                }
                i += 1;
            }
            None => return None,
        }
    }
    None
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }

    fn name(&mut self) -> String {
        let a = self.i;
        while self.i < self.s.len()
            && !self.s[self.i].is_ascii_whitespace()
            && !matches!(self.s[self.i], b'>' | b'/' | b'=')
        {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[a..self.i]).into_owned()
    }

    fn element(&mut self) -> Result<Element, String> {
        if self.s.get(self.i) != Some(&b'<') {
            return Err("geen element".into());
        }
        self.i += 1;
        let mut el = Element {
            name: self.name(),
            ..Element::default()
        };
        if el.name.is_empty() {
            return Err("element zonder naam".into());
        }
        // attributen
        loop {
            self.skip_ws();
            match self.s.get(self.i) {
                None => return Err("afgebroken element".into()),
                Some(b'/') => {
                    self.i += 2;
                    return Ok(el);
                }
                Some(b'>') => {
                    self.i += 1;
                    break;
                }
                Some(_) => {
                    let key = self.name();
                    self.skip_ws();
                    if self.s.get(self.i) != Some(&b'=') {
                        return Err(format!("attribuut {key} zonder waarde"));
                    }
                    self.i += 1;
                    self.skip_ws();
                    let q = *self.s.get(self.i).ok_or("afgebroken attribuut")?;
                    if q != b'"' && q != b'\'' {
                        return Err(format!("attribuut {key} zonder aanhalingstekens"));
                    }
                    self.i += 1;
                    let a = self.i;
                    while self.i < self.s.len() && self.s[self.i] != q {
                        self.i += 1;
                    }
                    if self.i >= self.s.len() {
                        return Err("afgebroken attribuut".into());
                    }
                    let v = unescape(&String::from_utf8_lossy(&self.s[a..self.i]));
                    self.i += 1;
                    el.attrs.push((key, v));
                }
            }
        }
        // inhoud: tekst en kinderen tot de sluittag
        let mut text: Vec<u8> = Vec::new();
        loop {
            let a = self.i;
            while self.i < self.s.len() && self.s[self.i] != b'<' {
                self.i += 1;
            }
            text.extend_from_slice(&self.s[a..self.i]);
            if self.i >= self.s.len() {
                return Err(format!("element {} zonder einde", el.name));
            }
            if self.s[self.i..].starts_with(b"</") {
                self.i += 2;
                let n = self.name();
                self.skip_ws();
                if n != el.name || self.s.get(self.i) != Some(&b'>') {
                    return Err(format!("sluittag {n} past niet bij {}", el.name));
                }
                self.i += 1;
                break;
            }
            if self.s[self.i..].starts_with(b"<!--") {
                match find(self.s, b"-->", self.i) {
                    Some(e) => self.i = e + 3,
                    None => return Err("commentaar zonder einde".into()),
                }
                continue;
            }
            el.children.push(self.element()?);
        }
        let t = String::from_utf8_lossy(&text);
        let t = t.trim();
        el.text = if t.contains('&') {
            unescape(t)
        } else {
            t.to_string()
        };
        Ok(el)
    }
}

pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Base64 (met regeleinden ertussen, zoals INDI het stuurt) naar bytes.
pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut n = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b if b.is_ascii_whitespace() => continue,
            _ => return Err("ongeldig teken in base64".into()),
        };
        acc = (acc << 6) | v as u32;
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            n = 0;
        }
    }
    match n {
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        _ => {}
    }
    Ok(out)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let v = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(v >> 18) as usize & 63] as char);
        out.push(T[(v >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            T[(v >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            T[v as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_arrive_in_pieces_and_are_read_whole() {
        let doc = "<?xml version='1.0'?>\n<defNumberVector device=\"CCD Sim\" name='CCD_EXPOSURE' state=\"Idle\">\n  <defNumber name=\"CCD_EXPOSURE_VALUE\" min=\"0.01\" max=\"3600\">\n 1 \n</defNumber>\n</defNumberVector>\n<delProperty device=\"X &amp; Y\"/><message message=\"a &lt; b\"/>";
        let mut r = Reader::default();
        let mut got = Vec::new();
        for chunk in doc.as_bytes().chunks(7) {
            r.feed(chunk);
            while let Some(e) = r.next().unwrap() {
                got.push(e);
            }
        }
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].name, "defNumberVector");
        assert_eq!(got[0].attr("device"), Some("CCD Sim"));
        assert_eq!(got[0].attr("name"), Some("CCD_EXPOSURE"));
        assert_eq!(got[0].children.len(), 1);
        assert_eq!(got[0].children[0].text, "1");
        assert_eq!(got[0].children[0].attr("max"), Some("3600"));
        assert_eq!(got[1].attr("device"), Some("X & Y"));
        assert_eq!(got[2].attr("message"), Some("a < b"));
    }

    #[test]
    fn a_large_blob_is_scanned_only_once() {
        let payload = base64_encode(&vec![7u8; 3_000_000]);
        let doc = format!(
            "<setBLOBVector device='C' name='CCD1'><oneBLOB name='CCD1' size='3000000' format='.fits'>{payload}</oneBLOB></setBLOBVector>"
        );
        let mut r = Reader::default();
        let t = std::time::Instant::now();
        let mut got = None;
        for chunk in doc.as_bytes().chunks(4096) {
            r.feed(chunk);
            if let Some(e) = r.next().unwrap() {
                got = Some(e);
            }
        }
        let e = got.unwrap();
        assert_eq!(base64_decode(&e.children[0].text).unwrap().len(), 3_000_000);
        assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
    }

    #[test]
    fn base64_round_trips_all_lengths() {
        for n in 0..20usize {
            let b: Vec<u8> = (0..n as u8).map(|x| x.wrapping_mul(37)).collect();
            assert_eq!(base64_decode(&base64_encode(&b)).unwrap(), b);
        }
        assert_eq!(base64_decode("aGFs\nbG8=").unwrap(), b"hallo");
        assert!(base64_decode("a$b").is_err());
    }

    #[test]
    fn broken_xml_is_an_error_not_a_hang() {
        let mut r = Reader::default();
        r.feed(b"<a><b></a>");
        assert!(r.next().is_err());
    }
}
