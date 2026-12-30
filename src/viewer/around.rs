//! 360° and 180° pictures and videos, looked around in (`sphere` has the
//! projection).

use gpui::Context;

use crate::app::Rosier;
use crate::render_images::{clear_image, to_render_image};

/// The size a sphere's view is made at for a pane of `px` physical pixels. That
/// is the pane's own, up to 2560 across (more is drawn enlarged), and some size
/// before the pane is laid out.
pub(super) fn sphere_size(px: (u32, u32)) -> (u32, u32) {
    const MAX: u32 = 2560;
    let (w, h) = if px.0 < 2 || px.1 < 2 { (1280, 720) } else { px };
    if w <= MAX {
        return (w, h);
    }
    (MAX, (u64::from(h) * u64::from(MAX) / u64::from(w)).max(1) as u32)
}

impl Rosier {
    /// Looks around in pane `ix`'s picture or video as a 360° or 180° one (V),
    /// stepping through the kinds files come in and back to flat.
    pub(crate) fn cycle_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        // Pages of a book are never spheres.
        if (p.shown.is_none() && p.video.is_none()) || p.book.is_some() || p.layout.is_some() {
            return;
        }
        p.around.named = None;
        p.around.mode = crate::sphere::Mode::next(p.around.mode);
        p.around.view = crate::sphere::View::default();
        let text = crate::i18n::t(p.around.mode.map_or("sphere.flat", |m| m.label_key())).to_string();
        self.note_key(ix, text, cx);
        self.apply_sphere(ix, cx);
    }

    /// Shows pane `ix` as its sphere mode says, after the mode changed, a
    /// video started or the pane changed size.
    pub(crate) fn apply_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            let filter = p.around.mode.map(|m| crate::sphere::video_filter(m, p.around.view, w, h));
            v.set_sphere(filter.as_deref());
            return;
        }
        // The camera turns instead of the picture zooming and moving.
        p.reset_view();
        if p.around.mode.is_none() {
            clear_image(p.around.image.take(), cx);
            // A view asked for while one was being made is not wanted any
            // more; left set, it kept the pane busy for good.
            p.around.again = false;
            cx.notify();
            return;
        }
        self.update_sphere(ix, cx);
    }

    /// Turns pane `ix`'s camera by a drag of (dx, dy) logical pixels.
    pub(crate) fn turn_sphere(&mut self, ix: usize, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        // Every move of a drag, for the E2E shot that on Windows comes out
        // turned sideways after a straight up drag.
        log::info!(
            "pane {ix}: turn by ({dx:.1}, {dy:.1}) from yaw {:.1} pitch {:.1}",
            p.around.view.yaw,
            p.around.view.pitch
        );
        p.around.view.drag(dx, dy, p.rect.2);
        self.sphere_view_changed(ix, cx);
    }

    /// Narrows (factor < 1) or widens the view of pane `ix`'s camera (Ctrl +
    /// wheel). None sets it back to where it started ("0").
    pub(crate) fn zoom_sphere(&mut self, ix: usize, factor: Option<f32>, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        match factor {
            Some(f) => p.around.view.zoom(f),
            None => p.around.view = crate::sphere::View::default(),
        }
        self.sphere_view_changed(ix, cx);
    }

    fn sphere_view_changed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.viewer.panes.get_mut(ix) else { return };
        let Some(mode) = p.around.mode else { return };
        // A 180° view has an edge, and the wider the view, the less room to
        // turn.
        p.around.view.keep_in(mode.cover, p.rect.2, p.rect.3);
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            // The whole filter is set again: v360 takes its angles as
            // commands one at a time, each turning from where the last left
            // the camera, so absolute angles sent as commands do not add up.
            v.set_sphere(Some(&crate::sphere::video_filter(mode, p.around.view, w, h)));
            return;
        }
        self.update_sphere(ix, cx);
        cx.notify();
    }

    /// Makes what the camera sees of pane `ix`'s picture, from the picture at
    /// full size. One view is made at a time, the newest next.
    pub(super) fn update_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.viewer.panes.get(ix) else { return };
        let (Some(mode), None, Some(entry)) = (pane.around.mode, pane.video.as_ref(), pane.shown) else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.viewer.panes[ix];
        if pane.around.busy {
            pane.around.again = true;
            return;
        }
        let (view, size) = (pane.around.view, sphere_size(pane.px_size));
        pane.around.busy = true;
        pane.around.again = false;
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { to_render_image(crate::sphere::project(&full, mode, view, size)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // The pane may have moved (1 pane kept from a split): found by generation.
                let Some(ix) = this.pane_of(generation) else {
                    clear_image(image, cx);
                    return;
                };
                let p = &mut this.viewer.panes[ix];
                p.around.busy = false;
                if p.shown != Some(entry) || p.around.mode != Some(mode) {
                    clear_image(image, cx);
                    p.around.again = false;
                    // Turned flat, or another kind, while this one was made.
                    if p.around.mode.is_some() {
                        this.update_sphere(ix, cx);
                    }
                    return;
                }
                if let Some(image) = image {
                    let old = p.around.image.replace(image);
                    clear_image(old, cx);
                }
                if p.around.again {
                    this.update_sphere(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
