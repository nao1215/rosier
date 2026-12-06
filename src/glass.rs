//! The frosted strip behind the floating controls.
//!
//! gpui cannot blur what is behind an element, so rosier makes the blur
//! itself: the bottom part of each frame is shrunk and box-blurred into a
//! tiny image, which the UI stretches back under the glass pill. Shrinking
//! first makes the blur nearly free (a 1080p frame becomes ~240x30 pixels).

use crate::turbo::Bgra;

/// Fraction of the frame height, from the bottom, that the strip covers.
const STRIP: f32 = 0.24;
const SHRINK: u32 = 8;
const RADIUS: i32 = 2;

/// Returns a blurred copy of the bottom `STRIP` of `frame`, shrunk by 8.
pub fn strip(frame: &Bgra) -> Bgra {
    let (w, h) = (frame.width.max(1), frame.height.max(1));
    let y0 = ((h as f32) * (1.0 - STRIP)) as u32;
    let sh = h - y0;
    let (ow, oh) = (w.div_ceil(SHRINK).max(1), sh.div_ceil(SHRINK).max(1));
    // Box-average SHRINKxSHRINK blocks. The result is blurred twice more,
    // so every other pixel of every other row is plenty: a quarter of the
    // reads, which matters at 60 frames a second in 4K.
    let mut small = vec![0u32; (ow * oh * 4) as usize];
    let mut count = vec![0u32; (ow * oh) as usize];
    for y in (y0..h).step_by(2) {
        let oy = ((y - y0) / SHRINK) as usize;
        let row = &frame.pixels[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        let sums = &mut small[oy * ow as usize * 4..(oy + 1) * ow as usize * 4];
        let counts = &mut count[oy * ow as usize..(oy + 1) * ow as usize];
        for ((block, sum), n) in row.chunks(SHRINK as usize * 4).zip(sums.as_chunks_mut::<4>().0).zip(counts) {
            for p in block.as_chunks::<4>().0.iter().step_by(2) {
                sum[0] += p[0] as u32;
                sum[1] += p[1] as u32;
                sum[2] += p[2] as u32;
                *n += 1;
            }
        }
    }
    let mut px: Vec<u8> = vec![255; (ow * oh * 4) as usize];
    for o in 0..(ow * oh) as usize {
        let n = count[o].max(1);
        for c in 0..3 {
            px[o * 4 + c] = (small[o * 4 + c] / n) as u8;
        }
    }
    // Two separable box-blur passes on the small image.
    for _ in 0..2 {
        blur_axis(&mut px, ow, oh, true);
        blur_axis(&mut px, ow, oh, false);
    }
    Bgra { width: ow, height: oh, pixels: px }
}

/// Converts a whole blurred strip to the controls' backdrop, capped at
/// 512x128 and sampled at pixel centres. The UI supplies the rounded shape.
pub fn backdrop(src: &Bgra) -> Bgra {
    let (sw, sh) = (src.width.max(1) as f32, src.height.max(1) as f32);
    let ow = src.width.clamp(1, 512);
    let oh = src.height.clamp(1, 128);
    let mut px = Vec::with_capacity((ow * oh * 4) as usize);
    for oy in 0..oh {
        let fy = (oy as f32 + 0.5) / oh as f32;
        let sy = ((fy * sh) as i64).clamp(0, src.height as i64 - 1) as u32;
        for ox in 0..ow {
            let fx = (ox as f32 + 0.5) / ow as f32;
            let sx = ((fx * sw) as i64).clamp(0, src.width as i64 - 1) as u32;
            let i = ((sy * src.width + sx) * 4) as usize;
            px.extend_from_slice(&src.pixels[i..i + 4]);
        }
    }
    Bgra { width: ow, height: oh, pixels: px }
}

/// A heavily blurred, tiny version of a whole image, stretched behind the
/// app as an ambient backdrop so the glass panels pick up the mood of what
/// is selected.
pub fn ambient(b: &Bgra) -> Bgra {
    let small = crate::thumb::fit(b.clone(), 24).unwrap_or_else(|_| b.clone());
    let mut px = small.pixels;
    for _ in 0..3 {
        blur_axis(&mut px, small.width, small.height, true);
        blur_axis(&mut px, small.width, small.height, false);
    }
    Bgra { width: small.width, height: small.height, pixels: px }
}

fn blur_axis(px: &mut [u8], w: u32, h: u32, horizontal: bool) {
    let src = px.to_vec();
    let (w, h) = (w as i32, h as i32);
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0u32; 3];
            let mut n = 0;
            for d in -RADIUS..=RADIUS {
                let (sx, sy) = if horizontal { ((x + d).clamp(0, w - 1), y) } else { (x, (y + d).clamp(0, h - 1)) };
                let i = ((sy * w + sx) * 4) as usize;
                for c in 0..3 {
                    acc[c] += src[i + c] as u32;
                }
                n += 1;
            }
            let o = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                px[o + c] = (acc[c] / n) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_is_small_and_averages_colors() {
        let (w, h) = (640u32, 360u32);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        for p in pixels.as_chunks_mut::<4>().0 {
            p.copy_from_slice(&[10, 20, 30, 255]);
        }
        let s = strip(&Bgra { width: w, height: h, pixels });
        assert_eq!(s.width, 80);
        assert!(s.height >= 10 && s.height <= 12);
        assert_eq!(&s.pixels[..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn full_strip_preserves_pixels_and_samples_centres_across_both_caps() {
        for w in [1, 7, 511, 512, 513, 1025] {
            for h in [1, 5, 127, 128, 129, 259] {
                // Encode both coordinates, including their high bits, in all
                // four channels so a wrong sample or changed alpha is visible.
                let pixels = (0..h)
                    .flat_map(|y| (0..w).flat_map(move |x| [x as u8, y as u8, (x >> 8) as u8, (y >> 8) as u8]))
                    .collect();
                let src = Bgra { width: w, height: h, pixels };
                let out = backdrop(&src);
                let (ow, oh) = (w.min(512), h.min(128));
                assert_eq!((out.width, out.height), (ow, oh), "source {w}x{h}");
                assert_eq!(out.pixels.len(), (ow * oh * 4) as usize);
                for y in 0..oh {
                    for x in 0..ow {
                        // Independent integer oracle: the source pixel at the
                        // centre of each output pixel, with no interpolation.
                        let sx = ((2 * x + 1) * w) / (2 * ow);
                        let sy = ((2 * y + 1) * h) / (2 * oh);
                        let i = ((y * ow + x) * 4) as usize;
                        let j = ((sy * w + sx) * 4) as usize;
                        assert_eq!(&out.pixels[i..i + 4], &src.pixels[j..j + 4], "source {w}x{h}, pixel {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn tiny_frames_do_not_panic() {
        let s = strip(&Bgra { width: 1, height: 1, pixels: vec![1, 2, 3, 255] });
        assert_eq!((s.width, s.height), (1, 1));
    }
}
