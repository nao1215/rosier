#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Some(heif) = rosier_fuzz::heif::read_from(&mut std::io::Cursor::new(data)) {
        let _ = heif.plan(true, 1920);
        let _ = heif.plan(false, 640);
    }
});
