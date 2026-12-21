//! Canon RAW (.CR2) lezen: het ruwe Bayer-mozaïek plus belichting, ISO en tijdstip.
//!
//! **Bronnen (openbaar):** de TIFF 6.0-specificatie (Adobe, 1992) voor de IFD-structuur;
//! ITU-T T.81 (ISO/IEC 10918-1), annex H, voor lossless JPEG (SOF3, Huffman, predictoren);
//! Laurent Clévy, *Understanding what is stored in a Canon RAW .CR2 file* (2016), voor de
//! plek van de ruwe data (IFD 3), de verticale "slices" (tag 0xC640) en de Canon-makernote
//! met SensorInfo (0x00E0, rand van het actieve sensorgebied). Geen code van dcraw, LibRaw of
//! rawloader bekeken of overgenomen.
//!
//! De waarden worden net als een 16-bit FITS van NINA gedeeld door 65535, zodat CR2-darks en
//! FITS-lights van dezelfde camera dezelfde schaal hebben. Het zwartniveau blijft erin; dat
//! halen bias en dark eruit.

use crate::fits::Header;
use crate::image::Image;
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum Cr2Error {
    #[error("lezen mislukt: {0}")]
    Io(#[from] std::io::Error),
    #[error("geen geldig CR2-bestand: {0}")]
    Invalid(String),
}

fn bad(m: impl Into<String>) -> Cr2Error {
    Cr2Error::Invalid(m.into())
}

/// Is dit (naar de extensie) een Canon RAW?
pub fn is_cr2(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cr2"))
}

// ---------------------------------------------------------------- TIFF

struct Tiff<'a> {
    b: &'a [u8],
    le: bool,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    tag: u16,
    typ: u16,
    count: u32,
    /// waarde (als die in 4 bytes past) of offset
    value: u32,
    /// positie van het waardeveld in het bestand
    at: usize,
}

impl<'a> Tiff<'a> {
    fn u16(&self, i: usize) -> Result<u16, Cr2Error> {
        let s = self
            .b
            .get(i..i + 2)
            .ok_or_else(|| bad("buiten het bestand"))?;
        Ok(if self.le {
            u16::from_le_bytes([s[0], s[1]])
        } else {
            u16::from_be_bytes([s[0], s[1]])
        })
    }

    fn u32(&self, i: usize) -> Result<u32, Cr2Error> {
        let s = self
            .b
            .get(i..i + 4)
            .ok_or_else(|| bad("buiten het bestand"))?;
        let a = [s[0], s[1], s[2], s[3]];
        Ok(if self.le {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        })
    }

    fn ifd(&self, at: usize) -> Result<(Vec<Entry>, u32), Cr2Error> {
        let n = self.u16(at)? as usize;
        if n > 1000 {
            return Err(bad("onwaarschijnlijk grote IFD"));
        }
        let mut v = Vec::with_capacity(n);
        for k in 0..n {
            let e = at + 2 + 12 * k;
            v.push(Entry {
                tag: self.u16(e)?,
                typ: self.u16(e + 2)?,
                count: self.u32(e + 4)?,
                value: self.u32(e + 8)?,
                at: e + 8,
            });
        }
        let next = self.u32(at + 2 + 12 * n).unwrap_or(0);
        Ok((v, next))
    }

    fn type_size(typ: u16) -> usize {
        match typ {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 => 8,
            _ => 1,
        }
    }

    /// Positie van de waarde(n) van een tag.
    fn data_at(&self, e: &Entry) -> usize {
        if Self::type_size(e.typ) * e.count as usize <= 4 {
            e.at
        } else {
            e.value as usize
        }
    }

    fn uint(&self, e: &Entry, k: usize) -> Result<u32, Cr2Error> {
        let p = self.data_at(e);
        match e.typ {
            3 | 8 => self.u16(p + 2 * k).map(u32::from),
            4 | 9 => self.u32(p + 4 * k),
            1 | 7 => self
                .b
                .get(p + k)
                .map(|x| *x as u32)
                .ok_or_else(|| bad("buiten het bestand")),
            _ => Err(bad(format!(
                "tag {:#06x}: onverwacht type {}",
                e.tag, e.typ
            ))),
        }
    }

    fn rational(&self, e: &Entry) -> Option<f64> {
        let p = e.value as usize;
        let (n, d) = (self.u32(p).ok()?, self.u32(p + 4).ok()?);
        (d != 0).then(|| n as f64 / d as f64)
    }

    fn ascii(&self, e: &Entry) -> String {
        let p = self.data_at(e);
        let s = self.b.get(p..p + e.count as usize).unwrap_or(&[]);
        String::from_utf8_lossy(s)
            .trim_end_matches('\0')
            .trim()
            .to_string()
    }
}

fn find(v: &[Entry], tag: u16) -> Option<&Entry> {
    v.iter().find(|e| e.tag == tag)
}

/// Gegevens uit de header, zonder het beeld te decoderen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cr2Info {
    pub model: String,
    pub exposure_s: Option<f64>,
    pub iso: Option<u32>,
    /// "JJJJ:MM:DD UU:MM:SS"
    pub date: Option<String>,
    /// Actief sensorgebied (links, boven, rechts, onder; inclusief), uit SensorInfo.
    pub active: Option<[u32; 4]>,
    raw_offset: usize,
    raw_len: usize,
    slices: Option<[u32; 3]>,
}

impl Cr2Info {
    /// FITS-header zoals NINA hem schrijft, voor de rest van de keten.
    pub fn header(&self) -> Header {
        let mut h = Header::default();
        h.set("SIMPLE", "T");
        if let Some(e) = self.exposure_s {
            h.set("EXPTIME", format!("{e}"));
        }
        if let Some(i) = self.iso {
            h.set("GAIN", format!("{i}"));
            h.set("ISOSPEED", format!("{i}"));
        }
        if let Some(d) = &self.date {
            // "2026:12:17 22:13:05" -> "2026-12-17T22:13:05"
            let iso = d.replacen(':', "-", 2).replacen(' ', "T", 1);
            h.set("DATE-OBS", iso);
        }
        if !self.model.is_empty() {
            h.set("INSTRUME", self.model.clone());
        }
        h.set("BAYERPAT", "RGGB");
        h.set("ROWORDER", "TOP-DOWN");
        h
    }
}

/// Alleen de header lezen.
pub fn info(bytes: &[u8]) -> Result<Cr2Info, Cr2Error> {
    let le = match bytes.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(bad("geen TIFF-kop")),
    };
    let t = Tiff { b: bytes, le };
    if t.u16(2)? != 42 || bytes.get(8..10) != Some(b"CR") {
        return Err(bad("geen CR2-kenmerk"));
    }
    let raw_ifd = t.u32(12)? as usize;
    let (ifd0, _) = t.ifd(t.u32(4)? as usize)?;
    let mut out = Cr2Info::default();
    if let Some(e) = find(&ifd0, 0x0110) {
        out.model = t.ascii(e);
    }
    if let Some(e) = find(&ifd0, 0x8769) {
        let (exif, _) = t.ifd(e.value as usize)?;
        out.exposure_s = find(&exif, 0x829A).and_then(|e| t.rational(e));
        out.iso = find(&exif, 0x8827).and_then(|e| t.uint(e, 0).ok());
        out.date = find(&exif, 0x9003).map(|e| t.ascii(e));
        if let Some(mn) = find(&exif, 0x927C) {
            if let Ok((mk, _)) = t.ifd(mn.value as usize) {
                if let Some(si) = find(&mk, 0x00E0) {
                    // [0] = grootte, [1] breedte, [2] hoogte, [5..=8] rand L, B, R, O
                    let g = |k| t.uint(si, k).ok();
                    if let (Some(l), Some(tp), Some(r), Some(b)) = (g(5), g(6), g(7), g(8)) {
                        if r > l && b > tp {
                            out.active = Some([l, tp, r, b]);
                        }
                    }
                }
            }
        }
    }
    let (raw, _) = t.ifd(raw_ifd)?;
    out.raw_offset = find(&raw, 0x0111)
        .ok_or_else(|| bad("geen ruwe data (StripOffsets)"))?
        .value as usize;
    out.raw_len = find(&raw, 0x0117).map(|e| e.value as usize).unwrap_or(0);
    if let Some(e) = find(&raw, 0xC640) {
        out.slices = Some([t.uint(e, 0)?, t.uint(e, 1)?, t.uint(e, 2)?]);
    }
    Ok(out)
}

// ---------------------------------------------------------------- lossless JPEG (T.81 annex H)

#[derive(Clone)]
struct Huffman {
    /// (lengte, code) -> categorie; opgezocht per lengte
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    vals: Vec<u8>,
}

impl Huffman {
    fn new(bits: &[u8; 16], vals: Vec<u8>) -> Self {
        // T.81 annex C: codes per lengte, oplopend
        let mut maxcode = [-1i32; 18];
        let mut mincode = [0i32; 17];
        let mut valptr = [0i32; 17];
        let mut code = 0i32;
        let mut k = 0i32;
        for l in 1..=16 {
            let n = bits[l - 1] as i32;
            if n > 0 {
                valptr[l] = k;
                mincode[l] = code;
                code += n;
                k += n;
                maxcode[l] = code - 1;
            }
            code <<= 1;
        }
        maxcode[17] = i32::MAX;
        Self {
            maxcode,
            valptr,
            mincode,
            vals,
        }
    }
}

struct Bits<'a> {
    b: &'a [u8],
    pos: usize,
    acc: u64,
    n: u32,
}

impl<'a> Bits<'a> {
    fn fill(&mut self) {
        while self.n <= 56 {
            let mut byte = 0u8;
            if self.pos < self.b.len() {
                byte = self.b[self.pos];
                if byte == 0xFF {
                    match self.b.get(self.pos + 1) {
                        Some(0x00) => self.pos += 2,
                        // marker: geen data meer, vul met nullen
                        _ => {
                            byte = 0;
                        }
                    }
                } else {
                    self.pos += 1;
                }
            }
            self.acc |= (byte as u64) << (56 - self.n);
            self.n += 8;
        }
    }

    fn bit(&mut self) -> i32 {
        if self.n == 0 {
            self.fill();
        }
        let v = (self.acc >> 63) as i32;
        self.acc <<= 1;
        self.n -= 1;
        v
    }

    fn get(&mut self, k: u32) -> i32 {
        if k == 0 {
            return 0;
        }
        if self.n < k {
            self.fill();
        }
        let v = (self.acc >> (64 - k)) as i32;
        self.acc <<= k;
        self.n -= k;
        v
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, Cr2Error> {
        let mut code = self.bit();
        let mut l = 1;
        while code > h.maxcode[l] {
            l += 1;
            if l > 16 {
                return Err(bad("ongeldige Huffman-code"));
            }
            code = (code << 1) | self.bit();
        }
        let i = (h.valptr[l] + code - h.mincode[l]) as usize;
        h.vals
            .get(i)
            .copied()
            .ok_or_else(|| bad("Huffman-tabel te kort"))
    }

    /// Verschilwaarde met `t` bits (T.81 F.2.2.1, EXTEND).
    fn diff(&mut self, h: &Huffman) -> Result<i32, Cr2Error> {
        let t = self.decode(h)? as u32;
        if t == 16 {
            return Ok(-32768);
        }
        let v = self.get(t);
        Ok(if t > 0 && v < (1 << (t - 1)) {
            v - (1 << t) + 1
        } else {
            v
        })
    }
}

/// Lossless JPEG decoderen. Geeft (breedte, hoogte, componenten, monsters per rij geïnterleaved).
pub fn decode_ljpeg(b: &[u8]) -> Result<(usize, usize, usize, Vec<u16>), Cr2Error> {
    if b.get(..2) != Some(&[0xFF, 0xD8]) {
        return Err(bad("lossless JPEG zonder SOI"));
    }
    let mut pos = 2;
    let mut tables: [Option<Huffman>; 4] = [None, None, None, None];
    let (mut w, mut h, mut c, mut prec) = (0usize, 0usize, 0usize, 0u32);
    let mut comp_ids: Vec<u8> = vec![];
    loop {
        while b.get(pos) == Some(&0xFF) && b.get(pos + 1) == Some(&0xFF) {
            pos += 1;
        }
        let (Some(&0xFF), Some(&m)) = (b.get(pos), b.get(pos + 1)) else {
            return Err(bad("marker verwacht"));
        };
        let len = u16::from_be_bytes([
            *b.get(pos + 2).ok_or_else(|| bad("kort"))?,
            *b.get(pos + 3).ok_or_else(|| bad("kort"))?,
        ]) as usize;
        let seg = b
            .get(pos + 4..pos + 2 + len)
            .ok_or_else(|| bad("segment buiten het bestand"))?;
        match m {
            0xC4 => {
                let mut i = 0;
                while i < seg.len() {
                    let id = (seg[i] & 0x0F) as usize;
                    let mut bits = [0u8; 16];
                    bits.copy_from_slice(seg.get(i + 1..i + 17).ok_or_else(|| bad("DHT"))?);
                    let n: usize = bits.iter().map(|x| *x as usize).sum();
                    let vals = seg
                        .get(i + 17..i + 17 + n)
                        .ok_or_else(|| bad("DHT"))?
                        .to_vec();
                    if id < 4 {
                        tables[id] = Some(Huffman::new(&bits, vals));
                    }
                    i += 17 + n;
                }
            }
            0xC3 => {
                prec = *seg.first().ok_or_else(|| bad("SOF3"))? as u32;
                h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                c = seg[5] as usize;
                comp_ids = (0..c).map(|k| seg[6 + 3 * k]).collect();
            }
            0xC0..=0xC2 | 0xC5..=0xCF if m != 0xC8 && m != 0xCC => {
                return Err(bad("geen lossless JPEG (SOF3)"));
            }
            0xDA => {
                let ns = seg[0] as usize;
                let mut tab = vec![];
                for k in 0..ns {
                    let id = seg[1 + 2 * k];
                    let t = (seg[2 + 2 * k] >> 4) as usize;
                    let idx = comp_ids.iter().position(|x| *x == id).unwrap_or(k);
                    tab.push((idx, t));
                }
                let pred = seg[1 + 2 * ns] as u32;
                let pt = (seg[3 + 2 * ns] & 0x0F) as u32;
                if w == 0 || h == 0 || c == 0 || ns != c {
                    return Err(bad("SOF3/SOS ontbreekt of klopt niet"));
                }
                let hufs: Vec<Huffman> = tab
                    .iter()
                    .map(|(_, t)| {
                        tables[*t]
                            .clone()
                            .ok_or_else(|| bad("Huffman-tabel ontbreekt"))
                    })
                    .collect::<Result<_, _>>()?;
                let data = &b[pos + 2 + len..];
                let out = scan(data, w, h, c, &hufs, pred, prec, pt)?;
                return Ok((w, h, c, out));
            }
            0xD9 => return Err(bad("einde zonder beeld")),
            _ => {}
        }
        pos += 2 + len;
    }
}

#[allow(clippy::too_many_arguments)]
fn scan(
    data: &[u8],
    w: usize,
    h: usize,
    c: usize,
    hufs: &[Huffman],
    pred: u32,
    prec: u32,
    pt: u32,
) -> Result<Vec<u16>, Cr2Error> {
    let row = w * c;
    let mut out = vec![0u16; row * h];
    let mut bits = Bits {
        b: data,
        pos: 0,
        acc: 0,
        n: 0,
    };
    let start = 1i32 << (prec - pt - 1);
    let mask = (1i32 << prec) - 1;
    for y in 0..h {
        for x in 0..w {
            for (k, huf) in hufs.iter().enumerate().take(c) {
                let i = y * row + x * c + k;
                let d = bits.diff(huf)?;
                let p = if y == 0 && x == 0 {
                    start
                } else if y == 0 {
                    out[i - c] as i32
                } else if x == 0 {
                    out[i - row] as i32
                } else {
                    let (ra, rb, rc) = (
                        out[i - c] as i32,
                        out[i - row] as i32,
                        out[i - row - c] as i32,
                    );
                    match pred {
                        1 => ra,
                        2 => rb,
                        3 => rc,
                        4 => ra + rb - rc,
                        5 => ra + ((rb - rc) >> 1),
                        6 => rb + ((ra - rc) >> 1),
                        7 => (ra + rb) >> 1,
                        _ => ra,
                    }
                };
                out[i] = ((p + d) & mask) as u16;
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- CR2

/// Monsters uit de JPEG-stroom op hun plek in het ruwe beeld zetten (verticale slices).
fn unslice(
    samples: &[u16],
    slices: Option<[u32; 3]>,
) -> Result<(usize, usize, Vec<u16>), Cr2Error> {
    let total = samples.len();
    let widths: Vec<usize> = match slices {
        Some([n, sw, lw]) if sw > 0 && lw > 0 => {
            let mut v = vec![sw as usize; n as usize];
            v.push(lw as usize);
            v
        }
        _ => return Err(bad("geen slice-informatie")),
    };
    let raw_w: usize = widths.iter().sum();
    if raw_w == 0 || !total.is_multiple_of(raw_w) {
        return Err(bad("slices passen niet bij de beeldgrootte"));
    }
    let raw_h = total / raw_w;
    let mut out = vec![0u16; total];
    let mut k = 0;
    let mut x0 = 0;
    for sw in widths {
        for y in 0..raw_h {
            out[y * raw_w + x0..y * raw_w + x0 + sw].copy_from_slice(&samples[k..k + sw]);
            k += sw;
        }
        x0 += sw;
    }
    Ok((raw_w, raw_h, out))
}

/// Het ruwe mozaïek (actief gebied) als beeld van één kanaal, plus een FITS-achtige header.
pub fn decode(bytes: &[u8]) -> Result<(Image, Header), Cr2Error> {
    let inf = info(bytes)?;
    let end = if inf.raw_len > 0 {
        (inf.raw_offset + inf.raw_len).min(bytes.len())
    } else {
        bytes.len()
    };
    let jpeg = bytes
        .get(inf.raw_offset..end)
        .ok_or_else(|| bad("ruwe data buiten het bestand"))?;
    let (jw, jh, jc, samples) = decode_ljpeg(jpeg)?;
    let (rw, rh, raw) = match inf.slices {
        Some(s) if s[1] > 0 => unslice(&samples, Some(s))?,
        _ => (jw * jc, jh, samples),
    };
    let [l, t, r, b] = match inf.active {
        Some([l, t, r, b]) if (r as usize) < rw && (b as usize) < rh => {
            [l as usize, t as usize, r as usize, b as usize]
        }
        _ => [0, 0, rw - 1, rh - 1],
    };
    let (w, h) = (r - l + 1, b - t + 1);
    let mut img = Image::new(w, h, 1);
    for y in 0..h {
        let src = &raw[(y + t) * rw + l..(y + t) * rw + l + w];
        for (d, s) in img.data[y * w..(y + 1) * w].iter_mut().zip(src) {
            *d = *s as f32 / 65535.0;
        }
    }
    let mut hdr = inf.header();
    // het patroon begint bij het actieve gebied; een oneven rand verschuift het
    if l % 2 == 1 || t % 2 == 1 {
        let shifted = crate::debayer::Bayer::parse("RGGB")
            .map(|bp| bp.shifted(l % 2, t % 2).name())
            .unwrap_or_else(|| "RGGB".into());
        hdr.set("BAYERPAT", shifted);
    }
    hdr.set("NAXIS1", format!("{w}"));
    hdr.set("NAXIS2", format!("{h}"));
    Ok((img, hdr))
}

/// CR2 van schijf lezen.
pub fn read(path: impl AsRef<Path>) -> Result<(Image, Header), Cr2Error> {
    decode(&std::fs::read(path)?)
}

/// Alleen de header van een CR2 op schijf (leest de eerste 256 kB).
pub fn read_info(path: impl AsRef<Path>) -> Result<Cr2Info, Cr2Error> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 256 * 1024];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    info(&buf)
}

/// Synthetische CR2-bestanden (voor tests en `nightgazer-cli snelheid`).
#[doc(hidden)]
pub mod synth {
    /// Minimale lossless-JPEG-encoder (predictor 1) voor tests en de snelheidsmeting: één Huffman-tabel met
    /// categorie 0..16, codes van vaste lengte 5 bits.
    pub fn encode_ljpeg(w: usize, h: usize, c: usize, prec: u8, s: &[u16]) -> Vec<u8> {
        let mut o = vec![0xFF, 0xD8];
        // DHT: tabel 0, 17 codes van 5 bits
        let mut bits = [0u8; 16];
        bits[4] = 17;
        let mut seg = vec![0x00];
        seg.extend_from_slice(&bits);
        seg.extend(0u8..=16);
        o.extend([0xFF, 0xC4]);
        o.extend(((seg.len() + 2) as u16).to_be_bytes());
        o.extend(seg);
        // SOF3
        let mut seg = vec![prec];
        seg.extend((h as u16).to_be_bytes());
        seg.extend((w as u16).to_be_bytes());
        seg.push(c as u8);
        for k in 0..c {
            seg.extend([k as u8 + 1, 0x11, 0]);
        }
        o.extend([0xFF, 0xC3]);
        o.extend(((seg.len() + 2) as u16).to_be_bytes());
        o.extend(seg);
        // SOS
        let mut seg = vec![c as u8];
        for k in 0..c {
            seg.extend([k as u8 + 1, 0x00]);
        }
        seg.extend([1, 0, 0]);
        o.extend([0xFF, 0xDA]);
        o.extend(((seg.len() + 2) as u16).to_be_bytes());
        o.extend(seg);
        // data
        let row = w * c;
        let mut acc: u64 = 0;
        let mut n = 0u32;
        let mut data = vec![];
        let put = |v: u32, k: u32, acc: &mut u64, n: &mut u32, data: &mut Vec<u8>| {
            for i in (0..k).rev() {
                *acc = (*acc << 1) | ((v >> i) & 1) as u64;
                *n += 1;
                if *n == 8 {
                    let byte = *acc as u8;
                    data.push(byte);
                    if byte == 0xFF {
                        data.push(0);
                    }
                    *acc = 0;
                    *n = 0;
                }
            }
        };
        let start = 1i32 << (prec - 1);
        for y in 0..h {
            for x in 0..w {
                for k in 0..c {
                    let i = y * row + x * c + k;
                    let p = if y == 0 && x == 0 {
                        start
                    } else if x == 0 {
                        s[i - row] as i32
                    } else {
                        s[i - c] as i32
                    };
                    let mut d = s[i] as i32 - p;
                    let m = 1 << prec;
                    if d >= m / 2 {
                        d -= m;
                    }
                    if d < -m / 2 {
                        d += m;
                    }
                    let t = if d == 0 {
                        0
                    } else {
                        32 - d.unsigned_abs().leading_zeros()
                    };
                    put(t, 5, &mut acc, &mut n, &mut data);
                    if t > 0 && t < 16 {
                        let v = if d < 0 { d + (1 << t) - 1 } else { d } as u32;
                        put(v, t, &mut acc, &mut n, &mut data);
                    }
                }
            }
        }
        if n > 0 {
            let byte = ((acc << (8 - n)) as u8) | ((1u8 << (8 - n)) - 1);
            data.push(byte);
            if byte == 0xFF {
                data.push(0);
            }
        }
        o.extend(data);
        o.extend([0xFF, 0xD9]);
        o
    }

    /// Een klein maar compleet CR2-bestand, met EXIF, makernote en slices.
    pub fn make_cr2_from(
        raw_w: usize,
        raw_h: usize,
        active: [u16; 4],
        raw: Vec<u16>,
    ) -> (Vec<u8>, Vec<u16>) {
        // twee slices: eerste (raw_w - 4) breed, laatste 4
        let (sw, lw) = (raw_w - 4, 4usize);
        let mut stream = vec![];
        for (x0, w) in [(0usize, sw), (sw, lw)] {
            for y in 0..raw_h {
                stream.extend_from_slice(&raw[y * raw_w + x0..y * raw_w + x0 + w]);
            }
        }
        // JPEG met 2 componenten: breedte = raw_w / 2
        let jpeg = encode_ljpeg(raw_w / 2, raw_h, 2, 14, &stream);
        let mut b: Vec<u8> = vec![];
        let le16 = |v: u16| v.to_le_bytes();
        let le32 = |v: u32| v.to_le_bytes();
        // kop: II 42, IFD0 op 16, "CR" 2 0, raw-IFD later invullen
        b.extend(b"II");
        b.extend(le16(42));
        b.extend(le32(16));
        b.extend(b"CR");
        b.extend([2, 0]);
        b.extend(le32(0)); // 12: raw-IFD
        let ifd = |entries: &[(u16, u16, u32, u32)], next: u32| {
            let mut v = vec![];
            v.extend(le16(entries.len() as u16));
            for (t, ty, n, val) in entries {
                v.extend(le16(*t));
                v.extend(le16(*ty));
                v.extend(le32(*n));
                v.extend(le32(*val));
            }
            v.extend(le32(next));
            v
        };
        // posities vooraf uitrekenen
        let ifd0_at = 16u32;
        let ifd0_len = 2 + 12 * 2 + 4;
        let model_at = ifd0_at + ifd0_len;
        let model = b"Canon EOS 6D\0\0\0\0";
        let exif_at = model_at + model.len() as u32;
        let exif_len = 2 + 12 * 4 + 4;
        let rat_at = exif_at + exif_len;
        let date_at = rat_at + 8;
        let date = b"2026:12:17 22:13:05\0";
        let mk_at = date_at + date.len() as u32;
        let mk_len = 2 + 12 + 4;
        let si_at = mk_at + mk_len;
        let si: Vec<u16> = vec![
            34,
            raw_w as u16,
            raw_h as u16,
            0,
            0,
            active[0],
            active[1],
            active[2],
            active[3],
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        let raw_ifd_at = si_at + 2 * si.len() as u32;
        let raw_ifd_len = 2 + 12 * 3 + 4;
        let jpeg_at = raw_ifd_at + raw_ifd_len;
        b.extend(ifd(
            &[
                (0x0110, 2, model.len() as u32, model_at),
                (0x8769, 4, 1, exif_at),
            ],
            0,
        ));
        b.extend(model);
        b.extend(ifd(
            &[
                (0x829A, 5, 1, rat_at),
                (0x8827, 3, 1, 1600),
                (0x9003, 2, date.len() as u32, date_at),
                (0x927C, 7, mk_len, mk_at),
            ],
            0,
        ));
        b.extend(le32(180));
        b.extend(le32(1));
        b.extend(date);
        b.extend(ifd(&[(0x00E0, 3, si.len() as u32, si_at)], 0));
        for v in &si {
            b.extend(le16(*v));
        }
        // slices: SHORT[3] past niet in 4 bytes -> achter de JPEG
        let slices_at = jpeg_at + jpeg.len() as u32;
        b.extend(ifd(
            &[
                (0x0111, 4, 1, jpeg_at),
                (0x0117, 4, 1, jpeg.len() as u32),
                (0xC640, 3, 3, slices_at),
            ],
            0,
        ));
        b.extend(&jpeg);
        b.extend(le16(1));
        b.extend(le16(sw as u16));
        b.extend(le16(lw as u16));
        b[12..16].copy_from_slice(&le32(raw_ifd_at));
        (b, raw)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::synth::encode_ljpeg;
    use super::*;

    fn make_cr2(raw_w: usize, raw_h: usize, active: [u16; 4]) -> (Vec<u8>, Vec<u16>) {
        super::synth::make_cr2_from(raw_w, raw_h, active, sample(raw_w, raw_h))
    }

    fn sample(w: usize, h: usize) -> Vec<u16> {
        (0..w * h)
            .map(|i| ((i * 2654435761usize) >> 7) as u16 & 0x3FFF)
            .collect()
    }

    #[test]
    fn ljpeg_roundtrip() {
        for c in [1usize, 2, 4] {
            let (w, h) = (13, 7);
            let s = sample(w * c, h);
            let enc = encode_ljpeg(w, h, c, 14, &s);
            let (dw, dh, dc, out) = decode_ljpeg(&enc).unwrap();
            assert_eq!((dw, dh, dc), (w, h, c));
            assert_eq!(out, s, "c = {c}");
        }
    }

    #[test]
    fn slices_back_in_place() {
        // ruw beeld 10 breed, 3 hoog; slices 2× 4 breed + 1× 2 breed
        let raw: Vec<u16> = (0..30).collect();
        let mut stream = vec![];
        for (x0, sw) in [(0usize, 4usize), (4, 4), (8, 2)] {
            for y in 0..3 {
                stream.extend_from_slice(&raw[y * 10 + x0..y * 10 + x0 + sw]);
            }
        }
        let (w, h, out) = unslice(&stream, Some([2, 4, 2])).unwrap();
        assert_eq!((w, h), (10, 3));
        assert_eq!(out, raw);
    }

    #[test]
    fn whole_cr2() {
        let (rw, rh) = (24usize, 10usize);
        let (bytes, raw) = make_cr2(rw, rh, [4, 2, 21, 9]);
        let inf = info(&bytes).unwrap();
        assert_eq!(inf.model, "Canon EOS 6D");
        assert_eq!(inf.exposure_s, Some(180.0));
        assert_eq!(inf.iso, Some(1600));
        assert_eq!(inf.active, Some([4, 2, 21, 9]));
        let (img, hdr) = decode(&bytes).unwrap();
        assert_eq!((img.width, img.height, img.channels), (18, 8, 1));
        assert_eq!(img.data[0], raw[2 * rw + 4] as f32 / 65535.0);
        assert_eq!(img.data[18 * 8 - 1], raw[9 * rw + 21] as f32 / 65535.0);
        assert_eq!(hdr.get("EXPTIME"), Some("180"));
        assert_eq!(hdr.get("ISOSPEED"), Some("1600"));
        assert_eq!(hdr.get("DATE-OBS"), Some("2026-12-17T22:13:05"));
        assert_eq!(hdr.get("BAYERPAT"), Some("RGGB"));
        // oneven rand: patroon schuift mee
        let (bytes, _) = make_cr2(rw, rh, [5, 2, 20, 9]);
        let (_, hdr) = decode(&bytes).unwrap();
        assert_eq!(hdr.get("BAYERPAT"), Some("GRBG"));
    }
}
