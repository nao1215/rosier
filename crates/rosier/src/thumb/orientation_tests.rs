use super::*;
use crate::library::tests::entry;
use rosier_media::orient;
use rosier_media::picture::{
    DecodeFor, Gate, MAX_DECODED_BYTES, decode_first, decode_generic, decode_image, decode_still_data, header_shape,
};
use rosier_media::resize::fit;

#[test]
fn tiled_planar_tiff_is_unreadable_instead_of_a_panic() {
    let dir = cache_root().join("planar-tiff");
    fs::create_dir_all(&dir).unwrap();
    for bits in [8, 16] {
        let data = rosier_media::test_tiff::tiled_planar(bits);
        let path = dir.join(format!("{bits}.tif"));
        fs::write(&path, &data).unwrap();
        // The generated fixture exercises the actual upstream assertion.
        let error = rosier_media::decoder::guard(&path, || decode_generic(&data, None)).err().unwrap();
        assert!(error.is::<rosier_media::decoder::DecoderPanic>(), "{error}");
        let e = entry(1, path.to_str().unwrap(), Kind::Image, data.len() as u64, 1);
        for decode in [decode_image, decode_first] {
            let error = decode(&e, 9).err().expect("an unreadable file, not a crash");
            assert!(error.is::<rosier_media::decoder::DecoderPanic>(), "{error}");
        }
        assert!(make(&e, 9).is_err());
        // A page inside a book is unreadable the same way, and the
        // archive stays usable for its other pages.
        let book = dir.join(format!("{bits}.cbz"));
        rosier_media::book::tests::zip_of(&book, &[("page.tif", &data), ("next.txt", b"still readable")]);
        let page = entry(2, book.join("page.tif").to_str().unwrap(), Kind::Image, 0, 0);
        assert!(decode_image(&page, 9).err().unwrap().is::<rosier_media::decoder::DecoderPanic>());
        assert_eq!(rosier_media::book::read(&book.join("next.txt")).unwrap(), b"still readable");
    }
}

#[test]
fn characterization_viewer_and_square_keep_distinct_decode_sizes() {
    let dir = rosier_media::test_dir::TempDir::new("decode-sizes");
    fs::create_dir_all(&dir).unwrap();
    for (w, h) in [(80, 40), (40, 80)] {
        for ext in ["jpg", "png"] {
            let path = dir.join(format!("{w}x{h}.{ext}"));
            image::RgbImage::new(w, h).save(&path).unwrap();
            let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
            let d = decode_image(&e, 17).unwrap();
            assert_eq!(d.full, (w, h));
            assert_eq!((d.image.width, d.image.height), if w > h { (17, 9) } else { (9, 17) });
            assert!(d.frames.is_empty() && !d.more);
            let b = decode_for_square(&e, 17).unwrap();
            // A PNG is shrunk while read (rosier_media::pngscale), as a JPEG is
            // decoded at a smaller scale.
            let expected = if w > h { (40, 20) } else { (20, 40) };
            assert_eq!((b.width, b.height), expected, "{ext}: {w}x{h}");
            let small = decode_image(&e, 100).unwrap();
            assert_eq!((small.image.width, small.image.height), (w, h));
            let square = generate(&e, 17).unwrap();
            assert_eq!((square.width, square.height), (17, 17));
        }
    }
}

#[test]
fn characterization_malformed_jpeg_falls_back_to_generic() {
    let dir = rosier_media::test_dir::TempDir::new("jpeg-fallback");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("broken.jpg");
    let mut data = rosier_media::formats::tests::jpeg(80, 40);
    // Stray bytes after the first segment: TurboJPEG's header
    // warning rejects the fast path, but the generic decoder can read it.
    let next = 4 + u16::from_be_bytes([data[4], data[5]]) as usize;
    data.splice(next..next, [0x12, 0x34]);
    assert!(turbo::dimensions(&data).is_err());
    let expected = decode_generic(&data, None).unwrap();
    fs::write(&path, &data).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    let b = decode_for_square(&e, 17).unwrap();
    assert_eq!((b.width, b.height), (80, 40));
    assert_eq!(b.pixels, expected.pixels);
    let d = decode_image(&e, 17).unwrap();
    assert_eq!(d.full, (80, 40));
    assert_eq!((d.image.width, d.image.height), (17, 9));
    assert_eq!(d.image.pixels, fit(expected, 17).unwrap().pixels);
}

#[test]
fn regression_still_webp_is_upright_in_viewer_and_thumbnail() {
    use image::ImageEncoder;
    let dir = rosier_media::test_dir::TempDir::new("webp-orient");
    let path = dir.join("portrait.webp");
    let img = image::RgbImage::from_fn(64, 32, |x, _| image::Rgb([if x < 32 { 0 } else { 255 }; 3]));
    let exif = rosier_media::orient::tests::exif_jpeg(6, true);
    let start = exif.windows(6).position(|p| p == b"Exif\0\0").unwrap() + 6;
    let mut data = Vec::new();
    let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(&mut data);
    encoder.set_exif_metadata(exif[start..exif.len() - 6].to_vec()).unwrap();
    encoder.write_image(img.as_raw(), 64, 32, image::ExtendedColorType::Rgb8).unwrap();
    std::fs::write(&path, data).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    let d = decode_image(&e, 64).unwrap();
    assert_eq!(d.full, (32, 64));
    assert_eq!((d.image.width, d.image.height), (32, 64));
    for b in [d.image, generate(&e, 16).unwrap()] {
        assert!(b.pixels[..b.width as usize * 4].as_chunks::<4>().0.iter().all(|p| p[0] < 60));
        assert!(b.pixels[b.pixels.len() - b.width as usize * 4..].as_chunks::<4>().0.iter().all(|p| p[0] > 190));
    }
}

/// A still WebP waits for room in the heavy gate as other pictures do. A
/// lossless one, a common way to keep comic pages, holds its whole picture
/// while it decodes, however small the thumbnail.
#[test]
fn a_webp_waits_for_room_in_the_heavy_gate() {
    use image::ImageEncoder;
    let img = image::RgbImage::from_fn(64, 32, |x, _| image::Rgb([x as u8; 3]));
    let mut data = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut data)
        .write_image(img.as_raw(), 64, 32, image::ExtendedColorType::Rgb8)
        .unwrap();
    let e = entry(1, "/p/page.webp", Kind::Image, 1, 1);
    let before = Gate::entered_here();
    let d = decode_still_data(&e, DecodeFor::Square(16), &data).unwrap();
    assert_eq!(d.full, (64, 32));
    assert_eq!(Gate::entered_here(), before + 1, "through the gate once");
}

#[test]
fn regression_raw_full_size_survives_reduced_decode() {
    let dir = rosier_media::test_dir::TempDir::new("raw-size");
    let path = dir.join("portrait.nef");
    let b = Bgra { width: 800, height: 400, pixels: vec![255; 800 * 400 * 4] };
    let jpeg = turbo::encode(&b, 90).unwrap();
    let raw = rosier_media::formats::tests::tiff(
        &[(0x0112, 3, 1, 6), (0x0201, 4, 1, u32::MAX), (0x0202, 4, 1, jpeg.len() as u32)],
        &[],
        &[jpeg],
    );
    std::fs::write(&path, raw).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    for long in [100, 200, 800] {
        let d = decode_image(&e, long).unwrap();
        assert_eq!(d.full, (400, 800), "decode at {long}");
        assert_eq!((d.image.width, d.image.height), (long / 2, long));
    }
}

/// A real JPEG, `w`x`h`, carrying EXIF orientation `o`.
fn rotated_jpeg(path: &Path, w: u32, h: u32, o: u16) {
    let img = image::RgbImage::from_fn(w, h, |x, _| image::Rgb([if x < w / 2 { 0 } else { 255 }; 3]));
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
    let exif = rosier_media::orient::tests::exif_jpeg(o, true);
    // Splice the EXIF segment (after its fake SOI and APP0) in after SOI.
    let app1 = exif.windows(2).position(|p| p == [0xFF, 0xE1]).unwrap();
    let sos = exif.windows(2).position(|p| p == [0xFF, 0xDA]).unwrap();
    let mut out = jpeg[..2].to_vec();
    out.extend(&exif[app1..sos]);
    out.extend(&jpeg[2..]);
    std::fs::write(path, out).unwrap();
}

#[test]
fn portrait_photos_stand_upright_in_the_viewer_and_the_grid() {
    let dir = rosier_media::test_dir::TempDir::new("orient");
    let path = dir.join("phone.jpg");
    // Stored 64x32 landscape, tagged "turn 90° clockwise".
    rotated_jpeg(&path, 64, 32, 6);
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    let d = decode_image(&e, 1000).unwrap();
    assert_eq!((d.image.width, d.image.height), (32, 64));
    assert_eq!(d.full, (32, 64));
    // The left half (black) is now on top.
    assert!(d.image.pixels[0] < 60);
    assert!(d.image.pixels[d.image.pixels.len() - 4] > 190);
    let t = generate(&e, 16).unwrap();
    assert_eq!((t.width, t.height), (16, 16));
    // The justified grid reads it standing too, from the header alone,
    // and its whole-picture thumbnail stands.
    assert_eq!(header_shape(&e), Some((32, 64)));
    let t = generate(&e, 16 | WHOLE).unwrap();
    assert_eq!((t.width, t.height), (8, 16));
    let png = dir.join("wide.png");
    image::RgbImage::new(90, 30).save(&png).unwrap();
    assert_eq!(header_shape(&entry(2, png.to_str().unwrap(), Kind::Image, 1, 1)), Some((90, 30)));
    // A PNG whose eXIf chunk says "turn 90°": read standing.
    let turned_png = dir.join("turned.png");
    std::fs::write(&turned_png, rosier_media::orient::tests::turned_png(90, 30)).unwrap();
    assert_eq!(header_shape(&entry(4, turned_png.to_str().unwrap(), Kind::Image, 1, 1)), Some((30, 90)));
    // TIFF may carry its own orientation: left to its thumbnail.
    let tif = dir.join("wide.tif");
    image::RgbImage::new(90, 30).save(&tif).unwrap();
    assert_eq!(header_shape(&entry(3, tif.to_str().unwrap(), Kind::Image, 1, 1)), None);
}

#[test]
fn avif_and_heic_decode_through_libmpv() {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    for name in ["still.avif", "still.heic"] {
        let path = fixtures.join(name);
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        assert!(e.decoded_by_mpv(), "{name}");
        match decode_image(&e, 48) {
            Ok(d) => {
                assert_eq!((d.image.width, d.image.height, d.full), (48, 32, (96, 64)), "{name}");
                let t = generate(&e, 16).unwrap();
                assert_eq!((t.width, t.height), (16, 16), "{name}");
            }
            // HEIF arrived in FFmpeg 7; an older libmpv cannot read it,
            // and the tile shows as unreadable.
            Err(err) if name == "still.heic" => eprintln!("{name}: {err:#} (older FFmpeg)"),
            Err(err) => panic!("{name}: {err:#}"),
        }
    }
}

#[test]
fn netpbm_pictures_decode_by_their_first_bytes() {
    let dir = rosier_media::test_dir::TempDir::new("netpbm");
    fs::create_dir_all(&dir).unwrap();
    let pam = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
    let files: [(&str, Vec<u8>, [u8; 3]); 5] = [
        // Red then blue; BGRA comes back, so the first pixel is [0, 0, 255].
        ("red.ppm", [&b"P6\n2 1\n255\n"[..], &[255, 0, 0, 0, 0, 255]].concat(), [0, 0, 255]),
        // 16 bits a sample: half of 65535 is about 128.
        ("grey.pgm", [&b"P5\n2 1\n65535\n"[..], &[0x80, 0x00, 0x80, 0x00]].concat(), [128, 128, 128]),
        // Plain text, 1 is black.
        ("ink.pbm", b"P1\n2 1\n1 0\n".to_vec(), [0, 0, 0]),
        // Any of them may be named .pnm.
        ("any.pnm", [&b"P6\n2 1\n255\n"[..], &[0, 255, 0, 0, 255, 0]].concat(), [0, 255, 0]),
        ("solid.pam", [&pam[..], &[0, 0, 255, 255, 0, 0, 255, 255]].concat(), [255, 0, 0]),
    ];
    for (name, bytes, first) in files {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        assert_eq!(rosier_media::media::kind_of(&path), Some(Kind::Image), "{name}");
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        assert!(!e.decoded_by_mpv(), "{name}");
        let d = decode_image(&e, 100).unwrap();
        assert_eq!(d.full, (2, 1), "{name}");
        assert_eq!(d.image.pixels[..3], first, "{name}");
    }
}

/// A 4x4 DDS of one DXT1 block, every pixel the 5:6:5 colour `c`.
fn dxt1_dds(c: u16) -> Vec<u8> {
    let mut h = Vec::new();
    h.extend(b"DDS ");
    // DDS_HEADER, 124 bytes. Flags CAPS, HEIGHT, WIDTH, PIXELFORMAT and
    // LINEARSIZE. The linear size is 8 bytes, the one block.
    for v in [124u32, 0x1007 | 0x80000, 4, 4, 8, 0, 0] {
        h.extend(v.to_le_bytes());
    }
    h.extend([0u8; 44]);
    // DDS_PIXELFORMAT is 32 bytes, with FOURCC, "DXT1" and no masks.
    h.extend(32u32.to_le_bytes());
    h.extend(4u32.to_le_bytes());
    h.extend(b"DXT1");
    h.extend([0u8; 20]);
    // Caps TEXTURE, then caps 2 to 4 and the reserved word.
    h.extend(0x1000u32.to_le_bytes());
    h.extend([0u8; 16]);
    // The block has both ends `c` and every index 0.
    h.extend(c.to_le_bytes());
    h.extend(c.to_le_bytes());
    h.extend([0u8; 4]);
    h
}

#[test]
fn tga_ico_qoi_and_dds_pictures_decode() {
    use image::{ImageFormat, Rgba, RgbaImage};
    let dir = rosier_media::test_dir::TempDir::new("more-formats");
    fs::create_dir_all(&dir).unwrap();
    // Red then blue, 2 x 1. BGRA comes back, so the first pixel is [0, 0, 255].
    let mut two = RgbaImage::new(2, 1);
    two.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    two.put_pixel(1, 0, Rgba([0, 0, 255, 255]));
    let encoded = |f: ImageFormat| {
        let mut out = std::io::Cursor::new(Vec::new());
        two.write_to(&mut out, f).unwrap();
        out.into_inner()
    };
    let files = [
        // TGA has no signature, so only its name says what it is.
        ("red.tga", encoded(ImageFormat::Tga), (2, 1)),
        ("red.ico", encoded(ImageFormat::Ico), (2, 1)),
        ("red.qoi", encoded(ImageFormat::Qoi), (2, 1)),
        ("red.dds", dxt1_dds(0xF800), (4, 4)),
    ];
    for (name, bytes, size) in files {
        let path = dir.join(name);
        fs::write(&path, bytes).unwrap();
        assert_eq!(rosier_media::media::kind_of(&path), Some(Kind::Image), "{name}");
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        assert!(!e.decoded_by_mpv(), "{name}");
        let d = decode_image(&e, 100).unwrap();
        assert_eq!(d.full, size, "{name}");
        assert_eq!(d.image.pixels[..3], [0, 0, 255], "{name}");
    }
}

#[test]
fn a_picture_too_large_to_decode_is_refused_before_its_pixels() {
    // A Radiance HDR header of 20,000 x 20,000 and no pixels. 4.8 GB of
    // floats were asked for before the read failed.
    let data = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 20000 +X 20000\n".to_vec();
    let err = decode_generic(&data, Some("hdr")).err().unwrap().to_string();
    assert!(err.contains("too large"), "{err}");
}

#[test]
fn exr_hdr_and_jpeg_2000_pictures_decode() {
    let lib = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/screens/rasters/lib");
    // A ramp from 0 to 4 times white. The left edge is black, the right
    // white, and the middle (2) neither clipped nor black.
    let ramp = decode_image(&entry(1, lib.join("e-ramp.exr").to_str().unwrap(), Kind::Image, 1, 1), 1000).unwrap();
    assert_eq!(ramp.full, (160, 120));
    // Blue, the first of BGRA, and red.
    let px = |b: &Bgra, x: u32, y: u32| b.pixels[((y * b.width + x) * 4) as usize];
    let red = |b: &Bgra, x: u32, y: u32| b.pixels[((y * b.width + x) * 4 + 2) as usize];
    assert_eq!(px(&ramp.image, 0, 60), 0);
    assert_eq!(px(&ramp.image, 159, 60), 255);
    let mid = px(&ramp.image, 80, 60);
    assert!(mid > 150 && mid < 255, "{mid}");
    // A dim sky under a sun 30 times white. The sun is white, and the
    // sky is not darkened to nothing by it.
    let sun = decode_image(&entry(2, lib.join("f-sun.hdr").to_str().unwrap(), Kind::Image, 1, 1), 1000).unwrap();
    assert_eq!(sun.full, (160, 120));
    assert_eq!(red(&sun.image, 110, 40), 255);
    assert!(px(&sun.image, 20, 110) > 60, "{}", px(&sun.image, 20, 110));
    // Red, yellow, green and blue bars, BGRA.
    let path = lib.join("g-bars.jp2");
    assert_eq!(rosier_media::media::kind_of(&path), Some(Kind::Image));
    let bars = decode_image(&entry(3, path.to_str().unwrap(), Kind::Image, 1, 1), 1000).unwrap();
    assert_eq!(bars.full, (160, 120));
    let at = |x: u32| &bars.image.pixels[((60 * 160 + x) * 4) as usize..][..3];
    assert_eq!(at(10), [50, 60, 220]);
    assert_eq!(at(150), [220, 90, 40]);
    for name in ["e-ramp.exr", "f-sun.hdr"] {
        let e = entry(4, lib.join(name).to_str().unwrap(), Kind::Image, 1, 1);
        assert_eq!(header_shape(&e), Some((160, 120)), "{name}");
    }
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    for name in ["still.jxl", "still.avif", "still.heic"] {
        let e = entry(5, fixtures.join(name).to_str().unwrap(), Kind::Image, 1, 1);
        assert_eq!(header_shape(&e), Some((96, 64)), "{name}");
    }
}

/// JPEG XL decodes without libmpv, whose FFmpeg may not read it
/// (Homebrew's).
#[test]
fn jpeg_xl_decodes_without_libmpv() {
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    let e = entry(1, fixtures.join("still.jxl").to_str().unwrap(), Kind::Image, 1, 1);
    assert!(!e.decoded_by_mpv());
    let d = decode_image(&e, 48).unwrap();
    assert_eq!((d.image.width, d.image.height, d.full), (48, 32, (96, 64)));
    let t = generate(&e, 16).unwrap();
    assert_eq!((t.width, t.height), (16, 16));
    // Lossless grays from 0 to 255 come back as they are. libmpv made the
    // dark ones up to 14 lighter.
    let ramp =
        rosier_media::jxl::decode(&fs::read(fixtures.join("gray_ramp.jxl")).unwrap(), 1, MAX_DECODED_BYTES).unwrap();
    assert!((0u8..=255).zip(ramp.pixels.as_chunks::<4>().0).all(|(v, p)| *p == [v, v, v, 255]));
    assert!(rosier_media::jxl::decode(&fs::read(&e.path).unwrap(), 1, 1000).is_err(), "too large");
    // PQ: the ramp keeps its steps, with little of it white.
    let hdr =
        rosier_media::jxl::decode(&fs::read(fixtures.join("hdr_ramp.jxl")).unwrap(), 4, MAX_DECODED_BYTES).unwrap();
    let row = &hdr.pixels[hdr.pixels.len() / 2..][..hdr.width as usize * 4];
    let white = row.as_chunks::<4>().0.iter().filter(|p| p[1] >= 250).count();
    assert!(white * 100 < hdr.width as usize * 20, "{white} of {} white", hdr.width);
}

/// AVIF and JPEG XL pages come out of a book as the same files do on
/// their own, for the viewer, a tile and half of a page.
#[test]
fn pages_of_a_book_decode_through_libmpv() {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    let dir = rosier_media::test_dir::TempDir::new("book-mpv");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("b.cbz");
    let (avif, jxl) = (fs::read(fixtures.join("still.avif")).unwrap(), fs::read(fixtures.join("still.jxl")).unwrap());
    rosier_media::book::tests::zip_of(&path, &[("1.avif", &avif), ("2.JXL", &jxl), ("3.avif", b"broken")]);
    let book = entry(1, path.to_str().unwrap(), Kind::Book, 1, 1);
    let names = rosier_media::book::pages(&path).unwrap();
    assert_eq!(names, ["1.avif", "2.JXL", "3.avif"]);
    for (name, alone) in [("1.avif", "still.avif"), ("2.JXL", "still.jxl")] {
        let page = decode_image(&rosier_media::book::page_entry(&book, name), 4000).unwrap();
        let file = entry(1, fixtures.join(alone).to_str().unwrap(), Kind::Image, 1, 1);
        let file = decode_image(&file, 4000).unwrap();
        assert!(page.full == file.full && page.image.pixels == file.image.pixels, "{name}");
        let half = decode_image(&rosier_media::book::page_entry(&book, &format!("#left/{name}")), 4000).unwrap();
        let (w, across) = (page.image.width as usize, page.full.0.div_ceil(2));
        assert_eq!((half.full, half.image.width), ((across, page.full.1), across), "{name}");
        let left = page.image.pixels.chunks_exact(w * 4).flat_map(|row| &row[..across as usize * 4]);
        assert!(half.image.pixels.iter().eq(left), "{name}: the left columns");
    }
    assert!(decode_image(&rosier_media::book::page_entry(&book, "3.avif"), 100).is_err());
    assert_eq!(generate(&book, 32).unwrap().width, 32, "the cover on its tile");
}

#[test]
fn pfm_pictures_decode_through_libmpv() {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = rosier_media::test_dir::TempDir::new("pfm");
    fs::create_dir_all(&dir).unwrap();
    // Colour, 4 x 2, little endian (a negative scale), every sample 0.5.
    let mut bytes = b"PF\n4 2\n-1.0\n".to_vec();
    for _ in 0..4 * 2 * 3 {
        bytes.extend(0.5f32.to_le_bytes());
    }
    let path = dir.join("half.pfm");
    fs::write(&path, bytes).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    assert!(e.decoded_by_mpv());
    let d = decode_image(&e, 100).unwrap();
    assert_eq!(d.full, (4, 2));
}

/// How far `b` is from the reference picture tests/fixtures/still.png,
/// as the mean difference per channel (0 to 255).
fn off_reference(b: &Bgra) -> f64 {
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    let want = decode_generic(&std::fs::read(fixtures.join("still.png")).unwrap(), None).unwrap();
    assert_eq!((b.width, b.height), (want.width, want.height));
    let sum: u64 = b
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(want.pixels.as_chunks::<4>().0)
        .map(|(p, q)| (0..3).map(|c| u64::from(p[c].abs_diff(q[c]))).sum::<u64>())
        .sum();
    sum as f64 / f64::from(b.width * b.height * 3)
}

#[test]
fn svg_psd_and_raw_previews_match_the_reference_picture() {
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    // A raw file around a JPEG of the reference, turned a quarter by
    // the raw file's orientation tag (as cameras record portraits).
    let dir = rosier_media::test_dir::TempDir::new("formats");
    let reference = decode_generic(&std::fs::read(fixtures.join("still.png")).unwrap(), None).unwrap();
    let turned = orient::apply(reference, 8);
    let jpeg = turbo::encode(&turned, 95).unwrap();
    let raw = rosier_media::formats::tests::tiff(
        &[(0x0112, 3, 1, 6), (0x0201, 4, 1, u32::MAX), (0x0202, 4, 1, jpeg.len() as u32)],
        &[],
        &[jpeg],
    );
    std::fs::write(dir.join("still.nef"), raw).unwrap();
    let cases = [(fixtures.join("still.svg"), 1.0), (fixtures.join("still.psd"), 0.0), (dir.join("still.nef"), 3.0)];
    for (path, tolerance) in cases {
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        let d = decode_image(&e, 96).unwrap_or_else(|err| panic!("{}: {err:#}", path.display()));
        assert_eq!(d.full, (96, 64), "{}", path.display());
        let off = off_reference(&d.image);
        assert!(off <= tolerance, "{}: {off:.2} off the reference", path.display());
        let t = generate(&e, 16).unwrap();
        assert_eq!((t.width, t.height), (16, 16), "{}", path.display());
    }
}

/// A Krita file shows its flattened picture.
#[test]
fn a_krita_file_shows_its_flattened_picture() {
    let dir = rosier_media::test_dir::TempDir::new("krita");
    let png = include_bytes!("../../../../tests/fixtures/still.png");
    let kra = dir.join("still.kra");
    rosier_media::book::tests::zip_of(&kra, &[("mimetype", b"application/x-krita"), ("mergedimage.png", png)]);
    let e = entry(1, kra.to_str().unwrap(), Kind::Image, 1, 1);
    let d = decode_image(&e, 96).unwrap();
    assert_eq!((d.full, off_reference(&d.image)), ((96, 64), 0.0));
    assert_eq!(generate(&e, 16).unwrap().width, 16);
    assert_eq!(header_shape(&e), Some((96, 64)));
}

#[test]
fn animated_gifs_keep_every_frame() {
    let dir = rosier_media::test_dir::TempDir::new("anim");
    let path = dir.join("loop.gif");
    std::fs::write(&path, rosier_media::anim::tests::gif(4, 60, 30, 8)).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    let d = decode_image(&e, 30).unwrap();
    assert_eq!((d.frames.len(), d.full), (4, (60, 30)));
    assert_eq!((d.image.width, d.image.height), (30, 15), "the first frame stands for it");
    // The grid shows the first frame.
    assert_eq!(generate(&e, 16).unwrap().width, 16);
}

#[test]
fn other_formats_decode_upright_too() {
    let dir = rosier_media::test_dir::TempDir::new("orient-png");
    let path = dir.join("plain.png");
    image::RgbImage::new(40, 20).save(&path).unwrap();
    let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
    let d = decode_image(&e, 10).unwrap();
    assert_eq!((d.image.width, d.image.height, d.full), (10, 5, (40, 20)));
}
