//! What is asked for while something else is still under way, or has just changed.

use super::*;
use crate::entries::nr;

const COLUMN: rosier_media::book::Layout =
    rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };

/// Holds what `name` reads until the sender is used or dropped.
fn hold(name: &'static str) -> async_channel::Sender<()> {
    let (open, gate) = async_channel::bounded(1);
    probe::close_gate(name, gate);
    open
}

fn target(h: &mut Harness, ix: usize) -> Option<EntryIx> {
    h.read(|r| r.viewer.panes.pages(&r.base.lib, ix).and_then(|p| p.mark_target()))
}

fn files_of(h: &mut Harness, ix: usize) -> Vec<String> {
    let items = h.read(|r| r.viewer.panes[ix].items.clone());
    items.into_iter().map(|i| h.name(Some(i))).collect()
}

/// `n` pictures named p1.png on, `w` by `h` pixels, as a library.
fn pictures(cx: &mut TestAppContext, tag: &str, n: u8, (w, h): (u32, u32)) -> (Harness, PathBuf) {
    let dir = TempDir::new(tag);
    let src = dir.0.join("Pictures");
    for k in 1..=n {
        picture(&src.join(format!("p{k}.png")), w, h, k.wrapping_mul(20));
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    (h, src)
}

fn open_file(h: &mut Harness, ix: usize, path: &Path) {
    let i = h.read(|r| r.base.lib.find(path)).unwrap();
    h.update(|r, cx| r.play_in_pane(ix, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[ix].on_screen().then_some(())).is_some(), "{} in {ix}", path.display());
}

/// While the question whether to take out a folder is up, another rosier takes it out and adds
/// it again. Enter leaves that alone, as its files may have new stars.
#[gpui::test]
fn the_question_about_a_folder_is_not_about_it_when_added_again(cx: &mut TestAppContext) {
    for again in [true, false] {
        let mut h = Harness::open(cx, true);
        assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
        let id = h.read(|r| r.base.lib.sources()[0].id);
        let asked = h.read(|r| r.base.lib.sources()[0].clone());
        h.update(|r, _| r.shell.ask_to_remove(asked.clone()));
        let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
        crate::db::remove_source(&conn, id).unwrap();
        if again {
            crate::db::add_source(&conn, &asked.path).unwrap();
        }
        h.update(|r, cx| r.load_library(Vec::new(), cx));
        assert!(
            h.wait_for(|r| { (r.base.lib.source(id).is_none() && !r.base.ingest.is_reading()).then_some(()) })
                .is_some()
        );
        assert!(!h.read(|r| r.shell.asks_to_remove()), "still asks, though that folder is gone");
        h.keys("enter");
        h.settle();
        assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
        assert_eq!(crate::db::sources(&conn).unwrap().len(), usize::from(again));
        // Nor when a row drawn before that asks about it again.
        h.update(|r, _| r.shell.ask_to_remove(asked));
        h.update(|r, cx| r.confirm_remove_source(cx));
        h.settle();
        assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some());
        assert_eq!(crate::db::sources(&conn).unwrap().len(), usize::from(again));
    }
}

/// D right after a jump in a column marks nothing, as the page jumped to is still read.
#[gpui::test]
fn d_marks_no_page_of_a_column_before_it_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("long.cbz"));
    comic(&path, std::iter::repeat_n(png(60, 90, 90), 60));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).is_some());
    open_file(&mut h, 0, &path);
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (!r.viewer.panes[0].reading.column.pages.is_empty()).then_some(())).is_some());
    let marked = |r: &Rosier| r.base.lib.bookmarks().get(&path).map_or(0, |m| m.len());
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
            .go_to_page(50, cx);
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
            .toggle_bookmark(cx);
    });
    assert_eq!(h.read(marked), 0, "not seen yet");
    let shows = |r: &Rosier| {
        let page = r.viewer.panes.pages(&r.base.lib, 0)?.column().entry(50)?;
        r.viewer.panes[0].reading.column.pages.iter().any(|p| p.path == page.path).then_some(())
    };
    assert!(h.wait_for(shows).is_some());
    h.keys("d");
    assert_eq!(h.read(marked), 1);
}

/// Shift+G while the next picture is read puts the one on screen on the board.
#[gpui::test]
fn the_picture_on_screen_goes_on_the_board_while_the_next_is_read(cx: &mut TestAppContext) {
    let (mut h, src) = pictures(cx, "board-early", 6, (40, 30));
    open_file(&mut h, 0, &src.join("p1.png"));
    let open = hold("picture");
    let far = h.read(|r| r.base.lib.find(&src.join("p6.png"))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, far, cx));
    let on_board =
        |r: &Rosier| r.viewer.sources_of_pane(&r.base.lib, 0).into_iter().map(|s| s.path).collect::<Vec<_>>();
    assert!(!h.read(|r| r.viewer.panes[0].on_screen()), "the case this is about");
    assert_eq!(h.read(on_board), [src.join("p1.png")]);
    drop(open);
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(h.read(on_board), [src.join("p6.png")]);
}

/// Shift+G right after a jump in a book puts none of the pages on the board that are read still.
#[gpui::test]
fn pages_not_seen_yet_do_not_go_on_the_board(cx: &mut TestAppContext) {
    for layout in [COLUMN, rosier_media::book::Layout { spread: true, vertical: false, ..COLUMN }] {
        let mut h = Harness::open(cx, true);
        let path = h.read(|r| r.base.lib.sources()[0].path.join("long.cbz"));
        comic(&path, std::iter::repeat_n(png(60, 90, 90), 60));
        h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        assert!(h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).is_some());
        open_file(&mut h, 0, &path);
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
                .set_layout(Some(layout), cx);
        });
        let pages = |r: &Rosier| -> Vec<usize> {
            r.viewer.sources_of_pane(&r.base.lib, 0).into_iter().filter_map(|s| s.page).collect()
        };
        assert!(h.wait_for(|r| (!pages(r).is_empty()).then_some(())).is_some());
        let early = h.update(|r, cx| {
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
                .go_to_page(50, cx);
            pages(r)
        });
        assert!(early.is_empty(), "{early:?}");
        assert!(h.wait_for(|r| pages(r).contains(&50).then_some(())).is_some());
    }
}

/// Stars go to no picture that cannot be read, in a column of pairs as side by side.
#[gpui::test]
fn a_picture_that_cannot_be_read_takes_no_stars_in_a_column(cx: &mut TestAppContext) {
    for rtl in [false, true] {
        let dir = TempDir::new("broken-column");
        let src = dir.0.join("Pictures");
        for k in 2..=4u8 {
            picture(&src.join(format!("0{k}.png")), 60, 90, k);
        }
        std::fs::write(src.join("01.png"), b"not a picture").unwrap();
        let mut h = Harness::open_in(cx, dir, vec![src.join("02.png")]);
        assert!(h.wait_frame(0));
        let two = rosier_media::book::Layout { spread: true, rtl, vertical: true, cover: false };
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
        let read = |r: &Rosier| {
            let column = &r.viewer.panes[0].reading.column;
            (column.failed.len() == 1 && column.loading.is_empty() && !column.pages.is_empty()).then_some(())
        };
        assert!(h.wait_for(read).is_some());
        assert_eq!(h.read(|r| r.viewer.panes[0].pos), 0);
        assert_eq!(target(&mut h, 0), None);
        h.keys("ctrl-5");
        assert!(h.read(|r| r.base.lib.entries().numbers().all(|i| r.base.lib.rating(i) == 0)));
    }
}

/// A picture hidden in one pane moves the pairs of a column in another. What it shows on top is
/// what it says it is on.
#[gpui::test]
fn a_column_stays_on_its_pairs_when_a_picture_before_is_hidden(cx: &mut TestAppContext) {
    let (mut h, src) = pictures(cx, "column-pairs", 4, (60, 90));
    h.keys("2");
    open_file(&mut h, 0, &src.join("p1.png"));
    open_file(&mut h, 1, &src.join("p3.png"));
    let two = rosier_media::book::Layout { spread: true, ..COLUMN };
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
            .set_layout(Some(two), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[1].reading.column.pages.len() == 4).then_some(())).is_some());
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete");
    let same = |h: &mut Harness| {
        let (said, drawn) = h.read(|r| {
            let pages = r.viewer.panes.pages(&r.base.lib, 1).unwrap();
            let said: Vec<usize> = pages.shown().into_iter().collect();
            (said, pages.column().pages().unwrap().1.first().unwrap().1)
        });
        assert_eq!(said.first(), Some(&drawn), "{said:?}");
    };
    same(&mut h);
    h.keys("secondary-z");
    same(&mut h);
}

/// A file hidden with Delete comes back behind the one it was behind, though the one before that
/// is gone meanwhile.
#[gpui::test]
fn a_hidden_file_comes_back_in_its_place_after_one_is_gone(cx: &mut TestAppContext) {
    let (mut h, src) = pictures(cx, "hidden-gone", 5, (20, 20));
    open_file(&mut h, 0, &src.join("p3.png"));
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    h.keys("delete");
    assert_eq!(files_of(&mut h, 0), ["p1.png", "p2.png", "p4.png", "p5.png"]);
    h.update(|r, cx| remove_from_library(r, &src.join("p1.png"), cx));
    assert_eq!(files_of(&mut h, 0), ["p2.png", "p4.png", "p5.png"]);
    h.keys("secondary-z");
    assert_eq!(files_of(&mut h, 0), ["p2.png", "p3.png", "p4.png", "p5.png"]);
}

/// A tall picture opened after a video comes back at the place it was scrolled to.
#[gpui::test]
fn a_column_after_a_video_comes_back_where_it_was(cx: &mut TestAppContext) {
    let Some((mut h, film)) = super::video::a_long_video(cx, "a.webm") else { return };
    let dir = film.with_file_name("tall");
    for k in 0..4u8 {
        picture(&dir.join(format!("p{k}.png")), 60, 900, k * 40);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let second = dir.join("p1.png");
    assert!(h.wait_for(|r| r.base.lib.find(&second).filter(|_| !r.base.ingest.is_reading())).is_some());
    open_file(&mut h, 0, &second);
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
            .set_layout(Some(COLUMN), cx);
    });
    assert!(h.wait_for(|r| (r.viewer.panes[0].reading.column.pages.len() >= 3).then_some(())).is_some());
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .scroll(300.0, cx)
    });
    let at = |r: &Rosier| (r.viewer.panes[0].current(), r.viewer.panes[0].reading.column.scroll);
    let was = h.read(at);
    assert!(was.1 > 100.0, "{was:?}");
    h.keys("delete");
    assert_ne!(h.read(at).0, was.0, "hidden");
    h.keys("secondary-z");
    assert_eq!(h.read(at), was);
}

/// Shift+G in the library first comes to a tile in view, as F and Enter do.
#[gpui::test]
fn shift_g_puts_no_tile_out_of_view_on_the_board(cx: &mut TestAppContext) {
    let (mut h, _) = pictures(cx, "board-unseen", 40, (40, 30));
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    h.update(|r, _| r.browser.grid.resize_tiles(10.0, 0.0, 0.0));
    h.settle();
    h.keys("home");
    let first = h.read(|r| r.browser.tiles.selected()).unwrap();
    for _ in 0..20 {
        wheel(&mut h, point(px(600.0), px(300.0)), -3.0, Modifiers::none());
    }
    let in_view = h.read(|r| r.base.pictures.grid().visible.clone());
    assert!(!in_view.contains(&first), "scrolled away from the selection");
    h.keys("shift-g");
    let now = h.read(|r| r.browser.tiles.selected()).unwrap();
    assert!(in_view.contains(&now), "{now} not among {in_view:?}");
    assert!(!h.read(|r| r.boards.stand.is_open()), "nothing was put there");
}

/// The edge of the sidebar and of the board go to where the pointer let go, though no move
/// there was told.
#[gpui::test]
fn an_edge_ends_where_it_was_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let none = Modifiers::none();
    let drag = |h: &mut Harness, (x, y): (f32, f32), by: f32| {
        h.cx.simulate_mouse_move(point(px(x), px(y)), None, none);
        h.settle();
        h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, none);
        h.settle();
        h.cx.simulate_mouse_up(point(px(x + by), px(y)), gpui::MouseButton::Left, none);
        h.settle();
    };
    drag(&mut h, (crate::theme::GUTTER + crate::theme::SIDEBAR_W + 6.0, 300.0), 40.0);
    assert_eq!(h.read(|r| r.browser.sidebar().width), crate::theme::SIDEBAR_W + 40.0);
    h.cx.simulate_resize(gpui::size(px(1600.0), px(900.0)));
    h.update(|r, cx| r.board_place().bring(On::test(), cx));
    assert!(h.wait_for(|r| r.boards.stand.is_beside_library().then_some(())).is_some());
    h.settle();
    let was = h.read(|r| r.boards.dock_shown());
    drag(&mut h, (1600.0 - was, 300.0), 60.0);
    assert_eq!(h.read(|r| r.boards.dock_shown()), was - 60.0);
}

/// The item of the row that the keys are on stays the one they are on when another goes away.
#[gpui::test]
fn the_row_keeps_what_the_keys_are_on(cx: &mut TestAppContext) {
    let mut h = super::recent::opened_all(cx, "recent-on");
    h.keys("home right right right");
    let on = |r: &Rosier| {
        let row = r.viewer.recent.row();
        let row = row.as_ref()?;
        Some(row.items[row.chosen?].file_name()?.to_string_lossy().into_owned())
    };
    assert_eq!(h.read(on).as_deref(), Some("f7"));
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("f8"));
    let count = h.read(|r| r.base.lib.entries().len());
    let away = h._dir.0.join("away");
    std::fs::rename(&dir, &away).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() < count).then_some(())).is_some());
    assert_eq!(h.read(on).as_deref(), Some("f7"));
    std::fs::rename(&away, &dir).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == count).then_some(())).is_some());
    assert_eq!(h.read(on).as_deref(), Some("f7"));
}

/// Of several photos made favorites at once, one that already is takes its RAW file along too.
#[gpui::test]
fn a_photo_that_is_a_favorite_takes_its_raw_file_along(cx: &mut TestAppContext) {
    let at = "2025:03:01 10:00:00";
    let mut h = super::stacks::taken(cx, &[("a.CR2", at), ("a.JPG", at), ("b.JPG", at)]);
    let favorites = |r: &Rosier| [0, 1, 2].map(|i| r.base.lib.is_favorite(nr(i)));
    h.update(|r, _| {
        r.base.lib.toggle_favorite(nr(1));
    });
    assert_eq!(h.read(favorites), [false, true, false]);
    h.update(|r, cx| r.marker().set_favorites(On::test(), &[nr(1), nr(2)], true, cx));
    assert_eq!(h.read(favorites), [true, true, true]);
}

/// A frame that waited for the one before brings its colors to the bar when it goes up.
#[gpui::test]
fn the_bar_has_the_colors_of_the_frame_that_waited(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let frame = |width, gray| match video_frame(width) {
        rosier_media::video::Msg::Frame { image, .. } => rosier_media::video::Msg::Frame {
            image,
            strip: Some(rosier_media::pixels::Bgra { width: 2, height: 2, pixels: vec![gray; 16] }),
            #[cfg(feature = "devtools")]
            epoch: 0,
        },
        _ => unreachable!(),
    };
    h.update(|r, cx| {
        r.viewer
            .opener_of(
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
            .load(cx);
        let generation = r.viewer.panes[0].generation;
        r.viewer.panes[0].screen.next_frame.was_drawn();
        let color = |r: &Rosier| r.viewer.panes[0].screen.glass_src.as_ref().map(|s| s.pixels[0]);
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            frame(4, 10),
            cx
        ));
        assert!(r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            generation,
            frame(6, 200),
            cx
        ));
        r.viewer.panes[0].screen.next_frame.was_drawn();
        r.viewer.panes.show_waiting_frame(generation, cx);
        assert_eq!(color(r), Some(200));
    });
}

/// A picture for the lock screen that cannot be read says so at once, also when there was none
/// before.
#[gpui::test]
fn the_first_picture_that_cannot_be_read_says_so(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    super::lock::open_privacy(&mut h);
    let ready = |r: &Rosier| (!r.shell.settings()?.lock.loading).then_some(());
    assert!(h.wait_for(ready).is_some());
    let said = std::rc::Rc::new(std::cell::Cell::new(false));
    let heard = said.clone();
    let _listens = h.cx.update(|_, cx| cx.observe(&h.view, move |_, _| heard.set(true)));
    h.update(|r, cx| r.shell.lock.take_picture("/no/such.png".into(), cx));
    for _ in 0..200 {
        h.cx.run_until_parked();
        if h.read(|r| r.shell.settings().unwrap().lock.bad_picture) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(said.get());
}

/// A file chosen for a picture of the board before is not for the one with its number on the board
/// that is up now.
#[gpui::test]
fn a_file_for_another_board_is_left_out(cx: &mut TestAppContext) {
    let mut b = super::board::open(cx);
    b.put(&["trip/img_0.jpg"]);
    let turn = b.h.read(|r| r.boards.turn());
    let id = b.items()[0].id;
    b.h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    b.put(&["trip/img_1.jpg"]);
    assert_eq!(b.items()[0].id, id, "the case this is about");
    let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
    let now = b.h.read(|r| r.boards.turn());
    let open = hold("board file");
    b.h.update(|r, cx| {
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (id, now), &dir.join("img_2.jpg"), cx);
        r.boards.file_found(&r.base.lib, &mut r.base.ingest, &r.base.record, (id, turn), &dir.join("img_3.jpg"), cx);
    });
    drop(open);
    let shows = |r: &Rosier| r.boards.board().items()[0].source.as_ref().map(|s| s.path.clone());
    assert!(b.h.wait_for(|r| (shows(r) == Some(dir.join("img_2.jpg"))).then_some(())).is_some());
}

/// While the database is away, a board renamed here is not another rosier's to change yet.
#[gpui::test]
fn a_board_renamed_is_kept_until_that_is_saved(cx: &mut TestAppContext) {
    let mut b = super::board::open(cx);
    b.h.settle();
    let db = b.h.read(|r| r.base.home.db().to_path_buf());
    let other = crate::db::open(&db).unwrap();
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    b.h.update(|r, cx| r.boards.rename_board(&r.base.record, "Faces", cx));
    assert!(b.h.read(|r| r.boards.owes()));
    let failed = b.h.wait_for(|r| r.base.record.saver().save_error().map(drop));
    assert!(failed.is_some() && b.h.read(|r| r.boards.owes()), "it is tried again");
    other.execute_batch("COMMIT").unwrap();
    b.h.cx.executor().advance_clock(Duration::from_secs(6));
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
}

/// A picture is renamed while its board is on screen, and that board is changed before the scan
/// that found it arrives. Put aside by then, it still has the new name in the database.
#[gpui::test]
fn a_board_put_aside_keeps_the_new_name_of_a_picture(cx: &mut TestAppContext) {
    let mut b = super::board::open(cx);
    b.put(&["trip/img_0.jpg"]);
    let old = b.items()[0].source.as_ref().unwrap().path.clone();
    let new = old.with_file_name("renamed.jpg");
    let first = b.h.read(|r| r.boards.current_listed()).unwrap();
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
    let open = hold("folders");
    std::fs::rename(&old, &new).unwrap();
    b.h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|_| (probe::at_gate("folders").0 == 1).then_some(())).is_some());
    b.put(&["trip/img_1.jpg"]);
    b.h.update(|r, cx| r.boards.new_board(&mut r.base.ingest, &r.base.record, &r.base.home, cx));
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
    drop(open);
    assert!(b.h.wait_for(|r| r.base.lib.find(&new).filter(|_| !r.boards.owes())).is_some());
    let conn = crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let board = crate::db::boards::load(&conn, first).unwrap().unwrap();
    assert_eq!(board.items()[0].source.as_ref().unwrap().path, new);
}

/// Why a video does not play is asked while the rest of it is copied. Then it plays.
#[gpui::test]
fn a_video_copied_to_its_end_plays_though_it_failed_before(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        return eprintln!("libmpv not found: skipped");
    }
    let dir = TempDir::new("meanwhile-copied");
    let src = library(&dir.0);
    let film = src.join("films/film.webm");
    std::fs::create_dir_all(film.parent().unwrap()).unwrap();
    let whole = std::fs::read(super::aside::fixture("screens/replaced/long.webm")).unwrap();
    std::fs::write(&film, &whole[..64]).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let film = film.canonicalize().unwrap();
    let i = h.wait_for(|r| r.base.lib.find(&film).filter(|_| !r.base.ingest.is_reading())).unwrap();
    let open = hold("failure");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|_| (probe::at_gate("failure").0 == 1).then_some(())).is_some());
    std::fs::write(&film, &whole).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let size = whole.len() as u64;
    assert!(h.wait_for(|r| r.base.lib.find(&film).filter(|&i| r.base.lib.entries()[i].size == size)).is_some());
    drop(open);
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].notes.error.is_none()));
}

/// A scan found a book renamed. Before that is shown, another book came under the old name, with a
/// bookmark of its own, and all was read anew. Each keeps its bookmark.
#[gpui::test]
fn a_rename_shown_late_takes_no_bookmark_of_the_next_book(cx: &mut TestAppContext) {
    let dir = TempDir::new("late-rename");
    let src = dir.0.join("Books");
    let book = |path: &Path, n: u8| comic(path, (0..n).map(|k| png(20, 30, k * 9)));
    std::fs::create_dir_all(&src).unwrap();
    book(&src.join("a.cbz"), 4);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let source = h.read(|r| r.base.lib.sources()[0].clone());
    let (a, b) = (source.path.join("a.cbz"), source.path.join("b.cbz"));
    let conn = &mut crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    crate::db::set_bookmark(conn, &a, 1, true).unwrap();
    h.update(|r, cx| r.load_library(Vec::new(), cx));
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some(), "the library is read");
    let shown = hold("folders");
    std::fs::rename(&a, &b).unwrap();
    // Nothing waits for it, as it is held.
    let act = |h: &mut Harness, f: &dyn Fn(&mut Rosier, &mut gpui::Context<Rosier>)| {
        h.cx.update(|_, cx| h.view.update(cx, |r, cx| f(r, cx)));
        h.cx.run_until_parked();
    };
    act(&mut h, &|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let deadline = Instant::now() + Duration::from_secs(20);
    while crate::db::bookmarks(conn).unwrap().contains_key(&a) {
        assert!(Instant::now() < deadline, "not scanned");
        std::thread::sleep(Duration::from_millis(5));
    }
    book(&a, 6);
    crate::db::sync_source(conn, &source).unwrap();
    crate::db::set_bookmark(conn, &a, 3, true).unwrap();
    act(&mut h, &|r, cx| r.load_library(Vec::new(), cx));
    while h.read(|r| r.base.lib.find(&a).is_none() || r.base.lib.find(&b).is_none()) {
        assert!(Instant::now() < deadline, "not read");
        h.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(shown);
    assert!(h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some(), "the held scan is shown");
    let pages = |r: &Rosier, path: &Path| r.base.lib.bookmarks_of(r.base.lib.find(path).unwrap()).cloned();
    assert_eq!(h.read(|r| (pages(r, &a), pages(r, &b))), (Some([3].into()), Some([1].into())));
}

/// A scan found a picture of the board renamed. Before that is shown, another picture came under
/// the old name, and all was read anew. The board follows its picture to the new name.
#[gpui::test]
fn a_rename_shown_late_still_moves_the_picture_on_the_board(cx: &mut TestAppContext) {
    let mut b = super::board::open(cx);
    b.put(&["trip/img_0.jpg"]);
    let old = b.items()[0].source.as_ref().unwrap().path.clone();
    let new = old.with_file_name("renamed.jpg");
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
    let source = b.h.read(|r| r.base.lib.sources()[0].clone());
    let conn = &mut crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let shown = hold("folders");
    std::fs::rename(&old, &new).unwrap();
    let act = |h: &mut Harness, f: &dyn Fn(&mut Rosier, &mut gpui::Context<Rosier>)| {
        h.cx.update(|_, cx| h.view.update(cx, |r, cx| f(r, cx)));
        h.cx.run_until_parked();
    };
    act(&mut b.h, &|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let deadline = Instant::now() + Duration::from_secs(20);
    while !crate::db::present_items(conn).unwrap().iter().any(|e| e.path == new) {
        assert!(Instant::now() < deadline, "not scanned");
        std::thread::sleep(Duration::from_millis(5));
    }
    picture(&old, 30, 20, 9);
    crate::db::sync_source(conn, &source).unwrap();
    act(&mut b.h, &|r, cx| r.load_library(Vec::new(), cx));
    while b.h.read(|r| r.base.lib.find(&old).is_none() || r.base.lib.find(&new).is_none()) {
        assert!(Instant::now() < deadline, "not read");
        b.h.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(shown);
    assert!(b.h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some(), "the held scan is shown");
    assert_eq!(b.items()[0].source.as_ref().map(|s| s.path.clone()), Some(new));
}

/// A scan found a file renamed. Before that is shown, another file came under the old name and was
/// put on the board. That one keeps the old name, and only the renamed one follows.
#[gpui::test]
fn a_file_made_under_an_old_name_keeps_it_on_the_board(cx: &mut TestAppContext) {
    let mut b = super::board::open(cx);
    b.put(&["trip/img_0.jpg"]);
    let first = b.items()[0].source.as_ref().unwrap().path.clone();
    let old = first.with_file_name("img_1.jpg");
    let new = old.with_file_name("renamed.jpg");
    assert!(b.h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some());
    let conn = &mut crate::db::open(&b.h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    let shown = hold("folders");
    std::fs::rename(&old, &new).unwrap();
    b.h.cx.update(|_, cx| {
        b.h.view.update(cx, |r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    while !crate::db::present_items(conn).unwrap().iter().any(|e| e.path == new) {
        assert!(Instant::now() < deadline, "not scanned");
        b.h.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    picture(&old, 30, 20, 9);
    let read = hold("board");
    b.h.update(|r, cx| {
        r.boards.put(
            On::test(),
            &r.base.lib,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.record,
            &r.base.home,
            vec![crate::board::Source { path: old.clone(), page: None }],
            cx,
        );
    });
    assert!(b.h.wait_for(|r| (r.boards.work.came_so_far() == 1).then_some(())).is_some(), "the new file is read");
    drop(shown);
    assert!(b.h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(())).is_some(), "the held scan is shown");
    drop(read);
    assert!(b.h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
    let paths: Vec<_> = b.items().iter().filter_map(|i| i.source.as_ref().map(|s| s.path.clone())).collect();
    assert_eq!(paths, [first, old]);
}

/// Marks given while the library is read are held for that read. Once it ends, those saved go.
#[gpui::test]
fn marks_saved_during_a_read_go_when_it_ends(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, _| {
        r.base.ingest.begin_read();
        let id = r.base.lib.entries().iter().next().unwrap().id;
        let marked = r.base.lib.as_marked(crate::library::Mark::Rating(id, 3));
        r.base.keep([marked]);
    });
    h.settle();
    let done = h.update(|r, _| r.base.record.saver().saved());
    h.settle();
    assert_eq!(done.try_recv(), Ok(true));
    assert_eq!(h.update(|r, _| r.base.record.given().held()), 1, "the read under way needs it");
    h.update(|r, _| r.base.end_read());
    assert_eq!(h.update(|r, _| r.base.record.given().held()), 0);
}
