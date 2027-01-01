//! The boards in the library's place, chosen in the sidebar.

use super::board::*;
use super::*;
use crate::boards::At;
use crate::library::Scope;

fn faces(r: &Rosier) -> Vec<(usize, usize)> {
    let all = r.boards.shelf.listed();
    all.iter().filter_map(|b| r.boards.faces().get(&b.id)).map(|f| (f.items.len(), f.images.len())).collect()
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
    b.h.update(|r, cx| r.boards.rename_board(&r.base.record, "Owls", cx));
    b.h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    b.put(&["trip/img_2.jpg"]);
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.update(|r, cx| r.set_board_apart(false, cx));
    h.update(|r, cx| r.toggle_board(cx));
    h.settle();
    assert!(h.read(|r| !r.boards.stand.is_open()));
    h
}

/// Each board is there as it is laid out, in the order they were made. A click opens it
/// beside the list, which then follows what is changed on it. The pictures go with the list.
#[gpui::test]
fn boards_are_listed_as_they_are_laid_out(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    let ids: Vec<i64> = h.read(|r| r.boards.shelf.listed().iter().map(|b| b.id).collect());
    h.click(&format!("board-tile-{}", ids[0]));
    h.settle();
    assert_eq!(h.read(|r| (r.boards.desk.id(), r.boards.name().to_owned())), (Some(ids[0]), "Owls".into()));
    assert!(h.read(|r| r.boards.dock().is_some() && r.browser.listing().scope == Scope::Boards));
    assert_eq!(h.read(|r| r.boards.shelf.listed().iter().map(|b| b.id).collect::<Vec<_>>()), ids, "none moves");
    h.update(|r, cx| r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().undo(), cx));
    wait_faces(&mut h, &[(2, 2), (1, 1)]);
    h.click("board-tile-new");
    h.settle();
    wait_faces(&mut h, &[(2, 2), (1, 1), (0, 0)]);
    h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    wait_faces(&mut h, &[(2, 2), (1, 1)]);
    h.click("side-all");
    assert!(h.read(|r| r.boards.faces().is_empty() && !r.browser.tiles.shown().is_empty()));
}

/// After a start the boards are counted before one is opened, and the list comes back. The
/// arrows go through it, and Enter opens one.
#[gpui::test]
fn the_list_of_boards_comes_back(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.update(|r, cx| r.set_scope(Scope::Boards, cx));
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.boards.list().len(), r.boards.stand.is_open())),
        (Scope::Boards, 2, false)
    );
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    let ids: Vec<i64> = h.read(|r| r.boards.shelf.listed().iter().map(|b| b.id).collect());
    h.keys("right right");
    assert_eq!(h.read(|r| r.boards.at()), Some(At::Board(ids[1])));
    h.keys("home");
    assert_eq!(h.read(|r| r.boards.at()), Some(At::Board(ids[0])));
    h.keys("enter");
    h.settle();
    assert_eq!(h.read(|r| r.boards.desk.id()), Some(ids[0]));
    assert!(h.read(|r| r.boards.stand.is_open()));
}

/// A board made from the list before the others are read is added to them. The one made last is on
/// screen at the next start.
#[gpui::test]
fn a_board_made_before_the_list_is_read_is_one_more(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.update(|r, cx| r.set_scope(Scope::Boards, cx));
    let (open, gate) = async_channel::bounded::<()>(1);
    probe::close_gate_at_start("boards", gate);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|_| (probe::at_gate("boards").0 == 1).then_some(())).is_some());
    h.update(|r, cx| r.new_listed(cx));
    drop(open);
    h.settle();
    assert_eq!(h.read(|r| r.boards.list().len()), 3);
    let made = h.read(|r| r.boards.desk.id());
    // Another is opened and one is made in one go, before anything is saved.
    let last = h.update(|r, cx| {
        let other = r.boards.shelf.listed()[0].id;
        r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, other, cx);
        r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx);
        r.boards.desk.id()
    });
    assert_ne!(last, made);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.boards.list().len() == 4).then_some(())).is_some());
    assert_eq!(h.read(|r| r.boards.desk.id()), last);
}

/// The boards are in the sidebar after private mode, though they were read during it.
#[gpui::test]
fn boards_read_during_private_mode_are_listed_after_it(cx: &mut TestAppContext) {
    let h = two_boards(cx);
    let (open, gate) = async_channel::bounded::<()>(1);
    probe::close_gate_at_start("boards", gate);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|_| (probe::at_gate("boards").0 == 1).then_some(())).is_some());
    h.update(|r, cx| r.toggle_private(cx));
    drop(open);
    h.settle();
    assert_eq!(h.read(|r| r.boards.list().len()), 0);
    h.update(|r, cx| r.toggle_private(cx));
    assert!(h.wait_for(|r| (r.boards.list().len() == 2).then_some(())).is_some());
}

/// Private mode lists none, and a file hidden from the library is blank in the list.
#[gpui::test]
fn the_list_shows_nothing_hidden(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    let i = h.read(|r| r.base.lib.entries().named("trip/img_2.jpg").unwrap());
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 0)]);
    h.keys("ctrl-shift-n");
    h.settle();
    assert_eq!(h.read(|r| (r.browser.listing().scope.clone(), r.boards.faces().len())), (Scope::All, 0));
    crate::ui::forget_drawn();
    h.cx.update(|window, _| window.refresh());
    h.settle();
    assert!(crate::ui::drawn_bounds("side-boards").is_none());
    h.keys("ctrl-shift-n");
    h.settle();
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 0)]);
}

/// Who has no board has no row for them. With the last one deleted the list stays, and the
/// next is made from it.
#[gpui::test]
fn the_first_board_is_made_from_the_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(crate::ui::drawn_bounds("side-boards").is_none());
    h.keys("g");
    h.settle();
    h.click("side-boards");
    h.update(|r, cx| r.set_scope(Scope::Boards, cx));
    wait_faces(&mut h, &[(0, 0)]);
    h.keys("g");
    h.click("board-tile-new");
    assert_eq!(h.read(|r| (r.boards.list().len(), r.boards.dock().is_some())), (2, true));
}

/// The tile that makes a board is the last for the keys as well, and Enter presses it.
#[gpui::test]
fn the_keys_make_a_new_board_from_the_list(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    h.keys("right right right right");
    assert_eq!(h.read(|r| r.boards.at()), Some(At::New));
    h.keys("left right enter");
    h.settle();
    assert_eq!(h.read(|r| (r.boards.list().len(), r.boards.stand.is_open())), (3, true));
    assert_eq!(h.read(|r| r.boards.at()), h.read(|r| r.boards.desk.id().map(At::Board)));
}

/// A tile that is clicked takes the keys from the sidebar.
#[gpui::test]
fn a_board_clicked_in_the_list_has_the_keys(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    let ids: Vec<i64> = h.read(|r| r.boards.shelf.listed().iter().map(|b| b.id).collect());
    for (tile, boards) in [(format!("board-tile-{}", ids[0]), 2), ("board-tile-new".into(), 3)] {
        h.keys("tab");
        assert!(h.read(|r| r.browser.sidebar().cursor.is_some()));
        h.click(&tile);
        assert!(h.read(|r| r.browser.sidebar().cursor.is_none()), "{tile}");
        assert_eq!(h.read(|r| (r.boards.list().len(), r.browser.listing().scope.clone())), (boards, Scope::Boards));
        h.update(|r, cx| r.toggle_board(cx));
        h.settle();
    }
}

/// A picture that is shown again comes back in the list, and the pictures are let go of
/// while the viewer is up. The list has the tile the keys were on when it is back.
#[gpui::test]
fn the_list_follows_what_is_hidden_and_the_viewer(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    let i = h.read(|r| r.base.lib.entries().named("trip/img_2.jpg").unwrap());
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    h.click("side-boards");
    wait_faces(&mut h, &[(3, 2), (1, 0)]);
    h.update(|r, cx| r.marker().toggle_hidden(i, cx));
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    h.keys("right");
    let at = h.read(|r| r.boards.at());
    assert!(at.is_some());
    h.update(|r, cx| r.go_split(cx));
    h.settle();
    assert!(h.read(|r| r.base.nav.in_player() && r.boards.faces().is_empty()));
    h.update(|r, cx| r.screens().browse(None, cx));
    h.settle();
    wait_faces(&mut h, &[(3, 2), (1, 1)]);
    assert_eq!(h.read(|r| r.boards.at()), at);
}

/// Esc goes back to the panes when one asked for a file, over the list of boards too.
#[gpui::test]
fn escape_takes_back_the_choice_over_the_list(cx: &mut TestAppContext) {
    let mut h = two_boards(cx);
    h.update(|r, cx| r.screens().browse(Some(0), cx));
    h.settle();
    h.click("side-boards");
    assert!(h.read(|r| r.base.nav.in_library() && r.viewer.picking_for().is_some() && r.viewer.pick_asked()));
    h.keys("escape");
    h.settle();
    assert!(h.read(|r| r.base.nav.in_player() && r.viewer.picking_for().is_none()));
}

/// After a start, before a board was opened, a picture of a folder that is no longer in the
/// library is as blank in the list as it is on the board.
#[gpui::test]
fn the_list_shows_nothing_of_a_removed_folder(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let other = b.root().join("Other");
    picture(&other.join("a.png"), 20, 30, 1);
    let other = other.canonicalize().unwrap();
    b.h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&other),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let file = other.join("a.png");
    b.put(&[file.to_str().unwrap()]);
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.update(|r, cx| {
        r.set_board_apart(false, cx);
        r.toggle_board(cx);
        let id = r.base.lib.sources().iter().find(|s| s.path == other).unwrap().id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
        r.set_scope(Scope::Boards, cx);
    });
    assert!(h.wait_for(|r| (r.base.lib.sources().len() == 1 && !r.base.ingest.is_reading()).then_some(())).is_some());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading() && !r.boards.faces().is_empty()).then_some(())).is_some());
    let blank = |r: &Rosier| {
        let item = r.boards.faces().values().next().unwrap().items.first().cloned();
        item.map(|i| r.boards.hidden_on_board(&r.base.lib, &r.base.ingest, i.source.as_ref().unwrap()))
    };
    assert_eq!(h.wait_for(blank), Some(true));
    assert!(!h.read(|r| r.boards.shelf.is_loaded()), "no board was opened");
}

/// With the thumbnails blurred the small pictures of the boards are too, in the list and in
/// the menu of the board, and from the moment that is set.
#[gpui::test]
fn the_boards_are_blurred_with_the_thumbnails(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let bars = b.root().join("Pictures/trip/bars.png");
    image::RgbImage::from_fn(256, 256, |x, _| image::Rgb([if x / 8 % 2 == 0 { 0 } else { 255 }; 3]))
        .save(&bars)
        .unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&bars).filter(|_| !r.base.ingest.is_reading())).is_some());
    b.put(&["trip/bars.png"]);
    let face = |r: &Rosier| {
        let f = r.boards.faces().values().next()?;
        f.images.values().next().and_then(|i| super::lock::lines(i))
    };
    let tiny = |r: &Rosier| {
        let of = r.boards.tiny().values().next()?;
        of.first()?.image.as_ref().and_then(|i| super::lock::lines(i))
    };
    b.h.update(|r, cx| {
        r.set_scope(Scope::Boards, cx);
        r.boards.read_tiny_boards(&r.base.lib, &r.base.settings, &r.base.home, cx);
    });
    let sharp = (b.h.wait_for(face).unwrap(), b.h.wait_for(tiny).unwrap());
    b.h.update(|r, cx| {
        r.base.settings.blur_thumbs = true;
        cx.notify();
    });
    b.settle();
    let blurred = (b.h.wait_for(face).unwrap(), b.h.wait_for(tiny).unwrap());
    assert!(blurred.0 * 4 < sharp.0 && blurred.1 * 4 < sharp.1, "{blurred:?} against {sharp:?}");
}

/// A picture is read as large as its part of the board is drawn. One small beside others
/// takes less memory, and more again once it is alone.
#[gpui::test]
fn the_list_reads_pictures_as_large_as_they_are_drawn(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let trip = b.root().join("Pictures/trip");
    for n in ["big_1.png", "big_2.png"] {
        image::RgbImage::from_fn(1200, 900, |x, y| image::Rgb([x as u8, y as u8, 90])).save(trip.join(n)).unwrap();
    }
    b.put(&["trip/big_1.png", "trip/big_2.png"]);
    b.h.update(|r, cx| {
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| {
                b.board_mut().drag_began();
                b.board_mut().drag_to(&HashSet::from([2]), (4000.0, 0.0));
                b.board_mut().drag_ended()
            },
            cx,
        );
        r.set_scope(Scope::Boards, cx);
    });
    let sizes = |r: &Rosier| {
        let f = r.boards.faces().values().next()?;
        let mut all: Vec<i32> = f.images.values().map(|i| i32::from(i.size(0).width)).collect();
        all.sort_unstable();
        (all.len() == f.items.len()).then_some(all)
    };
    let two = b.h.wait_for(sizes).unwrap();
    assert!(two.iter().all(|w| (16..=64).contains(w)), "{two:?}");
    b.h.update(|r, cx| {
        r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().take_off(&HashSet::from([2])), cx);
    });
    assert!(b.h.wait_for(|r| sizes(r).filter(|all| all.len() == 1 && all[0] >= 400)).is_some(), "it is read anew");
}
