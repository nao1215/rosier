//! Conversion to renderer images and release of uploaded images.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::RenderImage;

use crate::{pixels::Bgra, thumb};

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

/// `render_decoded` for a picture shown at `long` on its longer side (see
/// `resize::roomy`).
pub(crate) fn render_shown(mut d: thumb::Decoded, long: u32) -> Option<Arc<RenderImage>> {
    if d.frames.is_empty() {
        d.image = crate::resize::roomy(d.image, d.full, long);
    }
    render_decoded(d)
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
    if images.is_empty() {
        return;
    }
    #[cfg(test)]
    DROPPED_IMAGES.with_borrow_mut(|v| v.extend(images.iter().map(|i| i.id)));
    // gpui also draws without presenting (before dispatching a key, and
    // while flushing effects), and an atlas texture such a draw creates is
    // uploaded only by the next present. Freeing every image in it before
    // then made that present panic on Linux ("called `Option::unwrap()` on
    // a `None` value"; paging fast through a big grid did it). So the
    // images are let go only once a frame has been presented after they
    // were released: at the start of the frame after next. No frame is
    // forced for it (that changed when clicks landed); a timer lets go
    // anyway if no frame comes (a hidden window draws nothing).
    let pending = Rc::new(RefCell::new(Some(images)));
    // During an event the active window is outside App's window map. Wait
    // until it is back, so it can be updated and its atlas freed too.
    cx.defer({
        let pending = pending.clone();
        move |cx| {
            let Some(window) = main_window(cx) else { return release(&pending, None, cx) };
            let later = pending.clone();
            let scheduled = window.update(cx, |_, window, _| {
                let pending = later;
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, cx| release(&pending, Some(window), cx));
                });
            });
            if scheduled.is_err() {
                release(&pending, None, cx);
            }
        }
    });
    cx.spawn(async move |cx| {
        cx.background_executor().timer(RELEASE_ANYWAY).await;
        cx.update(|cx| release(&pending, None, cx));
    })
    .detach();
}

/// How long images wait for the frames above before they are let go anyway.
const RELEASE_ANYWAY: std::time::Duration = std::time::Duration::from_secs(5);

/// The window that shows the library and panes (not the picture-in-picture
/// one), or any window if it is gone.
fn main_window(cx: &gpui::App) -> Option<gpui::AnyWindowHandle> {
    let windows = cx.windows();
    windows.iter().copied().find(|w| w.downcast::<crate::app::Rosier>().is_some()).or_else(|| windows.first().copied())
}

/// Frees the images in `pending` in every window, the first time it is called.
fn release(
    pending: &Rc<RefCell<Option<Vec<Arc<RenderImage>>>>>,
    window: Option<&mut gpui::Window>,
    cx: &mut gpui::App,
) {
    let Some(images) = pending.borrow_mut().take() else { return };
    let mut window = window;
    for image in images {
        cx.drop_image(image, window.as_deref_mut());
    }
}

/// Releases an image taken from a slot; tuple slots extract their image at
/// the call site so ownership stays explicit.
pub(crate) fn clear_image(image: Option<Arc<RenderImage>>, cx: &mut gpui::App) {
    if let Some(image) = image {
        drop_images(vec![image], cx);
    }
}

/// The longer side of `image`, in pixels.
pub(crate) fn image_long(image: &RenderImage) -> u32 {
    let size = image.size(0);
    i32::from(size.width).max(i32::from(size.height)).max(0) as u32
}
