//! The shortcut sheet (?): keycaps next to what they do, in two groups.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::app::Rosier;
use crate::i18n::t;
use crate::theme;
use crate::ui::{glass, glass_sheen};

const BROWSE: &[(&[&str], &str)] = &[
    (&["←", "↑", "↓", "→"], "help.move"),
    (&["PgUp", "PgDn"], "help.page"),
    (&["Home", "End"], "help.firstlast"),
    (&["Enter"], "help.open"),
    (&["F"], "help.fav"),
    (&["Ctrl", "1–5"], "help.rate"),
    (&["Ctrl", "Wheel"], "help.tiles"),
    (&["Ctrl", "B"], "help.sidebar"),
    (&["1", "2", "4"], "help.split"),
];

const PLAYER: &[(&[&str], &str)] = &[
    (&["Space"], "help.play"),
    (&["←", "→"], "help.prevnext"),
    (&["PgUp", "PgDn"], "help.prevnext"),
    (&["Home", "End"], "help.firstlast"),
    (&["↑", "↓"], "help.scroll"),
    (&["Wheel"], "help.prevnext"),
    (&["Ctrl", "Wheel"], "help.zoom"),
    (&["0"], "help.zoomreset"),
    (&["Z"], "help.lockview"),
    (&["B"], "help.book"),
    (&["I"], "help.info"),
    (&["−", "+"], "help.interval"),
    (&["Tab"], "help.nextpane"),
    (&["Y"], "help.syncview"),
    (&["R"], "help.shuffle"),
    (&["F"], "help.fav"),
    (&["Ctrl", "1–5"], "help.rate"),
    (&["P"], "help.pip"),
    (&["F11"], "help.full"),
    (&["Esc"], "help.back"),
];

/// Keys that only do something while a video plays.
const VIDEO: &[(&[&str], &str)] = &[
    (&["[", "]"], "help.seek"),
    (&[",", "."], "help.frame"),
    (&["<", ">"], "help.speed"),
    (&["PgUp", "PgDn"], "help.chapter"),
    (&["C"], "help.subs"),
    (&["A"], "help.audio"),
    (&["↑", "↓"], "help.volume"),
    (&["Wheel"], "help.wheelbar"),
    (&["M"], "help.mute"),
];

fn keycap(k: &str) -> gpui::Div {
    div()
        .flex_none()
        .min_w(px(22.0))
        .h(px(22.0))
        .px_2()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(theme::R_SMALL))
        .bg(theme::raised())
        .border_1()
        .border_color(theme::glass_edge())
        .text_xs()
        .text_color(theme::text())
        .child(key_label(k))
}

fn group(title: &'static str, rows: &[(&[&str], &'static str)]) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w(px(340.0))
        .child(div().pb_1().text_xs().text_color(theme::text_faint()).child(t(title)))
        .children(rows.iter().map(|(keys, label)| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                // Long labels (German, Russian) wrap onto a second line
                // instead of running into the other column.
                .min_h(px(28.0))
                .child(
                    div().w(px(112.0)).flex_none().flex().flex_row().gap_1().children(keys.iter().map(|k| keycap(k))),
                )
                .child(div().flex_grow().min_w_0().text_sm().text_color(theme::text_dim()).child(t(label)))
        }))
}

/// How far Up and Down scroll the sheet.
const LINE: f32 = 36.0;

impl Rosier {
    /// Opens the shortcut sheet at its top, or closes it.
    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.show_help = !self.show_help;
        if self.show_help {
            self.help_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
        }
        cx.notify();
    }

    /// Scrolls the shortcut sheet with the keys that page through a list.
    /// Returns whether `key` is one of them.
    pub(crate) fn scroll_help(&mut self, key: &str) -> bool {
        let handle = &self.help_scroll;
        let max = f32::from(handle.max_offset().height);
        let page = (f32::from(handle.bounds().size.height) * 0.85).max(LINE);
        let y = -f32::from(handle.offset().y);
        let to = match key {
            "down" | "j" => y + LINE,
            "up" | "k" => y - LINE,
            "pagedown" | "space" => y + page,
            "pageup" => y - page,
            "home" => 0.0,
            "end" => max,
            _ => return false,
        };
        handle.set_offset(gpui::point(px(0.0), px(-to.clamp(0.0, max))));
        true
    }

    pub(crate) fn render_help(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("help")
            // Nothing under the sheet hears the pointer or the wheel.
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .overflow_hidden()
            .bg(gpui::rgba(0x000000a8))
            .on_click(cx.listener(|this, _, _, cx| {
                this.show_help = false;
                cx.notify();
            }))
            .child(
                // A reading surface: denser than the floating panels. It
                // never grows past the window below the title bar; in a
                // short window its list scrolls.
                // The sheen stays outside the scrolling list: drawn inside it,
                // its full height counted as content and let a list that fits
                // scroll anyway.
                glass(theme::R_PANEL)
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(gpui::rgba(0x18181cf0))
                    .child(glass_sheen(theme::R_PANEL))
                    .child(
                        div()
                            .id("help-sheet")
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.help_scroll)
                            .p_6()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(div().text_lg().child(t("help.title")))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_8()
                                    .child(group("help.browse", BROWSE))
                                    .child(group("help.player", PLAYER))
                                    .child(group("help.video", VIDEO)),
                            )
                            .child(div().text_xs().text_color(theme::text_faint()).child(t("help.close"))),
                    ),
            )
            .into_any_element()
    }
}

/// Key names as printed on the reader's keyboard (Strg, Entrée, …), and
/// "Wheel" in their language.
fn key_label(k: &str) -> String {
    use crate::i18n::t;
    match k {
        "Wheel" => t("key.wheel"),
        "Ctrl" => t("key.ctrl"),
        "Space" => t("key.space"),
        "Enter" => t("key.enter"),
        "Esc" => t("key.esc"),
        "PgUp" => t("key.pgup"),
        "PgDn" => t("key.pgdn"),
        "Home" => t("key.home"),
        "End" => t("key.end"),
        other => other,
    }
    .to_string()
}
