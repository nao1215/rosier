//! Page margins, the plain border around a scanned page, found so the book view
//! can leave it out. The file is never changed.

use rayon::prelude::*;

use crate::pixels::Bgra;

/// How far a pixel may be from the margin's color and still be margin, per
/// channel, as scans are not flat.
const TOLERANCE: u8 = 24;
/// The share of a row or column that may differ (dust, a page number in
/// the corner) for it to still count as margin.
const SPECKS: f32 = 0.02;
/// The least of the page kept, each way, so a nearly blank page is not cut down
/// to a speck.
const KEEP: f32 = 0.5;

/// The part of `b` inside its margins, as [x0, y0, x1, y1] fractions of its
/// width and height. The whole page when its corners do not share a color,
/// as on a page printed to the edge.
#[cfg(any(test, feature = "testing"))]
fn content(b: &Bgra) -> [f32; 4] {
    let [x0, y0, x1, y1] = content_px(b);
    let (w, h) = (b.width as f32, b.height as f32);
    [x0 as f32 / w, y0 as f32 / h, x1 as f32 / w, y1 as f32 / h]
}

/// The part inside the margins in pixels: [x0, y0, x1, y1], the ends left
/// out.
#[cfg(any(test, feature = "testing"))]
fn content_px(b: &Bgra) -> [usize; 4] {
    contents(&[b])[0]
}

/// Whether two colors are close enough to be one margin.
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= TOLERANCE)
}

fn px(b: &Bgra, x: usize, y: usize) -> [u8; 3] {
    let k = (y * b.width as usize + x) * 4;
    [b.pixels[k], b.pixels[k + 1], b.pixels[k + 2]]
}

/// The rows of `b` between its top and bottom margins, none on a blank page.
/// None when the page has no margin, as its corners do not share a color.
fn rows(b: &Bgra) -> Option<(usize, usize)> {
    let (w, h) = (b.width as usize, b.height as usize);
    if w < 8 || h < 8 {
        return None;
    }
    let bg = px(b, 0, 0);
    if ![(w - 1, 0), (0, h - 1), (w - 1, h - 1)].iter().all(|&(x, y)| near(px(b, x, y), bg)) {
        return None;
    }
    let is_margin = |y: usize| {
        let off = (0..w).filter(|&x| !near(px(b, x, y), bg)).count();
        off as f32 <= w as f32 * SPECKS
    };
    let y0 = (0..h).find(|&y| !is_margin(y)).unwrap_or(h);
    let y1 = (y0..h).rev().find(|&y| !is_margin(y)).map_or(y0, |y| y + 1);
    Some((y0, y1))
}

/// The columns of `b` between its side margins, looking at the rows `y0` to
/// `y1`. All of them when less than `KEEP` would be left.
fn columns(b: &Bgra, y0: usize, y1: usize) -> (usize, usize) {
    let w = b.width as usize;
    let bg = px(b, 0, 0);
    let is_margin = |x: usize| {
        let off = (y0..y1).filter(|&y| !near(px(b, x, y), bg)).count();
        off as f32 <= (y1 - y0) as f32 * SPECKS
    };
    let x0 = (0..w).find(|&x| !is_margin(x)).unwrap_or(w);
    let x1 = (x0..w).rev().find(|&x| !is_margin(x)).map_or(x0, |x| x + 1);
    if x1 - x0 < (w as f32 * KEEP) as usize { (0, w) } else { (x0, x1) }
}

/// The part of each of `pages` to show, side by side.
///
/// They are drawn at one height, so the same share of each is cut off the top
/// and the bottom, the least any of them has. Cut on its own, a page with
/// little on it came out larger than the one beside it. The sides are each
/// page's own.
fn contents(pages: &[&Bgra]) -> Vec<[usize; 4]> {
    let found: Vec<Option<(usize, usize)>> = pages.par_iter().map(|b| rows(b)).collect();
    let (mut top, mut bottom) = (1.0f64, 0.0f64);
    for (b, rows) in pages.iter().zip(&found) {
        let h = f64::from(b.height.max(1));
        match *rows {
            None => (top, bottom) = (0.0, 1.0),
            // A blank page goes with the others.
            Some((y0, y1)) if y0 == y1 => {}
            Some((y0, y1)) => (top, bottom) = (top.min(y0 as f64 / h), bottom.max(y1 as f64 / h)),
        }
    }
    let cut = |b: &Bgra| {
        let h = f64::from(b.height);
        ((top * h).round() as usize, (bottom * h).round() as usize)
    };
    let too_little = |b: &Bgra| {
        let (y0, y1) = cut(b);
        y1.saturating_sub(y0) < (b.height as f32 * KEEP) as usize
    };
    if bottom <= top || pages.iter().any(|b| too_little(b)) {
        return pages.iter().map(|b| [0, 0, b.width as usize, b.height as usize]).collect();
    }
    pages
        .par_iter()
        .zip(&found)
        .map(|(b, rows)| {
            let (y0, y1) = cut(b);
            let (x0, x1) = match *rows {
                Some((a, z)) if a < z => columns(b, a, z),
                _ => (0, b.width as usize),
            };
            [x0, y0, x1, y1]
        })
        .collect()
}

/// Cuts the margins off the pages of one view (see `contents`), and cuts the
/// size each has in its file the same way.
///
/// The kept part is copied as it is, row by row, without scaling.
pub fn trim(pages: &mut [(&mut Bgra, &mut (u32, u32))]) {
    let parts = contents(&pages.iter().map(|(b, _)| &**b).collect::<Vec<_>>());
    pages.par_iter_mut().zip(parts).for_each(|((b, full), [x0, y0, x1, y1])| {
        let (w, h) = (b.width as usize, b.height as usize);
        if [x0, y0, x1, y1] == [0, 0, w, h] {
            return;
        }
        let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for y in y0..y1 {
            pixels.extend_from_slice(&b.pixels[(y * w + x0) * 4..(y * w + x1) * 4]);
        }
        let scaled =
            |n: u32, a: usize, z: usize, of: usize| ((u64::from(n) * (z - a) as u64) / of.max(1) as u64).max(1) as u32;
        **full = (scaled(full.0, x0, x1, w), scaled(full.1, y0, y1, h));
        **b = Bgra { width: (x1 - x0) as u32, height: (y1 - y0) as u32, pixels };
    });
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

    fn trim_one(mut b: Bgra, mut full: (u32, u32)) -> (Bgra, (u32, u32)) {
        trim(&mut [(&mut b, &mut full)]);
        (b, full)
    }

    /// Side by side at one height, two pages keep one scale only when the
    /// same share of each is cut off the top and bottom.
    #[test]
    fn the_pages_of_a_spread_are_cut_at_the_same_height() {
        let two = |a: &Bgra, b: &Bgra| <[_; 2]>::try_from(contents(&[a, b])).unwrap();
        let text = page(100, 200, 250, [10, 20, 90, 180]);
        // Less on the other page, lower down, or decoded at half the size.
        assert_eq!(two(&text, &page(100, 200, 250, [20, 40, 95, 150])), [[10, 20, 90, 180], [20, 20, 95, 180]]);
        assert_eq!(two(&text, &page(100, 200, 250, [5, 60, 90, 190])), [[10, 20, 90, 190], [5, 20, 90, 190]]);
        assert_eq!(two(&text, &page(50, 100, 250, [10, 20, 40, 70])), [[10, 20, 90, 180], [10, 10, 40, 90]]);
        // The end of a chapter, a few lines at the top.
        assert_eq!(two(&page(100, 200, 250, [10, 15, 90, 50]), &text), [[10, 15, 90, 180], [10, 15, 90, 180]]);
        // Nothing on the other page, or a picture to its edges.
        assert_eq!(two(&text, &page(100, 200, 250, [0; 4])), [[10, 20, 90, 180], [0, 20, 100, 180]]);
        assert_eq!(two(&text, &page(100, 200, 250, [0, 0, 60, 60])), [[10, 0, 90, 200], [0, 0, 100, 200]]);
        // Two blank ones, or next to nothing on either, are kept whole.
        let mark = page(100, 200, 250, [45, 95, 55, 105]);
        assert_eq!(two(&page(100, 200, 250, [0; 4]), &mark), [[0, 0, 100, 200]; 2]);
        assert_eq!(two(&page(100, 200, 250, [0; 4]), &page(60, 90, 0, [0; 4])), [[0, 0, 100, 200], [0, 0, 60, 90]]);
        assert!(contents(&[]).is_empty());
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
        let (cut, full) = trim_one(b, (1000, 1000));
        assert_eq!(((cut.width, cut.height), full), ((80, 80), (800, 800)));
        assert_eq!(&cut.pixels[..3], &[40, 40, 40], "the drawing's corner first");
    }

    #[test]
    fn trimming_cuts_the_full_size_the_same_way() {
        let (b, full) = trim_one(page(100, 200, 250, [10, 20, 90, 180]), (1000, 2000));
        assert_eq!(((b.width, b.height), full), ((80, 160), (800, 1600)));
        let (b, full) = trim_one(page(100, 100, 250, [0, 0, 60, 60]), (1000, 1000));
        assert_eq!(((b.width, b.height), full), ((100, 100), (1000, 1000)));
    }
}
