//! The sidebar's folders and their colors.

use super::*;

#[gpui::test]
fn a_deep_folder_opens_the_sidebar_folders_above_it_and_can_show_only_its_own_files(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let day2 = trip.join("day2");
    assert!(h.read(|r| r.browser.sidebar().open.is_empty()), "subfolders start closed");
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert_eq!(
        h.read(|r| r.browser.sidebar().open.clone()),
        HashSet::from([trip.clone()]),
        "only the folders between it and its source open"
    );
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 7);
    h.update(|r, _| {
        r.browser.list_subfolders(Subfolders::Excluded);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 6, "day2's picture is left out");
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert_eq!(h.read(|r| r.browser.subfolders()), Subfolders::Included, "the choice lasts until the next folder");
    // The folder a restart opens on is listed too, with its subfolders.
    h.update(|r, _| {
        r.browser.list_subfolders(Subfolders::Excluded);
        r.save_session();
    });
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Folder(day2));
    assert_eq!(
        h.read(|r| (r.browser.sidebar().open.clone(), r.browser.subfolders())),
        (HashSet::from([trip]), Subfolders::Included)
    );
}

#[gpui::test]
fn the_keys_walk_the_sidebar_tree_as_in_vs_code(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (pngs, trip, day2) = (src.join("pngs"), src.join("trip"), src.join("trip").join("day2"));
    let start = h.read(|r| r.browser.listing().scope.clone());
    let at = |h: &mut Harness| h.read(|r| r.browser.sidebar().cursor.clone());
    h.keys("tab");
    assert_eq!(at(&mut h), Some(start.clone()), "Tab starts on the list shown");
    h.keys("end");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())));
    h.keys("right");
    assert!(h.read(|r| r.browser.sidebar().open.contains(&trip)), "Right opens a closed folder");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())), "and stays on it");
    h.keys("right");
    assert_eq!(at(&mut h), Some(Scope::Folder(day2)), "then goes to its first subfolder");
    h.keys("left");
    assert_eq!(at(&mut h), Some(Scope::Folder(trip.clone())), "Left goes up from a folder with none");
    h.keys("left");
    assert!(h.read(|r| !r.browser.sidebar().open.contains(&trip)), "then closes the open folder");
    h.keys("left");
    assert_eq!(at(&mut h), Some(Scope::Folder(src)), "and goes up to the library folder");
    h.keys("down");
    assert_eq!(at(&mut h), Some(Scope::Folder(pngs.clone())));
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), start, "moving does not change the grid");
    h.keys("enter");
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.sidebar().cursor.clone())),
        (Scope::Folder(pngs.clone()), Some(Scope::Folder(pngs)))
    );
    // Back to the tiles: the arrows select tiles again.
    h.keys("tab right");
    assert_eq!(h.read(|r| (r.browser.sidebar().cursor.clone(), r.browser.tiles.selected().is_some())), (None, true));
    // Ctrl+B hides the sidebar, and Tab leaves the keys with the tiles.
    h.keys("ctrl-b tab");
    assert_eq!(at(&mut h), None);
}

#[gpui::test]
fn the_sidebar_cursor_and_tree_stay_right_after_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (trip, day2) = (src.join("trip"), src.join("trip").join("day2"));
    // With the cursor on day2, closing trip with its arrow moves the cursor
    // up to trip, which is still listed.
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    h.keys("tab");
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Folder(day2.clone())));
    h.update(|r, _| r.browser.sidebar.toggle_folder(&r.base.lib, &trip));
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Folder(trip.clone())));
    // day2 shown again (a drop of the same folder) opens trip again.
    h.update(|r, cx| r.set_scope(Scope::Folder(day2.clone()), cx));
    assert!(h.read(|r| r.browser.sidebar().open.contains(&trip)), "the folders above it open again");
    // A row clicked while the sidebar has the keys takes the cursor.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Favorites));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    // Hidden with the mouse, the sidebar gives the arrows back to the tiles.
    h.update(|r, _| r.browser.sidebar_mut().visible = false);
    h.keys("right");
    assert_eq!(
        h.read(|r| (r.browser.sidebar().cursor.clone(), r.browser.tiles.selected().is_some())),
        (Some(Scope::Folder(trip)), true),
        "Right selects a tile and leaves the hidden sidebar's cursor alone"
    );
}

#[gpui::test]
fn a_folder_sharing_a_row_puts_the_sidebar_cursor_on_that_row(cx: &mut TestAppContext) {
    use crate::db::Source;
    use crate::library::Index;
    use crate::library::tests::entry;
    use rosier_media::media::Kind;
    let mut h = Harness::open(cx, true);
    let (s, year, trip) = (PathBuf::from("/s"), PathBuf::from("/s/2024"), PathBuf::from("/s/2024/trip"));
    h.update(|r, cx| {
        let items = vec![
            entry(1, "/s/2024/trip/day1/1.jpg", Kind::Image, 1, 1),
            entry(2, "/s/2024/trip/day2/2.jpg", Kind::Image, 1, 1),
        ];
        let sources = vec![Source { id: 1, path: s.clone() }];
        r.replace_library(
            crate::library::Fresh::Early {
                sources: sources.clone(),
                index: Index::build(&sources, items),
                favorites: vec![],
                excluded: vec![],
            },
            None,
            cx,
        );
    });
    // 2024 holds only trip, so the row "2024/trip" stands for both. 2024
    // opened from the status bar puts the cursor there, not on the source.
    h.update(|r, cx| r.set_scope(Scope::Folder(year.clone()), cx));
    h.keys("tab");
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Folder(trip)));
}

/// The sidebar keeps its scroll position across a visit to the viewer.
#[gpui::test]
fn the_sidebar_keeps_its_scroll_after_the_viewer(cx: &mut TestAppContext) {
    let dir = TempDir::new("sidebar-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    // Wheel down over the folder list.
    let at = point(px(80.0), px(300.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    for _ in 0..5 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
    }
    h.settle();
    let before = h.read(|r| r.browser.sidebar().scroll.offset().y);
    assert!(before < px(0.0));
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    h.update(|r, cx| r.screens().browse(None, cx));
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().scroll.offset().y), before);
}

#[gpui::test]
fn help_and_the_sidebar_keys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("?");
    assert!(h.read(|r| r.shell.help_open()));
    // Only the library's keys over the library.
    let titles = |r: &Rosier| r.help_groups().into_iter().filter_map(|(t, _)| t).collect::<Vec<_>>();
    let shown = h.read(titles);
    assert!(shown.contains(&"help.choosing") && !shown.contains(&"help.panes"), "{shown:?}");
    // The sheet keeps the keys: nothing behind it moves or gets stars.
    let before = h.read(|r| (r.browser.tiles.selected(), r.base.nav.screen(), r.browser.sidebar().visible));
    h.keys("pagedown end right down ctrl-3 ctrl-b enter");
    assert_eq!(h.read(|r| (r.browser.tiles.selected(), r.base.nav.screen(), r.browser.sidebar().visible)), before);
    assert!(h.read(|r| r.base.lib.ratings().is_empty()));
    h.keys("escape");
    assert!(h.read(|r| !r.shell.help_open()));
    h.keys("ctrl-b");
    assert!(h.read(|r| !r.browser.sidebar().visible));
    h.keys("ctrl-b");
}

#[gpui::test]
fn hiding_and_removing_folders(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pngs = h.read(|r| r.base.lib.sources()[0].path.join("pngs"));
    h.update(|r, cx| r.set_scope(Scope::Folder(pngs.clone()), cx));
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, pngs.clone(), true, cx));
    assert_eq!(h.read(|r| (r.base.lib.entries().len(), r.browser.listing().scope.clone())), (8, Scope::All));
    assert_eq!(h.read(|r| r.base.lib.excluded().to_vec()), vec![pngs.clone()]);
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, pngs, false, cx));
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11);
    let id = h.read(|r| r.base.lib.sources()[0].id);
    // The folder's × asks first. Esc keeps the folder, and the keys pressed
    // while the dialog is open do nothing behind it.
    h.update(|r, _| r.shell.ask_to_remove(r.base.lib.source(id).unwrap().clone()));
    let selected = h.read(|r| r.browser.tiles.selected());
    h.keys("right end escape");
    assert_eq!(
        h.read(|r| (r.shell.asks_to_remove(), r.browser.tiles.selected(), r.base.lib.sources().len())),
        (false, selected, 1)
    );
    // Enter removes it.
    h.update(|r, _| r.shell.ask_to_remove(r.base.lib.source(id).unwrap().clone()));
    h.keys("enter");
    assert!(!h.read(|r| r.shell.asks_to_remove()));
    assert!(h.wait_for(|r| r.base.lib.sources().is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| (r.base.lib.entries().len(), r.base.nav.screen())), (0, Screen::Browse));
}

/// A folder that goes away (a drive taken out) is marked in the sidebar and
/// named in a note, and the mark goes when it is back.
#[gpui::test]
fn a_missing_folder_is_marked_until_it_is_back(cx: &mut TestAppContext) {
    use crate::library::SourceIssue;
    let mut h = Harness::open(cx, true);
    let (id, src) = h.read(|r| (r.base.lib.sources()[0].id, r.base.lib.sources()[0].path.clone()));
    let away = src.with_file_name("Pictures-away");
    std::fs::rename(&src, &away).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let issue = h.wait_for(|r| r.base.lib.source_issues().get(&id).copied());
    assert_eq!(issue, Some(SourceIssue::Missing));
    let note = h.read(|r| r.base.ingest.note().cloned()).unwrap_or_default();
    assert!(note.contains("Pictures"), "{note}");
    std::fs::rename(&away, &src).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.source_issues().is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.entries().len()), 11);
}

/// Ctrl+B on the first screen, which has no sidebar, does not hide it. It was
/// hidden unseen, and the library opened without it.
#[gpui::test]
fn the_first_screen_does_not_hide_the_sidebar(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    assert!(h.read(|r| r.base.nav.onboarding() && r.browser.sidebar().visible));
    h.keys(if cfg!(target_os = "macos") { "cmd-b" } else { "ctrl-b" });
    assert!(h.read(|r| r.browser.sidebar().visible));
}

/// Dragging the gap between the sidebar and the tiles sets the sidebar's
/// width, within its limits, and the next start keeps it.
#[gpui::test]
fn dragging_the_sidebar_edge_sets_its_width(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    // A little right of the gap's middle: the drag goes by how far the
    // pointer moves, not by where it was pressed.
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 6.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    h.cx.simulate_mouse_move(point(px(x + 60.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_W + 60.0);
    h.cx.simulate_mouse_move(point(px(x + 900.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_MAX);
    h.cx.simulate_mouse_move(point(px(x - 900.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_MIN);
    h.cx.simulate_mouse_move(point(px(x - 30.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_W - 30.0);
    h.cx.simulate_mouse_up(point(px(x - 30.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert!(h.read(|r| r.browser.sidebar().drag.is_none()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_W - 30.0);
}

/// Dragged well past its narrowest width and let go, the sidebar closes as its
/// button closes it. Opened again, it has the width it had before.
#[gpui::test]
fn dragging_the_sidebar_edge_far_left_closes_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 4.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    // Just past the narrowest width: it stays open, at that width.
    h.cx.simulate_mouse_move(point(px(x - 60.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert_eq!(h.read(|r| (r.browser.sidebar().visible, r.browser.sidebar().width)), (true, crate::theme::SIDEBAR_MIN));
    h.cx.simulate_mouse_move(point(px(x - 200.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    assert!(h.read(|r| r.browser.sidebar().visible), "it closes when let go, not while dragged");
    h.cx.simulate_mouse_up(point(px(x - 200.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert!(h.read(|r| !r.browser.sidebar().visible && r.browser.sidebar().drag.is_none()));
    h.update(|r, cx| {
        r.browser.sidebar_mut().visible = true;
        cx.notify();
    });
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_W, "back at the width before the drag");
}

/// Let go short of the closing point, the sidebar stays at its narrowest.
#[gpui::test]
fn a_sidebar_let_go_just_past_its_narrowest_stays_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    let (x, y) = (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 4.0, 300.0);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    h.cx.simulate_mouse_move(point(px(x - 100.0), px(y)), Some(gpui::MouseButton::Left), none);
    h.settle();
    h.cx.simulate_mouse_up(point(px(x - 100.0), px(y)), gpui::MouseButton::Left, none);
    h.settle();
    assert_eq!(h.read(|r| (r.browser.sidebar().visible, r.browser.sidebar().width)), (true, crate::theme::SIDEBAR_MIN));
}

/// A narrow window takes the dragged width back from the sidebar, down to
/// its default width, and gives it back when it widens again.
#[gpui::test]
fn a_narrow_window_takes_dragged_width_back_from_the_sidebar(cx: &mut TestAppContext) {
    use crate::theme::{GRID_MIN_W, GUTTER, SIDEBAR_MAX, SIDEBAR_W};
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.browser.sidebar_mut().width = SIDEBAR_MAX;
        cx.notify();
    });
    h.cx.simulate_resize(gpui::size(px(640.0), px(600.0)));
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().shown_width), 640.0 - 3.0 * GUTTER - GRID_MIN_W);
    h.cx.simulate_resize(gpui::size(px(400.0), px(600.0)));
    h.settle();
    assert_eq!(h.read(|r| r.browser.sidebar().shown_width), SIDEBAR_W);
    h.cx.simulate_resize(gpui::size(px(1400.0), px(900.0)));
    h.settle();
    assert_eq!(h.read(|r| (r.browser.sidebar().width, r.browser.sidebar().shown_width)), (SIDEBAR_MAX, SIDEBAR_MAX));
}

/// A tag put on a folder from outside, as Finder does, shows without
/// rosier coming to the front again.
#[cfg(target_os = "macos")]
#[gpui::test]
fn a_tag_set_outside_rosier_shows_on_the_folder(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color, change};
    let mut h = Harness::open(cx, true);
    let (src, db) = h.read(|r| (r.base.lib.sources()[0].path.clone(), r.base.home.db().to_path_buf()));
    // Only changes after every folder is registered are reported.
    let ready = h.read(|r| r.base.ingest.watch_ready()).expect("the sources are watched");
    assert!(ready.recv_blocking().is_err());
    change(&db, &src, Change::Put(Color::Green))().unwrap();
    assert!(h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == [Color::Green]).then_some(())).is_some());
}

/// A color picked in a folder's menu goes on the folder, and picked again comes
/// off. "Remove all" takes the rest. The shortcut sheet closes the menu.
#[gpui::test]
fn a_color_picked_in_the_menu_shows_on_the_folder(cx: &mut TestAppContext) {
    use crate::folder_colors::Color;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let shown = h.read(|r| r.browser.listing().scope.clone());
    let pick = |h: &mut Harness, row: usize, colors: &[Color]| {
        open_color_menu(h);
        let at = crate::ui::drawn_bounds(&format!("color-menu-{row}")).expect("the menu's row").center();
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
        assert!(!h.read(|r| r.menu_open()));
        assert_eq!(h.read(|r| r.browser.listing().scope.clone()), shown, "the click was the menu's, not the folder's");
        assert!(
            h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == colors).then_some(())).is_some(),
            "row {row}: {colors:?}"
        );
    };
    let (red, orange, gray) = (0, 1, 6);
    pick(&mut h, red, &[Color::Red]);
    pick(&mut h, gray, &[Color::Red, Color::Gray]);
    pick(&mut h, orange, &[Color::Red, Color::Gray, Color::Orange]);
    pick(&mut h, gray, &[Color::Red, Color::Orange]);
    pick(&mut h, crate::shell::FolderMenu::REMOVE_ALL, &[]);
    open_color_menu(&mut h);
    h.keys("?");
    assert!(h.read(|r| r.shell.help_open() && r.shell.menus.folder_menu().is_none()));
}

/// C opens the colors menu of the folder the sidebar's keys are on, below
/// its row. Up and Down move through the menu, Enter picks, and Esc closes
/// only the menu.
#[gpui::test]
fn the_keys_open_and_move_through_the_colors_menu(cx: &mut TestAppContext) {
    use crate::folder_colors::Color;
    use crate::shell::FolderMenu;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let cursor = |h: &mut Harness| h.read(|r| r.shell.menus.folder_menu().map(|menu| menu.cursor));
    h.keys("tab c");
    assert_eq!(cursor(&mut h), None, "a list has no colors");
    for _ in 0..10 {
        if h.read(|r| r.browser.sidebar().cursor == Some(Scope::Folder(src.clone()))) {
            break;
        }
        h.keys("down");
    }
    h.keys("c");
    assert_eq!(
        h.read(|r| r.shell.menus.folder_menu().cloned()),
        Some(FolderMenu { dir: src.clone(), at: None, top: false, colors: true, cursor: Some(0), with_colors: true })
    );
    let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the menu's first row");
    assert!(first.top() >= row.bottom() && first.left() > row.left(), "{first:?} is below {row:?}");

    h.keys("up");
    assert_eq!(cursor(&mut h), Some(Some(0)), "Up stops at the first row");
    h.keys("down down");
    assert_eq!(cursor(&mut h), Some(Some(2)));
    h.keys("enter");
    assert_eq!(cursor(&mut h), None, "Enter closed the menu");
    assert!(h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == [Color::Yellow]).then_some(())).is_some());

    h.keys("c escape");
    assert_eq!(cursor(&mut h), None);
    assert_eq!(
        h.read(|r| (r.base.nav.screen(), r.browser.sidebar().cursor.clone())),
        (Screen::Browse, Some(Scope::Folder(src.clone())))
    );
    h.keys("c down down down down down down down down down");
    assert_eq!(cursor(&mut h), Some(Some(FolderMenu::REMOVE_ALL)), "Down stops at the last row");
    h.keys("enter");
    assert!(h.wait_for(|r| r.base.lib.learned.colors_of(&src).is_empty().then_some(())).is_some());
}

/// Changes asked for one after another are made in that order.
#[gpui::test]
fn color_changes_are_made_in_the_order_asked(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| {
        for change in [Change::Put(Color::Red), Change::Put(Color::Blue), Change::Take(Color::Red)] {
            r.browser.colors.change(On::test(), &r.base.home, src.clone(), change, cx);
        }
    });
    assert!(h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == [Color::Blue]).then_some(())).is_some());
    h.update(|r, cx| {
        for change in [Change::TakeAll, Change::Put(Color::Gray), Change::Put(Color::Green)] {
            r.browser.colors.change(On::test(), &r.base.home, src.clone(), change, cx);
        }
    });
    assert!(
        h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == [Color::Gray, Color::Green]).then_some(())).is_some()
    );
}

/// A color picked twice before the first pick is read back comes off
/// again, and rosier counts as busy until the folder is read back.
#[gpui::test]
fn a_color_picked_twice_quickly_ends_where_it_started(cx: &mut TestAppContext) {
    use crate::folder_colors::Color;
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| {
        for _ in 0..2 {
            r.open_color_menu(src.clone(), cx);
            r.pick_color_menu_row(0, cx);
        }
        assert!(r.browser.colors.busy(), "busy until the folder is read back");
    });
    assert!(h.wait_for(|r| (!r.browser.colors.busy()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.base.lib.learned.colors_of(&src).to_vec()), Vec::<Color>::new());
}

/// `side_lists_folder` says yes to the folders of the sidebar's rows, and no to
/// a folder in a closed one.
#[gpui::test]
fn the_sidebar_lists_the_folders_of_its_rows(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    picture(&src.join("outer/inner/p.jpg"), 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    let (src, outer, inner) = h.read(|r| {
        let src = r.base.lib.sources()[0].path.clone();
        (src.clone(), src.join("outer"), src.join("outer/inner"))
    });
    let rows = |h: &mut Harness| {
        h.read(|r| {
            r.side_rows()
                .into_iter()
                .filter_map(|row| match row.scope {
                    Scope::Folder(dir) => Some(dir),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    for folder in rows(&mut h) {
        assert!(h.read(|r| r.browser.sidebar.lists_folder(&r.base.lib, &folder)), "{}", folder.display());
    }
    assert!(h.read(|r| r.browser.sidebar.lists_folder(&r.base.lib, &src)));
    let listed = rows(&mut h);
    assert_eq!(h.read(|r| r.browser.sidebar.lists_folder(&r.base.lib, &inner)), listed.contains(&inner));
    assert_eq!(h.read(|r| r.browser.sidebar.lists_folder(&r.base.lib, &outer)), listed.contains(&outer));
    assert!(!h.read(|r| r.browser.sidebar.lists_folder(&r.base.lib, &src.join("nowhere"))));
}

/// A folder that comes into the library later shows the colors it has.
#[gpui::test]
fn a_folder_new_to_the_library_shows_its_colors(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color, change};
    let mut h = Harness::open(cx, true);
    let (src, db) = h.read(|r| (r.base.lib.sources()[0].path.clone(), r.base.home.db().to_path_buf()));
    let later = src.join("later");
    picture(&later.join("p.jpg"), 32, 32, 1);
    change(&db, &later, Change::Put(Color::Purple))().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.learned.colors_of(&later) == [Color::Purple]).then_some(())).is_some());
}

/// In a sidebar scrolled down, the menu C opens still hangs below the row
/// of its folder.
#[gpui::test]
fn the_colors_menu_follows_its_folder_in_a_scrolled_sidebar(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    for n in 0..60u8 {
        picture(&src.join(format!("zz_{n:02}/p.jpg")), 32, 32, n);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("tab end up up up up up up up up up up up up");
    h.settle();
    assert!(h.read(|r| r.browser.sidebar().scroll.offset().y) < px(0.0), "the sidebar is scrolled");
    let (folder, at) = h.read(|r| {
        let Some(Scope::Folder(folder)) = r.browser.sidebar().cursor.clone() else {
            panic!("the keys are on a folder")
        };
        let at = r.base.lib.side_folders()[0].iter().position(|f| f.path == folder).expect("a folder of the library");
        (folder, at)
    });
    h.keys("c");
    assert_eq!(h.read(|r| r.shell.menus.folder_menu().cloned()).map(|menu| menu.dir), Some(folder));
    let row = crate::ui::drawn_bounds(&format!("side-f-0-{at}")).expect("the folder's row");
    let first = crate::ui::drawn_bounds("color-menu-0").expect("the menu's first row");
    assert!(first.top() >= row.bottom() && first.top() - row.bottom() < px(16.0), "{first:?} hangs below {row:?}");
}

/// The folder menu's first row opens the folder in the file manager, by
/// click or with the keys.
#[gpui::test]
fn the_folder_menu_opens_the_folder_in_the_file_manager(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let right_click = |h: &mut Harness| {
        let row = crate::ui::drawn_bounds("side-src-0").expect("the folder's row").center();
        h.cx.simulate_mouse_down(row, gpui::MouseButton::Right, Modifiers::none());
        h.cx.simulate_mouse_up(row, gpui::MouseButton::Right, Modifiers::none());
        h.settle();
    };
    right_click(&mut h);
    let open = crate::ui::drawn_bounds("folder-menu-open").expect("the Open row").center();
    h.cx.simulate_click(open, Modifiers::none());
    h.settle();
    assert_eq!(h.cx.opened_path(), Some(src.clone()));
    assert!(h.read(|r| r.shell.menus.folder_menu().is_none()));

    // Down, Down and Right go into the colors, Left back out, Up and Enter
    // open the folder.
    right_click(&mut h);
    h.keys("down down right");
    let menu = |h: &mut Harness| h.read(|r| r.shell.menus.folder_menu().map(|m| (m.colors, m.cursor)));
    assert_eq!(menu(&mut h), Some((true, Some(0))));
    h.keys("left");
    assert_eq!(menu(&mut h), Some((false, Some(crate::shell::FolderMenu::COLOR))));
    h.keys("up enter");
    assert!(h.read(|r| r.shell.menus.folder_menu().is_none()));
    assert_eq!(h.cx.opened_path(), Some(src));
}

/// A library folder closes and opens like the folders in it, by its arrow
/// or with Left and Right while the sidebar has the keys. Showing a folder
/// inside it opens it again.
#[gpui::test]
fn a_library_folder_closes_and_opens(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    picture(&src.join("a/p.jpg"), 32, 32, 1);
    picture(&src.join("b/p.jpg"), 32, 32, 2);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // As rosier has it (macOS puts /private before /var, Windows may spell
    // a folder longer).
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let folders = |h: &mut Harness| h.read(|r| r.side_rows().iter().filter(|row| row.depth > 0).count());
    let all = folders(&mut h);
    assert!(all >= 2);
    let arrow = crate::ui::drawn_bounds("side-src-open-0").expect("the library folder's arrow").center();
    h.cx.simulate_click(arrow, Modifiers::none());
    h.settle();
    assert_eq!(folders(&mut h), 0, "closed");
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::All, "the arrow does not show the folder");
    let arrow = crate::ui::drawn_bounds("side-src-open-0").expect("the arrow stays while closed").center();
    h.cx.simulate_click(arrow, Modifiers::none());
    h.settle();
    assert_eq!(folders(&mut h), all, "open again");

    h.keys("tab");
    for _ in 0..10 {
        if h.read(|r| r.browser.sidebar().cursor == Some(Scope::Folder(src.join("a")))) {
            break;
        }
        h.keys("down");
    }
    h.keys("left");
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Folder(src.clone())), "Left goes up to it");
    assert_eq!(folders(&mut h), all);
    h.keys("left");
    assert_eq!(folders(&mut h), 0, "Left closes it");
    h.keys("right");
    assert_eq!(folders(&mut h), all, "Right opens it");

    h.keys("left");
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("b")), cx));
    h.settle();
    assert_eq!(folders(&mut h), all, "showing a folder in it opens it");
}

/// A folder that cannot be written keeps its colors, and the status bar
/// says they were not saved.
#[cfg(target_os = "macos")]
#[gpui::test]
fn colors_that_cannot_be_saved_are_said_so(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;

    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| r.browser.colors.change(On::test(), &r.base.home, src.clone(), Change::Put(Color::Red), cx));
    assert!(h.wait_for(|r| (r.base.lib.learned.colors_of(&src) == [Color::Red]).then_some(())).is_some());
    std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o555)).unwrap();
    h.update(|r, cx| r.browser.colors.change(On::test(), &r.base.home, src.clone(), Change::Put(Color::Blue), cx));
    let name = src.file_name().unwrap().to_string_lossy().into_owned();
    let said = crate::i18n::tf("status.colors_error", &[("name", name)]);
    assert!(h.wait_for(|r| (r.base.ingest.note() == Some(&said)).then_some(())).is_some());
    std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(h.read(|r| r.base.lib.learned.colors_of(&src).to_vec()), [Color::Red]);
}

/// A folder hidden while the keys are on it hands them to a row that shows.
#[gpui::test]
fn the_keys_leave_a_folder_that_is_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    h.keys("tab");
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), Some(Scope::Folder(trip.clone())));
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, trip.clone(), true, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.excluded().contains(&trip)).then_some(())).is_some()
    );
    h.settle();
    assert!(
        h.read(|r| r.side_rows().iter().any(|row| Some(&row.scope) == r.browser.sidebar().cursor.as_ref())),
        "on no row"
    );
}

/// A folder that another rosier took out meanwhile is not taken out once more when it was added
/// again.
#[gpui::test]
fn removing_a_folder_leaves_it_when_added_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (id, path) = h.read(|r| (r.base.lib.sources()[0].id, r.base.lib.sources()[0].path.clone()));
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    crate::db::remove_source(&conn, id).unwrap();
    crate::db::add_source(&conn, &path).unwrap();
    h.update(|r, cx| r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx));
    h.settle();
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(crate::db::sources(&conn).unwrap().len(), 1);
}

/// Of many folders only the rows in view are made. The keys and the wheel bring the others,
/// and a click opens the one it is on.
#[gpui::test]
fn only_the_folders_in_view_have_rows(cx: &mut TestAppContext) {
    let dir = TempDir::new("many-folders");
    let src = library(&dir.0);
    for n in 0..200 {
        picture(&src.join(format!("zz_{n:03}/p.jpg")), 32, 32, n as u8);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let drawn = |h: &mut Harness| {
        crate::ui::forget_drawn();
        h.cx.update(|window, _| window.refresh());
        h.settle();
        let rows = crate::ui::drawn().into_iter().filter_map(|(n, _)| n.strip_prefix("side-f-0-")?.parse().ok());
        let mut rows: Vec<usize> = rows.collect();
        rows.sort_unstable();
        rows
    };
    let all = h.read(|r| r.base.lib.side_folders()[0].len());
    let top = drawn(&mut h);
    assert!(top[0] == 0 && (5..60).contains(&top.len()), "{top:?}");
    h.keys("tab end");
    let end = drawn(&mut h);
    assert!(end.last() == Some(&(all - 1)) && !end.contains(&0), "{end:?}");
    h.keys("home");
    assert_eq!(drawn(&mut h)[0], 0);
    h.keys("end up up");
    let last = drawn(&mut h);
    let row = crate::ui::drawn_bounds(&format!("side-f-0-{}", last[last.len() - 5])).unwrap();
    h.cx.simulate_click(row.center(), Modifiers::none());
    h.settle();
    let folder = h.read(|r| r.base.lib.side_folders()[0][last[last.len() - 5]].path.clone());
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Folder(folder));
}

/// What people chose themselves comes before what is left to watch or read, and what is
/// hidden last, below the folders and the tags. The keys go through it in that order.
#[gpui::test]
fn the_lists_go_from_the_chosen_to_the_unfinished_and_the_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let i = r.browser.tiles.shown()[0];
        r.marker().toggle_hidden(i, cx);
        {
            let marked = r.base.lib.change_tags(crate::tags::Change::New { name: "owl".into(), private: false });
            r.base.keep(marked);
        }
        r.browser.list(Scope::Continue, r.base.settings.features());
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    h.settle();
    let scopes: Vec<Scope> = h.read(|r| r.side_rows().into_iter().map(|row| row.scope).collect());
    let lists: Vec<&Scope> = scopes.iter().filter(|s| !matches!(s, Scope::Folder(_))).collect();
    let owl = Scope::Tag(Some("owl".into()));
    let any = Scope::Tag(None);
    assert_eq!(lists, [&Scope::All, &Scope::Favorites, &Scope::Rated, &Scope::Continue, &any, &owl, &Scope::Hidden]);
    let folder = scopes.iter().position(|s| matches!(s, Scope::Folder(_))).unwrap();
    assert!(folder > scopes.iter().position(|s| *s == Scope::Continue).unwrap());
    assert!(folder < scopes.iter().position(|s| *s == any).unwrap());
    // Drawn in the same order.
    let y = |name: &str| crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).top();
    let drawn =
        ["side-all", "side-fav", "side-rated", "side-continue", "side-src-0", "side-tag-0", "side-hidden-files"];
    assert!(drawn.windows(2).all(|w| y(w[0]) < y(w[1])));
    h.keys("tab end enter");
    assert_eq!(h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())), (Scope::Hidden, 1));
}
