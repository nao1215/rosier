//! Zooms into a picture, and gets the sharper decodes and cut-outs that needs.

use crate::library::Library;
use crate::prefs::Settings;
use crate::viewer::jobs_on_a_pane::Sight;
use std::sync::Arc;

use gpui::Context;

use super::decode::decode_pages_zoomed;
use super::work::run_for;
use super::{page_long, view_long};
use crate::app::Rosier;
use crate::pane::Fit;
use crate::render_images::{render_shown, to_render_image};
use rosier_media::glass;

impl crate::viewer::Viewer {
    /// Expands the latest blurred strip to device resolution before upload.
    pub(crate) fn refresh_glass(&mut self, settings: &Settings, ix: usize, cx: &mut Context<Rosier>) {
        let strip = crate::theme::STRIP_GLASS_H * settings.filmstrip_scale();
        let Some(pane) = self.panes.get_mut(ix) else { return };
        let Some(src) = &pane.screen.glass_src else { return };
        // The whole bottom strip, stretched under the whole bar: stable while
        // zooming or panning, and frosted edge to edge.
        let scale = pane.view.px_size.0 as f32 / pane.view.rect.2.max(1.0);
        let height = crate::theme::PILL_H.max(strip);
        let size = glass::target_size((pane.view.px_size.0 as f32, height * scale), (4096, 256));
        if let Some(image) = to_render_image(glass::backdrop(src, size)) {
            pane.screen_mut().put_glass(image);
            cx.notify();
        }
    }
}

impl crate::viewer::Viewer {
    /// Decodes pane `ix`'s picture again with a long side of `need`, after
    /// zooming in past what was decoded.
    pub(crate) fn sharpen(&mut self, lib: &Library, ix: usize, need: u32, cx: &mut Context<Rosier>) {
        let p = &self.panes[ix];
        let Some(i) = p.current() else { return };
        #[cfg(feature = "devtools")]
        crate::optrace::sharpen_started(&mut self.panes[ix]);
        let entry = lib.entries()[i].clone();
        // In book view the pages on screen are decoded again, side by side.
        let pages = self.panes[ix].pages(lib).view();
        let crop = self.books.crops(lib, &self.panes[ix]);
        run_for(
            &self.panes[ix],
            cx,
            async move {
                match pages {
                    Some((pages, rtl)) => decode_pages_zoomed(&pages, rtl, need, crop).map(|r| r.image),
                    None => rosier_media::picture::decode_zoomed(&entry, need)
                        .and_then(|d| render_shown(d, need).ok_or_else(|| anyhow::anyhow!("cannot draw"))),
                }
            },
            move |this, ix, res, cx| {
                let pane = &mut this.viewer.panes[ix];
                #[cfg(feature = "devtools")]
                crate::optrace::sharpen_finished(pane, need, res.is_ok());
                if pane.screen_mut().take_sharper(need, res.ok()) {
                    // The rest is cut from the picture at full size.
                    this.viewer
                        .sight_of(
                            &mut this.base.lib,
                            &this.base.settings,
                            &mut this.base.record,
                            &this.base.nav,
                            &mut this.base.ingest,
                            &this.base.home,
                            &mut this.base.window,
                            &mut this.base.tagging,
                            ix,
                        )
                        .update_detail(cx);
                }
                cx.notify();
            },
        );
    }
}

impl Sight<'_> {
    /// The long side, in pixels, that the pane draws its picture at, or each page of its
    /// spread, as it is fitted and zoomed.
    fn long_drawn(&self) -> u32 {
        let p = &self.viewer.panes[self.ix];
        let pages = self.pages().side_by_side(p.place().0).map(|pages| pages.len());
        let whole = pages.map_or(view_long(p), |n| page_long(p, n)) as f32;
        let fitted = if p.view.full.0 > 0 && p.view.rect.2 > 0.0 {
            let (.., w, h) = p.view.base(p.view.full.0 as f32, p.view.full.1 as f32);
            let across = w / pages.unwrap_or(1).max(1) as f32;
            (across.max(h) * p.view.px_size.0 as f32 / p.view.rect.2).max(whole)
        } else {
            whole
        };
        (fitted * p.view.zoom.max(1.0)).min(crate::pane::WHOLE_MAX as f32) as u32
    }

    /// Zooms the pane by `factor` around `at` (relative to the pane's
    /// center), decoding the image sharper once zoomed past its decode.
    pub(crate) fn zoom(&mut self, factor: f32, at: (f32, f32), cx: &mut Context<Rosier>) {
        // A column of pages does not zoom.
        if self.viewer.panes.in_column(self.lib, self.ix) {
            return;
        }
        if let Some(need) = self.viewer.panes[self.ix].zoom_by(factor, at) {
            self.viewer.sharpen(self.lib, self.ix, need, cx);
        }
        self.update_detail(cx);
        self.mirror_view(cx);
        cx.notify();
    }

    /// The picture on screen in the pane at full size, once decoded.
    ///
    /// The first call starts decoding it, and the cut-out (zoomed in) or the
    /// sphere's view (V) that wanted it follows when it is done.
    pub(super) fn full_picture(&mut self, cx: &mut Context<Rosier>) -> Option<Arc<rosier_media::pixels::Bgra>> {
        let pane = self.viewer.panes.get_mut(self.ix)?;
        let entry = pane.screen.shown?;
        match &pane.sharp.whole {
            Some((e, b)) if *e == entry => Some(b.clone()),
            _ => {
                // A spread of book pages is shown as one picture with no
                // entry of its own (usize::MAX) for a moment while it is put
                // up; there is no one file to decode at full size.
                let e = self.lib.entries().get(entry)?.clone();
                if pane.sharp.loading != Some(entry) {
                    pane.sharp_mut().loading = Some(entry);
                    let long = crate::pane::full_res_long(pane.view.full);
                    let gate = crate::probe::gate("full_res");
                    let read_from = e.clone();
                    run_for(
                        &self.viewer.panes[self.ix],
                        cx,
                        gate.hold(async move { rosier_media::picture::decode_image(&e, long).map(|d| d.image) }),
                        move |this, ix, res, cx| {
                            // A rescan may have moved the file in the list.
                            let Some(entry) = this.base.lib.same_file(&read_from) else { return };
                            let p = &mut this.viewer.panes[ix];
                            if p.sharp.loading == Some(entry) {
                                p.sharp_mut().loading = None;
                                if let Ok(b) = res
                                    && p.screen.shown == Some(entry)
                                {
                                    p.sharp_mut().whole = Some((entry, Arc::new(b)));
                                    this.viewer
                                        .sight_of(
                                            &mut this.base.lib,
                                            &this.base.settings,
                                            &mut this.base.record,
                                            &this.base.nav,
                                            &mut this.base.ingest,
                                            &this.base.home,
                                            &mut this.base.window,
                                            &mut this.base.tagging,
                                            ix,
                                        )
                                        .update_detail(cx);
                                    this.viewer
                                        .sight_of(
                                            &mut this.base.lib,
                                            &this.base.settings,
                                            &mut this.base.record,
                                            &this.base.nav,
                                            &mut this.base.ingest,
                                            &this.base.home,
                                            &mut this.base.window,
                                            &mut this.base.tagging,
                                            ix,
                                        )
                                        .update_sphere(cx);
                                }
                            }
                        },
                    );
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
    pub(crate) fn update_detail(&mut self, cx: &mut Context<Rosier>) {
        let Some(pane) = self.viewer.panes.get_mut(self.ix) else { return };
        if !pane.wants_detail() {
            pane.sharp_mut().cut = None;
            return;
        }
        if pane.sharper_comes() {
            return;
        }
        let Some(entry) = pane.screen.shown else { return };
        let Some(full) = self.full_picture(cx) else { return };
        let pane = &mut self.viewer.panes[self.ix];
        if pane.sharp_mut().making.waits() {
            return;
        }
        let (_, _, w, h) = pane.view.rect;
        let px_scale = pane.view.px_size.0 as f32 / w.max(1.0);
        let nearest = pane.enlarged();
        let Some((n, size)) = crate::pane::visible_part(pane.view.full, pane.view.placement(), w, h, px_scale, nearest)
        else {
            return;
        };
        let gate = crate::probe::gate("detail");
        let Some(read_from) = self.lib.entries().get(entry).cloned() else { return };
        pane.sharp_mut().making.begin();
        let cut = gate.hold(async move { rosier_media::resize::cut(&full, n, size, nearest) });
        run_for(&self.viewer.panes[self.ix], cx, cut, move |this, ix, res, cx| {
            let image = res.ok().and_then(to_render_image);
            let entry = this.base.lib.unchanged(&read_from);
            let p = &mut this.viewer.panes[ix];
            p.sharp_mut().making.end();
            if entry.is_none() || p.screen.shown != entry {
                return;
            }
            if let Some(image) = image {
                p.sharp_mut().cut = Some((image, n));
            }
            if p.sharp.making.again {
                this.viewer
                    .sight_of(
                        &mut this.base.lib,
                        &this.base.settings,
                        &mut this.base.record,
                        &this.base.nav,
                        &mut this.base.ingest,
                        &this.base.home,
                        &mut this.base.window,
                        &mut this.base.tagging,
                        ix,
                    )
                    .update_detail(cx);
            }
            cx.notify();
        });
    }

    /// Decodes what the pane shows again when the pane grew (fewer panes, a
    /// larger window) and is now much larger than it was decoded for. A
    /// column's pages are filled in again.
    ///
    /// It used to stay at the smaller size, blurred, until the next picture. Returns whether a
    /// picture or a spread is decoded again.
    pub(super) fn sharpen_for_size(&mut self, cx: &mut Context<Rosier>) -> bool {
        if self.viewer.panes.in_column(self.lib, self.ix) {
            self.viewer
                .strip_of(
                    self.lib,
                    self.settings,
                    self.record,
                    self.nav,
                    self.ingest,
                    self.home,
                    self.window,
                    self.tagging,
                    self.ix,
                )
                .fill(cx);
            return false;
        }
        let p = &self.viewer.panes[self.ix];
        if p.play.video.is_some() || p.screen.frame.is_none() || p.notes.error.is_some() {
            return false;
        }
        let need = self.long_drawn();
        let again = self.viewer.panes[self.ix].screen_mut().request_sharper(need);
        if again {
            self.viewer.sharpen(self.lib, self.ix, need, cx);
        }
        again
    }

    /// Goes between fit and actual size ("0" in the player).
    pub(crate) fn toggle_actual_size(&mut self, cx: &mut Context<Rosier>) {
        if self.viewer.panes[self.ix].around.mode.is_some() {
            self.zoom_sphere(None, cx);
            return;
        }
        // Stretched, a picture has not its own shape at any zoom.
        let p = &self.viewer.panes[self.ix];
        if let Some(fit) = p.view.stretched {
            return self.set_fit(fit, cx);
        }
        if p.view.fit == Fit::Stretch && p.view.zoom == 1.0 && p.play.video.is_none() {
            self.set_fit(Fit::Actual, cx);
            self.pane().view_mut().was_stretched();
            return;
        }
        if let Some(need) = self.viewer.panes[self.ix].toggle_actual_size() {
            self.viewer.sharpen(self.lib, self.ix, need, cx);
        }
        self.update_detail(cx);
        self.mirror_view(cx);
        cx.notify();
    }
}
