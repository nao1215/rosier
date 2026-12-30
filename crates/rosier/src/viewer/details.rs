//! The info panel, the histogram and the clipping overlay.

use crate::library::Library;
use crate::prefs::Settings;
use std::sync::Arc;
use std::time::Instant;

use gpui::Context;

use super::work::run_for;
use crate::app::Rosier;
use crate::pane::Pane;
use rosier_media::media::Kind;

/// What is said and marked about the picture on screen, in every pane.
#[derive(Default)]
pub(crate) struct Details {
    /// The info panel (I) is open in every pane showing a picture.
    pub(super) show_info: bool,
    /// O shows red over the clipped highlights of the picture on screen and
    /// blue over its clipped shadows. Off each time rosier starts.
    pub(super) show_clipping: bool,
    /// The line of the info panel copied last, its text and when, while it says
    /// so.
    pub(super) copied: Option<(String, String, Instant)>,
}

impl Details {
    /// Shows or hides the clipping overlay in every pane (O).
    pub(crate) fn toggle_clipping(&mut self, panes: &mut [Pane], cx: &mut Context<Rosier>) {
        self.show_clipping = !self.show_clipping;
        // Off, the overlays go: each is as large as the picture.
        if !self.show_clipping {
            for p in panes {
                if let Some(t) = p.tones_mut() {
                    t.masked = false;
                    let mask = t.mask.take();
                    crate::render_images::clear_image(mask, cx);
                }
            }
        }
        cx.notify();
    }

    /// Whether the info panel is open.
    pub(crate) fn info_open(&self) -> bool {
        self.show_info
    }
}

impl Details {
    /// Opens or closes the info panel in every pane (I).
    pub(crate) fn toggle_info(&mut self, panes: &[Pane], lib: &Library, cx: &mut Context<Rosier>) {
        self.show_info = !self.show_info;
        if self.show_info {
            for pane in panes {
                self.read_info(pane, lib, cx);
            }
        }
        cx.notify();
    }

    /// Works out in the background what the info panel's histogram and the
    /// clipping overlay need, while either is on.
    ///
    /// Each pane's picture is worked out once. Videos are left out, and so are
    /// the columns of vertical scroll, which are not one picture.
    pub(crate) fn refresh_tones(
        &self,
        panes: &mut [Pane],
        lib: &Library,
        settings: &Settings,
        cx: &mut Context<Rosier>,
    ) {
        if !(self.show_info && settings.histogram) && !self.show_clipping {
            return;
        }
        for p in panes {
            let column = p.pages(lib).column().at().is_some();
            let Some(frame) = p.frame.clone().filter(|_| p.video.is_none() && p.error.is_none() && !column) else {
                continue;
            };
            let same = p.tones.as_ref().is_some_and(|t| std::ptr::eq(t.of.as_ptr(), Arc::as_ptr(&frame)));
            // No overlay on an animation: it would stay on its first frame
            // while the picture moves on.
            let still = frame.frame_count() <= 1;
            let need_mask = self.show_clipping && still && !p.tones.as_ref().is_some_and(|t| same && t.masked);
            if same && (p.tones.as_ref().is_some_and(|t| t.busy) || !need_mask) {
                continue;
            }
            let size = frame.size(0);
            let (w, h) = (i32::from(size.width) as u32, i32::from(size.height) as u32);
            let tones = crate::pane::Tones {
                of: Arc::downgrade(&frame),
                histogram: p.tones.as_ref().filter(|_| same).and_then(|t| t.histogram.clone()),
                mask: None,
                masked: false,
                busy: true,
            };
            let old = p.take_tones(tones);
            crate::render_images::clear_image(old.and_then(|t| t.mask), cx);
            let picture = frame.clone();
            run_for(
                p,
                cx,
                async move {
                    // Read where it lies: a copy on the UI thread cost a
                    // frame's time on a large picture.
                    let bytes = picture.as_bytes(0).unwrap_or_default();
                    let histogram = rosier_media::tones::histogram(bytes);
                    let mask = need_mask.then(|| rosier_media::tones::clip_mask(bytes)).flatten().and_then(|m| {
                        crate::render_images::to_render_image(rosier_media::pixels::Bgra {
                            width: w,
                            height: h,
                            pixels: m,
                        })
                    });
                    (histogram, mask)
                },
                move |this, ix, (histogram, mask), cx| {
                    // Turned off while it was made: the overlay is not kept.
                    let (mask, need_mask) = if this.viewer.details.show_clipping {
                        (mask, need_mask)
                    } else {
                        crate::render_images::clear_image(mask, cx);
                        (None, false)
                    };
                    let Some(t) = this.viewer.panes[ix].tones_mut().filter(|t| t.of.upgrade().is_some()) else {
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
                },
            );
        }
    }

    /// Reads what the info panel says about the item `pane` shows, in the
    /// background: a picture's Exif lines and prompt, a video's prompt, or a
    /// book's ComicInfo.xml.
    pub(crate) fn read_info(&self, pane: &Pane, lib: &Library, cx: &mut Context<Rosier>) {
        let Some(i) = pane.current() else { return };
        if pane.info.as_ref().is_some_and(|(at, _)| *at == i) {
            return;
        }
        // A book is asked again only for an open panel: it was as it opened. A video
        // says nothing that shows elsewhere.
        let wanted = |kind| kind == Kind::Image || self.show_info;
        let Some(e) = lib.entries().get(i).filter(|e| wanted(e.kind)) else { return };
        let read_from = e.clone();
        let (path, kind) = (e.path.clone(), e.kind);
        run_for(
            pane,
            cx,
            async move {
                if kind == Kind::Book {
                    let comic = rosier_media::book::comic_info(&path, None);
                    return rosier_media::camera::Info { comic, ..Default::default() };
                }
                let generation = rosier_media::ai_meta::read(&path);
                if kind == Kind::Video {
                    return rosier_media::camera::Info { generation, ..Default::default() };
                }
                let mut info = rosier_media::camera::info(&path);
                info.generation = generation;
                info.canvas = rosier_media::layered::larger_canvas(&path);
                info
            },
            move |this, ix, info, cx| {
                // The file read, where it is now: a rescan meanwhile may
                // have moved it, or found it written over (its details are
                // then read again).
                let Some(i) = this.base.lib.unchanged(&read_from) else { return };

                if this.viewer.panes[ix].current() == Some(i) {
                    this.viewer.panes[ix].tell(i, info);
                    cx.notify();
                }
            },
        );
    }
}

impl crate::app::Base {
    /// Opens or closes the histogram in the info panel, for every picture.
    pub(crate) fn toggle_histogram(&mut self, cx: &mut Context<Rosier>) {
        self.settings.histogram = !self.settings.histogram;
        cx.notify();
    }
}
