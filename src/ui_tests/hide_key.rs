//! Delete in the viewer hides the file on screen, and Ctrl+Z brings it back.

use super::*;

#[gpui::test]
fn delete_hides_the_picture_and_goes_on(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    let list = h.read(|r| r.panes[0].items.clone());
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    let hidden = |r: &Rosier| list.iter().copied().filter(|&i| r.lib.is_hidden(i)).collect::<Vec<_>>();
    let first = h.read(|r| r.panes[0].current().unwrap());
    h.keys("delete");
    assert_eq!(h.read(hidden), [first]);
    let second = h.read(|r| r.panes[0].current().unwrap());
    assert_eq!(second, list[1]);
    // Pressed again before the next picture shows, nothing; then that one.
    assert!(h.wait_for(|r| r.mark_target(0).filter(|&i| i == second)).is_some());
    h.keys("delete");
    assert_eq!(h.read(hidden), [first, second]);
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (hidden(r), r.panes[0].current())), (vec![first], Some(second)));
    // Only the last one comes back.
    h.keys("secondary-z");
    assert_eq!(h.read(hidden), [first]);
    assert_eq!(h.read(|r| r.panes[0].items.len()), list.len() - 1);
}

/// The filmstrip would cover the note, and moving to its button brings the bars
/// up.
#[gpui::test]
fn the_undo_button_stays_put_while_the_bars_come_up(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    let first = h.read(|r| r.panes[0].current().unwrap());
    h.keys("delete");
    let place = |name: &str| crate::ui::floating().into_iter().find(|(n, _)| n == name).map(|(_, b)| b);
    let before = place("undo-hide").expect("the note is there");
    // A move on the way to it brings the bars up.
    let on_the_way = before.center() - point(px(0.0), px(120.0));
    h.cx.simulate_mouse_move(on_the_way, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.bar_visible(0)));
    assert_eq!(place("undo-hide"), Some(before));
    assert_eq!(place("filmstrip"), None);
    h.cx.simulate_click(before.center(), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.lib.is_hidden(first), r.panes[0].current())), (false, Some(first)));
    assert_eq!(place("undo-hide"), None);
}

/// Held down the key repeats, and would hide one file after another.
#[gpui::test]
fn delete_held_hides_one_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    h.keys("delete");
    let second = h.read(|r| r.panes[0].current().unwrap());
    assert!(h.wait_for(|r| r.mark_target(0).filter(|&i| i == second)).is_some());
    let keystroke = gpui::Keystroke::parse("delete").unwrap();
    h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: true, prefer_character_input: false });
    h.settle();
    assert!(!h.read(|r| r.lib.is_hidden(second)));
}

fn hidden(h: &mut Harness) -> Vec<usize> {
    h.read(|r| (0..r.lib.entries.len()).filter(|&i| r.lib.is_hidden(i)).collect())
}

/// The last one leaves the pane empty, and rosier goes back to the library with
/// the note, from where it still comes back.
#[gpui::test]
fn the_only_file_comes_back_too(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let one = h.read(|r| r.shown[1]);
    h.update(|r, cx| {
        r.shown = vec![one];
        r.open(one, cx);
    });
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    h.keys("delete");
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    assert_eq!(hidden(&mut h), [one]);
    assert!(!h.read(|r| r.shown.contains(&one)), "it left the library's list");
    assert!(crate::ui::floating().iter().any(|(n, _)| n == "undo-hide"));
    h.keys("secondary-z");
    assert!(hidden(&mut h).is_empty());
    assert_eq!(h.read(|r| r.selected), Some(one));

    // Beside another pane, the emptied one plays it again.
    h.keys("2");
    h.update(|r, cx| {
        let other = r.shown[4];
        r.play_in_pane(1, other, cx);
        r.play_in_pane(0, one, cx);
        r.panes[0].replace_items(vec![one], Some(0), true);
    });
    assert!(h.wait_for(|r| r.mark_target(0).filter(|&i| i == one)).is_some());
    h.keys("delete");
    assert_eq!(h.read(|r| (r.screen, r.panes[0].current(), r.focused)), (Screen::Split, None, 0));
    h.keys("secondary-z");
    assert_eq!(h.read(|r| (r.screen, r.panes[0].current())), (Screen::Split, Some(one)));
}

/// The note belongs to the pane, not to its number, and the other pane goes
/// past the hidden file as well.
#[gpui::test]
fn undo_goes_to_the_pane_it_came_from(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = h.read(|r| (r.shown[5], r.shown[7]));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(1, b, cx);
        r.play_in_pane(0, a, cx);
    });
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    assert!(h.read(|r| r.panes.iter().all(|p| p.items.contains(&a))), "one folder");
    h.keys("delete");
    assert_eq!(hidden(&mut h), [a]);
    assert!(h.read(|r| r.panes.iter().all(|p| !p.items.contains(&a))));
    assert_eq!(h.read(|r| r.panes[1].current()), Some(b));
    // The second pane alone takes the first place. Its own list has the file
    // again, and it stays on what it shows.
    h.keys("tab 1");
    assert_eq!(h.read(|r| r.panes[0].current()), Some(b));
    h.keys("secondary-z");
    assert!(hidden(&mut h).is_empty());
    let list = h.read(|r| r.panes[0].items.clone());
    assert_eq!((h.read(|r| r.panes[0].current()), list.contains(&a)), (Some(b), true));
    assert!(list.is_sorted());
}

/// A file in the list of hidden ones is hidden already: Delete leaves it, and
/// there is nothing to take back.
#[gpui::test]
fn a_hidden_file_stays_hidden(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let one = h.read(|r| r.shown[1]);
    h.update(|r, cx| {
        r.toggle_hidden(one, cx);
        r.set_scope(Scope::Hidden, cx);
        r.open(one, cx);
    });
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    h.keys("delete secondary-z");
    assert_eq!(hidden(&mut h), [one]);
}

/// Hidden from a shuffled list, the others are in their own order again once
/// the shuffle ends.
#[gpui::test]
fn the_order_from_before_a_shuffle_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    let list = h.read(|r| r.panes[0].items.clone());
    let vertical = crate::book::Layout { spread: true, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    h.keys("r r");
    assert_eq!(h.read(|r| r.panes[0].unshuffled.clone()).as_ref(), Some(&list));
    assert!(h.wait_for(|r| r.mark_target(0)).is_some());
    let one = h.read(|r| r.panes[0].current().unwrap());
    h.keys("delete");
    let rest: Vec<usize> = list.iter().copied().filter(|&i| i != one).collect();
    assert_eq!(h.read(|r| r.panes[0].unshuffled.clone()), Some(rest));
    h.keys("secondary-z");
    assert_eq!(h.read(|r| r.panes[0].unshuffled.clone()), Some(list));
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
    assert!(h.wait_for(|r| (r.lib.entries.len() == 5).then_some(())).is_some());
    // By name: Windows keeps the folder under another path than it was given.
    let at =
        |h: &mut Harness, name: &str| h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with(name)).unwrap());
    let (jpeg, cr2, dng) = (at(&mut h, "a.jpg"), at(&mut h, "a.cr2"), at(&mut h, "a.dng"));
    h.update(|r, cx| r.toggle_hidden(dng, cx));
    // From a file manager: the folder's list has the RAW files too.
    h.update(|r, cx| r.open_from_outside_for_test(jpeg, cx));
    assert!(h.wait_for(|r| r.mark_target(0).filter(|&i| i == jpeg)).is_some());
    let list = h.read(|r| r.panes[0].items.clone());
    assert!(list.contains(&cr2));
    h.keys("delete");
    let mut gone = vec![jpeg, cr2, dng];
    gone.sort_unstable();
    assert_eq!(hidden(&mut h), gone);
    assert!(h.read(|r| !r.panes[0].items.contains(&cr2)));
    // Grouping turned off meanwhile changes nothing about it.
    h.update(|r, _| r.settings.raw_with_jpeg = false);
    h.keys("secondary-z");
    assert_eq!(hidden(&mut h), [dng]);
    assert_eq!(h.read(|r| (r.panes[0].items.clone(), r.panes[0].current())), (list, Some(jpeg)));

    h.keys("delete");
    let z = at(&mut h, "other/z.jpg");
    h.update(|r, cx| r.open_from_outside_for_test(z, cx));
    h.keys("secondary-z");
    assert!(!hidden(&mut h).contains(&jpeg));
    assert_eq!(h.read(|r| r.panes[0].items.clone()), [z]);
}
