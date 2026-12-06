//! Conversion to renderer images and release of uploaded images.

use std::sync::Arc;

use gpui::RenderImage;

use crate::{thumb, turbo::Bgra};

pub(crate) fn to_render_image(b: Bgra) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// A decoded picture for the renderer: one frame, or every frame of an
/// animation with its delay (gpui plays those by itself).
pub(crate) fn render_decoded(d: thumb::Decoded) -> Option<Arc<RenderImage>> {
    if d.frames.is_empty() {
        return to_render_image(d.image);
    }
    let frames = d
        .frames
        .into_iter()
        .map(|(b, delay)| {
            let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
            Some(image::Frame::from_parts(buf, 0, 0, image::Delay::from_saturating_duration(delay)))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Arc::new(RenderImage::new(frames)))
}

/// Puts `new` in `slot` and hands the image it replaces back to the renderer.
pub(crate) fn swap_image(slot: &mut Option<Arc<RenderImage>>, new: Arc<RenderImage>, cx: &mut gpui::App) {
    clear_image(slot.replace(new), cx);
}

#[cfg(test)]
thread_local! {
    pub(crate) static DROPPED_IMAGES: std::cell::RefCell<Vec<gpui::ImageId>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn drop_images(images: Vec<Arc<RenderImage>>, cx: &mut gpui::App) {
    // During an event the active window is outside App's window map.
    // Wait until it is back so its atlas is freed along with the others.
    cx.defer(move |cx| {
        for image in images {
            #[cfg(test)]
            DROPPED_IMAGES.with_borrow_mut(|v| v.push(image.id));
            cx.drop_image(image, None);
        }
    });
}

/// Releases an image taken from a slot; tuple slots extract their image at
/// the call site so ownership stays explicit.
pub(crate) fn clear_image(image: Option<Arc<RenderImage>>, cx: &mut gpui::App) {
    if let Some(image) = image {
        drop_images(vec![image], cx);
    }
}
