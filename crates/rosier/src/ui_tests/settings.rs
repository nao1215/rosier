//! The settings window. It opens over the library and the player, what it sets
//! takes effect at once and lasts, and nothing behind it hears a press or a
//! key.

use super::*;
use crate::prefs::{Settings, TileMotion};
use crate::shell::settings::{Page, STORE_REVIEW_URL};
use crate::ui::drawn_bounds;
use rosier_media::book::{FirstBook, FirstView};

fn page(h: &mut Harness) -> Option<Page> {
    h.read(|r| r.shell.settings().map(|w| w.page))
}

/// Opens the settings on `to` with the keys and a click.
fn open_page(h: &mut Harness, to: Page) {
    h.keys("ctrl-,");
    h.click(&format!("settings-{to:?}"));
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
    let file = h.read(|r| r.base.home.session());
    std::fs::read_to_string(file).unwrap()
}

#[gpui::test]
fn the_settings_open_from_the_sidebar_and_with_the_keys(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.click("side-settings");
    assert_eq!(page(&mut h), Some(Page::General));
    // A click beside the window closes it, and opens no tile there.
    let beside = point(px(400.0), drawn_bounds("settings-window").unwrap().top() - px(6.0));
    h.cx.simulate_click(beside, Modifiers::none());
    h.settle();
    assert_eq!((page(&mut h), h.read(|r| r.base.nav.screen())), (None, Screen::Browse));
    // With the sidebar closed, and while the search box has the keys.
    h.keys("ctrl-b ctrl-,");
    assert_eq!(page(&mut h), Some(Page::General));
    h.keys("escape ctrl-f ctrl-,");
    assert_eq!(page(&mut h), Some(Page::General));
    h.click("settings-close");
    // And over the player.
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("ctrl-,");
    assert_eq!((page(&mut h), h.read(|r| r.base.nav.screen())), (Some(Page::General), Screen::Split));
    h.keys("escape");
    assert_eq!((page(&mut h), h.read(|r| r.base.nav.screen())), (None, Screen::Split));
    // The shortcuts take its place, and it takes theirs.
    h.keys("ctrl-,");
    h.update(|r, cx| r.toggle_help(cx));
    assert!(h.read(|r| r.shell.help_open() && !r.shell.settings_open()));
    h.update(|r, cx| r.open_settings(cx));
    assert!(h.read(|r| !r.shell.help_open() && r.shell.settings_open()));
}

/// The first screen has no settings, as it has no library to go back to.
#[gpui::test]
fn the_first_screen_opens_no_settings(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    h.keys("ctrl-,");
    assert_eq!((page(&mut h), h.read(|r| r.base.nav.screen())), (None, Screen::Onboarding));
}

/// The keys and the presses stay with the settings, over the library and over
/// the player.
#[gpui::test]
fn nothing_behind_the_settings_hears_a_key_or_a_press(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let state = |h: &mut Harness| {
        h.read(|r| {
            let pane = &r.viewer.panes[0];
            let shown = (pane.current(), pane.view.zoom, pane.play.slideshow, pane.reading.layout, pane.view.lock_view);
            let library = (
                r.browser.tiles.selected(),
                r.browser.listing().scope.clone(),
                r.browser.sidebar().visible,
                r.base.lib.ratings().len(),
                r.base.record.private().on(),
            );
            (
                r.base.nav.screen(),
                r.viewer.panes.len(),
                shown,
                library,
                r.viewer.magnifier.loupe().is_some(),
                r.shell.help_open(),
            )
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
    let open = |h: &mut Harness| h.read(|r| r.shell.settings().map(|w| w.list.is_some()));
    h.keys("ctrl-,");
    h.click("settings-language");
    assert_eq!(open(&mut h), Some(true));
    h.keys("down");
    assert_eq!((open(&mut h), page(&mut h)), (Some(true), Some(Page::General)));
    h.keys("escape");
    assert_eq!(open(&mut h), Some(false), "only the list");
    // Its button closes it again.
    h.click("settings-language");
    h.click("settings-language");
    assert_eq!(open(&mut h), Some(false));
    h.click("settings-language");
    h.cx.simulate_click(point(px(5.0), px(300.0)), Modifiers::none());
    h.settle();
    assert_eq!(open(&mut h), Some(false), "a press beside it closes the list, not the settings");
    let ja = crate::i18n::LANGS.iter().position(|l| l.0 == "ja").unwrap();
    h.click("settings-language");
    h.click(&format!("lang-{ja}"));
    assert_eq!(
        (open(&mut h), crate::i18n::current(), h.read(|r| r.base.window.lang_system())),
        (Some(false), ja, false)
    );
    let saved = h._dir.0.join("data/lang");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "ja");
    // Following the system again forgets the choice.
    h.click("settings-language");
    h.click("lang-system");
    assert!(!saved.exists() && h.read(|r| r.base.window.lang_system()));
    assert_eq!(crate::i18n::current(), crate::i18n::system_language());
    crate::i18n::set(0);
}

/// The appearance is the system's until one is chosen, which then stays when
/// the system turns light or dark, and for the next start.
#[gpui::test]
fn the_appearance_chosen_stays(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let line = |h: &mut Harness| session_text(h).lines().find(|l| l.starts_with("scheme ")).map(str::to_owned);
    assert_eq!((h.read(|r| r.base.window.scheme()), line(&mut h)), (None, None));
    h.keys("ctrl-,");
    h.click("settings-scheme-1");
    assert_eq!((h.read(|r| r.base.window.scheme()), line(&mut h)), (Some(true), Some("scheme light".into())));
    let mut h = h.restart(cx);
    h.update(|_, cx| cx.notify());
    assert_eq!(h.read(|r| r.base.window.scheme()), Some(true));
    h.keys("ctrl-,");
    h.click("settings-scheme-2");
    assert_eq!((h.read(|r| r.base.window.scheme()), line(&mut h)), (Some(false), Some("scheme dark".into())));
    h.click("settings-scheme-0");
    assert_eq!((h.read(|r| r.base.window.scheme()), line(&mut h)), (None, None));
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
    assert!(h.wait_for(|r| (r.base.nav.in_player()).then_some(())).is_some(), "where it was");
    h.keys("ctrl-,");
    h.click("settings-start-1");
    h.keys("escape");
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && r.base.ingest.last_session().is_none()).then_some(())).is_some()
    );
    assert_eq!(h.read(|r| r.base.nav.screen()), Screen::Browse);
    assert!(h.read(|r| r.viewer.panes[0].source.is_some()), "Esc still goes back to it");
}

/// With memory before speed no picture is decoded ahead and none that was left
/// is kept. Turned back, the next one is decoded ahead again.
#[gpui::test]
fn memory_can_come_before_speed(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    assert!(
        h.wait_for(|r| (!r.viewer.panes[0].ahead.ready.is_empty()).then_some(())).is_some(),
        "the next one is ready"
    );
    let ahead = probe::at_gate("prefetch").1;
    h.keys("ctrl-,");
    h.click("settings-memory-1");
    assert!(h.read(|r| r.base.settings.save_memory && r.viewer.panes[0].ahead.ready.is_empty()));
    h.keys("escape right");
    assert!(h.wait_for(|r| (r.viewer.panes[0].screen.shown == r.viewer.panes[0].current()).then_some(())).is_some());
    h.keys("right");
    assert!(h.wait_for(|r| (r.viewer.panes[0].screen.shown == r.viewer.panes[0].current()).then_some(())).is_some());
    assert_eq!(h.read(|r| (probe::at_gate("prefetch").1, r.viewer.panes[0].ahead.ready.len())), (ahead, 0));
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && r.base.ingest.last_session().is_none()).then_some(())).is_some()
    );
    assert!(h.read(|r| r.base.settings.save_memory && r.base.pictures.grid().small), "kept for the next start");
    h.keys("ctrl-,");
    h.click("settings-memory-0");
    h.keys("escape left");
    assert!(h.wait_for(|r| (!r.viewer.panes[0].ahead.ready.is_empty()).then_some(())).is_some(), "ready again");
}

/// In vertical scroll the rows behind are let go and one ahead is kept.
#[gpui::test]
fn memory_before_speed_keeps_fewer_rows_of_a_column(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    let column = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(column), cx);
    });
    let rows = |h: &mut Harness| {
        let idle = |r: &Rosier| {
            (probe::counted(Count::StripRequests) > 0 && r.viewer.panes[0].reading.column.loading.is_empty())
                .then_some(())
        };
        assert!(h.wait_for(idle).is_some());
        h.read(|r| r.viewer.panes[0].reading.column.pages.len())
    };
    let before = rows(&mut h);
    h.keys("ctrl-,");
    h.click("settings-memory-1");
    let after = rows(&mut h);
    assert!(after < before && after > 0, "{before} rows, then {after}");
}

/// The wheel zooms and Ctrl + wheel steps once that is set. Over the filmstrip
/// it steps still.
#[gpui::test]
fn the_wheel_can_zoom(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_2.jpg");
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let at = point(px(x + w / 2.0), px(y + ph / 3.0 + h.read(|r| r.base.window.titlebar_h())));
    let state = |h: &mut Harness| h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[0].view.zoom > 1.0));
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
    h.click("settings-Viewer");
    h.click("settings-ctrl-wheel-0");
    assert!(h.read(|r| r.base.settings.wheel_zooms));
    h.click("settings-ctrl-wheel-1");
    assert!(!h.read(|r| r.base.settings.wheel_zooms));
    h.click("settings-wheel-1");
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
    assert!(!h.read(|r| r.viewer.wheel_zooms(&r.base.lib, &r.base.settings, 0)));
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert!(h.read(|r| r.base.settings.wheel_zooms));
}

#[gpui::test]
fn tiles_move_under_the_pointer_unless_turned_off(cx: &mut TestAppContext) {
    let dir = TempDir::new("settings-hover");
    let src = library(&dir.0);
    let fixtures = rosier_media::test_dir::from_root("tests/fixtures");
    std::fs::copy(fixtures.join("clip.webm"), src.join("clip.webm")).unwrap();
    comic(&src.join("a.cbz"), (0..2u8).map(|k| png(60, 90, k * 40)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let find = |h: &mut Harness, name: &str| h.read(|r| r.base.lib.entries().named(name));
    let (video, book) = (find(&mut h, "clip.webm").unwrap(), find(&mut h, "a.cbz").unwrap());
    let hovered =
        |h: &mut Harness, i| {
            h.update(|r, cx| {
                r.browser
                    .tile_player(&r.base.lib, &r.base.settings, &r.base.nav, &r.base.window, &r.base.pictures)
                    .hover(Some(i), (96, 96), cx);
                r.browser.pointed().tile
            })
        };
    assert_eq!(hovered(&mut h, video), Some(video));
    let set = |h: &mut Harness| h.read(|r| (r.base.settings.video_tiles, r.base.settings.book_tiles));
    open_page(&mut h, Page::Library);
    h.click("settings-video-tiles-0");
    assert_eq!((set(&mut h), h.read(|r| r.browser.pointed().tile)), ((TileMotion::Never, TileMotion::Pointed), None));
    h.keys("escape");
    assert_eq!(hovered(&mut h, video), None, "no video plays in its tile");
    assert_eq!(hovered(&mut h, book), Some(book), "a book still flips");
    open_page(&mut h, Page::Library);
    h.click("settings-book-tiles-0");
    h.keys("escape");
    assert_eq!(hovered(&mut h, book), None);
    session_text(&mut h);
    let mut h = h.restart(cx);
    assert_eq!(set(&mut h), (TileMotion::Never, TileMotion::Never));
    open_page(&mut h, Page::Library);
    h.click("settings-video-tiles-2");
    h.click("settings-book-tiles-1");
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
    let frame = |h: &mut Harness| h.read(|r| r.shell.settings()?.moving.as_ref().map(|m| m.frame));
    h.keys("ctrl-,");
    assert_eq!(frame(&mut h), None);
    let leave: [&dyn Fn(&mut Harness); 3] =
        [&|h| h.click("settings-Privacy"), &|h| h.keys("escape"), &|h| h.click("settings-close")];
    for leave in leave {
        if page(&mut h).is_none() {
            h.keys("ctrl-,");
        }
        h.click("settings-Library");
        assert_eq!(frame(&mut h), Some(0), "a test sees the first");
        h.cx.executor().advance_clock(Duration::from_millis(500));
        h.settle();
        assert!((1..12).contains(&frame(&mut h).unwrap()), "{:?}", frame(&mut h));
        // Not in a window out of sight.
        h.update(|r, _| r.base.window.seen(false));
        let held = frame(&mut h);
        h.cx.executor().advance_clock(Duration::from_millis(500));
        h.settle();
        assert_eq!(frame(&mut h), held);
        h.update(|r, _| r.base.window.seen(true));
        leave(&mut h);
        assert_eq!(frame(&mut h), None);
    }
}

/// The name of each choice is on one line, however wide the window is.
#[gpui::test]
fn the_choices_of_moving_tiles_do_not_wrap(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    h.click("settings-Library");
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
    rosier_media::book::tests::zip_of(&src.join("books/says.cbz"), &files);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let layout = |h: &mut Harness| h.read(|r| r.viewer.panes[0].reading.layout.map(|l| (l.spread, l.rtl, l.vertical)));

    open_named(&mut h, "chosen.cbz");
    assert_eq!(layout(&mut h), Some((true, true, false)), "two pages, right to left, without the setting");
    h.keys("b");
    assert_eq!(layout(&mut h), Some((false, true, false)));
    // A book on screen goes over to what is set at once.
    open_named(&mut h, "plain.cbz");
    open_page(&mut h, Page::Books);
    h.click("settings-direction-1");
    h.click("settings-first-view-0");
    assert_eq!(layout(&mut h), Some((false, false, false)));
    h.click("settings-first-view-2");
    assert_eq!(layout(&mut h), Some((false, false, true)));
    h.click("settings-first-view-1");
    assert_eq!(layout(&mut h), Some((true, false, false)));
    h.click("settings-crop-0");
    h.click("settings-split-0");
    assert!(h.read(|r| r.viewer.books.crop_margins() && r.viewer.books.split_wide()));
    h.keys("escape");
    assert_eq!(h.read(|r| r.base.lib.layouts().len()), 1, "it is chosen for no book");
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
    assert_eq!(h.read(|r| *r.base.settings), Settings { first_book: first, ..Settings::default() });
}

/// The switch is the private mode of Ctrl+Shift+N. A setting changed in it
/// lasts, and what was looked at does not.
#[gpui::test]
fn settings_changed_in_private_mode_are_kept(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Privacy);
    scroll_down(&mut h);
    h.click("settings-private");
    assert!(h.read(|r| r.base.record.private().on() && !r.base.pictures.grid().keep));
    h.click("settings-Viewer");
    h.click("settings-wheel-1");
    h.keys("escape");
    open_named(&mut h, "img_3.jpg");
    let text = session_text(&mut h);
    assert!(text.contains("wheel zoom\n") && !text.contains("img_3") && !text.contains("trip"), "{text}");
    let mut h = h.restart(cx);
    assert_eq!(
        h.read(|r| (r.base.settings.wheel_zooms, r.base.record.private().on(), r.base.nav.screen())),
        (true, false, Screen::Browse)
    );
}

/// The page opens what was clicked and nothing before. The Store's row is only
/// there when rosier came from the Store.
#[gpui::test]
fn the_support_page_opens_github_and_the_store(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Support);
    let pictures = |r: &Rosier| r.shell.settings()?.support.pictures.clone();
    let shown = h.wait_for(pictures).expect("the pictures are read");
    let bottom = shown[0].as_bytes(0).unwrap().last().copied();
    assert_eq!(bottom, Some(0), "the picture ends in the card");
    let shown = shown.map(|image| image.id);
    assert_eq!(h.cx.opened_url(), None, "nothing opens until asked");
    for (row, url) in [
        ("support-sponsor", "https://github.com/sponsors/nao1215"),
        ("support-star", "https://github.com/nao1215/rosier"),
    ] {
        h.click(row);
        assert_eq!(h.cx.opened_url().as_deref(), Some(url));
    }
    assert!(!h.read(|r| r.shell.settings().unwrap().support.from_store));
    assert!(drawn_bounds("support-review").is_none());
    h.update(|r, cx| {
        r.shell.settings_mut().unwrap().support.from_store = true;
        cx.notify();
    });
    h.click("support-review");
    assert_eq!(h.cx.opened_url().as_deref(), Some(STORE_REVIEW_URL));
    assert!(drawn_bounds("support-review").unwrap().bottom() < drawn_bounds("settings-window").unwrap().bottom());
    // The pictures go with the page.
    crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
    h.keys("down");
    assert!(h.read(|r| pictures(r).is_none()));
    let dropped = crate::render_images::DROPPED_IMAGES.with_borrow(|d| d.clone());
    assert!(shown.iter().all(|id| dropped.contains(id)));
}

/// The scrollbar of the licenses goes to the end and back, and leaves the
/// library behind it alone.
#[gpui::test]
fn the_licenses_have_a_scrollbar(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| r.open_settings(cx));
    h.settle();
    h.click("settings-About");
    h.click("about-licenses");
    let top = |r: &Rosier| {
        let all = r.shell.settings()?.licenses.as_ref().filter(|l| l.all.is_some())?;
        let list = all.list();
        Some((-f32::from(list.scroll_px_offset_for_scrollbar().y), f32::from(list.max_offset_for_scrollbar().y)))
    };
    h.wait_for(top).expect("the licenses are read");
    h.settle();
    let (at, most) = h.read(top).unwrap();
    assert!(at == 0.0 && most > 1000.0, "{at} of {most}");
    let library = h.read(|r| r.browser.grid.scroll_top());
    let track = drawn_bounds("settings-scrollbar").unwrap();
    let on = |y| gpui::point(track.center().x, y);
    h.cx.simulate_mouse_down(on(track.top() + px(4.0)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(on(track.bottom() + px(50.0)), Some(gpui::MouseButton::Left), Modifiers::none());
    h.settle();
    assert_eq!(h.read(top).unwrap().0, most, "dragged past the end");
    h.cx.simulate_mouse_up(on(track.bottom()), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.shell.bars.none_held()));
    h.cx.simulate_click(on(track.top() + px(1.0)), Modifiers::none());
    h.settle();
    assert_eq!(h.read(top).unwrap().0, 0.0);
    assert_eq!(h.read(|r| r.browser.grid.scroll_top()), library);
}

/// The licenses open in the settings, are found by name, and Esc goes back one
/// step at a time.
#[gpui::test]
fn the_licenses_are_searched_and_left_step_by_step(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::About);
    h.click("about-source");
    assert_eq!(h.cx.opened_url().as_deref(), Some("https://github.com/nao1215/rosier"));
    h.click("about-licenses");
    let licenses = |r: &Rosier| {
        let licenses = r.shell.settings()?.licenses.as_ref()?;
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
    h.click("license-0");
    let (_, open) = h.read(licenses).unwrap();
    assert_eq!(open.as_deref(), Some(all[0].as_str()));
    let lines =
        h.read(|r| r.shell.settings().unwrap().licenses.as_ref().unwrap().text.as_ref().unwrap().lines.join("\n"));
    assert!(lines.contains("Permission") || lines.contains("GNU"), "{lines}");
    h.keys("down");
    assert_eq!(page(&mut h), Some(Page::About), "Down scrolls");
    h.keys("escape");
    assert_eq!(h.read(licenses).unwrap().1, None, "back in the list");
    h.keys("escape");
    assert!(h.read(|r| r.shell.settings().unwrap().licenses.is_none()));
    assert_eq!(page(&mut h), Some(Page::About));
    h.keys("escape");
    assert_eq!(page(&mut h), None);
    // The arrow does the same, and with the empty box in use Esc does too.
    open_page(&mut h, Page::About);
    h.click("about-licenses");
    h.click("licenses-back");
    assert!(h.read(|r| r.shell.settings().unwrap().licenses.is_none()));
    h.click("about-licenses");
    h.keys("ctrl-f escape");
    assert!(h.read(|r| r.shell.settings().is_some_and(|w| w.licenses.is_none())));
}

#[gpui::test]
fn the_privacy_policy_is_read_in_the_settings(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let open = |h: &mut Harness| h.read(|r| r.shell.settings().map(|w| w.policy));
    open_page(&mut h, Page::About);
    h.click("about-privacy");
    assert_eq!(open(&mut h), Some(true));
    assert_eq!(h.cx.opened_url(), None, "no browser");
    h.keys("down");
    assert_eq!((page(&mut h), open(&mut h)), (Some(Page::About), Some(true)), "Down scrolls");
    h.keys("escape");
    assert_eq!((page(&mut h), open(&mut h)), (Some(Page::About), Some(false)));
    h.click("about-privacy");
    h.click("policy-back");
    assert_eq!(open(&mut h), Some(false));
    h.click("about-privacy");
    h.click("settings-General");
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
    let read = |r: &Rosier| r.shell.settings()?.licenses.as_ref()?.all.is_some().then_some(());
    assert!(h.wait_for(read).is_some());
    press(&mut h, at, 2);
    assert!(h.read(|r| r.shell.settings().unwrap().licenses.as_ref().unwrap().text.is_none()));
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
            (
                Page::General,
                &[
                    "settings-language",
                    "settings-scheme-2",
                    "settings-start-1",
                    "settings-memory-1",
                    "settings-window-place-1",
                ][..],
            ),
            (
                Page::Viewer,
                &["settings-ctrl-wheel-1", "settings-filmstrip-1", "settings-magnifier", "settings-seek-frames-1"],
            ),
            (
                Page::Books,
                &[
                    "settings-direction-1",
                    "settings-first-view-2",
                    "settings-crop-1",
                    "settings-split-1",
                    "settings-sharp-books-1",
                ],
            ),
            (
                Page::Library,
                &[
                    "settings-video-tiles-0",
                    "settings-book-tiles-2",
                    "settings-raw-jpeg-1",
                    "settings-favorites-1",
                    "settings-folder-colors-1",
                    "settings-boards-1",
                ],
            ),
            (Page::Search, &["settings-prompts-1"]),
            (Page::Privacy, &["settings-private"]),
            (Page::Support, &["support-sponsor", "support-star"]),
            (Page::About, &["about-source", "about-licenses"]),
        ] {
            h.click(&format!("settings-{at:?}"));
            if matches!(at, Page::Privacy | Page::Viewer | Page::Library | Page::General | Page::Books) {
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
    h.click("settings-Viewer");
    let drawn = || f32::from(drawn_bounds("magnifier-drawing").unwrap().size.width);
    let usual = drawn();
    let bar = drawn_bounds("settings-magnifier").unwrap();
    h.cx.simulate_click(gpui::point(bar.right() - px(0.5), bar.center().y), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.base.settings.magnifier, r.base.settings.magnifier_scale())), (100, 2.0));
    assert!((drawn() - usual * 2.0).abs() < 1.5, "{} from {usual}", drawn());
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| r.base.settings.magnifier), 100);
}

/// A page goes back to how rosier comes, and forth again. The other pages, the
/// password and the user's own picture are left alone.
#[gpui::test]
fn a_page_is_put_back_to_how_rosier_comes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("ctrl-,");
    let button = || drawn_bounds("settings-reset").is_some();
    for page in Page::ALL {
        h.click(&format!("settings-{page:?}"));
        assert!(!button(), "nothing to put back on {page:?}");
    }
    let changed = h.update(|r, cx| {
        let s = &mut r.base.settings;
        (s.wheel_zooms, s.magnifier, s.filmstrip, s.filmstrip_size) = (true, 90, false, 10);
        (s.start_in_library, s.search_prompts, s.blur_thumbs, s.blur_strength) = (true, true, true, 90);
        (s.video_tiles, s.background) = (crate::prefs::TileMotion::All, crate::prefs::Background::Mist);
        s.first_book.rtl ^= true;
        r.base.window.choose_scheme(Some(true));
        r.viewer.toggle_crop(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            cx,
        );
        r.base.settings
    });
    let password = crate::lock::Password::new("fox-1").unwrap();
    h.update(|r, _| r.shell.lock.set_password(&r.base.home, Some(password)).unwrap());
    let usual = crate::prefs::Settings::default();
    for page in [Page::Search, Page::Support, Page::About] {
        h.click(&format!("settings-{page:?}"));
        assert!(!button(), "{page:?}");
    }
    h.click("settings-Viewer");
    h.click("settings-reset");
    let viewer = |s: &crate::prefs::Settings| (s.wheel_zooms, s.magnifier, s.filmstrip, s.filmstrip_size);
    assert_eq!(h.read(|r| viewer(&r.base.settings)), viewer(&usual));
    assert_eq!(h.read(|r| (r.base.settings.blur_strength, r.base.settings.video_tiles)), (90, changed.video_tiles));
    // The same button takes it back, once.
    h.click("settings-reset");
    assert_eq!(h.read(|r| r.base.settings), changed);
    h.click("settings-reset");
    // Gone after another page, as it is all as it comes.
    h.click("settings-Books");
    h.click("settings-reset");
    assert!(h.read(|r| !r.viewer.books.crop_margins() && r.base.settings.first_book == usual.first_book));
    h.click("settings-Viewer");
    assert!(!button());
    for page in ["General", "Library", "Privacy"] {
        h.click(&format!("settings-{page}"));
        h.click("settings-reset");
    }
    assert_eq!(h.read(|r| (r.base.settings.search_prompts, r.base.window.scheme())), (true, None));
    assert_eq!(h.read(|r| crate::prefs::Settings { search_prompts: false, ..*r.base.settings }), usual);
    assert!(h.read(|r| r.shell.lock.has_password()));
}

/// File names off the screen are off it everywhere but in the info panel, and
/// folders have numbers. Both last, and Reset brings the names back.
#[gpui::test]
fn hidden_names_are_nowhere(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let trip = root.join("trip");
    let words = |h: &mut Harness| {
        h.read(|r| {
            (
                r.browser
                    .status_meta(
                        &r.base.lib,
                        &r.base.settings,
                        r.base.record.private(),
                        &r.base.ingest,
                        &r.base.pictures,
                    )
                    .join(" "),
                r.base.names().folder_title(&trip),
            )
        })
    };
    h.keys("home right");
    let before = words(&mut h);
    assert!(before.0.contains(".jpg") || before.0.contains(".png"), "{before:?}");
    assert!(before.1.ends_with("trip"));
    open_page(&mut h, Page::Privacy);
    h.update(|r, cx| {
        r.base.settings.hide_file_names = true;
        r.base.settings.hide_folder_names = true;
        cx.notify();
    });
    h.keys("escape");
    let after = words(&mut h);
    assert!(!after.0.contains(".jpg") && !after.0.contains(".png"), "{after:?}");
    // The library folder is 1, and those in it follow in the sidebar's order.
    let folders = h.read(|r| r.base.lib.side_folders()[0].iter().map(|f| f.path.clone()).collect::<Vec<_>>());
    for (k, dir) in std::iter::once(&root).chain(&folders).enumerate() {
        let n = crate::i18n::tf("names.folder", &[("n", (k + 1).to_string())]);
        assert_eq!(h.read(|r| r.base.names().folder_title(dir)), n);
        assert_eq!(h.read(|r| r.base.names().row_alias(0, k.checked_sub(1))), Some(n));
    }
    // So has the question before one leaves the library.
    let first = crate::i18n::tf("names.folder", &[("n", "1".into())]);
    assert_eq!(h.read(|r| r.base.names().source_words(&r.base.lib.sources()[0])), (first, None));
    open_named(&mut h, "img_2.jpg");
    let title = h.read(|r| r.viewer.title(&r.base.lib, &r.base.settings, &r.base.nav)).unwrap();
    assert_eq!(title, (h.read(|r| r.viewer.panes[0].pages(&r.base.lib).counter()), None), "the place alone");
    let text = session_text(&mut h);
    assert!(text.contains("hide-file-names 1") && text.contains("hide-folder-names 1"));
    open_page(&mut h, Page::Privacy);
    h.click("settings-reset");
    assert!(h.read(|r| !r.base.settings.hide_file_names && !r.base.settings.hide_folder_names));
    assert_eq!(h.read(|r| r.viewer.title(&r.base.lib, &r.base.settings, &r.base.nav)).unwrap().0, "img_2.jpg");
}

/// The cards of the page set each.
#[gpui::test]
fn names_are_hidden_with_the_cards(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_page(&mut h, Page::Privacy);
    let now = |h: &mut Harness| h.read(|r| (r.base.settings.hide_file_names, r.base.settings.hide_folder_names));
    assert_eq!(now(&mut h), (false, false));
    h.update(|r, _| r.base.ingest.say("Took the stars off beach.jpg".into()));
    h.click("settings-file-names-1");
    assert_eq!(h.read(|r| r.base.ingest.note().cloned()), None, "a name said before goes too");
    assert_eq!(now(&mut h), (true, false));
    scroll_down(&mut h);
    h.click("settings-folder-names-1");
    assert_eq!(now(&mut h), (true, true));
    h.click("settings-folder-names-0");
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
    let c = h.wait_for(|r| r.base.lib.side_folders().first()?.last().map(|f| f.path.clone())).unwrap();
    h.update(|r, cx| {
        r.base.settings.hide_folder_names = true;
        r.set_scope(Scope::Folder(c.clone()), cx);
    });
    assert!(c.ends_with("c"));
    assert_eq!(h.read(|r| (r.base.names().numbered(&c), r.base.names().numbered(c.parent().unwrap()))), (true, false));
    assert!(drawn_bounds("crumb-1").is_some() && drawn_bounds("crumb-2").is_none());
}

/// The window opens where it was closed, or in the middle once the General page says so. Both are
/// in the session for the next start.
#[gpui::test]
fn the_window_opens_where_the_settings_say(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let text = session_text(&mut h);
    let line = text.lines().find(|l| l.starts_with("window ")).map(str::to_string);
    assert!(line.is_some(), "where it is: {text}");
    assert!(crate::session::last_window(&text).is_some());
    h.keys("ctrl-,");
    // The last of the page, which may be under what fits.
    h.keys("end");
    h.click("settings-window-place-1");
    assert!(h.read(|r| r.base.settings.center_window), "set");
    h.keys("escape");
    let text = session_text(&mut h);
    assert!(text.contains("center-window 1\n") && crate::session::last_window(&text).is_none(), "{text}");
}
