//! 360° and 180° pictures and videos, looked around in (`sphere` has the
//! projection).

use gpui::Context;

use crate::app::Rosier;
use crate::render_images::{clear_image, to_render_image};

/// The size a sphere's view is made at for a pane of `px` physical pixels:
/// the pane's own, up to 2560 across (more is drawn enlarged), and some
/// size before the pane is laid out.
pub(super) fn sphere_size(px: (u32, u32)) -> (u32, u32) {
    const MAX: u32 = 2560;
    let (w, h) = if px.0 < 2 || px.1 < 2 { (1280, 720) } else { px };
    if w <= MAX {
        return (w, h);
    }
    (MAX, (h as u64 * MAX as u64 / w as u64).max(1) as u32)
}

impl Rosier {
    /// V: looks around in pane `ix`'s picture or video as a 360° or 180°
    /// one, stepping through the kinds files come in and back to flat.
    pub(crate) fn cycle_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        // Pages of a book are never spheres.
        if (p.shown.is_none() && p.video.is_none()) || p.book.is_some() || p.layout.is_some() {
            return;
        }
        p.sphere_named = None;
        p.sphere = crate::sphere::Mode::next(p.sphere);
        p.sphere_view = crate::sphere::View::default();
        let text = crate::i18n::t(p.sphere.map_or("sphere.flat", |m| m.label_key())).to_string();
        self.note_key(ix, text, cx);
        self.apply_sphere(ix, cx);
    }

    /// Shows pane `ix` as its sphere mode says, after the mode changed, a
    /// video started or the pane changed size.
    pub(crate) fn apply_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            let filter = p.sphere.map(|m| crate::sphere::video_filter(m, p.sphere_view, w, h));
            v.set_sphere(filter.as_deref());
            return;
        }
        // The camera turns instead of the picture zooming and moving.
        p.reset_view();
        if p.sphere.is_none() {
            clear_image(p.sphere_image.take(), cx);
            // A view asked for while one was being made is not wanted any
            // more; left set, it kept the pane busy for good.
            p.sphere_again = false;
            cx.notify();
            return;
        }
        self.update_sphere(ix, cx);
    }

    /// A drag of (dx, dy) logical pixels over pane `ix` turns its camera.
    pub(crate) fn turn_sphere(&mut self, ix: usize, dx: f32, dy: f32, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        // Every move of a drag, for the E2E shot that on Windows comes out
        // turned sideways after a straight up drag.
        log::info!(
            "pane {ix}: turn by ({dx:.1}, {dy:.1}) from yaw {:.1} pitch {:.1}",
            p.sphere_view.yaw,
            p.sphere_view.pitch
        );
        p.sphere_view.drag(dx, dy, p.rect.2);
        if let Some(mode) = p.sphere {
            p.sphere_view.keep_in(mode.cover, p.rect.2, p.rect.3);
        }
        self.sphere_view_changed(ix, cx);
    }

    /// Ctrl + wheel over pane `ix` narrows (factor < 1) or widens its
    /// camera's view; "0" sets it back to where it started.
    pub(crate) fn zoom_sphere(&mut self, ix: usize, factor: Option<f32>, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        match factor {
            Some(f) => p.sphere_view.zoom(f),
            None => p.sphere_view = crate::sphere::View::default(),
        }
        // Wider, a 180° view has less room to turn.
        if let Some(mode) = p.sphere {
            p.sphere_view.keep_in(mode.cover, p.rect.2, p.rect.3);
        }
        self.sphere_view_changed(ix, cx);
    }

    pub(super) fn sphere_view_changed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(p) = self.panes.get_mut(ix) else { return };
        let Some(mode) = p.sphere else { return };
        if let Some(v) = &p.video {
            let (w, h) = sphere_size(p.px_size);
            // The whole filter is set again: v360 takes its angles as
            // commands one at a time, each turning from where the last left
            // the camera, so absolute angles sent as commands do not add up.
            v.set_sphere(Some(&crate::sphere::video_filter(mode, p.sphere_view, w, h)));
            return;
        }
        self.update_sphere(ix, cx);
        cx.notify();
    }

    /// Makes what the camera sees of pane `ix`'s picture, from the picture
    /// at full size, one view at a time, the newest next.
    pub(crate) fn update_sphere(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get(ix) else { return };
        let (Some(mode), None, Some(entry)) = (pane.sphere, pane.video.as_ref(), pane.shown) else { return };
        let generation = pane.generation;
        let Some(full) = self.full_picture(ix, cx) else { return };
        let pane = &mut self.panes[ix];
        if pane.sphere_busy {
            pane.sphere_again = true;
            return;
        }
        let (view, size) = (pane.sphere_view, sphere_size(pane.px_size));
        pane.sphere_busy = true;
        pane.sphere_again = false;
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
                let p = &mut this.panes[ix];
                p.sphere_busy = false;
                if p.shown != Some(entry) || p.sphere != Some(mode) {
                    clear_image(image, cx);
                    p.sphere_again = false;
                    // Turned flat, or another kind, while this one was made.
                    if p.sphere.is_some() {
                        this.update_sphere(ix, cx);
                    }
                    return;
                }
                if let Some(image) = image {
                    let old = p.sphere_image.replace(image);
                    clear_image(old, cx);
                }
                if p.sphere_again {
                    this.update_sphere(ix, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
