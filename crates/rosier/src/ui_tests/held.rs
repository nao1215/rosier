//! Keys, buttons and sliders held down, and a touchpad's many small moves.

use super::*;
use crate::ui::drawn_bounds;

fn down(h: &mut Harness, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
    h.settle();
}

fn up(h: &mut Harness, key: &'static str) {
    h.cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
    h.settle();
}

fn touch(h: &mut Harness, at: gpui::Point<gpui::Pixels>, pixels: f32, modifiers: Modifiers) {
    h.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(pixels))),
        modifiers,
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    h.settle();
}

/// The middle of pane `ix` in the window.
fn middle_of(h: &mut Harness, ix: usize) -> gpui::Point<gpui::Pixels> {
    let ((x, y, w, ph), top) = h.read(|r| (r.viewer.panes[ix].view.rect, r.base.window.titlebar_h()));
    point(px(x + w / 2.0), px(top + y + ph / 2.0))
}

/// Has the key held come again at once, however slow the machine is.
fn again(h: &mut Harness, key: &'static str) {
    // Not `Harness::update`, which waits for what is under way.
    h.cx.update(|_, cx| h.view.update(cx, |r, _| r.base.input.key_down_mut().unwrap().1 = Instant::now()));
    down(h, key);
}

/// X11 tells a key that repeats as one pressed again. Held, Delete hides one file all the
/// same, and Q locks and does not unlock.
#[gpui::test]
fn a_key_held_on_x11_acts_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
    up(&mut h, "enter");
    let hidden =
        |h: &mut Harness| h.read(|r| r.base.lib.entries().numbers().filter(|&i| r.base.lib.is_hidden(i)).count());
    down(&mut h, "delete");
    for _ in 0..3 {
        assert!(h.wait_for(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())).is_some());
        again(&mut h, "delete");
    }
    assert_eq!(hidden(&mut h), 1);
    // Pressed again it hides another.
    up(&mut h, "delete");
    down(&mut h, "delete");
    assert_eq!(hidden(&mut h), 2);
    up(&mut h, "delete");
    down(&mut h, "q");
    for _ in 0..3 {
        assert!(h.read(|r| r.shell.lock.covers()));
        again(&mut h, "q");
    }
    assert!(h.read(|r| r.shell.lock.covers()));
    up(&mut h, "q");
    down(&mut h, "q");
    assert!(h.read(|r| !r.shell.lock.covers()));
}

/// A key whose way up was not heard (the window lost the keys) is pressed anew after a while.
#[gpui::test]
fn a_key_not_heard_to_go_up_works_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    up(&mut h, "enter");
    down(&mut h, "g");
    assert!(h.read(|r| r.boards.stand.is_open()));
    down(&mut h, "g");
    assert!(h.read(|r| r.boards.stand.is_open()), "held, it does not close");
    h.update(|r, _| r.base.input.key_down_mut().unwrap().1 -= Duration::from_secs(1));
    down(&mut h, "g");
    assert!(!h.read(|r| r.boards.stand.is_open()));
}

/// A key the board beside the library leaves to its window is one press, not one that
/// repeats. With the sidebar out of the way, Tab does not give it the keys.
#[gpui::test]
fn a_key_goes_through_the_docked_board_once(cx: &mut TestAppContext) {
    let mut h = super::board::docked(cx);
    h.cx.simulate_click(super::board::on_plane(60.0, 60.0), Modifiers::none());
    h.settle();
    up(&mut h, "enter");
    down(&mut h, "g");
    assert!(!h.read(|r| r.boards.stand.is_open()), "G is heard");
    up(&mut h, "g");
    down(&mut h, "g");
    assert!(h.read(|r| r.boards.stand.is_open()));
    h.cx.simulate_resize(gpui::size(px(640.0), px(600.0)));
    h.settle();
    h.update(|r, cx| {
        assert!(!r.browser.sidebar.is_drawn());
        r.toggle_side_focus();
        cx.notify();
    });
    assert_eq!(h.read(|r| r.browser.sidebar().cursor.clone()), None);
}

/// Twenty small moves of a touchpad zoom as far as one of twenty times the length, on a
/// picture and on the tiles.
#[gpui::test]
fn a_touchpad_zooms_by_how_far_it_moves(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let grid = drawn_bounds(&format!("tile-{}", h.read(|r| r.browser.tiles.shown()[0]))).unwrap().center();
    h.cx.simulate_mouse_move(grid, None, Modifiers::none());
    let was = h.read(|r| r.browser.grid.tile_size());
    let mut sizes = Vec::new();
    for (moves, each) in [(20, 3.0), (1, 60.0)] {
        h.update(|r, _| r.browser.set_tile_size(was));
        (0..moves).for_each(|_| touch(&mut h, grid, each, shortcut_mods()));
        sizes.push(h.read(|r| r.browser.grid.tile_size()));
    }
    assert!(sizes[0] > was && (sizes[0] - sizes[1]).abs() < 1.5, "{was} to {sizes:?}");
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let at = middle_of(&mut h, 0);
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let mut zooms = Vec::new();
    for (moves, each) in [(20, 6.0), (1, 120.0)] {
        h.update(|r, _| r.viewer.panes[0].view_mut().reset());
        (0..moves).for_each(|_| touch(&mut h, at, each, shortcut_mods()));
        zooms.push(h.read(|r| r.viewer.panes[0].view.zoom));
    }
    assert!(zooms[0] > 1.2 && (zooms[0] - zooms[1]).abs() < 0.01, "{zooms:?}");
}

/// What a touchpad moved over one pane does not count for the next.
#[gpui::test]
fn a_touchpads_rest_stays_with_its_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    h.keys("2");
    open_named(&mut h, "img_3.jpg");
    let on = |h: &mut Harness| h.read(|r| [0, 1].map(|ix| r.viewer.panes[ix].current()));
    let was = on(&mut h);
    for (ix, pixels) in [(0, -50.0), (1, -11.0)] {
        let at = middle_of(&mut h, ix);
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        touch(&mut h, at, pixels, Modifiers::none());
    }
    assert_eq!(on(&mut h), was);
    let at = middle_of(&mut h, 1);
    touch(&mut h, at, -49.0, Modifiers::none());
    let now = on(&mut h);
    assert!(now[0] == was[0] && now[1] != was[1]);
}

/// The interval's button is gone with the viewer, and so is the press on it.
#[gpui::test]
fn the_interval_stands_still_once_the_viewer_is_left(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.viewer.controls.hold_interval(0, 1, cx));
    let was = h.read(|r| r.viewer.panes[0].play.interval);
    h.keys("escape");
    h.cx.executor().advance_clock(Duration::from_secs(2));
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes[0].play.interval, r.viewer.controls.interval())), (was, None));
}

/// A seek bar held does not go on to the next video.
#[gpui::test]
fn a_held_seek_bar_is_let_go_by_a_step(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, _| r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(0))));
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.controls.slider()), None);
}

/// A slider goes to where the pointer let go, though no move there was told.
#[gpui::test]
fn a_slider_ends_where_it_was_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let bar = drawn_bounds("tile-size").expect("the size of the tiles");
    let at = |f: f32| point(bar.left() + bar.size.width * f, bar.center().y);
    h.cx.simulate_mouse_move(at(0.5), None, Modifiers::none());
    h.cx.simulate_mouse_down(at(0.5), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_up(at(1.0), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.browser.grid.tile_size(), r.viewer.controls.slider())), (crate::theme::TILE_MAX, None));
}

/// Space in picture in picture starts nothing in an empty pane.
#[gpui::test]
fn space_in_picture_in_picture_leaves_an_empty_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    h.update(|r, cx| {
        assert!(
            !r.viewer
                .hand_of(
                    &mut r.base.lib,
                    &r.base.settings,
                    &mut r.base.record,
                    &r.base.nav,
                    &mut r.base.ingest,
                    &r.base.home,
                    &mut r.base.window,
                    &mut r.base.tagging,
                    &mut r.base.input,
                    r.viewer.panes.focused()
                )
                .key("space", cx)
        );
    });
    assert!(!h.read(|r| r.viewer.panes[1].play.slideshow));
}

/// The fit menu's own shortcuts work while it is open.
#[gpui::test]
fn the_fit_menus_keys_work_in_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_1.jpg");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let path = h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().to_path_buf());
    h.update(|r, _| r.viewer.controls.open_menu(0, PaneMenu::Fit));
    h.keys("ctrl-r");
    assert_eq!(rosier_media::turn::of(&path), 1);
    h.keys("shift-h");
    assert_eq!(rosier_media::turn::of(&path) & rosier_media::turn::MIRROR, rosier_media::turn::MIRROR);
    let on = h.read(|r| r.viewer.panes[0].current());
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), on, "the others stay with the menu");
}

/// With the board beside a library in a small window, tiles are still in reach.
#[gpui::test]
fn a_docked_board_leaves_room_for_the_tiles(cx: &mut TestAppContext) {
    let mut h = super::board::docked(cx);
    for (w, sidebar) in [(640.0, false), (1400.0, true)] {
        h.cx.simulate_resize(gpui::size(px(w), px(600.0)));
        h.settle();
        assert_eq!(h.read(|r| r.browser.sidebar.is_drawn()), sidebar, "{w}");
        let i = h.read(|r| r.browser.tiles.shown()[0]);
        let tile = drawn_bounds(&format!("tile-{i}")).expect("a tile");
        let board = h.read(|r| w - r.boards.dock_shown());
        assert!(tile.size.width > px(60.0) && tile.right() <= px(board), "{w}: {tile:?}");
    }
    assert!(h.read(|r| r.browser.sidebar().visible));
}

/// The only comic of a folder, of one page, keeps its zoom when there is nowhere to go.
#[gpui::test]
fn the_only_page_of_the_only_comic_keeps_its_zoom(cx: &mut TestAppContext) {
    let dir = TempDir::new("one-page");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(&src).unwrap();
    comic(&src.join("one.cbz"), std::iter::once(png(60, 90, 90)));
    let mut h = Harness::open_in(cx, dir, vec![src.join("one.cbz")]);
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].reading.book.is_some() && r.viewer.panes[0].on_screen()).then_some(()))
            .is_some()
    );
    let single = rosier_media::book::Layout { spread: false, rtl: false, vertical: false, cover: true };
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
            .set_layout(Some(single), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h.update(|r, cx| {
        r.viewer
            .sight_of(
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
            .zoom(3.0, (0.0, 0.0), cx);
    });
    h.keys("pagedown");
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 3.0);
}

/// The wheel over the slider of the tiles' size moves it, up for larger tiles, as over any other
/// slider.
#[gpui::test]
fn the_wheel_over_the_tile_size_moves_it(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.settle();
    let at = crate::ui::drawn_bounds("tile-size").unwrap().center();
    let was = h.read(|r| r.browser.grid.tile_size());
    super::wheel(&mut h, at, 1.0, Modifiers::none());
    let larger = h.read(|r| r.browser.grid.tile_size());
    assert!(larger > was, "{was} to {larger}");
    super::wheel(&mut h, at, -1.0, Modifiers::none());
    super::wheel(&mut h, at, -1.0, Modifiers::none());
    assert!(h.read(|r| r.browser.grid.tile_size()) < was);
}

/// Space pages down through the library and Shift+Space back up, as PgDn and PgUp do and as in
/// a web browser. Held, it goes on.
#[gpui::test]
fn space_pages_through_the_library(cx: &mut TestAppContext) {
    let dir = TempDir::new("space");
    let src = dir.0.join("Pictures");
    for i in 0..150u8 {
        picture(&src.join(format!("p{i:03}.png")), 16, 16, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.settle();
    let row = |h: &mut Harness| h.read(|r| r.browser.rows().row_of(r.browser.tiles.selected().unwrap()));
    h.keys("pagedown");
    let page = row(&mut h);
    h.keys("pageup");
    let top = row(&mut h);
    h.keys("space");
    assert_eq!(row(&mut h), page, "a page down");
    h.keys("shift-space");
    assert_eq!(row(&mut h), top, "and back up");
    down(&mut h, "space");
    again(&mut h, "space");
    assert!(row(&mut h) > page, "held, it goes on: {:?}", row(&mut h));
    up(&mut h, "space");
}
