// The Exif block of a JPEG, PNG or WebP, and the fields in it.
#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = rosier_fuzz::exif(data);
});
