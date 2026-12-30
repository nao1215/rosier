//! Zooms into a picture, and gets the sharper decodes and cut-outs that needs.

use std::sync::Arc;

use gpui::Context;

use super::decode::decode_pages_zoomed;
use super::{page_long, view_long};
use crate::app::Rosier;
use crate::glass;
use crate::pane::Fit;
use crate::render_images::{clear_image, render_shown, swap_image, to_render_image};

impl Rosier {
    /// Zooms pane `ix` by `factor` around `at` (relative to the pane's
    /// center), decoding the image sharper once zoomed past its decode.
    pub(crate) fn zoom_pane(&mut self, ix: usize, factor: f32, at: (f32, f32), cx: &mut Context<Self>) {
        // A column of pages does not zoom.
        if self.strip_at(ix).is_some() {
            return;
        }
        if let Some(need) = self.viewer.panes[ix].zoom_by(factor, at) {
            self.sharpen(ix, need, cx);
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// The picture on screen in pane `ix` at full size, once decoded.
    ///
    /// The first call starts decoding it, and the cut-out (zoomed in) or the
    /// sphere's view (V) that wanted it follows when it is done.
    pub(super) fn full_picture(&mut self, ix: usize, cx: &mut Context<Self>) -> Option<Arc<crate::pixels::Bgra>> {
        let pane = self.viewer.panes.get_mut(ix)?;
        let entry = pane.shown?;
        let generation = pane.generation;
        match &pane.sharp.whole {
            Some((e, b)) if *e == entry => Some(b.clone()),
            _ => {
                // A spread of book pages is shown as one picture with no
                // entry of its own (usize::MAX) for a moment while it is put
                // up; there is no one file to decode at full size.
                let e = self.lib.entries.get(entry)?.clone();
                if pane.sharp.loading != Some(entry) {
                    pane.sharp.loading = Some(entry);
                    let long = crate::pane::full_res_long(pane.full);
                    let gate = self.gate_once("full_res");
                    let read_from = e.clone();
                    cx.spawn(async move |this, cx| {
                        let res = cx
                            .background_executor()
                            .spawn(async move { crate::picture::decode_image(&e, long).map(|d| d.image) })
                            .await;
                        gate.pass().await;
                        let _ = this.update(cx, |this, cx| {
                            this.came_in("full_res");
                            // The pane may have moved (1 pane kept from a split): found by generation.
                            let Some(ix) = this.pane_of(generation) else { return };
                            // A rescan may have moved the file in the list.
                            let Some(entry) = this.lib.same_file(&read_from) else { return };
                            let p = &mut this.viewer.panes[ix];
                            if p.sharp.loading == Some(entry) {
                                p.sharp.loading = None;
                                if let Ok(b) = res
                                    && p.shown == Some(entry)
                                {
                                    p.sharp.whole = Some((entry, Arc::new(b)));
                                    this.update_detail(ix, cx);
                                    this.update_sphere(ix, cx);
                                }
                            }
                        });
                    })
                    .detach();
                }
                None
            }
        }
    }

    /// Draws the visible part cut from the full-size picture at screen
    /// resolution, past what the whole view was decoded at.
    ///
    /// A 100-megapixel photo zoomed in thus shows its own pixels, not a
    /// blown-up 8K copy. The full-size picture is decoded once. Cuts follow the
    /// view, one at a time, the newest view next.
    pub(crate) fn update_detail(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.viewer.panes.get_mut(ix) else { return };
        if !pane.wants_detail() {
            clear_image(pane.sharp.cut.take().map(|v| v.0), cx);
            return;
        }
        if pane.sharper_comes() {
            return;
        }
        let Some(entry) = pane.shown else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.viewer.panes[ix];
        if pane.sharp.busy {
            pane.sharp.again = true;
            return;
        }
        let (_, _, w, h) = pane.rect;
        let px_scale = pane.px_size.0 as f32 / w.max(1.0);
        let nearest = pane.enlarged();
        let Some((n, size)) = crate::pane::visible_part(pane.full, pane.placement(), w, h, px_scale, nearest) else {
            return;
        };
        pane.sharp.busy = true;
        pane.sharp.again = false;
        let gate = self.gate_once("detail");
        let Some(read_from) = self.lib.entries.get(entry).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let res = cx.background_executor().spawn(async move { crate::resize::cut(&full, n, size, nearest) }).await;
            gate.pass().await;
            let _ = this.update(cx, |this, cx| {
                this.came_in("detail");
                let image = res.ok().and_then(to_render_image);
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else {
                    clear_image(image, cx);
                    return;
                };
                let entry = this.lib.unchanged(&read_from);
                let p = &mut this.viewer.panes[ix];
                p.sharp.busy = false;
                if entry.is_none() || p.shown != entry {
                    clear_image(image, cx);
                    return;
                }
                if let Some(image) = image {
                    let old = p.sharp.cut.replace((image, n));
                    clear_image(old.map(|v| v.0), cx);
                }
                if p.sharp.again {
                    this.update_detail(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Goes between fit and actual size ("0" in the player).
    pub(crate) fn toggle_actual_size(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.viewer.panes[ix].around.mode.is_some() {
            self.zoom_sphere(ix, None, cx);
            return;
        }
        // Stretched, a picture has not its own shape at any zoom.
        let p = &self.viewer.panes[ix];
        if let Some(fit) = p.stretched {
            return self.set_fit(ix, fit, cx);
        }
        if p.fit == Fit::Stretch && p.zoom == 1.0 && p.video.is_none() {
            self.set_fit(ix, Fit::Actual, cx);
            self.viewer.panes[ix].stretched = Some(Fit::Stretch);
            return;
        }
        if let Some(need) = self.viewer.panes[ix].toggle_actual_size() {
            self.sharpen(ix, need, cx);
        }
        self.update_detail(ix, cx);
        self.mirror_view(ix, cx);
        cx.notify();
    }

    /// The long side, in pixels, that pane `ix` draws its picture at, or each page of its
    /// spread, as it is fitted and zoomed.
    fn long_drawn(&self, ix: usize) -> u32 {
        let p = &self.viewer.panes[ix];
        let pages = self.book_view(ix).map(|(pages, _)| pages.len());
        let whole = pages.map_or(view_long(p), |n| page_long(p, n)) as f32;
        let fitted = if p.full.0 > 0 && p.rect.2 > 0.0 {
            let (.., w, h) = p.base(p.full.0 as f32, p.full.1 as f32);
            let across = w / pages.unwrap_or(1).max(1) as f32;
            (across.max(h) * p.px_size.0 as f32 / p.rect.2).max(whole)
        } else {
            whole
        };
        (fitted * p.zoom.max(1.0)).min(crate::pane::WHOLE_MAX as f32) as u32
    }

    /// Decodes what pane `ix` shows again when the pane grew (fewer panes, a
    /// larger window) and is now much larger than it was decoded for. A
    /// column's pages are filled in again.
    ///
    /// It used to stay at the smaller size, blurred, until the next picture. Returns whether a
    /// picture or a spread is decoded again.
    pub(super) fn sharpen_for_size(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        if self.strip_at(ix).is_some() {
            self.fill_strip(ix, cx);
            return false;
        }
        let p = &self.viewer.panes[ix];
        if p.video.is_some() || p.frame.is_none() || p.error.is_some() {
            return false;
        }
        let need = self.long_drawn(ix);
        let again = self.viewer.panes[ix].request_sharper(need);
        if again {
            self.sharpen(ix, need, cx);
        }
        again
    }

    /// Decodes pane `ix`'s picture again with a long side of `need`, after
    /// zooming in past what was decoded.
    pub(crate) fn sharpen(&mut self, ix: usize, need: u32, cx: &mut Context<Self>) {
        let p = &self.viewer.panes[ix];
        let Some(i) = p.current() else { return };
        let generation = p.generation;
        #[cfg(feature = "devtools")]
        crate::optrace::sharpen_started(&mut self.viewer.panes[ix]);
        let entry = self.lib.entries[i].clone();
        // In book view the pages on screen are decoded again, side by side.
        let pages = self.book_view(ix);
        let crop = self.crops(ix);
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move {
                    match pages {
                        Some((pages, rtl)) => decode_pages_zoomed(&pages, rtl, need, crop).map(|r| r.image),
                        None => crate::picture::decode_zoomed(&entry, need)
                            .and_then(|d| render_shown(d, need).ok_or_else(|| anyhow::anyhow!("cannot draw"))),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else { return };
                let pane = &mut this.viewer.panes[ix];
                #[cfg(feature = "devtools")]
                crate::optrace::sharpen_finished(pane, need, res.is_ok());
                if pane.sharper_arrived(need) {
                    match res {
                        Ok(image) => {
                            swap_image(&mut pane.frame, image, cx);
                            pane.frame_long = need;
                            pane.partial = false;
                        }
                        Err(_) => pane.decoded_long = pane.frame_long,
                    }
                    // The rest is cut from the picture at full size.
                    this.update_detail(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Expands the latest blurred strip to device resolution before upload.
    pub(crate) fn refresh_glass(&mut self, ix: usize, cx: &mut Context<Self>) {
        let strip = crate::theme::STRIP_GLASS_H * self.settings.filmstrip_scale();
        let Some(pane) = self.viewer.panes.get_mut(ix) else { return };
        let Some(src) = &pane.glass_src else { return };
        // The whole bottom strip, stretched under the whole bar: stable while
        // zooming or panning, and frosted edge to edge.
        let scale = pane.px_size.0 as f32 / pane.rect.2.max(1.0);
        let height = crate::theme::PILL_H.max(strip);
        let size = glass::target_size((pane.px_size.0 as f32, height * scale), (4096, 256));
        if let Some(image) = to_render_image(glass::backdrop(src, size)) {
            swap_image(&mut pane.glass, image, cx);
            cx.notify();
        }
    }
}
