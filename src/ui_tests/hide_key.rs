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
