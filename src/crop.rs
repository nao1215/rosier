//! Page margins: the plain border around a scanned page, found so the book
//! view can leave it out. The file is never changed.

use crate::pixels::Bgra;

/// How far a pixel may be from the margin's color and still be margin, per
/// channel: scans are not flat.
const TOLERANCE: u8 = 24;
/// The share of a row or column that may differ (dust, a page number in
/// the corner) for it to still count as margin.
const SPECKS: f32 = 0.02;
/// The least of the page kept, each way: a nearly blank page is not cut
/// down to a speck.
const KEEP: f32 = 0.5;

/// The part of `b` inside its margins, as [x0, y0, x1, y1] fractions of its
/// width and height. The whole page when its corners do not share a color,
/// as on a page printed to the edge.
#[cfg(test)]
pub fn content(b: &Bgra) -> [f32; 4] {
    let [x0, y0, x1, y1] = content_px(b);
    let (w, h) = (b.width as f32, b.height as f32);
    [x0 as f32 / w, y0 as f32 / h, x1 as f32 / w, y1 as f32 / h]
}

/// As `content`, in pixels: [x0, y0, x1, y1], the ends left out.
fn content_px(b: &Bgra) -> [usize; 4] {
    let (w, h) = (b.width as usize, b.height as usize);
    let whole = [0, 0, w, h];
    if w < 8 || h < 8 {
        return whole;
    }
    let px = |x: usize, y: usize| {
        let k = (y * w + x) * 4;
        [b.pixels[k], b.pixels[k + 1], b.pixels[k + 2]]
    };
    let near = |a: [u8; 3], c: [u8; 3]| a.iter().zip(c).all(|(&a, c)| a.abs_diff(c) <= TOLERANCE);
    let corners = [px(0, 0), px(w - 1, 0), px(0, h - 1), px(w - 1, h - 1)];
    let bg = corners[0];
    if !corners.iter().all(|&c| near(c, bg)) {
        return whole;
    }
    let row_is_margin = |y: usize| {
        let off = (0..w).filter(|&x| !near(px(x, y), bg)).count();
        off as f32 <= w as f32 * SPECKS
    };
    let col_is_margin = |x: usize, y0: usize, y1: usize| {
        let off = (y0..y1).filter(|&y| !near(px(x, y), bg)).count();
        off as f32 <= (y1 - y0) as f32 * SPECKS
    };
    let (keep_w, keep_h) = ((w as f32 * KEEP) as usize, (h as f32 * KEEP) as usize);
    let mut y0 = 0;
    while y0 < h && row_is_margin(y0) {
        y0 += 1;
    }
    let mut y1 = h;
    while y1 > y0 && row_is_margin(y1 - 1) {
        y1 -= 1;
    }
    if y1 - y0 < keep_h {
        return whole;
    }
    let mut x0 = 0;
    while x0 < w && col_is_margin(x0, y0, y1) {
        x0 += 1;
    }
    let mut x1 = w;
    while x1 > x0 && col_is_margin(x1 - 1, y0, y1) {
        x1 -= 1;
    }
    if x1 - x0 < keep_w {
        return whole;
    }
    [x0, y0, x1, y1]
}

/// `b` without its margins, and `full` (the page's own size) cut the same
/// way. The kept part is copied as it is, row by row: whole pixels, no
/// scaling.
pub fn trim(b: Bgra, full: (u32, u32)) -> (Bgra, (u32, u32)) {
    let (w, h) = (b.width as usize, b.height as usize);
    let [x0, y0, x1, y1] = content_px(&b);
    if [x0, y0, x1, y1] == [0, 0, w, h] {
        return (b, full);
    }
    let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
    for y in y0..y1 {
        pixels.extend_from_slice(&b.pixels[(y * w + x0) * 4..(y * w + x1) * 4]);
    }
    let scaled = |n: u32, a: usize, z: usize, of: usize| ((n as u64 * (z - a) as u64) / of.max(1) as u64).max(1) as u32;
    let full = (scaled(full.0, x0, x1, w), scaled(full.1, y0, y1, h));
    (Bgra { width: (x1 - x0) as u32, height: (y1 - y0) as u32, pixels }, full)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `w`x`h` page of `bg` with a dark block from (x0, y0) to (x1, y1).
    fn page(w: u32, h: u32, bg: u8, block: [u32; 4]) -> Bgra {
        let mut pixels = vec![bg; (w * h * 4) as usize];
        for y in block[1]..block[3] {
            for x in block[0]..block[2] {
                let k = ((y * w + x) * 4) as usize;
                pixels[k..k + 3].copy_from_slice(&[40, 40, 40]);
            }
        }
        Bgra { width: w, height: h, pixels }
    }

    #[test]
    fn a_white_or_black_border_is_left_out() {
        assert_eq!(content(&page(100, 200, 250, [10, 20, 90, 180])), [0.1, 0.1, 0.9, 0.9]);
        // Black margins around a lighter block.
        let mut b = page(100, 100, 0, [0, 0, 0, 0]);
        for y in 25..75 {
            for x in 20..80 {
                let k = (y * 100 + x) * 4;
                b.pixels[k..k + 3].copy_from_slice(&[200, 200, 200]);
            }
        }
        assert_eq!(content(&b), [0.2, 0.25, 0.8, 0.75]);
    }

    #[test]
    fn specks_in_the_margin_and_scan_noise_do_not_stop_it() {
        let mut b = page(200, 200, 245, [20, 20, 180, 180]);
        // A speck in the top margin, and noise within the tolerance.
        let k = (5 * 200 + 100) * 4;
        b.pixels[k..k + 3].copy_from_slice(&[0, 0, 0]);
        for (k, p) in b.pixels.iter_mut().enumerate() {
            if *p == 245 && k % 7 == 0 {
                *p = 230;
            }
        }
        assert_eq!(content(&b), [0.1, 0.1, 0.9, 0.9]);
    }

    #[test]
    fn a_page_to_the_edge_or_nearly_blank_is_kept_whole() {
        let whole = [0.0, 0.0, 1.0, 1.0];
        // The picture reaches a corner: the corners do not agree.
        assert_eq!(content(&page(100, 100, 250, [0, 0, 60, 60])), whole);
        // A page with only a small mark is not cut down to it.
        assert_eq!(content(&page(100, 100, 250, [45, 45, 55, 55])), whole);
        assert_eq!(content(&page(4, 4, 250, [1, 1, 3, 3])), whole);
    }

    #[test]
    fn a_crop_that_reaches_an_edge_still_cuts() {
        // White corners, the drawing from column 20 to the right edge: the
        // fractions sum past 1.0 in floating point.
        let mut b = page(100, 100, 250, [20, 10, 100, 90]);
        for y in [0usize, 99] {
            let k = (y * 100 + 99) * 4;
            b.pixels[k..k + 3].copy_from_slice(&[250, 250, 250]);
        }
        let (cut, full) = trim(b, (1000, 1000));
        assert_eq!(((cut.width, cut.height), full), ((80, 80), (800, 800)));
        assert_eq!(&cut.pixels[..3], &[40, 40, 40], "the drawing's corner first");
    }

    #[test]
    fn trimming_cuts_the_full_size_the_same_way() {
        let (b, full) = trim(page(100, 200, 250, [10, 20, 90, 180]), (1000, 2000));
        assert_eq!(((b.width, b.height), full), ((80, 160), (800, 1600)));
        let (b, full) = trim(page(100, 100, 250, [0, 0, 60, 60]), (1000, 1000));
        assert_eq!(((b.width, b.height), full), ((100, 100), (1000, 1000)));
    }
}
