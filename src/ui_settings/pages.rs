//! The pages of the settings that set something.

use std::path::PathBuf;

use gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px};

use super::{drawn_row, group, heading, row};
use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::{self, human_size, t, tf};
use crate::prefs::{FirstBook, FirstView};
use crate::theme;
use crate::ui::{DrawnAs as _, button, icon, shortcut_key};
use crate::ui_menus::menu_row;

/// The thumbnails kept on the disk, as the Library page shows them.
pub(crate) struct Thumbnails {
    /// rosier's cache, which has them in folders of their own.
    pub(crate) root: PathBuf,
    /// The bytes they take, once counted.
    pub(crate) bytes: Option<u64>,
    pub(crate) counting: bool,
    /// The page asks whether to delete them.
    pub(crate) asking: bool,
}

impl Thumbnails {
    pub(super) fn new() -> Self {
        Self { root: crate::dirs::cache_root(), bytes: None, counting: false, asking: false }
    }
}

/// A quiet button in a row.
fn small_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id)
        .h(px(30.0))
        .text_size(px(13.0))
        .text_color(theme::text())
        .bg(theme::raised())
        .border_1()
        .border_color(theme::line())
        .child(label)
}

impl Rosier {
    pub(super) fn general_page(&self, cx: &mut Context<Self>) -> Div {
        let scheme = self.choices(
            "settings-scheme",
            self.scheme_choice,
            &[
                (None, t("settings.scheme-system")),
                (Some(true), t("settings.scheme-light")),
                (Some(false), t("settings.scheme-dark")),
            ],
            cx,
            |this, choice, _| this.scheme_choice = choice,
        );
        let start = self.choices(
            "settings-start",
            self.settings.start_in_library,
            &[(false, t("settings.start-last")), (true, t("side.library"))],
            cx,
            |this, library, _| this.settings.start_in_library = library,
        );
        // What one does not do the other does, so setting either moves both.
        let zooms = self.settings.wheel_zooms;
        let what = [(false, t("settings.wheel-step")), (true, t("settings.wheel-zoom"))];
        let wheel =
            self.choices("settings-wheel", zooms, &what, cx, |this, zooms, _| this.settings.wheel_zooms = zooms);
        let with_ctrl =
            self.choices("settings-ctrl-wheel", !zooms, &what, cx, |this, zooms, _| this.settings.wheel_zooms = !zooms);
        let ctrl = tf("settings.wheel-ctrl", &[("ctrl", shortcut_key())]);
        div()
            .child(group(vec![
                row("settings-row-language", t("settings.language"), None, self.language_choice(cx)),
                row("settings-row-scheme", t("settings.scheme"), None, scheme),
                row("settings-row-start", t("settings.start"), None, start),
            ]))
            .child(heading(t("settings.wheel")))
            .child(group(vec![
                row("settings-row-wheel", t("settings.wheel-alone"), None, wheel),
                row("settings-row-ctrl-wheel", ctrl, None, with_ctrl),
            ]))
    }

    /// The language in use, and the list of them under it while it is open.
    fn language_choice(&self, cx: &mut Context<Self>) -> Div {
        let current = i18n::current();
        let name = if self.lang_system { t("lang.system") } else { i18n::LANGS[current].1 };
        let open = self.settings_window.as_ref().is_some_and(|w| w.languages);
        let close = |this: &mut Self, cx: &mut Context<Self>| {
            if let Some(window) = &mut this.settings_window {
                window.languages = false;
            }
            cx.notify();
        };
        let list = open.then(|| {
            crate::ui::menu_surface()
                .id("lang-menu")
                .drawn_as(|| "lang-menu".into())
                .occlude()
                .w(px(208.0))
                .p_1()
                .flex()
                .flex_col()
                .on_mouse_down_out(cx.listener(move |this, ev, _, cx| {
                    // Its button too: that press only closes it.
                    this.keep_from_tiles(ev, cx);
                    close(this, cx);
                }))
                // First: follow the system.
                .child(menu_row("lang-system".into(), t("lang.system").into(), self.lang_system).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.follow_system_language(cx);
                        close(this, cx);
                    },
                )))
                .child(div().my_1().h(px(1.0)).bg(theme::line()))
                .children(i18n::LANGS.iter().enumerate().map(|(i, (_, name, _))| {
                    let on = i == current && !self.lang_system;
                    menu_row(format!("lang-{i}").into(), (*name).into(), on).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.set_language(i, cx);
                            close(this, cx);
                        },
                    ))
                }))
        });
        let list = list.map(|list| {
            gpui::anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(px(8.0)).child(list)
        });
        div()
            .relative()
            .flex_none()
            .child(
                small_button("settings-language", name)
                    .child(
                        icon(Icon::Chevron, 14.0, theme::text_dim())
                            .with_transformation(gpui::Transformation::rotate(gpui::percentage(0.25))),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(window) = &mut this.settings_window {
                            window.languages = true;
                        }
                        cx.notify();
                    })),
            )
            .children(list.map(|list| div().absolute().right_0().top(px(34.0)).child(gpui::deferred(list))))
    }

    pub(super) fn books_page(&self, cx: &mut Context<Self>) -> Div {
        let first = self.settings.first_book;
        let direction = self.cards(
            "settings-direction",
            first.rtl,
            &[(true, Icon::BookRtl, t("settings.rtl")), (false, Icon::BookLtr, t("settings.ltr"))],
            cx,
            move |this, rtl, cx| this.set_first_book(FirstBook { rtl, ..first }, cx),
        );
        let view = self.cards(
            "settings-first-view",
            first.view,
            &[
                (FirstView::Single, Icon::BookOne, t("book.single")),
                (FirstView::Spread, Icon::BookPair, t("book.spread")),
                (FirstView::Vertical, Icon::BookScroll, t("book.vertical")),
            ],
            cx,
            move |this, view, cx| this.set_first_book(FirstBook { view, ..first }, cx),
        );
        let crop = self.switch("settings-crop", self.crop_margins, cx, Self::toggle_crop);
        let split = self.switch("settings-split", self.split_wide, cx, Self::toggle_split_wide);
        div()
            .child(heading(t("settings.direction")).pt_0())
            .child(direction)
            .child(heading(t("settings.first-view")))
            .child(view)
            .child(heading(t("settings.all-books")))
            .child(group(vec![
                drawn_row("settings-row-crop", Icon::BookCrop, t("book.crop"), crop),
                drawn_row("settings-row-split", Icon::BookHalves, t("book.split"), split),
            ]))
    }

    pub(super) fn library_page(&self, cx: &mut Context<Self>) -> Div {
        let Some(thumbs) = self.settings_window.as_ref().map(|w| &w.thumbnails) else { return div() };
        let ask = |asking: bool| {
            cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                if let Some(window) = &mut this.settings_window {
                    window.thumbnails.asking = asking;
                }
                cx.notify();
            })
        };
        let row = if thumbs.asking {
            let buttons = div()
                .flex()
                .flex_row()
                .flex_none()
                .gap_2()
                .child(small_button("settings-delete-cancel", t("remove.cancel")).on_click(ask(false)))
                .child(
                    small_button("settings-delete-confirm", t("settings.delete"))
                        .text_color(theme::danger())
                        .hover(|s| s.bg(theme::raised_hover()).text_color(theme::danger()))
                        .on_click(cx.listener(|this, _, _, cx| this.count_thumbnails(true, cx))),
                );
            row("settings-row-delete", t("settings.delete-ask"), Some(t("settings.delete-about").into()), buttons)
        } else {
            let size: SharedString = match thumbs.bytes {
                Some(bytes) => human_size(bytes).into(),
                None => t("settings.counting").into(),
            };
            // Nothing to delete, or not known yet.
            let button = thumbs
                .bytes
                .filter(|&bytes| bytes > 0)
                .map(|_| small_button("settings-delete", t("settings.delete")).on_click(ask(true)));
            row("settings-row-cache", t("settings.cache"), Some(size), div().flex_none().children(button))
        };
        let videos = self.switch("settings-hover-videos", self.settings.hover_videos, cx, |this, cx| {
            this.settings.hover_videos ^= true;
            this.hover_tile(None, (0, 0), cx);
        });
        let books = self.switch("settings-hover-books", self.settings.hover_books, cx, |this, cx| {
            this.settings.hover_books ^= true;
            this.hover_tile(None, (0, 0), cx);
        });
        div()
            .child(heading(t("settings.hover")).pt_0())
            .child(group(vec![
                super::row("settings-row-hover-videos", t("settings.videos"), None, videos),
                super::row("settings-row-hover-books", t("settings.books"), None, books),
            ]))
            .child(heading(t("settings.thumbnails")))
            .child(group(vec![row]))
    }

    /// Counts what the thumbnails on the disk take, in the background, after
    /// deleting them if `delete`.
    pub(super) fn count_thumbnails(&mut self, delete: bool, cx: &mut Context<Self>) {
        let Some(thumbs) = self.settings_window.as_mut().map(|w| &mut w.thumbnails) else { return };
        thumbs.asking = false;
        if thumbs.counting {
            return;
        }
        thumbs.counting = true;
        thumbs.bytes = None;
        let root = thumbs.root.clone();
        cx.spawn(async move |this, cx| {
            let count = async move {
                if delete {
                    crate::thumb::clear_cache(&root);
                }
                crate::thumb::cache_bytes(&root)
            };
            let bytes = cx.background_executor().spawn(count).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(window) = &mut this.settings_window {
                    window.thumbnails.bytes = Some(bytes);
                    window.thumbnails.counting = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn privacy_page(&self, cx: &mut Context<Self>) -> Div {
        let private = self.switch("settings-private", self.private, cx, Self::toggle_private);
        let about = tf("settings.private-about", &[("ctrl", shortcut_key())]);
        div().child(group(vec![row("settings-row-private", t("status.private"), Some(about.into()), private)]))
    }
}
