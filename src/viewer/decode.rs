//! Synchronous pixel preparation for the viewer.

use crate::pane::Ready;
use crate::render_images::{render_decoded, to_render_image};
use crate::{glass, thumb};

/// Decodes entry `i` for the viewer, with its glass strip.
/// An animation comes as its first frame (`partial`); `show_ready` decodes
/// the rest.
pub(crate) fn decode_ready(e: &crate::media::Entry, i: usize, long: u32) -> anyhow::Result<Ready> {
    let d = thumb::decode_first(e, long)?;
    let strip = glass::strip(&d.image);
    let (full, partial) = (d.full, d.more);
    let image = render_decoded(d).ok_or_else(|| anyhow::anyhow!("cannot draw the picture"))?;
    Ok(Ready {
        entry: i,
        long,
        image,
        strip,
        full,
        partial,
        #[cfg(feature = "devtools")]
        complete: true,
    })
}

/// Decodes the pages of a book view and puts them side by side, each
/// without its margins when `crop`.
pub(crate) fn decode_pages(pages: &[crate::media::Entry], rtl: bool, long: u32, crop: bool) -> anyhow::Result<Ready> {
    use rayon::prelude::*;
    // The pages of a spread decode side by side. A page that cannot be
    // read leaves the other shown; only when none can is it an error.
    let results = pages
        .par_iter()
        .map(|e| {
            let mut d = thumb::decode_image(e, long)?;
            if crop {
                let image =
                    std::mem::replace(&mut d.image, crate::pixels::Bgra { width: 0, height: 0, pixels: Vec::new() });
                (d.image, d.full) = crate::crop::trim(image, d.full);
            }
            Ok(d)
        })
        .collect::<Vec<_>>();
    join_decoded_pages(results, rtl, long)
}

fn join_decoded_pages(results: Vec<anyhow::Result<thumb::Decoded>>, rtl: bool, long: u32) -> anyhow::Result<Ready> {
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
        full = (
            (u64::from(full.0) * u64::from(tall) / u64::from(full.1.max(1))) as u32
                + (u64::from(w) * u64::from(tall) / u64::from(h.max(1))) as u32,
            tall,
        );
        decoded.push(d.image);
    }
    if decoded.is_empty() {
        return Err(first_error.unwrap_or_else(|| anyhow::anyhow!("no pages")));
    }
    let image = crate::book::join_pages(decoded, rtl);
    let strip = glass::strip(&image);
    let image = to_render_image(image).ok_or_else(|| anyhow::anyhow!("cannot draw the pages"))?;
    Ok(Ready {
        entry: usize::MAX,
        long,
        image,
        strip,
        full,
        partial: false,
        #[cfg(feature = "devtools")]
        complete: first_error.is_none(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    fn page(full: (u32, u32)) -> anyhow::Result<thumb::Decoded> {
        Ok(thumb::Decoded {
            image: crate::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] },
            full,
            frames: Vec::new(),
            more: false,
        })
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
                assert_eq!(ready.entry, usize::MAX);
                assert!(!ready.partial);
                #[cfg(feature = "devtools")]
                assert_eq!(ready.complete, !fail);
            }
        }
    }
}
