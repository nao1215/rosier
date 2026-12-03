#![no_main]
// Photoshop files: the flattened picture rosier reads itself.
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = rosier_fuzz::formats::decode_psd(data);
});
