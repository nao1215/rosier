//! The speaker button and the volume over it.

use gpui::prelude::*;
use gpui::{AnyElement, Context, HoverListenerMode, div, px};

use super::bar_toggle;
use super::slider::{SliderStyle, slider_along};
use crate::app::{Rosier, WheelOver};
use crate::assets::Icon;
use crate::pane::MAX_VOLUME;
use crate::ui::DrawnAs as _;
use crate::viewer::Slider;

impl crate::viewer::Viewer {
    /// Makes the video louder (wheel up) or quieter by 5, for the wheel over
    /// the speaker or its volume.
    fn wheel_volume(
        &mut self,
        base: &mut crate::app::Base,
        ix: usize,
        ev: &gpui::ScrollEvent,
        cx: &mut Context<Rosier>,
    ) {
        cx.stop_propagation();
        let n = base.input.notches(WheelOver::Volume(ix), &ev.delta);
        if n != 0 {
            let Some(p) = self.panes.get_mut(ix) else { return };
            p.set_volume(p.volume + 5.0 * f64::from(n));
            cx.notify();
        }
    }
}

impl Rosier {
    /// The speaker: a click mutes; resting on it brings up the volume
    /// above it (see volume_column), and the wheel over either turns
    /// it up or down.
    pub(super) fn speaker(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let pane = &self.viewer.panes[ix];
        let shown = self.bar_visible(ix);
        let muted = pane.muted || pane.volume <= 0.0;
        div()
            .id(("speaker", ix))
            .relative()
            .flex_none()
            // Moving over it is not moving over the pane, which would
            // close the volume (see pointer_moved).
            .occlude()
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                // Not under an open menu of the bar, which would cover it.
                let menu = this.shell.menus.pane_menu().is_some_and(|(at, menu)| at == ix && !menu.below_top_bar());
                if *hovered && !menu && this.viewer.controls.volume != Some(ix) {
                    this.viewer.controls.volume = Some(ix);
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, ev, _, cx| this.viewer.wheel_volume(&mut this.base, ix, ev, cx)))
            .child(
                bar_toggle(
                    shown,
                    format!("mute-{ix}").into(),
                    if muted { Icon::Mute } else { Icon::Volume },
                    false,
                    // The volume above it says what it is; the tip
                    // would cover the seek bar under it.
                    (self.viewer.controls.volume != Some(ix)).then_some("help.mute"),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.viewer.toggle_mute(ix, cx))),
            )
            .children((self.viewer.controls.volume == Some(ix)).then(|| self.volume_column(ix, cx)))
            .into_any_element()
    }

    /// The volume of video pane `ix`, standing over its speaker button and
    /// touching it, so the pointer goes up onto it without leaving both.
    ///
    /// It is none at the bottom and `MAX_VOLUME` at the top, with a mark at 100
    /// (as recorded, above which it is boosted).
    fn volume_column(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let full = (100.0 / MAX_VOLUME) as f32;
        let mark = div()
            .absolute()
            .left(px(4.0))
            .w(px(16.0))
            .h(px(2.0))
            .bottom(gpui::relative(full))
            .mb(px(-1.0))
            .rounded_full()
            .bg(gpui::rgba(0xffffffa0));
        crate::ui::menu_surface()
            .id(("vol-col", ix))
            .floats_as(|| "volume".into())
            .occlude()
            .absolute()
            .left_0()
            .bottom(px(32.0))
            .w(px(32.0))
            .h(px(140.0))
            .py(px(12.0))
            .flex()
            .justify_center()
            .on_scroll(cx.listener(move |this, ev, _, cx| this.viewer.wheel_volume(&mut this.base, ix, ev, cx)))
            .child(slider_along(
                Slider::Volume(ix),
                self.viewer.panes[ix].volume / MAX_VOLUME,
                0.0,
                SliderStyle::on_chrome(),
                Some(mark.into_any_element()),
                true,
                cx,
                move |this, f| {
                    if let Some(p) = this.viewer.panes.get_mut(ix) {
                        p.set_volume(f * MAX_VOLUME);
                    }
                },
            ))
            .into_any_element()
    }
}
