//! Finding the Exif block in a picture and reading it, with kamadak-exif.

use std::io::{BufRead, BufReader, Read, Seek};
use std::ops::Range;
use std::path::Path;

use exif::Reader;

use crate::bytes::{Blocks, Bytes as _};
use crate::meta::{EXIF_IFD, Tiff};

/// The Exif of the picture at `path`.
///
/// A JPEG is read only up to its image data. kamadak-exif goes on through the
/// whole compressed image when no Exif segment comes first, about a millisecond
/// for a 4 MB photo, which added up to 20 s of "dates taken" for 20,000
/// pictures without Exif.
pub(crate) fn read(path: &Path) -> Option<exif::Exif> {
    read_with(path, false)
}

/// As `read`, keeping what was read before a fault. AUTOMATIC1111 writes an
/// Exif whose last directory points on to another, which the strict reader
/// refuses whole.
pub(crate) fn read_lenient(path: &Path) -> Option<exif::Exif> {
    read_with(path, true)
}

fn read_with(path: &Path, lenient: bool) -> Option<exif::Exif> {
    let mut reader = Reader::new();
    if lenient {
        reader.continue_on_error(true);
    }
    let partial = |r: Result<exif::Exif, exif::Error>| match r {
        Ok(e) => Some(e),
        Err(exif::Error::PartialResult(p)) => Some(p.into_inner().0),
        Err(_) => None,
    };
    let mut r = BufReader::new(std::fs::File::open(path).ok()?);
    if r.fill_buf().ok()?.starts_with(&[0xFF, 0xD8]) {
        return partial(reader.read_raw(jpeg_exif(&mut r)?));
    }
    r.rewind().ok()?;
    // Chunk by chunk: the reader below takes a file whole, which for every
    // PNG and WebP of a library read tens of GB to find they have no date.
    match chunked_exif(&mut r) {
        Some(found) => partial(reader.read_raw(found?)),
        None => match tiff_exif(path) {
            Some(about) => partial(reader.read_raw(about?)),
            None => {
                r.rewind().ok()?;
                partial(reader.read_from_container(&mut r))
            }
        },
    }
}

/// The Exif of a TIFF or a camera RAW file as a small TIFF, gathered from the
/// file's directories. None for another format.
///
/// kamadak-exif takes such a file whole, 30 MB and more, and knows only plain
/// TIFFs.
fn tiff_exif(path: &Path) -> Option<Option<Vec<u8>>> {
    let file = Blocks::open(path).ok()?;
    let in_itself = |t: &Tiff<&Blocks>| {
        let exif = t.entry(EXIF_IFD).and_then(|e| t.value(e));
        t.about(exif.map(|ifd| (t, ifd as usize)))
    };
    if let Some(t) = Tiff::new(&file) {
        return Some(in_itself(&t));
    }
    // Fujifilm RAF: in its JPEG preview.
    if let Some(jpeg) = crate::formats::raf_preview(&file) {
        let mut r = BufReader::new(std::fs::File::open(path).ok()?);
        r.seek(std::io::SeekFrom::Start(jpeg.start as u64)).ok()?;
        return Some(jpeg_exif(&mut r));
    }
    // Canon CR3, an ISO media file: the first IFD and the Exif IFD each as a
    // TIFF in a box of its own.
    if file.at::<8>(4)? != *b"ftypcrx " {
        return None;
    }
    let boxed = || {
        let canon = find_box(&file, find_box(&file, 0..usize::MAX, b"moov")?, b"uuid")?;
        // After the box's id.
        let inside = canon.start + 16..canon.end;
        let part = |name| file.range(find_box(&file, inside.clone(), name)?);
        let (main, exif) = (part(b"CMT1")?, part(b"CMT2"));
        let exif = exif.as_deref().and_then(Tiff::new);
        let exif = exif.as_ref().and_then(|t| Some((t, t.u32(4)? as usize)));
        Tiff::new(&main[..])?.about(exif)
    };
    Some(boxed())
}

/// What the first box called `name` holds, among the boxes in `within`.
fn find_box(file: &Blocks, within: Range<usize>, name: &[u8; 4]) -> Option<Range<usize>> {
    let mut at = within.start;
    // Bounded, as a broken file could be all small boxes.
    for _ in 0..256 {
        let size = u32::from_be_bytes(file.at(at)?) as usize;
        let kind: [u8; 4] = file.at(at + 4)?;
        let (head, size) = if size == 1 { (16, u64::from_be_bytes(file.at(at + 8)?) as usize) } else { (8, size) };
        let end = at.checked_add(size).filter(|&end| size >= head && end <= within.end)?;
        if kind == *name {
            return Some(at + head..end);
        }
        at = end;
    }
    None
}

/// The Exif block of the PNG or WebP `r` is at the start of, if it has one.
/// The pixels are skipped, not read. None for another format.
pub(crate) fn chunked_exif(r: &mut (impl Read + Seek)) -> Option<Option<Vec<u8>>> {
    let mut head = [0; 12];
    r.read_exact(&mut head).ok()?;
    let png = head.starts_with(b"\x89PNG\r\n\x1a\n");
    if !png && !(head.starts_with(b"RIFF") && head.ends_with(b"WEBP")) {
        return None;
    }
    if png {
        r.seek(std::io::SeekFrom::Start(8)).ok()?;
    }
    let mut next = || -> Option<Option<Vec<u8>>> {
        let mut h = [0; 8];
        r.read_exact(&mut h).ok()?;
        // PNG says the length (big-endian) and then the name, and has a
        // checksum after the data. WebP has the name first, and an even length.
        let (name, len, after) = if png {
            (&h[4..], u32::from_be_bytes([h[0], h[1], h[2], h[3]]), 4)
        } else {
            let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]);
            (&h[..4], len, i64::from(len & 1))
        };
        if matches!(name, b"eXIf" | b"EXIF") {
            let mut data = Vec::new();
            r.by_ref().take(u64::from(len)).read_to_end(&mut data).ok()?;
            if data.starts_with(b"Exif\0\0") {
                data.drain(..6);
            }
            return Some(Some(data));
        }
        let skip = i64::from(len) + after;
        if skip > 4096 {
            r.seek(std::io::SeekFrom::Current(skip)).ok()?;
        } else {
            // A seek drops what the reader has buffered, and a file of many
            // small chunks was read again for each.
            std::io::copy(&mut r.by_ref().take(skip as u64), &mut std::io::sink()).ok()?;
        }
        Some(None)
    };
    Some(loop {
        match next() {
            Some(Some(found)) => break Some(found),
            Some(None) => {}
            None => break None,
        }
    })
}

/// The Exif block (after "Exif\0\0") of the JPEG `r` is at the start of, read
/// segment by segment. None once the image data or the end is reached.
pub(crate) fn jpeg_exif(r: &mut impl Read) -> Option<Vec<u8>> {
    let mut soi = [0; 2];
    r.read_exact(&mut soi).ok()?;
    loop {
        let mut b = [0; 1];
        r.read_exact(&mut b).ok()?;
        if b[0] != 0xFF {
            // Match read_from_container's tolerance for stray bytes between markers.
            continue;
        }
        // Any number of 0xFF fill bytes may come before a marker.
        let mut marker = 0xFF;
        while marker == 0xFF {
            r.read_exact(&mut b).ok()?;
            marker = b[0];
        }
        match marker {
            0xDA | 0xD9 => return None,
            0x01 | 0xD0..=0xD7 => continue,
            _ => {}
        }
        let mut len = [0; 2];
        r.read_exact(&mut len).ok()?;
        let len = usize::from(u16::from_be_bytes(len)).checked_sub(2)?;
        let mut body = vec![0; len];
        r.read_exact(&mut body).ok()?;
        if marker == 0xE1 && body.starts_with(b"Exif\0\0") {
            body.drain(..6);
            return Some(body);
        }
    }
}
