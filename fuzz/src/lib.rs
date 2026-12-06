//! rosier's byte parsers, built from the app's own source files for fuzzing.

#[path = "../../src/meta.rs"]
pub mod meta;

#[path = "../../src/pixels.rs"]
pub mod pixels;

/// Stand-in for `crate::turbo` (which links libjpeg-turbo): only the pixel
/// buffer type the parsers return.
pub mod turbo {
    pub use crate::pixels::Bgra;
}

#[path = "../../src/formats.rs"]
pub mod formats;

#[path = "../../src/icc.rs"]
pub mod icc;

#[path = "../../src/heif.rs"]
pub mod heif;
