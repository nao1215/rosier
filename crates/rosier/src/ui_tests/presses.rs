//! A press on what floats over something stays there, whichever it is. Each was
//! put right on its own twice before, and these press all that floats.

use std::collections::BTreeSet;

use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point};

use super::pointer::over_pane;
use super::*;
use crate::ui::{drawn_bounds, floating};

fn down(h: &mut Harness, button: MouseButton, at: Point<Pixels>, click_count: usize) {
    let modifiers = Modifiers::none();
    h.cx.simulate_event(MouseDownEvent { button, position: at, modifiers, click_count, first_mouse: false });
}

fn up(h: &mut Harness, button: MouseButton, at: Point<Pixels>, click_count: usize) {
    h.cx.simulate_event(MouseUpEvent { button, position: at, modifiers: Modifiers::none(), click_count });
}

/// What a press on a pane or on the library changes.
#[derive(Debug, PartialEq)]
struct Under {
    screen: Screen,
    focused: usize,
    held: Vec<bool>,
    shown: Vec<Option<EntryIx>>,
    magnified: bool,
    selected: Option<EntryIx>,
    scope: Scope,
}

fn under(h: &mut Harness) -> Under {
    h.read(|r| Under {
        screen: r.nav.screen(),
        focused: r.viewer.panes.focused(),
        held: r.viewer.panes.iter().map(|p| p.view.drag.is_some()).collect(),
        shown: r.viewer.panes.iter().map(|p| p.current()).collect(),
        magnified: r.viewer.magnifier.loupe().is_some(),
        selected: r.browser.tiles.selected(),
        scope: r.browser.listing().scope.clone(),
    })
}

/// Presses both buttons all over everything that floats once `show` brought
/// it up, letting go elsewhere so that nothing is clicked. Nothing under it
/// may change. Returns what it pressed.
fn press_all_that_floats(h: &mut Harness, during: &str, show: impl Fn(&mut Harness)) -> BTreeSet<String> {
    let there = |name: &str| floating().into_iter().find(|(n, _)| n == name).map(|(_, bounds)| bounds);
    show(h);
    let window = h.cx.update(|window, _| window.viewport_size());
    let elsewhere = point(px(4.0), window.height - px(4.0));
    let before = under(h);
    let mut pressed = BTreeSet::new();
    // A tile's own buttons lie on no menu or pane.
    for (name, _) in floating().into_iter().filter(|(name, _)| !name.starts_with("tile-")) {
        for k in 0..24 {
            // The bars go away by themselves after a while.
            if there(&name).is_none() {
                show(h);
            }
            let Some(bounds) = there(&name) else { break };
            let part = |k: usize, n: usize, from: Pixels, len: Pixels| {
                from + px(3.0) + (len - px(6.0)) * (k as f32 / (n - 1) as f32)
            };
            let at = point(
                part(k % 8, 8, bounds.left(), bounds.size.width),
                part(k / 8, 3, bounds.top(), bounds.size.height),
            );
            if at.x < px(0.0) || at.y < px(0.0) || at.x >= window.width || at.y >= window.height {
                continue;
            }
            for button in [MouseButton::Left, MouseButton::Right] {
                if there(&name) != Some(bounds) {
                    show(h);
                }
                if there(&name) != Some(bounds) {
                    continue;
                }
                down(h, button, at, 1);
                let now = under(h);
                up(h, button, elsewhere, 1);
                assert_eq!(now, before, "{during}: {button:?} at {at:?} on {name}, {bounds:?}");
                pressed.insert(name.clone());
            }
        }
    }
    pressed
}

/// Opens `n` panes of pictures zoomed in, so a press on one would pan it.
fn zoomed_panes(h: &mut Harness, n: usize) {
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_split(n, cx));
    let shown = h.read(|r| r.browser.tiles.shown().to_vec());
    for ix in 0..n {
        h.update(|r, cx| r.play_in_pane(ix, shown[ix + 1], cx));
        assert!(h.wait_frame(ix));
    }
    h.update(|r, cx| {
        for p in r.viewer.panes.iter_mut() {
            p.state_mut().view.zoom = 6.0;
        }
        cx.notify();
    });
    h.settle();
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.can_pan())), "a press would pan");
}

/// Opens something over pane `ix`.
type Open = fn(&mut Rosier, EntryIx);
const OPEN: [(&str, Open); 7] = [
    ("the bars", |_, _| {}),
    ("the details", |r, _| r.viewer.details.set_show_info(true)),
    ("private mode", |r, _| r.record.private_mut().go_private(&Scope::All)),
    ("the layouts", |r, _| r.viewer.controls.layouts = true),
    ("the fit menu", |r, ix| r.viewer.controls.open_menu(ix.row(), PaneMenu::Fit)),
    ("the book menu", |r, ix| r.viewer.controls.open_menu(ix.row(), PaneMenu::Book)),
    ("the more menu", |r, ix| r.viewer.controls.open_menu(ix.row(), PaneMenu::More)),
];

#[gpui::test]
fn a_press_on_what_floats_over_the_panes_stays_there(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let mut pressed = BTreeSet::new();
    for n in [1, 4] {
        h.keys("escape escape escape");
        h.update(|r, cx| r.screens().browse(None, cx));
        zoomed_panes(&mut h, n);
        for ix in 0..n {
            for (what, open) in OPEN {
                pressed.extend(press_all_that_floats(&mut h, &format!("{what}, pane {ix} of {n}"), |h| {
                    h.update(|r, cx| {
                        r.overlays().close_menus();
                        r.viewer.details.set_show_info(false);
                        r.record.private_mut().leave_private();
                        r.viewer.set_focus(&mut r.tagging, &mut r.window, ix);
                        cx.notify();
                    });
                    over_pane(h, ix);
                    h.update(|r, cx| {
                        open(r, nr(ix));
                        cx.notify();
                    });
                    h.settle();
                }));
            }
        }
    }
    for name in ["top-bar", "details-bar", "private-bar", "pill", "filmstrip", "info-panel", "layout-menu", "fit-menu"]
    {
        assert!(pressed.contains(name), "{name} is not among {pressed:?}");
    }
}

/// A press stays on what floats over a book or a video. A book has a ribbon and
/// a menu of its own, and a video a volume.
#[gpui::test]
fn a_press_on_what_floats_over_a_book_or_a_video_stays_there(cx: &mut TestAppContext) {
    let dir = TempDir::new("floats");
    let src = library(&dir.0);
    comic(&src.join("a.cbz"), (0..4u8).map(|k| png(60, 90, k * 40)));
    let films = src.join("films");
    std::fs::create_dir_all(&films).unwrap();
    for (from, to) in [("tests/fixtures/tracks.mkv", "a.mkv"), ("tests/fixtures/clip.webm", "b.webm")] {
        std::fs::copy(rosier_media::test_dir::from_root(from), films.join(to)).unwrap();
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // As the library has it: macOS and Windows write temporary paths another way.
    let src = h.read(|r| r.lib.sources()[0].path.clone());
    let open = |h: &mut Harness, name: &str| {
        let i = h.wait_for(|r| r.lib.find(&src.join(name))).expect("in the library");
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        assert!(h.wait_frame(0));
        over_pane(h, 0);
    };
    open(&mut h, "a.cbz");
    let mut pressed = press_all_that_floats(&mut h, "a book", |h| over_pane(h, 0));
    assert!(pressed.contains("ribbon"), "{pressed:?}");
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: videos skipped");
        return;
    }
    open(&mut h, "films/a.mkv");
    let menus: [fn(&mut Rosier); 3] = [
        |r| r.viewer.controls.set_volume(Some(0)),
        |r| r.viewer.controls.open_menu(0, PaneMenu::Speed),
        |r| r.viewer.controls.open_menu(0, PaneMenu::Tracks),
    ];
    for open in menus {
        pressed.extend(press_all_that_floats(&mut h, "a video", |h| {
            h.update(|r, _| {
                r.overlays().close_menus();
                r.viewer.controls.set_volume(None);
            });
            over_pane(h, 0);
            h.update(|r, cx| {
                open(r);
                cx.notify();
            });
            h.settle();
        }));
    }
    for name in ["volume", "speed-menu", "track-menu"] {
        assert!(pressed.contains(name), "{name} is not among {pressed:?}");
    }

    // The wheel beside the seek bar went on to the next file.
    h.update(|r, cx| {
        r.overlays().close_menus();
        r.viewer.controls.set_volume(None);
        cx.notify();
    });
    over_pane(&mut h, 0);
    let pill = floating().into_iter().find(|(name, _)| name == "pill").expect("the bar").1;
    let before = h.read(|r| r.viewer.panes[0].current());
    for k in 0..12 {
        let at = point(pill.left() + px(6.0) + (pill.size.width - px(12.0)) * (k as f32 / 11.0), pill.center().y);
        wheel(&mut h, at, -1.0, Modifiers::none());
        assert_eq!(h.read(|r| r.viewer.panes[0].current()), before, "the wheel at {at:?}");
    }
}

/// A press on or beside a menu of the library leaves the tiles alone. One
/// beside a menu only closes it, where it opened the tile there too.
#[gpui::test]
fn a_press_on_or_beside_a_menu_of_the_library_leaves_the_tiles(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_color_menu(&mut h);
    press_all_that_floats(&mut h, "the library", |h| h.settle());
    assert!(h.read(|r| r.menu_open()), "a press on it keeps it open");
    let before = under(&mut h);
    let tile = h.read(|r| point(px(r.browser.sidebar().shown_width + 90.0), px(r.window.titlebar_h() + 150.0)));
    press(&mut h, tile, 1);
    assert_eq!((under(&mut h), h.read(|r| r.menu_open())), (before, false));
    // Nor does the wheel with Ctrl over a menu resize them.
    open_color_menu(&mut h);
    let (_, menu) = floating().into_iter().find(|(name, _)| name == "folder-menu").expect("the menu");
    let over_tiles = point(menu.right() - px(8.0), menu.bottom() - px(8.0));
    let size = h.read(|r| (r.browser.grid.tile_size(), r.browser.sidebar().shown_width));
    assert!(over_tiles.x > px(size.1), "the colors lie over the tiles");
    h.cx.simulate_mouse_move(over_tiles, None, Modifiers::none());
    wheel(&mut h, over_tiles, 2.0, shortcut_mods());
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), size.0);
    h.keys("escape");
    // With no menu the same press opens a file.
    let tile = h.read(|r| point(px(r.browser.sidebar().shown_width + 90.0), px(r.window.titlebar_h() + 150.0)));
    press(&mut h, tile, 1);
    assert_eq!(h.read(|r| r.nav.screen()), Screen::Split);
}

/// The second press of a double click does not fall on what the first one
/// brought up under the pointer.
#[gpui::test]
fn the_second_press_of_a_double_click_is_not_for_what_came_up(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let full = |h: &mut Harness| h.cx.update(|window, _| window.is_fullscreen());
    let twice = |h: &mut Harness, at: Point<Pixels>| {
        press(h, at, 1);
        press(h, at, 2);
    };
    // A tile: it opens, and the pane that came up is not made full screen.
    let tile = h.read(|r| point(px(r.browser.sidebar().shown_width + 300.0), px(r.window.titlebar_h() + 150.0)));
    twice(&mut h, tile);
    assert_eq!(h.read(|r| r.nav.screen()), Screen::Split);
    assert!(!full(&mut h), "the tile's double click");
    assert!(h.wait_frame(0));

    // "Choose from library": it opens, and no tile of it.
    h.update(|r, cx| {
        r.viewer.recent.set_row(None);
        r.set_split(2, cx);
    });
    h.settle();
    let empty = h.read(|r| r.viewer.panes.iter().position(|p| p.source.is_none())).expect("an empty pane");
    if let Some(pick) = drawn_bounds(&format!("pane-pick-{empty}")) {
        twice(&mut h, pick.center());
        assert_eq!(h.read(|r| r.nav.screen()), Screen::Browse);
        assert!(h.read(|r| r.viewer.panes[empty].source.is_none()), "no tile was opened");
        h.keys("escape");
    }

    // A row of a menu: the pane under the menu is not made full screen.
    h.update(|r, cx| {
        r.set_split(1, cx);
        {
            let unlocked = r.shell.lock.unlocked();
            r.screens().go_split(unlocked, cx);
        };
    });
    over_pane(&mut h, 0);
    h.update(|r, cx| {
        r.viewer.controls.layouts = true;
        cx.notify();
    });
    h.settle();
    let menu = floating().into_iter().find(|(name, _)| name == "layout-menu").expect("the layouts").1;
    twice(&mut h, menu.center());
    assert!(h.read(|r| r.viewer.panes.len() > 1), "the row was clicked");
    assert!(!full(&mut h), "the row's double click");

    // The same with the menu of a pane, which a click on its row closes.
    h.update(|r, cx| {
        r.set_split(1, cx);
        r.viewer.controls.open_menu(0, PaneMenu::Fit);
        cx.notify();
    });
    h.settle();
    let row = drawn_bounds(&format!("fit-0-{}", crate::pane::Fit::Cover.key())).expect("a row of the fit menu");
    twice(&mut h, row.center());
    assert_eq!(h.read(|r| (r.viewer.controls.menu(), r.viewer.panes[0].view.fit)), (None, crate::pane::Fit::Cover));
    assert!(!full(&mut h), "the double click on a row of the fit menu");

    // A double click on a picture still does.
    h.settle();
    let (rect, top) = h.read(|r| (r.viewer.panes[0].view.rect, r.window.titlebar_h()));
    twice(&mut h, point(px(rect.0 + 60.0), px(top + rect.1 + rect.3 / 2.0)));
    assert!(full(&mut h), "a picture's double click");
}

/// The keys leave the search box with a press on anything else, also on what
/// keeps its presses, such as the scrollbar or a tile's heart.
#[gpui::test]
fn a_press_anywhere_takes_the_keys_from_the_search_box(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let has_keys = |h: &mut Harness| {
        let search = h.read(|r| r.browser.search.input().clone());
        h.cx.update(|window, cx| search.read(cx).is_focused(window))
    };
    let i = h.read(|r| r.browser.tiles.shown()[0]);
    h.cx.simulate_mouse_move(drawn_bounds(&format!("tile-{i}")).unwrap().center(), None, Modifiers::none());
    h.settle();
    let heart = floating().into_iter().find(|(name, _)| name.starts_with("tile-fav")).expect("a heart").1;
    let bar = h.read(|r| point(px(r.browser.sidebar().shown_width + 90.0), px(r.window.titlebar_h() + 150.0)));
    for at in [heart.center(), bar] {
        h.keys("ctrl-f");
        assert!(has_keys(&mut h));
        down(&mut h, MouseButton::Left, at, 1);
        up(&mut h, MouseButton::Left, point(px(-20.0), px(-20.0)), 1);
        assert!(!has_keys(&mut h), "a press at {at:?}");
    }
}

/// The layouts open under the pointer in passing. The keys go on working,
/// and the menu does not stay behind on another screen.
#[gpui::test]
fn the_layouts_leave_the_keys_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.viewer.panes[0].current());
    h.update(|r, cx| {
        r.viewer.controls.layouts = true;
        cx.notify();
    });
    h.settle();
    h.keys("right");
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), before, "the arrows step");
    h.update(|r, cx| {
        r.viewer.controls.layouts = true;
        r.screens().browse(None, cx);
    });
    h.settle();
    assert!(!h.read(|r| r.viewer.controls.layouts));
    // The key shown in the fit menu works with the menu open.
    h.update(|r, cx| {
        let unlocked = r.shell.lock.unlocked();
        r.screens().go_split(unlocked, cx);
    });
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, PaneMenu::Fit);
        cx.notify();
    });
    let zoom = h.read(|r| r.viewer.panes[0].view.zoom);
    let i = h.read(|r| r.viewer.panes[0].current()).unwrap();
    h.update(|r, cx| r.marker().set_rating(On::test(), i, 3, cx));
    h.keys("ctrl-0");
    assert_eq!(h.read(|r| (r.lib.rating(i), r.viewer.panes[0].view.zoom)), (3, zoom), "only 0 itself");
    h.keys("0");
    assert_ne!(h.read(|r| r.viewer.panes[0].view.zoom), zoom, "0 is in the menu");
}
