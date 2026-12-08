//! First run: welcome, pick folders, watch the library being read.

use std::sync::{Arc, OnceLock};

use gpui::{AnyElement, Context, RenderImage, div, img, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;
use crate::ui::{button, icon, keycap, primary_button};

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
        let list: AnyElement = if self.pending_sources.is_empty() {
            // A drop target has to be seen: a dashed edge in the dim text
            // color, a folder in the middle, on a slightly raised ground.
            div()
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
                .children(self.pending_sources.clone().into_iter().enumerate().map(|(k, p)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .h(px(44.0))
                        .when(k > 0, |d| d.border_t_1().border_color(theme::line()))
                        .child(icon(Icon::Folder, 18.0, theme::text_dim()))
                        .child(div().flex_grow().text_sm().truncate().child(p.display().to_string()))
                        .child(button(("onboard-remove", k)).child(t("onboard.folders.remove")).on_click(cx.listener(
                            move |this, _, _, cx| {
                                if k < this.pending_sources.len() {
                                    this.pending_sources.remove(k);
                                }
                                cx.notify();
                            },
                        )))
                }))
                .into_any_element()
        };
        // Folders (or files, for their folder) dropped on the list are added;
        // the list lights up while something is dragged over it.
        let list = div()
            .id("onboard-drop")
            .rounded(px(theme::RADIUS))
            .drag_over::<gpui::ExternalPaths>(|style, _, _, _| style.bg(theme::accent_soft()))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| this.dropped(paths.paths(), None, cx)))
            .child(list);
        let can_continue = !self.pending_sources.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .children(app_icon().map(|i| img(i).size(px(64.0)).flex_none()))
            .child(div().text_2xl().font_weight(gpui::FontWeight::SEMIBOLD).child(t("onboard.folders.title")))
            .child(div().text_color(theme::text_dim()).line_height(px(24.0)).child(t("onboard.folders.body")))
            .child(list)
            .when(crate::desktop::supported(), |d| {
                let on = self.register_app;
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
                            this.register_app = !this.register_app;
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
                    .child(
                        button("onboard-add")
                            .child(icon(Icon::Plus, 16.0, theme::text_dim()))
                            .child(t("onboard.folders.add"))
                            .when(!can_continue, |b| b.child(keycap("Enter")))
                            .on_click(cx.listener(|this, _, _, cx| this.add_folders(cx))),
                    )
                    .child(
                        primary_button("onboard-continue", t("onboard.folders.next"))
                            .when(can_continue, |b| {
                                b.child(
                                    keycap("Enter")
                                        .bg(gpui::white().opacity(0.18))
                                        .border_color(gpui::white().opacity(0.35))
                                        .text_color(theme::on_primary()),
                                )
                            })
                            .when(!can_continue, |b| b.opacity(0.4).cursor_default())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.pending_sources.is_empty() {
                                    this.finish_folder_step(cx);
                                }
                            })),
                    ),
            )
            .into_any_element()
    }
}

/// The app icon for the first screen, decoded once at the size it is drawn
/// (64 px, twice that for high-density screens). gpui takes BGRA.
fn app_icon() -> Option<Arc<RenderImage>> {
    static ICON: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    ICON.get_or_init(|| {
        let master = image::load_from_memory(crate::assets::APP_ICON_PNG).ok()?;
        let mut rgba = master.resize_exact(128, 128, image::imageops::FilterType::Lanczos3).into_rgba8();
        for p in rgba.pixels_mut() {
            p.0.swap(0, 2);
        }
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
    })
    .clone()
}
