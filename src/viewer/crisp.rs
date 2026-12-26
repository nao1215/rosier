//! Pictures smaller than they are shown, enlarged sharper than the GPU does it
//! as it draws.
//!
//! The picture shows as ever, and the sharp one takes its place when it is
//! ready. The one before stays, so turned off nothing has changed. Those decoded
//! ahead are made next, so that a page turned to is sharp from the start.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use gpui::{Context, ImageId, RenderImage};

use crate::app::Rosier;
use crate::media::Entry;
use crate::pixels::Bgra;
use crate::render_images::{drop_images, to_render_image};

/// A picture shown this many times its size is worth it.
const FROM: f32 = 1.05;
/// The most pixels it is made of, 160 MB of them.
const MOST: u64 = 40_000_000;
/// The most pixels the network doubles. More are enlarged without it.
const MOST_LINES: u64 = 4_000_000;

/// The sharp picture made for another one.
pub(crate) struct Crisp {
    of: ImageId,
    size: (u32, u32),
    /// With the network for the lines of comics.
    lines: bool,
    /// None when it could not be made, which is not tried again.
    pub(crate) image: Option<Arc<RenderImage>>,
}

impl Crisp {
    /// Whether it does for `want`. A little larger or smaller is not made anew.
    fn is_for(&self, want: &Want) -> bool {
        let near = |a: u32, b: u32| a.abs_diff(b) * 50 <= b;
        self.of == want.of.id
            && self.lines == want.lines
            && near(self.size.0, want.size.0)
            && near(self.size.1, want.size.1)
    }
}

/// The one being made.
pub(crate) struct Making {
    of: ImageId,
    stop: Arc<AtomicBool>,
}

/// A picture to be made sharp at the size it is shown at.
struct Want {
    of: Arc<RenderImage>,
    size: (u32, u32),
    lines: bool,
    /// What to read again, for a small picture that was enlarged already to
    /// give it room (see `resize::roomy`).
    again: Option<Again>,
}

enum Again {
    Picture(Entry),
    Pages { pages: Vec<Entry>, rtl: bool, crop: bool },
}

fn size_of(image: &RenderImage) -> (f32, f32) {
    let s = image.size(0);
    (i32::from(s.width) as f32, i32::from(s.height) as f32)
}

/// Makes `want` from the pixels on screen, or from the file.
fn make(want: &Want, wanted: &(dyn Fn() -> bool + Sync)) -> anyhow::Result<Option<Bgra>> {
    let long = want.size.0.max(want.size.1);
    let small = match &want.again {
        Some(Again::Picture(e)) => crate::thumb::decode_image(e, long)?.image,
        Some(Again::Pages { pages, rtl, crop }) => super::decode::read_pages(pages, *rtl, long, *crop)?,
        None => {
            let (w, h) = size_of(&want.of);
            let bytes = want.of.as_bytes(0).ok_or_else(|| anyhow::anyhow!("no picture"))?;
            Bgra { width: w as u32, height: h as u32, pixels: bytes.to_vec() }
        }
    };
    enlarge(&small, want.size, want.lines, wanted)
}

/// `small` at `size`, with the network for `lines` unless it is too large for
/// that. None once `wanted` says no.
pub(crate) fn enlarge(
    small: &Bgra,
    size: (u32, u32),
    lines: bool,
    wanted: &(dyn Fn() -> bool + Sync),
) -> anyhow::Result<Option<Bgra>> {
    if !lines || u64::from(small.width) * u64::from(small.height) > MOST_LINES {
        return crate::resize::to(small, size).map(Some);
    }
    let smooth = crate::resize::to(small, (small.width * 2, small.height * 2))?;
    let Some(double) = crate::artcnn::double(small, smooth, wanted) else { return Ok(None) };
    if (double.width, double.height) == size {
        return Ok(Some(double));
    }
    crate::resize::to(&double, size).map(Some)
}

impl Rosier {
    /// Whether pane `ix` shows the pages of a book, or a folder in book view.
    /// Any other picture counts as a photo.
    pub(crate) fn reads_pages(&self, ix: usize) -> bool {
        self.panes.get(ix).is_some_and(|p| p.book.is_some() || p.layout.is_some())
    }

    /// The sharp picture for `image` in pane `ix`, or `image` itself.
    pub(crate) fn crisp<'a>(&'a self, ix: usize, image: &'a Arc<RenderImage>) -> &'a Arc<RenderImage> {
        let p = &self.panes[ix];
        // Enlarged by hand, the pixels show as they are.
        if p.enlarged() {
            return image;
        }
        p.crisps.iter().find(|c| c.of == image.id).and_then(|c| c.image.as_ref()).unwrap_or(image)
    }

    /// What pane `ix` shows that is to be made sharp, the most wanted first.
    fn crisp_wants(&self, ix: usize) -> Vec<Want> {
        let p = &self.panes[ix];
        let lines = self.reads_pages(ix);
        let on = if lines { self.settings.sharp_books } else { self.settings.sharp_photos };
        let (_, _, pane_w, _) = p.rect;
        if !on || pane_w <= 0.0 || p.video.is_some() || p.sphere.is_some() || p.error.is_some() || p.enlarged() {
            return Vec::new();
        }
        let px = p.px_size.0 as f32 / pane_w;
        // `of`, whose picture is `full` large, in `w` by `h` pixels of the
        // screen.
        let want = |of: &Arc<RenderImage>, full: (u32, u32), (w, h): (f32, f32), again: Option<Again>| {
            let have = size_of(of);
            let roomy = have.0.max(have.1) > full.0.max(full.1) as f32;
            let own = if roomy { (full.0 as f32, full.1 as f32) } else { have };
            let size = (w.round() as u32, h.round() as u32);
            let larger = w > own.0 * FROM || h > own.1 * FROM;
            let fits = u64::from(size.0) * u64::from(size.1) <= MOST && size.0 > 0 && size.1 > 0;
            (larger && fits && of.frame_count() == 1 && (!roomy || again.is_some())).then(|| Want {
                of: of.clone(),
                size,
                lines,
                again: again.filter(|_| roomy),
            })
        };
        if let Some((_, shown)) = self.strip_visible(ix) {
            let visible: Vec<ImageId> = shown.iter().filter_map(|s| Some(s.4.as_ref()?.id)).collect();
            let mut pages: Vec<_> = p.strip.iter().filter(|s| !s.animated).collect();
            pages.sort_by_key(|s| visible.iter().position(|&v| v == s.image.id).unwrap_or(usize::MAX));
            return pages
                .into_iter()
                .filter_map(|s| {
                    let (w, h) = size_of(&s.image);
                    let scale = s.long as f32 / w.max(h).max(1.0);
                    want(&s.image, s.full, (w * scale, h * scale), None)
                })
                .collect();
        }
        let drawn = |image: &RenderImage, zoom: f32| {
            let (w, h) = size_of(image);
            let base = p.base(w, h);
            (base.2 * zoom * px, base.3 * zoom * px)
        };
        let mut wants = Vec::new();
        if let Some(frame) = p.frame.as_ref().filter(|_| !p.partial) {
            let again = match self.book_view(ix) {
                Some((pages, rtl)) => Some(Again::Pages { pages, rtl, crop: self.crop_margins }),
                None => p.current().and_then(|i| self.lib.entries.get(i)).cloned().map(Again::Picture),
            };
            wants.extend(want(frame, p.full, drawn(frame, p.zoom), again));
        }
        // Those decoded ahead come fitted, unless the view is kept.
        let zoom = if p.lock_view { p.zoom } else { 1.0 };
        let ahead = p.book_ready.iter().map(|(_, r)| r).chain(&p.ready).filter(|r| !r.partial);
        wants.extend(ahead.filter_map(|r| want(&r.image, r.full, drawn(&r.image, zoom), None)));
        wants
    }

    /// Makes the next picture that is to be sharp, one at a time, and lets go of
    /// those no longer shown.
    pub(crate) fn refresh_crisps(&mut self, cx: &mut Context<Self>) {
        let focused = self.focused;
        let mut next: Option<(usize, Want)> = None;
        let mut still_wanted = false;
        for ix in std::iter::once(focused).chain((0..self.panes.len()).filter(|&k| k != focused)) {
            if ix >= self.panes.len() {
                continue;
            }
            let wants = self.crisp_wants(ix);
            let p = &mut self.panes[ix];
            let gone = p.crisps.extract_if(.., |c| !wants.iter().any(|w| w.of.id == c.of));
            let gone: Vec<_> = gone.filter_map(|c| c.image).collect();
            drop_images(gone, cx);
            still_wanted |= self.crisping.as_ref().is_some_and(|m| wants.iter().any(|w| w.of.id == m.of));
            let p = &self.panes[ix];
            let missing = wants.into_iter().find(|w| !p.crisps.iter().any(|c| c.is_for(w)));
            // The picture on screen in any pane before those ahead in another.
            next = next.or(missing.map(|w| (ix, w)));
        }
        if let Some(making) = &self.crisping {
            if !still_wanted {
                making.stop.store(true, Relaxed);
            }
            return;
        }
        let Some((ix, want)) = next else { return };
        let generation = self.panes[ix].generation;
        let stop = Arc::new(AtomicBool::new(false));
        self.crisping = Some(Making { of: want.of.id, stop: stop.clone() });
        #[cfg(test)]
        let gate = self.test_gates.remove("crisp");
        cx.spawn(async move |this, cx| {
            let made = cx.background_executor().spawn(async move {
                let made = make(&want, &|| !stop.load(Relaxed));
                (want, made.map(|b| b.and_then(to_render_image)))
            });
            let (want, made) = made.await;
            #[cfg(test)]
            if let Some(gate) = gate {
                let _ = gate.recv().await;
            }
            let _ = this.update(cx, |this, cx| {
                let stopped = this.crisping.take().is_some_and(|m| m.stop.load(Relaxed));
                let image = made.unwrap_or_else(|e| {
                    log::warn!("a picture was not made sharp: {e:#}");
                    None
                });
                // The pane may have moved, or shows another picture.
                match this.pane_of(generation).filter(|_| !stopped) {
                    Some(ix) => {
                        let crisp = Crisp { of: want.of.id, size: want.size, lines: want.lines, image };
                        let p = &mut this.panes[ix];
                        let old = p.crisps.extract_if(.., |c| c.of == crisp.of).filter_map(|c| c.image).collect();
                        p.crisps.push(crisp);
                        drop_images(old, cx);
                    }
                    None => drop_images(image.into_iter().collect(), cx),
                }
                // Drawn again, which makes the next.
                cx.notify();
            });
        })
        .detach();
    }

    /// Turns the sharp enlarging of photos, or of the pages of books, on or off.
    pub(crate) fn toggle_sharp(&mut self, pages: bool, cx: &mut Context<Self>) {
        let on = if pages { &mut self.settings.sharp_books } else { &mut self.settings.sharp_photos };
        *on ^= true;
        cx.notify();
    }
}
