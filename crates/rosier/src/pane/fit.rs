//! Zoom, pan and fit, and the resolution a picture needs for them.

use super::Pane;
use crate::prefs::Fit;

/// Where an `iw`x`ih` picture sits in a `w`x`h` pane under `fit`, before
/// zoom. `full` is the picture's own size and `px_scale` the screen's
/// pixels per layout pixel, for actual size.
pub(super) fn base_rect(
    fit: Fit,
    iw: f32,
    ih: f32,
    w: f32,
    h: f32,
    full: (u32, u32),
    px_scale: f32,
) -> (f32, f32, f32, f32) {
    let (dw, dh) = match fit {
        Fit::Contain => return fit_rect(iw, ih, w, h),
        Fit::Cover => {
            let s = (w / iw.max(1.0)).max(h / ih.max(1.0));
            (iw * s, ih * s)
        }
        Fit::Stretch => (w, h),
        Fit::Actual if full.0 > 0 && px_scale > 0.0 => (full.0 as f32 / px_scale, full.1 as f32 / px_scale),
        Fit::Actual => return fit_rect(iw, ih, w, h),
    };
    ((w - dw) / 2.0, (h - dh) / 2.0, dw, dh)
}

pub fn fit_rect(iw: f32, ih: f32, w: f32, h: f32) -> (f32, f32, f32, f32) {
    let s = (w / iw.max(1.0)).min(h / ih.max(1.0));
    let (dw, dh) = (iw * s, ih * s);
    ((w - dw) / 2.0, (h - dh) / 2.0, dw, dh)
}

/// The fitted rectangle `fit` after a zoom and pan in a `w`x`h` pane.
pub fn zoomed(fit: (f32, f32, f32, f32), w: f32, h: f32, zoom: f32, pan: (f32, f32)) -> (f32, f32, f32, f32) {
    let (zw, zh) = (fit.2 * zoom, fit.3 * zoom);
    (w / 2.0 - zw / 2.0 + pan.0, h / 2.0 - zh / 2.0 + pan.1, zw, zh)
}

/// From this many screen pixels per picture pixel a picture is enlarged without
/// smoothing.
const NEAREST_FROM: f32 = 2.0;

/// The part a `w`x`h` pane shows of a `full`-sized picture, as fractions of the
/// picture [x0, y0, x1, y1], and the size to cut it at. None when nothing of it
/// is on screen.
///
/// The picture is placed at `place` (x, y, width, height in logical pixels).
/// The size is that of its source pixels, but no more than the screen pixels it
/// covers (`px_scale` device pixels per logical pixel).
pub fn visible_part(
    full: (u32, u32),
    place: (f32, f32, f32, f32),
    w: f32,
    h: f32,
    px_scale: f32,
    upscale: bool,
) -> Option<([f32; 4], (u32, u32))> {
    let (ox, oy, dw, dh) = place;
    if dw <= 0.0 || dh <= 0.0 || full.0 == 0 || full.1 == 0 {
        return None;
    }
    let frac = |v: f32, len: f32| (v / len).clamp(0.0, 1.0);
    let n = [frac(-ox, dw), frac(-oy, dh), frac(w - ox, dw), frac(h - oy, dh)];
    if n[2] <= n[0] || n[3] <= n[1] {
        return None;
    }
    let size = |a: f32, b: f32, src: u32, shown: f32| {
        let source = (b - a) * src as f32;
        let screen = (b - a) * shown * px_scale;
        // Enlarged pictures are cut at screen size (scaled up without
        // smoothing); others at no more than their own pixels.
        if upscale { screen } else { source.min(screen) }.round().max(1.0) as u32
    };
    Some((n, (size(n[0], n[2], full.0, dw), size(n[1], n[3], full.1, dh))))
}

impl Pane {
    pub fn reset_view(&mut self) {
        self.state.zoom = 1.0;
        self.state.pan = (0.0, 0.0);
    }

    pub fn set_view(&mut self, (zoom, pan): (f32, (f32, f32))) {
        (self.state.zoom, self.state.pan) = (zoom, pan);
    }

    pub fn set_fit(&mut self, fit: Fit) {
        self.state.fit = fit;
        self.state.stretched = None;
        self.reset_view();
    }

    /// Notes that it was stretched before it went to actual size.
    pub fn was_stretched(&mut self) {
        self.state.stretched = Some(Fit::Stretch);
    }

    pub fn toggle_lock_view(&mut self) {
        self.state.lock_view = !self.lock_view;
    }

    /// Takes its place in the window. Returns whether its size is another.
    pub fn lay_out(&mut self, rect: (f32, f32, f32, f32), px_size: (u32, u32)) -> bool {
        let resized = !self.laid_out || (self.rect.2, self.rect.3, self.px_size) != (rect.2, rect.3, px_size);
        (self.state.rect, self.state.px_size, self.state.laid_out) = (rect, px_size, true);
        resized
    }

    /// Takes the size it will have, before the viewer is drawn.
    pub fn foresee(&mut self, (w, h): (f32, f32), px_size: (u32, u32)) {
        (self.state.rect, self.state.px_size) = ((0.0, 0.0, w, h), px_size);
    }

    /// Begins a drag at `at` in the window, or goes on with it from there.
    pub fn drag_from(&mut self, at: (f32, f32)) {
        self.state.drag = Some(at);
    }

    pub fn end_drag(&mut self) {
        self.state.drag = None;
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        self.state.pan = (self.pan.0 + dx, self.pan.1 + dy);
        self.keep_in_view();
    }

    /// Notes that the picture is decoded again at long side `long`.
    pub fn expect_long(&mut self, long: u32) {
        self.state.decoded_long = long;
    }

    /// Notes that `frame` is now the whole picture at long side `long`.
    pub fn is_sharper(&mut self, long: u32) {
        (self.state.frame_long, self.state.partial) = (long, false);
    }

    /// The sharper decode failed. A later zoom may ask again.
    pub fn no_sharper(&mut self) {
        self.state.decoded_long = self.frame_long;
    }

    /// Takes note that a whole-image decode at long side `need` is wanted, if
    /// it is over 25% larger than the one there. Returns whether it is.
    pub fn request_sharper(&mut self, need: u32) -> bool {
        if need > self.decoded_long + self.decoded_long / 4 {
            self.state.decoded_long = need;
            return true;
        }
        false
    }

    /// Whether a sharper decode at long side `need`, just finished, is to be
    /// shown. It is not when a larger one was asked for since.
    ///
    /// Zooming in twice asks twice, and the smaller one finishing last would
    /// blur the picture, while `decoded_long` says it is already sharp.
    pub fn sharper_arrived(&self, need: u32) -> bool {
        need >= self.decoded_long
    }

    /// Zooms by `factor` around `at` (relative to the pane's center), keeping
    /// that point of the image under the pointer.
    ///
    /// Returns the long side to decode the image at when the zoom outgrew the
    /// current decode.
    pub fn zoom_by(&mut self, factor: f32, at: (f32, f32)) -> Option<u32> {
        self.zoom_to((self.zoom * factor).clamp(self.zoom.min(0.25), self.zoom.max(16.0)), at)
    }

    /// The same, to the zoom `new`.
    fn zoom_to(&mut self, new: f32, at: (f32, f32)) -> Option<u32> {
        let old = self.zoom;
        // Below 1 the image shrinks inside the pane; above 1 it pans.
        if (new - old).abs() < f32::EPSILON {
            return None;
        }
        let (ux, uy) = ((at.0 - self.pan.0) / old, (at.1 - self.pan.1) / old);
        self.state.zoom = new;
        self.state.pan = if new <= 1.0 { (0.0, 0.0) } else { (at.0 - ux * new, at.1 - uy * new) };
        if (new - 1.0).abs() < 0.04 && (new - 1.0).abs() < (old - 1.0).abs() {
            // Snap back to exactly "fit" on the way to it. Not on the way
            // out, or the small steps of a pinch would never leave it.
            self.reset_view();
        }
        // The long side the picture is drawn at on screen, in pixels.
        let base = self.base(self.full.0 as f32, self.full.1 as f32);
        let base_px = if self.full.0 > 0 && self.rect.2 > 0.0 {
            base.2.max(base.3) * self.px_size.0 as f32 / self.rect.2
        } else {
            self.px_size.0.max(self.px_size.1) as f32
        };
        let need = (base_px * new).min(WHOLE_MAX as f32) as u32;
        if self.video.is_none() && self.request_sharper(need) {
            return Some(need);
        }
        None
    }

    /// Goes back to fit, or from fit to actual size, one picture pixel per
    /// screen pixel ("0"). Returns the long side to decode at, as `zoom_by`
    /// does.
    pub fn toggle_actual_size(&mut self) -> Option<u32> {
        let (fw, fh) = self.full;
        let (_, _, w, h) = self.rect;
        if self.zoom != 1.0 || self.video.is_some() || fw == 0 || fh == 0 || w <= 0.0 {
            self.reset_view();
            return None;
        }
        let scale = self.px_size.0 as f32 / w;
        let base = self.base(fw as f32, fh as f32);
        // Already one to one: the other way is the whole picture.
        let target = if self.fit == Fit::Actual { fit_rect(fw as f32, fh as f32, w, h).2 } else { fw as f32 / scale };
        // A tiny picture is less than the wheel zooms out to, and a very long one more than it
        // zooms in.
        self.zoom_to(target / base.2, (0.0, 0.0))
    }

    /// Whether the view shows the picture larger than `frame` holds it, and the
    /// full-size picture has more to give. Cut-outs are drawn then.
    pub fn wants_detail(&self) -> bool {
        let Some(frame) = &self.frame else { return false };
        // Nor an animation, which a cut-out of its first frame would cover.
        if self.video.is_some()
            || self.shown.is_none()
            || self.rect.2 <= 0.0
            || self.around.mode.is_some()
            || frame.frame_count() > 1
        {
            return false;
        }
        let sz = frame.size(0);
        let have = i32::from(sz.width).max(i32::from(sz.height)).max(1) as f32;
        let full = self.full.0.max(self.full.1) as f32;
        let shown = self.drawn_long_px();
        (full > have * 1.05 && shown > have * 1.05) || self.enlarged()
    }

    /// Whether a sharper decode of the whole picture is under way that will hold all that is
    /// drawn. The full-size picture need not be read beside it then.
    pub fn sharper_comes(&self) -> bool {
        self.frame_long < self.decoded_long
            && self.drawn_long_px() <= self.decoded_long as f32 * 1.05
            && !self.enlarged()
    }

    /// Whether a still picture, zoomed in by the user, is shown at
    /// `NEAREST_FROM` screen pixels per picture pixel or more.
    ///
    /// From there it is scaled up without smoothing, so pixel art and fine
    /// detail stay crisp instead of going soft. Fitted pictures stay smooth.
    pub fn enlarged(&self) -> bool {
        let Some(frame) = &self.frame else { return false };
        if self.zoom <= 1.0 || self.video.is_some() || frame.frame_count() > 1 || self.rect.2 <= 0.0 || self.full.0 == 0
        {
            return false;
        }
        let shown = self.drawn_long_px();
        shown / self.full.0.max(self.full.1) as f32 >= NEAREST_FROM
    }

    fn drawn_long_px(&self) -> f32 {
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

    /// Whether dragging moves the picture, which it does zoomed in, or larger
    /// than the pane, or looked around in as a sphere.
    pub fn can_pan(&self) -> bool {
        if self.around.mode.is_some() {
            return true;
        }
        let (ox, oy) = self.overflow();
        self.zoom > 1.0 || ox > 0.5 || oy > 0.5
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
        self.state.pan = (self.pan.0.clamp(-ox, ox), self.pan.1.clamp(-oy, oy));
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
        base_rect(self.fit, iw, ih, w, h, self.full, self.px_size.0 as f32 / w.max(1.0))
    }
}

/// The long side to decode a picture of `full` size at for cut-outs. That is
/// all of it, unless it has more than 250 megapixels (a gigabyte in memory).
/// Then it is as large as fits in that.
pub fn full_res_long(full: (u32, u32)) -> u32 {
    const MAX_PIXELS: f64 = 250e6;
    let (w, h) = (f64::from(full.0.max(1)), f64::from(full.1.max(1)));
    let long = w.max(h);
    if w * h <= MAX_PIXELS {
        return long as u32;
    }
    (long * (MAX_PIXELS / (w * h)).sqrt()) as u32
}

/// The longest side a picture is decoded at for the whole view. Zooming further
/// shows cut-outs of the full-size picture instead (GPUs refuse textures much
/// larger, and memory would balloon).
pub const WHOLE_MAX: u32 = 8192;
