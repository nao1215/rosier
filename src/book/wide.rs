//! Splits wide pages into their two halves, and joins pages into a spread.

use std::path::Path;

use super::{HALVES, PAGE_MAX, WIDE_BUDGET, is_book, is_page, lock, open, wait_decoded};

/// Which half of a page `name` is (false the left, true the right), and the
/// page's own name. None for a whole page.
pub fn half_of(name: &str) -> Option<(bool, &str)> {
    let (dir, rest) = name.split_once('/')?;
    HALVES.iter().position(|h| *h == dir).map(|k| (k == 1, rest))
}

/// Cuts each wide one of `pages` (see `wide_pages`) into its two halves, the
/// one read first in front, which is the right one in a book read right to
/// left.
///
/// Also gives which pages are wide still (none of the halves) and, for each
/// page of the new list, its place in `pages`.
pub fn split_wide(pages: &[String], wide: &[bool], rtl: bool) -> (Vec<String>, Vec<bool>, Vec<usize>) {
    let mut split = Vec::with_capacity(pages.len());
    let mut orig = Vec::with_capacity(pages.len());
    for (k, name) in pages.iter().enumerate() {
        if wide.get(k).copied().unwrap_or(false) {
            let (first, second) = if rtl { (HALVES[1], HALVES[0]) } else { (HALVES[0], HALVES[1]) };
            split.push(format!("{first}/{name}"));
            split.push(format!("{second}/{name}"));
            orig.extend([k, k]);
        } else {
            split.push(name.clone());
            orig.push(k);
        }
    }
    let still_wide = vec![false; split.len()];
    (split, still_wide, orig)
}

/// Which of `pages` (as `pages` lists them) of the book at `path` are wider
/// than tall, turned upright by their EXIF orientation. A spread shows such a
/// page alone, as it is two printed pages scanned as one.
///
/// The sizes are read for about 1.5 s at most, so a large RAR or 7z opens
/// without a wait. The pages past that are taken as not wide, and the second
/// value is the first of them (None: every page was read). `wide_pages_rest`
/// reads them. Pages from `upto` on are left to it too, so a book opened at its
/// start shows its first page without waiting for the sizes of the others.
pub fn wide_pages(path: &Path, pages: &[String], upto: usize) -> (Vec<bool>, Option<usize>) {
    let read = move |k: usize| k < upto;
    crate::decoder::guard(path, || Ok(wide_pages_inner(path, pages, Some(WIDE_BUDGET), &[], &read)))
        .unwrap_or_else(|_| (vec![false; pages.len()], None))
}

/// Reads the pages `wide_pages` did not, however long it takes, in the
/// background once the book shows. `known` is what it found of the first
/// `known.len()` pages.
///
/// `go_on` is asked before each page. None when it said to stop (the book was
/// closed).
pub fn wide_pages_rest(path: &Path, pages: &[String], known: &[bool], go_on: &dyn Fn() -> bool) -> Option<Vec<bool>> {
    // Asking it holds nothing a panic could leave half changed. Wrapped
    // whole: a closure reading `.0` would capture the bare field.
    let go_on = std::panic::AssertUnwindSafe(move |_: usize| go_on());
    crate::decoder::guard(path, || Ok(wide_pages_inner(path, pages, None, known, &*go_on)))
        .ok()
        .filter(|(_, stopped)| stopped.is_none())
        .map(|(wide, _)| wide)
}

/// Reads pages from `known.len()` on (the ones before are `known`), until
/// `budget` runs out or `go_on` says no. The second value is the first page not
/// read.
fn wide_pages_inner(
    path: &Path,
    pages: &[String],
    budget: Option<std::time::Duration>,
    known: &[bool],
    go_on: &dyn Fn(usize) -> bool,
) -> (Vec<bool>, Option<usize>) {
    let start = std::time::Instant::now();
    let Ok(outer) = open(path, None) else { return (vec![false; pages.len()], None) };
    if let Some(sizes) = lock(&outer).ok().and_then(|a| a.pdf_sizes()) {
        return ((0..pages.len()).map(|k| sizes.get(k).is_some_and(|&(w, h)| w > h)).collect(), None);
    }
    // While the book opens, a large solid 7z stops at the pages its cover's
    // read gives: the next one decodes all of it.
    let enough = budget.and_then(|_| lock(&outer).ok()?.opens_with(pages.first()?));
    // Later, one too large to keep is gone through once, in an archive of
    // its own, so the pages turned to meanwhile do not wait for it.
    let mut swept = std::collections::HashMap::new();
    if budget.is_none() && lock(&outer).is_ok_and(|a| a.starts_over()) {
        let mut stopped = !go_on(known.len());
        let read = if stopped {
            Ok(())
        } else {
            crate::archive::Archive::open(path).and_then(|mut a| {
                let mut on = || {
                    stopped = !go_on(known.len());
                    !stopped
                };
                a.each_file(PAGE_MAX, &mut on, &mut |name, data| {
                    if is_page(name) {
                        swept.insert(name.to_owned(), upright_size(data).is_some_and(|(w, h)| w > h));
                    }
                })
            })
        };
        if stopped {
            return (vec![false; pages.len()], Some(known.len()));
        }
        // Damaged from some file on: those are not tried one by one.
        if read.is_err() {
            for name in pages {
                swept.entry(name.clone()).or_insert(false);
            }
        }
    }
    let mut unread = None;
    // The page sizes of each PDF inside, read once: its pages are not drawn.
    let mut inner_pdfs: std::collections::HashMap<&str, Option<Vec<(f32, f32)>>> = Default::default();
    let mut wide = Vec::with_capacity(pages.len());
    for (k, name) in pages.iter().enumerate() {
        if let Some(&w) = known.get(k) {
            wide.push(w);
            continue;
        }
        if let Some(&w) = swept.get(name) {
            wide.push(w);
            continue;
        }
        if enough.as_ref().is_some_and(|names| !names.contains(name)) {
            unread.get_or_insert(k);
        }
        if unread.is_some() || budget.is_some_and(|b| start.elapsed() > b) || !go_on(k) {
            unread.get_or_insert(k);
            wide.push(false);
            continue;
        }
        // A page of a book inside this one: "<inner book>/<page>".
        let inner = name.match_indices('/').find_map(|(k, _)| {
            let (book, page) = (&name[..k], &name[k + 1..]);
            is_book(Path::new(book)).then(|| open(path, Some(book)).ok().map(|a| (book, a, page))).flatten()
        });
        let a = match &inner {
            Some((book, a, page)) => {
                let sizes = inner_pdfs.entry(book).or_insert_with(|| lock(a).ok().and_then(|a| a.pdf_sizes()));
                if let Some(sizes) = sizes {
                    let k = page.strip_suffix(".bmp").and_then(|n| n.parse::<usize>().ok());
                    wide.push(k.and_then(|k| sizes.get(k.wrapping_sub(1))).is_some_and(|&(w, h)| w > h));
                    continue;
                }
                a.clone()
            }
            None => outer.clone(),
        };
        let member = inner.as_ref().map_or(name.as_str(), |(_, _, page)| page);
        wait_decoded(&a, member, true);
        let Ok(mut a) = lock(&a) else {
            wide.push(false);
            continue;
        };
        // A size past the first bytes (a large EXIF block before it): the
        // whole page.
        let size = match a.head(member, PAGE_MAX) {
            Ok(d) if d.len() as u64 >= crate::archive::HEAD_MAX => {
                upright_size(&d).or_else(|| a.read(member, PAGE_MAX).ok().and_then(|d| upright_size(&d)))
            }
            Ok(d) => upright_size(&d),
            Err(_) => None,
        };
        wide.push(size.is_some_and(|(w, h)| w > h));
    }
    (wide, unread)
}

/// The size of the picture whose first bytes are `data`, turned upright.
pub(super) fn upright_size(data: &[u8]) -> Option<(u32, u32)> {
    // The image crate reads neither of these.
    if let Some(size) = crate::jxl::upright_size(data) {
        return Some(size);
    }
    if data.get(4..8) == Some(b"ftyp") {
        return crate::heif::read_from(&mut std::io::Cursor::new(data))?.upright_size();
    }
    let reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let o = match reader.format()? {
        image::ImageFormat::Jpeg => crate::orient::jpeg_orientation(data),
        image::ImageFormat::WebP => crate::orient::webp_orientation(data),
        _ => return Some(crate::orient::shown_size(&mut reader.into_decoder().ok()?)),
    };
    Some(crate::orient::upright_size(reader.into_dimensions().ok()?, o))
}

/// The most pixels a spread joined from pages may have (256 MB of BGRA).
pub(super) const MAX_JOINED_PIXELS: u64 = 64 << 20;

/// Width and height of pages of `sizes` joined side by side at a common
/// height. That is the tallest page's, or less when the spread would pass
/// `MAX_JOINED_PIXELS` (a long banner beside a tall page).
pub(super) fn joined_size(sizes: &[(u32, u32)]) -> (u32, u32) {
    let tallest = sizes.iter().map(|s| s.1).max().unwrap_or(1).max(1);
    // Width per pixel of height, summed over the pages.
    let ratio: f64 = sizes.iter().map(|&(pw, ph)| f64::from(pw) / f64::from(ph.max(1))).sum::<f64>().max(1e-9);
    let fits = (MAX_JOINED_PIXELS as f64 / ratio).sqrt().floor() as u32;
    let width_at = |h: u32| {
        sizes
            .iter()
            .map(|&(pw, ph)| ((u64::from(pw) * u64::from(h)) / u64::from(ph.max(1))).clamp(1, u64::from(u32::MAX)))
            .sum::<u64>()
    };
    // Each page is at least a pixel wide, which the ratio leaves out, so
    // the height comes down until the rounded widths fit too.
    let mut h = tallest.min(fits.max(1));
    while h > 1 && width_at(h) * u64::from(h) > MAX_JOINED_PIXELS {
        h -= 1;
    }
    (width_at(h).min(u64::from(u32::MAX)) as u32, h)
}

/// Puts `pages` side by side at a common height, in reading order: left to
/// right, or right to left when `rtl`.
pub fn join_pages(mut pages: Vec<crate::pixels::Bgra>, rtl: bool) -> crate::pixels::Bgra {
    if pages.len() == 1 {
        return pages.pop().unwrap_or_else(|| crate::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] });
    }
    if rtl {
        pages.reverse();
    }
    let sizes: Vec<(u32, u32)> = pages.iter().map(|p| (p.width, p.height)).collect();
    let h = joined_size(&sizes).1;
    // Scale each page to the common height.
    let pages: Vec<crate::pixels::Bgra> = pages
        .into_iter()
        .map(|p| {
            if p.height == h {
                return p;
            }
            let w = ((u64::from(p.width) * u64::from(h)) / u64::from(p.height.max(1))).max(1) as u32;
            crate::resize::cut(&p, [0.0, 0.0, 1.0, 1.0], (w, h), false).unwrap_or(p)
        })
        .collect();
    let w: u32 = pages.iter().map(|p| p.width).sum();
    let mut pixels = vec![0u8; w as usize * h as usize * 4];
    let mut x0 = 0usize;
    for p in &pages {
        let (pw, ph) = (p.width as usize, p.height as usize);
        for y in 0..ph.min(h as usize) {
            let dst = (y * w as usize + x0) * 4;
            pixels[dst..dst + pw * 4].copy_from_slice(&p.pixels[y * pw * 4..(y + 1) * pw * 4]);
        }
        x0 += pw;
    }
    crate::pixels::Bgra { width: w, height: h, pixels }
}
