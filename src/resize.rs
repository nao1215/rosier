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

#[cfg(test)]
std::thread_local! { static RESIZE_START: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn resize(src: &impl fast_image_resize::IntoImageView, w: u32, h: u32) -> Result<Bgra> {
    #[cfg(test)]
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

/// Cuts the part `n` ([x0, y0, x1, y1] as fractions) out of `b` and scales
/// it to `size`, in one pass.
pub fn cut(b: &Bgra, n: [f32; 4], size: (u32, u32), nearest: bool) -> Result<Bgra> {
    cut_from((b.width, b.height), &b.pixels, n, size, nearest)
}

/// As `cut`, from the pixels of a picture `of` size.
pub fn cut_from(of: (u32, u32), pixels: &[u8], n: [f32; 4], size: (u32, u32), nearest: bool) -> Result<Bgra> {
    let (w, h) = (of.0 as f64, of.1 as f64);
    let (x0, y0) = (n[0] as f64 * w, n[1] as f64 * h);
    let (cw, ch) = ((n[2] - n[0]) as f64 * w, (n[3] - n[1]) as f64 * h);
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
