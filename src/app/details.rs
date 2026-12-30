//! The info panel, the histogram and the clipping overlay.

use std::sync::Arc;

use gpui::Context;

use super::Rosier;
use crate::media::Kind;

impl Rosier {
    /// Opens or closes the info panel in every pane (I).
    pub(crate) fn toggle_info(&mut self, cx: &mut Context<Self>) {
        self.viewer.show_info = !self.viewer.show_info;
        if self.viewer.show_info {
            for ix in 0..self.viewer.panes.len() {
                self.read_info(ix, cx);
            }
        }
        cx.notify();
    }

    /// Opens or closes the histogram in the info panel, for every picture.
    pub(crate) fn toggle_histogram(&mut self, cx: &mut Context<Self>) {
        self.settings.histogram = !self.settings.histogram;
        cx.notify();
    }

    /// Shows or hides the clipping overlay in every pane (O).
    pub(crate) fn toggle_clipping(&mut self, cx: &mut Context<Self>) {
        self.viewer.show_clipping = !self.viewer.show_clipping;
        // Off, the overlays go: each is as large as the picture.
        if !self.viewer.show_clipping {
            for p in &mut self.viewer.panes {
                if let Some(t) = p.tones.as_mut() {
                    t.masked = false;
                    let mask = t.mask.take();
                    crate::render_images::clear_image(mask, cx);
                }
            }
        }
        cx.notify();
    }

    /// Works out in the background what the info panel's histogram and the
    /// clipping overlay need, while either is on.
    ///
    /// Each pane's picture is worked out once. Videos are left out, and so are
    /// the columns of vertical scroll, which are not one picture.
    pub(crate) fn refresh_tones(&mut self, cx: &mut Context<Self>) {
        if !(self.viewer.show_info && self.settings.histogram) && !self.viewer.show_clipping {
            return;
        }
        for ix in 0..self.viewer.panes.len() {
            let column = self.strip_at(ix).is_some();
            let p = &mut self.viewer.panes[ix];
            let Some(frame) = p.frame.clone().filter(|_| p.video.is_none() && p.error.is_none() && !column) else {
                continue;
            };
            let same = p.tones.as_ref().is_some_and(|t| std::ptr::eq(t.of.as_ptr(), Arc::as_ptr(&frame)));
            // No overlay on an animation: it would stay on its first frame
            // while the picture moves on.
            let still = frame.frame_count() <= 1;
            let need_mask = self.viewer.show_clipping && still && !p.tones.as_ref().is_some_and(|t| same && t.masked);
            if same && (p.tones.as_ref().is_some_and(|t| t.busy) || !need_mask) {
                continue;
            }
            let size = frame.size(0);
            let (w, h) = (i32::from(size.width) as u32, i32::from(size.height) as u32);
            let old = p.tones.replace(crate::pane::Tones {
                of: Arc::downgrade(&frame),
                histogram: p.tones.as_ref().filter(|_| same).and_then(|t| t.histogram.clone()),
                mask: None,
                masked: false,
                busy: true,
            });
            crate::render_images::clear_image(old.and_then(|t| t.mask), cx);
            let generation = p.generation;
            let picture = frame.clone();
            cx.spawn(async move |this, cx| {
                let (histogram, mask) = cx
                    .background_executor()
                    .spawn(async move {
                        // Read where it lies: a copy on the UI thread cost a
                        // frame's time on a large picture.
                        let bytes = picture.as_bytes(0).unwrap_or_default();
                        let histogram = crate::tones::histogram(bytes);
                        let mask = need_mask.then(|| crate::tones::clip_mask(bytes)).flatten().and_then(|m| {
                            crate::render_images::to_render_image(crate::pixels::Bgra {
                                width: w,
                                height: h,
                                pixels: m,
                            })
                        });
                        (histogram, mask)
                    })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    // Turned off while it was made: the overlay is not kept.
                    let (mask, need_mask) = if this.viewer.show_clipping {
                        (mask, need_mask)
                    } else {
                        crate::render_images::clear_image(mask, cx);
                        (None, false)
                    };
                    // By generation: the pane may have moved (a split
                    // collapsed to the focused pane).
                    let p = this.pane_of(generation).and_then(|ix| this.viewer.panes.get_mut(ix));
                    let Some(t) = p.and_then(|p| p.tones.as_mut()).filter(|t| t.of.upgrade().is_some()) else {
                        crate::render_images::clear_image(mask, cx);
                        return;
                    };
                    if !std::ptr::eq(t.of.as_ptr(), Arc::as_ptr(&frame)) {
                        crate::render_images::clear_image(mask, cx);
                        return;
                    }
                    t.histogram = Some(histogram);
                    t.mask = mask;
                    t.masked = need_mask;
                    t.busy = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Reads what the info panel says about the item pane `ix` shows, in the
    /// background: a picture's Exif lines and prompt, a video's prompt, or a
    /// book's ComicInfo.xml.
    pub(crate) fn read_info(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(i) = self.viewer.panes.get(ix).and_then(|p| p.current()) else { return };
        if self.viewer.panes[ix].info.as_ref().is_some_and(|(at, _)| *at == i) {
            return;
        }
        // A book is asked again only for an open panel: it was as it opened. A video
        // says nothing that shows elsewhere.
        let wanted = |kind| kind == Kind::Image || self.viewer.show_info;
        let Some(e) = self.lib.entries.get(i).filter(|e| wanted(e.kind)) else { return };
        let read_from = e.clone();
        let generation = self.viewer.panes[ix].generation;
        let (path, kind) = (e.path.clone(), e.kind);
        cx.spawn(async move |this, cx| {
            let info = cx
                .background_executor()
                .spawn(async move {
                    if kind == Kind::Book {
                        let comic = crate::book::comic_info(&path, None);
                        return crate::camera::Info { comic, ..Default::default() };
                    }
                    let generation = crate::ai_meta::read(&path);
                    if kind == Kind::Video {
                        return crate::camera::Info { generation, ..Default::default() };
                    }
                    let mut info = crate::camera::info(&path);
                    info.generation = generation;
                    info.canvas = crate::layered::larger_canvas(&path);
                    info
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The file read, where it is now: a rescan meanwhile may
                // have moved it, or found it written over (its details are
                // then read again).
                let Some(i) = this.lib.unchanged(&read_from) else { return };
                // The pane may have moved (1 pane kept from a split).
                let Some(ix) = this.pane_of(generation) else { return };
                if this.viewer.panes[ix].current() == Some(i) {
                    this.viewer.panes[ix].info = Some((i, info));
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
