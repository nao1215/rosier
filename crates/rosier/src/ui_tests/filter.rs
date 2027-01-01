//! The filters over the sidebar's lists.

use super::*;
use crate::library::{KindFilter, Orientation};
use crate::ui::drawn_bounds;

/// A library of pictures and a book of every shape in two folders. One picture
/// is in a format whose header is not read.
fn shapes(cx: &mut TestAppContext) -> Harness {
    let dir = TempDir::new("shapes");
    let src = dir.0.join("Pictures");
    for (name, w, h) in [
        ("a/tall.png", 60, 90),
        ("a/tall.webp", 40, 90),
        ("a/wide.png", 90, 60),
        ("b/square.png", 60, 60),
        ("b/nearly.png", 62, 60),
        ("b/wide.jpg", 160, 60),
    ] {
        picture(&src.join(name), w, h, 7);
    }
    comic(&src.join("b/book.cbz"), (0..2).map(|k| png(60, 90, k * 60)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 7).then_some(())).is_some());
    h
}

fn names(h: &mut Harness) -> Vec<String> {
    h.read(|r| {
        let name = |&i: &EntryIx| r.base.lib.entries()[i].path.file_name().unwrap().to_string_lossy().into_owned();
        r.browser.tiles.shown().iter().map(name).collect()
    })
}

/// Waits until `want` is listed, as shapes come in.
fn lists(h: &mut Harness, want: &[&str]) {
    h.wait_for(|r| (r.browser.tiles.shown().len() == want.len() && r.base.ingest.sizes_left().is_none()).then_some(()));
    assert_eq!(names(h), want);
}

/// Each button opens its choices, and one of each filter goes together with the
/// other. The counts of the sidebar follow, and the choice lasts.
#[gpui::test]
fn the_filters_narrow_the_library(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    h.click("filter-orientation");
    assert!(drawn_bounds("filter-orientation-1").is_some() && drawn_bounds("filter-kind-1").is_none());
    h.click("filter-orientation-1");
    assert!(drawn_bounds("filter-orientation-1").is_none(), "closed");
    lists(&mut h, &["tall.png", "tall.webp", "book.cbz"]);
    let counts = |h: &mut Harness| {
        h.read(|r| {
            let n = r.browser.narrowed().unwrap();
            let folders = r.base.lib.side_folders()[0].iter().map(|f| n.folder(&f.path)).collect::<Vec<_>>();
            (n.all, n.source(0), folders, r.side_lists()[0].4)
        })
    };
    assert_eq!(counts(&mut h), (3, 3, vec![2, 1], 3));
    h.click("filter-kind");
    h.click("filter-kind-1");
    lists(&mut h, &["tall.png", "tall.webp"]);
    assert_eq!(counts(&mut h), (2, 2, vec![2, 0], 2));
    let mut h = h.restart(cx);
    assert_eq!(
        h.read(|r| (r.browser.listing().kind, r.browser.listing().orientation)),
        (KindFilter::Photos, Orientation::Tall)
    );
    lists(&mut h, &["tall.png", "tall.webp"]);
    for (k, want) in [(2, &["wide.png", "wide.jpg"][..]), (3, &["nearly.png", "square.png"][..])] {
        h.click("filter-orientation");
        h.click(&format!("filter-orientation-{k}"));
        lists(&mut h, want);
    }
    h.click("filter-orientation");
    h.click("filter-orientation-0");
    assert_eq!(names(&mut h).len(), 6);
    assert!(h.read(|r| r.browser.narrowed().is_none()));
}

/// The menu closes with its button, with Esc and with a press outside, which
/// opens no tile.
#[gpui::test]
fn a_filter_menu_closes(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    let open = || drawn_bounds("filter-kind-0").is_some();
    for close in ["button", "escape", "outside", "other"] {
        h.click("filter-kind");
        assert!(open(), "{close}");
        match close {
            "button" => h.click("filter-kind"),
            "escape" => h.keys("escape"),
            "outside" => {
                let at = point(px(700.0), px(300.0));
                h.cx.simulate_mouse_move(at, None, Modifiers::none());
                h.cx.simulate_click(at, Modifiers::none());
                h.settle();
            }
            _ => {
                h.click("filter-orientation");
                assert!(drawn_bounds("filter-orientation-0").is_some(), "the other opens at once");
            }
        }
        assert!(!open(), "{close}");
        assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "{close}");
        h.keys("escape");
    }
}

/// Turned by the user, a picture goes by the shape it is shown in.
#[gpui::test]
fn a_picture_turned_changes_sides(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    h.click("filter-orientation");
    h.click("filter-orientation-2");
    lists(&mut h, &["wide.png", "wide.jpg"]);
    let i = h.read(|r| r.base.lib.entries().named("a/wide.png")).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.marker().turn(0, 1, cx);
        r.screens().browse(None, cx);
    });
    assert_eq!(names(&mut h), ["wide.jpg"]);
    h.update(|r, cx| r.marker().turn(0, 3, cx));
}

/// The counts follow what is marked, and 5% either way is square.
#[gpui::test]
fn counts_follow_the_marks(cx: &mut TestAppContext) {
    let dir = TempDir::new("shapes-marks");
    let src = dir.0.join("Pictures");
    for (name, w, h) in [("a.png", 100, 105), ("b.png", 105, 100), ("c.png", 100, 106), ("d.png", 106, 100)] {
        picture(&src.join(name), w, h, 7);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.click("filter-orientation");
    h.click("filter-orientation-3");
    lists(&mut h, &["a.png", "b.png"]);
    let counts =
        |h: &mut Harness| h.read(|r| r.browser.narrowed().as_ref().map(|n| (n.lists.favorites, n.lists.hidden, n.all)));
    assert_eq!(counts(&mut h), Some((0, 0, 2)));
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[0], r.browser.tiles.shown()[1]));
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), a, cx);
        r.marker().toggle_hidden(b, cx);
    });
    assert_eq!(counts(&mut h), Some((1, 1, 1)));
}

/// The list changes at once with a mark that takes a file from it. The counts of the sidebar are
/// taken as that is drawn, with what was watched until then.
#[gpui::test]
fn a_mark_in_its_own_list_has_the_sidebar_count_again(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    h.click("filter-orientation");
    h.click("filter-orientation-1");
    lists(&mut h, &["tall.png", "tall.webp", "book.cbz"]);
    let i = h.read(|r| r.browser.tiles.shown()[0]);
    h.update(|r, cx| {
        r.browser.set_rating(On::test(), &mut r.base, i, 3, cx);
        r.marker().toggle_favorite(On::test(), i, cx);
    });
    for scope in [Scope::Rated, Scope::Favorites] {
        h.update(|r, cx| r.set_scope(scope.clone(), cx));
        h.update(|r, cx| {
            assert!(!r.browser.counts_are_old(r.base.record.revisions()), "drawn since");
            if scope == Scope::Rated {
                r.browser.set_rating(On::test(), &mut r.base, i, 4, cx);
            } else {
                r.marker().toggle_favorite(On::test(), i, cx);
            }
            assert!(r.browser.counts_are_old(r.base.record.revisions()), "{scope:?}");
        });
    }
}

/// The files come in as their shapes are read, in any order. The first one
/// listed is selected all the while, unless the user went to another.
#[gpui::test]
fn the_first_file_stays_selected_as_others_come_in(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    h.click("filter-orientation");
    h.click("filter-orientation-1");
    lists(&mut h, &["tall.png", "tall.webp", "book.cbz"]);
    for moved in [false, true] {
        let first = h.read(|r| r.browser.tiles.shown()[0]);
        let shape = h.update(|r, _| {
            let id = r.base.lib.entries()[first].id;
            let shape = r.base.lib.shapes_mut().remove(&id).unwrap();
            r.browser.tiles.deselect();
            r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
            shape
        });
        let second = h.read(|r| r.browser.tiles.shown()[0]);
        assert!(first != second && h.read(|r| r.browser.tiles.selected()) == Some(second));
        if moved {
            h.keys("right");
        }
        let at = h.read(|r| r.browser.tiles.selected());
        h.update(|r, cx| {
            let id = r.base.lib.entries()[first].id;
            r.base.lib.shapes_mut().insert(id, shape);
            r.browser.set_selected_first(false);
            r.queues().list_sizes(true, cx);
        });
        assert_eq!(h.read(|r| r.browser.selected_first()), !moved, "nobody chose the first one that came in");
        assert_eq!(h.read(|r| r.browser.tiles.selected()), if moved { at } else { Some(first) });
    }
}

/// A book read past its cover is counted under Continue once the library shows
/// again, with an orientation chosen too.
#[gpui::test]
fn a_book_begun_is_counted_with_an_orientation_chosen(cx: &mut TestAppContext) {
    let mut h = shapes(cx);
    h.click("filter-orientation");
    h.click("filter-orientation-1");
    lists(&mut h, &["tall.png", "tall.webp", "book.cbz"]);
    let begun = |h: &mut Harness| h.read(|r| r.browser.narrowed().unwrap().lists.continued);
    assert_eq!(begun(&mut h), 0);
    h.update(|r, cx| {
        let book = r.browser.tiles.shown()[2];
        let id = r.base.lib.entries()[book].id;
        let place = crate::db::Watch { duration: Some(9.0), position: 3.0, at: 5, finished: false };
        r.base.lib.watch_mut().insert(id, place);
        r.base.record.note(r.base.lib.a_place(id, place));
        r.browser.save_watch(&mut r.base);
        cx.notify();
    });
    h.settle();
    assert_eq!(begun(&mut h), 1);
    h.update(|r, cx| {
        let third = r.browser.tiles.shown()[2];
        r.marker().drop_from_continue(third, cx);
    });
    assert_eq!(begun(&mut h), 0, "taken off the list");
    let unfinished = |h: &mut Harness| h.read(|r| r.browser.narrowed().unwrap().lists.unfinished);
    h.update(|r, cx| {
        let id = r.base.lib.entries()[r.browser.tiles.shown()[2]].id;
        let read = crate::db::Watch { duration: Some(9.0), position: 0.0, at: 6, finished: true };
        r.base.lib.watch_mut().insert(id, read);
        r.base.record.note(r.base.lib.a_place(id, read));
        r.browser.save_watch(&mut r.base);
        cx.notify();
    });
    let before = unfinished(&mut h);
    h.update(|r, cx| {
        let third = r.browser.tiles.shown()[2];
        r.marker().unfinish(third, cx);
    });
    assert_eq!(unfinished(&mut h), before + 1, "not read to its end after all");
}

/// A picture left out by the filters is not selected any more. Enter opened it.
#[gpui::test]
fn a_tile_the_filters_leave_out_is_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("home");
    assert!(h.read(|r| r.browser.tiles.selected().is_some()));
    h.click("filter-kind");
    h.click("filter-kind-2");
    assert_eq!(
        h.read(|r| (r.browser.listing().kind, r.browser.tiles.selected())),
        (crate::library::KindFilter::Videos, None)
    );
}
