//! What a camera wrote into a picture: when it was taken, for sorting.
//!
//! Read with kamadak-exif, which finds the Exif block in JPEG, TIFF (and
//! the TIFF-based RAW files), HEIF, PNG and WebP. Only the header is read.

use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

use exif::{In, Reader, Tag, Value};

/// When the picture at `path` was taken, as seconds since 1970 counted on
/// the camera's clock (time zones are not known for most photos, so this
/// only orders pictures). None when it has no such date.
pub fn taken(path: &Path) -> Option<i64> {
    crate::decoder::guard(path, || Ok(taken_inner(path))).ok().flatten()
}

fn taken_inner(path: &Path) -> Option<i64> {
    let exif = read(path)?;
    capture_datetime(&exif).filter(|d| d.year >= 1900 && d.month >= 1 && d.day >= 1).map(|d| {
        let days = days_from_civil(i64::from(d.year), i64::from(d.month), i64::from(d.day));
        days * 86_400 + i64::from(d.hour) * 3600 + i64::from(d.minute) * 60 + i64::from(d.second)
    })
}

/// First parseable capture date, in camera-tag priority order. Validation
/// for sorting belongs to `taken`; the info panel displays it as recorded.
fn capture_datetime(exif: &exif::Exif) -> Option<exif::DateTime> {
    [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime].into_iter().find_map(|tag| {
        match &exif.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => v.first().and_then(|s| exif::DateTime::from_ascii(s).ok()),
            _ => None,
        }
    })
}

/// The Exif of the picture at `path`. A JPEG is read only up to its image
/// data: kamadak-exif goes on through the whole compressed image when no
/// Exif segment comes first, about a millisecond for a 4 MB photo, which
/// added up to 20 s of "dates taken" for 20,000 pictures without Exif.
pub(crate) fn read(path: &Path) -> Option<exif::Exif> {
    read_with(path, false)
}

/// As `read`, keeping what was read before a fault: AUTOMATIC1111 writes an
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
        None => {
            r.rewind().ok()?;
            partial(reader.read_from_container(&mut r))
        }
    }
}

/// The Exif block of the PNG or WebP `r` is at the start of, if it has one.
/// The pixels are skipped, not read. None for another format.
fn chunked_exif(r: &mut (impl Read + Seek)) -> Option<Option<Vec<u8>>> {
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

/// The Exif block (after "Exif\0\0") of the JPEG `r` is at the start of,
/// read segment by segment; None once the image data or the end is reached.
fn jpeg_exif(r: &mut impl Read) -> Option<Vec<u8>> {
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

/// What the info panel shows about a photo, each line ready to print.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// Maker and model, e.g. "Canon EOS 5DS R".
    pub camera: Option<String>,
    pub lens: Option<String>,
    /// Aperture, shutter speed, ISO and focal length, e.g.
    /// "f/8 · 1/250 s · ISO 100 · 24 mm".
    pub exposure: Option<String>,
    /// When it was taken, "2016-02-03 10:33".
    pub taken: Option<String>,
    /// The prompt an AI image generator wrote into the file.
    pub generation: Option<crate::ai_meta::Generation>,
}

/// Reads the panel's lines from the picture at `path`; empty when it has
/// no Exif.
pub fn info(path: &Path) -> Info {
    crate::decoder::guard(path, || Ok(info_inner(path))).unwrap_or_default()
}

fn info_inner(path: &Path) -> Info {
    let Some(exif) = read(path) else {
        return Info::default();
    };
    let text = |tag| {
        let f = exif.get_field(tag, In::PRIMARY)?;
        match &f.value {
            Value::Ascii(v) => {
                let s = String::from_utf8_lossy(v.first()?)
                    .trim_matches(|c: char| c == '\0' || c.is_whitespace())
                    .to_string();
                (!s.is_empty()).then_some(s)
            }
            _ => None,
        }
    };
    let rational = |tag| match &exif.get_field(tag, In::PRIMARY)?.value {
        Value::Rational(v) => v.first().filter(|r| r.denom != 0).map(|r| (r.num, r.denom)),
        _ => None,
    };
    let camera = camera_name(text(Tag::Make), text(Tag::Model));
    let iso = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY).and_then(|f| f.value.get_uint(0));
    let exposure = exposure_line(rational(Tag::FNumber), rational(Tag::ExposureTime), iso, rational(Tag::FocalLength));
    Info {
        camera,
        lens: text(Tag::LensModel),
        exposure,
        taken: capture_datetime(&exif)
            .map(|d| format!("{:04}-{:02}-{:02} {:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute)),
        generation: None,
    }
}

/// The camera as people call it: maker and model, but the model alone
/// when it already starts with the maker ("Canon EOS 5DS R").
fn camera_name(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(mk), Some(md))
            if md.to_lowercase().starts_with(&mk.split_whitespace().next().unwrap_or_default().to_lowercase()) =>
        {
            Some(md)
        }
        (Some(mk), Some(md)) => Some(format!("{mk} {md}")),
        (mk, md) => mk.or(md),
    }
}

/// "f/2.8 · 1/250 s · ISO 400 · 35 mm" from the aperture, exposure time
/// and focal length (as numerator and denominator) and the ISO speed; the
/// parts the file lacks are left out, and None when it has none.
fn exposure_line(
    f_number: Option<(u32, u32)>,
    time: Option<(u32, u32)>,
    iso: Option<u32>,
    focal: Option<(u32, u32)>,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some((n, d)) = f_number {
        parts.push(format!("f/{}", trim(n as f64 / d as f64)));
    }
    if let Some((n, d)) = time {
        let secs = n as f64 / d as f64;
        parts.push(if secs >= 1.0 || n == 0 {
            format!("{} s", trim(secs))
        } else {
            format!("1/{} s", (1.0 / secs).round() as u64)
        });
    }
    if let Some(iso) = iso {
        parts.push(format!("ISO {iso}"));
    }
    if let Some((n, d)) = focal {
        parts.push(format!("{} mm", trim(n as f64 / d as f64)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// 2.8 stays 2.8, 8.0 prints as 8.
fn trim(v: f64) -> String {
    let s = format!("{:.1}", v);
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

/// Days from 1970-01-01 to the given date (proleptic Gregorian), after
/// Howard Hinnant's `days_from_civil`.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn numbers_print_without_a_trailing_zero() {
        assert_eq!((trim(8.0), trim(2.8), trim(5.6)), ("8".into(), "2.8".into(), "5.6".into()));
    }

    #[test]
    fn the_camera_is_named_once() {
        let s = |v: &str| Some(v.to_string());
        assert_eq!(camera_name(s("Canon"), s("Canon EOS 5DS R")), s("Canon EOS 5DS R"));
        assert_eq!(camera_name(s("NIKON CORPORATION"), s("NIKON D850")), s("NIKON D850"));
        assert_eq!(camera_name(s("FUJIFILM"), s("X-T5")), s("FUJIFILM X-T5"));
        assert_eq!(camera_name(s("Apple"), None), s("Apple"));
        assert_eq!(camera_name(None, s("Pixel 8")), s("Pixel 8"));
        assert_eq!(camera_name(None, None), None);
    }

    #[test]
    fn exposure_reads_as_photographers_write_it() {
        assert_eq!(
            exposure_line(Some((28, 10)), Some((1, 250)), Some(400), Some((350, 10))).as_deref(),
            Some("f/2.8 · 1/250 s · ISO 400 · 35 mm")
        );
        // Long exposures in seconds; a zero time is not divided by.
        assert_eq!(exposure_line(None, Some((5, 2)), None, None).as_deref(), Some("2.5 s"));
        assert_eq!(exposure_line(None, Some((0, 1)), None, None).as_deref(), Some("0 s"));
        // 1/3 s rounds to a whole denominator.
        assert_eq!(exposure_line(Some((8, 1)), Some((10, 30)), None, None).as_deref(), Some("f/8 · 1/3 s"));
        assert_eq!(exposure_line(None, None, None, None), None);
    }

    #[test]
    fn days_from_civil_matches_known_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2016, 2, 29), 16_860);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
    }

    /// A JPEG with an Exif block holding DateTimeOriginal.
    pub fn jpeg_taken_at(stamp: &str) -> Vec<u8> {
        // TIFF header (little endian), IFD0 with one entry pointing at the
        // Exif IFD, which holds DateTimeOriginal (ASCII, 20 bytes).
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8u32.to_le_bytes());
        // IFD0 at 8: 1 entry, ExifIFDPointer (0x8769, LONG) -> 26.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x8769u16.to_le_bytes());
        tiff.extend_from_slice(&4u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        // Exif IFD at 26: 1 entry, DateTimeOriginal (0x9003, ASCII, 20) -> 44.
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&0x9003u16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&20u32.to_le_bytes());
        tiff.extend_from_slice(&44u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let mut s = stamp.as_bytes().to_vec();
        s.resize(20, 0);
        tiff.extend_from_slice(&s);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        // A tiny real JPEG, with the APP1 segment put right after SOI.
        let mut img = Vec::new();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 100, 50]))
            .write_to(&mut std::io::Cursor::new(&mut img), image::ImageFormat::Jpeg)
            .unwrap();
        let mut out = img[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&img[2..]);
        out
    }

    #[test]
    fn characterization_date_tag_fallback_and_validation() {
        let dir = std::env::temp_dir().join(format!("rosier-date-fallback-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dates.tiff");
        let original = "2016:02:03 10:33:36";
        let digitized = "2017:04:05 11:22:33";
        let modified = "2018:06:07 12:34:56";
        // Selection stops at the first parseable tag. taken's validation
        // does not try a lower-priority tag; info still displays that date.
        for (dates, expected) in [
            ([Some(original), Some(digitized), Some(modified)], Some(original)),
            ([None, Some(digitized), Some(modified)], Some(digitized)),
            ([Some("bad date"), Some(digitized), Some(modified)], Some(digitized)),
            ([Some("bad date"), Some("bad date"), Some(modified)], Some(modified)),
            ([None, None, Some(modified)], Some(modified)),
            ([Some("bad date"), None, None], None),
            ([None, None, None], None),
            ([Some("1899:02:03 10:33:36"), Some(digitized), Some(modified)], Some("1899:02:03 10:33:36")),
            ([Some("2016:00:03 10:33:36"), Some(digitized), Some(modified)], Some("2016:00:03 10:33:36")),
            ([Some("2016:02:00 10:33:36"), Some(digitized), Some(modified)], Some("2016:02:00 10:33:36")),
        ] {
            let mut blobs = Vec::new();
            let mut ifd0 = vec![(0x8769, 4, 1, u32::MAX - 100)];
            let mut sub = Vec::new();
            for (tag, date) in [0x9003, 0x9004, 0x0132].into_iter().zip(dates) {
                if let Some(date) = date {
                    let mut bytes = date.as_bytes().to_vec();
                    bytes.push(0);
                    let field = (tag, 2, bytes.len() as u32, u32::MAX - blobs.len() as u32);
                    if tag == 0x0132 {
                        ifd0.push(field);
                    } else {
                        sub.push(field);
                    }
                    blobs.push(bytes);
                }
            }
            let data = crate::formats::tests::tiff(&ifd0, &[sub], &blobs);
            std::fs::write(&path, data).unwrap();
            let display = expected.map(|s| format!("{} {}", s[..10].replace(':', "-"), &s[11..16]));
            assert_eq!(info(&path).taken, display, "{dates:?}");
            let seconds = match expected {
                Some(s) if s == original => Some(1_454_495_616),
                Some(s) if s == digitized => Some(1_491_391_353),
                Some(s) if s == modified => Some(1_528_374_896),
                _ => None,
            };
            assert_eq!(taken(&path), seconds, "{dates:?}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn reads_the_date_a_photo_was_taken() {
        let dir = std::env::temp_dir().join(format!("rosier-exif-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with = dir.join("with.jpg");
        std::fs::write(&with, jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
        assert_eq!(taken(&with), Some(days_from_civil(2016, 2, 3) * 86_400 + 10 * 3600 + 33 * 60 + 36));
        let without = dir.join("without.jpg");
        image::RgbImage::new(4, 4).save(&without).unwrap();
        assert_eq!(taken(&without), None);
        assert_eq!(taken(&dir.join("missing.jpg")), None);
        let i = info(&with);
        assert_eq!(i.taken.as_deref(), Some("2016-02-03 10:33"));
        assert_eq!((i.camera, i.exposure), (None, None), "only what the file has");
        assert_eq!(info(&without), Info::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_capture_date_after_stray_bytes_between_jpeg_segments() {
        let mut jpeg = jpeg_taken_at("2016:02:03 10:33:36");
        // A complete APP2 segment, then stray bytes before the dated APP1.
        jpeg.splice(2..2, [0xFF, 0xE2, 0x00, 0x02, 0x12, 0x34]);
        image::load_from_memory(&jpeg).expect("the JPEG still displays");
        let old = Reader::new().read_from_container(&mut std::io::Cursor::new(&jpeg)).unwrap();
        assert_eq!(capture_datetime(&old).unwrap().year, 2016);
        let path = std::env::temp_dir().join(format!("rosier-exif-stray-{}.jpg", std::process::id()));
        std::fs::write(&path, &jpeg).unwrap();
        let date = taken(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(date, Some(1_454_495_616));
    }

    #[test]
    fn stray_jpeg_bytes_are_skipped_without_reading_past_sos_eoi_or_eof() {
        // Supply a long gap without allocating it, and reject large read requests.
        struct SmallReads<R>(R);
        impl<R: Read> Read for SmallReads<R> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(buf.len() <= 2, "marker search must use bounded reads");
                self.0.read(buf)
            }
        }
        for marker in [0xDA, 0xD9] {
            let stream = std::io::Cursor::new([0xFF, 0xD8])
                .chain(std::io::repeat(0x12).take(1024 * 1024))
                .chain(std::io::Cursor::new([0xFF, marker, 0x42]));
            let mut stream = SmallReads(stream);
            assert!(jpeg_exif(&mut stream).is_none());
            let mut next = [0];
            stream.read_exact(&mut next).unwrap();
            assert_eq!(next, [0x42], "stop immediately at SOS/EOI");
        }
        let mut eof = std::io::Cursor::new([0xFF, 0xD8, 0x12, 0x34]);
        assert!(jpeg_exif(&mut eof).is_none());
        assert_eq!(eof.position(), 4, "consume the gap up to EOF");
    }

    #[test]
    fn the_jpeg_exif_is_found_among_other_segments_and_never_past_the_image_data() {
        let with = jpeg_taken_at("2016:02:03 10:33:36");
        let exif = |data: &[u8]| jpeg_exif(&mut std::io::Cursor::new(data));
        let block = exif(&with).expect("right after SOI");
        assert!(block.starts_with(b"II*\0"));
        // A large APP2 and fill bytes before the Exif segment.
        let mut later = with[..2].to_vec();
        later.extend_from_slice(&[0xFF, 0xE2, 0x40, 0x02]);
        later.extend(std::iter::repeat_n(7, 0x4000));
        later.extend_from_slice(&[0xFF, 0xFF]);
        later.extend_from_slice(&with[2..]);
        assert_eq!(exif(&later), Some(block.clone()));
        // An Exif segment after the start of scan is not looked for.
        let sos = with.windows(2).position(|w| w == [0xFF, 0xDA]).unwrap();
        let app1 = with.windows(2).position(|w| w == [0xFF, 0xE1]).unwrap();
        let mut moved = with[..app1].to_vec();
        moved.extend_from_slice(&with[sos..]);
        moved.truncate(moved.len() - 2);
        moved.extend_from_slice(&with[app1..sos]);
        moved.extend_from_slice(&[0xFF, 0xD9]);
        assert_eq!(exif(&moved), None);
        assert_eq!(exif(&with[..app1 + 10]), None, "cut short");
        assert_eq!(exif(&[0xFF, 0xD8, 0xFF, 0xE1, 0x00, 0x01]), None, "length below 2");
    }

    /// A PNG's and a WebP's date is found without reading their pixels.
    #[test]
    fn a_png_or_webp_is_searched_without_reading_its_pixels() {
        struct Counted(std::io::Cursor<Vec<u8>>, usize);
        impl Read for Counted {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(buf)?;
                self.1 += n;
                Ok(n)
            }
        }
        impl Seek for Counted {
            fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
                self.0.seek(to)
            }
        }
        let png = |chunks: &[(&[u8; 4], Vec<u8>)]| {
            let mut d = b"\x89PNG\r\n\x1a\n".to_vec();
            for (name, data) in chunks {
                d.extend_from_slice(&(data.len() as u32).to_be_bytes());
                d.extend_from_slice(*name);
                d.extend_from_slice(data);
                d.extend_from_slice(&[0; 4]);
            }
            d
        };
        let webp = |chunks: &[(&[u8; 4], Vec<u8>)]| {
            let mut d = b"RIFF\0\0\0\0WEBP".to_vec();
            for (name, data) in chunks {
                d.extend_from_slice(*name);
                d.extend_from_slice(&(data.len() as u32).to_le_bytes());
                d.extend_from_slice(data);
                d.resize(d.len().next_multiple_of(2), 0);
            }
            d
        };
        let pixels = || vec![7u8; (4 << 20) + 1];
        for (data, want) in [
            (
                png(&[
                    (b"IHDR", vec![0; 13]),
                    (b"IDAT", pixels()),
                    (b"eXIf", b"II*\0date".to_vec()),
                    (b"IEND", vec![]),
                ]),
                true,
            ),
            (png(&[(b"IHDR", vec![0; 13]), (b"IDAT", pixels()), (b"IEND", vec![])]), false),
            (webp(&[(b"VP8 ", pixels()), (b"EXIF", b"Exif\0\0II*\0date".to_vec())]), true),
            (webp(&[(b"VP8 ", pixels())]), false),
        ] {
            let mut r = Counted(std::io::Cursor::new(data), 0);
            let found = chunked_exif(&mut r).expect("a format it knows");
            assert_eq!(found, want.then(|| b"II*\0date".to_vec()));
            assert!(r.1 < 200, "{} bytes read", r.1);
        }
        assert_eq!(chunked_exif(&mut std::io::Cursor::new(b"II*\0 a TIFF of its own".to_vec())), None);
    }
}
