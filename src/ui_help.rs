//! The shortcut sheet (?), with keycaps next to what they do, and only the keys
//! that work on the screen it opens over.

use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::app::{Rosier, Screen};
use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::{glass, glass_sheen, keycap, modal_backdrop};

const BROWSE: &[(&[&str], &str)] = &[
    (&["←", "↑", "↓", "→"], "help.move"),
    (&["PgUp", "PgDn"], "help.page"),
    (&["Home", "End"], "help.firstlast"),
    (&["Enter"], "help.open"),
    (&["F"], "help.fav"),
    (&["Ctrl", "1–5"], "help.rate"),
    (&["T"], "side.tags"),
    (&["Ctrl", "Click"], "help.choose"),
    (&["Shift", "Click"], "help.choose-range"),
    (&["Ctrl", "Wheel"], "help.tiles"),
    (&["Ctrl", "B"], "help.sidebar"),
    (&["Ctrl", "F"], "help.search"),
    (&["Tab"], "help.sidebarfocus"),
    (&["Ctrl", "Shift", "N"], "help.private"),
    (&["Q"], "help.lock"),
    (&["Ctrl", ","], "settings.title"),
    (&["1", "2", "4"], "help.split"),
    (&["P"], "help.pip"),
    (&["G"], "board.open"),
    (&["Shift", "G"], "board.add"),
    (&["F11"], "help.full"),
];

/// The first screen's keys. Enter adds a folder (or opens the library once one
/// is added), and full screen works too.
const ONBOARDING: &[(&[&str], &str)] = &[(&["Enter"], "help.onboard"), (&["F11"], "help.full")];

const PLAYER: &[(&[&str], &str)] = &[
    (&["Space"], "help.play"),
    (&["←", "→"], "help.prevnext"),
    (&["PgUp", "PgDn"], "help.prevnext"),
    (&["Home", "End"], "help.firstlast"),
    (&["↑", "↓"], "help.scroll"),
    (&["Wheel"], "help.prevnext"),
    (&["Ctrl", "Wheel"], "help.zoom"),
    (&["0"], "help.zoomreset"),
    (&["X"], "help.magnify"),
    (&["Z"], "help.lockview"),
    (&["Ctrl", "R"], "help.turn"),
    (&["Shift", "H"], "fit.mirror"),
    (&["Ctrl", "Shift", "N"], "help.private"),
    (&["Q"], "help.lock"),
    (&["Ctrl", ","], "settings.title"),
    (&["B"], "help.book"),
    (&["Shift", "B"], "help.shift"),
    (&["D"], "help.bookmark"),
    (&["Delete"], "help.hide"),
    (&["Ctrl", "Z"], "help.unhide"),
    (&["I"], "help.info"),
    (&["O"], "help.clipping"),
    (&["V"], "help.sphere"),
    (&["−", "+"], "help.interval"),
    (&["1", "2", "4"], "help.split"),
    (&["Tab"], "help.nextpane"),
    (&["Y"], "help.syncview"),
    (&["E"], "help.syncsettings"),
    (&["R"], "help.shuffle"),
    (&["F"], "help.fav"),
    (&["Ctrl", "1–5"], "help.rate"),
    (&["P"], "help.pip"),
    (&["G"], "board.open"),
    (&["Shift", "G"], "board.add"),
    (&["F11"], "help.full"),
    (&["Esc"], "help.back"),
];

/// Keys that only do something while a video plays.
const VIDEO: &[(&[&str], &str)] = &[
    (&["[", "]"], "help.seek"),
    (&[",", "."], "help.frame"),
    (&["<", ">"], "help.speed"),
    (&["PgUp", "PgDn"], "help.chapter"),
    (&["Enter"], "help.scene-video"),
    (&["C"], "help.subs"),
    (&["A"], "help.audio"),
    (&["↑", "↓"], "help.volume"),
    (&["Wheel"], "help.wheelbar"),
    (&["M"], "help.mute"),
];

/// Those that also work on an animated picture.
const ANIMATION: &[(&[&str], &str)] = &[(&[",", "."], "help.frame"), (&["<", ">"], "help.speed-of-animation")];

type Row = (&'static [&'static str], &'static str);
type Rows = Vec<Row>;

/// Whether `row` of the player is one that only pictures and books use. A video
/// takes these keys for chapters and volume, has no first or last, and does not
/// zoom.
fn picture_only(row: &Row) -> bool {
    matches!(row.1, "help.firstlast" | "help.scroll" | "help.zoom" | "help.zoomreset" | "help.magnify")
        || (row.1 == "help.prevnext" && row.0 == ["PgUp", "PgDn"])
}

fn group(title: Option<&'static str>, rows: Rows) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w(px(356.0))
        .children(title.map(|title| div().pb_1().text_xs().text_color(theme::text_faint()).child(t(title))))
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
                    div().w(px(128.0)).flex_none().flex().flex_row().gap_1().children(keys.iter().map(|k| keycap(k))),
                )
                .child(
                    div()
                        .flex_grow_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(theme::text_dim())
                        .child(tf(label, &[("ctrl", crate::ui::shortcut_key())])),
                )
        }))
}

impl Rosier {
    /// The groups of keys that work on the current screen.
    ///
    /// In the library they are the library's. In the viewer they are the
    /// player's, and a video's or an animation's while the focused pane plays one. On the first
    /// screen there is full screen alone.
    pub(crate) fn help_groups(&self) -> Vec<(Option<&'static str>, Rows)> {
        match self.screen {
            Screen::Onboarding => vec![(None, ONBOARDING.to_vec())],
            Screen::Browse => vec![(Some("help.browse"), BROWSE.to_vec())],
            Screen::Split => {
                let turns = self.turns_here(self.focused);
                let used = |r: &&Row| turns || !matches!(r.1, "help.turn" | "fit.mirror");
                if self.panes.get(self.focused).is_some_and(|p| p.video.is_some()) {
                    // Left and Right go to the next file, not through the
                    // video: [ and ] seek.
                    let player = PLAYER
                        .iter()
                        .filter(|r| !picture_only(r))
                        .filter(used)
                        .map(|&(k, l)| if k == ["←", "→"] { (k, "help.prevnextfile") } else { (k, l) })
                        .collect();
                    vec![(Some("help.player"), player), (Some("help.video"), VIDEO.to_vec())]
                } else {
                    // Read right to left, Left is the next page; in vertical
                    // scroll, Ctrl + wheel makes the column wider.
                    let (rtl, column) = (self.reads_rtl(self.focused), self.strip_at(self.focused).is_some());
                    // The settings can give the wheel the zoom, and Ctrl +
                    // wheel the steps.
                    let zooms = self.wheel_zooms(self.focused);
                    let player = PLAYER
                        .iter()
                        .filter(used)
                        .map(|&(k, l)| match l {
                            "help.prevnext" if zooms && k == ["Wheel"] => (k, "help.zoom"),
                            "help.zoom" if zooms => (k, "help.prevnext"),
                            "help.prevnext" if rtl && k == ["←", "→"] => (k, "help.rtlturn"),
                            "help.zoom" if column => (k, "help.colwidth"),
                            _ => (k, l),
                        })
                        .collect();
                    let animation = self.panes.get(self.focused).is_some_and(crate::pane::Pane::is_animation);
                    let more = animation.then(|| (Some("help.animation"), ANIMATION.to_vec()));
                    std::iter::once((Some("help.player"), player)).chain(more).collect()
                }
            }
        }
    }

    /// Opens the shortcut sheet at its top, or closes it.
    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.show_help = !self.show_help;
        if self.show_help {
            self.close_settings(cx);
            self.help_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            self.close_menus();
        }
        cx.notify();
    }

    /// Scrolls the shortcut sheet with the keys that page through a list.
    /// Returns whether `key` is one of them.
    pub(crate) fn scroll_help(&mut self, key: &str) -> bool {
        let height = f32::from(self.help_scroll.bounds().size.height);
        let Some(by) = crate::ui::key_scroll(key, height) else { return false };
        crate::ui::scroll_by_key(&self.help_scroll, by);
        true
    }

    pub(crate) fn render_help(&mut self, cx: &mut Context<Self>) -> AnyElement {
        modal_backdrop("help")
            .p_4()
            .overflow_hidden()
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
                    .bg(theme::card())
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
                                    .children(self.help_groups().into_iter().map(|(title, rows)| group(title, rows))),
                            )
                            .child(div().text_xs().text_color(theme::text_faint()).child(t("help.close"))),
                    ),
            )
            .into_any_element()
    }
}
