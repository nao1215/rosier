//! PNG pictures shrunk while they are read, for thumbnails.
//!
//! A PNG cannot be decoded at a smaller size the way a JPEG can, so its
//! thumbnail used to start from the whole picture. A 12 MP PNG took 36 MB as
//! RGB and 48 MB more as RGBA, and the grid makes a dozen thumbnails at once.
//! Here the rows are read a few at a time and averaged into blocks of `k` by
//! `k` pixels as they come, so only the small picture is ever held.

use crate::pixels::Bgra;

/// The most bytes a shrunk picture may take.
///
/// A thumbnail of a very long strip could otherwise ask for gigabytes before
/// reading a row. Past this the picture goes to the whole decode, which has its
/// own limits.
const MAX_OUT: u64 = 64 << 20;

/// How many pixels a side of a `w`x`h` picture is shrunk by so its shorter
/// side stays at least `min_short`. None when it would not shrink, or when
/// the result would be larger than `MAX_OUT`.
pub fn factor(w: u32, h: u32, min_short: u32) -> Option<u32> {
    let k = w.min(h) / min_short.max(1);
    let out = u64::from(w.div_ceil(k.max(1))) * u64::from(h.div_ceil(k.max(1))) * 4;
    (k >= 2 && out <= MAX_OUT).then_some(k)
}

/// `data` (a PNG file) at a whole fraction of its size whose shorter side is
/// still at least `min_short`, and its full size.
///
/// None when this does not apply (not a PNG, interlaced, holding an
/// orientation, too small to shrink or too large) and the caller decodes it
/// whole.
pub fn decode(data: &[u8], min_short: u32) -> Option<anyhow::Result<(Bgra, (u32, u32))>> {
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    if let Some(shape) = crate::pngfast::shape(data) {
        let mut shrink =
            Shrink::new(shape.size(), factor(shape.size().0, shape.size().1, min_short)?, shape.channels());
        if crate::pngfast::each_row(data, |row| shrink.row(row)).is_some() {
            #[cfg(any(test, feature = "testing"))]
            SHRUNK.with(|n| n.set(n.get() + 1));
            return Some(shrink.finish().map(|b| (b, shape.size())));
        }
    }
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    // Rows come as 8-bit gray, gray with alpha, RGB or RGBA, with palettes
    // and transparency expanded.
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    // Adam7 rows come in passes, not top to bottom. An eXIf orientation is
    // applied by the whole decode.
    if info.interlaced || info.exif_metadata.is_some() {
        return None;
    }
    let k = factor(w, h, min_short)?;
    let channels = match reader.output_color_type().0 {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => return None,
    };
    Some(shrink(&mut reader, (w, h), k, channels).map(|b| {
        #[cfg(any(test, feature = "testing"))]
        SHRUNK.with(|n| n.set(n.get() + 1));
        (b, (w, h))
    }))
}

/// Averages each `k` by `k` block of a picture into one pixel, its colour
/// weighted by alpha, from its rows as they come. Blocks at the right and
/// bottom edges are cut short.
pub(crate) struct Shrink {
    k: usize,
    channels: usize,
    size: (usize, usize),
    /// For each output pixel of the band of rows being read, red, green and
    /// blue times alpha, then alpha, then how many pixels went in.
    sums: Vec<[u64; 5]>,
    rows: usize,
    out: Vec<u8>,
}

impl Shrink {
    /// For a `w`x`h` picture of `channels` 8-bit samples a pixel.
    pub fn new((w, h): (u32, u32), k: u32, channels: usize) -> Self {
        let size = (w.div_ceil(k) as usize, h.div_ceil(k) as usize);
        let out = Vec::with_capacity(size.0 * size.1 * 4);
        Self { k: k as usize, channels, size, sums: vec![[0; 5]; size.0], rows: 0, out }
    }

    /// Takes the next row.
    pub fn row(&mut self, row: &[u8]) {
        let blocks = self.sums.iter_mut().zip(row.chunks(self.k * self.channels));
        if self.channels == 3 {
            // Opaque, as most photos and screenshots are: nothing to weigh by.
            for (block, px) in blocks {
                let px = px.as_chunks::<3>().0;
                let mut sum = [0u32; 3];
                for p in px {
                    for (s, v) in sum.iter_mut().zip(p) {
                        *s += u32::from(*v);
                    }
                }
                for (b, s) in block.iter_mut().zip(sum) {
                    *b += u64::from(s) * 255;
                }
                block[3] += px.len() as u64 * 255;
                block[4] += px.len() as u64;
            }
        } else {
            for (block, px) in blocks {
                for p in px.chunks_exact(self.channels) {
                    let (rgb, a) = match self.channels {
                        1 => ([p[0]; 3], 255),
                        2 => ([p[0]; 3], p[1]),
                        _ => ([p[0], p[1], p[2]], p[3]),
                    };
                    let a = u64::from(a);
                    block[0] += u64::from(rgb[0]) * a;
                    block[1] += u64::from(rgb[1]) * a;
                    block[2] += u64::from(rgb[2]) * a;
                    block[3] += a;
                    block[4] += 1;
                }
            }
        }
        self.rows += 1;
        if self.rows == self.k {
            flush(&mut self.sums, &mut self.out);
            self.rows = 0;
        }
    }

    /// The small picture, once every row went in.
    pub fn finish(mut self) -> anyhow::Result<Bgra> {
        if self.rows > 0 {
            flush(&mut self.sums, &mut self.out);
        }
        let (w, h) = self.size;
        anyhow::ensure!(self.out.len() == w * h * 4, "the picture ended early");
        Ok(Bgra { width: w as u32, height: h as u32, pixels: self.out })
    }
}

/// Shrinks the `w`x`h` picture of `channels` 8-bit samples in `reader`.
fn shrink<R: std::io::BufRead + std::io::Seek>(
    reader: &mut png::Reader<R>,
    size: (u32, u32),
    k: u32,
    channels: usize,
) -> anyhow::Result<Bgra> {
    let mut shrink = Shrink::new(size, k, channels);
    while let Some(row) = reader.next_row()? {
        shrink.row(row.data());
    }
    shrink.finish()
}

/// Turns one band's sums into a row of BGRA pixels and empties them.
fn flush(sums: &mut [[u64; 5]], out: &mut Vec<u8>) {
    for s in sums.iter_mut() {
        let [r, g, b, a, n] = *s;
        let colour = |c: u64| (c + a / 2).checked_div(a).unwrap_or(0) as u8;
        out.extend_from_slice(&[colour(b), colour(g), colour(r), ((a + n / 2) / n.max(1)) as u8]);
        *s = [0; 5];
    }
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// Pictures this thread shrank while reading, for the tests that check
    /// a thumbnail went this way.
    pub static SHRUNK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of `img`, encoded by the image crate.
    fn png(img: image::DynamicImage) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    /// The slow answer. The whole picture is decoded by the image crate, then
    /// each `k` by `k` block is averaged with its colours weighted by their
    /// alpha (a transparent pixel's colour must not bleed into the block).
    fn reference(data: &[u8], k: u32) -> Bgra {
        let img = image::load_from_memory(data).unwrap().into_rgba8();
        let (w, h) = img.dimensions();
        let (ow, oh) = (w.div_ceil(k), h.div_ceil(k));
        let mut out = Vec::with_capacity((ow * oh * 4) as usize);
        for oy in 0..oh {
            for ox in 0..ow {
                let (mut sum, mut alpha, mut n) = ([0u64; 3], 0u64, 0u64);
                for y in oy * k..((oy + 1) * k).min(h) {
                    for x in ox * k..((ox + 1) * k).min(w) {
                        let p = img.get_pixel(x, y).0;
                        let a = u64::from(p[3]);
                        for c in 0..3 {
                            sum[c] += u64::from(p[c]) * a;
                        }
                        alpha += a;
                        n += 1;
                    }
                }
                for s in sum {
                    out.push((s + alpha / 2).checked_div(alpha).unwrap_or(0) as u8);
                }
                out.push(((alpha + n / 2) / n) as u8);
            }
        }
        Bgra::from_rgba(ow, oh, out)
    }

    /// Pixels differ by at most `tol` in any channel.
    fn close(a: &Bgra, b: &Bgra, tol: u8) {
        assert_eq!((a.width, a.height), (b.width, b.height));
        for (i, (x, y)) in a.pixels.iter().zip(&b.pixels).enumerate() {
            assert!(x.abs_diff(*y) <= tol, "byte {i}: {x} against {y}");
        }
    }

    /// A busy picture whose pixels all differ and whose sides are not a
    /// multiple of `k`.
    fn pattern(w: u32, h: u32) -> image::RgbaImage {
        image::RgbaImage::from_fn(w, h, |x, y| {
            let a = if (x / 7 + y / 5) % 3 == 0 { 0 } else { ((x * 3 + y * 11) % 256) as u8 };
            image::Rgba([(x * 7 % 256) as u8, (y * 13 % 256) as u8, ((x + y) % 256) as u8, a])
        })
    }

    #[test]
    fn rows_averaged_as_read_match_the_whole_picture_averaged() {
        let rgba = pattern(203, 151);
        let cases = [
            ("rgba", image::DynamicImage::ImageRgba8(rgba.clone())),
            ("rgb", image::DynamicImage::ImageRgba8(rgba.clone()).to_rgb8().into()),
            ("gray+alpha", image::DynamicImage::ImageRgba8(rgba.clone()).to_luma_alpha8().into()),
            ("gray 16-bit", image::DynamicImage::ImageRgba8(rgba.clone()).to_luma16().into()),
            ("rgba 16-bit", image::DynamicImage::ImageRgba8(rgba).to_rgba16().into()),
        ];
        for (name, img) in cases {
            let data = png(img);
            // 151 / 37 = 4, so blocks of 4 with the last column and row cut short.
            let (b, full) = decode(&data, 37).unwrap_or_else(|| panic!("{name}: not shrunk")).unwrap();
            assert_eq!(full, (203, 151), "{name}");
            // 16-bit samples are cut to their high byte here and rounded
            // by the image crate.
            close(&b, &reference(&data, 4), 1);
        }
    }

    #[test]
    fn a_palette_picture_with_transparency_is_expanded_before_averaging() {
        let mut data = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut data, 9, 9);
            enc.set_color(png::ColorType::Indexed);
            enc.set_depth(png::BitDepth::Eight);
            enc.set_palette(vec![255, 0, 0, 0, 0, 255, 10, 200, 30]);
            enc.set_trns(vec![255, 0, 128]);
            let mut w = enc.write_header().unwrap();
            let px: Vec<u8> = (0..81).map(|i| (i % 3) as u8).collect();
            w.write_image_data(&px).unwrap();
        }
        let (b, _) = decode(&data, 3).unwrap().unwrap();
        close(&b, &reference(&data, 3), 1);
    }

    #[test]
    fn the_factor_keeps_the_short_side_and_the_output_small() {
        // Shrunk by 2 the short side is still 320.
        assert_eq!(factor(1201, 640, 320), Some(2));
        assert_eq!(factor(4000, 3000, 320), Some(9));
        // A strip 2,000,000 wide would still take 1.28 GB at a factor of 2.
        assert_eq!(factor(2_000_000, 640, 320), None);
        // One pixel high, there is nothing to shrink, whatever the width.
        assert_eq!(factor(16_777_216, 1, 512), None);
        assert_eq!(factor(640, 480, 320), None);
    }

    #[test]
    fn small_pictures_are_left_to_the_whole_decode() {
        let data = png(image::DynamicImage::ImageRgba8(pattern(40, 30)));
        // 30 / 30 = 1, so there is nothing to shrink.
        assert!(decode(&data, 30).is_none());
        assert!(decode(b"not a png", 1).is_none());
    }
}
