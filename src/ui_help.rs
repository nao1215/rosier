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

/// The width of a column, and the room between two.
const COLUMN: f32 = 400.0;
const BETWEEN: f32 = 32.0;
/// The room around the list, to the edge of the window.
const AROUND: f32 = 80.0;
/// A list no longer than this stays in one column.
const SHORT: usize = 12;

/// A line of the list, which is a key and what it does or the name of a group.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Title(&'static str),
    Key(Row),
}

/// The lines of `groups` in one column, or in two of about the same height in a window
/// `wide` enough. A group goes on in the second one, but its name is never the last line
/// of the first.
fn columns(groups: Vec<(Option<&'static str>, Rows)>, wide: f32) -> Vec<Vec<Line>> {
    let lines = groups
        .into_iter()
        .flat_map(|(title, rows)| title.map(Line::Title).into_iter().chain(rows.into_iter().map(Line::Key)));
    let mut first: Vec<Line> = lines.collect();
    if first.len() <= SHORT || wide < 2.0 * COLUMN + BETWEEN + AROUND {
        return vec![first];
    }
    // The first line is a name. The second column has room left there instead.
    let mut half = first.len().div_ceil(2);
    if matches!(first[half - 1], Line::Title(_)) {
        half -= 1;
    }
    let second = first.split_off(half);
    vec![first, second]
}

fn column(lines: &[Line], from_top: bool) -> gpui::Div {
    let title =
        |text: Option<&'static str>| div().h(px(26.0)).text_xs().text_color(theme::text_faint()).children(text.map(t));
    // Its keys are beside those of the first column.
    let level = (from_top && matches!(lines.first(), Some(Line::Key(_)))).then(|| title(None));
    div().flex().flex_col().gap(px(2.0)).w(px(COLUMN)).children(level).children(lines.iter().enumerate().map(
        |(k, line)| {
            match line {
                Line::Title(text) => title(Some(text)).when(k > 0, |d| d.mt_3()),
                Line::Key((keys, label)) => div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    // Long labels (German, Russian) wrap onto a second line
                    // instead of running into the other column.
                    .min_h(px(28.0))
                    .child(
                        div()
                            .w(px(128.0))
                            .flex_none()
                            .flex()
                            .flex_row()
                            .gap_1()
                            .children(keys.iter().map(|k| keycap(k))),
                    )
                    .child(
                        div()
                            .flex_grow_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(theme::text_dim())
                            .child(tf(label, &[("ctrl", crate::ui::shortcut_key())])),
                    ),
            }
        },
    ))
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
                let pane = self.panes.get(self.focused);
                let (book, scenes) = (pane.is_some_and(|p| p.book.is_some()), pane.is_some_and(|p| p.reel.is_some()));
                let used = |r: &&Row| match r.1 {
                    "help.turn" | "fit.mirror" => turns,
                    "help.shift" | "help.bookmark" => book,
                    "help.scene-video" => scenes,
                    _ => true,
                };
                if self.panes.get(self.focused).is_some_and(|p| p.video.is_some()) {
                    // Left and Right go to the next file, not through the
                    // video: [ and ] seek.
                    let player = PLAYER
                        .iter()
                        .filter(|r| !picture_only(r))
                        .filter(used)
                        .map(|&(k, l)| if k == ["←", "→"] { (k, "help.prevnextfile") } else { (k, l) })
                        .collect();
                    // Scenes are stepped through as chapters are.
                    let step = |&(k, l): &Row| (k, if scenes && l == "help.chapter" { "help.scene" } else { l });
                    let video = VIDEO.iter().filter(used).map(step).collect();
                    vec![(Some("help.player"), player), (Some("help.video"), video)]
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

    pub(crate) fn render_help(&mut self, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let columns = columns(self.help_groups(), wide);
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
                                    .gap(px(BETWEEN))
                                    .children(columns.iter().enumerate().map(|(k, lines)| column(lines, k > 0))),
                            )
                            .child(div().text_xs().text_color(theme::text_faint()).child(t("help.close"))),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 1280.0;

    #[test]
    fn a_long_list_has_two_columns_where_there_is_room() {
        let all = || vec![(Some("help.player"), PLAYER.to_vec()), (Some("help.video"), VIDEO.to_vec())];
        let one = columns(all(), 820.0);
        assert_eq!(one.len(), 1);
        let two = columns(all(), WIDE);
        assert_eq!(two.len(), 2);
        assert!(two[0].len().abs_diff(two[1].len()) <= 2);
        assert_eq!(two.concat(), one[0], "the same lines in the same order");
        assert_eq!(columns(vec![(None, ONBOARDING.to_vec())], WIDE).len(), 1, "a short one stays in one");
    }

    #[test]
    fn the_name_of_a_group_stays_with_its_keys() {
        for n in 8..PLAYER.len() {
            let groups = vec![(Some("help.player"), PLAYER[..n].to_vec()), (Some("help.video"), PLAYER[..n].to_vec())];
            let two = columns(groups, WIDE);
            assert!(!matches!(two[0].last(), Some(Line::Title(_))), "{n} keys each");
        }
    }
}
