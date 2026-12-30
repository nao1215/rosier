//! How wide and tall a picture is, from its header or its thumbnail.

use super::{SQUARE_PX, WHOLE, cached, generate};
use crate::media::Entry;
use crate::media::Kind;
use crate::orient;
use anyhow::Result;
use std::fs;
use std::path::Path;

/// A picture's width and height as shown (Exif orientation applied, the user's
/// turn not), read from the start of the file without decoding it.
///
/// None for formats whose header this does not read. Their whole-picture
/// thumbnail tells instead.
pub fn header_shape(e: &Entry) -> Option<(u32, u32)> {
    if e.kind != Kind::Image {
        return None;
    }
    if e.is_jpeg() {
        return jpeg_shape(&e.path);
    }
    let ext = crate::media::ext_lower(&e.path)?;
    match ext.as_str() {
        "jxl" => return crate::jxl::upright_size(&crate::mpv::head_of(&e.path, 64 << 10)),
        x if crate::layered::LAYERED.contains(&x) => return crate::layered::size(&e.path),
        "avif" | "heic" | "heif" => return crate::heif::read(&e.path)?.upright_size(),
        _ => {}
    }
    // Formats whose header gives the size; TIFF and WebP are left to their
    // thumbnails. A PNG may carry an Exif orientation (eXIf), turned here as
    // its picture is.
    if !["png", "apng", "gif", "bmp", "pbm", "pgm", "ppm", "pnm", "pam", "qoi", "ico", "dds", "exr", "hdr"]
        .contains(&ext.as_str())
    {
        return None;
    }
    let mut decoder = image::ImageReader::open(&e.path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    Some(orient::shown_size(&mut decoder))
}

/// A JPEG's width and height as shown, upright by its Exif orientation.
///
/// It goes from marker to marker and reads only the Exif block and the frame
/// header, a few kilobytes, and skips the rest (an Exif thumbnail or a colour
/// profile) without reading it.
fn jpeg_shape(path: &Path) -> Option<(u32, u32)> {
    use std::io::{BufReader, Read};
    let mut f = BufReader::with_capacity(4096, fs::File::open(path).ok()?);
    let mut byte = || {
        let mut b = [0u8; 1];
        f.read_exact(&mut b).ok().map(|_| b[0])
    };
    if (byte()?, byte()?) != (0xFF, 0xD8) {
        return None;
    }
    drop(byte);
    let mut orientation = 1;
    loop {
        let mut b = [0u8; 1];
        // Fill bytes may run before a marker.
        f.read_exact(&mut b).ok()?;
        if b[0] != 0xFF {
            return None;
        }
        let mut marker = 0xFF;
        while marker == 0xFF {
            f.read_exact(&mut b).ok()?;
            marker = b[0];
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let mut len = [0u8; 2];
        f.read_exact(&mut len).ok()?;
        let len = u16::from_be_bytes(len) as usize;
        if len < 2 {
            return None;
        }
        // Start of frame (not DHT, JPG or DAC, which share the range).
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let mut sof = [0u8; 5];
            f.read_exact(&mut sof).ok()?;
            let (h, w) =
                (u32::from(u16::from_be_bytes([sof[1], sof[2]])), u32::from(u16::from_be_bytes([sof[3], sof[4]])));
            if w == 0 || h == 0 {
                return None;
            }
            return Some(orient::upright_size((w, h), orientation));
        }
        if marker == 0xE1 && orientation == 1 {
            let mut body = vec![0; len - 2];
            f.read_exact(&mut body).ok()?;
            orientation = orient::app1_orientation(&body);
        } else {
            f.seek_relative(len as i64 - 2).ok()?;
        }
    }
}

/// The upright width and height of the file `e` as its picture, a video's first
/// frames or a book's cover have it, for a file whose header does not say.
pub fn decoded_shape(e: &Entry) -> Result<(u32, u32)> {
    if e.kind == Kind::Video
        && let Ok(size) = crate::mpv::probe_size(&e.path)
    {
        return Ok(size);
    }
    let side = SQUARE_PX | WHOLE;
    loop {
        let q = crate::turn::of(&e.path);
        let b = match cached(e, side) {
            Some(b) => b,
            None => generate(e, side)?,
        };
        // The thumbnail is turned as the user turned the file. Turned again
        // while it was made, it is made anew.
        if crate::turn::of(&e.path) == q {
            return Ok(crate::turn::size((b.width, b.height), q));
        }
    }
}
