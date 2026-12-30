//! The zoom and position of the view over a board.

/// Left, top, width and height.
pub type Rect = (f32, f32, f32, f32);

/// A corner of a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Corner {
    pub right: bool,
    pub bottom: bool,
}

/// How far the view zooms out and in.
pub const ZOOM: (f32, f32) = (0.02, 16.0);

/// What part of the plane the window shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The point of the plane at the top left of the window.
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        View { x: 0.0, y: 0.0, zoom: 1.0 }
    }
}

impl View {
    /// The point of the plane under `at` in the window.
    pub fn on_board(&self, at: (f32, f32)) -> (f32, f32) {
        (self.x + at.0 / self.zoom, self.y + at.1 / self.zoom)
    }

    /// Where `r` of the plane is in the window.
    pub fn on_screen(&self, (x, y, w, h): Rect) -> Rect {
        ((x - self.x) * self.zoom, (y - self.y) * self.zoom, w * self.zoom, h * self.zoom)
    }

    /// Zooms by `by`. What is under `at` in the window stays there.
    pub fn zoom_at(&mut self, at: (f32, f32), by: f32) {
        let under = self.on_board(at);
        self.zoom = (self.zoom * by).clamp(ZOOM.0, ZOOM.1);
        (self.x, self.y) = (under.0 - at.0 / self.zoom, under.1 - at.1 / self.zoom);
    }

    /// The part of the plane that a window of `size` shows.
    pub fn seen(&self, size: (f32, f32)) -> Rect {
        (self.x, self.y, size.0 / self.zoom, size.1 / self.zoom)
    }

    /// Brings `r` into a window of `size`. The view moves no further than it has to, and
    /// what was seen stays where `r` is too large for it.
    pub fn reveal(&mut self, r: Rect, size: (f32, f32)) {
        const EDGE: f32 = 24.0;
        let (x, y, w, h) = self.on_screen(r);
        let past = |at: f32, long: f32, room: f32| {
            if at < EDGE { at - EDGE } else { (at + long + EDGE - room).max(0.0) }
        };
        if x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1 {
            return;
        }
        if w + 2.0 * EDGE <= size.0 && h + 2.0 * EDGE <= size.1 {
            (self.x, self.y) = (self.x + past(x, w, size.0) / self.zoom, self.y + past(y, h, size.1) / self.zoom);
            return;
        }
        let seen = self.seen(size);
        let (left, top) = (r.0.min(seen.0), r.1.min(seen.1));
        let (right, bottom) = ((r.0 + r.2).max(seen.0 + seen.2), (r.1 + r.3).max(seen.1 + seen.3));
        self.show((left, top, right - left, bottom - top), size);
    }

    /// Shows all of `r` in a window of `size`, no larger than it is.
    pub fn show(&mut self, (x, y, w, h): Rect, size: (f32, f32)) {
        // With room for the note under the lowest picture.
        let margin = 72.0;
        let fit = ((size.0 - margin) / w.max(1.0)).min((size.1 - margin) / h.max(1.0));
        self.zoom = fit.clamp(ZOOM.0, 1.0);
        (self.x, self.y) = (x + w / 2.0 - size.0 / 2.0 / self.zoom, y + h / 2.0 - size.1 / 2.0 / self.zoom);
    }
}
