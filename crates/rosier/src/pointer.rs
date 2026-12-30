//! Hiding the pointer over playing media until the mouse moves.

use std::rc::Rc;

use gpui::{App, Global, Platform};

struct Pointer(Rc<dyn Platform>);

impl Global for Pointer {}

/// Gives `hide` the platform the app runs on.
pub fn init(platform: Rc<dyn Platform>, cx: &mut App) {
    cx.set_global(Pointer(platform));
}

/// Hides the pointer until the mouse moves. Without `init`, as in tests, it
/// does nothing.
pub fn hide(cx: &App) {
    if let Some(p) = cx.try_global::<Pointer>() {
        p.0.hide_cursor_until_mouse_moves();
    }
}
