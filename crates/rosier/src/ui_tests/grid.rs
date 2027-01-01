//! The library's tiles, with moving over them, searching, sorting and marking.

use super::*;
use crate::ui::drawn_bounds;
use rosier_media::media::Kind;

#[gpui::test]
fn tiled_planar_tiff_opened_directly_finishes(cx: &mut TestAppContext) {
    let dir = TempDir::new("planar-tiff-open");
    let path = dir.0.join("image.tif");
    std::fs::write(&path, rosier_media::test_tiff::tiled_planar(8)).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![path]);
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].screen.frame.is_some() || r.viewer.panes[0].notes.error.is_some()).then_some(())
        )
        .is_some()
    );
}

#[gpui::test]
fn tiled_planar_tiff_finishes_and_other_images_still_open(cx: &mut TestAppContext) {
    let dir = TempDir::new("planar-tiff");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("a.tif"), rosier_media::test_tiff::tiled_planar(8)).unwrap();
    picture(&src.join("b.png"), 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.pictures.grid().pending == 0).then_some(())).is_some());
    assert!(h.read(|r| r.base.pictures.grid().get(nr(0)).is_some() || r.base.pictures.grid().failed(nr(0))));
    assert!(h.read(|r| r.base.pictures.grid().get(nr(1)).is_some()));
    h.update(|r, cx| r.open(nr(0), cx));
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].screen.frame.is_some() || r.viewer.panes[0].notes.error.is_some()).then_some(())
        )
        .is_some()
    );
    h.update(|r, cx| r.open(nr(1), cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].notes.error.is_none()));
}

#[gpui::test]
fn the_grid_moves_with_the_keyboard(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.browser.tiles.shown().len())), (Screen::Browse, 11));
    assert_eq!(h.selected_name(), "broken.jpg");
    h.keys("right");
    assert_eq!(h.selected_name(), "shot_0.png");
    h.keys("end");
    assert_eq!(h.selected_name(), "img_5.jpg");
    h.keys("home");
    assert_eq!(h.selected_name(), "broken.jpg");
    h.keys("left");
    assert_eq!(h.selected_name(), "broken.jpg", "stops at the first tile");
    let cols = h.read(|r| r.browser.cols());
    h.keys("down");
    let below = h.read(|r| r.browser.rows().order.get(cols.min(10)).copied());
    assert_eq!(h.read(|r| r.browser.tiles.selected()), below);
    h.keys("up pagedown");
    assert_eq!(
        h.read(|r| r.browser.rows().row_of(r.browser.tiles.selected().unwrap())),
        h.read(|r| Some(r.browser.rows().rows.len() - 1)),
        "PageDown stops on the last row"
    );
    h.keys("pageup j k l h");
    assert_eq!(h.selected_name(), "broken.jpg");
    // The status bar names the selected file, so the keys need no pointer.
    h.keys("right");
    assert!(
        h.read(|r| r
            .browser
            .status_meta(&r.base.lib, &r.base.settings, r.base.record.private(), &r.base.ingest, &r.base.pictures)
            .iter()
            .any(|m| m.starts_with("shot_0.png ("))),
        "{:?}",
        h.read(|r| r.browser.status_meta(
            &r.base.lib,
            &r.base.settings,
            r.base.record.private(),
            &r.base.ingest,
            &r.base.pictures
        ))
    );
    h.keys("left");
    // While folders are read it says so.
    h.update(|r, _| r.base.ingest.begin_read());
    assert!(h.read(|r| {
        r.browser
            .status_meta(&r.base.lib, &r.base.settings, r.base.record.private(), &r.base.ingest, &r.base.pictures)
            .iter()
            .any(|m| m == "Checking folders…")
    }));
    h.update(|r, _| r.base.ingest.end_read());
    // Thumbnails were made for every readable tile on screen.
    let (made, failed) = h.read(|r| {
        let made = (0..11).filter(|&i| r.base.pictures.grid().get(nr(i)).is_some()).count();
        let failed = (0..11).filter(|&i| r.base.pictures.grid().failed(nr(i))).count();
        (made, failed)
    });
    assert_eq!((made, failed), (10, 1));
}

#[gpui::test]
fn the_search_box_narrows_the_grid_as_you_type(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 11);
    h.keys("ctrl-f");
    // Typed letters are text, not shortcuts, so F does not favorite a file.
    h.keys("s h o f");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 0, "nothing is named \"shof\"");
    h.keys("backspace");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 3, "shot_0 to shot_2");
    assert!(h.read(|r| r.base.lib.favorites().is_empty()));
    // A folder's name matches the files below it, and every word has to.
    h.keys("escape");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 11, "Esc empties the box");
    h.keys("t r i p space l a t e");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    // Enter gives the keys to the tiles, on the first match.
    h.keys("enter");
    assert_eq!(h.selected_name(), "late.jpg");
    h.keys("f");
    assert_eq!(h.read(|r| r.base.lib.favorites().len()), 1, "back on the tiles, F favorites");
    // The search stays while the list changes.
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip), cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    // Text the IME is still composing is not searched for.
    h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_composing("ｐｎｇ", cx)));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    h.update(|r, cx| r.browser.search.input().update(cx, |s, cx| s.set_text("ｉｍｇ＿３", cx)));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1, "full-width letters match");
    let first = h.read(|r| r.browser.tiles.shown().first().copied());
    assert_eq!(h.name(first), "img_3.jpg");
    // After a picture is opened and closed, the library comes back with
    // the same words in the box and the same tiles.
    h.keys("enter enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    h.keys("escape");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.browser.tiles.shown().len())), (Screen::Browse, 1));
    let view = h.view.clone();
    let text = h.cx.update(|_, cx| view.read(cx).browser.search.input().read(cx).text());
    assert_eq!(text, "ｉｍｇ＿３");
}

/// The search box keeps to the library. It is clicked (focused without Ctrl+F)
/// under the help sheet and while the sidebar had the keys, the IME composes
/// over selected words, and a click lands on a stale line.
#[gpui::test]
fn the_search_box_keeps_to_the_library_it_narrows(cx: &mut TestAppContext) {
    use gpui::{EntityInputHandler as _, Focusable as _};
    let mut h = Harness::open(cx, true);
    let view = h.view.clone();
    let click_box = |h: &mut Harness| {
        let view = view.clone();
        h.cx.update(|window, cx| {
            let focus = view.read(cx).browser.search.input().read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        h.settle();
    };
    // Under the help sheet the box takes no text, and Esc closes the sheet.
    h.keys("?");
    assert!(h.read(|r| r.shell.help_open()));
    click_box(&mut h);
    h.keys("s escape");
    assert_eq!(h.read(|r| (r.shell.help_open(), r.browser.tiles.shown().len())), (false, 11));
    // With the keys in the sidebar, Enter in the box gives them to the
    // tiles, on the first match.
    h.keys("tab");
    assert!(h.read(|r| r.browser.sidebar().cursor.is_some()));
    click_box(&mut h);
    h.keys("s h o t");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 3);
    h.keys("right enter");
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), None);
    assert_eq!(h.selected_name(), "shot_0.png");
    // Ctrl+F, then Enter on the same words, selects the first match again.
    h.keys("right right ctrl-f enter");
    assert_eq!(h.selected_name(), "shot_0.png");
    // The IME composing over the selected words leaves the search alone.
    h.keys("ctrl-f");
    h.cx.update(|window, cx| {
        view.read(cx)
            .browser
            .search
            .input()
            .clone()
            .update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "ねこ", None, window, cx));
    });
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 3, "still the shots");
    h.cx.update(|window, cx| {
        view.read(cx).browser.search.input().clone().update(cx, |s, cx| s.unmark_text(window, cx));
    });
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 0, "nothing is named ねこ");
    // With help opened from the title bar while the box has the keys, Esc
    // closes the help and leaves the words.
    h.keys("ctrl-f");
    h.update(|r, cx| r.toggle_help(cx));
    h.keys("escape");
    assert!(h.read(|r| !r.shell.help_open()));
    let text = h.cx.update(|_, cx| view.read(cx).browser.search.input().read(cx).text());
    assert_eq!(text, "ねこ");
    click_box(&mut h);
    // After a click hit-tested on a longer line than the text, the cursor
    // stays in the text, and typing goes on without a panic.
    h.cx.update(|_, cx| view.read(cx).browser.search.input().clone().update(cx, |s, cx| s.go_to(999, false, cx)));
    h.keys("a");
    let text = h.cx.update(|_, cx| view.read(cx).browser.search.input().read(cx).text());
    assert_eq!(text, "ねこa");
}

#[gpui::test]
fn filters_and_sort_change_what_the_grid_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(Scope::Folder(trip.clone()), cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 7);
    h.update(|r, _| {
        r.browser.filter_kind(KindFilter::Videos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 0, "no videos here");
    h.update(|r, cx| {
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.set_sort(SortBy::Size);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.set_scope(Scope::All, cx);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 11);
    h.update(|r, _| {
        r.browser.set_sort(SortBy::Date);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    // The sidebar lists the source's folders, each before its subfolders,
    // with their counts.
    let folders =
        h.read(|r| r.base.lib.side_folders()[0].iter().map(|f| (f.name.clone(), f.count.all)).collect::<Vec<_>>());
    assert_eq!(folders, vec![("pngs".to_string(), 3), ("trip".to_string(), 7), ("day2".to_string(), 1)]);
}

#[gpui::test]
fn stars_are_given_from_the_grid_and_the_player_and_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right ctrl-4");
    let (i, stars) =
        h.read(|r| (r.browser.tiles.selected().unwrap(), r.base.lib.rating(r.browser.tiles.selected().unwrap())));
    assert_eq!(stars, 4);
    // 2 stars stay out of "3 stars and up"; the 4 is listed first.
    h.keys("right ctrl-2 right ctrl-5");
    h.update(|r, cx| r.set_scope(Scope::Rated, cx));
    assert_eq!(
        h.read(|r| r.browser.tiles.shown().iter().map(|&j| r.base.lib.rating(j)).collect::<Vec<_>>()),
        vec![5, 4]
    );
    // Plain digits still pick the panes; Ctrl+0 in the player takes the
    // stars away.
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.keys("ctrl-0");
    assert_eq!(h.read(|r| (r.base.lib.rating(i), r.viewer.panes.len())), (0, 1));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    // Saved: a fresh read of the database has them.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let saved = h.wait_for(|_| {
        let r = crate::db::ratings(&crate::db::open(&db).ok()?).ok()?;
        (r.len() == 2).then_some(r)
    });
    let mut stars: Vec<u8> = saved.expect("two files keep their stars").into_values().collect();
    stars.sort_unstable();
    assert_eq!(stars, vec![2, 5]);
}

/// Taking the shown picture out of the favorites it plays shows the next
/// one, and the next F acts on what is shown.
#[gpui::test]
fn unfavoriting_the_shown_picture_shows_the_next_favorite(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let find = |h: &mut Harness, n: &str| h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join(n)).unwrap());
    let favs = [find(&mut h, "trip/img_0.jpg"), find(&mut h, "trip/img_1.jpg"), find(&mut h, "trip/img_2.jpg")];
    for i in favs {
        h.update(|r, cx| r.marker().toggle_favorite(On::test(), i, cx));
    }
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, _| r.browser.select(favs[1]));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("f");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(favs[2]), "on to the next favorite");
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].screen.shown == Some(favs[2])).then_some(())).is_some(),
        "and it is shown"
    );
    h.keys("f");
    assert!(h.read(|r| r.base.lib.is_favorite(favs[0])), "F took out the shown picture, not another");
    assert!(!h.read(|r| r.base.lib.is_favorite(favs[2])));
}

/// The grid sorted by date taken and scrolled down stays where it is while the
/// dates are read, though each batch of dates sorts it again. It went back to
/// the top 256 files at a time.
#[gpui::test]
fn sorting_again_keeps_the_grid_where_it_was_scrolled(cx: &mut TestAppContext) {
    let dir = TempDir::new("resort-scroll");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 12, offset_in_item: px(30.0) }));
    h.settle();
    let before = h.read(|r| r.browser.grid.scroll_top());
    assert!(before > 0.0);
    // What a batch of dates read does (`read_taken`).
    h.update(|r, _| r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging));
    h.settle();
    assert_eq!(h.read(|r| r.browser.grid.scroll_top()), before);
}

/// End shows the last row even right after the grid was rebuilt, when the
/// list has drawn only the rows near the top.
#[gpui::test]
fn end_reaches_the_last_row_after_a_rebuild(cx: &mut TestAppContext) {
    let dir = TempDir::new("end-after-rebuild");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.browser.packing_mut().dirty = true);
    h.settle();
    h.keys("end");
    h.settle();
    let (top, row, rows, row_h, view) = h.read(|r| {
        let row = r.browser.rows().row_of(r.browser.tiles.selected().unwrap()).unwrap();
        (
            r.browser.grid.scroll_top(),
            row,
            r.browser.rows().rows.len(),
            r.browser.cell_w(),
            f32::from(r.browser.grid().viewport_bounds().size.height),
        )
    });
    assert_eq!(row, rows - 1);
    assert!(rows as f32 * row_h > view * 3.0, "a grid several screens long");
    assert!(top + view >= (row + 1) as f32 * row_h - 1.0, "the last row is on screen: top {top}, view {view}");
}

/// The rows past the screen are asked for after the ones on it, two screens
/// below, then one above, nearest first.
///
/// The list draws those rows only on its first frame after a rebuild, so they
/// are worked out from the row numbers. Without it Page Down landed on empty
/// tiles.
#[gpui::test]
fn the_rows_past_the_screen_are_asked_for_ahead(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-ahead");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 10, offset_in_item: px(0.0) }));
    h.settle();
    let wanted = h.update(|r, _| {
        // Nothing made yet, nothing drawn: only what lies ahead is asked for.
        r.base.pictures.grid_mut().clear();
        r.base.pictures.grid_mut().begin_frame();
        r.browser.grid.want_rows_ahead(&mut r.base.pictures);
        r.base.pictures.grid().wanted.iter().copied().collect::<Vec<_>>()
    });
    let (first, last, page) = h.read(|r| {
        let h = r.browser.cell_w();
        (
            (r.browser.grid.scroll_top() / h).floor() as usize,
            ((r.browser.grid.scroll_top() + r.browser.grid_h()) / h).ceil() as usize,
            r.browser.grid.page_rows(),
        )
    });
    let rows: Vec<usize> = h.read(|r| wanted.iter().map(|&i| r.browser.rows().row_of(i).unwrap()).collect());
    let mut expect: Vec<usize> = (last..last + 2 * page).collect();
    expect.extend((first - page..first).rev());
    let mut seen = rows;
    seen.dedup();
    assert_eq!(seen, expect, "below first, nearest first, then above");
}

/// While a tile on screen still waits for its thumbnail, nothing past the
/// screen is asked for. Made alongside, the rows ahead slowed a folder's first
/// screen.
#[gpui::test]
fn the_rows_ahead_wait_for_the_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-ahead-wait");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 10, offset_in_item: px(0.0) }));
    h.settle();
    let (on_screen, wanted) = h.update(|r, _| {
        r.base.pictures.grid_mut().clear();
        r.base.pictures.grid_mut().begin_frame();
        let first =
            r.browser.rows().rows[(r.browser.grid.scroll_top() / r.browser.cell_w().max(1.0)).floor() as usize][0];
        r.base.pictures.saw(first);
        r.browser.grid.want_rows_ahead(&mut r.base.pictures);
        (first, r.base.pictures.grid().wanted.iter().copied().collect::<Vec<_>>())
    });
    assert_eq!(wanted, vec![on_screen], "only the tile on screen is asked for");
}

/// While the grid moves, the rows on its way are asked for though tiles on
/// screen still wait.
///
/// So is the screen the last key moved to, not drawn yet. With Page Down held,
/// most tiles stayed empty though all had been made before.
#[gpui::test]
fn a_moving_grid_asks_for_the_rows_on_its_way(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-moving");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    let mut asked = |from: usize, to: usize| {
        h.update(|r, _| {
            r.base.pictures.grid_mut().clear();
            for row in [from.midpoint(from * 2 - to), from] {
                r.browser.grid().scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.0) });
                r.browser.grid.want_rows_ahead(&mut r.base.pictures);
            }
            // The frame drawn is of the rows before the key.
            r.base.pictures.grid_mut().begin_frame();
            r.base.pictures.saw(r.browser.rows().rows[from][0]);
            r.browser.grid().scroll_to(ListOffset { item_ix: to, offset_in_item: px(0.0) });
            r.browser.grid.want_rows_ahead(&mut r.base.pictures);
            let mut rows: Vec<usize> =
                r.base.pictures.grid().wanted.iter().map(|&i| r.browser.rows().row_of(i).unwrap()).collect();
            rows.dedup();
            let h = r.browser.cell_w().max(1.0);
            let screen = to..((r.browser.grid.scroll_top() + r.browser.grid_h()) / h).ceil() as usize;
            (rows, screen)
        })
    };
    let (rows, screen) = asked(8, 12);
    let expect: Vec<usize> = std::iter::once(8).chain(screen).collect();
    assert_eq!(rows[..expect.len()], expect, "what was drawn, then the screen now");
    let ahead = &rows[expect.len()..];
    assert!(ahead.len() > 2, "{rows:?}");
    assert!(ahead.iter().copied().eq((expect[expect.len() - 1] + 1..).take(ahead.len())), "then down: {rows:?}");
    let (rows, screen) = asked(20, 12);
    let ahead = &rows[1 + screen.len()..];
    assert!(ahead.len() > 2 && ahead.iter().copied().eq((0..12).rev().take(ahead.len())), "or up: {rows:?}");
}

/// A frame takes every thumbnail made by the time it is drawn. Taken in turn
/// with the keys, they came in only once Page Down was let go.
#[gpui::test]
fn a_frame_takes_every_thumbnail_made_before_it(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-taken");
    let lib = long_library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    h.settle();
    let sent = h.update(|r, _| {
        r.base.pictures.grid_mut().clear();
        let (side, epoch) = (r.base.pictures.grid().side(), r.base.pictures.grid().ask().epoch);
        // In place of the pool's, which something else takes from too.
        let (tx, rx) = async_channel::unbounded();
        r.base.pictures.come_from(rx);
        for i in 0..40 {
            let image = rosier_media::pixels::Bgra { width: 1, height: 1, pixels: vec![255; 4] };
            tx.try_send(crate::thumbpool::Done { i: nr(i), side, epoch, image: Some(image) }).ok().unwrap();
        }
        tx
    });
    h.update(|_, cx| cx.notify());
    h.settle();
    assert!(sent.is_empty(), "{} left", sent.len());
    assert!(h.read(|r| (0..40).all(|i| r.base.pictures.grid().get(nr(i)).is_some())));
}

#[gpui::test]
fn favorites_toggle_from_the_grid_and_the_player(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right f");
    assert!(h.read(|r| r.base.lib.is_favorite(r.browser.tiles.selected().unwrap())));
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    // Open it: the pane plays the favorites.
    h.keys("enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    assert_eq!(h.read(|r| r.viewer.panes[0].source.clone()), Some(crate::pane::PaneSource::Favorites));
    assert!(h.wait_frame(0));
    // Unfavorite from the player: the favorites list empties.
    h.keys("f");
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.viewer.panes[0].items.len())), (0, 0));
}

/// Opened from the favorites with only photos shown, the pane goes through the
/// favorite photos the grid lists. The favorite video added between them does
/// not come next, before or after the favorites change.
#[gpui::test]
fn favorites_opened_with_a_filter_keep_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let clip = root.join("clips/a.webm");
    std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let video = h.wait_for(|r| r.base.lib.find(&clip)).unwrap();
    let find = |h: &mut Harness, name: &str| h.read(|r| r.base.lib.find(&root.join("trip").join(name)).unwrap());
    let (a, c) = (find(&mut h, "img_1.jpg"), find(&mut h, "img_3.jpg"));
    h.update(|r, cx| {
        for i in [a, video, c] {
            r.marker().toggle_favorite(On::test(), i, cx);
        }
        r.set_scope(Scope::Favorites, cx);
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![a, c]);
    h.update(|r, cx| r.open(a, cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), vec![a, c], "the photos the grid lists");
    // Taking a favorite out keeps the filter; one put back comes last.
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), c, cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), vec![a]);
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), c, cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), vec![a, c]);
}

#[gpui::test]
fn opening_from_the_library_goes_through_its_tiles(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_2.jpg")).unwrap());
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    assert!(h.wait_frame(0));
    // What the library lists, in its order: every folder, not just trip/.
    let (items, shown, pos) =
        h.read(|r| (r.viewer.panes[0].items.clone(), r.browser.tiles.shown().to_vec(), r.viewer.panes[0].pos));
    assert_eq!(items, shown);
    assert_eq!(items[pos], first);
    h.keys("right");
    assert!(h.wait_frame(0));
    let cur = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(cur), "img_3.jpg");
    h.keys("left left");
    let cur = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(cur), "img_1.jpg");
    // Slideshow controls.
    h.keys("space");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow && r.viewer.panes[0].playing()));
    h.keys("= = -");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.interval.as_secs()), 6);
    h.keys("space");
    assert!(h.read(|r| !r.viewer.panes[0].playing()));
    // R goes round and round, in order, then shuffled.
    h.keys("s r r");
    assert!(h.read(|r| !r.viewer.panes[0].play.slideshow && r.viewer.panes[0].shuffled()));
    // Volume keys are a video's: over a picture they leave it alone (a
    // video's steps of 5 are checked with the videos).
    h.keys("up up down");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.volume), 80.0);
    // A due slide moves on with the clock.
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::Loop;
        p.play_pause();
        p.state_mut().play.interval = Duration::ZERO;
        r.tick(cx);
    });
    assert!(h.wait_frame(0));
    // Zoom in and back to fit.
    h.update(|r, cx| {
        r.viewer
            .sight_of(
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
            .zoom(2.0, (10.0, 10.0), cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 2.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 1.0);
    h.keys("escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    h.keys("escape escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "Esc has nothing to close there");
}

/// Enter in the library right after leaving the player goes on as it was, with
/// every pane, its list and its zoom. With another list in the library the file
/// opens in that.
#[gpui::test]
fn enter_goes_back_to_the_panes_as_they_were(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let all = h.read(|r| r.browser.tiles.shown().to_vec());
    h.update(|r, cx| r.set_split(2, cx));
    h.update(|r, cx| {
        r.play_in_pane(1, all[2], cx);
        r.play_in_pane(0, all[1], cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().view.zoom = 2.0;
        r.viewer.panes[0].play_mut().toggle_slideshow();
    });
    let was = |r: &Rosier| {
        let of = |p: &crate::pane::Pane| (p.current(), p.items.clone(), p.view.zoom, p.play.slideshow, p.generation);
        (r.viewer.panes.focused(), r.viewer.panes.iter().map(of).collect::<Vec<_>>())
    };
    let before = h.read(was);
    h.keys("escape enter");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    assert_eq!(h.read(was), before);
    // Also with an empty pane beside them, and not once the pane went on by itself.
    h.update(|r, cx| r.set_split(4, cx));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    let before = h.read(was);
    h.keys("escape enter");
    assert_eq!(h.read(was), before);
    h.update(|r, cx| r.set_split(2, cx));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    h.keys("escape");
    let left = h.read(|r| r.browser.tiles.selected());
    h.update(|r, _| r.viewer.panes[0].jump(0));
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), left);
    h.update(|r, _| r.viewer.panes[0].state_mut().view.zoom = 2.0);
    h.keys("escape");
    h.update(|r, _| {
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.recompute_keeping_place(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[0].view.zoom)), (Screen::Split, 1.0));
    // One that asked for a file takes it back with Esc. An empty one that did
    // not leaves the library there.
    h.update(|r, cx| r.screens().browse(Some(1), cx));
    h.keys("escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    h.update(|r, cx| r.set_split(4, cx));
    h.keys("escape escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
}

/// Scrolled away from the selection with the wheel, the keys go on from the
/// tiles in view instead of jumping back to it.
#[gpui::test]
fn keys_go_on_from_the_tiles_in_view(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Big tiles in a small window: a row or two at a time.
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    h.update(|r, _| r.browser.grid.resize_tiles(10.0, 0.0, 0.0));
    h.settle();
    h.keys("home");
    let first = h.read(|r| r.browser.tiles.selected());
    let at = point(px(600.0), px(300.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    for _ in 0..20 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        h.settle();
    }
    let in_view = h.read(|r| r.base.pictures.grid().visible.clone());
    assert!(!in_view.contains(&first.unwrap()), "scrolled away from the selection");
    // Ctrl+F is not F. It goes to the search box and leaves the selection
    // where it is, and Esc on the empty box comes back.
    h.keys("ctrl-f escape");
    assert_eq!(h.read(|r| r.browser.tiles.selected()), first);
    // An arrow first selects a tile in view.
    h.keys("down");
    let sel = h.read(|r| r.browser.tiles.selected().unwrap());
    assert!(in_view.contains(&sel), "{sel} not among {in_view:?}");
    // Back to the top, then away again: Page Up goes on from the view, not
    // from the last tile selected at the top.
    h.keys("home");
    for _ in 0..20 {
        h.cx.simulate_event(gpui::ScrollEvent {
            position: at,
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        h.settle();
    }
    h.keys("pagedown");
    let row = |r: &Rosier| r.browser.rows().row_of(r.browser.tiles.selected().unwrap());
    assert!(h.read(row) > Some(1), "{:?}", h.read(row));
}

/// The window was made shorter in the viewer. Back in the library the picture just seen is in
/// view.
#[gpui::test]
fn the_picture_seen_last_is_in_view_in_a_shorter_window(cx: &mut TestAppContext) {
    let dir = TempDir::new("shorter");
    let src = dir.0.join("Pictures");
    for i in 0..150u8 {
        picture(&src.join(format!("p{i:03}.png")), 16, 16, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    h.cx.simulate_resize(gpui::size(px(1100.0), px(1050.0)));
    h.settle();
    h.keys("home enter end");
    assert!(h.wait_frame(0));
    h.cx.simulate_resize(gpui::size(px(1100.0), px(460.0)));
    h.settle();
    h.keys("escape");
    h.settle();
    let (top, tile, view) = h.read(|r| {
        let row = r.browser.rows().row_of(r.browser.tiles.selected().unwrap()).unwrap();
        (
            row as f32 * r.browser.cell_w() - r.browser.grid.scroll_top(),
            r.browser.cell_w(),
            r.browser.grid.rows_view_h(),
        )
    });
    assert!(top >= -0.5 && top + tile <= view + 0.5, "{top} + {tile} in {view}");
}

/// Page Down and Up move the view with the selection. The selected tile stays
/// at the same height on screen until an end of the list stops the view.
#[gpui::test]
fn paging_keeps_the_selection_where_it_is_on_screen(cx: &mut TestAppContext) {
    let dir = TempDir::new("paging");
    let src = dir.0.join("Pictures");
    for i in 0..150u8 {
        picture(&src.join(format!("p{i:03}.png")), 16, 16, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    let page = h.read(|r| r.browser.grid.page_rows());
    let rows = h.read(|r| r.browser.rows().rows.len());
    assert!(rows > page * 3, "{rows} rows, {page} a page");
    h.keys("home down");
    h.settle();
    let on_screen = |r: &Rosier| {
        let row = r.browser.rows().row_of(r.browser.tiles.selected().unwrap()).unwrap();
        row as f32 * r.browser.cell_w().max(1.0) - r.browser.grid.scroll_top()
    };
    let y = h.read(on_screen);
    h.keys("pagedown");
    h.settle();
    assert_eq!(h.read(|r| r.browser.rows().row_of(r.browser.tiles.selected().unwrap())), Some(1 + page));
    assert_eq!(h.read(on_screen), y, "Page Down keeps the selection's height");
    h.keys("pagedown pageup");
    h.settle();
    assert_eq!(h.read(on_screen), y, "and Page Up too");
    // Back where it started; then at the top the view cannot move up, but
    // the selection does.
    h.keys("pageup");
    h.settle();
    assert_eq!(
        h.read(|r| (r.browser.rows().row_of(r.browser.tiles.selected().unwrap()), r.browser.grid.scroll_top())),
        (Some(1), 0.0)
    );
    h.keys("pageup");
    h.settle();
    assert_eq!(h.read(|r| r.browser.rows().row_of(r.browser.tiles.selected().unwrap())), Some(0));
    assert_eq!(h.read(|r| r.browser.grid.scroll_top()), 0.0);
    // The arrows still scroll only to reveal.
    h.keys("down");
    h.settle();
    assert_eq!(h.read(|r| r.browser.grid.scroll_top()), 0.0);
}

/// Ctrl+0 takes the stars away and says so, by name, in the library's status
/// bar, and over the pane in the viewer.
#[gpui::test]
fn ctrl_0_says_it_took_the_stars_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right");
    let i = h.read(|r| r.browser.tiles.selected().unwrap());
    let name = h.read(|r| r.base.lib.path(i).unwrap().file_name().unwrap().to_string_lossy().into_owned());
    let said = crate::i18n::tf("note.unrated", &[("name", name)]);
    h.update(|r, _| r.base.ingest.close_note());
    h.keys("ctrl-0");
    assert_eq!(h.read(|r| r.base.ingest.note().cloned()), None, "no stars to take off: nothing said");
    h.keys("ctrl-3 ctrl-0");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 0);
    assert_eq!(h.read(|r| r.base.ingest.note().cloned()), Some(said.clone()));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-2 ctrl-0");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 0);
    assert_eq!(h.read(|r| r.viewer.note_over(0)), Some(said));
}

/// Taking a file out of the favorites (or stars below three) while that list
/// shows selects the file that took its place, not the first. Ctrl+F is not F.
#[gpui::test]
fn unmarking_in_a_filtered_list_keeps_the_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let some: Vec<EntryIx> = h.read(|r| {
        r.browser
            .tiles
            .shown()
            .iter()
            .copied()
            .filter(|&i| !r.base.lib.entries()[i].path.ends_with("broken.jpg"))
            .take(5)
            .collect()
    });
    for &i in &some {
        h.update(|r, cx| r.marker().toggle_favorite(On::test(), i, cx));
    }
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 5);
    // Ctrl+F (the search box) does not touch the heart.
    h.keys("home ctrl-f escape");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 5);
    // The middle one goes: the one after it is selected.
    h.keys("home right right");
    let after = h.read(|r| r.browser.tiles.shown()[3]);
    h.keys("f");
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.tiles.selected())), (4, Some(after)));
    // The last one goes: the one before it.
    h.keys("end");
    let before = h.read(|r| r.browser.tiles.shown()[2]);
    h.keys("f");
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.tiles.selected())), (3, Some(before)));
    // Down to none: no selection.
    h.keys("f f f");
    assert_eq!(h.read(|r| (r.browser.tiles.shown().len(), r.browser.tiles.selected())), (0, None));
}

#[gpui::test]
fn ctrl_wheel_resizes_tiles_around_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let before = h.read(|r| r.browser.grid.tile_size());
    h.update(|r, _| r.browser.grid.resize_tiles(1.08, 10.0, 10.0));
    assert!(h.read(|r| r.browser.grid.tile_size()) > before);
    h.update(|r, _| r.browser.grid.resize_tiles(0.01, 10.0, 10.0));
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), crate::theme::TILE_MIN);
}

/// In a narrow window the fit menu opened from "…" replaces it. Left open,
/// "…" lay over the menu's first row.
#[gpui::test]
fn the_fit_menu_replaces_the_narrow_more_menu(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(480.0), px(700.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.controls.more = true;
        cx.notify();
    });
    h.settle();
    let y = h.read(|r| r.base.window.titlebar_h()) + 81.0;
    let opened = (0..40).map(|k| 100.0 + 8.0 * k as f32).find(|x| {
        h.update(|r, cx| {
            r.viewer.controls.more = true;
            cx.notify();
        });
        press(&mut h, point(px(*x), px(y)), 1);
        h.read(|r| r.viewer.controls.menu().is_some_and(|m| m.1 == PaneMenu::Fit))
    });
    assert!(opened.is_some(), "the fit button");
    assert!(!h.read(|r| r.viewer.controls.more));
}

/// With a dialog over the library, the wheel with Ctrl, a pinch and a press
/// at the scroll bar's place leave the tiles behind it alone.
#[gpui::test]
fn the_grid_behind_a_dialog_hears_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let size = h.cx.update(|window, _| window.viewport_size());
    let at = point(size.width / 2.0, size.height / 2.0);
    let ctrl = if cfg!(target_os = "macos") { Modifiers::command() } else { Modifiers::control() };
    h.update(|r, cx| {
        r.browser.set_tile_size(crate::theme::TILE_MAX);
        r.shell.open_help();
        cx.notify();
    });
    h.settle();
    let tile = h.read(|r| r.browser.grid.tile_size());
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    wheel(&mut h, at, -3.0, ctrl);
    h.cx.simulate_event(gpui::PinchEvent { position: at, delta: -0.2, ..Default::default() });
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), tile);
    for k in 0..12 {
        let bar = point(size.width - px(8.0 + 2.0 * k as f32), size.height / 2.0);
        h.cx.simulate_mouse_down(bar, gpui::MouseButton::Left, Modifiers::none());
        assert!(h.read(|r| r.shell.bars.none_held()), "{k}");
        h.cx.simulate_mouse_up(bar, gpui::MouseButton::Left, Modifiers::none());
        h.update(|r, cx| {
            r.shell.open_help();
            cx.notify();
        });
    }
    h.update(|r, cx| {
        r.shell.close_help();
        cx.notify();
    });
    wheel(&mut h, at, -3.0, ctrl);
    assert!(h.read(|r| r.browser.grid.tile_size()) < tile, "without the dialog it does");
}

/// A narrow window keeps every control. What the bars have no room for is in
/// their "…" menus, which close with Esc and keep the keys meanwhile.
#[gpui::test]
fn a_narrow_window_moves_controls_into_more_menus(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(400.0), px(600.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let w = h.read(|r| r.viewer.panes[0].view.rect.2);
    assert!(!crate::viewer::ui::controls::bar_fits(false, false, w).0, "{w} px: the slideshow's controls go");
    for (open, name) in [(true, "bar"), (false, "top")] {
        h.update(|r, cx| {
            if open {
                r.viewer.controls.open_menu(0, PaneMenu::More);
            } else {
                r.viewer.controls.more = true;
            }
            cx.notify();
        });
        h.settle();
        assert!(h.read(|r| r.menu_open()), "{name}");
        assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)), "{name}: the controls stay up");
        let at = h.read(|r| r.viewer.panes[0].current());
        h.keys("right");
        assert_eq!(h.read(|r| r.viewer.panes[0].current()), at, "{name}: the keys stay with the menu");
        h.keys("escape");
        assert!(!h.read(|r| r.menu_open()), "{name}");
        assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split, "{name}: Esc closed only the menu");
    }
}

#[gpui::test]
fn sorting_by_date_taken_reads_the_photos_dates(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Copied photos: the file times say nothing, the Exif dates do.
    let dir = h._dir.0.join("Pictures/copied");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, stamp) in [
        ("a_last.jpg", "2024:05:01 09:00:00"),
        ("b_first.jpg", "2019:01:01 08:00:00"),
        ("c_middle.jpg", "2021:07:15 18:30:00"),
    ] {
        std::fs::write(dir.join(name), rosier_media::camera::tests::jpeg_taken_at(stamp)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let read = h.wait_for(|r| {
        let ids: Vec<i64> = ["a_last.jpg", "b_first.jpg", "c_middle.jpg"]
            .iter()
            .filter_map(|n| r.base.lib.find(&dir.join(n)).map(|i| r.base.lib.entries()[i].id))
            .collect();
        (ids.len() == 3 && ids.iter().all(|id| r.base.lib.learned.taken(*id).is_some_and(|t| t > 0))).then_some(())
    });
    assert!(read.is_some(), "the dates are read in the background");
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(dir.clone()), cx);
        r.browser.set_sort(SortBy::Taken);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    let names: Vec<String> =
        h.read(|r| r.browser.tiles.shown().to_vec()).into_iter().map(|i| h.name(Some(nr(i.row())))).collect();
    assert_eq!(names, vec!["a_last.jpg", "c_middle.jpg", "b_first.jpg"], "newest taken first");
}

/// The status bar's layout buttons switch the grid to pictures kept in shape.
///
/// Their sizes are read in the background only then, rows fill the width, and
/// the choice and the sizes stay for the next start.
#[gpui::test]
fn justified_rows_keep_each_pictures_shape(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/shapes");
    std::fs::create_dir_all(&dir).unwrap();
    // A wide and a tall PNG, read from their headers; a wide TIFF, whose
    // shape comes from its thumbnail instead.
    for (name, w, ht) in [("a_wide.png", 300, 100), ("b_tall.png", 100, 300), ("c_wide.tif", 240, 120)] {
        image::RgbImage::from_pixel(w, ht, image::Rgb([90, 140, 200])).save(dir.join(name)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let ix = |r: &Rosier, n: &str| r.base.lib.find(&dir.join(n));
    assert!(h.wait_for(|r| ix(r, "c_wide.tif")).is_some());
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    // Square tiles: no sizes read, every tile as wide as the next.
    assert!(h.read(|r| r.base.lib.shapes().is_empty()), "the square grid reads no sizes");
    let widths = |h: &mut Harness| {
        h.read(|r| ["a_wide.png", "b_tall.png", "c_wide.tif"].map(|n| r.browser.rows().span(ix(r, n).unwrap()).1))
    };
    let [a, b, c] = widths(&mut h);
    assert!(a == b && b == c, "square: {a} {b} {c}");
    // Justified: the 3:1 PNG nine times as wide as the 1:3 one, the 2:1
    // TIFF six times once its thumbnail is made (less the gaps).
    h.update(|r, cx| {
        r.browser.toggle_justified(cx);
        r.queues().read_shapes(cx);
    });
    assert!(h.read(|r| r.browser.justified()));
    let shaped = h.wait_for(|r| {
        let w = ["a_wide.png", "b_tall.png", "c_wide.tif"].map(|n| r.browser.rows().span(ix(r, n).unwrap()).1);
        (w[0] > 2.0 * w[1] && w[2] > 1.5 * w[1]).then_some(w)
    });
    assert!(shaped.is_some(), "tiles follow the pictures: {:?}", widths(&mut h));
    let id = h.read(|r| r.base.lib.entries()[ix(r, "a_wide.png").unwrap()].id);
    assert_eq!(h.read(|r| r.base.lib.shapes().get(&id).copied()), Some((300, 100)));
    // Kept for the next start: the layout and the sizes read.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a_wide.png"))).is_some());
    assert!(h.read(|r| r.browser.justified()));
    assert_eq!(h.read(|r| r.base.lib.shapes().get(&id).copied()), Some((300, 100)));
    // Square again from the other button.
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| {
        r.browser.toggle_justified(cx);
        r.queues().read_shapes(cx);
    });
    assert!(!h.read(|r| r.browser.justified()));
    let [a, b, _] = widths(&mut h);
    assert_eq!(a, b);
}

/// A window opened under the pointer does not start the video under it, but
/// waits until the pointer moves.
///
/// On the screenshot runners' desktop the pointer left by the spec before
/// sometimes rested on the first tile, a video, which played on and the screen
/// never settled.
#[gpui::test]
fn a_tile_under_a_pointer_that_never_moved_waits_for_it_to_move(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("comic.cbz");
    let page = {
        let b = rosier_media::pixels::Bgra { width: 40, height: 60, pixels: vec![200; 40 * 60 * 4] };
        rosier_media::turbo::encode(&b, 90).unwrap()
    };
    rosier_media::book::tests::zip_of(&book, &[("0.jpg", &page), ("1.jpg", &page)]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&book)).unwrap();
    h.update(|r, cx| {
        r.browser.pointed_mut().moved = false;
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            (96, 96),
            cx,
        );
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    h.settle();
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "nothing starts under a still pointer");
    h.update(|r, cx| {
        r.browser
            .tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures)
            .pointer_seen(cx);
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    let mut started = false;
    for _ in 0..200 {
        h.settle();
        started = h.read(|r| r.browser.pointed().play.as_ref().is_some_and(|tp| tp.entry == i));
        if started {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(started, "it starts once the pointer moves");
}

/// A picture that opens in the viewer (a drop, a click) takes the keys from the
/// search box. The box is not drawn there, and Esc, the arrows and Space did
/// nothing until a click.
#[gpui::test]
fn the_viewer_takes_the_keys_from_the_search_box(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.wait_for(|r| r.base.lib.entries().named("img_0.jpg")).unwrap();
    h.keys("ctrl-f");
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    h.keys("escape");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "Esc went back");
}

/// A rescan deletes the thumbnails of a picture that is gone from the disk
/// cache, and leaves the others'.
#[gpui::test]
fn a_deleted_pictures_thumbnail_goes_from_the_cache(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-gone");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    for (i, name) in ["a.png", "b.png"].into_iter().enumerate() {
        picture(&src.join(name), 32, 32, i as u8);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let two = h.wait_for(|r| (r.base.lib.entries().len() == 2).then(|| r.base.lib.entries().to_vec())).unwrap();
    let side = crate::thumb::SQUARE_PX;
    for e in &two {
        crate::thumb::make(e, side).unwrap();
    }
    std::fs::remove_file(&two[0].path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|_| crate::thumb::cached(&two[0], side).is_none().then_some(())).is_some());
    assert!(crate::thumb::cached(&two[1], side).is_some());
}

/// So do those of a folder taken out of the library, whose files stay.
#[gpui::test]
fn a_folder_taken_out_takes_its_thumbnails_along(cx: &mut TestAppContext) {
    let dir = TempDir::new("thumbs-taken-out");
    let folders = ["out", "kept"].map(|n| dir.0.join(n));
    for (i, folder) in folders.iter().enumerate() {
        std::fs::create_dir_all(folder).unwrap();
        picture(&folder.join("a.png"), 32, 32, i as u8);
    }
    let mut h = Harness::open_in(cx, dir, folders.to_vec());
    let two = h.wait_for(|r| (r.base.lib.entries().len() == 2).then(|| r.base.lib.entries().to_vec())).unwrap();
    let side = crate::thumb::SQUARE_PX;
    for e in &two {
        crate::thumb::make(e, side).unwrap();
    }
    let (out, kept): (Vec<_>, Vec<_>) = two.iter().partition(|e| e.path.ends_with("out/a.png"));
    let id = h.read(|r| r.base.lib.sources().iter().find(|s| s.path.ends_with("out")).unwrap().id);
    h.update(|r, cx| r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx));
    assert!(h.wait_for(|_| crate::thumb::cached(out[0], side).is_none().then_some(())).is_some());
    assert!(crate::thumb::cached(kept[0], side).is_some());
    assert!(out[0].path.exists());
}

/// Started while the drive is out, rosier could read no photo. Back in, the
/// photos have the dates they were taken, and not "none" for good.
#[gpui::test]
fn dates_are_read_again_once_the_drive_is_back(cx: &mut TestAppContext) {
    let dir = TempDir::new("dates-drive-out");
    let (drive, out) = (dir.0.join("drive"), dir.0.join("out"));
    std::fs::create_dir_all(&drive).unwrap();
    std::fs::write(drive.join("a.jpg"), rosier_media::camera::tests::jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
    std::fs::create_dir_all(dir.0.join("data")).unwrap();
    {
        let mut conn = crate::db::open(&dir.0.join("data/rosier.db")).unwrap();
        crate::db::add_source(&conn, &drive).unwrap();
        let src = crate::db::sources(&conn).unwrap().remove(0);
        crate::db::sync_source(&mut conn, &src).unwrap();
    }
    std::fs::rename(&drive, &out).unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading() && r.base.lib.entries().is_empty())
            .then_some(()))
            .is_some()
    );
    let dir = h.close();
    std::fs::rename(&out, &drive).unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    let date = |r: &Rosier| r.base.lib.learned.taken(r.base.lib.entries().iter().next()?.id);
    assert!(h.wait_for(date).unwrap() > 0);
}

/// So have a book its number of pages and a video its length, when the drive
/// was out as they were read.
#[gpui::test]
fn pages_and_lengths_are_read_again_once_the_drive_is_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let mut files = vec![dir.join("0.cbz")];
    comic(&files[0], (0..3).map(|_| png(60, 90, 80)));
    if rosier_media::mpv::can_load() {
        files.push(dir.join("0.mp4"));
        std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4"), &files[1]).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let known = |r: &Rosier| {
        files.iter().all(|f| r.base.lib.find(f).is_some_and(|i| r.base.lib.duration(i).is_some())).then_some(())
    };
    assert!(h.wait_for(known).is_some());
    let away = h._dir.0.join("away");
    // Windows moves no folder while a file in it is read, as for its tile.
    assert!(h.wait_for(|_| std::fs::rename(&dir, &away).ok()).is_some());
    // Read while it is out, before rosier knows.
    h.update(|r, cx| {
        probe::hold_rescans(true);
        for f in &files {
            let id = r.base.lib.entries()[r.base.lib.find(f).unwrap()].id;
            r.base.lib.watch_mut().remove(&id);
        }
        r.base.ingest.probe_durations(&r.base.lib, &r.base.home, cx);
        r.base.ingest.count_pages(&r.base.lib, r.base.record.private(), &r.base.pictures, &r.base.home, cx);
    });
    let idle = |r: &Rosier| (!r.base.ingest.reads("video lengths") && !r.base.ingest.reads("book pages")).then_some(());
    assert!(h.wait_for(idle).is_some());
    assert!(h.read(|r| known(r).is_none()));
    assert!(h.wait_for(|_| std::fs::rename(&away, &dir).ok()).is_some());
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert!(h.wait_for(known).is_some());
}

/// A picture is read from the moment the mouse button goes down on it, and is
/// there when the button is let go. Dragged off, it is let go of.
#[gpui::test]
fn a_picture_is_read_as_the_button_goes_down(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.settle();
    let i = h
        .read(|r| {
            r.browser.tiles.shown().iter().copied().find(|&i| r.base.lib.entries()[i].path.ends_with("img_0.jpg"))
        })
        .unwrap();
    let at = drawn_bounds(&format!("tile-{i}")).expect("the tile is drawn").center();
    let left = gpui::MouseButton::Left;
    h.cx.simulate_mouse_down(at, left, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.early().is_some() && r.base.nav.in_library()));
    h.cx.simulate_mouse_up(at, left, Modifiers::none());
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.early().is_none()
        && r.viewer.panes[0].screen.shown == Some(i)
        && r.viewer.panes[0].current() == Some(i)));

    h.update(|r, cx| r.screens().browse(None, cx));
    h.settle();
    let other = h
        .read(|r| {
            r.browser.tiles.shown().iter().copied().find(|&k| k != i && r.base.lib.entries()[k].kind == Kind::Image)
        })
        .unwrap();
    let at = drawn_bounds(&format!("tile-{other}")).expect("the tile is drawn").center();
    h.cx.simulate_mouse_down(at, left, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.early().is_some()));
    h.cx.simulate_mouse_up(gpui::point(gpui::px(2.0), gpui::px(2.0)), left, Modifiers::none());
    h.settle();
    std::thread::sleep(Duration::from_millis(1100));
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.viewer.early().is_none() && r.base.nav.in_library()));
}

/// A picture written over while it is read is read again.
#[gpui::test]
fn a_picture_written_over_while_it_is_read_shows_as_it_is_now(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    let (open, gate) = async_channel::bounded(1);
    probe::close_gate("picture", gate);
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    h.settle();
    picture(&path, 77, 33, 200);
    let size = std::fs::metadata(&path).unwrap().len();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries()[r.base.lib.find(&path)?].size == size).then_some(())).is_some());
    open.try_send(()).unwrap();
    assert_eq!(
        h.wait_for(|r| (r.viewer.panes[0].view.full == (77, 33)).then_some(())),
        Some(()),
        "{:?}",
        h.read(|r| r.viewer.panes[0].view.full)
    );
}

/// A picture hidden after a list was opened is not in it any more once it left the library,
/// also when the same tile is opened again.
#[gpui::test]
fn a_picture_hidden_since_is_not_in_the_list_opened_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let [first, second, third] =
        [1, 2, 3].map(|k| h.read(|r| r.base.lib.find(&root.join(format!("img_{k}.jpg"))).unwrap()));
    h.update(|r, cx| r.open(first, cx));
    assert!(h.wait_frame(0));
    h.keys("escape");
    h.update(|r, cx| r.marker().toggle_hidden(second, cx));
    for scope in [Scope::Favorites, Scope::All] {
        h.update(|r, cx| r.set_scope(scope, cx));
        h.settle();
    }
    assert!(!h.read(|r| r.browser.tiles.shown().contains(&second)));
    h.update(|r, cx| r.open(first, cx));
    assert!(h.wait_frame(0));
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(third));
}

/// A picture whose stars went is not gone through any more when the one beside it is opened
/// again from the rated ones.
#[gpui::test]
fn a_rated_picture_opened_again_goes_through_the_rated_ones(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let [a, b] = [1, 2].map(|k| h.read(|r| r.base.lib.find(&root.join(format!("img_{k}.jpg"))).unwrap()));
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, a, 5, cx);
        r.browser.set_rating(On::test(), &mut r.base, b, 5, cx);
        r.set_scope(Scope::Rated, cx);
        r.open(a, cx);
    });
    assert!(h.wait_frame(0));
    h.keys("escape");
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, b, 0, cx));
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), [a]);
    h.update(|r, cx| r.open(a, cx));
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), [a]);
}

/// A hidden picture made a favorite does not come into a pane that goes through the favorites.
#[gpui::test]
fn a_hidden_favorite_stays_out_of_the_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let [a, b] = [1, 2].map(|k| h.read(|r| r.base.lib.find(&root.join(format!("img_{k}.jpg"))).unwrap()));
    h.update(|r, cx| {
        r.marker().toggle_hidden(b, cx);
        r.marker().toggle_favorite(On::test(), a, cx);
        r.set_scope(Scope::Favorites, cx);
        r.open(a, cx);
        r.marker().toggle_favorite(On::test(), b, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), [a]);
}

/// Opened from the favorites with a search on, the pane takes in only a new favorite that
/// the search finds.
#[gpui::test]
fn favorites_opened_with_a_search_keep_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let find = |h: &mut Harness, name: &str| h.read(|r| r.base.lib.find(&root.join(name)).unwrap());
    let (a, b, c) = (find(&mut h, "img_1.jpg"), find(&mut h, "img_2.jpg"), find(&mut h, "img_3.jpg"));
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), a, cx);
        r.set_scope(Scope::Favorites, cx);
    });
    let search = h.read(|r| r.browser.search.input().clone());
    h.cx.update(|_, cx| search.update(cx, |s, cx| s.set_text("-img_2", cx)));
    h.settle();
    h.update(|r, cx| r.open(a, cx));
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), b, cx);
        r.marker().toggle_favorite(On::test(), c, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), vec![a, c]);
}
