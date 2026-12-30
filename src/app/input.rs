//! The key or click under way, and what it began on.

use std::time::Instant;

use gpui::{Pixels, Point};

use super::{WheelOver, presses};

pub(crate) struct Input {
    /// Touchpad scrolling not yet worth a whole wheel notch, and what it was over.
    pub(crate) wheel_rest: (WheelOver, f32),
    /// The key pressed last, while it was not heard to go up, and whether that is heard at
    /// all (see `repeats`).
    pub(crate) key_down: Option<(String, Instant)>,
    pub(crate) keys_go_up: bool,
    /// Whether the key going down now repeats.
    pub(crate) key_repeats: bool,
    /// When a key or the mouse was last used, or a video or a slideshow last
    /// ran. By the clock of the PC, which goes on while it sleeps.
    pub(crate) used_at: std::time::SystemTime,
    /// What was on screen when a click began (see `second_press`).
    pub(crate) pressed_on: Option<presses::OnScreen>,
    /// Where the pointer was pressed on a tile.
    pub(crate) tile_pressed_at: Point<Pixels>,
    /// How often something was dropped on the window.
    pub(super) drops: u64,
}

impl Input {
    pub(super) fn new() -> Self {
        Self {
            wheel_rest: (WheelOver::Picture(0), 0.0),
            key_down: None,
            keys_go_up: false,
            key_repeats: false,
            used_at: std::time::SystemTime::now(),
            pressed_on: None,
            tile_pressed_at: Default::default(),
            drops: 0,
        }
    }
}
