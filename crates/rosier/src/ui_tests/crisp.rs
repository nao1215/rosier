//! Small pictures enlarged sharply, in place of what the GPU makes of them.

use super::*;
use crate::entries::nr;

/// The size of the sharp picture drawn in pane 0, if there is one.
fn drawn(r: &Rosier) -> Option<(i32, i32)> {
    let frame = r.viewer.panes[0].screen.frame.as_ref()?;
    let image = r.viewer.crisp(&r.base.settings, 0, frame);
    (image.id != frame.id).then(|| (i32::from(image.size(0).width), i32::from(image.size(0).height)))
}

fn long_side(r: &Rosier) -> i32 {
    let (w, h) = r.viewer.panes[0].view.px_size;
    w.max(h) as i32
}

#[gpui::test]
fn a_small_photo_is_sharp_only_while_it_is_set(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-photo");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 640, 400, 3);
    picture(&src.join("b.png"), 300, 200, 5);
    picture(&src.join("large.png"), 4000, 2500, 7);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.settle();
    assert_eq!(h.read(drawn), None, "off as rosier comes");
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    let size = h.wait_for(drawn).expect("made sharp");
    let long = h.read(long_side);
    assert!(size.0.max(size.1) <= long && size.0.max(size.1) > long * 3 / 4, "{size:?} in {long}");
    // Zoomed in twice, its pixels show as they are.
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
            .zoom(8.0, (0.0, 0.0), cx);
    });
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.keys("0 0");
    // One so small that it was given room for its edges is read again.
    h.keys("right");
    assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (300, 200)).then_some(())).is_some());
    assert!(h.wait_for(drawn).is_some());
    // One larger than the pane has nothing to gain.
    h.keys("right");
    assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (4000, 2500)).then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.keys("left");
    assert!(h.wait_for(drawn).is_some());
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    h.settle();
    assert_eq!(h.read(|r| (drawn(r), r.viewer.panes[0].crisps.len())), (None, 0), "as before, and let go");
}

#[gpui::test]
fn the_pages_of_a_book_are_sharp_before_they_are_turned_to(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-book");
    let src = dir.0.join("Pictures");
    comic(&src.join("a.cbz"), (0..8).map(|k| png(360, 520, k * 20)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    // The switch for photos is another one.
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.update(|r, cx| r.base.toggle_sharp(true, cx));
    assert!(h.wait_for(drawn).is_some());
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
    });
    let sharp = |r: &Rosier| {
        let strip = &r.viewer.panes[0].reading.column.pages;
        (strip.len() > 1 && strip.iter().all(|s| r.viewer.crisp(&r.base.settings, 0, &s.image).id != s.image.id))
            .then_some(())
    };
    assert!(h.wait_for(sharp).is_some(), "in the column those further down too");
}

#[gpui::test]
fn a_picture_left_is_not_made_sharp(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-left");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 640, 400, 3);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    let (open, gate) = async_channel::unbounded();
    h.update(|r, cx| {
        probe::close_gate("crisp", gate);
        r.base.toggle_sharp(false, cx);
    });
    h.settle();
    assert!(h.read(|r| r.viewer.crisping().is_some()));
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    h.settle();
    open.try_send(()).unwrap();
    assert!(h.wait_for(|r| r.viewer.crisping().is_none().then_some(())).is_some());
    assert_eq!(h.read(|r| r.viewer.panes[0].crisps.len()), 0);
}

/// In a column the pages are as sharp as they are wide now, those so small that
/// they were given room for their edges too.
#[gpui::test]
fn a_column_made_wider_is_made_sharp_again(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-column");
    let src = dir.0.join("Pictures");
    comic(&src.join("a.cbz"), (0..5).map(|k| png(200, 260, k * 20)));
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    let vertical = rosier_media::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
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
            .set_layout(Some(vertical), cx);
        r.base.toggle_sharp(true, cx);
    });
    let width = |r: &Rosier| {
        let page = r.viewer.panes[0].reading.column.pages.first()?;
        let sharp = r.viewer.crisp(&r.base.settings, 0, &page.image);
        (sharp.id != page.image.id).then(|| i32::from(sharp.size(0).width))
    };
    let before = h.wait_for(width).expect("made sharp");
    h.update(|r, cx| {
        r.viewer
            .strip_of(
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
            .zoom(0.6, cx);
    });
    let after = h.wait_for(|r| width(r).filter(|&w| w != before)).expect("made anew");
    assert!((f64::from(after) / f64::from(before) - 0.6).abs() < 0.03, "{before} to {after}");
}

/// A page turned to while it is being made sharp ahead is not made twice.
#[gpui::test]
fn a_page_turned_to_keeps_what_is_being_made(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-turned");
    let src = dir.0.join("Pictures");
    for k in 0..4u8 {
        picture(&src.join(format!("{k}.png")), 640, 400, k * 30);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    assert!(h.wait_for(drawn).is_some());
    let (open, gate) = async_channel::unbounded();
    probe::close_gate("crisp", gate);
    h.keys("right");
    // The one after it is being made, and held.
    assert!(h.wait_for(|r| (r.viewer.crisping().is_some() && drawn(r).is_some()).then_some(())).is_some());
    h.keys("right");
    h.settle();
    assert_eq!(h.read(drawn), None, "not done yet");
    open.try_send(()).unwrap();
    h.settle();
    assert!(h.read(|r| drawn(r).is_some()), "used as soon as it is there");
}

/// Filling the pane, a long strip would be larger than GPUs take, and is left
/// as it was.
#[gpui::test]
fn a_picture_too_large_for_the_gpu_is_left(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-long");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 2000, 60, 3);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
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
            .set_fit(crate::pane::Fit::Cover, cx);
        r.base.toggle_sharp(false, cx);
    });
    h.settle();
    assert_eq!(h.read(|r| (drawn(r), r.viewer.panes[0].crisps.len())), (None, 0));
}

/// Sharp pictures for every pane would take too much memory, so the one the keys
/// go to has its own and the others give theirs up.
#[gpui::test]
fn sharp_pictures_stay_within_their_memory(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-memory");
    let src = dir.0.join("Pictures");
    for k in 0..2u8 {
        picture(&src.join(format!("{k}.png")), 3000, 3000, k * 30);
    }
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("2");
    h.update(|r, cx| {
        for ix in 0..2 {
            r.play_in_pane(ix, nr(ix), cx);
            // As on a screen of 8K.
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
                    ix,
                )
                .set_fit(crate::pane::Fit::Cover, cx);
        }
        r.base.toggle_sharp(false, cx);
    });
    for ix in [0, 1, 0] {
        h.update(|r, cx| {
            for p in r.viewer.panes.iter_mut() {
                let long = p.view.rect.2.max(p.view.rect.3);
                p.state_mut().view.px_size =
                    ((p.view.rect.2 / long * 6400.0) as u32, (p.view.rect.3 / long * 6400.0) as u32);
            }
            r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, ix);
            cx.notify();
        });
        h.settle();
        let pixels = h.read(|r| {
            let sharp = r.viewer.panes.iter().flat_map(|p| &p.crisps).filter_map(|c| c.image.as_ref());
            sharp.map(|i| i64::from(i32::from(i.size(0).width)) * i64::from(i32::from(i.size(0).height))).sum::<i64>()
        });
        assert!((20_000_000..=64_000_000).contains(&pixels), "{pixels}");
    }
}

/// Shown at its own size a picture is itself again, also right after.
#[gpui::test]
fn at_its_own_size_a_picture_is_itself(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-own");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 640, 400, 3);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    assert!(h.wait_for(drawn).is_some());
    let fit = |h: &mut Harness, fit| {
        h.update(|r, cx| {
            r.viewer.panes[0].state_mut().view.fit = fit;
            cx.notify();
        });
    };
    fit(&mut h, crate::pane::Fit::Actual);
    h.settle();
    assert_eq!(h.read(|r| (drawn(r), r.viewer.panes[0].crisps.len())), (None, 0));
    fit(&mut h, crate::pane::Fit::Contain);
    assert!(h.wait_for(drawn).is_some());
}

/// One so small that it is read again for it is made before it is stepped to
/// as well.
#[gpui::test]
fn a_very_small_picture_is_made_sharp_ahead(cx: &mut TestAppContext) {
    let dir = TempDir::new("crisp-ahead");
    let src = dir.0.join("Pictures");
    picture(&src.join("a.png"), 640, 400, 3);
    picture(&src.join("b.png"), 300, 200, 5);
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.update(|r, cx| r.base.toggle_sharp(false, cx));
    let ahead = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        p.ahead
            .ready
            .iter()
            .any(|r| r.entry == Some(nr(1)) && p.crisps.iter().any(|c| c.of == r.image.id))
            .then_some(())
    };
    assert!(h.wait_for(ahead).is_some());
}
