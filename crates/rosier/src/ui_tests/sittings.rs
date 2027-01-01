//! Longer sittings in which several features meet, as people have them.

use super::books::two_comics;
use super::opening::read_again;
use super::prompts::{found, prompted};
use super::stacks::{names, taken};
use super::video::{a_long_video, kept_place, stand_at};
use super::*;
use crate::library::{KindFilter, PaneSource};

/// A video sought in private mode, then its pane put away and brought back. The
/// place it had in public stays.
#[gpui::test]
fn a_place_from_private_mode_is_not_kept_after_the_pane_was_away(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    // In the second of two panes.
    h.update(|r, cx| {
        r.set_split(2, cx);
        let i = r.base.lib.find(&film).unwrap();
        r.play_in_pane(1, i, cx);
        let other = r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_1.jpg")).unwrap();
        r.play_in_pane(0, other, cx);
    });
    assert!(h.wait_frame(1));
    stand_at(&mut h, 1, 10.0);
    h.update(|r, cx| r.tick(cx));
    let before = kept_place(&mut h, &film).unwrap();
    h.keys("ctrl-shift-n");
    stand_at(&mut h, 1, 40.0);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    h.settle();
    h.update(|r, cx| r.set_split(2, cx));
    assert!(h.wait_frame(1));
    h.settle();
    h.update(|r, cx| (0..3).for_each(|_| r.tick(cx)));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    let after = kept_place(&mut h, &film).unwrap();
    assert!((after - before).abs() < 1.5, "{before} s, then {after} s");
}

/// Two copies of a video, paused at different places, are taken off Continue
/// watching. It does not come back until one plays on.
#[gpui::test]
fn two_paused_copies_do_not_bring_a_video_back(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    let i = h.read(|r| r.base.lib.find(&film)).unwrap();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_frame(1));
    stand_at(&mut h, 0, 20.0);
    stand_at(&mut h, 1, 35.0);
    h.update(|r, cx| r.tick(cx));
    h.update(|r, cx| r.marker().drop_from_continue(i, cx));
    h.update(|r, cx| (0..3).for_each(|_| r.tick(cx)));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    assert!(h.read(|r| r.base.lib.continue_entries().is_empty()));
}

/// The same comic in two panes. Changing how its margins show does not take the
/// page of the pane left at the cover for the last one read.
#[gpui::test]
fn margins_do_not_change_the_page_read_last(cx: &mut TestAppContext) {
    let (mut h, a, _) = two_comics(cx);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| p.reading.book.is_some()).then_some(())).is_some());
    let one = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        (0..2).for_each(|ix| {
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
                    ix,
                )
                .set_layout(Some(one), cx);
        });
    });
    h.settle();
    h.update(|r, cx| {
        (0..3).for_each(|_| {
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
        r.tick(cx);
    });
    h.settle();
    assert_eq!(
        h.read(|r| (r.viewer.panes[0].reading.page, r.viewer.panes[1].reading.page, r.base.lib.resume_page(a))),
        (3, 0, Some(3))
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
            .crop(cx);
    });
    h.settle();
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.base.lib.resume_page(a)), Some(3));
}

/// A comic taken off Continue watching while its pane is away stays off as the
/// pane comes back.
#[gpui::test]
fn a_pane_coming_back_does_not_bring_a_comic_back(cx: &mut TestAppContext) {
    let (mut h, a, b) = two_comics(cx);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, b, cx);
        r.play_in_pane(1, a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| p.reading.book.is_some()).then_some(())).is_some());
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
                1,
            )
            .by_hand(1, cx);
        r.tick(cx);
    });
    h.settle();
    assert!(h.read(|r| r.base.lib.continue_entries().contains(&a)));
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        r.marker().drop_from_continue(a, cx);
        r.set_split(2, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].reading.book.is_some().then_some(())).is_some());
    h.settle();
    h.update(|r, cx| r.tick(cx));
    assert!(!h.read(|r| r.base.lib.continue_entries().contains(&a)));
    // A page turned there counts.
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
            .by_hand(1, cx);
        r.tick(cx);
    });
    assert!(h.read(|r| r.base.lib.continue_entries().contains(&a)));
}

/// A camera's JPEG that arrives after its RAW file takes its place in the list on
/// screen, and the pictures after it still join.
#[gpui::test]
fn a_jpeg_that_comes_after_its_raw_takes_its_place(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.JPG", at), ("b.CR2", at)]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[0], cx));
    h.settle();
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    for (name, list) in [("b.JPG", &["a.JPG", "b.JPG"][..]), ("c.JPG", &["a.JPG", "b.JPG", "c.JPG"])] {
        std::fs::write(src.join(name), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
        read_again(&mut h);
        assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), list, "after {name}");
    }
}

/// A comic with a wide page, its halves apart in one pane. Vertical scroll chosen in
/// the other has whole pages in both.
#[gpui::test]
fn vertical_scroll_puts_halves_together_in_every_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/wide.cbz");
    comic(&path, (0..4).map(|k| png(if k == 1 { 120 } else { 60 }, 90, k * 20)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().ok()?)).unwrap();
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(0, i, cx);
        r.play_in_pane(1, i, cx);
    });
    let both = |r: &Rosier| r.viewer.panes.iter().all(|p| p.reading.book.is_some()).then_some(());
    assert!(h.wait_for(both).is_some());
    let one = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
    h.update(|r, cx| {
        (0..2).for_each(|ix| {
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
                    ix,
                )
                .set_layout(Some(one), cx);
        });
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
    h.settle();
    let pages = |h: &mut Harness| {
        h.read(|r| r.viewer.panes.iter().map(|p| p.reading.book.as_ref().unwrap().len()).collect::<Vec<_>>())
    };
    assert_eq!(pages(&mut h), [5, 5]);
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
            .set_layout(Some(rosier_media::book::Layout { vertical: true, ..one }), cx);
    });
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
            .by_hand(1, cx);
    });
    h.settle();
    let layouts = h.read(|r| r.viewer.panes.iter().map(|p| p.reading.layout.unwrap().vertical).collect::<Vec<_>>());
    let expected: Vec<usize> = layouts.iter().map(|&vertical| if vertical { 4 } else { 5 }).collect();
    assert_eq!(pages(&mut h), expected, "vertical {layouts:?}");
}

/// A picture made while the search in prompts is on screen joins the list of the
/// viewer once its prompt is read.
#[gpui::test]
fn a_picture_made_meanwhile_joins_the_search(cx: &mut TestAppContext) {
    let dir = TempDir::new("prompt-arrives");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    for n in ["01.png", "02.png"] {
        prompted(&src.join(n), "saffron fields");
    }
    let mut h = Harness::open_in(cx, dir, vec![src.clone()]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 2).then_some(())).is_some());
    h.update(|r, cx| r.set_settings(|s| s.search_prompts ^= true, cx));
    assert_eq!(found(&mut h, "saffron"), ["01.png", "02.png"]);
    h.update(|r, cx| r.open(r.browser.tiles.shown()[1], cx));
    prompted(&src.join("03.png"), "saffron again");
    prompted(&src.join("04.png"), "a whale");
    read_again(&mut h);
    assert!(
        h.wait_for(|r| (r.base.ingest.prompts_left().is_none() && r.browser.tiles.shown().len() == 3).then_some(()))
            .is_some()
    );
    h.settle();
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["01.png", "02.png", "03.png"]);
}

/// Favorites opened with only the pictures shown stay pictures when a video is made
/// a favorite in another pane.
#[gpui::test]
fn favorite_pictures_take_no_video(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let clip = h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/clip.webm"), &clip).unwrap();
    read_again(&mut h);
    let video = h.read(|r| r.base.lib.find(&clip)).unwrap();
    h.update(|r, cx| {
        let pictures: Vec<EntryIx> = r
            .base
            .lib
            .entries()
            .numbers()
            .filter(|&i| r.base.lib.entries()[i].kind == rosier_media::media::Kind::Image)
            .take(2)
            .collect();
        pictures.iter().for_each(|&i| r.marker().toggle_favorite(On::test(), i, cx));
        r.set_scope(Scope::Favorites, cx);
        r.browser.filter_kind(KindFilter::Photos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(r.browser.tiles.shown()[1], cx);
        r.set_split(2, cx);
        r.marker().toggle_favorite(On::test(), video, cx);
    });
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), 2);
    assert!(h.read(|r| !r.viewer.panes[0].items.contains(&video)));
    // After a restart too.
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), video, cx));
    let mut h = h.restart(cx);
    h.settle();
    let video = h.read(|r| r.base.lib.find(&clip)).unwrap();
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), video, cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), 2);
}

/// Favorites opened with only the wide pictures shown take in no tall one after a restart either.
#[gpui::test]
fn wide_favorites_take_no_tall_one_after_a_restart(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let find = |h: &mut Harness, name: &str| h.wait_for(|r| r.base.lib.find(&root.join(name))).unwrap();
    let wide = find(&mut h, "img_1.jpg");
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), wide, cx);
        r.set_scope(Scope::Favorites, cx);
        r.browser.filter_orientation(crate::library::Orientation::Wide);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.queues().read_shapes(cx);
    });
    // Once its shape is read.
    let listed =
        |r: &Rosier| (r.browser.tiles.shown() == [wide] && !r.base.ingest.reads("picture sizes")).then_some(());
    assert!(h.wait_for(listed).is_some());
    h.settle();
    h.update(|r, cx| r.open(wide, cx));
    assert!(h.wait_frame(0));
    let mut h = h.restart(cx);
    h.settle();
    let tall = find(&mut h, "day2/late.jpg");
    let wide = find(&mut h, "img_1.jpg");
    assert!(h.wait_for(|r| (r.viewer.panes[0].items == [wide]).then_some(())).is_some());
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), tall, cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), [wide]);
}

/// A hidden picture opened from the file manager stays on screen as other files come
/// into the library.
#[gpui::test]
fn a_hidden_picture_asked_for_stays_as_others_come(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.read(|r| r.base.lib.find(&file)).unwrap();
    h.update(|r, cx| {
        r.marker().toggle_tile_hidden(i, cx);
        r.set_scope(Scope::Hidden, cx);
        r.set_scope(Scope::All, cx);
    });
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    let on = |h: &mut Harness| {
        h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf))
    };
    assert_eq!(on(&mut h), Some(file.clone()));
    picture(&h._dir.0.join("Pictures/pngs/new.png"), 20, 20, 4);
    read_again(&mut h);
    assert_eq!(on(&mut h), Some(file.clone()));
    // Also when it is not the one on screen.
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
    picture(&h._dir.0.join("Pictures/pngs/newer.png"), 20, 20, 5);
    read_again(&mut h);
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
    h.settle();
    assert_eq!(on(&mut h), Some(file));
}

/// A picture from outside given in private mode leaves no thumbnail, nor do those
/// beside it, also once the mode is over.
#[gpui::test]
fn a_file_given_in_private_mode_leaves_no_thumbnail(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Elsewhere");
    for n in ["one.png", "two.png"] {
        picture(&dir.join(n), 60, 40, 3);
    }
    let dir = dir.canonicalize().unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("one.png")],
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.keys("ctrl-shift-n");
    assert!(h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &dir.join("two.png"))));
    // Given again in public, they are as any other.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("one.png")],
            None,
            cx,
        );
    });
    assert!(!h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &dir.join("two.png"))));
}

/// The video's pane is put away in private mode, and comes back after it.
#[gpui::test]
fn a_pane_put_away_in_private_mode_keeps_the_place_from_before(cx: &mut TestAppContext) {
    let Some((mut h, film)) = a_long_video(cx, "film.webm") else { return };
    h.update(|r, cx| {
        r.set_split(2, cx);
        let i = r.base.lib.find(&film).unwrap();
        r.play_in_pane(1, i, cx);
        let other = r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_1.jpg")).unwrap();
        r.play_in_pane(0, other, cx);
    });
    assert!(h.wait_frame(1));
    stand_at(&mut h, 1, 10.0);
    h.update(|r, cx| r.tick(cx));
    let before = kept_place(&mut h, &film).unwrap();
    h.keys("ctrl-shift-n");
    stand_at(&mut h, 1, 40.0);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    h.keys("ctrl-shift-n");
    h.update(|r, cx| r.set_split(2, cx));
    assert!(h.wait_frame(1));
    h.settle();
    h.update(|r, cx| (0..3).for_each(|_| r.tick(cx)));
    h.update(|r, _| r.viewer.panes.note_video_places(&mut r.base.lib, &mut r.base.record));
    let after = kept_place(&mut h, &film).unwrap();
    assert!((after - before).abs() < 1.5, "{before} s, then {after} s");
}

/// A picture of a folder given in private mode, in a folder around one of the
/// library's. The library's own is no secret for that.
#[gpui::test]
fn a_private_look_beside_the_library_leaves_the_library_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let own = h.read(|r| r.base.lib.sources()[0].path.clone());
    let around = own.parent().unwrap().to_path_buf();
    picture(&around.join("loose.png"), 20, 20, 1);
    picture(&own.join(".private/a.png"), 20, 20, 2);
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[around.join("loose.png")],
            None,
            cx,
        );
    });
    h.settle();
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[own.join(".private/a.png")],
            None,
            cx,
        );
    });
    h.settle();
    h.keys("ctrl-shift-n");
    let private = |h: &mut Harness, f: PathBuf| h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &f));
    assert!(private(&mut h, around.join("loose.png")) && private(&mut h, own.join(".private/b.png")));
    assert!(!private(&mut h, own.join("trip/img_1.jpg")));
}

/// A picture of a folder read page by page, written over while it is on screen.
#[gpui::test]
fn one_page_shows_the_new_picture_when_it_is_written_over(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    h.update(|r, cx| r.play_in_pane(0, r.base.lib.find(&file).unwrap(), cx));
    let one = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: false };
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
            .set_layout(Some(one), cx);
    });
    h.settle();
    let before = h.read(|r| r.viewer.panes[0].view.full);
    picture(&file, 200, 77, 9);
    read_again(&mut h);
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (200, 77), "it was {before:?}");
}

/// The same pictures from outside given again, one of them written over since.
#[gpui::test]
fn a_file_given_again_is_as_it_is_now(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let files = ["one.png", "two.png"].map(|n| h._dir.0.join("Elsewhere").join(n));
    files.iter().for_each(|f| picture(f, 60, 40, 3));
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    assert!(h.wait_frame(0));
    h.settle();
    picture(&files[0], 90, 77, 5);
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (90, 77)).then_some(())).is_some());
}

/// Two RAW files of one photo give way to the JPEG that comes after them, once.
#[gpui::test]
fn two_raw_files_give_way_to_one_jpeg(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.JPG", at), ("b.CR2", at), ("b.DNG", at)]);
    h.update(|r, cx| {
        r.base.settings.stack_bursts = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(r.browser.tiles.shown()[1], cx);
    });
    h.settle();
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    for name in ["b.JPG", "c.JPG"] {
        std::fs::write(src.join(name), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
        read_again(&mut h);
    }
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["a.JPG", "b.JPG", "c.JPG"]);
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].current().into_iter().collect()), ["b.JPG"]);
}

/// The same pictures from outside given again to a pane that shows them, where one
/// was written over since. It is new at once, and as the user steps back to it.
#[gpui::test]
fn a_file_given_again_shows_no_old_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let own = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_1.jpg"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, own, cx));
    assert!(h.wait_frame(0));
    h.settle();
    let files = ["a.png", "b.png"].map(|n| h._dir.0.join("Elsewhere").join(n));
    files.iter().for_each(|f| picture(f, 60, 40, 3));
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (60, 40)).then_some(())).is_some());
    h.settle();
    picture(&files[0], 90, 77, 5);
    h.update(|r, cx| {
        r.viewer.dropped(r.base.record.private(), &mut r.base.input, &mut r.base.ingest, &files, None, cx);
    });
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (90, 77));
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
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (90, 77));
}

/// A file whose name starts with a dot, given in private mode. A file beside it given
/// in public does not bring it along, and brings those made since.
#[gpui::test]
fn a_dot_file_given_before_stays_out_of_its_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Elsewhere");
    picture(&dir.join("b.png"), 60, 40, 3);
    picture(&dir.join(".secret.png"), 60, 40, 3);
    let dir = dir.canonicalize().unwrap();
    let shown = |h: &mut Harness| names(h, |r| r.viewer.panes[0].items.clone());
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join(".secret.png")],
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(shown(&mut h), [".secret.png", "b.png"]);
    h.keys("ctrl-shift-n");
    // Known since the folder was looked at.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("b.png")],
            None,
            cx,
        );
    });
    h.settle();
    assert_eq!(shown(&mut h), ["b.png"]);
    assert!(h.read(|r| r.base.record.private().in_private_source(&r.base.lib, &dir.join(".secret.png"))
        && !r.base.record.private().in_private_source(&r.base.lib, &dir.join("b.png"))));
    picture(&dir.join("c.png"), 60, 40, 3);
    picture(&dir.join("d.png"), 60, 40, 3);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join("c.png")],
            None,
            cx,
        );
    });
    h.settle();
    assert_eq!(shown(&mut h), ["b.png", "c.png", "d.png"]);
    // Asked for again, it is there.
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join(".secret.png")],
            None,
            cx,
        );
    });
    h.settle();
    assert_eq!(shown(&mut h), [".secret.png", "b.png", "c.png", "d.png"]);
}

/// A file whose name starts with a dot, given in private mode, then its folder dropped in
/// the same mode. The grid of the folder leaves it out, and so does a pane opened from it.
#[gpui::test]
fn a_dot_file_given_in_private_stays_out_of_its_folder_dropped_after(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Elsewhere");
    picture(&dir.join("b.png"), 60, 40, 3);
    picture(&dir.join(".secret.png"), 60, 40, 3);
    let dir = dir.canonicalize().unwrap();
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[dir.join(".secret.png")],
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.settle();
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
    h.settle();
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert_eq!(names(&mut h, |r| r.browser.tiles.shown().to_vec()), ["b.png"]);
    h.update(|r, cx| {
        let tile = r.browser.tiles.shown()[0];
        r.open(tile, cx);
    });
    h.settle();
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["b.png"]);
}

/// A picture opened while hidden, shown again, then hidden with Delete. It stays away
/// as the library changes.
#[gpui::test]
fn a_picture_hidden_again_does_not_come_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.read(|r| r.base.lib.find(&file)).unwrap();
    h.update(|r, cx| {
        r.marker().toggle_tile_hidden(i, cx);
        r.set_scope(Scope::Hidden, cx);
    });
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            None,
            cx,
        );
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.screens().browse(None, cx));
    h.update(|r, cx| r.marker().toggle_tile_hidden(i, cx));
    h.update(|r, cx| r.go_split(cx));
    h.settle();
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    h.settle();
    assert!(!names(&mut h, |r| r.viewer.panes[0].items.clone()).contains(&"img_2.jpg".to_string()));
    picture(&h._dir.0.join("Pictures/pngs/new.png"), 20, 20, 4);
    read_again(&mut h);
    assert!(!names(&mut h, |r| r.viewer.panes[0].items.clone()).contains(&"img_2.jpg".to_string()));
}

/// Two pictures side by side, the second a RAW file. The JPEG that comes after it is
/// read in its place at once.
#[gpui::test]
fn a_spread_shows_the_jpeg_that_comes_after_its_raw(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.jpg", at), ("b.CR2", at), ("c.jpg", at)]);
    h.update(|r, cx| {
        r.base.settings.stack_bursts = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(r.browser.tiles.shown()[0], cx);
    });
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
    h.settle();
    let pair = |h: &mut Harness| -> Vec<String> {
        let files = h.read(|r| r.viewer.panes[0].pages(&r.base.lib).pair_shown()).unwrap();
        files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect()
    };
    assert_eq!(pair(&mut h), ["a.jpg", "b.CR2"]);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let loads = probe::counted(Count::Loads);
    std::fs::write(src.join("b.jpg"), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
    read_again(&mut h);
    assert_eq!(pair(&mut h), ["a.jpg", "b.jpg"]);
    assert!(probe::counted(Count::Loads) > loads, "the spread was not read again");
}

/// A JPEG that stood for a RAW file is deleted. The RAW file is shown in its place, in
/// a pane put away too.
#[gpui::test]
fn a_raw_takes_over_from_its_deleted_jpeg(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.CR2", at)]);
    h.update(|r, cx| {
        r.open(r.browser.tiles.shown()[0], cx);
        r.set_split(2, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    h.settle();
    let i = h.read(|r| r.viewer.panes[0].current()).unwrap();
    h.update(|r, cx| {
        r.screens().browse(Some(1), cx);
        r.open(i, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    h.settle();
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    std::fs::write(src.join("a.jpg"), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
    read_again(&mut h);
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["a.jpg"]);
    let loads = probe::counted(Count::Loads);
    std::fs::remove_file(src.join("a.jpg")).unwrap();
    read_again(&mut h);
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["a.CR2"]);
    assert!(h.read(|r| r.base.nav.in_player() && probe::counted(Count::Loads) > loads));
    h.update(|r, cx| r.set_split(2, cx));
    h.settle();
    assert_eq!(names(&mut h, |r| r.viewer.panes[1].items.clone()), ["a.CR2"]);
}

/// A comic whose pages were listed as rosier started, replaced before it is opened. It
/// has the pages it has now.
#[gpui::test]
fn a_comic_replaced_since_the_start_has_its_new_pages(cx: &mut TestAppContext) {
    let (mut h, _, b) = two_comics(cx);
    let path = h.read(|r| r.base.lib.entries()[b].path.clone());
    let db_path = h._dir.0.join("data/rosier.db");
    let early = crate::viewer::Early::start(std::slice::from_ref(&path), &db_path);
    assert!(early.is_some());
    // Listed by now.
    std::thread::sleep(Duration::from_millis(300));
    comic(&path, (1..=9).map(|k| png(60, 90, k * 20)));
    read_again(&mut h);
    h.update(|r, cx| {
        r.viewer.set_early(early);
        r.play_in_pane(0, r.base.lib.find(&path).unwrap(), cx);
    });
    let pages = h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|b| b.len()));
    assert_eq!(pages, Some(9));
}

/// A file given while the library is read for the first time, as the Finder does right
/// after the start. The last session does not come back over it.
#[gpui::test]
fn a_file_given_as_rosier_starts_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    h.update(|r, cx| r.play_in_pane(0, r.base.lib.find(&trip.join("img_1.jpg")).unwrap(), cx));
    assert!(h.wait_frame(0));
    h.settle();
    let dir = h.close();
    cx.executor().allow_parking();
    let db_path = dir.0.join("data/rosier.db");
    let file = trip.join("img_3.jpg");
    let window = cx.add_window(|_, cx| {
        let mut r = Rosier::new(db_path, Vec::new(), None, cx);
        if r.base.window.registers_app() {
            r.base.window.toggle_registering();
        }
        assert!(r.base.ingest.last_session().is_some());
        r.viewer.open_given(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            cx,
        );
        r
    });
    let view = window.root(cx).unwrap();
    let mut h = Harness { view, cx: VisualTestContext::from_window(window.into(), cx), _dir: dir };
    assert!(h.wait_frame(0));
    h.settle();
    assert!(h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading()).then_some(())).is_some());
    let on = h.read(|r| r.viewer.panes[0].current().and_then(|i| r.base.lib.path(i)).map(Path::to_path_buf));
    assert_eq!(on, Some(file));
}

/// A turned picture is deleted, and another file of its name is opened before the
/// library is read. That one is upright.
#[gpui::test]
fn a_new_file_of_a_turned_ones_name_is_upright(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    h.update(|r, cx| r.play_in_pane(0, r.base.lib.find(&file).unwrap(), cx));
    assert!(h.wait_frame(0));
    h.keys("ctrl-r");
    h.settle();
    assert_eq!(rosier_media::turn::of(&file), 1);
    std::fs::remove_file(&file).unwrap();
    read_again(&mut h);
    picture(&file, 90, 40, 8);
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&file),
            None,
            cx,
        );
    });
    h.settle();
    assert_eq!(rosier_media::turn::of(&file), 0);
    assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (90, 40)).then_some(())).is_some());
}

/// A picture turned in one pane is turned in the others too, where it is a page of a
/// column, also below the first, or the second of two side by side.
#[gpui::test]
fn a_picture_is_turned_in_every_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let file = trip.join("img_3.jpg");
    picture(&file, 80, 30, 3);
    read_again(&mut h);
    h.update(|r, cx| {
        r.set_split(4, cx);
        let first = r.base.lib.find(&trip.join("img_2.jpg")).unwrap();
        r.play_in_pane(1, first, cx);
        r.play_in_pane(2, first, cx);
        r.play_in_pane(0, r.base.lib.find(&file).unwrap(), cx);
    });
    let layout = |spread, vertical| Some(rosier_media::book::Layout { spread, vertical, rtl: false, cover: false });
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
            .set_layout(layout(false, true), cx);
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
                2,
            )
            .set_layout(layout(true, false), cx);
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
    assert!(h.wait_frame(0));
    h.settle();
    let page = |h: &mut Harness| {
        h.read(|r| r.viewer.panes[1].reading.column.pages.iter().find(|s| s.path == file).map(|s| s.full))
    };
    let pair = |h: &mut Harness| h.read(|r| r.viewer.panes[2].view.full);
    let before = pair(&mut h);
    assert_eq!(page(&mut h), Some((80, 30)));
    assert!(h.read(|r| r.viewer.panes[2].pages(&r.base.lib).pair_shown()).unwrap().contains(&file));
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (30, 80));
    assert_eq!(page(&mut h), Some((30, 80)));
    assert_ne!(pair(&mut h), before);
}

/// Favorites opened, then the library back on everything. The next start has the
/// favorites alone in that pane.
#[gpui::test]
fn favorites_come_back_as_favorites(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let files = ["trip/img_1.jpg", "trip/img_3.jpg"];
    h.update(|r, cx| {
        for f in files {
            let i = r.base.lib.find(&r.base.lib.sources()[0].path.join(f)).unwrap();
            r.marker().toggle_favorite(On::test(), i, cx);
        }
        r.set_scope(Scope::Favorites, cx);
        r.open(r.browser.tiles.shown()[0], cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.set_scope(Scope::All, cx);
        r.go_split(cx);
    });
    h.settle();
    let mut h = h.restart(cx);
    h.settle();
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["img_1.jpg", "img_3.jpg"]);
}

/// Whether pane `ix`'s column has all it wants.
fn column_is_whole(h: &mut Harness, ix: usize) -> bool {
    h.read(|r| {
        let want = r.viewer.panes.pages(&r.base.lib, ix).and_then(|p| p.column().wanted(&r.base.settings)).unwrap();
        want.iter().all(|(e, _)| r.viewer.panes[ix].reading.column.pages.iter().any(|s| s.path == e.path))
    })
}

fn column() -> Option<rosier_media::book::Layout> {
    Some(rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false })
}

/// A picture hidden in one pane, and shown again, with the same folder as a column in
/// another. The column has the pages that move up, and the one that is back.
#[gpui::test]
fn a_column_beside_fills_up_when_a_picture_is_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let trip = h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    for k in 5..12 {
        picture(&trip.join(format!("img_{k:02}.jpg")), 160, 90, k);
    }
    read_again(&mut h);
    h.update(|r, cx| {
        r.set_split(2, cx);
        let find = |r: &Rosier, k: usize| r.base.lib.items_for(&PaneSource::Folder(trip.clone()))[k];
        r.play_in_pane(1, find(r, 0), cx);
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
            .set_layout(column(), cx);
        r.play_in_pane(0, find(r, 1), cx);
    });
    h.settle();
    assert!(column_is_whole(&mut h, 1));
    h.update(|r, cx| r.marker().hide_shown(0, cx));
    h.settle();
    assert!(column_is_whole(&mut h, 1), "hidden");
    h.update(|r, cx| r.marker().unhide_last(cx));
    h.settle();
    assert!(column_is_whole(&mut h, 1), "shown again");
}

/// The JPEG of a RAW file further down a column takes its place, and is read.
#[gpui::test]
fn a_column_reads_the_jpeg_that_takes_a_raws_place(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = taken(cx, &[("a.jpg", at), ("b.CR2", at), ("c.jpg", at)]);
    h.update(|r, cx| {
        r.base.settings.stack_bursts = false;
        r.browser.reshow(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        r.open(r.browser.tiles.shown()[0], cx);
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
            .set_layout(column(), cx);
    });
    h.settle();
    assert!(column_is_whole(&mut h, 0));
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    std::fs::write(src.join("b.jpg"), rosier_media::camera::tests::jpeg_taken_at(at)).unwrap();
    read_again(&mut h);
    assert_eq!(names(&mut h, |r| r.viewer.panes[0].items.clone()), ["a.jpg", "b.jpg", "c.jpg"]);
    assert!(column_is_whole(&mut h, 0));
}

/// The favorites as a column in one pane and side by side in another. One added or
/// taken out elsewhere is read there at once.
#[gpui::test]
fn favorites_read_as_pages_follow_what_is_added(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let find = |h: &mut Harness, k: usize| {
        h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join(format!("trip/img_{k}.jpg"))).unwrap())
    };
    let i: Vec<EntryIx> = (0..5).map(|k| find(&mut h, k)).collect();
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), i[0], cx);
        r.set_scope(Scope::Favorites, cx);
        r.set_split(2, cx);
        r.play_in_pane(0, i[0], cx);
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
            .set_layout(column(), cx);
        r.set_scope(Scope::Favorites, cx);
        r.play_in_pane(1, i[0], cx);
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
            .set_layout(Some(rosier_media::book::Layout { vertical: false, spread: true, ..column().unwrap() }), cx);
    });
    h.settle();
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.source == Some(PaneSource::Favorites))));
    let alone = h.read(|r| r.viewer.panes[1].view.full);
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), i[1], cx));
    h.settle();
    assert!(column_is_whole(&mut h, 0), "added");
    assert_eq!(h.read(|r| r.viewer.panes[1].pages(&r.base.lib).pair_shown().unwrap().len()), 2);
    assert_ne!(h.read(|r| r.viewer.panes[1].view.full), alone);
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), i[1], cx));
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[1].view.full), alone);
}
