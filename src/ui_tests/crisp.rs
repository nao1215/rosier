//! Small pictures enlarged sharply, in place of what the GPU makes of them.

use super::*;

/// The size of the sharp picture drawn in pane 0, if there is one.
fn drawn(r: &Rosier) -> Option<(i32, i32)> {
    let frame = r.panes[0].frame.as_ref()?;
    let image = r.crisp(0, frame);
    (image.id != frame.id).then(|| (i32::from(image.size(0).width), i32::from(image.size(0).height)))
}

fn long_side(r: &Rosier) -> i32 {
    let (w, h) = r.panes[0].px_size;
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
    h.update(|r, cx| r.toggle_sharp(false, cx));
    let size = h.wait_for(drawn).expect("made sharp");
    let long = h.read(long_side);
    assert!(size.0.max(size.1) <= long && size.0.max(size.1) > long * 3 / 4, "{size:?} in {long}");
    // Zoomed in twice, its pixels show as they are.
    h.update(|r, cx| r.zoom_pane(0, 8.0, (0.0, 0.0), cx));
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.keys("0 0");
    // One so small that it was given room for its edges is read again.
    h.keys("right");
    assert!(h.wait_for(|r| (r.panes[0].full == (300, 200)).then_some(())).is_some());
    assert!(h.wait_for(drawn).is_some());
    // One larger than the pane has nothing to gain.
    h.keys("right");
    assert!(h.wait_for(|r| (r.panes[0].full == (4000, 2500)).then_some(())).is_some());
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.keys("left");
    assert!(h.wait_for(drawn).is_some());
    h.update(|r, cx| r.toggle_sharp(false, cx));
    h.settle();
    assert_eq!(h.read(|r| (drawn(r), r.panes[0].crisps.len())), (None, 0), "as before, and let go");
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
    h.update(|r, cx| r.toggle_sharp(false, cx));
    h.settle();
    assert_eq!(h.read(drawn), None);
    h.update(|r, cx| r.toggle_sharp(true, cx));
    assert!(h.wait_for(drawn).is_some());
    let vertical = crate::book::Layout { spread: false, rtl: false, vertical: true, cover: false };
    h.update(|r, cx| r.set_layout(0, Some(vertical), cx));
    let sharp = |r: &Rosier| {
        let strip = &r.panes[0].strip;
        (strip.len() > 1 && strip.iter().all(|s| r.crisp(0, &s.image).id != s.image.id)).then_some(())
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
        r.test_gates.insert("crisp", gate);
        r.toggle_sharp(false, cx);
    });
    h.settle();
    assert!(h.read(|r| r.crisping.is_some()));
    h.update(|r, cx| r.toggle_sharp(false, cx));
    h.settle();
    open.try_send(()).unwrap();
    assert!(h.wait_for(|r| r.crisping.is_none().then_some(())).is_some());
    assert_eq!(h.read(|r| r.panes[0].crisps.len()), 0);
}
