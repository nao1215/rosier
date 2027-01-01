//! The board handled roughly. Something else begins before the last thing is over.

use gpui::MouseButton::{Left, Middle};

use super::board::*;
use super::*;
use crate::board::Source;
use crate::boards::BoardView;

/// The board does all it does on a fresh start: a picture is picked, dragged and taken
/// off with the keys, and undone. Whatever was done before, this has to work.
fn works(b: &mut Open, after: &str) {
    b.keys("escape escape escape");
    if b.h.read(|r| r.boards.board().locked) {
        b.keys("z");
    }
    b.keys("0");
    let (items, dragging) = (b.items(), b.h.read(|r| r.boards.board().dragging()));
    assert!(!dragging, "a drag is still on after {after}");
    let Some(i) = items.iter().rev().find(|i| i.source.is_some()) else { return };
    b.draw();
    let drawn = crate::ui::floating().into_iter().find(|(n, _)| *n == format!("board-item-{}", i.id));
    let Some((_, at)) = drawn else { panic!("item {} is not drawn after {after}", i.id) };
    // Near its top left, as buttons and notes lie elsewhere. Another may lie over it.
    let at = at.origin + point(at.size.width * 0.2, at.size.height * 0.2);
    b.board.simulate_mouse_move(at, None, Modifiers::none());
    b.board.simulate_click(at, Modifiers::none());
    b.settle();
    let picked = b.h.read(|r| r.boards.picked().clone());
    if picked.len() != 1 {
        b.draw();
        let all = crate::ui::drawn().into_iter().chain(crate::ui::floating());
        let under: Vec<_> = all.filter(|(_, b)| b.contains(&at)).map(|(n, _)| n).collect();
        let state = b.h.read(|r| {
            (r.boards.looking(), r.boards.draft().is_some(), r.boards.board().view, r.boards.to_show().cloned())
        });
        panic!("a click at {at:?} on {under:?} picks {picked:?}, not {}, {state:?} after {after}", i.id);
    }
    b.drag(at, (30.0, 20.0));
    assert_ne!(b.items(), items, "nothing is dragged after {after}");
    b.keys("ctrl-z");
    assert_eq!(b.items(), items, "the drag is not undone after {after}");
    b.board.simulate_click(at, Modifiers::none());
    b.keys("delete");
    assert_eq!(b.items().len(), items.len() - 1, "Delete takes one off after {after}");
    b.keys("ctrl-z");
    assert_eq!(b.items(), items, "it does not come back after {after}");
}

/// Closes its windows. Left open they go on drawing, and what they draw is taken for the
/// next one's.
fn done_with(b: Open, cx: &mut TestAppContext) {
    let Open { h, view, board } = b;
    drop((view, board));
    h.close();
    cx.run_until_parked();
}

/// Zoomed out a picture is small. Picked, it is still moved by its inside, and sized by its
/// corner.
#[gpui::test]
fn a_small_picture_is_moved_by_its_inside(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO[..1]);
    while b.h.read(|r| r.boards.board().view.zoom * r.boards.board().items()[0].w.min(r.boards.board().items()[0].h))
        > 30.0
    {
        b.keys("-");
    }
    let at = b.at(1);
    b.board.simulate_mouse_move(at, None, Modifiers::none());
    b.board.simulate_click(at, Modifiers::none());
    let (was, zoom) = (b.items()[0].clone(), b.h.read(|r| r.boards.board().view.zoom));
    let half = point(px(was.w * zoom / 2.0), px(was.h * zoom / 2.0));
    b.drag(at - half * 0.45, (30.0, 20.0));
    let now = b.items()[0].clone();
    assert_eq!((now.w, now.h), (was.w, was.h));
    assert!(now.x > was.x && now.y > was.y);
    let corner = b.at(1) + half;
    b.drag(corner, (30.0, 20.0));
    let sized = b.items()[0].clone();
    assert!(sized.w > now.w && (sized.x, sized.y) == (now.x, now.y), "{sized:?} {now:?}");
}

const TWO: [&str; 2] = ["trip/img_0.jpg", "trip/img_1.jpg"];

/// The view is moved with the middle button in the middle of a drag. The drag goes on
/// and is one step.
#[gpui::test]
fn another_button_does_not_end_a_drag(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    let was = b.items();
    let from = b.at(1);
    let to = |k: f32| from + point(px(10.0 * k), px(5.0 * k));
    b.board.simulate_mouse_down(from, Left, Modifiers::none());
    b.board.simulate_mouse_move(to(2.0), Left, Modifiers::none());
    b.board.simulate_mouse_down(to(2.0), Middle, Modifiers::none());
    b.board.simulate_mouse_move(to(4.0), Left, Modifiers::none());
    b.board.simulate_mouse_up(to(4.0), Middle, Modifiers::none());
    b.board.simulate_mouse_move(to(6.0), Left, Modifiers::none());
    b.board.simulate_mouse_up(to(6.0), Left, Modifiers::none());
    b.settle();
    let of = |all: &[std::sync::Arc<crate::board::Item>]| all.iter().find(|i| i.id == 1).unwrap().x;
    assert!((of(&b.items()) - of(&was) - 60.0).abs() < 1.5, "{:?} {was:?}", b.items());
    b.keys("ctrl-z");
    assert_eq!(b.items(), was);
    works(&mut b, "a second button");
}

/// Keys pressed while a picture is held do nothing to the others.
#[gpui::test]
fn keys_wait_for_the_end_of_a_drag(cx: &mut TestAppContext) {
    for key in ["ctrl-a", "tab", "n", "delete", "ctrl-z", "a", "r", "b", "p", "enter", "z", "shift-n", "0", "space"] {
        let mut b = open(cx);
        b.put(&TWO);
        let was = b.items();
        let from = b.at(1);
        b.board.simulate_mouse_down(from, Left, Modifiers::none());
        b.board.simulate_mouse_move(from + point(px(20.0), px(10.0)), Left, Modifiers::none());
        b.keys(key);
        b.board.simulate_mouse_move(from + point(px(40.0), px(20.0)), Left, Modifiers::none());
        b.board.simulate_mouse_up(from + point(px(40.0), px(20.0)), Left, Modifiers::none());
        b.settle();
        let now = b.items();
        let of = |all: &[std::sync::Arc<crate::board::Item>], id| all.iter().find(|i| i.id == id).map(|i| (i.x, i.y));
        assert_eq!(of(&now, 2), of(&was, 2), "the other one moved with {key}");
        let ((x, y), (wx, wy)) = (of(&now, 1).unwrap(), of(&was, 1).unwrap());
        assert!((x - wx - 40.0).abs() < 1.5 && (y - wy - 20.0).abs() < 1.5, "{key}: {now:?} {was:?}");
        works(&mut b, key);
        done_with(b, cx);
    }
}

/// The window is moved by its bar while a note is written, which goes on after.
#[gpui::test]
fn the_window_is_moved_while_a_note_is_written(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    b.keys("n");
    b.board.simulate_input("one ");
    b.draw();
    let bar = middle("board-help") - point(px(260.0), px(0.0));
    b.board.simulate_mouse_down(bar, Left, Modifiers::none());
    b.board.simulate_mouse_move(bar + point(px(20.0), px(0.0)), None, Modifiers::none());
    b.settle();
    b.board.simulate_input("two");
    b.keys("escape");
    assert_eq!(b.items().last().unwrap().note, "one two");
    works(&mut b, "a note");
}

fn put_in_dock(h: &mut Harness, n: usize) {
    let tiles = pictures_shown(h);
    for (k, tile) in tiles.into_iter().take(n).enumerate() {
        let from = middle(&format!("tile-{tile}"));
        drag_in(h, from, on_plane(110.0 + 130.0 * k as f32, 120.0));
        assert!(h.wait_for(|r| (r.boards.board().items().len() == k + 1).then_some(())).is_some());
        h.settle();
    }
}

/// A picture dragged in ends the note that is written, and both stay. The keys work.
#[gpui::test]
fn a_picture_comes_while_a_note_is_written(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    put_in_dock(&mut h, 1);
    let tile = pictures_shown(&mut h)[1];
    let from = middle(&format!("tile-{tile}"));
    h.cx.simulate_click(on_plane(250.0, 400.0), Modifiers::none());
    h.keys("n");
    h.cx.simulate_input("mine");
    drag_in(&mut h, from, on_plane(110.0, 420.0));
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 3).then_some(())).is_some());
    h.settle();
    assert!(h.read(|r| r.boards.board().items().iter().any(|i| i.note == "mine")));
    h.keys("delete");
    assert_eq!(h.read(|r| r.boards.board().items().len()), 2, "the board has the keys");
}

/// A button of the board beside the library gives it the keys. The next Delete, Esc or
/// Ctrl+Z is not the library's.
#[gpui::test]
fn a_button_of_the_board_gives_it_the_keys(cx: &mut TestAppContext) {
    for button in ["board-look", "board-turn", "board-undo", "board-off", "board-name", "board-plus"] {
        let mut h = docked(cx);
        put_in_dock(&mut h, 2);
        let at = middle("board-item-1");
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
        // The library has the keys, with the picture still picked.
        h.update(|r, cx| {
            r.window.give_keys_back();
            cx.notify();
        });
        h.settle();
        let entries = h.read(|r| r.lib.entries().len());
        assert!(!h.cx.update(|w, app| h.view.read(app).boards.dock().cloned().unwrap().read(app).has_keys(w, app)));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        h.settle();
        h.cx.simulate_click(middle(button), Modifiers::none());
        h.settle();
        assert!(
            h.cx.update(|w, app| h.view.read(app).boards.dock().cloned().unwrap().read(app).has_keys(w, app)),
            "{button} leaves the keys with the library"
        );
        h.keys("escape");
        h.keys("ctrl-z");
        assert_eq!(h.read(|r| r.lib.entries().len()), entries);
        h.close();
    }
}

/// A name that is written goes on when another button is pressed on the bar around it.
#[gpui::test]
fn a_name_keeps_the_keys(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    h.settle();
    h.cx.simulate_click(middle("board-name"), Modifiers::none());
    h.settle();
    h.cx.simulate_click(middle("board-rename"), Modifiers::none());
    h.settle();
    let at = middle("board-help");
    for button in [Middle, gpui::MouseButton::Right] {
        h.cx.simulate_mouse_down(at, button, Modifiers::none());
        h.cx.simulate_mouse_up(at, button, Modifiers::none());
        h.settle();
    }
    h.keys("ctrl-a");
    h.cx.simulate_input("Owls");
    h.keys("enter");
    assert_eq!(h.read(|r| r.boards.name().to_owned()), "Owls");

    // Nor does the edge of its box take the keys away.
    h.cx.simulate_click(middle("board-name"), Modifiers::none());
    h.settle();
    h.cx.simulate_click(middle("board-rename"), Modifiers::none());
    h.settle();
    let edge = crate::ui::floating().into_iter().find(|(n, _)| n == "board-name-box").unwrap().1.origin;
    h.cx.simulate_click(edge + point(px(2.0), px(8.0)), Modifiers::none());
    h.settle();
    h.keys("ctrl-a");
    h.cx.simulate_input("Finches");
    h.keys("enter");
    assert_eq!(h.read(|r| r.boards.name().to_owned()), "Finches");

    // A press on a button is the end of it, and its Cancel is still one.
    put_in_dock(&mut h, 1);
    for (button, name) in [("board-look", "Hawks"), ("board-cancel", "Hawks")] {
        let write = |h: &mut Harness, text: &str| {
            h.cx.simulate_click(middle("board-name"), Modifiers::none());
            h.settle();
            h.cx.simulate_click(middle("board-rename"), Modifiers::none());
            h.settle();
            h.keys("ctrl-a");
            h.cx.simulate_input(text);
            h.settle();
        };
        if button == "board-look" {
            h.cx.simulate_click(middle("board-item-1"), Modifiers::none());
            h.settle();
        }
        write(&mut h, if button == "board-look" { "Hawks" } else { "Crows" });
        h.cx.simulate_click(middle(button), Modifiers::none());
        h.settle();
        assert_eq!(h.read(|r| r.boards.name().to_owned()), name, "{button}");
        let dock = h.read(|r| r.boards.dock().cloned().unwrap());
        assert!(h.cx.update(|w, app| !dock.read(app).writes() && dock.read(app).has_keys(w, app)), "{button}");
    }
}

/// What is typed in the library stays there when the board ends a note by itself.
#[gpui::test]
fn a_note_that_ends_leaves_the_keys_where_they_are(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    put_in_dock(&mut h, 1);
    h.cx.simulate_click(on_plane(250.0, 400.0), Modifiers::none());
    h.keys("n");
    h.cx.simulate_input("mine");
    h.keys("escape");
    h.keys("escape n");
    h.cx.simulate_input("more");
    // The search box is clicked, and another board comes.
    h.cx.simulate_click(middle("search"), Modifiers::none());
    h.settle();
    h.cx.simulate_input("a");
    h.update(|r, cx| r.boards.new_board(&mut r.ingest, &r.record, &r.home, cx));
    h.settle();
    h.cx.simulate_input("b");
    assert_eq!(h.cx.update(|_, app| h.view.read(app).browser.search.input().read(app).written()), "ab");
}

/// Rosier ends with the chooser of a missing file open, which holds on to nothing. The
/// next one has the board at once.
#[gpui::test]
fn the_chooser_of_a_file_holds_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    let path = b.root().join("Pictures/trip/img_0.jpg");
    std::fs::remove_file(path).unwrap();
    b.h.update(|r, cx| r.boards.look_after_board(&r.record, &r.home, cx));
    assert!(
        b.h.wait_for(|r| (r.boards.pictures().get(&1)?.shows == crate::boards::Shows::Missing).then_some(())).is_some()
    );
    b.click("board-find-1");
    assert_eq!(b.restart(cx).items().len(), 2);
}

/// A lost picture has a button in its middle. One that lies over it takes the press.
#[gpui::test]
fn a_button_is_not_pressed_through_a_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    std::fs::remove_file(b.root().join("Pictures/trip/img_0.jpg")).unwrap();
    b.h.update(|r, cx| r.boards.look_after_board(&r.record, &r.home, cx));
    let lost = |r: &Rosier| (r.boards.pictures().get(&1)?.shows == crate::boards::Shows::Missing).then_some(());
    assert!(b.h.wait_for(lost).is_some());
    b.draw();
    let button = middle("board-find-1");
    let (from, to) = (b.at(2), b.at(1));
    b.drag(from, (f32::from(to.x - from.x), f32::from(to.y - from.y)));
    b.keys("escape");
    b.board.simulate_mouse_move(button, None, Modifiers::none());
    b.board.simulate_click(button, Modifiers::none());
    b.settle();
    assert_eq!(b.h.read(|r| r.boards.picked().clone()), HashSet::from([2]));
}

/// Locked in the middle of a drag, a tile shows nowhere any more, and is not put on
/// the board. It is the same as private mode ends.
#[gpui::test]
fn the_lock_ends_the_drag_of_a_tile(cx: &mut TestAppContext) {
    for keys in ["q", "ctrl-shift-n"] {
        let mut h = docked(cx);
        if keys != "q" {
            h.keys(keys);
        }
        let tile = pictures_shown(&mut h)[0];
        let (from, to) = (middle(&format!("tile-{tile}")), on_plane(150.0, 120.0));
        h.cx.simulate_mouse_move(from, None, Modifiers::none());
        h.cx.simulate_mouse_down(from, Left, Modifiers::none());
        h.cx.simulate_mouse_move(from + point(px(40.0), px(10.0)), Left, Modifiers::none());
        h.cx.simulate_mouse_move(to, Left, Modifiers::none());
        assert!(h.read(|r| r.boards.dragged().is_some()));
        h.keys(keys);
        assert!(h.read(|r| r.boards.dragged().is_none()), "{keys}");
        h.cx.simulate_mouse_up(to, Left, Modifiers::none());
        h.settle();
        if keys == "q" {
            h.keys("q");
        }
        h.settle();
        assert!(h.read(|r| r.boards.board().items().is_empty()), "{keys}");
        h.close();
    }
}

/// P compares, and does not open picture in picture as well. Back from there the board
/// has the keys again.
#[gpui::test]
fn comparing_is_one_key_and_comes_back_to_the_board(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    put_in_dock(&mut h, 2);
    h.cx.simulate_click(on_plane(250.0, 400.0), Modifiers::none());
    h.keys("ctrl-a");
    h.keys("p");
    h.settle();
    assert!(h.read(|r| r.boards.lent_panes().is_some() && r.nav.in_player()));
    assert!(h.read(|r| r.viewer.pip.window().is_none() && !r.viewer.pip.opening()), "P opened picture in picture too");
    h.update(|r, cx| r.back_from_board(cx));
    h.settle();
    h.keys("delete");
    assert_eq!(h.read(|r| r.boards.board().items().len()), 0, "the library had the keys");
}

/// A picture that comes late leaves what was picked meanwhile.
#[gpui::test]
fn a_late_picture_leaves_what_is_picked(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.settle();
    b.keys("escape");
    let path = b.root().join("Pictures/trip/img_3.jpg");
    b.h.cx.update(|_, app| {
        b.h.view.update(app, |r, cx| {
            r.boards.put(
                On::test(),
                &r.lib,
                &r.nav,
                &mut r.ingest,
                &r.record,
                &r.home,
                vec![Source { path, page: None }],
                cx,
            );
            // Before it is read.
            r.boards.pick(HashSet::from([1]));
        });
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 3).then_some(())).is_some());
    assert_eq!(b.h.read(|r| r.boards.picked().clone()), HashSet::from([1]));
}

/// What was put on a board is there also when that was deleted before it was read, and
/// brought back after.
#[gpui::test]
fn a_late_picture_comes_to_a_deleted_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    let path = b.root().join("Pictures/trip/img_3.jpg");
    b.h.cx.update(|_, app| {
        b.h.view.update(app, |r, cx| {
            r.boards.put(
                On::test(),
                &r.lib,
                &r.nav,
                &mut r.ingest,
                &r.record,
                &r.home,
                vec![Source { path, page: None }],
                cx,
            );
            r.boards.delete_board(&mut r.ingest, &r.record, &r.home, &mut r.undo, cx);
        });
    });
    assert!(b.h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
    b.h.update(|r, cx| r.boards.bring_board_back(&mut r.ingest, &r.record, &mut r.undo, cx));
    assert_eq!(b.items().len(), 3);
}

/// A picture renamed while it is read for the board is there by its new name.
#[gpui::test]
fn what_comes_follows_a_rename(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let (shut, gate) = async_channel::bounded::<()>(1);
    let dir = b.h.read(|r| r.lib.sources()[0].path.join("trip"));
    let (was, now) = (dir.join("img_0.jpg"), dir.join("renamed.jpg"));
    b.h.update(|r, cx| {
        probe::close_gate("board", gate);
        r.boards.put(
            On::test(),
            &r.lib,
            &r.nav,
            &mut r.ingest,
            &r.record,
            &r.home,
            vec![Source { path: was.clone(), page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.work.came_so_far() == 1).then_some(())).is_some());
    std::fs::rename(&was, &now).unwrap();
    b.h.update(|r, cx| r.ingest.rescan(&r.lib, &mut r.record, &r.home, cx));
    assert!(b.h.wait_for(|r| r.lib.find(&now)).is_some());
    drop(shut);
    assert!(b.h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
    assert_eq!(b.items()[0].source.as_ref().map(|s| s.path.clone()), Some(now));
}

/// What was read already is on the board after a restart, also when rosier ends before it
/// was put there.
#[gpui::test]
fn what_comes_as_rosier_ends_is_kept(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let (_shut, gate) = async_channel::bounded(1);
    let dir = b.root().join("Pictures/trip");
    b.h.update(|r, cx| {
        probe::close_gate("board", gate);
        r.boards.put(
            On::test(),
            &r.lib,
            &r.nav,
            &mut r.ingest,
            &r.record,
            &r.home,
            (0..4).map(|k| Source { path: dir.join(format!("img_{k}.jpg")), page: None }).collect(),
            cx,
        );
    });
    let read = |r: &Rosier| (r.boards.work.came_so_far() == 4).then_some(());
    assert!(b.h.wait_for(read).is_some() && b.items().is_empty());
    let mut b = b.restart(cx);
    assert_eq!(b.items().len(), 4);
}

/// Pictures still being read as the boards are turned off go on no board.
#[gpui::test]
fn what_comes_after_the_boards_are_turned_off_goes_nowhere(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let (shut, gate) = async_channel::bounded(1);
    let dir = b.root().join("Pictures/trip");
    b.h.update(|r, cx| {
        probe::close_gate("board", gate);
        let all = (0..2).map(|k| Source { path: dir.join(format!("img_{k}.jpg")), page: None }).collect();
        r.boards.put(On::test(), &r.lib, &r.nav, &mut r.ingest, &r.record, &r.home, all, cx);
    });
    assert!(b.h.wait_for(|r| (r.boards.work.came_so_far() == 2).then_some(())).is_some());
    b.h.update(|r, cx| r.set_settings(|s| s.boards = false, cx));
    drop(shut);
    b.settle();
    b.h.update(|r, cx| r.set_settings(|s| s.boards = true, cx));
    assert!(b.items().is_empty());
}

/// Nor when the boards are turned on again before those pictures are read: they were for the
/// boards that went.
#[gpui::test]
fn what_was_coming_as_the_boards_went_stays_out_when_they_come_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let (shut, gate) = async_channel::bounded(1);
    let dir = b.root().join("Pictures/trip");
    b.h.update(|r, cx| {
        probe::close_gate("board", gate);
        let all = (0..2).map(|k| Source { path: dir.join(format!("img_{k}.jpg")), page: None }).collect();
        r.boards.put(On::test(), &r.lib, &r.nav, &mut r.ingest, &r.record, &r.home, all, cx);
    });
    assert!(b.h.wait_for(|r| (r.boards.work.came_so_far() == 2).then_some(())).is_some());
    b.h.update(|r, cx| r.set_settings(|s| s.boards = false, cx));
    b.h.update(|r, cx| r.set_settings(|s| s.boards = true, cx));
    drop(shut);
    b.settle();
    assert!(b.items().is_empty());
    // Nor at the end, which puts on the boards what was read so far.
    assert!(b.h.read(|r| r.boards.work.came_so_far() == 0), "nothing left to put there");
}

/// The last board shown comes back with the next start, also when the clock went back.
#[gpui::test]
fn the_board_shown_last_comes_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&TWO);
    let first = b.h.read(|r| r.boards.desk.id().unwrap());
    b.h.update(|r, cx| r.boards.new_board(&mut r.ingest, &r.record, &r.home, cx));
    let conn = rusqlite::Connection::open(b.h.read(|r| r.home.db().to_path_buf())).unwrap();
    conn.execute("UPDATE board SET used = used + 1000000 WHERE id <> ?1", [first]).unwrap();
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.ingest, &r.record, &r.home, first, cx));
    let mut b = b.restart(cx);
    assert_eq!(b.h.read(|r| r.boards.desk.id()), Some(first));
}

/// A picture asked for shows in the board as wide as it is by then.
#[gpui::test]
fn what_is_asked_for_is_seen_in_a_narrower_board(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    put_in_dock(&mut h, 1);
    let wide = h.read(|r| r.boards.plane().unwrap().0);
    h.update(|r, cx| {
        r.boards.change(
            &mut r.ingest,
            &r.record,
            |b| {
                b.board_mut().drag_began();
                b.board_mut().drag_to(&HashSet::from([1]), (wide - 170.0, 0.0));
                b.board_mut().drag_ended()
            },
            cx,
        );
    });
    let tile = pictures_shown(&mut h)[0];
    h.update(|r, cx| r.open(tile, cx));
    h.cx.simulate_resize(gpui::size(px(900.0), px(700.0)));
    h.settle();
    h.keys("shift-g");
    h.keys("g");
    h.settle();
    let (view, plane, i) =
        h.read(|r| (r.boards.board().view, r.boards.plane().unwrap(), r.boards.board().items()[0].clone()));
    assert!(plane.0 < wide - 50.0, "{plane:?} {wide}");
    let (x, _, w, _) = view.on_screen((i.x, i.y, i.w, i.h));
    assert!(x >= 0.0 && x + w <= plane.0 + 0.5, "{x} {w} of {plane:?}");
}

/// The board wherever it is, with the pointer over it and what that holds.
struct Rough {
    h: Harness,
    /// The folder of the library, which may be taken out of it.
    dir: PathBuf,
    at: gpui::Point<gpui::Pixels>,
    /// The buttons that are down.
    held: Vec<gpui::MouseButton>,
    rng: crate::queue::Rng,
    done: Vec<String>,
}

const ROUGH_KEYS: [&str; 44] = [
    "ctrl-z",
    "ctrl-z",
    "ctrl-z",
    "ctrl-shift-z",
    "ctrl-shift-z",
    "delete",
    "backspace",
    "ctrl-a",
    "escape",
    "escape",
    "escape",
    "z",
    "n",
    "n",
    "n",
    "shift-n",
    "0",
    "enter",
    "enter",
    "left",
    "right",
    "up",
    "t",
    "?",
    "+",
    "-",
    "g",
    "tab",
    "shift-tab",
    "r",
    "shift-r",
    "shift-h",
    "b",
    "p",
    "space",
    "q",
    "q",
    "ctrl-shift-n",
    "ctrl-f",
    "ctrl-b",
    "ctrl-enter",
    "f",
    "end",
    "home",
];

impl Rough {
    fn below(&mut self, n: usize) -> usize {
        self.rng.below(n)
    }

    /// Does `act` in the window that has the board.
    fn there<T>(&mut self, act: impl FnOnce(&mut VisualTestContext) -> T) -> T {
        let own = self.h.read(|r| r.boards.window()).map(|w| VisualTestContext::from_window(w.into(), &self.h.cx));
        let out = act(&mut own.unwrap_or_else(|| self.h.cx.clone()));
        self.h.settle();
        out
    }

    /// Draws it last, for its elements to be those known.
    fn draw(&mut self) {
        crate::ui::forget_drawn();
        self.there(|cx| {
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        });
    }

    fn board(&mut self) -> Option<Entity<BoardView>> {
        let (window, dock) = self.h.read(|r| (r.boards.window(), r.boards.dock().cloned()));
        window.and_then(|w| w.root(&mut self.h.cx).ok()).or(dock)
    }

    fn go(&mut self, to: gpui::Point<gpui::Pixels>) {
        self.at = to;
        let held = self.held.first().copied();
        self.there(|cx| cx.simulate_mouse_move(to, held, Modifiers::none()));
    }

    fn down(&mut self, button: gpui::MouseButton, times: usize, modifiers: Modifiers) {
        // No mouse presses one that is down.
        if self.held.contains(&button) {
            self.up(button);
        }
        let position = self.at;
        self.held.push(button);
        let ev = gpui::MouseDownEvent { button, position, modifiers, click_count: times, first_mouse: false };
        self.there(|cx| cx.simulate_event(ev));
    }

    fn up(&mut self, button: gpui::MouseButton) {
        let position = self.at;
        self.held.retain(|b| *b != button);
        let ev = gpui::MouseUpEvent { button, position, modifiers: Modifiers::none(), click_count: 1 };
        self.there(|cx| cx.simulate_event(ev));
    }

    /// Where something is drawn that has a name, most of all what lies on the board.
    fn some_place(&mut self) -> (String, gpui::Point<gpui::Pixels>) {
        self.draw();
        let mut named: Vec<_> = crate::ui::drawn().into_iter().chain(crate::ui::floating()).collect();
        // These end the window, or do what the windows of the tests cannot.
        named.retain(|(n, b)| {
            let ends = ["tb-min", "tb-max", "tb-close", "sidebar-add", "add-"];
            b.size.width > px(0.0) && !ends.iter().any(|e| n.starts_with(e))
        });
        let of_board = self.below(8) > 0;
        let few: Vec<_> = named.iter().filter(|(n, _)| n.starts_with("board-") == of_board).cloned().collect();
        let all = if few.is_empty() { named } else { few };
        if all.is_empty() {
            return ("nothing".into(), self.at);
        }
        let (name, b) = all[self.below(all.len())].clone();
        let (x, y) = ([0.5, 0.2, 0.8][self.below(3)], [0.5, 0.2, 0.85][self.below(3)]);
        let at = if self.below(5) == 0 {
            b.bottom_right() - point(px(1.0), px(1.0))
        } else {
            b.origin + point(b.size.width * x, b.size.height * y)
        };
        (name, at)
    }

    /// The text of the note that is written, unless nothing can come of it.
    fn draft(&mut self) -> Option<String> {
        self.h.read(|r| {
            let text = r.boards.draft().as_ref().map(|d| d.text.trim_end().to_owned());
            text.filter(|t| !t.trim().is_empty() && !r.boards.private() && !r.boards.board().locked)
        })
    }

    fn step(&mut self) {
        let written = self.draft();
        self.some_step();
        // Whatever ended the writing, the text is on the board. Another may have come there
        // with the next step.
        if let Some(text) = written.filter(|_| self.h.read(|r| r.boards.draft().is_none())) {
            let there = self.h.read(|r| r.boards.all_notes(&r.undo).contains(&text));
            assert!(there, "{text:?} is lost\n{}", self.done.join("\n"));
        }
        self.sound();
    }

    fn some_step(&mut self) {
        let button = if self.below(5) == 0 { Middle } else { Left };
        let shift = Modifiers { shift: self.below(4) == 0, ..Modifiers::none() };
        let did = match self.below(26) {
            0..=3 => {
                let (name, at) = self.some_place();
                self.go(at);
                format!("over {name} {at:?}")
            }
            4..=6 => {
                let by = point(px(self.below(500) as f32 - 250.0), px(self.below(400) as f32 - 200.0));
                self.go(self.at + by);
                format!("moved by {by:?}")
            }
            7 | 8 => {
                self.down(button, 1, shift);
                format!("{button:?} pressed {shift:?}")
            }
            9 | 10 => {
                let button = self.held.last().copied().unwrap_or(button);
                self.up(button);
                format!("{button:?} let go")
            }
            11..=13 => {
                let (name, at) = self.some_place();
                self.go(at);
                self.down(Left, 1, shift);
                self.up(Left);
                if self.below(6) == 0 {
                    self.down(Left, 2, shift);
                    self.up(Left);
                    format!("{name} pressed twice")
                } else {
                    format!("{name} clicked {shift:?}")
                }
            }
            14 => {
                let (position, lines) = (self.at, self.below(9) as f32 - 4.0);
                let delta = gpui::ScrollDelta::Lines(point(0.0, lines));
                self.there(|cx| cx.simulate_event(gpui::ScrollEvent { position, delta, ..Default::default() }));
                format!("wheel {lines}")
            }
            15 => {
                let text = ["note\n", "二行", "a", " "][self.below(4)];
                self.there(|cx| cx.simulate_input(text));
                format!("typed {text:?}")
            }
            16 => {
                let k = self.below(10);
                let (name, page) = match k {
                    0..=5 => (format!("trip/img_{k}.jpg"), None),
                    6 => ("clip.webm".into(), None),
                    _ => ("book.cbz".into(), Some(k - 7)),
                };
                let path = self.dir.join(name);
                self.h.update(|r, cx| {
                    r.boards.put(
                        On::test(),
                        &r.lib,
                        &r.nav,
                        &mut r.ingest,
                        &r.record,
                        &r.home,
                        vec![Source { path, page }],
                        cx,
                    );
                });
                format!("picture {k} put")
            }
            17 => self.around(),
            18 => {
                let gray = self.below(4) as u8 * 60;
                self.there(|cx| {
                    cx.write_to_clipboard(super::board_collect::copied(gray));
                    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-v" } else { "ctrl-v" });
                });
                format!("picture {gray} pasted")
            }
            19 => {
                let away = self.h._dir.0.join("away");
                if !away.exists() {
                    (0..3).for_each(|k| picture(&away.join(format!("img_{k}.png")), 50, 40 + k * 9, k as u8 * 70));
                }
                let k = self.below(4);
                let what = if k == 3 { away } else { away.join(format!("img_{k}.png")) };
                let at = self.at;
                self.there(|cx| super::board_collect::drop_in(cx, &[what], at));
                // It ends as a button does that is let go of.
                self.held.retain(|b| *b != Left);
                format!("file {k} dropped at {at:?}")
            }
            _ => {
                let key = ROUGH_KEYS[self.below(ROUGH_KEYS.len())];
                let keys = if cfg!(target_os = "macos") { key.replace("ctrl-", "cmd-") } else { key.to_string() };
                self.there(|cx| cx.simulate_keystrokes(&keys));
                key.into()
            }
        };
        self.done.push(did);
    }

    /// Something from outside of the board.
    fn around(&mut self) -> String {
        let k = self.below(6);
        match self.below(10) {
            9 => {
                use crate::library::Scope;
                let to = if k < 4 { Scope::Boards } else { Scope::All };
                self.h.update(|r, cx| r.set_scope(to.clone(), cx));
                format!("the library shows {to:?}")
            }
            0 | 1 => {
                let apart = self.h.read(|r| r.boards.window().is_none());
                self.h.update(|r, cx| r.set_board_apart(apart, cx));
                // The button is let go of over another window.
                self.held.clear();
                format!("apart {apart}")
            }
            2 => {
                let of = |k: usize| self.dir.join(format!("trip/img_{k}.jpg"));
                let (from, to) = (of(k), of((k + 1) % 6));
                let away = from.with_extension("away");
                for (a, b) in [(&from, &away), (&to, &from), (&away, &to)] {
                    _ = std::fs::rename(a, b);
                }
                self.h.update(|r, cx| r.boards.look_after_board(&r.record, &r.home, cx));
                format!("files {k} and the next change names")
            }
            3 => {
                self.h.update(|r, cx| r.boards.new_board(&mut r.ingest, &r.record, &r.home, cx));
                "new board".into()
            }
            4 => {
                self.h.update(|r, cx| {
                    let last = r.boards.list().last().map(|b| b.id);
                    last.into_iter().for_each(|id| {
                        r.boards.open_board(On::test(), &mut r.ingest, &r.record, &r.home, id, cx);
                    });
                });
                "the last board".into()
            }
            5 => {
                self.h.update(|r, cx| {
                    if k == 0 {
                        r.boards.delete_board(&mut r.ingest, &r.record, &r.home, &mut r.undo, cx);
                    } else {
                        r.boards.bring_board_back(&mut r.ingest, &r.record, &mut r.undo, cx);
                    }
                });
                format!("deleted or brought back {k}")
            }
            6 => {
                self.h.update(|r, cx| r.board_to_panes(cx));
                "to the panes".into()
            }
            7 => {
                self.h.update(|r, cx| r.back_from_board(cx));
                "back from the panes".into()
            }
            _ => {
                let size = [(1000.0, 700.0), (640.0, 420.0), (1500.0, 900.0)][k % 3];
                self.there(|cx| cx.simulate_resize(gpui::size(px(size.0), px(size.1))));
                format!("window of {size:?}")
            }
        }
    }

    /// What holds at any time.
    fn sound(&mut self) {
        let done = self.done.join("\n");
        let windows = |h: &mut Harness| {
            h.cx.run_until_parked();
            let open =
                h.cx.update(|_, app| app.windows().iter().filter(|w| w.downcast::<BoardView>().is_some()).count());
            (open, h.read(|r| usize::from(r.boards.window().is_some())))
        };
        let (mut open, mut known) = windows(&mut self.h);
        if open != known {
            // The lock closes one a moment later.
            self.h.cx.executor().advance_clock(Duration::from_millis(120));
            (open, known) = windows(&mut self.h);
        }
        assert_eq!(open, known, "windows of the board\n{done}");
        let (held, board) = (!self.held.is_empty(), self.board());
        let Some(board) = board else { return };
        if self.h.read(|r| r.shell.lock.covers()) {
            return;
        }
        // What was let go of over another view is noticed with the next move.
        if self.held.is_empty() {
            self.go(self.at);
        }
        if self.h.read(|r| r.boards.window().is_none() && !r.nav.in_library()) {
            return;
        }
        let lost = self.there(|cx| cx.update(|window, app| board.read(app).loses_keys(window)));
        if lost {
            self.draw();
            let all = crate::ui::drawn().into_iter().chain(crate::ui::floating());
            let under: Vec<_> = all.filter(|(_, b)| b.contains(&self.at)).map(|(n, _)| n).collect();
            panic!("the keys go nowhere at {:?} on {under:?}\n{done}", self.at);
        }
        let nobody = self.there(|cx| cx.update(|window, app| window.focused(app).is_none()));
        assert!(!nobody, "nothing has the keys\n{done}");
        let drags = self.h.cx.update(|_, app| board.read(app).drags());
        self.h.read(|r| {
            let b = &r.boards;
            let ids: HashSet<u64> = b.board().items().iter().map(|i| i.id).collect();
            assert_eq!(ids.len(), b.board().items().len(), "{done}");
            assert!(b.picked().is_subset(&ids), "picked {:?} of {ids:?}\n{done}", b.picked());
            assert!(b.looking().is_none_or(|id| ids.contains(&id)), "{done}");
            assert!(!b.board().dragging() || drags, "a drag that nobody holds\n{done}");
            assert!(held || !drags, "dragged without a button\n{done}");
            assert!(
                !b.notes_hidden() || b.desk.picked_pictures().len() == b.picked().len(),
                "a hidden note is picked\n{done}"
            );
            let sources: Vec<_> = b.board().items().iter().filter_map(|i| i.source.as_ref()).collect();
            assert_eq!(sources.iter().collect::<HashSet<_>>().len(), sources.len(), "one is there twice\n{done}");
            let own = b.folder().unwrap_or_default();
            for s in sources.iter().filter(|s| !r.lib.holds(&s.path) && !r.boards.private()) {
                // What the library had may have left it since.
                let copy = s.path.components().any(|c| c.as_os_str() == "boards" || c.as_os_str() == "away");
                assert!(!copy || s.path.starts_with(&own), "{:?} is not in {own:?}\n{done}", s.path);
            }
        });
    }

    /// Lets go of everything, and opens the board in its own window.
    fn rest(mut self, cx: &mut TestAppContext) -> Open {
        for button in [Left, Middle] {
            self.up(button);
        }
        if self.h.read(|r| r.shell.lock.covers()) {
            self.h.keys("q");
        }
        self.sound();
        self.h.keys("escape escape escape");
        self.h.update(|r, cx| {
            r.back_from_board(cx);
            if r.boards.window().is_none() {
                r.set_board_apart(true, cx);
            }
        });
        let opens = self.h.wait_for(|r| r.boards.window()).is_some();
        let state = self.h.read(|r| {
            (r.shell.lock.covers(), r.boards.unread(), r.nav.screen(), r.lib.sources().len(), r.shell.dialog_open())
        });
        assert!(opens, "the board does not open, {state:?}\n{}", self.done.join("\n"));
        of(self.h, cx)
    }
}

/// However roughly it is handled, the board goes on working, and a restart has it as it was.
#[gpui::test]
fn the_board_survives_rough_hands(cx: &mut TestAppContext) {
    // ROSIER_ROUGH=1000-1100 goes through others, and ROSIER_ROUGH_STEPS takes longer.
    let seeds = std::env::var("ROSIER_ROUGH").ok().and_then(|s| {
        let (a, b) = s.split_once('-')?;
        Some(a.parse::<u64>().ok()?..b.parse::<u64>().ok()?)
    });
    let steps = std::env::var("ROSIER_ROUGH_STEPS").ok().and_then(|s| s.parse().ok()).unwrap_or(80);
    for seed in seeds.unwrap_or(1..4) {
        let dir = TempDir::new("rough");
        let src = library(&dir.0);
        comic(&src.join("book.cbz"), (1..=5).map(|k| png(40, 40 + 9 * k, k as u8 * 25)));
        if rosier_media::mpv::can_load() {
            let clip = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
            std::fs::copy(clip, src.join("clip.webm")).unwrap();
        }
        let mut h = Harness::open_in(cx, dir, vec![src]);
        assert!(h.wait_for(|r| (!r.is_reading() && !r.browser.tiles.shown().is_empty()).then_some(())).is_some());
        h.keys("g");
        let dir = h.read(|r| r.lib.sources()[0].path.clone());
        let mut b = Rough {
            h,
            dir,
            at: point(px(700.0), px(300.0)),
            held: Vec::new(),
            rng: crate::queue::Rng::of(seed),
            done: vec![format!("seed {seed}")],
        };
        for _ in 0..steps {
            b.step();
        }
        let done = b.done.join("\n");
        let mut b = b.rest(cx);
        b.settle();
        works(&mut b, &done);
        let end = b.items();
        let mut steps = 0;
        while b.h.read(|r| r.boards.board().can_undo()) {
            let before = b.items();
            b.h.update(|r, cx| r.boards.change(&mut r.ingest, &r.record, |b| b.board_mut().undo(), cx));
            assert_ne!(b.items(), before, "a step of nothing\n{done}");
            steps += 1;
        }
        for _ in 0..steps {
            b.h.update(|r, cx| r.boards.change(&mut r.ingest, &r.record, |b| b.board_mut().redo(), cx));
        }
        assert_eq!(b.items(), end, "undone and redone it is another\n{done}");
        let private = b.h.read(|r| r.record.private().on());
        let (end, view) = (b.items(), b.h.read(|r| r.boards.board().view));
        let b = if private {
            b
        } else {
            println!("{done}");
            let which = b.h.read(|r| (r.boards.desk.id(), r.boards.list().to_vec()));
            let mut b = b.restart(cx);
            let now = b.h.read(|r| (r.boards.desk.id(), r.boards.list().to_vec()));
            assert_eq!(now.0, which.0, "another board, of {which:?} and {now:?}\n{done}");
            assert_eq!((b.items(), b.h.read(|r| r.boards.board().view)), (end, view), "{done}");
            b
        };
        done_with(b, cx);
    }
}
