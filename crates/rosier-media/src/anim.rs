//! Animated GIF, WebP and PNG. Every frame is fitted to the viewer and comes
//! with how long it shows. gpui plays a picture with several frames by itself.

use std::io::Cursor;
use std::time::Duration;

use anyhow::Result;
use image::AnimationDecoder as _;

use crate::pixels::Bgra;
use crate::resize::fit;

/// Memory for one animation's decoded frames. Past it, the frames are
/// decoded smaller instead of being dropped.
#[cfg(not(any(test, feature = "testing")))]
const BUDGET_BYTES: usize = 192 << 20;
/// A sixteenth of the real budget in the tests, with pictures to match. An
/// unoptimized build took over a minute to fill the real one.
#[cfg(any(test, feature = "testing"))]
const BUDGET_BYTES: usize = 12 << 20;
/// Frames beyond this are not played.
const MAX_FRAMES: usize = 1000;
/// Smallest long side an animation is shrunk to while fitting the budget.
const MIN_LONG: u32 = 128;

/// The frames of an animated GIF, WebP or PNG, and its full size.
pub struct Animation {
    pub frames: Vec<(Bgra, Duration)>,
    pub full: (u32, u32),
}

/// Decodes every frame of `data` if it is an animated GIF, WebP or PNG, fitted
/// so the longer side is at most `max_long`. None for other formats and for
/// a file with a single frame.
pub fn decode(data: &[u8], max_long: u32) -> Result<Option<Animation>> {
    decode_within(data, max_long, BUDGET_BYTES)
}

/// The first frame of `data`, fitted like `decode`, and the full size, if it is
/// an animated GIF, WebP or PNG.
///
/// The viewer shows it while the rest is decoded. One frame past it is read, to
/// tell an animation from a still.
pub fn first(data: &[u8], max_long: u32) -> Result<Option<(Bgra, (u32, u32))>> {
    let Some((mut frames, _, turned)) = frames_of(data)? else { return Ok(None) };
    let Some(frame) = frames.next() else { return Ok(None) };
    let buf = frame?.into_buffer();
    if frames.next().is_none() {
        return Ok(None);
    }
    let (w, h) = buf.dimensions();
    let b = crate::orient::apply(Bgra::from_rgba(w, h, buf.into_raw()), turned);
    let full = (b.width, b.height);
    Ok(Some((fit(b, max_long.min(full.0.max(full.1)))?, full)))
}

/// The EXIF orientation the picture is stored with, or 1.
fn orientation(d: &mut impl image::ImageDecoder) -> u8 {
    d.orientation().map_or(1, image::metadata::Orientation::to_exif)
}

/// The frames of an animated GIF, WebP or PNG, the delay in ms under which a
/// frame plays at 100 ms, and the EXIF orientation they are stored with. None for other formats and for a still WebP or PNG.
fn frames_of(data: &[u8]) -> Result<Option<(image::Frames<'_>, f64, u8)>> {
    use image::ImageDecoder as _;
    // The screen and one frame, which a GIF can say is larger than that.
    let mut limits = image::Limits::no_limits();
    limits.max_alloc = Some(2 * BUDGET_BYTES as u64);
    let cursor = Cursor::new(data);
    // A decoder keeps a canvas of the full size whatever the frames are
    // fitted to: past the budget the file shows as a still, whose decode
    // checks the size. A screen made up huge took gigabytes otherwise.
    let over = |(w, h): (u32, u32)| w as usize * h as usize * 4 > BUDGET_BYTES;
    Ok(Some(match image::guess_format(data) {
        Ok(image::ImageFormat::Gif) => {
            let mut d = image::codecs::gif::GifDecoder::new(cursor)?;
            if over(d.dimensions()) {
                return Ok(None);
            }
            d.set_limits(limits)?;
            (d.into_frames(), GIF_FLOOR_MS, 1)
        }
        Ok(image::ImageFormat::WebP) => {
            let mut d = image::codecs::webp::WebPDecoder::new(cursor)?;
            if !d.has_animation() || over(d.dimensions()) {
                return Ok(None);
            }
            let turned = orientation(&mut d);
            (d.into_frames(), FINE_FLOOR_MS, turned)
        }
        Ok(image::ImageFormat::Png) => {
            let mut d = image::codecs::png::PngDecoder::new(cursor)?;
            if over(d.dimensions()) || !d.is_apng()? {
                return Ok(None);
            }
            let turned = orientation(&mut d);
            (d.apng()?.into_frames(), FINE_FLOOR_MS, turned)
        }
        _ => return Ok(None),
    }))
}

fn decode_within(data: &[u8], max_long: u32, budget: usize) -> Result<Option<Animation>> {
    let Some((frames, floor_ms, turned)) = frames_of(data)? else { return Ok(None) };
    let mut out: Vec<(Bgra, Duration)> = Vec::new();
    let (mut long, mut bytes, mut full) = (max_long, 0, (0, 0));
    for frame in frames.take(MAX_FRAMES) {
        // Cut short (a download stopped): the frames read so far play, if
        // they are an animation; one frame alone is left to the still decode.
        let frame = match frame {
            Ok(f) => f,
            Err(_) if out.len() >= 2 => break,
            Err(e) => return Err(e.into()),
        };
        let delay = shown_for(frame.delay(), floor_ms);
        let buf = frame.into_buffer();
        let (w, h) = buf.dimensions();
        let b = crate::orient::apply(Bgra::from_rgba(w, h, buf.into_raw()), turned);
        full = (b.width, b.height);
        long = long.min(full.0.max(full.1));
        let b = fit(b, long)?;
        bytes += b.pixels.len();
        out.push((b, delay));
        // Over budget: halve every frame so far and decode the rest at
        // that size.
        while bytes > budget && long > MIN_LONG {
            long = (long / 2).max(MIN_LONG);
            out = out.into_iter().map(|(b, d)| Ok((fit(b, long)?, d))).collect::<Result<_>>()?;
            bytes = out.iter().map(|(b, _)| b.pixels.len()).sum();
        }
        if bytes > budget {
            out.pop();
            break;
        }
    }
    Ok((out.len() > 1).then_some(Animation { frames: out, full }))
}

/// Delays under this many ms (often 0 in old GIFs) play at 100 ms, as in
/// browsers.
const GIF_FLOOR_MS: f64 = 20.0;
/// `GIF_FLOOR_MS` for an animated PNG or WebP, which can hold shorter delays (16 ms for
/// 60 frames a second), so only 10 ms and under count as unset.
const FINE_FLOOR_MS: f64 = 10.5;

/// How long a frame shows: `delay`, or 100 ms when it is under `floor_ms`.
fn shown_for(delay: image::Delay, floor_ms: f64) -> Duration {
    let (num, den) = delay.numer_denom_ms();
    let ms = f64::from(num) / f64::from(den.max(1));
    if ms < floor_ms { Duration::from_millis(100) } else { Duration::from_secs_f64(ms / 1000.0) }
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use super::*;

    /// A GIF of `n` frames of `w`x`h`, each `delay_cs` hundredths of a second.
    pub fn gif(n: u8, w: u16, h: u16, delay_cs: u16) -> Vec<u8> {
        use image::codecs::gif::{GifEncoder, Repeat};
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new(&mut out);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for k in 0..n {
                let buf = image::RgbaImage::from_pixel(
                    u32::from(w),
                    u32::from(h),
                    image::Rgba([k.wrapping_mul(40), 0, 255 - k.wrapping_mul(40), 255]),
                );
                let delay = image::Delay::from_numer_denom_ms(u32::from(delay_cs) * 10, 1);
                enc.encode_frame(image::Frame::from_parts(buf, 0, 0, delay)).unwrap();
            }
        }
        out
    }

    /// An animated PNG of `n` frames of `w`x`h`, each `delay_ms` long.
    fn apng(n: u8, w: u32, h: u32, delay_ms: u16) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_animated(u32::from(n), 0).unwrap();
            enc.set_frame_delay(delay_ms, 1000).unwrap();
            let mut wr = enc.write_header().unwrap();
            for k in 0..n {
                let px = [k.wrapping_mul(40), 0, 255 - k.wrapping_mul(40), 255];
                wr.write_image_data(&px.repeat((w * h) as usize)).unwrap();
            }
            wr.finish().unwrap();
        }
        out
    }

    #[test]
    fn an_animated_png_plays_and_a_still_png_does_not() {
        let a = decode(&apng(3, 40, 20, 50), 1000).unwrap().unwrap();
        assert_eq!((a.full, a.frames.len()), ((40, 20), 3));
        assert!(a.frames.iter().all(|(_, d)| *d == Duration::from_millis(50)));
        assert_eq!(&a.frames[0].0.pixels[..4], &[255, 0, 0, 255], "red first");
        assert!(first(&apng(2, 40, 20, 50), 1000).unwrap().is_some());
        assert!(first(&apng(1, 40, 20, 50), 1000).unwrap().is_none(), "one frame is a still");
        // A canvas past the budget (here 20000 x 12000, 960 MB a frame)
        // is not decoded as an animation: the decoder would hold two.
        let mut huge = apng(2, 8, 8, 50);
        // The size in IHDR and in the first frame's fcTL (after a sequence
        // number), each chunk's CRC taken again over its name and data.
        let set_size = |png: &mut Vec<u8>, name: &[u8], at: usize| {
            let start = png.windows(4).position(|w| w == name).unwrap();
            let len = u32::from_be_bytes(png[start - 4..start].try_into().unwrap()) as usize;
            png[start + 4 + at..start + 8 + at].copy_from_slice(&20_000u32.to_be_bytes());
            png[start + 8 + at..start + 12 + at].copy_from_slice(&12_000u32.to_be_bytes());
            let crc = !png[start..start + 4 + len].iter().fold(!0u32, |c, &b| {
                (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 })
            });
            png[start + 4 + len..start + 8 + len].copy_from_slice(&crc.to_be_bytes());
        };
        set_size(&mut huge, b"IHDR", 0);
        set_size(&mut huge, b"fcTL", 4);
        assert!(decode(&huge, 1000).unwrap().is_none());
        assert!(first(&huge, 1000).unwrap().is_none());
        // 60 frames a second, which a GIF cannot hold, plays as written.
        let a = decode(&apng(2, 8, 8, 16), 1000).unwrap().unwrap();
        assert_eq!(a.frames[0].1, Duration::from_millis(16));
    }

    #[test]
    fn the_first_frame_comes_alone_and_stills_are_not_animations() {
        let (b, full) = first(&gif(3, 40, 20, 5), 1000).unwrap().unwrap();
        assert_eq!(full, (40, 20));
        assert_eq!((b.width, b.height), (40, 20));
        assert_eq!(&b.pixels[..4], &[255, 0, 0, 255], "the first frame");
        let (small, _) = first(&gif(2, 400, 200, 5), 100).unwrap().unwrap();
        assert_eq!((small.width, small.height), (100, 50));
        assert!(first(&gif(1, 40, 20, 5), 1000).unwrap().is_none(), "one frame is a still");
        assert!(first(b"not a picture", 1000).unwrap().is_none());
    }

    #[test]
    fn decodes_every_frame_with_its_delay() {
        let a = decode(&gif(3, 40, 20, 5), 1000).unwrap().unwrap();
        assert_eq!(a.full, (40, 20));
        assert_eq!(a.frames.len(), 3);
        assert!(a.frames.iter().all(|(_, d)| *d == Duration::from_millis(50)));
        // Red in the first frame (BGRA: blue byte first), blue in the last.
        assert_eq!(&a.frames[0].0.pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(a.frames[2].0.pixels[2], 80);
    }

    #[test]
    fn fits_frames_and_plays_zero_delays_at_100_ms() {
        let a = decode(&gif(2, 400, 200, 0), 100).unwrap().unwrap();
        assert_eq!((a.frames[0].0.width, a.frames[0].0.height), (100, 50));
        assert_eq!(a.full, (400, 200), "the full size is the file's");
        assert_eq!(a.frames[1].1, Duration::from_millis(100));
    }

    #[test]
    fn stills_and_other_formats_are_not_animations() {
        assert!(decode(&gif(1, 8, 8, 5), 100).unwrap().is_none());
        let mut png = Vec::new();
        image::RgbaImage::new(4, 4).write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        assert!(decode(&png, 100).unwrap().is_none());
        assert!(decode(b"GIF89a broken", 100).is_err());
    }

    #[test]
    fn a_big_animation_is_shrunk_to_fit_the_budget() {
        // 20 frames of 400x400 are 12.8 MB; the budget here is 4 MB.
        let a = decode_within(&gif(20, 400, 400, 5), 4000, 4 << 20).unwrap().unwrap();
        let bytes: usize = a.frames.iter().map(|(b, _)| b.pixels.len()).sum();
        assert_eq!(a.frames.len(), 20);
        assert!(bytes <= 4 << 20, "{bytes}");
        assert_eq!(a.frames[0].0.width, 200, "halved once, no further");
        assert!(a.frames.iter().all(|(b, _)| b.width == 200), "every frame the same size");
        // Even the smallest size cannot hold them all: the rest is cut.
        let a = decode_within(&gif(20, 400, 400, 5), 4000, 300_000).unwrap().unwrap();
        let bytes: usize = a.frames.iter().map(|(b, _)| b.pixels.len()).sum();
        assert!(a.frames.len() < 20 && a.frames[0].0.width == MIN_LONG && bytes <= 300_000);
    }

    /// A GIF whose screen is made up huge, its frames 1 x 1.
    ///
    /// Past the budget it is no animation, and the still decode then refuses
    /// its size. It got a canvas of the whole screen for each frame before
    /// (65,535 pixels square took 17 GB).
    #[test]
    fn a_gif_of_made_up_screen_size_is_not_decoded_as_an_animation() {
        let mut data = gif(2, 1, 1, 10);
        // The logical screen: 8,000 x 8,000, 256 MB as RGBA.
        data[6..8].copy_from_slice(&8000u16.to_le_bytes());
        data[8..10].copy_from_slice(&8000u16.to_le_bytes());
        assert!(first(&data, 512).unwrap().is_none());
        assert!(decode(&data, 512).unwrap().is_none());
    }

    /// A frame that says it is larger than its small screen. One of 14,335 x
    /// 65,288 took 3.7 GB before its data was looked at. Found by fuzzing.
    #[test]
    fn a_gif_frame_of_made_up_size_is_refused_before_memory_is_taken() {
        let mut data = gif(2, 16, 16, 10);
        let frame = data.iter().position(|&b| b == 0x2c).unwrap();
        data[frame + 5..frame + 7].copy_from_slice(&14_335u16.to_le_bytes());
        data[frame + 7..frame + 9].copy_from_slice(&65_288u16.to_le_bytes());
        for error in [decode(&data, 512).err(), first(&data, 512).err()] {
            let error = error.expect("refused");
            let kind = error.downcast_ref::<image::ImageError>();
            assert!(matches!(kind, Some(image::ImageError::Limits(_))), "{error:?}");
        }
    }

    /// An animation cut short (a download stopped) plays the frames it has,
    /// instead of showing as a still of its first.
    #[test]
    fn an_animation_cut_short_plays_the_frames_it_has() {
        let data = gif(5, 16, 16, 10);
        let cut = &data[..data.len() * 3 / 4];
        let a = decode(cut, 64).unwrap().expect("an animation");
        assert!(a.frames.len() >= 2, "{} frames", a.frames.len());
    }

    /// Red for 50 ms, blue for 10 ms and green for 200 ms, 8 x 4 pixels. Made
    /// with Pillow, as the image crate reads animated WebP but does not write
    /// it.
    #[rustfmt::skip]
    const WEBP: &[u8] = &[
        0x52, 0x49, 0x46, 0x46, 0xb4, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x58, 0x0a, 0x00,
        0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x03, 0x00, 0x00, 0x41, 0x4e, 0x49, 0x4d, 0x06, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x4e, 0x4d, 0x46, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x03, 0x00, 0x00, 0x32, 0x00, 0x00, 0x02, 0x56, 0x50, 0x38, 0x4c,
        0x0f, 0x00, 0x00, 0x00, 0x2f, 0x07, 0xc0, 0x00, 0x00, 0x07, 0x10, 0xfd, 0x8f, 0xfe, 0x07, 0x22, 0xa2, 0xff,
        0x01, 0x00, 0x41, 0x4e, 0x4d, 0x46, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00,
        0x00, 0x03, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00, 0x56, 0x50, 0x38, 0x4c, 0x0f, 0x00, 0x00, 0x00, 0x2f, 0x07,
        0xc0, 0x00, 0x00, 0x07, 0x10, 0xd1, 0xff, 0xfe, 0x07, 0x22, 0xa2, 0xff, 0x01, 0x00, 0x41, 0x4e, 0x4d, 0x46,
        0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x03, 0x00, 0x00, 0xc8, 0x00,
        0x00, 0x00, 0x56, 0x50, 0x38, 0x4c, 0x0f, 0x00, 0x00, 0x00, 0x2f, 0x07, 0xc0, 0x00, 0x00, 0x07, 0xd0, 0xff,
        0x88, 0xfe, 0x07, 0x22, 0xa2, 0xff, 0x01, 0x00,
    ];
    /// The red frame alone.
    #[rustfmt::skip]
    const STILL_WEBP: &[u8] = &[
        0x52, 0x49, 0x46, 0x46, 0x1c, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50, 0x38, 0x4c, 0x0f, 0x00,
        0x00, 0x00, 0x2f, 0x07, 0xc0, 0x00, 0x00, 0x07, 0x10, 0xfd, 0x8f, 0xfe, 0x07, 0x22, 0xa2, 0xff, 0x01, 0x00,
    ];

    #[test]
    fn an_animated_webp_plays_and_a_still_one_does_not() {
        let a = decode(WEBP, 1000).unwrap().expect("an animation");
        assert_eq!(a.full, (8, 4));
        let shown: Vec<_> = a.frames.iter().map(|(b, d)| (b.pixels[..4].to_vec(), d.as_millis())).collect();
        // Blue, green, red, alpha. 10 ms counts as unset and plays at 100.
        assert_eq!(shown, [(vec![0, 0, 255, 255], 50), (vec![255, 0, 0, 255], 100), (vec![0, 255, 0, 255], 200)]);
        // At 60 frames a second each is 16 or 17 ms.
        let at = |n: usize| WEBP.windows(4).enumerate().filter(|(_, w)| *w == b"ANMF").nth(n).unwrap().0 + 20;
        let mut fast = WEBP.to_vec();
        for (n, ms) in [16, 17, 17].into_iter().enumerate() {
            fast[at(n)] = ms;
        }
        let shown: Vec<_> = decode(&fast, 1000).unwrap().unwrap().frames.iter().map(|(_, d)| d.as_millis()).collect();
        assert_eq!(shown, [16, 17, 17]);
        assert!(first(WEBP, 1000).unwrap().is_some());
        assert!(decode(STILL_WEBP, 1000).unwrap().is_none());
        assert!(first(STILL_WEBP, 1000).unwrap().is_none());
    }

    /// The budget is in bytes, four to a pixel, and what just fits it stays.
    #[test]
    fn an_animation_that_just_fits_the_budget_keeps_its_size() {
        let sizes = |a: Animation| a.frames.iter().map(|(b, _)| b.width).collect::<Vec<_>>();
        let two = 2 * 200 * 200 * 4;
        assert_eq!(sizes(decode_within(&gif(2, 200, 200, 5), 4000, two).unwrap().unwrap()), [200, 200]);
        assert_eq!(sizes(decode_within(&gif(2, 200, 200, 5), 4000, two - 1).unwrap().unwrap()), [128, 128]);
        // Too small to shrink: every frame that fits plays.
        assert_eq!(sizes(decode_within(&gif(4, 16, 16, 5), 4000, 3 * 1024).unwrap().unwrap()), [16; 3]);
        // A screen of 2,000 x 2,000 is 4 million pixels and 16 MB, over the
        // 12 MB of the tests.
        let mut data = gif(2, 1, 1, 10);
        data[6..8].copy_from_slice(&2000u16.to_le_bytes());
        data[8..10].copy_from_slice(&2000u16.to_le_bytes());
        assert!(decode(&data, 512).unwrap().is_none());
    }

    #[test]
    fn a_delay_is_a_fraction_and_only_those_under_the_floor_count_as_unset() {
        let ms = |num, den| shown_for(image::Delay::from_numer_denom_ms(num, den), GIF_FLOOR_MS).as_secs_f64() * 1000.0;
        assert_eq!(ms(75, 2), 37.5);
        assert_eq!(ms(20, 1), 20.0);
        assert_eq!(ms(39, 2), 100.0);
        assert_eq!(ms(0, 1), 100.0);
    }

    /// An animated PNG that says how to turn it plays upright, as its thumbnail
    /// shows it.
    #[test]
    fn an_animated_png_plays_upright() {
        let mut data = apng(2, 40, 20, 50);
        let exif = b"MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";
        let mut chunk = (exif.len() as u32).to_be_bytes().to_vec();
        chunk.extend_from_slice(b"eXIf");
        chunk.extend_from_slice(exif);
        let mut crc = flate2::Crc::new();
        crc.update(&chunk[4..]);
        chunk.extend_from_slice(&crc.sum().to_be_bytes());
        // Right after the header.
        data.splice(33..33, chunk);
        let a = decode(&data, 1000).unwrap().unwrap();
        assert_eq!((a.full, a.frames.len()), ((20, 40), 2));
        assert!(a.frames.iter().all(|(b, _)| (b.width, b.height) == (20, 40)));
        let (b, full) = first(&data, 1000).unwrap().unwrap();
        assert_eq!((b.width, b.height, full), (20, 40, (20, 40)));
    }
}
