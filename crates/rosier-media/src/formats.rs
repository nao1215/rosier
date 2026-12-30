//! Picture formats the image crate does not read.
//!
//! They are SVG (drawn with resvg, which gpui already uses), camera RAW files
//! (the JPEG preview the camera embedded, not a development of the sensor
//! data), and Photoshop files (the flattened picture saved with them, read here
//! without a PSD library).

use std::ops::Range;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use resvg::{tiny_skia, usvg};

use crate::bytes::{Blocks, Bytes};
use crate::pixels::Bgra;

/// Camera RAW files, which carry a JPEG preview.
pub const RAW: [&str; 11] = ["cr2", "cr3", "nef", "nrw", "arw", "dng", "orf", "rw2", "raf", "pef", "srw"];

/// Draws an SVG so its longer side is `max_long` pixels. Vector pictures are
/// drawn at the size they are shown, never larger than 4096.
pub(crate) fn decode_svg(data: &[u8], max_long: u32) -> Result<Bgra> {
    let tree =
        usvg::Tree::from_data(data, &usvg::Options::default(), &svg_resolvers(data)).context("reading the SVG")?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w > 0.0 && h > 0.0) {
        bail!("the SVG has no size");
    }
    let scale = max_long.clamp(1, 4096) as f32 / w.max(h);
    let (pw, ph) = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).context("allocating the SVG canvas")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia keeps premultiplied RGBA; the viewer wants straight BGRA.
    let mut pixels = pixmap.take();
    for px in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(px[3]);
        if a > 0 && a < 255 {
            for c in &mut px[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
        px.swap(0, 2);
    }
    Ok(Bgra { width: pw, height: ph, pixels })
}

/// Where drawing `data` finds fonts.
///
/// Only text needs them, and loading every system font took about 11 s on a
/// Windows CI runner (60 ms on Linux), so an SVG without text never waits for
/// them. They load once, on the first SVG with text.
fn svg_resolvers(data: &[u8]) -> usvg::Resolvers<'static> {
    if !has_text(data) {
        return usvg::Resolvers::default();
    }
    static FONTS: LazyLock<usvg::FontdbResolver> = LazyLock::new(usvg::FontdbResolver::system);
    usvg::Resolvers { font: &*FONTS, ..Default::default() }
}

/// Whether the SVG may draw text with a `text` element, with or without a
/// namespace prefix. A gzipped SVG (SVGZ) cannot be searched and counts as
/// text.
fn has_text(data: &[u8]) -> bool {
    if data.starts_with(&[0x1f, 0x8b]) {
        return true;
    }
    data.windows(4).enumerate().any(|(i, w)| {
        w == b"text" && i > 0 && matches!(data[i - 1], b'<' | b':') && {
            let after = data.get(i + 4).copied();
            after.is_none_or(|c| c.is_ascii_whitespace() || c == b'>' || c == b'/')
        }
    })
}

/// Whether `data` is a WebP file (RIFF....WEBP), whatever it is named.
pub(crate) fn is_webp(data: &[u8]) -> bool {
    data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP"
}

/// The bytes that decoding the still WebP `data` to a long side of `min_long`
/// holds, for the heavy gate.
///
/// A lossless one decodes its whole picture before it scales, a lossy one only
/// the rows it scales. 0 for an animated one or one libwebp cannot read (left
/// to the decode after).
#[expect(unsafe_code, reason = "a call of libwebp")]
pub(crate) fn webp_cost(data: &[u8], min_long: u32) -> u64 {
    use libwebp_sys as w;
    // SAFETY: libwebp reads `data` within its length into the zeroed
    // features it fills.
    let f = unsafe {
        let mut f: w::WebPBitstreamFeatures = std::mem::zeroed();
        if w::WebPGetFeatures(data.as_ptr(), data.len(), &mut f) != w::VP8StatusCode::VP8_STATUS_OK {
            return 0;
        }
        f
    };
    if f.has_animation != 0 {
        return 0;
    }
    let (fw, fh) = (f.width.max(1) as u32, f.height.max(1) as u32);
    let out = crate::pixels::fit_size(fw, fh, min_long);
    let px = |(w, h): (u32, u32)| u64::from(w) * u64::from(h) * 4;
    // 1 is lossy; 0 (mixed) is taken as lossless.
    if f.format == 1 { px(out) * 2 } else { px((fw, fh)) * 2 + px(out) }
}

/// Decodes a still WebP with libwebp and returns the picture and its full size.
/// None for an animated one, which the animation decoder plays.
///
/// It uses threads and scales down while decoding, so the longer side is at
/// least `min_long` (never enlarged). This was 2.8 times the speed of the
/// pure-Rust decoder on an 8K picture.
#[expect(unsafe_code, reason = "calls of libwebp")]
pub(crate) fn decode_webp(data: &[u8], min_long: u32) -> Option<Result<(Bgra, (u32, u32))>> {
    use libwebp_sys as w;
    // SAFETY: libwebp reads `data` within its length; the config is
    // initialized by WebPInitDecoderConfig, and the output buffer it fills
    // is copied out and then freed exactly once.
    unsafe {
        let mut cfg: w::WebPDecoderConfig = std::mem::zeroed();
        if !w::WebPInitDecoderConfig(&mut cfg) {
            return Some(Err(anyhow::anyhow!("libwebp version mismatch")));
        }
        if w::WebPGetFeatures(data.as_ptr(), data.len(), &mut cfg.input) != w::VP8StatusCode::VP8_STATUS_OK {
            return Some(Err(anyhow::anyhow!("not a WebP picture")));
        }
        if cfg.input.has_animation != 0 {
            return None;
        }
        let (fw, fh) = (cfg.input.width.max(1) as u32, cfg.input.height.max(1) as u32);
        let long = fw.max(fh);
        if min_long < long {
            let (width, height) = crate::pixels::fit_size(fw, fh, min_long);
            cfg.options.use_scaling = 1;
            cfg.options.scaled_width = width as i32;
            cfg.options.scaled_height = height as i32;
        }
        cfg.options.use_threads = 1;
        cfg.output.colorspace = w::WEBP_CSP_MODE::MODE_BGRA;
        if w::WebPDecode(data.as_ptr(), data.len(), &mut cfg) != w::VP8StatusCode::VP8_STATUS_OK {
            w::WebPFreeDecBuffer(&mut cfg.output);
            return Some(Err(anyhow::anyhow!("decoding the WebP picture")));
        }
        let rgba = cfg.output.u.RGBA;
        let (width, height) = (cfg.output.width as u32, cfg.output.height as u32);
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height as usize {
            let row = std::slice::from_raw_parts(rgba.rgba.add(y * rgba.stride as usize), width as usize * 4);
            pixels.extend_from_slice(row);
        }
        w::WebPFreeDecBuffer(&mut cfg.output);
        Some(Ok((Bgra { width, height, pixels }, (fw, fh))))
    }
}

/// The flattened picture a Photoshop file (PSD, or PSB for large ones) was
/// saved with.
///
/// It is the image data section at the end of the file, after the layers, which
/// are skipped. 8- and 16-bit RGB and grayscale are read, raw or PackBits.
pub fn decode_psd(d: &[u8]) -> Result<Bgra> {
    let be16 = |o: usize| d.get(o..o + 2).map(|b| u16::from_be_bytes([b[0], b[1]]) as usize);
    let be32 = |o: usize| d.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let be64 = |o: usize| d.get(o..)?.first_chunk().map(|&b| u64::from_be_bytes(b) as usize);
    if !d.starts_with(b"8BPS") {
        bail!("not a Photoshop file");
    }
    let psb = match be16(4) {
        Some(1) => false,
        Some(2) => true,
        _ => bail!("unknown Photoshop version"),
    };
    let short = || anyhow::anyhow!("the Photoshop file is cut short");
    let channels = be16(12).ok_or_else(short)?;
    let height = be32(14).ok_or_else(short)?;
    let width = be32(18).ok_or_else(short)?;
    let depth = be16(22).ok_or_else(short)?;
    let mode = be16(24).ok_or_else(short)?;
    // Grayscale (1) and RGB (3); others (CMYK, Lab, indexed) are left out.
    let colors = match mode {
        1 => 1,
        3 => 3,
        _ => bail!("Photoshop color mode {mode} is not supported"),
    };
    if !matches!(depth, 8 | 16) || channels < colors || width == 0 || height == 0 {
        bail!("Photoshop {depth}-bit pictures are not supported");
    }
    if width.checked_mul(height).is_none_or(|n| n > 200_000_000) {
        bail!("the Photoshop picture is too large");
    }
    // Color mode data, image resources, then layers and masks.
    // Each starts with its length; a length past the file's end is refused.
    let skip = |at: usize, len: Option<usize>, field: usize| {
        len.and_then(|n| at.checked_add(field)?.checked_add(n)).filter(|&e| e <= d.len()).ok_or_else(short)
    };
    let mut at = 26;
    at = skip(at, be32(at), 4)?;
    at = skip(at, be32(at), 4)?;
    let (layers, field) = (at, if psb { 8 } else { 4 });
    at = if psb { skip(at, be64(at), 8)? } else { skip(at, be32(at), 4)? };
    let transparent = psd_is_transparent(&d[layers + field..at], psb);
    let compression = be16(at).ok_or_else(short)?;
    at += 2;
    // Planes: one per channel, `height` scanlines each, 1 or 2 bytes a
    // sample. Only the color planes and the alpha after them are read.
    let bps = depth / 8;
    let row_len = width * bps;
    let alpha = channels > colors && transparent;
    let rows = height * (colors + usize::from(alpha));
    let size = rows * row_len;
    // The file must be able to hold what its header claims before anything
    // that large is allocated: raw planes byte for byte, PackBits at most
    // 128 bytes out for every 2 in.
    let rest = d.len().saturating_sub(at);
    let fits = match compression {
        0 => size <= rest,
        1 => size / 64 <= rest,
        _ => bail!("Photoshop compression {compression} is not supported"),
    };
    if !fits {
        return Err(short());
    }
    let mut planes = vec![0u8; size];
    match compression {
        0 => {
            let n = planes.len();
            planes.copy_from_slice(d.get(at..at + n).ok_or_else(short)?);
        }
        _ => {
            // PackBits: a table of every channel's scanlines' packed lengths,
            // then the lines.
            let len_size = if psb { 4 } else { 2 };
            let mut src = at + height * channels * len_size;
            for r in 0..rows {
                let n = if psb { be32(at + r * 4) } else { be16(at + r * 2) }.ok_or_else(short)?;
                let line = d.get(src..src + n).ok_or_else(short)?;
                unpack_bits(line, &mut planes[r * row_len..(r + 1) * row_len]);
                src += n;
            }
        }
    }
    let sample = |ch: usize, i: usize| planes[(ch * height * width + i) * bps];
    let mut pixels = Vec::with_capacity(width * height * 4);
    for i in 0..width * height {
        let (r, g, b) = if colors == 1 {
            let v = sample(0, i);
            (v, v, v)
        } else {
            (sample(0, i), sample(1, i), sample(2, i))
        };
        pixels.extend_from_slice(&[b, g, r, if alpha { sample(colors, i) } else { 255 }]);
    }
    Ok(crate::icc::correct(d, Bgra { width: width as u32, height: height as u32, pixels }))
}

/// Whether the channel after the colors is the picture's transparency, which it
/// is when the layer count in `section` (layers and masks, after its length) is
/// negative. Otherwise it is a selection saved with the picture.
fn psd_is_transparent(section: &[u8], psb: bool) -> bool {
    /// A length of `n` bytes at the start of `d`, and what follows it.
    fn length(d: &[u8], n: usize) -> Option<(usize, &[u8])> {
        let (len, rest) = d.split_at_checked(n)?;
        Some((len.iter().fold(0usize, |v, &b| v << 8 | b as usize), rest))
    }
    // The layer count, two bytes of the `len` there are.
    let negative = |d: &[u8], len: usize| len >= 2 && d.len() >= len && d[0] & 0x80 != 0;
    let wide = if psb { 8 } else { 4 };
    let found = || -> Option<bool> {
        let (len, rest) = length(section, wide)?;
        if len > 0 {
            return Some(negative(rest, len));
        }
        // 16-bit files have no layer info there. Their layers are in a block
        // of their own, after the mask info.
        let (mask, rest) = length(rest, 4)?;
        let mut rest = rest.get(mask..)?;
        while rest.starts_with(b"8BIM") || rest.starts_with(b"8B64") {
            let key = rest.get(4..8)?;
            // The blocks with a wide length in a PSB, by the format's list.
            let big: [&[u8]; 13] = [
                b"LMsk", b"Lr16", b"Lr32", b"Layr", b"Mt16", b"Mt32", b"Mtrn", b"Alph", b"FMsk", b"lnk2", b"FEid",
                b"FXid", b"PxSD",
            ];
            let (len, body) = length(&rest[8..], if psb && big.contains(&key) { 8 } else { 4 })?;
            if key == b"Lr16" {
                return Some(negative(body, len));
            }
            // Padded to a multiple of 4.
            rest = body.get(len.checked_next_multiple_of(4)?..)?;
        }
        None
    };
    found().unwrap_or(false)
}

/// Unpacks one PackBits scanline into `out`. A broken line leaves the rest 0.
fn unpack_bits(mut src: &[u8], out: &mut [u8]) {
    let mut o = 0;
    while let Some((&n, rest)) = src.split_first() {
        src = rest;
        if n < 128 {
            let k = n as usize + 1;
            let (Some(lit), Some(dst)) = (src.get(..k), out.get_mut(o..o + k)) else { return };
            dst.copy_from_slice(lit);
            src = &src[k..];
            o += k;
        } else if n > 128 {
            let k = 257 - n as usize;
            let (Some(&v), Some(dst)) = (src.first(), out.get_mut(o..o + k)) else { return };
            dst.fill(v);
            src = &src[1..];
            o += k;
        }
    }
}

/// The largest JPEG preview inside a raw file, and the orientation the raw
/// file records (1 to 8).
///
/// A Fujifilm RAF names its preview in its header. The TIFF-based files
/// (CR2, NEF, NRW, ARW, DNG, PEF, SRW, ORF, RW2) name theirs in their IFDs.
/// Where they name none as large as a screen, as in ORF (whose preview is
/// in the Olympus maker note) and CR3 (an ISO media file), the largest
/// JPEG found in the file is taken.
pub fn raw_preview(data: &[u8]) -> Option<(&[u8], u8)> {
    if is_raf(data) {
        return raf_preview(data).and_then(|j| Some((data.get(j)?, 1)));
    }
    let main = is_cr3(data).then(|| data.get(canon_box(data, b"CMT1")?)).flatten();
    let (named, orientation) = match main {
        // Its main directory is a TIFF of its own, whose offsets do not lead to a preview.
        Some(main) => (None, tiff_preview(main).map_or(1, |(_, orientation)| orientation)),
        None => tiff_preview(data).unwrap_or((None, 1)),
    };
    let named = named.and_then(|j| data.get(j));
    let size = |j: &[u8]| extent(j).map_or(0, |e| u64::from(e.0) * u64::from(e.1));
    // A named preview as large as a screen is the one. Otherwise the
    // largest JPEG in the file, if it is larger, as in ORF (whose preview is
    // in the maker note) and CR3. The raw file's orientation goes with it.
    if let Some(j) = named
        && fills_a_screen(j)
    {
        return Some((j, orientation));
    }
    match (largest_jpeg(data), named) {
        (Some(found), Some(j)) if size(found) > size(j) => Some((found, orientation)),
        (_, Some(j)) => Some((j, orientation)),
        (found, None) => found.map(|j| (j, orientation)),
    }
}

/// As `raw_preview`, of the raw file at `path`, reading only the directories
/// and the preview they name. None when the whole file has to be searched, as
/// it names no preview or a small one.
pub fn raw_preview_in(path: &std::path::Path) -> Option<(Vec<u8>, u8)> {
    let file = Blocks::open(path).ok()?;
    if is_raf(&file) {
        return Some((file.range(raf_preview(&file)?)?, 1));
    }
    let (named, orientation) = tiff_preview(&file)?;
    let jpeg = file.range(named?)?;
    fills_a_screen(&jpeg).then_some((jpeg, orientation))
}

fn fills_a_screen(j: &[u8]) -> bool {
    extent(j).is_some_and(|(w, h, _)| w.max(h) >= 1280)
}

fn is_raf(data: &(impl Bytes + ?Sized)) -> bool {
    data.at(0).is_some_and(|b: [u8; 15]| b == *b"FUJIFILMCCD-RAW")
}

pub(crate) fn is_cr3(data: &(impl Bytes + ?Sized)) -> bool {
    data.at(4).is_some_and(|b: [u8; 8]| b == *b"ftypcrx ")
}

/// Where a Canon CR3 has the box `name` of its own, with a TIFF of its directories
/// (CMT1 the main one, CMT2 the Exif one).
pub(crate) fn canon_box(data: &(impl Bytes + ?Sized), name: &[u8; 4]) -> Option<Range<usize>> {
    let canon = find_box(data, find_box(data, 0..usize::MAX, b"moov")?, b"uuid")?;
    // After the box's id.
    find_box(data, canon.start + 16..canon.end, name)
}

/// What the first box called `name` holds, among the boxes in `within`.
pub(crate) fn find_box(file: &(impl Bytes + ?Sized), within: Range<usize>, name: &[u8; 4]) -> Option<Range<usize>> {
    let mut at = within.start;
    // Bounded, as a broken file could be all small boxes.
    for _ in 0..256 {
        let (kind, held) = box_at(file, at..within.end)?;
        if kind == *name {
            return Some(held);
        }
        at = held.end;
    }
    None
}

/// The name of the box `within` starts with, and what that holds.
pub(crate) fn box_at(file: &(impl Bytes + ?Sized), within: Range<usize>) -> Option<([u8; 4], Range<usize>)> {
    let at = within.start;
    let kind: [u8; 4] = file.at(at.checked_add(4)?)?;
    let (head, end) = match u32::from_be_bytes(file.at(at)?) as usize {
        // To the end of what it is in.
        0 => (8, within.end),
        1 => (16, at.checked_add(usize::try_from(u64::from_be_bytes(file.at(at + 8)?)).ok()?)?),
        size => (8, at.checked_add(size)?),
    };
    (end <= within.end && at + head <= end).then_some((kind, at + head..end))
}

/// Where the header of a Fujifilm RAF says its preview is. None for another
/// file.
pub(crate) fn raf_preview(data: &(impl Bytes + ?Sized)) -> Option<Range<usize>> {
    is_raf(data).then_some(())?;
    let at = u32::from_be_bytes(data.at(84)?) as usize;
    let len = u32::from_be_bytes(data.at(88)?) as usize;
    let jpeg = at..at.checked_add(len)?;
    is_plain_jpeg(data, &jpeg).then_some(jpeg)
}

/// The width and height of a plain JPEG at the start of `j`, and where it
/// ends (after its EOI). None for a lossless or broken one.
fn extent(j: &[u8]) -> Option<(u32, u32, usize)> {
    let mut unbounded = usize::MAX;
    extent_within(j, &mut unbounded)
}

// How many bytes of coded data this thread read through, for the tests.
#[cfg(any(test, feature = "testing"))]
std::thread_local! { static CODED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

/// `extent`, reading at most `budget` bytes of coded data, which it takes
/// off `budget`. A JPEG left unfinished when it runs out is None.
fn extent_within(j: &[u8], budget: &mut usize) -> Option<(u32, u32, usize)> {
    if !j.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    let mut size = None;
    loop {
        if *j.get(at)? != 0xFF {
            return None;
        }
        let marker = *j.get(at + 1)?;
        // Fill bytes before a marker.
        if marker == 0xFF {
            at += 1;
            continue;
        }
        if marker == 0xD9 {
            let (w, h) = size.filter(|&(w, h)| w > 0 && h > 0)?;
            return Some((w, h, at + 2));
        }
        let len = u16::from_be_bytes([*j.get(at + 2)?, *j.get(at + 3)?]) as usize;
        match marker {
            // Lossless frames (sensor data), not a picture.
            0xC3 | 0xC7 | 0xCB | 0xCF => return None,
            0xC0..=0xC2 | 0xC5 | 0xC6 | 0xC9 | 0xCA | 0xCD | 0xCE => {
                let h = u32::from(u16::from_be_bytes([*j.get(at + 5)?, *j.get(at + 6)?]));
                let w = u32::from(u16::from_be_bytes([*j.get(at + 7)?, *j.get(at + 8)?]));
                size = Some((w, h));
            }
            // The coded data after a scan runs to the next marker. In it
            // 0xFF is followed only by 0 (a stuffed byte) or a restart
            // marker. A progressive JPEG's next marker starts another table
            // or scan. A start of image there means this one was cut short.
            0xDA => {
                // A scan with no frame header before it is broken, and not
                // worth reading through.
                size?;
                let mut k = at + 2 + len;
                loop {
                    let rest = j.get(k..)?;
                    let found = rest.iter().position(|&b| b == 0xFF);
                    let read = found.map_or(rest.len(), |n| n + 1);
                    #[cfg(any(test, feature = "testing"))]
                    CODED.set(CODED.get() + read);
                    let Some(left) = budget.checked_sub(read) else {
                        *budget = 0;
                        return None;
                    };
                    *budget = left;
                    k += found?;
                    match *j.get(k + 1)? {
                        0x00 | 0xD0..=0xD7 | 0xFF => k += 1,
                        0xD8 => return None,
                        _ => break,
                    }
                }
                at = k;
                continue;
            }
            _ => {}
        }
        at += 2 + len;
    }
}

/// The JPEG with the most pixels anywhere in `data`, looked for from each start
/// of image.
///
/// One found is skipped as a whole, so neither the thumbnail inside a preview's
/// EXIF nor its coded data is looked at.
fn largest_jpeg(data: &[u8]) -> Option<&[u8]> {
    let mut best: Option<(u64, &[u8])> = None;
    let mut from = 0;
    // A JPEG starting after the last end of image cannot be whole. Without
    // this, each of them would be read to the end of the file.
    let last_end = data.windows(2).rposition(|w| w == [0xFF, 0xD9])?;
    // Bounded, since a file of nothing but start markers would take long.
    // A start that is not a picture (a lossless tile of sensor data) is
    // turned down at its frame header, so this many is cheap. Starts whose
    // headers lead to the same coded data would each read it again, so the
    // coded data read in all is bounded too, at twice the file.
    let mut budget = data.len().saturating_mul(2);
    for _ in 0..4096 {
        let Some(k) = data.get(from..)?.windows(3).position(|w| w == [0xFF, 0xD8, 0xFF]) else { break };
        let at = from + k;
        if at > last_end {
            break;
        }
        match extent_within(&data[at..], &mut budget) {
            _ if budget == 0 => break,
            Some((w, h, len)) => {
                let pixels = u64::from(w) * u64::from(h);
                if best.is_none_or(|(p, _)| pixels > p) {
                    best = Some((pixels, &data[at..at + len]));
                }
                from = at + len;
            }
            None => from = at + 2,
        }
    }
    best.map(|(_, j)| j)
}

/// The largest JPEG preview a TIFF-based raw file names in its IFDs, and
/// the orientation it records, which is kept when it names no preview.
fn tiff_preview(data: &(impl Bytes + ?Sized)) -> Option<(Option<Range<usize>>, u8)> {
    let t = crate::meta::Tiff::new(data)?;
    let mut best: Option<Range<usize>> = None;
    let mut orientation = 1;
    let mut queue = vec![t.u32(4)? as usize];
    let mut seen = 0;
    while let Some(ifd) = queue.pop() {
        // Bounded: a broken file could point IFDs at each other.
        seen += 1;
        if seen > 64 || ifd == 0 {
            continue;
        }
        let Some(count) = t.u16(ifd) else { continue };
        let entries = (0..count as usize).map(|k| ifd + 2 + k * 12);
        let (mut jpeg_at, mut jpeg_len, mut strip_at, mut strip_len, mut compression) = (None, None, None, None, None);
        for e in entries {
            let Some(tag) = t.u16(e) else { break };
            let value = t.value(e);
            match tag {
                0x0112 if seen == 1 => orientation = value.unwrap_or(1).clamp(1, 8) as u8,
                0x0103 => compression = value,
                0x0111 => strip_at = value,
                0x0117 => strip_len = value,
                0x0201 => jpeg_at = value,
                0x0202 => jpeg_len = value,
                // Panasonic's JpgFromRaw (RW2), an UNDEFINED block.
                0x002E => {
                    jpeg_len = t.u32(e + 4);
                    jpeg_at = t.u32(e + 8);
                }
                // SubIFDs (NEF, DNG) and the EXIF IFD can hold the preview.
                0x014A => queue.extend(t.offsets(e)),
                _ => {}
            }
        }
        if let Some(next) = t.u32(ifd + 2 + count as usize * 12) {
            queue.push(next as usize);
        }
        // A JPEG preview is either named as one, or a single strip that is
        // JPEG-compressed (6 old-style, 7 JPEG).
        let mut candidates = vec![(jpeg_at, jpeg_len)];
        if matches!(compression, Some(6 | 7)) {
            candidates.push((strip_at, strip_len));
        }
        for (at, len) in candidates {
            let (Some(at), Some(len)) = (at, len) else { continue };
            let Some(end) = (at as usize).checked_add(len as usize) else { continue };
            let jpeg = at as usize..end;
            // Lossless (sensor) JPEG in DNG starts the same way but is not
            // a picture; baseline and progressive previews have SOF0/1/2.
            if best.as_ref().is_none_or(|b| jpeg.len() > b.len()) && is_plain_jpeg(data, &jpeg) {
                best = Some(jpeg);
            }
        }
    }
    Some((best, orientation))
}

/// Whether `jpeg` is all in `data` and is a picture a normal decoder reads
/// (baseline, extended or progressive), not the lossless kind raw files keep
/// sensor data in.
fn is_plain_jpeg(data: &(impl Bytes + ?Sized), jpeg: &Range<usize>) -> bool {
    // The first frame header says which kind; the image data starts after.
    let kind = || {
        if data.at::<2>(jpeg.start)? != [0xFF, 0xD8] || jpeg.end.checked_sub(1).and_then(|e| data.at::<1>(e)).is_none()
        {
            return None;
        }
        let mut at = jpeg.start + 2;
        loop {
            let [ff, marker, a, b] = data.at(at).filter(|_| at + 4 <= jpeg.end)?;
            let len = usize::from(u16::from_be_bytes([a, b]));
            if ff != 0xFF || matches!(marker, 0xD9 | 0xDA) || len < 2 || at + 2 + len > jpeg.end {
                return None;
            }
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                return Some(marker);
            }
            at += 2 + len;
        }
    };
    matches!(kind(), Some(0xC0..=0xC2))
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    #[test]
    fn fonts_load_only_for_svgs_that_may_draw_text() {
        for svg in [
            &b"<svg><text x='1'>a</text></svg>"[..],
            b"<svg><text>a</text></svg>",
            b"<svg:svg><svg:text>a</svg:text></svg:svg>",
            b"<svg><text\n x='1'>a</text></svg>",
            b"<svg><text/></svg>",
            &[0x1f, 0x8b, 8, 0],
        ] {
            assert!(has_text(svg), "{}", String::from_utf8_lossy(svg));
        }
        for svg in [
            &b"<svg><rect width='4' height='4'/></svg>"[..],
            b"<svg><path d='M0 0'/><!-- text --></svg>",
            b"<svg><g class='text'/></svg>",
            b"<svg><textArea/></svg>",
            b"text",
            b"",
        ] {
            assert!(!has_text(svg), "{}", String::from_utf8_lossy(svg));
        }
        let fixture = std::fs::read(crate::test_dir::from_root("tests/fixtures/still.svg")).unwrap();
        assert!(!has_text(&fixture), "the fixture draws shapes only");
    }

    /// A small baseline JPEG of `w`x`h`.
    pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let b = Bgra { width: w, height: h, pixels: vec![128; (w * h * 4) as usize] };
        crate::turbo::encode(&b, 80).unwrap()
    }

    /// A little-endian TIFF: IFD0 with `ifd0` entries, then each extra IFD
    /// in `subs`, then the blobs. Entries are (tag, type, count, value);
    /// a value naming blob k is written as u32::MAX - k and patched.
    pub fn tiff(ifd0: &[(u16, u16, u32, u32)], subs: &[Vec<(u16, u16, u32, u32)>], blobs: &[Vec<u8>]) -> Vec<u8> {
        let ifd_len = |n: usize| 2 + n * 12 + 4;
        let mut ifds = vec![ifd0.to_vec()];
        ifds.extend(subs.iter().cloned());
        let mut at = 8;
        let ifd_at: Vec<usize> = ifds
            .iter()
            .map(|i| {
                let here = at;
                at += ifd_len(i.len());
                here
            })
            .collect();
        let blob_at: Vec<usize> = blobs
            .iter()
            .map(|b| {
                let here = at;
                at += b.len();
                here
            })
            .collect();
        let mut out = b"II*\0".to_vec();
        out.extend_from_slice(&8u32.to_le_bytes());
        for (k, ifd) in ifds.iter().enumerate() {
            out.extend_from_slice(&(ifd.len() as u16).to_le_bytes());
            for &(tag, ty, count, value) in ifd {
                let v = match value {
                    // Blob k.
                    v if v >= u32::MAX - 8 => blob_at[(u32::MAX - v) as usize] as u32,
                    // Sub-IFD k (written as u32::MAX - 100 - k).
                    v if v >= u32::MAX - 200 => ifd_at[(u32::MAX - 100 - v) as usize + 1] as u32,
                    v => v,
                };
                out.extend_from_slice(&tag.to_le_bytes());
                out.extend_from_slice(&ty.to_le_bytes());
                out.extend_from_slice(&count.to_le_bytes());
                out.extend_from_slice(&v.to_le_bytes());
            }
            // Only IFD0 chains nowhere; sub-IFDs are reached through tags.
            let _ = k;
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        for b in blobs {
            out.extend_from_slice(b);
        }
        out
    }

    const BLOB0: u32 = u32::MAX;
    const BLOB1: u32 = u32::MAX - 1;
    const SUB0: u32 = u32::MAX - 100;

    #[test]
    fn the_largest_jpeg_preview_is_picked_from_ifd0_and_sub_ifds() {
        let (small, large) = (jpeg(16, 12), jpeg(64, 48));
        // ARW / CR2 style: a preview named in IFD0. NEF / DNG style: a
        // JPEG strip in a sub-IFD. Orientation 6 is in IFD0.
        let raw = tiff(
            &[(0x0112, 3, 1, 6), (0x0201, 4, 1, BLOB0), (0x0202, 4, 1, small.len() as u32), (0x014A, 4, 1, SUB0)],
            &[vec![(0x0103, 3, 1, 7), (0x0111, 4, 1, BLOB1), (0x0117, 4, 1, large.len() as u32)]],
            &[small, large.clone()],
        );
        let (preview, orientation) = raw_preview(&raw).unwrap();
        assert_eq!(preview, &large[..]);
        assert_eq!(orientation, 6);
    }

    #[test]
    fn broken_or_lossless_previews_are_skipped() {
        let good = jpeg(16, 12);
        // A lossless JPEG (SOF3), as DNG stores sensor data.
        let mut lossless = vec![0xFF, 0xD8, 0xFF, 0xC3, 0x00, 0x0B];
        lossless.extend_from_slice(&[0; 9]);
        let raw = tiff(
            &[(0x0201, 4, 1, BLOB0), (0x0202, 4, 1, good.len() as u32), (0x014A, 4, 1, SUB0)],
            &[vec![(0x0103, 3, 1, 7), (0x0111, 4, 1, BLOB1), (0x0117, 4, 1, lossless.len() as u32 + 4000)]],
            &[good.clone(), lossless],
        );
        // The lossless strip runs past the end and is not a picture anyway.
        assert_eq!(raw_preview(&raw).map(|(p, o)| (p.len(), o)), Some((good.len(), 1)));
        assert_eq!(raw_preview(b"II*\0\xff\xff\xff\xff"), None);
        assert_eq!(raw_preview(b"not a tiff"), None);
        // An IFD pointing at itself ends.
        let looped = tiff(&[(0x014A, 4, 1, 8)], &[], &[]);
        assert_eq!(raw_preview(&looped), None);
    }

    #[test]
    fn raf_rw2_and_previews_found_by_scanning() {
        let (small, large) = (jpeg(16, 12), jpeg(64, 48));
        // RAF names its preview at bytes 84 and 88, big endian.
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        let at = raf.len() as u32;
        raf[84..88].copy_from_slice(&at.to_be_bytes());
        raf[88..92].copy_from_slice(&(large.len() as u32).to_be_bytes());
        raf.extend_from_slice(&large);
        raf.extend_from_slice(&[0; 32]);
        assert_eq!(raw_preview(&raf), Some((&large[..], 1)));
        // RW2 keeps it in tag 0x002E, behind the magic "IIU\0".
        let mut rw2 =
            tiff(&[(0x0112, 3, 1, 8), (0x002E, 7, large.len() as u32, BLOB0)], &[], std::slice::from_ref(&large));
        rw2[2] = b'U';
        rw2[3] = 0;
        assert_eq!(raw_preview(&rw2), Some((&large[..], 8)));
        // In a file that names no preview (CR3, ORF) the largest JPEG in it
        // is taken, even when a smaller one comes first.
        let mut boxes = b"\0\0\0\x18ftypcrx ".to_vec();
        boxes.extend_from_slice(&small);
        boxes.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 8, 0, 64, 0, 64, 1, 1, 0x11, 0]);
        boxes.extend_from_slice(&[7; 40]);
        boxes.extend_from_slice(&large);
        boxes.extend_from_slice(&[9; 40]);
        assert_eq!(raw_preview(&boxes), Some((&large[..], 1)));
        // A CR3 says how it is turned in the main directory it has in a box.
        let boxed = |name: &[u8], inside: &[u8]| [&(inside.len() as u32 + 8).to_be_bytes()[..], name, inside].concat();
        let canon = [&[7; 16][..], &boxed(b"CMT1", &tiff(&[(0x0112, 3, 1, 6)], &[], &[]))].concat();
        let cr3 = [
            boxed(b"ftyp", b"crx \0\0\0\x01"),
            boxed(b"moov", &boxed(b"uuid", &canon)),
            boxed(b"mdat", &[&small[..], &large, &[9; 40]].concat()),
        ]
        .concat();
        assert_eq!(raw_preview(&cr3), Some((&large[..], 6)));
        // A RAF whose offsets run past the end, and a cut JPEG, give none.
        assert_eq!(raw_preview(&raf[..120]), None);
        assert_eq!(raw_preview(&boxes[..30]), None);
    }

    /// From the file, the preview is the one found in the whole of it, and
    /// the sensor data is not read. A file that names none, or a small one,
    /// is left to be searched whole.
    #[test]
    fn a_named_preview_is_read_alone() {
        let temp = crate::test_dir::TempDir::new("raw-in");
        let path = temp.join("file.nef");
        let large = jpeg(1280, 40);
        let sensor = vec![0x55; 3 << 20];
        let named = |preview: &Vec<u8>| {
            tiff(
                &[(0x0112, 3, 1, 6), (0x0201, 4, 1, BLOB1), (0x0202, 4, 1, preview.len() as u32)],
                &[],
                &[sensor.clone(), preview.clone()],
            )
        };
        let raw = named(&large);
        std::fs::write(&path, &raw).unwrap();
        assert_eq!(raw_preview_in(&path), Some((large.clone(), 6)));
        assert_eq!(raw_preview(&raw), Some((&large[..], 6)));
        let file = Blocks::open(&path).unwrap();
        tiff_preview(&file).unwrap();
        assert!(file.read_in() <= 3 * (64 << 10), "{}", file.read_in());
        for whole in [named(&jpeg(64, 48)), raw[..raw.len() - 1].to_vec(), b"\0\0\0\x18ftypcrx ".to_vec(), Vec::new()] {
            std::fs::write(&path, whole).unwrap();
            assert_eq!(raw_preview_in(&path), None);
        }
        let mut raf = b"FUJIFILMCCD-RAW 0201FF383501".to_vec();
        raf.resize(100, 0);
        raf[84..88].copy_from_slice(&100u32.to_be_bytes());
        raf[88..92].copy_from_slice(&(large.len() as u32).to_be_bytes());
        raf.extend_from_slice(&large);
        std::fs::write(&path, &raf).unwrap();
        assert_eq!(raw_preview_in(&path), Some((large, 1)));
    }

    #[test]
    fn a_found_preview_keeps_the_raw_files_orientation() {
        // An ORF names no preview (it is in the maker note) but records
        // orientation 6, and the preview has none of its own.
        let large = jpeg(64, 48);
        let mut orf = tiff(&[(0x0112, 3, 1, 6)], &[], &[]);
        orf[2..4].copy_from_slice(b"RO");
        orf.extend_from_slice(&[0; 16]);
        orf.extend_from_slice(&large);
        assert_eq!(raw_preview(&orf), Some((&large[..], 6)));
    }

    #[test]
    fn a_cut_jpeg_does_not_hide_the_whole_one_after_it() {
        // A preview cut short in its coded data, then a whole one.
        // Noise, so most of the cut file is coded data.
        let noise = Bgra { width: 64, height: 48, pixels: (0..64 * 48 * 4).map(|i| (i * 37 % 251) as u8).collect() };
        let (cut, whole) = (crate::turbo::encode(&noise, 90).unwrap(), jpeg(32, 24));
        assert!(cut.len() > 2000, "{}", cut.len());
        let cut = &cut[..cut.len() / 2];
        let data = [b"\0\0\0\x18ftypcrx ".as_slice(), cut, &[0; 8], &whole, &[0; 8]].concat();
        assert_eq!(largest_jpeg(&data), Some(&whole[..]));
    }

    #[test]
    fn many_lossless_tiles_do_not_stop_the_look_before_the_picture() {
        // 300 tiles of sensor data (lossless JPEG), then the preview.
        let tile =
            [&[0xFF, 0xD8, 0xFF, 0xC3, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0][..], &[1; 20], &[0xFF, 0xD9]].concat();
        let preview = jpeg(32, 24);
        let data = [tile.repeat(300), preview.clone()].concat();
        assert_eq!(largest_jpeg(&data), Some(&preview[..]));
    }

    #[test]
    fn starts_leading_to_the_same_coded_data_read_it_once() {
        // 1,024 starts of a JPEG whose APP segments all end where one frame
        // header and one scan begin, then 2 MB of coded data, a stray
        // marker and an end of image. Each start read the 2 MB again.
        let starts = 1024;
        let p = 8 * starts + 16;
        let mut data = Vec::new();
        for i in 0..starts {
            // From the marker's length field to the frame header at `p`.
            let len = (p - 8 * i - 4) as u16;
            data.extend_from_slice(&[0xFF, 0xD8, 0xFF, 0xE0]);
            data.extend_from_slice(&len.to_be_bytes());
            data.extend_from_slice(&[0, 0]);
        }
        data.resize(p, 0);
        data.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0]);
        data.extend_from_slice(&[0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 0x3F, 0]);
        data.resize(data.len() + (2 << 20), 0);
        data.extend_from_slice(&[0xFF, 0x01, 0, 0, 0, 0xFF, 0xD9]);
        CODED.set(0);
        assert_eq!(largest_jpeg(&data), None);
        assert!(CODED.get() <= 3 * data.len(), "{} bytes read of a file of {}", CODED.get(), data.len());
    }

    #[test]
    fn a_file_of_unfinished_jpegs_is_looked_through_once() {
        // 256 starts of a JPEG with a frame and a scan but no end, then 8 MB
        // of nothing. Before the last end of image was checked, each was
        // read to the end of the file, 256 passes over it.
        let one =
            [&[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0][..], &[0xFF, 0xDA, 0, 2, 1, 2, 3]].concat();
        let mut data = one.repeat(256);
        data.resize(data.len() + (8 << 20), 0);
        CODED.set(0);
        assert_eq!(largest_jpeg(&data), None);
        assert_eq!(CODED.get(), 0, "no end of image, so nothing is read");
    }

    #[test]
    fn webp_stills_decode_scaled_and_animations_are_left_alone() {
        let mut still = Vec::new();
        let img = image::RgbaImage::from_fn(80, 40, |x, _| {
            if x < 40 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 255]) }
        });
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut still), image::ImageFormat::WebP)
            .unwrap();
        let (b, full) = decode_webp(&still, 1000).unwrap().unwrap();
        assert_eq!((b.width, b.height, full), (80, 40, (80, 40)), "never enlarged");
        assert_eq!(&b.pixels[..4], &[0, 0, 255, 255], "red, as BGRA");
        let (small, full) = decode_webp(&still, 20).unwrap().unwrap();
        assert_eq!((small.width, small.height, full), (20, 10, (80, 40)));
        assert!(decode_webp(b"RIFF\0\0\0\0WEBPjunk", 100).unwrap().is_err());
    }

    #[test]
    fn characterization_webp_rounds_fractional_sizes_and_keeps_one_pixel() {
        for (w, h, expected) in [(83, 37, (19, 8)), (37, 83, (8, 19)), (83, 1, (19, 1))] {
            let mut data = std::io::Cursor::new(Vec::new());
            image::RgbImage::new(w, h).write_to(&mut data, image::ImageFormat::WebP).unwrap();
            for (target, size) in [(0, (1, 1)), (1, (1, 1)), (19, expected), (83, (w, h)), (100, (w, h))] {
                let (b, full) = decode_webp(data.get_ref(), target).unwrap().unwrap();
                assert_eq!(full, (w, h));
                assert_eq!((b.width, b.height), size, "{w}x{h}, target {target}");
                assert_eq!(b.pixels.len(), (size.0 * size.1 * 4) as usize);
            }
        }
    }

    #[test]
    fn photoshop_files_give_their_flattened_picture() {
        // 2x1 RGB, PackBits: red = [10, 20], green = [30, 30] (a run), blue = [40, 50].
        let mut psd = b"8BPS\0\x01\0\0\0\0\0\0\0\x03".to_vec();
        psd.extend_from_slice(&1u32.to_be_bytes());
        psd.extend_from_slice(&2u32.to_be_bytes());
        psd.extend_from_slice(&[0, 8, 0, 3]);
        psd.extend_from_slice(&[0; 12]); // empty color data, resources, layers
        psd.extend_from_slice(&[0, 1]); // PackBits
        let lines: [&[u8]; 3] = [&[1, 10, 20], &[255, 30], &[1, 40, 50]];
        for l in lines {
            psd.extend_from_slice(&(l.len() as u16).to_be_bytes());
        }
        for l in lines {
            psd.extend_from_slice(l);
        }
        let b = decode_psd(&psd).unwrap();
        assert_eq!((b.width, b.height), (2, 1));
        assert_eq!(b.pixels, vec![40, 30, 10, 255, 50, 30, 20, 255]);
        // Cut short anywhere: an error, never a panic.
        for n in 0..psd.len() {
            assert!(decode_psd(&psd[..n]).is_err(), "cut at {n}");
        }
        psd[24..26].copy_from_slice(&[0, 4]);
        assert!(decode_psd(&psd).is_err(), "CMYK");
    }

    /// A 1x1 RGB Photoshop file with a fourth channel, `extra`, and these
    /// image resources and layers and masks.
    fn psd_of(extra: u8, resources: &[u8], layers: &[u8]) -> Vec<u8> {
        let mut d = b"8BPS\0\x01\0\0\0\0\0\0\0\x04\0\0\0\x01\0\0\0\x01\0\x08\0\x03".to_vec();
        d.extend_from_slice(&[0; 4]); // no color mode data
        for section in [resources, layers] {
            d.extend_from_slice(&(section.len() as u32).to_be_bytes());
            d.extend_from_slice(section);
        }
        d.extend_from_slice(&[0, 0, 200, 30, 30, extra]); // raw
        d
    }

    /// The fourth channel is the picture's transparency only where the file
    /// says so, with a negative layer count. Otherwise it is a selection
    /// saved in Photoshop, and the picture is opaque.
    #[test]
    fn a_selection_saved_in_a_photoshop_file_is_not_its_transparency() {
        let alpha = |layers: &[u8]| decode_psd(&psd_of(0, &[], layers)).unwrap().pixels[3];
        let counted = |n: i16| [&[0, 0, 0, 2][..], &n.to_be_bytes()].concat();
        assert_eq!(alpha(&[]), 255, "flattened, with a saved selection");
        assert_eq!(alpha(&counted(1)), 255, "layers over a background, with a saved selection");
        assert_eq!(alpha(&counted(-1)), 0, "transparent");
        // A 16-bit file keeps its layers in a block after the (empty) layer
        // info and mask info.
        let deep = |n: i16| [&[0; 8][..], b"8BIMLr16\0\0\0\x02", &n.to_be_bytes(), &[0, 0]].concat();
        assert_eq!(alpha(&deep(1)), 255);
        assert_eq!(alpha(&deep(-1)), 0);
        // A broken length, too short to hold the count or past the section.
        assert_eq!(alpha(&[0, 0, 0, 1, 0xFF]), 255);
        assert_eq!(alpha(&[0, 0, 0, 9, 0xFF, 0xFF]), 255);
        assert_eq!(alpha(&[&[0; 8][..], b"8BIMLr16\0\0\0\x01\xFF\0\0\0"].concat()), 255);
        // Cut short anywhere: an error, never a panic.
        let whole = psd_of(0, &[], &deep(-1));
        for n in 0..whole.len() {
            assert!(decode_psd(&whole[..n]).is_err(), "cut at {n}");
        }
    }

    #[test]
    fn a_photoshop_files_color_profile_is_read() {
        let block = |id: u16, name: &[u8], body: &[u8]| {
            let mut b = [b"8BIM", &id.to_be_bytes()[..], name, &(body.len() as u32).to_be_bytes(), body].concat();
            b.resize(b.len().next_multiple_of(2), 0);
            b
        };
        // Another resource first, with a name and an odd length.
        let resources = [block(1005, b"\x02ab\0", &[1, 2, 3]), block(1039, &[0, 0], b"profile")].concat();
        assert_eq!(crate::icc::embedded(&psd_of(255, &resources, &[])).as_deref(), Some(&b"profile"[..]));
        assert_eq!(crate::icc::embedded(&psd_of(255, &[], &[])), None);
        let p3 = moxcms::ColorProfile::new_display_p3().encode().unwrap();
        let b = decode_psd(&psd_of(255, &block(1039, &[0, 0], &p3), &[])).unwrap();
        assert!(b.pixels[2] > 200, "a Display P3 red is redder in sRGB: {:?}", b.pixels);
    }

    /// A header bigger than its file is refused before room is made for it. A
    /// 52-byte file whose header claims 255 channels of 16-bit samples asked
    /// for 4.4 GB before reading a single plane. Found by fuzzing.
    #[test]
    fn a_header_bigger_than_its_file_is_refused_before_allocating() {
        let mut d = b"8BPS".to_vec();
        d.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]);
        d.extend_from_slice(&255u16.to_be_bytes()); // channels
        d.extend_from_slice(&10_000u32.to_be_bytes()); // height
        d.extend_from_slice(&10_000u32.to_be_bytes()); // width
        d.extend_from_slice(&16u16.to_be_bytes());
        d.extend_from_slice(&3u16.to_be_bytes()); // RGB
        d.extend_from_slice(&[0; 12]); // empty sections
        d.extend_from_slice(&1u16.to_be_bytes()); // PackBits
        d.extend_from_slice(&[0; 16]);
        assert!(decode_psd(&d).is_err());
        let at = d.len() - 18;
        d[at..at + 2].copy_from_slice(&0u16.to_be_bytes()); // raw
        assert!(decode_psd(&d).is_err());
        // Also found by fuzzing: a section length near usize::MAX overflowed
        // the offset of the next one.
        let wrap = include_bytes!("../../../tests/fixtures/psd-offset-overflow.psd");
        assert!(decode_psd(wrap).is_err());
    }

    #[test]
    fn svgs_are_drawn_at_the_size_asked() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="20" height="20" fill="#ff0000"/><rect x="20" width="20" height="20" fill="#0000ff" fill-opacity="0.5"/></svg>"##;
        let b = decode_svg(svg, 200).unwrap();
        assert_eq!((b.width, b.height), (200, 100));
        let px = |x: u32, y: u32| b.pixels[((y * b.width + x) * 4) as usize..][..4].to_vec();
        assert_eq!(px(50, 50), vec![0, 0, 255, 255], "red, as BGRA");
        let half = px(150, 50);
        assert_eq!((half[0], half[3]), (255, 128), "blue at half opacity, not premultiplied: {half:?}");
        assert!(decode_svg(b"<svg", 100).is_err());
    }
}
