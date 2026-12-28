//! Thumbnails. Each is made once, kept in a disk cache and handed to the UI as
//! BGRA pixels.
//!
//! libjpeg-turbo decodes JPEG, libmpv video, AVIF, HEIC and PFM, the jxl crate
//! JPEG XL, and the image crate most other pictures.

use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::archive::PageSize;
use crate::dirs::cache_root;
use crate::media::{Entry, Kind};
use crate::orient;
use crate::pixels::Bgra;
use crate::resize::{cut, fit, square};
use crate::turbo;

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

/// Caps the memory of the non-JPEG images decoding at once.
///
/// PNGs cannot be decoded at reduced size, and a burst of 32 full-size 8K PNGs
/// took 7 GB of RAM. Each decode enters with what its pixels take, so many
/// small pictures decode together and big ones wait for room. One bigger than
/// the whole budget still goes, alone.
///
/// They go in the order they came, so small ones do not keep passing a big one
/// that waits. What the viewer shows goes before the thumbnails that wait.
pub(crate) struct Gate {
    state: std::sync::Mutex<GateState>,
    free: std::sync::Condvar,
    budget: u64,
}

struct GateState {
    /// What the decodes inside hold.
    busy: u64,
    /// The line the viewer's decodes wait in, and the thumbnails'.
    lines: [Line; 2],
}

/// The ticket of the next to come, and of the next to go in.
struct Line {
    next: u64,
    serving: u64,
}

/// Which line a decode waits in at a `Gate`.
#[derive(Clone, Copy)]
enum Turn {
    /// The viewer's, which someone is waiting to see.
    First,
    Thumbnail,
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
/// About the bytes four full-size 8K decodes hold.
const HEAVY_BUDGET: u64 = 1536 << 20;
/// How many decodes fit at once when their size is not known up front (a
/// Photoshop file, an animation, a header this does not read). Each takes this
/// share of `HEAVY_BUDGET`.
const HEAVY_SLOTS: u64 = 4;

pub(crate) struct Slot(&'static Gate, u64);

impl Gate {
    pub(crate) const fn new(budget: u64) -> Self {
        const EMPTY: Line = Line { next: 0, serving: 0 };
        let state = GateState { busy: 0, lines: [EMPTY; 2] };
        Gate { state: std::sync::Mutex::new(state), free: std::sync::Condvar::new(), budget }
    }

    /// How many decodes this thread took through a gate, for the tests.
    #[cfg(test)]
    fn entered_here() -> u64 {
        ENTERED.get()
    }

    /// How many have come to the gate, for the tests.
    #[cfg(test)]
    fn tickets(&self) -> u64 {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).lines.iter().map(|l| l.next).sum()
    }

    /// Waits for the decodes that came before, then until `cost` bytes fit
    /// beside the decodes running, or until none run.
    pub(crate) fn enter(&'static self, cost: u64) -> Slot {
        self.enter_as(Turn::Thumbnail, cost)
    }

    /// `enter`, in the line of `turn`.
    fn enter_as(&'static self, turn: Turn, cost: u64) -> Slot {
        let cost = cost.clamp(1, self.budget);
        #[cfg(test)]
        ENTERED.set(ENTERED.get() + 1);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let line = turn as usize;
        let ticket = st.lines[line].next;
        st.lines[line].next += 1;
        // Those in the lines before this one go first.
        while st.lines[..line].iter().any(|l| l.serving != l.next)
            || st.lines[line].serving != ticket
            || (st.busy > 0 && st.busy + cost > self.budget)
        {
            st = self.free.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        st.busy += cost;
        st.lines[line].serving += 1;
        // The next in line may fit beside this one.
        self.free.notify_all();
        Slot(self, cost)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut st = self.0.state.lock().unwrap_or_else(|e| e.into_inner());
        st.busy -= self.1;
        self.0.free.notify_all();
    }
}

/// What decoding `data` at full size holds in memory, for the gate.
///
/// That is its pixels in the three buffers a decode keeps (the decoder's, RGBA
/// and BGRA), from the size its header gives.
fn decode_cost(data: &[u8]) -> u64 {
    // JPEG 2000 is read here from the bytes rosier already holds. Through
    // the image crate, hayro's hook would copy the whole file first.
    if data.starts_with(b"\x00\x00\x00\x0CjP  ") || data.starts_with(&[0xFF, 0x4F, 0xFF, 0x51]) {
        let settings = hayro_jpeg2000::DecodeSettings::default();
        return hayro_jpeg2000::Image::new(data, &settings)
            .map_or(HEAVY_BUDGET / HEAVY_SLOTS, |i| u64::from(i.width()) * u64::from(i.height()) * 4 * 3);
    }
    let Ok(reader) = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format() else {
        return HEAVY_BUDGET / HEAVY_SLOTS;
    };
    // OpenEXR and Radiance HDR decode to 32-bit floats, four times the
    // bytes, and are converted to RGBA floats before 8 bits.
    let per_pixel = match reader.format() {
        Some(image::ImageFormat::OpenExr | image::ImageFormat::Hdr) => 16 * 2 + 4 * 2,
        _ => 4 * 3,
    };
    reader.into_dimensions().map_or(HEAVY_BUDGET / HEAVY_SLOTS, |(w, h)| u64::from(w) * u64::from(h) * per_pixel)
}

/// The most a picture's decoded pixels may take. The image crate checks a
/// limit like this only in `ImageReader::decode`, and rosier decodes through
/// `DynamicImage::from_decoder`, which does not.
const MAX_DECODED_BYTES: u64 = 1 << 30;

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

/// Decodes a picture the image crate reads.
///
/// The bytes decide the format, because files named .jpg are sometimes PNGs and
/// the other way round. `ext` is the file's extension, used only when the bytes
/// name no format, as with TGA, which has no signature.
fn decode_generic(data: &[u8], ext: Option<&str>) -> Result<Bgra> {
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

impl Decoded {
    fn still(image: Bgra, full: (u32, u32)) -> Self {
        Self { image, full, frames: Vec::new(), more: false }
    }
}

/// Puts a checkerboard, the usual sign of "nothing here", under the transparent
/// parts of `b`, and leaves it opaque.
///
/// Drawn straight on the black stage, a logo or cut-out vanished into it. The
/// squares are a fixed share of the picture, so they look the same size
/// whatever it is decoded at.
fn checker_under(b: &mut Bgra) {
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
fn half(e: &Entry) -> Option<bool> {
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
fn half_cut(b: Bgra, right: bool) -> Bgra {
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
fn may_be_transparent(e: &Entry) -> bool {
    let ext = crate::media::ext_lower(&e.path).unwrap_or_default();
    let ext = ext.as_str();
    let opaque = e.decoded_by_mpv() && !matches!(ext, "avif" | "heic" | "heif");
    !(opaque || crate::media::JPEG.contains(&ext) || crate::formats::RAW.contains(&ext))
}

/// What a still picture is decoded for. JPEG crops need enough pixels on the
/// short side. Only the viewer fits the final picture and tries animation
/// decoding before the generic path.
enum DecodeFor {
    /// `page` is as in `decode_with`.
    Viewer {
        max_long: u32,
        all_frames: bool,
        page: PageSize,
    },
    Square(u32),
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

/// The TIFF file `e`, when its thumbnail of `side` can be shrunk as its rows
/// are read from the disk, so it does not hold the file.
pub(crate) fn tiff_rows(e: &Entry, side: u32) -> Option<crate::tiffrows::Rows<std::io::BufReader<fs::File>>> {
    if !is_tiff(&e.path) {
        return None;
    }
    let rows = crate::tiffrows::Rows::open(std::io::BufReader::new(fs::File::open(&e.path).ok()?))?;
    rows.shrinks(px(side)).then_some(rows)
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

fn decode_still_data(e: &Entry, purpose: DecodeFor, data: &[u8]) -> Result<Decoded> {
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
fn decode_for_square(e: &Entry, side: u32) -> Result<Bgra> {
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

/// A picture's width and height as shown (Exif orientation applied, the user's
/// turn not), read from the start of the file without decoding it.
///
/// None for formats whose header this does not read. Their whole-picture
/// thumbnail tells instead.
pub fn header_shape(e: &Entry) -> Option<(u32, u32)> {
    if e.kind != Kind::Image {
        return None;
    }
    if e.is_jpeg() {
        return jpeg_shape(&e.path);
    }
    let ext = crate::media::ext_lower(&e.path)?;
    match ext.as_str() {
        "jxl" => return crate::jxl::upright_size(&crate::mpv::head_of(&e.path, 64 << 10)),
        x if crate::layered::LAYERED.contains(&x) => return crate::layered::size(&e.path),
        "avif" | "heic" | "heif" => return crate::heif::read(&e.path)?.upright_size(),
        _ => {}
    }
    // Formats whose header gives the size; TIFF and WebP are left to their
    // thumbnails. A PNG may carry an Exif orientation (eXIf), turned here as
    // its picture is.
    if !["png", "apng", "gif", "bmp", "pbm", "pgm", "ppm", "pnm", "pam", "qoi", "ico", "dds", "exr", "hdr"]
        .contains(&ext.as_str())
    {
        return None;
    }
    let mut decoder = image::ImageReader::open(&e.path).ok()?.with_guessed_format().ok()?.into_decoder().ok()?;
    Some(orient::shown_size(&mut decoder))
}

/// A JPEG's width and height as shown, upright by its Exif orientation.
///
/// It goes from marker to marker and reads only the Exif block and the frame
/// header, a few kilobytes, and skips the rest (an Exif thumbnail or a colour
/// profile) without reading it.
fn jpeg_shape(path: &Path) -> Option<(u32, u32)> {
    use std::io::{BufReader, Read};
    let mut f = BufReader::with_capacity(4096, fs::File::open(path).ok()?);
    let mut byte = || {
        let mut b = [0u8; 1];
        f.read_exact(&mut b).ok().map(|_| b[0])
    };
    if (byte()?, byte()?) != (0xFF, 0xD8) {
        return None;
    }
    drop(byte);
    let mut orientation = 1;
    loop {
        let mut b = [0u8; 1];
        // Fill bytes may run before a marker.
        f.read_exact(&mut b).ok()?;
        if b[0] != 0xFF {
            return None;
        }
        let mut marker = 0xFF;
        while marker == 0xFF {
            f.read_exact(&mut b).ok()?;
            marker = b[0];
        }
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let mut len = [0u8; 2];
        f.read_exact(&mut len).ok()?;
        let len = u16::from_be_bytes(len) as usize;
        if len < 2 {
            return None;
        }
        // Start of frame (not DHT, JPG or DAC, which share the range).
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let mut sof = [0u8; 5];
            f.read_exact(&mut sof).ok()?;
            let (h, w) =
                (u32::from(u16::from_be_bytes([sof[1], sof[2]])), u32::from(u16::from_be_bytes([sof[3], sof[4]])));
            if w == 0 || h == 0 {
                return None;
            }
            return Some(orient::upright_size((w, h), orientation));
        }
        if marker == 0xE1 && orientation == 1 {
            let mut body = vec![0; len - 2];
            f.read_exact(&mut body).ok()?;
            orientation = orient::app1_orientation(&body);
        } else {
            f.seek_relative(len as i64 - 2).ok()?;
        }
    }
}

/// The upright width and height of the file `e` as its picture, a video's first
/// frames or a book's cover have it, for a file whose header does not say.
pub fn decoded_shape(e: &Entry) -> Result<(u32, u32)> {
    if e.kind == Kind::Video
        && let Ok(size) = crate::mpv::probe_size(&e.path)
    {
        return Ok(size);
    }
    let side = SQUARE_PX | WHOLE;
    loop {
        let q = crate::turn::of(&e.path);
        let b = match cached(e, side) {
            Some(b) => b,
            None => generate(e, side)?,
        };
        // The thumbnail is turned as the user turned the file. Turned again
        // while it was made, it is made anew.
        if crate::turn::of(&e.path) == q {
            return Ok(crate::turn::size((b.width, b.height), q));
        }
    }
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
mod tests {
    /// Runs `costs` through `gate` at once and gives the most that were in at
    /// the same time.
    ///
    /// Each holds its slot until `expect` are in (or a second passed), so a
    /// gate that lets them in together shows it on a slow machine too.
    fn most_at_once(gate: &'static super::Gate, costs: &[u64], expect: usize) -> usize {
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
        let dir = crate::test_dir::TempDir::new("pngthumb");
        let path = dir.join("big.png");
        let img = image::RgbImage::from_fn(1800, 1200, |x, y| {
            image::Rgb([(x / 6 % 256) as u8, (y / 4 % 256) as u8, ((x + y) / 9 % 256) as u8])
        });
        img.save(&path).unwrap();
        let e = entry(1, path.to_str().unwrap(), crate::media::Kind::Image, 0, 0);
        let before = crate::pngscale::SHRUNK.with(|n| n.get());
        let fast = super::generate(&e, super::SQUARE_PX).unwrap();
        assert_eq!(crate::pngscale::SHRUNK.with(|n| n.get()), before + 1, "the thumbnail took the whole decode");
        // The old way decodes the whole picture, then cuts and shrinks it.
        let whole = super::decode_generic(&std::fs::read(&path).unwrap(), Some("png")).unwrap();
        let slow = crate::resize::square(whole, super::px(super::SQUARE_PX)).unwrap();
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
        let temp = crate::test_dir::TempDir::new("tiffrows");
        let path = temp.join("file.tiff");
        std::fs::write(&path, crate::tiffrows::tests::strips::<tiff::encoder::colortype::Gray8>(|v| v as u8, 6))
            .unwrap();
        let e = entry(1, path.to_str().unwrap(), crate::media::Kind::Image, 0, 0);
        assert!(super::tiff_rows(&e, 320).is_none() && super::tiff_rows(&e, 100).is_none());
        assert!(super::tiff_rows(&e, 60).is_some() && super::tiff_rows(&e, 60 | super::WHOLE).is_some());
        let before = crate::tiffrows::SHRUNK.with(|n| n.get());
        // 203x151 lying on its side.
        let b = super::generate(&e, 60 | super::WHOLE).unwrap();
        assert!(b.height == 60 && b.width < 60, "{}x{}", b.width, b.height);
        assert_eq!(crate::tiffrows::SHRUNK.with(|n| n.get()), before + 1);
        assert!(super::generate(&e, 320).is_ok());
    }

    #[test]
    fn small_decodes_share_the_gate_and_big_ones_wait_their_turn() {
        static SMALL: super::Gate = super::Gate::new(100);
        assert_eq!(most_at_once(&SMALL, &[10; 8], 8), 8, "eight small decodes fit at once");
        static BIG: super::Gate = super::Gate::new(100);
        assert_eq!(most_at_once(&BIG, &[60; 3], 1), 1, "two would pass the budget");
        static HUGE: super::Gate = super::Gate::new(100);
        assert_eq!(most_at_once(&HUGE, &[500, 500], 1), 1, "one past the budget still goes, alone");
    }

    /// A decode waiting for room is not passed by smaller ones that came
    /// after it. Otherwise a big picture on screen would wait for good while
    /// small ones keep the gate busy.
    #[test]
    fn decodes_go_in_the_order_they_came() {
        use std::sync::Mutex;
        use std::time::Duration;
        static GATE: super::Gate = super::Gate::new(100);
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

        use super::Turn;
        static GATE: super::Gate = super::Gate::new(100);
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
        image::RgbImage::new(2000, 1000)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert_eq!(super::decode_cost(&png), 2000 * 1000 * 4 * 3);
        assert_eq!(super::decode_cost(b"not a picture"), super::HEAVY_BUDGET / super::HEAVY_SLOTS);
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
        let dir = crate::test_dir::TempDir::new("over");
        let path = dir.join("a.jpg");
        image::RgbImage::new(40, 20).save(&path).unwrap();
        let at = |ns: u32| std::time::UNIX_EPOCH + std::time::Duration::new(1_700_000_000, ns);
        let touch = move |p: &std::path::Path, ns| {
            std::fs::File::options().write(true).open(p).unwrap().set_modified(at(ns)).unwrap();
        };
        touch(&path, 100_000_000);
        let e = crate::media::entry(path.clone(), || std::fs::metadata(&path).ok()).unwrap();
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
        let dir = crate::test_dir::TempDir::new("turn-while");
        let path = dir.join("a.jpg");
        image::RgbImage::new(40, 20).save(&path).unwrap();
        let mut e = entry(1, "", crate::media::Kind::Image, std::fs::metadata(&path).unwrap().len(), 77);
        e.path = path.clone();
        super::MADE.set(Some(Box::new(move || _ = crate::turn::turn(&path, 1))));
        super::make(&e, 16).unwrap();
        for q in [0, 1] {
            assert!(!super::cache_path_turned(&e, 16, q).exists(), "kept under turn {q}");
        }
        super::make(&e, 16).unwrap();
        assert!(super::cache_path_turned(&e, 16, 1).exists());
        crate::turn::forget(&e.path);
    }

    /// Tiles of 160 pixels and less hold half of the 320 on the disk, the
    /// same picture whether just made or read back. One of a small picture
    /// is not made smaller still.
    #[test]
    fn small_tiles_hold_half_of_what_is_on_the_disk() {
        assert_eq!((side_for(110.0), side_for(160.0), side_for(161.0)), (160, 160, 320));
        let dir = crate::test_dir::TempDir::new("smallthumb");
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
        let dir = crate::test_dir::TempDir::new("fromlarger");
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
        let dir = crate::test_dir::TempDir::new("privthumb");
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
        let dir = crate::test_dir::TempDir::new("halves");
        let entry =
            |path: PathBuf| Entry { id: 0, path, kind: crate::media::Kind::Image, size: 0, mtime: 0, mtime_ns: 0 };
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
        let dir = crate::test_dir::TempDir::new("clear-cover");
        let white = |clear: bool| image::Rgba([255, 255, 255, if clear { 0 } else { 255 }]);
        let cover = image::RgbaImage::from_fn(320, 320, |x, y| white(x < 80 || y < 80));
        let mut png = Vec::new();
        cover.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let book = dir.join("logo.cbz");
        crate::book::tests::zip_of(&book, &[("1.png", &png)]);
        let e = crate::media::entry(book.clone(), || std::fs::metadata(&book).ok()).unwrap();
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
        crate::turn::turn(&e.path, 1);
        let turned = name(&e);
        crate::turn::turn(&e.path, 3);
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
}

#[cfg(test)]
mod orientation_tests {
    use super::*;
    use crate::library::tests::entry;

    #[test]
    fn tiled_planar_tiff_is_unreadable_instead_of_a_panic() {
        let dir = cache_root().join("planar-tiff");
        fs::create_dir_all(&dir).unwrap();
        for bits in [8, 16] {
            let data = crate::test_tiff::tiled_planar(bits);
            let path = dir.join(format!("{bits}.tif"));
            fs::write(&path, &data).unwrap();
            // The generated fixture exercises the actual upstream assertion.
            let error = crate::decoder::guard(&path, || decode_generic(&data, None)).err().unwrap();
            assert!(error.is::<crate::decoder::DecoderPanic>(), "{error}");
            let e = entry(1, path.to_str().unwrap(), Kind::Image, data.len() as u64, 1);
            for decode in [decode_image, decode_first] {
                let error = decode(&e, 9).err().expect("an unreadable file, not a crash");
                assert!(error.is::<crate::decoder::DecoderPanic>(), "{error}");
            }
            assert!(make(&e, 9).is_err());
            // A page inside a book is unreadable the same way, and the
            // archive stays usable for its other pages.
            let book = dir.join(format!("{bits}.cbz"));
            crate::book::tests::zip_of(&book, &[("page.tif", &data), ("next.txt", b"still readable")]);
            let page = entry(2, book.join("page.tif").to_str().unwrap(), Kind::Image, 0, 0);
            assert!(decode_image(&page, 9).err().unwrap().is::<crate::decoder::DecoderPanic>());
            assert_eq!(crate::book::read(&book.join("next.txt")).unwrap(), b"still readable");
        }
    }

    #[test]
    fn characterization_viewer_and_square_keep_distinct_decode_sizes() {
        let dir = crate::test_dir::TempDir::new("decode-sizes");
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
                // A PNG is shrunk while read (crate::pngscale), as a JPEG is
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
        let dir = crate::test_dir::TempDir::new("jpeg-fallback");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("broken.jpg");
        let mut data = crate::formats::tests::jpeg(80, 40);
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
        let dir = crate::test_dir::TempDir::new("webp-orient");
        let path = dir.join("portrait.webp");
        let img = image::RgbImage::from_fn(64, 32, |x, _| image::Rgb([if x < 32 { 0 } else { 255 }; 3]));
        let exif = crate::orient::tests::exif_jpeg(6, true);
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
        let dir = crate::test_dir::TempDir::new("raw-size");
        let path = dir.join("portrait.nef");
        let b = Bgra { width: 800, height: 400, pixels: vec![255; 800 * 400 * 4] };
        let jpeg = turbo::encode(&b, 90).unwrap();
        let raw = crate::formats::tests::tiff(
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
        let exif = crate::orient::tests::exif_jpeg(o, true);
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
        let dir = crate::test_dir::TempDir::new("orient");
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
        std::fs::write(&turned_png, crate::orient::tests::turned_png(90, 30)).unwrap();
        assert_eq!(header_shape(&entry(4, turned_png.to_str().unwrap(), Kind::Image, 1, 1)), Some((30, 90)));
        // TIFF may carry its own orientation: left to its thumbnail.
        let tif = dir.join("wide.tif");
        image::RgbImage::new(90, 30).save(&tif).unwrap();
        assert_eq!(header_shape(&entry(3, tif.to_str().unwrap(), Kind::Image, 1, 1)), None);
    }

    #[test]
    fn avif_and_heic_decode_through_libmpv() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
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
        let dir = crate::test_dir::TempDir::new("netpbm");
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
            assert_eq!(crate::media::kind_of(&path), Some(Kind::Image), "{name}");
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
        let dir = crate::test_dir::TempDir::new("more-formats");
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
            assert_eq!(crate::media::kind_of(&path), Some(Kind::Image), "{name}");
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
        let lib = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens/rasters/lib");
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
        assert_eq!(crate::media::kind_of(&path), Some(Kind::Image));
        let bars = decode_image(&entry(3, path.to_str().unwrap(), Kind::Image, 1, 1), 1000).unwrap();
        assert_eq!(bars.full, (160, 120));
        let at = |x: u32| &bars.image.pixels[((60 * 160 + x) * 4) as usize..][..3];
        assert_eq!(at(10), [50, 60, 220]);
        assert_eq!(at(150), [220, 90, 40]);
        for name in ["e-ramp.exr", "f-sun.hdr"] {
            let e = entry(4, lib.join(name).to_str().unwrap(), Kind::Image, 1, 1);
            assert_eq!(header_shape(&e), Some((160, 120)), "{name}");
        }
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["still.jxl", "still.avif", "still.heic"] {
            let e = entry(5, fixtures.join(name).to_str().unwrap(), Kind::Image, 1, 1);
            assert_eq!(header_shape(&e), Some((96, 64)), "{name}");
        }
    }

    /// JPEG XL decodes without libmpv, whose FFmpeg may not read it
    /// (Homebrew's).
    #[test]
    fn jpeg_xl_decodes_without_libmpv() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let e = entry(1, fixtures.join("still.jxl").to_str().unwrap(), Kind::Image, 1, 1);
        assert!(!e.decoded_by_mpv());
        let d = decode_image(&e, 48).unwrap();
        assert_eq!((d.image.width, d.image.height, d.full), (48, 32, (96, 64)));
        let t = generate(&e, 16).unwrap();
        assert_eq!((t.width, t.height), (16, 16));
        // Lossless grays from 0 to 255 come back as they are. libmpv made the
        // dark ones up to 14 lighter.
        let ramp =
            crate::jxl::decode(&fs::read(fixtures.join("gray_ramp.jxl")).unwrap(), 1, MAX_DECODED_BYTES).unwrap();
        assert!((0u8..=255).zip(ramp.pixels.as_chunks::<4>().0).all(|(v, p)| *p == [v, v, v, 255]));
        assert!(crate::jxl::decode(&fs::read(&e.path).unwrap(), 1, 1000).is_err(), "too large");
        // PQ: the ramp keeps its steps, with little of it white.
        let hdr = crate::jxl::decode(&fs::read(fixtures.join("hdr_ramp.jxl")).unwrap(), 4, MAX_DECODED_BYTES).unwrap();
        let row = &hdr.pixels[hdr.pixels.len() / 2..][..hdr.width as usize * 4];
        let white = row.as_chunks::<4>().0.iter().filter(|p| p[1] >= 250).count();
        assert!(white * 100 < hdr.width as usize * 20, "{white} of {} white", hdr.width);
    }

    /// AVIF and JPEG XL pages come out of a book as the same files do on
    /// their own, for the viewer, a tile and half of a page.
    #[test]
    fn pages_of_a_book_decode_through_libmpv() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let dir = crate::test_dir::TempDir::new("book-mpv");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("b.cbz");
        let (avif, jxl) =
            (fs::read(fixtures.join("still.avif")).unwrap(), fs::read(fixtures.join("still.jxl")).unwrap());
        crate::book::tests::zip_of(&path, &[("1.avif", &avif), ("2.JXL", &jxl), ("3.avif", b"broken")]);
        let book = entry(1, path.to_str().unwrap(), Kind::Book, 1, 1);
        let names = crate::book::pages(&path).unwrap();
        assert_eq!(names, ["1.avif", "2.JXL", "3.avif"]);
        for (name, alone) in [("1.avif", "still.avif"), ("2.JXL", "still.jxl")] {
            let page = decode_image(&crate::book::page_entry(&book, name), 4000).unwrap();
            let file = entry(1, fixtures.join(alone).to_str().unwrap(), Kind::Image, 1, 1);
            let file = decode_image(&file, 4000).unwrap();
            assert!(page.full == file.full && page.image.pixels == file.image.pixels, "{name}");
            let half = decode_image(&crate::book::page_entry(&book, &format!("#left/{name}")), 4000).unwrap();
            let (w, across) = (page.image.width as usize, page.full.0.div_ceil(2));
            assert_eq!((half.full, half.image.width), ((across, page.full.1), across), "{name}");
            let left = page.image.pixels.chunks_exact(w * 4).flat_map(|row| &row[..across as usize * 4]);
            assert!(half.image.pixels.iter().eq(left), "{name}: the left columns");
        }
        assert!(decode_image(&crate::book::page_entry(&book, "3.avif"), 100).is_err());
        assert_eq!(generate(&book, 32).unwrap().width, 32, "the cover on its tile");
    }

    #[test]
    fn pfm_pictures_decode_through_libmpv() {
        if !crate::mpv::can_load() {
            eprintln!("libmpv not found: skipped");
            return;
        }
        let dir = crate::test_dir::TempDir::new("pfm");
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
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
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
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        // A raw file around a JPEG of the reference, turned a quarter by
        // the raw file's orientation tag (as cameras record portraits).
        let dir = crate::test_dir::TempDir::new("formats");
        let reference = decode_generic(&std::fs::read(fixtures.join("still.png")).unwrap(), None).unwrap();
        let turned = orient::apply(reference, 8);
        let jpeg = turbo::encode(&turned, 95).unwrap();
        let raw = crate::formats::tests::tiff(
            &[(0x0112, 3, 1, 6), (0x0201, 4, 1, u32::MAX), (0x0202, 4, 1, jpeg.len() as u32)],
            &[],
            &[jpeg],
        );
        std::fs::write(dir.join("still.nef"), raw).unwrap();
        let cases =
            [(fixtures.join("still.svg"), 1.0), (fixtures.join("still.psd"), 0.0), (dir.join("still.nef"), 3.0)];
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
        let dir = crate::test_dir::TempDir::new("krita");
        let png = include_bytes!("../tests/fixtures/still.png");
        let kra = dir.join("still.kra");
        crate::book::tests::zip_of(&kra, &[("mimetype", b"application/x-krita"), ("mergedimage.png", png)]);
        let e = entry(1, kra.to_str().unwrap(), Kind::Image, 1, 1);
        let d = decode_image(&e, 96).unwrap();
        assert_eq!((d.full, off_reference(&d.image)), ((96, 64), 0.0));
        assert_eq!(generate(&e, 16).unwrap().width, 16);
        assert_eq!(header_shape(&e), Some((96, 64)));
    }

    #[test]
    fn animated_gifs_keep_every_frame() {
        let dir = crate::test_dir::TempDir::new("anim");
        let path = dir.join("loop.gif");
        std::fs::write(&path, crate::anim::tests::gif(4, 60, 30, 8)).unwrap();
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        let d = decode_image(&e, 30).unwrap();
        assert_eq!((d.frames.len(), d.full), (4, (60, 30)));
        assert_eq!((d.image.width, d.image.height), (30, 15), "the first frame stands for it");
        // The grid shows the first frame.
        assert_eq!(generate(&e, 16).unwrap().width, 16);
    }

    #[test]
    fn other_formats_decode_upright_too() {
        let dir = crate::test_dir::TempDir::new("orient-png");
        let path = dir.join("plain.png");
        image::RgbImage::new(40, 20).save(&path).unwrap();
        let e = entry(1, path.to_str().unwrap(), Kind::Image, 1, 1);
        let d = decode_image(&e, 10).unwrap();
        assert_eq!((d.image.width, d.image.height, d.full), (10, 5, (40, 20)));
    }
}
