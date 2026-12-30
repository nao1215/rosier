//! Shrinking, cutting and squaring decoded pictures.

use anyhow::Result;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

use crate::pixels::Bgra;

/// Resizes BGRA pixels so the longer side is at most `max_long`.
pub fn fit(b: Bgra, max_long: u32) -> Result<Bgra> {
    let (w, h) = crate::pixels::fit_size(b.width, b.height, max_long);
    if (w, h) == (b.width, b.height) {
        return Ok(b);
    }
    let src = Image::from_vec_u8(b.width, b.height, b.pixels, PixelType::U8x4)?;
    resize(&src, w, h)
}

/// From this long side a picture is drawn as it is. Half a pixel of it is
/// little on screen, and enlarging the pages of a comic would take several
/// times their memory.
const ROOM_ENOUGH: u32 = 512;

/// `b` enlarged a whole number of times when it is under half of `long`, the
/// longer side it is shown at.
///
/// gpui packs small pictures side by side in one texture, and one drawn many
/// times its size took in the pixels of the pictures next to it, half a pixel
/// of its own deep. At half the size it is shown at, that is no more than a
/// pixel on screen. One read smaller than the `full` picture is left, as it is
/// read again at the size needed.
pub fn roomy(b: Bgra, full: (u32, u32), long: u32) -> Bgra {
    let times = room((b.width, b.height), full, long);
    if times == 1 {
        return b;
    }
    let larger = fast_image_resize::images::ImageRef::new(b.width, b.height, &b.pixels, PixelType::U8x4)
        .map_err(anyhow::Error::from)
        .and_then(|src| resize(&src, b.width * times, b.height * times));
    larger.unwrap_or(b)
}

/// How many times its size `roomy` makes a picture `of` this size.
pub fn room(of: (u32, u32), full: (u32, u32), long: u32) -> u32 {
    let side = of.0.max(of.1).max(1);
    if side >= ROOM_ENOUGH || side < full.0.max(full.1) {
        return 1;
    }
    long.div_ceil(side.saturating_mul(2)).max(1)
}

#[cfg(any(test, feature = "testing"))]
std::thread_local! { static RESIZE_START: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn resize(src: &impl fast_image_resize::IntoImageView, w: u32, h: u32) -> Result<Bgra> {
    #[cfg(any(test, feature = "testing"))]
    {
        use fast_image_resize::{ImageView as _, pixels::U8x4};
        let view = src.image_view::<U8x4>().unwrap();
        RESIZE_START.set(view.iter_rows(0).next().map_or(0, |row| row.as_ptr().addr()));
    }
    let mut dst = Image::new(w, h, PixelType::U8x4);
    // Pixels are opaque, so skip alpha premultiplication.
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear)).use_alpha(false);
    Resizer::new().resize(src, &mut dst, &opts)?;
    Ok(Bgra { width: w, height: h, pixels: dst.into_vec() })
}

/// `b` at `size` with Lanczos, which keeps edges clearer than the filter for
/// the rest. For a picture enlarged, or shrunk after that.
pub fn to(b: &Bgra, size: (u32, u32)) -> Result<Bgra> {
    let src = fast_image_resize::images::ImageRef::new(b.width, b.height, &b.pixels, PixelType::U8x4)?;
    let mut dst = Image::new(size.0, size.1, PixelType::U8x4);
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3)).use_alpha(false);
    Resizer::new().resize(&src, &mut dst, &opts)?;
    Ok(Bgra { width: size.0, height: size.1, pixels: dst.into_vec() })
}

/// Cuts the part `n` ([x0, y0, x1, y1] as fractions) out of `b` and scales
/// it to `size`, in one pass.
pub fn cut(b: &Bgra, n: [f32; 4], size: (u32, u32), nearest: bool) -> Result<Bgra> {
    cut_from((b.width, b.height), &b.pixels, n, size, nearest)
}

/// As `cut`, from the pixels of a picture `of` size.
pub fn cut_from(of: (u32, u32), pixels: &[u8], n: [f32; 4], size: (u32, u32), nearest: bool) -> Result<Bgra> {
    let (w, h) = (f64::from(of.0), f64::from(of.1));
    let (x0, y0) = (f64::from(n[0]) * w, f64::from(n[1]) * h);
    let (cw, ch) = (f64::from(n[2] - n[0]) * w, f64::from(n[3] - n[1]) * h);
    // The resizer takes the source by value; the pixels are borrowed.
    let src = fast_image_resize::images::ImageRef::new(of.0, of.1, pixels, PixelType::U8x4)?;
    let mut dst = Image::new(size.0.max(1), size.1.max(1), PixelType::U8x4);
    let opts = ResizeOptions::new()
        .resize_alg(if nearest { ResizeAlg::Nearest } else { ResizeAlg::Convolution(FilterType::Bilinear) })
        .use_alpha(false)
        .crop(x0, y0, cw, ch);
    Resizer::new().resize(&src, &mut dst, &opts)?;
    Ok(Bgra { width: dst.width(), height: dst.height(), pixels: dst.into_vec() })
}

/// Center-crops to a square and scales it to `side`.
pub fn square(b: Bgra, side: u32) -> Result<Bgra> {
    use fast_image_resize::images::{CroppedImage, ImageRef};
    let short = b.width.min(b.height);
    anyhow::ensure!(short > 0, "cannot crop an empty image");
    let (left, top) = ((b.width - short) / 2, (b.height - short) / 2);
    let src = ImageRef::new(b.width, b.height, &b.pixels, PixelType::U8x4)?;
    let crop = CroppedImage::new(&src, left, top, short, short)?;
    let size = short.min(side.max(1));
    resize(&crop, size, size)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small picture comes at half the size it is shown at or more, in its
    /// own colors up to the edges. One large enough is left alone.
    #[test]
    fn a_small_picture_gets_room_for_its_edges() {
        let two = Bgra { width: 2, height: 1, pixels: vec![0, 0, 0, 255, 200, 200, 200, 255] };
        let large = roomy(two, (2, 1), 100);
        assert_eq!((large.width, large.height), (50, 25));
        for row in large.pixels.chunks(50 * 4) {
            assert!(row[..12 * 4].chunks(4).all(|p| p == [0, 0, 0, 255]), "the first half pixel is the first color");
            assert!(row[38 * 4..].chunks(4).all(|p| p == [200, 200, 200, 255]));
        }
        for (long, side) in [(100, 50), (101, 100), (49, 50), (0, 50)] {
            let b = roomy(Bgra { width: 50, height: 10, pixels: vec![9; 2000] }, (50, 10), long);
            assert_eq!(b.width, side, "shown {long} wide");
        }
        let page = roomy(Bgra { width: 512, height: 1, pixels: vec![9; 2048] }, (512, 1), 3840);
        assert_eq!(page.width, 512);
        let part = roomy(Bgra { width: 50, height: 10, pixels: vec![9; 2000] }, (500, 100), 400);
        assert_eq!(part.width, 50, "not all of the picture");
        let none = roomy(Bgra { width: 0, height: 0, pixels: Vec::new() }, (0, 0), 100);
        assert_eq!(none.width, 0);
    }

    #[test]
    fn square_resizes_from_the_original_crop() {
        for (width, height) in [(15u32, 8u32), (8, 15), (9, 9), (33, 2)] {
            let pixels: Vec<u8> = (0..width * height * 4).map(|n| (n * 37) as u8).collect();
            let short = width.min(height);
            let left = (width - short) / 2;
            let top = (height - short) / 2;
            let offset = |y| ((y * width + left) * 4) as usize;
            let copied =
                (top..top + short).flat_map(|y| &pixels[offset(y)..offset(y) + short as usize * 4]).copied().collect();
            let crop = Bgra { width: short, height: short, pixels: copied };
            for side in [0, short / 2, short, short + 3] {
                let expected = fit(crop.clone(), side).unwrap();
                let source = Bgra { width, height, pixels: pixels.clone() };
                let start = source.pixels[offset(top)..].as_ptr().addr();
                let actual = square(source, side).unwrap();
                assert_eq!((actual.width, actual.height), (expected.width, expected.height));
                assert_eq!(actual.pixels, expected.pixels);
                assert_eq!(RESIZE_START.get(), start);
            }
        }
    }
}
