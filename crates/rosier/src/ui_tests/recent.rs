//! The row of folders and books opened last in an empty pane.

use super::*;
use crate::entries::nr;

/// Opens ten folders f0 to f9 of three pictures each and a comic in turn from
/// the library (the comic last), then two panes, the second empty.
pub(super) fn opened_all(cx: &mut TestAppContext, tag: &str) -> Harness {
    let dir = TempDir::new(tag);
    let src = dir.0.join("Pictures");
    for f in 0..10u8 {
        for i in 0..3u8 {
            picture(&src.join(format!("f{f}/p{i}.png")), 32, 32, f * 20 + i);
        }
    }
    comic(&src.join("vol.cbz"), (0..4).map(|k| png(20, 30, k * 60)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    let first = h.read(|r| {
        let named = |i: &EntryIx| {
            r.base.lib.path(*i).unwrap().ends_with("p0.png") || r.base.lib.path(*i).unwrap().ends_with("vol.cbz")
        };
        r.base.lib.entries().numbers().filter(named).collect::<Vec<_>>()
    });
    assert_eq!(first.len(), 11);
    for i in first {
        h.update(|r, cx| r.open(i, cx));
        assert!(h.wait_frame(0));
    }
    h.keys("2");
    h
}

/// The items of the row, by name.
fn row(h: &mut Harness) -> Vec<String> {
    h.read(|r| {
        let items = r.viewer.recent.row().as_ref().map_or_default(|row| row.items.clone());
        items.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect()
    })
}

/// The middle of the row's item `k`.
fn item(k: usize) -> gpui::Point<gpui::Pixels> {
    crate::ui::drawn_bounds(&format!("recent-{k}")).expect("the item is drawn").center()
}

fn hover(h: &mut Harness, at: gpui::Point<gpui::Pixels>) {
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
}

fn folder_of(h: &mut Harness, ix: usize) -> String {
    h.read(|r| match &r.viewer.panes[ix].source {
        Some(crate::pane::PaneSource::Folder(d)) => d.file_name().unwrap().to_string_lossy().into_owned(),
        _ => String::new(),
    })
}

/// The empty pane offers what was opened, newest first. A click opens it
/// there and the next empty pane gets the row, with the one just opened
/// first. The last pane filled keeps the focus.
#[gpui::test]
fn a_click_fills_the_pane_and_goes_to_the_next(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-fill");
    assert_eq!(row(&mut h)[..4], ["vol.cbz", "f9", "f8", "f7"]);
    h.keys("4");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1);
    assert!(
        h.wait_for(|r| r.viewer.recent.row().as_ref().is_some_and(|row| !row.fans.is_empty()).then_some(())).is_some()
    );
    h.cx.simulate_click(item(2), Modifiers::none());
    h.settle();
    assert_eq!(
        (folder_of(&mut h, 1), h.read(|r| (r.viewer.panes.focused(), r.viewer.panes[1].items.len()))),
        ("f8".into(), (2, 3))
    );
    assert_eq!(row(&mut h)[..4], ["f8", "vol.cbz", "f9", "f7"], "in the next pane, in the new order");
    h.cx.simulate_click(item(1), Modifiers::none());
    assert!(h.wait_for(|r| r.viewer.panes[2].reading.book.is_some().then_some(())).is_some());
    h.cx.simulate_click(item(0), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes.focused(), r.viewer.recent.row().is_none())), (3, true), "all full");
}

/// With the library's thumbnails blurred the row is clear, as the filmstrip is.
#[gpui::test]
fn the_row_is_clear_when_the_library_is_blurred(cx: &mut TestAppContext) {
    let dir = TempDir::new("recent-clear");
    let src = dir.0.join("Pictures");
    std::fs::create_dir_all(src.join("bars")).unwrap();
    let bars = image::RgbImage::from_fn(256, 256, |x, _| image::Rgb([if x / 8 % 2 == 0 { 0 } else { 255 }; 3]));
    bars.save(src.join("bars/bars.png")).unwrap();
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| r.open(nr(0), cx));
    assert!(h.wait_frame(0));
    h.keys("2");
    let fan = |r: &Rosier| r.viewer.recent.row().as_ref()?.fans.values().next().map(|f| f.image.clone());
    let clear = h.wait_for(fan).unwrap();
    h.update(|r, cx| {
        r.base.settings.blur_thumbs = true;
        cx.notify();
    });
    let now = h.wait_for(|r| fan(r).filter(|f| f.id != clear.id)).expect("drawn from the others");
    let (now, clear) = (super::lock::lines(&now).unwrap(), super::lock::lines(&clear).unwrap());
    assert!(clear > 1000 && now * 10 > clear * 9, "{now} against {clear}");
}

/// The viewer never draws a thumbnail the library has blurred, with a picture, a
/// book or nothing in a pane, beside others or alone, whatever the size of the
/// filmstrip and with the pointer on the row.
#[gpui::test]
fn nothing_in_the_viewer_is_blurred(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-sweep");
    h.update(|r, _| r.base.settings.blur_thumbs = true);
    let files = h.read(|r| {
        let at = |end: &str| r.base.lib.entries().named(end).unwrap();
        [at("f3/p1.png"), at("vol.cbz")]
    });
    let (mut strips, mut rows) = (0, 0);
    for file in files {
        for panes in [1, 2, 4] {
            for size in [0, 100] {
                h.update(|r, cx| {
                    r.set_split(1, cx);
                    r.open(file, cx);
                    r.set_split(panes, cx);
                    r.base.settings.filmstrip_size = size;
                    r.viewer.controls.set_shown(true);
                    cx.notify();
                });
                h.settle();
                if panes > 1 {
                    hover(&mut h, item(0));
                    h.cx.executor().advance_clock(Duration::from_millis(600));
                    h.settle();
                }
                h.update(|r, cx| {
                    r.base.pictures.grid().blurred_drawn.set(0);
                    cx.notify();
                });
                h.settle();
                let (blurred, row) =
                    h.read(|r| (r.base.pictures.grid().blurred_drawn.get(), r.viewer.recent.row().is_some()));
                assert_eq!(blurred, 0, "{file} in {panes} panes, filmstrip {size}");
                strips += usize::from(h.read(|r| r.viewer.strip().slots > 0));
                rows += usize::from(row);
            }
        }
    }
    assert!(strips >= 4 && rows >= 8, "{strips} filmstrips and {rows} rows seen");
}

/// The second press of a double click on an item does nothing, though it lands
/// on what came up in the row's place.
#[gpui::test]
fn a_double_click_opens_once(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-double");
    let at = item(1);
    hover(&mut h, at);
    press(&mut h, at, 1);
    assert_eq!(folder_of(&mut h, 1), "f9");
    assert!(h.wait_frame(1));
    let before = h.read(|r| (r.viewer.panes.focused(), r.viewer.panes[1].pos));
    press(&mut h, at, 2);
    assert_eq!(h.read(|r| (r.viewer.panes.focused(), r.viewer.panes[1].pos)), before);
    assert!(!h.cx.update(|window, _| window.is_fullscreen()));
    // A double click later on is one again.
    press(&mut h, at, 1);
    press(&mut h, at, 2);
    assert!(h.cx.update(|window, _| window.is_fullscreen()));
}

/// Resting on the half-shown item slides the row and does not open it, up
/// to the end of the list. The row stays there when the pointer goes.
#[gpui::test]
fn the_ends_slide_the_row(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-slide");
    h.cx.simulate_resize(gpui::size(px(900.0), px(800.0)));
    h.settle();
    h.keys("4");
    let bounds = crate::ui::drawn_bounds("recent-row").unwrap();
    let max = h.read(|r| r.viewer.recent.row().as_ref().unwrap().track.max);
    assert!(max > 0.0);
    let (left, right) =
        (point(bounds.left() + px(30.0), bounds.center().y), point(bounds.right() - px(30.0), bounds.center().y));
    hover(&mut h, left);
    assert!(h.read(|r| !r.viewer.recent.row().as_ref().unwrap().sliding()), "nothing before the first");
    // Come up under a resting pointer, the row does not slide. The half-shown
    // item there has no white edge and stays shut.
    let x = h.read(|r| r.viewer.recent.row().as_ref().unwrap().track.w) - 20.0;
    h.update(|r, cx| r.offers().point(Some(x), false, 1.0, cx));
    assert!(h.read(|r| r.viewer.recent.row().as_ref().is_some_and(|row| !row.sliding() && row.marked().is_none())));
    press(&mut h, right, 1);
    assert_eq!(folder_of(&mut h, 1), "");
    hover(&mut h, right);
    assert!(h.read(|r| r.viewer.recent.row().as_ref().unwrap().sliding()));
    press(&mut h, right, 1);
    assert_eq!(folder_of(&mut h, 1), "", "half shown, it stays shut");
    let slid = |r: &Rosier| {
        r.viewer.recent.row().as_ref().is_some_and(|row| row.scroll == max && !row.sliding()).then_some(())
    };
    assert!(h.wait_for(slid).is_some(), "slid to the end and stopped");
    hover(&mut h, point(bounds.center().x, bounds.top() - px(60.0)));
    assert_eq!(h.read(|r| r.viewer.recent.row().as_ref().unwrap().scroll), max);
    hover(&mut h, left);
    assert!(
        h.wait_for(|r| r.viewer.recent.row().as_ref().is_some_and(|row| row.scroll == 0.0).then_some(())).is_some()
    );
    wheel(&mut h, bounds.center(), -1.0, Modifiers::none());
    assert_eq!(
        h.read(|r| r.viewer.recent.row().as_ref().unwrap().scroll),
        crate::viewer::ui::recent::PITCH,
        "a notch, an item"
    );
    wheel(&mut h, bounds.center(), 3.0, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.recent.row().as_ref().unwrap().scroll), 0.0);
}

#[gpui::test]
fn the_keys_choose_and_open(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-keys");
    h.keys("enter");
    assert_eq!(folder_of(&mut h, 1), "", "nothing chosen yet");
    h.keys("right right left end left");
    assert_eq!(h.read(|r| r.viewer.recent.row().as_ref().unwrap().chosen), Some(9));
    h.keys("home right enter");
    assert_eq!(folder_of(&mut h, 1), "f9");
    // A pane with a picture has its keys back.
    let pos = h.read(|r| r.viewer.panes[1].pos);
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[1].pos), pos + 1);
}

/// The menu of an item takes it off the row for good.
#[gpui::test]
fn one_taken_off_stays_off(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-forget");
    let at = item(1);
    for down in [true, false] {
        let button = gpui::MouseButton::Right;
        match down {
            true => h.cx.simulate_mouse_down(at, button, Modifiers::none()),
            false => h.cx.simulate_mouse_up(at, button, Modifiers::none()),
        }
        h.settle();
    }
    assert!(h.read(|r| r.menu_open() && r.viewer.magnifier.loupe().is_none()));
    h.keys("escape");
    assert!(h.read(|r| !r.menu_open() && r.base.nav.in_player()), "Esc closes the menu alone");
    h.cx.simulate_mouse_down(at, gpui::MouseButton::Right, Modifiers::none());
    h.cx.simulate_mouse_up(at, gpui::MouseButton::Right, Modifiers::none());
    h.settle();
    let forget = crate::ui::drawn_bounds("recent-forget").unwrap().center();
    h.cx.simulate_click(forget, Modifiers::none());
    h.settle();
    assert_eq!(row(&mut h)[..3], ["vol.cbz", "f8", "f7"]);
    assert_eq!(folder_of(&mut h, 1), "", "the click is not for the item");
    let mut h = h.restart(cx);
    h.keys("2");
    assert!(h.wait_for(|r| r.viewer.recent.row().is_some().then_some(())).is_some());
    assert_eq!(row(&mut h)[..3], ["vol.cbz", "f8", "f7"], "after a restart too");
}

/// Only what the user opens counts. Stepping by hand into the next folder does,
/// a slideshow going there does not, and nothing does in private mode.
#[gpui::test]
fn only_what_the_user_opens_counts(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-counts");
    let newest = |h: &mut Harness| {
        h.read(|r| r.base.lib.kept.recent().next().unwrap().file_name().unwrap().to_string_lossy().into_owned())
    };
    h.keys("1 escape");
    let last_of = |h: &mut Harness, folder: &str| {
        let end = Path::new(folder).join("p2.png");
        h.read(|r| r.base.lib.entries().numbers().find(|&i| r.base.lib.path(i).unwrap().ends_with(&end)).unwrap())
    };
    let i = last_of(&mut h, "f3");
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(newest(&mut h), "f3");
    h.keys("right");
    assert_eq!(newest(&mut h), "f4", "stepped into");
    let i = last_of(&mut h, "f6");
    h.keys("escape");
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer
            .stepper_of(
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
            .advance(Step::AUTO, cx);
    });
    assert!(h.read(|r| r.base.lib.path(r.viewer.panes[0].current().unwrap()).unwrap().ends_with("f7/p0.png")));
    assert_eq!(newest(&mut h), "f6", "the slideshow went on by itself");
    h.keys("ctrl-shift-n escape");
    let i = last_of(&mut h, "f1");
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_frame(0));
    assert_eq!(newest(&mut h), "f6", "private");
}

/// A folder gone from the library for a while (its drive out) comes back to
/// its place in the row that is up.
#[gpui::test]
fn one_that_was_away_comes_back_to_its_place(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-away");
    let before = row(&mut h);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("f8"));
    let away = h._dir.0.join("away");
    let count = h.read(|r| r.base.lib.entries().len());
    std::fs::rename(&dir, &away).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() < count).then_some(())).is_some());
    assert!(!row(&mut h).contains(&"f8".to_string()));
    std::fs::rename(&away, &dir).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == count).then_some(())).is_some());
    assert_eq!(row(&mut h), before);
}

/// The pages of the book under the pointer flip, as in the library, and
/// stop when it leaves.
#[gpui::test]
fn a_book_flips_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-flip");
    // Clear in the viewer, with the library's thumbnails blurred too.
    h.update(|r, _| r.base.settings.blur_thumbs = true);
    hover(&mut h, item(1));
    assert!(h.read(|r| r.browser.pointed().play.is_none()));
    hover(&mut h, item(0));
    let flips = |r: &Rosier| r.browser.pointed().play.as_ref().is_some_and(|tp| tp.frame.is_some()).then_some(());
    h.cx.executor().advance_clock(Duration::from_millis(600));
    assert!(h.wait_for(flips).is_some());
    h.update(|r, cx| r.tick(cx));
    assert!(h.read(|r| r.browser.pointed().play.is_some()), "the clock leaves it on");
    let page = h.read(|r| {
        r.browser
            .plays
            .frame(&r.base.settings, &r.base.nav, r.browser.pointed().play.as_ref().unwrap().entry)
            .map(|p| p.size(0).height.0)
    });
    assert!(page.is_some_and(|p| p >= 78), "{page:?} pixels high");
    hover(&mut h, item(1));
    assert!(h.read(|r| r.browser.pointed().play.is_none()));
}

/// A folder taken out of the library goes from the list with it, and a pane
/// too small for the row shows only its button.
#[gpui::test]
fn no_row_without_room_or_history(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-none");
    h.cx.simulate_resize(gpui::size(px(700.0), px(560.0)));
    h.settle();
    h.keys("4");
    assert!(h.read(|r| r.viewer.panes[r.viewer.panes.focused()].source.is_none() && r.viewer.recent.row().is_none()));
    h.cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    h.settle();
    assert!(h.read(|r| r.viewer.recent.row().is_some()));
    let id = h.read(|r| r.base.lib.sources()[0].id);
    h.update(|r, cx| r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx));
    assert!(h.wait_for(|r| r.base.lib.entries().is_empty().then_some(())).is_some());
    assert_eq!(h.read(|r| (r.base.lib.kept.recent().count(), r.viewer.recent.row().is_none())), (0, true));
    let conn = crate::db::open(&h._dir.0.join("data/rosier.db")).unwrap();
    assert!(crate::db::recent(&conn).unwrap().is_empty());
}

/// The item the keys are on is in sight as the pane gets narrower.
#[gpui::test]
fn the_chosen_item_stays_in_sight_in_a_narrower_pane(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-narrow");
    h.cx.simulate_resize(gpui::size(px(2400.0), px(800.0)));
    h.settle();
    h.keys("end");
    let last = h.read(|r| r.viewer.recent.row().as_ref().unwrap().chosen).unwrap();
    assert_eq!(h.read(|r| r.viewer.recent.row().as_ref().unwrap().scroll), 0.0, "all of them have room");
    h.cx.simulate_resize(gpui::size(px(700.0), px(800.0)));
    h.settle();
    let (scroll, wanted) = h.read(|r| {
        let row = r.viewer.recent.row();
        let row = row.as_ref().unwrap();
        (row.scroll, row.track.showing(last, row.scroll))
    });
    assert!(scroll > 0.0 && scroll == wanted, "{scroll} for {wanted}");
}

/// The pages of a comic flip again under a pointer that moves on, once a new file came.
#[gpui::test]
fn the_pages_flip_again_after_a_new_file(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-again");
    hover(&mut h, item(0));
    h.cx.executor().advance_clock(Duration::from_millis(600));
    assert!(h.wait_for(|r| r.browser.pointed().play.is_some().then_some(())).is_some());
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    picture(&src.join("f1/new.png"), 32, 32, 9);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&src.join("f1/new.png"))).is_some());
    h.settle();
    let at = item(0);
    hover(&mut h, gpui::point(at.x + px(3.0), at.y));
    h.cx.executor().advance_clock(Duration::from_millis(600));
    assert!(h.wait_for(|r| r.browser.pointed().play.is_some().then_some(())).is_some());
}

/// A file of a folder opened before, with a dot at the start of its name, given by itself
/// in private mode. The folder in the row neither shows it nor opens on it, then or after.
#[gpui::test]
fn a_dot_file_given_in_private_stays_out_of_the_row(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-dot");
    let f9 = h.read(|r| r.base.lib.sources()[0].path.join("f9"));
    picture(&f9.join(".dot.png"), 32, 32, 7);
    let stands = |h: &mut Harness| super::stacks::names(h, |r| r.base.lib.stand_for(&f9).collect());
    h.keys("ctrl-shift-n");
    h.update(|r, cx| {
        r.viewer.dropped(
            r.base.record.private(),
            &mut r.base.input,
            &mut r.base.ingest,
            &[f9.join(".dot.png")],
            Some(0),
            cx,
        );
    });
    assert!(
        h.wait_for(|r| r.viewer.panes[0].current().filter(|&i| r.base.lib.path(i).unwrap().ends_with(".dot.png")))
            .is_some()
    );
    h.settle();
    assert_eq!(stands(&mut h), ["p0.png", "p1.png", "p2.png"]);
    h.keys("ctrl-shift-n");
    h.settle();
    assert_eq!(stands(&mut h), ["p0.png", "p1.png", "p2.png"]);
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        cx.notify();
    });
    h.settle();
    assert_eq!(row(&mut h)[..2], ["vol.cbz", "f9"]);
    assert!(
        h.wait_for(|r| r.viewer.recent.row().as_ref().is_some_and(|row| !row.fans.is_empty()).then_some(())).is_some()
    );
    h.cx.simulate_click(item(1), Modifiers::none());
    h.settle();
    assert_eq!(super::stacks::names(&mut h, |r| r.viewer.panes[1].current().into_iter().collect()), ["p0.png"]);
}

/// The row goes with the filmstrip: with it turned off an empty pane stays empty, and the keys
/// of the row do nothing. On again, the row is back.
#[gpui::test]
fn the_row_goes_with_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = opened_all(cx, "recent-strip");
    assert!(!row(&mut h).is_empty());
    h.update(|r, cx| r.set_settings(|s| s.filmstrip = false, cx));
    h.settle();
    assert!(h.read(|r| r.viewer.recent.row().is_none()) && crate::ui::drawn_bounds("recent-0").is_none());
    let source = |h: &mut Harness| h.read(|r| r.viewer.panes[1].source.is_some());
    h.keys("right enter");
    assert!(!source(&mut h), "nothing opened");
    h.update(|r, cx| r.set_settings(|s| s.filmstrip = true, cx));
    h.settle();
    assert_eq!(row(&mut h)[..2], ["vol.cbz", "f9"]);
}
