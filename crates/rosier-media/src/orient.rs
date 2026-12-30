//! EXIF orientation. Phones and cameras store a portrait photo as landscape
//! pixels plus a tag saying how to turn it. Every picture rosier shows is
//! turned upright with that tag first.

use crate::pixels::Bgra;

/// The EXIF orientation (1 to 8) of a WebP (its EXIF chunk), or 1.
pub fn webp_orientation(data: &[u8]) -> u8 {
    exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(data))
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .map_or(1, known)
}

/// `o` when it is an EXIF orientation, else 1. It is looked at as wide as the
/// file has it, as 262 is none though its low byte is 6.
pub fn known(o: impl TryInto<u8>) -> u8 {
    o.try_into().ok().filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// Turns a decoded still WebP upright by its EXIF orientation, and its
/// full size with it (orientations 5 to 8 turn it a quarter).
pub(crate) fn webp_upright(data: &[u8], b: Bgra, full: (u32, u32)) -> (Bgra, (u32, u32)) {
    let o = webp_orientation(data);
    (apply(b, o), upright_size(full, o))
}

/// The size `wh` of stored pixels once turned upright for EXIF orientation
/// `o`. Orientations 5 to 8 turn the picture a quarter, so width and height
/// swap.
pub fn upright_size<T>((w, h): (T, T), o: u8) -> (T, T) {
    if o >= 5 { (h, w) } else { (w, h) }
}

/// The size of the picture `decoder` reads, turned upright as the file says.
pub(crate) fn shown_size(decoder: &mut impl image::ImageDecoder) -> (u32, u32) {
    use image::metadata::Orientation::{Rotate90, Rotate90FlipH, Rotate270, Rotate270FlipH};
    let (w, h) = decoder.dimensions();
    let quarter = |o| matches!(o, Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH);
    if decoder.orientation().is_ok_and(quarter) { (h, w) } else { (w, h) }
}

/// The EXIF orientation (1 to 8) of a JPEG, or 1 when it has none.
pub fn jpeg_orientation(data: &[u8]) -> u8 {
    exif_in_jpeg(data).and_then(tiff_orientation).map_or(1, known)
}

/// The EXIF orientation (1 to 8) in the body of one JPEG APP1 segment, or 1
/// when the segment is not Exif (XMP shares the marker) or has none.
pub fn app1_orientation(body: &[u8]) -> u8 {
    body.strip_prefix(b"Exif\0\0").and_then(tiff_orientation).map_or(1, known)
}

/// The TIFF block of the JPEG's EXIF segment (APP1 "Exif\0\0").
fn exif_in_jpeg(data: &[u8]) -> Option<&[u8]> {
    crate::meta::segments(data).find(|(m, body)| *m == 0xE1 && body.starts_with(b"Exif\0\0")).map(|(_, b)| &b[6..])
}

/// Reads tag 0x0112 from IFD0 of a TIFF block.
fn tiff_orientation(t: &[u8]) -> Option<u16> {
    let t = crate::meta::Tiff::new(t)?;
    t.u16(t.entry(0x0112)? + 8)
}

/// Turns `b` upright for EXIF orientation `o`.
pub fn apply(b: Bgra, o: u8) -> Bgra {
    if (2..=8).contains(&o) { turned(&b.pixels, (b.width, b.height), o) } else { b }
}

/// The BGRA `pixels` of a picture of size `(w, h)`, turned upright for EXIF orientation `o`.
pub fn turned(pixels: &[u8], (w, h): (u32, u32), o: u8) -> Bgra {
    let (w, h) = (w as usize, h as usize);
    let (ow, oh) = upright_size((w, h), o);
    let src = pixels.as_chunks::<4>().0;
    let mut out = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        for x in 0..ow {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                8 => (w - 1 - y, x),
                _ => (x, y),
            };
            out.extend_from_slice(&src[sy * w + sx]);
        }
    }
    Bgra { width: ow as u32, height: oh as u32, pixels: out }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    /// A black PNG of `w` x `h` that says it is turned a quarter (orientation 6).
    pub fn turned_png(w: u32, h: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbImage::new(w, h).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let exif = exif_jpeg(6, true);
        let tiff = &exif[exif.windows(6).position(|w| w == b"Exif\0\0").unwrap() + 6..exif.len() - 6];
        let mut body = b"eXIf".to_vec();
        body.extend(tiff);
        let crc = body.iter().fold(!0u32, |c, &b| {
            (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })
        });
        let mut chunk = ((body.len() - 4) as u32).to_be_bytes().to_vec();
        chunk.extend(&body);
        chunk.extend((!crc).to_be_bytes());
        // After the signature and the header.
        png.splice(33..33, chunk);
        png
    }

    /// A JPEG-shaped byte string with only an EXIF segment holding
    /// `orientation`, in either byte order.
    pub fn exif_jpeg(orientation: u16, little_endian: bool) -> Vec<u8> {
        let u16b = |v: u16| if little_endian { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32b = |v: u32| if little_endian { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut tiff = if little_endian { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        tiff.extend(u32b(8));
        tiff.extend(u16b(2));
        // An unrelated tag first, then orientation (type SHORT, count 1).
        for (tag, value) in [(0x010F_u16, 0u16), (0x0112, orientation)] {
            tiff.extend(u16b(tag));
            tiff.extend(u16b(3));
            tiff.extend(u32b(1));
            tiff.extend(u16b(value));
            tiff.extend([0, 0]);
        }
        tiff.extend(u32b(0));
        let mut body = b"Exif\0\0".to_vec();
        body.extend(tiff);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xE1];
        out.extend(((body.len() + 2) as u16).to_be_bytes());
        out.extend(body);
        out.extend([0xFF, 0xDA, 0, 2, 0xFF, 0xD9]);
        out
    }

    #[test]
    fn reads_the_orientation_in_both_byte_orders() {
        for o in 1..=8 {
            assert_eq!(jpeg_orientation(&exif_jpeg(o, true)), o as u8);
            assert_eq!(jpeg_orientation(&exif_jpeg(o, false)), o as u8);
        }
        assert_eq!(jpeg_orientation(&exif_jpeg(9, true)), 1, "out of range");
        assert_eq!(jpeg_orientation(b"\xFF\xD8\xFF\xDA"), 1, "no EXIF");
        assert_eq!(jpeg_orientation(b"PNG"), 1);
        let mut cut = exif_jpeg(6, true);
        cut.truncate(20);
        assert_eq!(jpeg_orientation(&cut), 1, "truncated");
    }

    #[test]
    fn reads_one_app1_segment_as_jpeg_orientation_reads_the_file() {
        for o in 1..=9 {
            let jpeg = exif_jpeg(o, o % 2 == 0);
            // The APP1 body: after FF E1 and its two length bytes.
            let at = jpeg.windows(2).position(|w| w == [0xFF, 0xE1]).unwrap() + 4;
            let len = u16::from_be_bytes([jpeg[at - 2], jpeg[at - 1]]) as usize - 2;
            assert_eq!(app1_orientation(&jpeg[at..at + len]), jpeg_orientation(&jpeg), "orientation {o}");
        }
        assert_eq!(app1_orientation(b"http://ns.adobe.com/xap/1.0/\0<x/>"), 1, "XMP");
        assert_eq!(upright_size((4, 3), 5), (3, 4));
        assert_eq!(upright_size((4, 3), 4), (4, 3));
    }

    /// 3x2 image whose pixels are numbered 0..6 in the first byte.
    fn numbered() -> Bgra {
        Bgra { width: 3, height: 2, pixels: (0..6u8).flat_map(|n| [n, 0, 0, 255]).collect() }
    }

    fn ids(b: &Bgra) -> Vec<u8> {
        b.pixels.as_chunks::<4>().0.iter().map(|p| p[0]).collect()
    }

    #[test]
    fn turns_pixels_for_every_orientation() {
        // 0 1 2
        // 3 4 5
        let cases: [(u8, (u32, u32), &[u8]); 8] = [
            (1, (3, 2), &[0, 1, 2, 3, 4, 5]),
            (2, (3, 2), &[2, 1, 0, 5, 4, 3]),
            (3, (3, 2), &[5, 4, 3, 2, 1, 0]),
            (4, (3, 2), &[3, 4, 5, 0, 1, 2]),
            (5, (2, 3), &[0, 3, 1, 4, 2, 5]),
            (6, (2, 3), &[3, 0, 4, 1, 5, 2]),
            (7, (2, 3), &[5, 2, 4, 1, 3, 0]),
            (8, (2, 3), &[2, 5, 1, 4, 0, 3]),
        ];
        for (o, size, want) in cases {
            let b = apply(numbered(), o);
            assert_eq!(((b.width, b.height), ids(&b).as_slice()), (size, want), "orientation {o}");
        }
    }
}
