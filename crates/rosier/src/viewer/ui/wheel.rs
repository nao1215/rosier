//! The wheel and the touchpad over the panes.

use crate::library::Library;
use crate::prefs::Settings;
use crate::viewer::jobs_on_a_pane::Sight;
use gpui::Context;

use crate::app::{Rosier, WheelOver};

/// How many times larger one step of a pinch makes things.
pub(crate) fn pinch_factor(delta: f32) -> f32 {
    (1.0 + delta).clamp(0.5, 2.0)
}

/// How far one line of the wheel scrolls a column of pages, in layout pixels. A
/// notch is three lines on Linux and Windows, so 120 px, about what a browser
/// scrolls.
const STRIP_LINE_PX: f32 = 40.0;

use crate::input::WHEEL_NOTCH_PX;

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

impl crate::viewer::Viewer {
    /// Whether the wheel alone zooms the picture in pane `ix` and steps with
    /// Ctrl, as the settings can have it.
    ///
    /// A video does not zoom, and a column of pages has to scroll.
    pub(crate) fn wheel_zooms(&self, lib: &Library, settings: &Settings, ix: usize) -> bool {
        settings.wheel_zooms && self.panes[ix].play.video.is_none() && !self.panes.in_column(lib, ix)
    }
}

impl Rosier {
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
        if self.viewer.loupe_wheel(&mut self.base, &ev.delta, cx) {
            return;
        }
        if self.viewer.panes.focused != ix {
            self.set_focus(ix);
            cx.notify();
        }
        let swapped = !over_strip && self.viewer.wheel_zooms(&self.base.lib, &self.base.settings, ix);
        let held = crate::keys::shortcut(&ev.modifiers);
        if swapped && !held {
            // By whole notches, as it steps: a light swipe on a touchpad
            // reports many small moves.
            let n = self.base.input.notches(WheelOver::Picture(ix), &ev.delta);
            if n != 0 {
                self.viewer.sight_of(&mut self.base, ix).zoom_under(1.15_f32.powi(n), ev.position, cx);
            }
            return;
        }
        if held && !swapped {
            if let Some(factor) = wheel_factor(1.15, &ev.delta) {
                self.viewer.sight_of(&mut self.base, ix).zoom_under(factor, ev.position, cx);
            }
            return;
        }
        // A column of pages scrolls with the wheel.
        if self.viewer.panes.in_column(&self.base.lib, ix) {
            let dy = match ev.delta {
                gpui::ScrollDelta::Lines(l) => -l.y * STRIP_LINE_PX,
                gpui::ScrollDelta::Pixels(d) => -f32::from(d.y),
            };
            // Scrolled back from the end, a slideshow glides on.
            self.viewer.panes[ix].reading_mut().column_mut().stopped = false;
            self.viewer.strip_of(&mut self.base, ix).scroll(dy, cx);
            return;
        }
        let n = self.base.input.notches(WheelOver::Picture(ix), &ev.delta);
        if n != 0 {
            // Wheel up (away from the user) goes back.
            self.viewer.stepper_of(&mut self.base, ix).by_hand(-n as isize, cx);
        }
    }
}

impl Sight<'_> {
    /// Makes the pane's picture `factor` times as large around `at` in the
    /// window, for Ctrl + wheel or a pinch. A video stays as it is.
    pub(super) fn zoom_under(&mut self, factor: f32, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Rosier>) {
        if self.viewer.panes[self.ix].around.mode.is_some() {
            // A sphere's camera sees narrower (closer) or wider.
            self.zoom_sphere(Some(1.0 / factor), cx);
        } else if self.viewer.panes[self.ix].play.video.is_some() {
        } else if self.viewer.panes.in_column(&self.base.lib, self.ix) {
            // A column of pages grows or shrinks instead.
            self.viewer.strip_of(self.base, self.ix).zoom(factor, cx);
        } else {
            let at = from_pane_center(at, self.viewer.panes[self.ix].view.rect, self.base.window.titlebar_h());
            self.zoom(factor, at, cx);
        }
    }
}
