// What rosier does itself with a picture's bytes: animations, large PNGs
// and TIFFs shrunk while they are read, the way up, JPEG XL, and margins.
#![no_main]
use rosier_fuzz::{anim, crop, jxl, orient, pngfast, pngscale, tiffrows};

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let _ = orient::jpeg_orientation(data);
    let _ = orient::webp_orientation(data);
    let _ = orient::app1_orientation(data);
    let _ = jxl::is_animated(data);
    let _ = jxl::upright_size(data);
    if jxl::is_jxl(data) {
        if let Ok(picture) = jxl::decode(data, 1, 4 << 20) {
            assert_eq!(picture.pixels.len(), picture.width as usize * picture.height as usize * 4);
        }
        return;
    }
    // The quick PNG reader against the png crate, where both read it.
    let whole = pngfast::read(data, 4 << 20);
    let mut rows = 0;
    if whole.is_some() {
        assert!(pngfast::each_row(data, |_| rows += 1).is_some());
    }
    if let Some(raw) = whole {
        let quick = raw.into_bgra();
        assert_eq!(rows, quick.height);
        if let Ok(whole) = image::load_from_memory_with_format(data, image::ImageFormat::Png) {
            let whole = whole.into_rgba8();
            assert!(quick.pixels.iter().eq(whole.pixels().flat_map(|p| [&p[2], &p[1], &p[0], &p[3]])));
        }
    }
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
    let rows = tiffrows::Rows::open(std::io::Cursor::new(data)).and_then(|mut rows| rows.shrunk(64));
    let _ = tiffrows::whole(data, 8 << 20);
    let small = [shrunk, rows].into_iter().flatten().filter_map(Result::ok);
    let mut pages: Vec<_> = first.into_iter().flatten().chain(small).collect();
    for (picture, _) in &pages {
        assert_eq!(picture.pixels.len(), picture.width as usize * picture.height as usize * 4);
    }
    // The pages of one view are cut together.
    crop::trim(&mut pages.iter_mut().map(|(b, full)| (b, full)).collect::<Vec<_>>());
    for (picture, _) in &pages {
        assert_eq!(picture.pixels.len(), picture.width as usize * picture.height as usize * 4);
    }
});
