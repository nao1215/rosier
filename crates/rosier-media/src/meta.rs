//! The containers pictures keep their metadata in, which are the segments at
//! the start of a JPEG, and TIFF blocks (EXIF, and raw files themselves).
//! Orientation, color profiles and raw previews are read through these.

use crate::bytes::Bytes;

/// The metadata segments of a JPEG, as (marker, body), up to where the image
/// data starts. Stops early at anything malformed, and yields nothing for data
/// that is not a JPEG.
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

/// Tags that point to another IFD.
pub(crate) const EXIF_IFD: u16 = 0x8769;
const GPS_IFD: u16 = 0x8825;
const SUB_IFDS: u16 = 0x014A;
const INTEROP_IFD: u16 = 0xA005;

/// An entry's tag, type and count, and its bytes as the file has them.
type Value = (u16, u16, u32, Vec<u8>);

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

    /// Every LONG value of entry `e`, at most 16 of them.
    pub fn offsets(&self, e: usize) -> Vec<usize> {
        let n = self.u32(e + 4).unwrap_or(0).min(16) as usize;
        let at = if n <= 1 { e + 8 } else { self.u32(e + 8).unwrap_or(0) as usize };
        (0..n).filter_map(|k| self.u32(at + k * 4).map(|v| v as usize)).collect()
    }

    /// Where the entry for `tag` sits in the first IFD.
    pub fn entry(&self, tag: u16) -> Option<usize> {
        self.entries(self.u32(4)? as usize).find(|&e| self.u16(e) == Some(tag))
    }

    /// Where the entries of the IFD at `ifd` sit.
    fn entries(&self, ifd: usize) -> impl Iterator<Item = usize> {
        (0..self.u16(ifd).unwrap_or(0) as usize).map(move |k| ifd + 2 + k * 12)
    }

    /// The first IFD and the Exif IFD, `exif`, with their small values, as a
    /// TIFF of their own. It says what they do about the picture, without the
    /// picture.
    ///
    /// `exif` comes with the TIFF block it lies in, which is this one, or
    /// another whose first IFD it is.
    pub fn about(&self, exif: Option<(&Self, usize)>) -> Option<Vec<u8>> {
        let exif = exif.filter(|(t, _)| t.le == self.le);
        let mut left = 4 << 20;
        let mut main = self.small_values(self.u32(4)? as usize, &mut left);
        let sub = exif.map(|(t, ifd)| t.small_values(ifd, &mut left));
        if sub.is_some() {
            main.push((EXIF_IFD, 4, 1, vec![0; 4]));
        }
        let u16 = |v: u16| if self.le { v.to_le_bytes() } else { v.to_be_bytes() };
        let u32 = |v: u32| if self.le { v.to_le_bytes() } else { v.to_be_bytes() };
        let len = |ifd: &[Value]| 2 + ifd.len() * 12 + 4;
        let sub_at = 8 + len(&main);
        let mut values_at = sub_at + sub.as_deref().map_or(0, len);
        let mut out = if self.le { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        out.extend(u32(8));
        let mut values = Vec::new();
        for ifd in std::iter::once(&main).chain(&sub) {
            out.extend(u16(ifd.len() as u16));
            for (tag, kind, count, value) in ifd {
                out.extend(u16(*tag));
                out.extend(u16(*kind));
                out.extend(u32(*count));
                if *tag == EXIF_IFD {
                    out.extend(u32(sub_at as u32));
                } else if value.len() <= 4 {
                    out.extend(value.iter().copied().chain([0; 4]).take(4));
                } else {
                    out.extend(u32(values_at as u32));
                    values_at += value.len();
                    values.extend_from_slice(value);
                }
            }
            out.extend(u32(0));
        }
        out.extend(values);
        Some(out)
    }

    /// The values of the IFD at `ifd`, without the long ones, a camera's own
    /// notes and what points elsewhere in the file.
    ///
    /// All of them together take no more than `left` bytes, which goes down by
    /// what they took, as thousands of entries can point at the same megabyte.
    fn small_values(&self, ifd: usize, left: &mut usize) -> Vec<Value> {
        const LONGEST: usize = 1 << 20;
        const MAKER_NOTE: u16 = 0x927C;
        let value = |e: usize| {
            let (tag, kind, count) = (self.u16(e)?, self.u16(e + 2)?, self.u32(e + 4)?);
            let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8].get(kind as usize).copied()?;
            let len = (count as usize).checked_mul(size).filter(|n| (1..=LONGEST.min(*left)).contains(n))?;
            if matches!(tag, MAKER_NOTE | EXIF_IFD | GPS_IFD | SUB_IFDS | INTEROP_IFD) {
                return None;
            }
            let at = if len <= 4 { e + 8 } else { self.u32(e + 8)? as usize };
            let bytes = (0..len).map(|k| Some(self.t.at::<1>(at.checked_add(k)?)?[0])).collect::<Option<_>>()?;
            *left -= len;
            Some((tag, kind, count, bytes))
        };
        self.entries(ifd).filter_map(value).collect()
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

    /// A small file whose thousands of entries all point at the same megabyte
    /// is not copied for each of them.
    #[test]
    fn many_values_in_one_place_are_not_copied_without_end() {
        let place = vec![7; 1 << 20];
        let ifd: Vec<_> = (0..1000).map(|k| (0xC000 + k as u16, 7, 1 << 20, u32::MAX)).collect();
        let data = crate::formats::tests::tiff(&ifd, &[], &[place]);
        let tiff = Tiff::new(&data[..]).unwrap();
        let about = tiff.about(None).unwrap();
        assert!((1 << 20..5 << 20).contains(&about.len()), "{}", about.len());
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
