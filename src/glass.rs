//! The frosted strip behind the floating controls, and the blurred backdrop of
//! the library.
//!
//! gpui cannot blur what is behind an element, so rosier makes the blur itself.
//! The bottom part of each frame is shrunk and box-blurred into a tiny image,
//! then interpolated on the CPU to at least the displayed device size before it
//! is uploaded. Magnifying a tiny sprite would sample neighbouring tiles in
//! gpui's unpadded texture atlas.

use crate::pixels::Bgra;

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
                sum[0] += u32::from(p[0]);
                sum[1] += u32::from(p[1]);
                sum[2] += u32::from(p[2]);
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

/// Converts a whole blurred strip to the controls' backdrop, capped at 512x128
/// and sampled at pixel centres. The UI supplies the rounded shape.
fn backdrop_source(src: &Bgra) -> Bgra {
    let (sw, sh) = (src.width.max(1) as f32, src.height.max(1) as f32);
    let ow = src.width.clamp(1, 512);
    let oh = src.height.clamp(1, 128);
    let mut px = Vec::with_capacity((ow * oh * 4) as usize);
    for oy in 0..oh {
        let fy = (oy as f32 + 0.5) / oh as f32;
        let sy = ((fy * sh) as i64).clamp(0, i64::from(src.height) - 1) as u32;
        for ox in 0..ow {
            let fx = (ox as f32 + 0.5) / ow as f32;
            let sx = ((fx * sw) as i64).clamp(0, i64::from(src.width) - 1) as u32;
            let i = ((sy * src.width + sx) * 4) as usize;
            px.extend_from_slice(&src.pixels[i..i + 4]);
        }
    }
    Bgra { width: ow, height: oh, pixels: px }
}

/// The size to draw a backdrop at for `device` pixels on screen, at most `cap`.
///
/// It is rounded up so a texel is no larger than a device pixel, and one extra
/// texel allows for fractional layout coordinates. Above the caps, bounded
/// memory comes before keeping neighbouring atlas tiles out.
pub fn target_size(device: (f32, f32), cap: (u32, u32)) -> (u32, u32) {
    let axis = |n: f32, limit: u32| (n.ceil() as u32).saturating_add(1).clamp(1, limit);
    (axis(device.0, cap.0), axis(device.1, cap.1))
}

/// Expands the strip `src` to the controls' backdrop of `size`. Do this only at
/// upload time, as the caches of decoded frames keep the tiny strip.
pub fn backdrop(src: &Bgra, size: (u32, u32)) -> Bgra {
    bilinear(&backdrop_source(src), size)
}

/// Scales `src` as a linear GPU sampler does. Destination pixel centres map to
/// source pixel centres, clamped at the edge instead of reading the next tile.
fn bilinear(src: &Bgra, (w, h): (u32, u32)) -> Bgra {
    assert!(w > 0 && h > 0 && src.width > 0 && src.height > 0);
    if (w, h) == (src.width, src.height) {
        return src.clone();
    }
    let axis = |out: u32, input: u32| -> Vec<(usize, usize, f32)> {
        (0..out)
            .map(|i| {
                let p = ((i as f32 + 0.5) * input as f32 / out as f32 - 0.5).clamp(0.0, (input - 1) as f32);
                let a = p as usize;
                (a, (a + 1).min(input as usize - 1), p - a as f32)
            })
            .collect()
    };
    let xs = axis(w, src.width);
    let ys = axis(h, src.height);
    // Separate the two axes. A blurred source has few rows; interpolate
    // each row horizontally just once, then blend contiguous rows (which
    // also lets the compiler vectorize the much larger vertical pass).
    // Keep floats until the final pass so there is only one rounding.
    let stride = w as usize * 4;
    let mut horizontal = vec![0.0f32; stride * src.height as usize];
    for (output, input) in horizontal.chunks_exact_mut(stride).zip(src.pixels.chunks_exact(src.width as usize * 4)) {
        let input = input.as_chunks::<4>().0;
        for (pixel, &(xa, xb, fx)) in output.as_chunks_mut::<4>().0.iter_mut().zip(&xs) {
            let a = input[xa];
            let b = input[xb];
            for c in 0..4 {
                pixel[c] = f32::from(a[c]) + (f32::from(b[c]) - f32::from(a[c])) * fx;
            }
        }
    }
    let mut pixels = vec![0; stride * h as usize];
    for (row, &(ya, yb, fy)) in pixels.chunks_exact_mut(stride).zip(&ys) {
        let top = &horizontal[ya * stride..][..stride];
        let bottom = &horizontal[yb * stride..][..stride];
        for ((out, &a), &b) in row.iter_mut().zip(top).zip(bottom) {
            *out = (a + (b - a) * fy + 0.5) as u8;
        }
    }
    Bgra { width: w, height: h, pixels }
}

/// Blurs a tiny version of `b` and expands it to `size`, for the library
/// backdrop. Run it on the background executor, before the upload.
pub fn ambient(b: &Bgra, size: (u32, u32)) -> Bgra {
    blurred(b, 24, size)
}

/// `b` at `size` with no more detail than its longer side has at `side`
/// pixels, blurred.
pub fn blurred(b: &Bgra, side: u32, size: (u32, u32)) -> Bgra {
    let small = crate::resize::fit(b.clone(), side).unwrap_or_else(|_| b.clone());
    bilinear(&softened(small), size)
}

/// `small` blurred as it is, for the GPU to enlarge. That is how the thumbnails
/// that move are blurred.
pub fn softened(mut small: Bgra) -> Bgra {
    for _ in 0..3 {
        blur_axis(&mut small.pixels, small.width, small.height, true);
        blur_axis(&mut small.pixels, small.width, small.height, false);
    }
    small
}

fn blur_axis(px: &mut [u8], w: u32, h: u32, horizontal: bool) {
    let src = px.to_vec();
    let (w, h) = (w as i32, h as i32);
    for y in 0..h {
        for x in 0..w {
            // The alpha too, or the shapes on a transparent picture stay sharp.
            let mut acc = [0u32; 4];
            let mut n = 0;
            for d in -RADIUS..=RADIUS {
                let (sx, sy) = if horizontal { ((x + d).clamp(0, w - 1), y) } else { (x, (y + d).clamp(0, h - 1)) };
                let i = ((sy * w + sx) * 4) as usize;
                for c in 0..4 {
                    acc[c] += u32::from(src[i + c]);
                }
                n += 1;
            }
            let o = ((y * w + x) * 4) as usize;
            for c in 0..4 {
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
                let out = backdrop_source(&src);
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
    fn bilinear_maps_centres_and_clamps_edges_in_both_axes() {
        // Independent channel ramps, including alpha. 2 -> 4 maps to
        // source coordinates [-0.25, 0.25, 0.75, 1.25], then clamps.
        let src = Bgra { width: 2, height: 2, pixels: vec![0, 0, 0, 0, 80, 0, 40, 80, 0, 80, 40, 80, 80, 80, 80, 160] };
        let out = bilinear(&src, (4, 4));
        let ramp = [0, 20, 60, 80];
        for (y, &v) in ramp.iter().enumerate() {
            for (x, &u) in ramp.iter().enumerate() {
                let i = (y * 4 + x) * 4;
                assert_eq!(&out.pixels[i..i + 4], &[u, v, u8::midpoint(u, v), u + v]);
            }
        }
        // Odd, non-integral scaling lands its middle pixel exactly at
        // the source centre (an align-corners mapping would fail above).
        let odd = bilinear(&src, (7, 3));
        assert_eq!(&odd.pixels[40..44], &[40, 40, 40, 80]);
    }

    #[test]
    fn bilinear_identity_and_single_pixel_axes() {
        for (w, h) in [(1, 1), (1, 5), (7, 1), (7, 5)] {
            let src = Bgra { width: w, height: h, pixels: (0..w * h * 4).map(|i| (i * 37) as u8).collect() };
            assert_eq!(bilinear(&src, (w, h)).pixels, src.pixels);
        }
        let src = Bgra { width: 1, height: 1, pixels: vec![17, 38, 91, 123] };
        assert_eq!(bilinear(&src, (11, 9)).pixels, src.pixels.repeat(99));
        let src = Bgra { width: 1, height: 2, pixels: vec![0; 4].into_iter().chain([80; 4]).collect() };
        assert_eq!(bilinear(&src, (3, 4)).pixels, [vec![0; 12], vec![20; 12], vec![60; 12], vec![80; 12]].concat());
    }

    #[test]
    fn target_covers_device_pixels_and_bounds_allocations() {
        let caps = (4096, 256);
        assert_eq!(target_size((1280.0, 68.0), caps), (1281, 69));
        assert_eq!(target_size((3840.0, 68.0 * 2.0), caps), (3841, 137));
        assert_eq!(target_size((1000.25, 68.0 * 1.25), caps), (1002, 86));
        assert_eq!(target_size((8192.0, 68.0 * 4.0), caps), caps);
        assert_eq!(target_size((0.0, 0.0), caps), (1, 1));
        assert_eq!(target_size((f32::INFINITY, f32::INFINITY), caps), caps);
        assert_eq!(target_size((3840.0, 2160.0), (4096, 4096)), (3841, 2161));
    }

    /// Run with `cargo test --release glass::tests::bench_backdrop -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore = "manual CPU interpolation benchmark"]
    fn bench_backdrop() {
        use std::{hint::black_box, time::Instant};
        let src = Bgra { width: 480, height: 65, pixels: (0..480 * 65 * 4).map(|i| (i * 37) as u8).collect() };
        for height in [69, 137, 256] {
            let size = (3841, height);
            for _ in 0..20 {
                black_box(backdrop(black_box(&src), size));
            }
            let start = Instant::now();
            for _ in 0..500 {
                black_box(backdrop(black_box(&src), size));
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / 500.0;
            println!("480x65 -> {}x{}: {ms:.3} ms/frame; 60 fps: {:.2}% of one CPU core", size.0, size.1, ms * 6.0);
        }
    }

    #[test]
    fn tiny_frames_do_not_panic() {
        let s = strip(&Bgra { width: 1, height: 1, pixels: vec![1, 2, 3, 255] });
        assert_eq!((s.width, s.height), (1, 1));
    }
}
