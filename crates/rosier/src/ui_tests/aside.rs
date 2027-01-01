//! Panes a smaller split took away, and what comes back of them.

use super::*;
use crate::entries::nr;
use crate::library::PaneSource;
use rosier_media::mpv::TrackKind;

pub(super) fn fixture(name: &str) -> PathBuf {
    rosier_media::test_dir::from_root("tests").join(name)
}

/// A picture in pane 0, which has the focus, and a film of 30 s with its
/// tracks read in pane 1, paused at 10 s. None without libmpv.
pub(super) fn beside_a_film(cx: &mut TestAppContext) -> Option<(Harness, PathBuf)> {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return None;
    }
    let dir = TempDir::new("aside-film");
    let src = library(&dir.0);
    let film = src.join("films/film.mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::copy(fixture("fixtures/tracks.mkv"), &film).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    open_named(&mut h, "img_0.jpg");
    let film = film.canonicalize().unwrap();
    let i = h.wait_for(|r| r.base.lib.find(&film).filter(|&i| r.base.lib.duration(i).is_some())).unwrap();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
        r.viewer.panes[1].play_pause();
    });
    assert!(h.wait_frame(1));
    assert!(ticked(&mut h, |r| !r.viewer.panes[1].play.tracks.is_empty() && r.viewer.panes[1].play.time.1 > 0.0));
    h.update(|r, _| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .seek_by(10.0);
    });
    assert!(ticked(&mut h, |r| at(r).is_some_and(|t| (t - 10.0).abs() < 1.5)));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    Some((h, film))
}

/// Where the film in pane 1 is.
pub(super) fn at(r: &Rosier) -> Option<f64> {
    r.viewer.panes[1].play.video.as_ref().map(|v| v.status()).filter(|s| s.1 > 0.0).map(|s| s.0)
}

/// Waits for `f`, ticking as the app does.
pub(super) fn ticked(h: &mut Harness, f: impl Fn(&Rosier) -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        h.update(|r, cx| r.tick(cx));
        if h.read(&f) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

/// Writes another film over the one at `path`.
pub(super) fn write_over(path: &Path) {
    std::fs::copy(fixture("screens/replaced/long.webm"), path).unwrap();
}

/// The A-B loop and the tracks picked are there again with the film.
#[gpui::test]
fn a_film_comes_back_with_its_loop_and_tracks(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
    let ids = |r: &Rosier, kind| -> Vec<i64> {
        r.viewer.panes[1].play.tracks.iter().filter(|t| t.kind == kind).map(|t| t.id).collect()
    };
    let picked = |r: &Rosier| {
        [TrackKind::Audio, TrackKind::Sub]
            .map(|kind| r.viewer.panes[1].play.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id))
    };
    let before = h.read(picked);
    let audio = h.read(|r| ids(r, TrackKind::Audio)).into_iter().find(|id| Some(*id) != before[0]);
    let sub = h.read(|r| ids(r, TrackKind::Sub)).into_iter().find(|id| Some(*id) != before[1]);
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .set_track(TrackKind::Audio, audio, cx);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .set_track(TrackKind::Sub, sub, cx);
        r.viewer.panes[1].state_mut().play.ab = Some((5.0, 15.0));
        r.viewer.panes[1].play.video.as_ref().unwrap().set_ab(Some((5.0, 15.0)));
    });
    assert!(ticked(&mut h, |r| picked(r) == [audio, sub]));
    assert_ne!([audio, sub], before);
    // Twice in a row too, before the film has been read again.
    h.keys("1 2 1 2");
    assert!(ticked(&mut h, |r| at(r).is_some() && picked(r) == [audio, sub]), "{:?}", h.read(picked));
    assert_eq!(h.read(|r| r.viewer.panes[1].play.ab), Some((5.0, 15.0)));
}

/// A film hidden with Delete is back where it was with the undo, with its loop.
#[gpui::test]
fn a_hidden_film_comes_back_where_it_was(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
    h.update(|r, _| {
        r.viewer.panes[1].state_mut().play.paused = true;
        let video = r.viewer.panes[1].play.video.as_ref().unwrap();
        video.set_paused(true);
        video.seek_to(9.0);
    });
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| (8.0..12.0).contains(&at))));
    h.update(|r, _| {
        r.viewer.panes[1].state_mut().play.ab = Some((5.0, 15.0));
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
    });
    let film = h.read(|r| r.viewer.panes[1].current());
    h.keys("delete");
    assert_ne!(h.read(|r| r.viewer.panes[1].current()), film);
    h.keys("secondary-z");
    assert_eq!(h.read(|r| r.viewer.panes[1].current()), film);
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| (8.0..12.0).contains(&at))), "{:?}", h.read(at));
    assert_eq!(h.read(|r| (r.viewer.panes[1].play.ab, r.viewer.panes[1].play.paused)), (Some((5.0, 15.0)), true));
}

/// Locking pauses the film of a pane that is away as well.
#[gpui::test]
fn a_film_that_is_away_waits_after_the_lock(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
    h.update(|r, _| r.viewer.panes[1].state_mut().play.paused = false);
    h.keys("1 q q 2");
    assert!(h.read(|r| !r.shell.lock.covers()));
    assert!(ticked(&mut h, |r| at(r).is_some()));
    assert!(h.read(|r| r.viewer.panes[1].play.paused && r.viewer.panes[1].play.video.as_ref().unwrap().is_paused()));
}

/// A film written over the one of a pane that is away starts at its own
/// beginning.
#[gpui::test]
fn a_place_is_not_kept_for_a_film_written_over(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    h.keys("1");
    write_over(&film);
    let size = std::fs::metadata(&film).unwrap().len();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let read = |r: &Rosier| r.base.lib.find(&film).filter(|&i| r.base.lib.entries()[i].size == size).map(|_| ());
    assert!(h.wait_for(read).is_some());
    h.keys("2");
    assert!(h.wait_frame(1));
    assert!(ticked(&mut h, |r| at(r).is_some()));
    assert!(h.read(at).unwrap() < 5.0, "at {:?}", h.read(at));
}

/// A film that another rosier found written over first starts anew too, as what
/// was known here of the film before is forgotten.
#[gpui::test]
fn a_film_another_rosier_found_written_over_starts_anew(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    h.update(|r, cx| r.screens().browse(None, cx));
    let i = h.read(|r| r.base.lib.find(&film)).unwrap();
    assert!(h.read(|r| r.base.lib.resume_at(i)).is_some());
    probe::hold_rescans(true);
    write_over(&film);
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    crate::db::sync_source(&mut crate::db::open(&db).unwrap(), &source).unwrap();
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    let forgotten = h.wait_for(|r| r.base.lib.resume_at(r.base.lib.find(&film)?).is_none().then_some(()));
    assert!(forgotten.is_some(), "it would start where the old one was");
}

/// A new picture under the name of one that another rosier saw go has none of
/// its marks here either. An edited one keeps them.
#[gpui::test]
fn marks_go_with_a_file_another_rosier_saw_replaced(cx: &mut TestAppContext) {
    for replaced in [true, false] {
        let mut h = Harness::open(cx, true);
        // The file with the highest number.
        let path = h.read(|r| r.base.lib.entries().iter().max_by_key(|e| e.id).unwrap().path.clone());
        let i = h.read(|r| r.base.lib.find(&path)).unwrap();
        let id = h.read(|r| r.base.lib.entries()[i].id);
        let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
        let mut conn = crate::db::open(&db).unwrap();
        crate::db::set_favorite(&conn, id, true).unwrap();
        h.update(|r, cx| {
            r.marker().toggle_favorite(On::test(), i, cx);
            probe::hold_rescans(true);
        });
        if replaced {
            std::fs::remove_file(&path).unwrap();
            crate::db::sync_source(&mut conn, &source).unwrap();
        }
        picture(&path, 77, 33, 200);
        crate::db::sync_source(&mut conn, &source).unwrap();
        h.update(|r, cx| {
            probe::hold_rescans(false);
            r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        });
        let size = std::fs::metadata(&path).unwrap().len();
        let read = |r: &Rosier| r.base.lib.find(&path).filter(|&i| r.base.lib.entries()[i].size == size);
        let i = h.wait_for(read).unwrap();
        assert_eq!(h.read(|r| r.base.lib.entries()[i].id) == id, !replaced, "replaced: {replaced}");
        assert_eq!(h.read(|r| r.base.lib.is_favorite(i)), !replaced, "replaced: {replaced}");
    }
}

/// Fewer panes asked for from the library save no older place of a video. It
/// was saved on the way out, and another rosier may have saved a later one.
#[gpui::test]
fn a_pane_put_away_from_the_library_saves_no_older_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    h.update(|r, cx| r.screens().browse(None, cx));
    let id = h.read(|r| r.base.lib.entries()[r.base.lib.find(&film).unwrap()].id);
    h.update(|r, _| {
        r.browser.save_watch(&mut r.base);
        r.base.record.take_places();
    });
    h.update(|r, cx| r.set_split(1, cx));
    assert!(!h.read(|r| r.base.record.saver().places().contains_key(&id)));
}

/// When the file of a pane that is away goes, the next one is first shown in
/// the mode it is by then, not in that of the file gone.
#[gpui::test]
fn a_next_file_shown_in_private_mode_is_private(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let gone = h.read(|r| r.base.lib.path(r.viewer.panes[1].current().unwrap()).unwrap().to_path_buf());
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    h.keys("1");
    h.update(|r, cx| r.toggle_private(cx));
    std::fs::remove_file(&gone).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&gone).is_none().then_some(())).is_some());
    h.keys("4");
    assert!(h.read(|r| r.viewer.panes[1].opened_private));
    assert!(!h.read(|r| r.viewer.panes[2].opened_private), "its file is still there");
    h.update(|r, cx| r.toggle_private(cx));
    assert!(h.read(|r| r.session().panes[1].is_none()));
}

/// A book that was on the second half of a wide page comes back there.
#[gpui::test]
fn a_book_comes_back_on_the_same_half_of_a_page(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/comics");
    std::fs::create_dir_all(&dir).unwrap();
    let (tall, wide) = (png(60, 90, 90), png(120, 90, 90));
    let path = dir.join("w.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &tall), ("2.png", &wide), ("3.png", &tall)]);
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, nr(0), cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].reading.book.is_some().then_some(())).is_some());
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
                1,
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
    for page in 0..4 {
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
                .go_to_page(page, cx);
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        });
        h.keys("1 2");
        assert!(h.wait_for(|r| r.viewer.panes[1].reading.book.is_some().then_some(())).is_some());
        assert_eq!(h.read(|r| r.viewer.panes[1].reading.page), page);
    }
}

/// Favorites chosen meanwhile come last, as in a pane on screen.
#[gpui::test]
fn favorites_added_while_a_pane_is_away_are_in_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), i, cx);
        r.marker().toggle_favorite(On::test(), i + 1, cx);
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
        r.screens().browse(Some(1), cx);
    });
    h.update(|r, cx| r.play_in_pane(1, i, cx));
    let listed = h.read(|r| r.viewer.panes[1].items.clone());
    assert_eq!(listed.len(), 2);
    assert!(h.read(|r| r.viewer.panes[1].listed));
    h.update(|r, cx| {
        r.play_in_pane(0, nr(0), cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.marker().toggle_favorite(On::test(), i + 2, cx);
        r.marker().toggle_favorite(On::test(), i + 1, cx);
        r.set_split(2, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].items.clone()), [i, i + 2]);
}

/// A favorite taken out while a shuffled pane is away moves the others up. Left
/// goes to the file shuffle remembers, not to what has its place now.
#[gpui::test]
fn a_shuffled_pane_keeps_its_way_when_a_favorite_goes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| {
        (0..4).for_each(|k| r.marker().toggle_favorite(On::test(), i + k, cx));
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
        r.screens().browse(Some(1), cx);
    });
    h.update(|r, cx| {
        r.play_in_pane(1, i + 1, cx);
        r.viewer.panes[1].state_mut().list.order = PlayOrder::Shuffle;
        let mut rng = crate::queue::Rng::of(3);
        r.viewer.panes[1].list_mut().step(1, &mut rng);
        assert_eq!(r.viewer.panes[1].shuffle_back, [1]);
        r.play_in_pane(0, nr(0), cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
        r.set_split(2, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].items.clone()), [i + 1, i + 2, i + 3]);
    let back =
        h.read(|r| r.viewer.panes[1].shuffle_back.iter().map(|&at| r.viewer.panes[1].items[at]).collect::<Vec<_>>());
    assert_eq!(back, [i + 1]);
}

/// When the book of a pane that is away is taken out of the favorites, the next
/// favorite opens at the page it was left at, not at that book's.
#[gpui::test]
fn the_next_favorite_opens_at_its_own_page(cx: &mut TestAppContext) {
    let mut h = a_comic_and_a_picture(cx);
    let one = h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf());
    let two = one.with_file_name("two.cbz");
    std::fs::copy(&one, &two).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let b = h.wait_for(|r| r.base.lib.find(&two)).unwrap();
    let a = h.read(|r| r.base.lib.find(&one)).unwrap();
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), a, cx);
        r.marker().toggle_favorite(On::test(), b, cx);
        r.screens().browse(Some(0), cx);
        r.set_scope(Scope::Favorites, cx);
        r.play_in_pane(0, a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().filter(|b| b.entry == a).map(|_| ())).is_some());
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
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.set_split(1, cx);
        r.marker().toggle_favorite(On::test(), a, cx);
        r.set_split(2, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().filter(|o| o.entry == b).map(|_| ())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0);
}

/// A picture opened from outside, with nothing on screen, leaves the panes
/// that are away what they were on.
#[gpui::test]
fn a_file_from_outside_leaves_the_panes_away_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    let was = on_panes(&mut h);
    let outside = h._dir.0.join("elsewhere/one.png");
    picture(&outside, 20, 20, 5);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        // Nothing in the pane that is left.
        r.viewer.panes[0] = crate::pane::Pane::at_place(0);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&outside),
            Some(0),
            cx,
        );
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h.keys("4");
    assert_eq!(on_panes(&mut h)[1..], was[1..]);
}

/// The pages another rosier set alone in a book show here once the library is
/// read again, though pages were set here before that. They were left out, and
/// the next Shift+B saved the book without them.
#[gpui::test]
fn pages_another_rosier_set_alone_come_in_with_a_read(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (db, book) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].path.join("trip/book.cbz")));
    let alone =
        |pages: &[usize]| crate::library::BookShift { pages: pages.iter().copied().collect(), ..Default::default() };
    h.update(|r, cx| {
        r.base.lib.shifts_mut().set(&book, Some(alone(&[1])));
        r.base.save(crate::library::Mark::Shift(book.clone(), alone(&[]), alone(&[1])));
        cx.notify();
    });
    h.settle();
    crate::db::set_shift(&crate::db::open(&db).unwrap(), &book, &alone(&[1, 5])).unwrap();
    h.update(|r, cx| r.folders_picked(Vec::new(), r.base.record.private().origin(), cx));
    assert!(h.wait_for(|r| (r.base.lib.shifts().get(&book) == Some(&alone(&[1, 5]))).then_some(())).is_some());
}

/// Letting go of an A-B mark before the video's length is known, as when the
/// next video came on during the drag, keeps the loop it has.
#[gpui::test]
fn a_mark_let_go_before_the_length_is_known_keeps_the_loop(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let clips = h.read(|r| r.base.lib.sources()[0].path.join("clips"));
    std::fs::create_dir_all(&clips).unwrap();
    let clip = clips.join("a.webm");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&clip)).unwrap();
    let kept = h.update(|r, cx| {
        let _ = r.base.lib.set_loop(i, Some((0.0, 0.7)));
        r.play_in_pane(0, i, cx);
        // Neither mpv nor the library has read the length yet.
        r.viewer.panes[0].state_mut().play.video = None;
        r.viewer.panes[0].state_mut().play.time = (0.0, 0.0);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .ab_dropped(cx);
        r.base.lib.loop_of(i)
    });
    assert_eq!(kept, Some((0.0, 0.7)));
}

/// With an empty pane waiting for a picture, choosing another one for picture in
/// picture has the next picture open there.
#[gpui::test]
fn the_pane_chosen_for_picture_in_picture_takes_the_next_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h
        .wait_for(|r| {
            r.base
                .lib
                .find(&r.base.lib.sources()[0].path.join("trip/img_1.jpg"))
                .filter(|_| !r.base.ingest.is_reading())
        })
        .unwrap();
    h.update(|r, cx| r.open(i, cx));
    h.keys("2 escape");
    assert_eq!(h.read(|r| r.viewer.picking_for()), Some(1));
    h.update(|r, cx| r.toggle_pip(cx));
    assert!(h.wait_for(|r| r.viewer.pip.window().is_some().then_some(())).is_some());
    h.update(|r, cx| r.viewer.aim_pip(&mut r.base.tagging, &mut r.base.window, 0, cx));
    let j = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_2.jpg")).unwrap());
    h.update(|r, cx| r.open(j, cx));
    assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.current()).collect::<Vec<_>>()), [Some(j), None]);
}

/// Closing the main window closes picture in picture, which would be left with
/// no library to go back to.
#[gpui::test]
fn picture_in_picture_closes_with_the_main_window(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h
        .wait_for(|r| {
            r.base
                .lib
                .find(&r.base.lib.sources()[0].path.join("trip/img_1.jpg"))
                .filter(|_| !r.base.ingest.is_reading())
        })
        .unwrap();
    let view = h.view.clone();
    h.cx.update(|window, cx| crate::pip::closes_with(&view, window, cx));
    h.update(|r, cx| r.open(i, cx));
    h.update(|r, cx| r.toggle_pip(cx));
    let pip = h.wait_for(|r| r.viewer.pip.window()).unwrap();
    assert!(h.cx.simulate_close());
    h.cx.run_until_parked();
    assert!(h.cx.cx.windows().iter().all(|w| w.window_id() != pip.window_id()), "it is left open");
}

/// Reads the library's database once all given to be saved is in it.
fn saved<T>(h: &mut Harness, read: impl Fn(&rusqlite::Connection) -> T) -> T {
    h.settle();
    let done = h.update(|r, _| r.base.record.saver().saved());
    h.settle();
    assert!(done.try_recv().is_ok());
    read(&crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap())
}

/// A film paused here and watched to its end in another rosier since stays
/// watched. The place it is paused at is an older one.
#[gpui::test]
fn a_paused_film_does_not_undo_what_was_watched_elsewhere(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    let id = h.read(|r| r.base.lib.entries()[r.base.lib.find(&film).unwrap()].id);
    h.update(|r, _| r.save_video_places());
    let before = saved(&mut h, |c| crate::db::watch(c).unwrap()[&id]);
    assert!(before.position > 5.0, "{before:?}");
    let seen = crate::db::Watch { position: 0.0, finished: true, ..before };
    saved(&mut h, |c| crate::db::set_position(c, id, &seen).unwrap());
    // The save on the timer, and the one on the way out.
    h.update(|r, cx| (0..30).for_each(|_| r.tick(cx)));
    h.update(|r, _| r.save_video_places());
    assert_eq!(saved(&mut h, |c| crate::db::watch(c).unwrap()[&id]), seen);
    // Watched on here, the place is the newer one, and the film was still seen
    // to its end.
    h.update(|r, _| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .seek_by(5.0);
    });
    assert!(ticked(&mut h, |r| at(r).is_some_and(|t| t > before.position + 2.0)));
    h.update(|r, _| r.save_video_places());
    let now = saved(&mut h, |c| crate::db::watch(c).unwrap()[&id]);
    assert!(now.position > before.position + 2.0 && now.finished, "{now:?}");
}

/// Pages skipped here and pages skipped in another rosier since the book was
/// opened are all kept.
#[gpui::test]
fn pages_skipped_in_two_windows_are_all_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/ads.cbz");
    let page = png(60, 90, 90);
    rosier_media::book::tests::zip_of(
        &path,
        &["1.png", "2.png", "3.png", "4.png", "5.png", "6.png"].map(|n| (n, &page[..])),
    );
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    let book = h.read(|r| r.base.lib.entries()[i].path.clone());
    let skipped = |c: &rusqlite::Connection| {
        crate::db::shifts(c).unwrap().get(&book).map_or_default(|s| s.skipped.iter().copied().collect::<Vec<_>>())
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
            .toggle_skip(1, cx);
    });
    assert_eq!(saved(&mut h, skipped), [1]);
    saved(&mut h, |c| {
        let mut other = crate::db::shifts(c).unwrap()[&book].clone();
        other.skipped.insert(4);
        crate::db::set_shift(c, &book, &other).unwrap();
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
            .toggle_skip(2, cx);
    });
    assert_eq!(saved(&mut h, skipped), [1, 2, 4]);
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
            .toggle_skip(1, cx);
    });
    assert_eq!(saved(&mut h, skipped), [2, 4], "one back here stays back");
}

/// Shuffle goes on and off around a film that plays in a folder read as pages.
/// Its tracks and its loop stay.
#[gpui::test]
fn shuffle_leaves_the_film_on_screen_as_it_is(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: true };
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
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
    });
    assert!(ticked(&mut h, |r| at(r).is_some() && !r.viewer.panes[1].play.tracks.is_empty()));
    let audio = h.read(|r| {
        let mut audio = r.viewer.panes[1].play.tracks.iter().filter(|t| t.kind == TrackKind::Audio && !t.selected);
        audio.next().map(|t| t.id)
    });
    h.update(|r, cx| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .set_track(TrackKind::Audio, audio, cx);
        r.viewer.panes[1].state_mut().play.ab = Some((5.0, 15.0));
        r.viewer.panes[1].play.video.as_ref().unwrap().set_ab(Some((5.0, 15.0)));
    });
    let picked = |r: &Rosier| r.viewer.panes[1].play.tracks.iter().any(|t| Some(t.id) == audio && t.selected);
    assert!(ticked(&mut h, picked));
    let film = h.read(|r| r.viewer.panes[1].current());
    let was = h.read(|r| r.viewer.panes[1].shuffled());
    let mut orders = 0;
    while orders < 2 {
        let before = h.read(|r| r.viewer.panes[1].shuffled());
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
                .cycle_play_order(cx);
        });
        orders += usize::from(h.read(|r| r.viewer.panes[1].shuffled()) != before);
        h.settle();
        assert!(ticked(&mut h, |r| at(r).is_some() && !r.viewer.panes[1].play.tracks.is_empty()));
        assert!(h.read(picked), "the track");
        assert_eq!(h.read(|r| (r.viewer.panes[1].play.ab, r.viewer.panes[1].current())), (Some((5.0, 15.0)), film));
    }
    assert_eq!(h.read(|r| r.viewer.panes[1].shuffled()), was);
    // Set in the pane beside it with the settings in sync too.
    h.update(|r, cx| {
        r.viewer.panes.set_sync_settings(true);
        r.viewer.share_settings(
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
        r.viewer.panes[0].state_mut().list.order = if !was { PlayOrder::Shuffle } else { PlayOrder::Loop };
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.viewer.share_settings(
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
    h.settle();
    assert!(ticked(&mut h, |r| at(r).is_some() && !r.viewer.panes[1].play.tracks.is_empty()));
    assert_eq!(h.read(|r| (r.viewer.panes[1].shuffled(), r.viewer.panes[1].play.ab)), (!was, Some((5.0, 15.0))));
    assert!(h.read(picked), "the track");
}

/// A film left for the library while it is still copied in keeps its place too, and
/// a loop that is off.
#[gpui::test]
fn a_film_copied_while_the_library_shows_keeps_its_place(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let whole = std::fs::read(fixture("fixtures/tracks.mkv")).unwrap();
    let dir = TempDir::new("copied-behind");
    let src = library(&dir.0);
    let film = src.join("films/film.mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, &whole[..whole.len() - 9000]).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let film = film.canonicalize().unwrap();
    let i = h.wait_for(|r| r.base.lib.find(&film)).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
        r.viewer.panes[0].play_pause();
    });
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.viewer.panes[0].play.video_tail.map(|_| ())).is_some());
    assert!(ticked(&mut h, |r| r.viewer.panes[0].play.time.1 > 0.0));
    h.update(|r, _| {
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                0,
            )
            .seek_by(13.0);
    });
    assert!(ticked(&mut h, |r| r.viewer.panes[0].play.video.as_ref().is_some_and(|v| v.status().0 > 11.0)));
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.ab_off = Some((5.0, 15.0));
        r.screens().browse(None, cx);
    });
    std::fs::write(&film, &whole).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let read = |r: &Rosier| r.base.lib.find(&film).filter(|&i| r.base.lib.entries()[i].size == whole.len() as u64);
    let i = h.wait_for(read).unwrap();
    h.settle();
    assert!(h.read(|r| r.base.lib.resume_at(i)).is_some_and(|at| at > 10.0));
    assert_eq!(h.read(|r| r.viewer.panes[0].play.ab_off), Some((5.0, 15.0)));
}

/// What there is of a film that may still grow is known after its pane moved, too.
#[gpui::test]
fn a_growing_film_is_followed_in_the_pane_kept_from_a_split(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let dir = TempDir::new("moved-film");
    let src = library(&dir.0);
    std::fs::create_dir_all(src.join("films")).unwrap();
    std::fs::copy(fixture("fixtures/tracks.mkv"), src.join("films/film.mkv")).unwrap();
    let film = src.join("films/film.mkv").canonicalize().unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let i = h.wait_for(|r| r.base.lib.find(&film)).unwrap();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        // While it is read.
        r.set_split(1, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].play.video_tail.map(|_| ())).is_some());
}

/// A film that is written on is looked at each time. A look that ends after a later one does not
/// take the film back to what it was.
#[gpui::test]
fn a_look_at_a_growing_film_that_ends_late_changes_nothing(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let whole = std::fs::read(fixture("fixtures/tracks.mkv")).unwrap();
    let dir = TempDir::new("growing-film");
    let src = library(&dir.0);
    let film = src.join("films/film.mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    let written = |less: usize| std::fs::write(&film, &whole[..whole.len() - less]).unwrap();
    written(9000);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let path = film.canonicalize().unwrap();
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
        r.viewer.panes[0].play_pause();
    });
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.viewer.panes[0].play.video_tail.map(|_| ())).is_some());
    let grown = |h: &mut Harness, less: usize| {
        written(less);
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let size = (whole.len() - less) as u64;
        let read = |r: &Rosier| r.base.lib.find(&path).filter(|&i| r.base.lib.entries()[i].size == size);
        assert!(h.wait_for(read).is_some());
        size
    };
    let (late, gate) = async_channel::bounded::<()>(1);
    probe::close_gate("growing", gate);
    grown(&mut h, 6000);
    let size = grown(&mut h, 0);
    let plays = |r: &Rosier| r.viewer.panes[0].play.video_of.as_ref().map(|e| e.size);
    assert!(h.wait_for(|r| (plays(r) == Some(size)).then_some(())).is_some());
    drop(late);
    std::thread::sleep(Duration::from_millis(50));
    h.settle();
    assert_eq!(h.read(plays), Some(size));
}

/// A film that grew and was renamed while that was looked at plays on as the file of its new
/// name, so that where it is still counts.
#[gpui::test]
fn a_growing_film_renamed_meanwhile_plays_on_by_its_new_name(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let whole = std::fs::read(fixture("fixtures/tracks.mkv")).unwrap();
    let dir = TempDir::new("renamed-film");
    let src = library(&dir.0);
    let film = src.join("films/film.mkv");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    std::fs::write(&film, &whole[..whole.len() - 9000]).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let path = film.canonicalize().unwrap();
    let new = path.with_file_name("renamed.mkv");
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| {
        r.play_in_pane(0, i, cx);
        r.viewer.panes[0].play_pause();
    });
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.viewer.panes[0].play.video_tail.map(|_| ())).is_some());
    let (late, gate) = async_channel::bounded::<()>(1);
    probe::close_gate("growing", gate);
    std::fs::write(&path, &whole).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let size = whole.len() as u64;
    assert!(h.wait_for(|r| r.base.lib.find(&path).filter(|&i| r.base.lib.entries()[i].size == size)).is_some());
    std::fs::rename(&path, &new).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&new)).is_some());
    drop(late);
    let plays = |r: &Rosier| r.viewer.panes[0].play.video_of.as_ref().map(|e| (e.path.clone(), e.size));
    assert!(h.wait_for(|r| (plays(r) == Some((new.clone(), size))).then_some(())).is_some(), "{:?}", h.read(plays));
}

/// A film opened while it is still copied in keeps its place and its loop once
/// all of it is there. One written over with another keeps neither.
#[gpui::test]
fn a_film_opened_while_it_was_copied_keeps_its_place(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let whole = std::fs::read(fixture("fixtures/tracks.mkv")).unwrap();
    for same in [true, false] {
        let dir = TempDir::new("copied-film");
        let src = library(&dir.0);
        let film = src.join("films/film.mkv");
        std::fs::create_dir_all(film.parent().unwrap()).unwrap();
        std::fs::write(&film, &whole[..whole.len() - 9000]).unwrap();
        let mut h = Harness::open_in(cx, dir, vec![src]);
        let film = film.canonicalize().unwrap();
        let i = h.wait_for(|r| r.base.lib.find(&film)).unwrap();
        h.update(|r, cx| {
            r.play_in_pane(0, i, cx);
            r.viewer.panes[0].play_pause();
        });
        assert!(h.wait_frame(0));
        assert!(h.wait_for(|r| r.viewer.panes[0].play.video_tail.map(|_| ())).is_some());
        assert!(ticked(&mut h, |r| r.viewer.panes[0].play.time.1 > 0.0));
        h.update(|r, _| {
            r.viewer.panes[0].state_mut().play.ab = Some((5.0, 15.0));
            r.viewer
                .film_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    &mut r.base.input,
                    0,
                )
                .keep_loop();
        });
        let mut now = whole.clone();
        if !same {
            now.iter_mut().for_each(|b| *b ^= 1);
        }
        std::fs::write(&film, &now).unwrap();
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        let read = |r: &Rosier| r.base.lib.find(&film).filter(|&i| r.base.lib.entries()[i].size == whole.len() as u64);
        let i = h.wait_for(read).unwrap();
        h.settle();
        h.update(|r, _| {
            r.viewer
                .film_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    &mut r.base.input,
                    0,
                )
                .seek_by(13.0);
        });
        let at = |r: &Rosier| r.viewer.panes[0].play.video.as_ref().map(|v| v.status().0);
        assert!(ticked(&mut h, |r| at(r).is_some_and(|t| t > 11.0)));
        h.update(|r, cx| r.tick(cx));
        assert_eq!(h.read(|r| r.base.lib.resume_at(i).is_some()), same, "same: {same}");
        assert_eq!(h.read(|r| r.base.lib.loop_of(i)).is_some(), same, "same: {same}");
        h.update(|r, _| {
            r.viewer
                .film_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    &mut r.base.input,
                    0,
                )
                .keep_loop();
        });
        assert_eq!(h.read(|r| r.base.lib.loop_of(i)).is_some(), same, "same: {same}");
    }
}

/// The mark of a finished book taken off here leaves the page another rosier
/// has read it to since.
#[gpui::test]
fn the_finished_mark_goes_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/book.cbz");
    rosier_media::book::tests::zip_of(&path, &[("1.png", &png(60, 90, 90)[..])]);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    // Read to the end, as what that finds takes the place of the marks here.
    let i =
        h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let id = h.read(|r| r.base.lib.entries()[i].id);
    // Its one page may be counted meanwhile.
    let read = crate::db::Watch { duration: Some(1.0), position: 0.0, at: 5, finished: true };
    h.update(|r, _| r.base.lib.watch_mut().insert(id, read));
    let later = crate::db::Watch { position: 4.0, at: 9, ..read };
    saved(&mut h, |c| crate::db::set_position(c, id, &later).unwrap());
    h.update(|r, cx| r.marker().unfinish(i, cx));
    let now = saved(&mut h, |c| crate::db::watch(c).unwrap()[&id]);
    assert_eq!(now, crate::db::Watch { finished: false, ..later });
}

/// A page shown again in another rosier is there in the book open here once the
/// library is read again.
#[gpui::test]
fn a_page_shown_again_elsewhere_is_in_the_open_book(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/ads.cbz");
    let page = png(60, 90, 90);
    rosier_media::book::tests::zip_of(&path, &["1.png", "2.png", "3.png", "4.png"].map(|n| (n, &page[..])));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let pages = |r: &Rosier| r.viewer.panes[0].reading.book.as_ref().map(|b| b.len());
    assert!(h.wait_for(|r| pages(r)).is_some());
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
            .toggle_skip(2, cx);
    });
    assert_eq!(h.read(pages), Some(3));
    let book = h.read(|r| r.base.lib.entries()[i].path.clone());
    saved(&mut h, |c| {
        let mut other = crate::db::shifts(c).unwrap()[&book].clone();
        other.skipped.clear();
        crate::db::set_shift(c, &book, &other).unwrap();
    });
    h.update(|r, cx| r.folders_picked(Vec::new(), r.base.record.private().origin(), cx));
    assert!(h.wait_for(|r| (pages(r) == Some(4)).then_some(())).is_some(), "{:?}", h.read(pages));
}

/// A favorite that is hidden opens with its folder, as the favorites leave it
/// out.
#[gpui::test]
fn a_hidden_favorite_opens_with_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let i = r.browser.tiles.shown()[0];
        r.base.lib.toggle_favorite(i);
        r.set_scope(Scope::Favorites, cx);
        let _ = r.base.lib.toggle_hidden(i);
        r.base.lib.settle_hidden();
        r.play_in_pane(0, i, cx);
        assert!(matches!(r.viewer.panes[0].source, Some(PaneSource::Folder(_))));
        assert_eq!(r.viewer.panes[0].current(), Some(i));
    });
}

/// The mark of a finished book taken off in another rosier stays off when the
/// book is read on here, but not to its end.
#[gpui::test]
fn a_mark_another_rosier_took_off_stays_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let id = h.read(|r| r.base.lib.entries()[nr(0)].id);
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let finished = || crate::db::watch(&conn).unwrap()[&id].finished;
    let read_to = |h: &mut Harness, page, end| {
        h.update(|r, _| {
            let noted = r.base.lib.record_page(nr(0), page, 10, page >= 9, end, 1);
            r.base.record.note_any(noted);
        });
    };
    let save = |h: &mut Harness| {
        h.update(|r, _| r.browser.save_watch(&mut r.base));
        h.settle();
    };
    read_to(&mut h, 9, true);
    read_to(&mut h, 2, false);
    save(&mut h);
    assert!(finished(), "read to its end, and back at another page before that was saved");
    crate::db::set_unfinished(&conn, id).unwrap();
    read_to(&mut h, 3, false);
    save(&mut h);
    assert!(!finished(), "not read to its end again");
    read_to(&mut h, 9, true);
    save(&mut h);
    assert!(finished());
    // Nothing else changes when it is of one page only.
    crate::db::set_unfinished(&conn, id).unwrap();
    read_to(&mut h, 0, false);
    save(&mut h);
    assert!(!finished());
    read_to(&mut h, 9, true);
    save(&mut h);
    assert!(finished(), "read to its end again");
}
