//! TIFF pictures read a row of strips or tiles at a time.
//!
//! The image crate reads a TIFF from its first strip to its last on one thread,
//! into memory for the whole picture. A 45 MP one from a camera took 2 s to
//! open, and its thumbnail as long with 540 MB held, so few could be made at
//! once.
//!
//! Its strips are packed each on its own. Here the viewer unpacks them on every
//! core, and a thumbnail is shrunk as they are read from the file, with only
//! one row of them held.

use std::io::{BufRead, Seek};

use rayon::prelude::*;
use tiff::decoder::{ChunkType, Decoder, DecodingResult};
use tiff::tags::Tag;

use crate::pixels::Bgra;
use crate::pngscale::{Shrink, factor};

/// The most a row of strips or tiles may take (see `Rows::held`).
const MAX_HELD: u64 = 1 << 30;

/// A TIFF whose rows can be read this way, open at its first picture.
pub struct Rows<R: BufRead + Seek> {
    decoder: Decoder<R>,
    size: (u32, u32),
    /// A strip's or a tile's size.
    chunk: (u32, u32),
    /// How many lie side by side (1 for strips). `down` is how many such rows
    /// there are.
    across: u32,
    down: u32,
    channels: usize,
    deep: bool,
    orientation: u8,
}

impl<R: BufRead + Seek> Rows<R> {
    /// Opens the TIFF in `reader`. None for what is left to the whole decode,
    /// which is colors other than gray and RGB of 8 or 16 bits, and colors kept
    /// apart from each other.
    pub fn open(reader: R) -> Option<Self> {
        use tiff::ColorType::{Gray, RGB, RGBA};
        let mut decoder = Decoder::new(reader).ok()?;
        let size = decoder.dimensions().ok()?;
        let (channels, deep) = match decoder.colortype().ok()? {
            Gray(8) => (1, false),
            Gray(16) => (1, true),
            RGB(8) => (3, false),
            RGB(16) => (3, true),
            RGBA(8) => (4, false),
            RGBA(16) => (4, true),
            _ => return None,
        };
        let one = |decoder: &mut Decoder<R>, tag| decoder.find_tag_unsigned::<u16>(tag);
        // 1 is colors side by side, and whole numbers. Both are the default.
        if one(&mut decoder, Tag::PlanarConfiguration).ok()?.is_some_and(|v| v != 1) {
            return None;
        }
        if decoder.find_tag_unsigned_vec::<u16>(Tag::SampleFormat).ok()?.is_some_and(|v| v.iter().any(|&f| f != 1)) {
            return None;
        }
        let orientation = one(&mut decoder, Tag::Orientation).ok()?.map_or(1, crate::orient::known);
        let chunk = decoder.chunk_dimensions();
        if size.0 == 0 || size.1 == 0 || chunk.0 == 0 || chunk.1 == 0 {
            return None;
        }
        let across = match decoder.get_chunk_type() {
            ChunkType::Strip => 1,
            ChunkType::Tile => size.0.div_ceil(chunk.0),
        };
        let down = size.1.div_ceil(chunk.1);
        let rows = Self { decoder, size, chunk, across, down, channels, deep, orientation };
        // A header can claim any size.
        (rows.held() <= MAX_HELD).then_some(rows)
    }

    /// The color profile in the file.
    pub fn profile(&mut self) -> Option<Vec<u8>> {
        self.decoder.get_tag_u8_vec(Tag::IccProfile).ok()
    }

    /// The Exif orientation (1 to 8) to turn the picture by.
    pub fn orientation(&self) -> u8 {
        self.orientation
    }

    /// Whether `shrunk` makes it smaller.
    pub fn shrinks(&self, min_short: u32) -> bool {
        factor(self.size.0, self.size.1, min_short).is_some()
    }

    /// The bytes reading holds at once, for a row of strips or tiles as stored
    /// and again as 8-bit samples.
    pub fn held(&self) -> u64 {
        let pixels = u64::from(self.size.0) * u64::from(self.chunk.1.min(self.size.1));
        pixels.saturating_mul(self.channels as u64 * if self.deep { 3 } else { 2 })
    }

    /// The `n`th row of strips or tiles, as 8-bit samples of whole rows of
    /// pixels.
    fn read(&mut self, n: u32) -> anyhow::Result<Vec<u8>> {
        let rows = self.chunk.1.min(self.size.1 - n * self.chunk.1) as usize;
        let stride = self.size.0 as usize * self.channels;
        if self.across == 1 && self.chunk.0 >= self.size.0 {
            let data = eight_bit(self.decoder.read_chunk(n)?)?;
            anyhow::ensure!(data.len() >= stride * rows, "a strip ended early");
            return Ok(data);
        }
        let mut out = vec![0; stride * rows];
        for k in 0..self.across {
            let index = n * self.across + k;
            let wide = self.decoder.chunk_data_dimensions(index).0 as usize * self.channels;
            let data = eight_bit(self.decoder.read_chunk(index)?)?;
            anyhow::ensure!(data.len() >= wide * rows, "a tile ended early");
            let from = k as usize * self.chunk.0 as usize * self.channels;
            for (to, tile) in out.chunks_exact_mut(stride).zip(data.chunks_exact(wide.max(1))) {
                to[from..from + wide].copy_from_slice(tile);
            }
        }
        Ok(out)
    }

    /// The picture at a whole fraction of its size whose shorter side is still
    /// at least `min_short`, as stored (see `orientation`), and its full size.
    /// None when it is too small to shrink.
    pub fn shrunk(&mut self, min_short: u32) -> Option<anyhow::Result<(Bgra, (u32, u32))>> {
        let k = factor(self.size.0, self.size.1, min_short)?;
        let mut shrink = Shrink::new(self.size, k, self.channels);
        let stride = self.size.0 as usize * self.channels;
        for n in 0..self.down {
            match self.read(n) {
                Ok(rows) => {
                    let count = self.chunk.1.min(self.size.1 - n * self.chunk.1) as usize;
                    rows.chunks_exact(stride).take(count).for_each(|row| shrink.row(row));
                }
                Err(e) => return Some(Err(e)),
            }
        }
        #[cfg(any(test, feature = "testing"))]
        SHRUNK.with(|n| n.set(n.get() + 1));
        Some(shrink.finish().map(|b| (b, self.size)))
    }
}

/// The TIFF file `data` whole, as stored, its strips unpacked on every core.
/// None when it cannot be read this way, has only one strip or takes more
/// than `most` bytes.
pub fn whole(data: &[u8], most: u64) -> Option<anyhow::Result<Bgra>> {
    let open = || Rows::open(std::io::Cursor::new(data));
    let first = open()?;
    let ((w, h), channels, down) = (first.size, first.channels, first.down);
    if down < 2 || u64::from(w) * u64::from(h) * 4 > most {
        return None;
    }
    let mut pixels = vec![0; w as usize * h as usize * 4];
    let band = w as usize * first.chunk.1 as usize * 4;
    let read = pixels.par_chunks_mut(band).enumerate().try_for_each_init(open, |rows, (n, out)| {
        let rows = rows.as_mut().ok_or_else(|| anyhow::anyhow!("the file changed"))?;
        let data = rows.read(n as u32)?;
        for (to, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(data.chunks_exact(channels)) {
            *to = match *p {
                [v] => [v, v, v, 255],
                [r, g, b] => [b, g, r, 255],
                [r, g, b, a] => [b, g, r, a],
                _ => unreachable!("1, 3 or 4 samples"),
            };
        }
        Ok(())
    });
    Some(read.map(|()| Bgra { width: w, height: h, pixels }))
}

/// `data` as 8-bit samples, 16-bit ones rounded as the image crate does.
fn eight_bit(data: DecodingResult) -> anyhow::Result<Vec<u8>> {
    match data {
        DecodingResult::U8(v) => Ok(v),
        DecodingResult::U16(v) => Ok(v.into_iter().map(|v| ((u32::from(v) + 128) / 257) as u8).collect()),
        _ => anyhow::bail!("samples that are not whole numbers"),
    }
}

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// Pictures this thread shrank while reading, for the tests.
    pub static SHRUNK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "testing"))]
pub mod tests {
    use tiff::encoder::{TiffEncoder, colortype};

    use super::*;

    const SIZE: (u32, u32) = (203, 151);
    const MOST: u64 = 1 << 30;

    fn sample(i: usize) -> u16 {
        ((i * 7919) % 65536) as u16
    }

    /// A TIFF of noise in strips of 16 rows.
    pub fn strips<C: colortype::ColorType>(value: impl Fn(u16) -> C::Inner, orientation: u16) -> Vec<u8>
    where
        [C::Inner]: tiff::encoder::TiffValue,
    {
        let mut out = std::io::Cursor::new(Vec::new());
        let samples = SIZE.0 as usize * SIZE.1 as usize * C::BITS_PER_SAMPLE.len();
        let data: Vec<_> = (0..samples).map(|i| value(sample(i))).collect();
        let mut encoder = TiffEncoder::new(&mut out).unwrap().with_compression(tiff::encoder::Compression::Lzw);
        let mut image = encoder.new_image::<C>(SIZE.0, SIZE.1).unwrap();
        image.rows_per_strip(16).unwrap();
        image.encoder().write_tag(Tag::Orientation, orientation).unwrap();
        image.write_data(&data).unwrap();
        out.into_inner()
    }

    /// An uncompressed RGB TIFF of tiles 64 pixels square.
    fn tiles() -> Vec<u8> {
        let (w, h) = SIZE;
        let (across, down) = (w.div_ceil(64), h.div_ceil(64));
        let count = across * down;
        let tile = 64 * 64 * 3u32;
        let entries: [(u16, u16, u32, u32); 11] = [
            (256, 4, 1, w),
            (257, 4, 1, h),
            (258, 3, 3, 8 + 2 + 11 * 12 + 4),
            (259, 3, 1, 1),
            (262, 3, 1, 2),
            (277, 3, 1, 3),
            (284, 3, 1, 1),
            (322, 4, 1, 64),
            (323, 4, 1, 64),
            (324, 4, count, 8 + 2 + 11 * 12 + 4 + 6),
            (325, 4, count, 8 + 2 + 11 * 12 + 4 + 6 + count * 4),
        ];
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        out.extend((entries.len() as u16).to_le_bytes());
        for (tag, kind, n, value) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(n.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend([0; 4]);
        out.extend([8, 0, 8, 0, 8, 0]);
        let first = out.len() as u32 + count * 8;
        (0..count).for_each(|k| out.extend((first + k * tile).to_le_bytes()));
        (0..count).for_each(|_| out.extend(tile.to_le_bytes()));
        for i in 0..(count * tile) as usize {
            out.push((sample(i) >> 8) as u8);
        }
        out
    }

    /// The slow answer, from the image crate.
    fn reference(data: &[u8]) -> Bgra {
        let img = image::load_from_memory(data).unwrap().into_rgba8();
        Bgra::from_rgba(img.width(), img.height(), img.into_raw())
    }

    fn samples() -> Vec<(&'static str, Vec<u8>)> {
        vec![
            ("gray", strips::<colortype::Gray8>(|v| (v >> 8) as u8, 1)),
            ("gray 16-bit", strips::<colortype::Gray16>(|v| v, 1)),
            ("rgb", strips::<colortype::RGB8>(|v| (v >> 8) as u8, 1)),
            ("rgb 16-bit", strips::<colortype::RGB16>(|v| v, 1)),
            ("rgba", strips::<colortype::RGBA8>(|v| (v >> 8) as u8, 1)),
            ("rgba 16-bit", strips::<colortype::RGBA16>(|v| v, 1)),
            ("tiles", tiles()),
        ]
    }

    #[test]
    fn strips_and_tiles_read_apart_give_the_picture_the_image_crate_gives() {
        for (name, data) in samples() {
            let got = whole(&data, MOST).unwrap_or_else(|| panic!("{name}: left to the image crate")).unwrap();
            let want = reference(&data);
            assert_eq!((got.width, got.height), SIZE, "{name}");
            assert!(got.pixels == want.pixels, "{name}");
        }
    }

    #[test]
    fn a_thumbnail_averages_the_same_blocks_of_the_picture() {
        for (name, data) in samples() {
            let mut rows = Rows::open(std::io::Cursor::new(&data)).unwrap();
            // 151 / 37 = 4, with the last column and row cut short.
            let (got, full) = rows.shrunk(37).unwrap().unwrap();
            assert_eq!((full, got.width, got.height), (SIZE, 51, 38), "{name}");
            let all = reference(&data);
            let mut shrink = Shrink::new(SIZE, 4, 4);
            for row in all.pixels.as_chunks::<{ SIZE.0 as usize * 4 }>().0 {
                let rgba: Vec<u8> = row.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, a]| [r, g, b, a]).collect();
                shrink.row(&rgba);
            }
            assert!(got.pixels == shrink.finish().unwrap().pixels, "{name}");
        }
    }

    #[test]
    fn a_file_cut_short_is_an_error_and_other_kinds_are_left_alone() {
        let data = strips::<colortype::RGB8>(|v| (v >> 8) as u8, 6);
        assert_eq!(Rows::open(std::io::Cursor::new(&data)).unwrap().orientation(), 6);
        assert!(whole(b"not a TIFF", MOST).is_none());
        assert!(whole(&strips::<colortype::CMYK8>(|v| (v >> 8) as u8, 1), MOST).is_none());
        // The strips come before the directory, so one is broken in place.
        let mut broken = data;
        broken[8 + 3000..8 + 9000].fill(0xff);
        assert!(whole(&broken, MOST).is_none_or(|r| r.is_err()));
        assert!(Rows::open(std::io::Cursor::new(&broken)).unwrap().shrunk(37).unwrap().is_err());
    }
}
