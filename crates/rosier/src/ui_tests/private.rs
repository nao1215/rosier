//! Private mode, which leaves nothing behind.

use super::*;
use crate::entries::nr;

/// A picture opened in private mode and written over after the mode ended is
/// still the one opened in private when it is shown again, and stays out of the
/// session. The reload took the mode as it was then.
#[gpui::test]
fn regression_picture_reloaded_after_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = root.join("trip/img_2.jpg");
    let first = h.read(|r| r.base.lib.find(&path).unwrap());
    h.keys("ctrl-shift-n");
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(
            |r| (r.viewer.panes[0].view.full == (77, 55) && r.viewer.panes[0].screen.frame.is_some()).then_some(())
        )
        .is_some()
    );
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture opened in private is not recorded");
}

/// A picture opened in private mode and turned once private mode is off (the
/// turn shows it again) is still the one opened in private and stays out of the
/// session.
///
/// Crop margins and other view changes reload the same way.
#[gpui::test]
fn a_picture_opened_in_private_and_turned_after_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let first = h.read(|r| r.base.lib.find(&root.join("trip/img_2.jpg")).unwrap());
    h.keys("ctrl-shift-n");
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture opened in private is not recorded");
    h.update(|r, cx| r.marker().turn(0, 3, cx));
}

/// A picture scrolled to in private mode stays out of the session once the mode
/// ends, in a folder read in vertical scroll that was opened in public.
/// Scrolling moved the pane on without noting the mode.
#[gpui::test]
fn regression_picture_scrolled_to_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    h.keys("right enter");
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
    assert!(h.wait_for(|r| r.viewer.panes.in_column(&r.base.lib, 0).then_some(())).is_some(), "a column of pictures");
    let start = h.read(|r| r.viewer.panes[0].current());
    h.keys("ctrl-shift-n");
    for _ in 0..400 {
        if h.read(|r| r.viewer.panes[0].current()) != start {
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
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), start, "scrolled to another picture");
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture reached in private is not recorded");
}

/// A folder dropped in private mode is marked in the database before
/// rosier quits, so a crash cannot leave it in the library for good.
#[gpui::test]
fn a_folder_dropped_in_private_mode_is_marked_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    picture(&secret.join("a.png"), 8, 8, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let root = h.read(|r| r.base.lib.sources()[1].path.clone());
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let conn = crate::db::open(&db).unwrap();
    // What the next start does after a crash.
    crate::db::forget_private_sources(&conn).unwrap();
    assert!(crate::db::sources(&conn).unwrap().iter().all(|s| s.path != root), "forgotten");
}

/// In private mode the tile shows the count, but the library keeps no
/// record of the books looked at.
#[gpui::test]
fn a_book_counted_in_private_mode_is_not_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.toggle_private(cx));
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("private.cbz");
    rosier_media::book::tests::zip_of(&path, &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert_eq!(h.wait_for(|r| r.base.lib.find(&path).and_then(|i| r.base.lib.duration(i))), Some(2.0));
    let (db_path, id) = h.read(|r| {
        (r.base.home.db().to_path_buf(), r.base.lib.find(&path).map(|i| r.base.lib.entries()[i].id).unwrap())
    });
    let kept = crate::db::watch(&crate::db::open(&db_path).unwrap()).unwrap();
    assert_eq!(kept.get(&id).and_then(|w| w.duration), None);
}

/// A book opened in private mode, and its view changed (B) once private
/// mode is off, is still the one opened in private and stays out of the
/// session.
#[gpui::test]
fn a_book_opened_in_private_keeps_out_of_the_session_when_its_view_changes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=6).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    rosier_media::book::tests::zip_of(&dir.join("a.cbz"), &files);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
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
            .toggle(cx);
    });
    assert!(h.read(|r| r.session().panes[0].is_none()), "the book opened in private is not recorded");
}

/// Private mode (Ctrl+Shift+N) keeps no history. The page a book is read to is
/// not noted and the session is not written. Out of it, both are again.
#[gpui::test]
fn private_mode_keeps_no_history(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=12).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    rosier_media::book::tests::zip_of(&dir.join("a.cbz"), &files);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    let session = h.read(|r| r.base.home.session());
    h.keys("ctrl-shift-n");
    assert!(h.read(|r| r.base.record.private().on()));
    let _ = std::fs::remove_file(&session);
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.keys("left");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_video_places();
        r.save_session();
    });
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None, "no page noted");
    assert!(!session.exists(), "no session written");
    // Out of it: the page is noted again, and the session written.
    h.keys("ctrl-shift-n");
    h.keys("left");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_session();
    });
    assert!(h.read(|r| r.base.lib.resume_page(a)).is_some());
    assert!(session.exists());
}

/// A folder looked at in private mode is not where the next start opens. The
/// session keeps the list that was open when the mode came on, until the list
/// is changed with the mode off.
#[gpui::test]
fn a_folder_seen_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip")), cx));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    assert_eq!(h.read(|r| r.session().scope), Scope::All, "the list from before");
    // In and out again without changing list: still not the folder.
    h.keys("ctrl-shift-n");
    h.keys("ctrl-shift-n");
    assert_eq!(h.read(|r| r.session().scope), Scope::All);
    // Chosen in public, it is kept.
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::Folder(src.join("trip")), cx));
    assert_eq!(h.read(|r| r.session().scope), Scope::Folder(src.join("trip")));
}

/// What a pane opened in private mode stays out of the record after the mode
/// ends. Back in the library, turning it off writes no session with that book,
/// and turning it on again notes no page of it.
#[gpui::test]
fn a_pane_opened_in_private_mode_stays_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let page = png(60, 90, 80);
    let names: Vec<String> = (1..=12).map(|k| format!("{k:02}.png")).collect();
    let files: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), page.as_slice())).collect();
    rosier_media::book::tests::zip_of(&dir.join("secret.cbz"), &files);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("secret.cbz").canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().is_some_and(|b| b.entry == a).then_some(())).is_some()
    );
    h.keys("left");
    h.keys("left");
    h.keys("escape");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.tick(cx);
        r.save_session();
    });
    let session = h.read(|r| r.base.home.session());
    let text = std::fs::read_to_string(&session).unwrap_or_default();
    assert!(!text.contains("secret.cbz"), "{text}");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), None);
}

/// Pages of a folder opened in private mode, shown again when the play
/// order changes after the mode ended, stay out of the session, whether
/// the order was changed in that pane or came from another in sync.
#[gpui::test]
fn a_folder_opened_in_private_and_shuffled_after_stays_out_of_the_session(cx: &mut TestAppContext) {
    for sync in [false, true] {
        let mut h = Harness::open(cx, true);
        h.keys("right enter 2");
        h.update(|r, cx| {
            let i = r.viewer.panes[0].current().unwrap();
            r.play_in_pane(1, i, cx);
        });
        h.keys("ctrl-shift-n");
        h.update(|r, cx| {
            let i = r.viewer.panes[1].current().unwrap();
            r.play_in_pane(1, i, cx);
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
                .toggle(cx);
        });
        h.keys("ctrl-shift-n");
        assert!(h.read(|r| !r.base.record.private().on()
            && r.viewer.panes[1].reading.layout.is_some()
            && r.viewer.panes[1].reading.book.is_none()));
        assert!(h.read(|r| r.session().panes[1].is_none()));
        let ix = if sync {
            h.keys("e");
            0
        } else {
            1
        };
        h.update(|r, cx| {
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, ix);
            while !r.viewer.panes[ix].shuffled() {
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
                        ix,
                    )
                    .cycle_play_order(cx);
            }
        });
        h.settle();
        assert!(h.read(|r| r.viewer.panes[1].shuffled()), "sync {sync}");
        assert!(h.read(|r| r.session().panes[1].is_none()), "not recorded, sync {sync}");
    }
}

/// A pane that was opened in private mode stays out of the session after it
/// was away, and one that was not stays in it. A slideshow goes on.
#[gpui::test]
fn panes_come_back_private_and_playing_as_they_were(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.update(|r, cx| {
        let i = r.viewer.panes[3].current().unwrap();
        r.viewer.panes[1].state_mut().play.slideshow = true;
        r.toggle_private(cx);
        r.play_in_pane(3, i, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    h.keys("1 4");
    let state = |r: &Rosier| r.viewer.panes.iter().map(|p| (p.opened_private, p.play.slideshow)).collect::<Vec<_>>();
    let want = [(false, false), (false, true), (false, false), (true, false)];
    assert_eq!(h.read(state), want, "in private mode");
    h.update(|r, cx| r.toggle_private(cx));
    h.keys("1 4");
    assert_eq!(h.read(state), want);
    assert_eq!(
        h.read(|r| r.session().panes.iter().map(Option::is_some).collect::<Vec<_>>()),
        [true, true, true, false]
    );
}

#[gpui::test]
fn regression_folder_of_a_picture_dropped_in_private_mode_is_forgotten(cx: &mut TestAppContext) {
    // Private mode keeps no history, but a picture dropped from outside the
    // library put its folder in the library for good: the next start
    // listed it, with everything else in it.
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.toggle_private(cx));
    let elsewhere = h._dir.0.join("Downloads/new.png");
    picture(&elsewhere, 20, 20, 1);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&elsewhere),
            None,
            cx,
        );
    });
    let played = h.wait_for(|r| {
        let cur = r.viewer.panes[r.viewer.panes.focused()].current();
        cur.and_then(|i| r.base.lib.path(i)).filter(|p| p.ends_with("new.png")).map(|_| ())
    });
    assert!(played.is_some(), "the dropped picture plays");
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 1, "its folder stays out of the library");
    let mut h = h.restart(cx);
    h.settle();
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 1, "and out after a restart");
}

/// A folder dropped in private mode, then removed and added again outside
/// it, is the library's for good, and quitting does not take it away.
#[gpui::test]
fn a_private_drop_added_again_in_public_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 20, 20, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.toggle_private(cx));
    let id = h.read(|r| r.base.lib.sources().iter().find(|s| s.path.ends_with("Elsewhere")).unwrap().id);
    h.update(|r, cx| r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx));
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 1 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let mut h = h.restart(cx);
    h.settle();
    assert_eq!(h.read(|r| r.base.lib.sources().len()), 2, "the folder added in public stays");
}

/// "Add folder" on a folder inside one added in private mode makes that one the
/// library's. It stays after a restart with its stars and bookmarks, and the
/// rest of the private folder goes.
#[gpui::test]
fn a_folder_added_inside_a_private_one_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    picture(&secret.join("a.png"), 20, 20, 1);
    picture(&secret.join("Keep/b.png"), 20, 20, 1);
    rosier_media::book::tests::zip_of(&secret.join("Keep/c.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    rosier_media::book::tests::zip_of(&secret.join("d.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let secret = secret.canonicalize().unwrap();
    let (photo, book) = (secret.join("Keep/b.png"), secret.join("Keep/c.cbz"));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.folders_picked(vec![secret.join("Keep")], r.base.record.private().origin(), cx));
    h.settle();
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, i, 5, cx);
        r.base.save(crate::library::Mark::Bookmarks(book.clone(), vec![(1, true)]));
        r.base.save(crate::library::Mark::Bookmarks(secret.join("d.cbz"), vec![(1, true)]));
    });
    assert!(h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &secret.join("a.png"))
        && !r.base.record.private().in_private_source(&r.base.lib, &photo)));
    let mut h = h.restart(cx);
    let i = h
        .wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading()))
        .expect("the folder added stays");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 5);
    assert!(h.read(|r| r.base.lib.find(&secret.join("a.png")).is_none()), "the rest is forgotten");
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let marked: Vec<_> = crate::db::bookmarks(&conn).unwrap().into_keys().collect();
    assert_eq!(marked, vec![book]);
}

/// A folder dropped in private mode that holds a library folder is shown, but
/// the library does not grow to it, now or after a restart.
#[gpui::test]
fn a_private_drop_of_a_folder_above_the_library_adds_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let parent = h._dir.0.clone();
    picture(&parent.join("Work/w.png"), 20, 20, 1);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&parent),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let sources = h.read(|r| r.base.lib.sources().iter().map(|s| s.path.clone()).collect::<Vec<_>>());
    assert_eq!(sources.len(), 1);
    assert!(sources[0].ends_with("Pictures"), "the library keeps its own folder: {sources:?}");
    let mut h = h.restart(cx);
    h.settle();
    assert!(h.read(|r| r.base.lib.sources()[0].path.ends_with("Pictures")));
    assert!(h.read(|r| r.base.lib.find(&parent.join("Work/w.png").canonicalize().unwrap()).is_none()));
}

/// A folder dropped in private mode stays listed after the mode, but its
/// thumbnails stay off the disk then too, as it is forgotten on quit.
#[gpui::test]
fn a_private_folder_leaves_no_thumbnails_after_the_mode(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("elsewhere");
    picture(&dir.join("secret.png"), 40, 30, 3);
    picture(&dir.join("sub/other.png"), 40, 30, 4);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&dir),
            None,
            cx,
        );
    });
    let dir = dir.canonicalize().unwrap();
    let i = h.wait_for(|r| r.base.lib.find(&dir.join("secret.png")));
    assert!(i.is_some());
    h.keys("ctrl-shift-n");
    h.keys("escape");
    assert!(!h.read(|r| r.base.record.private().on()));
    let old = h.read(|r| r.base.pictures.grid().side());
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(dir.clone()), cx);
        // Made again, at a size of their own.
        r.base.pictures.grid_mut().set_side(old + 7);
    });
    let made = |r: &Rosier| {
        let i = r.base.lib.find(&dir.join("secret.png"))?;
        r.base.pictures.grid().get(i).is_some().then(|| r.base.lib.entries()[i].clone())
    };
    let entry = h.wait_for(made).expect("its tile is made");
    let side = h.read(|r| r.base.pictures.grid().side());
    assert!(crate::thumb::cached(&entry, side).is_none() && crate::thumb::cached(&entry, old + 7).is_none());
    // One of the library's own is kept on disk.
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    let own = h.wait_for(|r| {
        let i = r.base.lib.entries().numbers().find(|&i| r.base.lib.path(i).unwrap().ends_with("img_1.jpg"))?;
        r.base.pictures.grid().get(i).is_some().then(|| r.base.lib.entries()[i].clone())
    });
    let side = h.read(|r| r.base.pictures.grid().side());
    assert!(crate::thumb::cached(&own.unwrap(), side).is_some());
    // The folder around it added for good takes it in.
    let around = dir.parent().unwrap().to_path_buf();
    assert!(h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &entry.path)));
    h.update(|r, cx| r.folders_picked(vec![around], r.base.record.private().origin(), cx));
    assert!(!h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &entry.path)), "the library's own now");
}

/// A bookmark made just before quitting goes with the folder dropped in private
/// mode. It is kept by path, and one saved after the folder was forgotten
/// stayed.
#[gpui::test]
fn a_bookmark_made_as_rosier_quits_goes_with_the_private_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    std::fs::create_dir_all(&secret).unwrap();
    rosier_media::book::tests::zip_of(&secret.join("a.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let book = secret.canonicalize().unwrap().join("a.cbz");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.keys("ctrl-shift-n");
    h.update(|r, _| {
        r.base.save(crate::library::Mark::Bookmarks(book.clone(), vec![(1, true)]));
        r.base.record.forget_private_sources();
    });
    let mut h = h.restart(cx);
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    assert!(crate::db::bookmarks(&conn).unwrap().is_empty());
    assert!(crate::db::sources(&conn).unwrap().iter().all(|s| !book.starts_with(&s.path)));
}

/// A comic bookmarked before its folder was taken out of the library keeps the bookmark when the
/// folder is looked at in private mode. What was marked in that mode goes.
#[gpui::test]
fn private_mode_leaves_older_bookmarks(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let out = h._dir.0.join("Comics");
    std::fs::create_dir_all(&out).unwrap();
    rosier_media::book::tests::zip_of(&out.join("a.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let book = out.canonicalize().unwrap().join("a.cbz");
    h.update(|r, cx| r.folders_picked(vec![out.clone()], r.base.record.private().origin(), cx));
    assert!(h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.update(|r, _| r.base.save(crate::library::Mark::Bookmarks(book.clone(), vec![(1, true)])));
    h.settle();
    h.update(|r, cx| {
        let id = r.base.lib.sources().iter().find(|s| book.starts_with(&s.path)).unwrap().id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.find(&book).is_none()).then_some(())).is_some());
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&out),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.update(|r, _| {
        r.base.save(crate::library::Mark::Bookmarks(book.clone(), vec![(0, true)]));
        r.base.record.forget_private_sources();
    });
    let mut h = h.restart(cx);
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    assert!(crate::db::sources(&conn).unwrap().iter().all(|s| !book.starts_with(&s.path)));
    let kept = crate::db::bookmarks(&conn).unwrap();
    assert_eq!(kept.get(&book), Some(&[1].into_iter().collect()));
}

/// A mark made just before a private folder is taken out by hand goes with it.
/// Saved after the folder went, it stayed in the database for good, as nothing
/// tells any more that the folder was private.
#[gpui::test(iterations = 5)]
fn a_mark_made_just_before_a_private_folder_goes_is_gone_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    std::fs::create_dir_all(&secret).unwrap();
    rosier_media::book::tests::zip_of(&secret.join("a.cbz"), &[("01.pgm", PAGE), ("02.pgm", PAGE)]);
    let book = secret.canonicalize().unwrap().join("a.cbz");
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    h.update(|r, cx| {
        for page in 0..40 {
            r.base.save(crate::library::Mark::Bookmarks(book.clone(), vec![(page, true)]));
        }
        r.base.save(crate::library::Mark::Crop(book.clone(), true));
        let id = r.base.lib.sources().iter().find(|s| book.starts_with(&s.path)).unwrap().id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(h.wait_for(|r| r.base.lib.find(&book).is_none().then_some(())).is_some());
    h.settle();
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    assert!(crate::db::bookmarks(&conn).unwrap().is_empty());
    assert!(crate::db::crops(&conn).unwrap().is_empty());
}

/// A folder picked with "Add folder" in private mode goes with it, as one dropped then does
/// (decided 2027-01-01). One around a library folder is not added, so the stars given
/// there stay.
#[gpui::test]
fn a_folder_picked_in_private_mode_goes_with_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
    let library = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (parent, secret) = (library.parent().unwrap().to_path_buf(), h._dir.0.join("secret"));
    picture(&secret.join("a.png"), 8, 8, 1);
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.folders_picked(vec![parent.clone(), secret.clone()], r.base.record.private().origin(), cx);
    });
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.sources().len() == 2).then_some(())).is_some());
    let secret = rosier_media::media::canonical_or_original(&secret);
    assert!(h.read(|r| r.base.lib.sources().iter().all(|s| s.path != parent)), "the library's parent is not added");
    assert!(h.read(|r| r.base.record.private().files().added().contains(&secret)), "the new one is private");
    let db = h.read(|r| r.base.home.db().to_path_buf());
    // What a next start does.
    let c = crate::db::open(&db).unwrap();
    crate::db::forget_private_sources(&c).unwrap();
    assert!(crate::db::sources(&c).unwrap().iter().all(|s| s.path != secret), "forgotten");
    drop(c);
    let mut h = h.restart(cx);
    let i = h
        .wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading()))
        .expect("the photo is still there");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 5);
    assert_eq!(h.read(|r| r.base.lib.sources().iter().map(|s| s.path.clone()).collect::<Vec<_>>()), [library]);
}

/// A folder dropped outside private mode is the library's, also when private mode came on while
/// the disk was still asked what it holds.
#[gpui::test]
fn a_folder_dropped_before_private_mode_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let other = h._dir.0.join("other");
    picture(&other.join("a.png"), 8, 8, 1);
    let (open, gate) = async_channel::bounded(1);
    probe::close_gate("drop", gate);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&other),
            None,
            cx,
        );
    });
    h.update(|r, cx| r.toggle_private(cx));
    open.try_send(()).unwrap();
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let other = rosier_media::media::canonical_or_original(&other);
    assert!(h.read(|r| !r.base.record.private().files().added().contains(&other)), "not private mode's");
}

/// A folder another rosier on the same library shows in private mode is not
/// listed here, at the start or after a rescan.
#[gpui::test]
fn a_folder_private_in_another_rosier_is_not_shown(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("Secret");
    picture(&secret.join("s.png"), 20, 20, 1);
    let file = secret.canonicalize().unwrap().join("s.png");
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let mut c = crate::db::open(&db).unwrap();
    crate::db::add_source_in(&c, &secret, true).unwrap();
    let src = crate::db::sources(&c).unwrap().into_iter().find(|s| file.starts_with(&s.path)).unwrap();
    crate::db::sync_source(&mut c, &src).unwrap();
    let new = h.read(|r| r.base.lib.sources()[0].path.join("trip/new.jpg"));
    picture(&new, 20, 20, 2);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&new)).is_some());
    let seen = |r: &Rosier| (r.base.lib.sources().len(), r.base.lib.find(&file).is_some());
    assert_eq!(h.read(seen), (1, false), "after a rescan");
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.find(&new).is_some()).then_some(())).is_some());
    assert_eq!(h.read(seen), (1, false), "at the start");
    // Added here outside private mode, it is the library's.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| r.base.lib.find(&file)).is_some());
}

/// The bookmarks of a book opened in private mode are drawn in its menu and
/// leave no picture in the cache.
#[gpui::test]
fn bookmarks_made_in_private_mode_leave_no_thumbnail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("private-marks.cbz"));
    let page = {
        let b = rosier_media::pixels::Bgra { width: 40, height: 60, pixels: vec![90; 40 * 60 * 4] };
        rosier_media::turbo::encode(&b, 90).unwrap()
    };
    rosier_media::book::tests::zip_of(&path, &[("0.jpg", &page), ("1.jpg", &page)]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.open(i, cx);
    });
    assert!(h.wait_frame(0));
    let marks = std::collections::BTreeSet::from([0]);
    h.update(|r, cx| {
        r.base.lib.bookmarks_mut().set(&path, Some(marks.into_iter().collect()));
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
        h.wait_for(|r| r.base.pictures.menu_pages().values().any(Option::is_some).then_some(())).is_some(),
        "it is drawn"
    );
    let entry =
        h.read(|r| rosier_media::book::page_entry(&r.base.lib.entries()[r.base.lib.find(&path).unwrap()], "0.jpg"));
    assert!(crate::thumb::cached(&entry, 96).is_none(), "and not kept");
}

/// A motion photo opened in private mode leaves no copy of its video in the
/// cache.
#[gpui::test]
fn a_motion_photo_opened_in_private_mode_leaves_no_video(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let mp4 = std::fs::read(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4")).unwrap();
    let path = h.read(|r| r.base.lib.sources()[0].path.join("PXL_private.MP.jpg"));
    std::fs::write(&path, rosier_media::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.open(i, cx);
    });
    assert!(h.wait_frame(0));
    h.settle();
    let clip = rosier_media::motion::find(&path).unwrap();
    assert_eq!(
        rosier_media::motion::playable(&path, &clip, &crate::dirs::motion_clips(), false),
        None,
        "no copy was made"
    );
    rosier_media::motion::playable(&path, &clip, &crate::dirs::motion_clips(), true)
        .expect("one is made outside private mode");
}

/// A picture zoomed to in private mode stays out of the session, as one
/// scrolled to does. Made narrower, the column brings the one above in at the
/// top.
#[gpui::test]
fn a_picture_zoomed_to_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    h.update(|r, cx| r.set_scope(Scope::Folder(root.join("trip")), cx));
    h.keys("right enter");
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
    h.update(|r, cx| {
        r.viewer.panes[0].put_at_top(2, 0.0);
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
            .reload(cx);
    });
    assert!(h.wait_frame(0));
    let start = h.read(|r| r.viewer.panes[0].current());
    assert!(h.read(|r| r.session().panes[0].is_some()));
    h.keys("ctrl-shift-n");
    for _ in 0..4 {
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
    }
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), start, "another picture is at the top");
    h.keys("ctrl-shift-n");
    assert!(h.read(|r| r.session().panes[0].is_none()), "the picture reached in private is not recorded");
}

/// A folder dropped in private mode is forgotten when rosier quits. What was
/// opened from it once the mode was off, and the list on it, are not in the
/// session either.
#[gpui::test]
fn a_folder_dropped_in_private_mode_is_never_in_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let secret = h._dir.0.join("secret");
    picture(&secret.join("a.png"), 8, 8, 1);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    open_named(&mut h, "secret/a.png");
    let kept = h.read(|r| r.session());
    assert!(kept.panes[0].is_none());
    assert!(!kept.to_text().contains("secret"));
    let dir = h.close();
    let written = std::fs::read_to_string(crate::home::Home::at(dir.0.join("data/rosier.db")).session()).unwrap();
    assert!(!written.contains("secret"), "{written}");
}

/// The picture on screen goes in private mode and the next one takes its place.
/// That one was seen in private mode only, and stays out of the session. It
/// counted as opened when the first one was.
#[gpui::test]
fn a_picture_that_took_anothers_place_in_private_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let path = root.join("trip/img_2.jpg");
    let first = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.session().panes[0].is_some()));
    h.keys("ctrl-shift-n");
    std::fs::remove_file(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&path).is_none().then_some(())).is_some());
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(!h.read(|r| r.base.record.private().on()));
    assert!(h.read(|r| r.viewer.panes[0].current().is_some() && r.session().panes[0].is_none()));
}

/// How far a book was scrolled in private mode is not kept once the mode ends,
/// for a book opened before it. Turning its pages was not kept already.
#[gpui::test]
fn a_book_scrolled_in_private_mode_keeps_its_page_from_before(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), (1..=8).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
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
    let down_to = |h: &mut Harness, page: usize| {
        for _ in 0..800 {
            if h.read(|r| r.viewer.panes[0].reading.page) >= page {
                return;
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
        panic!("page {page} not reached");
    };
    down_to(&mut h, 1);
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(1));
    h.keys("ctrl-shift-n");
    down_to(&mut h, 3);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(1), "the page reached in private is not kept");
    // Read on after it, it is.
    down_to(&mut h, 4);
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(4));
}

/// A slideshow that stops at the end after private mode was left shows the last
/// picture again. It was seen in private mode only and stays out of the session.
#[gpui::test]
fn a_slideshow_stopping_after_private_mode_records_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-shift-n right enter");
    assert!(h.wait_frame(0));
    let last = h.read(|r| r.viewer.panes[0].items.len() - 1);
    h.update(|r, cx| {
        r.viewer.panes[0].jump(last);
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
        r.viewer.panes[0].state_mut().list.order = PlayOrder::InOrder;
    });
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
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
    assert!(h.read(|r| r.viewer.panes[0].play.paused && r.viewer.panes[0].pos == last));
    assert!(h.read(|r| r.session().panes[0].is_none()));
}

/// A comic read in vertical scroll in private mode is written over by a shorter
/// one after the mode. The column moves up to stay within its end, which is not
/// the user reading it, so it stays out of the session.
#[gpui::test]
fn a_column_that_moves_by_itself_stays_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.cbz");
    comic(&path, (1..=8).map(|k| png(60, 60, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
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
    h.settle();
    h.keys("ctrl-shift-n");
    comic(&path, (1..=4).map(|k| png(60, 60, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].reading.book.as_ref().map(|b| b.len()) == Some(4)).then_some(())).is_some(),
        "its new pages"
    );
    h.settle();
    assert!(h.read(|r| r.session().panes[0].is_none()));
}

/// Part of a tall last page is scrolled in private mode and the rest after it.
/// The comic is then read through.
#[gpui::test]
fn a_page_finished_after_private_mode_is_finished(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("t.cbz"), [png(60, 90, 90), png(60, 1500, 90)].into_iter());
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
    for _ in 0..200 {
        if h.read(|r| r.viewer.panes[0].reading.page) == 1 {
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
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(1));
    h.keys("ctrl-shift-n");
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
            .scroll(200.0, cx)
    });
    h.keys("ctrl-shift-n");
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

/// A comic read in private mode is made larger after it, in vertical scroll. It
/// is at the same place and stays out of the session.
#[gpui::test]
fn a_column_made_larger_stays_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    comic(&dir.join("a.cbz"), (1..=4).map(|k| png(60, 300, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?)).unwrap();
    h.keys("ctrl-shift-n");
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
            .go_to_page(1, cx);
    });
    h.settle();
    h.keys("ctrl-shift-n");
    let before = h.read(|r| r.viewer.panes[0].reading.column.scroll);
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
    assert_ne!(h.read(|r| r.viewer.panes[0].reading.column.scroll), before);
    assert!(h.read(|r| r.session().panes[0].is_none()));
}

/// Home on the first page of a book opened in private mode leaves it out of the
/// ones opened last.
#[gpui::test]
fn home_in_a_book_opened_in_private_mode_notes_nothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("quiet.cbz"));
    comic(&path, (1..=4).map(|k| png(60, 90, k * 30)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|_| ())).is_some());
    h.keys("ctrl-shift-n home");
    assert!(h.read(|r| r.base.lib.kept.recent().all(|p| p != path)));
}

/// A folder hidden inside one another rosier shows in private mode is not listed
/// among the hidden ones here, nor is anything else of it.
#[gpui::test]
fn a_folder_hidden_in_private_mode_is_not_named_elsewhere(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("elsewhere");
    picture(&dir.join("sub/other.png"), 40, 30, 4);
    let dir = dir.canonicalize().unwrap();
    // As the other rosier leaves it in the library both have.
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let conn = crate::db::open(&db).unwrap();
    crate::db::add_source_in(&conn, &dir, true).unwrap();
    crate::db::set_excluded(&conn, &dir.join("sub"), true).unwrap();
    // The library is read again.
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, dir.join("none"), false, cx));
    h.settle();
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(h.read(|r| (r.base.lib.sources().len(), r.base.lib.excluded().to_vec())), (1, vec![]));
}

/// The log names the files that are opened, but none seen in private mode or in a folder of it.
#[gpui::test]
fn the_log_names_nothing_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let public = h.read(|r| r.base.lib.path(nr(0)).unwrap().to_path_buf());
    let name = |h: &mut Harness, path: &Path| {
        h.read(|r| crate::ingest::name_in_log(r.base.record.private(), &r.base.lib, path))
    };
    assert_eq!(name(&mut h, &public), public.display().to_string());
    let secret = h._dir.0.join("Secret");
    picture(&secret.join("a.png"), 20, 30, 1);
    let secret = secret.canonicalize().unwrap();
    h.keys("ctrl-shift-n");
    assert_eq!(name(&mut h, &public), "a private file");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.keys("ctrl-shift-n");
    assert_eq!(name(&mut h, &secret.join("a.png")), "a private file");
    assert_eq!(name(&mut h, &public), public.display().to_string());
}

/// A drive that wakes slowly may say what a folder is only once private mode is on a second time.
#[gpui::test]
fn a_folder_dropped_in_private_mode_is_not_for_the_next_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("elsewhere");
    picture(&folder.join("a.png"), 20, 20, 3);
    let sources = h.read(|r| r.base.lib.sources().len());
    h.update(|r, cx| {
        r.toggle_private(cx);
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &[folder], None, cx);
        r.toggle_private(cx);
        r.toggle_private(cx);
    });
    h.settle();
    assert!(h.wait_for(|r| (!r.base.ingest.looks_at_drops() && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(|r| r.base.lib.sources().len()), sources);
}

/// A folder dropped in private mode and dropped again after it, still listed, is the
/// library's for good, with the stars its pictures get then.
#[gpui::test]
fn a_private_drop_dropped_again_in_public_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 20, 20, 1);
    let folder = folder.canonicalize().unwrap();
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder),
            None,
            cx,
        );
    });
    let photo = folder.join("a.png");
    h.settle();
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(!h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &photo)));
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, 4, cx));
    let mut h = h.restart(cx);
    let i = h.wait_for(|r| r.base.lib.find(&photo).filter(|_| !r.base.ingest.is_reading())).expect("the folder stays");
    assert_eq!(h.read(|r| r.base.lib.rating(i)), 4);
}

/// What the library's database has, once all given to be saved is in it.
fn saved<T>(h: &mut Harness, read: impl Fn(&rusqlite::Connection) -> T) -> T {
    h.settle();
    let done = h.update(|r, _| r.base.record.saver().saved());
    h.settle();
    assert_eq!(done.try_recv(), Ok(true), "all is saved");
    read(&crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap())
}

/// Opens `file` in private mode, in the focused pane, and waits for it.
fn look_at_in_private(h: &mut Harness, file: &Path) {
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file.to_path_buf()),
            None,
            cx,
        );
    });
    let shown = h.wait_for(|r| {
        let cur = r.viewer.panes[r.viewer.panes.focused()].current();
        cur.and_then(|i| r.base.lib.path(i)).filter(|p| *p == file).map(|_| ())
    });
    assert!(shown.is_some(), "{} opens", file.display());
}

/// Adds `folder` to the library, in private mode or not, and waits for its `file`.
fn add_folder_of(h: &mut Harness, folder: &Path, file: &Path, private: bool) -> EntryIx {
    if h.read(|r| r.base.record.private().on()) != private {
        h.update(|r, cx| r.toggle_private(cx));
    }
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&folder.to_path_buf()),
            None,
            cx,
        );
    });
    let kept = |r: &Rosier| {
        let i = r.base.lib.find(file)?;
        (crate::library::kept(r.base.lib.entries()[i].id) && !r.base.ingest.is_reading()).then_some(i)
    };
    h.wait_for(kept).expect("the folder is in the library")
}

/// A picture opened in private mode from outside the library and turned there,
/// whose folder is added after that, in private mode or not. It shows as the
/// library has it, upright: the turn of a picture only looked at in private
/// mode is not for the library, nor are its stars and heart. Turned again, it
/// is saved with that turn alone.
fn a_picture_turned_in_private_is_upright_in_the_library(cx: &mut TestAppContext, added_in_private: bool) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 30, 20, 1);
    let folder = folder.canonicalize().unwrap();
    let photo = folder.join("a.png");
    look_at_in_private(&mut h, &photo);
    h.update(|r, cx| {
        let ix = r.viewer.panes.focused();
        r.marker().turn(ix, 1, cx);
        let i = r.base.lib.find(&photo).unwrap();
        r.browser.set_rating(On::test(), &mut r.base, i, 3, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
    });
    assert_eq!(rosier_media::turn::of(&photo), 1, "it shows turned while it is looked at");
    let i = add_folder_of(&mut h, &folder, &photo, added_in_private);
    assert_eq!(h.read(|r| (r.base.lib.rating(i), r.base.lib.is_favorite(i))), (0, false), "nor its stars and heart");
    let (turns, stars, hearts) = saved(&mut h, |c| {
        (crate::db::turns(c).unwrap(), crate::db::ratings(c).unwrap(), crate::db::favorites(c).unwrap())
    });
    assert_eq!(turns.get(&photo), None, "the turn made in private is not saved");
    let id = h.read(|r| r.base.lib.entries()[i].id);
    assert_eq!((stars.get(&id), hearts.contains(&id)), (None, false), "nor are the stars and the heart");
    assert_eq!(rosier_media::turn::of(&photo), 0, "the library shows it as it has it");
    h.update(|r, _| {
        let marked = r.base.lib.turn(i, 1);
        r.base.keep(marked);
    });
    let turns = saved(&mut h, |c| crate::db::turns(c).unwrap());
    assert_eq!(turns.get(&photo), Some(&1), "a quarter, not two");
    assert_eq!(rosier_media::turn::of(&photo), 1);
}

#[gpui::test]
fn a_picture_turned_in_private_is_upright_once_its_folder_is_added(cx: &mut TestAppContext) {
    a_picture_turned_in_private_is_upright_in_the_library(cx, false);
}

#[gpui::test]
fn a_picture_turned_in_private_is_upright_once_its_folder_is_added_in_private(cx: &mut TestAppContext) {
    a_picture_turned_in_private_is_upright_in_the_library(cx, true);
}

/// A book opened in private mode from outside the library, bookmarked, cropped,
/// laid out and with a page skipped there, whose folder is added after that.
/// The library has none of it, and shows the book as the database has it.
#[gpui::test]
fn a_book_marked_in_private_is_as_the_library_has_it_once_its_folder_is_added(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    std::fs::create_dir_all(&folder).unwrap();
    let page = png(60, 90, 80);
    rosier_media::book::tests::zip_of(&folder.join("c.cbz"), &[("1.png", &page), ("2.png", &page), ("3.png", &page)]);
    let folder = folder.canonicalize().unwrap();
    let book = folder.join("c.cbz");
    look_at_in_private(&mut h, &book);
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some(), "the book opens");
    let layout = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        let mut reader = r.viewer.reader_of(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            0,
        );
        reader.toggle_bookmark(cx);
        reader.crop(cx);
        reader.toggle_skip(1, cx);
        reader.set_layout(Some(layout), cx);
    });
    let marks = |r: &Rosier| {
        let i = r.base.lib.find(&book).unwrap();
        let lib = &r.base.lib;
        (lib.bookmarks_of(i).cloned(), lib.crop_of(i), lib.shifts().get(&book).cloned(), lib.kept.layout_of(&book))
    };
    let (bookmarks, crop, shift, layout_was) = h.read(marks);
    assert!(bookmarks.is_some() && crop.is_some() && shift.is_some() && layout_was.is_some(), "marked while looked at");
    add_folder_of(&mut h, &folder, &book, false);
    let kept = saved(&mut h, |c| {
        let (bookmarks, crops) = (crate::db::bookmarks(c).unwrap(), crate::db::crops(c).unwrap());
        let (shifts, layouts) = (crate::db::shifts(c).unwrap(), crate::db::layouts(c).unwrap());
        (
            bookmarks.get(&book).cloned(),
            crops.get(&book).copied(),
            shifts.get(&book).cloned(),
            layouts.get(&book).copied(),
        )
    });
    assert_eq!(kept, (None, None, None, None), "nothing marked in private is saved");
    assert_eq!(h.read(marks), (None, None, None, None), "the library shows it as it has it");
}

/// A picture marked in private mode from outside the library, then opened again outside it,
/// whose folder is added after that. What private mode gave it is not the library's.
#[gpui::test]
fn marks_of_private_mode_stay_out_after_the_picture_is_opened_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 30, 20, 1);
    let folder = folder.canonicalize().unwrap();
    let photo = folder.join("a.png");
    look_at_in_private(&mut h, &photo);
    h.update(|r, cx| {
        let i = r.base.lib.find(&photo).unwrap();
        r.browser.set_rating(On::test(), &mut r.base, i, 3, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
        r.toggle_private(cx);
    });
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&photo),
            None,
            cx,
        );
    });
    h.settle();
    let i = add_folder_of(&mut h, &folder, &photo, false);
    let id = h.read(|r| r.base.lib.entries()[i].id);
    let (stars, hearts) = saved(&mut h, |c| (crate::db::ratings(c).unwrap(), crate::db::favorites(c).unwrap()));
    assert_eq!((stars.get(&id), hearts.contains(&id)), (None, false), "not saved");
    assert_eq!(h.read(|r| (r.base.lib.rating(i), r.base.lib.is_favorite(i))), (0, false));
}

/// A picture opened in private mode from outside the library, which another rosier turns once
/// its folder is in the library there. Once this one has the folder too, the picture has that
/// turn, and turned again it is saved with both.
#[gpui::test]
fn a_turn_another_rosier_saved_stays_after_private_mode(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 30, 20, 1);
    let folder = folder.canonicalize().unwrap();
    let photo = folder.join("a.png");
    look_at_in_private(&mut h, &photo);
    // The other rosier's save.
    saved(&mut h, |c| crate::db::set_turn(c, &photo, 1).unwrap());
    let i = add_folder_of(&mut h, &folder, &photo, false);
    assert_eq!(rosier_media::turn::of(&photo), 1, "as the other rosier left it");
    h.update(|r, _| {
        let marked = r.base.lib.turn(i, 1);
        r.base.keep(marked);
    });
    let turns = saved(&mut h, |c| crate::db::turns(c).unwrap());
    assert_eq!(turns.get(&photo), Some(&2));
}

/// A picture from outside the library, turned and turned back, whose folder another rosier had
/// with the picture turned. Once this one adds the folder, the picture is as it was turned here,
/// upright, and saved so.
#[gpui::test]
fn a_picture_turned_back_before_its_folder_is_added_is_saved_upright(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 30, 20, 1);
    let folder = folder.canonicalize().unwrap();
    let photo = folder.join("a.png");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&photo),
            None,
            cx,
        );
    });
    let shown = h.wait_for(|r| r.viewer.panes[0].current().filter(|&i| r.base.lib.path(i) == Some(photo.as_path())));
    assert!(shown.is_some());
    h.update(|r, cx| {
        r.marker().turn(0, 1, cx);
        r.marker().turn(0, 3, cx);
    });
    assert_eq!(rosier_media::turn::of(&photo), 0);
    // The other rosier's save.
    saved(&mut h, |c| crate::db::set_turn(c, &photo, 1).unwrap());
    add_folder_of(&mut h, &folder, &photo, false);
    let turns = saved(&mut h, |c| crate::db::turns(c).unwrap());
    assert_eq!((turns.get(&photo).copied().unwrap_or(0), rosier_media::turn::of(&photo)), (0, 0));
}

/// Two pictures of a folder outside the library looked at in private mode, one of them starred.
/// The other is opened again outside private mode and the folder added: the starred one takes
/// nothing of private mode along either.
#[gpui::test]
fn marks_of_private_mode_stay_out_for_the_rest_of_the_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h._dir.0.join("Elsewhere");
    picture(&folder.join("a.png"), 30, 20, 1);
    picture(&folder.join("b.png"), 30, 20, 2);
    let folder = folder.canonicalize().unwrap();
    let (a, b) = (folder.join("a.png"), folder.join("b.png"));
    look_at_in_private(&mut h, &a);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&b),
            None,
            cx,
        );
    });
    let shown = h.wait_for(|r| r.base.lib.find(&b));
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, shown.unwrap(), 4, cx);
        r.toggle_private(cx);
    });
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&a),
            None,
            cx,
        );
    });
    h.settle();
    let i = add_folder_of(&mut h, &folder, &b, false);
    let id = h.read(|r| r.base.lib.entries()[i].id);
    let stars = saved(&mut h, |c| crate::db::ratings(c).unwrap());
    assert_eq!((stars.get(&id), h.read(|r| r.base.lib.rating(i))), (None, 0));
}

/// A picture of the library looked at in private mode and opened again outside it keeps the
/// turn the library has, and turned again it is saved with both.
#[gpui::test]
fn a_picture_of_the_library_opened_again_keeps_its_turn(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let photo = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let i = h.read(|r| r.base.lib.find(&photo).unwrap());
    h.update(|r, _| {
        let marked = r.base.lib.turn(i, 1);
        r.base.keep(marked);
    });
    look_at_in_private(&mut h, &photo);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&photo),
            None,
            cx,
        );
    });
    h.settle();
    assert_eq!(rosier_media::turn::of(&photo), 1);
}

/// A tag made in private mode is gone once rosier quits, so the session does not name it, though
/// it is the list chosen after the mode ended.
#[gpui::test]
fn a_tag_made_in_private_mode_stays_out_of_the_session(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let name = "zz-private-tag";
    h.keys("ctrl-shift-n");
    super::saved::press(&mut h, "side-tag-new", gpui::MouseButton::Left);
    h.cx.simulate_input(name);
    h.settle();
    h.keys("enter");
    h.settle();
    assert!(h.read(|r| r.base.lib.marks.tags().names().iter().any(|n| n == name)));
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.set_scope(Scope::Tag(Some(name.into())), cx));
    assert_ne!(h.read(|r| r.session().scope), Scope::Tag(Some(name.into())));
}

/// What takes a trace away is saved in private mode too (decided 2027-01-01). A book taken off
/// Continue watching there stays off after a restart.
#[gpui::test]
fn a_book_taken_off_continue_watching_in_private_mode_stays_off(cx: &mut TestAppContext) {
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
    h.keys("escape");
    let mut h = h.restart(cx);
    let a = h
        .wait_for(|r| r.base.lib.find(&dir.join("a.cbz").canonicalize().ok()?).filter(|_| !r.base.ingest.is_reading()))
        .unwrap();
    assert_eq!(h.read(|r| r.base.lib.continue_entries()), vec![a], "kept from before");
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.marker().drop_from_continue(a, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()), "taken off for good");
}
