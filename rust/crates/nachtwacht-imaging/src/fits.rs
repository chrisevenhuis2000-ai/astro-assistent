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

pub fn read(path: impl AsRef<Path>) -> Result<(Image, Header), FitsError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut bytes)?;
    parse(&bytes)
}

pub fn parse(bytes: &[u8]) -> Result<(Image, Header), FitsError> {
    let mut header = Header::default();
    let mut pos = 0;
    let mut ended = false;
    while !ended {
        let block = bytes
            .get(pos..pos + BLOCK)
            .ok_or_else(|| FitsError::Invalid("header zonder END".into()))?;
        for card in block.chunks(CARD) {
            let card = String::from_utf8_lossy(card);
            if card.starts_with("END") && card[3..].trim().is_empty() {
                ended = true;
                break;
            }
            if let Some(c) = parse_card(&card) {
                header.cards.push(c);
            }
        }
        pos += BLOCK;
    }
    if header.get("SIMPLE") != Some("T") {
        return Err(FitsError::Invalid("SIMPLE = T ontbreekt".into()));
    }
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
    let w = num("NAXIS1")? as usize;
    let h = num("NAXIS2")? as usize;
    let c = if naxis == 3 {
        num("NAXIS3")? as usize
    } else {
        1
    };
    let bzero = header.get_f64("BZERO").unwrap_or(0.0);
    let bscale = header.get_f64("BSCALE").unwrap_or(1.0);
    let bpp = (bitpix.unsigned_abs() / 8) as usize;
    let n = w * h * c;
    let data = bytes
        .get(pos..pos + n * bpp)
        .ok_or_else(|| FitsError::Invalid("te weinig beeldgegevens".into()))?;

    // Gehele getallen schalen naar 0..1 over hun volle bereik; drijvende komma blijft zoals hij is.
    let (lo, range) = match (bitpix, bzero) {
        (8, _) => (0.0, 255.0),
        (16, z) if (z - 32768.0).abs() < 0.5 => (0.0, 65535.0),
        (16, _) => (0.0, 32767.0),
        (32, z) if (z - 2147483648.0).abs() < 0.5 => (0.0, 4294967295.0),
        (32, _) => (0.0, 2147483647.0),
        _ => (0.0, 1.0),
    };
    let mut out = Vec::with_capacity(n);
    for chunk in data.chunks_exact(bpp) {
        let raw = match bitpix {
            8 => chunk[0] as f64,
            16 => i16::from_be_bytes([chunk[0], chunk[1]]) as f64,
            32 => i32::from_be_bytes(chunk.try_into().unwrap()) as f64,
            -32 => f32::from_be_bytes(chunk.try_into().unwrap()) as f64,
            -64 => f64::from_be_bytes(chunk.try_into().unwrap()),
            b => {
                return Err(FitsError::Invalid(format!(
                    "BITPIX = {b} wordt niet ondersteund"
                )))
            }
        };
        out.push(((bzero + bscale * raw - lo) / range) as f32);
    }
    // FITS slaat rij 1 onderaan op; wij houden de volgorde van het bestand aan (zoals Siril/NINA).
    Ok((
        Image {
            width: w,
            height: h,
            channels: c,
            data: out,
        },
        header,
    ))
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
    let mut body: Vec<u8> = img.data.iter().flat_map(|v| v.to_be_bytes()).collect();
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
}
