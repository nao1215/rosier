//! The shortcut sheet (?), with keycaps next to what they do, and only the keys
//! that work on the screen it opens over.

use crate::library::Library;
use crate::prefs::Settings;
use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::app::Rosier;
use crate::i18n::{t, tf};
use crate::navigation::Screen;
use crate::theme;
use crate::ui::{glass, glass_sheen, keycap, modal_backdrop};

/// Keys, and the text for what they do.
type Row = (&'static [&'static str], &'static str);
type Rows = Vec<Row>;

/// `groups` without the keys of a feature the settings turned off.
fn without_features_off(
    mut groups: Vec<(Option<&'static str>, Rows)>,
    features: crate::features::Features,
) -> Vec<(Option<&'static str>, Rows)> {
    use crate::features::Feature;
    let of = |label: &str| match label {
        "help.fav" => Some(Feature::Favorites),
        "help.rate" => Some(Feature::Stars),
        "side.tags" => Some(Feature::Tags),
        "board.open" | "board.add" => Some(Feature::Boards),
        _ => None,
    };
    for (_, rows) in &mut groups {
        rows.retain(|row| of(row.1).is_none_or(|feature| features.has(feature)));
    }
    groups.retain(|(_, rows)| !rows.is_empty());
    groups
}
/// The name of a group of keys that belong together, and the keys.
pub(crate) type Group = (&'static str, &'static [Row]);

const BROWSE: &[Group] = &[
    (
        "help.moving",
        &[
            (&["←", "↑", "↓", "→"], "help.move"),
            (&["PgUp", "PgDn", "Space"], "help.page"),
            (&["Home", "End"], "help.firstlast"),
            (&["Enter"], "help.open"),
            (&["Tab"], "help.sidebarfocus"),
            (&["Ctrl", "F"], "help.search"),
        ],
    ),
    (
        "help.choosing",
        &[(&["Ctrl", "Click"], "help.choose"), (&["Shift", "Click"], "help.choose-range"), (&["Esc"], "chosen.none")],
    ),
    ("help.marks", &[(&["F"], "help.fav"), (&["Ctrl", "1–5"], "help.rate"), (&["T"], "side.tags")]),
    (
        "help.view",
        &[
            (&["Ctrl", "Wheel"], "help.tiles"),
            (&["Ctrl", "B"], "help.sidebar"),
            (&["1", "2", "4"], "help.split"),
            (&["P"], "help.pip"),
        ],
    ),
    BOARD,
    APP,
];

const BOARD: Group = ("board.title", &[(&["G"], "board.open"), (&["Shift", "G"], "board.add")]);

const APP: Group = (
    "help.app",
    &[
        (&["F11"], "help.full"),
        (&["Ctrl", ","], "settings.title"),
        (&["Q"], "help.lock"),
        (&["Ctrl", "Shift", "N"], "help.private"),
    ],
);

/// The first screen's keys. Enter adds a folder (or opens the library once one
/// is added), and full screen works too.
const ONBOARDING: &[Row] = &[(&["Enter"], "help.onboard"), (&["F11"], "help.full")];

const PICTURE: &[Group] = &[
    (
        "help.moving",
        &[
            (&["←", "→"], "help.prevnext"),
            (&["PgUp", "PgDn"], "help.prevnext"),
            (&["Wheel"], "help.prevnext"),
            (&["Home", "End"], "help.firstlast"),
            (&["↑", "↓"], "help.scroll"),
            (&["Esc"], "help.back"),
        ],
    ),
    (
        "help.view",
        &[
            (&["Ctrl", "Wheel"], "help.zoom"),
            (&["0"], "help.zoomreset"),
            (&["Z"], "help.lockview"),
            (&["X"], "help.magnify"),
            (&["Ctrl", "R"], "help.turn"),
            (&["Shift", "H"], "fit.mirror"),
            (&["V"], "help.sphere"),
            (&["O"], "help.clipping"),
            (&["I"], "help.info"),
        ],
    ),
    MARKS,
    ("help.books", &[(&["B"], "help.book"), (&["Shift", "B"], "help.shift"), (&["D"], "help.bookmark")]),
    ("help.slideshow", &[(&["Space"], "help.playpause"), (&["−", "+"], "help.interval"), (&["R"], "help.playorder")]),
    PANES,
    BOARD,
    APP,
];

/// In the place of the slideshow, over an animated picture.
const ANIMATION: Group = (
    "help.animation",
    &[
        (&["Space"], "help.playpause"),
        (&[",", "."], "help.frame"),
        (&["<", ">"], "help.speed-of-animation"),
        (&["S"], "help.slideshow"),
        (&["−", "+"], "help.interval"),
        (&["R"], "help.playorder"),
    ],
);

const MARKS: Group = (
    "help.marks",
    &[
        (&["F"], "help.fav"),
        (&["Ctrl", "1–5"], "help.rate"),
        (&["T"], "side.tags"),
        (&["Delete"], "help.hide"),
        (&["Ctrl", "Z"], "help.unhide"),
    ],
);

const PANES: Group = (
    "help.panes",
    &[
        (&["1", "2", "4"], "help.split"),
        (&["Tab"], "help.nextpane"),
        (&["Y"], "help.syncview"),
        (&["E"], "help.syncsettings"),
        (&["P"], "help.pip"),
    ],
);

/// Left and Right go to the next file, not through the video, which is what `[` and `]` do.
/// Page Up and Down are its chapters and Up and Down its volume.
const VIDEO: &[Group] = &[
    ("help.moving", &[(&["←", "→"], "help.prevnextfile"), (&["Wheel"], "help.prevnext"), (&["Esc"], "help.back")]),
    (
        "help.video",
        &[
            (&["Space"], "help.playpause"),
            (&["[", "]"], "help.seek"),
            (&["PgUp", "PgDn"], "help.chapter"),
            (&[",", "."], "help.frame"),
            (&["<", ">"], "help.speed"),
            (&["R"], "help.playorder"),
            (&["Enter"], "help.scene-video"),
        ],
    ),
    (
        "help.sound",
        &[
            (&["↑", "↓"], "help.volume"),
            (&["M"], "help.mute"),
            (&["A"], "help.audio"),
            (&["C"], "help.subs"),
            (&["Wheel"], "help.wheelbar"),
        ],
    ),
    (
        "help.view",
        &[
            (&["Z"], "help.lockview"),
            (&["Ctrl", "R"], "help.turn"),
            (&["Shift", "H"], "fit.mirror"),
            (&["V"], "help.sphere"),
            (&["I"], "help.info"),
        ],
    ),
    MARKS,
    PANES,
    BOARD,
    APP,
];

/// The width of a column, and the room between two.
const COLUMN: f32 = 368.0;
const BETWEEN: f32 = 32.0;
/// The room around the list, to the edge of the window.
const AROUND: f32 = 80.0;
/// How many keys go in one column, and in two. More take a third.
const SHORT: usize = 12;
const LONG: usize = 26;

/// The height of a key, that in a long single column, and that of the name of a group, with the room over it.
const KEY: f32 = 30.0;
const TIGHT: f32 = 26.0;
const TITLE: f32 = 40.0;

fn height(group: &(Option<&'static str>, Rows)) -> f32 {
    group.1.len() as f32 * KEY + if group.0.is_some() { TITLE } else { 0.0 }
}

/// `groups` in their order, in as many columns as they need and a window `wide` has room
/// for. A group stays whole, and the longest column is as short as that allows.
fn columns(groups: Vec<(Option<&'static str>, Rows)>, wide: f32) -> Vec<Vec<(Option<&'static str>, Rows)>> {
    let keys: usize = groups.iter().map(|g| g.1.len()).sum();
    let needed = 1 + usize::from(keys > SHORT) + usize::from(keys > LONG);
    let room = ((wide - AROUND + BETWEEN) / (COLUMN + BETWEEN)) as usize;
    let count = needed.min(room).min(groups.len()).max(1);
    let heights: Vec<f32> = groups.iter().map(height).collect();
    // The lowest height that `count` columns filled one after another hold everything in.
    // It is the height of some run of groups.
    let fill = |limit: f32| {
        let (mut ends, mut at) = (Vec::new(), 0.0);
        for (k, h) in heights.iter().enumerate() {
            if at > 0.0 && at + h > limit {
                ends.push(k);
                at = 0.0;
            }
            at += h;
        }
        ends
    };
    let highest = heights.iter().copied().fold(0.0, f32::max);
    let runs = (0..heights.len()).flat_map(|a| (a..heights.len()).map(move |b| (a, b)));
    let limit = runs
        .map(|(a, b)| heights[a..=b].iter().sum::<f32>())
        .filter(|&h| h >= highest && fill(h).len() < count)
        .fold(f32::INFINITY, f32::min);
    let ends = fill(limit);
    let (mut columns, mut column) = (Vec::new(), Vec::new());
    for (k, group) in groups.into_iter().enumerate() {
        if ends.contains(&k) {
            columns.push(std::mem::take(&mut column));
        }
        column.push(group);
    }
    columns.push(column);
    columns
}

/// A key, and what it does.
fn line((keys, label): &Row, high: f32) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        // Long labels (German, Russian) wrap onto a second line instead of running into
        // the next column.
        .min_h(px(high - 2.0))
        .child(div().w(px(130.0)).flex_none().flex().flex_row().gap_1().children(keys.iter().map(|k| keycap(k))))
        .child(
            div()
                .flex_grow_1()
                .min_w_0()
                .text_sm()
                .text_color(theme::text_dim())
                .child(tf(label, &[("ctrl", crate::ui::shortcut_key())])),
        )
}

fn column(groups: &[(Option<&'static str>, Rows)], high: f32) -> gpui::Div {
    div().flex().flex_col().gap(px(high - 18.0)).w(px(COLUMN)).max_w_full().children(groups.iter().map(
        |(title, rows)| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .children(title.map(|text| {
                    div()
                        .h(px(TITLE - 14.0))
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::text())
                        .child(t(text))
                }))
                .children(rows.iter().map(|row| line(row, high)))
        },
    ))
}

/// The keys of `groups` in columns, in a window `wide`.
pub(crate) fn key_columns(groups: Vec<(Option<&'static str>, Rows)>, wide: f32) -> gpui::Div {
    let columns = columns(groups, wide);
    // A long list in one column takes less room, or more of it would have to be scrolled to.
    let long = columns.len() == 1 && columns[0].iter().map(|g| g.1.len()).sum::<usize>() > SHORT;
    let high = if long { TIGHT } else { KEY };
    div().flex().flex_row().gap(px(BETWEEN)).children(columns.iter().map(|groups| column(groups, high)))
}

/// `groups` as the lists take them.
pub(crate) fn named(groups: &[Group]) -> Vec<(Option<&'static str>, Rows)> {
    groups.iter().map(|&(title, rows)| (Some(title), rows.to_vec())).collect()
}

impl crate::viewer::Viewer {
    /// `row` as it is for what the focused pane shows, or nothing when the key does
    /// nothing there.
    fn help_row(&self, lib: &Library, settings: &Settings, (keys, label): Row) -> Option<Row> {
        let f = self.panes.focused();
        let pane = self.panes.get(f);
        let (book, scenes) =
            (pane.is_some_and(|p| p.reading.book.is_some()), pane.is_some_and(|p| p.play.reel.is_some()));
        let layout = pane.and_then(|p| p.reading.layout);
        let animation = pane.is_some_and(crate::pane::Pane::is_animation);
        let round = pane.is_some_and(|p| p.around.mode.is_some());
        let column = self.panes.in_column(lib, f);
        // The settings can give the wheel the zoom, and Ctrl + wheel the steps.
        let zooms = pane.is_some_and(|p| p.play.video.is_none()) && self.wheel_zooms(lib, settings, f);
        let label = match label {
            "help.turn" | "fit.mirror" if !self.panes.pages(lib, f).is_some_and(|p| p.turns_here()) => return None,
            "help.bookmark" if !book => return None,
            "help.shift" if !(book && layout.is_some_and(|l| l.spread && !l.vertical)) => return None,
            "help.hide" | "help.unhide" if book => return None,
            "help.sphere" if book || layout.is_some() => return None,
            "help.magnify" if animation || round => return None,
            "help.clipping" if animation || column => return None,
            "help.scroll" | "help.zoomreset" if column != (label == "help.scroll") => return None,
            "help.scene-video" if !scenes => return None,
            // Scenes are stepped through as chapters are.
            "help.chapter" | "help.prevnextfile" | "help.prevnext" if scenes => "help.scene",
            "help.prevnext" if zooms && keys == ["Wheel"] => "help.zoom",
            "help.zoom" if zooms => "help.prevnext",
            // In vertical scroll they move by a screen, and Ctrl + wheel makes the column
            // wider.
            "help.prevnext" if column && keys == ["Wheel"] => "help.scroll",
            "help.prevnext" if column => "help.page",
            "help.zoom" if column => "help.colwidth",
            // Read right to left, Left is the next page.
            "help.prevnext" if keys == ["←", "→"] && self.panes.pages(lib, f).is_some_and(|p| p.reads_rtl()) => {
                "help.rtlturn"
            }
            label => label,
        };
        Some((keys, label))
    }
}

impl Rosier {
    /// The groups of keys that work on the current screen.
    ///
    /// In the library they are the library's. In the viewer they are those of what the
    /// focused pane shows, a picture, an animation or a video. The first screen has two keys.
    pub(crate) fn help_groups(&self) -> Vec<(Option<&'static str>, Rows)> {
        let groups = match self.base.nav.screen() {
            Screen::Onboarding => vec![(None, ONBOARDING.to_vec())],
            Screen::Browse => {
                let mut groups = named(BROWSE);
                // The lists of boards and scenes have no files to choose or mark.
                if matches!(
                    &self.browser.listing().scope,
                    crate::library::Scope::Boards | crate::library::Scope::Scenes
                ) {
                    let of_files = |row: &Row| {
                        let of_choosing = matches!(row.1, "help.choose" | "help.choose-range" | "chosen.none");
                        let of_marks = matches!(row.1, "help.fav" | "help.rate" | "side.tags" | "board.add");
                        of_choosing || of_marks || matches!(row.1, "help.page" | "help.tiles")
                    };
                    groups.iter_mut().for_each(|(_, rows)| rows.retain(|row| !of_files(row)));
                    groups.retain(|(_, rows)| !rows.is_empty());
                }
                groups
            }
            Screen::Split => {
                let pane = self.viewer.panes.get(self.viewer.panes.focused());
                let video = pane.is_some_and(|p| p.play.video.is_some());
                let animation = pane.is_some_and(crate::pane::Pane::is_animation);
                let groups: Vec<Group> = if video { VIDEO } else { PICTURE }
                    .iter()
                    .map(|&group| if animation && group.0 == "help.slideshow" { ANIMATION } else { group })
                    .collect();
                let mut groups = named(&groups);
                for (_, rows) in &mut groups {
                    *rows = rows
                        .iter()
                        .filter_map(|&row| self.viewer.help_row(&self.base.lib, &self.base.settings, row))
                        .collect();
                }
                groups.retain(|(_, rows)| !rows.is_empty());
                groups
            }
        };
        without_features_off(groups, self.base.settings.features())
    }

    /// Opens the shortcut sheet at its top, or closes it.
    pub(crate) fn toggle_help(&mut self, cx: &mut Context<Self>) {
        self.shell.show_help = !self.shell.show_help;
        if self.shell.show_help {
            self.shell.close_settings(&mut self.base.window, cx);
            self.shell.help_scroll.set_offset(gpui::point(px(0.0), px(0.0)));
            self.close_menus();
        }
        cx.notify();
    }

    pub(crate) fn render_help(&mut self, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let keys = key_columns(self.help_groups(), wide);
        modal_backdrop("help")
            .p_4()
            .overflow_hidden()
            .on_click(cx.listener(|this, _, _, cx| {
                this.shell.close_help();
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
                            .track_scroll(&self.shell.help_scroll)
                            .p_6()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(div().text_lg().child(t("help.title")))
                            .child(keys)
                            .child(div().text_xs().text_color(theme::text_faint()).child(t("help.close"))),
                    ),
            )
            .into_any_element()
    }
}

impl crate::app::Shell {
    /// Scrolls the shortcut sheet with the keys that page through a list.
    /// Returns whether `key` is one of them.
    pub(crate) fn scroll_help(&mut self, key: &str) -> bool {
        let height = f32::from(self.help_scroll.bounds().size.height);
        let Some(by) = crate::ui::key_scroll(key, height) else { return false };
        crate::ui::scroll_by_key(&self.help_scroll, by);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: f32 = 1280.0;

    #[test]
    fn a_long_list_has_as_many_columns_as_there_is_room_for() {
        for groups in [BROWSE, PICTURE, VIDEO] {
            let count = if groups == BROWSE { 2 } else { 3 };
            for (wide, count) in [(WIDE, count), (1000.0, 2), (820.0, 1), (100.0, 1)] {
                let columns = columns(named(groups), wide);
                assert_eq!(columns.len(), count, "{wide}");
                assert_eq!(columns.concat(), named(groups), "whole groups in the same order");
            }
        }
        assert_eq!(columns(vec![(None, ONBOARDING.to_vec())], WIDE).len(), 1, "a short one stays in one");
    }

    /// 1280x800 is the size the window opens at. The title bar, the heading, the last line
    /// and the room around them take 210 of the 800.
    #[test]
    fn the_list_fits_the_window_it_opens_in() {
        for groups in [BROWSE, PICTURE, VIDEO] {
            let highest =
                columns(named(groups), WIDE).iter().map(|c| c.iter().map(height).sum::<f32>()).fold(0.0, f32::max);
            assert!(highest <= 590.0, "{highest}");
        }
    }

    #[test]
    fn a_key_is_in_a_list_once() {
        for groups in [BROWSE, PICTURE, VIDEO] {
            let mut seen = std::collections::HashSet::new();
            for (keys, label) in groups.iter().flat_map(|g| g.1) {
                assert!(seen.insert(keys) || *label == "help.wheelbar", "{keys:?} {label}");
            }
        }
    }
}
