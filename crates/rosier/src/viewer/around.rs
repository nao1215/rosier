//! 360° and 180° pictures and videos, looked around in (`sphere` has the
//! projection).

use gpui::Context;

use super::work::run_for;
use crate::app::Rosier;
use crate::render_images::to_render_image;
use crate::viewer::jobs_on_a_pane::Sight;

impl Sight<'_> {
    /// Looks around in the pane's picture or video as a 360° or 180° one (V),
    /// stepping through the kinds files come in and back to flat.
    pub(crate) fn cycle_sphere(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        // Pages of a book are never spheres. A video in a folder read as pages is by itself.
        let pages = p.reading.book.is_some() || (p.reading.layout.is_some() && p.play.video.is_none());
        if (p.screen.shown.is_none() && p.play.video.is_none()) || pages {
            return;
        }
        p.around_mut().next_mode();
        let text = crate::i18n::t(p.around.mode.map_or("sphere.flat", |m| m.label_key())).to_string();
        self.viewer.note_key(self.ix, text, cx);
        self.apply_sphere(cx);
    }

    /// Shows the pane as its sphere mode says, after the mode changed, a
    /// video started or the pane changed size.
    pub(crate) fn apply_sphere(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        if let Some(v) = &p.play.video {
            let (w, h) = rosier_media::sphere::view_size(p.view.px_size);
            let filter = p.around.mode.map(|m| rosier_media::sphere::video_filter(m, p.around.view, w, h));
            v.set_sphere(filter.as_deref());
            return;
        }
        // The camera turns instead of the picture zooming and moving.
        p.view_mut().reset();
        if p.around.mode.is_none() {
            p.around_mut().image = None;
            // A view asked for while one was being made is not wanted any
            // more; left set, it kept the pane busy for good.
            p.around_mut().making.again = false;
            cx.notify();
            return;
        }
        self.update_sphere(cx);
    }

    /// Turns the pane's camera by a drag of (dx, dy) logical pixels.
    pub(crate) fn turn_sphere(&mut self, dx: f32, dy: f32, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        // Every move of a drag, for the E2E shot that on Windows comes out
        // turned sideways after a straight up drag.
        log::info!(
            "pane {}: turn by ({dx:.1}, {dy:.1}) from yaw {:.1} pitch {:.1}",
            self.ix,
            p.around.view.yaw,
            p.around.view.pitch
        );
        p.turn_view(dx, dy);
        self.sphere_view_changed(cx);
    }

    /// Narrows (factor < 1) or widens the view of the pane's camera (Ctrl +
    /// wheel). None sets it back to where it started ("0").
    pub(crate) fn zoom_sphere(&mut self, factor: Option<f32>, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        match factor {
            Some(f) => p.around_mut().view.zoom(f),
            None => p.around_mut().view = Default::default(),
        }
        self.sphere_view_changed(cx);
    }

    fn sphere_view_changed(&mut self, cx: &mut Context<Rosier>) {
        let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
        let Some(mode) = p.around.mode else { return };
        // A 180° view has an edge, and the wider the view, the less room to
        // turn.
        p.keep_view_in(mode.cover);
        if let Some(v) = &p.play.video {
            let (w, h) = rosier_media::sphere::view_size(p.view.px_size);
            // The whole filter is set again: v360 takes its angles as
            // commands one at a time, each turning from where the last left
            // the camera, so absolute angles sent as commands do not add up.
            v.set_sphere(Some(&rosier_media::sphere::video_filter(mode, p.around.view, w, h)));
            return;
        }
        self.update_sphere(cx);
        cx.notify();
    }

    /// Makes what the camera sees of the pane's picture, from the picture at
    /// full size. One view is made at a time, the newest next.
    pub(super) fn update_sphere(&mut self, cx: &mut Context<Rosier>) {
        let Some(pane) = self.viewer.panes.get(self.ix) else { return };
        let (Some(mode), None, Some(entry)) = (pane.around.mode, pane.play.video.as_ref(), pane.screen.shown) else {
            return;
        };
        let Some(full) = self.full_picture(cx) else { return };
        let pane = &mut self.viewer.panes[self.ix];
        if pane.around_mut().making.waits() {
            return;
        }
        let (view, size) = (pane.around.view, rosier_media::sphere::view_size(pane.view.px_size));
        pane.around_mut().making.begin();
        run_for(
            &self.viewer.panes[self.ix],
            cx,
            async move { to_render_image(rosier_media::sphere::project(&full, mode, view, size)) },
            move |this, ix, image, cx| {
                let p = &mut this.viewer.panes[ix];
                p.around_mut().making.end();
                if p.screen.shown != Some(entry) || p.around.mode != Some(mode) {
                    p.around_mut().making.again = false;
                    // Turned flat, or another kind, while this one was made.
                    if p.around.mode.is_some() {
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
                    return;
                }
                if let Some(image) = image {
                    p.around_mut().image = Some(image);
                }
                if p.around.making.again {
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
                cx.notify();
            },
        );
    }
}
