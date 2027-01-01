//! Comics and folders read as pages.

use super::*;
use crate::entries::nr;

/// A library with two comics of six pages, a.cbz and b.cbz, and where they
/// are in it.
pub(super) fn two_comics(cx: &mut TestAppContext) -> (Harness, EntryIx, EntryIx) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = ["a.cbz", "b.cbz"].map(|name| dir.join(name));
    for path in &mut paths {
        comic(path, (1..=6).map(|k| png(60, 90, k * 30)));
        *path = path.canonicalize().unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let [a, b] = paths.map(|path| h.wait_for(|r| r.base.lib.find(&path)).unwrap());
    (h, nr(a.row()), nr(b.row()))
}

/// The rows a page holds come from the list's real height, also when the
/// search box takes a row above the tiles (no title bar of rosier's).
#[gpui::test]
fn a_page_of_rows_is_the_lists_height(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // On Linux the test window has no title bar of rosier's, so the search
    // box is above the tiles. macOS and Windows always have one.
    let (grid_h, list_h) = h.read(|r| (r.browser.grid_h(), f32::from(r.browser.grid().viewport_bounds().size.height)));
    // Within the panel's two border lines.
    assert!((grid_h - list_h).abs() <= 4.0, "grid_h {grid_h} against the list's {list_h}");
}

#[gpui::test]
fn a_comic_archive_reads_as_a_book_two_pages_at_a_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Five tall pages: the cover alone, then 2-3, then 4-5.
    let page = |v: u8| png(60, 90, v);
    let path = dir.join("vol1.cbz");
    comic(&path, (1..=5).map(|k| page(k * 40)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.layout)),
        (0, Some(rosier_media::book::Layout::default()))
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (60, 90), "the cover alone");
    let frame = |h: &mut Harness| {
        h.read(|r| {
            r.viewer.panes[0].screen.frame.as_ref().map(|f| (i32::from(f.size(0).width), i32::from(f.size(0).height)))
        })
    };
    let cover = frame(&mut h);
    // Read right to left (the default): Left turns to the next page.
    h.keys("left");
    assert_eq!(h.wait_for(|r| (frame_changed(r, cover)).then_some(r.viewer.panes[0].reading.page)), Some(1));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (120, 90), "pages 2 and 3 side by side");
    // The next spread (4-5) is decoded ahead and shows at once.
    assert!(h.wait_for(|r| (!r.viewer.panes[0].ahead.book_ready.is_empty()).then_some(())).is_some());
    h.keys("left");
    assert_eq!(h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].ahead.book_ready.is_empty())), (3, true));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (120, 90));
    // Right goes back, and Page Down on whatever the direction.
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 1);
    // Going back, the cover is decoded ahead, and 4-5 for turning round.
    assert!(h.wait_for(|r| (r.viewer.panes[0].ahead.book_ready.len() == 2).then_some(())).is_some());
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 3);
    h.keys("right");
    // B: one page at a time, remembered for this book.
    h.keys("b");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout.map(|l| l.spread)), Some(false));
    h.keys("left");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 2);
    assert_eq!(h.read(|r| r.base.lib.layouts().get(&path).map(|l| l.spread)), Some(false));
    // The tile knows how many pages the book has.
    assert_eq!(h.wait_for(|r| r.base.lib.find(&path).and_then(|i| r.base.lib.duration(i))), Some(5.0));
}

/// A book's pages are counted once and the count is kept. Each start opened
/// every book again otherwise, which kept their drives from being ejected.
#[gpui::test]
fn a_book_page_count_is_kept_in_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("kept.cbz");
    rosier_media::book::tests::zip_of(&path, &[("01.pgm", PAGE), ("02.pgm", PAGE), ("03.pgm", PAGE)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert_eq!(h.wait_for(|r| r.base.lib.find(&path).and_then(|i| r.base.lib.duration(i))), Some(3.0));
    let (db_path, id) = h.read(|r| {
        (r.base.home.db().to_path_buf(), r.base.lib.find(&path).map(|i| r.base.lib.entries()[i].id).unwrap())
    });
    let kept = crate::db::watch(&crate::db::open(&db_path).unwrap()).unwrap();
    assert_eq!(kept.get(&id).and_then(|w| w.duration), Some(3.0));
}

/// Page counts are read for the books on screen, not the whole library.
#[gpui::test]
fn only_books_on_screen_are_counted(cx: &mut TestAppContext) {
    let dir = TempDir::new("books");
    let src = dir.0.join("Books");
    std::fs::create_dir_all(&src).unwrap();
    for k in 0..150 {
        rosier_media::book::tests::zip_of(&src.join(format!("b{k:03}.cbz")), &[("01.pgm", PAGE)]);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let counted = |r: &Rosier| -> Vec<EntryIx> {
        r.base.lib.entries().numbers().filter(|&i| r.base.lib.duration(i).is_some()).collect()
    };
    let shown = h.wait_for(|r| {
        let shown: Vec<EntryIx> = r.base.pictures.grid().visible.iter().copied().collect();
        (!shown.is_empty() && shown.iter().all(|&i| r.base.lib.duration(i).is_some())).then_some(shown)
    });
    let shown = shown.expect("the books on screen get their page count");
    let counted = h.read(counted);
    assert!(counted.len() < 150, "{} of 150 counted", counted.len());
    assert!(counted.iter().all(|i| shown.contains(i)), "only books on screen are counted");
}

/// A wide page (a spread scanned as one) stands alone, the pages after it
/// pair from the next one on, and Shift+B moves the pairs by a page.
#[gpui::test]
fn a_wide_page_stands_alone_and_shift_b_moves_the_pairs(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |w: u32| png(w, 90, 90);
    // 0 | 1-2 | 3 (wide) | 4-5 | 6.
    let path = dir.join("vol.cbz");
    comic(&path, (1..=7).map(|k| page(if k == 4 { 120 } else { 60 })));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(
        h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().own_wide().to_vec()),
        vec![false, false, false, true, false, false, false]
    );
    let shown =
        |h: &mut Harness| h.read(|r| r.viewer.panes[0].pages(&r.base.lib).view().map(|v| v.0.len())).unwrap_or(0);
    h.keys("left");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (1, 2));
    h.keys("left");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (3, 1), "the wide page alone");
    h.keys("left");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (4, 2), "4-5 after it, not 4 alone");
    // Shift+B on 4-5: 4 alone, then 5-6.
    h.keys("shift-b");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (4, 1));
    assert_eq!(
        h.read(|r| r.base.lib.shifts().get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())),
        Some(vec![4])
    );
    h.keys("left");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (5, 2));
    // Again on page 4: paired again with 5.
    h.keys("right");
    h.keys("shift-b");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), shown(&mut h)), (4, 2));
    assert!(h.read(|r| !r.viewer.panes[0].pages(&r.base.lib).shifted()));
    // The wide page on screen: Shift+B sets the page after it alone.
    h.keys("right");
    h.keys("shift-b");
    assert_eq!(
        h.read(|r| r.base.lib.shifts().get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())),
        Some(vec![4])
    );
    // Kept in the library database for this file.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        crate::db::shifts(&conn).ok()?.get(&path).filter(|s| s.pages.contains(&4)).map(|_| ())
    });
    assert_eq!(saved, Some(()));
    // In a column of spreads: the cover alone, then pages side by side.
    let column = rosier_media::book::Layout { spread: true, rtl: true, vertical: true, cover: true };
    h.update(|r, _| r.viewer.panes[0].state_mut().reading.page = 0);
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
            .set_layout(Some(column), cx);
    });
    let rows = h.read(|r| {
        let alone = r.viewer.panes[0].pages(&r.base.lib).alone();
        let rows = column.rows_in(7, &alone).to_vec();
        rows.iter().map(|&s| column.row_pages_in(s, 7, &alone).to_vec()).collect::<Vec<_>>()
    });
    assert_eq!(rows, vec![vec![0], vec![2, 1], vec![3], vec![4], vec![6, 5]], "page 4 still set alone");
}

/// Shift+B on a wide page among wide pages moves the first pair after
/// them, and a second pane on the same book follows at once.
#[gpui::test]
fn shift_b_past_wide_pages_moves_the_next_pair_in_both_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |w: u32| png(w, 90, 90);
    // 0 | 1 (wide) | 2 (wide) | 3-4 | 5.
    let path = dir.join("vol.cbz");
    comic(&path, (1..=6).map(|k| page(if k == 2 || k == 3 { 120 } else { 60 })));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.set_split(2, cx));
    for ix in 0..2 {
        h.update(|r, cx| r.play_in_pane(ix, i, cx));
        assert!(h.wait_frame(ix));
    }
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    // Pane 0 on the first wide page, pane 1 on 3-4.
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
            .advance(Step::by_hand(1), cx);
    });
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
                1,
            )
            .advance(Step::by_hand(3), cx);
    });
    assert_eq!(h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[1].reading.page)), (1, 3));
    assert_eq!(h.read(|r| r.viewer.panes[1].pages(&r.base.lib).view().map(|v| v.0.len())), Some(2));
    h.keys("shift-b");
    assert_eq!(
        h.read(|r| r.base.lib.shifts().get(&path).map(|s| s.pages.iter().copied().collect::<Vec<_>>())),
        Some(vec![3])
    );
    assert_eq!(
        h.read(|r| (r.viewer.panes[1].reading.page, r.viewer.panes[1].pages(&r.base.lib).view().map(|v| v.0.len()))),
        (3, Some(1)),
        "pane 1: 3 alone"
    );
}

/// D right after a jump, while the spread before still shows, marks nothing, as
/// the pages jumped to have not been seen.
#[gpui::test]
fn d_marks_no_page_before_it_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    let names: Vec<String> = (1..=30).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    let path = dir.join("long.cbz");
    rosier_media::book::tests::zip_of(&path, &files);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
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
            .go_to_page(21, cx);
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
            .toggle_bookmark(cx);
    });
    assert!(h.read(|r| r.base.lib.bookmarks().get(&path).is_none_or(|m| m.is_empty())), "nothing marked");
    // Once it shows, D marks it.
    assert!(h.wait_frame(0));
    h.keys("d");
    assert!(h.read(|r| r.base.lib.bookmarks().get(&path).is_some_and(|m| !m.is_empty())));
}

/// D bookmarks the page on screen. The list goes back to it and takes it away,
/// and the bookmark is kept in the database.
#[gpui::test]
fn d_bookmarks_a_page_and_the_list_goes_back_to_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    let names: Vec<String> = (1..=6).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    let path = dir.join("vol.cbz");
    rosier_media::book::tests::zip_of(&path, &files);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // 0 | 1-2 | 3-4 | 5: bookmark the spread 3-4 (its first page).
    h.keys("left left");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 3);
    assert!(!h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.view_bookmarked())));
    h.keys("d");
    assert!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.view_bookmarked())));
    let marks =
        |h: &mut Harness| h.read(|r| r.base.lib.bookmarks().get(&path).map(|m| m.iter().copied().collect::<Vec<_>>()));
    assert_eq!(marks(&mut h), Some(vec![3]));
    // Back at the cover, the list goes to it.
    h.keys("home");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0);
    h.update(|r, cx| {
        crate::viewer::books::Books::make_bookmark_thumbs(
            &r.viewer.panes,
            &r.base.lib,
            &mut r.base.pictures,
            &r.base.record,
            0,
            cx,
        );
    });
    assert!(
        h.wait_for(
            |r| crate::viewer::books::Books::thumb(&r.base.pictures, &r.base.lib, &r.viewer.panes[0], 3).map(|_| ())
        )
        .is_some(),
        "the page's picture in the list"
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
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 3);
    // Kept in the database.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let saved = h.wait_for(|_| {
        let conn = crate::db::open(&db).ok()?;
        crate::db::bookmarks(&conn).ok()?.get(&path).filter(|m| m.contains(&3)).map(|_| ())
    });
    assert_eq!(saved, Some(()));
    // D again on the bookmarked spread takes it away.
    h.keys("d");
    assert_eq!(marks(&mut h), None);
    // The list's × takes a bookmark away too.
    h.keys("d");
    assert_eq!(marks(&mut h), Some(vec![3]));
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
            .remove_bookmark(3, cx);
    });
    assert_eq!(marks(&mut h), None);
}

/// A page that cannot be read leaves the other page of its spread shown.
#[gpui::test]
fn a_broken_page_leaves_the_other_page_of_its_spread(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let files: [(&str, &[u8]); 4] =
        [("01.png", &page), ("02.png", b"not a picture"), ("03.png", &page), ("04.png", &page)];
    rosier_media::book::tests::zip_of(&dir.join("vol.cbz"), &files);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let b = h.wait_for(|r| r.base.lib.find(&dir.join("vol.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_frame(0));
    // The cover alone, then pages 2-3: page 2 cannot be read.
    h.keys("left");
    assert_eq!(
        h.wait_for(|r| (r.viewer.panes[0].reading.page == 1 && r.viewer.panes[0].view.full == (60, 90)).then_some(())),
        Some(())
    );
    assert!(h.read(|r| r.viewer.panes[0].notes.error.is_none()), "page 3 shows");
}

/// A book open while the library changes around it keeps reading the same book,
/// because its entry is looked up again.
#[gpui::test]
fn an_open_book_follows_its_file_when_the_library_changes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = png(120, 60, 80);
    let files: [(&str, &[u8]); 3] = [("01.png", &page), ("02.png", &page), ("03.png", &page)];
    std::fs::create_dir_all(&dir).unwrap();
    rosier_media::book::tests::zip_of(&dir.join("zz.cbz"), &files);
    picture(&dir.join("a.jpg"), 40, 40, 1);
    let book = dir.join("zz.cbz").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let b = h.wait_for(|r| r.base.lib.find(&book)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let vertical = rosier_media::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(vertical), cx);
    });
    // Files before it in the library go: every entry after them moves.
    std::fs::remove_file(dir.join("a.jpg")).unwrap();
    std::fs::remove_file(h._dir.0.join("Pictures/broken.jpg")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a.jpg")).is_none().then_some(())).is_some());
    h.settle();
    let (open, current) =
        h.read(|r| (r.viewer.panes[0].reading.book.as_ref().map(|b| b.entry), r.viewer.panes[0].current()));
    assert_eq!(open, current, "the book open is the pane's item");
    assert_eq!(h.read(|r| open.and_then(|k| r.base.lib.path(k)).map(Path::to_path_buf)), Some(book));
    assert!(
        h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible())).is_some(),
        "the column still draws"
    );
}

/// In vertical scroll a last page several screens tall is not read through
/// when its top reaches the top of the pane, only once the column is
/// scrolled to its end.
#[gpui::test]
fn a_tall_last_page_is_read_through_only_at_its_end(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let png = |w: u32, ht: u32| png(w, ht, 90);
    let (short, tall) = (png(60, 90), png(60, 1200));
    std::fs::create_dir_all(&dir).unwrap();
    rosier_media::book::tests::zip_of(&dir.join("t.cbz"), &[("01.png", &short), ("02.png", &short), ("03.png", &tall)]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("t.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    // Down a little at a time until the tall page's top is at the top.
    for _ in 0..400 {
        if h.read(|r| r.viewer.panes[0].reading.page) == 2 {
            break;
        }
        h.update(|r, cx| {
            r.viewer
                .strip_of(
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
                .scroll(20.0, cx)
        });
    }
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 2);
    assert!(
        !h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.column().at_end())),
        "most of the page is below"
    );
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(2), "not read through yet");
    // At the end of the column: read through.
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(1.0e6, cx)
    });
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None, "read through");
}

/// Another book opens at its cover, not at the page the last one was on.
#[gpui::test]
fn another_book_opens_at_its_cover(cx: &mut TestAppContext) {
    let (mut h, a, b) = two_comics(cx);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    h.keys("left left");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 3);
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|o| o.entry == b).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0);
}

/// A book taken off Continue watching stays off while it is open at the
/// same page, and comes back once a page is turned.
#[gpui::test]
fn a_book_taken_off_continue_watching_stays_off_until_a_page_turns(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), (1..=6).map(|k| page(k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![a]);

    h.update(|r, cx| r.marker().drop_from_continue(a, cx));
    h.update(|r, cx| r.tick(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.toggle_private(cx));
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()), "the open page is not noted again");
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![a], "a turned page brings it back");
}

/// A book taken off Continue watching is off it in the database, though another rosier saved a
/// page of it after this one last did.
#[gpui::test]
fn a_book_taken_off_continue_watching_is_off_for_another_rosier_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), (1..=6).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let id = h.read(|r| r.base.lib.entries()[a].id);
    let saved = |conn: &rusqlite::Connection| crate::db::watch(conn).unwrap().get(&id).map(|w| w.position);
    h.cx.executor().advance_clock(Duration::from_secs(6));
    assert!(h.wait_for(|_| saved(&conn).filter(|p| *p > 0.0)).is_some());
    // Another rosier is on page 3 a second later, and the book is taken off after that.
    conn.execute("UPDATE watch SET position = 3, at = at + 1 WHERE item_id = ?1", [id]).unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    h.update(|r, cx| r.marker().drop_from_continue(a, cx));
    h.update(|r, cx| r.tick(cx));
    h.cx.executor().advance_clock(Duration::from_secs(6));
    assert!(h.wait_for(|_| saved(&conn).filter(|p| *p == 0.0)).is_some(), "{:?}", saved(&conn));
}

/// A book opens where reading stopped, saved for the next start. From the cover
/// or read to its end, it opens at the cover.
///
/// Turning pages in it, Home too, is never taken back to that page.
#[gpui::test]
fn a_book_opens_again_where_reading_stopped(cx: &mut TestAppContext) {
    let (mut h, a, b) = two_comics(cx);
    let open = |h: &mut Harness, k: usize| {
        h.update(|r, cx| r.play_in_pane(0, nr(k), cx));
        assert!(
            h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == k).then_some(()))
                .is_some()
        );
        h.read(|r| r.viewer.panes[0].reading.page)
    };
    assert_eq!(open(&mut h, a.row()), 0, "never read: the cover");
    // The cover, then 2-3, then 4-5 (pages 1 and 3 from 0).
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(3));
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![a], "listed to go on with");
    assert_eq!(open(&mut h, b.row()), 0, "another book: its own cover");
    assert_eq!(open(&mut h, a.row()), 3, "back in the first: where reading stopped");
    // Saved for the next start.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let id = h.read(|r| r.base.lib.entries()[a].id);
    h.update(|r, _| r.browser.save_watch(&mut r.base));
    let saved = h.wait_for(|_| {
        let w = crate::db::watch(&crate::db::open(&db).ok()?).ok()?.get(&id).copied()?;
        (w.position == 3.0 && w.duration == Some(6.0)).then_some(())
    });
    assert!(saved.is_some(), "the page and the page count are in the database");
    // Home in the book stays at the cover, and the book opens there again.
    h.keys("home");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| (r.viewer.panes[0].reading.page, r.base.lib.resume_page(a))), (0, None));
    assert_eq!(open(&mut h, b.row()), 0);
    assert_eq!(open(&mut h, a.row()), 0);
    // Read to the last spread: done, it starts over and leaves the list.
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    h.keys("end");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None);
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()));
}

/// A file added in front of an open book moves the book along the library. Home
/// in it still goes to the cover, and the page kept is not put back.
#[gpui::test]
fn home_in_a_book_moved_by_a_rescan_stays_at_the_cover(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let page = |v: u8| png(60, 90, v);
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("m.cbz"), (1..=6).map(|k| page(k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let path = dir.join("m.cbz").canonicalize().unwrap();
    let b = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|o| o.entry == b).then_some(())).is_some()
    );
    h.keys("left left");
    h.update(|r, cx| r.tick(cx));
    picture(&dir.join("a.jpg"), 40, 40, 1);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let moved = h.wait_for(|r| r.base.lib.find(&path).filter(|k| k.row() != b.row())).unwrap();
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.entry)), Some(moved));
    h.keys("home");
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0, "Home goes to the cover");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(moved)), None, "and the cover is what is kept");
}

/// End and at once on past the book, before a tick, counts as reading it
/// through.
#[gpui::test]
fn a_book_left_at_once_from_its_end_counts_as_read(cx: &mut TestAppContext) {
    let (mut h, a, _) = two_comics(cx);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(1));
    h.keys("end left");
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), Some(a), "on to the next book");
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None, "read through");
}

/// Stepping back into a book from the next item lands on its last page,
/// not on the page reading stopped at.
#[gpui::test]
fn stepping_back_into_a_book_lands_on_its_end_even_with_a_page_kept(cx: &mut TestAppContext) {
    let (mut h, a, b) = two_comics(cx);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(1));
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|o| o.entry == b).then_some(())).is_some()
    );
    // Right (back, reading right to left) from b's cover: a's last spread.
    h.keys("right");
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 5);
    // It was not read to there, so it is still to be read on from where it was.
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| (r.base.lib.resume_page(a), r.base.lib.is_finished(a))), (Some(1), false));
    // Read on from the page before, it is.
    h.keys("right");
    h.update(|r, cx| r.tick(cx));
    h.keys("left");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| (r.base.lib.resume_page(a), r.base.lib.is_finished(a))), (None, true));
}

/// The same from a picture: past a comic to the picture after it and back is
/// the comic's last page, in the folder's order, in a random one and in book
/// view.
#[gpui::test]
fn stepping_back_into_a_book_from_a_picture_lands_on_its_end(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/mixed");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("1.cbz"), (1..=5).map(|k| png(60, 90, k * 20)));
    picture(&dir.join("2.png"), 40, 30, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let find = |h: &mut Harness, n: &str| {
        let p = dir.join(n);
        h.wait_for(move |r| r.base.lib.find(&p.canonicalize().ok()?)).unwrap()
    };
    let (book, photo) = (find(&mut h, "1.cbz"), find(&mut h, "2.png"));
    let spread = rosier_media::book::Layout { spread: true, ..Default::default() };
    for (shuffled, layout) in [(false, None), (true, None), (false, Some(spread))] {
        h.update(|r, cx| {
            r.play_in_pane(0, book, cx);
            r.viewer.panes[0].state_mut().list.order = if shuffled { PlayOrder::Shuffle } else { PlayOrder::Loop };
        });
        let open = |r: &Rosier| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == book).then_some(());
        assert!(h.wait_for(open).is_some());
        h.keys("end");
        let last = h.read(|r| r.viewer.panes[0].reading.page);
        assert!(last > 0);
        for _ in 0..2 {
            if h.read(|r| r.viewer.panes[0].current()) != Some(photo) {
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
        }
        assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(photo), "shuffled {shuffled}, {layout:?}");
        assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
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
                .set_layout(layout, cx);
        });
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
                .by_hand(-1, cx);
        });
        assert!(h.wait_for(open).is_some());
        assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), last, "shuffled {shuffled}, {layout:?}");
    }
}

/// The same up a column of the folder's pictures, past the top of the first
/// picture after the comic.
#[gpui::test]
fn going_up_a_column_into_a_book_lands_on_its_end(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("mixed"));
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("1.cbz"), (1..=5).map(|k| png(60, 90, k * 20)));
    picture(&dir.join("2.png"), 40, 300, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let (book, photo) = (dir.join("1.cbz"), dir.join("2.png"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let book = h.read(|r| r.base.lib.find(&book)).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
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
            .set_layout(Some(rosier_media::book::Layout { vertical: true, ..Default::default() }), cx);
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes.in_column(&r.base.lib, 0)
            && !r.viewer.panes[0].reading.column.pages.is_empty())
        .then_some(()))
            .is_some()
    );
    for _ in 0..12 {
        if h.read(|r| r.viewer.panes[0].current()) == Some(book) {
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
                .by_hand(-1, cx);
        });
    }
    let open = |r: &Rosier| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == book).then_some(());
    assert!(h.wait_for(open).is_some());
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let (page, pages) =
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.book.as_ref().unwrap().len()));
    assert!(page + 2 >= pages, "page {page} of {pages}");
}

/// Going on from volume 1 to 2 is not a step round the list when volume 2 is
/// listed first (larger, sorted by size).
///
/// There is no "back to the first" note, and a slideshow playing in order does
/// not stop there.
#[gpui::test]
fn the_next_volume_earlier_in_the_list_is_not_a_wrap(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    let book = |name: &str, n: u8| {
        comic(&dir.join(name), (1..=n).map(|k| page(k * 20)));
    };
    book("vol1.cbz", 2);
    book("vol2.cbz", 5);
    h.update(|r, cx| {
        r.browser.set_sort(SortBy::Size);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let find = |h: &mut Harness, n: &str| {
        let p = dir.join(n);
        h.wait_for(move |r| r.base.lib.find(&p.canonicalize().ok()?)).unwrap()
    };
    let (v1, v2) = (find(&mut h, "vol1.cbz"), find(&mut h, "vol2.cbz"));
    let folder = dir.canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(folder.clone()), cx));
    let shown = h.wait_for(|r| (r.browser.tiles.shown().len() == 2).then(|| r.browser.tiles.shown().to_vec())).unwrap();
    assert_eq!(shown, vec![v2, v1], "vol2 first");
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    let on = |h: &mut Harness, i: EntryIx| {
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == i).then_some(())).is_some()
    };
    assert!(on(&mut h, nr(v1.row())));
    h.keys("end");
    h.keys("left");
    assert!(on(&mut h, nr(v2.row())));
    let note = h.read(|r| r.viewer.note_over(0)).unwrap_or_default();
    assert!(!note.contains("first"), "{note}");
    // A slideshow in order goes on from vol1's end to vol2 too.
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    assert!(on(&mut h, nr(v1.row())));
    h.keys("end");
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::InOrder;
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
            .advance(Step::AUTO, cx);
    });
    assert!(on(&mut h, nr(v2.row())), "the slideshow stopped at vol1's end");
}

/// "Split wide pages" shows a wide page as its two halves, the right one first
/// in a book read right to left. A bookmark and the page reading stopped at
/// keep to the book's own pages either way.
#[gpui::test]
fn split_wide_pages_shows_halves_and_keeps_bookmarks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |w: u32, h: u32| png(w, h, 90);
    let (tall, wide) = (png(60, 90), png(120, 90));
    let path = dir.join("w.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &tall), ("2.png", &wide), ("3.png", &tall), ("4.png", &tall)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let pages = |h: &mut Harness| h.read(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.len()));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let single = rosier_media::book::Layout { spread: false, rtl: true, vertical: false, cover: true };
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
            .set_layout(Some(single), cx);
    });
    assert_eq!(pages(&mut h), Some(4));
    h.update(|r, cx| {
        r.viewer.toggle_split_wide(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert_eq!(pages(&mut h), Some(5), "the wide page in two");
    let names = h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().pages().to_vec());
    assert_eq!(&names[1..3], ["#right/2.png", "#left/2.png"]);
    // The left half (third shown page) bookmarked: the book's page 2.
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
            .go_to_page(2, cx);
    });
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
            .toggle_bookmark(cx);
    });
    assert_eq!(
        h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.bookmarks()).cloned()),
        Some([1].into_iter().collect())
    );
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), Some(1), "the book's own page");
    // The counter and the list of bookmarks number the pages alike.
    let number = |h: &mut Harness, page: usize| h.read(|r| r.viewer.panes[0].reading.number_of(page));
    assert_eq!([0, 1, 2, 3].map(|page| number(&mut h, page)), [1, 2, 4, 5]);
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
            .go_to_page(4, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "5 / 5");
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
            .go_to_page(2, cx);
    });
    // Whole again: still on page 2, still bookmarked.
    h.update(|r, cx| {
        r.viewer.toggle_split_wide(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert_eq!((pages(&mut h), h.read(|r| r.viewer.panes[0].reading.page)), (Some(4), 1));
    assert!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.view_bookmarked())));
    assert!(!h.read(|r| r.session().split_wide));
}

/// On the first half of a wide last page split in two the book is not read
/// through yet, so it opens there again. On its second half it is.
#[gpui::test]
fn the_first_half_of_a_wide_last_page_keeps_the_place(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let png = |w: u32, h: u32| png(w, h, 90);
    let (tall, wide) = (png(60, 90), png(120, 90));
    let path = dir.join("end.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &tall), ("2.png", &tall), ("3.png", &wide)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: true };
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
            .set_layout(Some(single), cx);
    });
    h.update(|r, cx| {
        r.viewer.toggle_split_wide(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.len())), Some(4));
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
            .go_to_page(2, cx);
    });
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), Some(2), "the last page, half read");
    // Taken off Continue there, its other half still ends it.
    h.update(|r, cx| r.marker().drop_from_continue(i, cx));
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
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), None, "read through");
    assert!(super::aside::ticked(&mut h, |r| r.base.lib.is_finished(i)));
}

/// "Crop margins" shows a book's pages without their plain border, and
/// with it again when switched off.
#[gpui::test]
fn crop_margins_shows_pages_without_their_border(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // 200 x 300, white around a dark block from (20, 30) to (180, 270).
    let mut img = image::RgbImage::from_pixel(200, 300, image::Rgb([250, 250, 250]));
    for y in 30..270 {
        for x in 20..180 {
            img.put_pixel(x, y, image::Rgb([30, 30, 60]));
        }
    }
    let mut page = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut page), image::ImageFormat::Png).unwrap();
    let path = dir.join("one.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let full = |h: &mut Harness, want: (u32, u32)| {
        h.wait_for(|r| (r.viewer.panes[0].view.full == want).then_some(())).is_some()
    };
    assert!(full(&mut h, (200, 300)), "the whole page");
    h.update(|r, cx| {
        r.viewer.toggle_crop(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert!(full(&mut h, (160, 240)), "the page without its border");
    assert!(h.read(|r| r.session().crop_margins), "kept with the session");
    h.update(|r, cx| {
        r.viewer.toggle_crop(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert!(full(&mut h, (200, 300)), "whole again");
    // Zoomed far in and locked there, switching again: the pages are put
    // up anew with the zoom kept, which once asked for the full-size
    // picture of no file and panicked.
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
            .zoom(8.0, (0.0, 0.0), cx);
    });
    h.keys("z");
    assert!(h.read(|r| r.viewer.panes[0].view.lock_view));
    h.update(|r, cx| {
        r.viewer.toggle_crop(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert!(full(&mut h, (160, 240)), "cropped, zoomed in");
    assert!(h.read(|r| r.viewer.panes[0].view.zoom) > 7.0);
}

/// Cropped from its menu, a book stays so when it is opened again, and the next
/// one is as the settings have it. The setting does not change what was said for
/// a book.
#[gpui::test]
fn crop_margins_is_remembered_for_each_book(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for name in ["scanned.cbz", "digital.cbz"] {
        comic(&h._dir.0.join("Pictures/comics").join(name), (0..2).map(|k| png(60, 90, k * 60)));
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let open = |h: &mut Harness, name: &str| {
        let i = h.wait_for(|r| r.base.lib.entries().named(name)).unwrap();
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().filter(|b| b.entry == i).map(drop)).is_some());
        h.read(|r| r.viewer.books.crops(&r.base.lib, &r.viewer.panes[0]))
    };
    assert!(!open(&mut h, "scanned.cbz"));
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
            .crop(cx);
    });
    assert!(
        h.read(|r| r.viewer.books.crops(&r.base.lib, &r.viewer.panes[0]) && !r.viewer.books.crop_margins()),
        "this book alone"
    );
    assert!(!open(&mut h, "digital.cbz"));
    let mut h = h.restart(cx);
    assert!(open(&mut h, "scanned.cbz") && !open(&mut h, "digital.cbz"), "after a restart too");
    // Kept whole while the setting crops the others.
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
            .crop(cx);
    });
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
            .crop(cx);
    });
    h.update(|r, cx| {
        r.viewer.toggle_crop(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    assert!(!h.read(|r| r.viewer.books.crops(&r.base.lib, &r.viewer.panes[0])));
    assert!(open(&mut h, "scanned.cbz"));
}

/// Past the last page of a book comes the next volume of its folder by name,
/// whatever order the list is in. Past the first page comes the one before.
#[gpui::test]
fn the_end_of_a_book_goes_on_to_the_next_volume(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    let book = |name: &str, n: u8| {
        comic(&dir.join(name), (1..=n).map(|k| page(k * 20)));
    };
    // Largest first, the list puts another book between vol1 and vol2.
    book("vol1.cbz", 6);
    book("other.cbz", 3);
    book("vol2.cbz", 1);
    h.update(|r, cx| {
        r.browser.set_sort(SortBy::Size);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let find = |h: &mut Harness, n: &str| {
        let p = dir.join(n);
        h.wait_for(move |r| r.base.lib.find(&p.canonicalize().ok()?)).unwrap()
    };
    let (v1, v2) = (find(&mut h, "vol1.cbz"), find(&mut h, "vol2.cbz"));
    let folder = dir.canonicalize().unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(folder.clone()), cx));
    let shown = h.wait_for(|r| (r.browser.tiles.shown().len() == 3).then(|| r.browser.tiles.shown().to_vec())).unwrap();
    let after_v1 = shown[(shown.iter().position(|&k| k == v1).unwrap() + 1) % 3];
    assert_ne!(after_v1, v2, "the list itself would not go to vol2");
    h.update(|r, cx| r.play_in_pane(0, v1, cx));
    let on = |h: &mut Harness, i: EntryIx| {
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == i).then_some(())).is_some()
    };
    assert!(on(&mut h, nr(v1.row())));
    // Read right to left: End is the last spread, Left goes past it.
    h.keys("end");
    h.keys("left");
    assert!(on(&mut h, nr(v2.row())), "vol2, not the next tile");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0);
    // Back (Right) from vol2's cover: vol1's last spread.
    h.keys("right");
    assert!(on(&mut h, nr(v1.row())));
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 5);
    // Its end was only stepped back onto: vol1 was read to it above, but
    // with that mark off it does not come back until a page before is seen.
    assert!(h.read(|r| r.base.lib.is_finished(v1)));
    h.update(|r, _| r.base.lib.unfinish(v1));
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(|r| r.base.lib.is_finished(v1)), "stepped back onto its end");
    h.keys("right");
    h.update(|r, cx| r.tick(cx));
    h.keys("left");
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.base.lib.is_finished(v1)), "read on to its end");
}

#[gpui::test]
fn a_tall_page_in_vertical_scroll_is_decoded_again_at_its_real_shape(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Five times as tall as wide: far past the guessed shape (1.42).
    let mut page = Vec::new();
    image::RgbImage::from_pixel(600, 3000, image::Rgb([90, 90, 90]))
        .write_to(&mut std::io::Cursor::new(&mut page), image::ImageFormat::Jpeg)
        .unwrap();
    let path = dir.join("tall.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.jpg", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(vertical), cx);
    });
    let need = |r: &Rosier| {
        let (_, shown) = r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible())?;
        let p = &r.viewer.panes[0];
        let px = shown[0].2 * p.view.px_size.0 as f32 / p.view.rect.2.max(1.0);
        Some(((px * 5.0).ceil() as u32).min(3000))
    };
    let long = |r: &Rosier| {
        r.viewer.panes[0].reading.column.pages.first().map(|s| {
            let size = s.image.size(0);
            i32::from(size.width).max(i32::from(size.height)) as u32
        })
    };
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].reading.column.aspects.contains_key(&path.join("1.jpg"))
            && long(r).zip(need(r)).is_some_and(|(l, n)| l + 2 >= n))
        .then_some(()))
            .is_some(),
        "decoded at {:?}, the column needs {:?}",
        h.read(long),
        h.read(need)
    );
}

/// Page Up/Down, Home and End in the viewer step through the pictures as
/// they do through the grid's tiles.
#[gpui::test]
fn page_keys_step_through_pictures_in_the_viewer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    assert!(h.wait_frame(0));
    let (pos, n) = h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].items.len()));
    assert!(n > 3, "{n} items");
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), pos + 1);
    h.keys("pageup");
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), pos);
    h.keys("end");
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), n - 1);
    h.keys("home");
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 0);
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Split, "still in the viewer");
    // A step says nothing over the picture, as the title bar has the name
    // and the place; past the last, that it went round to the first.
    let note = |r: &Rosier| r.viewer.note_over(0).unwrap_or_default();
    h.keys("right");
    let name =
        h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().file_name().unwrap().to_owned());
    assert_eq!(h.read(note), "");
    assert_eq!(
        h.read(|r| r.viewer.title(&r.base.lib, &r.base.settings, &r.base.nav)),
        Some((name.to_string_lossy().into_owned(), Some(format!("2 / {n}"))))
    );
    h.keys("end right");
    assert_eq!(h.read(note), "Back to the first");
    h.keys("left");
    assert_eq!(h.read(note), "To the last");
    // Gone on to another page of the same book, it is not there any more.
    h.update(|r, _| r.viewer.panes[0].state_mut().reading.page += 1);
    assert_eq!(h.read(note), "");
    h.update(|r, _| r.viewer.panes[0].state_mut().reading.page = 0);
    // Moved on another way meanwhile (the filmstrip): it did not go round.
    h.keys("home right");
    h.keys("end right");
    h.update(|r, cx| {
        r.viewer.panes[0].jump(2);
        r.viewer
            .opener_of(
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
            .load(cx);
    });
    assert!(!h.read(note).starts_with("Back"), "{}", h.read(note));
    // ...and coming back to the first does not bring it back.
    h.update(|r, cx| {
        r.viewer.panes[0].jump(0);
        r.viewer
            .opener_of(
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
            .load(cx);
    });
    assert!(!h.read(note).starts_with("Back"), "{}", h.read(note));
    // A slideshow's own steps say nothing.
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().notes.note = None;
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
            .advance(Step::AUTO, cx);
    });
    assert_eq!(h.read(note), "");
}

/// Ctrl + plus and minus (and Ctrl + wheel) make a column of pages wider or
/// narrower, no wider than the pane, for as long as the book is open. The page
/// in the middle stays there.
#[gpui::test]
fn ctrl_plus_makes_a_column_of_pages_wider(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(60, 90, v);
    for name in ["a.cbz", "b.cbz"] {
        comic(&dir.join(name), (1..=12).map(|k| page(k * 20)));
    }
    let path = dir.join("a.cbz").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(vertical), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 2).then_some(())).is_some());
    let width = |r: &Rosier| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible()).unwrap().0;
    let usual = h.read(width);
    let pane_w = h.read(|r| r.viewer.panes[0].view.rect.2);
    assert!(usual < pane_w * 0.9, "room to grow: {usual} in {pane_w}");
    // Down into the book, then wider: the page in the middle stays there.
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(usual * 4.0, cx)
    });
    let middle = |r: &Rosier| {
        let half = r.viewer.panes[0].view.rect.3 / 2.0;
        let (_, pages) = r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible()).unwrap();
        let k = pages.iter().position(|p| p.1 <= half && p.1 + p.3 >= half).unwrap();
        (r.viewer.panes[0].reading.page + k, (half - pages[k].1) / pages[k].3)
    };
    let (mid, frac) = h.read(middle);
    h.keys("ctrl-=");
    let wider = h.read(width);
    assert!((wider / usual - 1.15).abs() < 0.01, "{usual} -> {wider}");
    let (mid2, frac2) = h.read(middle);
    assert_eq!(mid2, mid);
    assert!((frac2 - frac).abs() < 0.02, "{frac} -> {frac2}");
    h.keys("ctrl-- ctrl--");
    assert!(h.read(width) < usual);
    // No wider than the pane.
    for _ in 0..30 {
        h.keys("ctrl-=");
    }
    assert!((h.read(width) - pane_w).abs() < 0.5, "{} in {pane_w}", h.read(width));
    // Plain minus still changes the slideshow's interval, not the column.
    let interval = h.read(|r| r.viewer.panes[0].play.interval);
    h.keys("-");
    assert!((h.read(width) - pane_w).abs() < 0.5);
    assert_ne!(h.read(|r| r.viewer.panes[0].play.interval), interval);
    // Another book starts at the usual width.
    let j = h.wait_for(|r| r.base.lib.find(&dir.join("b.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, j, cx));
    assert!(h.wait_frame(0));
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
            .set_layout(Some(vertical), cx);
    });
    assert!((h.read(width) - usual).abs() < 0.5);
}

/// Opens a comic of `pages` in vertical scroll.
fn in_a_column(h: &mut Harness, pages: Vec<Vec<u8>>) {
    let path = h._dir.0.join("Pictures/comics/column.cbz");
    comic(&path, pages.into_iter());
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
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
            .set_layout(Some(COLUMN), cx);
    });
    let read = |r: &Rosier| {
        (r.viewer.panes[0].reading.column.loading.is_empty() && !r.viewer.panes[0].reading.column.pages.is_empty())
            .then_some(())
    };
    assert!(h.wait_for(read).is_some());
}

/// Where the last page that shows ends in the pane, how many show, and the pane's height.
fn end_of_column(r: &Rosier) -> (f32, usize, f32) {
    let shown = r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible()).unwrap().1;
    let end = shown.last().map_or(f32::NAN, |p| p.1 + p.3);
    (end, shown.len(), r.viewer.panes[0].view.rect.3)
}

/// In a smaller window the pages are smaller, and the column is where it was in them.
#[gpui::test]
fn a_column_keeps_its_place_when_the_window_shrinks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(1200.0), px(800.0)));
    in_a_column(&mut h, vec![png(100, 150, 9), png(100, 150, 90), png(100, 600, 200)]);
    h.keys("end");
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.column.loading.is_empty().then_some(())).is_some());
    h.settle();
    let (end, _, view) = h.read(end_of_column);
    assert!((end - view).abs() < 1.0, "{end} of {view}");
    let height = |r: &Rosier| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible()).unwrap().1[0].3;
    for (at_end, to) in [(true, 400.0), (false, 700.0)] {
        if !at_end {
            h.update(|r, cx| {
                r.viewer
                    .strip_of(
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
                    .scroll(-200.0, cx)
            });
        }
        let part = h.read(|r| r.viewer.panes[0].reading.column.scroll / height(r));
        h.cx.simulate_resize(gpui::size(px(1200.0), px(to)));
        h.settle();
        let (end, _, view) = h.read(end_of_column);
        if at_end {
            assert!((end - view).abs() < 1.0, "{end} of {view}");
        } else {
            let now = h.read(|r| r.viewer.panes[0].reading.column.scroll / height(r));
            assert!((now - part).abs() < 0.01, "{part} of the page, then {now}");
        }
    }
}

/// The height of a page not read yet is a guess. One that turns out shorter leaves no gap
/// under the last page.
#[gpui::test]
fn the_last_page_jumped_to_sits_at_the_bottom(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    in_a_column(&mut h, (1..=12).map(|k| png(120, 60, k * 20)).collect());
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
            .go_to_page(11, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.column.loading.is_empty().then_some(())).is_some());
    h.settle();
    let (end, shown, view) = h.read(end_of_column);
    assert!((end - view).abs() < 1.0 && shown > 1, "{end} of {view}, {shown} pages");
}

/// Picture in picture opened from the library after a restart shows a book in the column it
/// was read in, and turns its pages.
#[gpui::test]
fn pip_after_a_restart_reads_the_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    in_a_column(&mut h, (1..=12).map(|k| png(120, 60, k * 20)).collect());
    h.update(|r, cx| r.screens().browse(None, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].source.as_ref().map(|_| ())).is_some());
    h.keys("p");
    assert!(h.wait_for(|r| r.viewer.pip.window().map(|_| ())).is_some());
    let column = |r: &Rosier| {
        r.viewer
            .panes
            .pages(&r.base.lib, 0)
            .and_then(|p| p.column().visible())
            .filter(|(_, shown)| shown.len() > 1 && shown[0].4.is_some())
    };
    assert!(h.wait_for(|r| column(r).map(|_| ())).is_some(), "{:?}", h.read(|r| r.viewer.panes[0].view.rect));
    let page = h.read(|r| r.viewer.panes[0].reading.page);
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
    assert!(h.read(|r| r.viewer.panes[0].reading.page) > page);
}

/// The tiles are made larger with the pointer on a book that flips. Its pages follow.
#[gpui::test]
fn a_flipping_book_follows_the_size_of_its_tile(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/a.cbz");
    comic(&path, (1..=4).map(|k| png(900, 900, k * 50)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| {
        r.base.settings.book_tiles = crate::prefs::TileMotion::Pointed;
        r.browser.set_tile_size(crate::theme::TILE_MIN);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|i| r.base.pictures.grid().visible.contains(i))).unwrap();
    h.update(|r, cx| {
        r.browser.pointed_mut().moved = true;
        let px = r.browser.grid.tile_size_of(i).1;
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            px,
            cx,
        );
    });
    let wide =
        |r: &Rosier| r.browser.plays.frame(&r.base.settings, &r.base.nav, i).map(|f| i32::from(f.size(0).width) as u32);
    let flips = |h: &mut Harness| {
        h.cx.executor().advance_clock(Duration::from_secs(1));
        h.wait_for(wide)
    };
    let small = flips(&mut h).expect("it flips");
    h.update(|r, cx| {
        r.browser.set_tile_size(crate::theme::TILE_MIN * 2.0);
        cx.notify();
    });
    h.settle();
    let now = flips(&mut h).expect("it still flips");
    assert!(now * 2 >= small * 3 && now == h.read(|r| r.browser.grid.tile_size_of(i).1.0), "{small} wide, then {now}");
}

/// At actual size a page shows its own pixels, as a picture does.
#[gpui::test]
fn a_page_at_actual_size_is_sharp(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(400.0), px(300.0)));
    let path = h._dir.0.join("Pictures/comics/tall.cbz");
    comic(&path, (1..=2).map(|k| png(2000, 3000, k * 60)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    for spread in [false, true] {
        let layout = rosier_media::book::Layout { spread, rtl: false, vertical: false, cover: false };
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
                .set_fit(crate::pane::Fit::Contain, cx);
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
                .set_layout(Some(layout), cx);
        });
        assert!(h.wait_frame(0));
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
                .set_fit(crate::pane::Fit::Actual, cx);
        });
        let high = |r: &Rosier| r.viewer.panes[0].screen.frame.as_ref().map_or(0, |f| i32::from(f.size(0).height));
        let sharp = h.wait_for(|r| (high(r) * 5 / 4 >= 3000).then_some(()));
        assert!(sharp.is_some(), "spread {spread}: {} high", h.read(high));
    }
}

/// A spread zoomed in stays as sharp in a larger window.
#[gpui::test]
fn a_zoomed_spread_is_sharp_in_a_larger_window(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(640.0), px(440.0)));
    let path = h._dir.0.join("Pictures/comics/large.cbz");
    comic(&path, (1..=2).map(|k| png(2400, 3600, k * 60)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let two = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(two), cx);
    });
    assert!(h.wait_frame(0));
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
            .zoom(2.0, (0.0, 0.0), cx);
    });
    h.settle();
    h.cx.simulate_resize(gpui::size(px(1280.0), px(880.0)));
    let sharp = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        let high = i32::from(p.screen.frame.as_ref()?.size(0).height) as f32;
        (high * 1.3 >= (p.view.rect.3 * 2.0 * p.view.zoom).min(3600.0)).then_some(())
    };
    let state = |r: &Rosier| {
        (
            r.viewer.panes[0].screen.frame.as_ref().map(|f| f.size(0)),
            r.viewer.panes[0].view.zoom,
            r.viewer.panes[0].view.rect,
        )
    };
    assert!(h.wait_for(sharp).is_some(), "{:?}", h.read(state));
}

#[gpui::test]
fn vertical_scroll_reads_a_book_as_one_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    // Eight short wide pages: a few on screen at once, not all.
    let page = |v: u8| png(120, 60, v);
    let path = dir.join("long.cbz");
    comic(&path, (1..=8).map(|k| page(k * 30)));
    picture(&dir.join("zz_after.jpg"), 40, 40, 3);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(vertical), cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().at())), Some((0, 8)));
    // The pages on screen and the ones after them are decoded, and the
    // column learns each page's real height.
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 2).then_some(())).is_some());
    let (cw, shown) = h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible())).unwrap();
    assert!(cw > 0.0);
    assert!(shown.len() >= 2, "{} pages on screen", shown.len());
    assert!(shown[0].4.is_some(), "the top page is drawn");
    // What the pane draws, which picture in picture draws too, is the column.
    let (layers, column) = h.read(|r| {
        let (_, _, w, h) = r.viewer.panes[0].view.rect;
        let (layers, column) = r.viewer.pane_layers(&r.base.lib, &r.base.settings, 0, w, h);
        (layers.len(), column)
    });
    assert!(column && layers == shown.len(), "{layers} layers for {} pages", shown.len());
    assert!(h.read(|r| r.viewer.panes[0].reading.column.aspects.values().all(|a| (*a - 0.5).abs() < 0.01)));
    // Scrolling moves the top page down the book; above the first page it
    // stops.
    assert!(h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(-10.0, cx)
    }));
    assert!(!h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll((cw * 0.5 + crate::strip::GAP) * 2.5, cx)
    }));
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 2);
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].reading.column.pages.iter().any(|s| s.path.ends_with("03.png"))).then_some(())
        )
        .is_some()
    );
    // Pages far behind the top one are let go.
    assert!(!h.read(|r| r.viewer.panes[0].reading.column.pages.iter().any(|s| s.path.ends_with("01.png"))));
    // Down moves the column a little, End to its end and Home back to the
    // top, all in the same book.
    let at = |r: &Rosier| {
        (r.viewer.panes[0].current(), r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.column.scroll)
    };
    let before = h.read(at);
    h.keys("down");
    let after = h.read(at);
    assert_eq!(after.0, Some(i));
    assert!((after.1, after.2) > (before.1, before.2), "{before:?} -> {after:?}");
    h.keys("up");
    assert_eq!(h.read(at), before);
    h.keys("end");
    let end = h.read(at);
    assert_eq!(end.0, Some(i));
    assert!(end.1 >= 5, "{end:?}");
    h.keys("home");
    assert_eq!(h.read(at), (Some(i), 0, 0.0));
    // Page Down is Right: a screen down.
    h.keys("pagedown");
    let paged = h.read(at);
    h.keys("home right");
    assert_eq!(h.read(at), paged);
    // At the end it stops; one more step goes to the next item.
    assert!(h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(1.0e6, cx)
    }));
    let last = h.read(|r| r.viewer.panes[0].reading.page);
    assert!(last >= 5, "{last}");
    // A step that reaches the end stops there; only the next moves on.
    let ph = h.read(|r| r.viewer.panes[0].view.rect.3);
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(-0.3 * ph, cx)
    });
    h.keys("right");
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.page)),
        (Some(i), last),
        "the last screen shows"
    );
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), Some(i), "past the end: the next item");
    h.keys("left");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(i));
    // Back to one page at a time lets go of the column.
    h.keys("b");
    assert!(h.wait_frame(0));
    assert_eq!(
        h.read(|r| (
            r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().at()),
            r.viewer.panes[0].reading.column.pages.len()
        )),
        (None, 0)
    );
    assert_eq!(
        h.read(|r| r.base.lib.layouts().get(&path).copied()),
        Some(rosier_media::book::Layout { spread: true, rtl: true, vertical: false, cover: true })
    );
    // Two pages a row in the column too, but these pages are wide (spreads
    // scanned as one): each stands alone in its row, as wide as two pages,
    // in the middle.
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let spreads = rosier_media::book::Layout { spread: true, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(spreads), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 3).then_some(())).is_some());
    let (cw, shown) = h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible())).unwrap();
    let w = h.read(|r| r.viewer.panes[0].view.rect.2);
    assert!(shown.len() >= 2);
    let (cover_x, cover_y, cover_w, cover_h, _) = shown[0];
    let (x, y, pw, _, _) = shown[1];
    assert!((cover_x + cover_w / 2.0 - w / 2.0).abs() < 1.0, "the cover alone, in the middle");
    assert!((pw - cw).abs() < 0.01 && (x + pw / 2.0 - w / 2.0).abs() < 1.0, "a wide page as wide as the column");
    assert!(y >= cover_y + cover_h, "under the cover, not beside it");
}

#[gpui::test]
fn book_view_shows_a_folder_two_pictures_at_a_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout), None, "folders start one item at a time");
    h.keys("b");
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.reads_rtl())), "laid out right to left");
    let turn = h.read(|r| {
        r.help_groups().into_iter().flat_map(|(_, rows)| rows).find(|(k, _)| *k == ["←", "→"]).map(|(_, l)| l)
    });
    assert_eq!(turn, Some("help.rtlturn"), "the shortcut sheet says so");
    let start = h.read(|r| r.viewer.panes[0].pos);
    h.keys("left");
    let next = h.read(|r| r.viewer.panes[0].pos);
    assert!(next == start + 2 || start == 0 && next == 1, "{start} -> {next}");
    h.keys("b");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout), None);
}

/// The shortcut sheet has the keys that do something in the view on screen, and says
/// what they do there.
#[gpui::test]
fn the_shortcuts_are_those_of_the_view(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vol.cbz");
    comic(&path, (1..=7).map(|_| png(60, 90, 90)));
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    let labels =
        |h: &mut Harness| h.read(|r| r.help_groups().into_iter().flat_map(|(_, rows)| rows).map(|r| r.1).collect());
    let has = |labels: &Vec<&str>, of: &[&str]| of.iter().map(|l| labels.contains(l)).collect::<Vec<_>>();
    let changing = ["help.scroll", "help.page", "help.zoomreset", "help.hide", "help.shift", "help.bookmark"];
    open_named(&mut h, "img_2.jpg");
    assert!(h.wait_frame(0));
    assert_eq!(has(&labels(&mut h), &changing), [false, false, true, true, false, false], "a picture");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let layout = |spread, vertical| rosier_media::book::Layout { spread, vertical, ..Default::default() };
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
            .set_layout(Some(layout(true, false)), cx);
    });
    assert!(h.wait_frame(0));
    assert_eq!(has(&labels(&mut h), &changing), [false, false, true, false, true, true], "two pages");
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
            .set_layout(Some(layout(false, true)), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())).is_some());
    assert_eq!(has(&labels(&mut h), &changing), [true, true, false, false, false, true], "a column");
}

/// A pinch on a touchpad comes as many small steps. Over a picture they add
/// up to a zoom around the pointer, from fit too, and over the library to
/// larger tiles. In vertical scroll the column grows.
#[gpui::test]
fn a_pinch_zooms_the_picture_the_column_and_the_tiles(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pinch = |h: &mut Harness, at: gpui::Point<gpui::Pixels>, delta: f32| {
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        for _ in 0..30 {
            h.cx.simulate_event(gpui::PinchEvent { position: at, delta, ..Default::default() });
        }
        h.settle();
    };
    let tile = h.read(|r| r.browser.grid.tile_size());
    pinch(&mut h, point(px(600.0), px(300.0)), 0.01);
    let larger = h.read(|r| r.browser.grid.tile_size());
    assert!(larger > tile * 1.2, "{tile} to {larger}");
    // Over the sidebar nothing changes, as with the wheel.
    pinch(&mut h, point(px(80.0), px(300.0)), 0.01);
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), larger);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x, y, w, ht) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    let at = point(px(x + w * 0.75), px(top + y + ht / 2.0));
    let (item, page) = h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.page));
    pinch(&mut h, at, 0.01);
    let zoom = h.read(|r| r.viewer.panes[0].view.zoom);
    assert!((zoom - 1.01f32.powi(30)).abs() < 0.01, "{zoom}");
    assert!(h.read(|r| r.viewer.panes[0].view.pan.0) < 0.0, "the point under the pointer stays");
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.page)),
        (item, page),
        "no step to another picture"
    );
    // Back through fit, which holds it, and on to smaller.
    pinch(&mut h, at, -0.01);
    let zoom = h.read(|r| r.viewer.panes[0].view.zoom);
    assert!((0.95..=1.0).contains(&zoom), "{zoom}");
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    h.settle();
    let narrow = h.read(|r| r.viewer.panes[0].pages(&r.base.lib).column().scale());
    pinch(&mut h, at, -0.01);
    assert!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).column().scale()) < narrow);
}

/// A rescan keeps the width of a book's column. A file new to the library
/// before the book moved the book's number, and the column went back to its
/// usual width.
#[gpui::test]
fn a_rescan_keeps_the_width_of_a_books_column(cx: &mut TestAppContext) {
    let dir = TempDir::new("column-width");
    let src = dir.0.join("Pictures");
    picture(&src.join("a/1.png"), 32, 32, 1);
    comic(&src.join("b/vol.cbz"), (0..4).map(|k| png(60, 90, k * 40)));
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    open_named(&mut h, "vol.cbz");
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
            .set_layout(Some(COLUMN), cx);
    });
    h.settle();
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .zoom(0.7, cx);
    });
    let width = h.read(|r| r.viewer.panes[0].pages(&r.base.lib).column().scale());
    assert!(width < 1.0);
    picture(&src.join("a/0.png"), 32, 32, 2);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("a/0.png"))).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).column().scale()), width);
}

/// One book in two panes on different pages is left at the page of the pane
/// turned last. Each tick both noted theirs, so the place changed back and
/// forth for good.
#[gpui::test]
fn one_book_in_two_panes_is_left_at_the_page_turned_last(cx: &mut TestAppContext) {
    let dir = TempDir::new("one-book-twice");
    let src = dir.0.join("Pictures");
    comic(&src.join("vol.cbz"), (0..6).map(|k| png(60, 90, k * 40)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let single = rosier_media::book::Layout { vertical: false, ..COLUMN };
    open_named(&mut h, "vol.cbz");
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
            .set_layout(Some(single), cx);
    });
    h.keys("2");
    open_named(&mut h, "vol.cbz");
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
                1,
            )
            .set_layout(Some(single), cx);
    });
    let page = |h: &mut Harness| {
        h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, crate::app::now_secs()));
        assert!(
            !h.update(|r, _| r.viewer.panes.note_book_pages(
                &mut r.base.lib,
                &mut r.base.record,
                crate::app::now_secs()
            )),
            "nothing was turned since"
        );
        h.read(|r| r.base.lib.watch().values().next().map(|w| w.position))
    };
    h.keys("right right");
    assert_eq!(page(&mut h), Some(2.0));
    h.keys("tab right");
    assert_eq!(h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[1].reading.page)), (1, 2));
    assert_eq!(page(&mut h), Some(1.0));
}

/// A column tries a page that cannot be read once, and says so when all are
/// broken. They were decoded again at every scroll, and a column of nothing
/// else stayed black without a word.
#[gpui::test]
fn a_column_tries_a_broken_page_once_and_says_when_all_are(cx: &mut TestAppContext) {
    let dir = TempDir::new("broken-column");
    let src = dir.0.join("Pictures");
    let bad = || b"not a picture".to_vec();
    comic(&src.join("part.cbz"), [png(60, 90, 40), bad()].into_iter());
    comic(&src.join("whole.cbz"), [bad(), bad()].into_iter());
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "part.cbz");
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
            .set_layout(Some(COLUMN), cx);
    });
    let idle = |r: &Rosier| {
        (probe::counted(Count::StripRequests) > 0 && r.viewer.panes[0].reading.column.loading.is_empty()).then_some(())
    };
    assert!(h.wait_for(idle).is_some());
    let asked = probe::counted(Count::StripRequests);
    for _ in 0..3 {
        h.update(|r, cx| {
            r.viewer
                .strip_of(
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
                .fill(cx);
        });
        assert!(h.wait_for(idle).is_some());
    }
    assert_eq!(probe::counted(Count::StripRequests), asked);
    assert!(h.read(|r| r.viewer.panes[0].notes.error.is_none()), "its first page shows");
    let whole = h.read(|r| r.base.lib.entries().named("whole.cbz")).unwrap();
    h.update(|r, cx| r.open(whole, cx));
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.as_ref().map(|_| ())).is_some());
    assert!(
        !h.update(|r, _| r.viewer.pane_layers(&r.base.lib, &r.base.settings, 0, 800.0, 600.0).1),
        "the reason shows in place of the column"
    );
}

/// Back at pages known to be broken, the column says so again. The error went
/// when a page in between was read, and nothing set it anew.
#[gpui::test]
fn a_column_says_again_that_its_pages_are_broken(cx: &mut TestAppContext) {
    let dir = TempDir::new("broken-end");
    let src = dir.0.join("Pictures");
    let pages = (0..12).map(|k| if k == 0 { png(60, 90, 40) } else { b"not a picture".to_vec() });
    comic(&src.join("vol.cbz"), pages);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "vol.cbz");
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
            .set_layout(Some(COLUMN), cx);
    });
    for _ in 0..2 {
        h.keys("end");
        assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.as_ref().map(|_| ())).is_some(), "at the end");
        h.keys("home");
        assert!(
            h.wait_for(|r| (r.viewer.panes[0].notes.error.is_none()
                && !r.viewer.panes[0].reading.column.pages.is_empty())
            .then_some(()))
                .is_some()
        );
    }
}

/// A book whose last page cannot be shown is not finished. One finished in
/// picture in picture gets its check at once in the library under it.
#[gpui::test]
fn a_book_is_finished_once_its_last_page_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 90);
    rosier_media::book::tests::zip_of(
        &dir.join("bad.cbz"),
        &[("1.png", &page), ("2.png", &page), ("3.png", b"no picture")],
    );
    comic(&dir.join("good.cbz"), (0..3).map(|_| page.clone()));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let dir = dir.canonicalize().unwrap();
    let bad = h.wait_for(|r| r.base.lib.find(&dir.join("bad.cbz"))).unwrap();
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| r.play_in_pane(0, bad, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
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
            .set_layout(Some(single), cx);
    });
    // No tick between the key and the failed decode.
    h.keys("end");
    assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.is_some().then_some(())).is_some());
    h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1));
    assert!(!h.read(|r| r.base.lib.is_finished(bad)), "its last page never showed");
    let good = h.read(|r| r.base.lib.find(&dir.join("good.cbz"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, good, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == good).then_some(()))
            .is_some()
    );
    h.keys("end");
    h.settle();
    assert!(
        h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1)),
        "a change to draw"
    );
    assert!(h.read(|r| r.base.lib.is_finished(good)));
    assert!(!h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1)), "nothing new");
}

/// A book whose last page cannot be read is not finished either when the page
/// beside it shows, or the ones above it in a column.
#[gpui::test]
fn a_book_is_not_finished_with_its_last_page_missing(cx: &mut TestAppContext) {
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: true };
    for layout in [spread, COLUMN] {
        let mut h = Harness::open(cx, true);
        let path = h._dir.0.join("Pictures/bad.cbz");
        let page = png(60, 90, 90);
        rosier_media::book::tests::zip_of(&path, &[("1.png", &page), ("2.png", &page), ("3.png", b"no picture")]);
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let bad = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
        h.update(|r, cx| r.play_in_pane(0, bad, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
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
                .set_layout(Some(layout), cx);
        });
        assert!(h.wait_frame(0));
        h.keys("end");
        // Before it is known, and after.
        for _ in 0..3 {
            h.update(|r, cx| r.tick(cx));
            h.settle();
        }
        let shown = |r: &Rosier| {
            let p = &r.viewer.panes[0];
            if layout.vertical { !p.reading.column.failed.is_empty() } else { p.on_screen() && p.reading.page == 1 }
                .then_some(())
        };
        assert!(h.wait_for(shown).is_some());
        h.update(|r, cx| r.tick(cx));
        assert!(!h.read(|r| r.base.lib.is_finished(bad)), "vertical: {}", layout.vertical);
    }
}

/// A slideshow in order through a folder listed from its last name down ends,
/// though its books are read from the first volume on.
#[gpui::test]
fn a_slideshow_in_order_ends_with_volumes_listed_from_the_last(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/mixed");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["3.cbz", "1.cbz"] {
        comic(&dir.join(name), [png(60, 90, 90)].into_iter());
    }
    for (name, k) in [("2.png", 2), ("0.png", 1)] {
        picture(&dir.join(name), 40, 40, k);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let dir = dir.canonicalize().unwrap();
    let ids = h.wait_for(|r| {
        ["3.cbz", "2.png", "1.cbz", "0.png"].iter().map(|n| r.base.lib.find(&dir.join(n))).collect::<Option<Vec<_>>>()
    });
    let list = ids.unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, list[0], cx);
        r.viewer.panes[0].state_mut().list.queue.open(list.clone(), 0);
        r.viewer.panes[0].state_mut().list.order = PlayOrder::InOrder;
    });
    for vertical in [false, true] {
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
                .set_layout(Some(rosier_media::book::Layout { spread: false, rtl: false, vertical, cover: true }), cx);
            r.viewer.panes[0].state_mut().list.queue.open(list.clone(), 0);
            (r.viewer.panes[0].state_mut().play.paused, r.viewer.panes[0].state_mut().list.order) =
                (false, PlayOrder::InOrder);
            r.viewer
                .opener_of(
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
                .load(cx);
        });
        let mut seen = vec![0];
        for _ in 0..12 {
            // A column has its pages in the strip.
            h.wait_for(|r| (vertical || r.viewer.panes[0].on_screen()).then_some(()));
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
                    .advance(Step::AUTO, cx);
            });
            h.settle();
            seen.push(h.read(|r| r.viewer.panes[0].pos));
            if h.read(|r| r.viewer.panes[0].play.paused) {
                break;
            }
        }
        assert!(h.read(|r| r.viewer.panes[0].play.paused), "vertical {vertical}: {seen:?}");
        seen.dedup();
        assert_eq!(seen, [0, 1, 3], "3, 2, 0 and there it stays, vertical {vertical}");
    }
}

/// The filter for books shows in a library that has some. A book read to its
/// end has a check on its tile, and a click on the check takes it off while a
/// pane still stands on the last page.
#[gpui::test]
fn a_finished_book_has_a_check_that_a_click_takes_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    let png = png(60, 90, 90);
    // Where the check on the first tile is drawn. The tiles start at the same
    // height with a title bar and without, where the search box takes a row over
    // them.
    let check = point(px(316.0), px(70.0));
    assert!(!h.read(|r| r.base.lib.has_books()));
    h.click("filter-kind");
    assert!(crate::ui::drawn_bounds("filter-kind-3").is_none(), "no book, no filter for them");
    h.keys("escape");
    std::fs::create_dir_all(&dir).unwrap();
    rosier_media::book::tests::zip_of(&dir.join("a.cbz"), &[("1.png", &png), ("2.png", &png), ("3.png", &png)]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let path = dir.canonicalize().unwrap().join("a.cbz");
    let a = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.settle();
    h.click("filter-kind");
    h.click("filter-kind-3");
    assert_eq!(h.read(|r| (r.browser.listing().kind, r.browser.tiles.shown().to_vec())), (KindFilter::Books, vec![a]));
    // Read to its end, then back to the library.
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    h.keys("end");
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.base.lib.is_finished(a)));
    h.keys("escape");
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    h.cx.simulate_click(check, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "the click does not open the book");
    h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1));
    assert!(!h.read(|r| r.base.lib.is_finished(a)), "the pane on the last page does not put it back");
    // Nor does it with another pane at another page of the book.
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].reading.book.is_some().then_some(())).is_some());
    h.update(|r, _| r.base.lib.record_page(a, 2, 3, true, true, 1));
    h.update(|r, cx| r.marker().unfinish(a, cx));
    for _ in 0..2 {
        h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1));
    }
    assert!(!h.read(|r| r.base.lib.is_finished(a)), "two panes, one on the last page");
    h.update(|r, cx| r.set_split(1, cx));
    // A book of one page opened again is read again.
    let one = path.with_file_name("one.cbz");
    comic(&one, std::iter::once(png));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let one = h.wait_for(|r| r.base.lib.find(&one)).unwrap();
    for time in ["first", "after the mark was taken off"] {
        h.update(|r, cx| r.play_in_pane(0, one, cx));
        assert!(
            h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == one).then_some(()))
                .is_some()
        );
        h.settle();
        h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1));
        assert!(h.read(|r| r.base.lib.is_finished(one)), "{time}");
        h.update(|r, cx| r.marker().unfinish(one, cx));
        h.update(|r, _| r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, 1));
        assert!(!h.read(|r| r.base.lib.is_finished(one)), "{time}");
    }
    let a = h.read(|r| r.base.lib.find(&path)).unwrap();
    // In private mode nothing is noted.
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    h.keys("home end");
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(|r| r.base.lib.is_finished(a)), "private");
}

/// The right button held over a page shows what is under the pointer
/// larger and sharp, following it, until the button comes up (#325).
#[gpui::test]
fn the_right_button_magnifies_a_page_while_held(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = striped_page();
    let path = dir.join("one.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &page), ("2.png", &page), ("3.png", &page)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let at_page = |h: &mut Harness| {
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].view.zoom, r.viewer.panes[0].view.pan))
    };
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: true };
    let spread = rosier_media::book::Layout { spread: true, ..single };
    let column = rosier_media::book::Layout { vertical: true, ..single };
    for (name, layout) in [("a page", single), ("two pages", spread), ("a column", column)] {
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
                .set_layout(Some(layout), cx);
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
                .go_to_page(1, cx);
        });
        assert!(
            h.wait_for(
                |r| (r.viewer.panes[0].on_screen() || !r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())
            )
            .is_some(),
            "{name}"
        );
        let before = at_page(&mut h);
        let at = h.magnify();
        let (dark, light, turns) = h.loupe_line();
        assert!(dark < 60 && light > 195, "{name}: the stripes are sharp ({dark} to {light})");
        assert!(turns > 10, "{name}: {turns}");
        // It follows the pointer and keeps to the pane.
        let place =
            |h: &mut Harness| h.read(|r| r.viewer.magnifier.loupe().as_ref().unwrap().shown.as_ref().unwrap().1);
        let first = place(&mut h);
        let right = Some(gpui::MouseButton::Right);
        h.cx.simulate_mouse_move(point(px(at.0 + 60.0), px(at.1 + 40.0)), right, Modifiers::none());
        assert!(h.loupe_done());
        assert_ne!(place(&mut h), first, "{name}: it follows");
        // The wheel changes how much larger, and turns no page.
        let zoom = h.read(|r| r.viewer.magnifier.zoom());
        h.cx.simulate_event(gpui::ScrollEvent {
            position: point(px(at.0), px(at.1)),
            delta: gpui::ScrollDelta::Lines(point(0.0, 1.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert!(h.loupe_done());
        assert!(h.read(|r| r.viewer.magnifier.zoom()) > zoom, "{name}");
        h.cx.simulate_mouse_up(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
        h.settle();
        assert!(h.read(|r| r.viewer.magnifier.loupe().is_none()), "{name}: gone with the button");
        assert_eq!(at_page(&mut h), before, "{name}: the page is as it was");
        h.update(|r, _| r.viewer.magnifier.set_zoom(zoom));
    }
}

/// A PDF page is drawn again for the magnifier, with more pixels than the
/// pane has of it, and a photo is read at the size it needs.
#[gpui::test]
fn the_magnifier_reads_the_page_again_for_its_size(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/slides.pdf");
    rosier_media::book::tests::pdf_of(&path, 2);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let long = |i: &gpui::RenderImage| i32::from(i.size(0).width).max(i32::from(i.size(0).height));
    let drawn = h.read(|r| long(r.viewer.panes[0].screen.frame.as_ref().unwrap()));
    h.magnify();
    let read = h.read(|r| r.viewer.magnifier.loupe().as_ref().unwrap().source_sizes());
    assert!(read.len() == 1 && read[0] >= drawn * 2, "{read:?} for a page drawn at {drawn}");
}

/// A book that was away comes back at its page, at its last one and in
/// private mode too, where no place is noted.
#[gpui::test]
fn a_book_comes_back_at_the_page_it_was_on(cx: &mut TestAppContext) {
    for private in [false, true] {
        for end in [false, true] {
            let mut h = a_comic_and_a_picture(cx);
            h.update(|r, cx| {
                if private {
                    r.toggle_private(cx);
                }
                match end {
                    true => r
                        .viewer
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
                        .go_to_end(true, cx),
                    false => r
                        .viewer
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
                        .advance(Step::by_hand(2), cx),
                }
                r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
            });
            let page = h.read(|r| r.viewer.panes[0].reading.page);
            assert!(page > 0);
            h.keys("1 2");
            assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
            assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), page, "private: {private}, at the end: {end}");
        }
    }
}

/// A column of tall pages comes back at the very place, a folder's too.
/// Taken at guessed heights, the offset led to a later page.
#[gpui::test]
fn a_column_comes_back_where_it_was_scrolled(cx: &mut TestAppContext) {
    for book in [true, false] {
        let dir = TempDir::new("tall");
        let src = library(&dir.0);
        let tall = src.join("tall");
        let page = tall.join("p0.png");
        for k in 0..5u8 {
            picture(&tall.join(format!("p{k}.png")), 60, 900, k * 40);
        }
        comic(&src.join("books/tall.cbz"), std::iter::repeat_n(std::fs::read(&page).unwrap(), 5));
        let mut h = Harness::open_in(cx, dir, vec![src]);
        let name = if book { "tall.cbz" } else { "p0.png" };
        let i = h.read(|r| r.base.lib.entries().named(name)).unwrap();
        h.update(|r, cx| {
            r.set_split(2, cx);
            r.play_in_pane(0, i, cx);
        });
        assert!(h.wait_frame(0));
        h.update(|r, cx| r.play_in_pane(1, nr(0), cx));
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
                .set_layout(Some(COLUMN), cx);
        });
        assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 2).then_some(())).is_some());
        h.update(|r, cx| {
            r.viewer
                .strip_of(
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
                .scroll(900.0, cx);
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        });
        let at = |r: &Rosier| {
            (r.viewer.panes[0].pos, r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.column.scroll)
        };
        let was = h.read(at);
        assert!(was.2 > 500.0, "{was:?}");
        h.keys("1 2");
        assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())).is_some());
        assert_eq!(h.read(at), was, "book: {book}");
    }
}

/// Page Down over the only video of a folder moves nothing there, but the
/// panes in sync with it still go on.
#[gpui::test]
fn a_page_step_from_a_lone_video_moves_the_panes_in_sync(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("lone-video");
    let src = library(&dir.0).canonicalize().unwrap();
    let films = src.join("films");
    std::fs::create_dir_all(&films).unwrap();
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), films.join("only.webm")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let film = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("films/only.webm"))).unwrap();
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(1, film, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
    });
    // Paused: played to its end on a slow computer, it starts over.
    h.keys("space");
    assert!(h.wait_frame(1));
    h.update(|r, _| r.viewer.panes[1].state_mut().play.time.1 = 2.0);
    let state = |h: &mut Harness| h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[1].generation));
    let (pos, film) = state(&mut h);
    h.keys("pagedown");
    assert_eq!(state(&mut h), (pos, film), "alone, it has nowhere to go");
    h.keys("e pagedown");
    assert_eq!(state(&mut h), (pos + 1, film));
    h.keys("pageup");
    assert_eq!(state(&mut h), (pos, film));
}

/// At its start a book waits for the size of what it shows first, and for no
/// more. Further on, the pairs depend on the pages before.
#[gpui::test]
fn a_book_waits_only_for_the_sizes_it_shows_first(cx: &mut TestAppContext) {
    let dir = TempDir::new("first-sizes");
    let src = library(&dir.0);
    let (tall, wide) = (png(40, 60, 1), png(60, 40, 2));
    comic(&src.join("a.cbz"), [&tall, &tall, &tall, &wide, &tall, &tall].map(|p| p.clone()).into_iter());
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let i = h.wait_for(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("a.cbz"))).unwrap();
    assert_eq!(h.read(|r| r.viewer.sizes_to_open(&r.base.lib, &r.base.settings, 0, i)), 1, "the cover alone");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // The wide page is found out after the book shows, and stands alone.
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref()?.is_wide(3).then_some(())).is_some());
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
        let layout = rosier_media::book::Layout { cover: false, ..r.viewer.panes[0].reading.layout.unwrap() };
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
            .set_layout(Some(layout), cx);
    });
    h.settle();
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.sizes_to_open(&r.base.lib, &r.base.settings, 0, i))),
        (3, usize::MAX)
    );
    h.update(|r, _| r.viewer.panes[0].state_mut().reading.page = 0);
    h.update(|r, _| r.base.lib.watch_mut().clear());
    assert_eq!(h.read(|r| r.viewer.sizes_to_open(&r.base.lib, &r.base.settings, 0, i)), 2, "a pair first");
}

/// A folder read as a book (two pages side by side) goes on that way into the
/// next folder, as the pane keeps its book view when it steps across.
#[gpui::test]
fn book_view_carries_on_into_the_next_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first_png = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("pngs/shot_0.png")).unwrap());
    h.update(|r, _| r.browser.select(first_png));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: true };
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
            .set_layout(Some(spread), cx);
    });
    // On past the folder's three pictures, into trip/.
    for _ in 0..4 {
        h.keys("right");
        assert!(h.wait_frame(0));
    }
    let folder = h.read(|r| {
        r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).and_then(|p| p.parent()).map(Path::to_path_buf)
    });
    assert_ne!(
        folder,
        h.read(|r| r.base.lib.path(first_png).and_then(|p| p.parent()).map(Path::to_path_buf)),
        "now in another folder"
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout), Some(spread), "still two pages side by side");
}

/// Two pages side by side in a folder pair only pictures. A book among them
/// stands alone, and turning the pages reaches it.
#[gpui::test]
fn two_pages_in_a_folder_leave_a_book_among_them_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/mixed");
    picture(&dir.join("a.jpg"), 40, 60, 1);
    let page = png(60, 90, 90);
    let book = dir.join("b.cbz");
    rosier_media::book::tests::zip_of(&book, &[("01.png", &page), ("02.png", &page)]);
    picture(&dir.join("c.jpg"), 40, 60, 2);
    picture(&dir.join("d.jpg"), 40, 60, 3);
    let (a, book) = (dir.join("a.jpg").canonicalize().unwrap(), book.canonicalize().unwrap());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&a)).unwrap();
    let book = h.wait_for(|r| r.base.lib.find(&book)).unwrap();
    // Opened outside the library: the pane goes through the folder alone.
    h.update(|r, _| r.base.nav.set(Screen::Split));
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_frame(0));
    let two = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(two), cx);
    });
    assert_eq!(
        h.read(|r| r.viewer.panes[0].pages(&r.base.lib).view().map(|v| v.0.len())),
        Some(1),
        "the picture before the book alone"
    );
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "1 / 4");
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(book), "the book is not skipped");
    let c = h.read(|r| r.viewer.panes[0].items[2]);
    h.update(|r, cx| r.play_in_pane(0, c, cx));
    assert!(h.wait_frame(0));
    assert_eq!(
        h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()),
        "3-4 / 4",
        "the two pictures after it side by side"
    );
}

/// In a folder's vertical column, the info panel follows the picture at the
/// top as it scrolls.
#[gpui::test]
fn the_info_panel_follows_a_scrolled_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/shots");
    std::fs::create_dir_all(&dir).unwrap();
    for (k, day) in ["01", "02", "03"].iter().enumerate() {
        let jpeg = rosier_media::camera::tests::jpeg_taken_at(&format!("2016:02:{day} 10:33:36"));
        std::fs::write(dir.join(format!("{k}.jpg")), jpeg).unwrap();
    }
    let first = dir.join("0.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&first)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    assert!(h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)));
    h.update(|r, cx| r.viewer.details.toggle_info(&r.viewer.panes, &r.base.lib, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].info.as_ref().filter(|(at, _)| *at == i).map(|_| ())).is_some());
    // Down past the first picture: the next one's details.
    let ph = h.read(|r| r.viewer.panes[0].view.rect.3);
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(ph * 3.0, cx)
    });
    let top = h.read(|r| r.viewer.panes[0].current()).unwrap();
    assert_ne!(top, i);
    assert!(h.wait_for(|r| r.viewer.panes[0].info.as_ref().filter(|(at, _)| *at == top).map(|_| ())).is_some());
}

#[gpui::test]
fn book_tiles_flip_through_their_pages_while_the_pointer_rests_on_them(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("comic.cbz");
    // Three pages of three colors, to tell which one shows.
    let colors = [[0u8, 0, 220], [0, 200, 0], [220, 0, 0]];
    let pages: Vec<(String, Vec<u8>)> = colors
        .iter()
        .enumerate()
        .map(|(k, bgr)| {
            let mut px = Vec::new();
            for _ in 0..40 * 60 {
                px.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
            }
            let b = rosier_media::pixels::Bgra { width: 40, height: 60, pixels: px };
            (format!("{k}.jpg"), rosier_media::turbo::encode(&b, 95).unwrap())
        })
        .collect();
    let files: Vec<(&str, &[u8])> = pages.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    rosier_media::book::tests::zip_of(&book, &files);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&book)).unwrap();
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            (96, 96),
            cx,
        );
    });
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "not at once");
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    // The middle pixel of the page on show, as B, G, R.
    let middle = |h: &mut Harness| {
        h.read(|r| {
            let image = r.browser.pointed().play.as_ref().filter(|tp| tp.entry == i)?.frame.as_ref()?.clone();
            let bytes = image.as_bytes(0)?;
            let (w, h) = (i32::from(image.size(0).width) as usize, i32::from(image.size(0).height) as usize);
            let k = (h / 2 * w + w / 2) * 4;
            Some([bytes[k], bytes[k + 1], bytes[k + 2]])
        })
    };
    let mut seen = Vec::new();
    for _ in 0..400 {
        h.settle();
        if let Some(px) = middle(&mut h) {
            let k = colors.iter().position(|c| (0..3).all(|j| (i32::from(c[j]) - i32::from(px[j])).abs() < 30));
            if seen.last() != Some(&k) {
                seen.push(k);
            }
            if seen.len() >= 4 {
                break;
            }
        }
        h.cx.executor().advance_clock(crate::browser::tile_play::TILE_FLIP_PAGE / 5);
        std::thread::sleep(Duration::from_millis(5));
    }
    // The cover, the next pages in turn, then the cover again.
    assert_eq!(seen, vec![Some(0), Some(1), Some(2), Some(0)], "pages shown in turn");
    // The page is whole in the tile: clear at the sides of a tall page.
    let corner = h.read(|r| {
        let image = r.browser.pointed().play.as_ref()?.frame.as_ref()?.clone();
        image.as_bytes(0).map(|b| b[3])
    });
    assert_eq!(corner, Some(0), "clear beside the page");
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            None,
            (0, 0),
            cx,
        );
    });
    assert!(h.read(|r| r.browser.pointed().play.is_none()), "stops when the pointer leaves");
}

/// A book tile flipping under the pointer stops once it scrolls out of sight.
///
/// No pointer-leave reaches a tile that is not drawn, and it went on flipping,
/// and holding its pages, while the grid showed other tiles.
#[gpui::test]
fn a_flipping_book_scrolled_out_of_sight_stops(cx: &mut TestAppContext) {
    let dir = TempDir::new("flip-scroll");
    let lib = long_library(&dir.0);
    let book = lib.join("0-book.cbz");
    let page = |bgr: [u8; 3]| {
        let mut px = Vec::new();
        for _ in 0..40 * 60 {
            px.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 255]);
        }
        rosier_media::turbo::encode(&rosier_media::pixels::Bgra { width: 40, height: 60, pixels: px }, 95).unwrap()
    };
    let (p0, p1) = (page([0, 0, 200]), page([0, 200, 0]));
    rosier_media::book::tests::zip_of(&book, &[("0.jpg", &p0), ("1.jpg", &p1)]);
    let mut h = Harness::open_in(cx, dir, vec![lib]);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let i = h.wait_for(|r| r.base.lib.find(&root.join("0-book.cbz"))).unwrap();
    h.settle();
    assert!(h.read(|r| r.base.pictures.grid().visible.contains(&i)), "the book is on screen");
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            (96, 96),
            cx,
        );
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    let mut flipping = false;
    for _ in 0..200 {
        h.settle();
        flipping = h.read(|r| r.browser.pointed().play.as_ref().is_some_and(|tp| tp.entry == i && tp.frame.is_some()));
        if flipping {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(flipping, "the book flips");
    h.update(|r, _| r.browser.grid().scroll_to(ListOffset { item_ix: 12, offset_in_item: px(0.0) }));
    h.settle();
    h.settle();
    assert!(h.read(|r| !r.base.pictures.grid().visible.contains(&i)), "scrolled out of sight");
    assert!(h.read(|r| r.browser.pointed().play.is_none() && r.browser.pointed().tile.is_none()), "stopped");
}

#[gpui::test]
fn a_book_with_no_readable_page_stops_flipping(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/books");
    std::fs::create_dir_all(&dir).unwrap();
    let book = dir.canonicalize().unwrap().join("broken.cbz");
    rosier_media::book::tests::zip_of(&book, &[("0.jpg", b"not a picture"), ("1.jpg", b"nor this")]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&book)).unwrap();
    h.update(|r, cx| {
        r.browser.tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures).hover(
            Some(i),
            (96, 96),
            cx,
        );
    });
    h.cx.executor().advance_clock(crate::browser::tile_play::TILE_PLAY_DELAY * 2);
    let mut stopped = false;
    for _ in 0..200 {
        h.settle();
        stopped = h.read(|r| r.browser.pointed().play.is_none() && r.browser.pointed().tile.is_none());
        if stopped {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // The tile keeps its cover, and the screenshot tests do not wait on it.
    assert!(stopped, "gave up on the book");
}

#[gpui::test]
fn a_slideshow_in_vertical_scroll_glides_down_and_then_moves_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = |v: u8| png(120, 60, v);
    let path = dir.join("long.cbz");
    comic(&path, (1..=8).map(|k| page(k * 30)));
    picture(&dir.join("zz_after.jpg"), 40, 40, 3);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: true, vertical: true, cover: true };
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
            .set_layout(Some(vertical), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 2).then_some(())).is_some());
    // Frames would keep it gliding between the steps here (the harness
    // draws until nothing asks for another frame), so each step runs the
    // slideshow only inside one update.
    let ph = h.read(|r| r.viewer.panes[0].view.rect.3);
    let (moved, page, due) = h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.interval = std::time::Duration::from_secs(5);
        r.viewer.panes[0].play_mut().toggle_slideshow();
        assert!(r.viewer.gliding(&r.base.lib, &r.base.tagging, 0));
        // Not while the tags of the book are open, which would close.
        r.base.tagging.open = Some(crate::tagging::TagsOf::Pane(0, path.clone()));
        assert!(!r.viewer.gliding(&r.base.lib, &r.base.tagging, 0));
        r.base.tagging.open = None;
        // The first frame starts the clock; the next moves the column by
        // the time since, a pane's height per interval: 0.1 s of 5 s is 2%.
        assert!(
            r.viewer
                .strip_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    0
                )
                .glide(cx)
        );
        r.viewer.panes[0].state_mut().reading.column.glided_at =
            Some(std::time::Instant::now() - std::time::Duration::from_millis(100));
        assert!(
            r.viewer
                .strip_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    0
                )
                .glide(cx)
        );
        let out =
            (r.viewer.panes[0].reading.column.scroll, r.viewer.panes[0].reading.page, r.viewer.panes[0].slide_due());
        r.viewer.panes[0].play_mut().toggle_slideshow();
        out
    });
    assert!((moved - ph * 0.02).abs() < ph * 0.005, "moved {moved} of {ph}");
    assert_eq!(page, 0, "a small step, not a screen");
    assert!(!due, "while it glides, the beat never jumps");
    // At the end it stops, and the beat after that goes on to the next item.
    // (Glided there step by step, the pages decoding between the steps as
    // they would in the app: the end moves as their heights become known.)
    for _ in 0..400 {
        let moved = h.update(|r, cx| {
            r.viewer.panes[0].state_mut().play.slideshow = true;
            r.viewer.panes[0].state_mut().reading.column.glided_at =
                Some(std::time::Instant::now() - std::time::Duration::from_millis(100));
            let m = r
                .viewer
                .strip_of(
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
                .glide(cx);
            r.viewer.panes[0].state_mut().play.slideshow = false;
            m
        });
        if !moved {
            break;
        }
    }
    assert!(h.read(|r| r.viewer.panes[0].reading.column.stopped && r.viewer.panes[0].reading.page > 0));
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(i), "it waits at the end");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.slideshow = true;
        assert!(!r.viewer.gliding(&r.base.lib, &r.base.tagging, 0));
        r.viewer.panes[0].state_mut().play.shown_at = std::time::Instant::now() - std::time::Duration::from_secs(6);
        // What the tick does with a slideshow that is due.
        assert!(r.viewer.panes[0].slide_due());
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
            .advance(Step::AUTO, cx);
    });
    assert!(h.wait_frame(0));
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), Some(i), "then the next item");
    // The next item glides again.
    assert!(!h.read(|r| r.viewer.panes[0].reading.column.stopped));
}

#[gpui::test]
fn regression_pending_book_follows_its_path(cx: &mut TestAppContext) {
    let dir = TempDir::new("pending-book");
    let src = dir.0.join("books");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 8, 8, 1);
    let page = std::fs::read(src.join("a.png")).unwrap();
    rosier_media::book::tests::zip_of(&src.join("z.cbz"), &[("1.png", &page)]);
    // The library keeps canonical paths (/private/var on macOS, \\?\ on Windows).
    let src = src.canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("every book", rx);
        let i = r.base.lib.find(&src.join("z.cbz")).unwrap();
        r.play_in_pane(0, i, cx);
    });
    h.update(|r, cx| remove_from_library(r, &src.join("a.png"), cx));
    tx.close();
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.entry)).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book.as_ref().unwrap().entry), 0);
    assert!(h.wait_frame(0));
}

#[gpui::test]
fn regression_removed_book_reloads_without_a_shown_photo(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    for favorites in [false, true] {
        h.update(|r, cx| {
            let items: Vec<_> = r
                .base
                .lib
                .entries()
                .iter()
                .enumerate()
                .filter(|(_, e)| e.path.parent().is_some_and(|p| p.ends_with("trip")))
                .map(|(i, _)| i)
                .collect();
            let i = items[0];
            if favorites {
                for &i in &items {
                    if !r.base.lib.is_favorite(nr(i)) {
                        r.base.lib.toggle_favorite(nr(i));
                    }
                }
                r.browser.list(Scope::Favorites, r.base.settings.features());
            }
            r.play_in_pane(0, nr(i), cx);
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
                .set_layout(Some(rosier_media::book::Layout::default()), cx);
        });
        assert!(h.wait_frame(0));
        let old = h.read(|r| r.viewer.panes[0].generation);
        h.update(|r, cx| {
            assert!(r.viewer.panes[0].screen.shown.is_none());
            let i = r.viewer.panes[0].current().unwrap();
            if favorites {
                r.marker().toggle_favorite(On::test(), i, cx);
            } else {
                let path = r.base.lib.path(i).unwrap().to_path_buf();
                remove_from_library(r, &path, cx);
            }
            assert_ne!(r.viewer.panes[0].generation, old, "a displaced book must reload");
            assert!(!r.viewer.on_video(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                old,
                rosier_media::video::Msg::Ended,
                cx
            ));
        });
    }
}

#[gpui::test]
fn regression_manual_pages_evict_only_unowned_frames(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let id = h.update(|r, cx| {
        let old = ready_color(0, 10);
        let id = old.image.id;
        r.viewer
            .opener_of(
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
            .show_ready(old, cx);
        r.viewer.panes[0].state_mut().screen.shown = None;
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.viewer
            .opener_of(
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
            .show_ready(ready_color(0, 20), cx);
        id
    });
    assert!(crate::render_images::DROPPED_IMAGES.with_borrow(|v| v.contains(&id)));
    let id = h.update(|r, cx| {
        let cached = ready_color(0, 30);
        let id = cached.image.id;
        r.viewer.panes[0].state_mut().screen.frame = Some(cached.image.clone());
        r.viewer.panes[0].state_mut().ahead.book_ready.push(((vec![], false, 1280, false), cached));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.viewer
            .opener_of(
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
            .show_ready(ready_color(0, 40), cx);
        id
    });
    assert!(!crate::render_images::DROPPED_IMAGES.with_borrow(|v| v.contains(&id)));
}

#[gpui::test]
fn regression_recreated_pane_rejects_old_strip_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (tx, rx) = async_channel::unbounded();
    let (new_tx, new_rx) = async_channel::unbounded();
    let path = h.update(|r, cx| {
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        probe::close_gate("every strip", rx);
        let entry = r.base.lib.entries().named("img_1.jpg").unwrap();
        let path = r.base.lib.entries()[entry].path.clone();
        prepare_strip(&mut r.viewer.panes[1], entry.row());
        r.viewer
            .strip_of(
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
            .fill(cx);
        let generation = r.viewer.panes[1].generation;
        r.set_split(1, cx);
        r.set_split(2, cx);
        r.base.nav.set(Screen::Browse);
        assert_ne!(r.viewer.panes[1].generation, generation);
        prepare_strip(&mut r.viewer.panes[1], entry.row());
        probe::close_gate("every strip", new_rx);
        // The new pane has its own request for exactly the same path.
        r.viewer
            .strip_of(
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
            .fill(cx);
        path
    });
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|_| (probe::at_gate("strip").1 == 1).then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[1].reading.column.pages.is_empty()), "old page must not enter the new pane");
    assert!(h.read(|r| r.viewer.panes[1].reading.column.aspects.is_empty()));
    assert_eq!(h.read(|r| r.viewer.panes[1].reading.column.loading.clone()), vec![path]);
    new_tx.close();
    assert!(h.wait_for(|r| (!r.viewer.panes[1].reading.column.pages.is_empty()).then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[1].reading.column.loading.is_empty()));
}

#[gpui::test]
fn regression_budget_limited_strip_stops_after_one_redecode(cx: &mut TestAppContext) {
    let dir = TempDir::new("strip-budget");
    let src = dir.0.join("pictures");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("tall.gif"), rosier_media::anim::tests::gif(60, 150, 450, 10)).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // The library read and the first rescans end before the strip is
    // filled: one landing in between refreshes the pane and its strip.
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading() && !r.base.lib.entries().is_empty())
            .then_some(()))
            .is_some()
    );
    let (tx, rx) = async_channel::unbounded();
    h.update(|r, cx| {
        r.base.nav.set(Screen::Browse);
        probe::close_gate("every strip", rx);
        prepare_strip(&mut r.viewer.panes[0], 0);
        r.viewer
            .strip_of(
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
            .fill(cx);
    });
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|_| (probe::at_gate("strip").1 == 1).then_some(())).is_some());
    assert_eq!(probe::counted(Count::StripRequests), 2, "one redecode after learning the aspect ratio");
    tx.try_send(()).unwrap();
    assert!(h.wait_for(|_| (probe::at_gate("strip").1 == 2).then_some(())).is_some());
    assert_eq!(h.read(|r| i32::from(r.viewer.panes[0].reading.column.pages[0].image.size(0).height)), 225);
    assert_eq!(probe::counted(Count::StripRequests), 2, "the memory cap must not cause another request");
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .fill(cx);
        r.viewer.panes[0].state_mut().view.px_size = (500, 750);
        r.viewer
            .strip_of(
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
            .fill(cx);
        assert!(r.viewer.panes[0].reading.column.loading.is_empty());
        assert_eq!(probe::counted(Count::StripRequests), 2, "same or smaller requests are already satisfied");
        r.viewer.panes[0].state_mut().view.px_size = (800, 1200);
        r.viewer
            .strip_of(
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
            .fill(cx);
        assert_eq!(probe::counted(Count::StripRequests), 3, "a larger request still decodes again");
    });
}

#[gpui::test]
fn regression_vertical_scroll_keeps_ready_image_uploaded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let id = h.update(|r, cx| {
        r.base.nav.set(Screen::Browse);
        let entry = r.base.lib.entries().named("img_1.jpg").unwrap();
        let old = ready_color(entry.row(), 10);
        let id = old.image.id;
        let p = &mut r.viewer.panes[0];
        p.state_mut().screen.frame = Some(old.image.clone());
        p.state_mut().ahead.ready.push(old);
        prepare_strip(p, entry.row());
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        r.viewer
            .strip_of(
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
            .fill(cx);
        id
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[0].ahead.ready.iter().any(|v| v.image.id == id)));
    assert_ne!(h.read(|r| r.viewer.panes[0].screen.frame.as_ref().unwrap().id), id);
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| assert!(!v.contains(&id), "ready image is still owned"));
}

/// Shuffle (R) in a folder read as pages (two side by side in vertical scroll
/// here) keeps the pages. The pictures go in a random order made once, the one
/// on screen first, and pair and follow each other in it.
///
/// The next R (round and round) puts them back in the list's order. Shuffle
/// used to show one picture at a time instead, the column's picture stretched
/// over the pane at the column's resolution.
#[gpui::test]
fn shuffle_in_vertical_scroll_keeps_the_pages_in_a_random_order(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: true, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    assert!(h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)), "a column of pages");
    let (list, on_screen) = h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].current()));
    // Round and round, then in order, then shuffled.
    h.keys("r");
    assert!(h.read(|r| r.viewer.panes[0].order == PlayOrder::InOrder && r.viewer.panes[0].unshuffled.is_none()));
    h.keys("r");
    let (items, pos, kept) =
        h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].pos, r.viewer.panes[0].unshuffled.clone()));
    assert!(h.read(|r| r.viewer.panes[0].shuffled() && !r.viewer.panes[0].steps_at_random()));
    assert_eq!(kept.as_ref(), Some(&list), "the list's order kept to go back to");
    let mut sorted = items.clone();
    sorted.sort_unstable();
    let mut want = list.clone();
    want.sort_unstable();
    assert_eq!(sorted, want, "the same pictures");
    assert_eq!((pos, items.first().copied()), (0, on_screen), "the picture on screen first");
    assert!(h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)), "still a column");
    // Round and round: the list's order again, on the same picture.
    h.keys("r");
    assert!(h.read(|r| r.viewer.panes[0].order == PlayOrder::Loop && r.viewer.panes[0].unshuffled.is_none()));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), list);
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), on_screen);
    assert!(h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)), "the column again");
}

/// A book rosier is started on is read from the start of the program on. One
/// of the library opens where it was left all the same, in its layout.
#[gpui::test]
fn a_book_given_at_the_start_opens_where_it_was_left(cx: &mut TestAppContext) {
    for (in_library, left_at) in [(false, 0), (true, 0), (true, 4)] {
        let mut h = Harness::open(cx, true);
        let src = h.read(|r| r.base.lib.sources()[0].path.clone());
        let folder = if in_library { src.join("shelf") } else { h._dir.0.canonicalize().unwrap().join("Downloads") };
        let page = png(40, 60, 7);
        for name in ["a.cbz", "b.cbz", "c.cbz"] {
            comic(&folder.join(name), std::iter::repeat_n(page.clone(), 8));
        }
        let file = folder.join("b.cbz");
        if in_library {
            h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            let i = h.wait_for(|r| r.base.lib.find(&file).filter(|_| !r.base.ingest.is_reading())).unwrap();
            h.update(|r, cx| r.play_in_pane(0, i, cx));
            assert!(h.wait_frame(0));
            let layout = rosier_media::book::Layout { spread: false, ..Default::default() };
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
                    .set_layout(Some(layout), cx);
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
                    .go_to_page(left_at, cx);
            });
            assert!(h.wait_frame(0));
            h.update(|r, _| r.browser.save_watch(&mut r.base));
            h.settle();
        }
        let dir = h.close();
        let db_path = dir.0.join("data/rosier.db");
        let args = vec![file.clone()];
        let early = crate::viewer::Early::start(&args, &db_path);
        assert!(early.is_some());
        let window = cx.add_window(|_, cx| Rosier::new(db_path, args, early, cx));
        let view = window.root(cx).unwrap();
        let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
        assert!(h.wait_frame(0));
        let here = |r: &Rosier| {
            let p = &r.viewer.panes[0];
            let book = p.reading.book.as_ref().and_then(|b| Some((r.base.lib.path(b.entry)?.to_path_buf(), b.len())));
            (book, p.reading.page, p.reading.layout.map(|l| l.spread))
        };
        let wanted = (Some((file.clone(), 8)), left_at, Some(!in_library));
        assert_eq!(h.read(here), wanted, "in the library: {in_library}");
        let around = h.wait_for(|r| {
            (!r.base.ingest.is_reading() && r.base.ingest.is_loaded() && r.viewer.panes[0].items.len() >= 3)
                .then_some(())
        });
        assert!(around.is_some(), "the rest of the folder comes");
        h.settle();
        assert_eq!(h.read(here), wanted, "still, with the folder around it");
        assert!(h.read(|r| r.viewer.early().is_none()
            && r.viewer.early_page().is_none()
            && r.viewer.panes[0].screen.frame.is_some()));
    }
}

/// A picture in a column written over by another of its name is read again.
#[gpui::test]
fn a_rewritten_picture_in_a_column_shows_anew(cx: &mut TestAppContext) {
    let dir = TempDir::new("column-rewritten");
    let src = dir.0.join("Pictures");
    for name in ["1.png", "2.png", "3.png"] {
        picture(&src.join(name), 200, 300, 5);
    }
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    h.keys("enter");
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    let full =
        |r: &Rosier| Some(r.viewer.panes[0].reading.column.pages.iter().find(|s| s.path.ends_with("1.png"))?.full);
    assert_eq!(h.wait_for(full), Some((200, 300)));
    picture(&src.join("1.png"), 200, 120, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| full(r).filter(|&f| f == (200, 120))).is_some());
}

/// A slideshow set to stop at the end while a book is on, in a folder that was
/// shuffled as pages, stops at that book. The list goes back to its own order
/// then, and it stopped at the file that is where the book was.
#[gpui::test]
fn stopping_at_the_end_of_a_shuffled_folder_stays_on_the_book(cx: &mut TestAppContext) {
    let dir = TempDir::new("stop-at-book");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    comic(&src.join("a.cbz"), (0..3).map(|k| png(40, 60, k * 60)));
    picture(&src.join("b.png"), 40, 60, 9);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let named =
        |r: &Rosier| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().file_name().unwrap().to_owned();
    h.update(|r, cx| r.play_in_pane(0, nr(1), cx));
    assert!(h.wait_frame(0));
    let two = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().list.order = PlayOrder::Shuffle;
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
            .set_layout(Some(two), cx);
    });
    assert_eq!(h.read(|r| (named(r), r.viewer.panes[0].pos)), ("b.png".into(), 0), "shuffled, the picture first");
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
            .advance(Step::by_hand(1), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::InOrder;
        p.state_mut().reading.page = 2;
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
            .advance(Step::AUTO, cx);
    });
    h.settle();
    assert_eq!(h.read(named), "a.cbz");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
}

/// The open book is written over by one with fewer pages. Its pages are listed
/// again and it stays within them. It kept the old list, and showed errors for
/// the pages that went.
#[gpui::test]
fn a_book_written_over_by_a_shorter_one_lists_its_pages_again(cx: &mut TestAppContext) {
    for vertical in [false, true] {
        let (mut h, a, _) = two_comics(cx);
        let path = h.read(|r| r.base.lib.path(a).unwrap().to_path_buf());
        h.update(|r, cx| r.play_in_pane(0, a, cx));
        assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
        let single = rosier_media::book::Layout { spread: false, rtl: false, vertical, cover: false };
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
                .set_layout(Some(single), cx);
        });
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
                .go_to_page(4, cx);
        });
        h.settle();
        assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 4);
        comic(&path, (1..=3).map(|k| png(61, 91, k * 60)));
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let pages = |r: &Rosier| r.viewer.panes[0].reading.book.as_ref().map(|b| b.len());
        assert!(h.wait_for(|r| (pages(r) == Some(3)).then_some(())).is_some(), "vertical {vertical}");
        h.settle();
        assert!(
            h.read(|r| r.viewer.panes[0].reading.page < 3 && r.viewer.panes[0].notes.error.is_none()),
            "vertical {vertical}"
        );
    }
}

/// Played in order to the end of its last page in vertical scroll, a comic stops
/// there. It went back up to the top of that page, and to Continue watching.
#[gpui::test]
fn playing_in_order_stops_at_the_bottom_of_a_tall_last_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("t.cbz"), [png(60, 90, 90), png(60, 1200, 90)].into_iter());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("t.cbz").canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.set_scope(Scope::Folder(dir.canonicalize().unwrap()), cx));
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    for _ in 0..400 {
        h.update(|r, cx| {
            r.viewer
                .strip_of(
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
                .scroll(50.0, cx)
        });
        if h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.column().at_end())) {
            break;
        }
    }
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None, "read through");
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::InOrder;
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
            .advance(Step::AUTO, cx);
    });
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    assert!(
        h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.column().at_end())),
        "still at the bottom"
    );
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None, "still read through");
}

/// A picture added to another folder moves the places of all after it in the
/// library. Shuffle still goes back and forward through what it showed.
#[gpui::test]
fn shuffle_keeps_its_way_when_another_folder_gets_a_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    std::fs::create_dir_all(root.join("aaa")).unwrap();
    std::fs::create_dir_all(root.join("zzz")).unwrap();
    for k in 0..10u8 {
        picture(&root.join(format!("zzz/{k}.jpg")), 40, 30, k * 20);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let first = h.wait_for(|r| r.base.lib.find(&root.join("zzz/0.jpg"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    let on = |h: &mut Harness| h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf());
    h.update(|r, _| r.viewer.panes[0].state_mut().list.order = PlayOrder::Shuffle);
    let mut seen = vec![on(&mut h)];
    for _ in 0..3 {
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
                .advance(Step::by_hand(1), cx);
        });
        seen.push(on(&mut h));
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
            .advance(Step::by_hand(-1), cx);
    });
    assert_eq!(on(&mut h), seen[2]);
    picture(&root.join("aaa/new.jpg"), 40, 30, 7);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&root.join("aaa/new.jpg"))).is_some());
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
            .advance(Step::by_hand(1), cx);
    });
    assert_eq!(on(&mut h), seen[3]);
    for k in [2, 1, 0] {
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
                .advance(Step::by_hand(-1), cx);
        });
        assert_eq!(on(&mut h), seen[k]);
    }
}

/// The open comic is written over with other pictures of the same names and
/// sizes. The column shows them, not those it had decoded.
#[gpui::test]
fn a_column_shows_the_new_pages_of_a_book_written_over(cx: &mut TestAppContext) {
    let (mut h, a, _) = two_comics(cx);
    let path = h.read(|r| r.base.lib.path(a).unwrap().to_path_buf());
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    let first = |r: &Rosier| {
        let (_, pages) = r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.column().visible())?;
        pages.first()?.4.as_ref().map(|image| image.as_bytes(0).unwrap()[..3].to_vec())
    };
    assert_eq!(h.wait_for(first), Some(vec![30; 3]));
    comic(&path, (1..=6).map(|_| png(60, 90, 222)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (first(r)? == [222; 3]).then_some(())).is_some());
}

/// A comic whose wide pages show in halves is written over. It stays at the page
/// it was on, the second half too.
#[gpui::test]
fn a_book_written_over_stays_on_the_half_of_its_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("w.cbz");
    let write = |v: u8| comic(&path, [(120, 90), (60, 90), (120, 90), (60, 91)].map(|(w, h)| png(w, h, v)).into_iter());
    write(90);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let single = rosier_media::book::Layout { spread: false, rtl: true, vertical: false, cover: true };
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
            .set_layout(Some(single), cx);
    });
    h.update(|r, cx| {
        r.viewer.toggle_split_wide(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
    });
    for page in [4, 2, 3] {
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
                .go_to_page(page, cx);
        });
        h.settle();
        write(100 + page as u8);
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let shade = |r: &Rosier| r.viewer.panes[0].screen.frame.as_ref().map(|f| f.as_bytes(0).unwrap()[0]);
        assert!(h.wait_for(|r| (shade(r)? == 100 + page as u8).then_some(())).is_some(), "the new page {page}");
        h.settle();
        assert_eq!(
            h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[0].reading.book.as_ref().unwrap().len())),
            (page, 6)
        );
    }
}

/// A book written over while its pages are being listed shows those it has now.
#[gpui::test]
fn a_book_written_over_as_it_is_read_has_its_new_pages(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("late.cbz"));
    comic(&path, (1..=6).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let (gate, held) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("every book", held);
        r.play_in_pane(0, i, cx);
    });
    std::thread::sleep(Duration::from_millis(300));
    comic(&path, (1..=3).map(|k| png(50, 70, k * 60)));
    let was = h.read(|r| r.base.lib.entries()[i].size);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.entries()[r.base.lib.find(&path)?].size != was)
            .then_some(()))
            .is_some()
    );
    for _ in 0..3 {
        gate.try_send(()).unwrap();
    }
    let pages = h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.own_pages().len()));
    assert_eq!(pages, Some(3));
}

/// The small picture of a bookmarked page is made again for a book written over.
#[gpui::test]
fn a_bookmarks_picture_follows_the_book(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("marked.cbz"));
    comic(&path, (1..=3).map(|_| png(60, 90, 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].reading.book.is_some()).then_some(()))
            .is_some()
    );
    let gray = |h: &mut Harness| {
        h.update(|r, cx| {
            crate::viewer::books::Books::make_bookmark_thumbs(
                &r.viewer.panes,
                &r.base.lib,
                &mut r.base.pictures,
                &r.base.record,
                0,
                cx,
            );
        });
        h.wait_for(|r| crate::viewer::books::Books::thumb(&r.base.pictures, &r.base.lib, &r.viewer.panes[0], 0))
            .unwrap()
            .as_bytes(0)
            .unwrap()[0]
    };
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
            .toggle_bookmark(cx);
    });
    assert!(gray(&mut h).abs_diff(20) < 5);
    comic(&path, (1..=4).map(|_| png(60, 90, 200)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let new = |r: &Rosier| {
        (r.viewer.panes[0].reading.book.as_ref()?.own_pages().len() == 4 && r.viewer.panes[0].on_screen()).then_some(())
    };
    assert!(h.wait_for(new).is_some());
    let now = gray(&mut h);
    assert!(now.abs_diff(200) < 5, "of the old book: {now}");
}

/// The small picture of a bookmarked page that was still made of the old book does not
/// take the place of the new one's.
#[gpui::test]
fn a_bookmarks_picture_of_the_old_book_comes_too_late(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("marked.cbz"));
    comic(&path, (1..=3).map(|_| png(60, 90, 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].reading.book.is_some()).then_some(()))
            .is_some()
    );
    let (open, gate) = async_channel::bounded::<()>(1);
    h.update(|r, cx| {
        probe::close_gate("page picture", gate);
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
            .toggle_bookmark(cx);
        crate::viewer::books::Books::make_bookmark_thumbs(
            &r.viewer.panes,
            &r.base.lib,
            &mut r.base.pictures,
            &r.base.record,
            0,
            cx,
        );
    });
    assert!(h.wait_for(|_| (!probe::is_closed("page picture")).then_some(())).is_some());
    comic(&path, (1..=4).map(|_| png(60, 90, 200)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let new = |r: &Rosier| {
        (r.viewer.panes[0].reading.book.as_ref()?.own_pages().len() == 4 && r.viewer.panes[0].on_screen()).then_some(())
    };
    assert!(h.wait_for(new).is_some());
    let (last, gate) = async_channel::bounded::<()>(1);
    h.update(|r, cx| {
        probe::close_gate("page picture", gate);
        crate::viewer::books::Books::make_bookmark_thumbs(
            &r.viewer.panes,
            &r.base.lib,
            &mut r.base.pictures,
            &r.base.record,
            0,
            cx,
        );
    });
    drop(open);
    h.settle();
    std::thread::sleep(Duration::from_millis(50));
    h.settle();
    drop(last);
    let gray = h
        .wait_for(|r| crate::viewer::books::Books::thumb(&r.base.pictures, &r.base.lib, &r.viewer.panes[0], 0))
        .unwrap()
        .as_bytes(0)
        .unwrap()[0];
    assert!(gray.abs_diff(200) < 5, "of the old book: {gray}");
}

/// A comic renamed in case only while its pages are listed opens all the same.
#[gpui::test]
fn a_book_renamed_in_case_as_it_is_read_opens(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (old, new) = (dir.join("Late.cbz"), dir.join("LATE.cbz"));
    comic(&old, (1..=3).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let (open, gate) = async_channel::bounded::<()>(1);
    h.update(|r, cx| {
        probe::close_gate("every book", gate);
        probe::hold_rescans(true);
        r.play_in_pane(0, i, cx);
    });
    std::fs::rename(&old, &new).unwrap();
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    let found = crate::db::sync_source_with(&mut crate::db::open(&db).unwrap(), &source, true).unwrap();
    assert_eq!(found.renamed.len(), 1);
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert!(h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading())).is_some());
    drop(open);
    assert_eq!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.own_pages().len())), Some(3));
}

/// A page read ahead is not shown as it was before it was turned in another pane.
#[gpui::test]
fn a_page_turned_while_it_is_read_ahead_shows_turned(cx: &mut TestAppContext) {
    let dir = TempDir::new("turned-ahead");
    let src = dir.0.join("Pictures");
    for k in 1..=4u8 {
        picture(&src.join(format!("0{k}.png")), 60, 90, k);
    }
    let mut h = Harness::open_in(cx, dir, vec![src.join("01.png")]);
    assert!(h.wait_frame(0));
    // The other pane shows its pictures one at a time, where they can be turned.
    let next = h.read(|r| r.viewer.panes[0].items[1]);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, next, cx);
    });
    assert!(h.wait_frame(1));
    let (open, gate) = async_channel::bounded::<()>(1);
    h.update(|r, cx| {
        probe::close_gate("prefetch pages", gate);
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
            .set_layout(Some(rosier_media::book::Layout { spread: false, ..Default::default() }), cx);
    });
    // Decoded as it was, and held before it is taken in.
    assert!(h.wait_for(|_| (probe::at_gate("prefetch pages").0 > 0).then_some(())).is_some());
    h.update(|r, cx| r.marker().turn(1, 1, cx));
    assert!(h.wait_for(|r| (r.viewer.panes[1].view.full == (90, 60)).then_some(())).is_some());
    drop(open);
    h.settle();
    std::thread::sleep(Duration::from_millis(50));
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
            .advance(Step::by_hand(1), cx);
    });
    let shown = h.wait_for(|r| {
        (r.viewer.panes[0].pos == 1 && r.viewer.panes[0].on_screen()).then(|| r.viewer.panes[0].view.full)
    });
    assert_eq!(shown, Some((90, 60)));
}

/// Stars given to a pair of pictures whose first cannot be read go to none. They
/// went to the one not seen.
#[gpui::test]
fn a_picture_that_cannot_be_read_takes_no_stars_in_a_pair(cx: &mut TestAppContext) {
    let dir = TempDir::new("broken-pair");
    let src = dir.0.join("Pictures");
    for k in 2..=4u8 {
        picture(&src.join(format!("0{k}.png")), 60, 90, k);
    }
    std::fs::write(src.join("01.png"), b"not a picture").unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src.join("02.png")]);
    assert!(h.wait_frame(0));
    let two = rosier_media::book::Layout { spread: true, cover: false, ..Default::default() };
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
            .set_layout(Some(two), cx);
    });
    let shows = |h: &mut Harness| assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    shows(&mut h);
    assert_eq!(h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].view.full)), (0, (60, 90)), "the second alone");
    h.keys("ctrl-5");
    assert!(h.read(|r| r.base.lib.entries().numbers().all(|i| r.base.lib.rating(i) == 0)));
    // A slideshow goes on from it to the pair after it, which is whole.
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.play_mut().toggle_slideshow();
        p.state_mut().play.paused = false;
        let wait = 2 * p.play.interval;
        p.state_mut().play.shown_at -= wait;
        r.tick(cx);
        r.viewer.panes[0].state_mut().play.paused = true;
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 2);
    shows(&mut h);
    h.keys("ctrl-5");
    assert_eq!(h.read(|r| r.base.lib.entries().numbers().filter(|&i| r.base.lib.rating(i) == 5).count()), 1);
}

/// Shift+B on the cover moves the pairs of a column by a page, as it does side by
/// side.
#[gpui::test]
fn shift_b_moves_the_pairs_of_a_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/vol.cbz");
    comic(&path, (0..5).map(|k| png(60, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let column = rosier_media::book::Layout { spread: true, rtl: false, vertical: true, cover: true };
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
            .set_layout(Some(column), cx);
    });
    let rows = |h: &mut Harness| h.read(|r| column.rows_in(5, &r.viewer.panes[0].pages(&r.base.lib).alone()).to_vec());
    assert_eq!(rows(&mut h), [0, 1, 3]);
    h.keys("shift-b");
    assert_eq!(rows(&mut h), [0, 1, 2, 4]);
}

/// A short last picture below a book in a column stays on screen when it is
/// stepped to. The column went back to its end, which has the book at the top, and
/// opened that again.
#[gpui::test]
fn a_short_last_picture_below_a_book_can_be_reached(cx: &mut TestAppContext) {
    let dir = TempDir::new("short-last");
    let src = dir.0.join("Pictures");
    comic(&src.join("1.cbz"), (0..2).map(|k| png(36, 52, k * 20)));
    picture(&src.join("2.png"), 300, 60, 9);
    let mut h = Harness::open_in(cx, dir, vec![src.join("2.png")]);
    assert!(h.wait_frame(0));
    let column = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(column), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.aspects.is_empty()).then_some(())).is_some());
    let last = h.read(|r| r.viewer.panes[0].items.last().copied());
    h.keys("pageup");
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    h.settle();
    // From the book's last page.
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
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.book.is_none())), (last, true));
    // Also as the column gets narrower.
    h.keys("ctrl--");
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.book.is_none())), (last, true));
}

/// Back from a skipped page that is looked at goes to the last page of the book
/// before.
#[gpui::test]
fn back_from_a_skipped_page_goes_to_the_end_of_the_book_before(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/two");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("1.cbz"), (0..10).map(|k| png(60, 90, k * 9)));
    comic(&dir.join("2.cbz"), (0..4).map(|k| png(60, 90, k * 9)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let dir = dir.canonicalize().unwrap();
    let two = h.wait_for(|r| r.base.lib.find(&dir.join("2.cbz"))).unwrap();
    let one = h.read(|r| r.base.lib.find(&dir.join("1.cbz"))).unwrap();
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
    let on = |h: &mut Harness, i: EntryIx| {
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == i).then_some(())).is_some()
    };
    for i in [one, two] {
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(on(&mut h, nr(i.row())));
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
                .set_layout(Some(single), cx);
        });
    }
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
            .toggle_skip(0, cx);
    });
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
            .go_to_place(0, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "1 / 4");
    h.keys("left");
    assert!(on(&mut h, nr(one.row())));
    assert_eq!(h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), "10 / 10");
}

/// Favorites read as pages in a random order keep that order, and the way back to
/// theirs, when one is added.
#[gpui::test]
fn favorites_in_a_random_order_keep_it_when_one_is_added(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pictures: Vec<EntryIx> = h.read(|r| {
        r.browser
            .tiles
            .shown()
            .iter()
            .copied()
            .filter(|&i| r.base.lib.entries()[i].kind == rosier_media::media::Kind::Image)
            .take(4)
            .collect()
    });
    h.update(|r, cx| {
        pictures[..3].iter().for_each(|&i| r.marker().toggle_favorite(On::test(), i, cx));
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
        r.play_in_pane(0, pictures[0], cx);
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
            .set_layout(Some(COLUMN), cx);
    });
    h.settle();
    h.update(|r, cx| {
        while !r.viewer.panes[0].shuffled() {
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
                .cycle_play_order(cx);
        }
    });
    h.settle();
    let before = h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].unshuffled.clone()));
    assert!(before.1.is_some() && h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)));
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), pictures[3], cx));
    h.settle();
    let and = |mut v: Vec<EntryIx>| {
        v.push(pictures[3]);
        v
    };
    assert!(h.read(|r| r.viewer.panes.in_column(&r.base.lib, 0)), "still a column");
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), and(before.0));
    assert_eq!(h.read(|r| r.viewer.panes[0].unshuffled.clone()), before.1.map(and));
}

/// The pages of a book are in black and white together, and the next book has its colors.
#[gpui::test]
fn a_whole_book_is_gray(cx: &mut TestAppContext) {
    let (mut h, a, b) = two_comics(cx);
    let open = |h: &mut Harness, i: EntryIx| {
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(h.wait_frame(0));
    };
    open(&mut h, a);
    h.update(|r, cx| r.viewer.toggle_gray(&r.base.lib, 0, cx));
    // Read from the right, the next page is on the left.
    h.keys("left");
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].reading.page > 0).then_some(())).is_some()
    );
    assert!(h.read(|r| r.viewer.panes[0].screen.draws_gray()));
    open(&mut h, b);
    assert!(h.read(|r| !r.viewer.panes[0].screen.draws_gray()));
    // In vertical scroll the pages are drawn one by one.
    h.update(|r, cx| r.viewer.toggle_gray(&r.base.lib, 0, cx));
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    let pages = |r: &Rosier| {
        let (pages, column) = r.viewer.pane_layers(&r.base.lib, &r.base.settings, 0, 800.0, 600.0);
        (column && !pages.is_empty()).then(|| pages.iter().map(|l| l.gray).collect::<Vec<_>>())
    };
    assert!(h.wait_for(pages).unwrap().iter().all(|g| *g));
    h.update(|r, cx| r.viewer.toggle_gray(&r.base.lib, 0, cx));
    assert!(h.wait_for(pages).unwrap().iter().all(|g| !*g));
}

/// A folder read as pages is gray as one. The picture shown stays so when it is no longer
/// read as pages, and when it is turned.
#[gpui::test]
fn a_folder_of_pages_is_gray(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let there = |r: &Rosier| r.viewer.panes[0].on_screen().then_some(());
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(spread), cx);
    });
    assert!(h.wait_for(there).is_some());
    h.update(|r, cx| r.viewer.toggle_gray(&r.base.lib, 0, cx));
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
    assert!(h.wait_for(there).is_some());
    assert!(h.read(|r| r.viewer.panes[0].screen.draws_gray()));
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
            .set_layout(None, cx);
    });
    assert!(h.wait_for(there).is_some());
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    assert!(h.wait_for(there).is_some());
    assert!(h.read(|r| r.viewer.panes[0].screen.draws_gray() && r.viewer.panes[0].reading.layout.is_none()));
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
    assert!(h.wait_for(there).is_some());
    assert!(h.read(|r| !r.viewer.panes[0].screen.draws_gray()));
}

/// The page after a skipped one comes nearer in vertical scroll, and is read, wherever the column
/// stands.
#[gpui::test]
fn a_page_that_moves_up_for_a_skipped_one_is_read(cx: &mut TestAppContext) {
    let dir = TempDir::new("skip-in-column");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    comic(&src.join("a.cbz"), (0..12).map(|k| png(60, 90, k * 20)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (!r.base.lib.entries().is_empty() && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.play_in_pane(0, nr(0), cx));
    assert!(h.wait_frame(0));
    let column = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(column), cx);
    });
    let read = |r: &Rosier| {
        let wanted = r.viewer.panes[0].pages(&r.base.lib).column().wanted(&r.base.settings)?;
        let there = |path: &Path| r.viewer.panes[0].reading.column.pages.iter().any(|page| page.path == path);
        wanted.iter().all(|(e, _)| there(&e.path)).then_some(())
    };
    for k in 0..6 {
        assert!(h.wait_for(read).is_some());
        h.update(|r, cx| {
            let tall = r.viewer.panes[0].view.rect.3;
            r.viewer
                .strip_of(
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
                .scroll(tall / 4.0, cx);
        });
        assert!(h.wait_for(read).is_some());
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
                .toggle_skip(4 + k, cx);
        });
        assert!(h.wait_for(read).is_some(), "after {k} quarters");
    }
}

/// A slideshow that ends with a book stops on its last page, also when a page of it is
/// skipped, and the book is read through.
#[gpui::test]
fn a_slideshow_ends_on_the_last_page_of_a_book_with_one_skipped(cx: &mut TestAppContext) {
    let dir = TempDir::new("stop-at-last-page");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    picture(&src.join("a.png"), 40, 60, 9);
    comic(&src.join("b.cbz"), (0..5).map(|k| png(40, 60, k * 40)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.play_in_pane(0, nr(1), cx));
    assert!(h.wait_frame(0));
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(single), cx);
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
            .toggle_skip(1, cx);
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
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.orig_page(r.viewer.panes[0].reading.page)), 4);
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::InOrder;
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
            .advance(Step::AUTO, cx);
    });
    let last = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        (p.reading.book.is_some() && p.reading.resumed && p.on_screen())
            .then(|| (p.play.paused, p.reading.orig_page(p.reading.page)))
    };
    assert_eq!(h.wait_for(last), Some((true, 4)));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(nr(1))), None);
}
