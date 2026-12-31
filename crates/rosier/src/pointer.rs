//! Hiding the pointer over playing media until the mouse moves, and following a drag.

use std::rc::Rc;

use gpui::{App, Context, DispatchPhase, Global, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Platform, Point};

use crate::app::Rosier;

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

/// Where the pointer pressed what it drags, or was followed to last.
struct Followed(Point<Pixels>);

impl Global for Followed {}

/// Takes note that what `follow_drag` follows was pressed at `at`.
pub(crate) fn pressed(at: Point<Pixels>, cx: &mut App) {
    cx.set_global(Followed(at));
}

/// Follows a drag held on a slider, an A-B mark, or the edge of the sidebar or the board over the
/// whole window, so one that strays off it, or past its end, still sets it. Its press is told to
/// `pressed`.
///
/// Listening on every frame, and asking at each move whether it is `held`, also
/// catches moves that come before the next frame. `on_move` gets where the
/// pointer is while the left button is down, and where it was let go. `on_release` runs once when
/// it is let go (a button up, or a move with no button down).
pub(crate) fn follow_drag(
    window: &mut gpui::Window,
    view: gpui::WeakEntity<Rosier>,
    held: impl Fn(&Rosier) -> bool + Clone + 'static,
    on_move: impl Fn(&mut Rosier, Point<Pixels>, &mut Context<Rosier>) + 'static,
    on_release: impl Fn(&mut Rosier, &mut Context<Rosier>) + Clone + 'static,
) {
    let on_move = Rc::new(on_move);
    let (v, held_now, release, moved) = (view.clone(), held.clone(), on_release.clone(), on_move.clone());
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if phase != DispatchPhase::Bubble {
            return;
        }
        let _ = v.update(cx, |this, cx| {
            if !held_now(this) {
                return;
            }
            if ev.pressed_button == Some(MouseButton::Left) {
                pressed(ev.position, cx);
                moved(this, ev.position, cx);
            } else {
                release(this, cx);
            }
            cx.notify();
        });
    });
    window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
        if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
            let _ = view.update(cx, |this, cx| {
                if held(this) {
                    // The last move may not have been told.
                    if cx.try_global::<Followed>().is_some_and(|last| last.0 != ev.position) {
                        on_move(this, ev.position, cx);
                    }
                    on_release(this, cx);
                    cx.notify();
                }
            });
        }
    });
}
