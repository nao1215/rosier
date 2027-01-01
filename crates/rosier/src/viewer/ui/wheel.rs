//! The wheel and the touchpad over the panes.

use crate::library::Library;
use crate::prefs::Settings;
use crate::viewer::Viewer;
use crate::viewer::drive;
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

impl Viewer {
    /// Whether the wheel alone zooms the picture in pane `ix` and steps with
    /// Ctrl, as the settings can have it.
    ///
    /// A video does not zoom, and a column of pages has to scroll.
    pub(crate) fn wheel_zooms(&self, lib: &Library, settings: &Settings, ix: usize) -> bool {
        settings.wheel_zooms && self.panes[ix].play.video.is_none() && !self.panes.in_column(lib, ix)
    }
}

impl Sight<'_> {
    /// Makes the pane's picture `factor` times as large around `at` in the window, whose title bar
    /// is `titlebar_h` high, for Ctrl + wheel or a pinch. A video stays as it is.
    ///
    /// Returns false for a column of pages, which grows or shrinks instead (`Strip::zoom`).
    pub(crate) fn zoom_under(
        &mut self,
        factor: f32,
        at: gpui::Point<gpui::Pixels>,
        titlebar_h: f32,
        cx: &mut Context<Rosier>,
    ) -> bool {
        if self.viewer.panes[self.ix].around.mode.is_some() {
            // A sphere's camera sees narrower (closer) or wider.
            self.zoom_sphere(Some(1.0 / factor), cx);
        } else if self.viewer.panes[self.ix].play.video.is_some() {
        } else if self.viewer.panes.in_column(self.lib, self.ix) {
            return false;
        } else {
            let at = from_pane_center(at, self.viewer.panes[self.ix].view.rect, titlebar_h);
            self.zoom(factor, at, cx);
        }
        true
    }
}

/// Handles the wheel turned over pane `ix`, or over its filmstrip, where it steps whatever the
/// settings say. It zooms, scrolls a column or steps, as the settings and the keys held say.
pub(crate) fn wheel(ix: usize, app: &mut Rosier, over_strip: bool, ev: &gpui::ScrollEvent, cx: &mut Context<Rosier>) {
    // Drawn before the panes were made fewer.
    if ix >= app.viewer.panes.len() {
        return;
    }
    let b = &mut app.base;
    if app.viewer.loupe_wheel(&b.lib, &b.settings, &b.nav, &mut b.input, &ev.delta, cx) {
        return;
    }
    if app.viewer.panes.focused != ix {
        app.viewer.set_focus(&mut b.tagging, &mut b.window, ix);
        cx.notify();
    }
    let swapped = !over_strip && app.viewer.wheel_zooms(&b.lib, &b.settings, ix);
    let held = crate::keys::shortcut(&ev.modifiers);
    if swapped && !held {
        // By whole notches, as it steps: a light swipe on a touchpad
        // reports many small moves.
        let n = b.input.notches(WheelOver::Picture(ix), &ev.delta);
        if n != 0 {
            drive::zoom_under(ix, app, 1.15_f32.powi(n), ev.position, cx);
        }
        return;
    }
    if held && !swapped {
        if let Some(factor) = wheel_factor(1.15, &ev.delta) {
            drive::zoom_under(ix, app, factor, ev.position, cx);
        }
        return;
    }
    // A column of pages scrolls with the wheel.
    if app.viewer.panes.in_column(&app.base.lib, ix) {
        let dy = match ev.delta {
            gpui::ScrollDelta::Lines(l) => -l.y * STRIP_LINE_PX,
            gpui::ScrollDelta::Pixels(d) => -f32::from(d.y),
        };
        // Scrolled back from the end, a slideshow glides on.
        app.viewer.panes[ix].reading_mut().column_mut().stopped = false;
        drive::strip(ix, app).scroll(dy, cx);
        return;
    }
    let n = app.base.input.notches(WheelOver::Picture(ix), &ev.delta);
    if n != 0 {
        // Wheel up (away from the user) goes back.
        drive::stepper(ix, app).by_hand(-n as isize, cx);
    }
}
