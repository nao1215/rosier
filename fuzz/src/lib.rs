//! rosier's byte parsers, built from the app's own source files for fuzzing.

/// Stand-in for `crate::turbo` (which links libjpeg-turbo): only the pixel
/// buffer type the parsers return.
pub mod turbo {
    pub struct Bgra {
        pub width: u32,
        pub height: u32,
        pub pixels: Vec<u8>,
    }
}

#[path = "../../src/formats.rs"]
pub mod formats;

#[path = "../../src/icc.rs"]
pub mod icc;
