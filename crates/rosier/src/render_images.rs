//! Conversion to renderer images and release of uploaded images.

use crate::app::Rosier;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::RenderImage;

use rosier_media::pixels::Bgra;

/// An image for the renderer, which keeps what it drew until it is told to let go. That happens by
/// itself once the last holder drops the image.
#[derive(Clone)]
pub struct Drawable(Arc<Held>);

struct Held {
    image: Arc<RenderImage>,
    /// It was given to the renderer. One that never was is freed at once.
    drawn: AtomicBool,
}

impl Drawable {
    pub fn new(image: RenderImage) -> Self {
        Self(Arc::new(Held { image: Arc::new(image), drawn: AtomicBool::new(false) }))
    }

    /// Tells whether it is still held.
    #[cfg(test)]
    pub fn watch(&self) -> std::sync::Weak<RenderImage> {
        Arc::downgrade(&self.0.image)
    }

    /// The image, to be drawn.
    pub fn draw(&self) -> Arc<RenderImage> {
        self.0.drawn.store(true, Ordering::Relaxed);
        self.0.image.clone()
    }
}

impl std::ops::Deref for Drawable {
    type Target = RenderImage;

    fn deref(&self) -> &RenderImage {
        &self.0.image
    }
}

impl From<Drawable> for gpui::ImageSource {
    fn from(image: Drawable) -> Self {
        image.draw().into()
    }
}

type LetGo = (async_channel::Sender<Arc<RenderImage>>, async_channel::Receiver<Arc<RenderImage>>);

/// The images let go of, some of them by work in the background. Each test has its own, which is
/// gone as its thread ends.
fn let_go() -> Option<LetGo> {
    #[cfg(not(test))]
    {
        static LET_GO: std::sync::LazyLock<LetGo> = std::sync::LazyLock::new(async_channel::unbounded);
        Some(LET_GO.clone())
    }
    #[cfg(test)]
    {
        thread_local! { static LET_GO: LetGo = async_channel::unbounded(); }
        LET_GO.try_with(Clone::clone).ok()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        #[cfg(test)]
        let _ = DROPPED_IMAGES.try_with(|dropped| dropped.borrow_mut().push(self.image.id));
        if *self.drawn.get_mut()
            && let Some((to_renderer, _)) = let_go()
        {
            let _ = to_renderer.try_send(self.image.clone());
        }
    }
}

/// Hands the images let go of back to the renderer from now on, right after what let go of them.
pub(crate) fn give_back(cx: &mut gpui::Context<Rosier>) {
    let Some((_, gone)) = let_go() else { return };
    crate::jobs::steps(cx, async move |this, cx| {
        while let Ok(first) = gone.recv().await {
            let mut images = vec![first];
            images.extend(std::iter::from_fn(|| gone.try_recv().ok()));
            if this.update(cx, |_, cx| drop_images(images, cx)).is_err() {
                return;
            }
        }
    });
}

pub(crate) fn to_render_image(b: Bgra) -> Option<Drawable> {
    let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
    Some(Drawable::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

/// Width and height in pixels of `image`, at least one each way to divide by.
pub(crate) fn size_of(image: &RenderImage) -> (f32, f32) {
    let size = image.size(0);
    (i32::from(size.width).max(1) as f32, i32::from(size.height).max(1) as f32)
}

/// A decoded picture for the renderer, as one frame, or every frame of an
/// animation with its delay (gpui plays those by itself).
fn render_decoded(d: rosier_media::picture::Decoded) -> Option<Drawable> {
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
    Some(Drawable::new(RenderImage::new(frames)))
}

/// The most memory in bytes the frames of a small animation take once enlarged.
const ROOMY_FRAMES: usize = 64 << 20;

/// `render_decoded` for a picture shown at `long` on its longer side (see
/// `resize::roomy`). A long animation is left as it is, as all its frames
/// are kept.
pub(crate) fn render_shown(mut d: rosier_media::picture::Decoded, long: u32) -> Option<Drawable> {
    if d.frames.is_empty() {
        d.image = rosier_media::resize::roomy(d.image, d.full, long);
    } else {
        let times = rosier_media::resize::room((d.image.width, d.image.height), d.full, long) as usize;
        let bytes: usize = d.frames.iter().map(|(b, _)| b.pixels.len()).sum();
        if times > 1 && bytes.saturating_mul(times * times) <= ROOMY_FRAMES {
            let larger = |(b, delay)| (rosier_media::resize::roomy(b, d.full, long), delay);
            d.frames = d.frames.into_iter().map(larger).collect();
        }
    }
    render_decoded(d)
}

/// The first frame of `image` with the turn `by` (see `turn`).
pub(crate) fn turned(image: &RenderImage, by: u8) -> Option<Drawable> {
    let (w, h) = size_of(image);
    to_render_image(rosier_media::turn::turned(image.as_bytes(0)?, (w as u32, h as u32), by))
}

/// The first frame of `image` blurred as the thumbnails are (see `Settings::blur`).
pub(crate) fn blurred(image: &RenderImage, side: u32) -> Option<Drawable> {
    let (w, h) = size_of(image);
    let (width, height) = (w as u32, h as u32);
    let sharp = Bgra { width, height, pixels: image.as_bytes(0)?.to_vec() };
    to_render_image(rosier_media::glass::blurred(&sharp, side, (width, height)))
}

#[cfg(test)]
thread_local! {
    pub(crate) static DROPPED_IMAGES: std::cell::RefCell<Vec<gpui::ImageId>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn drop_images(images: Vec<Arc<RenderImage>>, cx: &mut gpui::App) {
    if images.is_empty() {
        return;
    }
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
            let Some(main) = main_window(cx) else { return release(&pending, None, cx) };
            let mut scheduled = false;
            // A video in picture in picture goes on while the main window is minimized. Its
            // frames were kept for five seconds each.
            let asleep = main_sleeps();
            for window in cx.windows().into_iter().filter(|w| asleep || *w == main) {
                let (is_main, pending) = (window == main, pending.clone());
                let after = window.update(cx, |_, window, _| {
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            if is_main || main_sleeps() {
                                release(&pending, Some(window), cx);
                            }
                        });
                    });
                });
                scheduled |= is_main && after.is_ok();
            }
            if !scheduled {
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

thread_local! {
    /// When the main window was last drawn.
    static MAIN_DRAWN: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The main window counts as minimized, though the test draws it.
    pub(crate) static MINIMIZED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Notes that the main window is drawn now.
pub(crate) fn main_drawn() {
    MAIN_DRAWN.set(Some(std::time::Instant::now()));
}

/// Whether the main window is not drawn at all, as one that is minimized or covered.
fn main_sleeps() -> bool {
    #[cfg(test)]
    if MINIMIZED.get() {
        return true;
    }
    MAIN_DRAWN.get().is_none_or(|at| at.elapsed() > std::time::Duration::from_millis(500))
}

/// How long images wait for the frames above before they are let go anyway.
const RELEASE_ANYWAY: std::time::Duration = std::time::Duration::from_secs(5);

/// The window that shows the library and panes (not the picture-in-picture
/// one), or any window if it is gone.
fn main_window(cx: &gpui::App) -> Option<gpui::AnyWindowHandle> {
    let windows = cx.windows();
    windows.iter().copied().find(|w| w.downcast::<Rosier>().is_some()).or_else(|| windows.first().copied())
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

/// The longer side of `image`, in pixels.
pub(crate) fn image_long(image: &RenderImage) -> u32 {
    let size = image.size(0);
    i32::from(size.width).max(i32::from(size.height)).max(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The renderer is told of an image it drew once the last holder lets go of it, and never of
    /// one it did not draw. That one is freed at once.
    #[test]
    fn an_image_goes_back_once_if_it_was_drawn() {
        let image = || Drawable::new(RenderImage::new(vec![image::Frame::new(image::RgbaImage::new(1, 1))]));
        let (_, gone) = let_go().unwrap();
        let (drawn, unseen) = (image(), image());
        let (of_drawn, left) = (drawn.id, unseen.watch());
        drop(drawn.draw());
        let other = drawn.clone();
        drop((drawn, unseen));
        assert!(gone.try_recv().is_err() && left.upgrade().is_none());
        drop(other);
        assert_eq!(gone.try_recv().map(|image| image.id), Ok(of_drawn));
        assert!(gone.try_recv().is_err());
    }

    /// A small animation gets the same room for its edges as a picture. A long
    /// one is left, as all its frames stay in memory.
    #[test]
    fn a_small_animation_is_enlarged_unless_it_is_long() {
        let frame = || rosier_media::pixels::Bgra { width: 100, height: 50, pixels: vec![9; 20_000] };
        for (frames, width) in [(3, 1000), (400, 100)] {
            let d = rosier_media::picture::Decoded {
                image: frame(),
                full: (100, 50),
                frames: (0..frames).map(|_| (frame(), std::time::Duration::from_millis(50))).collect(),
                more: false,
            };
            let image = render_shown(d, 2000).unwrap();
            assert_eq!(image.frame_count(), frames);
            assert_eq!(i32::from(image.size(0).width), width, "{frames} frames");
        }
    }
}
