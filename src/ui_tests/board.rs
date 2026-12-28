//! The board's window, worked with the pointer and the keys.

use gpui::{ExternalPaths, FileDropEvent};

use super::*;
use crate::board::Source;
use crate::ui_board::BoardView;

/// The board's window, and rosier's.
struct Open {
    h: Harness,
    view: Entity<BoardView>,
    board: VisualTestContext,
}

fn open(cx: &mut TestAppContext) -> Open {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing).then_some(())).is_some());
    h.keys("g");
    of(h, cx)
}

fn of(mut h: Harness, cx: &mut TestAppContext) -> Open {
    let window = h.wait_for(|r| r.boards.window).expect("the board opens");
    let view = window.root(cx).unwrap();
    let board = VisualTestContext::from_window(window.into(), cx);
    board.run_until_parked();
    Open { h, view, board }
}

impl Open {
    /// Quits and starts again. The board is open again too.
    fn restart(self, cx: &mut TestAppContext) -> Open {
        let Open { h, view, board } = self;
        drop((view, board));
        of(h.restart(cx), cx)
    }

    fn settle(&mut self) {
        self.h.settle();
        self.board.run_until_parked();
    }

    fn put(&mut self, names: &[&str]) {
        let dir = self.h.read(|r| r.lib.sources[0].path.clone());
        let sources: Vec<Source> = names.iter().map(|n| Source { path: dir.join(n), page: None }).collect();
        let n = self.items().len() + names.len();
        self.h.update(|r, cx| r.put_on_board(sources, None, cx));
        assert!(self.h.wait_for(|r| (r.boards.board.items().len() == n).then_some(())).is_some(), "{names:?}");
        self.settle();
    }

    fn items(&mut self) -> Vec<crate::board::Item> {
        self.h.read(|r| r.boards.board.items().to_vec())
    }

    /// The middle of item `id` in the board's window.
    fn at(&mut self, id: u64) -> gpui::Point<gpui::Pixels> {
        self.draw();
        middle(&format!("board-item-{id}"))
    }

    /// Draws the board's window last, whose elements are then those known.
    fn draw(&mut self) {
        crate::ui::forget_drawn();
        self.board.update(|window, _| window.refresh());
        self.board.run_until_parked();
    }

    fn drag(&mut self, from: gpui::Point<gpui::Pixels>, by: (f32, f32)) {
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

    fn click(&mut self, name: &str) {
        self.draw();
        // The buttons show under the pointer.
        self.board.simulate_mouse_move(point(px(300.0), px(200.0)), None, Modifiers::none());
        self.board.run_until_parked();
        let at = middle(name);
        self.board.simulate_mouse_move(at, None, Modifiers::none());
        self.board.simulate_click(at, Modifiers::none());
        self.settle();
    }

    fn keys(&mut self, keys: &str) {
        let view = self.view.clone();
        self.board.update(|window, cx| {
            let (writes, focus) = (view.read(cx).writes(), view.read(cx).focus_handle());
            if !writes {
                window.focus(&focus, cx);
            }
        });
        self.board.simulate_keystrokes(keys);
        self.settle();
    }
}

/// The middle of what is drawn as `name`.
fn middle(name: &str) -> gpui::Point<gpui::Pixels> {
    let floats = || crate::ui::floating().into_iter().find(|(n, _)| n == name).map(|(_, b)| b.center());
    crate::ui::drawn_bounds(name)
        .map(|b| b.center())
        .or_else(floats)
        .unwrap_or_else(|| panic!("{name} is not on screen"))
}

/// Moves the pointer onto tile `i` of the library.
fn over_tile(h: &mut Harness, i: usize) {
    h.settle();
    let at = middle(&format!("tile-{i}"));
    for dx in [0.0, 4.0] {
        h.cx.simulate_mouse_move(at + point(px(dx), px(0.0)), None, Modifiers::none());
    }
    h.settle();
}

fn close(a: f32, b: f32) -> bool {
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
    let zoom = b.h.read(|r| r.boards.board.view.zoom);
    let (from, to) = (b.at(1), b.at(2));
    b.drag(from, (f32::from(to.x - from.x), f32::from(to.y - from.y)));
    let now = b.items();
    assert!(close(now[1].x + now[1].w / 2.0, second.x + second.w / 2.0), "{now:?}");
    assert_eq!(now[0], second, "the other one stays");
    // It came in front of the other. Sent behind it and back, it is sized by its
    // corner.
    b.click("board-back");
    assert_eq!(b.items()[0].id, 1);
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
    assert!(b.h.read(|r| r.boards.board.locked));
    let (items, view) = (b.items(), b.h.read(|r| r.boards.board.view));
    let at = b.at(1);
    b.drag(at, (60.0, 30.0));
    assert_eq!(b.items(), items);
    assert!(b.h.read(|r| r.boards.board.view != view), "the view moved");
    let at = b.at(1);
    b.board.simulate_click(at, Modifiers::none());
    assert_eq!(b.h.read(|r| r.boards.picked.len()), 1, "a click still picks");
    b.keys("delete ctrl-z n");
    b.click("board-lock");
    assert!(!b.h.read(|r| r.boards.board.locked));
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
    assert_eq!(b.h.read(|r| r.boards.picked.len()), 3);
    let before = b.items();
    let zoom = b.h.read(|r| r.boards.board.view.zoom);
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

/// A note is written with the letters that are keys of the board otherwise. Esc
/// leaves it as it was.
#[gpui::test]
fn a_note_goes_under_its_picture(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    b.keys("n");
    b.board.simulate_input("nzt 目の色");
    b.keys("enter");
    assert_eq!(b.items()[0].note, "nzt 目の色");
    assert!(!b.h.read(|r| r.boards.board.locked), "a letter went to the board");
    b.keys("n");
    b.board.simulate_input("x");
    b.keys("escape");
    assert_eq!(b.items()[0].note, "nzt 目の色");
    // With nothing picked it is a heading.
    b.keys("escape");
    b.keys("n");
    b.board.simulate_input("Birds");
    b.click("board-done");
    let heading = b.items()[1].clone();
    assert_eq!((heading.note.as_str(), heading.source), ("Birds", None));
}

/// The tile's button puts its picture on the board, and takes it off. Without the
/// board there is none.
#[gpui::test]
fn a_tile_goes_on_the_board_and_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    assert!(h.wait_for(|r| (!r.indexing && !r.shown.is_empty()).then_some(())).is_some());
    let i = h.read(|r| r.lib.find(&r.lib.sources[0].path.join("trip/img_0.jpg")).unwrap());
    over_tile(&mut h, i);
    let button = format!("tile-board-{i}");
    let there = |name: &str| crate::ui::floating().iter().any(|(n, _)| n == name);
    assert!(!there(&button));
    h.update(|r, cx| r.open_board(cx));
    h.settle();
    assert!(h.wait_for(|r| r.boards.window).is_some());
    over_tile(&mut h, i);
    assert!(there(&button), "{:?}", crate::ui::floating());
    let press = |h: &mut Harness| {
        let (_, at) = crate::ui::floating().into_iter().find(|(n, _)| *n == button).unwrap();
        h.cx.simulate_mouse_move(at.center(), None, Modifiers::none());
        h.cx.simulate_click(at.center(), Modifiers::none());
        h.settle();
    };
    press(&mut h);
    assert!(h.wait_for(|r| r.tile_on_board(i).then_some(())).is_some());
    h.settle();
    press(&mut h);
    assert!(h.read(|r| r.boards.board.items().is_empty()));
    assert!(h.read(|r| r.screen == Screen::Browse), "the tile did not open");
}

/// Files dropped on the board lie apart, near where they were let go of, and are not
/// in the library.
#[gpui::test]
fn files_dropped_on_the_board_stay_out_of_the_library(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let outside = b.h._dir.0.join("Outside");
    let files: Vec<PathBuf> = (0..20).map(|k| outside.join(format!("{k}.png"))).collect();
    for (k, f) in files.iter().enumerate() {
        picture(f, 20 + k as u32, 30, k as u8);
    }
    let known = b.h.read(|r| r.lib.entries.len());
    let at = point(px(400.0), px(300.0));
    b.board.simulate_event(FileDropEvent::Entered { position: at, paths: ExternalPaths(files.into()) });
    b.board.simulate_event(FileDropEvent::Pending { position: at });
    b.board.simulate_event(FileDropEvent::Submit { position: at });
    assert!(b.h.wait_for(|r| (r.boards.board.items().len() == 20).then_some(())).is_some());
    let items = b.items();
    for (k, i) in items.iter().enumerate() {
        for o in &items[k + 1..] {
            assert!(i.x + i.w <= o.x || o.x + o.w <= i.x || i.y + i.h <= o.y || o.y + o.h <= i.y);
        }
    }
    assert_eq!(b.h.read(|r| r.lib.entries.len()), known);
    b.keys("ctrl-z");
    assert!(b.items().is_empty());
}

/// Three picked pictures open in the panes. Back brings the panes back as they were,
/// and the board stays as it was all along.
#[gpui::test]
fn picked_pictures_open_in_the_panes_and_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let names = ["trip/img_0.jpg", "trip/img_1.jpg", "trip/img_2.jpg"];
    let last = b.h.read(|r| r.lib.find(&r.lib.sources[0].path.join("trip/img_4.jpg")).unwrap());
    b.h.update(|r, cx| r.play_in_pane(0, last, cx));
    assert!(b.h.wait_frame(0));
    b.put(&names);
    b.keys("ctrl-a");
    let (items, view) = (b.items(), b.h.read(|r| r.boards.board.view));
    b.click("board-panes");
    let shown = |r: &Rosier| {
        let name = |p: &crate::pane::Pane| Some(r.lib.path(p.current()?)?.file_name()?.to_string_lossy().into_owned());
        r.panes.iter().map(name).collect::<Vec<_>>()
    };
    let want = [Some("img_0.jpg"), Some("img_1.jpg"), Some("img_2.jpg"), None].map(|n| n.map(str::to_string));
    assert!(b.h.wait_for(|r| (shown(r) == want).then_some(())).is_some(), "{:?}", b.h.read(shown));
    b.h.update(|r, cx| r.back_from_board(cx));
    b.settle();
    assert_eq!(b.h.read(shown), [Some("img_4.jpg".to_string())]);
    assert!(b.h.read(|r| r.screen == Screen::Split && r.boards.before.is_none()));
    assert_eq!((b.items(), b.h.read(|r| (r.boards.board.view, r.boards.picked.len()))), (items, (view, 3)));
}

/// Pages of one book are pictures of their own, also after a restart, and open in the
/// panes at those pages.
#[gpui::test]
fn pages_of_a_book_lie_side_by_side(cx: &mut TestAppContext) {
    let mut b = open(cx);
    let book = b.h.read(|r| r.lib.sources[0].path.join("pages.cbz"));
    let names: Vec<String> = (0..30).map(|k| format!("{k:02}.pgm")).collect();
    crate::book::tests::zip_of(&book, &names.iter().map(|n| (n.as_str(), PAGE)).collect::<Vec<_>>());
    b.h.update(|r, cx| r.rescan(cx));
    assert!(b.h.wait_for(|r| r.lib.find(&book).filter(|_| !r.indexing)).is_some());
    let page = |page| Source { path: book.clone(), page: Some(page) };
    b.h.update(|r, cx| r.put_on_board([12, 13, 27].map(page).to_vec(), None, cx));
    assert!(b.h.wait_for(|r| (r.boards.board.items().len() == 3).then_some(())).is_some());
    let mut b = b.restart(cx);
    let pages: Vec<_> = b.items().iter().map(|i| i.source.clone().unwrap().page).collect();
    assert_eq!(pages, [Some(12), Some(13), Some(27)]);
    b.h.update(|r, _| r.boards.picked = HashSet::from([3]));
    b.click("board-panes");
    let shown = |b: &mut Open| b.h.read(|r| r.sources_of_pane(0)).iter().filter_map(|s| s.page).collect::<Vec<_>>();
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
    assert!(b.h.read(|r| r.locked.is_some() && r.boards.window.is_none()));
    b.h.keys("g");
    assert!(b.h.read(|r| r.boards.window.is_none()), "G opened it over the lock");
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
    let conn = crate::db::open(&b.h.read(|r| r.db_path.clone())).unwrap();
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
    b.h.update(|r, cx| r.dropped(std::slice::from_ref(&secret), None, cx));
    assert!(b.h.wait_for(|r| r.lib.find(&secret.join("s.png")).filter(|_| !r.indexing)).is_some());
    b.h.keys("ctrl-shift-n");
    b.h.update(|r, cx| r.put_on_board(vec![Source { path: secret.join("s.png"), page: None }], None, cx));
    b.settle();
    assert_eq!(b.items(), usual);
}

/// Each board has its own pictures. A deleted one can be brought back.
#[gpui::test]
fn boards_are_switched_deleted_and_brought_back(cx: &mut TestAppContext) {
    let mut b = open(cx);
    b.put(&["trip/img_0.jpg"]);
    let first = b.h.read(|r| r.boards.current().unwrap());
    b.click("board-name");
    b.click("board-new");
    assert!(b.items().is_empty());
    b.put(&["trip/img_1.jpg", "trip/img_2.jpg"]);
    b.h.update(|r, cx| r.rename_board("  Owls ", cx));
    b.h.update(|r, cx| r.show_board(first, cx));
    assert!(b.h.wait_for(|r| (r.boards.board.items().len() == 1).then_some(())).is_some());
    let names = |r: &Rosier| r.boards.list.iter().map(|b| b.name.clone()).collect::<Vec<_>>();
    assert_eq!(b.h.read(names), ["Board 1", "Owls"]);
    let owls = b.h.read(|r| r.boards.list[1].id);
    b.h.update(|r, cx| r.show_board(owls, cx));
    assert!(b.h.wait_for(|r| (r.boards.name == "Owls").then_some(())).is_some());
    b.h.update(|r, cx| r.delete_board(cx));
    assert!(b.h.wait_for(|r| (r.boards.name == "Board 1").then_some(())).is_some());
    b.click("board-undelete");
    assert_eq!(b.h.read(|r| (r.boards.name.clone(), r.boards.board.items().len())), ("Owls".to_string(), 2));
}

/// A file that is gone leaves its place, and shows again once it is back. Another
/// file of its name is not shown unasked.
#[gpui::test]
fn a_missing_file_leaves_its_place(cx: &mut TestAppContext) {
    use crate::app::boards::Shows;
    let mut b = open(cx);
    let (file, away) = (b.h._dir.0.join("Out/a.png"), b.h._dir.0.join("away.png"));
    picture(&file, 40, 30, 1);
    b.h.update(|r, cx| r.put_on_board(vec![Source { path: file.clone(), page: None }], None, cx));
    let shows = |r: &Rosier| r.boards.pictures.get(&1).map(|p| p.shows);
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
    let items = b.items();
    std::fs::rename(&file, &away).unwrap();
    let mut b = b.restart(cx);
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Missing)).then_some(())).is_some());
    assert_eq!(b.items(), items);
    picture(&file, 41, 30, 9);
    b.h.update(|r, cx| r.look_for_board_files(cx));
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Another)).then_some(())).is_some());
    std::fs::remove_file(&file).unwrap();
    b.h.update(|r, cx| r.board_file_found(1, &away, cx));
    assert!(b.h.wait_for(|r| (shows(r) == Some(Shows::Picture)).then_some(())).is_some());
    let now = b.items()[0].clone();
    assert_eq!((now.x, now.y, now.w), (items[0].x, items[0].y, items[0].w));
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
                            n.starts_with("board-") && !["board-close", "board-find"].iter().any(|k| n.starts_with(k))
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
                    let path = b.h.read(|r| r.lib.sources[0].path.join(format!("trip/img_{k}.jpg")));
                    b.h.update(|r, cx| r.put_on_board(vec![Source { path, page: None }], None, cx));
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
            assert!(b.h.read(|r| r.boards.picked.iter().all(|id| ids.contains(id))), "{done:?}");
        }
        b.keys("escape");
        b.keys("escape");
        // As the file says it now.
        let saved = b.h.read(|r| r.saved());
        let deadline = Instant::now() + Duration::from_secs(20);
        while saved.try_recv().is_err() {
            assert!(Instant::now() < deadline, "it is never saved");
            b.settle();
        }
        let conn = crate::db::open(&b.h.read(|r| r.db_path.clone())).unwrap();
        let id = b.h.read(|r| r.boards.current().unwrap());
        let kept = crate::db::boards::load(&conn, id).unwrap().unwrap();
        assert_eq!(kept.items(), b.items(), "{done:?}");
        let (end, view) = (b.items(), b.h.read(|r| r.boards.board.view));
        let mut b = b.restart(cx);
        assert_eq!((b.items(), b.h.read(|r| r.boards.board.view)), (end, view), "{done:?}");
    }
}
