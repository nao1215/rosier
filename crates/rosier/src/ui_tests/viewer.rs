//! One picture on screen, with steps, zoom, the controls and slideshows.

use super::*;
use crate::entries::nr;

/// A file the viewer cannot show says why, here that its contents cannot be
/// read.
#[gpui::test]
fn a_file_that_cannot_be_opened_says_why(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // From a picture that shows to the broken one: the reason and its name.
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let broken = h.read(|r| r.base.lib.entries().named("broken.jpg")).unwrap();
    h.update(|r, cx| r.play_in_pane(0, broken, cx));
    let error = h.wait_for(|r| r.viewer.panes[0].notes.error.clone()).unwrap();
    assert_eq!((error.reason, error.name.as_deref()), ("pane.reason_format", Some("broken.jpg")));
    // Gone and unreadable files are told apart.
    let dir = h._dir.0.clone();
    assert_eq!(crate::viewer::cannot_open(&dir.join("nothing.jpg")).reason, "pane.reason_missing");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = dir.join("locked.jpg");
        std::fs::write(&locked, b"x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads anything; the check only means something without it.
        if std::fs::File::open(&locked).is_err() {
            assert_eq!(crate::viewer::cannot_open(&locked).reason, "pane.reason_permission");
        }
    }
}

/// A picture opened while it is still being copied in says it cannot be
/// shown. Once the copy is done it shows, with nothing pressed.
#[gpui::test]
fn a_picture_opened_half_copied_shows_once_it_is_whole(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("broken.jpg"));
    let i = h.wait_for(|r| r.base.lib.find(&path).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.is_some().then_some(())).is_some());
    picture(&path, 77, 55, 200);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let shown = h.wait_for(|r| {
        let p = &r.viewer.panes[0];
        (p.view.full == (77, 55) && p.screen.frame.is_some() && p.notes.error.is_none()).then_some(())
    });
    assert!(shown.is_some(), "the whole picture shows");
}

/// Stars and favorites given in the viewer go to the picture on screen. Right
/// after a step, while the next picture is still loading, they wait. A
/// slideshow's time for a picture starts when it shows.
#[gpui::test]
fn marks_and_slideshow_wait_for_the_picture_to_show(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.browser.tiles.shown()[1]);
    h.update(|r, cx| r.play_in_pane(0, first, cx));
    assert!(h.wait_frame(0));
    assert_eq!(
        h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())),
        h.read(|r| r.viewer.panes[0].current())
    );
    // A jump far away, in one go: the picture before is still on screen.
    let (target, pending) = h.update(|r, cx| {
        let far = r.viewer.panes[0].items.len() / 2 + 2;
        r.viewer.panes[0].jump(far);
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
                0,
            )
            .load(cx);
        r.viewer.panes[0].state_mut().play.slideshow = true;
        r.viewer.panes[0].state_mut().play.shown_at = std::time::Instant::now() - std::time::Duration::from_secs(60);
        let due = r.viewer.panes[0].slide_due() && r.viewer.panes.pages(&r.base.lib, 0).is_some_and(|p| p.mark_ready());
        (r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target()), (r.viewer.panes[0].on_screen(), due))
    });
    assert!(!pending.0, "far from the first picture, the next one is not decoded ahead");
    assert_eq!(target, None, "no file to mark while the next one loads");
    assert!(!pending.1, "the slideshow waits for it");
    // Once it shows, it is the target.
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(
        h.read(|r| r.viewer.panes.pages(&r.base.lib, 0).and_then(|p| p.mark_target())),
        h.read(|r| r.viewer.panes[0].current())
    );
}

#[gpui::test]
fn wheel_over_a_picture_moves_on_and_ctrl_wheel_zooms(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let first = h.read(|r| r.viewer.panes[0].current());
    let at = point(px(200.0), px(200.0));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    let wheel = |y: f32, modifiers| gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(point(0.0, y)),
        modifiers,
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    };
    // Down: the next item; up: back again.
    h.cx.simulate_event(wheel(-1.0, Modifiers::none()));
    h.settle();
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), first);
    h.cx.simulate_event(wheel(1.0, Modifiers::none()));
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), first);
    assert!(h.wait_frame(0));
    // Ctrl + wheel zooms and stays on the same item.
    let zoom = h.read(|r| r.viewer.panes[0].view.zoom);
    h.cx.simulate_event(wheel(1.0, shortcut_mods()));
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].view.zoom) > zoom);
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), first);
    // Zoomed with the pointer at the pane's center, the center stays put:
    // the pointer is in window coordinates, below rosier's title bar.
    h.update(|r, _| r.viewer.panes[0].view_mut().reset());
    let ((x, y, w, hgt), titlebar) = h.read(|r| (r.viewer.panes[0].view.rect, r.base.window.titlebar_h()));
    let center = point(px(x + w / 2.0), px(titlebar + y + hgt / 2.0));
    h.cx.simulate_mouse_move(center, None, Modifiers::none());
    h.cx.simulate_event(gpui::ScrollEvent { position: center, ..wheel(1.0, shortcut_mods()) });
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes[0].view.pan), (0.0, 0.0));
}

/// Ctrl+R turns the picture on screen a quarter clockwise and keeps it in the
/// library database, the file untouched. Ctrl+Shift+R turns it back.
#[gpui::test]
fn ctrl_r_turns_a_picture_and_keeps_the_turn(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/turn");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wide.png");
    image::RgbImage::from_pixel(80, 40, image::Rgb([200, 30, 30])).save(&path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let full = |h: &mut Harness, want: (u32, u32)| {
        h.wait_for(|r| (r.viewer.panes[0].view.full == want).then_some(())).is_some()
    };
    assert!(full(&mut h, (80, 40)));
    h.keys("ctrl-r");
    assert!(full(&mut h, (40, 80)), "turned a quarter");
    let db = h.read(|r| r.base.home.db().to_path_buf());
    let kept = || crate::db::turns(&crate::db::open(&db).unwrap()).unwrap().get(&path).copied();
    // Written by the one writer of marks, a moment later.
    let kept_is = |h: &mut Harness, want: Option<u8>| h.wait_for(|_| (kept() == want).then_some(())).is_some();
    assert!(kept_is(&mut h, Some(1)));
    h.keys("ctrl-r");
    assert!(full(&mut h, (80, 40)), "upside down");
    assert!(kept_is(&mut h, Some(2)));
    h.keys("ctrl-shift-r");
    h.keys("ctrl-shift-r");
    assert!(full(&mut h, (80, 40)));
    assert!(kept_is(&mut h, None), "back as the file has it");
    // Pressed twice before the first turn shows: both count, upside down.
    h.update(|r, cx| {
        r.marker().turn(0, 1, cx);
        r.marker().turn(0, 1, cx);
    });
    assert!(kept_is(&mut h, Some(2)), "the second press is not lost");
    assert!(full(&mut h, (80, 40)));
    h.update(|r, cx| {
        r.marker().turn(0, 3, cx);
        r.marker().turn(0, 3, cx);
    });
    assert!(kept_is(&mut h, None));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is never written");
    // Plain R still changes the play order.
    let order = h.read(|r| r.viewer.panes[0].mode(false));
    h.keys("r");
    assert_ne!(h.read(|r| r.viewer.panes[0].mode(false)), order);
}

/// The mouse's side buttons go to the previous and next file.
#[gpui::test]
fn the_side_buttons_go_back_and_forward(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let first = h.read(|r| r.viewer.panes[0].current());
    let side = |h: &mut Harness, dir: gpui::NavigationDirection| {
        let at = point(px(400.0), px(300.0));
        let button = gpui::MouseButton::Navigate(dir);
        h.cx.simulate_event(gpui::MouseDownEvent {
            button,
            position: at,
            modifiers: Modifiers::none(),
            click_count: 1,
            first_mouse: false,
        });
        h.cx.simulate_event(gpui::MouseUpEvent { button, position: at, modifiers: Modifiers::none(), click_count: 1 });
        h.settle();
    };
    side(&mut h, gpui::NavigationDirection::Forward);
    let next = h.read(|r| r.viewer.panes[0].current());
    assert_ne!(next, first, "forward: the next file");
    side(&mut h, gpui::NavigationDirection::Back);
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), first, "back: the one before");
}

/// A key pressed with the pointer resting over the picture leaves the controls
/// up, as the pointer is still over the pane.
#[gpui::test]
fn a_key_leaves_the_controls_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    h.cx.simulate_mouse_move(point(px(x0 + w / 4.0), px(y0 + ph / 2.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)));
    h.keys("i");
    assert_eq!(h.read(|r| r.viewer.controls.pane()), Some(0));
    assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)));
}

/// A step in a list of one picture leaves it alone, as it has nowhere to go. It
/// loaded the picture again, which lost its zoom, and a video its tracks and
/// A-B loop.
#[gpui::test]
fn a_step_in_a_list_of_one_leaves_it_alone(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "late.jpg");
    h.update(|r, _| r.viewer.panes[0].state_mut().view.zoom = 2.0);
    let generation = h.read(|r| r.viewer.panes[0].generation);
    for keys in ["right", "left", "pagedown", "pageup"] {
        h.keys(keys);
        assert_eq!(
            h.read(|r| (r.viewer.panes[0].view.zoom, r.viewer.panes[0].generation)),
            (2.0, generation),
            "{keys}"
        );
    }
    // One that failed to open is tried again.
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().notes.error = Some(crate::viewer::cannot_open(Path::new("late.jpg")));
    });
    h.keys("right");
    assert_ne!(h.read(|r| r.viewer.panes[0].generation), generation);
}

/// The time spent in the library does not count for the picture shown. Back in
/// the viewer a slideshow moved on at once.
#[gpui::test]
fn a_slideshow_counts_from_the_return_to_the_viewer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_0.jpg");
    let was = h.read(|r| r.viewer.panes[0].current());
    h.keys("space escape");
    h.update(|r, _| r.viewer.panes[0].state_mut().play.shown_at = Instant::now() - Duration::from_secs(60));
    h.keys("enter");
    assert!(h.read(|r| r.base.nav.in_player() && r.viewer.panes[0].play.slideshow));
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), was);
    h.update(|r, _| r.viewer.panes[0].state_mut().play.shown_at = Instant::now() - Duration::from_secs(60));
    h.update(|r, cx| r.tick(cx));
    assert_ne!(h.read(|r| r.viewer.panes[0].current()), was, "it still runs");
}

/// Going back picture by picture, each is decoded ahead as going on does,
/// and the one just left is still there for turning round.
#[gpui::test]
fn the_picture_before_is_decoded_ahead_when_going_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_named(&mut h, "img_4.jpg");
    assert!(h.wait_frame(0));
    let at = |r: &Rosier, by: isize| r.viewer.panes[0].items[(r.viewer.panes[0].pos as isize + by) as usize];
    assert!(h.wait_for(|r| r.viewer.panes[0].ahead.is_ready(at(r, 1)).then_some(())).is_some(), "opened, the next one");
    for _ in 0..3 {
        h.keys("left");
        assert!(h.wait_frame(0));
        assert!(h.wait_for(|r| r.viewer.panes[0].ahead.is_ready(at(r, -1)).then_some(())).is_some());
        assert!(h.read(|r| r.viewer.panes[0].ahead.is_ready(at(r, 1))), "the one just left");
    }
    let shown = h.read(|r| r.viewer.panes[0].ahead.ready.len());
    assert!(shown <= 3, "{shown} kept");
    h.keys("right");
    assert!(h.wait_for(|r| r.viewer.panes[0].ahead.is_ready(at(r, 1)).then_some(())).is_some(), "going on again");
}

/// The focus moved by the wheel closes the menus of the pane it left. They
/// went on acting on that pane, or kept the keys without being drawn.
#[gpui::test]
fn menus_close_when_the_wheel_moves_the_focus(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter 2");
    assert!(h.wait_frame(0));
    let second = h.read(|r| r.browser.tiles.shown()[2]);
    h.update(|r, cx| r.play_in_pane(1, second, cx));
    assert!(h.wait_frame(1));
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        r.viewer.controls.open_menu(0, PaneMenu::More);
        cx.notify();
    });
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[1].view.rect);
    let at = point(px(x + w / 2.0), px(h.read(|r| r.base.window.titlebar_h()) + y + ph * 0.6));
    h.cx.simulate_mouse_move(at, None, Modifiers::none());
    wheel(&mut h, at, -1.0, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.panes.focused()), 1);
    assert_eq!(h.read(|r| r.viewer.controls.menu()), None);
    assert!(!h.read(|r| r.menu_open()), "the keys are back");
}

/// Pressing another menu's button with one open opens that one. It took a
/// second press.
#[gpui::test]
fn another_menus_button_opens_it_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let width = h.cx.update(|window, _| f32::from(window.viewport_size().width));
    let y = h.read(|r| r.base.window.titlebar_h()) + 30.0;
    h.cx.simulate_mouse_move(point(px(width / 2.0), px(y)), None, Modifiers::none());
    let at = |h: &mut Harness, open: fn(&Rosier) -> bool| {
        (0..60)
            .map(|k| width / 2.0 - 240.0 + 8.0 * k as f32)
            .filter(|x| !to_board(point(px(*x), px(y))))
            .find(|x| {
                h.update(|r, cx| {
                    r.close_menus();
                    cx.notify();
                });
                press(h, point(px(*x), px(y)), 1);
                h.read(open)
            })
            .expect("the button")
    };
    let fit = at(&mut h, |r| r.viewer.controls.menu().is_some_and(|m| m.1 == PaneMenu::Fit));
    let book = at(&mut h, |r| r.viewer.controls.menu().is_some_and(|m| m.1 == PaneMenu::Book));
    h.update(|r, cx| {
        r.close_menus();
        cx.notify();
    });
    press(&mut h, point(px(fit), px(y)), 1);
    press(&mut h, point(px(book), px(y)), 1);
    assert_eq!(h.read(|r| r.viewer.controls.menu()), Some((0, PaneMenu::Book)), "one press");
    press(&mut h, point(px(book), px(y)), 1);
    assert_eq!(h.read(|r| r.viewer.controls.menu()), None, "its own button closes it");
}

/// A move of a drag that comes late leaves the volume open.
///
/// Windows can hand over the last moves of a drag after the button came up.
/// They come without the button and off the slider, and closed the volume the
/// moment it was let go. A move made later closes it as ever.
#[gpui::test]
fn a_move_late_from_a_drag_leaves_the_volume_open(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let films = h._dir.0.join("Pictures/films");
    std::fs::create_dir_all(&films).unwrap();
    let movie = films.canonicalize().unwrap().join("movie.mkv");
    std::fs::copy(rosier_media::test_dir::from_root("tests/fixtures/tracks.mkv"), &movie).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&movie)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let hold = |r: &mut Rosier, cx: &mut gpui::Context<Rosier>| {
        r.viewer.controls.set_volume(Some(0));
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Volume(0)));
        cx.notify();
    };
    let (off, further) = (point(px(200.0), px(200.0)), point(px(210.0), px(210.0)));
    // The button up first, then the move that was on its way.
    h.update(hold);
    h.settle();
    h.cx.simulate_mouse_up(off, gpui::MouseButton::Left, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.controls.slider()), None);
    h.cx.simulate_mouse_move(further, None, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.controls.volume()), Some(0), "late from the drag");
    h.update(|r, _| {
        r.viewer.controls.set_let_go_at(r.viewer.controls.let_go_at().map(|t| t - Duration::from_secs(1)));
    });
    h.cx.simulate_mouse_move(off, None, Modifiers::none());
    assert_eq!(h.read(|r| r.viewer.controls.volume()), None, "the pointer moved on");
    // The move first, before the button up.
    h.update(hold);
    h.settle();
    h.cx.simulate_mouse_move(further, None, Modifiers::none());
    assert_eq!(h.read(|r| (r.viewer.controls.volume(), r.viewer.controls.slider())), (Some(0), None));
}

/// The screenshot tests' rest file takes the controls down at once, as
/// the pointer resting for the whole wait would.
#[gpui::test]
fn a_rest_takes_the_controls_down_at_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.cx.simulate_mouse_move(point(px(200.0), px(200.0)), None, Modifiers::none());
    h.settle();
    assert!(h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)), "the pointer just moved");
    h.update(|r, cx| r.viewer.controls.rest_pointer(cx));
    h.settle();
    assert!(!h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0)));
    assert!(!h.read(|r| r.viewer.controls.shown()));
}

/// The bottom bar stays up while the pointer rests on it, as the top bar does.
/// Hiding it took a button's tooltip away while it was being read. Off the bar,
/// it hides once the pointer has rested.
#[gpui::test]
fn the_bar_stays_up_under_the_pointer(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.cx.simulate_resize(gpui::size(px(901.0), px(701.0)));
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let rest = |h: &mut Harness| {
        h.update(|r, cx| {
            r.viewer.controls.set_moved_at(std::time::Instant::now() - crate::app::CONTROLS_IDLE);
            cx.notify();
        });
        h.settle();
        h.read(|r| r.viewer.controls_visible(&r.base.tagging, 0))
    };
    // Over the picture first: the bar comes up, then the pointer goes onto
    // it (16 px off the bottom, 48 px tall), low enough to miss the star in
    // its middle, which opens a row of its own.
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph - 21.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.viewer.controls.on_bar()), Some(0), "the pointer is on the bar");
    assert!(rest(&mut h), "resting on the bar keeps it up");
    h.cx.simulate_mouse_move(point(px(x0 + w / 2.0), px(y0 + ph / 3.0)), None, Modifiers::none());
    h.settle();
    assert_eq!(h.read(|r| r.viewer.controls.on_bar()), None);
    assert!(!rest(&mut h), "resting off the bar hides it");
}

/// A slideshow waits while its picture is magnified, and goes on after.
#[gpui::test]
fn a_slideshow_waits_for_the_magnifier(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let first = h.read(|r| r.viewer.panes[0].current());
    h.keys("s");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow));
    let at = h.magnify();
    let time_up = |h: &mut Harness| {
        h.update(|r, cx| {
            r.viewer.panes[0].state_mut().play.shown_at = Instant::now() - Duration::from_secs(90);
            r.tick(cx);
        });
        h.read(|r| r.viewer.panes[0].current())
    };
    assert_eq!(time_up(&mut h), first, "it moved on under the magnifier");
    assert!(h.read(|r| r.viewer.magnifier.loupe().is_some()));
    h.cx.simulate_mouse_up(point(px(at.0), px(at.1)), gpui::MouseButton::Right, Modifiers::none());
    h.update(|r, cx| r.tick(cx));
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), first, "its time starts again");
    assert_ne!(time_up(&mut h), first);
}

/// The magnifier held over a picture that is not decoded yet is away until the
/// picture comes and then back.
#[gpui::test]
fn the_magnifier_waits_for_the_next_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    let at = point(px(x + w / 2.0), px(y + ph / 2.0 + top));
    h.update(|r, cx| r.loupe_at(at, crate::viewer::loupe::HeldBy::Key, cx));
    assert!(h.loupe_done());
    // As while the next one is being read.
    let shown = h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        let shown = std::mem::replace(&mut p.state_mut().screen.shown_gen, 0);
        r.viewer.magnifier.update(&r.viewer.panes, &r.viewer.books, &r.base.lib, &r.base.settings, &r.base.nav, cx);
        assert!(
            r.viewer.magnifier.loupe().as_ref().is_some_and(|l| l.shown.is_none()),
            "held, and nothing old is shown"
        );
        shown
    });
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().screen.shown_gen = shown;
        r.viewer.magnifier.update(&r.viewer.panes, &r.viewer.books, &r.base.lib, &r.base.settings, &r.base.nav, cx);
    });
    assert!(h.loupe_done(), "back with the picture");
}

/// However the viewer comes back from the library, with 1, 2 or 4, a picture
/// chosen for another pane, or P, a slideshow counts from then.
#[gpui::test]
fn a_slideshow_counts_from_the_return_however_it_comes(cx: &mut TestAppContext) {
    for way in ["2", "4", "choose", "p"] {
        let mut h = Harness::open(cx, true);
        four_panes(&mut h);
        h.keys("2");
        h.update(|r, _| r.viewer.panes[0].state_mut().play.slideshow = true);
        h.keys("escape");
        let was = h.read(|r| r.viewer.panes[0].current());
        h.update(|r, _| r.viewer.panes[0].state_mut().play.shown_at = Instant::now() - Duration::from_secs(60));
        match way {
            "choose" => h.update(|r, cx| r.play_in_pane(1, nr(0), cx)),
            _ => h.keys(way),
        }
        h.update(|r, cx| r.tick(cx));
        assert_eq!(h.read(|r| r.viewer.panes[0].current()), was, "{way}");
    }
}

/// Home and End leave alone a pane already there. Loaded again, a video lost
/// its tracks and A-B loop.
#[gpui::test]
fn an_end_already_reached_is_not_loaded_again(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    four_panes(&mut h);
    h.keys("e");
    for key in ["home", "end"] {
        h.keys(key);
        let before = h.read(|r| r.viewer.panes.iter().map(|p| p.generation).collect::<Vec<_>>());
        h.keys(key);
        assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.generation).collect::<Vec<_>>()), before, "{key}");
    }
}

/// X holds the magnifier up for as long as it is down. A page turned meanwhile
/// shows in it, and leaving the viewer takes it away.
#[gpui::test]
fn x_holds_the_magnifier_up(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    h.cx.simulate_mouse_move(point(px(x + w / 2.0), px(y + ph / 2.0)), None, Modifiers::none());
    let press = |h: &mut Harness, down: bool| {
        let keystroke = gpui::Keystroke::parse("x").unwrap();
        if down {
            h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false });
        } else {
            h.cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        h.settle();
    };
    press(&mut h, true);
    assert!(h.loupe_done(), "up while X is down");
    // A move with no button pressed keeps it.
    h.cx.simulate_mouse_move(point(px(x + w / 2.0 + 20.0), px(y + ph / 2.0)), None, Modifiers::none());
    assert!(h.loupe_done());
    let before = h.read(|r| r.viewer.magnifier.loupe().as_ref().unwrap().shown.as_ref().unwrap().0.id);
    h.keys("right");
    h.update(|r, cx| r.tick(cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h.update(|r, cx| r.tick(cx));
    assert!(h.loupe_done(), "still up on the next picture");
    assert_ne!(h.read(|r| r.viewer.magnifier.loupe().as_ref().unwrap().shown.as_ref().unwrap().0.id), before);
    press(&mut h, false);
    assert!(h.read(|r| r.viewer.magnifier.loupe().is_none()), "gone with the key");
    press(&mut h, true);
    assert!(h.loupe_done());
    h.keys("escape");
    assert!(h.read(|r| r.viewer.magnifier.loupe().is_none()), "not over the library");
}

/// A video whose name ends in a bare `_360` or `_180` opens looked around in
/// only when it has the shape of a VR video (#309). An ordinary 360p one was
/// bent. Paused or not, the frame after the first shows it so.
#[gpui::test]
fn a_name_ending_in_360_is_vr_only_in_the_shape_of_one(cx: &mut TestAppContext) {
    if !rosier_media::mpv::can_load() {
        eprintln!("libmpv not found: skipped");
        return;
    }
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/clips");
    std::fs::create_dir_all(&dir).unwrap();
    let root = rosier_media::test_dir::from_root("tests");
    let (flat, wide) = (root.join("fixtures/clip.webm"), root.join("screens/sphere/stage_180_LR.webm"));
    for (from, name) in [(&flat, "DASH_360.webm"), (&wide, "city_360.webm"), (&flat, "flat_180_LR.webm")] {
        std::fs::copy(from, dir.join(name)).unwrap();
    }
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    use rosier_media::sphere::Cover;
    for paused in [false, true] {
        for (name, cover) in [
            ("DASH_360.webm", None),
            ("city_360.webm", Some(Cover::Full)),
            // Said plainly, it is VR whatever its shape.
            ("flat_180_LR.webm", Some(Cover::Half)),
        ] {
            let path = dir.join(name);
            let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
            h.update(|r, cx| {
                // Again and again: on a slow computer the two seconds were
                // over first, and the next video took the pane.
                r.viewer.panes[0].state_mut().list.order = PlayOrder::RepeatOne;
                r.play_in_pane(0, i, cx);
                r.viewer.panes[0].state_mut().play.paused = paused;
                if let Some(v) = &r.viewer.panes[0].play.video {
                    v.set_paused(paused);
                }
            });
            assert!(
                h.wait_for(|r| {
                    let p = &r.viewer.panes[0];
                    (p.screen.shown_gen == p.generation && p.screen.frame.is_some() && p.around.named.is_none())
                        .then_some(())
                })
                .is_some(),
                "{name} shows, paused: {paused}"
            );
            assert_eq!(h.read(|r| r.viewer.panes[0].around.mode.map(|m| m.cover)), cover, "{name}, paused: {paused}");
        }
    }
}

/// A move that comes in at a point outside the window in the middle of a drag
/// is left out, and the drag goes on from the last point inside.
///
/// On the Windows runner one came at the screen's (0, 0) while the pointer
/// itself stayed on its path. The turn or pan stopped at its limit on the way
/// there and did not come back on the way back.
#[gpui::test]
fn regression_a_drag_leaves_out_a_move_outside_the_window(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    // A 180° view (V steps 360°, 180° 3D, 360° 3D, then 180°), turned
    // right: a turn further right stops at the filmed half's edge.
    h.keys("v v v v");
    assert_eq!(h.read(|r| r.viewer.panes[0].around.mode.map(|m| m.cover)), Some(rosier_media::sphere::Cover::Half));
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().around.view.yaw = 20.0;
        cx.notify();
    });
    h.settle();
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let (x, y) = (x0 + w / 2.0, y0 + ph / 2.0);
    let left = Some(gpui::MouseButton::Left);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    h.settle();
    // Straight up, with one move at the window's corner on the way.
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 30.0)), left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(-40.0), px(-40.0)), left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 150.0)), left, Modifiers::none());
    h.settle();
    let yaw = h.read(|r| r.viewer.panes[0].around.view.yaw);
    assert!((yaw - 20.0).abs() < 1e-3, "a drag straight up does not turn sideways: yaw {yaw}");
    assert!(h.read(|r| r.viewer.panes[0].around.view.pitch) < -3.0, "and it tilts");
    h.cx.simulate_mouse_up(point(px(x), px(y - 150.0)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
}

/// When the last moves of a drag never came, only the release, the view goes to
/// where the button was let go.
///
/// On the Windows runner the last two of five moves did not arrive before the
/// release, and the view stopped short of the drag.
#[gpui::test]
fn regression_a_drag_ends_where_the_button_is_let_go(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("v v v v");
    h.settle();
    let (x0, y0, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let (x, y) = (x0 + w / 2.0, y0 + ph / 2.0);
    let left = Some(gpui::MouseButton::Left);
    h.cx.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    h.settle();
    h.cx.simulate_mouse_down(point(px(x), px(y)), gpui::MouseButton::Left, Modifiers::none());
    h.cx.simulate_mouse_move(point(px(x), px(y - 30.0)), left, Modifiers::none());
    h.settle();
    let short = h.read(|r| r.viewer.panes[0].around.view.pitch);
    h.cx.simulate_mouse_up(point(px(x), px(y - 150.0)), gpui::MouseButton::Left, Modifiers::none());
    h.settle();
    let mut whole = rosier_media::sphere::View::default();
    whole.drag(0.0, -150.0, w);
    let pitch = h.read(|r| r.viewer.panes[0].around.view.pitch);
    assert!(
        (pitch - whole.pitch).abs() < 1e-3,
        "{pitch} after the release, {short} at the last move, {} the whole drag",
        whole.pitch
    );
    assert!(h.read(|r| r.viewer.panes[0].view.drag.is_none()));
}

/// Holding the interval's + steps on until let go, and letting go adds no extra
/// step. Pressed again quickly, it does not step twice as fast.
#[gpui::test]
fn holding_the_interval_steps_once_per_beat(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let secs = |h: &mut Harness| h.read(|r| r.viewer.panes[0].play.interval.as_secs());
    let start = secs(&mut h);
    // Pressed, let go and pressed again within the first moment.
    h.update(|r, cx| r.viewer.controls.hold_interval(0, 1, cx));
    h.update(|r, _| r.viewer.controls.set_interval(None));
    h.update(|r, cx| r.viewer.controls.hold_interval(0, 1, cx));
    h.cx.executor().advance_clock(Duration::from_millis(400 + 110 * 4 + 50));
    h.settle();
    let stepped = secs(&mut h) - start;
    assert!((4..=5).contains(&stepped), "one press repeating: {stepped} steps");
    assert!(h.read(|r| r.viewer.controls.interval_repeated()), "its click then adds nothing");
}

/// The marks of a removed folder do not go to a new picture. The database gives
/// the numbers of the folder's files out again, so a mark still kept by number
/// would go to the next picture that comes in.
#[gpui::test]
fn marks_of_a_removed_folder_do_not_go_to_a_new_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let src = h.read(|r| r.base.lib.sources()[0].path.clone());
    let n = h.read(|r| r.base.lib.entries().len());
    let other = h._dir.0.join("Other");
    for i in 0..4 {
        picture(&other.join(format!("other_{i}.png")), 30, 30, i);
    }
    h.update(|r, cx| r.folders_picked(vec![other], r.base.record.private().origin(), cx));
    assert!(
        h.wait_for(|r| (r.base.lib.entries().len() == n + 4 && !r.base.ingest.is_reading()).then_some(())).is_some()
    );
    h.update(|r, cx| {
        let theirs = |r: &Rosier| {
            (0..n + 4).filter(|&i| !r.base.lib.entries()[nr(i)].path.starts_with(&src)).collect::<Vec<_>>()
        };
        for i in theirs(r) {
            r.marker().toggle_favorite(On::test(), nr(i), cx);
            r.browser.set_rating(On::test(), &mut r.base, nr(i), 4, cx);
            r.marker().toggle_hidden(nr(i), cx);
        }
    });
    h.settle();
    // One of them is gone from the list before the folder is.
    std::fs::remove_file(h._dir.0.join("Other/other_3.png")).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (r.base.lib.entries().len() == n + 3 && !r.base.ingest.is_reading()).then_some(())).is_some()
    );
    let id = h.read(|r| r.base.lib.sources().iter().find(|s| s.path != src).unwrap().id);
    h.update(|r, cx| r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx));
    assert!(h.wait_for(|r| (r.base.lib.entries().len() == n && !r.base.ingest.is_reading()).then_some(())).is_some());
    for i in 0..4 {
        picture(&src.join(format!("trip/new_{i}.png")), 30, 30, 9);
    }
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    assert!(
        h.wait_for(|r| (r.base.lib.entries().len() == n + 4 && !r.base.ingest.is_reading()).then_some(())).is_some()
    );
    for i in 0..n + 4 {
        let marks = h.read(|r| (r.base.lib.is_favorite(nr(i)), r.base.lib.rating(nr(i)), r.base.lib.is_hidden(nr(i))));
        assert_eq!(marks, (false, 0, false), "picture {i}, just come in, has marks");
    }
}

/// A folder that could not be taken out loses no place that was not saved yet. The library is
/// read again then, and the places are saved before that.
#[gpui::test]
fn a_folder_that_stays_keeps_its_unsaved_places(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (source, item) = h.read(|r| (r.base.lib.sources()[0].id, r.base.lib.entries()[nr(0)].id));
    let conn = crate::db::open(&h.read(|r| r.base.home.db().to_path_buf())).unwrap();
    conn.execute_batch("CREATE TRIGGER stay BEFORE DELETE ON source BEGIN SELECT RAISE(ABORT, 'locked'); END").unwrap();
    h.update(|r, cx| {
        let place = crate::db::Watch { position: 7.0, duration: Some(60.0), at: 1, finished: false };
        r.base.record.note(r.base.lib.a_place(item, place));
        r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, source, cx);
    });
    assert!(h.wait_for(|r| r.base.ingest.note().map(|_| ())).is_some(), "the failure is said");
    let saved = || conn.query_row("SELECT position FROM watch WHERE item_id = ?1", [item], |r| r.get::<_, f64>(0));
    assert_eq!(h.wait_for(|_| saved().ok()), Some(7.0));
}

#[gpui::test]
fn the_next_picture_is_decoded_ahead(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let first = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("trip/img_0.jpg")).unwrap());
    h.update(|r, _| r.browser.select(first));
    h.keys("enter");
    assert!(h.wait_frame(0));
    let next = h.read(|r| r.viewer.panes[0].items[r.viewer.panes[0].pos + 1]);
    for _ in 0..100 {
        h.settle();
        if h.read(|r| r.viewer.panes[0].ahead.is_ready(next)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(h.read(|r| r.viewer.panes[0].ahead.is_ready(next)));
    // Right shows it in the same frame, with no decode in between.
    h.cx.simulate_keystrokes("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].screen.shown), Some(next));
    // Left goes back to the kept picture just as fast.
    h.cx.simulate_keystrokes("left");
    assert_eq!(h.read(|r| r.viewer.panes[0].screen.shown), Some(first));
}

/// From the library's All view, the next picture after a folder's last is
/// the first of the next folder, as the tiles go.
#[gpui::test]
fn the_next_picture_can_be_in_the_next_folder(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let last_png = h.read(|r| r.base.lib.find(&r.base.lib.sources()[0].path.join("pngs/shot_2.png")).unwrap());
    let after =
        h.read(|r| r.browser.tiles.shown()[r.browser.tiles.shown().iter().position(|&i| i == last_png).unwrap() + 1]);
    assert_ne!(
        h.read(|r| r.base.lib.path(after).and_then(|p| p.parent()).map(Path::to_path_buf)),
        h.read(|r| r.base.lib.path(last_png).and_then(|p| p.parent()).map(Path::to_path_buf)),
        "the tile after is in another folder"
    );
    h.update(|r, _| r.browser.select(last_png));
    h.keys("enter");
    assert!(h.wait_frame(0));
    h.keys("right");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(after));
    h.keys("left");
    assert_eq!(h.read(|r| r.viewer.panes[0].current()), Some(last_png));
}

#[gpui::test]
fn zero_toggles_fit_and_actual_size(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (32, 32));
    h.keys("0");
    // A 32 px picture at actual size is 32 px of the screen, less than the wheel zooms out to.
    let drawn = |h: &mut Harness| {
        h.read(|r| {
            let p = &r.viewer.panes[0];
            let fitted = p.view.rect.2.min(p.view.rect.3) * p.view.px_size.0 as f32 / p.view.rect.2;
            fitted * p.view.zoom
        })
    };
    assert!((drawn(&mut h) - 32.0).abs() < 0.5, "{}", drawn(&mut h));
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
            .zoom(1.0 / 1.15, (0.0, 0.0), cx);
    });
    assert!((drawn(&mut h) - 32.0).abs() < 0.5, "the wheel makes it no smaller");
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
            .zoom(1.15, (0.0, 0.0), cx);
    });
    assert!(drawn(&mut h) > 33.0);
    h.keys("0");
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 1.0);
}

/// O marks the clipped parts of the picture, and the info panel shows its
/// histogram.
///
/// A picture whose left half is white and right half gray has half of it
/// clipped, and only that half carries the red overlay.
#[gpui::test]
fn clipping_shows_over_the_picture_and_in_the_histogram(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/tones");
    std::fs::create_dir_all(&dir).unwrap();
    let img = image::RgbImage::from_fn(64, 32, |x, _| {
        if x < 32 { image::Rgb([255, 255, 255]) } else { image::Rgb([128, 128, 128]) }
    });
    img.save(dir.join("half.png")).unwrap();
    let path = dir.join("half.png").canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].tones.is_none()), "worked out only when asked for");
    h.keys("i");
    let share =
        h.wait_for(|r| r.viewer.panes[0].tones.as_ref().and_then(|t| t.histogram.as_ref()).map(|h| h.highlights));
    assert!(share.is_some_and(|s| (s - 0.5).abs() < 0.05), "{share:?}");
    h.keys("o");
    let mask = h.wait_for(|r| r.viewer.panes[0].tones.as_ref().and_then(|t| t.mask.clone())).unwrap();
    let bytes = mask.as_bytes(0).unwrap();
    let w = i32::from(mask.size(0).width) as usize;
    let at = |x: usize| &bytes[x * 4..x * 4 + 4];
    assert_eq!(at(1)[3], 255, "the white half is marked");
    assert_eq!(at(w - 2)[3], 0, "the gray half is not");
    assert!(
        h.read(|r| r
            .viewer
            .pane_layers(&r.base.lib, &r.base.settings, 0, 800.0, 600.0)
            .0
            .iter()
            .any(|l| l.shows(&mask))),
        "drawn over the picture"
    );
    h.keys("o");
    assert!(
        !h.read(|r| r
            .viewer
            .pane_layers(&r.base.lib, &r.base.settings, 0, 800.0, 600.0)
            .0
            .iter()
            .any(|l| l.shows(&mask))),
        "and taken away"
    );
    assert!(h.read(|r| r.viewer.panes[0].tones.as_ref().is_some_and(|t| t.mask.is_none())), "and let go of");
    // On and off again before the overlay is made: it is not kept.
    h.update(|r, _| r.viewer.panes[0].state_mut().tones = None);
    h.update(|r, cx| {
        r.viewer.details.toggle_clipping(&mut r.viewer.panes, cx);
        r.viewer.details.refresh_tones(&mut r.viewer.panes, &r.base.lib, &r.base.settings, cx);
        r.viewer.details.toggle_clipping(&mut r.viewer.panes, cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].tones.as_ref().filter(|t| !t.busy).map(|_| ())).is_some());
    assert!(
        h.read(|r| r.viewer.panes[0].tones.as_ref().is_some_and(|t| t.mask.is_none() && !t.masked)),
        "made off: dropped"
    );
}

/// An animation decoded smaller than it is (one past the frame budget),
/// zoomed in, gets no still cut-out of its first frame over it.
#[gpui::test]
fn a_zoomed_animation_gets_no_still_cut_out(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/anim/big.gif");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, rosier_media::anim::tests::gif(4, 40, 20, 8)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().unwrap())).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    let frames = h.wait_for(|r| r.viewer.panes[0].screen.frame.as_ref().map(|f| f.frame_count()).filter(|n| *n > 1));
    assert_eq!(frames, Some(4));
    h.update(|r, _| {
        let p = &mut r.viewer.panes[0];
        // As decoded at a quarter of its size, and zoomed in.
        p.state_mut().view.full = (160, 80);
        p.state_mut().view.zoom = 3.0;
    });
    assert!(h.read(|r| !r.viewer.panes[0].wants_detail()), "the animation plays on, uncovered");
}

#[gpui::test]
fn animated_gifs_play_in_the_player(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h._dir.0.join("Pictures/anim/loop.gif");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, rosier_media::anim::tests::gif(4, 40, 20, 8)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    // The library keeps canonical paths (/private/var on macOS), and the
    // rescan runs in the background.
    let path = path.canonicalize().unwrap();
    let found = h.wait_for(|r| r.base.lib.find(&path));
    let i = found.expect("the rescan finds the GIF");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // The first frame shows at once; every frame follows.
    let frames = h.wait_for(|r| r.viewer.panes[0].screen.frame.as_ref().map(|f| f.frame_count()).filter(|n| *n > 1));
    assert_eq!(frames, Some(4));
    assert!(h.read(|r| !r.viewer.panes[0].screen.partial));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.full), (40, 20));
}

#[gpui::test]
fn pictures_fade_into_the_next_unless_turned_off(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.fade()), "on by default");
    // `auto`: the slideshow moves on; otherwise the user steps.
    let next = |h: &mut Harness, auto: bool| {
        if auto {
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
        } else {
            h.keys("right");
        }
        for _ in 0..100 {
            h.settle();
            if h.read(|r| {
                r.viewer.panes[0].screen.shown.is_some()
                    && r.viewer.panes[0].screen.shown == r.viewer.panes[0].current()
            }) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the next picture did not show");
    };
    next(&mut h, true);
    assert!(h.read(|r| r.viewer.panes[0].screen.fade_from.is_some()), "in a slideshow the picture before fades out");
    // A step by the user shows the next picture at once.
    next(&mut h, false);
    assert!(h.read(|r| r.viewer.panes[0].screen.fade_from.is_none()), "a step by the user does not fade");
    // Turned off: the slideshow replaces pictures at once too.
    h.update(|r, cx| {
        r.viewer.set_fade(false);
        cx.notify();
    });
    next(&mut h, true);
    assert!(h.read(|r| r.viewer.panes[0].screen.fade_from.is_none()));
    // The choice is kept for next time.
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.read(|r| !r.viewer.fade()));
}

#[gpui::test]
fn a_locked_view_keeps_zoom_and_pan_for_the_next_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right right enter");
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
            .zoom(3.0, (40.0, -20.0), cx);
    });
    let view = h.read(|r| (r.viewer.panes[0].view.zoom, r.viewer.panes[0].view.pan));
    assert!(view.0 > 2.9, "{view:?}");
    // Unlocked: the next picture starts fitted.
    h.keys("right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| (r.viewer.panes[0].view.zoom, r.viewer.panes[0].view.pan)), (1.0, (0.0, 0.0)));
    // Locked: zoom and pan stay, and the picture is decoded sharp enough.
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
            .zoom(3.0, (40.0, -20.0), cx);
    });
    h.keys("z right");
    assert!(h.read(|r| r.viewer.panes[0].view.lock_view));
    assert!(h.wait_frame(0));
    let shown = h.wait_for(|r| {
        let p = &r.viewer.panes[0];
        (p.screen.frame.is_some() && p.screen.decoded_long > p.view.px_size.0.max(p.view.px_size.1)).then_some(())
    });
    assert!(shown.is_some(), "decoded past the screen size for the kept zoom");
    assert_eq!(h.read(|r| (r.viewer.panes[0].view.zoom, r.viewer.panes[0].view.pan)), view);
    // Z again lets go: the next one is fitted.
    h.keys("z right");
    assert!(h.wait_frame(0));
    assert_eq!(h.read(|r| r.viewer.panes[0].view.zoom), 1.0);
}

#[gpui::test]
fn enlarged_pictures_are_scaled_up_without_smoothing(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // 16x16 of 1-pixel checks: on screen far past 2x.
    let path = h._dir.0.join("Pictures/trip/pixels.png");
    image::RgbImage::from_fn(16, 16, |x, y| {
        if (x + y) % 2 == 0 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) }
    })
    .save(&path)
    .unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    // Fitted, it stays smooth; zoomed in, it is enlarged without smoothing.
    assert!(!h.read(|r| r.viewer.panes[0].enlarged()));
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
            .zoom(1.5, (0.0, 0.0), cx);
    });
    assert!(h.read(|r| r.viewer.panes[0].enlarged()));
    let cut = h.wait_for(|r| {
        r.viewer.panes[0].sharp.cut.as_ref().map(|(img, _)| (img.size(0), img.as_bytes(0).map(<[u8]>::to_vec)))
    });
    let (size, bytes) = cut.expect("a cut-out at screen size");
    let (w, hgt) = (i32::from(size.width) as usize, i32::from(size.height) as usize);
    assert!(w > 16 * 2 && hgt > 16 * 2, "cut at screen size, not the picture's 16 px: {w}x{hgt}");
    // Hard edges: every pixel is black or white, nothing in between.
    let bytes = bytes.expect("pixels");
    assert!(bytes.as_chunks::<4>().0.iter().all(|p| p[0] < 8 || p[0] > 247), "no smoothed grays");
}

#[gpui::test]
fn zooming_past_8k_shows_the_pictures_own_pixels(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    // 9000x300 of 1-pixel stripes: wider than a whole-view decode holds.
    let dir = h._dir.0.join("Pictures/wide");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("stripes.png");
    image::RgbImage::from_fn(
        9000,
        300,
        |x, _| if x % 2 == 0 { image::Rgb([0, 0, 0]) } else { image::Rgb([255, 255, 255]) },
    )
    .save(&path)
    .unwrap();
    let path = path.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path));
    h.update(|r, cx| r.play_in_pane(0, i.unwrap(), cx));
    assert!(h.wait_frame(0));
    assert!(h.read(|r| r.viewer.panes[0].sharp.cut.is_none()), "fitted: the whole view is enough");
    // Actual size: the visible part is cut from the full-size picture.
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
            .toggle_actual_size(cx);
    });
    let detail = h.wait_for(|r| r.viewer.panes[0].sharp.cut.as_ref().map(|(img, n)| (img.size(0), *n)));
    let (size, n) = detail.expect("a cut-out at full detail");
    let (pw, _) = h.read(|r| r.viewer.panes[0].view.px_size);
    // One picture pixel per screen pixel across the pane.
    let cut_w = i32::from(size.width) as f32;
    let span = (n[2] - n[0]) * 9000.0;
    assert!(
        (cut_w - span).abs() <= 1.0 && cut_w <= pw as f32 + 1.0,
        "cut {cut_w} for {span} px of the picture, pane {pw}"
    );
    assert!(h.read(|r| r.viewer.panes[0].sharp.whole.is_some()));
    // A new picture lets go of the full-size one.
    h.keys("left");
    assert!(h.read(|r| r.viewer.panes[0].sharp.whole.is_none() && r.viewer.panes[0].sharp.cut.is_none()));
}

/// A letter or a digit held with Ctrl (Command on macOS) or Alt is no plain
/// key. Ctrl+S starts no slideshow, Ctrl+1 splits nothing, and Ctrl+C is not
/// the subtitles key.
#[gpui::test]
fn keys_held_with_ctrl_or_alt_are_not_the_plain_keys(cx: &mut TestAppContext) {
    let dir = TempDir::new("app");
    let src = library(&dir.0);
    let mut h = Harness::open_in(cx, dir, vec![src.join("trip/img_3.jpg")]);
    assert!(h.wait_frame(0));
    let state = |h: &mut Harness| {
        h.read(|r| {
            (
                r.viewer.panes[0].play.slideshow,
                r.viewer.panes.len(),
                r.viewer.panes[0].pos,
                r.viewer.details.info_open(),
            )
        })
    };
    let before = state(&mut h);
    // One at a time: two of them could undo each other.
    for k in ["ctrl-s", "alt-s", "ctrl-l", "alt-4", "ctrl-i"] {
        h.keys(k);
        assert_eq!(state(&mut h), before, "{k}");
    }
    // The plain keys still work.
    h.keys("s");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow));
}

/// Detail and faded pictures are released after the event that lets them go.
///
/// gpui takes the active window out of `App` while it handles an event, so an
/// image released on the spot stays in that window's atlas. Every release waits
/// for the event to end instead.
#[gpui::test]
fn regression_detail_and_faded_pictures_are_released_after_the_event(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (detail, faded) = h.update(|r, cx| {
        let detail = ready_color(0, 10).image;
        let faded = ready_color(0, 20).image;
        let p = &mut r.viewer.panes[0];
        p.state_mut().sharp.cut = Some((detail.clone(), [0.0; 4]));
        p.state_mut().screen.fade_from = Some((faded.clone(), std::time::Instant::now() - crate::pane::FADE * 2));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        // Fitted: the cut-out is no longer wanted.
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
            .update_detail(cx);
        r.viewer.end_fades(cx);
        (detail.id, faded.id)
    });
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        assert!(v.contains(&detail), "the cut-out goes once the view is fitted");
        assert!(v.contains(&faded), "the faded picture goes once its fade ends");
    });
}

#[gpui::test]
fn regression_clear_ready_keeps_fading_image_uploaded(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, false);
    let (fading, unused) = h.update(|r, _| {
        let fading = ready_color(0, 10);
        let unused = ready_color(1, 20);
        let ids = (fading.image.id, unused.image.id);
        let p = &mut r.viewer.panes[0];
        p.state_mut().screen.fade_from = Some((fading.image.clone(), Instant::now()));
        p.state_mut().ahead.ready.push(fading);
        p.state_mut().ahead.book_ready.push(((vec![], false, 1280, false), unused));
        crate::render_images::DROPPED_IMAGES.with_borrow_mut(Vec::clear);
        p.ahead_mut().clear();
        ids
    });
    assert!(h.read(|r| r.viewer.panes[0].ahead.ready.is_empty() && r.viewer.panes[0].ahead.book_ready.is_empty()));
    crate::render_images::DROPPED_IMAGES.with_borrow(|v| {
        assert!(!v.contains(&fading), "fading image is still owned");
        assert!(v.contains(&unused), "unowned cache images are released");
    });
}

/// In order, the slideshow stops after the last picture (paused there) instead
/// of going round to the first. Round and round, it goes on.
#[gpui::test]
fn in_order_the_slideshow_stops_after_the_last_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let last = h.read(|r| r.viewer.panes[0].items.len() - 1);
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.jump(last);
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
                0,
            )
            .load(cx);
    });
    assert!(h.wait_frame(0));
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().list.order = PlayOrder::InOrder;
        r.viewer.panes[0].state_mut().play.slideshow = true;
        r.viewer.panes[0].state_mut().play.paused = false;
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
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), last, "stays on the last");
    assert!(h.read(|r| r.viewer.panes[0].play.paused), "and pauses");
    h.update(|r, cx| {
        r.viewer.panes[0].state_mut().list.order = PlayOrder::Loop;
        r.viewer.panes[0].state_mut().play.paused = false;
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
    assert_eq!(h.read(|r| r.viewer.panes[0].pos), 0, "round to the first");
    // The only item of its list (a folder with one video) stops too, not
    // starting over.
    h.update(|r, cx| {
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.queue.items.truncate(1);
        p.jump(0);
        p.state_mut().list.order = PlayOrder::InOrder;
        p.state_mut().play.paused = false;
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
    assert!(h.read(|r| r.viewer.panes[0].play.paused), "a lone item stops at its end");
}

/// Menus left open as what they belong to goes give the keys back.
#[gpui::test]
fn a_menu_no_longer_drawn_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    // The top bar's "…" in a window made wide, and menus of the viewer once
    // the library shows.
    h.update(|r, cx| {
        r.viewer.controls.more = true;
        cx.notify();
    });
    h.settle();
    assert!(!h.read(|r| r.menu_open()), "the window is not narrow");
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, PaneMenu::More);
        r.viewer.controls.open_menu(0, PaneMenu::Fit);
        r.screens().browse(None, cx);
    });
    h.settle();
    assert!(!h.read(|r| r.menu_open()));
    // The bar's "…", its speeds and its tracks over a video that ends.
    h.update(|r, cx| r.go_split(cx));
    for menu in [PaneMenu::Speed, PaneMenu::Tracks] {
        h.update(|r, cx| {
            r.viewer.controls.open_menu(0, menu);
            r.viewer.on_video(
                &mut r.base.lib,
                &r.base.settings,
                &mut r.base.record,
                &r.base.nav,
                &mut r.base.ingest,
                &r.base.home,
                &mut r.base.window,
                &mut r.base.tagging,
                &mut r.base.input,
                r.viewer.panes[0].generation,
                rosier_media::video::Msg::Ended,
                cx,
            );
            assert_eq!(r.viewer.controls.menu(), None);
        });
    }
    h.update(|r, cx| {
        r.viewer.controls.open_menu(0, PaneMenu::More);
        r.viewer.controls.set_volume(Some(0));
        r.viewer.controls.set_slider(Some(crate::viewer::Slider::Volume(0)));
        let playing = r.viewer.panes[0].generation;
        r.viewer.on_video(
            &mut r.base.lib,
            &r.base.settings,
            &mut r.base.record,
            &r.base.nav,
            &mut r.base.ingest,
            &r.base.home,
            &mut r.base.window,
            &mut r.base.tagging,
            &mut r.base.input,
            playing,
            rosier_media::video::Msg::Ended,
            cx,
        );
        assert!(
            r.viewer.controls.menu().is_none()
                && r.viewer.controls.volume().is_none()
                && r.viewer.controls.slider().is_none()
        );
    });
}

/// The title bar names the file in the chosen pane, and so does the window
/// for the system, but not in private mode.
#[gpui::test]
fn the_window_is_named_after_the_file_shown(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let named = |h: &mut Harness| {
        (
            h.read(|r| r.viewer.title(&r.base.lib, &r.base.settings, &r.base.nav).map(|(name, _)| name)),
            h.read(|r| r.base.window.name().clone()),
        )
    };
    assert_eq!(named(&mut h), (None, "Rosier".into()), "the library");
    open_named(&mut h, "img_0.jpg");
    h.keys("2");
    open_named(&mut h, "img_1.jpg");
    let (title, window) = named(&mut h);
    assert_eq!(title.as_deref(), Some("img_1.jpg"));
    assert!(window.starts_with("img_1.jpg — ") && window.ends_with(" — Rosier"), "{window}");
    h.update(|r, cx| {
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0);
        cx.notify();
    });
    h.settle();
    assert_eq!(named(&mut h).0.as_deref(), Some("img_0.jpg"), "the pane chosen");
    h.keys("ctrl-shift-n");
    assert_eq!(named(&mut h), (Some("img_0.jpg".into()), "Rosier".into()), "private");
    h.keys("escape");
    assert_eq!(named(&mut h), (None, "Rosier".into()));
}

/// Opens a GIF of `frames` frames, each `cs` hundredths of a second long, in
/// pane 0.
fn open_gif(h: &mut Harness, frames: u8, cs: u16) {
    let path = h._dir.0.join("Pictures/anim/loop.gif");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, rosier_media::anim::tests::gif(frames, 40, 20, cs)).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path.canonicalize().unwrap())).expect("the rescan finds the GIF");
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].animation().map(|_| ())).is_some());
}

fn frame_at(h: &mut Harness) -> usize {
    h.read(|r| r.viewer.panes[0].screen.frames.at(r.viewer.panes[0].animation().unwrap().frame_count()))
}

/// Space and the play button pause an animation, as they do a video. The
/// slideshow stays on S.
#[gpui::test]
fn space_pauses_an_animation(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 8);
    assert!(h.read(|r| r.viewer.panes[0].playing()));
    h.keys("space");
    assert!(
        h.read(|r| r.viewer.panes[0].play.paused && !r.viewer.panes[0].play.slideshow && !r.viewer.panes[0].playing())
    );
    let at = frame_at(&mut h);
    std::thread::sleep(std::time::Duration::from_millis(250));
    h.update(|_, cx| cx.notify());
    assert_eq!(frame_at(&mut h), at, "it stands still");
    h.keys("space");
    assert!(h.read(|r| r.viewer.panes[0].playing()));
    h.keys("s");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow));
}

/// "," and "." step one frame and pause there, round both ends.
#[gpui::test]
fn an_animation_steps_by_frames(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 6_000);
    assert_eq!(frame_at(&mut h), 0);
    h.keys(".");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    assert_eq!(frame_at(&mut h), 1);
    h.keys(", ,");
    assert_eq!(frame_at(&mut h), 3);
    h.keys(".");
    assert_eq!(frame_at(&mut h), 0);
    // The frame drawn is the one the bar says.
    h.update(|r, _| r.viewer.panes[0].seek_frame(0.7));
    assert_eq!(frame_at(&mut h), 2);
    // Another picture starts from its own first frame, and a still one has the
    // slideshow on Space again.
    h.keys("left");
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && !r.viewer.panes[0].is_animation()).then_some(())).is_some()
    );
    h.keys("space");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow && !r.viewer.panes[0].play.paused));
}

/// Mirrored in one pane, an animation stays at the frame it is paused at in the other too.
#[gpui::test]
fn mirroring_leaves_the_frame_of_the_other_pane(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 6_000);
    let i = h.read(|r| r.viewer.panes[0].current().unwrap());
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.play_in_pane(1, i, cx);
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes[1].on_screen() && r.viewer.panes[1].is_animation()).then_some(())).is_some()
    );
    h.update(|r, _| {
        r.viewer.panes[1].state_mut().screen.frames.go(2);
        r.viewer.panes[1].state_mut().play.paused = true;
        r.viewer.panes.focus(0);
    });
    let at = |r: &Rosier| r.viewer.panes[1].screen.frames.at(4);
    assert_eq!(h.read(at), 2);
    let was = h.read(|r| r.viewer.panes[1].screen.frame.as_ref().unwrap().id);
    h.keys("shift-h");
    let turned = |r: &Rosier| {
        r.viewer.panes[1].on_screen() && r.viewer.panes[1].screen.frame.as_ref().is_some_and(|f| f.id != was)
    };
    assert!(h.wait_for(|r| turned(r).then_some(())).is_some());
    assert_eq!(h.read(at), 2);
}

/// The bar of an animation has the parts of a video's that go with it.
#[gpui::test]
fn the_keys_of_an_animation_are_in_the_help(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    let titles = |h: &mut Harness| h.read(|r| r.help_groups().iter().filter_map(|g| g.0).collect::<Vec<_>>());
    let of_a_picture = titles(&mut h);
    assert!(of_a_picture.contains(&"help.slideshow") && !of_a_picture.contains(&"help.animation"));
    open_gif(&mut h, 4, 8);
    let of_an_animation = titles(&mut h);
    assert!(!of_an_animation.contains(&"help.slideshow") && of_an_animation.contains(&"help.animation"));
}

/// S starts the slideshow also on an animation paused at one of its frames.
#[gpui::test]
fn a_slideshow_goes_on_from_a_paused_animation(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 6_000);
    h.keys(".");
    assert!(h.read(|r| r.viewer.panes[0].play.paused));
    h.keys("s");
    assert!(h.read(|r| r.viewer.panes[0].play.slideshow && !r.viewer.panes[0].play.paused));
}

/// Looked around in, a picture is a view of its first frame.
#[gpui::test]
fn an_animation_looked_around_in_does_not_play(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 8);
    h.keys("v");
    assert!(h.read(|r| r.viewer.panes[0].around.mode.is_some() && !r.viewer.panes[0].is_animation()));
    assert!(!h.update(|r, _| r.viewer.panes[0].play_frames()));
}

/// The "…" of an animation's bar is not left open over a bar without one.
#[gpui::test]
fn the_more_menu_closes_with_its_button(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    open_gif(&mut h, 4, 6_000);
    let more = |r: &Rosier| crate::viewer::ui::controls::bar_has_more(&r.viewer.panes[0]);
    // The bar of a video needs more room than that of a picture.
    let between = (200..900).step_by(4).map(|w| w as f32).find(|&w| {
        crate::viewer::ui::controls::bar_fits(true, false, w) != (true, true)
            && crate::viewer::ui::controls::bar_fits(false, false, w) == (true, true)
    });
    let w = between.expect("a width only one of them fits");
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().view.rect.2 = w;
        assert!(more(r));
        r.viewer.controls.open_menu(0, PaneMenu::More);
        r.close_undrawn_menus(1200.0);
        assert!(r.viewer.controls.menu().is_some());
        r.viewer.panes[0].state_mut().screen.frame = None;
        assert!(!more(r));
        r.close_undrawn_menus(1200.0);
        assert!(r.viewer.controls.menu().is_none());
    });
}

/// A click on a line of the info panel copies all of it and says so there. The
/// panes behind the panel hear nothing of it.
#[gpui::test]
fn a_click_on_the_info_panel_copies_the_line(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let (a, b) = h.read(|r| (r.browser.tiles.shown()[5], r.browser.tiles.shown()[7]));
    h.keys("2");
    h.update(|r, cx| {
        r.play_in_pane(1, b, cx);
        r.play_in_pane(0, a, cx);
    });
    assert!(
        h.wait_for(|r| r
            .viewer
            .panes
            .pages(&r.base.lib, 0)
            .and_then(|p| p.mark_target())
            .and(r.viewer.panes.pages(&r.base.lib, 1).and_then(|p| p.mark_target())))
            .is_some()
    );
    h.keys("i");
    h.update(|r, _| r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 0));
    let behind = |h: &mut Harness| {
        let state = |p: &crate::pane::Pane| {
            (
                p.current(),
                p.reading.page,
                p.play.paused,
                p.play.slideshow,
                p.view.zoom,
                p.view.pan,
                p.view.drag.is_some(),
            )
        };
        h.read(|r| {
            (
                r.viewer.panes.focused(),
                r.viewer.panes.iter().map(state).collect::<Vec<_>>(),
                r.viewer.details.info_open(),
                r.viewer.magnifier.loupe().is_some(),
            )
        })
    };
    let before = behind(&mut h);
    let path = h.read(|r| rosier_media::media::shown(r.base.lib.path(b).unwrap()));
    let name = std::path::Path::new(&path).file_name().unwrap().to_string_lossy().into_owned();
    for (line, text) in [("info-path-1", path), ("info-name-1", name)] {
        let at = crate::ui::drawn_bounds(line).unwrap().center();
        assert!(crate::ui::drawn_bounds("info-copied").is_none() || line == "info-name-1");
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
        let copied = h.cx.update(|_, cx| cx.read_from_clipboard()).and_then(|c| c.text());
        assert_eq!(copied, Some(text));
        assert_eq!(h.read(|r| r.viewer.details.copied().as_ref().map(|c| c.0.clone())).as_deref(), Some(line));
        assert!(crate::ui::drawn_bounds("info-copied").is_some());
        // Twice in a row is no double click on the picture either.
        h.cx.simulate_click(at, Modifiers::none());
        h.settle();
        assert_eq!(behind(&mut h), before);
    }
}

/// "Copied" goes with the file it was said of. The × pressed twice closes the
/// panel and does nothing to the picture that was under it.
#[gpui::test]
fn the_info_panel_says_copied_of_one_file(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    h.keys("right enter");
    assert!(h.wait_frame(0));
    h.keys("i");
    let said = || crate::ui::drawn_bounds("info-copied").is_some();
    let at = crate::ui::drawn_bounds("info-name-0").unwrap().center();
    h.cx.simulate_click(at, Modifiers::none());
    h.settle();
    assert!(said());
    h.keys("right");
    assert!(!said(), "another file's name");
    let at = crate::ui::drawn_bounds("info-close-0").unwrap().center();
    press(&mut h, at, 1);
    press(&mut h, at, 2);
    assert!(!h.read(|r| r.viewer.details.info_open()));
    assert!(!h.cx.update(|window, _| window.is_fullscreen()));
}

/// A picture moved about at its own size is in the middle again once a wider pane
/// holds all of it. It stayed where it was, cut off, and could not be moved.
#[gpui::test]
fn a_picture_that_fits_after_a_resize_is_all_there(cx: &mut TestAppContext) {
    let dir = TempDir::new("resized");
    let file = dir.0.join("Pictures/wide.png");
    picture(&file, 1600, 300, 5);
    let mut h = Harness::open_in(cx, dir, vec![file]);
    h.cx.simulate_resize(gpui::size(px(600.0), px(800.0)));
    assert!(h.wait_frame(0));
    h.settle();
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
    let scale = h.read(|r| r.viewer.panes[0].view.px_size.0 as f32 / r.viewer.panes[0].view.rect.2);
    h.update(|r, _| {
        r.viewer.panes[0].state_mut().view.pan = (150.0 / scale, 0.0);
        r.viewer.panes[0].view_mut().keep_in_view();
    });
    assert!(h.read(|r| r.viewer.panes[0].view.pan.0 > 0.0), "it can be moved");
    h.cx.simulate_resize(gpui::size(px(1400.0), px(800.0)));
    h.settle();
    assert_eq!(h.read(|r| (r.viewer.panes[0].can_pan(), r.viewer.panes[0].view.pan)), (false, (0.0, 0.0)));
}

/// Actual size shows a stretched picture in its own shape, and 0 again stretches
/// it. The fit chosen stays the one kept, and the next picture has it.
#[gpui::test]
fn actual_size_undoes_the_stretch(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let dir = TempDir::new("stretched");
    for k in 1..=2u8 {
        picture(&dir.0.join(format!("Pictures/p{k}.png")), 600, 600, k);
    }
    let file = dir.0.join("Pictures/p1.png");
    let mut h = Harness::open_in(cx, dir, vec![file]);
    assert!(h.wait_frame(0));
    let size = |h: &mut Harness| {
        h.read(|r| {
            let p = &r.viewer.panes[0];
            let scale = p.view.px_size.0 as f32 / p.view.rect.2;
            let (_, _, w, h) = p.view.placement();
            ((w * scale).round(), (h * scale).round())
        })
    };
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
            .set_fit(Fit::Stretch, cx);
    });
    let stretched = size(&mut h);
    assert_ne!(stretched.0, stretched.1);
    h.keys("0");
    assert_eq!(size(&mut h), (600.0, 600.0));
    assert_eq!(h.read(|r| r.viewer.panes[0].preferences().fit), Fit::Stretch);
    h.keys("0");
    assert_eq!(size(&mut h), stretched);
    h.keys("0 right");
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(size(&mut h), stretched, "the next picture");
}

/// A pane at actual size stays there when another shares a setting of its own.
#[gpui::test]
fn actual_size_stays_when_another_setting_is_shared(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let mut h = Harness::open(cx, true);
    let tiles = board::pictures_shown(&mut h);
    h.update(|r, cx| {
        r.set_split(2, cx);
        r.viewer.panes.set_sync_settings(true);
        for (ix, &tile) in tiles[..2].iter().enumerate() {
            r.play_in_pane(ix, tile, cx);
        }
    });
    assert!(h.wait_frame(0) && h.wait_frame(1));
    h.update(|r, cx| {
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
            .set_fit(Fit::Stretch, cx);
        r.viewer.share_settings(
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
    });
    assert_eq!(h.read(|r| r.viewer.panes[1].view.fit), Fit::Stretch, "shared");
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
            .toggle_actual_size(cx);
        r.viewer.set_focus(&mut r.base.tagging, &mut r.base.window, 1);
        r.viewer.panes[1].state_mut().play.volume = 40.0;
        r.viewer.share_settings(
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
    });
    let now = h.read(|r| {
        (
            r.viewer.panes[0].play.volume,
            r.viewer.panes[0].view.fit,
            r.viewer.panes[0].view.stretched,
            r.viewer.panes[1].view.fit,
        )
    });
    assert_eq!(now, (40.0, Fit::Actual, Some(Fit::Stretch), Fit::Stretch));
}

/// The picture of the last session is read before the window has its size. It is as sharp as
/// one opened by hand.
#[gpui::test]
fn the_last_picture_is_as_sharp_as_the_window(cx: &mut TestAppContext) {
    let dir = TempDir::new("last-sharp");
    let file = dir.0.join("Pictures/large.png");
    picture(&file, 5000, 3000, 7);
    let mut h = Harness::open_in(cx, dir, vec![file.parent().unwrap().to_path_buf()]);
    let i = h.wait_for(|r| r.base.lib.entries().nth(0)).unwrap();
    h.update(|r, cx| r.open(i, cx));
    let sharp = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        let long = crate::render_images::image_long(p.screen.frame.as_ref()?);
        // One a little smaller is left as it is (see `request_sharper`).
        (p.on_screen() && long * 5 / 4 >= p.view.px_size.0).then_some(())
    };
    assert!(h.wait_for(sharp).is_some());
    h.update(|r, _| r.save_session());
    let mut h = h.restart(cx);
    assert!(h.wait_frame(0));
    let now = h.wait_for(sharp);
    assert!(now.is_some(), "{:?}", h.read(|r| (r.viewer.panes[0].screen.decoded_long, r.viewer.panes[0].view.px_size)));
}

/// At actual size, or filling the pane, the next picture shows its own pixels as the one the
/// fit was chosen on does.
#[gpui::test]
fn the_next_picture_is_as_sharp_as_its_fit(cx: &mut TestAppContext) {
    use crate::pane::Fit;
    let dir = TempDir::new("fit-next");
    picture(&dir.0.join("Pictures/1.png"), 600, 600, 1);
    picture(&dir.0.join("Pictures/2.jpg"), 3600, 900, 2);
    let src = dir.0.join("Pictures");
    let mut h = Harness::open_in(cx, dir, vec![src]);
    // Before anything is decoded for a larger one.
    h.cx.simulate_resize(gpui::size(px(800.0), px(600.0)));
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading() && r.base.lib.entries().len() == 2)
            .then_some(()))
            .is_some()
    );
    h.keys("home enter");
    assert!(h.wait_frame(0));
    for fit in [Fit::Actual, Fit::Cover] {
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
                .set_fit(fit, cx);
        });
        h.keys("right");
        let sharp = |r: &Rosier| {
            let p = &r.viewer.panes[0];
            let whole = p.screen.frame.as_ref().map_or(0, |f| crate::render_images::image_long(f));
            (p.view.full == (3600, 900) && p.on_screen() && (p.sharp.cut.is_some() || whole * 5 / 4 >= 3600))
                .then_some(())
        };
        let state = |r: &Rosier| {
            (r.viewer.panes[0].view.full, r.viewer.panes[0].screen.decoded_long, r.viewer.panes[0].sharp.cut.is_some())
        };
        assert!(h.wait_for(sharp).is_some(), "{fit:?}: {:?}", h.read(state));
        h.keys("left");
        assert!(h.wait_for(|r| (r.viewer.panes[0].view.full == (600, 600)).then_some(())).is_some());
    }
}

/// Zoomed in to less than its own pixels, a picture is decoded once more and not at its full
/// size as well. Further in it is, for the part on screen.
#[gpui::test]
fn a_zoom_decodes_a_picture_once(cx: &mut TestAppContext) {
    let dir = TempDir::new("zoom-once");
    picture(&dir.0.join("Pictures/large.jpg"), 3200, 2400, 7);
    let src = dir.0.join("Pictures");
    let mut h = Harness::open_in(cx, dir, vec![src]);
    h.cx.simulate_resize(gpui::size(px(800.0), px(600.0)));
    assert!(
        h.wait_for(|r| (r.base.ingest.is_loaded() && !r.base.ingest.is_reading() && !r.base.lib.entries().is_empty())
            .then_some(()))
            .is_some()
    );
    h.keys("home enter");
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
            .zoom(1.5, (0.0, 0.0), cx);
    });
    let full = |r: &Rosier| r.viewer.panes[0].sharp.whole.is_some() || r.viewer.panes[0].sharp.loading.is_some();
    assert!(!h.read(full), "both are read");
    let long = |r: &Rosier| r.viewer.panes[0].screen.frame.as_ref().map_or(0, |f| crate::render_images::image_long(f));
    assert!(h.wait_for(|r| (long(r) >= 2200).then_some(())).is_some());
    h.settle();
    assert!(!h.read(full) && h.read(|r| r.viewer.panes[0].sharp.cut.is_none()));
    // Four of the screen's pixels for each of its own.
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
            .zoom(6.0, (0.0, 0.0), cx);
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].sharp.cut.as_ref().map(|_| ())).is_some());
}

/// The next picture is kept ready in the viewer, and not behind the library for good.
#[gpui::test]
fn the_pictures_kept_ready_go_in_the_library(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let i = board::pictures_shown(&mut h)[0];
    h.update(|r, cx| r.open(i, cx));
    let ready = |r: &Rosier| (!r.viewer.panes[0].ahead.ready.is_empty()).then_some(());
    assert!(h.wait_frame(0) && h.wait_for(ready).is_some());
    h.update(|r, cx| {
        r.screens().browse(None, cx);
        r.tick(cx);
    });
    assert!(h.read(ready).is_some(), "back in a moment");
    h.update(|r, cx| {
        r.viewer.pip.set_away_since(r.viewer.pip.away_since().map(|t| t - Duration::from_secs(11)));
        r.tick(cx);
    });
    assert!(h.read(|r| ready(r).is_none() && r.viewer.panes[0].screen.frame.is_some()));
    h.update(|r, cx| {
        r.go_split(cx);
        r.tick(cx);
    });
    assert!(h.wait_for(ready).is_some(), "read again");
}

/// Shift+H mirrors a picture as Ctrl+R turns it, in its thumbnail too and after a restart.
/// The file stays as it is. Black and white
/// ends with the picture.
#[gpui::test]
fn a_picture_is_mirrored_and_gray(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let open = |h: &mut Harness| {
        assert!(
            h.wait_for(|r| (!r.base.ingest.is_reading() && !r.browser.tiles.shown().is_empty()).then_some(()))
                .is_some()
        );
        let i = h.read(|r| r.base.lib.find(&path).unwrap());
        h.update(|r, cx| r.play_in_pane(0, i, cx));
        h.settle();
    };
    // The left end of the middle row, and the right one.
    let ends = |r: &Rosier| {
        let p = &r.viewer.panes[0];
        let f = p.screen.frame.as_ref().filter(|_| p.on_screen())?;
        let (w, h) = crate::render_images::size_of(f);
        let row = &f.as_bytes(0)?[(h as usize / 2) * w as usize * 4..];
        let red = |x: usize| row[x * 4 + 2];
        Some((red(2) < red(w as usize - 3), w > h))
    };
    open(&mut h);
    let was = h.wait_for(ends).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    h.keys("shift-h");
    let mirrored = (!was.0, was.1);
    assert_eq!(h.wait_for(|r| ends(r).filter(|e| *e == mirrored)), Some(mirrored));
    assert_eq!(rosier_media::turn::of(&path), rosier_media::turn::MIRROR);
    let mut h = h.restart(cx);
    open(&mut h);
    assert_eq!(h.wait_for(ends), Some(mirrored));
    // From the menu, which stays open to turn on.
    h.update(|r, _| r.viewer.controls.open_menu(0, crate::app::PaneMenu::Fit));
    h.settle();
    h.update(|r, cx| {
        r.marker().turn(0, rosier_media::turn::MIRROR, cx);
        r.viewer.toggle_gray(&r.base.lib, 0, cx);
    });
    assert_eq!(h.wait_for(|r| ends(r).filter(|e| *e == was)), Some(was));
    assert!(h.read(|r| r.viewer.controls.menu().is_some()
        && r.viewer.panes[0].screen.gray.is_some()
        && rosier_media::turn::of(&path) == 0));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // Until the next picture is there the one before stays as it was.
    h.keys("escape");
    let now = h.read(|r| r.viewer.panes[0].current());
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
            .by_hand(1, cx);
    });
    let next = h.read(|r| {
        (r.viewer.panes[0].on_screen(), r.viewer.panes[0].screen.draws_gray(), r.viewer.panes[0].screen.gray.is_some())
    });
    assert!(next == (false, true, false) || next == (true, false, false), "{next:?}");
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].current() != now).then_some(())).is_some()
    );
    assert!(h.read(|r| !r.viewer.panes[0].screen.draws_gray()), "the next picture has its colors");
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
            .by_hand(-1, cx);
    });
    assert!(
        h.wait_for(|r| (r.viewer.panes[0].on_screen() && r.viewer.panes[0].current() == now).then_some(())).is_some()
    );
    assert!(h.read(|r| !r.viewer.panes[0].screen.draws_gray()), "and so has this one, back on it");
    // Panes that share their settings have pictures of their own.
    h.keys("2");
    h.update(|r, cx| {
        let i = r.viewer.panes[0].items[1];
        r.play_in_pane(1, i, cx);
        r.viewer.panes.set_sync_settings(true);
        r.viewer.toggle_gray(&r.base.lib, 0, cx);
    });
    h.settle();
    assert_eq!(h.read(|r| r.viewer.panes.iter().map(|p| p.screen.gray.is_some()).collect::<Vec<_>>()), [true, false]);
    // Turned, it stays gray.
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    assert!(h.read(|r| r.viewer.panes[0].screen.draws_gray()));
    let mut h = h.restart(cx);
    open(&mut h);
    assert!(h.read(|r| r.viewer.panes.iter().all(|p| p.screen.gray.is_none())));
}

/// Held down, Shift+H mirrors once, and an animation that stands still stays at its frame.
#[gpui::test]
fn a_held_key_mirrors_once(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_0.jpg"));
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let keystroke = gpui::Keystroke::parse("shift-h").unwrap();
    for is_held in [false, true, true, true] {
        let keystroke = keystroke.clone();
        h.cx.simulate_event(gpui::KeyDownEvent { keystroke, is_held, prefer_character_input: false });
        h.settle();
    }
    assert_eq!(rosier_media::turn::of(&path), rosier_media::turn::MIRROR);
}

/// A slideshow that stops at the last picture leaves it in black and white. A picture that
/// cannot be opened leaves the one before as it was.
#[gpui::test]
fn gray_stays_with_its_picture(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h._dir.0.join("Pictures/zz");
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbImage::from_pixel(80, 40, image::Rgb([200, 30, 30])).save(dir.join("b.png")).unwrap();
    std::fs::write(dir.join("a.png"), b"no picture").unwrap();
    let dir = dir.canonicalize().unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let (a, b) =
        h.wait_for(|r| Some((r.base.lib.find(&dir.join("b.png"))?, r.base.lib.find(&dir.join("a.png"))?))).unwrap();
    h.update(|r, cx| r.play_in_pane(0, a, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    h.update(|r, cx| r.viewer.toggle_gray(&r.base.lib, 0, cx));
    h.update(|r, cx| r.play_in_pane(0, b, cx));
    assert!(h.wait_for(|r| r.viewer.panes[0].notes.error.is_some().then_some(())).is_some());
    assert!(h.read(|r| r.viewer.panes[0].screen.gray.is_none()
        && (r.viewer.panes[0].screen.frame.is_none() || r.viewer.panes[0].screen.draws_gray())));
    // The last picture of the list, however the list goes.
    let last = h.read(|r| *r.viewer.panes[0].items.last().unwrap());
    h.update(|r, cx| {
        r.play_in_pane(0, last, cx);
        let p = &mut r.viewer.panes[0];
        p.state_mut().list.order = PlayOrder::InOrder;
    });
    assert!(h.wait_for(|r| r.viewer.panes[0].on_screen().then_some(())).is_some());
    assert_eq!(last, a);
    h.update(|r, cx| {
        r.viewer.toggle_gray(&r.base.lib, 0, cx);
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
    h.settle();
    assert!(h.read(|r| r.viewer.panes[0].current() == Some(last)
        && r.viewer.panes[0].play.paused
        && r.viewer.panes[0].screen.gray.is_some()));
}

/// A picture written over while the magnifier is held over it is the new one in there too.
#[gpui::test]
fn the_magnifier_shows_a_picture_written_over(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_2.jpg"));
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let (x, y, w, ph) = h.read(|r| r.viewer.panes[0].view.rect);
    let top = h.read(|r| r.base.window.titlebar_h());
    let at = point(px(x + w / 2.0), px(y + ph / 2.0 + top));
    h.update(|r, cx| r.loupe_at(at, crate::viewer::loupe::HeldBy::Key, cx));
    assert!(h.loupe_done());
    assert!(
        h.wait_for(|r| (!r.viewer.magnifier.loupe().as_ref()?.source_sizes().is_empty()).then_some(())).is_some(),
        "it reads the file"
    );
    let before = h.loupe_line();
    let full = h.read(|r| r.viewer.panes[0].view.full);
    picture(&path, full.0, full.1, 251);
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let changed = (0..300).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        h.update(|r, cx| r.tick(cx));
        h.settle();
        h.read(|r| r.viewer.magnifier.loupe().as_ref().is_some_and(|l| l.shown.is_some())) && h.loupe_line() != before
    });
    assert!(changed, "it is still {before:?}");
}

/// A picture at full size goes a while after the view needs it no more, zoomed out or in the
/// library. Back in the viewer, a view that is still zoomed in has it again.
#[gpui::test]
fn a_full_size_picture_goes_when_it_is_not_needed(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("zoomed.png"));
    image::RgbImage::from_pixel(9000, 100, image::Rgb([9, 90, 200])).save(&path).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&path)).unwrap();
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let later = |h: &mut Harness| {
        h.update(|r, cx| {
            r.viewer.panes[0].state_mut().sharp.wanted_at = Instant::now() - Duration::from_secs(60);
            r.tick(cx);
            r.viewer.panes[0].sharp.whole.is_some()
        })
    };
    let there = |r: &Rosier| r.viewer.panes[0].sharp.whole.as_ref().map(|_| ());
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
            .toggle_actual_size(cx);
    });
    assert!(h.wait_for(there).is_some());
    assert!(later(&mut h), "it is looked at");
    h.keys("escape");
    assert!(h.read(there).is_some(), "not at once");
    assert!(!later(&mut h), "in the library");
    h.keys("enter");
    assert!(h.wait_for(there).is_some(), "still zoomed in");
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
            .toggle_actual_size(cx);
    });
    h.settle();
    assert!(!later(&mut h), "zoomed out");
}

/// A picture whose tile was pressed is read ahead. Turned after that, it is not shown as it
/// was read then.
#[gpui::test]
fn a_picture_read_ahead_does_not_undo_its_turn(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let path = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    let i = h.read(|r| r.base.lib.find(&path).unwrap());
    h.update(|r, cx| r.play_in_pane(0, i, cx));
    assert!(h.wait_frame(0));
    let shape = |r: &Rosier| {
        r.viewer.panes[0].screen.frame.as_ref().filter(|_| r.viewer.panes[0].on_screen()).map(|f| f.size(0))
    };
    let was = h.read(shape).unwrap();
    assert_ne!(was.width, was.height);
    h.update(|r, cx| {
        r.viewer.panes[0].ahead_mut().clear();
        r.viewer.press_picture(&r.base.lib, i, cx);
    });
    h.settle();
    h.update(|r, cx| r.marker().turn(0, 1, cx));
    h.settle();
    let now = h.wait_for(shape).unwrap();
    assert_eq!(now.width > now.height, was.width < was.height);
}

/// A panorama stepped back to is one still.
#[gpui::test]
fn a_panorama_stepped_back_to_is_looked_around_in(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let dir = h.read(|r| r.base.lib.sources()[0].path.join("round"));
    let wide = dir.join("a.jpg");
    picture(&wide, 400, 200, 1);
    picture(&dir.join("b.jpg"), 40, 40, 1);
    let mut bytes = std::fs::read(&wide).unwrap();
    let told = b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta GPano:ProjectionType=\"equirectangular\"/>";
    let len = u16::try_from(told.len() + 2).unwrap().to_be_bytes();
    bytes.splice(2..2, [&[0xff, 0xe1][..], &len, told].concat());
    std::fs::write(&wide, bytes).unwrap();
    h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
    let i = h.wait_for(|r| r.base.lib.find(&wide).filter(|_| !r.base.ingest.is_reading())).unwrap();
    h.update(|r, cx| r.open(i, cx));
    let round = |r: &Rosier| r.viewer.panes[0].around.mode.is_some().then_some(());
    assert!(h.wait_for(round).is_some(), "it is no panorama");
    h.keys("right");
    assert!(h.wait_for(|r| (round(r).is_none() && r.viewer.panes[0].screen.frame.is_some()).then_some(())).is_some());
    assert!(h.wait_frame(0));
    h.keys("left");
    assert!(h.wait_for(round).is_some(), "flat");
}

/// A note put again before the first one's time is up stays its own full time:
/// the earlier time does not take the same words away.
#[gpui::test]
fn a_note_said_again_stays_its_own_time(cx: &mut TestAppContext) {
    let mut h = Harness::open(cx, true);
    let note = "saved nowhere".to_string();
    h.update(|r, cx| r.base.flash_note(note.clone(), cx));
    h.cx.executor().advance_clock(Duration::from_secs(5));
    h.update(|r, cx| r.base.flash_note(note.clone(), cx));
    h.cx.executor().advance_clock(Duration::from_secs(2));
    h.settle();
    assert_eq!(h.read(|r| r.base.ingest.note().cloned()), Some(note.clone()), "the first time is over");
    h.cx.executor().advance_clock(Duration::from_secs(5));
    h.settle();
    assert_eq!(h.read(|r| r.base.ingest.note().cloned()), None, "the second time is over");
}
