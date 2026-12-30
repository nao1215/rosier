//! Doubles a picture with ArtCNN C4F16, a small network that draws the lines of
//! comics and illustrations as sharp as they were.
//!
//! The network is by João Chrisóstomo (MIT, see `third_party/`) and has seven
//! convolutions of 3 by 3. It works on the brightness alone.
//! `scripts/artcnn-weights.py` takes its weights out of the published model.

use std::sync::{Arc, LazyLock};

use rayon::prelude::*;

use crate::pixels::Bgra;

/// Channels between the first convolution and the last.
const C: usize = 16;
/// The last gives the four pixels each one becomes.
const OUT: usize = 4;
/// How far a pixel reaches through all seven, one for each.
const REACH: usize = 7;
/// The side of the squares the picture is worked on in. Their channels fit in
/// the cache of a core.
const SIDE: usize = 96;
/// A square with what its pixels reach, and a frame nothing is written to.
const W: usize = SIDE + 2 * REACH + 2;

/// A convolution, with 9 weights for each channel in of each channel out.
struct Conv {
    weights: Vec<[f32; 9]>,
    bias: Vec<f32>,
}

/// The seven, or None for a file that is not as long as they are.
fn read(mut bytes: &[u8]) -> Option<Vec<Conv>> {
    let mut floats = |n: usize| {
        let (now, rest) = bytes.split_at_checked(n * 4)?;
        bytes = rest;
        Some(now.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect::<Vec<_>>())
    };
    let mut conv = |from: usize, to: usize| {
        let weights = floats(from * to * 9)?.as_chunks::<9>().0.to_vec();
        Some(Conv { weights, bias: floats(to)? })
    };
    let mut all = vec![conv(1, C)?];
    for _ in 0..5 {
        all.push(conv(C, C)?);
    }
    all.push(conv(C, OUT)?);
    bytes.is_empty().then_some(all)
}

#[expect(clippy::expect_used, reason = "the network is part of rosier, and the tests read it")]
static NET: LazyLock<Vec<Conv>> =
    LazyLock::new(|| read(include_bytes!("../assets/artcnn-c4f16.bin")).expect("the network in rosier"));

/// Half the cores, so that what plays and what is decoded next to it keep on.
static WORKERS: LazyLock<Option<rayon::ThreadPool>> = LazyLock::new(|| {
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    rayon::ThreadPoolBuilder::new().num_threads((cores / 2).max(1)).build().ok()
});

/// The channels of a square, one after another, `W` by `W` each.
type Channels = Vec<f32>;

/// One convolution over all but the frame.
#[inline(always)]
fn convolve<const FMA: bool>(conv: &Conv, from: &[f32], to: &mut [f32], relu: bool) {
    let ins = conv.weights.len() / conv.bias.len();
    for (o, (plane, &bias)) in to.as_chunks_mut::<{ W * W }>().0.iter_mut().zip(&conv.bias).enumerate() {
        let kernels = &conv.weights[o * ins..(o + 1) * ins];
        for y in 1..W - 1 {
            let row = &mut plane[y * W + 1..(y + 1) * W - 1];
            row.fill(bias);
            for (k, input) in kernels.iter().zip(from.as_chunks::<{ W * W }>().0) {
                let line = |dy: usize| &input[(y + dy - 1) * W..(y + dy) * W];
                let (a, b, c) = (line(0), line(1), line(2));
                for (x, v) in row.iter_mut().enumerate() {
                    let taps = [a[x], a[x + 1], a[x + 2], b[x], b[x + 1], b[x + 2], c[x], c[x + 1], c[x + 2]];
                    for (t, w) in taps.iter().zip(k) {
                        *v = if FMA { t.mul_add(*w, *v) } else { *v + t * w };
                    }
                }
            }
            if relu {
                row.iter_mut().for_each(|v| *v = v.max(0.0));
            }
        }
    }
}

/// The four channels of a square of the brightness.
#[inline(always)]
fn run<const FMA: bool>(square: &[f32]) -> Channels {
    let [first, middle @ .., last] = &NET[..] else { unreachable!("seven of them") };
    let mut start = vec![0.0; C * W * W];
    convolve::<FMA>(first, square, &mut start, false);
    let (mut now, mut next) = (start.clone(), vec![0.0; C * W * W]);
    for (k, conv) in middle.iter().enumerate() {
        convolve::<FMA>(conv, &now, &mut next, k + 1 < middle.len());
        std::mem::swap(&mut now, &mut next);
    }
    now.iter_mut().zip(&start).for_each(|(v, s)| *v += s);
    let mut out = vec![0.0; OUT * W * W];
    convolve::<FMA>(last, &now, &mut out, false);
    out
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn run_avx2(square: &[f32]) -> Channels {
    run::<true>(square)
}

#[cfg_attr(target_arch = "x86_64", expect(unsafe_code, reason = "a call of a function for AVX2"))]
fn run_best(square: &[f32]) -> Channels {
    #[cfg(target_arch = "x86_64")]
    if std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma") {
        // SAFETY: the processor has both, as just asked.
        return unsafe { run_avx2(square) };
    }
    // Every ARM processor rosier runs on multiplies and adds in one go.
    run::<{ cfg!(target_arch = "aarch64") }>(square)
}

fn brightness(p: &[u8; 4]) -> f32 {
    (0.114 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.299 * f32::from(p[2])) / 255.0
}

/// `b` twice as wide and high. None once `wanted` says no, which it is asked
/// between the squares.
///
/// `smooth` is the picture at that size already, enlarged another way. It gives
/// the colors, and the network their brightness.
pub fn double(b: &Bgra, mut smooth: Bgra, wanted: &(dyn Fn() -> bool + Sync)) -> Option<Bgra> {
    let (w, h) = (b.width as usize, b.height as usize);
    if w == 0 || h == 0 || (smooth.width as usize, smooth.height as usize) != (w * 2, h * 2) {
        return None;
    }
    let light: Arc<[f32]> = b.pixels.as_chunks::<4>().0.iter().map(brightness).collect();
    // A band of squares for each stretch of rows, which each worker writes.
    let one = |(band, rows): (usize, &mut [u8])| {
        for left in (0..w).step_by(SIDE) {
            if !wanted() {
                return None;
            }
            let top = band * SIDE;
            // Past its edge the picture goes on as it ends there.
            let at = |v: usize, from: usize, len: usize| (from + v).saturating_sub(REACH + 1).min(len - 1);
            let mut square = vec![0.0; W * W];
            for (y, row) in square.as_chunks_mut::<W>().0.iter_mut().enumerate() {
                let line = &light[at(y, top, h) * w..][..w];
                row.iter_mut().enumerate().for_each(|(x, v)| *v = line[at(x, left, w)]);
            }
            let out = run_best(&square);
            for y in 0..SIDE.min(h - top) * 2 {
                let line = &mut rows[y * w * 2 * 4..][..w * 2 * 4];
                for (x, p) in line.as_chunks_mut::<4>().0[left * 2..].iter_mut().take(SIDE * 2).enumerate() {
                    let which = (y % 2) * 2 + x % 2;
                    let v = out[which * W * W + (y / 2 + REACH + 1) * W + x / 2 + REACH + 1];
                    let add = (v.clamp(0.0, 1.0) - brightness(p)) * 255.0;
                    for c in &mut p[..3] {
                        *c = (f32::from(*c) + add).round() as u8;
                    }
                }
            }
        }
        Some(())
    };
    let rows = SIDE * 2 * w * 2 * 4;
    // A small one is done here, without waiting for the workers.
    if h <= SIDE {
        smooth.pixels.chunks_mut(rows).enumerate().try_for_each(one)?;
        return Some(smooth);
    }
    let bands = |smooth: &mut [u8]| smooth.par_chunks_mut(rows).enumerate().try_for_each(one);
    match &*WORKERS {
        Some(pool) => pool.install(|| bands(&mut smooth.pixels)),
        None => bands(&mut smooth.pixels),
    }?;
    Some(smooth)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of `size` with the gray `of` gives for each place.
    fn gray(size: (u32, u32), of: impl Fn(u32, u32) -> u8) -> Bgra {
        let pixels = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y))).flat_map(|(x, y)| {
            let v = of(x, y);
            [v, v, v, 255]
        });
        Bgra { width: size.0, height: size.1, pixels: pixels.collect() }
    }

    #[test]
    fn the_weights_are_read_whole() {
        assert_eq!(NET.len(), 7);
        assert!(NET.iter().all(|c| c.bias.iter().chain(c.weights.as_flattened()).all(|v| v.abs() < 10.0)));
        assert!(read(&[0; 100]).is_none());
    }

    /// The edge between black and white is sharper than the usual way makes it,
    /// and the squares leave no seam in an even gray, up to the borders.
    #[test]
    fn an_edge_is_sharper_and_even_gray_stays() {
        let size = (SIDE as u32 + 37, SIDE as u32 + 5);
        let edge = |x: u32| if x < 40 { 20 } else { 230 };
        let small = gray(size, |x, _| edge(x));
        let smooth = crate::resize::to(&small, (size.0 * 2, size.1 * 2)).unwrap();
        let sharp = double(&small, smooth, &|| true).unwrap();
        for (k, p) in sharp.pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = k as u32 % (size.0 * 2);
            assert_eq!(p[3], 255);
            if x.abs_diff(80) > 4 {
                assert!(p[0].abs_diff(edge(x / 2)) <= 3, "{x}: {p:?}");
            }
        }
        let row = |x: usize| sharp.pixels[x * 4];
        assert!(row(79) < 60 && row(80) > 190, "{:?}", (76..84).map(row).collect::<Vec<_>>());
    }

    #[test]
    fn it_stops_when_no_longer_wanted() {
        let small = gray((8, 8), |_, _| 9);
        assert!(double(&small, gray((16, 16), |_, _| 9), &|| false).is_none());
        assert!(double(&small, gray((8, 8), |_, _| 9), &|| true).is_none(), "not twice as large");
    }

    /// The slow way and the fast way for this processor give the same.
    #[test]
    fn every_processor_gets_the_same() {
        let square: Vec<f32> = (0..W * W).map(|k| (k * 7919 % 256) as f32 / 255.0).collect();
        let (a, b) = (run::<false>(&square), run_best(&square));
        assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-3));
    }

    /// `ROSIER_ENLARGE=in.png,out.png` writes the picture twice as large.
    #[test]
    #[ignore = "measures"]
    fn measure_double() {
        let small = gray((1000, 1500), |x, y| ((x * 7) ^ (y * 3)) as u8);
        for _ in 0..4 {
            let smooth = crate::resize::to(&small, (2000, 3000)).unwrap();
            let t = std::time::Instant::now();
            double(&small, smooth, &|| true).unwrap();
            eprintln!("1000x1500 doubled in {:?}", t.elapsed());
        }
        let Ok(files) = std::env::var("ROSIER_ENLARGE") else { return };
        let (from, to) = files.split_once(',').unwrap();
        let mut rgba = image::open(from).unwrap().to_rgba8();
        let (width, height) = rgba.dimensions();
        rgba.pixels_mut().for_each(|p| p.0.swap(0, 2));
        let small = Bgra { width, height, pixels: rgba.into_raw() };
        let smooth = crate::resize::to(&small, (width * 2, height * 2)).unwrap();
        let mut big = double(&small, smooth, &|| true).unwrap();
        big.pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        image::RgbaImage::from_raw(width * 2, height * 2, big.pixels).unwrap().save(to).unwrap();
    }
}
