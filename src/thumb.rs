//! Thumbnails: generate once (JPEG fast path, image crate fallback, libmpv for
//! video), keep them in a disk cache, and hand BGRA pixels to the UI.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::media::{Entry, Kind};
use crate::turbo::{self, Bgra};

/// Smallest side of the square grid thumbnails, used for tiles up to this
/// many pixels wide; larger tiles get 512 or 768 (see `side_for`).
pub const SQUARE_PX: u32 = 320;

pub fn cache_dir(side: u32) -> PathBuf {
    // Tests must not fill the user's own cache.
    #[cfg(test)]
    let base = std::env::temp_dir().join(format!("rosier-test-cache-{}", std::process::id()));
    #[cfg(not(test))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("rosier").join(format!("square-{side}"))
}

/// Caps how many non-JPEG images decode at once. PNGs cannot be decoded at
/// reduced size, and a burst of 32 full-size 8K PNGs took 7 GB of RAM.
struct Gate {
    busy: std::sync::Mutex<usize>,
    free: std::sync::Condvar,
}

static HEAVY: Gate = Gate { busy: std::sync::Mutex::new(0), free: std::sync::Condvar::new() };
const HEAVY_SLOTS: usize = 4;

struct Slot;

impl Gate {
    fn enter(&'static self) -> Slot {
        let mut n = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        while *n >= HEAVY_SLOTS {
            n = self.free.wait(n).unwrap_or_else(|e| e.into_inner());
        }
        *n += 1;
        Slot
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut n = HEAVY.busy.lock().unwrap_or_else(|e| e.into_inner());
        *n -= 1;
        HEAVY.free.notify_one();
    }
}

/// FNV-1a: stable across Rust versions, unlike `DefaultHasher`.
fn fnv1a(bytes: &[u8], mut h: u64) -> u64 {
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn cache_path(e: &Entry, side: u32) -> PathBuf {
    let mut h = fnv1a(e.path.as_os_str().as_encoded_bytes(), 0xcbf29ce484222325);
    h = fnv1a(&e.size.to_le_bytes(), h);
    h = fnv1a(&e.mtime.to_le_bytes(), h);
    let name = format!("{h:016x}");
    cache_dir(side).join(&name[..2]).join(format!("{name}.jpg"))
}

/// Resizes BGRA pixels so the longer side is at most `max_long`.
pub fn fit(b: Bgra, max_long: u32) -> Result<Bgra> {
    let long = b.width.max(b.height);
    if long <= max_long {
        return Ok(b);
    }
    let scale = max_long as f64 / long as f64;
    let w = ((b.width as f64 * scale).round() as u32).max(1);
    let h = ((b.height as f64 * scale).round() as u32).max(1);
    let src = Image::from_vec_u8(b.width, b.height, b.pixels, PixelType::U8x4)?;
    let mut dst = Image::new(w, h, PixelType::U8x4);
    // Pixels are opaque, so skip alpha premultiplication.
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)).use_alpha(false);
    Resizer::new().resize(&src, &mut dst, &opts)?;
    Ok(Bgra { width: w, height: h, pixels: dst.into_vec() })
}

fn decode_generic(data: &[u8]) -> Result<Bgra> {
    // Sniff the bytes: files named .jpg are sometimes PNGs and vice versa.
    let img = image::load_from_memory(data)?.into_rgba8();
    let (width, height) = img.dimensions();
    let mut pixels = img.into_raw();
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    Ok(Bgra { width, height, pixels })
}

/// Decodes an image file so its longer side is at most `max_long`.
pub fn decode_image(e: &Entry, max_long: u32) -> Result<Bgra> {
    let data = fs::read(&e.path)?;
    if data.is_empty() {
        bail!("empty file");
    }
    if data.starts_with(&[0xFF, 0xD8])
        && let Ok(b) = turbo::decode_scaled(&data, max_long)
    {
        return fit(b, max_long);
    }
    let _slot = HEAVY.enter();
    fit(decode_generic(&data)?, max_long)
}

/// Center-crops to a square and scales it to `side`.
pub fn square(b: Bgra, side: u32) -> Result<Bgra> {
    let short = b.width.min(b.height).max(1);
    let (x0, y0) = ((b.width - short) / 2, (b.height - short) / 2);
    let mut crop = Vec::with_capacity((short * short * 4) as usize);
    for y in y0..y0 + short {
        let row = (y * b.width + x0) as usize * 4;
        crop.extend_from_slice(&b.pixels[row..row + short as usize * 4]);
    }
    if short <= side {
        return Ok(Bgra { width: short, height: short, pixels: crop });
    }
    fit(Bgra { width: short, height: short, pixels: crop }, side)
}

/// Decodes so the *shorter* side is at least `side`, for square crops.
fn decode_for_square(e: &Entry, side: u32) -> Result<Bgra> {
    let data = fs::read(&e.path)?;
    if data.is_empty() {
        bail!("empty file");
    }
    if data.starts_with(&[0xFF, 0xD8])
        && let Ok((w, h)) = turbo::dimensions(&data)
    {
        let (long, short) = (w.max(h).max(1), w.min(h).max(1));
        let min_long = (side as u64 * long as u64).div_ceil(short as u64) as u32;
        if let Ok(b) = turbo::decode_scaled(&data, min_long) {
            return Ok(b);
        }
    }
    let _slot = HEAVY.enter();
    decode_generic(&data)
}

fn generate(e: &Entry, side: u32) -> Result<Bgra> {
    let full = match e.kind {
        Kind::Image => decode_for_square(e, side)?,
        // 10% in skips most intros and title cards; very short or odd files
        // fall back to the first frame. Twice the side on the long edge keeps
        // the short edge above `side` for anything up to 2:1.
        Kind::Video => crate::mpv::grab_frame(&e.path, "10%", side * 2)
            .or_else(|_| crate::mpv::grab_frame(&e.path, "0", side * 2))?,
    };
    square(full, side)
}

fn encode_jpeg(b: &Bgra) -> Result<Vec<u8>> {
    let mut rgb = Vec::with_capacity((b.width * b.height * 3) as usize);
    for px in b.pixels.as_chunks::<4>().0 {
        rgb.extend_from_slice(&[px[2], px[1], px[0]]);
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode(
        &rgb,
        b.width,
        b.height,
        image::ExtendedColorType::Rgb8,
    )?;
    Ok(out)
}

fn write_cache(path: &Path, jpeg: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    fs::File::create(&tmp)?.write_all(jpeg)?;
    fs::rename(tmp, path)?;
    Ok(())
}

/// The cached thumbnail, if there is one. Cheap: one small JPEG decode.
pub fn cached(e: &Entry, side: u32) -> Option<Bgra> {
    let data = fs::read(cache_path(e, side)).ok()?;
    turbo::decode_scaled(&data, u32::MAX).ok()
}

/// Generates a thumbnail and stores it in the cache.
pub fn make(e: &Entry, side: u32) -> Result<Bgra> {
    let b = generate(e, side)?;
    let jpeg = encode_jpeg(&b)?;
    // A failed cache write only costs speed next time.
    let _ = write_cache(&cache_path(e, side), &jpeg);
    Ok(b)
}

/// Whether making a thumbnail for `e` is slow or memory-hungry (video, or
/// an image format that cannot be decoded at reduced size).
pub fn is_heavy(e: &Entry) -> bool {
    e.kind == Kind::Video || !e.is_jpeg()
}

/// Square thumbnail size for tiles `tile_px` physical pixels wide.
pub fn side_for(tile_px: f32) -> u32 {
    if tile_px <= SQUARE_PX as f32 {
        SQUARE_PX
    } else if tile_px <= 512.0 {
        512
    } else {
        768
    }
}

#[cfg(test)]
mod tests {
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
    fn small_images_are_not_upscaled() {
        let s = square(Bgra { width: 3, height: 5, pixels: vec![9; 3 * 5 * 4] }, 320).unwrap();
        assert_eq!((s.width, s.height), (3, 3));
    }
}
