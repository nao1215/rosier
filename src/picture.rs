//! Decoding a picture, a page or a frame of a video, for the viewer or a tile.
//!
//! libjpeg-turbo decodes JPEG, libmpv video, AVIF, HEIC and PFM, the jxl crate
//! JPEG XL, and the image crate most other pictures.

use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;

use anyhow::{Result, bail};

use crate::archive::PageSize;
use crate::media::Entry;
use crate::pixels::Bgra;
use crate::resize::fit;
use crate::{orient, turbo};

mod gate;
mod shape;

pub use gate::{Gate, HEAVY_BUDGET, MPV};
use gate::{HEAVY, Slot};
pub(crate) use gate::{HEAVY_SLOTS, Turn, decode_cost};
pub use shape::header_shape;

/// The most a picture's decoded pixels may take. The image crate checks a
/// limit like this only in `ImageReader::decode`, and rosier decodes through
/// `DynamicImage::from_decoder`, which does not.
pub const MAX_DECODED_BYTES: u64 = 1 << 30;

/// Decodes a picture the image crate reads.
///
/// The bytes decide the format, because files named .jpg are sometimes PNGs and
/// the other way round. `ext` is the file's extension, used only when the bytes
/// name no format, as with TGA, which has no signature.
pub fn decode_generic(data: &[u8], ext: Option<&str>) -> Result<Bgra> {
    use image::ImageDecoder as _;
    if let Some(raw) = crate::pngfast::read(data, MAX_DECODED_BYTES) {
        return Ok(crate::icc::correct(data, raw.into_bgra()));
    }
    // JPEG 2000 is read by hayro-jpeg2000, which the image crate finds by
    // its first bytes once this has run.
    hayro_jpeg2000::integration::register_decoding_hook();
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format()?;
    if reader.format().is_none()
        && let Some(f) = ext.and_then(image::ImageFormat::from_extension)
    {
        reader.set_format(f);
    }
    let format = reader.format();
    let mut decoder = reader.into_decoder()?;
    if decoder.total_bytes() > MAX_DECODED_BYTES {
        let (w, h) = decoder.dimensions();
        anyhow::bail!("{w}x{h} is too large to decode");
    }
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    let img = match img {
        // OpenEXR and Radiance HDR hold linear light, often brighter than
        // white.
        image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_) => {
            crate::linear::to_srgb8(img.into_rgba32f(), format == Some(image::ImageFormat::OpenExr))
        }
        img => img.into_rgba8(),
    };
    let (width, height) = img.dimensions();
    Ok(crate::icc::correct(data, Bgra::from_rgba(width, height, img.into_raw())))
}

/// A picture decoded for the viewer, and its full upright size.
pub struct Decoded {
    /// The picture, or the first frame of an animation.
    pub image: Bgra,
    pub full: (u32, u32),
    /// Every frame of an animated GIF, WebP or PNG and how long it shows. Empty
    /// for a still picture.
    pub frames: Vec<(Bgra, std::time::Duration)>,
    /// Whether this is an animation of which only the first frame was decoded
    /// (`decode_first`). `decode_image` gives every frame.
    pub more: bool,
}

/// Puts a checkerboard, the usual sign of "nothing here", under the transparent
/// parts of `b`, and leaves it opaque.
///
/// Drawn straight on the black stage, a logo or cut-out vanished into it. The
/// squares are a fixed share of the picture, so they look the same size
/// whatever it is decoded at.
pub fn checker_under(b: &mut Bgra) {
    if !b.pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 255) {
        return;
    }
    const LIGHT: u32 = 0x5a;
    const DARK: u32 = 0x40;
    let sq = (b.width.max(b.height) / 48).max(4);
    let w = b.width as usize;
    for (k, p) in b.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let a = u32::from(p[3]);
        if a == 255 {
            continue;
        }
        let (x, y) = ((k % w) as u32, (k / w) as u32);
        let bg = if ((x / sq) + (y / sq)).is_multiple_of(2) { LIGHT } else { DARK };
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + bg * (255 - a)) / 255) as u8;
        }
        p[3] = 255;
    }
}

/// Decodes an image file so its longer side is at most `max_long`.
pub fn decode_image(e: &Entry, max_long: u32) -> Result<Decoded> {
    decode_with(e, max_long, true, PageSize::Viewer)
}

/// `decode_image` for a picture zoomed in on. A PDF page is drawn anew
/// `max_long` pixels long, so its text stays sharp.
pub fn decode_zoomed(e: &Entry, max_long: u32) -> Result<Decoded> {
    decode_with(e, max_long, true, PageSize::Long(max_long))
}

/// Like `decode_image`, but an animated GIF, WebP or PNG gives only its first
/// frame, with `more` set. A hundred frames take a second to decode, and the
/// first one can show long before.
pub fn decode_first(e: &Entry, max_long: u32) -> Result<Decoded> {
    decode_with(e, max_long, false, PageSize::Viewer)
}

/// `decode_first` for a page a book's tile flips through, `long` pixels on its
/// longer side at most. A PDF page is drawn near that size, not at the viewer's
/// 2400 px.
pub fn decode_first_for_tile(e: &Entry, long: u32) -> Result<Decoded> {
    decode_with(e, long, false, PageSize::Short(long))
}

/// Decodes for `decode_image`, `decode_zoomed` and `decode_first`. `page` is
/// the size a drawn page (a PDF's) is drawn at.
fn decode_with(e: &Entry, max_long: u32, all_frames: bool, page: PageSize) -> Result<Decoded> {
    // Half of a wide page: the page at twice the size, so the half cut from
    // it still has `max_long` across and is not enlarged on screen.
    let halved = half(e).is_some();
    let max_long = if halved { max_long.saturating_mul(2) } else { max_long };
    let page = match page {
        PageSize::Long(long) if halved => PageSize::Long(long.saturating_mul(2)),
        page => page,
    };
    // The viewer's grabs take the foreground helpers, not the thumbnails'
    // share, so a page of HEIC tiles does not hold up the picture opened.
    let d = if e.decoded_by_mpv() {
        let (mut image, full) = grab(e, max_long, true)?;
        if may_be_transparent(e) {
            checker_under(&mut image);
        }
        Decoded::still(image, full)
    } else {
        let mut d = decode_still(e, DecodeFor::Viewer { max_long, all_frames, page })?;
        if d.frames.is_empty() && !d.more && may_be_transparent(e) {
            checker_under(&mut d.image);
        }
        d
    };
    Ok(turned(e, d))
}

/// The picture `e`, one that libmpv decodes, and its full size (see
/// `mpv::grab`). A page of a book is put in a file of its own for it.
fn grab(e: &Entry, max_long: u32, viewer: bool) -> Result<(Bgra, (u32, u32))> {
    if e.path.is_file() {
        return crate::mpv::grab(&e.path, "0", max_long, viewer);
    }
    let data = crate::book::read_picture_at(&e.path, PageSize::Viewer)?.into_bytes();
    let page = crate::loose_page::LoosePage::new(&data, &crate::media::ext_lower(&e.path).unwrap_or_default())?;
    crate::mpv::grab(page.path(), "0", max_long, viewer)
}

/// The half of a wide book page the entry names (see `book::half_of`),
/// Some(true) for the right and Some(false) for the left. None for a whole
/// picture.
///
/// The marker counts only right after the book's own file, so a real folder
/// named "#left" is not taken for one.
pub fn half(e: &Entry) -> Option<bool> {
    let mut book = std::path::PathBuf::new();
    for c in e.path.components() {
        let k = crate::book::HALVES.iter().position(|h| c.as_os_str() == *h);
        if let Some(k) = k.filter(|_| book.is_file()) {
            return Some(k == 1);
        }
        book.push(c);
    }
    None
}

/// The left or right half of `b`.
pub fn half_cut(b: Bgra, right: bool) -> Bgra {
    let (w, h) = (b.width as usize, b.height as usize);
    // An odd width gives its middle column to both halves, so no line of
    // the drawing is lost between them.
    let half = w.div_ceil(2).max(1);
    let x0 = if right { w - half } else { 0 };
    let mut pixels = Vec::with_capacity(half * h * 4);
    for y in 0..h {
        pixels.extend_from_slice(&b.pixels[(y * w + x0) * 4..(y * w + x0 + half) * 4]);
    }
    Bgra { width: half as u32, height: b.height, pixels }
}

/// `d` cut to the half its page name asks for (see `half`) and turned as the
/// user turned the picture (Ctrl+R), every frame of it.
fn turned(e: &Entry, mut d: Decoded) -> Decoded {
    let empty = || Bgra { width: 0, height: 0, pixels: Vec::new() };
    if let Some(right) = half(e) {
        d.image = half_cut(std::mem::replace(&mut d.image, empty()), right);
        d.full = (d.full.0.div_ceil(2).max(1), d.full.1);
    }
    let q = crate::turn::of(&e.path);
    if q == 0 {
        return d;
    }
    d.image = crate::turn::apply(std::mem::replace(&mut d.image, empty()), q);
    d.full = crate::turn::size(d.full, q);
    for (frame, _) in &mut d.frames {
        *frame = crate::turn::apply(std::mem::replace(frame, empty()), q);
    }
    d
}

/// Whether a picture's format can hold transparency at all. JPEG, camera RAW and what mpv
/// decodes but for HEIF come out opaque, so their pixels are not looked at.
pub fn may_be_transparent(e: &Entry) -> bool {
    let ext = crate::media::ext_lower(&e.path).unwrap_or_default();
    let ext = ext.as_str();
    let opaque = e.decoded_by_mpv() && !matches!(ext, "avif" | "heic" | "heif");
    !(opaque || crate::media::JPEG.contains(&ext) || crate::formats::RAW.contains(&ext))
}

/// What a still picture is decoded for. JPEG crops need enough pixels on the
/// short side. Only the viewer fits the final picture and tries animation
/// decoding before the generic path.
pub enum DecodeFor {
    /// `page` is as in `decode_with`.
    Viewer {
        max_long: u32,
        all_frames: bool,
        page: PageSize,
    },
    Square(u32),
}

/// The TIFF file `e`, when its thumbnail of `side` can be shrunk as its rows
/// are read from the disk, so it does not hold the file.
pub(crate) fn tiff_rows(e: &Entry, side: u32) -> Option<crate::tiffrows::Rows<std::io::BufReader<fs::File>>> {
    if !is_tiff(&e.path) {
        return None;
    }
    let rows = crate::tiffrows::Rows::open(std::io::BufReader::new(fs::File::open(&e.path).ok()?))?;
    rows.shrinks(side).then_some(rows)
}

fn is_tiff(path: &Path) -> bool {
    crate::media::ext_lower(path).is_some_and(|ext| ext == "tif" || ext == "tiff")
}

/// The thumbnail of `rows`, upright, which can be shrunk to `side`.
fn shrunk_tiff<R: std::io::BufRead + std::io::Seek>(
    mut rows: crate::tiffrows::Rows<R>,
    side: u32,
    purpose: &DecodeFor,
) -> Result<Decoded> {
    let _slot = purpose.enter(rows.held());
    let (mut b, full) = rows.shrunk(side).ok_or_else(|| anyhow::anyhow!("too small to shrink"))??;
    if let Some(icc) = rows.profile() {
        crate::icc::to_srgb(&mut b, &icc);
    }
    let o = rows.orientation();
    purpose.still(orient::apply(b, o), orient::upright_size(full, o))
}

fn decode_still(e: &Entry, purpose: DecodeFor) -> Result<Decoded> {
    // A tile's PDF page is drawn at the tile's size.
    let page = match purpose {
        DecodeFor::Square(side) => PageSize::Short(side),
        DecodeFor::Viewer { page, .. } => page,
    };
    // A RAW file is read for its preview, a few MB of 30 or more, when its
    // directories say where that is.
    if crate::media::ext_lower(&e.path).is_some_and(|ext| crate::formats::RAW.contains(&ext.as_str()))
        && let Ok(Some((jpeg, orientation))) =
            crate::decoder::guard(&e.path, || Ok(crate::formats::raw_preview_in(&e.path)))
    {
        return crate::decoder::guard(&e.path, || {
            let (b, full) = decode_preview(&jpeg, orientation, &purpose)?;
            purpose.still(b, full)
        });
    }
    if let DecodeFor::Square(side) = purpose
        && let Some(rows) = tiff_rows(e, side)
    {
        // Broken, it is so for the image crate too, which reads the same
        // strips, and the file whole for it.
        return crate::decoder::guard(&e.path, AssertUnwindSafe(|| shrunk_tiff(rows, side, &purpose)));
    }
    if crate::layered::is_layered(&e.path) && e.path.is_file() {
        return crate::decoder::guard(&e.path, || decode_still_data(e, purpose, &crate::layered::merged_in(&e.path)?));
    }
    let picture = crate::book::read_picture_at(&e.path, page)?;
    // A decoder that panics (tiff 0.11.3 asserts on tiled TIFFs with
    // separate color planes) leaves this one file unreadable, nothing more.
    // mpv is no fallback there: FFmpeg decodes those files to black.
    crate::decoder::guard(&e.path, || match picture {
        crate::archive::Picture::Encoded(data) => decode_still_data(e, purpose, &data),
        crate::archive::Picture::Rendered(page) => {
            let (width, height) = (page.width().into(), page.height().into());
            let mut pixels = page.take_rgba8(hayro::vello_cpu::peniko::ImageAlphaType::AlphaPremultiplied);
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
                pixel[3] = 255;
            }
            purpose.still(Bgra { width, height, pixels }, (width, height))
        }
    })
}

pub fn decode_still_data(e: &Entry, purpose: DecodeFor, data: &[u8]) -> Result<Decoded> {
    if data.is_empty() {
        bail!("empty file");
    }
    if data.starts_with(&[0xFF, 0xD8])
        && let Ok((w, h)) = turbo::dimensions(data)
    {
        let min_long = match purpose {
            DecodeFor::Viewer { max_long, .. } => max_long,
            DecodeFor::Square(side) => {
                let (long, short) = (w.max(h).max(1), w.min(h).max(1));
                (u64::from(side) * u64::from(long)).div_ceil(u64::from(short)) as u32
            }
        };
        if let Ok(b) = purpose.jpeg(data, min_long) {
            let b = crate::icc::correct(data, b);
            let orientation = orient::jpeg_orientation(data);
            // Orientations 5 to 8 turn the picture a quarter.
            let full = orient::upright_size((w, h), orientation);
            return purpose.still(orient::apply(b, orientation), full);
        }
    }
    // A PNG thumbnail is shrunk as it is read (see crate::pngscale). One it
    // cannot shrink (interlaced, turned by eXIf, too small or too large) or
    // that fails there is decoded whole below, which says why it failed.
    if let DecodeFor::Square(side) = purpose
        && let Some(Ok((b, full))) = crate::pngscale::decode(data, side)
    {
        return purpose.still(crate::icc::correct(data, b), full);
    }
    if let DecodeFor::Square(side) = purpose
        && is_tiff(&e.path)
        && let Some(rows) = crate::tiffrows::Rows::open(std::io::Cursor::new(data))
        && rows.shrinks(side)
        && let Ok(d) = shrunk_tiff(rows, side, &purpose)
    {
        return Ok(d);
    }
    let min_long = purpose.least_long();
    if let Some(b) = decode_other(e, data, &purpose) {
        let (b, full) = b?;
        return purpose.still(b, full);
    }
    if crate::jxl::is_jxl(data) {
        return decode_jxl(e, data, &purpose);
    }
    if crate::formats::is_webp(data) {
        let slot = purpose.enter(crate::formats::webp_cost(data, min_long));
        if let Some(r) = crate::formats::decode_webp(data, min_long) {
            let (b, full) = r?;
            let (b, full) = orient::webp_upright(data, crate::icc::correct(data, b), full);
            return purpose.still(b, full);
        }
        // An animation: it takes its own share below.
        drop(slot);
    }
    // Every frame of an animation is held at once: its size says too little.
    let cost = match purpose {
        DecodeFor::Viewer { all_frames: true, .. } => HEAVY_BUDGET / HEAVY_SLOTS,
        _ => decode_cost(data),
    };
    let _slot = purpose.enter(cost);
    if let DecodeFor::Viewer { max_long, all_frames, .. } = purpose {
        if !all_frames && let Ok(Some((image, full))) = crate::anim::first(data, max_long) {
            return Ok(Decoded { image, full, frames: Vec::new(), more: true });
        }
        if let Ok(Some(a)) = crate::anim::decode(data, max_long) {
            return Ok(Decoded { image: a.frames[0].0.clone(), full: a.full, frames: a.frames, more: false });
        }
    }
    let ext = crate::media::ext_lower(&e.path);
    let b = match is_tiff(&e.path).then(|| crate::tiffrows::whole(data, MAX_DECODED_BYTES)).flatten() {
        Some(Ok(b)) => {
            let o = crate::tiffrows::Rows::open(std::io::Cursor::new(data)).map_or(1, |rows| rows.orientation());
            crate::icc::correct(data, orient::apply(b, o))
        }
        // Left to the image crate, which also says what is wrong with it.
        _ => decode_generic(data, ext.as_deref())?,
    };
    let full = (b.width, b.height);
    purpose.still(b, full)
}

/// Decodes the JPEG XL picture `data` of `e`. What the jxl crate does not read
/// (CMYK, or splines past its limit) is left to libmpv, whose FFmpeg may.
fn decode_jxl(e: &Entry, data: &[u8], purpose: &DecodeFor) -> Result<Decoded> {
    let viewer = matches!(purpose, DecodeFor::Viewer { .. });
    let (w, h) = crate::jxl::upright_size(data).unwrap_or_default();
    let slot = purpose.enter(u64::from(w) * u64::from(h) * 8);
    // Thumbnails are made many at a time, so each takes one core.
    let threads = if viewer { rayon::current_num_threads().min(8) } else { 1 };
    match crate::jxl::decode(data, threads, MAX_DECODED_BYTES) {
        Ok(b) => {
            let full = (b.width, b.height);
            purpose.still(b, full)
        }
        Err(error) => {
            drop(slot);
            let (b, full) = grab(e, purpose.least_long(), viewer).map_err(|_| error)?;
            Ok(Decoded::still(b, full))
        }
    }
}

/// Decodes so the *shorter* side is at least `side`, for square crops.
pub fn decode_for_square(e: &Entry, side: u32) -> Result<Bgra> {
    let b = if e.decoded_by_mpv() {
        let _slot = MPV.enter(1);
        grab(e, side * 2, false)?.0
    } else {
        decode_still(e, DecodeFor::Square(side))?.image
    };
    let b = match half(e) {
        Some(right) => half_cut(b, right),
        None => b,
    };
    Ok(crate::turn::apply(b, crate::turn::of(&e.path)))
}

/// Decodes SVG, camera raw and Photoshop files, by extension (None for others).
/// SVGs are drawn at the long side wanted, and a raw file's JPEG preview is
/// decoded at reduced size when that is enough.
fn decode_other(e: &Entry, data: &[u8], purpose: &DecodeFor) -> Option<Result<(Bgra, (u32, u32))>> {
    use crate::formats;
    let min_long = purpose.least_long();
    let ext = crate::media::ext_lower(&e.path)?;
    let sized = |b: Bgra| {
        let full = (b.width, b.height);
        (b, full)
    };
    Some(match ext.as_str() {
        "svg" => formats::decode_svg(data, min_long).map(sized),
        "psd" => {
            let _slot = purpose.enter(HEAVY_BUDGET / HEAVY_SLOTS);
            formats::decode_psd(data).map(sized)
        }
        e if formats::RAW.contains(&e) => match formats::raw_preview(data) {
            Some((jpeg, orientation)) => decode_preview(jpeg, orientation, purpose),
            None => Err(anyhow::anyhow!("no preview in the raw file")),
        },
        _ => return None,
    })
}

/// The JPEG preview of a raw file, upright, and its full size. The raw file
/// says it is turned as `raw_orientation`.
fn decode_preview(jpeg: &[u8], raw_orientation: u8, purpose: &DecodeFor) -> Result<(Bgra, (u32, u32))> {
    // The preview's own EXIF tag wins; many previews have none and the raw
    // file's tag says how to turn them.
    let o = match orient::jpeg_orientation(jpeg) {
        1 => raw_orientation,
        o => o,
    };
    let full = orient::upright_size(turbo::dimensions(jpeg)?, o);
    purpose.jpeg(jpeg, purpose.least_long()).map(|b| (orient::apply(b, o), full))
}

impl Decoded {
    fn still(image: Bgra, full: (u32, u32)) -> Self {
        Self { image, full, frames: Vec::new(), more: false }
    }
}

impl DecodeFor {
    fn still(&self, image: Bgra, full: (u32, u32)) -> Result<Decoded> {
        let image = match *self {
            Self::Viewer { max_long, .. } => fit(image, max_long)?,
            Self::Square(_) => image,
        };
        Ok(Decoded::still(image, full))
    }

    /// Waits for room for a decode of `cost`, in the line for its purpose.
    fn enter(&self, cost: u64) -> Slot {
        let turn = match self {
            Self::Viewer { .. } => Turn::First,
            Self::Square(_) => Turn::Thumbnail,
        };
        HEAVY.enter_as(turn, cost)
    }

    /// Decodes a JPEG. One for the viewer has every thread. Thumbnails are made
    /// several at a time, with one each.
    fn jpeg(&self, data: &[u8], min_long: u32) -> Result<Bgra> {
        match self {
            Self::Viewer { .. } => turbo::decode_scaled_at_once(data, min_long),
            Self::Square(_) => turbo::decode_scaled(data, min_long),
        }
    }

    /// The long side a picture of unknown shape is decoded at, at least.
    fn least_long(&self) -> u32 {
        match *self {
            Self::Viewer { max_long, .. } => max_long,
            Self::Square(side) => side * 2,
        }
    }
}
