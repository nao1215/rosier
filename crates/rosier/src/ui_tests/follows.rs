//! What a pane shows and what is saved about it after its list, view or file changed.

use super::aside::{at, beside_a_film, ticked, write_over};
use super::*;
use rosier_media::book::Layout;

/// Opens a comic with a page of each of `widths`, all as tall, in pane 0, laid out as `layout`.
fn comic_of(h: &mut Harness, widths: &[u32], layout: Layout, halves: bool) {
    let path = h.read(|r| r.base.lib.sources()[0].path.join("comics/vol.cbz"));
    comic(&path, widths.iter().map(|&w| png(w, 90, 90)));
    h.update(|r, cx| {
        r.viewer.books.set_split_wide(halves);
        r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
    });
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
            .set_layout(Some(layout), cx);
    });
    assert!(h.wait_frame(0));
}

fn spread() -> Layout {
    Layout { spread: true, rtl: false, vertical: false, cover: true }
}

/// The book's own pages on screen in pane 0, each with a half more for a second half.
fn pages_shown(r: &Rosier) -> Vec<f64> {
    let p = &r.viewer.panes[0];
    let book = p.reading.book.as_ref().unwrap();
    let shown = p.reading.layout.unwrap().shown_pages(
        p.reading.page,
        book.len(),
        &r.viewer.panes[0].pages(&r.base.lib).alone(),
    );
    let half = |k: usize| k > 0 && book.own_page(k - 1) == book.own_page(k);
    shown.into_iter().map(|k| book.own_page(k) as f64 + if half(k) { 0.5 } else { 0.0 }).collect()
}

/// End after a look at a skipped page goes to the last page all the same.
#[gpui::test]
fn end_shows_the_last_page_after_a_look_at_a_skipped_one(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    comic_of(&mut h, &[60; 7], spread(), false);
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
            .go_to_place(2, cx);
    });
    assert_eq!(h.read(pages_shown), [2.0]);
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
            .go_to_end(true, cx);
    });
    assert!(h.read(pages_shown).contains(&6.0), "{:?}", h.read(pages_shown));
}

/// The half of a wide page that is read stays on screen as the pages go side by side.
#[gpui::test]
fn the_half_that_is_read_stays_in_another_view(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    comic_of(&mut h, &[60, 60, 120, 60], Layout { spread: false, ..spread() }, true);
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
    assert_eq!(h.read(pages_shown), [2.5]);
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
            .set_layout(Some(spread()), cx);
    });
    assert!(h.read(pages_shown).contains(&2.5), "{:?}", h.read(pages_shown));
}

/// Two pictures side by side at the top of a column both go on the board.
#[gpui::test]
fn a_row_of_a_column_is_all_that_goes_on_the_board(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Pictures as tall as the pane, so that the column can stand at any row.
    let long = h.read(|r| r.base.lib.sources()[0].path.join("long"));
    (0..8).for_each(|k| picture(&long.join(format!("{k}.jpg")), 40, 400, k));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&long.join("7.jpg"))).is_some());
    h.update(|r, cx| r.set_scope(crate::library::Scope::Folder(long.clone()), cx));
    open_named(&mut h, "2.jpg");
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
            .set_layout(Some(Layout { vertical: true, cover: false, ..spread() }), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())).is_some());
    h.read(|r| {
        let p = &r.viewer.panes[0];
        let row =
            p.reading.layout.unwrap().shown_pages(p.pos, p.items.len(), &r.viewer.panes[0].pages(&r.base.lib).alone());
        let paths: Vec<_> = row.iter().map(|&k| r.base.lib.path(p.items[k]).unwrap()).collect();
        assert_eq!(row.len(), 2);
        let sources = r.viewer.sources_of_pane(&r.base.lib, 0);
        assert_eq!(sources.iter().map(|s| s.path.as_path()).collect::<Vec<_>>(), paths);
    });
}

/// A picture renamed to the end of its folder is stepped to last, also where the pane
/// went through the folder before.
#[gpui::test]
fn a_renamed_picture_has_its_new_place_as_the_folder_is_opened_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.update(|r, cx| r.set_scope(crate::library::Scope::Folder(trip.clone()), cx));
    open_named(&mut h, "img_1.jpg");
    std::fs::rename(trip.join("img_2.jpg"), trip.join("z.jpg")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&trip.join("z.jpg"))).is_some());
    h.update(|r, cx| r.screens().browse(None, cx));
    let i = h.read(|r| r.base.lib.find(&trip.join("img_1.jpg"))).unwrap();
    h.update(|r, cx| r.open(i, cx));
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
    let now = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(now), "img_3.jpg");
}

/// A paused video sought to its beginning starts there the next time.
#[gpui::test]
fn a_video_sought_to_its_start_is_not_resumed(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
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
            .seek_by(4.0);
    });
    let resume = |r: &Rosier| r.base.lib.resume_at(r.base.lib.find(&film).unwrap());
    assert!(ticked(&mut h, |r| resume(r).is_some_and(|at| at > 12.0)));
    h.update(|r, _| r.viewer.panes[1].seek(0.0));
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at < 0.5)));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(h.read(resume), None);
}

/// The small frame over the seek bar is of the video that plays, or there is none.
#[gpui::test]
fn a_video_written_over_shows_no_frame_of_the_other(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    write_over(&film);
    let size = std::fs::metadata(&film).unwrap().len();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&film).filter(|&i| r.base.lib.entries()[i].size == size)).is_some());
    let asked = probe::counted(Count::SeekRequests);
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
            .hover_seek(Some(0.8), cx);
    });
    assert_eq!(
        h.read(|r| (probe::counted(Count::SeekRequests), r.viewer.panes[1].play.seek_preview.at)),
        (asked, Some(0.8))
    );
}

/// Where a video was left in private mode is not noted once a hide of it is undone.
#[gpui::test]
fn undoing_a_hide_tells_no_private_place(cx: &mut TestAppContext) {
    let Some((mut h, film)) = beside_a_film(cx) else { return };
    picture(&film.with_file_name("next.jpg"), 40, 40, 5);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&film.with_file_name("next.jpg"))).is_some());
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
            .seek_by(2.0);
    });
    let resume = |r: &Rosier| {
        r.base.lib.watch().get(&r.base.lib.entries()[r.base.lib.find(&film).unwrap()].id).map(|w| w.position)
    };
    assert!(ticked(&mut h, |r| resume(r).is_some_and(|at| (11.0..14.0).contains(&at))));
    let public = h.read(resume);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.toggle_private(cx);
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
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 16.0)));
    h.update(|r, cx| r.marker().hide_shown(1, cx));
    h.update(|r, cx| r.toggle_private(cx));
    h.keys("secondary-z");
    assert!(ticked(&mut h, |r| at(r).is_some_and(|at| at > 15.0)), "{:?}", h.read(at));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert_eq!(h.read(resume), public);
}

/// With the frames of the seek bar turned off, the bar says the time alone and asks for no frame.
/// One that was there goes as they are turned off.
#[gpui::test]
fn a_seek_bar_without_frames_asks_for_none(cx: &mut TestAppContext) {
    let Some((mut h, _)) = beside_a_film(cx) else { return };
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
            .hover_seek(Some(0.5), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].play.seek_preview.image.as_ref().map(|_| ())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.seek_frames = false, cx));
    assert!(h.read(|r| r.viewer.panes[1].play.seek_preview.image.is_none()), "let go of");
    let asked = probe::counted(Count::SeekRequests);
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
            .hover_seek(Some(0.8), cx);
    });
    assert_eq!(
        h.read(|r| (probe::counted(Count::SeekRequests), r.viewer.panes[1].play.seek_preview.at)),
        (asked, Some(0.8))
    );
}
