//! Reads pictures, videos and books, and works on their pixels.
//!
//! It knows no window and no library. Rosier draws with it, and another program for pictures
//! can use it too.

#![cfg_attr(
    all(feature = "testing", not(test)),
    allow(
        dead_code,
        unused_imports,
        clippy::wildcard_imports,
        reason = "the tests of rosier use some of what those here have"
    )
)]
#![cfg_attr(
    any(test, feature = "testing"),
    allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        reason = "with that feature, what makes files for the tests of rosier is here too. CI checks without it"
    )
)]

pub mod ai_meta;
pub mod anim;
pub mod archive;
pub mod artcnn;
pub mod book;
pub mod by_path;
pub mod bytes;
pub mod camera;
mod clip_text;
pub mod comic_info;
pub mod contents;
pub mod crop;
pub mod decoder;
pub mod exif_block;
pub mod exts;
pub mod files;
pub mod formats;
pub mod glass;
pub mod heif;
pub mod icc;
mod jpeg_parts;
pub mod jxl;
pub mod layered;
pub mod linear;
pub mod loose_page;
pub mod media;
pub mod memory;
pub mod meta;
pub mod motion;
pub mod mpv;
pub mod orient;
pub mod picture;
pub mod pixels;
pub mod pngfast;
pub mod pngscale;
pub mod rarset;
pub mod resize;
mod solid;
pub mod sphere;
pub mod tiffrows;
pub mod tones;
pub mod turbo;
pub mod turn;
pub mod video;
#[cfg(feature = "devtools")]
pub mod vtrace;
mod xml;

#[cfg(any(test, feature = "testing"))]
pub mod test_dir;
#[cfg(any(test, feature = "testing"))]
pub mod test_tiff;
