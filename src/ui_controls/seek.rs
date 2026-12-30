//! The seek bar, its frames and the A-B marks on it.

use super::{SliderStyle, follow_drag};
use crate::app::Rosier;
use crate::app::WheelOver;
use crate::assets::Icon;
use crate::i18n::clock;
use crate::i18n::t;
use crate::theme;
use crate::ui::icon;
use gpui::AnyElement;
use gpui::Bounds;
use gpui::Context;
use gpui::HoverListenerMode;
use gpui::MouseButton;
use gpui::MouseDownEvent;
use gpui::MouseMoveEvent;
use gpui::Pixels;
use gpui::SharedString;
use gpui::canvas;
use gpui::div;
use gpui::img;
use gpui::prelude::*;
use gpui::px;
use std::cell::Cell;
use std::rc::Rc;

/// The ridge of `profile` along the bottom of `b`. It is as high over the middle of
/// each stretch as that was watched, and curves from one to the next.
pub(super) fn ridge_over(profile: &[f32], b: Bounds<Pixels>) -> Option<gpui::Path> {
    let (w, h) = (f32::from(b.size.width) / profile.len() as f32, f32::from(b.size.height));
    let at = |x: f32, v: f32| b.origin + gpui::point(px(x * w), px(h * (1.0 - v)));
    let mut path = gpui::PathBuilder::fill();
    path.move_to(at(0.0, 0.0));
    path.line_to(at(0.0, *profile.first()?));
    for (k, pair) in profile.windows(2).enumerate() {
        path.curve_to(at(k as f32 + 1.0, f32::midpoint(pair[0], pair[1])), at(k as f32 + 0.5, pair[0]));
    }
    let (n, last) = (profile.len() as f32, *profile.last()?);
    path.curve_to(at(n, last), at(n - 0.5, last));
    path.line_to(at(n, 0.0));
    path.close();
    path.build().ok()
}

/// What sits on the seek bar besides the position.
///
/// It is the parts watched most, as a soft ridge just above the bar (see
/// `ridge_over`), and a notch where each chapter starts.
fn seek_marks(profile: Option<Vec<f32>>, chapters: &[f64], dur: f64, ab: Option<(f64, f64)>) -> AnyElement {
    let ridge = profile.map(|p| {
        canvas(
            |_, _, _| (),
            move |b, (), window, _| {
                if let Some(path) = ridge_over(&p, b) {
                    window.paint_path(path, gpui::rgba(0xffffff73));
                }
            },
        )
        .absolute()
        .left_0()
        .bottom(px(14.0))
        .w_full()
        .h(px(9.0))
    });
    let notches = chapters.iter().filter(|&&t| dur > 0.0 && t > 0.0 && t < dur).map(|&t| {
        div()
            .absolute()
            .top(px(8.0))
            .left(gpui::relative((t / dur) as f32))
            .w(px(2.0))
            .h(px(8.0))
            .rounded_full()
            .bg(gpui::rgba(0x000000d0))
    });
    // The A-B loop: its stretch of the track in the accent (the marks to drag
    // go over the track, see ab_marks).
    let at = |t: f64| if dur > 0.0 { (t / dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let span = match ab {
        Some((a, b)) if dur > 0.0 => Some(
            div()
                .absolute()
                // Wider than the 4 px track it lies under, so it shows past
                // the played part too.
                .top(px(7.0))
                .left(gpui::relative(at(a)))
                .w(gpui::relative(at(b) - at(a)))
                .h(px(10.0))
                .rounded_full()
                .bg(gpui::rgba(0x588fe4b0)),
        ),
        _ => None,
    };
    div().absolute().top_0().left_0().size_full().children(ridge).children(notches).children(span).into_any_element()
}

/// Width of the frame shown over the seek bar.
const PREVIEW_W: f32 = 168.0;

/// How wide "12 / 48" is at most, for `count` frames.
fn frames_w(count: usize) -> f32 {
    20.0 + 14.0 * count.to_string().len() as f32
}

impl Rosier {
    /// The seek bar of video pane `ix`, with what was watched most, the
    /// chapters, and the frame under the pointer while it hovers.
    pub(crate) fn seek_bar(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let (pos, dur) = pane.bar_time();
        // Scenes have a notch where each begins, as chapters do.
        let marks = match &pane.reel {
            Some(playing) => seek_marks(None, &playing.reel.cuts(), dur, None),
            None => seek_marks(pane.current().and_then(|i| self.lib.heat_profile(i)), &pane.chapters, dur, pane.ab),
        };
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let at = move |x: Pixels| {
            let b = bounds.get();
            crate::pane::fraction_at(f32::from(x), f32::from(b.origin.x), f32::from(b.size.width))
        };
        let preview = pane.seek_preview.at.filter(|_| dur > 0.0).map(|f| {
            div()
                .absolute()
                .bottom(px(30.0))
                .left(gpui::relative(f))
                .ml(px(-PREVIEW_W / 2.0 - 4.0))
                .p_1()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .rounded(px(theme::RADIUS))
                .bg(gpui::rgba(0x1c1c21f2))
                .border_1()
                .border_color(theme::glass_edge())
                .shadow_lg()
                .children(pane.seek_preview.image.as_ref().map(|(_, image)| {
                    let (w, h) = crate::render_images::size_of(image);
                    img(image.clone()).w(px(PREVIEW_W)).h(px(PREVIEW_W * h / w)).rounded(px(theme::R_SMALL))
                }))
                .child(div().text_xs().text_color(gpui::white()).child(clock(f64::from(f) * dur)))
        });
        div()
            .id(("seek-wrap", ix))
            .relative()
            .flex_grow_1()
            .min_w(px(40.0))
            .mx_1()
            .child(canvas(move |b, _, _| b1.set(b), |_, _, _, _| {}).absolute().size_full())
            .child(self.slider_along(
                format!("seek-{ix}").into(),
                if dur > 0.0 { pos / dur } else { 0.0 },
                // In a loop, what plays starts at A.
                pane.ab.filter(|_| dur > 0.0).map_or(0.0, |(a, _)| a / dur),
                SliderStyle::on_glass(),
                Some(marks),
                false,
                cx,
                move |this, f| this.seek_pane(ix, f),
            ))
            .children(preview)
            .children(match pane.ab_marks() {
                Some((a, b)) if dur > 0.0 => Some(self.ab_marks(ix, (a / dur) as f32, (b / dur) as f32, cx)),
                _ => None,
            })
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.controls.slider.as_ref().is_some_and(|h| h.starts_with("ab-")) {
                    return;
                }
                this.hover_seek(ix, Some(at(ev.position.x)), cx);
            }))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.hover_seek(ix, None, cx);
                }
            }))
            // Wheel over the seek bar: 5 s forward (up) or back (down).
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let n = this.notches(WheelOver::SeekBar(ix), &ev.delta);
                if n != 0 {
                    this.seek_pane_by(ix, 5.0 * f64::from(n));
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// The seek bar of an animation in pane `ix`, over its frames. The wheel over
    /// it steps through them.
    pub(super) fn frame_bar(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let n = pane.animation().map_or(1, |image| image.frame_count());
        div()
            .id(("frame-wrap", ix))
            .relative()
            .flex_grow_1()
            .min_w(px(40.0))
            .mx_1()
            .child(self.slider_along(
                format!("frames-{ix}").into(),
                pane.frames.at(n) as f64 / (n.max(2) - 1) as f64,
                0.0,
                SliderStyle::on_glass(),
                None,
                false,
                cx,
                move |this, f| {
                    if let Some(p) = this.panes.get_mut(ix) {
                        p.seek_frame(f);
                    }
                },
            ))
            .on_scroll(cx.listener(move |this, ev: &gpui::ScrollEvent, _, cx| {
                cx.stop_propagation();
                let n = this.notches(WheelOver::SeekBar(ix), &ev.delta);
                if n != 0
                    && let Some(p) = this.panes.get_mut(ix)
                {
                    p.frame_step(n > 0);
                    cx.notify();
                }
            }))
            .into_any_element()
    }

    /// The number of the frame on screen in pane `ix`, between buttons to the
    /// one before and after it.
    pub(super) fn frame_steps(&self, ix: usize, shown: bool, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.panes[ix];
        let count = pane.animation().map(|image| image.frame_count());
        let label = count.map_or_else(|| "…".into(), |n| format!("{} / {n}", pane.frames.at(n) + 1));
        let step = |forward: bool| {
            let turn = gpui::Transformation::rotate(gpui::percentage(if forward { 0.0 } else { 0.5 }));
            crate::ui::round_button(
                SharedString::from(format!("frame-{}-{ix}", if forward { "on" } else { "back" })),
                24.0,
            )
            .when(shown, |d| d.tooltip(crate::ui::tip(t("help.frame"))))
            .hover(|s| s.bg(gpui::rgba(0xffffff24)))
            .child(icon(Icon::Chevron, 14.0, gpui::rgba(0xffffffd0)).with_transformation(turn))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(p) = this.panes.get_mut(ix) {
                    p.frame_step(forward);
                }
                cx.notify();
            }))
        };
        crate::ui::control_group()
            .child(step(false))
            // As wide for the first frame as for the last, so nothing moves.
            .child(div().min_w(px(frames_w(count.unwrap_or(1)))).text_center().child(label))
            .child(step(true))
            .into_any_element()
    }

    /// The A-B loop's ends over the seek bar of pane `ix`, at fractions `a` and
    /// `b` of the video. Each is a mark in the accent with its letter above, dragged
    /// along the bar to set where the loop starts and ends.
    pub(super) fn ab_marks(&self, ix: usize, a: f32, b: f32, cx: &mut Context<Self>) -> AnyElement {
        let bounds: Rc<Cell<Bounds<Pixels>>> = Rc::new(Cell::new(Bounds::default()));
        let b1 = bounds.clone();
        let view = cx.entity().downgrade();
        let id = move |end: bool| SharedString::from(format!("ab-{}-{ix}", if end { "b" } else { "a" }));
        let mark = |end: bool, f: f32| {
            let held = id(end);
            div()
                .id(held.clone())
                .absolute()
                .top(px(-12.0))
                .left(gpui::relative(f))
                .ml(px(-8.0))
                .w(px(16.0))
                .h(px(36.0))
                .flex()
                .flex_col()
                .items_center()
                .cursor_ew_resize()
                .child(
                    div()
                        .h(px(12.0))
                        .text_size(px(11.0))
                        .line_height(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(gpui::white())
                        .child(if end { "B" } else { "A" }),
                )
                .child(div().w(px(4.0)).h(px(18.0)).rounded_full().bg(theme::accent()))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        this.controls.slider = Some(held.clone());
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                canvas(
                    move |bb, _, _| b1.set(bb),
                    // Held: followed over the whole window, as a slider is.
                    move |_, _, window, _| {
                        let held = move |this: &Rosier| {
                            this.controls.slider.as_ref().is_some_and(|h| *h == id(false) || *h == id(true))
                        };
                        let b2 = bounds.clone();
                        follow_drag(
                            window,
                            view.clone(),
                            held,
                            move |this, at, cx| {
                                let bb = b2.get();
                                let f = f64::from(crate::pane::fraction_at(
                                    f32::from(at.x),
                                    f32::from(bb.origin.x),
                                    f32::from(bb.size.width),
                                ));
                                let end = this.controls.slider.as_ref() == Some(&id(true));
                                this.drag_ab(ix, end, f, cx);
                            },
                            move |this, cx| this.ab_dropped(ix, cx),
                        );
                    },
                )
                .absolute()
                .size_full(),
            )
            .child(mark(false, a))
            .child(mark(true, b))
            .into_any_element()
    }

    /// Seeks video pane `ix` by `secs` (negative goes back).
    pub(crate) fn seek_pane_by(&mut self, ix: usize, secs: f64) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.seek_by(secs);
        }
    }

    /// Seeks video pane `ix` to the fraction `f` of its length.
    pub(crate) fn seek_pane(&mut self, ix: usize, f: f64) {
        if let Some(p) = self.panes.get_mut(ix) {
            p.seek(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ridge is drawn for any number of stretches, and none without one. The shape
    /// is in the screenshots of the controls.
    #[test]
    fn the_ridge_takes_any_number_of_stretches() {
        let place = Bounds::new(gpui::point(px(100.0), px(50.0)), gpui::size(px(400.0), px(9.0)));
        assert!([1, 2, 100].iter().all(|&n| ridge_over(&vec![0.5; n], place).is_some()));
        assert!(ridge_over(&[], place).is_none());
    }
}
