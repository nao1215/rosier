//! What a camera wrote into a picture: when it was taken, for sorting, and with
//! what, for the info panel.
//!
//! It is read with kamadak-exif, which finds the Exif block in JPEG, TIFF (and
//! the TIFF-based RAW files), HEIF, PNG and WebP. The date is found without
//! reading the picture.

use std::path::Path;

use exif::{In, Tag, Value};

use crate::exif_block::read;

/// When the picture at `path` was taken, as seconds since 1970 counted on the
/// camera's clock. None when it has no such date.
///
/// Time zones are not known for most photos, so this only orders pictures.
pub fn taken(path: &Path) -> Option<i64> {
    crate::decoder::guard(path, || Ok(taken_inner(path))).ok().flatten()
}

fn taken_inner(path: &Path) -> Option<i64> {
    capture_datetime(&read(path)?).filter(|d| d.year >= 1900 && d.month >= 1 && d.day >= 1).map(|d| {
        let days = days_from_civil(i64::from(d.year), i64::from(d.month), i64::from(d.day));
        days * 86_400 + i64::from(d.hour) * 3600 + i64::from(d.minute) * 60 + i64::from(d.second)
    })
}

/// The first capture date that can be read, trying the camera's tags in order
/// of priority. It is as recorded. `taken` checks it for sorting, and the info
/// panel shows it as it is.
fn capture_datetime(exif: &exif::Exif) -> Option<exif::DateTime> {
    [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime].into_iter().find_map(|tag| {
        match &exif.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => v.first().and_then(|s| exif::DateTime::from_ascii(s).ok()),
            _ => None,
        }
    })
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
    /// The size of a drawing of which only a smaller copy shows.
    pub canvas: Option<(u32, u32)>,
    /// What a comic archive says about itself.
    pub comic: Option<crate::comic_info::ComicInfo>,
}

/// Reads the panel's lines from the picture at `path`. They are empty when it
/// has no Exif.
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
    // ComfyUI writes its graph there, as `prompt:{...}` and `workflow:{...}`.
    let device = |tag| text(tag).filter(|s| s.split_once(":{").is_none_or(|(name, _)| name.contains(' ')));
    let camera = camera_name(device(Tag::Make), device(Tag::Model));
    let iso = exif.get_field(Tag::PhotographicSensitivity, In::PRIMARY).and_then(|f| f.value.get_uint(0));
    let exposure = exposure_line(rational(Tag::FNumber), rational(Tag::ExposureTime), iso, rational(Tag::FocalLength));
    Info {
        camera,
        lens: text(Tag::LensModel),
        exposure,
        taken: capture_datetime(&exif)
            .map(|d| format!("{:04}-{:02}-{:02} {:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute)),
        generation: None,
        canvas: None,
        comic: None,
    }
}

/// The camera as people call it, which is maker and model, but the model alone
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

/// "f/2.8 · 1/250 s · ISO 400 · 35 mm" from the aperture, exposure time and
/// focal length (as numerator and denominator) and the ISO speed.
///
/// The parts the file lacks are left out, and None when it has none.
fn exposure_line(
    f_number: Option<(u32, u32)>,
    time: Option<(u32, u32)>,
    iso: Option<u32>,
    focal: Option<(u32, u32)>,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some((n, d)) = f_number {
        parts.push(format!("f/{}", trim(f64::from(n) / f64::from(d))));
    }
    if let Some((n, d)) = time {
        let secs = f64::from(n) / f64::from(d);
        // 1/250 s, but 0.6 s, which no 1/n is near.
        let below = (1.0 / secs).round();
        parts.push(if secs >= 1.0 || n == 0 || (secs * below - 1.0).abs() > 0.05 {
            format!("{} s", trim(secs))
        } else {
            format!("1/{below} s")
        });
    }
    if let Some(iso) = iso {
        parts.push(format!("ISO {iso}"));
    }
    if let Some((n, d)) = focal {
        parts.push(format!("{} mm", trim(f64::from(n) / f64::from(d))));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `v` with one decimal, or none for a whole number. 2.8 stays 2.8, 8.0 prints
/// as 8.
fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.strip_suffix(".0").map(str::to_string).unwrap_or(s)
}

/// The time `t`, in seconds since 1970, as a clock here showed it, counted
/// as [`taken`] counts a camera's.
#[expect(unsafe_code, reason = "a call of the C library")]
pub fn on_local_clock(t: i64) -> i64 {
    let time = t as libc::time_t;
    // SAFETY: both only read `time` and fill `tm`, whose fields are numbers
    // and, on Unix, a pointer to a name that is not used here.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        #[cfg(unix)]
        let filled = !libc::localtime_r(&time, &mut tm).is_null();
        #[cfg(windows)]
        let filled = libc::localtime_s(&mut tm, &time) == 0;
        if !filled {
            return t;
        }
        tm
    };
    let days = days_from_civil(i64::from(tm.tm_year) + 1900, i64::from(tm.tm_mon) + 1, i64::from(tm.tm_mday));
    days * 86_400 + i64::from(tm.tm_hour) * 3600 + i64::from(tm.tm_min) * 60 + i64::from(tm.tm_sec)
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

/// The year and month (1 to 12) of a time counted as [`taken`] counts one, by
/// the reverse of `days_from_civil`.
pub fn year_and_month(at: i64) -> (i64, u32) {
    let days = at.div_euclid(86_400) + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mp = (5 * (doe - (365 * yoe + yoe / 4 - yoe / 100)) + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month as u32)
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use std::io::{Read, Seek};

    use exif::Reader;

    use super::*;
    use crate::exif_block::*;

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
        // No whole fraction is near these.
        for (time, says) in [((3, 10), "0.3 s"), ((4, 10), "0.4 s"), ((6, 10), "0.6 s"), ((10, 13), "0.8 s")] {
            assert_eq!(exposure_line(None, Some(time), None, None).as_deref(), Some(says));
        }
        for (time, says) in [((1, 2), "1/2 s"), ((10, 40), "1/4 s"), ((10, 125), "1/13 s"), ((1, 8000), "1/8000 s")] {
            assert_eq!(exposure_line(None, Some(time), None, None).as_deref(), Some(says));
        }
        assert_eq!(exposure_line(None, None, None, None), None);
    }

    /// A photo and a video of the same moment sort together. The photo has the
    /// camera's clock, the video only its file time in UTC, and nine hours lay
    /// between them in Japan.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_time_counts_as_the_camera_would_have_written_it() {
        let dir = crate::test_dir::TempDir::new("clock");
        // In winter and in summer, which can differ by an hour.
        for t in [1_704_110_400, 1_719_835_200] {
            let out = std::process::Command::new("date")
                .args(["-d", &format!("@{t}"), "+%Y:%m:%d %H:%M:%S"])
                .output()
                .unwrap();
            let path = dir.join("photo.jpg");
            std::fs::write(&path, jpeg_taken_at(String::from_utf8(out.stdout).unwrap().trim())).unwrap();
            assert_eq!(taken(&path), Some(on_local_clock(t)));
        }
    }

    #[test]
    fn days_from_civil_matches_known_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        assert_eq!(days_from_civil(2016, 2, 29), 16_860);
        assert_eq!(days_from_civil(1969, 12, 31), -1);
    }

    #[test]
    fn every_day_is_in_its_year_and_month() {
        for (y, m) in (1899..2101).flat_map(|y| (1..=12).map(move |m| (y, m))) {
            let first = days_from_civil(y, m, 1) * 86_400;
            assert_eq!(year_and_month(first), (y, m as u32));
            let before = if m == 1 { (y - 1, 12) } else { (y, m as u32 - 1) };
            assert_eq!(year_and_month(first - 1), before);
        }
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
        let dir = crate::test_dir::TempDir::new("date-fallback");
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
    }

    /// A TIFF, also one with a RAW file's own mark, and a CR3 say what the
    /// Exif reader finds in the same directories of a plain whole file.
    #[test]
    fn a_raw_file_says_when_and_with_what_it_was_taken() {
        let temp = crate::test_dir::TempDir::new("raw-exif");
        let path = temp.join("file.orf");
        let text = |tag, k: u32, len| (tag, 2, len, u32::MAX - k);
        let blobs = [
            vec![0x77; 2 << 20],
            b"2016:02:03 10:33:36\0".to_vec(),
            b"OLYMPUS\0".to_vec(),
            b"E-M10\0".to_vec(),
            [28u32.to_le_bytes(), 10u32.to_le_bytes()].concat(),
        ];
        let main = [text(0x010F, 2, 8), text(0x0110, 3, 6), (0x8769, 4, 1, u32::MAX - 100)];
        // The last one points to a directory of its own, as most cameras
        // write it. Its place in the file means nothing outside it.
        let interop = (0xA005, 4, 1, 1 << 20);
        let sub = vec![(0x829D, 5, 1, u32::MAX - 4), (0x8827, 3, 1, 200), text(0x9003, 1, 20), interop];
        let data = crate::formats::tests::tiff(&main, &[sub], &blobs);
        let want = Info {
            camera: Some("OLYMPUS E-M10".into()),
            exposure: Some("f/2.8 · ISO 200".into()),
            taken: Some("2016-02-03 10:33".into()),
            ..Info::default()
        };
        let mut orf = data.clone();
        orf[2..4].copy_from_slice(b"RO");
        for file in [&data, &orf] {
            std::fs::write(&path, file).unwrap();
            assert_eq!(info(&path), want);
            assert_eq!(taken(&path), Some(days_from_civil(2016, 2, 3) * 86_400 + 10 * 3600 + 33 * 60 + 36));
        }
        // Cut anywhere, it never panics.
        for n in [0, 3, 8, 20, 60, 100, 200] {
            std::fs::write(&path, &orf[..n]).unwrap();
            let _ = (info(&path), taken(&path));
        }

        // A CR3 keeps the two directories in boxes.
        let boxed = |name: &[u8], inside: &[u8]| [&(inside.len() as u32 + 8).to_be_bytes()[..], name, inside].concat();
        let first = crate::formats::tests::tiff(
            &[text(0x010F, 0, 6), text(0x0110, 1, 7)],
            &[],
            &[b"Canon\0".to_vec(), b"EOS R6\0".to_vec()],
        );
        let second = crate::formats::tests::tiff(&[text(0x9003, 0, 20)], &[], &[b"2021:05:12 12:16:33\0".to_vec()]);
        let canon = [&[7; 16][..], &boxed(b"CNCV", b"x"), &boxed(b"CMT1", &first), &boxed(b"CMT2", &second)].concat();
        let cr3 =
            [boxed(b"ftyp", b"crx \0\0\0\x01"), boxed(b"moov", &boxed(b"uuid", &canon)), boxed(b"mdat", &[1; 99])]
                .concat();
        std::fs::write(&path, &cr3).unwrap();
        let got = info(&path);
        assert_eq!((got.camera.as_deref(), got.taken.as_deref()), (Some("Canon EOS R6"), Some("2021-05-12 12:16")));
        for n in (0..cr3.len()).step_by(7) {
            std::fs::write(&path, &cr3[..n]).unwrap();
            let _ = info(&path);
        }
    }

    #[test]
    fn reads_the_date_a_photo_was_taken() {
        let dir = crate::test_dir::TempDir::new("exif");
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
    }

    #[test]
    fn reads_capture_date_after_stray_bytes_between_jpeg_segments() {
        let mut jpeg = jpeg_taken_at("2016:02:03 10:33:36");
        // A complete APP2 segment, then stray bytes before the dated APP1.
        jpeg.splice(2..2, [0xFF, 0xE2, 0x00, 0x02, 0x12, 0x34]);
        image::load_from_memory(&jpeg).expect("the JPEG still displays");
        let old = Reader::new().read_from_container(&mut std::io::Cursor::new(&jpeg)).unwrap();
        assert_eq!(capture_datetime(&old).unwrap().year, 2016);
        let temp = crate::test_dir::TempDir::new("exif-stray");
        let path = temp.join("file.jpg");
        std::fs::write(&path, &jpeg).unwrap();
        let date = taken(&path);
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
        assert_eq!(exif(&later), Some(block));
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
