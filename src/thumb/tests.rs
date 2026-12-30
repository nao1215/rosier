use rosier_media::picture::{
    Gate, HEAVY_BUDGET, HEAVY_SLOTS, Turn, decode_cost, decode_generic, half, half_cut, tiff_rows,
};

/// Runs `costs` through `gate` at once and gives the most that were in at
/// the same time.
///
/// Each holds its slot until `expect` are in (or a second passed), so a
/// gate that lets them in together shows it on a slow machine too.
fn most_at_once(gate: &'static Gate, costs: &[u64], expect: usize) -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static IN: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    IN.store(0, Ordering::SeqCst);
    MOST.store(0, Ordering::SeqCst);
    std::thread::scope(|s| {
        for &cost in costs {
            s.spawn(move || {
                let _slot = gate.enter(cost);
                let now = IN.fetch_add(1, Ordering::SeqCst) + 1;
                MOST.fetch_max(now, Ordering::SeqCst);
                let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
                while IN.load(Ordering::SeqCst) < expect && std::time::Instant::now() < until {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
                IN.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    MOST.load(Ordering::SeqCst)
}

#[test]
fn a_big_png_thumbnail_is_shrunk_while_read_and_looks_the_same() {
    use crate::library::tests::entry;
    let dir = rosier_media::test_dir::TempDir::new("pngthumb");
    let path = dir.join("big.png");
    let img = image::RgbImage::from_fn(1800, 1200, |x, y| {
        image::Rgb([(x / 6 % 256) as u8, (y / 4 % 256) as u8, ((x + y) / 9 % 256) as u8])
    });
    img.save(&path).unwrap();
    let e = entry(1, path.to_str().unwrap(), rosier_media::media::Kind::Image, 0, 0);
    let before = rosier_media::pngscale::SHRUNK.with(|n| n.get());
    let fast = super::generate(&e, super::SQUARE_PX).unwrap();
    assert_eq!(rosier_media::pngscale::SHRUNK.with(|n| n.get()), before + 1, "the thumbnail took the whole decode");
    // The old way decodes the whole picture, then cuts and shrinks it.
    let whole = decode_generic(&std::fs::read(&path).unwrap(), Some("png")).unwrap();
    let slow = rosier_media::resize::square(whole, super::px(super::SQUARE_PX)).unwrap();
    assert_eq!((fast.width, fast.height), (slow.width, slow.height));
    let diff: u64 = fast.pixels.iter().zip(&slow.pixels).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    let mean = diff as f64 / fast.pixels.len() as f64;
    assert!(mean < 1.5, "mean difference {mean:.2}");
}

/// A TIFF whose thumbnail holds the file is told apart, as it waits for
/// room for it. One hardly larger than the thumbnail is read whole.
#[test]
fn a_tiff_is_read_in_passing_only_when_it_is_shrunk() {
    use crate::library::tests::entry;
    let temp = rosier_media::test_dir::TempDir::new("tiffrows");
    let path = temp.join("file.tiff");
    std::fs::write(&path, rosier_media::tiffrows::tests::strips::<tiff::encoder::colortype::Gray8>(|v| v as u8, 6))
        .unwrap();
    let e = entry(1, path.to_str().unwrap(), rosier_media::media::Kind::Image, 0, 0);
    assert!(tiff_rows(&e, 320).is_none() && tiff_rows(&e, 100).is_none());
    assert!(tiff_rows(&e, 60).is_some() && tiff_rows(&e, 60).is_some());
    let before = rosier_media::tiffrows::SHRUNK.with(|n| n.get());
    // 203x151 lying on its side.
    let b = super::generate(&e, 60 | super::WHOLE).unwrap();
    assert!(b.height == 60 && b.width < 60, "{}x{}", b.width, b.height);
    assert_eq!(rosier_media::tiffrows::SHRUNK.with(|n| n.get()), before + 1);
    assert!(super::generate(&e, 320).is_ok());
}

#[test]
fn small_decodes_share_the_gate_and_big_ones_wait_their_turn() {
    static SMALL: Gate = Gate::new(100);
    assert_eq!(most_at_once(&SMALL, &[10; 8], 8), 8, "eight small decodes fit at once");
    static BIG: Gate = Gate::new(100);
    assert_eq!(most_at_once(&BIG, &[60; 3], 1), 1, "two would pass the budget");
    static HUGE: Gate = Gate::new(100);
    assert_eq!(most_at_once(&HUGE, &[500, 500], 1), 1, "one past the budget still goes, alone");
}

/// A decode waiting for room is not passed by smaller ones that came
/// after it. Otherwise a big picture on screen would wait for good while
/// small ones keep the gate busy.
#[test]
fn decodes_go_in_the_order_they_came() {
    use std::sync::Mutex;
    use std::time::Duration;
    static GATE: Gate = Gate::new(100);
    static ORDER: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let tickets = |n: u64| {
        while GATE.tickets() < n {
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            let _slot = GATE.enter(60);
            std::thread::sleep(Duration::from_millis(150));
        });
        tickets(1);
        s.spawn(|| {
            let _slot = GATE.enter(100);
            ORDER.lock().unwrap().push("big");
        });
        // The big one has its ticket before the small one comes.
        tickets(2);
        s.spawn(|| {
            let _slot = GATE.enter(10);
            ORDER.lock().unwrap().push("small");
        });
    });
    assert_eq!(*ORDER.lock().unwrap(), ["big", "small"]);
}

/// The picture on screen does not wait behind the thumbnails that came
/// before it, only for one that is being made to end.
#[test]
fn the_viewer_goes_before_the_thumbnails_that_wait() {
    use std::sync::Mutex;
    use std::time::Duration;

    use Turn;
    static GATE: Gate = Gate::new(100);
    static ORDER: Mutex<Vec<&str>> = Mutex::new(Vec::new());
    let inside = GATE.enter(100);
    std::thread::scope(|s| {
        let mut come = 1;
        for (name, turn) in [("a", Turn::Thumbnail), ("b", Turn::Thumbnail), ("shown", Turn::First)] {
            s.spawn(move || {
                let _slot = GATE.enter_as(turn, 100);
                ORDER.lock().unwrap().push(name);
            });
            come += 1;
            while GATE.tickets() < come {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        drop(inside);
    });
    assert_eq!(*ORDER.lock().unwrap(), ["shown", "a", "b"]);
}

#[test]
fn a_decode_costs_what_its_pixels_take() {
    // A 2000x1000 PNG: its pixels, in the three buffers a decode holds.
    let mut png = Vec::new();
    image::RgbImage::new(2000, 1000).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    assert_eq!(decode_cost(&png), 2000 * 1000 * 4 * 3);
    assert_eq!(decode_cost(b"not a picture"), HEAVY_BUDGET / HEAVY_SLOTS);
}

/// A page flipping in a narrow justified tile fills its height, as the
/// frame is the tile's shape, not a square shrunk into it.
#[test]
fn a_flipping_page_fills_a_narrow_tile() {
    let page = Bgra { width: 400, height: 600, pixels: vec![200; 400 * 600 * 4] };
    let frame = on_tile(&page, 70, 100).unwrap();
    assert_eq!((frame.width, frame.height), (70, 100));
    let rows = (0..100).filter(|y| (0..70).any(|x| frame.pixels[((y * 70 + x) * 4 + 3) as usize] > 0)).count();
    assert!(rows >= 95, "the page fills {rows} of 100 rows");
    // The sides beside it stay clear, and a small page is not enlarged.
    assert_eq!(frame.pixels[3], 0);
    let small = Bgra { width: 20, height: 30, pixels: vec![200; 20 * 30 * 4] };
    let frame = on_tile(&small, 70, 100).unwrap();
    assert_eq!(frame.pixels.chunks(4).filter(|p| p[3] > 0).count(), 20 * 30);
}

/// When the file is written over within the same second while its thumbnail
/// is made, the old picture is not kept under the name both have.
#[test]
fn a_thumbnail_of_a_file_written_over_is_not_kept() {
    let dir = rosier_media::test_dir::TempDir::new("over");
    let path = dir.join("a.jpg");
    image::RgbImage::new(40, 20).save(&path).unwrap();
    let at = |ns: u32| std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, ns);
    let touch = move |p: &std::path::Path, ns| {
        std::fs::File::options().write(true).open(p).unwrap().set_modified(at(ns)).unwrap();
    };
    touch(&path, 100_000_000);
    let e = rosier_media::media::entry(path.clone(), || std::fs::metadata(&path).ok()).unwrap();
    if e.mtime_ns == 0 {
        return; // a file system that keeps whole seconds
    }
    let p = path;
    super::MADE.set(Some(Box::new(move || touch(&p, 200_000_000))));
    super::make(&e, 16).unwrap();
    assert!(!super::cache_path(&e, 16).exists());
}

/// When Ctrl+R is pressed while the thumbnail is made, which turn it has is
/// not known, so it is kept under neither.
#[test]
fn a_thumbnail_turned_while_made_is_not_kept() {
    use crate::library::tests::entry;
    let dir = rosier_media::test_dir::TempDir::new("turn-while");
    let path = dir.join("a.jpg");
    image::RgbImage::new(40, 20).save(&path).unwrap();
    let mut e = entry(1, "", rosier_media::media::Kind::Image, std::fs::metadata(&path).unwrap().len(), 77);
    e.path = path.clone();
    super::MADE.set(Some(Box::new(move || _ = rosier_media::turn::turn(&path, 1))));
    super::make(&e, 16).unwrap();
    for q in [0, 1] {
        assert!(!super::cache_path_turned(&e, 16, q).exists(), "kept under turn {q}");
    }
    super::make(&e, 16).unwrap();
    assert!(super::cache_path_turned(&e, 16, 1).exists());
    rosier_media::turn::forget(&e.path);
}

/// Tiles of 160 pixels and less hold half of the 320 on the disk, the
/// same picture whether just made or read back. One of a small picture
/// is not made smaller still.
#[test]
fn small_tiles_hold_half_of_what_is_on_the_disk() {
    assert_eq!((side_for(110.0), side_for(160.0), side_for(161.0)), (160, 160, 320));
    let dir = rosier_media::test_dir::TempDir::new("smallthumb");
    fs::create_dir_all(&dir).unwrap();
    let picture = |name: &str, w: u32, h: u32| {
        let pixels = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8, (i / w * 255 / h) as u8, 90, 255]).collect();
        let path = dir.join(name);
        fs::write(&path, turbo::encode(&Bgra { width: w, height: h, pixels }, 95).unwrap()).unwrap();
        crate::library::tests::entry(9, path.to_str().unwrap(), Kind::Image, u64::from(w), 1)
    };
    let (large, small) = (picture("large.jpg", 1200, 900), picture("small.jpg", 200, 180));
    for (side, big, little) in [(160, (160, 160), (160, 160)), (160 | WHOLE, (213, 160), (178, 160))] {
        for (e, want) in [(&large, big), (&small, little)] {
            let made = make(e, side).unwrap();
            assert_eq!((made.width, made.height), want, "{side:x}");
            let read = cached(e, side).unwrap();
            assert_eq!((read.width, read.height), want);
            let far = made.pixels.iter().zip(&read.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(far <= 12, "{far} apart");
            let disk = cached(e, side & WHOLE | SQUARE_PX).unwrap();
            assert_eq!(
                disk.height,
                if e.id == large.id && e.path == large.path { 320 } else { 180 },
                "on the disk as before"
            );
            forget(e);
        }
    }
}

/// Made for larger tiles before, a thumbnail for smaller ones comes from
/// that one. The file is not read, and here it is gone.
#[test]
fn a_smaller_thumbnail_comes_from_a_larger_one() {
    let dir = rosier_media::test_dir::TempDir::new("fromlarger");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.jpg");
    let pixels = (0..900 * 700u32).flat_map(|i| [(i % 900 / 4) as u8, (i / 900 / 3) as u8, 50, 255]).collect();
    fs::write(&path, turbo::encode(&Bgra { width: 900, height: 700, pixels }, 95).unwrap()).unwrap();
    let e = crate::library::tests::entry(9, path.to_str().unwrap(), Kind::Image, 77, 1);
    for whole in [0, WHOLE] {
        let straight = make(&e, SQUARE_PX | whole).unwrap();
        forget(&e);
        make(&e, 512 | whole).unwrap();
        assert!(has_larger(&e, SQUARE_PX | whole) && !has_larger(&e, 768 | whole));
        assert!(!has_larger(&e, SQUARE_PX | (whole ^ WHOLE)), "of the other shape");
        let file = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let from = make(&e, SQUARE_PX | whole).unwrap();
        assert_eq!((from.width, from.height), (straight.width, straight.height));
        let far = from.pixels.iter().zip(&straight.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(far <= 12, "{far} apart");
        assert!(make(&e, 768 | whole).is_err(), "a larger one needs the file");
        fs::write(&path, file).unwrap();
        forget(&e);
    }
}

#[test]
fn a_thumbnail_made_in_private_mode_leaves_no_file() {
    let dir = rosier_media::test_dir::TempDir::new("privthumb");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("secret.jpg");
    let b = Bgra { width: 40, height: 30, pixels: vec![120; 40 * 30 * 4] };
    fs::write(&path, turbo::encode(&b, 90).unwrap()).unwrap();
    let e = crate::library::tests::entry(9, path.to_str().unwrap(), Kind::Image, 1, 1);
    make_kept(&e, SQUARE_PX, false).unwrap();
    assert!(cached(&e, SQUARE_PX).is_none(), "nothing on disk");
    make_kept(&e, SQUARE_PX, true).unwrap();
    assert!(cached(&e, SQUARE_PX).is_some());
    forget(&e);
}

#[test]
fn halves_keep_the_middle_column_and_need_a_book() {
    use super::*;
    // 3 wide: the middle column in both halves.
    let b = Bgra { width: 3, height: 1, pixels: vec![1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255] };
    assert_eq!(half_cut(b.clone(), false).pixels, [1, 1, 1, 255, 2, 2, 2, 255]);
    assert_eq!(half_cut(b, true).pixels, [2, 2, 2, 255, 3, 3, 3, 255]);
    let dir = rosier_media::test_dir::TempDir::new("halves");
    let entry =
        |path: PathBuf| Entry { id: 0, path, kind: rosier_media::media::Kind::Image, size: 0, mtime: 0, mtime_ns: 0 };
    // A real folder named like the marker holds whole pictures.
    std::fs::create_dir_all(dir.join("#left")).unwrap();
    assert_eq!(half(&entry(dir.join("#left/p.jpg"))), None);
    // Right after the book's file it names a half.
    std::fs::write(dir.join("b.cbz"), b"PK").unwrap();
    assert_eq!(half(&entry(dir.join("b.cbz/#right/p.jpg"))), Some(true));
    assert_eq!(half(&entry(dir.join("b.cbz/#left/sub/p.jpg"))), Some(false));
}

#[test]
fn test_cache_is_removed_on_process_exit() {
    const CHILD: &str = "ROSIER_TEST_CACHE_CLEANUP_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let root = crate::dirs::cache_root();
        let worker_root = std::thread::spawn(crate::dirs::cache_root).join().unwrap();
        assert_eq!(root, worker_root, "workers share the test cache");
        for file in ["square-320-v2/ab/thumb.jpg", "motion/clip.mp4"] {
            super::write_cache(&root.join(file), b"cached media").unwrap();
            assert!(root.join(file).is_file());
        }
        return;
    }
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "thumb::tests::test_cache_is_removed_on_process_exit"])
        .env(CHILD, "1")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let root = std::env::temp_dir().join(format!("rosier-test-cache-{}", child.id()));
    assert!(child.wait().unwrap().success(), "cache-writing child must pass");
    assert!(!root.exists(), "the entire test cache must be removed: {}", root.display());
}

/// The cover of a book is a picture as any other. The cache keeps JPEGs, which showed
/// what is under the clear parts.
#[test]
fn a_transparent_cover_is_the_same_from_the_cache() {
    let dir = rosier_media::test_dir::TempDir::new("clear-cover");
    let white = |clear: bool| image::Rgba([255, 255, 255, if clear { 0 } else { 255 }]);
    let cover = image::RgbaImage::from_fn(320, 320, |x, y| white(x < 80 || y < 80));
    let mut png = Vec::new();
    cover.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    let book = dir.join("logo.cbz");
    rosier_media::book::tests::zip_of(&book, &[("1.png", &png)]);
    let e = rosier_media::media::entry(book.clone(), || std::fs::metadata(&book).ok()).unwrap();
    let made = make(&e, SQUARE_PX).unwrap();
    for (what, b) in [("made", made), ("cached", cached(&e, SQUARE_PX).unwrap())] {
        let at = |x: u32, y: u32| b.pixels[((y * b.width + x) * 4) as usize];
        assert!(at(4, 4).abs_diff(0x5a) < 12, "{what}: {}", at(4, 4));
        assert!(at(b.width - 5, b.height - 5) > 240, "{what}");
    }
}

#[test]
fn transparent_parts_get_a_checkerboard_and_opaque_pictures_stay() {
    // 96x2: left half clear, right half opaque red, one pixel half see-through.
    let mut px = Vec::new();
    for x in 0..96u32 {
        for _ in 0..1 {
            px.extend_from_slice(if x < 48 { &[0, 0, 0, 0] } else { &[0, 0, 255, 255] });
        }
    }
    px.extend(px.clone());
    px[50 * 4..50 * 4 + 4].copy_from_slice(&[0, 0, 255, 128]);
    let mut b = Bgra { width: 96, height: 2, pixels: px };
    checker_under(&mut b);
    let at = |x: usize| &b.pixels[x * 4..x * 4 + 4];
    assert!(b.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "opaque afterwards");
    // Squares of 96/48 = 2, at least 4 px: light at 0..4, dark at 4..8.
    assert_eq!(at(0), &[0x5a, 0x5a, 0x5a, 255]);
    assert_eq!(at(4), &[0x40, 0x40, 0x40, 255]);
    assert_eq!(at(60), &[0, 0, 255, 255], "opaque pixels untouched");
    assert!(at(50)[2] > 0x80 && at(50)[0] < 0x40, "half see-through red over the board: {:?}", at(50));
    let mut opaque = Bgra { width: 1, height: 1, pixels: vec![1, 2, 3, 255] };
    checker_under(&mut opaque);
    assert_eq!(opaque.pixels, vec![1, 2, 3, 255]);
}

use super::*;

#[test]
fn square_crops_the_center_and_scales_down() {
    // 8x4 image: left half black, right half white.
    let mut pixels = Vec::new();
    for _y in 0..4 {
        for x in 0..8 {
            let v = if x < 4 { 0 } else { 255 };
            pixels.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let s = square(Bgra { width: 8, height: 4, pixels }, 2).unwrap();
    assert_eq!((s.width, s.height), (2, 2));
    // The center 4x4 is half black, half white.
    assert!(s.pixels[0] < 128 && s.pixels[4] > 128);
}

#[test]
fn pictures_libmpv_decodes_have_thumbnails_apart_from_older_ones() {
    let at = |p: &str| crate::library::tests::entry(1, p, Kind::Image, 10, 20);
    let plain = |e: &Entry| {
        let mut h = fnv1a(e.path.as_os_str().as_encoded_bytes(), 0xcbf29ce484222325);
        h = fnv1a(&e.size.to_le_bytes(), h);
        h = fnv1a(&e.mtime.to_le_bytes(), h);
        format!("{h:016x}.jpg")
    };
    let name = |e: &Entry| cache_path(e, SQUARE_PX).file_name().unwrap().to_string_lossy().into_owned();
    // A JPEG keeps the name its thumbnail always had.
    assert_eq!(name(&at("/p/a.jpg")), plain(&at("/p/a.jpg")));
    // An AVIF's, made before HDR was tone-mapped, is not reused.
    assert_ne!(name(&at("/p/a.avif")), plain(&at("/p/a.avif")));
}

/// A turned picture's thumbnail goes under a name of its own turn.
///
/// One made unturned as Ctrl+R was pressed, written after it, was shown
/// again, and a turn the database no longer has (made again) kept the
/// turned one.
#[test]
fn a_turned_picture_has_a_thumbnail_of_its_own_turn() {
    let e = crate::library::tests::entry(1, "/p/turned-thumb.jpg", Kind::Image, 10, 20);
    let name = |e: &Entry| cache_path(e, SQUARE_PX);
    let plain = name(&e);
    rosier_media::turn::turn(&e.path, 1);
    let turned = name(&e);
    rosier_media::turn::turn(&e.path, 3);
    assert_ne!(plain, turned);
    assert_eq!(name(&e), plain, "turned back, the plain one again");
}

#[test]
fn small_images_are_not_upscaled() {
    let s = square(Bgra { width: 3, height: 5, pixels: vec![9; 3 * 5 * 4] }, 320).unwrap();
    assert_eq!((s.width, s.height), (3, 3));
}

#[test]
fn whole_pictures_keep_their_shape_up_to_three_to_one() {
    let flat = |w: u32, h: u32| Bgra { width: w, height: h, pixels: vec![9; (w * h * 4) as usize] };
    let size = |b: Bgra| (b.width, b.height);
    // 2:1, scaled to 100 tall.
    assert_eq!(size(whole_picture(flat(400, 200), 100).unwrap()), (200, 100));
    // 4:1 is cropped to 3:1 (900 x 300), then scaled.
    assert_eq!(size(whole_picture(flat(1200, 300), 100).unwrap()), (300, 100));
    // 1:5 is cropped to 1:3.
    assert_eq!(size(whole_picture(flat(100, 500), 150).unwrap()), (50, 150));
    // Never scaled up.
    assert_eq!(size(whole_picture(flat(30, 20), 320).unwrap()), (30, 20));
    // Their cache is apart from the squares'.
    assert_ne!(cache_dir(320), cache_dir(320 | WHOLE));
    assert_eq!(px(512 | WHOLE), 512);
}

#[test]
fn pdf_viewer_and_cover_match_the_bmp_without_writing_it() {
    use rosier_media::archive::BMP_WRITES;
    use rosier_media::book::{page_entry, read, tests::pdf_of};
    use rosier_media::media::Kind;
    let dir = rosier_media::test_dir::TempDir::new("pdf-cover");
    let pdf = dir.join("comic.pdf");
    pdf_of(&pdf, 2);
    let book = crate::library::tests::entry(1, pdf.to_str().unwrap(), Kind::Book, 0, 0);
    let page = page_entry(&book, "0002.bmp");
    let bmp = dir.join("reference.bmp");
    std::fs::write(&bmp, read(&page.path).unwrap()).unwrap();
    let reference = crate::library::tests::entry(2, bmp.to_str().unwrap(), Kind::Image, 0, 0);
    let expected = rosier_media::picture::decode_first(&reference, 317).unwrap();
    let tile = super::make(&reference, 129).unwrap();
    let writes = BMP_WRITES.get();
    let actual = rosier_media::picture::decode_first(&page, 317).unwrap();
    let cover = super::make(&book, 129).unwrap();
    assert_eq!(actual.full, expected.full);
    assert_eq!((actual.image.width, actual.image.height), (expected.image.width, expected.image.height));
    assert!(actual.image.pixels == expected.image.pixels);
    // The cover is drawn at the tile's size rather than scaled down from
    // the viewer's: the same size, and nearly the same pixels.
    assert_eq!((cover.width, cover.height), (tile.width, tile.height));
    let diff: u64 = cover.pixels.iter().zip(&tile.pixels).map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    assert!(diff / (cover.pixels.len() as u64) < 8, "mean difference {}", diff / cover.pixels.len() as u64);
    assert_eq!(BMP_WRITES.get() - writes, 0);
}
