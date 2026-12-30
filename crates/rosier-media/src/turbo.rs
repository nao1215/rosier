//! Minimal binding to the system libjpeg-turbo (TurboJPEG 2.x API).
//!
//! It is here for scaled decoding. libjpeg-turbo can skip most of the IDCT work
//! and emit 1/2, 1/4 or 1/8 sized output directly, which is far cheaper than
//! decoding a 12 MP photo at full size and shrinking it afterwards. It also
//! encodes the cached thumbnails, several times faster than the image crate.

#![expect(unsafe_code, reason = "the binding to libjpeg-turbo")]

use std::ffi::{CStr, c_char, c_int, c_uchar, c_ulong, c_void};

use anyhow::{Result, bail};
use rayon::prelude::*;

use crate::pixels::Bgra;

type TjHandle = *mut c_void;

const TJPF_BGRA: c_int = 8;
const TJFLAG_FASTDCT: c_int = 2048;

// The system libturbojpeg by default; with `vendored-turbojpeg` (CI and the
// release builds) turbojpeg-sys builds libjpeg-turbo 3.x, which still exports
// these TurboJPEG 2.x functions, and links it statically.
#[cfg(feature = "vendored-turbojpeg")]
use turbojpeg_sys as _;

#[cfg_attr(not(feature = "vendored-turbojpeg"), link(name = "turbojpeg"))]
unsafe extern "C" {
    fn tjInitDecompress() -> TjHandle;
    fn tjDecompressHeader3(
        handle: TjHandle,
        jpeg_buf: *const c_uchar,
        jpeg_size: c_ulong,
        width: *mut c_int,
        height: *mut c_int,
        jpeg_subsamp: *mut c_int,
        jpeg_colorspace: *mut c_int,
    ) -> c_int;
    fn tjDecompress2(
        handle: TjHandle,
        jpeg_buf: *const c_uchar,
        jpeg_size: c_ulong,
        dst_buf: *mut c_uchar,
        width: c_int,
        pitch: c_int,
        height: c_int,
        pixel_format: c_int,
        flags: c_int,
    ) -> c_int;
    fn tjInitCompress() -> TjHandle;
    fn tjCompress2(
        handle: TjHandle,
        src_buf: *const c_uchar,
        width: c_int,
        pitch: c_int,
        height: c_int,
        pixel_format: c_int,
        jpeg_buf: *mut *mut c_uchar,
        jpeg_size: *mut c_ulong,
        jpeg_subsamp: c_int,
        jpeg_qual: c_int,
        flags: c_int,
    ) -> c_int;
    fn tjFree(buffer: *mut c_uchar);
    fn tjDestroy(handle: TjHandle) -> c_int;
    fn tjGetErrorStr2(handle: TjHandle) -> *const c_char;
    fn tjGetErrorCode(handle: TjHandle) -> c_int;
}

const TJERR_WARNING: c_int = 0;
const TJSAMP_420: c_int = 2;

struct Handle(TjHandle);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from tjInit*, and is destroyed once. Null is
        // allowed.
        unsafe { tjDestroy(self.0) };
    }
}

impl Handle {
    /// Creates a decoder and reads the header of `data`. Decoding the pixels
    /// then reuses it.
    fn with_header(data: &[u8]) -> Result<(Self, c_int, c_int)> {
        // SAFETY: takes nothing, and returns null when it fails.
        let h = Self(unsafe { tjInitDecompress() });
        if h.0.is_null() {
            bail!("tjInitDecompress failed");
        }
        let (mut w, mut ht, mut ss, mut cs) = (0, 0, 0, 0);
        // SAFETY: the pointer and length are one slice, and the four numbers
        // outlive the call.
        let rc = unsafe {
            tjDecompressHeader3(h.0, data.as_ptr(), data.len() as c_ulong, &mut w, &mut ht, &mut ss, &mut cs)
        };
        if rc != 0 {
            bail!("jpeg header: {}", h.error());
        }
        // Some libjpeg-turbo versions return success with zero dimensions
        // after warning about a truncated header. Such an image has no
        // pixels; accepting it makes the thumbnail crop underflow.
        if w <= 0 || ht <= 0 {
            bail!("jpeg header: invalid dimensions {w}x{ht}");
        }
        Ok((h, w, ht))
    }

    fn error(&self) -> String {
        // SAFETY: libjpeg-turbo returns a NUL-terminated string in the handle,
        // copied before the handle is used again.
        unsafe { CStr::from_ptr(tjGetErrorStr2(self.0)) }.to_string_lossy().into_owned()
    }
}

/// Returns the JPEG's full-size dimensions without decoding pixels.
pub fn dimensions(data: &[u8]) -> Result<(u32, u32)> {
    let (_, w, ht) = Handle::with_header(data)?;
    Ok((w as u32, ht as u32))
}

/// The most bytes a decoded JPEG may take (`crate::picture::MAX_DECODED_BYTES`).
const MAX_BYTES: u64 = 1 << 30;

/// The largest JPEG decoded whole where 5/8 of it would do, for the memory it
/// takes until it is made smaller (100 MB).
const WHOLE_PIXELS: u64 = 25_000_000;

/// Decodes `data` at the smallest libjpeg-turbo scale (n/8) whose longer side
/// is still at least `min_long_side`, so the caller only does a small final
/// resize. Pass `u32::MAX` to decode at full size.
pub fn decode_scaled(data: &[u8], min_long_side: u32) -> Result<Bgra> {
    let (h, w, ht) = Handle::with_header(data)?;
    decode_at(&h, data, (w, ht), eighths((w, ht), min_long_side))
}

/// `decode_scaled` on every thread, for a picture that is waited for. A small one,
/// or one that cannot be cut into bands, takes one thread.
pub(crate) fn decode_scaled_at_once(data: &[u8], min_long_side: u32) -> Result<Bgra> {
    let (h, w, ht) = Handle::with_header(data)?;
    let num = eighths((w, ht), min_long_side);
    let threads = rayon::current_num_threads().min(MOST_THREADS).min(data.len() / BYTES_A_THREAD);
    let large = w as u64 * ht as u64 >= LEAST_PIXELS;
    let bands = (large && threads > 1).then(|| decode_bands(data, (w, ht), num, threads)).flatten();
    bands.map_or_else(|| decode_at(&h, data, (w, ht), num), Ok)
}

/// A smaller picture takes one thread less than a frame of the screen. With the
/// pages of a comic on every thread, rosier held 20 MB more and turned them no
/// sooner.
const LEAST_PIXELS: u64 = 8_000_000;
/// Fewer bytes of a JPEG than this are not worth another thread.
const BYTES_A_THREAD: usize = 200_000;
const MOST_THREADS: usize = 16;

/// How many eighths of a picture of `size` to decode for `min_long_side`.
fn eighths((w, ht): (c_int, c_int), min_long_side: u32) -> c_int {
    let long = w.max(ht) as u32;
    // libjpeg-turbo supports n/8 for n in 1..=8 when shrinking.
    let num = (1..=8).find(|n| (long * n).div_ceil(8) >= min_long_side).unwrap_or(8) as c_int;
    // It has no SIMD for 5/8 to 7/8, which took longer than all of the picture
    // (24 MP: 102 ms at 6/8, 71 ms whole).
    if num > 4 && w as u64 * ht as u64 <= WHOLE_PIXELS { 8 } else { num }
}

/// `decode_at` in bands (see `jpeg_parts`). None when it cannot be, or when any of
/// them has something wrong with it.
fn decode_bands(data: &[u8], (w, ht): (c_int, c_int), num: c_int, threads: usize) -> Option<Bgra> {
    let (width, height) = ((w * num + 7) as usize / 8, (ht * num + 7) as usize / 8);
    if (width * 4 * height) as u64 > MAX_BYTES {
        return None;
    }
    let cut = crate::jpeg_parts::Cut::new(data, threads)?;
    let (mcu_h, rows) = cut.rows();
    // A whole number of lines, as a row of MCUs has eights of them.
    let line = |row: usize| (row * mcu_h * num as usize / 8).min(height);
    // A few for each thread, as each holds its band twice for a while.
    let each = rows.div_ceil(threads * 2).max(4);
    let mut pixels = vec![0u8; width * 4 * height];
    let mut left = pixels.as_mut_slice();
    let mut bands = Vec::new();
    for from in (0..rows).step_by(each) {
        let to = (from + each).min(rows);
        let (own, rest) = left.split_at_mut((line(to) - line(from)) * width * 4);
        bands.push((from, to, own));
        left = rest;
    }
    let done = bands.into_par_iter().map(|(from, to, own)| {
        let band = cut.band(from, to)?;
        let (h, w, ht) = Handle::with_header(&band.jpeg).ok()?;
        let b = decode_whole(&h, &band.jpeg, (w, ht), num, false).ok()?;
        let skip = band.before * num as usize / 8 * width * 4;
        own.copy_from_slice(b.pixels.get(skip..skip + own.len())?);
        Some(())
    });
    done.collect::<Option<()>>()?;
    Some(Bgra { width: width as u32, height: height as u32, pixels })
}

/// Decodes `data`, a JPEG of the size `(w, ht)`, at `num` eighths of it.
fn decode_at(h: &Handle, data: &[u8], size: (c_int, c_int), num: c_int) -> Result<Bgra> {
    // A non-fatal warning (e.g. a truncated file) still yields usable pixels.
    decode_whole(h, data, size, num, true)
}

/// `decode_at`, which takes a file with a warning only if it is told to
/// (`leniently`).
fn decode_whole(h: &Handle, data: &[u8], (w, ht): (c_int, c_int), num: c_int, leniently: bool) -> Result<Bgra> {
    let sw = (w * num + 7) / 8;
    let sh = (ht * num + 7) / 8;
    let pitch = sw * 4;
    // Worked out wide: in 32 bits it went wrong past about 61,500 pixels a
    // side. Past 1 GB, as the other decoders, it is refused.
    let bytes = pitch as u64 * sh as u64;
    if bytes > MAX_BYTES {
        bail!("jpeg decode: {sw}x{sh} is too large");
    }
    let mut pixels = vec![0u8; bytes as usize];
    // SAFETY: `data` is one slice, and `pixels` holds `sh` lines of `pitch`
    // bytes, what the header read just before says it writes.
    let rc = unsafe {
        tjDecompress2(
            h.0,
            data.as_ptr(),
            data.len() as c_ulong,
            pixels.as_mut_ptr(),
            sw,
            pitch,
            sh,
            TJPF_BGRA,
            TJFLAG_FASTDCT,
        )
    };
    // SAFETY: the handle is live.
    if rc != 0 && !leniently || rc != 0 && unsafe { tjGetErrorCode(h.0) } != TJERR_WARNING {
        bail!("jpeg decode: {}", h.error());
    }
    Ok(Bgra { width: sw as u32, height: sh as u32, pixels })
}

/// Encodes BGRA pixels as a JPEG of `quality` (1 to 100), 4:2:0.
pub fn encode(b: &Bgra, quality: u8) -> Result<Vec<u8>> {
    encode_as(b, quality, TJSAMP_420)
}

/// `encode` with the colors at the resolution `subsamp` says.
fn encode_as(b: &Bgra, quality: u8, subsamp: c_int) -> Result<Vec<u8>> {
    if b.pixels.len() < (b.width as usize) * (b.height as usize) * 4 {
        bail!("jpeg encode: buffer smaller than {}x{}", b.width, b.height);
    }
    // SAFETY: takes nothing, and returns null when it fails.
    let h = Handle(unsafe { tjInitCompress() });
    if h.0.is_null() {
        bail!("tjInitCompress failed");
    }
    let mut buf: *mut c_uchar = std::ptr::null_mut();
    let mut size: c_ulong = 0;
    // SAFETY: the source holds width * height BGRA pixels (checked above);
    // libjpeg-turbo allocates `buf`, which is freed below with tjFree.
    let rc = unsafe {
        tjCompress2(
            h.0,
            b.pixels.as_ptr(),
            b.width as c_int,
            (b.width * 4) as c_int,
            b.height as c_int,
            TJPF_BGRA,
            &mut buf,
            &mut size,
            subsamp,
            c_int::from(quality.clamp(1, 100)),
            TJFLAG_FASTDCT,
        )
    };
    // SAFETY: libjpeg-turbo wrote `size` bytes at `buf`.
    let out = (!buf.is_null()).then(|| unsafe { std::slice::from_raw_parts(buf, size as usize) }.to_vec());
    // SAFETY: `buf` is libjpeg-turbo's or null, and was copied above.
    unsafe { tjFree(buf) };
    if rc != 0 {
        bail!("jpeg encode: {}", h.error());
    }
    out.ok_or_else(|| anyhow::anyhow!("jpeg encode: no output"))
}

#[cfg(test)]
mod tests {
    /// A JPEG whose header says it is huge is refused before its pixels are
    /// held. The size was worked out in 32 bits and went wrong past about
    /// 61,500 pixels a side.
    #[test]
    fn a_jpeg_of_huge_size_is_refused() {
        let b = Bgra { width: 8, height: 8, pixels: vec![100; 8 * 8 * 4] };
        let mut jpeg = encode(&b, 90).unwrap();
        // The frame header (SOF0: FF C0, length, precision, then height
        // and width): 30,000 pixels square.
        let at = jpeg.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
        jpeg[at + 5..at + 7].copy_from_slice(&30000u16.to_be_bytes());
        jpeg[at + 7..at + 9].copy_from_slice(&30000u16.to_be_bytes());
        let err = decode_scaled(&jpeg, u32::MAX).err().expect("refused").to_string();
        assert!(err.contains("too large"), "{err}");
    }

    use super::*;

    #[test]
    fn encodes_and_decodes_at_scale() {
        // Left half dark, right half light.
        let (w, h) = (64u32, 32u32);
        let mut pixels = Vec::new();
        for _ in 0..h {
            for x in 0..w {
                let v = if x < w / 2 { 20 } else { 230 };
                pixels.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let jpeg = encode(&Bgra { width: w, height: h, pixels }, 90).unwrap();
        assert_eq!(dimensions(&jpeg).unwrap(), (64, 32));
        let full = decode_scaled(&jpeg, u32::MAX).unwrap();
        assert_eq!((full.width, full.height), (64, 32));
        assert!(full.pixels[0] < 60 && full.pixels[(w as usize - 1) * 4] > 190);
        // A quarter is the smallest n/8 scale at least 16 px long.
        let quarter = decode_scaled(&jpeg, 16).unwrap();
        assert_eq!((quarter.width, quarter.height), (16, 8));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(dimensions(b"not a jpeg").is_err());
        assert!(decode_scaled(b"not a jpeg", 10).is_err());
        assert!(encode(&Bgra { width: 4, height: 4, pixels: vec![0; 8] }, 80).is_err());
    }

    #[test]
    fn truncated_headers_cannot_decode_to_an_empty_image() {
        let jpeg = encode(&Bgra { width: 4, height: 4, pixels: vec![255; 64] }, 85).unwrap();
        for end in [8, 16, 33, 64] {
            assert!(dimensions(&jpeg[..end]).is_err(), "header cut at {end}");
            assert!(decode_scaled(&jpeg[..end], 64).is_err(), "decode cut at {end}");
        }
    }

    /// The time each scale takes, for `WHOLE_PIXELS`.
    #[test]
    #[ignore = "a measurement, requires ROSIER_JPEG"]
    fn time_of_each_scale() {
        let data = std::fs::read(std::env::var_os("ROSIER_JPEG").unwrap()).unwrap();
        let (h, w, ht) = Handle::with_header(&data).unwrap();
        for n in 1..=8 {
            let mut ms: Vec<f64> = (0..15)
                .map(|_| {
                    let t = std::time::Instant::now();
                    std::hint::black_box(decode_at(&h, &data, (w, ht), n).unwrap());
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            ms.sort_by(f64::total_cmp);
            eprintln!("{n}/8 {:.1} ms", ms[7]);
        }
    }

    /// A scale without SIMD is left for the whole picture, the others are kept.
    #[test]
    fn only_scales_with_simd_are_used() {
        let b = Bgra { width: 800, height: 400, pixels: vec![120; 800 * 400 * 4] };
        let jpeg = encode(&b, 90).unwrap();
        let width = |long| decode_scaled(&jpeg, long).unwrap().width;
        assert_eq!([100, 200, 300, 400, 401, 600, 700, 800].map(width), [100, 200, 300, 400, 800, 800, 800, 800]);
    }

    /// A picture of `w` by `h` with edges, slopes and noise, more of it toward the
    /// bottom.
    fn busy(w: u32, h: u32) -> Bgra {
        let mut x = 7u32;
        let mut noise = move || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            x >> 24
        };
        let pixel = |k: u32, noise: &mut dyn FnMut() -> u32| {
            let (px, py) = (k % w, k / w);
            let n = noise() * (py + 1) / h / 3;
            let of = |v: u32| ((v + n) % 256) as u8;
            [of(px * 255 / w), of((px / 37 + py / 23) % 2 * 200), of(py * 255 / h), 255]
        };
        Bgra { width: w, height: h, pixels: (0..w * h).flat_map(|k| pixel(k, &mut noise)).collect() }
    }

    fn whole(jpeg: &[u8], num: c_int) -> Bgra {
        let (h, w, ht) = Handle::with_header(jpeg).unwrap();
        decode_at(&h, jpeg, (w, ht), num).unwrap()
    }

    fn banded(jpeg: &[u8], num: c_int, threads: usize) -> Option<Bgra> {
        let (_, w, ht) = Handle::with_header(jpeg).unwrap();
        decode_bands(jpeg, (w, ht), num, threads)
    }

    /// Decoded in bands, a JPEG has the pixels it has decoded in one piece, to the
    /// last bit, at every scale and with every resolution of the colors.
    #[test]
    fn bands_have_the_same_pixels_as_the_whole() {
        // 4:4:4, 4:2:2, 4:2:0, gray, 4:4:0 and 4:1:1.
        for subsamp in 0..6 {
            for (w, h, quality) in [(701, 533, 90), (640, 480, 50), (333, 900, 100), (1000, 170, 75)] {
                let jpeg = encode_as(&busy(w, h), quality, subsamp).unwrap();
                for num in 1..=8 {
                    let b = banded(&jpeg, num, 2 + num as usize % 5);
                    let b = b.unwrap_or_else(|| panic!("in one piece: {subsamp} {w}x{h} {num}/8"));
                    let all = whole(&jpeg, num);
                    assert_eq!((b.width, b.height), (all.width, all.height));
                    assert!(b.pixels == all.pixels, "{subsamp} {w}x{h} {num}/8 at {quality}");
                }
            }
        }
    }

    /// One with marks is cut at them.
    #[test]
    fn a_jpeg_that_starts_anew_is_cut_at_its_marks() {
        // 352 by 256, 22 MCUs by 16, with a mark after as many as the name says.
        let read = |every: u32| {
            let dir = crate::test_dir::from_root("tests/fixtures");
            std::fs::read(dir.join(format!("restart-{every}.jpg"))).unwrap()
        };
        for every in [22, 44, 11, 33] {
            let jpeg = read(every);
            for num in 1..=8 {
                let b = banded(&jpeg, num, 4).unwrap_or_else(|| panic!("in one piece: {every}"));
                assert!(b.pixels == whole(&jpeg, num).pixels, "every {every}, {num}/8");
            }
            // One mark out of order.
            let mut hurt = jpeg;
            let mark = hurt.windows(2).position(|w| w == [0xFF, 0xD1]).unwrap();
            hurt[mark + 1] = 0xD3;
            assert!(banded(&hurt, 8, 4).is_none());
        }
        // One every 21 meets a row at the 21st only.
        assert!(banded(&read(21), 8, 4).is_none());
    }

    /// One that is cut off, has bytes changed or something after its end is decoded
    /// as before.
    #[test]
    fn a_damaged_jpeg_is_decoded_in_one_piece() {
        let jpeg = encode(&busy(900, 700), 85).unwrap();
        let mut after = jpeg.clone();
        after.extend([0, 1, 0xFF, 0xD8, 0xFF, 3, 0xFF, 0, 9]);
        assert!(banded(&after, 8, 4).unwrap().pixels == whole(&jpeg, 8).pixels);
        assert!(banded(&jpeg[..jpeg.len() / 2], 8, 4).is_none());
        let mut bad = 0;
        for k in 0..60 {
            let mut hurt = jpeg.clone();
            let at = 700 + (jpeg.len() - 710) * k / 60;
            hurt[at] ^= 0x15;
            let Some(b) = banded(&hurt, 8, 4) else {
                bad += 1;
                continue;
            };
            assert!(b.pixels == whole(&hurt, 8).pixels, "byte {at}");
        }
        assert!(bad > 0);
    }

    /// A gray JPEG of `w` by `h` with the codes `codes` ("01 1..."), and its DC and AC
    /// tables as pairs of a length and a symbol, shortest first.
    fn by_hand(w: u16, h: u16, dc: &[(u8, u8)], ac: &[(u8, u8)], codes: &str) -> Vec<u8> {
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
        out.extend([1; 64]);
        for (class, table) in [(0x00, dc), (0x10, ac)] {
            out.extend([0xFF, 0xC4, 0, 19 + table.len() as u8, class]);
            out.extend((1..=16).map(|len| table.iter().filter(|t| t.0 == len).count() as u8));
            out.extend(table.iter().map(|t| t.1));
        }
        let ([h1, h0], [w1, w0]) = (h.to_be_bytes(), w.to_be_bytes());
        out.extend([0xFF, 0xC0, 0, 11, 8, h1, h0, w1, w0, 1, 1, 0x11, 0]);
        out.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 63, 0]);
        let bits: Vec<u8> = codes.bytes().filter(|b| b.is_ascii_digit()).map(|b| b - b'0').collect();
        for byte in bits.chunks(8) {
            let byte = (0..8).fold(0, |all, k| all << 1 | byte.get(k).copied().unwrap_or(1));
            out.push(byte);
            if byte == 0xFF {
                out.push(0);
            }
        }
        out.extend([0xFF, 0xD9]);
        out
    }

    /// Codes that read as large steps from the wrong place add up past 32 bits there.
    #[test]
    fn codes_read_from_the_wrong_place_may_add_up_to_anything() {
        let codes = format!("0 011 000 010 {}", "0000000000001010 ".repeat(2_253_000));
        let jpeg = by_hand(12_008, 12_008, &[(1, 0), (2, 11)], &[(2, 0x0A), (3, 0), (3, 3)], &codes);
        if let Some(b) = banded(&jpeg, 1, 2) {
            assert!(b.pixels == whole(&jpeg, 1).pixels);
        }
    }

    /// The bits of the last number are missing.
    #[test]
    fn a_last_code_past_the_end_is_not_read_in_bands() {
        let tables = [(1, 0), (2, 0xF0), (3, 0xE1)];
        let codes = format!("{} 0 10 10 10 110", "00".repeat(1_599_999));
        assert!(banded(&by_hand(12_800, 8_000, &[(1, 0)], &tables, &codes), 1, 4).is_none());
        let codes = format!("{} 0 10 10 10 110 1", "00".repeat(1_599_999));
        let jpeg = by_hand(12_800, 8_000, &[(1, 0)], &tables, &codes);
        assert!(banded(&jpeg, 1, 4).is_none_or(|b| b.pixels == whole(&jpeg, 1).pixels));
    }

    /// What would take far more memory than the picture is left to one thread.
    #[test]
    fn a_jpeg_made_to_take_memory_is_not_cut() {
        // More MCUs than any photo.
        let jpeg = by_hand(20_000, 20_000, &[(1, 0)], &[(1, 0)], "00");
        assert!(banded(&jpeg, 1, 4).is_none());
        // Segments that each band would have again, and bytes after the end. Neither
        // is looked at.
        let plain = encode(&busy(700, 500), 80).unwrap();
        let mut large = plain[..2].to_vec();
        for _ in 0..40 {
            large.extend([0xFF, 0xE0, 0xFF, 0xFF]);
            large.extend([0; 65_533]);
        }
        large.extend(&plain[2..]);
        large.extend(vec![0xFF; 1 << 20]);
        assert!(banded(&large, 8, 8).unwrap().pixels == whole(&plain, 8).pixels);
    }

    /// The time a photo takes in one piece and in bands.
    #[test]
    #[ignore = "a measurement, requires ROSIER_JPEG"]
    fn time_in_bands() {
        for file in std::env::split_paths(&std::env::var_os("ROSIER_JPEG").unwrap()) {
            let data = std::fs::read(&file).unwrap();
            for long in [1920, 2560, 3840, u32::MAX] {
                let time = |f: &dyn Fn() -> Bgra| {
                    let mut ms: Vec<f64> = (0..9)
                        .map(|_| {
                            let t = std::time::Instant::now();
                            std::hint::black_box(f());
                            t.elapsed().as_secs_f64() * 1000.0
                        })
                        .collect();
                    ms.sort_by(f64::total_cmp);
                    ms[4]
                };
                let one = time(&|| decode_scaled(&data, long).unwrap());
                let all = time(&|| decode_scaled_at_once(&data, long).unwrap());
                let same =
                    decode_scaled(&data, long).unwrap().pixels == decode_scaled_at_once(&data, long).unwrap().pixels;
                let (w, ht) = dimensions(&data).unwrap();
                let cut = crate::jpeg_parts::Cut::new(&data, 8).is_some();
                eprintln!(
                    "{} {w}x{ht} for {long}: {one:.1} ms, in bands {all:.1} ms, same {same}, cut {cut}",
                    file.display()
                );
            }
        }
    }

    /// Every JPEG of a folder, in bands and whole. The files are the ones to try
    /// after a change here, as the tests have pictures made up.
    #[test]
    #[ignore = "requires ROSIER_JPEGS, a folder"]
    fn bands_of_a_folder() {
        let dir = std::env::var_os("ROSIER_JPEGS").unwrap();
        let files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        let look = |(k, file): (usize, &std::path::PathBuf)| {
            let data = std::fs::read(file).unwrap();
            let (h, w, ht) = Handle::with_header(&data).ok()?;
            let (num, threads) = (1 + k as c_int % 8, 2 + k % 7);
            let bands = decode_bands(&data, (w, ht), num, threads)?;
            let all = decode_at(&h, &data, (w, ht), num).unwrap();
            assert!(bands.pixels == all.pixels, "{} at {num}/8 in {threads}", file.display());
            Some(())
        };
        let cut = files.par_iter().enumerate().filter_map(look).count();
        eprintln!("{cut} of {} in bands, all the same", files.len());
    }
}
