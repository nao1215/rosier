//! Developer subcommands, built with `--features devtools` (see `COMMANDS`).
//!
//! `rosier bench <dir> [n]` measures scan time and thumbnail decode speed with
//! no GUI and no disk cache, so numbers are comparable between runs.

use std::path::Path;
use std::time::Instant;

use anyhow::Result;
use rayon::prelude::*;

use crate::thumb;
use rosier_media::media::{self, Entry, Kind};
use rosier_media::pixels::Bgra;

fn sample(v: &[Entry], n: usize) -> Vec<Entry> {
    if v.len() <= n {
        return v.to_vec();
    }
    let step = v.len() as f64 / n as f64;
    (0..n).map(|i| v[(i as f64 * step) as usize].clone()).collect()
}

fn generic(e: &Entry) -> Result<()> {
    rosier_media::decoder::guard(&e.path, || {
        let img = image::open(&e.path)?.into_rgba8();
        let (w, h) = img.dimensions();
        rosier_media::resize::fit(
            rosier_media::pixels::Bgra { width: w, height: h, pixels: img.into_raw() },
            THUMB_PX,
        )?;
        Ok(())
    })
}

fn turbo_path(e: &Entry) -> Result<()> {
    rosier_media::picture::decode_image(e, THUMB_PX)?;
    Ok(())
}

/// How many pictures to decode at once.
fn cores() -> usize {
    std::thread::available_parallelism().map_or(4, std::num::NonZero::get)
}

fn bench(root: &Path, n: usize) -> Result<()> {
    let t = Instant::now();
    let entries = crate::dirs::scan(root).entries;
    let imgs: Vec<_> = entries.iter().filter(|e| e.kind == Kind::Image && e.is_jpeg()).cloned().collect();
    println!("scan: {} entries ({} jpeg) in {:.0} ms", entries.len(), imgs.len(), t.elapsed().as_secs_f64() * 1e3);
    let min_mp: f64 = std::env::var("ROSIER_MIN_MP").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let imgs: Vec<_> = imgs
        .into_par_iter()
        .filter(|e| {
            min_mp == 0.0
                || std::fs::read(&e.path)
                    .ok()
                    .and_then(|d| rosier_media::decoder::guard(&e.path, || rosier_media::turbo::dimensions(&d)).ok())
                    .is_some_and(|(w, h)| (f64::from(w) * f64::from(h)) / 1e6 >= min_mp)
        })
        .collect();
    let s = sample(&imgs, n);
    fn viewer(e: &Entry) -> Result<()> {
        rosier_media::picture::decode_image(e, 2560)?;
        Ok(())
    }
    for (name, f) in [
        ("image crate", generic as fn(&Entry) -> Result<()>),
        ("libjpeg-turbo scaled", turbo_path),
        ("viewer (fit 2560px)", viewer),
    ] {
        let t = Instant::now();
        let ok = s.iter().filter(|e| f(e).is_ok()).count();
        let one = t.elapsed().as_secs_f64();
        let t = Instant::now();
        rosier_media::files::side_by_side(s.iter().collect(), cores(), |e| _ = f(e));
        let all = t.elapsed().as_secs_f64();
        println!(
            "{name:22} 1 thread: {:6.2} ms/img ({ok}/{} ok) | all cores: {:6.0} img/s",
            one * 1e3 / s.len() as f64,
            s.len(),
            s.len() as f64 / all
        );
    }
    Ok(())
}

/// Builds the whole thumbnail cache up front (`rosier warm <dir>`).
fn warm(root: &Path) -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
    let t = Instant::now();
    let entries = crate::dirs::scan(root).entries;
    println!("scan: {} entries in {:.0} ms", entries.len(), t.elapsed().as_secs_f64() * 1e3);
    for kind in [Kind::Image, Kind::Video, Kind::Book] {
        let list: Vec<_> = entries.iter().filter(|e| e.kind == kind).collect();
        let (cached, generated, failed) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        let t = Instant::now();
        rosier_media::files::side_by_side(list.iter().collect(), cores(), |e| match load(e, thumb::SQUARE_PX) {
            Ok((_, Origin::Cache)) => _ = cached.fetch_add(1, Relaxed),
            Ok((_, Origin::Generated)) => _ = generated.fetch_add(1, Relaxed),
            Err(_) => _ = failed.fetch_add(1, Relaxed),
        });
        let s = t.elapsed().as_secs_f64();
        println!(
            "{kind:?}: {} files in {s:.1} s ({:.0}/s) - {} cached, {} generated, {} failed",
            list.len(),
            list.len() as f64 / s.max(1e-9),
            cached.into_inner(),
            generated.into_inner(),
            failed.into_inner()
        );
    }
    Ok(())
}

/// Groups thumbnail errors by message (`rosier failures <dir>`).
fn failures(root: &Path) -> Result<()> {
    let entries = crate::dirs::scan(root).entries;
    let errs = rosier_media::files::map_side_by_side(entries.iter().collect(), cores(), |e| {
        load(e, thumb::SQUARE_PX).err().map(|err| format!("{:?} ext={:?}: {err:#}", e.kind, e.path.extension()))
    });
    let errs = errs.into_iter().flatten();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for e in errs {
        let key: String = e.chars().take(140).collect();
        *counts.entry(key).or_default() += 1;
    }
    for (k, v) in counts {
        println!("{v:5}  {k}");
    }
    Ok(())
}

/// Prints how long each picture takes to open in the viewer at that long side,
/// and to become a tile (`rosier decode <long side> <file>...`).
fn decode(long: u32, files: &[String]) -> Result<()> {
    for f in files {
        let path = Path::new(f);
        let Some(kind) = media::kind_of(path) else { continue };
        let e = Entry { id: 0, path: path.to_path_buf(), kind, size: 0, mtime: 0, mtime_ns: 0 };
        let t = Instant::now();
        let d = match kind {
            // A video's frame as the player draws it, 1 s in.
            Kind::Video => {
                let (image, full) = rosier_media::mpv::grab(path, "1", long, true)?;
                rosier_media::picture::Decoded { image, full, frames: Vec::new(), more: false }
            }
            // What the viewer shows first: an animation's first frame.
            Kind::Image => rosier_media::picture::decode_first(&e, long)?,
            // A book: its cover.
            Kind::Book => {
                let pages = rosier_media::book::pages(path)?;
                rosier_media::picture::decode_image(&rosier_media::book::page_entry(&e, &pages[0]), long)?
            }
        };
        let view = t.elapsed();
        // ROSIER_DECODE_OUT: also save what the viewer would show, as PNG.
        if let Some(dir) = std::env::var_os("ROSIER_DECODE_OUT") {
            let mut rgba = d.image.pixels.clone();
            rosier_media::pixels::swap_red_blue(&mut rgba);
            let name = path.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
            image::RgbaImage::from_raw(d.image.width, d.image.height, rgba)
                .map(|img| img.save(Path::new(&dir).join(format!("{name}.png"))));
        }
        let t = Instant::now();
        let tile = thumb::make(&e, 320)?;
        let tile_t = t.elapsed();
        println!(
            "{:>12}: viewer {:>4}x{:<4} in {:>6.1} ms (full {}x{}), tile {}x{} in {:>6.1} ms",
            path.file_name().map_or_default(|n| n.to_string_lossy().into_owned()),
            d.image.width,
            d.image.height,
            view.as_secs_f64() * 1e3,
            d.full.0,
            d.full.1,
            tile.width,
            tile.height,
            tile_t.as_secs_f64() * 1e3
        );
    }
    Ok(())
}

/// Plays the largest videos under `dir` at once, the way the split view does,
/// and reports the delivered frame rate and CPU use (`rosier play <dir> [panes]
/// [secs] [WxH]`). No window is opened.
fn play(root: &Path, panes: usize, secs: u64, size: (u32, u32)) -> Result<()> {
    use rosier_media::video::{Msg, Video};
    let mut vids: Vec<_> = crate::dirs::scan(root).entries.into_iter().filter(|e| e.kind == Kind::Video).collect();
    vids.sort_by_key(|e| std::cmp::Reverse(e.size));
    let picked: Vec<_> = vids.into_iter().take(panes).collect();
    let mut handles = Vec::new();
    for e in &picked {
        let (v, rx) = Video::start(&e.path, true, true, 100.0, 1.0, 0.0)?;
        v.set_target(size.0, size.1);
        v.want_glass(false);
        handles.push((v, rx));
    }
    let start_cpu = cpu_seconds();
    let t = Instant::now();
    let mut first = vec![None::<f64>; handles.len()];
    let mut frames = vec![0usize; handles.len()];
    let mut dims = vec![(0u32, 0u32); handles.len()];
    while t.elapsed().as_secs() < secs {
        for (i, (_, rx)) in handles.iter().enumerate() {
            while let Ok(m) = rx.try_recv() {
                if let Msg::Frame { image: b, .. } = m {
                    first[i].get_or_insert(t.elapsed().as_secs_f64());
                    frames[i] += 1;
                    dims[i] = (b.width, b.height);
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let el = t.elapsed().as_secs_f64();
    let used = cpu_seconds() - start_cpu;
    for (i, e) in picked.iter().enumerate() {
        println!(
            "pane {}: {:.0} MB file, first frame after {:.0} ms, {:.1} fps delivered at {}x{}",
            i + 1,
            e.size as f64 / 1e6,
            first[i].unwrap_or(f64::NAN) * 1e3,
            frames[i] as f64 / el,
            dims[i].0,
            dims[i].1
        );
    }
    println!("cpu: {:.0}% of one core on average ({:.1} cores)", 100.0 * used / el, used / el);
    drop(handles);
    Ok(())
}

/// The user and system CPU time this process has used, in seconds.
#[cfg(unix)]
#[expect(unsafe_code, reason = "a call of the C library")]
fn cpu_seconds() -> f64 {
    // SAFETY: a struct of integers, for which all zeros is a value.
    let mut ru: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: getrusage only fills `ru`.
    let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, &raw mut ru) };
    assert_eq!(rc, 0, "getrusage: {}", std::io::Error::last_os_error());
    #[cfg_attr(
        target_os = "macos",
        expect(clippy::cast_lossless, reason = "microseconds are 32 bits wide on macOS only")
    )]
    let secs = |t: &libc::timeval| t.tv_sec as f64 + t.tv_usec as f64 / 1e6;
    secs(&ru.ru_utime) + secs(&ru.ru_stime)
}

/// The user and system CPU time this process has used, in seconds.
#[cfg(windows)]
#[expect(unsafe_code, reason = "a call of kernel32")]
fn cpu_seconds() -> f64 {
    // FILETIME: 100 ns intervals, split in two 32-bit halves.
    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn GetProcessTimes(
            process: *mut std::ffi::c_void,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
    }
    let (mut creation, mut exit, mut kernel, mut user) =
        (FileTime::default(), FileTime::default(), FileTime::default(), FileTime::default());
    // SAFETY: the handle is this process's own, and the four times are the
    // caller's.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut creation, &mut exit, &mut kernel, &mut user) };
    assert_ne!(ok, 0, "GetProcessTimes: {}", std::io::Error::last_os_error());
    let secs = |t: &FileTime| ((u64::from(t.high) << 32) | u64::from(t.low)) as f64 / 1e7;
    secs(&kernel) + secs(&user)
}

/// Subcommands this module adds when built with `--features devtools`.
pub const COMMANDS: &[&str] = &["bench", "warm", "failures", "index", "play", "decode"];

/// Runs one of `COMMANDS` with its arguments.
pub fn run_command(cmd: &str, args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    let root = std::path::PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    match cmd {
        "bench" => bench(&root, args.next().and_then(|s| s.parse().ok()).unwrap_or(500)),
        "warm" => warm(&root),
        "failures" => failures(&root),
        "index" => index(&root),
        "decode" => decode(root.to_str().and_then(|s| s.parse().ok()).unwrap_or(3840), &args.collect::<Vec<_>>()),
        _ => {
            let panes = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);
            let secs = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
            let size = args
                .next()
                .and_then(|s| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
                .unwrap_or((960, 540));
            play(&root, panes, secs, size)
        }
    }
}

/// Adds `<dir>` to the library in ROSIER_DB (or the default database), syncs
/// every folder and prints how long it took (`rosier index <dir>`).
fn index(root: &Path) -> Result<()> {
    use crate::db;
    use std::time::Instant;
    let db_path = crate::cli::database_path();
    let _lock = crate::cli::database_lock(&db_path)?;
    // This developer command builds a test library for benchmarks and screenshots.
    let mut conn = if db_path.try_exists()? {
        db::open(&db_path)?
    } else {
        let db = db::initialize(&db_path)?;
        eprintln!("rosier index: initialized {}", db.database_path().display());
        db
    };
    db::add_source(&conn, root)?;
    for src in db::sources(&conn)? {
        let t = Instant::now();
        let st = db::sync_source(&mut conn, &src)?;
        println!("sync {}: {:?} in {} ms", src.path.display(), st, t.elapsed().as_millis());
    }
    let t = Instant::now();
    let items = db::present_items(&conn)?;
    println!("load: {} items in {} ms", items.len(), t.elapsed().as_millis());
    Ok(())
}

/// Longest side `bench` decodes to, keeping the aspect ratio.
const THUMB_PX: u32 = 256;

/// Where a thumbnail came from, for `warm`'s counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Cache,
    Generated,
}

/// Returns a square thumbnail of `side` pixels for `e`, from the disk cache
/// when possible.
fn load(e: &Entry, side: u32) -> Result<(Bgra, Origin)> {
    if let Some(b) = thumb::cached(e, side) {
        return Ok((b, Origin::Cache));
    }
    Ok((thumb::make(e, side)?, Origin::Generated))
}
