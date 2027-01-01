//! The first run, which welcomes, lets the user pick folders, and shows the
//! library being read.

use gpui::{AnyElement, Context, div, img, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;
use crate::ui::{button, icon, primary_button};

impl Rosier {
    pub(crate) fn render_onboarding(&mut self, cx: &mut Context<Self>) -> AnyElement {
        // The window's own ground first, as the library has: the glass alone
        // is see-through, and on Windows the desktop showed through it.
        div()
            .size_full()
            .bg(theme::stage())
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme::glass_fill())
                    .child(div().w(px(560.0)).child(self.onboard_folders(cx))),
            )
            .into_any_element()
    }

    fn onboard_folders(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let list: AnyElement = if self.base.ingest.picked_folders().is_empty() {
            // A drop target has to be seen: a dashed edge in the dim text
            // color, a folder in the middle, on a slightly raised ground.
            // A click on it opens the folder picker, as "Add folder" does.
            div()
                .id("onboard-drop-area")
                .cursor_pointer()
                .hover(|d| d.border_color(theme::text_dim()))
                .on_click(cx.listener(|this, _, _, cx| this.add_folders(cx)))
                .h(px(136.0))
                .rounded(px(theme::RADIUS))
                .border_2()
                .border_dashed()
                .border_color(theme::text_faint())
                .bg(theme::raised())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                // The words keep clear of the dashed edge.
                .px_8()
                .text_center()
                .text_sm()
                .text_color(theme::text_dim())
                .child(icon(Icon::Folder, 28.0, theme::text_dim()))
                .child(t("onboard.folders.none"))
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .rounded(px(theme::RADIUS))
                .bg(theme::raised())
                .children(self.base.ingest.picked_folders().to_vec().into_iter().enumerate().map(|(k, p)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .h(px(44.0))
                        .when(k > 0, |d| d.border_t_1().border_color(theme::line()))
                        .child(icon(Icon::Folder, 18.0, theme::text_dim()))
                        .child(div().flex_grow_1().text_sm().truncate().child(rosier_media::media::shown(&p)))
                        .child(button(("onboard-remove", k)).child(t("onboard.folders.remove")).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if k < this.base.ingest.picked_folders().len() {
                                    this.base.ingest.unpick_folder(k);
                                }
                                cx.notify();
                            },
                        )))
                }))
                .into_any_element()
        };
        // Folders dropped on the list are added, files are not. The list
        // lights up while something is dragged over it.
        let list = div()
            .id("onboard-drop")
            .rounded(px(theme::RADIUS))
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(theme::accent_soft()))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.viewer.dropped(
                    this.base.record.private(),
                    &mut this.base.input,
                    &mut this.base.ingest,
                    paths.paths(),
                    None,
                    cx,
                );
            }))
            .child(list);
        let can_continue = !self.base.ingest.picked_folders().is_empty();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(crate::ui::app_icon(128).map(|i| img(i).size(px(64.0)).flex_none()))
            .child(div().text_2xl().font_weight(gpui::FontWeight::SEMIBOLD).child(t("onboard.folders.title")))
            .child(div().text_color(theme::text_dim()).line_height(px(24.0)).child(t("onboard.folders.body")))
            .child(list)
            .when(crate::desktop::supported(), |d| {
                let on = self.base.window.registers_app();
                d.child(
                    div()
                        .id("onboard-register")
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(18.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(theme::R_BADGE))
                                .border_1()
                                .when(on, |b| b.bg(theme::accent()).border_color(theme::accent()))
                                .when(!on, |b| b.border_color(theme::text_faint()))
                                .when(on, |b| b.child(icon(Icon::Check, 12.0, gpui::white()))),
                        )
                        .child(t("onboard.folders.register"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.base.window.toggle_registering();
                            cx.notify();
                        })),
                )
            })
            .child(
                div()
                    .pt_2()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    // Until a folder is listed the drop area is the way to add
                    // one. Once the list takes its place, this adds more.
                    .child(div().when(can_continue, |d| {
                        d.child(
                            button("onboard-add")
                                .child(icon(Icon::Plus, 16.0, theme::text_dim()))
                                .child(t("onboard.folders.add"))
                                .on_click(cx.listener(|this, _, _, cx| this.add_folders(cx))),
                        )
                    }))
                    .child(
                        primary_button("onboard-continue", t("onboard.folders.next"))
                            .when(!can_continue, |b| b.opacity(0.4).cursor_default())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.base.ingest.picked_folders().is_empty() {
                                    this.finish_folder_step(cx);
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}
