//! The wheel and the touchpad over the panes.

use gpui::Context;

use crate::app::{Rosier, WheelOver};

/// How many times larger one step of a pinch makes things.
pub(crate) fn pinch_factor(delta: f32) -> f32 {
    (1.0 + delta).clamp(0.5, 2.0)
}

/// Whole wheel notches in `delta`, up (away from the user) positive.
///
/// A mouse wheel reports lines, one notch each. A touchpad reports pixels,
/// which add up in `rest` until they make a notch, so a light swipe does not
/// skip several items.
pub(super) fn notches(rest: &mut f32, delta: &gpui::ScrollDelta) -> i32 {
    match delta {
        gpui::ScrollDelta::Lines(p) => {
            *rest = 0.0;
            if p.y > 0.0 {
                1
            } else if p.y < 0.0 {
                -1
            } else {
                0
            }
        }
        gpui::ScrollDelta::Pixels(p) => {
            *rest += f32::from(p.y);
            let n = (*rest / WHEEL_NOTCH_PX).trunc();
            *rest -= n * WHEEL_NOTCH_PX;
            n as i32
        }
    }
}

/// How far one line of the wheel scrolls a column of pages, in layout pixels. A
/// notch is three lines on Linux and Windows, so 120 px, about what a browser
/// scrolls.
const STRIP_LINE_PX: f32 = 40.0;

/// Touchpad travel that counts as one wheel notch.
const WHEEL_NOTCH_PX: f32 = 60.0;

/// How much larger `delta` makes what a notch of the wheel makes `by` times larger. A
/// touchpad's many small moves make it as much as one long one.
pub(crate) fn wheel_factor(by: f32, delta: &gpui::ScrollDelta) -> Option<f32> {
    let notches = match delta {
        gpui::ScrollDelta::Lines(p) if p.y != 0.0 => p.y.signum(),
        gpui::ScrollDelta::Lines(_) => 0.0,
        gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_NOTCH_PX,
    };
    (notches != 0.0).then(|| by.powf(notches))
}

/// Where `position`, in window coordinates, lies from the center of a pane
/// at `rect`. Pane rectangles start below rosier's own title bar
/// (`titlebar_h` high, none in full screen), window coordinates above it.
pub(super) fn from_pane_center(
    position: gpui::Point<gpui::Pixels>,
    rect: (f32, f32, f32, f32),
    titlebar_h: f32,
) -> (f32, f32) {
    let (x, y, w, h) = rect;
    (f32::from(position.x) - (x + w / 2.0), f32::from(position.y) - titlebar_h - (y + h / 2.0))
}

impl Rosier {
    /// Makes pane `ix`'s picture `factor` times as large around `at` in the
    /// window, for Ctrl + wheel or a pinch. A video stays as it is.
    pub(super) fn zoom_under(&mut self, ix: usize, factor: f32, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        if self.viewer.panes[ix].around.mode.is_some() {
            // A sphere's camera sees narrower (closer) or wider.
            self.zoom_sphere(ix, Some(1.0 / factor), cx);
        } else if self.viewer.panes[ix].video.is_some() {
        } else if self.strip_at(ix).is_some() {
            // A column of pages grows or shrinks instead.
            self.zoom_strip(ix, factor, cx);
        } else {
            let at = from_pane_center(at, self.viewer.panes[ix].rect, self.window.titlebar_h);
            self.zoom_pane(ix, factor, at, cx);
        }
    }

    /// Whether the wheel alone zooms the picture in pane `ix` and steps with
    /// Ctrl, as the settings can have it.
    ///
    /// A video does not zoom, and a column of pages has to scroll.
    pub(crate) fn wheel_zooms(&self, ix: usize) -> bool {
        self.settings.wheel_zooms && self.viewer.panes[ix].video.is_none() && self.strip_at(ix).is_none()
    }

    /// Handles the wheel turned over pane `ix`, or over its filmstrip, where it
    /// steps whatever the settings say.
    pub(crate) fn wheel_over_pane(
        &mut self,
        ix: usize,
        over_strip: bool,
        ev: &gpui::ScrollEvent,
        cx: &mut Context<Self>,
    ) {
        // Drawn before the panes were made fewer.
        if ix >= self.viewer.panes.len() {
            return;
        }
        if self.loupe_wheel(&ev.delta, cx) {
            return;
        }
        if self.viewer.focused != ix {
            self.set_focus(ix);
            cx.notify();
        }
        let swapped = !over_strip && self.wheel_zooms(ix);
        let held = crate::keys::shortcut(&ev.modifiers);
        if swapped && !held {
            // By whole notches, as it steps: a light swipe on a touchpad
            // reports many small moves.
            let n = self.input.notches(WheelOver::Picture(ix), &ev.delta);
            if n != 0 {
                self.zoom_under(ix, 1.15_f32.powi(n), ev.position, cx);
            }
            return;
        }
        if held && !swapped {
            if let Some(factor) = wheel_factor(1.15, &ev.delta) {
                self.zoom_under(ix, factor, ev.position, cx);
            }
            return;
        }
        // A column of pages scrolls with the wheel.
        if self.strip_at(ix).is_some() {
            let dy = match ev.delta {
                gpui::ScrollDelta::Lines(l) => -l.y * STRIP_LINE_PX,
                gpui::ScrollDelta::Pixels(d) => -f32::from(d.y),
            };
            // Scrolled back from the end, a slideshow glides on.
            self.viewer.panes[ix].column.go_on();
            self.scroll_strip(ix, dy, cx);
            return;
        }
        let n = self.input.notches(WheelOver::Picture(ix), &ev.delta);
        if n != 0 {
            // Wheel up (away from the user) goes back.
            self.step_by_hand(ix, -n as isize, cx);
        }
    }
}
