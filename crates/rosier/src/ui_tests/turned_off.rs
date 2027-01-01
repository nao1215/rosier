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
        assert_eq!(h.read(|r| (r.lib.rating(i), r.browser.tiles.selected())), (then, Some(i)), "{n}");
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
        r.marker().set_rating(On::test(), i, 3, cx);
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
    assert!(shown("tile-fav-").is_empty() && shown("tile-star-").is_empty() && shown("tile-tags-").is_empty());
    h.update(|r, _| r.browser.select(i));
    h.keys("f ctrl-5 g");
    let state = h.read(|r| (r.lib.is_favorite(i), r.lib.rating(i), r.boards.stand.is_open()));
    assert_eq!(state, (true, 3, false), "the keys do nothing, and what the file had stays");
    let help = h.read(|r| {
        crate::shell::help::help_groups(&r.nav, &r.browser, &r.viewer, &r.lib, &r.settings)
            .into_iter()
            .flat_map(|(_, rows)| rows)
            .map(|row| row.1)
            .collect::<Vec<_>>()
    });
    assert!(!help.iter().any(|l| ["help.fav", "help.rate", "side.tags", "board.open"].contains(l)), "{help:?}");
    h.update(|r, cx| r.set_settings(|s| (s.favorites, s.stars) = (true, true), cx));
    h.keys("ctrl-5");
    assert_eq!(h.read(|r| r.lib.rating(i)), 5);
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
    let dir = h.read(|r| r.lib.sources()[0].path.clone());
    h.update(|r, cx| r.set_settings(|s| s.folder_colors = false, cx));
    h.update(|r, cx| r.overlays().open_color_menu(dir.clone(), cx));
    assert!(h.read(|r| r.shell.menus.folder_menu().is_none()));
    h.update(|r, cx| r.overlays().open_folder_menu(dir.clone(), gpui::point(px(40.0), px(200.0)), cx));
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
    let file = h.read(|r| r.home.session());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}stars 0\nboards 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.ingest.is_loaded().then_some(())).is_some());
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
    let file = h.read(|r| r.lib.entries().iter().next().unwrap().path.clone());
    h.update(|r, cx| {
        r.boards.drop_files(&r.lib, &r.settings, &mut r.ingest, &r.record, &r.home, &[file], (10.0, 10.0), cx);
    });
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

/// A book's tile has its pages and check at the top left, and the eye at the top right. At its
/// bottom are the stars on the left and the heart and the tag on the right, the tag in line with
/// the eye, with the name and size over them.
#[gpui::test]
fn the_stars_and_the_heart_of_a_tile_are_at_its_bottom(cx: &mut TestAppContext) {
    let dir = TempDir::new("stars-badge");
    let src = dir.0.join("Pictures");
    comic(&src.join("vol.cbz"), (0..4).map(|k| png(20, 30, k * 60)));
    picture(&src.join("a.png"), 32, 32, 3);
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let book = src.canonicalize().unwrap().join("vol.cbz");
    let i = h.wait_for(|r| r.lib.find(&book).filter(|_| !r.is_reading())).unwrap();
    h.update(|r, _| r.browser.set_tile_size(200.0));
    h.settle();
    over(&mut h, i);
    let bounds = |name: String| floating().into_iter().find(|(n, _)| *n == name).map(|(_, b)| b);
    let first = bounds(format!("tile-star-{i}-1")).expect("its stars");
    let heart = bounds(format!("tile-fav-{i}")).expect("its heart");
    let tag = bounds(format!("tile-tags-{i}")).expect("its tag");
    let eye = bounds(format!("tile-hide-{i}")).expect("its eye");
    let tile = drawn_bounds(&format!("tile-{i}")).expect("the tile");
    assert!((first.center().y - heart.center().y).abs() < px(1.5), "one row: {first:?} {heart:?}");
    assert!((heart.center().y - tag.center().y).abs() < px(0.5), "one row: {heart:?} {tag:?}");
    assert!(
        first.left() - tile.left() < px(12.0) && tile.bottom() - heart.bottom() < px(8.0),
        "{first:?} {heart:?} {tile:?}"
    );
    assert!(heart.right() < tag.left() && (tag.right() - eye.right()).abs() < px(0.5), "{heart:?} {tag:?} {eye:?}");
}

/// With the tags turned off the heart goes in line with the eye, and with the favorites off the
/// tag stays there. The bar under a picture leaves out what is off and keeps the rest in order.
#[gpui::test]
fn the_marks_left_keep_their_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[2]);
    let right = |name: String| floating().into_iter().find(|(n, _)| *n == name).map(|(_, b)| b.right());
    let tile = |h: &mut Harness, set: fn(&mut crate::prefs::Settings)| {
        h.update(|r, cx| r.set_settings(|s| (s.favorites, s.stars, s.tags) = (true, true, true), cx));
        h.update(|r, cx| r.set_settings(set, cx));
        over(h, i);
        (right(format!("tile-fav-{i}")), right(format!("tile-tags-{i}")), right(format!("tile-hide-{i}")))
    };
    let (heart, tag, eye) = tile(&mut h, |s| s.tags = false);
    assert!(tag.is_none() && heart.is_some() && (heart.unwrap() - eye.unwrap()).abs() < px(0.5));
    let (heart, tag, eye) = tile(&mut h, |s| s.favorites = false);
    assert!(heart.is_none() && (tag.unwrap() - eye.unwrap()).abs() < px(0.5));
    h.update(|r, cx| r.set_settings(|s| (s.favorites, s.stars, s.tags) = (true, true, true), cx));
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    let bar = |h: &mut Harness| {
        h.cx.simulate_mouse_move(point(px(600.0), px(400.0)), None, Modifiers::none());
        h.settle();
        ["stars-0", "fav-0", "tags-0", "hide-0"].map(|n| drawn_bounds(n).map(|b| b.left()))
    };
    for off in [0, 1, 2] {
        h.update(|r, cx| {
            r.set_settings(
                |s| {
                    (s.stars, s.favorites, s.tags) = (true, true, true);
                    *[&mut s.stars, &mut s.favorites, &mut s.tags][off] = false;
                },
                cx,
            );
        });
        let xs = bar(&mut h);
        assert!(xs[off].is_none(), "{off}: {xs:?}");
        let left: Vec<_> = xs.iter().flatten().collect();
        assert!(left.len() == 3 && left.windows(2).all(|w| w[0] < w[1]), "{off}: {xs:?}");
    }
}

/// rosier closed on a pane opened from the list of stars starts with that pane on the files of its
/// folder once the stars are turned off, as there is no list of stars then.
#[gpui::test]
fn a_pane_of_the_stars_turned_off_starts_on_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = two_of_a_trip(&mut h);
    h.update(|r, cx| {
        for i in [a, b] {
            r.marker().set_rating(On::test(), i, 5, cx);
        }
        r.set_scope(Scope::Rated, cx);
        r.open(a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), 2);
    h.update(|r, _| r.save_session());
    let file = h.read(|r| r.home.session());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}stars 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    assert!(h.wait_for(|r| r.ingest.is_loaded().then_some(())).is_some());
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].items.len()) > 2, "the pane is not on the list of stars");
}

/// The hearts turned off or on again leave the colors of the folders as they were read. The color
/// tags turned on again are read anew.
#[gpui::test]
fn the_hearts_turned_off_read_no_folder_colors(cx: &mut TestAppContext) {
    use crate::folder_colors::{Change, Color};
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (r.ingest.is_loaded() && !r.browser.colors.busy()).then_some(())).is_some());
    let src = h.read(|r| r.lib.sources()[0].path.clone());
    // Behind rosier's back, where it hears nothing of it.
    let db = h.read(|r| r.home.db().to_path_buf());
    crate::folder_colors::change(&db, &src, Change::Put(Color::Red))().unwrap();
    let colors = |h: &mut Harness| h.read(|r| r.lib.learned.colors_of(&src).to_vec());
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

/// Two files of the folder of the trip, which has six.
fn two_of_a_trip(h: &mut Harness) -> (EntryIx, EntryIx) {
    let of = |r: &Rosier, n: u8| r.lib.find(&r.lib.sources()[0].path.join(format!("trip/img_{n}.jpg")));
    h.read(|r| of(r, 0).zip(of(r, 1))).unwrap()
}

/// Files `a` and `b` in the list of `feature`, which is opened in the library.
fn list_of(h: &mut Harness, feature: crate::features::Feature, (a, b): (EntryIx, EntryIx)) -> Scope {
    use crate::features::Feature;
    h.update(|r, cx| {
        for i in [a, b] {
            match feature {
                Feature::Stars => r.marker().set_rating(On::test(), i, 5, cx),
                Feature::Favorites => r.marker().toggle_favorite(On::test(), i, cx),
                Feature::Tags => {
                    let id = r.lib.entries()[i].id;
                    let marked = r.lib.change_tags(crate::tags::Change::Put { id, name: "owl".into(), on: true });
                    r.record.keep(&r.lib, marked);
                }
                Feature::FolderColors | Feature::Boards | Feature::SeekFrames => unreachable!(),
            }
        }
    });
    let scope = match feature {
        crate::features::Feature::Stars => Scope::Rated,
        crate::features::Feature::Favorites => Scope::Favorites,
        _ => Scope::Tag(Some("owl".into())),
    };
    h.update(|r, cx| r.set_scope(scope.clone(), cx));
    scope
}

/// A pane on the list of the stars, of the hearts or of a tag goes on through the files of its
/// folder once that is turned off, on the file it shows.
#[gpui::test]
fn a_pane_of_a_list_turned_off_goes_on_through_its_folder(cx: &mut TestAppContext) {
    use crate::features::Feature;
    for feature in [Feature::Stars, Feature::Favorites, Feature::Tags] {
        let mut h = Harness::open(cx, true);
        let (a, b) = two_of_a_trip(&mut h);
        list_of(&mut h, feature, (a, b));
        h.update(|r, cx| r.open(a, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
        assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), 2, "{feature:?}");
        h.update(|r, cx| {
            r.set_settings(
                |s| match feature {
                    Feature::Stars => s.stars = false,
                    Feature::Favorites => s.favorites = false,
                    _ => s.tags = false,
                },
                cx,
            );
        });
        h.settle();
        let pane = h.read(|r| {
            let p = &r.viewer.panes[0];
            (p.current(), p.items.len() > 2, p.source.as_ref().and_then(|s| s.feature()), p.list().cloned())
        });
        assert_eq!(pane, (Some(a), true, None, None), "{feature:?}");
    }
}

/// rosier closed on a pane of the hearts starts with that pane on the files of its folder once
/// the hearts are turned off.
#[gpui::test]
fn a_pane_of_the_hearts_turned_off_starts_on_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = two_of_a_trip(&mut h);
    list_of(&mut h, crate::features::Feature::Favorites, (a, b));
    h.update(|r, cx| r.open(a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    h.update(|r, _| r.save_session());
    let file = h.read(|r| r.home.session());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}favorites 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.ingest.is_loaded().then_some(())).is_some());
    h.settle();
    let pane = h.read(|r| (r.viewer.panes[0].items.len() > 2, r.viewer.panes[0].source.clone()));
    assert!(pane.0 && pane.1.as_ref().is_some_and(|s| *s != crate::library::PaneSource::Favorites), "{pane:?}");
}

/// With the boards turned off, which boards there are is not read.
#[gpui::test]
fn the_boards_turned_off_are_not_listed(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.save_session());
    let file = h.read(|r| r.home.session());
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{text}boards 0\n")).unwrap();
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.ingest.is_loaded().then_some(())).is_some());
    h.settle();
    assert_eq!(probe::gate_log().lock().unwrap().get("boards").copied(), None);
    // On again, they are.
    h.update(|r, cx| r.set_settings(|s| s.boards = true, cx));
    h.settle();
    assert_eq!(probe::gate_log().lock().unwrap().get("boards").copied(), Some((0, 1)));
}

/// What was open of a feature closes as it is turned off: the tags of the tiles chosen, the colors
/// of a folder and the stars of a pane.
#[gpui::test]
fn what_is_open_of_a_feature_closes_as_it_is_turned_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (i, _) = two_of_a_trip(&mut h);
    h.update(|r, _| r.browser.select(i));
    h.keys("t");
    assert!(h.read(|r| r.tagging.is_open() && r.tagging.writing.is_some()), "a name for the first");
    h.update(|r, cx| r.set_settings(|s| s.tags = false, cx));
    assert!(h.read(|r| !r.tagging.is_open() && r.tagging.writing.is_none()));
    let dir = h.read(|r| r.lib.sources()[0].path.clone());
    h.update(|r, cx| r.overlays().open_folder_menu(dir, gpui::point(px(40.0), px(200.0)), cx));
    h.update(|r, cx| r.set_settings(|s| s.folder_colors = false, cx));
    assert!(h.read(|r| r.shell.menus.folder_menu().is_none()));
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].current()).is_some());
    h.update(|r, _| r.viewer.controls.open_stars(0));
    h.update(|r, cx| r.set_settings(|s| s.stars = false, cx));
    assert_eq!(h.read(|r| r.viewer.controls.stars()), None);
}

/// The stars of a tile light up to the one under the pointer, as those of the bar of chosen files
/// and of the player do, and a click gives that many.
#[gpui::test]
fn the_stars_of_a_tile_light_up_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[1]);
    let tile = drawn_bounds(&format!("tile-{i}")).expect("the tile is drawn");
    h.cx.simulate_mouse_move(tile.center(), None, Modifiers::none());
    h.settle();
    let star = |n: u8| {
        let name = format!("tile-star-{i}-{n}");
        floating().into_iter().find(|(at, _)| *at == name).map_or_else(|| panic!("{name} is drawn"), |(_, b)| b)
    };
    let third = star(3).center();
    h.cx.simulate_mouse_move(third, None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.input.stars().at(crate::stars::Row::Tile(i))), Some(3));
    h.cx.simulate_click(third, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.lib.rating(i)), 3);
}
