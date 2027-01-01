//! Asks before a folder leaves the library. Its files stay on disk, but its
//! stars, favorites and playback history are forgotten with it.

use gpui::{AnyElement, Context, div, prelude::*};

use crate::app::Rosier;
use crate::i18n::{t, tf};
use crate::names::Names;
use crate::theme;
use crate::ui::{button, dialog_card, modal_backdrop, primary_button};

impl crate::shell::Shell {
    pub(crate) fn cancel_remove_source(&mut self, cx: &mut Context<Rosier>) {
        self.confirm_remove = None;
        cx.notify();
    }
}

impl crate::shell::Shell {
    pub(crate) fn render_confirm_remove(&mut self, names: Names<'_>, cx: &mut Context<Rosier>) -> Option<AnyElement> {
        let src = self.confirm_remove.as_ref()?;
        let (name, path) = names.source_words(src);
        let title = tf("remove.title", &[("name", name)]);
        Some(
            modal_backdrop("remove-source")
                .on_click(cx.listener(|this, _, _, cx| this.shell.cancel_remove_source(cx)))
                .child(
                    dialog_card("remove-source-dialog")
                        .child(div().text_lg().child(title))
                        .children(path.map(|path| div().text_xs().text_color(theme::text_faint()).child(path)))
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
                                        .on_click(cx.listener(|this, _, _, cx| this.shell.cancel_remove_source(cx))),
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

impl Rosier {
    /// Removes the folder the dialog asked about.
    pub(crate) fn confirm_remove_source(&mut self, cx: &mut Context<Self>) {
        if let Some(of) = self.shell.confirm_remove.take()
            && self.base.lib.source(of.id).is_some()
        {
            self.browser.remove_source(
                &mut self.base.lib,
                &self.base.settings,
                &self.base.record,
                &self.base.home,
                of.id,
                cx,
            );
        }
        cx.notify();
    }
}
