//! rosier's byte parsers, built from the app's own source files for fuzzing.

#![allow(dead_code)]

#[path = "../../crates/rosier-media/src/bytes.rs"]
pub mod bytes;

#[path = "../../crates/rosier-media/src/meta.rs"]
pub mod meta;

#[path = "../../crates/rosier-media/src/pixels.rs"]
pub mod pixels;

#[path = "../../crates/rosier-media/src/formats.rs"]
pub mod formats;

#[path = "../../crates/rosier-media/src/icc.rs"]
pub mod icc;

#[path = "../../crates/rosier-media/src/heif.rs"]
pub mod heif;

#[path = "../../crates/rosier-media/src/anim.rs"]
pub mod anim;

#[path = "../../crates/rosier-media/src/crop.rs"]
pub mod crop;

#[path = "../../crates/rosier-media/src/exif_block.rs"]
pub mod exif_block;

#[path = "../../crates/rosier-media/src/jxl.rs"]
pub mod jxl;

#[path = "../../crates/rosier-media/src/linear.rs"]
pub mod linear;

#[path = "../../crates/rosier-media/src/orient.rs"]
pub mod orient;

#[path = "../../crates/rosier-media/src/pngfast.rs"]
pub mod pngfast;

#[path = "../../crates/rosier-media/src/pngscale.rs"]
pub mod pngscale;

#[path = "../../crates/rosier/src/query.rs"]
pub mod query;

#[path = "../../crates/rosier-media/src/resize.rs"]
pub mod resize;

#[path = "../../crates/rosier-media/src/tiffrows.rs"]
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
