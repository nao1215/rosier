//! rosier's byte parsers, built from the app's own source files for fuzzing.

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
