//! Minimal binding to the system libjpeg-turbo (TurboJPEG 2.x API).
//!
//! It is here for scaled decoding. libjpeg-turbo can skip most of the IDCT work
//! and emit 1/2, 1/4 or 1/8 sized output directly, which is far cheaper than
//! decoding a 12 MP photo at full size and shrinking it afterwards. It also
//! encodes the cached thumbnails, several times faster than the image crate.

use std::ffi::{CStr, c_char, c_int, c_uchar, c_ulong, c_void};

use anyhow::{Result, bail};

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

/// The most bytes a decoded JPEG may take (`thumb::MAX_DECODED_BYTES`).
const MAX_BYTES: u64 = 1 << 30;

/// The largest JPEG decoded whole where 5/8 of it would do, for the memory it
/// takes until it is made smaller (100 MB).
const WHOLE_PIXELS: u64 = 25_000_000;

/// Decodes `data` at the smallest libjpeg-turbo scale (n/8) whose longer side
/// is still at least `min_long_side`, so the caller only does a small final
/// resize. Pass `u32::MAX` to decode at full size.
pub fn decode_scaled(data: &[u8], min_long_side: u32) -> Result<Bgra> {
    let (h, w, ht) = Handle::with_header(data)?;
    let long = w.max(ht) as u32;
    // libjpeg-turbo supports n/8 for n in 1..=8 when shrinking.
    let mut num = (1..=8).find(|n| (long * n).div_ceil(8) >= min_long_side).unwrap_or(8) as c_int;
    // It has no SIMD for 5/8 to 7/8, which took longer than all of the picture
    // (24 MP: 102 ms at 6/8, 71 ms whole).
    if num > 4 && w as u64 * ht as u64 <= WHOLE_PIXELS {
        num = 8;
    }
    decode_at(&h, data, (w, ht), num)
}

/// Decodes `data`, a JPEG of the size `(w, ht)`, at `num` eighths of it.
fn decode_at(h: &Handle, data: &[u8], (w, ht): (c_int, c_int), num: c_int) -> Result<Bgra> {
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
    // A non-fatal warning (e.g. a truncated file) still yields usable pixels.
    // SAFETY: the handle is live.
    if rc != 0 && unsafe { tjGetErrorCode(h.0) } != TJERR_WARNING {
        bail!("jpeg decode: {}", h.error());
    }
    Ok(Bgra { width: sw as u32, height: sh as u32, pixels })
}

/// Encodes BGRA pixels as a JPEG of `quality` (1 to 100), 4:2:0.
pub fn encode(b: &Bgra, quality: u8) -> Result<Vec<u8>> {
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
            TJSAMP_420,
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
}
