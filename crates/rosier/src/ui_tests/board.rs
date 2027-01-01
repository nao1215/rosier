//! The board's window, worked with the pointer and the keys.

use crate::entries::nr;
use gpui::{ExternalPaths, FileDropEvent};

use super::*;
use crate::board::Source;
use crate::boards::BoardView;

/// The board's window, and rosier's.
pub(super) struct Open {
    pub(super) h: Harness,
    pub(super) view: Entity<BoardView>,
    pub(super) board: VisualTestContext,
}

pub(super) fn open(cx: &mut TestAppContext) -> Open {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    h.update(|r, cx| r.set_board_apart(true, cx));
    of(h, cx)
}

pub(super) fn open_of(mut h: Harness, cx: &mut TestAppContext) -> Open {
    h.update(|r, cx| r.set_board_apart(true, cx));
    of(h, cx)
}

pub(super) fn of(mut h: Harness, cx: &mut TestAppContext) -> Open {
    let Some(window) = h.wait_for(|r| r.boards.window()) else {
        let state = |r: &Rosier| {
            (r.boards.unread(), r.boards.apart(), r.boards.place(), r.shell.lock.covers(), r.base.nav.screen())
        };
        panic!("the board does not open: {:?}", h.read(state));
    };
    let view = window.root(cx).unwrap();
    let board = VisualTestContext::from_window(window.into(), cx);
    board.run_until_parked();
    Open { h, view, board }
}

impl Open {
    /// Quits and starts again. The board is open again too.
    pub(super) fn restart(self, cx: &mut TestAppContext) -> Open {
        let Open { h, view, board } = self;
        drop((view, board));
        let was = h.view.downgrade();
        let h = h.restart(cx);
        was.assert_released();
        of(h, cx)
    }

    pub(super) fn settle(&mut self) {
        self.h.settle();
        self.board.run_until_parked();
    }

    pub(super) fn put(&mut self, names: &[&str]) {
        let dir = self.h.read(|r| r.base.lib.sources()[0].path.clone());
        let sources: Vec<Source> = names.iter().map(|n| Source { path: dir.join(n), page: None }).collect();
        let n = self.items().len() + names.len();
        self.h.update(|r, cx| {
            r.boards.put(
                On::test(),
                &r.base.lib,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.record,
                &r.base.home,
                sources,
                cx,
            );
        });
        assert!(self.h.wait_for(|r| (r.boards.board().items().len() == n).then_some(())).is_some(), "{names:?}");
        self.settle();
    }

    pub(super) fn items(&mut self) -> Vec<std::sync::Arc<crate::board::Item>> {
        self.h.read(|r| r.boards.board().items().to_vec())
    }

    /// The middle of item `id` in the board's window.
    pub(super) fn at(&mut self, id: u64) -> gpui::Point<gpui::Pixels> {
        self.draw();
        middle(&format!("board-item-{id}"))
    }

    /// Draws the board's window last, whose elements are then those known.
    pub(super) fn draw(&mut self) {
        crate::ui::forget_drawn();
        self.board.update(|window, _| window.refresh());
        self.board.run_until_parked();
    }

    pub(super) fn drag(&mut self, from: gpui::Point<gpui::Pixels>, by: (f32, f32)) {
        self.board.simulate_mouse_move(from, None, Modifiers::none());
        self.board.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
        for k in 1..=4 {
            let part = k as f32 / 4.0;
            let to = from + point(px(by.0 * part), px(by.1 * part));
            self.board.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
        }
        self.board.simulate_mouse_up(from + point(px(by.0), px(by.1)), gpui::MouseButton::Left, Modifiers::none());
        self.settle();
    }

    pub(super) fn click(&mut self, name: &str) {
        self.draw();
        // The buttons show under the pointer.
        self.board.simulate_mouse_move(point(px(300.0), px(200.0)), None, Modifiers::none());
        self.board.run_until_parked();
        let at = middle(name);
        self.board.simulate_mouse_move(at, None, Modifiers::none());
        self.board.simulate_click(at, Modifiers::none());
        self.settle();
    }

    pub(super) fn hide_folder(&mut self, dir: PathBuf) {
        self.h.update(|r, cx| r.browser.set_hidden(&mut r.base, dir.clone(), true, cx));
        let hidden = |r: &Rosier| (r.base.lib.excluded().contains(&dir) && !r.base.ingest.is_reading()).then_some(());
        assert!(self.h.wait_for(hidden).is_some());
        self.settle();
    }

    /// The folder of the test, as the library names it. On macOS that is another path.
    pub(super) fn root(&self) -> PathBuf {
        rosier_media::media::canonical_or_original(&self.h._dir.0)
    }

    pub(super) fn keys(&mut self, keys: &str) {
        let keys = if cfg!(target_os = "macos") { keys.replace("ctrl-", "cmd-") } else { keys.to_string() };
        self.board.simulate_keystrokes(&keys);
        self.settle();
    }
}

/// The middle of what is drawn as `name`.
pub(super) fn middle(name: &str) -> gpui::Point<gpui::Pixels> {
    let floats = || crate::ui::floating().into_iter().find(|(n, _)| n == name).map(|(_, b)| b.center());
    crate::ui::drawn_bounds(name)
        .map(|b| b.center())
        .or_else(floats)
        .unwrap_or_else(|| panic!("{name} is not on screen"))
}

pub(super) fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

/// A picture goes where it is dragged, over another too, and takes the size a corner
/// is dragged to. Undo takes one step back each time, and all of it is there after a
/// restart.
#[gpui::test]
fn pictures_go_anywhere_at_any_size(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    let (first, second) = (b.items()[0].clone(), b.items()[1].clone());
    let zoom = b.h.read(|r| r.boards.board().view.zoom);
    let (from, to) = (b.at(1), b.at(2));
    b.drag(from, (f32::from(to.x - from.x), f32::from(to.y - from.y)));
    let now = b.items();
    assert!(close(now[1].x + now[1].w / 2.0, second.x + second.w / 2.0), "{now:?}");
    assert_eq!(now[0], second, "the other one stays");
    // It came in front of the other. Sent behind it and back, it is sized by its
    // corner.
    b.click("board-more");
    b.click("board-back");
    assert_eq!(b.items()[0].id, 1);
    b.click("board-more");
    b.click("board-front");
    assert_eq!(b.items().last().unwrap().id, 1);
    let was = b.items()[1].clone();
    let corner = b.at(1) + point(px(was.w * zoom / 2.0), px(was.h * zoom / 2.0));
    b.drag(corner, (was.w * zoom * 0.5, was.h * zoom * 0.5));
    let now = b.items()[1].clone();
    assert!(close(now.w, was.w * 1.5) && close(now.h, was.h * 1.5), "{was:?} {now:?}");
    assert!(close(now.x, was.x) && close(now.y, was.y), "the corner across stays");
    let end = b.items();
    b.keys("ctrl-z ctrl-z ctrl-z ctrl-z");
    assert_eq!(b.items(), [first, second]);
    b.keys("ctrl-shift-z ctrl-shift-z ctrl-shift-z ctrl-shift-z");
    assert_eq!(b.items(), end);
    let mut b = b.restart(cx);
    assert_eq!(b.items(), end, "the board and its window are back");
}

/// The padlock keeps everything. A drag moves the view, and new pictures come in.
#[gpui::test]
fn the_padlock_keeps_the_pictures_in_place(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    b.keys("z");
    assert!(b.h.read(|r| r.boards.board().locked));
    let (items, view) = (b.items(), b.h.read(|r| r.boards.board().view));
    let at = b.at(1);
    b.drag(at, (60.0, 30.0));
    assert_eq!(b.items(), items);
    assert!(b.h.read(|r| r.boards.board().view != view), "the view moved");
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    assert_eq!(b.h.read(|r| r.boards.picked().len()), 1, "a click still picks");
    b.keys("delete ctrl-z n");
    b.click("board-lock");
    assert!(!b.h.read(|r| r.boards.board().locked));
    assert_eq!(b.items(), items);
    b.keys("z");
    b.put(&["trip/img_2.jpg"]);
    assert_eq!(b.items()[..2], items[..]);
}

/// A drag over free space picks what it covers, and those move together.
#[gpui::test]
fn a_band_picks_and_they_move_together(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg", "trip/img_2.jpg"]);
    b.keys("escape 0");
    let size = b.board.update(|window, _| window.viewport_size());
    let from = point(px(12.0), px(56.0));
    b.drag(from, (f32::from(size.width) - 24.0, f32::from(size.height) - 68.0));
    assert_eq!(b.h.read(|r| r.boards.picked().len()), 3);
    let before = b.items();
    let zoom = b.h.read(|r| r.boards.board().view.zoom);
    let at = b.at(2);
    b.drag(at, (40.0, 20.0));
    for (now, was) in b.items().iter().zip(&before) {
        assert!(close(now.x, was.x + 40.0 / zoom) && close(now.y, was.y + 20.0 / zoom));
    }
    b.keys("delete");
    assert!(b.items().is_empty());
    b.keys("ctrl-z");
    assert_eq!(b.items().len(), 3);
}

/// A sticky note is written where it lies, over more lines, with the letters that are
/// keys of the board otherwise. It has a color, goes with the picture it is stuck on, and
/// is there after a restart.
#[gpui::test]
fn a_sticky_note_is_written_on_a_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    b.board.simulate_input("nzt 目の色");
    b.keys("enter");
    b.board.simulate_input("bleu");
    b.keys("left left backspace");
    b.keys("escape");
    let note = b.items()[1].clone();
    assert_eq!((note.note.as_str(), &note.source), ("nzt 目の色\nbeu", &None));
    assert!(!b.h.read(|r| r.boards.board().locked), "a letter went to the board");
    // In another color, which the next one has too.
    b.click("board-color-2");
    assert_eq!(b.items()[1].color, 2);
    let (picture, note) = (b.items()[0].clone(), b.items()[1].clone());
    let at = b.at(1) - point(px(40.0), px(30.0));
    b.drag(at, (60.0, 50.0));
    let now = b.items();
    let by = |a: &crate::board::Item, b: &crate::board::Item| (a.x - b.x, a.y - b.y);
    let (p, n) = (now.iter().find(|i| i.id == 1).unwrap(), now.iter().find(|i| i.id == 2).unwrap());
    assert!(
        by(p, &picture).0 > 1.0 && close(by(p, &picture).0, by(n, &note).0) && close(by(p, &picture).1, by(n, &note).1)
    );
    // Pressed twice it is written on. The IME's word stays as something else is pressed.
    let at = b.at(2);
    b.board.simulate_event(gpui::MouseDownEvent { position: at, click_count: 2, ..Default::default() });
    b.board.simulate_mouse_up(at, gpui::MouseButton::Left, Modifiers::none());
    b.settle();
    assert!(b.view.read_with(&b.board, |v, _| v.writes()), "a double click writes");
    b.keys("ctrl-a");
    b.board.simulate_input("other");
    b.keys("ctrl-z ctrl-shift-z");
    b.board.simulate_click(point(px(20.0), px(60.0)), Modifiers::none());
    b.settle();
    assert_eq!(b.items().iter().find(|i| i.id == 2).unwrap().note, "other");
    // With nothing picked it lies in the middle, and one left empty is none.
    b.keys("escape n escape");
    assert_eq!(b.items().len(), 2);
    b.keys("n");
    b.board.simulate_input("Birds");
    b.keys("ctrl-enter");
    assert_eq!((b.items()[2].note.as_str(), b.items()[2].color), ("Birds", 2));
    let was = b.items();
    let mut b = b.restart(cx);
    assert_eq!(b.items(), was);
}

/// A long note written on a picture goes with it, though most of it hangs out below.
#[gpui::test]
fn a_long_note_goes_with_its_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    for _ in 0..25 {
        b.board.simulate_input("line");
        b.keys("enter");
    }
    b.keys("escape");
    let (picture, note) = (b.items()[0].clone(), b.items()[1].clone());
    assert!(note.y + note.h / 2.0 > picture.y + picture.h, "{note:?} is not long enough for {picture:?}");
    b.h.update(|r, cx| {
        r.boards.board_mut().view.show((picture.x, picture.y, picture.w, picture.h), (800.0, 500.0));
        cx.notify();
    });
    b.settle();
    let size = b.h.read(|r| r.boards.board().view.zoom) * picture.w;
    let at = b.at(1) - point(px(size * 0.4), px(0.0));
    b.drag(at, (60.0, 0.0));
    let now = b.items();
    let by = |id: u64, was: &crate::board::Item| now.iter().find(|i| i.id == id).unwrap().x - was.x;
    assert!(by(1, &picture) > 1.0);
    assert!(close(by(1, &picture), by(2, &note)), "{} {}", by(1, &picture), by(2, &note));
}

/// A note grows with its text, by its corner it takes any shape, and Shift+N hides all.
#[gpui::test]
fn a_sticky_note_grows_and_hides(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("escape n");
    for _ in 0..12 {
        b.board.simulate_input("line");
        b.keys("enter");
    }
    b.keys("escape");
    let note = b.items()[1].clone();
    assert!(note.h > 200.0, "{note:?}");
    b.h.update(|r, cx| {
        r.boards.board_mut().view.show((note.x, note.y, note.w, note.h), (800.0, 500.0));
        cx.notify();
    });
    b.settle();
    let zoom = b.h.read(|r| r.boards.board().view.zoom);
    let corner = b.at(2) + point(px(note.w * zoom / 2.0), px(note.h * zoom / 2.0));
    b.drag(corner, (60.0, -40.0));
    let now = b.items()[1].clone();
    assert!(close(now.w, note.w + 60.0 / zoom) && close(now.h, note.h - 40.0 / zoom), "{now:?} {note:?}");
    b.keys("shift-n");
    b.draw();
    assert!(!crate::ui::floating().iter().any(|(n, _)| n == "board-item-2"));
    b.keys("shift-n");
    b.draw();
    assert!(crate::ui::floating().iter().any(|(n, _)| n == "board-item-2"));
}

/// A comic is turned where it lies, past the page that lies there already. Undo brings the
/// page it had.
#[gpui::test]
fn a_comic_is_turned_on_the_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    put_pages(&mut b, "long.cbz", &[0, 2]);
    assert!(b.h.wait_for(|r| r.boards.board_book(&r.base.lib, &r.base.settings, 1)).is_some());
    let page = |b: &mut Open| b.items()[0].source.as_ref().unwrap().page.unwrap();
    let at = b.at(1);
    b.board.simulate_mouse_move(at, None, Modifiers::none());
    b.settle();
    b.draw();
    // It is read to the left, as comics are at first.
    let (n, pages, rtl) = b.h.read(|r| r.boards.board_book(&r.base.lib, &r.base.settings, 1).unwrap());
    assert_eq!((n, pages), (0, 30));
    let on = if rtl { "board-page-left-1" } else { "board-page-right-1" };
    let press = |b: &mut Open, name: &str| {
        let to = middle(name);
        b.board.simulate_mouse_move(to, None, Modifiers::none());
        b.board.simulate_click(to, Modifiers::none());
        b.settle();
        b.draw();
    };
    press(&mut b, on);
    assert_eq!(page(&mut b), 1);
    press(&mut b, on);
    assert_eq!(page(&mut b), 3, "the third lies there already");
    let source = |r: &Rosier| r.boards.board().item(1).unwrap().source.clone();
    assert!(
        b.h.wait_for(|r| r
            .boards
            .pictures()
            .get(&1)
            .filter(|p| Some(p.of.0.clone()) == source(r) && p.image.is_some())
            .map(|_| ()))
            .is_some()
    );
    b.keys("ctrl-z");
    assert_eq!(page(&mut b), 0);
    let tile = b.h.read(|r| r.base.lib.find(&r.boards.board().item(1).unwrap().source.as_ref().unwrap().path).unwrap());
    assert!(b.h.wait_for(|r| r.boards.board_book(&r.base.lib, &r.base.settings, 1)).is_some());
    b.h.update(|r, cx| {
        r.boards.turn_page(&r.base.lib, &r.base.settings, &mut r.base.ingest, &r.base.record, 1, true, cx);
    });
    assert_eq!(page(&mut b), 1);
    assert!(b.h.read(|r| r.tile_on_board(tile)), "it is there at another page");
}

/// The library with the board beside it.
pub(super) fn docked(cx: &mut TestAppContext) -> Harness {
    let mut h = Harness::open(cx, true);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && !r.browser.tiles.shown().is_empty()).then_some(())).is_some()
    );
    h.keys("g");
    h.settle();
    assert!(h.read(|r| r.boards.dock().is_some() && r.boards.window().is_none()));
    h
}

/// Tiles that show pictures, which not all of the library do.
pub(super) fn pictures_shown(h: &mut Harness) -> Vec<EntryIx> {
    h.read(|r| {
        let of = |n: &str| r.base.lib.find(&r.base.lib.sources()[0].path.join(n)).unwrap();
        ["pngs/shot_0.png", "pngs/shot_1.png", "pngs/shot_2.png"].map(of).to_vec()
    })
}

pub(super) fn on_plane(x: f32, y: f32) -> gpui::Point<gpui::Pixels> {
    let plane = crate::ui::floating().into_iter().find(|(n, _)| n == "board-plane").expect("the board shows").1;
    plane.origin + point(px(x), px(y))
}

pub(super) fn drag_in(h: &mut Harness, from: gpui::Point<gpui::Pixels>, to: gpui::Point<gpui::Pixels>) {
    h.cx.simulate_mouse_move(from, None, Modifiers::none());
    h.cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
    for k in 1..=5 {
        let part = k as f32 / 5.0;
        h.cx.simulate_mouse_move(from + (to - from) * part, gpui::MouseButton::Left, Modifiers::none());
    }
    h.cx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::none());
    h.settle();
}

/// A tile is dragged onto the board beside the library and lies where it was let go of.
/// A press that slips a little is a click, and dropped elsewhere nothing happens.
#[gpui::test]
fn a_tile_is_dragged_onto_the_board(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    let to = on_plane(150.0, 120.0);
    let from = middle(&format!("tile-{}", tiles[0]));
    drag_in(&mut h, from, to);
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    h.settle();
    let at = middle("board-item-1");
    assert!(close(f32::from(at.x), f32::from(to.x)) && close(f32::from(at.y), f32::from(to.y)), "{at:?} {to:?}");
    assert!(h.read(|r| r.tile_on_board(tiles[0]) && r.base.nav.in_library()));
    // The next one leaves it where it is.
    let from = middle(&format!("tile-{}", tiles[1]));
    drag_in(&mut h, from, on_plane(260.0, 300.0));
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    h.settle();
    assert_eq!(middle("board-item-1"), at);
    // On another tile it is let go of for nothing.
    let (one, other) = (middle(&format!("tile-{}", tiles[2])), middle(&format!("tile-{}", tiles[0])));
    drag_in(&mut h, one, other);
    assert!(h.read(|r| r.boards.board().items().len() == 2 && r.base.nav.in_library()));
    drag_in(&mut h, one, one + point(px(5.0), px(2.0)));
    assert!(h.read(|r| r.base.nav.in_player()), "it slipped, and is opened");
    // The board waits in the library.
    h.keys("escape");
    h.settle();
    assert!(h.read(|r| r.base.nav.in_library() && r.boards.dock().is_some()));
    assert_eq!(middle("board-item-1"), at);
}

/// The board beside the library has the keys once it was pressed, and the library has
/// them again after a press there. A note takes letters that are keys elsewhere.
#[gpui::test]
fn the_board_beside_the_library_has_its_own_keys(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    h.update(|r, _| r.browser.tiles.start_on(Some(tiles[0])));
    let from = middle(&format!("tile-{}", tiles[0]));
    drag_in(&mut h, from, on_plane(150.0, 120.0));
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    h.settle();
    let at = middle("board-item-1");
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    h.keys("n");
    h.cx.simulate_input("f p g 1");
    h.keys("escape");
    let state = |r: &Rosier| {
        (r.boards.board().items()[1].note.clone(), r.boards.dock().is_some(), r.viewer.pip.window().is_some())
    };
    assert_eq!(h.read(state), ("f p g 1".to_string(), true, false));
    let favorites = |r: &Rosier| r.base.lib.favorite_entries().len();
    h.keys("f z z delete");
    assert_eq!((h.read(favorites), h.read(|r| r.boards.board().items().len())), (0, 1));
    h.keys("ctrl-z");
    assert_eq!(h.read(|r| r.boards.board().items().len()), 2);
    h.keys("g");
    assert!(h.read(|r| r.boards.dock().is_none()), "G puts it away from there too");
    h.keys("g");
    h.settle();
    h.keys("delete");
    assert_eq!(h.read(|r| r.boards.board().items().len()), 2, "the library had the keys");
}

/// The board goes to a window of its own and back beside the library with all that is on
/// it and how it is looked at, and starts again the way it was left.
#[gpui::test]
fn the_board_moves_apart_and_back(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tile = pictures_shown(&mut h)[0];
    let from = middle(&format!("tile-{tile}"));
    drag_in(&mut h, from, on_plane(150.0, 120.0));
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    h.update(|r, _| r.boards.widen_dock(512.0));
    h.settle();
    let kept = |r: &Rosier| (r.boards.board().items().to_vec(), r.boards.board().view);
    let was = h.read(kept);
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.boards.dock().as_ref().map(|_| ())).is_some());
    h.settle();
    assert_eq!((h.read(kept), h.read(|r| r.boards.dock_shown())), (was.clone(), 512.0));
    h.update(|r, cx| r.set_board_apart(true, cx));
    let mut b = of(h, cx);
    assert!(b.h.read(|r| r.boards.dock().is_none()));
    assert_eq!(b.h.read(kept), was);
    // A tile let go of over that window goes there.
    let (path, place) =
        b.h.read(|r| (vec![r.base.lib.sources()[0].path.join("pngs/shot_1.png")], r.boards.place().unwrap()));
    let main = gpui::Bounds { origin: place.origin - point(px(2000.0), px(0.0)), size: place.size };
    b.h.update(|r, cx| {
        // The windows of the tests have twice the scale, which counts on Windows alone.
        r.boards.put_window(Some(place), None);
        r.boards.carried.drag(path, None);
        assert!(!r.tile_let_go_of(point(px(-900.0), px(0.0)), main, cx));
        r.boards.tile_dragged(&r.base.window, point(px(2200.0), px(242.0)), main, cx);
        assert_eq!(r.boards.over(), Some((200.0, 242.0)));
        assert!(r.tile_let_go_of(point(px(2200.0), px(242.0)), main, cx));
        assert!(r.boards.over().is_none() && r.boards.dragged().is_none());
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    let at = b.at(2);
    assert!(close(f32::from(at.x), 200.0) && close(f32::from(at.y), 242.0), "{at:?}");
    // On a screen of twice the scale it starts at 2000 of the desktop, not 1000.
    b.h.update(|r, cx| {
        let two = gpui::Bounds { origin: place.origin * 0.5 + point(px(1000.0), px(0.0)), size: place.size };
        let was = (r.boards.place(), r.boards.desk_scale());
        r.boards.put_window(Some(two), Some(2.0));
        r.boards.carried.drag(Vec::new(), None);
        r.boards.tile_dragged(
            &r.base.window,
            point(px(4400.0), px(484.0)),
            gpui::Bounds { origin: main.origin, size: place.size },
            cx,
        );
        assert_eq!(r.boards.over(), Some((200.0, 242.0)));
        r.boards.put_window(was.0, was.1);
        r.boards.carried.drop_all();
    });
    // Behind the main window the board gets nothing that is let go of over both.
    b.h.update(|r, cx| {
        let path = r.base.lib.sources()[0].path.join("pngs/shot_2.png");
        r.boards.put_window(r.boards.place(), None);
        r.boards.pin(false);
        r.boards.carried.drag(vec![path], None);
        assert!(!r.tile_let_go_of(point(px(200.0), px(242.0)), place, cx));
        r.boards.tile_dragged(&r.base.window, point(px(200.0), px(242.0)), place, cx);
        assert!(r.boards.over().is_none());
        r.boards.pin(true);
        r.boards.carried.let_go();
    });
    // Held at the right edge of the main window it goes back, and nowhere else.
    let edge = |x: f32| point(main.right() - px(x), main.top() + px(80.0));
    b.h.update(|r, cx| {
        r.boards.stand.held_over(edge(400.0), main, cx);
        r.board_let_go_of(cx);
        assert!(r.boards.apart());
        r.boards.stand.held_over(edge(40.0), main, cx);
        r.boards.stand.held_over(edge(400.0), main, cx);
        assert!(!r.boards.homing());
        r.boards.stand.held_over(edge(40.0), main, cx);
        r.board_let_go_of(cx);
        assert!(!r.boards.apart() && r.boards.dock().is_some() && !r.boards.homing());
        r.pull_board_out(point(px(700.0), px(300.0)), cx);
    });
    let Open { h, view, board } = b;
    drop((view, board));
    let mut b = of(h, cx);
    assert!(b.h.read(|r| r.boards.apart() && r.boards.dock().is_none()));
    let mut b = b.restart(cx);
    let was = b.h.read(kept);
    b.click("board-apart");
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.settle();
    assert!(h.read(|r| r.boards.window().is_none() && r.boards.dock().is_some()));
    assert_eq!(h.read(kept), was);
    // The lock takes it away, and it is back after.
    h.keys("q");
    assert!(h.read(|r| r.boards.dock().is_none()));
    h.keys("q");
    h.settle();
    assert!(h.read(|r| r.boards.dock().is_some()));
}

/// Closed in a window of its own, the board opens beside the library the next time. While
/// that window is open, G brings it to the front. The lock gives it back as it was.
#[gpui::test]
fn the_board_opens_beside_the_library(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.h.keys("g");
    b.settle();
    assert!(b.h.read(|r| r.boards.window().is_some() && r.boards.apart() && r.boards.dock().is_none()));
    b.h.keys("q");
    b.h.settle();
    b.h.keys("q");
    b.h.settle();
    assert!(b.h.wait_for(|r| r.boards.window().map(|_| ())).is_some());
    assert!(b.h.read(|r| r.boards.apart() && r.boards.dock().is_none()));
    let window = b.h.read(|r| r.boards.window()).unwrap();
    b.h.cx.update(|_, app| window.update(app, |_, window, _| window.remove_window()).unwrap());
    b.h.settle();
    assert!(b.h.wait_for(|r| r.boards.window().is_none().then_some(())).is_some());
    b.h.keys("g");
    b.h.settle();
    assert!(b.h.read(|r| !r.boards.apart() && r.boards.dock().is_some() && r.boards.window().is_none()));
}

/// A note without paper is no taller than its text, so that a press beside that reaches
/// the picture under it. It is so after a restart, and turns into a sticky note again.
#[gpui::test]
fn a_note_can_be_text_alone(cx: &mut TestAppContext) {
    use crate::board::CLEAR;
    let mut b = open(cx);
    b.keys("n");
    b.board.simulate_input("light");
    b.draw();
    b.click(&format!("board-color-{CLEAR}"));
    b.keys("escape");
    let note = b.items()[0].clone();
    assert_eq!((note.color, note.note.as_str()), (CLEAR, "light"));
    assert!(note.h < 60.0, "{note:?}");
    // It grows with what is written, and is lower again without that.
    b.keys("n end enter");
    b.board.simulate_input("and shade");
    b.keys("escape");
    let two = b.items()[0].h;
    assert!(two > note.h + 10.0, "{two} {note:?}");
    b.keys("n backspace backspace backspace backspace backspace backspace backspace backspace backspace backspace");
    b.keys("escape");
    assert!(close(b.items()[0].h, note.h), "{:?}", b.items());
    b.h.update(|r, _| r.save_session());
    let mut b = b.restart(cx);
    assert_eq!(b.items()[0].color, CLEAR);
    b.h.update(|r, _| r.boards.pick([1].into()));
    b.draw();
    b.click("board-color-2");
    assert_eq!(b.items()[0].color, 2);
    // Made larger as a sticky note, it takes no more room than its text without paper.
    b.h.update(|r, cx| {
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| {
                b.board_mut().drag_began();
                b.board_mut().size_to(1, crate::board::Corner { right: true, bottom: true }, (900.0, 900.0));
                b.board_mut().drag_ended()
            },
            cx,
        );
    });
    b.draw();
    b.click(&format!("board-color-{CLEAR}"));
    assert!(b.items()[0].h < note.h + 2.0, "{:?} {note:?}", b.items());
}

/// A board has pictures of the library alone, however they come. One whose folder
/// left the library keeps its place, and shows again once the folder is back.
#[gpui::test]
fn a_picture_from_elsewhere_is_copied(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let outside = b.h._dir.0.join("Outside");
    picture(&outside.join("a.png"), 20, 30, 1);
    let outside = outside.canonicalize().unwrap();
    let at = point(px(400.0), px(300.0));
    let paths = ExternalPaths(vec![outside.join("a.png"), outside.clone()].into());
    b.board.simulate_event(FileDropEvent::Entered { position: at, paths });
    b.board.simulate_event(FileDropEvent::Pending { position: at });
    b.board.simulate_event(FileDropEvent::Submit { position: at });
    b.settle();
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    let kept = b.items()[0].source.clone().unwrap().path;
    assert!(kept.starts_with(b.h.read(|r| r.boards.folder().unwrap())), "{kept:?}");
    b.keys("ctrl-z");
    // The same from a pane that only looks at it.
    b.h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[outside.join("a.png")],
            None,
            cx,
        );
    });
    assert!(b.h.wait_frame(0));
    b.h.keys("shift-g");
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    assert_eq!(b.items()[0].source.as_ref().unwrap().path, kept);
    b.h.update(|r, cx| r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().empty(), cx));
    // Its folder is in the library now.
    b.h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&outside),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.base.lib.sources().len() == 2 && !r.base.ingest.is_reading()).then_some(())).is_some());
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: outside.join("a.png"), page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    let was = b.items();
    let gone = b.h.update(|r, cx| {
        let at = r.base.lib.sources().iter().position(|s| s.path == outside).unwrap();
        let gone = r.base.lib.sources_mut().remove(at);
        cx.notify();
        gone
    });
    b.settle();
    let off = |r: &Rosier| {
        r.boards.kept_off_board(&r.base.lib, &r.base.ingest, &Source { path: outside.join("a.png"), page: None })
    };
    assert_eq!(b.h.read(off), Some("board.outside"));
    assert!(b.h.read(|r| r.boards.pictures().is_empty()));
    b.h.update(|r, cx| {
        r.base.lib.sources_mut().push(gone);
        cx.notify();
    });
    b.settle();
    assert_eq!((b.h.read(off), b.items()), (None, was));
}

/// Three picked pictures open in the panes. Back brings the panes back as they were,
/// and the board stays as it was all along.
#[gpui::test]
fn picked_pictures_open_in_the_panes_and_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let names = ["trip/img_0.jpg", "trip/img_1.jpg", "trip/img_2.jpg"];
    let last = b.h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_4.jpg")).unwrap());
    b.h.update(|r, cx| r.play_in_pane(0, last, cx));
    assert!(b.h.wait_frame(0));
    b.put(&names);
    b.keys("ctrl-a");
    let (items, view) = (b.items(), b.h.read(|r| r.boards.board().view));
    b.click("board-panes");
    let shown = |r: &Rosier| {
        let name =
            |p: &crate::pane::Pane| Some(r.base.lib.path(p.current()?)?.file_name()?.to_string_lossy().into_owned());
        r.viewer.panes.iter().map(name).collect::<Vec<_>>()
    };
    let want = [Some("img_0.jpg"), Some("img_1.jpg"), Some("img_2.jpg"), None].map(|n| n.map(str::to_string));
    assert!(b.h.wait_for(|r| (shown(r) == want).then_some(())).is_some(), "{:?}", b.h.read(shown));
    b.h.update(|r, cx| r.back_from_board(cx));
    b.settle();
    assert_eq!(b.h.read(shown), [Some("img_4.jpg".to_string())]);
    assert!(b.h.read(|r| r.base.nav.in_player() && r.boards.lent_panes().is_none()));
    assert_eq!((b.items(), b.h.read(|r| (r.boards.board().view, r.boards.picked().len()))), (items, (view, 3)));
}

/// Pages of one book are pictures of their own, also after a restart, and open in the
/// panes at those pages.
#[gpui::test]
fn pages_of_a_book_lie_side_by_side(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let book = b.h.read(|r| r.base.lib.sources()[0].path.join("pages.cbz"));
    let names: Vec<String> = (0..30).map(|k| format!("{k:02}.pgm")).collect();
    rosier_media::book::tests::zip_of(&book, &names.iter().map(|n| (n.as_str(), PAGE)).collect::<Vec<_>>());
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    let page = |page| Source { path: book.clone(), page: Some(page) };
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            [12, 13, 27].map(page).to_vec(),
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 3).then_some(())).is_some());
    let mut b = b.restart(cx);
    let pages: Vec<_> = b.items().iter().map(|i| i.source.clone().unwrap().page).collect();
    assert_eq!(pages, [Some(12), Some(13), Some(27)]);
    b.h.update(|r, _| r.boards.pick(HashSet::from([3])));
    b.keys("p");
    let shown = |b: &mut Open| {
        b.h.read(|r| r.viewer.sources_of_pane(&r.base.lib, 0)).iter().filter_map(|s| s.page).collect::<Vec<_>>()
    };
    for _ in 0..200 {
        b.h.update(|r, cx| r.tick(cx));
        if shown(&mut b).contains(&27) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(shown(&mut b).contains(&27), "{:?}", shown(&mut b));
}

/// Q takes the board away at once, and it comes back with the unlocking.
#[gpui::test]
fn the_lock_hides_the_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("q");
    assert!(b.h.read(|r| r.shell.lock.covers() && r.boards.window().is_none()));
    b.h.keys("g");
    assert!(b.h.read(|r| r.boards.window().is_none()), "G opened it over the lock");
    b.h.keys("q");
    let mut b = of(b.h, cx);
    assert_eq!(b.items().len(), 1);
}

/// Private mode has an empty board, and nothing on it is kept. The usual one comes
/// back with the end of the mode.
#[gpui::test]
fn private_mode_has_a_board_of_its_own(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let usual = b.items();
    b.h.keys("ctrl-shift-n");
    b.settle();
    assert!(b.items().is_empty());
    b.put(&["trip/img_1.jpg", "trip/img_2.jpg"]);
    b.h.settle();
    let conn = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let kept = || conn.query_row("SELECT COUNT(*) FROM board_item", [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(kept(), 1);
    b.h.keys("ctrl-shift-n");
    b.settle();
    assert_eq!(b.items(), usual);
    // A file only private mode knows does not go on the board that is kept.
    let secret = b.h._dir.0.join("secret");
    picture(&secret.join("s.png"), 20, 20, 1);
    let secret = secret.canonicalize().unwrap();
    b.h.keys("ctrl-shift-n");
    b.h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&secret),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.base.lib.find(&secret.join("s.png")).filter(|_| !r.base.ingest.is_reading())).is_some());
    b.h.keys("ctrl-shift-n");
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: secret.join("s.png"), page: None }],
            cx,
        );
    });
    b.settle();
    assert_eq!(b.items(), usual);
}

/// Each board has its own pictures. A deleted one can be brought back.
#[gpui::test]
fn boards_are_switched_deleted_and_brought_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let first = b.h.read(|r| r.boards.desk.id().unwrap());
    b.click("board-name");
    b.click("board-new");
    assert!(b.items().is_empty());
    b.put(&["trip/img_1.jpg", "trip/img_2.jpg"]);
    b.h.update(|r, cx| r.boards.rename_board(&r.base.record, "  Owls ", cx));
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, first, cx));
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 1).then_some(())).is_some());
    let names = |r: &Rosier| r.boards.list().iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    assert_eq!(b.h.read(names), ["Board 1", "Owls"]);
    let owls = b.h.read(|r| r.boards.list()[1].id);
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, owls, cx));
    assert!(b.h.wait_for(|r| (r.boards.name() == "Owls").then_some(())).is_some());
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    assert!(b.h.wait_for(|r| (r.boards.name() == "Board 1").then_some(())).is_some());
    b.click("board-undelete");
    assert_eq!(b.h.read(|r| (r.boards.name().to_owned(), r.boards.board().items().len())), ("Owls".to_string(), 2));
}

/// A file that is gone leaves its place, and shows again once it is back. Another
/// file of its name is not shown unasked.
#[gpui::test]
fn a_missing_file_leaves_its_place(cx: &mut TestAppContext) {
    use crate::boards::Shows;
    let mut b = open(cx);
    let (file, away) = (b.root().join("Pictures/Out/a.png"), b.root().join("Pictures/away.png"));
    picture(&file, 40, 30, 1);
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: file.clone(), page: None }],
            cx,
        );
    });
    let shows = |r: &Rosier| r.boards.pictures().get(&1).map(|p| p.shows);
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
    let items = b.items();
    std::fs::rename(&file, &away).unwrap();
    let mut b = b.restart(cx);
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Missing)).then_some(())).is_some());
    assert_eq!(b.items(), items);
    picture(&file, 41, 30, 9);
    b.h.update(|r, cx| r.boards.look_after_board(&r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Another)).then_some(())).is_some());
    std::fs::remove_file(&file).unwrap();
    b.h.update(|r, cx| {
        let turn = r.boards.turn();
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &away, cx);
    });
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
    let now = b.items()[0].clone();
    assert_eq!((now.x, now.y, now.w), (items[0].x, items[0].y, items[0].w));
}

/// The file chosen for a missing one takes its place, though the board went back beside the
/// library while the chooser was open.
#[gpui::test]
fn a_file_is_chosen_while_the_board_moves(cx: &mut TestAppContext) {
    use crate::boards::Shows;
    let mut b = open(cx);
    let (file, away) = (b.root().join("Pictures/Out/a.png"), b.root().join("Pictures/away.png"));
    picture(&file, 400, 300, 1);
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: file.clone(), page: None }],
            cx,
        );
    });
    let shows = |r: &Rosier| r.boards.pictures().get(&1).map(|p| p.shows);
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
    std::fs::rename(&file, &away).unwrap();
    b.h.update(|r, cx| r.boards.look_after_board(&r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Missing)).then_some(())).is_some());
    b.click("board-find-1");
    let Open { mut h, view, board } = b;
    let was = view.downgrade();
    drop((view, board));
    h.update(|r, cx| r.set_board_apart(false, cx));
    h.settle();
    was.assert_released();
    cx.simulate_path_prompt_response(|_| Some(vec![away.clone()]));
    assert!(h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
}

/// A file chosen for a picture of the library stays after a restart, and the picture does not go
/// back to the file of the library.
#[gpui::test]
fn a_file_chosen_for_a_picture_of_the_library_stays(cx: &mut TestAppContext) {
    for same_stamp in [false, true] {
        chosen_for_a_picture_of_the_library(cx, same_stamp);
    }
}

/// The file chosen is another picture, or a copy of the same size and time as the one in the
/// library (`same_stamp`).
fn chosen_for_a_picture_of_the_library(cx: &mut TestAppContext, same_stamp: bool) {
    let mut b = open(cx);
    let file = b.h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let other = b.root().canonicalize().unwrap().join("Outside/other.jpg");
    if same_stamp {
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::copy(&file, &other).unwrap();
        let at = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(&other).unwrap().set_modified(at).unwrap();
    } else {
        picture(&other, 40, 30, 7);
    }
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: file.clone(), page: None }],
            cx,
        );
    });
    let of = |r: &Rosier| r.boards.board().item(1).and_then(|i| i.source.as_ref()).map(|s| s.path.clone());
    assert_eq!(b.h.wait_for(of), Some(file.clone()));
    b.h.update(|r, cx| {
        let turn = r.boards.turn();
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &other, cx);
    });
    let chosen = b.h.wait_for(|r| of(r).filter(|p| *p != file)).unwrap();
    assert!(b.h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
    let mut b = b.restart(cx);
    assert_eq!(b.h.wait_for(of), Some(chosen));
}

/// Of two files chosen one after the other in place of a missing one the last shows, though the
/// first is read later.
#[gpui::test]
fn the_file_chosen_last_takes_the_place(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let dir = rosier_media::media::canonical_or_original(&b.root().join("Pictures"));
    let [file, first, last] = ["gone.png", "first.png", "last.png"].map(|name| dir.join(name));
    for (k, f) in [&file, &first, &last].into_iter().enumerate() {
        picture(f, 40, 30, k as u8);
    }
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: file.clone(), page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.boards.board().item(1).map(|_| ())).is_some());
    let (open, gate) = async_channel::bounded::<()>(1);
    b.h.update(|r, cx| {
        let turn = r.boards.turn();
        probe::close_gate("board file", gate);
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &first, cx);
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &last, cx);
    });
    let of = |r: &Rosier| r.boards.board().item(1).and_then(|i| i.source.as_ref()).map(|s| s.path.clone());
    assert!(b.h.wait_for(|r| (of(r).as_ref() == Some(&last)).then_some(())).is_some());
    // The other way round, the first read comes while the last is still read.
    let (late, gate) = async_channel::bounded::<()>(1);
    b.h.update(|r, cx| {
        let turn = r.boards.turn();
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &first, cx);
        probe::close_gate("board file", gate);
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), &file, cx);
    });
    drop(open);
    b.h.settle();
    std::thread::sleep(Duration::from_millis(100));
    b.h.settle();
    drop(late);
    assert!(b.h.wait_for(|r| (of(r).as_ref() == Some(&file)).then_some(())).is_some());
}

/// A picture on a board of the library that is renamed while its folder is only seen in private
/// mode keeps the name the board knows. The new one was given in that mode.
#[gpui::test]
fn a_name_given_in_private_mode_is_on_no_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let out = b.root().canonicalize().unwrap().join("Elsewhere");
    let (old, new) = (out.join("a.png"), out.join("secret.png"));
    picture(&old, 40, 30, 1);
    b.h.update(|r, cx| r.folders_picked(vec![out.clone()], r.base.record.private().origin(), cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).is_some());
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: old.clone(), page: None }],
            cx,
        );
    });
    let of = |r: &Rosier| r.boards.board().item(1).and_then(|i| i.source.as_ref()).map(|s| s.path.clone());
    assert_eq!(b.h.wait_for(of), Some(old.clone()));
    b.h.update(|r, cx| {
        let id = r.base.lib.sources().iter().find(|s| s.path == out).unwrap().id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(b.h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.find(&old).is_none()).then_some(())).is_some());
    b.h.update(|r, cx| {
        r.toggle_private(cx);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&out),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).is_some());
    std::fs::rename(&old, &new).unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading())).is_some());
    b.h.update(|r, cx| r.toggle_private(cx));
    assert_eq!(b.h.wait_for(of), Some(old));
}

/// A picture still read for a board of the library when private mode begins does not come
/// there by a name given in that mode.
#[gpui::test]
fn what_comes_to_a_kept_board_takes_no_private_name(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let out = b.root().canonicalize().unwrap().join("Elsewhere");
    let (old, new) = (out.join("a.png"), out.join("secret.png"));
    picture(&old, 40, 30, 1);
    b.h.update(|r, cx| r.folders_picked(vec![out.clone()], r.base.record.private().origin(), cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).is_some());
    let (shut, gate) = async_channel::bounded::<()>(1);
    b.h.update(|r, cx| {
        probe::close_gate("board", gate);
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: old.clone(), page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.work.came_so_far() == 1).then_some(())).is_some());
    b.h.update(|r, cx| {
        let id = r.base.lib.sources().iter().find(|s| s.path == out).unwrap().id;
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
    });
    assert!(b.h.wait_for(|r| (!r.base.ingest.is_reading() && r.base.lib.find(&old).is_none()).then_some(())).is_some());
    b.h.update(|r, cx| {
        r.toggle_private(cx);
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            std::slice::from_ref(&out),
            None,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.base.lib.find(&old).filter(|_| !r.base.ingest.is_reading())).is_some());
    std::fs::rename(&old, &new).unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.base.ingest.is_reading())).is_some());
    drop(shut);
    assert!(b.h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
    b.h.update(|r, cx| r.toggle_private(cx));
    let of = |r: &Rosier| r.boards.board().item(1).and_then(|i| i.source.as_ref()).map(|s| s.path.clone());
    assert_eq!(b.h.wait_for(of), Some(old));
}

/// Whatever is pressed, dragged and typed, the board stays sound. Its database says
/// what is on it, all of it undoes to what was there first, and nothing is lost by a
/// restart.
#[gpui::test]
fn any_run_of_presses_leaves_the_board_sound(cx: &mut TestAppContext) {
    const KEYS: [&str; 22] = [
        "ctrl-z",
        "ctrl-z",
        "ctrl-shift-z",
        "delete",
        "ctrl-a",
        "escape",
        "escape",
        "z",
        "n",
        "shift-n",
        "0",
        "enter",
        "left",
        "right",
        "t",
        "?",
        "+",
        "-",
        "backspace",
        "a",
        "g",
        "tab",
    ];
    let seeds = std::env::var("ROSIER_BOARD_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(2u64);
    for seed in 0..seeds {
        let mut n = seed * 7919 + 17;
        let mut next = |m: u64| {
            n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (n >> 33) % m
        };
        let mut b = open(cx);
        b.put(&["trip/img_0.jpg", "trip/img_1.jpg", "trip/img_2.jpg"]);
        let mut done = Vec::new();
        for _ in 0..60 {
            let at = point(px(20.0 + next(860) as f32), px(50.0 + next(610) as f32));
            match next(9) {
                0 | 1 => {
                    let by = (next(400) as f32 - 200.0, next(300) as f32 - 150.0);
                    done.push(format!("drag {at:?} {by:?}"));
                    b.drag(at, by);
                }
                2 => {
                    let shift = Modifiers { shift: next(2) == 0, ..Modifiers::none() };
                    done.push(format!("click {at:?} {shift:?}"));
                    b.board.simulate_click(at, shift);
                }
                3 => {
                    b.draw();
                    let names: Vec<String> = crate::ui::drawn().into_iter().map(|(n, _)| n).collect();
                    let buttons: Vec<&String> = names
                        .iter()
                        .filter(|n| {
                            n.starts_with("board-")
                                && !["board-close", "board-find", "board-apart"].iter().any(|k| n.starts_with(k))
                        })
                        .collect();
                    let name = buttons[next(buttons.len() as u64) as usize].clone();
                    done.push(name.clone());
                    let to = crate::ui::drawn_bounds(&name).unwrap().center();
                    b.board.simulate_mouse_move(to, None, Modifiers::none());
                    b.board.simulate_click(to, Modifiers::none());
                }
                4 => {
                    done.push("wheel".into());
                    b.board.simulate_event(gpui::ScrollEvent {
                        position: at,
                        delta: gpui::ScrollDelta::Lines(point(0.0, next(7) as f32 - 3.0)),
                        ..Default::default()
                    });
                }
                5 => {
                    let k = next(8);
                    done.push(format!("put {k}"));
                    let path = b.h.read(|r| r.base.lib.sources()[0].path.join(format!("trip/img_{k}.jpg")));
                    b.h.update(|r, cx| {
                        r.boards.put(
                            On::test(),
                            &r.base.lib,
                            &r.base.nav,
                            &mut r.base.ingest,
                            &r.base.record,
                            &r.base.home,
                            vec![Source { path, page: None }],
                            cx,
                        );
                    });
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    let key = KEYS[next(KEYS.len() as u64) as usize];
                    done.push(key.into());
                    b.keys(key);
                }
            }
            b.settle();
            let all = b.items();
            let ids: HashSet<u64> = all.iter().map(|i| i.id).collect();
            assert_eq!(ids.len(), all.len(), "{done:?}");
            assert!(
                all.iter().all(|i| i.w.is_finite() && i.x.is_finite() && i.w > 1.0 && i.h > 1.0),
                "{all:?} {done:?}"
            );
            assert!(b.h.read(|r| r.boards.picked().iter().all(|id| ids.contains(id))), "{done:?}");
        }
        b.keys("escape");
        b.keys("escape");
        // As the file says it now.
        let saved = b.h.read(|r| r.base.record.saver().saved());
        let deadline = Instant::now() + Duration::from_secs(20);
        while saved.try_recv().is_err() {
            assert!(Instant::now() < deadline, "it is never saved");
            b.settle();
        }
        let conn = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
        let id = b.h.read(|r| r.boards.desk.id().unwrap());
        let kept = crate::db::boards::load(&conn, id).unwrap().unwrap();
        assert_eq!(kept.items(), b.items(), "{done:?}");
        let (end, view) = (b.items(), b.h.read(|r| r.boards.board().view));
        let mut b = b.restart(cx);
        assert_eq!((b.items(), b.h.read(|r| r.boards.board().view)), (end, view), "{done:?}");
    }
}

/// Puts more pictures in the library, `trip/img_6.jpg` to `img_9.jpg` and `other.png`.
pub(super) fn more(b: &mut Open) {
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.clone());
    for k in 6..10u8 {
        picture(&dir.join(format!("trip/img_{k}.jpg")), 60, 48, k * 20);
    }
    picture(&dir.join("other.png"), 50, 40, 7);
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        b.h.wait_for(|r| r.base.lib.find(&dir.join("other.png")).filter(|_| !r.base.ingest.is_reading())).is_some()
    );
}

pub(super) fn put_pages(b: &mut Open, name: &str, pages: &[usize]) -> std::path::PathBuf {
    let book = b.h.read(|r| r.base.lib.sources()[0].path.join(name));
    let names: Vec<String> = (0..30).map(|k| format!("{k:02}.pgm")).collect();
    rosier_media::book::tests::zip_of(&book, &names.iter().map(|n| (n.as_str(), PAGE)).collect::<Vec<_>>());
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&book).filter(|_| !r.base.ingest.is_reading())).is_some());
    let sources: Vec<Source> = pages.iter().map(|&p| Source { path: book.clone(), page: Some(p) }).collect();
    let n = b.items().len() + pages.len();
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            sources,
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == n).then_some(())).is_some());
    b.settle();
    book
}

/// The names of what the panes show, with the pages of books.
fn in_panes(r: &Rosier) -> Vec<Vec<String>> {
    let name = |s: &Source| {
        let name = s.path.file_name().unwrap().to_string_lossy();
        s.page.map_or(name.to_string(), |p| format!("{name}#{p}"))
    };
    (0..r.viewer.panes.len()).map(|ix| r.viewer.sources_of_pane(&r.base.lib, ix).iter().map(name).collect()).collect()
}

fn wait_panes(b: &mut Open, want: &[&[&str]]) {
    let want: Vec<Vec<String>> = want.iter().map(|p| p.iter().map(|s| s.to_string()).collect()).collect();
    for _ in 0..300 {
        b.h.update(|r, cx| r.tick(cx));
        if b.h.read(in_panes) == want {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(b.h.read(in_panes), want);
}

fn play(b: &mut Open, ix: usize, name: &str) {
    let i = b.h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join(name)).unwrap());
    b.h.update(|r, cx| r.play_in_pane(ix, i, cx));
    b.settle();
}

/// A comic is read at page 12. Two pages of one spread and one that is skipped are
/// compared, each in a pane of its own. Then the comic is where it was, and so is what
/// is remembered of it.
#[gpui::test]
fn comparing_pages_leaves_the_reading_alone(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let book = put_pages(&mut b, "long.cbz", &[7, 8, 20]);
    play(&mut b, 0, "long.cbz");
    assert!(b.h.wait_for(|r| r.viewer.panes[0].reading.book.as_ref().map(|_| ())).is_some());
    b.h.update(|r, cx| {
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
            .go_to_page(11, cx);
    });
    wait_panes(&mut b, &[&["long.cbz#11", "long.cbz#12"]]);
    b.h.update(|r, cx| {
        r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, super::super::app::now_secs());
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
            .toggle_skip(20, cx);
    });
    let place = |r: &Rosier| r.base.lib.resume_page(r.base.lib.find(&book).unwrap());
    let was = b.h.read(place);
    assert!(was.is_some());
    for picks in [[1, 2, 3], [3, 1, 2]] {
        b.h.update(|r, _| r.boards.pick(HashSet::from(picks)));
        b.click("board-panes");
        wait_panes(&mut b, &[&["long.cbz#7"], &["long.cbz#8"], &["long.cbz#20"], &[]]);
        b.h.update(|r, cx| {
            r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, super::super::app::now_secs());
            r.tick(cx);
        });
        assert_eq!(b.h.read(place), was, "comparing is not reading");
    }
    b.h.update(|r, cx| r.back_from_board(cx));
    wait_panes(&mut b, &[&["long.cbz#11", "long.cbz#12"]]);
    assert_eq!(b.h.read(place), was);
}

/// Four panes, looked at alone in one, then three pictures compared. All four come
/// back as they were, and the empty pane beside the three holds nothing old.
#[gpui::test]
fn the_panes_come_back_whole(cx: &mut TestAppContext) {
    let mut b = open(cx);
    more(&mut b);
    b.h.update(|r, cx| r.set_split(4, cx));
    for (ix, n) in ["img_0", "img_1", "img_2", "img_3"].iter().enumerate() {
        play(&mut b, ix, &format!("trip/{n}.jpg"));
    }
    let four: &[&[&str]] = &[&["img_0.jpg"], &["img_1.jpg"], &["img_2.jpg"], &["img_3.jpg"]];
    wait_panes(&mut b, four);
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 2);
        r.set_split(1, cx);
    });
    wait_panes(&mut b, &[&["img_2.jpg"]]);
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg", "trip/img_6.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"], &["img_6.jpg"], &[]]);
    // Adding all panes adds nothing that is not seen, and other numbers of panes
    // bring nothing old.
    let before = b.items().len();
    b.h.update(|r, cx| {
        r.panes_to_board(On::test(), cx);
        r.set_split(1, cx);
        r.set_split(4, cx);
    });
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"], &["img_6.jpg"], &[]]);
    assert_eq!(b.items().len(), before);
    // Closed now, rosier starts with what was there before.
    b.h.update(|r, _| r.save_session());
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.back_from_board(cx);
    });
    wait_panes(&mut b, &[&["img_2.jpg"]]);
    b.h.update(|r, cx| r.set_split(4, cx));
    wait_panes(&mut b, four);
}

/// Closed while pictures of the board have the panes, rosier starts with what was
/// there before.
#[gpui::test]
fn a_restart_while_comparing_brings_back_the_panes(cx: &mut TestAppContext) {
    let mut b = open(cx);
    play(&mut b, 0, "trip/img_3.jpg");
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"]]);
    b.h.update(|r, _| r.save_session());
    let mut b = b.restart(cx);
    wait_panes(&mut b, &[&["img_3.jpg"]]);
}

/// Something opened from the library while comparing stays, as Back would take it away.
#[gpui::test]
fn opening_another_file_ends_the_comparison(cx: &mut TestAppContext) {
    let mut b = open(cx);
    more(&mut b);
    play(&mut b, 0, "trip/img_3.jpg");
    b.put(&["trip/img_4.jpg"]);
    b.keys("p");
    wait_panes(&mut b, &[&["img_4.jpg"]]);
    play(&mut b, 0, "trip/img_7.jpg");
    assert!(b.h.read(|r| r.boards.lent_panes().is_none()));
    b.h.update(|r, _| r.save_session());
    let mut b = b.restart(cx);
    wait_panes(&mut b, &[&["img_7.jpg"]]);
}

/// What private mode's board put in the panes goes with the mode, and is in no file.
#[gpui::test]
fn a_private_comparison_leaves_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx);
    play(&mut b, 0, "trip/img_3.jpg");
    b.h.keys("ctrl-shift-n");
    b.settle();
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"]]);
    b.h.keys("ctrl-shift-n");
    b.settle();
    wait_panes(&mut b, &[&["img_3.jpg"]]);
    b.h.update(|r, _| r.save_session());
    let file = b.h.read(|r| std::fs::read_to_string(r.base.home.session()).unwrap());
    assert!(!file.contains("img_4") && !file.contains("img_5"), "{file}");
}

/// A note begun on private mode's board is not written on the usual one, and a
/// board deleted as the mode begins does not bring the usual one in.
#[gpui::test]
fn what_private_mode_began_stays_there(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let usual = b.items();
    b.h.keys("ctrl-shift-n");
    b.settle();
    b.put(&["trip/img_1.jpg"]);
    b.keys("n");
    b.board.simulate_input("nobody is to read this");
    b.h.keys("ctrl-shift-n");
    b.settle();
    b.draw();
    b.keys("enter");
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.settle();
    assert_eq!(b.items(), usual);
    b.h.update(|r, cx| {
        r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx);
        r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx);
        r.toggle_private(cx);
    });
    b.settle();
    assert!(b.h.read(|r| r.boards.private() && r.boards.board().items().is_empty()));
    b.put(&["trip/img_2.jpg"]);
    b.h.keys("ctrl-shift-n");
    b.settle();
    assert_eq!(b.items(), usual);
}

/// Each board keeps what can be undone on it while another shows, and the padlock
/// keeps the board from being deleted.
#[gpui::test]
fn each_board_has_its_own_undo(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    let (first, was) = (b.h.read(|r| r.boards.desk.id().unwrap()), b.items());
    b.h.update(|r, cx| r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().empty(), cx));
    b.h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    b.put(&["trip/img_2.jpg"]);
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, first, cx));
    b.settle();
    assert!(b.items().is_empty());
    b.keys("ctrl-z");
    assert_eq!(b.items(), was);
    b.keys("z");
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    assert_eq!(b.h.read(|r| r.boards.list().len()), 2);
}

/// A drop goes to the board it was dropped on, also when another shows before its
/// files are read.
#[gpui::test]
fn a_drop_stays_with_its_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let first = b.h.read(|r| r.boards.desk.id().unwrap());
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.clone());
    let new = (1..6).map(|k| Source { path: dir.join(format!("trip/img_{k}.jpg")), page: None }).collect();
    b.h.update(|r, cx| {
        r.boards.put(On::test(), &r.base.lib, &r.base.nav, &mut r.base.ingest, &r.base.record, &r.base.home, new, cx);
        r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx);
    });
    b.settle();
    assert!(b.items().is_empty());
    b.h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, first, cx));
    b.settle();
    assert_eq!(b.items().len(), 6);
    let order: Vec<_> = b.items().iter().map(|i| i.source.clone().unwrap().path).collect();
    assert!(order.is_sorted(), "{order:?}");
    let mut b = b.restart(cx);
    assert_eq!(b.items().len(), 6);
}

/// With the database out of reach nothing can be put on a board that would be lost.
/// Once it is back, so is the board. One deleted while it was away can still be
/// brought back after.
#[gpui::test]
fn a_database_out_of_reach_loses_no_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let was = b.items();
    let (db, away) = b.h.read(|r| (r.base.home.db().to_path_buf(), r.base.home.db().with_extension("away")));
    b.h.update(|r, cx| r.boards.delete_board(&mut r.base.ingest, &r.base.record, &r.base.home, &mut r.base.undo, cx));
    b.h.settle();
    b.h.update(|r, cx| {
        r.base.home = crate::home::Home::at(away.join("no").join("r.db"));
        std::fs::write(&away, "").unwrap();
        r.boards.bring_board_back(&mut r.base.ingest, &r.base.record, &mut r.base.undo, cx);
        r.base.home = crate::home::Home::at(db.clone());
    });
    b.settle();
    assert_eq!(b.items(), was);
    b.h.update(|r, cx| {
        r.board_goes_private(cx);
        r.boards = Default::default();
        r.base.home = crate::home::Home::at(away.join("no").join("r.db"));
        r.boards.have_board(&r.base.record, &r.base.home);
        assert!(r.boards.unread().is_some());
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: "/x.png".into(), page: None }],
            cx,
        );
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| b.board_mut().add_note("lost", (0.0, 0.0, 9.0, 9.0), 0).is_some(),
            cx,
        );
        assert!(r.boards.board().items().is_empty());
        r.base.home = crate::home::Home::at(db);
        r.boards.look_after_board(&r.base.record, &r.base.home, cx);
        assert!(r.boards.unread().is_none());
    });
    assert_eq!(b.items(), was);
}

/// A picture hidden in the library shows nowhere on the board, and does
/// not open from there.
#[gpui::test]
fn a_hidden_picture_shows_nowhere(cx: &mut TestAppContext) {
    let mut b = open(cx);
    more(&mut b);
    b.put(&["trip/img_0.jpg", "other.png"]);
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    b.hide_folder(dir);
    b.draw();
    assert!(b.h.read(|r| !r.boards.pictures().contains_key(&1)));
    b.h.update(|r, _| r.boards.pick(HashSet::from([1])));
    b.keys("enter p");
    assert!(b.h.read(|r| r.boards.looking().is_none() && r.boards.lent_panes().is_none()));
    // Going through the others leaves it out.
    b.h.update(|r, _| r.boards.pick(HashSet::from([2])));
    b.keys("enter right right");
    assert_eq!(b.h.read(|r| r.boards.looking()), Some(2));
}

/// Looking closer, the keys do nothing to what is not on screen.
#[gpui::test]
fn looking_closer_changes_nothing_unseen(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    let was = b.items();
    b.keys("tab enter");
    assert_eq!(b.h.read(|r| r.boards.looking()), Some(1));
    b.keys("ctrl-a delete ctrl-z backspace");
    b.put(&["trip/img_2.jpg"]);
    b.keys("delete escape");
    assert_eq!(b.items()[..2], was[..]);
    assert_eq!(b.items().len(), 3);
}

/// Files that go, come back or are written over while the board shows are seen.
/// Undoing a found file shows the old one.
#[gpui::test]
fn the_board_follows_its_files(cx: &mut TestAppContext) {
    use crate::boards::Shows;
    let mut b = open(cx);
    let (file, away) = (b.root().join("Pictures/Out/a.png"), b.root().join("Pictures/away.png"));
    picture(&file, 40, 30, 1);
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: file.clone(), page: None }],
            cx,
        );
    });
    let wait = |b: &mut Open, want: Shows| {
        b.h.update(|r, cx| r.boards.look_after_board(&r.base.record, &r.base.home, cx));
        let shows = |r: &Rosier| r.boards.pictures().get(&1).filter(|p| p.shows == want).map(|_| ());
        for _ in 0..100 {
            b.settle();
            if b.h.read(shows).is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{want:?}: {:?}", b.h.read(|r| r.boards.pictures().get(&1).map(|p| p.shows)));
    };
    wait(&mut b, Shows::Picture);
    std::fs::rename(&file, &away).unwrap();
    wait(&mut b, Shows::Missing);
    b.keys("p");
    assert!(b.h.read(|r| r.boards.lent_panes().is_none()));
    std::fs::rename(&away, &file).unwrap();
    wait(&mut b, Shows::Picture);
    std::fs::rename(&file, &away).unwrap();
    picture(&file, 44, 30, 9);
    wait(&mut b, Shows::Another);
    b.keys("p");
    assert!(b.h.read(|r| r.boards.lent_panes().is_none()), "it was not asked for");
    let found = |b: &mut Open, path: &std::path::Path| {
        b.h.update(|r, cx| {
            let turn = r.boards.turn();
            r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (1, turn), path, cx);
        });
        b.settle();
    };
    found(&mut b, &away);
    wait(&mut b, Shows::Picture);
    b.keys("ctrl-z");
    wait(&mut b, Shows::Another);
    // One that is on the board already is not there twice.
    b.put(&["trip/img_0.jpg"]);
    let there = b.items()[1].source.clone().unwrap().path;
    found(&mut b, &there);
    assert_eq!(b.items()[0].source.as_ref().unwrap().path, file.canonicalize().unwrap());
}

/// One rosier at a time has the boards. The other says so, puts nothing on one, and
/// has them once the first lets go, with all that was done there.
#[gpui::test]
fn one_rosier_at_a_time_has_the_boards(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let other = crate::db::boards::hold(&db).unwrap();
    h.update(|r, cx| r.set_board_apart(true, cx));
    let picture = h.read(|r| Source { path: r.base.lib.sources()[0].path.join("trip/img_0.jpg"), page: None });
    h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![picture],
            cx,
        );
    });
    h.settle();
    assert!(h.read(|r| r.boards.window().is_none() && r.boards.board().items().is_empty() && !r.boards.private()));
    let conn = crate::db::open(&db).unwrap();
    let mut board = crate::board::Board::default();
    board.add_note("from the other", (0.0, 0.0, 90.0, 30.0), 0);
    crate::db::boards::create(&conn, "Theirs", 1, &board).unwrap();
    drop(other);
    h.update(|r, cx| r.set_board_apart(true, cx));
    let mut b = of(h, cx);
    assert_eq!(b.items()[0].note, "from the other");
    // Closed, it leaves them to the other, and has its own undo when it is back.
    assert!(crate::db::boards::hold(&db).is_none());
    b.put(&["trip/img_1.jpg"]);
    b.board.update(|window, _| window.remove_window());
    let Open { mut h, view, board } = b;
    drop((view, board));
    for _ in 0..200 {
        h.update(|r, cx| r.tick(cx));
        h.settle();
        if h.read(|r| r.boards.desk.id().is_none()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(crate::db::boards::hold(&db).expect("the boards are free"));
    h.update(|r, cx| r.set_board_apart(true, cx));
    let mut b = of(h, cx);
    assert_eq!(b.items().len(), 2);
    b.keys("ctrl-z");
    assert_eq!(b.items().len(), 1);
}

/// The picture taken hold of stays under the pointer while the wheel zooms.
#[gpui::test]
fn a_dragged_picture_stays_under_the_pointer(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let from = b.at(1);
    let to = from + point(px(100.0), px(40.0));
    b.board.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
    b.board.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
    b.board.simulate_event(gpui::ScrollEvent {
        position: to,
        delta: gpui::ScrollDelta::Lines(point(0.0, 4.0)),
        ..Default::default()
    });
    b.board.simulate_mouse_move(to + point(px(1.0), px(0.0)), gpui::MouseButton::Left, Modifiers::none());
    b.board.simulate_mouse_up(to + point(px(1.0), px(0.0)), gpui::MouseButton::Left, Modifiers::none());
    let now = b.at(1);
    assert!(close(f32::from(now.x), f32::from(to.x) + 1.0) && close(f32::from(now.y), f32::from(to.y)), "{now:?}");
}

/// Show in library selects the tile, also when a search hid it.
#[gpui::test]
fn show_in_library_clears_the_search(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let i = b.h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_0.jpg")).unwrap());
    let search = b.h.read(|r| r.browser.search.input().clone());
    b.h.cx.update(|_, cx| search.update(cx, |s, cx| s.set_text("shot", cx)));
    b.settle();
    assert!(b.h.read(|r| !r.browser.tiles.shown().contains(&i)));
    b.click("board-in-library");
    assert_eq!(b.h.read(|r| (r.browser.tiles.shown().contains(&i), r.browser.tiles.selected())), (true, Some(i)));
}

/// Of a burst the tile is selected that has the photo under it, also when a search hid it.
#[gpui::test]
fn show_in_library_finds_the_tile_of_a_burst(cx: &mut TestAppContext) {
    let at = "2025:03:02 10:00:00";
    let files = [("DSC_1.jpg", at), ("DSC_2.jpg", at), ("DSC_3.jpg", at), ("A_1.jpg", "2025:03:01 10:00:00")];
    let mut b = open_of(super::stacks::taken(cx, &files), cx);
    let tile =
        b.h.read(|r| r.browser.tiles.shown().to_vec())
            .into_iter()
            .find(|&i| b.h.name(Some(nr(i.row()))) != "A_1.jpg")
            .unwrap();
    let under = if b.h.name(Some(nr(tile.row()))) == "DSC_2.jpg" { "DSC_3.jpg" } else { "DSC_2.jpg" };
    assert_ne!(b.h.read(|r| r.browser.tiles.shown()[0]), tile, "the other is first");
    b.put(&[under]);
    let search = b.h.read(|r| r.browser.search.input().clone());
    b.h.cx.update(|_, cx| search.update(cx, |s, cx| s.set_text("A_1", cx)));
    b.settle();
    assert_eq!(b.h.read(|r| r.browser.tiles.shown().len()), 1);
    b.click("board-in-library");
    assert_eq!(b.h.read(|r| (r.browser.tiles.shown().len(), r.browser.tiles.selected())), (2, Some(tile)));
}

/// A video compared to its end is where it was left in the library, and not finished.
#[gpui::test]
fn comparing_a_video_to_its_end_leaves_its_place(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return;
    }
    let mut b = open(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv");
    let movie = b.h.read(|r| r.base.lib.sources()[0].path.join("movie.mkv"));
    std::fs::copy(fixture, &movie).unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i =
        b.h.wait_for(|r| {
            r.base.lib.find(&movie).filter(|&i| !r.base.ingest.is_reading() && r.base.lib.duration(i).is_some())
        })
        .unwrap();
    b.h.update(|r, _| r.base.lib.record(i, 12.0, 30.0, false, 1));
    b.put(&["movie.mkv", "trip/img_0.jpg"]);
    b.h.update(|r, _| r.boards.pick(HashSet::from([1, 2])));
    b.click("board-panes");
    wait_panes(&mut b, &[&["movie.mkv"], &["img_0.jpg"]]);
    assert!(b.h.wait_frame(0));
    let ended = (0..500).any(|_| {
        b.h.update(|r, cx| {
            let p = &mut r.viewer.panes[0];
            p.state_mut().list.order = PlayOrder::InOrder;
            if p.play.time.0 < 28.0 {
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
                        0,
                    )
                    .seek(0.95);
            }
            r.tick(cx);
        });
        std::thread::sleep(Duration::from_millis(20));
        b.h.settle();
        b.h.read(|r| r.viewer.panes[0].play.paused)
    });
    assert!(ended, "{:?}", b.h.read(|r| r.viewer.panes[0].play.time));
    assert_eq!(b.h.read(|r| (r.base.lib.resume_at(i), r.base.lib.is_finished(i))), (Some(12.0), false));
}

/// A video that plays on the board beside the library puts the lock off, and no longer once
/// it is paused.
#[gpui::test]
fn a_video_on_the_board_puts_the_lock_off(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return;
    }
    let mut b = open(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    let clip = b.h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(fixture, &clip).unwrap();
    b.put(&["clip.webm"]);
    assert!(b.h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_some());
    let four = Duration::from_secs(240);
    let left = |b: &mut Open| {
        b.h.update(|r, cx| {
            r.base.settings.lock_after = 5;
            r.base.input.used_last_at(std::time::SystemTime::now() - four);
            r.tick(cx);
            r.base.input.last_used().elapsed().unwrap()
        })
    };
    assert!(left(&mut b) >= four, "it does not play yet");
    b.click("board-play-1");
    assert!(b.h.wait_for(|r| r.boards.plays.of(1).filter(|p| p.frame.is_some()).map(|_| ())).is_some());
    assert!(left(&mut b) < four / 2);
    b.h.update(|r, cx| r.boards.play_on_board(&r.base.lib, &r.base.ingest, 1, cx));
    assert!(left(&mut b) >= four, "it is paused");
}

/// Ctrl+Z in a note takes back what was written there, and not what is on the board.
#[gpui::test]
fn a_note_has_its_own_undo(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    b.board.simulate_input("ab");
    b.keys("ctrl-z ctrl-z ctrl-z");
    assert_eq!(b.items().len(), 1, "the board was undone");
    b.board.simulate_input("hands");
    b.keys("escape");
    assert_eq!(b.items()[1].note, "hands");
}

/// A private comparison that was looked at alone, replaced or still opening goes with
/// the mode, whatever became of its panes.
#[gpui::test]
fn no_private_comparison_outlives_the_mode(cx: &mut TestAppContext) {
    let mut b = open(cx);
    more(&mut b);
    play(&mut b, 0, "trip/img_3.jpg");
    b.h.keys("ctrl-shift-n");
    b.settle();
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"]]);
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    play(&mut b, 0, "trip/img_7.jpg");
    // One the library has not heard of yet.
    let new = b.h.read(|r| r.base.lib.sources()[0].path.join("trip/unheard.jpg"));
    picture(&new, 50, 40, 3);
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: new, page: None }],
            cx,
        );
    });
    b.settle();
    b.h.update(|r, cx| {
        r.boards.pick(HashSet::from([3]));
        r.board_to_panes(cx);
        r.toggle_private(cx);
    });
    b.settle();
    assert!(b.h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    b.h.update(|r, cx| r.set_split(4, cx));
    wait_panes(&mut b, &[&["img_3.jpg"], &[], &[], &[]]);
    b.h.update(|r, _| r.save_session());
    let file = b.h.read(|r| std::fs::read_to_string(r.base.home.session()).unwrap());
    assert!(["img_4", "img_5", "img_7", "unheard"].iter().all(|n| !file.contains(n)), "{file}");
}

/// Replaced in one pane and then looked at alone, the file from the library is what
/// the next start has.
#[gpui::test]
fn a_smaller_split_ends_the_comparison_too(cx: &mut TestAppContext) {
    let mut b = open(cx);
    play(&mut b, 0, "trip/img_3.jpg");
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"]]);
    play(&mut b, 0, "trip/img_1.jpg");
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
    });
    assert!(b.h.read(|r| r.boards.lent_panes().is_none()));
    b.h.update(|r, cx| r.set_split(2, cx));
    wait_panes(&mut b, &[&["img_1.jpg"], &[]]);
}

/// A drop that comes in during a drag is saved without it. Esc, the lock or a closed
/// window ends the drag, and the board can be worked on after.
#[gpui::test]
fn a_drag_that_is_given_up_is_nowhere(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let was = b.items();
    let from = b.at(1);
    let hold = |b: &mut Open| {
        b.board.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
        b.board.simulate_mouse_move(from + point(px(90.0), px(30.0)), gpui::MouseButton::Left, Modifiers::none());
    };
    hold(&mut b);
    b.put(&["trip/img_1.jpg"]);
    b.keys("escape");
    b.h.settle();
    let conn = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let kept = || crate::db::boards::load(&conn, 1).unwrap().unwrap();
    assert_eq!((kept().item(1), kept().items().len()), (was.first().map(|i| &**i), 2));
    let from = b.at(1);
    b.board.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
    b.board.simulate_mouse_move(from + point(px(90.0), px(30.0)), gpui::MouseButton::Left, Modifiers::none());
    b.keys("q");
    b.h.keys("q");
    let mut b = of(b.h, cx);
    assert_eq!(b.items()[0], was[0]);
    b.keys("ctrl-z");
    assert_eq!(b.items(), was);
}

/// The page asked for is where a comic opens. After that it stays where the user goes.
#[gpui::test]
fn a_compared_comic_stays_where_it_is_turned_to(cx: &mut TestAppContext) {
    let mut b = open(cx);
    put_pages(&mut b, "long.cbz", &[7]);
    b.put(&["trip/img_0.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["long.cbz#7"], &["img_0.jpg"]]);
    b.h.update(|r, cx| {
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
            .go_to_page(15, cx);
    });
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.set_split(1, cx);
        r.set_split(2, cx);
    });
    wait_panes(&mut b, &[&["long.cbz#15"], &["img_0.jpg"]]);
    // So does one that is skipped when the book is read.
    b.h.update(|r, cx| {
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
            .toggle_skip(7, cx);
        r.back_from_board(cx);
        r.boards.pick(HashSet::from([1, 2]));
        r.board_to_panes(cx);
    });
    wait_panes(&mut b, &[&["long.cbz#7"], &["img_0.jpg"]]);
    b.h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.set_split(1, cx);
        r.set_split(2, cx);
    });
    wait_panes(&mut b, &[&["long.cbz#7"], &["img_0.jpg"]]);
}

/// Hidden while looked at closer, the picture is passed over to the next one.
#[gpui::test]
fn looking_goes_on_from_a_hidden_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "pngs/shot_0.png", "pngs/shot_1.png"]);
    b.keys("tab enter");
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    b.hide_folder(dir);
    b.keys("right");
    assert_eq!(b.h.read(|r| r.boards.looking()), Some(2));
    b.keys("right right");
    assert_eq!(b.h.read(|r| r.boards.looking()), Some(2));
}

/// What was typed in the search box in private mode cannot be taken back after it.
#[gpui::test]
fn a_private_search_is_forgotten(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-shift-n ctrl-f");
    h.cx.simulate_input("secret");
    h.keys("escape escape ctrl-shift-n ctrl-f ctrl-z ctrl-z");
    let text = |h: &mut Harness| h.read(|r| r.browser.search.input().clone()).read_with(&h.cx, |s, _| s.text());
    assert_eq!(text(&mut h), "");
    // Nor when it was left in the box.
    h.keys("escape escape ctrl-shift-n ctrl-f");
    h.cx.simulate_input("secret");
    h.keys("enter ctrl-shift-n ctrl-f");
    h.cx.simulate_input("trip");
    h.keys("ctrl-z ctrl-z");
    assert!(!text(&mut h).contains("secret"));
}

/// After private mode no board of before is worked on that another rosier has now, and
/// the note of its open window stays in the session.
#[gpui::test]
fn another_rosiers_boards_are_left_alone(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.h.update(|r, _| r.save_session());
    let (id, db) = b.h.read(|r| (r.boards.desk.id().unwrap(), r.base.home.db().to_path_buf()));
    let board_line = |db: &Path| {
        let session = std::fs::read_to_string(crate::home::Home::at(db).session()).unwrap();
        session.lines().find(|l| l.starts_with("board ")).map(str::to_string)
    };
    let noted = board_line(&db);
    assert!(noted.is_some());
    let Open { h, view, board } = b;
    drop((view, board));
    let dir = h.close();
    let other = crate::db::boards::hold(&db).unwrap();
    let mut h = Harness::open_in(cx, dir, Vec::new());
    assert!(h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading()).then_some(())).is_some());
    assert!(h.read(|r| r.boards.window().is_none()));
    h.update(|r, _| {
        r.browser.sidebar_mut().width += 5.0;
        r.save_session();
    });
    assert_eq!(board_line(&db), noted);
    // Not by its name either.
    h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, id, cx));
    assert!(h.read(|r| r.boards.desk.id().is_none()));
    drop(other);
}

/// Two pictures of a folder side by side both go on the board.
#[gpui::test]
fn a_spread_of_a_folder_goes_on_whole(cx: &mut TestAppContext) {
    let mut b = open(cx);
    play(&mut b, 0, "trip/img_0.jpg");
    b.h.keys("b");
    for _ in 0..200 {
        b.settle();
        if b.h
            .read(|r| r.viewer.panes[0].pages(&r.base.lib).view().is_some() && r.viewer.panes[0].screen.frame.is_some())
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let two = b.h.read(|r| r.viewer.panes[0].pages(&r.base.lib).view().map_or(0, |(two, _)| two.len()));
    b.h.keys("shift-g");
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == two).then_some(())).is_some());
    assert!(two > 0);
}

/// Three hundred pictures dropped at once all come, as one step, and moving one of
/// them after stays quick.
#[gpui::test]
fn three_hundred_pictures_are_one_drop(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let dir = b.root().join("Pictures/many");
    let files: Vec<_> = (0..300u32).map(|k| dir.join(format!("{k:03}.png"))).collect();
    for (k, f) in files.iter().enumerate() {
        picture(f, 30 + (k as u32 % 9) * 8, 40, k as u8);
    }
    let began = Instant::now();
    b.h.update(|r, cx| {
        let new = files.iter().map(|f| Source { path: f.clone(), page: None }).collect();
        r.boards.put(On::test(), &r.base.lib, &r.base.nav, &mut r.base.ingest, &r.base.record, &r.base.home, new, cx);
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 300).then_some(())).is_some());
    let put = began.elapsed();
    b.draw();
    let at = b.at(150);
    let began = Instant::now();
    for _ in 0..10 {
        b.drag(at, (30.0, 10.0));
        b.drag(at + point(px(30.0), px(10.0)), (-30.0, -10.0));
    }
    let moved = began.elapsed() / 20;
    println!("put in {put:?}, a drag of four moves in {moved:?}");
    assert!(moved < Duration::from_secs(1), "{moved:?}");
    b.keys(&["ctrl-z"; 20].join(" "));
    b.keys("ctrl-z");
    assert!(b.items().is_empty());
}

/// A picture that was moved stays where it was put as others are added, in the window
/// too. The user saw them "go back", as the view had moved to have them all in the
/// middle.
#[gpui::test]
fn adding_moves_nothing_on_screen(cx: &mut TestAppContext) {
    let mut b = open(cx);
    more(&mut b);
    b.put(&["trip/img_0.jpg"]);
    let at = b.at(1);
    b.drag(at, (180.0, 150.0));
    let mut there = vec![(1, b.at(1))];
    for k in 1..9 {
        b.put(&[&format!("trip/img_{k}.jpg")]);
        for (id, was) in &there {
            assert_eq!(b.at(*id), *was, "picture {id} after {k} more");
        }
        let size = b.board.update(|window, _| window.viewport_size());
        let new = b.at(k + 1);
        assert!(new.x > px(0.0) && new.x < size.width && new.y > px(42.0) && new.y < size.height, "{new:?}");
        // Each is put somewhere else.
        b.drag(new, (-30.0, 20.0 * (k % 3) as f32));
        there.push((k + 1, b.at(k + 1)));
        for (id, was) in &mut there {
            *was = b.at(*id);
        }
    }
}

/// A video plays where it lies, muted at first, and stops as it goes from sight.
#[gpui::test]
fn a_video_plays_on_the_board(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return;
    }
    let mut b = open(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    let clip = b.h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(fixture, &clip).unwrap();
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: clip, page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_some());
    b.click("board-play-1");
    let plays = |r: &Rosier| r.boards.plays.of(1).filter(|p| p.frame.is_some()).map(|p| (p.paused, p.muted));
    assert_eq!(b.h.wait_for(plays), Some((false, true)));
    let at = b.at(1);
    b.board.simulate_mouse_move(at, None, Modifiers::none());
    b.settle();
    b.click("board-sound-1");
    b.keys("space");
    assert_eq!(b.h.read(plays), Some((true, false)));
    b.keys("space enter");
    assert_eq!(b.h.read(plays), Some((false, false)), "it goes on larger");
    b.keys("escape delete");
    b.draw();
    assert!(b.h.read(|r| r.boards.plays().is_empty()));
    b.keys("ctrl-z");
    assert!(b.h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_some());
    b.keys("tab space");
    assert!(b.h.wait_for(plays).is_some());
    b.keys("q");
    assert!(b.h.read(|r| r.boards.plays().is_empty()), "it plays behind the lock");
}

/// What lies over the board takes the keys and the presses, and none goes through to it.
#[gpui::test]
fn nothing_goes_through_to_the_board(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    for (k, tile) in tiles[..2].iter().enumerate() {
        let from = middle(&format!("tile-{tile}"));
        drag_in(&mut h, from, on_plane(150.0, 120.0 + 200.0 * k as f32));
        assert!(h.wait_for(|r| (r.boards.board().items().len() == k + 1).then_some(())).is_some());
        h.settle();
    }
    let at = middle("board-item-1");
    let items = |h: &mut Harness| h.read(|r| (r.boards.board().items().to_vec(), r.boards.picked().clone()));
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    let was = items(&mut h);
    assert_eq!(was.1.len(), 1);
    // Settings and the list of keys, opened from the board by their keys.
    for open in ["ctrl-,", "?"] {
        if open == "?" {
            h.update(|r, cx| r.toggle_help(cx));
        } else {
            h.keys(open);
        }
        h.settle();
        assert!(h.read(|r| r.shell.dialog_open()), "{open}");
        h.keys("delete z ctrl-a");
        drag_in(&mut h, at, at + point(px(40.0), px(30.0)));
        if h.read(|r| r.shell.dialog_open()) {
            h.keys("escape");
        }
        h.settle();
        assert!(h.read(|r| !r.shell.dialog_open()), "{open} closes");
        assert_eq!(items(&mut h), was, "{open}");
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
    }
    // In the viewer, reached from the board, the keys are the viewer's.
    h.keys("ctrl-a p");
    h.settle();
    assert!(h.read(|r| r.base.nav.in_player() && r.boards.lent_panes().is_some()));
    h.keys("delete 1");
    assert_eq!(h.read(|r| (r.viewer.panes.len(), r.boards.board().items().len())), (1, 2));
    // A press on the board does nothing to the library under or beside it.
    h.update(|r, cx| r.back_from_board(cx));
    h.settle();
    let selected = h.read(|r| r.browser.tiles.selected());
    h.cx.simulate_click(on_plane(20.0, 400.0), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.browser.tiles.selected(), r.base.nav.in_library())), (selected, true));
}

/// How long a frame takes with a full library beside the board (by hand, with
/// `--ignored --nocapture`).
#[gpui::test]
#[ignore = "a measurement"]
fn time_of_a_frame(cx: &mut TestAppContext) {
    let dir = TempDir::new("frames");
    if let Some(many) = std::env::var_os("ROSIER_MANY") {
        let mut h = Harness::open_in(cx, dir, vec![many.into()]);
        assert!(
            h.wait_for(|r| (!r.base.ingest.is_reading() && r.browser.tiles.shown().len() > 200).then_some(()))
                .is_some()
        );
        for (what, board) in [("alone", false), ("with the board", true)] {
            if board {
                h.keys("g");
                h.settle();
                let paths: Vec<_> = h.read(|r| {
                    r.browser.tiles.shown()[..3].iter().map(|&i| r.base.lib.entries()[i].path.clone()).collect()
                });
                h.update(|r, cx| r.drop_tiles(On::test(), &paths, Some((0.0, 0.0)), cx));
                assert!(h.wait_for(|r| (r.boards.board().items().len() == 3).then_some(())).is_some());
            }
            let began = Instant::now();
            for _ in 0..100 {
                h.update(|_, cx| cx.notify());
            }
            println!("{what}: {:.2} ms", began.elapsed().as_secs_f64() * 10.0);
        }
        return;
    }
    let src = library(&dir.0);
    let many = std::env::var("ROSIER_ON_BOARD").ok().and_then(|n| n.parse().ok()).unwrap_or(30);
    for k in 0..many.max(240) {
        picture(&src.join(format!("many/{k:03}.png")), 60 + k % 7 * 9, 48, k as u8);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(
        h.wait_for(|r| (!r.base.ingest.is_reading() && r.browser.tiles.shown().len() > 200).then_some(())).is_some()
    );
    h.update(|r, _| r.browser.set_tile_size(90.0));
    let timed = |h: &mut Harness, what: &str, each: &dyn Fn(&mut Harness, usize)| {
        let began = Instant::now();
        for k in 0..60 {
            each(h, k);
        }
        println!("{what}: {:.2} ms", began.elapsed().as_secs_f64() * 1000.0 / 60.0);
    };
    let to = |k: usize| point(px(300.0 + k as f32), px(300.0));
    h.settle();
    timed(&mut h, "library, moves", &(move |h, k| h.cx.simulate_mouse_move(to(k), None, Modifiers::none())));
    timed(&mut h, "library, redrawn", &(|h, _| h.update(|_, cx| cx.notify())));
    h.keys("g");
    h.settle();
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let of = |k| Source { path: root.join(format!("many/{k:03}.png")), page: None };
    h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            (0..many).map(of).collect(),
            cx,
        );
    });
    assert!(h.wait_for(|r| (r.boards.board().items().len() == many as usize).then_some(())).is_some());
    h.settle();
    timed(&mut h, "with the board, redrawn", &(|h, _| h.update(|_, cx| cx.notify())));
    let at = on_plane(200.0, 200.0);
    let over = move |k: usize| at + point(px(k as f32), px(0.0));
    timed(&mut h, "moves over the board", &(move |h, k| h.cx.simulate_mouse_move(over(k), None, Modifiers::none())));
    let item = middle("board-item-1");
    h.cx.simulate_mouse_down(item, gpui::MouseButton::Left, Modifiers::none());
    let drag = move |k: usize| item + point(px(k as f32), px(k as f32));
    timed(
        &mut h,
        "a drag on the board",
        &(move |h, k| h.cx.simulate_mouse_move(drag(k), gpui::MouseButton::Left, Modifiers::none())),
    );
}

/// Tiles picked with Ctrl and Shift are dragged to the board together, the one let go of
/// there and the others around it, as one step.
#[gpui::test]
fn picked_tiles_go_on_the_board_together(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    let at = |i: usize| middle(&format!("tile-{i}"));
    h.cx.simulate_click(at(tiles[0].row()), shortcut_mods());
    h.cx.simulate_click(at(tiles[2].row()), Modifiers::shift());
    h.settle();
    assert_eq!(h.read(|r| (r.browser.tiles.picked_tiles(&r.base.lib).len(), r.base.nav.in_library())), (3, true));
    h.cx.simulate_click(at(tiles[1].row()), shortcut_mods());
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.picked_tiles(&r.base.lib).len()), 2);
    let to = on_plane(220.0, 260.0);
    drag_in(&mut h, at(tiles[2].row()), to);
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    h.settle();
    assert!(h.read(|r| r.browser.picks().files.is_empty() && r.tile_on_board(tiles[0]) && r.tile_on_board(tiles[2])));
    let (one, two) = (middle("board-item-1"), middle("board-item-2"));
    assert!(close(f32::from(one.x), 0.0 + f32::from(to.x)) && one != two);
    h.update(|r, cx| r.boards.change(&mut r.base.ingest, &r.base.record, |b| b.board_mut().undo(), cx));
    assert!(h.read(|r| r.boards.board().items().is_empty()));
    // A plain click opens, and picks none.
    h.cx.simulate_click(at(tiles[0].row()), shortcut_mods());
    h.cx.simulate_click(at(tiles[1].row()), Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.browser.picks().files.is_empty() && r.base.nav.in_player()));
}

/// Text that is still written is kept however the writing ends: by another board, by the
/// board going away or to a window of its own, and by the lock.
#[gpui::test]
fn no_text_of_a_note_is_lost(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let first = h.read(|r| r.boards.desk.id().unwrap());
    let begin = |h: &mut Harness, text: &str| {
        let at = on_plane(30.0, 300.0);
        h.cx.simulate_click(at, Modifiers::none());
        h.keys("n");
        h.cx.simulate_input(text);
    };
    let notes = |r: &Rosier| r.boards.board().items().iter().map(|i| i.note.clone()).collect::<Vec<_>>();
    begin(&mut h, "one");
    h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    h.settle();
    assert!(h.read(notes).is_empty(), "it belongs to the other board");
    h.update(|r, cx| r.boards.open_board(On::test(), &mut r.base.ingest, &r.base.record, &r.base.home, first, cx));
    h.settle();
    assert_eq!(h.read(notes), ["one"]);
    begin(&mut h, "two");
    h.update(|r, cx| r.toggle_board(cx));
    assert!(h.read(|r| r.boards.dock().is_none()));
    assert_eq!(h.read(notes), ["one", "two"]);
    h.update(|r, cx| r.toggle_board(cx));
    h.settle();
    begin(&mut h, "three");
    h.update(|r, cx| r.lock(cx));
    h.keys("q");
    h.settle();
    assert_eq!(h.read(notes), ["one", "two", "three"]);
    begin(&mut h, "four");
    h.update(|r, cx| r.pull_board_out(point(px(700.0), px(300.0)), cx));
    let mut b = of(h, cx);
    assert_eq!(b.h.read(notes).len(), 4);
    // Closing the window in the middle of it keeps it too, once.
    b.keys("escape n");
    b.board.simulate_input("five");
    b.board.update(|window, _| window.remove_window());
    let Open { mut h, view, board } = b;
    drop((view, board));
    h.settle();
    assert_eq!(h.read(|r| r.boards.board().items().len()), 5);
    assert!(h.read(|r| r.boards.draft().is_none()));
    // Emptied from the menu, it comes back with what was written last. So it does after
    // quitting in the middle.
    let mut b = open_of(h, cx);
    b.keys("escape n");
    b.board.simulate_input("six");
    b.draw();
    b.click("board-name");
    b.click("board-empty");
    assert!(b.items().is_empty());
    b.keys("escape ctrl-z");
    assert_eq!(b.items().last().unwrap().note, "six");
    b.keys("escape n");
    b.board.simulate_input("seven");
    b.board.run_until_parked();
    let mut b = b.restart(cx);
    assert_eq!(b.h.read(|r| r.boards.board().items().last().unwrap().note.clone()), "seven");
}

/// Down and Up go through the rows of a wrapped line, and Home and End to the ends of one.
#[gpui::test]
fn the_cursor_goes_through_wrapped_rows(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.keys("n");
    let text = "aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp qq rr ss tt uu vv";
    b.board.simulate_input(text);
    b.draw();
    b.keys("ctrl-a left");
    // A mark in every row, from the first to the last and no more.
    let mut rows = 0;
    loop {
        b.keys("down");
        b.draw();
        rows += 1;
        b.keys("home");
        b.board.simulate_input("|");
        b.draw();
        let marks = b.h.read(|r| r.boards.draft().as_ref().unwrap().text.matches('|').count());
        assert_eq!(marks, rows, "the cursor stays where it was");
        let last = b.h.read(|r| r.boards.draft().as_ref().unwrap().text.rsplit('|').next().unwrap().len());
        if last < 14 || rows > 12 {
            break;
        }
    }
    assert!((2..8).contains(&rows), "{rows}");
    let written = b.h.read(|r| r.boards.draft().as_ref().unwrap().text.clone());
    assert_eq!(written.replace('|', ""), text);
    // End goes to the end of the row, and Home from there to where that began.
    b.keys("ctrl-a left end home");
    b.board.simulate_input("^");
    assert!(b.h.read(|r| r.boards.draft().as_ref().unwrap().text.starts_with('^')));
}

/// The tile held goes where it is let go of, though others picked come before it. Slipping
/// a little with Ctrl held picks all the same, and another list has none picked.
#[gpui::test]
fn the_tile_held_goes_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    let tiles = pictures_shown(&mut h);
    let at = |i: usize| middle(&format!("tile-{i}"));
    h.cx.simulate_click(at(tiles[0].row()), shortcut_mods());
    let from = at(tiles[2].row());
    h.cx.simulate_modifiers_change(shortcut_mods());
    h.cx.simulate_mouse_move(from, None, shortcut_mods());
    h.cx.simulate_mouse_down(from, gpui::MouseButton::Left, shortcut_mods());
    h.cx.simulate_mouse_move(from + point(px(5.0), px(1.0)), gpui::MouseButton::Left, shortcut_mods());
    h.cx.simulate_mouse_up(from + point(px(5.0), px(1.0)), gpui::MouseButton::Left, shortcut_mods());
    h.cx.simulate_modifiers_change(Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.browser.tiles.picked_tiles(&r.base.lib).len(), r.base.nav.in_library())), (2, true));
    drag_in(&mut h, from, on_plane(200.0, 220.0));
    assert!(h.wait_for(|r| (r.boards.board().items().len() == 2).then_some(())).is_some());
    let held = h.read(|r| r.base.lib.path(tiles[2]).unwrap().to_path_buf());
    let (id, i) = h.read(|r| {
        let i = r.boards.board().items().iter().find(|i| i.source.as_ref().unwrap().path == held).unwrap();
        (i.id, r.boards.board().view.on_screen((i.x, i.y, i.w, i.h)))
    });
    assert!(close(i.0 + i.2 / 2.0, 200.0) && close(i.1 + i.3 / 2.0, 220.0), "{id} {i:?}");
    h.cx.simulate_click(at(tiles[0].row()), shortcut_mods());
    assert_eq!(h.read(|r| r.browser.picks().files.len()), 2, "with the one dragged last, which has the frame");
    h.update(|r, _| {
        r.browser.filter_kind(crate::library::KindFilter::Videos);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
        assert!(r.browser.picks().files.is_empty(), "one is picked that is not seen");
        r.browser.filter_kind(crate::library::KindFilter::All);
        r.browser.recompute_shown(&r.base.lib, &r.base.settings, &mut r.base.record, &mut r.base.tagging);
    });
    h.cx.simulate_click(at(tiles[0].row()), shortcut_mods());
    h.update(|r, cx| r.set_scope(crate::library::Scope::Favorites, cx));
    assert!(h.read(|r| r.browser.picks().files.is_empty() && r.browser.picks().from.is_none()));
}

/// The board's own window is no way to keep all of rosier above the others, and a start
/// for a file leaves it as it was for the next one.
#[gpui::test]
fn a_file_given_leaves_the_boards_window_for_later(cx: &mut TestAppContext) {
    let b = open(cx);
    let Open { mut h, view, board } = b;
    drop((view, board));
    let place = h.read(|r| r.boards.place());
    h.update(|r, _| r.save_session());
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let mut h = {
        let dir = h.close();
        Harness::open_in(cx, dir, vec![file])
    };
    assert!(
        h.wait_for(
            |r| (r.base.nav.in_player() && r.base.ingest.is_loaded() && !r.base.ingest.is_reading()).then_some(())
        )
        .is_some()
    );
    h.settle();
    assert!(h.read(|r| r.boards.window().is_none() && r.boards.dock().is_none()));
    h.update(|r, _| r.save_session());
    let b = of(h.restart(cx), cx);
    let Open { mut h, view, board } = b;
    drop((view, board));
    assert_eq!(h.read(|r| r.boards.place()), place);
    // Opened beside the library in between, that is how it is left.
    let file = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    h.update(|r, _| r.save_session());
    let mut h = {
        let dir = h.close();
        Harness::open_in(cx, dir, vec![file])
    };
    assert!(
        h.wait_for(
            |r| (r.base.nav.in_player() && r.base.ingest.is_loaded() && !r.base.ingest.is_reading()).then_some(())
        )
        .is_some()
    );
    h.keys("escape g");
    h.settle();
    assert!(h.read(|r| r.boards.dock().is_some()));
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| r.boards.dock().as_ref().map(|_| ())).is_some());
    assert!(h.read(|r| r.boards.window().is_none()));
    h.keys("n t t");
    assert!(h.read(|r| !r.boards.unpinned()));
}

/// A video beside the library rests while the viewer covers it, stops when its file goes,
/// and has no button where another picture lies over that.
#[gpui::test]
fn a_video_out_of_sight_rests(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return;
    }
    let mut h = docked(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    let clip = h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(fixture, &clip).unwrap();
    h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: clip.clone(), page: None }],
            cx,
        );
    });
    assert!(h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_some());
    h.update(|r, cx| r.boards.play_on_board(&r.base.lib, &r.base.ingest, 1, cx));
    assert!(h.wait_for(|r| r.boards.plays.of(1).filter(|p| p.frame.is_some()).map(|_| ())).is_some());
    let rests =
        |r: &Rosier| r.boards.plays.of(1).and_then(|p| p.video.as_ref()).map(rosier_media::video::Video::is_paused);
    assert_eq!(h.read(rests), Some(false));
    let tile = pictures_shown(&mut h)[0];
    h.cx.simulate_click(middle(&format!("tile-{tile}")), Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.base.nav.in_player()));
    assert_eq!(h.read(rests), Some(true));
    h.keys("escape");
    h.settle();
    assert_eq!(h.read(rests), Some(false));
    std::fs::remove_file(&clip).unwrap();
    h.update(|r, cx| r.boards.look_after_board(&r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.boards.plays().is_empty().then_some(())).is_some());
    h.settle();
    assert!(!crate::ui::floating().iter().any(|(n, _)| n.starts_with("board-play")));
}

/// A picture over the button of a video takes the press itself.
#[gpui::test]
fn a_button_under_a_picture_is_not_there(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    let clip = b.h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(fixture, &clip).unwrap();
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: clip, page: None }],
            cx,
        );
    });
    if b.h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_none() {
        return;
    }
    b.settle();
    b.draw();
    let there = || crate::ui::floating().iter().any(|(n, _)| n == "board-play-1");
    assert!(there());
    b.put(&["trip/img_0.jpg"]);
    let (from, to) = (b.at(2), b.at(1));
    b.drag(from, (f32::from(to.x - from.x), f32::from(to.y - from.y)));
    b.draw();
    assert!(!there());
    b.board.simulate_click(to, Modifiers::none());
    b.settle();
    assert!(b.h.read(|r| r.boards.plays().is_empty() && *r.boards.picked() == HashSet::from([2])));
}

/// The board beside the library is drawn as it opens, with nothing touched, and Q locks
/// once while it has the keys.
#[gpui::test]
fn the_board_is_there_at_once_and_q_locks_from_it(cx: &mut TestAppContext) {
    let mut h = docked(cx);
    h.keys("g");
    assert!(h.read(|r| r.boards.dock().is_none()));
    h.cx.simulate_keystrokes("g");
    h.cx.run_until_parked();
    let shows = || crate::ui::floating().iter().any(|(n, _)| n == "board-plane");
    assert!(shows(), "it waits for something else to draw it");
    h.cx.simulate_click(on_plane(200.0, 300.0), Modifiers::none());
    h.settle();
    h.cx.simulate_keystrokes("q");
    assert!(h.read(|r| r.shell.lock.covers()));
    h.settle();
    assert!(h.read(|r| r.shell.lock.covers()));
    h.cx.simulate_keystrokes("q");
    h.cx.run_until_parked();
    assert!(h.read(|r| !r.shell.lock.covers() && r.boards.dock().is_some()));
    assert!(shows());
}

/// With nothing picked, the button and A line up the whole board and show it. With some
/// picked, only those are moved. One step of undo brings the places back.
#[gpui::test]
fn the_whole_board_is_tidied_with_one_button(cx: &mut TestAppContext) {
    let drawn = |name: &str| crate::ui::drawn_bounds(name).is_some();
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("escape");
    b.draw();
    assert!(!drawn("board-tidy-all"), "one picture has no rows");
    b.put(&["trip/img_1.jpg", "trip/img_2.jpg"]);
    // One is far away and another lies over the first.
    b.h.update(|r, cx| {
        let first = (r.boards.board().items()[0].x, r.boards.board().items()[0].y);
        r.boards.change(
            &mut r.base.ingest,
            &r.base.record,
            |b| {
                for (id, to) in [(2, (first.0 + 9.0, first.1 + 7.0)), (3, (first.0 + 9000.0, first.1 + 4000.0))] {
                    let i = b.board().item(id).unwrap();
                    let by = (to.0 - i.x, to.1 - i.y);
                    b.board_mut().drag_began();
                    b.board_mut().drag_to(&HashSet::from([id]), by);
                    b.board_mut().drag_ended();
                }
                true
            },
            cx,
        );
    });
    b.settle();
    let places = |b: &mut Open| b.items().iter().map(|i| (i.x, i.y, i.w, i.h)).collect::<Vec<_>>();
    let in_rows = |b: &mut Open| {
        let all = b.items();
        let apart = |a: &crate::board::Item, c: &crate::board::Item| {
            a.x + a.w <= c.x || c.x + c.w <= a.x || a.y + a.h <= c.y || c.y + c.h <= a.y
        };
        all.iter().all(|i| (i.h - all[0].h).abs() < 0.1)
            && all.iter().enumerate().all(|(k, i)| all[k + 1..].iter().all(|j| apart(i, j)))
    };
    let was = places(&mut b);
    assert!(!in_rows(&mut b));

    // Picked ones have the button of their bar, and the third stays where it is.
    b.h.update(|r, _| r.boards.pick(HashSet::from([1, 2])));
    b.draw();
    assert!(!drawn("board-tidy-all") && drawn("board-tidy-picked"));
    b.keys("a");
    assert_eq!(places(&mut b)[2], was[2]);
    assert_ne!(places(&mut b)[..2], was[..2]);
    b.keys("ctrl-z");
    assert_eq!(places(&mut b), was);

    b.keys("escape");
    b.click("board-tidy-all");
    assert!(in_rows(&mut b), "{:?}", places(&mut b));
    let tidied = places(&mut b);
    b.draw();
    for id in 1..=3 {
        let at = middle(&format!("board-item-{id}"));
        let size = b.board.update(|window, _| window.viewport_size());
        assert!(at.x > px(0.0) && at.y > px(0.0) && at.x < size.width && at.y < size.height, "{id} is in view");
    }
    b.keys("ctrl-z");
    assert_eq!(places(&mut b), was);
    b.keys("a");
    assert_eq!(places(&mut b), tidied);
    b.keys("ctrl-z");
    // One alone, as after it is pasted, has nothing to line up with.
    b.h.update(|r, _| r.boards.pick(HashSet::from([3])));
    b.keys("a");
    assert_eq!(places(&mut b), tidied);
    b.keys("ctrl-z escape z");
    // The padlock keeps all in place.
    b.draw();
    assert!(!drawn("board-tidy-all"));
    b.keys("a");
    assert_eq!(places(&mut b), was);
}

/// A picture is turned, mirrored and made gray on the board alone. The image follows, each
/// is one step to undo, and all is there after a restart.
#[gpui::test]
fn pictures_are_turned_and_gray_on_the_board(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg", "trip/img_1.jpg"]);
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    let shown = |r: &Rosier| {
        let (p, i) = (r.boards.pictures().get(&1)?, r.boards.board().item(1)?);
        let s = p.image.as_ref()?.size(0);
        let wide = i32::from(s.width) > i32::from(s.height);
        (p.turn == i.turn).then_some((i.turn, wide, i.w > i.h))
    };
    assert_eq!(b.h.wait_for(shown), Some((0, true, true)));
    let file = b.items()[0].source.clone().unwrap().path;
    let bytes = std::fs::read(&file).unwrap();
    b.keys("r");
    b.draw();
    assert_eq!(b.h.wait_for(shown), Some((1, false, false)));
    b.keys("shift-h b");
    b.draw();
    assert_eq!(b.h.wait_for(shown), Some((1 | rosier_media::turn::MIRROR, false, false)));
    assert!(b.items()[0].gray && !b.items()[1].gray);
    assert_eq!(rosier_media::turn::of(&file), 0, "the viewer has it as before");
    b.keys("ctrl-z ctrl-z");
    b.draw();
    assert_eq!(b.h.wait_for(shown), Some((1, false, false)));
    // All of them with Ctrl+A, and the order of two in the menu.
    b.keys("ctrl-a b");
    assert!(b.items().iter().all(|i| i.gray));
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.draw();
    b.click("board-more");
    b.click("board-front");
    assert_eq!(b.items()[1].id, 1);
    let was = b.items();
    let mut b = b.restart(cx);
    assert_eq!(b.items(), was);
    assert_eq!(b.h.wait_for(shown), Some((1, false, false)));
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    // The padlock keeps this too.
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.keys("z r shift-h b");
    assert_eq!(b.items(), was);
}

/// A video on the board is turned while it plays and while it is paused.
#[gpui::test]
fn a_video_is_turned_on_the_board(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return;
    }
    let mut b = open(cx);
    let fixture = rosier_media::test_dir::from_root("tests/fixtures/clip.webm");
    let clip = b.h.read(|r| r.base.lib.sources()[0].path.join("clip.webm"));
    std::fs::copy(fixture, &clip).unwrap();
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![Source { path: clip, page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| r.boards.plays_on_board(&r.base.lib, &r.base.ingest, 1).then_some(())).is_some());
    b.click("board-play-1");
    let shape = |r: &Rosier| {
        let (p, i) = (r.boards.plays.of(1)?, r.boards.board().item(1)?);
        let s = p.frame.as_ref()?.size(0);
        (p.turn == i.turn).then_some((i.turn, i32::from(s.width) > i32::from(s.height)))
    };
    let first = b.h.wait_for(shape).unwrap();
    b.keys("r");
    b.draw();
    assert_eq!(b.h.wait_for(|r| shape(r).filter(|s| s.0 == 1)), Some((1, !first.1)));
    b.keys("space r");
    b.draw();
    assert_eq!(b.h.wait_for(|r| shape(r).filter(|s| s.0 == 2)), Some((2, first.1)), "paused");
}

/// A picture turned in the viewer lies that way on the board, in its shape. Turned on in the
/// viewer it stays as it is here, and the other way round.
#[gpui::test]
fn the_viewers_turn_and_the_boards_are_two(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let file = b.h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let view = |b: &mut Open, by: u8| {
        let file = file.clone();
        b.h.update(|r, cx| {
            let i = r.base.lib.find(&file).unwrap();
            r.play_in_pane(0, i, cx);
        });
        assert!(b.h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
        b.h.update(|r, cx| r.marker().turn(0, by, cx));
        b.h.keys("escape escape");
        b.h.settle();
    };
    let shown = |r: &Rosier| {
        let (p, i) = (r.boards.pictures().get(&1)?, r.boards.board().item(1)?);
        let s = p.image.as_ref()?.size(0);
        (p.turn == i.turn).then_some((i.turn, i32::from(s.width) > i32::from(s.height), i.w > i.h))
    };
    view(&mut b, 1);
    b.put(&["trip/img_0.jpg"]);
    assert_eq!(b.h.wait_for(shown), Some((1, false, false)), "as the viewer has it");
    view(&mut b, 1);
    b.h.update(|r, cx| r.boards.drop_board_pictures(cx));
    b.draw();
    assert_eq!(b.h.wait_for(shown), Some((1, false, false)), "the viewer turned it on");
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.keys("shift-r");
    b.draw();
    assert_eq!(b.h.wait_for(shown), Some((0, true, true)));
    assert_eq!(rosier_media::turn::of(&file), 2);
}

/// The "…" menu has the keys while it is open, and what is behind it stays.
#[gpui::test]
fn nothing_is_done_behind_the_more_menu(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    b.draw();
    let was = b.items();
    b.click("board-more");
    b.keys("r b delete");
    assert_eq!(b.items(), was);
    b.keys("escape r");
    assert_eq!(b.items()[0].turn, 1);
    // It stays while it is open, though nothing moves, and goes with what was picked.
    b.click("board-more");
    let old = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    let view = b.view.clone();
    b.board.update(|_, cx| view.update(cx, |v, _| v.sleep_since(old)));
    b.draw();
    b.click("board-front");
    b.click("board-more");
    b.click("board-off");
    b.draw();
    assert!(b.items().is_empty());
    b.keys("ctrl-z");
    assert_eq!(b.items().len(), 1);
}

/// A board that nobody touches is not drawn over and over, once its buttons have faded.
#[gpui::test]
fn an_idle_board_is_not_drawn(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.draw();
    let view = b.view.clone();
    let count = std::rc::Rc::new(std::cell::Cell::new(0));
    let counts = count.clone();
    let _heard = b.board.update(|_, cx| cx.observe(&view, move |_, _| counts.set(counts.get() + 1)));
    let old = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
    b.board.update(|_, cx| view.update(cx, |v, _| v.sleep_since(old)));
    let pass = |b: &mut Open| {
        b.h.cx.executor().advance_clock(Duration::from_millis(500));
        b.settle();
        b.draw();
    };
    // The fading itself, and what is still read for the library.
    let drawn_on = |b: &mut Open| {
        let before = count.get();
        std::thread::sleep(Duration::from_millis(5));
        (0..8).for_each(|_| pass(b));
        count.get() > before
    };
    assert!(drawn_on(&mut b));
    assert!((0..20).any(|_| !drawn_on(&mut b)), "it is drawn over and over");
}

/// Only the nearest of the pictures out of view are kept in memory, and one that comes into
/// view is read again.
#[gpui::test]
fn few_pictures_out_of_view_are_kept(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let dir = b.root().join("Pictures/many");
    let files: Vec<_> = (0..300u32).map(|k| dir.join(format!("{k:03}.png"))).collect();
    for (k, f) in files.iter().enumerate() {
        picture(f, 40, 40, k as u8);
    }
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            files.iter().map(|f| Source { path: f.clone(), page: None }).collect(),
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.board().items().len() == 300).then_some(())).is_some());
    let kept = |r: &Rosier| r.boards.pictures().values().filter(|p| p.image.is_some()).count();
    // Far from all of them.
    b.h.update(|r, cx| {
        let view = &mut r.boards.board_mut().view;
        (view.x, view.y) = (1e6, 1e6);
        r.boards.desk.view_moved(cx);
    });
    for _ in 0..400 {
        b.draw();
        b.settle();
        if b.h.read(|r| kept(r) >= 256 && !r.boards.busy()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(b.h.read(kept), 256);
    b.h.update(|r, cx| {
        let i = r.boards.board().items()[299].clone();
        let view = &mut r.boards.board_mut().view;
        (view.x, view.y) = (i.x, i.y);
        r.boards.desk.view_moved(cx);
    });
    let last = b.items()[299].id;
    b.draw();
    assert!(b.h.wait_for(|r| r.boards.pictures().get(&last)?.image.as_ref().map(|_| ())).is_some());
}

/// The small boards in the list are let go of with it, however it closes.
#[gpui::test]
fn the_list_of_boards_keeps_no_pictures(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.click("board-name");
    b.draw();
    assert!(b.h.wait_for(|r| (!r.boards.tiny().is_empty()).then_some(())).is_some());
    b.keys("escape");
    b.draw();
    assert!(b.h.read(|r| r.boards.tiny().is_empty()));
}

/// Text goes from one note to another and in from other apps, by the keys other editors
/// have.
#[gpui::test]
fn text_is_copied_cut_and_pasted_in_a_note(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    b.board.simulate_input("light from the left");
    b.keys("ctrl-c");
    assert!(b.board.read_from_clipboard().is_none(), "nothing is selected");
    b.keys("shift-left shift-left shift-left shift-left ctrl-x");
    let clip = |b: &mut Open| b.board.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(clip(&mut b).as_deref(), Some("left"));
    b.board.simulate_input("right, not ");
    b.keys("ctrl-v ctrl-a ctrl-c end");
    assert_eq!(clip(&mut b).as_deref(), Some("light from the right, not left"));
    // Lines as Windows and old Macs end them.
    b.board.write_to_clipboard(gpui::ClipboardItem::new_string("\r\nsoft\rwarm".into()));
    b.keys("ctrl-v escape");
    assert_eq!(b.items()[1].note, "light from the right, not left\nsoft\nwarm");
}

/// An input method writes in a note as it does in the search box, and is told where its
/// letters are, on whichever line.
#[gpui::test]
fn an_input_method_writes_in_a_note(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    b.board.simulate_input("朝");
    b.keys("enter");
    let view = b.view.clone();
    let input = b.board.update(|_, cx| view.read(cx).note_input().unwrap());
    b.board.update(|window, cx| {
        input.update(cx, |i, cx| i.replace_and_mark_text_in_range(None, "ひかり", None, window, cx));
    });
    // The keys are the input method's while it composes, Esc too.
    b.keys("escape");
    b.board.update(|window, cx| {
        input.update(cx, |i, cx| {
            assert_eq!(i.marked_text_range(window, cx), Some(2..5));
            let [first, second] =
                [0..1, 2..5].map(|r| i.bounds_for_range(r, gpui::Bounds::default(), window, cx).unwrap());
            assert!(second.origin.y > first.origin.y && second.size.width > first.size.width, "{first:?} {second:?}");
            i.replace_text_in_range(None, "光", window, cx);
            assert_eq!((i.text_length_utf16(window, cx), i.marked_text_range(window, cx)), (Some(3), None));
            i.set_selected_text_range(0..1, window, cx);
            assert_eq!(i.selected_text_range(false, window, cx).map(|s| s.range), Some(0..1));
            let mut actual = None;
            assert_eq!(i.text_for_range(0..3, &mut actual, window, cx).as_deref(), Some("朝\n光"));
            i.replace_and_mark_text_in_range(None, "夕", None, window, cx);
            i.unmark_text(window, cx);
        });
    });
    b.keys("escape");
    assert_eq!(b.items()[1].note, "夕\n光");
}

/// A comic renamed while a page of it is compared is still only compared.
#[gpui::test]
fn a_comic_renamed_while_compared_is_not_read(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let book = put_pages(&mut b, "long.cbz", &[7]);
    b.h.update(|r, _| r.boards.pick(HashSet::from([1])));
    b.h.update(|r, cx| r.board_to_panes(cx));
    wait_panes(&mut b, &[&["long.cbz#7"]]);
    let now = book.with_file_name("other.cbz");
    std::fs::rename(&book, &now).unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| r.base.lib.find(&now).filter(|_| !r.base.ingest.is_reading())).is_some());
    wait_panes(&mut b, &[&["other.cbz#7"]]);
    b.h.update(|r, _| {
        r.viewer.panes.note_book_pages(&mut r.base.lib, &mut r.base.record, super::super::app::now_secs())
    });
    assert_eq!(b.h.read(|r| r.base.lib.resume_page(r.base.lib.find(&now).unwrap())), None);
}

/// Pictures of the board compared in the panes go back to what the panes showed when the
/// boards are turned off.
#[gpui::test]
fn the_boards_turned_off_end_a_comparison(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_4.jpg", "trip/img_5.jpg"]);
    b.keys("ctrl-a p");
    wait_panes(&mut b, &[&["img_4.jpg"], &["img_5.jpg"]]);
    assert!(b.h.read(|r| r.boards.lent_panes().is_some()));
    b.h.update(|r, cx| r.set_settings(|s| s.boards = false, cx));
    b.settle();
    assert!(b.h.read(|r| r.boards.lent_panes().is_none() && !r.boards.stand.is_open()));
}
