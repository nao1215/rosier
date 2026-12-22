// What rosier does itself with a picture's bytes: animations, large PNGs
// shrunk while they are read, the way up, animated JPEG XL, and margins.
#![no_main]
use rosier_fuzz::{anim, crop, jxl, orient, pngscale};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = orient::jpeg_orientation(data);
    let _ = orient::webp_orientation(data);
    let _ = orient::app1_orientation(data);
    let _ = jxl::is_animated(data);
    // The size a file claims decides the memory; these are the small ones.
    let small = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()
        .and_then(|r| r.into_dimensions().ok())
        .is_some_and(|(w, h)| u64::from(w) * u64::from(h) <= 1 << 20);
    if !small {
        return;
    }
    let _ = anim::decode(data, 256);
    let first = anim::first(data, 256);
    let shrunk = pngscale::decode(data, 64);
    for (picture, full) in first.into_iter().flatten().chain(shrunk.and_then(Result::ok)) {
        assert_eq!(picture.pixels.len(), picture.width as usize * picture.height as usize * 4);
        let (trimmed, _) = crop::trim(picture, full);
        assert_eq!(trimmed.pixels.len(), trimmed.width as usize * trimmed.height as usize * 4);
    }
});
