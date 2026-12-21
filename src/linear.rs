//! Pictures that hold linear light in floating point (OpenEXR, Radiance
//! HDR), made into the 8-bit sRGB the screen shows.
//!
//! A picture with nothing brighter than white is only encoded as sRGB. A
//! brighter one is tone-mapped with Hable's filmic curve, the one mpv uses
//! for PQ and HLG pictures, so highlights roll off instead of turning white.
//! Its white point is the brightness that 1 in 1,000 pixels passes, so a
//! sun or a lamp in the picture does not darken the rest.

use image::{Rgba32FImage, RgbaImage};

/// Hable's curve (from Uncharted 2), before it is scaled to the white point.
fn hable(x: f32) -> f32 {
    const A: f32 = 0.15;
    const B: f32 = 0.50;
    const C: f32 = 0.10;
    const D: f32 = 0.20;
    const E: f32 = 0.02;
    const F: f32 = 0.30;
    ((x * (A * x + C * B) + D * E) / (x * (A * x + B) + D * F)) - E / F
}

/// The steps of the sRGB table, over 0 to 1.
const STEPS: usize = 4096;

/// sRGB's encoding of 0 to 1 in `STEPS` steps, as 8-bit values.
fn srgb_table() -> Vec<u8> {
    (0..STEPS)
        .map(|k| {
            let x = k as f32 / (STEPS - 1) as f32;
            let v = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
            (v * 255.0 + 0.5) as u8
        })
        .collect()
}

/// The brightness that 1 in 1,000 pixels passes (their brightest channel),
/// from up to a million of them.
fn white_point(img: &Rgba32FImage) -> f32 {
    let pixels = img.as_raw().as_chunks::<4>().0;
    let every = (pixels.len() / 1_000_000).max(1);
    let mut peaks: Vec<f32> =
        pixels.iter().step_by(every).map(|p| p[0].max(p[1]).max(p[2])).filter(|v| v.is_finite()).collect();
    if peaks.is_empty() {
        return 1.0;
    }
    let k = (peaks.len() * 999 / 1000).min(peaks.len() - 1);
    let (_, v, _) = peaks.select_nth_unstable_by(k, f32::total_cmp);
    *v
}

/// `img` as 8-bit sRGB, tone-mapped when it is brighter than white. Rows
/// are made on every core, since a 16-megapixel picture takes about 190 ms
/// on one.
pub fn to_srgb8(img: Rgba32FImage) -> RgbaImage {
    use rayon::prelude::*;
    let (w, h) = img.dimensions();
    let white = white_point(&img);
    let table = srgb_table();
    // None: only encoded.
    let scale = (white > 1.0).then(|| 1.0 / hable(white.min(1e6)));
    let to8 = |x: f32| {
        // NaN and negative light are black, infinite light white.
        let x = match x {
            x if x.is_nan() => 0.0,
            x if x == f32::INFINITY => 1.0,
            x => {
                // Past this, Hable's curve is flat, and its squares would
                // overflow to NaN.
                let x = x.clamp(0.0, 1e6);
                scale.map_or(x, |s| hable(x) * s).clamp(0.0, 1.0)
            }
        };
        table[(x * (STEPS - 1) as f32 + 0.5) as usize]
    };
    let mut out = vec![0u8; img.as_raw().len()];
    let row = w as usize * 4;
    out.par_chunks_mut(row.max(1)).zip(img.as_raw().par_chunks(row.max(1))).for_each(|(o, i)| {
        for (o, p) in o.as_chunks_mut::<4>().0.iter_mut().zip(i.as_chunks::<4>().0) {
            let a = if p[3].is_nan() { 1.0 } else { p[3].clamp(0.0, 1.0) };
            // OpenEXR stores colour multiplied by alpha, and rosier lays
            // straight colour over its checkerboard.
            let un = if a > 0.0 && a < 1.0 { 1.0 / a } else { 1.0 };
            *o = [to8(p[0] * un), to8(p[1] * un), to8(p[2] * un), (a * 255.0 + 0.5) as u8];
        }
    });
    RgbaImage::from_raw(w, h, out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(rgb: [f32; 3], fill: usize) -> Rgba32FImage {
        let mut px = Vec::new();
        for _ in 0..fill {
            px.extend([rgb[0], rgb[1], rgb[2], 1.0]);
        }
        Rgba32FImage::from_raw(fill as u32, 1, px).unwrap()
    }

    /// How long a 16-megapixel picture takes,
    /// `cargo test --release linear::tests::time -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn time_over_16_megapixels() {
        let (w, h) = (4518u32, 3456u32);
        let px: Vec<f32> = (0..w * h * 4).map(|k| (k % 997) as f32 / 300.0).collect();
        let img = Rgba32FImage::from_raw(w, h, px).unwrap();
        let t = std::time::Instant::now();
        let out = to_srgb8(img);
        println!("{}x{} in {:?}", out.width(), out.height(), t.elapsed());
    }

    #[test]
    fn huge_finite_light_is_white_and_alpha_is_taken_out_of_the_colour() {
        // 1e21 squared overflows f32. Most of the picture is at 0.5.
        let mut px = Vec::new();
        for k in 0..1000 {
            let v = if k < 5 { 1e21 } else { 0.5 };
            px.extend([v, v, v, 1.0]);
        }
        let out = to_srgb8(Rgba32FImage::from_raw(1000, 1, px).unwrap());
        assert_eq!(out.as_raw()[0], 255);
        assert!(out.as_raw()[40] > 0, "the rest is not black");
        // Half-opaque white, stored premultiplied, is white at half alpha.
        let out = to_srgb8(Rgba32FImage::from_raw(1, 1, vec![0.5, 0.5, 0.5, 0.5]).unwrap());
        assert_eq!(out.as_raw(), &[255, 255, 255, 128]);
    }

    #[test]
    fn white_and_below_are_only_encoded() {
        let out = to_srgb8(one([1.0, 0.18, 0.0], 4));
        // Linear 0.18 (middle grey) is sRGB 118.
        assert_eq!(&out.as_raw()[..4], &[255, 118, 0, 255]);
    }

    #[test]
    fn brighter_than_white_rolls_off_instead_of_clipping() {
        // Most of the picture at 0.5, a few pixels at 4 (two stops over).
        let mut px = Vec::new();
        for k in 0..1000 {
            let v = if k < 5 { 4.0 } else { 0.5 };
            px.extend([v, v, v, 1.0]);
        }
        let out = to_srgb8(Rgba32FImage::from_raw(1000, 1, px).unwrap());
        let (bright, mid) = (out.as_raw()[0], out.as_raw()[4 * 10]);
        assert_eq!(bright, 255, "the white point is white");
        assert!(mid > 100 && mid < 188, "0.5 is not clipped, nor its plain encoding (188): {mid}");
    }

    #[test]
    fn nan_infinite_and_negative_light_do_not_break_it() {
        let px = vec![f32::NAN, f32::INFINITY, -3.0, f32::NAN, 0.5, 0.5, 0.5, 1.0];
        let out = to_srgb8(Rgba32FImage::from_raw(2, 1, px).unwrap());
        assert_eq!(&out.as_raw()[..3], &[0, 255, 0]);
        assert_eq!(out.as_raw()[3], 255);
    }
}
