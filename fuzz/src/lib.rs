//! rosier's byte parsers, built from the app's own source files for fuzzing.

#![allow(dead_code)]

#[path = "../../src/bytes.rs"]
pub mod bytes;

#[path = "../../src/meta.rs"]
pub mod meta;

#[path = "../../src/pixels.rs"]
pub mod pixels;

#[path = "../../src/formats.rs"]
pub mod formats;

#[path = "../../src/icc.rs"]
pub mod icc;

#[path = "../../src/heif.rs"]
pub mod heif;

#[path = "../../src/anim.rs"]
pub mod anim;

#[path = "../../src/crop.rs"]
pub mod crop;

#[path = "../../src/exif_block.rs"]
pub mod exif_block;

#[path = "../../src/jxl.rs"]
pub mod jxl;

#[path = "../../src/linear.rs"]
pub mod linear;

#[path = "../../src/orient.rs"]
pub mod orient;

#[path = "../../src/pngfast.rs"]
pub mod pngfast;

#[path = "../../src/pngscale.rs"]
pub mod pngscale;

#[path = "../../src/query.rs"]
pub mod query;

#[path = "../../src/resize.rs"]
pub mod resize;

#[path = "../../src/tiffrows.rs"]
pub mod tiffrows;

/// The Exif block of `data`, found as the app finds it, and read.
pub fn exif(data: &[u8]) -> Option<usize> {
    let mut r = std::io::Cursor::new(data);
    let block = if data.starts_with(&[0xFF, 0xD8]) {
        exif_block::jpeg_exif(&mut r)?
    } else {
        exif_block::chunked_exif(&mut r)??
    };
    let mut reader = exif::Reader::new();
    reader.continue_on_error(true);
    let read = reader.read_raw(block);
    read.or_else(|e| e.distill_partial_result(|_| {})).ok().map(|e| e.fields().count())
}
