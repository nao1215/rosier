//! Asks before a folder leaves the library: its files stay on disk, but its
//! stars, favorites and playback history are forgotten with it.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::app::Rosier;
use crate::grid;
use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::{button, glass, glass_sheen, primary_button};

impl Rosier {
    /// Removes the folder the dialog asked about.
    pub(crate) fn confirm_remove_source(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.confirm_remove.take() {
            self.remove_source(id, cx);
        }
        cx.notify();
    }

    pub(crate) fn cancel_remove_source(&mut self, cx: &mut Context<Self>) {
        self.confirm_remove = None;
        cx.notify();
    }

    pub(crate) fn render_confirm_remove(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.confirm_remove?;
        let src = self.lib.sources.iter().find(|s| s.id == id)?;
        let title = tf("remove.title", &[("name", grid::source_name(src))]);
        let path = src.path.display().to_string();
        Some(
            div()
                .id("remove-source")
                .occlude()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::rgba(0x000000a8))
                .on_click(cx.listener(|this, _, _, cx| this.cancel_remove_source(cx)))
                .child(
                    glass(theme::R_PANEL)
                        .id("remove-source-dialog")
                        // Clicks inside the dialog do not close it.
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .bg(gpui::rgba(0x18181cf0))
                        .w(px(432.0))
                        .p_6()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(glass_sheen(theme::R_PANEL))
                        .child(div().text_lg().child(title))
                        .child(div().text_xs().text_color(theme::text_faint()).child(path))
                        .child(div().text_sm().text_color(theme::text_dim()).child(t("remove.body")))
                        .child(
                            div()
                                .pt_2()
                                .flex()
                                .flex_row()
                                .justify_end()
                                .gap_2()
                                .child(
                                    button("remove-source-cancel")
                                        .child(t("remove.cancel"))
                                        .on_click(cx.listener(|this, _, _, cx| this.cancel_remove_source(cx))),
                                )
                                .child(
                                    primary_button("remove-source-confirm", t("remove.confirm"))
                                        .on_click(cx.listener(|this, _, _, cx| this.confirm_remove_source(cx))),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
