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
/// The most pixels all of them have at a time, 256 MB of them. Those on screen
/// come before those ahead.
const MOST: u64 = 64_000_000;
/// The most pixels the network doubles. More are enlarged without it. A build
/// that counts what runs for the coverage takes minutes for a page.
const MOST_LINES: u64 = if cfg!(coverage) { 20_000 } else { 4_000_000 };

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
    /// Whether it was made of `image`.
    pub(crate) fn is_of(&self, image: ImageId) -> bool {
        self.of == image
    }

    /// Whether it does for `want`. A little larger or smaller is not made anew.
    fn is_for(&self, want: &Want) -> bool {
        does_for((self.of, self.size, self.lines), want)
    }
}

/// Whether the picture `of` made at `size`, with the network for `lines`, does
/// for `want`.
fn does_for((of, size, lines): (ImageId, (u32, u32), bool), want: &Want) -> bool {
    let near = |a: u32, b: u32| a.abs_diff(b) * 50 <= b;
    of == want.of.id && lines == want.lines && near(size.0, want.size.0) && near(size.1, want.size.1)
}

/// The one being made.
pub(crate) struct Making {
    of: ImageId,
    size: (u32, u32),
    lines: bool,
    stop: Arc<AtomicBool>,
}

/// A picture to be made sharp at the size it is shown at.
struct Want {
    of: Arc<RenderImage>,
    size: (u32, u32),
    lines: bool,
    /// It is not on screen yet.
    ahead: bool,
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
fn enlarge(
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
        if p.enlarged() || !self.sharp_on(ix) {
            return image;
        }
        p.crisps.iter().find(|c| c.of == image.id).and_then(|c| c.image.as_ref()).unwrap_or(image)
    }

    fn sharp_on(&self, ix: usize) -> bool {
        if self.reads_pages(ix) { self.settings.sharp_books } else { self.settings.sharp_photos }
    }

    /// What pane `ix` shows that is to be made sharp, the most wanted first.
    fn crisp_wants(&self, ix: usize) -> Vec<Want> {
        let p = &self.panes[ix];
        let (lines, on) = (self.reads_pages(ix), self.sharp_on(ix));
        let (_, _, pane_w, _) = p.rect;
        if !on || pane_w <= 0.0 || p.video.is_some() || p.sphere.is_some() || p.error.is_some() || p.enlarged() {
            return Vec::new();
        }
        let px = p.px_size.0 as f32 / pane_w;
        // `of`, whose picture is `full` large, in `w` by `h` pixels of the
        // screen.
        let want = |of: &Arc<RenderImage>, full: (u32, u32), (w, h): (f32, f32), ahead: bool, again: Option<Again>| {
            let have = size_of(of);
            let roomy = have.0.max(have.1) > full.0.max(full.1) as f32;
            let own = if roomy { (full.0 as f32, full.1 as f32) } else { have };
            let size = (w.round() as u32, h.round() as u32);
            let larger = w > own.0 * FROM || h > own.1 * FROM;
            // GPUs refuse larger ones.
            let fits = [size.0, size.1].iter().all(|v| (1..=crate::pane::WHOLE_MAX).contains(v));
            (larger && fits && of.frame_count() == 1 && (!roomy || again.is_some())).then(|| Want {
                of: of.clone(),
                size,
                lines,
                ahead,
                again: again.filter(|_| roomy),
            })
        };
        if let Some((_, visible)) = self.strip_pages(ix) {
            // As wide as they are drawn now, and as many again further down.
            let visible: Vec<(usize, bool)> = visible.into_iter().map(|(_, k)| (k, false)).collect();
            let below = visible.last().map_or(0, |v| v.0 + 1);
            let further = (below..below + visible.len().max(2)).map(|k| (k, true));
            let Some((_, _, _, pw)) = self.strip_rows(ix) else { return Vec::new() };
            return visible
                .iter()
                .copied()
                .chain(further)
                .filter_map(|(k, ahead)| {
                    let entry = self.strip_entry(ix, k)?;
                    let page = p.strip.iter().find(|s| s.path == entry.path && !s.animated)?;
                    let w = self.strip_width(ix, k, pw);
                    let size = (w * px, self.strip_height(ix, k, w) * px);
                    want(&page.image, page.full, size, ahead, Some(Again::Picture(entry)))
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
            // The picture before stays while the next is read, whose file is
            // another one.
            let again = match self.book_view(ix) {
                _ if p.shown_gen != p.generation => None,
                Some((pages, rtl)) => Some(Again::Pages { pages, rtl, crop: self.crop_margins }),
                None => p.current().and_then(|i| self.lib.entries.get(i)).cloned().map(Again::Picture),
            };
            wants.extend(want(frame, p.full, drawn(frame, p.zoom), false, again));
        }
        // Those decoded ahead come fitted. In a view that is kept, or at their
        // own size, how large each will be is not known yet.
        if !p.lock_view && p.fit != crate::pane::Fit::Actual {
            let again = |r: &crate::pane::Ready| self.lib.entries.get(r.entry).cloned().map(Again::Picture);
            let views = p.book_ready.iter().map(|(_, r)| (r, None));
            let ahead = views.chain(p.ready.iter().rev().map(|r| (r, again(r)))).filter(|(r, _)| !r.partial);
            wants.extend(ahead.filter_map(|(r, again)| want(&r.image, r.full, drawn(&r.image, 1.0), true, again)));
        }
        wants
    }

    /// Makes the next picture that is to be sharp, one at a time, and lets go of
    /// those no longer shown.
    pub(crate) fn refresh_crisps(&mut self, cx: &mut Context<Self>) {
        let focused = self.focused;
        let order = std::iter::once(focused).chain((0..self.panes.len()).filter(|&k| k != focused));
        let order = order.filter(|&ix| ix < self.panes.len());
        let mut wants: Vec<(usize, Want)> =
            order.flat_map(|ix| self.crisp_wants(ix).into_iter().map(move |w| (ix, w))).collect();
        // What is on screen in any pane before what is ahead in another.
        wants.sort_by_key(|(_, w)| w.ahead);
        let pixels_of = |size: (u32, u32)| u64::from(size.0) * u64::from(size.1);
        // Those on their way out stay as they are until they have gone. They
        // count too.
        let wanted: Vec<ImageId> = wants.iter().map(|(_, w)| w.of.id).collect();
        let leaving = |p: &crate::pane::Pane, of: ImageId| {
            // The one on screen while the next is read, or looked at closely.
            // Shown no larger than it is, it is itself again.
            let stays = p.shown_gen != p.generation || p.enlarged();
            let shown = stays && p.frame.as_ref().is_some_and(|f| f.id == of)
                || p.fade_from.as_ref().is_some_and(|f| f.0.id == of);
            shown && !wanted.contains(&of)
        };
        let kept = self.panes.iter().flat_map(|p| p.crisps.iter().filter(|c| leaving(p, c.of)));
        let mut pixels: u64 = kept.map(|c| pixels_of(c.size)).sum();
        wants.retain(|(_, w)| {
            // The one there, until another takes its place.
            let there = self.panes.iter().flat_map(|p| &p.crisps).filter(|c| c.of == w.of.id);
            let more = there.map(|c| pixels_of(c.size)).fold(pixels_of(w.size), u64::max);
            let fits = pixels + more <= MOST;
            pixels += if fits { more } else { 0 };
            fits
        });
        let mut again = false;
        for ix in 0..self.panes.len() {
            let on = self.sharp_on(ix);
            let p = &mut self.panes[ix];
            let stays: Vec<bool> = p.crisps.iter().map(|c| on && leaving(p, c.of)).collect();
            let mut stays = stays.into_iter();
            let gone = p.crisps.extract_if(.., |c| {
                let wanted = wants.iter().any(|(k, w)| *k == ix && w.of.id == c.of);
                !(stays.next().unwrap_or(false) || on && wanted)
            });
            let gone: Vec<_> = gone.filter_map(|c| c.image).collect();
            // This frame was laid out with them.
            again |= !gone.is_empty();
            drop_images(gone, cx);
        }
        if again {
            let view = cx.entity();
            cx.defer(move |cx| view.update(cx, |_, cx| cx.notify()));
        }
        if let Some(making) = &self.crisping {
            // At another size it is made anew, not first at the one before.
            if !wants.iter().any(|(_, w)| does_for((making.of, making.size, making.lines), w)) {
                making.stop.store(true, Relaxed);
            }
            return;
        }
        let next = wants.into_iter().find(|(ix, w)| !self.panes[*ix].crisps.iter().any(|c| c.is_for(w)));
        let Some((_, want)) = next else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.crisping = Some(Making { of: want.of.id, size: want.size, lines: want.lines, stop: stop.clone() });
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
                // By the picture: one made ahead may be on screen by now, and
                // its pane may have moved.
                let of = want.of.id;
                let holds = |p: &crate::pane::Pane| {
                    let ready = p.ready.iter().chain(p.book_ready.iter().map(|(_, r)| r)).map(|r| &r.image);
                    ready.chain(&p.frame).chain(p.strip.iter().map(|s| &s.image)).any(|i| i.id == of)
                };
                match this.panes.iter().position(holds).filter(|_| !stopped) {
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
