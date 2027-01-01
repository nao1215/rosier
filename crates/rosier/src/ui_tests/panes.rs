//! Several panes at once, and panes in sync.

use super::*;

/// A pane opened from the library goes on through the library's list when files
/// come and go. When the shown file goes, the next one shows.
#[gpui::test]
fn a_pane_opened_from_the_library_follows_its_list_when_files_change(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let root = h.read(|r| r.base.lib.sources()[0].path.clone());
    let first = h.read(|r| r.base.lib.find(&root.join("trip/img_2.jpg")).unwrap());
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let before = h.read(|r| r.viewer.panes[0].items.len());
    // A new picture elsewhere, and the shown one deleted.
    picture(&root.join("pngs/shot_9.png"), 32, 32, 9);
    std::fs::remove_file(root.join("trip/img_2.jpg")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(h.wait_for(|r| r.base.lib.find(&root.join("pngs/shot_9.png"))).is_some());
    h.wait_for(|r| (!r.base.ingest.is_reading()).then_some(()));
    let (items, new) =
        h.read(|r| (r.viewer.panes[0].items.clone(), r.base.lib.find(&root.join("pngs/shot_9.png")).unwrap()));
    assert_eq!((items.len(), items.contains(&new)), (before, true), "less the deleted file, and with the new one");
    let cur = h.read(|r| r.viewer.panes[0].current());
    assert_eq!(h.name(cur), "img_3.jpg", "the next picture took its place");
    assert!(h.wait_for(|r| (r.viewer.panes[0].screen.shown == cur).then_some(())).is_some(), "and shows");
}

#[gpui::test]
fn split_layouts_and_picking_panes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.keys("4");
    assert_eq!(
        h.read(|r| (r.viewer.panes.len(), r.viewer.panes.len(), r.viewer.panes.focused())),
        (4, 4, 1),
        "focus moves to the first empty pane"
    );
    h.keys("escape");
    assert_eq!(h.read(|r| r.viewer.picking_for()), Some(1));
    h.keys("right enter");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.panes[1].source.is_some())), (Screen::Split, true));
    h.keys("tab");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 2);
    h.update(|r, cx| r.screens().browse(Some(3), cx));
    h.keys("escape");
    assert_eq!(h.read(|r| (r.base.nav.screen(), r.viewer.picking_for())), (Screen::Split, None));
    h.keys("2");
    assert_eq!(h.read(|r| (r.viewer.panes.len(), r.viewer.panes.split_side())), (2, false));
    h.keys("2");
    assert!(h.read(|r| r.viewer.panes.split_side()), "2 again turns stacked into side by side");
    h.keys("1");
    assert_eq!(h.read(|r| (r.viewer.panes.len(), r.viewer.panes.len(), r.viewer.panes.focused())), (1, 1, 0));
}

#[cfg(feature = "devtools")]
#[gpui::test]
fn sharpening_an_empty_pane_leaves_it_settled(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("enter");
    h.keys("4");
    assert!(h.read(|r| r.viewer.panes[1].source.is_none()));
    h.update(|r, cx| r.viewer.sharpen(&r.base.lib, 1, 4000, cx));
    assert!(!h.read(|r| crate::optrace::sharpening(&r.viewer.panes[1])), "no picture, so nothing to wait for");
}

/// From a split back to one pane, the pane being looked at stays, with its
/// view, and a picture it was still loading arrives in it.
#[gpui::test]
fn one_pane_keeps_the_focused_one(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (a, b) = h.read(|r| {
        (r.base.lib.find(&src.join("trip/img_1.jpg")).unwrap(), r.base.lib.find(&src.join("pngs/shot_1.png")).unwrap())
    });
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, b, cx);
    });
    assert!(h.wait_frame(0) && h.wait_frame(1));
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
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
                1,
            )
            .zoom(2.0, (10.0, 0.0), cx);
    });
    let view = h.read(|r| (r.viewer.panes[1].view.zoom, r.viewer.panes[1].view.pan));
    h.keys("1");
    assert_eq!(
        h.read(|r| (r.viewer.panes.len(), r.viewer.panes.focused(), r.viewer.panes[0].current())),
        (1, 0, Some(b))
    );
    assert_eq!(h.read(|r| (r.viewer.panes[0].view.zoom, r.viewer.panes[0].view.pan)), view);
    // Again, with the second pane still loading its next picture.
    h.keys("2");
    h.update(|r, cx| r.play_in_pane(1, a, cx));
    assert!(h.wait_frame(1));
    let generation = h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        let far = r.viewer.panes[1].items.len() / 2 + 2;
        r.viewer.panes[1].jump(far);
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
                1,
            )
            .load(cx);
        let g = r.viewer.panes[1].generation;
        r.set_split(1, cx);
        g
    });
    assert_eq!(h.read(|r| r.viewer.panes[0].generation), generation);
    assert!(
        h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some(),
        "the picture arrives in the pane kept"
    );
}

/// In a split, the wheel over a pane makes it the focused one. The arrows
/// pressed next move that pane, not the one focused before.
#[gpui::test]
fn the_wheel_focuses_the_pane_it_moves(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let second = h.read(|r| r.browser.tiles.shown()[2]);
    h.update(|r, cx| r.play_in_pane(1, second, cx));
    assert!(h.wait_frame(1));
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    let (x, y, w, hgt) = h.read(|r| r.viewer.panes[1].view.rect);
    let at = point(px(x + w / 2.0), px(y + hgt / 2.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let before = h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[1].current()));
    h.cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, -1.0)),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1);
    let wheeled = h.read(|r| (r.viewer.panes[0].current(), r.viewer.panes[1].current()));
    assert_eq!(wheeled.0, before.0);
    assert_ne!(wheeled.1, before.1);
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), before.0, "the arrow moves the wheeled pane");
}

/// The info panel shows the prompt an AI image generator wrote into a PNG.
#[gpui::test]
fn the_info_panel_reads_a_generated_pictures_prompt(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/ai");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("duck.png");
    {
        let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let mut enc = png::Encoder::new(file, 8, 8);
        enc.set_color(png::ColorType::Rgb);
        enc.add_text_chunk(
            "parameters".into(),
            "photo of a duck\nNegative prompt: monochrome\nSteps: 15, Sampler: UniPC, Seed: 235284042".into(),
        )
        .unwrap();
        enc.write_header().unwrap().write_image_data(&[90; 8 * 8 * 3]).unwrap();
    }
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    h.keys("i");
    let g = h
        .wait_for(|r| {
            r.viewer.panes[0].info.as_ref().filter(|(at, _)| *at == i).and_then(|(_, info)| info.generation.clone())
        })
        .unwrap();
    assert_eq!((g.tool, g.prompt.as_str()), ("AUTOMATIC1111", "photo of a duck"));
    assert_eq!(g.negative.as_deref(), Some("monochrome"));
    assert_eq!(g.settings.as_deref(), Some("Steps: 15, Sampler: UniPC, Seed: 235284042"));
}

#[gpui::test]
fn pointer_over_a_pane_shows_its_controls(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)));
    // Clicking the media area focuses the pane and keeps it playing.
    h.cx.simulate_click(point(px(200.0), px(200.0)), Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 0);
}

/// Keys that play do nothing in an empty pane, which `2` gives the focus to.
/// Space there started its slideshow unseen, and the picture chosen next went
/// on by itself. Mute and the speed were set unseen too.
#[gpui::test]
fn keys_that_play_do_nothing_in_an_empty_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1);
    let set = |r: &Rosier| {
        let p = &r.viewer.panes[1];
        (p.play.slideshow, p.play.paused, p.play.muted, p.play.speed, p.play.interval, p.order, p.view.lock_view)
    };
    let before = h.read(set);
    h.keys("space s m > r z = .");
    assert_eq!(h.read(set), before);
}

/// A note over the right pane goes though `1` then moved that pane to the
/// front. It stayed up, as its timer looked for the pane by its old number.
#[gpui::test]
fn a_note_goes_after_its_pane_moved_to_the_front(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    open_named(&mut h, "img_1.jpg");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1);
    h.keys("home left");
    assert!(h.read(|r| r.viewer.panes[1].notes.note.is_some()));
    h.keys("1");
    assert!(h.read(|r| r.viewer.panes[0].notes.note.is_some()));
    h.cx.executor().advance_clock(Duration::from_secs(2));
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].notes.note.is_none()));
}

/// With four panes the bar at the top lies over the upper two, and acts on
/// the focused one. A press on its fit button went on to the pane under it,
/// which took the focus, so the lower panes could never be set.
#[gpui::test]
fn the_top_bar_acts_on_the_focused_pane_whichever_it_lies_over(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.set_split(4, cx));
    let shown = h.read(|r| r.browser.tiles.shown().to_vec());
    for ix in 0..4 {
        h.update(|r, cx| r.play_in_pane(ix, shown[ix + 1], cx));
    }
    let width = h.cx.update(|window, _| f32::from(window.viewport_size().width));
    let y = h.read(|r| r.base.window.titlebar_h()) + 30.0;
    for ix in 0..4 {
        h.cx.simulate_mouse_move(point(px(width / 2.0), px(y)), None, Modifiers::none());
        // The fit button is the second of the bar, after the layout. Left of
        // the bar a click is on the pane there, so the focus is set each time.
        let opens = (0..60)
            .map(|k| width / 2.0 - 240.0 + 8.0 * k as f32)
            .filter(|x| !to_board(point(px(*x), px(y))))
            .find(|x| {
                h.update(|r, cx| {
                    r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, ix);
                    cx.notify();
                });
                h.cx.simulate_click(point(px(*x), px(y)), Modifiers::none());
                h.settle();
                h.read(|r| r.viewer.controls.menu().is_some_and(|m| m.1 == PaneMenu::Fit))
            });
        assert!(opens.is_some(), "pane {ix}: the fit button");
        assert_eq!(
            h.read(|r| (r.viewer.panes.focused(), r.viewer.controls.menu())),
            (ix, Some((ix, PaneMenu::Fit))),
            "the press stays on the bar"
        );
        // The wheel over it does not step the pane under it either.
        let before: Vec<_> = h.read(|r| r.viewer.panes.iter().map(|p| p.current()).collect());
        h.cx.simulate_event(gpui::ScrollEvent {
            position: point(px(opens.unwrap()), px(y)),
            delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.current()).collect::<Vec<_>>()), before);
        assert_eq!(h.read(|r| r.viewer.panes.focused()), ix, "the wheel stays on the bar");
        h.update(|r, cx| {
            r.viewer.controls.close_menu();
            r.viewer.details.set_show_info(false);
            cx.notify();
        });
        // The details button at the right end lies over the second pane.
        h.cx.simulate_click(point(px(width - 34.0), px(y)), Modifiers::none());
        h.settle();
        assert_eq!(
            h.read(|r| (r.viewer.details.info_open(), r.viewer.panes.focused())),
            (true, ix),
            "the details of the focused pane"
        );
        h.update(|r, cx| {
            r.viewer.details.set_show_info(false);
            cx.notify();
        });
    }
}

/// Two quick presses in the info panel stay there. The second was a double
/// click on the pane, which went full screen.
#[gpui::test]
fn two_presses_in_the_info_panel_do_not_go_full_screen(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter i");
    assert!(h.wait_frame(0));
    let (x0, y0, w, _) = h.read(|r| r.viewer.panes[0].view.rect);
    let at = point(px(x0 + w - 100.0), px(h.read(|r| r.base.window.titlebar_h()) + y0 + 90.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let full = |h: &mut Harness| h.cx.update(|window, _| window.is_fullscreen());
    press(&mut h, at, 1);
    press(&mut h, at, 2);
    assert!(!full(&mut h), "in the panel");
    let beside = point(px(x0 + w / 3.0), at.y + px(60.0));
    press(&mut h, beside, 1);
    press(&mut h, beside, 2);
    assert!(full(&mut h), "on the picture it does");
}

/// When the pane under the magnifier is taken away, the wheel turned right
/// after does not ask for it. A right press on a video only focuses it.
#[gpui::test]
fn the_magnifier_goes_with_its_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.viewer.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[1].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[1].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    let at = point(px(x + w / 2.0), px(y + ph / 2.0 + top));
    h.update(|r, cx| r.loupe_at(at, crate::viewer::loupe::HeldBy::Key, cx));
    assert!(h.loupe_done());
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.set_split(1, cx);
        let turn = gpui::ScrollDelta::Lines(point(0.0, 1.0));
        assert!(
            !r.viewer.loupe_wheel(&r.base.lib, &r.base.settings, &r.base.nav, &mut r.base.input, &turn, cx),
            "the wheel is the pane's again"
        );
    });
    assert!(h.read(|r| r.viewer.magnifier.loupe().is_none()));
}

/// With the settings in sync, what is set for one pane goes to every pane,
/// a new one included, and stops when the sync is off. Which panes are heard
/// stays their own.
#[gpui::test]
fn settings_in_sync_go_to_every_pane(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.viewer.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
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
            .set_fit(Fit::Cover, cx);
    });
    let fits = |h: &mut Harness| h.read(|r| r.viewer.panes.iter().map(|p| p.view.fit).collect::<Vec<_>>());
    assert_eq!(fits(&mut h), [Fit::Cover, Fit::Contain], "each its own at first");
    h.keys("e");
    assert_eq!(fits(&mut h), [Fit::Cover, Fit::Cover], "the chosen pane's");
    // Set in either pane, with a key or from a menu.
    h.keys("= =");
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
                1,
            )
            .set_fit(Fit::Actual, cx);
    });
    h.keys("m r");
    h.read(|r| {
        assert!(r.viewer.panes.iter().all(|p| p.view.fit == Fit::Actual));
        assert!(r.viewer.panes.iter().all(|p| p.play.interval == r.viewer.panes[0].play.interval));
        assert!(r.viewer.panes[0].play.interval > crate::pane::Pane::empty().play.interval);
        assert!(r.viewer.panes.iter().all(|p| p.mode(false) == r.viewer.panes[0].mode(false)));
        assert_ne!(r.viewer.panes[0].mode(false), crate::pane::Pane::empty().mode(false));
        assert_eq!(
            r.viewer.panes.iter().map(|p| p.play.muted).collect::<Vec<_>>(),
            [true, false],
            "sound is each pane's"
        );
    });
    // The empty panes of a larger layout take them, not give theirs.
    h.keys("4");
    assert_eq!(fits(&mut h), [Fit::Actual; 4]);
    assert!(h.read(|r| r.session().sync_settings), "kept with the session");
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    h.keys("e");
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
            .set_fit(Fit::Cover, cx);
    });
    assert_eq!(fits(&mut h)[..2], [Fit::Cover, Fit::Actual], "off again");
}

/// An empty pane takes the settings of the others and never gives its own, also
/// when it is the chosen one and nothing was shared yet.
///
/// That is so for a layout made larger with sync on already, or one restored
/// with an empty pane chosen.
#[gpui::test]
fn an_empty_pane_does_not_reset_the_others_in_sync(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    h.keys("right enter e");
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
            .set_fit(Fit::Cover, cx);
    });
    let fits = |h: &mut Harness| h.read(|r| r.viewer.panes.iter().map(|p| p.view.fit).collect::<Vec<_>>());
    h.keys("2");
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1, "the empty pane is chosen");
    assert_eq!(fits(&mut h), [Fit::Cover; 2]);
    h.update(|r, cx| {
        r.viewer.panes.set_settings_shared(None);
        r.viewer.panes[1] = crate::pane::Pane::empty();
        cx.notify();
    });
    h.settle();
    assert_eq!(fits(&mut h), [Fit::Cover; 2], "as after a restart");
}

/// In sync, a step by hand moves every pane on by one from where it is. A
/// slideshow moves only its own, and so does every step once sync is off.
#[gpui::test]
fn a_step_in_sync_moves_every_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    h.update(|r, cx| {
        let i = r.viewer.panes[0].current().unwrap();
        r.play_in_pane(1, i, cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
    });
    h.keys("home");
    let n = h.read(|r| r.viewer.panes[0].items.len());
    let m = h.read(|r| r.viewer.panes[1].items.len());
    assert!(n > 4 && m > 2 && m != n, "lists of two lengths: {n} and {m}");
    let at = |h: &mut Harness| h.read(|r| (r.viewer.panes[0].pos, r.viewer.panes[1].pos));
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
                1,
            )
            .go_to_end(false, cx);
    });
    h.keys("right");
    assert_eq!(at(&mut h), (1, 0), "each its own at first");
    h.keys("e right");
    assert_eq!(at(&mut h), (2, 1), "both on by one, still one apart");
    h.keys("tab left");
    assert_eq!(at(&mut h), (1, 0), "from either pane");
    h.update(|r, cx| r.nav_button(true, cx));
    assert_eq!(at(&mut h), (2, 1));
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
    assert_eq!(at(&mut h), (3, 1), "a slideshow keeps its own time");
    h.keys("end");
    assert_eq!(at(&mut h), (n - 1, m - 1));
    h.keys("home");
    assert_eq!(at(&mut h), (0, 0));
    // An empty pane has nothing to step.
    h.keys("4");
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    h.keys("right");
    assert_eq!(at(&mut h), (1, 1));
    h.keys("e right");
    assert_eq!(at(&mut h), (2, 1), "off again");
}

/// With zoom and settings in sync, a step of every pane keeps the zoom. Each
/// took the view of another that was just set back for its next picture.
#[gpui::test]
fn a_step_in_sync_keeps_the_zoom_in_sync(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("y e");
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
            .zoom(2.0, (0.0, 0.0), cx);
    });
    for key in ["right", "right", "left", "end", "home"] {
        h.update(|r, cx| {
            // Nothing decoded ahead, as on quick steps.
            for p in r.viewer.panes.iter_mut() {
                p.ahead_mut().clear();
            }
            match key {
                "right" => r
                    .viewer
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
                    .by_hand(1, cx),
                "left" => r
                    .viewer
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
                    .by_hand(-1, cx),
                _ => r
                    .viewer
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
                    .end_by_hand(key == "end", cx),
            }
        });
        assert!(h.wait_for(|r| r.viewer.panes.iter().all(|p| p.on_screen()).then_some(())).is_some());
        assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.view.zoom).collect::<Vec<_>>()), [2.0; 4], "{key}");
    }
}

#[gpui::test]
fn synced_panes_zoom_and_pan_together(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let (a, b) = h.read(|r| {
        (r.base.lib.find(&src.join("trip/img_1.jpg")).unwrap(), r.base.lib.find(&src.join("trip/img_2.jpg")).unwrap())
    });
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(0, a, cx);
        r.play_in_pane(1, b, cx);
    });
    assert!(h.wait_frame(0) && h.wait_frame(1));
    // Apart: zooming one pane leaves the other.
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
            .zoom(2.0, (30.0, 10.0), cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].view.zoom), 1.0);
    // Y: the other pane takes the view at once, and follows from then on.
    h.keys("y");
    assert!(h.read(|r| r.viewer.panes.sync_view()));
    let view = |h: &mut Harness, ix: usize| h.read(|r| (r.viewer.panes[ix].view.zoom, r.viewer.panes[ix].view.pan));
    assert_eq!(view(&mut h, 1), view(&mut h, 0));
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
                1,
            )
            .zoom(1.5, (-50.0, 0.0), cx);
    });
    assert_eq!(view(&mut h, 0), view(&mut h, 1));
    assert!(view(&mut h, 0).0 > 2.9);
    // Stepping one pane on keeps the view: its next picture takes the other's.
    let before = view(&mut h, 0);
    h.keys("right");
    let next = h.read(|r| r.viewer.panes[1].generation);
    assert!(h.wait_for(|r| (r.viewer.panes[1].screen.shown_gen == next).then_some(())).is_some());
    assert_eq!(view(&mut h, 1), before, "the stepped pane");
    assert_eq!(view(&mut h, 0), before, "the other pane");
    h.keys("0");
    assert_eq!(view(&mut h, 0), (1.0, (0.0, 0.0)), "0 fits both");
    assert_eq!(view(&mut h, 1), (1.0, (0.0, 0.0)));
    // Y again: apart once more.
    h.keys("y");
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
            .zoom(2.0, (0.0, 0.0), cx);
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].view.zoom), 1.0);
}

#[gpui::test]
fn the_info_panel_reads_what_the_camera_recorded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/camera");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shot.jpg"), rosier_media::camera::tests::jpeg_taken_at("2016:02:03 10:33:36")).unwrap();
    let path = dir.join("shot.jpg").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].info.is_none()), "read only once the panel is open");
    h.keys("i");
    let taken =
        h.wait_for(|r| r.viewer.panes[0].info.as_ref().and_then(|(at, inf)| (*at == i).then(|| inf.taken.clone())));
    assert_eq!(taken.flatten().as_deref(), Some("2016-02-03 10:33"));
    h.keys("i");
    assert!(!h.read(|r| r.viewer.details.info_open()));
}

#[gpui::test]
fn the_fit_menu_sets_how_the_picture_fills_the_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right right enter");
    assert!(h.wait_frame(0));
    let (w, hgt) = h.read(|r| (r.viewer.panes[0].view.rect.2, r.viewer.panes[0].view.rect.3));
    // Stretch: the picture covers the whole pane.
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
            .set_fit(crate::pane::Fit::Stretch, cx);
    });
    let p = h.read(|r| r.viewer.panes[0].view.placement());
    assert_eq!((p.2, p.3), (w, hgt));
    // Actual size: one picture pixel per screen pixel; 0 goes to the whole
    // picture and back.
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
            .set_fit(crate::pane::Fit::Actual, cx);
    });
    let (full, scale) = h.read(|r| {
        (r.viewer.panes[0].view.full, r.viewer.panes[0].view.px_size.0 as f32 / r.viewer.panes[0].view.rect.2)
    });
    let p = h.read(|r| r.viewer.panes[0].view.placement());
    assert!((p.2 * scale - full.0 as f32).abs() < 1.0, "{p:?} for {full:?}");
    h.keys("0");
    assert!(h.read(|r| r.viewer.panes[0].view.zoom) != 1.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 1.0);
    // Kept for the next picture in that pane.
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.fit), crate::pane::Fit::Actual);
    // Over a picture, the player's keys and not a video's.
    let titles = h.read(|r| r.help_groups().into_iter().filter_map(|(t, _)| t).collect::<Vec<_>>());
    assert!(titles.contains(&"help.slideshow") && !titles.contains(&"help.video"), "{titles:?}");
    // Over a picture, Up and Down leave the volume (a video's) alone.
    let volume = h.read(|r| r.viewer.panes[0].play.volume);
    h.keys("down down up down");
    assert_eq!(h.read(|r| r.viewer.panes[0].play.volume), volume);
    // Esc with the menu open closes the menu and stays in the viewer.
    h.update(|r, _| r.viewer.controls.open_menu(0, PaneMenu::Fit));
    h.keys("escape");
    assert_eq!(h.read(|r| (r.viewer.controls.menu(), r.base.nav.screen())), (None, Screen::Split));
    // The layout menu too.
    h.update(|r, _| r.viewer.controls.layouts = true);
    h.keys("escape");
    assert_eq!(h.read(|r| (r.viewer.controls.layouts, r.base.nav.screen())), (false, Screen::Split));
    // A speed menu left set from a video that ended (a picture shows now) is
    // not open: the keys still work.
    h.update(|r, _| r.viewer.controls.open_menu(0, PaneMenu::Speed));
    let before = h.read(|r| r.viewer.panes[0].current());
    h.keys("right");
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), before);
}

/// Back to one pane, input for a pane that is gone acts on no pane, instead of
/// indexing past the panes.
///
/// That is a wheel turn or a click (gpui sends mouse events to the listeners of
/// the frame before) and the keys after it.
#[gpui::test]
fn input_for_a_pane_just_removed_is_ignored(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![src.join("trip/img_3.jpg")]);
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.set_split(4, cx);
        r.set_split(1, cx);
        // What the stale listeners of pane 3 do.
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 3);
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
                3,
            )
            .advance(Step::by_hand(1), cx);
    });
    assert_eq!(h.read(|r| (r.viewer.panes.len(), r.viewer.panes.focused())), (1, 0));
    h.keys("space");
    h.keys("right");
}

/// A slider held in a pane that goes (1 pressed while dragging) lets go at
/// the next move, and what is still sent to the pane does nothing.
#[gpui::test]
fn a_slider_held_in_a_pane_that_goes_lets_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Seek(1)));
        r.set_split(1, cx);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .seek(0.5);
        r.viewer
            .film_of(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                1,
            )
            .seek_by(5.0);
    });
    h.settle();
    h.cx.simulate_mouse_move(point(px(300.0), px(300.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.controls.slider().is_none()));
}
