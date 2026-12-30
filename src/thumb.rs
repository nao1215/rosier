//! Thumbnails. Each is made once, kept in a disk cache and handed to the UI as
//! BGRA pixels.
//!
//! libjpeg-turbo decodes JPEG, libmpv video, AVIF, HEIC and PFM, the jxl crate
//! JPEG XL, and the image crate most other pictures.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::dirs::cache_root;
use crate::media::{Entry, Kind};
use crate::pixels::Bgra;
use crate::resize::{cut, square};
use crate::turbo;

mod decode;
mod gate;
mod shape;

pub use shape::{decoded_shape, header_shape};

pub(crate) use decode::tiff_rows;
pub use decode::{Decoded, decode_first, decode_first_for_tile, decode_image, decode_zoomed};
use decode::{checker_under, decode_for_square, may_be_transparent};

pub(crate) use gate::Gate;
use gate::HEAVY_BUDGET;

/// Smallest side of the square grid thumbnails on the disk, used for tiles up
/// to this many pixels wide. Larger tiles get 512 or 768 (see `side_for`).
pub const SQUARE_PX: u32 = 320;

/// The size held in memory for tiles no wider than this. On the disk they are
/// 320 pixels still.
///
/// A window full of them shows 170. At 320 pixels each the budget held little
/// more, so Page Down held down ran ahead of what could be kept ready.
const SMALL_PX: u32 = 160;

/// The size on the disk of thumbnails held at `side`.
fn on_disk(side: u32) -> u32 {
    if px(side) == SMALL_PX { side & WHOLE | SQUARE_PX } else { side }
}

/// Set on a thumbnail size for the whole picture instead of its middle square,
/// for the justified grid's tiles. The picture is `px` tall and as wide as its
/// shape (cropped past 3:1).
pub const WHOLE: u32 = 1 << 31;

/// The pixels of a thumbnail size: the square's side, or the whole
/// picture's height.
pub fn px(side: u32) -> u32 {
    side & !WHOLE
}

fn cache_dir(side: u32) -> PathBuf {
    if side & WHOLE != 0 {
        return cache_root().join(format!("whole-{}", px(side)));
    }
    // "-v2": thumbnails since EXIF orientation is applied. Older ones may
    // be sideways, so they are not reused (see `remove_old_cache`).
    cache_root().join(format!("square-{side}-v2"))
}

/// Deletes thumbnail folders from before EXIF orientation was applied.
pub fn remove_old_cache() {
    let Some(root) = cache_dir(SQUARE_PX).parent().map(Path::to_path_buf) else { return };
    for side in [SQUARE_PX, 512, 768] {
        let _ = fs::remove_dir_all(root.join(format!("square-{side}")));
    }
}

static HEAVY: Gate = Gate::new(HEAVY_BUDGET);
#[cfg(test)]
thread_local! {
    static ENTERED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}
/// The gate for mpv's grabs for thumbnails (video frames, and the HEIC, AVIF
/// and PFM pictures it decodes). Each costs one, and as many go at once as the
/// decoder helpers set aside for thumbnails.
static MPV: std::sync::LazyLock<Gate> = std::sync::LazyLock::new(|| Gate::new(crate::mpv::thumbnail_helpers() as u64));

/// The FNV-1a hash of `bytes`, going on from `h`. It is stable across Rust
/// versions, unlike `DefaultHasher`.
fn fnv1a(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn cache_path(e: &Entry, side: u32) -> PathBuf {
    cache_path_turned(e, side, crate::turn::of(&e.path))
}

/// [`cache_path`] for the picture turned `q` quarters (Ctrl+R).
///
/// Each turn has a name of its own, so a thumbnail made as the picture was
/// turned, or under a turn since forgotten, is never shown for another.
fn cache_path_turned(e: &Entry, side: u32, q: u8) -> PathBuf {
    let mut h = fnv1a(e.path.as_os_str().as_encoded_bytes(), 0xcbf29ce484222325);
    h = fnv1a(&e.size.to_le_bytes(), h);
    h = fnv1a(&e.mtime.to_le_bytes(), h);
    // Pictures libmpv decodes (AVIF, HEIC, JPEG XL) are tone-mapped when
    // HDR now: their thumbnails made before that, blown out, are made again
    // once under a new name.
    if e.decoded_by_mpv() {
        h = fnv1a(b"tone-mapped", h);
    }
    // And those whose color profile was left out before (see `mpv::grab`),
    // or, in a Photoshop file, a saved selection taken for transparency.
    if crate::media::ext_lower(&e.path).is_some_and(|x| ["heic", "heif", "avif", "psd"].contains(&x.as_str())) {
        h = fnv1a(b"profile", h);
    }
    // And those whose transparency was.
    if crate::media::ext_lower(&e.path).is_some_and(|x| x == "avif") {
        h = fnv1a(b"alpha", h);
    }
    if q != 0 {
        h = fnv1a(&[b'q', q], h);
    }
    let name = format!("{h:016x}");
    cache_dir(side).join(&name[..2]).join(format!("{name}.jpg"))
}

fn generate(e: &Entry, side: u32) -> Result<Bgra> {
    let (whole, side) = (side & WHOLE != 0, px(side));
    // What is kept on the disk has no transparency.
    let picture = |e: &Entry| -> Result<Bgra> {
        let mut b = decode_for_square(e, side)?;
        if may_be_transparent(e) {
            checker_under(&mut b);
        }
        Ok(b)
    };
    let full = match e.kind {
        Kind::Image => picture(e)?,
        // 10% in skips most intros and title cards; very short or odd files
        // fall back to the first frame. Twice the side on the long edge keeps
        // the short edge above `side` for anything up to 2:1.
        Kind::Video => {
            let _slot = MPV.enter(1);
            crate::mpv::grab_frame(&e.path, crate::video::STILL_AT, side * 2)
                .or_else(|_| crate::mpv::grab_frame(&e.path, "0", side * 2))?
        }
        // A book's tile is its cover.
        // Its page's name and the cover from one opening of the book.
        Kind::Book => {
            crate::book::hold(&e.path, || picture(&crate::book::page_entry(e, &crate::book::first_page(&e.path)?)))?
        }
    };
    if whole { whole_picture(full, side) } else { square(full, side) }
}

/// `page` scaled down to fit a tile `w` x `h` pixels and placed in its middle,
/// whole, the rest clear. This is a page of a book whose tile flips through it.
///
/// A narrow justified tile gets a narrow frame, not a square one shrunk into
/// it.
pub fn on_tile(page: &Bgra, w: u32, h: u32) -> Result<Bgra> {
    let (w, h) = (w.max(1), h.max(1));
    let k = (f64::from(w) / f64::from(page.width.max(1))).min(f64::from(h) / f64::from(page.height.max(1))).min(1.0);
    let size = (
        ((f64::from(page.width) * k).round() as u32).clamp(1, w),
        ((f64::from(page.height) * k).round() as u32).clamp(1, h),
    );
    let fitted = cut(page, [0.0, 0.0, 1.0, 1.0], size, false)?;
    let (x0, y0) = ((w - size.0) / 2, (h - size.1) / 2);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..size.1 {
        let src = (y * size.0 * 4) as usize;
        let dst = (((y0 + y) * w + x0) * 4) as usize;
        pixels[dst..dst + (size.0 * 4) as usize].copy_from_slice(&fitted.pixels[src..src + (size.0 * 4) as usize]);
    }
    Ok(Bgra { width: w, height: h, pixels })
}

/// Scales to `height` px tall (never up), cropping the middle of anything
/// wider than 3:1 or narrower than 1:3, as the justified grid shows it.
fn whole_picture(b: Bgra, height: u32) -> Result<Bgra> {
    let (w, h) = (b.width.max(1), b.height.max(1));
    let (cw, ch) = (w.min(h * 3), h.min(w * 3));
    let k = (f64::from(height) / f64::from(ch)).min(1.0);
    if (cw, ch) == (w, h) && k == 1.0 {
        return Ok(b);
    }
    let size = (((f64::from(cw) * k).round() as u32).max(1), ((f64::from(ch) * k).round() as u32).max(1));
    let (l, t) = ((w - cw) as f32 / 2.0 / w as f32, (h - ch) as f32 / 2.0 / h as f32);
    cut(&b, [l, t, l + cw as f32 / w as f32, t + ch as f32 / h as f32], size, false)
}

fn write_cache(path: &Path, jpeg: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    Ok(crate::files::write_whole(path, jpeg, false)?)
}

/// The cached thumbnail, if there is one. This is cheap, one small JPEG decode.
pub fn cached(e: &Entry, side: u32) -> Option<Bgra> {
    let disk = on_disk(side);
    let data = fs::read(cache_path(e, disk)).ok()?;
    crate::decoder::guard(&e.path, || {
        if side == disk {
            return turbo::decode_scaled(&data, u32::MAX);
        }
        let (w, h) = turbo::dimensions(&data)?;
        made_small(turbo::decode_scaled(&data, small(w, h).map_or(u32::MAX, |(w, h)| w.max(h)))?)
    })
    .ok()
}

/// Where the larger thumbnails of the shape of `side` would be on the disk.
fn larger(e: &Entry, side: u32, q: u8) -> impl Iterator<Item = PathBuf> {
    let sizes = [512, 768].into_iter().filter(move |&s| s > px(side));
    sizes.map(move |s| cache_path_turned(e, side & WHOLE | s, q))
}

/// Whether the thumbnail of `e` at `side` is made of a larger one, without
/// reading the file.
pub fn has_larger(e: &Entry, side: u32) -> bool {
    larger(e, on_disk(side), crate::turn::of(&e.path)).any(|p| p.exists())
}

/// A thumbnail of `e` turned `q` quarters at `side`, from a larger one of the
/// same shape made before. The tiles were made smaller since, and the file
/// itself takes many times longer to read.
fn from_larger(e: &Entry, side: u32, q: u8) -> Option<Bgra> {
    let data = larger(e, side, q).find_map(|p| fs::read(p).ok())?;
    crate::decoder::guard(&e.path, || {
        let b = turbo::decode_scaled(&data, u32::MAX)?;
        // Made of a small picture, it is no larger than what is wanted.
        if b.height <= px(side) {
            return Ok(b);
        }
        let wide = (u64::from(b.width) * u64::from(px(side)) / u64::from(b.height)).max(1) as u32;
        crate::resize::cut(&b, [0.0, 0.0, 1.0, 1.0], (wide, px(side)), false)
    })
    .ok()
}

/// The size a thumbnail `w` x `h` on the disk is held at for `SMALL_PX`, unless
/// it is as small already.
///
/// The number of thumbnails kept in memory counts on it. 300 x 300 pictures
/// held as they were took 3.5 times the budget.
fn small(w: u32, h: u32) -> Option<(u32, u32)> {
    let wide = (u64::from(w) * u64::from(SMALL_PX)).div_ceil(u64::from(h.max(1)));
    (h > SMALL_PX).then_some((wide as u32, SMALL_PX))
}

/// `b` at the size `small` gives.
fn made_small(b: Bgra) -> Result<Bgra> {
    match small(b.width, b.height) {
        Some(size) => crate::resize::cut(&b, [0.0, 0.0, 1.0, 1.0], size, false),
        None => Ok(b),
    }
}

/// Deletes the cached thumbnails of `e` (the file as it was), of every
/// size.
pub fn forget(e: &Entry) {
    for side in [SQUARE_PX, 512, 768] {
        for q in 0..crate::turn::ALL {
            let _ = fs::remove_file(cache_path_turned(e, side, q));
            let _ = fs::remove_file(cache_path_turned(e, side | WHOLE, q));
        }
    }
}

/// [`forget`] for files that left the library, on a thread of its own. No one
/// waits for it.
pub fn forget_all(files: Vec<Entry>) {
    if !files.is_empty() {
        std::thread::spawn(move || files.iter().for_each(forget));
    }
}

/// Generates a thumbnail and stores it in the cache.
#[cfg(any(test, feature = "devtools"))]
pub fn make(e: &Entry, side: u32) -> Result<Bgra> {
    make_kept(e, side, true)
}

/// `make`, with the thumbnail written to the disk cache only when `keep`. What
/// is looked at in private mode leaves no picture behind.
pub fn make_kept(e: &Entry, side: u32, keep: bool) -> Result<Bgra> {
    crate::decoder::guard(&e.path, || make_inner(e, side, keep))
}

/// Whether the file of `e` was written over since it was listed, within the
/// same second and at the same size.
///
/// Its thumbnail then has the same name, and one of the old picture would be
/// shown for the new. Not known for a page in a book, which has no file of its
/// own.
fn written_over(e: &Entry) -> bool {
    let Ok(md) = fs::metadata(&e.path) else { return false };
    let since = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    let (mtime, mtime_ns) = since.map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    md.len() == e.size && mtime == e.mtime && e.mtime_ns != 0 && mtime_ns != 0 && mtime_ns != e.mtime_ns
}

// What a test does on this thread between a thumbnail's making and keeping.
#[cfg(test)]
std::thread_local! { static MADE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) }; }

/// The files with a thumbnail on the disk, for the tests to see that some have none.
#[cfg(test)]
pub static KEPT: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

fn make_inner(e: &Entry, side: u32, keep: bool) -> Result<Bgra> {
    // Turned while it was made (Ctrl+R), which of the two turns it has is
    // not known: it is not kept, and is made again under the new one.
    let q = crate::turn::of(&e.path);
    let disk = on_disk(side);
    let path = cache_path_turned(e, disk, q);
    let b = match from_larger(e, disk, q) {
        Some(b) => b,
        None => generate(e, disk)?,
    };
    #[cfg(test)]
    MADE.with_borrow_mut(|f| f.take().map(|f| f()));
    if keep && crate::turn::of(&e.path) == q && !written_over(e) {
        let jpeg = turbo::encode(&b, 82)?;
        #[cfg(test)]
        KEPT.lock().unwrap().push(e.path.clone());
        // A failed cache write only costs speed next time.
        let _ = write_cache(&path, &jpeg);
    }
    if side == disk { Ok(b) } else { made_small(b) }
}

/// Reads what making the thumbnail of the picture `e` will read, for a hard
/// disk, where files are read in turn. Returns how many bytes that was.
pub fn read_ahead(e: &Entry) -> u64 {
    let raw = crate::media::ext_lower(&e.path).is_some_and(|ext| crate::formats::RAW.contains(&ext.as_str()));
    if raw
        && let Ok(Some((preview, _))) = crate::decoder::guard(&e.path, || Ok(crate::formats::raw_preview_in(&e.path)))
    {
        return preview.len() as u64;
    }
    // Only a few pieces of it are read, wherever they are.
    if crate::layered::is_layered(&e.path) {
        return 0;
    }
    crate::disk::into_cache(&e.path)
}

/// Whether making a thumbnail for `e` is slow or memory-hungry, as for a video,
/// a book, or an image format that cannot be decoded at reduced size.
pub fn is_heavy(e: &Entry) -> bool {
    e.kind == Kind::Video || !e.is_jpeg()
}

/// Thumbnail size for tiles `tile_px` physical pixels wide.
pub fn side_for(tile_px: f32) -> u32 {
    if tile_px <= SMALL_PX as f32 {
        SMALL_PX
    } else if tile_px <= SQUARE_PX as f32 {
        SQUARE_PX
    } else if tile_px <= 512.0 {
        512
    } else {
        768
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod orientation_tests;
