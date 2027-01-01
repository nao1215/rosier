//! How the picture is put in the pane: its fit, zoom and pan.

use super::fit::{base_rect, zoomed};
use super::parts::read_through;
use super::{Fit, PanePreferences};

/// Where the pane is, and how the picture is put in it.
pub struct View {
    pub(super) s: ViewState,
}

pub struct ViewState {
    /// Pane rectangle in window coordinates at the last layout.
    pub rect: (f32, f32, f32, f32),
    /// Size of the media area in physical pixels at the last layout.
    pub px_size: (u32, u32),
    /// Whether the viewer was drawn with it. Until then `rect` and `px_size` are as foreseen.
    pub laid_out: bool,
    /// How the picture fills the pane before zoom (the fit menu).
    pub fit: Fit,
    /// The fit chosen (`Fit::Stretch`) while the picture shows at actual size
    /// instead. A zoom keeps the shape the fit gives it.
    pub stretched: Option<Fit>,
    /// Zoom and pan carry over to the next picture (Z), to compare the
    /// same spot across a series.
    pub lock_view: bool,
    /// Zoom over the fitted size (1 = fit). `pan` is how far the picture is
    /// moved, in logical pixels.
    pub zoom: f32,
    pub pan: (f32, f32),
    /// Last pointer position while dragging to pan.
    pub drag: Option<(f32, f32)>,
    /// Full upright size of the picture on screen, for actual size.
    pub full: (u32, u32),
}

read_through!(View, ViewState);

impl Default for View {
    fn default() -> Self {
        let preferences = PanePreferences::default();
        let s = ViewState {
            rect: (0.0, 0.0, 1.0, 1.0),
            px_size: (1280, 720),
            laid_out: false,
            fit: preferences.fit,
            stretched: None,
            lock_view: preferences.lock_view,
            zoom: 1.0,
            pan: (0.0, 0.0),
            drag: None,
            full: (0, 0),
        };
        Self { s }
    }
}

impl View {
    pub fn reset(&mut self) {
        self.s.zoom = 1.0;
        self.s.pan = (0.0, 0.0);
    }

    pub fn set(&mut self, (zoom, pan): (f32, (f32, f32))) {
        (self.s.zoom, self.s.pan) = (zoom, pan);
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.s.fit = fit;
        self.s.stretched = None;
        self.reset();
    }

    /// Notes that it was stretched before it went to actual size.
    pub fn was_stretched(&mut self) {
        self.s.stretched = Some(Fit::Stretch);
    }

    /// Sets whether zoom and pan are kept for the next picture (Z in the
    /// player).
    pub fn toggle_lock(&mut self) {
        self.s.lock_view = !self.lock_view;
    }

    /// Takes its place in the window. Returns whether its size is another.
    pub fn lay_out(&mut self, rect: (f32, f32, f32, f32), px_size: (u32, u32)) -> bool {
        let resized = !self.laid_out || (self.rect.2, self.rect.3, self.px_size) != (rect.2, rect.3, px_size);
        (self.s.rect, self.s.px_size, self.s.laid_out) = (rect, px_size, true);
        resized
    }

    /// Takes the size it will have, before the viewer is drawn.
    pub fn foresee(&mut self, (w, h): (f32, f32), px_size: (u32, u32)) {
        (self.s.rect, self.s.px_size) = ((0.0, 0.0, w, h), px_size);
    }

    /// Begins a drag at `at` in the window, or goes on with it from there.
    pub fn drag_from(&mut self, at: (f32, f32)) {
        self.s.drag = Some(at);
    }

    pub fn end_drag(&mut self) {
        self.s.drag = None;
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.s.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.keep_in_view();
    }

    pub(super) fn drawn_long_px(&self) -> f32 {
        let (_, _, w, _) = self.rect;
        let fit = self.base(self.full.0 as f32, self.full.1 as f32);
        fit.2.max(fit.3) * self.zoom * (self.px_size.0 as f32 / w)
    }

    /// How far the picture reaches past the pane on either side, across and
    /// down (0 where it fits). Actual size and Fill overflow at zoom 1.
    pub(super) fn overflow(&self) -> (f32, f32) {
        let (_, _, w, h) = self.rect;
        let (_, _, bw, bh) = self.base(self.full.0 as f32, self.full.1 as f32);
        (((bw * self.zoom - w) / 2.0).max(0.0), ((bh * self.zoom - h) / 2.0).max(0.0))
    }

    /// Keeps a drag at zoom 1 within the edges of a picture larger than the
    /// pane (actual size, Fill), along the sides where it overflows. Zoomed in,
    /// the drag stays free.
    pub fn keep_in_view(&mut self) {
        if self.zoom > 1.0 {
            return;
        }
        self.clamp_pan();
    }

    /// Pans no further than the picture reaches past the pane.
    ///
    /// This is for a view carried over to another picture (Z, sync), which may
    /// be smaller and would otherwise sit off screen. Zoomed in, where a drag
    /// is free, the view is kept as long as the picture still covers the pane's
    /// middle.
    pub fn clamp_pan(&mut self) {
        let (ox, oy) = self.overflow();
        let (ox, oy) = if self.zoom > 1.0 {
            let (_, _, bw, bh) = self.base(self.full.0 as f32, self.full.1 as f32);
            (ox.max(bw * self.zoom / 2.0), oy.max(bh * self.zoom / 2.0))
        } else {
            (ox, oy)
        };
        self.s.pan = (self.pan.0.clamp(-ox, ox), self.pan.1.clamp(-oy, oy));
    }

    /// Where the picture sits in the pane now (x, y, width, height).
    pub fn placement(&self) -> (f32, f32, f32, f32) {
        let (_, _, w, h) = self.rect;
        zoomed(self.base(self.full.0 as f32, self.full.1 as f32), w, h, self.zoom, self.pan)
    }

    /// Where an `iw`x`ih` picture sits in this pane under its fit, before
    /// zoom.
    pub fn base(&self, iw: f32, ih: f32) -> (f32, f32, f32, f32) {
        let (_, _, w, h) = self.rect;
        self.base_in(iw, ih, w, h)
    }

    /// Where an `iw`x`ih` picture sits under its fit in a pane `w`x`h`, the size it is drawn at
    /// now, which the last layout may not have yet.
    pub fn base_in(&self, iw: f32, ih: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
        base_rect(self.fit, iw, ih, w, h, self.full, self.px_size.0 as f32 / self.rect.2.max(1.0))
    }
}

/// What becomes of each field as the pane goes on, which is settled for all of them here.
impl View {
    /// Nothing here holds the number of a file.
    pub(super) fn follow(&self) {
        let ViewState {
            rect: _,
            px_size: _,
            laid_out: _,
            fit: _,
            stretched: _,
            lock_view: _,
            zoom: _,
            pan: _,
            drag: _,
            full: _,
        } = &self.s;
    }

    /// Lets go of what belongs to the file on screen.
    pub(super) fn forget_item(&mut self) {
        let ViewState {
            rect: _,
            px_size: _,
            laid_out: _,
            fit: _,
            stretched: _,
            lock_view: _,
            zoom: _,
            pan: _,
            drag,
            full: _,
        } = &mut self.s;
        *drag = None;
    }

    /// Begins with the item that loads now.
    pub(super) fn begin_item(&mut self, video_next: bool) {
        let ViewState { rect: _, px_size: _, laid_out: _, fit, stretched, lock_view, zoom, pan, drag, full: _ } =
            &mut self.s;
        // A locked view keeps zoom and pan for the next picture. A video
        // always starts fitted.
        if !*lock_view || video_next {
            (*zoom, *pan) = (1.0, (0.0, 0.0));
            *fit = stretched.take().unwrap_or(*fit);
        }
        *drag = None;
    }
}
