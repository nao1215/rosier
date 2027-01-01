//! Everyday actions one after the other and back, where the second one met what the first left.

use super::aside::{at, beside_a_film, ticked, write_over};
use super::video::{kept_place, stand_at};
use super::*;
use rosier_media::book::Layout;

const SINGLE: Layout = Layout { spread: false, rtl: false, vertical: false, cover: true };

/// The files of `trip/` numbered `n`.
fn trip<const N: usize>(h: &mut Harness, n: [usize; N]) -> [EntryIx; N] {
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    n.map(|k| h.read(|r| r.base.lib.find(&root.join(format!("img_{k}.jpg"))).unwrap()))
}

fn shown_name(h: &mut Harness, ix: usize) -> String {
    let now = h.read(|r| r.viewer.panes[ix].current());
    h.name(now)
}

/// Opens a comic with `pages` in pane 0, laid out as `layout`.
fn open_comic(h: &mut Harness, pages: Vec<Vec<u8>>, layout: Layout) -> EntryIx {
    let path = h.read(|r| r.base.lib.sources()[0].path.join("comics/vol.cbz"));
    comic(&path, pages.into_iter());
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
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
    h.read(|r| r.base.lib.find(&path)).unwrap()
}

/// S starts a slideshow on a picture that came back from the last session.
#[gpui::test]
fn a_slideshow_goes_on_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    h.keys("s");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().play.shown_at = Instant::now() - Duration::from_secs(90);
        r.tick(cx);
    });
    assert_eq!(shown_name(&mut h, 0), "img_2.jpg");
}

/// A picture opened again goes on in the order the library has since its stars changed.
#[gpui::test]
fn the_new_order_of_the_stars_is_gone_through(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a, b, c] = trip(&mut h, [1, 2, 3]);
    h.update(|r, cx| {
        [a, b, c].into_iter().for_each(|i| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
        r.set_scope(Scope::Rated, cx);
    });
    let first = h.read(|r| r.browser.tiles.shown().to_vec());
    h.update(|r, cx| r.open(first[0], cx));
    assert!(h.wait_frame(0));
    h.keys("escape");
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, first[1], 4, cx));
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), [first[0], first[2], first[1]]);
    h.update(|r, cx| r.open(first[0], cx));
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
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(first[2]));
}

/// Another video under the name of the one of the last session starts at its beginning, and
/// has a place of its own.
#[gpui::test]
fn a_video_replaced_while_closed_starts_over(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    assert!(ticked(&mut h, |r| r.base.lib.resume_at(r.base.lib.find(&film).unwrap()).is_some()));
    h.update(|r, _| {
        r.save_video_places();
        r.save_session();
    });
    let dir = h.close();
    write_over(&film);
    let mut h = Harness::begin_in(cx, dir, Vec::new());
    probe::hold_rescans(true);
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 8.0)), "it goes on where the other was: {:?}", h.read(at));
    h.update(|r, cx| {
        probe::hold_rescans(false);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
    assert!(ticked(&mut h, |r| !r.base.ingest.is_reading() && at(r).is_some_and(|at| at < 2.0)), "{:?}", h.read(at));
    stand_at(&mut h, 1, 20.0);
    h.update(|r, cx| r.tick(cx));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert!(kept_place(&mut h, &film).is_some_and(|at| at > 15.0), "{:?}", kept_place(&mut h, &film));
}

/// A comic left at the second half of a wide page is there again after a restart.
#[gpui::test]
fn the_second_half_of_a_page_comes_back_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pages = [60, 60, 120, 60, 60].map(|w| png(w, 90, 90)).to_vec();
    open_comic(&mut h, pages, SINGLE);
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
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.is_some().then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
}

/// A picture hidden by itself stays away as its folder is hidden and shown again.
#[gpui::test]
fn a_hidden_picture_does_not_come_back_with_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a] = trip(&mut h, [1]);
    let folder = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let file = folder.join("img_1.jpg");
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(folder.clone()), cx);
        r.marker().toggle_hidden(a, cx);
    });
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, folder.clone(), true, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&file).is_none().then_some(())).is_some());
    h.update(|r, cx| r.browser.set_hidden(&mut r.base, folder.clone(), false, cx));
    let a = h.wait_for(|r| r.base.lib.find(&file).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(h.read(|r| r.base.lib.is_hidden(a) && !r.browser.tiles.shown().contains(&a)));
}

/// A pane that goes through photos takes in no video, once the library lists every kind.
#[gpui::test]
fn a_pane_of_photos_takes_in_no_video(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h.read(|r| r.base.lib.sources()[0].path.join("trip/day2"));
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(folder.clone()), cx);
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        let first = r.browser.tiles.shown()[0];
        r.open(first, cx);
    });
    h.keys("escape");
    h.update(|r, _| {
        r.browser.filter_kind(KindFilter::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    let clip = folder.join("a.webm");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let clip = h.wait_for(|r| r.base.lib.find(&clip).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(h.read(|r| r.browser.tiles.shown().contains(&clip)));
    assert!(h.read(|r| !r.viewer.panes[0].items.contains(&clip)), "a video among the photos");
}

/// The details are of the picture that came first as two went side by side.
#[gpui::test]
fn the_info_panel_follows_a_spread(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("shots"));
    std::fs::create_dir_all(&dir).unwrap();
    for k in 0..2 {
        let jpeg = rosier_media::camera::tests::jpeg_taken_at(&format!("2016:02:0{} 10:33:36", k + 1));
        std::fs::write(dir.join(format!("{k}.jpg")), jpeg).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let [first, second] = [0, 1].map(|k| h.wait_for(|r| r.base.lib.find(&dir.join(format!("{k}.jpg")))).unwrap());
    h.update(|r, cx| r.play_in_pane(0, second, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.viewer.details.toggle_info(&r.viewer.panes, &r.base.lib, cx));
    let told = |h: &mut Harness, of: EntryIx| {
        h.wait_for(|r| r.viewer.panes[0].info.as_ref().filter(|(at, _)| *at == of).map(|_| ())).is_some()
    };
    assert!(told(&mut h, second));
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
            .set_layout(Some(Layout { spread: true, cover: false, ..SINGLE }), cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(first));
    assert!(told(&mut h, first));
}

/// Left goes back to the picture shown before Home or End, also in random order.
#[gpui::test]
fn shuffle_remembers_the_picture_before_an_end(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    while !h.read(|r| r.viewer.panes[0].shuffled()) {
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
                .cycle_play_order(cx);
        });
    }
    h.keys("right");
    let before = shown_name(&mut h, 0);
    h.keys(if before == "img_5.jpg" { "home" } else { "end" });
    assert_ne!(shown_name(&mut h, 0), before);
    h.keys("left");
    assert_eq!(shown_name(&mut h, 0), before);
    h.keys("left");
    assert_eq!(shown_name(&mut h, 0), "img_2.jpg");
}

/// Page Up to the first chapter of a paused video is a way to its beginning, as a seek is.
#[gpui::test]
fn page_up_to_the_start_is_kept(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    let marks =
        h.wait_for(|r| Some(r.viewer.panes[1].play.video.as_ref()?.chapters()).filter(|c| c.len() > 1)).unwrap();
    let resume = |r: &Rosier| r.base.lib.resume_at(r.base.lib.find(&film).unwrap());
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1));
    stand_at(&mut h, 1, marks[1] + 1.5);
    assert!(ticked(&mut h, |r| resume(r).is_some()));
    for _ in 0..3 {
        h.keys("pageup");
    }
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at < 0.5)), "{:?} {marks:?}", h.read(at));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(h.read(resume), None);
}

/// B twice on a video, which has no pages, leaves its loop on.
#[gpui::test]
fn b_on_a_video_leaves_its_loop(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    picture(&film.with_file_name("a.jpg"), 40, 40, 5);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&film.with_file_name("a.jpg"))).is_some());
    h.update(|r, _| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.viewer.panes[1].state_mut().play.ab = Some((5.0, 15.0));
        r.viewer.panes[1].play.video.as_ref().unwrap().set_ab(Some((5.0, 15.0)));
    });
    h.keys("b");
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 5.0)), "{:?}", h.read(at));
    h.keys("b");
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 5.0)), "{:?}", h.read(at));
    assert_eq!(h.read(|r| r.viewer.panes[1].play.ab), Some((5.0, 15.0)));
}

/// Where a video was left in private mode is not noted by a hide and its undo after that ended.
#[gpui::test]
fn a_hide_after_private_mode_tells_no_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    picture(&film.with_file_name("next.jpg"), 40, 40, 5);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&film.with_file_name("next.jpg"))).is_some());
    stand_at(&mut h, 1, 10.0);
    assert!(ticked(&mut h, |r| r.base.lib.resume_at(r.base.lib.find(&film).unwrap()).is_some()));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    let public = kept_place(&mut h, &film);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.toggle_private(cx);
    });
    stand_at(&mut h, 1, 16.0);
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.marker().hide_shown(1, cx));
    h.keys("secondary-z");
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 14.0)), "{:?}", h.read(at));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(kept_place(&mut h, &film), public);
}

/// A favorite taken out and put back while a pane of them is away is last in it, as in the
/// library.
#[gpui::test]
fn a_favorite_put_back_is_last_in_a_pane_that_was_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a, b, c] = trip(&mut h, [1, 2, 3]);
    h.update(|r, cx| {
        [a, b, c].into_iter().for_each(|i| r.marker().toggle_favorite(On::test(), i, cx));
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
        r.screens().browse(Some(1), cx);
    });
    h.update(|r, cx| r.play_in_pane(1, a, cx));
    assert_eq!(h.read(|r| r.viewer.panes[1].items.clone()), [a, b, c]);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.marker().toggle_favorite(On::test(), b, cx);
        r.marker().toggle_favorite(On::test(), b, cx);
        r.set_split(2, cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].items.clone()), [a, c, b]);
}

/// A comic whose tall last page was at its top as it was taken off Continue watching is
/// finished once its end is seen.
#[gpui::test]
fn a_tall_last_page_ends_a_book_taken_off_continue(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pages = vec![png(60, 90, 90), png(60, 90, 90), png(60, 1200, 90)];
    let i = open_comic(&mut h, pages, COLUMN);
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
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(i)), Some(2));
    h.update(|r, cx| r.marker().drop_from_continue(i, cx));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| (r.base.lib.resume_page(i), r.base.lib.is_finished(i))), (None, false));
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
    assert!(ticked(&mut h, |r| r.base.lib.is_finished(i)));
}

/// Every pane that goes through the rated files does so in the order they have since the
/// stars changed, not only the one with the keys.
#[gpui::test]
fn the_new_order_of_the_stars_is_in_every_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let all = trip(&mut h, [1, 2, 3]);
    h.update(|r, cx| {
        all.into_iter().for_each(|i| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
        r.set_scope(Scope::Rated, cx);
        r.set_split(2, cx);
    });
    let first = h.read(|r| r.browser.tiles.shown().to_vec());
    for ix in [0, 1] {
        h.update(|r, cx| {
            r.screens().browse(Some(ix), cx);
            r.open(first[0], cx);
        });
        assert!(h.wait_frame(ix));
    }
    h.keys("escape");
    h.update(|r, cx| r.browser.set_rating(On::test(), &mut r.base, first[1], 4, cx));
    h.update(|r, cx| r.open(first[0], cx));
    let now = [first[0], first[2], first[1]];
    assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.items.clone()).collect::<Vec<_>>()), [now, now]);
}

/// A pane opened from the rated files takes in no new one, though the library lists all files
/// and those are the same.
#[gpui::test]
fn a_pane_of_rated_files_takes_in_no_other(cx: &mut TestAppContext) {
    let dir = TempDir::new("rated-pane");
    let src = dir.0.join("Pictures");
    ["a.jpg", "c.jpg"].iter().enumerate().for_each(|(k, n)| picture(&src.join(n), 40, 30, k as u8));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    assert!(h.wait_for(|r| (r.browser.tiles.shown().len() == 2).then_some(())).is_some());
    h.update(|r, cx| {
        r.browser
            .tiles
            .shown()
            .to_vec()
            .into_iter()
            .for_each(|i| r.browser.set_rating(On::test(), &mut r.base, i, 5, cx));
        r.set_scope(Scope::Rated, cx);
        let first = r.browser.tiles.shown()[0];
        r.open(first, cx);
    });
    h.keys("escape");
    h.update(|r, cx| r.set_scope(Scope::All, cx));
    let new = src.join("b.jpg");
    picture(&new, 40, 30, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let new = h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(h.read(|r| r.browser.tiles.shown().contains(&new) && !r.viewer.panes[0].items.contains(&new)));
}

/// Left goes back to the picture before one chosen in the filmstrip, also in random order.
#[gpui::test]
fn shuffle_remembers_the_picture_before_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    while !h.read(|r| r.viewer.panes[0].shuffled()) {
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
                .cycle_play_order(cx);
        });
    }
    h.keys("right");
    let before = shown_name(&mut h, 0);
    let (at, n) = h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].items.len()));
    let to = (0..n).find(|k| *k != at && *k != 2).unwrap();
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
            .pick_in_filmstrip(to, cx);
    });
    assert_ne!(shown_name(&mut h, 0), before);
    h.keys("left");
    assert_eq!(shown_name(&mut h, 0), before);
    h.keys("left");
    assert_eq!(shown_name(&mut h, 0), "img_2.jpg");
}

/// The way shuffle took is still known in a pane that was away as files came in.
#[gpui::test]
fn shuffle_remembers_while_a_pane_is_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let [a, b] = trip(&mut h, [0, 2]);
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.set_split(2, cx);
        r.play_in_pane(1, b, cx);
    });
    while !h.read(|r| r.viewer.panes[1].shuffled()) {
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
                1,
            )
            .advance(Step::by_hand(1), cx);
    });
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    picture(&root.join("pngs/new.png"), 30, 30, 7);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&root.join("pngs/new.png"))).is_some());
    h.update(|r, cx| r.set_split(2, cx));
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
            .advance(Step::by_hand(-1), cx);
    });
    assert_eq!(shown_name(&mut h, 1), "img_2.jpg");
}

/// A loop that takes a paused video back to its beginning is a way there, as a seek is.
#[gpui::test]
fn a_loop_back_to_the_start_is_kept(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    let resume = |r: &Rosier| r.base.lib.resume_at(r.base.lib.find(&film).unwrap());
    stand_at(&mut h, 1, 12.0);
    assert!(ticked(&mut h, |r| resume(r).is_some()));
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
            .toggle_ab(cx);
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
            .drag_ab(true, 0.25, cx);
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
            .ab_dropped(cx);
    });
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at < 0.5)), "{:?}", h.read(at));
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
            .toggle_ab(cx);
    });
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(h.read(resume), None);
}

/// V looks around in a video also where its folder is read as pages.
#[gpui::test]
fn v_works_on_a_video_after_b(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1));
    h.keys("v");
    let mode = |r: &Rosier| r.viewer.panes[1].around.mode;
    let first = h.read(mode);
    assert!(first.is_some());
    h.keys("b v");
    assert_ne!(h.read(mode), first);
}

/// A favorite put back takes its place in the order that the library lists them in.
#[gpui::test]
fn a_favorite_put_back_keeps_to_the_sort(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let all = trip(&mut h, [1, 2, 3]);
    h.update(|r, cx| {
        all.into_iter().for_each(|i| r.marker().toggle_favorite(On::test(), i, cx));
        r.set_scope(Scope::Favorites, cx);
        r.browser.set_sort(SortBy::Size);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.set_split(3 - 1, cx);
    });
    let list = h.read(|r| r.browser.tiles.shown().to_vec());
    for ix in [0, 1] {
        h.update(|r, cx| {
            r.screens().browse(Some(ix), cx);
            r.open(list[0], cx);
        });
    }
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.marker().toggle_favorite(On::test(), list[1], cx);
        r.marker().toggle_favorite(On::test(), list[1], cx);
        r.set_split(2, cx);
    });
    assert_eq!(h.read(|r| r.browser.tiles.shown().to_vec()), list);
    assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.items.clone()).collect::<Vec<_>>()), [list.clone(), list]);
}

/// Two panes, one of the photos and one of all files, are that again after a restart.
#[gpui::test]
fn each_pane_keeps_its_kind_of_file_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let folder = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), folder.join("img_2a.webm")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&folder.join("img_2a.webm"))).is_some());
    let [a, c] = trip(&mut h, [1, 3]);
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(folder.clone()), cx);
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(a, cx);
        r.set_split(2, cx);
        r.screens().browse(Some(1), cx);
        r.browser.filter_kind(KindFilter::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(c, cx);
    });
    let lists = |r: &Rosier| -> Vec<Vec<PathBuf>> {
        let of = |p: &crate::pane::Pane| p.items.iter().map(|&i| r.base.lib.path(i).unwrap().to_path_buf()).collect();
        r.viewer.panes.iter().map(of).collect()
    };
    let before = h.read(lists);
    assert_eq!(before[0].len() + 1, before[1].len());
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    assert_eq!(h.read(lists), before);
}

/// A picture hidden in the library does not come up in picture in picture.
#[gpui::test]
fn a_picture_hidden_in_the_library_leaves_picture_in_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a, b] = trip(&mut h, [1, 2]);
    h.update(|r, cx| r.open(a, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.toggle_pip(cx));
    assert!(h.wait_for(|r| r.viewer.pip.window().is_some().then_some(())).is_some());
    h.update(|r, cx| r.screens().show_library_for_pip(cx));
    h.update(|r, cx| r.marker().toggle_tile_hidden(b, cx));
    h.update(|r, cx| r.set_scope(Scope::Favorites, cx));
    h.update(|r, cx| r.set_scope(Scope::All, cx));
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
    assert_eq!(shown_name(&mut h, 0), "img_3.jpg");
}

/// The motion of a photo that is mirrored or turned is so too.
#[gpui::test]
fn a_motion_is_turned_as_its_photo(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("PXL_20240101_120000.MP.jpg"));
    let mp4 = std::fs::read(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4")).unwrap();
    std::fs::write(&path, rosier_media::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let size = |h: &mut Harness| {
        let of = |r: &Rosier| r.viewer.panes[0].motion.frame.as_ref().map(|f| f.size(0));
        let size = h.wait_for(of).unwrap();
        assert!(h.wait_for(|r| r.viewer.panes[0].motion.video.is_none().then_some(())).is_some());
        (i32::from(size.width), i32::from(size.height))
    };
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let (w, t) = size(&mut h);
    assert_ne!(w, t);
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    let (now_w, now_t) = size(&mut h);
    assert_eq!(w > t, now_w < now_t, "{w}x{t} is {now_w}x{now_t} turned");
}

/// A pane that goes through the RAW files alone stays on one as its JPEG comes in.
#[gpui::test]
fn a_pane_of_raw_files_keeps_them(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("camera"));
    std::fs::create_dir_all(&dir).unwrap();
    for k in ["a", "c"] {
        picture(&dir.join(format!("{k}.jpg")), 40, 30, 3);
        std::fs::rename(dir.join(format!("{k}.jpg")), dir.join(format!("{k}.CR2"))).unwrap();
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let raw = h.wait_for(|r| r.base.lib.find(&dir.join("a.CR2")).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| {
        r.set_scope(Scope::Folder(dir.clone()), cx);
        r.browser.look_for(crate::query::Query::new(".cr2", false));
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(raw, cx);
    });
    h.keys("escape");
    h.update(|r, _| {
        r.browser.look_for(crate::query::Query::new("", false));
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    picture(&dir.join("a.jpg"), 40, 30, 5);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&dir.join("a.jpg")).filter(|_| !r.base.ingest.is_reading())).is_some());
    assert_eq!(shown_name(&mut h, 0), "a.CR2");
}

/// With an empty pane waiting for a picture, picture in picture opened over the library
/// points at that pane, for what is clicked and what is dropped.
#[gpui::test]
fn picture_in_picture_points_at_the_pane_that_waits(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a] = trip(&mut h, [1]);
    h.update(|r, cx| r.open(a, cx));
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    h.keys("escape");
    assert_eq!(h.read(|r| (r.viewer.picking_for(), r.viewer.panes.focused())), (Some(1), 0));
    h.update(|r, cx| r.toggle_pip(cx));
    assert!(h.wait_for(|r| r.viewer.pip.window().is_some().then_some(())).is_some());
    assert_eq!(h.read(|r| (r.viewer.picking_for(), r.viewer.panes.focused())), (None, 1));
}

/// The first direction of books changed and set back leaves the half of a page that is read.
#[gpui::test]
fn the_first_direction_and_back_leaves_the_half(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pages = [60, 60, 120, 60, 60].map(|w| png(w, 90, 90)).to_vec();
    let i = open_comic(&mut h, pages, SINGLE);
    h.update(|r, cx| {
        let path = r.base.lib.path(i).unwrap().to_path_buf();
        r.base.lib.layouts_mut().set(&path, None);
        let first = rosier_media::book::FirstBook { view: rosier_media::book::FirstView::Single, rtl: true };
        r.set_settings(|s| s.first_book = first, cx);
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
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
    for rtl in [false, true] {
        h.update(|r, cx| {
            let first = rosier_media::book::FirstBook { rtl, ..r.base.settings.first_book };
            r.set_settings(|s| s.first_book = first, cx);
        });
    }
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
}

/// A tag renamed after private mode was on is still the one listed after a restart.
#[gpui::test]
fn a_renamed_tag_is_listed_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a, b] = trip(&mut h, [1, 2]);
    for (i, name) in [(a, "owl"), (b, "bear")] {
        let id = h.read(|r| r.base.lib.entries()[i].id);
        h.update(|r, _| {
            let marked = r.base.lib.change_tags(crate::tags::Change::Put { id, name: name.into(), on: true });
            r.base.keep(marked);
        });
    }
    h.update(|r, cx| r.set_scope(Scope::Tag(Some("owl".into())), cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.update(|r, _| r.marker().rename_tag("owl".into(), "birds".into()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.browser.listing().scope.clone()), Scope::Tag(Some("birds".into())));
}

/// Picture in picture that was open before the library came up points at the pane that waits,
/// too.
#[gpui::test]
fn picture_in_picture_points_at_a_pane_that_waits_later(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let [a] = trip(&mut h, [1]);
    h.update(|r, cx| r.open(a, cx));
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.toggle_pip(cx);
    });
    assert!(h.wait_for(|r| r.viewer.pip.window().is_some().then_some(())).is_some());
    h.keys("escape");
    assert_eq!(h.read(|r| (r.viewer.picking_for(), r.viewer.panes.focused())), (None, 1));
}

/// P opens nothing with nothing to show, and the pane that asked for a file goes on asking.
#[gpui::test]
fn a_pane_goes_on_asking_as_no_picture_in_picture_opens(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.screens().browse(Some(0), cx);
        r.toggle_pip(cx);
    });
    assert_eq!(h.read(|r| (r.viewer.picking_for(), r.viewer.pick_asked())), (Some(0), true));
}

/// A book in two panes. The direction changed in the one leaves the half that the other is on.
#[gpui::test]
fn the_direction_changed_in_another_pane_leaves_the_half(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let pages = [60, 60, 120, 60, 60].map(|w| png(w, 90, 90)).to_vec();
    let i = open_comic(&mut h, pages, SINGLE);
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
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].reading.book.is_some().then_some(())).is_some());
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
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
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
            .set_layout(Some(Layout { rtl: true, ..SINGLE }), cx);
    });
    h.update(|r, cx| {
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
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.book_at()), 2.5);
}

/// LIVE on a picture zoomed in shows the whole of it, as its motion is not drawn over a part.
#[gpui::test]
fn live_shows_the_motion_of_a_zoomed_picture(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("PXL_20240101_120000.MP.jpg"));
    let mp4 = std::fs::read(rosier_media::test_dir::from_root("tests/fixtures/motion.mp4")).unwrap();
    std::fs::write(&path, rosier_media::motion::tests::pixel_motion_photo(&mp4)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let ended = |r: &Rosier| (r.viewer.panes[0].motion.has && r.viewer.panes[0].motion.video.is_none()).then_some(());
    assert!(h.wait_for(ended).is_some());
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
    let (x, y, w, _) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h()) + y + 52.0 + crate::theme::GUTTER;
    let live = gpui::point(px(x + w - 40.0), px(top + 10.0));
    h.cx.simulate_mouse_move(live, None, Modifiers::none());
    h.cx.simulate_click(live, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].motion.has));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 1.0);
}

/// The speed menu of an animation is gone for good once a picture without one is on screen.
#[gpui::test]
fn the_speed_menu_does_not_come_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("anim"));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.gif", "c.gif"] {
        std::fs::write(dir.join(name), rosier_media::anim::tests::gif(5, 40, 30, 4)).unwrap();
    }
    picture(&dir.join("b.jpg"), 40, 30, 3);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let a = h.wait_for(|r| r.base.lib.find(&dir.join("a.gif")).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    let moves = |r: &Rosier| r.viewer.panes[0].is_animation().then_some(());
    assert!(h.wait_for(moves).is_some());
    h.update(|r, _| r.viewer.controls.open_menu(0, PaneMenu::Speed));
    h.settle();
    assert!(h.read(|r| r.menu_open()));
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
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h.settle();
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
    assert!(h.wait_for(moves).is_some());
    h.settle();
    assert!(!h.read(|r| r.menu_open()));
}
