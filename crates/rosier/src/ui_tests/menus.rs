//! The menus and small buttons over the viewer, used with the mouse.

use super::pointer::{middle, over_pane};
use super::*;
use crate::ui::drawn_bounds;
use rosier_media::book::Layout;

/// Pane 0 with its comic of six pages, and its bars up.
fn over_the_comic(cx: &mut TestAppContext) -> Harness {
    let mut h = a_comic_and_a_picture(cx);
    h.cx.simulate_resize(gpui::size(px(1600.0), px(900.0)));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    over_pane(&mut h, 0);
    h
}

/// The row `name` of pane 0's book menu, clicked.
fn in_book_menu(h: &mut Harness, name: &str) {
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, PaneMenu::Book);
        cx.notify();
    });
    h.settle();
    h.click(name);
    assert!(h.read(|r| r.viewer.controls.menu().is_none()), "{name} closes the menu");
}

/// The rows of the book menu say how the pages lie, and only that: the book
/// stays at the page on screen, and the other pane as it is.
#[gpui::test]
fn the_book_menu_sets_the_direction_and_the_pairs(cx: &mut TestAppContext) {
    let mut h = over_the_comic(cx);
    let other = h.read(|r| r.viewer.panes[1].reading.layout);
    let start = h.read(|r| r.viewer.panes[0].reading.layout).expect("a book has a layout");
    assert_eq!((start.spread, start.rtl, start.cover), (true, true, true));
    let pages = |h: &mut Harness| {
        h.read(|r| r.viewer.panes[0].pages(&r.base.lib).view().map(|(pages, rtl)| (pages.len(), rtl)))
    };

    in_book_menu(&mut h, "book.ltr-0");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout), Some(Layout { rtl: false, ..start }));
    assert!(h.wait_frame(0));
    h.keys("right");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), pages(&mut h)), (1, Some((2, false))), "right goes on");

    in_book_menu(&mut h, "book.rtl-0");
    assert_eq!(
        h.read(|r| (
            r.viewer.panes[0].reading.page,
            r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.reads_rtl())
        )),
        (1, true)
    );
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.page), 0, "right goes back");

    // Two pages from the first on, then its cover alone again.
    in_book_menu(&mut h, "book.spread-0");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), pages(&mut h)), (0, Some((2, true))));
    in_book_menu(&mut h, "book.comic-0");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), pages(&mut h)), (0, Some((1, true))));
    in_book_menu(&mut h, "book.single-0");
    h.keys("left");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), pages(&mut h)), (1, Some((1, true))));
    assert_eq!(h.read(|r| r.viewer.panes[1].reading.layout), other);
}

/// A folder read as pages goes back to one picture at a time.
#[gpui::test]
fn the_book_menu_turns_the_pages_of_a_folder_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    over_pane(&mut h, 0);
    in_book_menu(&mut h, "book.spread-0");
    assert!(h.read(|r| r.viewer.panes[0].reading.layout.is_some_and(|l| l.spread && !l.cover)));
    in_book_menu(&mut h, "book.off-0");
    assert_eq!(h.read(|r| r.viewer.panes[0].reading.layout), None);
}

/// The × of a bookmark takes it away and turns no page; the row itself goes
/// to its page.
#[gpui::test]
fn a_bookmarks_cross_takes_it_away_and_stays_on_the_page(cx: &mut TestAppContext) {
    let mut h = over_the_comic(cx);
    for _ in 0..2 {
        h.keys("left");
        assert!(h.wait_frame(0), "D marks no page before it shows");
        h.keys("d");
    }
    let marks = |h: &mut Harness| {
        h.read(|r| {
            r.viewer
                .panes
                .pages(&r.base.lib, 0)
                .and_then(|p| p.bookmarks())
                .map(|m| m.iter().copied().collect::<Vec<_>>())
        })
    };
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), marks(&mut h)), (3, Some(vec![1, 3])));
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, PaneMenu::Book);
        cx.notify();
    });
    h.settle();
    h.click("bookmark-remove-0-1");
    assert_eq!((h.read(|r| r.viewer.panes[0].reading.page), marks(&mut h)), (3, Some(vec![3])));
    assert!(h.read(|r| r.viewer.controls.menu().is_some()), "the menu stays, for the next one");
}

/// The star of the rating a file has takes the rating away.
#[gpui::test]
fn the_star_clicked_again_takes_the_rating_away(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    for (star, want) in [(4, 4), (2, 2), (2, 0)] {
        over_pane(&mut h, 0);
        h.cx.simulate_mouse_move(middle("stars-0"), None, Modifiers::none());
        h.settle();
        assert_eq!(h.read(|r| r.viewer.controls.stars()), Some(0), "it opens under the pointer");
        // The row opens over a few frames, and the stars it cuts off take no
        // click.
        let whole = || drawn_bounds("stars-0").is_some_and(|row| row.contains(&middle("star-0-5")));
        for _ in 0..100 {
            if whole() {
                break;
            }
            h.cx.executor().advance_clock(Duration::from_millis(20));
            h.update(|_, cx| cx.notify());
            h.settle();
        }
        h.click(&format!("star-0-{star}"));
        assert_eq!(h.read(|r| r.base.lib.rating(i)), want);
    }
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(i), "nothing else was pressed");
}

/// A click on a prompt copies the whole of it, of which the panel shows a few
/// lines.
#[gpui::test]
fn a_click_copies_the_whole_prompt(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/ai");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long.png");
    let (prompt, negative) = (["a lighthouse at dusk"; 60].join(", "), ["blurry"; 80].join(", "));
    {
        let mut enc = png::Encoder::new(std::fs::File::create(&path).unwrap(), 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk(
            "parameters".into(),
            format!("{prompt}\nNegative prompt: {negative}\nSteps: 15, Seed: 42, Size: 8x8"),
        )
        .unwrap();
        enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
    }
    let path = path.canonicalize().unwrap();
    h.cx.simulate_resize(gpui::size(px(1600.0), px(1200.0)));
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("i");
    let read = h.wait_for(|r| {
        r.viewer.panes[0].info.as_ref().filter(|(at, info)| *at == i && info.generation.is_some()).map(drop)
    });
    assert!(read.is_some());
    h.settle();
    // The seed alone, and all the settings as they are written.
    let (seed, all) = ("42".to_string(), "Steps: 15, Seed: 42, Size: 8x8".to_string());
    let lines = [("info.prompt-0", &prompt), ("info.negative-0", &negative), ("info-seed-0", &seed)];
    for (line, want) in lines.into_iter().chain([("info-settings-0", &all)]) {
        h.click(line);
        assert_eq!(h.cx.read_from_clipboard().and_then(|c| c.text()).as_ref(), Some(want));
    }
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(i));
    // The histogram closes for every picture, and the prompt moves up.
    let prompt_y = || middle("info.prompt-0").y;
    let before = prompt_y();
    h.click("info-histogram-0");
    assert!(h.read(|r| !r.base.settings.histogram) && prompt_y() < before);
    let mut h = h.restart(cx);
    assert!(h.read(|r| !r.base.settings.histogram), "it stays closed");
}

/// The layouts picked by mouse, and the row under them that keeps the panes'
/// settings the same.
#[gpui::test]
fn the_layout_menu_sets_the_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let first = h.read(|r| r.viewer.panes[0].current());
    for (row, panes, side) in [("layout-3", 4, false), ("layout-1", 2, false), ("layout-2", 2, true)] {
        over_pane(&mut h, 0);
        let button = middle("layout");
        h.cx.simulate_mouse_move(button, None, Modifiers::none());
        h.settle();
        assert!(h.read(|r| r.viewer.controls.layouts), "it opens under the pointer");
        h.click(row);
        assert_eq!(
            h.read(|r| (r.viewer.panes.len(), r.viewer.panes.split_side(), r.viewer.controls.layouts)),
            (panes, side, false),
            "{row}"
        );
        assert_eq!(h.read(|r| r.viewer.panes[0].current()), first);
    }
    over_pane(&mut h, 0);
    let button = middle("layout");
    h.cx.simulate_mouse_move(button, None, Modifiers::none());
    h.settle();
    let before = h.read(|r| r.viewer.panes.sync_settings());
    h.click("sync-settings-row");
    assert_eq!(h.read(|r| r.viewer.panes.sync_settings()), !before);
}

/// In a narrow window the view's buttons are in the "…" menu, and do there
/// what they do in the bar.
#[gpui::test]
fn the_buttons_in_the_narrow_menu_work(cx: &mut TestAppContext) {
    let mut h = a_comic_and_a_picture(cx);
    h.cx.simulate_resize(gpui::size(px(560.0), px(700.0)));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1));
    over_pane(&mut h, 1);
    let before = h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[1].current(), r.viewer.panes.sync_view()));
    assert!(drawn_bounds("split-sync").is_none(), "not in the bar");
    h.click("split-more");
    h.click("split-sync");
    assert_eq!(h.read(|r| r.viewer.panes.sync_view()), !before.2);
    if !h.read(|r| r.viewer.controls.more) {
        h.click("split-more");
    }
    h.click("split-pip");
    assert!(h.wait_for(|r| r.viewer.pip.window().is_some().then_some(())).is_some(), "picture in picture opens");
    assert_eq!(h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[1].current())), (before.0, before.1));
}
