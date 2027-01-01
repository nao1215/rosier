//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use super::*;

#[gpui::test]
fn delete_hides_the_picture_and_goes_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let hidden = |r: &Rosier| list.iter().copied().filter(|&i| r.base.lib.is_hidden(i)).collect::<Vec<_>>();
    let first = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.keys("delete");
    assert_eq!(h.read(hidden), [first]);
    let second = h.read(|r| r.viewer.panes[0].current().unwrap());
    assert_eq!(second, list[1]);
    // Pressed again before the next picture shows, nothing; then that one.
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == second))
            .is_some()
    );
    h.keys("delete");
    assert_eq!(h.read(hidden), [first, second]);
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (hidden(r), r.viewer.panes[0].current())), (vec![first], Some(second)));
    // Only the last one comes back.
    h.keys("secondary-z");
    assert_eq!(h.read(hidden), [first]);
    assert_eq!(h.read(|r| r.viewer.panes[0].items.len()), list.len() - 1);
}

/// A picture renamed in case only after it was hidden comes back with the undo, whether a scan or
/// a read of the library brings its name.
#[gpui::test]
fn a_hidden_picture_renamed_in_case_comes_back(cx: &mut TestAppContext) {
    for scan in [true, false] {
        renamed_while_hidden(cx, scan);
    }
}

fn renamed_while_hidden(cx: &mut TestAppContext, scan: bool) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let old = h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf());
    let new = old.with_file_name("IMG_1.jpg");
    h.keys("delete");
    h.settle();
    probe::hold_rescans(true);
    std::fs::rename(&old, &new).unwrap();
    let (db, source) = h.read(|r| (r.base.home.db().to_path_buf(), r.base.lib.sources()[0].clone()));
    let found = crate::db::sync_source_with(&mut crate::db::open(&db).unwrap(), &source, true).unwrap();
    assert_eq!(found.renamed.len(), 1);
    h.update(|r, cx| {
        probe::hold_rescans(false);
        if scan {
            r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx);
        } else {
            r.load_library(Vec::new(), cx);
        }
    });
    let i = h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading())).unwrap();
    assert!(h.read(|r| r.base.lib.is_hidden(i)));
    h.keys("secondary-z");
    assert!(h.read(|r| !r.base.lib.is_hidden(r.base.lib.find(&new).unwrap())));
}

/// The filmstrip would cover the note, and moving to its button brings the bars
/// up.
#[gpui::test]
fn the_undo_button_stays_put_while_the_bars_come_up(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let first = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.keys("delete");
    let place = |name: &str| crate::ui::floating().into_iter().find(|(n, _)| n == name).map(|(_, b)| b);
    let before = place("undo-hide").expect("the note is there");
    // A move on the way to it brings the bars up.
    let on_the_way = before.center() - point(px(0.0), px(120.0));
    h.cx.simulate_mouse_move(on_the_way, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.bar_visible(&r.base.tagging, 0)));
    assert_eq!(place("undo-hide"), Some(before));
    assert_eq!(place("filmstrip"), None);
    h.cx.simulate_click(before.center(), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.base.lib.is_hidden(first), r.viewer.panes[0].current())), (false, Some(first)));
    assert_eq!(place("undo-hide"), None);
}

/// Held down the key repeats, and would hide one file after another.
#[gpui::test]
fn delete_held_hides_one_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete");
    let second = h.read(|r| r.viewer.panes[0].current().unwrap());
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == second))
            .is_some()
    );
    let keystroke = gpui::Keystroke::parse("delete").unwrap();
    h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: true, prefer_character_input: false });
    h.settle();
    assert!(!h.read(|r| r.base.lib.is_hidden(second)));
}

fn hidden(h: &mut Harness) -> Vec<EntryIx> {
    h.read(|r| r.base.lib.entries().numbers().filter(|&i| r.base.lib.is_hidden(i)).collect())
}

/// The last one leaves the pane empty, and rosier goes back to the library with
/// the note, from where it still comes back.
#[gpui::test]
fn the_only_file_comes_back_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let one = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| {
        r.browser.set_shown(vec![one]);
        r.open(one, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete");
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert_eq!(hidden(&mut h), [one]);
    assert!(!h.read(|r| r.browser.tiles.shown().contains(&one)), "it left the library's list");
    assert!(crate::ui::floating().iter().any(|(n, _)| n == "undo-hide"));
    h.keys("secondary-z");
    assert!(hidden(&mut h).is_empty());
    assert_eq!(h.read(|r| r.browser.tiles.selected()), Some(one));

    // Beside another pane, the emptied one plays it again.
    h.keys("2");
    h.update(|r, cx| {
        let other = r.browser.tiles.shown()[4];
        r.play_in_pane(1, other, cx);
        r.play_in_pane(0, one, cx);
        r.viewer.panes[0].replace_items(vec![one], None, Some(0), true, Some);
    });
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == one))
            .is_some()
    );
    h.keys("delete");
    assert_eq!(
        h.read(|r| (r.base.nav.screen(), r.viewer.panes[0].current(), r.viewer.panes.focused())),
        (Screen::Split, None, 0)
    );
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[0].current())), (Screen::Split, Some(one)));
}

/// The note belongs to the pane, not to its number, and the other pane goes
/// past the hidden file as well.
#[gpui::test]
fn undo_leaves_the_next_file_of_the_name_hidden(cx: &mut TestAppContext) {
    let dir = TempDir::new("next-of-the-name");
    let src = dir.0.join("Pictures");
    for k in 0..4 {
        picture(&src.join(format!("{k}.png")), 20 + k, 20, k as u8 * 40);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (a, b) = (src.join("0.png"), src.join("1.png"));
    let of = |h: &mut Harness, path: &Path| h.read(|r| r.base.lib.find(path)).unwrap();
    let (first, second) = (of(&mut h, &a), of(&mut h, &b));
    h.update(|r, _| {
        let marked = r.base.lib.toggle_hidden(second);
        r.base.keep(marked);
    });
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    assert!(h.wait_frame(0));
    h.keys("delete");
    assert!(h.read(|r| r.base.lib.is_hidden(first)));
    std::fs::remove_file(&a).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&a).is_none().then_some(())).is_some());
    std::fs::rename(&b, &a).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let now = h.wait_for(|r| r.base.lib.find(&a)).unwrap();
    assert!(h.read(|r| r.base.lib.is_hidden(now)));
    h.keys("ctrl-z");
    assert!(h.read(|r| r.base.lib.is_hidden(now)));
}

#[gpui::test]
fn undo_goes_to_the_pane_it_came_from(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[5], r.browser.tiles.shown()[7]));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(1, b, cx);
        r.play_in_pane(0, a, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.items.contains(&a))), "one folder");
    h.keys("delete");
    assert_eq!(hidden(&mut h), [a]);
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| !p.items.contains(&a))));
    assert_eq!(h.read(|r| r.viewer.panes[1].current()), Some(b));
    // The second pane alone takes the first place. Its own list has the file
    // again, and it stays on what it shows.
    h.keys("tab 1");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(b));
    h.keys("secondary-z");
    assert!(hidden(&mut h).is_empty());
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    assert_eq!((h.read(|r| r.viewer.panes[0].current()), list.contains(&a)), (Some(b), true));
    assert!(list.is_sorted());
}

/// A file in the list of hidden ones is hidden already: Delete leaves it, and
/// there is nothing to take back.
#[gpui::test]
fn a_hidden_file_stays_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let one = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| {
        r.marker().toggle_hidden(one, cx);
        r.set_scope(Scope::Hidden, cx);
        r.open(one, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete secondary-z");
    assert_eq!(hidden(&mut h), [one]);
}

/// Hidden from a shuffled list, the others are in their own order again once
/// the shuffle ends.
#[gpui::test]
fn the_order_from_before_a_shuffle_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // Past the file that cannot be read, which would be the first of its pair.
    h.keys("right right right enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let list = h.read(|r| r.viewer.panes[0].items.clone());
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
    h.keys("r r");
    assert_eq!(h.read(|r| r.viewer.panes[0].unshuffled.clone()).as_ref(), Some(&list));
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let one = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.keys("delete");
    let rest: Vec<EntryIx> = list.iter().copied().filter(|&i| i != one).collect();
    assert_eq!(h.read(|r| r.viewer.panes[0].unshuffled.clone()), Some(rest));
    h.keys("secondary-z");
    assert_eq!(h.read(|r| r.viewer.panes[0].unshuffled.clone()), Some(list));
}

/// The RAW file goes and comes back with its JPEG, but not one hidden before.
/// With another folder in the pane since, its list is left alone.
#[gpui::test]
fn undo_takes_back_what_delete_did_and_no_more(cx: &mut TestAppContext) {
    let dir = TempDir::new("hide-raw");
    let src = dir.0.join("Pictures");
    for name in ["a.jpg", "b.jpg", "other/z.jpg"] {
        picture(&src.join(name), 32, 32, 1);
    }
    for raw in ["a.cr2", "a.dng"] {
        std::fs::copy(src.join("a.jpg"), src.join(raw)).unwrap();
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == 5).then_some(())).is_some());
    // By name: Windows keeps the folder under another path than it was given.
    let at = |h: &mut Harness, name: &str| h.read(|r| r.base.lib.entries().named(name).unwrap());
    let (jpeg, cr2, dng) = (at(&mut h, "a.jpg"), at(&mut h, "a.cr2"), at(&mut h, "a.dng"));
    h.update(|r, cx| r.marker().toggle_hidden(dng, cx));
    // From a file manager: the folder's list has the RAW files too.
    h.update(|r, cx| r.open_from_outside_for_test(jpeg, cx));
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == jpeg))
            .is_some()
    );
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    assert!(list.contains(&cr2));
    h.keys("delete");
    let mut gone = vec![jpeg, cr2, dng];
    gone.sort_unstable();
    assert_eq!(hidden(&mut h), gone);
    assert!(h.read(|r| !r.viewer.panes[0].items.contains(&cr2)));
    // Grouping turned off meanwhile changes nothing about it.
    h.update(|r, _| r.base.settings.raw_with_jpeg = false);
    h.keys("secondary-z");
    assert_eq!(hidden(&mut h), [dng]);
    assert_eq!(h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].current())), (list, Some(jpeg)));

    h.keys("delete");
    let z = at(&mut h, "other/z.jpg");
    h.update(|r, cx| r.open_from_outside_for_test(z, cx));
    h.keys("secondary-z");
    assert!(!hidden(&mut h).contains(&jpeg));
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), [z]);
}

/// A library of the pictures `names` and of comics with the names in `books`.
fn mixed(cx: &mut TestAppContext, names: &[&str], books: &[&str]) -> Harness {
    let dir = TempDir::new("hide-mixed");
    let src = dir.0.join("Pictures");
    for (k, name) in names.iter().enumerate() {
        picture(&src.join(name), 64, 48, k as u8 * 40 + 1);
    }
    for name in books {
        comic(&src.join(name), (0..4).map(|k| png(36, 52, k * 20)));
    }
    let n = names.len() + books.len();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == n).then_some(())).is_some());
    h
}

/// The next file is a book, which has opened by the time of the undo.
#[gpui::test]
fn undo_comes_back_from_a_book(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg", "c.jpg"], &["b.cbz"]);
    h.keys("home enter");
    let a = h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).unwrap();
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    h.keys("delete");
    assert!(h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|_| ())).is_some());
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].current())), (list, Some(a)));
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == a))
            .is_some()
    );
    assert!(h.read(|r| r.viewer.panes[0].reading.book.is_none()));
}

/// Back in the library the viewer's list gets the file again too, and what it
/// shows stays.
#[gpui::test]
fn undo_in_the_library_mends_the_viewers_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    h.keys("delete");
    let next = h.read(|r| r.viewer.panes[0].current());
    h.keys("escape secondary-z");
    assert!(hidden(&mut h).is_empty());
    assert_eq!(h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].current())), (list, next));
}

/// Another list opened since from the same folder does not get the file.
#[gpui::test]
fn undo_leaves_a_list_opened_since_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (one, other) = h.read(|r| (r.browser.tiles.shown()[5], r.browser.tiles.shown()[7]));
    h.update(|r, cx| r.open(one, cx));
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete escape");
    h.update(|r, cx| {
        r.browser.set_shown(vec![other]);
        r.open(other, cx);
    });
    h.keys("secondary-z");
    assert!(!hidden(&mut h).contains(&one));
    assert_eq!(h.read(|r| (r.viewer.panes[0].items.clone(), r.viewer.panes[0].current())), (vec![other], Some(other)));
}

/// Two pages side by side in another pane are paired anew without the file.
#[gpui::test]
fn another_panes_spread_goes_without_the_hidden_picture(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"], &[]);
    let of = h.read(|r| r.browser.tiles.shown().to_vec());
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, of[1], cx);
        r.play_in_pane(1, of[0], cx);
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
    let before = h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(r.viewer.panes[1].generation)).unwrap();
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == of[1]))
            .is_some()
    );
    h.keys("delete");
    assert_eq!(h.read(|r| r.viewer.panes[1].items.clone()), [of[0], of[2], of[3]]);
    assert_ne!(h.read(|r| r.viewer.panes[1].generation), before, "read again");
}

/// A picture hidden before the two pages in another pane leaves them there,
/// and so does the undo.
#[gpui::test]
fn undo_leaves_another_panes_spread_there(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"], &[]);
    let of = h.read(|r| r.browser.tiles.shown().to_vec());
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, of[0], cx);
        r.play_in_pane(1, of[2], cx);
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
    assert!(h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).is_some());
    let before = h.read(|r| (r.viewer.panes[1].items.clone(), r.viewer.panes[1].current()));
    assert_eq!(before.1, Some(of[2]));
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == of[0]))
            .is_some()
    );
    h.keys("delete");
    assert_eq!(h.read(|r| (r.viewer.panes[1].items.len(), r.viewer.panes[1].current())), (3, Some(of[2])));
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (r.viewer.panes[1].items.clone(), r.viewer.panes[1].current())), before);
}

/// With the same two pages before it and after, a pane keeps its zoom.
#[gpui::test]
fn another_panes_spread_that_stays_is_left_alone(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"], &[]);
    let of = h.read(|r| r.browser.tiles.shown().to_vec());
    let spread = rosier_media::book::Layout { spread: true, rtl: false, vertical: false, cover: false };
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, of[4], cx);
        r.play_in_pane(1, of[0], cx);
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
    assert!(h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).is_some());
    assert!(
        h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).filter(|&i| i == of[4]))
            .is_some()
    );
    let before = h.update(|r, _| {
        r.viewer.panes[1].state_mut().view.zoom = 2.0;
        r.viewer.panes[1].generation
    });
    h.keys("delete");
    assert_eq!(h.read(|r| r.viewer.panes[1].items.len()), 4);
    assert_eq!(h.read(|r| (r.viewer.panes[1].generation, r.viewer.panes[1].view.zoom)), (before, 2.0));
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (r.viewer.panes[1].generation, r.viewer.panes[1].view.zoom)), (before, 2.0));
}

/// No favorite any more, it is not put back among them.
#[gpui::test]
fn undo_keeps_the_favorites_to_favorites(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg", "b.jpg", "c.jpg"], &[]);
    let of = h.read(|r| r.browser.tiles.shown().to_vec());
    h.update(|r, cx| {
        r.marker().toggle_favorite(On::test(), of[0], cx);
        r.marker().toggle_favorite(On::test(), of[1], cx);
        r.set_scope(Scope::Favorites, cx);
        r.open(of[0], cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete");
    h.update(|r, _| {
        r.base.lib.toggle_favorite(of[0]);
    });
    h.keys("secondary-z");
    assert!(hidden(&mut h).is_empty());
    assert_eq!(h.read(|r| r.viewer.panes[0].items.clone()), [of[1]]);
}

/// The topmost picture of a column that is still being read has not been seen.
#[gpui::test]
fn delete_waits_for_the_picture_in_a_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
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
    assert!(
        h.wait_for(|r| r
            .viewer
            .panes
            .pages(&r.base.lib, 0)
            .and_then(|p| p.column().at())
            .and(r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())))
            .is_some()
    );
    let seen = h.update(|r, _| {
        let strip = std::mem::take(&mut r.viewer.panes[0].state_mut().reading.column.pages);
        let before = r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target());
        r.viewer.panes[0].state_mut().reading.column.pages = strip;
        (before, r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()).is_some())
    });
    assert_eq!(seen, (None, true));
}

/// The full-size picture goes with the last file, up to a gigabyte of it.
#[gpui::test]
fn nothing_of_the_last_file_stays(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["a.jpg"], &[]);
    h.keys("enter");
    let a = h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).unwrap();
    h.update(|r, _| {
        let full = rosier_media::pixels::Bgra { width: 1, height: 1, pixels: vec![0; 4] };
        r.viewer.panes[0].state_mut().sharp.whole = Some((a, std::sync::Arc::new(full)));
        r.viewer.panes[0].state_mut().sharp.making.busy = true;
    });
    h.keys("delete");
    assert!(!h.read(|r| r.viewer.panes[0].sharp.making.busy));
    assert!(h.read(|r| r.viewer.panes[0].sharp.whole.is_none()
        && r.viewer.panes[0].screen.frame.is_none()
        && r.viewer.panes[0].source.is_none()));
    h.update(|r, cx| r.marker().unhide_last(cx));
    assert!(hidden(&mut h).is_empty());
}

/// A pane with a comic open goes past the hidden file too. The comic stays
/// open, and the file is back in the list with Ctrl+Z.
#[gpui::test]
fn a_pane_with_a_comic_goes_past_the_hidden_file(cx: &mut TestAppContext) {
    let mut h = mixed(cx, &["b.jpg", "c.jpg"], &["a.cbz"]);
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[0], r.browser.tiles.shown()[1]));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, b, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
    });
    assert!(
        h.wait_for(|r| r.viewer.panes[0]
            .reading
            .book
            .as_ref()
            .and(r.viewer.panes.pages(&r.base.lib, 1).and_then(|p| p.mark_target())))
            .is_some()
    );
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    h.keys("delete");
    assert_eq!(hidden(&mut h), [b]);
    let first = |r: &Rosier| {
        (
            r.viewer.panes[0].items.clone(),
            r.viewer.panes[0].current(),
            r.viewer.panes[0].reading.book.as_ref().map(|b| b.entry),
        )
    };
    let rest: Vec<EntryIx> = list.iter().copied().filter(|&i| i != b).collect();
    assert_eq!(h.read(first), (rest, Some(a), Some(a)));
    h.keys("secondary-z");
    assert_eq!(h.read(first), (list, Some(a), Some(a)));
}

/// A pane set aside goes past a file hidden meanwhile, and gets back one shown
/// again meanwhile. It was opened from the grid, whose list it keeps.
#[gpui::test]
fn a_pane_set_aside_follows_what_is_hidden(cx: &mut TestAppContext) {
    for undo_aside in [true, false] {
        let mut h = Harness::open(cx, true);
        let (a, b) = h.read(|r| (r.browser.tiles.shown()[5], r.browser.tiles.shown()[7]));
        h.keys("2");
        h.update(|r, cx| {
            r.play_in_pane(1, b, cx);
            r.play_in_pane(0, a, cx);
            r.viewer.panes.iter_mut().for_each(|p| p.state_mut().list.listed = true);
        });
        assert!(
            h.wait_for(|r| r
                .viewer
                .panes
                .pages(&r.base.lib, 0)
                .and_then(|p| p.mark_target())
                .and(r.viewer.panes.pages(&r.base.lib, 1).and_then(|p| p.mark_target())))
                .is_some()
        );
        let list = h.read(|r| r.viewer.panes[0].items.clone());
        if undo_aside {
            h.keys("delete tab 1 secondary-z 2");
            assert!(hidden(&mut h).is_empty());
            assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.items == list)), "both have it again");
        } else {
            h.keys("tab 1 delete");
            assert_eq!(hidden(&mut h), [b]);
            h.keys("2");
            assert!(h.read(|r| r.viewer.panes.iter().all(|p| !p.items.contains(&b))), "neither has it");
            assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(a));
        }
    }
}

/// A pane set aside does not come back on a photo hidden meanwhile.
#[gpui::test]
fn a_pane_set_aside_on_the_hidden_file_goes_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let a = h.read(|r| r.browser.tiles.shown()[5]);
    h.keys("2");
    h.update(|r, cx| {
        for ix in [1, 0] {
            r.play_in_pane(ix, a, cx);
            r.viewer.panes[ix].state_mut().list.listed = true;
        }
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    assert!(
        h.wait_for(|r| r
            .viewer
            .panes
            .pages(&r.base.lib, 0)
            .and_then(|p| p.mark_target())
            .and(r.viewer.panes.pages(&r.base.lib, 1).and_then(|p| p.mark_target())))
            .is_some()
    );
    let list = h.read(|r| r.viewer.panes[0].items.clone());
    h.keys("1 delete");
    assert_eq!(hidden(&mut h), [a]);
    h.keys("2");
    let next = list[list.iter().position(|&i| i == a).unwrap() + 1];
    assert_eq!(h.read(|r| r.viewer.panes[1].current()), Some(next));
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| !p.items.contains(&a))));
}
