//! Krita (.kra) and OpenRaster (.ora) files, shown by the flattened picture
//! they carry.
//!
//! Both are ZIP archives that hold the canvas as `mergedimage.png` beside the
//! layers, which rosier does not draw.

use std::io::Read;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

/// The extensions of the files read here.
pub(crate) const LAYERED: [&str; 2] = ["kra", "ora"];

/// The most the flattened picture may take, still compressed as PNG.
const MERGED_MAX: u64 = 256 << 20;

/// Whether the file at `path` is one of these, by its name.
pub(crate) fn is_layered(path: &Path) -> bool {
    crate::exts::ext_lower(path).is_some_and(|e| LAYERED.contains(&e.as_str()))
}

/// The flattened picture of the file at `path`, as PNG. Only that is read, as
/// the layers may take hundreds of megabytes.
pub(crate) fn merged_in(path: &Path) -> Result<Vec<u8>> {
    let data = merged(path, MERGED_MAX + 1)?;
    ensure!(data.len() as u64 <= MERGED_MAX, "the flattened picture is too large");
    Ok(data)
}

/// The width and height of the canvas of the file at `path`. None when the
/// picture may be turned by its Exif, which its thumbnail then tells.
pub(crate) fn size(path: &Path) -> Option<(u32, u32)> {
    let head = merged(path, 64 << 10).ok()?;
    if head.windows(4).any(|w| w == b"eXIf") {
        return None;
    }
    let be32 = |o: usize| head.get(o..o + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
    be32(16).zip(be32(20)).filter(|_| head[12..16] == *b"IHDR")
}

/// Up to `most` bytes of the flattened picture in the file at `path`. It has to
/// be a PNG, or a file could hold itself.
fn merged(path: &Path, most: u64) -> Result<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path)?))?;
    let picture = zip.by_name("mergedimage.png").context("saved without a flattened picture")?;
    let mut data = Vec::new();
    picture.take(most).read_to_end(&mut data)?;
    ensure!(data.starts_with(b"\x89PNG\r\n\x1a\n"), "the flattened picture is not a PNG");
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::tests::zip_of;

    #[test]
    fn the_flattened_picture_is_read() {
        let dir = crate::test_dir::TempDir::new("layered");
        let png = include_bytes!("../tests/fixtures/still.png");
        let path = dir.join("a.KRA");
        zip_of(&path, &[("mimetype", b"application/x-krita"), ("mergedimage.png", png)]);
        assert!(is_layered(&path));
        assert_eq!(merged_in(&path).unwrap(), png);
        assert_eq!(size(&path), Some((96, 64)));
    }

    #[test]
    fn a_file_without_one_says_so() {
        let dir = crate::test_dir::TempDir::new("layered-none");
        let path = dir.join("a.ora");
        zip_of(&path, &[("mimetype", b"image/openraster"), ("data/layer0.png", b"x")]);
        assert_eq!(merged_in(&path).unwrap_err().to_string(), "saved without a flattened picture");
        assert_eq!(size(&path), None);
        std::fs::write(&path, b"not a ZIP").unwrap();
        assert!(merged_in(&path).is_err());
        zip_of(&path, &[("mergedimage.png", b"\x89PNG\r\n\x1a\ncut")]);
        assert_eq!(size(&path), None);
        zip_of(&path, &[("mergedimage.png", &std::fs::read(&path).unwrap())]);
        assert_eq!(merged_in(&path).unwrap_err().to_string(), "the flattened picture is not a PNG");
    }
}
