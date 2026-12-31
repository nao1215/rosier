//! Synchronous pixel preparation for the viewer.

use crate::pane::Ready;
use crate::render_images::{render_shown, to_render_image};
use rosier_media::glass;

/// Decodes `e` for the viewer, with its glass strip. An animation comes
/// as its first frame (`partial`), and `show_ready` decodes the rest.
pub(super) fn decode_ready(e: &rosier_media::media::Entry, long: u32) -> anyhow::Result<Ready> {
    let d = rosier_media::picture::decode_first(e, long)?;
    let strip = glass::strip(&d.image);
    let (full, partial) = (d.full, d.more);
    // Only 2:1 pictures are read for it.
    let sphere = (full.0 == full.1 * 2).then(|| rosier_media::sphere::detect(&e.path, false)).flatten();
    let image = render_shown(d, long).ok_or_else(|| anyhow::anyhow!("cannot draw the picture"))?;
    Ok(Ready { entry: None, long, image, strip, full, partial, complete: true, first_missing: false, sphere })
}

/// Decodes the pages of a book view and puts them side by side, each
/// without its margins when `crop`.
pub(crate) fn decode_pages(
    pages: &[rosier_media::media::Entry],
    rtl: bool,
    long: u32,
    crop: bool,
) -> anyhow::Result<Ready> {
    decode_pages_with(pages, rtl, long, crop, rosier_media::picture::decode_image)
}

/// `decode_pages` for pages zoomed in on. A PDF's are drawn anew at `long`.
pub(super) fn decode_pages_zoomed(
    pages: &[rosier_media::media::Entry],
    rtl: bool,
    long: u32,
    crop: bool,
) -> anyhow::Result<Ready> {
    decode_pages_with(pages, rtl, long, crop, rosier_media::picture::decode_zoomed)
}

fn decode_pages_with(
    pages: &[rosier_media::media::Entry],
    rtl: bool,
    long: u32,
    crop: bool,
    decode: fn(&rosier_media::media::Entry, u32) -> anyhow::Result<rosier_media::picture::Decoded>,
) -> anyhow::Result<Ready> {
    join_decoded_pages(read_all(pages, long, crop, decode), rtl, long)
}

fn read_all(
    pages: &[rosier_media::media::Entry],
    long: u32,
    crop: bool,
    decode: fn(&rosier_media::media::Entry, u32) -> anyhow::Result<rosier_media::picture::Decoded>,
) -> Vec<anyhow::Result<rosier_media::picture::Decoded>> {
    // The pages of a spread decode side by side. A page that cannot be read leaves the other
    // shown, and only when none can is it an error. Not on rayon's threads (see `Gate::enter_as`).
    let mut results = rosier_media::files::map_side_by_side(pages.iter().collect(), pages.len(), |e| decode(e, long));
    if crop {
        rosier_media::crop::trim(
            &mut results.iter_mut().flatten().map(|d| (&mut d.image, &mut d.full)).collect::<Vec<_>>(),
        );
    }
    results
}

/// The pages of a book view side by side, at no more than their own size. An
/// error when one of them cannot be read.
pub(super) fn read_pages(
    pages: &[rosier_media::media::Entry],
    rtl: bool,
    long: u32,
    crop: bool,
) -> anyhow::Result<rosier_media::pixels::Bgra> {
    let (image, _, complete) = join(read_all(pages, long, crop, rosier_media::picture::decode_image), rtl)?;
    anyhow::ensure!(complete, "a page cannot be read");
    Ok(image)
}

fn join_decoded_pages(
    results: Vec<anyhow::Result<rosier_media::picture::Decoded>>,
    rtl: bool,
    long: u32,
) -> anyhow::Result<Ready> {
    let first_missing = results.first().is_some_and(Result::is_err);
    let (image, full, complete) = join(results, rtl)?;
    let strip = glass::strip(&image);
    let image = to_render_image(rosier_media::resize::roomy(image, full, long))
        .ok_or_else(|| anyhow::anyhow!("cannot draw the pages"))?;
    Ok(Ready { entry: None, long, image, strip, full, partial: false, complete, first_missing, sphere: None })
}

/// The pages in `results` side by side, how large they are at full size, and
/// whether all of them are there.
fn join(
    results: Vec<anyhow::Result<rosier_media::picture::Decoded>>,
    rtl: bool,
) -> anyhow::Result<(rosier_media::pixels::Bgra, (u32, u32), bool)> {
    let mut decoded = Vec::with_capacity(results.len());
    let mut first_error = None;
    let mut full = (0u32, 0u32);
    for result in results {
        let d = match result {
            Ok(d) => d,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                continue;
            }
        };
        // The spread's full size: pages at the tallest page's height.
        let (w, h) = d.full;
        let tall = full.1.max(h);
        let at_tall = |w: u32, h: u32| u64::from(w) * u64::from(tall) / u64::from(h.max(1));
        // One line of pixels beside a tall picture is wider than a number holds.
        let wide = at_tall(full.0, full.1) + at_tall(w, h);
        full = (u32::try_from(wide).unwrap_or(u32::MAX), tall);
        decoded.push(d.image);
    }
    if decoded.is_empty() {
        return Err(first_error.unwrap_or_else(|| anyhow::anyhow!("no pages")));
    }
    Ok((rosier_media::book::join_pages(decoded, rtl), full, first_error.is_none()))
}
#[cfg(test)]
mod tests {
    use super::*;

    fn page(full: (u32, u32)) -> anyhow::Result<rosier_media::picture::Decoded> {
        Ok(rosier_media::picture::Decoded {
            image: rosier_media::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] },
            full,
            frames: Vec::new(),
            more: false,
        })
    }

    /// A line of pixels beside a column of them has a size.
    #[test]
    fn a_spread_too_wide_for_its_number_is_as_wide_as_that_holds() {
        let (_, full, whole) = join(vec![page((65535, 1)), page((1, 65537))], false).unwrap();
        assert_eq!((full, whole), ((u32::MAX, 65537), true));
        assert_eq!(join(vec![page((10, 20)), page((30, 40))], false).unwrap().1, (50, 40));
    }

    /// A white 200x300 page with `block` dark, as a file.
    fn page_file(dir: &std::path::Path, name: &str, block: [u32; 4]) -> rosier_media::media::Entry {
        let img = image::RgbImage::from_fn(200, 300, |x, y| {
            let inside = (block[0]..block[2]).contains(&x) && (block[1]..block[3]).contains(&y);
            image::Rgb(if inside { [30, 30, 60] } else { [250, 250, 250] })
        });
        let path = dir.join(name);
        img.save(&path).unwrap();
        rosier_media::media::entry(path.clone(), || path.metadata().ok()).unwrap()
    }

    /// A spread read again to be made sharp has both pages or is left as it is.
    #[test]
    fn half_a_spread_is_not_read_again() {
        let dir = rosier_media::test_dir::TempDir::new("read-pages");
        let whole = page_file(&dir, "a.png", [0, 0, 9, 9]);
        let broken = page_file(&dir, "b.png", [0, 0, 9, 9]);
        let read = |pages: &[rosier_media::media::Entry]| read_pages(pages, false, 600, false);
        assert_eq!(read(&[whole.clone(), broken.clone()]).unwrap().width, 400);
        std::fs::write(&broken.path, b"gone").unwrap();
        assert!(read(&[whole, broken]).is_err());
    }

    /// Cropped, the two pages of a spread stay at one scale. A page with little
    /// on it was drawn larger than the one beside it.
    #[test]
    fn a_cropped_spread_keeps_its_pages_at_one_scale() {
        let dir = rosier_media::test_dir::TempDir::new("crop-spread");
        let left = page_file(&dir, "1.png", [20, 30, 180, 270]);
        let right = page_file(&dir, "2.png", [20, 60, 180, 220]);
        let long = 300;
        assert_eq!(decode_pages(std::slice::from_ref(&right), false, long, true).unwrap().full, (160, 160));
        // Both from 30 to 270, and each without its sides.
        assert_eq!(decode_pages(&[left, right], false, long, true).unwrap().full, (320, 240));
    }

    #[test]
    fn empty_pages_report_no_pages() {
        assert_eq!(decode_pages(&[], false, 256, false).err().unwrap().to_string(), "no pages");
    }

    #[test]
    fn all_failed_pages_report_the_first_error_in_input_order() {
        for errors in [["first", "second"], ["second", "first"]] {
            let results = errors.iter().map(|e| Err(anyhow::anyhow!("{e}"))).collect();
            assert_eq!(join_decoded_pages(results, false, 256).err().unwrap().to_string(), errors[0]);
        }
    }

    #[test]
    fn partial_success_keeps_successful_pages_and_dimension_fold_order() {
        for rtl in [false, true] {
            for fail in [false, true] {
                let mut results = vec![page((1, 2)), page((1, 3)), page((1, 4))];
                if fail {
                    results.insert(0, Err(anyhow::anyhow!("first")));
                    results.insert(2, Err(anyhow::anyhow!("middle")));
                    results.push(Err(anyhow::anyhow!("last")));
                }
                let ready = join_decoded_pages(results, rtl, 256).unwrap();
                // Folding in input order truncates at each new height: 1 -> 2 -> 3.
                // Scaling every page to the final height instead would give 4.
                assert_eq!(ready.full, (3, 4));
                assert_eq!(i32::from(ready.image.size(0).width), 3);
                assert_eq!(ready.long, 256);
                assert!(ready.entry.is_none());
                assert!(!ready.partial);
                assert_eq!(ready.complete, !fail);
            }
        }
    }
}
