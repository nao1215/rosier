//! What every key does on each screen, alone, with modifiers and under menus and dialogs.
//! `tests/fixtures/keys/` has one file for each state.
//!
//! ROSIER_WRITE_KEYS=1 writes the files again. Read the diff then. Each line is something a
//! user sees.

use crate::entries::nr;
use std::collections::BTreeMap;

use super::*;
use crate::app::PaneMenu;
use crate::library::Scope;

const PLAIN: &[&str] = &[
    "a",
    "b",
    "c",
    "d",
    "e",
    "f",
    "g",
    "h",
    "i",
    "j",
    "k",
    "l",
    "m",
    "n",
    "o",
    "p",
    "q",
    "r",
    "s",
    "t",
    "u",
    "v",
    "w",
    "x",
    "y",
    "z",
    "0",
    "1",
    "2",
    "3",
    "4",
    "5",
    "9",
    "[",
    "]",
    ",",
    ".",
    "<",
    ">",
    "-",
    "=",
    "+",
    "/",
    "?",
    "space",
    "enter",
    "escape",
    "tab",
    "backspace",
    "delete",
    "home",
    "end",
    "pageup",
    "pagedown",
    "up",
    "down",
    "left",
    "right",
    "f11",
];

/// Every key with the modifiers that make another shortcut of it.
fn all_keys() -> Vec<String> {
    let mut keys: Vec<String> = PLAIN.iter().map(|k| k.to_string()).collect();
    for with in ["shift", "secondary", "secondary-shift", "alt"] {
        keys.extend(PLAIN.iter().map(|k| format!("{with}-{k}")));
    }
    keys
}

/// All that a key can change, by name.
pub(super) fn state(h: &mut Harness) -> BTreeMap<String, String> {
    let full = h.cx.update(|window, _| window.is_fullscreen());
    let searched = h.cx.update(|window, cx| h.view.read(cx).browser.search.input().read(cx).is_focused(window));
    h.read(|r| {
        let mut s = BTreeMap::new();
        let mut put = |k: &str, v: String| _ = s.insert(k.to_string(), v);
        let name = |i: Option<EntryIx>| {
            let path = i.and_then(|i| r.base.lib.path(i)).and_then(|p| p.file_name());
            path.map_or_else(|| "-".into(), |n| n.to_string_lossy().into_owned())
        };
        put("screen", format!("{:?}", r.base.nav.screen()));
        put("full screen", full.to_string());
        put("search has the keys", searched.to_string());
        put("lists", r.browser.tiles.shown().iter().map(|&i| name(Some(nr(i.row())))).collect::<Vec<_>>().join(" "));
        put("picks", {
            let mut names: Vec<_> = r.browser.picks().files.iter().filter_map(|p| p.file_name()?.to_str()).collect();
            names.sort_unstable();
            names.join(" ")
        });
        put("set aside", {
            let of = |p: &crate::pane::Pane| name(p.current());
            r.viewer
                .panes
                .set_aside()
                .iter()
                .map(|(at, a)| format!("{at} {}", of(&a.pane)))
                .collect::<Vec<_>>()
                .join(" ")
        });
        put("selected", name(r.browser.tiles.selected()));
        put(
            "scope",
            if matches!(&r.browser.listing().scope, Scope::Folder(_)) {
                "Folder".into()
            } else {
                format!("{:?}", r.browser.listing().scope)
            },
        );
        put("focused pane", r.viewer.panes.focused().to_string());
        put("panes", format!("{} side by side {}", r.viewer.panes.len(), r.viewer.panes.split_side()));
        put("sidebar", format!("{} cursor {}", r.browser.sidebar().visible, r.browser.sidebar().cursor.is_some()));
        put("help", r.shell.help_open().to_string());
        put("settings", r.shell.settings_open().to_string());
        put("remove dialog", r.shell.asks_to_remove().to_string());
        put("folder menu", format!("{:?}", r.shell.menus.folder_menu().map(|m| (m.top, m.colors, m.cursor))));
        put("filter menu", r.shell.menus.filter_menu().is_some().to_string());
        put("tags", format!("{} {}", r.base.tagging.open.is_some(), r.base.tagging.menu.is_some()));
        put("pane menu", format!("{:?}", r.viewer.controls.menu()));
        put("layout menu", r.viewer.controls.layouts.to_string());
        put("more menu", r.viewer.controls.more.to_string());
        put("locked", r.shell.lock.covers().to_string());
        put("private", r.base.record.private().on().to_string());
        put("info", format!("{} clipping {}", r.viewer.details.info_open(), r.viewer.details.show_clipping()));
        put("in sync", format!("{} settings {}", r.viewer.panes.sync_view(), r.viewer.panes.sync_settings()));
        put("magnifier", r.viewer.magnifier.loupe().is_some().to_string());
        put("board", r.boards.stand.is_open().to_string());
        put("on the board", r.boards.board().items().len().to_string());
        put("little window", (r.viewer.pip.window().is_some() || r.viewer.pip.opening()).to_string());
        put("ratings", r.base.lib.ratings().values().map(|&n| usize::from(n)).sum::<usize>().to_string());
        put("favorites", r.base.lib.favorites().len().to_string());
        put("hidden", r.base.lib.entries().numbers().filter(|&i| r.base.lib.is_hidden(i)).count().to_string());
        put("turned", format!("{:?}", r.viewer.panes.iter().map(|p| p.turning.is_some()).collect::<Vec<_>>()));
        for (k, p) in r.viewer.panes.iter().enumerate() {
            let mut put = |what: &str, v: String| put(&format!("pane {k} {what}"), v);
            put("shows", format!("{} page {}", name(p.current()), p.reading.page));
            put("goes through", p.items.iter().map(|&i| name(Some(nr(i.row())))).collect::<Vec<_>>().join(" "));
            put("plays", format!("paused {} slideshow {} order {:?}", p.play.paused, p.play.slideshow, p.order));
            put("view", format!("{:?} zoom {} lock {}", p.view.fit, p.view.zoom, p.view.lock_view));
            put("layout", format!("{:?}", p.reading.layout.map(|l| (l.spread, l.vertical))));
            put("speed", format!("{} interval {:?}", p.play.speed, p.play.interval));
            put("sound", format!("{} muted {}", p.play.volume, p.play.muted));
            put("sphere", p.around.mode.is_some().to_string());
            put("says", p.notes.key_note.as_ref().map_or_default(|(_, text)| text.clone()));
        }
        s
    })
}

/// The differences between `before` and `after`, or None.
pub(super) fn compare(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> Option<String> {
    let was = |what: &str| before.get(what).map_or("-", |v| v);
    let gone = before.keys().filter(|what| !after.contains_key(*what)).map(|what| format!("{what}: {} > -", was(what)));
    let changed = after.iter().filter(|(what, now)| before.get(*what) != Some(now));
    let changed = changed.map(|(what, now)| format!("{what}: {} > {now}", was(what)));
    let all: Vec<String> = changed.chain(gone).collect();
    (!all.is_empty()).then(|| all.join(" | "))
}

/// Compares `lines` with the table in the file `name`, or writes that file again.
pub(super) fn keep(name: &str, lines: &str) {
    let file = rosier_media::test_dir::from_root(format!("tests/fixtures/{name}.txt"));
    if std::env::var_os("ROSIER_WRITE_KEYS").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, lines).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    let less = |a: &str, b: &str, mark: &str| {
        let there: HashSet<&str> = b.lines().collect();
        a.lines().filter(|l| !there.contains(l)).map(|l| format!("{mark} {l}\n")).collect::<String>()
    };
    let differ = less(&want, lines, "-") + &less(lines, &want, "+");
    assert!(differ.is_empty(), "{name}:\n{differ}");
}

/// Presses every key in the state `open` makes, and compares the effects with the table.
fn check(cx: &mut TestAppContext, table: &str, open: impl Fn(&mut TestAppContext) -> Harness) {
    let mut lines = String::new();
    let mut at: Option<(Harness, BTreeMap<String, String>)> = None;
    for key in all_keys() {
        let (mut h, before) = at.take().unwrap_or_else(|| {
            let mut h = open(cx);
            let before = state(&mut h);
            (h, before)
        });
        h.keys(&key);
        match compare(&before, &state(&mut h)) {
            Some(changed) => {
                lines.push_str(&format!("{key} | {changed}\n"));
                h.close();
            }
            // What changed nothing leaves the state for the next key.
            None => at = Some((h, before)),
        }
    }
    keep(&format!("keys/{table}"), &lines);
}

fn library_open(cx: &mut TestAppContext) -> Harness {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[4]);
    h.update(|r, _| r.browser.select(i));
    h
}

/// The viewer on the third of the pictures, alone.
fn viewer_open(cx: &mut TestAppContext) -> Harness {
    let mut h = library_open(cx);
    h.keys("enter");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h
}

#[gpui::test]
fn keys_on_the_first_screen(cx: &mut TestAppContext) {
    // Enter asks for folders in a dialog of the system, which a test has none of.
    check(cx, "first", |cx| Harness::open(cx, false));
}

#[gpui::test]
fn keys_on_the_library(cx: &mut TestAppContext) {
    check(cx, "library", library_open);
}

#[gpui::test]
fn keys_on_the_sidebar(cx: &mut TestAppContext) {
    check(cx, "sidebar", |cx| {
        let mut h = library_open(cx);
        h.keys("tab");
        h
    });
}

#[gpui::test]
fn keys_with_tiles_picked(cx: &mut TestAppContext) {
    check(cx, "picked", |cx| {
        let mut h = library_open(cx);
        h.update(|r, _| {
            let two: Vec<_> =
                r.browser.tiles.shown()[1..3].iter().map(|&i| r.base.lib.path(i).unwrap().to_path_buf()).collect();
            r.browser.picks_mut().files.extend(two);
        });
        h
    });
}

#[gpui::test]
fn keys_on_a_picture(cx: &mut TestAppContext) {
    check(cx, "picture", viewer_open);
}

#[gpui::test]
fn keys_on_an_empty_pane(cx: &mut TestAppContext) {
    check(cx, "empty", |cx| {
        let mut h = viewer_open(cx);
        h.keys("2");
        h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1));
        h
    });
}

#[gpui::test]
fn keys_on_a_book(cx: &mut TestAppContext) {
    check(cx, "book", |cx| {
        let mut h = library_open(cx);
        let path = h.read(|r| r.base.lib.sources()[0].path.join("comics/vol.cbz"));
        comic(&path, (0..9).map(|k| png(60, 90, k * 20)));
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(
            h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].reading.resumed).then_some(()))
                .is_some()
        );
        h.update(|r, cx| {
            r.viewer
                .reader_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    0,
                )
                .go_to_page(3, cx);
        });
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
        h
    });
}

#[gpui::test]
fn keys_under_the_tags(cx: &mut TestAppContext) {
    check(cx, "library-tags", |cx| {
        let mut h = library_open(cx);
        h.keys("t");
        assert!(h.read(|r| r.base.tagging.open.is_some()));
        h
    });
}

#[gpui::test]
fn keys_in_the_search_box(cx: &mut TestAppContext) {
    check(cx, "library-search", |cx| {
        let mut h = library_open(cx);
        h.keys("secondary-f");
        h
    });
}

/// What lies over a screen keeps the keys from what is behind it.
macro_rules! under {
    ($($name:ident, $table:literal, $base:ident, $over:expr;)*) => {$(
        #[gpui::test]
        fn $name(cx: &mut TestAppContext) {
            check(cx, $table, |cx| {
                let mut h = $base(cx);
                let over: fn(&mut Rosier, &mut gpui::Context<Rosier>) = $over;
                h.update(over);
                h
            });
        }
    )*};
}

under! {
    keys_under_the_help, "library-help", library_open, |r, cx| r.toggle_help(cx);
    keys_under_the_remove_dialog, "library-remove", library_open, |r, _| r.shell.ask_to_remove(r.base.lib.sources()[0].clone());
    keys_under_the_folder_menu, "library-folder-menu", library_open, |r, cx| {
        let dir = r.base.lib.sources()[0].path.clone();
        r.open_folder_menu(dir, point(px(40.0), px(200.0)), cx);
    };
    keys_under_the_filter_menu, "library-filter-menu", library_open, |r, _| r.shell.menus.open_filter_menu(crate::shell::Filter::Kind);
    keys_under_the_settings, "library-settings", library_open, |r, cx| r.open_settings(cx);
    keys_under_the_settings_of_the_viewer, "picture-settings", viewer_open, |r, cx| r.open_settings(cx);
    keys_under_the_help_of_the_viewer, "picture-help", viewer_open, |r, cx| r.toggle_help(cx);
    keys_under_the_fit_menu, "picture-fit-menu", viewer_open, |r, _| r.viewer.controls.open_menu(0, PaneMenu::Fit);
    keys_under_the_book_menu, "picture-book-menu", viewer_open, |r, _| r.viewer.controls.open_menu(0, PaneMenu::Book);
    keys_under_the_layout_menu, "picture-layout-menu", viewer_open, |r, _| r.viewer.controls.layouts = true;
    keys_under_the_lock, "picture-lock", viewer_open, |r, cx| r.lock(cx);
}
