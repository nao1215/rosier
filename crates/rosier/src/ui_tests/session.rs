//! What comes back after a restart or a smaller split.

use super::*;
use crate::entries::nr;

/// When a library folder empties while one of its pictures shows, the
/// library comes back instead of a pane left on "Loading" with nothing to load.
#[gpui::test]
fn the_library_shows_when_every_file_the_viewer_showed_is_gone(cx: &mut TestAppContext) {
    let dir = TempDir::new("viewer-file-gone");
    let outside = dir.0.join("Downloads");
    std::fs::create_dir_all(&outside).unwrap();
    let pic = outside.join("only.png");
    picture(&pic, 32, 32, 1);
    let mut h = Harness::open_in(cx, dir, vec![outside, pic.clone()]);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    std::fs::remove_file(&pic).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.nav.in_library()).then_some(())).is_some(), "back in the library");
}

/// When the last session showed a file that has moved since, rosier opens on
/// the library, not on a viewer that can never load it.
#[gpui::test]
fn a_session_whose_file_moved_opens_the_library(cx: &mut TestAppContext) {
    let dir = TempDir::new("session-file-moved");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 32, 32, 1);
    let gone = src.join("moved.png");
    picture(&gone, 32, 32, 2);
    // The last run indexed both and showed moved.png, which has moved since.
    let db_path = dir.0.join("data/rosier.db");
    std::fs::create_dir_all(dir.0.join("data")).unwrap();
    {
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::add_source(&conn, &src).unwrap();
        for s in crate::db::sources(&conn).unwrap() {
            crate::db::sync_source(&mut conn, &s).unwrap();
        }
    }
    std::fs::rename(&gone, dir.0.join("moved-away.png")).unwrap();
    std::fs::write(
        crate::home::Home::at(db_path).session(),
        format!("player 1\npane-folder {}\nfile {}\n", src.display(), gone.display()),
    )
    .unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.ingest.last_session().is_none()).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
}

/// A session that names the panes' folders but no file (written by hand, as the
/// README recordings do) reopens the viewer. With no file listed, none of them
/// is gone.
#[gpui::test]
fn a_session_with_no_file_reopens_the_viewer(cx: &mut TestAppContext) {
    let dir = TempDir::new("session-no-file");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 32, 32, 1);
    let db_path = dir.0.join("data/rosier.db");
    std::fs::create_dir_all(dir.0.join("data")).unwrap();
    {
        let mut conn = crate::db::open(&db_path).unwrap();
        crate::db::add_source(&conn, &src).unwrap();
        for s in crate::db::sources(&conn).unwrap() {
            crate::db::sync_source(&mut conn, &s).unwrap();
        }
    }
    // As the library keeps it (canonical: /private/var on macOS, \\?\ on Windows).
    let folder = rosier_media::media::canonical_or_original(&src);
    std::fs::write(crate::home::Home::at(db_path).session(), format!("player 1\npane-folder {}\n", folder.display()))
        .unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.ingest.last_session().is_none()).then_some(())).is_some()
    );
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
}

/// A file hidden from the grid stays (dimmed) until the grid changes list, then
/// shows only in the hidden list, also after a restart. Shown again from there,
/// it comes back to the library.
#[gpui::test]
fn files_hide_one_by_one_and_come_back_from_the_hidden_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let pic = root.join("trip/img_2.jpg");
    let i = h.read(|r| r.base.lib.find(&pic).unwrap());
    let all = h.read(|r| r.browser.tiles.shown().len());
    let counts = |r: &Rosier| {
        (
            r.base.lib.count_in_source(0, crate::library::KindFilter::All),
            r.base.lib.side_folders()[0].iter().find(|f| f.name == "trip").unwrap().count.all,
        )
    };
    let before = h.read(counts);
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    h.settle();
    assert!(h.read(|r| r.base.lib.is_hidden(i)));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), all, "still in the grid until it changes list");
    assert_eq!(h.read(counts), (before.0 - 1, before.1 - 1), "the sidebar counts leave it out at once");
    // Another list, and back: gone from the library and from its folder.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), all - 1);
    assert!(!h.read(|r| r.browser.tiles.shown().contains(&i)));
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    assert!(!h.read(|r| r.browser.tiles.shown().contains(&i)));
    // The viewer going through the folder skips it.
    let next = h.read(|r| r.base.lib.find(&root.join("trip/img_1.jpg")).unwrap());
    h.update(|r, cx| r.play_in_pane(0, next, cx));
    assert!(!h.read(|r| r.viewer.panes[0].items.contains(&i)));
    h.update(|r, cx| r.screens().browse(None, cx));

    let mut h = h.restart(cx);
    let i = h.read(|r| r.base.lib.find(&pic).unwrap());
    assert!(h.read(|r| r.base.lib.is_hidden(i)), "kept across a restart");
    assert_eq!(h.read(counts), (before.0 - 1, before.1 - 1));
    h.update(|r, cx| r.set_scope(Scope::Hidden, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![i]);
    // Shown again: it stays in the hidden list until that changes.
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    h.update(|r, _| r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), vec![i]);
    assert!(!h.read(|r| r.base.lib.is_hidden(i)));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    assert!(h.read(|r| r.browser.tiles.shown().contains(&i)));
    assert_eq!(h.read(counts), before);
}

/// Stars, favorites and hidden files are saved in the order given, so quick
/// changes of mind end with the last one in the database.
#[gpui::test]
fn quick_changes_are_saved_in_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right");
    let i = h.read(|r| r.browser.tiles.selected().unwrap());
    let id = h.read(|r| r.base.lib.entries()[i].id);
    // All in one go, before anything runs in the background.
    h.update(|r, cx| {
        for stars in [3, 5, 1, 4, 2, 5] {
            r.browser.set_rating(On::test(), &mut r.base, i, stars, cx);
        }
        for _ in 0..3 {
            r.marker().toggle_favorite(On::test(), i, cx);
        }
        for _ in 0..3 {
            r.marker().toggle_hidden(i, cx);
        }
    });
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        let stars = crate::db::ratings(&conn).ok()?.get(&id).copied();
        let fav = crate::db::favorites(&conn).ok()?.contains(&id);
        let hidden = crate::db::hidden_items(&conn).ok()?.contains(&id);
        (stars == Some(5) && fav && hidden).then_some(())
    });
    assert!(saved.is_some(), "the last stars (5), favorite and hidden (each toggled three times: on) are saved");
    // A save that fails says so, in the library and over the viewer.
    let conn = crate::db::open(&db).unwrap();
    conn.execute_batch("CREATE TRIGGER no BEFORE UPDATE ON rating BEGIN SELECT RAISE(ABORT, 'no'); END;").unwrap();
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 3, cx));
    assert!(h.wait_for(|r| r.base.record.saver().save_error().cloned()).is_some());
    assert!(h.read(|r| r.base.ingest.note().is_some()));
}

/// Back in the library after files arrived while the viewer was open, the
/// file the viewer showed last is the one selected, though every entry
/// after the new file moved.
#[gpui::test]
fn the_library_selects_what_the_viewer_showed_after_a_rescan(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/esc");
    std::fs::create_dir_all(&dir).unwrap();
    picture(&dir.join("b.jpg"), 40, 40, 1);
    picture(&dir.join("c.jpg"), 40, 40, 2);
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let b = h.wait_for(|r| r.base.lib.find(&dir.join("b.jpg"))).unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.clone()), cx));
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_frame(0));
    h.keys("right");
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(shown), "c.jpg");
    // A file that sorts first arrives: b and c move up one.
    picture(&dir.join("a.jpg"), 40, 40, 3);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a.jpg"))).is_some());
    h.update(|r, cx| r.screens().browse(None, cx));
    assert_eq!(h.selected_name(), "c.jpg");
}

/// With fewer panes and then more again, the ones away come back where they
/// were, on their pictures and with their settings. The one looked at alone
/// goes back to its own place, on the picture it went on to.
#[gpui::test]
fn panes_come_back_when_there_are_more_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let four = on_panes(&mut h);
    h.keys("2");
    assert_eq!(on_panes(&mut h), four[..2]);
    h.keys("4");
    assert_eq!(on_panes(&mut h), four, "4, 2, 4");
    for ix in 0..4 {
        assert!(h.wait_frame(ix), "pane {ix} shows its picture");
    }

    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 2));
    h.keys("1");
    assert_eq!(on_panes(&mut h), four[2..3]);
    h.keys("right");
    let mut moved = four.clone();
    moved[2] = on_panes(&mut h).remove(0);
    assert_ne!(moved, four);
    h.keys("4");
    assert_eq!(on_panes(&mut h), moved, "4, 1, 4");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 2, "still on the one looked at");

    // By way of two: pane 2 has no place there and stands in the first.
    h.keys("1 2");
    assert_eq!(on_panes(&mut h), [moved[2].clone(), moved[1].clone()]);
    h.keys("4");
    assert_eq!(on_panes(&mut h), moved, "4, 1, 2, 4");
}

/// A pane away follows its files through a rescan, and one whose files are
/// all gone comes back empty.
#[gpui::test]
fn panes_away_follow_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let four = on_panes(&mut h);
    let file = |h: &mut Harness, ix: usize| {
        h.read(|r| r.base.lib.path(r.viewer.panes[ix].current().unwrap()).unwrap().to_path_buf())
    };
    let last = file(&mut h, 3);
    let dir = file(&mut h, 0).parent().unwrap().to_path_buf();
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    h.keys("1");
    let first = file(&mut h, 0);
    std::fs::copy(&first, dir.join("a_new.jpg")).unwrap();
    std::fs::remove_file(&last).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a_new.jpg"))).is_some());
    h.keys("4");
    let now = on_panes(&mut h);
    assert_eq!(now[..3], four[..3]);
    assert!(!now[3].0.is_empty() && now[3].0 != four[3].0, "what took its place: {}", now[3].0);
    assert_eq!(now[3].1, four[3].1);

    h.keys("1");
    std::fs::rename(&dir, h._dir.0.join("elsewhere")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&first).is_none().then_some(())).is_some());
    h.update(|r, cx| r.set_split(4, cx));
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.source.is_none())));
}

/// In sync, a pane coming back takes what the others were set to meanwhile.
#[gpui::test]
fn a_pane_coming_back_in_sync_takes_the_settings(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("e 1");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().view.fit = Fit::Actual;
        cx.notify();
    });
    h.settle();
    h.keys("4");
    h.settle();
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.view.fit == Fit::Actual)));
}

/// A shuffled folder read as pages comes back in the order it was in, and
/// off shuffle it has its own order again.
#[gpui::test]
fn a_shuffled_pane_comes_back_in_its_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let spread = rosier_media::book::Layout { spread: true, vertical: false, ..Default::default() };
    h.update(|r, cx| {
        r.viewer.panes[1].state_mut().list.order = PlayOrder::Shuffle;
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
                1,
            )
            .set_layout(Some(spread), cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    let orders =
        |r: &Rosier| (r.viewer.panes[1].items.clone(), r.viewer.panes[1].unshuffled.clone(), r.viewer.panes[1].pos);
    let was = h.read(orders);
    assert!(was.1.is_some());
    h.keys("1 4");
    assert_eq!(h.read(orders), was);
}

/// When the file of a pane that is away is deleted, the one that takes its
/// place starts from its own beginning.
#[gpui::test]
fn a_place_goes_with_its_file(cx: &mut TestAppContext) {
    let mut h = a_comic_and_a_picture(cx);
    h.update(|r, cx| {
        r.viewer
            .stepper_of(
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
            .advance(Step::by_hand(2), cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.set_split(1, cx);
    });
    let path = h.read(|r| {
        r.base.lib.entries().iter().find(|e| e.kind == rosier_media::media::Kind::Book).unwrap().path.clone()
    });
    let other = path.with_file_name("zz_next.cbz");
    comic(&other, (1..=5).map(|k| png(50, 70, k * 20)));
    std::fs::remove_file(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&other).and(r.base.lib.find(&path).is_none().then_some(()))).is_some());
    h.keys("2");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0);
}

#[gpui::test]
fn new_files_appear_without_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // settle gives up after about a second; under coverage on CI the ten
    // thumbnails can take longer than that.
    let kept = h.wait_for(|r| {
        let n = (0..11).filter(|&i| r.base.pictures.grid().get(nr(i)).is_some()).count();
        (n == 10).then_some(n)
    });
    assert_eq!(kept, Some(10));
    picture(&h._dir.0.join("Pictures/trip/img_9.jpg"), 50, 50, 3);
    let seen = h.wait_for(|r| (r.base.lib.entries().len() == 12).then_some(()));
    assert!(seen.is_some(), "the new picture was not picked up");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 12);
    // Thumbnails already made followed their files to the new order.
    let broken = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("broken.jpg")).unwrap());
    let shot = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("pngs/shot_1.png")).unwrap());
    assert!(h.read(|r| r.base.pictures.grid().failed(broken) && r.base.pictures.grid().get(shot).is_some()));
}

#[gpui::test]
fn the_last_session_comes_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let img = h.read(|r| r.base.lib.find(&src.join("trip/img_3.jpg")).unwrap());
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(src.join("pngs")), cx);
        r.browser.set_sort(SortBy::Size);
        r.browser.set_tile_size(240.0);
    });
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, img, cx));
    h.keys("r r > >");
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split, "back in the player");
    assert_eq!(
        h.read(|r| (
            r.viewer.panes.len(),
            r.viewer.panes.focused(),
            r.browser.listing().sort,
            r.browser.grid.tile_size()
        )),
        (2, 1, SortBy::Size, 240.0)
    );
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Folder(src.join("pngs")));
    assert_eq!(h.read(|r| r.viewer.panes[0].source.clone()), None);
    assert!(h.wait_frame(1));
    let cur = h.read(|r| r.viewer.panes[1].current());
    assert_eq!(h.name(cur), "img_3.jpg");
    assert_eq!(h.read(|r| (r.viewer.panes[1].shuffled(), r.viewer.panes[1].play.speed)), (true, 1.5));
    assert!(h.read(|r| r.viewer.panes[1].play.paused), "nothing starts playing by itself");
    // In the library nothing is lost of it.
    h.keys("escape escape");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[1].current())), (Screen::Browse, cur));
}

/// A picture renamed while rosier was closed is still the one its pane comes back on. Its old
/// name fails to open before the folders are read again.
#[gpui::test]
fn a_file_renamed_while_closed_comes_back_in_its_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let [left, right] =
        ["pngs/shot_1.png", "trip/img_3.jpg"].map(|f| h.read(|r| r.base.lib.find(&src.join(f)).unwrap()));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, left, cx);
        r.play_in_pane(1, right, cx);
    });
    assert!(h.wait_frame(1));
    h.update(|r, _| r.save_session());
    let dir = h.close();
    std::fs::rename(src.join("trip/img_3.jpg"), src.join("trip/best.jpg")).unwrap();
    let mut h = Harness::begin_in(cx, dir, Vec::new());
    probe::hold_rescans(true);
    assert!(h.wait_for(|r| r.viewer.panes.get(1)?.notes.error.as_ref().map(|_| ())).is_some(), "it waits for the scan");
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let on = |r: &Rosier| r.viewer.panes[1].current().and_then(|i| r.base.lib.path(i).map(Path::to_path_buf));
    let back = h.wait_for(|r| (on(r)? == src.join("trip/best.jpg") && r.viewer.panes[1].on_screen()).then_some(()));
    assert!(back.is_some(), "the pane is on {:?}", h.read(on));
}

/// One deleted while rosier was closed gives way to the next file of its folder.
#[gpui::test]
fn a_file_deleted_while_closed_gives_way_to_the_next(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let [left, right] =
        ["pngs/shot_1.png", "trip/img_3.jpg"].map(|f| h.read(|r| r.base.lib.find(&src.join(f)).unwrap()));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, left, cx);
        r.play_in_pane(1, right, cx);
    });
    assert!(h.wait_frame(1));
    h.update(|r, _| r.save_session());
    let dir = h.close();
    std::fs::remove_file(src.join("trip/img_3.jpg")).unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(h.wait_frame(1));
    let cur = h.read(|r| r.viewer.panes[1].current());
    assert_eq!(h.name(cur), "img_4.jpg");
}

#[gpui::test]
fn a_pane_opened_from_the_library_keeps_its_list_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let img = h.read(|r| r.base.lib.find(&src.join("trip/img_3.jpg")).unwrap());
    // Every folder, largest first: the pane goes through that list, not
    // through img_3's folder in name order.
    h.update(|r, cx| {
        r.browser.set_sort(SortBy::Size);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(img, cx);
    });
    let list =
        |r: &Rosier| (r.viewer.panes[0].items.iter().map(|i| i.row()).collect::<Vec<_>>(), r.viewer.panes[0].pos);
    let before = h.read(list);
    assert!(h.read(|r| r.viewer.panes[0].items == r.browser.tiles.shown()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(list), before);
    assert!(h.read(|r| r.viewer.panes[0].listed), "a change to the library keeps the list too");
}

/// Back in the library, the selection is on the file the viewer showed
/// last, not on the one that was opened.
#[gpui::test]
fn the_library_selects_the_file_the_viewer_showed_last(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split);
    let opened = h.read(|r| r.browser.tiles.selected());
    h.keys("right");
    h.keys("right");
    h.settle();
    let now = h.read(|r| r.viewer.panes[0].current());
    assert_ne!(now, opened);
    h.keys("escape");
    h.settle();
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.browser.tiles.selected())), (Screen::Browse, now));
}

/// Starts rosier again with a session of an older version, which kept no list of a pane.
fn restart_from_an_older_version(h: Harness, cx: &mut TestAppContext) -> Harness {
    let dir = h.close();
    let file = dir.0.join("data/session");
    let session = std::fs::read_to_string(&file).unwrap();
    assert!(session.contains("\npane-scope "));
    let without: Vec<&str> = session.lines().filter(|line| !line.starts_with("pane-scope ")).collect();
    std::fs::write(&file, without.join("\n")).unwrap();
    Harness::open_in(cx, dir, Vec::new())
}

/// A pane went on from the library's list to a file in another folder than the
/// one it began in, and the library lists something else now. Started again after
/// a version that kept no list, it is on that file, not on one of the folder it began in.
#[gpui::test]
fn a_file_reached_through_the_library_comes_back_without_its_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.browser.tiles.shown()[0]);
    let folder = |r: &Rosier, i: EntryIx| r.base.lib.path(i).unwrap().parent().unwrap().to_path_buf();
    h.keys("home enter");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    for _ in 0..h.read(|r| r.browser.tiles.shown().len()) {
        if h.read(|r| folder(r, nr(r.viewer.panes[0].current().unwrap().row())) != folder(r, nr(first.row()))) {
            break;
        }
        h.update(|r, cx| {
            r.viewer
                .stepper_of(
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
                .by_hand(1, cx);
        });
    }
    let on = |r: &Rosier| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf);
    let (file, began) = h.read(|r| (on(r).unwrap(), folder(r, nr(first.row()))));
    assert_ne!(file.parent(), Some(began.as_path()));
    assert!(h.read(|r| r.viewer.panes[0].listed));
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.set_scope(Scope::Favorites, cx);
        r.save_session();
    });
    let mut h = restart_from_an_older_version(h, cx);
    h.wait_for(|r| r.viewer.panes[0].source.is_some().then_some(()));
    assert_eq!(h.read(on), Some(file.clone()));
    // It goes on through the folder of that file.
    let source = crate::pane::PaneSource::Folder(file.parent().unwrap().to_path_buf());
    assert_eq!(h.read(|r| r.viewer.panes[0].source.clone()), Some(source));
}

/// The same for a comic, which counts as a folder of its own.
#[gpui::test]
fn a_comic_reached_through_the_library_comes_back_without_its_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let books = h.read(|r| r.base.lib.sources()[0].path.join("zz"));
    std::fs::create_dir_all(&books).unwrap();
    comic(&books.join("one.cbz"), (1..=3).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let path = books.join("one.cbz");
    assert!(h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.keys("end left enter");
    for _ in 0..20 {
        if h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)) == Some(path.as_path())) {
            break;
        }
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
        h.update(|r, cx| {
            r.viewer
                .stepper_of(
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
                .by_hand(1, cx);
        });
    }
    assert!(h.read(|r| r.viewer.panes[0].listed));
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.set_scope(Scope::Favorites, cx);
        r.save_session();
    });
    let mut h = restart_from_an_older_version(h, cx);
    h.wait_for(|r| r.viewer.panes[0].source.is_some().then_some(()));
    let on = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(on, Some(path));
}

/// Rosier starts in the library, and a picture opened there comes up beside the
/// other panes of the last run, which load too.
#[gpui::test]
fn the_other_panes_load_as_a_picture_is_opened_from_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let find = |h: &mut Harness, name: &str| {
        let path = trip.join(name);
        h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap()
    };
    h.keys("2");
    for (ix, name) in ["img_1.jpg", "img_2.jpg"].into_iter().enumerate() {
        let i = find(&mut h, name);
        h.update(|r, cx| r.play_in_pane(ix, i, cx));
    }
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.save_session();
    });
    let mut h = h.restart(cx);
    let i = find(&mut h, "img_3.jpg");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    h.update(|r, cx| r.open(i, cx));
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes.len())), (Screen::Split, 2));
    let shown = |r: &Rosier| r.viewer.panes.iter().all(|p| p.on_screen()).then_some(());
    assert!(h.wait_for(shown).is_some(), "a pane goes on loading");
}

/// A picture opened in an empty pane is read once.
#[gpui::test]
fn a_picture_opened_is_read_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(probe::counted(Count::Loads), 1);
}

/// Two rosiers on one library keep each other's settings. The last to close
/// wrote its own over all of them, the lock turned on in the other too.
#[gpui::test]
fn a_setting_changed_in_another_rosier_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.home.session());
    h.update(|r, _| r.save_session());
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    std::fs::write(&file, format!("{text}lock-after 5\n")).unwrap();
    h.update(|r, _| {
        r.viewer.set_fade(!r.viewer.fade());
        r.save_session();
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.lines().any(|l| l == "lock-after 5"), "{text}");
    let fade = if h.read(|r| r.viewer.fade()) { "fade 1" } else { "fade 0" };
    assert!(text.lines().any(|l| l == fade), "its own too: {text}");
    // The next save has it as well.
    h.update(|r, _| {
        r.base.window.choose_scheme(Some(true));
        r.save_session();
    });
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.lines().any(|l| l == "lock-after 5") && text.lines().any(|l| l == "scheme light"), "{text}");
    // A damaged file is written anew.
    std::fs::write(&file, b"scope all\n\xff").unwrap();
    h.update(|r, _| {
        r.base.window.choose_scheme(Some(false));
        r.save_session();
    });
    assert!(std::fs::read_to_string(&file).unwrap().lines().any(|l| l == "scheme dark"));
}

/// What is set while the library is still read stays when rosier quits before it is there.
#[gpui::test]
fn a_setting_changed_before_the_library_is_there_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| r.save_session());
    let dir = h.close();
    let h = Harness::begin_in(cx, dir, Vec::new());
    let mut cx = h.cx;
    let file = cx.update(|_, cx| {
        h.view.update(cx, |r, _| {
            assert!(!r.base.ingest.is_loaded());
            r.base.settings.wheel_zooms = true;
            r.save_session();
            r.base.record.saver().finish_session();
            r.base.home.session()
        })
    });
    let text = std::fs::read_to_string(file).unwrap();
    assert!(text.lines().any(|l| l == "wheel zoom") && text.contains("scope "), "{text}");
}

/// Stars given to a picture another rosier took out go to no other picture.
#[gpui::test]
fn stars_of_a_file_that_is_out_go_to_no_other(cx: &mut TestAppContext) {
    let dir = TempDir::new("numbers");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 20, 20, 1);
    picture(&dir.0.join("Other/b.png"), 20, 20, 2);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let (db, id, source) =
        h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.entries()[nr(0)].id, r.base.lib.sources()[0].id));
    probe::hold_rescans(true);
    let mut conn = crate::db::open(&db).unwrap();
    crate::db::remove_source(&conn, source).unwrap();
    crate::db::add_source(&conn, &h._dir.0.join("Other")).unwrap();
    let other = crate::db::sources(&conn).unwrap().remove(0);
    crate::db::sync_source(&mut conn, &other).unwrap();
    assert_ne!(crate::db::present_items(&conn).unwrap()[0].id, id);
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, nr(0), 5, cx));
    h.settle();
    let saved = h.update(|r, _| r.base.record.saver().saved());
    h.settle();
    assert!(saved.try_recv().is_ok());
    assert!(crate::db::ratings(&conn).unwrap().is_empty());
}
