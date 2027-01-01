//! What the buttons, rows and sliders do when they are clicked and dragged.

use crate::entries::nr;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point};

use super::aside::{at as place, beside_a_film, ticked};
use super::*;
use crate::ui::{drawn_bounds, floating};

/// The middle of the button or row called `name`.
pub(super) fn middle(name: &str) -> Point<Pixels> {
    drawn_bounds(name).unwrap_or_else(|| panic!("{name} is not on screen")).center()
}

/// Presses the left button at `from`, moves it to each of `to` and lets go
/// there.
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

/// Moves the pointer over pane `ix`, which brings up its bars.
pub(super) fn over_pane(h: &mut Harness, ix: usize) {
    let ((x, y, w, ph), top) = h.read(|r| (r.viewer.panes[ix].view.rect, r.base.window.titlebar_h()));
    for dx in [0.0, 4.0] {
        let at = point(px(x + w / 2.0 + dx), px(top + y + ph / 2.0));
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
    }
    h.settle();
}

fn full_screen(h: &mut Harness) -> bool {
    h.cx.update(|window, _| window.is_fullscreen())
}

/// Opens two panes, the second with a film of 30 s paused at 10 s and its bars
/// up. None without libmpv.
fn beside_a_paused_film(cx: &mut TestAppContext) -> Option<Harness> {
    let (mut h, _) = beside_a_film(cx)?;
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1));
    over_pane(&mut h, 1);
    Some(h)
}

#[gpui::test]
fn files_dropped_on_a_pane_open_there(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (notes, dropped) = (src.join("notes.txt"), src.join("trip/img_4.jpg"));
    std::fs::write(&notes, b"not a picture").unwrap();
    let kept = h.read(|r| r.viewer.panes[0].current());
    let (rect, top) = h.read(|r| (r.viewer.panes[1].view.rect, r.base.window.titlebar_h()));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    // The last thing done in the window was a key. What is no picture is
    // passed over, and the first that is one opens.
    let paths = vec![notes, dropped.clone(), src.join("trip/img_5.jpg")];
    let position = point(px(rect.0 + rect.2 / 2.0), px(top + rect.1 + 60.0));
    h.cx.simulate_event(gpui::FileDropEvent::Entered { position, paths: gpui::ExternalPaths(paths.into()) });
    h.settle();
    h.cx.simulate_event(gpui::FileDropEvent::Submit { position });
    let shows = |r: &Rosier| r.viewer.panes[1].current().and_then(|i| r.base.lib.path(i)) == Some(dropped.as_path());
    assert!(h.wait_for(|r| shows(r).then_some(())).is_some(), "in the pane it was dropped on");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), kept, "the other keeps its file");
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
    assert_eq!(
        h.read(|r| (r.base.nav.screen(), r.base.ingest.picked_folders().len())),
        (Screen::Onboarding, 0),
        "cancelled"
    );
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[src.clone(), other.clone()],
            None,
            cx,
        );
    });
    h.settle();
    h.click("onboard-remove-0");
    assert_eq!(h.read(|r| r.base.ingest.picked_folders().to_vec()), vec![other]);
    h.click("onboard-remove-0");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.base.ingest.picked_folders().len())), (Screen::Onboarding, 0));
}

/// The × of a library folder asks first. Beside the card, or with Cancel,
/// the folder stays, and its files stay on the disk either way.
#[gpui::test]
fn a_library_folder_is_removed_with_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let sources = |h: &mut Harness| h.read(|r| (r.base.lib.sources().len(), r.shell.asks_to_remove()));
    h.click("side-remove-0");
    assert_eq!(sources(&mut h), (1, true), "it asks");
    h.click("remove-source-cancel");
    assert_eq!(sources(&mut h), (1, false));
    h.click("side-remove-0");
    // The card, and then the dimmed window beside it.
    let card = middle("remove-source-cancel") - point(px(40.0), px(30.0));
    h.cx.simulate_click(card, Modifiers::none());
    h.settle();
    assert_eq!(sources(&mut h), (1, true), "a click on the card keeps it open");
    let beside = h.read(|r| point(px(8.0), px(r.base.window.titlebar_h() + 8.0)));
    h.cx.simulate_click(beside, Modifiers::none());
    h.settle();
    assert_eq!(sources(&mut h), (1, false), "a click beside it closes it");
    h.click("side-remove-0");
    h.click("remove-source-confirm");
    assert!(h.wait_for(|r| r.base.lib.sources().is_empty().then_some(())).is_some(), "removed");
    assert!(src.join("trip/img_0.jpg").is_file(), "the files stay");
}

#[gpui::test]
fn a_folder_is_hidden_and_shown_again_with_the_mouse(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let all = h.read(|r| r.browser.tiles.shown().len());
    let mut hide = None;
    for fi in 0..4 {
        hide = hide.or_else(|| Some(format!("side-hide-0-{fi}")).filter(|name| drawn_bounds(name).is_some()));
    }
    let hide = hide.expect("a folder's eye");
    h.click(&hide);
    let fewer = h.wait_for(|r| (r.browser.tiles.shown().len() < all).then_some(r.browser.tiles.shown().len()));
    assert!(fewer.is_some(), "its files are gone from the library");
    assert!(h.wait_for(|_| drawn_bounds("side-show-0").map(|_| ())).is_some(), "it is listed as hidden");
    h.click("side-show-0");
    assert!(h.wait_for(|r| (r.browser.tiles.shown().len() == all).then_some(())).is_some(), "and back");
}

/// The details show for a video as well, where the title bar is away.
#[gpui::test]
fn the_details_show_for_a_video(cx: &mut TestAppContext) {
    let Some(mut h) = beside_a_paused_film(cx) else { return };
    let panel = || floating().into_iter().any(|(name, _)| name == "info-panel");
    assert!(!panel());
    h.keys("1 i");
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].play.video.is_some()) && panel());
    h.keys("i");
    h.settle();
    assert!(!panel());
}

/// Dragged past its end, the seek bar stops there, and lets go.
#[gpui::test]
fn the_playhead_is_dragged_along_the_seek_bar(cx: &mut TestAppContext) {
    let Some(mut h) = beside_a_paused_film(cx) else { return };
    let bar = drawn_bounds("seek-1").expect("the seek bar");
    let at = |f: f32| point(bar.left() + bar.size.width * f, bar.center().y);
    let near = |h: &mut Harness, f: f64| ticked(h, |r| place(r).is_some_and(|t| (t / 30.0 - f).abs() < 0.07));
    drag(&mut h, at(0.1), &[at(0.3), at(0.6)]);
    assert!(near(&mut h, 0.6), "{:?}", h.read(|r| r.viewer.panes[1].play.time));
    assert!(h.read(|r| r.viewer.controls.slider().is_none()), "let go");
    // Off the bar on both sides, and up over the picture.
    drag(&mut h, at(0.5), &[at(0.2), point(px(2.0), bar.top() - px(200.0))]);
    assert!(near(&mut h, 0.0), "{:?}", h.read(|r| r.viewer.panes[1].play.time));
    h.cx.simulate_mouse_move(at(0.9), None, Modifiers::none());
    h.settle();
    assert!(near(&mut h, 0.0), "the pointer alone moves nothing");
}

#[gpui::test]
fn the_speed_and_the_tracks_are_picked_from_their_menus(cx: &mut TestAppContext) {
    let Some(mut h) = beside_a_paused_film(cx) else { return };
    let picked = |r: &Rosier, kind: TrackKind| {
        r.viewer.panes[1].play.tracks.iter().find(|t| t.kind == kind && t.selected).map(|t| t.id)
    };
    let ids = |r: &Rosier, kind: TrackKind| -> Vec<i64> {
        r.viewer.panes[1].play.tracks.iter().filter(|t| t.kind == kind).map(|t| t.id).collect()
    };
    let open = |h: &mut Harness, menu: PaneMenu| {
        over_pane(h, 1);
        h.update(|r, cx| {
            r.viewer.controls.open_menu(1, menu);
            cx.notify();
        });
        h.settle();
    };
    let speed = h.read(|r| r.viewer.panes[1].play.speed);
    open(&mut h, PaneMenu::Speed);
    let rows: Vec<_> = (0..12).filter(|k| drawn_bounds(&format!("speed-1-{k}")).is_some()).collect();
    assert!(rows.len() > 3, "{rows:?}");
    h.click(&format!("speed-1-{}", rows[rows.len() - 1]));
    let faster = h.read(|r| (r.viewer.panes[0].play.speed, r.viewer.panes[1].play.speed));
    assert!(faster.1 != speed && faster.0 == speed, "only that pane's: {faster:?}");

    let other = h.read(|r| ids(r, TrackKind::Audio).into_iter().find(|&id| Some(id) != picked(r, TrackKind::Audio)));
    let other = other.expect("a second sound");
    open(&mut h, PaneMenu::Tracks);
    h.click(&format!("aid-1-{other}"));
    assert!(ticked(&mut h, |r| picked(r, TrackKind::Audio) == Some(other)));
    let subtitle = h.read(|r| ids(r, TrackKind::Sub)[0]);
    for (row, want) in [(format!("sid-1-{subtitle}"), Some(subtitle)), ("sid-1-off".to_string(), None)] {
        open(&mut h, PaneMenu::Tracks);
        h.click(&row);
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
    let shown = h.read(|r| r.viewer.panes[0].current());
    over_pane(&mut h, 0);
    h.click("split-full");
    assert!(full_screen(&mut h));
    for open in ["?", "menu"] {
        if open == "menu" {
            h.update(|r, cx| {
                r.viewer.controls.open_menu(0, PaneMenu::Fit);
                cx.notify();
            });
        } else {
            h.keys(open);
        }
        assert!(h.read(|r| r.shell.help_open() || r.menu_open()), "{open}");
        h.keys("escape");
        assert!(!h.read(|r| r.shell.help_open() || r.menu_open()), "{open} closed");
        assert!(full_screen(&mut h), "{open}: still full screen");
    }
    h.keys("escape");
    assert!(!full_screen(&mut h));
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[0].current())), (Screen::Split, shown));
}

/// Presses `key` and holds it until it repeated three times.
fn hold(h: &mut Harness, key: &'static str) {
    // As in `Harness::keys`.
    let mut keystroke = gpui::Keystroke::parse(key).unwrap();
    if cfg!(target_os = "macos") {
        keystroke.modifiers.platform = std::mem::take(&mut keystroke.modifiers.control);
    }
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
    let favorites = h.read(|r| r.base.lib.favorites().len());
    hold(&mut h, "f");
    assert_eq!(h.read(|r| r.base.lib.favorites().len()), favorites + 1);
    let muted = h.read(|r| r.viewer.panes[0].play.muted);
    hold(&mut h, "m");
    assert_ne!(h.read(|r| r.viewer.panes[0].play.muted), muted);
    hold(&mut h, "2");
    assert_eq!(h.read(|r| r.viewer.panes.len()), 2);
    hold(&mut h, "i");
    assert!(h.read(|r| r.viewer.details.info_open()));
}

/// The search box cuts, copies and pastes, with the text in it picked both
/// ways, and has the keys that go to the first match.
#[gpui::test]
fn the_search_box_edits_as_a_text_box_does(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let text = |h: &mut Harness| {
        let search = h.read(|r| r.browser.search.input().clone());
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
    assert_eq!((text(&mut h).as_str(), h.read(|r| r.browser.tiles.shown().len())), ("trip late", 1));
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
        let first = h.read(|r| r.browser.tiles.selected());
        h.update(|r, cx| {
            r.browser
                .grid()
                .scroll_to(ListOffset { item_ix: r.browser.rows().rows.len() - 1, offset_in_item: px(0.0) });
            cx.notify();
        });
        h.settle();
        h.keys(key);
        assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse, "{key}: nothing opened");
        let now = h.read(|r| r.browser.tiles.selected());
        assert_ne!(now, first, "{key}: one in view");
        h.keys(key);
        if key == "enter" {
            assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[0].current())), (Screen::Split, now));
            h.keys("escape");
        } else {
            let stars = |h: &mut Harness, i: Option<EntryIx>| h.read(|r| r.base.lib.rating(i.unwrap()));
            assert_eq!((stars(&mut h, now), stars(&mut h, first)), (1, 0));
        }
    }
}

/// Text picked with the mouse in the search box is replaced by what is
/// typed, and Shift with a click picks from the cursor on.
#[gpui::test]
fn text_is_picked_with_the_mouse_in_the_search_box(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let search = h.read(|r| r.browser.search.input().clone());
    h.keys("ctrl-f s h o t space x");
    let text = drawn_bounds("search").expect("the box");
    let y = text.center().y;
    let (left, right) = (point(text.left() + px(24.0), y), point(text.center().x, y));
    drag(&mut h, left, &[right]);
    h.keys("t");
    assert_eq!(h.cx.update(|_, cx| search.read(cx).text()), "t", "from the start to past the end");
    h.keys("r i p");
    h.cx.simulate_click(left, Modifiers::none());
    h.cx.simulate_click(right, Modifiers::shift());
    h.settle();
    h.keys("l a t e");
    assert_eq!(h.cx.update(|_, cx| search.read(cx).text()), "late");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
}

/// An input method counts in UTF-16, where a letter outside the first plane
/// is two. It replaces ranges, picks a part of what it composes and asks
/// where a letter is.
#[gpui::test]
fn an_input_method_edits_after_a_letter_of_two_units(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let mut h = Harness::open(cx, true);
    let search = h.read(|r| r.browser.search.input().clone());
    h.keys("ctrl-f");
    h.cx.update(|window, cx| {
        search.update(cx, |s, cx| {
            s.replace_text_in_range(None, "𠮷野家", window, cx);
            assert_eq!(s.text_length_utf16(window, cx), Some(4));
            // 野, composed anew, with its second letter picked.
            s.replace_and_mark_text_in_range(Some(2..3), "のはら", Some(1..2), window, cx);
            assert_eq!(s.marked_text_range(window, cx), Some(2..5));
            assert_eq!(s.selected_text_range(false, window, cx).map(|s| s.range), Some(3..4));
            let mut actual = None;
            assert_eq!(s.text_for_range(0..3, &mut actual, window, cx).as_deref(), Some("𠮷の"));
            assert_eq!(actual, Some(0..3));
            s.replace_text_in_range(None, "原", window, cx);
            assert_eq!((s.text().as_str(), s.marked_text_range(window, cx)), ("𠮷原家", None));
            s.set_selected_text_range(0..2, window, cx);
            s.replace_text_in_range(None, "", window, cx);
            assert_eq!(s.text(), "原家");
        });
    });
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 0, "searched once it is settled");
}

/// The path above the grid, the buttons beside it and the size of the tiles
/// change what the grid shows.
#[gpui::test]
fn the_buttons_around_the_grid_change_what_it_shows(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (trip, day) = (src.join("trip"), src.join("trip/day2"));
    h.update(|r, cx| r.set_scope(Scope::Folder(day), cx));
    h.settle();
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 1);
    let up = (0..5).rev().map(|k| format!("crumb-{k}")).filter(|name| drawn_bounds(name).is_some()).nth(1);
    h.click(&up.expect("the folder above"));
    assert_eq!(
        h.read(|r| (r.browser.listing().scope.clone(), r.browser.tiles.shown().len())),
        (Scope::Folder(trip), 7)
    );
    h.click("subfolders-Excluded");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 6, "without day2");
    h.click("subfolders-Included");
    assert_eq!(h.read(|r| r.browser.tiles.shown().len()), 7);

    let bar = drawn_bounds("tile-size").expect("the size of the tiles");
    let at = |f: f32| point(bar.left() + bar.size.width * f, bar.center().y);
    drag(&mut h, at(0.5), &[at(0.8), at(3.0)]);
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), crate::theme::TILE_MAX);
    drag(&mut h, at(0.9), &[at(-3.0)]);
    assert_eq!(h.read(|r| r.browser.grid.tile_size()), crate::theme::TILE_MIN);
    drag(&mut h, at(0.1), &[at(0.5)]);
}

/// A tile's heart and eye act on it without opening it.
#[gpui::test]
fn the_heart_and_the_eye_of_a_tile_leave_it_shut(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = h.read(|r| r.browser.tiles.shown()[2]);
    let button = |h: &mut Harness, name: String| {
        // They show while the pointer is on the tile.
        let tile = drawn_bounds(&format!("tile-{i}")).unwrap().center();
        h.cx.simulate_mouse_move(tile, None, Modifiers::none());
        h.settle();
        let at = floating().into_iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("{name}")).1.center();
        h.cx.simulate_mouse_move(at, None, Modifiers::none());
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
    };
    for on in [true, false] {
        button(&mut h, format!("tile-fav-{i}"));
        assert_eq!(
            h.read(|r| (r.base.lib.is_favorite(i), r.browser.tiles.selected(), r.base.nav.screen())),
            (on, Some(i), Screen::Browse)
        );
    }
    for on in [true, false] {
        button(&mut h, format!("tile-hide-{i}"));
        assert_eq!(h.read(|r| (r.base.lib.is_hidden(i), r.base.nav.screen())), (on, Screen::Browse));
    }
}

/// The name and the buttons of a tile are made for the one under the pointer
/// alone, and stay on a favorite.
#[gpui::test]
fn only_the_tile_under_the_pointer_has_its_buttons(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[1], r.browser.tiles.shown()[2]));
    let hearts = || floating().into_iter().map(|(n, _)| n).filter(|n| n.starts_with("tile-fav-")).collect::<Vec<_>>();
    let on = |h: &mut Harness, i: EntryIx| {
        h.cx.simulate_mouse_move(drawn_bounds(&format!("tile-{i}")).unwrap().center(), None, Modifiers::none());
        h.settle();
    };
    on(&mut h, nr(a.row()));
    assert_eq!(hearts(), [format!("tile-fav-{a}")]);
    h.update(|r, cx| r.marker().toggle_favorite(On::test(), a, cx));
    on(&mut h, nr(b.row()));
    let mut both = hearts();
    both.sort();
    assert_eq!(both, [format!("tile-fav-{a}"), format!("tile-fav-{b}")]);
    // Off the grid only the favorite keeps its heart.
    h.cx.simulate_mouse_move(point(px(4.0), px(4.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(hearts(), [format!("tile-fav-{a}")]);
}

/// Ctrl+0 held in a list by stars takes the stars of the picture it was pressed
/// on alone. The next took its place, and the key went on with that.
#[gpui::test]
fn stars_taken_away_with_a_held_key_are_one_pictures(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        let all: Vec<_> = r.base.lib.entries().numbers().collect();
        r.browser.set_ratings(On::test(), &mut r.base, &all, 4, cx);
        r.set_scope(Scope::Rated, cx);
        r.browser.tiles.start_on(r.browser.tiles.shown().first().copied());
    });
    let rated =
        |h: &mut Harness| h.read(|r| r.base.lib.entries().numbers().filter(|&i| r.base.lib.rating(i) > 0).count());
    let before = rated(&mut h);
    hold(&mut h, "ctrl-0");
    assert_eq!(rated(&mut h), before - 1);
}

/// Escape held closes the menu that is open, and goes no further.
#[gpui::test]
fn escape_held_closes_the_menu_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, crate::app::PaneMenu::Fit);
        cx.notify();
    });
    hold(&mut h, "escape");
    assert_eq!(h.read(|r| (r.viewer.controls.menu().is_none(), r.base.nav.screen())), (true, Screen::Split));
}
