//! The sponsor dialog. It says what sponsoring pays for and has a button that
//! opens GitHub Sponsors in the browser. Nothing is sent from the app itself.
//! Below are the version, the copyright and the licenses.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::app::Rosier;
use crate::assets::Icon;
use crate::i18n::t;
use crate::theme;
use crate::ui::{button, dialog_card, icon, modal_backdrop, primary_button};

pub const SPONSOR_URL: &str = "https://github.com/sponsors/nao1215";
const REPO_URL: &str = "https://github.com/nao1215/rosier";
const PRIVACY_URL: &str = "https://nao1215.github.io/rosier/privacy/";
/// The copyright line, as in LICENSE.
const COPYRIGHT: &str = "© 2026 Naohiro CHIKAMATSU";

/// Where the third-party licenses are. It is THIRD_PARTY_LICENSES.html beside
/// the program (every release archive has it there), otherwise this version's
/// release page, whose archives do.
fn third_party_url() -> String {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("THIRD_PARTY_LICENSES.html")))
        .filter(|p| p.is_file());
    match beside {
        Some(p) => format!("file://{}", p.display()),
        None => format!("{REPO_URL}/releases/tag/v{}", env!("CARGO_PKG_VERSION")),
    }
}

/// The color of GitHub Sponsors' heart.
const HEART: u32 = 0xdb61a2;

impl Rosier {
    pub(crate) fn open_sponsor_page(&mut self, cx: &mut Context<Self>) {
        cx.open_url(SPONSOR_URL);
        self.show_sponsor = false;
        cx.notify();
    }

    pub(crate) fn render_sponsor(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let link = |id: &'static str, label: &'static str| {
            div().id(id).text_color(theme::accent()).cursor_pointer().hover(|s| s.underline()).child(label)
        };
        modal_backdrop("sponsor")
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_sponsor = false;
                cx.notify();
            }))
            .child(
                dialog_card("sponsor-dialog")
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(icon(Icon::HeartFill, 20.0, gpui::rgb(HEART)))
                            .child(div().text_lg().child(t("sponsor.title"))),
                    )
                    .child(div().text_sm().text_color(theme::text_dim()).child(t("sponsor.body")))
                    .child(
                        div()
                            .pt_2()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(button("sponsor-close").child(t("sponsor.close")).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.show_sponsor = false;
                                    cx.notify();
                                },
                            )))
                            .child(
                                primary_button("sponsor-open", t("sponsor.open"))
                                    .on_click(cx.listener(|this, _, _, cx| this.open_sponsor_page(cx))),
                            ),
                    )
                    // The version, who makes rosier, its license, and where
                    // the licenses of what it is built from and its source are.
                    .child(div().h(px(1.0)).bg(theme::line()))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .text_xs()
                            .text_color(theme::text_dim())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_x_3()
                                    .child(format!("Rosier {}  ·  {COPYRIGHT}", env!("CARGO_PKG_VERSION")))
                                    .child(
                                        link("about-privacy", t("about.privacy"))
                                            .on_click(cx.listener(|_, _, _, cx| cx.open_url(PRIVACY_URL))),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap_x_3()
                                    .child(t("about.license"))
                                    .child(
                                        link("sponsor-third-party", t("about.third-party"))
                                            .on_click(cx.listener(|_, _, _, cx| cx.open_url(&third_party_url()))),
                                    )
                                    .child(
                                        link("sponsor-source", t("about.source"))
                                            .on_click(cx.listener(|_, _, _, cx| cx.open_url(REPO_URL))),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }
}
