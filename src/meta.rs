//! The containers pictures keep their metadata in: the segments at the
//! start of a JPEG, and TIFF blocks (EXIF, and raw files themselves).
//! Orientation, color profiles and raw previews are read through these.

use crate::bytes::Bytes;

/// The metadata segments of a JPEG, as (marker, body), up to where the
/// image data starts. Stops early at anything malformed, and yields
/// nothing for data that is not a JPEG.
pub fn segments(data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut i = if data.starts_with(&[0xFF, 0xD8]) { 2 } else { data.len() };
    std::iter::from_fn(move || {
        if i + 4 > data.len() || data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        // Start of scan or end of image: the metadata segments are over.
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        // The length counts its own two bytes; less than that is broken.
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        if len < 2 {
            return None;
        }
        let body = data.get(i + 4..i + 2 + len)?;
        i += 2 + len;
        Some((marker, body))
    })
}

/// Reads values out of a TIFF block, in its byte order.
pub struct Tiff<B> {
    t: B,
    le: bool,
}

impl<B: Bytes> Tiff<B> {
    pub fn new(t: B) -> Option<Self> {
        let le = match &t.at::<4>(0)? {
            // Olympus (ORF) and Panasonic (RW2) raw files are TIFF with a
            // magic number of their own.
            b"II*\0" | b"IIRO" | b"IIRS" | b"IIU\0" => true,
            b"MM\0*" | b"MMOR" => false,
            _ => return None,
        };
        Some(Tiff { t, le })
    }

    pub fn u16(&self, o: usize) -> Option<u16> {
        let b = self.t.at(o)?;
        Some(if self.le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    pub fn u32(&self, o: usize) -> Option<u32> {
        let b = self.t.at(o)?;
        Some(if self.le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    /// The first value of IFD entry `e` (SHORT or LONG).
    pub fn value(&self, e: usize) -> Option<u32> {
        match self.u16(e + 2)? {
            3 => self.u16(e + 8).map(u32::from),
            4 | 13 => self.u32(e + 8),
            _ => None,
        }
    }

    /// Every LONG value of entry `e` (inline when one, else at the offset).
    pub fn offsets(&self, e: usize) -> Vec<usize> {
        let n = self.u32(e + 4).unwrap_or(0).min(16) as usize;
        let at = if n <= 1 { e + 8 } else { self.u32(e + 8).unwrap_or(0) as usize };
        (0..n).filter_map(|k| self.u32(at + k * 4).map(|v| v as usize)).collect()
    }

    /// The first `N` characters of the text in entry `e`, when it has them.
    pub fn text<const N: usize>(&self, e: usize) -> Option<[u8; N]> {
        let (kind, len) = (self.u16(e + 2)?, self.u32(e + 4)? as usize);
        if kind != 2 || len < N {
            return None;
        }
        self.t.at(if len <= 4 { e + 8 } else { self.u32(e + 8)? as usize })
    }

    /// Where the entry for `tag` sits in the first IFD.
    pub fn entry(&self, tag: u16) -> Option<usize> {
        self.entry_in(self.u32(4)? as usize, tag)
    }

    /// Where the entry for `tag` sits in the IFD at `ifd`.
    pub fn entry_in(&self, ifd: usize, tag: u16) -> Option<usize> {
        let count = self.u16(ifd)? as usize;
        (0..count).map(|k| ifd + 2 + k * 12).find(|&e| self.u16(e) == Some(tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(marker: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![0xFF, marker];
        out.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn segments_run_from_the_start_to_the_image_data() {
        let mut j = vec![0xFF, 0xD8];
        j.extend(seg(0xE0, b"JFIF\0"));
        j.extend(seg(0xE1, b"Exif\0\0rest"));
        j.extend(seg(0xE2, b""));
        j.extend([0xFF, 0xDA, 0x00, 0x04, 1, 2]);
        j.extend(seg(0xE1, b"after the scan"));
        let got: Vec<_> = segments(&j).collect();
        assert_eq!(got, vec![(0xE0, &b"JFIF\0"[..]), (0xE1, &b"Exif\0\0rest"[..]), (0xE2, &b""[..])]);
    }

    #[test]
    fn broken_segments_end_the_walk_without_panicking() {
        // Not a JPEG.
        assert_eq!(segments(b"\x89PNG\r\n\x1a\n").count(), 0);
        // A length running past the end of the data.
        let mut j = vec![0xFF, 0xD8];
        j.extend(seg(0xE0, b"ok"));
        j.extend([0xFF, 0xE1, 0x10, 0x00, 1, 2, 3]);
        assert_eq!(segments(&j).count(), 1);
        // A length too short to count itself.
        for len in [0u8, 1] {
            let j = [0xFF, 0xD8, 0xFF, 0xE1, 0x00, len, 0xFF, 0xE2, 0x00, 0x02];
            assert_eq!(segments(&j).count(), 0, "length {len}");
        }
        // Bytes that are not a marker; the end of the image.
        assert_eq!(segments(&[0xFF, 0xD8, 0x00, 0xE1, 0x00, 0x02]).count(), 0);
        assert_eq!(segments(&[0xFF, 0xD8, 0xFF, 0xD9, 0x00, 0x02]).count(), 0);
        // Truncated anywhere: never a panic.
        let mut full = vec![0xFF, 0xD8];
        full.extend(seg(0xE1, b"Exif\0\0abcdef"));
        full.extend(seg(0xE2, b"ICC_PROFILE\0\x01\x01xyz"));
        for n in 0..full.len() {
            let _ = segments(&full[..n]).count();
        }
    }

    #[test]
    fn tiff_values_follow_the_byte_order() {
        // Little endian: one entry, tag 0x0112 = 6 (SHORT).
        let mut le = b"II*\0".to_vec();
        le.extend(8u32.to_le_bytes());
        le.extend(1u16.to_le_bytes());
        le.extend(0x0112u16.to_le_bytes());
        le.extend(3u16.to_le_bytes());
        le.extend(1u32.to_le_bytes());
        le.extend(6u32.to_le_bytes());
        let t = Tiff::new(&le[..]).unwrap();
        let e = t.entry(0x0112).unwrap();
        assert_eq!(t.value(e), Some(6));
        assert_eq!(t.entry(0x0201), None);
        // Big endian reads the same numbers the other way round.
        let be = Tiff::new(&b"MM\0*\0\0\0\x08"[..]).unwrap();
        assert_eq!(be.u32(4), Some(8));
        assert!(Tiff::new(&b"GIF8"[..]).is_none());
        // Offsets past the end are None, not a panic.
        assert_eq!(t.u32(le.len() - 2), None);
    }
}
