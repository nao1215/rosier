//! What is drawn of one pane, the picture and what lies over it.

use crate::render_images::Drawable;
use gpui::prelude::*;
use gpui::{AnyElement, Window, div, img, px};

use crate::{pane, theme};

/// One thing a pane draws, placed in the pane.
///
/// It is a picture (fitted, or over its whole box for Stretch), a page of a
/// column not decoded yet (None), or the full-detail part of a zoomed picture
/// (`detail`, drawn as it is).
pub(crate) struct Layer {
    image: Option<Drawable>,
    pub(super) rect: (f32, f32, f32, f32),
    stretch: bool,
    detail: bool,
    opacity: f32,
    /// Which frame of an animation. None plays it.
    at: Option<usize>,
    /// In black and white.
    pub(crate) gray: bool,
}

/// The magnifier, `image` in a frame with a shadow on the page under it.
pub(super) fn magnifier(image: &Drawable, (x, y, w, h): (f32, f32, f32, f32), gray: bool) -> gpui::Div {
    let round = px(theme::R_PANEL);
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .rounded(round)
        .shadow(vec![gpui::BoxShadow {
            color: gpui::hsla(0.0, 0.0, 0.0, 0.6),
            offset: gpui::point(px(0.0), px(10.0)),
            blur_radius: px(36.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .child(img(image.clone()).grayscale(gray).absolute().top_0().left_0().size_full().rounded(round))
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .rounded(round)
                .border_1()
                .border_color(gpui::rgba(0xffffffb0)),
        )
}

impl Layer {
    /// Whether the layer draws `image`.
    #[cfg(test)]
    pub(crate) fn shows(&self, image: &Drawable) -> bool {
        self.image.as_ref().is_some_and(|i| i.id == image.id)
    }

    /// The layer scaled by `s` and moved by `at`. They are 1 and the origin in
    /// the pane itself, and smaller in the picture in picture window.
    pub(crate) fn element(&self, s: f32, at: (f32, f32)) -> AnyElement {
        let (x, y, w, h) = (at.0 + self.rect.0 * s, at.1 + self.rect.1 * s, self.rect.2 * s, self.rect.3 * s);
        match &self.image {
            Some(image) if self.detail => img(image.clone())
                .grayscale(self.gray)
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(w))
                .h(px(h))
                .into_any_element(),
            Some(image) => crate::ui::media(image, w, h, self.stretch, self.at, self.gray)
                .left(px(x))
                .top(px(y))
                .when(self.opacity < 1.0, |d| d.opacity(self.opacity))
                .into_any_element(),
            // Not decoded yet: its place, so the column does not jump.
            None => div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).bg(theme::stage()).into_any_element(),
        }
    }
}

impl crate::viewer::panes::Panes {
    /// Moves the animations of the panes on, and has `window`, which shows them,
    /// drawn again while one plays or a picture fades in. Animations rest while no window with them is in
    /// use. One that is not leaves their time to the one that is.
    pub(crate) fn play_frames(&mut self, window: &Window) {
        for pane in &mut self.list {
            pane.screen_mut().end_stand_in();
        }
        // A first frame on its way from the tile goes up once it came.
        let waits = |p: &crate::pane::Pane| p.screen.stand_in.is_some() && p.screen.frame.is_some();
        if self.list.iter().any(|p| p.screen.fades() || waits(p)) {
            window.request_animation_frame();
        }
        if !window.is_window_active() {
            return;
        }
        let mut playing = false;
        let shown = self.list.len();
        for pane in self.list.iter_mut().take(shown) {
            playing |= pane.play_frames();
        }
        if playing {
            window.request_animation_frame();
        }
    }
}

impl crate::viewer::Viewer {
    /// What pane `ix`, `w` by `h`, shows, bottom first, and whether it is a
    /// column of pages. Empty when it shows no picture (nothing open, still
    /// loading, or it could not be opened).
    ///
    /// It is the column of pages of vertical scroll, or the picture as it is
    /// fitted, zoomed and panned. The one before lies under it while it fades
    /// in, and the full-detail part and a motion photo's motion over it. The
    /// picture in picture window draws the same, scaled down, so it shows each
    /// pane as the main window does.
    pub(crate) fn pane_layers(
        &self,
        lib: &crate::library::Library,
        settings: &crate::prefs::Settings,
        ix: usize,
        w: f32,
        h: f32,
    ) -> (Vec<Layer>, bool) {
        let pane = &self.panes[ix];
        // Stretch draws the picture over the whole rectangle, out of shape.
        let stretch = pane.view.fit == crate::pane::Fit::Stretch;
        let gray = pane.screen.draws_gray();
        let layer = |image: Option<&Drawable>, rect, opacity| Layer {
            image: image.cloned(),
            rect,
            stretch,
            detail: false,
            opacity,
            at: None,
            gray,
        };
        let mut layers = Vec::new();
        if let Some((_, pages)) =
            self.panes.pages(lib, ix).and_then(|p| p.column().visible()).filter(|_| pane.notes.error.is_none())
        {
            for (x, y, pw, ph, image) in pages {
                let image = image.map(|i| self.crisp(settings, ix, &i).clone());
                layers.push(Layer {
                    image,
                    rect: (x, y, pw, ph),
                    stretch: false,
                    detail: false,
                    opacity: 1.0,
                    at: None,
                    gray: pane.screen.gray.is_some(),
                });
            }
            return (layers, true);
        }
        if pane.source.is_none() || pane.notes.error.is_some() {
            return (layers, false);
        }
        // A video on its way from its tile (see `StandIn`).
        if let Some(stand_in) = &pane.screen.stand_in {
            let origin = (pane.view.rect.0, pane.view.rect.1);
            if let Some(image) = stand_in.image.as_ref().filter(|_| stand_in.tile_opacity() > 0.0) {
                let tile =
                    Layer { stretch: true, ..layer(Some(image), stand_in.tile(origin), stand_in.tile_opacity()) };
                layers.push(tile);
            }
            if let Some(frame) = pane.screen.frame.as_ref() {
                let (iw, ih) = crate::render_images::size_of(frame);
                let shown = layer(Some(frame), stand_in.rect(pane.view.base_in(iw, ih, w, h), origin), 1.0);
                layers.push(Layer { at: Some(pane.screen.frames.at(frame.frame_count())), ..shown });
                pane.screen.next_frame.was_drawn();
            }
            return (layers, false);
        }
        let Some(frame) = pane.screen.frame.as_ref() else { return (layers, false) };
        // A picture looked around in (V): the camera's view fills the pane.
        // Until the first is made, the picture shows flat.
        if let Some(view) =
            pane.around.image.as_ref().filter(|_| pane.around.mode.is_some() && pane.play.video.is_none())
        {
            layers.push(Layer {
                image: Some(view.clone()),
                rect: (0.0, 0.0, w, h),
                stretch: true,
                detail: false,
                opacity: 1.0,
                at: None,
                gray,
            });
            return (layers, false);
        }
        // While a picture fades in, the one before stays under it.
        // (The one before is not kept on screen when this one failed.)
        let fade = pane
            .screen
            .fade_from
            .as_ref()
            .map(|(old, at)| (old, at.elapsed().as_secs_f32() / crate::pane::FADE.as_secs_f32()))
            .filter(|(_, t)| *t < 1.0);
        let (iw, ih) = crate::render_images::size_of(frame);
        let fit = pane.view.base(iw, ih);
        let (ox, oy, dw, dh) = pane::zoomed(fit, w, h, pane.view.zoom, pane.view.pan);
        let opacity = fade.map_or(1.0, |(_, t)| t * t * (3.0 - 2.0 * t));
        if let Some((old, _)) = fade {
            let (iw, ih) = crate::render_images::size_of(old);
            let at = pane.view.base(iw, ih);
            // Under a picture that covers it, the one before stays whole
            // while the new one comes in over it. Where the new one does not
            // reach (a wide picture before a tall one), the one before fades
            // out too: left whole, its sides vanished in one frame at the end.
            let covered =
                ox <= at.0 + 1.0 && oy <= at.1 + 1.0 && ox + dw >= at.0 + at.2 - 1.0 && oy + dh >= at.1 + at.3 - 1.0;
            let under = layer(Some(self.crisp(settings, ix, old)), at, if covered { 1.0 } else { 1.0 - opacity });
            layers.push(Layer {
                at: Some(pane.screen.frames.left(old.frame_count())),
                gray: pane.screen.fades_gray,
                ..under
            });
        }
        let shown = layer(Some(self.crisp(settings, ix, frame)), (ox, oy, dw, dh), opacity);
        layers.push(Layer { at: Some(pane.screen.frames.at(frame.frame_count())), ..shown });
        pane.screen.next_frame.was_drawn();
        // Zoomed past the whole view's resolution: the visible part at
        // full detail on top, placed where it sits in the picture now.
        if let Some((detail, n)) = pane.sharp.cut.as_ref().filter(|_| pane.wants_detail()) {
            layers.push(Layer {
                image: Some(detail.clone()),
                rect: (ox + n[0] * dw, oy + n[1] * dh, (n[2] - n[0]) * dw, (n[3] - n[1]) * dh),
                stretch: false,
                detail: true,
                opacity: 1.0,
                at: None,
                gray,
            });
        }
        // The clipping overlay (O), over the picture it was made from.
        if let Some(mask) =
            pane.tones.as_ref().filter(|t| self.details.show_clipping && t.of == frame.id).and_then(|t| t.mask.as_ref())
        {
            // Its marks are told apart by color.
            layers.push(Layer { gray: false, ..layer(Some(mask), (ox, oy, dw, dh), opacity) });
        }
        // A motion photo's motion plays over the still, fitted the same way.
        if let Some(m) = pane.motion.frame.as_ref().filter(|_| pane.view.zoom <= 1.0) {
            let (iw, ih) = crate::render_images::size_of(m);
            layers.push(layer(Some(m), pane.view.base(iw, ih), 1.0));
        }
        (layers, false)
    }
}
