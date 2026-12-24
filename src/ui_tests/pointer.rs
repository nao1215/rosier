//! What the buttons, rows and sliders do when they are clicked and dragged.

use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point};

use super::aside::{at as place, beside_a_film, ticked};
use super::*;
use crate::ui::drawn_bounds;

/// The middle of the button or row called `name`.
fn middle(name: &str) -> Point<Pixels> {
    drawn_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center()
}

fn click(h: &mut Harness, name: &str) {
    let at = middle(name);
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
}

/// The left button pressed at `from`, moved to each of `to` and let go there.
fn drag(h: &mut Harness, from: Point<Pixels>, to: &[Point<Pixels>]) {
    let (button, modifiers) = (MouseButton::Left, Modifiers::none());
    h.cx.simulate_event(MouseDownEvent { button, position: from, modifiers, click_count: 1, first_mouse: false });
    for &position in to {
        h.cx.simulate_event(MouseMoveEvent { position, pressed_button: Some(button), modifiers });
        h.settle();
    }
    let position = *to.last().unwrap_or(&from);
    h.cx.simulate_event(MouseUpEvent { button, position, modifiers, click_count: 1 });
    h.settle();
}

/// The pointer moved over pane `ix`, which brings up its bars.
fn over_pane(h: &mut Harness, ix: usize) {
    let ((x, y, w, ph), top) = h.read(|r| (r.panes[ix].rect, r.titlebar_h));
    for dx in [0.0, 4.0] {
        let at = point(px(x + w / 2.0 + dx), px(top + y + ph / 2.0));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
    }
    h.settle();
}

fn full_screen(h: &mut Harness) -> bool {
    h.cx.update(|window, _| window.is_fullscreen())
}

/// Two panes, the second with a film of 30 s paused at 10 s and its bars up.
/// None without libmpv.
fn beside_a_paused_film(cx: &mut TestAppContext) -> Option<Harness> {
    let (mut h, _) = beside_a_film(cx)?;
    h.update(|r, _| r.set_focus(1));
    over_pane(&mut h, 1);
    Some(h)
}

#[gpui::test]
fn files_dropped_on_a_pane_open_there(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let (notes, dropped) = (src.join("notes.txt"), src.join("trip/img_4.jpg"));
    std::fs::write(&notes, b"not a picture").unwrap();
    let kept = h.read(|r| r.panes[0].current());
    let (rect, top) = h.read(|r| (r.panes[1].rect, r.titlebar_h));
    h.update(|r, _| r.set_focus(0));
    // The last thing done in the window was a key. What is no picture is
    // passed over, and the first that is one opens.
    let paths = vec![notes, dropped.clone(), src.join("trip/img_5.jpg")];
    let position = point(px(rect.0 + rect.2 / 2.0), px(top + rect.1 + 60.0));
    h.cx.simulate_event(gpui::FileDropEvent::Entered { position, paths: gpui::ExternalPaths(paths.into()) });
    h.settle();
    h.cx.simulate_event(gpui::FileDropEvent::Submit { position });
    let shows = |r: &Rosier| r.panes[1].current().and_then(|i| r.lib.path(i)) == Some(dropped.as_path());
    assert!(h.wait_for(|r| shows(r).then_some(())).is_some(), "in the pane it was dropped on");
    assert_eq!(h.read(|r| r.panes[0].current()), kept, "the other keeps its file");
}

#[gpui::test]
fn the_first_screen_is_done_with_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let src = library(&h._dir.0);
    let other = h._dir.0.join("Other");
    picture(&other.join("pic.png"), 16, 16, 2);
    h.keys("enter");
    assert!(h.cx.did_prompt_for_paths(), "Enter with no folder yet picks one");
    h.cx.simulate_path_prompt_response(|_| None);
    h.settle();
    assert_eq!(h.read(|r| (r.screen, r.pending_sources.len())), (Screen::Onboarding, 0), "cancelled");
    h.update(|r, cx| r.dropped(&[src.clone(), other.clone()], None, cx));
    h.settle();
    click(&mut h, "onboard-remove-0");
    assert_eq!(h.read(|r| r.pending_sources.clone()), vec![other]);
    click(&mut h, "onboard-remove-0");
    assert_eq!(h.read(|r| (r.screen, r.pending_sources.len())), (Screen::Onboarding, 0));
}

/// The × of a library folder asks first. Beside the card, or with Cancel,
/// the folder stays, and its files stay on the disk either way.
#[gpui::test]
fn a_library_folder_is_removed_with_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.lib.sources[0].path.clone());
    let sources = |h: &mut Harness| h.read(|r| (r.lib.sources.len(), r.confirm_remove.is_some()));
    click(&mut h, "side-remove-0");
    assert_eq!(sources(&mut h), (1, true), "it asks");
    click(&mut h, "remove-source-cancel");
    assert_eq!(sources(&mut h), (1, false));
    click(&mut h, "side-remove-0");
    // The card, and then the dimmed window beside it.
    let card = middle("remove-source-cancel") - point(px(40.0), px(30.0));
    h.cx.simulate_click(card, Modifiers::none());
    h.settle();
    assert_eq!(sources(&mut h), (1, true), "a click on the card keeps it open");
    let beside = h.read(|r| point(px(8.0), px(r.titlebar_h + 8.0)));
    h.cx.simulate_click(beside, Modifiers::none());
    h.settle();
    assert_eq!(sources(&mut h), (1, false), "a click beside it closes it");
    click(&mut h, "side-remove-0");
    click(&mut h, "remove-source-confirm");
    assert!(h.wait_for(|r| r.lib.sources.is_empty().then_some(())).is_some(), "removed");
    assert!(src.join("trip/img_0.jpg").is_file(), "the files stay");
}

#[gpui::test]
fn a_folder_is_hidden_and_shown_again_with_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let all = h.read(|r| r.shown.len());
    let mut hide = None;
    for fi in 0..4 {
        hide = hide.or_else(|| Some(format!("side-hide-0-{fi}")).filter(|name| drawn_bounds(name).is_some()));
    }
    let hide = hide.expect("a folder's eye");
    click(&mut h, &hide);
    let fewer = h.wait_for(|r| (r.shown.len() < all).then_some(r.shown.len()));
    assert!(fewer.is_some(), "its files are gone from the library");
    assert!(h.wait_for(|_| drawn_bounds("side-show-0").map(|_| ())).is_some(), "it is listed as hidden");
    click(&mut h, "side-show-0");
    assert!(h.wait_for(|r| (r.shown.len() == all).then_some(())).is_some(), "and back");
}

/// Dragged past its end, the seek bar stops there, and lets go.
#[gpui::test]
fn the_playhead_is_dragged_along_the_seek_bar(cx: &mut TestAppContext) {
    let Some(mut h) = beside_a_paused_film(cx) else { return };
    let bar = drawn_bounds("seek-1").expect("the seek bar");
    let at = |f: f32| point(bar.left() + bar.size.width * f, bar.center().y);
    let near = |h: &mut Harness, f: f64| ticked(h, |r| place(r).is_some_and(|t| (t / 30.0 - f).abs() < 0.07));
    drag(&mut h, at(0.1), &[at(0.3), at(0.6)]);
    assert!(near(&mut h, 0.6), "{:?}", h.read(|r| r.panes[1].time));
    assert!(h.read(|r| r.slider_held.is_none()), "let go");
    // Off the bar on both sides, and up over the picture.
    drag(&mut h, at(0.5), &[at(0.2), point(px(2.0), bar.top() - px(200.0))]);
    assert!(near(&mut h, 0.0), "{:?}", h.read(|r| r.panes[1].time));
    h.cx.simulate_mouse_move(at(0.9), None, Modifiers::none());
    h.settle();
    assert!(near(&mut h, 0.0), "the pointer alone moves nothing");
}

#[gpui::test]
fn the_speed_and_the_tracks_are_picked_from_their_menus(cx: &mut TestAppContext) {
    let Some(mut h) = beside_a_paused_film(cx) else { return };
    let picked =
        |r: &Rosier, kind: TrackKind| r.panes[1].tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id);
    let ids = |r: &Rosier, kind: TrackKind| -> Vec<i64> {
        r.panes[1].tracks.iter().filter(|t| t.kind == kind).map(|t| t.id).collect()
    };
    let open = |h: &mut Harness, menu: PaneMenu| {
        over_pane(h, 1);
        h.update(|r, cx| {
            r.pane_menu = Some((1, menu));
            cx.notify();
        });
        h.settle();
    };
    let speed = h.read(|r| r.panes[1].speed);
    open(&mut h, PaneMenu::Speed);
    let rows: Vec<_> = (0..12).filter(|k| drawn_bounds(&format!("speed-1-{k}")).is_some()).collect();
    assert!(rows.len() > 3, "{rows:?}");
    click(&mut h, &format!("speed-1-{}", rows[rows.len() - 1]));
    let faster = h.read(|r| (r.panes[0].speed, r.panes[1].speed));
    assert!(faster.1 != speed && faster.0 == speed, "only that pane's: {faster:?}");

    let other = h.read(|r| ids(r, TrackKind::Audio).into_iter().find(|&id| Some(id) != picked(r, TrackKind::Audio)));
    let other = other.expect("a second sound");
    open(&mut h, PaneMenu::Tracks);
    click(&mut h, &format!("aid-1-{other}"));
    assert!(ticked(&mut h, |r| picked(r, TrackKind::Audio) == Some(other)));
    let subtitle = h.read(|r| ids(r, TrackKind::Sub)[0]);
    for (row, want) in [(format!("sid-1-{subtitle}"), Some(subtitle)), ("sid-1-off".to_string(), None)] {
        open(&mut h, PaneMenu::Tracks);
        click(&mut h, &row);
        assert!(ticked(&mut h, |r| picked(r, TrackKind::Sub) == want), "{row}");
    }
}

/// Esc closes what is on top, one thing at a time, before it leaves the
/// full screen.
#[gpui::test]
fn esc_unwinds_the_full_screen_last(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let shown = h.read(|r| r.panes[0].current());
    over_pane(&mut h, 0);
    click(&mut h, "split-full");
    assert!(full_screen(&mut h));
    for open in ["?", "menu"] {
        if open == "menu" {
            h.update(|r, cx| {
                r.pane_menu = Some((0, PaneMenu::Fit));
                cx.notify();
            });
        } else {
            h.keys(open);
        }
        assert!(h.read(|r| r.show_help || r.menu_open()), "{open}");
        h.keys("escape");
        assert!(!h.read(|r| r.show_help || r.menu_open()), "{open} closed");
        assert!(full_screen(&mut h), "{open}: still full screen");
    }
    h.keys("escape");
    assert!(!full_screen(&mut h));
    assert_eq!(h.read(|r| (r.screen, r.panes[0].current())), (Screen::Split, shown));
}

/// `key` pressed and held until it repeated three times.
fn hold(h: &mut Harness, key: &'static str) {
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    for is_held in [false, true, true, true] {
        h.cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
    }
    h.settle();
}

/// A key held down repeats. One that switches something acts once.
#[gpui::test]
fn a_held_key_switches_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let favorites = h.read(|r| r.lib.favorites.len());
    hold(&mut h, "f");
    assert_eq!(h.read(|r| r.lib.favorites.len()), favorites + 1);
    let muted = h.read(|r| r.panes[0].muted);
    hold(&mut h, "m");
    assert_ne!(h.read(|r| r.panes[0].muted), muted);
    hold(&mut h, "2");
    assert_eq!(h.read(|r| r.split()), 2);
    hold(&mut h, "i");
    assert!(h.read(|r| r.show_info));
}

/// Cut, copy and paste in the search box, with the text in it picked both
/// ways, and the keys that go to the first match.
#[gpui::test]
fn the_search_box_edits_as_a_text_box_does(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let text = |h: &mut Harness| {
        let search = h.read(|r| r.search.clone());
        h.cx.update(|_, cx| search.read(cx).text())
    };
    let clipboard = |h: &mut Harness| h.cx.read_from_clipboard().and_then(|item| item.text());
    h.keys("ctrl-f s h o t");
    h.keys("shift-left shift-left ctrl-c");
    assert_eq!(clipboard(&mut h).as_deref(), Some("ot"));
    h.keys("shift-right ctrl-x");
    assert_eq!((text(&mut h).as_str(), clipboard(&mut h).as_deref()), ("sho", Some("t")));
    h.keys("home delete");
    assert_eq!(text(&mut h), "ho");
    // A pasted line break is a space: every word has to match.
    h.cx.write_to_clipboard(gpui::ClipboardItem::new_string("trip\nlate".into()));
    h.keys("ctrl-a ctrl-v");
    assert_eq!((text(&mut h).as_str(), h.read(|r| r.shown.len())), ("trip late", 1));
    for key in ["down", "tab"] {
        h.keys("ctrl-f");
        h.keys(key);
        assert_eq!(h.selected_name(), "late.jpg", "{key}");
        h.keys("f");
        assert_eq!(text(&mut h), "trip late", "{key}: the keys left the box");
    }
}

/// The first Enter or rating after scrolling the chosen tile out of sight
/// chooses one in view, so it never acts on a file that is not seen.
#[gpui::test]
fn the_first_enter_or_rating_picks_a_tile_in_view(cx: &mut TestAppContext) {
    let dir = TempDir::new("offscreen");
    let src = dir.0.join("Pictures");
    for i in 0..120u8 {
        picture(&src.join(format!("p{i:03}.png")), 16, 16, i);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    for key in ["enter", "ctrl-1"] {
        h.keys("home");
        let first = h.read(|r| r.selected);
        h.update(|r, cx| {
            r.list.scroll_to(ListOffset { item_ix: r.rows.rows.len() - 1, offset_in_item: px(0.0) });
            cx.notify();
        });
        h.settle();
        h.keys(key);
        assert_eq!(h.read(|r| r.screen), Screen::Browse, "{key}: nothing opened");
        let now = h.read(|r| r.selected);
        assert_ne!(now, first, "{key}: one in view");
        h.keys(key);
        if key == "enter" {
            assert_eq!(h.read(|r| (r.screen, r.panes[0].current())), (Screen::Split, now));
            h.keys("escape");
        } else {
            let stars = |h: &mut Harness, i: Option<usize>| h.read(|r| r.lib.rating(i.unwrap()));
            assert_eq!((stars(&mut h, now), stars(&mut h, first)), (1, 0));
        }
    }
}
