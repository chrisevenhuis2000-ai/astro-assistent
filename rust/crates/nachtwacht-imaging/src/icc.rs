//! Een sRGB-kleurprofiel (ICC) om in PNG en JPG te zetten, zodat browsers, fotoprogramma's
//! en drukkers weten in welke kleurruimte het beeld staat. Zonder profiel raden ze, en op
//! een scherm met een groot kleurbereik wordt een beeld dan te verzadigd.
//!
//! Het profiel wordt hier zelf opgebouwd (ICC-versie 2.1, een matrixprofiel met één
//! toonkromme) uit de gepubliceerde getallen van sRGB: de primaire kleuren omgerekend naar
//! D50 (Bradford) en de kromme van IEC 61966-2-1. Zo zit er geen bestand van iemand anders
//! in het programma.

use std::io::BufWriter;
use std::path::Path;

use image::ImageEncoder;

use crate::image::Image;

fn s15(v: f64) -> [u8; 4] {
    ((v * 65536.0).round() as i32).to_be_bytes()
}

fn xyz(v: [f64; 3]) -> Vec<u8> {
    let mut t = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        t.extend_from_slice(&s15(c));
    }
    t
}

/// De sRGB-kromme: van de waarde in het bestand (0..1) naar lineair licht.
pub fn srgb_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Het profiel als bytes.
pub fn srgb_profile() -> Vec<u8> {
    let name = b"sRGB IEC61966-2.1 (Nightgazer)";
    let mut desc = b"desc\0\0\0\0".to_vec();
    desc.extend_from_slice(&(name.len() as u32 + 1).to_be_bytes());
    desc.extend_from_slice(name);
    desc.push(0);
    // geen Unicode- en geen ScriptCode-naam: taalcode, lengte, code, lengte, 67 lege bytes
    desc.extend_from_slice(&[0u8; 4 + 4 + 2 + 1 + 67]);
    let mut cprt = b"text\0\0\0\0".to_vec();
    cprt.extend_from_slice(b"No copyright, use freely\0");
    let mut curve = b"curv\0\0\0\0".to_vec();
    const N: usize = 1024;
    curve.extend_from_slice(&(N as u32).to_be_bytes());
    for i in 0..N {
        let v = srgb_to_linear(i as f64 / (N - 1) as f64);
        curve.extend_from_slice(&((v * 65535.0).round() as u16).to_be_bytes());
    }
    // sRGB-primairen en wit, chromatisch aangepast naar D50
    let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", desc),
        (b"cprt", cprt),
        (b"wtpt", xyz([0.9642, 1.0, 0.8249])),
        (b"rXYZ", xyz([0.436_074_7, 0.222_504_5, 0.013_932_2])),
        (b"gXYZ", xyz([0.385_064_9, 0.716_878_6, 0.097_104_5])),
        (b"bXYZ", xyz([0.143_080_4, 0.060_616_9, 0.714_173_3])),
        (b"rTRC", curve),
    ];
    // de drie krommen zijn dezelfde: g en b wijzen naar het blok van r
    let count = tags.len() + 2;
    let mut offset = 128 + 4 + 12 * count;
    let mut table = (count as u32).to_be_bytes().to_vec();
    let mut data = vec![];
    let mut curve_at = (0u32, 0u32);
    for (sig, body) in &tags {
        table.extend_from_slice(*sig);
        table.extend_from_slice(&(offset as u32).to_be_bytes());
        table.extend_from_slice(&(body.len() as u32).to_be_bytes());
        if *sig == b"rTRC" {
            curve_at = (offset as u32, body.len() as u32);
        }
        data.extend_from_slice(body);
        while data.len() % 4 != 0 {
            data.push(0);
        }
        offset = 128 + 4 + 12 * count + data.len();
    }
    for sig in [b"gTRC", b"bTRC"] {
        table.extend_from_slice(sig);
        table.extend_from_slice(&curve_at.0.to_be_bytes());
        table.extend_from_slice(&curve_at.1.to_be_bytes());
    }
    let size = 128 + table.len() + data.len();
    let mut h = vec![0u8; 128];
    h[0..4].copy_from_slice(&(size as u32).to_be_bytes());
    h[8..12].copy_from_slice(&[2, 0x10, 0, 0]);
    h[12..16].copy_from_slice(b"mntr");
    h[16..20].copy_from_slice(b"RGB ");
    h[20..24].copy_from_slice(b"XYZ ");
    // datum: 1 januari 2026, zodat het profiel elke keer hetzelfde is
    h[24..26].copy_from_slice(&2026u16.to_be_bytes());
    h[26..28].copy_from_slice(&1u16.to_be_bytes());
    h[28..30].copy_from_slice(&1u16.to_be_bytes());
    h[36..40].copy_from_slice(b"acsp");
    // lichtbron van de verbindingsruimte: D50
    h[68..72].copy_from_slice(&s15(0.9642));
    h[72..76].copy_from_slice(&s15(1.0));
    h[76..80].copy_from_slice(&s15(0.8249));
    h.extend_from_slice(&table);
    h.extend_from_slice(&data);
    h
}

fn rgb16(img: &Image) -> Result<image::ImageBuffer<image::Rgb<u16>, Vec<u16>>, String> {
    let n = img.plane_len();
    let mut buf: Vec<u16> = Vec::with_capacity(n * 3);
    for i in 0..n {
        for c in 0..3 {
            let ch = c.min(img.channels - 1);
            buf.push((img.plane(ch)[i].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
        }
    }
    image::ImageBuffer::from_raw(img.width as u32, img.height as u32, buf)
        .ok_or_else(|| "kan het beeld niet maken".to_string())
}

/// 16-bits PNG met het sRGB-profiel erin. Het beeld hoort al gestretcht te zijn.
pub fn save_png16(path: impl AsRef<Path>, img: &Image) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = image::codecs::png::PngEncoder::new(BufWriter::new(file));
    // een schrijver zonder profielen slaat het over; het beeld is er dan nog steeds
    let _ = enc.set_icc_profile(srgb_profile());
    image::DynamicImage::ImageRgb16(rgb16(img)?)
        .write_with_encoder(enc)
        .map_err(|e| e.to_string())
}

/// JPG (8 bits) met het sRGB-profiel erin.
pub fn save_jpg(path: impl AsRef<Path>, img: &Image, quality: u8) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(BufWriter::new(file), quality);
    let _ = enc.set_icc_profile(srgb_profile());
    let rgb8 = image::DynamicImage::ImageRgb16(rgb16(img)?).to_rgb8();
    enc.encode_image(&rgb8).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn be32(b: &[u8], at: usize) -> usize {
        u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
    }

    #[test]
    fn profile_is_well_formed() {
        let p = srgb_profile();
        assert_eq!(be32(&p, 0), p.len());
        assert_eq!(p.len() % 4, 0);
        assert_eq!(&p[36..40], b"acsp");
        let n = be32(&p, 128);
        assert_eq!(n, 9);
        let mut seen = vec![];
        for i in 0..n {
            let e = 132 + 12 * i;
            let (off, len) = (be32(&p, e + 4), be32(&p, e + 8));
            assert!(off % 4 == 0 && off >= 132 + 12 * n && off + len <= p.len());
            seen.push(p[e..e + 4].to_vec());
            if &p[e..e + 4] == b"rXYZ" {
                assert_eq!(&p[off..off + 4], b"XYZ ");
                let x = i32::from_be_bytes([p[off + 8], p[off + 9], p[off + 10], p[off + 11]]);
                assert!((x as f64 / 65536.0 - 0.4361).abs() < 1e-3);
            }
            if &p[e..e + 4] == b"bTRC" {
                assert_eq!(&p[off..off + 4], b"curv");
                assert_eq!(be32(&p, off + 8), 1024);
                // halverwege de kromme: sRGB 0,5 is ongeveer 21,4% licht
                let mid = off + 12 + 2 * 512;
                let v = u16::from_be_bytes([p[mid], p[mid + 1]]) as f64 / 65535.0;
                assert!((v - 0.2148).abs() < 2e-3, "{v}");
            }
        }
        for want in [b"desc", b"wtpt", b"gXYZ", b"gTRC", b"cprt"] {
            assert!(seen.iter().any(|s| s == want));
        }
        // de kolommen tellen op tot het witpunt D50
        assert!((0.436_074_7f64 + 0.385_064_9 + 0.143_080_4 - 0.9642).abs() < 1e-4);
    }

    #[test]
    fn png_and_jpg_carry_the_profile() {
        let dir = tempfile::tempdir().unwrap();
        let img = Image::from_fn(32, 16, 3, |x, y, c| (x + y + c) as f32 / 50.0);
        let (png, jpg) = (dir.path().join("a.png"), dir.path().join("a.jpg"));
        save_png16(&png, &img).unwrap();
        save_jpg(&jpg, &img, 90).unwrap();
        let raw = std::fs::read(&png).unwrap();
        assert!(raw.windows(4).any(|w| w == b"iCCP"));
        let raw = std::fs::read(&jpg).unwrap();
        assert!(raw.windows(11).any(|w| w == b"ICC_PROFILE"));
        // en het beeld is nog te lezen, met 16 bits in de PNG
        let back = image::open(&png).unwrap();
        assert_eq!(back.color(), image::ColorType::Rgb16);
        assert_eq!(image::open(&jpg).unwrap().width(), 32);
    }
}
