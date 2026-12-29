//! The settings window. It opens over the library and the player, what it sets
//! takes effect at once and lasts, and nothing behind it hears a press or a
//! key.

use super::*;
use crate::prefs::{FirstBook, FirstView, Settings, TileMotion};
use crate::ui::drawn_bounds;
use crate::ui_settings::{Page, STORE_REVIEW_URL};

/// Clicks the element drawn as `name`.
pub(super) fn click(h: &mut Harness, name: &str) {
    let at = drawn_bounds(name).unwrap_or_else(|| panic!("{name} is drawn")).center();
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
}

fn page(h: &mut Harness) -> Option<Page> {
    h.read(|r| r.settings_window.as_ref().map(|w| w.page))
}

/// Opens the settings on `to` with the keys and a click.
fn open_page(h: &mut Harness, to: Page) {
    h.keys("ctrl-,");
    click(h, &format!("settings-{to:?}"));
    assert_eq!(page(h), Some(to));
}

/// Scrolls the page to its end.
fn scroll_down(h: &mut Harness) {
    let position = drawn_bounds("settings-window").unwrap().center() + point(px(60.0), px(0.0));
    let delta = gpui::ScrollDelta::Pixels(point(px(0.0), px(-2000.0)));
    h.cx.simulate_event(gpui::ScrollEvent { position, delta, ..Default::default() });
    h.settle();
}

fn session_text(h: &mut Harness) -> String {
    h.update(|r, _| r.save_session());
    let file = h.read(|r| crate::session::file(&r.db_path));
    std::fs::read_to_string(file).unwrap()
}

#[gpui::test]
fn the_settings_open_from_the_sidebar_and_with_the_keys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    click(&mut h, "side-settings");
    assert_eq!(page(&mut h), Some(Page::General));
    // A click beside the window closes it, and opens no tile there.
    let beside = point(px(400.0), drawn_bounds("settings-window").unwrap().top() - px(6.0));
    h.cx.simulate_click(beside, Modifiers::none());
    h.settle();
    assert_eq!((page(&mut h), h.read(|r| r.screen)), (None, Screen::Browse));
    // With the sidebar closed, and while the search box has the keys.
    h.keys("ctrl-b ctrl-,");
    assert_eq!(page(&mut h), Some(Page::General));
    h.keys("escape ctrl-f ctrl-,");
    assert_eq!(page(&mut h), Some(Page::General));
    click(&mut h, "settings-close");
    // And over the player.
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-,");
    assert_eq!((page(&mut h), h.read(|r| r.screen)), (Some(Page::General), Screen::Split));
    h.keys("escape");
    assert_eq!((page(&mut h), h.read(|r| r.screen)), (None, Screen::Split));
    // The shortcuts take its place, and it takes theirs.
    h.keys("ctrl-,");
    h.update(|r, cx| r.toggle_help(cx));
    assert!(h.read(|r| r.show_help && r.settings_window.is_none()));
    h.update(|r, cx| r.open_settings(cx));
    assert!(h.read(|r| !r.show_help && r.settings_window.is_some()));
}

/// The first screen has no settings, as it has no library to go back to.
#[gpui::test]
fn the_first_screen_opens_no_settings(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.keys("ctrl-,");
    assert_eq!((page(&mut h), h.read(|r| r.screen)), (None, Screen::Onboarding));
}

/// The keys and the presses stay with the settings, over the library and over
/// the player.
#[gpui::test]
fn nothing_behind_the_settings_hears_a_key_or_a_press(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let state = |h: &mut Harness| {
        h.read(|r| {
            let pane = &r.panes[0];
            let shown = (pane.current(), pane.zoom, pane.slideshow, pane.layout, pane.lock_view);
            let library = (r.selected, r.scope.clone(), r.sidebar_visible, r.lib.ratings.len(), r.private);
            (r.screen, r.panes.len(), shown, library, r.loupe.is_some(), r.show_help)
        })
    };
    for player in [false, true] {
        if player {
            h.keys("right enter");
            assert!(h.wait_frame(0));
        }
        let before = state(&mut h);
        h.keys("ctrl-,");
        h.keys(
            "right left enter f 2 4 p i o y e x v space 0 s r z b d m ctrl-3 ctrl-b ctrl-f ctrl-r ctrl-shift-n ? tab",
        );
        assert_eq!(state(&mut h), before, "the keys");
        let window = drawn_bounds("settings-window").unwrap();
        for at in
            [window.center(), point(window.right() - px(30.0), window.bottom() - px(20.0)), point(px(9.0), px(300.0))]
        {
            wheel(&mut h, at, -1.0, Modifiers::none());
            wheel(&mut h, at, -1.0, shortcut_mods());
            for button in [gpui::MouseButton::Right, gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward)] {
                h.cx.simulate_mouse_down(at, button, Modifiers::none());
                h.cx.simulate_mouse_up(at, button, Modifiers::none());
            }
            h.settle();
            assert_eq!(state(&mut h), before, "a press or the wheel at {at:?}");
        }
        h.keys("escape");
        assert_eq!((page(&mut h), state(&mut h)), (None, before));
    }
}

#[gpui::test]
fn up_and_down_go_through_the_pages(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-, up");
    assert_eq!(page(&mut h), Some(Page::General));
    h.keys("down");
    assert_eq!(page(&mut h), Some(Page::Viewer));
    h.keys("down down down down down down");
    assert_eq!(page(&mut h), Some(Page::About));
    h.keys("up");
    assert_eq!(page(&mut h), Some(Page::Support));
}

/// The language is picked from its list, which Esc or a press beside it closes
/// alone.
#[gpui::test]
fn the_language_is_chosen_from_its_list(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let open = |h: &mut Harness| h.read(|r| r.settings_window.as_ref().map(|w| w.list.is_some()));
    h.keys("ctrl-,");
    click(&mut h, "settings-language");
    assert_eq!(open(&mut h), Some(true));
    h.keys("down");
    assert_eq!((open(&mut h), page(&mut h)), (Some(true), Some(Page::General)));
    h.keys("escape");
    assert_eq!(open(&mut h), Some(false), "only the list");
    // Its button closes it again.
    click(&mut h, "settings-language");
    click(&mut h, "settings-language");
    assert_eq!(open(&mut h), Some(false));
    click(&mut h, "settings-language");
    h.cx.simulate_click(point(px(5.0), px(300.0)), Modifiers::none());
    h.settle();
    assert_eq!(open(&mut h), Some(false), "a press beside it closes the list, not the settings");
    let ja = crate::i18n::LANGS.iter().position(|l| l.0 == "ja").unwrap();
    click(&mut h, "settings-language");
    click(&mut h, &format!("lang-{ja}"));
    assert_eq!((open(&mut h), crate::i18n::current(), h.read(|r| r.lang_system)), (Some(false), ja, false));
    let saved = h._dir.0.join("data/lang");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "ja");
    // Following the system again forgets the choice.
    click(&mut h, "settings-language");
    click(&mut h, "lang-system");
    assert!(!saved.exists() && h.read(|r| r.lang_system));
    assert_eq!(crate::i18n::current(), crate::i18n::system_language());
    crate::i18n::set(0);
}

/// The appearance is the system's until one is chosen, which then stays when
/// the system turns light or dark, and for the next start.
#[gpui::test]
fn the_appearance_chosen_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let line = |h: &mut Harness| session_text(h).lines().find(|l| l.starts_with("scheme ")).map(str::to_owned);
    assert_eq!((h.read(|r| r.scheme_choice), line(&mut h)), (None, None));
    h.keys("ctrl-,");
    click(&mut h, "settings-scheme-1");
    assert_eq!((h.read(|r| r.scheme_choice), line(&mut h)), (Some(true), Some("scheme light".into())));
    let mut h = h.restart(cx);
    h.update(|r, cx| r.system_scheme_changed(cx));
    assert_eq!(h.read(|r| r.scheme_choice), Some(true));
    h.keys("ctrl-,");
    click(&mut h, "settings-scheme-2");
    assert_eq!((h.read(|r| r.scheme_choice), line(&mut h)), (Some(false), Some("scheme dark".into())));
    click(&mut h, "settings-scheme-0");
    assert_eq!((h.read(|r| r.scheme_choice), line(&mut h)), (None, None));
}

/// rosier closed in the player starts there again, or in the library when that
/// is set.
#[gpui::test]
fn rosier_can_start_in_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.screen == Screen::Split).then_some(())).is_some(), "where it was");
    h.keys("ctrl-,");
    click(&mut h, "settings-start-1");
    h.keys("escape");
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.loaded && r.restore.is_none()).then_some(())).is_some());
    assert_eq!(h.read(|r| r.screen), Screen::Browse);
    assert!(h.read(|r| r.panes[0].source.is_some()), "Esc still goes back to it");
}

/// With memory before speed no picture is decoded ahead and none that was left
/// is kept. Turned back, the next one is decoded ahead again.
#[gpui::test]
fn memory_can_come_before_speed(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    assert!(h.wait_for(|r| (!r.panes[0].ready.is_empty()).then_some(())).is_some(), "the next one is ready");
    let ahead = h.read(|r| r.test_decode_completed.get("prefetch").copied().unwrap_or(0));
    h.keys("ctrl-,");
    click(&mut h, "settings-memory-1");
    assert!(h.read(|r| r.settings.save_memory && r.panes[0].ready.is_empty()));
    h.keys("escape right");
    assert!(h.wait_for(|r| (r.panes[0].shown == r.panes[0].current()).then_some(())).is_some());
    h.keys("right");
    assert!(h.wait_for(|r| (r.panes[0].shown == r.panes[0].current()).then_some(())).is_some());
    assert_eq!(
        h.read(|r| (r.test_decode_completed.get("prefetch").copied().unwrap_or(0), r.panes[0].ready.len())),
        (ahead, 0)
    );
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(h.wait_for(|r| (r.loaded && r.restore.is_none()).then_some(())).is_some());
    assert!(h.read(|r| r.settings.save_memory && r.thumbs.small), "kept for the next start");
    h.keys("ctrl-,");
    click(&mut h, "settings-memory-0");
    h.keys("escape left");
    assert!(h.wait_for(|r| (!r.panes[0].ready.is_empty()).then_some(())).is_some(), "ready again");
}

/// In vertical scroll the rows behind are let go and one ahead is kept.
#[gpui::test]
fn memory_before_speed_keeps_fewer_rows_of_a_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    let column = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(column), cx));
    let rows = |h: &mut Harness| {
        let idle = |r: &Rosier| (r.test_strip_requests > 0 && r.panes[0].strip_loading.is_empty()).then_some(());
        assert!(h.wait_for(idle).is_some());
        h.read(|r| r.panes[0].strip.len())
    };
    let before = rows(&mut h);
    h.keys("ctrl-,");
    click(&mut h, "settings-memory-1");
    let after = rows(&mut h);
    assert!(after < before && after > 0, "{before} rows, then {after}");
}

/// The wheel zooms and Ctrl + wheel steps once that is set. Over the filmstrip
/// it steps still.
#[gpui::test]
fn the_wheel_can_zoom(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    let (x, y, w, ph) = h.read(|r| r.panes[0].rect);
    let at = point(px(x + w / 2.0), px(y + ph / 3.0 + h.read(|r| r.titlebar_h)));
    let state = |h: &mut Harness| h.read(|r| (r.panes[0].pos, r.panes[0].zoom > 1.0));
    let wheel_help = |h: &mut Harness| {
        h.read(|r| {
            let rows = r.help_groups().into_iter().flat_map(|(_, rows)| rows);
            rows.filter(|(keys, _)| keys.last() == Some(&"Wheel")).map(|(_, label)| label).collect::<Vec<_>>()
        })
    };
    let first = state(&mut h).0;
    wheel(&mut h, at, 1.0, shortcut_mods());
    assert_eq!(state(&mut h), (first, true), "as it is without the setting");
    wheel(&mut h, at, -1.0, Modifiers::none());
    assert!(h.wait_frame(0));
    assert_eq!(state(&mut h), (first + 1, false));
    assert_eq!(wheel_help(&mut h), ["help.prevnext", "help.zoom"]);

    h.keys("ctrl-,");
    // Setting either sets the other the other way.
    click(&mut h, "settings-Viewer");
    click(&mut h, "settings-ctrl-wheel-0");
    assert!(h.read(|r| r.settings.wheel_zooms));
    click(&mut h, "settings-ctrl-wheel-1");
    assert!(!h.read(|r| r.settings.wheel_zooms));
    click(&mut h, "settings-wheel-1");
    h.keys("escape");
    assert_eq!(wheel_help(&mut h), ["help.zoom", "help.prevnext"]);
    wheel(&mut h, at, 1.0, Modifiers::none());
    assert_eq!(state(&mut h), (first + 1, true));
    wheel(&mut h, at, 1.0, shortcut_mods());
    assert!(h.wait_frame(0));
    assert_eq!(state(&mut h), (first, false));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    let strip = over_the_strip(&mut h);
    wheel(&mut h, strip, -1.0, Modifiers::none());
    assert_eq!(state(&mut h), (first + 1, false), "over the filmstrip");
    // A column of pages scrolls.
    h.update(|r, cx| r.set_layout(0, Some(COLUMN), cx));
    assert!(!h.read(|r| r.wheel_zooms(0)));
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.settings.wheel_zooms));
}

#[gpui::test]
fn tiles_move_under_the_pointer_unless_turned_off(cx: &mut TestAppContext) {
    let dir = TempDir::new("settings-hover");
    let src = library(&dir.0);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::copy(fixtures.join("clip.webm"), src.join("clip.webm")).unwrap();
    comic(&src.join("a.cbz"), (0..2u8).map(|k| png(60, 90, k * 40)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let find = |h: &mut Harness, name: &str| h.read(|r| r.lib.entries.iter().position(|e| e.path.ends_with(name)));
    let (video, book) = (find(&mut h, "clip.webm").unwrap(), find(&mut h, "a.cbz").unwrap());
    let hovered = |h: &mut Harness, i| {
        h.update(|r, cx| {
            r.hover_tile(Some(i), (96, 96), cx);
            r.tile_hovered
        })
    };
    assert_eq!(hovered(&mut h, video), Some(video));
    let set = |h: &mut Harness| h.read(|r| (r.settings.video_tiles, r.settings.book_tiles));
    open_page(&mut h, Page::Library);
    click(&mut h, "settings-video-tiles-0");
    assert_eq!((set(&mut h), h.read(|r| r.tile_hovered)), ((TileMotion::Never, TileMotion::Pointed), None));
    h.keys("escape");
    assert_eq!(hovered(&mut h, video), None, "no video plays in its tile");
    assert_eq!(hovered(&mut h, book), Some(book), "a book still flips");
    open_page(&mut h, Page::Library);
    click(&mut h, "settings-book-tiles-0");
    h.keys("escape");
    assert_eq!(hovered(&mut h, book), None);
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert_eq!(set(&mut h), (TileMotion::Never, TileMotion::Never));
    open_page(&mut h, Page::Library);
    click(&mut h, "settings-video-tiles-2");
    click(&mut h, "settings-book-tiles-1");
    let text = session_text(&mut h);
    assert!(text.contains("video-tiles all\n") && !text.contains("book-tiles"), "the usual is not written: {text}");
    let mut h = h.restart(cx);
    assert_eq!(set(&mut h), (TileMotion::All, TileMotion::Pointed));
}

/// The drawings of the Library page move while it is open, and the clock that
/// moves them goes with the page.
#[gpui::test]
fn the_drawings_move_only_while_their_page_is_open(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let frame = |h: &mut Harness| h.read(|r| r.settings_window.as_ref()?.moving.as_ref().map(|m| m.frame));
    h.keys("ctrl-,");
    assert_eq!(frame(&mut h), None);
    let leave: [&dyn Fn(&mut Harness); 3] =
        [&|h| click(h, "settings-Privacy"), &|h| h.keys("escape"), &|h| click(h, "settings-close")];
    for leave in leave {
        if page(&mut h).is_none() {
            h.keys("ctrl-,");
        }
        click(&mut h, "settings-Library");
        assert_eq!(frame(&mut h), Some(0), "a test sees the first");
        h.cx.executor().advance_clock(Duration::from_millis(500));
        h.settle();
        assert!((1..12).contains(&frame(&mut h).unwrap()), "{:?}", frame(&mut h));
        // Not in a window out of sight.
        h.update(|r, _| r.window_visible = false);
        let held = frame(&mut h);
        h.cx.executor().advance_clock(Duration::from_millis(500));
        h.settle();
        assert_eq!(frame(&mut h), held);
        h.update(|r, _| r.window_visible = true);
        leave(&mut h);
        assert_eq!(frame(&mut h), None);
    }
}

/// The name of each choice is on one line, however wide the window is.
#[gpui::test]
fn the_choices_of_moving_tiles_do_not_wrap(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    click(&mut h, "settings-Library");
    for (lang, (code, ..)) in crate::i18n::LANGS.iter().enumerate() {
        crate::i18n::set(lang);
        for w in [480.0, 620.0, 700.0, 780.0, 1280.0] {
            h.cx.simulate_resize(gpui::size(px(w), px(700.0)));
            h.settle();
            for row in ["video", "book"] {
                for k in 0..3 {
                    let name = drawn_bounds(&format!("settings-{row}-tiles-{k}-name")).unwrap();
                    let card = drawn_bounds(&format!("settings-{row}-tiles-{k}")).unwrap();
                    assert!(name.size.height < px(26.0), "{code} {w}: {row} {k} {name:?}");
                    let end = drawn_bounds("settings-window").unwrap().bottom() - px(16.0);
                    assert!(card.bottom() < end, "{code} {w}: {row} {k} {card:?}, room to {end:?}");
                    assert!(name.left() > card.left() && name.right() < card.right(), "{code} {w}: {row} {k}");
                }
            }
        }
    }
    crate::i18n::set(0);
}

/// A book opens the first time as set. What the book says and what was chosen
/// for it come first.
#[gpui::test]
fn books_open_as_set_unless_something_else_decides(cx: &mut TestAppContext) {
    let dir = TempDir::new("settings-books");
    let src = library(&dir.0);
    let pages = |n: u8| (0..n).map(|k| png(60, 90, k * 30));
    comic(&src.join("books/plain.cbz"), pages(5));
    comic(&src.join("books/chosen.cbz"), pages(5));
    let page = png(60, 90, 9);
    let info = b"<ComicInfo><Manga>YesAndRightToLeft</Manga></ComicInfo>";
    let files: [(&str, &[u8]); 3] = [("01.png", &page), ("02.png", &page), ("ComicInfo.xml", info)];
    crate::book::tests::zip_of(&src.join("books/says.cbz"), &files);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let layout = |h: &mut Harness| h.read(|r| r.panes[0].layout.map(|l| (l.spread, l.rtl, l.vertical)));

    open_named(&mut h, "chosen.cbz");
    assert_eq!(layout(&mut h), Some((true, true, false)), "two pages, right to left, without the setting");
    h.keys("b");
    assert_eq!(layout(&mut h), Some((false, true, false)));
    // A book on screen goes over to what is set at once.
    open_named(&mut h, "plain.cbz");
    open_page(&mut h, Page::Books);
    click(&mut h, "settings-direction-1");
    click(&mut h, "settings-first-view-0");
    assert_eq!(layout(&mut h), Some((false, false, false)));
    click(&mut h, "settings-first-view-2");
    assert_eq!(layout(&mut h), Some((false, false, true)));
    click(&mut h, "settings-first-view-1");
    assert_eq!(layout(&mut h), Some((true, false, false)));
    click(&mut h, "settings-crop");
    click(&mut h, "settings-split");
    assert!(h.read(|r| r.crop_margins && r.split_wide));
    h.keys("escape");
    assert_eq!(h.read(|r| r.lib.layouts.len()), 1, "it is chosen for no book");
    open_named(&mut h, "chosen.cbz");
    assert_eq!(layout(&mut h), Some((false, true, false)), "the book's own choice");
    open_named(&mut h, "says.cbz");
    assert_eq!(layout(&mut h), Some((true, true, false)), "what the book says");
    // A folder of pictures read as a book has the direction too.
    open_named(&mut h, "img_1.jpg");
    h.keys("b");
    assert_eq!(layout(&mut h), Some((true, false, false)));
    session_text(&mut h);
    let mut h = h.restart(cx);
    let first = FirstBook { rtl: false, view: FirstView::Spread };
    assert_eq!(h.read(|r| r.settings), Settings { first_book: first, ..Settings::default() });
}

/// The switch is the private mode of Ctrl+Shift+N. A setting changed in it
/// lasts, and what was looked at does not.
#[gpui::test]
fn settings_changed_in_private_mode_are_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Privacy);
    scroll_down(&mut h);
    click(&mut h, "settings-private");
    assert!(h.read(|r| r.private && !r.thumbs.keep));
    click(&mut h, "settings-Viewer");
    click(&mut h, "settings-wheel-1");
    h.keys("escape");
    open_named(&mut h, "img_3.jpg");
    let text = session_text(&mut h);
    assert!(text.contains("wheel zoom\n") && !text.contains("img_3") && !text.contains("trip"), "{text}");
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| (r.settings.wheel_zooms, r.private, r.screen)), (true, false, Screen::Browse));
}

/// The page opens what was clicked and nothing before. The Store's row is only
/// there when rosier came from the Store.
#[gpui::test]
fn the_support_page_opens_github_and_the_store(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Support);
    let pictures = |r: &Rosier| r.settings_window.as_ref()?.support.pictures.clone();
    let shown = h.wait_for(pictures).expect("the pictures are read");
    let bottom = shown[0].as_bytes(0).unwrap().last().copied();
    assert_eq!(bottom, Some(0), "the picture ends in the card");
    assert_eq!(h.cx.opened_url(), None, "nothing opens until asked");
    for (row, url) in [
        ("support-sponsor", "https://github.com/sponsors/nao1215"),
        ("support-star", "https://github.com/nao1215/rosier"),
    ] {
        click(&mut h, row);
        assert_eq!(h.cx.opened_url().as_deref(), Some(url));
    }
    assert!(!h.read(|r| r.settings_window.as_ref().unwrap().support.from_store));
    assert!(drawn_bounds("support-review").is_none());
    h.update(|r, cx| {
        r.settings_window.as_mut().unwrap().support.from_store = true;
        cx.notify();
    });
    click(&mut h, "support-review");
    assert_eq!(h.cx.opened_url().as_deref(), Some(STORE_REVIEW_URL));
    assert!(drawn_bounds("support-review").unwrap().bottom() < drawn_bounds("settings-window").unwrap().bottom());
    // The pictures go with the page.
    crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
    h.keys("down");
    assert!(h.read(|r| pictures(r).is_none()));
    let dropped = crate::render_images::DROPPED_IMAGES.with_borrow(|d| d.clone());
    assert!(shown.iter().all(|i| dropped.contains(&i.id)));
}

/// The scrollbar of the licenses goes to the end and back, and leaves the
/// library behind it alone.
#[gpui::test]
fn the_licenses_have_a_scrollbar(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.open_settings(cx));
    h.settle();
    click(&mut h, "settings-About");
    click(&mut h, "about-licenses");
    let top = |r: &Rosier| {
        let all = r.settings_window.as_ref()?.licenses.as_ref().filter(|l| l.all.is_some())?;
        let list = all.list();
        Some((-f32::from(list.scroll_px_offset_for_scrollbar().y), f32::from(list.max_offset_for_scrollbar().y)))
    };
    h.wait_for(top).expect("the licenses are read");
    h.settle();
    let (at, most) = h.read(top).unwrap();
    assert!(at == 0.0 && most > 1000.0, "{at} of {most}");
    let library = h.read(|r| r.scroll_top());
    let track = drawn_bounds("settings-scrollbar").unwrap();
    let on = |y| gpui::point(track.center().x, y);
    h.cx.simulate_mouse_down(on(track.top() + px(4.0)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(on(track.bottom() + px(50.0)), Some(gpui::MouseButton::Left), Modifiers::none());
    h.settle();
    assert_eq!(h.read(top).unwrap().0, most, "dragged past the end");
    h.cx.simulate_mouse_up(on(track.bottom()), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.scroll_drag), None);
    h.cx.simulate_click(on(track.top() + px(1.0)), Modifiers::none());
    h.settle();
    assert_eq!(h.read(top).unwrap().0, 0.0);
    assert_eq!(h.read(|r| r.scroll_top()), library);
}

/// The licenses open in the settings, are found by name, and Esc goes back one
/// step at a time.
#[gpui::test]
fn the_licenses_are_searched_and_left_step_by_step(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::About);
    click(&mut h, "about-source");
    assert_eq!(h.cx.opened_url().as_deref(), Some("https://github.com/nao1215/rosier"));
    click(&mut h, "about-licenses");
    let licenses = |r: &Rosier| {
        let licenses = r.settings_window.as_ref()?.licenses.as_ref()?;
        licenses.all.is_some().then(|| (licenses.names(), licenses.text.as_ref().map(|t| t.name.to_string())))
    };
    let (all, _) = h.wait_for(licenses).expect("the licenses are read");
    assert!(all.len() > 500 && all.iter().any(|n| n == "gpui"));
    // Letters go to the box, not to the keys of what is behind.
    h.keys("ctrl-f");
    h.cx.simulate_input("Webp");
    h.settle();
    let (found, _) = h.read(licenses).unwrap();
    assert!(!found.is_empty() && found.iter().all(|n| n.contains("webp")), "{found:?}");
    // Esc empties the box, then goes back to the page.
    h.keys("escape");
    assert_eq!(h.read(licenses).unwrap().0.len(), all.len());
    h.keys("enter down end home pagedown home");
    click(&mut h, "license-0");
    let (_, open) = h.read(licenses).unwrap();
    assert_eq!(open.as_deref(), Some(all[0].as_str()));
    let lines = h.read(|r| {
        r.settings_window.as_ref().unwrap().licenses.as_ref().unwrap().text.as_ref().unwrap().lines.join("\n")
    });
    assert!(lines.contains("Permission") || lines.contains("GNU"), "{lines}");
    h.keys("down");
    assert_eq!(page(&mut h), Some(Page::About), "Down scrolls");
    h.keys("escape");
    assert_eq!(h.read(licenses).unwrap().1, None, "back in the list");
    h.keys("escape");
    assert!(h.read(|r| r.settings_window.as_ref().unwrap().licenses.is_none()));
    assert_eq!(page(&mut h), Some(Page::About));
    h.keys("escape");
    assert_eq!(page(&mut h), None);
    // The arrow does the same, and with the empty box in use Esc does too.
    open_page(&mut h, Page::About);
    click(&mut h, "about-licenses");
    click(&mut h, "licenses-back");
    assert!(h.read(|r| r.settings_window.as_ref().unwrap().licenses.is_none()));
    click(&mut h, "about-licenses");
    h.keys("ctrl-f escape");
    assert!(h.read(|r| r.settings_window.as_ref().is_some_and(|w| w.licenses.is_none())));
}

#[gpui::test]
fn the_privacy_policy_is_read_in_the_settings(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let open = |h: &mut Harness| h.read(|r| r.settings_window.as_ref().map(|w| w.policy));
    open_page(&mut h, Page::About);
    click(&mut h, "about-privacy");
    assert_eq!(open(&mut h), Some(true));
    assert_eq!(h.cx.opened_url(), None, "no browser");
    h.keys("down");
    assert_eq!((page(&mut h), open(&mut h)), (Some(Page::About), Some(true)), "Down scrolls");
    h.keys("escape");
    assert_eq!((page(&mut h), open(&mut h)), (Some(Page::About), Some(false)));
    click(&mut h, "about-privacy");
    click(&mut h, "policy-back");
    assert_eq!(open(&mut h), Some(false));
    click(&mut h, "about-privacy");
    click(&mut h, "settings-General");
    assert_eq!((page(&mut h), open(&mut h)), (Some(Page::General), Some(false)));
}

/// The second press of a double click does not fall on what the first brought
/// up there, such as the license under the row that opened the list.
#[gpui::test]
fn a_double_click_opens_only_one_thing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::About);
    let at = drawn_bounds("about-licenses").unwrap().center();
    press(&mut h, at, 1);
    let read = |r: &Rosier| r.settings_window.as_ref()?.licenses.as_ref()?.all.is_some().then_some(());
    assert!(h.wait_for(read).is_some());
    press(&mut h, at, 2);
    assert!(h.read(|r| r.settings_window.as_ref().unwrap().licenses.as_ref().unwrap().text.is_none()));
}

/// In a small window, and with the longest words of any language, every row
/// and what sets it stay inside the settings.
#[gpui::test]
fn the_settings_fit_a_small_window_in_every_language(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(480.0), px(700.0)));
    h.keys("ctrl-,");
    let inside = |what: &str, name: &str| {
        let window = drawn_bounds("settings-window").unwrap();
        let bounds = drawn_bounds(name).unwrap_or_else(|| panic!("{what}: {name}"));
        assert!(bounds.left() >= window.left() && bounds.right() <= window.right(), "{what}: {name} {bounds:?}");
        assert!(bounds.bottom() <= window.bottom(), "{what}: {name} {bounds:?} in {window:?}");
    };
    for (lang, (code, ..)) in crate::i18n::LANGS.iter().enumerate() {
        crate::i18n::set(lang);
        for (at, names) in [
            (Page::General, &["settings-language", "settings-scheme-2", "settings-start-1", "settings-memory-1"][..]),
            (Page::Viewer, &["settings-ctrl-wheel-1", "settings-filmstrip", "settings-magnifier"]),
            (Page::Books, &["settings-direction-1", "settings-first-view-2", "settings-crop", "settings-split"]),
            (
                Page::Library,
                &["settings-video-tiles-0", "settings-video-tiles-2", "settings-book-tiles-0", "settings-book-tiles-2"],
            ),
            (Page::Search, &["settings-prompts"]),
            (Page::Privacy, &["settings-private"]),
            (Page::Support, &["support-sponsor", "support-star"]),
            (Page::About, &["about-source", "about-licenses"]),
        ] {
            click(&mut h, &format!("settings-{at:?}"));
            if matches!(at, Page::Privacy | Page::Viewer) {
                // The last row can be under what fits, so the page scrolls.
                h.keys("end");
            }
            for name in names.iter().chain(&["settings-close"]) {
                inside(&format!("{code} {at:?}"), name);
            }
        }
    }
    crate::i18n::set(0);
}

/// The slider makes the magnifier larger, the drawing beside it too, and it
/// lasts.
#[gpui::test]
fn the_size_of_the_magnifier_is_set(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    click(&mut h, "settings-Viewer");
    let drawn = || f32::from(drawn_bounds("magnifier-drawing").unwrap().size.width);
    let usual = drawn();
    let bar = drawn_bounds("settings-magnifier").unwrap();
    h.cx.simulate_click(gpui::point(bar.right() - px(0.5), bar.center().y), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.settings.magnifier, r.settings.magnifier_scale())), (100, 2.0));
    assert!((drawn() - usual * 2.0).abs() < 1.5, "{} from {usual}", drawn());
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.settings.magnifier), 100);
}

/// A page goes back to how rosier comes, and forth again. The other pages, the
/// password and the user's own picture are left alone.
#[gpui::test]
fn a_page_is_put_back_to_how_rosier_comes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    let button = || drawn_bounds("settings-reset").is_some();
    for page in Page::ALL {
        click(&mut h, &format!("settings-{page:?}"));
        assert!(!button(), "nothing to put back on {page:?}");
    }
    let changed = h.update(|r, cx| {
        let s = &mut r.settings;
        (s.wheel_zooms, s.magnifier, s.filmstrip, s.filmstrip_size) = (true, 90, false, 10);
        (s.start_in_library, s.search_prompts, s.blur_thumbs, s.blur_strength) = (true, true, true, 90);
        (s.video_tiles, s.background) = (crate::prefs::TileMotion::All, crate::prefs::Background::Mist);
        s.first_book.rtl ^= true;
        r.scheme_choice = Some(true);
        r.toggle_crop(cx);
        r.settings
    });
    let password = crate::lock::Password::new("fox-1").unwrap();
    h.update(|r, _| r.set_password(Some(password)).unwrap());
    let usual = crate::prefs::Settings::default();
    for page in [Page::Search, Page::Support, Page::About] {
        click(&mut h, &format!("settings-{page:?}"));
        assert!(!button(), "{page:?}");
    }
    click(&mut h, "settings-Viewer");
    click(&mut h, "settings-reset");
    let viewer = |s: &crate::prefs::Settings| (s.wheel_zooms, s.magnifier, s.filmstrip, s.filmstrip_size);
    assert_eq!(h.read(|r| viewer(&r.settings)), viewer(&usual));
    assert_eq!(h.read(|r| (r.settings.blur_strength, r.settings.video_tiles)), (90, changed.video_tiles));
    // The same button takes it back, once.
    click(&mut h, "settings-reset");
    assert_eq!(h.read(|r| r.settings), changed);
    click(&mut h, "settings-reset");
    // Gone after another page, as it is all as it comes.
    click(&mut h, "settings-Books");
    click(&mut h, "settings-reset");
    assert!(h.read(|r| !r.crop_margins && r.settings.first_book == usual.first_book));
    click(&mut h, "settings-Viewer");
    assert!(!button());
    for page in ["General", "Library", "Privacy"] {
        click(&mut h, &format!("settings-{page}"));
        click(&mut h, "settings-reset");
    }
    assert_eq!(h.read(|r| (r.settings.search_prompts, r.scheme_choice)), (true, None));
    assert_eq!(h.read(|r| crate::prefs::Settings { search_prompts: false, ..r.settings }), usual);
    assert!(h.read(|r| r.password.is_some()));
}

/// File names off the screen are off it everywhere but in the info panel, and
/// folders have numbers. Both last, and Reset brings the names back.
#[gpui::test]
fn hidden_names_are_nowhere(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.lib.sources[0].path.clone());
    let trip = root.join("trip");
    let words = |h: &mut Harness| h.read(|r| (r.status_meta().join(" "), r.folder_title(&trip)));
    h.keys("home right");
    let before = words(&mut h);
    assert!(before.0.contains(".jpg") || before.0.contains(".png"), "{before:?}");
    assert!(before.1.ends_with("trip"));
    open_page(&mut h, Page::Privacy);
    h.update(|r, cx| {
        r.settings.hide_file_names = true;
        r.settings.hide_folder_names = true;
        cx.notify();
    });
    h.keys("escape");
    let after = words(&mut h);
    assert!(!after.0.contains(".jpg") && !after.0.contains(".png"), "{after:?}");
    // The library folder is 1, and those in it follow in the sidebar's order.
    let folders = h.read(|r| r.lib.side_folders[0].iter().map(|f| f.path.clone()).collect::<Vec<_>>());
    for (k, dir) in std::iter::once(&root).chain(&folders).enumerate() {
        let n = crate::i18n::tf("names.folder", &[("n", (k + 1).to_string())]);
        assert_eq!(h.read(|r| r.folder_title(dir)), n);
        assert_eq!(h.read(|r| r.row_alias(0, k.checked_sub(1))), Some(n));
    }
    // So has the question before one leaves the library.
    let first = crate::i18n::tf("names.folder", &[("n", "1".into())]);
    assert_eq!(h.read(|r| r.source_words(&r.lib.sources[0])), (first, None));
    open_named(&mut h, "img_2.jpg");
    let title = h.read(|r| r.title()).unwrap();
    assert_eq!(title, (h.read(|r| r.counter(0)), None), "the place alone");
    let text = session_text(&mut h);
    assert!(text.contains("hide-file-names 1") && text.contains("hide-folder-names 1"));
    open_page(&mut h, Page::Privacy);
    click(&mut h, "settings-reset");
    assert!(h.read(|r| !r.settings.hide_file_names && !r.settings.hide_folder_names));
    assert_eq!(h.read(|r| r.title()).unwrap().0, "img_2.jpg");
}

/// The cards of the page set each.
#[gpui::test]
fn names_are_hidden_with_the_cards(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Privacy);
    let now = |h: &mut Harness| h.read(|r| (r.settings.hide_file_names, r.settings.hide_folder_names));
    assert_eq!(now(&mut h), (false, false));
    h.update(|r, _| r.sync_note = Some("Took the stars off beach.jpg".into()));
    click(&mut h, "settings-file-names-1");
    assert_eq!(h.read(|r| r.sync_note.clone()), None, "a name said before goes too");
    assert_eq!(now(&mut h), (true, false));
    scroll_down(&mut h);
    click(&mut h, "settings-folder-names-1");
    assert_eq!(now(&mut h), (true, true));
    click(&mut h, "settings-folder-names-0");
    assert_eq!(now(&mut h), (true, false));
}

/// Folders that only lead to one another are one row in the sidebar. By number
/// the way to it has the library folder and that row, each once.
#[gpui::test]
fn the_way_to_a_numbered_folder_has_each_number_once(cx: &mut TestAppContext) {
    let dir = TempDir::new("names-deep");
    let src = dir.0.join("Pictures");
    picture(&src.join("a/b/c/x.png"), 16, 16, 1);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let c = h.wait_for(|r| r.lib.side_folders.first()?.last().map(|f| f.path.clone())).unwrap();
    h.update(|r, cx| {
        r.settings.hide_folder_names = true;
        r.set_scope(Scope::Folder(c.clone()), cx);
    });
    assert!(c.ends_with("c"));
    assert_eq!(h.read(|r| (r.numbered(&c), r.numbered(c.parent().unwrap()))), (true, false));
    assert!(drawn_bounds("crumb-1").is_some() && drawn_bounds("crumb-2").is_none());
}
