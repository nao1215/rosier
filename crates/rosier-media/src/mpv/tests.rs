use std::time::Instant;

use super::grab::{Take, composes_grids, ffmpeg_major, grab_once};

#[cfg(unix)]
#[test]
fn a_file_name_that_is_not_utf8_reaches_mpv_as_it_is() {
    use std::os::unix::ffi::OsStrExt as _;
    let name = std::ffi::OsStr::from_bytes(b"/v/clip\xff.mp4");
    assert_eq!(super::path_arg(std::path::Path::new(name)).as_bytes(), b"/v/clip\xff.mp4");
}

use super::*;

#[test]
fn ffmpeg_major_reads_release_versions_only() {
    assert_eq!(ffmpeg_major("9.1"), Some(9));
    assert_eq!(ffmpeg_major("n8.0.1"), Some(8));
    assert_eq!(ffmpeg_major("8.0.1-3ubuntu1"), Some(8));
    assert_eq!(ffmpeg_major("6.1.1-3ubuntu5"), Some(6));
    assert_eq!(ffmpeg_major("N-121000-gabcdef"), None);
    assert_eq!(ffmpeg_major("10"), None);
    assert_eq!(ffmpeg_major(""), None);
}

#[test]
#[cfg(target_os = "linux")]
fn the_instance_that_keeps_ffmpeg_quiet_runs_no_scripts() {
    // It lives as long as rosier. With mpv's own scripts it held eight
    // Lua threads (stats, console, ytdl_hook and others) that nothing
    // used.
    let Ok(api) = api() else { return };
    quiet_logging(api);
    let lua: Vec<String> = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
        .filter(|name| name.starts_with("lua/"))
        .collect();
    assert!(lua.is_empty(), "script threads {lua:?}");
}

#[test]
#[cfg(target_os = "linux")]
fn a_player_runs_none_of_mpvs_scripts() {
    // Every thumbnail of a video starts a player. Each one started six
    // of the scripts built into mpv, a Lua thread apiece.
    if api().is_err() {
        return;
    }
    let p = Player::new(&[("pause", "yes")]).unwrap();
    let lua: Vec<String> = std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
        .filter(|name| name.starts_with("lua/"))
        .collect();
    drop(p);
    assert!(lua.is_empty(), "script threads {lua:?}");
}

#[test]
fn grids_are_composed_by_ffmpeg_9_and_git_builds() {
    assert!(composes_grids("9.1"));
    assert!(composes_grids("n10.0"));
    assert!(composes_grids("N-129782-ga08586ab6"));
    assert!(!composes_grids("8.0.1-3ubuntu1"));
    assert!(!composes_grids("6.1.1-3ubuntu5"));
    assert!(!composes_grids(""));
}

pub fn clip() -> std::path::PathBuf {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/clip.webm")
}

#[test]
fn hdr_video_is_tone_mapped_to_sdr() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    // A PQ ramp from black to 10000 nits: without tone mapping everything
    // above 100 nits (half of it) is white; with it, only the very top.
    let clip = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/hdr_ramp.mkv");
    let (video, rx) = crate::video::Video::start(&clip, true, true, 0.0, 1.0, 0.0).unwrap();
    video.set_target(256, 16);
    // The filter goes in once mpv has read the transfer, a few frames
    // in, and where libplacebo cannot start (no GPU) the CPU filter
    // follows GPU_TONE_MAP_WAIT later: about 2 s in here, but on a
    // 4-core runner under coverage no frame was tone-mapped within 5 s.
    // The first tone-mapped frame ends the wait.
    let tone_mapped = |white: usize, len: usize| len > 0 && white * 100 < len * 35;
    let mut fewest = (0, Vec::new());
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline && !tone_mapped(fewest.0, fewest.1.len()) {
        if let Ok(crate::video::Msg::Frame { image: b, .. }) = rx.recv_blocking() {
            let row: Vec<u8> = (0..b.width).map(|x| b.pixels[(8 * b.width + x) as usize * 4 + 1]).collect();
            let white = row.iter().filter(|&&v| v >= 250).count();
            if fewest.1.is_empty() || white < fewest.0 {
                fewest = (white, row);
            }
        }
    }
    drop(video);
    let (white, row) = fewest;
    assert!(tone_mapped(white, row.len()), "{white} of {} white: {row:?}", row.len());
}

/// The middle row's green values of `b` and how many are white.
fn white_in_middle(b: &Bgra) -> (usize, Vec<u8>) {
    let y = b.height / 2;
    let row: Vec<u8> = (0..b.width).map(|x| b.pixels[(y * b.width + x) as usize * 4 + 1]).collect();
    (row.iter().filter(|&&v| v >= 250).count(), row)
}

#[test]
fn hdr_stills_are_tone_mapped_to_sdr() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    // The PQ ramp of hdr_ramp.mkv as stills (ffmpeg, 1024x256): the AVIF
    // says it is HDR in its color box and is tone-mapped from the start,
    // the JPEG XL only once open. Untouched, 9 of 16 steps were white.
    for name in ["hdr_ramp.avif", "hdr_ramp.jxl"] {
        let path =
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures").join(name);
        // 100 makes the 4:1 ramp 25 tall: an odd side, which zscale
        // could not tone-map in 4:2:0 until the scale kept sides even.
        for (viewer, long) in [(true, 1024), (false, 1024), (false, 128), (false, 100)] {
            let (b, full) = grab(&path, "0", long, viewer).unwrap();
            assert_eq!(full, (1024, 256), "{name} at {long}: the size is the picture's");
            let (white, row) = white_in_middle(&b);
            assert!(white * 100 < row.len() * 35, "{name} viewer={viewer}: {white} of {} white: {row:?}", row.len());
        }
    }
}

/// Checks a frame of tests/fixtures/rotated.mp4, which is a 64x36 blue
/// frame with a red block in its top-left corner, tagged to turn 90°
/// clockwise, as a phone stores a video shot upright.
///
/// It shows 36x64 with the block top right.
fn assert_rotated_fixture(b: &Bgra) {
    assert!(b.height > b.width, "upright, not stored: {}x{}", b.width, b.height);
    let px = |x: u32, y: u32| {
        let i = (y * b.width + x) as usize * 4;
        (b.pixels[i + 2], b.pixels[i])
    };
    let red = |(r, bl): (u8, u8)| r > 150 && bl < 100;
    let (w, h) = (b.width, b.height);
    assert!(red(px(w - 2, 1)), "top right is red: {:?}", px(w - 2, 1));
    for (x, y) in [(1, 1), (1, h - 2), (w - 2, h - 2)] {
        assert!(!red(px(x, y)), "({x}, {y}) is blue: {:?}", px(x, y));
    }
}

#[test]
fn quarter_turned_videos_play_and_grab_upright_without_aborting() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let clip = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/rotated.mp4");
    // Before, libmpv's own rotation aborted the process right here.
    let (video, rx) = crate::video::Video::start(&clip, true, true, 0.0, 1.0, 0.0).unwrap();
    video.set_target(400, 400);
    let deadline = Instant::now() + Duration::from_secs(5);
    let frame = loop {
        assert!(Instant::now() < deadline, "no frame");
        if let Ok(crate::video::Msg::Frame { image, .. }) = rx.recv_blocking() {
            break image;
        }
    };
    drop(video);
    assert_eq!((frame.width, frame.height), (225, 400));
    assert_rotated_fixture(&frame);
    let (still, full) = grab(&clip, "0", 128, false).unwrap();
    assert_eq!(full, (36, 64));
    // Never enlarged past the stored size.
    assert_eq!((still.width, still.height), (36, 64));
    assert_rotated_fixture(&still);
}

fn grab_as_is(path: &std::path::Path, max_long: u32) -> Result<(Bgra, (u32, u32))> {
    let take = Take::Color { tone_first: false };
    grab_once(&mut Kept::default(), path, "0", max_long, false, (false, None), take)
}

fn heif_fixture(name: &str) -> std::path::PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/heif").join(name)
}

fn assert_pixels_close(actual: &Bgra, expected: &Bgra) {
    assert_eq!((actual.width, actual.height), (expected.width, expected.height));
    let worst = actual.pixels.iter().zip(&expected.pixels).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 2, "pixel difference {worst}");
}

#[test]
fn heif_rotation_mirror_and_clean_aperture_pixels() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let original = std::fs::read(heif_fixture("clop_irot_imor.avif")).unwrap();
    let rot = original.windows(4).position(|w| w == b"irot").unwrap();
    let mir = original.windows(4).position(|w| w == b"imor").unwrap();
    let temp = crate::test_dir::TempDir::new("heif-transform");
    let path = temp.join("file.avif");
    let mut data = original;
    data[rot + 4] = 0;
    std::fs::write(&path, &data).unwrap();
    let (base, full) = grab(&path, "0", 1920, true).unwrap();
    assert_eq!(full, (12, 34));
    // All twelve rotation/reflection combinations, with a real AV1 payload.
    for angle in 0..4 {
        for axis in [None, Some(0), Some(1)] {
            data[rot + 4] = angle;
            data[mir..mir + 4].copy_from_slice(if axis.is_some() { b"imir" } else { b"imor" });
            data[mir + 4] = axis.unwrap_or(0);
            std::fs::write(&path, &data).unwrap();
            let copy = Bgra { width: base.width, height: base.height, pixels: base.pixels.clone() };
            let mut expected = crate::orient::apply(copy, [1, 8, 3, 6][angle as usize]);
            if let Some(axis) = axis {
                expected = crate::orient::apply(expected, if axis == 0 { 4 } else { 2 });
            }
            for viewer in [true, false] {
                let (image, full) = grab(&path, "0", 1920, viewer).unwrap();
                assert_eq!(full, (expected.width, expected.height));
                assert_pixels_close(&image, &expected);
            }
        }
    }
    let mut pixels = Vec::new();
    for y in 6..16usize {
        pixels.extend_from_slice(&base.pixels[(y * 12 + 4) * 4..(y * 12 + 12) * 4]);
    }
    let cropped = Bgra { width: 8, height: 10, pixels };
    let expected = crate::orient::apply(crate::orient::apply(cropped, 8), 2);
    let (image, full) = grab(&heif_fixture("clap_irot_imir_non_essential.avif"), "0", 1920, true).unwrap();
    assert_eq!(full, (10, 8));
    assert_pixels_close(&image, &expected);
    for (viewer, long) in [(true, 1920), (false, 256)] {
        let (image, full) = grab(&heif_fixture("abc_color_irot_alpha_irot.avif"), "0", long, viewer).unwrap();
        assert_eq!(full, (256, 512));
        // White half seen through in this corner, and clear around the letters.
        let first = image.pixels[..4].to_vec();
        assert!(first[0] > 240 && first[3].abs_diff(128) < 4, "{first:?}");
    }
}

/// HEIC photos in Display P3, as iPhones take them. The colors are
/// converted once, whether the video stream says P3 too or not, and in a
/// picture made of tiles.
#[test]
fn a_heic_photos_color_profile_is_applied_once() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let fixtures = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures/heif");
    for name in ["p3-tagged.heic", "p3-untagged.heic", "p3-grid.heic"] {
        let path = fixtures.join(name);
        // The same without its profile: the red as stored.
        let temp = crate::test_dir::TempDir::new("no-profile");
        let plain = temp.join(name);
        let mut data = std::fs::read(&path).unwrap();
        let at = data.windows(8).position(|w| w == b"colrprof").unwrap();
        data[at..at + 4].copy_from_slice(b"free");
        std::fs::write(&plain, data).unwrap();
        let stored = |what: &str| {
            let (b, _) = grab(&plain, "0", 128, true).unwrap();
            // Its stream says P3, which mpv goes by with no profile.
            let red = if name == "p3-tagged.heic" { 219 } else { 200 };
            assert!(b.pixels[2].abs_diff(red) <= 3, "{name}, {what}: {:?}", &b.pixels[..4]);
        };
        stored("without its profile");
        // A profile that cannot be read is as good as none.
        let mut data = std::fs::read(&path).unwrap();
        data[at + 8..at + 60].fill(0);
        std::fs::write(&plain, data).unwrap();
        stored("with a broken profile");
        let icc = crate::heif::read(&path).unwrap().profile(&Default::default()).unwrap().to_vec();
        // The red it was made with, by the profile alone.
        let mut want = Bgra { width: 1, height: 1, pixels: vec![30, 30, 200, 255] };
        assert!(crate::icc::to_srgb(&mut want, &icc));
        for viewer in [true, false] {
            let (b, full) = grab(&path, "0", 128, viewer).unwrap();
            assert_eq!(full, (if name == "p3-grid.heic" { 128 } else { 64 }, 64));
            let at = ((b.height / 2 * b.width + b.width / 4) * 4) as usize;
            let near = b.pixels[at..at + 4].iter().zip(&want.pixels).all(|(a, w)| a.abs_diff(*w) <= 5);
            assert!(near, "{name}, viewer {viewer}: {:?}, not {:?}", &b.pixels[at..at + 4], want.pixels);
        }
    }
}

#[test]
fn heif_grid_uses_dimg_order_and_splits_repeated_cells() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let path = heif_fixture("sofa_grid1x5_420.avif");
    let (base, full) = grab(&path, "0", 1920, true).unwrap();
    assert_eq!(full, (1024, 770));
    let original = std::fs::read(path).unwrap();
    let dimg = original.windows(4).position(|w| w == b"dimg").unwrap();
    let temp = crate::test_dir::TempDir::new("heif-grid");
    let path = temp.join("file.avif");
    for order in [[4usize, 3, 2, 1, 0], [0, 1, 2, 3, 3]] {
        let mut data = original.clone();
        let mut pixels = Vec::new();
        let strip = 1024 * 154 * 4;
        for (cell, &source) in order.iter().enumerate() {
            data[dimg + 8 + cell * 2..dimg + 10 + cell * 2].copy_from_slice(&((source + 2) as u16).to_be_bytes());
            pixels.extend_from_slice(&base.pixels[source * strip..(source + 1) * strip]);
        }
        std::fs::write(&path, &data).unwrap();
        let (image, full) = grab(&path, "0", 1920, true).unwrap();
        assert_eq!(full, (1024, 770));
        // YUV420 chroma interpolation changes the two rows at each new
        // seam. Compare every interior pixel against its original strip.
        let interior = |pixels: &[u8]| -> Vec<u8> {
            (0..770usize)
                .filter(|y| (2..152).contains(&(y % 154)))
                .flat_map(|y| pixels[y * 4096..(y + 1) * 4096].iter().copied())
                .collect()
        };
        assert_pixels_close(
            &Bgra { width: 1024, height: 750, pixels: interior(&image.pixels) },
            &Bgra { width: 1024, height: 750, pixels: interior(&pixels) },
        );
    }
    let (_, full) = grab(&heif_fixture("color_grid_alpha_grid_tile_shared_in_dimg.avif"), "0", 1920, true).unwrap();
    assert_eq!(full, (80, 80));
}

#[test]
fn opaque_sets_only_alpha() {
    let mut px = vec![1, 2, 3, 0, 4, 5, 6, 7];
    opaque(&mut px);
    assert_eq!(px, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    // Unaligned: the byte path does the same.
    let mut buf = [0u8; 9];
    opaque(&mut buf[1..]);
    assert_eq!(&buf[1..], &[0, 0, 0, 255, 0, 0, 0, 255]);
}

/// One player opens every kind of file in turn, and each comes out as it
/// does from a new player.
///
/// No filter, track or graph stays behind, and a file that does not open
/// costs only the player it broke.
#[test]
fn a_kept_player_takes_nothing_from_the_file_before() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let heif = |name: &str| heif_fixture(name);
    let fixtures = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    let mut files = vec![clip()];
    for dir in [fixtures, heif("")] {
        files.extend(std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()));
    }
    files.retain(|f| {
        f.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| ["avif", "heic", "heif", "jxl", "mp4", "webm", "mkv"].contains(&e))
    });
    files.sort();
    assert!(files.len() > 5, "{files:?}");
    let temp = crate::test_dir::TempDir::new("kept");
    let bad = temp.join("file.avif");
    std::fs::write(&bad, b"no picture").unwrap();
    let mut kept = Kept::default();
    let mut reused = 0;
    // Forth and back, so each file follows two others.
    for (i, file) in files.iter().chain(files.iter().rev()).enumerate() {
        let viewer = i % 3 == 0;
        let start = if file.extension().is_some_and(|e| e == "mp4") { "10%" } else { "0" };
        let new = grab_inner(&mut Kept::default(), file, start, 128, viewer);
        reused += usize::from(kept.0.is_some());
        let again = grab_inner(&mut kept, file, start, 128, viewer);
        match (new, again) {
            (Ok((new, full)), Ok((again, full_again))) => {
                assert_eq!(full, full_again, "{}", file.display());
                assert_eq!((new.width, new.height), (again.width, again.height), "{}", file.display());
                let worst = again.pixels.iter().zip(&new.pixels).map(|(a, b)| a.abs_diff(*b)).max();
                assert!(worst <= Some(2), "{} ({i}, viewer {viewer}): pixel difference {worst:?}", file.display());
            }
            (Err(_), Err(_)) => {}
            (new, again) => panic!("{}: {:?} {:?}", file.display(), new.err(), again.err()),
        }
        if i == 2 {
            assert!(grab_inner(&mut kept, &bad, "0", 128, false).is_err());
            assert!(kept.0.is_none(), "the player that failed is gone");
        }
    }
    assert!(reused > files.len(), "{reused} of {} from the kept player", files.len() * 2);
    assert!(probe_duration_inner(&mut kept, &clip()).unwrap() > 0.0);
    assert!(kept.0.is_some(), "reading a length keeps it too");
}

#[test]
fn hdr_thumbnails_are_never_black_on_a_busy_computer() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    // Between the filter going in and the picture coming out of it, mpv
    // hands over an empty frame. With more players than cores, about one
    // grab in a hundred took it for the picture.
    let fixtures = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join("tests/fixtures");
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()) * 4;
    std::thread::scope(|s| {
        for t in 0..threads.min(64) {
            let file = fixtures.join(["hdr_ramp.mkv", "hdr_ramp.jxl", "hdr_ramp.avif"][t % 3]);
            s.spawn(move || {
                let mut kept = Kept::default();
                for i in 0..12 {
                    let (b, _) = grab_inner(&mut kept, &file, "0", 128, false).unwrap();
                    assert!(white_in_middle(&b).0 > 0, "{} ({i}) is black", file.display());
                }
            });
        }
    });
}

#[test]
fn grabs_a_scaled_frame() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let b = grab_frame(&clip(), "10%", 48).unwrap();
    assert_eq!((b.width, b.height), (48, 32));
    assert_eq!(b.pixels.len(), 48 * 32 * 4);
    assert!(grab_frame(std::path::Path::new("/no/such/clip.mp4"), "0", 48).is_err());
}

#[test]
fn subtitle_files_beside_a_video_are_tracks() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = crate::test_dir::TempDir::new("subs");
    let video = dir.join("film.webm");
    std::fs::copy(clip(), &video).unwrap();
    std::fs::write(dir.join("film.srt"), "1\n00:00:00,000 --> 00:00:01,000\nhi\n").unwrap();
    let p = Player::new(&[("pause", "yes"), ("audio", "no")]).unwrap();
    p.command(&["loadfile", &video.to_string_lossy()]).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut subs = 0;
    while Instant::now() < deadline && subs == 0 {
        p.wait_event(Duration::from_millis(50));
        subs = p.tracks().iter().filter(|t| t.kind == TrackKind::Sub).count();
    }
    assert_eq!(subs, 1);
}

/// A tile shows the picture, not the line that was being said. A subtitle
/// file beside the video was drawn into its thumbnail.
#[test]
fn thumbnails_have_no_subtitles() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = crate::test_dir::TempDir::new("thumb-subs");
    let video = dir.join("film.webm");
    std::fs::copy(clip(), &video).unwrap();
    let (plain, _) = grab_as_is(&video, 256).unwrap();
    std::fs::write(dir.join("film.srt"), "1\n00:00:00,000 --> 00:00:09,000\nHELLO HELLO\nHELLO HELLO\n").unwrap();
    let (beside, _) = grab_as_is(&video, 256).unwrap();
    assert!(plain.pixels == beside.pixels);
}

#[test]
fn probes_the_duration() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let d = probe_duration(&clip()).unwrap();
    assert!((d - 1.0).abs() < 0.1, "{d}");
    assert!(probe_duration(std::path::Path::new("/no/such/clip.mp4")).is_err());
}

#[test]
fn probes_the_size() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let (w, h) = probe_size(&clip()).unwrap();
    let (_, full) = grab_as_is(&clip(), 64).unwrap();
    assert_eq!((w, h), full);
    assert!(probe_size(std::path::Path::new("/no/such/clip.mp4")).is_err());
}

/// A playlist named like a video or a picture made mpv fetch the address
/// in it, for a thumbnail nobody asked for. What rosier opens is on this
/// computer, and so is all it may lead to.
#[test]
fn a_file_that_names_an_address_is_not_followed() {
    if !can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let url = format!("http://{}/a.ts", server.local_addr().unwrap());
    let dir = crate::test_dir::TempDir::new("playlist");
    let segments = format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:9\n#EXTINF:9,\n{url}\n#EXT-X-ENDLIST\n");
    for (name, text) in [
        ("list.mp4", format!("#EXTM3U\n{url}\n")),
        ("list.avif", format!("#EXTM3U\n{url}\n")),
        ("segments.mp4", segments),
        ("pls.mkv", format!("[playlist]\nNumberOfEntries=1\nFile1={url}\n")),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        assert!(probe_duration_inner(&mut Kept::default(), &path).is_err(), "{name}");
        assert!(grab_as_is(&path, 64).is_err(), "{name}");
        assert!(server.accept().is_err(), "{name} was followed");
    }
}
