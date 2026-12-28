//! The boards in the library's place, chosen in the sidebar.

use super::board::*;
use super::*;
use crate::library::Scope;

fn click(h: &mut Harness, name: &str) {
    h.settle();
    let at = crate::ui::drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
}

fn faces(r: &Rosier) -> Vec<(usize, usize)> {
    let all = r.boards.listed();
    all.iter().filter_map(|b| r.boards.faces.get(&b.id)).map(|f| (f.items.len(), f.images.len())).collect()
}

fn wait_faces(h: &mut Harness, want: &[(usize, usize)]) {
    let there = h.wait_for(|r| (faces(r) == want).then_some(())).is_some();
    assert!(there, "{:?}, not {want:?}", h.read(faces));
}

fn two_boards(cx: &mut TestAppContext) -> Harness {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    b.keys("escape n");
    b.board.simulate_input("light");
    b.keys("escape escape");
    b.h.update(|r, cx| r.rename_board("Owls", cx));
    b.h.update(|r, cx| r.new_board(cx));
    b.put(&["trip/img_2.jpg"]);
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.update(|r, cx| r.set_board_apart(false, cx));
    h.update(|r, cx| r.toggle_board(cx));
    h.settle();
    assert!(h.read(|r| !r.board_open()));
    h
}

/// Each board is there as it is laid out, in the order they were made. A click opens it
/// beside the list, which then follows what is changed on it. The pictures go with the list.
#[gpui::test]
fn boards_are_listed_as_they_are_laid_out(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    click(&mut h, "side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    let ids: Vec<i64> = h.read(|r| r.boards.listed().iter().map(|b| b.id).collect());
    click(&mut h, &format!("board-tile-{}", ids[0]));
    h.settle();
    assert_eq!(h.read(|r| (r.boards.current(), r.boards.name.clone())), (Some(ids[0]), "Owls".into()));
    assert!(h.read(|r| r.boards.dock.is_some() && r.scope == Scope::Boards));
    assert_eq!(h.read(|r| r.boards.listed().iter().map(|b| b.id).collect::<Vec<_>>()), ids, "none moves");
    h.update(|r, cx| r.on_board(|b| b.board.undo(), cx));
    wait_faces(&mut h, &[(2, 2), (1, 1)]);
    click(&mut h, "board-tile-new");
    h.settle();
    wait_faces(&mut h, &[(2, 2), (1, 1), (0, 0)]);
    h.update(|r, cx| r.delete_board(cx));
    wait_faces(&mut h, &[(2, 2), (1, 1)]);
    click(&mut h, "side-all");
    assert!(h.read(|r| r.boards.faces.is_empty() && !r.shown.is_empty()));
}

/// After a start the boards are counted before one is opened, and the list comes back. The
/// arrows go through it, and Enter opens one.
#[gpui::test]
fn the_list_of_boards_comes_back(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.update(|r, cx| r.set_scope(Scope::Boards, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert_eq!(h.read(|r| (r.scope.clone(), r.boards.list.len(), r.board_open())), (Scope::Boards, 2, false));
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    let ids: Vec<i64> = h.read(|r| r.boards.listed().iter().map(|b| b.id).collect());
    h.keys("right right");
    assert_eq!(h.read(|r| r.boards.at), Some(ids[1]));
    h.keys("home");
    assert_eq!(h.read(|r| r.boards.at), Some(ids[0]));
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.boards.current()), Some(ids[0]));
    assert!(h.read(|r| r.board_open()));
}

/// Private mode lists none, and a file hidden from the library is blank in the list.
#[gpui::test]
fn the_list_shows_nothing_hidden(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    let i = h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with("trip/img_2.jpg")).unwrap());
    h.update(|r, cx| r.toggle_hidden(i, cx));
    click(&mut h, "side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 0)]);
    h.keys("ctrl-shift-n");
    h.settle();
    assert_eq!(h.read(|r| (r.scope.clone(), r.boards.faces.len())), (Scope::All, 0));
    crate::ui::forget_drawn();
    h.cx.update(|window, _| window.refresh());
    h.settle();
    assert!(crate::ui::drawn_bounds("side-boards").is_none());
    h.keys("ctrl-shift-n");
    h.settle();
    click(&mut h, "side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 0)]);
}

/// Who has no board has no row for them. With the last one deleted the list stays, and the
/// next is made from it.
#[gpui::test]
fn the_first_board_is_made_from_the_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    assert!(crate::ui::drawn_bounds("side-boards").is_none());
    h.keys("g");
    h.settle();
    click(&mut h, "side-boards");
    h.update(|r, cx| r.set_scope(Scope::Boards, cx));
    wait_faces(&mut h, &[(0, 0)]);
    h.keys("g");
    click(&mut h, "board-tile-new");
    assert_eq!(h.read(|r| (r.boards.list.len(), r.boards.dock.is_some())), (2, true));
}
