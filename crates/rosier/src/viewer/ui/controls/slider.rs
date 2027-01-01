//! Sliders, and drags that go on outside the thing pressed.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Context, MouseButton, MouseDownEvent, Pixels, canvas, div, px};

use crate::app::Rosier;
use crate::pointer::{self, follow_drag};
use crate::theme;
use crate::ui::DrawnAs as _;
use crate::viewer::Slider;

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
    let top = (h - theme::PILL_H - 16.0).max(8.0);
    (top, pill_w)
}

impl SliderStyle {
    /// White on glass, for the player controls.
    pub(super) fn on_glass() -> Self {
        SliderStyle {
            track: gpui::rgba(0xffffff40),
            fill: gpui::rgba(0xffffffff),
            knob: gpui::rgba(0xffffffff),
            knob_rim: gpui::rgba(0x00000000),
        }
    }
    /// Accent on chrome, for toolbars.
    pub(super) fn on_chrome() -> Self {
        SliderStyle {
            track: theme::raised_hover(),
            fill: theme::accent(),
            knob: theme::knob(),
            knob_rim: theme::knob_rim(),
        }
    }
}

/// How far a notch of the wheel over a slider moves it, of its whole length.
const WHEEL_STEP: f64 = 0.05;

/// A horizontal slider. `on_set` gets 0..=1 on click, while dragging, and for each notch of the
/// wheel over it, up to the right.
pub(crate) fn slider(
    slider: Slider,
    value: f64,
    cx: &mut Context<Rosier>,
    on_set: impl Fn(&mut Rosier, f64) + Clone + 'static,
) -> AnyElement {
    let on_wheel = on_set.clone();
    let wheel = cx.listener(move |this: &mut Rosier, ev: &gpui::ScrollEvent, _, cx| {
        let n = this.base.input.notches(crate::app::WheelOver::Slider(slider), &ev.delta);
        if n != 0 {
            on_wheel(this, (value + f64::from(n) * WHEEL_STEP).clamp(0.0, 1.0));
            cx.stop_propagation();
            cx.notify();
        }
    });
    let along = slider_along(slider, value, 0.0, SliderStyle::on_chrome(), None, false, cx, on_set);
    div().w_full().on_scroll(wheel).child(along).into_any_element()
}

/// A slider, `vertical` (0 at the bottom) or horizontal (0 at the left),
/// with `under` drawn beneath its track. It is filled from `from` to `value`.
#[expect(clippy::too_many_arguments, reason = "each slider sets all of them")]
pub(super) fn slider_along(
    slider: Slider,
    value: f64,
    from: f64,
    style: SliderStyle,
    under: Option<AnyElement>,
    vertical: bool,
    cx: &mut Context<Rosier>,
    on_set: impl Fn(&mut Rosier, f64) + Clone + 'static,
) -> AnyElement {
    let value = value.clamp(0.0, 1.0) as f32;
    let from = from.clamp(0.0, 1.0) as f32;
    let filled = gpui::relative((value - from).max(0.0));
    let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
    let b1 = bounds.clone();
    let b2 = bounds.clone();
    let set_down = on_set.clone();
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
    frame
        .id(slider.name())
        .drawn_as(move || slider.name().to_string())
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
                    let bounds = bounds.clone();
                    let on_set = on_set.clone();
                    follow_drag(
                        window,
                        view.clone(),
                        move |this| this.viewer.controls.slider == Some(slider),
                        move |this, at, _| on_set(this, frac(&bounds, at)),
                        |this, cx| {
                            this.viewer.controls.let_go_of_slider();
                            this.viewer.settle_scenes(
                                &mut this.base.lib,
                                &this.base.settings,
                                &mut this.base.record,
                                &this.base.nav,
                                &mut this.base.ingest,
                                &this.base.home,
                                &mut this.base.window,
                                &mut this.base.tagging,
                                cx,
                            );
                        },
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
                this.viewer.controls.hold(slider);
                pointer::pressed(ev.position, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
}
