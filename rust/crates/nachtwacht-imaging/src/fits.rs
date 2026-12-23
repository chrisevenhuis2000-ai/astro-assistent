//! FITS lezen en schrijven (alleen het primaire beeld), volgens de openbare FITS-standaard 4.0
//! (IAU FITS Working Group, 2016). Ondersteunt BITPIX 8, 16, 32, -32 en -64 met BZERO/BSCALE.

use crate::image::Image;
use std::io::{Read, Write};
use std::path::Path;

const BLOCK: usize = 2880;
const CARD: usize = 80;

#[derive(Debug, thiserror::Error)]
pub enum FitsError {
    #[error("lezen/schrijven mislukt: {0}")]
    Io(#[from] std::io::Error),
    #[error("geen geldig FITS-bestand: {0}")]
    Invalid(String),
    /// Een ander formaat dat via dezelfde ingang gelezen wordt (XISF).
    #[error("{0}")]
    Other(String),
}

/// Header als lijst van (sleutel, waarde, commentaar); waarden zonder aanhalingstekens.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Header {
    pub cards: Vec<(String, String, String)>,
}

impl Header {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.cards.iter().find(|c| c.0 == key).map(|c| c.1.as_str())
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key)
            .and_then(|v| v.trim().replace('D', "E").parse().ok())
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some(c) = self.cards.iter_mut().find(|c| c.0 == key) {
            c.1 = value;
        } else {
            self.cards.push((key.to_string(), value, String::new()));
        }
    }
}

fn parse_card(card: &str) -> Option<(String, String, String)> {
    let key = card.get(..8)?.trim().to_string();
    if key.is_empty() || card.get(8..10) != Some("= ") {
        return None;
    }
    let rest = card[10..].trim_start();
    if let Some(s) = rest.strip_prefix('\'') {
        // tekst tussen enkele aanhalingstekens; '' is een aanhalingsteken
        let mut val = String::new();
        let mut chars = s.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    val.push('\'');
                    chars.next();
                } else {
                    break;
                }
            } else {
                val.push(ch);
            }
        }
        let comment: String = chars.collect();
        let comment = comment
            .split_once('/')
            .map(|x| x.1.trim().to_string())
            .unwrap_or_default();
        Some((key, val.trim_end().to_string(), comment))
    } else {
        let (v, c) = rest.split_once('/').unwrap_or((rest, ""));
        Some((key, v.trim().to_string(), c.trim().to_string()))
    }
}

/// Een beeld lezen: FITS, of een Canon RAW (.CR2) als ruw mozaïek met een FITS-achtige header.
pub fn read(path: impl AsRef<Path>) -> Result<(Image, Header), FitsError> {
    if crate::cr2::is_cr2(path.as_ref()) {
        return crate::cr2::read(path).map_err(|e| FitsError::Invalid(e.to_string()));
    }
    if crate::xisf::is_xisf(path.as_ref()) {
        return crate::xisf::read(path).map_err(FitsError::Other);
    }
    // in blokken lezen en meteen omzetten: niet eerst het hele bestand als bytes in het
    // geheugen (dat kostte bij 20 MP 240 MB extra)
    let mut f = std::fs::File::open(path)?;
    let (header, _) = parse_header(|_| {
        let mut b = vec![0u8; BLOCK];
        f.read_exact(&mut b).ok().map(|_| b)
    })?;
    let layout = Layout::from_header(&header)?;
    let n = layout.w * layout.h * layout.c;
    let mut out = vec![0f32; n];
    let step = 64 * crate::par::CHUNK;
    let mut buf = vec![0u8; step.min(n) * layout.bpp];
    let mut done = 0;
    while done < n {
        let k = step.min(n - done);
        let b = &mut buf[..k * layout.bpp];
        f.read_exact(b).map_err(|e| match e.kind() {
            std::io::ErrorKind::UnexpectedEof => {
                FitsError::Invalid("te weinig beeldgegevens".into())
            }
            _ => FitsError::from(e),
        })?;
        layout.decode_into(b, &mut out[done..done + k]);
        done += k;
    }
    Ok((
        Image {
            width: layout.w,
            height: layout.h,
            channels: layout.c,
            data: out,
        },
        header,
    ))
}

/// Alleen de header lezen (snel, voor het sorteren van een map vol frames). Voor een CR2 een
/// FITS-achtige header uit de EXIF.
pub fn read_header(path: impl AsRef<Path>) -> Result<Header, FitsError> {
    let path = path.as_ref();
    if crate::cr2::is_cr2(path) {
        return crate::cr2::read_info(path)
            .map(|i| i.header())
            .map_err(|e| FitsError::Invalid(e.to_string()));
    }
    if crate::xisf::is_xisf(path) {
        return crate::xisf::read_header(path).map_err(FitsError::Other);
    }
    let mut f = std::fs::File::open(path)?;
    let (h, _) = parse_header(|_| {
        let mut b = vec![0u8; BLOCK];
        f.read_exact(&mut b).ok().map(|_| b)
    })?;
    Ok(h)
}

pub fn parse(bytes: &[u8]) -> Result<(Image, Header), FitsError> {
    let (header, pos) =
        parse_header(|i| bytes.get(i * BLOCK..(i + 1) * BLOCK).map(<[u8]>::to_vec))?;
    let layout = Layout::from_header(&header)?;
    let n = layout.w * layout.h * layout.c;
    let data = bytes
        .get(pos..pos + n * layout.bpp)
        .ok_or_else(|| FitsError::Invalid("te weinig beeldgegevens".into()))?;
    let out = layout.decode(data)?;
    // FITS slaat rij 1 onderaan op; wij houden de volgorde van het bestand aan (zoals Siril/NINA).
    Ok((
        Image {
            width: layout.w,
            height: layout.h,
            channels: layout.c,
            data: out,
        },
        header,
    ))
}

/// Header lezen, blok voor blok (`block(i)` geeft blok i). Geeft ook de positie van de data.
fn parse_header(
    mut block: impl FnMut(usize) -> Option<Vec<u8>>,
) -> Result<(Header, usize), FitsError> {
    let mut header = Header::default();
    let mut i = 0;
    let mut ended = false;
    while !ended {
        let b = block(i).ok_or_else(|| FitsError::Invalid("header zonder END".into()))?;
        if b.len() < BLOCK {
            return Err(FitsError::Invalid("header zonder END".into()));
        }
        for card in b.chunks(CARD) {
            let card = String::from_utf8_lossy(card);
            if card.starts_with("END") && card[3..].trim().is_empty() {
                ended = true;
                break;
            }
            if let Some(c) = parse_card(&card) {
                header.cards.push(c);
            }
        }
        i += 1;
    }
    if header.get("SIMPLE") != Some("T") {
        return Err(FitsError::Invalid("SIMPLE = T ontbreekt".into()));
    }
    Ok((header, i * BLOCK))
}

/// Vorm en codering van de beeldgegevens.
#[derive(Debug, Clone, Copy)]
struct Layout {
    w: usize,
    h: usize,
    c: usize,
    bitpix: i32,
    bpp: usize,
    bzero: f64,
    bscale: f64,
    lo: f64,
    range: f64,
}

impl Layout {
    fn from_header(header: &Header) -> Result<Self, FitsError> {
        let num = |k: &str| {
            header
                .get_f64(k)
                .ok_or_else(|| FitsError::Invalid(format!("{k} ontbreekt")))
        };
        let bitpix = num("BITPIX")? as i32;
        let naxis = num("NAXIS")? as usize;
        if !(2..=3).contains(&naxis) {
            return Err(FitsError::Invalid(format!(
                "NAXIS = {naxis} wordt niet ondersteund"
            )));
        }
        if ![8, 16, 32, -32, -64].contains(&bitpix) {
            return Err(FitsError::Invalid(format!(
                "BITPIX = {bitpix} wordt niet ondersteund"
            )));
        }
        let w = num("NAXIS1")? as usize;
        let h = num("NAXIS2")? as usize;
        let c = if naxis == 3 {
            num("NAXIS3")? as usize
        } else {
            1
        };
        let bzero = header.get_f64("BZERO").unwrap_or(0.0);
        let bscale = header.get_f64("BSCALE").unwrap_or(1.0);
        // Gehele getallen schalen naar 0..1 over hun volle bereik; drijvende komma blijft zoals hij is.
        let (lo, range) = match (bitpix, bzero) {
            (8, _) => (0.0, 255.0),
            (16, z) if (z - 32768.0).abs() < 0.5 => (0.0, 65535.0),
            (16, _) => (0.0, 32767.0),
            (32, z) if (z - 2147483648.0).abs() < 0.5 => (0.0, 4294967295.0),
            (32, _) => (0.0, 2147483647.0),
            _ => (0.0, 1.0),
        };
        Ok(Self {
            w,
            h,
            c,
            bitpix,
            bpp: (bitpix.unsigned_abs() / 8) as usize,
            bzero,
            bscale,
            lo,
            range,
        })
    }

    fn decode(&self, data: &[u8]) -> Result<Vec<f32>, FitsError> {
        let mut out = vec![0f32; data.len() / self.bpp];
        self.decode_into(data, &mut out);
        Ok(out)
    }

    /// Zet `data` (big-endian, `bpp` bytes per waarde) om naar `out` (0..1).
    fn decode_into(&self, data: &[u8], out: &mut [f32]) {
        let bpp = self.bpp;
        crate::par::chunks_mut(out, crate::par::CHUNK, |i0, part: &mut [f32]| {
            let bytes = &data[i0 * bpp..(i0 + part.len()) * bpp];
            for (o, chunk) in part.iter_mut().zip(bytes.chunks_exact(bpp)) {
                let raw = match self.bitpix {
                    8 => chunk[0] as f64,
                    16 => i16::from_be_bytes([chunk[0], chunk[1]]) as f64,
                    32 => i32::from_be_bytes(chunk.try_into().unwrap()) as f64,
                    -32 => f32::from_be_bytes(chunk.try_into().unwrap()) as f64,
                    _ => f64::from_be_bytes(chunk.try_into().unwrap()),
                };
                *o = ((self.bzero + self.bscale * raw - self.lo) / self.range) as f32;
            }
        });
    }
}

/// Een FITS-bestand rij voor rij lezen, zonder het hele beeld in het geheugen te laden.
/// Handig bij het stapelen van tientallen frames van 20 MP.
pub struct RowReader {
    file: std::fs::File,
    data_start: u64,
    layout: Layout,
    pub header: Header,
}

impl RowReader {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, FitsError> {
        use std::io::{Seek, SeekFrom};
        let mut file = std::fs::File::open(path)?;
        let (header, pos) = parse_header(|i| {
            let mut b = vec![0u8; BLOCK];
            file.seek(SeekFrom::Start((i * BLOCK) as u64)).ok()?;
            file.read_exact(&mut b).ok()?;
            Some(b)
        })?;
        let layout = Layout::from_header(&header)?;
        Ok(Self {
            file,
            data_start: pos as u64,
            layout,
            header,
        })
    }

    pub fn width(&self) -> usize {
        self.layout.w
    }
    pub fn height(&self) -> usize {
        self.layout.h
    }
    pub fn channels(&self) -> usize {
        self.layout.c
    }

    /// Rijen `y0..y0+n` van kanaal `c`, als 0..1.
    pub fn rows(&mut self, c: usize, y0: usize, n: usize) -> Result<Vec<f32>, FitsError> {
        use std::io::{Seek, SeekFrom};
        let l = self.layout;
        if c >= l.c || y0 + n > l.h {
            return Err(FitsError::Invalid("rijen buiten het beeld".into()));
        }
        let off = ((c * l.h + y0) * l.w * l.bpp) as u64;
        self.file.seek(SeekFrom::Start(self.data_start + off))?;
        let mut buf = vec![0u8; n * l.w * l.bpp];
        self.file.read_exact(&mut buf)?;
        l.decode(&buf)
    }
}

fn card(key: &str, value: &str) -> String {
    format!("{key:<8}= {value:>20}")
        .chars()
        .chain(std::iter::repeat(' '))
        .take(CARD)
        .collect()
}

/// Schrijf als 32-bit drijvende komma (0..1). Extra kaarten uit `header` gaan mee.
pub fn write(
    path: impl AsRef<Path>,
    img: &Image,
    header: Option<&Header>,
) -> Result<(), FitsError> {
    let mut cards = vec![
        card("SIMPLE", "T"),
        card("BITPIX", "-32"),
        card("NAXIS", if img.channels > 1 { "3" } else { "2" }),
        card("NAXIS1", &img.width.to_string()),
        card("NAXIS2", &img.height.to_string()),
    ];
    if img.channels > 1 {
        cards.push(card("NAXIS3", &img.channels.to_string()));
    }
    const SKIP: [&str; 9] = [
        "SIMPLE", "BITPIX", "NAXIS", "NAXIS1", "NAXIS2", "NAXIS3", "BZERO", "BSCALE", "EXTEND",
    ];
    if let Some(h) = header {
        for (k, v, _) in &h.cards {
            if SKIP.contains(&k.as_str()) || k.len() > 8 {
                continue;
            }
            // FITS-headers zijn ASCII: "×" wordt "x", andere tekens "?" (anders klopt de
            // kaartlengte van 80 bytes niet meer)
            let v: String = v
                .chars()
                .map(|c| match c {
                    '×' => 'x',
                    c if c.is_ascii() && !c.is_ascii_control() => c,
                    _ => '?',
                })
                .collect();
            let is_num = v.parse::<f64>().is_ok() || v == "T" || v == "F";
            let val = if is_num {
                v.clone()
            } else {
                format!("'{}'", v.replace('\'', "''"))
            };
            cards.push(card(k, &val));
        }
    }
    cards.push(format!("{:<80}", "END"));
    let mut head: Vec<u8> = cards.concat().into_bytes();
    head.resize(head.len().div_ceil(BLOCK) * BLOCK, b' ');
    // in blokken omzetten en wegschrijven (niet het hele beeld nog eens als bytes)
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(&head)?;
    let step = 64 * crate::par::CHUNK;
    let mut buf = vec![0u8; step.min(img.data.len()) * 4];
    for vals in img.data.chunks(step) {
        let b = &mut buf[..vals.len() * 4];
        crate::par::chunks_mut(b, crate::par::CHUNK * 4, |i0, part| {
            for (o, v) in part.as_chunks_mut::<4>().0.iter_mut().zip(&vals[i0 / 4..]) {
                o.copy_from_slice(&v.to_be_bytes());
            }
        });
        f.write_all(b)?;
    }
    let pad = (img.data.len() * 4).div_ceil(BLOCK) * BLOCK - img.data.len() * 4;
    f.write_all(&vec![0u8; pad])?;
    f.flush()?;
    Ok(())
}

/// Schrijf ruwe 16-bit camerawaarden zoals een camera (NINA) dat doet: BITPIX 16 met
/// BZERO 32768, rij voor rij in de volgorde van `data` (bij meer kanalen vlak na vlak).
/// [`read`] geeft ze terug als `waarde / 65535`. Extra kaarten uit `header` gaan mee.
pub fn write_u16(
    path: impl AsRef<Path>,
    (width, height, channels): (usize, usize, usize),
    data: &[u16],
    header: Option<&Header>,
) -> Result<(), FitsError> {
    if data.len() != width * height * channels {
        return Err(FitsError::Invalid("aantal pixels klopt niet".into()));
    }
    let mut cards = vec![
        card("SIMPLE", "T"),
        card("BITPIX", "16"),
        card("NAXIS", if channels > 1 { "3" } else { "2" }),
        card("NAXIS1", &width.to_string()),
        card("NAXIS2", &height.to_string()),
    ];
    if channels > 1 {
        cards.push(card("NAXIS3", &channels.to_string()));
    }
    cards.push(card("BZERO", "32768"));
    cards.push(card("BSCALE", "1"));
    const SKIP: [&str; 9] = [
        "SIMPLE", "BITPIX", "NAXIS", "NAXIS1", "NAXIS2", "NAXIS3", "BZERO", "BSCALE", "EXTEND",
    ];
    for (k, v, _) in header.map(|h| h.cards.as_slice()).unwrap_or_default() {
        if SKIP.contains(&k.as_str()) || k.len() > 8 {
            continue;
        }
        let is_num = v.parse::<f64>().is_ok() || v == "T" || v == "F";
        let val = if is_num {
            v.clone()
        } else {
            format!("'{}'", v.replace('\'', "''"))
        };
        cards.push(card(k, &val));
    }
    cards.push(format!("{:<80}", "END"));
    let mut head: Vec<u8> = cards.concat().into_bytes();
    head.resize(head.len().div_ceil(BLOCK) * BLOCK, b' ');
    let mut body: Vec<u8> = data
        .iter()
        .flat_map(|v| ((*v as i32 - 32768) as i16).to_be_bytes())
        .collect();
    body.resize(body.len().div_ceil(BLOCK) * BLOCK, 0);
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(&head)?;
    f.write_all(&body)?;
    f.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_u16_round_trips_camera_values() {
        let data: Vec<u16> = vec![0, 1, 2047, 32768, 65534, 65535];
        let mut h = Header::default();
        h.set("IMAGETYP", "LIGHT");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("u16.fits");
        write_u16(&p, (3, 2, 1), &data, Some(&h)).unwrap();
        let (img, hb) = read(&p).unwrap();
        assert_eq!((img.width, img.height, img.channels), (3, 2, 1));
        let back: Vec<u16> = img
            .data
            .iter()
            .map(|v| (v * 65535.0).round() as u16)
            .collect();
        assert_eq!(back, data);
        assert_eq!(hb.get("BITPIX"), Some("16"));
        assert_eq!(hb.get("IMAGETYP"), Some("LIGHT"));
        assert!(write_u16(&p, (2, 2, 1), &data, None).is_err());
    }

    #[test]
    fn roundtrip_rgb_with_keywords() {
        let img = Image::from_fn(7, 5, 3, |x, y, c| (x + 10 * y + 100 * c) as f32 / 1000.0);
        let mut h = Header::default();
        h.set("IMAGETYP", "LIGHT");
        h.set("EXPTIME", "120.0");
        h.set("OBJECT", "M42 'Orion'");
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.fits");
        write(&p, &img, Some(&h)).unwrap();
        let (back, hb) = read(&p).unwrap();
        assert_eq!(back, img);
        assert_eq!(hb.get("IMAGETYP"), Some("LIGHT"));
        assert_eq!(hb.get_f64("EXPTIME"), Some(120.0));
        assert_eq!(hb.get("OBJECT"), Some("M42 'Orion'"));
    }

    #[test]
    fn reads_unsigned_16bit() {
        // zoals een camera (NINA) het schrijft: BITPIX 16, BZERO 32768
        let mut cards = [
            card("SIMPLE", "T"),
            card("BITPIX", "16"),
            card("NAXIS", "2"),
            card("NAXIS1", "2"),
            card("NAXIS2", "1"),
            card("BZERO", "32768"),
            card("BSCALE", "1"),
        ]
        .concat();
        cards.push_str(&format!("{:<80}", "END"));
        let mut bytes = cards.into_bytes();
        bytes.resize(BLOCK, b' ');
        for v in [0u16, 65535] {
            bytes.extend(((v as i32 - 32768) as i16).to_be_bytes());
        }
        bytes.resize(2 * BLOCK, 0);
        let (img, _) = parse(&bytes).unwrap();
        assert_eq!(img.data, vec![0.0, 1.0]);
    }

    #[test]
    fn row_reader_matches_full_read() {
        let img = Image::from_fn(9, 7, 3, |x, y, c| (x * 7 + y * 3 + c * 50) as f32 / 300.0);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("r.fits");
        write(&p, &img, None).unwrap();
        let mut r = RowReader::open(&p).unwrap();
        assert_eq!((r.width(), r.height(), r.channels()), (9, 7, 3));
        let rows = r.rows(2, 3, 2).unwrap();
        assert_eq!(rows, img.plane(2)[3 * 9..5 * 9].to_vec());
        assert!(r.rows(0, 6, 2).is_err());
    }
}
