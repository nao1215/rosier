//! JPEG XL pictures, decoded with the jxl crate, with their size and whether
//! they are animated read from the header.
//!
//! What the jxl crate cannot decode is left to libmpv. It opens an animated
//! JPEG XL with FFmpeg's jpegxl_anim demuxer, and libjxl then fails on every
//! packet without end ("invalid signature"), so the still never comes. Read
//! whole by the jpegxl_pipe demuxer, it gives its first frame at once. Stills
//! keep FFmpeg's own choice, which was faster on some (a spline-heavy one took
//! 1.1 s piped, 0.47 s as it is).

use crate::pixels::Bgra;
use anyhow::Context as _;
use jxl::api::{
    AlphaMode, Event, JxlColorEncoding, JxlColorProfile, JxlColorType, JxlDecoder, JxlDecoderOptions, JxlOutputBuffer,
    JxlParallelRunner, JxlParallelRunnerFun, JxlPixelFormat, JxlPrimaries, JxlTransferFunction, ProfileLevel,
};

/// Whether the JPEG XL `data` (a bare codestream or in its container) says
/// it holds an animation. False for anything it cannot read.
pub fn is_animated(data: &[u8]) -> bool {
    codestream(data).and_then(|cs| animated(&cs)).unwrap_or(false)
}

/// The start of the codestream. That is the file itself, or in a container the
/// jxlc box, or the jxlp boxes' parts joined (an encoder may split the
/// codestream anywhere, even inside its header).
fn codestream(data: &[u8]) -> Option<std::borrow::Cow<'_, [u8]>> {
    if data.starts_with(&[0xff, 0x0a]) {
        return Some(data.into());
    }
    if !data.starts_with(&[0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a]) {
        return None;
    }
    let mut parts: Vec<u8> = Vec::new();
    let mut at = 0usize;
    while at + 8 <= data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().ok()?) as usize;
        let kind = &data[at + 4..at + 8];
        let (head, size) = match size {
            1 => (16, usize::try_from(u64::from_be_bytes(data.get(at + 8..at + 16)?.try_into().ok()?)).ok()?),
            0 => (8, data.len() - at),
            s => (8, s),
        };
        if size < head {
            break;
        }
        // The box as far as `data` holds it: a header needs only its start.
        let body = data.get(at + head..at.saturating_add(size).min(data.len()))?;
        match kind {
            b"jxlc" => return Some(body.into()),
            // A part of the codestream, after its 4-byte index.
            b"jxlp" => parts.extend_from_slice(body.get(4..)?),
            _ => {}
        }
        at = at.checked_add(size)?;
    }
    (!parts.is_empty()).then_some(parts.into())
}

/// The have_animation bit of the codestream's ImageMetadata.
fn animated(cs: &[u8]) -> Option<bool> {
    if !cs.starts_with(&[0xff, 0x0a]) {
        return None;
    }
    let mut r = Bits { data: &cs[2..], at: 0 };
    size_header(&mut r)?;
    if r.bit()? {
        return Some(false); // all_default
    }
    if !r.bit()? {
        return Some(false); // no extra_fields: no animation
    }
    r.bits(3)?; // orientation
    if r.bit()? {
        size_header(&mut r)?; // intrinsic size
    }
    if r.bit()? {
        preview_header(&mut r)?;
    }
    r.bit()
}

/// Whether `data` starts as a JPEG XL picture does.
pub fn is_jxl(data: &[u8]) -> bool {
    data.starts_with(&[0xff, 0x0a]) || data.starts_with(b"\0\0\0\x0cJXL \r\n\x87\n")
}

/// Decodes the JPEG XL picture `data`, upright and in sRGB. That is its only
/// frame, or an animation's first.
///
/// HDR is tone-mapped. `threads` is how many cores it may use. A picture of
/// more than `most` bytes decoded is refused.
pub fn decode(data: &[u8], threads: usize, most: u64) -> anyhow::Result<Bgra> {
    let mut options = JxlDecoderOptions::default();
    options.max_profile_level = ProfileLevel::Main10;
    options.alpha_mode = AlphaMode::Unpremultiplied;
    options.sample_limit = Some(usize::try_from(most).unwrap_or(usize::MAX));
    let mut decoder = JxlDecoder::new(options);
    let mut runner = Runner(threads.max(1));
    let mut input = data;
    // To the size and the colors.
    loop {
        match decoder.process(&mut input, None, Some(&mut runner))? {
            Event::BasicInfo => break,
            Event::NeedMoreInput { .. } | Event::Complete => anyhow::bail!("cut short"),
            _ => {}
        }
    }
    let info = decoder.basic_info().context("no header")?;
    let (w, h) = info.size;
    let extra = info.extra_channels.len();
    let profile = decoder.embedded_color_profile().context("no colors")?;
    if profile.is_cmyk() {
        anyhow::bail!("CMYK is not supported");
    }
    // HDR and linear light need more than 8 bits until they are sRGB.
    let deep = matches!(
        profile.transfer_function(),
        Some(JxlTransferFunction::PQ | JxlTransferFunction::HLG | JxlTransferFunction::Linear)
    );
    let mut format = if deep { JxlPixelFormat::rgba_f32(extra) } else { JxlPixelFormat::rgba8(extra) };
    if !deep {
        format.color_type = JxlColorType::Bgra;
    }
    let row = w * if deep { 16 } else { 4 };
    if row as u64 * h as u64 > most {
        anyhow::bail!("{w}x{h} is too large to decode");
    }
    decoder.set_pixel_format(format)?;
    let mut frame = |pixels: &mut [u8]| -> anyhow::Result<()> {
        let mut out = [JxlOutputBuffer::new(pixels, h, row)];
        loop {
            match decoder.process(&mut input, Some(&mut out), Some(&mut runner))? {
                Event::FrameComplete { .. } => return Ok(()),
                Event::NeedMoreInput { .. } | Event::Complete => anyhow::bail!("cut short"),
                _ => {}
            }
        }
    };
    let (width, height) = (u32::try_from(w)?, u32::try_from(h)?);
    if deep {
        let mut light = vec![0f32; w * h * 4];
        frame(bytemuck::cast_slice_mut(&mut light))?;
        if let Some(JxlColorProfile::Simple(encoding)) = decoder.output_color_profile() {
            to_linear_srgb(&mut light, encoding);
        }
        let light = image::Rgba32FImage::from_raw(width, height, light).context("wrong size")?;
        return Ok(Bgra::from_rgba(width, height, crate::linear::to_srgb8(light, false).into_raw()));
    }
    let mut pixels = vec![0; row * h];
    frame(&mut pixels)?;
    let mut picture = Bgra { width, height, pixels };
    // Pictures in other colors than sRGB, such as Display P3, are converted
    // by the profile. A gray one's values are sRGB's.
    if let Some(icc) = decoder.output_color_profile().and_then(|p| p.try_as_icc()) {
        crate::icc::to_srgb(&mut picture, &icc);
    }
    Ok(picture)
}

/// Runs a decode's pieces on rayon's threads, this many at once.
struct Runner(usize);

impl JxlParallelRunner for Runner {
    fn run(&mut self, num: usize, piece: &JxlParallelRunnerFun<'_>) -> jxl::error::Result<()> {
        use rayon::prelude::*;
        (0..num).into_par_iter().with_max_len(1).try_for_each(piece)
    }

    fn num_threads(&self) -> usize {
        self.0
    }
}

/// Makes the RGBA values `light`, encoded as `encoding` says, linear light in
/// sRGB's primaries. 1.0 is the white of an SDR screen (100 nits, as mpv counts
/// it).
fn to_linear_srgb(light: &mut [f32], encoding: &JxlColorEncoding) {
    use rayon::prelude::*;
    let (transfer, wide) = match encoding {
        JxlColorEncoding::RgbColorSpace { transfer_function, primaries, .. } => (transfer_function, primaries),
        JxlColorEncoding::GrayscaleColorSpace { transfer_function, .. } => (transfer_function, &JxlPrimaries::SRGB),
        JxlColorEncoding::XYB { .. } => return,
    };
    // To BT.709's primaries, from BT.2020's and from Display P3's.
    let matrix = match wide {
        JxlPrimaries::BT2100 => {
            Some([[1.6605, -0.5876, -0.0728], [-0.1246, 1.1329, -0.0083], [-0.0182, -0.1006, 1.1187]])
        }
        JxlPrimaries::P3 => Some([[1.2249, -0.2247, 0.0], [-0.0420, 1.0419, 0.0], [-0.0197, -0.0786, 1.0979]]),
        _ => None,
    };
    light.par_chunks_mut(4 * 4096).for_each(|part| {
        for p in part.as_chunks_mut::<4>().0 {
            let mut c = [p[0], p[1], p[2]];
            match transfer {
                JxlTransferFunction::PQ => c = c.map(pq),
                JxlTransferFunction::HLG => c = hlg(c),
                _ => {}
            }
            if let Some(m) = &matrix {
                c = m.map(|row| (row[0] * c[0] + row[1] * c[1] + row[2] * c[2]).max(0.0));
            }
            p[..3].copy_from_slice(&c);
        }
    });
}

/// PQ's value `v` (SMPTE ST 2084) as light, 1.0 at 100 nits.
fn pq(v: f32) -> f32 {
    let p = v.clamp(0.0, 1.0).powf(32.0 / 2523.0);
    100.0 * ((p - 0.835_937_5).max(0.0) / (18.851_563 - 18.6875 * p)).powf(8192.0 / 1305.0)
}

/// HLG's values (ITU-R BT.2100) as the light of a 1,000-nit screen, 1.0 at
/// 100 nits.
fn hlg(c: [f32; 3]) -> [f32; 3] {
    let scene = c.map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.5 { v * v / 3.0 } else { (((v - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0 }
    });
    let y = 0.2627 * scene[0] + 0.6780 * scene[1] + 0.0593 * scene[2];
    scene.map(|v| 10.0 * v * y.max(1e-6).powf(0.2))
}

/// The size of the JPEG XL picture `data` as it is shown, turned upright.
/// None for anything else.
pub fn upright_size(data: &[u8]) -> Option<(u32, u32)> {
    let cs = codestream(data)?;
    let mut r = Bits { data: cs.strip_prefix(&[0xff, 0x0a])?, at: 0 };
    let (w, h) = size_header(&mut r)?;
    // Not all_default, with extra_fields: the orientation, as Exif counts
    // it less one.
    let turned = !r.bit()? && r.bit()? && r.bits(3)? >= 4;
    Some(if turned { (h, w) } else { (w, h) })
}

/// The width and height a SizeHeader gives.
fn size_header(r: &mut Bits) -> Option<(u32, u32)> {
    let small = r.bit()?;
    let side = |r: &mut Bits| {
        if small {
            return Some((r.bits(5)? + 1) * 8);
        }
        let n = [9, 13, 18, 30][r.bits(2)? as usize];
        Some(r.bits(n)? + 1)
    };
    let h = side(r)?;
    let (num, den) = match r.bits(3)? {
        0 => return Some((side(r)?, h)),
        ratio => [(1, 1), (12, 10), (4, 3), (3, 2), (16, 9), (5, 4), (2, 1)][ratio as usize - 1],
    };
    Some((u32::try_from(u64::from(h) * num / den).ok()?, h))
}

fn preview_header(r: &mut Bits) -> Option<()> {
    let div8 = r.bit()?;
    let side = |r: &mut Bits| {
        let n = if div8 { [0, 0, 5, 9] } else { [6, 8, 10, 12] }[r.bits(2)? as usize];
        r.bits(n)
    };
    side(r)?;
    if r.bits(3)? == 0 {
        side(r)?;
    }
    Some(())
}

/// Bits read lowest first, as JPEG XL packs them.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<bool> {
        let b = self.data.get(self.at / 8)? >> (self.at % 8) & 1;
        self.at += 1;
        Some(b == 1)
    }

    fn bits(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |v, k| Some(v | u32::from(self.bit()?) << k))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bits written lowest first, as `Bits` reads them.
    #[derive(Default)]
    struct Out {
        bytes: Vec<u8>,
        at: usize,
    }

    impl Out {
        fn put(&mut self, v: u32, n: u32) -> &mut Self {
            for k in 0..n {
                if self.at.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                *self.bytes.last_mut().unwrap() |= ((v >> k & 1) as u8) << (self.at % 8);
                self.at += 1;
            }
            self
        }
    }

    /// A codestream header with a large 1000x600 size, then the metadata bits.
    fn header(meta: impl FnOnce(&mut Out)) -> Vec<u8> {
        let mut o = Out::default();
        o.put(0, 1).put(1, 2).put(599, 13).put(0, 3).put(1, 2).put(999, 13);
        meta(&mut o);
        o.put(0, 32);
        [vec![0xff, 0x0a], o.bytes].concat()
    }

    #[test]
    fn the_animation_bit_is_found_behind_whatever_comes_before_it() {
        // all_default: a still.
        assert!(!is_animated(&header(|o| {
            o.put(1, 1);
        })));
        // Extra fields, orientation, no intrinsic size, no preview, animated.
        assert!(is_animated(&header(|o| {
            o.put(0, 1).put(1, 1).put(5, 3).put(0, 1).put(0, 1).put(1, 1);
        })));
        assert!(!is_animated(&header(|o| {
            o.put(0, 1).put(1, 1).put(0, 3).put(0, 1).put(0, 1).put(0, 1);
        })));
        // With a small intrinsic size and a preview before the bit.
        assert!(is_animated(&header(|o| {
            o.put(0, 1).put(1, 1).put(0, 3);
            o.put(1, 1).put(1, 1).put(7, 5).put(1, 3); // small size, ratio 1
            o.put(1, 1).put(1, 1).put(3, 2).put(40, 9).put(0, 3).put(0, 2); // preview
            o.put(1, 1);
        })));
        // No extra fields: never animated.
        assert!(!is_animated(&header(|o| {
            o.put(0, 1).put(0, 1).put(1, 1);
        })));
    }

    #[test]
    fn the_size_is_read_as_it_is_shown() {
        let plain = |o: &mut Out| _ = o.put(1, 1);
        assert_eq!(upright_size(&header(plain)), Some((1000, 600)));
        let turned = |k: u32| header(move |o| _ = o.put(0, 1).put(1, 1).put(k, 3));
        assert_eq!(upright_size(&turned(2)), Some((1000, 600)), "upside down");
        assert_eq!(upright_size(&turned(5)), Some((600, 1000)), "on its side");
        // A small size, its width given by a ratio.
        let mut o = Out::default();
        o.put(1, 1).put(8, 5).put(5, 3).put(1, 1);
        assert_eq!(upright_size(&[vec![0xff, 0x0a], o.bytes].concat()), Some((128, 72)), "16:9");
        assert_eq!(upright_size(b"GIF89a"), None);
    }

    #[test]
    fn the_codestream_is_found_in_its_container() {
        let cs = header(|o| {
            o.put(0, 1).put(1, 1).put(0, 3).put(0, 1).put(0, 1).put(1, 1);
        });
        let boxed =
            |kind: &[u8; 4], body: &[u8]| [((8 + body.len()) as u32).to_be_bytes().as_slice(), kind, body].concat();
        let sig = [0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a];
        let ftyp = boxed(b"ftyp", b"jxl \0\0\0\0jxl ");
        let jxlc = [sig.as_slice(), &ftyp, &boxed(b"jxlc", &cs)].concat();
        assert!(is_animated(&jxlc));
        let jxlp =
            [sig.as_slice(), &ftyp, &boxed(b"jxll", &[5]), &boxed(b"jxlp", &[[0, 0, 0, 0].as_slice(), &cs].concat())]
                .concat();
        assert!(is_animated(&jxlp));
        // The codestream in parts, split right after its signature, with a
        // box between them: the parts read as one.
        let part = |k: u32, b: &[u8]| boxed(b"jxlp", &[k.to_be_bytes().as_slice(), b].concat());
        let split = [sig.as_slice(), &ftyp, &part(0, &cs[..2]), &boxed(b"Exif", &[0; 9]), &part(0x8000_0001, &cs[2..])]
            .concat();
        assert!(is_animated(&split));
    }

    #[test]
    fn what_is_not_jpeg_xl_or_is_cut_short_is_not_animated() {
        assert!(!is_animated(b""));
        assert!(!is_animated(b"\x89PNG\r\n\x1a\n"));
        assert!(!is_animated(&[0xff, 0x0a]));
        assert!(!is_animated(&[0xff, 0x0a, 0x00]));
        let sig = [0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a];
        assert!(!is_animated(&sig));
        // A box that claims to be shorter than its own header.
        assert!(!is_animated(&[sig.as_slice(), &[0, 0, 0, 4, b'j', b'x', b'l', b'c']].concat()));
    }

    /// Checks every .jxl under ROSIER_JXL_PROBE_ROOT (scripts/corpus fetches
    /// some) against what ffprobe reads it as. jpegxl_anim is FFmpeg's demuxer
    /// for the animated ones.
    #[test]
    #[ignore = "requires ffprobe and ROSIER_JXL_PROBE_ROOT"]
    fn agrees_with_ffprobe() {
        fn files(path: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            if path.is_dir() {
                for e in std::fs::read_dir(path).unwrap().flatten() {
                    files(&e.path(), out);
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("jxl")) {
                out.push(path.to_path_buf());
            }
        }
        let root = std::env::var_os("ROSIER_JXL_PROBE_ROOT").expect("ROSIER_JXL_PROBE_ROOT");
        let mut all = Vec::new();
        files(std::path::Path::new(&root), &mut all);
        assert!(!all.is_empty());
        let mut wrong = Vec::new();
        for f in &all {
            let out = std::process::Command::new("ffprobe")
                .args(["-v", "quiet", "-show_entries", "format=format_name", "-of", "csv=p=0"])
                .arg(f)
                .output()
                .unwrap();
            let theirs = String::from_utf8_lossy(&out.stdout).trim() == "jpegxl_anim";
            if theirs != is_animated(&std::fs::read(f).unwrap()) {
                wrong.push(f.display().to_string());
            }
        }
        assert!(wrong.is_empty(), "{} of {}: {wrong:#?}", wrong.len(), all.len());
    }
}
