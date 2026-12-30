//! PNG pictures of 8-bit samples, read whole and faster than the `png` crate
//! reads them.
//!
//! Two thirds of a 4K PNG's time went into undoing the row filter named Paeth,
//! where each pixel waits for the one to its left. Here four rows go at once,
//! each a pixel behind the one above, so the waits overlap.
//!
//! A picture to show is inflated in one piece by libdeflate, the quickest. For
//! a thumbnail the rows come a few at a time, since a dozen are made at once
//! and room for that many whole pictures took longer to get than it saved. What
//! this does not read (interlaced, other bit depths, palettes, transparent
//! colours, a broken file) is left to the `png` crate.

use crate::pixels::Bgra;

/// Deflate packs at most this many bytes into one, so a header that claims more
/// than its data can hold is not given the memory it asks for.
const MOST_INFLATED: u64 = 1032;

/// The rows of a picture, with their filters undone.
pub struct Raw {
    width: u32,
    height: u32,
    channels: usize,
    /// Each row with its filter's byte before it.
    bytes: Vec<u8>,
}

/// What the start of a PNG says of the picture `Raw` would hold.
pub(crate) struct Shape {
    width: u32,
    height: u32,
    channels: usize,
}

impl Shape {
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Samples a pixel has, 1 for gray, 2 for gray and alpha, 3 for RGB and 4
    /// for RGBA.
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// The bytes of a row, its filter's with them.
    fn row(&self) -> usize {
        self.width as usize * self.channels + 1
    }

    /// The bytes `Raw` takes. None for more than can be counted.
    fn bytes(&self) -> Option<u64> {
        (u64::from(self.width) * self.channels as u64 + 1).checked_mul(u64::from(self.height))
    }
}

/// The shape of `data`, if it is a PNG of a kind read here.
pub(crate) fn shape(data: &[u8]) -> Option<Shape> {
    let head = data.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR")?.first_chunk::<13>()?;
    let [w0, w1, w2, w3, h0, h1, h2, h3, depth, color, 0, 0, interlaced] = *head else { return None };
    let (width, height) = (u32::from_be_bytes([w0, w1, w2, w3]), u32::from_be_bytes([h0, h1, h2, h3]));
    let channels = match color {
        0 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    (depth == 8 && interlaced == 0 && width > 0 && height > 0).then_some(Shape { width, height, channels })
}

/// The picture in `data`, of at most `most` bytes. None when it is not read
/// here, or is broken.
pub fn read(data: &[u8], most: u64) -> Option<Raw> {
    let shape = shape(data)?;
    let parts = packed(data, &shape)?;
    let len = shape.bytes()?;
    if len > most {
        return None;
    }
    let packed = match parts[..] {
        [one] => std::borrow::Cow::Borrowed(one),
        _ => parts.concat().into(),
    };
    let mut bytes = vec![0; usize::try_from(len).ok()?];
    let got = libdeflater::Decompressor::new().zlib_decompress(&packed, &mut bytes).ok()?;
    if got != bytes.len() {
        return None;
    }
    unfilter(&vec![0; shape.row() - 1], &mut bytes, shape.channels)?;
    Some(Raw { width: shape.width, height: shape.height, channels: shape.channels, bytes })
}

/// Hands the rows of `data` to `take`, top to bottom, holding only a few at
/// a time. None when it is not read here, or is broken. By then some rows may
/// have gone out.
pub fn each_row(data: &[u8], mut take: impl FnMut(&[u8])) -> Option<()> {
    /// How far back deflate may copy from.
    const BACK: usize = 32 << 10;
    /// Rows go out in bands of about this many bytes.
    const BAND: usize = 64 << 10;

    let shape = shape(data)?;
    let parts = packed(data, &shape)?;
    let row = shape.row();
    let mut left = usize::try_from(shape.bytes()?).ok()?;
    let mut above = vec![0; row - 1];
    // A whole number of fours, as they are undone.
    let mut band = Vec::with_capacity(row.checked_mul((BAND / row).next_multiple_of(4).max(4))?);
    let mut inflater = fdeflate::Decompressor::new();
    let mut out = vec![0; BACK + BAND];
    let mut at = 0;
    for (i, mut part) in parts.iter().copied().enumerate() {
        loop {
            let (used, made) = inflater.read(part, &mut out, at, i + 1 == parts.len()).ok()?;
            part = &part[used..];
            let mut fresh = &out[at..at + made];
            left = left.checked_sub(made)?;
            at += made;
            while !fresh.is_empty() {
                let (now, later) = fresh.split_at(fresh.len().min(band.capacity() - band.len()));
                band.extend_from_slice(now);
                fresh = later;
                if band.len() == band.capacity() || left == 0 && fresh.is_empty() {
                    unfilter(&above, &mut band, shape.channels)?;
                    band.chunks_exact(row).for_each(|row| take(&row[1..]));
                    above.copy_from_slice(&band[band.len() - row + 1..]);
                    band.clear();
                }
            }
            if at == out.len() {
                out.copy_within(at - BACK.., 0);
                at = BACK;
            } else if made == 0 || part.is_empty() {
                break;
            }
        }
    }
    (inflater.is_done() && left == 0).then_some(())
}

/// The picture's data, in its IDAT chunks.
///
/// None when the file is cut short, claims more than they can hold, has a
/// needed chunk whose checksum is wrong, or has a chunk that changes how it is
/// shown.
fn packed<'a>(data: &'a [u8], shape: &Shape) -> Option<Vec<&'a [u8]>> {
    let mut rest = data.get(8..)?;
    let mut parts = Vec::new();
    loop {
        let (head, after) = rest.split_first_chunk::<8>()?;
        let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
        let body = after.get(..len)?;
        let sum = u32::from_be_bytes(*after.get(len..)?.first_chunk()?);
        // A capital first letter marks the chunks a picture needs. The `png`
        // crate refuses them broken too.
        if head[4].is_ascii_uppercase() && libdeflater::crc32(rest.get(4..len + 8)?) != sum {
            return None;
        }
        match &head[4..] {
            b"IDAT" => parts.push(body),
            b"IEND" => break,
            // A picture to turn, a transparent colour, and an animation. Many
            // phones write Exif in every screenshot, upright.
            b"eXIf" if !upright(body) => return None,
            b"tRNS" | b"acTL" => return None,
            _ => {}
        }
        rest = after.get(len + 4..)?;
    }
    let len: u64 = parts.iter().map(|p| p.len() as u64).sum();
    (shape.bytes()? <= len * MOST_INFLATED).then_some(parts)
}

/// Whether the Exif block `exif` leaves its picture as it is stored, as the
/// `png` crate's caller reads it.
fn upright(exif: &[u8]) -> bool {
    use image::metadata::Orientation;
    matches!(Orientation::from_exif_chunk(exif), None | Some(Orientation::NoTransforms))
}

impl Raw {
    /// The rows, top to bottom.
    fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.bytes.chunks_exact(self.width as usize * self.channels + 1).map(|row| &row[1..])
    }

    pub fn into_bgra(self) -> Bgra {
        let mut pixels = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        for row in self.rows() {
            match self.channels {
                1 => pixels.extend(row.iter().flat_map(|&v| [v, v, v, 255])),
                2 => pixels.extend(row.as_chunks::<2>().0.iter().flat_map(|&[v, a]| [v, v, v, a])),
                3 => pixels.extend(row.as_chunks::<3>().0.iter().flat_map(|&[r, g, b]| [b, g, r, 255])),
                _ => pixels.extend(row.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| [b, g, r, a])),
            }
        }
        Bgra { width: self.width, height: self.height, pixels }
    }
}

const NONE: u8 = 0;
const SUB: u8 = 1;
const UP: u8 = 2;
const AVERAGE: u8 = 3;
const PAETH: u8 = 4;
/// Stands for rows of different filters, for `four_rows`.
const MIXED: u8 = 255;

/// Undoes the filters of the rows in `bytes`, the first byte of each naming
/// its filter, under the row `above`. None when a row names no filter.
fn unfilter(above: &[u8], bytes: &mut [u8], channels: usize) -> Option<()> {
    match channels {
        1 => unfilter_by::<1>(above, bytes),
        2 => unfilter_by::<2>(above, bytes),
        3 => unfilter_by::<3>(above, bytes),
        _ => unfilter_by::<4>(above, bytes),
    }
}

/// `unfilter` for `N` bytes a pixel.
#[cfg_attr(
    any(target_arch = "x86_64", target_arch = "aarch64"),
    expect(unsafe_code, reason = "calls of functions for the vector units of the processor")
)]
fn unfilter_by<const N: usize>(before: &[u8], bytes: &mut [u8]) -> Option<()> {
    let row = before.len() + 1;
    let mut at = 0;
    while at < bytes.len() {
        let (done, rest) = bytes.split_at_mut(at);
        let above = if done.is_empty() { before } else { &done[done.len() - row + 1..] };
        // The two filters whose pixels wait for the one to the left. The
        // others are quick by themselves, and no slower among these.
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        if let Some(four) = rest.get_mut(..row * 4)
            && let tags = [four[0], four[row], four[row * 2], four[row * 3]]
            && tags.iter().any(|&t| t == AVERAGE || t == PAETH)
            && tags.iter().all(|&t| t <= PAETH)
        {
            // SAFETY: every x86_64 processor has SSE2, every aarch64 NEON.
            unsafe {
                match tags {
                    [PAETH, PAETH, PAETH, PAETH] => four_rows::<N, PAETH>(above, four, row),
                    [AVERAGE, AVERAGE, AVERAGE, AVERAGE] => four_rows::<N, AVERAGE>(above, four, row),
                    _ => four_rows::<N, MIXED>(above, four, row),
                }
            }
            at += row * 4;
            continue;
        }
        let (tag, line) = rest[..row].split_first_mut()?;
        one_row::<N>(*tag, above, line)?;
        at += row;
    }
    Some(())
}

/// Undoes the filter `tag` of one row under the row `above`.
fn one_row<const N: usize>(tag: u8, above: &[u8], line: &mut [u8]) -> Option<()> {
    let pixels = line.as_chunks_mut::<N>().0;
    let mut left = [0u8; N];
    match tag {
        NONE => {}
        SUB => {
            for px in pixels {
                for (x, a) in px.iter_mut().zip(left) {
                    *x = x.wrapping_add(a);
                }
                left = *px;
            }
        }
        UP => {
            for (x, b) in line.iter_mut().zip(above) {
                *x = x.wrapping_add(*b);
            }
        }
        AVERAGE => {
            for (px, up) in pixels.iter_mut().zip(above.as_chunks::<N>().0) {
                for ((x, a), b) in px.iter_mut().zip(left).zip(up) {
                    *x = x.wrapping_add(u8::midpoint(a, *b));
                }
                left = *px;
            }
        }
        PAETH => {
            let mut corner = [0u8; N];
            for (px, up) in pixels.iter_mut().zip(above.as_chunks::<N>().0) {
                for (((x, a), b), c) in px.iter_mut().zip(left).zip(up).zip(corner) {
                    *x = x.wrapping_add(paeth(a, *b, c));
                }
                (left, corner) = (*px, *up);
            }
        }
        _ => return None,
    }
    Some(())
}

/// The one of left, above and corner that is nearest to `a + b - c`.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (x, y, z) = (i16::from(a), i16::from(b), i16::from(c));
    let (pa, pb, pc) = ((y - z).abs(), (x - z).abs(), (x + y - 2 * z).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Eight 16-bit lanes, four for each of two rows, on SSE2.
#[cfg(target_arch = "x86_64")]
mod lanes {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi8, _mm_add_epi16, _mm_and_si128, _mm_andnot_si128, _mm_castpd_si128, _mm_castsi128_pd,
        _mm_cmpgt_epi16, _mm_cvtsi64_si128, _mm_cvtsi128_si64, _mm_max_epi16, _mm_min_epi16, _mm_or_si128,
        _mm_packus_epi16, _mm_setzero_si128, _mm_shuffle_pd, _mm_srli_epi16, _mm_sub_epi16, _mm_unpacklo_epi8,
    };

    pub(crate) type Lanes = __m128i;

    #[inline]
    #[target_feature(enable = "sse2")]
    pub fn from_bytes(b: u64) -> Lanes {
        _mm_unpacklo_epi8(_mm_cvtsi64_si128(b.cast_signed()), _mm_setzero_si128())
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    pub(crate) fn to_bytes(v: Lanes) -> u64 {
        _mm_cvtsi128_si64(_mm_packus_epi16(v, v)).cast_unsigned()
    }

    /// The second row of `a`, then the first of `b`.
    #[inline]
    #[target_feature(enable = "sse2")]
    pub fn between(a: Lanes, b: Lanes) -> Lanes {
        _mm_castpd_si128(_mm_shuffle_pd::<1>(_mm_castsi128_pd(a), _mm_castsi128_pd(b)))
    }

    /// The sum's low byte. Neither has more than a byte in a lane.
    #[inline]
    #[target_feature(enable = "sse2")]
    pub(crate) fn add_byte(a: Lanes, b: Lanes) -> Lanes {
        _mm_add_epi8(a, b)
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    pub fn middle(a: Lanes, b: Lanes) -> Lanes {
        _mm_srli_epi16::<1>(_mm_add_epi16(a, b))
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    pub fn and(a: Lanes, b: Lanes) -> Lanes {
        _mm_and_si128(a, b)
    }

    #[inline]
    #[target_feature(enable = "sse2")]
    pub fn or(a: Lanes, b: Lanes) -> Lanes {
        _mm_or_si128(a, b)
    }

    /// As `super::paeth`, which it was checked against for every input.
    ///
    /// All of it hangs on where `3c - a - b` lies, which takes fewer steps one
    /// after the other than three distances do.
    #[inline]
    #[target_feature(enable = "sse2")]
    pub(crate) fn paeth(a: Lanes, b: Lanes, c: Lanes) -> Lanes {
        let at = _mm_sub_epi16(_mm_sub_epi16(_mm_add_epi16(_mm_add_epi16(c, c), c), b), a);
        let (low, high) = (_mm_min_epi16(a, b), _mm_max_epi16(a, b));
        let (over_low, under_high) = (_mm_cmpgt_epi16(at, low), _mm_cmpgt_epi16(high, at));
        let inner = _mm_or_si128(_mm_and_si128(under_high, c), _mm_andnot_si128(under_high, low));
        _mm_or_si128(_mm_and_si128(over_low, inner), _mm_andnot_si128(over_low, high))
    }
}

/// Eight 16-bit lanes, four for each of two rows, on NEON.
#[cfg(target_arch = "aarch64")]
mod lanes {
    use std::arch::aarch64::{
        int16x8_t, vaddq_s16, vaddq_u8, vandq_s16, vbslq_s16, vcgtq_s16, vcreate_u8, vextq_s16, vget_lane_u64,
        vhaddq_s16, vmaxq_s16, vminq_s16, vmovl_u8, vmovn_u16, vorrq_s16, vreinterpret_u64_u8, vreinterpretq_s16_u8,
        vreinterpretq_s16_u16, vreinterpretq_u8_s16, vreinterpretq_u16_s16, vsubq_s16,
    };

    pub(crate) type Lanes = int16x8_t;

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn from_bytes(b: u64) -> Lanes {
        vreinterpretq_s16_u16(vmovl_u8(vcreate_u8(b)))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub(crate) fn to_bytes(v: Lanes) -> u64 {
        vget_lane_u64::<0>(vreinterpret_u64_u8(vmovn_u16(vreinterpretq_u16_s16(v))))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn between(a: Lanes, b: Lanes) -> Lanes {
        vextq_s16::<4>(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub(crate) fn add_byte(a: Lanes, b: Lanes) -> Lanes {
        vreinterpretq_s16_u8(vaddq_u8(vreinterpretq_u8_s16(a), vreinterpretq_u8_s16(b)))
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn middle(a: Lanes, b: Lanes) -> Lanes {
        vhaddq_s16(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn and(a: Lanes, b: Lanes) -> Lanes {
        vandq_s16(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub fn or(a: Lanes, b: Lanes) -> Lanes {
        vorrq_s16(a, b)
    }

    #[inline]
    #[target_feature(enable = "neon")]
    pub(crate) fn paeth(a: Lanes, b: Lanes, c: Lanes) -> Lanes {
        let at = vsubq_s16(vsubq_s16(vaddq_s16(vaddq_s16(c, c), c), b), a);
        let (low, high) = (vminq_s16(a, b), vmaxq_s16(a, b));
        let inner = vbslq_s16(vcgtq_s16(high, at), c, low);
        vbslq_s16(vcgtq_s16(at, low), inner, high)
    }
}

/// Undoes the filters of the four rows in `rows` under the row `above`. All
/// have the filter `ONLY`, or each its own when that is `MIXED`.
///
/// On each step row `k` takes its pixel `i - k`. The pixel above it is what the
/// row before made on the step before, so nothing is read back from memory.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[cfg_attr(target_arch = "x86_64", target_feature(enable = "sse2"))]
#[cfg_attr(target_arch = "aarch64", target_feature(enable = "neon"))]
fn four_rows<const N: usize, const ONLY: u8>(above: &[u8], rows: &mut [u8], row: usize) {
    use lanes::{Lanes, add_byte, and, between, from_bytes, middle, or, to_bytes};

    /// The `N` bytes of pixel `i`, or none past either end.
    fn edge<const N: usize>(line: &[u8], i: Option<usize>) -> u32 {
        let mut px = [0; 4];
        if let Some(from) = i.and_then(|i| line.as_chunks::<N>().0.get(i)) {
            px[..N].copy_from_slice(from);
        }
        u32::from_le_bytes(px)
    }
    /// The four bytes that start at pixel `i`, which are a pixel and what
    /// follows.
    fn inner<const N: usize>(line: &[u8], i: usize) -> u32 {
        line[i * N..].first_chunk().map_or(0, |b| u32::from_le_bytes(*b))
    }
    let two = |a: u32, b: u32| u64::from(a) | u64::from(b) << 32;

    let (first, rest) = rows.split_at_mut(row);
    let (second, rest) = rest.split_at_mut(row);
    let (third, fourth) = rest.split_at_mut(row);
    let lines = [first, second, third, fourth];
    // Set in the lanes of the rows that have the filter.
    let tags = [lines[0][0], lines[1][0], lines[2][0], lines[3][0]];
    let has = |tag: u8| {
        let bytes = |k: usize| if tags[k] == tag { u32::MAX } else { 0 };
        [from_bytes(two(bytes(0), bytes(1))), from_bytes(two(bytes(2), bytes(3)))]
    };
    let (sub, up, average, paeth) = (has(SUB), has(UP), has(AVERAGE), has(PAETH));
    let mut lines = lines.map(|line| &mut line[1..]);

    let zero: Lanes = from_bytes(0);
    // The pixels to the left and at the corner, two rows in each.
    let (mut a, mut c) = ([zero; 2], [zero; 2]);
    for i in 0..above.len() / N + 3 {
        // Away from the ends every row has a pixel here and four bytes to
        // read, though a pixel may be fewer.
        let within = i >= 3 && i * N + 4 <= above.len();
        let load =
            |line: &[u8], k: usize| if within { inner::<N>(line, i - k) } else { edge::<N>(line, i.checked_sub(k)) };
        let x = [
            from_bytes(two(load(lines[0], 0), load(lines[1], 1))),
            from_bytes(two(load(lines[2], 2), load(lines[3], 3))),
        ];
        let b = [between(from_bytes(two(0, load(above, 0))), a[0]), between(a[0], a[1])];
        for h in 0..2 {
            let guess = match ONLY {
                PAETH => lanes::paeth(a[h], b[h], c[h]),
                AVERAGE => middle(a[h], b[h]),
                _ => or(
                    or(and(lanes::paeth(a[h], b[h], c[h]), paeth[h]), and(middle(a[h], b[h]), average[h])),
                    or(and(a[h], sub[h]), and(b[h], up[h])),
                ),
            };
            a[h] = add_byte(x[h], guess);
        }
        c = b;
        let (upper, lower) = (to_bytes(a[0]), to_bytes(a[1]));
        let out = [upper as u32, (upper >> 32) as u32, lower as u32, (lower >> 32) as u32];
        for (k, (line, px)) in lines.iter_mut().zip(out).enumerate() {
            if let Some(to) = i.checked_sub(k).and_then(|i| line.as_chunks_mut::<N>().0.get_mut(i)) {
                to.copy_from_slice(&px.to_le_bytes()[..N]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn random(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    /// The bytes of a PNG with `rows` (filter bytes and all) as they are.
    fn file(w: u32, h: u32, color: u8, rows: &[u8], idat: usize, extra: Option<(&[u8; 4], &[u8])>) -> Vec<u8> {
        let mut packed = vec![0; rows.len() + 1000];
        let n = libdeflater::Compressor::new(libdeflater::CompressionLvl::default()).zlib_compress(rows, &mut packed);
        packed.truncate(n.unwrap());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |name: &[u8; 4], body: &[u8]| {
            out.extend((body.len() as u32).to_be_bytes());
            let from = out.len();
            out.extend(name);
            out.extend(body);
            let sum = libdeflater::crc32(&out[from..]);
            out.extend(sum.to_be_bytes());
        };
        chunk(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, color, 0, 0, 0]].concat());
        if let Some((name, body)) = extra {
            chunk(name, body);
        }
        packed.chunks(idat).for_each(|part| chunk(b"IDAT", part));
        chunk(b"IEND", &[]);
        out
    }

    /// The slow answer, which is the `png` crate's.
    fn reference(data: &[u8]) -> Bgra {
        let img = image::load_from_memory(data).unwrap().into_rgba8();
        Bgra::from_rgba(img.width(), img.height(), img.into_raw())
    }

    /// Both ways to pick Paeth's pixel agree for every left, above and
    /// corner.
    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[expect(unsafe_code, reason = "a call of a function for the vector unit of the processor")]
    fn both_paeths_pick_the_same_pixel() {
        #[cfg_attr(target_arch = "x86_64", target_feature(enable = "sse2"))]
        #[cfg_attr(target_arch = "aarch64", target_feature(enable = "neon"))]
        fn eight(a: [u8; 8], b: u8, c: u8) -> [u8; 8] {
            let all = |v: u8| lanes::from_bytes(u64::from_le_bytes([v; 8]));
            lanes::to_bytes(lanes::paeth(lanes::from_bytes(u64::from_le_bytes(a)), all(b), all(c))).to_le_bytes()
        }
        for b in 0..=255 {
            for c in 0..=255 {
                for from in (0..=255u8).step_by(8) {
                    let a = std::array::from_fn(|k| from + k as u8);
                    // SAFETY: as in `unfilter`.
                    assert_eq!(unsafe { eight(a, b, c) }, a.map(|a| paeth(a, b, c)), "{a:?} {b} {c}");
                }
            }
        }
    }

    /// Every colour, width and mix of filters comes out as the `png` crate
    /// makes it. The bytes are random, so all of a filter's cases come up.
    #[test]
    fn rows_come_out_as_the_png_crate_makes_them() {
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        for (color, channels) in [(0, 1), (4, 2), (2, 3), (6, 4)] {
            for w in [1, 2, 3, 4, 5, 7, 16, 61] {
                for (often, in_ten) in [(NONE, 0), (PAETH, 5), (PAETH, 10), (AVERAGE, 9), (AVERAGE, 10)] {
                    let h = 1 + random(&mut seed) as u32 % 14;
                    let mut rows = Vec::new();
                    for _ in 0..h {
                        let usual = random(&mut seed) % 10 < in_ten;
                        rows.push(if usual { often } else { (random(&mut seed) % 5) as u8 });
                        // Small steps as well as large, for ties.
                        let small = random(&mut seed).is_multiple_of(2);
                        rows.extend((0..w * channels).map(|_| {
                            let v = random(&mut seed) as u8;
                            if small { v % 3 } else { v }
                        }));
                    }
                    let data = file(w, h, color, &rows, 1 + random(&mut seed) as usize % 400, None);
                    let raw = read(&data, 1 << 20).expect("read here");
                    let mut by_row = raw.rows();
                    each_row(&data, |row| assert_eq!(Some(row), by_row.next())).expect("read here");
                    assert!(by_row.next().is_none());
                    drop(by_row);
                    let fast = raw.into_bgra();
                    let slow = reference(&data);
                    assert_eq!((fast.width, fast.height), (slow.width, slow.height));
                    assert!(fast.pixels == slow.pixels, "color {color} {w}x{h}");
                }
            }
        }
    }

    /// A picture of many bands, whose data copies from far back.
    #[test]
    fn a_picture_larger_than_its_bands_comes_out_whole() {
        let mut seed = 7;
        let (w, h) = (1000u32, 301u32);
        let once: Vec<u8> = (0..9001).map(|_| random(&mut seed) as u8).collect();
        let mut rows: Vec<u8> = once.iter().cycle().take((w as usize * 3 + 1) * h as usize).copied().collect();
        rows.iter_mut().step_by(w as usize * 3 + 1).for_each(|tag| *tag %= 5);
        for idat in [777, 1 << 20] {
            let data = file(w, h, 2, &rows, idat, None);
            let raw = read(&data, 1 << 24).unwrap();
            let mut by_row = raw.rows();
            each_row(&data, |row| assert!(Some(row) == by_row.next())).unwrap();
            assert!(by_row.next().is_none());
        }
        // Broken in the middle: an error, whatever went out before.
        let mut data = file(w, h, 2, &rows, 1 << 20, None);
        let half = data.len() / 2;
        data[half] ^= 0x55;
        assert!(read(&data, 1 << 24).is_none() && each_row(&data, |_| ()).is_none());
    }

    #[test]
    fn what_is_not_read_here_is_left_alone() {
        let rows = [0u8, 1, 2, 3, 0, 4, 5, 6];
        let good = file(1, 2, 2, &rows, 100, None);
        assert!(read(&good, 8).is_some());
        assert!(read(&good, 7).is_none(), "larger than allowed");
        let read = |data: &[u8], most| {
            let whole = read(data, most);
            assert_eq!(whole.is_some(), each_row(data, |_| ()).is_some(), "both ways or neither");
            whole
        };
        for n in 0..good.len() - 12 {
            assert!(read(&good[..n], 100).is_none(), "cut at {n}");
        }
        // Exif with nothing but an orientation.
        let exif = |o: u8| [&b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0"[..], &[o], &[0; 7]].concat();
        let with = |name, body: &[u8]| read(&file(1, 2, 2, &rows, 100, Some((name, body))), 100).is_some();
        assert!(with(b"eXIf", &exif(1)) && with(b"eXIf", b"nothing"));
        assert!(!with(b"eXIf", &exif(6)), "turned");
        assert!(!with(b"tRNS", &[0; 6]) && !with(b"acTL", &[0; 8]));
        assert!(read(&file(1, 3, 2, &rows, 100, None), 100).is_none(), "a row short");
        assert!(read(&file(1, 1, 2, &rows, 100, None), 100).is_none(), "a row over");
        assert!(read(&file(1, 2, 3, &rows, 100, None), 100).is_none(), "a palette");
        assert!(read(&file(1, 2, 2, &[5, 1, 2, 3, 0, 4, 5, 6], 100, None), 100).is_none(), "no such filter");
        // A header may claim what no such file can hold. The last one's bytes
        // come to 4461 in 64 bits.
        for (w, h) in [(60_000, 60_000), (u32::MAX, u32::MAX), (1_613_628_915, 2_857_959_457)] {
            assert!(read(&file(w, h, 6, &[0; 4461], 5000, None), u64::MAX).is_none(), "{w}x{h}");
        }
        // Bit depth, interlacing, and the checksum of the header.
        for at in [24, 28, 29] {
            let mut other = good.clone();
            other[at] ^= 1;
            let head = libdeflater::crc32(&other[12..29]).to_be_bytes();
            if at < 29 {
                other[29..33].copy_from_slice(&head);
            }
            assert!(read(&other, 100).is_none(), "byte {at}");
        }
    }
}
