//! The key or click under way, and what it began on.

use std::time::{Duration, Instant, SystemTime};

use gpui::{KeyDownEvent, Pixels, Point};

use crate::app::{WheelOver, presses};

/// Touchpad travel that counts as one wheel notch.
pub(crate) const WHEEL_NOTCH_PX: f32 = 60.0;

pub(crate) struct Input {
    /// Touchpad scrolling not yet worth a whole wheel notch, and what it was over.
    wheel_rest: (WheelOver, f32),
    /// The key pressed last, while it was not heard to go up, and whether that is heard at
    /// all (see `repeats`).
    key_down: Option<(String, Instant)>,
    keys_go_up: bool,
    /// Whether the key going down now repeats.
    key_repeats: bool,
    /// When a key or the mouse was last used, or a video or a slideshow last
    /// ran. By the clock of the PC, which goes on while it sleeps.
    used_at: SystemTime,
    /// What was on screen when a click began (see `second_press`).
    pressed_on: Option<presses::OnScreen>,
    /// Where the pointer was pressed on a tile.
    tile_pressed_at: Point<Pixels>,
    /// How often something was dropped on the window.
    drops: u64,
    /// Where the press that last closed a menu from outside went down, and the
    /// menu's name.
    ///
    /// A press on the menu's own button closes it that way first, and its click
    /// must not open it again.
    menu_closed_at: Option<(Point<Pixels>, &'static str)>,
    /// The star under the pointer, of any row of them.
    stars: crate::stars::Over,
}

impl Input {
    /// The star under the pointer, of any row of them.
    pub(crate) fn stars(&self) -> &crate::stars::Over {
        &self.stars
    }

    pub(crate) fn stars_mut(&mut self) -> &mut crate::stars::Over {
        &mut self.stars
    }

    pub(crate) fn new() -> Self {
        Self {
            wheel_rest: (WheelOver::Picture(0), 0.0),
            key_down: None,
            keys_go_up: false,
            key_repeats: false,
            used_at: SystemTime::now(),
            pressed_on: None,
            tile_pressed_at: Default::default(),
            drops: 0,
            menu_closed_at: None,
            stars: Default::default(),
        }
    }

    /// Whether `ev` is a key held down that repeats. X11 says so of none, and tells no key
    /// up between, so one that comes again at once without that repeats too. It goes
    /// for all windows, as one may open or close another.
    fn repeats(&mut self, ev: &KeyDownEvent) -> bool {
        // The longest that X11 is set to wait for the first repeat, more or less.
        const AGAIN: Duration = Duration::from_millis(700);
        let now = Instant::now();
        let last = self.key_down.replace((ev.keystroke.key.clone(), now));
        // Until any key was heard to go up, that cannot be told.
        ev.is_held
            || self.keys_go_up
                && last.is_some_and(|(key, at)| key == ev.keystroke.key && now.duration_since(at) < AGAIN)
    }

    /// Hears a key go down in any window, before whatever it is for. One press may come to
    /// more than one, as those the board beside the library leaves.
    pub(crate) fn key_goes_down(&mut self, ev: &KeyDownEvent) {
        self.key_repeats = self.repeats(ev);
    }

    /// Hears that a key went up, in any window.
    pub(crate) fn key_went_up(&mut self) {
        (self.key_down, self.keys_go_up) = (None, true);
    }

    /// Whether the key going down now repeats.
    pub(crate) fn repeats_now(&self) -> bool {
        self.key_repeats
    }

    /// Takes note that `ev`, a press outside the menu called `name`, closed it.
    /// The press may be on the menu's own button (see `click_closed`).
    pub(crate) fn menu_closed_by(&mut self, ev: &gpui::MouseDownEvent, name: &'static str) {
        self.menu_closed_at = Some((ev.position, name));
    }

    /// Whether `ev`, a click on the button of the menu called `name`, is the
    /// press that just closed that menu. The click then leaves it closed.
    pub(crate) fn click_closed(&mut self, ev: &gpui::ClickEvent, name: &'static str) -> bool {
        let closed = self.menu_closed_at.take();
        matches!(ev, gpui::ClickEvent::Mouse(m) if Some((m.down.position, name)) == closed)
    }

    /// Someone uses rosier now.
    pub(crate) fn used(&mut self) {
        self.used_at = SystemTime::now();
    }

    /// For how long nobody has. None when the clock was put back.
    pub(crate) fn unused_for(&self) -> Option<Duration> {
        self.used_at.elapsed().ok()
    }

    /// A click begins with `shown` on screen.
    pub(crate) fn click_begins(&mut self, shown: presses::OnScreen) {
        self.pressed_on = Some(shown);
    }

    /// Whether something else than `shown` was on screen as the click began.
    pub(crate) fn began_elsewhere(&self, shown: &presses::OnScreen) -> bool {
        self.pressed_on.as_ref().is_some_and(|before| before != shown)
    }

    pub(crate) fn tile_pressed(&mut self, at: Point<Pixels>) {
        self.tile_pressed_at = at;
    }

    /// Where the pointer was pressed on a tile.
    pub(crate) fn tile_pressed_at(&self) -> Point<Pixels> {
        self.tile_pressed_at
    }

    /// The number of what is dropped on the window now.
    pub(crate) fn next_drop(&mut self) -> u64 {
        self.drops += 1;
        self.drops
    }

    /// Whole wheel notches in `delta` over `over` (see `notches`). What a touchpad scrolled
    /// over something else does not count.
    pub(crate) fn notches(&mut self, over: WheelOver, delta: &gpui::ScrollDelta) -> i32 {
        if self.wheel_rest.0 != over {
            self.wheel_rest = (over, 0.0);
        }
        notches(&mut self.wheel_rest.1, delta)
    }

    /// What was scrolled until now is not the start of a notch.
    pub(crate) fn forget_scrolled(&mut self) {
        self.wheel_rest.1 = 0.0;
    }
}

/// Whole wheel notches in `delta`, up (away from the user) positive.
///
/// A mouse wheel reports lines, one notch each. A touchpad reports pixels,
/// which add up in `rest` until they make a notch, so a light swipe does not
/// skip several items.
fn notches(rest: &mut f32, delta: &gpui::ScrollDelta) -> i32 {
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

#[cfg(test)]
impl Input {
    pub(crate) fn last_used(&self) -> SystemTime {
        self.used_at
    }

    pub(crate) fn used_last_at(&mut self, at: SystemTime) {
        self.used_at = at;
    }

    pub(crate) fn key_down_mut(&mut self) -> Option<&mut (String, Instant)> {
        self.key_down.as_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn a_wheel_notch_is_one_step_and_touchpad_travel_adds_up() {
        let mut rest = 0.0;
        let lines = |y: f32| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
        let pixels = |y: f32| gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(y)));
        assert_eq!(notches(&mut rest, &lines(3.0)), 1, "a notch is one step however many lines");
        assert_eq!(notches(&mut rest, &lines(-1.0)), -1);
        assert_eq!(notches(&mut rest, &lines(0.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), 0);
        assert_eq!(notches(&mut rest, &pixels(-25.0)), -1, "75 px make one notch");
        assert_eq!(notches(&mut rest, &pixels(130.0)), 1, "-15 + 130 = 115: one notch, 55 left");
        assert_eq!(notches(&mut rest, &pixels(70.0)), 2, "55 + 70 = 125: two");
    }
}
