//! The filmstrip along the bottom.

use super::*;

/// The filmstrip faded out takes no click. The second click of a double click
/// on a tile landed on it, and another picture opened.
#[gpui::test]
fn a_hidden_filmstrip_takes_no_click(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(!h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)));
    let pos = h.read(|r| r.viewer.panes[0].pos);
    let at = over_the_strip(&mut h);
    press(&mut h, at, 1);
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), pos);
}

/// A picture dragged down onto the filmstrip keeps following the pointer, and
/// letting go over the strip ends the drag. The strip, over the pane, keeps the
/// pointer from the pane's own listeners.
#[gpui::test]
fn a_pan_drag_follows_the_pointer_over_the_filmstrip(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().view.zoom = 4.0;
        cx.notify();
    });
    h.settle();
    let (x, top) = (x0 + w / 2.0, y0 + ph / 3.0);
    // Controls up first, so the strip is there to go over.
    h.cx.simulate_mouse_move(point(px(x), px(top)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(top)), gpui::MouseButton::Left, Modifiers::none());
    let bottom = y0 + ph - 108.0;
    h.cx.simulate_mouse_move(point(px(x), px(bottom)), Some(gpui::MouseButton::Left), Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.strip().x.is_some()), "the pointer is over the strip");
    let pan = h.read(|r| r.viewer.panes[0].view.pan);
    assert!((pan.1 - (bottom - top)).abs() < 0.5, "the picture came along: {pan:?}");
    h.cx.simulate_mouse_up(point(px(x), px(bottom)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].view.drag.is_none()), "let go over the strip");
}

/// Clicking a thumbnail in the filmstrip over a picture shows that picture, and
/// the strip follows it.
#[gpui::test]
fn clicking_a_filmstrip_thumbnail_shows_that_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let ((x0, y0, w, ph), pos, n) =
        h.read(|r| (r.viewer.panes[0].view.rect, r.viewer.panes[0].pos, r.viewer.panes[0].items.len()));
    // Controls up, then onto the thumbnail two after the current one.
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    let slots = crate::viewer::ui::filmstrip::strip_slots(w, n);
    let (centre, _, _) = crate::viewer::ui::filmstrip::strip_window(pos, n, slots, 0.0);
    let k = pos + 2;
    // A thumbnail at rest: centred on its slot, its middle 108 px above the
    // pane's bottom (bar 16 + 48 + 10, strip padding 6, half of 56).
    let at = point(px(x0 + w / 2.0 + (k as f32 - centre) * 62.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.strip().x.is_some()), "the pointer is over the strip");
    h.cx.simulate_click(at, Modifiers::none());
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), k);
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), h.read(|r| Some(r.viewer.panes[0].items[k])));
    // A click is not a step of the slideshow: no fade.
    assert!(h.read(|r| r.viewer.panes[0].screen.fade_from.is_none()));
}

/// A strip that stops being drawn under the pointer (the folder down to one
/// picture here) lets go of it. It does not slide on, and the controls can
/// hide.
#[gpui::test]
fn the_filmstrip_lets_go_of_the_pointer_when_it_goes(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    // On the strip's very right end.
    let slots = h.read(|r| crate::viewer::ui::filmstrip::strip_slots(w, r.viewer.panes[0].items.len()));
    let glass_w = slots as f32 * 62.0 - 6.0 + 20.0;
    let at = point(px(x0 + f32::midpoint(w, glass_w) - 10.0), px(y0 + ph - 108.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.strip().x.is_some(), r.viewer.strip().edge.0)), (true, 1), "resting on the end");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().list.queue.items.truncate(1);
        r.viewer.panes[0].state_mut().list.queue.pos = 0;
        cx.notify();
    });
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.strip().x, r.viewer.strip().edge.0)), (None, 0));
}

/// Sliding the filmstrip far keeps only the strip's own thumbnails marked as on
/// screen. The ones slid past may be let go again.
/// The filmstrip at its largest, over a library of small tiles, has thumbnails
/// of the size it draws them, blurred library or not. At its usual size it
/// shows the library's own.
#[gpui::test]
fn a_large_filmstrip_does_not_enlarge_small_thumbnails(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.update(|r, cx| {
        r.browser.set_tile_size(crate::theme::TILE_MIN);
        r.browser.packing_mut().dirty = true;
        cx.notify();
    });
    h.settle();
    open_named(&mut h, "img_2.jpg");
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    let side = |h: &mut Harness, size: u8, blur: bool| {
        h.update(|r, cx| {
            r.viewer.controls.set_shown(true);
            (r.base.settings.filmstrip_size, r.base.settings.blur_thumbs) = (size, blur);
            cx.notify();
        });
        h.settle();
        assert!(h.wait_for(|r| r.base.pictures.viewer_thumbs().get(i).map(|_| ())).is_some(), "in the filmstrip");
        h.read(|r| {
            (crate::thumb::px(r.base.pictures.viewer_thumbs().side()) as i32, r.base.pictures.has_viewer_apart())
        })
    };
    let scale = h.cx.update(|window, _| window.scale_factor());
    let need = (crate::viewer::ui::filmstrip::LARGEST * 1.7 * scale) as i32;
    for blur in [false, true] {
        let (px, apart) = side(&mut h, 100, blur);
        assert!(apart && px >= need, "{px} pixels for {need}, blur {blur}");
    }
    let (_, apart) = side(&mut h, 0, false);
    assert!(!apart || scale > 1.0, "the library's do");
}

#[gpui::test]
fn the_filmstrip_keeps_only_its_own_thumbnails_on_screen(cx: &mut TestAppContext) {
    // A folder far longer than the strip.
    let dir = TempDir::new("app");
    let src = dir.0.join("Pictures");
    for i in 0..60u8 {
        picture(&src.join(format!("long/p_{i:02}.jpg")), 32, 24, i.wrapping_mul(4));
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.wait_for(|r| (r.base.lib.entries().len() >= 60).then_some(()));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let n = h.read(|r| r.viewer.panes[0].items.len());
    // Every position in turn, as sliding the strip would show them.
    for pos in 0..n {
        h.update(|r, cx| {
            let p = r.viewer.panes[0].pos;
            r.viewer.strip_mut().shift = (0, p, pos as f32 - p as f32);
            cx.notify();
        });
        h.settle();
    }
    let (visible, wanted) = h.read(|r| (r.base.pictures.grid().visible.len(), r.base.pictures.grid().wanted.len()));
    assert!(n >= 60);
    assert!(visible <= 17, "{visible} thumbnails held as on screen");
    assert!(wanted <= 17, "{wanted} thumbnails asked for");
}

/// The strip is as large as the settings have it, answers where it is drawn, and
/// is not there when it is turned off.
#[gpui::test]
fn the_filmstrip_has_the_size_that_is_set(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let strip = |h: &mut Harness, size: u8, on: bool| {
        h.update(|r, cx| {
            r.base.settings.filmstrip_size = size;
            r.base.settings.filmstrip = on;
            cx.notify();
        });
        // The controls come up with the pointer.
        let (x, y, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
        for k in [3.0, 3.1] {
            h.cx.simulate_mouse_move(point(px(x + w / 2.0), px(y + ph / k)), None, Modifiers::none());
        }
        h.settle();
        crate::ui::floating().into_iter().find(|(name, _)| name == "filmstrip").map(|(_, b)| b)
    };
    let usual = strip(&mut h, 50, true).expect("it is there");
    let large = strip(&mut h, 100, true).expect("larger too");
    assert!((large.size.height / usual.size.height - 1.7).abs() < 0.01, "{usual:?} and {large:?}");
    assert_eq!(large.bottom(), usual.bottom(), "just over the bar");
    // The pointer on the first picture, as it is drawn now, picks that one.
    let first = gpui::point(large.left() + px(30.0), large.bottom() - px(30.0));
    let pos = h.read(|r| r.viewer.panes[0].pos);
    h.cx.simulate_mouse_move(first, None, Modifiers::none());
    h.settle();
    h.cx.simulate_click(first, Modifiers::none());
    h.settle();
    assert_ne!(pos, 0);
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 0);
    assert!(strip(&mut h, 100, false).is_none());
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert_eq!(h.read(|r| (r.base.settings.filmstrip, r.base.settings.filmstrip_size)), (false, 100));
}

/// Over a library of whole pictures in rows, a tall picture's thumbnail is far
/// narrower than high. The filmstrip draws the middle square of it, so it has
/// thumbnails of its own that are wide enough.
#[gpui::test]
fn a_large_filmstrip_does_not_enlarge_a_tall_thumbnail(cx: &mut TestAppContext) {
    let dir = TempDir::new("tall-strip");
    let src = dir.0.join("Pictures");
    for k in 0..3u8 {
        picture(&src.join(format!("p{k}.jpg")), 600, 1800, k * 40);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.update(|r, cx| {
        r.browser.set_tile_size(200.0);
        r.browser.set_justified(true);
        r.base.settings.filmstrip_size = 100;
        r.browser.packing_mut().dirty = true;
        cx.notify();
    });
    open_named(&mut h, "p1.jpg");
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.update(|r, cx| {
        r.viewer.controls.set_shown(true);
        cx.notify();
    });
    let size = h.wait_for(|r| r.base.pictures.viewer_thumbs().get(i).map(|t| t.size(0))).unwrap();
    let scale = h.cx.update(|window, _| window.scale_factor());
    let need = ((crate::viewer::ui::filmstrip::LARGEST * 1.7 + 4.0) * scale) as i32;
    let short = i32::from(size.width).min(i32::from(size.height));
    assert!(short >= need, "{short} pixels for {need}");
}
