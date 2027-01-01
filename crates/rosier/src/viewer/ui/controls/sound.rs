//! The speaker button and the volume over it.

use gpui::prelude::*;
use gpui::{AnyElement, Context, HoverListenerMode, div, px};

use super::bar_toggle;
use super::slider::{SliderStyle, slider_along};
use crate::app::{Rosier, WheelOver};
use crate::assets::Icon;
use crate::pane::MAX_VOLUME;
use crate::ui::DrawnAs as _;
use crate::viewer::jobs_on_a_pane::Film;
use crate::viewer::{Slider, Viewer};

/// The volume of video pane `ix`, standing over its speaker button and
/// touching it, so the pointer goes up onto it without leaving both.
///
/// It is none at the bottom and `MAX_VOLUME` at the top, with a mark at 100
/// (as recorded, above which it is boosted).
fn volume_column(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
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
        .on_scroll(cx.listener(move |this, ev, _, cx| {
            this.viewer
                .film_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    &mut this.base.input,
                    ix,
                )
                .wheel_volume(ev, cx);
        }))
        .child(slider_along(
            Slider::Volume(ix),
            viewer.panes[ix].play.volume / MAX_VOLUME,
            0.0,
            SliderStyle::on_chrome(),
            Some(mark.into_any_element()),
            true,
            cx,
            move |this, f| {
                if let Some(p) = this.viewer.panes.get_mut(ix) {
                    p.play_mut().set_volume(f * MAX_VOLUME);
                }
            },
        ))
        .into_any_element()
}

/// The speaker: a click mutes; resting on it brings up the volume
/// above it (see volume_column), and the wheel over either turns
/// it up or down.
pub(super) fn speaker(viewer: &Viewer, ix: usize, cx: &mut Context<Rosier>) -> AnyElement {
    let pane = &viewer.panes[ix];
    let muted = pane.play.muted || pane.play.volume <= 0.0;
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
            let menu = this.viewer.controls.menu().is_some_and(|(at, menu)| at == ix && !menu.below_top_bar());
            if *hovered && !menu && this.viewer.controls.volume != Some(ix) {
                this.viewer.controls.volume = Some(ix);
                cx.notify();
            }
        }))
        .on_scroll(cx.listener(move |this, ev, _, cx| {
            this.viewer
                .film_of(
                    &mut this.base.lib,
                    &this.base.settings,
                    &mut this.base.record,
                    &this.base.nav,
                    &mut this.base.ingest,
                    &this.base.home,
                    &mut this.base.window,
                    &mut this.base.tagging,
                    &mut this.base.input,
                    ix,
                )
                .wheel_volume(ev, cx);
        }))
        .child(
            bar_toggle(
                format!("mute-{ix}").into(),
                if muted { Icon::Mute } else { Icon::Volume },
                false,
                // The volume above it says what it is; the tip
                // would cover the seek bar under it.
                (viewer.controls.volume != Some(ix)).then_some("help.mute"),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(p) = this.viewer.panes.get_mut(ix) {
                    p.play_mut().toggle_mute();
                    cx.notify();
                }
            })),
        )
        .children((viewer.controls.volume == Some(ix)).then(|| volume_column(viewer, ix, cx)))
        .into_any_element()
}

impl Film<'_> {
    /// Makes the video louder (wheel up) or quieter by 5, for the wheel over
    /// the speaker or its volume.
    fn wheel_volume(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Rosier>) {
        cx.stop_propagation();
        let n = self.input.notches(WheelOver::Volume(self.ix), &ev.delta);
        if n != 0 {
            let Some(p) = self.viewer.panes.get_mut(self.ix) else { return };
            let volume = p.play.volume + 5.0 * f64::from(n);
            p.play_mut().set_volume(volume);
            cx.notify();
        }
    }
}
