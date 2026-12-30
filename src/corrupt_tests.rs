//! Broken pictures, made from good ones by fixed rules, which are cut short,
//! have bytes flipped, sizes overwritten or garbage appended.
//!
//! Every decode path the viewer and the thumbnails use must give a picture or
//! an error for each, in bounded time, without a panic. A crash in a C decoder
//! (libjpeg-turbo, libwebp, libmpv) takes the whole test binary down, which
//! fails CI too.
//!
//! The rules come from a one-off run over public decoder test suites (PngSuite,
//! Pillow, image-rs, libavif, libheif, libjpeg-turbo, libwebp, libtiff).
//! Truncated and bit-flipped files were most of what they hold.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::library::tests::entry;
use crate::media::Kind;
use crate::pixels::Bgra;
use crate::thumb;

/// Slower than this for one broken file means a decoder loops or reads a
/// made-up size. A good file of the same kind decodes in milliseconds.
///
/// The time includes the wait for the decode gate, which the other tests share
/// and which lets decodes in the order they came. On a 4-CPU runner a 232 KB
/// EXR that decodes in 6 ms took 14 s behind them (2026-12-22), so the limit
/// leaves room for that and still catches a decoder that loops.
const LIMIT: Duration = Duration::from_secs(30);

/// A picture with edges and gradients, so every encoder writes real data.
fn picture(w: u32, h: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, y| {
        let edge = if (x / 8 + y / 8) % 2 == 0 { 40 } else { 0 };
        image::Rgba([(x * 255 / w) as u8, (y * 255 / h) as u8, 120 + edge, 200 + (x % 56) as u8])
    })
}

fn encoded(format: image::ImageFormat) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    let img = image::DynamicImage::ImageRgba8(picture(67, 45));
    let img = match format {
        // These formats have no alpha in the encoder image uses.
        image::ImageFormat::Bmp | image::ImageFormat::Jpeg => image::DynamicImage::ImageRgb8(img.into_rgb8()),
        _ => img,
    };
    img.write_to(&mut out, format).unwrap();
    out.into_inner()
}

/// An animated GIF of three frames.
fn animated_gif() -> Vec<u8> {
    use image::codecs::gif::{GifEncoder, Repeat};
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut out);
        enc.set_repeat(Repeat::Infinite).unwrap();
        for k in 0..3 {
            let mut img = picture(40, 30);
            img.put_pixel(k * 5, k * 3, image::Rgba([255, 0, 0, 255]));
            enc.encode_frame(image::Frame::new(img)).unwrap();
        }
    }
    out
}

/// The good pictures, by file name, which are generated ones and the fixtures.
fn seeds() -> Vec<(String, Vec<u8>)> {
    let jpeg = {
        let img = picture(67, 45);
        crate::turbo::encode(&Bgra::from_rgba(67, 45, img.into_raw()), 85).unwrap()
    };
    // Raw files around that JPEG, as RAF names it in its header, RW2 in tag
    // 0x002E, and CR3 not at all (found by looking through the file).
    let raf = {
        let mut f = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        f.resize(100, 0);
        f[84..88].copy_from_slice(&100u32.to_be_bytes());
        f[88..92].copy_from_slice(&(jpeg.len() as u32).to_be_bytes());
        f.extend_from_slice(&jpeg);
        f
    };
    let rw2 = {
        let mut f =
            crate::formats::tests::tiff(&[(0x002E, 7, jpeg.len() as u32, u32::MAX)], &[], std::slice::from_ref(&jpeg));
        f[2..4].copy_from_slice(b"U\0");
        f
    };
    let cr3 = [b"\0\0\0\x18ftypcrx ".as_slice(), &[0; 8], &jpeg, &[0; 16]].concat();
    let mut seeds = vec![
        ("raf.raf".to_string(), raf),
        ("rw2.rw2".to_string(), rw2),
        ("cr3.cr3".to_string(), cr3),
        ("png.png".to_string(), encoded(image::ImageFormat::Png)),
        ("gif.gif".to_string(), animated_gif()),
        ("webp.webp".to_string(), encoded(image::ImageFormat::WebP)),
        ("bmp.bmp".to_string(), encoded(image::ImageFormat::Bmp)),
        ("tiff.tif".to_string(), encoded(image::ImageFormat::Tiff)),
        ("jpeg.jpg".to_string(), jpeg),
        ("tga.tga".to_string(), encoded(image::ImageFormat::Tga)),
        ("ico.ico".to_string(), encoded(image::ImageFormat::Ico)),
        ("qoi.qoi".to_string(), encoded(image::ImageFormat::Qoi)),
    ];
    // DDS, OpenEXR, Radiance HDR and JPEG 2000 as the rasters screen spec
    // opens them (tests/screens/rasters/make.py).
    let rasters = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens/rasters/lib");
    for name in ["d-squares.dds", "e-ramp.exr", "f-sun.hdr", "g-bars.jp2"] {
        seeds.push((name.to_string(), std::fs::read(rasters.join(name)).unwrap()));
    }
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut names = vec!["still.png", "still.psd", "still.svg"];
    if crate::mpv::can_load() {
        names.extend(["still.avif", "still.heic", "still.jxl", "heif/color_grid_alpha_grid_tile_shared_in_dimg.avif"]);
    } else {
        eprintln!("libmpv not found: AVIF, HEIC and JPEG XL skipped");
    }
    for name in names {
        seeds.push((name.replace('/', "-"), std::fs::read(fixtures.join(name)).unwrap()));
    }
    seeds
}

/// A small fixed pseudo-random sequence, so every run breaks the same bytes.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

/// The broken variants of `data`, each with a short name for the report.
/// libmpv decodes are slower, so they get fewer flipped variants.
fn variants(data: &[u8], flips: u64) -> Vec<(String, Vec<u8>)> {
    let n = data.len();
    let mut out = Vec::new();
    // Cut short anywhere, including inside the header.
    for cut in [0, 1, 8, 16, 33, 64] {
        if cut < n {
            out.push((format!("cut{cut}"), data[..cut].to_vec()));
        }
    }
    for k in 1..8 {
        out.push((format!("cut{k}of8"), data[..n * k / 8].to_vec()));
    }
    out.push(("cut-last".into(), data[..n - 1].to_vec()));
    // A few bytes changed, more often in the header where sizes and
    // offsets are read.
    let mut rng = Lcg(n as u64);
    for v in 0..flips {
        let mut d = data.to_vec();
        for _ in 0..1 + v % 6 {
            let reach = if rng.next().is_multiple_of(2) { n.min(96) } else { n };
            let at = rng.next() as usize % reach;
            d[at] ^= 1 << (rng.next() % 8);
        }
        out.push((format!("flip{v}"), d));
    }
    // Header words overwritten with the largest and smallest values: where
    // the width, height, chunk lengths or offsets usually sit.
    for (start, fill) in [(4, 0xFF), (12, 0xFF), (16, 0xFF), (16, 0x00), (20, 0x7F)] {
        if start + 8 <= n {
            let mut d = data.to_vec();
            d[start..start + 8].fill(fill);
            out.push((format!("fill{start}-{fill:02x}"), d));
        }
    }
    // A run zeroed in the middle, the second half repeated, garbage after
    // the end.
    let mut zeroed = data.to_vec();
    zeroed[n / 3..(n / 3 + 64).min(n)].fill(0);
    out.push(("zeroed".into(), zeroed));
    let mut doubled = data.to_vec();
    doubled.extend_from_slice(&data[n / 2..]);
    out.push(("doubled".into(), doubled));
    let mut tail = data.to_vec();
    tail.extend((0..256).map(|i| (i * 37) as u8));
    out.push(("tail".into(), tail));
    out
}

/// Runs every decode path on `path` and returns what went wrong, if anything.
fn check(id: i64, path: &Path) -> Option<String> {
    let e = entry(id, path.to_str().unwrap(), Kind::Image, std::fs::metadata(path).map_or(0, |m| m.len()), 1);
    let panicked = |r: &anyhow::Error| r.downcast_ref::<crate::decoder::DecoderPanic>().map(ToString::to_string);
    // A helper that stops responding is killed after a second, not 15 s.
    crate::mpv::helper::TEST_DEADLINE.set(Some(Duration::from_secs(1)));
    let started = Instant::now();
    let mut problems = Vec::new();
    if let Err(err) = crate::picture::decode_first(&e, 256)
        && let Some(p) = panicked(&err)
    {
        problems.push(format!("viewer first frame: {p}"));
    }
    if let Err(err) = crate::picture::decode_image(&e, 256)
        && let Some(p) = panicked(&err)
    {
        problems.push(format!("viewer: {p}"));
    }
    if let Err(err) = thumb::make(&e, 64)
        && let Some(p) = panicked(&err)
    {
        problems.push(format!("thumbnail: {p}"));
    }
    let took = started.elapsed();
    if took > LIMIT {
        problems.push(format!("took {took:?}"));
    }
    (!problems.is_empty()).then(|| problems.join("; "))
}

#[test]
fn broken_pictures_are_refused_without_a_panic_or_a_hang() {
    let dir: PathBuf = crate::dirs::cache_root().join("corrupt");
    std::fs::create_dir_all(&dir).unwrap();
    let mut files = Vec::new();
    for (name, data) in seeds() {
        let mpv = ["avif", "heic", "jxl"].iter().any(|e| name.ends_with(e));
        let (stem, ext) = name.rsplit_once('.').unwrap();
        for (variant, bytes) in variants(&data, if mpv { 8 } else { 24 }) {
            let path = dir.join(format!("{stem}-{variant}.{ext}"));
            std::fs::write(&path, &bytes).unwrap();
            files.push(path);
        }
    }
    // Hung decoders deliberately occupy these workers until the helper
    // deadline. Keep them off Rayon's global pool, where the pictures of
    // concurrent viewer tests decode.
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    let failures: Vec<String> = pool.install(|| {
        files
            .par_iter()
            .enumerate()
            .filter_map(|(i, path)| check(i as i64 + 1, path).map(|p| format!("{}: {p}", path.display())))
            .collect()
    });
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(failures.is_empty(), "{} of {} broken files:\n{}", failures.len(), files.len(), failures.join("\n"));
}

#[test]
fn the_rules_keep_every_variant_distinct_and_deterministic() {
    let data: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
    let a = variants(&data, 24);
    assert_eq!(a, variants(&data, 24), "the same bytes break the same way every run");
    let mut names: Vec<_> = a.iter().map(|(n, _)| n.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), a.len(), "names are unique, so no file overwrites another");
    assert!(a.iter().all(|(_, d)| d != &data), "every variant differs from the good file");
}

/// A RAR set with one volume broken by the same rules gives no panic and no
/// hang in the walk, opening the book and reading each page it lists.
///
/// The first volume always shows in the library, whatever is wrong with the
/// others, and a page the book lists either reads or gives an error.
#[test]
fn broken_rar_volumes_are_refused_without_a_panic_or_a_hang() {
    let dir: PathBuf = crate::dirs::cache_root().join("corrupt-rar");
    let mut failures = Vec::new();
    let mut cases = 0;
    for format in [rars::ArchiveVersion::Rar50, rars::ArchiveVersion::Rar40] {
        let page = encoded(image::ImageFormat::Png);
        let mut b = rars::Builder::new(format).store(true).volume_size(Some(page.len() * 3 / 2));
        for k in 0..4 {
            b.add_bytes(format!("{k:02}.png").into_bytes(), page.clone(), None, None).unwrap();
        }
        let volumes = b.build_volumes(None).unwrap();
        assert!(volumes.len() >= 3, "{format:?}: {} volumes", volumes.len());
        let names: Vec<String> = (0..volumes.len()).map(|k| format!("set.part{}.rar", k + 1)).collect();
        for broken in 0..volumes.len() {
            for (variant, bytes) in variants(&volumes[broken], 12) {
                cases += 1;
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).unwrap();
                for (k, v) in volumes.iter().enumerate() {
                    std::fs::write(dir.join(&names[k]), if k == broken { &bytes } else { v }).unwrap();
                }
                let case = format!("{format:?} volume {} {variant}", broken + 1);
                let started = Instant::now();
                let first = dir.join(&names[0]);
                let run = std::panic::catch_unwind(|| {
                    let shown: Vec<PathBuf> = crate::media::scan(&dir).entries.into_iter().map(|e| e.path).collect();
                    let mut problems = Vec::new();
                    if !shown.contains(&first) {
                        problems.push(format!("the first volume is not shown: {shown:?}"));
                    }
                    match crate::archive::Archive::open(&first) {
                        Ok(mut a) => {
                            for name in a.names() {
                                let _ = a.read(&name, u64::MAX);
                            }
                            // The first page lies whole in the first volume.
                            if broken > 0 && a.read("00.png", u64::MAX).ok() != Some(page.clone()) {
                                problems.push("the first volume's page does not read".into());
                            }
                        }
                        Err(e) if broken > 0 => problems.push(format!("the book does not open: {e:#}")),
                        Err(_) => {}
                    }
                    let _ = crate::book::pages(&first);
                    problems
                });
                match run {
                    Err(_) => failures.push(format!("{case}: panicked")),
                    Ok(p) if !p.is_empty() => failures.push(format!("{case}: {}", p.join("; "))),
                    Ok(_) => {}
                }
                if started.elapsed() > LIMIT {
                    failures.push(format!("{case}: took {:?}", started.elapsed()));
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(cases > 150, "every volume of both formats is broken each way ({cases} sets)");
    assert!(failures.is_empty(), "{} of {cases} broken sets:\n{}", failures.len(), failures.join("\n"));
}

/// Books of every other kind, broken by the same rules, give no panic (which
/// `decoder::guard` would turn into an error) and no hang.
///
/// Listing the pages, reading each one and making the tile end in a page or an
/// error.
#[test]
fn broken_books_are_refused_without_a_panic_or_a_hang() {
    use crate::book::tests::{pdf_of, sevenz_of, tar_of, zip_of};
    let dir: PathBuf = crate::dirs::cache_root().join("corrupt-books");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let page = encoded(image::ImageFormat::Png);
    let pages: Vec<(String, &[u8])> = (0..3).map(|k| (format!("{k:02}.png"), page.as_slice())).collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), *d)).collect();
    let spine: &[u8] = br#"<package><manifest><item id="b" href="01.png" media-type="image/png"/><item id="a" href="00.png" media-type="image/png"/></manifest><spine><itemref idref="b"/><itemref idref="a"/></spine></package>"#;
    let container: &[u8] = br#"<container><rootfiles><rootfile full-path="c.opf"/></rootfiles></container>"#;
    let epub = [&[("META-INF/container.xml", container), ("c.opf", spine)][..], &files].concat();
    let good = |name: &str, make: &dyn Fn(&Path)| {
        let path = dir.join(name);
        make(&path);
        assert!(!crate::book::pages(&path).unwrap().is_empty(), "{name} opens whole");
        (name.to_string(), std::fs::read(&path).unwrap())
    };
    let seeds = [
        good("a.cbz", &|p| zip_of(p, &files)),
        good("a.cbt", &|p| tar_of(p, &files)),
        good("a.cb7", &|p| sevenz_of(p, &files)),
        good("a.epub", &|p| zip_of(p, &epub)),
        good("a.pdf", &|p| pdf_of(p, 2)),
    ];
    let cases: Vec<(PathBuf, Vec<u8>)> = seeds
        .iter()
        .flat_map(|(name, data)| {
            let (stem, ext) = name.split_once('.').unwrap();
            variants(data, 24).into_iter().map(move |(v, bytes)| (format!("{ext}-{stem}-{v}.{ext}"), bytes))
        })
        .map(|(name, bytes)| (dir.join(name), bytes))
        .collect();
    assert!(cases.len() > 150, "{} broken books", cases.len());
    let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
    let failures: Vec<String> = pool.install(|| {
        cases
            .par_iter()
            .enumerate()
            .filter_map(|(i, (path, bytes))| {
                std::fs::write(path, bytes).unwrap();
                let started = Instant::now();
                let said = |e: anyhow::Error| Some(format!("{e:#}")).filter(|m| m.contains("decoder panic"));
                let mut problem = None;
                match crate::book::pages(path) {
                    Ok(names) => {
                        for n in names.iter().take(10) {
                            problem = problem.or(crate::book::read_picture_at(
                                &path.join(n),
                                crate::archive::PageSize::Short(64),
                            )
                            .map_err(anyhow::Error::from)
                            .err()
                            .and_then(said));
                        }
                    }
                    Err(e) => problem = said(e),
                }
                let mut e = entry(i as i64 + 1, "", Kind::Book, bytes.len() as u64, 1);
                e.path = path.clone();
                problem = problem.or(thumb::make_kept(&e, thumb::SQUARE_PX, false).err().and_then(said));
                if started.elapsed() > LIMIT {
                    problem = Some(format!("took {:?}", started.elapsed()));
                }
                problem.map(|p| format!("{}: {p}", path.file_name().unwrap().display()))
            })
            .collect()
    });
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "{} of {} broken books:\n{}", failures.len(), cases.len(), failures.join("\n"));
}
