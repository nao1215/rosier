#![no_main]
// Camera RAW files: the TIFF walk that finds the embedded JPEG preview.
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = rosier_fuzz::formats::raw_preview(data);
});
