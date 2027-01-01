//! The features the settings turn off, which leave the tiles, the keys and the lists, and the
//! stars a tile has to click.

use super::*;
use crate::library::Scope;
use crate::ui::{drawn_bounds, floating};

/// Puts the pointer on tile `i`, which shows its buttons then.
fn over(h: &mut Harness, i: EntryIx) {
    h.cx.simulate_mouse_move(drawn_bounds(&format!("tile-{i}")).unwrap().center(), None, Modifiers::none());
    h.settle();
}

fn shown(prefix: &str) -> Vec<String> {
    floating().into_iter().map(|(n, _)| n).filter(|n| n.starts_with(prefix)).collect()
}

fn click(h: &mut Harness, name: &str) {
    let at = floating().into_iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("{name}")).1.center();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
}

/// A click on a star of a tile gives its file so many, and on the one it has, none.
#[gpui::test]
fn the_stars_of_a_tile_rate_its_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[2]);
    for (n, then) in [(4, 4), (5, 5), (5, 0), (2, 2)] {
        over(&mut h, i);
        click(&mut h, &format!("tile-star-{i}-{n}"));
        assert_eq!(h.read(|r| (r.base.lib.rating(i), r.browser.tiles.selected())), (then, Some(i)), "{n}");
    }
}

/// A small tile has no room for the stars.
#[gpui::test]
fn a_small_tile_has_no_stars_to_click(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[2]);
    over(&mut h, i);
    assert_eq!(shown(&format!("tile-star-{i}-")).len(), 5);
    h.update(|r, _| r.browser.set_tile_size(80.0));
    h.settle();
    over(&mut h, i);
    assert!(shown("tile-star-").is_empty());
}

/// With the hearts, the stars, the tags and the boards turned off, their buttons, keys and lists
/// are gone, and the list that was open goes back to all. What files had stays.
#[gpui::test]
fn features_turned_off_leave_the_screen_and_the_keys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[2]);
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), i, cx);
        r.browser.set_rating(On::test(), &mut r.base, i, 3, cx);
        r.set_scope(Scope::Rated, cx);
    });
    h.update(|r, cx| r.set_settings(|s| (s.favorites, s.stars, s.tags, s.boards) = (false, false, false, false), cx));
    h.settle();
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::All, "the stars' list is gone");
    let lists = h.read(|r| r.side_rows().into_iter().map(|row| row.scope).collect::<Vec<_>>());
    assert!(
        !lists.iter().any(|s| matches!(s, Scope::Favorites | Scope::Rated | Scope::Boards | Scope::Tag(_))),
        "{lists:?}"
    );
    over(&mut h, i);
    assert!(shown("tile-fav-").is_empty() && shown("tile-star-").is_empty());
    h.update(|r, _| r.browser.select(i));
    h.keys("f ctrl-5 g");
    let state = h.read(|r| (r.base.lib.is_favorite(i), r.base.lib.rating(i), r.boards.stand.is_open()));
    assert_eq!(state, (true, 3, false), "the keys do nothing, and what the file had stays");
    let help = h.read(|r| r.help_groups().into_iter().flat_map(|(_, rows)| rows).map(|row| row.1).collect::<Vec<_>>());
    assert!(!help.iter().any(|l| ["help.fav", "help.rate", "side.tags", "board.open"].contains(l)), "{help:?}");
    h.update(|r, cx| r.set_settings(|s| (s.favorites, s.stars) = (true, true), cx));
    h.keys("ctrl-5");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 5);
}

/// The boards turned off put the board away.
#[gpui::test]
fn the_boards_turned_off_put_the_board_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.toggle_board(cx));
    assert!(h.wait_for(|r| r.boards.stand.is_open().then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.boards = false, cx));
    assert!(h.wait_for(|r| (!r.boards.stand.is_open()).then_some(())).is_some());
}

/// The color tags of folders turned off are not shown, and their menu has no colors.
#[gpui::test]
fn folder_colors_turned_off_have_no_menu(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| r.set_settings(|s| s.folder_colors = false, cx));
    h.update(|r, cx| r.open_color_menu(dir.clone(), cx));
    assert!(h.read(|r| r.shell.menus.folder_menu().is_none()));
    h.update(|r, cx| r.open_folder_menu(dir.clone(), gpui::point(px(40.0), px(200.0)), cx));
    assert_eq!(h.read(|r| r.shell.menus.folder_menu().map(|m| m.with_colors)), Some(false));
    h.keys("down down right");
    assert_eq!(h.read(|r| r.shell.menus.folder_menu().map(|m| (m.colors, m.cursor))), Some((false, Some(0))));
}

/// rosier closed on the list of stars, with the board beside the library, starts on all files and
/// without the board once the stars and the boards are turned off.
#[gpui::test]
fn a_start_after_features_turned_off_shows_neither(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.set_scope(Scope::Rated, cx);
        r.set_board_apart(false, cx);
    });
    assert!(h.wait_for(|r| r.boards.stand.is_open().then_some(())).is_some());
    h.update(|r, _| r.save_session());
    let file = h.read(|r| crate::session::file(r.base.saver.db_path()));
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}stars 0\nboards 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.base.ingest.is_loaded().then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(|r| (r.browser.listing().scope.clone(), r.boards.stand.is_open())), (Scope::All, false));
}

/// With the boards turned off, the library has no button for the board, G and opening it from
/// elsewhere do nothing, and files from elsewhere go on no board.
#[gpui::test]
fn the_boards_turned_off_open_from_nowhere(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.set_settings(|s| s.boards = false, cx));
    h.settle();
    assert!(crate::ui::drawn_bounds("board-open").is_none(), "no button");
    h.update(|r, cx| {
        r.toggle_board(cx);
        r.new_listed(cx);
    });
    h.keys("g shift-g");
    h.settle();
    assert!(!h.read(|r| r.boards.stand.is_open()));
    let file = h.read(|r| r.base.lib.entries().iter().next().unwrap().path.clone());
    h.update(|r, cx| r.boards.drop_files(&mut r.base, &[file], (10.0, 10.0), cx));
    h.settle();
    assert_eq!(h.read(|r| r.boards.board().items().len()), 0);
}

/// A key of a feature turned off leaves the selection where it is, also on a tile scrolled away.
#[gpui::test]
fn a_key_turned_off_leaves_the_selection(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[0]);
    h.update(|r, cx| {
        r.browser.select(i);
        r.set_settings(|s| (s.favorites, s.stars, s.tags, s.boards) = (false, false, false, false), cx);
    });
    h.update(|r, _| r.browser.set_tile_size(crate::theme::TILE_MAX));
    h.settle();
    h.update(|r, _| r.browser.grid().scroll_to(gpui::ListOffset { item_ix: 6, offset_in_item: px(0.0) }));
    h.settle();
    assert!(crate::ui::drawn_bounds(&format!("tile-{i}")).is_none(), "scrolled away");
    for key in ["f", "t", "ctrl-5", "shift-g"] {
        h.keys(key);
        assert_eq!(h.read(|r| r.browser.tiles.selected()), Some(i), "{key}");
    }
}

/// A book's tile has its pages and check at the top left. Where they leave the stars no room
/// beside the heart and the eye, the stars go below those, so the check is still to click.
#[gpui::test]
fn the_stars_of_a_book_tile_leave_its_badge_alone(cx: &mut TestAppContext) {
    let dir = TempDir::new("stars-badge");
    let src = dir.0.join("Pictures");
    comic(&src.join("vol.cbz"), (0..4).map(|k| png(20, 30, k * 60)));
    picture(&src.join("a.png"), 32, 32, 3);
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let book = src.canonicalize().unwrap().join("vol.cbz");
    let i = h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, _| r.browser.set_tile_size(200.0));
    h.settle();
    over(&mut h, i);
    let bounds = |name: String| floating().into_iter().find(|(n, _)| *n == name).map(|(_, b)| b);
    let star = bounds(format!("tile-star-{i}-1")).expect("its stars");
    let heart = bounds(format!("tile-fav-{i}")).expect("its heart");
    assert!(star.top() >= heart.bottom(), "below the heart: {star:?} {heart:?}");
}

/// rosier closed on a pane opened from the list of stars starts with that pane on the files of its
/// folder once the stars are turned off, as there is no list of stars then.
#[gpui::test]
fn a_pane_of_the_stars_turned_off_starts_on_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[0], r.browser.tiles.shown()[1]));
    h.update(|r, cx| {
        for i in [a, b] {
            r.browser.set_rating(On::test(), &mut r.base, i, 5, cx);
        }
        r.set_scope(Scope::Rated, cx);
        r.open(a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), 2);
    h.update(|r, _| r.save_session());
    let file = h.read(|r| crate::session::file(r.base.saver.db_path()));
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}stars 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert!(h.wait_for(|r| r.base.ingest.is_loaded().then_some(())).is_some());
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].items.len()) > 2, "the pane is not on the list of stars");
}

/// The hearts turned off or on again leave the colors of the folders as they were read. The color
/// tags turned on again are read anew.
#[gpui::test]
fn the_hearts_turned_off_read_no_folder_colors(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (r.base.ingest.is_loaded() && !r.browser.colors.busy()).then_some(())).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    // Behind rosier's back, where it hears nothing of it.
    let db = h.read(|r| r.base.saver.db_path().clone());
    crate::folder_colors::change(&db, &src, Change::Put(Color::Red))().unwrap();
    let colors = |h: &mut Harness| h.read(|r| r.base.lib.learned.colors_of(&src).to_vec());
    for on in [false, true] {
        h.update(|r, cx| r.set_settings(|s| s.favorites = on, cx));
        h.settle();
        assert_eq!(colors(&mut h), [], "the hearts turned {}", if on { "on" } else { "off" });
    }
    h.update(|r, cx| r.set_settings(|s| s.folder_colors = false, cx));
    h.update(|r, cx| r.set_settings(|s| s.folder_colors = true, cx));
    assert!(h.wait_for(|r| (!r.browser.colors.busy()).then_some(())).is_some());
    assert_eq!(colors(&mut h), [Color::Red]);
}
