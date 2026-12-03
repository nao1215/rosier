#![no_main]
// ICC profiles found in JPEG APP2 segments and WebP chunks.
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = rosier_fuzz::icc::embedded(data);
});
