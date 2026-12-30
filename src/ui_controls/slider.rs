//! Sliders, and drags that go on outside of what was pressed.

use super::PILL_H;
use crate::app::Rosier;
use crate::theme;
use crate::ui::DrawnAs as _;
use gpui::AnyElement;
use gpui::Bounds;
use gpui::Context;
use gpui::MouseButton;
use gpui::MouseDownEvent;
use gpui::MouseMoveEvent;
use gpui::Pixels;
use gpui::SharedString;
use gpui::canvas;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use std::cell::Cell;
use std::rc::Rc;

/// Colors for `slider`.
#[derive(Clone, Copy)]
pub(crate) struct SliderStyle {
    pub track: gpui::Rgba,
    pub fill: gpui::Rgba,
    pub knob: gpui::Rgba,
    pub knob_rim: gpui::Rgba,
}

/// Top and width of the glass controls in a `w`x`h` pane. The width is a
/// video's, as a picture's bar fits its buttons.
///
/// They are fixed to the bottom of the pane and must not follow the media when
/// the user zooms or pans.
pub(super) fn pill_geometry(w: f32, h: f32) -> (f32, f32) {
    let pill_w = (w - 24.0).clamp(120.0, 840.0);
    let top = (h - PILL_H - 16.0).max(8.0);
    (top, pill_w)
}

/// Follows a drag held on a slider, an A-B mark or the sidebar's edge over the
/// whole window, so one that strays off it, or past its end, still sets it.
///
/// Listening on every frame, and asking at each move whether it is `held`, also
/// catches moves that come before the next frame. `on_move` gets where the
/// pointer is while the left button is down, and where it was let go. `on_release` runs once when it is
/// let go (a button up, or a move with no button down), after `slider_held` is
/// cleared.
pub(crate) fn follow_drag(
    window: &mut gpui::Window,
    view: gpui::WeakEntity<Rosier>,
    held: impl Fn(&Rosier) -> bool + Clone + 'static,
    on_move: impl Fn(&mut Rosier, gpui::Point<Pixels>, &mut Context<Rosier>) + 'static,
    on_release: impl Fn(&mut Rosier, &mut Context<Rosier>) + Clone + 'static,
) {
    let on_move = std::rc::Rc::new(on_move);
    let (v, held_now, release, moved) = (view.clone(), held.clone(), on_release.clone(), on_move.clone());
    window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
        if phase != gpui::DispatchPhase::Bubble {
            return;
        }
        let _ = v.update(cx, |this, cx| {
            if !held_now(this) {
                return;
            }
            if ev.pressed_button == Some(MouseButton::Left) {
                this.controls.slider_at = Some(ev.position);
                moved(this, ev.position, cx);
            } else {
                this.let_go_of_slider();
                this.settle_scenes(cx);
                release(this, cx);
            }
            cx.notify();
        });
    });
    window.on_mouse_event(move |ev: &gpui::MouseUpEvent, phase, _, cx| {
        if phase == gpui::DispatchPhase::Bubble && ev.button == MouseButton::Left {
            let _ = view.update(cx, |this, cx| {
                if held(this) {
                    // The last move may not have been told.
                    if this.controls.slider_at.take().is_some_and(|at| at != ev.position) {
                        on_move(this, ev.position, cx);
                    }
                    this.let_go_of_slider();
                    this.settle_scenes(cx);
                    on_release(this, cx);
                    cx.notify();
                }
            });
        }
    });
}

impl SliderStyle {
    /// White on glass, for the player controls.
    pub fn on_glass() -> Self {
        SliderStyle {
            track: gpui::rgba(0xffffff40),
            fill: gpui::rgba(0xffffffff),
            knob: gpui::rgba(0xffffffff),
            knob_rim: gpui::rgba(0x00000000),
        }
    }
    /// Accent on chrome, for toolbars.
    pub fn on_chrome() -> Self {
        SliderStyle {
            track: theme::raised_hover(),
            fill: theme::accent(),
            knob: theme::knob(),
            knob_rim: theme::knob_rim(),
        }
    }
}

impl Rosier {
    /// A horizontal slider. `on_set` gets 0..=1 on click and while dragging.
    pub(crate) fn slider(
        &self,
        id: SharedString,
        value: f64,
        style: SliderStyle,
        under: Option<AnyElement>,
        cx: &mut Context<Self>,
        on_set: impl Fn(&mut Self, f64) + Clone + 'static,
    ) -> AnyElement {
        self.slider_along(id, value, 0.0, style, under, false, cx, on_set)
    }

    /// A slider, `vertical` (0 at the bottom) or horizontal (0 at the left),
    /// with `under` drawn beneath its track. It is filled from `from` to `value`.
    #[expect(clippy::too_many_arguments, reason = "each slider sets all of them")]
    pub(super) fn slider_along(
        &self,
        id: SharedString,
        value: f64,
        from: f64,
        style: SliderStyle,
        under: Option<AnyElement>,
        vertical: bool,
        cx: &mut Context<Self>,
        on_set: impl Fn(&mut Self, f64) + Clone + 'static,
    ) -> AnyElement {
        let value = value.clamp(0.0, 1.0) as f32;
        let from = from.clamp(0.0, 1.0) as f32;
        let filled = gpui::relative((value - from).max(0.0));
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let b2 = bounds.clone();
        let set_down = on_set.clone();
        let down_id = id.clone();
        let held_id = id.clone();
        let view = cx.entity().downgrade();
        let frac = move |b: &Rc<Cell<Bounds<Pixels>>>, at: gpui::Point<Pixels>| -> f64 {
            let b = b.get();
            let f = if vertical {
                1.0 - crate::pane::fraction_at(f32::from(at.y), f32::from(b.origin.y), f32::from(b.size.height))
            } else {
                crate::pane::fraction_at(f32::from(at.x), f32::from(b.origin.x), f32::from(b.size.width))
            };
            f64::from(f)
        };
        let track = div().relative().rounded_full().bg(style.track);
        let fill = div().absolute().rounded_full().bg(style.fill);
        let knob = div()
            .absolute()
            .size(px(12.0))
            .rounded_full()
            .bg(style.knob)
            .border_1()
            .border_color(style.knob_rim)
            .shadow_sm();
        let (frame, track, knob) = if vertical {
            (
                div().w(px(24.0)).h_full().justify_center(),
                track.w(px(4.0)).h_full().child(fill.left_0().bottom(gpui::relative(from)).w_full().h(filled)),
                knob.left(px(6.0)).bottom(gpui::relative(value)).mb(px(-6.0)),
            )
        } else {
            (
                div().h(px(24.0)).w_full(),
                track.w_full().h(px(4.0)).child(fill.top_0().left(gpui::relative(from)).h_full().w(filled)),
                knob.left(gpui::relative(value)).ml(px(-6.0)),
            )
        };
        let name = id.clone();
        frame
            .id(id)
            .drawn_as(move || name.to_string())
            .relative()
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                canvas(
                    move |b, _, _| b1.set(b),
                    // Held: the pointer is followed over the whole window, so
                    // a drag that strays off the slider, or past its end to
                    // none or full, still sets it. Listening on every frame,
                    // and asking at each move whether this slider is held,
                    // also catches moves that come before the next frame.
                    move |_, _, window, _| {
                        let held_id = held_id.clone();
                        let bounds = bounds.clone();
                        let on_set = on_set.clone();
                        follow_drag(
                            window,
                            view.clone(),
                            move |this| this.controls.slider.as_ref() == Some(&held_id),
                            move |this, at, _| on_set(this, frac(&bounds, at)),
                            |_, _| {},
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(under)
            .child(track)
            .child(knob)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    set_down(this, frac(&b2, ev.position));
                    this.controls.slider = Some(down_id.clone());
                    this.controls.slider_at = Some(ev.position);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}
